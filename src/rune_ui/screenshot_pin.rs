//! One independent Rune panel per pinned still. All geometry is in global
//! macOS points; the primary display is the origin even on another screen.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{NSApplication, NSApplicationDidChangeScreenParametersNotification};
use objc2_foundation::{NSNotification, NSNotificationCenter};
use rune::{
    Anim, Cursor, Cx, Drag, El, Image, Key, KeyEvent, KeyPolicy, OverlayHandle, OverlayInput,
    OverlayLevel, OverlayOptions, OverlayPlacement, OverlaySpec, Phase, Tx, el, text,
};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};
use scrawl_capture::screens::{self, Rect, Screen};

use super::controls::{CAPSULE, METRICS, Paint};
use crate::desktop::i18n::tr;

type Present = Box<dyn Fn(Image, [u32; 2], Option<HistoryPin>) + Send + Sync>;
static PRESENT: OnceLock<Present> = OnceLock::new();

pub(crate) fn install<S: 'static>(app: &rune::App<S>) {
    let app = app.handle();
    let _ = PRESENT.set(Box::new(move |image, size, history| {
        let panel = app.overlay(move || build(image, size, history));
        let handle = panel.clone();
        panel.update(move |pin, _| {
            if !crate::labs::screenshots()
                || pin.history.as_ref().is_some_and(|entry| {
                    !crate::app_settings::screenshot_settings().history_enabled
                        || !entry.attach(&handle)
                })
            {
                handle.close();
                return;
            }
            pin.observer = Some(DisplayObserver::new(handle.clone()));
            handle.show();
            pin.handle = Some(handle);
        });
    }));
}

fn failed() {
    super::live_text::show_notice(tr("Couldn't open").to_owned(), Duration::from_secs(2));
}

/// Open the descriptor before returning to the caller: even if dismissal
/// unlinks a temporary file immediately, the worker still reads that inode.
/// Returns whether the decode worker started.
pub(crate) fn open(path: PathBuf) -> bool {
    if !crate::labs::screenshots() {
        return false;
    }
    let (Some(present), Ok(file)) = (PRESENT.get(), File::open(path)) else {
        failed();
        return false;
    };
    if std::thread::Builder::new()
        .name("hex-screenshot-pin".into())
        .spawn(move || match decode(file) {
            Some((image, size)) if crate::labs::screenshots() => present(image, size, None),
            Some(_) => {}
            None => failed(),
        })
        .is_err()
    {
        failed();
        return false;
    }
    true
}

// Reserve the ID through decode and presentation. A new history worker can
// cancel a pending pin even before Rune has handed it a panel.
type Slot = Arc<OnceLock<OverlayHandle<Pin>>>;
static HISTORY: Mutex<BTreeMap<u64, Slot>> = Mutex::new(BTreeMap::new());

fn history() -> std::sync::MutexGuard<'static, BTreeMap<u64, Slot>> {
    HISTORY.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn history_pinned(id: u64) -> bool {
    history().contains_key(&id)
}

struct HistoryPin {
    id: u64,
    slot: Slot,
    on_close: fn(),
}

impl HistoryPin {
    fn current(&self, pins: &BTreeMap<u64, Slot>) -> bool {
        pins.get(&self.id)
            .is_some_and(|slot| Arc::ptr_eq(slot, &self.slot))
    }

    fn attach(&self, handle: &OverlayHandle<Pin>) -> bool {
        let pins = history();
        self.current(&pins) && self.slot.set(handle.clone()).is_ok()
    }
}

impl Drop for HistoryPin {
    fn drop(&mut self) {
        let mut pins = history();
        if self.current(&pins) {
            pins.remove(&self.id);
            drop(pins);
            (self.on_close)();
        }
    }
}

