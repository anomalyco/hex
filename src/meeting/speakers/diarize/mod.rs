//! Pure-Rust, cross-platform audio-only speaker diarization (`Labs › Speaker
//! diarization`) over `<meeting>/system.wav` on macOS, Windows, and Linux.
//!
//! Runs with zero UI-ring, Accessibility, or compositor dependency, minting
//! ephemeral per-meeting `Speaker 1`, `Speaker 2`, … clusters (`NameSource::Voice`)
//! when two or more distinct voices speak, and abstaining cleanly to `Them`
//! (or `Speaker` on imported audio) on single-speaker calls, short overlaps,
//! and low-margin grunts.
//!
//! Biometric privacy invariant: every 192-d [`Embedding`], seed, and cluster
//! profile lives strictly in process RAM, implements neither `Serialize` nor
//! `Debug`, zeroizes on drop, and writes zero biometric bytes to disk.

pub(super) mod cluster;
pub(super) mod fuse;
pub(super) mod multiturn;
pub(super) mod resegment;
pub(super) mod seeds;

use std::path::Path;
use std::time::{Duration, Instant};

use super::calibrate::Calibration;
use super::evidence::Interval;
use super::floor::{POLL_MS, State};
use super::model;
use super::names::Named;
use super::prepared::PreparedEvidence;
use super::voiceprints::{SessionVoiceCache, WavSpanReader, shared_embedder};
use super::{SpeakerId, Speakers, VoiceCluster};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingSource, TranscriptEntry};
use cluster::{ClusteredVoices, MIN_CLUSTER_SEEDS, cluster_seeds};
use resegment::{Resegmented, resegment_entries};
use seeds::{SoloFloorHold, count_candidate_windows, extract_seeds};

/// Recorded in `MeetingManifest::diarizer_version` when final audio diarization
/// runs so future clustering changes never silently rewrite finished meetings.
pub(in crate::meeting) const DIARIZER_VERSION: u8 = 2;

/// Minimum new remote timeline before live diarization re-runs AHC (`20 s`).
const LIVE_RECLUSTER_MS: u64 = 20_000;
/// Minimum additional candidate seed windows triggering an earlier live AHC run.
const LIVE_RECLUSTER_NEW_SEEDS: usize = 8;
/// Bounded wall-clock budget for a live incremental diarization pass.
const LIVE_BUDGET: Duration = Duration::from_secs(4);
/// Shortest cancellable wall-clock budget for the final post-meeting
/// diarization pass; [`final_budget`] extends it for longer recordings.
const MIN_FINAL_BUDGET: Duration = Duration::from_secs(42);
/// The final pass may take up to one part in this many of the recording's
/// length. An idle M1 needs roughly a fourteenth (#4989), so a busy or slower
/// computer still reaches the last line.
const FINAL_BUDGET_DIVISOR: u64 = 4;
/// Longest final budget: the finished transcript and its Markdown copy wait
/// for this pass. At the M1's rate it still covers a three-hour recording.
const MAX_FINAL_BUDGET: Duration = Duration::from_secs(15 * 60);
/// Recorded in `MeetingManifest::warnings` when the budget cut the pass short.
pub(in crate::meeting::speakers) const CUT_SHORT_WARNING: &str =
    "speaker labelling ran out of time, so some lines may have no speaker";
/// Share of the final budget for retrying abstained entries as multi-turn
/// exchanges, spent only after every entry got its ordinary scoring. Live
/// passes skip multi-turn splitting entirely.
const MULTI_TURN_BUDGET: Duration = Duration::from_secs(8);

/// Non-biometric temporal span history aligning `Speaker 1 … Speaker N` across
/// live incremental passes and into finalization so late joiners or newly
/// resolved early turns never swap earlier speaker numbers.
#[derive(Clone, Default)]
pub(in crate::meeting::speakers) struct VoiceSpanHistory {
    entries: Vec<(SpeakerId, VoiceCluster, Vec<Interval>)>,
}

