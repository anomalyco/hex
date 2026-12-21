//! Pure model and protocol types for the recording HUD.
//!
//! Shared by the setup/live/menu views, the HUD controller, and the native
//! engine workers. Everything here is plain data and small state invariants:
//! no Rune, no clock reads, no I/O, no macOS-only types, so UI fixtures and
//! tests build on Linux. The controller owns reconciliation and worker
//! lifetimes; views are pure snapshot plus local mount/menu/focus state.

use crate::app_settings::{
    MaxResolution, RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind, RecordingCodec,
    RecordingQuality, ScreenshotSettings,
};

/// Smallest area side the setup HUD accepts, in points.
pub(crate) const MIN_SELECTION_SIDE: f32 = 48.0;
/// Chooser action for turning the camera off without forgetting the device.
pub(crate) const CAMERA_NONE: &str = "none";
/// The default Mac camera: the saved value when any available camera may be
/// used.
pub(crate) const CAMERA_DEFAULT: &str = "default";

// ─── Geometry ────────────────────────────────────────────────────────────────

/// A display the HUD can rest on, in global top-left points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HudDisplay {
    pub(crate) id: u32,
    pub(crate) frame: [f32; 4],
    pub(crate) visible_frame: [f32; 4],
    pub(crate) scale: f32,
    pub(crate) safe_top: f32,
}

impl From<&scrawl_capture::screens::Screen> for HudDisplay {
    fn from(screen: &scrawl_capture::screens::Screen) -> Self {
        Self {
            id: screen.id,
            frame: screen.frame.map(|value| value as f32),
            visible_frame: screen.visible.map(|value| value as f32),
            scale: screen.scale as f32,
            safe_top: screen.safe_top as f32,
        }
    }
}

/// The window picked for [`RecordKind::Window`], in global top-left points.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudWindow {
    pub(crate) id: u32,
    pub(crate) label: String,
    pub(crate) frame: [f32; 4],
}

/// Where a recording takes its picture. `frame` is the recorded rectangle in
/// global top-left points; `window` is present only for a window target.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudSelection {
    pub(crate) display: HudDisplay,
    pub(crate) frame: [f32; 4],
    pub(crate) window: Option<HudWindow>,
}

impl HudSelection {
    /// The display is known, but the user hasn't selected any pixels yet.
    pub(crate) fn empty_area(display: HudDisplay) -> Self {
        let [x, y, ..] = display.frame;
        Self::area(display, [x, y, 0.0, 0.0])
    }

    pub(crate) fn is_empty_area(&self) -> bool {
        self.window.is_none() && self.frame[2] == 0.0 && self.frame[3] == 0.0
    }

    pub(crate) fn full_display(display: HudDisplay) -> Self {
        Self {
            display,
            frame: display.frame,
            window: None,
        }
    }

    pub(crate) fn area(display: HudDisplay, frame: [f32; 4]) -> Self {
        Self {
            display,
            frame,
            window: None,
        }
    }

    pub(crate) fn window(display: HudDisplay, window: HudWindow) -> Self {
        Self {
            frame: window.frame,
            window: Some(window),
            display,
        }
    }

    /// Whether this selection can start a recording for `target`. A window
    /// must still exist and match its frame; an area must be inside the
    /// display and at least [`MIN_SELECTION_SIDE`] a side.
    pub(crate) fn valid_for(&self, target: RecordKind) -> bool {
        match target {
            RecordKind::Screen => self.window.is_none() && self.frame == self.display.frame,
            RecordKind::Area => self.window.is_none() && valid_area(self.frame, self.display.frame),
            RecordKind::Window => self.window.as_ref().is_some_and(|window| {
                window.id != 0 && window.frame == self.frame && finite_rect(self.frame)
            }),
        }
    }
}

fn finite_rect([x, y, width, height]: [f32; 4]) -> bool {
    x.is_finite()
        && y.is_finite()
        && width.is_finite()
        && height.is_finite()
        && width > 0.0
        && height > 0.0
}

fn valid_area(frame: [f32; 4], bounds: [f32; 4]) -> bool {
    if !finite_rect(frame) || !finite_rect(bounds) {
        return false;
    }
    let [x, y, width, height] = frame;
    let [bx, by, bw, bh] = bounds;
    x >= bx
        && y >= by
        && x + width <= bx + bw
        && y + height <= by + bh
        && width >= MIN_SELECTION_SIDE
        && height >= MIN_SELECTION_SIDE
}

// ─── Recording choices ───────────────────────────────────────────────────────

/// How a recording is made, matching the persisted Screenshots settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct HudOptions {
    /// One pixel a point; `false` is Retina 2× (the default).
    pub(crate) scale_to_1x: bool,
    pub(crate) max_resolution: MaxResolution,
    pub(crate) fps: u32,
    pub(crate) codec: RecordingCodec,
    pub(crate) quality: RecordingQuality,
}

