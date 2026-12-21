//! Capture the desktop before the picker can take mouse input from the app
//! underneath. A picker can cross displays, or switch from Record to Shot;
//! its first frame and its last crop must use the same opening pixels.

use crate::capture_host::CaptureTarget;
use crate::rune_ui::capture_capsule::picker::{FrozenDisplay, PickerDisplay};
use scrawl_capture::screens::Screen;

/// Rune's Pixels clones share storage. Only the selected rows are copied,
/// on the export worker, never on the event tap.
#[derive(Clone)]
pub(super) struct Desktop(pub(super) Vec<FrozenDisplay>);

impl Desktop {
    pub(super) fn select(&self, display: PickerDisplay) -> Option<FrozenDisplay> {
        self.0
            .iter()
            .find(|frame| frame.display_id == display.id && frame.matches(display.bounds))
            .cloned()
    }
}

pub(super) fn resolve(
    frame: &FrozenDisplay,
    target: CaptureTarget,
) -> anyhow::Result<(capture_core::Image, f64)> {
    let bounds = frame.frame;
    let rect = match target {
        CaptureTarget::Area { rect } => rect,
        CaptureTarget::Display { .. } => bounds,
        _ => anyhow::bail!("unexpected frozen target"),
    };
    frame
        .pixels
        .with_rgba(|w, h, rgba| {
            let image = crop_pixels(w, h, rgba, bounds, rect)?;
            Some((image, f64::from(w) / bounds[2]))
        })
        .flatten()
        .ok_or_else(|| anyhow::anyhow!("invalid frozen selection"))
}

/// All displays must finish before even queuing the picker. Never substitute
/// pixels from after the overlay appeared for a failed or missing frame.
fn capture_displays(
    displays: &[Screen],
    capture: impl Fn(u32) -> anyhow::Result<capture_core::Image> + Sync,
) -> anyhow::Result<Desktop> {
    anyhow::ensure!(!displays.is_empty(), "no displays to freeze");
    let frames = std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for display in displays {
            let capture = &capture;
            jobs.push(std::thread::Builder::new().spawn_scoped(scope, move || {
                let image = capture(display.id)?;
                let pixels = rune::Pixels::from_rgba(image.width, image.height, image.rgba);
                Ok(FrozenDisplay::new(display.id, display.frame, pixels))
            })?);
        }
        jobs.into_iter()
            .map(|job| {
                job.join()
                    .map_err(|_| anyhow::anyhow!("display capture stopped"))?
            })
            .collect::<anyhow::Result<Vec<_>>>()
    })?;
    Ok(Desktop(frames))
}

/// No freeze requested, a complete snapshot, or a failed/timed-out attempt.
/// Failure must never be mistaken for the user's live-capture preference.
pub(super) enum Opening {
    Live,
    Frozen(Desktop),
    Failed,
}

impl Opening {
    pub(super) fn frames(&self) -> Vec<FrozenDisplay> {
        match self {
            Self::Frozen(desktop) => desktop.0.clone(),
            _ => Vec::new(),
        }
    }
}

// Bound the whole operation, including discovery. ScreenCaptureKit's own
// synchronous waits can each take 30 seconds and cannot be interrupted.
const OPEN_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

fn bounded(
    deadline: std::time::Instant,
    capture: impl FnOnce() -> anyhow::Result<Desktop> + Send + 'static,
) -> Opening {
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let worker = std::thread::Builder::new()
        .name("hex-screenshot-displays".into())
        .spawn(move || {
            let _ = send.send(capture());
        });
    if worker.is_err() {
        return Opening::Failed;
    }
    // Only the receiver can stage the picker. Dropping it discards late
    // completions, including after a recording-only fallback has opened.
    match receive.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        Ok(Ok(desktop)) if std::time::Instant::now() <= deadline => Opening::Frozen(desktop),
        _ => Opening::Failed,
    }
}

