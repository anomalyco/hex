//! Ephemeral in-RAM speaker voiceprint bootstrapping and overlap-abstaining
//! turn attribution for Labs › Speaker names.
//!
//! Clean solo turns already named by the call app's speaking ring (`>= 1.5 s`
//! with clean audio and floor margins) enroll per-speaker L2-normalized CAM++
//! centroids strictly in process RAM. Remaining unnamed remote turns are
//! scored against those centroids with duration, open-set cosine, runner-up
//! margin, and overlap abstention gates so short grunts and simultaneous
//! speech stay `Them`.
//!
//! Biometric privacy invariant: embeddings and centroids live exclusively in
//! RAM for a single meeting and are `zeroize`d on drop; zero biometric bytes
//! ever touch `speakers.ndjson`, `manifest.json`, logs, or disk.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::calibrate::{Calibration, Timing};
use super::campplus::{CampPlus, Embedding};
use super::evidence::{Evidence, Interval, ParticipantKey};
use super::fbank::{FbankExtractor, SAMPLE_RATE, SignalStats};
use super::floor::{Floor, POLL_MS, Roster, State};
use super::names::name_lines;
use super::resolve::{Attribution, CONTINUOUS_GAP_MS, Said, Why, WhyNot};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingSource, TranscriptEntry};

/// Minimum clean solo turn duration eligible to enroll a speaker's centroid.
const MIN_ENROLL_MS: u64 = 1_500;
/// Minimum total enrolled solo speech before a speaker's centroid is active.
const MIN_ACTIVE_SOLO_MS: u64 = 2_400;
/// Hard floor below which zero-ring vocalizations always abstain to `Them`.
const MIN_ZERO_RING_TURN_MS: u64 = 600;
/// Minimum duration when the call app's own ring also touched the speaker.
const MIN_RING_SUPPORTED_MS: u64 = 340;
/// Maximum AX poll duration tolerated on an enrollment turn.
const MAX_ENROLL_LOOK_MS: u64 = 400;
/// Sliding acoustic window (1.4 s) and hop (0.35 s) for multi-speaker splits.
const SLIDE_WINDOW_MS: u64 = 1_400;
const SLIDE_HOP_MS: u64 = 350;

/// Process-wide singleton holding the compiled `CampPlus` ONNX plan once loaded
/// (model weights only, zero user data).
type CachedEmbedder = Mutex<Option<(PathBuf, Arc<CampPlus>)>>;

fn shared_embedder(model_path: &Path) -> Option<Arc<CampPlus>> {
    static LOADED: OnceLock<CachedEmbedder> = OnceLock::new();
    let slot = LOADED.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_path, model)) = guard.as_ref()
        && cached_path == model_path
    {
        return Some(Arc::clone(model));
    }
    match CampPlus::from_path(model_path) {
        Ok(model) => {
            let arc = Arc::new(model);
            *guard = Some((model_path.to_path_buf(), Arc::clone(&arc)));
            Some(arc)
        }
        Err(error) => {
            tracing::warn!(%error, "could not initialize speaker embedding model");
            None
        }
    }
}

/// Ephemeral per-meeting memo of `(start_ms, end_ms)` clip embeddings used
/// inside `LiveNames` so rolling transcript refreshes only embed newly added
/// audio spans. Dropped and zeroized as soon as the meeting ends.
#[derive(Default)]
pub(super) struct SessionVoiceCache {
    directory: Option<PathBuf>,
    spans: HashMap<(u64, u64), Option<(Embedding, SignalStats)>>,
}

impl Drop for SessionVoiceCache {
    fn drop(&mut self) {
        self.spans.clear();
    }
}

impl SessionVoiceCache {
    fn reset_for(&mut self, directory: &Path) {
        if self.directory.as_deref() != Some(directory) {
            self.spans.clear();
            self.directory = Some(directory.to_path_buf());
        }
    }