/// Run on the history actions worker. Returns the requested pin state, or
/// None on failure. External dismissal wakes history to requery the ID.
pub(super) fn toggle_history(id: u64, path: PathBuf, on_close: fn()) -> Option<bool> {
    let mut pins = history();
    if let Some(slot) = pins.remove(&id) {
        drop(pins);
        if let Some(handle) = slot.get() {
            handle.close();
        }
        return Some(false);
    }
    let present = PRESENT.get()?;
    let entry = HistoryPin {
        id,
        slot: Arc::default(),
        on_close,
    };
    pins.insert(id, entry.slot.clone());
    drop(pins);
    if !crate::labs::screenshots() || !crate::app_settings::screenshot_settings().history_enabled {
        return None;
    }
    let (image, size) = decode(File::open(path).ok()?)?;
    if !entry.current(&history()) {
        return Some(false);
    }
    present(image, size, Some(entry));
    Some(true)
}

fn decode(file: File) -> Option<(Image, [u32; 2])> {
    const MAX_BYTES: u64 = 256 * 1024 * 1024;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES
        || !(bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(b"\xff\xd8\xff"))
    {
        return None;
    }
    let cache = rune::ImageCache::new(Arc::new(|| {}));
    let image = cache.load_with_limits(bytes, rune::ImageLimits::new().with_first_frame_only(true));
    let size = image.wait().ok()?;
    Some((image, size))
}

// Native sharing flags alone don't exclude windows from ScreenCaptureKit.
// The still filter already excludes Hex's nonzero layers. Recording filters
// can also include these IDs when other Hex overlays are explicitly visible.
static WINDOWS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub(crate) fn excluded_windows() -> Vec<u32> {
    WINDOWS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[derive(Default)]
struct WindowId(Option<u32>);

impl WindowId {
    fn replace(&mut self, id: Option<u32>) {
        let mut windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        windows.retain(|&w| Some(w) != self.0);
        self.0 = id;
        windows.extend(id);
        drop(windows);
        crate::capture_host::sync_screenshot_pin_windows();
    }
}

impl Drop for WindowId {
    fn drop(&mut self) {
        self.replace(None);
    }
}

// Listen only for the life of this panel. No polling or idle redraws.
struct DisplayObserver(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl DisplayObserver {
    fn new(handle: OverlayHandle<Pin>) -> Self {
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            handle.update(|pin, _| {
                pin.drag = None;
                pin.recover(&screens::current());
            });
        });
        // SAFETY: the center copies the block, which owns only a thread-safe
        // handle. AppKit objects and panel state stay on the UI thread.
        Self(unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
                None,
                &block,
            )
        })
    }
}

impl Drop for DisplayObserver {
    fn drop(&mut self) {
        // SAFETY: this is the token returned by the same notification center.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(self.0.as_ref()) };
    }
}

struct Pin {
    image: Image,
    history: Option<HistoryPin>,
    frame: Rect,
    handle: Option<OverlayHandle<Pin>>,
    observer: Option<DisplayObserver>,
    hovered: bool,
    focused: bool,
    drag: Option<Grab>,
}

struct Grab {
    start: Rect,
    pointer: [f64; 2],
    bounds: Option<Rect>,
}

fn placement([x, y, w, h]: Rect) -> OverlayPlacement {
    OverlayPlacement::Rect {
        x: x as f32,
        y: y as f32,
        width: w as f32,
        height: h as f32,
    }
}

