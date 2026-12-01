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
mod gates;
#[cfg(test)]
mod tests;
mod wav;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::calibrate::{Calibration, Timing};
use super::campplus::{CampPlus, Embedding};
use super::evidence::{Evidence, Interval, ParticipantKey};
use super::fbank::{FbankExtractor, SignalStats};
use super::floor::{Floor, POLL_MS, Roster, State};
use super::names::name_lines;
use super::resolve::{Attribution, CONTINUOUS_GAP_MS, Said, Why, WhyNot};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingSource, TranscriptEntry};
use bank::{VoiceBank, enroll_bank};
#[cfg(test)]
use gates::decide_unnamed_speaker;
use gates::{LocalOverlapIndex, UtteranceSignals, decide_unnamed_speaker_with_signals};
use wav::WavSpanReader;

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
/// Maximum cached span embeddings per session before evicting the older half.
const MAX_CACHED_SPANS: usize = 8_192;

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

/// Ephemeral per-meeting memo of `(start_ms, end_ms, short_padded)` clip
/// embeddings and last healthy `VoiceBank` used inside `LiveNames`. Dropped
/// and zeroized as soon as the meeting ends.
#[derive(Default)]
pub(super) struct SessionVoiceCache {
    directory: Option<PathBuf>,
    spans: HashMap<(u64, u64, bool), (Embedding, SignalStats)>,
    last_bank: Option<VoiceBank>,
}

impl Drop for SessionVoiceCache {
    fn drop(&mut self) {
        self.spans.clear();
        self.last_bank = None;
    }
}

impl SessionVoiceCache {
    fn reset_for(&mut self, directory: &Path) {
        if self.directory.as_deref() != Some(directory) {
            self.spans.clear();
            self.last_bank = None;
            self.directory = Some(directory.to_path_buf());
        }
    }

    fn insert_bounded(&mut self, key: (u64, u64, bool), value: (Embedding, SignalStats)) {
        if self.spans.len() >= MAX_CACHED_SPANS {
            let mut starts: Vec<u64> = self.spans.keys().map(|&(s, _, _)| s).collect();
            starts.sort_unstable();
            let cutoff = starts[starts.len() / 2];
            self.spans.retain(|&(s, _, _), _| s > cutoff);
            if self.spans.len() >= MAX_CACHED_SPANS {
                self.spans.clear();
            }
        }
        self.spans.insert(key, value);
    }

    fn embed_span(
        &mut self,
        embedder: &CampPlus,
        wav: &mut WavSpanReader,
        start_ms: u64,
        end_ms: u64,
    ) -> Option<(Embedding, SignalStats)> {
        if let Some(cached) = self.spans.get(&(start_ms, end_ms, false)) {
            return Some(cached.clone());
        }
        let (slice, complete) = wav.read_range_ms(start_ms, end_ms)?;
        if slice.len() <= 400 {
            return None;
        }
        let stats = FbankExtractor::signal_stats(&slice);
        let emb = embedder.embed(&slice)?;
        let value = (emb, stats);
        if complete {
            self.insert_bounded((start_ms, end_ms, false), value.clone());
        }
        Some(value)
    }

