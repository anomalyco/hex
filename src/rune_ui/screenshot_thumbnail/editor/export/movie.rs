//! Opt-in v15 movie delivery for [`ClipExport`]: an owned edit spec with a
//! caller-safe output stem and source-track audio remixed before trim, quality
//! and size.

use std::path::PathBuf;
use std::sync::Arc;

#[cfg(target_os = "macos")]
use std::path::Path;
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_os = "macos")]
use scrawl_capture::helper::{self, MixInput};

#[cfg(target_os = "macos")]
use super::super::clip;
use super::super::clip::Shrink;
use super::super::recording::visual;
use super::ClipExport;
#[cfg(target_os = "macos")]
use super::Written;

/// Dual-source headroom matching the recorder and preview mix.
const MULTI_TRACK_HEADROOM: f32 = 0.72;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackSource {
    Microphone,
    System,
    /// The movie's own soundtrack; the recording movie itself is the remix input.
    Mixed,
}

impl TrackSource {
    fn label(self) -> &'static str {
        match self {
            Self::Microphone => "microphone",
            Self::System => "system",
            Self::Mixed => "mixed",
        }
    }
}

/// One audio source in an edited recording export.
#[derive(Clone, Debug)]
pub(crate) struct TrackEdit {
    source: TrackSource,
    file: Option<PathBuf>,
    offset_ms: i64,
    /// Effective gain on `0..=1`, before multi-track headroom.
    gain: f32,
    /// Export include switch; `false` mutes and excludes the track.
    included: bool,
}

impl TrackEdit {
    pub(crate) fn microphone(file: PathBuf, offset_ms: i64, gain: f32, included: bool) -> Self {
        Self {
            source: TrackSource::Microphone,
            file: Some(file),
            offset_ms,
            gain,
            included,
        }
    }

    pub(crate) fn system(file: PathBuf, offset_ms: i64, gain: f32, included: bool) -> Self {
        Self {
            source: TrackSource::System,
            file: Some(file),
            offset_ms,
            gain,
            included,
        }
    }

    pub(crate) fn mixed(gain: f32, included: bool) -> Self {
        Self {
            source: TrackSource::Mixed,
            file: None,
            offset_ms: 0,
            gain,
            included,
        }
    }
}

/// Owned v15 edit state for a recording export. The stem must already be safe
/// (`recording::state::sanitize_file_stem`); all source tracks, including
/// muted ones, are supplied so headroom matches preview.
pub(crate) struct MovieEdit {
    stem: String,
    visual: Option<visual::Edit>,
    /// `None` leaves the movie's own soundtrack untouched; `Some([])` is
    /// explicit silence and `Some(tracks)` rebuilds audio from those tracks.
    tracks: Option<Vec<TrackEdit>>,
    /// Whether the backing movie already carries the original soundtrack.
    /// Untouched separate-source unity may only bypass remix when it does.
    backing_audio: bool,
    _guard: Option<Arc<dyn Send + Sync>>,
}

impl MovieEdit {
    pub(crate) fn with_stem(stem: impl Into<String>) -> Self {
        Self {
            stem: stem.into(),
            visual: None,
            tracks: None,
            backing_audio: false,
            _guard: None,
        }
    }

    pub(crate) fn tracks(mut self, tracks: Vec<TrackEdit>) -> Self {
        self.tracks = Some(tracks);
        self
    }

    pub(in super::super) fn visual(mut self, visual: visual::Edit) -> Self {
        self.visual = Some(visual);
        self
    }

    pub(crate) fn backing_audio(mut self, backing_audio: bool) -> Self {
        self.backing_audio = backing_audio;
        self
    }

    pub(crate) fn guard(mut self, guard: Option<Arc<dyn Send + Sync>>) -> Self {
        self._guard = guard;
        self
    }

    fn audio_plan(&self) -> anyhow::Result<Option<Vec<PlannedInput>>> {
        self.plan_for_video(self.visual.is_some())
    }

