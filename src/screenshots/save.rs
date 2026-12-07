//! A screenshot's file and clipboard: a PNG named as macOS names its own
//! (`Hex Screenshot 2026-11-04 at 14.03.22.png`), saved to the folder and
//! put on the clipboard as the image and the file.

use std::path::{Path, PathBuf};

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

/// A path in `folder` no file holds yet.
pub(crate) fn free_path(folder: &Path, at: Stamp) -> PathBuf {
    free_path_as(folder, at, "Hex Screenshot", "png")
}

/// A path in `folder` no file holds yet for a recording:
/// `Hex Recording 2026-11-04 at 14.03.22.mp4`.
pub(crate) fn recording_path(folder: &Path) -> PathBuf {
    free_path_as(folder, Stamp::now(), "Hex Recording", "mp4")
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
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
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

/// Writes `png` to a fresh file in `folder`, making the folder if it's
/// missing.
pub(crate) fn write(folder: &Path, png: &[u8]) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    write_at(folder, png, Stamp::now())
}

fn write_at(folder: &Path, png: &[u8], at: Stamp) -> anyhow::Result<PathBuf> {
    use std::io::{ErrorKind, Write};
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // A hidden sibling holds the bytes until complete. Publishing with an
    // exclusive rename is atomic and cannot replace another concurrent screenshot;
    // unlike exists() + write(), even shots in the same second are safe.
    let (partial, mut file) = loop {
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
        file.write_all(png)?;
        drop(file);
        // No fsync here: publication needs complete bytes, not a durability
        // barrier. The history writer owns its own durable index separately.
        for copy in 1.. {
            let path = folder.join(name_as("Hex Screenshot", "png", at, copy));
            match publish(&partial, &path) {
                Ok(()) => return Ok(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        unreachable!()
    })();
    if written.is_err()
        && let Err(error) = std::fs::remove_file(&partial)
    {
        tracing::warn!(%error, "could not remove screenshot staging file");
    }
    written
}

/// macOS's no-replace rename also works on destinations without hard links.
fn publish(partial: &Path, path: &Path) -> std::io::Result<()> {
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

/// Writes `png` to `path`, replacing what's there only once it's whole:
/// it goes to a hidden sibling first, so a failed write never leaves half
/// a picture, or loses the file it was replacing.
pub(crate) fn write_to(path: &Path, png: &[u8]) -> anyhow::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("{} names no file", path.display()))?;
    let partial = path.with_file_name(format!(".partial-{}", name.to_string_lossy()));
    let written = std::fs::write(&partial, png)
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
pub(crate) fn copy(png: &[u8], file: Option<&Path>) -> anyhow::Result<()> {
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{
        NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypePNG,
    };
    use objc2_foundation::{NSArray, NSData, NSURL};

    let pasteboard = NSPasteboard::generalPasteboard();
    let item = NSPasteboardItem::new();
    // SAFETY: the pasteboard type constants are AppKit statics.
    let (png_type, file_type) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeFileURL) };
    anyhow::ensure!(
        item.setData_forType(&NSData::with_bytes(png), png_type),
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
/// picture and its file, or a recording's file alone.
pub(crate) fn copy_saved(path: &Path, recording: bool) -> anyhow::Result<()> {
    if recording {
        return copy_file(path);
    }
    copy(&std::fs::read(path)?, Some(path))
}

/// Just `path` on the clipboard, so a paste into Finder or a chat gets the
/// file. The capture crate's, so a written Annotate capture copies the same
/// way (Labs › Copy a capture as one file).
fn copy_file(path: &Path) -> anyhow::Result<()> {
    scrawl_capture::handoff::copy_file_to_clipboard(path)
}

/// Moves `path` to the Trash, as Finder does.
pub(crate) fn trash(path: &Path) -> anyhow::Result<()> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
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
        assert_eq!(free_path(&folder, AT), folder.join(file_name(AT, 2)));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_save_replaces_the_file_chosen_and_leaves_nothing_beside_it() {
        let folder = std::env::temp_dir().join(format!("hex-save-to-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(file_name(AT, 1));
        std::fs::write(&path, b"before").unwrap();
        write_to(&path, b"after").unwrap();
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
                    let path = write_at(folder, &bytes, AT).unwrap();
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
