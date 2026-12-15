//! Capture → completed file → clipboard → card. History runs afterward.

use std::sync::atomic::Ordering;
use std::time::Instant;

use super::FrozenDisplay;
use super::{OVERLAYS, PICKER_WINDOW, Remembered, THUMB_PX, history, save, sharp, shrink};
use crate::capture_host::CaptureTarget;
use crate::history::captures::CaptureKind;

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn pixels(
    target: CaptureTarget,
    shot: &Shot,
    frozen: Option<FrozenDisplay>,
) -> anyhow::Result<(capture_core::Image, f64)> {
    if let Some(frame) = frozen {
        return super::freeze::resolve(&frame, target);
    }
    Ok(match target {
        // Direct region capture fits a fractional selection into an even-sized
        // video frame. Copy native pixels instead so text edges never resample.
        CaptureTarget::Area { rect } if crate::dev_build::is_dev_build() => {
            let bounds = shot.display_frame;
            let frame = capture_core::screenshot_with(
                &capture_core::Source::Display(shot.display_id),
                &exclusions(),
                None,
                false,
            )?;
            let scale = f64::from(frame.width) / bounds[2];
            let image = super::freeze::crop(&frame, bounds, rect)
                .ok_or_else(|| anyhow::anyhow!("selected area is outside the screen"))?;
            (image, scale)
        }
        _ => {
            let image = capture_core::screenshot_with(&shot.source, &exclusions(), None, false)?;
            let scale = if shot.points_wide > 0.0 {
                f64::from(image.width) / shot.points_wide
            } else {
                1.0
            };
            (image, scale)
        }
    })
}

/// Text selections never enter the file, card, or history paths. A later copy
/// (including another screenshot) wins if recognition is still running.
pub(super) fn copy_text(target: CaptureTarget, frozen: Option<FrozenDisplay>) {
    use crate::desktop::i18n::tr;
    use crate::rune_ui::live_text::show_notice;
    use objc2_app_kit::NSPasteboard;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    static LATEST: AtomicU64 = AtomicU64::new(0);
    if !crate::dev_build::is_dev_build() || !crate::labs::screenshots() {
        return;
    }
    let generation = LATEST.fetch_add(1, Ordering::AcqRel) + 1;
    let notice = |message: &str| show_notice(tr(message).to_owned(), Duration::from_secs(2));
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-text".into())
        .spawn(move || {
            objc2::rc::autoreleasepool(|_| {
                let clipboard = NSPasteboard::generalPasteboard();
                let before = clipboard.changeCount();
                let result = (|| -> anyhow::Result<String> {
                    let (image, scale) = pixels(target, &source(target, frozen.as_ref())?, frozen)?;
                    let png = save::encode(image.width, image.height, &image.rgba, scale)?;
                    // The first Vision request can take seconds. Only show progress
                    // after capture, and let a newer clipboard action supersede it.
                    std::thread::scope(|scope| {
                        let (send, receive) = std::sync::mpsc::sync_channel(1);
                        scope.spawn(move || {
                            let _ = send.send(crate::screenshot_ocr::recognize(&png));
                        });
                        let mut wait = Duration::from_millis(500);
                        loop {
                            match receive.recv_timeout(wait) {
                                Ok(result) => return result,
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                                    anyhow::bail!("text recognition stopped")
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                    if LATEST.load(Ordering::Acquire) == generation
                                        && crate::labs::screenshots()
                                        && clipboard.changeCount() == before
                                    {
                                        notice("Reading text…");
                                    }
                                    wait = Duration::from_millis(1800);
                                }
                            }
                        }
                    })
                })();
                if LATEST.load(Ordering::Acquire) != generation
                    || !crate::labs::screenshots()
                    || clipboard.changeCount() != before
                {
                    return;
                }
                match result {
                    Ok(text) if text.trim().is_empty() => notice("No text found"),
                    Ok(text)
                        if scrawl_capture::handoff::copy_string_to_clipboard(&text).is_ok() =>
                    {
                        notice("Copied")
                    }
                    _ => notice("Couldn't copy"),
                }
            })
        });
    if spawned.is_err() {
        notice("Couldn't copy");
    }
}

