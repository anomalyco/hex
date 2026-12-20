//! A card starts with the movie player. Only the background loader can
//! identify separate sources; a movie soundtrack alone is one mixed control.

#[cfg(target_os = "macos")]
mod preview;
#[cfg(target_os = "macos")]
pub(super) use preview::Preview;

use rune::Tx;

use super::super::{Clip, Editor, PLAY_STEP};
use super::state::{AudioSource, EditState};
use super::{Recording, panels, timeline};
use crate::desktop::i18n::tr;

impl Editor {
    pub(in super::super) fn start_recording_editor(&mut self) {
        let Some(clip) = &mut self.clip else { return };
        let stem = clip.movie.file_stem().unwrap_or_default().to_string_lossy();
        let fps = clip
            .probe_fps
            .unwrap_or_else(|| crate::app_settings::screenshot_settings().fps());
        let edit = EditState::new(
            stem,
            clip.duration_ms.saturating_mul(1000),
            Vec::new(),
            fps,
            audio_source(clip),
        );
        let mut recording = Recording::new(edit, clip.pixels, fps);
        #[cfg(target_os = "macos")]
        if let (Some(player), Some(overlay)) = (&clip.player, &self.overlay) {
            // Rune notifies on load (including an already completed load),
            // failure and end. A paused card shouldn't need an idle timer.
            player.set_waker(Recording::frame_waker(overlay));
            recording.metadata_wait = 0;
        }
        recording.attach_audio(clip);
        #[cfg(target_os = "macos")]
        recording.attach_visual(clip);
        self.recording = Some(recording);
    }

    pub(super) fn monitor(&mut self, action: panels::Action, tx: &mut Tx) {
        let (Some(r), Some(clip)) = (&mut self.recording, &self.clip) else {
            return;
        };
        match action {
            panels::Action::Toggle(source) => toggle(&mut r.edit, source),
            panels::Action::Volume(source, percent, done) => {
                r.edit.set_audio_gain(lane(source), percent);
                if !done {
                    tx.instant();
                }
            }
            _ => return,
        }
        r.apply_audio(clip);
    }
}

fn audio_source(clip: &Clip) -> Option<AudioSource> {
    #[cfg(target_os = "macos")]
    {
        use crate::screenshots::recording::SourceKind;

        if let Some(sources) = &clip.sources
            && let Some(source) = AudioSource::from_lanes(
                sources
                    .files()
                    .iter()
                    .any(|file| file.kind == SourceKind::Mic),
                sources
                    .files()
                    .iter()
                    .any(|file| file.kind == SourceKind::System),
            )
        {
            return Some(source);
        }
        if let Some(count) = clip.audio_tracks {
            return (count > 0).then_some(AudioSource::Mixed);
        }
    }
    clip.player
        .as_ref()?
        .has_sound()?
        .then_some(AudioSource::Mixed)
}

fn lane(source: panels::Source) -> AudioSource {
    match source {
        panels::Source::Microphone => AudioSource::Mic,
        panels::Source::System => AudioSource::System,
        panels::Source::Mixed => AudioSource::Mixed,
    }
}

fn toggle(edit: &mut EditState, source: panels::Source) {
    let source = lane(source);
    if let Some(enabled) = edit.audio_enabled(source) {
        edit.set_audio_enabled(source, !enabled);
    }
}

impl Recording {
    pub(super) fn refresh_media(&mut self, clip: &mut Clip, tx: &mut Tx) -> bool {
        #[cfg(test)]
        if self.fixture_peaks.is_some() {
            return false;
        }
        let player = clip.player.as_ref();
        let frame = player.and_then(rune::Player::frame_duration);
        if self.metadata_wait > 0
            && player.is_some_and(|p| frame.is_none() || p.has_sound().is_none())
        {
            self.metadata_wait -= 1;
            tx.wake_after(PLAY_STEP);
        }
        let fps = frame
            .map(|dt| (1.0 / dt).round().max(1.0) as u32)
            .or(clip.probe_fps)
            .unwrap_or(self.fps);
        let dims = player
            .and_then(rune::Player::natural_size)
            .map_or(clip.pixels, |(w, h)| [w, h]);
        let duration = clip.duration_ms.saturating_mul(1000).max(1);
        let audio = audio_source(clip);
        let resized = self.dimensions != dims;
        self.dimensions = dims;
        let changed = self.fps != fps
            || duration != self.edit.duration_us()
            || audio != self.edit.audio_source();
        if changed {
            self.edit = migrate(&self.edit, duration, fps, audio);
            self.draft = migrate(&self.draft, duration, fps, audio);
            if let Some((before, _)) = &mut self.drag {
                *before = migrate(before, duration, fps, audio);
            }
            self.fps = fps;
        }
        if changed
            || clip.trim
                != [
                    self.edit.trim_start_us() / 1000,
                    self.edit.trim_end_us().div_ceil(1000),
                ]
        {
            self.mirror(clip);
        }
        // A mixed movie and two independent tracks both use AudioSource::Mixed.
        // Check the lease even when the logical lane set didn't change.
        let attached = self.attach_audio(clip);
        #[cfg(target_os = "macos")]
        let updated = self.poll_audio(clip, tx);
        #[cfg(not(target_os = "macos"))]
        let updated = false;
        resized || changed || attached || updated
    }

