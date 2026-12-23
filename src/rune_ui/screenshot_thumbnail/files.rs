//! What a screenshot card or editor does with its file on disk, off the main thread.

use std::path::{Path, PathBuf};

use rune::OverlayHandle;

use super::Cards;
use crate::desktop::i18n::tr;

/// The file on the clipboard, and a shot's picture with it. Card `id`
/// says what was copied once the clipboard has it, or that it wasn't.
pub(super) fn copy(
    path: PathBuf,
    recording: bool,
    overlay: Option<OverlayHandle<Cards>>,
    id: u64,
    lease: Option<super::Lease>,
) {
    spawn("hex-card-copy", move || {
        with_pool(move || {
            let _lease = lease;
            #[cfg(target_os = "macos")]
            let copied = crate::screenshots::save::copy_saved(&path, recording);
            #[cfg(not(target_os = "macos"))]
            let copied: anyhow::Result<()> = {
                let _ = (&path, recording);
                Err(anyhow::anyhow!("cards copy on macOS only"))
            };
            let note = match copied {
                Ok(()) => copied_note(recording),
                Err(_) => {
                    tracing::warn!("could not copy the capture");
                    tr("Couldn't copy")
                }
            };
            if let Some(overlay) = overlay {
                overlay.update(move |s, tx| s.note(id, note.to_owned(), tx));
            }
        });
    });
}

/// What a card says once its copy is on the clipboard: a shot's
/// picture, or a recording's movie file.
pub(super) fn copied_note(recording: bool) -> &'static str {
    if recording {
        tr("Movie copied")
    } else {
        tr("Copied")
    }
}

/// The file selected in Finder or Explorer, or its folder on Linux.
pub(crate) fn reveal(path: &Path) {
    crate::meeting::reveal(path);
}

/// Context-menu label for opening a shot in Preview (macOS) or the default viewer.
pub(crate) fn preview_label() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        tr("Open in Preview")
    }
    #[cfg(not(target_os = "macos"))]
    {
        tr("Open in default viewer")
    }
}

/// Command that opens `path` in Preview on macOS or the default viewer
/// elsewhere, constructed via `desktop::background_process`.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn open_in_preview_command(path: &Path) -> std::process::Command {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = crate::desktop::background_process::command("/usr/bin/open");
        cmd.arg("-a").arg("Preview").arg(path);
        cmd
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = crate::desktop::background_process::command("cmd");
        cmd.args(["/C", "start", ""]).arg(path);
        cmd
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let mut cmd = crate::desktop::background_process::command("xdg-open");
        cmd.arg(path);
        cmd
    }
}

/// Spawns Preview / the default viewer on `path`, returning any launch error.
pub(crate) fn open_in_preview_sync(path: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    {
        scrawl_capture::win::shell::open(path).map_err(|error| {
            anyhow::anyhow!(
                "could not open {} in default viewer: {error}",
                path.display()
            )
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        open_in_preview_command(path).spawn().map_err(|error| {
            anyhow::anyhow!("could not open {} in Preview: {error}", path.display())
        })?;
        Ok(())
    }
}

/// Opens `path` in Preview / the default viewer off the main thread.
pub(crate) fn open_in_preview(path: PathBuf) {
    spawn("hex-card-preview", move || {
        if let Err(error) = open_in_preview_sync(&path) {
            tracing::warn!(%error, path = %path.display(), "could not open the capture in Preview");
        }
    });
}

/// Command that opens `path` in the default player on macOS or reuses
/// the default viewer command elsewhere, via `desktop::background_process`.
#[cfg(any(target_os = "macos", all(test, not(target_os = "windows"))))]
pub(crate) fn open_in_player_command(path: &Path) -> std::process::Command {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = crate::desktop::background_process::command("/usr/bin/open");
        cmd.arg(path);
        cmd
    }
    #[cfg(not(target_os = "macos"))]
    {
        open_in_preview_command(path)
    }
}

/// Spawns the default player on `path`, returning any launch error.
pub(crate) fn open_in_player_sync(path: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        open_in_player_command(path).spawn().map_err(|error| {
            anyhow::anyhow!(
                "could not open {} in default player: {error}",
                path.display()
            )
        })?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        open_in_preview_sync(path)
    }
}

/// Opens a recording in the default player off the main thread.
pub(crate) fn open_in_player(path: PathBuf) {
    spawn("hex-card-play", move || {
        if let Err(error) = open_in_player_sync(&path) {
            tracing::warn!(%error, path = %path.display(), "could not open the recording in the default player");
        }
    });
}

/// Bind destructive commands to the file first handed to this card.
/// Never follow symlinks or accept a directory, even a renamed one.
/// Leaves out ctime: macOS bumps it when it tags new files with xattrs
/// (provenance, Spotlight) shortly after they are written.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Identity {
    #[cfg(unix)]
    inode: (u64, u64),
    created: Option<std::time::SystemTime>,
    modified: std::time::SystemTime,
    len: u64,
}

impl Identity {
    pub(super) fn read(path: &Path) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        let m = path.symlink_metadata().ok()?;
        if !m.is_file() || path.to_str().is_none() {
            return None;
        }
        Some(Self {
            #[cfg(unix)]
            inode: (m.dev(), m.ino()),
            created: m.created().ok(),
            modified: m.modified().ok()?,
            len: m.len(),
        })
    }
}

pub(super) fn checked_trash(
    path: &Path,
    expected: Option<Identity>,
    trash: impl FnOnce(&Path) -> bool,
) -> bool {
    if expected.is_none() || Identity::read(path) != expected {
        tracing::warn!(path = %path.display(), "card file changed or is gone; not moving it to the Trash");
        return false;
    }
    let ok = trash(path);
    if !ok {
        tracing::warn!(path = %path.display(), "could not move the card file to the Trash");
    }
    ok
}

pub(super) fn delete(
    path: PathBuf,
    identity: Option<Identity>,
    overlay: OverlayHandle<Cards>,
    id: u64,
) -> bool {
    std::thread::Builder::new()
        .name("hex-card-trash".into())
        .spawn(move || {
            with_pool(move || {
                let ok = checked_trash(&path, identity, move_to_trash);
                overlay.update(move |s, tx| s.deleted(id, ok, tx));
            });
        })
        .is_ok()
}

/// Legacy history also calls this for annotation bundles.
pub(crate) fn trash(path: PathBuf) {
    spawn("hex-card-trash", move || {
        with_pool(move || {
            if !move_to_trash(&path) {
                tracing::warn!("could not trash the capture");
                crate::feedback::play(crate::feedback::Tone::Error);
            }
        });
    });
}

fn move_to_trash(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    let moved = crate::screenshots::save::trash(path).is_ok();
    #[cfg(not(target_os = "macos"))]
    let moved = crate::meeting::move_to_trash(path).is_ok();
    if moved {
        crate::history::captures::forget(path);
        #[cfg(hex_capture)]
        crate::history::annotations::forget(path);
    }
    moved
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
        tracing::warn!(%error, "could not start {name}");
    }
}

/// AppKit work on a worker thread needs its own autorelease pool.
#[cfg(target_os = "macos")]
fn with_pool<R>(work: impl FnOnce() -> R) -> R {
    objc2::rc::autoreleasepool(|_| work())
}

#[cfg(not(target_os = "macos"))]
fn with_pool<R>(work: impl FnOnce() -> R) -> R {
    work()
}
