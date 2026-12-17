//! Multi-turn resegmentation for remote entries that hold several sequential
//! speaker turns (`A -> B -> A -> B`), where no single bimodal cut leaves two
//! single-voice halves and the whole entry would otherwise abstain to `Them`.
//!
//! Sliding-window voice scores pick turn boundaries by Viterbi with a fixed
//! speaker-change penalty; every resulting turn must then independently pass
//! the standard per-turn margins, or the entry stays unsplit and unlabeled.

use std::time::Instant;

use super::super::campplus::CampPlus;
use super::super::evidence::Interval;
use super::super::handoff::split_text_at_handoff;
use super::super::voiceprints::{SessionVoiceCache, WavSpanReader};
use super::cluster::ClusteredVoices;
use super::resegment::{MAX_SPLIT_ENTRY_MS, MIN_SPLIT_HALF_MS, overlap_ms, score_turn};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingSource, TranscriptEntry};

/// Minimum entry duration inspected for multi-turn splitting (two short turns).
const MIN_MULTI_ENTRY_MS: u64 = 2_400;
/// Sliding scoring window length.
const WINDOW_MS: u64 = 1_200;
/// Sliding scoring window hop.
const HOP_MS: u64 = 200;
/// Viterbi cost for each speaker change, in discriminative-cosine units summed
/// over `HOP_MS` windows (`0.6` per change at a `100 ms` hop).
const SWITCH_PENALTY: f32 = 0.3;
/// Maximum sliding windows scored per entry (`20 s` at a `200 ms` hop).
pub(super) const MAX_WINDOWS: usize = 96;
/// Step between candidate cuts while refining a boundary.
const REFINE_STEP_MS: u64 = 100;
/// Maximum turns produced from one entry.
const MAX_TURNS: usize = 6;
/// Search radius around each smoothed boundary during refinement.
const REFINE_RADIUS_MS: u64 = 600;
/// One-sided window length used to refine a boundary.
const REFINE_SIDE_MS: u64 = 1_000;
/// Inner trim applied at each turn boundary before verifying the turn's voice.
const VERIFY_TRIM_MS: u64 = 150;

/// An entry the main resegmentation pass left unlabeled, at `out_pos` in its
/// output, with the continuity context it was scored with.
pub(super) struct Abstained {
    pub(super) out_pos: usize,
    pub(super) entry_idx: usize,
    pub(super) prev_remote: Option<(usize, u64)>,
}

/// Read-only inputs shared by every multi-turn retry.
pub(super) struct MultiTurnContext<'a> {
    pub(super) entries: &'a [TranscriptEntry],
    pub(super) entry_words: &'a [Vec<WordTiming>],
    pub(super) mic_spans: &'a [Interval],
    pub(super) voices: &'a ClusteredVoices,
    pub(super) embedder: &'a CampPlus,
}

/// Retries `abstained` entries (in timeline order) as multi-turn exchanges
/// until `deadline`, then splices every accepted split back in place.
pub(super) fn splice_multi_turns(
    ctx: &MultiTurnContext<'_>,
    abstained: &[Abstained],
    out_entries: &mut Vec<TranscriptEntry>,
    assignments: &mut Vec<Option<usize>>,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    deadline: Instant,
) {
    let mut accepted: Vec<(usize, Vec<(TranscriptEntry, usize)>)> = Vec::new();
    for item in abstained {
        if Instant::now() >= deadline || crate::desktop::process_exit::quitting() {
            break;
        }
        let entry = &ctx.entries[item.entry_idx];
        let words = ctx
            .entry_words
            .get(item.entry_idx)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        // A split immediately before this entry is its nearest labeled neighbor.
        let prev_remote = match accepted.last() {
            Some((pos, turns)) if pos + 1 == item.out_pos => {
                turns.last().map(|(turn, c)| (*c, turn.end_ms))
            }
            _ => item.prev_remote,
        };
        if let Some(turns) = try_split_multi_turn(
            entry,
            words,
            ctx.mic_spans,
            prev_remote,
            ctx.voices,
            ctx.embedder,
            wav,
            cache,
            deadline,
        ) {
            accepted.push((item.out_pos, turns));
        }
    }
    if accepted.is_empty() {
        return;
    }
    let old_entries = std::mem::take(out_entries);
    let old_assignments = std::mem::take(assignments);
    let mut next = accepted.into_iter().peekable();
    for (pos, (entry, assigned)) in old_entries.into_iter().zip(old_assignments).enumerate() {
        if let Some((_, turns)) = next.next_if(|(at, _)| *at == pos) {
            for (turn, c) in turns {
                out_entries.push(turn);
                assignments.push(Some(c));
            }
        } else {
            out_entries.push(entry);
            assignments.push(assigned);
        }
    }
}

