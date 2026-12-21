//! Visual private sources kept beside audio under the same lease/archive
//! entry. Audio consumers iterate `Sources::files()` only; editor and
//! compositor wiring reads these through `Sources::visual()`.
//!
//! `VisualSources::validated` is the shared strict lookup for delivery and the
//! editor: it parses `effects.json` as a `Timeline`, validates it, and only
//! returns visual layers when there are real visual events to bake.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use scrawl_capture::hud_fx::{Timeline, Visibility};

use super::ValidatedEffects;
use crate::history::captures::RecordingSourceKind;

/// Which private visual asset a source file holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum VisualKind {
    Clean,
    Camera,
    Effects,
}

impl VisualKind {
    pub(super) const fn storage_kind(self) -> RecordingSourceKind {
        match self {
            Self::Clean => RecordingSourceKind::Clean,
            Self::Camera => RecordingSourceKind::Camera,
            Self::Effects => RecordingSourceKind::Effects,
        }
    }

    pub(super) const fn stem(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Camera => "camera",
            Self::Effects => "effects",
        }
    }

    pub(super) const fn default_extension(self) -> &'static str {
        match self {
            Self::Clean => "mp4",
            Self::Camera => "mov",
            Self::Effects => "json",
        }
    }

    const fn slot(self) -> usize {
        match self {
            Self::Clean => 0,
            Self::Camera => 1,
            Self::Effects => 2,
        }
    }

    const fn allows_offset(self, offset_ms: i64) -> bool {
        match self {
            Self::Clean | Self::Effects => offset_ms == 0,
            Self::Camera => true,
        }
    }
}

/// One privately owned visual source and its signed movie-relative offset in
/// milliseconds. Clean and Effects sit at zero on the clean-movie clock;
/// Camera may start before or after it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct VisualSourceFile {
    pub(crate) file: PathBuf,
    pub(crate) kind: VisualKind,
    pub(crate) offset_ms: i64,
}

/// Visual sources owned by a [`super::Sources`] lease.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct VisualSources {
    files: Vec<VisualSourceFile>,
}

/// Clears an empty camera track so a take without active camera spans behaves
/// like a recording without a camera layer: it never requires, retains, or
/// composites a camera source.
pub(crate) fn normalize_empty_camera(timeline: &mut Timeline) {
    if timeline
        .camera
        .as_ref()
        .is_some_and(|track| track.spans.is_empty())
    {
        timeline.camera = None;
    }
}

/// Rounds a signed host-clock difference to milliseconds, half away from zero,
/// matching the camera worker's offset contract.
pub(crate) fn offset_ms_rounded(start_ns: u64, origin_ns: u64) -> i64 {
    let delta = i128::from(start_ns) - i128::from(origin_ns);
    let magnitude = delta.unsigned_abs();
    let rounded = i128::try_from((magnitude + 500_000) / 1_000_000).unwrap_or(i128::MAX);
    let signed = if delta < 0 { -rounded } else { rounded };
    i64::try_from(signed).unwrap_or(if signed < 0 { i64::MIN } else { i64::MAX })
}

/// Strictly validated visual layers for an initial bake or an editor re-bake.
#[derive(Clone, Debug)]
pub(crate) struct ValidatedVisuals {
    pub(crate) clean: PathBuf,
    pub(crate) camera: Option<PathBuf>,
    pub(crate) effects: PathBuf,
    pub(crate) timeline: Timeline,
    pub(crate) visibility: Visibility,
}

impl ValidatedVisuals {
    /// The camera movie's signed offset from the clean movie clock, derived
    /// once from the already-validated timeline metadata.
    pub(crate) fn camera_offset_ms(&self) -> Option<i64> {
        let camera = self.timeline.camera.as_ref()?;
        Some(offset_ms_rounded(
            camera.start_ns,
            self.timeline.clean_start_ns,
        ))
    }
}

impl VisualSources {
    pub(crate) fn from_files(files: Vec<VisualSourceFile>) -> Self {
        Self { files }
    }

    pub(crate) fn files(&self) -> &[VisualSourceFile] {
        &self.files
    }

