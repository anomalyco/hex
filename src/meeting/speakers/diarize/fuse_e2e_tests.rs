//! End to end: call-app evidence, synthetic voices and the synthetic
//! embedder through naming, voice clustering and fusion
//! (`Labs › Name voices from call apps`), live and final.

use std::fs;
use std::path::Path;

use super::super::evidence::{Correction, Evidence, Interval, Participant, ParticipantKey};
use super::super::naming::{LiveNames, LiveTable, name_transcript_fused, name_transcript_with};
use super::super::{Labels, SpeakerName, Speakers};
use super::tests::{
    VOICE_1, VOICE_4, base_manifest, span, sys, temp_folder, write_synthetic_onnx, write_system_wav,
};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingManifest, TranscriptEntry};

const LOCAL: u32 = 1;
const ALICE: u32 = 2;
const BOB: u32 = 3;
/// The second remote voice.
const OTHER: u32 = VOICE_4;

fn person(key: u32, name: &str, is_local: bool) -> Evidence {
    Evidence::Participant(Participant {
        key: ParticipantKey::numbered(key),
        name: SpeakerName::parse(name),
        is_local,
        at_ms: 0,
    })
}

fn people() -> Vec<Evidence> {
    vec![
        person(LOCAL, "Carol", true),
        person(ALICE, "Alice", false),
        person(BOB, "Bob", false),
    ]
}

/// Looks every 500 ms up to `end_ms`, marking whoever `holder_at` says.
fn looks(end_ms: u64, holder_at: impl Fn(u64) -> Option<u32>) -> Vec<Evidence> {
    (0..=end_ms / 500)
        .map(|step| Evidence::Floor {
            at_ms: step * 500,
            holder: holder_at(step * 500).map(ParticipantKey::numbered),
            local_speaking: false,
            took_ms: 0,
        })
        .collect()
}

fn write_evidence(dir: &Path, evidence: &[Evidence]) {
    let lines: String = evidence
        .iter()
        .map(|ev| format!("{}\n", serde_json::to_string(ev).unwrap()))
        .collect();
    fs::write(dir.join("speakers.ndjson"), lines).unwrap();
}

/// Even native word timings for `entry`'s words, with short gaps.
fn words_of(entry: &TranscriptEntry) -> Vec<WordTiming> {
    let parts: Vec<&str> = entry.text.split_whitespace().collect();
    let step = (entry.end_ms - entry.start_ms) / parts.len() as u64;
    parts
        .iter()
        .enumerate()
        .map(|(i, text)| WordTiming {
            text: (*text).to_owned(),
            start_ms: entry.start_ms + i as u64 * step,
            end_ms: entry.start_ms + (i as u64 + 1) * step - 40,
        })
        .collect()
}

/// Remote turns: `(start, end, voice)`.
struct Call {
    turns: Vec<(u64, u64, u32)>,
    end_ms: u64,
}

/// `rounds` rounds of a 2.6 s Voice 1 turn then a 2.6 s Voice 2 turn.
fn call(rounds: u64) -> Call {
    call_with(rounds, OTHER)
}

fn call_with(rounds: u64, other: u32) -> Call {
    let mut turns = Vec::new();
    let mut cursor = 1_000;
    for _ in 0..rounds {
        for voice in [VOICE_1, other] {
            turns.push((cursor, cursor + 2_600, voice));
            cursor += 3_400;
        }
    }
    Call {
        turns,
        end_ms: cursor + 3_000,
    }
}

impl Call {
    fn entries(&self) -> Vec<TranscriptEntry> {
        self.turns
            .iter()
            .map(|&(s, e, _)| sys(s, e, "alpha bravo charlie delta echo foxtrot"))
            .collect()
    }

    fn write_wav(&self, dir: &Path) {
        let spans: Vec<_> = self.turns.iter().map(|&(s, e, v)| span(s, e, v)).collect();
        write_system_wav(&dir.join("system.wav"), self.end_ms, &spans);
    }

    /// Alice's tile lights during Voice 1 turns that start before `until_ms`;
    /// Voice 2 never lights anyone.
    fn alice_rings_until(&self, until_ms: u64) -> Vec<Evidence> {
        let turns = &self.turns;
        looks(self.end_ms, |at| {
            turns
                .iter()
                .find(|&&(s, e, v)| v == VOICE_1 && s < until_ms && at >= s + 500 && at <= e + 500)
                .map(|_| ALICE)
        })
    }
}

