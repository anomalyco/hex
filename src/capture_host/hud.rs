//! Engine-side wiring for the v15 Screenshots recording HUD.
//!
//! The HUD controller and overlay live in `screenshots::hud`; this module owns
//! the capture-host half: clean video-only takes on the same host clock,
//! switchable live audio, worker acknowledgements back to the controller
//! bridge, and the HUD finish metadata that writes `effects.json` before
//! delivery.

use super::{CaptureControl, CaptureSnapshot};
use crate::control::ScrawlCaptureAction;

/// The terminal ack a HUD stop/discard command must receive. Non-macOS builds
/// have no HUD bridge, so their capture host carries no ack payload.
#[cfg(all(target_os = "macos", hex_capture))]
pub(crate) type HudReply = crate::rune_ui::capture_capsule::hud::contract::HudAck;
#[cfg(not(all(target_os = "macos", hex_capture)))]
pub(crate) type HudReply = ();

#[cfg(all(target_os = "macos", hex_capture))]
mod camera;
#[cfg(all(target_os = "macos", hex_capture))]
mod engine;
#[cfg(all(target_os = "macos", hex_capture))]
mod finish;
#[cfg(not(all(target_os = "macos", hex_capture)))]
mod stub;

#[cfg(all(target_os = "macos", hex_capture))]
pub(crate) use camera::{CameraCancel, CameraStop, HudCamera};
#[cfg(all(target_os = "macos", hex_capture))]
pub(crate) use engine::*;
#[cfg(all(target_os = "macos", hex_capture))]
pub(crate) use finish::{HudFinish, HudPendingEnd, finish_recording_effects, spawn_abandon};
#[cfg(all(target_os = "macos", hex_capture, test))]
pub(crate) use finish::{
    clean_movie, hud_capture_target, hud_finish_from, hud_finish_with_camera, resolved_theme,
    theme_for_dark, timeline_spec,
};
#[cfg(not(all(target_os = "macos", hex_capture)))]
pub(crate) use stub::*;

#[cfg(all(test, all(target_os = "macos", hex_capture)))]
mod camera_tests;
#[cfg(all(test, all(target_os = "macos", hex_capture)))]
mod tests;

/// A visible HUD finalization failure that keeps the staging bundle for
/// recovery and never delivers an unbaked or incomplete movie.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct HudFailure {
    pub(crate) code: &'static str,
    pub(crate) message: &'static str,
}

/// Gives an active HUD stop/start handling the first chance before the
/// legacy recording gate. An in-flight HUD recording must stop even when the
/// recording setting or gate was turned off after it started.
pub(crate) fn toggle_first(
    recording_on: impl FnOnce() -> bool,
    hud: impl FnOnce() -> Option<bool>,
    legacy: impl FnOnce() -> bool,
) -> bool {
    if let Some(handled) = hud() {
        return handled;
    }
    recording_on() && legacy()
}

/// The legacy control for `current`: Stop for a recording clip, a new clip
/// when nothing records, and nothing while Annotate or a replay owns the
/// active recording.
pub(crate) fn recording_toggle_control(current: &CaptureSnapshot) -> Option<CaptureControl> {
    match &current.recording {
        Some(recording) if recording.clip => {
            Some(CaptureControl::Scrawl(ScrawlCaptureAction::Stop))
        }
        Some(_) => None,
        None => Some(CaptureControl::Command(super::CaptureCommand::Clip(
            super::CaptureTarget::Pointer,
        ))),
    }
}

/// Handles the record toggle when the v15 HUD owns recording or is enabled.
/// `None` keeps the legacy toggle path.
#[cfg(all(target_os = "macos", hex_capture))]
pub(crate) fn toggle_screen_recording() -> Option<bool> {
    if crate::screenshots::hud::is_recording() {
        return Some(crate::screenshots::hud::stop());
    }
    if crate::rune_ui::capture_capsule::hud::enabled() {
        let current = crate::capture_host::snapshot();
        match &current.recording {
            Some(recording) if recording.clip => {}
            Some(_) => return Some(false),
            None => {
                return Some(crate::screenshots::hud::start_direct(
                    crate::capture_host::CaptureTarget::Pointer,
                ));
            }
        }
    }
    None
}

/// The v15 HUD is unavailable outside macOS capture builds.
#[cfg(not(all(target_os = "macos", hex_capture)))]
pub(crate) fn toggle_screen_recording() -> Option<bool> {
    None
}
