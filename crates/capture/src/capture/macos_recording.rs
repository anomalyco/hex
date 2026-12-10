//! macOS `capture_core` recording setup, plan sizing, and finishing wait.

use std::path::PathBuf;

use screencapturekit::shareable_content::SCShareableContent;

use super::{MovieCodec, MovieQuality};
use crate::log::scrawl_log;
use crate::model::{CaptureMode, TargetInfo};

const RECORDING_FPS: u32 = 60;
const SYSTEM_AUDIO_FILE: &str = "system.m4a";

/// A stopped screen recording whose movie the core is still finishing.
pub(crate) struct FinishingMovie {
    pub(super) finishing: capture_core::Finishing,
    /// The frames' clock's zero on the host clock.
    pub(super) started_host: capture_core::HostTime,
    pub(super) hint_ms: u64,
}

impl FinishingMovie {
    /// When the recording started on the frames' clock: the movie starts at its first frame,
    /// a little later.
    pub(crate) fn offset_hint_ms(&self) -> u64 {
        self.hint_ms
    }

    /// Blocks until the movie is finished (the core bounds this). Returns when its first frame
    /// was shown on the frames' clock, or `None` when finishing the video source failed or was
    /// lost. Non-fatal ancillary errors (`system.m4a` or `capture.json`) are logged while keeping
    /// the valid `recording.mp4`.
    pub(crate) fn wait(self) -> Option<u64> {
        let finished = match self.finishing.wait() {
            Ok(finished) => finished,
            Err(error) => {
                scrawl_log(format!("The screen recording was lost: {error}"));
                return None;
            }
        };
        for error in &finished.errors {
            scrawl_log(format!(
                "The screen recording had an ancillary error: {error}"
            ));
        }
        let source = finished.manifest.sources.first()?;
        if let Some(error) = &source.error {
            scrawl_log(format!(
                "The screen recording finished with an error: {error}"
            ));
            return None;
        }
        Some(offset_ms(self.started_host, source.start_ns))
    }
}

/// Milliseconds from `started` to `at_ns` on the host clock, rounded: where a host time falls on
/// the frames' clock. Zero for a time before it.
pub(super) fn offset_ms(started: capture_core::HostTime, at_ns: u64) -> u64 {
    at_ns
        .saturating_sub(started.as_nanos())
        .saturating_add(500_000)
        / 1_000_000
}

/// What a capture of `target` records: its window, else its display (or the first one), as the
/// area for a region.
fn recording_source(
    content: &SCShareableContent,
    target: &TargetInfo,
    region_rect: [f64; 4],
) -> Result<capture_core::Source, String> {
    let windows: Vec<u32> = content.windows().iter().map(|w| w.window_id()).collect();
    let displays: Vec<u32> = content.displays().iter().map(|d| d.display_id()).collect();
    source_among(target, region_rect, &windows, &displays)
}

/// [`recording_source`] among the `windows` and `displays` there are to record. A window that
/// has closed since it was picked is an error: recording the display behind it instead would
/// film everything else on the screen.
pub(super) fn source_among(
    target: &TargetInfo,
    region_rect: [f64; 4],
    windows: &[u32],
    displays: &[u32],
) -> Result<capture_core::Source, String> {
    if let Some(window_id) = target.window_id {
        if windows.contains(&window_id) {
            return Ok(capture_core::Source::Window(window_id));
        }
        return Err(
            "The window closed before the recording started, so nothing was recorded".to_owned(),
        );
    }
    let display = displays
        .iter()
        .find(|id| **id == target.display_id)
        .or_else(|| displays.first())
        .copied()
        .ok_or_else(|| "the selected display is no longer available".to_owned())?;
    if target.mode != CaptureMode::Region {
        return Ok(capture_core::Source::Display(display));
    }
    let [x, y, width, height] = region_rect;
    Ok(capture_core::Source::Region {
        display,
        rect: capture_core::Rect {
            x,
            y,
            width,
            height,
        },
    })
}

/// Full-screen captures get auto-cropped to a window or region afterwards (`scrawl autocrop`),
/// so they need enough pixels for a crop to a quarter of the screen to stay sharp.
pub(super) fn recording_long_edge(mode: CaptureMode) -> u32 {
    if mode == CaptureMode::Display {
        2560
    } else {
        1280
    }
}

/// The movie's size, encoder, and frame rate: compact H.264 for agents at
/// [`RECORDING_FPS`], or the codec, size, frame rate, and quality asked.
/// `points` is the source's size in points.
pub(super) fn recording_plan(
    source: capture_core::Source,
    mode: CaptureMode,
    points: (f64, f64),
    quality: MovieQuality,
) -> (capture_core::SourcePlan, u32) {
    match quality {
        MovieQuality::Compact => (
            capture_core::SourcePlan {
                source,
                long_edge: Some(recording_long_edge(mode)),
                encoder: capture_core::Encoder::System,
                quality: capture_core::HEVC_QUALITY,
            },
            RECORDING_FPS,
        ),
        MovieQuality::Full(size) => (
            capture_core::SourcePlan {
                source,
                long_edge: size.long_edge_for(points),
                encoder: match size.codec {
                    MovieCodec::H264 => capture_core::Encoder::H264,
                    MovieCodec::Hevc => capture_core::Encoder::Hevc,
                },
                quality: f64::from(size.quality.min(100)) / 100.0,
            },
            size.fps.clamp(1, RECORDING_FPS),
        ),
    }
}

/// Starts recording `target` into `path` (`recording.mp4` in its bundle).
pub(super) fn start_recording(
    content: &SCShareableContent,
    target: &TargetInfo,
    region_rect: [f64; 4],
    path: PathBuf,
    exclude: capture_core::Exclusions,
    quality: MovieQuality,
) -> Result<(capture_core::Recording, PathBuf), String> {
    let source = recording_source(content, target, region_rect).inspect_err(|error| {
        scrawl_log(format!("Could not start the screen recording: {error}"));
    })?;
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err("invalid recording output path".to_owned());
    };
    let points = match source {
        capture_core::Source::Region { rect, .. } => (rect.width, rect.height),
        _ => (target.frame.width, target.frame.height),
    };
    let (source, fps) = recording_plan(source, target.mode, points, quality);
    let system_audio = matches!(quality, MovieQuality::Full(size) if size.system_audio);
    let plan = capture_core::Plan {
        sources: vec![source],
        cursor: capture_core::CursorDrawing::Baked,
        audio: capture_core::AudioPlan {
            system: system_audio,
            ..capture_core::AudioPlan::default()
        },
        exclude,
        fps,
        dir: dir.to_path_buf(),
        names: capture_core::Names {
            videos: vec![name.to_string_lossy().into_owned()],
            system_audio: system_audio.then(|| SYSTEM_AUDIO_FILE.to_owned()),
            ..capture_core::Names::default()
        },
    };
    match capture_core::Recorder::start(plan) {
        Ok(recording) => Ok((recording, path)),
        Err(error) => {
            let message = format!("Could not start the screen recording: {error}");
            scrawl_log(&message);
            Err(message)
        }
    }
}
