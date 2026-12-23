//! Non-blocking browser-tab probe for meeting detection and call-switch checks.
//!
//! Runs queries on a single lazy persistent worker thread (`meeting-browser-tabs`)
//! and, on macOS, compiles and caches `NSAppleScript` instances in-process on
//! that worker thread (with a 2 s AppleEvent timeout and Accessibility fallback)
//! instead of spawning `/usr/bin/osascript` every 2 s during browser calls.

use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use color_eyre::eyre::Result;

use crate::dictation::context::ContextSnapshot;
use crate::meeting::detection::BrowserPageMemory;
use crate::microphone_activity::ActiveMicrophoneApplication;

/// How often a browser's tabs are queried while it has just started holding
/// the microphone: enough to find a call's site within the 20 s unknown-page
/// threshold (`detection::BROWSER_STABLE_FOR`).
pub(super) const TAB_QUERY_INTERVAL: Duration = Duration::from_secs(1);
/// How long that one-second burst lasts after a browser starts holding the
/// microphone.
const TAB_QUERY_BURST: Duration = Duration::from_secs(30);
/// How often they are queried after the burst; `BrowserPageMemory` (60 s)
/// carries the page between answers.
pub(super) const TAB_QUERY_BACKOFF: Duration = Duration::from_secs(30);
/// How often they are queried while a recording watches its page for another
/// call (Stop when the call ends): a switched call must be named well
/// within `detection::CALL_CHANGED_AFTER`, and no answer older than
/// [`TAB_QUERY_MAX_AGE`] says what the browser shows.
pub(super) const TAB_QUERY_WATCH: Duration = Duration::from_secs(2);
/// A tab query that finished longer ago than this no longer says what the
/// browser shows.
pub(super) const TAB_QUERY_MAX_AGE: Duration = Duration::from_secs(5);

pub(super) type TabQuery = fn(&str) -> Result<ContextSnapshot>;

/// A page and when its query finished.
type Answer = Option<(ContextSnapshot, Instant)>;

struct WorkerJob {
    query: TabQuery,
    bundle_id: String,
    reply: SyncSender<Answer>,
}

pub(super) struct InFlight {
    bundle_id: String,
    /// The probe's generation when the query started; a reset since makes
    /// the answer stale.
    generation: u64,
    answer: Receiver<Answer>,
}

/// Reads a browser's tabs off the controller thread, one query at a time on a
/// single lazy worker thread; the controller loop never waits for one.
pub(super) struct TabProbe {
    query: TabQuery,
    worker: Option<SyncSender<WorkerJob>>,
    pub(super) running: Option<InFlight>,
    generation: u64,
    pub(super) started: Option<Instant>,
    /// The browser this watch began for, and when: its first 30 s ask every
    /// second, then every 30 s.
    burst: Option<(String, Instant)>,
    pub(super) latest: Option<(String, ContextSnapshot, Instant)>,
}

impl TabProbe {
    pub(super) fn new(query: TabQuery) -> Self {
        Self {
            query,
            worker: None,
            running: None,
            generation: 0,
            started: None,
            burst: None,
            latest: None,
        }
    }

    fn ensure_worker(&mut self) -> Option<&SyncSender<WorkerJob>> {
        if self.worker.is_none() {
            let (tx, rx) = mpsc::sync_channel::<WorkerJob>(1);
            let spawned = thread::Builder::new()
                .name("meeting-browser-tabs".into())
                .spawn(move || {
                    while let Ok(job) = rx.recv() {
                        let answer = (job.query)(&job.bundle_id)
                            .map_err(|error| {
                                tracing::debug!(%error, "could not read the browser's tabs")
                            })
                            .ok()
                            .map(|page| (page, Instant::now()));
                        let _ = job.reply.send(answer);
                    }
                });
            if spawned.is_ok() {
                self.worker = Some(tx);
            }
        }
        self.worker.as_ref()
    }

