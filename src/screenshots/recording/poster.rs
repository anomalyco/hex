//! The recording card and editor preview poster, built from frame zero and
//! media metadata captured alongside the final movie write.

use std::path::Path;

use super::super::after_capture::MoviePoster;
use super::{CapturedPoster, poster_scale};
use crate::rune_ui::screenshot_thumbnail::Taken;
use scrawl_capture::helper::FrameTimes;

/// Builds the poster from the frame and metadata captured during the write;
/// probes the final movie only when the write did not supply duration and
/// pixels (for example a video-only copy or a failed mux fallback).
pub(super) fn build_poster(
    path: &Path,
    captured: CapturedPoster,
    display_id: Option<u32>,
    screen: (f32, f32),
    capture: Option<[f32; 4]>,
) -> anyhow::Result<MoviePoster> {
    let frame = match captured.frame {
        Some(frame) => frame,
        None => scrawl_capture::helper::frames(path, FrameTimes::At(&[0]), super::super::SHARP_PX)?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("the recording has no frames"))?,
    };
    let (duration_ms, pixels, audio_tracks) =
        match (captured.duration_ms, captured.pixels, captured.audio_tracks) {
            (Some(duration_ms), Some(pixels), Some(audio_tracks)) => {
                (duration_ms, Some(pixels), audio_tracks)
            }
            (duration_ms, pixels, audio_tracks) => {
                let probe = scrawl_capture::helper::probe(path)?;
                let probe_pixels =
                    (probe.width > 0 && probe.height > 0).then_some([probe.width, probe.height]);
                (
                    duration_ms.unwrap_or(probe.duration_ms),
                    pixels.or(probe_pixels),
                    audio_tracks.unwrap_or(probe.audio_tracks),
                )
            }
        };
    let movie_pixels = pixels.unwrap_or([frame.width, frame.height]);
    let bytes = super::final_file_bytes(path);
    let sharp = super::super::sharp(frame.width, frame.height, &frame.rgba);
    let (width, height, small) = super::super::shrink(
        frame.width,
        frame.height,
        &frame.rgba,
        super::super::THUMB_PX,
    );
    let display_scale = {
        use scrawl_capture::screens;
        let displays = screens::displays();
        display_id
            .and_then(|id| displays.iter().find(|d| d.id == id))
            .map_or(2.0_f32, |d| (d.scale as f32).clamp(1.0, 3.0))
    };
    let scale = poster_scale(movie_pixels, capture, display_scale);
    Ok(MoviePoster {
        taken: Taken {
            path: path.to_path_buf(),
            width,
            height,
            rgba: small,
            sharp,
            full_size: Some(movie_pixels),
            scale,
            display_id,
            screen,
            capture,
        },
        duration_ms,
        bytes,
        audio_tracks,
    })
}
