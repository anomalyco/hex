//! Pure editing state for a Screenshots recording.
//!
//! This module owns the values the timeline, transport, mixer, filename
//! field and export dialog share. It never opens media, decodes frames,
//! drives a player or touches the filesystem; callers render it and hand
//! [`EditState::output_snapshot`] to the export pipeline.
use std::hash::{Hash, Hasher};

pub(crate) use super::visibility::{Layers, Visibility};

/// The shortest span a trim keeps, unless the whole clip is shorter.
pub(crate) const MIN_TRIM_SPAN_US: u64 = 100_000;
/// Frame rate used when a clip has no presentation timestamps.
pub(crate) const DEFAULT_NOMINAL_FPS: u32 = 60;
/// Zoom bounds for the timeline, in display multiples.
pub(crate) const MIN_ZOOM: f32 = 1.0;
pub(crate) const MAX_ZOOM: f32 = 8.0;
/// Default unity gain for every available recording lane, on the 0..=100 scale.
/// Dual-source headroom (0.72) belongs to preview/export muxing, not this state.
pub(crate) const MIC_UNITY_GAIN: u8 = 100;
pub(crate) const SYSTEM_UNITY_GAIN: u8 = 100;
pub(crate) const MAX_GAIN: u8 = 100;
/// The fallback and character cap for editable recording filenames.
pub(crate) const DEFAULT_FILE_STEM: &str = "Hex Recording";
pub(crate) const MAX_FILE_STEM_CHARS: usize = 100;
pub(crate) const OUTPUT_EXTENSION: &str = "mp4";

/// Which recording audio sources are present or active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AudioSource {
    Mic,
    System,
    Mixed,
}

impl AudioSource {
    pub(crate) const fn from_lanes(mic: bool, system: bool) -> Option<Self> {
        match (mic, system) {
            (true, true) => Some(Self::Mixed),
            (true, false) => Some(Self::Mic),
            (false, true) => Some(Self::System),
            (false, false) => None,
        }
    }
}

/// One available source lane. `AudioLane::source` is never
/// [`AudioSource::Mixed`]; that variant describes the whole recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AudioLane {
    pub(crate) source: AudioSource,
    pub(crate) enabled: bool,
    /// Current gain on the 0..=100 scale.
    pub(crate) gain: u8,
    /// The lane's starting/unity gain, restored by reset.
    pub(crate) original_gain: u8,
}

impl AudioLane {
    fn new(source: AudioSource, unity_gain: u8) -> Self {
        let gain = unity_gain.min(MAX_GAIN);
        Self {
            source,
            enabled: true,
            gain,
            original_gain: gain,
        }
    }

    /// What this lane contributes to the mix: zero when disabled.
    pub(crate) const fn effective_gain(self) -> u8 {
        if self.enabled { self.gain } else { 0 }
    }
}

/// Playback rates offered by the transport's speed button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum PlaybackSpeed {
    Quarter,
    Half,
    #[default]
    Normal,
    OneAndHalf,
    Double,
}

impl PlaybackSpeed {
    pub(crate) const fn factor(self) -> f64 {
        match self {
            Self::Quarter => 0.25,
            Self::Half => 0.5,
            Self::Normal => 1.0,
            Self::OneAndHalf => 1.5,
            Self::Double => 2.0,
        }
    }

    /// The prototype's cycle: 1× → 1.5× → 2× → 0.25× → 0.5× → 1×.
    pub(crate) const fn cycled(self) -> Self {
        match self {
            Self::Normal => Self::OneAndHalf,
            Self::OneAndHalf => Self::Double,
            Self::Double => Self::Quarter,
            Self::Quarter => Self::Half,
            Self::Half => Self::Normal,
        }
    }
}

/// Export picture sizes from the v15 export sheet. `long_edge` returns the
/// cap in pixels, mirroring [`crate::app_settings::ExportSize::long_edge`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum ExportSize {
    #[default]
    Original,
    P720,
    P640,
    P480,
}

impl ExportSize {
    pub(crate) const ALL: [Self; 4] = [Self::Original, Self::P720, Self::P640, Self::P480];