    fn plan_for_video(&self, video_only: bool) -> anyhow::Result<Option<Vec<PlannedInput>>> {
        let Some(tracks) = &self.tracks else {
            if video_only && self.backing_audio {
                return Ok(Some(vec![PlannedInput {
                    file: None,
                    offset_ms: 0,
                    gain: 1.0,
                }]));
            }
            return Ok(None);
        };
        let separate = tracks
            .iter()
            .filter(|track| track.source != TrackSource::Mixed)
            .count();
        let headroom = if separate > 1 {
            MULTI_TRACK_HEADROOM
        } else {
            1.0
        };
        let mut active = Vec::new();
        let mut original = !tracks.is_empty();
        for track in tracks {
            anyhow::ensure!(
                track.gain.is_finite() && (0.0..=1.0).contains(&track.gain),
                "the {} audio gain must be finite and between 0 and 1",
                track.source.label()
            );
            if !track.included || track.gain == 0.0 {
                original = false;
                continue;
            }
            if track.gain != 1.0 {
                original = false;
            }
            active.push((track, track.gain * headroom));
        }
        // Untouched original audio is already in the movie: single-track unity
        // or the original 0.72 headroom for several source tracks. Separate
        // sources may only bypass when the backing movie actually has audio; a
        // silent mux-failure backing must be rebuilt from the source files.
        // A visual bake always needs its audio restored, even at unity.
        if !video_only && original && (separate == 0 || self.backing_audio) {
            return Ok(None);
        }
        if active.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let mut plan = Vec::with_capacity(active.len());
        for (track, gain) in active {
            let file = match track.source {
                TrackSource::Mixed => None,
                TrackSource::Microphone | TrackSource::System => {
                    Some(track.file.clone().ok_or_else(|| {
                        anyhow::anyhow!("the {} audio source has no file", track.source.label())
                    })?)
                }
            };
            plan.push(PlannedInput {
                file,
                offset_ms: track.offset_ms,
                gain: if gain == 0.0 { 0.0 } else { gain },
            });
        }
        Ok(Some(plan))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PlannedInput {
    /// `None` is the movie itself (the Mixed source).
    file: Option<PathBuf>,
    offset_ms: i64,
    gain: f32,
}

#[cfg(target_os = "macos")]
impl PlannedInput {
    fn resolved_file<'a>(&'a self, movie: &'a Path) -> &'a Path {
        self.file.as_deref().unwrap_or(movie)
    }
}

impl ClipExport {
    pub(crate) fn edited(
        clip: &super::super::Clip,
        shrink: Option<Shrink>,
        edit: MovieEdit,
    ) -> Self {
        let mut export = Self::capture(clip, shrink, edit.visual.is_none());
        export.edits = Some(edit);
        export
    }

    fn output_stem(&self) -> Option<&str> {
        self.edits.as_ref().map(|edit| edit.stem.as_str())
    }

    pub(in super::super) fn edited_needs_file(&self) -> anyhow::Result<bool> {
        let Some(edit) = &self.edits else {
            return Ok(false);
        };
        if edit.visual.is_some()
            || edit.audio_plan()?.is_some()
            || self.trim.is_some()
            || self.shrink.is_some()
        {
            return Ok(true);
        }
        let source = self.movie.file_stem().map(|stem| stem.to_string_lossy());
        Ok(source.as_deref() != Some(edit.stem.as_str()))
    }
}

#[cfg(target_os = "macos")]
struct PreparedSource {
    path: PathBuf,
    _scratch: Option<RemixScratch>,
}

#[cfg(target_os = "macos")]
pub(in super::super) struct RemixScratch {
    dir: PathBuf,
}

#[cfg(target_os = "macos")]
impl RemixScratch {
    pub(in super::super) fn new() -> anyhow::Result<(Self, PathBuf)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = super::scratch();
        std::fs::create_dir_all(&base)?;
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!(".hex-remix-{}-{n}", std::process::id()));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&dir) {
                Ok(()) => return Ok((Self { dir: dir.clone() }, dir.join("remix.mp4"))),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for RemixScratch {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.dir)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not clean up recording remix scratch");
        }
    }
}

