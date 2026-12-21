//! Non-macOS / non-capture stub for the HUD engine wiring. The v15 HUD is
//! macOS capture only; every command is refused and no HUD state exists.

use std::path::Path;

use crate::audio::CaptureInstant;

use super::super::{AudioTimeline, CaptureHost, End};
use super::{HudFailure, HudReply};

pub(crate) struct HudFinish;

impl HudFinish {
    pub(crate) fn discard_camera(self) {}
}

pub(crate) struct HudPendingEnd;

impl HudPendingEnd {
    pub(crate) fn finish(self) -> Option<HudFinish> {
        None
    }

    pub(crate) fn cancel(self) {}
}

pub(crate) fn spawn_abandon(_pending: HudPendingEnd) {}

impl CaptureHost {
    pub(crate) fn hud_tick(&mut self, _now: CaptureInstant, _audio: &impl AudioTimeline) {}

    pub(in crate::capture_host) fn hud_prepare_end(
        &mut self,
        _bundle: &Path,
        _end: End,
        _now: CaptureInstant,
        _audio: &impl AudioTimeline,
        _reply: Option<HudReply>,
    ) -> Option<HudPendingEnd> {
        None
    }

    pub(crate) fn hud_after_reaped(
        &mut self,
        _bundle: &Path,
        _now: CaptureInstant,
        _audio: &impl AudioTimeline,
    ) {
    }

    pub(crate) fn hud_shutdown(&mut self) {}

    pub(crate) fn hud_recording_active(&self) -> bool {
        false
    }
}

pub(crate) fn finish_recording_effects(
    _bundle: &Path,
    _finish: HudFinish,
) -> Result<(), HudFailure> {
    Ok(())
}

pub(crate) fn owns_bundle(_bundle: &Path) -> bool {
    false
}

#[allow(dead_code, reason = "wired by the capture delivery handoff")]
pub(crate) fn session_for_bundle(_bundle: &Path) -> Option<u64> {
    None
}
