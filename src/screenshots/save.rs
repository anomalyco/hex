//! A screenshot's file and clipboard: a still named as macOS names its own
//! (`Hex Screenshot 2026-11-04 at 14.03.22.png`, or `.jpg` when the still
//! settings choose JPEG), saved to the folder and put on the clipboard as
//! the image and the file.

use crate::app_settings::{ScreenshotFormat, ScreenshotSettings};
use image::ImageEncoder;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// capture-core renders into sRGB before handing us pixels. Use the same
/// profile for every display, including edited and clipboard-only shots.
fn srgb_profile() -> &'static [u8] {
    static PROFILE: OnceLock<Vec<u8>> = OnceLock::new();
    PROFILE.get_or_init(|| {
        objc2_app_kit::NSColorSpace::sRGBColorSpace()
            .ICCProfileData()
            .map(|data| data.to_vec())
            .unwrap_or_default()
    })
}

/// Local wall-clock time, to the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) year: i32,
    pub(crate) month: u32,
    pub(crate) day: u32,
    pub(crate) hour: u32,
    pub(crate) minute: u32,
    pub(crate) second: u32,
}

impl Stamp {
    pub(crate) fn now() -> Self {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()) as libc::time_t;
        // SAFETY: `localtime_r` writes only into the provided zeroed `tm`.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&seconds, &mut tm) };
        Self {
            year: tm.tm_year + 1_900,
            month: (tm.tm_mon + 1) as u32,
            day: tm.tm_mday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
            second: tm.tm_sec as u32,
        }
    }
}

/// A shot's file name, as [`name_as`] names it.
#[cfg(test)]
pub(crate) fn file_name(at: Stamp, copy: u32) -> String {
    name_as("Hex Screenshot", "png", at, copy)
}

/// `<stem> 2026-11-04 at 14.03.22.<extension>`, then ` (2)`, ` (3)`… for
/// `copy` past the first.
fn name_as(stem: &str, extension: &str, at: Stamp, copy: u32) -> String {
    let Stamp {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = at;
    let base = format!("{stem} {year:04}-{month:02}-{day:02} at {hour:02}.{minute:02}.{second:02}");
    if copy <= 1 {
        format!("{base}.{extension}")
    } else {
        format!("{base} ({copy}).{extension}")
    }
}

/// A path in `folder` no file holds yet: a still in `extension`, with
/// `(2)`, `(3)`… when shots share a second.
pub(crate) fn free_path(folder: &Path, at: Stamp, extension: &str) -> PathBuf {
    free_path_as(folder, at, "Hex Screenshot", extension)
}

/// A path in `folder` no file holds yet for a recording:
/// `Hex Recording 2026-11-04 at 14.03.22.mp4`.
pub(crate) fn recording_path(folder: &Path) -> PathBuf {
    free_path_as(folder, Stamp::now(), "Hex Recording", "mp4")
}

/// The friendly name of a private temporary movie, as the user sees it when
/// its file URL is pasted.
pub(crate) fn recording_name(at: Stamp) -> String {
    name_as("Hex Recording", "mp4", at, 1)
}

/// The friendly name of a private temporary still in its encoded format.
pub(crate) fn still_name(bytes: &[u8], at: Stamp) -> String {
    name_as(
        "Hex Screenshot",
        if is_jpeg(bytes) { "jpg" } else { "png" },
        at,
        1,
    )
}

fn free_path_as(folder: &Path, at: Stamp, stem: &str, extension: &str) -> PathBuf {
    (1..)
        .map(|copy| folder.join(name_as(stem, extension, at, copy)))
        .find(|path| !path.exists())
        .unwrap_or_else(|| folder.join(name_as(stem, extension, at, 1)))
}

/// `rgba` as a PNG, marked with `scale` pixels a point (144 dpi on a
/// Retina display) so Preview opens it at its size on screen.
pub(crate) fn encode(width: u32, height: u32, rgba: &[u8], scale: f64) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut info = png::Info::with_size(width, height);
    let profile = srgb_profile();
    if !profile.is_empty() {
        info.icc_profile = Some(profile.into());
    }
    let mut encoder = png::Encoder::with_info(&mut bytes, info)?;
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    // Adaptive keeps text/UI screenshots compact; Fast avoids spending the
    // card's latency budget on DEFLATE search (see perf/screenshot-png).
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::Filter::Adaptive);
    // 72 dpi a point, in pixels a metre.
    let per_metre = (scale.max(1.0) * 72.0 / 0.0254).round() as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: per_metre,
        yppu: per_metre,
        unit: png::Unit::Meter,
    }));
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(bytes)
}

