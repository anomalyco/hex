//! Labs › Transcribe meetings again in a meeting's detail, headless: the ⋯
//! menu offers it only with the lab on and the audio saved, a language row
//! starts the run, and a run under way shows its progress and Cancel.

use super::*;
use crate::meeting::retranscribe::{Progress, Request};
use crate::transcription::models::TranscriptionModelId;
use platform::{MeetingRequest, PlatformHost, PlatformRequest};

const ID: &str = "preview-notes";

fn asked(rt: &Runtime<Ui>) -> &[PlatformRequest] {
    match &rt.state.host {
        PlatformHost::Fixture(sent) => sent,
        _ => panic!("scenes record platform requests"),
    }
}

/// The meetings scene with the lab as given, Whisper for dictation, and the
/// selected meeting's audio saved.
fn window(lab: bool, again: Option<Progress>) -> Runtime<Ui> {
    let mut rt = runtime("meetings", true, PANE_SIZE);
    rt.state.settings.labs.meeting_retranscribe = lab;
    rt.state.settings.transcription.model = TranscriptionModelId::WhisperLargeV3Turbo;
    rt.state.settings.transcription.language = "nl".into();
    let meeting = rt
        .state
        .meetings
        .meetings
        .iter_mut()
        .find(|meeting| meeting.id == ID)
        .unwrap();
    meeting.has_saved_audio = true;
    meeting.again = again;
    rt.invalidate();
    settle(&mut rt);
    rt
}

fn menu_labels(rt: &Runtime<Ui>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|e| {
            e.key
                .filter(|key| key.starts_with("meeting-actions-item"))
                .and(e.label)
        })
        .collect()
}

#[test]
fn the_menu_offers_transcribe_again_only_with_the_lab() {
    let mut rt = window(false, None);
    tap(&mut rt, "meeting-more");
    assert!(
        !menu_labels(&rt)
            .iter()
            .any(|label| label == "Transcribe again…")
    );

    let mut rt = window(true, None);
    tap(&mut rt, "meeting-more");
    assert!(
        menu_labels(&rt)
            .iter()
            .any(|label| label == "Transcribe again…")
    );
    assert!(
        !menu_labels(&rt)
            .iter()
            .any(|label| label == "Restore previous transcript"),
        "nothing was replaced yet"
    );
}

#[test]
fn transcribe_again_starts_in_the_chosen_language() {
    let mut rt = window(true, None);
    tap(&mut rt, "meeting-more");
    let item = menu_item(&rt, "meeting-actions", "Transcribe again…");
    tap(&mut rt, &item);
    assert!(asked(&rt).is_empty(), "the language row comes first");
    assert!(
        texts(&rt)
            .iter()
            .any(|text| text.starts_with("Replaces the transcript"))
    );
    tap(&mut rt, "again-start");
    assert_eq!(
        asked(&rt),
        [PlatformRequest::Meeting(MeetingRequest::Retranscribe(
            Request::Start {
                id: ID.into(),
                language: Some("nl".into()),
            }
        ))]
    );
    assert!(rt.state.meetings.again.is_none());
}

#[test]
fn a_run_shows_its_progress_and_cancels() {
    let mut rt = window(
        true,
        Some(Progress::Running {
            done_ms: 30_000,
            total_ms: 120_000,
        }),
    );
    assert!(
        texts(&rt)
            .iter()
            .any(|text| text == "Transcribing again… 25%")
    );
    tap(&mut rt, "meeting-more");
    assert!(
        !menu_labels(&rt)
            .iter()
            .any(|label| label == "Transcribe again…")
    );
    assert!(!menu_labels(&rt).iter().any(|label| label == "Delete…"));
    rt.state.open = None;
    rt.invalidate();
    settle(&mut rt);
    tap(&mut rt, "again-cancel");
    assert_eq!(
        asked(&rt),
        [PlatformRequest::Meeting(MeetingRequest::Retranscribe(
            Request::Cancel(ID.into())
        ))]
    );
}

#[test]
fn a_kept_transcript_can_be_restored() {
    let mut rt = window(true, None);
    rt.state
        .meetings
        .meetings
        .iter_mut()
        .find(|meeting| meeting.id == ID)
        .unwrap()
        .has_previous = true;
    rt.invalidate();
    settle(&mut rt);
    tap(&mut rt, "meeting-more");
    let item = menu_item(&rt, "meeting-actions", "Restore previous transcript");
    tap(&mut rt, &item);
    assert_eq!(
        asked(&rt),
        [PlatformRequest::Meeting(MeetingRequest::Retranscribe(
            Request::Restore(ID.into())
        ))]
    );
}

#[test]
fn a_failed_meeting_with_its_audio_offers_transcribe_again_as_a_retry() {
    let mut rt = window(true, None);
    let failed = rt
        .state
        .meetings
        .meetings
        .iter_mut()
        .find(|meeting| meeting.id == "preview-failed")
        .unwrap();
    failed.has_saved_audio = true;
    failed.has_previous = true;
    rt.state.meetings.selected = Some("preview-failed".into());
    rt.invalidate();
    settle(&mut rt);
    tap(&mut rt, "meeting-more");
    let labels = menu_labels(&rt);
    assert!(labels.iter().any(|label| label == "Transcribe again…"));
    assert!(
        !labels
            .iter()
            .any(|label| label == "Restore previous transcript"),
        "only a finished meeting restores"
    );
    let item = menu_item(&rt, "meeting-actions", "Transcribe again…");
    tap(&mut rt, &item);
    let shown = texts(&rt);
    assert!(
        shown
            .iter()
            .any(|text| text.starts_with("Writes this meeting's first transcript")),
        "a failed meeting has no transcript to replace"
    );
    assert!(
        !shown
            .iter()
            .any(|text| text.starts_with("Replaces the transcript"))
    );
}
