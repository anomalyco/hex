//! Foreground context for dictation on Windows: the focused application's
//! executable stem, and for known browsers the page URL read through UI
//! Automation, so web-domain mode rules see the
//! real host. Chromium-family browsers and Firefox expose the page URL on
//! the UIA Document element's value pattern, which is locale-independent.
//! Meeting detection reads the same pages from a microphone-holding
//! browser's own windows, found by executable because the Chromium utility
//! process that holds the microphone has none. The UIA reads run on bounded
//! helper threads; a slow or hung accessibility provider degrades to
//! application-only context.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use scrawl_capture::win::media_once::{ShotError, WindowImage, capture_window_once};
use url::Url;
use windows::Win32::UI::Accessibility::{IUIAutomation, IUIAutomationElement};
use windows_sys::Win32::Foundation::{HWND, LPARAM};

use crate::dictation::attachment::{
    ContextPart, ImageAttachment, SCREENSHOT_LONG_EDGE, encode_jpeg,
};
use crate::dictation::browser_page::BrowserPages;
use crate::dictation::context::ContextSnapshot;
use crate::dictation::modes::normalize_host;

/// Executable stems whose foreground document exposes the page URL.
const BROWSER_STEMS: &[&str] = &[
    "arc",
    "brave",
    "chrome",
    "chromium",
    "firefox",
    "helium",
    "librewolf",
    "msedge",
    "opera",
    "opera_gx",
    "thorium",
    "vivaldi",
    "zen",
];

const URL_READ_DEADLINE: Duration = Duration::from_millis(300);

/// One image of the window in front, taken on the helper thread that
/// `dictation::attachment` starts at the dictation shortcut's press, so this is
/// the window the person was looking at when they began dictating.
///
/// Windows.Graphics.Capture reads a window's composed frames without a picker
/// or a permission prompt; Scrawl's Windows media module owns the one-shot
/// session (first frame, readback, teardown). Hex does not substitute
/// PrintWindow (blank or stale for protected and GPU-drawn windows) or a whole
/// display's frame, and this never asks Windows for the foreground window
/// again, so a capture started at one press cannot drift to another window.
pub(crate) fn automatic_window_screenshot() -> ContextPart<ImageAttachment> {
    let started = std::time::Instant::now();
    let part = match scrawl_capture::win::foreground_window() {
        Some(window) => screenshot_part(capture_window_once(window.hwnd, SCREENSHOT_LONG_EDGE)),
        // The desktop, a taskbar, or nothing at all: no application to show.
        None => ContextPart::Empty,
    };
    // The request's own line already names the attachment's state and size;
    // only this capture's time is unique. Neither a window handle nor a title
    // is logged, and the image never leaves memory.
    tracing::debug!(
        elapsed_ms = started.elapsed().as_millis() as u64,
        "focused-window screenshot"
    );
    part
}

/// The attachment status for one capture attempt: only a real JPEG is
/// `Captured`, so no failure is mistaken for an image.
fn screenshot_part(captured: Result<WindowImage, ShotError>) -> ContextPart<ImageAttachment> {
    let image = match captured {
        Ok(image) => image,
        Err(ShotError::Empty) => return ContextPart::Empty,
        Err(ShotError::Unsupported) => return ContextPart::Unsupported,
        Err(ShotError::TimedOut) => return ContextPart::TimedOut,
        Err(ShotError::Failed(why)) => {
            tracing::warn!(why, "the focused-window capture failed");
            return ContextPart::Failed;
        }
    };
    match encode_jpeg(image.width, image.height, &image.rgba) {
        Ok(image) => ContextPart::Captured(image),
        Err(_) => ContextPart::Failed,
    }
}

/// A context read in flight: the application stem is immediate, the UIA
/// URL read proceeds on a helper thread while the caller transcribes.
#[derive(Default)]
pub struct PendingContext {
    application: Option<String>,
    url: Option<mpsc::Receiver<Option<String>>>,
}

