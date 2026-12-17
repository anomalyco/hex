//! The Linux shortcut machine's cancel routing: a recording first, then the
//! newest submitted dictation or the release tail that will become one.

use super::*;

impl ShortcutState {
    pub(super) fn idle(&self) -> bool {
        matches!(self.capture, Capture::Idle | Capture::Armed)
    }

    pub(super) fn is_down(&self) -> bool {
        !matches!(self.key_hold, KeyHold::Up)
    }

    /// Whether the cancel shortcut owns a recording now.
    pub(super) fn wants_cancel(&self) -> bool {
        self.cancels && self.is_recording()
    }

    pub(super) fn is_recording(&self) -> bool {
        matches!(self.capture, Capture::Held { .. } | Capture::Locked)
    }

    /// Whatever records ends unfinished: the backend lost track of the
    /// keys, or the person cancelled it.
    pub(super) fn cancel(&mut self) -> Option<HotkeyEvent> {
        let active = self.is_recording();
        self.capture = Capture::Idle;
        self.last_release = None;
        self.key_hold = KeyHold::Up;
        active.then_some(HotkeyEvent::Cancel)
    }
}

impl Dispatcher {
    /// Whether the X11 backend should hold the cancel key: while a capture
    /// records, or while the newest submitted dictation can be cancelled.
    pub(super) fn wants_cancel(&self) -> bool {
        self.state.wants_cancel() || (self.state.cancels && self.latest.wants_cancel_key())
    }

    /// Marks the release tail as soon as the input machine emits a finish,
    /// before the listener loop sees it.
    pub(super) fn note_finish(&self, event: &Option<HotkeyEvent>) {
        if matches!(
            event,
            Some(
                HotkeyEvent::Finish | HotkeyEvent::FinishPrinting(_) | HotkeyEvent::FinishPhrase(_)
            )
        ) {
            self.latest.begin_finish();
        }
    }

    /// A cancel with nothing recording targets the newest submitted job, or
    /// the release tail that is about to become one. The state machine only
    /// owns the recording case.
    pub(super) fn cancel_latest(&mut self, input: Input) -> bool {
        if !self.state.is_recording()
            && self.latest.wants_cancel_key()
            && matches!(
                input,
                Input::Cancel | Input::Command(ShortcutCommand::DictationCancel)
            )
        {
            let outcome = self.latest.cancel_submitted();
            tracing::info!(?outcome, "dictation cancel");
            true
        } else {
            false
        }
    }
}