pub(super) fn take(
    target: CaptureTarget,
    started: Instant,
    frozen: Option<FrozenDisplay>,
) -> anyhow::Result<Option<std::path::PathBuf>> {
    let at = Instant::now();
    let shot = source(target, frozen.as_ref())?;
    let settings = crate::app_settings::screenshot_settings().for_still();
    let source_ms = ms(at);
    let at = Instant::now();
    let (image, scale) = pixels(target, &shot, frozen)?;
    let scale = scale.round().max(1.0);
    let image =
        if crate::dev_build::is_dev_build() && matches!(target, CaptureTarget::Window { .. }) {
            super::window::style(image, shot.display_id, scale, &settings)?
        } else {
            image
        };
    let capture_ms = ms(at);
    let clipboard = objc2_app_kit::NSPasteboard::generalPasteboard();
    deliver(
        image,
        scale,
        shot,
        settings,
        &clipboard,
        (started, source_ms, capture_ms),
    )
}

fn deliver(
    image: capture_core::Image,
    scale: f64,
    shot: Shot,
    settings: crate::app_settings::ScreenshotSettings,
    clipboard: &objc2_app_kit::NSPasteboard,
    (started, source_ms, capture_ms): (Instant, f64, f64),
) -> anyhow::Result<Option<std::path::PathBuf>> {
    let at = Instant::now();
    let (image, scale) = super::resolution::output(image, scale, settings.image_1x)?;
    let scale_ms = ms(at);
    if settings.copy_only {
        let bytes = save::encode_still(&image, scale, &settings)?;
        save::copy_to(clipboard, &bytes, None)?;
        super::clear_save_error();
        crate::rune_ui::live_text::show_notice(
            crate::desktop::i18n::tr("Copied").to_owned(),
            std::time::Duration::from_millis(950),
        );
        tracing::info!(target: "hex::screenshots", source_ms, capture_ms, scale_ms,
            total_ms = ms(started), width = image.width, height = image.height,
            image_bytes = bytes.len(), format = settings.format.id(), "screenshot copied");
        return Ok(None);
    }
    let folder = settings.folder();
    // Never flash before capture: even when own overlays are recorded, the
    // screenshot cannot include its shutter. Keep the existing failed-folder guard.
    let mut flashed = false;
    if crate::labs::unified_capture()
        && let Some(overlays) = OVERLAYS.get()
        && let Some(rect) = shot.capture
        && std::fs::create_dir_all(&folder).is_ok()
    {
        overlays
            .thumbnail
            .flash(Some(shot.display_id), shot.screen(), rect);
        flashed = true;
    }
    let dismiss_flash_on_err = || {
        if flashed && let Some(overlays) = OVERLAYS.get() {
            overlays.thumbnail.cancel_flash();
        }
    };
    let result = std::thread::scope(|scope| -> anyhow::Result<_> {
        // Both box averages read the full Retina frame. Overlap that work
        // with encoding and clipboard I/O, keeping the exact existing pixels.
        let thumbnail = || {
            let at = Instant::now();
            let small = shrink(image.width, image.height, &image.rgba, THUMB_PX);
            let sharp = sharp(image.width, image.height, &image.rgba);
            (small, sharp, ms(at))
        };
        let thumb = std::thread::Builder::new()
            .name("hex-screenshot-thumb".into())
            .spawn_scoped(scope, thumbnail)
            .ok();
        let at = Instant::now();
        let bytes = save::encode_still(&image, scale, &settings)?;
        let encode_ms = ms(at);
        let at = Instant::now();
        let path = save::write(&folder, &bytes);
        let write_ms = ms(at);
        match &path {
            Ok(_) => super::clear_save_error(),
            Err(error) => {
                tracing::warn!(%error, "could not save the screenshot");
                super::record_save_error(&folder, error);
            }
        }
        let at = Instant::now();
        // File URLs and every card action see only a fully published file.
        // A failed save can still put the image alone on the clipboard.
        save::copy_to(clipboard, &bytes, path.as_deref().ok())?;
        let copy_ms = ms(at);
        let path = path?;
        let ((width, height, small), sharp, thumb_ms) = match thumb {
            Some(thumb) => thumb
                .join()
                .map_err(|_| anyhow::anyhow!("screenshot thumbnail worker failed"))?,
            None => thumbnail(),
        };
        let at = Instant::now();
        // Reserve history FIFO order, then release its work after show so
        // immediate editor narration cannot overtake this registration.
        history::remember_after(
            Remembered {
                kind: CaptureKind::Shot,
                file: &path,
                size: [image.width, image.height],
                duration_ms: 0,
                timed: Vec::new(),
            },
            (width, height, &small),
            || {
                if let Some(overlays) = OVERLAYS.get() {
                    overlays
                        .thumbnail
                        .show(crate::rune_ui::screenshot_thumbnail::Taken {
                            path: path.clone(),
                            width,
                            height,
                            rgba: small.clone(),
                            sharp,
                            full_size: Some([image.width, image.height]),
                            scale: (scale as f32).round().max(1.0),
                            display_id: Some(shot.display_id),
                            screen: shot.screen(),
                            capture: shot.capture,
                        });
                }
            },
        );
        tracing::info!(target: "hex::screenshots", source_ms, capture_ms, scale_ms, encode_ms,
            write_ms, copy_ms, thumb_ms, show_ms = ms(at), total_ms = ms(started),
            width = image.width, height = image.height, image_bytes = bytes.len(), format = settings.format.id(),
            "screenshot saved");
        Ok(Some(path))
    });
    result.inspect_err(|_| dismiss_flash_on_err())
}