/// Begin reading the foreground context at the moment the dictation is
/// submitted; `finish` collects the browser host after inference, hiding
/// the UIA walk behind it. The page is read only when `read_page` says
/// processing uses it (`ModeRuntime::reads_page`): a UIA client turns on a
/// Chromium browser's accessibility tree, and `finish` waits for the walk.
pub fn begin_capture(read_page: bool) -> PendingContext {
    let window = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    let application = crate::windows::input::window_process_path(window).and_then(|path| {
        path.file_stem()
            .map(|stem| stem.to_string_lossy().to_lowercase())
    });
    let url = application
        .as_deref()
        .filter(|stem| read_page && BROWSER_STEMS.contains(stem))
        .and_then(|_| spawn_url_read(window as isize));
    PendingContext { application, url }
}

/// The focused application for choosing a capture's active mode vocabulary
/// at the shortcut press, without the UIA browser-page read or any Words on
/// screen reader. Windows has no Words on screen support, so screen terms stay
/// empty.
pub fn hotword_context() -> ContextSnapshot {
    // SAFETY: a plain Win32 query; a null foreground window owns nothing.
    let window = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    let application = crate::windows::input::window_process_path(window).and_then(|path| {
        path.file_stem()
            .map(|stem| stem.to_string_lossy().to_lowercase())
    });
    ContextSnapshot {
        application,
        ..Default::default()
    }
}

impl PendingContext {
    pub fn finish(self) -> ContextSnapshot {
        let browser_url = self
            .url
            .and_then(|receiver| match receiver.recv_timeout(URL_READ_DEADLINE) {
                Ok(url) => url,
                Err(_) => {
                    tracing::warn!(
                        "the browser URL read did not finish in time; using application-only context"
                    );
                    None
                }
            })
            .as_deref()
            .and_then(browser_url);
        ContextSnapshot {
            transcription_model: None,
            heard_language: None,
            application: self.application,
            browser_url,
            window_title: None,
            input_revision: None,
            screen_terms: Vec::new(),
            caret_text: None,
            bundle_name: None,
            mode: None,
        }
    }
}

/// How long a meeting page read waits before falling back to the window
/// titles. The watcher loop is already shielded: its `TabProbe` runs the
/// query on a thread of its own, so this bounds that thread's wait for the
/// accessibility provider, not the loop.
const MEETING_READ_DEADLINE: Duration = Duration::from_secs(2);

/// How many of the browser's windows one meeting probe reads. A browser with
/// more open windows than this rarely has its call in the rest, and each
/// window costs a UI Automation search.
const MAX_MEETING_WINDOWS: usize = 6;

/// The page a browser holding the microphone shows, for meeting detection:
/// the addresses and titles of every visible window of its executable, since
/// Chromium-family browsers behind another app expose a page only through
/// their own windows' UI Automation Documents. A page or window title naming
/// a call (a Google Meet call, a Teams page) reports that call's site; a
/// browser with no readable call page keeps the "<browser> call detected" fallback.
pub(crate) fn capture_for_meeting(
    canonical_bundle_id: &str,
) -> color_eyre::Result<ContextSnapshot> {
    let Some(application) =
        crate::microphone_activity::canonical_application_name(canonical_bundle_id)
    else {
        return Ok(ContextSnapshot::default());
    };
    let windows = meeting_browser_windows(canonical_bundle_id);
    if windows.is_empty() {
        return Ok(ContextSnapshot::default());
    }
    let mut pages = BrowserPages::default();
    for &window in &windows {
        // A window title is a whole window's, not one tab's: its browser
        // name, Edge's profile and Edge's other-tab count are removed before
        // detection reads it.
        pages.push_title(
            window_title(window)
                .map(|title| crate::meeting::window_title::normalize_window_title(&title)),
        );
    }
    if let Some(receiver) = spawn_meeting_read(windows) {
        match receiver.recv_timeout(MEETING_READ_DEADLINE) {
            Ok(urls) => {
                for url in urls {
                    pages.push_url(Some(url));
                }
            }
            Err(_) => tracing::warn!(
                "the browser page read did not finish in time; using the window titles"
            ),
        }
    }
    let (browser_url, window_title) = crate::meeting::detection::call_page(&pages);
    Ok(ContextSnapshot {
        application: Some(application.into()),
        browser_url,
        window_title,
        ..Default::default()
    })
}