impl VoiceSpanHistory {
    pub(in crate::meeting::speakers) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn alias_clusters(
        &mut self,
        active_clusters: &[usize],
        cluster_spans: &[Vec<Interval>],
        num_clusters: usize,
        known: &mut Speakers,
    ) -> (Speakers, Vec<Option<SpeakerId>>) {
        let mut cluster_to_id = vec![None; num_clusters];
        if active_clusters.len() < 2 {
            return (Speakers::default(), cluster_to_id);
        }

        let mut assigned_pairs: Vec<Option<(SpeakerId, VoiceCluster)>> =
            vec![None; active_clusters.len()];

        if !self.entries.is_empty() {
            let new_totals: Vec<u64> = active_clusters
                .iter()
                .map(|&c| total_span_ms(&cluster_spans[c]))
                .collect();
            let prev_totals: Vec<u64> = self
                .entries
                .iter()
                .map(|(_, _, spans)| total_span_ms(spans))
                .collect();

            // A cluster id a call-app participant took over (`Labs › Name
            // voices from call apps`) now means that participant: it is never
            // reused for an anonymous voice, which takes a fresh id instead.
            let bound: Vec<bool> = self
                .entries
                .iter()
                .map(|(id, _, _)| known.find(id).is_some_and(|s| s.key.is_some()))
                .collect();
            let mut pairs: Vec<(u64, usize, usize)> = Vec::new();
            for (i, &c) in active_clusters.iter().enumerate() {
                for (j, (_, _, prev_spans)) in self.entries.iter().enumerate() {
                    if bound[j] {
                        continue;
                    }
                    let ov = intervals_overlap_ms(&cluster_spans[c], prev_spans);
                    let min_tot = new_totals[i].min(prev_totals[j]).max(1);
                    if ov > 0 && ov * 4 >= min_tot {
                        pairs.push((ov, i, j));
                    }
                }
            }
            pairs.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| a.1.cmp(&b.1))
                    .then_with(|| a.2.cmp(&b.2))
            });

            let mut used_new = vec![false; active_clusters.len()];
            let mut used_prev = vec![false; self.entries.len()];
            for (_, i, j) in pairs {
                if used_new[i] || used_prev[j] {
                    continue;
                }
                used_new[i] = true;
                used_prev[j] = true;
                let (ref id, ref vc, _) = self.entries[j];
                assigned_pairs[i] = Some((id.clone(), vc.clone()));
                self.entries[j]
                    .2
                    .clone_from(&cluster_spans[active_clusters[i]]);
            }
        }

        for (i, &c) in active_clusters.iter().enumerate() {
            if assigned_pairs[i].is_some() {
                continue;
            }
            let vc = next_unused_voice_cluster(&self.entries, known);
            let id = reuse_or_mint_voice_id(known, &vc);
            self.entries
                .push((id.clone(), vc.clone(), cluster_spans[c].clone()));
            assigned_pairs[i] = Some((id, vc));
        }

        let mut table_rows: Vec<(SpeakerId, VoiceCluster)> =
            Vec::with_capacity(active_clusters.len());
        for (i, &c) in active_clusters.iter().enumerate() {
            if let Some((id, vc)) = assigned_pairs[i].take() {
                cluster_to_id[c] = Some(id.clone());
                table_rows.push((id, vc));
            }
        }
        table_rows.sort_by_key(|(_, vc)| vc.number());

        let mut table = Speakers::default();
        for (id, vc) in table_rows {
            table.add_voice_with_id(id, vc);
        }
        (table, cluster_to_id)
    }
}

/// Stateful bounded-CPU live diarizer attached to [`super::naming::LiveNames`].
#[derive(Default)]
pub(in crate::meeting::speakers) struct LiveDiarizer {
    last_cluster_audio_ms: u64,
    last_candidate_windows: usize,
    cached_voices: ClusteredVoices,
    history: VoiceSpanHistory,
    last_logged_clusters: usize,
}