    pub(crate) const fn long_edge(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P720 => Some(720),
            Self::P640 => Some(640),
            Self::P480 => Some(480),
        }
    }
}

/// Export encoder quality, in the v15 sheet's low-to-maximum order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum ExportQuality {
    Low,
    Medium,
    Good,
    #[default]
    High,
    Maximum,
}

impl ExportQuality {
    pub(crate) const fn index(self) -> u8 {
        match self {
            Self::Low => 0,
            Self::Medium => 1,
            Self::Good => 2,
            Self::High => 3,
            Self::Maximum => 4,
        }
    }
}

/// An immutable, owned snapshot of everything that changes the exported
/// movie. Playhead time, playback speed, loop, precision mode and timeline
/// zoom are preview-only and excluded from equality and hashing, so two
/// snapshots are equal exactly when they describe the same output.
#[derive(Clone, Debug)]
pub(crate) struct OutputSnapshot {
    visibility: Visibility,
    file_stem: String,
    trim_start_us: u64,
    trim_end_us: u64,
    /// Effective (enabled) gain, zero when disabled or unavailable.
    mic_gain: u8,
    system_gain: u8,
    export_size: ExportSize,
    export_quality: ExportQuality,
}

impl PartialEq for OutputSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.file_stem() == other.file_stem()
            && self.visibility() == other.visibility()
            && self.trim() == other.trim()
            && self.mic_gain() == other.mic_gain()
            && self.system_gain() == other.system_gain()
            && self.export_size() == other.export_size()
            && self.export_quality() == other.export_quality()
    }
}
impl Eq for OutputSnapshot {}
impl Hash for OutputSnapshot {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.file_stem.hash(state);
        self.visibility.hash(state);
        self.trim_start_us.hash(state);
        self.trim_end_us.hash(state);
        self.mic_gain.hash(state);
        self.system_gain.hash(state);
        self.export_size.hash(state);
        self.export_quality.hash(state);
    }
}

impl OutputSnapshot {
    pub(crate) fn visibility(&self) -> Visibility {
        self.visibility
    }
    pub(crate) fn file_stem(&self) -> &str {
        &self.file_stem
    }
    #[cfg(test)]
    pub(crate) fn file_name(&self) -> String {
        format!("{}.{}", self.file_stem, OUTPUT_EXTENSION)
    }
    pub(crate) fn trim(&self) -> [u64; 2] {
        [self.trim_start_us, self.trim_end_us]
    }
    #[cfg(test)]
    pub(crate) fn kept_duration_us(&self) -> u64 {
        self.trim_end_us.saturating_sub(self.trim_start_us)
    }
    pub(crate) fn mic_gain(&self) -> u8 {
        self.mic_gain
    }
    pub(crate) fn system_gain(&self) -> u8 {
        self.system_gain
    }
    #[cfg(test)]
    pub(crate) fn audio_source(&self) -> Option<AudioSource> {
        AudioSource::from_lanes(self.mic_gain > 0, self.system_gain > 0)
    }
    pub(crate) fn export_size(&self) -> ExportSize {
        self.export_size
    }
    pub(crate) fn export_quality(&self) -> ExportQuality {
        self.export_quality
    }
}
#[derive(Clone, Debug)]
enum FrameClock {
    /// Presentation timestamps of each frame's start, sorted and inside the clip.
    Timestamps(Vec<u64>),
    /// No usable timestamps: derive frame boundaries from the nominal rate.
    Nominal { fps: u32 },
}

impl FrameClock {
    fn new(duration_us: u64, timestamps: Vec<u64>, nominal_fps: u32) -> Self {
        let mut timestamps: Vec<u64> = timestamps
            .into_iter()
            .filter(|&time| time < duration_us)
            .collect();
        timestamps.sort_unstable();
        timestamps.dedup();
        if timestamps.is_empty() {
            Self::Nominal {
                fps: if nominal_fps == 0 {
                    DEFAULT_NOMINAL_FPS
                } else {
                    nominal_fps
                },
            }
        } else {
            Self::Timestamps(timestamps)
        }
    }

