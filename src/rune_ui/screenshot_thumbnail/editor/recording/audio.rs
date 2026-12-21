//! Separate source audio playback and waveform peaks for the recording editor.
//!
//! Recordings keep their microphone and computer audio as separate files with signed offsets on
//! the movie's clock. [`RecordingAudio::new`] starts background decoding for each source:
//! peaks and bounded streaming are kept apart from the UI thread, and temporary WAVs made by the
//! cancellable `scrawl_capture::helper::preview_audio` decode (for system/mixed AAC or a movie's
//! audio) live only as long as their workers hold a [`Lease`].
//!
//! When separate microphone/system sources exist, one Rune [`AudioOutput`](rune::AudioOutput) is
//! opened in pull mode with [`AudioOutputSpec::on_render`](rune::AudioOutputSpec::on_render).
//! Both tracks are sampled through one shared output clock, in 48 kHz stereo, with no blocking or
//! heap allocation in the render callback. Dual-source preview applies the same 0.72 unity
//! headroom as `Mux.swift`; a mixed-only recording instead leaves the movie player unmuted and
//! uses its own gain directly.

use std::path::PathBuf;
use std::sync::Arc;

mod export;
mod mix;
mod output;
mod peaks;
mod recording;
mod stream;
#[cfg(test)]
mod tests;
mod track;
mod wav;
mod window;

pub(crate) use recording::RecordingAudio;

/// Headroom applied to both sources when two or more sources are summed, matching `Mux.swift`.
pub(crate) const DUAL_TRACK_GAIN: f32 = 0.72;
/// Slowest supported preview speed.
pub(crate) const MIN_SPEED: f32 = 0.25;
/// Fastest supported preview speed.
pub(crate) const MAX_SPEED: f32 = 2.0;
/// Sample rate of the preview output and its streaming PCM windows.
pub(crate) const OUTPUT_SAMPLE_RATE: u32 = 48_000;
/// Interleaved channel count of the preview output.
pub(crate) const OUTPUT_CHANNELS: u16 = 2;
/// Uniform peak buckets covering the whole movie duration.
pub(crate) const PEAK_BUCKETS: usize = 2048;

/// Lease guard matching `Clip::guard`: held for as long as any source file or temporary WAV is in
/// use by the audio workers.
pub(crate) type Lease = Arc<dyn Send + Sync>;

/// Which recording source a track is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    Microphone,
    System,
    /// A single already-mixed track; preview uses the movie player's gain directly.
    Mixed,
}

impl Source {
    fn index(self) -> usize {
        match self {
            Self::Microphone => 0,
            Self::System => 1,
            Self::Mixed => 2,
        }
    }
}

/// One audio source file on the movie's clock. Sample zero sits `offset_ms` after the movie's
/// start, or before it when negative.
#[derive(Clone, Debug)]
pub(crate) struct TrackSpec {
    pub source: Source,
    pub path: PathBuf,
    pub offset_ms: i64,
}

impl TrackSpec {
    pub(crate) fn new(source: Source, path: impl Into<PathBuf>, offset_ms: i64) -> Self {
        Self {
            source,
            path: path.into(),
            offset_ms,
        }
    }
}

/// A source's monitor level. `percent` is clamped to 0..=100; `enabled` is the mute switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Level {
    pub enabled: bool,
    pub percent: u8,
}

impl Level {
    pub(crate) const UNITY: Self = Self {
        enabled: true,
        percent: 100,
    };

    pub(crate) fn new(enabled: bool, percent: u8) -> Self {
        Self {
            enabled,
            percent: percent.min(100),
        }
    }

    /// Linear gain in 0..=1, zero when disabled.
    pub(crate) fn gain(self) -> f32 {
        if self.enabled {
            self.percent.min(100) as f32 / 100.0
        } else {
            0.0
        }
    }
}

/// Monitor levels for every source. Defaults are unity and enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Levels {
    pub microphone: Level,
    pub system: Level,
    pub mixed: Level,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            microphone: Level::UNITY,
            system: Level::UNITY,
            mixed: Level::UNITY,
        }
    }
}
