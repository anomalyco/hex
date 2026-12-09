//! Ring-first speaker attribution gates, dominant-floor blip tiebreaks,
//! acoustic sandwich verification, local-microphone floor overlap index,
//! release-tail carryover guards, and smooth duration-conditioned curves.

#[cfg(test)]
use super::super::evidence::Evidence;
use super::super::evidence::{Interval, ParticipantKey};
#[cfg(test)]
use super::super::floor::Roster;
use super::super::floor::{Floor, State};
use super::super::resolve::{Attribution, CONTINUOUS_GAP_MS, Said, Why, WhyNot};
use super::Embedding;
use super::bank::VoiceBank;
use super::{
    MIN_LOCAL_OVERLAP_TURN_MS, MIN_RING_SUPPORTED_MS, MIN_SOLO_RING_MS, MIN_ZERO_RING_TURN_MS,
};
use crate::meeting::TranscriptEntry;

const DOMINANT_MIN_TURN_MS: u64 = 1_000;
const DOMINANT_SHARE_PCT: u64 = 82;
const MAX_MINORITY_BLIP_MS: u64 = 1_000;
const MAX_SANDWICH_DUR_MS: u64 = 2_500;

/// Pre-indexed trusted floor polls distinguishing clean local-microphone floor
/// overlaps (`holder == Some(local)`) from multi-remote `holder == None` polls.
#[cfg(test)]
pub(super) struct LocalOverlapIndex {
    polls: Vec<(u64, bool, bool)>,
}

#[cfg(test)]
impl LocalOverlapIndex {
    pub(super) fn from_evidence(evidence: &[Evidence], roster: &Roster) -> Self {
        let mut polls = Vec::new();
        for ev in evidence {
            if let Evidence::Floor {
                at_ms,
                holder,
                local_speaking,
                took_ms,
            } = ev
                && *took_ms <= 600
            {
                let local_holder =
                    holder.is_some_and(|h| roster.person(h).is_some_and(|p| p.is_local));
                let multi_remote_conflict = holder.is_none() && *local_speaking;
                polls.push((*at_ms, local_holder, multi_remote_conflict));
            }
        }
        polls.sort_by_key(|p| p.0);
        Self { polls }
    }