    fn frame_count(&self, duration_us: u64) -> usize {
        match self {
            Self::Timestamps(times) => times.len(),
            Self::Nominal { fps } => {
                // The number of frame starts strictly before `duration_us`:
                // floor((duration_us - 1) * fps / 1_000_000) + 1.
                let last_start = u128::from(duration_us.saturating_sub(1));
                let count = last_start * u128::from(*fps) / 1_000_000 + 1;
                usize::try_from(count).unwrap_or(usize::MAX).max(1)
            }
        }
    }

    fn frame_start_us(&self, index: usize, duration_us: u64) -> u64 {
        match self {
            Self::Timestamps(times) => times[index.min(times.len() - 1)],
            Self::Nominal { fps } => {
                let count = self.frame_count(duration_us);
                let index = index.min(count - 1) as u128;
                let start = (index * 1_000_000).div_ceil(u128::from(*fps));
                u64::try_from(start)
                    .unwrap_or(duration_us)
                    .min(duration_us.saturating_sub(1))
            }
        }
    }

    fn frame_at_us(&self, time_us: u64, duration_us: u64) -> usize {
        let time = time_us.min(duration_us.saturating_sub(1));
        let count = self.frame_count(duration_us);
        match self {
            Self::Timestamps(times) => times
                .partition_point(|&start| start <= time)
                .saturating_sub(1)
                .min(count - 1),
            Self::Nominal { .. } => {
                let mut low = 0usize;
                let mut high = count;
                while low < high {
                    let mid = low + (high - low) / 2;
                    if self.frame_start_us(mid, duration_us) <= time {
                        low = mid + 1;
                    } else {
                        high = mid;
                    }
                }
                low.saturating_sub(1).min(count - 1)
            }
        }
    }
    fn frame_span_us(&self, index: usize, duration_us: u64) -> [u64; 2] {
        let count = self.frame_count(duration_us);
        let index = index.min(count - 1);
        let start = self.frame_start_us(index, duration_us);
        let end = if index + 1 < count {
            self.frame_start_us(index + 1, duration_us)
        } else {
            duration_us
        };
        [start, end]
    }
}
/// The complete, pure edit state of one open recording.
#[derive(Clone, Debug)]
pub(crate) struct EditState {
    pub(crate) layers: Layers,
    original_stem: String,
    file_stem: String,
    duration_us: u64,
    frames: FrameClock,
    /// Playhead on the clip's clock, clamped to the kept span's inclusive ends.
    time_us: u64,
    /// Kept span as half-open `[trim_start_us, trim_end_us)`.
    trim_start_us: u64,
    trim_end_us: u64,
    speed: PlaybackSpeed,
    looping: bool,
    precision: bool,
    zoom: f32,
    mic: Option<AudioLane>,
    system: Option<AudioLane>,
    export_size: ExportSize,
    export_quality: ExportQuality,
}

