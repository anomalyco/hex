//! Accurate, bounded, non-blocking frame decoding for the recording editor.
//!
//! Hover previews, visible filmstrip cells, and the seven-cell Precision row
//! all decode through Rune's exact still extractor (`ThumbnailPrecision::Exact`)
//! on its shared worker pool. There is no helper subprocess and no blocking
//! wait on the UI thread: requests start workers, `poll` copies only settled
//! thumbnails into a bounded cache, and stale requests are cancelled and
//! dropped before their results can land. Every time in this module is
//! microseconds on the movie's clock (`u64`).
//!
//! Precision neighbors use the decoded center's actual presentation timestamp
//! to place their requests and select distinct actual frames, so sparse or
//! duplicate frames (common in VFR) do not collapse the row.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

mod cache;
mod plan;
mod precision;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rune::{ImageCache, Thumbnail, ThumbnailPrecision, Thumbnails, Waker};

use self::cache::{Cache, Key};
use self::precision::PrecisionState;
use super::super::Shot;

/// Longest side decoded for on-demand hover previews.
const HOVER_PX: u32 = 640;
/// Longest side decoded for visible filmstrip cells.
const STRIP_PX: u32 = 320;
/// Longest side decoded for Precision neighbor cells.
const PRECISION_PX: u32 = 320;
/// Nominal frame duration used when the movie probe has no frame rate.
const DEFAULT_FRAME_US: u64 = 33_333;
/// Bounded cache: maximum cached stills.
const CACHE_ENTRIES: usize = 72;
/// Bounded cache: estimated backing bytes across decoded RGBA and mip data.
const CACHE_BYTES: usize = 64 * 1024 * 1024;

/// One decoded or planned frame slot, shaped for `timeline::Frame`.
#[derive(Clone, Copy)]
pub(crate) struct FrameView<'a> {
    /// Actual presentation timestamp once decoded, else the planned request time.
    pub at_us: u64,
    /// Decoded still, once both the thumbnail and its image are ready.
    pub shot: Option<&'a Shot>,
}

struct CachedFrame {
    actual_us: u64,
    shot: Shot,
}

struct ActiveBatch {
    px: u32,
    thumbnails: Thumbnails,
    keys: Vec<u64>,
    seen: Vec<bool>,
}

struct Completion {
    requested_us: u64,
    result: Result<u64, String>,
}

#[derive(Default)]
struct StripState {
    keys: Vec<u64>,
    failed: HashSet<u64>,
    batch: Option<ActiveBatch>,
}

#[derive(Default)]
struct HoverState {
    requested_us: Option<u64>,
    failed_us: Option<u64>,
    batch: Option<ActiveBatch>,
}

/// On-demand exact frame decoder for one movie: hover, visible strip, and
/// seven-cell Precision row, all bounded by a small LRU cache and one active
/// worker request per kind.
pub(crate) struct Frames {
    movie: PathBuf,
    duration_us: u64,
    frame_us: u64,
    cache: Cache<CachedFrame>,
    images: ImageCache,
    waker: Waker,
    strip: StripState,
    hover: HoverState,
    precision: Option<PrecisionState>,
    /// Cached stills whose Rune image is still building mips off-thread.
    pending_images: HashSet<Key>,
    /// Kept alive until after the decoder and its batches are dropped.
    _guard: Option<Arc<dyn Send + Sync>>,
}

impl Frames {
    /// Creates a decoder for `movie`, keeping the opaque `guard` alive.
    ///
    /// `duration_us` and `frame_us` are microseconds on the movie's clock;
    /// `frame_us == 0` uses [`DEFAULT_FRAME_US`]. `waker` is called from
    /// worker threads when frames or their images land.
    pub(crate) fn new(
        movie: PathBuf,
        guard: Option<Arc<dyn Send + Sync>>,
        duration_us: u64,
        frame_us: u64,
        waker: Waker,
    ) -> Self {
        let images = ImageCache::new(waker.clone());
        Self {
            movie,
            duration_us,
            frame_us: if frame_us == 0 {
                DEFAULT_FRAME_US
            } else {
                frame_us
            },
            cache: Cache::new(CACHE_ENTRIES, CACHE_BYTES),
            images,
            waker,
            strip: StripState::default(),
            hover: HoverState::default(),
            precision: None,
            pending_images: HashSet::new(),
            _guard: guard,
        }
    }

