//! Pause-, breath-valley-, and speaker-handoff-aware 16 kHz audio chunker for
//! meeting tracks.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use crate::meeting::NO_AUDIO_YET;
use crate::transcription::pause_segmenter::PauseSegmenter;

use super::{FRAME, MeetingSource, RATE, chunk_level};

/// Pause cuts closer than this to the chunk start are ignored.
const CHUNK_MIN: usize = RATE * 3;
/// The first pause after this length ends a chunk. Short chunks keep the
/// in-call transcript a few seconds behind the call.
const CHUNK_TARGET: usize = RATE * 6;
/// Soft-valley ceiling: between `CHUNK_TARGET` (6 s) and `CHUNK_MAX` (14 s),
/// full pauses cut immediately; at `CHUNK_MAX`, the chunker prefers the
/// quietest >=160 ms breath valley in `6..14 s` before falling back to an
/// overlapped hard cut.
const CHUNK_MAX: usize = RATE * 14;
pub(in crate::meeting) const CHUNK_OVERLAP: usize = RATE * 2;
const MIN_TAIL: usize = RATE * 3 / 10;
/// Minimum width of a soft breath valley (8 frames = 160 ms, matching Silero
/// `MIN_SPEECH_MS` and ignoring 60 ms intra-word stop closures).
const VALLEY_FRAMES: usize = 8;
/// How far below the chunk's active speech level every frame in a soft valley
/// must sit.
const VALLEY_DROP_DB: f32 = 10.0;

/// Minimum accumulated piece length (1.8 s) before a remote speaker floor
/// transition can cut the system track.
const HANDOFF_MIN: usize = RATE * 9 / 5;
/// Search window around a remote floor transition `t_ring`:
/// `(t_ring - 800 ms)..=(t_ring + 100 ms)`.
const HANDOFF_LOOKBACK: usize = RATE * 4 / 5;
const HANDOFF_LOOKAHEAD: usize = RATE / 10;
/// Rapid back-and-forth transitions closer than 800 ms count as tile flicker.
const HANDOFF_DEBOUNCE: usize = RATE * 4 / 5;
/// 10 ms energy step and 80 ms (8-step) valley width for floor-handoff cuts.
const HANDOFF_STEP: usize = RATE / 100;
const HANDOFF_VALLEY_STEPS: usize = 8;
const HANDOFF_VALLEY_SAMPLES: usize = HANDOFF_STEP * HANDOFF_VALLEY_STEPS;
const HANDOFF_HALF_VALLEY: usize = HANDOFF_VALLEY_SAMPLES / 2;

const TRANSITION_RING_CAPACITY: usize = 256;

struct FloorTransitionRing {
    slots: [AtomicU64; TRANSITION_RING_CAPACITY],
    write: AtomicUsize,
    read: AtomicUsize,
    first_audio_us: OnceLock<Arc<AtomicU64>>,
}

impl Default for FloorTransitionRing {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| AtomicU64::new(0)),
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            first_audio_us: OnceLock::new(),
        }
    }
}

/// Lock-free single-producer, single-consumer hint queue carrying confirmed
/// remote `Holder(A) -> Holder(B)` floor-switch timestamps (in meeting-timeline
/// milliseconds) from `SpeakerReader` to the live `System` `Chunker`.
#[derive(Clone, Default)]
pub(in crate::meeting) struct FloorTransitions(Arc<FloorTransitionRing>);

