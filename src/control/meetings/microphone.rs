//! `hex meetings mute|unmute` (Labs › Mute the microphone while recording,
//! macOS): the recording's own microphone leaves or returns while the call's
//! audio records on, as the recording capsule's switch does. Anything that
//! would leave a caller believing the microphone is muted when it isn't —
//! the lab or Meetings off, no recording, one still starting or stopping, or
//! another meeting than the one named — is refused and changes nothing.

use crate::control::ControlReply;
use crate::meeting::MeetingRequest;
use crate::meeting::watcher::MeetingMenuState;

/// What turns `hex meetings mute|unmute` away before it reaches the recorder.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MuteGates {
    /// Labs › Mute the microphone while recording.
    pub(crate) lab: bool,
    pub(crate) meetings: bool,
    /// Whether the microphone is left out of the recording now.
    pub(crate) muted: bool,
}

impl MuteGates {
    /// The gates as the running Hex reads them now.
    pub(crate) fn current() -> Self {
        Self {
            lab: crate::labs::meeting_microphone_mute(),
            meetings: crate::app_settings::meetings_enabled(),
            muted: crate::meeting::microphone_muted(),
        }
    }
}

/// The request to send and the reply once it is sent, or the refusal.
/// The host flips the switch itself before sending, as the capsule does, so
/// `hex status` reads the new state at once; the recorder applies the same
/// request only while a recording runs with the lab on, and clears the
/// switch when a recording starts or ends, so a mute that races the end of
/// its recording never carries into the next one.
pub(crate) fn plan_mute(
    state: &MeetingMenuState,
    gates: MuteGates,
    muted: bool,
    expected_id: Option<&str>,
) -> Result<(MeetingRequest, ControlReply), ControlReply> {
    if !gates.lab {
        return Err(ControlReply::error(
            "disabled",
            "turn on Labs › Mute the microphone while recording first",
        ));
    }
    if !gates.meetings {
        return Err(ControlReply::error(
            "feature-off",
            crate::app_settings::meetings_off_reason(),
        ));
    }
    let id = match state {
        MeetingMenuState::Recording {
            id,
            stopping: false,
            ..
        } => id,
        MeetingMenuState::Recording { stopping: true, .. }
        | MeetingMenuState::Starting { stopping: true } => {
            return Err(ControlReply::error("busy", "the meeting is stopping"));
        }
        MeetingMenuState::Starting { stopping: false } => {
            return Err(ControlReply::error(
                "busy",
                "the meeting is still starting; try again once it records",
            ));
        }
        MeetingMenuState::Idle | MeetingMenuState::Transcribing { .. } => {
            return Err(ControlReply::error(
                "not-recording",
                "no meeting is recording",
            ));
        }
    };
    if let Some(expected) = expected_id
        && expected != id
    {
        return Err(ControlReply::error(
            "meeting-mismatch",
            format!("the meeting recording is {id}, not {expected}"),
        ));
    }
    let reply = match (muted, gates.muted == muted) {
        (true, true) => ControlReply::unchanged("The microphone is already muted"),
        (false, true) => ControlReply::unchanged("The microphone isn't muted"),
        (true, false) => {
            ControlReply::done("Muted the microphone; the call's audio keeps recording")
        }
        (false, false) => ControlReply::done("Unmuted the microphone"),
    };
    Ok((MeetingRequest::SetMicrophoneMuted(muted), reply))
}

/// `meeting.microphone_muted` in `hex status`: while a meeting records or
/// stops with the lab on, whether its microphone is muted; absent otherwise.
pub(crate) fn muted_report(state: &MeetingMenuState, lab: bool, muted: bool) -> Option<bool> {
    (lab && matches!(state, MeetingMenuState::Recording { .. })).then_some(muted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn recording(stopping: bool) -> MeetingMenuState {
        MeetingMenuState::Recording {
            started: Instant::now(),
            started_at_ms: 1_700_000_000_000,
            id: "1700000000000".into(),
            title: "Design sync".into(),
            chapters: Vec::new(),
            warning: None,
            stopping,
        }
    }

    fn gates(lab: bool, meetings: bool, muted: bool) -> MuteGates {
        MuteGates {
            lab,
            meetings,
            muted,
        }
    }

    fn code(result: &Result<(MeetingRequest, ControlReply), ControlReply>) -> String {
        match result {
            Err(ControlReply::Error { code, .. }) => code.clone(),
            Ok((_, ControlReply::Done { changed: false, .. })) => "unchanged".into(),
            Ok((_, ControlReply::Done { changed: true, .. })) => "changed".into(),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn a_recording_meeting_mutes_and_unmutes_its_microphone() {
        let state = recording(false);
        let (request, _) = plan_mute(&state, gates(true, true, false), true, None).unwrap();
        assert_eq!(request, MeetingRequest::SetMicrophoneMuted(true));
        let (request, _) = plan_mute(&state, gates(true, true, true), false, None).unwrap();
        assert_eq!(request, MeetingRequest::SetMicrophoneMuted(false));
        let ours = Some("1700000000000");
        assert_eq!(
            code(&plan_mute(&state, gates(true, true, false), true, ours)),
            "changed"
        );
        // Already so: still sent (harmless), but reported unchanged.
        assert_eq!(
            code(&plan_mute(&state, gates(true, true, true), true, None)),
            "unchanged"
        );
        assert_eq!(
            code(&plan_mute(&state, gates(true, true, false), false, None)),
            "unchanged"
        );
    }

    #[test]
    fn nothing_a_caller_could_mistake_for_muted_is_accepted() {
        let state = recording(false);
        assert_eq!(
            code(&plan_mute(&state, gates(false, true, false), true, None)),
            "disabled"
        );
        assert_eq!(
            code(&plan_mute(&state, gates(true, false, false), true, None)),
            "feature-off"
        );
        assert_eq!(
            code(&plan_mute(
                &state,
                gates(true, true, false),
                true,
                Some("1690000000000")
            )),
            "meeting-mismatch"
        );
        for (state, expected) in [
            (MeetingMenuState::Idle, "not-recording"),
            (MeetingMenuState::Transcribing { id: None }, "not-recording"),
            (MeetingMenuState::Starting { stopping: false }, "busy"),
            (MeetingMenuState::Starting { stopping: true }, "busy"),
            (recording(true), "busy"),
        ] {
            for muted in [true, false] {
                assert_eq!(
                    code(&plan_mute(&state, gates(true, true, false), muted, None)),
                    expected
                );
            }
        }
    }

    #[test]
    fn status_reports_the_microphone_only_while_recording_with_the_lab_on() {
        assert_eq!(muted_report(&recording(false), true, true), Some(true));
        assert_eq!(muted_report(&recording(true), true, false), Some(false));
        assert_eq!(muted_report(&recording(false), false, true), None);
        assert_eq!(muted_report(&MeetingMenuState::Idle, true, true), None);
        assert_eq!(
            muted_report(&MeetingMenuState::Starting { stopping: false }, true, false),
            None
        );
    }
}
