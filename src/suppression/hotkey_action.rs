//! What a dictation shortcut machine asks the recognizer to do.

use super::DiscardCause;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HotkeyAction {
    Start,
    Finish,
    /// Labs › Stop immediately in Toggle mode: the press that stops a locked
    /// Toggle capture finishes it with the audio through that press, waiting
    /// for no release tail. A held key's release still sends [`Self::Finish`].
    FinishNow,
    Discard(DiscardCause),
    /// Hex ended the recording: its input was lost or suspended.
    Cancel,
    /// A cancel shortcut discarded the recording: Toggle's, an extra row's,
    /// or Escape while a Hold capture is held.
    CancelShortcut,
    PasteLast,
    /// Labs › Model switch shortcut: swap the dictation model with the saved
    /// other one. It records nothing and ends no capture.
    ModelSwitch,
    /// Labs › Meeting shortcut: start or stop recording a meeting.
    Meeting,
}

impl HotkeyAction {
    pub fn discard_cause(self) -> Option<DiscardCause> {
        match self {
            Self::Discard(cause) => Some(cause),
            _ => None,
        }
    }
}

/// Labs › Stop immediately in Toggle mode, read at each press that stops a
/// locked Toggle capture. Unit tests never read the saved Labs switches; they
/// turn it on per machine, as they do Tap or hold.
pub(super) const TOGGLE_STOP_IMMEDIATELY: fn() -> bool = if cfg!(test) {
    || false
} else {
    crate::labs::toggle_stop_immediately
};