impl FloorTransitions {
    #[cfg_attr(
        target_os = "linux",
        allow(dead_code, reason = "the speaker reader is macOS and Windows only")
    )]
    pub(in crate::meeting) fn set_first_audio(&self, first_audio_us: Arc<AtomicU64>) {
        let _ = self.0.first_audio_us.set(first_audio_us);
    }

    #[cfg_attr(
        target_os = "linux",
        allow(dead_code, reason = "the speaker reader is macOS and Windows only")
    )]
    pub(in crate::meeting) fn push_ms(&self, at_ms: u64) {
        let write = self.0.write.load(Ordering::Relaxed);
        let read = self.0.read.load(Ordering::Acquire);
        if write.wrapping_sub(read) >= TRANSITION_RING_CAPACITY {
            return;
        }
        self.0.slots[write % TRANSITION_RING_CAPACITY].store(at_ms, Ordering::Relaxed);
        self.0.write.store(write.wrapping_add(1), Ordering::Release);
    }

    pub(in crate::meeting) fn pop_ms(&self) -> Option<u64> {
        let read = self.0.read.load(Ordering::Relaxed);
        if read == self.0.write.load(Ordering::Acquire) {
            return None;
        }
        let at_ms = self.0.slots[read % TRANSITION_RING_CAPACITY].load(Ordering::Relaxed);
        self.0.read.store(read.wrapping_add(1), Ordering::Release);
        Some(at_ms)
    }

    fn meeting_origin_ms(&self) -> Option<u64> {
        let first_us = self.0.first_audio_us.get()?.load(Ordering::Relaxed);
        (first_us != NO_AUDIO_YET).then_some(first_us / 1_000)
    }

    pub(in crate::meeting) fn drain_system_samples(
        &self,
        system_origin_ms: u64,
        base: usize,
        mut on_sample: impl FnMut(usize),
    ) {
        let meeting_origin_ms = self.meeting_origin_ms().unwrap_or(system_origin_ms);
        let track_offset_ms = system_origin_ms.saturating_sub(meeting_origin_ms);
        while let Some(at_ms) = self.pop_ms() {
            if let Some(track_ms) = at_ms.checked_sub(track_offset_ms)
                && let Some(sample) = ms_samples(track_ms).checked_sub(base)
            {
                on_sample(sample);
            }
        }
    }
}

pub(in crate::meeting) fn ms_samples(ms: u64) -> usize {
    ((u128::from(ms) * RATE as u128) / 1_000).min(usize::MAX as u128) as usize
}

#[derive(Debug)]
pub(in crate::meeting) struct Chunk {
    /// 16 kHz offset of `samples[0]` within the track.
    pub(super) start: usize,
    /// Leading samples shared with the previous chunk.
    pub(super) overlap: usize,
    /// Trailing samples the next chunk transcribes again.
    pub(super) tail: usize,
    pub(super) samples: Vec<f32>,
}

impl Chunk {
    pub(super) fn is_silent(&self) -> bool {
        chunk_level::silent(&self.samples)
    }
}

/// Splits a 16 kHz track into chunks that end at speaker floor handoffs,
/// pauses, or soft breath valleys when possible.
pub(in crate::meeting) struct Chunker {
    buffer: Vec<f32>,
    buffer_start: usize,
    chunk_start: usize,
    overlap: usize,
    segmenter: PauseSegmenter,
    pauses: VecDeque<usize>,
    handoffs: VecDeque<(usize, bool)>,
    last_handoff: Option<usize>,
    /// The track this chunker splits: only the microphone's chunks are
    /// raised, and only while its own recent level says it is quiet.
    source: MeetingSource,
    /// The microphone's recent loudness on its captured audio, which decides
    /// that raise; a system chunker never hears it.
    level: chunk_level::TrackLevel,
}

impl Chunker {
    /// Splits `source`'s track. Only microphone chunks are raised, and only
    /// while the track's own recent level says it is quiet; the system track
    /// is transcribed as it plays.
    pub(in crate::meeting) fn new(source: MeetingSource) -> Self {
        Self {
            buffer: Vec::new(),
            buffer_start: 0,
            chunk_start: 0,
            overlap: 0,
            segmenter: PauseSegmenter::for_meeting(),
            pauses: VecDeque::new(),
            handoffs: VecDeque::new(),
            last_handoff: None,
            source,
            level: chunk_level::TrackLevel::default(),
        }
    }

