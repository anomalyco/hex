//! KWin's silent active-window screenshot through org.kde.KWin.ScreenShot2.
//!
//! CaptureActiveWindow has existed since interface version 2. It takes the
//! active window directly (there is no separate focus lookup to race), and
//! writes one raw QImage to a caller-supplied pipe. No portal, picker, flash,
//! file, clipboard, or log is involved.
//!
//! KWin 6.7 and older require Hex's desktop entry to declare
//! X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2. Without it the
//! call fails with NoAuthorized, mapped to PermissionDenied; Hex does not
//! bypass the check. KWin 6.8 removed that check upstream. Older releases
//! return Format_ARGB32_Premultiplied; 6.8 returns
//! Format_RGBA8888_Premultiplied. Both are decoded explicitly.
//!
//! Upstream evidence:
//! - https://invent.kde.org/plasma/kwin/-/blob/v6.7.6/src/plugins/screenshot/screenshotdbusinterface2.cpp
//! - https://invent.kde.org/plasma/kwin/-/blob/v6.8.3/src/plugins/screenshot/org.kde.KWin.ScreenShot2.xml
//! - https://invent.kde.org/plasma/kwin/-/commit/0ea31ae72eb052cb9c9cc508318fc3f0f329ed53

use std::collections::HashMap;
use std::io::{Read, pipe};
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use zbus::zvariant::{OwnedVariant, Variant};
use zbus::{Connection, DBusError, OwnedFd as ZOwnedFd};

use crate::dictation::attachment::{ContextPart, ImageAttachment};

const SERVICE: &str = "org.kde.KWin.ScreenShot2";
const PATH: &str = "/org/kde/KWin/ScreenShot2";
const INTERFACE: &str = "org.kde.KWin.ScreenShot2";
const IO_TIMEOUT: Duration = Duration::from_millis(1500);
/// Enough for an 8K RGBA window, while rejecting corrupt or hostile sizes
/// before allocating. The encoded result is always reduced to long_edge.
const MAX_RAW_BYTES: usize = 256 * 1024 * 1024;

/// Qt's stable QImage::Format values (qtbase/src/gui/image/qimage.h).
const FORMAT_ARGB32_PREMULTIPLIED: u32 = 6;
const FORMAT_RGBA8888_PREMULTIPLIED: u32 = 18;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CaptureError {
    Empty,
    Unsupported,
    PermissionDenied,
    TimedOut,
    Failed,
}

type CaptureResult<T> = Result<T, CaptureError>;

/// Captures exactly KWin's active window and returns a memory-only JPEG.
/// long_edge must be positive; larger source images are bilinearly reduced.
pub(crate) fn capture_active_window(long_edge: u32) -> ContextPart<ImageAttachment> {
    match capture(long_edge) {
        Ok(image) => ContextPart::Captured(image),
        Err(CaptureError::Empty) => ContextPart::Empty,
        Err(CaptureError::Unsupported) => ContextPart::Unsupported,
        Err(CaptureError::PermissionDenied) => ContextPart::PermissionDenied,
        Err(CaptureError::TimedOut) => ContextPart::TimedOut,
        Err(CaptureError::Failed) => ContextPart::Failed,
    }
}