    /// Looks up a visual layer by kind for clean-source and visibility decisions.
    pub(crate) fn file(&self, kind: VisualKind) -> Option<&VisualSourceFile> {
        self.files.iter().find(|file| file.kind == kind)
    }

    /// Validates the visual layers strictly for delivery and the editor. A
    /// missing `effects.json` is `None`. A valid timeline always returns its
    /// clean-movie origin; `visuals` is `None` when there are no visual events
    /// to bake, so callers never retain or bake a clean copy for an unanimated
    /// recording.
    pub(crate) fn validated(&self) -> anyhow::Result<Option<ValidatedEffects>> {
        let Some(effects) = self.file(VisualKind::Effects) else {
            return Ok(None);
        };
        if effects.offset_ms != 0 {
            return Err(anyhow::anyhow!("recording effects timeline is invalid"));
        }
        let mut timeline = validate_effects_timeline(&effects.file)?;
        normalize_empty_camera(&mut timeline);
        let clean_start_ns = timeline.clean_start_ns;
        let visibility = initial_visibility(&timeline);
        if visibility.is_clean() {
            return Ok(Some(ValidatedEffects {
                clean_start_ns,
                visuals: None,
            }));
        }
        let clean = self
            .file(VisualKind::Clean)
            .filter(|file| file.offset_ms == 0 && is_regular_file(&file.file))
            .ok_or_else(|| anyhow::anyhow!("recording clean source is unavailable"))?;
        let camera = match &timeline.camera {
            Some(_) => {
                let camera = self
                    .file(VisualKind::Camera)
                    .filter(|file| is_regular_file(&file.file))
                    .ok_or_else(|| anyhow::anyhow!("recording camera source is unavailable"))?;
                Some(camera.file.clone())
            }
            None => None,
        };
        Ok(Some(ValidatedEffects {
            clean_start_ns,
            visuals: Some(ValidatedVisuals {
                clean: clean.file.clone(),
                camera,
                effects: effects.file.clone(),
                timeline,
                visibility,
            }),
        }))
    }
}

fn validate_effects_timeline(path: &Path) -> anyhow::Result<Timeline> {
    let meta = fs::symlink_metadata(path)
        .map_err(|_| anyhow::anyhow!("recording effects timeline is unavailable"))?;
    if !meta.file_type().is_file() {
        return Err(anyhow::anyhow!(
            "recording effects timeline is not a regular file"
        ));
    }
    let bytes =
        fs::read(path).map_err(|_| anyhow::anyhow!("recording effects timeline is unreadable"))?;
    let timeline: Timeline = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("recording effects timeline is invalid"))?;
    timeline
        .validate()
        .map_err(|_| anyhow::anyhow!("recording effects timeline is invalid"))?;
    Ok(timeline)
}

/// The initial delivery bakes every captured visual layer; empty layers do
/// not need to be baked. A nonempty timeline camera track requires its
/// separate source; an empty camera track is normalized away beforehand.
fn initial_visibility(timeline: &Timeline) -> Visibility {
    Visibility::new(
        timeline.camera.is_some(),
        !timeline.effects.strokes.is_empty(),
        !timeline.effects.clicks.is_empty(),
        !timeline.effects.keys.is_empty(),
    )
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

/// Rejects duplicate visual kinds, nonzero Clean/Effects offsets, and a total
/// source count above the existing per-entry cap.
pub(super) fn validate_inputs(audio_count: usize, visuals: &[VisualSourceFile]) -> io::Result<()> {
    if audio_count.saturating_add(visuals.len()) > RecordingSourceKind::MAX_FILES_PER_ENTRY {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "private recording sources have an invalid file count",
        ));
    }
    let mut seen = [false; 3];
    for visual in visuals {
        if !visual.kind.allows_offset(visual.offset_ms) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "private recording sources have an invalid visual offset",
            ));
        }
        if std::mem::replace(&mut seen[visual.kind.slot()], true) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "private recording sources allow one clean, camera, and effects file",
            ));
        }
    }
    Ok(())
}