    /// Queues a remote speaker floor transition at 16 kHz sample `sample` in
    /// this chunker's coordinate space. Rapid `< 800 ms` back-and-forth
    /// switches are marked as flicker and ignored.
    pub(in crate::meeting) fn note_floor_handoff(&mut self, sample: usize) {
        if self.source != MeetingSource::System {
            return;
        }
        if self.last_handoff.is_some_and(|prev| sample < prev) {
            return;
        }
        let flickered = self
            .last_handoff
            .is_some_and(|prev| sample.saturating_sub(prev) < HANDOFF_DEBOUNCE);
        if flickered
            && let Some(back) = self.handoffs.back_mut()
            && sample.saturating_sub(back.0) < HANDOFF_DEBOUNCE
        {
            back.1 = true;
        }
        self.last_handoff = Some(sample);
        self.handoffs.push_back((sample, flickered));
    }

    /// Emits any chunks whose cut conditions are already satisfied by buffered
    /// audio and queued floor transitions.
    pub(in crate::meeting) fn drain_ready(&mut self) -> Vec<Chunk> {
        let mut chunks = Vec::new();
        while let Some(chunk) = self.next_chunk() {
            chunks.push(chunk);
        }
        self.segmenter.set_piece_start(self.chunk_start);
        chunks
    }

    /// Whether this track's chunks can be raised at all.
    fn raises(&self) -> bool {
        self.source == MeetingSource::Microphone
    }

    pub(in crate::meeting) fn push(&mut self, samples: &[f32]) -> Vec<Chunk> {
        let mut chunks = self.drain_ready();
        for frame in samples.chunks(FRAME) {
            if self.raises() {
                self.level.hear(frame);
            }
            self.buffer.extend_from_slice(frame);
            if let Some(cut) = self.segmenter.push(frame) {
                self.pauses.push_back(cut);
            }
            while let Some(chunk) = self.next_chunk() {
                chunks.push(chunk);
            }
            self.segmenter.set_piece_start(self.chunk_start);
        }
        chunks
    }

    /// Queues the rest of the audio as one last chunk and closes the track.
    /// A later push, after a gap, starts a fresh chunker at zero — the pause
    /// segmenter reports cuts from the first sample it ever heard, so it must
    /// not carry over — while the level window keeps what it heard.
    pub(in crate::meeting) fn finish(&mut self) -> Option<Chunk> {
        let chunk = self.rest(MIN_TAIL);
        let level = std::mem::take(&mut self.level);
        let source = self.source;
        *self = Self {
            level,
            ..Self::new(source)
        };
        chunk
    }

    /// The audio not yet in a chunk, as one last chunk, when at least
    /// `min_tail` samples follow the previous chunk; leaves the chunker as
    /// it was.
    fn rest(&self, min_tail: usize) -> Option<Chunk> {
        (self.end() >= self.chunk_start + min_tail.max(1))
            .then(|| self.chunk(self.chunk_start - self.overlap, self.end(), 0))
    }

    fn end(&self) -> usize {
        self.buffer_start + self.buffer.len()
    }

    /// The track's audio from `begin` to `cut`, raised while the track's own
    /// recent level says its microphone is quiet. A chunk the silence gate
    /// will skip is left as captured: raising silence would hand the model
    /// audio to invent words for.
    fn chunk(&self, begin: usize, cut: usize, tail: usize) -> Chunk {
        let mut samples = self.buffer[begin - self.buffer_start..cut - self.buffer_start].to_vec();
        if self.raises() && !chunk_level::silent(&samples) {
            chunk_level::raise(&mut samples, self.level.gain());
        }
        Chunk {
            start: begin,
            overlap: self.overlap,
            tail,
            samples,
        }
    }

