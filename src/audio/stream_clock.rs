//! Keeps a macOS microphone stream's capture timeline on the real clock when
//! the time CoreAudio stamps on its audio is impossible.
//!
//! A cold USB device can stamp its first packets with stale times, then jump
//! forward to correct ones once it settles, while its callbacks arrive on
//! schedule (#4095: an 850 ms "gap" on a stream that never paused, and a 2.1 s
//! one on a stream that had run for only 1.7 s). Read at face value, that jump
//! fails the capture as an interruption although no audio went missing.
//!
//! Press and release times come from the real clock, so the timeline has to
//! stay on it too. Input audio ends just before the callback that delivers
//! it, so a stamp is "off" when it is:
//! - stale: it lags its callback by more than [`MAX_LAG`] before the stream
//!   has stamped any packet on time, or
//! - in the future: it lands later than its own callback, at any point.
//!
//! An off stamp is moved by one offset that puts its packet at its callback's
//! time, and later off stamps keep that offset, so the stamps' own spacing
//! (and the audio a late callback delivers) is kept. A new offset is taken
//! only when the stamps themselves jump. A stamp on time is trusted as it was
//! before, so a real gap still shows.
//!
//! The stream's own thread calls this, so it only reads the clock and moves
//! atomics; the audio owner writes the line about it.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::instant::{CaptureInstant, duration_for_frames};
use super::overloads::report_due;

/// How far a cold stream's stamp may lag its callback before it counts as
/// stale. It matches the longest gap the dictation timeline fills with
/// silence, so a stale stamp whose later correction would fail a capture is
/// always caught, and a smaller one keeps its stamp and is padded, as before.
const MAX_LAG: Duration = Duration::from_millis(500);
/// How far past its callback a stamp may land before it is in the future;
/// covers rounding between the two clocks.
const FUTURE_SLACK: Duration = Duration::from_millis(20);
/// How far past its callback a moved stamp may land before the offset is
/// taken again. A moved packet sits at its callback's time, so a later one
/// whose callback ran on time leads by the first one's lateness.
const MOVED_LEAD: Duration = Duration::from_millis(100);
/// A step between two stamps beyond this is the stamps jumping, not
/// rounding; it matches the step a dictation timeline counts as a gap.
const STAMP_STEP_TOLERANCE: Duration = Duration::from_millis(50);

#[derive(Default)]
pub(super) struct StreamClock {
    /// The end of the last packet on the timeline.
    last: Option<CaptureInstant>,
    /// The end the stream stamped on the last packet.
    last_reported: Option<CaptureInstant>,
    /// Nanoseconds added to off stamps; `None` while stamps are trusted.
    offset: Option<i128>,
    /// Whether a packet has been stamped on time; until then, stale stamps
    /// count as off.
    on_time: bool,
    /// Whether the timeline may lead the stamps after leaving an offset, so a
    /// trusted stamp landing behind it waits for it.
    catching_up: bool,
}

/// Why a stream's offset was taken.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Skew {
    Stale(Duration),
    Future(Duration),
}

impl StreamClock {
    /// The end of a packet on the capture timeline, given the time the stream
    /// reported for its first frame.
    pub(super) fn captured_through(
        &mut self,
        reported_at: CaptureInstant,
        frames: usize,
        sample_rate: u32,
    ) -> CaptureInstant {
        let (through, skew) =
            self.captured_through_at(reported_at, frames, sample_rate, CaptureInstant::now());
        if let Some(skew) = skew {
            REPORTS.record(skew);
        }
        through
    }

