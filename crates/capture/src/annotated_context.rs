//! Annotated frames rendered before transcription for a transcriber that
//! sends them as visual context. Uses the same transcript-free preview
//! selection the pipeline already makes while a capture is finishing.

use std::path::Path;

use crate::autocrop;
use crate::keyframes::select_keyframes;
use crate::model::{
    InteractionEvent, Keyframe, Mark, RgbaFrame, Shape, Stroke, TargetInfo, TranscriptData,
    keyframe_budget,
};
use crate::pipeline::{merge_full_keyframes, movie_frames_at};
use crate::sketch::marks_of;
use crate::windows;

/// Frames for a remote transcription request plus any full-quality source
/// frames decoded while preparing them, so the final bundle can reuse the cache.
pub(crate) struct RenderedContext {
    pub(crate) frames: Vec<(Keyframe, RgbaFrame)>,
    pub(crate) predecoded: Vec<RgbaFrame>,
}

/// Renders the annotated preview frames (ink, pins, laser, clicks and
/// background screen) that a remote transcription sends with its audio.
/// Returns empty when the capture has no screen frames.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render(
    frames: &[RgbaFrame],
    strokes: &[Stroke],
    events: &[InteractionEvent],
    flags: &[u64],
    target: &TargetInfo,
    duration_ms: u64,
    crop_settings: Option<&autocrop::Settings>,
    activity: &windows::ActivityLog,
    movie: Option<(&Path, u64)>,
) -> RenderedContext {
    if frames.is_empty() {
        return RenderedContext {
            frames: Vec::new(),
            predecoded: Vec::new(),
        };
    }
    let mut marks = marks_of(strokes);
    for (i, &t) in flags.iter().enumerate() {
        marks.push(Mark {
            id: format!("f{}", i + 1),
            strokes: Vec::new(),
            t0: t,
            t1: t,
            box_norm: [0.0, 0.0, 1.0, 1.0],
            shape: Shape::Flag,
            from: None,
            to: None,
            pin: None,
            on: None,
            description: "flagged this moment".into(),
            frame: None,
        });
    }
    let selected = select_keyframes(
        frames,
        strokes,
        &mut marks,
        events,
        &TranscriptData::default(),
        keyframe_budget(duration_ms),
    );
    if selected.is_empty() {
        return RenderedContext {
            frames: Vec::new(),
            predecoded: Vec::new(),
        };
    }
    let mut predecoded = Vec::new();
    let selected = match movie {
        Some((movie, offset_ms)) => {
            let times: Vec<u64> = selected.iter().map(|(keyframe, _)| keyframe.t).collect();
            match movie_frames_at(movie, &times, offset_ms, 0) {
                Ok(full) => {
                    predecoded = full.clone();
                    merge_full_keyframes(selected, full).0
                }
                Err(_) => selected,
            }
        }
        None => selected,
    };
    let (annotated, _) = autocrop::annotate_and_crop(
        selected,
        frames.first(),
        crop_settings,
        target,
        duration_ms,
        strokes,
        &marks,
        events,
        &activity.windows,
        &activity.cursor,
    );
    RenderedContext {
        frames: annotated,
        predecoded,
    }
}
