//! How the call app's speaking mark behaves on this call, measured on the
//! one person Hex can check: the user.
//!
//! Hex hears the user's microphone and sees the user's own tile. Comparing
//! the two gives how long the mark takes to come on after someone starts
//! talking and how long it lingers after they stop, and it shows whether
//! the reader is reading the call at all. If the user's tile lights while
//! the microphone is silent and never while the user talks, nothing the
//! reader saw is used; if the user's tile never lights at all, the user may
//! be muted in the call app and naming stays on the assumed timing.

use super::evidence::Interval;
use super::floor::POLL_MS;

/// The mark's delays. Until a call has shown enough, Hex assumes the slow
/// end of what call apps were described as doing: half a second to come on
/// as the reader sees it, a second and a half to go off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timing {
    /// From the start of speech to the first look that shows the mark.
    pub onset_lag_ms: u64,
    /// From the end of speech to the last look that shows the mark.
    pub release_tail_ms: u64,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            onset_lag_ms: 500,
            release_tail_ms: 1_500,
        }
    }
}

/// What a call has shown about its own speaking mark.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Calibration {
    /// Too little to judge. Names are still worked out, on the assumed
    /// timing.
    Unproven,
    /// The user's tile follows the user's microphone, with this timing.
    Healthy(Timing),
    /// It does not. Nobody is named from what the reader saw.
    Unhealthy,
}

impl Calibration {
    /// The timing to place the floor with, or none when the floor is not
    /// to be believed.
    pub fn timing(self) -> Option<Timing> {
        match self {
            Self::Unproven => Some(Timing::default()),
            Self::Healthy(timing) => Some(timing),
            Self::Unhealthy => None,
        }
    }
}

/// How many turns the user's tile must light for before the call is judged.
const ENOUGH_TURNS: usize = 5;
/// How many of those turns the microphone must account for before the
/// call is believed.
const ENOUGH_MATCHES: usize = 3;
/// How many measurements a delay needs before it replaces the assumed one.
const ENOUGH_SAMPLES: usize = 3;
/// A mark held for less than this is a flicker, not a turn: a breath, a
/// laugh or a burst of noise the call app heard and Hex did not transcribe.
/// Up to three looks. It still shows whether the tile ever lights for the
/// user, but it is not weighed in judging how well it follows them.
const SHORTEST_TURN_MS: u64 = 3 * POLL_MS;
/// A mark that comes on later than this after speech was not set off by it.
const LONGEST_LAG_MS: u64 = 2_000;
/// A mark that outlasts speech by more than this was not kept on by it.
const LONGEST_TAIL_MS: u64 = 4_000;
/// How close the end of speech may be to the mark coming on and still be
/// what set it off: one look.
const LOOK_MS: u64 = POLL_MS;
/// The user talking this long, this many times, while a tile that lit for
/// turns elsewhere never lights for them, is a reader watching the wrong
/// tile.
const UNSEEN_TURN_MS: u64 = 2_000;
const UNSEEN_TURNS: usize = 8;
/// Live settle horizon covering the 10 s rolling microphone chunk ceiling plus
/// speaking-mark onset lag so an in-flight local turn never trips `Unhealthy`
/// before its microphone ASR chunk flushes.
pub(super) const LIVE_SETTLE_HORIZON_MS: u64 = 12_000;

/// Calibration verdict paired with `(explained_ms, lit_ms)` across settled
/// turns once enough turns exist, enabling stateful live hysteresis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CalibrationReading {
    pub(super) calibration: Calibration,
    pub(super) settled_ratio: Option<(u64, u64)>,
}

/// Judges a call from when the user's tile was marked
/// ([`local_floor`](super::floor::local_floor)) and when the user's
/// microphone heard speech, both on the recording's clock.
///
/// Only turns, marks held for at least [`SHORTEST_TURN_MS`], are judged,
/// and they are weighed by how long they lasted: a tile is healthy when
/// the microphone accounts for four fifths of the time it was lit for
/// turns, across at least [`ENOUGH_MATCHES`] of them. So a few early
/// flickers never outweigh minutes of speech the tile followed, while
/// someone else's tile, lit through the user's silences, stays unhealthy.
pub fn calibrate(local_floor: &[Interval], microphone_speech: &[Interval]) -> Calibration {
    calibrate_settled(local_floor, microphone_speech, None).calibration
}