impl Default for HudOptions {
    fn default() -> Self {
        Self {
            scale_to_1x: false,
            max_resolution: MaxResolution::Original,
            fps: 60,
            codec: RecordingCodec::H264,
            quality: RecordingQuality::High,
        }
    }
}

impl HudOptions {
    pub(crate) fn from_settings(settings: &ScreenshotSettings) -> Self {
        Self {
            scale_to_1x: settings.scale_to_1x,
            max_resolution: settings.max_resolution,
            fps: settings.fps(),
            codec: settings.record_codec,
            quality: settings.quality,
        }
    }
}

/// The camera overlay's frame shape.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum HudCameraFrame {
    #[default]
    Circle,
    Square,
    Portrait,
}

impl HudCameraFrame {
    pub(crate) const ALL: [Self; 3] = [Self::Circle, Self::Square, Self::Portrait];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Circle => "Circle",
            Self::Square => "Square",
            Self::Portrait => "Portrait",
        }
    }

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Square => "square",
            Self::Portrait => "portrait",
        }
    }
}

/// One recorded option chosen from the Recording options menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HudOption {
    OneX(bool),
    MaxResolution(MaxResolution),
    Fps(u32),
    Codec(RecordingCodec),
    Quality(RecordingQuality),
    CameraFrame(HudCameraFrame),
}

impl HudOption {
    pub(crate) fn apply(self, options: &mut HudOptions, camera_frame: &mut HudCameraFrame) {
        match self {
            Self::OneX(on) => options.scale_to_1x = on,
            Self::MaxResolution(size) => options.max_resolution = size,
            Self::Fps(fps) => options.fps = fps,
            Self::Codec(codec) => options.codec = codec,
            Self::Quality(quality) => options.quality = quality,
            Self::CameraFrame(frame) => *camera_frame = frame,
        }
    }
}

/// The two persisted "Show on recording HUD" switches. Both default on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct HudVisibility {
    pub(crate) show_clicks: bool,
    pub(crate) show_shortcuts: bool,
}

impl Default for HudVisibility {
    fn default() -> Self {
        Self {
            show_clicks: true,
            show_shortcuts: true,
        }
    }
}

/// Per-take effects. `clicks` and `keys` are chosen in setup and reset off
/// for every new session; `draw` starts off every take and is toggled live.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct HudEffects {
    pub(crate) clicks: bool,
    pub(crate) keys: bool,
    pub(crate) draw: bool,
}

/// One input channel that can be enabled live.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum HudInputChannel {
    Microphone,
    SystemAudio,
    Camera,
}

/// The two channels with level meters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HudMeterChannel {
    Microphone,
    SystemAudio,
}

impl From<HudMeterChannel> for HudInputChannel {
    fn from(channel: HudMeterChannel) -> Self {
        match channel {
            HudMeterChannel::Microphone => Self::Microphone,
            HudMeterChannel::SystemAudio => Self::SystemAudio,
        }
    }
}

// ─── Devices and meters ──────────────────────────────────────────────────────

/// Real devices, their availability, and the live/setup input switches.
/// Camera IDs are opaque. Only their corresponding labels belong in the UI.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HudDevices {
    pub(crate) microphones: Vec<String>,
    pub(crate) microphone: String,
    pub(crate) microphone_on: bool,
    pub(crate) system_audio: bool,
    pub(crate) system_audio_available: bool,
    pub(crate) cameras: Vec<String>,
    pub(crate) camera_labels: Vec<String>,
    /// Selected stable ID or CAMERA_DEFAULT, even when switched off.
    pub(crate) camera: String,
    pub(crate) camera_on: bool,
    /// The user can request access or enable a camera.
    pub(crate) camera_available: bool,
}

impl Default for HudDevices {
    fn default() -> Self {
        Self {
            microphones: Vec::new(),
            microphone: RECORD_MICROPHONE_DEFAULT.to_owned(),
            microphone_on: true,
            system_audio: false,
            system_audio_available: true,
            cameras: Vec::new(),
            camera_labels: Vec::new(),
            camera: CAMERA_DEFAULT.to_owned(),
            camera_on: false,
            camera_available: false,
        }
    }
}

/// One real peak frame: five bars normalized to 0..=1 and its host clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct HudMeterLevel {
    pub(crate) peaks: [f32; 5],
    pub(crate) host_ns: u64,
}

/// The latest real levels for each metered input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct HudMeters {
    pub(crate) microphone: Option<HudMeterLevel>,
    pub(crate) system_audio: Option<HudMeterLevel>,
}

