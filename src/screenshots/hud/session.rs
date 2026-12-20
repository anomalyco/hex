//! Per-session state: the authoritative snapshot, its fenced epoch, the one
//! outstanding command, and the last setup preview configuration.

use crate::app_settings::RECORD_MICROPHONE_NONE;
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_NONE, HudCommandKind, HudDevices, HudPreviewConfig, HudSnapshot,
};

use super::pending::PendingCommand;
use super::settings::HudSettings;
use super::state::HudAvailability;

/// Session token plus worker generation. `session_id` identifies one HUD
/// open / discard-return session; `generation` advances on every preview
/// configuration change, on entering recording, on Start failure recovery,
/// and on every new session. Acks, worker statuses, and level frames from any
/// other epoch are stale and ignored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Epoch {
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
}

pub(crate) struct Session {
    pub(crate) snapshot: HudSnapshot,
    pub(crate) epoch: Epoch,
    pub(crate) pending: Option<PendingCommand>,
    /// The last Preview command's configuration; `None` while recording or
    /// after a Start command stopped preview.
    pub(crate) preview_config: Option<HudPreviewConfig>,
    /// A ready selected target opened directly; its exact selection may be
    /// smaller than the setup editor's minimum area.
    pub(crate) direct_ready: bool,
    /// The overlay stopped presenting during this session. An active
    /// recording is preserved; a pending Start resolves on its ack/timeout.
    pub(crate) presentation_unavailable: bool,
}

impl Session {
    pub(crate) fn new(snapshot: HudSnapshot, generation: u64) -> Self {
        let session_id = snapshot.session_id;
        Self {
            snapshot,
            epoch: Epoch {
                session_id,
                generation,
            },
            pending: None,
            preview_config: None,
            direct_ready: false,
            presentation_unavailable: false,
        }
    }

    pub(crate) fn set_pending(&mut self, pending: Option<PendingCommand>) {
        self.snapshot.pending_cmd = pending.as_ref().map(PendingCommand::pending);
        self.pending = pending;
    }

    pub(crate) fn clear_pending(&mut self) {
        self.set_pending(None);
    }

    /// Whether a command other than setup preview blocks setup controls.
    pub(crate) fn blocking_pending(&self) -> bool {
        self.pending.as_ref().is_some_and(|pending| {
            !matches!(
                pending.kind(),
                HudCommandKind::Preview | HudCommandKind::StopPreview
            )
        })
    }

    pub(crate) fn preview_pending(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(PendingCommand::is_preview)
    }
}

/// The setup preview request for the snapshot's current input choices. Camera
/// is deferred and always `None`.
pub(crate) fn preview_config(snapshot: &HudSnapshot) -> HudPreviewConfig {
    let microphone = if snapshot.devices.microphone_on
        && snapshot.devices.microphone != RECORD_MICROPHONE_NONE
    {
        snapshot.devices.microphone.clone()
    } else {
        RECORD_MICROPHONE_NONE.to_owned()
    };
    HudPreviewConfig {
        microphone,
        system_audio: snapshot.devices.system_audio && snapshot.devices.system_audio_available,
        camera: None,
    }
}

/// Build the HUD device state from persisted settings and real audio
/// availability. Effects never enter this mapping, and camera is kept
/// disabled always: no camera devices, no selected camera, no camera on.
pub(crate) fn devices_from_settings(
    settings: &HudSettings,
    availability: &HudAvailability,
) -> HudDevices {
    let microphone = settings.microphone.clone();
    HudDevices {
        microphones: availability.microphones.clone(),
        microphone: microphone.clone(),
        microphone_on: microphone != RECORD_MICROPHONE_NONE,
        system_audio: settings.system_audio && availability.system_audio_available,
        system_audio_available: availability.system_audio_available,
        cameras: Vec::new(),
        camera: CAMERA_NONE.to_owned(),
        camera_on: false,
        camera_available: false,
    }
}
