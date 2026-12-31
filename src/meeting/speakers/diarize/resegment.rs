//! Multi-prototype turn resegmentation, bimodal handoff splitting, and
//! overlap/grunt abstention for audio-only speaker diarization.

use std::time::{Duration, Instant};

use super::super::campplus::{CampPlus, Embedding};
use super::super::evidence::Interval;
use super::super::handoff::{split_entries_at_cut, split_text_at_handoff};
use super::super::voiceprints::{SessionVoiceCache, WavSpanReader, voiced_handoff_bounds};
use super::cluster::{ClusterMatch, ClusteredVoices, MIN_CLUSTER_SEEDS};
use super::multiturn::{Abstained, MultiTurnContext, splice_multi_turns};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingSource, TranscriptEntry};

/// Minimum attributed speech required per cluster to retain a split (`8.0 s`).
pub(super) const MIN_CLUSTER_SPEECH_MS: u64 = 8_000;
/// Minimum remote turn duration eligible for voice scoring (`240 ms`).
const MIN_TURN_MS: u64 = 240;
/// Boundary below which short-turn padding and stricter margins apply.
const SHORT_TURN_MS: u64 = 600;
/// Boundary above which standard multi-crop margins apply.
const MEDIUM_TURN_MS: u64 = 1_200;
/// Minimum duration of a single entry eligible for bimodal handoff splitting.
const MIN_SPLIT_ENTRY_MS: u64 = 1_400;
/// Maximum duration of a single entry inspected for wordless handoff splitting.
pub(super) const MAX_SPLIT_ENTRY_MS: u64 = 20_000;
/// Minimum half duration on each side of a bimodal entry split.
pub(super) const MIN_SPLIT_HALF_MS: u64 = 600;
/// Maximum gap within which a `< 600 ms` turn receives continuity hysteresis.
const CONTINUITY_GAP_MS: u64 = 1_200;

