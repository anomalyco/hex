//! Rune's `window_resize` ignores overlays on macOS. Like screenshot pins,
//! resize the panel with `set_placement` in global points. AppKit owns moves.

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use rune::{Cursor, Drag, El, OverlayPlacement, Phase, Tx, el};
use scrawl_capture::screens::{self, Rect};

use super::{CAPSULE, METRICS, PANEL, Panel};

// The compact layout fits the recording transport and wrapped filters here.
const MIN_SIZE: (f64, f64) = (608., 424.);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Start,
    Fixed,
    End,
}

impl Side {
    fn resize(
        self,
        origin: f64,
        size: f64,
        delta: f64,
        min: f64,
        bounds: (f64, f64),
    ) -> (f64, f64) {
        // If a moved panel straddles displays or already fits a smaller
        // screen, a press alone must never snap the opposite edge.
        let min = min.min(size);
        match self {
            Self::Fixed => (origin, size),
            Self::Start => {
                let end = origin + size;
                let start = (origin + delta).clamp(bounds.0.min(origin), end - min);
                (start, end - start)
            }
            Self::End => (
                origin,
                (size + delta).clamp(min, (bounds.1 - origin).max(size)),
            ),
        }
    }
}

pub(super) struct Resize {
    frame: Rect,
    bounds: Rect,
    pointer: [f64; 2],
}

impl Resize {
    fn begin() -> Option<Self> {
        // An earlier native title drag may have moved us to another display.
        let number = PANEL.get()?.window_number()?;
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        let rect = app.windowWithWindowNumber(number as isize)?.frame();
        let displays = screens::current();
        let frame = screens::flip(
            [
                rect.origin.x,
                rect.origin.y,
                rect.size.width,
                rect.size.height,
            ],
            displays.first()?.frame[3],
        );
        let pointer = screens::pointer()?;
        let bounds = displays[screens::index_at(&displays, pointer)?].visible;
        Some(Self {
            frame,
            bounds,
            pointer,
        })
    }

    fn at(&self, horizontal: Side, vertical: Side, [px, py]: [f64; 2]) -> Rect {
        let [x, y, w, h] = self.frame;
        let [left, top, width, height] = self.bounds;
        let (x, w) =
            horizontal.resize(x, w, px - self.pointer[0], MIN_SIZE.0, (left, left + width));
        let (y, h) = vertical.resize(y, h, py - self.pointer[1], MIN_SIZE.1, (top, top + height));
        [x, y, w, h]
    }
}

fn drag(s: &mut Panel, event: &Drag, tx: &mut Tx, horizontal: Side, vertical: Side) {
    if event.phase == Phase::Down {
        s.resize = Resize::begin();
        return;
    }
    let Some(start) = &s.resize else { return };
    let rect = if event.cancelled() {
        Some(start.frame)
    } else {
        screens::pointer().map(|point| start.at(horizontal, vertical, point))
    };
    if event.phase == Phase::Up {
        s.resize = None;
    }
    let Some([x, y, width, height]) = rect else {
        return;
    };
    let size = (width as f32, height as f32);
    if size == s.size {
        return;
    }
    s.size = size;
    tx.instant();
    if let Some(handle) = PANEL.get() {
        handle.set_placement(Some(OverlayPlacement::Rect {
            x: x as f32,
            y: y as f32,
            width: size.0,
            height: size.1,
        }));
    }
}

pub(super) fn edges((w, h): (f32, f32)) -> [El; 8] {
    use Side::{End, Fixed, Start};

    // Absolute offsets start at the outer edge of the root's padding box.
    // Reach 2 pt into the shell; the rail thumb sits 4 pt inside it.
    let edge = CAPSULE.window_inset + CAPSULE.row_gap;
    let corner = METRICS.row_px;
    let across = (w - 2. * corner).max(0.);
    let down = (h - 2. * corner).max(0.);
    [
        ("n", Fixed, Start, [corner, 0., across, edge]),
        ("s", Fixed, End, [corner, h - edge, across, edge]),
        ("w", Start, Fixed, [0., corner, edge, down]),
        ("e", End, Fixed, [w - edge, corner, edge, down]),
        ("nw", Start, Start, [0., 0., corner, corner]),
        ("ne", End, Start, [w - corner, 0., corner, corner]),
        ("sw", Start, End, [0., h - corner, corner, corner]),
        ("se", End, End, [w - corner, h - corner, corner, corner]),
    ]
    .map(|(key, horizontal, vertical, [x, y, width, height])| {
        let cursor = match (horizontal, vertical) {
            (Fixed, _) => Cursor::ResizeNs,
            (_, Fixed) => Cursor::ResizeEw,
            (Start, Start) | (End, End) => Cursor::ResizeNwse,
            _ => Cursor::ResizeNesw,
        };
        el().key(format!("history-resize-{key}"))
            .absolute(x, y)
            .size(width, height)
            .a11y_hidden()
            .cursor(cursor)
            .on_drag(move |s: &mut Panel, d, tx| drag(s, d, tx, horizontal, vertical))
    })
}

