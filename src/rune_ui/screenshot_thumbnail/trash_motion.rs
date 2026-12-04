//! How the Trash zone moves while a card drags (Labs › Unified capture),
//! and how it takes one.
//!
//! The zone notices the card coming, opens to receive it, grips it once
//! it's over, and swallows it on release. Each beat is a spring the
//! overlay's poll steps toward what [`trash_zone::Pull`] asks:
//!
//! - **Anticipation** ([`NEAR`]): from [`trash_zone::APPROACH`] off, the
//!   zone grows a little, leans toward the pointer and warms to the danger
//!   tint, as far as the card is near.
//! - **Lock** ([`LOCK`], then [`ICON`]): over the zone its shell snaps out
//!   with no bounce while the bin lifts a beat behind it on the HUD family's
//!   spring, so the grip reads as two parts of one move.
//! - **Swallow** ([`SWALLOW`], [`SWALLOW_FADE`]): let go, the card's
//!   picture carries on from where the pointer left it into the bin,
//!   shrinking to [`SWALLOW_SCALE`] of the card and fading; the zone gulps
//!   as it arrives and then leaves.
//!
//! Reduce Motion keeps the tint and the fades and drops every move.

use std::path::PathBuf;
use std::time::Duration;

use rune::Tx;

use super::flight::{self, Flight};
use super::trash_zone::{self, Pull};
use super::{Cards, Lent, card_size};
use crate::rune_hud::spring::{MORPH, REDUCED_FADE, Spec, Spring};

/// The zone following how near the card is: quick, and never past it.
pub(super) const NEAR: Spec = Spec::new(0.22, 0.0);
/// The shell taking the card, and letting it go: crisp, no bounce.
pub(super) const LOCK: Spec = Spec::new(0.20, 0.0);
/// The bin lifting behind the shell, and the gulp: the HUD family's bounce.
pub(super) const ICON: Spec = MORPH;
/// The card's picture into the bin: the flight's way out.
pub(super) const SWALLOW: Spec = flight::FLY_OUT;
pub(super) const SWALLOW_FADE: Spec = Spec::new(0.22, 0.0);
/// How small the picture is, of its card, as it reaches the bin.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) const SWALLOW_SCALE: f32 = 0.2;
/// The zone stays open this long for the picture, then gulps.
const GULP_AFTER_S: f64 = 0.09;
/// The gulp: a push inward that [`ICON`] turns into a dip of about a
/// twelfth of the zone's size and one small rebound.
const GULP_KICK: f32 = -4.0;
/// From the release until the zone leaves.
pub(super) const SWALLOW_S: f64 = 0.44;
/// How far the zone leans toward a card that's nearly on it.
const LEAN: f32 = 6.0;
/// The most time one step covers, as a flight's.
const MAX_STEP: f64 = 1.0 / 20.0;

/// A card's picture on its way into the bin.
struct Swallow {
    image: rune::Image,
    flight: Flight,
    /// Where it ends: the bin, [`SWALLOW_SCALE`] of its card.
    to: [f32; 4],
    fade: Spring,
    /// Animation seconds it was let go; none until the poll first steps it.
    since: Option<f64>,
    gulped: bool,
}

/// What the zone shows now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    /// 0 far off, 1 with the card at the zone.
    pub(super) near: f32,
    /// 0 free, 1 gripping the card.
    pub(super) lock: f32,
    /// The bin's lift, a beat behind `lock` and a little past it.
    pub(super) icon: f32,
    /// The gulp: below 0 as the zone closes on the card.
    pub(super) gulp: f32,
    /// The zone's lean toward the pointer, in points.
    pub(super) lean: [f32; 2],
}

pub(super) struct Trash {
    zone: [f32; 4],
    near: Spring,
    lock: Spring,
    icon: Spring,
    gulp: Spring,
    lean: [Spring; 2],
    swallow: Option<Swallow>,
}