fn still_options(
    exclude: capture_core::Exclusions,
    hide_desktop_icons: bool,
) -> capture_core::ScreenshotOptions {
    capture_core::ScreenshotOptions::new(exclude)
        .with_cursor(false)
        .with_hide_desktop_icons(hide_desktop_icons)
}

pub(super) fn open(
    id: u64,
    hide_desktop_icons: bool,
    ready: impl FnOnce(Opening) + Copy + Send + 'static,
) {
    let deadline = std::time::Instant::now() + OPEN_BUDGET;
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-freeze".into())
        .spawn(move || {
            if !super::front().picker_waiting(id) {
                return;
            }
            let opening = bounded(deadline, move || {
                // Allow immediate re-entry without accumulating blocked native
                // jobs if a display has stopped responding.
                static SLOTS: [std::sync::Mutex<()>; 2] = [const { std::sync::Mutex::new(()) }; 2];
                let _slot = SLOTS
                    .iter()
                    .find_map(|s| s.try_lock().ok())
                    .ok_or_else(|| anyhow::anyhow!("display captures still pending"))?;
                let displays = scrawl_capture::screens::displays();
                let options = still_options(super::take::exclusions(), hide_desktop_icons);
                // One snapshot and one opt-in predicate for every frozen display.
                let session = capture_core::ScreenshotSession::open()?;
                capture_displays(&displays, |display| {
                    anyhow::ensure!(super::front().picker_waiting(id), "picker closed");
                    Ok(session.capture(&capture_core::Source::Display(display), &options)?)
                })
            });
            if super::front().picker_waiting(id) {
                ready(opening);
            }
        });
    if spawned.is_err() {
        ready(Opening::Failed);
    }
}

/// `rect`, global points, cut from `image`, which covers `display_frame`,
/// also global points, as a pure pixel copy.
///
/// ScreenCaptureKit's own region capture samples at fractional `sourceRect`
/// coordinates and softens the result. Cutting a whole-display image here
/// instead keeps every saved pixel one of the frozen frame's own; the edges
/// land on the nearest whole pixel, so odd crop sizes are kept as they fall.
pub(super) fn crop(
    image: &capture_core::Image,
    display_frame: [f64; 4],
    rect: [f64; 4],
) -> Option<capture_core::Image> {
    crop_pixels(image.width, image.height, &image.rgba, display_frame, rect)
}