#[cfg(test)]
mod tests {
    use super::Side::{End, Fixed, Start};
    use super::*;
    use crate::rune_ui::offscreen;
    use crate::rune_ui::screenshot_history::{SIZE, fixtures::Sample, view};

    #[test]
    fn resizing_keeps_opposite_edges_and_respects_the_visible_display() {
        let grab = Resize {
            frame: [-1100., -100., 800., 600.],
            bounds: [-1280., -200., 1280., 900.],
            pointer: [-1098., -98.],
        };
        assert_eq!(
            grab.at(Start, Fixed, [-1148., 0.]),
            [-1150., -100., 850., 600.]
        );
        assert_eq!(grab.at(Fixed, End, [0., 202.]), [-1100., -100., 800., 800.]);
        assert_eq!(
            grab.at(Start, Start, [-1500., -400.]),
            [-1280., -200., 980., 700.]
        );
        assert_eq!(grab.at(Start, Start, [0., 700.]), [-908., 76., 608., 424.]);
        assert_eq!(grab.at(End, End, [0., 700.]), [-1100., -100., 1100., 800.]);
        let small = Resize {
            frame: [-200., 0., 400., 300.],
            ..grab
        };
        assert_eq!(small.at(End, Start, small.pointer), small.frame);
    }

    #[test]
    fn only_header_space_drags_and_all_edges_have_resize_cursors() {
        for (w, h) in [SIZE, (MIN_SIZE.0 as f32, MIN_SIZE.1 as f32)] {
            let mut s = Sample::Everyday.panel();
            s.size = (w, h);
            let text = rune::text::TextSystem::new(
                rune_theme_opencode::FONTS,
                rune_theme_opencode::FAMILIES,
            );
            let mut rt = offscreen::runtime(s, view::panel, (w, h), rune::Env::new(true, 1.), text);
            for _ in 0..4 {
                rt.settle_all();
                rt.frame(1. / 60.);
            }
            let border = CAPSULE.window_inset + 1.;
            for (x, y, cursor) in [
                (2., 2., Cursor::ResizeNwse),
                (w - 2., h - 2., Cursor::ResizeNwse),
                (w - 2., 2., Cursor::ResizeNesw),
                (2., h - 2., Cursor::ResizeNesw),
                (w / 2., 2., Cursor::ResizeNs),
                (w / 2., h - 2., Cursor::ResizeNs),
                (2., h / 2., Cursor::ResizeEw),
                (w - 2., h / 2., Cursor::ResizeEw),
                (w / 2., border, Cursor::ResizeNs),
                (w / 2., h - border, Cursor::ResizeNs),
                (border, h / 2., Cursor::ResizeEw),
                (w - border, h / 2., Cursor::ResizeEw),
            ] {
                rt.pointer_move(x, y);
                assert_eq!(rt.cursor(), cursor, "{x}, {y}");
            }
            // The middle of the rail's 12 pt scrollbar strip stays available.
            rt.pointer_move(w - CAPSULE.window_inset - 6., h / 2.);
            assert_ne!(rt.cursor(), Cursor::ResizeEw);

            rt.update(|s, tx| {
                s.inspecting = true;
                tx.instant();
            });
            rt.frame(1. / 60.);
            let (x, y) = rt.find("history-toolbar").unwrap();
            for (x, y) in [(32., 32.), (x, y)] {
                rt.pointer_down(x, y);
                assert_eq!(rt.take_titlebar_action(), Some(rune::TitlebarAction::Drag));
                rt.pointer_up(x, y);
            }
            for key in [
                "history-prev",
                "history-back",
                "history-filters",
                "history-close",
            ] {
                let (x, y) = rt.find(key).unwrap();
                rt.pointer_down(x, y);
                assert!(rt.take_titlebar_action().is_none(), "{key}");
                rt.pointer_up(0., 0.);
            }
        }
    }
}