impl LiveDiarizer {
    pub(in crate::meeting::speakers) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(in crate::meeting::speakers) fn into_history(self) -> Option<VoiceSpanHistory> {
        (!self.history.is_empty()).then_some(self.history)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::meeting::speakers) fn diarize_live(
        &mut self,
        directory: &Path,
        entries: Vec<TranscriptEntry>,
        entry_words: &[Vec<WordTiming>],
        floor_holds: &[SoloFloorHold],
        known: &mut Speakers,
        voice_cache: &mut SessionVoiceCache,
        model_override: Option<&Path>,
    ) -> Named {
        voice_cache.reset_for(directory);
        let cand_windows = count_candidate_windows(&entries);
        if cand_windows < 2 * MIN_CLUSTER_SEEDS {
            return Named {
                speakers: Speakers::default(),
                entries,
            };
        }

        let Some((embedder, mut wav)) = open_embedder_and_wav(directory, model_override) else {
            return Named {
                speakers: Speakers::default(),
                entries,
            };
        };

        let max_remote_ms = entries
            .iter()
            .filter(|e| e.source == MeetingSource::System)
            .map(|e| e.end_ms)
            .max()
            .unwrap_or(0);
        let should_recluster = self.last_cluster_audio_ms == 0
            || max_remote_ms >= self.last_cluster_audio_ms + LIVE_RECLUSTER_MS
            || cand_windows >= self.last_candidate_windows + LIVE_RECLUSTER_NEW_SEEDS;

        let deadline = Instant::now() + LIVE_BUDGET;
        if should_recluster {
            let (seeds, _) = extract_seeds(
                &entries,
                floor_holds,
                &embedder,
                &mut wav,
                voice_cache,
                deadline,
            );
            self.last_cluster_audio_ms = max_remote_ms.max(1);
            self.last_candidate_windows = cand_windows;
            self.cached_voices = cluster_seeds(&seeds);
        }

        if self.cached_voices.profiles.len() < 2 {
            return Named {
                speakers: Speakers::default(),
                entries,
            };
        }

        let reseg = resegment_entries(
            &entries,
            entry_words,
            &self.cached_voices,
            &embedder,
            &mut wav,
            voice_cache,
            deadline,
            None,
        );
        let named = apply_resegmentation(
            reseg,
            self.cached_voices.profiles.len(),
            &mut self.history,
            known,
        );
        if named.speakers.0.len() != self.last_logged_clusters {
            self.last_logged_clusters = named.speakers.0.len();
            let meeting = directory.file_name().unwrap_or_default().to_string_lossy();
            log_diarization(&meeting, "live", self.last_candidate_windows, &named);
        }
        named
    }
}

/// How far [`diarize_final`] got.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::meeting::speakers) enum FinalPass {
    /// The model or audio track was absent, so the lines are unchanged.
    Unavailable,
    /// The whole recording was evaluated, even if `k <= 1` abstained cleanly.
    Finished,
    /// The budget ran out first, so later lines were never scored.
    CutShort,
}

impl FinalPass {
    fn ran(meeting: &str, budget: Duration, cut_short: bool) -> Self {
        if !cut_short {
            return Self::Finished;
        }
        tracing::warn!(
            meeting,
            budget_ms = budget.as_millis() as u64,
            "meeting speaker diarization ran out of time"
        );
        Self::CutShort
    }
}

/// Runs full post-meeting audio diarization on `<directory>/system.wav`.
#[allow(clippy::too_many_arguments)]
pub(in crate::meeting::speakers) fn diarize_final(
    directory: &Path,
    meeting_id: &str,
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    floor_holds: &[SoloFloorHold],
    known: &mut Speakers,
    voice_cache: &mut SessionVoiceCache,
    carried_history: Option<VoiceSpanHistory>,
    model_override: Option<&Path>,
) -> (Named, FinalPass) {
    voice_cache.reset_for(directory);
    let Some((embedder, mut wav)) = open_embedder_and_wav(directory, model_override) else {
        return (
            Named {
                speakers: Speakers::default(),
                entries,
            },
            FinalPass::Unavailable,
        );
    };

    let budget = final_budget(&entries);
    let deadline = Instant::now() + budget;
    let (seeds, seeds_cut_short) = extract_seeds(
        &entries,
        floor_holds,
        &embedder,
        &mut wav,
        voice_cache,
        deadline,
    );
    let seed_count = seeds.len();
    let voices = cluster_seeds(&seeds);
    if voices.profiles.len() < 2 {
        let named = Named {
            speakers: Speakers::default(),
            entries,
        };
        log_diarization(meeting_id, "final", seed_count, &named);
        return (named, FinalPass::ran(meeting_id, budget, seeds_cut_short));
    }

    let reseg = resegment_entries(
        &entries,
        entry_words,
        &voices,
        &embedder,
        &mut wav,
        voice_cache,
        deadline,
        Some(MULTI_TURN_BUDGET),
    );
    let cut_short = seeds_cut_short || reseg.cut_short;
    let mut history = carried_history.unwrap_or_default();
    let named = apply_resegmentation(reseg, voices.profiles.len(), &mut history, known);
    log_diarization(meeting_id, "final", seed_count, &named);
    (named, FinalPass::ran(meeting_id, budget, cut_short))
}

/// The final pass's wall-clock budget: its work grows with the recording, so
/// a fixed budget would leave the end of a long one without speakers.
fn final_budget(entries: &[TranscriptEntry]) -> Duration {
    #[cfg(test)]
    if let Some(budget) = budget_tests::FORCED_BUDGET.get() {
        return budget;
    }
    let remote_end_ms = entries
        .iter()
        .filter(|e| e.source == MeetingSource::System)
        .map(|e| e.end_ms)
        .max()
        .unwrap_or(0);
    Duration::from_millis(remote_end_ms / FINAL_BUDGET_DIVISOR)
        .clamp(MIN_FINAL_BUDGET, MAX_FINAL_BUDGET)
}