impl EditState {
    /// Build state for a clip. `frame_timestamps_us` are frame-start
    /// presentation timestamps on the clip clock; invalid/out-of-range
    /// values are discarded, and an empty result falls back to
    /// `nominal_fps` (or [`DEFAULT_NOMINAL_FPS`] when zero). `audio` names
    /// which source lanes the recording actually has.
    pub(crate) fn new(
        original_stem: impl Into<String>,
        duration_us: u64,
        frame_timestamps_us: Vec<u64>,
        nominal_fps: u32,
        audio: Option<AudioSource>,
    ) -> Self {
        let original_input = original_stem.into();
        let original_stem = sanitize_file_stem(&original_input, DEFAULT_FILE_STEM);
        let duration_us = duration_us.max(1);
        let frames = FrameClock::new(duration_us, frame_timestamps_us, nominal_fps);
        let mic = matches!(audio, Some(AudioSource::Mic) | Some(AudioSource::Mixed))
            .then(|| AudioLane::new(AudioSource::Mic, MIC_UNITY_GAIN));
        let system = matches!(audio, Some(AudioSource::System) | Some(AudioSource::Mixed))
            .then(|| AudioLane::new(AudioSource::System, SYSTEM_UNITY_GAIN));
        Self {
            layers: Layers::new(None),
            original_stem: original_stem.clone(),
            file_stem: original_stem,
            duration_us,
            frames,
            time_us: 0,
            trim_start_us: 0,
            trim_end_us: duration_us,
            speed: PlaybackSpeed::Normal,
            looping: false,
            precision: false,
            zoom: MIN_ZOOM,
            mic,
            system,
            export_size: ExportSize::Original,
            export_quality: ExportQuality::High,
        }
    }
    pub(crate) fn duration_us(&self) -> u64 {
        self.duration_us
    }
    pub(crate) fn time_us(&self) -> u64 {
        self.time_us
    }
    pub(crate) fn trim(&self) -> [u64; 2] {
        [self.trim_start_us, self.trim_end_us]
    }
    pub(crate) fn trim_start_us(&self) -> u64 {
        self.trim_start_us
    }
    pub(crate) fn trim_end_us(&self) -> u64 {
        self.trim_end_us
    }
    pub(crate) fn kept_duration_us(&self) -> u64 {
        self.trim_end_us.saturating_sub(self.trim_start_us)
    }
    /// `100 ms`, or the whole clip when it is shorter than that.
    pub(crate) fn min_trim_span_us(&self) -> u64 {
        MIN_TRIM_SPAN_US.min(self.duration_us)
    }
    pub(crate) fn original_stem(&self) -> &str {
        &self.original_stem
    }
    pub(crate) fn file_stem(&self) -> &str {
        &self.file_stem
    }
    pub(crate) fn file_name(&self) -> String {
        format!("{}.{}", self.file_stem, OUTPUT_EXTENSION)
    }
    /// Sanitize the editable stem; empty or unsafe input falls back to the original.
    pub(crate) fn set_file_stem(&mut self, stem: impl AsRef<str>) {
        self.file_stem = sanitize_file_stem(stem.as_ref(), &self.original_stem);
    }
    pub(crate) fn frame_count(&self) -> usize {
        self.frames.frame_count(self.duration_us)
    }
    /// Frame containing `time_us`, clamped to the clip (past the end is the last frame).
    pub(crate) fn frame_at_us(&self, time_us: u64) -> usize {
        self.frames.frame_at_us(time_us, self.duration_us)
    }
    /// Start presentation time of frame `index`; out-of-range indices clamp.
    pub(crate) fn frame_time_us(&self, index: usize) -> u64 {
        let index = index.min(self.frame_count() - 1);
        self.frames.frame_start_us(index, self.duration_us)
    }
    /// Half-open `[start, end)` presentation span of frame `index`.
    pub(crate) fn frame_span_us(&self, index: usize) -> [u64; 2] {
        self.frames.frame_span_us(index, self.duration_us)
    }
    /// Frame shown for the playhead; the span's end boundary stays on the last kept frame.
    pub(crate) fn current_frame(&self) -> usize {
        let time = self.time_us.min(self.trim_end_us.saturating_sub(1));
        self.frames.frame_at_us(time, self.duration_us)
    }
    /// Seek the playhead, clamped to the kept span.
    pub(crate) fn seek_us(&mut self, time_us: u64) {
        self.time_us = time_us.clamp(self.trim_start_us, self.trim_end_us);
    }

    /// Step by whole frames, clamped to the trim's first and last frames.
    pub(crate) fn step_frames(&mut self, delta: i64) {
        if delta == 0 {
            return;
        }
        let first = self
            .frames
            .frame_at_us(self.trim_start_us, self.duration_us);
        let last = self
            .frames
            .frame_at_us(self.trim_end_us.saturating_sub(1), self.duration_us);
        if self.time_us >= self.trim_end_us {
            if delta > 0 {
                return;
            }
            let target =
                (last as i128 + 1 + i128::from(delta)).clamp(first as i128, last as i128) as usize;
            self.time_us = self
                .frame_time_us(target)
                .clamp(self.trim_start_us, self.trim_end_us);
            return;
        }
        let current = self.frames.frame_at_us(self.time_us, self.duration_us) as i128;
        let target = (current + i128::from(delta)).clamp(first as i128, last as i128) as usize;
        self.time_us = self
            .frame_time_us(target)
            .clamp(self.trim_start_us, self.trim_end_us);
    }

