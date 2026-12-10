//! Ephemeral in-RAM speaker voiceprint bootstrapping and overlap-abstaining
//! turn attribution for Labs › Speaker names.
//!
//! Clean solo turns already named by the call app's speaking ring (`>= 1.5 s`
//! with clean audio and floor margins) enroll per-speaker L2-normalized CAM++
//! sub-centroids strictly in process RAM. Remaining unnamed remote turns are
//! scored against those profiles with ring-first margin curves, local-mic floor
//! overlap awareness, VAD-bounded short-turn padding, and cocktail abstention
//! gates so short grunts and simultaneous speech stay `Them`.
//!
//! Biometric privacy invariant: embeddings and centroids live exclusively in
//! RAM for a single meeting and are `zeroize`d on drop; zero biometric bytes
//! ever touch `speakers.ndjson`, `manifest.json`, logs, or disk.

mod bank;
mod cache;
mod gates;
#[cfg(test)]
mod tests;
mod wav;
mod wordless;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::calibrate::{Calibration, Timing};
use super::campplus::{CampPlus, Embedding};
#[cfg(test)]
use super::evidence::Evidence;
use super::evidence::{Interval, ParticipantKey};
use super::floor::{Floor, POLL_MS};
use super::names::{AttributionIndex, name_lines_prepared};
use super::prepared::PreparedEvidence;
use super::resolve::{Attribution, Said, Why};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingSource, TranscriptEntry};
use bank::{VoiceBank, enroll_bank};
#[cfg(test)]
use cache::MAX_CACHED_SPANS;
pub(super) use cache::{CarriedVoiceBank, SessionVoiceCache};
use cache::{ScoreCacheKey, SplitCacheKey, split_signature};
#[cfg(test)]
use gates::{
    LocalOverlapIndex, confirm_handoff_half, decide_unnamed_speaker, dominant_floor_holder,
};
use gates::{
    UtteranceSignals, corrected_spans, decide_sandwich_speaker,
    decide_unnamed_speaker_with_signals, has_conflicting_speaker, merge_voice_attributions,
};
use wordless::{clear_split_conflicts, try_floor_wordless_handoff};
pub(in crate::meeting::speakers) use {wav::WavSpanReader, wordless::voiced_handoff_bounds};

/// Hard floor below which neutral zero-ring vocalizations abstain unless
/// VAD-bounded voiced context confirms >= 750 ms of consistent speech.
const MIN_ZERO_RING_TURN_MS: u64 = 600;
/// Minimum duration under clean local-microphone floor overlap or VAD-expanded speech.
const MIN_LOCAL_OVERLAP_TURN_MS: u64 = 400;
/// Minimum duration when 1..=2 remote rings touched the speaker.
const MIN_RING_SUPPORTED_MS: u64 = 340;
/// Solo-ring floor when a single remote speaker holds the ring away from handovers.
const MIN_SOLO_RING_MS: u64 = 300;
/// Sliding acoustic window (1.4 s) and short window (0.9 s) for multi-speaker splits.
const SLIDE_WINDOW_MS: u64 = 1_400;
const SHORT_SLIDE_WINDOW_MS: u64 = 800;
const SLIDE_HOP_MS: u64 = 350;
const SHORT_SLIDE_HOP_MS: u64 = 100;

/// Process-wide singleton holding the compiled `CampPlus` ONNX plan once loaded
/// (model weights only, zero user data).
type CachedEmbedder = Mutex<Option<(PathBuf, Arc<CampPlus>)>>;

