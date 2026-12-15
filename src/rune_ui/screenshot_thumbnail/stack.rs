//! Overlay coordinates are display-local. Reflect one bottom-right layout
//! inside the visible work area; capture rectangles stay in display space.

use super::{Cards, Entry, GAP, INSET, Lent, card_size, trash_zone};
use crate::app_settings::ScreenshotCorner;
use crate::rune_ui::controls::CAPSULE;

#[derive(Clone, Copy, Default)]
pub(super) struct Layout {
    pub corner: ScreenshotCorner,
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

    pub(super) fn zone(&self) -> [f32; 4] {
        let [_, _, sw, sh] = self.area();
        self.place(trash_zone::rect((sw, sh)))
    }

    pub(super) fn field(&self) -> [f32; 4] {
        let [_, _, sw, sh] = self.area();
        let size = (sw, sh);
        self.place(trash_zone::field(trash_zone::rect(size), size))
    }

    fn size(&self, card: &Entry) -> (f32, f32) {
        let [_, _, sw, sh] = self.area();
        let (w, h) = card_size(&card.shot);
        // Even a thin selection needs room for the controls. Fit the
        // pixels inside this backing without stretching them.
        let rail = 5. * CAPSULE.close + 4. * CAPSULE.chip_inset;
        (
            w.max(rail).min((sw - 2. * INSET).max(1.)),
            h.max(CAPSULE.row_h).min((sh - 2. * INSET).max(1.)),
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
        self.dragging == Some(id)
            || self.file_drag == Some(id)
            || self.menu == Some(id)
            || self.deletion.is_some_and(|d| d.id == id)
    }

    pub(super) fn slots(&self) -> Vec<(u64, [f32; 4])> {
        let [_, _, sw, sh] = self.area();
        let mut bottom = sh - INSET;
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

    pub(super) fn focus_card(&mut self, id: u64, on: bool, tx: &mut rune::Tx) {
        if on && self.get(id).is_some_and(|c| c.lent == Lent::No) {
            self.focused = Some(id);
        } else if self.focused == Some(id) {
            self.focused = None;
        }
        tx.wake_after(std::time::Duration::ZERO);
    }

    pub(super) fn position(&mut self, id: Option<u32>, size: (f32, f32)) {
        self.layout.corner = crate::app_settings::screenshot_settings().stack_corner;
        self.display_id = id;
        self.layout.area = None;
        #[cfg(target_os = "macos")]
        let size = self.resolve_display(size);
        self.screen = size;
        self.trim();
        self.republish_trash();
        self.publish_home();
        if let Some(handle) = &self.overlay {
            super::pin_display(handle, self.display_id);
        }
    }

    #[cfg(target_os = "macos")]
    fn resolve_display(&mut self, fallback: (f32, f32)) -> (f32, f32) {
        use scrawl_capture::screens;
        let displays = screens::current();
        let Some(display) = displays
            .iter()
            .find(|d| Some(d.id) == self.display_id)
            .or_else(|| {
                screens::pointer()
                    .and_then(|p| screens::index_at(&displays, p))
                    .map(|i| &displays[i])
            })
            .or_else(|| displays.first())
        else {
            return fallback;
        };
        self.display_id = Some(display.id);
        let [x, y, w, h] = display.frame;
        let [l, t, width, height] = display.visible;
        self.layout.area = Some([(l - x) as f32, (t - y) as f32, width as f32, height as f32]);
        (w as f32, h as f32)
    }
}
