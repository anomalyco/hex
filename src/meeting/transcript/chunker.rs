//! Pause- and valley-aware 16 kHz audio chunker for meeting tracks.

use std::collections::VecDeque;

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

/// Splits a 16 kHz track into chunks that end at pauses or soft breath valleys
/// when possible.
pub(in crate::meeting) struct Chunker {
    buffer: Vec<f32>,
    buffer_start: usize,
    chunk_start: usize,
    overlap: usize,
    segmenter: PauseSegmenter,
    pauses: VecDeque<usize>,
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
            source,
            level: chunk_level::TrackLevel::default(),
        }
    }

    /// Whether this track's chunks can be raised at all.
    fn raises(&self) -> bool {
        self.source == MeetingSource::Microphone
    }

    pub(in crate::meeting) fn push(&mut self, samples: &[f32]) -> Vec<Chunk> {
        let mut chunks = Vec::new();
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
        let (cut, next_overlap) = match preferred {
            Some(cut) => (cut, 0),
            None if end >= limit => self
                .quiet_cut(start, limit)
                .or_else(|| self.pauses.iter().copied().rfind(|&cut| cut <= limit))
                .map_or((limit, CHUNK_OVERLAP), |cut| (cut, 0)),
            None => return None,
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

fn frame_db(frame: &[f32]) -> f32 {
    let count = frame.len() as f32;
    let mean = frame.iter().sum::<f32>() / count;
    let energy = frame
        .iter()
        .map(|sample| (sample - mean) * (sample - mean))
        .sum::<f32>()
        / count;
    if energy.is_finite() {
        10.0 * energy.max(1e-18).log10()
    } else {
        0.0
    }
}
