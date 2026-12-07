//! Capture → completed file → clipboard → card. History runs afterward.

use std::sync::atomic::Ordering;
use std::time::Instant;

use super::{OVERLAYS, PICKER_WINDOW, Remembered, THUMB_PX, history, save, sharp, shrink};
use crate::capture_host::CaptureTarget;
use crate::history::captures::CaptureKind;

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

pub(super) fn take(target: CaptureTarget, started: Instant) -> anyhow::Result<std::path::PathBuf> {
    let at = Instant::now();
    let shot = source(target)?;
    let exclude = exclusions();
    let source_ms = ms(at);
    let at = Instant::now();
    let image = capture_core::screenshot_with(&shot.source, &exclude, None, false)?;
    let capture_ms = ms(at);
    let folder = crate::app_settings::screenshot_settings().folder();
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
            .flash(Some(shot.display_id), shot.screen, rect);
        flashed = true;
    }
    let dismiss_flash_on_err = || {
        if flashed && let Some(overlays) = OVERLAYS.get() {
            overlays.thumbnail.cancel_flash();
        }
    };
    let scale = f64::from(image.width) / shot.points_wide.max(1.0);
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
        let png = save::encode(image.width, image.height, &image.rgba, scale)?;
        let encode_ms = ms(at);
        let at = Instant::now();
        let path = save::write(&folder, &png);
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
        // A failed save can still put the PNG bytes alone on the clipboard.
        save::copy(&png, path.as_deref().ok())?;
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
                            screen: shot.screen,
                            capture: shot.capture,
                        });
                }
            },
        );
        tracing::info!(target: "hex::screenshots", source_ms, capture_ms, encode_ms,
            write_ms, copy_ms, thumb_ms, show_ms = ms(at), total_ms = ms(started),
            width = image.width, height = image.height, png_bytes = png.len(),
            "screenshot saved");
        Ok(path)
    });
    result.inspect_err(|_| dismiss_flash_on_err())
}

/// What ScreenCaptureKit shoots for `target`: its source, its width in
/// points, the display it lands on, and where on that display it was taken
/// from when it was an area or a window.
struct Shot {
    source: capture_core::Source,
    display_id: u32,
    points_wide: f64,
    screen: (f32, f32),
    capture: Option<[f32; 4]>,
}

fn source(target: CaptureTarget) -> anyhow::Result<Shot> {
    use scrawl_capture::screens;
    let displays = screens::displays();
    let display_at = |at: [f64; 2]| {
        screens::index_at(&displays, at)
            .map(|i| &displays[i])
            .ok_or_else(|| anyhow::anyhow!("no display there"))
    };
    let screen = |display: &screens::Screen| (display.frame[2] as f32, display.frame[3] as f32);
    let whole = |display: &screens::Screen| {
        let (w, h) = screen(display);
        [0.0, 0.0, w, h]
    };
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
                screen: screen(display),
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
                screen: screen(display),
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
                screen: screen(display),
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
                screen: screen(display),
                capture: Some([(x - dx) as f32, (y - dy) as f32, w as f32, h as f32]),
            }
        }
    })
}

/// Hex's own overlays (every window of Hex's above the normal layer) and
/// the picker, left out of the shot. Hex's settings window stays in.
fn exclusions() -> capture_core::Exclusions {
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
