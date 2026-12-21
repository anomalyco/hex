//! Shared clock, monitor gains, and the allocation-free real-time render callback.
//!
//! Both tracks are rendered from one output-frame clock. The callback only performs atomic
//! loads, a single non-blocking `try_lock` on each track window, and reads from preallocated
//! chunk windows; all writes fill the destination buffer Rune passes to
//! [`AudioOutputSpec::on_render`](rune::AudioOutputSpec::on_render).

use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::track::TrackShared;
use super::window::lock;
use super::{DUAL_TRACK_GAIN, Level, Levels, OUTPUT_CHANNELS, OUTPUT_SAMPLE_RATE, Source};

/// Re-anchor playback when the movie player drifts further than this from the preview (25 ms).
pub(super) const SYNC_TOLERANCE_FRAMES: i64 = 1_200;

/// Atomically stored monitor level for one source, packed as percent | enabled << 8.
pub(super) struct LevelAtomics {
    slots: [AtomicU32; 3],
}

impl LevelAtomics {
    pub(super) fn new(levels: Levels) -> Self {
        Self {
            slots: [
                AtomicU32::new(encode(levels.microphone)),
                AtomicU32::new(encode(levels.system)),
                AtomicU32::new(encode(levels.mixed)),
            ],
        }
    }

    pub(super) fn set(&self, source: Source, level: Level) {
        self.slots[source.index()].store(encode(level), Ordering::Release);
    }

    pub(super) fn set_levels(&self, levels: Levels) {
        self.set(Source::Microphone, levels.microphone);
        self.set(Source::System, levels.system);
        self.set(Source::Mixed, levels.mixed);
    }

    pub(super) fn get(&self, source: Source) -> Level {
        decode(self.slots[source.index()].load(Ordering::Acquire))
    }

    pub(super) fn gain(&self, source: Source) -> f32 {
        self.get(source).gain()
    }
}

fn encode(level: Level) -> u32 {
    let percent = u32::from(level.percent.min(100));
    percent | (u32::from(level.enabled) << 8)
}

fn decode(value: u32) -> Level {
    Level {
        enabled: value & 0x100 != 0,
        percent: (value & 0xff).min(100) as u8,
    }
}

/// Unity headroom for a mix of `sources` separate tracks before mute: 0.72 each for two or more,
/// matching `Mux.swift` and the export mix; 1.0 for a single source.
pub(super) fn headroom(sources: usize) -> f32 {
    if sources > 1 { DUAL_TRACK_GAIN } else { 1.0 }
}

/// Whether a track contributes sound with the current monitor levels.
pub(super) fn is_audible(levels: &LevelAtomics, track: &StreamTrack) -> bool {
    levels.gain(track.source) > 0.0
}

/// Whether a playing preview should re-anchor to the movie player's reported position.
pub(super) fn should_reanchor(current: i64, requested: i64) -> bool {
    (i128::from(current) - i128::from(requested)).abs() > i128::from(SYNC_TOLERANCE_FRAMES)
}

/// Whether every audible stream is ready and healthy. Muted or zero-level tracks never gate
/// preview availability or playback; with no audible streams there is nothing to wait for.
pub(super) fn audible_ready(render: &RenderShared) -> bool {
    for track in &render.tracks {
        if !is_audible(&render.levels, track) {
            continue;
        }
        if !track.shared.ready.load(Ordering::Acquire)
            || track.shared.failed.load(Ordering::Acquire)
        {
            return false;
        }
    }
    true
}

/// Lock-free snapshot clock mapping Rune's accepted output frame index to movie frames at
/// 48 kHz. UI updates take the writer mutex; the real-time callback only ever `try_lock`s it
/// when re-anchoring on a discontinuity or rollback, so it never blocks.
pub(super) struct Clock {
    write_lock: Mutex<()>,
    sequence: AtomicU64,
    anchor_output_frame: AtomicU64,
    anchor_movie_frame: AtomicI64,
    speed_q32: AtomicU64,
}

