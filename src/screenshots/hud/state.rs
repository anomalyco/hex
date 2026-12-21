//! Plain controller I/O and environment types shared by the session,
//! selection, pending-command, and controller modules.

use crate::app_settings::RecordKind;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudCommand, HudDisplay, HudError, HudInputChannel, HudOption, HudSelection, HudVisibility,
    HudWindow,
};

use super::settings::normalize_names;

/// Current display and eligible capture-window catalogs from the host. Empty
/// catalogs mean “not loaded yet”, which validates using the selection's own
/// embedded display/window but cannot detect a moved or closed window.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HudEnvironment {
    pub(crate) displays: Vec<HudDisplay>,
    pub(crate) windows: Vec<HudWindow>,
}

/// Real audio device availability for setup previews and live toggle
/// validation. Camera devices/authorization live in [`HudCameraCatalog`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HudAvailability {
    pub(crate) microphones: Vec<String>,
    pub(crate) system_audio_available: bool,
}

impl Default for HudAvailability {
    fn default() -> Self {
        Self {
            microphones: Vec::new(),
            system_audio_available: true,
        }
    }
}

impl HudAvailability {
    pub(crate) fn normalized(self) -> Self {
        Self {
            microphones: normalize_names(self.microphones),
            system_audio_available: self.system_audio_available,
        }
    }
}

/// Authorized-only camera listing plus whether the user can request access or
/// enable a camera. `authorized` means the device list is an authoritative
/// AVFoundation listing; empty authorized listings mean no camera exists.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct HudCameraCatalog {
    pub(crate) cameras: Vec<String>,
    pub(crate) labels: Vec<String>,
    pub(crate) available: bool,
    pub(crate) authorized: bool,
}

impl HudCameraCatalog {
    pub(crate) fn normalized(self) -> Self {
        let mut cameras = Vec::new();
        let mut labels = Vec::new();
        for (id, label) in self.cameras.into_iter().zip(self.labels) {
            let id = id.trim();
            let label = label.trim();
            if id.is_empty()
                || label.is_empty()
                || id.eq_ignore_ascii_case("default")
                || id.eq_ignore_ascii_case("none")
                || cameras.iter().any(|known| known == id)
            {
                continue;
            }
            cameras.push(id.to_owned());
            labels.push(label.to_owned());
        }
        Self {
            cameras,
            labels,
            available: self.available,
            authorized: self.authorized,
        }
    }
}

/// Which Screenshots recording entry opened or started the HUD. Direct still
/// and text shortcuts stay on their existing paths and never create a
/// `HudEntry`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HudEntry {
    Toolbar,
    Unified,
    RecordHotkey,
    PermissionResume,
    Direct,
}

/// Intent to open a HUD setup session. The host resolves the display under
/// the pointer into `selection`; `target` is the latest mode/intent (saved
/// `record_kind`, picker mode, or the latest denied recording request).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudOpenRequest {
    pub(crate) entry: HudEntry,
    pub(crate) target: RecordKind,
    pub(crate) selection: HudSelection,
}

/// A user choice the host persists through the Screenshots settings keys and
/// visibility prefs. Live mid-take toggles are session-only and never emit
/// one of these. Camera selection remembers a stable device ID (or `default`);
/// camera activation itself starts off every session and is never persisted.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HudPreference {
    RecordKind(RecordKind),
    ShowClicks(bool),
    ShowShortcuts(bool),
    Microphone(String),
    SystemAudio(bool),
    Camera(String),
    Video(HudOption),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HudCloseReason {
    Finished,
    SetupClosed,
}

