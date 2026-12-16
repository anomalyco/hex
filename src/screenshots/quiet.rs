//! Silent, single-frame window capture for dictation context.
//!
//! This deliberately does not call the interactive Screenshots `take` path:
//! no picker, permission prompt, thumbnail, file, clipboard write, or History
//! entry is involved. The returned JPEG exists only in its caller's memory.

use std::sync::Once;

use crate::dictation::attachment::{ImageAttachment, encode_jpeg};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureError {
    /// There is no frontmost visible layer-zero window to capture.
    Empty,
    PermissionDenied,
    Failed,
}

/// Registers this app with macOS so its Screen Recording prompt and settings
/// entry can appear, at most once per process. A grant never calls this; the
/// Console card asks only when the watched read says Screen Recording is off.
pub(crate) fn request_screen_recording() {
    static REQUESTED: Once = Once::new();
    REQUESTED.call_once(scrawl_capture::capture::request_screen_capture);
}

/// Captures the frontmost application's first visible normal window.
///
/// The permission check comes first, through the same Screen Recording read
/// the rest of the app uses, so a missing grant never enumerates windows and
/// never lets ScreenCaptureKit open a permission UI for a background read.
///
/// CGWindowList is front-to-back, so this approximates the focused window by
/// pairing `NSWorkspace`'s frontmost pid with that application's first
/// layer-zero window. It intentionally uses no Accessibility-to-CGWindow
/// private API. A floating focused panel, or an app whose front window is not
/// its focused one, can therefore select a different normal window; that is
/// the documented first-version boundary rather than a reason to use a
/// compositor or interaction picker.
pub(crate) fn capture_frontmost(long_edge: u32) -> Result<ImageAttachment, CaptureError> {
    match crate::capture_host::screen_access_now() {
        crate::capture_host::ScreenAccess::Allowed => {}
        // Off has no grant; NeedsRestart has one this process can't use yet
        // (`screen_access_now` logs that once). Neither captures.
        crate::capture_host::ScreenAccess::NeedsRestart
        | crate::capture_host::ScreenAccess::Off => {
            return Err(CaptureError::PermissionDenied);
        }
    }
    let pid = crate::dictation::context::frontmost_pid().ok_or(CaptureError::Empty)?;
    let windows = scrawl_capture::windows::raw_windows();
    let window = windows
        .iter()
        .find(|window| {
            window.pid == pid
                && window.layer == 0
                && window.alpha > 0.01
                && window.bounds[2] > 0.0
                && window.bounds[3] > 0.0
        })
        .ok_or(CaptureError::Empty)?;
    let source = capture_core::Source::Window(window.id);
    let image = match capture_core::screenshot_with(
        &source,
        &super::take::exclusions(),
        Some(long_edge),
        false,
    ) {
        Ok(image) => image,
        Err(capture_core::Error::SourceUnavailable(_)) => return Err(CaptureError::Empty),
        Err(_) => return Err(CaptureError::Failed),
    };
    if image.width == 0 || image.height == 0 {
        return Err(CaptureError::Empty);
    }
    encode_jpeg(image.width, image.height, &image.rgba).map_err(|_| CaptureError::Failed)
}