impl Clock {
    pub(super) fn new(movie_frame: i64, speed: f32) -> Self {
        Self {
            write_lock: Mutex::new(()),
            sequence: AtomicU64::new(0),
            anchor_output_frame: AtomicU64::new(0),
            anchor_movie_frame: AtomicI64::new(movie_frame),
            speed_q32: AtomicU64::new(speed_to_q32(speed)),
        }
    }

    pub(super) fn store(&self, output_frame: u64, movie_frame: i64, speed_q32: u64) {
        let _guard = lock(&self.write_lock);
        self.write_fields(output_frame, movie_frame, speed_q32);
    }

    /// Re-anchors from the real-time callback only if no UI writer is active and the snapshot it
    /// rendered from is still current. Never blocks the callback.
    pub(super) fn try_reanchor(
        &self,
        expected: (u64, i64, u64),
        output_frame: u64,
        movie_frame: i64,
        speed_q32: u64,
    ) -> bool {
        let Ok(_guard) = self.write_lock.try_lock() else {
            return false;
        };
        if self.snapshot() != Some(expected) {
            return false;
        }
        self.write_fields(output_frame, movie_frame, speed_q32);
        true
    }

    fn write_fields(&self, output_frame: u64, movie_frame: i64, speed_q32: u64) {
        let previous = self.sequence.load(Ordering::Relaxed);
        self.sequence
            .store(previous.wrapping_add(1), Ordering::SeqCst);
        self.anchor_output_frame
            .store(output_frame, Ordering::Relaxed);
        self.anchor_movie_frame
            .store(movie_frame, Ordering::Relaxed);
        self.speed_q32.store(speed_q32, Ordering::Relaxed);
        self.sequence
            .store(previous.wrapping_add(2), Ordering::SeqCst);
    }

    /// Returns `(anchor_output_frame, anchor_movie_frame, speed_q32)` if no writer was mid-update.
    pub(super) fn snapshot(&self) -> Option<(u64, i64, u64)> {
        for _ in 0..8 {
            let first = self.sequence.load(Ordering::Acquire);
            if first & 1 != 0 {
                continue;
            }
            let anchor_output = self.anchor_output_frame.load(Ordering::Relaxed);
            let anchor_movie = self.anchor_movie_frame.load(Ordering::Relaxed);
            let speed_q32 = self.speed_q32.load(Ordering::Relaxed);
            std::sync::atomic::fence(Ordering::Acquire);
            if self.sequence.load(Ordering::Acquire) == first {
                return Some((anchor_output, anchor_movie, speed_q32));
            }
        }
        None
    }
}

pub(super) fn speed_to_q32(speed: f32) -> u64 {
    let clamped = if speed.is_finite() {
        speed.clamp(super::MIN_SPEED, super::MAX_SPEED)
    } else {
        1.0
    };
    (f64::from(clamped) * 4_294_967_296.0).round() as u64
}

pub(super) fn movie_frame_at(
    anchor_output: u64,
    anchor_movie: i64,
    speed_q32: u64,
    output_frame: u64,
) -> i64 {
    let delta = i128::from(output_frame) - i128::from(anchor_output);
    let position = (i128::from(anchor_movie) << 32) + delta * i128::from(speed_q32);
    (position >> 32) as i64
}

pub(super) fn frame_at_us(microseconds: u64) -> i64 {
    ((i128::from(microseconds) * i128::from(OUTPUT_SAMPLE_RATE) + 500_000) / 1_000_000) as i64
}

pub(super) fn duration_frames(microseconds: u64) -> i64 {
    ((i128::from(microseconds) * i128::from(OUTPUT_SAMPLE_RATE) + 999_999) / 1_000_000)
        .min(i128::from(i64::MAX)) as i64
}

/// One streaming source participating in the shared preview mix.
pub(super) struct StreamTrack {
    pub shared: Arc<TrackShared>,
    pub source: Source,
    pub gain_scale: f32,
}

/// State shared between the UI-side preview controls and the real-time render callback. It holds
/// no `AudioOutput` handle, so dropping the preview never creates a reference cycle through the
/// callback.
pub(super) struct RenderShared {
    pub clock: Clock,
    pub levels: LevelAtomics,
    pub tracks: Vec<StreamTrack>,
    pub duration_us: u64,
    pub duration_frames: i64,
    speed_bits: AtomicU32,
    last_rendered_end: AtomicU64,
}

