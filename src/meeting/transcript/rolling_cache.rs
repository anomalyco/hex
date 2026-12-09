//! Incremental rolling transcript and echo-suppression cache.
//!
//! Anchors a settled prefix strictly before
//! `min_settled_ms.saturating_sub(ECHO_WINDOW_MS + UTTERANCE_GAP_MS)` (and
//! within `EchoEnvelope::stable_before_ms`) at an utterance gap boundary so
//! each ~3 s chunk only joins and echo-scores the active tail window while
//! remaining bit-for-bit identical to full `rolling_view_timed` recomputation.

use super::super::echo::EchoEnvelope;
use super::super::entry::WordTiming;
use super::rolling::view_origin_ms;
use super::{
    CHUNK_OVERLAP, CachedSystemEntry, ECHO_WINDOW_MS, MeetingSource, RollingCoverage,
    SystemEchoItem, TrackTranscript, TranscriptEntry, UTTERANCE_GAP_MS, samples_ms,
    suppress_microphone_utterances,
};

#[derive(Default)]
pub(super) struct RollingViewCache {
    origin_ms: Option<u64>,
    track_mask: (bool, bool),
    env_generation: u64,
    env_was_empty: bool,
    anchor_ms: u64,
    track_cursors: [usize; 2],
    cursor_guards: [Option<(u64, u64)>; 2],
    has_settled_mic: bool,
    max_settled_mic_end_ms: u64,
    settled_system: Vec<CachedSystemEntry>,
    settled_joined_len: usize,
    entries: Vec<TranscriptEntry>,
    words: Vec<Vec<WordTiming>>,
    reset_epoch: u64,
}

impl RollingViewCache {
    fn reset_to(
        &mut self,
        origin_ms: u64,
        track_mask: (bool, bool),
        env_generation: u64,
        env_was_empty: bool,
    ) {
        self.origin_ms = Some(origin_ms);
        self.track_mask = track_mask;
        self.env_generation = env_generation;
        self.env_was_empty = env_was_empty;
        self.anchor_ms = 0;
        self.track_cursors = [0, 0];
        self.cursor_guards = [None, None];
        self.has_settled_mic = false;
        self.max_settled_mic_end_ms = 0;
        self.settled_system.clear();
        self.settled_joined_len = 0;
        self.entries.clear();
        self.words.clear();
        self.reset_epoch = self.reset_epoch.wrapping_add(1);
    }

    pub(super) fn reset_epoch(&self) -> u64 {
        self.reset_epoch
    }

    pub(super) fn settled_len(&self) -> usize {
        self.settled_joined_len
    }

    pub(super) fn entries(&self) -> &[TranscriptEntry] {
        &self.entries
    }

    pub(super) fn tail_entries(&self) -> &[TranscriptEntry] {
        &self.entries[self.settled_joined_len..]
    }

    pub(super) fn words(&self) -> &[Vec<WordTiming>] {
        &self.words
    }

