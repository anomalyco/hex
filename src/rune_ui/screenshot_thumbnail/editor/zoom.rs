//! The editor's window-local entrance and exit, and its hand-back to the
//! thumbnail card that opened it. A card lends its shot while the editor
//! window is open; closing fades the panel out and returns the card before
//! the window hides, so no thumbnail card is ever left lent out.
//!
//! The card waits unseen while the editor draws its shot (`Lent`), and the
//! full-resolution shot decoded in the background is held until the preview
//! has settled so its upload never stalls the first frame. Reduce Motion
//! cross-fades the panel instead.

use std::cell::Cell;
use std::time::Duration;

use rune::{El, Spring, Tx};

use super::super::{Lent, lend};
use super::{Editor, Shot};

/// Panel chrome entering (`SNAP`) and exiting faster (`SNAP_EXIT` — exits
/// run shorter than entrances).
pub(super) const CHROME_IN: Spring = Spring::new(0.25, 0.0);
pub(super) const CHROME_OUT: Spring = Spring::new(0.18, 0.0);
/// Brief beat after the preview lands before its full-resolution image swaps
/// in on a still frame.
const CHROME_S: f64 = 0.08;
/// How long an undrawn zoom waits for the editor panel's first draw before
/// releasing the card anyway (matching `shutter::UNSEEN_S`).
const UNSEEN_S: f64 = 1.0;
/// Frame-paced wake while waiting for the editor panel's first frame to draw.
const POLL_UNSEEN_S: f64 = 1.0 / 120.0;

/// The card a shot was opened from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct From {
    pub(crate) card: u64,
    /// Where the card is on the display, in points.
    #[allow(dead_code)]
    pub(crate) rect: [f32; 4],
    /// Whether Reduce Motion is on: the card and the panel cross-fade.
    pub(crate) reduced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    In,
    Out,
}

pub(super) struct Zoom {
    card: u64,
    reduced: bool,
    way: Way,
    /// Whether the view has drawn frame 0 on the editor window yet.
    drawn: Cell<bool>,
    /// Animation seconds we first waited for frame 0 to draw.
    unseen_born: Option<f64>,
    stepped: Option<f64>,
    lent: bool,
    /// Animation seconds it settled in the panel.
    landed: Option<f64>,
    /// Far enough into the entrance for the panel chrome to show.
    arrived: bool,
}

impl Zoom {
    pub(super) fn new(from: From) -> Self {
        Self {
            card: from.card,
            reduced: from.reduced,
            way: Way::In,
            drawn: Cell::new(false),
            unseen_born: None,
            stepped: None,
            lent: false,
            landed: None,
            arrived: false,
        }
    }

    pub(super) fn see(&self) {
        self.drawn.set(true);
    }

    /// Whether the entrance still holds the card's preview.
    pub(super) fn flies(&self, now: f64) -> bool {
        !self.reduced && self.way == Way::In && self.landed.is_none_or(|at| now - at < CHROME_S)
    }
}

impl Editor {
    /// Whether the flying shot is still entering.
    fn shot_flying(&self) -> bool {
        self.zoom.as_ref().is_some_and(|zoom| zoom.flies(self.now))
    }

    /// Takes a decoded full-resolution shot. While the card's preview is
    /// still entering it is held back, so its texture upload happens on a
    /// still frame instead of stalling a moving one.
    pub(super) fn stage_shot(&mut self, shot: Shot) {
        if self.shot_flying() {
            self.pending_shot = Some(shot);
        } else {
            self.shot = Some(shot);
        }
    }

    /// Swaps in the shot held during the entrance, once it has settled; true
    /// when the picture changed.
    pub(super) fn settle_shot(&mut self) -> bool {
        if self.pending_shot.is_none() || self.shot_flying() {
            return false;
        }
        self.shot = self.pending_shot.take();
        true
    }

    /// Whether the panel stays on screen for its leave fade: either the
    /// native close timer is running or the card zoom is exiting.
    pub(super) fn zooming_out(&self) -> bool {
        self.leaving.is_some()
            || self
                .zoom
                .as_ref()
                .is_some_and(|zoom| zoom.way == Way::Out && !zoom.reduced)
    }

    /// Whether the shot is in its entrance or exit beat, so the live video
    /// layer waits for the panel.
    pub(super) fn zooming(&self) -> bool {
        self.zoom
            .as_ref()
            .is_some_and(|zoom| !zoom.reduced && (zoom.way == Way::Out || zoom.landed.is_none()))
    }

    /// The card the editor holds goes back to the stack, if it holds one.
    pub(super) fn give_back(&mut self) {
        if let Some(zoom) = self.zoom.take() {
            lend(zoom.card, Lent::No);
        }
    }

    /// The card the editor holds is dismissed instead of flying back, if it
    /// holds one (Capture › Screenshots › Close editor after copy).
    pub(super) fn dismiss_card(&mut self) {
        if let Some(zoom) = self.zoom.take() {
            super::super::dismiss_lent(zoom.card);
        }
    }

    /// Marks a card-opened editor as closing: the panel fades locally and
    /// the leave timer returns the card and hides the window.
    pub(super) fn zoom_out(&mut self) -> bool {
        if self.zoom.as_ref().is_some_and(|zoom| zoom.reduced) {
            self.give_back();
            return false;
        }
        if let Some(zoom) = self.zoom.as_mut() {
            zoom.way = Way::Out;
            zoom.landed = None;
            zoom.arrived = false;
        }
        false
    }

