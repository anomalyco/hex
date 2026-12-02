//! VoiceBank v2: per-speaker multi-prototype sub-centroids (`k = 1..=3`
//! spherical k-means), session channel-bias removal, empirical-Bayes shrinkage
//! S-norm, active-unenrolled lurker tracking, and anti-poisoning guards.
//!
//! Biometric privacy invariant: all embeddings, sub-centroids, channel axes,
//! and cohort statistics live strictly in process RAM and zeroize on drop.

use std::collections::HashMap;

use zeroize::Zeroize;

use super::super::SpeakerId;
use super::super::campplus::{CampPlus, Embedding};
#[cfg(test)]
use super::super::evidence::Evidence;
use super::super::evidence::{Interval, ParticipantKey};
use super::super::floor::{Floor, POLL_MS, State};
use super::super::prepared::PreparedEvidence;
use super::wav::WavSpanReader;
use super::{SessionVoiceCache, overlaps_span};
use crate::meeting::{MeetingSource, TranscriptEntry};

/// Minimum clean solo turn duration eligible to enroll a speaker's centroid.
const MIN_ENROLL_MS: u64 = 1_150;
/// Minimum total enrolled solo speech before a speaker's profile activates.
pub(super) const MIN_ACTIVE_SOLO_MS: u64 = 1_500;
/// Guard margin around `State::Handover` spans excluded from enrollment.
const HANDOVER_ENROLL_GUARD_MS: u64 = 300;
/// Minimum dominant turn duration eligible for central `3.0 s` core enrollment.
const CORE_ENROLL_MIN_TURN_MS: u64 = 4_000;
/// Central core span length cropped away from turn edges during enrollment.
const CORE_ENROLL_MS: u64 = 3_000;
/// Guard margin around the central `3.0 s` core requiring pure `State::Held(who)`.
const CORE_ENROLL_GUARD_MS: u64 = 150;
/// Minimum floor share across the full turn for central-core enrollment.
const CORE_DOMINANT_SHARE_PCT: u64 = 80;
/// Maximum minority floor blip across the full turn for central-core enrollment.
const CORE_MAX_MINORITY_MS: u64 = 1_000;
/// Window around an utterance within which an unenrolled speaker's AX ring
/// raises the impostor cosine floor.
const ACTIVE_UNENROLLED_WINDOW_MS: u64 = 30_000;
const MAX_ENROLL_TURNS: usize = 20;

const COHORT_PRIOR_MEAN: f32 = 0.10;
const COHORT_PRIOR_STD: f32 = 0.10;
const COHORT_PRIOR_KAPPA: f32 = 4.0;
const MIN_COHORT_STD: f32 = 0.08;

#[derive(Clone)]
pub(super) struct SpeakerProfile {
    pub(super) key: ParticipantKey,
    pub(super) raw_centroid: Embedding,
    pub(super) raw_sub_centroids: Vec<Embedding>,
    pub(super) centroid: Embedding,
    pub(super) sub_centroids: Vec<Embedding>,
    pub(super) cohort_mean: f32,
    pub(super) cohort_std: f32,
    pub(super) enrolled_turns: usize,
    pub(super) coherent_non_adjacent: bool,
}

impl Drop for SpeakerProfile {
    fn drop(&mut self) {
        self.raw_sub_centroids.clear();
        self.sub_centroids.clear();
        self.cohort_mean.zeroize();
        self.cohort_std.zeroize();
        self.enrolled_turns.zeroize();
    }
}