fn labels(manifest_speakers: &Speakers, out: &[TranscriptEntry]) -> Vec<String> {
    let labels = Labels::by_track(manifest_speakers);
    out.iter()
        .map(|e| labels.of(e).as_str().to_owned())
        .collect()
}

fn finalize(
    dir: &Path,
    entries: Vec<TranscriptEntry>,
    words: &[Vec<WordTiming>],
    fuse_on: bool,
    onnx: &Path,
    live: Option<LiveNames>,
) -> (MeetingManifest, Vec<TranscriptEntry>) {
    let mut manifest = base_manifest(false);
    let out = name_transcript_fused(
        dir,
        &mut manifest,
        entries,
        words,
        true,
        true,
        fuse_on,
        Some(onnx),
        live.map(LiveNames::finish),
    );
    (manifest, out)
}

#[test]
fn partial_ui_names_lend_their_voice_and_another_voice_stays_anonymous() {
    let dir = temp_folder("fuse-partial");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);
    let call = call(6);
    call.write_wav(&dir);
    let mut evidence = people();
    evidence.extend(call.alice_rings_until(14_000));
    write_evidence(&dir, &evidence);
    let entries = call.entries();

    let (off_manifest, off) = finalize(&dir, entries.clone(), &[], false, &onnx, None);
    let off_labels = labels(&off_manifest.speakers, &off);
    let (manifest, out) = finalize(&dir, entries, &[], true, &onnx, None);
    let on_labels = labels(&manifest.speakers, &out);

    for (i, &(_, _, voice)) in call.turns.iter().enumerate() {
        if voice == VOICE_1 {
            assert_eq!(on_labels[i], "Alice", "turn {i}: {on_labels:?}");
        } else {
            assert_eq!(
                off_labels[i], "Them",
                "without the lab Voice 2 is not split out"
            );
            assert_ne!(on_labels[i], "Alice", "turn {i}: {on_labels:?}");
        }
    }
    assert!(
        on_labels.iter().any(|l| l.starts_with("Speaker ")),
        "the unnamed voice shows as Speaker N: {on_labels:?}"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn handoff_splits_keep_their_words_and_lines_through_fusion() {
    let dir = temp_folder("fuse-handoff");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);
    // One opening line hands over from Alice (Voice 1) to Bob (Voice 2),
    // then the usual rounds; both tiles light throughout.
    let mut call = call(5);
    for turn in &mut call.turns {
        turn.0 += 8_000;
        turn.1 += 8_000;
    }
    call.end_ms += 8_000;
    let mut spans: Vec<_> = call.turns.iter().map(|&(s, e, v)| span(s, e, v)).collect();
    spans.push(span(1_000, 4_000, VOICE_1));
    spans.push(span(4_300, 7_400, OTHER));
    write_system_wav(&dir.join("system.wav"), call.end_ms, &spans);
    let turns = call.turns.clone();
    let mut evidence = people();
    evidence.extend(looks(call.end_ms, |at| match at {
        1_000..=4_200 => Some(ALICE),
        4_500..=7_600 => Some(BOB),
        _ => turns
            .iter()
            .find(|&&(s, e, _)| at >= s + 500 && at <= e + 500)
            .map(|&(_, _, v)| if v == VOICE_1 { ALICE } else { BOB }),
    }));
    write_evidence(&dir, &evidence);

    let opening = TranscriptEntry::new(
        crate::meeting::MeetingSource::System,
        1_200,
        7_400,
        "Yeah that makes sense, and I can ship Thursday.",
    );
    let opening_words = vec![
        wt(1_200, 1_800, "Yeah"),
        wt(1_850, 2_500, "that"),
        wt(2_550, 3_300, "makes"),
        wt(3_350, 3_900, "sense,"),
        wt(4_360, 4_900, "and"),
        wt(4_950, 5_600, "I"),
        wt(5_650, 6_400, "can"),
        wt(6_450, 6_900, "ship"),
        wt(6_950, 7_400, "Thursday."),
    ];
    let mut entries = vec![opening];
    entries.extend(call.entries());
    let mut words = vec![opening_words];
    words.extend(entries[1..].iter().map(words_of));

    let mut plain = base_manifest(false);
    let naming_only = name_transcript_with(
        &dir,
        &mut plain,
        entries.clone(),
        &words,
        true,
        false,
        Some(&onnx),
        None,
    );
    assert!(naming_only.len() > entries.len(), "the opening line splits");

    let mut live = LiveNames::handing_to(LiveTable::default());
    let live_out = live.name_fused_with_model(&dir, entries.clone(), &words, Some(&onnx));
    let (_, out) = finalize(&dir, entries, &words, true, &onnx, Some(live));
    let shape = |lines: &[TranscriptEntry]| {
        lines
            .iter()
            .map(|e| (e.start_ms, e.end_ms, e.text.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&live_out), shape(&naming_only));
    assert_eq!(shape(&out), shape(&naming_only));
    fs::remove_dir_all(&dir).unwrap();
}

fn wt(start_ms: u64, end_ms: u64, text: &str) -> WordTiming {
    WordTiming {
        text: text.to_owned(),
        start_ms,
        end_ms,
    }
}

#[test]
fn corrections_and_renames_stand_over_a_voice_name() {
    let dir = temp_folder("fuse-corrections");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);
    let call = call(6);
    call.write_wav(&dir);
    let entries = call.entries();
    // A later Alice turn the user marked "Not sure", and Alice renamed.
    let unsure = call
        .turns
        .iter()
        .rposition(|&(_, _, v)| v == VOICE_1)
        .unwrap();
    let (us, ue, _) = call.turns[unsure];
    let mut evidence = people();
    evidence.extend(call.alice_rings_until(14_000));
    evidence.push(Evidence::Correction(Correction::Said {
        during: Interval::new(us, ue),
        by: None,
    }));
    evidence.push(Evidence::Correction(Correction::Named {
        key: ParticipantKey::numbered(ALICE),
        name: SpeakerName::parse("Ally").unwrap(),
    }));
    write_evidence(&dir, &evidence);

    let (manifest, out) = finalize(&dir, entries, &[], true, &onnx, None);
    let shown = labels(&manifest.speakers, &out);
    assert_eq!(shown[unsure], "Them", "{shown:?}");
    for (i, &(_, _, voice)) in call.turns.iter().enumerate() {
        if voice == VOICE_1 && i != unsure {
            assert_eq!(shown[i], "Ally", "turn {i}: {shown:?}");
        }
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_voice_keeps_its_id_live_and_final_when_it_gains_a_name() {
    let dir = temp_folder("fuse-ids");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);
    let call = call(6);
    call.write_wav(&dir);
    let entries = call.entries();
    let table = LiveTable::default();
    let mut live = LiveNames::handing_to(table.clone());

    // Nobody has lit up yet: voices alone, Speaker 1 and Speaker 2.
    write_evidence(&dir, &people());
    let first = live.name_fused_with_model(&dir, entries.clone(), &[], Some(&onnx));
    let first_table = table.take().expect("voices published");
    let v1 = first[0].speaker.clone().expect("Voice 1 clustered");
    let v2 = first[1].speaker.clone().expect("Voice 2 clustered");
    assert_eq!(first_table.display(&v1), Some("Speaker 1"));

    // Alice's tile now lights on her early turns (the reader only appends):
    // her voice takes her name under the id it already had.
    let mut evidence = people();
    evidence.extend(call.alice_rings_until(14_000));
    write_evidence(&dir, &evidence);
    let second = live.name_fused_with_model(&dir, entries.clone(), &[], Some(&onnx));
    let second_table = table.take().expect("names published");
    for (i, &(_, _, voice)) in call.turns.iter().enumerate() {
        if voice == VOICE_1 {
            assert_eq!(second[i].speaker.as_ref(), Some(&v1), "turn {i}");
        }
    }
    assert_eq!(second_table.display(&v1), Some("Alice"));
    assert_eq!(second[1].speaker.as_ref(), Some(&v2));

    let mut manifest = base_manifest(false);
    manifest.speakers = second_table;
    let out = name_transcript_fused(
        &dir,
        &mut manifest,
        entries,
        &[],
        true,
        true,
        true,
        Some(&onnx),
        Some(live.finish()),
    );
    for (i, &(_, _, voice)) in call.turns.iter().enumerate() {
        if voice == VOICE_1 {
            assert_eq!(out[i].speaker.as_ref(), Some(&v1), "final turn {i}");
        }
    }
    assert_eq!(manifest.speakers.display(&v1), Some("Alice"));
    assert_eq!(out[1].speaker.as_ref(), Some(&v2));
    assert_eq!(manifest.speakers.display(&v2), Some("Speaker 2"));
    fs::remove_dir_all(&dir).unwrap();
}

/// Checks one pass after Alice's first lit turn was marked "Not sure": that
/// turn stays `Them`, Voice 4 keeps `v2`, and no line of Voice 1 shows under
/// an id that means someone else, or under `v1` as anything but Alice.
fn check_after_unsure(
    call: &Call,
    out: &[TranscriptEntry],
    table: &Speakers,
    v1: &super::super::SpeakerId,
    v2: &super::super::SpeakerId,
    pass: &str,
) {
    assert_eq!(
        out[0].speaker, None,
        "{pass}: the corrected turn stays Them"
    );
    assert_ne!(
        table.display(v1),
        Some("Speaker 1"),
        "{pass}: v1 stays Alice's"
    );
    for (i, &(_, _, voice)) in call.turns.iter().enumerate() {
        let Some(id) = out[i].speaker.as_ref() else {
            assert!(
                i == 0 || voice != OTHER,
                "{pass}: Voice 4 turn {i} lost its voice"
            );
            continue;
        };
        let shown = table
            .display(id)
            .unwrap_or_else(|| panic!("{pass}: turn {i} id missing"));
        if voice == OTHER {
            assert_eq!(id, v2, "{pass}: turn {i}");
            assert_eq!(shown, "Speaker 2", "{pass}: turn {i}");
        } else if id == v1 {
            assert_eq!(shown, "Alice", "{pass}: turn {i}");
        } else {
            assert_ne!(id, v2, "{pass}: turn {i}");
            assert!(
                shown.starts_with("Speaker ") || shown == "Alice",
                "{pass}: turn {i} {shown}"
            );
        }
    }
}

#[test]
fn a_promoted_voice_never_collides_after_its_evidence_is_corrected_away() {
    let dir = temp_folder("fuse-unpromote");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);
    let call = call(6);
    call.write_wav(&dir);
    let entries = call.entries();
    let table = LiveTable::default();
    let mut live = LiveNames::handing_to(table.clone());

    write_evidence(&dir, &people());
    let first = live.name_fused_with_model(&dir, entries.clone(), &[], Some(&onnx));
    let v1 = first[0].speaker.clone().expect("Voice 1 clustered");
    let v2 = first[1].speaker.clone().expect("Voice 2 clustered");
    let mut evidence = people();
    evidence.extend(call.alice_rings_until(14_000));
    write_evidence(&dir, &evidence);
    let _ = live.name_fused_with_model(&dir, entries.clone(), &[], Some(&onnx));
    let promoted = table.take().expect("names published");
    assert_eq!(promoted.display(&v1), Some("Alice"));

    // The user marks Alice's first lit turn "Not sure": one lit turn is too
    // little for her voice to keep her name.
    let (s, e, _) = call.turns[0];
    evidence.push(Evidence::Correction(Correction::Said {
        during: Interval::new(s, e),
        by: None,
    }));
    write_evidence(&dir, &evidence);
    let third = live.name_fused_with_model(&dir, entries.clone(), &[], Some(&onnx));
    let third_table = table.take().unwrap_or(promoted);
    check_after_unsure(&call, &third, &third_table, &v1, &v2, "live");

    // Then her other lit turn too: no lit turn names Alice any more, and her
    // old id must never come back as an anonymous Speaker 1.
    let (s, e, _) = call.turns[2];
    evidence.push(Evidence::Correction(Correction::Said {
        during: Interval::new(s, e),
        by: None,
    }));
    write_evidence(&dir, &evidence);
    let fourth = live.name_fused_with_model(&dir, entries.clone(), &[], Some(&onnx));
    let fourth_table = table.take().unwrap_or(third_table);
    assert_ne!(fourth_table.display(&v1), Some("Speaker 1"));
    for (i, line) in fourth.iter().enumerate() {
        if line.speaker.as_ref() == Some(&v1) {
            assert_eq!(fourth_table.display(&v1), Some("Alice"), "turn {i}");
            assert_eq!(call.turns[i].2, VOICE_1, "turn {i}: v1 is Alice's alone");
        }
    }

    let mut manifest = base_manifest(false);
    manifest.speakers = fourth_table;
    let out = name_transcript_fused(
        &dir,
        &mut manifest,
        entries,
        &[],
        true,
        true,
        true,
        Some(&onnx),
        Some(live.finish()),
    );
    assert_ne!(manifest.speakers.display(&v1), Some("Speaker 1"));
    for (i, line) in out.iter().enumerate() {
        if line.speaker.as_ref() == Some(&v1) {
            assert_eq!(
                manifest.speakers.display(&v1),
                Some("Alice"),
                "final turn {i}"
            );
            assert_eq!(
                call.turns[i].2, VOICE_1,
                "final turn {i}: v1 is Alice's alone"
            );
        }
        if call.turns[i].2 == OTHER {
            assert_eq!(line.speaker.as_ref(), Some(&v2), "final turn {i}");
        }
    }
    fs::remove_dir_all(&dir).unwrap();
}
