//! The shot flying between its card and the editor. A click on a card
//! opens the editor with the shot exactly where the card is, and it grows
//! from there into its place in the panel, losing the card's corner and
//! shadow as it goes; the panel around it comes in once it has landed.
//! Closing reverses it: the panel goes, and the shot flies back down into
//! its card, which shows again under it before the editor hides. A shot
//! whose card has gone shrinks a little and fades instead.
//!
//! The card waits unseen while the editor draws its shot (`Lent`), and
//! the shot keeps its velocity through every turn: a close mid-flight
//! heads straight back, and a card moved by a new shot is followed.
//! Reduce Motion cross-fades the card and the panel instead.

use std::cell::Cell;
use std::time::Duration;

use rune::{Anim, El, Spring, Transition, Tx, el};

use super::super::flight::{FLY, FLY_OUT, Flight, lifted, mix};
use super::super::{Lent, RADIUS as CARD_RADIUS, home, lend};
use super::{Editor, Shot};
use crate::rune_ui::controls::Paint;
use crate::rune_ui::glass;

/// Panel chrome entering alongside the shot (`SNAP`) and exiting faster
/// (`SNAP_EXIT` — exits run shorter than entrances).
pub(super) const CHROME_IN: Spring = Spring::new(0.25, 0.0);
pub(super) const CHROME_OUT: Spring = Spring::new(0.18, 0.0);
/// Brief handoff window after the shot lands before the flying layer yields
/// to the panel's own shot; chrome has already been fading in during flight.
const CHROME_S: f64 = 0.08;
/// Progress along the glide (0 = card, 1 = panel) where the panel chrome
/// begins fading in alongside the shot so everything moves as one motion.
const CHROME_AT: f32 = 0.15;
/// The shot that landed on its card dissolving into it. The card draws a
/// smaller copy of the picture, so a cut between them would flicker at
/// every edge.
const HAND_BACK: Spring = Spring::new(0.08, 0.0);
/// How long [`HAND_BACK`] takes, before the editor hides.
const HAND_BACK_S: f64 = 0.08;
/// How small a shot whose card has gone shrinks as it fades.
const GONE_SCALE: f32 = 0.92;
/// Its fade (`SNAP_EXIT`).
const GONE: Spring = Spring::new(0.20, 0.0);
/// The shot's corner in the panel: [`super::view`]'s inner radius.
const SHOT_RADIUS: f32 = CARD_RADIUS - super::PAD;
/// How long an undrawn zoom waits for the editor panel's first draw before
/// releasing the flight anyway (matching `shutter::UNSEEN_S`).
const UNSEEN_S: f64 = 1.0;
/// Frame-paced wake while waiting for the editor panel's first frame to draw.
const POLL_UNSEEN_S: f64 = 1.0 / 120.0;
/// Cap on any moving frame's `dt`, so a cold surface, a card-hide hiccup,
/// or any dropped frame never turns the spring into a sudden lurch.
const STEP_MAX: f64 = 1.0 / 60.0;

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
enum Way {
    In,
    Out,
}

pub(super) struct Zoom {
    card: u64,
    reduced: bool,
    way: Way,
    flight: Flight,
    /// Where its card is, for how far the shot has come from it.
    card_rect: [f32; 4],
    /// Whether `flying()` has painted frame 0 on the editor overlay yet.
    drawn: Cell<bool>,
    /// Animation seconds we first waited for frame 0 to draw.
    unseen_born: Option<f64>,
    stepped: Option<f64>,
    lent: bool,
    /// Animation seconds it landed, in the panel or on its card.
    landed: Option<f64>,
    /// Far enough into the glide for the panel chrome to fade in alongside.
    arrived: bool,
    /// Its card has gone: the shot fades where it is.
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

    #[cfg(test)]
    pub(super) fn see(&self) {
        self.drawn.set(true);
    }

    /// Whether it has landed back on its card, which shows under it.
    fn handed_back(&self) -> bool {
        self.way == Way::Out && self.landed.is_some()
    }

    /// Whether the flying layer is dissolving out (landing on the panel,
    /// handing back to its card, or fading because its card is gone).
    fn dissolving(&self) -> bool {
        self.gone || self.handed_back() || (self.way == Way::In && self.landed.is_some())
    }

    pub(super) fn flies(&self, now: f64) -> bool {
        !self.reduced
            && match self.way {
                Way::In => self.landed.is_none_or(|at| now - at < CHROME_S),
                Way::Out => true,
            }
    }

