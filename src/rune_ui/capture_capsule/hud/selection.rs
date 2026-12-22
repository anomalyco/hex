//! The overlay's Rune coordinates are display-local. The window list,
//! snapshot, drag geometry, and committed areas use global top-left points.

use rune::{Cursor, El, Phase, Tx, el};

use super::contract::{HudAction, HudPhase, HudSnapshot, HudWindow, MIN_SELECTION_SIDE};
use super::setup::metrics::*;
use super::setup::{SetupHost, editable};
use crate::app_settings::RecordKind;
use crate::rune_ui::controls::Paint;

mod indicators;
mod readout;

#[cfg(test)]
pub(super) use indicators::{meter_top, scales};
pub(super) use readout::external_tag;
#[cfg(test)]
pub(super) use readout::{digits, dimension, position};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Gesture {
    New,
    Move,
    Resize(i8, i8),
}

// Clockwise from the top left. The hitboxes and painted handles share
// exactly the same centres, including half-point midpoints.
const HANDLES: [(i8, i8, Cursor); 8] = [
    (-1, -1, Cursor::ResizeNwse),
    (0, -1, Cursor::ResizeNs),
    (1, -1, Cursor::ResizeNesw),
    (1, 0, Cursor::ResizeEw),
    (1, 1, Cursor::ResizeNwse),
    (0, 1, Cursor::ResizeNs),
    (-1, 1, Cursor::ResizeNesw),
    (-1, 0, Cursor::ResizeEw),
];

fn handle([x, y, w, h]: [f32; 4], dx: i8, dy: i8) -> [f32; 4] {
    [
        x + (w * f32::from(dx + 1) - HANDLE) / 2.0,
        y + (h * f32::from(dy + 1) - HANDLE) / 2.0,
        HANDLE,
        HANDLE,
    ]
}

