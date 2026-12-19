//! One background audio source: peaks and bounded streaming into a [`Window`].
//!
//! Workers never touch the UI thread. They hold their own clone of the lease guard, resolve
//! non-WAV inputs through the cancellable preview helper on a background thread, scan peaks,
//! and keep only a bounded chunk window around the current playhead.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use super::export::{self, ResolveError};
use super::peaks::scan_peaks;
use super::stream::decode_chunk;
use super::wav::WavCursor;
use super::window::{BEHIND_CHUNKS, CHUNK_FRAMES, MAX_CHUNKS, Wake, Window, lock};
use super::{Lease, OUTPUT_SAMPLE_RATE, Source};

pub(super) struct TrackShared {
    pub(super) source: Source,
    pub(super) offset_ms: i64,
    pub(super) duration_us: u64,
    pub(super) window: Mutex<Window>,
    /// Movie frame at 48 kHz where the next decoded chunks should be centered.
    pub(super) focus: AtomicI64,
    pub(super) peaks: Mutex<Option<Arc<[f32]>>>,
    pub(super) ready: AtomicBool,
    /// Playback stream failed; peaks failures do not set this.
    pub(super) failed: AtomicBool,
    pub(super) playback_error: Mutex<Option<String>>,
    pub(super) peaks_error: Mutex<Option<String>>,
    pub(super) stop: AtomicBool,
    pub(super) wake: Wake,
}

impl TrackShared {
    pub(super) fn new(source: Source, offset_ms: i64, duration_us: u64) -> Self {
        Self {
            source,
            offset_ms,
            duration_us,
            window: Mutex::new(Window::new()),
            focus: AtomicI64::new(0),
            peaks: Mutex::new(None),
            ready: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            playback_error: Mutex::new(None),
            peaks_error: Mutex::new(None),
            stop: AtomicBool::new(false),
            wake: Wake::new(),
        }
    }

    pub(super) fn set_focus(&self, frame: i64) {
        self.focus.store(frame, Ordering::Release);
    }

    pub(super) fn notify(&self) {
        self.wake.notify();
    }

    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.wake.notify();
    }

    pub(super) fn fail_playback(&self, message: String) {
        set_first(&self.playback_error, message);
        self.failed.store(true, Ordering::Release);
    }

    pub(super) fn fail_peaks(&self, message: String) {
        set_first(&self.peaks_error, message);
    }

    pub(super) fn publish_peaks(&self, peaks: Vec<f32>) {
        *lock(&self.peaks) = Some(Arc::from(peaks.into_boxed_slice()));
    }

    pub(super) fn peaks(&self) -> Option<Arc<[f32]>> {
        lock(&self.peaks).clone()
    }

    pub(super) fn playback_error(&self) -> Option<String> {
        lock(&self.playback_error).clone()
    }

    pub(super) fn peaks_error(&self) -> Option<String> {
        lock(&self.peaks_error).clone()
    }
}

fn set_first(slot: &Mutex<Option<String>>, message: String) {
    let mut slot = lock(slot);
    if slot.is_none() {
        *slot = Some(message);
    }
}

/// Background handle for one source. Dropping it asks its workers to stop without blocking the
/// caller; workers release their lease guard and temporary files when they exit.
pub(crate) struct TrackAudio {
    shared: Arc<TrackShared>,
    guard: Option<Lease>,
}

impl TrackAudio {
    /// Starts background decoding/peak extraction for one source. `path` may be a WAV (read with
    /// hound directly) or another media file (exported to a private temporary WAV with the
    /// cancellable preview helper). `guard`, when present, owns the source lease and is held
    /// until all workers for this source have finished.
    pub(super) fn load(
        source: Source,
        path: impl Into<PathBuf>,
        offset_ms: i64,
        movie_duration_us: u64,
        guard: Option<Lease>,
    ) -> Self {
        let shared = Arc::new(TrackShared::new(source, offset_ms, movie_duration_us));
        let worker_shared = shared.clone();
        let worker_guard = guard.clone();
        let path = path.into();
        let streaming = source != Source::Mixed;
        let spawned = std::thread::Builder::new()
            .name("hex-recording-audio".into())
            .spawn(move || {
                run_worker(worker_shared, path, streaming, worker_guard);
            });
        if let Err(error) = spawned {
            let message = format!("could not start audio decoding: {error}");
            if streaming {
                shared.fail_playback(message);
            } else {
                shared.fail_peaks(message);
            }
            shared.stop.store(true, Ordering::Release);
        }
        Self { shared, guard }
    }

    pub(super) fn source(&self) -> Source {
        self.shared.source
    }

    /// Uniform peaks over the whole movie duration once background scanning finishes.
    pub(crate) fn peaks(&self) -> Option<Arc<[f32]>> {
        self.shared.peaks()
    }

    /// Playback stream failure (not a peak-extraction failure).
    pub(super) fn playback_error(&self) -> Option<String> {
        self.shared.playback_error()
    }

