//! Overlay coordinates are display-local. Reflect one bottom-right layout
//! inside the visible work area; capture rectangles stay in display space.

use super::{Cards, Entry, Flight, GAP, INSET, Launch, Lent, card_size};
use crate::app_settings::{ScreenshotCorner, ScreenshotStackOrder};

#[derive(Clone, Copy, Default)]
pub(super) struct Layout {
    pub corner: ScreenshotCorner,
    pub order: ScreenshotStackOrder,
    pub area: Option<[f32; 4]>,
}

impl Layout {
    pub fn left(self) -> bool {
        matches!(
            self.corner,
            ScreenshotCorner::BottomLeft | ScreenshotCorner::TopLeft
        )
    }

    pub fn top(self) -> bool {
        matches!(
            self.corner,
            ScreenshotCorner::TopLeft | ScreenshotCorner::TopRight
        )
    }

    pub fn anchor(self) -> rune::Vec2 {
        rune::Vec2::new(
            if self.left() { 0. } else { 1. },
            if self.top() { 0. } else { 1. },
        )
    }

    fn reflect(self, [x, y, w, h]: [f32; 4], (sw, sh): (f32, f32)) -> [f32; 4] {
        [
            if self.left() { sw - x - w } else { x },
            if self.top() { sh - y - h } else { y },
            w,
            h,
        ]
    }
}

impl Cards {
    /// Include the space reserved for a side dock so the whole card
    /// crosses the physical edge on its way in and out.
    pub(super) fn offscreen(&self, [x, _, w, _]: [f32; 4]) -> f32 {
        if self.layout.left() {
            -x - w
        } else {
            self.screen.0 - x
        }
    }

    pub(super) fn area(&self) -> [f32; 4] {
        self.layout
            .area
            .unwrap_or([0., 0., self.screen.0, self.screen.1])
    }

    fn place(&self, rect: [f32; 4]) -> [f32; 4] {
        let [dx, dy, sw, sh] = self.area();
        let [x, y, w, h] = self.layout.reflect(rect, (sw, sh));
        [dx + x, dy + y, w, h]
    }

    fn size(&self, card: &Entry) -> (f32, f32) {
        let [_, _, sw, sh] = self.area();
        let (w, h) = card_size(&card.shot);
        // Every capture rests at the same fixed card size. Only a work area
        // smaller than the card plus its insets shrinks it to stay inside.
        (
            w.min((sw - 2. * INSET).max(1.)),
            h.min((sh - 2. * INSET).max(1.)),
        )
    }

    pub(super) fn trim(&mut self) {
        let room = self.area()[3] - 2. * INSET;
        while self.cards.len() > 1 {
            let height = self.cards.iter().map(|c| self.size(c).1 + GAP).sum::<f32>() - GAP;
            if height <= room {
                break;
            }
            // Don't evict a live drag, popup or pending filesystem operation.
            let Some(id) = self.cards.iter().find(|c| !self.busy(c.id)).map(|c| c.id) else {
                break;
            };
            self.retire(id);
        }
    }

    pub(super) fn busy(&self, id: u64) -> bool {
        self.file_drag == Some(id)
            || self.menu == Some(id)
            || self.deletion.is_some_and(|d| d.id == id)
            || self.swipe_active(id)
    }

    pub(super) fn slots(&self) -> Vec<(u64, [f32; 4])> {
        let [_, _, sw, sh] = self.area();
        let mut bottom = sh - INSET;
        match self.layout.order {
            ScreenshotStackOrder::NewestFirst => {
                let mut slots: Vec<_> = self
                    .cards
                    .iter()
                    .rev()
                    .map(|card| {
                        let (w, h) = self.size(card);
                        let y = bottom - h;
                        bottom = y - GAP;
                        (card.id, self.place([sw - INSET - w, y, w, h]))
                    })
                    .collect();
                slots.reverse();
                slots
            }
            ScreenshotStackOrder::OldestFirst => self
                .cards
                .iter()
                .map(|card| {
                    let (w, h) = self.size(card);
                    let y = bottom - h;
                    bottom = y - GAP;
                    (card.id, self.place([sw - INSET - w, y, w, h]))
                })
                .collect(),
        }
    }

