use std::fs;
use std::time::{Duration, Instant};

use super::*;
use crate::meeting::generator::GeneratedNotes;
use crate::meeting::query::{Library, ListQuery, OffsetRange, SearchQuery, TranscriptQuery};
use crate::meeting::{chapter_entries, markdown, notes, section_markdown, transcript_markdown};

const APP: NameSource = NameSource::CallApp;

fn name(shown: &str) -> SpeakerName {
    SpeakerName::parse(shown).unwrap()
}

fn id(number: u32) -> SpeakerId {
    SpeakerId::numbered(number).unwrap()
}

/// A manifest exactly as a build without speakers wrote it.
const OLD_MANIFEST: &str = r#"{
  "schema_version": 1,
  "id": "1790000000000-1001",
  "title": "Zoom call — 2:30 PM",
  "status": "complete",
  "created_at_ms": 1790000000000,
  "ended_at_ms": 1790000060000,
  "duration_ms": 60000,
  "system": {
    "file": "system.wav",
    "sample_rate": 16000,
    "first_pts_us": 0,
    "last_pts_us": 60000000,
    "first_arrival_us": 0,
    "samples": 960000,
    "dropped_packets": 0
  },
  "microphone": {
    "file": "microphone.wav",
    "sample_rate": 16000,
    "first_pts_us": 0,
    "last_pts_us": 60000000,
    "first_arrival_us": 0,
    "samples": 960000,
    "dropped_packets": 0
  },
  "live_transcription_error": null,
  "error": null,
  "app": "Zoom",
  "export_path": null,
  "export_error": null,
  "echo_suppressed_utterances": 0,
  "provisional_title": null,
  "notes": null,
  "notes_error": null,
  "calendar": {
    "title": "Launch sync",
    "attendees": [
      "Ana Ruiz",
      "Ben Ito"
    ]
  },
  "title_source": "default"
}
"#;

/// Transcript lines exactly as a build without speakers wrote them.
const OLD_TRANSCRIPT: &str = concat!(
    r#"{"source":"microphone","start_ms":0,"end_ms":900,"text":"Can we still ship Thursday?"}"#,
    "\n",
    r#"{"source":"system","start_ms":1000,"end_ms":1900,"text":"Thursday works."}"#,
    "\n",
);

fn manifest() -> MeetingManifest {
    serde_json::from_str(OLD_MANIFEST).unwrap()
}

fn written(manifest: &MeetingManifest) -> String {
    format!("{}\n", serde_json::to_string_pretty(manifest).unwrap())
}

fn lines(entries: &[TranscriptEntry]) -> String {
    entries
        .iter()
        .map(|entry| format!("{}\n", serde_json::to_string(entry).unwrap()))
        .collect()
}

fn said(
    source: MeetingSource,
    speaker: Option<&SpeakerId>,
    second: u64,
    text: &str,
) -> TranscriptEntry {
    TranscriptEntry {
        speaker: speaker.cloned(),
        ..TranscriptEntry::new(source, second * 1_000, second * 1_000 + 900, text)
    }
}

/// A call where Hex named two of the remote speakers and was unsure of one
/// line.
fn named_call() -> (MeetingManifest, Vec<TranscriptEntry>) {
    let mut manifest = manifest();
    let priya = manifest.speakers.add(name("Priya Nair"), APP);
    let marcus = manifest.speakers.add(name("Marcus Webb"), APP);
    let entries = vec![
        said(
            MeetingSource::Microphone,
            None,
            5,
            "Can we still ship Thursday?",
        ),
        said(MeetingSource::System, Some(&priya), 12, "Thursday works."),
        said(MeetingSource::System, None, 19, "Yeah."),
        said(
            MeetingSource::System,
            Some(&marcus),
            21,
            "I can take the migration.",
        ),
    ];
    (manifest, entries)
}

// MARK: What is saved

#[test]
fn an_old_manifest_and_transcript_round_trip_byte_for_byte() {
    let manifest = manifest();
    assert!(manifest.speakers.is_empty());
    assert_eq!(written(&manifest), OLD_MANIFEST);

    let entries = OLD_TRANSCRIPT
        .lines()
        .map(|line| serde_json::from_str::<TranscriptEntry>(line).unwrap())
        .collect::<Vec<_>>();
    assert!(entries.iter().all(|entry| entry.speaker.is_none()));
    assert_eq!(lines(&entries), OLD_TRANSCRIPT);
}

