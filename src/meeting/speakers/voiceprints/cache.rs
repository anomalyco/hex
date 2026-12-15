//! Per-meeting in-RAM voiceprint memoization: positive and negative (`None`)
//! span embeddings, `< 750 ms` VAD expansions, live `VoiceBank` reuse, and
//! `bank_epoch`-keyed split/unnamed-turn decisions.
//!
//! Biometric privacy invariant: all embeddings, bank centroids, and per-span
//! memos live strictly in process RAM for a single recording and clear on drop.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use super::super::campplus::{CampPlus, Embedding};
use super::super::evidence::ParticipantKey;
use super::super::fbank::{FbankExtractor, SignalStats};
use super::super::prepared::PreparedEvidence;
use super::bank::{MIN_ACTIVE_SOLO_MS, VoiceBank};
use super::wav::WavSpanReader;
use crate::meeting::TranscriptEntry;
use crate::meeting::entry::WordTiming;

/// Maximum cached span embeddings per session before evicting the older half.
pub(super) const MAX_CACHED_SPANS: usize = 32_768;

type VadSpanKey = (u64, u64, u64, u64);
type VadSpanValue = (u64, u64, u64);

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) struct SplitCacheKey {
    pub(super) bank_epoch: u64,
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    pub(super) sig_hash: u64,
}

/// Opaque handle carrying `LiveNames`'s last healthy `VoiceBank` into finalize.
#[derive(Clone)]
pub(in crate::meeting::speakers) struct CarriedVoiceBank(pub(super) VoiceBank);

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) struct ScoreCacheKey {
    pub(super) bank_epoch: u64,
    pub(super) onset_lag_ms: u64,
    pub(super) release_tail_ms: u64,
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    pub(super) hard_min: u64,
    pub(super) hard_max: u64,
    pub(super) unhealthy_mode: bool,
    pub(super) local_overlap_clean: bool,
    pub(super) prev_speaker_near: Option<ParticipantKey>,
    pub(super) sandwich_speaker: Option<ParticipantKey>,
}

pub(super) fn split_signature(entry: &TranscriptEntry, words: &[WordTiming]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    entry.text.hash(&mut hasher);
    words.len().hash(&mut hasher);
    for w in words {
        w.start_ms.hash(&mut hasher);
        w.end_ms.hash(&mut hasher);
    }
    hasher.finish()
}

/// Ephemeral per-meeting memo of clip embeddings, VAD expansions, `VoiceBank`,
/// and settled per-entry voiceprint decisions used inside `LiveNames`.
#[derive(Default)]
pub(in crate::meeting::speakers) struct SessionVoiceCache {
    directory: Option<PathBuf>,
    pub(super) spans: HashMap<(u64, u64, bool), (Embedding, SignalStats)>,
    empty_spans: HashSet<(u64, u64, bool)>,
    vad_expansions: HashMap<VadSpanKey, VadSpanValue>,
    pub(super) last_bank: Option<VoiceBank>,
    bank_epoch: u64,
    last_bank_counts: Vec<(ParticipantKey, usize)>,
    last_unenrolled_rings: usize,
    split_decisions: HashMap<SplitCacheKey, Option<[(TranscriptEntry, ParticipantKey); 2]>>,
    score_decisions: HashMap<ScoreCacheKey, Option<ParticipantKey>>,
}

impl Drop for SessionVoiceCache {
    fn drop(&mut self) {
        self.clear_all();
    }
}

impl SessionVoiceCache {
    fn clear_all(&mut self) {
        self.spans.clear();
        self.empty_spans.clear();
        self.vad_expansions.clear();
        self.last_bank = None;
        self.last_bank_counts.clear();
        self.split_decisions.clear();
        self.score_decisions.clear();
    }

    pub(in crate::meeting::speakers) fn reset_for(&mut self, directory: &Path) {
        if self.directory.as_deref() != Some(directory) {
            self.clear_all();
            self.bank_epoch = 0;
            self.last_unenrolled_rings = 0;
            self.directory = Some(directory.to_path_buf());
        }
    }

    pub(in crate::meeting::speakers) fn invalidate_evidence(&mut self) {
        self.last_bank_counts.clear();
        self.split_decisions.clear();
        self.score_decisions.clear();
    }

    pub(in crate::meeting::speakers) fn carried_bank(&self) -> Option<CarriedVoiceBank> {
        self.last_bank
            .as_ref()
            .filter(|b| !b.profiles.is_empty())
            .cloned()
            .map(CarriedVoiceBank)
    }

    /// Only complete audio windows are memoized. They are still valid when the
    /// WAV closes, but the final evidence and speaker profiles can change.
    pub(in crate::meeting::speakers) fn into_final(
        mut self,
        bank: Option<CarriedVoiceBank>,
    ) -> Self {
        self.invalidate_evidence();
        self.last_unenrolled_rings = 0;
        self.last_bank = bank.map(|bank| bank.0);
        self.bank_epoch = u64::from(self.last_bank.is_some());
        self
    }

    pub(super) fn bank_epoch(&self) -> u64 {
        self.bank_epoch
    }

