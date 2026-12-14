use super::delete::{delete_in, delete_meeting};
use super::finish::discard_if_empty_in;
use super::retention::{
    audio_expired_meetings, expired_meetings, trash_audio_tracks, trash_expired,
};
use super::*;
use hound::WavReader;

#[cfg(target_os = "macos")]
#[test]
fn decodes_float_and_aligned_24_bit_integer_samples() {
    use super::os::decode_samples;
    let float = [0.25_f32.to_le_bytes(), (-0.5_f32).to_le_bytes()].concat();
    assert_eq!(decode_samples(&float, 2, 4, 32, 1).unwrap(), [0.25, -0.5]);

    let integer = [
        0x4000_0000_i32.to_le_bytes(),
        (-0x4000_0000_i32).to_le_bytes(),
    ]
    .concat();
    assert_eq!(decode_samples(&integer, 2, 4, 24, 20).unwrap(), [0.5, -0.5]);
}

#[cfg(target_os = "macos")]
#[test]
fn rejects_non_numeric_media_times() {
    use super::os::media_time_us;
    use screencapturekit::prelude::CMTime;
    assert_eq!(media_time_us(CMTime::new(3, 2)), Some(1_500_000));
    assert_eq!(media_time_us(CMTime::INVALID), None);
    assert_eq!(media_time_us(CMTime::positive_infinity()), None);
}

#[test]
fn transcript_entries_coalesce_into_source_turns_without_hiding_long_pauses() {
    let entry = |source, start_ms, end_ms, text: &str| TranscriptEntry {
        source,
        start_ms,
        end_ms,
        text: text.into(),
        speaker: None,
    };
    let turns = coalesce_transcript([
        entry(MeetingSource::Microphone, 0, 1_000, "First."),
        entry(MeetingSource::Microphone, 1_400, 2_000, "Second."),
        entry(MeetingSource::System, 2_000, 3_000, "Reply."),
        entry(MeetingSource::System, 7_000, 8_000, "Later."),
    ]);

    assert_eq!(turns.len(), 3);
    assert_eq!(turns[0].text, "First. Second.");
    assert_eq!(turns[1].text, "Reply.");
    assert_eq!(turns[2].text, "Later.");
}