    fn next_chunk(&mut self) -> Option<Chunk> {
        let start = self.chunk_start;
        let end = self.end();
        self.pauses.retain(|&cut| cut >= start + CHUNK_MIN);
        let limit = start + CHUNK_MAX;
        let preferred = self
            .pauses
            .iter()
            .copied()
            .find(|&cut| cut >= start + CHUNK_TARGET && cut <= limit.min(end));
        let (cut, next_overlap) = if let Some(cut) = self.next_handoff_cut(start, end, limit) {
            (cut, 0)
        } else if let Some(cut) = preferred {
            (cut, 0)
        } else if end >= limit {
            self.quiet_cut(start, limit)
                .or_else(|| self.pauses.iter().copied().rfind(|&cut| cut <= limit))
                .map_or((limit, CHUNK_OVERLAP), |cut| (cut, 0))
        } else {
            return None;
        };
        let chunk = self.chunk(start - self.overlap, cut, next_overlap);
        let keep_from = cut - next_overlap;
        self.buffer.drain(..keep_from - self.buffer_start);
        self.buffer_start = keep_from;
        self.chunk_start = cut;
        self.overlap = next_overlap;
        self.segmenter.set_piece_start(self.chunk_start);
        Some(chunk)
    }

    fn next_handoff_cut(&mut self, start: usize, end: usize, limit: usize) -> Option<usize> {
        if self.source != MeetingSource::System {
            return None;
        }
        while let Some(&(t_ring, flickered)) = self.handoffs.front() {
            if flickered || t_ring < start + HANDOFF_MIN {
                self.handoffs.pop_front();
                continue;
            }
            if t_ring > limit {
                break;
            }
            let search_end = (t_ring + HANDOFF_LOOKAHEAD).min(limit);
            if end < search_end {
                break;
            }
            self.handoffs.pop_front();
            if let Some(cut) = self.handoff_valley_cut(start, t_ring, search_end) {
                return Some(cut);
            }
        }
        None
    }

    /// Locates the midpoint of the quietest 80 ms energy valley within
    /// `(t_ring - 800 ms)..=(t_ring + 100 ms)`, respecting `start + 1.8 s`.
    fn handoff_valley_cut(&self, start: usize, t_ring: usize, search_end: usize) -> Option<usize> {
        let min_cut = start + HANDOFF_MIN;
        let win_start = t_ring
            .saturating_sub(HANDOFF_LOOKBACK)
            .max(min_cut.saturating_sub(HANDOFF_HALF_VALLEY))
            .max(self.buffer_start);
        let win_end = search_end.min(self.end());
        if win_end.saturating_sub(win_start) < HANDOFF_VALLEY_SAMPLES {
            return None;
        }
        let window = &self.buffer[win_start - self.buffer_start..win_end - self.buffer_start];
        let energies: Vec<f32> = window
            .as_chunks::<HANDOFF_STEP>()
            .0
            .iter()
            .map(|step| step_energy(step))
            .collect();
        if energies.len() < HANDOFF_VALLEY_STEPS {
            return None;
        }
        let dbs: Vec<f32> = energies
            .iter()
            .map(|&energy| 10.0 * energy.max(1e-18).log10())
            .collect();

        let piece = &self.buffer[start - self.buffer_start..win_end - self.buffer_start];
        let mut piece_dbs: Vec<f32> = piece
            .as_chunks::<FRAME>()
            .0
            .iter()
            .map(|frame| frame_db(frame))
            .collect();
        if !piece_dbs.is_empty() {
            piece_dbs.sort_by(f32::total_cmp);
            let speech_db = piece_dbs[piece_dbs.len() * 4 / 5];
            if speech_db > -55.0 {
                let ceiling_db = speech_db - VALLEY_DROP_DB;
                let mut best_run: Option<((i32, i32), usize)> = None;
                let mut idx = 0;
                while idx < dbs.len() {
                    if dbs[idx] > ceiling_db {
                        idx += 1;
                        continue;
                    }
                    let run_start = idx;
                    while idx < dbs.len() && dbs[idx] <= ceiling_db {
                        idx += 1;
                    }
                    let run_len = idx - run_start;
                    if run_len < HANDOFF_VALLEY_STEPS {
                        continue;
                    }
                    let mid = run_start + run_len / 2;
                    let w0 = mid
                        .saturating_sub(HANDOFF_VALLEY_STEPS / 2)
                        .clamp(run_start, idx - HANDOFF_VALLEY_STEPS);
                    let mean_energy = energies[w0..w0 + HANDOFF_VALLEY_STEPS].iter().sum::<f32>()
                        / HANDOFF_VALLEY_STEPS as f32;
                    let valley_db = 10.0 * mean_energy.max(1e-18).log10();
                    let score = (
                        (valley_db.max(-65.0) * 2.0).round() as i32,
                        -(run_len as i32),
                    );
                    let cut = win_start + (run_start + idx) * HANDOFF_STEP / 2;
                    if best_run.is_none_or(|(best, _)| score < best) {
                        best_run = Some((score, cut));
                    }
                }
                if let Some((_, cut)) = best_run {
                    return Some(cut);
                }
            }
        }

        let target_offset = t_ring.saturating_sub(win_start);
        let mut best_span: Option<((i32, usize), usize)> = None;
        for w0 in 0..=energies.len() - HANDOFF_VALLEY_STEPS {
            let mean_energy = energies[w0..w0 + HANDOFF_VALLEY_STEPS].iter().sum::<f32>()
                / HANDOFF_VALLEY_STEPS as f32;
            let span_db = 10.0 * mean_energy.max(1e-18).log10();
            let offset = w0 * HANDOFF_STEP + HANDOFF_HALF_VALLEY;
            let score = (
                (span_db.max(-65.0) * 10.0).round() as i32,
                offset.abs_diff(target_offset),
            );
            if best_span.is_none_or(|(best, _)| score < best) {
                best_span = Some((score, win_start + offset));
            }
        }
        best_span.map(|(_, cut)| cut)
    }