#[cfg(target_os = "macos")]
impl ClipExport {
    fn prepare_edited(&self) -> anyhow::Result<PreparedSource> {
        let edit = self
            .edits
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("the recording export has no edit state"))?;
        let plan = edit.audio_plan()?;
        if edit.visual.is_none() && plan.is_none() {
            return Ok(PreparedSource {
                path: self.movie.clone(),
                _scratch: None,
            });
        }
        let (scratch, out) = RemixScratch::new()?;
        // Bake on the untrimmed clean clock. The existing span writer applies
        // trim, size and quality only after the audio is back on that clock.
        let video = if let Some(visual) = &edit.visual {
            let video = scratch.dir.join("video.mp4");
            visual.bake(&self.movie, &video)?;
            if plan.as_ref().is_none_or(Vec::is_empty) {
                return Ok(PreparedSource {
                    path: video,
                    _scratch: Some(scratch),
                });
            }
            video
        } else {
            self.movie.clone()
        };
        let plan = plan.unwrap_or_default();
        let inputs: Vec<MixInput<'_>> = plan
            .iter()
            .map(|input| MixInput {
                file: input.resolved_file(&self.movie),
                offset_ms: input.offset_ms,
                gain: input.gain,
            })
            .collect();
        helper::remix(&video, &inputs, &out)?;
        anyhow::ensure!(out.is_file(), "the remixed movie was not written");
        crate::screenshots::save::restrict_to_owner(&out)?;
        Ok(PreparedSource {
            path: out,
            _scratch: Some(scratch),
        })
    }

    pub(super) fn rendered_sheet(&self, movie: &Path) -> anyhow::Result<Option<ContactSheet>> {
        if self.edits.as_ref().is_none_or(|edit| edit.visual.is_none()) {
            return Ok(None);
        }
        // The editor can still be displaying a different proxy when Send
        // starts. Sample only the completed, trimmed export for its sheet.
        let times = std::array::from_fn::<_, 4, _>(|i| self.length_ms * i as u64 / 4);
        let frames = helper::frames(movie, helper::FrameTimes::At(&times), clip::FRAME_PX)?;
        let frames: Vec<_> = frames
            .iter()
            .map(|frame| ([frame.width, frame.height], frame.rgba.as_slice()))
            .collect();
        clip::sheet_pixels(&frames)
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("the export has no frames"))
    }

    fn write_prepared_to_new(
        &self,
        prepared: &PreparedSource,
        folder: &Path,
        stem: &str,
        progress: &mut dyn FnMut(f64),
    ) -> anyhow::Result<PathBuf> {
        std::fs::create_dir_all(folder)?;
        let staging = staging_path(folder);
        let partial = staging_partial(&staging);
        if let Err(error) =
            clip::write_span(&prepared.path, self.trim, self.shrink, &staging, progress)
        {
            let _ = std::fs::remove_file(&staging);
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
        for copy in 1u64.. {
            let candidate = candidate_path(folder, stem, copy);
            match publish_exclusive(&staging, &candidate) {
                Ok(()) => return Ok(candidate),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    let _ = std::fs::remove_file(&staging);
                    let _ = std::fs::remove_file(&partial);
                    return Err(error.into());
                }
            }
        }
        unreachable!()
    }

    pub(super) fn write_edited(
        &self,
        out: &Path,
        progress: &mut dyn FnMut(f64),
    ) -> anyhow::Result<()> {
        let prepared = self.prepare_edited()?;
        clip::write_span(&prepared.path, self.trim, self.shrink, out, progress)
    }

    pub(super) fn written_edited(&self, progress: &mut dyn FnMut(f64)) -> anyhow::Result<Written> {
        if !self.edited_needs_file()? {
            return Ok(Written {
                path: self.movie.clone(),
                scratch: false,
            });
        }
        let prepared = self.prepare_edited()?;
        let stem = self
            .output_stem()
            .ok_or_else(|| anyhow::anyhow!("the recording export has no output name"))?;
        let folder = super::scratch();
        let path = self.write_prepared_to_new(&prepared, &folder, stem, progress)?;
        Ok(Written {
            path,
            scratch: true,
        })
    }

    pub(super) fn sent_movie_edited(
        &self,
        progress: &mut dyn FnMut(f64),
    ) -> anyhow::Result<PathBuf> {
        anyhow::ensure!(
            self.edits.is_some(),
            "the recording export has no edit state"
        );
        if !self.edited_needs_file()? && !self.private_source() {
            anyhow::ensure!(self.movie.is_file(), "the recording is no longer available");
            return Ok(self.movie.clone());
        }
        let prepared = self.prepare_edited()?;
        let folder = self
            .folder
            .clone()
            .unwrap_or_else(|| crate::app_settings::screenshot_settings().folder());
        let stem = self
            .output_stem()
            .ok_or_else(|| anyhow::anyhow!("the recording export has no output name"))?;
        self.write_prepared_to_new(&prepared, &folder, stem, progress)
    }
}