/// The browser's visible top-level windows, non-minimized first and in
/// z-order. A window belongs to the browser when its executable's canonical
/// id is `canonical_bundle_id`: the process that holds a Chromium browser's
/// microphone is an audio utility process with no window, so windows are
/// matched by executable rather than by process.
fn meeting_browser_windows(canonical_bundle_id: &str) -> Vec<HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;

    let mut shown = Vec::new();
    let mut minimized = Vec::new();
    for window in taskbar_windows() {
        let Some(stem) = crate::windows::input::window_process_path(window).and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().to_lowercase())
        }) else {
            continue;
        };
        if crate::microphone_activity::canonical_bundle_id_for(&stem, None)
            != Some(canonical_bundle_id)
        {
            continue;
        }
        // SAFETY: the handle came from EnumWindows and is only queried.
        if unsafe { IsIconic(window) } != 0 {
            minimized.push(window);
        } else {
            shown.push(window);
        }
    }
    shown
        .into_iter()
        .chain(minimized)
        .take(MAX_MEETING_WINDOWS)
        .collect()
}

/// The top-level windows showing an application in the taskbar: visible,
/// titled, unowned, and not tool windows. The application catalog lists their
/// executables; meeting detection searches a browser's for its call.
pub(crate) fn taskbar_windows() -> Vec<HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
        IsWindowVisible, WS_EX_TOOLWINDOW,
    };

    unsafe extern "system" fn collect(window: HWND, windows: LPARAM) -> i32 {
        // SAFETY: `taskbar_windows` passes the address of its own vector.
        let windows = unsafe { &mut *(windows as *mut Vec<HWND>) };
        windows.push(window);
        1
    }
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only appends the handles EnumWindows yields, and
    // `windows` outlives the call.
    unsafe {
        EnumWindows(Some(collect), (&raw mut windows) as LPARAM);
    }
    windows
        .into_iter()
        .filter(|&window| {
            // SAFETY: the handle came from EnumWindows and is only queried.
            unsafe {
                IsWindowVisible(window) != 0
                    && GetWindowTextLengthW(window) > 0
                    && GetWindow(window, GW_OWNER).is_null()
                    && GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
            }
        })
        .collect()
}

/// A window's title, as the taskbar shows it.
fn window_title(window: HWND) -> Option<String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};

    // SAFETY: the handle came from EnumWindows; the buffer holds `length + 1`
    // UTF-16 units, the most GetWindowTextW writes.
    let length = unsafe { GetWindowTextLengthW(window) };
    if length <= 0 {
        return None;
    }
    let mut buffer = vec![0_u16; length as usize + 1];
    let read = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    if read <= 0 {
        return None;
    }
    let title = String::from_utf16_lossy(&buffer[..read as usize]);
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_string())
}

fn browser_url(url: &str) -> Option<Url> {
    let mut url = Url::parse(url).ok()?;
    let host = normalize_host(url.host_str()?);
    url.set_host(Some(&host)).ok()?;
    Some(url)
}

#[cfg(test)]
fn host_of(url: &str) -> Option<String> {
    browser_url(url).and_then(|url| url.host_str().map(normalize_host))
}

/// Bound UIA provider connection and transaction waits so a hung browser tab
/// never locks out subsequent URL or meeting reads permanently.
const UIA_PROVIDER_TIMEOUT_MS: u32 = 1_500;

/// Reusable UI Automation reader owned by one persistent MTA worker thread:
/// avoids per-request thread spawns and COM initialization, bounds hung
/// providers with `IUIAutomation2` timeouts, and prefetches `Value.Value` in
/// a single cached cross-process call.
struct UiaDocumentReader {
    automation: IUIAutomation,
    document_condition: windows::Win32::UI::Accessibility::IUIAutomationCondition,
    value_cache: windows::Win32::UI::Accessibility::IUIAutomationCacheRequest,
}