#[test]
fn speakers_are_saved_as_a_table_and_an_id_on_each_named_line() {
    let (manifest, entries) = named_call();
    let saved: serde_json::Value = serde_json::from_str(&written(&manifest)).unwrap();
    assert_eq!(
        saved["speakers"],
        serde_json::json!([
            {"id": "s1", "name": "Priya Nair", "from": "call_app"},
            {"id": "s2", "name": "Marcus Webb", "from": "call_app"},
        ])
    );
    assert_eq!(
        serde_json::to_string(&entries[1]).unwrap(),
        r#"{"source":"system","start_ms":12000,"end_ms":12900,"text":"Thursday works.","speaker":"s1"}"#
    );
    // A line Hex was not sure of is saved as it always was.
    assert_eq!(
        serde_json::to_string(&entries[2]).unwrap(),
        r#"{"source":"system","start_ms":19000,"end_ms":19900,"text":"Yeah."}"#
    );

    let read: MeetingManifest = serde_json::from_str(&written(&manifest)).unwrap();
    assert_eq!(read.speakers, manifest.speakers);
    assert_eq!(written(&read), written(&manifest));
}

#[test]
fn ids_are_minted_per_meeting_and_never_reused_within_one() {
    let mut speakers = Speakers::default();
    let ids = ["Ana", "Ben", "Cy"].map(|shown| speakers.add(name(shown), APP));
    assert_eq!(
        serde_json::to_value(&ids).unwrap(),
        serde_json::json!(["s1", "s2", "s3"])
    );

    // A table read with a gap still hands out an id nobody holds.
    let mut read: Speakers = serde_json::from_value(serde_json::json!([
        {"id": "s2", "name": "Ben", "from": "calendar"},
    ]))
    .unwrap();
    let ana = read.add(name("Ana"), NameSource::User);
    assert_eq!(serde_json::to_value(&ana).unwrap(), "s1");
    assert_eq!(read.names().collect::<Vec<_>>(), ["Ben", "Ana"]);
}

#[test]
fn a_speaker_label_that_draws_nothing_never_renders_as_bare_bold() {
    // A name read from an older or hand-edited file can be empty; a heading
    // still names the track it was heard on.
    let blank = SpeakerName(String::new());
    let label = Label::Named(&blank);
    assert_eq!(label.heading(), "Them");
    assert_eq!(
        markdown::render_turns_markdown([(label, 2_940_000, "That's not a thing anymore.")]),
        "**Them** · 49:00\nThat's not a thing anymore."
    );
    assert_eq!(Label::You.heading(), "You");
}
// MARK: Names are untrusted

#[test]
fn a_hostile_name_comes_out_clean() {
    let markup = "  Priya\n**Nair**\t`rm`\u{202E} <b>[x](http://evil)\\\u{E0041}\u{0} ";
    let hostile = format!("{markup}{}", "a".repeat(500));
    let mut speakers = Speakers::default();
    let id = speakers.add(name(&hostile), APP);
    let name = speakers.name(&id).unwrap().as_str();

    assert!(
        name.starts_with("Priya Nair rm bx(http://evil) aaa"),
        "{name}"
    );
    assert_eq!(name.chars().count(), NAME_CHARS);
    assert_eq!(name.lines().count(), 1);
    assert!(!name.contains(MARKUP) && !name.contains("  "), "{name}");
    assert!(name.chars().all(|c| !c.is_control() && !is_invisible(c)));

    // So a turn heading stays one heading, and reads back as one.
    let line = said(MeetingSource::System, Some(&id), 1, "Hello.");
    let heading = format!("**{name}** · 00:01\nHello.");
    assert_eq!(
        markdown::transcript_markdown_with(&[line], Labels::by_track(&speakers)),
        heading
    );
    assert_eq!(markdown::entries_from_markdown(&heading).len(), 1);
}

#[test]
fn a_name_keeps_what_real_names_need() {
    let mut speakers = Speakers::default();
    for shown in [
        "Sam's iPhone",
        "José Ñ. (he/him)",
        "田中 太郎",
        "kit_l@work",
        "Tom & Ana 👩‍💻",
    ] {
        let id = speakers.add(name(shown), APP);
        assert_eq!(speakers.name(&id).map(SpeakerName::as_str), Some(shown));
    }
}

#[test]
fn a_name_can_never_be_one_of_hexs_own_labels_or_nothing() {
    for shown in [
        "You",
        " you ",
        "**You**",
        "THEM",
        "Speaker",
        "notes",
        "",
        " \n\t",
        "***",
        "\u{200B}",
        "\u{200D}",
        "\u{200C}",
        "\u{FE0F}",
        "\u{200D}\u{FE0F}",
    ] {
        assert_eq!(SpeakerName::parse(shown), None, "{shown:?}");
    }
}