    /// Jump by whole seconds (the shift-arrow command), clamped to the trim.
    pub(crate) fn step_seconds(&mut self, seconds: i64) {
        let delta = i128::from(seconds) * 1_000_000;
        let target = i128::from(self.time_us) + delta;
        self.time_us =
            target.clamp(i128::from(self.trim_start_us), i128::from(self.trim_end_us)) as u64;
    }

    /// Set the in point at the current frame's start. The playhead follows
    /// the new start, and the kept span never drops below the minimum span.
    pub(crate) fn mark_in(&mut self) {
        let min = self.min_trim_span_us();
        let frame_start = self.frame_time_us(self.current_frame());
        let start = frame_start.min(self.trim_end_us.saturating_sub(min));
        self.trim_start_us = start;
        self.time_us = start;
    }

    /// Set the out point at the current frame's end. The playhead moves to
    /// the last frame kept, and the kept span never drops below the minimum.
    pub(crate) fn mark_out(&mut self) {
        let min = self.min_trim_span_us();
        let [_, frame_end] = self.frame_span_us(self.current_frame());
        let earliest = self.trim_start_us.saturating_add(min).min(self.duration_us);
        self.trim_end_us = frame_end.clamp(earliest, self.duration_us);
        self.time_us = self.last_trim_frame_time();
    }

    /// Drag the in handle to `time_us`, clamped so the minimum span remains.
    /// The playhead follows the handle.
    pub(crate) fn set_trim_start_us(&mut self, time_us: u64) {
        let min = self.min_trim_span_us();
        let max_start = self.trim_end_us.saturating_sub(min);
        self.trim_start_us = time_us.min(max_start);
        self.time_us = self.trim_start_us;
    }

    /// Drag the out handle to `time_us`, clamped so the minimum span remains.
    /// The playhead moves to the last kept frame.
    pub(crate) fn set_trim_end_us(&mut self, time_us: u64) {
        let min = self.min_trim_span_us();
        let earliest = self.trim_start_us.saturating_add(min).min(self.duration_us);
        self.trim_end_us = time_us.clamp(earliest, self.duration_us);
        self.time_us = self.last_trim_frame_time();
    }

    /// Replace the whole trim, order-independent, clamped to the clip and
    /// the minimum span. The playhead is clamped into the result.
    pub(crate) fn set_trim_us(&mut self, start_us: u64, end_us: u64) {
        let min = self.min_trim_span_us();
        let duration = self.duration_us;
        let (first, last) = if start_us <= end_us {
            (start_us, end_us)
        } else {
            (end_us, start_us)
        };
        let start = first.min(duration.saturating_sub(min));
        let end = last.clamp(start.saturating_add(min).min(duration), duration);
        self.trim_start_us = start;
        self.trim_end_us = end;
        self.time_us = self.time_us.clamp(start, end);
    }

    fn last_trim_frame_time(&self) -> u64 {
        let frame = self
            .frames
            .frame_at_us(self.trim_end_us.saturating_sub(1), self.duration_us);
        self.frame_time_us(frame)
            .clamp(self.trim_start_us, self.trim_end_us)
    }

