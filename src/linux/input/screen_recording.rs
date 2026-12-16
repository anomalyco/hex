//! Labs › Screen recording shortcut: its hold/repeat guard and press/release
//! handling, independent of dictation's capture state.

use std::time::Instant;

use super::{HotkeyEvent, Input, KEY_REPEAT_GAP, KeyHold, Shortcut};

/// Whether the standalone screen recording shortcut is down or being repeated
/// by the desktop, independent of dictation's capture state.
pub(super) struct State {
    hold: KeyHold,
}

impl State {
    pub(super) fn new() -> Self {
        Self { hold: KeyHold::Up }
    }

    /// Releases a held shortcut when the backend loses the keys.
    pub(super) fn reset(&mut self) {
        self.hold = KeyHold::Up;
    }

    /// A held press the desktop was repeating whose repeats stopped for longer
    /// than any repeat interval counts as released, matching dictation's hold.
    pub(super) fn expire(&mut self, now: Instant) {
        if matches!(
            self.hold,
            KeyHold::Repeating { last } if now.saturating_duration_since(last) >= KEY_REPEAT_GAP
        ) {
            self.hold = KeyHold::Up;
        }
    }

    /// The shortcut toggles on its first press, never on a desktop repeat or
    /// release, and never touches dictation's capture state. `None` for an
    /// event that is not this shortcut.
    pub(super) fn transition(&mut self, input: &Input, now: Instant) -> Option<HotkeyEvent> {
        match input {
            Input::Pressed(Shortcut::ScreenRecording) => {
                let repeat = matches!(
                    self.hold,
                    KeyHold::Down { last } | KeyHold::Repeating { last }
                        if now.saturating_duration_since(last) < KEY_REPEAT_GAP
                );
                self.hold = if repeat {
                    KeyHold::Repeating { last: now }
                } else {
                    KeyHold::Down { last: now }
                };
                (!repeat).then_some(HotkeyEvent::ScreenRecording)
            }
            Input::Released(Shortcut::ScreenRecording) => {
                self.hold = KeyHold::Up;
                None
            }
            _ => None,
        }
    }
}