#[test]
fn copy_only_delivers_a_native_crop_or_one_x_image_without_a_file() {
    use crate::app_settings::ScreenshotSettings;
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypePNG};
    let folder = std::env::temp_dir().join(format!("hex-copy-only-{}", std::process::id()));
    assert!(!folder.exists());
    let board = NSPasteboard::pasteboardWithUniqueName();
    let frame = capture_core::Image {
        width: 12,
        height: 8,
        rgba: (0..96u8).flat_map(|v| [v, 255 - v, 0, 255]).collect(),
    };
    let bounds = [0.0, 0.0, 6.0, 4.0];
    for image_1x in [false, true] {
        let selected = super::freeze::crop(&frame, bounds, [1.1, 0.9, 4.0, 2.0]).unwrap();
        let expected = selected.rgba.clone();
        let shot = Shot {
            source: capture_core::Source::Display(1),
            display_id: 1,
            points_wide: 4.0,
            display_frame: bounds,
            capture: None,
        };
        let settings = ScreenshotSettings {
            copy_only: true,
            image_1x,
            folder: Some(folder.clone()),
            ..Default::default()
        };
        let result = deliver(
            selected,
            2.0,
            shot,
            settings,
            &board,
            (Instant::now(), 0.0, 0.0),
        )
        .unwrap();
        assert!(result.is_none());
        assert!(!folder.exists());
        // SAFETY: these are AppKit's static pasteboard types.
        let (file, png) = unsafe { (NSPasteboardTypeFileURL, NSPasteboardTypePNG) };
        assert!(board.dataForType(file).is_none());
        let data = board.dataForType(png).unwrap().to_vec();
        let mut reader = png::Decoder::new(std::io::Cursor::new(data))
            .read_info()
            .unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        let dpi = reader.info().pixel_dims.unwrap().xppu;
        if image_1x {
            assert_eq!((info.width, info.height, dpi), (4, 2, 2835));
        } else {
            assert_eq!((info.width, info.height, dpi), (8, 4, 5669));
            assert_eq!(decoded, expected);
        }
    }
}

#[cfg(test)]
pub(super) fn fixture_png(
    target: CaptureTarget,
    selected: &FrozenDisplay,
    displays: &[scrawl_capture::screens::Screen],
) -> anyhow::Result<Vec<u8>> {
    let shot = source_on(target, Some(selected), displays)?;
    let (image, scale) = pixels(target, &shot, Some(selected.clone()))?;
    save::encode(image.width, image.height, &image.rgba, scale)
}