    pub(super) fn focus_card(&mut self, id: u64, on: bool, tx: &mut rune::Tx) {
        if on && self.get(id).is_some_and(|c| c.lent == Lent::No) {
            self.focused = Some(id);
        } else if self.focused == Some(id) {
            self.focused = None;
        }
        tx.wake_after(std::time::Duration::ZERO);
    }

    /// Reads the live screenshot settings that shape the running stack, so a
    /// saved choice reaches an overlay that is already open or reused.
    pub(super) fn sync_settings(&mut self) {
        let settings = crate::app_settings::screenshot_settings();
        self.confirm_delete = settings.confirm_delete;
        self.dismiss_hint_shown = settings.dismiss_hint_shown;
        self.save_folder = crate::rune_ui::controls::folder_label(&settings.folder());
        if self.layout.corner != settings.stack_corner || self.layout.order != settings.stack_order
        {
            self.swipe.clear_all();
        }
        self.layout.corner = settings.stack_corner;
        self.layout.order = settings.stack_order;
    }

    pub(super) fn position(&mut self, id: Option<u32>, size: (f32, f32)) {
        self.sync_settings();
        #[cfg(target_os = "macos")]
        if let Some(display) = resolve_display(id) {
            let [x, y, w, h] = display.frame;
            let [l, t, width, height] = display.visible;
            let area = [(l - x) as f32, (t - y) as f32, width as f32, height as f32];
            return self.position_on(Some(display.id), (w as f32, h as f32), Some(area));
        }
        self.position_on(id, size, None);
    }

    pub(super) fn position_on(
        &mut self,
        id: Option<u32>,
        size: (f32, f32),
        area: Option<[f32; 4]>,
    ) {
        let old = self.area();
        let changed = self.display_id != id || self.screen != size;
        let layout = (self.layout.corner, self.layout.order);
        let relayout = self.seated != Some(layout);
        self.seated = Some(layout);
        self.display_id = id;
        self.layout.area = area;
        self.screen = size;
        self.trim();
        let new = self.area();
        // Only existing cards cross displays. The next shot is inserted
        // afterward, already in the destination's local coordinates. A
        // corner or stack-order change moves open cards to their new slots.
        if changed || old != new || relayout {
            let slots = self.slots();
            for (card, (_, slot)) in self.cards.iter_mut().zip(slots) {
                if card.flight.resting() || self.reduced.get() || card.lent != Lent::No {
                    card.flight.jump(slot, 1.);
                    card.sharp = None;
                } else {
                    let from = remap(card.flight.rect(), old, new);
                    card.flight = Flight::from_to(from, card.flight.lift(), slot, 1.);
                }
                card.launch = Launch::Flying;
            }
        }
        self.publish_home();
        if let Some(handle) = &self.overlay {
            super::pin_display(handle, self.display_id);
        }
    }
}

/// Keep a moving preview's relative center, shrinking it only if it
/// cannot fit. Clamp even an entry that was still beyond the old edge.
fn remap(
    [x, y, w, h]: [f32; 4],
    [ox, oy, ow, oh]: [f32; 4],
    [nx, ny, nw, nh]: [f32; 4],
) -> [f32; 4] {
    let scale = (nw / w).min(nh / h).min(1.);
    let cx = (x + w * 0.5 - ox) / ow.max(1.);
    let cy = (y + h * 0.5 - oy) / oh.max(1.);
    let (w, h) = (w * scale, h * scale);
    [
        nx + (cx * nw - w * 0.5).clamp(0., (nw - w).max(0.)),
        ny + (cy * nh - h * 0.5).clamp(0., (nh - h).max(0.)),
        w,
        h,
    ]
}

#[cfg(target_os = "macos")]
fn resolve_display(id: Option<u32>) -> Option<scrawl_capture::screens::Screen> {
    use scrawl_capture::screens;
    let displays = screens::current();
    displays
        .iter()
        .find(|d| Some(d.id) == id)
        .or_else(|| {
            screens::pointer()
                .and_then(|p| screens::index_at(&displays, p))
                .map(|i| &displays[i])
        })
        .or_else(|| displays.first())
        .copied()
}