/// `rgba` composited over white, as JPEG keeps no transparency: a still
/// never shows the black a decoder would make of a bare transparent pixel.
fn flatten_white(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| {
            let alpha = u32::from(pixel[3]);
            let over = |channel: u8| {
                ((u32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
            };
            [over(pixel[0]), over(pixel[1]), over(pixel[2])]
        })
        .collect()
}

/// `rgba` as a JPEG at `quality` (1–100), marked with `scale` pixels a point
/// (144 dpi on a Retina display) so Preview opens it at its size on screen.
pub(crate) fn encode_jpeg(
    width: u32,
    height: u32,
    rgba: &[u8],
    scale: f64,
    quality: u32,
) -> anyhow::Result<Vec<u8>> {
    let rgb = flatten_white(rgba);
    let mut bytes = Vec::new();
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality.clamp(1, 100) as u8);
    // 72 dpi a point, as the PNG's pHYs says it.
    let dpi = (scale.max(1.0) * 72.0)
        .round()
        .clamp(1.0, f64::from(u16::MAX)) as u16;
    encoder.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(dpi));
    encoder.set_icc_profile(srgb_profile().to_vec())?;
    encoder.encode(&rgb, width, height, image::ExtendedColorType::Rgb8)?;
    Ok(bytes)
}

/// Encode once for the saved file and the clipboard.
pub(super) fn encode_still(
    image: &capture_core::Image,
    scale: f64,
    settings: &ScreenshotSettings,
) -> anyhow::Result<Vec<u8>> {
    match settings.format {
        ScreenshotFormat::Png => encode(image.width, image.height, &image.rgba, scale),
        ScreenshotFormat::Jpeg => encode_jpeg(
            image.width,
            image.height,
            &image.rgba,
            scale,
            settings.jpeg_quality,
        ),
    }
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8, 0xff])
}

const SCREEN_CAPTURE: &std::ffi::CStr = c"com.apple.metadata:kMDItemIsScreenCapture";

/// Quick Look uses Spotlight's screenshot flag to honor Retina density.
/// Set it before publication, but still save on volumes without xattrs.
fn write_image(mut file: std::fs::File, bytes: &[u8]) -> std::io::Result<()> {
    use objc2_foundation::{NSNumber, NSPropertyListFormat, NSPropertyListSerialization};
    use std::io::Write;
    file.write_all(bytes)?;
    static FLAG: OnceLock<Vec<u8>> = OnceLock::new();
    let value = FLAG.get_or_init(|| {
        // SAFETY: a boolean NSNumber is a valid property list.
        unsafe {
            NSPropertyListSerialization::dataWithPropertyList_format_options_error(
                &NSNumber::numberWithBool(true),
                NSPropertyListFormat::BinaryFormat_v1_0,
                0,
            )
        }
        .map(|data| data.to_vec())
        .unwrap_or_default()
    });
    if !value.is_empty() {
        // SAFETY: the file, NUL-terminated name and plist remain live for the call.
        unsafe {
            libc::fsetxattr(
                file.as_raw_fd(),
                SCREEN_CAPTURE.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                0,
            );
        }
    }
    Ok(())
}

/// Owner-only (0600) permissions for private files. A no-op where Unix
/// permission bits do not exist.
pub(crate) fn restrict_to_owner(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Creates a new private file with `bytes`, never replacing an existing one.
/// Stills carry Quick Look's screenshot flag; movies are written by their
/// producer and restricted with [`restrict_to_owner`].
pub(crate) fn write_private(path: &Path, bytes: &[u8], screenshot: bool) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    restrict_to_owner(path)?;
    if screenshot {
        write_image(file, bytes)
    } else {
        let mut file = file;
        file.write_all(bytes)
    }
}