    pub(crate) fn speed(&self) -> PlaybackSpeed {
        self.speed
    }
    pub(crate) fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.speed = speed;
    }
    pub(crate) fn cycle_speed(&mut self) {
        self.speed = self.speed.cycled();
    }
    pub(crate) fn looping(&self) -> bool {
        self.looping
    }
    pub(crate) fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }
    pub(crate) fn toggle_loop(&mut self) {
        self.looping = !self.looping;
    }
    pub(crate) fn precision(&self) -> bool {
        self.precision
    }
    pub(crate) fn set_precision(&mut self, precision: bool) {
        self.precision = precision;
    }
    pub(crate) fn toggle_precision(&mut self) {
        self.precision = !self.precision;
    }
    pub(crate) fn zoom(&self) -> f32 {
        self.zoom
    }
    /// Clamp zoom to `1..=8`; non-finite values return to `1×`.
    pub(crate) fn set_zoom(&mut self, zoom: f32) {
        self.zoom = if zoom.is_finite() {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            MIN_ZOOM
        };
    }
    /// The recording's available source lanes.
    pub(crate) fn audio_source(&self) -> Option<AudioSource> {
        AudioSource::from_lanes(self.mic.is_some(), self.system.is_some())
    }
    /// The audio source lanes, in Mic then System order.
    pub(crate) fn audio_lanes(&self) -> impl Iterator<Item = AudioLane> + '_ {
        [AudioSource::Mic, AudioSource::System]
            .into_iter()
            .filter_map(|source| self.audio_lane(source))
    }
    /// One available lane; [`AudioSource::Mixed`] is not a single lane.
    pub(crate) fn audio_lane(&self, source: AudioSource) -> Option<AudioLane> {
        match source {
            AudioSource::Mic => self.mic,
            AudioSource::System => self.system,
            AudioSource::Mixed => None,
        }
    }
    /// Whether an available lane is enabled. `Mixed` is true when all available lanes are enabled.
    pub(crate) fn audio_enabled(&self, source: AudioSource) -> Option<bool> {
        match source {
            AudioSource::Mic => self.mic.map(|lane| lane.enabled),
            AudioSource::System => self.system.map(|lane| lane.enabled),
            AudioSource::Mixed => {
                if self.mic.is_none() && self.system.is_none() {
                    None
                } else {
                    Some(
                        self.mic.is_none_or(|lane| lane.enabled)
                            && self.system.is_none_or(|lane| lane.enabled),
                    )
                }
            }
        }
    }
    /// Enable or disable a lane. `Mixed` applies to every available lane.
    pub(crate) fn set_audio_enabled(&mut self, source: AudioSource, enabled: bool) {
        for lane in [&mut self.mic, &mut self.system].into_iter().flatten() {
            let applies = match source {
                AudioSource::Mic => lane.source == AudioSource::Mic,
                AudioSource::System => lane.source == AudioSource::System,
                AudioSource::Mixed => true,
            };
            if applies {
                lane.enabled = enabled;
            }
        }
    }
    /// Current 0..=100 gain of a single lane; `Mixed` returns `None`.
    pub(crate) fn audio_gain(&self, source: AudioSource) -> Option<u8> {
        match source {
            AudioSource::Mic => self.mic.map(|lane| lane.gain),
            AudioSource::System => self.system.map(|lane| lane.gain),
            AudioSource::Mixed => None,
        }
    }
    /// Set a lane's gain, clamped to `0..=100`. `Mixed` applies to every available lane.
    pub(crate) fn set_audio_gain(&mut self, source: AudioSource, gain: u8) {
        let gain = gain.min(MAX_GAIN);
        for lane in [&mut self.mic, &mut self.system].into_iter().flatten() {
            let applies = match source {
                AudioSource::Mic => lane.source == AudioSource::Mic,
                AudioSource::System => lane.source == AudioSource::System,
                AudioSource::Mixed => true,
            };
            if applies {
                lane.gain = gain;
            }
        }
    }
    pub(crate) fn export_size(&self) -> ExportSize {
        self.export_size
    }
    pub(crate) fn set_export_size(&mut self, size: ExportSize) {
        self.export_size = size;
    }
    pub(crate) fn export_quality(&self) -> ExportQuality {
        self.export_quality
    }
    pub(crate) fn set_export_quality(&mut self, quality: ExportQuality) {
        self.export_quality = quality;
    }
    /// Whether any edit or preview setting differs from its reset value.
    /// Seeking alone does not make the state dirty; moving the playhead is
    /// not an edit.
    pub(crate) fn is_dirty(&self) -> bool {
        self.layers.changed()
            || self.trim_start_us != 0
            || self.trim_end_us != self.duration_us
            || self.speed != PlaybackSpeed::Normal
            || self.looping
            || self.precision
            || self.zoom != MIN_ZOOM
            || self.file_stem != self.original_stem
            || self
                .mic
                .is_some_and(|lane| !lane.enabled || lane.gain != lane.original_gain)
            || self
                .system
                .is_some_and(|lane| !lane.enabled || lane.gain != lane.original_gain)
            || self.export_size != ExportSize::Original
            || self.export_quality != ExportQuality::High
    }
    /// Restore every edit and preview setting while keeping the source
    /// media identity (duration, timestamps, lanes and original stem).
    pub(crate) fn reset(&mut self) {
        self.layers.reset();
        self.file_stem.clone_from(&self.original_stem);
        self.trim_start_us = 0;
        self.trim_end_us = self.duration_us;
        self.time_us = 0;
        self.speed = PlaybackSpeed::Normal;
        self.looping = false;
        self.precision = false;
        self.zoom = MIN_ZOOM;
        if let Some(lane) = &mut self.mic {
            lane.enabled = true;
            lane.gain = lane.original_gain;
        }
        if let Some(lane) = &mut self.system {
            lane.enabled = true;
            lane.gain = lane.original_gain;
        }
        self.export_size = ExportSize::Original;
        self.export_quality = ExportQuality::High;
    }
    /// Capture the current output. The returned value is owned and
    /// immutable; preview-only settings (time, speed, loop, precision,
    /// zoom) are not part of its equality or hash identity.
    pub(crate) fn output_snapshot(&self) -> OutputSnapshot {
        OutputSnapshot {
            visibility: self.layers.visible(),
            file_stem: self.file_stem.clone(),
            trim_start_us: self.trim_start_us,
            trim_end_us: self.trim_end_us,
            mic_gain: self.mic.map_or(0, AudioLane::effective_gain),
            system_gain: self.system.map_or(0, AudioLane::effective_gain),
            export_size: self.export_size,
            export_quality: self.export_quality,
        }
    }
}