/// Capture History's live outer frame in global top-left points. Called on
/// the UI thread while building the overlay panel.
fn history_frame(displays: &[Screen]) -> Option<Rect> {
    let number = crate::capture_host::history_window()?;
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    let rect = app.windowWithWindowNumber(number as isize)?.frame();
    Some(screens::flip(
        [
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        ],
        displays.first()?.frame[3],
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Fresh,
    History,
}

// History pins stay compact in the corner so the timeline remains readable.
const HISTORY_FIT: f64 = 0.45;

fn place(
    visible: Rect,
    source: Source,
    anchor: Option<Rect>,
    [w, h]: [u32; 2],
    scale: f64,
    open_pins: usize,
) -> Rect {
    let [x, y, width, height] = visible;
    let w = f64::from(w) / scale;
    let h = f64::from(h) / scale;
    let fit = (0.5 * width / w).min(0.5 * height / h).min(1.);
    let stagger = (open_pins % 6) as f64 * f64::from(METRICS.section_gap);
    match source {
        Source::Fresh => constrain(
            [
                x + (width - w * fit) / 2. + stagger,
                y + (height - h * fit) / 2. + stagger,
                w * fit,
                h * fit,
            ],
            visible,
        ),
        Source::History => {
            let margin = f64::from(METRICS.row_px);
            let (target, fit) = match anchor {
                Some([ax, ay, aw, ah]) => (
                    [ax, ay, aw],
                    fit.min((HISTORY_FIT * aw / w).min(HISTORY_FIT * ah / h)),
                ),
                None => ([x, y, width], fit),
            };
            let [tx, ty, tw] = target;
            constrain(
                [
                    tx + tw - w * fit - margin - stagger,
                    ty + margin + stagger,
                    w * fit,
                    h * fit,
                ],
                visible,
            )
        }
    }
}

fn build(image: Image, [w, h]: [u32; 2], history: Option<HistoryPin>) -> (OverlaySpec<Pin>, Pin) {
    let displays = screens::current();
    let pointer = screens::pointer().unwrap_or_default();
    let from_history = history.is_some();
    let anchor = if from_history {
        history_frame(&displays)
    } else {
        None
    };
    let screen = anchor
        .and_then(|anchor| screens::index_for_rect(&displays, anchor))
        .or_else(|| screens::index_at(&displays, pointer))
        .map(|i| displays[i]);
    let visible = screen.map_or([0., 0., 640., 480.], |s| s.visible);
    let scale = screen.map_or(1., |s| s.scale);
    let source = if from_history {
        Source::History
    } else {
        Source::Fresh
    };
    let frame = place(
        visible,
        source,
        anchor,
        [w, h],
        scale,
        excluded_windows().len(),
    );
    let mut window = WindowId::default();
    let spec = OverlaySpec::new(
        "Hex screenshot pin",
        (frame[2] as f32, frame[3] as f32),
        view,
    )
    .options(OverlayOptions {
        placement: Some(placement(frame)),
        level: OverlayLevel::Status,
        exclude_from_capture: true,
        input: OverlayInput::All,
        keys: KeyPolicy::OnDemand,
        ..Default::default()
    })
    .on_created(move |created| window.replace(created.window_number))
    .on_availability(|pin, status, _| {
        if status == rune::Availability::Unavailable {
            pin.close();
            failed();
        }
    })
    .on_key(on_key);
    (
        spec,
        Pin {
            image,
            history,
            frame,
            handle: None,
            observer: None,
            hovered: false,
            focused: false,
            drag: None,
        },
    )
}

// Keep the image proportional. For a very thin selection the panel adds
// letterboxing so both controls remain reachable without enlarging a pixel
// strip to many screens wide.
const MIN_SIDE: f64 = (CAPSULE.close + 2. * CAPSULE.chip_inset) as f64;

fn constrain([x, y, w, h]: Rect, [left, top, width, height]: Rect) -> Rect {
    let fit = (width / w)
        .min(height / h)
        .min((2. * MIN_SIDE / w.max(h)).max(1.));
    let w = (w * fit).max(MIN_SIDE).min(width);
    let h = (h * fit).max(MIN_SIDE).min(height);
    [
        x.clamp(left, left + (width - w)),
        y.clamp(top, top + (height - h)),
        w,
        h,
    ]
}

fn resize([x, y, w, h]: Rect, dx: f64, dy: f64) -> Rect {
    let scale = (1. + (dx * w + dy * h) / (w * w + h * h)).max(MIN_SIDE / w.min(h));
    [x, y, w * scale, h * scale]
}

impl Pin {
    fn close(&mut self) {
        self.history = None;
        self.observer = None;
        if let Some(handle) = self.handle.take() {
            handle.close();
        }
    }

    fn place(&mut self, frame: Rect) {
        self.frame = frame;
        if let Some(handle) = &self.handle {
            handle.set_placement(Some(placement(frame)));
        }
    }

    fn recover(&mut self, displays: &[Screen]) {
        if let Some(i) = screens::index_for_rect(displays, self.frame) {
            self.place(constrain(self.frame, displays[i].visible));
        }
    }

    fn zoom(&mut self, steps: i32) {
        let [_, _, w, h] = self.frame;
        let delta = f64::from(steps) / 10.;
        self.frame = resize(self.frame, w * delta, h * delta);
        self.recover(&screens::current());
    }

    fn drag(&mut self, event: &Drag, grip: bool) {
        // Rune's local drag delta changes when we move the window itself.
        let Some(pointer) = screens::pointer() else {
            return;
        };
        if event.phase == Phase::Down {
            let bounds = if grip {
                let displays = screens::current();
                screens::index_for_rect(&displays, self.frame).map(|i| displays[i].visible)
            } else {
                None
            };
            self.drag = Some(Grab {
                start: self.frame,
                pointer,
                bounds,
            });
            return;
        }
        let Some(&Grab {
            start,
            pointer: [x, y],
            bounds,
        }) = self.drag.as_ref()
        else {
            return;
        };
        let dx = pointer[0] - x;
        let dy = pointer[1] - y;
        if let Some([left, top, width, height]) = bounds {
            let [x, y, ..] = start;
            self.place(constrain(
                resize(start, dx, dy),
                [x, y, (left + width - x).max(1.), (top + height - y).max(1.)],
            ));
        } else {
            self.place([start[0] + dx, start[1] + dy, start[2], start[3]]);
        }
        if event.phase == Phase::Up {
            self.drag = None;
            self.recover(&screens::current());
        }
    }
}

fn on_key(pin: &mut Pin, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key == Key::Escape || event.is_command('w') {
        pin.close();
        return true;
    }
    if let Key::Text(t) = &event.key {
        let steps = match t.as_str() {
            "+" | "=" => 1,
            "-" => -1,
            _ => return false,
        };
        tx.instant();
        pin.zoom(steps);
        return true;
    }
    if tx.focused() == Some("pin-resize") {
        return false;
    }
    let step = if event.mods.shift {
        f64::from(METRICS.row_px)
    } else {
        1.
    };
    let [x, y, w, h] = pin.frame;
    pin.frame = match &event.key {
        Key::Left => [x - step, y, w, h],
        Key::Right => [x + step, y, w, h],
        Key::Up => [x, y - step, w, h],
        Key::Down => [x, y + step, w, h],
        _ => return false,
    };
    tx.instant();
    pin.recover(&screens::current());
    true
}

fn view(pin: &Pin, cx: &mut Cx<Pin>) -> El {
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    let k = p.k;
    let w = pin.frame[2] as f32;
    let h = pin.frame[3] as f32;
    let root = el()
        .key("screenshot-pin")
        .size(w, h)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .role("dialog")
        .label(tr("Screenshot"))
        .fill(k.c.bg_base)
        .pixels_fit(pin.image.pixels(), rune::SurfaceFit::Fit)
        .border(p.hair, k.c.border_base)
        .hit()
        .cursor(Cursor::Grab)
        .on_window_focus(|s: &mut Pin, focused, tx| {
            s.focused = focused;
            tx.instant();
        })
        .hover_tracks_bounds()
        .on_hover_change(|s: &mut Pin, hovered, tx| {
            s.hovered = hovered;
            tx.instant();
        })
        .on_drag(|s: &mut Pin, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            s.drag(d, false);
        });
    if !pin.hovered && !pin.focused && pin.drag.is_none() {
        return root;
    }
    let inset = CAPSULE.chip_inset;
    let side = CAPSULE.close;
    let backing = |x, y| {
        el().absolute(x, y)
            .size(side, side)
            .center()
            .radius(k.radius.lg)
            .fill(k.c.bg_base)
    };
    root.child(
        backing(inset, inset).child(
            IconButton::new(k.glyph.close)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Large)
                .label(tr("Close"))
                .help(tr("Close"))
                .shortcut("Esc")
                .on_press(|s: &mut Pin| s.close())
                .build(k)
                .key("pin-close"),
        ),
    )
    .child(
        backing(w - inset - side, h - inset - side)
            .key("pin-resize")
            .hit()
            .role("slider")
            .label(tr("Resize"))
            .on_step(|s: &mut Pin, steps, tx| {
                tx.instant();
                s.zoom(steps);
            })
            .cursor(Cursor::ResizeNwse)
            .child(text("↘").font(p.title()).color(p.text()))
            .on_drag(|s: &mut Pin, d: &mut Drag, tx: &mut Tx| {
                tx.instant();
                s.drag(d, true);
            }),
    )
}