    pub(super) fn update(
        &mut self,
        tracks: [Option<&TrackTranscript>; 2],
        system_advancing: bool,
        microphone_shown_ms: u64,
        envelope: &EchoEnvelope,
    ) -> RollingCoverage {
        let origin_ms = view_origin_ms(tracks);
        let [system, microphone] = tracks;
        let system_settled = system.map(|track| track.settled_ms);
        let microphone_settled = microphone.map(|track| match system_settled {
            Some(sys) if system_advancing => track
                .settled_ms
                .min(sys)
                .max(microphone_shown_ms.min(track.settled_ms)),
            _ => track.settled_ms,
        });
        let covered_ms = RollingCoverage {
            system: system_settled.map(|through| through.saturating_sub(origin_ms)),
            microphone: microphone_settled.map(|through| through.saturating_sub(origin_ms)),
        };

        let track_mask = (system.is_some(), microphone.is_some());
        let env_empty = envelope.is_empty();
        let env_gen = envelope.generation();
        let valid = self.origin_ms == Some(origin_ms)
            && self.track_mask == track_mask
            && self.env_generation == env_gen
            && !(self.env_was_empty && !env_empty && self.settled_joined_len > 0)
            && self.anchor_ms <= system_settled.unwrap_or(u64::MAX)
            && self.anchor_ms <= microphone_settled.unwrap_or(u64::MAX)
            && track_tail_valid(
                system,
                self.track_cursors[0],
                self.cursor_guards[0],
                self.anchor_ms,
            )
            && track_tail_valid(
                microphone,
                self.track_cursors[1],
                self.cursor_guards[1],
                self.anchor_ms,
            );
        if !valid {
            self.reset_to(origin_ms, track_mask, env_gen, env_empty);
        } else {
            self.env_was_empty = env_empty;
        }

        let overlap_ms = samples_ms(CHUNK_OVERLAP);
        let sys_safe_ms = match system {
            Some(sys) => track_safe_frontier(sys, self.track_cursors[0], None, overlap_ms),
            None => u64::MAX,
        };
        let mic_safe_ms = match microphone {
            Some(mic) => {
                track_safe_frontier(mic, self.track_cursors[1], microphone_settled, overlap_ms)
            }
            None => u64::MAX,
        };
        let watermark_ms = sys_safe_ms.min(mic_safe_ms);
        if watermark_ms == u64::MAX {
            self.entries.clear();
            self.words.clear();
            return covered_ms;
        }

        let min_settled_ms = system_settled
            .unwrap_or(u64::MAX)
            .min(microphone_settled.unwrap_or(u64::MAX));
        let env_safe_ms = envelope.stable_before_ms(system_advancing);
        let target_anchor = watermark_ms
            .min(min_settled_ms)
            .saturating_sub(ECHO_WINDOW_MS + UTTERANCE_GAP_MS)
            .min(env_safe_ms);

        let best_anchor = self.choose_anchor(
            microphone,
            microphone_settled,
            target_anchor,
            watermark_ms,
            env_safe_ms,
        );

        self.entries.truncate(self.settled_joined_len);
        self.words.truncate(self.settled_joined_len);

        if best_anchor > self.anchor_ms {
            self.retire_up_to(
                system,
                microphone,
                microphone_settled,
                best_anchor,
                origin_ms,
                envelope,
            );
        }

        let mut tail_pairs = Vec::new();
        if let Some(sys) = system {
            collect_tail(sys, self.track_cursors[0], None, &mut tail_pairs);
        }
        if let Some(mic) = microphone {
            collect_tail(
                mic,
                self.track_cursors[1],
                microphone_settled,
                &mut tail_pairs,
            );
        }
        if !tail_pairs.is_empty() {
            tail_pairs.sort_by_key(|(entry, _)| entry.start_ms);
            self.append_joined_tail(tail_pairs, origin_ms, envelope);
        }

        covered_ms
    }

    fn choose_anchor(
        &self,
        microphone: Option<&TrackTranscript>,
        microphone_settled: Option<u64>,
        target_anchor: u64,
        watermark_ms: u64,
        env_safe_ms: u64,
    ) -> u64 {
        if target_anchor <= self.anchor_ms {
            return self.anchor_ms;
        }
        let Some(mic) = microphone else {
            return target_anchor;
        };
        let through = microphone_settled.unwrap_or(mic.settled_ms);
        let mut cand_mic: Vec<&TranscriptEntry> = Vec::new();
        for entry in &mic.entries[self.track_cursors[1]..] {
            if entry.start_ms < mic.settled_ms && entry.end_ms <= through {
                if entry.start_ms < target_anchor {
                    cand_mic.push(entry);
                } else {
                    break;
                }
            }
        }
        let mut best = self.anchor_ms;
        let cap0 = cand_mic
            .first()
            .map_or(target_anchor, |e| e.start_ms.min(target_anchor));
        if cap0 > self.anchor_ms
            && (!self.has_settled_mic || self.max_settled_mic_end_ms + UTTERANCE_GAP_MS < cap0)
        {
            best = cap0;
        }
        let mut max_end = if self.has_settled_mic {
            self.max_settled_mic_end_ms
        } else {
            0
        };
        for (idx, entry) in cand_mic.iter().enumerate() {
            max_end = max_end.max(entry.end_ms);
            let next_bound = cand_mic
                .get(idx + 1)
                .map_or(target_anchor, |next| next.start_ms.min(target_anchor));
            if next_bound > self.anchor_ms
                && max_end <= env_safe_ms
                && max_end + UTTERANCE_GAP_MS < next_bound
                && max_end + ECHO_WINDOW_MS <= watermark_ms
            {
                best = next_bound;
            }
        }
        best
    }

