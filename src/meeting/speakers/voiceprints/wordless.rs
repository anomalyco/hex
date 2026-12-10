//! Floor-guided wordless handoff splitting for untimed ASR models (`Qwen3-ASR`,
//! `Whisper`, `Cohere`, `SenseVoice`) verified by opposing-pair `CAM++` voiceprints.
//!
//! Splits an untimed remote entry only when:
//! 1. Calibrated floor evidence shows a clean sequential `A -> B` (`A != B`) switch,
//! 2. Text contains a sentence (`.?!` preferred) or clause (`,;:`) boundary within
//!    `f +- 0.28` of the voiced switch fraction with non-empty text on both sides, and
//! 3. `CAM++` independently confirms `Speaker A` on `[voiced_start, switch]` and
//!    `Speaker B` on `[switch, voiced_end]` with non-cocktail voice margins.

use std::hash::{Hash, Hasher};

use super::super::calibrate::Timing;
use super::super::campplus::{CampPlus, Embedding};
use super::super::evidence::{Interval, ParticipantKey};
use super::super::floor::POLL_MS;
use super::super::handoff::{MIN_HANDOFF_HALF_MS, WordlessHandoff};
use super::super::prepared::PreparedEvidence;
use super::super::resolve::{Attribution, Said, Why, WhyNot};
use super::bank::VoiceBank;
use super::cache::{SessionVoiceCache, SplitCacheKey};
use super::gates::confirm_handoff_half;
use super::wav::WavSpanReader;
use crate::meeting::{MeetingSource, TranscriptEntry};

#[allow(clippy::too_many_arguments)]
pub(super) fn try_floor_wordless_handoff(
    entry: &TranscriptEntry,
    silence_after_ms: u64,
    bank: &VoiceBank,
    prepared: &mut PreparedEvidence,
    timing: Timing,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<[(TranscriptEntry, ParticipantKey); 2]> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if bank.profiles.len() < 2 || !(700..=20_000).contains(&dur_ms) {
        return None;
    }
    let max_at_ms = prepared.max_at_ms;
    let trim_ms = timing.release_tail_ms.saturating_sub(POLL_MS);
    let (heard, raw_heard, _, _) = prepared.heard_pair(timing.onset_lag_ms, trim_ms);
    let handoff =
        super::super::handoff::floor_wordless_handoff(entry, (heard, raw_heard), silence_after_ms)?;
    if !bank.profiles.iter().any(|p| p.key == handoff.first_speaker)
        || !bank
            .profiles
            .iter()
            .any(|p| p.key == handoff.second_speaker)
    {
        return None;
    }

    let split_key = (cache.bank_epoch() > 0
        && wav.covers_ms(entry.end_ms + 500)
        && max_at_ms >= entry.end_ms + 5_000)
        .then(|| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            0x574C_484F_u64.hash(&mut hasher);
            entry.text.hash(&mut hasher);
            handoff.first_speaker.hash(&mut hasher);
            handoff.second_speaker.hash(&mut hasher);
            handoff.switch_ms.hash(&mut hasher);
            SplitCacheKey {
                bank_epoch: cache.bank_epoch(),
                start_ms: entry.start_ms,
                end_ms: entry.end_ms,
                sig_hash: hasher.finish(),
            }
        });
    if let Some(ref key) = split_key
        && let Some(cached) = cache.get_split(key)
    {
        return cached;
    }

    let out = compute_floor_wordless_handoff(entry, handoff, bank, embedder, wav, cache);
    if let Some(key) = split_key {
        cache.insert_split(key, out.clone());
    }
    out
}