impl Default for Trash {
    fn default() -> Self {
        Self {
            zone: [0.0; 4],
            near: Spring::at(0.0),
            lock: Spring::at(0.0),
            icon: Spring::at(0.0),
            gulp: Spring::at(0.0),
            lean: [Spring::at(0.0); 2],
            swallow: None,
        }
    }
}

impl Trash {
    /// A drag begins with the zone at `zone`, at rest.
    fn begin(&mut self, zone: [f32; 4]) {
        *self = Self {
            zone,
            ..Self::default()
        };
    }

    pub(super) fn zone(&self) -> [f32; 4] {
        self.zone
    }

    /// Whether a card's picture is on its way into the bin.
    pub(super) fn swallowing(&self) -> bool {
        self.swallow.is_some()
    }

    pub(super) fn look(&self) -> Look {
        Look {
            near: self.near.x.clamp(0.0, 1.0),
            lock: self.lock.x.clamp(0.0, 1.0),
            icon: self.icon.x,
            gulp: self.gulp.x,
            lean: [self.lean[0].x, self.lean[1].x],
        }
    }

    /// The swallowed picture, where it is, and how much of it shows.
    pub(super) fn ghost(&self) -> Option<(&rune::Image, [f32; 4], f32)> {
        self.swallow
            .as_ref()
            .map(|s| (&s.image, s.flight.rect(), s.fade.x.clamp(0.0, 1.0)))
    }

    /// The zone takes `image`, a card `size` large let go with its picture
    /// at `from`.
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    fn take(&mut self, image: rune::Image, size: (f32, f32), from: [f32; 4]) {
        let [mx, my] = trash_zone::mouth(self.zone);
        let (w, h) = (size.0 * SWALLOW_SCALE, size.1 * SWALLOW_SCALE);
        self.swallow = Some(Swallow {
            image,
            flight: Flight::at(from, 1.0),
            to: [mx - w * 0.5, my - h * 0.5, w, h],
            fade: Spring::at(1.0),
            since: None,
            gulped: false,
        });
    }

    /// Moves `dt` seconds toward what `pull` asks; true while anything is
    /// still moving or a picture is on its way in.
    pub(super) fn step(&mut self, pull: Option<Pull>, now: f64, dt: f64, reduced: bool) -> bool {
        let dt = dt.clamp(0.0, MAX_STEP) as f32;
        let (mut near, mut locked) = pull.map_or((0.0, false), |pull| (pull.near, pull.locked));
        let mut lean = [0.0; 2];
        if let Some(pull) = pull.filter(|pull| !pull.locked) {
            let [zx, zy] = trash_zone::center(self.zone);
            let (dx, dy) = (pull.pointer[0] - zx, pull.pointer[1] - zy);
            let far = (dx * dx + dy * dy).sqrt().max(1.0);
            lean = [dx / far * LEAN * pull.near, dy / far * LEAN * pull.near];
        }
        if let Some(swallow) = &mut self.swallow {
            let age = now - *swallow.since.get_or_insert(now);
            // Open for the picture until it's in, then closed on it.
            near = 1.0;
            locked = age < GULP_AFTER_S;
            lean = [0.0; 2];
            if !locked && !swallow.gulped {
                swallow.gulped = true;
                if !reduced {
                    self.gulp.v += GULP_KICK;
                }
            }
            if reduced {
                swallow.fade.step_to(0.0, REDUCED_FADE, dt);
            } else {
                swallow
                    .flight
                    .step_with(swallow.to, 1.0, SWALLOW, f64::from(dt));
                swallow.fade.step_to(0.0, SWALLOW_FADE, dt);
            }
            if age >= SWALLOW_S {
                self.swallow = None;
            }
        }
        let lock = if locked { 1.0 } else { 0.0 };
        if reduced {
            self.near.jump(near);
            self.lock.jump(lock);
            self.icon.jump(lock);
            self.gulp.jump(0.0);
            self.lean = [Spring::at(0.0); 2];
            return self.swallow.is_some();
        }
        self.near.step_to(near, NEAR, dt);
        self.lock.step_to(lock, LOCK, dt);
        self.icon.step_to(lock, ICON, dt);
        self.gulp.step_to(0.0, ICON, dt);
        for (spring, to) in self.lean.iter_mut().zip(lean) {
            spring.step_to(to, NEAR, dt);
        }
        self.swallow.is_some()
            || !(self.near.settled(NEAR, 0.002)
                && self.lock.settled(LOCK, 0.002)
                && self.icon.settled(ICON, 0.002)
                && self.gulp.settled(ICON, 0.002)
                && self.lean.iter().all(|s| s.settled(NEAR, 0.05)))
    }
}

