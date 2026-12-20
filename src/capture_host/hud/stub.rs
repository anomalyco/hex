//! Non-macOS / non-capture stub for the HUD engine wiring. The v15 HUD is
//! macOS capture only; every command is refused and no HUD state exists.

use std::path::Path;

use crate::audio::CaptureInstant;
use crate::control::ControlReply;
use crate::rune_ui::capture_capsule::hud::contract::{HudAck, HudCommand};

use super::super::{AudioTimeline, CaptureHost, End};
use super::HudFailure;

#[derive(Default)]
pub(crate) struct Engine;

pub(crate) struct HudFinish;

pub(crate) struct HudPendingEnd;

impl HudPendingEnd {
    pub(crate) fn finish(self) -> Option<HudFinish> {
        None
    }

    pub(crate) fn cancel(self) {}
}

pub(crate) fn spawn_abandon(_pending: HudPendingEnd) {}

impl CaptureHost {
    pub(crate) fn hud_command(
        &mut self,
        _command: HudCommand,
        _now: CaptureInstant,
        _audio: &impl AudioTimeline,
    ) -> color_eyre::eyre::Result<ControlReply> {
        Ok(ControlReply::error(
            "feature-off",
            "Screen recording is not available",
        ))
    }

    pub(crate) fn hud_tick(&mut self, _now: CaptureInstant, _audio: &impl AudioTimeline) {}

    pub(crate) fn hud_prepare_end(
        &mut self,
        _bundle: &Path,
        _end: End,
        _now: CaptureInstant,
        _audio: &impl AudioTimeline,
        _reply: Option<HudAck>,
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