    /// The browser's newest answered page, or nothing yet. When `watching` is
    /// true (a recording watches its page for another call under Stop when the
    /// call ends), queries run every [`TAB_QUERY_WATCH`] instead of backing off.
    pub(super) fn page(
        &mut self,
        bundle_id: &str,
        now: Instant,
        watching: bool,
    ) -> ContextSnapshot {
        let received = self
            .running
            .as_ref()
            .map(|flight| (flight.generation, flight.answer.try_recv()));
        match received {
            Some((generation, Ok(answer))) => {
                let queried = self.running.take().map(|flight| flight.bundle_id);
                if generation == self.generation
                    && let Some(queried) = queried
                {
                    self.latest = answer.map(|(page, at)| (queried, page, at));
                }
            }
            Some((_, Err(mpsc::TryRecvError::Disconnected))) => self.running = None,
            Some((_, Err(mpsc::TryRecvError::Empty))) | None => {}
        }
        let interval = self.interval(bundle_id, now, watching);
        if self.running.is_none()
            && self
                .started
                .is_none_or(|started| now.saturating_duration_since(started) >= interval)
        {
            self.started = Some(now);
            let query = self.query;
            let generation = self.generation;
            let (reply, receiver) = mpsc::sync_channel(1);
            let sent = self.ensure_worker().is_some_and(|tx| {
                tx.try_send(WorkerJob {
                    query,
                    bundle_id: bundle_id.to_string(),
                    reply,
                })
                .is_ok()
            });
            if sent {
                self.running = Some(InFlight {
                    bundle_id: bundle_id.to_string(),
                    generation,
                    answer: receiver,
                });
            } else {
                self.worker = None;
            }
        }
        match &self.latest {
            Some((bundle, page, at))
                if bundle == bundle_id
                    && now.saturating_duration_since(*at) <= TAB_QUERY_MAX_AGE =>
            {
                page.clone()
            }
            _ => ContextSnapshot::default(),
        }
    }

    /// Nothing is watched: an answer, finished or still being read, must not
    /// outlive the call. A query in flight is not abandoned (it ends by its
    /// own timeout, and no second one starts beside it); its answer is
    /// dropped. The next call starts with a fresh one-second burst.
    pub(super) fn reset(&mut self) {
        self.latest = None;
        self.burst = None;
        self.generation += 1;
    }

    /// How far apart this browser's tab queries are: every two seconds while
    /// a recording watches its page for another call, else one second through
    /// the first 30 s it holds the microphone, then every 30 s.
    pub(super) fn interval(&mut self, bundle_id: &str, now: Instant, watching: bool) -> Duration {
        if watching {
            return TAB_QUERY_WATCH;
        }
        let bursting = match &self.burst {
            Some((watching, since)) if watching.as_str() == bundle_id => {
                now.saturating_duration_since(*since) < TAB_QUERY_BURST
            }
            _ => true,
        };
        if self
            .burst
            .as_ref()
            .is_none_or(|(watching, _)| watching.as_str() != bundle_id)
        {
            self.burst = Some((bundle_id.to_string(), now));
        }
        if bursting {
            TAB_QUERY_INTERVAL
        } else {
            TAB_QUERY_BACKOFF
        }
    }
}

/// What the browser holding the microphone shows: the newest tab query, else
/// a page it showed a moment ago, so a call's site survives a slow or failed
/// query and a window in front of the browser.
pub(super) struct BrowserWatch {
    probe: TabProbe,
    memory: BrowserPageMemory,
}

impl BrowserWatch {
    pub(super) fn live() -> Self {
        Self::new(default_meeting_tab_query)
    }

    pub(super) fn new(query: TabQuery) -> Self {
        Self {
            probe: TabProbe::new(query),
            memory: BrowserPageMemory::default(),
        }
    }

    pub(super) fn reset(&mut self) {
        self.probe.reset();
        self.memory.forget();
    }

