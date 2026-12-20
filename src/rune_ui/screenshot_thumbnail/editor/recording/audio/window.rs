//! Bounded decoded-audio window shared between a background decoder and the real-time render
//! callback. The callback only uses `try_lock` and reads immutable chunks; all allocation and
//! eviction happens on the worker thread.

use std::sync::{Condvar, Mutex, MutexGuard};

/// Frames in one preallocated streaming chunk (about 43 ms at 48 kHz).
pub(super) const CHUNK_FRAMES: usize = 2048;
/// Maximum chunks retained around the playhead (~4.1 s of timeline audio, ~1.5 MiB per track).
pub(super) const MAX_CHUNKS: usize = 96;
/// Chunks kept behind the playhead for small sync corrections.
pub(super) const BEHIND_CHUNKS: usize = 1;

/// One contiguous, aligned block of 48 kHz stereo `f32` samples on the movie clock.
pub(super) struct Chunk {
    pub start: i64,
    pub pcm: Box<[f32]>,
}

impl Chunk {
    pub(super) fn new(start: i64, pcm: Box<[f32]>) -> Self {
        Self { start, pcm }
    }
}

/// Sorted, bounded set of chunks keyed by their aligned movie-frame start.
pub(super) struct Window {
    pub chunks: Vec<Chunk>,
}

impl Window {
    pub(super) fn new() -> Self {
        Self { chunks: Vec::new() }
    }

    /// Returns the stereo sample at `movie_frame`, or `None` when that chunk is not buffered.
    pub(super) fn sample(&self, movie_frame: i64) -> Option<[f32; 2]> {
        if movie_frame < 0 {
            return None;
        }
        let start = movie_frame.div_euclid(CHUNK_FRAMES as i64) * CHUNK_FRAMES as i64;
        match self
            .chunks
            .binary_search_by_key(&start, |chunk| chunk.start)
        {
            Ok(index) => {
                let chunk = &self.chunks[index];
                let offset = usize::try_from(movie_frame - chunk.start).ok()?;
                let base = offset.checked_mul(2)?;
                if base + 1 < chunk.pcm.len() {
                    Some([chunk.pcm[base], chunk.pcm[base + 1]])
                } else {
                    None
                }
            }
            Err(_) => None,
        }
    }

    /// Returns the linearly interpolated stereo sample at a fractional Q32.32 movie frame.
    /// Integer playback positions take the direct lookup path.
    pub(super) fn sample_q32(&self, position_q32: i128) -> Option<[f32; 2]> {
        let frame = (position_q32 >> 32) as i64;
        let frac = ((position_q32 & 0xffff_ffff) as f64 / 4_294_967_296.0) as f32;
        let low = self.sample(frame)?;
        if frac <= 0.0 {
            return Some(low);
        }
        let high = self.sample(frame + 1).unwrap_or(low);
        Some([
            low[0] + (high[0] - low[0]) * frac,
            low[1] + (high[1] - low[1]) * frac,
        ])
    }

    pub(super) fn has(&self, start: i64) -> bool {
        self.chunks
            .binary_search_by_key(&start, |chunk| chunk.start)
            .is_ok()
    }

    pub(super) fn insert(&mut self, chunk: Chunk) {
        match self
            .chunks
            .binary_search_by_key(&chunk.start, |existing| existing.start)
        {
            Ok(index) => self.chunks[index] = chunk,
            Err(index) => self.chunks.insert(index, chunk),
        }
    }

    /// Drops chunks outside `[first_start, last_start_exclusive)`.
    pub(super) fn retain_range(&mut self, first_start: i64, last_start_exclusive: i64) {
        self.chunks
            .retain(|chunk| (first_start..last_start_exclusive).contains(&chunk.start));
    }
}

/// Mutex helper that recovers a poisoned guard; audio state stays usable after a panic.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// A tiny generation counter + condition variable used to wake a worker without polling.
pub(super) struct Wake {
    generation: Mutex<u64>,
    ready: Condvar,
}

impl Wake {
    pub(super) fn new() -> Self {
        Self {
            generation: Mutex::new(0),
            ready: Condvar::new(),
        }
    }

    pub(super) fn notify(&self) {
        let mut generation = lock(&self.generation);
        *generation = generation.wrapping_add(1);
        self.ready.notify_all();
    }

    pub(super) fn wait(&self, seen: &mut u64) {
        let mut generation = lock(&self.generation);
        if *generation == *seen {
            generation = self
                .ready
                .wait(generation)
                .unwrap_or_else(|error| error.into_inner());
        }
        *seen = *generation;
    }
}