fn capture(long_edge: u32) -> CaptureResult<ImageAttachment> {
    if long_edge == 0 {
        return Err(CaptureError::Failed);
    }
    let deadline = Instant::now() + IO_TIMEOUT;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("hex-kwin-window-capture")
        .enable_all()
        .build()
        .map_err(|_| CaptureError::Failed)?;
    let (reader, writer) = pipe().map_err(|_| CaptureError::Failed)?;
    let writer = ZOwnedFd::from(OwnedFd::from(writer));
    let options = HashMap::from([
        ("include-cursor", Variant::from(false)),
        ("include-decoration", Variant::from(false)),
        ("include-shadow", Variant::from(false)),
        ("native-resolution", Variant::from(false)),
    ]);
    let response = runtime.block_on(async {
        tokio::time::timeout(IO_TIMEOUT, async {
            let connection = Connection::session().await?;
            let reply = connection
                .call_method(
                    Some(SERVICE),
                    PATH,
                    Some(INTERFACE),
                    "CaptureActiveWindow",
                    &(options, writer),
                )
                .await?;
            reply.body().deserialize::<HashMap<String, OwnedVariant>>()
        })
        .await
    });
    let results = match response {
        Ok(Ok(results)) => results,
        Ok(Err(error)) => return Err(map_bus_error(&error)),
        Err(_) => return Err(CaptureError::TimedOut),
    };
    let metadata = RawMetadata::parse(&results)?;
    let mut raw = vec![0; metadata.raw_len()?];
    read_exact_until(reader, &mut raw, deadline)?;
    let (width, height, rgba) = metadata.decode(&raw)?;
    drop(raw);
    let (width, height, rgba) = fit_long_edge(width, height, rgba, long_edge)?;
    crate::dictation::attachment::encode_jpeg(width, height, &rgba)
        .map_err(|_| CaptureError::Failed)
}