    /// The timeline end, and why a new offset was taken for this packet.
    fn captured_through_at(
        &mut self,
        reported_at: CaptureInstant,
        frames: usize,
        sample_rate: u32,
        now: CaptureInstant,
    ) -> (CaptureInstant, Option<Skew>) {
        let duration = duration_for_frames(frames, sample_rate);
        let reported = reported_at.checked_add(duration).unwrap_or(reported_at);
        if frames == 0 {
            return (self.last.unwrap_or(reported), None);
        }
        let lag = now.duration_since(reported);
        let lead = reported.duration_since(now);
        let off = if lead > FUTURE_SLACK {
            Some(Skew::Future(lead))
        } else if !self.on_time && lag > MAX_LAG {
            Some(Skew::Stale(lag))
        } else {
            None
        };
        let mut taken = None;
        let mut through = match off {
            None => {
                self.on_time = true;
                if self.offset.take().is_some() {
                    self.catching_up = true;
                }
                reported
            }
            Some(skew) => {
                let jumped = self.last_reported.is_none_or(|previous| {
                    reported_at.duration_since(previous) > STAMP_STEP_TOLERANCE
                        || previous.duration_since(reported_at) > STAMP_STEP_TOLERANCE
                });
                let moved = self.offset.map(|offset| shift(reported, offset));
                match moved {
                    Some(moved) if !jumped && moved.duration_since(now) <= MOVED_LEAD => moved,
                    _ => {
                        self.offset = Some(nanos(now) - nanos(reported));
                        taken = Some(skew);
                        now
                    }
                }
            }
        };
        if self.offset.is_some() || self.catching_up {
            // The timeline never steps back: a stamp landing behind a moved
            // packet overlaps it until it catches up.
            if let Some(last) = self.last {
                if through < last {
                    through = last;
                } else if self.offset.is_none() {
                    self.catching_up = false;
                }
            }
        }
        self.last_reported = Some(reported);
        self.last = Some(through);
        (through, taken)
    }
}

fn nanos(instant: CaptureInstant) -> i128 {
    i128::from(instant.as_nanos())
}

fn shift(instant: CaptureInstant, offset: i128) -> CaptureInstant {
    let shifted = (nanos(instant) + offset).clamp(0, i128::from(u64::MAX));
    CaptureInstant::from_nanos(shifted as u64)
}

/// The offsets taken since the last line, kept for the audio owner.
struct Reports {
    stale: AtomicU64,
    future: AtomicU64,
    /// The furthest any of them was off, in milliseconds.
    largest_ms: AtomicU64,
    /// When the last line was written, in nanoseconds on [`CLOCK`]; zero
    /// means never.
    reported_at: AtomicU64,
}

static REPORTS: Reports = Reports::new();
/// The base line times are kept against, read only off the stream's thread.
static CLOCK: OnceLock<Instant> = OnceLock::new();

impl Reports {
    const fn new() -> Self {
        Self {
            stale: AtomicU64::new(0),
            future: AtomicU64::new(0),
            largest_ms: AtomicU64::new(0),
            reported_at: AtomicU64::new(0),
        }
    }

    /// Records an offset from the thread that runs the stream: atomics only.
    fn record(&self, skew: Skew) {
        let (counter, by) = match skew {
            Skew::Stale(by) => (&self.stale, by),
            Skew::Future(by) => (&self.future, by),
        };
        counter.fetch_add(1, Ordering::Relaxed);
        self.largest_ms
            .fetch_max(by.as_millis() as u64, Ordering::Relaxed);
    }

    /// The counts to write at `now_nanos`, if any are pending and a line is
    /// due: the first at once, and later ones at most every
    /// [`super::overloads::LOG_INTERVAL`]. Counts held back stay pending.
    fn take_due(&self, now_nanos: u64) -> Option<(u64, u64, u64)> {
        if self.stale.load(Ordering::Relaxed) == 0 && self.future.load(Ordering::Relaxed) == 0 {
            return None;
        }
        let reported_at = self.reported_at.load(Ordering::Relaxed);
        let since =
            (reported_at != 0).then(|| Duration::from_nanos(now_nanos.saturating_sub(reported_at)));
        if !report_due(since) {
            return None;
        }
        self.reported_at
            .compare_exchange(
                reported_at,
                now_nanos.max(1),
                Ordering::AcqRel,
                Ordering::Relaxed,
            )
            .ok()?;
        Some((
            self.stale.swap(0, Ordering::AcqRel),
            self.future.swap(0, Ordering::AcqRel),
            self.largest_ms.swap(0, Ordering::AcqRel),
        ))
    }
}

/// Writes at most one line per burst about the offsets taken since the last
/// one, from a thread that may block.
pub(super) fn report() {
    let base = *CLOCK.get_or_init(Instant::now);
    let now = u64::try_from(base.elapsed().as_nanos()).unwrap_or(u64::MAX);
    if let Some((stale, future, largest_ms)) = REPORTS.take_due(now) {
        tracing::warn!(
            stale,
            future,
            largest_ms,
            "microphone capture times were off the clock; moved the audio onto it"
        );
    }
}

#[cfg(test)]
mod tests;