impl RenderShared {
    pub(super) fn new(
        duration_us: u64,
        duration_frames: i64,
        levels: Levels,
        tracks: Vec<StreamTrack>,
    ) -> Self {
        Self {
            clock: Clock::new(0, 1.0),
            levels: LevelAtomics::new(levels),
            tracks,
            duration_us,
            duration_frames,
            speed_bits: AtomicU32::new(1.0_f32.to_bits()),
            last_rendered_end: AtomicU64::new(0),
        }
    }

    pub(super) fn speed(&self) -> f32 {
        f32::from_bits(self.speed_bits.load(Ordering::Acquire))
            .clamp(super::MIN_SPEED, super::MAX_SPEED)
    }

    pub(super) fn set_speed_bits(&self, speed: f32) {
        self.speed_bits.store(speed.to_bits(), Ordering::Release);
    }

    pub(super) fn speed_q32(&self) -> u64 {
        speed_to_q32(self.speed())
    }

    pub(super) fn focus_streams(&self, frame: i64) {
        for track in &self.tracks {
            track.shared.set_focus(frame);
        }
    }

    pub(super) fn notify_streams(&self) {
        for track in &self.tracks {
            track.shared.notify();
        }
    }

    pub(super) fn stop_streams(&self) {
        for track in &self.tracks {
            track.shared.stop();
        }
    }
}

/// The real-time callback body, split out so offline tests can exercise scheduling and mixing
/// without opening an audio device. No heap allocation, blocking lock, logging, or I/O occurs.
pub(super) fn render_into(
    render: &RenderShared,
    dst: &mut [f32],
    frame_index: u64,
    sample_rate: u32,
    channels: u16,
    discontinuity: bool,
) -> usize {
    let channels = usize::from(channels);
    if channels == 0 {
        return 0;
    }
    let frames = dst.len() / channels;
    if frames == 0 {
        return 0;
    }
    dst[..frames * channels].fill(0.0);
    if sample_rate != OUTPUT_SAMPLE_RATE || channels != usize::from(OUTPUT_CHANNELS) {
        return frames;
    }
    // Only audible tracks gate playback: loading/failed muted or zero-level tracks never stall
    // the preview. If an audible track is not ready or failed, stay silent so the movie player's
    // own audio remains the only sound until fallback.
    if !audible_ready(render) {
        return frames;
    }
    let Some((anchor_output, anchor_movie, speed_q32)) = render.clock.snapshot() else {
        return frames;
    };
    let delta = i128::from(frame_index) - i128::from(anchor_output);
    let position = (i128::from(anchor_movie) << 32) + delta * i128::from(speed_q32);
    let step = i128::from(speed_q32);
    let rolled_back = frame_index < render.last_rendered_end.load(Ordering::Acquire);
    if discontinuity || rolled_back {
        let movie = (position >> 32) as i64;
        let _ = render.clock.try_reanchor(
            (anchor_output, anchor_movie, speed_q32),
            frame_index,
            movie,
            speed_q32,
        );
    }
    for track in &render.tracks {
        let gain = track.gain_scale * render.levels.gain(track.source);
        if gain == 0.0 {
            continue;
        }
        let Ok(window) = track.shared.window.try_lock() else {
            continue;
        };
        let mut cursor = position;
        for frame in 0..frames {
            if let Some([left, right]) = window.sample_q32(cursor) {
                let base = frame * 2;
                dst[base] += left * gain;
                dst[base + 1] += right * gain;
            }
            cursor += step;
        }
    }
    for sample in &mut dst[..frames * 2] {
        if sample.is_finite() {
            *sample = sample.clamp(-1.0, 1.0);
        } else {
            *sample = 0.0;
        }
    }
    let end = position + (frames as i128) * step;
    render
        .last_rendered_end
        .store(frame_index.saturating_add(frames as u64), Ordering::Release);
    render.focus_streams((end >> 32) as i64);
    frames
}
