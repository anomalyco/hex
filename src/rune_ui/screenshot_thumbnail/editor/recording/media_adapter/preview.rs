//! The movie clock drives playback. Hand off to the shared audio output only
//! once all streams are ready, including when playback began on a card.

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use rune::Tx;

use super::super::audio::{Lease, Level, Levels, RecordingAudio, Source, TrackSpec};
use super::{AudioSource, Clip, EditState, Recording};
use crate::screenshots::recording::SourceKind;

pub(in super::super) struct Preview {
    audio: Arc<RecordingAudio>,
    duration_us: u64,
    peaks: [Option<Arc<[f32]>>; 2],
    available: Cell<bool>,
    playing: Cell<bool>,
}

impl Recording {
    pub(super) fn attach_audio(&mut self, clip: &mut Clip) -> bool {
        // Until upgrade, the movie player supplies audio. Don't decode a
        // temporary mix only to discard it when the raw files arrive.
        if clip.audio_tracks.is_none() || clip.player.is_none() {
            return false;
        }
        let sources = clip.sources.as_ref().filter(|s| !s.files().is_empty());
        let same = match (&self.sources, sources) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        let duration_us = self.edit.duration_us();
        if same
            && self.preview.as_ref().map(|p| p.duration_us)
                == self.edit.audio_source().map(|_| duration_us)
        {
            return false;
        }
        self.preview = None;
        self.sources = sources.cloned();
        clip.preview = Default::default();
        if self.edit.audio_source().is_none() {
            return true;
        }
        let (tracks, guard): (Vec<TrackSpec>, Option<Lease>) = if let Some(files) = &self.sources {
            let tracks = files
                .files()
                .iter()
                .map(|file| {
                    let source = match file.kind {
                        SourceKind::Mic => Source::Microphone,
                        SourceKind::System => Source::System,
                    };
                    TrackSpec::new(source, file.file.clone(), file.offset_ms)
                })
                .collect();
            (tracks, Some(files.clone()))
        } else {
            (
                vec![TrackSpec::new(Source::Mixed, clip.movie.clone(), 0)],
                clip.guard.clone(),
            )
        };
        let audio = Arc::new(RecordingAudio::new(tracks, duration_us, guard));
        clip.preview = Arc::downgrade(&audio);
        self.preview = Some(Preview {
            audio,
            duration_us,
            peaks: [None, None],
            available: Cell::new(false),
            playing: Cell::new(false),
        });
        self.apply_audio(clip);
        true
    }

    pub(super) fn poll_audio(&mut self, clip: &Clip, tx: &mut Tx) -> bool {
        let Some(preview) = &mut self.preview else {
            return false;
        };
        let mut changed = false;
        let mut pending = false;
        let audio = &preview.audio;
        let first = if audio.is_mixed_only() {
            Source::Mixed
        } else {
            Source::Microphone
        };
        for (i, source) in [first, Source::System].into_iter().enumerate() {
            if preview.peaks[i].is_some() {
                continue;
            }
            if let Some(track) = audio.track(source) {
                if let Some(peaks) = track.peaks() {
                    preview.peaks[i] = Some(peaks);
                    changed = true;
                } else if track.error().is_none() {
                    pending = true;
                }
            }
        }
        if !audio.is_mixed_only() {
            let available = audio.preview_available();
            if available != preview.available.get()
                && let Some(player) = &clip.player
            {
                preview.route(player, &self.edit, available);
            }
            pending |= !available && audio.error().is_none();
            if available
                && clip.playing
                && let Some(player) = &clip.player
                && !player.is_seeking()
                && player.is_playing()
            {
                audio.sync(player.time());
                if !preview.playing.replace(true) {
                    audio.play();
                }
            } else if preview.playing.replace(false) {
                audio.pause();
            }
        }
        if pending {
            tx.wake_after(Duration::from_millis(50));
        }
        changed
    }

    /// Re-anchor even for a short loop inside the drift tolerance.
    pub(in super::super) fn seek_audio(&self) {
        if let Some(preview) = &self.preview
            && !preview.audio.is_mixed_only()
        {
            preview.audio.pause();
            preview.playing.set(false);
            preview.audio.seek(self.edit.time_us());
        }
    }
}

impl Preview {
    pub(super) fn peaks(&self, index: usize) -> Option<&[f32]> {
        self.peaks[index].as_deref()
    }

    pub(super) fn apply(&self, clip: &Clip, edit: &EditState) {
        let Some(player) = &clip.player else { return };
        let level = |source| {
            edit.audio_lane(source)
                .map_or(Level::UNITY, |lane| Level::new(lane.enabled, lane.gain))
        };
        let microphone = level(AudioSource::Mic);
        let system = level(AudioSource::System);
        self.audio.set_levels(Levels {
            microphone,
            system,
            mixed: microphone,
        });
        let speed = edit.speed().factor() as f32;
        if self.audio.speed() != speed {
            self.audio.set_speed(speed);
        }
        if self.audio.is_mixed_only() {
            if microphone.gain() == 0.0 {
                player.set_volume(0.0);
            }
            self.audio.apply_player(player);
        } else {
            // Muting an unavailable stream can make the others ready immediately.
            self.route(player, edit, self.audio.preview_available());
        }
    }

    fn route(&self, player: &rune::Player, edit: &EditState, available: bool) {
        self.available.set(available);
        if available {
            player.set_muted(true);
        } else {
            if self.playing.replace(false) {
                self.audio.pause();
            }
            super::apply_movie_gain(player, edit);
        }
    }
}