    pub(super) fn context(
        &mut self,
        application: Option<&ActiveMicrophoneApplication>,
        snoozed: impl Fn(&str) -> bool,
    ) -> ContextSnapshot {
        let browser = application.filter(|application| application.is_browser());
        let Some((application, bundle_id)) =
            browser.and_then(|application| Some((application, application.canonical_bundle_id()?)))
        else {
            self.reset();
            return ContextSnapshot::default();
        };
        if snoozed(bundle_id) {
            self.reset();
            return ContextSnapshot::default();
        }
        let now = Instant::now();
        // Tab queries name the browser by its canonical ID: Windows reports
        // its executable (`chrome.exe`) and macOS a helper's bundle ID.
        let page = self.probe.page(bundle_id, now, false);
        self.memory.recall(application, page, now)
    }

    /// The page while a recording watches it for another call (Stop
    /// when the call ends): read every couple of seconds rather than backing
    /// off, so a call switched to in the same browser is named. It is the
    /// probe's newest answer, never `BrowserPageMemory`'s: a page seen once
    /// must not name the call for 60 s while the reads fail.
    pub(super) fn recording_context(
        &mut self,
        application: &ActiveMicrophoneApplication,
    ) -> ContextSnapshot {
        if !application.is_browser() {
            return ContextSnapshot::default();
        }
        let Some(bundle_id) = application.canonical_bundle_id() else {
            return ContextSnapshot::default();
        };
        self.probe.page(bundle_id, Instant::now(), true)
    }
}

#[cfg(not(target_os = "macos"))]
fn default_meeting_tab_query(canonical_bundle_id: &str) -> Result<ContextSnapshot> {
    ContextSnapshot::capture_for_meeting(canonical_bundle_id)
}

#[cfg(target_os = "macos")]
fn default_meeting_tab_query(canonical_bundle_id: &str) -> Result<ContextSnapshot> {
    macos::capture_for_meeting_in_process(canonical_bundle_id)
}

#[cfg(target_os = "macos")]
mod macos {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use color_eyre::eyre::{Result, eyre};
    use objc2::msg_send;
    use objc2::rc::{Allocated, Retained, autoreleasepool};
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::NSString;
    use url::Url;

    use crate::dictation::context::ContextSnapshot;

    const AUTOMATION_DENIED_ERR: i64 = -1743;
    const DENIED_RETRY: Duration = Duration::from_secs(60);

    #[derive(Clone, Copy)]
    enum Dialect {
        Chromium,
        Safari,
    }

    #[derive(Clone, Copy)]
    struct BrowserSpec {
        bundle_id: &'static str,
        name: &'static str,
        dialect: Dialect,
    }

    const BROWSERS: &[BrowserSpec] = &[
        BrowserSpec {
            bundle_id: "at.studio.AsideBrowser",
            name: "Aside",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.apple.Safari",
            name: "Safari",
            dialect: Dialect::Safari,
        },
        BrowserSpec {
            bundle_id: "com.apple.SafariTechnologyPreview",
            name: "Safari Technology Preview",
            dialect: Dialect::Safari,
        },
        BrowserSpec {
            bundle_id: "com.brave.Browser",
            name: "Brave Browser",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.brave.Browser.beta",
            name: "Brave Browser Beta",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.brave.Browser.nightly",
            name: "Brave Browser Nightly",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.google.Chrome",
            name: "Google Chrome",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.google.Chrome.beta",
            name: "Google Chrome Beta",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.google.Chrome.canary",
            name: "Google Chrome Canary",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.google.Chrome.dev",
            name: "Google Chrome Dev",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.kagi.kagimacOS",
            name: "Orion",
            dialect: Dialect::Safari,
        },
        BrowserSpec {
            bundle_id: "com.microsoft.edgemac",
            name: "Microsoft Edge",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.operasoftware.Opera",
            name: "Opera",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "com.vivaldi.Vivaldi",
            name: "Vivaldi",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "company.thebrowser.Browser",
            name: "Arc",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "company.thebrowser.dia",
            name: "Dia",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "dev.serafim.fast",
            name: "Yab",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "net.imput.helium",
            name: "Helium",
            dialect: Dialect::Chromium,
        },
        BrowserSpec {
            bundle_id: "org.chromium.Chromium",
            name: "Chromium",
            dialect: Dialect::Chromium,
        },
    ];

    #[derive(Default)]
    struct ThreadScriptCache {
        compiled: HashMap<String, Retained<AnyObject>>,
        denied_until: HashMap<String, Instant>,
    }