impl SpeakerProfile {
    pub(super) fn sparse_penalty(&self) -> f32 {
        if self.enrolled_turns >= 4 && self.coherent_non_adjacent {
            0.0
        } else {
            0.06
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct RankedMatch {
    pub(super) key: ParticipantKey,
    /// Cosine on the raw CAM++ unit sphere.
    pub(super) raw_cos: f32,
    /// Channel-debiased speaker-discriminative cosine (equals `raw_cos` when
    /// no shared session channel bias is active).
    pub(super) disc_cos: f32,
    /// Empirical-Bayes shrinkage S-norm over `disc_cos`.
    pub(super) as_norm: f32,
}

#[derive(Clone, Default)]
pub(super) struct VoiceBank {
    pub(super) profiles: Vec<SpeakerProfile>,
    /// Shared in-call channel/codec mean direction and removal weight `gamma`,
    /// active when >= 2 speakers exhibit shared session correlation (`mean_rho > 0.18`).
    channel_axis: Option<(Embedding, f32)>,
    /// Sorted `at_ms` timestamps where an unenrolled remote participant held an
    /// AX speaking ring. Silent lurkers never appear here.
    unenrolled_ring_ms: Vec<u64>,
    /// Fallback flag when unenrolled remote keys exist with zero observed AX
    /// rings across the entire call.
    unenrolled_always_active: bool,
}

impl Drop for VoiceBank {
    fn drop(&mut self) {
        self.profiles.clear();
        if let Some((_, ref mut gamma)) = self.channel_axis {
            gamma.zeroize();
        }
        self.channel_axis = None;
        self.unenrolled_ring_ms.zeroize();
    }
}

impl VoiceBank {
    #[cfg(test)]
    pub(super) fn from_candidates(
        remote_keys: &[ParticipantKey],
        candidates: &HashMap<ParticipantKey, Vec<(u64, Embedding)>>,
    ) -> Self {
        Self::from_candidates_with_evidence(remote_keys, candidates, &[])
    }

    #[cfg(test)]
    pub(super) fn from_candidates_with_evidence(
        remote_keys: &[ParticipantKey],
        candidates: &HashMap<ParticipantKey, Vec<(u64, Embedding)>>,
        evidence: &[Evidence],
    ) -> Self {
        let prepared = PreparedEvidence::from_slice(evidence);
        Self::from_candidates_prepared(remote_keys, candidates, &prepared)
    }

    pub(super) fn from_candidates_prepared(
        remote_keys: &[ParticipantKey],
        candidates: &HashMap<ParticipantKey, Vec<(u64, Embedding)>>,
        prepared: &PreparedEvidence,
    ) -> Self {
        let mut profiles = Vec::new();
        for &key in remote_keys {
            let Some(turns) = candidates.get(&key) else {
                continue;
            };
            let total_ms: u64 = turns.iter().map(|(d, _)| *d).sum();
            if total_ms < MIN_ACTIVE_SOLO_MS {
                continue;
            }
            let Some(initial) = weighted_centroid(turns) else {
                continue;
            };
            let sims: Vec<f32> = turns.iter().map(|(_, e)| e.cosine(&initial)).collect();
            let mean_sim = sims.iter().sum::<f32>() / sims.len() as f32;
            if turns.len() >= 6 && mean_sim < 0.42 {
                continue;
            }
            let filtered: Vec<(u64, Embedding)> = if turns.len() >= 3 {
                let var = sims
                    .iter()
                    .map(|s| (s - mean_sim) * (s - mean_sim))
                    .sum::<f32>()
                    / sims.len() as f32;
                let std = var.sqrt();
                let min_floor = if turns.len() >= 4 { 0.48 } else { 0.42 };
                let floor = (mean_sim - 2.5 * std).max(min_floor);
                turns
                    .iter()
                    .zip(&sims)
                    .filter(|&(_, &sim)| sim >= floor)
                    .map(|(item, _)| item.clone())
                    .collect()
            } else {
                turns.clone()
            };
            let kept = if filtered.is_empty() {
                turns
            } else {
                &filtered
            };
            let Some(raw_centroid) = weighted_centroid(kept) else {
                continue;
            };
            let raw_sub_centroids = build_sub_centroids(kept, &raw_centroid);
            let coherent_non_adjacent = has_non_adjacent_agreement(kept, 0.62);
            profiles.push(SpeakerProfile {
                key,
                centroid: raw_centroid.clone(),
                sub_centroids: raw_sub_centroids.clone(),
                raw_centroid,
                raw_sub_centroids,
                cohort_mean: COHORT_PRIOR_MEAN,
                cohort_std: COHORT_PRIOR_STD,
                enrolled_turns: kept.len(),
                coherent_non_adjacent,
            });
        }

        Self::finalize_profiles(profiles, remote_keys, prepared)
    }

    fn finalize_profiles(
        mut profiles: Vec<SpeakerProfile>,
        remote_keys: &[ParticipantKey],
        prepared: &PreparedEvidence,
    ) -> Self {
        for p in &mut profiles {
            p.centroid = p.raw_centroid.clone();
            p.sub_centroids = p.raw_sub_centroids.clone();
        }
        let channel_axis = compute_channel_axis(&profiles);
        if let Some((ref axis, gamma)) = channel_axis {
            for p in &mut profiles {
                if let Some(c) = debias_embedding(&p.raw_centroid, axis, gamma) {
                    p.centroid = c;
                }
                p.sub_centroids = p
                    .raw_sub_centroids
                    .iter()
                    .map(|sub| debias_embedding(sub, axis, gamma).unwrap_or_else(|| sub.clone()))
                    .collect();
            }
        }

        let centroids: Vec<Embedding> = profiles.iter().map(|p| p.centroid.clone()).collect();
        for (i, profile) in profiles.iter_mut().enumerate() {
            let others: Vec<f32> = centroids
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, c)| score_disc_profile(c, profile))
                .collect();
            let (mean, std) = shrunk_cohort_stats(&others);
            profile.cohort_mean = mean;
            profile.cohort_std = std;
        }

        let enrolled_keys: Vec<ParticipantKey> = profiles.iter().map(|p| p.key).collect();
        let has_unenrolled = enrolled_keys.len() < remote_keys.len();
        let unenrolled_ring_ms = prepared.unenrolled_ring_ms(remote_keys, &enrolled_keys);
        let unenrolled_always_active = has_unenrolled && !prepared.any_remote_ring_seen;

        Self {
            profiles,
            channel_axis,
            unenrolled_ring_ms,
            unenrolled_always_active,
        }
    }

    /// Preserves healthy speaker profiles from `carried` for any named remote
    /// speaker whose solo enrollment turns were lost during finalize re-chunking.
    pub(super) fn merge_carried_profiles(
        &mut self,
        carried: &Self,
        remote_keys: &[ParticipantKey],
        prepared: &PreparedEvidence,
    ) {
        let missing: Vec<SpeakerProfile> = carried
            .profiles
            .iter()
            .filter(|prof| {
                remote_keys.contains(&prof.key) && !self.profiles.iter().any(|p| p.key == prof.key)
            })
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let mut merged = std::mem::take(&mut self.profiles);
        merged.extend(missing);
        *self = Self::finalize_profiles(merged, remote_keys, prepared);
    }

    pub(super) fn has_channel_axis(&self) -> bool {
        self.channel_axis.is_some()
    }

    pub(super) fn has_active_unenrolled_remote(&self, start_ms: u64, end_ms: u64) -> bool {
        if self.unenrolled_always_active {
            return true;
        }
        if self.unenrolled_ring_ms.is_empty() {
            return false;
        }
        let lo = start_ms.saturating_sub(ACTIVE_UNENROLLED_WINDOW_MS);
        let hi = end_ms.saturating_add(ACTIVE_UNENROLLED_WINDOW_MS);
        let idx = self.unenrolled_ring_ms.partition_point(|&at| at < lo);
        self.unenrolled_ring_ms.get(idx).is_some_and(|&at| at <= hi)
    }

    fn debiased_query<'a>(&self, emb: &'a Embedding) -> std::borrow::Cow<'a, Embedding> {
        if let Some((ref axis, gamma)) = self.channel_axis
            && let Some(clean) = debias_embedding(emb, axis, gamma)
        {
            return std::borrow::Cow::Owned(clean);
        }
        std::borrow::Cow::Borrowed(emb)
    }

    pub(super) fn score(&self, emb: &Embedding, key: ParticipantKey) -> Option<f32> {
        let profile = self.profiles.iter().find(|p| p.key == key)?;
        let q = self.debiased_query(emb);
        Some(score_disc_profile(&q, profile))
    }

    pub(super) fn pair_cosine(&self, a: ParticipantKey, b: ParticipantKey) -> f32 {
        let Some(pa) = self.profiles.iter().find(|p| p.key == a) else {
            return 0.0;
        };
        let Some(pb) = self.profiles.iter().find(|p| p.key == b) else {
            return 0.0;
        };
        let mut best =
            score_disc_profile(&pa.centroid, pb).max(score_disc_profile(&pb.centroid, pa));
        for sub_a in &pa.sub_centroids {
            best = best.max(score_disc_profile(sub_a, pb));
        }
        best.clamp(-1.0, 0.98)
    }

    pub(super) fn rank(&self, emb: &Embedding) -> Vec<RankedMatch> {
        let q = self.debiased_query(emb);
        let scores: Vec<(usize, f32, f32)> = self
            .profiles
            .iter()
            .enumerate()
            .map(|(idx, p)| (idx, score_raw_profile(emb, p), score_disc_profile(&q, p)))
            .collect();
        if scores.is_empty() {
            return Vec::new();
        }
        let mut sorted_disc: Vec<f32> = scores.iter().map(|&(_, _, d)| d).collect();
        sorted_disc.sort_by(|a, b| b.total_cmp(a));
        let impostors = &sorted_disc[1..];
        let (utt_mean, utt_std) = shrunk_cohort_stats(impostors);

        let mut matches: Vec<RankedMatch> = scores
            .into_iter()
            .map(|(idx, raw_cos, disc_cos)| {
                let p = &self.profiles[idx];
                let z_spk = (disc_cos - p.cohort_mean) / p.cohort_std;
                let z_utt = (disc_cos - utt_mean) / utt_std;
                let as_norm = 0.5 * (z_spk + z_utt);
                RankedMatch {
                    key: p.key,
                    raw_cos,
                    disc_cos,
                    as_norm,
                }
            })
            .collect();
        matches.sort_by(|a, b| {
            let sa = a.disc_cos + 0.03 * a.as_norm;
            let sb = b.disc_cos + 0.03 * b.as_norm;
            sb.total_cmp(&sa)
        });
        matches
    }
}

