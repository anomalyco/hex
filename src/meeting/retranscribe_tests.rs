use std::path::{Path, PathBuf};

use super::*;
use crate::desktop::events::now_ms;
use crate::meeting::query::Library;

fn fixture_root(name: &str, id: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "hex-meeting-again-{name}-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir_all(&root).unwrap();
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/meetings/1790000000000-1001");
    let directory = root.join(id);
    fs::create_dir_all(&directory).unwrap();
    for file in ["manifest.json", "transcript.ndjson", "transcript.md"] {
        fs::copy(source.join(file), directory.join(file)).unwrap();
    }
    let mut manifest: MeetingManifest =
        serde_json::from_slice(&fs::read(directory.join("manifest.json")).unwrap()).unwrap();
    manifest.id = id.into();
    manifest.created_at_ms = now_ms();
    manifest.ended_at_ms = Some(manifest.created_at_ms + 65_000);
    manifest.duration_ms = Some(65_000);
    manifest.notes = Some(MeetingNotes {
        title: "Planning".into(),
        summary: "We planned the week.".into(),
        ..MeetingNotes::default()
    });
    write_manifest(&directory, &manifest).unwrap();
    root
}

fn lines(directory: &Path) -> Vec<TranscriptEntry> {
    read_ndjson(&directory.join("transcript.ndjson")).unwrap()
}

/// The same lines heard in another language, as a run would publish them.
fn heard_again(entries: &[TranscriptEntry]) -> Vec<TranscriptEntry> {
    entries
        .iter()
        .cloned()
        .map(|mut entry| {
            entry.text = format!("opnieuw: {}", entry.text);
            entry
        })
        .collect()
}

