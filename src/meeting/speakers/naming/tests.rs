use std::fs;

use super::*;
use crate::meeting::Labels;
use crate::meeting::speakers::SpeakerName;
use crate::meeting::speakers::calibrate::Timing;
use crate::meeting::speakers::evidence::{Participant, ParticipantKey};

/// How often the reader looks.
const POLL: u64 = 500;

fn key(number: u32) -> ParticipantKey {
    ParticipantKey::numbered(number)
}

fn person(number: u32, name: &str, is_local: bool) -> Evidence {
    Evidence::Participant(Participant {
        key: key(number),
        name: SpeakerName::parse(name),
        is_local,
        at_ms: 0,
    })
}

/// Carol, who is recording, in a huddle with Alice and Bob.
const CAROL: u32 = 1;
const ALICE: u32 = 2;
const BOB: u32 = 3;

fn huddle() -> Vec<Evidence> {
    vec![
        person(CAROL, "Carol", true),
        person(ALICE, "Alice", false),
        person(BOB, "Bob", false),
    ]
}

/// The huddle, with a look every half second until `end_ms`: each look
/// shows whoever `marked` says the app marked at that moment.
pub(super) fn looks(end_ms: u64, marked: impl Fn(u64) -> Option<u32>) -> Vec<Evidence> {
    let mut evidence = huddle();
    evidence.extend((0..=end_ms / POLL).map(|look| Evidence::Floor {
        at_ms: look * POLL,
        holder: marked(look * POLL).map(key),
        local_speaking: false,
        took_ms: 0,
    }));
    evidence
}

fn line(source: MeetingSource, start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
    TranscriptEntry::new(source, start_ms, end_ms, text)
}

fn them(start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
    line(MeetingSource::System, start_ms, end_ms, text)
}

fn you(start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
    line(MeetingSource::Microphone, start_ms, end_ms, text)
}

fn labels(named: &Named) -> Vec<&str> {
    let labels = Labels::by_track(&named.speakers);
    named
        .entries
        .iter()
        .map(|entry| labels.of(entry).as_str())
        .collect()
}

fn called<'a>(speakers: &'a Speakers, entries: &[TranscriptEntry]) -> Vec<&'a str> {
    let labels = Labels::by_track(speakers);
    entries
        .iter()
        .map(|entry| labels.of(entry).as_str())
        .collect()
}

fn table(speakers: &Speakers) -> serde_json::Value {
    serde_json::to_value(speakers).unwrap()
}