    fn embed_span(
        &mut self,
        embedder: &CampPlus,
        wav: &mut WavSpanReader,
        start_ms: u64,
        end_ms: u64,
    ) -> Option<(Embedding, SignalStats)> {
        if let Some(cached) = self.spans.get(&(start_ms, end_ms)) {
            return cached.clone();
        }
        let computed = wav.read_range_ms(start_ms, end_ms).and_then(|slice| {
            if slice.len() <= 400 {
                return None;
            }
            let stats = FbankExtractor::signal_stats(&slice);
            embedder.embed(&slice).map(|emb| (emb, stats))
        });
        if self.spans.len() < 8_192 {
            self.spans.insert((start_ms, end_ms), computed.clone());
        }
        computed
    }
}

struct SpeakerProfile {
    key: ParticipantKey,
    centroid: Embedding,
    prototypes: Vec<Embedding>,
    cohort_mean: f32,
    cohort_std: f32,
    enrolled_turns: usize,
}

#[derive(Clone, Copy)]
struct RankedMatch {
    key: ParticipantKey,
    raw_cos: f32,
    as_norm: f32,
}

struct VoiceBank {
    profiles: Vec<SpeakerProfile>,
    has_unenrolled_remote: bool,
}

impl VoiceBank {
    fn raw_score(&self, emb: &Embedding, profile: &SpeakerProfile) -> f32 {
        let mut best = emb.cosine(&profile.centroid);
        for proto in &profile.prototypes {
            best = best.max(0.97 * emb.cosine(proto));
        }
        best
    }

    fn score(&self, emb: &Embedding, key: ParticipantKey) -> Option<f32> {
        let profile = self.profiles.iter().find(|p| p.key == key)?;
        Some(self.raw_score(emb, profile))
    }

    fn rank(&self, emb: &Embedding) -> Vec<RankedMatch> {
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
        // Sort primarily by raw cosine when < 3 speakers, or combined raw + AS-norm rank
        matches.sort_by(|a, b| {
            let sa = a.raw_cos + 0.03 * a.as_norm;
            let sb = b.raw_cos + 0.03 * b.as_norm;
            sb.total_cmp(&sa)
        });
        matches
    }
}

/// Refines Phase 1 speaker attributions using ephemeral in-RAM voiceprints
/// bootstrapped from clean AX-attributed solo turns on `<directory>/system.wav`.
pub(super) fn refine_with_voiceprints(
    (directory, model_path): (&Path, &Path),
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    attributions: Vec<Attribution>,
    evidence: &[Evidence],
    calibration: Calibration,
    cache: &mut SessionVoiceCache,
) -> (Vec<TranscriptEntry>, Vec<Attribution>) {
    let Some(timing) = calibration.timing() else {
        return (entries, attributions);
    };
    let roster = Roster::of(evidence);
    if roster.only_remote().is_some() {
        return (entries, attributions);
    }
    let wav_path = directory.join("system.wav");
    let Some(mut wav) = WavSpanReader::open(&wav_path) else {
        return (entries, attributions);
    };
    let Some(embedder) = shared_embedder(model_path) else {
        return (entries, attributions);
    };
    cache.reset_for(directory);

    let seen = Floor::seen(evidence, &roster);
    let trim_ms = timing.release_tail_ms.saturating_sub(POLL_MS);
    let heard = seen.heard(timing.onset_lag_ms, trim_ms);
    let raw_heard = seen.heard(timing.onset_lag_ms, 0);

    // Determine which entries Phase 1 already named cleanly.
    let p1_named = name_lines(&entries, &attributions, evidence);
    let key_by_speaker_id: HashMap<_, _> =
        build_speaker_key_map(&entries, &p1_named.entries, &attributions);

    let bank = enroll_bank(
        &entries,
        &p1_named.entries,
        &key_by_speaker_id,
        &attributions,
        evidence,
        &heard,
        &embedder,
        &mut wav,
        cache,
    );
    if bank.profiles.is_empty() {
        return (entries, attributions);
    }

    apply_voiceprints(
        &entries,
        &p1_named.entries,
        entry_words,
        &attributions,
        &key_by_speaker_id,
        &bank,
        (&heard, &raw_heard),
        &embedder,
        &mut wav,
        cache,
        timing,
    )
}