fn crop_pixels(
    w: u32,
    h: u32,
    bytes: &[u8],
    display_frame: [f64; 4],
    rect: [f64; 4],
) -> Option<capture_core::Image> {
    let [dx, dy, dw, dh] = display_frame;
    let [x, y, width, height] = rect;
    if !display_frame.into_iter().chain(rect).all(f64::is_finite)
        || dw <= 0.0
        || dh <= 0.0
        || width <= 0.0
        || height <= 0.0
    {
        return None;
    }
    if w == 0 || h == 0 || bytes.len() != (w as usize).checked_mul(h as usize)?.checked_mul(4)? {
        return None;
    }
    let (image_w, image_h) = (f64::from(w), f64::from(h));
    let sx = image_w / dw;
    let sy = image_h / dh;
    if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
        return None;
    }
    // A positive selection inside the display keeps at least one pixel.
    let span = |start: f64, len: f64, origin: f64, scale: f64, limit: u32| -> Option<(u32, u32)> {
        let lo = (start - origin) * scale;
        let hi = (start + len - origin) * scale;
        let pixels = f64::from(limit);
        if hi <= 0.0 || lo >= pixels {
            return None;
        }
        let edge = |v: f64| v.round().clamp(0.0, pixels) as u32;
        let (mut first, mut end) = (edge(lo), edge(hi));
        if end <= first {
            let pixel = lo.floor().clamp(0.0, f64::from(limit.saturating_sub(1))) as u32;
            first = pixel;
            end = pixel + 1;
        }
        Some((first, end))
    };
    let (x0, x1) = span(x, width, dx, sx, w)?;
    let (y0, y1) = span(y, height, dy, sy, h)?;
    let stride = w as usize * 4;
    let row_len = (x1 - x0) as usize * 4;
    let mut rgba = Vec::with_capacity(row_len * (y1 - y0) as usize);
    for row in y0..y1 {
        let start = row as usize * stride + x0 as usize * 4;
        rgba.extend_from_slice(&bytes[start..start + row_len]);
    }
    Some(capture_core::Image {
        width: x1 - x0,
        height: y1 - y0,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(id: u32, frame: [f64; 4]) -> Screen {
        Screen {
            id,
            frame,
            visible: frame,
            scale: 2.0,
            safe_top: 0.0,
        }
    }

    #[test]
    fn frozen_displays_share_the_opt_in_icon_exclusion() {
        let excluded = capture_core::Exclusions {
            windows: vec![7],
            apps: Vec::new(),
        };
        let hidden = still_options(excluded.clone(), true);
        assert!(hidden.hide_desktop_icons);
        assert!(!hidden.cursor);
        assert_eq!(hidden.long_edge, None);
        assert_eq!(hidden.exclude, excluded);
        assert!(!still_options(capture_core::Exclusions::default(), false).hide_desktop_icons);
    }

    #[test]
    fn every_display_finishes_before_presentation_can_dismiss_the_hover() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        let displays = [screen(1, [0., 0., 4., 2.]), screen(2, [-4., -1., 4., 2.])];
        let hovering = AtomicBool::new(true);
        let done = AtomicU32::new(0);
        let desktop = capture_displays(&displays, |id| {
            let mut frame = image(8, 4);
            assert!(hovering.load(Ordering::Acquire));
            frame.rgba[8] = 200 + id as u8;
            done.fetch_or(id, Ordering::Release);
            Ok(frame)
        })
        .unwrap();
        assert_eq!(done.load(Ordering::Acquire), 3);
        hovering.store(false, Ordering::Release);
        for display in displays {
            let [x, y, ..] = display.frame;
            let area = CaptureTarget::Area {
                rect: [x + 1., y, 2., 2.],
            };
            let chosen = PickerDisplay {
                id: display.id,
                bounds: display.frame.map(|v| v as f32),
                target: area,
            };
            let selected = desktop.select(chosen).unwrap();
            let (cut, scale) = resolve(&selected, area).unwrap();
            assert_eq!(scale, 2.);
            assert_eq!(cut.rgba[0], 200 + display.id as u8);
            let full = CaptureTarget::Display { at: [x, y] };
            let (frame, _) = resolve(&selected, full).unwrap();
            assert_eq!(frame.rgba[8], cut.rgba[0]);
            assert!(desktop.select(PickerDisplay { id: 3, ..chosen }).is_none());
            assert!(
                desktop
                    .select(PickerDisplay {
                        bounds: [x as f32, y as f32, 8., 4.],
                        ..chosen
                    })
                    .is_none()
            );
        }
    }

    #[test]
    fn permission_to_export_preserves_the_pixels_shown_on_each_display() {
        use super::super::{
            Effect, Key, RETURN, Shortcuts, Take, Taken, permission,
            picker::{Front, Open, PermissionOutcome, Purpose},
            take,
        };
        use crate::app_settings::RecordKind;
        use crate::rune_ui::capture_capsule::picker::exercise_picker;
        use std::sync::{Arc, Mutex};
        use std::time::Instant;

        let mut a = screen(1, [0., 0., 640., 360.]);
        a.scale = 1.;
        let b = screen(2, [-640., 0., 640., 360.]);
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut controller = Front::new();
        let id = controller
            .begin_picker(Purpose::Shot, RecordKind::Screen)
            .unwrap();
        let trace = events.clone();
        let (send, recv) = std::sync::mpsc::channel();
        assert!(permission::open(
            false,
            || true,
            move |allowed, _| {
                assert!(allowed && controller.begin_freeze(id));
                trace.lock().unwrap().push("permission");
                let mut keys = Taken::default();
                let shortcuts = Shortcuts {
                    unified: true,
                    ..Default::default()
                };
                for down in [true, false] {
                    let key = Key {
                        code: RETURN,
                        down,
                        flags: 0,
                        repeat: false,
                    };
                    assert_eq!(
                        keys.decide(key, shortcuts, controller.open(|| false), false, false),
                        (Take::AfterListener, Effect::None)
                    );
                }
                trace.lock().unwrap().push("return consumed");
                let opening = bounded(Instant::now() + OPEN_BUDGET, move || {
                    capture_displays(&[a, b], |display| {
                        let (width, height, color) = if display == 1 {
                            (640, 360, [255, 0, 0, 255])
                        } else {
                            (1280, 720, [0, 255, 0, 255])
                        };
                        let rgba = color.repeat((width * height) as usize);
                        trace.lock().unwrap().push(if display == 1 {
                            "captured A"
                        } else {
                            "captured B"
                        });
                        Ok(capture_core::Image {
                            width,
                            height,
                            rgba,
                        })
                    })
                });
                send.send((controller, opening)).unwrap();
            },
            |_| panic!("unexpected permission request")
        ));
        let (mut controller, opening) = recv.try_recv().unwrap();
        let frames = opening.frames();
        assert!(matches!(
            controller.stage_picker(id, true, true, 0, opening),
            PermissionOutcome::Allowed(_)
        ));
        assert_eq!(controller.open(|| false), Open::Picker);
        let (display, target) = exercise_picker(id, frames, events.clone());
        assert_eq!(display.id, b.id);
        let selected = controller.frozen_pick(target, Some(display)).unwrap();
        assert_eq!(controller.picker_take(), Some((id, Purpose::Shot)));
        let bytes = take::fixture_png(target, &selected, &[a, b]).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!((info.width, info.height), (1280, 720));
        assert_eq!(reader.info().pixel_dims.unwrap().xppu, 5669);
        assert!(
            decoded
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px == &[0, 255, 0, 255])
        );
        let mut events = events.lock().unwrap();
        events.push("export");
        // Only capture completions can legitimately arrive in either order.
        events[2..4].sort();
        assert_eq!(
            &*events,
            &[
                "permission",
                "return consumed",
                "captured A",
                "captured B",
                "read pointer",
                "place A",
                "accept input",
                "show",
                "read pointer",
                "place B",
                "pick",
                "release input",
                "export"
            ]
        );
    }

    #[test]
    fn missing_or_partial_desktops_never_present_a_live_picker() {
        let displays = [screen(1, [0., 0., 4., 2.]), screen(2, [4., 0., 4., 2.])];
        for screens in [&displays[..], &displays[..0]] {
            assert!(
                capture_displays(screens, |id| {
                    anyhow::ensure!(id == 1, "capture failed");
                    Ok(image(8, 4))
                })
                .is_err()
            );
        }
    }

    #[test]
    fn a_failed_or_timed_out_freeze_can_only_stage_recording() {
        use super::super::picker::{Front, Open, PermissionOutcome, Purpose};
        use crate::app_settings::RecordKind;
        use std::time::Instant;
        for purpose in [Purpose::Record, Purpose::Shot, Purpose::Text] {
            for timeout in [false, true] {
                let mut front = Front::new();
                let id = front
                    .begin_picker(Purpose::Record, RecordKind::Screen)
                    .unwrap();
                assert!(front.begin_freeze(id));
                front.picker_chord(purpose, true);
                let opening = if timeout {
                    let (release, blocked) = std::sync::mpsc::channel();
                    let result = bounded(Instant::now(), move || {
                        blocked.recv().unwrap();
                        Ok(Desktop(Vec::new()))
                    });
                    release.send(()).unwrap();
                    result
                } else {
                    bounded(Instant::now() + OPEN_BUDGET, || {
                        capture_displays(
                            &[screen(1, [0., 0., 4., 2.]), screen(2, [4., 0., 4., 2.])],
                            |display| {
                                anyhow::ensure!(display == 1, "secondary unavailable");
                                Ok(image(8, 4))
                            },
                        )
                    })
                };
                assert!(matches!(opening, Opening::Failed));
                let outcome = front.stage_picker(id, true, true, 2, opening);
                if purpose == Purpose::Record {
                    assert!(matches!(outcome, PermissionOutcome::Allowed(_)));
                    assert!(!front.is_unified());
                    assert!(front.picker_set_purpose(Purpose::Shot).is_none());
                    assert!(front.picker_chord(Purpose::Text, true).is_none());
                    assert!(front.picker_flip().is_none());
                    assert_eq!(front.picker_take(), Some((id, Purpose::Record)));
                } else {
                    assert_eq!(outcome, PermissionOutcome::Denied);
                }
                assert_eq!(front.open(|| false), Open::Nothing);
            }
        }
    }

    #[test]
    fn cancelled_freeze_cannot_publish_into_a_reopened_session() {
        use super::super::picker::{Front, Open, PermissionOutcome, Purpose};
        use crate::app_settings::RecordKind;
        use std::sync::Mutex;

        let front = Mutex::new(Front::new());
        let old = front
            .lock()
            .unwrap()
            .begin_picker(Purpose::Shot, RecordKind::Area)
            .unwrap();
        assert!(front.lock().unwrap().begin_freeze(old));
        let next = Mutex::new(None);
        let desktop = capture_displays(&[screen(1, [0., 0., 4., 2.])], |_| {
            let mut picker = front.lock().unwrap();
            assert_eq!(picker.open(|| false), Open::Freezing);
            assert!(picker.picker_take_unified().is_none());
            assert_eq!(picker.cancel_picker(), Some(old));
            *next.lock().unwrap() = picker.begin_picker(Purpose::Shot, RecordKind::Area);
            Ok(image(8, 4))
        })
        .unwrap();
        let mut picker = front.lock().unwrap();
        assert_eq!(
            picker.stage_picker(old, true, true, 0, Opening::Frozen(desktop)),
            PermissionOutcome::Stale
        );
        assert_eq!(
            picker.stage_picker(old, true, true, 0, Opening::Failed),
            PermissionOutcome::Stale
        );
        assert_eq!(picker.open(|| false), Open::PickerAsking);
        assert!(picker.picker_waiting(next.lock().unwrap().unwrap()));
    }

    /// `width` × `height` pixels whose red and green channels name their
    /// column and row, so a cut's origin and size are both visible.
    fn image(width: u32, height: u32) -> capture_core::Image {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[x as u8, y as u8, (x + y) as u8, 255]);
            }
        }
        capture_core::Image {
            width,
            height,
            rgba,
        }
    }

    fn pixel(image: &capture_core::Image, x: u32, y: u32) -> [u8; 4] {
        let at = (y as usize * image.width as usize + x as usize) * 4;
        image.rgba[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn a_whole_display_crop_keeps_the_frozen_pixels() {
        let image = image(8, 4);
        assert_eq!(
            crop(&image, [0.0, 0.0, 4.0, 2.0], [0.0, 0.0, 4.0, 2.0]),
            Some(image.clone()),
            "2× display, whole frame: identity"
        );
        assert_eq!(
            crop(&image, [100.0, 50.0, 4.0, 2.0], [100.0, 50.0, 4.0, 2.0]),
            Some(image),
            "a display away from the origin still crops to itself"
        );
    }

    #[test]
    fn an_area_crop_takes_its_frozen_pixels_and_keeps_odd_sizes() {
        let image = image(8, 4);
        // At 2×, a one-point square from (1, 1) is pixels (2, 2)-(3, 3).
        let cut = crop(&image, [0.0, 0.0, 4.0, 2.0], [1.0, 1.0, 1.0, 1.0]).unwrap();
        assert_eq!((cut.width, cut.height), (2, 2));
        assert_eq!(pixel(&cut, 0, 0), [2, 2, 4, 255]);
        // Fractional edges round to the nearest whole pixel; the width may
        // be odd when only one edge rounds outward.
        let cut = crop(&image, [0.0, 0.0, 4.0, 2.0], [1.1, 0.4, 1.3, 0.5]).unwrap();
        assert_eq!((cut.width, cut.height), (3, 1));
        assert_eq!(pixel(&cut, 0, 0), [2, 1, 3, 255]);
        assert_eq!(cut.rgba, image.rgba[40..52]);
    }

    #[test]
    fn tiny_positive_area_limits_crop_to_at_least_one_pixel() {
        let image = image(8, 4);
        let cut = crop(&image, [0.0, 0.0, 4.0, 2.0], [1.0, 0.5, 0.1, 0.1]).unwrap();
        assert_eq!((cut.width, cut.height), (1, 1));
        assert_eq!(pixel(&cut, 0, 0), [2, 1, 3, 255]);
        let edge = crop(&image, [0.0, 0.0, 4.0, 2.0], [3.95, 1.95, 0.05, 0.05]).unwrap();
        assert_eq!((edge.width, edge.height), (1, 1));
        assert_eq!(pixel(&edge, 0, 0), [7, 3, 10, 255]);
        assert_eq!(
            crop(&image, [0.0, 0.0, 4.0, 2.0], [1.0, 1.0, 0.0, 1.0]),
            None
        );
        assert_eq!(
            crop(&image, [0.0, 0.0, 4.0, 2.0], [4.0, 0.0, 1.0, 1.0]),
            None
        );
    }

    #[test]
    fn a_crop_is_clipped_to_the_display_edges() {
        let image = image(8, 4);
        let cut = crop(&image, [0.0, 0.0, 4.0, 2.0], [-1.0, -1.0, 2.0, 2.0]).unwrap();
        assert_eq!((cut.width, cut.height), (2, 2));
        assert_eq!(pixel(&cut, 0, 0), [0, 0, 0, 255]);
        assert_eq!(
            crop(&image, [0.0, 0.0, 4.0, 2.0], [5.0, 3.0, 1.0, 1.0]),
            None,
            "nothing of the area is on the display"
        );
    }

    #[test]
    fn a_crop_from_another_display_frame_uses_the_rects_global_points() {
        let image = image(8, 4);
        let cut = crop(&image, [100.0, 50.0, 4.0, 2.0], [101.0, 51.0, 1.0, 1.0]).unwrap();
        assert_eq!((cut.width, cut.height), (2, 2));
        assert_eq!(pixel(&cut, 0, 0), [2, 2, 4, 255]);
    }

    #[test]
    fn a_bad_frame_or_rect_never_panics_and_crops_nothing() {
        let image = image(8, 4);
        for (frame, rect) in [
            ([0.0, 0.0, 0.0, 2.0], [0.0, 0.0, 1.0, 1.0]),
            ([0.0, 0.0, 4.0, 2.0], [0.0, 0.0, 0.0, 1.0]),
            ([0.0, 0.0, f64::NAN, 2.0], [0.0, 0.0, 1.0, 1.0]),
            ([0.0, 0.0, 4.0, 2.0], [f64::INFINITY, 0.0, 1.0, 1.0]),
        ] {
            assert_eq!(crop(&image, frame, rect), None);
        }
        let broken = capture_core::Image {
            width: 8,
            height: 4,
            rgba: vec![0; 3],
        };
        assert_eq!(
            crop(&broken, [0.0, 0.0, 4.0, 2.0], [0.0, 0.0, 1.0, 1.0]),
            None
        );
    }
}