    fn embed_short_padded(
        &mut self,
        embedder: &CampPlus,
        wav: &mut WavSpanReader,
        start_ms: u64,
        end_ms: u64,
    ) -> Option<(Embedding, SignalStats)> {
        if let Some(cached) = self.spans.get(&(start_ms, end_ms, true)) {
            return Some(cached.clone());
        }
        let (slice, complete) = wav.read_range_ms(start_ms, end_ms)?;
        if slice.len() <= 400 {
            return None;
        }
        let stats = FbankExtractor::signal_stats(&slice);
        let emb = embedder.embed_short_padded(&slice)?;
        let value = (emb, stats);
        if complete {
            self.insert_bounded((start_ms, end_ms, true), value.clone());
        }
        Some(value)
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
    let roster = Roster::of(evidence);
    if roster.only_remote().is_some() {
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

    let seen = Floor::seen(evidence, &roster);
    let trim_ms = timing.release_tail_ms.saturating_sub(POLL_MS);
    let heard = seen.heard(timing.onset_lag_ms, trim_ms);
    let raw_heard = seen.heard(timing.onset_lag_ms, 0);
    let local_index = LocalOverlapIndex::from_evidence(evidence, &roster);

    let p1_named = name_lines(&entries, &attributions, evidence);
    let key_by_speaker_id: HashMap<_, _> =
        build_speaker_key_map(&entries, &p1_named.entries, &attributions);
    let corrected = corrected_spans(&attributions);

    let bank = if unhealthy_mode {
        let Some(saved) = cache.last_bank.clone() else {
            return (entries, attributions);
        };
        saved
    } else {
        let fresh = enroll_bank(
            &entries,
            &p1_named.entries,
            &key_by_speaker_id,
            &corrected,
            evidence,
            &heard,
            &embedder,
            &mut wav,
            cache,
        );
        if !fresh.profiles.is_empty() {
            cache.last_bank = Some(fresh.clone());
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
        (&heard, &raw_heard),
        &local_index,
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
fn apply_voiceprints(
    entries: &[TranscriptEntry],
    named_entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    attributions: &[Attribution],
    corrected: &[Interval],
    key_by_id: &HashMap<super::SpeakerId, ParticipantKey>,
    bank: &VoiceBank,
    (heard, raw_heard): (&Floor, &Floor),
    local_index: &LocalOverlapIndex,
    unhealthy_mode: bool,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
    _timing: Timing,
) -> (Vec<TranscriptEntry>, Vec<Attribution>) {
    let sys_bounds = system_neighbor_bounds(entries);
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
        if overlaps_span(entry.start_ms, entry.end_ms, corrected) {
            out_entries.push(entry.clone());
            continue;
        }

        let fallback_words;
        let split_target = match entry_words.get(idx).filter(|w| !w.is_empty()) {
            Some(native) => Some((native.as_slice(), 900_u64)),
            None if entry.end_ms.saturating_sub(entry.start_ms) >= 2_200 => {
                fallback_words = super::handoff::proportional_words(entry);
                (fallback_words.len() >= 4).then_some((fallback_words.as_slice(), 2_200_u64))
            }
            None => None,
        };
        if let Some((words_slice, min_split_ms)) = split_target
            && entry.end_ms.saturating_sub(entry.start_ms) >= min_split_ms
            && let Some([(left_e, left_who), (right_e, right_who)]) =
                try_voice_split_handoff(entry, words_slice, bank, embedder, wav, cache)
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

        let neighbor_bounds = sys_bounds[idx];
        if let Some(winner) = score_unnamed_entry(
            entry,
            neighbor_bounds,
            corrected,
            bank,
            (heard, raw_heard),
            local_index,
            unhealthy_mode,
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

/// For each entry index, returns `(prev_system_end_ms, next_system_start_ms)`
/// so acoustic padding/expansion never crosses into an adjacent remote utterance.
fn system_neighbor_bounds(entries: &[TranscriptEntry]) -> Vec<(u64, u64)> {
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
    raw_heard: &Floor,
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
    for (s, e, st) in raw_heard.stretches() {
        if matches!(st, State::Handover(..)) {
            let hs = s.max(0) as u64;
            let he = e.max(0) as u64;
            if he <= start_ms {
                min_ms = min_ms.max(he);
            }
            if hs >= end_ms {
                max_ms = max_ms.min(hs);
            }
        }
    }
    (min_ms.min(start_ms), max_ms.max(end_ms))
}

#[allow(clippy::too_many_arguments)]
fn score_unnamed_entry(
    entry: &TranscriptEntry,
    neighbor_bounds: (u64, u64),
    corrected: &[Interval],
    bank: &VoiceBank,
    (heard, raw_heard): (&Floor, &Floor),
    local_index: &LocalOverlapIndex,
    unhealthy_mode: bool,
    prev_remote: Option<(ParticipantKey, u64)>,
    embedder: &CampPlus,
    wav: &mut WavSpanReader,
    cache: &mut SessionVoiceCache,
) -> Option<ParticipantKey> {
    let dur_ms = entry.end_ms.saturating_sub(entry.start_ms);
    if dur_ms < 120 {
        return None;
    }
    let (hard_min, hard_max) = clamp_handover_bounds(
        raw_heard,
        corrected,
        (entry.start_ms, entry.end_ms),
        neighbor_bounds,
    );

    let (emb, effective_dur_ms, vad_expanded_clean) = if dur_ms < 750 {
        let win_s = entry.start_ms.saturating_sub(500).max(hard_min);
        let win_e = (entry.end_ms + 500).min(hard_max);
        let (exp_s, exp_e, voiced_ms) = wav
            .read_range_ms(win_s, win_e)
            .map(|(samples, _)| {
                FbankExtractor::expand_voiced_span(&samples, win_s, entry.start_ms, entry.end_ms)
            })
            .unwrap_or((entry.start_ms, entry.end_ms, 0));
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
        }
        (emb, dur_ms, false)
    };

    let signals = UtteranceSignals {
        effective_dur_ms,
        vad_expanded_clean,
        local_overlap_clean: local_index.is_clean_local_overlap(entry.start_ms, entry.end_ms),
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
    if words.len() < 2 || dur_ms < 900 || bank.profiles.len() < 2 {
        return None;
    }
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

fn corrected_spans(attributions: &[Attribution]) -> Vec<Interval> {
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

pub(super) fn overlaps_span(start_ms: u64, end_ms: u64, spans: &[Interval]) -> bool {
    let end = end_ms.max(start_ms + 1);
    spans
        .iter()
        .any(|span| span.start_ms() < end && start_ms < span.end_ms())
}
