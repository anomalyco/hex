//! The selected recording owns at most one Rune surface. Only a Play action
//! opens the movie; moving the playhead before that just sets its start time.

use std::path::PathBuf;
use std::time::Duration;

use rune::{El, Player, PlayerState, SurfaceFit, Tx, el};

// Rune presents the video at display cadence. Only the controls need polling.
const PLAY_STEP: Duration = Duration::from_millis(33);

pub(super) struct Playback {
    movie: Option<PathBuf>,
    player: Option<Player>,
    pub(super) duration_ms: u64,
    pub(super) at_ms: u64,
    pub(super) playing: bool,
    pub(super) muted: bool,
    pub(super) volume: f32,
    pub(super) failed: bool,
}

impl Default for Playback {
    fn default() -> Self {
        Self::with_movie(None, 0)
    }
}

impl Playback {
    /// Pass the archive's local movie path and duration (zero if unknown).
    pub(super) fn new(movie: impl Into<PathBuf>, duration_ms: u64) -> Self {
        Self::with_movie(Some(movie.into()), duration_ms)
    }

    fn with_movie(movie: Option<PathBuf>, duration_ms: u64) -> Self {
        Self {
            movie,
            player: None,
            duration_ms,
            at_ms: 0,
            playing: false,
            muted: true,
            volume: 1.,
            failed: false,
        }
    }

    /// Keep the poster underneath while the first frame loads. Add controls
    /// above this layer, and clip the parent to the preview's corners.
    pub(super) fn frame(&self, poster: El) -> El {
        let Some(player) = &self.player else {
            return poster;
        };
        poster.child(
            el().key("history-recording-video")
                .absolute(0., 0.)
                .w_full()
                .h_full()
                .video(player, SurfaceFit::Fit),
        )
    }

    pub(super) fn toggle_play(&mut self, tx: &mut Tx) {
        let Some(path) = &self.movie else { return };
        if cfg!(test) {
            return;
        }
        if self.playing {
            if let Some(player) = &self.player {
                player.pause();
            }
            self.playing = false;
            return;
        }
        self.failed = false;
        let first = self.player.is_none();
        let player = self
            .player
            .get_or_insert_with(|| Player::file(path.clone()));
        if self.duration_ms > 0 && self.at_ms >= self.duration_ms {
            self.at_ms = 0;
            player.seek(0.);
        } else if first && self.at_ms > 0 {
            player.seek(self.at_ms as f64 / 1000.);
        }
        player.set_volume(self.volume);
        player.set_muted(self.muted || crate::audio::audio_output_disabled());
        player.play();
        self.playing = true;
        tx.wake_after(PLAY_STEP);
    }

    /// Scrub between keyframes while dragging. On release, seek exactly.
    pub(super) fn seek(&mut self, ms: u64, done: bool) {
        self.at_ms = ms.min(self.duration_ms);
        if let Some(player) = &self.player {
            let seconds = self.at_ms as f64 / 1000.;
            if done {
                player.seek(seconds);
            } else {
                player.seek_fast(seconds);
            }
        }
    }

    pub(super) fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if !self.muted && self.volume == 0. {
            self.volume = 1.;
        }
        self.apply_audio();
    }

    pub(super) fn set_volume(&mut self, gain: f32) {
        if !gain.is_finite() {
            return;
        }
        self.restore_audio(gain.clamp(0., 1.), gain <= 0.);
    }

    pub(super) fn restore_audio(&mut self, gain: f32, muted: bool) {
        self.volume = gain;
        self.muted = muted;
        self.apply_audio();
    }

    fn apply_audio(&self) {
        if let Some(player) = &self.player {
            player.set_volume(self.volume);
            player.set_muted(self.muted || crate::audio::audio_output_disabled());
        }
    }

    /// Include the result in the overlay poll's redraw decision. The native
    /// clock handles buffering, seeks and EOF, even for inaccurate metadata.
    pub(super) fn poll(&mut self, tx: &mut Tx) -> bool {
        let Some(player) = &self.player else {
            return false;
        };
        let before = (self.playing, self.at_ms, self.duration_ms);
        if let Some(seconds) = player.duration().filter(|s| s.is_finite() && *s > 0.) {
            self.duration_ms = (seconds * 1000.).round() as u64;
        }
        match player.state() {
            PlayerState::Failed(_) => {
                self.release();
                self.failed = true;
                self.playing = false;
                return true;
            }
            PlayerState::Ended => {
                self.at_ms = self.duration_ms;
                self.playing = false;
            }
            state => {
                if self.playing || state == PlayerState::Loading {
                    tx.wake_after(PLAY_STEP);
                }
                if state != PlayerState::Loading && !player.is_seeking() {
                    self.at_ms = ((player.time() * 1000.).round() as u64).min(self.duration_ms);
                }
            }
        }
        before != (self.playing, self.at_ms, self.duration_ms)
    }

    /// Call on navigation, expiry, or dismissal. Replacing the whole panel
    /// or assigning another Playback also runs Drop.
    pub(super) fn stop(&mut self) {
        *self = Self::default();
    }

    fn release(&mut self) {
        // An outgoing Rune element can retain the surface beyond this frame.
        if let Some(player) = self.player.take() {
            player.set_muted(true);
            player.pause();
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeking_before_play_keeps_the_poster_and_navigation_resets_audio() {
        let mut playback = Playback::new("fixture.mp4", 1200);
        assert!(playback.muted);
        playback.seek(u64::MAX, true);
        assert_eq!(playback.at_ms, 1200);
        playback.set_volume(0.4);
        assert!(!playback.muted);
        playback.toggle_mute();
        playback.toggle_mute();
        assert_eq!(playback.volume, 0.4);
        assert!(playback.player.is_none());
        assert!(!playback.playing);
        let mut tx = Tx::default();
        playback.toggle_play(&mut tx);
        assert!(playback.player.is_none(), "tests never open a decoder");
        assert!(!playback.poll(&mut tx));
        playback.stop();
        assert!(playback.movie.is_none());
        assert!(playback.muted);
        assert_eq!(playback.at_ms, 0);
    }

    #[test]
    fn volume_is_bounded_and_unmuting_zero_restores_sound() {
        let mut playback = Playback::default();
        playback.set_volume(2.);
        playback.set_volume(f32::NAN);
        assert_eq!(playback.volume, 1.);
        playback.set_volume(-1.);
        assert!(playback.muted);
        playback.toggle_mute();
        assert!(!playback.muted);
        assert!(playback.volume > 0.);
        assert!(playback.player.is_none());
    }
}