fn map_bus_error(error: &zbus::Error) -> CaptureError {
    let name = match error {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        zbus::Error::FDO(error) => error.name().to_string(),
        _ => return CaptureError::Failed,
    };
    match name.as_str() {
        "org.kde.KWin.ScreenShot2.Error.NoAuthorized"
        | "org.freedesktop.DBus.Error.AccessDenied" => CaptureError::PermissionDenied,
        "org.kde.KWin.ScreenShot2.Error.InvalidWindow"
        | "org.kde.KWin.ScreenShot2.Error.NoActiveWindow" => CaptureError::Empty,
        "org.freedesktop.DBus.Error.UnknownMethod"
        | "org.freedesktop.DBus.Error.UnknownInterface"
        | "org.freedesktop.DBus.Error.UnknownObject"
        | "org.freedesktop.DBus.Error.ServiceUnknown" => CaptureError::Unsupported,
        _ => CaptureError::Failed,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RawMetadata {
    width: u32,
    height: u32,
    stride: u32,
    format: u32,
}

impl RawMetadata {
    fn parse(results: &HashMap<String, OwnedVariant>) -> CaptureResult<Self> {
        if results
            .get("type")
            .and_then(|value| <&str>::try_from(value).ok())
            != Some("raw")
        {
            return Err(CaptureError::Failed);
        }
        let number = |name| {
            results
                .get(name)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or(CaptureError::Failed)
        };
        let metadata = Self {
            width: number("width")?,
            height: number("height")?,
            stride: number("stride")?,
            format: number("format")?,
        };
        metadata.raw_len()?;
        Ok(metadata)
    }

    fn raw_len(self) -> CaptureResult<usize> {
        if self.width == 0 || self.height == 0 {
            return Err(CaptureError::Empty);
        }
        if !matches!(
            self.format,
            FORMAT_ARGB32_PREMULTIPLIED | FORMAT_RGBA8888_PREMULTIPLIED
        ) {
            return Err(CaptureError::Failed);
        }
        let row_bytes = self.width.checked_mul(4).ok_or(CaptureError::Failed)?;
        if self.stride < row_bytes {
            return Err(CaptureError::Failed);
        }
        let len = (self.stride as usize)
            .checked_mul(self.height as usize)
            .ok_or(CaptureError::Failed)?;
        if len > MAX_RAW_BYTES {
            return Err(CaptureError::Failed);
        }
        Ok(len)
    }

    fn decode(self, raw: &[u8]) -> CaptureResult<(u32, u32, Vec<u8>)> {
        if raw.len() != self.raw_len()? {
            return Err(CaptureError::Failed);
        }
        let pixel_count = (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or(CaptureError::Failed)?;
        let mut rgba = Vec::with_capacity(pixel_count * 4);
        for y in 0..self.height as usize {
            let row = &raw[y * self.stride as usize..][..self.width as usize * 4];
            for pixel in row.as_chunks::<4>().0 {
                let [red, green, blue, alpha] = match self.format {
                    FORMAT_RGBA8888_PREMULTIPLIED => [pixel[0], pixel[1], pixel[2], pixel[3]],
                    FORMAT_ARGB32_PREMULTIPLIED => {
                        // Format_ARGB32 is a native-endian 0xAARRGGBB word.
                        #[cfg(target_endian = "little")]
                        {
                            [pixel[2], pixel[1], pixel[0], pixel[3]]
                        }
                        #[cfg(target_endian = "big")]
                        {
                            [pixel[1], pixel[2], pixel[3], pixel[0]]
                        }
                    }
                    _ => return Err(CaptureError::Failed),
                };
                rgba.extend_from_slice(&unpremultiply([red, green, blue, alpha]));
            }
        }
        Ok((self.width, self.height, rgba))
    }
}

fn unpremultiply([red, green, blue, alpha]: [u8; 4]) -> [u8; 4] {
    if alpha == 0 {
        return [0, 0, 0, 0];
    }
    if alpha == u8::MAX {
        return [red, green, blue, alpha];
    }
    let channel = |value: u8| {
        ((u32::from(value) * 255 + u32::from(alpha) / 2) / u32::from(alpha)).min(255) as u8
    };
    [channel(red), channel(green), channel(blue), alpha]
}

fn fit_long_edge(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    long_edge: u32,
) -> CaptureResult<(u32, u32, Vec<u8>)> {
    if rgba.len() != width as usize * height as usize * 4 {
        return Err(CaptureError::Failed);
    }
    let (out_width, out_height) =
        super::fit::long_edge(width, height, long_edge).ok_or(CaptureError::Failed)?;
    if (out_width, out_height) == (width, height) {
        return Ok((width, height, rgba));
    }
    let mut resized = vec![0; out_width as usize * out_height as usize * 4];
    for y in 0..out_height {
        let source_y = ((f64::from(y) + 0.5) * f64::from(height) / f64::from(out_height) - 0.5)
            .clamp(0.0, f64::from(height - 1));
        let y0 = source_y.floor() as u32;
        let y1 = (y0 + 1).min(height - 1);
        let fy = source_y - f64::from(y0);
        for x in 0..out_width {
            let source_x = ((f64::from(x) + 0.5) * f64::from(width) / f64::from(out_width) - 0.5)
                .clamp(0.0, f64::from(width - 1));
            let x0 = source_x.floor() as u32;
            let x1 = (x0 + 1).min(width - 1);
            let fx = source_x - f64::from(x0);
            let output = (y * out_width + x) as usize * 4;
            for channel in 0..4 {
                let sample = |sx, sy| f64::from(rgba[(sy * width + sx) as usize * 4 + channel]);
                let top = sample(x0, y0) * (1.0 - fx) + sample(x1, y0) * fx;
                let bottom = sample(x0, y1) * (1.0 - fx) + sample(x1, y1) * fx;
                resized[output + channel] = (top * (1.0 - fy) + bottom * fy).round() as u8;
            }
        }
    }
    Ok((out_width, out_height, resized))
}

/// Reads the already size-checked image without allowing a broken writer to
/// block the capture worker forever. poll() makes each read bounded and the
/// subsequent read consumes only bytes the kernel says are available.
fn read_exact_until(
    mut reader: std::io::PipeReader,
    mut destination: &mut [u8],
    deadline: Instant,
) -> CaptureResult<()> {
    use std::os::fd::AsRawFd;

    while !destination.is_empty() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(CaptureError::TimedOut);
        }
        let timeout = remaining.as_millis().clamp(1, libc::c_int::MAX as u128) as libc::c_int;
        let mut descriptor = libc::pollfd {
            fd: reader.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: descriptor points to one valid pollfd for the duration of
        // the call; reader owns a live fd and no other thread accesses it.
        let ready = unsafe { libc::poll(&mut descriptor, 1, timeout) };
        if ready == 0 {
            return Err(CaptureError::TimedOut);
        }
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(CaptureError::Failed);
        }
        if descriptor.revents & libc::POLLNVAL != 0
            || (descriptor.revents & libc::POLLERR != 0
                && descriptor.revents & (libc::POLLIN | libc::POLLHUP) == 0)
        {
            return Err(CaptureError::Failed);
        }
        if descriptor.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) == 0 {
            continue;
        }
        match reader.read(destination) {
            Ok(0) => return Err(CaptureError::Failed),
            Ok(read) => destination = &mut destination[read..],
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err(CaptureError::Failed),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(width: u32, height: u32, stride: u32, format: u32) -> RawMetadata {
        RawMetadata {
            width,
            height,
            stride,
            format,
        }
    }

    #[test]
    fn kwin_rgba8888_is_unpremultiplied_for_jpeg() {
        let image = metadata(2, 1, 8, FORMAT_RGBA8888_PREMULTIPLIED);
        let decoded = image.decode(&[128, 32, 0, 128, 255, 0, 0, 255]).unwrap();
        assert_eq!(decoded.2, [255, 64, 0, 128, 255, 0, 0, 255]);
    }

    #[test]
    fn kwin_argb32_uses_native_word_layout_and_padded_stride() {
        let image = metadata(1, 2, 8, FORMAT_ARGB32_PREMULTIPLIED);
        let mut raw = vec![0; 16];
        raw[..4].copy_from_slice(&0x8080_2000_u32.to_ne_bytes());
        raw[8..12].copy_from_slice(&0x00ff_ffff_u32.to_ne_bytes());
        let decoded = image.decode(&raw).unwrap();
        assert_eq!(decoded.2, [255, 64, 0, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn corrupt_sizes_and_unknown_formats_are_rejected_before_decoding() {
        let image = metadata(2, 1, 4, FORMAT_RGBA8888_PREMULTIPLIED);
        assert_eq!(image.raw_len(), Err(CaptureError::Failed));
        let image = metadata(1, 1, 4, 999);
        // decode() is called only after parse() in production; it still
        // refuses an unsupported format rather than guessing channel order.
        assert_eq!(image.decode(&[0; 4]), Err(CaptureError::Failed));
    }

    #[test]
    fn resizing_bounds_the_long_edge_and_preserves_solid_pixels() {
        let rgba = [17, 23, 42, 255].repeat(2560 * 2);
        let (width, height, resized) = fit_long_edge(2560, 2, rgba, 1280).unwrap();
        assert_eq!((width, height), (1280, 1));
        assert!(
            resized
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [17, 23, 42, 255])
        );
        assert!(width.max(height) <= 1280);
    }

    #[test]
    fn pipe_reads_are_bounded_and_accept_fragmented_writes() {
        let (reader, mut writer) = pipe().unwrap();
        let worker = std::thread::spawn(move || {
            use std::io::Write;
            writer.write_all(&[1, 2]).unwrap();
            std::thread::sleep(Duration::from_millis(10));
            writer.write_all(&[3, 4]).unwrap();
        });
        let mut bytes = [0; 4];
        read_exact_until(reader, &mut bytes, Instant::now() + Duration::from_secs(1)).unwrap();
        worker.join().unwrap();
        assert_eq!(bytes, [1, 2, 3, 4]);

        let (reader, writer) = pipe().unwrap();
        drop(writer);
        assert_eq!(
            read_exact_until(reader, &mut [0], Instant::now() + Duration::from_secs(1)),
            Err(CaptureError::Failed)
        );

        let (reader, writer) = pipe().unwrap();
        assert_eq!(
            read_exact_until(reader, &mut [0], Instant::now() + Duration::from_millis(1)),
            Err(CaptureError::TimedOut)
        );
        drop(writer);
    }
}