    #[cfg(not(target_os = "macos"))]
    fn attach_audio(&mut self, _: &mut Clip) -> bool {
        false
    }
}

fn migrate(old: &EditState, duration: u64, fps: u32, audio: Option<AudioSource>) -> EditState {
    // A card can be edited before the decoder returns. Preserve the
    // user's changes and extend an untouched out point to the real end.
    let mut edit = EditState::new(old.original_stem(), duration, Vec::new(), fps, audio);
    edit.layers = old.layers;
    edit.set_trim_us(
        old.trim_start_us(),
        if old.trim_end_us() == old.duration_us() {
            duration
        } else {
            old.trim_end_us()
        },
    );
    edit.seek_us(old.time_us());
    edit.set_speed(old.speed());
    edit.set_looping(old.looping());
    edit.set_precision(old.precision());
    edit.set_zoom(old.zoom());
    edit.set_file_stem(old.file_stem());
    edit.set_export_size(old.export_size());
    edit.set_export_quality(old.export_quality());
    for lane in old.audio_lanes() {
        edit.set_audio_enabled(lane.source, lane.enabled);
        edit.set_audio_gain(lane.source, lane.gain);
    }
    edit
}

impl Recording {
    pub(super) fn apply_audio(&self, clip: &Clip) {
        #[cfg(target_os = "macos")]
        if let Some(preview) = &self.preview {
            preview.apply(clip, &self.edit);
            return;
        }
        if let Some(player) = &clip.player {
            apply_movie_gain(player, &self.edit);
        }
    }

    pub(super) fn include(&mut self, source: panels::Source) {
        toggle(&mut self.draft, source);
    }

    pub(super) fn tracks(&self) -> Vec<panels::Track> {
        self.lanes(&self.edit)
    }
    pub(super) fn export_tracks(&self) -> Vec<panels::Track> {
        self.lanes(&self.draft)
    }

    pub(super) fn waves(&self) -> [Option<timeline::Wave<'_>>; 2] {
        let mut waves = [None; 2];
        for track in self.tracks() {
            let (i, label) = match track.source {
                panels::Source::Microphone => (0, tr("Microphone")),
                panels::Source::System => (1, tr("System")),
                panels::Source::Mixed => (0, tr("Mixed audio")),
            };
            #[cfg(target_os = "macos")]
            let peaks = self
                .preview
                .as_ref()
                .and_then(|preview| preview.peaks(i))
                .unwrap_or_default();
            #[cfg(not(target_os = "macos"))]
            let peaks: &[f32] = &[];
            #[cfg(test)]
            let peaks = self
                .fixture_peaks
                .as_ref()
                .map_or(peaks, |lanes| lanes[i].as_slice());
            waves[i] = Some(timeline::Wave {
                peaks,
                level: if track.enabled {
                    f32::from(track.percent) / 100.0
                } else {
                    0.0
                },
                label,
            });
        }
        waves
    }
    fn lanes(&self, edit: &EditState) -> Vec<panels::Track> {
        #[cfg(target_os = "macos")]
        let separate = self.sources.is_some();
        #[cfg(not(target_os = "macos"))]
        let separate = false;
        #[cfg(test)]
        let separate = separate || self.fixture_peaks.is_some();
        if !separate && edit.audio_source() == Some(AudioSource::Mixed) {
            return vec![panels::Track {
                source: panels::Source::Mixed,
                enabled: edit.audio_enabled(AudioSource::Mixed).unwrap_or(false),
                percent: edit.audio_gain(AudioSource::Mic).unwrap_or(0),
            }];
        }
        edit.audio_lanes()
            .map(|l| panels::Track {
                source: match l.source {
                    AudioSource::Mic => panels::Source::Microphone,
                    AudioSource::System => panels::Source::System,
                    AudioSource::Mixed => panels::Source::Mixed,
                },
                enabled: l.enabled,
                percent: l.gain,
            })
            .collect()
    }
}

/// The movie can reproduce a common gain only. Silence it before changing
/// volume if either source would otherwise leak through the recorded mix.
fn apply_movie_gain(player: &rune::Player, edit: &EditState) {
    let mut gains = edit.audio_lanes().map(|lane| lane.effective_gain());
    let Some(gain) = gains.next() else { return };
    if gain == 0 || gains.any(|other| other != gain) {
        player.set_muted(true);
        player.set_volume(0.0);
    } else {
        player.set_volume(f32::from(gain) / 100.0);
        player.set_muted(false);
    }
}