#[test]
fn a_table_read_from_disk_is_cleaned_like_one_built_here() {
    let speakers: Speakers = serde_json::from_value(serde_json::json!([
        {"id": "s1", "name": "Priya\n**Nair**", "from": "call_app"},
        {"id": "s1", "name": "A second s1", "from": "user"},
        {"id": "s2", "name": "You", "from": "call_app"},
        {"id": "s3", "name": "  ", "from": "calendar"},
        // Not ids Hex could have minted, an origin it does not know, and a
        // row that is not a row: each is dropped without losing the rest.
        {"id": "U024BE7LH", "name": "Ana", "from": "call_app"},
        {"id": "s04", "name": "Ben", "from": "call_app"},
        {"id": "s0", "name": "Cy", "from": "call_app"},
        {"id": "s5", "name": "Di", "from": "voiceprint"},
        "s6",
        {"id": "s7", "name": "Marcus Webb", "from": "user"},
    ]))
    .unwrap();
    assert_eq!(
        speakers.names().collect::<Vec<_>>(),
        ["Priya Nair", "Marcus Webb"]
    );
    // The dropped rows' lines fall back to the track's label.
    let orphan = said(MeetingSource::System, Some(&id(2)), 0, "Hi.");
    assert_eq!(Labels::by_track(&speakers).of(&orphan).as_str(), "Them");
}