/// Splits `entry` into two or more sequential single-speaker turns, each
/// assigned a cluster, or returns `None` when any turn fails verification.
#[allow(clippy::too_many_arguments)]
fn try_split_multi_turn(
    entry: &TranscriptEntry,
    words: &[WordTiming],
    mic_spans: &[Interval],
    prev_remote: Option<(usize, u64)>,
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    deadline: Instant,
) -> Option<Vec<(TranscriptEntry, usize)>> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if !(MIN_MULTI_ENTRY_MS..=MAX_SPLIT_ENTRY_MS).contains(&dur_ms) {
        return None;
    }
    if overlap_ms(Interval::new(entry.start_ms, entry.end_ms), mic_spans) * 3 >= dur_ms {
        return None;
    }

    let turns = window_turns(entry, voices, embedder, wav, cache, deadline)?;
    if turns.len() < 2 || turns.len() > MAX_TURNS {
        return None;
    }

    let mut prev = prev_remote;
    let mut assigned = Vec::with_capacity(turns.len());
    for (i, &(start_ms, end_ms, cluster)) in turns.iter().enumerate() {
        let mut probe = (start_ms, end_ms);
        if i > 0 && probe.1.saturating_sub(probe.0 + VERIFY_TRIM_MS) >= MIN_SPLIT_HALF_MS {
            probe.0 += VERIFY_TRIM_MS;
        }
        if i + 1 < turns.len()
            && probe
                .1
                .saturating_sub(VERIFY_TRIM_MS)
                .saturating_sub(probe.0)
                >= MIN_SPLIT_HALF_MS
        {
            probe.1 -= VERIFY_TRIM_MS;
        }
        let sub = TranscriptEntry::new(MeetingSource::System, probe.0, probe.1, entry.text.clone());
        let verified = score_turn(&sub, mic_spans, prev, voices, embedder, wav, cache)?;
        if verified != cluster {
            return None;
        }
        prev = Some((cluster, end_ms));
        assigned.push(cluster);
    }

    let pieces = if words.len() >= 2 {
        split_timed_words(words, &turns)?
    } else {
        split_untimed_text(entry, &turns)?
    };
    Some(pieces.into_iter().zip(assigned).collect())
}