    thread_local! {
        // Bound strictly to the single thread that compiled each `NSAppleScript`.
        static SCRIPT_CACHE: RefCell<ThreadScriptCache> = RefCell::new(ThreadScriptCache::default());
    }

    fn lookup_browser(bundle_id: &str) -> Option<BrowserSpec> {
        BROWSERS
            .iter()
            .find(|spec| spec.bundle_id.eq_ignore_ascii_case(bundle_id))
            .copied()
    }

    fn warn_once(bundle_id: &'static str, name: &'static str, message: &str) {
        static WARNED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        let mut warned = WARNED.lock().unwrap_or_else(|e| e.into_inner());
        if !warned.contains(&bundle_id) {
            warned.push(bundle_id);
            tracing::warn!(
                browser = name,
                error = message,
                "could not read the browser tab"
            );
        }
    }

    fn tab_script_source(spec: BrowserSpec) -> String {
        let (tab, title) = match spec.dialect {
            Dialect::Chromium => ("active tab", "title"),
            Dialect::Safari => ("current tab", "name"),
        };
        format!(
            "with timeout of 2 seconds\n    tell application id \"{}\"\n        if (count of windows) is 0 then return \"\"\n        return (URL of {tab} of front window) & linefeed & ({title} of {tab} of front window)\n    end tell\nend timeout",
            spec.bundle_id
        )
    }

    pub(super) fn execute_cached_applescript(
        cache_key: &str,
        source: &str,
    ) -> std::result::Result<String, (Option<i64>, String)> {
        autoreleasepool(|_| {
            SCRIPT_CACHE.with(|cell| {
                let mut cache = cell.borrow_mut();
                let now = Instant::now();
                if let Some(&until) = cache.denied_until.get(cache_key)
                    && now < until
                {
                    return Err((Some(AUTOMATION_DENIED_ERR), "automation denied".into()));
                }
                if !cache.compiled.contains_key(cache_key) {
                    let compiled = compile_applescript(source)?;
                    cache.compiled.insert(cache_key.to_owned(), compiled);
                }
                let result = {
                    let script = cache.compiled.get(cache_key).expect("just inserted");
                    run_compiled_applescript(script)
                };
                if let Err((code, _)) = &result {
                    cache.compiled.remove(cache_key);
                    if *code == Some(AUTOMATION_DENIED_ERR) {
                        cache
                            .denied_until
                            .insert(cache_key.to_owned(), now + DENIED_RETRY);
                    }
                }
                result
            })
        })
    }

    fn compile_applescript(
        source: &str,
    ) -> std::result::Result<Retained<AnyObject>, (Option<i64>, String)> {
        let Some(cls) = AnyClass::get(c"NSAppleScript") else {
            return Err((None, "NSAppleScript unavailable".into()));
        };
        let ns_src = NSString::from_str(source);
        // SAFETY: `NSAppleScript` is in Foundation; `+alloc` followed by
        // `-initWithSource:` returns a +1 owned instance or nil.
        let script: Option<Retained<AnyObject>> = unsafe {
            let alloc: Allocated<AnyObject> = msg_send![cls, alloc];
            msg_send![alloc, initWithSource: &*ns_src]
        };
        let Some(script) = script else {
            return Err((None, "could not allocate NSAppleScript".into()));
        };
        let mut err_dict: *mut AnyObject = std::ptr::null_mut();
        // SAFETY: `script` is a valid `NSAppleScript` on this thread and `err_dict`
        // receives an autoreleased error dictionary pointer on failure.
        let ok: Bool = unsafe { msg_send![&*script, compileAndReturnError: &mut err_dict] };
        if !ok.as_bool() {
            return Err(extract_script_error(err_dict));
        }
        Ok(script)
    }