/// Extracts calibrated unambiguous solo floor holds from `PreparedEvidence`,
/// if any, so two seeds under distinct verified floor holders cannot merge.
pub(in crate::meeting::speakers) fn solo_floor_holds(
    prepared: &mut PreparedEvidence,
    calibration: Calibration,
) -> Vec<SoloFloorHold> {
    let Calibration::Healthy(timing) = calibration else {
        return Vec::new();
    };
    let local = prepared.roster.local();
    let trim_ms = timing.release_tail_ms.saturating_sub(POLL_MS);
    let (heard, _, _, _) = prepared.heard_pair(timing.onset_lag_ms, trim_ms);
    let mut holds = Vec::new();
    for (s, e, st) in heard.stretches() {
        if let State::Held(who) = st
            && Some(who) != local
            && e > s.max(0)
        {
            holds.push(SoloFloorHold {
                span: Interval::new(s.max(0) as u64, e as u64),
                holder: who,
            });
        }
    }
    holds
}

fn apply_resegmentation(
    mut reseg: Resegmented,
    num_clusters: usize,
    history: &mut VoiceSpanHistory,
    known: &mut Speakers,
) -> Named {
    let (speakers, cluster_to_id) = history.alias_clusters(
        &reseg.active_clusters,
        &reseg.cluster_spans,
        num_clusters,
        known,
    );
    for (entry, assigned) in reseg.entries.iter_mut().zip(&reseg.assignments) {
        entry.speaker = assigned.and_then(|c| cluster_to_id.get(c).cloned().flatten());
    }
    Named {
        speakers,
        entries: reseg.entries,
    }
}

fn open_embedder_and_wav(
    directory: &Path,
    model_override: Option<&Path>,
) -> Option<(std::sync::Arc<super::campplus::CampPlus>, WavSpanReader)> {
    let auto_model = model_override
        .is_none()
        .then(model::installed_or_kick_background)
        .flatten();
    let model_path = model_override.or(auto_model.as_deref())?;
    let embedder = shared_embedder(model_path)?;
    let wav = WavSpanReader::open(&directory.join("system.wav"))?;
    Some((embedder, wav))
}

fn next_unused_voice_cluster(
    history: &[(SpeakerId, VoiceCluster, Vec<Interval>)],
    known: &Speakers,
) -> VoiceCluster {
    (1..)
        .find(|&n| {
            !history.iter().any(|(_, vc, _)| vc.number() == n)
                && !known
                    .0
                    .iter()
                    .any(|s| s.voice.as_ref().is_some_and(|vc| vc.number() == n))
        })
        .and_then(VoiceCluster::numbered)
        .expect("a meeting has fewer voice clusters than u32::MAX")
}

fn reuse_or_mint_voice_id(known: &mut Speakers, vc: &VoiceCluster) -> SpeakerId {
    if let Some(existing) = known
        .0
        .iter()
        .find(|s| s.name.is_none() && s.voice.as_ref() == Some(vc))
    {
        return existing.id.clone();
    }
    known.add_voice(vc.clone())
}

fn total_span_ms(spans: &[Interval]) -> u64 {
    spans
        .iter()
        .map(|iv| iv.end_ms().saturating_sub(iv.start_ms()))
        .sum()
}

fn intervals_overlap_ms(a: &[Interval], b: &[Interval]) -> u64 {
    let mut total = 0_u64;
    for ia in a {
        for ib in b {
            if ib.end_ms() <= ia.start_ms() {
                continue;
            }
            if ib.start_ms() >= ia.end_ms() {
                break;
            }
            let s = ia.start_ms().max(ib.start_ms());
            let e = ia.end_ms().min(ib.end_ms());
            total += e.saturating_sub(s);
        }
    }
    total
}

fn log_diarization(meeting: &str, pass: &'static str, seeds: usize, named: &Named) {
    let remote_lines = named
        .entries
        .iter()
        .filter(|e| e.source == MeetingSource::System)
        .count();
    let attributed_lines = named.entries.iter().filter(|e| e.speaker.is_some()).count();
    tracing::info!(
        meeting,
        pass,
        seeds,
        clusters = named.speakers.0.len(),
        remote_lines,
        attributed_lines,
        "meeting speakers diarized"
    );
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod budget_tests;

#[cfg(test)]
mod multiturn_tests;

#[cfg(test)]
mod fuse_e2e_tests;
