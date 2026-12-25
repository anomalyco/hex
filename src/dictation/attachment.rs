//! One recording's optional, memory-only window image.
//!
//! Collection starts on a helper thread so the audio path never waits for
//! the window server. [`PendingContext::finish`] applies one shared deadline;
//! a worker still running when that wait expires is detached, never cached
//! for a later recording. Nothing here writes an attachment to disk, History,
//! or a log.

use std::fmt;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use jpeg_encoder::{ColorType, Encoder};
/// The longest side of the encoded window image.
pub(crate) const SCREENSHOT_LONG_EDGE: u32 = 1280;
/// The absolute bound even if an integration supplies a longer finish wait.
pub(crate) const FINISH_WAIT_CAP: Duration = Duration::from_secs(2);
pub(crate) const JPEG_MIME: &str = "image/jpeg";
/// No JPEG attachment may exceed two mebibytes on the wire.
pub(crate) const MAX_JPEG_BYTES: usize = 2 * 1024 * 1024;
const JPEG_QUALITIES: [u8; 5] = [85, 75, 65, 55, 45];

/// Which optional context this recording asks for. The default asks for
/// nothing, so integrating the collector cannot opt a capture in accidentally.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ContextRequest {
    pub screenshot: bool,
}

/// An encoded image held only in memory. The integration can base64-encode
/// `bytes` and combine them with `mime` for a data URI.
#[derive(Clone, Eq, PartialEq)]
pub(crate) struct ImageAttachment {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
}

impl ImageAttachment {
    /// A real, bounded JPEG. Backends normally call [`encode_jpeg`] instead of
    /// constructing one directly, so quality reduction happens in one place.
    pub(crate) fn jpeg(width: u32, height: u32, bytes: Vec<u8>) -> Result<Self, JpegError> {
        if width == 0
            || height == 0
            || width.max(height) > SCREENSHOT_LONG_EDGE
            || bytes.len() > MAX_JPEG_BYTES
            || !bytes.starts_with(&[0xff, 0xd8, 0xff])
        {
            return Err(JpegError);
        }
        Ok(Self {
            bytes,
            mime: JPEG_MIME,
            width,
            height,
        })
    }
}

/// The backend's JPEG input or every quality-limited encode attempt failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct JpegError;

/// Encodes already scaled RGBA pixels without upscaling. The first result
/// within 2 MiB wins. If every quality exceeds the cap, no attachment is returned.
pub(crate) fn encode_jpeg(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<ImageAttachment, JpegError> {
    if width == 0 || height == 0 || width.max(height) > SCREENSHOT_LONG_EDGE {
        return Err(JpegError);
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(JpegError)?;
    if rgba.len() != expected {
        return Err(JpegError);
    }
    let width = u16::try_from(width).map_err(|_| JpegError)?;
    let height = u16::try_from(height).map_err(|_| JpegError)?;
    for quality in JPEG_QUALITIES {
        let mut bytes = Vec::new();
        Encoder::new(&mut bytes, quality)
            .encode(rgba, width, height, ColorType::Rgba)
            .map_err(|_| JpegError)?;
        if bytes.len() <= MAX_JPEG_BYTES {
            return ImageAttachment::jpeg(u32::from(width), u32::from(height), bytes);
        }
    }
    Err(JpegError)
}

impl fmt::Debug for ImageAttachment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImageAttachment")
            .field("mime", &self.mime)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("byte_len", &self.bytes.len())
            .finish()
    }
}

/// The state of one requested attachment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ContextStatus {
    Disabled,
    Captured,
    Empty,
    Unsupported,
    PermissionDenied,
    TimedOut,
    Failed,
}

/// One attachment or the reason there is none. Only `Captured` can carry
/// content, which prevents a failure from being mistaken for an attachment.
#[derive(Clone, Default, Eq, PartialEq)]
pub(crate) enum ContextPart<T> {
    #[default]
    Disabled,
    Captured(T),
    Empty,
    Unsupported,
    PermissionDenied,
    TimedOut,
    Failed,
}

impl<T> fmt::Debug for ContextPart<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Captured(_) => formatter.write_str("Captured(..)"),
            Self::Disabled => formatter.write_str("Disabled"),
            Self::Empty => formatter.write_str("Empty"),
            Self::Unsupported => formatter.write_str("Unsupported"),
            Self::PermissionDenied => formatter.write_str("PermissionDenied"),
            Self::TimedOut => formatter.write_str("TimedOut"),
            Self::Failed => formatter.write_str("Failed"),
        }
    }
}

impl<T> ContextPart<T> {
    pub(crate) const fn status(&self) -> ContextStatus {
        match self {
            Self::Disabled => ContextStatus::Disabled,
            Self::Captured(_) => ContextStatus::Captured,
            Self::Empty => ContextStatus::Empty,
            Self::Unsupported => ContextStatus::Unsupported,
            Self::PermissionDenied => ContextStatus::PermissionDenied,
            Self::TimedOut => ContextStatus::TimedOut,
            Self::Failed => ContextStatus::Failed,
        }
    }

    pub(crate) const fn content(&self) -> Option<&T> {
        match self {
            Self::Captured(content) => Some(content),
            _ => None,
        }
    }
}

/// The outcome for one recording.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct CollectedContext {
    pub screenshot: ContextPart<ImageAttachment>,
}

/// Context collection belonging to exactly one recording.
///
/// This name is distinct from the app/URL `PendingContext` in the platform
/// context modules: this one owns only optional window image content.
///
/// `start` returns immediately. Call `finish` at submission with the most
/// time that submission may spend collecting any remaining results. Dropping
/// a pending value without finishing cancels interest in its results; workers
/// are not joined because a native capture could be stuck.
#[derive(Default)]
pub(crate) struct PendingContext {
    screenshot: PendingPart<ImageAttachment>,
}