impl UiaDocumentReader {
    fn new() -> Option<Self> {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
        use windows::Win32::System::Variant::{
            VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4,
        };
        use windows::Win32::UI::Accessibility::{
            AutomationElementMode_None, CUIAutomation, CUIAutomation8, IUIAutomation2,
            UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_ValueValuePropertyId,
        };
        use windows::core::Interface;

        // SAFETY: plain COM calls on this worker's initialized MTA apartment.
        unsafe {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                    .or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))
                    .ok()?;
            if let Ok(timeouts) = automation.cast::<IUIAutomation2>() {
                let _ = timeouts.SetConnectionTimeout(UIA_PROVIDER_TIMEOUT_MS);
                let _ = timeouts.SetTransactionTimeout(UIA_PROVIDER_TIMEOUT_MS);
            }
            let document_type = VARIANT {
                Anonymous: VARIANT_0 {
                    Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                        vt: VT_I4,
                        wReserved1: 0,
                        wReserved2: 0,
                        wReserved3: 0,
                        Anonymous: VARIANT_0_0_0 {
                            lVal: UIA_DocumentControlTypeId.0,
                        },
                    }),
                },
            };
            let document_condition = automation
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &document_type)
                .ok()?;
            let value_cache = automation.CreateCacheRequest().ok()?;
            value_cache.AddProperty(UIA_ValueValuePropertyId).ok()?;
            value_cache
                .SetAutomationElementMode(AutomationElementMode_None)
                .ok()?;
            Some(Self {
                automation,
                document_condition,
                value_cache,
            })
        }
    }

    /// Reads the foreground browser's web URL. Tries `FindFirstBuildCache`
    /// first so typical windows stop at the first Document without walking the
    /// whole DOM, falling back to `FindAllBuildCache` only when an earlier
    /// Document (such as docked DevTools or a sidebar) has no web URL.
    fn foreground_url(&self, window: isize) -> Option<String> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Accessibility::TreeScope_Descendants;

        if window == 0 {
            return None;
        }
        // SAFETY: read-only UIA queries on this thread's instance.
        unsafe {
            let root = self
                .automation
                .ElementFromHandle(HWND(window as *mut _))
                .ok()?;
            if let Ok(first) = root.FindFirstBuildCache(
                TreeScope_Descendants,
                &self.document_condition,
                &self.value_cache,
            ) && let Some(url) = cached_document_value(&first)
            {
                return Some(url);
            }
            let documents = root
                .FindAllBuildCache(
                    TreeScope_Descendants,
                    &self.document_condition,
                    &self.value_cache,
                )
                .ok()?;
            for index in 0..documents.Length().ok()? {
                let Ok(document) = documents.GetElement(index) else {
                    continue;
                };
                if let Some(url) = cached_document_value(&document) {
                    return Some(url);
                }
            }
            None
        }
    }

    /// The web address of `window`'s first Document, read in one cached call.
    fn first_document_url(&self, window: isize) -> Option<String> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Accessibility::TreeScope_Descendants;

        if window == 0 {
            return None;
        }
        // SAFETY: read-only UIA queries on this thread's instance.
        unsafe {
            let root = self
                .automation
                .ElementFromHandle(HWND(window as *mut _))
                .ok()?;
            let document = root
                .FindFirstBuildCache(
                    TreeScope_Descendants,
                    &self.document_condition,
                    &self.value_cache,
                )
                .ok()?;
            cached_document_value(&document)
        }
    }
}

fn cached_document_value(element: &IUIAutomationElement) -> Option<String> {
    use windows::Win32::UI::Accessibility::UIA_ValueValuePropertyId;
    // SAFETY: reads the cached `Value.Value` property populated by `Find*BuildCache`.
    let variant = unsafe {
        element
            .GetCachedPropertyValue(UIA_ValueValuePropertyId)
            .ok()?
    };
    let value = variant.to_string();
    (value.starts_with("https://") || value.starts_with("http://")).then_some(value)
}

