//! Clipboard copy, foreground paste, and contact-sheet inspection for written
//! Annotate captures, with RAII concurrency fencing and surfaced failures.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use color_eyre::eyre::{Result, WrapErr};

use super::{SharedOutcomes, lock};

/// What the capsule's Copy, Paste, and Inspect actions do with a written capture.
#[derive(Clone, Copy, Debug)]
pub(super) enum HandOff {
    Copy,
    Paste,
    Inspect,
}

static HANDING_OFF: AtomicBool = AtomicBool::new(false);

struct HandingOffGuard;

impl Drop for HandingOffGuard {
    fn drop(&mut self) {
        HANDING_OFF.store(false, Ordering::Release);
    }
}

/// Spawns a single-flight `capture-hand-off` worker for `bundle`; returns
/// `Ok(false)` when another hand-off is already running.
pub(super) fn spawn_hand_off(
    how: HandOff,
    bundle: PathBuf,
    outcomes: SharedOutcomes,
) -> Result<bool> {
    if cfg!(test) {
        return Ok(true);
    }
    if HANDING_OFF.swap(true, Ordering::AcqRel) {
        return Ok(false);
    }
    let spawned = std::thread::Builder::new()
        .name("capture-hand-off".into())
        .spawn(move || {
            let _guard = HandingOffGuard;
            match run_hand_off(how, &bundle) {
                Ok(()) if matches!(how, HandOff::Copy | HandOff::Paste) => {
                    lock(&outcomes).copied(&bundle);
                }
                Ok(()) => {}
                Err(error) => {
                    let msg = format!("{error:#}");
                    tracing::warn!(error = %msg, ?how, "capture hand-off failed");
                    if matches!(how, HandOff::Copy | HandOff::Paste) {
                        lock(&outcomes).copy_failed(&bundle, msg);
                    }
                    crate::feedback::play(crate::feedback::Tone::Error);
                }
            }
        });
    if let Err(error) = spawned {
        HANDING_OFF.store(false, Ordering::Release);
        return Err(error).wrap_err("could not start the capture hand-off");
    }
    Ok(true)
}

/// Copies a written capture to the clipboard as the writer does (ZIP when
/// Labs › Copy a capture as one file is on, else the summary).
pub(super) fn copy_bundle(bundle: &Path) -> anyhow::Result<()> {
    if crate::capture_zip::copy_as_zip(bundle) {
        return Ok(());
    }
    copy_to_clipboard(bundle)
}

#[cfg(target_os = "macos")]
fn run_hand_off(how: HandOff, bundle: &Path) -> anyhow::Result<()> {
    objc2::rc::autoreleasepool(|_| match how {
        HandOff::Copy => copy_bundle(bundle),
        HandOff::Paste => {
            crate::paste::ensure_keystroke_access()
                .map_err(|error| anyhow::anyhow!("{error:#}"))?;
            crate::paste::note_paste();
            scrawl_capture::handoff::paste_bundle_with(bundle, &|| {
                crate::keyboard::post_command('v').map_err(|error| anyhow::anyhow!("{error:#}"))
            })
        }
        HandOff::Inspect => inspect(bundle),
    })
}

#[cfg(target_os = "linux")]
fn run_hand_off(how: HandOff, bundle: &Path) -> anyhow::Result<()> {
    match how {
        HandOff::Copy => copy_bundle(bundle),
        HandOff::Paste => {
            let (dir, loaded) = scrawl_capture::handoff::load_bundle(bundle)?;
            let summary = scrawl_capture::sketch::summary_markdown(&loaded, &dir);
            let sheet = (!loaded.keyframes.is_empty())
                .then(|| scrawl_capture::contact_sheet::read_png(&dir.join(&loaded.contact_sheet)));
            with_linux_paster(|paster| {
                match &sheet {
                    None => {}
                    Some(Ok(png)) => {
                        if let Err(error) = paster.paste_png(png) {
                            tracing::warn!(
                                error = format!("{error:#}"),
                                "contact sheet paste failed"
                            );
                        }
                    }
                    Some(Err(error)) => tracing::warn!(%error, "contact sheet unreadable"),
                }
                paster.paste(&summary, false)
            })
        }
        HandOff::Inspect => inspect(bundle),
    }
}

#[cfg(target_os = "windows")]
fn run_hand_off(how: HandOff, bundle: &Path) -> anyhow::Result<()> {
    match how {
        HandOff::Copy => copy_bundle(bundle),
        HandOff::Paste => {
            // Labs › Shortcut pastes a capture pastes on the Annotate
            // shortcut's key-down: its Shift, Alt, or Win, still held, would
            // turn Ctrl+V into another shortcut (Ctrl+Shift+V pastes plain
            // text, without the image). A click on Paste finds them up.
            crate::windows::paste::wait_for_conflicting_modifiers();
            super::routing::router()
                .run(|| scrawl_capture::handoff::paste_bundle_image_and_text(bundle))
        }
        HandOff::Inspect => inspect(bundle),
    }
}

fn inspect(bundle: &Path) -> anyhow::Result<()> {
    scrawl_capture::handoff::load_bundle(bundle).and_then(|(dir, loaded)| {
        scrawl_capture::handoff::open_path(&dir.join(loaded.contact_sheet))
    })
}

#[cfg(target_os = "linux")]
fn summary(bundle: &Path) -> anyhow::Result<String> {
    let (dir, loaded) = scrawl_capture::handoff::load_bundle(bundle)?;
    Ok(scrawl_capture::sketch::summary_markdown(&loaded, &dir))
}

#[cfg(target_os = "linux")]
pub(crate) fn with_linux_paster(
    use_it: impl FnOnce(&mut crate::linux::paste::LinuxPaster) -> Result<()>,
) -> anyhow::Result<()> {
    crate::linux::paste::with_paster(use_it).map_err(|error| anyhow::anyhow!("{error:#}"))
}

pub(crate) fn copy_to_clipboard(bundle: &Path) -> anyhow::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    let copied =
        objc2::rc::autoreleasepool(|_| scrawl_capture::handoff::copy_bundle_to_clipboard(bundle));
    #[cfg(target_os = "linux")]
    let copied =
        summary(bundle).and_then(|summary| with_linux_paster(|paster| paster.copy(&summary)));
    // Inside the router so a copy names the folder as an OpenCode in WSL sees it too.
    #[cfg(target_os = "windows")]
    let copied =
        super::routing::router().run(|| scrawl_capture::handoff::copy_bundle_to_clipboard(bundle));
    if let Err(error) = &copied {
        tracing::warn!(error = format!("{error:#}"), "could not copy the capture");
    }
    copied.map_err(|error| anyhow::anyhow!("{error:#}"))
}
