//! Labs › Screen recording shortcut: its held-key state and key handling,
//! independent of dictation and Annotate.

use color_eyre::eyre::Result;

use super::{
    CallbackState, Disposition, Handled, HotkeyAction, WindowsHotkey, chord_virtual_key,
    holds_menu, send_event,
};

/// The screen recording shortcut's virtual key and whether its key is held
/// after Hex already handled the first press.
#[derive(Default)]
pub(super) struct State {
    vk: Option<u32>,
    down: bool,
}

impl State {
    /// Resolves the shortcut's key, refusing a keyless binding on Windows.
    pub(super) fn new(binding: Option<&WindowsHotkey>) -> Result<Self> {
        Ok(Self {
            vk: chord_virtual_key(binding, "Screen recording shortcut")?,
            down: false,
        })
    }

    /// Forgets a held key when hook processing is suspended for chord capture.
    pub(super) fn reset(&mut self) {
        self.down = false;
    }
}

/// Handles a key event for the standalone screen recording shortcut: its first
/// press toggles, and its repeats and release are Hex's own, independent of
/// dictation and Annotate. `None` when the event is not for this shortcut.
pub(super) fn process(
    state: &mut CallbackState,
    vk: u32,
    is_down: bool,
    is_up: bool,
    time: u32,
) -> Option<Handled> {
    let matches = {
        let key = &state.screen_recording_state;
        key.vk == Some(vk)
            && (key.down
                || (is_down
                    && state
                        .screen_recording
                        .as_ref()
                        .is_some_and(|binding| state.holds(binding))))
    };
    if !matches {
        return None;
    }
    state.mask_release |= is_down && holds_menu(state.screen_recording.as_ref());
    if is_down && !state.screen_recording_state.down {
        state.screen_recording_state.down = true;
        send_event(state, HotkeyAction::ScreenRecording, time);
    } else if is_up {
        state.screen_recording_state.down = false;
    }
    Some(Handled::own(Disposition::Suppress))
}