pub(in crate::meeting::speakers) fn shared_embedder(model_path: &Path) -> Option<Arc<CampPlus>> {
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

/// Refines Phase 1 speaker attributions using ephemeral in-RAM voiceprints
/// bootstrapped from clean AX-attributed solo turns on `<directory>/system.wav`.
#[cfg(test)]
pub(super) fn refine_with_voiceprints(
    dir_and_model: (&Path, &Path),
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    attributions: Vec<Attribution>,
    evidence: &[Evidence],
    calibration: Calibration,
    cache: &mut SessionVoiceCache,
) -> (Vec<TranscriptEntry>, Vec<Attribution>) {
    let mut prepared = PreparedEvidence::from_slice(evidence);
    refine_with_voiceprints_prepared(
        dir_and_model,
        entries,
        entry_words,
        attributions,
        &mut prepared,
        calibration,
        cache,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn refine_with_voiceprints_prepared(
    (directory, model_path): (&Path, &Path),
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    attributions: Vec<Attribution>,
    prepared: &mut PreparedEvidence,
    calibration: Calibration,
    cache: &mut SessionVoiceCache,
    live_pass: bool,
) -> (Vec<TranscriptEntry>, Vec<Attribution>) {
    if prepared.roster.only_remote().is_some() {
        return (entries, attributions);
    }
    cache.reset_for(directory);
    let unhealthy_mode = calibration.timing().is_none();
    if unhealthy_mode && cache.last_bank.is_none() {
        return (entries, attributions);
    }
    let timing = calibration.timing().unwrap_or_default();

    let wav_path = directory.join("system.wav");
    let Some(mut wav) = WavSpanReader::open(&wav_path) else {
        return (entries, attributions);
    };
    let Some(embedder) = shared_embedder(model_path) else {
        return (entries, attributions);
    };

    let trim_ms = timing.release_tail_ms.saturating_sub(POLL_MS);
    let _ = prepared.heard_pair(timing.onset_lag_ms, trim_ms);

    let p1_named = name_lines_prepared(&entries, &attributions, prepared);
    let key_by_speaker_id = build_speaker_key_map(&entries, &p1_named.entries, &attributions);
    let corrected = corrected_spans(&attributions);

    let bank = if unhealthy_mode {
        let Some(saved) = cache.last_bank.clone() else {
            return (entries, attributions);
        };
        saved
    } else {
        let (heard_clone, raw_heard_clone) = {
            let (heard, raw_heard, _, _) = prepared.heard_pair(timing.onset_lag_ms, trim_ms);
            (heard.clone(), raw_heard.clone())
        };
        let fresh = enroll_bank(
            &entries,
            &p1_named.entries,
            &key_by_speaker_id,
            &corrected,
            prepared,
            (&heard_clone, &raw_heard_clone),
            &embedder,
            &mut wav,
            cache,
            live_pass,
        );
        if !fresh.profiles.is_empty() {
            fresh
        } else if let Some(saved) = cache.last_bank.clone() {
            saved
        } else {
            return (entries, attributions);
        }
    };

    apply_voiceprints(
        &entries,
        &p1_named.entries,
        entry_words,
        &attributions,
        &corrected,
        &key_by_speaker_id,
        &bank,
        prepared,
        unhealthy_mode,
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
    let index = AttributionIndex::new(attributions);
    let mut out = HashMap::new();
    for (raw, named) in raw_entries.iter().zip(named_entries) {
        let Some(ref id) = named.speaker else {
            continue;
        };
        if out.contains_key(id) {
            continue;
        }
        if let Some(who) = index.first_speaker_in(raw.start_ms, raw.end_ms) {
            out.insert(id.clone(), who);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn apply_voiceprints(
    entries: &[TranscriptEntry],
    named_entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    attributions: &[Attribution],
    corrected: &[Interval],
    key_by_id: &HashMap<super::SpeakerId, ParticipantKey>,
    bank: &VoiceBank,
    prepared: &mut PreparedEvidence,
    unhealthy_mode: bool,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    timing: Timing,
) -> (Vec<TranscriptEntry>, Vec<Attribution>) {
    let sys_bounds = system_neighbor_bounds(entries);
    let mut out_entries = Vec::with_capacity(entries.len() + 16);
    let mut entry_speakers = Vec::with_capacity(entries.len() + 16);
    let mut added_spans: Vec<(Interval, Said)> = Vec::new();
    let mut split_overrides: Vec<(Interval, ParticipantKey)> = Vec::new();
    let mut prev_remote_speaker: Option<(ParticipantKey, u64)> = None;

    for (idx, (entry, named)) in entries.iter().zip(named_entries).enumerate() {
        if entry.source != MeetingSource::System {
            out_entries.push(entry.clone());
            entry_speakers.push(None);
            continue;
        }
        if let Some(ref sid) = named.speaker {
            let who = key_by_id.get(sid).copied();
            if let Some(w) = who {
                prev_remote_speaker = Some((w, entry.end_ms));
            }
            out_entries.push(entry.clone());
            entry_speakers.push(who);
            continue;
        }
        if overlaps_span(entry.start_ms, entry.end_ms, corrected) {
            out_entries.push(entry.clone());
            entry_speakers.push(None);
            continue;
        }

        let native_words = entry_words
            .get(idx)
            .filter(|w| !w.is_empty())
            .map(Vec::as_slice);
        let silence_after_ms = sys_bounds[idx].1.saturating_sub(entry.end_ms);
        let split = match native_words {
            Some(words) if !unhealthy_mode => {
                try_voice_split_handoff(entry, words, bank, embedder, wav, cache)
            }
            None if !unhealthy_mode => try_floor_wordless_handoff(
                entry,
                silence_after_ms,
                bank,
                prepared,
                timing,
                embedder,
                wav,
                cache,
            ),
            _ => None,
        };
        if let Some([(left_e, left_who), (right_e, right_who)]) = split {
            let left_iv = Interval::new(left_e.start_ms, left_e.end_ms.max(left_e.start_ms + 1));
            let right_iv =
                Interval::new(right_e.start_ms, right_e.end_ms.max(right_e.start_ms + 1));
            split_overrides.push((left_iv, left_who));
            split_overrides.push((right_iv, right_who));
            added_spans.push((left_iv, Said::By(left_who, Why::HeldFloor)));
            added_spans.push((right_iv, Said::By(right_who, Why::HeldFloor)));
            prev_remote_speaker = Some((right_who, right_e.end_ms));
            out_entries.push(left_e);
            entry_speakers.push(Some(left_who));
            out_entries.push(right_e);
            entry_speakers.push(Some(right_who));
            continue;
        }

        let resolved = score_unnamed_entry(
            entry,
            sys_bounds[idx],
            corrected,
            bank,
            prepared,
            timing,
            unhealthy_mode,
            prev_remote_speaker,
            None,
            embedder,
            wav,
            cache,
        )
        .filter(|&w| !has_conflicting_speaker(entry.start_ms, entry.end_ms, w, attributions));
        if let Some(winner) = resolved {
            added_spans.push((
                Interval::new(entry.start_ms, entry.end_ms.max(entry.start_ms + 1)),
                Said::By(winner, Why::HeldFloor),
            ));
            prev_remote_speaker = Some((winner, entry.end_ms));
        }
        out_entries.push(entry.clone());
        entry_speakers.push(resolved);
    }

    if !unhealthy_mode {
        bridge_acoustic_sandwiches(
            &out_entries,
            &mut entry_speakers,
            &mut added_spans,
            attributions,
            corrected,
            bank,
            prepared,
            timing,
            embedder,
            wav,
            cache,
        );
    }

    if added_spans.is_empty() {
        return (out_entries, attributions.to_vec());
    }

    let cleaned_base;
    let base_attrs = if split_overrides.is_empty() {
        attributions
    } else {
        cleaned_base = clear_split_conflicts(attributions, &split_overrides);
        &cleaned_base
    };
    let merged_attributions = merge_voice_attributions(&out_entries, base_attrs, &added_spans);
    (out_entries, merged_attributions)
}

#[allow(clippy::too_many_arguments)]
fn bridge_acoustic_sandwiches(
    out_entries: &[TranscriptEntry],
    entry_speakers: &mut [Option<ParticipantKey>],
    added_spans: &mut Vec<(Interval, Said)>,
    attributions: &[Attribution],
    corrected: &[Interval],
    bank: &VoiceBank,
    prepared: &mut PreparedEvidence,
    timing: Timing,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) {
    let sys_idx: Vec<usize> = out_entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| (e.source == MeetingSource::System).then_some(i))
        .collect();
    for win in sys_idx.windows(3) {
        let [prev_i, cur_i, next_i] = *win else {
            continue;
        };
        if entry_speakers[cur_i].is_some() {
            continue;
        }
        let (Some(a), Some(next_a)) = (entry_speakers[prev_i], entry_speakers[next_i]) else {
            continue;
        };
        if a != next_a {
            continue;
        }
        let (prev_e, cur, next_e) = (
            &out_entries[prev_i],
            &out_entries[cur_i],
            &out_entries[next_i],
        );
        let dur_ms = cur.end_ms.saturating_sub(cur.start_ms);
        let gap_before = cur.start_ms.saturating_sub(prev_e.end_ms);
        let gap_after = next_e.start_ms.saturating_sub(cur.end_ms);
        if !(120..=2_500).contains(&dur_ms)
            || gap_before > 2_500
            || gap_after > 2_500
            || gap_before + gap_after > 2_500
            || overlaps_span(cur.start_ms, cur.end_ms, corrected)
            || has_conflicting_speaker(cur.start_ms, cur.end_ms, a, attributions)
        {
            continue;
        }
        let bounds = (
            prev_e.end_ms.min(cur.start_ms),
            next_e.start_ms.max(cur.end_ms),
        );
        if let Some(winner) = score_unnamed_entry(
            cur,
            bounds,
            corrected,
            bank,
            prepared,
            timing,
            false,
            Some((a, prev_e.end_ms)),
            Some(a),
            embedder,
            wav,
            cache,
        ) {
            added_spans.push((
                Interval::new(cur.start_ms, cur.end_ms.max(cur.start_ms + 1)),
                Said::By(winner, Why::HeldFloor),
            ));
            entry_speakers[cur_i] = Some(winner);
        }
    }
}

/// For each entry index, returns `(prev_system_end_ms, next_system_start_ms)`
/// so acoustic padding/expansion never crosses into an adjacent remote utterance.
pub(in crate::meeting::speakers) fn system_neighbor_bounds(
    entries: &[TranscriptEntry],
) -> Vec<(u64, u64)> {
    let mut out = vec![(0_u64, u64::MAX); entries.len()];
    let mut last_sys_end = 0_u64;
    for (i, e) in entries.iter().enumerate() {
        if e.source == MeetingSource::System {
            out[i].0 = last_sys_end.min(e.start_ms);
            last_sys_end = last_sys_end.max(e.end_ms);
        }
    }
    let mut next_sys_start = u64::MAX;
    for (i, e) in entries.iter().enumerate().rev() {
        if e.source == MeetingSource::System {
            out[i].1 = next_sys_start.max(e.end_ms);
            next_sys_start = next_sys_start.min(e.start_ms);
        }
    }
    out
}

fn clamp_handover_bounds(
    handover_starts: &[u64],
    handover_ends: &[u64],
    corrected: &[Interval],
    (start_ms, end_ms): (u64, u64),
    (mut min_ms, mut max_ms): (u64, u64),
) -> (u64, u64) {
    for c in corrected {
        if c.end_ms() <= start_ms {
            min_ms = min_ms.max(c.end_ms());
        }
        if c.start_ms() >= end_ms {
            max_ms = max_ms.min(c.start_ms());
        }
    }
    let before_end = handover_ends.partition_point(|&he| he <= start_ms);
    if before_end > 0 {
        min_ms = min_ms.max(handover_ends[before_end - 1]);
    }
    let after_start = handover_starts.partition_point(|&hs| hs < end_ms);
    if let Some(&hs) = handover_starts.get(after_start) {
        max_ms = max_ms.min(hs);
    }
    (min_ms.min(start_ms), max_ms.max(end_ms))
}

#[allow(clippy::too_many_arguments)]
fn score_unnamed_entry(
    entry: &TranscriptEntry,
    neighbor_bounds: (u64, u64),
    corrected: &[Interval],
    bank: &VoiceBank,
    prepared: &mut PreparedEvidence,
    timing: Timing,
    unhealthy_mode: bool,
    prev_remote: Option<(ParticipantKey, u64)>,
    sandwich_speaker: Option<ParticipantKey>,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<ParticipantKey> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if dur_ms < 120 {
        return None;
    }
    let trim_ms = timing.release_tail_ms.saturating_sub(POLL_MS);
    let local_overlap_clean = prepared.is_clean_local_overlap(entry.start_ms, entry.end_ms);
    let max_at_ms = prepared.max_at_ms;
    let (heard, raw_heard, hs, he) = prepared.heard_pair(timing.onset_lag_ms, trim_ms);
    let (hard_min, hard_max) = clamp_handover_bounds(
        hs,
        he,
        corrected,
        (entry.start_ms, entry.end_ms),
        neighbor_bounds,
    );

    let max_prev_gap = if local_overlap_clean { 4_000 } else { 1_500 };
    let prev_speaker_near = prev_remote
        .filter(|&(_, pe)| entry.start_ms.saturating_sub(pe) <= max_prev_gap)
        .map(|(pw, _)| pw);
    let memo_key = (cache.bank_epoch() > 0
        && wav.covers_ms(entry.end_ms + 500)
        && max_at_ms >= entry.end_ms + 5_000)
        .then(|| ScoreCacheKey {
            bank_epoch: cache.bank_epoch(),
            onset_lag_ms: timing.onset_lag_ms,
            release_tail_ms: timing.release_tail_ms,
            start_ms: entry.start_ms,
            end_ms: entry.end_ms,
            hard_min,
            hard_max,
            unhealthy_mode,
            local_overlap_clean,
            prev_speaker_near,
            sandwich_speaker,
        });
    if let Some(ref key) = memo_key
        && let Some(cached) = cache.get_score(key)
    {
        return cached;
    }

    let decision = compute_unnamed_entry(
        entry,
        dur_ms,
        (hard_min, hard_max),
        bank,
        (heard, raw_heard),
        local_overlap_clean,
        unhealthy_mode,
        prev_remote,
        sandwich_speaker,
        embedder,
        wav,
        cache,
    );
    if let Some(key) = memo_key {
        cache.insert_score(key, decision);
    }
    decision
}

#[allow(clippy::too_many_arguments)]
fn compute_unnamed_entry(
    entry: &TranscriptEntry,
    dur_ms: u64,
    (hard_min, hard_max): (u64, u64),
    bank: &VoiceBank,
    (heard, raw_heard): (&Floor, &Floor),
    local_overlap_clean: bool,
    unhealthy_mode: bool,
    prev_remote: Option<(ParticipantKey, u64)>,
    sandwich_speaker: Option<ParticipantKey>,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<ParticipantKey> {
    let (emb, effective_dur_ms, vad_expanded_clean) = if dur_ms < 750 {
        let win_s = entry.start_ms.saturating_sub(500).max(hard_min);
        let win_e = (entry.end_ms + 500).min(hard_max);
        let (exp_s, exp_e, voiced_ms) =
            cache.expand_voiced_cached(wav, win_s, win_e, entry.start_ms, entry.end_ms);
        let eff_dur = dur_ms.max(voiced_ms).min(dur_ms + 450);
        if eff_dur < MIN_SOLO_RING_MS {
            return None;
        }

        let core_s = entry.start_ms.saturating_sub(80).max(hard_min);
        let core_e = (entry.end_ms + 80).min(hard_max);
        let core_opt = cache.embed_short_padded(embedder, wav, core_s, core_e);
        let exp_opt = if exp_s < core_s || exp_e > core_e {
            cache.embed_short_padded(embedder, wav, exp_s, exp_e)
        } else {
            None
        };

        let (chosen, expanded_clean) = match (core_opt, exp_opt) {
            (Some((c_emb, c_st)), Some((e_emb, e_st)))
                if c_st.rms >= 1.5e-4 && e_st.rms >= 1.5e-4 =>
            {
                if c_emb.cosine(&e_emb) >= 0.76 {
                    let sum: Vec<f32> = c_emb
                        .as_slice()
                        .iter()
                        .zip(e_emb.as_slice())
                        .map(|(a, b)| a + b)
                        .collect();
                    (Embedding::from_raw(sum).unwrap_or(c_emb), voiced_ms >= 680)
                } else {
                    (c_emb, false)
                }
            }
            (Some((c_emb, c_st)), _) if c_st.voiced_ratio >= 0.20 && c_st.rms >= 1.5e-4 => {
                (c_emb, false)
            }
            (None, Some((e_emb, e_st))) if e_st.voiced_ratio >= 0.22 && e_st.rms >= 1.5e-4 => {
                (e_emb, voiced_ms >= 680)
            }
            _ => return None,
        };
        (chosen, eff_dur, expanded_clean)
    } else {
        let pad_s = entry.start_ms.saturating_sub(90).max(hard_min);
        let pad_e = (entry.end_ms + 90).min(hard_max);
        let (raw_emb, stats) = cache.embed_span(embedder, wav, pad_s, pad_e)?;
        if stats.rms < 1.5e-4 {
            return None;
        }
        let emb = if stats.voiced_ratio < 0.28 {
            let (v_emb, _) = cache.embed_short_padded(embedder, wav, pad_s, pad_e)?;
            v_emb
        } else {
            raw_emb
        };
        if dur_ms >= 2_200 {
            let mid = entry.start_ms + dur_ms / 2;
            if let (Some((el, sl)), Some((er, sr))) = (
                cache.embed_span(embedder, wav, entry.start_ms, mid + 200),
                cache.embed_span(embedder, wav, mid.saturating_sub(200), entry.end_ms),
            ) && sl.voiced_ratio >= 0.30
                && sr.voiced_ratio >= 0.30
                && let (Some(lt), Some(rt)) = (bank.rank(&el).first(), bank.rank(&er).first())
                && lt.key != rt.key
                && lt.raw_cos >= 0.45
                && rt.raw_cos >= 0.45
            {
                return None;
            }
        } else if dur_ms >= 1_200
            && super::handoff::floor_wordless_handoff(entry, (heard, raw_heard), u64::MAX)
                .is_some_and(|h| {
                    !bank.profiles.iter().any(|p| p.key == h.first_speaker)
                        || !bank.profiles.iter().any(|p| p.key == h.second_speaker)
                })
        {
            return None;
        }
        (emb, dur_ms, false)
    };

    if let Some(target) = sandwich_speaker {
        return decide_sandwich_speaker(
            (entry.start_ms, entry.end_ms),
            effective_dur_ms,
            &emb,
            target,
            bank,
            (heard, raw_heard),
        );
    }
    let signals = UtteranceSignals {
        effective_dur_ms,
        vad_expanded_clean,
        local_overlap_clean,
        unhealthy_mode,
        prev_remote,
    };
    decide_unnamed_speaker_with_signals(
        (entry.start_ms, entry.end_ms),
        &emb,
        bank,
        (heard, raw_heard),
        signals,
    )
}

fn try_voice_split_handoff(
    entry: &TranscriptEntry,
    words: &[WordTiming],
    bank: &VoiceBank,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<[(TranscriptEntry, ParticipantKey); 2]> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if bank.profiles.len() < 2 || words.len() < 2 || dur_ms < 900 {
        return None;
    }
    let split_key =
        (cache.bank_epoch() > 0 && wav.covers_ms(entry.end_ms)).then(|| SplitCacheKey {
            bank_epoch: cache.bank_epoch(),
            start_ms: entry.start_ms,
            end_ms: entry.end_ms,
            sig_hash: split_signature(entry, words),
        });
    if let Some(ref key) = split_key
        && let Some(cached) = cache.get_split(key)
    {
        return cached;
    }
    let out = compute_voice_split_handoff(entry, dur_ms, words, bank, embedder, wav, cache);
    if let Some(key) = split_key {
        cache.insert_split(key, out.clone());
    }
    out
}

fn compute_voice_split_handoff(
    entry: &TranscriptEntry,
    dur_ms: u64,
    words: &[WordTiming],
    bank: &VoiceBank,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<[(TranscriptEntry, ParticipantKey); 2]> {
    let (win_len, base_hop, min_win) = if dur_ms < 2_400 {
        (SHORT_SLIDE_WINDOW_MS, SHORT_SLIDE_HOP_MS, 500_u64)
    } else {
        (SLIDE_WINDOW_MS, SLIDE_HOP_MS, 1_000_u64)
    };
    let hop_ms = base_hop.max(dur_ms / 16);
    let mut windows: Vec<(u64, ParticipantKey, f32, f32)> = Vec::new();
    let mut win_start = entry.start_ms;
    while win_start + min_win <= entry.end_ms {
        let win_end = (win_start + win_len).min(entry.end_ms);
        if win_end.saturating_sub(win_start) < min_win {
            break;
        }
        if let Some((emb, stats)) = cache.embed_span(embedder, wav, win_start, win_end)
            && stats.rms >= 1.5e-4
        {
            let ranked = bank.rank(&emb);
            if let Some(&top) = ranked.first() {
                let raw_c2 = ranked.get(1).map_or(0.0, |m| m.raw_cos);
                let disc_c2 = ranked.get(1).map_or(0.0, |m| m.disc_cos);
                let eff_margin = (top.raw_cos - raw_c2).max(top.disc_cos - disc_c2);
                windows.push((
                    win_start / 2 + win_end / 2,
                    top.key,
                    top.raw_cos,
                    eff_margin,
                ));
            }
        }
        if win_start + win_len >= entry.end_ms {
            break;
        }
        win_start += hop_ms;
    }
    if windows.len() < 3 {
        return None;
    }

    let confident: Vec<_> = windows
        .into_iter()
        .filter(|&(_, _, c1, m)| c1 >= 0.48 && m >= 0.13)
        .collect();
    let (first_spk, second_spk) = (confident.first()?.1, confident.last()?.1);
    if confident.len() < 2 || first_spk == second_spk {
        return None;
    }
    let (mut seen_second, mut last_a_mid, mut first_b_mid) =
        (false, confident[0].0, confident[confident.len() - 1].0);
    for (mid, spk, _, _) in confident {
        if spk == first_spk && !seen_second {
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
    let cut = super::handoff::best_word_cut(
        words,
        1..=(words.len() - 1),
        last_a_mid / 2 + first_b_mid / 2,
        1_000,
    )?;
    let (left, right) = super::handoff::split_entries_at_cut(words, cut);
    Some([(left, first_spk), (right, second_spk)])
}

pub(super) fn overlaps_span(start_ms: u64, end_ms: u64, spans: &[Interval]) -> bool {
    let end = end_ms.max(start_ms + 1);
    spans
        .iter()
        .any(|span| span.start_ms() < end && start_ms < span.end_ms())
}
