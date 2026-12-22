//! The native sheet stages changes until confirmation. Only the chosen
//! destination crosses the existing save-dialog and worker boundary.

use rune::{El, Tx};

use super::super::{Editor, Out, clip, export};
#[cfg(target_os = "macos")]
use std::sync::Arc;

#[cfg(target_os = "macos")]
use super::state::{DEFAULT_FILE_STEM, sanitize_file_stem};
use super::state::{ExportQuality, ExportSize, OutputSnapshot};
use super::{Recording, panels, render::translate, shell};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::controls::Paint;
#[cfg(target_os = "macos")]
use crate::screenshots::recording::{SourceKind, Sources};

impl Recording {
    pub(super) fn begin_export(&mut self) {
        self.draft.clone_from(&self.edit);
    }

    fn sizes(&self) -> impl Iterator<Item = ExportSize> {
        let [w, h] = self.dimensions;
        ExportSize::ALL
            .into_iter()
            .filter(move |s| s.long_edge().is_none_or(|edge| edge < w.max(h)))
    }

    fn resolutions(&self) -> Vec<[u32; 2]> {
        self.sizes()
            .map(|size| {
                let Some(edge) = size.long_edge() else {
                    return self.dimensions;
                };
                let [w, h] = self.dimensions;
                let ratio = f64::from(edge) / f64::from(w.max(h));
                self.dimensions
                    .map(|n| (f64::from(n) * ratio / 2.0).round().max(1.0) as u32 * 2)
            })
            .collect()
    }

    pub(super) fn pick_resolution(&mut self, index: usize) {
        let size = self.sizes().nth(index);
        if let Some(size) = size {
            self.draft.set_export_size(size);
        }
    }

    fn resolution(&self) -> usize {
        self.sizes()
            .position(|s| s == self.draft.export_size())
            .unwrap_or_default()
    }

    pub(super) fn pick_quality(&mut self, quality: panels::Quality) {
        self.draft.set_export_quality(match quality {
            panels::Quality::Low => ExportQuality::Low,
            panels::Quality::Medium => ExportQuality::Medium,
            panels::Quality::Good => ExportQuality::Good,
            panels::Quality::High => ExportQuality::High,
            panels::Quality::Maximum => ExportQuality::Maximum,
        });
    }

    fn quality(&self) -> panels::Quality {
        match self.draft.export_quality() {
            ExportQuality::Low => panels::Quality::Low,
            ExportQuality::Medium => panels::Quality::Medium,
            ExportQuality::Good => panels::Quality::Good,
            ExportQuality::High => panels::Quality::High,
            ExportQuality::Maximum => panels::Quality::Maximum,
        }
    }

    fn estimate(&self, editor: &Editor) -> u64 {
        let Some(clip) = &editor.clip else { return 0 };
        let fraction = self.draft.kept_duration_us() as f64 / self.draft.duration_us() as f64;
        let [w, h] = self.dimensions;
        let scale = self
            .draft
            .export_size()
            .long_edge()
            .map_or(1.0, |edge| f64::from(edge) / f64::from(w.max(h).max(1)));
        let quality = [0.25, 0.45, 0.7, 1.0, 1.4][self.draft.export_quality().index() as usize];
        (clip.bytes as f64 * fraction * scale * scale * quality).round() as u64
    }