    pub(super) fn reusable_live_bank(
        &self,
        remote_keys: &[ParticipantKey],
        eligible: &HashMap<ParticipantKey, Vec<(u64, u64)>>,
        prepared: &PreparedEvidence,
    ) -> Option<VoiceBank> {
        let saved = self.last_bank.as_ref()?;
        let active_keys: Vec<ParticipantKey> = remote_keys
            .iter()
            .copied()
            .filter(|k| {
                eligible.get(k).is_some_and(|spans| {
                    spans.iter().map(|(s, e)| e.saturating_sub(*s)).sum::<u64>()
                        >= MIN_ACTIVE_SOLO_MS
                })
            })
            .collect();
        if active_keys.len() != self.last_bank_counts.len() {
            return None;
        }
        for &key in &active_keys {
            let &(_, prev_cnt) = self.last_bank_counts.iter().find(|&&(k, _)| k == key)?;
            let now_cnt = eligible.get(&key).map_or(0, Vec::len);
            if now_cnt != prev_cnt
                && (prev_cnt < 8 || now_cnt < prev_cnt || now_cnt >= prev_cnt + 8)
            {
                return None;
            }
        }
        let enrolled_keys: Vec<ParticipantKey> = saved.profiles.iter().map(|p| p.key).collect();
        if (prepared.unenrolled_ring_count(remote_keys, &enrolled_keys) > 0)
            != (self.last_unenrolled_rings > 0)
        {
            return None;
        }
        Some(saved.clone())
    }

    pub(super) fn store_bank(
        &mut self,
        bank: VoiceBank,
        counts: Vec<(ParticipantKey, usize)>,
        unenrolled_rings: usize,
    ) {
        self.bank_epoch = self.bank_epoch.wrapping_add(1).max(1);
        self.last_bank = Some(bank);
        self.last_bank_counts = counts;
        self.last_unenrolled_rings = unenrolled_rings;
        self.split_decisions.clear();
        self.score_decisions.clear();
    }

    pub(super) fn insert_bounded(
        &mut self,
        key: (u64, u64, bool),
        value: (Embedding, SignalStats),
    ) {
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

    fn insert_empty(&mut self, key: (u64, u64, bool)) {
        if self.empty_spans.len() >= MAX_CACHED_SPANS {
            self.empty_spans.clear();
        }
        self.empty_spans.insert(key);
    }

    pub(in crate::meeting::speakers) fn embed_span(
        &mut self,
        embedder: &CampPlus,
        wav: &mut WavSpanReader,
        start_ms: u64,
        end_ms: u64,
    ) -> Option<(Embedding, SignalStats)> {
        let key = (start_ms, end_ms, false);
        if let Some(cached) = self.spans.get(&key) {
            return Some(cached.clone());
        }
        if self.empty_spans.contains(&key) {
            return None;
        }
        let (slice, complete) = wav.read_range_ms(start_ms, end_ms)?;
        if slice.len() <= 400 {
            if complete {
                self.insert_empty(key);
            }
            return None;
        }
        let stats = FbankExtractor::signal_stats(&slice);
        let Some(emb) = embedder.embed(&slice) else {
            if complete {
                self.insert_empty(key);
            }
            return None;
        };
        let value = (emb, stats);
        if complete {
            self.insert_bounded(key, value.clone());
        }
        Some(value)
    }

    pub(in crate::meeting::speakers) fn embed_short_padded(
        &mut self,
        embedder: &CampPlus,
        wav: &mut WavSpanReader,
        start_ms: u64,
        end_ms: u64,
    ) -> Option<(Embedding, SignalStats)> {
        let key = (start_ms, end_ms, true);
        if let Some(cached) = self.spans.get(&key) {
            return Some(cached.clone());
        }
        if self.empty_spans.contains(&key) {
            return None;
        }
        let (slice, complete) = wav.read_range_ms(start_ms, end_ms)?;
        if slice.len() <= 400 {
            if complete {
                self.insert_empty(key);
            }
            return None;
        }
        let stats = FbankExtractor::signal_stats(&slice);
        let Some(emb) = embedder.embed_short_padded(&slice) else {
            if complete {
                self.insert_empty(key);
            }
            return None;
        };
        let value = (emb, stats);
        if complete {
            self.insert_bounded(key, value.clone());
        }
        Some(value)
    }

    pub(super) fn expand_voiced_cached(
        &mut self,
        wav: &mut WavSpanReader,
        win_s: u64,
        win_e: u64,
        start_ms: u64,
        end_ms: u64,
    ) -> (u64, u64, u64) {
        let key = (win_s, win_e, start_ms, end_ms);
        if let Some(&cached) = self.vad_expansions.get(&key) {
            return cached;
        }
        let Some((samples, complete)) = wav.read_range_ms(win_s, win_e) else {
            return (start_ms, end_ms, 0);
        };
        let out = FbankExtractor::expand_voiced_span(&samples, win_s, start_ms, end_ms);
        if complete {
            if self.vad_expansions.len() >= MAX_CACHED_SPANS {
                self.vad_expansions.clear();
            }
            self.vad_expansions.insert(key, out);
        }
        out
    }

    pub(super) fn get_split(
        &self,
        key: &SplitCacheKey,
    ) -> Option<Option<[(TranscriptEntry, ParticipantKey); 2]>> {
        self.split_decisions.get(key).cloned()
    }

    pub(super) fn insert_split(
        &mut self,
        key: SplitCacheKey,
        val: Option<[(TranscriptEntry, ParticipantKey); 2]>,
    ) {
        if self.split_decisions.len() >= MAX_CACHED_SPANS {
            self.split_decisions.clear();
        }
        self.split_decisions.insert(key, val);
    }

    pub(super) fn get_score(&self, key: &ScoreCacheKey) -> Option<Option<ParticipantKey>> {
        self.score_decisions.get(key).copied()
    }

    pub(super) fn insert_score(&mut self, key: ScoreCacheKey, val: Option<ParticipantKey>) {
        if self.score_decisions.len() >= MAX_CACHED_SPANS {
            self.score_decisions.clear();
        }
        self.score_decisions.insert(key, val);
    }
}