    pub(crate) fn movie(&self) -> &Path {
        &self.movie
    }

    pub(crate) fn duration_us(&self) -> u64 {
        self.duration_us
    }

    /// Nominal frame duration in microseconds (never zero).
    pub(crate) fn frame_us(&self) -> u64 {
        self.frame_us
    }

    /// Requests exact thumbnails for the visible filmstrip cell times.
    ///
    /// Times are clamped, sorted, deduplicated, and bounded to
    /// `plan::MAX_STRIP_TIMES`. A changed visible set cancels the previous
    /// strip batch; calling again with the same set is a no-op.
    pub(crate) fn request_strip(&mut self, times_us: &[u64]) {
        let keys = plan::bounded_strip_times(times_us, self.duration_us, plan::MAX_STRIP_TIMES);
        if keys == self.strip.keys {
            let missing = self
                .strip
                .keys
                .iter()
                .any(|&requested_us| self.strip_needed(requested_us));
            if self.strip.batch.is_none() && missing {
                self.start_strip_batch();
            }
            self.touch_active();
            return;
        }
        cancel_batch(self.strip.batch.take());
        self.strip
            .failed
            .retain(|requested_us| keys.binary_search(requested_us).is_ok());
        self.strip.keys = keys;
        self.start_strip_batch();
        self.touch_active();
    }

    fn strip_needed(&self, requested_us: u64) -> bool {
        !self.cache.contains(Key::new(STRIP_PX, requested_us))
            && !self.strip.failed.contains(&requested_us)
    }

    fn start_strip_batch(&mut self) {
        let keys: Vec<u64> = self
            .strip
            .keys
            .iter()
            .copied()
            .filter(|&requested_us| self.strip_needed(requested_us))
            .collect();
        if keys.is_empty() {
            return;
        }
        cancel_batch(self.strip.batch.take());
        self.strip.batch = make_batch(&self.movie, &self.waker, STRIP_PX, keys);
    }

    /// Requests one exact hover frame at `at_us`, or cancels hover with `None`.
    /// Moving the pointer cancels the previous stale hover batch before it can
    /// land.
    pub(crate) fn request_hover(&mut self, at_us: Option<u64>) {
        let Some(requested_us) = at_us else {
            cancel_batch(self.hover.batch.take());
            self.hover.requested_us = None;
            self.hover.failed_us = None;
            return;
        };
        let requested_us = plan::clamp_us(requested_us, self.duration_us);
        if self.hover.requested_us == Some(requested_us) {
            let settled = self.cache.contains(Key::new(HOVER_PX, requested_us))
                || self.hover.failed_us == Some(requested_us)
                || self.hover.batch.is_some();
            if settled {
                self.touch_active();
                return;
            }
        }
        cancel_batch(self.hover.batch.take());
        self.hover.requested_us = Some(requested_us);
        self.hover.failed_us = None;
        if !self.cache.contains(Key::new(HOVER_PX, requested_us)) {
            self.hover.batch = make_batch(&self.movie, &self.waker, HOVER_PX, vec![requested_us]);
        }
        self.touch_active();
    }

    /// Cancels all in-flight requests and clears their requested slots.
    /// Decoded frames remain in the bounded cache until evicted.
    fn cancel(&mut self) {
        self.strip.keys.clear();
        self.strip.failed.clear();
        cancel_batch(self.strip.batch.take());
        self.hover.requested_us = None;
        self.hover.failed_us = None;
        cancel_batch(self.hover.batch.take());
        self.cancel_precision();
        self.pending_images.clear();
    }