    fn retire_up_to(
        &mut self,
        system: Option<&TrackTranscript>,
        microphone: Option<&TrackTranscript>,
        microphone_settled: Option<u64>,
        new_anchor: u64,
        origin_ms: u64,
        envelope: &EchoEnvelope,
    ) {
        let mut retiring = Vec::new();
        if let Some(sys) = system {
            self.track_cursors[0] =
                drain_before(sys, self.track_cursors[0], None, new_anchor, &mut retiring);
            self.cursor_guards[0] = self.track_cursors[0]
                .checked_sub(1)
                .and_then(|i| sys.entries.get(i))
                .map(|e| (e.start_ms, e.end_ms));
        }
        if let Some(mic) = microphone {
            self.track_cursors[1] = drain_before(
                mic,
                self.track_cursors[1],
                microphone_settled,
                new_anchor,
                &mut retiring,
            );
            self.cursor_guards[1] = self.track_cursors[1]
                .checked_sub(1)
                .and_then(|i| mic.entries.get(i))
                .map(|e| (e.start_ms, e.end_ms));
        }
        self.anchor_ms = new_anchor;
        if retiring.is_empty() {
            return;
        }

        retiring.sort_by_key(|(entry, _)| entry.start_ms);
        let old_sys_len = self.settled_system.len();
        let mut running_end = self.settled_system.last().map_or(0, |s| s.max_end_ms);
        let mut min_mic_start = None::<u64>;
        for (entry, _) in &retiring {
            if entry.source == MeetingSource::System {
                let cached = CachedSystemEntry::new(entry, running_end);
                running_end = cached.max_end_ms;
                self.settled_system.push(cached);
            } else {
                self.has_settled_mic = true;
                self.max_settled_mic_end_ms = self.max_settled_mic_end_ms.max(entry.end_ms);
                if min_mic_start.is_none() {
                    min_mic_start = Some(entry.start_ms);
                }
            }
        }

        let dropped = if let Some(min_mic) = min_mic_start {
            let query_floor = min_mic.saturating_sub(ECHO_WINDOW_MS);
            let base =
                self.settled_system[..old_sys_len].partition_point(|s| s.max_end_ms <= query_floor);
            let mut lookahead = Vec::new();
            if let Some(sys) = system {
                let mut look_max = running_end;
                for entry in &sys.entries[self.track_cursors[0]..] {
                    if entry.start_ms >= new_anchor + ECHO_WINDOW_MS {
                        break;
                    }
                    if entry.start_ms < sys.settled_ms {
                        let cached = CachedSystemEntry::new(entry, look_max);
                        look_max = cached.max_end_ms;
                        lookahead.push(cached);
                    }
                }
            }
            let mut remote: Vec<SystemEchoItem<'_>> =
                Vec::with_capacity(self.settled_system.len() - base + lookahead.len());
            remote.extend(
                self.settled_system[base..]
                    .iter()
                    .map(CachedSystemEntry::as_item),
            );
            remote.extend(lookahead.iter().map(CachedSystemEntry::as_item));
            let mic_refs = retiring
                .iter()
                .enumerate()
                .filter(|(_, (entry, _))| entry.source == MeetingSource::Microphone)
                .map(|(i, (entry, _))| (i, entry))
                .collect();
            suppress_microphone_utterances(retiring.len(), mic_refs, &remote, |s, e| {
                envelope.assess(s, e)
            })
            .0
        } else {
            vec![false; retiring.len()]
        };

        push_kept_shifted(
            retiring,
            dropped,
            origin_ms,
            &mut self.entries,
            &mut self.words,
        );
        self.settled_joined_len = self.entries.len();
        let cutoff = new_anchor.saturating_sub(ECHO_WINDOW_MS);
        let stale = self
            .settled_system
            .partition_point(|entry| entry.max_end_ms <= cutoff);
        self.settled_system.drain(..stale);
    }

    fn append_joined_tail(
        &mut self,
        tail_pairs: Vec<(TranscriptEntry, Vec<WordTiming>)>,
        origin_ms: u64,
        envelope: &EchoEnvelope,
    ) {
        let min_mic_start = tail_pairs
            .iter()
            .find(|(entry, _)| entry.source == MeetingSource::Microphone)
            .map(|(entry, _)| entry.start_ms);
        let dropped = if let Some(min_mic) = min_mic_start {
            let query_floor = min_mic.saturating_sub(ECHO_WINDOW_MS);
            let base = self
                .settled_system
                .partition_point(|s| s.max_end_ms <= query_floor);
            let mut running_end = self.settled_system.last().map_or(0, |s| s.max_end_ms);
            let tail_sys: Vec<CachedSystemEntry> = tail_pairs
                .iter()
                .filter(|(entry, _)| entry.source == MeetingSource::System)
                .map(|(entry, _)| {
                    let cached = CachedSystemEntry::new(entry, running_end);
                    running_end = cached.max_end_ms;
                    cached
                })
                .collect();
            let mut remote: Vec<SystemEchoItem<'_>> =
                Vec::with_capacity(self.settled_system.len() - base + tail_sys.len());
            remote.extend(
                self.settled_system[base..]
                    .iter()
                    .map(CachedSystemEntry::as_item),
            );
            remote.extend(tail_sys.iter().map(CachedSystemEntry::as_item));
            let mic_refs = tail_pairs
                .iter()
                .enumerate()
                .filter(|(_, (entry, _))| entry.source == MeetingSource::Microphone)
                .map(|(i, (entry, _))| (i, entry))
                .collect();
            suppress_microphone_utterances(tail_pairs.len(), mic_refs, &remote, |s, e| {
                envelope.assess(s, e)
            })
            .0
        } else {
            vec![false; tail_pairs.len()]
        };

        push_kept_shifted(
            tail_pairs,
            dropped,
            origin_ms,
            &mut self.entries,
            &mut self.words,
        );
    }
}