const ILLEGAL_FILE_CHARS: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
const RESERVED_FILE_STEMS: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];
/// Strip one trailing `.mp4` suffix, case-insensitively, and return a display
/// stem safe on macOS, Linux and Windows. Path separators, Windows-illegal
/// characters and reserved device names cannot escape the export folder;
/// leading/trailing dots, dashes and whitespace are removed, runs of
/// whitespace collapse, and the result is capped to
/// [`MAX_FILE_STEM_CHARS`] characters. Empty input falls back to `fallback`
/// and then to [`DEFAULT_FILE_STEM`].
pub(crate) fn sanitize_file_stem(input: &str, fallback: &str) -> String {
    let cleaned = clean_file_stem(input);
    if !cleaned.is_empty() {
        return cleaned;
    }
    let backup = clean_file_stem(fallback);
    if !backup.is_empty() {
        backup
    } else {
        DEFAULT_FILE_STEM.to_owned()
    }
}
fn clean_file_stem(raw: &str) -> String {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    let without_mp4 = if bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".mp4")
    {
        &trimmed[..trimmed.len() - 4]
    } else {
        trimmed
    };
    let mapped: String = without_mp4
        .chars()
        .map(|character| {
            if ILLEGAL_FILE_CHARS.contains(&character) {
                '-'
            } else if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let collapsed = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|character: char| {
        character == '.' || character == '-' || character.is_whitespace()
    });
    let truncated: String = trimmed.chars().take(MAX_FILE_STEM_CHARS).collect();
    let mut cleaned = truncated
        .trim_end_matches(|character: char| {
            character == '.' || character == '-' || character.is_whitespace()
        })
        .to_owned();
    if cleaned.is_empty() {
        return cleaned;
    }
    if is_reserved_file_stem(&cleaned) {
        let mut prefixed = String::with_capacity(cleaned.len() + 1);
        prefixed.push('_');
        prefixed.push_str(&cleaned);
        cleaned = prefixed.chars().take(MAX_FILE_STEM_CHARS).collect();
        cleaned = cleaned
            .trim_end_matches(|character: char| {
                character == '.' || character == '-' || character.is_whitespace()
            })
            .to_owned();
    }
    cleaned
}
fn is_reserved_file_stem(stem: &str) -> bool {
    let head = stem
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    RESERVED_FILE_STEMS.contains(&head.as_str())
}

#[cfg(test)]
mod tests;