/// Horizon-aware calibration used during live rolling refreshes. Any local
/// tile interval ending after `settled_ms` that does not yet have a flushed
/// microphone match is held out of the unexplained denominator until settled.
pub(super) fn calibrate_settled(
    local_floor: &[Interval],
    microphone_speech: &[Interval],
    settled_ms: Option<u64>,
) -> CalibrationReading {
    let mut sorted_buf;
    let mic: &[Interval] = if microphone_speech
        .windows(2)
        .all(|w| w[0].start_ms() <= w[1].start_ms())
    {
        microphone_speech
    } else {
        sorted_buf = microphone_speech.to_vec();
        sorted_buf.sort_by_key(|iv| (iv.start_ms(), iv.end_ms()));
        &sorted_buf
    };
    let mut max_end = Vec::with_capacity(mic.len());
    let mut running_end = 0_u64;
    for iv in mic {
        running_end = running_end.max(iv.end_ms());
        max_end.push(running_end);
    }
    let overlapping = |max_start: u64, min_end_plus: u64, plus: u64| {
        let upper = mic.partition_point(|s| s.start_ms() <= max_start);
        let mut idx = upper;
        let mut out_first = upper;
        while idx > 0 && max_end[idx - 1].saturating_add(plus) >= min_end_plus {
            idx -= 1;
            out_first = idx;
        }
        &mic[out_first..upper]
    };
    let spoke_near = |lit: &Interval| {
        overlapping(lit.end_ms(), lit.start_ms(), LONGEST_LAG_MS)
            .iter()
            .any(|s| s.end_ms().saturating_add(LONGEST_LAG_MS) >= lit.start_ms())
    };
    let is_settled_lit =
        |lit: &&Interval| settled_ms.is_none_or(|cutoff| lit.end_ms() <= cutoff || spoke_near(lit));
    let settled_floor: Vec<&Interval> = local_floor.iter().filter(is_settled_lit).collect();

    let unseen = mic
        .iter()
        .filter(|speech| speech.end_ms() - speech.start_ms() >= UNSEEN_TURN_MS)
        .filter(|speech| settled_ms.is_none_or(|cutoff| speech.end_ms() <= cutoff))
        .count();
    let lit_elsewhere = settled_floor.len() >= ENOUGH_TURNS && unseen >= ENOUGH_MATCHES;
    let turns = settled_floor
        .into_iter()
        .filter(|lit| lit.end_ms() - lit.start_ms() >= SHORTEST_TURN_MS)
        .collect::<Vec<_>>();
    // An empty local floor means the user may simply be muted in the call app
    // while speaking into their microphone elsewhere (such as dictating or
    // talking in the room). Only a tile that actually lights, for turns or
    // repeatedly in silence, without ever following the user's speech shows
    // the reader is watching the wrong tile or out of sync.
    if !local_floor.iter().any(spoke_near)
        && ((!turns.is_empty() && unseen >= UNSEEN_TURNS) || lit_elsewhere)
    {
        return CalibrationReading {
            calibration: Calibration::Unhealthy,
            settled_ratio: None,
        };
    }
    if turns.len() < ENOUGH_TURNS {
        return CalibrationReading {
            calibration: Calibration::Unproven,
            settled_ratio: None,
        };
    }

    let (mut lit_ms, mut explained_ms, mut explained) = (0, 0, 0);
    let mut lags = Vec::new();
    let mut tails = Vec::new();
    for lit in turns {
        let length = lit.end_ms() - lit.start_ms();
        lit_ms += length;
        if !spoke_near(lit) {
            continue;
        }
        explained += 1;
        explained_ms += length;
        // The speech under way when the mark came on set it off.
        let started = overlapping(lit.start_ms(), lit.start_ms(), LOOK_MS)
            .iter()
            .filter(|speech| speech.end_ms() + LOOK_MS >= lit.start_ms())
            .map(|speech| lit.start_ms() - speech.start_ms())
            .min();
        lags.extend(started.filter(|lag| *lag <= LONGEST_LAG_MS));
        // The last speech to end under the mark is what it outlasted,
        // unless the user was still talking when it went.
        let near_end = overlapping(lit.end_ms(), lit.start_ms(), 0);
        let still_talking = near_end
            .iter()
            .any(|speech| speech.contains(lit.end_ms()) && speech.end_ms() > lit.end_ms());
        let stopped = near_end
            .iter()
            .filter(|speech| lit.contains(speech.end_ms()))
            .map(|speech| lit.end_ms() - speech.end_ms())
            .min();
        tails.extend(stopped.filter(|tail| !still_talking && *tail <= LONGEST_TAIL_MS));
    }

    let settled_ratio = Some((explained_ms, lit_ms));
    if explained_ms * 5 < lit_ms * 4 {
        return CalibrationReading {
            calibration: Calibration::Unhealthy,
            settled_ratio,
        };
    }
    if explained < ENOUGH_MATCHES {
        return CalibrationReading {
            calibration: Calibration::Unproven,
            settled_ratio,
        };
    }
    let assumed = Timing::default();
    CalibrationReading {
        calibration: Calibration::Healthy(Timing {
            // The middle lag: a turn begun over someone else lights late.
            onset_lag_ms: ranked(&mut lags, 1, 2).unwrap_or(assumed.onset_lag_ms),
            // A long tail: one cut short by the next speaker reads short.
            release_tail_ms: ranked(&mut tails, 4, 5).unwrap_or(assumed.release_tail_ms),
        }),
        settled_ratio,
    }
}