impl Cards {
    pub(super) fn drag_began(&mut self, id: u64, tx: &mut Tx) {
        self.drag_began_with(id, tx, crate::labs::unified_capture());
    }

    /// Card `id` was picked up: with Labs › Unified capture on, the zone
    /// comes in beside the stack.
    pub(super) fn drag_began_with(&mut self, id: u64, tx: &mut Tx, enabled: bool) {
        if !enabled {
            return;
        }
        let Some((path, card)) = self
            .get(id)
            .filter(|card| card.lent == Lent::No)
            .map(|card| (card.shot.path.clone(), card.flight.rect()))
        else {
            return;
        };
        self.dragging = Some(id);
        self.trash.begin(trash_zone::rect(self.screen));
        trash_zone::publish(id, path, self.trash.zone(), card);
        tx.animated();
        tx.wake_after(Duration::ZERO);
    }

    pub(super) fn drag_ended(&mut self, id: u64, tx: &mut Tx) {
        if self.dragging == Some(id) {
            self.dragging = None;
            trash_zone::clear();
            tx.animated();
            tx.wake_after(Duration::ZERO);
        }
    }

    /// The zone moved with the stack to another display mid-drag.
    pub(super) fn republish_trash(&mut self) {
        if let Some(id) = self.dragging
            && let Some((path, card)) = self
                .get(id)
                .map(|card| (card.shot.path.clone(), card.flight.target()))
        {
            self.trash.zone = trash_zone::rect(self.screen);
            trash_zone::publish(id, path, self.trash.zone, card);
        }
    }

    /// The zone takes card `id`, let go over it with its drag picture at
    /// `from`: the card leaves the stack for good and its picture goes into
    /// the bin. Its file, for the caller to move to the Trash.
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(super) fn swallow(&mut self, id: u64, from: [f32; 4], tx: &mut Tx) -> Option<PathBuf> {
        let card = self.remove(id)?;
        self.trash
            .take(card.shot.image.clone(), card_size(&card.shot), from);
        tx.animated();
        tx.wake_after(Duration::ZERO);
        Some(card.shot.path)
    }

    /// One poll of the zone, `dt` seconds on; true while it moves.
    pub(super) fn step_trash(&mut self, now: f64, dt: f64, reduced: bool) -> bool {
        if self.dragging.is_none() && !self.trash.swallowing() {
            return false;
        }
        #[cfg(target_os = "macos")]
        if self.dragging.is_some()
            && let Some(pointer) = super::trash_drop::pointer()
        {
            trash_zone::track(pointer);
        }
        let pull = self.dragging.and_then(|_| trash_zone::pull());
        // A drag reads the pointer every frame, moving or not.
        self.trash.step(pull, now, dt, reduced) || self.dragging.is_some()
    }
}

#[cfg(test)]
impl Cards {
    /// A still of card `id` mid-drag: the zone at rest beside the stack, or
    /// `held`, gripping the card.
    pub(super) fn drag_still(&mut self, id: u64, held: bool) {
        self.dragging = Some(id);
        self.trash.begin(trash_zone::rect(self.screen));
        let on = if held { 1.0 } else { 0.0 };
        for spring in [
            &mut self.trash.near,
            &mut self.trash.lock,
            &mut self.trash.icon,
        ] {
            spring.jump(on);
        }
    }
}

#[cfg(test)]
#[path = "trash_tests.rs"]
mod tests;