// ─── Controller snapshot and actions ────────────────────────────────────────

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HudPhase {
    Setup,
    Recording,
    Processing,
}

/// A terminal error or visible inline notice. `code` is a stable machine
/// code for tracing/tests; `message_key` is an interface-language source
/// string for `desktop::i18n::tr`, never captured content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HudError {
    pub(crate) code: &'static str,
    pub(crate) message_key: &'static str,
}

impl HudError {
    pub(crate) const fn new(code: &'static str, message_key: &'static str) -> Self {
        Self { code, message_key }
    }
}

/// What the views draw. Pure data: no handles, clocks, or I/O.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudSnapshot {
    pub(crate) session_id: u64,
    pub(crate) phase: HudPhase,
    pub(crate) target: RecordKind,
    pub(crate) selection: HudSelection,
    pub(crate) devices: HudDevices,
    pub(crate) options: HudOptions,
    pub(crate) visibility: HudVisibility,
    pub(crate) effects: HudEffects,
    pub(crate) camera_frame: HudCameraFrame,
    pub(crate) meters: HudMeters,
    /// Host-clock nanoseconds when the engine acked recording start.
    pub(crate) timer_start_host_ns: Option<u64>,
    pub(crate) pending_cmd: Option<HudPending>,
    pub(crate) status: Option<HudError>,
    /// Discard confirmation is armed; timer and grip stay visible.
    pub(crate) confirming_discard: bool,
}

impl HudSnapshot {
    /// A fresh setup session. Every take's optional effects start off, even
    /// though both tiles stay visible by default.
    pub(crate) fn new(session_id: u64, target: RecordKind, selection: HudSelection) -> Self {
        Self {
            session_id,
            phase: HudPhase::Setup,
            target,
            selection,
            devices: HudDevices::default(),
            options: HudOptions::default(),
            visibility: HudVisibility::default(),
            effects: HudEffects::default(),
            camera_frame: HudCameraFrame::default(),
            meters: HudMeters::default(),
            timer_start_host_ns: None,
            pending_cmd: None,
            status: None,
            confirming_discard: false,
        }
    }

    /// Starts a new HUD session while keeping the person's valid selection,
    /// devices, options, visibility prefs, and camera frame. The camera starts
    /// off. Effects, timer, pending command, notice and discard confirmation reset.
    pub(crate) fn begin_new_session(&mut self, session_id: u64) {
        self.session_id = session_id;
        self.phase = HudPhase::Setup;
        self.devices.camera_on = false;
        self.effects = HudEffects::default();
        self.meters = HudMeters::default();
        self.timer_start_host_ns = None;
        self.pending_cmd = None;
        self.status = None;
        self.confirming_discard = false;
    }

    /// Persisted visibility changes; hiding a tile turns its effect off at
    /// once, while showing never enables capture.
    pub(crate) fn set_visibility(&mut self, visibility: HudVisibility) {
        self.visibility = visibility;
        if !visibility.show_clicks {
            self.effects.clicks = false;
        }
        if !visibility.show_shortcuts {
            self.effects.keys = false;
        }
    }

    pub(crate) fn set_show_clicks(&mut self, show: bool) {
        let visibility = HudVisibility {
            show_clicks: show,
            ..self.visibility
        };
        self.set_visibility(visibility);
    }

    pub(crate) fn set_show_shortcuts(&mut self, show: bool) {
        let visibility = HudVisibility {
            show_shortcuts: show,
            ..self.visibility
        };
        self.set_visibility(visibility);
    }

    pub(crate) fn set_clicks(&mut self, on: bool) {
        self.effects.clicks = on && self.visibility.show_clicks;
    }

    pub(crate) fn set_keystrokes(&mut self, on: bool) {
        self.effects.keys = on && self.visibility.show_shortcuts;
    }

    pub(crate) fn set_draw(&mut self, on: bool) {
        self.effects.draw = on;
    }

    pub(crate) fn apply_option(&mut self, option: HudOption) {
        option.apply(&mut self.options, &mut self.camera_frame);
    }

    /// The resolved Start command payload: only effects that are both
    /// session-enabled and still visible, and inputs that are on with a real
    /// device. Draw always starts a take off.
    pub(crate) fn start_spec(&self) -> HudStartSpec {
        HudStartSpec {
            target: self.target,
            selection: self.selection.clone(),
            options: self.options,
            clicks: self.effects.clicks && self.visibility.show_clicks,
            keys: self.effects.keys && self.visibility.show_shortcuts,
            microphone: self.devices.microphone.clone(),
            microphone_on: self.devices.microphone_on
                && self.devices.microphone != RECORD_MICROPHONE_NONE,
            system_audio_on: self.devices.system_audio && self.devices.system_audio_available,
            camera: self.devices.camera.clone(),
            camera_on: self.devices.camera_available
                && self.devices.camera_on
                && self.devices.camera != CAMERA_NONE,
            camera_frame: self.camera_frame,
        }
    }