type UrlRequest = (isize, mpsc::Sender<Option<String>>);
type MeetingPagesRequest = (Vec<isize>, mpsc::Sender<Vec<String>>);

/// Persistent single-threaded MTA worker for dictation browser URL reads.
static URL_READ_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static URL_WORKER: std::sync::OnceLock<Option<mpsc::Sender<UrlRequest>>> =
    std::sync::OnceLock::new();

fn url_worker() -> Option<&'static mpsc::Sender<UrlRequest>> {
    URL_WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel::<(isize, mpsc::Sender<Option<String>>)>();
            std::thread::Builder::new()
                .name("windows-uia-context".into())
                .spawn(move || {
                    use windows::Win32::System::Com::{
                        COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
                    };
                    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    let reader = UiaDocumentReader::new();
                    for (window, reply) in rx {
                        let url = reader.as_ref().and_then(|r| r.foreground_url(window));
                        URL_READ_IN_FLIGHT.store(false, Ordering::Release);
                        if url.is_none() {
                            tracing::debug!("the foreground browser exposed no page URL");
                        }
                        let _ = reply.send(url);
                    }
                    drop(reader);
                    if com.is_ok() {
                        unsafe { CoUninitialize() };
                    }
                })
                .ok()
                .map(|_| tx)
        })
        .as_ref()
}

fn spawn_url_read(window: isize) -> Option<mpsc::Receiver<Option<String>>> {
    if URL_READ_IN_FLIGHT.swap(true, Ordering::AcqRel) {
        tracing::debug!("skipping the browser URL read; a previous read is still blocked");
        return None;
    }
    let Some(worker) = url_worker() else {
        URL_READ_IN_FLIGHT.store(false, Ordering::Release);
        return None;
    };
    let (sender, receiver) = mpsc::channel();
    if worker.send((window, sender)).is_err() {
        URL_READ_IN_FLIGHT.store(false, Ordering::Release);
        return None;
    }
    Some(receiver)
}

/// Persistent single-threaded MTA worker for meeting browser page reads.
static MEETING_READ_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static MEETING_WORKER: std::sync::OnceLock<Option<mpsc::Sender<MeetingPagesRequest>>> =
    std::sync::OnceLock::new();

fn meeting_worker() -> Option<&'static mpsc::Sender<MeetingPagesRequest>> {
    MEETING_WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel::<(Vec<isize>, mpsc::Sender<Vec<String>>)>();
            std::thread::Builder::new()
                .name("windows-uia-meeting".into())
                .spawn(move || {
                    use windows::Win32::System::Com::{
                        COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
                    };
                    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    let reader = UiaDocumentReader::new();
                    for (windows, reply) in rx {
                        let urls = reader
                            .as_ref()
                            .map(|r| read_pages(r, windows))
                            .unwrap_or_default();
                        MEETING_READ_IN_FLIGHT.store(false, Ordering::Release);
                        let _ = reply.send(urls);
                    }
                    drop(reader);
                    if com.is_ok() {
                        unsafe { CoUninitialize() };
                    }
                })
                .ok()
                .map(|_| tx)
        })
        .as_ref()
}

fn spawn_meeting_read(windows: Vec<HWND>) -> Option<mpsc::Receiver<Vec<String>>> {
    if MEETING_READ_IN_FLIGHT.swap(true, Ordering::AcqRel) {
        tracing::debug!("skipping the browser page read; a previous read is still blocked");
        return None;
    }
    let Some(worker) = meeting_worker() else {
        MEETING_READ_IN_FLIGHT.store(false, Ordering::Release);
        return None;
    };
    let windows: Vec<isize> = windows.into_iter().map(|window| window as isize).collect();
    let (sender, receiver) = mpsc::channel();
    if worker.send((windows, sender)).is_err() {
        MEETING_READ_IN_FLIGHT.store(false, Ordering::Release);
        return None;
    }
    Some(receiver)
}