#[test]
fn a_new_transcript_keeps_the_old_one_and_restore_swaps_them_back() {
    let id = "1790000000100-3001";
    let root = fixture_root("swap", id);
    let directory = root.join(id);
    fs::write(directory.join("system.wav"), b"audio stays").unwrap();
    let original = lines(&directory);
    let mut manifest = read_manifest(&directory).unwrap();
    let incoming = TranscriptState {
        language: Some("nl".into()),
        ..TranscriptState::default()
    };
    swap(&directory, &mut manifest, &heard_again(&original), incoming).unwrap();

    let shown = lines(&directory);
    assert_eq!(shown.len(), original.len());
    assert!(
        shown
            .iter()
            .all(|entry| entry.text.starts_with("opnieuw: "))
    );
    let markdown = fs::read_to_string(directory.join("transcript.md")).unwrap();
    assert!(markdown.contains("opnieuw: "));
    let manifest = read_manifest(&directory).unwrap();
    assert_eq!(manifest.transcript_language.as_deref(), Some("nl"));
    assert!(
        manifest.notes.is_none(),
        "the old summary goes with its lines"
    );
    assert!(has_previous(&directory));
    let kept: Vec<TranscriptEntry> =
        read_ndjson(&directory.join(PREVIOUS).join("transcript.ndjson")).unwrap();
    assert_eq!(kept, original);

    // Everything that reopens the meeting reads the new lines.
    let meeting = Library::new(&root).meeting(id).unwrap();
    assert!(
        meeting
            .entries
            .iter()
            .all(|entry| entry.text.starts_with("opnieuw: "))
    );

    let mut manifest = read_manifest(&directory).unwrap();
    restore_in(&directory, &mut manifest).unwrap();
    assert_eq!(lines(&directory), original);
    let manifest = read_manifest(&directory).unwrap();
    assert_eq!(manifest.transcript_language, None);
    assert_eq!(
        manifest.notes.map(|notes| notes.summary),
        Some("We planned the week.".into()),
        "the summary comes back with its transcript"
    );
    // Restoring keeps the one it replaced, so the person can switch again.
    let kept: Vec<TranscriptEntry> =
        read_ndjson(&directory.join(PREVIOUS).join("transcript.ndjson")).unwrap();
    assert!(kept.iter().all(|entry| entry.text.starts_with("opnieuw: ")));
    assert_eq!(
        fs::read(directory.join("system.wav")).unwrap(),
        b"audio stays",
        "audio is never touched"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_an_idle_finished_meeting_can_be_claimed() {
    let id = "1790000000200-3002";
    let root = fixture_root("claim", id);
    let directory = root.join(id);
    assert_eq!(
        claim(&root, "1790000000999-9999", Claim::Run).err(),
        Some(Refusal::Unknown)
    );
    assert_eq!(
        claim(&root, "../escape", Claim::Run).err(),
        Some(Refusal::Unknown)
    );
    {
        let _notes = InProgress::claim(id).unwrap();
        assert_eq!(claim(&root, id, Claim::Run).err(), Some(Refusal::Busy));
    }
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Interrupted;
    write_manifest(&directory, &manifest).unwrap();
    assert_eq!(
        claim(&root, id, Claim::Run).err(),
        Some(Refusal::NotFinished)
    );
    manifest.status = MeetingStatus::Complete;
    write_manifest(&directory, &manifest).unwrap();
    fs::write(directory.join(FINAL_PENDING_FILE), b"").unwrap();
    assert_eq!(
        claim(&root, id, Claim::Run).err(),
        Some(Refusal::NotFinished)
    );
    fs::remove_file(directory.join(FINAL_PENDING_FILE)).unwrap();
    let (held, _) = claim(&root, id, Claim::Run).unwrap();
    assert!(
        crate::meeting::notes_in_progress(id),
        "the run holds the notes claim"
    );
    drop(held);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_failed_meeting_can_run_again_but_not_restore() {
    let id = "1790000000250-3005";
    let root = fixture_root("failed", id);
    let directory = root.join(id);
    fs::remove_file(directory.join("transcript.ndjson")).unwrap();
    fs::remove_file(directory.join("transcript.md")).unwrap();
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Failed;
    manifest.error = Some("transcription failed".into());
    write_manifest(&directory, &manifest).unwrap();
    assert_eq!(
        claim(&root, id, Claim::Restore).err(),
        Some(Refusal::NotFinished)
    );
    let (held, _) = claim(&root, id, Claim::Run).unwrap();
    drop(held);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_run_on_a_failed_meeting_publishes_its_first_transcript() {
    let id = "1790000000260-3006";
    let root = fixture_root("recover", id);
    let directory = root.join(id);
    let heard = lines(&directory);
    fs::remove_file(directory.join("transcript.ndjson")).unwrap();
    fs::remove_file(directory.join("transcript.md")).unwrap();
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Failed;
    manifest.error = Some("transcription failed".into());
    manifest.notes = None;
    manifest.chapters = vec![Chapter {
        start_ms: 0,
        title: "Kickoff".into(),
        ..Chapter::default()
    }];
    write_manifest(&directory, &manifest).unwrap();

    // The export goes to a folder of the test's own, never the real one.
    let folder = root.join("Meetings");
    let mut announced = Vec::new();
    let announce = |id: &str| announced.push(id.to_string());
    recover_to(&folder, &directory, &mut manifest, &heard, announce).unwrap();

    assert_eq!(lines(&directory), heard);
    let manifest = read_manifest(&directory).unwrap();
    assert_eq!(manifest.status, MeetingStatus::Complete);
    assert_eq!(manifest.error, None);
    assert_eq!(manifest.chapters.len(), 1, "live chapters stay");
    assert!(!has_previous(&directory), "there was nothing to keep");
    assert_eq!(announced, [id], "subscribers hear it finished once");
    let export = manifest.export_path.clone().unwrap();
    assert!(export.starts_with(&folder) && export.is_file());
    let (held, _) = claim(&root, id, Claim::Restore).unwrap();
    drop(held);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn nothing_starts_while_the_lab_is_off() {
    // Tests run with default settings: the lab is off.
    assert_eq!(
        start("1790000000300-3003", Some("de".into())),
        Err(Refusal::Off)
    );
    assert_eq!(restore("1790000000300-3003").err(), Some(Refusal::Off));
    assert_eq!(
        perform_typed(Request::Cancel("1790000000300-3003".into())),
        Err(Refusal::NotRunning)
    );
    assert_eq!(
        perform(Request::Cancel("1790000000300-3003".into())),
        Ok(()),
        "a late Cancel in the pane is no error"
    );
}

#[test]
fn a_language_is_offered_only_by_models_that_take_one() {
    use crate::transcription::models::{AUTO_LANGUAGE, TranscriptionModelId, language_hint};
    let whisper = TranscriptionModelId::WhisperLargeV3Turbo;
    let choices = choices_for(whisper).unwrap();
    assert!(choices.contains(&"nl"));
    assert!(choices.contains(&AUTO_LANGUAGE));
    assert!(language_hint(whisper, "nl").is_some());
    assert_eq!(language_hint(whisper, AUTO_LANGUAGE), None);
    // Parakeet v3 hears the language itself and takes no hint.
    assert_eq!(choices_for(TranscriptionModelId::ParakeetV3), None);
    assert_eq!(language_hint(TranscriptionModelId::ParakeetV3, "nl"), None);
}