    /// Peak-extraction failure only (playback may still be healthy).
    pub(super) fn peaks_error(&self) -> Option<String> {
        self.shared.peaks_error()
    }

    /// Any source error, playback first. Kept for callers that only need to stop waiting for a
    /// source; [`playback_error`](Self::playback_error) and [`peaks_error`](Self::peaks_error)
    /// distinguish the two.
    pub(crate) fn error(&self) -> Option<String> {
        self.playback_error().or_else(|| self.peaks_error())
    }

    pub(super) fn shared(&self) -> &Arc<TrackShared> {
        &self.shared
    }

    pub(super) fn stop(&self) {
        self.shared.stop();
    }
}

impl Drop for TrackAudio {
    fn drop(&mut self) {
        self.shared.stop();
        let _ = &self.guard;
    }
}

fn run_worker(shared: Arc<TrackShared>, path: PathBuf, streaming: bool, lease: Option<Lease>) {
    let resolved = match export::resolve(&path, &shared.stop) {
        Ok(resolved) => resolved,
        Err(ResolveError::Stopped) => return,
        Err(ResolveError::Failed(error)) => {
            if streaming {
                shared.fail_playback(error);
            } else {
                shared.fail_peaks(error);
            }
            return;
        }
    };
    if shared.stop.load(Ordering::Acquire) {
        return;
    }
    if !streaming {
        match scan_peaks(
            resolved.path(),
            shared.offset_ms,
            shared.duration_us,
            &shared.stop,
        ) {
            Ok(peaks) => shared.publish_peaks(peaks),
            Err(error) => {
                if !shared.stop.load(Ordering::Acquire) {
                    shared.fail_peaks(error);
                }
            }
        }
        return;
    }
    let cursor = match WavCursor::open(resolved.path()) {
        Ok(cursor) => cursor,
        Err(error) => {
            shared.fail_playback(error);
            return;
        }
    };
    if shared.stop.load(Ordering::Acquire) {
        return;
    }
    let peaks_shared = shared.clone();
    let peaks_resolved = resolved.clone();
    let peaks_lease = lease.clone();
    let peaks_spawn = std::thread::Builder::new()
        .name("hex-recording-peaks".into())
        .spawn(move || {
            let _lease = peaks_lease;
            if peaks_shared.stop.load(Ordering::Acquire) {
                return;
            }
            match scan_peaks(
                peaks_resolved.path(),
                peaks_shared.offset_ms,
                peaks_shared.duration_us,
                &peaks_shared.stop,
            ) {
                Ok(peaks) => peaks_shared.publish_peaks(peaks),
                Err(error) => {
                    if !peaks_shared.stop.load(Ordering::Acquire) {
                        peaks_shared.fail_peaks(error);
                    }
                }
            }
        });
    if peaks_spawn.is_err() {
        shared.fail_peaks("could not start audio peak decoding".into());
    }
    stream_loop(&shared, cursor);
}

fn stream_loop(shared: &Arc<TrackShared>, mut cursor: WavCursor) {
    let info = cursor.info();
    let duration_frames =
        (u128::from(shared.duration_us) * u128::from(OUTPUT_SAMPLE_RATE)).div_ceil(1_000_000);
    let total_chunks = duration_frames
        .div_ceil(CHUNK_FRAMES as u128)
        .min(i64::MAX as u128) as i64;
    if total_chunks == 0 {
        shared.ready.store(true, Ordering::Release);
    }
    let mut seen_generation = 0_u64;
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        if total_chunks > 0 {
            let focus = shared.focus.load(Ordering::Acquire);
            let focus_chunk = focus
                .div_euclid(CHUNK_FRAMES as i64)
                .clamp(0, total_chunks - 1);
            let first = (focus_chunk - BEHIND_CHUNKS as i64).max(0);
            let last = (first + MAX_CHUNKS as i64).min(total_chunks);
            let first_start = first * CHUNK_FRAMES as i64;
            let last_start = last * CHUNK_FRAMES as i64;
            let missing = {
                let mut window = lock(&shared.window);
                window.retain_range(first_start, last_start);
                let mut missing = None;
                for index in first..last {
                    let start = index * CHUNK_FRAMES as i64;
                    if !window.has(start) {
                        missing = Some(index);
                        break;
                    }
                }
                missing
            };
            if let Some(index) = missing {
                let chunk = match decode_chunk(&mut cursor, info, index, shared.offset_ms) {
                    Ok(chunk) => chunk,
                    Err(error) => {
                        if !shared.stop.load(Ordering::Acquire) {
                            shared.fail_playback(error);
                        }
                        return;
                    }
                };
                if shared.stop.load(Ordering::Acquire) {
                    return;
                }
                lock(&shared.window).insert(chunk);
                shared.ready.store(true, Ordering::Release);
                continue;
            }
            if !shared.ready.load(Ordering::Acquire) {
                shared.ready.store(true, Ordering::Release);
            }
        }
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        shared.wake.wait(&mut seen_generation);
    }
}
