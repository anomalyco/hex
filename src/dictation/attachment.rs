//! A memory-only focused-window image for local OCR context.
//!
//! Nothing here writes an attachment to disk, History, or a log. Captures
//! stay in memory and are encoded as a bounded JPEG.

use std::fmt;

use jpeg_encoder::{ColorType, Encoder};

/// The longest side of the encoded window image.
pub(crate) const SCREENSHOT_LONG_EDGE: u32 = 1280;
pub(crate) const JPEG_MIME: &str = "image/jpeg";
/// No JPEG attachment may exceed two mebibytes on the wire.
pub(crate) const MAX_JPEG_BYTES: usize = 2 * 1024 * 1024;
const JPEG_QUALITIES: [u8; 5] = [85, 75, 65, 55, 45];

/// An encoded image held only in memory.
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

/// The state of one requested attachment, independent of the other one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)]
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
    #[allow(dead_code)]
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

/// The quiet focused-window capture, shared by local OCR context.
pub(crate) fn capture_window_image() -> ContextPart<ImageAttachment> {
    capture_window()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn empty_part_has_no_content_and_debug_hides_captured_bytes() {
        let image = encode_jpeg(1, 1, &[0, 0, 0, 255]).unwrap();
        let captured: ContextPart<ImageAttachment> = ContextPart::Captured(image);
        assert_eq!(captured.status(), ContextStatus::Captured);
        assert!(captured.content().is_some());
        assert!(!format!("{captured:?}").contains("bytes"));
        let empty: ContextPart<ImageAttachment> = ContextPart::Empty;
        assert_eq!(empty.status(), ContextStatus::Empty);
    }
}