fn score_raw_profile(emb: &Embedding, profile: &SpeakerProfile) -> f32 {
    let mut best = emb.cosine(&profile.raw_centroid);
    for sub in &profile.raw_sub_centroids {
        best = best.max(emb.cosine(sub));
    }
    best
}

fn score_disc_profile(emb: &Embedding, profile: &SpeakerProfile) -> f32 {
    let mut best = emb.cosine(&profile.centroid);
    for sub in &profile.sub_centroids {
        best = best.max(emb.cosine(sub));
    }
    best
}

fn shrunk_cohort_stats(scores: &[f32]) -> (f32, f32) {
    let m = scores.len() as f32;
    let sum: f32 = scores.iter().copied().sum();
    let mean = (sum + COHORT_PRIOR_KAPPA * COHORT_PRIOR_MEAN) / (m + COHORT_PRIOR_KAPPA);
    let sq: f32 = scores.iter().map(|&s| (s - mean) * (s - mean)).sum();
    let var =
        (sq + COHORT_PRIOR_KAPPA * COHORT_PRIOR_STD * COHORT_PRIOR_STD) / (m + COHORT_PRIOR_KAPPA);
    (mean, var.sqrt().max(MIN_COHORT_STD))
}

fn dominant_core_enrollment(
    entry: &TranscriptEntry,
    hinted_who: Option<ParticipantKey>,
    remote_keys: &[ParticipantKey],
    prepared: &PreparedEvidence,
    heard: &Floor,
    raw_heard: &Floor,
) -> Option<(ParticipantKey, u64, u64)> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if dur_ms < CORE_ENROLL_MIN_TURN_MS {
        return None;
    }
    let mid = entry.start_ms + dur_ms / 2;
    let (core_s, core_e) = (mid - CORE_ENROLL_MS / 2, mid + CORE_ENROLL_MS / 2);
    if prepared.has_slow_look(core_s, core_e) {
        return None;
    }
    let State::Held(who) = heard.at(mid) else {
        return None;
    };
    if hinted_who.is_some_and(|h| h != who) || !remote_keys.contains(&who) {
        return None;
    }
    if !heard
        .within(
            core_s.saturating_sub(CORE_ENROLL_GUARD_MS),
            core_e + CORE_ENROLL_GUARD_MS,
        )
        .all(|st| st == State::Held(who))
    {
        return None;
    }
    let totals = super::gates::floor_speaker_durations((entry.start_ms, entry.end_ms), raw_heard);
    let who_ms = totals
        .iter()
        .find(|&&(k, _)| k == who)
        .map_or(0, |&(_, ms)| ms);
    let minority_ms: u64 = totals
        .iter()
        .filter(|&&(k, _)| k != who)
        .map(|&(_, ms)| ms)
        .sum();
    (who_ms * 100 >= dur_ms * CORE_DOMINANT_SHARE_PCT && minority_ms < CORE_MAX_MINORITY_MS)
        .then_some((who, core_s, core_e))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn enroll_bank(
    entries: &[TranscriptEntry],
    named_entries: &[TranscriptEntry],
    key_by_id: &HashMap<SpeakerId, ParticipantKey>,
    corrected: &[Interval],
    prepared: &PreparedEvidence,
    (heard, raw_heard): (&Floor, &Floor),
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    live_pass: bool,
) -> VoiceBank {
    let remote_keys = prepared.roster.named_remotes();
    let prior_bank = (!live_pass).then(|| cache.last_bank.clone()).flatten();

    let mut eligible: HashMap<ParticipantKey, Vec<(u64, u64)>> = HashMap::new();
    for (entry, named) in entries.iter().zip(named_entries) {
        if entry.source != MeetingSource::System {
            continue;
        }
        let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
        if dur_ms < MIN_ENROLL_MS || overlaps_span(entry.start_ms, entry.end_ms, corrected) {
            continue;
        }
        let hinted_who = named
            .speaker
            .as_ref()
            .and_then(|sid| key_by_id.get(sid))
            .copied();
        if let Some(who) = hinted_who
            && !prepared.has_slow_look(entry.start_ms, entry.end_ms)
            && !heard
                .within(
                    entry.start_ms.saturating_sub(POLL_MS),
                    entry.end_ms + POLL_MS,
                )
                .any(|st| st.against(who))
            && !heard
                .within(
                    entry.start_ms.saturating_sub(HANDOVER_ENROLL_GUARD_MS),
                    entry.end_ms + HANDOVER_ENROLL_GUARD_MS,
                )
                .any(|st| matches!(st, State::Handover(..)))
        {
            eligible
                .entry(who)
                .or_default()
                .push((entry.start_ms, entry.end_ms));
            continue;
        }
        if let Some((who, core_s, core_e)) =
            dominant_core_enrollment(entry, hinted_who, &remote_keys, prepared, heard, raw_heard)
        {
            eligible.entry(who).or_default().push((core_s, core_e));
        }
    }

    if live_pass && let Some(reused) = cache.reusable_live_bank(&remote_keys, &eligible, prepared) {
        return reused;
    }

    let mut candidates: HashMap<ParticipantKey, Vec<(u64, Embedding)>> = HashMap::new();
    for (&who, spans) in &eligible {
        let long_spans: Vec<(u64, u64)> = spans
            .iter()
            .copied()
            .filter(|&(s, e)| e.saturating_sub(s) >= 2_000)
            .collect();
        let pool = if long_spans.len() >= 6 {
            &long_spans
        } else {
            spans
        };
        let take = pool.len().min(MAX_ENROLL_TURNS);
        let mut enrolled = Vec::with_capacity(take);
        for k in 0..take {
            let idx = if take == 1 {
                0
            } else {
                k * (pool.len() - 1) / (take - 1)
            };
            let (s_ms, e_ms) = pool[idx];
            let dur = e_ms.saturating_sub(s_ms);
            let (clip_s, clip_e) = if dur > 3_000 {
                let mid = s_ms + dur / 2;
                (mid - 1_500, mid + 1_500)
            } else if dur >= 1_500 {
                (s_ms, e_ms)
            } else {
                (s_ms.saturating_sub(80), e_ms + 80)
            };
            let min_voiced = 0.50;
            if let Some((emb, stats)) = cache.embed_span(embedder, wav, clip_s, clip_e)
                && stats.voiced_ratio >= min_voiced
                && stats.rms >= 2e-4
                && stats.peak < 0.99
            {
                enrolled.push((dur, emb));
            }
        }
        if !enrolled.is_empty() {
            candidates.insert(who, enrolled);
        }
    }

    let mut fresh = VoiceBank::from_candidates_prepared(&remote_keys, &candidates, prepared);
    if let Some(ref carried) = prior_bank {
        fresh.merge_carried_profiles(carried, &remote_keys, prepared);
    }
    if !fresh.profiles.is_empty() {
        let counts: Vec<(ParticipantKey, usize)> = remote_keys
            .iter()
            .copied()
            .filter_map(|k| {
                let spans = eligible.get(&k)?;
                let solo_ms: u64 = spans.iter().map(|(s, e)| e.saturating_sub(*s)).sum();
                (solo_ms >= MIN_ACTIVE_SOLO_MS).then_some((k, spans.len()))
            })
            .collect();
        let enrolled_keys: Vec<ParticipantKey> = fresh.profiles.iter().map(|p| p.key).collect();
        let unenrolled_rings = prepared.unenrolled_ring_count(&remote_keys, &enrolled_keys);
        cache.store_bank(fresh.clone(), counts, unenrolled_rings);
    }
    fresh
}