pub(super) fn folder(name: &str) -> std::path::PathBuf {
    let folder =
        std::env::temp_dir().join(format!("hex-speaker-naming-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// Alice talks from 1.5 s to 5 s as the app shows it, and Bob from 7.5 s
/// to 10 s.
fn two_turns() -> Vec<Evidence> {
    looks(11_000, |at_ms| match at_ms {
        1_500..=5_000 => Some(ALICE),
        7_500..=10_000 => Some(BOB),
        _ => None,
    })
}

fn two_turns_heard() -> Vec<TranscriptEntry> {
    vec![
        them(
            1_200,
            3_800,
            "Thursday works if the migration lands tomorrow.",
        ),
        you(4_600, 6_000, "Who can take it?"),
        them(7_200, 8_800, "I can take the migration."),
    ]
}

#[test]
fn a_call_is_named_from_its_first_remote_line_on_the_assumed_timing() {
    // The user has said one thing and their tile has not lit at all: far
    // too little to judge the call by.
    let (named, summary) = derive(&two_turns_heard(), &two_turns());
    assert_eq!(summary.calibration, Calibration::Unproven);
    assert_eq!(summary.calibration.timing(), Some(Timing::default()));
    assert_eq!(labels(&named), ["Alice", "You", "Bob"]);
    assert_eq!(
        table(&named.speakers),
        serde_json::json!([
            {"id": "s1", "name": "Alice", "key": "p2", "from": "call_app"},
            {"id": "s2", "name": "Bob", "key": "p3", "from": "call_app"},
        ])
    );
    assert_eq!(
        (summary.remote_lines, summary.named_lines, summary.speakers),
        (2, 2, 2)
    );
    assert_eq!(summary.held_floor, 2);

    // And from the very first line, with nothing after it yet.
    let (first, _) = derive(&two_turns_heard()[..1], &two_turns());
    assert_eq!(labels(&first), ["Alice"]);
    // Nothing but the speaker changes on a line.
    let unnamed = named.entries.into_iter().map(|entry| TranscriptEntry {
        speaker: None,
        ..entry
    });
    assert_eq!(unnamed.collect::<Vec<_>>(), two_turns_heard());
}

/// Six rounds of ten seconds: the user talks for four seconds, and Alice
/// answers from 7 s to 8.5 s, which the app shows a second late. The user's
/// own tile is lit for `own` of each round.
fn rounds(own: std::ops::RangeInclusive<u64>) -> (Vec<TranscriptEntry>, Vec<Evidence>) {
    let entries = (0..6)
        .flat_map(|round| {
            let start = round * 10_000;
            [
                you(start, start + 4_000, "Here is where we are."),
                them(start + 7_100, start + 8_400, "Sounds right."),
            ]
        })
        .collect();
    let evidence = looks(60_000, |at_ms| match at_ms % 10_000 {
        within if own.contains(&within) => Some(CAROL),
        8_000..=9_500 => Some(ALICE),
        _ => None,
    });
    (entries, evidence)
}

#[test]
fn once_the_users_own_tile_has_lit_enough_the_call_is_judged_by_it() {
    // It follows the microphone: on a second after the user starts, off a
    // second after they stop.
    let (entries, evidence) = rounds(1_000..=5_000);
    let (named, summary) = derive(&entries, &evidence);
    assert_eq!(
        summary.calibration,
        Calibration::Healthy(Timing {
            onset_lag_ms: 1_000,
            release_tail_ms: 1_000,
        })
    );
    assert_eq!((summary.remote_lines, summary.named_lines), (6, 6));
    assert!(
        labels(&named)
            .chunks(2)
            .all(|round| round == ["You", "Alice"])
    );

    // It lights in the user's silences instead: the reader is not reading
    // this call, and nothing it saw is believed.
    let (entries, evidence) = rounds(6_500..=7_500);
    let (named, summary) = derive(&entries, &evidence);
    assert_eq!(summary.calibration, Calibration::Unhealthy);
    assert_eq!((summary.remote_lines, summary.named_lines), (6, 0));
    assert_eq!((summary.unhealthy, summary.speakers), (6, 0));
    assert!(named.speakers.is_empty());
    assert!(
        labels(&named)
            .chunks(2)
            .all(|round| round == ["You", "Them"])
    );
}

#[test]
fn a_line_said_across_a_change_of_floor_stays_them() {
    // The floor passes from Alice to Bob at 5 s with nobody pausing.
    let evidence = looks(10_000, |at_ms| match at_ms {
        1_000..=5_000 => Some(ALICE),
        5_500..=9_000 => Some(BOB),
        _ => None,
    });
    let entries = [
        them(1_500, 3_500, "So that is the plan for this week."),
        them(
            3_600,
            6_400,
            "Unless anyone objects, sorry, go ahead, yes I do.",
        ),
        them(6_500, 8_000, "It will not fit in a week."),
    ];
    let (named, summary) = derive(&entries, &evidence);
    assert_eq!(labels(&named), ["Alice", "Them", "Bob"]);
    assert!(summary.floor_changed > 0);
}

#[test]
fn a_meeting_with_nothing_seen_names_nobody() {
    let entries = two_turns_heard();
    // No evidence at all, and a roster with no look at the floor.
    for evidence in [Vec::new(), huddle()] {
        let (named, summary) = derive(&entries, &evidence);
        assert_eq!(named.entries, entries);
        assert!(named.speakers.is_empty());
        assert_eq!(summary.named_lines, 0);
    }
}

#[test]
fn the_words_of_a_line_share_its_time_by_their_length() {
    let spans = |line: &TranscriptEntry| {
        let words = words(line).into_iter();
        words
            .map(|word| (word.start_ms(), word.end_ms()))
            .collect::<Vec<_>>()
    };
    // "I" and "see" with the space each is said with: two parts and four.
    assert_eq!(
        spans(&them(1_000, 1_600, "I see")),
        [(1_000, 1_200), (1_200, 1_600)]
    );
    // The words fill the line, in order, with nothing between them.
    let long = them(
        2_000,
        9_000,
        "Thursday works if the migration lands tomorrow.",
    );
    let words = spans(&long);
    assert_eq!(words.len(), 7);
    assert_eq!((words[0].0, words[6].1), (2_000, 9_000));
    assert!(words.windows(2).all(|pair| pair[0].1 == pair[1].0));
    // A line with no words, or no length, still occupies its moment.
    assert_eq!(spans(&them(500, 900, "  ")), [(500, 900)]);
    assert_eq!(spans(&them(500, 500, "Yes.")), [(500, 500)]);
    assert_eq!(spans(&them(900, 500, "Yes.")), [(900, 900)]);
}

#[test]
fn microphone_lines_that_run_on_are_one_stretch_of_talking() {
    let lines = [
        you(1_000, 2_000, "One."),
        you(2_250, 3_000, "Two."),
        you(3_300, 4_000, "Three."),
        // Out of order, and inside what was already heard.
        you(1_500, 1_800, "Aside."),
    ];
    let stretches = speech(lines.iter())
        .into_iter()
        .map(|stretch| (stretch.start_ms(), stretch.end_ms()))
        .collect::<Vec<_>>();
    assert_eq!(stretches, [(1_000, 3_000), (3_300, 4_000)]);
    assert!(speech([].iter()).is_empty());
}

#[test]
fn nothing_is_named_with_the_lab_off_or_without_evidence() {
    let folder = folder("gate");
    let entries = two_turns_heard();
    let mut known = Speakers::default();

    // The lab on, and a meeting with no evidence: an imported file, a call
    // in an app Hex cannot read, a meeting from before the lab.
    let (named, summary) = named(&folder, entries.clone(), &mut known, true);
    assert_eq!((named.entries, summary), (entries.clone(), None));
    assert!(named.speakers.is_empty() && known.is_empty());

    // Evidence, and the lab off: it is not even read.
    evidence::append(&folder, &two_turns()).unwrap();
    let (named, summary) = super::named(&folder, entries.clone(), &mut known, false);
    assert_eq!((named.entries, summary), (entries.clone(), None));
    assert!(named.speakers.is_empty() && known.is_empty());

    // Both: named.
    let (named, summary) = super::named(&folder, entries, &mut known, true);
    assert_eq!(labels(&named), ["Alice", "You", "Bob"]);
    assert_eq!(summary.unwrap().named_lines, 2);
    assert_eq!(known, named.speakers);
    fs::remove_dir_all(folder).unwrap();
}

pub(super) fn manifest(id: &str) -> MeetingManifest {
    let track = |file: &str| {
        serde_json::json!({
            "file": file, "sample_rate": 16_000, "first_pts_us": null, "last_pts_us": null,
            "first_arrival_us": null, "samples": 0, "dropped_packets": 0,
        })
    };
    serde_json::from_value(serde_json::json!({
        "schema_version": 1, "id": id, "title": "Slack huddle", "status": "transcribing",
        "created_at_ms": 0, "ended_at_ms": null, "duration_ms": null,
        "system": track("system.wav"), "microphone": track("microphone.wav"), "error": null,
    }))
    .unwrap()
}

#[test]
fn the_final_transcript_and_the_manifests_table_are_named_together() {
    let folder = folder("final");
    evidence::append(&folder, &two_turns()).unwrap();
    let mut manifest = manifest("final");

    let entries = name_transcript_when(&folder, &mut manifest, two_turns_heard(), true);
    assert_eq!(
        called(&manifest.speakers, &entries),
        ["Alice", "You", "Bob"]
    );
    assert_eq!(
        table(&manifest.speakers),
        serde_json::json!([
            {"id": "s1", "name": "Alice", "key": "p2", "from": "call_app"},
            {"id": "s2", "name": "Bob", "key": "p3", "from": "call_app"},
        ])
    );
    // Both are what gets saved: a line's speaker is an id in that table.
    let saved = serde_json::to_string(&entries[0]).unwrap();
    assert!(saved.ends_with(r#""speaker":"s1"}"#), "{saved}");

    // The lab turned off before the final pass: the table the recording
    // saved goes, with the names.
    let entries = name_transcript_when(&folder, &mut manifest, two_turns_heard(), false);
    assert_eq!(entries, two_turns_heard());
    assert!(manifest.speakers.is_empty());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_final_pass_keeps_the_ids_the_recording_saved() {
    let folder = folder("final-ids");
    evidence::append(&folder, &two_turns()).unwrap();
    // While recording, only Bob's line had been named when the table was
    // last saved, so Bob is s1 in the manifest.
    let mut live = LiveNames::handing_to(LiveTable::default());
    let recorded = live.name_when(&folder, two_turns_heard()[2..].to_vec(), true);
    let mut manifest = manifest("final-ids");
    manifest.speakers = live.table.take().unwrap();
    assert_eq!(called(&manifest.speakers, &recorded), ["Bob"]);
    let bob = recorded[0].speaker.clone();

    // The final pass names Alice first, and Bob is still s1: the in-call
    // lines read against the final table, or the final lines against the
    // table the recording saved, never show the other's name.
    let saved = manifest.speakers.clone();
    let entries = name_transcript_when(&folder, &mut manifest, two_turns_heard(), true);
    assert_eq!(
        called(&manifest.speakers, &entries),
        ["Alice", "You", "Bob"]
    );
    assert_eq!(entries[2].speaker, bob);
    assert_eq!(called(&manifest.speakers, &recorded), ["Bob"]);
    assert_eq!(called(&saved, &entries), ["Them", "You", "Bob"]);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_in_call_transcript_is_named_as_it_grows_and_its_table_handed_on_when_it_changes() {
    let folder = folder("live");
    let table = LiveTable::default();
    let mut live = LiveNames::handing_to(table.clone());
    let heard = two_turns_heard();

    // Before the reader has saved anything: nothing named, nothing to save.
    assert_eq!(
        live.name_when(&folder, heard[..1].to_vec(), true),
        heard[..1]
    );
    assert!(table.take().is_none());

    // The reader has seen Alice's turn, and her line is settled.
    let seen = two_turns();
    let so_far = seen
        .iter()
        .filter(|line| !matches!(line, Evidence::Floor { at_ms, .. } if *at_ms > 5_500))
        .cloned()
        .collect::<Vec<_>>();
    evidence::append(&folder, &so_far).unwrap();
    let first = live.name_when(&folder, heard[..1].to_vec(), true);
    let saved = table.take().unwrap();
    assert_eq!(called(&saved, &first), ["Alice"]);

    // The user's line adds nobody: the table is the same and is not handed
    // on again.
    let second = live.name_when(&folder, heard[..2].to_vec(), true);
    assert_eq!(called(&saved, &second), ["Alice", "You"]);
    assert!(table.take().is_none());

    // Bob's turn: a new table, in which Alice is who she was.
    evidence::append(&folder, &seen[so_far.len()..]).unwrap();
    let third = live.name_when(&folder, heard.clone(), true);
    let grown = table.take().unwrap();
    assert_eq!(called(&grown, &third), ["Alice", "You", "Bob"]);
    assert_eq!(called(&saved, &third), ["Alice", "You", "Them"]);
    assert_eq!(third[0].speaker, first[0].speaker);

    // Only the latest table waits for the recorder.
    table.put(saved);
    table.put(grown.clone());
    assert_eq!(table.take(), Some(grown));
    assert!(table.take().is_none());

    // The lab turned off while recording: the next transcript is unnamed
    // and an empty table goes to the manifest.
    assert_eq!(live.name_when(&folder, heard.clone(), false), heard);
    assert_eq!(table.take(), Some(Speakers::default()));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn simultaneous_local_speech_keeps_calibration_healthy_and_names_the_sole_remote_speaker() {
    // Six rounds where Carol (local) talks for 4 s while Alice backchannels
    // inside her turn, plus a seventh round where Alice and Bob both talk over
    // Carol (which must stay Them).
    let mut entries = Vec::new();
    for round in 0..6 {
        let start = round * 10_000;
        entries.push(you(start, start + 4_000, "Walking through the rollout."));
        entries.push(them(start + 1_600, start + 2_400, "Yeah, makes sense."));
    }
    entries.push(you(60_000, 64_000, "Any other questions?"));
    entries.push(them(61_600, 62_400, "Wait, what about caching?"));

    let mut evidence = huddle();
    for look in 0..=66_000 / POLL {
        let at_ms = look * POLL;
        let round = at_ms / 10_000;
        let within = at_ms % 10_000;
        let local_speaking = (500..=5_000).contains(&within);
        let alice = (2_000..=3_500).contains(&within);
        let bob = round == 6 && (2_000..=3_500).contains(&within);
        let holder = match (alice, bob, local_speaking) {
            (true, false, _) => Some(key(ALICE)),
            (false, true, _) => Some(key(BOB)),
            (false, false, true) => Some(key(CAROL)),
            _ => None,
        };
        evidence.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking,
            took_ms: 0,
        });
    }

    let (named, summary) = derive(&entries, &evidence);
    assert_eq!(
        summary.calibration,
        Calibration::Healthy(Timing {
            onset_lag_ms: 500,
            release_tail_ms: 1_000,
        })
    );
    assert_eq!((summary.remote_lines, summary.named_lines), (7, 6));
    let mut expected: Vec<&str> = (0..6).flat_map(|_| ["You", "Alice"]).collect();
    expected.extend(["You", "Them"]);
    assert_eq!(labels(&named), expected);
}

#[test]
fn bug1_live_settled_hysteresis_eliminates_in_flight_mic_flaps_and_requires_sustained_drop() {
    let folder = folder("live-hysteresis");
    let table = LiveTable::default();
    let mut live = LiveNames::handing_to(table.clone());

    // Simulate 80 live rounds where AX polls run ahead of microphone chunk flushes
    // (causing >74 raw stateless Unhealthy blips without settled-turn hysteresis).
    evidence::append(&folder, &huddle()).unwrap();
    let mut entries = Vec::new();
    let mut wipeouts = 0usize;

    for round in 0..80_u64 {
        let base = round * 12_000;
        let mut batch = Vec::with_capacity(24);
        // Remote speaker Alice speaks at base + 1_000..2_800, Carol (local) speaks
        // at base + 4_000..11_500 (7.5 s turn).
        for step in 0..24 {
            let at_ms = base + step * POLL;
            let holder = if (1_500..=3_000).contains(&(step * POLL)) {
                Some(key(ALICE))
            } else if (4_500..=11_500).contains(&(step * POLL)) {
                Some(key(CAROL))
            } else {
                None
            };
            batch.push(Evidence::Floor {
                at_ms,
                holder,
                local_speaking: holder == Some(key(CAROL)),
                took_ms: 4,
            });
        }
        evidence::append(&folder, &batch).unwrap();

        // System entry arrives BEFORE the local microphone chunk flushes!
        entries.push(them(base + 1_200, base + 2_600, "Remote status update."));
        let mid_refresh = live.name_when(&folder, entries.clone(), true);
        let latest_speakers = table.take().unwrap_or_else(|| live.handed.clone());
        let remote_named = called(&latest_speakers, &mid_refresh)
            .into_iter()
            .filter(|&lbl| lbl == "Alice")
            .count();
        if remote_named != (round as usize + 1) {
            wipeouts += 1;
        }

        // Microphone chunk flushes slightly later.
        entries.push(you(base + 4_000, base + 11_000, "Local walkthrough."));
    }
    assert_eq!(
        wipeouts, 0,
        "live speaker names must never flap to Them on mic lag"
    );

    // Unit-check the hysteresis state machine directly: transient 60..80% dips keep
    // last_healthy; >= 3 consecutive <60% passes transition to Unhealthy; >=80% recovers.
    let mut hyst = super::CalibrationHysteresis::default();
    let t = Timing {
        onset_lag_ms: 500,
        release_tail_ms: 1_200,
    };
    assert_eq!(
        hyst.stabilize(super::CalibrationReading {
            calibration: Calibration::Healthy(t),
            settled_ratio: Some((9_000, 10_000)),
        }),
        Calibration::Healthy(t)
    );
    // Transient dip at 65% (between 60% and 80%): holds Healthy(t).
    assert_eq!(
        hyst.stabilize(super::CalibrationReading {
            calibration: Calibration::Unhealthy,
            settled_ratio: Some((6_500, 10_000)),
        }),
        Calibration::Healthy(t)
    );
    // Severe drop (<60%): passes 1 and 2 hold Healthy(t), pass 3 transitions to Unhealthy.
    for pass in 1..=2 {
        assert_eq!(
            hyst.stabilize(super::CalibrationReading {
                calibration: Calibration::Unhealthy,
                settled_ratio: Some((5_000, 10_000)),
            }),
            Calibration::Healthy(t),
            "pass {pass}"
        );
    }
    assert_eq!(
        hyst.stabilize(super::CalibrationReading {
            calibration: Calibration::Unhealthy,
            settled_ratio: Some((5_000, 10_000)),
        }),
        Calibration::Unhealthy
    );
    // Re-enters Healthy once >=80% returns:
    assert_eq!(
        hyst.stabilize(super::CalibrationReading {
            calibration: Calibration::Healthy(t),
            settled_ratio: Some((8_500, 10_000)),
        }),
        Calibration::Healthy(t)
    );

    fs::remove_dir_all(folder).unwrap();
}

fn encode_proto_bytes(tag: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(tag);
    let mut len = payload.len();
    while len >= 0x80 {
        out.push((len as u8) | 0x80);
        len >>= 7;
    }
    out.push(len as u8);
    out.extend_from_slice(payload);
}

/// Writes a tiny valid ONNX v6 (opset 11) model computing `ReduceMean(Abs(x), axes=[1], keepdims=0)`
/// over `[1, 200, 80] -> [1, 80]` so unit tests exercise `CampPlus` + `VoiceBank` end-to-end.
pub(super) fn write_synthetic_embedder_onnx(path: &std::path::Path) {
    let tensor_float_type = {
        let mut tensor = Vec::new();
        tensor.extend_from_slice(&[0x08, 0x01]); // elem_type = FLOAT (1)
        let mut tp = Vec::new();
        encode_proto_bytes(0x0a, &tensor, &mut tp);
        tp
    };
    let value_info = |name: &[u8]| {
        let mut vi = Vec::new();
        encode_proto_bytes(0x0a, name, &mut vi);
        encode_proto_bytes(0x12, &tensor_float_type, &mut vi);
        vi
    };
    let abs_node = {
        let mut n = Vec::new();
        encode_proto_bytes(0x0a, b"x", &mut n);
        encode_proto_bytes(0x12, b"a", &mut n);
        encode_proto_bytes(0x22, b"Abs", &mut n);
        n
    };
    let reduce_node = {
        let mut axes_attr = Vec::new();
        encode_proto_bytes(0x0a, b"axes", &mut axes_attr);
        axes_attr.extend_from_slice(&[0x40, 0x01, 0xa0, 0x01, 0x07]); // ints=[1], type=INTS(7)
        let mut keep_attr = Vec::new();
        encode_proto_bytes(0x0a, b"keepdims", &mut keep_attr);
        keep_attr.extend_from_slice(&[0x18, 0x00, 0xa0, 0x01, 0x02]); // i=0, type=INT(2)
        let mut n = Vec::new();
        encode_proto_bytes(0x0a, b"a", &mut n);
        encode_proto_bytes(0x12, b"y", &mut n);
        encode_proto_bytes(0x22, b"ReduceMean", &mut n);
        encode_proto_bytes(0x2a, &axes_attr, &mut n);
        encode_proto_bytes(0x2a, &keep_attr, &mut n);
        n
    };
    let mut graph = Vec::new();
    encode_proto_bytes(0x0a, &abs_node, &mut graph);
    encode_proto_bytes(0x0a, &reduce_node, &mut graph);
    encode_proto_bytes(0x12, b"synth_embedder", &mut graph);
    encode_proto_bytes(0x5a, &value_info(b"x"), &mut graph);
    encode_proto_bytes(0x62, &value_info(b"y"), &mut graph);

    let mut model = vec![0x08, 0x06]; // ir_version = 6
    encode_proto_bytes(0x3a, &graph, &mut model);
    encode_proto_bytes(0x42, &[0x10, 11], &mut model); // opset_import v11
    fs::write(path, model).unwrap();
}

/// Writes `system.wav` (16 kHz mono float32) where each `(start_ms, end_ms, who)`
/// span carries a distinct frequency-modulated harmonic voice signature.
fn write_synthetic_system_wav(path: &std::path::Path, total_ms: u64, spans: &[(u64, u64, u32)]) {
    let total_samples = (total_ms as usize) * 16;
    let mut pcm = vec![0.0_f32; total_samples];
    for &(start_ms, end_ms, who) in spans {
        let s_idx = (start_ms as usize * 16).min(total_samples);
        let e_idx = (end_ms as usize * 16).min(total_samples);
        let (center_hz, swing_hz, mod_hz) = if who == ALICE {
            (230.0_f32, 75.0_f32, 5.5_f32)
        } else {
            (2_300.0_f32, 550.0_f32, 6.5_f32)
        };
        let mut phase = 0.0_f32;
        for (k, slot) in pcm[s_idx..e_idx].iter_mut().enumerate() {
            let t = k as f32 / 16_000.0;
            let inst_hz = center_hz + swing_hz * (2.0 * std::f32::consts::PI * mod_hz * t).sin();
            phase += 2.0 * std::f32::consts::PI * inst_hz / 16_000.0;
            *slot = 0.25 * phase.sin() + 0.10 * (2.0 * phase).sin();
        }
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in pcm {
        writer.write_sample(sample).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn muted_user_with_forty_mic_turns_stays_unproven_and_names_remote_speakers_via_floor_and_voiceprints()
 {
    let folder = folder("muted-user-voiceprints");
    let onnx_path = folder.join("synth_campplus.onnx");
    write_synthetic_embedder_onnx(&onnx_path);

    // 10 remote turns: 4 floor-marked solo turns each for Alice and Bob, plus
    // 1 unlit zero-ring turn each (rounds 8 and 9) that only voiceprints can name.
    let remote_turns: Vec<(u64, u64, u32, bool)> = (0..10_u64)
        .map(|idx| {
            let base = idx * 6_000 + 1_000;
            let who = if idx % 2 == 0 { ALICE } else { BOB };
            let floor_lit = idx < 8;
            let dur = if floor_lit { 2_400 } else { 1_300 };
            (base, base + dur, who, floor_lit)
        })
        .collect();

    let wav_spans: Vec<(u64, u64, u32)> = remote_turns
        .iter()
        .map(|&(s, e, who, _)| (s, e, who))
        .collect();
    let end_ms = 260_000_u64;
    write_synthetic_system_wav(&folder.join("system.wav"), end_ms, &wav_spans);

    let mut entries: Vec<TranscriptEntry> = remote_turns
        .iter()
        .map(|&(s, e, _, _)| them(s, e, "Status update on the release branch."))
        .collect();
    // Muted user speaks 40 turns >= 2 s into the Mac microphone (e.g. dictating),
    // while local_floor stays completely empty because the user is muted in Slack.
    for turn in 0..40_u64 {
        let s = 65_000 + turn * 4_500;
        entries.push(you(s, s + 2_500, "Dictated note while muted in huddle."));
    }
    entries.sort_by_key(|e| (e.start_ms, e.end_ms));

    let evidence = looks(end_ms, |at_ms| {
        remote_turns.iter().find_map(|&(s, e, who, floor_lit)| {
            (floor_lit && at_ms >= s + 500 && at_ms <= e + 1_000).then_some(who)
        })
    });
    assert!(local_floor(&evidence).is_empty());

    // Phase 1 (floor only): stays Unproven and names the 8 floor-marked remote turns.
    let (p1_named, p1_summary) = derive(&entries, &evidence);
    assert_eq!(p1_summary.calibration, Calibration::Unproven);
    assert_eq!((p1_summary.remote_lines, p1_summary.named_lines), (10, 8));
    for (entry, &(_, _, who, floor_lit)) in p1_named
        .entries
        .iter()
        .filter(|e| e.source == MeetingSource::System)
        .zip(&remote_turns)
    {
        let got = Labels::by_track(&p1_named.speakers).of(entry).as_str();
        let expected = match (floor_lit, who) {
            (true, ALICE) => "Alice",
            (true, BOB) => "Bob",
            (false, _) => "Them",
            _ => unreachable!(),
        };
        assert_eq!(got, expected);
    }

    // Full pipeline (floor + voiceprints), both final and live hysteresis passes:
    let mut cache = super::SessionVoiceCache::default();
    let (full_named, full_summary) = super::derive_with_voice(
        Some((&folder, &onnx_path)),
        &entries,
        &[],
        &evidence,
        &mut cache,
        None,
    );
    assert_eq!(full_summary.calibration, Calibration::Unproven);
    assert_eq!(
        (full_summary.remote_lines, full_summary.named_lines),
        (10, 10)
    );

    let mut live_hyst = super::CalibrationHysteresis::default();
    let (live_named, live_summary) = super::derive_with_voice(
        Some((&folder, &onnx_path)),
        &entries,
        &[],
        &evidence,
        &mut cache,
        Some(&mut live_hyst),
    );
    assert_eq!(live_summary.calibration, Calibration::Unproven);
    assert_eq!(
        (live_summary.remote_lines, live_summary.named_lines),
        (10, 10)
    );

    for pass_named in [&full_named, &live_named] {
        let remote_labels: Vec<&str> = pass_named
            .entries
            .iter()
            .filter(|e| e.source == MeetingSource::System)
            .map(|e| Labels::by_track(&pass_named.speakers).of(e).as_str())
            .collect();
        let expected: Vec<&str> = remote_turns
            .iter()
            .map(|&(_, _, who, _)| if who == ALICE { "Alice" } else { "Bob" })
            .collect();
        assert_eq!(remote_labels, expected);
    }

    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn wrong_local_tile_lit_only_during_user_silence_triggers_unhealthy_with_zero_names() {
    let folder = folder("wrong-tile-unhealthy");
    let onnx_path = folder.join("synth_campplus.onnx");
    write_synthetic_embedder_onnx(&onnx_path);

    let remote_turns: Vec<(u64, u64, u32)> = (0..6_u64)
        .map(|idx| {
            let s = idx * 6_000 + 1_000;
            let who = if idx % 2 == 0 { ALICE } else { BOB };
            (s, s + 2_400, who)
        })
        .collect();
    let end_ms = 140_000_u64;
    write_synthetic_system_wav(&folder.join("system.wav"), end_ms, &remote_turns);

    let mut entries: Vec<TranscriptEntry> = remote_turns
        .iter()
        .map(|&(s, e, _)| them(s, e, "Remote speaker turn."))
        .collect();
    // User speaks 6 turns >= 2 s at 50_000, 62_000, ..., 110_000.
    for turn in 0..6_u64 {
        let s = 50_000 + turn * 12_000;
        entries.push(you(s, s + 3_000, "User speaking on microphone."));
    }
    entries.sort_by_key(|e| (e.start_ms, e.end_ms));

    // Check both long silent turns (2 s) and short silent flickers (500 ms)
    // lighting >= 5 times strictly during user silence (base + 6_000..).
    for silent_len_ms in [2_000_u64, 500_u64] {
        let mut evidence = huddle();
        for step in 0..=end_ms / POLL {
            let at_ms = step * POLL;
            let remote_holder = remote_turns
                .iter()
                .find_map(|&(s, e, who)| (at_ms >= s + 500 && at_ms <= e + 1_000).then_some(who));
            let silent_local = (0..6_u64).any(|turn| {
                let gap_start = 50_000 + turn * 12_000 + 6_000;
                at_ms >= gap_start && at_ms <= gap_start + silent_len_ms
            });
            let holder = match (remote_holder, silent_local) {
                (Some(who), _) => Some(key(who)),
                (None, true) => Some(key(CAROL)),
                (None, false) => None,
            };
            evidence.push(Evidence::Floor {
                at_ms,
                holder,
                local_speaking: silent_local,
                took_ms: 0,
            });
        }
        assert!(local_floor(&evidence).len() >= 5);

        let mut cache = super::SessionVoiceCache::default();
        let (named, summary) = super::derive_with_voice(
            Some((&folder, &onnx_path)),
            &entries,
            &[],
            &evidence,
            &mut cache,
            None,
        );
        assert_eq!(
            summary.calibration,
            Calibration::Unhealthy,
            "silent_len_ms={silent_len_ms}"
        );
        assert_eq!(summary.named_lines, 0);
        assert_eq!(summary.speakers, 0);
        assert!(named.speakers.is_empty());
        assert!(
            named
                .entries
                .iter()
                .filter(|e| e.source == MeetingSource::System)
                .all(|e| Labels::by_track(&named.speakers).of(e).as_str() == "Them")
        );
    }

    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn live_to_finalize_carries_healthy_voicebank_and_timing_without_wipeout() {
    let folder = folder("live-to-final-carryover");
    let onnx_path = folder.join("synth_campplus.onnx");
    write_synthetic_embedder_onnx(&onnx_path);

    // 6 live rounds (0..60 s) at 1_000 ms lag + unlit zero-ring turns for Alice and Bob.
    let mut wav_spans = Vec::new();
    let mut live_entries = Vec::new();
    for round in 0..6_u64 {
        let base = round * 10_000;
        let who = if round % 2 == 0 { ALICE } else { BOB };
        wav_spans.push((base + 6_500, base + 8_700, who));
        live_entries.push(you(base, base + 4_000, "Walking through the spec."));
        live_entries.push(them(base + 6_500, base + 8_700, "Solo remote turn."));
    }
    wav_spans.push((62_000, 63_500, ALICE));
    wav_spans.push((65_000, 66_500, BOB));
    live_entries.push(them(62_000, 63_500, "Alice zero-ring follow-up."));
    live_entries.push(them(65_000, 66_500, "Bob zero-ring follow-up."));
    write_synthetic_system_wav(&folder.join("system.wav"), 90_000, &wav_spans);

    let live_evidence = looks(70_000, |at_ms| {
        if at_ms < 60_000 {
            let round = at_ms / 10_000;
            let within = at_ms % 10_000;
            if (1_000..=5_000).contains(&within) {
                return Some(CAROL);
            }
            if (7_500..=9_500).contains(&within) {
                return Some(if round.is_multiple_of(2) { ALICE } else { BOB });
            }
        }
        None
    });
    evidence::append(&folder, &live_evidence).unwrap();

    let table = LiveTable::default();
    let mut live = LiveNames::handing_to(table.clone());
    let live_named =
        live.name_timed_with_model(&folder, live_entries.clone(), &[], Some(&onnx_path));
    let mut manifest = manifest("live-to-final-carryover");
    manifest.speakers = table.take().unwrap();
    let live_remote: Vec<&str> = live_named
        .iter()
        .filter(|e| e.source == MeetingSource::System)
        .map(|e| Labels::by_track(&manifest.speakers).of(e).as_str())
        .collect();
    assert_eq!(
        live_remote,
        [
            "Alice", "Bob", "Alice", "Bob", "Alice", "Bob", "Alice", "Bob"
        ]
    );

    // At Stop, tail local polls push stateless calibration < 80% and re-chunking drops Bob's solo turns.
    let tail_polls: Vec<Evidence> = (141..=164)
        .map(|step| Evidence::Floor {
            at_ms: step * POLL,
            holder: if (72_000..=80_000).contains(&(step * POLL)) {
                Some(key(CAROL))
            } else {
                None
            },
            local_speaking: (72_000..=80_000).contains(&(step * POLL)),
            took_ms: 4,
        })
        .collect();
    evidence::append(&folder, &tail_polls).unwrap();

    let final_entries: Vec<TranscriptEntry> = live_entries
        .iter()
        .filter(|e| {
            // Drop Bob's 3 solo turns (odd rounds: 16_500, 36_500, 56_500) to simulate
            // finalize re-chunking where Bob no longer has solo turns to re-enroll from.
            !matches!(e.start_ms, 16_500 | 36_500 | 56_500)
        })
        .cloned()
        .collect();

    // Confirm a cold stateless run WITHOUT `LiveNames` carryover wipes to `Unhealthy` (0 names):
    let all_ev = evidence::read(&folder).unwrap();
    let mut cold_cache = SessionVoiceCache::default();
    let (cold_named, cold_summary) = super::derive_with_voice(
        Some((&folder, &onnx_path)),
        &final_entries,
        &[],
        &all_ev,
        &mut cold_cache,
        None,
    );
    assert_eq!(cold_summary.calibration, Calibration::Unhealthy);
    assert_eq!(cold_named.speakers.0.len(), 0);

    // Now run `name_transcript_timed_with_model`: carries over `LiveNames`'s healthy `Timing`
    // (`1_000 ms` lag) AND `VoiceBank` (preserving Bob's enrollment for `65_000..66_500`)!
    let finalized = super::name_transcript_timed_with_model(
        &folder,
        &mut manifest,
        final_entries,
        &[],
        Some(&onnx_path),
        Some(live.finish()),
    );
    let final_remote: Vec<&str> = finalized
        .iter()
        .filter(|e| e.source == MeetingSource::System)
        .map(|e| Labels::by_track(&manifest.speakers).of(e).as_str())
        .collect();
    assert_eq!(final_remote, ["Alice", "Alice", "Alice", "Alice", "Bob"]);

    fs::remove_dir_all(folder).unwrap();
}
