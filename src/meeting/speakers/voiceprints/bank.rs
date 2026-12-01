//! Per-speaker L2-normalized CAM++ centroid enrollment and AS-norm ranking.

use std::collections::HashMap;

use super::super::SpeakerId;
use super::super::campplus::{CampPlus, Embedding};
use super::super::evidence::{Evidence, Interval, ParticipantKey};
use super::super::floor::{Floor, POLL_MS};
use super::wav::WavSpanReader;
use super::{SessionVoiceCache, overlaps_span};
use crate::meeting::{MeetingSource, TranscriptEntry};

/// Minimum clean solo turn duration eligible to enroll a speaker's centroid.
const MIN_ENROLL_MS: u64 = 1_500;
/// Minimum total enrolled solo speech before a speaker's centroid is active.
const MIN_ACTIVE_SOLO_MS: u64 = 2_400;
/// Maximum AX poll duration tolerated on an enrollment turn.
const MAX_ENROLL_LOOK_MS: u64 = 400;
const MAX_ENROLL_TURNS: usize = 20;

pub(super) struct SpeakerProfile {
    pub(super) key: ParticipantKey,
    pub(super) centroid: Embedding,
    pub(super) prototypes: Vec<Embedding>,
    pub(super) cohort_mean: f32,
    pub(super) cohort_std: f32,
    pub(super) enrolled_turns: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct RankedMatch {
    pub(super) key: ParticipantKey,
    pub(super) raw_cos: f32,
    pub(super) as_norm: f32,
}

pub(super) struct VoiceBank {
    pub(super) profiles: Vec<SpeakerProfile>,
    pub(super) has_unenrolled_remote: bool,
}

impl VoiceBank {
    pub(super) fn from_candidates(
        remote_keys: &[ParticipantKey],
        candidates: &HashMap<ParticipantKey, Vec<(u64, Embedding)>>,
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
            // Shared conference-room mic guard: bimodal / incoherent voice cluster under one tile.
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
                let floor = (mean_sim - 2.5 * std).max(0.42);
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
            let Some(centroid) = weighted_centroid(kept) else {
                continue;
            };
            let prototypes = select_prototypes(kept, &centroid);
            profiles.push(SpeakerProfile {
                key,
                centroid,
                prototypes,
                cohort_mean: 0.10,
                cohort_std: 0.10,
                enrolled_turns: kept.len(),
            });
        }

