//! `hex meetings record|stop` and the meeting state `hex status` prints,
//! from the recorder state the app mirrors (`meeting::watcher::MeetingMenuState`).
//! Both the macOS host and the Linux and Windows host share these rules, so a
//! refusal reads the same wherever it reaches the recorder.

use crate::control::{ControlReply, MeetingReport};
use crate::meeting::MeetingRequest;
use crate::meeting::watcher::MeetingMenuState;

mod import;
mod microphone;
// Only the macOS host imports audio.
#[cfg_attr(not(target_os = "macos"), allow(unused_imports))]
pub(crate) use import::{ImportGates, meeting_exists, plan_import};
pub(crate) use microphone::{MuteGates, plan_mute};

/// What `record` or `stop` asks the recorder for `state`, or the reply when
/// there is nothing to ask. Commands are idempotent: one the state already
/// answers changes nothing.
///
/// A stop under way keeps the recorder busy until it finishes transcribing,
/// whether it had a recording or was still starting one, so `record` answers
/// `busy` (a non-zero exit) rather than "already …", which would hide that
/// nothing started.
///
/// A stop naming `expected_id` stops only that meeting: one that finds a
/// different meeting recording, or one still starting (it has no id yet),
/// answers `meeting-mismatch` and asks nothing, so a caller's late stop never
/// ends the next meeting. With no meeting recording it answers as a plain stop.
pub(crate) fn plan(
    state: &MeetingMenuState,
    stop: bool,
    title: Option<String>,
    expected_id: Option<&str>,
) -> Result<MeetingRequest, ControlReply> {
    if stop && let Some(expected) = expected_id {
        check_expected(state, expected)?;
    }
    match (state, stop) {
        (
            MeetingMenuState::Recording { stopping: true, .. }
            | MeetingMenuState::Starting { stopping: true },
            false,
        ) => Err(stopping_busy()),
        (MeetingMenuState::Recording { title, .. }, false) => Err(ControlReply::unchanged(
            format!("Already recording “{title}”"),
        )),
        (MeetingMenuState::Starting { stopping: false }, false) => Err(ControlReply::unchanged(
            "A meeting recording is already starting",
        )),
        (MeetingMenuState::Transcribing { .. }, false) => Err(ControlReply::error(
            "busy",
            "the last meeting is still transcribing; try again when it finishes",
        )),
        (MeetingMenuState::Idle, false) => Ok(MeetingRequest::Start {
            title: title.filter(|title| !title.trim().is_empty()),
        }),
        (MeetingMenuState::Idle, true) => Err(ControlReply::unchanged("No meeting is recording")),
        (MeetingMenuState::Transcribing { .. }, true) => Err(ControlReply::unchanged(
            "The meeting is already transcribing",
        )),
        // The stop already went to the recorder: asking again starts nothing.
        (
            MeetingMenuState::Recording { stopping: true, .. }
            | MeetingMenuState::Starting { stopping: true },
            true,
        ) => Err(ControlReply::unchanged("The meeting is already stopping")),
        // The recorder checks the id again when it stops: the meeting may
        // end, and another start, before it reads this request.
        (MeetingMenuState::Starting { .. } | MeetingMenuState::Recording { .. }, true) => {
            Ok(match expected_id {
                Some(id) => MeetingRequest::StopMeeting { id: id.to_owned() },
                None => MeetingRequest::Stop,
            })
        }
    }
}

/// A stop for meeting `expected` against the meeting the recorder holds.
fn check_expected(state: &MeetingMenuState, expected: &str) -> Result<(), ControlReply> {
    match state {
        MeetingMenuState::Recording { id, .. } if id != expected => Err(ControlReply::error(
            "meeting-mismatch",
            format!("the meeting recording is {id}, not {expected}"),
        )),
        MeetingMenuState::Starting { .. } => Err(ControlReply::error(
            "meeting-mismatch",
            format!("a meeting is still starting and has no id yet, so it isn't {expected}"),
        )),
        _ => Ok(()),
    }
}

/// `record` while the recorder finishes with the last meeting.
fn stopping_busy() -> ControlReply {
    ControlReply::error(
        "busy",
        "the last meeting is stopping; a new recording can start once it finishes transcribing",
    )
}

/// The recorder as `hex status` reports it. `stopping` is a meeting whose
/// stop is under way — a recording, or one still starting — and it turns
/// `transcribing` or `idle` once the recorder finishes with it; only then
/// can a new recording start.
pub(crate) fn report(state: &MeetingMenuState) -> MeetingReport {
    MeetingReport {
        microphone_muted: microphone::muted_report(
            state,
            crate::labs::meeting_microphone_mute(),
            crate::meeting::microphone_muted(),
        ),
        ..report_with(
            state,
            crate::labs::meeting_lifecycle_events(),
            crate::labs::meeting_api_status(),
        )
    }
}

