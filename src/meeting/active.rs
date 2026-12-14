//! The recording state the controller's events leave, shared by every app:
//! the Linux and Windows trays and `hex status` read it through
//! `meeting::runtime`, and the local API's `/meetings/active/levels` reads it
//! on every OS. The macOS app keeps its own menu state and mirrors each event
//! here too.

use std::sync::Mutex;

use crate::meeting::watcher::{ControllerEvent, MeetingMenuState};

static STATE: Mutex<MeetingMenuState> = Mutex::new(MeetingMenuState::Idle);

/// The recorder's state as the last event left it.
pub(crate) fn state() -> MeetingMenuState {
    STATE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Whether capture is starting or running, without cloning chapters on
/// every window poll. A stop, final transcription or recovery can still
/// hold `meeting::recording()` after capture ends.
pub(crate) fn capturing() -> bool {
    matches!(
        *STATE.lock().unwrap_or_else(|error| error.into_inner()),
        MeetingMenuState::Starting { stopping: false }
            | MeetingMenuState::Recording {
                stopping: false,
                ..
            }
    )
}

/// Mirrors one controller event into [`state`].
pub(crate) fn mirror_event(event: &ControllerEvent) {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    mirror(&mut state, event);
}

/// Moves `state` as the controller's `event` does.
pub(crate) fn mirror(state: &mut MeetingMenuState, event: &ControllerEvent) {
    match event {
        ControllerEvent::Starting(_) => *state = MeetingMenuState::Starting { stopping: false },
        ControllerEvent::RecordingStarted { id, title, .. } => {
            *state = MeetingMenuState::recording_started(id.clone(), title.clone());
        }
        ControllerEvent::SourceWarning { warning } => state.source_warning(*warning),
        ControllerEvent::Retitled { title } => {
            if let MeetingMenuState::Recording { title: shown, .. } = state {
                shown.clone_from(title);
            }
        }
        ControllerEvent::Chapters(chapters) => {
            if let MeetingMenuState::Recording {
                chapters: shown, ..
            } = state
            {
                shown.clone_from(chapters);
            }
        }
        // The recorder holds this recording until it finishes transcribing;
        // a recording still starting has no title to keep yet.
        ControllerEvent::Stopping => state.stopping_requested(),
        ControllerEvent::Transcribing => state.transcribing(),
        ControllerEvent::Finished(_)
        | ControllerEvent::Discarded(_)
        | ControllerEvent::Failed { .. } => *state = MeetingMenuState::Idle,
        ControllerEvent::Offer(..)
        | ControllerEvent::OfferWithdrawn(_)
        | ControllerEvent::Reminder { .. }
        | ControllerEvent::ReminderWithdrawn { .. }
        | ControllerEvent::CallEnded { .. }
        | ControllerEvent::CallEndedWithdrawn
        | ControllerEvent::ImportFailed { .. }
        | ControllerEvent::TranscriptEditFailed { .. }
        | ControllerEvent::NotesProgress(_)
        | ControllerEvent::NotesFinished(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_event_moves_the_shared_state() {
        mirror_event(&ControllerEvent::RecordingStarted {
            id: "1700000000000".into(),
            title: "Design sync".into(),
            automatic: false,
            app: "Zoom".into(),
            application: None,
        });
        assert!(matches!(
            state(),
            MeetingMenuState::Recording { ref id, .. } if id == "1700000000000"
        ));
        mirror_event(&ControllerEvent::Discarded("1700000000000".into()));
        assert_eq!(state(), MeetingMenuState::Idle);
    }
}
