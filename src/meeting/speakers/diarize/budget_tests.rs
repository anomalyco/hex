use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use super::super::naming::name_transcript_with;
use super::super::voiceprints::{SessionVoiceCache, WavSpanReader, shared_embedder};
use super::cluster::cluster_seeds;
use super::resegment::resegment_entries;
use super::seeds::extract_seeds;
use super::tests::{
    VOICE_1, VOICE_2, base_manifest, span, sys, temp_folder, write_synthetic_onnx, write_system_wav,
};
use super::{CUT_SHORT_WARNING, MAX_FINAL_BUDGET, MIN_FINAL_BUDGET, final_budget};
use crate::meeting::TranscriptEntry;

thread_local! {
    /// Replaces the final pass's budget on this test's thread.
    pub(super) static FORCED_BUDGET: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// Writes a model and a recording of two alternating voices, returning its
/// eight lines.
fn two_voices(dir: &Path) -> Vec<TranscriptEntry> {
    write_synthetic_onnx(&dir.join("model.onnx"));
    let mut spans = Vec::new();
    let mut entries = Vec::new();
    let mut cursor = 1_000_u64;
    for _ in 0..4 {
        for voice in [VOICE_1, VOICE_2] {
            spans.push(span(cursor, cursor + 2_600, voice));
            entries.push(sys(cursor, cursor + 2_600, "A clean turn."));
            cursor += 3_400;
        }
    }
    write_system_wav(&dir.join("system.wav"), cursor + 1_000, &spans);
    entries
}

#[test]
fn final_budget_scales_with_the_recording_between_its_minimum_and_maximum() {
    let ending_at = |end_ms| [sys(0, 1_000, "first"), sys(end_ms - 1_000, end_ms, "last")];
    assert_eq!(final_budget(&[]), MIN_FINAL_BUDGET);
    assert_eq!(final_budget(&ending_at(60_000)), MIN_FINAL_BUDGET);
    // #4989: an 18 min 55 s import needs well over 42 s on an M1.
    assert_eq!(
        final_budget(&ending_at(1_135_000)),
        Duration::from_millis(283_750)
    );
    assert_eq!(final_budget(&ending_at(3 * 3_600_000)), MAX_FINAL_BUDGET);
}

#[test]
fn the_manifest_warns_only_when_the_final_pass_ran_out_of_time() {
    let dir = temp_folder("budget-warning");
    let entries = two_voices(&dir);
    let finalize = |budget| {
        FORCED_BUDGET.set(budget);
        let mut manifest = base_manifest(false);
        manifest.warnings = vec!["an earlier warning".into()];
        let out = name_transcript_with(
            &dir,
            &mut manifest,
            entries.clone(),
            &[],
            false,
            true,
            Some(&dir.join("model.onnx")),
            None,
        );
        FORCED_BUDGET.set(None);
        (out, manifest.warnings)
    };

    let (out, warnings) = finalize(None);
    assert!(out.iter().all(|entry| entry.speaker.is_some()));
    assert_eq!(warnings, ["an earlier warning"]);

    let (out, warnings) = finalize(Some(Duration::ZERO));
    assert!(out.iter().all(|entry| entry.speaker.is_none()));
    assert_eq!(warnings, ["an earlier warning", CUT_SHORT_WARNING]);

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn only_lines_skipped_by_the_deadline_count_as_cut_short() {
    let dir = temp_folder("budget-lines");
    let entries = two_voices(&dir);
    let embedder = shared_embedder(&dir.join("model.onnx")).unwrap();
    let mut wav = WavSpanReader::open(&dir.join("system.wav")).unwrap();
    let mut cache = SessionVoiceCache::default();
    let later = Instant::now() + Duration::from_secs(120);
    let (seeds, seeds_cut_short) =
        extract_seeds(&entries, &[], &embedder, &mut wav, &mut cache, later);
    assert!(!seeds_cut_short);
    let voices = cluster_seeds(&seeds);
    let mut cut_short = |entries: &[TranscriptEntry], deadline, retry| {
        resegment_entries(
            entries,
            &[],
            &voices,
            &embedder,
            &mut wav,
            &mut cache,
            deadline,
            retry,
        )
        .cut_short
    };

    assert!(cut_short(&entries, Instant::now(), None));
    assert!(!cut_short(&entries, later, None));
    // An exhausted multi-turn retry skipped no line's ordinary scoring.
    assert!(!cut_short(&entries, later, Some(Duration::ZERO)));
    // A line past the end of the audio is never scorable, however long it has.
    let beyond = [sys(3_600_000, 3_602_600, "Past the end.")];
    assert!(!cut_short(&beyond, Instant::now(), None));

    fs::remove_dir_all(&dir).unwrap();
}