    pub(in super::super) fn export_sheet(&self, p: Paint, editor: &Editor) -> Vec<El> {
        if !editor.on || self.open != Some(shell::Action::Export) {
            return Vec::new();
        }
        let resolutions = self.resolutions();
        let names: Vec<_> = resolutions
            .iter()
            .enumerate()
            .map(|(i, [w, h])| {
                let size = format!("{w} × {h}");
                if i == 0 {
                    tr_fill("Original ({})", &size)
                } else {
                    size
                }
            })
            .collect();
        let tracks = self.export_tracks();
        let [mut mic, mut system, mut mixed] = [false; 3];
        for track in &tracks {
            if !track.enabled || track.percent == 0 {
                continue;
            }
            match track.source {
                panels::Source::Microphone => mic = true,
                panels::Source::System => system = true,
                panels::Source::Mixed => mixed = true,
            }
        }
        let audio = match (mic, system, mixed) {
            (_, _, true) => tr("Mixed audio"),
            (true, true, _) => tr("Mic + system"),
            (true, false, _) => tr("Mic only"),
            (false, true, _) => tr("System only"),
            _ => tr("No audio"),
        };
        let fps = tr_fill("{} fps", &self.fps.to_string());
        let details = export_details(self.draft.kept_duration_us(), &fps, audio);
        let estimate = estimate_label(self.estimate(editor));
        let draft = panels::Export {
            resolutions: &names,
            resolution: self.resolution(),
            resolution_open: self.resolution_open,
            quality: self.quality(),
            tracks: &tracks,
            estimate: &estimate,
            details: &details,
            filename: &self.filename(),
            can_confirm: editor.saving.is_none() && editor.exporting.is_none(),
        };
        panels::export(p, draft, translate, Editor::recording_panel)
    }
}

fn export_details(duration_us: u64, fps: &str, audio: &str) -> String {
    format!(
        "MP4 · {:.2}s · {fps} · {audio}",
        duration_us as f64 / 1_000_000.0
    )
}

fn estimate_label(bytes: u64) -> String {
    if bytes == 0 {
        return "…".to_owned();
    }
    const MB: f64 = 1_000_000.0;
    let mb = bytes as f64 / MB;
    if mb < 1.0 {
        format!("~{} KB", (bytes as f64 / 1000.0).ceil().max(1.0))
    } else if mb < 1000.0 {
        format!("~{mb:.2} MB")
    } else {
        format!("~{:.1} GB", mb / 1000.0)
    }
}

fn shrink(output: &OutputSnapshot, dimensions: [u32; 2], fps: u32) -> Option<clip::Shrink> {
    let edge = output.export_size().long_edge();
    if edge.is_none() && output.export_quality() == ExportQuality::High {
        return None;
    }
    Some(clip::Shrink {
        max_edge: edge.unwrap_or(dimensions[0].max(dimensions[1])),
        quality: [0.3, 0.5, 0.6, 0.7, 1.0][output.export_quality().index() as usize],
        fps,
    })
}

fn backing_has_audio(audio_tracks: Option<u32>) -> bool {
    audio_tracks.is_some_and(|count| count > 0)
}

#[cfg(target_os = "macos")]
fn edited_movie(
    output: &OutputSnapshot,
    sources: Option<&Arc<Sources>>,
    audio_known: bool,
    backing_audio: bool,
) -> export::MovieEdit {
    let stem = sanitize_file_stem(output.file_stem(), DEFAULT_FILE_STEM);
    let guard = sources.map(|sources| sources.clone() as Arc<dyn Send + Sync>);
    let edit = export::MovieEdit::with_stem(stem)
        .backing_audio(backing_audio)
        .guard(guard);
    let source_files = sources.filter(|sources| !sources.files().is_empty());
    let tracks = match source_files {
        Some(sources) => Some(
            sources
                .files()
                .iter()
                .map(|source| {
                    let (gain, included) = if audio_known {
                        let percent = match source.kind {
                            SourceKind::Mic => output.mic_gain(),
                            SourceKind::System => output.system_gain(),
                        };
                        let gain = f32::from(percent.min(100)) / 100.0;
                        (gain, gain > 0.0)
                    } else {
                        (1.0, true)
                    };
                    match source.kind {
                        SourceKind::Mic => export::TrackEdit::microphone(
                            source.file.clone(),
                            source.offset_ms,
                            gain,
                            included,
                        ),
                        SourceKind::System => export::TrackEdit::system(
                            source.file.clone(),
                            source.offset_ms,
                            gain,
                            included,
                        ),
                    }
                })
                .collect(),
        ),
        None if audio_known => {
            // Legacy mixed fallback when no separate source tracks exist.
            let gain = f32::from(output.mic_gain().min(100)) / 100.0;
            Some(vec![export::TrackEdit::mixed(gain, gain > 0.0)])
        }
        None => None,
    };
    match tracks {
        Some(tracks) => edit.tracks(tracks),
        // Before audio metadata arrives there are no lanes yet; keep the
        // movie's soundtrack instead of treating that as a genuine mute.
        None => edit,
    }
}