    /// How far the flying shot at `rect` has come from its card toward
    /// `shot`, its place in the panel (0 on the card, 1 in the panel).
    /// Measures along the dominant axis across position and size so even a
    /// small shot whose width matches the card transitions smoothly.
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
    /// The shot's place in the panel, on the display.
    fn shot_rect(&self) -> [f32; 4] {
        let layout = self.layout();
        let [px, py, ..] = layout.panel;
        let [ix, iy, iw, ih] = layout.image;
        [px + ix, py + iy, iw, ih]
    }

    /// Whether the flying shot is still in the air, entering or leaving.
    fn shot_flying(&self) -> bool {
        self.zoom.as_ref().is_some_and(|zoom| zoom.flies(self.now))
    }

    /// Takes a decoded full-resolution shot. While the card's preview flies
    /// it is held back, so its texture upload happens on a still frame
    /// instead of stalling a moving one.
    pub(super) fn stage_shot(&mut self, shot: Shot) {
        if self.shot_flying() {
            self.pending_shot = Some(shot);
        } else {
            self.shot = Some(shot);
        }
    }

    /// Swaps in the shot held during the flight, once it has landed; true
    /// when the picture changed.
    pub(super) fn settle_shot(&mut self) -> bool {
        if self.pending_shot.is_none() || self.shot_flying() {
            return false;
        }
        self.shot = self.pending_shot.take();
        true
    }

    /// Whether the shot is flying back to its card, or fading, after a
    /// close: the panel stays, unseen, until it's done.
    pub(super) fn zooming_out(&self) -> bool {
        self.zoom
            .as_ref()
            .is_some_and(|zoom| zoom.way == Way::Out && !zoom.reduced)
    }

    /// Whether the flying shot is currently in transit (either entering or
    /// exiting), so the panel's own shot and native video layer stay hidden
    /// until it lands.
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

    /// A close: the shot heads back to its card from wherever it is, or
    /// fades when the card is gone. False when nothing flies, so the panel
    /// leaves as it always has.
    pub(super) fn zoom_out(&mut self) -> bool {
        let shot = self.shot_rect();
        if self.zoom.as_ref().is_some_and(|zoom| zoom.reduced) {
            self.give_back();
        }
        let Some(zoom) = self.zoom.as_mut() else {
            return false;
        };
        if zoom.way == Way::In && zoom.landed.is_some() {
            zoom.flight = Flight::at(shot, 1.0);
        }
        zoom.way = Way::Out;
        zoom.landed = None;
        zoom.arrived = false;
        true
    }

    /// One frame of the zoom; true while the view changes. Hides the
    /// editor once the shot is back on its card.
    pub(super) fn step_zoom(&mut self, now: f64, tx: &mut Tx) -> bool {
        let shot = self.shot_rect();
        let Some(zoom) = self.zoom.as_mut() else {
            return false;
        };
        // Wait until the editor overlay has actually drawn frame 0 pixel-locked
        // over the card before hiding the card in the stack or advancing the
        // spring. Without this gate, bringing up the editor's GPU surface can
        // hide the card early and turn the bring-up delay into a first-frame jump.
        if zoom.way == Way::In && !zoom.lent {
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
            lend(zoom.card, Lent::Away);
            if !zoom.reduced {
                zoom.stepped = Some(now);
                tx.wake_after(Duration::ZERO);
                return false;
            }
        }
        if zoom.reduced {
            return false;
        }
        let dt = super::super::flight::tick(&mut zoom.stepped, now).min(STEP_MAX);
        let to = match zoom.way {
            Way::In => shot,
            Way::Out => match home(zoom.card).filter(|_| !zoom.gone) {
                Some(card) => {
                    zoom.card_rect = card;
                    card
                }
                None => {
                    zoom.gone = true;
                    let [x, y, w, h] = shot;
                    let [gw, gh] = [w * GONE_SCALE, h * GONE_SCALE];
                    [x + (w - gw) * 0.5, y + (h - gh) * 0.5, gw, gh]
                }
            },
        };
        let spec = match zoom.way {
            Way::In => FLY,
            Way::Out => FLY_OUT,
        };
        if zoom.landed.is_none() {
            if zoom.flight.step_with(to, 1.0, spec, dt) {
                if zoom.way == Way::In {
                    let progress = zoom.toward_panel(zoom.flight.rect(), to);
                    zoom.arrived |= progress >= CHROME_AT;
                }
                tx.wake_after(Duration::ZERO);
                return true;
            }
            zoom.landed = Some(now);
            zoom.arrived = zoom.way == Way::In;
            if zoom.way == Way::Out {
                // A retired card can still hold the editor's file lease.
                lend(zoom.card, Lent::No);
            }
        }
        let landed = zoom.landed.unwrap_or(now);
        match zoom.way {
            Way::In => {
                // It stays on the panel's shot, wherever the panel moves.
                zoom.flight.jump(shot, 1.0);
                let left = landed + CHROME_S - now;
                if left > 0.0 {
                    tx.wake_after(Duration::from_secs_f64(left));
                }
                // The panel comes in as it lands, and the flying shot goes
                // once it's in.
                now == landed || left <= 0.0
            }
            Way::Out => {
                let left = landed + HAND_BACK_S - now;
                if left > 0.0 {
                    tx.wake_after(Duration::from_secs_f64(left));
                    return now == landed;
                }
                // Its card has it again.
                self.zoom = None;
                self.leaving = None;
                self.shot = None;
                self.pending_shot = None;
                self.clip = None;
                if let Some(overlay) = &self.overlay {
                    overlay.hide();
                }
                true
            }
        }
    }
}