        if profiles.len() >= 3 {
            let centroids: Vec<Embedding> = profiles.iter().map(|p| p.centroid.clone()).collect();
            for (i, p) in profiles.iter_mut().enumerate() {
                let others: Vec<f32> = centroids
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| j != i)
                    .map(|(_, c)| p.centroid.cosine(c))
                    .collect();
                let mean = others.iter().sum::<f32>() / others.len() as f32;
                let var = others.iter().map(|s| (s - mean) * (s - mean)).sum::<f32>()
                    / others.len() as f32;
                p.cohort_mean = mean;
                p.cohort_std = var.sqrt().max(0.08);
            }
        }
        let has_unenrolled_remote = profiles.len() < remote_keys.len();
        Self {
            profiles,
            has_unenrolled_remote,
        }
    }

    fn raw_score(&self, emb: &Embedding, profile: &SpeakerProfile) -> f32 {
        let mut best = emb.cosine(&profile.centroid);
        for proto in &profile.prototypes {
            best = best.max(0.97 * emb.cosine(proto));
        }
        best
    }

    pub(super) fn score(&self, emb: &Embedding, key: ParticipantKey) -> Option<f32> {
        let profile = self.profiles.iter().find(|p| p.key == key)?;
        Some(self.raw_score(emb, profile))
    }

    pub(super) fn rank(&self, emb: &Embedding) -> Vec<RankedMatch> {
        let raw_scores: Vec<(usize, f32)> = self
            .profiles
            .iter()
            .enumerate()
            .map(|(idx, p)| (idx, self.raw_score(emb, p)))
            .collect();
        if raw_scores.is_empty() {
            return Vec::new();
        }
        // Utterance-side cohort statistics (impostor scores excluding top-1 when >= 3 speakers).
        let mut sorted_raw: Vec<f32> = raw_scores.iter().map(|&(_, s)| s).collect();
        sorted_raw.sort_by(|a, b| b.total_cmp(a));
        let impostors = if sorted_raw.len() >= 3 {
            &sorted_raw[1..]
        } else {
            &sorted_raw[..]
        };
        let utt_mean = impostors.iter().sum::<f32>() / impostors.len() as f32;
        let utt_var = impostors
            .iter()
            .map(|s| (s - utt_mean) * (s - utt_mean))
            .sum::<f32>()
            / impostors.len() as f32;
        let utt_std = utt_var.sqrt().max(0.08);

        let mut matches: Vec<RankedMatch> = raw_scores
            .into_iter()
            .map(|(idx, raw_cos)| {
                let p = &self.profiles[idx];
                let z_spk = (raw_cos - p.cohort_mean) / p.cohort_std;
                let z_utt = (raw_cos - utt_mean) / utt_std;
                let as_norm = if self.profiles.len() >= 3 {
                    0.5 * (z_spk + z_utt)
                } else {
                    raw_cos * 5.0
                };
                RankedMatch {
                    key: p.key,
                    raw_cos,
                    as_norm,
                }
            })
            .collect();
        matches.sort_by(|a, b| {
            let sa = a.raw_cos + 0.03 * a.as_norm;
            let sb = b.raw_cos + 0.03 * b.as_norm;
            sb.total_cmp(&sa)
        });
        matches
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn enroll_bank(
    entries: &[TranscriptEntry],
    named_entries: &[TranscriptEntry],
    key_by_id: &HashMap<SpeakerId, ParticipantKey>,
    corrected: &[Interval],
    evidence: &[Evidence],
    heard: &Floor,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> VoiceBank {
    let mut remote_keys = Vec::new();
    for ev in evidence {
        if let Evidence::Participant(p) = ev
            && !p.is_local
            && p.name.is_some()
            && !remote_keys.contains(&p.key)
        {
            remote_keys.push(p.key);
        }
    }

    let mut eligible: HashMap<ParticipantKey, Vec<(u64, u64)>> = HashMap::new();
    for (entry, named) in entries.iter().zip(named_entries) {
        if entry.source != MeetingSource::System {
            continue;
        }
        let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
        if dur_ms < MIN_ENROLL_MS {
            continue;
        }
        let Some(ref sid) = named.speaker else {
            continue;
        };
        let Some(&who) = key_by_id.get(sid) else {
            continue;
        };
        if overlaps_span(entry.start_ms, entry.end_ms, corrected)
            || has_slow_look(evidence, entry.start_ms, entry.end_ms)
            || heard
                .within(
                    entry.start_ms.saturating_sub(POLL_MS),
                    entry.end_ms + POLL_MS,
                )
                .any(|st| st.against(who))
        {
            continue;
        }
        eligible
            .entry(who)
            .or_default()
            .push((entry.start_ms, entry.end_ms));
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
            } else {
                (s_ms, e_ms)
            };
            if let Some((emb, stats)) = cache.embed_span(embedder, wav, clip_s, clip_e)
                && stats.voiced_ratio >= 0.50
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

    VoiceBank::from_candidates(&remote_keys, &candidates)
}

fn weighted_centroid(turns: &[(u64, Embedding)]) -> Option<Embedding> {
    let first = turns.first()?;
    let mut sum = vec![0.0_f32; first.1.dim()];
    for (dur_ms, emb) in turns {
        let weight = (*dur_ms as f32 / 1_000.0).clamp(1.0, 6.0);
        for (acc, &v) in sum.iter_mut().zip(emb.as_slice()) {
            *acc += weight * v;
        }
    }
    Embedding::from_raw(sum)
}

fn select_prototypes(turns: &[(u64, Embedding)], centroid: &Embedding) -> Vec<Embedding> {
    if turns.len() < 8 {
        return Vec::new();
    }
    let mut chosen: Vec<Embedding> = Vec::new();
    if let Some((_, farthest)) = turns
        .iter()
        .filter(|(_, e)| e.cosine(centroid) >= 0.52)
        .min_by(|a, b| a.1.cosine(centroid).total_cmp(&b.1.cosine(centroid)))
    {
        chosen.push(farthest.clone());
    }
    chosen
}

fn has_slow_look(evidence: &[Evidence], start_ms: u64, end_ms: u64) -> bool {
    evidence.iter().any(|ev| {
        matches!(
            ev,
            Evidence::Floor { at_ms, took_ms, .. }
                if *at_ms >= start_ms.saturating_sub(POLL_MS)
                    && *at_ms <= end_ms + POLL_MS
                    && *took_ms > MAX_ENROLL_LOOK_MS
        )
    })
}