#[test]
fn a_saved_line_whose_speaker_is_not_an_id_reads_as_unnamed() {
    let line = |speaker: &str| {
        let saved = format!(
            r#"{{"source":"system","start_ms":0,"end_ms":900,"text":"Hi.","speaker":{speaker}}}"#
        );
        serde_json::from_str::<TranscriptEntry>(&saved).unwrap()
    };
    assert_eq!(line(r#""s12""#).speaker, Some(id(12)));
    for other in [
        r#""U024BE7LH""#,
        r#""s""#,
        r#""s0""#,
        r#""s01""#,
        "7",
        "null",
        "{}",
    ] {
        assert_eq!(line(other).speaker, None, "{other}");
    }
}

#[test]
fn printing_a_table_for_a_log_never_prints_a_name() {
    let (manifest, _) = named_call();
    let printed = format!(
        "{manifest:?} {:?} {:?}",
        manifest.speakers,
        manifest.labels()
    );
    assert!(
        printed.contains("s1") && printed.contains("CallApp"),
        "{printed}"
    );
    assert!(
        !printed.contains("Priya") && !printed.contains("Marcus"),
        "{printed}"
    );
}

// MARK: What a line is called

#[test]
fn a_line_is_called_by_its_speakers_name_or_else_what_it_always_was() {
    use MeetingSource::{Microphone, System};
    let priya = name("Priya Nair");
    let cases = [
        (System, Some(&priya), Tracks::Call, "Priya Nair"),
        (System, None, Tracks::Call, "Them"),
        (Microphone, None, Tracks::Call, "You"),
        // The microphone is the local user, whatever a line claims.
        (Microphone, Some(&priya), Tracks::Call, "You"),
        // An imported file has one track.
        (System, None, Tracks::Imported, "Speaker"),
        (Microphone, None, Tracks::Imported, "Speaker"),
        (System, Some(&priya), Tracks::Imported, "Priya Nair"),
    ];
    for (source, name, tracks, label) in cases {
        let got = Label::of(source, name, tracks);
        assert_eq!(got.as_str(), label, "{source:?} {name:?} {tracks:?}");
        assert_eq!(got.to_string(), label);
        assert_eq!(got.name(), name.filter(|_| source == System));
    }
}

#[test]
fn a_speaker_the_table_does_not_know_is_called_by_the_track() {
    let (manifest, mut entries) = named_call();
    entries[1].speaker = Some(id(9));
    let labels = entries
        .iter()
        .map(|entry| manifest.labels().of(entry).as_str())
        .collect::<Vec<_>>();
    assert_eq!(labels, ["You", "Them", "Them", "Marcus Webb"]);
    // With nobody named, every label is the track's.
    let unnamed = entries
        .iter()
        .map(|entry| Labels::default().of(entry).as_str())
        .collect::<Vec<_>>();
    assert_eq!(unnamed, ["You", "Them", "Them", "Them"]);
}

#[test]
fn a_rendered_label_reads_back_to_its_track() {
    for (text, source) in [
        ("You", MeetingSource::Microphone),
        ("Them", MeetingSource::System),
        ("Speaker", MeetingSource::System),
        ("Priya Nair", MeetingSource::System),
    ] {
        assert_eq!(Label::heard_on(text), source);
    }
}

// MARK: Every reader asks the same place

#[test]
fn markdown_shows_the_name_in_the_export_a_section_and_the_folders_own_file() {
    let (manifest, entries) = named_call();
    let turns = "**You** · 00:05\nCan we still ship Thursday?\n\n\
                 **Priya Nair** · 00:12\nThursday works.\n\n\
                 **Them** · 00:19\nYeah.\n\n\
                 **Marcus Webb** · 00:21\nI can take the migration.";
    assert_eq!(transcript_markdown(&manifest, &entries), turns);
    assert!(markdown::render_document(&manifest, &entries).ends_with(&format!("{turns}\n\n")));

    let chapter = crate::meeting::Chapter {
        title: "Shipping".into(),
        summary: String::new(),
        start_ms: 0,
    };
    let section = section_markdown(
        &chapter,
        &chapter_entries(&entries, std::slice::from_ref(&chapter), 0),
        manifest.labels(),
    );
    assert_eq!(section, format!("## Shipping\n\n{turns}"));

    let labels = Labels::by_track(&manifest.speakers);
    assert_eq!(
        entries
            .iter()
            .map(|entry| markdown::folder_line(labels, entry))
            .collect::<Vec<_>>(),
        [
            "**00:05 You**  Can we still ship Thursday?",
            "**00:12 Priya Nair**  Thursday works.",
            "**00:19 Them**  Yeah.",
            "**00:21 Marcus Webb**  I can take the migration.",
        ]
    );
}

#[test]
fn exported_markdown_parses_back_into_turns_whoever_is_named() {
    let (manifest, entries) = named_call();
    let parsed = markdown::entries_from_markdown(&markdown::render_document(&manifest, &entries));
    let turn =
        |source, start_ms, end_ms, text: &str| TranscriptEntry::new(source, start_ms, end_ms, text);
    assert_eq!(
        parsed,
        [
            turn(
                MeetingSource::Microphone,
                5_000,
                12_000,
                "Can we still ship Thursday?"
            ),
            turn(MeetingSource::System, 12_000, 19_000, "Thursday works."),
            turn(MeetingSource::System, 19_000, 21_000, "Yeah."),
            turn(
                MeetingSource::System,
                21_000,
                23_000,
                "I can take the migration."
            ),
        ]
    );
    // An imported meeting's one track reads back too.
    let imported = "**Speaker** · 00:01\nHi.\n\n**Speaker** · 00:04\nHello.\n";
    assert_eq!(markdown::entries_from_markdown(imported).len(), 2);
}

#[test]
fn the_notes_prompt_gives_each_line_its_speaker() {
    let (manifest, entries) = named_call();
    let prompt_under = |labels: Labels<'_>| {
        let mut prompt = String::new();
        notes::summarize_with_calendar(
            &entries,
            labels,
            None,
            &[],
            12_000,
            Instant::now() + Duration::from_secs(60),
            |_, text, _: Duration| {
                prompt = text.to_owned();
                Ok(GeneratedNotes {
                    title: "Launch".into(),
                    summary: "They met.".into(),
                    ..Default::default()
                })
            },
        )
        .unwrap();
        prompt
    };
    assert_eq!(
        prompt_under(Labels::by_track(&manifest.speakers)),
        "Meeting transcript:\n\n\
         [00:05] You: Can we still ship Thursday?\n\
         [00:12] Priya Nair: Thursday works.\n\
         [00:19] Them: Yeah.\n\
         [00:21] Marcus Webb: I can take the migration."
    );
    // A table that knows nobody: every remote line is Them again.
    assert_eq!(
        prompt_under(Labels::default()),
        "Meeting transcript:\n\n\
         [00:05] You: Can we still ship Thursday?\n\
         [00:12] Them: Thursday works.\n\
         [00:19] Them: Yeah.\n\
         [00:21] Them: I can take the migration."
    );
}

#[test]
fn agents_and_the_cli_read_the_name_in_transcripts_search_and_the_list() {
    const NOW: u64 = 1_790_100_000_000;
    let (manifest, entries) = named_call();
    let root = std::env::temp_dir().join(format!("hex-speaker-names-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let folder = root.join(&manifest.id);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("manifest.json"), written(&manifest)).unwrap();
    fs::write(folder.join("transcript.ndjson"), lines(&entries)).unwrap();
    fs::write(folder.join("transcript.md"), "").unwrap();
    let library = Library::new(&root);

    let shown = library
        .markdown(&manifest.id, OffsetRange::default(), NOW)
        .unwrap();
    assert!(
        shown.contains("**Priya Nair** · 00:12\nThursday works."),
        "{shown}"
    );

    let query = TranscriptQuery {
        meeting_id: manifest.id.clone(),
        start: None,
        end: None,
        speaker: None,
        max_chars: 20_000,
        cursor: None,
    };
    let transcript = library.transcript(&query, NOW).unwrap();
    for line in [
        "] You: Can we still ship Thursday?",
        "] Priya Nair: Thursday works.",
        "] Them: Yeah.",
        "] Marcus Webb: I can take the migration.",
    ] {
        assert!(transcript.contains(line), "{line}\n{transcript}");
    }

    let query = SearchQuery {
        query: "migration".into(),
        since: None,
        until: None,
        meeting_id: None,
        limit: 10,
        fuzzy: false,
        include_in_progress: true,
        vocabulary: Vec::new(),
        tag: None,
    };
    let found = library.search(&query, NOW).unwrap();
    assert!(found.contains("· Marcus Webb ·"), "{found}");
    assert!(found.contains("before (Them 00:19):"), "{found}");

    let query = ListQuery {
        since: None,
        until: None,
        query: None,
        limit: 20,
        include_in_progress: true,
        tag: None,
    };
    let listed = library.list(&query, NOW).unwrap();
    assert!(
        listed.contains("participants: You, Them, Priya Nair, Marcus Webb (Zoom)"),
        "{listed}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn speaker_name_rejects_anonymous_voice_cluster_spoofing() {
    for spoof in [
        "Speaker 1",
        "speaker 2",
        "SPEAKER 12",
        "  speaker   99 ",
        "Speaker\t0",
    ] {
        assert_eq!(SpeakerName::parse(spoof), None, "must reject {spoof:?}");
    }
    for allowed in ["Speaker Two", "Speaker A", "Keynote Speaker", "Speaker 1A"] {
        assert!(
            SpeakerName::parse(allowed).is_some(),
            "must keep {allowed:?}"
        );
    }
}

#[test]
fn voice_cluster_speakers_round_trip_in_json_and_render_across_calls_and_imports() {
    let mut call = manifest();
    let s1 = call
        .speakers
        .add_voice(VoiceCluster::numbered(1).expect("nonzero"));
    let s2 = call
        .speakers
        .add_voice(VoiceCluster::numbered(2).expect("nonzero"));
    call.diarizer_version = Some(super::diarize::DIARIZER_VERSION);

    let saved_json = written(&call);
    let parsed_val: serde_json::Value = serde_json::from_str(&saved_json).unwrap();
    assert_eq!(
        parsed_val["diarizer_version"],
        serde_json::json!(super::diarize::DIARIZER_VERSION)
    );
    assert_eq!(
        parsed_val["speakers"],
        serde_json::json!([
            {"id": "s1", "name": "Speaker 1", "voice": 1, "from": "voice"},
            {"id": "s2", "name": "Speaker 2", "voice": 2, "from": "voice"},
        ])
    );

    let reloaded: MeetingManifest = serde_json::from_str(&saved_json).unwrap();
    assert_eq!(reloaded.speakers, call.speakers);
    assert_eq!(
        reloaded.diarizer_version,
        Some(super::diarize::DIARIZER_VERSION)
    );

    let entries = [
        said(MeetingSource::Microphone, None, 1, "Morning everyone."),
        said(MeetingSource::System, Some(&s1), 3, "Ready on my end."),
        said(MeetingSource::System, None, 6, "Mm-hm."),
        said(MeetingSource::System, Some(&s2), 8, "Same here."),
    ];
    let call_labels: Vec<&str> = entries
        .iter()
        .map(|e| reloaded.labels().of(e).as_str())
        .collect();
    assert_eq!(call_labels, ["You", "Speaker 1", "Them", "Speaker 2"]);

    let mut imported = reloaded.clone();
    imported.imported = true;
    let import_labels: Vec<&str> = entries
        .iter()
        .map(|e| imported.labels().of(e).as_str())
        .collect();
    assert_eq!(
        import_labels,
        ["Speaker", "Speaker 1", "Speaker", "Speaker 2"]
    );

    // Tampered voice rows with arbitrary non-matching names are dropped safely.
    let tampered: Speakers = serde_json::from_value(serde_json::json!([
        {"id": "s1", "name": "You", "voice": 1, "from": "voice"},
        {"id": "s2", "name": "Alice", "voice": 2, "from": "voice"},
        {"id": "s3", "name": "Speaker 3", "voice": 3, "from": "voice"},
    ]))
    .unwrap();
    assert_eq!(tampered.0.len(), 1);
    assert_eq!(tampered.0[0].id, id(3));
    assert_eq!(tampered.display(&id(3)), Some("Speaker 3"));
}