    pub(super) fn is_clean_local_overlap(&self, start_ms: u64, end_ms: u64) -> bool {
        let lo = start_ms.saturating_sub(250);
        let hi = end_ms + 250;
        let i0 = self.polls.partition_point(|&(at, _, _)| at < lo);
        let i1 = self.polls.partition_point(|&(at, _, _)| at <= hi);
        let slice = &self.polls[i0..i1];
        !slice.is_empty()
            && slice.iter().any(|&(_, loc, _)| loc)
            && !slice.iter().any(|&(_, _, conflict)| conflict)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct UtteranceSignals {
    pub(super) effective_dur_ms: u64,
    pub(super) vad_expanded_clean: bool,
    pub(super) local_overlap_clean: bool,
    pub(super) unhealthy_mode: bool,
    pub(super) prev_remote: Option<(ParticipantKey, u64)>,
}

struct RankedSummary {
    best_key: ParticipantKey,
    cos_1: f32,
    disc_1: f32,
    z_1: f32,
    second: Option<(ParticipantKey, f32, f32)>,
    disc_2: f32,
    z_2: f32,
    z_margin: f32,
    sparse_penalty: f32,
    has_chan: bool,
    margin: f32,
    disc_margin: f32,
    s2_perp: f32,
    is_cocktail: bool,
    ranked_len: usize,
}

fn summarize_rank(
    emb: &Embedding,
    bank: &VoiceBank,
    (start_ms, end_ms): (u64, u64),
) -> Option<RankedSummary> {
    let ranked = bank.rank(emb);
    let first = *ranked.first()?;
    let (best_key, cos_1, disc_1, z_1) = (first.key, first.raw_cos, first.disc_cos, first.as_norm);
    let second = ranked.get(1).map(|m| (m.key, m.disc_cos, m.as_norm));
    let disc_2 = second.map_or(0.0, |(_, d, _)| d);
    let z_2 = second.map_or(0.0, |(_, _, z)| z);
    let z_margin = second.map_or(2.5, |(_, _, z)| z_1 - z);
    let sparse_penalty = bank
        .profiles
        .iter()
        .find(|p| p.key == best_key)
        .map_or(0.0, |p| p.sparse_penalty());

    let has_chan = bank.has_channel_axis();
    let active_unenrolled = bank.has_active_unenrolled_remote(start_ms, end_ms);
    let impostor_floor = match (has_chan, active_unenrolled) {
        (true, true) => 0.20,
        (true, false) => 0.12,
        (false, true) => 0.30,
        (false, false) => 0.20,
    };
    let eff_disc_2 = disc_2.max(impostor_floor);
    let (margin, disc_margin) = (disc_1 - eff_disc_2, disc_1 - disc_2);

    // Gram-Schmidt orthogonal runner-up projection on debiased space: catches
    // genuine two-speaker cocktails without penalizing single-speaker turns.
    let s2_perp = second.map_or(0.0, |(k2, _, _)| {
        let rho = bank.pair_cosine(best_key, k2).max(0.0);
        let denom = (1.0 - rho * rho).max(1e-3).sqrt();
        (disc_2 - rho * disc_1) / denom
    });
    let is_cocktail = ranked.len() >= 2
        && ((disc_2 >= 0.42 && s2_perp >= 0.37)
            || (disc_1 > 0.42 && disc_2 > 0.42 && disc_margin < 0.12));

    Some(RankedSummary {
        best_key,
        cos_1,
        disc_1,
        z_1,
        second,
        disc_2,
        z_2,
        z_margin,
        sparse_penalty,
        has_chan,
        margin,
        disc_margin,
        s2_perp,
        is_cocktail,
        ranked_len: ranked.len(),
    })
}

/// Computes each remote participant's interpolated floor duration inside
/// `[start_ms, end_ms]` on `raw_heard` (splitting `Handover`, `Onset`, and
/// `Tail` transitions at their poll midpoint so a `k`-poll blip at cadence
/// `dt` measures `k * dt`).
pub(super) fn floor_speaker_durations(
    (start_ms, end_ms): (u64, u64),
    raw_heard: &Floor,
) -> Vec<(ParticipantKey, u64)> {
    if end_ms <= start_ms {
        return Vec::new();
    }
    let (s0, e0) = (start_ms as i64, end_ms as i64);
    let overlap = |a: i64, b: i64| -> u64 { (b.min(e0) - a.max(s0)).max(0) as u64 };
    let mut totals: Vec<(ParticipantKey, u64)> = Vec::new();
    let mut add = |who: ParticipantKey, ms: u64| {
        if ms == 0 {
            return;
        }
        if let Some(slot) = totals.iter_mut().find(|(k, _)| *k == who) {
            slot.1 += ms;
        } else {
            totals.push((who, ms));
        }
    };
    for (s, e, st) in raw_heard.stretches_within(start_ms, end_ms) {
        let mid = s + (e.min(s.saturating_add(2_000)) - s) / 2;
        match st {
            State::Held(w) => add(w, overlap(s, e)),
            State::Handover(a, b) => {
                add(a, overlap(s, mid));
                add(b, overlap(mid, e));
            }
            State::Onset(w) => add(w, overlap(mid, e)),
            State::Tail(w) => add(w, overlap(s, mid)),
            State::Nobody | State::Unknown(_) => {}
        }
    }
    totals
}

/// Returns `(dominant_key, minority_blip_ms)` when one remote speaker actively
/// held the floor across `>= 82%` of `[start_ms, end_ms]` (`>= 1.0 s`) while
/// all other remote floor blips in `[start_ms, end_ms]` total `< 1.0 s`.
pub(super) fn dominant_floor_holder(
    (start_ms, end_ms): (u64, u64),
    (heard, raw_heard): (&Floor, &Floor),
) -> Option<(ParticipantKey, u64)> {
    let dur_ms = end_ms.saturating_sub(start_ms);
    if dur_ms < DOMINANT_MIN_TURN_MS {
        return None;
    }
    let totals = floor_speaker_durations((start_ms, end_ms), raw_heard);
    let &(dom, dom_ms) = totals.iter().max_by_key(|&&(_, ms)| ms)?;
    if dom_ms * 100 < dur_ms * DOMINANT_SHARE_PCT {
        return None;
    }
    let minority_ms: u64 = totals
        .iter()
        .filter(|&&(k, _)| k != dom)
        .map(|&(_, ms)| ms)
        .sum();
    if minority_ms >= MAX_MINORITY_BLIP_MS {
        return None;
    }
    let (s0, e0) = (start_ms as i64, end_ms as i64);
    let active_held_ms: u64 = heard
        .stretches_within(start_ms, end_ms)
        .filter(|&(_, _, st)| st == State::Held(dom))
        .map(|(s, e, _)| (e.min(e0) - s.max(s0)).max(0) as u64)
        .sum();
    (active_held_ms * 2 >= dur_ms).then_some((dom, minority_ms))
}

#[cfg(test)]
pub(super) fn decide_unnamed_speaker(
    (start_ms, end_ms): (u64, u64),
    emb: &Embedding,
    bank: &VoiceBank,
    (heard, raw_heard): (&Floor, &Floor),
    prev_remote: Option<(ParticipantKey, u64)>,
) -> Option<ParticipantKey> {
    let dur_ms = end_ms.saturating_sub(start_ms);
    decide_unnamed_speaker_with_signals(
        (start_ms, end_ms),
        emb,
        bank,
        (heard, raw_heard),
        UtteranceSignals {
            effective_dur_ms: dur_ms,
            prev_remote,
            ..UtteranceSignals::default()
        },
    )
}

pub(super) fn decide_unnamed_speaker_with_signals(
    (start_ms, end_ms): (u64, u64),
    emb: &Embedding,
    bank: &VoiceBank,
    (heard, raw_heard): (&Floor, &Floor),
    signals: UtteranceSignals,
) -> Option<ParticipantKey> {
    let dur_ms = end_ms.saturating_sub(start_ms);
    let eff_dur = signals.effective_dur_ms.max(dur_ms);
    if eff_dur < MIN_SOLO_RING_MS {
        return None;
    }
    let RankedSummary {
        best_key,
        cos_1,
        disc_1,
        z_1,
        second,
        disc_2,
        z_2,
        z_margin,
        sparse_penalty,
        has_chan,
        margin,
        disc_margin,
        s2_perp: _,
        is_cocktail,
        ranked_len,
    } = summarize_rank(emb, bank, (start_ms, end_ms))?;
    if is_cocktail {
        return None;
    }

    if signals.unhealthy_mode {
        if eff_dur < MIN_ZERO_RING_TURN_MS {
            return None;
        }
        let min_disc = if has_chan { 0.30 } else { 0.48 } + sparse_penalty;
        return (cos_1 >= 0.48 + sparse_penalty
            && disc_1 >= min_disc
            && disc_margin >= 0.14
            && margin >= 0.11
            && z_1 >= 2.05
            && z_margin >= 0.85)
            .then_some(best_key);
    }

    let mut ring_speakers = Vec::new();
    let mut push_ring = |w: ParticipantKey| {
        if !ring_speakers.contains(&w) {
            ring_speakers.push(w);
        }
    };
    for st in raw_heard.within(start_ms.saturating_sub(200), end_ms + 200) {
        match st {
            State::Held(w) | State::Onset(w) | State::Tail(w) => push_ring(w),
            State::Handover(a, b) => {
                push_ring(a);
                push_ring(b);
            }
            State::Nobody | State::Unknown(_) => {}
        }
    }

    let mut active_ring_speakers = Vec::new();
    let mut push_active = |w: ParticipantKey| {
        if !active_ring_speakers.contains(&w) {
            active_ring_speakers.push(w);
        }
    };
    for st in heard.within(start_ms, end_ms) {
        match st {
            State::Held(w) | State::Onset(w) => push_active(w),
            State::Handover(a, b) => {
                push_active(a);
                push_active(b);
            }
            State::Tail(_) | State::Nobody | State::Unknown(_) => {}
        }
    }
    let has_handover_nearby = raw_heard
        .within(start_ms.saturating_sub(400), end_ms + 400)
        .any(|st| matches!(st, State::Handover(..)));

    let ring_touches_best = ring_speakers.contains(&best_key);
    let active_contradicts_best = !active_ring_speakers.is_empty() && !ring_touches_best;
    let tau = ((eff_dur.saturating_sub(400)) as f32 / 1_400.0).clamp(0.0, 1.0);

    let max_prev_gap = if signals.local_overlap_clean {
        4_000
    } else {
        1_500
    };
    let turn_bonus = match signals.prev_remote {
        Some((prev_who, prev_end))
            if prev_who == best_key
                && start_ms.saturating_sub(prev_end) <= max_prev_gap
                && !active_contradicts_best =>
        {
            0.02
        }
        _ => 0.0,
    };

    // 0. Dominant-floor (`>= 82%`) + `< 1.0 s` blip tiebreak (`ring_speakers` uncapped):
    // attributes the dominant holder ONLY when CAM++ agrees and vetoes minority steals.
    if let Some((dom, _)) = dominant_floor_holder((start_ms, end_ms), (heard, raw_heard)) {
        if best_key != dom || eff_dur < MIN_RING_SUPPORTED_MS {
            return None;
        }
        let in_ring_other_disc = ring_speakers
            .iter()
            .copied()
            .filter(|&k| k != best_key)
            .filter_map(|k| bank.score(emb, k))
            .fold(0.0_f32, f32::max);
        let in_ring_crosstalk = ring_speakers
            .iter()
            .copied()
            .filter(|&k| k != best_key)
            .any(|k| {
                let Some(d) = bank.score(emb, k) else {
                    return false;
                };
                let rho = bank.pair_cosine(best_key, k).max(0.0);
                let denom = (1.0 - rho * rho).max(1e-3).sqrt();
                (d - rho * disc_1) / denom >= 0.32
            });
        let min_disc = if has_chan { 0.16 } else { 0.36 };
        return (!in_ring_crosstalk
            && (cos_1 + turn_bonus) >= 0.36
            && (disc_1 + turn_bonus) >= min_disc
            && disc_margin >= 0.05
            && (disc_1 - in_ring_other_disc) >= 0.05
            && margin >= 0.0
            && z_1 >= 1.15
            && z_margin >= 0.35)
            .then_some(best_key);
    }

    // 1. Ring-first evaluation (checked BEFORE zero-ring runner-up vetoes!).
    if ring_touches_best && ring_speakers.len() <= 2 {
        if eff_dur < MIN_RING_SUPPORTED_MS
            && !(eff_dur >= MIN_SOLO_RING_MS && ring_speakers.len() == 1 && !has_handover_nearby)
        {
            return None;
        }
        let second_in_ring = second.is_some_and(|(k2, _, _)| ring_speakers.contains(&k2));
        let min_cos = (0.41 - 0.05 * tau) + sparse_penalty;
        let min_disc = if has_chan { 0.19 - 0.03 * tau } else { min_cos };
        let min_disc_margin = if second_in_ring {
            0.10
        } else {
            0.09 - 0.02 * tau
        };
        let in_ring_other_disc = ring_speakers
            .iter()
            .copied()
            .filter(|&k| k != best_key)
            .filter_map(|k| bank.score(emb, k))
            .fold(0.0_f32, f32::max);
        return ((cos_1 + turn_bonus) >= min_cos
            && (disc_1 + turn_bonus) >= min_disc
            && disc_margin >= min_disc_margin
            && (disc_1 - in_ring_other_disc) >= 0.08
            && margin >= 0.04
            && z_1 >= 1.55
            && z_margin >= 0.50)
            .then_some(best_key);
    }

    // 2. Active contradicting remote ring: require overwhelming acoustic evidence.
    if active_contradicts_best {
        if eff_dur < 1_800
            || heard
                .within(start_ms, end_ms)
                .all(|s| matches!(s, State::Held(_)))
        {
            return None;
        }
        let ring_disc = active_ring_speakers
            .iter()
            .filter_map(|&rk| bank.score(emb, rk))
            .fold(0.0_f32, f32::max);
        return (cos_1 >= 0.58 + sparse_penalty
            && (disc_1 - ring_disc) >= 0.22
            && disc_margin >= 0.18
            && margin >= 0.14
            && z_1 >= 2.8
            && z_margin >= 1.2)
            .then_some(best_key);
    }

    // 3. Lingering release-tail carryover from a prior speaker.
    if !ring_speakers.is_empty() && !ring_touches_best {
        let tail_disc = ring_speakers
            .iter()
            .filter_map(|&tk| bank.score(emb, tk))
            .fold(0.0_f32, f32::max);
        let second_is_tail = second.is_some_and(|(k2, _, _)| ring_speakers.contains(&k2));
        if (disc_1 - tail_disc) < 0.12 || (second_is_tail && disc_margin < 0.14) {
            return None;
        }
    }

    // Acoustic-twin adaptive margin: when the top two candidates share high baseline
    // timbre similarity (`twin_rho >= 0.28`) and no ring disambiguates them, require
    // wider margin so close-timbre peers abstain to `Them` rather than swapping names.
    let twin_rho = second.map_or(0.0, |(k2, _, _)| bank.pair_cosine(best_key, k2));
    let twin_extra_margin = if twin_rho >= 0.32 {
        (0.45 * (twin_rho - 0.32)).min(0.09)
    } else {
        0.0
    };

    // 4A. Clean local-microphone floor overlap (local speaker held Slack's ring,
    // zero multi-remote `holder == None` conflict).
    if signals.local_overlap_clean {
        if eff_dur < MIN_LOCAL_OVERLAP_TURN_MS {
            return None;
        }
        if ranked_len >= 2
            && ((eff_dur < 1_100 && disc_2 >= 0.36 && disc_margin < 0.14)
                || (bank.profiles.len() >= 3 && disc_2 >= 0.36 && z_2 >= 2.7 && z_margin < 1.2))
        {
            return None;
        }
        let min_cos = (0.45 - 0.08 * tau) + sparse_penalty;
        let min_disc = if has_chan {
            (0.31 - 0.06 * tau) + 0.5 * sparse_penalty
        } else {
            min_cos
        };
        let min_disc_margin = (0.12 - 0.03 * tau) + twin_extra_margin;
        let min_z1 = 1.85 - 0.15 * tau;
        return ((cos_1 + turn_bonus) >= min_cos
            && (disc_1 + turn_bonus) >= min_disc
            && disc_margin >= min_disc_margin
            && margin >= 0.06
            && z_1 >= min_z1
            && z_margin >= 0.65)
            .then_some(best_key);
    }

    // 4B. Pure zero-ring (`holder == None`): strict cocktail & short-turn protection.
    if dur_ms < MIN_ZERO_RING_TURN_MS && !(eff_dur >= 420 && signals.vad_expanded_clean) {
        return None;
    }
    if dur_ms < 900 && bank.profiles.len() >= 5 && (disc_margin < 0.22 || z_1 < 2.60) {
        return None;
    }
    if ranked_len >= 2
        && ((eff_dur < 1_300 && disc_2 >= 0.37 && disc_margin < 0.16)
            || (bank.profiles.len() >= 3 && disc_2 >= 0.37 && z_2 >= 2.5 && z_margin < 1.5))
    {
        return None;
    }
    let min_cos = (0.48 - 0.09 * tau) + sparse_penalty;
    let min_disc = if has_chan {
        (0.34 - 0.06 * tau) + 0.5 * sparse_penalty
    } else {
        min_cos
    };
    let min_disc_margin = (0.14 - 0.04 * tau) + twin_extra_margin;
    let min_z1 = 2.00 - 0.15 * tau;
    ((cos_1 + turn_bonus) >= min_cos
        && (disc_1 + turn_bonus) >= min_disc
        && disc_margin >= min_disc_margin
        && margin >= 0.08
        && z_1 >= min_z1
        && z_margin >= 0.75)
        .then_some(best_key)
}

/// Acoustic confirmation gate for a `<= 2.5 s` `Them` span sandwiched between
/// `target_speaker` before and `target_speaker` after (`A -> Them -> A`).
/// Never bridges on text proximity alone: requires CAM++ rank-1 match on `A`,
/// non-cocktail voice margin, and no uncontested contradicting remote ring.
pub(super) fn decide_sandwich_speaker(
    (start_ms, end_ms): (u64, u64),
    effective_dur_ms: u64,
    emb: &Embedding,
    target_speaker: ParticipantKey,
    bank: &VoiceBank,
    (heard, raw_heard): (&Floor, &Floor),
) -> Option<ParticipantKey> {
    let dur_ms = end_ms.saturating_sub(start_ms);
    if dur_ms > MAX_SANDWICH_DUR_MS || effective_dur_ms.max(dur_ms) < MIN_SOLO_RING_MS {
        return None;
    }
    let summary = summarize_rank(emb, bank, (start_ms, end_ms))?;
    if summary.best_key != target_speaker
        || summary.is_cocktail
        || (summary.ranked_len >= 2 && summary.s2_perp >= 0.32)
    {
        return None;
    }

    let ring_touches_target = raw_heard
        .within(start_ms.saturating_sub(200), end_ms + 200)
        .any(|st| match st {
            State::Held(w) | State::Onset(w) | State::Tail(w) => w == target_speaker,
            State::Handover(a, b) => a == target_speaker || b == target_speaker,
            State::Nobody | State::Unknown(_) => false,
        });
    let active_other_on_floor = heard.within(start_ms, end_ms).any(|st| match st {
        State::Held(w) | State::Onset(w) => w != target_speaker,
        State::Handover(a, b) => a != target_speaker && b != target_speaker,
        State::Tail(_) | State::Nobody | State::Unknown(_) => false,
    });
    if active_other_on_floor && !ring_touches_target {
        return None;
    }

    let twin_rho = summary
        .second
        .map_or(0.0, |(k2, _, _)| bank.pair_cosine(target_speaker, k2));
    let twin_extra = if twin_rho >= 0.32 {
        (0.35 * (twin_rho - 0.32)).min(0.06)
    } else {
        0.0
    };
    let min_disc = if summary.has_chan { 0.18 } else { 0.38 };
    let min_margin = if bank.has_active_unenrolled_remote(start_ms, end_ms) {
        0.04
    } else {
        0.02
    };
    (summary.cos_1 >= 0.38
        && summary.disc_1 >= min_disc
        && summary.disc_margin >= 0.06 + twin_extra
        && summary.margin >= min_margin
        && summary.z_1 >= 1.20
        && summary.z_margin >= 0.40)
        .then_some(target_speaker)
}

/// Confirms one acoustic half (`[start_ms, end_ms]`) of an untimed `A -> B`
/// floor handoff against `expected` while rejecting cocktails, twin ambiguity,
/// and opposing-speaker (`other_handoff`) voice bleed.
pub(super) fn confirm_handoff_half(
    (start_ms, end_ms): (u64, u64),
    emb: &Embedding,
    expected: ParticipantKey,
    other_handoff: ParticipantKey,
    bank: &VoiceBank,
) -> bool {
    if end_ms.saturating_sub(start_ms) < MIN_SOLO_RING_MS || expected == other_handoff {
        return false;
    }
    let Some(summary) = summarize_rank(emb, bank, (start_ms, end_ms)) else {
        return false;
    };
    if summary.best_key != expected
        || summary.is_cocktail
        || (summary.ranked_len >= 2 && summary.s2_perp >= 0.32)
    {
        return false;
    }
    let other_disc = bank.score(emb, other_handoff).unwrap_or(0.0);
    let rho = bank.pair_cosine(expected, other_handoff).max(0.0);
    let denom = (1.0 - rho * rho).max(1e-3).sqrt();
    let other_perp = (other_disc - rho * summary.disc_1) / denom;
    if other_perp >= 0.30 || (summary.disc_1 - other_disc) < 0.08 {
        return false;
    }
    if let (Some(exp_p), Some(oth_p)) = (
        bank.profiles.iter().find(|p| p.key == expected),
        bank.profiles.iter().find(|p| p.key == other_handoff),
    ) {
        let raw_rho = exp_p
            .raw_centroid
            .cosine(&oth_p.raw_centroid)
            .clamp(0.0, 0.98);
        let raw_denom = (1.0 - raw_rho * raw_rho).max(1e-3).sqrt();
        let other_raw = emb.cosine(&oth_p.raw_centroid);
        let exp_raw = emb.cosine(&exp_p.raw_centroid);
        if (other_raw - raw_rho * exp_raw) / raw_denom >= 0.28 {
            return false;
        }
    }
    let twin_extra = if rho >= 0.32 {
        (0.35 * (rho - 0.32)).min(0.06)
    } else {
        0.0
    };
    let min_disc = if summary.has_chan { 0.18 } else { 0.36 };
    let min_margin = if bank.has_active_unenrolled_remote(start_ms, end_ms) {
        0.04
    } else {
        0.02
    };
    summary.cos_1 >= 0.36
        && summary.disc_1 >= min_disc
        && summary.disc_margin >= 0.06 + twin_extra
        && summary.margin >= min_margin
        && summary.z_1 >= 1.20
        && summary.z_margin >= 0.40
}

pub(super) fn has_conflicting_speaker(
    start_ms: u64,
    end_ms: u64,
    target: ParticipantKey,
    attributions: &[Attribution],
) -> bool {
    let end = end_ms.max(start_ms + 1);
    attributions.iter().any(|attr| {
        attr.span.start_ms() < end
            && start_ms < attr.span.end_ms()
            && matches!(attr.said, Said::By(other, _) if other != target)
    })
}

pub(super) fn corrected_spans(attributions: &[Attribution]) -> Vec<Interval> {
    attributions
        .iter()
        .filter(|attr| {
            matches!(
                attr.said,
                Said::By(_, Why::Corrected) | Said::ByNobody(WhyNot::Corrected)
            )
        })
        .map(|attr| attr.span)
        .collect()
}

fn is_protected_attribution(said: Said) -> bool {
    matches!(said, Said::By(..) | Said::ByNobody(WhyNot::Corrected))
}

/// Carves newly resolved voiceprint spans directly into `base_attributions`
/// without disturbing any Phase 1 named entry or user correction outside `added`.
pub(super) fn merge_voice_attributions(
    _entries: &[TranscriptEntry],
    base_attributions: &[Attribution],
    added: &[(Interval, Said)],
) -> Vec<Attribution> {
    if added.is_empty() {
        return coalesce_attributions(base_attributions.to_vec());
    }

    let mut raw_cuts: Vec<(u64, u64)> = added
        .iter()
        .map(|&(span, _)| (span.start_ms(), span.end_ms()))
        .collect();
    raw_cuts.sort_unstable();
    let mut cuts: Vec<(u64, u64)> = Vec::with_capacity(raw_cuts.len());
    for (s, e) in raw_cuts {
        match cuts.last_mut() {
            Some(last) if s < last.1 || (s == last.1 && s < e && last.0 < last.1) => {
                last.1 = last.1.max(e);
            }
            Some(last) if *last == (s, e) => {}
            _ => cuts.push((s, e)),
        }
    }

    let base_sorted = base_attributions.windows(2).all(|w| {
        (w[0].span.start_ms(), w[0].span.end_ms()) <= (w[1].span.start_ms(), w[1].span.end_ms())
    });
    let sorted_base;
    let base = if base_sorted {
        base_attributions
    } else {
        sorted_base = {
            let mut v = base_attributions.to_vec();
            v.sort_by_key(|a| (a.span.start_ms(), a.span.end_ms()));
            v
        };
        &sorted_base
    };

    let mut out = Vec::with_capacity(base.len() + added.len() * 2);
    let mut cut_cursor = 0usize;
    for &attr in base {
        if is_protected_attribution(attr.said) {
            out.push(attr);
            continue;
        }
        let (mut cur_start, a_end) = (attr.span.start_ms(), attr.span.end_ms());
        while cut_cursor < cuts.len()
            && (cuts[cut_cursor].1 < cur_start
                || (cuts[cut_cursor].1 == cur_start && cuts[cut_cursor].0 < cuts[cut_cursor].1))
        {
            cut_cursor += 1;
        }
        if cur_start == a_end {
            let inside = cuts
                .get(cut_cursor)
                .is_some_and(|&(cs, ce)| cs < cur_start && cur_start < ce);
            if !inside {
                out.push(attr);
            }
            continue;
        }
        let mut j = cut_cursor;
        while j < cuts.len() && cuts[j].0 < a_end {
            let (cs, ce) = cuts[j];
            if ce <= cur_start {
                j += 1;
                continue;
            }
            if cur_start < cs {
                out.push(Attribution {
                    span: Interval::new(cur_start, cs),
                    said: attr.said,
                });
            }
            cur_start = cur_start.max(ce);
            if cur_start >= a_end {
                break;
            }
            j += 1;
        }
        if cur_start < a_end {
            out.push(Attribution {
                span: Interval::new(cur_start, a_end),
                said: attr.said,
            });
        }
    }

    for &(span, voice_said) in added {
        out.push(Attribution {
            span,
            said: voice_said,
        });
    }
    out.sort_by_key(|a| (a.span.start_ms(), a.span.end_ms()));
    coalesce_attributions(out)
}

fn coalesce_attributions(current: Vec<Attribution>) -> Vec<Attribution> {
    let mut merged: Vec<Attribution> = Vec::with_capacity(current.len());
    for attr in current {
        match merged.last_mut() {
            Some(last)
                if last.said == attr.said
                    && attr.span.start_ms() < last.span.end_ms() + CONTINUOUS_GAP_MS =>
            {
                last.span = Interval::new(
                    last.span.start_ms(),
                    last.span.end_ms().max(attr.span.end_ms()),
                );
            }
            _ => merged.push(attr),
        }
    }
    merged
}
