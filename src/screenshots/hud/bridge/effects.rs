//! HUD recording effects lifecycle and visibility/draw hooks.
//!
//! The host overlay owns both persistent Draw strokes (`ttl_ms: None`) and
//! timed Shift ink (`ttl_ms: Some(...)`), so the effects tap Shift fallback is
//! disabled (`tap_shift_ink: false`) and all host strokes are forwarded
//! through `hud_effects::submit_stroke` exactly once. The bridge arms the
//! overlay's selection hit region from sanitized real modifier state while
//! recording; click/key/draw visibility synchronizes with
//! `set_enabled`/`set_draw`. The overlay updates hit regions, focus, and
//! composition through [`super::hud_input`].

use std::sync::Arc;

use crate::rune_ui::capture_capsule::hud::contract::{HudPhase, HudSnapshot};
use crate::rune_ui::capture_capsule::hud::host::Stroke;
use crate::screenshots::hud_effects::{
    self, BeginConfig, EffectsData, EffectsSession, HostChecks, HudInputState, KeyHostContext,
    SystemHostChecks,
};

/// Sanitized real modifier state used to arm host Shift ink.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct ShiftState {
    pub(super) held: bool,
    pub(super) other_modifiers: bool,
}

impl ShiftState {
    fn from_flags(flags: u64) -> Self {
        Self {
            held: flags & crate::app_settings::SHIFT_KEY_MASK != 0,
            other_modifiers: flags
                & (crate::app_settings::COMMAND_KEY_MASK
                    | crate::app_settings::CONTROL_KEY_MASK
                    | crate::app_settings::OPTION_KEY_MASK)
                != 0,
        }
    }
}

/// Pure-Shift arming with the same release latch as the effects recorder: a
/// Shift held when the take starts, or joined by another modifier, must be
/// released before it can draw again.
#[derive(Clone, Copy, Debug)]
pub(super) struct ShiftArm {
    await_release: bool,
    armed: bool,
}

impl ShiftArm {
    pub(super) fn new(held_at_start: bool) -> Self {
        Self {
            await_release: held_at_start,
            armed: false,
        }
    }

    pub(super) fn update(&mut self, state: ShiftState) -> bool {
        if !state.held {
            self.await_release = false;
        } else if state.other_modifiers {
            self.await_release = true;
        }
        self.armed = state.held && !state.other_modifiers && !self.await_release;
        self.armed
    }
}

struct Active {
    session_id: u64,
    generation: u64,
    session: EffectsSession,
    clicks: bool,
    keys: bool,
    draw: bool,
    shift: ShiftArm,
}

/// Wraps cached non-blocking system checks with the HUD's real overlay hit
/// regions, focus, and composition state.
struct BridgeHostChecks {
    system: SystemHostChecks,
    hud: HudInputState,
}

impl HostChecks for BridgeHostChecks {
    fn key_context(&self) -> KeyHostContext {
        let mut context = self.system.key_context();
        context.hud_focused |= self.hud.focused();
        context.composition_active |= self.hud.composition_active();
        context
    }

    fn pointer_blocked(&self, global_x: f64, global_y: f64) -> bool {
        self.hud.hit(global_x, global_y) || self.system.pointer_blocked(global_x, global_y)
    }
}

#[derive(Default)]
pub(super) struct EffectsRuntime {
    active: Option<Active>,
}

impl EffectsRuntime {
    pub(super) fn start(
        &mut self,
        session_id: u64,
        generation: u64,
        start_host_ns: u64,
        snapshot: &HudSnapshot,
    ) {
        self.discard(None);
        if snapshot.phase != HudPhase::Recording {
            return;
        }
        let clicks = snapshot.effects.clicks && snapshot.visibility.show_clicks;
        let keys = snapshot.effects.keys && snapshot.visibility.show_shortcuts;
        let draw = snapshot.effects.draw;
        let shift = shift_state();
        let config = BeginConfig {
            session_id,
            generation,
            start_host_ns,
            target: snapshot.selection.frame,
            clicks,
            keys,
            // Drawing layer is available for every HUD take (Draw/Shift ink).
            drawing: true,
            shift_held_at_start: shift.held,
            // The host overlay supplies both Draw and timed Shift strokes.
            tap_shift_ink: false,
        };
        let checks: Arc<dyn HostChecks> = Arc::new(BridgeHostChecks {
            system: SystemHostChecks::new(),
            hud: super::hud_input(),
        });
        match hud_effects::begin_session(config, checks) {
            Ok(session) => {
                if draw {
                    session.set_draw(true);
                }
                self.active = Some(Active {
                    session_id,
                    generation,
                    session,
                    clicks,
                    keys,
                    draw,
                    shift: ShiftArm::new(shift.held),
                });
            }
            Err(error) => {
                tracing::warn!(
                    code = "hud_effects_unavailable",
                    ?error,
                    "could not start recording HUD effects"
                );
                crate::rune_ui::live_text::show_notice(
                    crate::desktop::i18n::tr("Separate layers are unavailable for this recording")
                        .to_owned(),
                    std::time::Duration::from_secs(3),
                );
            }
        }
    }

    pub(super) fn sync(&mut self, snapshot: &HudSnapshot) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if active.session_id != snapshot.session_id || snapshot.phase != HudPhase::Recording {
            return;
        }
        let clicks = snapshot.effects.clicks && snapshot.visibility.show_clicks;
        let keys = snapshot.effects.keys && snapshot.visibility.show_shortcuts;
        let draw = snapshot.effects.draw;
        if active.clicks != clicks || active.keys != keys {
            active.session.set_enabled(clicks, keys, true);
            active.clicks = clicks;
            active.keys = keys;
        }
        if active.draw != draw {
            active.session.set_draw(draw);
            active.draw = draw;
        }
    }

    /// Return the overlay Shift arm state for the current take. Only an
    /// active recording owns Shift ink.
    pub(super) fn update_shift(&mut self, state: ShiftState) -> bool {
        self.active
            .as_mut()
            .is_some_and(|active| active.shift.update(state))
    }

    /// Forward a host overlay stroke exactly once, preserving its lifetime:
    /// `ttl_ms: None` is persistent Draw ink, `ttl_ms: Some(...)` is timed
    /// Shift ink. The tap Shift fallback is disabled for this session.
    pub(super) fn stroke(&mut self, stroke: &Stroke) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if stroke.points.len() < 2 {
            return;
        }
        let _ = hud_effects::submit_stroke(
            active.session_id,
            active.generation,
            stroke.host_ns,
            &stroke.points,
            stroke.ttl_ms,
        );
    }

    pub(super) fn finish(&mut self, session_id: u64, stop_host_ns: u64) -> Option<EffectsData> {
        let active = self.active.as_ref()?;
        if active.session_id != session_id {
            return None;
        }
        let active = self.active.take()?;
        Some(active.session.finish(stop_host_ns))
    }

    pub(super) fn discard(&mut self, session_id: Option<u64>) {
        let matches = match (session_id, self.active.as_ref()) {
            (None, _) => true,
            (Some(requested), Some(active)) => active.session_id == requested,
            (Some(_), None) => false,
        };
        if matches {
            self.active = None;
        }
    }
}

pub(super) fn shift_state() -> ShiftState {
    let flags = crate::app_settings::normalized_modifier_flags(
        scrawl_capture::capture::modifier_flags(),
        crate::suppression::physical_keys::snapshot(),
    );
    ShiftState::from_flags(flags)
}