pub(super) struct Resegmented {
    pub(super) entries: Vec<TranscriptEntry>,
    pub(super) assignments: Vec<Option<usize>>,
    pub(super) active_clusters: Vec<usize>,
    pub(super) cluster_spans: Vec<Vec<Interval>>,
    /// The deadline passed before every scorable line was scored. Running out
    /// of time for the multi-turn retry alone does not count.
    pub(super) cut_short: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resegment_entries(
    entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    deadline: Instant,
    multi_turn_budget: Option<Duration>,
) -> Resegmented {
    let num_clusters = voices.profiles.len();
    if num_clusters < 2 {
        return Resegmented {
            entries: entries.to_vec(),
            assignments: vec![None; entries.len()],
            active_clusters: Vec::new(),
            cluster_spans: Vec::new(),
            cut_short: false,
        };
    }

    let mic_spans = raw_microphone_spans(entries);
    let mut out_entries = Vec::with_capacity(entries.len() + 8);
    let mut assignments = Vec::with_capacity(entries.len() + 8);
    let mut prev_remote: Option<(usize, u64)> = None;
    let mut abstained: Vec<Abstained> = Vec::new();
    let mut cut_short = false;

    for (idx, entry) in entries.iter().enumerate() {
        if entry.source != MeetingSource::System
            || entry.end_ms <= entry.start_ms
            || entry.text.trim().is_empty()
        {
            out_entries.push(entry.clone());
            assignments.push(None);
            continue;
        }
        let scorable = !crate::desktop::process_exit::quitting() && wav.covers_ms(entry.end_ms);
        let out_of_time = Instant::now() >= deadline;
        cut_short |= scorable && out_of_time;
        if !scorable || out_of_time {
            out_entries.push(entry.clone());
            assignments.push(None);
            continue;
        }

        let words = entry_words.get(idx).map(Vec::as_slice).unwrap_or(&[]);
        if let Some([(left, c_left), (right, c_right)]) =
            try_split_bimodal_entry(entry, words, &mic_spans, voices, embedder, wav, cache)
        {
            prev_remote = Some((c_right, right.end_ms));
            out_entries.push(left);
            assignments.push(Some(c_left));
            out_entries.push(right);
            assignments.push(Some(c_right));
            continue;
        }

        let chosen = score_turn(entry, &mic_spans, prev_remote, voices, embedder, wav, cache);
        if chosen.is_none() {
            abstained.push(Abstained {
                out_pos: out_entries.len(),
                entry_idx: idx,
                prev_remote,
            });
        }
        if let Some(c) = chosen {
            prev_remote = Some((c, entry.end_ms));
        }
        out_entries.push(entry.clone());
        assignments.push(chosen);
    }

    // Multi-turn splitting only retries entries the main pass abstained on,
    // after every entry has had its ordinary scoring, inside its own budget.
    if let Some(budget) = multi_turn_budget {
        let retry_deadline = deadline.min(Instant::now() + budget);
        let ctx = MultiTurnContext {
            entries,
            entry_words,
            mic_spans: &mic_spans,
            voices,
            embedder,
        };
        splice_multi_turns(
            &ctx,
            &abstained,
            &mut out_entries,
            &mut assignments,
            wav,
            cache,
            retry_deadline,
        );
    }

    let mut attributed_ms = vec![0_u64; num_clusters];
    let mut cluster_spans = vec![Vec::new(); num_clusters];
    for (entry, assigned) in out_entries.iter().zip(&assignments) {
        if let Some(c) = *assigned {
            attributed_ms[c] += entry.end_ms.saturating_sub(entry.start_ms);
            cluster_spans[c].push(Interval::new(entry.start_ms, entry.end_ms));
        }
    }

    let mut valid_cluster = vec![false; num_clusters];
    for (c, profile) in voices.profiles.iter().enumerate() {
        let speech_mass = attributed_ms[c].max(profile.seed_speech_ms);
        valid_cluster[c] = profile.seed_count >= MIN_CLUSTER_SEEDS
            && attributed_ms[c] > 0
            && speech_mass >= MIN_CLUSTER_SPEECH_MS;
    }

    let mut active_clusters: Vec<usize> = (0..num_clusters).filter(|&c| valid_cluster[c]).collect();
    if active_clusters.len() < 2 {
        assignments.fill(None);
        active_clusters.clear();
        for spans in &mut cluster_spans {
            spans.clear();
        }
        return Resegmented {
            entries: out_entries,
            assignments,
            active_clusters,
            cluster_spans,
            cut_short,
        };
    }

    for assigned in &mut assignments {
        if let Some(c) = *assigned
            && !valid_cluster[c]
        {
            *assigned = None;
        }
    }

    // Order active clusters deterministically by first attributed speech timestamp,
    // tie-broken by first purity-seed timestamp.
    active_clusters.sort_by_key(|&c| {
        let first_attr = cluster_spans[c]
            .first()
            .copied()
            .map_or(u64::MAX, Interval::start_ms);
        (first_attr, voices.profiles[c].first_seed_ms)
    });

    Resegmented {
        entries: out_entries,
        assignments,
        active_clusters,
        cluster_spans,
        cut_short,
    }
}

pub(super) fn score_turn(
    entry: &TranscriptEntry,
    mic_spans: &[Interval],
    prev_remote: Option<(usize, u64)>,
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<usize> {
    let (mut start_ms, mut end_ms) = (entry.start_ms, entry.end_ms);
    let dur_ms = end_ms.saturating_sub(start_ms);
    if dur_ms < MIN_TURN_MS {
        return None;
    }

    let mic_ov = overlap_ms(Interval::new(start_ms, end_ms), mic_spans);
    if mic_ov > 0 {
        if dur_ms < MEDIUM_TURN_MS && mic_ov * 2 >= dur_ms {
            return None;
        }
        if let Some(clean) = longest_clean_subspan(Interval::new(start_ms, end_ms), mic_spans)
            && clean.end_ms().saturating_sub(clean.start_ms()) >= 750
        {
            start_ms = clean.start_ms();
            end_ms = clean.end_ms();
        } else if mic_ov * 4 >= dur_ms * 3 {
            return None;
        }
    }

    let span_dur = end_ms.saturating_sub(start_ms);
    let (emb, is_short) = if span_dur < SHORT_TURN_MS {
        let (e, stats) = cache.embed_short_padded(embedder, wav, start_ms, end_ms)?;
        if stats.rms < 2e-4 || stats.voiced_ratio < 0.28 || stats.peak >= 0.998 {
            return None;
        }
        (e, true)
    } else if let Some((e, stats)) = cache.embed_span(embedder, wav, start_ms, end_ms) {
        if stats.rms < 2e-4 || stats.peak >= 0.998 {
            return None;
        }
        if stats.voiced_ratio < 0.24 {
            let (pe, pstats) = cache.embed_short_padded(embedder, wav, start_ms, end_ms)?;
            if pstats.rms < 2e-4 || pstats.voiced_ratio < 0.22 {
                return None;
            }
            (pe, span_dur < MEDIUM_TURN_MS)
        } else {
            (e, false)
        }
    } else {
        let (pe, pstats) = cache.embed_short_padded(embedder, wav, start_ms, end_ms)?;
        if pstats.rms < 2e-4 || pstats.voiced_ratio < 0.25 {
            return None;
        }
        (pe, true)
    };

    let ranked = voices.rank(&emb);
    if ranked.len() < 2 {
        return None;
    }

    if is_short {
        decide_short_turn(&ranked, entry.start_ms, prev_remote, voices)
    } else if span_dur < MEDIUM_TURN_MS {
        let (top, second) = (ranked[0], ranked[1]);
        if is_cocktail_overlap(top, second, voices) {
            return None;
        }
        let disc_margin = top.disc_cos - second.disc_cos;
        let raw_margin = top.raw_cos - second.raw_cos;
        (top.raw_cos >= 0.45 && disc_margin >= 0.06 && raw_margin >= 0.05 && top.as_norm >= 0.9)
            .then_some(top.cluster_index)
    } else {
        let (top, second) = (ranked[0], ranked[1]);
        if is_cocktail_overlap(top, second, voices) {
            return None;
        }
        let disc_margin = top.disc_cos - second.disc_cos;
        let raw_margin = top.raw_cos - second.raw_cos;
        (top.raw_cos >= 0.42 && disc_margin >= 0.04 && raw_margin >= 0.04 && top.as_norm >= 0.8)
            .then_some(top.cluster_index)
    }
}

fn decide_short_turn(
    ranked: &[ClusterMatch],
    turn_start_ms: u64,
    prev_remote: Option<(usize, u64)>,
    voices: &ClusteredVoices,
) -> Option<usize> {
    let cont_cluster = prev_remote
        .filter(|&(_, prev_end)| turn_start_ms.saturating_sub(prev_end) <= CONTINUITY_GAP_MS)
        .map(|(c, _)| c);

    let mut adjusted: Vec<(f32, ClusterMatch)> = ranked
        .iter()
        .copied()
        .map(|m| {
            let bonus = if cont_cluster == Some(m.cluster_index) && m.raw_cos >= 0.48 {
                0.03
            } else {
                0.0
            };
            (m.disc_cos + bonus, m)
        })
        .collect();
    adjusted.sort_by(|a, b| b.0.total_cmp(&a.0));

    let (top_adj, top) = adjusted[0];
    let (sec_adj, second) = adjusted[1];
    if is_cocktail_overlap(top, second, voices) {
        return None;
    }
    let min_raw = if cont_cluster == Some(top.cluster_index) {
        0.48
    } else {
        0.54
    };
    let min_margin = if cont_cluster == Some(top.cluster_index) {
        0.09
    } else {
        0.12
    };
    (top.raw_cos >= min_raw && (top_adj - sec_adj) >= min_margin && top.as_norm >= 1.1)
        .then_some(top.cluster_index)
}

fn is_cocktail_overlap(top: ClusterMatch, second: ClusterMatch, voices: &ClusteredVoices) -> bool {
    let raw_margin = top.raw_cos - second.raw_cos;
    if second.raw_cos >= 0.48 && raw_margin < 0.11 {
        return true;
    }
    let p = voices
        .raw_centroid_cosine(top.cluster_index, second.cluster_index)
        .clamp(0.0, 0.95);
    let ortho_denom = (1.0 - p * p).max(0.04).sqrt();
    let ortho_proj = (second.raw_cos - top.raw_cos * p) / ortho_denom;
    if ortho_proj < 0.22 {
        return false;
    }
    let residual_norm = (1.0 - (top.raw_cos * top.raw_cos).min(0.99)).sqrt();
    let partial_corr = ortho_proj / residual_norm;
    partial_corr >= 0.50
}

#[allow(clippy::too_many_arguments)]
fn try_split_bimodal_entry(
    entry: &TranscriptEntry,
    words: &[WordTiming],
    mic_spans: &[Interval],
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<[(TranscriptEntry, usize); 2]> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if !(MIN_SPLIT_ENTRY_MS..=MAX_SPLIT_ENTRY_MS).contains(&dur_ms) {
        return None;
    }
    if overlap_ms(Interval::new(entry.start_ms, entry.end_ms), mic_spans) * 3 >= dur_ms {
        return None;
    }

    if words.len() >= 2 {
        return try_split_timed_words(entry, words, voices, embedder, wav, cache);
    }
    try_split_wordless(entry, voices, embedder, wav, cache)
}

fn try_split_timed_words(
    entry: &TranscriptEntry,
    words: &[WordTiming],
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<[(TranscriptEntry, usize); 2]> {
    let mid_ms = entry.start_ms / 2 + entry.end_ms / 2;
    let mut candidates: Vec<(i64, usize, u64)> = Vec::new();
    for cut in 1..words.len() {
        let prev_end = words[cut - 1].end_ms;
        let next_start = words[cut].start_ms.max(prev_end);
        let cut_ms = prev_end / 2 + next_start / 2;
        if cut_ms.saturating_sub(entry.start_ms) < MIN_SPLIT_HALF_MS
            || entry.end_ms.saturating_sub(cut_ms) < MIN_SPLIT_HALF_MS
        {
            continue;
        }
        let pause = next_start.saturating_sub(prev_end) as i64;
        let trimmed = words[cut - 1]
            .text
            .trim_end_matches(['"', '\'', ')', ']', '\u{201d}', '\u{2019}']);
        let punct = if trimmed.ends_with(['.', '?', '!', '。', '？', '！']) {
            500_i64
        } else if trimmed.ends_with([',', ';', ':', '，', '；', '：']) {
            250_i64
        } else {
            0
        };
        let center_penalty = (cut_ms.abs_diff(mid_ms) / 4) as i64;
        candidates.push((pause + punct - center_penalty, cut, cut_ms));
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));

    let mut tried_ms: Vec<u64> = Vec::with_capacity(3);
    for (_, cut, cut_ms) in candidates {
        if tried_ms.iter().any(|&prev| prev.abs_diff(cut_ms) < 250) {
            continue;
        }
        tried_ms.push(cut_ms);
        let left_end = words[cut - 1]
            .end_ms
            .max(entry.start_ms + MIN_SPLIT_HALF_MS)
            .min(cut_ms);
        let right_start = words[cut]
            .start_ms
            .min(entry.end_ms.saturating_sub(MIN_SPLIT_HALF_MS))
            .max(cut_ms);
        if let Some((c_left, c_right)) = verify_bimodal_halves(
            (entry.start_ms, left_end),
            (right_start, entry.end_ms),
            voices,
            embedder,
            wav,
            cache,
        ) {
            let (left, right) = split_entries_at_cut(words, cut);
            return Some([(left, c_left), (right, c_right)]);
        }
        if tried_ms.len() >= 3 {
            break;
        }
    }
    None
}

fn try_split_wordless(
    entry: &TranscriptEntry,
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<[(TranscriptEntry, usize); 2]> {
    let samples = read_samples(wav, entry.start_ms, entry.end_ms)?;
    let mid_ms = entry.start_ms / 2 + entry.end_ms / 2;
    let (voiced_start, voiced_end, switch_ms) =
        voiced_handoff_bounds(&samples, entry.start_ms, entry.end_ms, mid_ms)?;
    if switch_ms.saturating_sub(voiced_start) < MIN_SPLIT_HALF_MS
        || voiced_end.saturating_sub(switch_ms) < MIN_SPLIT_HALF_MS
    {
        return None;
    }
    let voiced_dur = voiced_end.saturating_sub(voiced_start);
    let frac = (switch_ms.saturating_sub(voiced_start)) as f64 / (voiced_dur as f64);
    let (left_text, right_text) = split_text_at_handoff(&entry.text, frac)?;
    let (c_left, c_right) = verify_bimodal_halves(
        (voiced_start, switch_ms),
        (switch_ms, voiced_end),
        voices,
        embedder,
        wav,
        cache,
    )?;
    let cut_ms = switch_ms.clamp(entry.start_ms + 1, entry.end_ms - 1);
    Some([
        (
            TranscriptEntry::new(MeetingSource::System, entry.start_ms, cut_ms, left_text),
            c_left,
        ),
        (
            TranscriptEntry::new(MeetingSource::System, cut_ms, entry.end_ms, right_text),
            c_right,
        ),
    ])
}

fn verify_bimodal_halves(
    left_span: (u64, u64),
    right_span: (u64, u64),
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<(usize, usize)> {
    let left_emb = embed_half_span(embedder, wav, cache, left_span.0, left_span.1)?;
    let right_emb = embed_half_span(embedder, wav, cache, right_span.0, right_span.1)?;
    let left_ranked = voices.rank(&left_emb);
    let right_ranked = voices.rank(&right_emb);
    if left_ranked.len() < 2 || right_ranked.len() < 2 {
        return None;
    }
    let (l_top, r_top) = (left_ranked[0], right_ranked[0]);
    if l_top.cluster_index == r_top.cluster_index {
        return None;
    }
    let pair_cos = voices
        .raw_centroid_cosine(l_top.cluster_index, r_top.cluster_index)
        .max(0.0);
    let max_half_cos = ((0.90 + pair_cos) * 0.5 + 0.06).clamp(0.55, 0.80);
    if left_emb.cosine(&right_emb) >= max_half_cos {
        return None;
    }
    if is_cocktail_overlap(l_top, left_ranked[1], voices)
        || is_cocktail_overlap(r_top, right_ranked[1], voices)
    {
        return None;
    }
    let l_vs_r = left_ranked
        .iter()
        .find(|m| m.cluster_index == r_top.cluster_index)?;
    let r_vs_l = right_ranked
        .iter()
        .find(|m| m.cluster_index == l_top.cluster_index)?;
    let left_ok =
        l_top.raw_cos >= 0.48 && l_top.as_norm >= 1.1 && (l_top.disc_cos - l_vs_r.disc_cos) >= 0.12;
    let right_ok =
        r_top.raw_cos >= 0.48 && r_top.as_norm >= 1.1 && (r_top.disc_cos - r_vs_l.disc_cos) >= 0.12;
    (left_ok && right_ok).then_some((l_top.cluster_index, r_top.cluster_index))
}

fn embed_half_span(
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    start_ms: u64,
    end_ms: u64,
) -> Option<Embedding> {
    if end_ms.saturating_sub(start_ms) >= 1_200
        && let Some((emb, stats)) = cache.embed_span(embedder, wav, start_ms, end_ms)
        && stats.rms >= 1.5e-4
        && stats.voiced_ratio >= 0.80
    {
        return Some(emb);
    }
    let (emb, stats) = cache.embed_short_padded(embedder, wav, start_ms, end_ms)?;
    (stats.rms >= 1.5e-4 && stats.voiced_ratio >= 0.22).then_some(emb)
}

fn read_samples(wav: &mut WavSpanReader, start_ms: u64, end_ms: u64) -> Option<Vec<f32>> {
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

fn raw_microphone_spans(entries: &[TranscriptEntry]) -> Vec<Interval> {
    let mut mic: Vec<Interval> = entries
        .iter()
        .filter(|e| e.source == MeetingSource::Microphone && e.end_ms > e.start_ms)
        .map(|e| Interval::new(e.start_ms, e.end_ms))
        .collect();
    mic.sort_by_key(|iv| (iv.start_ms(), iv.end_ms()));
    let mut merged: Vec<Interval> = Vec::with_capacity(mic.len());
    for iv in mic {
        match merged.last_mut() {
            Some(last) if iv.start_ms() <= last.end_ms() => {
                *last = Interval::new(last.start_ms(), last.end_ms().max(iv.end_ms()));
            }
            _ => merged.push(iv),
        }
    }
    merged
}

pub(super) fn overlap_ms(span: Interval, others: &[Interval]) -> u64 {
    let mut total = 0_u64;
    for iv in others {
        if iv.end_ms() <= span.start_ms() {
            continue;
        }
        if iv.start_ms() >= span.end_ms() {
            break;
        }
        let s = span.start_ms().max(iv.start_ms());
        let e = span.end_ms().min(iv.end_ms());
        total += e.saturating_sub(s);
    }
    total
}

fn longest_clean_subspan(span: Interval, exclusions: &[Interval]) -> Option<Interval> {
    let mut pieces = vec![span];
    for ex in exclusions {
        if ex.end_ms() <= span.start_ms() {
            continue;
        }
        if ex.start_ms() >= span.end_ms() {
            break;
        }
        let mut next = Vec::with_capacity(pieces.len() + 1);
        for p in pieces {
            if ex.end_ms() <= p.start_ms() || ex.start_ms() >= p.end_ms() {
                next.push(p);
                continue;
            }
            if ex.start_ms() > p.start_ms() {
                next.push(Interval::new(p.start_ms(), ex.start_ms()));
            }
            if ex.end_ms() < p.end_ms() {
                next.push(Interval::new(ex.end_ms(), p.end_ms()));
            }
        }
        pieces = next;
    }
    pieces
        .into_iter()
        .max_by_key(|p| p.end_ms().saturating_sub(p.start_ms()))
}