fn weighted_centroid(turns: &[(u64, Embedding)]) -> Option<Embedding> {
    let first = turns.first()?;
    let mut sum = vec![0.0_f32; first.1.dim()];
    for (dur_ms, emb) in turns {
        let weight = (*dur_ms as f32 / 1_000.0).clamp(1.0, 2.0);
        for (acc, &v) in sum.iter_mut().zip(emb.as_slice()) {
            *acc += weight * v;
        }
    }
    Embedding::from_raw(sum)
}

fn has_non_adjacent_agreement(turns: &[(u64, Embedding)], min_cos: f32) -> bool {
    for i in 0..turns.len() {
        for j in (i + 2)..turns.len() {
            if turns[i].1.cosine(&turns[j].1) >= min_cos {
                return true;
            }
        }
    }
    false
}

fn build_sub_centroids(turns: &[(u64, Embedding)], global: &Embedding) -> Vec<Embedding> {
    let n = turns.len();
    if n < 5 {
        return Vec::new();
    }
    let sims: Vec<f32> = turns.iter().map(|(_, e)| e.cosine(global)).collect();
    let mean_sim = sims.iter().sum::<f32>() / n as f32;
    let global_std = (sims
        .iter()
        .map(|&s| (s - mean_sim) * (s - mean_sim))
        .sum::<f32>()
        / n as f32)
        .sqrt();

    let mut pair_sims = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..n {
        for j in (i + 1)..n {
            pair_sims.push(turns[i].1.cosine(&turns[j].1));
        }
    }
    let pair_mean = pair_sims.iter().sum::<f32>() / pair_sims.len() as f32;
    let pair_std = (pair_sims
        .iter()
        .map(|&s| (s - pair_mean) * (s - pair_mean))
        .sum::<f32>()
        / pair_sims.len() as f32)
        .sqrt();

    let needs_split = global_std > 0.055 || pair_std > 0.065 || mean_sim < 0.88;
    if !needs_split {
        return Vec::new();
    }

    if n >= 10
        && (global_std > 0.065 || pair_std > 0.075 || mean_sim < 0.84)
        && let Some(three) = fit_spherical_kmeans(turns, global, 3)
    {
        return three;
    }
    fit_spherical_kmeans(turns, global, 2).unwrap_or_default()
}

