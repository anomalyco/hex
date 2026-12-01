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

mod bank;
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
use wav::WavSpanReader;

/// Hard floor below which zero-ring vocalizations always abstain to `Them`.
const MIN_ZERO_RING_TURN_MS: u64 = 600;
/// Minimum duration when the call app's own ring also touched the speaker.
const MIN_RING_SUPPORTED_MS: u64 = 340;
/// Sliding acoustic window (1.4 s) and default hop (0.35 s) for multi-speaker splits.
const SLIDE_WINDOW_MS: u64 = 1_400;
const SLIDE_HOP_MS: u64 = 350;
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

/// Ephemeral per-meeting memo of `(start_ms, end_ms)` clip embeddings used
/// inside `LiveNames` so rolling transcript refreshes only embed newly added
/// audio spans. Dropped and zeroized as soon as the meeting ends.
#[derive(Default)]
pub(super) struct SessionVoiceCache {
    directory: Option<PathBuf>,
    spans: HashMap<(u64, u64), (Embedding, SignalStats)>,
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

    fn insert_bounded(&mut self, key: (u64, u64), value: (Embedding, SignalStats)) {
        if self.spans.len() >= MAX_CACHED_SPANS {
            let mut starts: Vec<u64> = self.spans.keys().map(|&(s, _)| s).collect();
            starts.sort_unstable();
            let cutoff = starts[starts.len() / 2];
            self.spans.retain(|&(s, _), _| s > cutoff);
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
        if let Some(cached) = self.spans.get(&(start_ms, end_ms)) {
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
            self.insert_bounded((start_ms, end_ms), value.clone());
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

    let p1_named = name_lines(&entries, &attributions, evidence);
    let key_by_speaker_id: HashMap<_, _> =
        build_speaker_key_map(&entries, &p1_named.entries, &attributions);
    let corrected = corrected_spans(&attributions);

    let bank = enroll_bank(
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
    if bank.profiles.is_empty() {
        return (entries, attributions);
    }

    apply_voiceprints(
        &entries,
        &p1_named.entries,
        entry_words,
        &attributions,
        &corrected,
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
fn apply_voiceprints(
    entries: &[TranscriptEntry],
    named_entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    attributions: &[Attribution],
    corrected: &[Interval],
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
        if overlaps_span(entry.start_ms, entry.end_ms, corrected) {
            out_entries.push(entry.clone());
            continue;
        }

        let words = entry_words.get(idx).filter(|w| !w.is_empty());
        if let Some(native_words) = words
            && let Some([(left_e, left_who), (right_e, right_who)]) =
                try_voice_split_handoff(entry, native_words, bank, embedder, wav, cache)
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
    let (emb, stats) = cache.embed_span(
        embedder,
        wav,
        entry.start_ms.saturating_sub(90),
        entry.end_ms + 90,
    )?;
    if stats.voiced_ratio < 0.28 || stats.rms < 1.5e-4 {
        return None;
    }
    if dur_ms >= 2_200 {
        let mid = entry.start_ms + dur_ms / 2;
        if let (Some((el, sl)), Some((er, sr))) = (
            cache.embed_span(embedder, wav, entry.start_ms, mid + 200),
            cache.embed_span(embedder, wav, mid.saturating_sub(200), entry.end_ms),
        ) && sl.voiced_ratio >= 0.30
            && sr.voiced_ratio >= 0.30
            && let (Some(lt), Some(rt)) = (bank.rank(&el).first(), bank.rank(&er).first())
            && lt.key != rt.key
            && lt.raw_cos >= 0.44
            && rt.raw_cos >= 0.44
        {
            return None;
        }
    }
    decide_unnamed_speaker(
        (entry.start_ms, entry.end_ms),
        &emb,
        bank,
        (heard, raw_heard),
        prev_remote,
    )
}

fn decide_unnamed_speaker(
    (start_ms, end_ms): (u64, u64),
    emb: &Embedding,
    bank: &VoiceBank,
    (heard, raw_heard): (&Floor, &Floor),
    prev_remote: Option<(ParticipantKey, u64)>,
) -> Option<ParticipantKey> {
    let dur_ms = end_ms.saturating_sub(start_ms);
    if dur_ms < MIN_RING_SUPPORTED_MS {
        return None;
    }
    let ranked = bank.rank(emb);
    let first = *ranked.first()?;
    let (best_key, cos_1, z_1) = (first.key, first.raw_cos, first.as_norm);
    let second = ranked.get(1).copied();
    let raw_cos_2 = second.map_or(0.0, |m| m.raw_cos);
    let z_2 = second.map_or(0.0, |m| m.as_norm);
    let z_margin = second.map_or(2.5, |m| z_1 - m.as_norm);
    let sparse_penalty = bank
        .profiles
        .iter()
        .find(|p| p.key == best_key)
        .map_or(0.0, |p| if p.enrolled_turns < 4 { 0.06 } else { 0.0 });
    let eff_cos_2 = raw_cos_2.max(if bank.has_unenrolled_remote {
        0.30
    } else {
        0.20
    });
    let (margin, raw_margin) = (cos_1 - eff_cos_2, cos_1 - raw_cos_2);

    if ranked.len() >= 2
        && ((cos_1 > 0.42 && raw_cos_2 > 0.42 && raw_margin < 0.16)
            || (dur_ms < 1_600 && raw_cos_2 >= 0.36 && raw_margin < 0.26)
            || (raw_cos_2 >= 0.35 && bank.profiles.len() >= 3 && z_2 >= 2.3 && z_margin < 2.0))
    {
        return None;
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

    let ring_touches_best = ring_speakers.contains(&best_key);
    let ring_contradicts_best = !ring_speakers.is_empty() && !ring_touches_best;
    let turn_bonus = match prev_remote {
        Some((prev_who, prev_end))
            if prev_who == best_key
                && start_ms.saturating_sub(prev_end) <= 1_200
                && !ring_contradicts_best =>
        {
            0.02
        }
        _ => 0.0,
    };

    if ring_touches_best && ring_speakers.len() <= 2 {
        let min_cos = (if dur_ms < 750 { 0.42 } else { 0.36 }) + sparse_penalty;
        return ((cos_1 + turn_bonus) >= min_cos
            && raw_margin >= 0.09
            && margin >= 0.05
            && z_1 >= 1.65
            && z_margin >= 0.55)
            .then_some(best_key);
    }
    if dur_ms < MIN_ZERO_RING_TURN_MS {
        return None;
    }
    if ring_contradicts_best {
        if dur_ms < 1_800
            || heard
                .within(start_ms, end_ms)
                .all(|s| matches!(s, State::Held(_)))
        {
            return None;
        }
        let ring_cos = ring_speakers
            .iter()
            .filter_map(|&rk| bank.score(emb, rk))
            .fold(0.0_f32, f32::max);
        return (cos_1 >= 0.58 + sparse_penalty
            && (cos_1 - ring_cos) >= 0.22
            && raw_margin >= 0.18
            && margin >= 0.15
            && z_1 >= 2.8
            && z_margin >= 1.2)
            .then_some(best_key);
    }

    let min_cos = (if dur_ms < 950 {
        0.48
    } else if dur_ms < 1_500 {
        0.43
    } else {
        0.40
    }) + sparse_penalty;
    ((cos_1 + turn_bonus) >= min_cos
        && raw_margin >= 0.11
        && margin >= 0.09
        && z_1 >= 2.05
        && z_margin >= 0.75)
        .then_some(best_key)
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
    if words.len() < 4 || dur_ms < 2_400 || bank.profiles.len() < 2 {
        return None;
    }
    let hop_ms = SLIDE_HOP_MS.max(dur_ms / 16);
    let mut windows: Vec<(u64, ParticipantKey, f32, f32)> = Vec::new();
    let mut win_start = entry.start_ms;
    while win_start + SLIDE_WINDOW_MS <= entry.end_ms + 150 {
        let win_end = (win_start + SLIDE_WINDOW_MS).min(entry.end_ms);
        if win_end.saturating_sub(win_start) < 1_000 {
            break;
        }
        if let Some((emb, stats)) = cache.embed_span(embedder, wav, win_start, win_end)
            && stats.rms >= 1.5e-4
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::evidence::Participant;
    use super::*;
    use crate::meeting::SpeakerName;

    fn unit_emb(x: f32, y: f32, z: f32) -> Embedding {
        Embedding::from_raw(vec![x, y, z]).unwrap()
    }

    #[test]
    fn session_cache_evicts_older_half_at_cap_and_clears_on_directory_change() {
        let mut cache = SessionVoiceCache::default();
        let dir_a = PathBuf::from("/tmp/meeting-a");
        let dir_b = PathBuf::from("/tmp/meeting-b");
        cache.reset_for(&dir_a);
        for i in 0..=MAX_CACHED_SPANS {
            let s = (i as u64) * 100;
            cache.insert_bounded(
                (s, s + 80),
                (unit_emb(1.0, 0.0, 0.0), SignalStats::default()),
            );
        }
        assert!(cache.spans.len() < MAX_CACHED_SPANS);
        assert!(cache.spans.contains_key(&(
            (MAX_CACHED_SPANS as u64) * 100,
            (MAX_CACHED_SPANS as u64) * 100 + 80
        )));
        assert!(!cache.spans.contains_key(&(0, 80)));
        cache.reset_for(&dir_b);
        assert!(cache.spans.is_empty());
    }

    #[test]
    fn bank_enrollment_and_abstention_gates_distinguish_solo_overlap_and_contradicting_ring() {
        let p2 = ParticipantKey::numbered(2);
        let p3 = ParticipantKey::numbered(3);
        let mut candidates = HashMap::new();
        candidates.insert(
            p2,
            vec![
                (1_500, unit_emb(1.0, 0.0, 0.0)),
                (1_500, unit_emb(0.99, 0.05, 0.0)),
                (1_500, unit_emb(0.99, -0.05, 0.0)),
                (1_500, unit_emb(1.0, 0.02, 0.0)),
            ],
        );
        candidates.insert(
            p3,
            vec![
                (1_500, unit_emb(0.0, 1.0, 0.0)),
                (1_500, unit_emb(0.05, 0.99, 0.0)),
                (1_500, unit_emb(-0.05, 0.99, 0.0)),
                (1_500, unit_emb(0.02, 1.0, 0.0)),
            ],
        );
        let bank = VoiceBank::from_candidates(&[p2, p3], &candidates);
        assert_eq!(bank.profiles.len(), 2);

        let evidence = vec![
            Evidence::Participant(Participant {
                at_ms: 0,
                key: ParticipantKey::numbered(1),
                name: SpeakerName::parse("Alex"),
                is_local: true,
            }),
            Evidence::Participant(Participant {
                at_ms: 0,
                key: p2,
                name: SpeakerName::parse("Blair"),
                is_local: false,
            }),
            Evidence::Participant(Participant {
                at_ms: 0,
                key: p3,
                name: SpeakerName::parse("Casey"),
                is_local: false,
            }),
            Evidence::Floor {
                at_ms: 0,
                holder: None,
                local_speaking: false,
                took_ms: 5,
            },
            Evidence::Floor {
                at_ms: 500,
                holder: None,
                local_speaking: false,
                took_ms: 5,
            },
            Evidence::Floor {
                at_ms: 1_000,
                holder: None,
                local_speaking: false,
                took_ms: 5,
            },
            Evidence::Floor {
                at_ms: 1_500,
                holder: None,
                local_speaking: false,
                took_ms: 5,
            },
        ];
        let roster = Roster::of(&evidence);
        let empty_floor = Floor::seen(&evidence, &roster);

        // Clear match on neutral floor names p2.
        assert_eq!(
            decide_unnamed_speaker(
                (200, 1_400),
                &unit_emb(0.98, 0.05, 0.0),
                &bank,
                (&empty_floor, &empty_floor),
                None,
            ),
            Some(p2)
        );

        // Simultaneous equal-energy overlap (y = s_A + s_B) abstains to None.
        assert_eq!(
            decide_unnamed_speaker(
                (200, 1_400),
                &unit_emb(1.0, 1.0, 0.0),
                &bank,
                (&empty_floor, &empty_floor),
                None,
            ),
            None
        );

        // Short zero-ring vocalization (< 600 ms) abstains to None.
        assert_eq!(
            decide_unnamed_speaker(
                (200, 700),
                &unit_emb(1.0, 0.0, 0.0),
                &bank,
                (&empty_floor, &empty_floor),
                None,
            ),
            None
        );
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
