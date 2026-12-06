use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::log::scrawl_log;
use crate::model::{
    CaptureMode, InteractionEvent, RgbaFrame, SCALE, Stroke, TargetFrame, TargetInfo,
};

#[path = "capture/candidates.rs"]
mod candidates;
pub use candidates::CandidateBuffer;
#[cfg(target_os = "macos")]
#[path = "capture/macos_recording.rs"]
mod macos_recording;
#[cfg_attr(target_os = "macos", path = "capture/macos.rs")]
#[cfg_attr(target_os = "windows", path = "capture/windows.rs")]
#[cfg_attr(target_os = "linux", path = "capture/linux.rs")]
mod platform;
pub use platform::*;

pub const FRAME_SAMPLE_INTERVAL: Duration = Duration::from_millis(220);
/// Candidate frames only feed scene diffs and keyframe selection; the keyframes themselves are
/// decoded from `recording.mp4` at full size afterwards.
pub const CANDIDATE_EDGE: f64 = 480.0;
/// Without a recording to decode from, the candidates are the keyframes, so keep them sharper.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) const CANDIDATE_EDGE_NO_VIDEO: f64 = 1280.0;
/// The candidates' memory ceiling, however long the capture runs.
pub const CANDIDATE_BUDGET_BYTES: usize = 384 << 20;

/// What a finished screen capture leaves behind.
pub struct ScreenRecording {
    /// Small candidate frames for keyframe selection (see `CANDIDATE_EDGE`).
    pub frames: Vec<RgbaFrame>,
    /// The movie, which may still be finishing: only what reads it waits ([`Movie::wait`]).
    pub video: Option<Movie>,
    pub duration_ms: u64,
    /// Why there is no picture of the screen, when no frame was recorded: the summary says so
    /// instead of showing anything.
    pub no_screen: Option<String>,
}

/// Why a screen capture recorded no frame: what the screen source said, or the platform's reason.
pub fn no_screen_reason(failure: Option<String>) -> String {
    match failure {
        Some(why) => why,
        None if screen_capture_usable(false) => "the screen recorded no frames".into(),
        None => format!("Screen Recording is off for {}", host_app_name()),
    }
}

fn host_app_name() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
        .unwrap_or(&exe)
        .file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "this app".into())
}

impl ScreenRecording {
    /// Blocks until nothing writes the movie any more, so its bundle can be removed.
    pub fn discard(self) {
        if let Some(movie) = self.video {
            let _ = movie.wait();
        }
    }
}

/// A screen capture's movie. On macOS its file is still being finished when the capture stops.
pub struct Movie {
    path: PathBuf,
    state: MovieState,
}

enum MovieState {
    Written {
        offset_ms: u64,
    },
    #[cfg(target_os = "macos")]
    Finishing(platform::FinishingMovie),
}

