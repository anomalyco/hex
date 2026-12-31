//! Purity-filtered seed extraction on `<meeting>/system.wav` for audio-only
//! speaker diarization.
//!
//! Seeds come strictly from clean solo remote stretches (`1.5 s ..= 4.0 s`)
//! free of local-microphone overlap and passing half-window self-similarity
//! (`cos(left_half, right_half) >= 0.60`). Short backchannels (`< 1.5 s`),
//! crosstalk, and mid-window speaker switches never mint clusters.
//!
//! Biometric privacy invariant: [`Seed`] holds its [`Embedding`] strictly in
//! RAM, implements neither `Serialize` nor `Debug`, and zeroizes on drop.

use std::time::Instant;

use zeroize::Zeroize;

use super::super::campplus::{CampPlus, Embedding};
use super::super::evidence::{Interval, ParticipantKey};
use super::super::voiceprints::{SessionVoiceCache, WavSpanReader};
use crate::meeting::{MeetingSource, TranscriptEntry};

/// Minimum duration of a solo remote stretch eligible to seed clustering.
pub(super) const MIN_SEED_MS: u64 = 1_500;
/// Maximum duration of a single seed window; longer stretches tile evenly.
pub(super) const MAX_SEED_MS: u64 = 4_000;
/// Target tile duration when subdividing long monologues (`> 4.0 s`).
const TARGET_TILE_MS: u64 = 2_400;
/// Maximum pause bridged when joining short consecutive ASR fragments.
const MERGE_PAUSE_MS: u64 = 300;

/// Guard margin around local microphone turns excluded from remote seeding.
const MIC_BLEED_GUARD_MS: u64 = 150;
/// Minimum cosine similarity between left and right halves of a seed window.
pub(super) const HALF_COSINE_MIN: f32 = 0.60;
/// Upper bound on candidate seed windows evaluated per pass.
const MAX_CANDIDATE_WINDOWS: usize = 280;

/// Calibrated unambiguous solo floor hold from a call-app adapter, if any,
/// used strictly to attach cannot-link constraints between distinct holders.
#[derive(Clone, Copy)]
pub(in crate::meeting::speakers) struct SoloFloorHold {
    pub(in crate::meeting::speakers) span: Interval,
    pub(in crate::meeting::speakers) holder: ParticipantKey,
}

/// One purity-verified acoustic seed window held strictly in RAM.
pub(super) struct Seed {
    pub(super) span: Interval,
    pub(super) embedding: Embedding,
    pub(super) half_cosine: f32,
    pub(super) floor_holder: Option<ParticipantKey>,
}

impl Drop for Seed {
    fn drop(&mut self) {
        self.half_cosine.zeroize();
    }
}

/// Counts candidate seed windows from transcript timestamps alone without
/// touching `system.wav`, used by live cadence gating.
pub(super) fn count_candidate_windows(entries: &[TranscriptEntry]) -> usize {
    candidate_windows(entries).len()
}

/// Extracts purity-verified [`Seed`]s from `<meeting>/system.wav`, and whether
/// `deadline` passed before every window was tried.
pub(super) fn extract_seeds(
    entries: &[TranscriptEntry],
    floor_holds: &[SoloFloorHold],
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    deadline: Instant,
) -> (Vec<Seed>, bool) {
    let windows = candidate_windows(entries);
    if windows.is_empty() {
        return (Vec::new(), false);
    }
    let take = windows.len().min(MAX_CANDIDATE_WINDOWS);
    let mut seeds = Vec::with_capacity(take);
    let mut cut_short = false;

    for step in 0..take {
        if crate::desktop::process_exit::quitting() {
            break;
        }
        if Instant::now() >= deadline {
            cut_short = true;
            break;
        }
        let idx = if take == 1 {
            0
        } else {
            step * (windows.len() - 1) / (take - 1)
        };
        let span = windows[idx];
        let (start_ms, end_ms) = (span.start_ms(), span.end_ms());
        if !wav.covers_ms(end_ms) {
            continue;
        }
        let Some((embedding, stats)) = cache.embed_span(embedder, wav, start_ms, end_ms) else {
            continue;
        };
        if stats.rms < 2e-4 || stats.voiced_ratio < 0.35 || stats.peak >= 0.995 {
            continue;
        }
        let mid_ms = start_ms + (end_ms - start_ms) / 2;
        let Some(left_emb) = embed_half(embedder, wav, cache, start_ms, mid_ms) else {
            continue;
        };
        let Some(right_emb) = embed_half(embedder, wav, cache, mid_ms, end_ms) else {
            continue;
        };
        let half_cosine = left_emb.cosine(&right_emb);
        if half_cosine < HALF_COSINE_MIN {
            continue;
        }
        let floor_holder = unambiguous_floor_holder(span, floor_holds);
        seeds.push(Seed {
            span,
            embedding,
            half_cosine,
            floor_holder,
        });
    }
    (seeds, cut_short)
}

