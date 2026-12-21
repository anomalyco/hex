//! Event-tap hook for HUD effects. Lives under `runtime` so it can read the
//! session state while keeping the queue/worker runtime compact.

use super::*;
use crate::screenshots::hud_effects::keys::{self, KeyContext, KeyPolicyInput, ModifierBits};
use crate::screenshots::hud_effects::model::{FUTURE_TOLERANCE_NS, MAX_EVENT_AGE_NS};
#[cfg(test)]
use crate::screenshots::hud_effects::recorder::PointerPhase;

fn tap_timestamp_allowed(session: &SessionInner, host_ns: u64) -> bool {
    let now = host_now_ns();
    if host_ns < session.shared.start_host_ns
        || now.saturating_sub(host_ns) > MAX_EVENT_AGE_NS
        || host_ns > now.saturating_add(FUTURE_TOLERANCE_NS)
    {
        return false;
    }
    !session
        .shared
        .stop_host_ns()
        .is_some_and(|stop| host_ns > stop)
}

/// Fast, lock-free flags for the event-tap hook. `0` means no enabled
/// HUD-effects capture, so the hook reads no event fields.
pub(crate) fn tap_flags() -> u8 {
    ACTIVE_FLAGS.load(Ordering::Acquire)
}

pub(crate) fn tap_click(host_ns: u64, global_x: f64, global_y: f64) {
    let Some(session) = active() else {
        return;
    };
    if session.shared.enabled_bits() & TAP_CLICKS == 0 || !tap_timestamp_allowed(&session, host_ns)
    {
        return;
    }
    let Some([x, y]) = session.shared.selection.click_local(global_x, global_y) else {
        return;
    };
    if session.shared.host.pointer_blocked(global_x, global_y) {
        return;
    }
    session.try_send_input(SanitizedInput::Click { host_ns, x, y });
}

pub(crate) fn tap_pointer_sample(
    host_ns: u64,
    global_x: f64,
    global_y: f64,
    modifiers: ModifierBits,
) {
    let Some(session) = active() else {
        return;
    };
    if session.shared.enabled_bits() & TAP_DRAWING == 0
        || !session.shared.tap_shift_ink.load(Ordering::Acquire)
        || !tap_timestamp_allowed(&session, host_ns)
    {
        return;
    }
    let local = if session.shared.host.pointer_blocked(global_x, global_y) {
        None
    } else {
        session.shared.selection.inside_local(global_x, global_y)
    };
    session.try_send_input(SanitizedInput::Pointer {
        host_ns,
        local,
        modifiers,
    });
}

pub(crate) fn tap_modifiers(host_ns: u64, modifiers: ModifierBits) {
    let Some(session) = active() else {
        return;
    };
    if session.shared.enabled_bits() & TAP_DRAWING == 0
        || !session.shared.tap_shift_ink.load(Ordering::Acquire)
        || !tap_timestamp_allowed(&session, host_ns)
    {
        return;
    }
    session.try_send_input(SanitizedInput::Modifiers { host_ns, modifiers });
}

/// Left/right/other mouse down ends any pending dead-key/marked-text guard;
/// HUD clicks are never part of text composition.
pub(crate) fn tap_clear_composition() {
    if let Some(session) = active() {
        session.shared.key_guard.store(false, Ordering::Release);
    }
}

pub(crate) fn matches_shortcuts(
    hotkeys: &[Option<crate::app_settings::RuntimeHotkey>],
    code: u16,
    flags: u64,
) -> bool {
    hotkeys
        .iter()
        .flatten()
        .any(|hotkey| hotkey.matches_key_press(code, flags))
}

/// Whether `(code, flags)` is any Hex shortcut, independent of whether the
/// session/list observer saw it before or after its handler. Screen and
/// recording hotkeys are swallowed by Hex, so they must never become effect
/// labels even if an observer runs on either side of that handler.
pub(crate) fn is_hex_shortcut(code: u16, flags: u64) -> bool {
    let runtime = crate::app_settings::runtime_hotkeys();
    let runtime = runtime.all();
    let screenshots = [
        crate::app_settings::screenshot_hotkey(),
        crate::app_settings::screenshot_area_hotkey(),
        crate::app_settings::screenshot_window_hotkey(),
        crate::app_settings::screenshot_screen_hotkey(),
        crate::app_settings::screenshot_history_hotkey(),
        crate::app_settings::screenshot_record_hotkey(),
        crate::app_settings::screenshot_text_hotkey(),
        crate::app_settings::screenshot_annotate_hotkey(),
    ];
    matches_shortcuts(&runtime, code, flags) || matches_shortcuts(&screenshots, code, flags)
}

