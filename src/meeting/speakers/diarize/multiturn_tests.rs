use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use super::super::campplus::INFERRED_WINDOWS;
use super::super::voiceprints::{SessionVoiceCache, WavSpanReader, shared_embedder};
use super::cluster::{ClusteredVoices, cluster_seeds};
use super::multiturn::MAX_WINDOWS;
use super::resegment::{Resegmented, resegment_entries};
use super::seeds::extract_seeds;
use super::tests::{
    AudioSpan, OVERLAP_1_2, VOICE_1, VOICE_2, span, sys, temp_folder, write_synthetic_onnx,
    write_system_wav,
};
use crate::meeting::TranscriptEntry;

const BUDGET: Option<Duration> = Some(Duration::from_secs(60));

/// Four clean turns per voice, returned with the cursor after them.
fn clean_turns(spans: &mut Vec<AudioSpan>, entries: &mut Vec<TranscriptEntry>) -> u64 {
    let mut cursor = 1_000_u64;
    for _ in 0..4 {
        for (voice, text) in [
            (VOICE_1, "First clean turn."),
            (VOICE_2, "Second clean turn."),
        ] {
            spans.push(span(cursor, cursor + 2_500, voice));
            entries.push(sys(cursor, cursor + 2_500, text));
            cursor += 3_200;
        }
    }
    cursor
}

/// Clusters voices from `clean` only, then resegments `entries` with a fresh
/// cache, returning the result and the model windows it inferred.
fn resegment(
    dir: &Path,
    clean: &[TranscriptEntry],
    entries: &[TranscriptEntry],
    multi_turn_budget: Option<Duration>,
) -> (Resegmented, usize) {
    let embedder = shared_embedder(&dir.join("model.onnx")).unwrap();
    let mut wav = WavSpanReader::open(&dir.join("system.wav")).unwrap();
    let mut cache = SessionVoiceCache::default();
    let deadline = Instant::now() + Duration::from_secs(120);
    let (seeds, _) = extract_seeds(clean, &[], &embedder, &mut wav, &mut cache, deadline);
    let voices: ClusteredVoices = cluster_seeds(&seeds);
    assert_eq!(voices.profiles.len(), 2);

    let mut cache = SessionVoiceCache::default();
    let words = vec![Vec::new(); entries.len()];
    let before = INFERRED_WINDOWS.get();
    let reseg = resegment_entries(
        entries,
        &words,
        &voices,
        &embedder,
        &mut wav,
        &mut cache,
        deadline,
        multi_turn_budget,
    );
    (reseg, INFERRED_WINDOWS.get() - before)
}

#[test]
fn untimed_entry_with_four_quick_back_to_back_turns_splits_into_alternating_speakers() {
    let dir = temp_folder("multi-turn");
    write_synthetic_onnx(&dir.join("model.onnx"));

    let mut spans = Vec::new();
    let mut entries = Vec::new();
    let mut cursor = clean_turns(&mut spans, &mut entries);
    let clean = entries.clone();

    // A -> B -> A -> B with no pauses, merged by ASR into one untimed entry that
    // no single cut can split into two single-voice halves.
    let start = cursor;
    spans.push(span(start, start + 2_640, VOICE_1));
    spans.push(span(start + 2_640, start + 4_100, VOICE_2));
    spans.push(span(start + 4_100, start + 5_700, VOICE_1));
    spans.push(span(start + 5_700, start + 8_500, VOICE_2));
    entries.push(sys(
        start,
        start + 8_500,
        "It found the VPN tab and clicked through it. When did you do that? \
         I did it over the weekend. It wasn't available yet, right? Or was that it?",
    ));
    cursor += 10_000;
    write_system_wav(&dir.join("system.wav"), cursor, &spans);

    let (live, _) = resegment(&dir, &clean, &entries, None);
    assert_eq!(live.entries.len(), 9, "live passes never split multi-turn");
    assert_eq!(live.assignments[8], None);

    let (reseg, _) = resegment(&dir, &clean, &entries, BUDGET);
    let (a, b) = (reseg.assignments[0], reseg.assignments[1]);
    assert!(a.is_some() && b.is_some() && a != b);
    let got: Vec<(Option<usize>, &str)> = reseg.entries[8..]
        .iter()
        .zip(&reseg.assignments[8..])
        .map(|(e, &c)| (c, e.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (a, "It found the VPN tab and clicked through it."),
            (b, "When did you do that?"),
            (a, "I did it over the weekend."),
            (b, "It wasn't available yet, right? Or was that it?"),
        ]
    );
    assert!(
        reseg.entries[8..]
            .windows(2)
            .all(|w| w[0].end_ms <= w[1].start_ms)
    );

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn many_abstaining_multi_voice_entries_never_starve_later_ordinary_turns() {
    let dir = temp_folder("multi-turn-budget");
    write_synthetic_onnx(&dir.join("model.onnx"));

    let mut spans = Vec::new();
    let mut entries = Vec::new();
    let mut cursor = clean_turns(&mut spans, &mut entries);
    let clean = entries.clone();

    // Twelve 6 s crosstalk entries the ordinary pass abstains on, each followed
    // by an ordinary single-voice turn.
    let abstaining = 12;
    for i in 0..abstaining {
        spans.push(span(cursor, cursor + 6_000, OVERLAP_1_2));
        entries.push(sys(
            cursor,
            cursor + 6_000,
            "Wait, hold on. Let me finish. No, you go.",
        ));
        cursor += 6_700;
        let voice = if i % 2 == 0 { VOICE_1 } else { VOICE_2 };
        spans.push(span(cursor, cursor + 2_500, voice));
        entries.push(sys(cursor, cursor + 2_500, &format!("Ordinary turn {i}.")));
        cursor += 3_200;
    }
    write_system_wav(&dir.join("system.wav"), cursor, &spans);

    let ordinary = |reseg: &Resegmented| -> Vec<Option<usize>> {
        reseg
            .entries
            .iter()
            .zip(&reseg.assignments)
            .filter(|(e, _)| e.text.starts_with("Ordinary turn"))
            .map(|(_, &c)| c)
            .collect()
    };

    let (without, base_windows) = resegment(&dir, &clean, &entries, None);
    let (zero, zero_windows) = resegment(&dir, &clean, &entries, Some(Duration::ZERO));
    let (with, multi_windows) = resegment(&dir, &clean, &entries, BUDGET);

    let labels = ordinary(&without);
    assert_eq!(labels.len(), abstaining);
    assert!(labels.iter().all(Option::is_some), "{labels:?}");
    assert_eq!(ordinary(&zero), labels);
    assert_eq!(ordinary(&with), labels);
    assert!(
        without
            .entries
            .iter()
            .zip(&without.assignments)
            .filter(|(e, _)| e.text.starts_with("Wait"))
            .all(|(_, c)| c.is_none()),
        "the ordinary pass abstains on crosstalk"
    );
    assert_eq!(
        zero_windows, base_windows,
        "an exhausted retry budget infers nothing"
    );
    assert!(multi_windows > base_windows, "the retry pass ran");

    // Sliding windows, boundary refinement, and per-turn verification stay bounded.
    let per_entry_cap = MAX_WINDOWS + 160;
    assert!(
        multi_windows - base_windows <= abstaining * per_entry_cap,
        "{} extra model windows for {abstaining} abstaining entries",
        multi_windows - base_windows
    );

    fs::remove_dir_all(&dir).unwrap();
}