fn embed_half(
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    start_ms: u64,
    end_ms: u64,
) -> Option<Embedding> {
    if let Some((emb, stats)) = cache.embed_span(embedder, wav, start_ms, end_ms)
        && stats.rms >= 1.5e-4
        && stats.voiced_ratio >= 0.28
    {
        return Some(emb);
    }
    let (emb, stats) = cache.embed_short_padded(embedder, wav, start_ms, end_ms)?;
    (stats.rms >= 1.5e-4 && stats.voiced_ratio >= 0.22).then_some(emb)
}

pub(super) fn local_mic_exclusions(entries: &[TranscriptEntry]) -> Vec<Interval> {
    let mut mic: Vec<Interval> = entries
        .iter()
        .filter(|e| e.source == MeetingSource::Microphone && e.end_ms > e.start_ms)
        .map(|e| {
            Interval::new(
                e.start_ms.saturating_sub(MIC_BLEED_GUARD_MS),
                e.end_ms + MIC_BLEED_GUARD_MS,
            )
        })
        .collect();
    mic.sort_by_key(|iv| (iv.start_ms(), iv.end_ms()));
    let mut merged: Vec<Interval> = Vec::with_capacity(mic.len());
    for iv in mic {
        match merged.last_mut() {
            Some(last) if iv.start_ms() <= last.end_ms() + MERGE_PAUSE_MS => {
                *last = Interval::new(last.start_ms(), last.end_ms().max(iv.end_ms()));
            }
            _ => merged.push(iv),
        }
    }
    merged
}

fn candidate_windows(entries: &[TranscriptEntry]) -> Vec<Interval> {
    let mic_exclusions = local_mic_exclusions(entries);
    let mut remote: Vec<Interval> = entries
        .iter()
        .filter(|e| {
            e.source == MeetingSource::System && e.end_ms > e.start_ms && !e.text.trim().is_empty()
        })
        .map(|e| Interval::new(e.start_ms, e.end_ms))
        .collect();
    remote.sort_by_key(|iv| (iv.start_ms(), iv.end_ms()));

    // Merge pauses < 300 ms while building a seed-sized stretch; always split
    // pauses >= 600 ms or once the current stretch has reached MIN_SEED_MS so
    // back-to-back turns by different speakers keep their ASR boundary.
    let mut stretches: Vec<Interval> = Vec::with_capacity(remote.len());
    for iv in remote {
        match stretches.last_mut() {
            Some(last) => {
                let gap = iv.start_ms().saturating_sub(last.end_ms());
                let cur_dur = last.end_ms().saturating_sub(last.start_ms());
                if gap < MERGE_PAUSE_MS && cur_dur < MIN_SEED_MS {
                    *last = Interval::new(last.start_ms(), last.end_ms().max(iv.end_ms()));
                } else {
                    stretches.push(iv);
                }
            }
            None => stretches.push(iv),
        }
    }

    let mut windows = Vec::new();
    for stretch in stretches {
        for solo in subtract_exclusions(stretch, &mic_exclusions) {
            let dur = solo.end_ms().saturating_sub(solo.start_ms());
            if dur < MIN_SEED_MS {
                continue;
            }
            tile_solo_stretch(solo, &mut windows);
        }
    }
    windows
}

fn subtract_exclusions(span: Interval, exclusions: &[Interval]) -> Vec<Interval> {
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
        if pieces.is_empty() {
            break;
        }
    }
    pieces
}

fn tile_solo_stretch(solo: Interval, out: &mut Vec<Interval>) {
    let start = solo.start_ms();
    let dur = solo.end_ms().saturating_sub(start);
    if dur <= MAX_SEED_MS {
        out.push(solo);
        return;
    }
    let mut tiles = (dur / TARGET_TILE_MS).max(1);
    while dur / tiles > MAX_SEED_MS {
        tiles += 1;
    }
    while tiles > 1 && dur / tiles < MIN_SEED_MS {
        tiles -= 1;
    }
    for t in 0..tiles {
        let s = start + dur * t / tiles;
        let e = if t + 1 == tiles {
            solo.end_ms()
        } else {
            start + dur * (t + 1) / tiles
        };
        if e.saturating_sub(s) >= MIN_SEED_MS {
            out.push(Interval::new(s, e));
        }
    }
}

fn unambiguous_floor_holder(span: Interval, holds: &[SoloFloorHold]) -> Option<ParticipantKey> {
    if holds.is_empty() {
        return None;
    }
    let dur = span.end_ms().saturating_sub(span.start_ms());
    if dur == 0 {
        return None;
    }
    let mut matched: Option<(ParticipantKey, u64)> = None;
    for hold in holds {
        let ov_start = span.start_ms().max(hold.span.start_ms());
        let ov_end = span.end_ms().min(hold.span.end_ms());
        if ov_end <= ov_start {
            continue;
        }
        let ov = ov_end - ov_start;
        match &mut matched {
            None => matched = Some((hold.holder, ov)),
            Some((who, total)) if *who == hold.holder => *total += ov,
            Some(_) => return None,
        }
    }
    matched
        .filter(|&(_, cov)| cov * 100 >= dur * 85)
        .map(|(who, _)| who)
}