impl PendingContext {
    /// Starts the requested read, pinning this recording's frontmost-window
    /// work before focus can move on.
    pub(crate) fn start(request: ContextRequest) -> Self {
        Self::start_with(request, capture_window)
    }

    /// Waits at most `wait.min(FINISH_WAIT_CAP)`. Once this returns, no worker
    /// result can be attached here or to a later recording.
    pub(crate) fn finish(self, wait: Duration) -> CollectedContext {
        let deadline = Instant::now() + wait.min(FINISH_WAIT_CAP);
        CollectedContext {
            screenshot: self.screenshot.finish(deadline),
        }
    }

    fn start_with<S>(request: ContextRequest, screenshot: S) -> Self
    where
        S: FnOnce() -> ContextPart<ImageAttachment> + Send + 'static,
    {
        Self {
            screenshot: PendingPart::start(
                request.screenshot,
                "dictation-context-screenshot",
                screenshot,
            ),
        }
    }
}

struct PendingPart<T> {
    receiver: Option<Receiver<ContextPart<T>>>,
    immediate: ContextPart<T>,
}

impl<T> Default for PendingPart<T> {
    fn default() -> Self {
        Self {
            receiver: None,
            immediate: ContextPart::Disabled,
        }
    }
}

impl<T: Send + 'static> PendingPart<T> {
    fn start(
        enabled: bool,
        thread_name: &'static str,
        read: impl FnOnce() -> ContextPart<T> + Send + 'static,
    ) -> Self {
        if !enabled {
            return Self::default();
        }
        let (sender, receiver) = mpsc::channel();
        match std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || {
                // An unbounded send never keeps a native worker alive after
                // its timed-out receiver has gone away.
                let _ = sender.send(read());
            }) {
            Ok(_) => Self {
                receiver: Some(receiver),
                immediate: ContextPart::Failed,
            },
            Err(_) => Self {
                receiver: None,
                immediate: ContextPart::Failed,
            },
        }
    }

    fn finish(self, deadline: Instant) -> ContextPart<T> {
        let Some(receiver) = self.receiver else {
            return self.immediate;
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(remaining) {
            Ok(part) => part,
            Err(RecvTimeoutError::Timeout) => ContextPart::TimedOut,
            Err(RecvTimeoutError::Disconnected) => ContextPart::Failed,
        }
    }
}

#[cfg(all(target_os = "macos", hex_capture))]
fn capture_window() -> ContextPart<ImageAttachment> {
    match crate::screenshots::quiet::capture_frontmost(SCREENSHOT_LONG_EDGE) {
        Ok(image) => ContextPart::Captured(image),
        Err(crate::screenshots::quiet::CaptureError::Empty) => ContextPart::Empty,
        Err(crate::screenshots::quiet::CaptureError::PermissionDenied) => {
            ContextPart::PermissionDenied
        }
        Err(crate::screenshots::quiet::CaptureError::Failed) => ContextPart::Failed,
    }
}

#[cfg(target_os = "windows")]
fn capture_window() -> ContextPart<ImageAttachment> {
    crate::windows::context::automatic_window_screenshot()
}

#[cfg(target_os = "linux")]
fn capture_window() -> ContextPart<ImageAttachment> {
    crate::linux::context::automatic_window_screenshot()
}

#[cfg(not(any(
    all(target_os = "macos", hex_capture),
    target_os = "windows",
    target_os = "linux"
)))]
fn capture_window() -> ContextPart<ImageAttachment> {
    ContextPart::Unsupported
}

/// The quiet focused-window capture, shared with local OCR context.
pub(crate) fn capture_window_image() -> ContextPart<ImageAttachment> {
    capture_window()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> ImageAttachment {
        encode_jpeg(1, 1, &[0, 0, 0, 255]).unwrap()
    }

    #[test]
    fn jpeg_encoding_has_real_magic_mime_dimensions_and_a_hard_byte_cap() {
        let rgba: Vec<u8> = (0..1280 * 1280)
            .flat_map(|pixel: usize| {
                let value = (pixel.wrapping_mul(1_103_515_245).wrapping_add(12_345) >> 16) as u8;
                [value, value ^ 0x5a, value ^ 0xa5, 255]
            })
            .collect();
        let image = encode_jpeg(1280, 1280, &rgba).unwrap();
        assert_eq!(image.mime, JPEG_MIME);
        assert_eq!((image.width, image.height), (1280, 1280));
        assert!(image.bytes.starts_with(&[0xff, 0xd8, 0xff]));
        assert!(image.bytes.len() <= MAX_JPEG_BYTES);

        let mut oversized = image.bytes.clone();
        oversized.resize(MAX_JPEG_BYTES + 1, 0);
        assert!(ImageAttachment::jpeg(1280, 1280, oversized).is_err());
        assert!(ImageAttachment::jpeg(1281, 1280, image.bytes).is_err());
        assert!(encode_jpeg(0, 1280, &[]).is_err());
        assert!(encode_jpeg(1, 1, &[0, 0, 0]).is_err());
    }

    #[test]
    fn a_shared_deadline_degrades_to_timeout_without_late_content() {
        let (release, released) = mpsc::channel();
        let pending = PendingContext::start_with(ContextRequest { screenshot: true }, move || {
            let _ = released.recv();
            ContextPart::Captured(image())
        });

        let started = Instant::now();
        let collected = pending.finish(Duration::from_millis(20));
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(collected.screenshot, ContextPart::TimedOut);
        assert_eq!(collected.screenshot.content(), None);
        let _ = release.send(());
    }
}