fn compute_floor_wordless_handoff(
    entry: &TranscriptEntry,
    handoff: WordlessHandoff,
    bank: &VoiceBank,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<[(TranscriptEntry, ParticipantKey); 2]> {
    let samples = read_handoff_samples(wav, entry.start_ms, entry.end_ms)?;
    let (voiced_start, voiced_end, switch_ms) =
        voiced_handoff_bounds(&samples, entry.start_ms, entry.end_ms, handoff.switch_ms)?;
    let voiced_dur = voiced_end.saturating_sub(voiced_start);
    let frac = (switch_ms.saturating_sub(voiced_start)) as f64 / (voiced_dur as f64);
    let (left_text, right_text) = super::super::handoff::split_text_at_handoff(&entry.text, frac)?;

    let left_emb = embed_handoff_half(embedder, wav, cache, voiced_start, switch_ms)?;
    if !confirm_handoff_half(
        (voiced_start, switch_ms),
        &left_emb,
        handoff.first_speaker,
        handoff.second_speaker,
        bank,
    ) {
        return None;
    }
    let right_emb = embed_handoff_half(embedder, wav, cache, switch_ms, voiced_end)?;
    if !confirm_handoff_half(
        (switch_ms, voiced_end),
        &right_emb,
        handoff.second_speaker,
        handoff.first_speaker,
        bank,
    ) {
        return None;
    }

    let cut_ms = switch_ms.clamp(entry.start_ms + 1, entry.end_ms - 1);
    Some([
        (
            TranscriptEntry::new(MeetingSource::System, entry.start_ms, cut_ms, left_text),
            handoff.first_speaker,
        ),
        (
            TranscriptEntry::new(MeetingSource::System, cut_ms, entry.end_ms, right_text),
            handoff.second_speaker,
        ),
    ])
}

fn read_handoff_samples(wav: &mut WavSpanReader, start_ms: u64, end_ms: u64) -> Option<Vec<f32>> {
    if end_ms.saturating_sub(start_ms) <= 12_000 {
        let (samples, _) = wav.read_range_ms(start_ms, end_ms)?;
        return (!samples.is_empty()).then_some(samples);
    }
    let mid_ms = start_ms + 12_000;
    let (mut head, _) = wav.read_range_ms(start_ms, mid_ms)?;
    let (tail, _) = wav.read_range_ms(mid_ms, end_ms)?;
    head.extend_from_slice(&tail);
    (!head.is_empty()).then_some(head)
}

fn embed_handoff_half(
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    start_ms: u64,
    end_ms: u64,
) -> Option<Embedding> {
    if end_ms.saturating_sub(start_ms) < 750 {
        let (emb, st) = cache.embed_short_padded(embedder, wav, start_ms, end_ms)?;
        return (st.rms >= 1.5e-4 && st.voiced_ratio >= 0.20).then_some(emb);
    }
    let (raw_emb, stats) = cache.embed_span(embedder, wav, start_ms, end_ms)?;
    if stats.rms < 1.5e-4 {
        return None;
    }
    if stats.voiced_ratio < 0.28 {
        let (v_emb, _) = cache.embed_short_padded(embedder, wav, start_ms, end_ms)?;
        return Some(v_emb);
    }
    Some(raw_emb)
}

/// Finds `(voiced_start_ms, voiced_end_ms, refined_switch_ms)` across 16 kHz
/// mono `samples` covering `[entry_start_ms, entry_end_ms]`, snapping `target_ms`
/// to an `80 ms` energy valley (`>= 9.5 dB` below median voiced power) within
/// `+-350 ms` when a clean inter-speaker pause is present.
pub(in crate::meeting::speakers) fn voiced_handoff_bounds(
    samples: &[f32],
    entry_start_ms: u64,
    entry_end_ms: u64,
    target_ms: u64,
) -> Option<(u64, u64, u64)> {
    const FRAME_LEN: usize = 400;
    const FRAME_SHIFT: usize = 160;
    const VALLEY_FRAMES: usize = 8;

    if samples.len() < FRAME_LEN || entry_end_ms <= entry_start_ms {
        return None;
    }
    let total_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    if (total_sq / samples.len() as f64).sqrt() < 1.5e-4 {
        return None;
    }
    let num_frames = 1 + (samples.len() - FRAME_LEN) / FRAME_SHIFT;
    let frame_sqs: Vec<f32> = (0..num_frames)
        .map(|t| {
            let slice = &samples[t * FRAME_SHIFT..t * FRAME_SHIFT + FRAME_LEN];
            slice.iter().map(|s| s * s).sum::<f32>() / FRAME_LEN as f32
        })
        .collect();
    let mut sorted = frame_sqs.clone();
    sorted.sort_by(f32::total_cmp);
    let p90 = sorted[(num_frames * 9 / 10).min(num_frames - 1)];
    let thresh = (0.02 * p90).max(1e-8);

    let first_v = frame_sqs.iter().position(|&sq| sq >= thresh)?;
    let last_v = frame_sqs.iter().rposition(|&sq| sq >= thresh)?;
    let voiced_start = if first_v == 0 {
        entry_start_ms
    } else {
        entry_start_ms + (first_v as u64) * 10
    };
    let voiced_end = if last_v + 1 == num_frames {
        entry_end_ms
    } else {
        (entry_start_ms + (last_v as u64) * 10 + 25).min(entry_end_ms)
    };
    if voiced_end.saturating_sub(voiced_start) < 2 * MIN_HANDOFF_HALF_MS
        || target_ms <= voiced_start
        || target_ms >= voiced_end
    {
        return None;
    }

    let mut voiced_sqs: Vec<f32> = frame_sqs[first_v..=last_v]
        .iter()
        .copied()
        .filter(|&sq| sq >= thresh)
        .collect();
    voiced_sqs.sort_by(f32::total_cmp);
    let median_sq = *voiced_sqs.get(voiced_sqs.len() / 2)?;

    let search_lo = target_ms
        .saturating_sub(350)
        .max(voiced_start + MIN_HANDOFF_HALF_MS);
    let search_hi = (target_ms + 350).min(voiced_end.saturating_sub(MIN_HANDOFF_HALF_MS));
    let mut switch_ms = target_ms;
    if search_lo <= search_hi && num_frames >= VALLEY_FRAMES {
        let mut best_valley: Option<(f32, u64, u64)> = None;
        for f in 0..=(num_frames - VALLEY_FRAMES) {
            let center_ms = entry_start_ms + (f as u64) * 10 + 40;
            if !(search_lo..=search_hi).contains(&center_ms) {
                continue;
            }
            let mean_sq =
                frame_sqs[f..f + VALLEY_FRAMES].iter().sum::<f32>() / VALLEY_FRAMES as f32;
            let dist = center_ms.abs_diff(target_ms);
            if best_valley.is_none_or(|(b_sq, b_dist, _)| {
                mean_sq < b_sq - 1e-12 || ((mean_sq - b_sq).abs() <= 1e-12 && dist < b_dist)
            }) {
                best_valley = Some((mean_sq, dist, center_ms));
            }
        }
        if let Some((v_sq, _, v_ms)) = best_valley
            && v_sq * 9.0 < median_sq
        {
            switch_ms = v_ms;
        }
    }

    if switch_ms.saturating_sub(voiced_start) < MIN_HANDOFF_HALF_MS
        || voiced_end.saturating_sub(switch_ms) < MIN_HANDOFF_HALF_MS
    {
        return None;
    }
    Some((voiced_start, voiced_end, switch_ms))
}

/// Demotes Phase 1 proportional `Why::HeldFloor` attributions inside a split
/// entry when they cross the newly verified `left` / `right` speaker cut.
pub(super) fn clear_split_conflicts(
    attributions: &[Attribution],
    split_spans: &[(Interval, ParticipantKey)],
) -> Vec<Attribution> {
    let mut current = attributions.to_vec();
    for &(span, who) in split_spans {
        let (s0, e0) = (span.start_ms(), span.end_ms());
        let mut next = Vec::with_capacity(current.len() + 2);
        for attr in current {
            let (a0, a1) = (attr.span.start_ms(), attr.span.end_ms());
            if a1 <= s0
                || a0 >= e0
                || !matches!(attr.said, Said::By(other, Why::HeldFloor) if other != who)
            {
                next.push(attr);
                continue;
            }
            if a0 < s0 {
                next.push(Attribution {
                    span: Interval::new(a0, s0),
                    said: attr.said,
                });
            }
            next.push(Attribution {
                span: Interval::new(a0.max(s0), a1.min(e0)),
                said: Said::ByNobody(WhyNot::FloorChanged),
            });
            if a1 > e0 {
                next.push(Attribution {
                    span: Interval::new(e0, a1),
                    said: attr.said,
                });
            }
        }
        current = next;
    }
    current
}