/// The sample `numerator / denominator` of the way up, once there are
/// enough to trust.
fn ranked(samples: &mut [u64], numerator: usize, denominator: usize) -> Option<u64> {
    samples.sort_unstable();
    (samples.len() >= ENOUGH_SAMPLES)
        .then(|| samples[(samples.len() * numerator / denominator).min(samples.len() - 1)])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user says something for four seconds every ten.
    fn turns(count: u64) -> Vec<Interval> {
        (0..count)
            .map(|turn| Interval::new(turn * 10_000, turn * 10_000 + 4_000))
            .collect()
    }

    /// A tile that comes on `lag` after each turn starts and stays `tail`
    /// after it ends.
    fn tile(turns: &[Interval], lag: u64, tail: u64) -> Vec<Interval> {
        turns
            .iter()
            .map(|turn| Interval::new(turn.start_ms() + lag, turn.end_ms() + tail))
            .collect()
    }

    #[test]
    fn a_call_that_has_shown_too_little_runs_on_the_assumed_timing() {
        let spoken = turns(4);
        for floor in [Vec::new(), tile(&spoken, 700, 1_300)] {
            let calibration = calibrate(&floor, &spoken);
            assert_eq!(calibration, Calibration::Unproven);
            assert_eq!(calibration.timing(), Some(Timing::default()));
        }
        assert_eq!(
            Timing::default(),
            Timing {
                onset_lag_ms: 500,
                release_tail_ms: 1_500
            }
        );
    }

    #[test]
    fn a_tile_that_follows_the_microphone_is_healthy_and_gives_its_timing() {
        let spoken = turns(6);
        let calibration = calibrate(&tile(&spoken, 700, 1_300), &spoken);
        let timing = Timing {
            onset_lag_ms: 700,
            release_tail_ms: 1_300,
        };
        assert_eq!(calibration, Calibration::Healthy(timing));
        assert_eq!(calibration.timing(), Some(timing));
    }

    #[test]
    fn odd_turns_do_not_move_the_timing() {
        let spoken = turns(7);
        let mut floor = tile(&spoken, 600, 1_400);
        // One turn begun over someone else lit late, and one was cut off by
        // the next speaker as soon as it ended.
        floor[2] = Interval::new(spoken[2].start_ms() + 1_900, spoken[2].end_ms() + 1_400);
        floor[4] = Interval::new(spoken[4].start_ms() + 600, spoken[4].end_ms() + 100);
        assert_eq!(
            calibrate(&floor, &spoken),
            Calibration::Healthy(Timing {
                onset_lag_ms: 600,
                release_tail_ms: 1_400
            })
        );
    }

    #[test]
    fn a_delay_seen_too_few_times_stays_assumed() {
        // The user is still talking each time the mark goes, so no tail
        // can be measured; the lag can.
        let spoken = turns(6);
        let floor = spoken
            .iter()
            .map(|turn| Interval::new(turn.start_ms() + 800, turn.end_ms() - 1_000))
            .collect::<Vec<_>>();
        assert_eq!(
            calibrate(&floor, &spoken),
            Calibration::Healthy(Timing {
                onset_lag_ms: 800,
                release_tail_ms: Timing::default().release_tail_ms
            })
        );
    }

    #[test]
    fn a_tile_that_lights_while_the_microphone_is_silent_is_unhealthy() {
        let spoken = turns(6);
        // Someone else's tile: lit in the user's silences.
        let floor = spoken
            .iter()
            .map(|turn| Interval::new(turn.end_ms() + 2_500, turn.end_ms() + 5_000))
            .collect::<Vec<_>>();
        let calibration = calibrate(&floor, &spoken);
        assert_eq!(calibration, Calibration::Unhealthy);
        assert_eq!(calibration.timing(), None);
        // One stray light in six is still healthy; two are not.
        let mut mostly = tile(&spoken, 700, 1_300);
        mostly[0] = floor[0];
        assert!(matches!(
            calibrate(&mostly, &spoken),
            Calibration::Healthy(_)
        ));
        mostly[1] = floor[1];
        assert_eq!(calibrate(&mostly, &spoken), Calibration::Unhealthy);
    }

    #[test]
    fn an_empty_local_tile_stays_unproven_when_the_user_is_muted() {
        for count in [0, 7, 8, 40] {
            let calibration = calibrate(&[], &turns(count));
            assert_eq!(calibration, Calibration::Unproven, "count={count}");
            assert_eq!(calibration.timing(), Some(Timing::default()));
        }
        // Short remarks may never take the floor, so they prove nothing.
        let remarks = (0..20)
            .map(|turn| Interval::new(turn * 5_000, turn * 5_000 + 900))
            .collect::<Vec<_>>();
        assert_eq!(calibrate(&[], &remarks), Calibration::Unproven);
        // Once a tile actually lights during user silence and never for the
        // user's own turns, it is judged unhealthy.
        let silent_turn = [Interval::new(6_500, 8_500)];
        assert_eq!(calibrate(&silent_turn, &turns(8)), Calibration::Unhealthy);
        let silent_flickers = flickers(&[6_500, 16_500, 26_500, 36_500, 46_500], 500);
        assert_eq!(
            calibrate(&silent_flickers, &turns(3)),
            Calibration::Unhealthy
        );
    }

    /// The call app lights the user's tile for `length` ms at `at` with
    /// nothing transcribed: a breath, a laugh, a noise.
    fn flickers(at: &[u64], length: u64) -> Vec<Interval> {
        at.iter()
            .map(|start| Interval::new(*start, start + length))
            .collect()
    }

    /// The user talks for `length` ms every `every` ms from `from`.
    fn long_turns(from: u64, count: u64, every: u64, length: u64) -> Vec<Interval> {
        (0..count)
            .map(|turn| Interval::new(from + turn * every, from + turn * every + length))
            .collect()
    }

    fn by_start(mut floor: Vec<Interval>) -> Vec<Interval> {
        floor.sort_by_key(|lit| lit.start_ms());
        floor
    }

    #[test]
    fn flickers_the_microphone_never_heard_prove_nothing() {
        // Four half-second to one-second flickers and one real turn: too
        // little to judge, so naming keeps the assumed timing.
        let spoken = long_turns(30_000, 1, 10_000, 4_000);
        let mut floor = flickers(&[2_000, 8_000, 14_000, 20_000], 500);
        floor.extend(flickers(&[24_000], 1_000));
        floor.extend(tile(&spoken, 700, 1_300));
        let floor = by_start(floor);
        assert_eq!(calibrate(&floor, &spoken), Calibration::Unproven);
        // Once five real turns line up, the flickers do not hold it back.
        let spoken = long_turns(30_000, 5, 10_000, 4_000);
        let mut floor = flickers(&[2_000, 8_000, 14_000, 20_000], 500);
        floor.extend(flickers(&[24_000, 75_000, 95_000], 1_000));
        floor.extend(tile(&spoken, 700, 1_300));
        assert_eq!(
            calibrate(&by_start(floor), &spoken),
            Calibration::Healthy(Timing {
                onset_lag_ms: 700,
                release_tail_ms: 1_300
            })
        );
    }

    #[test]
    fn early_noises_do_not_outweigh_long_turns_the_tile_followed() {
        // Four untranscribed noises of one to three seconds, about eight
        // seconds in all, then four turns of twenty-five seconds.
        let mut floor = flickers(&[1_000], 1_000);
        floor.extend(flickers(&[6_000, 12_000], 2_000));
        floor.extend(flickers(&[20_000], 3_000));
        let spoken = long_turns(45_000, 4, 40_000, 25_000);
        floor.extend(tile(&spoken, 600, 1_400));
        let calibration = calibrate(&by_start(floor), &spoken);
        assert_eq!(
            calibration,
            Calibration::Healthy(Timing {
                onset_lag_ms: 600,
                release_tail_ms: 1_400
            })
        );
    }

    #[test]
    fn someone_elses_tile_is_unhealthy_however_long_the_user_talks() {
        // The tile lights for the other person's long turns, in the user's
        // silences, with one stretch that happens to touch the user's
        // speech.
        let spoken = long_turns(0, 6, 30_000, 8_000);
        let mut floor = spoken
            .iter()
            .map(|turn| Interval::new(turn.end_ms() + 4_000, turn.end_ms() + 20_000))
            .collect::<Vec<_>>();
        floor.push(Interval::new(
            spoken[5].start_ms() + 500,
            spoken[5].start_ms() + 3_000,
        ));
        let calibration = calibrate(&by_start(floor), &spoken);
        assert_eq!(calibration, Calibration::Unhealthy);
        assert_eq!(calibration.timing(), None);
        // Flickering through the silences while the user talks at length
        // is a tile that never lit for the user.
        let floor = spoken
            .iter()
            .map(|turn| Interval::new(turn.end_ms() + 5_000, turn.end_ms() + 5_500))
            .collect::<Vec<_>>();
        assert_eq!(
            calibrate(&floor, &long_turns(0, 8, 30_000, 8_000)),
            Calibration::Unhealthy
        );
    }

    #[test]
    fn a_tile_lit_mostly_for_one_turn_is_not_yet_proven() {
        // One long monologue followed, four noises of two seconds not: the
        // time adds up, but one turn is too few to believe.
        let spoken = long_turns(10_000, 1, 1, 120_000);
        let mut floor = tile(&spoken, 600, 1_400);
        floor.extend(flickers(&[140_000, 150_000, 160_000, 170_000], 2_000));
        assert_eq!(calibrate(&floor, &spoken), Calibration::Unproven);
    }

    #[test]
    fn settled_horizon_holds_in_flight_local_turns_without_masking_settled_wrong_tiles() {
        // Five short 2 s healthy turns (10 s explained), followed by an 8 s in-flight
        // local turn (60_500..68_500) whose microphone chunk has not flushed yet.
        // Without settled_ms: 10_000 / 18_000 = 55.6% < 80% -> Unhealthy!
        // With settled_ms = 68_500 - LIVE_SETTLE_HORIZON_MS: stays Healthy!
        let spoken = long_turns(0, 5, 10_000, 2_000);
        let mut floor = tile(&spoken, 500, 0);
        floor.push(Interval::new(60_500, 68_500));

        assert_eq!(calibrate(&floor, &spoken), Calibration::Unhealthy);
        let settled = calibrate_settled(
            &floor,
            &spoken,
            Some(68_500_u64.saturating_sub(LIVE_SETTLE_HORIZON_MS)),
        );
        assert!(matches!(settled.calibration, Calibration::Healthy(_)));

        // Once the horizon advances past the unexplained turn (now = 85_000 -> cutoff 73_000),
        // a genuinely unexplained turn does count and trips Unhealthy.
        let expired = calibrate_settled(
            &floor,
            &spoken,
            Some(85_000_u64.saturating_sub(LIVE_SETTLE_HORIZON_MS)),
        );
        assert_eq!(expired.calibration, Calibration::Unhealthy);
    }
}
