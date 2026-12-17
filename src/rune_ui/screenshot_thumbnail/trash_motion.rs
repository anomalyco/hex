//! How the Trash zone moves while a card drags (Labs › Unified capture),
//! and how it takes one.
//!
//! Reduce Motion keeps the tint and the fades and drops every move.

use std::time::Duration;

use rune::Tx;

use super::flight::{self, Flight};
use super::trash_zone::{self, Pull};
use super::{Cards, Lent};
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
/// Pointer poll interval while a drag is stationary (no GPU redraw unless moved).
const IDLE_DRAG_POLL_S: f64 = 1.0 / 60.0;

/// A card's picture on its way into the bin.
struct Swallow {
    id: u64,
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
    swallows: Vec<Swallow>,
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
            swallows: Vec::new(),
        }
    }
}

impl Trash {
    /// A drag begins with the zone at `zone`, preserving any in-flight swallow
    /// ghosts from a card dropped moments earlier.
    fn begin(&mut self, zone: [f32; 4]) {
        if self.swallows.is_empty() && self.springs_settled() {
            *self = Self {
                zone,
                ..Self::default()
            };
        } else {
            self.zone = zone;
        }
    }

    fn springs_settled(&self) -> bool {
        self.near.settled(NEAR, 0.002)
            && self.lock.settled(LOCK, 0.002)
            && self.icon.settled(ICON, 0.002)
            && self.gulp.settled(ICON, 0.002)
            && self.lean.iter().all(|s| s.settled(NEAR, 0.05))
    }

    pub(super) fn zone(&self) -> [f32; 4] {
        self.zone
    }