    fn run_compiled_applescript(
        script: &AnyObject,
    ) -> std::result::Result<String, (Option<i64>, String)> {
        let mut err_dict: *mut AnyObject = std::ptr::null_mut();
        // SAFETY: `script` was compiled on this exact thread and `err_dict`
        // receives an autoreleased error dictionary pointer on failure.
        let descriptor: Option<Retained<AnyObject>> =
            unsafe { msg_send![script, executeAndReturnError: &mut err_dict] };
        let Some(descriptor) = descriptor else {
            return Err(extract_script_error(err_dict));
        };
        // SAFETY: `descriptor` is a non-null `NSAppleEventDescriptor`.
        let val: Option<Retained<NSString>> = unsafe { msg_send![&*descriptor, stringValue] };
        Ok(val.map(|s| s.to_string()).unwrap_or_default())
    }

    fn extract_script_error(err_dict: *mut AnyObject) -> (Option<i64>, String) {
        if err_dict.is_null() {
            return (None, "AppleScript execution failed".into());
        }
        let num_key = NSString::from_str("NSAppleScriptErrorNumber");
        let msg_key = NSString::from_str("NSAppleScriptErrorBriefMessage");
        // SAFETY: `err_dict` is an autoreleased `NSDictionary` inside the active pool.
        unsafe {
            let num_obj: *mut AnyObject = msg_send![err_dict, objectForKey: &*num_key];
            let code = (!num_obj.is_null()).then(|| {
                let n: isize = msg_send![num_obj, integerValue];
                n as i64
            });
            let msg_obj: Option<Retained<NSString>> = msg_send![err_dict, objectForKey: &*msg_key];
            let msg = msg_obj
                .map(|s| s.to_string())
                .unwrap_or_else(|| "AppleScript failed".into());
            (code, msg)
        }
    }

    fn parse_tab_output(output: &str) -> Option<(Url, Option<String>)> {
        let mut lines = output.lines();
        let url = Url::parse(lines.next()?.trim()).ok()?;
        let title = lines.collect::<Vec<_>>().join(" ");
        let title = title.trim();
        Some((url, (!title.is_empty()).then(|| title.to_string())))
    }

    pub(super) fn capture_for_meeting_in_process(
        canonical_bundle_id: &str,
    ) -> Result<ContextSnapshot> {
        let Some(spec) = lookup_browser(canonical_bundle_id) else {
            // Non-scriptable browsers (Firefox, Zen) never invoke `osascript`.
            return ContextSnapshot::capture_for_meeting(canonical_bundle_id);
        };
        if autoreleasepool(|_| {
            crate::microphone_activity::running_application_by_bundle_id(spec.bundle_id)
        })
        .is_none()
        {
            return Ok(ContextSnapshot::default());
        }
        let script = tab_script_source(spec);
        let front = match execute_cached_applescript(spec.bundle_id, &script) {
            Ok(raw) => parse_tab_output(&raw),
            Err((_, message)) => {
                warn_once(spec.bundle_id, spec.name, &message);
                None
            }
        };
        let pid = autoreleasepool(|_| {
            crate::microphone_activity::running_application_by_bundle_id(spec.bundle_id)
                .map(|(pid, _)| pid)
        });
        let pages = || {
            pid.map(|pid| crate::accessibility::browser_and_web_app_pages(pid, spec.bundle_id))
                .unwrap_or_default()
        };
        // The front tab is a normal window's, never an installed web app's
        // (Google Meet's), so a call another window shows outranks it (#3417).
        if let Some(front) = front {
            let (browser_url, window_title) =
                crate::meeting::detection::front_tab_or_call_page(front, pages);
            return Ok(ContextSnapshot {
                application: Some(spec.name.into()),
                browser_url,
                window_title,
                ..ContextSnapshot::default()
            });
        }
        if pid.is_some() {
            let pages = pages();
            let (url, title) = crate::meeting::detection::call_page(&pages);
            return Ok(ContextSnapshot {
                application: Some(spec.name.into()),
                browser_url: url,
                window_title: title,
                ..ContextSnapshot::default()
            });
        }
        Err(eyre!("browser {} is not running", spec.bundle_id))
    }

    #[cfg(test)]
    pub(crate) fn run_test_applescript_cached(key: &str, source: &str) -> Option<String> {
        execute_cached_applescript(key, source).ok()
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(super) use macos::run_test_applescript_cached;