fn contains([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> bool {
    px >= x && py >= y && px < x + w && py < y + h
}

pub(super) fn gesture(frame: [f32; 4], at: [f32; 2], crop: bool) -> Gesture {
    if crop {
        return Gesture::New;
    }
    for (dx, dy, _) in HANDLES {
        if contains(handle(frame, dx, dy), at) {
            return Gesture::Resize(dx, dy);
        }
    }
    if contains(frame, at) {
        Gesture::Move
    } else {
        Gesture::New
    }
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    start: [f32; 2],
    frame: [f32; 4],
    bounds: [f32; 4],
    mode: Gesture,
    preview: Option<[f32; 4]>,
}

impl Drag {
    pub(super) fn new(frame: [f32; 4], bounds: [f32; 4], start: [f32; 2], crop: bool) -> Self {
        Self {
            start,
            frame,
            bounds,
            mode: gesture(frame, start, crop),
            preview: None,
        }
    }

    pub(super) fn update(&mut self, at: [f32; 2]) -> Option<[f32; 4]> {
        let mut next = self.frame;
        if self.preview.is_none()
            && (at[0] - self.start[0]).hypot(at[1] - self.start[1]) < THRESHOLD
        {
            return None;
        }
        for axis in 0..2 {
            let min = self.bounds[axis];
            let size = self.bounds[axis + 2];
            if size < MIN_SELECTION_SIDE || !at[axis].is_finite() || !self.start[axis].is_finite() {
                return None;
            }
            let max = min + size;
            let point = at[axis].round().clamp(min, max);
            let start = self.start[axis].round().clamp(min, max);
            let edge = self.frame[axis] + self.frame[axis + 2];
            let delta = point - start;
            let (origin, length) = match self.mode {
                Gesture::New => (start.min(point), (point - start).abs()),
                Gesture::Move => (self.frame[axis] + delta, self.frame[axis + 2]),
                Gesture::Resize(x, y) => match [x, y][axis] {
                    -1 => {
                        let origin = (self.frame[axis] + delta)
                            .max(min)
                            .min(edge - MIN_SELECTION_SIDE);
                        (origin, edge - origin)
                    }
                    1 => (self.frame[axis], (edge + delta).min(max) - self.frame[axis]),
                    _ => (self.frame[axis], self.frame[axis + 2]),
                },
            };
            // A new rectangle follows the pointer in either direction, even
            // below the minimum. Only existing resize handles have a stop.
            let minimum = if self.mode == Gesture::New {
                0.0
            } else {
                MIN_SELECTION_SIDE
            };
            next[axis + 2] = length.round().clamp(minimum, size);
            next[axis] = origin.round().clamp(min, (max - next[axis + 2]).max(min));
        }
        self.preview = Some(next);
        self.preview
    }
}

pub(super) fn window_at(windows: &[HudWindow], at: [f32; 2]) -> Option<HudAction> {
    windows
        .iter()
        .find(|window| window.id != 0 && contains(window.frame, at))
        .cloned()
        .map(HudAction::Window)
}

fn pointer<S: SetupHost>(host: &mut S, d: &mut rune::Drag, tx: &mut Tx) {
    let hud = host.snapshot();
    if !editable(hud) || host.active_menu().is_some() || host.setup().released.is_some() {
        return;
    }
    tx.instant();
    let empty = hud.selection.is_empty_area();
    let bounds = hud.selection.display.frame;
    let frame = hud.selection.frame;
    let point = [d.x + bounds[0], d.y + bounds[1]];
    let target = hud.target;
    if d.phase == Phase::Down {
        host.setup_mut().tooltip.hide();
        tx.blur();
        if target == RecordKind::Window {
            if let Some(action) = window_at(host.windows(), point) {
                host.dispatch(action, tx);
            }
        } else if target == RecordKind::Area {
            let state = host.setup_mut();
            state.drag = Some(Drag::new(frame, bounds, point, empty || state.crop));
        }
        return;
    }
    let state = host.setup_mut();
    let Some(drag) = state.drag.as_mut() else {
        return;
    };
    if d.cancelled() || drag.bounds != bounds || drag.frame != frame {
        state.cancel();
        return;
    }
    let preview = drag.update(point);
    if d.phase == Phase::Up {
        state.cancel();
        if let Some(area) = preview
            && area[2] >= MIN_SELECTION_SIDE
            && area[3] >= MIN_SELECTION_SIDE
            && area != frame
        {
            let timeout = std::time::Duration::from_secs(1);
            state.released = Some((area, tx.clock() + timeout.as_secs_f64()));
            tx.wake_after(timeout);
            host.dispatch(HudAction::Area(area), tx);
        }
    }
}

/// Insert before the setup panel or live bar on a display-sized root.
/// Only setup registers a drag handler.
pub(crate) fn view<S: SetupHost>(p: Paint, host: &S, avoid: Option<[f32; 4]>, reduced: bool) -> El {
    let hud = host.snapshot();
    let state = host.setup();
    let setup = hud.phase == HudPhase::Setup;
    let [left, top, width, height] = hud.selection.display.frame;
    let preview = state
        .released
        .map(|(area, _)| area)
        .or_else(|| state.drag.and_then(|drag| drag.preview))
        .filter(|_| setup);
    let empty = setup && hud.selection.is_empty_area();
    let waiting = setup && (empty || state.crop) && preview.is_none();
    let [gx, gy, w, h] = preview.unwrap_or(hud.selection.frame);
    let frame = [gx - left, gy - top, w, h];
    let mut root = el()
        .key("hud-selection")
        .absolute(0.0, 0.0)
        .size(width, height);
    if editable(hud) {
        let cursor = match hud.target {
            RecordKind::Area => Cursor::Crosshair,
            RecordKind::Window => Cursor::Pointer,
            RecordKind::Screen => Cursor::Default,
        };
        // The drag plane sits behind the readout, so clicking a text field
        // cannot also start a crop. Cursor regions are its descendants.
        let mut plane = el()
            .key("hud-drag")
            .absolute(0.0, 0.0)
            .size(width, height)
            .cursor(cursor)
            .hit()
            .on_drag(pointer::<S>);
        if hud.target == RecordKind::Area && !waiting && !state.dragging() {
            plane = plane.child(
                el().absolute(frame[0], frame[1])
                    .size(w, h)
                    .cursor(Cursor::Move),
            );
            for (dx, dy, cursor) in HANDLES {
                let [x, y, _, _] = handle(frame, dx, dy);
                plane = plane.child(el().absolute(x, y).size(HANDLE, HANDLE).cursor(cursor));
            }
        }
        root = root.child(plane);
    }
    if waiting || !frame.iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
        if setup {
            root = root.child(
                el().key("hud-dim")
                    .absolute(0.0, 0.0)
                    .size(width, height)
                    .fill(p.k.alpha(p.k.c.black, SETUP_SHADE))
                    .instant_changes()
                    .a11y_hidden(),
            );
            if !state.dragging() {
                if empty {
                    root = root.child(readout::prompt(width, height, hud.selection.display.scale));
                } else {
                    let visible = super::placement::local_visible(hud.selection.display);
                    if let Some(hint) = readout::hint(p, visible, state.crop, avoid) {
                        root = root.child(hint);
                    }
                }
            }
        }
        return root;
    }
    root = root.child(outline(p, hud, frame));
    if empty {
        return root;
    }
    if setup && !state.dragging() {
        let visible = super::placement::local_visible(hud.selection.display);
        if let Some(hint) = readout::hint(p, visible, state.crop, avoid) {
            root = root.child(hint);
        }
    }
    if setup && hud.target == RecordKind::Area {
        for (dx, dy, _) in HANDLES {
            let [x, y, _, _] = handle(frame, dx, dy);
            root = root.child(
                el().absolute(x, y)
                    .size(HANDLE, HANDLE)
                    .center()
                    .a11y_hidden()
                    .child(
                        el().size(SQUARE, SQUARE)
                            .radius(p.k.radius.xs)
                            .fill(p.k.c.bg_base)
                            .border(RULE, p.text()),
                    ),
            );
        }
    }
    let mut tag = None;
    let tag_width = if setup {
        let (view, width, above) = readout::view(p, host, frame, preview.is_some());
        tag = Some(view);
        (!above).then_some(width)
    } else {
        None
    };
    if let Some(meters) = indicators::meters(p, hud, frame, tag_width, reduced) {
        root = root.child(meters);
    }
    if let Some(tag) = tag {
        root = root.child(tag);
    }
    root
}

const SETUP_SHADE: f32 = 0.26;
const SETUP_RING_ALPHA: f32 = 0.96;
const SETUP_EDGE_ALPHA: f32 = 0.52;
const RECORD_RING_ALPHA: f32 = 0.72;
const RECORD_EDGE_ALPHA: f32 = 0.45;

fn outline_colors(p: Paint, setup: bool) -> (rune::Color, rune::Color) {
    let (ring, edge) = if setup {
        (SETUP_RING_ALPHA, SETUP_EDGE_ALPHA)
    } else {
        (RECORD_RING_ALPHA, RECORD_EDGE_ALPHA)
    };
    (p.k.alpha(p.k.c.white, ring), p.k.alpha(p.k.c.black, edge))
}

fn outline(p: Paint, hud: &HudSnapshot, [x, y, w, h]: [f32; 4]) -> El {
    let setup = hud.phase == HudPhase::Setup;
    let [_, _, width, height] = hud.selection.display.frame;
    let mut layer = el().absolute(0.0, 0.0).size(width, height).a11y_hidden();
    let shade =
        p.k.alpha(p.k.c.black, if setup { SETUP_SHADE } else { 0.22 });
    let left = x.clamp(0.0, width);
    let right = (x + w).clamp(0.0, width);
    let top = y.clamp(0.0, height);
    let bottom = (y + h).clamp(0.0, height);
    for [x, y, w, h] in [
        [0.0, 0.0, width, top],
        [0.0, bottom, width, height - bottom],
        [0.0, top, left, bottom - top],
        [right, top, width - right, bottom - top],
    ] {
        layer = layer.child(el().absolute(x, y).size(w, h).fill(shade).instant_changes());
    }
    let (ring, edge) = outline_colors(p, setup);
    layer
        .child(
            el().key("hud-outline-edge")
                .absolute(x - RULE, y - RULE)
                .size(w + 2.0 * RULE, h + 2.0 * RULE)
                .border(RULE, edge)
                .instant_changes(),
        )
        .child(
            el().key("hud-outline")
                .absolute(x, y)
                .size(w, h)
                .border(RULE, ring)
                .instant_changes(),
        )
}

#[cfg(test)]
mod tests {
    use rune::{Cx, Env, Runtime};

    use super::super::contract::{HudDisplay, HudSelection};
    use super::*;

    #[test]
    fn outline_uses_dual_contrast_strokes_for_setup_and_recording() {
        for dark in [false, true] {
            let p = Paint::new(dark, 2.0);
            let k = p.k;
            assert_eq!(
                outline_colors(p, true),
                (k.alpha(k.c.white, 0.96), k.alpha(k.c.black, 0.52))
            );
            assert_eq!(
                outline_colors(p, false),
                (k.alpha(k.c.white, 0.72), k.alpha(k.c.black, 0.45))
            );
        }

        let bounds = [0.0, 0.0, 480.0, 360.0];
        let display = HudDisplay {
            id: 1,
            frame: bounds,
            visible_frame: bounds,
            scale: 2.0,
            safe_top: 0.0,
        };
        let frame = [40.0, 32.0, 200.0, 120.0];
        fn draw(hud: &HudSnapshot, _: &mut Cx<HudSnapshot>) -> El {
            outline(Paint::new(true, 2.0), hud, hud.selection.frame)
        }
        for phase in [HudPhase::Setup, HudPhase::Recording] {
            let mut hud = HudSnapshot::new(1, RecordKind::Area, HudSelection::area(display, frame));
            hud.phase = phase;
            let mut rt = Runtime::new(hud, draw, (480.0, 360.0), Env::new(true, 2.0));
            rt.frame(0.0);
            assert_eq!(rt.presented("hud-outline").map(|(r, _)| r), Some(frame));
            assert_eq!(
                rt.presented("hud-outline-edge").map(|(r, _)| r),
                Some([39.0, 31.0, 202.0, 122.0])
            );
        }
    }
}