/// Scores sliding windows against every cluster and returns `(start, end,
/// cluster)` turns covering the entry, each at least `MIN_SPLIT_HALF_MS` long.
fn window_turns(
    entry: &TranscriptEntry,
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    deadline: Instant,
) -> Option<Vec<(u64, u64, usize)>> {
    let num_clusters = voices.profiles.len();
    let mut starts = Vec::new();
    let mut costs: Vec<Vec<f32>> = Vec::new();
    let mut start_ms = entry.start_ms;
    while start_ms + WINDOW_MS <= entry.end_ms && starts.len() < MAX_WINDOWS {
        if Instant::now() >= deadline || crate::desktop::process_exit::quitting() {
            return None;
        }
        let mut cost = vec![0.0_f32; num_clusters];
        if let Some((emb, stats)) = cache.embed_span(embedder, wav, start_ms, start_ms + WINDOW_MS)
            && stats.rms >= 1.5e-4
            && stats.voiced_ratio >= 0.5
            && stats.peak < 0.998
        {
            let ranked = voices.rank(&emb);
            let best = ranked.iter().map(|m| m.disc_cos).fold(f32::MIN, f32::max);
            for m in ranked {
                cost[m.cluster_index] = best - m.disc_cos;
            }
        }
        starts.push(start_ms);
        costs.push(cost);
        start_ms += HOP_MS;
    }
    if costs.len() < 2 {
        return None;
    }

    let path = viterbi(&costs, num_clusters)?;
    let mut turns: Vec<(u64, u64, usize)> = Vec::new();
    for (i, &cluster) in path.iter().enumerate() {
        match turns.last_mut() {
            Some(last) if last.2 == cluster => {}
            Some(last) => {
                let boundary = starts[i] + WINDOW_MS / 2 - HOP_MS / 2;
                last.1 = boundary;
                turns.push((boundary, entry.end_ms, cluster));
            }
            None => turns.push((entry.start_ms, entry.end_ms, cluster)),
        }
    }
    refine_boundaries(&mut turns, voices, embedder, wav, cache, deadline);
    turns
        .iter()
        .all(|&(s, e, _)| e.saturating_sub(s) >= MIN_SPLIT_HALF_MS)
        .then_some(turns)
}

/// Moves each smoothed boundary to the nearby cut where one-sided windows
/// best separate the outgoing and incoming voices, undoing the centered
/// windows' smear toward whichever voice dominates a mixed window.
fn refine_boundaries(
    turns: &mut [(u64, u64, usize)],
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    deadline: Instant,
) {
    for k in 1..turns.len() {
        let (prev_start, boundary, out_c) = turns[k - 1];
        let (_, next_end, in_c) = turns[k];
        let lo = (prev_start + MIN_SPLIT_HALF_MS).max(boundary.saturating_sub(REFINE_RADIUS_MS));
        let hi = next_end
            .saturating_sub(MIN_SPLIT_HALF_MS)
            .min(boundary + REFINE_RADIUS_MS);
        let mut best: Option<(f32, u64)> = None;
        let mut cut = lo;
        while cut <= hi {
            if Instant::now() >= deadline || crate::desktop::process_exit::quitting() {
                return;
            }
            let left = side_margin(
                (cut.saturating_sub(REFINE_SIDE_MS).max(prev_start), cut),
                out_c,
                in_c,
                voices,
                embedder,
                wav,
                cache,
            );
            let right = side_margin(
                (cut, (cut + REFINE_SIDE_MS).min(next_end)),
                in_c,
                out_c,
                voices,
                embedder,
                wav,
                cache,
            );
            if let (Some(l), Some(r)) = (left, right)
                && best.is_none_or(|(score, _)| l + r > score)
            {
                best = Some((l + r, cut));
            }
            cut += REFINE_STEP_MS;
        }
        if let Some((_, cut)) = best {
            turns[k - 1].1 = cut;
            turns[k].0 = cut;
        }
    }
}

