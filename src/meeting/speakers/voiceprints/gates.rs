//! Ring-first speaker attribution gates, local-microphone floor overlap index,
//! release-tail carryover guards, and smooth duration-conditioned curves.

#[cfg(test)]
use super::super::evidence::Evidence;
use super::super::evidence::ParticipantKey;
#[cfg(test)]
use super::super::floor::Roster;
use super::super::floor::{Floor, State};
use super::Embedding;
use super::bank::VoiceBank;
use super::{
    MIN_LOCAL_OVERLAP_TURN_MS, MIN_RING_SUPPORTED_MS, MIN_SOLO_RING_MS, MIN_ZERO_RING_TURN_MS,
};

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
    let ranked = bank.rank(emb);
    let first = *ranked.first()?;
    let (best_key, cos_1, disc_1, z_1) = (first.key, first.raw_cos, first.disc_cos, first.as_norm);
    let second = ranked.get(1).copied();
    let disc_2 = second.map_or(0.0, |m| m.disc_cos);
    let z_2 = second.map_or(0.0, |m| m.as_norm);
    let z_margin = second.map_or(2.5, |m| z_1 - m.as_norm);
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
    let s2_perp = second.map_or(0.0, |m| {
        let rho = bank.pair_cosine(best_key, m.key).max(0.0);
        let denom = (1.0 - rho * rho).max(1e-3).sqrt();
        (disc_2 - rho * disc_1) / denom
    });
    let is_cocktail = ranked.len() >= 2
        && ((disc_2 >= 0.42 && s2_perp >= 0.37)
            || (disc_1 > 0.42 && disc_2 > 0.42 && disc_margin < 0.12));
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

    // 1. Ring-first evaluation (checked BEFORE zero-ring runner-up vetoes!).
    if ring_touches_best && ring_speakers.len() <= 2 {
        if eff_dur < MIN_RING_SUPPORTED_MS
            && !(eff_dur >= MIN_SOLO_RING_MS && ring_speakers.len() == 1 && !has_handover_nearby)
        {
            return None;
        }
        let second_in_ring = second.is_some_and(|m| ring_speakers.contains(&m.key));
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
        let second_is_tail = second.is_some_and(|m| ring_speakers.contains(&m.key));
        if (disc_1 - tail_disc) < 0.12 || (second_is_tail && disc_margin < 0.14) {
            return None;
        }
    }

    // Acoustic-twin adaptive margin: when the top two candidates share high baseline
    // timbre similarity (`twin_rho >= 0.28`) and no ring disambiguates them, require
    // wider margin so close-timbre peers abstain to `Them` rather than swapping names.
    let twin_rho = second.map_or(0.0, |m| bank.pair_cosine(best_key, m.key));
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
        if ranked.len() >= 2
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
    if ranked.len() >= 2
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
