//! Aggregate recording audio API: background source tracks, peaks, and the shared preview.

use std::sync::Arc;

use super::mix::{RenderShared, StreamTrack, duration_frames, headroom};
use super::output::{Preview, mixed_player_gain, preview_mutes_player};
use super::track::TrackAudio;
use super::{Lease, Levels, Source, TrackSpec};

/// Audio for one recording open in the editor.
///
/// Construction starts background peak extraction and streaming for every source; non-WAV inputs
/// (system/mixed AAC or a mixed movie) are exported to temporary WAVs with the cancellable
/// preview helper. When separate microphone/system sources are present, a pull-mode preview
/// output opens on a background thread. The preview uses one shared output clock for both tracks
/// and applies the 0.72 dual-track unity headroom before mute. Mixed-only recordings skip the
/// custom preview and use the movie player's own gain via [`apply_player`](Self::apply_player).
pub(crate) struct RecordingAudio {
    tracks: Vec<TrackAudio>,
    preview: Preview,
    render: Arc<RenderShared>,
    _guard: Option<Lease>,
    mixed_only: bool,
}

impl RecordingAudio {
    /// Starts background decoding for each source. `movie_duration_us` is the length of the
    /// recording on the movie clock; `guard` owns the lease to the source media and temporary WAVs
    /// until all workers finish.
    pub(crate) fn new(
        tracks: Vec<TrackSpec>,
        movie_duration_us: u64,
        guard: Option<Lease>,
    ) -> Self {
        let stream_count = tracks
            .iter()
            .filter(|track| track.source != Source::Mixed)
            .count();
        let gain_scale = headroom(stream_count);
        let mut track_audios = Vec::with_capacity(tracks.len());
        for spec in tracks {
            track_audios.push(TrackAudio::load(
                spec.source,
                spec.path,
                spec.offset_ms,
                movie_duration_us,
                guard.clone(),
            ));
        }
        let streams: Vec<StreamTrack> = track_audios
            .iter()
            .filter(|track| track.source() != Source::Mixed)
            .map(|track| StreamTrack {
                shared: track.shared().clone(),
                source: track.source(),
                gain_scale,
            })
            .collect();
        let render = Arc::new(RenderShared::new(
            movie_duration_us,
            duration_frames(movie_duration_us),
            Levels::default(),
            streams,
        ));
        let preview = Preview::new(render.clone(), stream_count > 0);
        let mixed_only = stream_count == 0;
        Self {
            tracks: track_audios,
            preview,
            render,
            _guard: guard,
            mixed_only,
        }
    }

    /// The background track for `source`, if the recording has one.
    pub(crate) fn track(&self, source: Source) -> Option<&TrackAudio> {
        self.tracks.iter().find(|track| track.source() == source)
    }

    /// Whether this recording has no separate microphone/system preview streams, so the movie
    /// player supplies audio (a single mixed source or untracked movie audio).
    pub(crate) fn is_mixed_only(&self) -> bool {
        self.mixed_only
    }

    /// Whether the custom separate-source preview is open, healthy, and ready for every audible
    /// stream. Muted or zero-level tracks never block availability.
    pub(crate) fn preview_available(&self) -> bool {
        self.preview.is_available()
    }

    /// First playback/preview-output error (peak extraction failures are reported separately on
    /// [`TrackAudio::peaks_error`]).
    pub(crate) fn error(&self) -> Option<String> {
        self.tracks
            .iter()
            .find_map(|track| track.playback_error())
            .or_else(|| self.preview.error())
    }

    /// Current preview speed, in 0.25..=2.0.
    pub(crate) fn speed(&self) -> f32 {
        self.preview.speed()
    }

    /// Sets the preview speed, clamped to 0.25..=2.0; non-finite values are ignored.
    pub(crate) fn set_speed(&self, speed: f32) {
        self.preview.set_speed(speed);
    }

    /// Starts or resumes the custom preview output; the movie player's play/pause remains the
    /// caller's responsibility.
    pub(crate) fn play(&self) {
        self.preview.play();
    }

    /// Pauses the custom preview output without dropping buffered chunks.
    pub(crate) fn pause(&self) {
        self.preview.pause();
    }

    /// Jumps the custom preview to `position_us` on the movie clock (clamped to the movie).
    pub(crate) fn seek(&self, position_us: u64) {
        self.preview.seek(position_us);
    }

    /// Syncs the preview to the movie player's position in seconds. While playing, drift up to
    /// 25 ms is absorbed by the shared clock and larger drift re-anchors; while paused the next
    /// play starts at this position.
    pub(crate) fn sync(&self, position_secs: f64) {
        self.preview.sync(position_secs);
    }

    /// Applies the preview/player audio ownership policy without changing transport position:
    /// - separate sources: mute the movie player only when the preview is available;
    /// - mixed-only: leave the movie player unmuted and set its volume to the mixed level.
    pub(crate) fn apply_player(&self, player: &rune::Player) {
        let available = self.preview_available();
        player.set_muted(preview_mutes_player(self.mixed_only, available));
        if self.mixed_only {
            let level = self.render.levels.get(Source::Mixed);
            player.set_volume(mixed_player_gain(level));
        }
    }

    /// Updates all monitor levels at once.
    pub(crate) fn set_levels(&self, levels: Levels) {
        self.preview.set_levels(levels);
    }
}

impl Drop for RecordingAudio {
    fn drop(&mut self) {
        self.preview.close();
        self.render.stop_streams();
        for track in &self.tracks {
            track.stop();
        }
        let _ = &self._guard;
    }
}