    /// Whole seconds since the engine-acked start, floored for `m:ss`.
    pub(crate) fn elapsed_seconds(&self, now_host_ns: u64) -> Option<u64> {
        if self.phase != HudPhase::Recording {
            return None;
        }
        self.timer_start_host_ns
            .map(|start| now_host_ns.saturating_sub(start) / 1_000_000_000)
    }
}

/// A UI action for the controller. Views are pure: they emit these and never
/// touch settings, preferences, or workers themselves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HudAction {
    Target(RecordKind),
    Window(HudWindow),
    Area([f32; 4]),
    Dimension {
        width: f32,
        height: f32,
    },
    /// A setup input tile or live cell toggled (mic, system audio, camera).
    Tile(HudInputChannel),
    /// A real device chosen from a device menu.
    Device(HudDevice),
    Option(HudOption),
    ShowClicks(bool),
    ShowShortcuts(bool),
    /// Session-only click/key effect toggles; off for every new session.
    ClickHighlights(bool),
    Keystrokes(bool),
    Draw(bool),
    Start,
    Finish,
    AskDiscard,
    Keep,
    ConfirmDiscard,
    /// Live bar top-left in display-local points.
    MoveBar {
        display_id: u32,
        origin: [f32; 2],
    },
    #[allow(dead_code, reason = "inert contract action retained for UI parity")]
    OpenSettings,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum HudDevice {
    Microphone(String),
    Camera(String),
}

// ─── Native engine protocol ─────────────────────────────────────────────────
//
// One bounded command/status path per worker (controller owns timeouts;
// workers ack every accepted command). The types live in this hex-crate
// model because both the controller (`src/screenshots/hud/*`) and host-side
// workers share them; engine crates (`scrawl-capture`, `capture-core`) own
// their media internals and adapt at the capture_host boundary, so no crate
// depends back on `hex`. Session id + generation fence stale acks/statuses;
// `cmd_id` correlates one command's terminal ack. Queues are never unbounded:
// callers turn full/disconnected/timeout into a terminal error ack.

/// Setup-only real meter/camera preview request. Session and generation live
/// on the enclosing [`HudCommand`] and are echoed by worker frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HudPreviewConfig {
    pub(crate) microphone: String,
    pub(crate) system_audio: bool,
    /// Camera to preview, or `None` when the camera is off.
    pub(crate) camera: Option<String>,
}

/// Resolved Start payload: what the take records, its inputs, and the
/// effect layers enabled at Start.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudStartSpec {
    pub(crate) target: RecordKind,
    pub(crate) selection: HudSelection,
    pub(crate) options: HudOptions,
    pub(crate) clicks: bool,
    pub(crate) keys: bool,
    pub(crate) microphone: String,
    pub(crate) microphone_on: bool,
    pub(crate) system_audio_on: bool,
    pub(crate) camera: String,
    pub(crate) camera_on: bool,
    pub(crate) camera_frame: HudCameraFrame,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HudCommandBody {
    Preview(HudPreviewConfig),
    StopPreview,
    Start(HudStartSpec),
    SetInput { channel: HudInputChannel, on: bool },
    Finish,
    Discard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HudCommandKind {
    Preview,
    StopPreview,
    Start,
    SetInput(HudInputChannel),
    Finish,
    Discard,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudCommand {
    pub(crate) cmd_id: u64,
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
    pub(crate) body: HudCommandBody,
}

impl HudCommand {
    pub(crate) fn new(cmd_id: u64, session_id: u64, generation: u64, body: HudCommandBody) -> Self {
        Self {
            cmd_id,
            session_id,
            generation,
            body,
        }
    }

    pub(crate) fn kind(&self) -> HudCommandKind {
        match &self.body {
            HudCommandBody::Preview(_) => HudCommandKind::Preview,
            HudCommandBody::StopPreview => HudCommandKind::StopPreview,
            HudCommandBody::Start(_) => HudCommandKind::Start,
            HudCommandBody::SetInput { channel, .. } => HudCommandKind::SetInput(*channel),
            HudCommandBody::Finish => HudCommandKind::Finish,
            HudCommandBody::Discard => HudCommandKind::Discard,
        }
    }

    pub(crate) fn pending(&self) -> HudPending {
        HudPending {
            cmd_id: self.cmd_id,
            kind: self.kind(),
        }
    }
}

/// The command a live/setup UI is waiting on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct HudPending {
    pub(crate) cmd_id: u64,
    pub(crate) kind: HudCommandKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HudAckBody {
    Preview,
    PreviewStopped,
    Started {
        start_host_ns: u64,
    },
    Input {
        channel: HudInputChannel,
        on: bool,
        /// Source the worker actually used when the requested one was not
        /// available (for example a fallback microphone), for the UI notice.
        fallback: Option<String>,
    },
    Finished,
    Discarded,
}

/// Every command ends in exactly one terminal ack. A stale ack (older
/// command, session, or generation) is ignored by the controller.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudAck {
    pub(crate) cmd_id: u64,
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
    pub(crate) result: Result<HudAckBody, HudError>,
}

impl HudAck {
    pub(crate) fn answers(&self, command: &HudCommand) -> bool {
        self.cmd_id == command.cmd_id
            && self.session_id == command.session_id
            && self.generation == command.generation
    }

    /// A terminal error ack for a command whose queue disconnected or timed
    /// out; no silent failure.
    pub(crate) fn failed(command: &HudCommand, error: HudError) -> Self {
        Self {
            cmd_id: command.cmd_id,
            session_id: command.session_id,
            generation: command.generation,
            result: Err(error),
        }
    }
}

/// Real level frame tagged with the session/generation it belongs to. The
/// worker's own layout is unchanged here; the controller drops frames whose
/// epoch is stale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HudLevelFrame {
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
    pub(crate) channel: HudMeterChannel,
    pub(crate) peaks: [f32; 5],
    pub(crate) host_ns: u64,
}