impl Movie {
    /// A movie already written, starting `offset_ms` into the capture (on the frames' clock).
    pub fn written(path: PathBuf, offset_ms: u64) -> Self {
        Self {
            path,
            state: MovieState::Written { offset_ms },
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn finishing(path: PathBuf, finishing: platform::FinishingMovie) -> Self {
        Self {
            path,
            state: MovieState::Finishing(finishing),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn offset_hint_ms(&self) -> u64 {
        match &self.state {
            MovieState::Written { offset_ms } => *offset_ms,
            #[cfg(target_os = "macos")]
            MovieState::Finishing(finishing) => finishing.offset_hint_ms(),
        }
    }

    /// Blocks until the movie is finished. Returns its path and when it starts on the frames'
    /// clock, or `None` when nothing playable was left.
    pub fn wait(self) -> Option<(PathBuf, u64)> {
        let offset_ms = match self.state {
            MovieState::Written { offset_ms } => Some(offset_ms),
            #[cfg(target_os = "macos")]
            MovieState::Finishing(finishing) => finishing.wait(),
        }?;
        let written = self
            .path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0);
        written.then_some((self.path, offset_ms))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Recording,
    Stopping,
    Transcribing,
    Rendering,
    Writing,
    Done,
    Cancelled,
    Failed,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Stopping => "stopping",
            Self::Transcribing => "transcribing",
            Self::Rendering => "rendering",
            Self::Writing => "writing",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

/// Live engine events emitted by the capture subsystem and iPhone mirror.
#[derive(Clone, Debug)]
pub enum Event {
    CaptureShortcut,
    PasteLatestShortcut,
    RequestSnapshot,
    /// The iPhone mirror ended on its own (unplugged, never found, or access denied).
    PhoneEnded,
    /// Lifecycle progress of an active or finishing capture.
    Progress {
        bundle: PathBuf,
        stage: Stage,
    },
    IngestedBundle {
        dir: PathBuf,
        bundle: Box<crate::model::ScrawlBundle>,
        status: Option<String>,
    },
    Delivered {
        dir: PathBuf,
        delivery: crate::delivery::Delivery,
    },
}

#[derive(Clone, Debug, Default)]
pub struct OwnWindows {
    /// Window IDs excluded from ScreenCaptureKit / Windows.Graphics.Capture recordings.
    pub excluded: Vec<u32>,
    /// Click-through window IDs (such as the ink overlay) ignored when checking whether a click
    /// landed on the host's own UI.
    pub passthrough: Vec<u32>,
    /// Set, the recording shows the host's own windows.
    pub recorded: Arc<AtomicBool>,
}

/// What the host provides. Every method has a default except `emit`; `emit` and `log` must return
/// without blocking.
pub trait Host: Send + Sync + 'static {
    fn emit(&self, event: Event);
    fn log(&self, line: &str) {
        scrawl_log(line);
    }
    fn metric(&self, name: &str, ms: f64) {
        crate::log::record_metric(name, ms);
    }
    fn clipboard(&self) -> Option<&dyn crate::handoff::Clipboard> {
        None
    }
    fn own_windows(&self) -> OwnWindows {
        OwnWindows::default()
    }
}

pub struct ChannelHost {
    sender: flume::Sender<Event>,
}

impl ChannelHost {
    pub fn new(sender: flume::Sender<Event>) -> Self {
        Self { sender }
    }
}

impl Host for ChannelHost {
    fn emit(&self, event: Event) {
        let _ = self.sender.try_send(event);
    }
}

pub trait ConfigSource: Send + Sync {
    fn engine_config(&self) -> Result<crate::handoff::EngineConfig>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultConfigSource;

impl ConfigSource for DefaultConfigSource {
    fn engine_config(&self) -> Result<crate::handoff::EngineConfig> {
        Ok(crate::handoff::engine_config())
    }
}

#[derive(Clone, Debug, Default)]
pub enum Target {
    #[default]
    ActiveDisplay,
    Screen(TargetInfo),
    Phone {
        device: Option<String>,
        name: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AudioIn {
    /// No engine-managed microphone stream; the host passes `Option<RecordedAudio>` to `finish`.
    #[default]
    External,
    /// No audio at all.
    None,
    /// Built-in microphone narration (used for phone mirror when requested).
    Microphone,
}

/// How a screen capture's movie is recorded (macOS; elsewhere always compact).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MovieQuality {
    #[default]
    Compact,
    Full(MovieSize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieSize {
    pub one_x: bool,
    pub long_edge: Option<u32>,
    pub fps: u32,
    pub quality: u8,
    pub system_audio: bool,
}

impl Default for MovieSize {
    fn default() -> Self {
        Self {
            one_x: false,
            long_edge: None,
            fps: 60,
            quality: 70,
            system_audio: false,
        }
    }
}

impl MovieSize {
    pub fn long_edge_for(self, points: (f64, f64)) -> Option<u32> {
        let longest = points.0.max(points.1);
        let one_x =
            (self.one_x && longest.is_finite() && longest >= 1.0).then(|| longest.round() as u32);
        match (one_x, self.long_edge) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}

mod start;
mod token;
pub use start::Start;
pub use token::{OutputBounds, PortalToken};

#[derive(Clone, Debug, Default)]
pub struct RouteContext {
    pub front_bundle_id: Option<String>,
    pub captured_bundle_id: Option<String>,
    pub app_pid: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct Finished {
    pub dir: PathBuf,
    pub bundle: crate::model::ScrawlBundle,
    pub summary: String,
    pub words: usize,
    pub duration_ms: u64,
    pub route_hint: RouteContext,
    pub gaps: usize,
    pub missing_transcript: Option<String>,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn clean_label(input: &str) -> String {
    let squashed = input.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = squashed.trim();
    if trimmed.chars().count() > 44 {
        let prefix: String = trimmed.chars().take(43).collect();
        format!("{}…", prefix.trim_end())
    } else {
        trimmed.to_string()
    }
}

/// Which display to record: the one under `point`, else the one holding the focused window's
/// centre, else the first. Frames and points are global, top-left origin.
pub fn pick_display(
    displays: &[[f64; 4]],
    point: Option<[f64; 2]>,
    focused: Option<[f64; 4]>,
) -> usize {
    let inside = |p: [f64; 2]| {
        displays
            .iter()
            .position(|&[x, y, w, h]| p[0] >= x && p[0] < x + w && p[1] >= y && p[1] < y + h)
    };
    point
        .and_then(inside)
        .or_else(|| focused.and_then(|[x, y, w, h]| inside([x + w / 2.0, y + h / 2.0])))
        .unwrap_or(0)
}

pub fn selectable_window_at(windows: &[TargetInfo], x: f64, y: f64) -> Option<&TargetInfo> {
    windows.iter().find(|window| {
        let f = window.frame;
        x >= f.x && x <= f.x + f.width && y >= f.y && y <= f.y + f.height
    })
}

/// Resolves region metadata from the picker's snapshot, without another SCK query.
pub fn region_target(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    windows: &[TargetInfo],
) -> TargetInfo {
    let mid_x = x + width * 0.5;
    let mid_y = y + height * 0.5;
    let hit = selectable_window_at(windows, mid_x, mid_y);
    let frontmost = frontmost_app_info();
    let screens = crate::screens::displays();
    let (display_id, scale, [x, y, width, height]) = crate::screens::area_on_display_min(
        &screens,
        [x, y, width, height],
        cfg!(target_os = "windows"),
    )
    .map_or_else(
        || {
            let min = crate::screens::MIN_AREA;
            let rect = [x, y, width.max(min), height.max(min)];
            (main_display_id(), MAX_CAPTURE_SCALE, rect)
        },
        |(i, rect)| (screens[i].id, screens[i].scale, rect),
    );
    TargetInfo {
        mode: CaptureMode::Region,
        app: hit
            .and_then(|window| window.app.clone())
            .or_else(|| frontmost.as_ref().map(|(_, name, _)| name.clone())),
        bundle_id: hit
            .and_then(|window| window.bundle_id.clone())
            .or_else(|| frontmost.and_then(|(_, _, bid)| bid)),
        window_title: hit.and_then(|window| window.window_title.clone()),
        window_id: None,
        display_id,
        frame: TargetFrame {
            x,
            y,
            width,
            height,
            scale,
        },
    }
}

pub fn capture_size(target: &TargetInfo, long_edge: f64) -> (u32, u32) {
    let max_dim = target.frame.width.max(target.frame.height).max(1.0);
    let native = target.frame.scale.clamp(1.0, MAX_CAPTURE_SCALE);
    let scale = (long_edge / max_dim).min(native);
    (
        ((target.frame.width * scale).round() as u32).max(48) & !1,
        ((target.frame.height * scale).round() as u32).max(48) & !1,
    )
}

pub(crate) struct Sampler {
    pub target: TargetInfo,
    pub video_output_path: Option<PathBuf>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub movie_quality: MovieQuality,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub portal_token: PortalToken,
    #[cfg_attr(any(target_os = "windows", target_os = "linux"), allow(dead_code))]
    pub excluded_window_ids: Arc<Mutex<Vec<u32>>>,
    #[cfg_attr(any(target_os = "windows", target_os = "linux"), allow(dead_code))]
    pub own_windows_recorded: Arc<AtomicBool>,
    pub started_at: Instant,
    #[cfg(target_os = "macos")]
    pub started_host: capture_core::HostTime,
    pub stopping: Arc<AtomicBool>,
    pub urgent: Arc<AtomicBool>,
    pub frames: Arc<Mutex<CandidateBuffer>>,
    pub failure: Arc<Mutex<Option<String>>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub sample_candidates: bool,
    #[cfg(target_os = "windows")]
    pub video_offset_ms: Arc<AtomicU64>,
}

pub struct ScreenCaptureSession {
    started_at: Instant,
    stopping: Arc<AtomicBool>,
    urgent_snapshot: Arc<AtomicBool>,
    frames: Arc<Mutex<CandidateBuffer>>,
    failure: Arc<Mutex<Option<String>>>,
    sampler_thread: Option<JoinHandle<Option<Movie>>>,
    _recording: crate::retention::Recording,
}

impl ScreenCaptureSession {
    pub fn start(
        target: TargetInfo,
        video_output_path: Option<PathBuf>,
        excluded_window_ids: Arc<Mutex<Vec<u32>>>,
    ) -> Self {
        Self::start_with_budget(
            target,
            video_output_path,
            excluded_window_ids,
            Arc::default(),
            CANDIDATE_BUDGET_BYTES,
            MovieQuality::Compact,
            PortalToken::None,
            None,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_with_budget(
        target: TargetInfo,
        video_output_path: Option<PathBuf>,
        excluded_window_ids: Arc<Mutex<Vec<u32>>>,
        own_windows_recorded: Arc<AtomicBool>,
        budget_bytes: usize,
        movie_quality: MovieQuality,
        portal_token: PortalToken,
        t0_boot_ns: Option<u64>,
        sample_candidates: bool,
    ) -> Self {
        let now_boot_ns = boot_time_ns();
        let started_at = t0_boot_ns
            .and_then(|t0| {
                Instant::now().checked_sub(Duration::from_nanos(now_boot_ns.saturating_sub(t0)))
            })
            .unwrap_or_else(Instant::now);
        #[cfg(target_os = "macos")]
        let started_host = t0_boot_ns
            .map(capture_core::HostTime::from_nanos)
            .unwrap_or_else(capture_core::HostTime::now);
        let stopping = Arc::new(AtomicBool::new(false));
        let urgent_snapshot = Arc::new(AtomicBool::new(true));
        let frames = Arc::new(Mutex::new(CandidateBuffer::new(budget_bytes)));

        let thread_stopping = Arc::clone(&stopping);
        let thread_urgent = Arc::clone(&urgent_snapshot);
        let thread_frames = Arc::clone(&frames);
        let failure = Arc::new(Mutex::new(None));
        let thread_failure = Arc::clone(&failure);
        let sampler_target = target;
        let sampler_thread = thread::Builder::new()
            .name("scrawl-frame-sampler".into())
            .spawn(move || {
                platform::run_sampler(Sampler {
                    target: sampler_target,
                    video_output_path,
                    movie_quality,
                    portal_token,
                    excluded_window_ids,
                    own_windows_recorded,
                    started_at,
                    #[cfg(target_os = "macos")]
                    started_host,
                    stopping: thread_stopping,
                    urgent: thread_urgent,
                    frames: thread_frames,
                    failure: thread_failure,
                    sample_candidates,
                    #[cfg(target_os = "windows")]
                    video_offset_ms: Arc::new(AtomicU64::new(0)),
                })
            })
            .ok();

        Self {
            started_at,
            stopping,
            urgent_snapshot,
            frames,
            failure,
            sampler_thread,
            _recording: crate::retention::Recording::start(),
        }
    }

    pub fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn request_immediate_frame(&self) {
        self.urgent_snapshot.store(true, Ordering::Release);
        if let Some(ref handle) = self.sampler_thread {
            handle.thread().unpark();
        }
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    pub fn stop(mut self) -> ScreenRecording {
        let duration_ms = self.elapsed_ms();
        self.stopping.store(true, Ordering::Release);
        let video = self
            .sampler_thread
            .take()
            .and_then(|handle| {
                handle.thread().unpark();
                handle.join().ok()
            })
            .flatten();
        let buffer = std::mem::replace(
            &mut *self
                .frames
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            CandidateBuffer::new(0),
        );
        let frames = buffer.into_frames();
        let no_screen =
            (video.is_none() && frames.is_empty()).then(|| no_screen_reason(self.failure()));
        ScreenRecording {
            frames,
            video,
            duration_ms: duration_ms.max(100),
            no_screen,
        }
    }
}

impl Drop for ScreenCaptureSession {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(handle) = self.sampler_thread.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

static CLOCK_NS: OnceLock<fn() -> u64> = OnceLock::new();

/// Installs the host's monotonic nanosecond clock (`CaptureInstant::now().as_nanos()`) so
/// `boot_time_ns()` shares the exact epoch of audio and input timestamps on every platform.
pub fn set_clock(now_ns: fn() -> u64) {
    let _ = CLOCK_NS.set(now_ns);
}

/// Monotonic boot-time nanoseconds shared with audio and input timestamps.
pub fn boot_time_ns() -> u64 {
    if let Some(clock) = CLOCK_NS.get() {
        return clock();
    }
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        struct MachTimebaseInfo {
            numer: u32,
            denom: u32,
        }
        unsafe extern "C" {
            fn mach_absolute_time() -> u64;
            fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
        }
        static TIMEBASE: OnceLock<(u32, u32)> = OnceLock::new();
        let &(numer, denom) = TIMEBASE.get_or_init(|| {
            let mut info = MachTimebaseInfo { numer: 0, denom: 0 };
            let status = unsafe { mach_timebase_info(&mut info) };
            if status == 0 && info.denom != 0 {
                (info.numer, info.denom)
            } else {
                (1, 1)
            }
        });
        let ticks = unsafe { mach_absolute_time() };
        let nanos = u128::from(ticks) * u128::from(numer) / u128::from(denom);
        u64::try_from(nanos).unwrap_or(u64::MAX)
    }
    #[cfg(target_os = "linux")]
    {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) } == 0 {
            (ts.tv_sec.max(0) as u64)
                .saturating_mul(1_000_000_000)
                .saturating_add(ts.tv_nsec.max(0) as u64)
        } else {
            static EPOCH: OnceLock<Instant> = OnceLock::new();
            EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
        }
    }
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::Performance::{
            QueryPerformanceCounter, QueryPerformanceFrequency,
        };
        let (mut now, mut freq) = (0_i64, 1_i64);
        unsafe {
            let _ = QueryPerformanceCounter(&mut now);
            let _ = QueryPerformanceFrequency(&mut freq);
        }
        let ns = (now.max(0) as u128) * 1_000_000_000 / (freq.max(1) as u128);
        u64::try_from(ns).unwrap_or(u64::MAX)
    }
}

#[derive(Clone, Debug)]
pub struct InkSnapshot {
    pub target: TargetFrame,
    pub strokes: Vec<Stroke>,
    pub live: Option<Stroke>,
    pub laser: Option<Stroke>,
    pub glow: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    ButtonDown {
        t_ms: u64,
        x: f64,
        y: f64,
        right: bool,
        shift_only: bool,
    },
    ButtonUp {
        t_ms: u64,
        x: f64,
        y: f64,
        right: bool,
        shift_only: bool,
    },
    Scroll {
        t_ms: u64,
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    Move {
        t_ms: u64,
        x: f64,
        y: f64,
        shift_only: bool,
    },
    Laser {
        t_ms: u64,
        x: f64,
        y: f64,
    },
    KeyChord {
        t_ms: u64,
        shortcut: String,
    },
    Flag {
        t_ms: u64,
    },
}

/// Whether `shift` is held alone without other modifiers and is not left over from a multi-modifier
/// chord (such as the capture shortcut `⌥⇧S`) before `shift` was released.
pub fn pure_shift_state(
    shift: bool,
    other_modifiers: bool,
    await_shift_release: &mut bool,
) -> bool {
    if !shift {
        *await_shift_release = false;
    } else if other_modifiers {
        *await_shift_release = true;
    }
    shift && !other_modifiers && !*await_shift_release
}

#[derive(Clone)]
pub struct InputSink {
    telemetry: Arc<SharedCaptureTelemetry>,
}

impl Default for InputSink {
    fn default() -> Self {
        let (tx, _rx) = flume::unbounded();
        Self {
            telemetry: SharedCaptureTelemetry::new(tx),
        }
    }
}

impl InputSink {
    pub fn new(telemetry: Arc<SharedCaptureTelemetry>) -> Self {
        Self { telemetry }
    }

    pub fn telemetry(&self) -> &Arc<SharedCaptureTelemetry> {
        &self.telemetry
    }

    pub fn send(&self, event: InputEvent) {
        self.telemetry.handle_input(event);
    }

    pub fn button_down(&self, t_ms: u64, x: f64, y: f64, right: bool, shift_only: bool) {
        self.send(InputEvent::ButtonDown {
            t_ms,
            x,
            y,
            right,
            shift_only,
        });
    }

    pub fn button_up(&self, t_ms: u64, x: f64, y: f64, right: bool, shift_only: bool) {
        self.send(InputEvent::ButtonUp {
            t_ms,
            x,
            y,
            right,
            shift_only,
        });
    }

    pub fn pointer_down(&self, t_ms: u64, x: f64, y: f64) {
        let shift_only = self.telemetry.shift_held.load(Ordering::Acquire);
        self.button_down(t_ms, x, y, false, shift_only);
    }

    pub fn pointer_up(&self, t_ms: u64, x: f64, y: f64, right: bool) {
        let shift_only = self.telemetry.shift_held.load(Ordering::Acquire);
        self.button_up(t_ms, x, y, right, shift_only);
    }

    pub fn shift_down(&self, t_ms: u64, x: f64, y: f64) {
        self.button_down(t_ms, x, y, false, true);
    }

    pub fn shift_up(&self) -> bool {
        self.telemetry.shift_up()
    }

    pub fn scroll(&self, t_ms: u64, x: f64, y: f64, dx: f64, dy: f64) {
        self.send(InputEvent::Scroll { t_ms, x, y, dx, dy });
    }

    pub fn ink(&self, t_ms: u64, x: f64, y: f64, shift_held: bool) {
        self.send(InputEvent::Move {
            t_ms,
            x,
            y,
            shift_only: shift_held,
        });
    }

    pub fn laser(&self, t_ms: u64, x: f64, y: f64) {
        self.send(InputEvent::Laser { t_ms, x, y });
    }

    pub fn key_chord(&self, t_ms: u64, shortcut: impl Into<String>) {
        self.send(InputEvent::KeyChord {
            t_ms,
            shortcut: shortcut.into(),
        });
    }

    pub fn flag(&self, t_ms: u64) {
        self.send(InputEvent::Flag { t_ms });
    }

    pub fn snapshot(&self) -> InkSnapshot {
        self.telemetry.ink_snapshot()
    }
}

type DragStart = (u64, f32, f32, Option<String>, TargetFrame);

fn unpoison<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct SharedCaptureTelemetry {
    pub active: AtomicBool,
    pub selecting: AtomicBool,
    pub shift_held: AtomicBool,
    pub capture_mode: AtomicU64,
    pub started_at: Mutex<Instant>,
    pub started_at_boot_ns: AtomicU64,
    pub picker_started_at: Mutex<Instant>,
    pub picker_rect: Mutex<Option<([f32; 4], u8)>>,
    pub target_frame: Mutex<TargetFrame>,
    pub pointer_screen: Mutex<[f32; 2]>,
    pub events: Mutex<Vec<InteractionEvent>>,
    pub strokes: Mutex<Vec<Stroke>>,
    pub flags: Mutex<Vec<u64>>,
    pub active_laser: Mutex<Option<Stroke>>,
    pub live_ink: Mutex<Option<Stroke>>,
    pub excluded_window_ids: Arc<Mutex<Vec<u32>>>,
    pub window_log_request: Arc<AtomicBool>,
    pub ui_sender: flume::Sender<Event>,
    pub passthrough_window_ids: Mutex<Vec<u32>>,
    capture_source_pid: AtomicI32,
    scrawl_hit: Mutex<Option<(Instant, f64, f64, bool)>>,
    pub start_glow: AtomicBool,
    drag_start: Mutex<Option<DragStart>>,
    shift_press: Mutex<Option<(u64, f64, f64, TargetFrame)>>,
    session_id: AtomicU64,
}

impl SharedCaptureTelemetry {
    pub fn new(ui_sender: flume::Sender<Event>) -> Arc<Self> {
        Arc::new(Self {
            active: AtomicBool::new(false),
            selecting: AtomicBool::new(false),
            shift_held: AtomicBool::new(false),
            capture_mode: AtomicU64::new(0),
            started_at: Mutex::new(Instant::now()),
            started_at_boot_ns: AtomicU64::new(boot_time_ns()),
            picker_started_at: Mutex::new(Instant::now()),
            picker_rect: Mutex::new(None),
            target_frame: Mutex::new(TargetFrame {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
                scale: 2.0,
            }),
            pointer_screen: Mutex::new([0.0, 0.0]),
            events: Mutex::new(Vec::new()),
            strokes: Mutex::new(Vec::new()),
            flags: Mutex::new(Vec::new()),
            active_laser: Mutex::new(None),
            live_ink: Mutex::new(None),
            excluded_window_ids: Arc::new(Mutex::new(Vec::new())),
            window_log_request: Arc::new(AtomicBool::new(false)),
            ui_sender,
            passthrough_window_ids: Mutex::new(Vec::new()),
            capture_source_pid: AtomicI32::new(0),
            scrawl_hit: Mutex::new(None),
            start_glow: AtomicBool::new(false),
            drag_start: Mutex::new(None),
            shift_press: Mutex::new(None),
            session_id: AtomicU64::new(0),
        })
    }

    pub fn set_capture_mode(&self, mode: CaptureMode) {
        let code = match mode {
            CaptureMode::Display => 0,
            CaptureMode::Region => 1,
            CaptureMode::Window => 2,
            CaptureMode::Device => 3,
        };
        self.capture_mode.store(code, Ordering::Release);
    }

    pub fn set_picker_rect(&self, rect: Option<([f32; 4], u8)>) {
        *unpoison(&self.picker_rect) = rect;
    }

    pub fn started_at_boot_ns(&self) -> u64 {
        self.started_at_boot_ns.load(Ordering::Acquire)
    }

    pub fn reset_for_session(&self, frame: TargetFrame) {
        self.reset_for_session_at(frame, None);
    }

    pub fn reset_for_session_at(&self, frame: TargetFrame, t0_boot_ns: Option<u64>) -> u64 {
        let session_id = self.session_id.fetch_add(1, Ordering::AcqRel) + 1;
        self.selecting.store(false, Ordering::Release);
        *unpoison(&self.picker_rect) = None;
        let now_boot_ns = boot_time_ns();
        let boot_ns = t0_boot_ns.unwrap_or(now_boot_ns);
        self.started_at_boot_ns.store(boot_ns, Ordering::Release);
        let started_instant = Instant::now()
            .checked_sub(Duration::from_nanos(now_boot_ns.saturating_sub(boot_ns)))
            .unwrap_or_else(Instant::now);
        *unpoison(&self.started_at) = started_instant;
        *unpoison(&self.target_frame) = frame;
        unpoison(&self.events).clear();
        unpoison(&self.strokes).clear();
        unpoison(&self.flags).clear();
        *unpoison(&self.active_laser) = None;
        *unpoison(&self.live_ink) = None;
        *unpoison(&self.drag_start) = None;
        *unpoison(&self.shift_press) = None;
        unpoison(&self.excluded_window_ids).clear();
        self.shift_held.store(false, Ordering::Release);
        self.window_log_request.store(false, Ordering::Release);
        self.active.store(true, Ordering::Release);
        session_id
    }

    pub fn elapsed_ms(&self) -> u64 {
        unpoison(&self.started_at).elapsed().as_millis() as u64
    }

    pub fn contains_screen_point(&self, screen_x: f64, screen_y: f64) -> bool {
        let frame = *unpoison(&self.target_frame);
        frame.width >= 16.0
            && frame.height >= 16.0
            && frame.x > -10_000.0
            && screen_x >= frame.x
            && screen_x <= frame.x + frame.width
            && screen_y >= frame.y
            && screen_y <= frame.y + frame.height
    }

    pub fn pointer_down(&self, t_ms: u64, screen_x: f64, screen_y: f64) {
        if !self.contains_screen_point(screen_x, screen_y) {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let raw = objc2::rc::autoreleasepool(|_| crate::windows::raw_windows());
            if crate::windows::system_prompt_at(&raw, screen_x, screen_y) {
                return;
            }
        }
        let (nx, ny, _, _) = self.normalize_point(screen_x, screen_y);
        self.window_log_request.store(true, Ordering::Release);
        let start_frame = *unpoison(&self.target_frame);
        *unpoison(&self.drag_start) = Some((t_ms, nx, ny, None, start_frame));
    }

    pub fn pointer_up(&self, t_ms: u64, screen_x: f64, screen_y: f64, right: bool) {
        let Some((t0, x0, y0, start_label, start_frame)) = unpoison(&self.drag_start).take() else {
            return;
        };
        let end_frame = *unpoison(&self.target_frame);
        if !same_target_frame(start_frame, end_frame) {
            return;
        }
        let (nx, ny, fw, fh) = self.normalize_point(screen_x, screen_y);
        let dist_px = ((nx - x0) * fw as f32).hypot((ny - y0) * fh as f32);
        let _ = self.ui_sender.try_send(Event::RequestSnapshot);
        let event = if dist_px < CLICK_SLOP_PT {
            InteractionEvent::Click {
                t: t0,
                x: x0,
                y: y0,
                button: Some(if right { "right" } else { "left" }.into()),
                label: start_label,
                role: None,
            }
        } else {
            InteractionEvent::Drag {
                t: t0,
                t1: t_ms,
                x0,
                y0,
                x1: nx,
                y1: ny,
                label: start_label,
                button: None,
                path: Vec::new(),
            }
        };
        unpoison(&self.events).push(event);
    }

    pub fn shift_down(&self, t_ms: u64, screen_x: f64, screen_y: f64) {
        if !self.contains_screen_point(screen_x, screen_y) {
            return;
        }
        let frame = *unpoison(&self.target_frame);
        *unpoison(&self.shift_press) = Some((t_ms, screen_x, screen_y, frame));
    }

    pub fn shift_up(&self) -> bool {
        unpoison(&self.shift_press).take().is_some()
    }

    #[cfg_attr(any(target_os = "windows", target_os = "linux"), allow(dead_code))]
    pub fn set_capture_source_pid(&self, pid: u32) {
        self.capture_source_pid
            .store(i32::try_from(pid).unwrap_or(0), Ordering::Release);
    }

    fn on_scrawl_window(&self, x: f64, y: f64) -> bool {
        let mut hit = unpoison(&self.scrawl_hit);
        if let Some((at, hx, hy, on)) = *hit
            && at.elapsed() < Duration::from_millis(250)
            && (hx - x).abs() <= 2.0
            && (hy - y).abs() <= 2.0
        {
            return on;
        }
        let on = self.scrawl_window_in(
            &platform::raw_windows_now(),
            x,
            y,
            platform::is_helper_process,
        );
        *hit = Some((Instant::now(), x, y, on));
        on
    }

    fn scrawl_window_in(
        &self,
        windows: &[crate::windows::RawWindow],
        x: f64,
        y: f64,
        is_helper: impl Fn(i32) -> bool,
    ) -> bool {
        let passthrough = unpoison(&self.passthrough_window_ids).clone();
        let excluded = unpoison(&self.excluded_window_ids).clone();
        let source = self.capture_source_pid.load(Ordering::Acquire);
        on_own_window(windows, (x, y), &passthrough, &excluded, source, is_helper)
    }

    /// Normalizes global coordinates `(screen_x, screen_y)` into `[0, 1]` and returns logical
    /// point dimensions `(fw, fh)` so stroke/click thresholds remain DPI-invariant on Windows.
    pub fn normalize_point(&self, screen_x: f64, screen_y: f64) -> (f32, f32, u32, u32) {
        let frame = *unpoison(&self.target_frame);
        let nx = ((screen_x - frame.x) / frame.width.max(1.0)).clamp(0.0, 1.0) as f32;
        let ny = ((screen_y - frame.y) / frame.height.max(1.0)).clamp(0.0, 1.0) as f32;
        let (lw, lh) = frame.logical_size();
        (
            nx,
            ny,
            lw.round().max(1.0) as u32,
            lh.round().max(1.0) as u32,
        )
    }

    pub fn finish_active_laser(&self, _ax_point: Option<(f64, f64)>) {
        if let Some(mut laser) = unpoison(&self.active_laser).take()
            && !laser.pts.is_empty()
        {
            if let Some(last) = laser.pts.as_chunks::<3>().0.last() {
                let lx = last[0] as f32 / SCALE as f32;
                let ly = last[1] as f32 / SCALE as f32;
                laser.t1 = laser.t0.saturating_add(last[2].max(0) as u64);
                unpoison(&self.events).push(InteractionEvent::Point {
                    t: laser.t1,
                    x: lx,
                    y: ly,
                    label: None,
                });
            }
            unpoison(&self.strokes).push(laser);
        }
    }

    pub fn finish_session(&self) -> (Vec<InteractionEvent>, Vec<Stroke>) {
        self.active.store(false, Ordering::Release);
        self.selecting.store(false, Ordering::Release);
        *unpoison(&self.drag_start) = None;
        *unpoison(&self.shift_press) = None;
        self.finish_active_laser(None);
        if let Some(ink) = unpoison(&self.live_ink).take()
            && is_real_ink(&ink)
        {
            unpoison(&self.strokes).push(ink);
        }
        let events = std::mem::take(&mut *unpoison(&self.events));
        let strokes = std::mem::take(&mut *unpoison(&self.strokes));
        (events, strokes)
    }

    pub fn handle_input(&self, event: InputEvent) {
        self.handle_input_with(event, |x, y| self.on_scrawl_window(x, y));
    }

    pub fn handle_input_with(&self, event: InputEvent, on_own_window: impl Fn(f64, f64) -> bool) {
        match event {
            InputEvent::ButtonDown {
                t_ms,
                x,
                y,
                right,
                shift_only,
            } => {
                if !on_own_window(x, y) {
                    if !shift_only {
                        self.pointer_down(t_ms, x, y);
                    } else if !right {
                        self.shift_down(t_ms, x, y);
                    }
                }
            }
            InputEvent::ButtonUp {
                t_ms,
                x,
                y,
                right,
                shift_only,
            } => {
                let shift_press = !right && self.shift_up();
                if !shift_press && !shift_only {
                    self.pointer_up(t_ms, x, y, right);
                }
            }
            InputEvent::Scroll { t_ms, x, y, dx, dy } => {
                if (dx.abs() > 0.0 || dy.abs() > 0.0) && !on_own_window(x, y) {
                    self.scroll_at(t_ms, x, y, dx as f32, dy as f32);
                }
            }
            InputEvent::Move {
                t_ms,
                x,
                y,
                shift_only,
            } => {
                *unpoison(&self.pointer_screen) = [x as f32, y as f32];
                self.track_ink_at(t_ms, (x, y), shift_only);
            }
            InputEvent::Laser { t_ms, x, y } => {
                self.laser_at(t_ms, x, y);
            }
            InputEvent::KeyChord { t_ms, shortcut } => {
                self.key_chord(t_ms, shortcut);
            }
            InputEvent::Flag { t_ms } => {
                self.flag_at(t_ms);
            }
        }
    }

    pub fn key_chord(&self, t_ms: u64, shortcut: String) {
        self.window_log_request.store(true, Ordering::Release);
        unpoison(&self.events).push(InteractionEvent::Key { t: t_ms, shortcut });
    }

    pub fn scroll_at(&self, t_ms: u64, screen_x: f64, screen_y: f64, dx: f32, dy: f32) {
        if (dx.abs() > 0.0 || dy.abs() > 0.0) && self.contains_screen_point(screen_x, screen_y) {
            let (nx, ny, _, _) = self.normalize_point(screen_x, screen_y);
            let mut events = unpoison(&self.events);
            if let Some(InteractionEvent::Scroll {
                t,
                x,
                y,
                dx: px,
                dy: py,
                label: None,
            }) = events.last_mut()
                && t_ms >= *t
                && t_ms - *t < crate::sketch::SCROLL_COALESCE_MS
            {
                (*t, *x, *y) = (t_ms, nx, ny);
                *px += dx;
                *py += dy;
                return;
            }
            events.push(InteractionEvent::Scroll {
                t: t_ms,
                x: nx,
                y: ny,
                dx,
                dy,
                label: None,
            });
        }
    }

    pub fn track_ink_at(&self, t_ms: u64, (x, y): (f64, f64), shift_held: bool) {
        let prev = self.shift_held.load(Ordering::Acquire) || unpoison(&self.live_ink).is_some();
        track_shift_ink_at(self, t_ms, (x, y), shift_held, prev);
    }

    pub fn laser_at(&self, t_ms: u64, screen_x: f64, screen_y: f64) {
        if !self.contains_screen_point(screen_x, screen_y) {
            return;
        }
        let (nx, ny, fw, fh) = self.normalize_point(screen_x, screen_y);
        let sx = (nx * SCALE as f32).round() as i32;
        let sy = (ny * SCALE as f32).round() as i32;
        let mut guard = unpoison(&self.active_laser);
        let stroke = guard.get_or_insert_with(|| Stroke {
            t0: t_ms,
            t1: t_ms,
            fw,
            fh,
            on: None,
            pin: None,
            laser: true,
            pts: Vec::new(),
        });
        let dt = t_ms.saturating_sub(stroke.t0) as i32;
        if stroke.pts.len() / 3 < 2_400 {
            stroke.pts.extend_from_slice(&[sx, sy, dt]);
            stroke.t1 = t_ms;
        }
    }

    pub fn flag_at(&self, t_ms: u64) {
        unpoison(&self.flags).push(t_ms);
        let _ = self.ui_sender.try_send(Event::RequestSnapshot);
    }

    pub fn take_flags(&self) -> Vec<u64> {
        std::mem::take(&mut *unpoison(&self.flags))
    }

    pub fn ink_snapshot(&self) -> InkSnapshot {
        InkSnapshot {
            target: *unpoison(&self.target_frame),
            strokes: unpoison(&self.strokes).clone(),
            live: unpoison(&self.live_ink).clone(),
            laser: unpoison(&self.active_laser).clone(),
            glow: self.start_glow.load(Ordering::Acquire),
        }
    }
}

pub fn on_own_window(
    windows: &[crate::windows::RawWindow],
    (x, y): (f64, f64),
    passthrough: &[u32],
    excluded: &[u32],
    source: i32,
    is_helper: impl Fn(i32) -> bool,
) -> bool {
    let own = std::process::id() as i32;
    crate::windows::owned_window_at(windows, x, y, passthrough, |w| {
        crate::windows::is_own_chrome(w, own, excluded) || (w.pid != source && is_helper(w.pid))
    })
}

pub const CLICK_SLOP_PT: f32 = 12.0;
pub const MIN_INK_SPAN_PT: f32 = 6.0;

pub fn drew_before(stroke: &Stroke, before_ms: u64) -> bool {
    let Some(first) = stroke.pts.get(0..2) else {
        return false;
    };
    let mut points = 0_usize;
    let mut span = 0.0_f32;
    for p in stroke
        .pts
        .as_chunks::<3>()
        .0
        .iter()
        .take_while(|p| stroke.t0.saturating_add(p[2].max(0) as u64) < before_ms)
    {
        points += 1;
        let dx = (p[0] - first[0]) as f32 / SCALE as f32 * stroke.fw as f32;
        let dy = (p[1] - first[1]) as f32 / SCALE as f32 * stroke.fh as f32;
        span = span.max(dx.hypot(dy));
    }
    points >= 2 && span >= MIN_INK_SPAN_PT
}

pub fn is_real_ink(stroke: &Stroke) -> bool {
    drew_before(stroke, u64::MAX)
}

fn same_target_frame(a: TargetFrame, b: TargetFrame) -> bool {
    (a.x - b.x).abs() <= 0.5
        && (a.y - b.y).abs() <= 0.5
        && (a.width - b.width).abs() <= 0.5
        && (a.height - b.height).abs() <= 0.5
}

fn track_shift_ink_at(
    telemetry: &SharedCaptureTelemetry,
    t_ms: u64,
    (x, y): (f64, f64),
    pure_shift: bool,
    prev_shift_ink: bool,
) {
    let inside_target = telemetry.contains_screen_point(x, y);
    if pure_shift && inside_target {
        telemetry.shift_held.store(true, Ordering::Release);
        let (nx, ny, fw, fh) = telemetry.normalize_point(x, y);
        let sx = (nx * SCALE as f32).round() as i32;
        let sy = (ny * SCALE as f32).round() as i32;
        let mut guard = unpoison(&telemetry.live_ink);
        if guard.is_none() {
            telemetry.window_log_request.store(true, Ordering::Release);
        }
        let stroke = guard.get_or_insert_with(|| Stroke {
            t0: t_ms,
            t1: t_ms,
            fw,
            fh,
            on: None,
            pin: None,
            laser: false,
            pts: Vec::new(),
        });
        let dt = t_ms.saturating_sub(stroke.t0) as i32;
        let should_push = stroke.pts.as_chunks::<3>().0.last().is_none_or(|prev| {
            let dx = (sx - prev[0]) as f32 / SCALE as f32 * fw as f32;
            let dy = (sy - prev[1]) as f32 / SCALE as f32 * fh as f32;
            dx.hypot(dy) >= 1.5
        });
        if should_push && stroke.pts.len() / 3 < 2_400 {
            stroke.pts.extend_from_slice(&[sx, sy, dt]);
            stroke.t1 = t_ms;
        }
    } else if !pure_shift && prev_shift_ink {
        telemetry.shift_held.store(false, Ordering::Release);
        if let Some(stroke) = unpoison(&telemetry.live_ink).take()
            && is_real_ink(&stroke)
        {
            unpoison(&telemetry.strokes).push(stroke);
            let _ = telemetry.ui_sender.try_send(Event::RequestSnapshot);
        }
    }
}

pub fn is_frontmost_terminal() -> bool {
    let Some((_pid, app, bundle_id)) = frontmost_app_info() else {
        return false;
    };
    let a = app.to_ascii_lowercase();
    let b = bundle_id.unwrap_or_default().to_ascii_lowercase();
    [
        "ghostty",
        "iterm",
        "terminal",
        "kitty",
        "wezterm",
        "alacritty",
        "warp",
        "windowsterminal",
        "conhost",
        "powershell",
        "pwsh",
        "cmd.exe",
        "mintty",
    ]
    .iter()
    .any(|needle| a.contains(needle) || b.contains(needle))
}

pub fn write_bundle_artifacts(
    out_dir: &Path,
    bundle: &crate::model::ScrawlBundle,
    annotated_frames: &[(crate::model::Keyframe, RgbaFrame)],
    contact_sheet: &RgbaFrame,
    summary_md: &str,
) -> Result<()> {
    write_bundle_files(out_dir, bundle, annotated_frames, contact_sheet, summary_md)?;
    publish_manifest(out_dir, bundle)
}

pub fn publish_manifest(out_dir: &Path, bundle: &crate::model::ScrawlBundle) -> Result<()> {
    scrawl_router::bundle::publish(out_dir, bundle)
}

pub fn write_bundle_files(
    out_dir: &Path,
    bundle: &crate::model::ScrawlBundle,
    annotated_frames: &[(crate::model::Keyframe, RgbaFrame)],
    contact_sheet: &RgbaFrame,
    summary_md: &str,
) -> Result<()> {
    std::fs::create_dir_all(out_dir.join("frames"))
        .with_context(|| format!("could not create {}", out_dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(out_dir, std::fs::Permissions::from_mode(0o700));
    }

    thread::scope(|scope| -> Result<()> {
        let workers: Vec<_> = annotated_frames
            .iter()
            .map(|(kf, frame)| {
                scope.spawn(move || -> Result<()> {
                    crate::render::save_png(frame, &out_dir.join(&kf.file))
                })
            })
            .collect();
        crate::contact_sheet::save(contact_sheet, &out_dir.join(&bundle.contact_sheet))?;
        for worker in workers {
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("PNG encoding worker panicked"))??;
        }
        Ok(())
    })?;

    crate::routing::undo::write_private(&out_dir.join("summary.md"), summary_md.as_bytes())?;

    Ok(())
}

pub const SCRAWL_BUNDLE_ID: &str = "dev.kitlangton.scrawl";

/// Returns `true` when another process with bundle identifier `dev.kitlangton.scrawl` is running.
pub fn is_scrawl_app_running() -> bool {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSRunningApplication;
        use objc2_foundation::NSString;
        objc2::rc::autoreleasepool(|_| {
            let current_pid = std::process::id() as i32;
            let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(
                &NSString::from_str(SCRAWL_BUNDLE_ID),
            );
            apps.iter()
                .any(|app| app.processIdentifier() != current_pid && !app.isTerminated())
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharedResources {
    pub ingest_server: bool,
    pub delivery_retries: bool,
    pub global_shortcuts: bool,
}

impl SharedResources {
    pub const fn none() -> Self {
        Self {
            ingest_server: false,
            delivery_retries: false,
            global_shortcuts: false,
        }
    }

    pub const fn all() -> Self {
        Self {
            ingest_server: true,
            delivery_retries: true,
            global_shortcuts: true,
        }
    }

    pub const fn when_peer_absent(peer_running: bool) -> Self {
        if peer_running {
            Self::none()
        } else {
            Self::all()
        }
    }

    pub fn when_scrawl_absent() -> Self {
        Self::when_peer_absent(is_scrawl_app_running())
    }

    pub const fn with_ingest_server(mut self, own: bool) -> Self {
        self.ingest_server = own;
        self
    }

    pub const fn with_delivery_retries(mut self, own: bool) -> Self {
        self.delivery_retries = own;
        self
    }

    pub const fn with_global_shortcuts(mut self, own: bool) -> Self {
        self.global_shortcuts = own;
        self
    }
}

enum InnerSource {
    Screen {
        session: ScreenCaptureSession,
        windows: Option<crate::windows::WindowLogger>,
    },
    Phone(crate::phone::PhoneSession),
}

enum SealedSource {
    Screen {
        recording: ScreenRecording,
        activity: crate::windows::ActivityLog,
    },
    Phone(Result<crate::phone::PhoneRecording>),
}

pub struct Engine {
    host: Arc<dyn Host>,
    config: Arc<dyn ConfigSource>,
    transcriber: Option<Arc<dyn crate::transcribe::Transcriber>>,
    clipboard: Option<Arc<dyn crate::handoff::Clipboard>>,
    telemetry: Arc<SharedCaptureTelemetry>,
    custom_telemetry: bool,
    resources: SharedResources,
}

struct HostLogSink(Arc<dyn Host>);

impl crate::log::Sink for HostLogSink {
    fn log(&self, line: &str) {
        self.0.log(line);
    }

    fn metric(&self, name: &str, ms: f64) {
        self.0.metric(name, ms);
    }
}

impl Engine {
    pub fn new(host: Arc<dyn Host>, config: Arc<dyn ConfigSource>) -> Self {
        crate::log::set_sink_if_unset(Arc::new(HostLogSink(Arc::clone(&host))));
        let (tx, rx) = flume::unbounded();
        let relay = Arc::clone(&host);
        let _ = std::thread::Builder::new()
            .name("scrawl-ui-events".into())
            .spawn(move || {
                for event in rx {
                    if matches!(event, Event::PhoneEnded) {
                        relay.emit(event);
                    }
                }
            });
        Self {
            host,
            config,
            transcriber: None,
            clipboard: None,
            telemetry: SharedCaptureTelemetry::new(tx),
            custom_telemetry: false,
            resources: SharedResources::none(),
        }
    }

    pub fn default_engine() -> Self {
        let (tx, _rx) = flume::unbounded();
        Self::new(
            Arc::new(ChannelHost::new(tx)),
            Arc::new(DefaultConfigSource),
        )
        .with_clipboard(Arc::new(crate::handoff::SystemClipboard))
    }

    pub fn with_telemetry(mut self, telemetry: Arc<SharedCaptureTelemetry>) -> Self {
        self.telemetry = telemetry;
        self.custom_telemetry = true;
        self
    }

    pub fn with_transcriber(
        mut self,
        transcriber: Arc<dyn crate::transcribe::Transcriber>,
    ) -> Self {
        self.transcriber = Some(transcriber);
        self
    }

    pub fn with_clipboard(mut self, clipboard: Arc<dyn crate::handoff::Clipboard>) -> Self {
        self.clipboard = Some(clipboard);
        self
    }

    pub fn with_resources(mut self, resources: SharedResources) -> Self {
        self.resources = resources;
        self
    }

    pub fn resources(&self) -> SharedResources {
        self.resources
    }

    pub fn telemetry(&self) -> &Arc<SharedCaptureTelemetry> {
        &self.telemetry
    }

    pub fn discover_target(&self, window: Option<&str>, at: Option<[f64; 2]>) -> TargetInfo {
        discover_target_at(window, at)
    }

    pub fn selectable_windows(&self) -> Vec<TargetInfo> {
        list_selectable_windows()
    }

    pub fn phones(&self) -> Result<Vec<crate::helper::PhoneDevice>> {
        crate::helper::devices()
    }

    pub fn start(&self, req: Start) -> Result<Capture> {
        self.start_with_preview(req, None)
    }

    pub fn start_with_preview(
        &self,
        req: Start,
        existing_preview: Option<crate::phone::PhoneSession>,
    ) -> Result<Capture> {
        let engine_cfg = self.config.engine_config()?;
        let dir = match req.bundle_dir {
            Some(dir) => {
                std::fs::create_dir_all(&dir)
                    .with_context(|| format!("could not create {}", dir.display()))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                }
                dir
            }
            None => {
                let root = match std::env::var_os("SCRAWL_BENCH_START") {
                    Some(dir) => PathBuf::from(dir),
                    None => engine_cfg.resolved_captures_dir(),
                };
                let id = crate::pipeline::make_bundle_id();
                let dir = root.join(format!("{id}.scrawl"));
                std::fs::create_dir_all(&dir)
                    .with_context(|| format!("could not create {}", dir.display()))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                }
                dir
            }
        };

        let saved_excluded = unpoison(&self.telemetry.excluded_window_ids).clone();
        let saved_passthrough = unpoison(&self.telemetry.passthrough_window_ids).clone();
        let own = self.host.own_windows();
        let telemetry = if self.custom_telemetry || self.resources.global_shortcuts {
            Arc::clone(&self.telemetry)
        } else {
            let isolated = SharedCaptureTelemetry::new(self.telemetry.ui_sender.clone());
            *unpoison(&isolated.passthrough_window_ids) = saved_passthrough;
            isolated
        };

        let (target, source, session_id) = match req.target {
            Target::Phone { device, name } => {
                let movie_path = dir.join("recording.mov");
                let dev_name = name.as_deref().unwrap_or("iPhone");
                let target = crate::phone::phone_target(dev_name, None, None, 0, 0);
                let initial_frame = existing_preview
                    .as_ref()
                    .and_then(crate::phone::PhoneSession::rect)
                    .map_or(
                        TargetFrame {
                            x: -100_000.0,
                            y: -100_000.0,
                            width: 1.0,
                            height: 1.0,
                            scale: 2.0,
                        },
                        |[rx, ry, rw, rh]| TargetFrame {
                            x: f64::from(rx),
                            y: f64::from(ry),
                            width: f64::from(rw),
                            height: f64::from(rh),
                            scale: 2.0,
                        },
                    );
                telemetry.set_capture_mode(CaptureMode::Device);
                let session_id =
                    telemetry.reset_for_session_at(initial_frame, Some(req.t0_boot_ns));
                Self::restore_own_windows(&telemetry, &saved_excluded, &own);
                telemetry.active.store(false, Ordering::Release);
                let since_t0_ms = boot_time_ns().saturating_sub(req.t0_boot_ns) / 1_000_000;
                let origin_epoch_ms = crate::pipeline::now_epoch_ms().saturating_sub(since_t0_ms);
                let mut session = if let Some(mut preview) = existing_preview {
                    preview.begin_recording(&movie_path);
                    preview
                } else {
                    match crate::phone::PhoneSession::start(
                        &movie_path,
                        device.as_deref(),
                        Some(Arc::clone(&telemetry)),
                        req.audio == AudioIn::Microphone,
                    ) {
                        Ok(session) => session,
                        Err(error) => {
                            let _ = telemetry.finish_session();
                            let _ = telemetry.take_flags();
                            let _ = std::fs::remove_dir_all(&dir);
                            return Err(error);
                        }
                    }
                };
                session.clock_from(origin_epoch_ms);
                (target, InnerSource::Phone(session), session_id)
            }
            Target::ActiveDisplay | Target::Screen(_) => {
                let target = match req.target {
                    Target::Screen(t) => t,
                    Target::ActiveDisplay => discover_target_at(None, crate::screens::pointer()),
                    Target::Phone { .. } => unreachable!(),
                };
                let video_path = dir.join("recording.mp4");
                telemetry.set_capture_mode(target.mode);
                let session_id = telemetry.reset_for_session_at(target.frame, Some(req.t0_boot_ns));
                Self::restore_own_windows(&telemetry, &saved_excluded, &own);
                let stage = Instant::now();
                let session = ScreenCaptureSession::start_with_budget(
                    target.clone(),
                    Some(video_path),
                    Arc::clone(&telemetry.excluded_window_ids),
                    Arc::clone(&own.recorded),
                    engine_cfg.candidate_budget_bytes(),
                    req.movie,
                    req.portal_token,
                    Some(req.t0_boot_ns),
                    !req.clip,
                );
                self.host
                    .metric("sck_start_ms", stage.elapsed().as_secs_f64() * 1_000.0);
                let windows = (req.window_log && target.mode == CaptureMode::Display).then(|| {
                    let started_at = *unpoison(&telemetry.started_at);
                    crate::windows::WindowLogger::start(
                        target.frame,
                        started_at,
                        Arc::clone(&telemetry.window_log_request),
                        Arc::clone(&telemetry.excluded_window_ids),
                    )
                });
                (target, InnerSource::Screen { session, windows }, session_id)
            }
        };

        self.host.emit(Event::Progress {
            bundle: dir.clone(),
            stage: Stage::Recording,
        });
        Ok(Capture {
            host: Arc::clone(&self.host),
            transcriber: self.transcriber.clone(),
            engine_cfg,
            input: InputSink::new(Arc::clone(&telemetry)),
            telemetry,
            session_id,
            dir,
            target,
            t0_boot_ns: req.t0_boot_ns,
            note: req.note,
            host_narration: req.audio == AudioIn::External,
            clip: req.clip,
            source,
            stopped_input: None,
        })
    }

    fn restore_own_windows(
        telemetry: &SharedCaptureTelemetry,
        saved_excluded: &[u32],
        own: &OwnWindows,
    ) {
        let mut excluded = unpoison(&telemetry.excluded_window_ids);
        for &id in saved_excluded.iter().chain(&own.excluded) {
            if !excluded.contains(&id) {
                excluded.push(id);
            }
        }
        drop(excluded);
        let mut passthrough = unpoison(&telemetry.passthrough_window_ids);
        for &id in &own.passthrough {
            if !passthrough.contains(&id) {
                passthrough.push(id);
            }
        }
    }
}

pub struct Capture {
    host: Arc<dyn Host>,
    transcriber: Option<Arc<dyn crate::transcribe::Transcriber>>,
    engine_cfg: crate::handoff::EngineConfig,
    telemetry: Arc<SharedCaptureTelemetry>,
    session_id: u64,
    input: InputSink,
    dir: PathBuf,
    target: TargetInfo,
    t0_boot_ns: u64,
    note: Option<String>,
    host_narration: bool,
    clip: bool,
    source: InnerSource,
    stopped_input: Option<(Vec<InteractionEvent>, Vec<Stroke>, Vec<u64>)>,
}

pub struct SealedCapture {
    host: Arc<dyn Host>,
    transcriber: Option<Arc<dyn crate::transcribe::Transcriber>>,
    engine_cfg: crate::handoff::EngineConfig,
    dir: PathBuf,
    target: TargetInfo,
    t0_boot_ns: u64,
    note: Option<String>,
    host_narration: bool,
    clip: bool,
    route_hint: RouteContext,
    events: Vec<InteractionEvent>,
    strokes: Vec<Stroke>,
    flags: Vec<u64>,
    source: SealedSource,
}

impl Capture {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn target(&self) -> &TargetInfo {
        &self.target
    }

    pub fn is_screen(&self) -> bool {
        matches!(self.source, InnerSource::Screen { .. })
    }

    pub fn is_phone(&self) -> bool {
        matches!(self.source, InnerSource::Phone(_))
    }

    pub fn has_phone_recording(&self) -> bool {
        match &self.source {
            InnerSource::Phone(session) => session.has_recording(),
            InnerSource::Screen { .. } => false,
        }
    }

    pub fn phone_has_ended(&self) -> bool {
        match &self.source {
            InnerSource::Phone(session) => session.has_ended(),
            InnerSource::Screen { .. } => false,
        }
    }

    pub fn screen_failure(&self) -> Option<String> {
        match &self.source {
            InnerSource::Screen { session, .. } => session.failure(),
            InnerSource::Phone(_) => None,
        }
    }

    pub fn started_at_boot_ns(&self) -> u64 {
        self.t0_boot_ns
    }

    pub fn input(&self) -> &InputSink {
        &self.input
    }

    pub fn ink(&self) -> InkSnapshot {
        self.telemetry.ink_snapshot()
    }

    pub fn elapsed_ms(&self) -> u64 {
        match &self.source {
            InnerSource::Screen { session, .. } => session.elapsed_ms(),
            InnerSource::Phone(session) => session.elapsed_ms(),
        }
    }

    pub fn request_frame(&self) {
        if let InnerSource::Screen { session, .. } = &self.source {
            session.request_immediate_frame();
        }
    }

    pub fn route_context(&self) -> RouteContext {
        if !self.is_screen() {
            return RouteContext::default();
        }
        let front_app = (self.target.mode != CaptureMode::Window)
            .then(frontmost_app_info)
            .flatten();
        let app_pid = window_mode_pid(&front_app, self.target.window_id, platform::raw_windows_now);
        RouteContext {
            front_bundle_id: front_app.and_then(|(_, _, id)| id),
            captured_bundle_id: self.target.bundle_id.clone(),
            app_pid,
        }
    }

    pub fn stop_input(&mut self) {
        if self.stopped_input.is_none() {
            if self.telemetry.session_id.load(Ordering::Acquire) == self.session_id {
                let (events, strokes) = self.telemetry.finish_session();
                let flags = self.telemetry.take_flags();
                self.stopped_input = Some((events, strokes, flags));
            } else {
                self.stopped_input = Some(Default::default());
            }
        }
    }

    pub fn cancel(mut self) {
        self.stop_input();
        match self.source {
            InnerSource::Screen { session, windows } => {
                let recording = session.stop();
                if let Some(windows) = windows {
                    let _ = windows.stop();
                }
                recording.discard();
            }
            InnerSource::Phone(session) => session.cancel(),
        }
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            self.host
                .log(&format!("could not remove {}: {error}", self.dir.display()));
        }
        self.host.emit(Event::Progress {
            bundle: self.dir,
            stage: Stage::Cancelled,
        });
    }

    pub fn stop(mut self) -> SealedCapture {
        self.stop_input();
        let (events, strokes, flags) = self.stopped_input.take().unwrap_or_default();
        let route_hint = self.route_context();
        let bundle_dir = self.dir.clone();
        self.host.emit(Event::Progress {
            bundle: bundle_dir,
            stage: Stage::Stopping,
        });
        let source = match self.source {
            InnerSource::Phone(session) => SealedSource::Phone(session.stop()),
            InnerSource::Screen { session, windows } => {
                let stop_started = Instant::now();
                let (recording, mut activity) = std::thread::scope(|s| {
                    let screen_handle = s.spawn(|| session.stop());
                    let win_handle = s.spawn(|| {
                        windows
                            .map(crate::windows::WindowLogger::stop)
                            .unwrap_or_default()
                    });
                    (
                        screen_handle.join().unwrap(),
                        win_handle.join().unwrap_or_default(),
                    )
                });
                activity.stop_started = Some(stop_started);
                activity.stop_ms = Some(stop_started.elapsed().as_millis() as u64);
                SealedSource::Screen {
                    recording,
                    activity,
                }
            }
        };
        SealedCapture {
            host: self.host,
            transcriber: self.transcriber,
            engine_cfg: self.engine_cfg,
            dir: self.dir,
            target: self.target,
            t0_boot_ns: self.t0_boot_ns,
            note: self.note,
            host_narration: self.host_narration,
            clip: self.clip,
            route_hint,
            events,
            strokes,
            flags,
            source,
        }
    }

    pub fn seal(self) -> SealedCapture {
        self.stop()
    }

    pub fn finish(self, external_audio: Option<crate::audio::RecordedAudio>) -> Result<Finished> {
        self.stop().finish(external_audio)
    }
}

fn window_mode_pid(
    front_app: &Option<(i32, String, Option<String>)>,
    window_id: Option<u32>,
    raw_windows: impl FnOnce() -> Vec<crate::windows::RawWindow>,
) -> Option<i32> {
    match (front_app, window_id) {
        (Some((pid, ..)), _) => Some(*pid),
        (None, Some(window)) => raw_windows()
            .into_iter()
            .find(|w| w.id == window)
            .map(|w| w.pid),
        _ => None,
    }
}

impl SealedCapture {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn target(&self) -> &TargetInfo {
        &self.target
    }

    pub fn started_at_boot_ns(&self) -> u64 {
        self.t0_boot_ns
    }

    pub fn route_context(&self) -> &RouteContext {
        &self.route_hint
    }

    pub fn cancel(self) {
        if let SealedSource::Screen { recording, .. } = self.source {
            recording.discard();
        }
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            self.host
                .log(&format!("could not remove {}: {error}", self.dir.display()));
        }
        self.host.emit(Event::Progress {
            bundle: self.dir,
            stage: Stage::Cancelled,
        });
    }

    pub fn finish(self, external_audio: Option<crate::audio::RecordedAudio>) -> Result<Finished> {
        let bundle_dir = self.dir.clone();
        let route_hint = self.route_hint;
        let flags = self.flags;
        let events = self.events;
        let strokes = self.strokes;
        let result = match self.source {
            SealedSource::Phone(stopped) => {
                let finalized = stopped.and_then(|mut recording| {
                    for flag in flags {
                        if flag >= recording.offset_ms {
                            recording.flags.push(flag - recording.offset_ms);
                        }
                    }
                    let narration = if self.host_narration {
                        self.host.emit(Event::Progress {
                            bundle: bundle_dir.clone(),
                            stage: Stage::Transcribing,
                        });
                        Some(crate::phone::HostNarration {
                            audio: external_audio
                                .map(|audio| audio.since(recording.offset_ms))
                                .transpose()?,
                            transcriber: self.transcriber.as_deref(),
                        })
                    } else {
                        None
                    };
                    crate::phone::finalize_live_capture_for_config(
                        &bundle_dir,
                        recording,
                        events,
                        strokes,
                        self.note,
                        Some(&self.engine_cfg),
                        narration,
                    )
                });
                if let Err(error) = &finalized {
                    self.host.log(&format!("iPhone capture failed: {error:#}"));
                }
                finalized.map(|(dir, bundle, summary)| {
                    let words = crate::transcribe::word_count(&bundle.transcript);
                    let duration_ms = bundle.duration_ms;
                    let missing_transcript = bundle
                        .transcript
                        .missing
                        .as_ref()
                        .map(|m| m.reason.clone())
                        .or_else(|| {
                            (bundle.transcript.text.trim().is_empty() && bundle.audio.is_none())
                                .then(|| "no_audio".to_owned())
                        });
                    Finished {
                        dir,
                        bundle,
                        summary,
                        words,
                        duration_ms,
                        route_hint,
                        gaps: 0,
                        missing_transcript,
                    }
                })
            }
            SealedSource::Screen {
                recording,
                activity,
            } => {
                let recorded_audio = external_audio;
                let gaps = recorded_audio.as_ref().map_or(0, |a| a.gaps.len());
                let had_audio_samples = recorded_audio
                    .as_ref()
                    .is_some_and(|a| a.sample_count() > 0 || !a.wav_bytes.is_empty());
                let duration_ms = recording.duration_ms;
                self.host.emit(Event::Progress {
                    bundle: bundle_dir.clone(),
                    stage: Stage::Transcribing,
                });
                let finalized = if self.clip {
                    crate::pipeline::finalize_clip_bundle(
                        &bundle_dir,
                        self.target,
                        recording,
                        recorded_audio,
                        self.note,
                        self.transcriber.as_deref(),
                    )
                } else {
                    crate::pipeline::finalize_capture_bundle_for_config(
                        &bundle_dir,
                        self.target,
                        recording,
                        strokes,
                        events,
                        flags,
                        recorded_audio,
                        self.note,
                        activity,
                        self.transcriber.as_deref(),
                        Some(&self.engine_cfg),
                    )
                };
                finalized.map(|(dir, bundle, summary)| {
                    let words = crate::transcribe::word_count(&bundle.transcript);
                    let missing_transcript = bundle
                        .transcript
                        .missing
                        .as_ref()
                        .map(|m| m.reason.clone())
                        .or_else(|| {
                            (bundle.transcript.text.trim().is_empty()
                                && bundle.audio.is_none()
                                && !had_audio_samples)
                                .then(|| "no_audio".to_owned())
                        });
                    Finished {
                        dir,
                        bundle,
                        summary,
                        words,
                        duration_ms,
                        route_hint,
                        gaps,
                        missing_transcript,
                    }
                })
            }
        };

        self.host.emit(Event::Progress {
            bundle: bundle_dir,
            stage: if result.is_ok() {
                Stage::Done
            } else {
                Stage::Failed
            },
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(width: f64, height: f64) -> Arc<SharedCaptureTelemetry> {
        let (sender, _receiver) = flume::unbounded();
        let telemetry = SharedCaptureTelemetry::new(sender);
        telemetry.reset_for_session(TargetFrame {
            x: 0.0,
            y: 0.0,
            width,
            height,
            scale: 2.0,
        });
        telemetry
    }

    #[test]
    fn screen_stop_joins_worker_before_collecting_its_final_media() {
        let stopping = Arc::new(AtomicBool::new(false));
        let frames = Arc::new(Mutex::new(CandidateBuffer::new(1 << 20)));
        let worker_stopping = Arc::clone(&stopping);
        let worker_frames = Arc::clone(&frames);
        let path = std::env::temp_dir().join(crate::pipeline::make_bundle_id());
        let worker_path = path.clone();
        let worker = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !worker_stopping.load(Ordering::Acquire) && Instant::now() < deadline {
                thread::yield_now();
            }
            assert!(worker_stopping.load(Ordering::Acquire));
            worker_frames
                .lock()
                .unwrap()
                .push(RgbaFrame::new(42, 1, 1, vec![1, 2, 3, 255]), false);
            std::fs::write(&worker_path, b"finalized media").unwrap();
            Some(Movie::written(worker_path, 120))
        });
        let session = ScreenCaptureSession {
            failure: Arc::default(),
            started_at: Instant::now(),
            stopping,
            urgent_snapshot: Arc::new(AtomicBool::new(false)),
            frames,
            sampler_thread: Some(worker),
            _recording: crate::retention::Recording::start(),
        };
        let recording = session.stop();
        let frames = recording.frames;
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].t_ms, 42);
        assert_eq!(frames[0].rgba, vec![1, 2, 3, 255]);
        assert_eq!(
            recording.video.and_then(Movie::wait),
            Some((path.clone(), 120))
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_capture_with_no_frames_says_why_the_screen_gave_nothing() {
        let stop_with = |failure: Option<&str>| {
            ScreenCaptureSession {
                failure: Arc::new(Mutex::new(failure.map(str::to_owned))),
                started_at: Instant::now(),
                stopping: Arc::new(AtomicBool::new(false)),
                urgent_snapshot: Arc::new(AtomicBool::new(false)),
                frames: Arc::new(Mutex::new(CandidateBuffer::new(1 << 20))),
                sampler_thread: None,
                _recording: crate::retention::Recording::start(),
            }
            .stop()
            .no_screen
        };
        let failure = "the screen sharing stream sent no frames";
        assert_eq!(stop_with(Some(failure)).as_deref(), Some(failure));
        let reason = stop_with(None).expect("a stopped capture with no frame still says why");
        assert_ne!(reason, failure);
        #[cfg(target_os = "linux")]
        assert_eq!(reason, "the screen recorded no frames");
    }

    #[test]
    fn helper_windows_are_scrawl_s_except_the_capture_source() {
        let (sender, _receiver) = flume::unbounded();
        let telemetry = SharedCaptureTelemetry::new(sender);
        let window = |id, pid, bounds| crate::windows::RawWindow {
            id,
            pid,
            owner: String::new(),
            title: String::new(),
            bounds,
            layer: 0,
            alpha: 1.0,
        };
        let own = std::process::id() as i32;
        let (settings, mirror, app) = (own + 1, own + 2, own + 3);
        let windows = [
            crate::windows::RawWindow {
                layer: 26,
                ..window(1, own, [0.0, 0.0, 1728.0, 1117.0])
            },
            crate::windows::RawWindow {
                layer: 27,
                ..window(5, own, [544.0, 0.0, 640.0, 424.0])
            },
            crate::windows::RawWindow {
                layer: 25,
                ..window(7, own, [700.0, 1000.0, 320.0, 44.0])
            },
            window(6, own, [1300.0, 900.0, 400.0, 200.0]),
            window(2, settings, [100.0, 100.0, 600.0, 400.0]),
            window(3, mirror, [1300.0, 100.0, 300.0, 650.0]),
            window(4, app, [0.0, 0.0, 1728.0, 1117.0]),
        ];
        *telemetry.excluded_window_ids.lock().unwrap() = vec![5, 1];
        *telemetry.passthrough_window_ids.lock().unwrap() = vec![1, 5];
        telemetry.set_capture_source_pid(mirror as u32);
        let helper = |pid| pid == settings || pid == mirror;
        let at = |x, y| telemetry.scrawl_window_in(&windows, x, y, helper);
        assert!(at(300.0, 300.0), "Settings");
        assert!(!at(1400.0, 400.0), "the iPhone mirror");
        assert!(!at(1000.0, 900.0), "the app under the ink overlay");
        assert!(!at(1100.0, 300.0), "the app under the capsule's panel");
        assert!(at(800.0, 1020.0), "the host's HUD, unnamed");
        telemetry
            .passthrough_window_ids
            .lock()
            .unwrap()
            .retain(|id| *id != 5);
        assert!(at(1100.0, 300.0), "a named window that takes clicks");
        assert!(
            !at(1500.0, 1000.0),
            "the host's Settings, which can be what's shown"
        );
        telemetry.set_capture_source_pid(0);
        assert!(at(1400.0, 400.0), "a helper that isn't the source");
    }

    #[test]
    fn recordings_use_the_display_under_the_cursor() {
        let displays = [[0.0, 0.0, 1728.0, 1117.0], [1728.0, -200.0, 2560.0, 1440.0]];
        assert_eq!(pick_display(&displays, Some([2000.0, 300.0]), None), 1);
        assert_eq!(pick_display(&displays, Some([100.0, 100.0]), None), 0);
        let focused = Some([1900.0, 0.0, 800.0, 600.0]);
        assert_eq!(pick_display(&displays, None, focused), 1);
        assert_eq!(pick_display(&displays, Some([-50.0, 0.0]), focused), 1);
        assert_eq!(pick_display(&displays, None, None), 0);
        let left = [[0.0, 0.0, 1728.0, 1117.0], [-1920.0, 37.0, 1920.0, 1080.0]];
        assert_eq!(pick_display(&left, Some([-5.0, 600.0]), None), 1);
        let above = [[0.0, 0.0, 1728.0, 1117.0], [0.0, -1440.0, 2560.0, 1440.0]];
        assert_eq!(pick_display(&above, Some([10.0, -1.0]), None), 1);
        assert_eq!(pick_display(&above, Some([10.0, 0.0]), None), 0);
    }

    #[test]
    fn input_on_an_external_display_normalizes_into_it() {
        let (sender, _receiver) = flume::unbounded();
        let telemetry = SharedCaptureTelemetry::new(sender);
        let left = [-1920.0, 37.0, 1920.0, 1080.0];
        let right = [1728.0, 0.0, 1920.0, 1080.0];
        let above = [0.0, -1440.0, 2560.0, 1440.0];
        let small_left = [-1280.0, -100.0, 1280.0, 800.0];
        let below = [0.0, 1117.0, 1920.0, 1080.0];
        let cases = [
            (left, 1.0, [-960.0, 577.0], (0.5, 0.5), (1920, 1080)),
            (right, 1.0, [2208.0, 270.0], (0.25, 0.25), (1920, 1080)),
            (below, 1.0, [480.0, 1387.0], (0.25, 0.25), (1920, 1080)),
            (above, 2.0, [640.0, -360.0], (0.25, 0.75), (2560, 1440)),
            (small_left, 2.0, [-320.0, 500.0], (0.75, 0.75), (2560, 1600)),
        ];
        for (rect, scale, point, expected, size) in cases {
            let frame = crate::screens::with_scale(rect, scale);
            let target = TargetInfo {
                mode: CaptureMode::Display,
                app: None,
                bundle_id: None,
                window_title: None,
                window_id: None,
                display_id: 2,
                frame,
            };
            if cfg!(target_os = "macos") {
                assert_eq!(capture_size(&target, 2560.0), size, "{rect:?}");
            }
            telemetry.reset_for_session(frame);
            assert!(telemetry.contains_screen_point(point[0], point[1]));
            assert!(!telemetry.contains_screen_point(864.0, 558.0));
            let (nx, ny, fw, fh) = telemetry.normalize_point(point[0], point[1]);
            assert_eq!((nx, ny), expected, "{rect:?}");
            let (lw, lh) = frame.logical_size();
            assert_eq!((fw, fh), (lw.round() as u32, lh.round() as u32));
            telemetry.pointer_down(10, point[0], point[1]);
            telemetry.pointer_up(20, point[0], point[1], false);
            let (events, _) = telemetry.finish_session();
            assert!(
                matches!(events[..], [InteractionEvent::Click { x, y, .. }] if (x, y) == (nx, ny)),
                "{events:?}"
            );
        }
        telemetry.finish_session();
    }

    #[test]
    fn stationary_shift_tap_at_finish_session_is_not_committed_as_a_stroke() {
        let telemetry = session(1000.0, 1000.0);
        let sink = InputSink::new(Arc::clone(&telemetry));
        // A stationary 1-point Shift press still held when `finish_session()` runs (e.g. pressing
        // `⌥⇧S` to stop) must not leave a spurious stroke.
        sink.ink(100, 500.0, 500.0, true);
        assert!(sink.snapshot().live.is_some());
        let (_, strokes) = telemetry.finish_session();
        assert!(strokes.is_empty(), "{strokes:?}");
    }

    #[test]
    fn window_mode_route_context_populates_app_pid_without_jev() {
        let windows = vec![
            crate::windows::RawWindow {
                id: 10,
                pid: 4242,
                owner: "Code".into(),
                title: "main.rs".into(),
                bounds: [0.0, 0.0, 800.0, 600.0],
                layer: 0,
                alpha: 1.0,
            },
            crate::windows::RawWindow {
                id: 11,
                pid: 9999,
                owner: "Other".into(),
                title: "x".into(),
                bounds: [0.0, 0.0, 800.0, 600.0],
                layer: 0,
                alpha: 1.0,
            },
        ];
        assert_eq!(window_mode_pid(&None, Some(10), || windows), Some(4242));
        assert_eq!(
            window_mode_pid(&Some((77, "App".into(), None)), Some(10), Vec::new),
            Some(77)
        );
    }

    #[test]
    fn screen_session_backdates_started_at_from_t0_boot_ns() {
        let t0 = boot_time_ns().saturating_sub(350_000_000);
        let session = ScreenCaptureSession::start_with_budget(
            TargetInfo {
                mode: CaptureMode::Window,
                app: None,
                bundle_id: None,
                window_title: None,
                window_id: Some(u32::MAX),
                display_id: 0,
                frame: TargetFrame {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                    scale: 1.0,
                },
            },
            None,
            Arc::default(),
            Arc::default(),
            1 << 20,
            MovieQuality::Compact,
            PortalToken::None,
            Some(t0),
            false,
        );
        assert!(
            session.elapsed_ms() >= 300,
            "elapsed={}",
            session.elapsed_ms()
        );
        let _ = session.stop();
    }

    #[test]
    fn input_sink_routes_clicks_ink_and_chord_release() {
        let telemetry = session(1000.0, 1000.0);
        let sink = InputSink::new(Arc::clone(&telemetry));

        let mut await_release = false;
        assert!(!pure_shift_state(true, true, &mut await_release));
        assert!(!pure_shift_state(true, false, &mut await_release));
        assert!(!pure_shift_state(false, false, &mut await_release));
        assert!(pure_shift_state(true, false, &mut await_release));

        sink.ink(100, 100.0, 200.0, true);
        sink.ink(120, 140.0, 200.0, true);
        sink.ink(140, 180.0, 200.0, true);
        assert!(sink.snapshot().live.is_some());
        sink.ink(160, 180.0, 200.0, false);
        assert_eq!(sink.snapshot().strokes.len(), 1);

        sink.ink(200, 500.0, 500.0, true);
        sink.pointer_down(210, 500.0, 500.0);
        sink.pointer_up(240, 500.0, 500.0, false);
        sink.ink(250, 500.0, 500.0, false);
        assert_eq!(sink.snapshot().strokes.len(), 1);

        sink.key_chord(300, "⌘K");
        sink.flag(350);

        let flags = telemetry.take_flags();
        let (events, strokes) = telemetry.finish_session();
        assert_eq!(flags, vec![350]);
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0].pin, None);
        assert!(matches!(
            &events[..],
            [InteractionEvent::Key {
                t: 300,
                shortcut
            }] if shortcut == "⌘K"
        ));
    }

    #[test]
    fn capture_finish_writes_bundle_and_emits_progress_with_host_and_transcriber() {
        struct TestHost {
            stages: Mutex<Vec<Stage>>,
        }
        impl Host for TestHost {
            fn emit(&self, event: Event) {
                if let Event::Progress { stage, .. } = event {
                    self.stages.lock().unwrap().push(stage);
                }
            }
        }
        struct TestTranscriber;
        impl crate::transcribe::Transcriber for TestTranscriber {
            fn transcribe(
                &self,
                _audio: &crate::audio::RecordedAudio,
            ) -> Result<Option<crate::model::TranscriptData>> {
                Ok(Some(crate::model::TranscriptData {
                    source: "test".into(),
                    model: Some("parakeet".into()),
                    text: "hello world".into(),
                    words: vec![
                        crate::model::WordTiming {
                            t0: 0,
                            t1: 300,
                            text: "hello".into(),
                        },
                        crate::model::WordTiming {
                            t0: 300,
                            t1: 600,
                            text: "world".into(),
                        },
                    ],
                    segments: Vec::new(),
                    estimated: false,
                    missing: None,
                }))
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "scrawl-capture-test-{}.scrawl",
            crate::pipeline::make_bundle_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let host = Arc::new(TestHost {
            stages: Mutex::new(Vec::new()),
        });
        let telemetry = session(200.0, 100.0);
        let mut buf = CandidateBuffer::new(1 << 20);
        buf.push(RgbaFrame::new(0, 20, 10, vec![40; 20 * 10 * 4]), false);
        buf.push(RgbaFrame::new(500, 20, 10, vec![80; 20 * 10 * 4]), true);
        let screen_session = ScreenCaptureSession {
            failure: Arc::default(),
            started_at: Instant::now(),
            stopping: Arc::new(AtomicBool::new(false)),
            urgent_snapshot: Arc::new(AtomicBool::new(false)),
            frames: Arc::new(Mutex::new(buf)),
            sampler_thread: None,
            _recording: crate::retention::Recording::start(),
        };
        let target = TargetInfo {
            mode: CaptureMode::Window,
            app: Some("TestApp".into()),
            bundle_id: Some("dev.test.app".into()),
            window_title: Some("Main".into()),
            window_id: Some(1),
            display_id: 1,
            frame: TargetFrame {
                x: 0.0,
                y: 0.0,
                width: 200.0,
                height: 100.0,
                scale: 1.0,
            },
        };
        let session_id = telemetry.session_id.load(Ordering::Acquire);
        let capture = Capture {
            host: host.clone(),
            transcriber: Some(Arc::new(TestTranscriber)),
            engine_cfg: crate::handoff::EngineConfig::default(),
            input: InputSink::new(Arc::clone(&telemetry)),
            telemetry,
            session_id,
            dir: dir.clone(),
            target,
            t0_boot_ns: 123_456_789,
            note: Some("unit test".into()),
            host_narration: false,
            clip: false,
            source: InnerSource::Screen {
                session: screen_session,
                windows: None,
            },
            stopped_input: None,
        };
        assert_eq!(capture.started_at_boot_ns(), 123_456_789);
        capture.input().pointer_down(100, 50.0, 50.0);
        capture.input().pointer_up(140, 50.0, 50.0, false);

        let audio = crate::audio::RecordedAudio::new(vec![0.0; 16_000], 16_000, 200, Vec::new());
        let finished = capture.finish(Some(audio)).unwrap();
        assert_eq!(finished.dir, dir);
        assert_eq!(finished.words, 2);
        assert_eq!(
            finished.route_hint.captured_bundle_id.as_deref(),
            Some("dev.test.app")
        );
        assert!(dir.join("scrawl.json").is_file());
        assert!(dir.join("summary.md").is_file());
        assert!(dir.join("audio.wav").is_file());
        let bundle = crate::bundle::read_manifest(&dir).unwrap();
        assert_eq!(bundle.contact_sheet, "contact-sheet.webp");
        let sheet = std::fs::read(dir.join(&bundle.contact_sheet)).unwrap();
        assert_eq!(&sheet[8..12], b"WEBP");
        assert!(!dir.join("frames-full").exists());
        assert!(!dir.join("contact-sheet-full.png").exists());
        assert_eq!(
            *host.stages.lock().unwrap(),
            vec![Stage::Stopping, Stage::Transcribing, Stage::Done]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seal_stops_recording_immediately_and_captures_do_not_clobber_newer_telemetry() {
        let dir1 = std::env::temp_dir().join(format!(
            "scrawl-seal-1-{}.scrawl",
            crate::pipeline::make_bundle_id()
        ));
        let dir2 = std::env::temp_dir().join(format!(
            "scrawl-seal-2-{}.scrawl",
            crate::pipeline::make_bundle_id()
        ));
        std::fs::create_dir_all(&dir1).unwrap();
        std::fs::create_dir_all(&dir2).unwrap();

        let _engine = std::thread::spawn(Engine::default_engine).join().unwrap();

        let shared = session(200.0, 100.0);
        let s1_id = shared.session_id.load(Ordering::Acquire);
        let stopping1 = Arc::new(AtomicBool::new(false));
        let mut buf1 = CandidateBuffer::new(1 << 20);
        buf1.push(RgbaFrame::new(0, 20, 10, vec![40; 20 * 10 * 4]), false);
        let target = TargetInfo {
            mode: CaptureMode::Window,
            app: Some("TestApp".into()),
            bundle_id: Some("dev.test.app".into()),
            window_title: Some("Main".into()),
            window_id: Some(1),
            display_id: 1,
            frame: TargetFrame {
                x: 0.0,
                y: 0.0,
                width: 200.0,
                height: 100.0,
                scale: 1.0,
            },
        };
        let (tx, _rx) = flume::unbounded();
        let host: Arc<dyn Host> = Arc::new(ChannelHost::new(tx));
        let mut cfg1 = crate::handoff::EngineConfig::default();
        cfg1.experiments
            .insert(crate::handoff::AGENT_CONTEXT.into(), true);
        let c1 = Capture {
            host: Arc::clone(&host),
            transcriber: None,
            engine_cfg: cfg1,
            input: InputSink::new(Arc::clone(&shared)),
            telemetry: Arc::clone(&shared),
            session_id: s1_id,
            dir: dir1.clone(),
            target: target.clone(),
            t0_boot_ns: 100,
            note: None,
            host_narration: false,
            clip: false,
            source: InnerSource::Screen {
                session: ScreenCaptureSession {
                    failure: Arc::default(),
                    started_at: Instant::now(),
                    stopping: Arc::clone(&stopping1),
                    urgent_snapshot: Arc::new(AtomicBool::new(false)),
                    frames: Arc::new(Mutex::new(buf1)),
                    sampler_thread: None,
                    _recording: crate::retention::Recording::start(),
                },
                windows: None,
            },
            stopped_input: None,
        };
        c1.input().pointer_down(50, 10.0, 10.0);
        c1.input().pointer_up(80, 10.0, 10.0, false);

        let sealed1 = c1.seal();
        assert!(stopping1.load(Ordering::Acquire));

        let s2_id = shared.reset_for_session_at(target.frame, Some(200));
        assert!(s2_id > s1_id);
        shared.flag_at(333);
        let stale = Capture {
            host: Arc::clone(&host),
            transcriber: None,
            engine_cfg: crate::handoff::EngineConfig::default(),
            input: InputSink::new(Arc::clone(&shared)),
            telemetry: Arc::clone(&shared),
            session_id: s1_id,
            dir: dir2.clone(),
            target,
            t0_boot_ns: 100,
            note: None,
            host_narration: false,
            clip: false,
            source: InnerSource::Screen {
                session: ScreenCaptureSession {
                    failure: Arc::default(),
                    started_at: Instant::now(),
                    stopping: Arc::new(AtomicBool::new(false)),
                    urgent_snapshot: Arc::new(AtomicBool::new(false)),
                    frames: Arc::new(Mutex::new(CandidateBuffer::new(1 << 20))),
                    sampler_thread: None,
                    _recording: crate::retention::Recording::start(),
                },
                windows: None,
            },
            stopped_input: None,
        };
        stale.cancel();
        assert!(shared.active.load(Ordering::Acquire));
        assert_eq!(shared.take_flags(), vec![333]);

        assert!(!crate::handoff::experiment(crate::handoff::AGENT_CONTEXT));
        let finished1 = sealed1.finish(None).unwrap();
        assert_eq!(finished1.bundle.events.len(), 1);
        assert!(
            finished1.summary.contains("· 0:00 clicked"),
            "summary: {}",
            finished1.summary
        );
        assert_eq!(finished1.gaps, 0);
        assert_eq!(finished1.missing_transcript.as_deref(), Some("no_audio"));
        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn candidate_buffer_stays_bounded_and_keeps_the_whole_timeline() {
        let mut buffer = CandidateBuffer::new(1 << 20);
        let frame = |t| RgbaFrame::new(t, 32, 32, vec![0; 32 * 32 * 4]);
        let mut t = 0;
        let mut peak = 0;
        while t < 3 * 3_600_000 {
            buffer.push(frame(t), t % 10_000 == 0);
            peak = peak.max(buffer.len());
            t += buffer.interval().as_millis() as u64;
        }
        assert!(peak <= 256, "peak {peak}");
        assert!(buffer.interval() >= FRAME_SAMPLE_INTERVAL * 64);
        let frames = buffer.into_frames();
        assert_eq!(frames[0].t_ms, 0, "the start is kept");
        assert!(frames.windows(2).all(|w| w[0].t_ms < w[1].t_ms));
        let first_half = frames.iter().filter(|f| f.t_ms < 3 * 1_800_000).count();
        assert!(
            first_half * 3 > frames.len(),
            "{first_half} of {}",
            frames.len()
        );
    }

    #[test]
    fn candidate_buffer_keeps_urgent_frames_when_thinning() {
        let mut buffer = CandidateBuffer::new(40 * 4096);
        let frame = |t| RgbaFrame::new(t, 32, 32, vec![0; 32 * 32 * 4]);
        for t in 0..60 {
            buffer.push(frame(t * 220), t == 33);
        }
        assert!(buffer.len() < 60);
        assert_eq!(buffer.interval(), FRAME_SAMPLE_INTERVAL * 2);
        assert!(buffer.into_frames().iter().any(|f| f.t_ms == 33 * 220));
    }

    #[test]
    fn frames_that_may_show_a_system_prompt_are_dropped_but_never_the_first() {
        let mut buffer = CandidateBuffer::new(1 << 20);
        for t in [0, 220, 440, 660, 880] {
            buffer.push(RgbaFrame::new(t, 4, 4, vec![0; 64]), false);
        }
        buffer.drop_since(440);
        let times: Vec<u64> = buffer.into_frames().iter().map(|f| f.t_ms).collect();
        assert_eq!(times, [0, 220, 440]);
        let mut buffer = CandidateBuffer::new(1 << 20);
        buffer.push(RgbaFrame::new(500, 4, 4, vec![0; 64]), false);
        buffer.drop_since(0);
        assert_eq!(buffer.len(), 1);
    }

    #[test]
    fn candidates_are_small_and_recordings_keep_full_size() {
        let target = |mode, width, height| TargetInfo {
            mode,
            app: None,
            bundle_id: None,
            window_title: None,
            window_id: None,
            display_id: 1,
            frame: TargetFrame {
                x: 0.0,
                y: 0.0,
                width,
                height,
                scale: 2.0,
            },
        };
        let display = target(CaptureMode::Display, 1728.0, 1117.0);
        assert_eq!(capture_size(&display, CANDIDATE_EDGE), (480, 310));
        let region = target(CaptureMode::Region, 480.0, 320.0);
        assert_eq!(capture_size(&region, CANDIDATE_EDGE), (480, 320));
        if cfg!(any(target_os = "windows", target_os = "linux")) {
            assert_eq!(capture_size(&display, 2560.0), (1728, 1116));
            assert_eq!(capture_size(&region, 1280.0), (480, 320));
            let wide = target(CaptureMode::Display, 3440.0, 1440.0);
            assert_eq!(capture_size(&wide, 2560.0), (2560, 1072));
        } else {
            assert_eq!(capture_size(&display, 2560.0), (2560, 1654));
            assert_eq!(capture_size(&region, 1280.0), (960, 640));
        }

        let external = |mode, width, height| TargetInfo {
            frame: crate::screens::with_scale([-1920.0, 37.0, width, height], 1.0),
            ..target(mode, width, height)
        };
        let screen = external(CaptureMode::Display, 1920.0, 1080.0);
        assert_eq!(capture_size(&screen, 2560.0), (1920, 1080));
        assert_eq!(capture_size(&screen, CANDIDATE_EDGE), (480, 270));
        let region = external(CaptureMode::Region, 480.0, 320.0);
        assert_eq!(capture_size(&region, 1280.0), (480, 320));
        let above = TargetInfo {
            frame: crate::screens::with_scale([0.0, -1440.0, 2560.0, 1440.0], 2.0),
            ..target(CaptureMode::Display, 2560.0, 1440.0)
        };
        assert_eq!(capture_size(&above, 2560.0), (2560, 1440));
    }

    #[test]
    fn cached_window_hit_preserves_front_to_back_order_and_screen_coordinates() {
        let window = |id, x, y| TargetInfo {
            mode: CaptureMode::Window,
            app: Some(format!("App {id}")),
            bundle_id: None,
            window_title: Some(format!("Window {id}")),
            window_id: Some(id),
            display_id: 1,
            frame: TargetFrame {
                x,
                y,
                width: 200.0,
                height: 100.0,
                scale: 2.0,
            },
        };
        let windows = [window(1, -100.0, 20.0), window(2, 0.0, 0.0)];
        assert_eq!(
            selectable_window_at(&windows, 50.0, 50.0)
                .unwrap()
                .window_id,
            Some(1)
        );
        assert_eq!(
            selectable_window_at(&windows, 150.0, 50.0)
                .unwrap()
                .window_id,
            Some(2)
        );
        assert_eq!(
            selectable_window_at(&windows, -100.0, 20.0)
                .unwrap()
                .window_id,
            Some(1)
        );
        assert!(selectable_window_at(&windows, -101.0, 50.0).is_none());
        assert!(selectable_window_at(&[], 0.0, 0.0).is_none());
    }

    #[test]
    fn shared_resources_default_to_none_and_yield_when_peer_runs() {
        let engine = Engine::default_engine();
        assert_eq!(engine.resources(), SharedResources::none());
        assert_eq!(
            SharedResources::when_peer_absent(true),
            SharedResources::none()
        );
        assert_eq!(
            SharedResources::when_peer_absent(false),
            SharedResources::all()
        );
        let custom = SharedResources::none()
            .with_ingest_server(true)
            .with_delivery_retries(false)
            .with_global_shortcuts(false);
        let engine = engine.with_resources(custom);
        assert_eq!(engine.resources(), custom);
    }

    #[test]
    fn scroll_at_coalesces_momentum_wheel_streams_at_ingestion() {
        let (sender, _receiver) = flume::unbounded();
        let telemetry = SharedCaptureTelemetry::new(sender);
        telemetry.reset_for_session(TargetFrame {
            x: 0.0,
            y: 0.0,
            width: 1_000.0,
            height: 800.0,
            scale: 2.0,
        });
        for i in 0..10_000u64 {
            telemetry.scroll_at(i * 10, 500.0, 400.0, 0.25, -1.5);
        }
        telemetry.scroll_at(10_000 * 10 + 1_600, 200.0, 200.0, -2.0, 3.0);
        let (events, _) = telemetry.finish_session();
        assert_eq!(events.len(), 2);
        let InteractionEvent::Scroll {
            t, x, y, dx, dy, ..
        } = events[0]
        else {
            panic!("expected coalesced scroll");
        };
        assert_eq!(t, 99_990);
        assert!((x - 0.5).abs() < 1e-4 && (y - 0.5).abs() < 1e-4);
        assert!((dx - 2_500.0).abs() < 1e-2 && (dy - -15_000.0).abs() < 1e-2);
        assert!(matches!(
            events[1],
            InteractionEvent::Scroll {
                t: 101_600,
                dx: -2.0,
                dy: 3.0,
                ..
            }
        ));
    }
}