fn build_speaker_key_map(
    raw_entries: &[TranscriptEntry],
    named_entries: &[TranscriptEntry],
    attributions: &[Attribution],
) -> HashMap<super::SpeakerId, ParticipantKey> {
    let mut out = HashMap::new();
    for (raw, named) in raw_entries.iter().zip(named_entries) {
        let Some(ref id) = named.speaker else {
            continue;
        };
        if out.contains_key(id) {
            continue;
        }
        let span = Interval::new(raw.start_ms, raw.end_ms.max(raw.start_ms));
        for attr in attributions {
            if attr.span.start_ms() < span.end_ms()
                && span.start_ms() < attr.span.end_ms()
                && let Said::By(who, _) = attr.said
            {
                out.insert(id.clone(), who);
                break;
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn enroll_bank(
    entries: &[TranscriptEntry],
    named_entries: &[TranscriptEntry],
    key_by_id: &HashMap<super::SpeakerId, ParticipantKey>,
    attributions: &[Attribution],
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

    const MAX_ENROLL_TURNS: usize = 20;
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
        if overlaps_corrected(entry.start_ms, entry.end_ms, attributions)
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
        // Prefer turns >= 2.0 s when abundant, evenly sampled across the call so
        // enrollment takes <= 20 embeddings per speaker regardless of call length.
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
            // Embed a centered <= 3.0 s slice for fast, consistent enrollment.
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

    let mut profiles = Vec::new();
    for &key in &remote_keys {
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
            let var =
                others.iter().map(|s| (s - mean) * (s - mean)).sum::<f32>() / others.len() as f32;
            p.cohort_mean = mean;
            p.cohort_std = var.sqrt().max(0.08);
        }
    }
    let has_unenrolled_remote = profiles.len() < remote_keys.len();
    VoiceBank {
        profiles,
        has_unenrolled_remote,
    }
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
    // Up to 2 supplementary medoids capturing pitch/register variation (e.g. lively vs calm).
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

#[allow(clippy::too_many_arguments)]
fn apply_voiceprints(
    entries: &[TranscriptEntry],
    named_entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    attributions: &[Attribution],
    key_by_id: &HashMap<super::SpeakerId, ParticipantKey>,
    bank: &VoiceBank,
    (heard, raw_heard): (&Floor, &Floor),
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    _timing: Timing,
) -> (Vec<TranscriptEntry>, Vec<Attribution>) {
    let mut out_entries = Vec::with_capacity(entries.len() + 16);
    let mut added_spans: Vec<(Interval, Said)> = Vec::new();
    let mut prev_remote_speaker: Option<(ParticipantKey, u64)> = None;

    for (idx, (entry, named)) in entries.iter().zip(named_entries).enumerate() {
        if entry.source != MeetingSource::System {
            out_entries.push(entry.clone());
            continue;
        }
        if let Some(ref sid) = named.speaker {
            if let Some(&who) = key_by_id.get(sid) {
                prev_remote_speaker = Some((who, entry.end_ms));
            }
            out_entries.push(entry.clone());
            continue;
        }
        if overlaps_corrected(entry.start_ms, entry.end_ms, attributions) {
            out_entries.push(entry.clone());
            continue;
        }

        let words = entry_words.get(idx).filter(|w| !w.is_empty());
        if let Some(native_words) = words
            && let Some([(left_e, left_who), (right_e, right_who)]) =
                try_voice_split_handoff(entry, native_words, bank, embedder, wav)
        {
            added_spans.push((
                Interval::new(left_e.start_ms, left_e.end_ms.max(left_e.start_ms + 1)),
                Said::By(left_who, Why::HeldFloor),
            ));
            added_spans.push((
                Interval::new(right_e.start_ms, right_e.end_ms.max(right_e.start_ms + 1)),
                Said::By(right_who, Why::HeldFloor),
            ));
            prev_remote_speaker = Some((right_who, right_e.end_ms));
            out_entries.push(left_e);
            out_entries.push(right_e);
            continue;
        }

        if let Some(winner) = score_unnamed_entry(
            entry,
            bank,
            heard,
            raw_heard,
            prev_remote_speaker,
            embedder,
            wav,
            cache,
        ) {
            added_spans.push((
                Interval::new(entry.start_ms, entry.end_ms.max(entry.start_ms + 1)),
                Said::By(winner, Why::HeldFloor),
            ));
            prev_remote_speaker = Some((winner, entry.end_ms));
        }
        out_entries.push(entry.clone());
    }

    if added_spans.is_empty() {
        return (out_entries, attributions.to_vec());
    }

    let merged_attributions = merge_voice_attributions(&out_entries, attributions, &added_spans);
    (out_entries, merged_attributions)
}

#[allow(clippy::too_many_arguments)]
fn score_unnamed_entry(
    entry: &TranscriptEntry,
    bank: &VoiceBank,
    heard: &Floor,
    raw_heard: &Floor,
    prev_remote: Option<(ParticipantKey, u64)>,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<ParticipantKey> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if dur_ms < MIN_RING_SUPPORTED_MS {
        return None;
    }
    let clip_start = entry.start_ms.saturating_sub(90);
    let clip_end = entry.end_ms + 90;
    let (emb, stats) = cache.embed_span(embedder, wav, clip_start, clip_end)?;
    if stats.voiced_ratio < 0.28 || stats.rms < 1.5e-4 {
        return None;
    }

    let ranked = bank.rank(&emb);
    let first = *ranked.first()?;
    let best_key = first.key;
    let cos_1 = first.raw_cos;
    let second = ranked.get(1).copied();
    let raw_cos_2 = second.map_or(0.0, |m| m.raw_cos);
    let z_1 = first.as_norm;
    let z_2 = second.map_or(0.0, |m| m.as_norm);
    let z_margin = second.map_or(2.5, |m| z_1 - m.as_norm);

    let sparse_penalty = bank
        .profiles
        .iter()
        .find(|p| p.key == best_key)
        .map_or(0.0, |p| if p.enrolled_turns < 4 { 0.06 } else { 0.0 });
    let impostor_floor = if bank.has_unenrolled_remote {
        0.30
    } else {
        0.20
    };
    let eff_cos_2 = raw_cos_2.max(impostor_floor);
    let margin = cos_1 - eff_cos_2;
    let raw_margin = cos_1 - raw_cos_2;

    // Overlap & cross-talk abstention: in single-channel y = s_A + s_B, a
    // second active talker elevates raw_cos_2 / z_2 above the impostor cohort.
    if ranked.len() >= 2 {
        if cos_1 > 0.42 && raw_cos_2 > 0.42 && raw_margin < 0.16 {
            return None;
        }
        if dur_ms < 1_600 && raw_cos_2 >= 0.36 && raw_margin < 0.26 {
            return None;
        }
        if raw_cos_2 >= 0.35 && bank.profiles.len() >= 3 && z_2 >= 2.3 && z_margin < 2.0 {
            return None;
        }
    }

    // Sub-window consistency check on >= 2.2 s entries so unsplit multi-speaker
    // turns abstain to `Them` rather than taking the louder speaker's name.
    if dur_ms >= 2_200 {
        let mid_ms = entry.start_ms + dur_ms / 2;
        if let (Some((e_left, s_left)), Some((e_right, s_right))) = (
            cache.embed_span(embedder, wav, entry.start_ms, mid_ms + 200),
            cache.embed_span(embedder, wav, mid_ms.saturating_sub(200), entry.end_ms),
        ) && s_left.voiced_ratio >= 0.30
            && s_right.voiced_ratio >= 0.30
            && let (Some(l_top), Some(r_top)) =
                (bank.rank(&e_left).first(), bank.rank(&e_right).first())
            && l_top.key != r_top.key
            && l_top.raw_cos >= 0.44
            && r_top.raw_cos >= 0.44
        {
            return None;
        }
    }

    let mut ring_speakers = Vec::new();
    for st in raw_heard.within(entry.start_ms.saturating_sub(200), entry.end_ms + 200) {
        match st {
            State::Held(w) | State::Onset(w) | State::Tail(w) => {
                if !ring_speakers.contains(&w) {
                    ring_speakers.push(w);
                }
            }
            State::Handover(a, b) => {
                if !ring_speakers.contains(&a) {
                    ring_speakers.push(a);
                }
                if !ring_speakers.contains(&b) {
                    ring_speakers.push(b);
                }
            }
            State::Nobody | State::Unknown(_) => {}
        }
    }

    let ring_touches_best = ring_speakers.contains(&best_key);
    let ring_contradicts_best = !ring_speakers.is_empty() && !ring_touches_best;

    let turn_bonus = match prev_remote {
        Some((prev_who, prev_end))
            if prev_who == best_key
                && entry.start_ms.saturating_sub(prev_end) <= 1_200
                && !ring_contradicts_best =>
        {
            0.02
        }
        _ => 0.0,
    };

    if ring_touches_best && ring_speakers.len() <= 2 {
        // Case A: UI speaking ring and CAM++ voiceprint independently agree.
        let min_cos = (if dur_ms < 750 { 0.42 } else { 0.36 }) + sparse_penalty;
        if (cos_1 + turn_bonus) >= min_cos
            && raw_margin >= 0.09
            && margin >= 0.05
            && z_1 >= 1.65
            && z_margin >= 0.55
        {
            return Some(best_key);
        }
        return None;
    }

    if dur_ms < MIN_ZERO_RING_TURN_MS {
        return None;
    }

    if ring_contradicts_best {
        // Case C: Another speaker's ring is lit or lingering; abstain on short
        // interjections and require overwhelming acoustic separation otherwise.
        if dur_ms < 1_800
            || heard
                .within(entry.start_ms, entry.end_ms)
                .all(|s| matches!(s, State::Held(_)))
        {
            return None;
        }
        let ring_cos = ring_speakers
            .iter()
            .filter_map(|&rk| bank.score(&emb, rk))
            .fold(0.0_f32, f32::max);
        if cos_1 >= 0.58 + sparse_penalty
            && (cos_1 - ring_cos) >= 0.22
            && raw_margin >= 0.18
            && margin >= 0.15
            && z_1 >= 2.8
            && z_margin >= 1.2
        {
            return Some(best_key);
        }
        return None;
    }

    // Case B: Neutral floor (`Nobody`, `Local`, or unobserved window).
    let min_cos = (if dur_ms < 950 {
        0.48
    } else if dur_ms < 1_500 {
        0.43
    } else {
        0.40
    }) + sparse_penalty;
    if (cos_1 + turn_bonus) >= min_cos
        && raw_margin >= 0.11
        && margin >= 0.09
        && z_1 >= 2.05
        && z_margin >= 0.75
    {
        Some(best_key)
    } else {
        None
    }
}

fn try_voice_split_handoff(
    entry: &TranscriptEntry,
    words: &[WordTiming],
    bank: &VoiceBank,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
) -> Option<[(TranscriptEntry, ParticipantKey); 2]> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if words.len() < 4 || dur_ms < 2_400 || bank.profiles.len() < 2 {
        return None;
    }

    let mut windows: Vec<(u64, ParticipantKey, f32, f32)> = Vec::new();
    let mut win_start = entry.start_ms;
    while win_start + SLIDE_WINDOW_MS <= entry.end_ms + 150 {
        let win_end = (win_start + SLIDE_WINDOW_MS).min(entry.end_ms);
        if win_end.saturating_sub(win_start) < 1_000 {
            break;
        }
        if let Some(slice) = wav.read_range_ms(win_start, win_end)
            && slice.len() > 16_000
            && let Some(emb) = embedder.embed(&slice)
        {
            let ranked = bank.rank(&emb);
            if let Some(&top) = ranked.first() {
                let c2 = ranked.get(1).map_or(0.0, |m| m.raw_cos);
                windows.push((
                    win_start / 2 + win_end / 2,
                    top.key,
                    top.raw_cos,
                    top.raw_cos - c2,
                ));
            }
        }
        if win_start + SLIDE_WINDOW_MS >= entry.end_ms {
            break;
        }
        win_start += SLIDE_HOP_MS;
    }
    if windows.len() < 3 {
        return None;
    }

    let confident: Vec<_> = windows
        .iter()
        .copied()
        .filter(|&(_, _, c1, m)| c1 >= 0.48 && m >= 0.13)
        .collect();
    if confident.len() < 2 {
        return None;
    }
    let first_spk = confident.first()?.1;
    let second_spk = confident.last()?.1;
    if first_spk == second_spk {
        return None;
    }
    let mut seen_second = false;
    let mut last_a_mid = confident.first()?.0;
    let mut first_b_mid = confident.last()?.0;
    for (mid, spk, _, _) in confident {
        if spk == first_spk {
            if seen_second {
                return None;
            }
            last_a_mid = mid;
        } else if spk == second_spk {
            if !seen_second {
                seen_second = true;
                first_b_mid = mid;
            }
        } else {
            return None;
        }
    }
    let target_ms = last_a_mid / 2 + first_b_mid / 2;

    let mut best_cut = None;
    for cut in 1..words.len() {
        let prev_end = words[cut - 1].end_ms;
        let next_start = words[cut].start_ms;
        let gap_mid = prev_end / 2 + next_start / 2;
        let dist = gap_mid.abs_diff(target_ms);
        if dist > 1_000 {
            continue;
        }
        let pause = next_start.saturating_sub(prev_end) as i64;
        let punct = if words[cut - 1]
            .text
            .trim_end_matches(['"', '\'', ')', ']'])
            .ends_with([',', ';', ':', '.', '?', '!', '。', '？', '！'])
        {
            220
        } else {
            0
        };
        let cost = dist as i64 - pause / 2 - punct;
        if best_cut.is_none_or(|(bc, _)| cost < bc) {
            best_cut = Some((cost, cut));
        }
    }
    let (_, cut) = best_cut?;

    let build = |slice: &[WordTiming], who: ParticipantKey| {
        let start_ms = slice[0].start_ms;
        let end_ms = slice
            .iter()
            .map(|w| w.end_ms)
            .max()
            .unwrap_or(start_ms)
            .max(start_ms + 1);
        let text =
            crate::transcription::cjk_spacing::join_pieces(slice.iter().map(|w| w.text.as_str()));
        (
            TranscriptEntry::new(MeetingSource::System, start_ms, end_ms, text),
            who,
        )
    };
    let mut left = build(&words[..cut], first_spk);
    let right = build(&words[cut..], second_spk);
    if left.0.end_ms > right.0.start_ms {
        left.0.end_ms = right.0.start_ms;
    }
    Some([left, right])
}

/// Carves newly resolved voiceprint spans directly into `base_attributions`
/// without disturbing any Phase 1 named entry or user correction outside `added`.
fn merge_voice_attributions(
    _entries: &[TranscriptEntry],
    base_attributions: &[Attribution],
    added: &[(Interval, Said)],
) -> Vec<Attribution> {
    let mut current = base_attributions.to_vec();
    for &(span, voice_said) in added {
        let (s_start, s_end) = (span.start_ms(), span.end_ms());
        let mut next = Vec::with_capacity(current.len() + 2);
        for attr in current {
            let (a_start, a_end) = (attr.span.start_ms(), attr.span.end_ms());
            if a_end <= s_start || a_start >= s_end {
                next.push(attr);
                continue;
            }
            // Never overwrite an already-attributed or user-corrected span!
            if matches!(attr.said, Said::By(..) | Said::ByNobody(WhyNot::Corrected)) {
                next.push(attr);
                continue;
            }
            if a_start < s_start {
                next.push(Attribution {
                    span: Interval::new(a_start, s_start),
                    said: attr.said,
                });
            }
            if a_end > s_end {
                next.push(Attribution {
                    span: Interval::new(s_end, a_end),
                    said: attr.said,
                });
            }
        }
        next.push(Attribution {
            span,
            said: voice_said,
        });
        next.sort_by_key(|a| (a.span.start_ms(), a.span.end_ms()));
        current = next;
    }

    let mut merged: Vec<Attribution> = Vec::new();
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

fn overlaps_corrected(start_ms: u64, end_ms: u64, attributions: &[Attribution]) -> bool {
    attributions.iter().any(|attr| {
        attr.span.start_ms() < end_ms.max(start_ms + 1)
            && start_ms < attr.span.end_ms()
            && matches!(
                attr.said,
                Said::By(_, Why::Corrected) | Said::ByNobody(WhyNot::Corrected)
            )
    })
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

/// Seekable 16 kHz WAV span reader that streams only the requested millisecond
/// slice from disk, keeping RSS independent of total recording length.
struct WavSpanReader {
    file: File,
    data_offset: u64,
    total_frames: usize,
    channels: usize,
    sample_kind: SampleKind,
}

#[derive(Clone, Copy)]
enum SampleKind {
    Float32,
    Pcm16,
}

impl WavSpanReader {
    fn open(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let file_len = file.metadata().ok()?.len();
        if file_len < 44 {
            return None;
        }
        let mut header = [0_u8; 12];
        file.read_exact(&mut header).ok()?;
        if &header[..4] != b"RIFF" || &header[8..12] != b"WAVE" {
            return None;
        }
        let mut offset = 12_u64;
        let mut channels = 0usize;
        let mut sample_rate = 0u32;
        let mut sample_kind = None;

        while offset + 8 <= file_len {
            file.seek(SeekFrom::Start(offset)).ok()?;
            let mut chdr = [0_u8; 8];
            file.read_exact(&mut chdr).ok()?;
            let id = &chdr[..4];
            let size = u32::from_le_bytes(chdr[4..8].try_into().ok()?) as u64;
            let body = offset + 8;

            if id == b"fmt " && size >= 16 && body + size <= file_len {
                let read_len = (size as usize).min(40);
                let mut fmt = vec![0_u8; read_len];
                file.read_exact(&mut fmt).ok()?;
                let mut tag = u16::from_le_bytes(fmt[0..2].try_into().ok()?);
                channels = u16::from_le_bytes(fmt[2..4].try_into().ok()?) as usize;
                sample_rate = u32::from_le_bytes(fmt[4..8].try_into().ok()?);
                let bits = u16::from_le_bytes(fmt[14..16].try_into().ok()?);
                if tag == 0xFFFE && fmt.len() >= 26 {
                    tag = u16::from_le_bytes(fmt[24..26].try_into().ok()?);
                }
                sample_kind = match (tag, bits) {
                    (3, 32) => Some(SampleKind::Float32),
                    (1, 16) => Some(SampleKind::Pcm16),
                    _ => None,
                };
            } else if id == b"data" {
                let kind = sample_kind?;
                if sample_rate != SAMPLE_RATE as u32 || channels == 0 {
                    return None;
                }
                let data_bytes = if size == 0 || body + size > file_len {
                    file_len.saturating_sub(body)
                } else {
                    size
                };
                let bytes_per_sample = match kind {
                    SampleKind::Float32 => 4usize,
                    SampleKind::Pcm16 => 2usize,
                };
                let frame_bytes = channels * bytes_per_sample;
                return Some(Self {
                    file,
                    data_offset: body,
                    total_frames: (data_bytes as usize) / frame_bytes,
                    channels,
                    sample_kind: kind,
                });
            }
            offset = body.checked_add(size)?.checked_add(size & 1)?;
        }
        None
    }

    fn read_range_ms(&mut self, start_ms: u64, end_ms: u64) -> Option<Vec<f32>> {
        let s_frame = ((start_ms as usize) * (SAMPLE_RATE / 1_000)).min(self.total_frames);
        let e_frame = ((end_ms as usize) * (SAMPLE_RATE / 1_000)).min(self.total_frames);
        if e_frame <= s_frame {
            return Some(Vec::new());
        }
        let frames = e_frame - s_frame;
        let bytes_per_sample = match self.sample_kind {
            SampleKind::Float32 => 4usize,
            SampleKind::Pcm16 => 2usize,
        };
        let frame_bytes = self.channels * bytes_per_sample;
        let byte_pos = self.data_offset + (s_frame * frame_bytes) as u64;
        self.file.seek(SeekFrom::Start(byte_pos)).ok()?;
        let mut raw = vec![0_u8; frames * frame_bytes];
        self.file.read_exact(&mut raw).ok()?;
        let ch = self.channels;
        Some(match self.sample_kind {
            SampleKind::Float32 => raw
                .as_chunks::<4>()
                .0
                .chunks_exact(ch)
                .map(|f| f32::from_le_bytes(f[0]))
                .collect(),
            SampleKind::Pcm16 => raw
                .as_chunks::<2>()
                .0
                .chunks_exact(ch)
                .map(|f| i16::from_le_bytes(f[0]) as f32 / 32_768.0)
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn session_cache_drops_and_clears_when_directory_changes() {
        let mut cache = SessionVoiceCache::default();
        let dir_a = PathBuf::from("/tmp/meeting-a");
        let dir_b = PathBuf::from("/tmp/meeting-b");
        cache.reset_for(&dir_a);
        cache.spans.insert(
            (0, 1_000),
            Some((
                Embedding::from_raw(vec![1.0, 0.0, 0.0]).unwrap(),
                SignalStats::default(),
            )),
        );
        assert_eq!(cache.spans.len(), 1);
        cache.reset_for(&dir_b);
        assert!(cache.spans.is_empty());
    }

    #[test]
    fn reads_unfinished_riff_float_wav_with_zero_data_size() {
        let dir = std::env::temp_dir().join(format!("hex-wav-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("system.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        {
            let mut w = hound::WavWriter::create(&path, spec).unwrap();
            for i in 0..1_600 {
                w.write_sample((i as f32) / 1_600.0).unwrap();
            }
            w.finalize().unwrap();
        }
        let mut raw = fs::read(&path).unwrap();
        // Zero out any data chunk size in header to simulate an in-progress recording.
        if let Some(pos) = raw.windows(4).position(|w| w == b"data") {
            raw[pos + 4..pos + 8].copy_from_slice(&0_u32.to_le_bytes());
        }
        fs::write(&path, raw).unwrap();

        let mut reader = WavSpanReader::open(&path).unwrap();
        let slice = reader.read_range_ms(0, 100).unwrap();
        assert_eq!(slice.len(), 1_600);
        assert!((slice[800] - 0.5).abs() < 1e-6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_voice_attributions_preserves_phase1_and_user_corrections() {
        let p2 = ParticipantKey::numbered(2);
        let p3 = ParticipantKey::numbered(3);
        let base = vec![
            Attribution {
                span: Interval::new(0, 1_500),
                said: Said::By(p2, Why::HeldFloor),
            },
            Attribution {
                span: Interval::new(2_000, 3_500),
                said: Said::ByNobody(WhyNot::NobodyHeldFloor),
            },
            Attribution {
                span: Interval::new(4_000, 5_000),
                said: Said::ByNobody(WhyNot::Corrected),
            },
        ];
        let added = vec![
            (Interval::new(2_100, 3_200), Said::By(p3, Why::HeldFloor)),
            // Attempt over a user-corrected span must leave the user correction intact.
            (Interval::new(4_000, 5_000), Said::By(p3, Why::HeldFloor)),
        ];
        let merged = merge_voice_attributions(&[], &base, &added);
        assert!(
            merged.iter().any(
                |a| a.span == Interval::new(0, 1_500) && a.said == Said::By(p2, Why::HeldFloor)
            )
        );
        assert!(merged.iter().any(
            |a| a.span == Interval::new(2_100, 3_200) && a.said == Said::By(p3, Why::HeldFloor)
        ));
        assert!(merged.iter().any(|a| a.span == Interval::new(4_000, 5_000)
            && a.said == Said::ByNobody(WhyNot::Corrected)));
    }

    #[test]
    fn missing_model_or_wav_falls_back_cleanly_and_writes_zero_files() {
        let dir = std::env::temp_dir().join(format!("hex-vp-fallback-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let entries = vec![TranscriptEntry::new(
            MeetingSource::System,
            1_000,
            2_500,
            "Testing graceful fallback.",
        )];
        let attrs = vec![Attribution {
            span: Interval::new(1_000, 2_500),
            said: Said::ByNobody(WhyNot::NobodyHeldFloor),
        }];
        let mut cache = SessionVoiceCache::default();
        let (out_e, out_a) = refine_with_voiceprints(
            (&dir, &dir.join("missing.onnx")),
            entries.clone(),
            &[],
            attrs.clone(),
            &[],
            Calibration::Unproven,
            &mut cache,
        );
        assert_eq!(out_e, entries);
        assert_eq!(out_a, attrs);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
