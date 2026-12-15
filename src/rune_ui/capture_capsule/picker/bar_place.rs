//! Selection toolbar placement. Only the two edge positions claim dock space.

#[cfg(target_os = "macos")]
use crate::app_settings::ScreenshotToolbar;

#[cfg(target_os = "macos")]
use super::super::{PANEL_MARGIN, surface};
use super::PickerState;
#[cfg(target_os = "macos")]
use super::unified::BarAction;
#[cfg(target_os = "macos")]
use crate::desktop::overlay_dock::{self, Align, Claim, Display, Edge, Surface};
#[cfg(target_os = "macos")]
use crate::rune_ui::controls::CAPSULE;

/// Where the bar rests on its display.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BarPlace {
    #[cfg(target_os = "macos")]
    on: Option<Bounds>,
    top: f32,
    /// Last claim sent to the overlay dock, so polling skips redundant writes.
    #[cfg(target_os = "macos")]
    claimed: Option<Claim>,
}

impl BarPlace {
    pub(super) fn forget_claim(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.claimed = None;
        }
    }

    /// From the display's top to the bar's.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn top(&self) -> f32 {
        self.top
    }

    #[cfg(target_os = "macos")]
    pub(super) fn bottom(&self) -> bool {
        self.claimed
            .as_ref()
            .is_some_and(|c| c.edge == Edge::Bottom)
    }
}

/// From a display's top to the bar at rest: where Annotate's capsule sits
/// under the menu bar, so the bar and the capsule it hands over to share a
/// place.
#[cfg(target_os = "macos")]
pub(crate) const BAR_TOP: f32 = PANEL_MARGIN + surface::TOP;
/// The bar is never nearer the menu bar, or the notch, than this.
#[cfg(target_os = "macos")]
const UNDER_MENU_BAR: f32 = overlay_dock::GAP;

/// From a display's top to the bar on one whose menu bar (the notch, where
/// there is one) is `menu_bar` tall.
#[cfg(target_os = "macos")]
pub(super) fn bar_top(menu_bar: f32) -> f32 {
    BAR_TOP.max(menu_bar + UNDER_MENU_BAR)
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    id: Option<u32>,
    width: f32,
    travel: f32,
    min: f32,
    max: f32,
}

#[cfg(target_os = "macos")]
fn bounds(id: Option<u32>, width: f32, height: f32) -> Bounds {
    let (menu, dock) = if let Some(id) = id
        && let Some(mtm) = objc2::MainThreadMarker::new()
        && let Some(screen) = crate::rune_hud::screen_by_id(mtm, id)
    {
        // NSScreen's y axis points up, relative to the primary display.
        (
            screen.bar_height() as f32,
            (screen.visible.y - screen.frame.y).max(0.0) as f32,
        )
    } else {
        (0.0, 0.0)
    };
    let travel = (height - CAPSULE.island_h).max(0.0);
    let min = bar_top(menu).min(travel);
    let max = (travel - dock - overlay_dock::GAP).max(min);
    Bounds {
        id,
        width,
        travel,
        min,
        max,
    }
}

/// The bar `top` points under the top of display `id`, `display_width` wide
/// and `bar_width` across, as the overlay dock measures it.
#[cfg(target_os = "macos")]
pub(crate) fn bar_claim(id: Option<u32>, display_width: f32, bar_width: f32, top: f32) -> Claim {
    Claim {
        display: id.map_or(Display::Primary, |id| Display::Id(id.to_string())),
        display_width: Some(display_width),
        edge: Edge::Top,
        align: Align::Center,
        inset: 0.0,
        margin: top,
        size: (bar_width, CAPSULE.island_h),
    }
}

#[cfg(target_os = "macos")]
impl PickerState {
    /// Cache the display's usable vertical range on placement or a screen change.
    pub(super) fn place_bar(&mut self, id: Option<u32>, display: [f32; 4]) {
        if self.unified.is_none() {
            self.bar_place = BarPlace::default();
            return;
        }
        self.bar_place.on = Some(bounds(id, display[2], display[3]));
        self.dock_bar();
    }

    /// Keep an edge bar clear of other capsules. Center and None reserve no space.
    pub(super) fn dock_bar(&mut self) -> bool {
        let (Some(bar), Some(b)) = (&self.unified, self.bar_place.on) else {
            return false;
        };
        let (top, claim) = if !bar.has_toolbar() {
            self.reset_unified_over();
            (0.0, None)
        } else if bar.controls.position == ScreenshotToolbar::Center {
            ((b.travel * 0.5).clamp(b.min, b.max), None)
        } else {
            let mut claim = bar_claim(b.id, b.width, super::unified_bar::bar_width(bar), b.min);
            let bottom = bar.controls.position == ScreenshotToolbar::Bottom;
            if bottom {
                claim.edge = Edge::Bottom;
                claim.margin = b.travel - b.max;
            }
            claim.margin += overlay_dock::clearance(Surface::CaptureBar, &claim).min(b.max - b.min);
            let y = if bottom {
                b.travel - claim.margin
            } else {
                claim.margin
            };
            (y, Some(claim))
        };
        if self.bar_place.claimed != claim {
            self.bar_place.claimed = claim.clone();
            self.bar_act(BarAction::Dock(claim));
        }
        let moved = (top - self.bar_place.top).abs() >= 0.5;
        self.bar_place.top = top;
        moved
    }
}

/// Only macOS draws the bar.
#[cfg(not(target_os = "macos"))]
impl PickerState {
    pub(super) fn place_bar(&mut self, _: Option<u32>, _: [f32; 4]) {}

    pub(super) fn dock_bar(&mut self) -> bool {
        false
    }
}
