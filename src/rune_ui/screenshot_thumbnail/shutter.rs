//! The shutter (Labs › Unified capture): a brief white flash over exactly
//! what was just shot, and the hold that keeps a new card where it was
//! taken until it has been seen there.
//!
//! The flash is asked for the moment the pixels are in hand, before the
//! shot is encoded and saved, so it answers the click and can never be in
//! the picture. Its card comes a little later, starts as the shot itself on
//! the screen it was part of, and only then lifts off into the corner
//! ([`super::flight`]).
//!
//! Both wait for the overlay to draw them: its panel takes a moment to come
//! up, and a flash or a flight stepped meanwhile was over before anyone saw
//! it, which is why a shot used to simply appear in the corner.

use std::cell::Cell;

use rune::{El, Spring as Motion, el};

use crate::rune_hud::spring::{Spec, Spring};
use crate::rune_ui::controls::Paint;

/// The flash fading out: critically damped, about a sixth of a second.
pub(super) const FLASH: Spec = Spec::new(0.16, 0.0);
/// How white it starts: over a small area, and over a whole display, where
/// that much white would dazzle.
pub(super) const FLASH_PEAK: [f32; 2] = [0.8, 0.4];
/// A card rests this long where it was taken, once drawn there, before it
/// lifts off.
pub(super) const HOLD_S: f64 = 0.05;
/// A flash or a card never drawn goes ahead after this long: the overlay
/// couldn't show.
pub(super) const UNSEEN_S: f64 = 1.0;
/// Frame-paced wake interval while waiting for the panel's first draw, avoiding
/// a 0 ms busy-spin on the main runloop.
pub(super) const POLL_UNSEEN_S: f64 = 1.0 / 60.0;
/// The overlay stays up this long after a flash for its card, so the card
/// needn't bring the panel up again.
const EXPECT_S: f64 = 2.5;

/// Shared wait-until-drawn gate for [`Flash`] and [`Launch`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Unseen {
    born: Option<f64>,
}

enum Seen {
    Ready(f64),
    Wait(f64),
    TimedOut,
}

impl Unseen {
    fn step(&mut self, drawn: bool, now: f64) -> Seen {
        let born = *self.born.get_or_insert(now);
        if drawn {
            Seen::Ready(born)
        } else if now >= born + UNSEEN_S {
            Seen::TimedOut
        } else {
            Seen::Wait((now + POLL_UNSEEN_S).min(born + UNSEEN_S))
        }
    }
}

/// A flash over the area just shot.
pub(super) struct Flash {
    rect: [f32; 4],
    peak: f32,
    level: Spring,
    /// The view drew it.
    drawn: Cell<bool>,
    unseen: Unseen,
}

/// What a flash is doing, for the poll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Phase {
    /// Not drawn yet, or faded and waiting for its card until then.
    Waiting(f64),
    /// Fading: a frame is due.
    Fading,
    Gone,
}

impl Flash {
    /// A flash over `rect` on a display `screen` points large.
    pub(super) fn over(rect: [f32; 4], screen: (f32, f32)) -> Self {
        let share = (rect[2] * rect[3]) / (screen.0 * screen.1).max(1.0);
        Self {
            rect,
            peak: super::flight::mix(FLASH_PEAK[0], FLASH_PEAK[1], share.clamp(0.0, 1.0).sqrt()),
            level: Spring::at(1.0),
            drawn: Cell::new(false),
            unseen: Unseen::default(),
        }
    }

    /// How white it is now.
    pub(super) fn level(&self) -> f32 {
        self.level.x.clamp(0.0, 1.0) * self.peak
    }

    #[cfg(test)]
    pub(super) fn see(&self) {
        self.drawn.set(true);
    }

    /// Moves `dt` seconds on. `awaited`: no card shows yet, so the overlay
    /// waits for this one's.
    pub(super) fn step(&mut self, now: f64, dt: f64, reduced: bool, awaited: bool) -> Phase {
        if reduced {
            return Phase::Gone;
        }
        let born = match self.unseen.step(self.drawn.get(), now) {
            Seen::Ready(born) => born,
            Seen::Wait(until) => return Phase::Waiting(until),
            Seen::TimedOut => return Phase::Gone,
        };
        self.level.step_to(0.0, FLASH, dt.clamp(0.0, 0.05) as f32);
        if !self.level.settled(FLASH, 0.004) {
            return Phase::Fading;
        }
        self.level.jump(0.0);
        if awaited && now < born + EXPECT_S {
            Phase::Waiting(born + EXPECT_S)
        } else {
            Phase::Gone
        }
    }
}

/// The flash where it is. Drawing it starts it fading.
pub(super) fn view(p: Paint, flash: &Flash) -> El {
    flash.drawn.set(true);
    let [x, y, w, h] = flash.rect;
    el().key("shutter")
        .absolute(x, y)
        .size(w, h)
        .fill(p.k.alpha(p.k.c.white, flash.level()))
        .motion(Motion::NONE)
        .a11y_hidden()
}

/// A new card's first moments: where it was taken until drawn there, an
/// optional beat's hold (`hold == true` for on-screen captures; skipped for
/// restored/off-screen cards), then its flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Launch {
    Unseen {
        hold: bool,
        wait: Unseen,
    },
    /// Drawn where it was taken, at these animation seconds.
    Held(f64),
    Flying,
}