/// The editor couldn't open the shot card `from` asked for: the card is
/// the stack's again.
pub(super) fn unopened(from: Option<From>) {
    if let Some(from) = from {
        lend(from.card, Lent::No);
    }
}

/// How much of the panel around the shot shows: fades in smoothly alongside
/// the gliding shot and clears faster on exit.
pub(super) fn chrome(s: &Editor, panel: El) -> El {
    let shows = match &s.zoom {
        Some(zoom) if !zoom.reduced => zoom.way == Way::In && zoom.arrived,
        _ => true,
    };
    let spring = if shows { CHROME_IN } else { CHROME_OUT };
    panel
        .opacity(if shows { 1.0 } else { 0.0 })
        .opacity_motion(spring)
}

/// The panel's own shot, hidden while its flying copy is in transit (both
/// zooming in and zooming back out) so no duplicate copy fades in at the
/// destination before the shot lands.
pub(super) fn panel_shot(s: &Editor, shot: El) -> El {
    shot.opacity(if s.zooming() { 0.0 } else { 1.0 })
}

/// The shot in flight, over everything, from its card's corner and
/// shadow to the panel's corner, and back.
pub(super) fn flying(p: Paint, s: &Editor) -> Option<El> {
    let zoom = s.zoom.as_ref().filter(|zoom| zoom.flies(s.now))?;
    let picture = s.picture()?;
    zoom.drawn.set(true);
    let k = p.k;
    let rect = zoom.flight.rect();
    let [x, y, w, h] = rect;
    let t = zoom.toward_panel(rect, s.shot_rect());
    let radius = mix(CARD_RADIUS, SHOT_RADIUS, t);
    let mut shot = el()
        .key("zoom")
        .absolute(x, y)
        .size(w, h)
        .radius(radius)
        .fill(k.c.bg_base);
    let is_glass = glass::on();
    if is_glass {
        for shadow in glass::shadows(glass::Lift::Card) {
            shot = shot.box_shadow(lifted(shadow, 1.0 - t));
        }
    } else {
        for shadow in &k.elevation.floating {
            shot = shot.box_shadow(lifted(*shadow, 1.0 - t));
        }
    }
    let card_edge = el().absolute(0.0, 0.0).size(w, h).radius(radius);
    let card_edge = if is_glass {
        glass::rim(card_edge).opacity(1.0 - t)
    } else {
        card_edge.border(p.hair, k.c.border_weak).opacity(1.0 - t)
    };
    let panel_edge = el()
        .absolute(0.0, 0.0)
        .size(w, h)
        .radius(radius)
        .border(p.hair, k.alpha(k.c.text_base, 0.14))
        .opacity(t);
    Some(
        shot.pixels_fit(picture.image.pixels(), rune::SurfaceFit::Fit)
            .child(card_edge)
            .child(panel_edge)
            .opacity(if zoom.dissolving() { 0.0 } else { 1.0 })
            .opacity_motion(Anim::from(if zoom.gone { GONE } else { HAND_BACK }))
            .motion(Spring::NONE)
            .transition(Transition::none()),
    )
}

#[cfg(test)]
mod tests;