fn fit_spherical_kmeans(
    turns: &[(u64, Embedding)],
    global: &Embedding,
    k: usize,
) -> Option<Vec<Embedding>> {
    let n = turns.len();
    if n < k * 2 {
        return None;
    }
    let seed0 = (0..n).max_by(|&a, &b| {
        let sa: f32 = (0..n).map(|j| turns[a].1.cosine(&turns[j].1)).sum();
        let sb: f32 = (0..n).map(|j| turns[b].1.cosine(&turns[j].1)).sum();
        sa.total_cmp(&sb)
    })?;
    let mut seeds = vec![seed0];
    while seeds.len() < k {
        let next = (0..n).filter(|i| !seeds.contains(i)).min_by(|&a, &b| {
            let ca = seeds
                .iter()
                .map(|&s| turns[a].1.cosine(&turns[s].1))
                .fold(f32::NEG_INFINITY, f32::max);
            let cb = seeds
                .iter()
                .map(|&s| turns[b].1.cosine(&turns[s].1))
                .fold(f32::NEG_INFINITY, f32::max);
            ca.total_cmp(&cb)
        })?;
        seeds.push(next);
    }

    let mut centers: Vec<Embedding> = seeds.into_iter().map(|i| turns[i].1.clone()).collect();
    let mut assign = vec![0usize; n];

    for _ in 0..8 {
        let mut changed = false;
        for (i, (_, emb)) in turns.iter().enumerate() {
            let best_c = (0..k)
                .max_by(|&a, &b| emb.cosine(&centers[a]).total_cmp(&emb.cosine(&centers[b])))?;
            if assign[i] != best_c {
                assign[i] = best_c;
                changed = true;
            }
        }
        for (c, center_slot) in centers.iter_mut().enumerate().take(k) {
            let members: Vec<(u64, Embedding)> = turns
                .iter()
                .enumerate()
                .filter(|&(i, _)| assign[i] == c)
                .map(|(_, item)| item.clone())
                .collect();
            if members.is_empty() {
                return None;
            }
            *center_slot = weighted_centroid(&members)?;
        }
        if !changed {
            break;
        }
    }

    for (c, center) in centers.iter().enumerate() {
        if center.cosine(global) < 0.50 {
            return None;
        }
        let idx: Vec<usize> = (0..n).filter(|&i| assign[i] == c).collect();
        if idx.len() < 2 || idx[idx.len() - 1].saturating_sub(idx[0]) < 2 {
            return None;
        }
        let mut p_sum = 0.0_f32;
        let mut p_cnt = 0usize;
        for a in 0..idx.len() {
            for b in (a + 1)..idx.len() {
                p_sum += turns[idx[a]].1.cosine(&turns[idx[b]].1);
                p_cnt += 1;
            }
        }
        if p_cnt == 0 || (p_sum / p_cnt as f32) < 0.52 {
            return None;
        }
    }

    Some(centers)
}

