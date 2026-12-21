//! Recording video compositor: public `effects.json` contract and the macOS bake entry point.
//!
//! [`Timeline`] is the versioned, self-contained effects file shared by capture, delivery and
//! the editor. [`bake`] composites the clean movie with the selected [`Visibility`] mask into a
//! video-only MP4; audio is always muxed by delivery. The caller must pass clean sources, never a
//! previously baked movie.

mod types;
pub use types::*;

#[cfg(test)]
mod tests;

use std::path::Path;

/// Composites `clean` (a clean recording movie, never a baked output) with `timeline` layers
/// selected by `visibility` into a video-only MP4 at `output`.
///
/// `camera` is the separate time-synced `camera.mov` when `timeline.camera` is present; it must
/// be `None` otherwise. The output path must not exist. Frames keep the clean movie's exact
/// presentation timestamps and duration (including VFR); disabled layers bypass drawing so the
/// clean picture is copied exactly before encoding.
///
/// # Errors
///
/// Returns an error for invalid timelines, missing/aliased inputs, an existing output, helper
/// failures, or an encoder error. Partial and scratch files are removed on failure.
#[cfg(target_os = "macos")]
pub fn bake(
    clean: &Path,
    camera: Option<&Path>,
    timeline: &Timeline,
    visibility: Visibility,
    output: &Path,
) -> anyhow::Result<()> {
    timeline.validate()?;
    crate::helper::hud_fx::bake(clean, camera, timeline, visibility, output)
}

/// Non-macOS builds share the pure serde contract but the AVFoundation compositor is macOS-only.
#[cfg(not(target_os = "macos"))]
pub fn bake(
    clean: &Path,
    camera: Option<&Path>,
    timeline: &Timeline,
    visibility: Visibility,
    output: &Path,
) -> anyhow::Result<()> {
    let _ = (clean, camera, timeline, visibility, output);
    anyhow::bail!("recording compositing is only available on macOS")
}