impl Editor {
    pub(in super::super) fn deliver_recording(&mut self, out: Out, tx: &mut Tx) {
        let busy = self.export_busy();
        let (Some(r), Some(clip)) = (&mut self.recording, &mut self.clip) else {
            return;
        };
        if !self.on || busy || self.saving.is_some() {
            return;
        }
        // A card's immediate GPU preview has no CPU pixels for a contact
        // sheet. Never publish a blank sheet before the filmstrip upgrades.
        if matches!(out, Out::Send(_)) && !clip.frames.iter().any(|(_, shot)| !shot.rgba.is_empty())
        {
            self.note(tr("Couldn't send").to_owned(), tx);
            return;
        }
        #[cfg(target_os = "macos")]
        r.attach_visual(clip);
        r.mirror(clip);
        let edit = if matches!(out, Out::Save(_)) {
            &r.draft
        } else {
            &r.edit
        };
        let output = edit.output_snapshot();
        let shrink = shrink(&output, r.dimensions, r.fps);
        #[cfg(target_os = "macos")]
        let job = {
            let mut movie = edited_movie(
                &output,
                clip.sources.as_ref(),
                edit.audio_source().is_some(),
                backing_has_audio(clip.audio_tracks),
            );
            if let Some(source) = &clip.visual {
                movie = movie.visual(source.edit(output.visibility()));
            } else if !edit.layers.baked_only() {
                self.note(tr("Couldn't play recording").to_owned(), tx);
                return;
            }
            let mut job = export::ClipExport::edited(clip, shrink, movie);
            // Capture immutable delivery settings and source leases at dispatch.
            job.folder = Some(crate::app_settings::screenshot_settings().folder());
            job
        };
        #[cfg(not(target_os = "macos"))]
        let job = export::ClipExport::new(clip, shrink);
        self.run_export(out, true, true, tx, move |out, progress| {
            job.deliver(out, progress)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::AudioSource;
    use super::*;

    #[test]
    fn backing_audio_requires_a_known_positive_track_count() {
        assert!(!backing_has_audio(None));
        assert!(!backing_has_audio(Some(0)));
        assert!(backing_has_audio(Some(1)));
        assert!(backing_has_audio(Some(2)));
    }

    #[test]
    fn missing_audio_state_is_distinct_from_genuine_mute() {
        let early = super::super::state::EditState::new("Clip", 1_000_000, vec![], 60, None);
        assert_eq!(early.audio_source(), None);
        assert_eq!(early.output_snapshot().mic_gain(), 0);

        let mut muted = super::super::state::EditState::new(
            "Clip",
            1_000_000,
            vec![],
            60,
            Some(AudioSource::Mixed),
        );
        muted.set_audio_enabled(AudioSource::Mixed, false);
        assert_eq!(muted.audio_source(), Some(AudioSource::Mixed));
        assert_eq!(muted.output_snapshot().mic_gain(), 0);
    }

    #[test]
    fn export_details_include_selected_duration_and_estimated_size() {
        assert_eq!(
            export_details(4_500_000, "60 fps", "Mic + system"),
            "MP4 · 4.50s · 60 fps · Mic + system"
        );
        assert_eq!(estimate_label(1_230_000), "~1.23 MB");
        assert_eq!(estimate_label(820_000), "~820 KB");
        assert_eq!(estimate_label(1_340_000_000), "~1.3 GB");
        assert_eq!(estimate_label(0), "…");
    }
}