fn compute_channel_axis(profiles: &[SpeakerProfile]) -> Option<(Embedding, f32)> {
    let n = profiles.len();
    if n < 2 {
        return None;
    }
    let mut pair_sum = 0.0_f32;
    let mut pair_cnt = 0usize;
    for i in 0..n {
        for j in (i + 1)..n {
            pair_sum += profiles[i].raw_centroid.cosine(&profiles[j].raw_centroid);
            pair_cnt += 1;
        }
    }
    let mean_rho = pair_sum / pair_cnt as f32;
    if mean_rho <= 0.18 {
        return None;
    }
    let dim = profiles[0].raw_centroid.dim();
    let mut sum = vec![0.0_f32; dim];
    for p in profiles {
        for (acc, &v) in sum.iter_mut().zip(p.raw_centroid.as_slice()) {
            *acc += v;
        }
    }
    let axis = Embedding::from_raw(sum)?;
    let max_gamma = if n == 2 { 0.72 } else { 0.85 };
    let gamma = ((mean_rho - 0.15) / 0.45).clamp(0.0, max_gamma);
    (gamma > 0.01).then_some((axis, gamma))
}

fn debias_embedding(emb: &Embedding, axis: &Embedding, gamma: f32) -> Option<Embedding> {
    let proj = emb.cosine(axis);
    if proj <= 0.0 {
        return Some(emb.clone());
    }
    let scale = gamma * proj;
    let adjusted: Vec<f32> = emb
        .as_slice()
        .iter()
        .zip(axis.as_slice())
        .map(|(&v, &a)| v - scale * a)
        .collect();
    Embedding::from_raw(adjusted)
}