/// `disc(want) - disc(other)` for the voice in `span`, if it is voiced.
fn side_margin(
    span: (u64, u64),
    want: usize,
    other: usize,
    voices: &ClusteredVoices,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<f32> {
    let (emb, stats) = cache.embed_span(embedder, wav, span.0, span.1)?;
    if stats.rms < 1.5e-4 || stats.voiced_ratio < 0.5 {
        return None;
    }
    let ranked = voices.rank(&emb);
    let disc = |c: usize| {
        ranked
            .iter()
            .find(|m| m.cluster_index == c)
            .map(|m| m.disc_cos)
    };
    Some(disc(want)? - disc(other)?)
}

/// Minimum-cost cluster path over window costs with `SWITCH_PENALTY` per change.
fn viterbi(costs: &[Vec<f32>], num_clusters: usize) -> Option<Vec<usize>> {
    if num_clusters == 0 {
        return None;
    }
    let mut total = costs.first()?.clone();
    let mut back: Vec<Vec<usize>> = Vec::with_capacity(costs.len());
    back.push((0..num_clusters).collect());
    for cost in &costs[1..] {
        let (best_prev, best_total) = total
            .iter()
            .copied()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let mut next = vec![0.0_f32; num_clusters];
        let mut from = vec![0_usize; num_clusters];
        for c in 0..num_clusters {
            let (src, base) = if total[c] <= best_total + SWITCH_PENALTY {
                (c, total[c])
            } else {
                (best_prev, best_total + SWITCH_PENALTY)
            };
            next[c] = base + cost[c];
            from[c] = src;
        }
        total = next;
        back.push(from);
    }
    let (mut c, _) = total
        .iter()
        .copied()
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let mut path = vec![0_usize; costs.len()];
    for i in (0..costs.len()).rev() {
        path[i] = c;
        c = back[i][c];
    }
    Some(path)
}

/// Assigns timed words to turns by word midpoint; every turn needs a word.
fn split_timed_words(
    words: &[WordTiming],
    turns: &[(u64, u64, usize)],
) -> Option<Vec<TranscriptEntry>> {
    let mut groups: Vec<Vec<&WordTiming>> = vec![Vec::new(); turns.len()];
    for word in words {
        let mid = word.start_ms / 2 + word.end_ms / 2;
        let idx = turns
            .iter()
            .position(|&(_, end, _)| mid < end)
            .unwrap_or(turns.len() - 1);
        groups[idx].push(word);
    }
    let mut out: Vec<TranscriptEntry> = Vec::with_capacity(turns.len());
    for group in groups {
        let first = group.first()?;
        let start_ms = first.start_ms;
        let end_ms = group
            .iter()
            .map(|w| w.end_ms)
            .max()
            .unwrap_or(start_ms)
            .max(start_ms + 1);
        let text =
            crate::transcription::cjk_spacing::join_pieces(group.iter().map(|w| w.text.as_str()));
        if let Some(prev) = out.last_mut()
            && prev.end_ms > start_ms
        {
            prev.end_ms = start_ms.max(prev.start_ms);
        }
        out.push(TranscriptEntry::new(
            MeetingSource::System,
            start_ms,
            end_ms,
            text,
        ));
    }
    Some(out)
}

/// Splits untimed text at clause boundaries nearest each turn's time fraction.
fn split_untimed_text(
    entry: &TranscriptEntry,
    turns: &[(u64, u64, usize)],
) -> Option<Vec<TranscriptEntry>> {
    let mut out = Vec::with_capacity(turns.len());
    let mut rest = entry.text.trim().to_owned();
    for (i, &(start_ms, end_ms, _)) in turns.iter().enumerate() {
        if i + 1 == turns.len() {
            out.push(TranscriptEntry::new(
                MeetingSource::System,
                start_ms,
                end_ms,
                rest,
            ));
            break;
        }
        let span = entry.end_ms.saturating_sub(start_ms).max(1);
        let frac = end_ms.saturating_sub(start_ms) as f64 / span as f64;
        let (left, right) = split_text_at_handoff(&rest, frac)?;
        out.push(TranscriptEntry::new(
            MeetingSource::System,
            start_ms,
            end_ms,
            left,
        ));
        rest = right;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::viterbi;

    #[test]
    fn viterbi_tracks_sustained_changes_and_ignores_single_window_blips() {
        let a = vec![0.0, 0.3];
        let b = vec![0.3, 0.0];
        let mut costs = vec![a.clone(); 6];
        costs.push(b.clone());
        costs.extend(vec![a.clone(); 6]);
        costs.extend(vec![b.clone(); 6]);
        let path = viterbi(&costs, 2).unwrap();
        assert!(path[..13].iter().all(|&c| c == 0), "{path:?}");
        assert!(path[13..].iter().all(|&c| c == 1), "{path:?}");
    }
}
