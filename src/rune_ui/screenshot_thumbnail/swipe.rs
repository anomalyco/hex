//! Horizontal two-finger trackpad / Magic Mouse swipe-to-dismiss for stack
//! cards. Single-finger pointer drag remains reserved for file drag-out, so
//! swipes enter through `El::on_wheel` with `precise == true`.

use std::time::Duration;

use rune::{GesturePhase, Tx, WheelEvent};

use super::{Cards, Lent, flight};
use crate::rune_hud::spring::Spring;

/// Points of accumulated travel before locking horizontally or rejecting a
/// vertical scroll.
const LOCK_THRESHOLD: f32 = 3.0;
/// Dominant-axis ratio required to commit to horizontal swipe or reject as
/// vertical scroll.
const AXIS_RATIO: f32 = 1.25;
/// Fraction of the card's width an outward swipe must reach to dismiss without
/// a fast flick.
const DISMISS_FRACTION: f32 = 0.35;
/// Minimum outward displacement (points) required for a velocity flick to
/// dismiss.
const FLICK_MIN_DISTANCE: f32 = 12.0;
/// Minimum outward velocity (points/second) required for a velocity flick to
/// dismiss.
const FLICK_MIN_VELOCITY: f32 = 420.0;
/// Asymptotic scale (points) for inward rubber-band resistance.
const RUBBER_BAND_RANGE: f32 = 48.0;
/// Maximum inward displacement (points); inward swipes never dismiss.
const RUBBER_BAND_MAX: f32 = 32.0;
/// Raw inward travel (points) at which the rubber-band hits [`RUBBER_BAND_MAX`].
const RUBBER_BAND_MAX_TRAVEL: f32 =
    RUBBER_BAND_RANGE * RUBBER_BAND_MAX / (RUBBER_BAND_RANGE - RUBBER_BAND_MAX);
/// Shortest interval (seconds) accepted as a velocity sample.
const MIN_VEL_DT: f64 = 0.002;
/// Longest interval (seconds) before a prior velocity sample is stale.
const MAX_VEL_DT: f64 = 0.15;
/// Exponential moving average weight for each new velocity sample.
const VEL_ALPHA: f32 = 0.45;
/// Clamp spring-back steps to the same cap as [`flight::Flight`].
const MAX_STEP: f64 = 1.0 / 30.0;
/// Displacement/scaled-velocity epsilon (points) for snapping spring-back to 0.
const REST_EPS: f32 = 0.2;
/// Hover/focus action buttons stay hidden above this horizontal offset.
pub(super) const HIDE_ACTIONS_EPS: f32 = 0.5;
/// Outward travel span (in card widths) over which opacity fades.
const FADE_SPAN_FACTOR: f32 = 1.4;
/// Maximum opacity reduction during an outward swipe before release.
const FADE_MAX: f32 = 0.45;

/// Outcome of advancing the swipe spring-back by one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Idle,
    Moving,
    Landed,
}

#[derive(Default)]
pub(super) struct Swipe {
    probe: Option<Probe>,
    track: Option<Track>,
    /// Consumes trailing OS momentum after a swipe dismisses or springs back so
    /// coasting deltas never hit a reflowed card or leak behind the overlay.
    swallow_momentum: bool,
}

#[derive(Clone, Copy, Debug)]
struct Probe {
    id: u64,
    dx: f32,
    dy: f32,
    rejected: bool,
    start_time: f64,
}