#[test]
fn removing_the_selected_monitor_never_exports_its_neighbour() {
    use super::freeze::Desktop;
    use crate::rune_ui::capture_capsule::picker::PickerDisplay;
    use scrawl_capture::screens::Screen;
    let screen = |id, x| {
        let frame = [x, 0., 4., 3.];
        Screen {
            id,
            frame,
            visible: frame,
            scale: 1.,
            safe_top: 0.,
        }
    };
    let a = screen(1, 0.);
    let b = screen(2, -4.);
    let desktop = Desktop(
        [a, b]
            .map(|s| {
                FrozenDisplay::new(
                    s.id,
                    s.frame,
                    rune::Pixels::from_rgba(4, 3, [s.id as u8, 0, 0, 255].repeat(12)),
                )
            })
            .into(),
    );
    let full = CaptureTarget::Display { at: [-2., 1.] };
    let selected = desktop
        .select(PickerDisplay {
            id: b.id,
            bounds: b.frame.map(|v| v as f32),
            target: full,
        })
        .unwrap();
    for target in [
        full,
        CaptureTarget::Area {
            rect: [-3., 1., 2., 1.],
        },
    ] {
        let export = |displays: &[Screen]| fixture_png(target, &selected, displays);
        // The live resolver would substitute A, even though the picker selected B.
        assert_eq!(source_on(target, None, &[a]).unwrap().display_id, a.id);
        assert!(export(&[a]).is_err());
        assert!(export(&[screen(1, -4.)]).is_err());
        assert!(export(&[a, screen(2, -5.)]).is_err());
        let png = export(&[b, a]).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut decoded).unwrap();
        assert!(decoded.chunks_exact(4).all(|pixel| pixel == [2, 0, 0, 255]));
    }
}

/// Run explicitly from a terminal with Screen Recording access. Checks native
/// capture → crop → PNG → private pasteboard, never the user's clipboard.
#[test]
#[ignore = "manual: captures the display under the pointer into memory"]
fn screenshot_hardware_round_trip() -> anyhow::Result<()> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypePNG};
    anyhow::ensure!(
        scrawl_capture::capture::screen_capture_granted(),
        "Screen Recording access required"
    );
    let board = NSPasteboard::pasteboardWithUniqueName();
    let shot = source(CaptureTarget::Pointer, None)?;
    let [x, y, w, h] = shot.display_frame;
    let width = w.min(750.0);
    let height = h.min(360.0);
    let area = [x + (w - width) / 2.0, y + (h - height) / 2.0, width, height];
    let mut times = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        let frame = capture_core::screenshot_with(&shot.source, &exclusions(), None, false)?;
        let captured = Instant::now();
        let crop = super::freeze::crop(&frame, shot.display_frame, area).unwrap();
        let scale = f64::from(frame.width) / w;
        let encoded = save::encode(crop.width, crop.height, &crop.rgba, scale)?;
        save::copy_to(&board, &encoded, None)?;
        let copied = Instant::now();
        // SAFETY: the two identifiers are AppKit constants.
        let (file, png) = unsafe { (NSPasteboardTypeFileURL, NSPasteboardTypePNG) };
        assert!(board.dataForType(file).is_none());
        let data = board.dataForType(png).unwrap().to_vec();
        let mut reader = png::Decoder::new(std::io::Cursor::new(data)).read_info()?;
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut decoded)?;
        anyhow::ensure!(decoded == crop.rgba, "clipboard round trip changed pixels");
        times.push((captured - started, copied - started));
    }
    board.clearContents();
    times.sort_by_key(|&(_, total)| total);
    eprintln!(
        "Median capture-to-clipboard: {:?}; acquisition in that run: {:?}",
        times[2].1, times[2].0
    );
    Ok(())
}

/// What ScreenCaptureKit shoots for `target`: its source, its width in
/// points, the display it lands on, and where on that display it was taken
/// from when it was an area or a window.
struct Shot {
    source: capture_core::Source,
    display_id: u32,
    points_wide: f64,
    display_frame: [f64; 4],
    capture: Option<[f32; 4]>,
}

