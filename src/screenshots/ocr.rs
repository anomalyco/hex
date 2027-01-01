//! Screenshot OCR delivery: one terminal result per request, no files/cards/history.
//! Logs carry only stage, duration and result — never pixels, text, filenames or titles.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::{FrozenDisplay, mark_intro_seen};
use crate::capture_host::CaptureTarget;
use crate::screenshot_ocr::Error as VisionError;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const COLD_REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const PROGRESS_AFTER: Duration = Duration::from_millis(500);
const PROGRESS_EVERY: Duration = Duration::from_secs(2);
const RECOVERY_TTL: Duration = Duration::from_secs(30);
const MAX_WORKERS: usize = 2;

#[derive(Clone, Copy)]
struct Config {
    request_timeout: Duration,
    cold_request_timeout: Duration,
    progress_after: Duration,
    progress_every: Duration,
    recovery_ttl: Duration,
    max_workers: usize,
}

const CONFIG: Config = Config {
    request_timeout: REQUEST_TIMEOUT,
    cold_request_timeout: COLD_REQUEST_TIMEOUT,
    progress_after: PROGRESS_AFTER,
    progress_every: PROGRESS_EVERY,
    recovery_ttl: RECOVERY_TTL,
    max_workers: MAX_WORKERS,
};

static RUNTIME: LazyLock<Arc<Runtime>> = LazyLock::new(|| Arc::new(Runtime::new(CONFIG)));

/// One-line notices; a current request ends in one, except when superseded,
/// refused while busy, or stopped because the Lab turned off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Message {
    Preparing,
    Reading,
    Copied,
    NoText,
    ReadFailed,
    NotCopied,
}

impl Message {
    const fn duration(self) -> Duration {
        match self {
            Self::Preparing | Self::Reading | Self::Copied | Self::NoText => Duration::from_secs(2),
            Self::ReadFailed => Duration::from_secs(4),
            Self::NotCopied => Duration::from_secs(6),
        }
    }

    fn render(self, shortcut: Option<&str>) -> String {
        match self {
            Self::Preparing => crate::desktop::i18n::tr("Preparing text recognition…").to_owned(),
            Self::Reading => crate::desktop::i18n::tr("Reading text…").to_owned(),
            Self::Copied => crate::desktop::i18n::tr("Text copied").to_owned(),
            Self::NoText => crate::desktop::i18n::tr("No text found").to_owned(),
            Self::ReadFailed => {
                crate::desktop::i18n::tr("Couldn't read text. Try again.").to_owned()
            }
            Self::NotCopied => match shortcut.filter(|keys| !keys.is_empty()) {
                Some(keys) => {
                    crate::desktop::i18n::tr_fill("Text not copied. Press {} to copy it.", keys)
                }
                None => {
                    let item = crate::desktop::i18n::menu_label(
                        "Copy Text (OCR)",
                        crate::desktop::i18n::tr("Copy text (OCR)"),
                    );
                    crate::desktop::i18n::tr_fill("Text not copied. Use {} in the menu bar.", &item)
                }
            },
        }
    }
}

fn show(message: Message) {
    crate::rune_ui::live_text::show_notice(
        message.render(crate::app_settings::screenshot_text_hotkey_label().as_deref()),
        message.duration(),
    );
}