impl Default for Launch {
    fn default() -> Self {
        Self::new(true)
    }
}

impl Launch {
    pub(super) const fn new(hold: bool) -> Self {
        Self::Unseen {
            hold,
            wait: Unseen { born: None },
        }
    }

    /// Moves on at `now`, `drawn` saying the view has shown the card: when
    /// to look again, or none once it may fly.
    pub(super) fn step(&mut self, drawn: bool, now: f64) -> Option<f64> {
        match self {
            Self::Unseen { hold, wait } => match wait.step(drawn, now) {
                Seen::Wait(until) => Some(until),
                Seen::TimedOut => {
                    *self = Self::Flying;
                    None
                }
                Seen::Ready(_) if *hold => {
                    *self = Self::Held(now);
                    Some(now + HOLD_S)
                }
                Seen::Ready(_) => {
                    *self = Self::Flying;
                    None
                }
            },
            Self::Held(at) if now >= *at + HOLD_S => {
                *self = Self::Flying;
                None
            }
            Self::Held(at) => Some(*at + HOLD_S),
            Self::Flying => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flash_waits_to_be_drawn_then_fades_in_a_sixth_of_a_second() {
        let mut flash = Flash::over([100.0, 80.0, 400.0, 300.0], (1440.0, 900.0));
        assert!(flash.level() > 0.6, "a small area flashes bright");
        // The panel is still coming up: nothing fades unseen, and wakes are
        // frame-paced (`> now`) rather than spinning at 0 ms.
        for i in 0..30 {
            let now = f64::from(i) / 120.0;
            let Phase::Waiting(until) = flash.step(now, 1.0 / 120.0, false, true) else {
                panic!("expected Waiting while unseen");
            };
            assert!(until > now);
        }
        let peak = flash.level();
        flash.see();
        let mut frames = 0;
        let mut now = 0.25;
        while flash.step(now, 1.0 / 120.0, false, false) == Phase::Fading {
            frames += 1;
            now += 1.0 / 120.0;
            assert!(flash.level() <= peak, "it only fades");
        }
        let seconds = f64::from(frames) / 120.0;
        assert!((0.12..=0.2).contains(&seconds), "faded in {seconds} s");
        assert_eq!(flash.level(), 0.0);
        assert_eq!(flash.step(now, 1.0 / 120.0, false, false), Phase::Gone);
    }

    #[test]
    fn a_whole_display_flashes_softer_and_reduce_motion_not_at_all() {
        let screen = (1440.0, 900.0);
        let small = Flash::over([0.0, 0.0, 200.0, 120.0], screen);
        let mut whole = Flash::over([0.0, 0.0, 1440.0, 900.0], screen);
        assert!(whole.level() < small.level());
        assert!((whole.level() - FLASH_PEAK[1]).abs() < 1e-4);
        whole.see();
        assert_eq!(whole.step(0.0, 0.0, true, true), Phase::Gone);
    }

    #[test]
    fn a_faded_flash_keeps_the_overlay_for_its_card_and_an_unseen_one_gives_up() {
        let mut flash = Flash::over([0.0, 0.0, 200.0, 120.0], (1440.0, 900.0));
        flash.see();
        let mut now = 0.0;
        while flash.step(now, 1.0 / 60.0, false, true) == Phase::Fading {
            now += 1.0 / 60.0;
        }
        assert_eq!(flash.step(now, 0.0, false, true), Phase::Waiting(EXPECT_S));
        assert_eq!(flash.step(now, 0.0, false, false), Phase::Gone);
        assert_eq!(flash.step(EXPECT_S, 0.0, false, true), Phase::Gone);

        let mut unseen = Flash::over([0.0, 0.0, 200.0, 120.0], (1440.0, 900.0));
        assert_eq!(
            unseen.step(0.0, 0.0, false, true),
            Phase::Waiting(POLL_UNSEEN_S)
        );
        assert_eq!(unseen.step(UNSEEN_S, 0.0, false, true), Phase::Gone);
    }

    #[test]
    fn a_card_flies_only_once_seen_and_restored_cards_skip_the_hold() {
        let mut launch = Launch::default();
        assert_eq!(launch.step(false, 3.0), Some(3.0 + POLL_UNSEEN_S));
        assert_eq!(launch.step(false, 3.4), Some(3.4 + POLL_UNSEEN_S));
        assert_eq!(launch.step(true, 3.5), Some(3.5 + HOLD_S));
        assert_eq!(launch.step(true, 3.5 + HOLD_S * 0.5), Some(3.5 + HOLD_S));
        assert_eq!(launch.step(true, 3.5 + HOLD_S), None);
        assert_eq!(launch, Launch::Flying);

        // Restored / off-screen cards (`Launch::new(false)`) fly immediately once drawn.
        let mut restored = Launch::new(false);
        assert_eq!(restored.step(false, 1.0), Some(1.0 + POLL_UNSEEN_S));
        assert_eq!(restored.step(true, 1.02), None);
        assert_eq!(restored, Launch::Flying);

        let mut unseen = Launch::default();
        assert_eq!(unseen.step(false, 0.0), Some(POLL_UNSEEN_S));
        assert_eq!(unseen.step(false, UNSEEN_S), None);
    }
}
