//! Sanitized recording effects for the v15 Screenshots HUD (macOS capture).
//!
//! This module owns bounded, opt-in click pulses, non-text shortcut labels,
//! persistent Draw ink and timed Shift ink. It reuses the existing session
//! event tap through [`crate::suppression::hud_effects`]; no new permission or
//! event tap is created. Keys are sanitized synchronously on the tap thread
//! (no Unicode/text reads, no unsanitized key buffering), and positions are
//! converted to selection-local points clipped to the target.
//!
//! Host wiring starts a session with [`begin_session`], updates
//! [`EffectsSession::set_enabled`]/[`EffectsSession::set_draw`], forwards the
//! Rune overlay's finished strokes with [`submit_stroke`], publishes
//! [`active_live`] to the live overlay, and finishes with
//! [`EffectsSession::finish`]. The event tap samples timed Shift ink when
//! [`BeginConfig::tap_shift_ink`] is true; host wiring that supplies timed
//! Shift strokes through [`submit_stroke`] sets it false so the tap fallback
//! does not duplicate ink. Stored events use the `scrawl_capture::hud_fx` types:
//! build `effects.json` with [`EffectsData::write_hud_fx_timeline`] (or
//! [`EffectsData::hud_fx_effects`] for [`EffectsData::hud_fx_timeline`]),
//! supplying the clean movie origin, spec, theme, and camera timing from host
//! wiring.

mod geometry;
mod host;
mod keys;
mod live;
mod model;
mod recorder;
mod runtime;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
mod followup_tests;

#[cfg(test)]
pub(crate) use geometry::SelectionRect;
pub(crate) use host::{HostChecks, HudInputState, KeyHostContext, SystemHostChecks};
pub(crate) use keys::ModifierBits;
pub(crate) use model::{CLICK_PULSE_MS, EffectsData, INK_WIDTH_PT, LiveEffects};
#[cfg(test)]
pub(crate) use model::{ClickEvent, EFFECTS_SCHEMA_VERSION, EffectMask, KeyEvent, LiveStroke};
pub(crate) use runtime::{
    BeginConfig, EffectsSession, TAP_CLICKS, TAP_DRAWING, TAP_KEYS, active_live, begin_session,
    owns_session, submit_stroke, tap_clear_composition, tap_click, tap_disabled, tap_flags,
    tap_key_down, tap_key_up, tap_modifiers, tap_pointer_sample,
};