/// [`report`], naming a transcribing meeting too when `transcribing_id`
/// (Labs › Meeting events for other apps), as `/meetings/events` does, so a
/// client needn't guess its folder. With `api_status` (Labs › Meeting status
/// in the API) a recording also gives the epoch millisecond it started.
fn report_with(state: &MeetingMenuState, transcribing_id: bool, api_status: bool) -> MeetingReport {
    let plain = |state: &str| MeetingReport {
        state: state.into(),
        ..Default::default()
    };
    match state {
        MeetingMenuState::Idle => plain("idle"),
        MeetingMenuState::Starting { stopping } => {
            plain(if *stopping { "stopping" } else { "starting" })
        }
        MeetingMenuState::Recording {
            started,
            started_at_ms,
            id,
            title,
            stopping,
            ..
        } => MeetingReport {
            id: Some(id.clone()),
            // A stop under way still names the recording, and keeps its
            // elapsed time: only `transcribing` or `idle` lets a new one start.
            state: (if *stopping { "stopping" } else { "recording" }).into(),
            title: Some(title.clone()),
            elapsed_seconds: Some(started.elapsed().as_secs()),
            started_at_ms: api_status.then_some(*started_at_ms),
            ..Default::default()
        },
        MeetingMenuState::Transcribing { id } => MeetingReport {
            id: id.clone().filter(|_| transcribing_id),
            transcription: transcription_progress(
                crate::labs::meeting_api_status(),
                crate::meeting::final_progress(),
            ),
            ..plain("transcribing")
        },
    }
}