/// Host-visible side effects beside emitted worker commands. Snapshot changes
/// remain the primary view input; effects drive persistence, window lifecycle,
/// accessibility notices, and ink/layer hooks.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HudEffect {
    SessionOpened {
        session_id: u64,
        generation: u64,
        entry: HudEntry,
    },
    /// A confirmed Discard returned setup on a fresh session id with the same
    /// valid selection, audio devices, options, and visibility.
    SessionReset {
        session_id: u64,
        generation: u64,
    },
    RecordingStarted {
        session_id: u64,
        generation: u64,
        start_host_ns: u64,
    },
    /// The engine acknowledged the stop. The live take is over, but the
    /// compact Processing HUD stays visible until delivery finishes.
    RecordingFinished {
        session_id: u64,
        generation: u64,
    },
    Closed {
        session_id: u64,
        reason: HudCloseReason,
    },
    Persist(HudPreference),
    VisibilityChanged {
        session_id: u64,
        generation: u64,
        visibility: HudVisibility,
    },
    DrawChanged {
        session_id: u64,
        generation: u64,
        draw: bool,
    },
    InputFallback {
        session_id: u64,
        generation: u64,
        channel: HudInputChannel,
        device: String,
    },
    InputFailed {
        session_id: u64,
        generation: u64,
        channel: HudInputChannel,
        error: HudError,
    },
    WorkerFailed {
        session_id: u64,
        generation: u64,
        error: HudError,
    },
    /// A delivery failure after the stop ack. It never reopens or mutates a
    /// HUD session; the host surfaces it through the existing delivery error
    /// path and keeps recoverable staging.
    DeliveryFailed {
        session_id: u64,
        error: HudError,
    },
    BarMoved {
        display_id: u32,
        origin: [f32; 2],
    },
    #[cfg(test)]
    PermissionDenied,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HudOutput {
    pub(crate) commands: Vec<HudCommand>,
    pub(crate) effects: Vec<HudEffect>,
}

impl HudOutput {
    pub(crate) fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.effects.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HudHotkeyOutcome {
    /// No HUD session is open: the host should open v15 (after the product
    /// gate and Screen Recording permission check).
    Open,
    /// Setup is already showing; focus it rather than replacing the person's
    /// selection or session effects.
    AlreadyOpen,
    /// Within 450 ms of the engine-acked start, or an accidental repeat.
    Debounced,
    /// Finish or Discard is already in flight.
    Busy,
    /// A Finish command was emitted.
    Finish,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudHotkeyResult {
    pub(crate) outcome: HudHotkeyOutcome,
    pub(crate) output: HudOutput,
}

/// Stable machine codes plus English source strings for `desktop::i18n::tr`.
/// No captured content ever reaches these.
pub(crate) const ERR_SELECTION_AREA: HudError =
    HudError::new("invalid_selection", "Choose a valid area to record");
pub(crate) const ERR_SELECTION_WINDOW: HudError =
    HudError::new("invalid_selection", "Choose a valid window to record");
pub(crate) const ERR_SELECTION_SCREEN: HudError = HudError::new(
    "invalid_selection",
    "The display is not available to record",
);
pub(crate) const ERR_SELECTION_FALLBACK: HudError = HudError::new(
    "selection_fallback",
    "The previous selection is no longer available",
);
pub(crate) const ERR_CAMERA_UNAVAILABLE: HudError =
    HudError::new("camera_unavailable", "The camera is not available");
pub(crate) const ERR_CAMERA_ACCESS_DENIED: HudError =
    HudError::new("camera_access_denied", "Camera access denied");
pub(crate) const ERR_CAMERA_DISCONNECTED: HudError =
    HudError::new("camera_disconnected", "The camera disconnected");
pub(crate) const ERR_CAMERA_FAILED: HudError = HudError::new("camera_failed", "Camera unavailable");
pub(crate) const ERR_CAMERA_TIMEOUT: HudError =
    HudError::new("camera_timeout", "Camera unavailable");
pub(crate) const ERR_SYSTEM_AUDIO_UNAVAILABLE: HudError =
    HudError::new("system_audio_unavailable", "System audio is not available");
pub(crate) const ERR_COMMAND_TIMEOUT: HudError =
    HudError::new("command_timeout", "The recording did not respond");
pub(crate) const ERR_INVALID_RESPONSE: HudError =
    HudError::new("invalid_response", "The recording did not respond");
pub(crate) const ERR_MICROPHONE_FALLBACK: HudError =
    HudError::new("input_fallback", "Using another microphone");
pub(crate) const ERR_SYSTEM_AUDIO_FALLBACK: HudError =
    HudError::new("input_fallback", "Using another audio source");

pub(crate) fn selection_error(target: RecordKind) -> HudError {
    match target {
        RecordKind::Area => ERR_SELECTION_AREA,
        RecordKind::Window => ERR_SELECTION_WINDOW,
        RecordKind::Screen => ERR_SELECTION_SCREEN,
    }
}

pub(crate) fn fallback_error(channel: HudInputChannel) -> HudError {
    match channel {
        HudInputChannel::Microphone => ERR_MICROPHONE_FALLBACK,
        HudInputChannel::SystemAudio => ERR_SYSTEM_AUDIO_FALLBACK,
        HudInputChannel::Camera => ERR_CAMERA_UNAVAILABLE,
    }
}