#[cfg(test)]
mod snapshots;

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn inside(frame: Rect, bounds: Rect) -> bool {
        let [x, y, w, h] = frame;
        let [left, top, width, height] = bounds;
        x >= left - 1e-6
            && y >= top - 1e-6
            && x + w <= left + width + 1e-6
            && y + h <= top + height + 1e-6
    }

    #[test]
    fn fresh_capture_pins_stay_centered_with_a_down_right_stagger() {
        let visible = [0., 38., 1440., 862.];
        let first = place(visible, Source::Fresh, None, [800, 600], 2., 0);
        assert!(close(first[0], (1440. - 400.) / 2.));
        assert!(close(first[1], 38. + (862. - 300.) / 2.));
        assert!(close(first[2], 400.));
        assert!(close(first[3], 300.));
        let second = place(visible, Source::Fresh, None, [800, 600], 2., 1);
        assert!(close(second[0], first[0] + 24.));
        assert!(close(second[1], first[1] + 24.));
    }

    #[test]
    fn history_pins_sit_inside_the_top_right_of_the_history_window() {
        let visible = [0., 38., 1440., 862.];
        let history = [200., 100., 1000., 600.];
        let pin = place(visible, Source::History, Some(history), [800, 600], 2., 0);
        let margin = f64::from(METRICS.row_px);
        assert!(close(pin[0] + pin[2], history[0] + history[2] - margin));
        assert!(close(pin[1], history[1] + margin));
        assert!(pin[2] <= HISTORY_FIT * history[2] + 1e-6);
        assert!(pin[3] <= HISTORY_FIT * history[3] + 1e-6);
        assert!(close(pin[2] / pin[3], 400. / 300.));
        assert!(inside(pin, visible));
    }

    #[test]
    fn history_pins_cascade_down_left_and_stay_clamped_to_the_display() {
        let visible = [0., 0., 1440., 900.];
        let history = [200., 100., 1000., 600.];
        let pins: Vec<_> = (0..6)
            .map(|open| {
                place(
                    visible,
                    Source::History,
                    Some(history),
                    [400, 300],
                    1.,
                    open,
                )
            })
            .collect();
        for pair in pins.windows(2) {
            assert!(close(pair[1][0] - pair[0][0], -24.));
            assert!(close(pair[1][1] - pair[0][1], 24.));
        }
        let small_visible = [0., 0., 800., 400.];
        let small_history = [400., 300., 400., 100.];
        let edge = place(
            small_visible,
            Source::History,
            Some(small_history),
            [800, 600],
            2.,
            2,
        );
        assert!(inside(edge, small_visible));
        assert!(close(
            edge[1] + edge[3],
            small_visible[1] + small_visible[3]
        ));
    }

    #[test]
    fn history_pins_clamp_inside_a_negative_origin_display() {
        let visible = [-1920., -240., 1920., 1000.];
        let history = [-300., -260., 400., 300.];
        let pin = place(visible, Source::History, Some(history), [400, 300], 1., 0);
        assert!(inside(pin, visible));
        assert!(close(pin[1], visible[1]));
        assert!(close(pin[0] + pin[2], visible[0] + visible[2]));
    }

    #[test]
    fn history_pins_without_a_live_window_use_the_display_top_right() {
        let visible = [0., 38., 1440., 862.];
        let pin = place(visible, Source::History, None, [800, 600], 2., 0);
        let margin = f64::from(METRICS.row_px);
        assert!(close(pin[0] + pin[2], visible[0] + visible[2] - margin));
        assert!(close(pin[1], visible[1] + margin));
        assert!(inside(pin, visible));
    }

    #[test]
    fn history_pins_survive_other_closes_and_late_teardown() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static CLOSED: AtomicUsize = AtomicUsize::new(0);
        let reserve = |id| {
            let entry = HistoryPin {
                id,
                slot: Arc::default(),
                on_close: || {
                    CLOSED.fetch_add(1, Ordering::Relaxed);
                },
            };
            history().insert(id, entry.slot.clone());
            entry
        };
        let first = reserve(101);
        let other = reserve(102);
        assert_eq!(toggle_history(101, PathBuf::new(), || {}), Some(false));
        assert!(!history_pinned(101));
        assert!(history_pinned(102));

        let replacement = reserve(101);
        drop(first);
        assert!(history_pinned(101));
        assert_eq!(CLOSED.load(Ordering::Relaxed), 0);
        drop(other);
        assert!(!history_pinned(102));
        assert!(history_pinned(101));
        drop(replacement);
        assert!(!history_pinned(101));
        assert_eq!(CLOSED.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn resize_projects_onto_the_diagonal_and_keeps_the_anchor() {
        let start = [-1400., 100., 400., 200.];
        assert_eq!(resize(start, 200., 100.), [-1400., 100., 600., 300.]);
        let [x, y, w, h] = resize(start, -1000., -1000.);
        assert_eq!([x, y], [-1400., 100.]);
        assert_eq!(w, 2. * h);
        assert!(h >= MIN_SIDE);
    }

    #[test]
    fn negative_origins_menu_bar_and_smaller_replacement_display() {
        let left = [-1920., -240., 1920., 1000.];
        let pinned = constrain([-2100., -400., 1600., 800.], left);
        assert_eq!(pinned, [-1920., -240., 1600., 800.]);
        assert_eq!(
            constrain(pinned, [0., 24., 800., 600.]),
            [0., 24., 800., 400.]
        );
    }

    #[test]
    fn tiny_and_thin_selections_leave_room_for_both_controls() {
        for (w, h) in [(1., 1.), (10000., 2.), (2., 10000.)] {
            let [_, _, width, height] = constrain([0., 0., w, h], [0., 0., 640., 480.]);
            assert!(width.min(height) >= MIN_SIDE);
            assert!(width.max(height) >= 2. * MIN_SIDE);
        }
    }

    #[test]
    fn removing_the_backing_before_decode_keeps_the_original_still() {
        let path = std::env::temp_dir().join(scrawl_capture::pipeline::make_bundle_id());
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[255; 8])
                .unwrap();
        }
        std::fs::write(&path, png).unwrap();
        let file = File::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let (image, size) = decode(file).unwrap();
        assert_eq!(size, [2, 1]);
        assert_eq!(image.wait().unwrap(), size);
    }

    #[test]
    fn open_reports_failure_for_a_missing_file() {
        let path = std::env::temp_dir().join(scrawl_capture::pipeline::make_bundle_id());
        assert!(!open(path));
    }

    #[test]
    fn rejects_movies_even_with_a_still_extension() {
        let path = std::env::temp_dir()
            .join(scrawl_capture::pipeline::make_bundle_id())
            .with_extension("png");
        std::fs::write(&path, b"\x00\x00\x00\x18ftypmp42").unwrap();
        let file = File::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(decode(file).is_none());
    }

    #[test]
    fn recording_filter_drops_replaced_and_closed_ids() {
        let mut window = WindowId::default();
        window.replace(Some(77));
        assert!(excluded_windows().contains(&77));
        window.replace(Some(88));
        assert!(!excluded_windows().contains(&77));
        assert!(excluded_windows().contains(&88));
        drop(window);
        assert!(!excluded_windows().contains(&88));
    }
}