impl Shot {
    fn screen(&self) -> (f32, f32) {
        (self.display_frame[2] as f32, self.display_frame[3] as f32)
    }
}

fn source(target: CaptureTarget, frozen: Option<&FrozenDisplay>) -> anyhow::Result<Shot> {
    source_on(target, frozen, &scrawl_capture::screens::displays())
}

fn source_on(
    target: CaptureTarget,
    frozen: Option<&FrozenDisplay>,
    displays: &[scrawl_capture::screens::Screen],
) -> anyhow::Result<Shot> {
    use scrawl_capture::screens;
    let display_at = |at: [f64; 2]| {
        if let Some(frame) = frozen {
            // Never let a disconnected monitor fall through to its neighbour.
            return displays
                .iter()
                .find(|d| {
                    d.id == frame.display_id
                        && d.frame == frame.frame
                        && screens::contains(d.frame, at)
                })
                .ok_or_else(|| anyhow::anyhow!("display changed during selection"));
        }
        screens::index_at(displays, at)
            .map(|i| &displays[i])
            .ok_or_else(|| anyhow::anyhow!("no display there"))
    };
    let whole =
        |display: &screens::Screen| [0.0, 0.0, display.frame[2] as f32, display.frame[3] as f32];
    Ok(match target {
        CaptureTarget::Window { id } => {
            let bounds = scrawl_capture::windows::raw_windows()
                .into_iter()
                .find(|w| w.id == id)
                .map(|w| w.bounds);
            let center = bounds.map_or([0.0, 0.0], |[x, y, w, h]| [x + w * 0.5, y + h * 0.5]);
            let display = display_at(center)?;
            let [dx, dy, ..] = display.frame;
            Shot {
                source: capture_core::Source::Window(id),
                display_id: display.id,
                points_wide: bounds.map_or(0.0, |b| b[2]),
                display_frame: display.frame,
                capture: bounds
                    .map(|[x, y, w, h]| [(x - dx) as f32, (y - dy) as f32, w as f32, h as f32]),
            }
        }
        CaptureTarget::Pointer => {
            let at = screens::pointer().unwrap_or_default();
            let display = display_at(at)?;
            Shot {
                source: capture_core::Source::Display(display.id),
                display_id: display.id,
                points_wide: display.frame[2],
                display_frame: display.frame,
                capture: Some(whole(display)),
            }
        }
        CaptureTarget::Phone => anyhow::bail!("a screenshot is never of an iPhone"),
        CaptureTarget::Display { at } => {
            let display = display_at(at)?;
            Shot {
                source: capture_core::Source::Display(display.id),
                display_id: display.id,
                points_wide: display.frame[2],
                display_frame: display.frame,
                capture: Some(whole(display)),
            }
        }
        CaptureTarget::Area { rect: [x, y, w, h] } => {
            let display = display_at([x + w * 0.5, y + h * 0.5])?;
            let [dx, dy, ..] = display.frame;
            let rect = capture_core::Rect {
                x: x - dx,
                y: y - dy,
                width: w,
                height: h,
            };
            Shot {
                source: capture_core::Source::Region {
                    display: display.id,
                    rect,
                },
                display_id: display.id,
                points_wide: w,
                display_frame: display.frame,
                capture: Some([(x - dx) as f32, (y - dy) as f32, w as f32, h as f32]),
            }
        }
    })
}

/// Hex's own overlays (every window of Hex's above the normal layer) and
/// the picker, left out of the shot. Hex's settings window stays in.
pub(super) fn exclusions() -> capture_core::Exclusions {
    let pid = std::process::id() as i32;
    let mut windows: Vec<u32> = scrawl_capture::windows::raw_windows()
        .into_iter()
        .filter(|w| w.pid == pid && w.layer != 0)
        .map(|w| w.id)
        .collect();
    let picker = PICKER_WINDOW.load(Ordering::Acquire);
    if picker != 0 && !windows.contains(&picker) {
        windows.push(picker);
    }
    capture_core::Exclusions {
        windows,
        apps: Vec::new(),
    }
}