impl HudLevelFrame {
    pub(crate) fn is_current(&self, session_id: u64, generation: u64) -> bool {
        self.session_id == session_id && self.generation == generation
    }

    #[allow(dead_code, reason = "worker level frames adapt through this helper")]
    pub(crate) fn level(&self) -> HudMeterLevel {
        HudMeterLevel {
            peaks: self.peaks,
            host_ns: self.host_ns,
        }
    }
}

/// Worker-originated status. Same fencing rules as acks: stale epochs are
/// ignored; an engine-side input change carries a visible notice reason.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HudStatus {
    Levels(HudLevelFrame),
    Input {
        session_id: u64,
        generation: u64,
        channel: HudInputChannel,
        on: bool,
        reason: Option<HudError>,
    },
    Failed {
        session_id: u64,
        generation: u64,
        error: HudError,
    },
}

impl HudStatus {
    pub(crate) fn is_current(&self, session_id: u64, generation: u64) -> bool {
        match self {
            Self::Levels(frame) => frame.is_current(session_id, generation),
            Self::Input {
                session_id: status_session,
                generation: status_generation,
                ..
            }
            | Self::Failed {
                session_id: status_session,
                generation: status_generation,
                ..
            } => *status_session == session_id && *status_generation == generation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display() -> HudDisplay {
        HudDisplay {
            id: 1,
            frame: [0.0, 0.0, 1440.0, 900.0],
            visible_frame: [0.0, 25.0, 1440.0, 875.0],
            scale: 2.0,
            safe_top: 25.0,
        }
    }

    fn window(label: &str, frame: [f32; 4]) -> HudWindow {
        HudWindow {
            id: 12,
            label: label.to_owned(),
            frame,
        }
    }

    #[test]
    fn screen_adapts_the_display_bounds() {
        let screen = scrawl_capture::screens::Screen {
            id: 7,
            frame: [10.0, 20.0, 1280.0, 720.0],
            visible: [10.0, 45.0, 1280.0, 695.0],
            scale: 2.0,
            safe_top: 25.0,
        };
        let hud = HudDisplay::from(&screen);
        assert_eq!(hud.id, 7);
        assert_eq!(hud.frame, [10.0, 20.0, 1280.0, 720.0]);
        assert_eq!(hud.visible_frame, [10.0, 45.0, 1280.0, 695.0]);
        assert_eq!(hud.scale, 2.0);
        assert_eq!(hud.safe_top, 25.0);
    }

    #[test]
    fn selection_validity_matches_each_target() {
        let display = display();
        let screen = HudSelection::full_display(display);
        assert!(screen.valid_for(RecordKind::Screen));
        assert!(!screen.valid_for(RecordKind::Window));

        let area = HudSelection::area(display, [100.0, 100.0, 320.0, 180.0]);
        assert!(area.valid_for(RecordKind::Area));
        assert!(!area.valid_for(RecordKind::Screen));
        assert!(!area.valid_for(RecordKind::Window));

        let small = HudSelection::area(display, [100.0, 100.0, 47.0, 180.0]);
        assert!(!small.valid_for(RecordKind::Area));
        let outside = HudSelection::area(display, [1400.0, 100.0, 100.0, 100.0]);
        assert!(!outside.valid_for(RecordKind::Area));
        let nan = HudSelection::area(display, [100.0, 100.0, f32::NAN, 100.0]);
        assert!(!nan.valid_for(RecordKind::Area));

        let frame = [200.0, 150.0, 500.0, 300.0];
        let window_selection = HudSelection::window(display, window("Editor", frame));
        assert!(window_selection.valid_for(RecordKind::Window));
        let mismatched = HudSelection {
            frame: [0.0, 0.0, 500.0, 300.0],
            ..window_selection.clone()
        };
        assert!(!mismatched.valid_for(RecordKind::Window));
        let closed = HudSelection {
            window: None,
            ..window_selection
        };
        assert!(!closed.valid_for(RecordKind::Window));
    }

    #[test]
    fn new_session_starts_with_visible_optional_tiles_but_effects_off() {
        let selection = HudSelection::full_display(display());
        let snapshot = HudSnapshot::new(3, RecordKind::Screen, selection.clone());
        assert_eq!(snapshot.session_id, 3);
        assert_eq!(snapshot.phase, HudPhase::Setup);
        assert_eq!(snapshot.selection, selection);
        assert!(snapshot.visibility.show_clicks);
        assert!(snapshot.visibility.show_shortcuts);
        assert_eq!(snapshot.effects, HudEffects::default());
        assert!(!snapshot.effects.clicks);
        assert!(!snapshot.effects.keys);
        assert!(!snapshot.effects.draw);
        assert_eq!(snapshot.camera_frame, HudCameraFrame::Circle);
        assert_eq!(snapshot.options, HudOptions::default());
        assert_eq!(snapshot.options.fps, 60);
        assert_eq!(snapshot.options.codec, RecordingCodec::H264);
        assert_eq!(snapshot.options.quality, RecordingQuality::High);
        assert_eq!(snapshot.devices.microphone, RECORD_MICROPHONE_DEFAULT);
        assert!(snapshot.devices.microphone_on);
        assert!(!snapshot.devices.system_audio);
        assert_eq!(snapshot.devices.camera, CAMERA_DEFAULT);
        assert!(!snapshot.devices.camera_on);
        assert_eq!(snapshot.timer_start_host_ns, None);
        assert_eq!(snapshot.pending_cmd, None);
        assert_eq!(snapshot.status, None);
        assert!(!snapshot.confirming_discard);
        assert_eq!(snapshot.elapsed_seconds(10_000_000_000), None);
    }

    #[test]
    fn hiding_a_tile_disables_its_effect_and_showing_never_enables_it() {
        let selection = HudSelection::full_display(display());
        let mut snapshot = HudSnapshot::new(4, RecordKind::Screen, selection);

        snapshot.set_clicks(true);
        snapshot.set_keystrokes(true);
        assert!(snapshot.effects.clicks);
        assert!(snapshot.effects.keys);

        snapshot.set_show_clicks(false);
        assert!(!snapshot.effects.clicks);
        assert_eq!(
            snapshot.visibility,
            HudVisibility {
                show_clicks: false,
                show_shortcuts: true
            }
        );
        snapshot.set_clicks(true);
        assert!(!snapshot.effects.clicks, "hidden clicks cannot be enabled");
        snapshot.set_show_clicks(true);
        assert!(!snapshot.effects.clicks, "showing never enables capture");
        snapshot.set_clicks(true);
        assert!(snapshot.effects.clicks);

        snapshot.set_show_shortcuts(false);
        assert!(!snapshot.effects.keys);
        snapshot.set_keystrokes(true);
        assert!(!snapshot.effects.keys, "hidden shortcuts cannot be enabled");
        snapshot.set_show_shortcuts(true);
        assert!(!snapshot.effects.keys, "showing never enables capture");
    }

    #[test]
    fn begin_new_session_resets_take_state_and_keeps_setup_choices() {
        let selection = HudSelection::full_display(display());
        let mut snapshot = HudSnapshot::new(1, RecordKind::Screen, selection.clone());
        snapshot.options.fps = 30;
        snapshot.options.max_resolution = MaxResolution::P1080;
        snapshot.devices.microphones = vec!["Studio Display Microphone".into()];
        snapshot.devices.microphone = "Studio Display Microphone".into();
        snapshot.devices.system_audio = true;
        snapshot.devices.cameras = vec!["camera-1".into()];
        snapshot.devices.camera_labels = vec!["Studio camera".into()];
        snapshot.devices.camera = "camera-1".into();
        snapshot.devices.camera_on = true;
        snapshot.devices.camera_available = true;
        snapshot.camera_frame = HudCameraFrame::Portrait;
        snapshot.set_show_clicks(false);
        snapshot.set_keystrokes(false);
        snapshot.set_clicks(true);
        snapshot.set_draw(true);
        snapshot.phase = HudPhase::Recording;
        snapshot.timer_start_host_ns = Some(1_000_000_000);
        snapshot.meters.microphone = Some(HudMeterLevel {
            peaks: [0.2; 5],
            host_ns: 2_000_000_000,
        });
        snapshot.pending_cmd = Some(HudPending {
            cmd_id: 9,
            kind: HudCommandKind::Finish,
        });
        snapshot.status = Some(HudError::new(
            "finish_failed",
            "Could not finish the recording",
        ));
        snapshot.confirming_discard = true;

        snapshot.begin_new_session(2);

        assert_eq!(snapshot.session_id, 2);
        assert_eq!(snapshot.phase, HudPhase::Setup);
        assert_eq!(snapshot.target, RecordKind::Screen);
        assert_eq!(snapshot.selection, selection);
        assert_eq!(snapshot.options.fps, 30);
        assert_eq!(snapshot.options.max_resolution, MaxResolution::P1080);
        assert_eq!(snapshot.devices.microphone, "Studio Display Microphone");
        assert!(snapshot.devices.system_audio);
        assert_eq!(snapshot.devices.camera, "camera-1");
        assert!(!snapshot.devices.camera_on);
        assert_eq!(snapshot.camera_frame, HudCameraFrame::Portrait);
        assert!(!snapshot.visibility.show_clicks);
        assert!(snapshot.visibility.show_shortcuts);
        assert_eq!(snapshot.effects, HudEffects::default());
        assert_eq!(snapshot.meters, HudMeters::default());
        assert_eq!(snapshot.timer_start_host_ns, None);
        assert_eq!(snapshot.pending_cmd, None);
        assert_eq!(snapshot.status, None);
        assert!(!snapshot.confirming_discard);
    }

    #[test]
    fn options_apply_through_video_and_camera_frame_fields() {
        let selection = HudSelection::full_display(display());
        let mut snapshot = HudSnapshot::new(5, RecordKind::Area, selection);
        snapshot.apply_option(HudOption::OneX(true));
        snapshot.apply_option(HudOption::MaxResolution(MaxResolution::P720));
        snapshot.apply_option(HudOption::Fps(30));
        snapshot.apply_option(HudOption::Codec(RecordingCodec::Hevc));
        snapshot.apply_option(HudOption::Quality(RecordingQuality::Low));
        snapshot.apply_option(HudOption::CameraFrame(HudCameraFrame::Square));
        assert!(snapshot.options.scale_to_1x);
        assert_eq!(snapshot.options.max_resolution, MaxResolution::P720);
        assert_eq!(snapshot.options.fps, 30);
        assert_eq!(snapshot.options.codec, RecordingCodec::Hevc);
        assert_eq!(snapshot.options.quality, RecordingQuality::Low);
        assert_eq!(snapshot.camera_frame, HudCameraFrame::Square);
        assert_eq!(
            HudCameraFrame::ALL.map(HudCameraFrame::id),
            ["circle", "square", "portrait"]
        );
        assert_eq!(
            HudCameraFrame::ALL.map(HudCameraFrame::name),
            ["Circle", "Square", "Portrait"]
        );
    }

    #[test]
    fn start_spec_only_carries_enabled_visible_effects_and_real_inputs() {
        let selection = HudSelection::full_display(display());
        let mut snapshot = HudSnapshot::new(6, RecordKind::Screen, selection);
        snapshot.options = HudOptions::from_settings(&ScreenshotSettings::default());
        snapshot.set_clicks(true);
        snapshot.set_keystrokes(true);
        snapshot.set_draw(true);
        snapshot.devices.microphone_on = true;
        snapshot.devices.system_audio = true;
        snapshot.devices.system_audio_available = false;
        snapshot.devices.camera = "camera-1".into();
        snapshot.devices.camera_on = true;
        assert!(
            !snapshot.start_spec().camera_on,
            "unavailable camera is not started"
        );
        snapshot.devices.camera_available = true;
        snapshot.camera_frame = HudCameraFrame::Portrait;

        let spec = snapshot.start_spec();
        assert_eq!(spec.target, RecordKind::Screen);
        assert_eq!(spec.options, snapshot.options);
        assert!(spec.clicks);
        assert!(spec.keys);
        assert!(spec.microphone_on);
        assert!(
            !spec.system_audio_on,
            "unavailable system audio is not started"
        );
        assert!(spec.camera_on);
        assert_eq!(spec.camera, "camera-1");
        assert_eq!(spec.camera_frame, HudCameraFrame::Portrait);

        snapshot.set_show_clicks(false);
        snapshot.devices.microphone = RECORD_MICROPHONE_NONE.into();
        snapshot.devices.camera = CAMERA_NONE.into();
        let spec = snapshot.start_spec();
        assert!(!spec.clicks, "hidden clicks are not in the start spec");
        assert!(spec.keys);
        assert!(!spec.microphone_on, "no microphone is not started");
        assert!(!spec.camera_on, "no camera is not started");
    }

    #[test]
    fn timer_floors_whole_seconds_from_the_engine_start_ack() {
        let selection = HudSelection::full_display(display());
        let mut snapshot = HudSnapshot::new(7, RecordKind::Screen, selection);
        snapshot.phase = HudPhase::Recording;
        let start = 2_000_000_000;
        snapshot.timer_start_host_ns = Some(start);
        assert_eq!(snapshot.elapsed_seconds(start), Some(0));
        assert_eq!(snapshot.elapsed_seconds(start + 999_999_999), Some(0));
        assert_eq!(snapshot.elapsed_seconds(start + 1_000_000_000), Some(1));
        assert_eq!(snapshot.elapsed_seconds(start + 125_700_000_000), Some(125));
        assert_eq!(
            snapshot.elapsed_seconds(start - 5),
            Some(0),
            "clock before start never underflows"
        );
        snapshot.timer_start_host_ns = None;
        assert_eq!(snapshot.elapsed_seconds(start), None);
    }

    #[test]
    fn command_acks_correlate_cmd_session_and_generation() {
        let command = HudCommand::new(
            41,
            3,
            2,
            HudCommandBody::SetInput {
                channel: HudInputChannel::Camera,
                on: true,
            },
        );
        assert_eq!(
            command.kind(),
            HudCommandKind::SetInput(HudInputChannel::Camera)
        );
        assert_eq!(
            command.pending(),
            HudPending {
                cmd_id: 41,
                kind: HudCommandKind::SetInput(HudInputChannel::Camera),
            }
        );

        let ack = HudAck {
            cmd_id: 41,
            session_id: 3,
            generation: 2,
            result: Ok(HudAckBody::Input {
                channel: HudInputChannel::Camera,
                on: true,
                fallback: None,
            }),
        };
        assert!(ack.answers(&command));

        for stale in [
            HudAck {
                cmd_id: 40,
                ..ack.clone()
            },
            HudAck {
                session_id: 2,
                ..ack.clone()
            },
            HudAck {
                generation: 1,
                ..ack.clone()
            },
        ] {
            assert!(!stale.answers(&command), "{stale:?} must be ignored");
        }

        let error = HudError::new("queue_timeout", "The recording input did not respond");
        let failed = HudAck::failed(&command, error.clone());
        assert!(failed.answers(&command));
        assert_eq!(failed.result, Err(error));
    }

    #[test]
    fn status_frames_are_fenced_by_session_and_generation() {
        let frame = HudLevelFrame {
            session_id: 9,
            generation: 4,
            channel: HudMeterChannel::Microphone,
            peaks: [0.1, 0.2, 0.3, 0.2, 0.1],
            host_ns: 44,
        };
        assert!(frame.is_current(9, 4));
        assert!(!frame.is_current(9, 3));
        assert!(!frame.is_current(8, 4));
        assert_eq!(
            frame.level(),
            HudMeterLevel {
                peaks: [0.1, 0.2, 0.3, 0.2, 0.1],
                host_ns: 44,
            }
        );

        let notices = [
            HudStatus::Levels(frame),
            HudStatus::Input {
                session_id: 9,
                generation: 4,
                channel: HudInputChannel::Camera,
                on: false,
                reason: Some(HudError::new(
                    "camera_disconnected",
                    "The camera disconnected",
                )),
            },
            HudStatus::Failed {
                session_id: 9,
                generation: 4,
                error: HudError::new("worker_stopped", "The recording stopped"),
            },
        ];
        for notice in notices {
            assert!(notice.is_current(9, 4));
            assert!(!notice.is_current(9, 5));
            assert!(!notice.is_current(10, 4));
        }
    }

    #[test]
    fn meter_channels_map_to_input_channels() {
        assert_eq!(
            HudInputChannel::from(HudMeterChannel::Microphone),
            HudInputChannel::Microphone
        );
        assert_eq!(
            HudInputChannel::from(HudMeterChannel::SystemAudio),
            HudInputChannel::SystemAudio
        );
    }

    #[test]
    fn preview_config_distinguishes_camera_off_from_a_device() {
        let off = HudPreviewConfig {
            microphone: RECORD_MICROPHONE_DEFAULT.into(),
            system_audio: true,
            camera: None,
        };
        assert_eq!(off.camera, None);
        let on = HudPreviewConfig {
            camera: Some("FaceTime HD Camera".into()),
            ..off.clone()
        };
        assert_eq!(on.camera.as_deref(), Some("FaceTime HD Camera"));
        assert_eq!(CAMERA_DEFAULT, "default");
    }
}