fn enabled() -> bool {
    crate::labs::capture()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteResult {
    Written,
    Conflict,
    Failed,
}

trait Clipboard: Send + Sync {
    fn change_count(&self) -> isize;
    fn write_if_unchanged(&self, text: &str, expected: isize) -> WriteResult;
    fn write(&self, text: &str) -> bool;
}

#[derive(Clone, Copy, Default)]
struct SystemClipboard;

impl Clipboard for SystemClipboard {
    fn change_count(&self) -> isize {
        objc2::rc::autoreleasepool(|_| {
            objc2_app_kit::NSPasteboard::generalPasteboard().changeCount()
        })
    }

    fn write_if_unchanged(&self, text: &str, expected: isize) -> WriteResult {
        if self.change_count() != expected {
            return WriteResult::Conflict;
        }
        if self.write(text) {
            WriteResult::Written
        } else {
            WriteResult::Failed
        }
    }

    fn write(&self, text: &str) -> bool {
        scrawl_capture::handoff::copy_string_to_clipboard(text).is_ok()
    }
}

#[derive(Clone)]
struct RecoveryEntry {
    request: u64,
    text: String,
    expires_at: Instant,
}

type Expiry = (Weak<Mutex<Option<RecoveryEntry>>>, Instant);

/// One lazy expiry thread; conflict text drops while idle, one deadline per store.
static RECOVERY_TIMER: Mutex<Option<mpsc::Sender<Expiry>>> = Mutex::new(None);

#[derive(Default)]
struct RecoveryStore {
    entry: Arc<Mutex<Option<RecoveryEntry>>>,
}

impl RecoveryStore {
    fn lock(&self) -> MutexGuard<'_, Option<RecoveryEntry>> {
        self.entry.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn clear(&self) {
        *self.lock() = None;
    }

    fn store(&self, request: u64, text: &str, now: Instant, ttl: Duration) {
        let expires_at = now + ttl;
        {
            *self.lock() = Some(RecoveryEntry {
                request,
                text: text.to_owned(),
                expires_at,
            });
        }
        schedule_expiry(&self.entry, expires_at);
    }

    fn peek(&self, now: Instant) -> Option<RecoveryEntry> {
        let mut entry = self.lock();
        if entry
            .as_ref()
            .is_some_and(|pending| now >= pending.expires_at)
        {
            *entry = None;
        }
        entry.clone()
    }

    fn clear_if(&self, request: u64) {
        let mut entry = self.lock();
        let same = entry
            .as_ref()
            .is_some_and(|pending| pending.request == request);
        if same {
            *entry = None;
        }
    }

    #[cfg(test)]
    fn entry_present(&self) -> bool {
        self.lock().is_some()
    }
}

fn schedule_expiry(entry: &Arc<Mutex<Option<RecoveryEntry>>>, expires_at: Instant) {
    let mut timer = RECOVERY_TIMER
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if timer.is_none() {
        let (sender, receiver) = mpsc::channel::<Expiry>();
        let spawned = thread::Builder::new()
            .name("hex-ocr-recovery-expiry".into())
            .spawn(move || run_expiry(receiver));
        if spawned.is_ok() {
            *timer = Some(sender);
        }
    }
    if let Some(sender) = timer.as_ref() {
        let _ = sender.send((Arc::downgrade(entry), expires_at));
    }
}

fn queue_expiry(pending: &mut Vec<Expiry>, expiry: Expiry) {
    for queued in pending.iter_mut() {
        if Weak::ptr_eq(&queued.0, &expiry.0) {
            *queued = expiry;
            return;
        }
    }
    pending.push(expiry);
}

fn expire_due(pending: &mut Vec<Expiry>, now: Instant) {
    let mut index = 0;
    while index < pending.len() {
        let (entry, deadline) = pending[index].clone();
        if deadline > now {
            index += 1;
            continue;
        }
        if let Some(entry) = entry.upgrade() {
            let mut stored = entry.lock().unwrap_or_else(|error| error.into_inner());
            let same = stored
                .as_ref()
                .is_some_and(|pending| pending.expires_at == deadline);
            if same {
                *stored = None;
            }
        }
        pending.swap_remove(index);
    }
}

fn run_expiry(receiver: mpsc::Receiver<Expiry>) {
    let mut pending = Vec::new();
    loop {
        let next = pending.iter().map(|(_, deadline)| *deadline).min();
        match next {
            Some(deadline) => {
                let now = Instant::now();
                if now >= deadline {
                    expire_due(&mut pending, now);
                    continue;
                }
                match receiver.recv_timeout(deadline - now) {
                    Ok(expiry) => queue_expiry(&mut pending, expiry),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        expire_due(&mut pending, Instant::now());
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            None => match receiver.recv() {
                Ok(expiry) => queue_expiry(&mut pending, expiry),
                Err(_) => return,
            },
        }
    }
}

/// Result of an explicit Copy recognized text action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryResult {
    None,
    Copied,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Copied,
    Empty,
    CaptureUnavailable,
    EncodeFailed,
    RecognitionFailed,
    TimedOut,
    Busy,
    ClipboardConflict,
    WriteFailed,
    LabDisabled,
    Superseded,
    SpawnFailed,
    WorkerStopped,
}

impl Outcome {
    const fn stage(self) -> &'static str {
        match self {
            Self::Copied | Self::ClipboardConflict | Self::WriteFailed => "clipboard",
            Self::Empty => "recognize",
            Self::CaptureUnavailable => "capture",
            Self::EncodeFailed => "encode",
            Self::RecognitionFailed | Self::TimedOut => "recognize",
            Self::Busy => "queue",
            Self::LabDisabled | Self::Superseded => "delivery",
            Self::SpawnFailed | Self::WorkerStopped => "worker",
        }
    }

    const fn result(self) -> &'static str {
        match self {
            Self::Copied => "copied",
            Self::Empty => "no-text",
            Self::CaptureUnavailable => "capture-unavailable",
            Self::EncodeFailed => "encode-failed",
            Self::RecognitionFailed => "recognition-failed",
            Self::TimedOut => "timeout",
            Self::Busy => "busy",
            Self::ClipboardConflict => "clipboard-conflict",
            Self::WriteFailed => "write-failed",
            Self::LabDisabled => "lab-disabled",
            Self::Superseded => "superseded",
            Self::SpawnFailed => "spawn-failed",
            Self::WorkerStopped => "worker-stopped",
        }
    }

    const fn is_failure(self) -> bool {
        !matches!(
            self,
            Self::Copied
                | Self::Empty
                | Self::ClipboardConflict
                | Self::LabDisabled
                | Self::Superseded
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobError {
    Capture,
    Encode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobFailure {
    Capture,
    Encode,
    Recognition(VisionError),
    Stopped,
}

impl JobFailure {
    const fn report(self) -> (Outcome, Message) {
        match self {
            Self::Capture => (Outcome::CaptureUnavailable, Message::ReadFailed),
            Self::Encode => (Outcome::EncodeFailed, Message::ReadFailed),
            Self::Stopped => (Outcome::WorkerStopped, Message::ReadFailed),
            Self::Recognition(VisionError::TimedOut) => (Outcome::TimedOut, Message::ReadFailed),
            Self::Recognition(VisionError::Vision) => {
                (Outcome::RecognitionFailed, Message::ReadFailed)
            }
        }
    }
}

struct JobDone {
    result: Result<String, JobFailure>,
    capture_ms: f64,
    recognize_ms: Option<f64>,
}

struct Runtime {
    next: AtomicU64,
    latest: AtomicU64,
    commit: Mutex<()>,
    active: Mutex<usize>,
    recovery: RecoveryStore,
    config: Config,
}

struct WorkerSlot {
    runtime: Arc<Runtime>,
}

impl Drop for WorkerSlot {
    fn drop(&mut self) {
        let mut active = self
            .runtime
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let next = (*active).saturating_sub(1);
        *active = next;
    }
}

struct Ticket {
    id: u64,
    baseline: isize,
    slot: WorkerSlot,
}

enum Begin {
    Started(Ticket),
    Busy { id: u64 },
}

#[derive(Clone, Copy)]
struct JobContext<'a> {
    clipboard: &'a dyn Clipboard,
    notify: &'a (dyn Fn(Message) + Sync),
    lab_on: &'a (dyn Fn() -> bool + Sync),
    cold: bool,
}

fn lock_commit(runtime: &Runtime) -> MutexGuard<'_, ()> {
    runtime
        .commit
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn log_terminal(outcome: Outcome, cold: bool, started: Instant, job: Option<&JobDone>) {
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let capture_ms = job.map_or(0.0, |job| job.capture_ms);
    let recognize_ms = job.and_then(|job| job.recognize_ms).unwrap_or(0.0);
    let (stage, result) = (outcome.stage(), outcome.result());
    if outcome.is_failure() {
        tracing::warn!(
            target: "hex::screenshots",
            stage, result, cold, elapsed_ms, capture_ms, recognize_ms,
            "screenshot OCR request finished"
        );
    } else {
        tracing::info!(
            target: "hex::screenshots",
            stage, result, cold, elapsed_ms, capture_ms, recognize_ms,
            "screenshot OCR request finished"
        );
    }
}

impl Runtime {
    fn new(config: Config) -> Self {
        Self {
            next: AtomicU64::new(0),
            latest: AtomicU64::new(0),
            commit: Mutex::new(()),
            active: Mutex::new(0),
            recovery: RecoveryStore::default(),
            config,
        }
    }

    fn is_current(&self, id: u64) -> bool {
        self.latest.load(Ordering::Acquire) == id
    }

    /// Starts `id`, captures its clipboard baseline, and reserves a bounded worker.
    fn begin(self: &Arc<Self>, clipboard: &dyn Clipboard) -> Begin {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let commit = lock_commit(self);
        self.latest.store(id, Ordering::Release);
        self.recovery.clear();
        let baseline = clipboard.change_count();
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if *active >= self.config.max_workers {
            drop(active);
            drop(commit);
            return Begin::Busy { id };
        }
        *active += 1;
        drop(active);
        drop(commit);
        Begin::Started(Ticket {
            id,
            baseline,
            slot: WorkerSlot {
                runtime: Arc::clone(self),
            },
        })
    }

    /// Invalidates any active request and drops a pending recovery result.
    fn cancel(&self) {
        let _commit = lock_commit(self);
        self.latest.fetch_add(1, Ordering::AcqRel);
        self.recovery.clear();
    }

    fn early(
        &self,
        id: u64,
        ctx: &JobContext<'_>,
        terminal: Option<(Outcome, Option<Message>)>,
    ) -> Option<Outcome> {
        let _commit = lock_commit(self);
        if !self.is_current(id) {
            return Some(Outcome::Superseded);
        }
        if !(ctx.lab_on)() {
            return Some(Outcome::LabDisabled);
        }
        let (outcome, message) = terminal?;
        if let Some(message) = message {
            (ctx.notify)(message);
        }
        Some(outcome)
    }

    fn finish_early(
        &self,
        id: u64,
        started: Instant,
        ctx: &JobContext<'_>,
        terminal: (Outcome, Option<Message>),
    ) -> Outcome {
        let outcome = self.early(id, ctx, Some(terminal)).unwrap_or(terminal.0);
        log_terminal(outcome, ctx.cold, started, None);
        outcome
    }

    fn abort_before_job(&self, id: u64, started: Instant, ctx: &JobContext<'_>) -> Option<Outcome> {
        let outcome = self.early(id, ctx, None)?;
        log_terminal(outcome, ctx.cold, started, None);
        Some(outcome)
    }

    fn progress(&self, id: u64, ctx: &JobContext<'_>) {
        let _commit = lock_commit(self);
        if self.is_current(id) && (ctx.lab_on)() {
            let message = if ctx.cold {
                Message::Preparing
            } else {
                Message::Reading
            };
            (ctx.notify)(message);
        }
    }

    fn finish_job(
        &self,
        id: u64,
        baseline: isize,
        started: Instant,
        job: JobDone,
        ctx: &JobContext<'_>,
    ) -> Outcome {
        let outcome = {
            let _commit = lock_commit(self);
            if !self.is_current(id) {
                Outcome::Superseded
            } else if !(ctx.lab_on)() {
                Outcome::LabDisabled
            } else {
                match &job.result {
                    Err(failure) => {
                        let (outcome, message) = (*failure).report();
                        (ctx.notify)(message);
                        outcome
                    }
                    Ok(text) if text.trim().is_empty() => {
                        (ctx.notify)(Message::NoText);
                        Outcome::Empty
                    }
                    Ok(text) => match ctx.clipboard.write_if_unchanged(text, baseline) {
                        WriteResult::Written => {
                            self.recovery.clear();
                            (ctx.notify)(Message::Copied);
                            mark_intro_seen();
                            Outcome::Copied
                        }
                        WriteResult::Conflict => {
                            self.recovery
                                .store(id, text, Instant::now(), self.config.recovery_ttl);
                            (ctx.notify)(Message::NotCopied);
                            Outcome::ClipboardConflict
                        }
                        WriteResult::Failed => {
                            self.recovery
                                .store(id, text, Instant::now(), self.config.recovery_ttl);
                            (ctx.notify)(Message::NotCopied);
                            Outcome::WriteFailed
                        }
                    },
                }
            }
        };
        log_terminal(outcome, ctx.cold, started, Some(&job));
        outcome
    }

    fn recover(
        &self,
        clipboard: &dyn Clipboard,
        notify: &(dyn Fn(Message) + Sync),
    ) -> RecoveryResult {
        let started = Instant::now();
        let _commit = lock_commit(self);
        let Some(entry) = self.recovery.peek(Instant::now()) else {
            return RecoveryResult::None;
        };
        let result = if clipboard.write(&entry.text) {
            self.recovery.clear_if(entry.request);
            notify(Message::Copied);
            RecoveryResult::Copied
        } else {
            notify(Message::NotCopied);
            RecoveryResult::Failed
        };
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        if result == RecoveryResult::Copied {
            tracing::info!(
                target: "hex::screenshots",
                stage = "recovery", result = "copied", elapsed_ms,
                "screenshot OCR recovery finished"
            );
        } else {
            tracing::warn!(
                target: "hex::screenshots",
                stage = "recovery", result = "write-failed", elapsed_ms,
                "screenshot OCR recovery finished"
            );
        }
        result
    }

    fn run_request<C, R>(
        self: &Arc<Self>,
        ticket: Ticket,
        ctx: &JobContext<'_>,
        capture: C,
        recognize: R,
    ) -> Outcome
    where
        C: FnOnce() -> Result<Vec<u8>, JobError> + Send + 'static,
        R: FnOnce(&[u8], Instant) -> Result<String, VisionError> + Send + 'static,
    {
        let Ticket { id, baseline, slot } = ticket;
        let started = Instant::now();
        let timeout = if ctx.cold {
            self.config.cold_request_timeout
        } else {
            self.config.request_timeout
        };
        let deadline = started + timeout;
        let (send, receive) = mpsc::sync_channel::<JobDone>(1);
        let worker = thread::Builder::new()
            .name("hex-screenshot-text-work".into())
            .spawn(move || {
                let _slot = slot;
                let job = run_job(capture, recognize, deadline);
                let _ = send.send(job);
            });
        if worker.is_err() {
            return self.finish_early(
                id,
                started,
                ctx,
                (Outcome::SpawnFailed, Some(Message::ReadFailed)),
            );
        }
        let mut next_progress = started + self.config.progress_after;
        loop {
            if let Some(outcome) = self.abort_before_job(id, started, ctx) {
                return outcome;
            }
            let now = Instant::now();
            if now >= deadline {
                return self.finish_early(
                    id,
                    started,
                    ctx,
                    (Outcome::TimedOut, Some(Message::ReadFailed)),
                );
            }
            let wake = deadline.min(next_progress);
            match receive.recv_timeout(wake.saturating_duration_since(now)) {
                Ok(job) => {
                    return self.finish_job(id, baseline, started, job, ctx);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let now = Instant::now();
                    if now >= next_progress {
                        self.progress(id, ctx);
                        next_progress = now + self.config.progress_every;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let job = JobDone {
                        result: Err(JobFailure::Stopped),
                        capture_ms: 0.0,
                        recognize_ms: None,
                    };
                    return self.finish_job(id, baseline, started, job, ctx);
                }
            }
        }
    }
}

fn run_job<C, R>(capture: C, recognize: R, deadline: Instant) -> JobDone
where
    C: FnOnce() -> Result<Vec<u8>, JobError>,
    R: FnOnce(&[u8], Instant) -> Result<String, VisionError>,
{
    let started = Instant::now();
    let png = match capture() {
        Ok(png) => png,
        Err(error) => {
            let failure = match error {
                JobError::Capture => JobFailure::Capture,
                JobError::Encode => JobFailure::Encode,
            };
            return JobDone {
                result: Err(failure),
                capture_ms: started.elapsed().as_secs_f64() * 1000.0,
                recognize_ms: None,
            };
        }
    };
    let capture_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = Instant::now();
    let result = recognize(&png, deadline).map_err(JobFailure::Recognition);
    JobDone {
        result,
        capture_ms,
        recognize_ms: Some(started.elapsed().as_secs_f64() * 1000.0),
    }
}

fn prepare(target: CaptureTarget, frozen: Option<FrozenDisplay>) -> Result<Vec<u8>, JobError> {
    let shot = super::take::source(target, frozen.as_ref()).map_err(|_| JobError::Capture)?;
    let (image, scale) =
        super::take::pixels(target, &shot, frozen).map_err(|_| JobError::Capture)?;
    super::save::encode(image.width, image.height, &image.rgba, scale).map_err(|_| JobError::Encode)
}

/// Starts OCR for the picked target; empty/failed recognition never clears the clipboard.
pub(super) fn copy_text(target: CaptureTarget, frozen: Option<FrozenDisplay>) {
    if !enabled() {
        return;
    }
    let started = Instant::now();
    let cold = crate::screenshot_ocr::is_cold();
    let clipboard = SystemClipboard;
    let notify_ptr: fn(Message) = show;
    let lab_ptr: fn() -> bool = enabled;
    let ctx = JobContext {
        clipboard: &clipboard,
        notify: &notify_ptr,
        lab_on: &lab_ptr,
        cold,
    };
    let runtime = Arc::clone(&RUNTIME);
    let ticket = match runtime.begin(&clipboard) {
        Begin::Started(ticket) => ticket,
        Begin::Busy { id } => {
            if runtime.finish_early(id, started, &ctx, (Outcome::Busy, None)) == Outcome::Busy {
                crate::feedback::play(crate::feedback::Tone::Error);
            }
            return;
        }
    };
    let id = ticket.id;
    let coordinator_runtime = Arc::clone(&RUNTIME);
    let recognize: fn(&[u8], Instant) -> Result<String, VisionError> =
        if crate::labs::copy_qr_codes() {
            crate::screenshot_ocr::recognize_qr_codes_or_text_until
        } else {
            crate::screenshot_ocr::recognize_until
        };
    let fallback_runtime = Arc::clone(&RUNTIME);
    let spawned = thread::Builder::new()
        .name("hex-screenshot-text".into())
        .spawn(move || {
            let clipboard = SystemClipboard;
            let notify: fn(Message) = show;
            let lab_on: fn() -> bool = enabled;
            let ctx = JobContext {
                clipboard: &clipboard,
                notify: &notify,
                lab_on: &lab_on,
                cold,
            };
            let _ = coordinator_runtime.run_request(
                ticket,
                &ctx,
                move || prepare(target, frozen),
                recognize,
            );
        });
    if spawned.is_err() {
        fallback_runtime.finish_early(
            id,
            started,
            &ctx,
            (Outcome::SpawnFailed, Some(Message::ReadFailed)),
        );
    }
}

/// Copies the short-lived text kept after a clipboard conflict or write
/// failure. Does not run unless the current text-copy feature is enabled.
pub(crate) fn recover_pending() -> RecoveryResult {
    if !enabled() {
        RUNTIME.cancel();
        return RecoveryResult::None;
    }
    let clipboard = SystemClipboard;
    let notify: fn(Message) = show;
    RUNTIME.recover(&clipboard, &notify)
}

/// For a Copy Text shortcut or notice action: consumes a pending recovery if
/// one exists, and reports whether it handled the request.
pub(crate) fn recover_if_pending() -> bool {
    !matches!(recover_pending(), RecoveryResult::None)
}

/// Invalidates an active request and discards any recovery text, such as when
/// the Screenshots Lab is turned off or Hex quits.
pub(crate) fn cancel_pending() {
    RUNTIME.cancel();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    struct FakeState {
        count: isize,
        text: String,
        fail_write: bool,
    }

    struct FakeClipboard {
        state: Mutex<FakeState>,
    }

    impl FakeClipboard {
        fn new(text: &str) -> Self {
            Self {
                state: Mutex::new(FakeState {
                    count: 1,
                    text: text.to_owned(),
                    fail_write: false,
                }),
            }
        }

        fn lock(&self) -> MutexGuard<'_, FakeState> {
            self.state.lock().unwrap_or_else(|error| error.into_inner())
        }

        fn text(&self) -> String {
            self.lock().text.clone()
        }

        fn count(&self) -> isize {
            self.lock().count
        }

        fn external_copy(&self, text: &str) {
            let mut state = self.lock();
            state.count += 1;
            state.text = text.to_owned();
        }

        fn set_write_failure(&self, fail: bool) {
            self.lock().fail_write = fail;
        }
    }

    impl Clipboard for FakeClipboard {
        fn change_count(&self) -> isize {
            self.count()
        }

        fn write_if_unchanged(&self, text: &str, expected: isize) -> WriteResult {
            let mut state = self.lock();
            if state.fail_write {
                return WriteResult::Failed;
            }
            if state.count != expected {
                return WriteResult::Conflict;
            }
            state.count += 1;
            state.text = text.to_owned();
            WriteResult::Written
        }

        fn write(&self, text: &str) -> bool {
            let mut state = self.lock();
            if state.fail_write {
                return false;
            }
            state.count += 1;
            state.text = text.to_owned();
            true
        }
    }

    fn config() -> Config {
        Config {
            request_timeout: Duration::from_secs(2),
            cold_request_timeout: Duration::from_secs(4),
            progress_after: Duration::from_secs(10),
            progress_every: Duration::from_secs(10),
            recovery_ttl: Duration::from_secs(30),
            max_workers: 2,
        }
    }

    fn timeout_config() -> Config {
        Config {
            request_timeout: Duration::from_millis(50),
            cold_request_timeout: Duration::from_millis(500),
            progress_after: Duration::from_millis(5),
            progress_every: Duration::from_millis(10),
            ..config()
        }
    }

    fn recorder() -> (Arc<Mutex<Vec<Message>>>, impl Fn(Message) + Sync) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&log);
        (log, move |message: Message| {
            sink.lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(message);
        })
    }

    fn last_notice(log: &Arc<Mutex<Vec<Message>>>) -> Option<Message> {
        log.lock()
            .unwrap_or_else(|error| error.into_inner())
            .last()
            .copied()
    }

    fn lab_gate() -> impl Fn() -> bool + Sync {
        || true
    }

    fn context<'a>(
        clipboard: &'a dyn Clipboard,
        notify: &'a (dyn Fn(Message) + Sync),
        lab_on: &'a (dyn Fn() -> bool + Sync),
    ) -> JobContext<'a> {
        JobContext {
            clipboard,
            notify,
            lab_on,
            cold: false,
        }
    }

    fn started(runtime: &Arc<Runtime>, clipboard: &FakeClipboard) -> Ticket {
        match runtime.begin(clipboard) {
            Begin::Started(ticket) => ticket,
            Begin::Busy { .. } => panic!("worker slot should be free"),
        }
    }

    fn run_text(
        runtime: &Arc<Runtime>,
        clipboard: &FakeClipboard,
        notify: &(dyn Fn(Message) + Sync),
        lab_on: &(dyn Fn() -> bool + Sync),
        text: &'static str,
    ) -> Outcome {
        let ticket = started(runtime, clipboard);
        let ctx = context(clipboard, notify, lab_on);
        runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![0x50, 0x4e, 0x47]),
            move |_, _| Ok(text.to_owned()),
        )
    }

    #[test]
    fn clipboard_conflict_preserves_newer_text_and_offers_copy() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = Arc::new(FakeClipboard::new("older"));
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let ticket = started(&runtime, &board);
        let newer = Arc::clone(&board);
        let ctx = context(&*board, &notify, &lab_on);
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![1]),
            move |_, _| {
                newer.external_copy("newer");
                Ok("recognized text".to_owned())
            },
        );
        assert_eq!(outcome, Outcome::ClipboardConflict);
        assert_eq!(board.text(), "newer");
        assert_eq!(last_notice(&log), Some(Message::NotCopied));
        assert!(runtime.recovery.entry_present());
        assert_eq!(runtime.recover(&*board, &notify), RecoveryResult::Copied);
        assert_eq!(board.text(), "recognized text");
        assert_eq!(last_notice(&log), Some(Message::Copied));
        assert_eq!(runtime.recover(&*board, &notify), RecoveryResult::None);
    }

    #[test]
    fn empty_result_never_touches_clipboard() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let outcome = run_text(&runtime, &board, &notify, &lab_on, "  \n\t");
        assert_eq!(outcome, Outcome::Empty);
        assert_eq!(board.text(), "keep");
        assert_eq!(board.count(), 1);
        assert_eq!(last_notice(&log), Some(Message::NoText));
        assert!(!runtime.recovery.entry_present());
    }

    #[test]
    fn recognition_failure_never_touches_clipboard() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let ticket = started(&runtime, &board);
        let ctx = context(&board, &notify, &lab_on);
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![1]),
            |_, _| Err(VisionError::Vision),
        );
        assert_eq!(outcome, Outcome::RecognitionFailed);
        assert_eq!(board.text(), "keep");
        assert_eq!(board.count(), 1);
        assert_eq!(last_notice(&log), Some(Message::ReadFailed));
    }

    #[test]
    fn timeout_reports_progress_then_timeout_and_keeps_clipboard() {
        let runtime = Arc::new(Runtime::new(timeout_config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let ticket = started(&runtime, &board);
        let ctx = context(&board, &notify, &lab_on);
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![1]),
            |_, _| {
                std::thread::sleep(Duration::from_millis(120));
                Ok("late".to_owned())
            },
        );
        assert_eq!(outcome, Outcome::TimedOut);
        assert_eq!(board.text(), "keep");
        assert_eq!(board.count(), 1);
        assert!(log.lock().unwrap().contains(&Message::Reading));
        assert!(!log.lock().unwrap().contains(&Message::Preparing));
        assert_eq!(last_notice(&log), Some(Message::ReadFailed));
    }

    #[test]
    fn cold_request_uses_cold_timeout_and_preparing_notice() {
        let cfg = timeout_config();
        let runtime = Arc::new(Runtime::new(cfg));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let ticket = started(&runtime, &board);
        let mut ctx = context(&board, &notify, &lab_on);
        ctx.cold = true;
        let seen_deadline = Arc::new(Mutex::new(None));
        let recorded_deadline = Arc::clone(&seen_deadline);
        let before = Instant::now();
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![1]),
            move |_, deadline| {
                *recorded_deadline.lock().unwrap() = Some(deadline);
                std::thread::sleep(Duration::from_millis(120));
                Ok("warmed".to_owned())
            },
        );
        assert_eq!(outcome, Outcome::Copied);
        assert_eq!(board.text(), "warmed");
        assert!(seen_deadline.lock().unwrap().unwrap() >= before + cfg.cold_request_timeout);
        let notices = log.lock().unwrap().clone();
        assert!(notices.contains(&Message::Preparing));
        assert!(!notices.contains(&Message::Reading));
        assert_eq!(notices.last().copied(), Some(Message::Copied));
    }

    #[test]
    fn warm_request_times_out_at_request_timeout_and_emits_reading() {
        let runtime = Arc::new(Runtime::new(timeout_config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let ticket = started(&runtime, &board);
        let mut ctx = context(&board, &notify, &lab_on);
        ctx.cold = false;
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![1]),
            |_, _| {
                std::thread::sleep(Duration::from_millis(120));
                Ok("late".to_owned())
            },
        );
        assert_eq!(outcome, Outcome::TimedOut);
        assert_eq!(board.text(), "keep");
        let notices = log.lock().unwrap().clone();
        assert!(notices.contains(&Message::Reading));
        assert!(!notices.contains(&Message::Preparing));
        assert_eq!(notices.last().copied(), Some(Message::ReadFailed));
    }

    #[test]
    fn write_failure_keeps_text_for_explicit_retry() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("keep");
        board.set_write_failure(true);
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let outcome = run_text(&runtime, &board, &notify, &lab_on, "recognized");
        assert_eq!(outcome, Outcome::WriteFailed);
        assert_eq!(board.text(), "keep");
        assert_eq!(board.count(), 1);
        assert_eq!(last_notice(&log), Some(Message::NotCopied));
        board.set_write_failure(false);
        assert_eq!(runtime.recover(&board, &notify), RecoveryResult::Copied);
        assert_eq!(board.text(), "recognized");
        assert_eq!(last_notice(&log), Some(Message::Copied));
    }

    #[test]
    fn disappearing_selection_is_capture_unavailable() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let ticket = started(&runtime, &board);
        let recognized = Arc::new(AtomicBool::new(false));
        let called = Arc::clone(&recognized);
        let ctx = context(&board, &notify, &lab_on);
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Err(JobError::Capture),
            move |_, _| {
                called.store(true, Ordering::Release);
                Ok("unexpected".to_owned())
            },
        );
        assert_eq!(outcome, Outcome::CaptureUnavailable);
        assert!(!recognized.load(Ordering::Acquire));
        assert_eq!(board.text(), "keep");
        assert_eq!(last_notice(&log), Some(Message::ReadFailed));
    }

    #[test]
    fn newer_request_invalidates_a_stale_completion_silently() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let ticket = started(&runtime, &board);
        let invalidating = Arc::clone(&runtime);
        let ctx = context(&board, &notify, &lab_on);
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![1]),
            move |_, _| {
                invalidating.cancel();
                Ok("stale text".to_owned())
            },
        );
        assert_eq!(outcome, Outcome::Superseded);
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(board.text(), "keep");
        assert_eq!(board.count(), 1);
    }

    #[test]
    fn lab_turning_off_cancels_silently() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab = Arc::new(AtomicBool::new(true));
        let gate = {
            let lab = Arc::clone(&lab);
            move || lab.load(Ordering::Acquire)
        };
        let ticket = started(&runtime, &board);
        let closing = Arc::clone(&lab);
        let ctx = context(&board, &notify, &gate);
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![1]),
            move |_, _| {
                closing.store(false, Ordering::Release);
                Ok("recognized".to_owned())
            },
        );
        assert_eq!(outcome, Outcome::LabDisabled);
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(board.text(), "keep");
    }

    #[test]
    fn worker_limit_returns_busy_without_touching_clipboard() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let first = started(&runtime, &board);
        let second = started(&runtime, &board);
        let id = match runtime.begin(&board) {
            Begin::Busy { id } => id,
            Begin::Started(_) => panic!("third worker must be refused"),
        };
        let ctx = context(&board, &notify, &lab_on);
        let outcome = runtime.finish_early(id, Instant::now(), &ctx, (Outcome::Busy, None));
        assert_eq!(outcome, Outcome::Busy);
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(board.text(), "keep");
        drop(first);
        drop(second);
        let third = started(&runtime, &board);
        drop(third);
    }

    #[test]
    fn recovery_text_is_dropped_after_ttl_while_idle() {
        let runtime = Arc::new(Runtime::new(Config {
            recovery_ttl: Duration::from_millis(250),
            ..config()
        }));
        let board = Arc::new(FakeClipboard::new("older"));
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        let ticket = started(&runtime, &board);
        let newer = Arc::clone(&board);
        let ctx = context(&*board, &notify, &lab_on);
        let outcome = runtime.run_request(
            ticket,
            &ctx,
            || Ok(vec![1]),
            move |_, _| {
                newer.external_copy("newer");
                Ok("recognized text".to_owned())
            },
        );
        assert_eq!(outcome, Outcome::ClipboardConflict);
        assert!(runtime.recovery.entry_present());
        let wait_until = Instant::now() + Duration::from_secs(5);
        while runtime.recovery.entry_present() {
            assert!(
                Instant::now() < wait_until,
                "recovery text was not dropped after its TTL"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(board.text(), "newer");
        assert_eq!(runtime.recover(&*board, &notify), RecoveryResult::None);
        assert_eq!(last_notice(&log), Some(Message::NotCopied));
    }

    #[test]
    fn expired_recovery_is_discarded_without_touching_clipboard() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("keep");
        let (log, notify) = recorder();
        runtime
            .recovery
            .store(1, "stale", Instant::now(), Duration::ZERO);
        assert_eq!(runtime.recover(&board, &notify), RecoveryResult::None);
        assert_eq!(board.text(), "keep");
        assert_eq!(board.count(), 1);
        assert!(log.lock().unwrap().is_empty());
    }

    #[test]
    fn sequential_requests_each_deliver_their_own_text() {
        let runtime = Arc::new(Runtime::new(config()));
        let board = FakeClipboard::new("start");
        let (log, notify) = recorder();
        let lab_on = lab_gate();
        assert_eq!(
            run_text(&runtime, &board, &notify, &lab_on, "first"),
            Outcome::Copied
        );
        assert_eq!(board.text(), "first");
        assert_eq!(
            run_text(&runtime, &board, &notify, &lab_on, "second"),
            Outcome::Copied
        );
        assert_eq!(board.text(), "second");
        assert_eq!(*log.lock().unwrap(), vec![Message::Copied, Message::Copied]);
    }

    #[test]
    fn message_render_uses_shortcut_when_available() {
        assert_eq!(Message::Copied.render(None), "Text copied");
        assert_eq!(
            Message::NotCopied.render(Some("⌃⌥⌘3")),
            "Text not copied. Press ⌃⌥⌘3 to copy it."
        );
        assert_eq!(
            Message::NotCopied.render(None),
            "Text not copied. Use Copy Text (OCR) in the menu bar."
        );
        assert_eq!(
            Message::NotCopied.render(Some("")),
            "Text not copied. Use Copy Text (OCR) in the menu bar."
        );
    }

    #[test]
    fn not_copied_notice_lasts_longer() {
        assert_eq!(Message::NotCopied.duration(), Duration::from_secs(6));
        assert_eq!(Message::Preparing.duration(), Duration::from_secs(2));
        assert_eq!(
            Message::Preparing.render(None),
            "Preparing text recognition…"
        );
    }

    #[test]
    fn outcome_failure_classification_matches_log_levels() {
        let failures = [
            Outcome::CaptureUnavailable,
            Outcome::EncodeFailed,
            Outcome::RecognitionFailed,
            Outcome::TimedOut,
            Outcome::Busy,
            Outcome::WriteFailed,
            Outcome::SpawnFailed,
            Outcome::WorkerStopped,
        ];
        let info = [
            Outcome::Copied,
            Outcome::Empty,
            Outcome::ClipboardConflict,
            Outcome::LabDisabled,
            Outcome::Superseded,
        ];
        assert!(failures.into_iter().all(Outcome::is_failure));
        assert!(info.into_iter().all(|outcome| !outcome.is_failure()));
    }

    #[test]
    fn encode_and_stopped_failures_use_read_failed_notice() {
        assert_eq!(
            JobFailure::Encode.report(),
            (Outcome::EncodeFailed, Message::ReadFailed)
        );
        assert_eq!(
            JobFailure::Stopped.report(),
            (Outcome::WorkerStopped, Message::ReadFailed)
        );
    }
}