/// Reads each window's page in order, stopping at the first address that
/// names a call.
fn read_pages(reader: &UiaDocumentReader, windows: Vec<isize>) -> Vec<String> {
    let mut urls = Vec::new();
    for window in windows {
        let Some(url) = reader.first_document_url(window) else {
            continue;
        };
        let names_call =
            browser_url(&url).is_some_and(|url| crate::meeting::detection::names_call(&url));
        urls.push(url);
        if names_call {
            break;
        }
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictation::modes::canonical_host;

    #[test]
    fn queued_context_keeps_the_stopped_application_and_page() {
        let (sender, receiver) = mpsc::channel();
        let pending = PendingContext {
            application: Some("chrome".into()),
            url: Some(receiver),
        };
        sender
            .send(Some("https://example.com/draft".into()))
            .unwrap();
        let context = pending.finish();
        assert_eq!(context.application.as_deref(), Some("chrome"));
        assert_eq!(context.browser_host(), Some("example.com"));
    }

    fn capture() -> ContextSnapshot {
        begin_capture(true).finish()
    }

    #[test]
    fn hosts_normalize_case_and_trailing_dots() {
        assert_eq!(normalize_host("X.com."), "x.com");
        assert_eq!(normalize_host("GitHub.COM"), "github.com");
    }

    /// A capture that produced no JPEG is never `Captured`: each reason keeps
    /// the attachment status the Console request refuses on.
    #[test]
    fn a_capture_failure_keeps_its_attachment_status() {
        use crate::dictation::attachment::ContextStatus;

        let status = |error| screenshot_part(Err(error)).status();
        assert_eq!(status(ShotError::Empty), ContextStatus::Empty);
        assert_eq!(status(ShotError::Unsupported), ContextStatus::Unsupported);
        assert_eq!(status(ShotError::TimedOut), ContextStatus::TimedOut);
        assert_eq!(
            status(ShotError::Failed("the frame pool".into())),
            ContextStatus::Failed
        );
    }

    #[test]
    fn website_entries_accept_pasted_urls_ports_and_idn() {
        assert_eq!(canonical_host("x.com").as_deref(), Some("x.com"));
        assert_eq!(
            canonical_host("https://x.com/home").as_deref(),
            Some("x.com")
        );
        assert_eq!(
            canonical_host("github.com/hex/pull/1").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            canonical_host("localhost:3000").as_deref(),
            Some("localhost")
        );
        assert_eq!(
            canonical_host("bücher.de").as_deref(),
            Some("xn--bcher-kva.de")
        );
        assert_eq!(canonical_host("   "), None);
    }

    #[test]
    fn urls_reduce_to_their_normalized_host() {
        assert_eq!(
            host_of("https://GitHub.com./hex/pull/1").as_deref(),
            Some("github.com")
        );
        assert_eq!(host_of("about:blank"), None);
        assert_eq!(host_of("not a url"), None);
    }

    #[test]
    fn only_known_browsers_are_probed() {
        assert!(BROWSER_STEMS.contains(&"msedge"));
        assert!(BROWSER_STEMS.contains(&"helium"));
        assert!(BROWSER_STEMS.contains(&"zen"));
        assert!(!BROWSER_STEMS.contains(&"code"));
        assert!(BROWSER_STEMS.is_sorted());
    }

    /// Manual probe: run
    /// `cargo test uia_reads_the_focused_browser -- --ignored --nocapture`
    /// and focus a browser window within fifteen seconds.
    #[test]
    #[ignore]
    fn uia_reads_the_focused_browser() {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            let context = capture();
            if context.browser_host().is_some() {
                println!("foreground context: {context:?}");
                return;
            }
            if std::time::Instant::now() >= deadline {
                println!("last context: {context:?}");
                panic!("no browser page became foreground within fifteen seconds");
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}