/// Copies a movie to a fresh recording export without overwriting another
/// export, using a hidden sibling that is published atomically. The source
/// may be a private temporary; the export is the user's file and is never
/// deleted by temporary cleanup.
pub(crate) fn copy_recording(folder: &Path, source: &Path) -> anyhow::Result<PathBuf> {
    use std::io::ErrorKind;
    std::fs::create_dir_all(folder)?;
    let (partial, file) = recording_partial(folder)?;
    drop(file);
    let written = (|| -> anyhow::Result<PathBuf> {
        std::fs::copy(source, &partial)?;
        let at = Stamp::now();
        for copy in 1.. {
            let path = folder.join(name_as("Hex Recording", "mp4", at, copy));
            match publish_unique(&partial, &path) {
                Ok(()) => return Ok(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        unreachable!()
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// Writes one recording straight into `folder` through a hidden owner-only
/// partial sibling, then publishes it atomically under `name` without
/// replacing an existing export. `write` receives the partial path and its
/// value is returned beside the final path.
pub(crate) fn stage_recording<T, F>(
    folder: &Path,
    name: &str,
    write: F,
) -> anyhow::Result<(PathBuf, T)>
where
    F: FnOnce(&Path) -> anyhow::Result<T>,
{
    use std::io::ErrorKind;
    std::fs::create_dir_all(folder)?;
    let (partial, file) = recording_partial(folder)?;
    drop(file);
    let written = (|| -> anyhow::Result<(PathBuf, T)> {
        let value = write(&partial)?;
        // Writers such as AVAssetWriter replace the partial file, losing the
        // initial mode; re-tighten it before publication.
        restrict_to_owner(&partial)?;
        for copy in 1.. {
            let path = folder.join(recording_copy_name(name, copy));
            match publish_unique(&partial, &path) {
                Ok(()) => return Ok((path, value)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        unreachable!()
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// An exclusive hidden partial file in `folder`, owner-only while it holds a
/// recording in progress. Removing it on failure is the caller's job. The
/// name keeps an `.mp4` extension because AVAssetWriter refuses an `.mp4`
/// output whose extension does not match, which would drop the audio mix.
fn recording_partial(folder: &Path) -> anyhow::Result<(PathBuf, std::fs::File)> {
    use std::io::ErrorKind;
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(".hex-rec-{}-{n}.partial.mp4", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => {
                if let Err(error) = restrict_to_owner(&path) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(error.into());
                }
                return Ok((path, file));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

/// The `copy`-th free recording export name for `name`: unchanged for the
/// first, then ` (2)`, ` (3)`… before its extension.
fn recording_copy_name(name: &str, copy: u32) -> String {
    if copy <= 1 {
        return name.to_owned();
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name);
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("mp4");
    format!("{stem} ({copy}).{extension}")
}

/// Publish under a fresh name in the image's own format.
pub(crate) fn write(folder: &Path, bytes: &[u8]) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    write_at(
        folder,
        bytes,
        Stamp::now(),
        if is_jpeg(bytes) { "jpg" } else { "png" },
    )
}

fn write_at(folder: &Path, bytes: &[u8], at: Stamp, extension: &str) -> anyhow::Result<PathBuf> {
    use std::io::ErrorKind;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // A hidden sibling holds the bytes until complete. Publishing with an
    // exclusive rename is atomic and cannot replace another concurrent screenshot;
    // unlike exists() + write(), even shots in the same second are safe.
    let (partial, file) = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(".hex-shot-{}-{n}.partial", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => break (path, file),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let written = (|| -> anyhow::Result<PathBuf> {
        write_image(file, bytes)?;
        // No fsync here: publication needs complete bytes, not a durability
        // barrier. The history writer owns its own durable index separately.
        for copy in 1.. {
            let path = folder.join(name_as("Hex Screenshot", extension, at, copy));
            match publish_unique(&partial, &path) {
                Ok(()) => return Ok(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        unreachable!()
    })();
    if written.is_err() && std::fs::remove_file(&partial).is_err() {
        tracing::warn!(
            code = "staging_remove_failed",
            "could not remove screenshot staging file"
        );
    }
    written
}

/// macOS's no-replace rename also works on destinations without hard links.
fn publish_unique(partial: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let partial = std::ffi::CString::new(partial.as_os_str().as_bytes())?;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: both C strings stay alive for the call; EXCL refuses collisions.
    if unsafe { libc::renamex_np(partial.as_ptr(), path.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Writes `bytes` to `path`, replacing what's there only once it's whole:
/// it goes to a hidden sibling first, so a failed write never leaves half
/// a picture, or loses the file it was replacing.
pub(crate) fn write_to(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("{} names no file", path.display()))?;
    let partial = path.with_file_name(format!(".partial-{}", name.to_string_lossy()));
    let written = std::fs::File::create(&partial)
        .and_then(|file| write_image(file, bytes))
        .and_then(|()| std::fs::rename(&partial, path))
        .map_err(anyhow::Error::from);
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// Puts the image on the clipboard, and the file with it when there is
/// one, so a paste into a chat gets the picture and a paste into Finder
/// the file.
pub(crate) fn copy(bytes: &[u8], file: Option<&Path>) -> anyhow::Result<()> {
    copy_to(
        &objc2_app_kit::NSPasteboard::generalPasteboard(),
        bytes,
        file,
    )
}

pub(super) fn copy_to(
    pasteboard: &objc2_app_kit::NSPasteboard,
    bytes: &[u8],
    file: Option<&Path>,
) -> anyhow::Result<()> {
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypePNG};
    use objc2_foundation::{NSArray, NSData, NSString, NSURL};

    let item = NSPasteboardItem::new();
    // SAFETY: the pasteboard type constants are AppKit statics.
    let (png_type, file_type) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeFileURL) };
    // `public.jpeg` is the UTI for JPEG image data; AppKit binds no constant
    // for it.
    let jpeg_type = is_jpeg(bytes).then(|| NSString::from_str("public.jpeg"));
    let image_type = jpeg_type.as_deref().unwrap_or(png_type);
    anyhow::ensure!(
        item.setData_forType(&NSData::with_bytes(bytes), image_type),
        "could not put the screenshot on the clipboard"
    );
    if let Some(file) = file
        && let Some(url) = NSURL::from_file_path(file)
        && let Some(url) = url.absoluteString()
    {
        item.setString_forType(&url, file_type);
    }
    pasteboard.clearContents();
    let objects = NSArray::from_retained_slice(&[ProtocolObject::from_retained(item)]);
    anyhow::ensure!(
        pasteboard.writeObjects(&objects),
        "could not put the screenshot on the clipboard"
    );
    Ok(())
}

/// A saved capture on the clipboard, as a card's ⌘C puts it: a shot's
/// picture, as the JPEG or PNG its file holds, and its file, or a
/// recording's file alone. A private temporary stays alive while the
/// clipboard references it, including manual card copies.
pub(crate) fn copy_saved(path: &Path, recording: bool) -> anyhow::Result<()> {
    let result = if recording {
        scrawl_capture::handoff::copy_file_to_clipboard(path)
    } else {
        copy(&std::fs::read(path)?, Some(path))
    };
    if result.is_ok() {
        crate::screenshots::artifact::retain_copied_temp(path);
    }
    result
}

pub(crate) use scrawl_capture::handoff::copy_file_to_pasteboard as copy_file_to;

/// Moves `path` to the Trash, as Finder does.
pub(crate) fn trash(path: &Path) -> anyhow::Result<()> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = NSURL::from_file_path(path)
        .ok_or_else(|| anyhow::anyhow!("{} is not a valid file path", path.display()))?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| {
            anyhow::anyhow!(
                "could not move {} to the Trash: {}",
                path.display(),
                error.localizedDescription()
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_screenshot(path: &Path) {
        let file = std::fs::File::open(path).unwrap();
        let mut value = [0u8; 64];
        // SAFETY: the file is open and the output buffer has the stated capacity.
        let len = unsafe {
            libc::fgetxattr(
                file.as_raw_fd(),
                SCREEN_CAPTURE.as_ptr(),
                value.as_mut_ptr().cast(),
                value.len(),
                0,
                0,
            )
        };
        assert!(len > 9);
        assert_eq!(&value[..9], b"bplist00\x09");
    }

    const AT: Stamp = Stamp {
        year: 2026,
        month: 11,
        day: 4,
        hour: 14,
        minute: 3,
        second: 22,
    };

    #[test]
    fn a_screenshot_is_named_as_macos_names_its_own() {
        assert_eq!(
            file_name(AT, 1),
            "Hex Screenshot 2026-11-04 at 14.03.22.png"
        );
        assert_eq!(
            file_name(AT, 2),
            "Hex Screenshot 2026-11-04 at 14.03.22 (2).png"
        );
    }

    #[test]
    fn a_second_screenshot_in_the_same_second_gets_its_own_file() {
        let folder = std::env::temp_dir().join(format!("hex-screenshot-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(file_name(AT, 1)), b"").unwrap();
        assert_eq!(free_path(&folder, AT, "png"), folder.join(file_name(AT, 2)));
        assert_eq!(
            free_path(&folder, AT, "jpg"),
            folder.join("Hex Screenshot 2026-11-04 at 14.03.22.jpg"),
            "a JPEG name is checked as its own"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_save_replaces_the_file_chosen_and_leaves_nothing_beside_it() {
        let folder = std::env::temp_dir().join(format!("hex-save-to-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(file_name(AT, 1));
        std::fs::write(&path, b"before").unwrap();
        write_to(&path, b"after").unwrap();
        assert_screenshot(&path);
        assert_eq!(std::fs::read(&path).unwrap(), b"after");
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
        assert_eq!(left.len(), 1, "no partial file stays");
        // A folder that isn't there fails, and writes nothing.
        assert!(write_to(&folder.join("gone").join("shot.png"), b"x").is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_png_round_trips_at_retina_density() {
        let rgba: Vec<u8> = (0..37 * 29 * 4)
            .map(|n| ((n * 71 + n / 17) % 256) as u8)
            .collect();
        let bytes = encode(37, 29, &rgba, 2.0).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().unwrap();
        let dims = reader.info().pixel_dims.unwrap();
        assert!(!srgb_profile().is_empty());
        assert_eq!(reader.info().icc_profile.as_deref(), Some(srgb_profile()));
        assert_eq!(dims.xppu, 5669);
        assert_eq!(dims.yppu, 5669);
        assert_eq!(dims.unit, png::Unit::Meter);
        let mut out = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut out).unwrap();
        assert_eq!((frame.width, frame.height), (37, 29));
        assert_eq!(frame.color_type, png::ColorType::Rgba);
        assert_eq!(out, rgba);
    }

    #[test]
    fn a_jpeg_still_is_named_jpg_and_flattens_transparency_onto_white() {
        let folder = std::env::temp_dir().join(format!("hex-jpeg-still-{}", std::process::id()));
        let [width, height] = [16, 4];
        let mut rgba = [255, 0, 0, 255].repeat(width as usize * height as usize);
        for pixel in rgba.as_chunks_mut::<4>().0.iter_mut().skip(8) {
            *pixel = [0, 0, 0, 0];
        }
        let image = capture_core::Image {
            width,
            height,
            rgba,
        };
        let settings = ScreenshotSettings {
            format: ScreenshotFormat::Jpeg,
            jpeg_quality: 90,
            ..ScreenshotSettings::default()
        };
        let bytes = encode_still(&image, 2.0, &settings).unwrap();
        let path = write(&folder, &bytes).unwrap();
        assert_screenshot(&path);
        use image::ImageDecoder;
        let mut jpeg = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes)).unwrap();
        assert_eq!(jpeg.icc_profile().unwrap().as_deref(), Some(srgb_profile()));
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("Hex Screenshot "), "{name}");
        assert!(name.ends_with(".jpg"), "{name}");
        let bytes = std::fs::read(&path).unwrap();
        // The JFIF header keeps the shot's pixels a point.
        let jfif = bytes.windows(5).position(|w| w == b"JFIF\0").unwrap();
        assert_eq!(bytes[jfif + 7], 1, "density in inches");
        assert_eq!(
            u16::from_be_bytes([bytes[jfif + 8], bytes[jfif + 9]]),
            144,
            "2× at 72 dpi"
        );
        let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded.dimensions(), (width, height));
        let white = decoded.get_pixel(width - 1, 0).0;
        assert!(
            white[..3].iter().all(|channel| *channel > 230),
            "transparent became white, not black: {white:?}"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_png_still_keeps_the_lossless_bytes_and_a_png_name() {
        let folder = std::env::temp_dir().join(format!("hex-png-still-{}", std::process::id()));
        let image = capture_core::Image {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };
        let settings = ScreenshotSettings {
            format: ScreenshotFormat::Png,
            ..ScreenshotSettings::default()
        };
        let bytes = encode_still(&image, 1.0, &settings).unwrap();
        let path = write(&folder, &bytes).unwrap();
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("png"));
        assert_eq!(
            std::fs::read(&path).unwrap(),
            encode(1, 1, &image.rgba, 1.0).unwrap()
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn staging_a_recording_writes_one_owner_only_partial_and_never_overwrites() {
        use std::os::unix::fs::PermissionsExt;
        let folder =
            std::env::temp_dir().join(format!("hex-stage-recording-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let name = "Hex Recording 2026-11-04 at 14.03.22.mp4";
        let first = stage_recording(&folder, name, |path| {
            assert_eq!(path.parent(), Some(folder.as_path()));
            assert!(
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .ends_with(".partial.mp4"),
                "the partial keeps the .mp4 extension AVAssetWriter needs"
            );
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            std::fs::write(path, b"first")?;
            Ok(7)
        })
        .unwrap();
        assert_eq!(first.0, folder.join(name));
        assert_eq!(first.1, 7);
        assert_eq!(std::fs::read(&first.0).unwrap(), b"first");
        let second = stage_recording(&folder, name, |path| {
            std::fs::write(path, b"second")?;
            Ok(9)
        })
        .unwrap();
        assert_eq!(
            second.0.file_name().unwrap().to_string_lossy(),
            "Hex Recording 2026-11-04 at 14.03.22 (2).mp4"
        );
        assert_eq!(std::fs::read(&first.0).unwrap(), b"first");
        assert_eq!(std::fs::read(&second.0).unwrap(), b"second");
        let error = stage_recording::<(), _>(&folder, name, |path| {
            std::fs::write(path, b"partial")?;
            anyhow::bail!("synthetic write failure")
        })
        .unwrap_err();
        assert!(error.to_string().contains("synthetic write failure"));
        assert_eq!(
            std::fs::read_dir(&folder).unwrap().count(),
            2,
            "failed staging cleans its partial and leaves earlier exports"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_recreated_recording_partial_is_owner_only_once_published() {
        use std::os::unix::fs::PermissionsExt;
        let folder =
            std::env::temp_dir().join(format!("hex-stage-recreated-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let name = "Hex Recording 2026-11-04 at 14.03.22.mp4";
        let (path, ()) = stage_recording(&folder, name, |path| {
            // AVAssetWriter removes and recreates its output, losing 0600.
            std::fs::remove_file(path)?;
            std::fs::write(path, b"muxed")?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"muxed");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn simultaneous_saves_publish_complete_distinct_files_without_overwriting() {
        let folder = std::env::temp_dir().join(format!("hex-save-race-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(file_name(AT, 1)), b"existing").unwrap();
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for byte in 1..=4 {
                let (folder, barrier) = (&folder, &barrier);
                scope.spawn(move || {
                    let bytes = vec![byte; 64 * 1024];
                    barrier.wait();
                    let path = write_at(folder, &bytes, AT, "png").unwrap();
                    assert_eq!(std::fs::read(path).unwrap(), bytes);
                });
            }
        });
        assert_eq!(
            std::fs::read(folder.join(file_name(AT, 1))).unwrap(),
            b"existing"
        );
        assert_eq!(
            std::fs::read_dir(&folder).unwrap().count(),
            5,
            "no partials remain"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
