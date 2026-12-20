//! Hook from Hex's existing session event tap into HUD recording effects.
//!
//! Privacy boundary: this file reads only event type, timestamp, location,
//! modifier flags, key code, autorepeat, source marker, and source PID. It
//! never reads Unicode, translated characters, text, or logs. Key policy runs
//! synchronously inside `tap_key_down` before anything can be queued.

use super::*;
use crate::screenshots::hud_effects as effects;

fn event_host_ns(event: EventRef) -> u64 {
    // Both annotated-session taps report nanoseconds on the host clock.
    // SAFETY: CoreGraphics supplied a valid event to the callback.
    CaptureInstant::from_nanos(unsafe { CGEventGetTimestamp(event) }).as_nanos()
}

fn normalized_flags(event: EventRef) -> u64 {
    // SAFETY: CoreGraphics supplied a valid event to the callback.
    let flags = unsafe { CGEventGetFlags(event) };
    crate::app_settings::normalized_modifier_flags(flags, physical_keys::snapshot())
}

/// Only hardware-generated events (zero source PID) without Hex's synthetic
/// marker are physical input. Foreign posted events and Hex-posted events are
/// dropped as synthetic.
fn physical_source(event: EventRef) -> bool {
    // SAFETY: CoreGraphics supplied a valid event to the callback.
    unsafe {
        if CGEventGetIntegerValueField(event, EVENT_SOURCE_USER_DATA)
            == crate::keyboard::SYNTHETIC_EVENT_MARKER
        {
            return false;
        }
        CGEventGetIntegerValueField(event, EVENT_SOURCE_UNIX_PROCESS_ID) == 0
    }
}

pub(super) fn observe_mouse(event_type: u32, event: EventRef) {
    if event.is_null() {
        return;
    }
    if matches!(
        event_type,
        EVENT_LEFT_MOUSE_DOWN | EVENT_RIGHT_MOUSE_DOWN | EVENT_OTHER_MOUSE_DOWN
    ) {
        effects::tap_clear_composition();
    }
    let flags = effects::tap_flags();
    let clicks = flags & effects::TAP_CLICKS != 0;
    let drawing = flags & effects::TAP_DRAWING != 0;
    if !clicks && !drawing {
        return;
    }
    if !matches!(
        event_type,
        EVENT_LEFT_MOUSE_DOWN
            | EVENT_LEFT_MOUSE_UP
            | EVENT_RIGHT_MOUSE_DOWN
            | EVENT_RIGHT_MOUSE_UP
            | EVENT_OTHER_MOUSE_DOWN
            | EVENT_OTHER_MOUSE_UP
            | EVENT_LEFT_MOUSE_DRAGGED
            | EVENT_RIGHT_MOUSE_DRAGGED
            | EVENT_OTHER_MOUSE_DRAGGED
            | EVENT_MOUSE_MOVED
    ) {
        return;
    }
    if !drawing && !(clicks && event_type == EVENT_LEFT_MOUSE_DOWN) {
        return;
    }
    if crate::app_settings::shortcuts_suspended() || !physical_source(event) {
        return;
    }
    let host_ns = event_host_ns(event);
    // SAFETY: CoreGraphics supplied a valid pointer event.
    let CgPoint { x, y } = unsafe { CGEventGetLocation(event) };
    if drawing {
        let modifiers = effects::ModifierBits::from_flags(normalized_flags(event));
        // Shift ink only tracks pointer motion while Shift is held; modifier
        // releases arrive as flags-changed events and end an active stroke.
        if modifiers.shift {
            effects::tap_pointer_sample(host_ns, x, y, modifiers);
        }
    }
    if clicks && event_type == EVENT_LEFT_MOUSE_DOWN {
        effects::tap_click(host_ns, x, y);
    }
}

pub(super) fn observe_key(event_type: u32, event: EventRef, swallowed: bool) {
    if event.is_null() {
        return;
    }
    if !matches!(event_type, EVENT_KEY_DOWN | EVENT_FLAGS_CHANGED) {
        return;
    }
    let flags = effects::tap_flags();
    let keys = flags & effects::TAP_KEYS != 0;
    let drawing = flags & effects::TAP_DRAWING != 0;
    if !keys && !drawing {
        return;
    }
    if !physical_source(event) {
        return;
    }
    let host_ns = event_host_ns(event);
    match event_type {
        EVENT_KEY_DOWN => {
            if !keys {
                return;
            }
            // SAFETY: CoreGraphics supplied a valid keyboard event.
            let code = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) as u16 };
            // SAFETY: CoreGraphics supplied a valid keyboard event.
            let repeat =
                unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_AUTOREPEAT) } != 0;
            effects::tap_key_down(
                host_ns,
                code,
                normalized_flags(event),
                repeat,
                swallowed,
                true,
            );
        }
        EVENT_FLAGS_CHANGED => {
            if !drawing {
                return;
            }
            effects::tap_modifiers(
                host_ns,
                effects::ModifierBits::from_flags(normalized_flags(event)),
            );
        }
        _ => {}
    }
}

/// Runs before the tap's list/shortcut early returns so a swallowed key-up
/// still clears a held-key dedupe entry.
pub(super) fn observe_key_release(event_type: u32, event: EventRef) {
    if event.is_null() || event_type != EVENT_KEY_UP {
        return;
    }
    if effects::tap_flags() & effects::TAP_KEYS == 0 {
        return;
    }
    if !physical_source(event) {
        return;
    }
    // SAFETY: CoreGraphics supplied a valid keyboard event.
    let code = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) as u16 };
    effects::tap_key_up(code, true);
}

pub(super) fn tap_disabled() {
    effects::tap_disabled();
}