/// Synchronous key policy: called on the event-tap thread. Only a sanitized
/// `ShortcutLabel` can reach the bounded queue.
pub(crate) fn tap_key_down(
    host_ns: u64,
    code: u16,
    flags: u64,
    repeat: bool,
    swallowed: bool,
    physical_source: bool,
) {
    if repeat {
        return;
    }
    let Some(session) = active() else {
        return;
    };
    if session.shared.enabled_bits() & TAP_KEYS == 0 || !tap_timestamp_allowed(&session, host_ns) {
        return;
    }
    if swallowed || !physical_source || is_hex_shortcut(code, flags) {
        return;
    }
    if crate::suppression::secure_input::enabled() {
        // Unknown composition state behind secure input: fail closed and make
        // the first key after secure input settles be consumed as well.
        session.shared.key_guard.store(true, Ordering::Release);
        return;
    }
    if !crate::keyboard_input_sources::shortcut_layout_eligible() {
        session.shared.key_guard.store(false, Ordering::Release);
        return;
    }
    let host_context = session.shared.host.key_context();
    if !host_context.context_known || host_context.hud_focused || host_context.composition_active {
        if host_context.composition_active {
            session.shared.key_guard.store(true, Ordering::Release);
        }
        return;
    }
    let plain_layout_safe = crate::keyboard_input_sources::shortcut_plain_layout_safe();
    let starts = keys::starts_ambiguous_composition(code, flags, plain_layout_safe);
    let prior_guard = session.shared.key_guard.swap(starts, Ordering::AcqRel);
    let (_, allow) = keys::composition_transition(prior_guard, code, flags, plain_layout_safe);
    if !allow {
        // Drop this key: either a dead-key/marked-text context was pending or
        // this key starts one. The guard is consumed unless it starts
        // another ambiguous context.
        return;
    }
    let context = KeyContext {
        secure_input: false,
        layout_eligible: true,
        composition_active: false,
        context_known: true,
        hex_focused: false,
        hex_posted: false,
        swallowed: false,
    };
    let Some(chord) = keys::sanitize_key(KeyPolicyInput {
        code,
        flags,
        repeat: false,
        context,
    }) else {
        return;
    };
    session.try_send_input(SanitizedInput::Key { host_ns, chord });
}

pub(crate) fn tap_key_up(code: u16, physical_source: bool) {
    if !physical_source {
        return;
    }
    let Some(session) = active() else {
        return;
    };
    if session.shared.enabled_bits() & TAP_KEYS == 0 {
        return;
    }
    let Some(key) = keys::key_for_code(code) else {
        return;
    };
    session.try_send_input(SanitizedInput::KeyUp { key });
}

pub(crate) fn tap_disabled() {
    if let Some(session) = active() {
        session.shared.key_guard.store(false, Ordering::Release);
        session.try_send_input(SanitizedInput::TapDisabled);
    }
}

/// Rune overlay Draw pointer hook by active session identity. Stale session
/// or generation ids are ignored.
#[cfg(test)]
pub(crate) fn submit_draw_pointer(
    session_id: u64,
    generation: u64,
    host_ns: u64,
    global_x: f64,
    global_y: f64,
    phase: PointerPhase,
) -> bool {
    let Some(session) = active() else {
        return false;
    };
    if session.shared.session_id != session_id || session.shared.generation != generation {
        return false;
    }
    if !session.is_live() {
        return false;
    }
    let bits = session.shared.enabled_bits();
    if bits & TAP_DRAWING == 0 || bits & TAP_DRAW == 0 {
        return false;
    }
    let Some(local) = session.shared.selection.clipped_local(global_x, global_y) else {
        return false;
    };
    session.try_send(WorkerCommand::Input {
        input: SanitizedInput::DrawPointer {
            host_ns,
            local,
            phase,
        },
        now_ns: host_now_ns(),
    })
}

/// Rune overlay finished-stroke hook (`Body::Stroke`): selection-local
/// logical points, `host_ns` as the stroke's display start, and `ttl_ms`
/// `None` for persistent Draw ink or `Some(900)` for timed Shift ink.
/// Stale session/generation ids and non-finite/outside points are dropped;
/// points are clipped to the target and bounded.
pub(crate) fn submit_stroke(
    session_id: u64,
    generation: u64,
    host_ns: u64,
    points: &[[f32; 2]],
    ttl_ms: Option<u64>,
) -> bool {
    let Some(session) = active() else {
        return false;
    };
    if session.shared.session_id != session_id || session.shared.generation != generation {
        return false;
    }
    if !session.is_live() || session.shared.enabled_bits() & TAP_DRAWING == 0 {
        return false;
    }
    let mut local = Vec::with_capacity(points.len());
    for point in points {
        let point = [f64::from(point[0]), f64::from(point[1])];
        if let Some(point) = session.shared.selection.clipped_point(point) {
            local.push(point);
        }
    }
    if local.is_empty() {
        return false;
    }
    session.try_send(WorkerCommand::Stroke {
        host_ns,
        ttl_ms: ttl_ms.unwrap_or(0),
        points: local,
        now_ns: host_now_ns(),
    })
}