impl Probe {
    fn new(id: u64, start_time: f64) -> Self {
        Self {
            id,
            dx: 0.0,
            dy: 0.0,
            rejected: false,
            start_time,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Track {
    id: u64,
    phase: Phase,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Active {
        /// Cumulative raw signed travel along the outward axis (positive
        /// outward, negative inward).
        travel: f32,
        /// Visual x-offset in screen points (with inward rubber-band applied).
        offset: f32,
        /// Smoothed outward velocity in points/second.
        velocity: f32,
        has_velocity: bool,
        last_time: f64,
    },
    Settling {
        spring: Spring,
    },
}

impl Swipe {
    pub(super) fn active(&self, id: u64) -> bool {
        self.active_id() == Some(id)
    }

    pub(super) fn active_id(&self) -> Option<u64> {
        match self.track {
            Some(Track {
                id,
                phase: Phase::Active { .. },
            }) => Some(id),
            _ => None,
        }
    }

    pub(super) fn offset(&self, id: u64) -> f32 {
        match self.track {
            Some(Track {
                id: cur,
                phase: Phase::Active { offset, .. },
            }) if cur == id => offset,
            Some(Track {
                id: cur,
                phase: Phase::Settling { spring },
            }) if cur == id => spring.x,
            _ => 0.0,
        }
    }

    /// Drops swipe state tied to `id`, preserving `swallow_momentum` so
    /// coasting events after a swipe-dismiss stay suppressed.
    pub(super) fn clear_card(&mut self, id: u64) {
        if self.track.is_some_and(|t| t.id == id) {
            self.track = None;
        }
        self.clear_probe(id);
    }

    pub(super) fn clear_all(&mut self) {
        self.track = None;
        self.probe = None;
    }

    fn clear_probe(&mut self, id: u64) {
        if self.probe.is_some_and(|p| p.id == id) {
            self.probe = None;
        }
    }

    pub(super) fn step(&mut self, dt: f64, reduced: bool) -> Step {
        let Some(Track {
            phase: Phase::Settling { spring },
            ..
        }) = &mut self.track
        else {
            return Step::Idle;
        };
        if reduced {
            self.track = None;
            return Step::Landed;
        }
        let dt = dt.clamp(0.0, MAX_STEP) as f32;
        spring.step_to(0.0, flight::LIFT, dt);
        if spring.settled(flight::LIFT, REST_EPS) {
            self.track = None;
            Step::Landed
        } else {
            Step::Moving
        }
    }

    fn consume_momentum(&mut self, phase: GesturePhase) -> bool {
        if !self.swallow_momentum {
            return false;
        }
        if phase == GesturePhase::Ended {
            self.swallow_momentum = false;
        }
        true
    }

    fn begin_active(&mut self, id: u64, sign: f32, dx: f32, start_time: f64, now: f64) {
        let current = self.offset(id);
        let mut travel = invert_signed(current * sign);
        let mut velocity = 0.0;
        let mut has_velocity = false;
        let mut last_time = start_time;
        let signed_dx = dx * sign;
        travel = (travel + signed_dx).max(-RUBBER_BAND_MAX_TRAVEL);
        let offset = map_signed(travel) * sign;
        update_velocity(
            &mut velocity,
            &mut has_velocity,
            &mut last_time,
            signed_dx,
            now,
        );
        self.track = Some(Track {
            id,
            phase: Phase::Active {
                travel,
                offset,
                velocity,
                has_velocity,
                last_time,
            },
        });
    }

    fn move_active(&mut self, sign: f32, dx: f32, now: f64) {
        let Some(Track {
            phase:
                Phase::Active {
                    travel,
                    offset,
                    velocity,
                    has_velocity,
                    last_time,
                },
            ..
        }) = &mut self.track
        else {
            return;
        };
        let signed_dx = dx * sign;
        *travel = (*travel + signed_dx).max(-RUBBER_BAND_MAX_TRAVEL);
        *offset = map_signed(*travel) * sign;
        update_velocity(velocity, has_velocity, last_time, signed_dx, now);
    }

    fn active_release(&self, sign: f32, now: f64, cancelled: bool) -> (f32, f32) {
        let Some(Track {
            phase:
                Phase::Active {
                    offset,
                    velocity,
                    last_time,
                    ..
                },
            ..
        }) = self.track
        else {
            return (0.0, 0.0);
        };
        let outward = offset * sign;
        let stale = now - last_time > MAX_VEL_DT;
        let v = if cancelled || stale { 0.0 } else { velocity };
        (outward, v)
    }

    fn release_to_rest(
        &mut self,
        sign: f32,
        outward_velocity: f32,
        reduced: bool,
        swallow_momentum: bool,
    ) {
        self.swallow_momentum = swallow_momentum;
        let Some(Track {
            id,
            phase: Phase::Active { travel, offset, .. },
        }) = self.track
        else {
            return;
        };
        if reduced {
            self.track = None;
            return;
        }
        let spring = Spring {
            x: offset,
            v: outward_velocity * map_slope(travel) * sign,
            target: 0.0,
        };
        if spring.settled(flight::LIFT, REST_EPS) {
            self.track = None;
        } else {
            self.track = Some(Track {
                id,
                phase: Phase::Settling { spring },
            });
        }
    }
}

impl Cards {
    pub(super) fn swipe_sign(&self) -> f32 {
        if self.layout.left() { -1.0 } else { 1.0 }
    }

    pub(super) fn swipe_active(&self, id: u64) -> bool {
        self.swipe.active(id)
    }

    pub(super) fn swipe_offset(&self, id: u64) -> f32 {
        self.swipe.offset(id)
    }

    pub(super) fn swipe_opacity(&self, offset: f32, width: f32) -> f32 {
        let outward = offset * self.swipe_sign();
        if outward > 0.0 {
            1.0 - (outward / (width.max(1.0) * FADE_SPAN_FACTOR)).clamp(0.0, FADE_MAX)
        } else {
            1.0
        }
    }

    /// Consumes trailing post-dismiss momentum on the overlay root after the
    /// swiped card has been removed, without adding an overlay `.hit()` region.
    pub(super) fn wheel_root(&mut self, ev: WheelEvent) -> bool {
        if ev.momentum {
            return self.swipe.consume_momentum(ev.phase);
        }
        self.swipe.swallow_momentum = false;
        false
    }

    pub(super) fn wheel(&mut self, id: u64, ev: WheelEvent, tx: &mut Tx) -> bool {
        if !ev.dx.is_finite() || !ev.dy.is_finite() {
            return false;
        }
        if ev.momentum {
            return self.swipe.consume_momentum(ev.phase);
        }
        self.swipe.swallow_momentum = false;
        let sign = self.swipe_sign();
        let reduced = self.reduced.get();
        let is_active = self.swipe.active(id);
        let mods = ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.shift;
        if !ev.precise || mods {
            if is_active && (ev.phase == GesturePhase::Ended || ev.cancelled) {
                self.swipe.probe = None;
                self.swipe.release_to_rest(sign, 0.0, reduced, false);
                tx.animated();
                tx.wake_after(Duration::ZERO);
                return true;
            }
            if matches!(ev.phase, GesturePhase::Began | GesturePhase::Ended) || ev.cancelled {
                self.swipe.clear_probe(id);
            }
            return false;
        }
        let Some(card) = self.get(id) else {
            if is_active {
                self.swipe.clear_card(id);
            }
            return false;
        };
        let blocked = card.lent != Lent::No
            || self.file_drag.is_some()
            || self.menu.is_some()
            || self.deletion.is_some()
            || self.swipe.active_id().is_some_and(|other| other != id);
        if blocked || (!is_active && !card.flight.resting()) {
            return false;
        }
        let width = card.flight.target()[2].max(1.0);
        let now = ev.time.filter(|t| t.is_finite()).unwrap_or(self.now);

        if is_active && ev.phase != GesturePhase::Began {
            return self.wheel_active(id, ev, sign, width, now, reduced, tx);
        }
        if is_active {
            // A previous gesture's `Ended` was missed; settle from here so the
            // new gesture can re-probe cleanly and catch the card in place.
            self.swipe.release_to_rest(sign, 0.0, reduced, false);
            tx.animated();
            tx.wake_after(Duration::ZERO);
        }
        self.wheel_probe(id, ev, sign, now, tx)
    }

    #[allow(clippy::too_many_arguments)]
    fn wheel_active(
        &mut self,
        id: u64,
        ev: WheelEvent,
        sign: f32,
        width: f32,
        now: f64,
        reduced: bool,
        tx: &mut Tx,
    ) -> bool {
        if ev.dx != 0.0 && !ev.cancelled {
            self.swipe.move_active(sign, ev.dx, now);
        }
        if ev.phase == GesturePhase::Ended || ev.cancelled {
            self.swipe.probe = None;
            let (outward, velocity) = self.swipe.active_release(sign, now, ev.cancelled);
            let dismiss = !ev.cancelled
                && (outward >= width * DISMISS_FRACTION
                    || (outward >= FLICK_MIN_DISTANCE && velocity >= FLICK_MIN_VELOCITY));
            if dismiss {
                // Clear the active track before `close` so `busy(id)` does not
                // block dismissal, and preserve momentum swallowing across it.
                self.swipe.track = None;
                self.swipe.swallow_momentum = true;
                self.close(id, tx);
            } else {
                self.swipe
                    .release_to_rest(sign, velocity, reduced, !ev.cancelled);
                tx.animated();
                tx.wake_after(Duration::ZERO);
            }
            return true;
        }
        if ev.dx != 0.0 {
            tx.animated();
            tx.wake_after(Duration::ZERO);
        }
        true
    }

    fn wheel_probe(&mut self, id: u64, ev: WheelEvent, sign: f32, now: f64, tx: &mut Tx) -> bool {
        if ev.cancelled || ev.phase == GesturePhase::Ended {
            self.swipe.probe = None;
            return false;
        }
        if ev.phase == GesturePhase::Began || !self.swipe.probe.is_some_and(|p| p.id == id) {
            self.swipe.probe = Some(Probe::new(id, now));
        }
        if ev.dx == 0.0 && ev.dy == 0.0 {
            return false;
        }
        let probe = self.swipe.probe.as_mut().expect("probe initialized");
        if probe.rejected {
            return false;
        }
        probe.dx += ev.dx;
        probe.dy += ev.dy;
        let (ax, ay) = (probe.dx.abs(), probe.dy.abs());
        if ay >= LOCK_THRESHOLD && ay >= ax * AXIS_RATIO {
            probe.rejected = true;
            return false;
        }
        if ax >= LOCK_THRESHOLD && ax > ay * AXIS_RATIO {
            let total_dx = probe.dx;
            let start_time = probe.start_time;
            self.swipe.probe = None;
            self.swipe.begin_active(id, sign, total_dx, start_time, now);
            tx.animated();
            tx.wake_after(Duration::ZERO);
            return true;
        }
        // Keep Rune's wheel owner on this card for non-zero horizontal-leaning
        // deltas until the lock threshold resolves: with no horizontal scroll
        // viewport in the overlay, Rune's `wheel_scroll_pick` latches
        // `WheelOwner::Vertical` on a declined delta >= 1 pt and stops sending
        // later events of the same phased gesture.
        ax >= ay
    }
}

fn map_signed(travel: f32) -> f32 {
    if travel >= 0.0 {
        travel
    } else {
        let d = -travel;
        -(d / (1.0 + d / RUBBER_BAND_RANGE)).min(RUBBER_BAND_MAX)
    }
}

fn invert_signed(signed: f32) -> f32 {
    if signed >= 0.0 {
        signed
    } else {
        let y = (-signed).min(RUBBER_BAND_MAX);
        -(y * RUBBER_BAND_RANGE / (RUBBER_BAND_RANGE - y))
    }
}

fn map_slope(travel: f32) -> f32 {
    if travel >= 0.0 {
        1.0
    } else if travel <= -RUBBER_BAND_MAX_TRAVEL {
        0.0
    } else {
        let denom = 1.0 + (-travel) / RUBBER_BAND_RANGE;
        1.0 / (denom * denom)
    }
}

fn update_velocity(
    velocity: &mut f32,
    has_velocity: &mut bool,
    last_time: &mut f64,
    signed_dx: f32,
    now: f64,
) {
    if signed_dx == 0.0 {
        return;
    }
    let dt = now - *last_time;
    if dt > MAX_VEL_DT {
        *velocity = 0.0;
        *has_velocity = false;
    } else if dt >= MIN_VEL_DT {
        let sample = signed_dx / dt as f32;
        *velocity = if *has_velocity {
            *velocity * (1.0 - VEL_ALPHA) + sample * VEL_ALPHA
        } else {
            *has_velocity = true;
            sample
        };
    }
    if dt >= 0.0 {
        *last_time = now;
    }
}