#[test]
fn final_transcript_replaces_the_rolling_transcript_atomically() {
    let directory = std::env::temp_dir().join(format!(
        "hex-meeting-transcript-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir_all(&directory).unwrap();
    let rolling = TranscriptEntry {
        source: MeetingSource::Microphone,
        start_ms: 0,
        end_ms: 500,
        text: "rolling transcript".into(),
        speaker: None,
    };
    fs::write(
        directory.join(transcript::ROLLING_FILE),
        format!(
            "{{\"covered_ms\":{{\"system\":null,\"microphone\":500}}}}\n{}\n",
            serde_json::to_string(&rolling).unwrap()
        ),
    )
    .unwrap();
    assert_eq!(
        transcript_entries_in(&directory).unwrap()[0].text,
        "rolling transcript"
    );

    let final_entry = TranscriptEntry {
        source: MeetingSource::Microphone,
        start_ms: 0,
        end_ms: 500,
        text: "final transcript".into(),
        speaker: None,
    };
    fs::write(
        directory.join("transcript.ndjson"),
        format!("{}\n", serde_json::to_string(&final_entry).unwrap()),
    )
    .unwrap();
    assert_eq!(
        transcript_entries_in(&directory).unwrap()[0].text,
        "rolling transcript"
    );
    fs::write(directory.join("transcript.md.tmp"), "# Final\n").unwrap();
    let active = ActiveMeeting::acquire(&directory).unwrap();
    recover_final_publication(&directory).unwrap();
    assert!(!directory.join("transcript.md").exists());
    drop(active);
    recover_final_publication(&directory).unwrap();
    assert_eq!(
        transcript_entries_in(&directory).unwrap()[0].text,
        "final transcript"
    );
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn reading_a_transcript_ignores_an_in_flight_trailing_write() {
    let path = std::env::temp_dir().join(format!(
        "hex-transcript-tail-{}-{}.ndjson",
        std::process::id(),
        now_ms()
    ));
    let complete = TranscriptEntry {
        source: MeetingSource::System,
        start_ms: 0,
        end_ms: 500,
        text: "complete".into(),
        speaker: None,
    };
    fs::write(
        &path,
        format!(
            "{}\n{{\"source\":\"system\"",
            serde_json::to_string(&complete).unwrap()
        ),
    )
    .unwrap();

    let events: Vec<TranscriptEntry> = read_ndjson(&path).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].text, "complete");

    let mut bytes = fs::read(&path).unwrap();
    bytes.extend_from_slice(&[0xe2, 0x82]);
    fs::write(&path, bytes).unwrap();
    let events: Vec<TranscriptEntry> = read_ndjson(&path).unwrap();
    assert_eq!(events.len(), 1);
    fs::remove_file(path).unwrap();
}

#[test]
fn capture_failures_are_persisted_instead_of_looking_interrupted() {
    let directory = std::env::temp_dir().join(format!(
        "hex-meeting-failure-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir_all(&directory).unwrap();
    let manifest = MeetingManifest {
        schema_version: 1,
        id: "failure-test".into(),
        title: "Failure test".into(),
        status: MeetingStatus::Recording,
        created_at_ms: now_ms(),
        ended_at_ms: None,
        duration_ms: None,
        system: TrackManifest::default(),
        microphone: TrackManifest::default(),
        live_transcription_error: None,
        error: None,
        app: None,
        export_path: None,
        export_error: None,
        echo_suppressed_utterances: 0,
        provisional_title: None,
        notes: None,
        notes_error: None,
        calendar: None,
        title_source: None,
        chapters: Vec::new(),
        tags: Vec::new(),
        chapters_refined: false,
        retention_applies: false,
        export_sha256: None,
        notes_export_path: None,
        notes_export_sha256: None,
        notes_export_removed: false,
        audio_removed_at_ms: None,
        transcript_language: None,
        imported: false,
        speakers: Default::default(),
        diarizer_version: None,
        warnings: Vec::new(),
    };
    write_manifest(&directory, &manifest).unwrap();

    use color_eyre::eyre::WrapErr as _;
    let err = Err::<(), _>(eyre!("output truncated"))
        .wrap_err("capture setup failed")
        .unwrap_err();
    persist_meeting_failure(&directory, &err);

    let manifest = read_manifest(&directory).unwrap();
    assert_eq!(manifest.status, MeetingStatus::Failed);
    assert_eq!(
        manifest.error.as_deref(),
        Some("capture setup failed: output truncated")
    );
    assert!(manifest.ended_at_ms.is_some());
    assert!(manifest.duration_ms.is_some());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn mid_meeting_capture_loss_proceeds_to_transcription_when_audio_was_recorded() {
    let directory = std::env::temp_dir().join(format!(
        "hex-meeting-capture-loss-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir_all(&directory).unwrap();
    let mut manifest = MeetingManifest {
        schema_version: 1,
        id: "capture-loss-test".into(),
        title: "Capture loss test".into(),
        status: MeetingStatus::Recording,
        created_at_ms: now_ms(),
        ended_at_ms: Some(now_ms()),
        duration_ms: Some(60_000),
        system: TrackManifest::default(),
        microphone: TrackManifest::default(),
        live_transcription_error: None,
        error: None,
        app: None,
        export_path: None,
        export_error: None,
        echo_suppressed_utterances: 0,
        provisional_title: None,
        notes: None,
        notes_error: None,
        calendar: None,
        title_source: None,
        chapters: Vec::new(),
        tags: Vec::new(),
        chapters_refined: false,
        retention_applies: false,
        export_sha256: None,
        notes_export_path: None,
        notes_export_sha256: None,
        notes_export_removed: false,
        audio_removed_at_ms: None,
        transcript_language: None,
        imported: false,
        speakers: Default::default(),
        diarizer_version: None,
        warnings: Vec::new(),
    };
    let (sender, receiver) = mpsc::sync_channel(4);

    let empty_error = prepare_for_transcription(
        &directory,
        &mut manifest,
        Some("SCStream error (No capture source provided)".into()),
        Ok(()),
        Some(&sender),
    )
    .unwrap_err();
    assert!(
        empty_error
            .to_string()
            .contains("No capture source provided")
    );
    assert!(receiver.try_recv().is_err());

    manifest.system.samples = 16_000 * 60;
    prepare_for_transcription(
        &directory,
        &mut manifest,
        Some(
            "SCStream error (No capture source provided): Failed to find any displays or windows to capture"
                .into(),
        ),
        Err(eyre!("stream already stopped")),
        Some(&sender),
    )
    .unwrap();
    assert_eq!(manifest.status, MeetingStatus::Transcribing);
    assert_eq!(manifest.error, None);
    assert_eq!(receiver.try_recv().unwrap(), RecordingUpdate::Transcribing);
    let persisted = read_manifest(&directory).unwrap();
    assert_eq!(persisted.status, MeetingStatus::Transcribing);
    assert_eq!(persisted.error, None);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn abandoned_recording_and_finalization_are_recovered_as_interrupted() {
    assert_eq!(
        recovered_status(MeetingStatus::Starting, false, false),
        MeetingStatus::Interrupted
    );
    assert_eq!(
        recovered_status(MeetingStatus::Recording, false, false),
        MeetingStatus::Interrupted
    );
    assert_eq!(
        recovered_status(MeetingStatus::Transcribing, false, false),
        MeetingStatus::Interrupted
    );
    assert_eq!(
        recovered_status(MeetingStatus::Recording, true, false),
        MeetingStatus::Recording
    );
    assert_eq!(
        recovered_status(MeetingStatus::Complete, false, true),
        MeetingStatus::Complete
    );
    assert_eq!(
        recovered_status(MeetingStatus::Transcribing, false, true),
        MeetingStatus::Complete
    );
    assert_eq!(
        recovered_status(MeetingStatus::Complete, false, false),
        MeetingStatus::Interrupted
    );
}

#[test]
fn meeting_lock_reports_liveness_across_file_descriptors() {
    let directory = std::env::temp_dir().join(format!(
        "hex-meeting-lock-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir_all(&directory).unwrap();

    let active = ActiveMeeting::acquire(&directory).unwrap();
    assert_eq!(meeting_is_active(&directory), Some(true));
    drop(active);
    assert_eq!(meeting_is_active(&directory), Some(false));

    fs::remove_dir_all(directory).unwrap();
}

fn finished_meeting(name: &str, title: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("hex-{name}-{}-{}", std::process::id(), now_ms()));
    let directory = base.join("1760000000000-1");
    fs::create_dir_all(&directory).unwrap();
    let export = base.join("2026-10-15 1418 Meeting.md");
    fs::write(
        &export,
        format!("# {title}\n\n## Transcript\n\n**You** · 00:01\nHi.\n"),
    )
    .unwrap();
    let manifest: MeetingManifest = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "id": "1760000000000-1",
        "title": title,
        "status": "complete",
        "created_at_ms": 1_760_000_000_000_u64,
        "ended_at_ms": 1_760_000_060_000_u64,
        "duration_ms": 60_000,
        "system": {"file": "system.wav", "samples": 0, "dropped_packets": 0},
        "microphone": {"file": "microphone.wav", "samples": 0, "dropped_packets": 0},
        "error": null,
        "export_path": export,
    }))
    .unwrap();
    write_manifest(&directory, &manifest).unwrap();
    (base, directory)
}

#[test]
fn a_meeting_manifest_round_trips_a_microphone_warning_and_old_ones_have_none() {
    let mut manifest: MeetingManifest = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "id": "1760000000000-1",
        "title": "Old meeting",
        "status": "complete",
        "created_at_ms": 1_760_000_000_000_u64,
        "ended_at_ms": 1_760_000_060_000_u64,
        "duration_ms": 60_000,
        "system": {"file": "system.wav", "samples": 0, "dropped_packets": 0},
        "microphone": {"file": "microphone.wav", "samples": 0, "dropped_packets": 0},
        "error": null,
    }))
    .unwrap();
    assert_eq!(manifest.microphone.warning, None);
    assert!(
        serde_json::to_value(&manifest).unwrap()["microphone"]
            .get("warning")
            .is_none(),
        "an unset warning is not written"
    );

    manifest.microphone.warning = Some(TrackWarning::DigitalSilence);
    let stored = serde_json::to_value(&manifest).unwrap();
    assert_eq!(
        stored["microphone"]["warning"],
        serde_json::json!("digital_silence")
    );
    let parsed: MeetingManifest = serde_json::from_value(stored).unwrap();
    assert_eq!(
        parsed.microphone.warning,
        Some(TrackWarning::DigitalSilence)
    );
}

#[test]
fn renaming_updates_the_manifest_and_an_unedited_markdown_heading() {
    let (base, directory) = finished_meeting("rename", "Meeting — 2:18 PM");
    let export = read_manifest(&directory).unwrap().export_path.unwrap();
    let renamed = rename_meeting_with(&directory, "  Arcade   planning ", false).unwrap();
    assert_eq!(renamed.title, "Arcade planning");
    assert_eq!(read_manifest(&directory).unwrap().title, "Arcade planning");
    // Live chapters read the title's source; with `meetings.live_chapters` off
    // the manifest gains no field.
    let live_chapters = crate::app_settings::meeting_live_chapters();
    assert_eq!(
        fs::read_to_string(directory.join("manifest.json"))
            .unwrap()
            .contains("title_source"),
        live_chapters
    );
    assert!(
        fs::read_to_string(&export)
            .unwrap()
            .starts_with("# Arcade planning\n")
    );

    // A heading the user changed is theirs; only the manifest follows.
    fs::write(&export, "# My own heading\n\nNotes.\n").unwrap();
    rename_meeting_with(&directory, "Arcade sync", false).unwrap();
    assert_eq!(read_manifest(&directory).unwrap().title, "Arcade sync");
    assert_eq!(
        fs::read_to_string(&export).unwrap(),
        "# My own heading\n\nNotes.\n"
    );
    assert!(rename_meeting_with(&directory, "   ", false).is_err());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn a_rename_follows_the_title_when_descriptive_file_names_are_on() {
    let (base, directory) = finished_meeting("rename-file-name", "Meeting — 2:18 PM");
    let export = read_manifest(&directory).unwrap().export_path.unwrap();
    let renamed = rename_meeting_with(&directory, "Arcade planning", true).unwrap();
    let path = renamed.export_path.clone().unwrap();
    assert_ne!(path, export);
    assert!(!export.exists());
    // The rename keeps the file's own date and time prefix, not one
    // recomputed from `created_at_ms`.
    assert_eq!(
        path.file_name().unwrap().to_string_lossy(),
        "2026-10-15 1418 Arcade planning.md"
    );
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .starts_with("# Arcade planning\n")
    );

    // With the switch off the next rename keeps the file name.
    let kept = rename_meeting_with(&directory, "Arcade sync", false).unwrap();
    assert_eq!(kept.export_path, Some(path.clone()));
    assert!(path.exists());
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .starts_with("# Arcade sync\n")
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn a_rename_without_descriptive_names_still_retitles_the_notes_file() {
    let (base, directory) = finished_meeting("rename-notes", "Old title");
    let mut manifest = read_manifest(&directory).unwrap();
    let export = manifest.export_path.clone().unwrap();
    let notes = base.join("2026-10-15 1418 Design sync.notes.md");
    fs::write(&notes, "# Old title\n").unwrap();
    manifest.notes = Some(MeetingNotes {
        title: "Design sync".into(),
        summary: "They agreed to ship on Friday.".into(),
        ..MeetingNotes::default()
    });
    manifest.notes_export_path = Some(notes.clone());
    manifest.notes_export_sha256 = file_sha256(&notes);
    write_manifest(&directory, &manifest).unwrap();

    let renamed = rename_meeting_with(&directory, "Arcade planning", false).unwrap();

    assert_eq!(renamed.export_path, Some(export.clone()));
    let written = fs::read_to_string(&notes).unwrap();
    assert!(written.starts_with("# Arcade planning\n"));
    assert!(written.contains(
        "- **Transcript:** [2026-10-15 1418 Meeting.md](\
                              2026-10-15%201418%20Meeting.md)"
    ));
    assert_eq!(
        read_manifest(&directory).unwrap().notes_export_sha256,
        Some(text_sha256(written.as_bytes()))
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn chapters_extend_every_title_but_one_the_user_typed() {
    let chapters = vec![
        Chapter {
            title: "Image storage".into(),
            summary: String::new(),
            start_ms: 0,
        },
        Chapter {
            title: "Motion lint".into(),
            summary: String::new(),
            start_ms: 200_000,
        },
        Chapter {
            title: "Chat app name".into(),
            summary: String::new(),
            start_ms: 500_000,
        },
    ];
    let (base, directory) = finished_meeting("chapter-title", "Team sync");
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.duration_ms = Some(700_000);
    manifest.chapters = chapters;
    // Older manifests have no source: a title other than the default is
    // the user's, so chapters leave it alone.
    assert_eq!(manifest.title_source, None);
    assert_eq!(manifest.title_source(), TitleSource::User);
    assert_eq!(display_title(&manifest), "Team sync");

    for source in [TitleSource::Call, TitleSource::Calendar] {
        manifest.title_source = Some(source);
        assert_eq!(
            display_title(&manifest),
            "Team sync: Image storage, Motion lint, Chat app name"
        );
    }
    let default = default_title(None, manifest.created_at_ms);
    manifest.title = default.clone();
    manifest.title_source = None;
    assert_eq!(manifest.title_source(), TitleSource::Default);
    assert_eq!(
        display_title(&manifest),
        format!("{default}: Image storage, Motion lint, Chat app name")
    );
    manifest.provisional_title = Some("Launch prep".into());
    assert_eq!(
        display_title(&manifest),
        "Launch prep: Image storage, Motion lint, Chat app name"
    );
    write_manifest(&directory, &manifest).unwrap();

    // A rename is the user's, and stays theirs while the recorder, holding
    // its own copy of the manifest, records more chapters.
    let renamed = rename_meeting(&directory, "Budget").unwrap();
    assert_eq!(renamed.title_source, Some(TitleSource::User));
    assert_eq!(display_title(&read_manifest(&directory).unwrap()), "Budget");
    adopt_rename(&directory, &mut manifest);
    assert_eq!(manifest.title, "Budget");
    assert_eq!(manifest.title_source(), TitleSource::User);
    assert_eq!(display_title(&manifest), "Budget");

    // A generated title on disk is not adopted.
    let mut generated = read_manifest(&directory).unwrap();
    generated.title = "Calendar name".into();
    generated.title_source = Some(TitleSource::Calendar);
    write_manifest(&directory, &generated).unwrap();
    adopt_rename(&directory, &mut manifest);
    assert_eq!(manifest.title, "Budget");
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn an_old_twelve_hour_default_title_stays_the_default_in_another_language() {
    let (base, directory) = finished_meeting("old-default-title", "Meeting");
    let mut manifest = read_manifest(&directory).unwrap();
    let started = transcript::LocalTime::from_ms(manifest.created_at_ms);
    manifest.title = format!("Meeting — {}", started.twelve_hour_clock());
    assert!(
        manifest.title.ends_with(" AM") || manifest.title.ends_with(" PM"),
        "{}",
        manifest.title
    );
    assert_eq!(manifest.title_source, None);

    crate::desktop::i18n::apply(Some("de"));
    assert_ne!(manifest.title, default_title(None, manifest.created_at_ms));
    assert_eq!(manifest.title_source(), TitleSource::Default);
    // A 24-hour default title also stays the default when switched to a 12-hour clock.
    manifest.title = format!("Meeting — {}", started.twenty_four_hour_clock());
    crate::desktop::i18n::set_test_hour_cycle(Some(rune::HourCycle::H12));
    assert_eq!(manifest.title_source(), TitleSource::Default);
    crate::desktop::i18n::set_test_hour_cycle(None);
    crate::desktop::i18n::apply(Some("en"));
    fs::remove_dir_all(base).unwrap();
}

/// Writes the pair of final transcript files a completed pass publishes, so
/// discard decisions read a real transcript.ndjson.
fn write_final_transcript(directory: &Path, entries: &[TranscriptEntry]) {
    let mut ndjson = String::new();
    for entry in entries {
        ndjson.push_str(&serde_json::to_string(entry).unwrap());
        ndjson.push('\n');
    }
    fs::write(directory.join("transcript.ndjson"), ndjson).unwrap();
    fs::write(directory.join("transcript.md"), "# Meeting\n").unwrap();
}

#[test]
fn an_empty_finished_meeting_is_moved_to_the_trash() {
    let (base, directory) = finished_meeting("discard-empty", "Design sync");
    write_final_transcript(&directory, &[]);
    let manifest = read_manifest(&directory).unwrap();
    let export = manifest.export_path.clone().unwrap();
    let mut trashed = Vec::new();
    let discarded = discard_if_empty_in(&base, &manifest, |path| {
        trashed.push(path.to_path_buf());
        Ok(())
    })
    .unwrap();
    assert!(discarded);
    assert_eq!(trashed, [export, directory.clone()]);
    fs::remove_dir_all(base).unwrap();
}

/// Asserts a meeting is kept: false, and nothing handed to the Trash.
fn assert_kept(base: &Path, manifest: &MeetingManifest) {
    let mut trashed = Vec::new();
    let discarded = discard_if_empty_in(base, manifest, |path| {
        trashed.push(path.to_path_buf());
        Ok(())
    });
    assert!(!discarded.unwrap());
    assert!(trashed.is_empty());
}

#[test]
fn a_meeting_with_speech_or_a_failure_is_never_discarded() {
    // One finished entry is enough to keep the meeting.
    let (base, directory) = finished_meeting("discard-spoken", "Design sync");
    write_final_transcript(
        &directory,
        &[TranscriptEntry {
            source: MeetingSource::Microphone,
            start_ms: 1_000,
            end_ms: 2_000,
            text: "Hi.".into(),
            speaker: None,
        }],
    );
    let manifest = read_manifest(&directory).unwrap();
    assert_kept(&base, &manifest);
    fs::remove_dir_all(base).unwrap();

    // A transcription failure is not an empty success.
    let (base, directory) = finished_meeting("discard-failed", "Design sync");
    write_final_transcript(&directory, &[]);
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Failed;
    manifest.error = Some("the model failed".into());
    write_manifest(&directory, &manifest).unwrap();
    assert_kept(&base, &manifest);
    fs::remove_dir_all(base).unwrap();

    // An Interrupted meeting, and a Complete one that carries an error, wait
    // for a person instead of being swept.
    let (base, directory) = finished_meeting("discard-interrupted", "Design sync");
    write_final_transcript(&directory, &[]);
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Interrupted;
    write_manifest(&directory, &manifest).unwrap();
    assert_kept(&base, &manifest);
    fs::remove_dir_all(base).unwrap();

    let (base, directory) = finished_meeting("discard-error", "Design sync");
    write_final_transcript(&directory, &[]);
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.error = Some("a stale failure".into());
    write_manifest(&directory, &manifest).unwrap();
    assert_kept(&base, &manifest);
    fs::remove_dir_all(base).unwrap();

    // Complete with a skipped-chunk warning stays so recorded audio is never trashed.
    let (base, directory) = finished_meeting("discard-warning", "Design sync");
    write_final_transcript(&directory, &[]);
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.warnings = vec!["skipped 1 system audio chunk during transcription".into()];
    write_manifest(&directory, &manifest).unwrap();
    assert_kept(&base, &manifest);
    fs::remove_dir_all(base).unwrap();

    // Complete without the published transcript pair is not a finished pass.
    let (base, directory) = finished_meeting("discard-unpublished", "Design sync");
    let manifest = read_manifest(&directory).unwrap();
    assert_kept(&base, &manifest);
    fs::remove_dir_all(base).unwrap();

    // A final pass still pending keeps the meeting: deletion would race it.
    let (base, directory) = finished_meeting("discard-pending", "Design sync");
    write_final_transcript(&directory, &[]);
    let manifest = read_manifest(&directory).unwrap();
    fs::write(directory.join(FINAL_PENDING_FILE), b"").unwrap();
    let mut trashed = Vec::new();
    let refused = discard_if_empty_in(&base, &manifest, |path| {
        trashed.push(path.to_path_buf());
        Ok(())
    });
    assert!(refused.is_err());
    assert!(trashed.is_empty());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn a_meeting_that_dropped_echo_is_kept_even_with_no_entries() {
    let (base, directory) = finished_meeting("discard-echo", "Design sync");
    write_final_transcript(&directory, &[]);
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.echo_suppressed_utterances = 2;
    write_manifest(&directory, &manifest).unwrap();
    assert_kept(&base, &manifest);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn deleting_trashes_the_markdown_then_the_recording_and_refuses_while_recording() {
    let (base, directory) = finished_meeting("trash", "Design sync");
    let export = read_manifest(&directory).unwrap().export_path.unwrap();
    let mut trashed = Vec::new();

    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Recording;
    write_manifest(&directory, &manifest).unwrap();
    let active = ActiveMeeting::acquire(&directory).unwrap();
    let refused = delete_meeting(&directory, |path| {
        trashed.push(path.to_path_buf());
        Ok(())
    });
    let error = refused.unwrap_err();
    assert_eq!(error.code(), "meeting-recording");
    assert!(error.to_string().contains("Stop the recording"));
    assert!(trashed.is_empty());
    drop(active);

    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Complete;
    write_manifest(&directory, &manifest).unwrap();
    let deleted = delete_meeting(&directory, |path| {
        trashed.push(path.to_path_buf());
        Ok(())
    })
    .unwrap();
    assert_eq!(deleted.id, "1760000000000-1");
    assert_eq!(deleted.title, "Design sync");
    assert!(deleted.markdown);
    assert_eq!(trashed, [export.clone(), directory.clone()]);

    // Without a Markdown copy only the recording moves.
    fs::remove_file(&export).unwrap();
    trashed.clear();
    let deleted = delete_meeting(&directory, |path| {
        trashed.push(path.to_path_buf());
        Ok(())
    })
    .unwrap();
    assert!(!deleted.markdown);
    assert_eq!(trashed, [directory]);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn deleting_refuses_a_transcribing_meeting_and_one_still_awaiting_its_final_transcript() {
    let (base, directory) = finished_meeting("trash-busy", "Design sync");
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Transcribing;
    write_manifest(&directory, &manifest).unwrap();
    let active = ActiveMeeting::acquire(&directory).unwrap();
    let refused = delete_meeting(&directory, |_| Ok(())).unwrap_err();
    assert_eq!(refused.code(), "meeting-transcribing");
    assert!(refused.message().contains("transcript"));
    drop(active);

    // A quit mid-final-pass leaves final.pending until the next launch
    // finishes it: that draft is not deleted.
    manifest.status = MeetingStatus::Interrupted;
    write_manifest(&directory, &manifest).unwrap();
    fs::write(directory.join(FINAL_PENDING_FILE), b"").unwrap();
    let refused = delete_meeting(&directory, |_| Ok(())).unwrap_err();
    assert_eq!(refused.code(), "meeting-final-pending");
    assert!(directory.exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn deleting_refuses_ids_that_are_not_one_meeting_folder() {
    let base = std::env::temp_dir().join(format!("hex-trash-unknown-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(base.join("1760000000000-1")).unwrap();
    let mut trashed = Vec::new();
    for id in ["", ".", "..", "../1760000000000-1", "a/b", r"a\b"] {
        let refused = delete_in(&base, id, |path| {
            trashed.push(path.to_path_buf());
            Ok(())
        })
        .unwrap_err();
        assert_eq!(refused.code(), "not-found", "{id:?}");
    }
    // A folder with no manifest isn't a meeting either.
    let refused = delete_in(&base, "1760000000000-1", |_| Ok(())).unwrap_err();
    assert_eq!(refused.code(), "not-found");
    assert!(trashed.is_empty());
    assert!(base.join("1760000000000-1").exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn deleting_trashes_a_tracked_notes_file_after_the_transcript() {
    let (base, directory) = finished_meeting("trash-notes", "Design sync");
    let mut manifest = read_manifest(&directory).unwrap();
    let export = manifest.export_path.clone().unwrap();
    let notes = base.join("2026-10-15 1418 Design sync.notes.md");
    fs::write(&notes, "# Design sync\n").unwrap();
    manifest.notes_export_path = Some(notes.clone());
    manifest.notes_export_sha256 = file_sha256(&notes);
    write_manifest(&directory, &manifest).unwrap();

    let mut trashed = Vec::new();
    delete_meeting(&directory, |path| {
        trashed.push(path.to_path_buf());
        Ok(())
    })
    .unwrap();
    assert_eq!(trashed, [export, notes, directory]);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn the_exported_markdown_is_the_reveal_target_only_while_it_exists() {
    let (base, directory) = finished_meeting("reveal", "Design sync");
    let manifest = read_manifest(&directory).unwrap();
    let export = manifest.export_path.clone().unwrap();
    assert_eq!(
        RevealTarget::for_meeting(&manifest, &directory),
        RevealTarget::Markdown(export.clone())
    );
    fs::remove_file(&export).unwrap();
    assert_eq!(
        RevealTarget::for_meeting(&read_manifest(&directory).unwrap(), &directory),
        RevealTarget::Folder(directory.clone())
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn separate_audio_expiry_covers_only_finished_meetings_older_than_it() {
    use crate::app_settings::MeetingRetention;
    let day = MeetingRetention::Day.max_age_ms().unwrap();
    let now = 100 * day;
    let mut meetings = vec![
        retention_manifest(
            "old",
            MeetingStatus::Complete,
            now - 3 * day,
            Some(now - 2 * day),
        ),
        // Exactly at the cutoff: kept.
        retention_manifest("edge", MeetingStatus::Complete, now - day, Some(now - day)),
        retention_manifest(
            "interrupted",
            MeetingStatus::Interrupted,
            now - 3 * day,
            Some(now - 2 * day),
        ),
        retention_manifest(
            "failed",
            MeetingStatus::Failed,
            now - 3 * day,
            Some(now - 2 * day),
        ),
        retention_manifest("starting", MeetingStatus::Starting, now - 3 * day, None),
        retention_manifest("recording", MeetingStatus::Recording, now - 3 * day, None),
        retention_manifest(
            "transcribing",
            MeetingStatus::Transcribing,
            now - 3 * day,
            Some(now - 2 * day),
        ),
        retention_manifest(
            "already-removed",
            MeetingStatus::Complete,
            now - 3 * day,
            Some(now - 2 * day),
        ),
        retention_manifest(
            "pending",
            MeetingStatus::Complete,
            now - 3 * day,
            Some(now - 2 * day),
        ),
    ];
    meetings[7].audio_removed_at_ms = Some(now - day / 2);
    let pending = vec!["pending".to_string()];

    assert_eq!(
        audio_expired_meetings(&meetings, MeetingRetention::Day, &pending, now),
        ["old"]
    );
    assert!(audio_expired_meetings(&meetings, MeetingRetention::Week, &pending, now).is_empty());
    assert!(audio_expired_meetings(&meetings, MeetingRetention::Month, &pending, now).is_empty());
    // Unchosen, or the lab off, never removes audio.
    assert!(!audio_expired(&meetings[0], meetings[0].status, None, now));
}

#[test]
fn audio_expiry_moves_only_the_wavs_and_records_it() {
    let (base, directory) = finished_meeting("audio-expiry", "Design sync");
    fs::write(directory.join("system.wav"), b"system").unwrap();
    fs::write(directory.join("microphone.wav"), b"microphone").unwrap();
    fs::write(directory.join("transcript.ndjson"), b"{}\n").unwrap();
    fs::write(directory.join("transcript.md"), b"# Design sync\n").unwrap();
    let export = read_manifest(&directory).unwrap().export_path.unwrap();
    let mut trashed = Vec::new();
    trash_audio_tracks(
        &directory,
        |_| false,
        |path| {
            trashed.push(path.to_path_buf());
            fs::remove_file(path)?;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        trashed,
        [
            directory.join("system.wav"),
            directory.join("microphone.wav")
        ]
    );
    assert!(!directory.join("system.wav").exists());
    assert!(!directory.join("microphone.wav").exists());
    assert!(directory.join("transcript.ndjson").exists());
    assert!(directory.join("transcript.md").exists());
    assert!(export.exists(), "the exported Markdown stays");
    let manifest = read_manifest(&directory).unwrap();
    assert!(manifest.audio_removed_at_ms.is_some());
    assert_eq!(manifest.title, "Design sync");

    // A second pass has nothing left to move.
    trashed.clear();
    trash_audio_tracks(
        &directory,
        |_| false,
        |path| {
            trashed.push(path.to_path_buf());
            fs::remove_file(path)?;
            Ok(())
        },
    )
    .unwrap();
    assert!(trashed.is_empty());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn audio_expiry_keeps_a_rename_that_lands_while_the_wavs_move() {
    let (base, directory) = finished_meeting("audio-expiry-rename", "Design sync");
    let mut manifest = read_manifest(&directory).unwrap();
    let export = manifest.export_path.clone().unwrap();
    manifest.export_sha256 = file_sha256(&export);
    write_manifest(&directory, &manifest).unwrap();
    fs::write(directory.join("system.wav"), b"system").unwrap();
    fs::write(directory.join("microphone.wav"), b"microphone").unwrap();
    fs::write(directory.join("transcript.ndjson"), b"{}\n").unwrap();
    fs::write(directory.join("transcript.md"), b"# Design sync\n").unwrap();
    let mut renamed = None;
    trash_audio_tracks(
        &directory,
        |_| false,
        |path| {
            if renamed.is_none() {
                renamed = Some(rename_meeting(&directory, "Arcade planning").unwrap());
            }
            fs::remove_file(path)?;
            Ok(())
        },
    )
    .unwrap();
    let renamed = renamed.expect("the rename ran before the first WAV moved");
    assert!(
        renamed.export_sha256.is_some(),
        "the rename claimed its copy"
    );
    let manifest = read_manifest(&directory).unwrap();
    assert_eq!(manifest.title, "Arcade planning");
    assert_eq!(manifest.export_sha256, renamed.export_sha256);
    assert!(manifest.audio_removed_at_ms.is_some());
    assert_eq!(
        file_sha256(manifest.export_path.as_ref().unwrap()),
        manifest.export_sha256
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn audio_expiry_leaves_unfinished_pending_locked_or_annotated_meetings() {
    let (base, directory) = finished_meeting("audio-skip", "Design sync");
    fs::write(directory.join("system.wav"), b"system").unwrap();
    fs::write(directory.join("transcript.ndjson"), b"{}\n").unwrap();
    fs::write(directory.join("transcript.md"), b"# Design sync\n").unwrap();
    let mut trashed = Vec::new();
    fn try_audio(directory: &Path, notes_busy: bool, trashed: &mut Vec<PathBuf>) -> Result<()> {
        trash_audio_tracks(
            directory,
            |_| notes_busy,
            |path| {
                trashed.push(path.to_path_buf());
                Ok(())
            },
        )
    }

    // Notes are being written.
    assert!(
        try_audio(&directory, true, &mut trashed)
            .unwrap_err()
            .to_string()
            .contains("notes")
    );
    assert!(trashed.is_empty());

    // Its final transcript is still pending.
    fs::write(directory.join(FINAL_PENDING_FILE), b"").unwrap();
    assert!(try_audio(&directory, false, &mut trashed).is_err());
    assert!(trashed.is_empty());
    fs::remove_file(directory.join(FINAL_PENDING_FILE)).unwrap();

    // A recorder still holds its folder.
    let active = ActiveMeeting::acquire(&directory).unwrap();
    assert!(try_audio(&directory, false, &mut trashed).is_err());
    assert!(trashed.is_empty());
    drop(active);

    // Interrupted or failed meetings keep their audio.
    for status in [MeetingStatus::Interrupted, MeetingStatus::Failed] {
        let mut manifest = read_manifest(&directory).unwrap();
        manifest.status = status;
        write_manifest(&directory, &manifest).unwrap();
        assert!(try_audio(&directory, false, &mut trashed).is_err());
        assert!(trashed.is_empty());
    }

    // A Complete meeting whose final transcript is missing keeps its audio,
    // the only way left to rebuild that transcript.
    let mut manifest = read_manifest(&directory).unwrap();
    manifest.status = MeetingStatus::Complete;
    write_manifest(&directory, &manifest).unwrap();
    fs::remove_file(directory.join("transcript.md")).unwrap();
    assert!(
        try_audio(&directory, false, &mut trashed)
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    assert!(trashed.is_empty());
    assert!(directory.join("system.wav").exists());
    assert!(
        read_manifest(&directory)
            .unwrap()
            .audio_removed_at_ms
            .is_none()
    );

    // Once it is Complete with its transcript published, only its audio moves.
    fs::write(directory.join("transcript.md"), b"# Design sync\n").unwrap();
    try_audio(&directory, false, &mut trashed).unwrap();
    assert_eq!(trashed, [directory.join("system.wav")]);
    fs::remove_dir_all(base).unwrap();
}

fn retention_manifest(
    id: &str,
    status: MeetingStatus,
    created_at_ms: u64,
    ended_at_ms: Option<u64>,
) -> MeetingManifest {
    MeetingManifest {
        schema_version: 1,
        id: id.into(),
        title: id.into(),
        status,
        created_at_ms,
        ended_at_ms,
        duration_ms: None,
        system: TrackManifest::default(),
        microphone: TrackManifest::default(),
        live_transcription_error: None,
        error: None,
        app: None,
        export_path: None,
        export_error: None,
        echo_suppressed_utterances: 0,
        provisional_title: None,
        notes: None,
        notes_error: None,
        calendar: None,
        title_source: None,
        chapters: Vec::new(),
        tags: Vec::new(),
        chapters_refined: false,
        retention_applies: false,
        export_sha256: None,
        notes_export_path: None,
        notes_export_sha256: None,
        notes_export_removed: false,
        audio_removed_at_ms: None,
        transcript_language: None,
        imported: false,
        speakers: Default::default(),
        diarizer_version: None,
        warnings: Vec::new(),
    }
}

#[test]
fn imported_meetings_keep_their_flag_and_older_manifests_read_as_recorded() {
    let mut manifest = retention_manifest("imported", MeetingStatus::Complete, 1, Some(2));
    let recorded = serde_json::to_value(&manifest).unwrap();
    assert!(
        recorded.get("imported").is_none(),
        "recorded meetings stay unchanged"
    );

    manifest.imported = true;
    let json = serde_json::to_value(&manifest).unwrap();
    assert_eq!(json["imported"], true);
    let decoded: MeetingManifest = serde_json::from_value(json).unwrap();
    assert!(decoded.imported);

    let older: MeetingManifest = serde_json::from_value(recorded).unwrap();
    assert!(!older.imported);
}

#[test]
fn retention_expires_meetings_by_when_they_ended_and_skips_active_ones() {
    use crate::app_settings::MeetingRetention;
    let day = MeetingRetention::Day.max_age_ms().unwrap();
    let now = 100 * day;
    let meetings = [
        // Started long ago but ended an hour ago: kept.
        retention_manifest(
            "long-call",
            MeetingStatus::Complete,
            now - 3 * day,
            Some(now - day / 24),
        ),
        retention_manifest(
            "old",
            MeetingStatus::Complete,
            now - 3 * day,
            Some(now - 2 * day),
        ),
        // No end recorded: its start counts.
        retention_manifest("no-end", MeetingStatus::Failed, now - 2 * day, None),
        retention_manifest(
            "recent-start",
            MeetingStatus::Interrupted,
            now - 1_000,
            None,
        ),
        retention_manifest("recording", MeetingStatus::Recording, now - 5 * day, None),
        retention_manifest(
            "transcribing",
            MeetingStatus::Transcribing,
            now - 5 * day,
            Some(now - 4 * day),
        ),
        retention_manifest(
            "pending",
            MeetingStatus::Interrupted,
            now - 5 * day,
            Some(now - 4 * day),
        ),
        // Exactly at the cutoff: kept.
        retention_manifest("edge", MeetingStatus::Complete, now - day, Some(now - day)),
    ];
    let pending = vec!["pending".to_string()];

    let chosen = Some(MeetingRetention::Day);
    let readable = meetings
        .iter()
        .filter(|meeting| {
            retention::readable(
                meeting,
                meeting.status,
                pending.contains(&meeting.id),
                chosen,
                now,
            )
        })
        .map(|meeting| meeting.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        readable,
        [
            "long-call",
            "recent-start",
            "recording",
            "transcribing",
            "pending",
            "edge"
        ]
    );
    assert_eq!(
        expired_meetings(&meetings, chosen, &pending, now),
        ["old", "no-end"]
    );
    let week = Some(MeetingRetention::Week);
    assert!(expired_meetings(&meetings, week, &pending, now).is_empty());
    assert!(expired_meetings(&meetings, Some(MeetingRetention::Forever), &pending, now).is_empty());
}

#[test]
fn until_one_is_chosen_only_meetings_recorded_since_the_default_expire() {
    use crate::app_settings::{MeetingRetention, MeetingSettings};
    assert_eq!(MeetingSettings::default().retention, None);
    assert_eq!(MeetingRetention::Forever.max_age_ms(), None);
    let day = MeetingRetention::Day.max_age_ms().unwrap();
    let now = 100 * day;
    let older = retention_manifest(
        "older",
        MeetingStatus::Complete,
        now - 9 * day,
        Some(now - 8 * day),
    );
    let newer = MeetingManifest {
        retention_applies: true,
        ..retention_manifest(
            "newer",
            MeetingStatus::Complete,
            now - 9 * day,
            Some(now - 8 * day),
        )
    };
    let meetings = [older, newer];
    assert_eq!(expired_meetings(&meetings, None, &[], now), ["newer"]);
    assert_eq!(retention_for(&meetings[0], None), MeetingRetention::Forever);
    assert_eq!(retention_for(&meetings[1], None), MeetingRetention::Week);
    // Choosing a retention covers older meetings too.
    assert_eq!(
        expired_meetings(&meetings, Some(MeetingRetention::Day), &[], now),
        ["older", "newer"]
    );
}

#[test]
fn expiry_moves_only_the_recording_folder_never_the_exported_copies() {
    let (base, directory) = finished_meeting("expire", "Design sync");
    let mut manifest = read_manifest(&directory).unwrap();
    let export = manifest.export_path.clone().unwrap();
    manifest.export_sha256 = file_sha256(&export);
    let notes = base.join("2026-10-15 1418 Design sync.notes.md");
    fs::write(&notes, "# Design sync\n").unwrap();
    manifest.notes_export_path = Some(notes.clone());
    manifest.notes_export_sha256 = file_sha256(&notes);
    write_manifest(&directory, &manifest).unwrap();
    let mut trashed = Vec::new();
    trash_expired(&directory, |path| {
        trashed.push(path.to_path_buf());
        Ok(())
    })
    .unwrap();
    // Even Hex's own unedited copies stay: they are the person's files.
    assert_eq!(trashed, std::slice::from_ref(&directory));
    assert!(export.exists());
    assert!(notes.exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn hex_rewriting_its_markdown_keeps_it_hexs_and_a_user_edit_does_not() {
    let (base, directory) = finished_meeting("digest", "Meeting — 2:18 PM");
    let mut manifest = read_manifest(&directory).unwrap();
    let export = manifest.export_path.clone().unwrap();
    manifest.export_sha256 = file_sha256(&export);
    write_manifest(&directory, &manifest).unwrap();
    rename_meeting(&directory, "Arcade planning").unwrap();
    let renamed = read_manifest(&directory).unwrap();
    assert_eq!(renamed.export_sha256, file_sha256(&export));

    fs::write(&export, "# Arcade planning\n\nMine now.\n\n## Transcript\n").unwrap();
    rename_meeting(&directory, "Arcade review").unwrap();
    assert_ne!(
        read_manifest(&directory).unwrap().export_sha256,
        file_sha256(&export)
    );
    fs::remove_dir_all(base).unwrap();
}

pub(super) fn packet_at(source: MeetingSource, arrival_ms: u64, samples: usize) -> AudioPacket {
    AudioPacket {
        source,
        pts_us: None,
        arrival_us: arrival_ms * 1_000,
        position: 0,
        sample_rate: SAMPLE_RATE,
        samples: vec![0.25; samples],
        resumed: false,
    }
}

#[test]
fn contiguous_audio_with_jitter_is_not_padded() {
    // One second of audio held, the next 100 ms packet arrives 300 ms late.
    let late = packet_at(MeetingSource::Microphone, 1_500, 1_600);
    assert_eq!(missing_samples(Some(1_000_000), &late), 0);
}

#[test]
fn a_source_that_resumes_after_an_outage_is_padded_back_onto_the_timeline() {
    // The source went silent after one second and resumed at 11.1 s.
    let resumed = packet_at(MeetingSource::System, 11_100, 1_600);
    assert_eq!(missing_samples(Some(1_000_000), &resumed), 160_000);
}

#[test]
fn a_restarted_stream_is_padded_for_a_short_break() {
    // One second held; the input failed and reopened, and its first 100 ms
    // packet arrives at 1.6 s: 500 ms were lost, which must stay on the
    // timeline or every later sample sits half a second early (#3926).
    let mut resumed = packet_at(MeetingSource::Microphone, 1_600, 1_600);
    resumed.resumed = true;
    assert_eq!(missing_samples(Some(1_000_000), &resumed), 8_000);
    // The same arrival from a stream that kept running is only jitter.
    resumed.resumed = false;
    assert_eq!(missing_samples(Some(1_000_000), &resumed), 0);
    // A restart with no real break is not padded.
    let mut contiguous = packet_at(MeetingSource::System, 1_110, 1_600);
    contiguous.resumed = true;
    assert_eq!(missing_samples(Some(1_000_000), &contiguous), 0);
}

#[test]
fn writer_fills_a_capture_gap_with_silence_and_records_it() {
    let directory = std::env::temp_dir().join(format!(
        "hex-meeting-gap-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir_all(&directory).unwrap();
    let (sender, receiver) = mpsc::sync_channel(16);
    for (arrival_ms, source) in [
        (100, MeetingSource::System),
        (100, MeetingSource::Microphone),
        (200, MeetingSource::System),
        (200, MeetingSource::Microphone),
        // System audio drops out for five seconds; the microphone continues.
        (300, MeetingSource::Microphone),
        (5_300, MeetingSource::System),
    ] {
        sender.send(packet_at(source, arrival_ms, 1_600)).unwrap();
    }
    drop(sender);
    let first_audio = AtomicU64::new(NO_AUDIO_YET);
    let stats = write_tracks(&directory, receiver, None, &first_audio).unwrap();
    // The transcript's lines, and the speaker reader, count from here.
    assert_eq!(first_audio.load(Ordering::Relaxed), 100_000);
    assert_eq!(stats.microphone.samples, 4_800);
    assert!(stats.microphone.gaps.is_empty());
    assert_eq!(stats.system.gaps.len(), 1);
    assert_eq!(stats.system.gaps[0].start_ms, 200);
    assert_eq!(stats.system.gaps[0].duration_ms, 5_000);
    assert_eq!(stats.system.samples, 3_200 + 80_000 + 1_600);
    let wav = WavReader::open(directory.join("system.wav")).unwrap();
    assert_eq!(u64::from(wav.len()), stats.system.samples);
    fs::remove_dir_all(directory).unwrap();
}