type ContactSheet = (u32, u32, Vec<u8>);

#[cfg(target_os = "macos")]
fn staging_path(folder: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(".hex-movie-{}-{n}.partial.mp4", std::process::id()));
        if !path.exists() && !staging_partial(&path).exists() {
            return path;
        }
    }
}

#[cfg(target_os = "macos")]
fn staging_partial(staging: &Path) -> PathBuf {
    let name = staging
        .file_name()
        .map_or_else(|| "export".into(), |name| name.to_string_lossy());
    staging.with_file_name(format!(".partial-{name}"))
}

#[cfg(target_os = "macos")]
fn candidate_path(folder: &Path, stem: &str, copy: u64) -> PathBuf {
    if copy <= 1 {
        folder.join(format!("{stem}.mp4"))
    } else {
        folder.join(format!("{stem} ({copy}).mp4"))
    }
}

/// macOS's no-replace rename also works on destinations without hard links.
#[cfg(target_os = "macos")]
fn publish_exclusive(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::io::ErrorKind;
    use std::os::unix::ffi::OsStrExt;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())
        .map_err(|error| std::io::Error::new(ErrorKind::InvalidInput, error))?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())
        .map_err(|error| std::io::Error::new(ErrorKind::InvalidInput, error))?;
    // SAFETY: both C strings live for the call; RENAME_EXCL refuses collisions.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::super::super::{Clip, Out};
    use super::*;

    #[test]
    fn visibility_video_only_bake_restores_unity_audio_and_respects_mute() {
        let separate = MovieEdit::with_stem("Clip")
            .backing_audio(true)
            .tracks(vec![
                TrackEdit::microphone("mic.wav".into(), -50, 1.0, true),
                TrackEdit::system("system.m4a".into(), 125, 1.0, true),
            ]);
        assert!(separate.audio_plan().unwrap().is_none());
        let inputs = separate.plan_for_video(true).unwrap().unwrap();
        assert_eq!(inputs.len(), 2);
        assert_eq!([inputs[0].offset_ms, inputs[1].offset_ms], [-50, 125]);
        assert!(
            inputs
                .iter()
                .all(|input| input.gain == MULTI_TRACK_HEADROOM)
        );

        let mixed = MovieEdit::with_stem("Clip").tracks(vec![TrackEdit::mixed(1.0, true)]);
        let inputs = mixed.plan_for_video(true).unwrap().unwrap();
        assert_eq!(
            inputs[0].resolved_file(Path::new("movie.mp4")),
            Path::new("movie.mp4")
        );
        let muted = MovieEdit::with_stem("Clip").tracks(vec![TrackEdit::mixed(1.0, false)]);
        assert!(muted.plan_for_video(true).unwrap().unwrap().is_empty());
    }

    #[test]
    fn original_audio_bypasses_remix_for_unity_and_multi_track() {
        assert!(
            MovieEdit::with_stem("Name").audio_plan().unwrap().is_none(),
            "no tracks leaves the movie soundtrack untouched"
        );
        let bypass = |tracks| {
            MovieEdit::with_stem("Name")
                .backing_audio(true)
                .tracks(tracks)
        };
        assert!(
            bypass(vec![TrackEdit::microphone(
                PathBuf::from("/tmp/mic.wav"),
                -140,
                1.0,
                true,
            )])
            .audio_plan()
            .unwrap()
            .is_none(),
            "single-track unity is already in the movie"
        );
        assert!(
            bypass(vec![
                TrackEdit::microphone(PathBuf::from("/tmp/mic.wav"), -140, 1.0, true),
                TrackEdit::system(PathBuf::from("/tmp/system.m4a"), 25, 1.0, true),
            ])
            .audio_plan()
            .unwrap()
            .is_none(),
            "untouched multi-track already has the original 0.72 headroom"
        );
        assert!(
            MovieEdit::with_stem("Name")
                .backing_audio(false)
                .tracks(vec![TrackEdit::mixed(1.0, true)])
                .audio_plan()
                .unwrap()
                .is_none(),
            "mixed unity keeps the movie soundtrack even without backing audio"
        );
    }

    #[test]
    fn silent_backing_with_sources_rebuilds_untouched_audio() {
        let tracks = vec![
            TrackEdit::microphone(PathBuf::from("/tmp/mic.wav"), -140, 1.0, true),
            TrackEdit::system(PathBuf::from("/tmp/system.m4a"), 25, 1.0, true),
        ];
        assert!(
            MovieEdit::with_stem("Name")
                .backing_audio(true)
                .tracks(tracks.clone())
                .audio_plan()
                .unwrap()
                .is_none(),
            "backing with original audio may bypass"
        );
        let rebuilt = MovieEdit::with_stem("Name")
            .backing_audio(false)
            .tracks(tracks)
            .audio_plan()
            .unwrap()
            .expect("silent backing must rebuild from sources");
        assert_eq!(rebuilt.len(), 2);
        assert_eq!(rebuilt[0].file.as_deref(), Some(Path::new("/tmp/mic.wav")));
        assert_eq!(rebuilt[0].offset_ms, -140);
        assert!(
            (rebuilt[0].gain - 0.72).abs() < 1e-6,
            "{:?}",
            rebuilt[0].gain
        );
        assert_eq!(
            rebuilt[1].file.as_deref(),
            Some(Path::new("/tmp/system.m4a"))
        );
        assert_eq!(rebuilt[1].offset_ms, 25);
        assert!(
            (rebuilt[1].gain - 0.72).abs() < 1e-6,
            "{:?}",
            rebuilt[1].gain
        );

        let single = MovieEdit::with_stem("Name")
            .backing_audio(false)
            .tracks(vec![TrackEdit::microphone(
                PathBuf::from("/tmp/mic.wav"),
                0,
                1.0,
                true,
            )])
            .audio_plan()
            .unwrap()
            .unwrap();
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].gain, 1.0);
        assert!(
            MovieEdit::with_stem("Name")
                .backing_audio(false)
                .tracks(vec![TrackEdit::mixed(1.0, true)])
                .audio_plan()
                .unwrap()
                .is_none(),
            "legacy mixed fallback keeps its bypass semantics"
        );
    }

    #[test]
    fn edited_audio_applies_gains_headroom_before_muting_offsets_and_include() {
        let plan = MovieEdit::with_stem("Name")
            .tracks(vec![
                TrackEdit::microphone(PathBuf::from("/tmp/mic.wav"), -140, 0.5, true),
                TrackEdit::system(PathBuf::from("/tmp/system.m4a"), 25, 0.8, true),
            ])
            .audio_plan()
            .unwrap()
            .unwrap();
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].file.as_deref(), Some(Path::new("/tmp/mic.wav")));
        assert_eq!(plan[0].offset_ms, -140);
        assert!((plan[0].gain - 0.36).abs() < 1e-6, "{:?}", plan[0].gain);
        assert_eq!(plan[1].offset_ms, 25);
        assert!((plan[1].gain - 0.576).abs() < 1e-6, "{:?}", plan[1].gain);

        let single = MovieEdit::with_stem("Name")
            .tracks(vec![
                TrackEdit::microphone(PathBuf::from("/tmp/mic.wav"), 0, 1.0, true),
                TrackEdit::system(PathBuf::from("/tmp/system.m4a"), 0, 1.0, false),
            ])
            .audio_plan()
            .unwrap()
            .unwrap();
        assert_eq!(single.len(), 1);
        assert!(
            (single[0].gain - 0.72).abs() < 1e-6,
            "preview headroom counts source tracks before muting"
        );
        assert_eq!(single[0].file.as_deref(), Some(Path::new("/tmp/mic.wav")));

        let mixed = MovieEdit::with_stem("Name")
            .tracks(vec![TrackEdit::mixed(0.5, true)])
            .audio_plan()
            .unwrap()
            .unwrap();
        assert_eq!(mixed.len(), 1);
        assert_eq!(mixed[0].file, None, "Mixed is the movie itself");
        assert_eq!(mixed[0].gain, 0.5);

        assert!(
            MovieEdit::with_stem("Name")
                .tracks(Vec::new())
                .audio_plan()
                .unwrap()
                .unwrap()
                .is_empty(),
            "an explicit empty track set is silence"
        );
        for tracks in [
            vec![TrackEdit::mixed(1.0, false)],
            vec![TrackEdit::microphone(
                PathBuf::from("/tmp/mic.wav"),
                0,
                1.0,
                false,
            )],
            vec![TrackEdit::mixed(0.0, true)],
        ] {
            let silent = MovieEdit::with_stem("Name")
                .tracks(tracks)
                .audio_plan()
                .unwrap()
                .unwrap();
            assert!(silent.is_empty(), "no audible tracks remixes to silence");
        }
    }

    #[test]
    fn invalid_track_gains_and_missing_files_are_rejected() {
        for gain in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
            assert!(
                MovieEdit::with_stem("Name")
                    .tracks(vec![TrackEdit::microphone(
                        PathBuf::from("/tmp/mic.wav"),
                        0,
                        gain,
                        true,
                    )])
                    .audio_plan()
                    .is_err(),
                "{gain}"
            );
        }
        let missing = MovieEdit {
            stem: "Name".into(),
            visual: None,
            tracks: Some(vec![TrackEdit {
                source: TrackSource::Microphone,
                file: None,
                offset_ms: 0,
                gain: 0.5,
                included: true,
            }]),
            backing_audio: false,
            _guard: None,
        };
        assert!(missing.audio_plan().is_err());
    }

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "hex-export-movie-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn legacy_new_has_no_edit_state_and_builder_keeps_words_and_sheet() {
        use crate::rune_ui::screenshot_thumbnail::editor::clip::Word;
        let base = temp_dir("legacy");
        let source = base.join("source.mp4");
        std::fs::write(&source, b"movie").unwrap();
        let words = vec![
            Word {
                t0: 100,
                t1: 200,
                text: "inside".into(),
            },
            Word {
                t0: 900,
                t1: 1_000,
                text: "outside".into(),
            },
        ];
        let mut clip = Clip::new(source, 2_000, Vec::new(), words);
        clip.trim = [0, 500];
        let legacy = ClipExport::new(&clip, None);
        assert!(legacy.edits.is_none());
        let edited = ClipExport::edited(
            &clip,
            None,
            MovieEdit::with_stem("Edited").tracks(vec![TrackEdit::mixed(1.0, true)]),
        );
        assert_eq!(edited.output_stem(), Some("Edited"));
        assert_eq!(edited.words, legacy.words);
        assert_eq!(edited.words, "inside");
        assert_eq!(edited.length_ms, legacy.length_ms);
        assert_eq!(edited.sheet, legacy.sheet);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn send_never_overwrites_the_edited_stem() {
        let base = temp_dir("durable");
        let source = base.join("source.mp4");
        let folder = base.join("exports");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&source, b"new movie").unwrap();
        let existing = folder.join("Evil-Name.mp4");
        std::fs::write(&existing, b"keep me").unwrap();
        let clip = Clip::new(source, 1_000, Vec::new(), Vec::new());
        let mut job = ClipExport::edited(
            &clip,
            None,
            MovieEdit::with_stem("Evil-Name").tracks(vec![TrackEdit::mixed(1.0, true)]),
        );
        job.folder = Some(folder.clone());
        let sent = job.sent_movie(&mut |_| {}).unwrap();
        assert_eq!(sent, folder.join("Evil-Name (2).mp4"));
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");
        assert_eq!(std::fs::read(&sent).unwrap(), b"new movie");
        let next = job.sent_movie(&mut |_| {}).unwrap();
        assert_eq!(next, folder.join("Evil-Name (3).mp4"));
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn save_refuses_to_replace_the_source_movie() {
        let base = temp_dir("alias");
        let source = base.join("source.mp4");
        std::fs::write(&source, b"original").unwrap();
        let clip = Clip::new(source.clone(), 1_000, Vec::new(), Vec::new());
        let job = ClipExport::edited(
            &clip,
            None,
            MovieEdit::with_stem("source").tracks(vec![TrackEdit::mixed(1.0, true)]),
        );
        let error = job
            .deliver(&Out::Save(source.clone()), &mut |_| {})
            .unwrap_err();
        assert!(error.to_string().contains("source movie"), "{error}");
        assert_eq!(std::fs::read(&source).unwrap(), b"original");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn failed_send_leaves_no_staging_and_remix_scratch_cleans_on_drop() {
        let base = temp_dir("cleanup");
        let folder = base.join("exports");
        std::fs::create_dir_all(&folder).unwrap();
        let missing = base.join("missing.mp4");
        let clip = Clip::new(missing, 1_000, Vec::new(), Vec::new());
        let mut job = ClipExport::edited(
            &clip,
            None,
            MovieEdit::with_stem("Missing").tracks(vec![TrackEdit::mixed(1.0, true)]),
        );
        job.folder = Some(folder.clone());
        assert!(job.sent_movie(&mut |_| {}).is_err());
        assert_eq!(
            std::fs::read_dir(&folder).unwrap().count(),
            0,
            "no staging file remains after failure"
        );

        let (scratch, out) = RemixScratch::new().unwrap();
        std::fs::write(&out, b"partial remix").unwrap();
        let dir = out.parent().unwrap().to_path_buf();
        assert!(dir.is_dir());
        drop(scratch);
        assert!(!dir.exists(), "remix scratch is removed on drop");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn exclusive_publish_refuses_an_existing_destination() {
        let base = temp_dir("publish");
        let from = base.join("from.mp4");
        let to = base.join("to.mp4");
        std::fs::write(&from, b"new").unwrap();
        std::fs::write(&to, b"old").unwrap();
        let error = publish_exclusive(&from, &to).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&to).unwrap(), b"old");
        assert_eq!(std::fs::read(&from).unwrap(), b"new");
        let fresh = base.join("fresh.mp4");
        publish_exclusive(&from, &fresh).unwrap();
        assert_eq!(std::fs::read(&fresh).unwrap(), b"new");
        assert!(!from.exists());
        std::fs::remove_dir_all(base).unwrap();
    }
}
