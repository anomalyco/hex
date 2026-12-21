//! Capture → finalized still → the after-capture action runner.

use std::sync::atomic::Ordering;
use std::time::Instant;

use super::FrozenDisplay;
#[cfg(test)]
use super::save;
use super::{OVERLAYS, PICKER_WINDOW, after_capture};
use crate::capture_host::CaptureTarget;

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

pub(super) fn pixels(
    target: CaptureTarget,
    shot: &Shot,
    frozen: Option<FrozenDisplay>,
) -> anyhow::Result<(capture_core::Image, f64)> {
    if let Some(frame) = frozen {
        return super::freeze::resolve(&frame, target);
    }
    let options = capture_core::ScreenshotOptions::new(exclusions())
        .with_cursor(false)
        .with_hide_desktop_icons(
            crate::app_settings::screenshot_settings()
                .for_still()
                .hide_desktop_icons,
        );
    Ok(match target {
        // Direct region capture fits a fractional selection into an even-sized
        // video frame. Copy native pixels instead so text edges never resample.
        CaptureTarget::Area { rect } if crate::dev_build::is_dev_build() => {
            let bounds = shot.display_frame;
            let frame = capture_core::screenshot_with_options(
                &capture_core::Source::Display(shot.display_id),
                &options,
            )?;
            let scale = f64::from(frame.width) / bounds[2];
            let image = super::freeze::crop(&frame, bounds, rect)
                .ok_or_else(|| anyhow::anyhow!("selected area is outside the screen"))?;
            (image, scale)
        }
        _ => {
            let image = capture_core::screenshot_with_options(&shot.source, &options)?;
            let scale = if shot.points_wide > 0.0 {
                f64::from(image.width) / shot.points_wide
            } else {
                1.0
            };
            (image, scale)
        }
    })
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
    let folder = settings.folder();
    // Never flash before capture: even when own overlays are recorded, the
    // screenshot cannot include its shutter. Keep the existing failed-folder
    // guard when an export is requested; Save off does not need the folder.
    let mut flashed = false;
    if !settings.copy_only
        && settings.quick_access
        && crate::labs::unified_capture()
        && let Some(overlays) = OVERLAYS.get()
        && let Some(rect) = shot.capture
        && (!settings.save_file || std::fs::create_dir_all(&folder).is_ok())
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
    let general = objc2_app_kit::NSPasteboard::generalPasteboard();
    let is_general = std::ptr::eq(
        clipboard as *const objc2_app_kit::NSPasteboard,
        &*general as *const objc2_app_kit::NSPasteboard,
    );
    let report = match after_capture::deliver_still_to_board(
        &image,
        scale,
        &settings,
        after_capture::StillPlacement {
            display_id: Some(shot.display_id),
            screen: shot.screen(),
            capture: shot.capture,
        },
        clipboard,
        is_general,
    ) {
        Ok(report) => report,
        Err(error) => {
            dismiss_flash_on_err();
            return Err(error);
        }
    };
    if report.all_failed() {
        dismiss_flash_on_err();
        anyhow::bail!("screenshot was not delivered ({})", report.failed_actions());
    }
    if flashed && !report.succeeded(after_capture::DeliveryAction::QuickAccess) {
        dismiss_flash_on_err();
    }
    if !report.failures.is_empty() {
        for failure in &report.failures {
            tracing::warn!(target: "hex::screenshots", action = failure.action.id(), "screenshot action failed");
        }
        crate::feedback::play(crate::feedback::Tone::Error);
    }
    if settings.copy_only {
        tracing::info!(target: "hex::screenshots", source_ms, capture_ms, scale_ms,
            total_ms = ms(started), width = image.width, height = image.height,
            format = settings.format.id(), "screenshot copied");
    } else {
        tracing::info!(target: "hex::screenshots", source_ms, capture_ms, scale_ms,
            total_ms = ms(started), width = image.width, height = image.height,
            artifact = %report.artifact_id, kind = report.kind.id(),
            saved = report.export.is_some(), backed = report.backing.is_some(),
            format = settings.format.id(), "screenshot delivered");
    }
    Ok(report.export)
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
        assert!(
            decoded
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel == &[2, 0, 0, 255])
        );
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
pub(super) struct Shot {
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

pub(super) fn source(
    target: CaptureTarget,
    frozen: Option<&FrozenDisplay>,
) -> anyhow::Result<Shot> {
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
/// the picker, left out of the shot. Visible Capture History is a normal layer-0
/// window, so it stays in; its exact window ID is also exempt in case it uses an
/// auxiliary panel layer. Hex's settings window stays in. Silent dictation
/// context ([`super::quiet`]) leaves them out too.
pub(super) fn exclusions() -> capture_core::Exclusions {
    still_exclusions_for(
        &scrawl_capture::windows::raw_windows(),
        std::process::id() as i32,
        PICKER_WINDOW.load(Ordering::Acquire),
        crate::capture_host::history_window(),
    )
}

fn still_exclusions_for(
    windows: &[scrawl_capture::windows::RawWindow],
    pid: i32,
    picker: u32,
    history: Option<u32>,
) -> capture_core::Exclusions {
    let history = history.filter(|&id| id != 0 && id != picker);
    let mut excluded: Vec<u32> = windows
        .iter()
        .filter(|w| w.pid == pid && w.layer != 0 && Some(w.id) != history)
        .map(|w| w.id)
        .collect();
    if picker != 0 && !excluded.contains(&picker) {
        excluded.push(picker);
    }
    capture_core::Exclusions {
        windows: excluded,
        apps: Vec::new(),
    }
}

#[test]
fn visible_capture_history_is_not_excluded_but_other_overlays_stay_out() {
    use scrawl_capture::windows::RawWindow;

    let raw = |id, pid, layer| RawWindow {
        id,
        pid,
        owner: "Hex".into(),
        title: "Hex screenshot history".into(),
        bounds: [0.0, 0.0, 1140.0, 760.0],
        layer,
        alpha: 1.0,
    };
    let windows = [
        raw(10, 7, 27),
        raw(11, 7, 25),
        raw(12, 7, 0),
        raw(13, 7, 27),
        raw(14, 9, 27),
        raw(15, 7, 0),
    ];
    assert_eq!(
        still_exclusions_for(&windows, 7, 20, Some(10)).windows,
        vec![11, 13, 20]
    );
    assert_eq!(
        still_exclusions_for(&windows, 7, 20, None).windows,
        vec![10, 11, 13, 20]
    );
    assert_eq!(
        still_exclusions_for(&windows, 7, 20, Some(13)).windows,
        vec![10, 11, 20]
    );
    assert_eq!(
        still_exclusions_for(&windows, 7, 20, Some(14)).windows,
        vec![10, 11, 13, 20]
    );
    assert_eq!(
        still_exclusions_for(&windows, 7, 10, Some(10)).windows,
        vec![10, 11, 13]
    );
    let layer_zero_history = still_exclusions_for(&windows, 7, 20, Some(15)).windows;
    assert!(
        !layer_zero_history.contains(&15),
        "a visible layer-0 Capture History window stays in still screenshots"
    );
    assert_eq!(
        layer_zero_history,
        vec![10, 11, 13, 20],
        "other Hex overlays and the picker stay excluded"
    );
}