    /// Whether any card's picture is on its way into the bin.
    pub(super) fn swallowing(&self) -> bool {
        !self.swallows.is_empty()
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

    /// Every swallowed picture currently flying into the bin.
    pub(super) fn ghosts(&self) -> impl Iterator<Item = (u64, &rune::Image, [f32; 4], f32)> {
        self.swallows
            .iter()
            .map(|s| (s.id, &s.image, s.flight.rect(), s.fade.x.clamp(0.0, 1.0)))
    }

    /// Drops a card's in-flight picture after its delete failed.
    pub(super) fn cancel_swallow(&mut self, id: u64) {
        self.swallows.retain(|s| s.id != id);
    }

    #[cfg(test)]
    pub(super) fn ghost(&self) -> Option<(&rune::Image, [f32; 4], f32)> {
        self.swallows
            .last()
            .map(|s| (&s.image, s.flight.rect(), s.fade.x.clamp(0.0, 1.0)))
    }

    /// The zone takes `image`, a card `size` large let go with its picture
    /// at `from`.
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    fn take(&mut self, id: u64, image: rune::Image, size: (f32, f32), from: [f32; 4]) {
        let [mx, my] = trash_zone::mouth(self.zone);
        let (w, h) = (size.0 * SWALLOW_SCALE, size.1 * SWALLOW_SCALE);
        self.swallows.push(Swallow {
            id,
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
        let mut any_ungulped = false;
        for swallow in &mut self.swallows {
            let age = now - *swallow.since.get_or_insert(now);
            let holding = age < GULP_AFTER_S;
            any_ungulped |= holding;
            if !holding && !swallow.gulped {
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
        }
        self.swallows
            .retain(|s| s.since.is_none_or(|since| now - since < SWALLOW_S));
        if pull.is_none() && !self.swallows.is_empty() {
            near = 1.0;
            locked = any_ungulped;
            lean = [0.0; 2];
        }
        let lock = if locked { 1.0 } else { 0.0 };
        if reduced {
            self.near.jump(near);
            self.lock.jump(lock);
            self.icon.jump(lock);
            self.gulp.jump(0.0);
            self.lean = [Spring::at(0.0); 2];
            return !self.swallows.is_empty();
        }
        self.near.step_to(near, NEAR, dt);
        self.lock.step_to(lock, LOCK, dt);
        self.icon.step_to(lock, ICON, dt);
        self.gulp.step_to(0.0, ICON, dt);
        for (spring, to) in self.lean.iter_mut().zip(lean) {
            spring.step_to(to, NEAR, dt);
        }
        !self.swallows.is_empty() || !self.springs_settled()
    }
}

impl Cards {
    pub(super) fn drag_began(&mut self, id: u64, tx: &mut Tx) {
        self.file_drag = Some(id);
        self.drag_began_with(id, tx, crate::labs::unified_capture());
        tx.wake_after(Duration::ZERO);
    }

    /// Card `id` was picked up: with Labs › Unified capture on, the zone
    /// comes in beside the stack and seeds `grab` immediately.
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
        #[cfg(target_os = "macos")]
        let pointer = super::trash_drop::pointer();
        #[cfg(not(target_os = "macos"))]
        let pointer = None;
        self.dragging = Some(id);
        self.trash.begin(self.zone());
        trash_zone::publish(id, path, self.trash.zone(), card, pointer);
        tx.animated();
        tx.wake_after(Duration::ZERO);
    }

    pub(super) fn drag_ended(&mut self, id: u64, tx: &mut Tx) {
        if self.file_drag == Some(id) {
            self.file_drag = None;
            tx.wake_after(Duration::ZERO);
        }
        if self.dragging == Some(id) {
            if trash_zone::is_swallowing(id) {
                // `performDragOperation:` accepted this drop; keep the card
                // ghosted and the Trash zone mounted until `swallow` runs.
                return;
            }
            self.dragging = None;
            trash_zone::clear();
            tx.animated();
            tx.wake_after(Duration::ZERO);
        }
    }

    /// The zone moved with the stack to another display mid-drag.
    pub(super) fn republish_trash(&mut self) {
        if let Some(id) = self.dragging
            && let Some((_, card)) = self.slots().into_iter().find(|(at, _)| *at == id)
        {
            self.trash.zone = self.zone();
            trash_zone::relocate(id, self.trash.zone, card);
        }
    }

    /// The zone takes card `id`, let go over it with its drag picture at
    /// `from`. Only the drag picture leaves; the card awaits confirmation or
    /// the delete result.
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(super) fn swallow(&mut self, id: u64, from: [f32; 4], tx: &mut Tx) {
        trash_zone::finish_swallow(id);
        self.drag_ended(id, tx);
        let Some(card) = self.get(id) else { return };
        let [_, _, w, h] = card.flight.rect();
        let image = card.shot.image.clone();
        self.trash.take(id, image, (w, h), from);
        self.ask_delete(id, tx);
        tx.animated();
        tx.wake_after(Duration::ZERO);
    }

    /// One poll of the zone, `dt` seconds on; returns `(changed, next_wake)`
    /// so stationary drags schedule a pointer poll without triggering 120 FPS
    /// full-screen GPU redraws.
    pub(super) fn step_trash(&mut self, now: f64, dt: f64, reduced: bool) -> (bool, Option<f64>) {
        if self.dragging.is_none() && !self.trash.swallowing() {
            return (false, None);
        }
        let before = self.trash.look();
        let was_swallowing = self.trash.swallowing();
        #[cfg(target_os = "macos")]
        if self.dragging.is_some()
            && let Some(pointer) = super::trash_drop::pointer()
            && trash_zone::pull().is_none_or(|p| p.pointer != pointer)
        {
            trash_zone::track(pointer);
        }
        let pull = self.dragging.and_then(|_| trash_zone::pull());
        if self.trash.step(pull, now, dt, reduced) {
            (true, Some(now))
        } else {
            let changed = self.trash.look() != before || self.trash.swallowing() != was_swallowing;
            let wake = self.dragging.map(|_| now + IDLE_DRAG_POLL_S);
            (changed, wake)
        }
    }
}

#[cfg(test)]
impl Cards {
    /// A still of card `id` mid-drag: the zone at rest beside the stack, or
    /// `held`, gripping the card.
    pub(super) fn drag_still(&mut self, id: u64, held: bool) {
        self.dragging = Some(id);
        self.trash.begin(self.zone());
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
