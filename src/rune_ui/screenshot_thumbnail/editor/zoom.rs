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

use super::super::flight::Flight;
use super::super::{Lent, lend};
use super::{Editor, Shot};
use crate::rune_ui::controls::Paint;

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
    pub(crate) rect: [f32; 4],
    /// Whether Reduce Motion is on: the card and the panel cross-fade.
    pub(crate) reduced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    In,
    Out,
}

#[allow(dead_code)]
pub(super) struct Zoom {
    card: u64,
    reduced: bool,
    way: Way,
    /// Card geometry kept for placement math and tests.
    flight: Flight,
    card_rect: [f32; 4],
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
    /// Kept for callers that inspect whether the card has gone.
    #[allow(dead_code)]
    gone: bool,
}

impl Zoom {
    pub(super) fn new(from: From) -> Self {
        Self {
            card: from.card,
            reduced: from.reduced,
            way: Way::In,
            flight: Flight::at(from.rect, 1.0),
            card_rect: from.rect,
            drawn: Cell::new(false),
            unseen_born: None,
            stepped: None,
            lent: false,
            landed: None,
            arrived: false,
            gone: false,
        }
    }

    pub(super) fn see(&self) {
        self.drawn.set(true);
    }

    /// Whether the entrance still holds the card's preview.
    pub(super) fn flies(&self, now: f64) -> bool {
        !self.reduced && self.way == Way::In && self.landed.is_none_or(|at| now - at < CHROME_S)
    }

    /// How far `rect` has come from its card toward `shot`, its place in the
    /// panel (0 on the card, 1 in the panel).
    #[allow(dead_code)]
    fn toward_panel(&self, rect: [f32; 4], shot: [f32; 4]) -> f32 {
        let mut best_span = 0.0_f32;
        let mut best_t = 1.0_f32;
        for i in 0..4 {
            let span = (shot[i] - self.card_rect[i]).abs();
            if span > best_span {
                best_span = span;
                best_t = (rect[i] - self.card_rect[i]) / (shot[i] - self.card_rect[i]);
            }
        }
        if best_span < 1.0 {
            1.0
        } else {
            best_t.clamp(0.0, 1.0)
        }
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

    /// Sizes, centers, shows, and focuses the editor's native window.
    pub(super) fn show_window(&mut self) {
        let layout = self.layout();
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
        window.show();
        window.focus();
        if let Some(zoom) = &self.zoom {
            zoom.see();
        }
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

/// The panel's own shot is always drawn inside the native window; there is
/// no display-coordinate flyer to avoid duplicating.
pub(super) fn panel_shot(_s: &Editor, shot: El) -> El {
    shot
}

/// There is no display-coordinate flying layer in a panel-sized native
/// window; the panel fades and scales locally instead.
pub(super) fn flying(_p: Paint, _s: &Editor) -> Option<El> {
    None
}

#[cfg(test)]
mod tests;