/// The final transcript's progress, while Labs › Meeting status in the API
/// is on and one runs with audio left to read.
fn transcription_progress(
    lab: bool,
    progress: Option<(u64, u64)>,
) -> Option<crate::control::TranscriptionProgress> {
    let (transcribed_ms, total_ms) = progress.filter(|_| lab)?;
    Some(crate::control::TranscriptionProgress {
        transcribed_ms,
        total_ms,
    })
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

    fn code(reply: &ControlReply) -> &str {
        match reply {
            ControlReply::Error { code, .. } => code,
            ControlReply::Done { changed: false, .. } => "unchanged",
            _ => "changed",
        }
    }

    #[test]
    fn a_stop_under_way_refuses_a_new_recording_with_busy() {
        // The bug: this used to say "Already recording" and exit 0, so a
        // caller couldn't tell its recording never started. A stop asked
        // while the recorder started counts too.
        for state in [
            recording(true),
            MeetingMenuState::Starting { stopping: true },
        ] {
            let Err(reply) = plan(&state, false, None, None) else {
                panic!("a stopping meeting must not start another");
            };
            assert_eq!(code(&reply), "busy");
            assert!(matches!(
                &reply,
                ControlReply::Error { message, .. } if message.contains("stopping")
            ));
            // Stopping it again is harmless: nothing is asked of the recorder.
            let Err(reply) = plan(&state, true, None, None) else {
                panic!("a stop already under way must not ask again");
            };
            assert_eq!(code(&reply), "unchanged");
        }
        let Err(reply) = plan(&recording(false), false, None, None) else {
            panic!("a recording must not start another");
        };
        assert_eq!(code(&reply), "unchanged");
    }

    #[test]
    fn each_state_asks_the_recorder_for_one_thing() {
        assert_eq!(
            plan(&MeetingMenuState::Idle, false, Some("  ".into()), None).unwrap(),
            MeetingRequest::Start { title: None }
        );
        assert_eq!(
            plan(
                &MeetingMenuState::Idle,
                false,
                Some("Design sync".into()),
                None
            )
            .unwrap(),
            MeetingRequest::Start {
                title: Some("Design sync".into())
            }
        );
        assert_eq!(
            plan(&recording(false), true, None, None).unwrap(),
            MeetingRequest::Stop
        );
        assert_eq!(
            plan(
                &MeetingMenuState::Starting { stopping: false },
                true,
                None,
                None
            )
            .unwrap(),
            MeetingRequest::Stop
        );
        assert_eq!(
            code(&plan(&MeetingMenuState::Idle, true, None, None).unwrap_err()),
            "unchanged"
        );
        assert_eq!(
            code(
                &plan(
                    &MeetingMenuState::Transcribing { id: None },
                    true,
                    None,
                    None
                )
                .unwrap_err()
            ),
            "unchanged"
        );
        assert_eq!(
            code(
                &plan(
                    &MeetingMenuState::Transcribing { id: None },
                    false,
                    None,
                    None
                )
                .unwrap_err()
            ),
            "busy"
        );
    }

    #[test]
    fn a_stop_naming_a_meeting_stops_only_that_meeting() {
        let ours = Some("1700000000000");
        assert_eq!(
            plan(&recording(false), true, None, ours).unwrap(),
            MeetingRequest::StopMeeting {
                id: "1700000000000".into()
            }
        );
        // A late stop for the last meeting leaves the next one recording.
        for state in [
            recording(false),
            recording(true),
            MeetingMenuState::Starting { stopping: false },
            MeetingMenuState::Starting { stopping: true },
        ] {
            let reply = plan(&state, true, None, Some("1690000000000")).unwrap_err();
            assert_eq!(code(&reply), "meeting-mismatch");
        }
        // Its own stop already under way, or nothing recording, changes nothing.
        for state in [
            recording(true),
            MeetingMenuState::Idle,
            MeetingMenuState::Transcribing { id: None },
        ] {
            assert_eq!(
                code(&plan(&state, true, None, ours).unwrap_err()),
                "unchanged"
            );
        }
    }

    #[test]
    fn status_names_a_stopping_recording_and_keeps_its_title() {
        let stopping = report(&recording(true));
        assert_eq!(stopping.state, "stopping");
        assert_eq!(stopping.title.as_deref(), Some("Design sync"));
        assert_eq!(stopping.id.as_deref(), Some("1700000000000"));
        assert_eq!(stopping.elapsed_seconds, Some(0));
        assert_eq!(report(&recording(false)).state, "recording");
        assert_eq!(report(&MeetingMenuState::Idle).state, "idle");
        assert_eq!(
            report(&MeetingMenuState::Starting { stopping: false }).state,
            "starting"
        );
        assert_eq!(
            report(&MeetingMenuState::Starting { stopping: true }).state,
            "stopping"
        );
        assert_eq!(
            report(&MeetingMenuState::Transcribing { id: None }).state,
            "transcribing"
        );
    }

    #[test]
    fn the_lab_also_names_a_transcribing_meeting() {
        assert_eq!(recording(false).meeting_id(), Some("1700000000000"));
        assert_eq!(recording(true).meeting_id(), Some("1700000000000"));
        let transcribing = MeetingMenuState::Transcribing {
            id: Some("1700000000000".into()),
        };
        assert_eq!(transcribing.meeting_id(), Some("1700000000000"));
        assert_eq!(MeetingMenuState::Idle.meeting_id(), None);
        assert_eq!(
            MeetingMenuState::Starting { stopping: false }.meeting_id(),
            None
        );
        // A recording is always named; a transcribing one only with the lab.
        for lab in [false, true] {
            assert_eq!(
                report_with(&recording(true), lab, false).id.as_deref(),
                Some("1700000000000")
            );
            assert_eq!(report_with(&MeetingMenuState::Idle, lab, false).id, None);
        }
        assert_eq!(report_with(&transcribing, false, false).id, None);
        assert_eq!(
            report_with(&transcribing, true, false).id.as_deref(),
            Some("1700000000000")
        );
    }

    #[test]
    fn transcription_progress_shows_only_while_the_lab_is_on_and_a_run_has_audio() {
        assert_eq!(transcription_progress(false, Some((1_000, 4_000))), None);
        assert_eq!(transcription_progress(true, None), None);
        let progress = transcription_progress(true, Some((1_000, 4_000)));
        let report = MeetingReport {
            state: "transcribing".into(),
            transcription: progress,
            ..Default::default()
        };
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(
            json["transcription"],
            serde_json::json!({ "transcribed_ms": 1_000, "total_ms": 4_000 })
        );
        // Without it, status is the JSON it always was.
        let idle = serde_json::to_value(report_of("idle")).unwrap();
        assert!(idle.get("transcription").is_none());
        let old: MeetingReport =
            serde_json::from_str(r#"{"state":"idle","title":null,"elapsed_seconds":null}"#)
                .unwrap();
        assert_eq!(old.transcription, None);
    }

    #[test]
    fn the_lab_gives_a_recording_its_fixed_start_time() {
        for state in [recording(false), recording(true)] {
            let first = report_with(&state, false, true);
            assert_eq!(first.started_at_ms, Some(1_700_000_000_000));
            assert_eq!(
                report_with(&state, false, true).started_at_ms,
                first.started_at_ms
            );
            let json = serde_json::to_value(&first).unwrap();
            assert_eq!(json["started_at_ms"], 1_700_000_000_000_u64);
            // Off, status is the JSON it always was.
            let off = serde_json::to_value(report_with(&state, false, false)).unwrap();
            assert!(off.get("started_at_ms").is_none());
        }
        for state in [
            MeetingMenuState::Idle,
            MeetingMenuState::Starting { stopping: false },
            MeetingMenuState::Transcribing {
                id: Some("1700000000000".into()),
            },
        ] {
            let json = serde_json::to_value(report_with(&state, true, true)).unwrap();
            assert!(json.get("started_at_ms").is_none());
        }
        let old: MeetingReport =
            serde_json::from_str(r#"{"state":"recording","title":"x","elapsed_seconds":3}"#)
                .unwrap();
        assert_eq!(old.started_at_ms, None);
    }

    #[test]
    fn a_new_recording_reads_the_wall_clock_once() {
        let state = MeetingMenuState::recording_started("1".into(), "Sync".into());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let started = report_with(&state, false, true).started_at_ms.unwrap();
        assert!(started <= now && now - started < 60_000);
    }

    fn report_of(state: &str) -> MeetingReport {
        MeetingReport {
            state: state.into(),
            ..Default::default()
        }
    }
}