    /// Remember the latest native window chrome insets for initial placement.
    pub(super) fn record_chrome_insets(&self, insets: rune::ChromeInsets) {
        if self.has_window() {
            self.chrome_insets.set(Some(insets));
        }
    }

    /// Chrome insets used to size and center the window before frame 0 renders.
    pub(super) fn effective_chrome_insets(&self) -> rune::ChromeInsets {
        if let Some(insets) = self.chrome_insets.get() {
            return insets;
        }
        #[cfg(target_os = "macos")]
        {
            let mut insets = rune::ChromeInsets::default();
            insets.leading = 74.0;
            insets.height = super::TOOLS_H;
            insets
        }
        #[cfg(not(target_os = "macos"))]
        {
            rune::ChromeInsets::default()
        }
    }

    /// Surface bounds available to popups: the window itself when running in a
    /// native window, or the display when rendered in an overlay/test surface.
    pub(super) fn popup_bounds(&self, l: &super::Layout) -> [f32; 2] {
        if self.has_window() {
            [l.panel[2], l.panel[3]]
        } else {
            self.screen
        }
    }

    /// Mark frame 0 of a card-opened editor as actually painted so `step_zoom`
    /// only hides the thumbnail card once the editor window has drawn.
    pub(super) fn mark_zoom_seen(&self) {
        if let Some(zoom) = &self.zoom {
            zoom.see();
        }
    }

    /// Resize the editor window to the rounded target size (clamped to the
    /// active display) when it changes.
    pub(super) fn sync_window_size(&self, size: [f32; 2]) {
        let [sw, sh] = self.screen;
        let max_w = if sw > 0.0 { sw } else { size[0] };
        let max_h = if sh > 0.0 { sh } else { size[1] };
        let target = [
            size[0].min(max_w).round().max(1.0),
            size[1].min(max_h).round().max(1.0),
        ];
        if self.window_size.get() == Some(target) {
            return;
        }
        self.window_size.set(Some(target));
        if let Some(window) = &self.window {
            window.resize_instant((target[0], target[1]));
        }
    }

    /// Sizes, centers, opens, and focuses the editor's native window.
    pub(super) fn show_window(&mut self) {
        let layout = self.layout_with(self.effective_chrome_insets());
        let [w, h] = [layout.panel[2], layout.panel[3]];
        self.sync_window_size([w, h]);
        let Some(window) = &self.window else {
            return;
        };
        let target = display_target(self.display_id);
        let [sw, sh] = self.screen;
        let x = ((sw - w) * 0.5).max(0.0);
        let y = ((sh - h) * 0.5).max(0.0);
        window.place(
            target,
            rune::OverlayPlacement::Rect {
                x,
                y,
                width: w,
                height: h,
            },
        );
        window.open();
        window.focus();
    }

    /// One frame of the entrance; true while the view changes. Hands the card
    /// away once the editor window has drawn its first frame and settles the
    /// preview so the full-resolution shot swaps in on a still frame.
    pub(super) fn step_zoom(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(zoom) = self.zoom.as_mut() else {
            return false;
        };
        if zoom.way != Way::In {
            return false;
        }
        if !zoom.lent {
            if !zoom.reduced && !zoom.drawn.get() {
                let born = *zoom.unseen_born.get_or_insert(now);
                if now - born < UNSEEN_S {
                    tx.wake_after(Duration::from_secs_f64(
                        POLL_UNSEEN_S.min((born + UNSEEN_S - now).max(0.0)),
                    ));
                    return false;
                }
            }
            zoom.lent = true;
            zoom.arrived = true;
            lend(zoom.card, Lent::Away);
            if !zoom.reduced {
                zoom.stepped = Some(now);
                tx.wake_after(Duration::ZERO);
                return false;
            }
            zoom.landed = Some(now);
            return false;
        }
        if zoom.reduced || zoom.landed.is_some() {
            return false;
        }
        zoom.arrived = true;
        let born = zoom.stepped.unwrap_or(now);
        if now - born < CHROME_S {
            tx.wake_after(Duration::from_secs_f64(born + CHROME_S - now));
            return true;
        }
        zoom.landed = Some(now);
        true
    }
}

fn display_target(display_id: Option<u32>) -> rune::DisplayTarget {
    #[cfg(target_os = "macos")]
    let target = display_id.map_or(rune::DisplayTarget::UnderPointer, |id| {
        rune::DisplayTarget::Native(rune::NativeDisplayId::MacOS(id))
    });
    #[cfg(not(target_os = "macos"))]
    let target = {
        let _ = display_id;
        rune::DisplayTarget::UnderPointer
    };
    target
}

/// The editor couldn't open the shot card `from` asked for: the card is
/// the stack's again.
pub(super) fn unopened(from: Option<From>) {
    if let Some(from) = from {
        lend(from.card, Lent::No);
    }
}

/// How much of the panel shows: fades in on entrance and out on exit.
pub(super) fn chrome(s: &Editor, panel: El) -> El {
    let shows = if !s.on || s.leaving.is_some() {
        false
    } else {
        match &s.zoom {
            Some(zoom) if !zoom.reduced => zoom.way == Way::In && zoom.arrived,
            _ => true,
        }
    };
    let spring = if shows { CHROME_IN } else { CHROME_OUT };
    panel
        .opacity(if shows { 1.0 } else { 0.0 })
        .opacity_motion(spring)
}

#[cfg(test)]
mod tests;