    /// Processes settled worker results without blocking. Returns whether any
    /// displayed frame or pending-image state changed.
    pub(crate) fn poll(&mut self) -> bool {
        let mut moved = self.poll_pending_images();
        moved |= self.poll_strip();
        moved |= self.poll_hover();
        moved |= self.poll_precision();
        self.touch_active();
        moved
    }

    fn poll_pending_images(&mut self) -> bool {
        let Self {
            cache,
            pending_images,
            ..
        } = self;
        let mut moved = false;
        pending_images.retain(|&key| match cache.lookup(key) {
            None => false,
            Some(frame) => {
                let ready = frame.shot.image.is_ready() || frame.shot.image.error().is_some();
                if ready {
                    moved = true;
                }
                !ready
            }
        });
        moved
    }

    fn poll_strip(&mut self) -> bool {
        let Self {
            strip,
            cache,
            pending_images,
            images,
            ..
        } = self;
        let Some(batch) = strip.batch.as_mut() else {
            return false;
        };
        let (completions, finished) = poll_batch(batch, cache, pending_images, images);
        let changed = !completions.is_empty();
        for completion in completions {
            if let Err(error) = completion.result {
                strip.failed.insert(completion.requested_us);
                tracing::debug!(
                    requested_us = completion.requested_us,
                    %error,
                    "could not decode a recording strip frame"
                );
            }
        }
        if finished {
            strip.batch = None;
        }
        changed
    }

    fn poll_hover(&mut self) -> bool {
        let Self {
            hover,
            cache,
            pending_images,
            images,
            ..
        } = self;
        let Some(batch) = hover.batch.as_mut() else {
            return false;
        };
        let (completions, finished) = poll_batch(batch, cache, pending_images, images);
        let changed = !completions.is_empty();
        for completion in &completions {
            if completion.result.is_err() && hover.requested_us == Some(completion.requested_us) {
                hover.failed_us = Some(completion.requested_us);
            }
        }
        if finished {
            hover.batch = None;
        }
        changed
    }

    fn touch_active(&mut self) {
        let Self {
            cache,
            strip,
            hover,
            precision,
            ..
        } = self;
        if let Some(requested_us) = hover.requested_us {
            cache.touch(Key::new(HOVER_PX, requested_us));
        }
        if let Some(state) = precision {
            state.touch(cache);
        }
        for &requested_us in &strip.keys {
            cache.touch(Key::new(STRIP_PX, requested_us));
        }
    }

    /// The decoded current hover still, once ready.
    pub(crate) fn hover_shot(&self) -> Option<&Shot> {
        let requested_us = self.hover.requested_us?;
        let cached = self.cache.lookup(Key::new(HOVER_PX, requested_us))?;
        visible_shot(cached)
    }