    /// Finds the midpoint of the quietest >=160 ms breath valley across
    /// `6..14 s` (`CHUNK_TARGET..CHUNK_MAX`) so fast speakers without a >=480 ms
    /// pause still cut cleanly between clauses instead of mid-word.
    fn quiet_cut(&self, start: usize, limit: usize) -> Option<usize> {
        let slice = &self.buffer[start - self.buffer_start..limit - self.buffer_start];
        let dbs: Vec<f32> = slice
            .as_chunks::<FRAME>()
            .0
            .iter()
            .map(|frame| frame_db(frame))
            .collect();
        if dbs.len() < CHUNK_MAX / FRAME {
            return None;
        }
        let mut sorted = dbs.clone();
        sorted.sort_by(f32::total_cmp);
        let speech_db = sorted[sorted.len() * 4 / 5];
        if speech_db <= -55.0 {
            return None;
        }
        let ceiling_db = speech_db - VALLEY_DROP_DB;
        let mut best: Option<((i32, i32), usize)> = None;
        let mut idx = CHUNK_TARGET / FRAME;
        while idx < dbs.len() {
            if dbs[idx] > ceiling_db {
                idx += 1;
                continue;
            }
            let run_start = idx;
            while idx < dbs.len() && dbs[idx] <= ceiling_db {
                idx += 1;
            }
            let run_len = idx - run_start;
            if run_len < VALLEY_FRAMES {
                continue;
            }
            let mid = run_start + run_len / 2;
            let win_start = mid
                .saturating_sub(VALLEY_FRAMES / 2)
                .clamp(run_start, idx - VALLEY_FRAMES);
            let mean_db = dbs[win_start..win_start + VALLEY_FRAMES]
                .iter()
                .map(|db| db.max(-80.0))
                .sum::<f32>()
                / VALLEY_FRAMES as f32;
            let score = ((mean_db * 10.0).round() as i32, -(run_len as i32));
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, start + mid * FRAME));
            }
        }
        best.map(|(_, cut)| cut)
    }
}

fn step_energy(samples: &[f32]) -> f32 {
    let count = samples.len() as f32;
    let mean = samples.iter().sum::<f32>() / count;
    let energy = samples
        .iter()
        .map(|sample| (sample - mean) * (sample - mean))
        .sum::<f32>()
        / count;
    if energy.is_finite() { energy } else { 1.0 }
}

fn frame_db(frame: &[f32]) -> f32 {
    10.0 * step_energy(frame).max(1e-18).log10()
}