fn track_tail_valid(
    track: Option<&TrackTranscript>,
    cursor: usize,
    guard: Option<(u64, u64)>,
    anchor_ms: u64,
) -> bool {
    match track {
        None => cursor == 0,
        Some(t) => {
            t.entries.len() >= cursor
                && cursor
                    .checked_sub(1)
                    .and_then(|i| t.entries.get(i))
                    .map(|e| (e.start_ms, e.end_ms))
                    == guard
                && t.entries[cursor..]
                    .iter()
                    .all(|entry| entry.start_ms >= anchor_ms)
        }
    }
}

fn track_safe_frontier(
    track: &TrackTranscript,
    cursor: usize,
    through: Option<u64>,
    overlap_ms: u64,
) -> u64 {
    let pending_word = track
        .words
        .first()
        .map_or(u64::MAX, |w| w.start_ms.max(0) as u64);
    let seam_floor = track.settled_ms.saturating_sub(overlap_ms);
    let mut unshown_min = u64::MAX;
    let mut inversion_min = u64::MAX;
    let mut prev_start = 0_u64;
    for (idx, entry) in track.entries[cursor..].iter().enumerate() {
        let included =
            entry.start_ms < track.settled_ms && through.is_none_or(|limit| entry.end_ms <= limit);
        if !included {
            unshown_min = unshown_min.min(entry.start_ms);
        }
        if idx > 0 && entry.start_ms < prev_start {
            inversion_min = inversion_min.min(entry.start_ms);
        }
        prev_start = prev_start.max(entry.start_ms);
    }
    track
        .settled_ms
        .min(through.unwrap_or(u64::MAX))
        .min(pending_word)
        .min(seam_floor)
        .min(unshown_min)
        .min(inversion_min)
}

fn drain_before(
    track: &TrackTranscript,
    mut cursor: usize,
    through: Option<u64>,
    new_anchor: u64,
    out: &mut Vec<(TranscriptEntry, Vec<WordTiming>)>,
) -> usize {
    while cursor < track.entries.len() {
        let entry = &track.entries[cursor];
        let included =
            entry.start_ms < track.settled_ms && through.is_none_or(|limit| entry.end_ms <= limit);
        if !included || entry.start_ms >= new_anchor {
            break;
        }
        out.push((
            entry.clone(),
            track.entry_words.get(cursor).cloned().unwrap_or_default(),
        ));
        cursor += 1;
    }
    cursor
}

fn collect_tail(
    track: &TrackTranscript,
    cursor: usize,
    through: Option<u64>,
    out: &mut Vec<(TranscriptEntry, Vec<WordTiming>)>,
) {
    for (offset, entry) in track.entries[cursor..].iter().enumerate() {
        if entry.start_ms < track.settled_ms && through.is_none_or(|limit| entry.end_ms <= limit) {
            out.push((
                entry.clone(),
                track
                    .entry_words
                    .get(cursor + offset)
                    .cloned()
                    .unwrap_or_default(),
            ));
        }
    }
}

fn push_kept_shifted(
    pairs: Vec<(TranscriptEntry, Vec<WordTiming>)>,
    dropped: Vec<bool>,
    origin_ms: u64,
    entries: &mut Vec<TranscriptEntry>,
    words: &mut Vec<Vec<WordTiming>>,
) {
    for ((mut entry, mut entry_words), is_dropped) in pairs.into_iter().zip(dropped) {
        if is_dropped {
            continue;
        }
        entry.start_ms = entry.start_ms.saturating_sub(origin_ms);
        entry.end_ms = entry.end_ms.saturating_sub(origin_ms);
        // Kept identical to `join_timed_entries`: a call app's start
        // announcement is never part of the transcript.
        if super::announcements::is_call_announcement(entry.source, entry.start_ms, &entry.text) {
            continue;
        }
        for word in &mut entry_words {
            word.start_ms = word.start_ms.saturating_sub(origin_ms);
            word.end_ms = word.end_ms.saturating_sub(origin_ms);
        }
        entries.push(entry);
        words.push(entry_words);
    }
}