    /// A ready cached still matching `at_us` as either its requested time or
    /// its actual presentation timestamp, preferring the sharper decode.
    pub(crate) fn shot_at(&self, at_us: u64) -> Option<&Shot> {
        let mut best: Option<(&CachedFrame, (u8, u32))> = None;
        for (key, frame) in self.cache.iter() {
            if !frame.shot.image.is_ready() {
                continue;
            }
            let match_rank = if key.requested_us == at_us {
                2
            } else if frame.actual_us == at_us {
                1
            } else {
                continue;
            };
            let score = (match_rank, key.px);
            match best {
                Some((_, top)) if top >= score => {}
                _ => best = Some((frame, score)),
            }
        }
        best.map(|(frame, _)| &frame.shot)
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn make_batch(movie: &Path, waker: &Waker, px: u32, keys: Vec<u64>) -> Option<ActiveBatch> {
    if keys.is_empty() {
        return None;
    }
    let times: Vec<f64> = keys
        .iter()
        .map(|&requested_us| requested_us as f64 / 1_000_000.0)
        .collect();
    let thumbnails = Thumbnails::request(movie.to_path_buf())
        .times(times)
        .max_size(px)
        .precision(ThumbnailPrecision::Exact)
        .waker(waker.clone())
        .start();
    let seen = vec![false; keys.len()];
    Some(ActiveBatch {
        px,
        thumbnails,
        keys,
        seen,
    })
}

fn cancel_batch(batch: Option<ActiveBatch>) {
    if let Some(batch) = batch {
        batch.thumbnails.cancel();
    }
}

fn visible_shot(frame: &CachedFrame) -> Option<&Shot> {
    frame.shot.image.is_ready().then_some(&frame.shot)
}

pub(super) fn seconds_to_us(seconds: f64) -> Option<u64> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let micros = (seconds * 1_000_000.0).round();
    if !micros.is_finite() || micros < 0.0 {
        return None;
    }
    if micros >= u64::MAX as f64 {
        Some(u64::MAX)
    } else {
        Some(micros as u64)
    }
}

fn actual_or_requested(frame: &Thumbnail, requested_us: u64) -> u64 {
    frame
        .actual_time()
        .and_then(seconds_to_us)
        .unwrap_or(requested_us)
}

enum SlotOutcome {
    Pending,
    Cancelled,
    Ready {
        actual_us: u64,
        rgba: Option<(u32, u32, Vec<u8>)>,
    },
    Failed(String),
}

fn poll_batch(
    batch: &mut ActiveBatch,
    cache: &mut Cache<CachedFrame>,
    pending_images: &mut HashSet<Key>,
    images: &ImageCache,
) -> (Vec<Completion>, bool) {
    let mut completions = Vec::new();
    for index in 0..batch.keys.len() {
        if batch.seen[index] {
            continue;
        }
        let requested_us = batch.keys[index];
        let outcome = match batch.thumbnails.frame(index) {
            None => SlotOutcome::Pending,
            Some(frame) if frame.is_ready() => SlotOutcome::Ready {
                actual_us: actual_or_requested(frame, requested_us),
                rgba: frame.pixels().to_rgba(),
            },
            Some(frame) => match frame.error() {
                Some("cancelled") => SlotOutcome::Cancelled,
                Some(error) => SlotOutcome::Failed(error.to_owned()),
                None => SlotOutcome::Pending,
            },
        };
        match outcome {
            SlotOutcome::Pending => {}
            SlotOutcome::Cancelled => {
                batch.seen[index] = true;
            }
            SlotOutcome::Ready { actual_us, rgba } => {
                batch.seen[index] = true;
                let key = Key::new(batch.px, requested_us);
                let result = match rgba {
                    Some((width, height, bytes))
                        if width > 0
                            && height > 0
                            && bytes.len()
                                == (width as usize)
                                    .saturating_mul(height as usize)
                                    .saturating_mul(4) =>
                    {
                        let rgba = Arc::new(bytes);
                        let image = images.rgba(width, height, (*rgba).clone());
                        let needs_image = !image.is_ready() && image.error().is_none();
                        let estimate = rgba.len().saturating_mul(3);
                        let shot = Shot {
                            image,
                            rgba,
                            size: [width, height],
                            scale: 1.0,
                        };
                        cache.insert(key, CachedFrame { actual_us, shot }, estimate);
                        if needs_image {
                            pending_images.insert(key);
                        } else {
                            pending_images.remove(&key);
                        }
                        Ok(actual_us)
                    }
                    _ => Err("invalid recording frame".to_owned()),
                };
                completions.push(Completion {
                    requested_us,
                    result,
                });
            }
            SlotOutcome::Failed(error) => {
                batch.seen[index] = true;
                completions.push(Completion {
                    requested_us,
                    result: Err(error),
                });
            }
        }
    }
    let finished = batch.seen.iter().all(|seen| *seen) || batch.thumbnails.is_done();
    (completions, finished)
}
