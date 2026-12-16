use super::*;

const RATE: u32 = 16_000;
/// 32 ms, the period a cold USB speakerphone opened with (#4095).
const FRAMES: usize = 512;
/// How far a correct stamp's end lags the callback that delivers it.
const LATENCY: Duration = Duration::from_millis(10);
/// The step a dictation timeline still counts as continuous.
const TOLERANCE: Duration = Duration::from_millis(50);

fn period() -> Duration {
    duration_for_frames(FRAMES, RATE)
}

fn base() -> CaptureInstant {
    CaptureInstant::from_nanos(10_000_000_000)
}

fn at(instant: CaptureInstant, offset: Duration) -> CaptureInstant {
    instant.checked_add(offset).expect("capture time")
}

fn before(instant: CaptureInstant, offset: Duration) -> CaptureInstant {
    instant.checked_sub(offset).expect("capture time")
}

/// A stream fed one packet per callback, tracking the step a dictation
/// timeline would see between packets.
struct Stream {
    clock: StreamClock,
    last: Option<CaptureInstant>,
}

impl Stream {
    fn new() -> Self {
        Self {
            clock: StreamClock::default(),
            last: None,
        }
    }

    /// Delivers a packet stamped to end at `reported_through` at `now`, and
    /// returns the step from the previous end and whether an offset was taken.
    fn deliver(
        &mut self,
        reported_through: CaptureInstant,
        now: CaptureInstant,
    ) -> (Duration, Option<Skew>) {
        let (through, skew) =
            self.clock
                .captured_through_at(before(reported_through, period()), FRAMES, RATE, now);
        let step = self
            .last
            .map(|last| before(through, period()).duration_since(last))
            .unwrap_or_default();
        self.last = Some(through);
        (step, skew)
    }

    /// Like [`Self::deliver`], and checks the end stays within two periods of
    /// the callback's clock, where press and release times come from.
    fn deliver_on_clock(
        &mut self,
        reported_through: CaptureInstant,
        now: CaptureInstant,
    ) -> Duration {
        let (step, _) = self.deliver(reported_through, now);
        let through = self.last.expect("delivered");
        assert!(
            now.duration_since(through) <= period() * 2
                && through.duration_since(now) <= MOVED_LEAD,
            "timeline end strayed from the clock"
        );
        step
    }
}

#[test]
fn stale_stamps_that_jump_to_correct_ones_stay_on_the_clock() {
    let stale = Duration::from_millis(2_116);
    let mut stream = Stream::new();
    let mut offsets = 0;
    for index in 1..=50 {
        let now = at(base(), period() * index);
        let (step, skew) = stream.deliver(before(now, stale), now);
        offsets += usize::from(skew.is_some());
        assert!(step <= TOLERANCE, "stale packet {index} stepped {step:?}");
    }
    assert_eq!(offsets, 1, "one offset covers a steady stale stream");
    // The stamps jump to correct ones; no gap appears, and the timeline stays
    // within two periods of the clock.
    for index in 51..=100 {
        let now = at(base(), period() * index);
        let step = stream.deliver_on_clock(before(now, LATENCY), now);
        assert!(step <= TOLERANCE, "packet {index} stepped {step:?}");
    }
    assert_eq!(
        stream.last,
        Some(before(at(base(), period() * 100), LATENCY))
    );
}

#[test]
fn stamps_that_jump_into_the_future_stay_on_the_clock() {
    let mut stream = Stream::new();
    for index in 1..=10 {
        let now = at(base(), period() * index);
        assert!(stream.deliver_on_clock(before(now, LATENCY), now) <= TOLERANCE);
    }
    let ahead = Duration::from_millis(855);
    for index in 11..=40 {
        let now = at(base(), period() * index);
        let step = stream.deliver_on_clock(at(now, ahead), now);
        assert!(step <= TOLERANCE, "packet {index} stepped {step:?}");
    }
}

#[test]
fn a_stream_that_stays_stale_keeps_its_spacing_through_callback_jitter() {
    let stale = Duration::from_millis(900);
    let mut stream = Stream::new();
    // Callbacks run up to 60 ms late, the first one the latest.
    let jitter = [60, 0, 35, 10, 60, 5, 45, 0, 20, 55];
    for index in 1..=200_u32 {
        let captured_through = at(base(), period() * index);
        let late = Duration::from_millis(jitter[(index as usize - 1) % jitter.len()]);
        let now = at(captured_through, LATENCY + late);
        let (step, skew) = stream.deliver(before(captured_through, stale), now);
        assert!(
            index == 1 || skew.is_none(),
            "packet {index} took a new offset"
        );
        assert!(step <= TOLERANCE, "packet {index} stepped {step:?}");
    }
}

#[test]
fn a_late_burst_on_an_off_stream_keeps_its_spacing() {
    let ahead = Duration::from_millis(855);
    let mut stream = Stream::new();
    let mut captured_through = base();
    for index in 1..=10 {
        captured_through = at(base(), period() * index);
        stream.deliver(at(captured_through, ahead), at(captured_through, LATENCY));
    }
    // A 300 ms scheduling stall with nothing lost: ten queued packets arrive
    // together with their own, contiguous stamps.
    let burst = at(captured_through, Duration::from_millis(300) + period() * 10);
    for index in 1..=10 {
        let (step, skew) = stream.deliver(at(at(captured_through, period() * index), ahead), burst);
        assert_eq!(skew, None, "burst packet {index} took a new offset");
        assert!(step <= TOLERANCE, "burst packet {index} stepped {step:?}");
    }
}

#[test]
fn a_real_stall_still_shows_as_a_gap() {
    let mut stream = Stream::new();
    for index in 1..=10 {
        let now = at(base(), period() * index);
        stream.deliver(before(now, LATENCY), now);
    }
    // Callbacks stop for 900 ms, and the audio of that time is gone.
    let stall = Duration::from_millis(900);
    let now = at(base(), period() * 11 + stall);
    let (step, skew) = stream.deliver(before(now, LATENCY), now);
    assert_eq!(skew, None);
    assert_eq!(step, stall);
}

#[test]
fn a_real_gap_inside_a_burst_after_a_stall_still_shows() {
    let mut stream = Stream::new();
    let mut captured_through = base();
    for index in 1..=10 {
        let now = at(base(), period() * index);
        captured_through = before(now, LATENCY);
        stream.deliver(captured_through, now);
    }
    // A one-second stall, then five packets queued during it arrive together.
    // The third one's audio starts 600 ms after the second's ends.
    let burst = at(base(), period() * 10 + Duration::from_secs(1));
    let skip = Duration::from_millis(600);
    let mut steps = Vec::new();
    for index in 0..5 {
        if index == 2 {
            captured_through = at(captured_through, skip);
        }
        captured_through = at(captured_through, period());
        let (step, skew) = stream.deliver(captured_through, burst);
        assert_eq!(skew, None);
        steps.push(step);
    }
    assert_eq!(steps[2], skip);
}

#[test]
fn audio_a_late_callback_delivers_keeps_its_stamps() {
    let mut stream = Stream::new();
    let mut captured_through = base();
    for index in 1..=10 {
        let now = at(base(), period() * index);
        captured_through = before(now, LATENCY);
        stream.deliver(captured_through, now);
    }
    // A 700 ms stall with nothing lost: the queued packets arrive together
    // with their own, contiguous stamps.
    let burst = at(base(), period() * 10 + Duration::from_millis(700));
    for _ in 0..20 {
        captured_through = at(captured_through, period());
        let (step, skew) = stream.deliver(captured_through, burst);
        assert_eq!(skew, None);
        assert_eq!(step, Duration::ZERO);
        assert_eq!(stream.last, Some(captured_through));
    }
}

#[test]
fn offset_lines_are_coalesced_per_burst() {
    let reports = Reports::new();
    let second = 1_000_000_000_u64;
    assert_eq!(reports.take_due(second), None, "nothing pending");

    reports.record(Skew::Stale(Duration::from_millis(2_116)));
    assert_eq!(reports.take_due(second), Some((1, 0, 2_116)));

    // A device taking offsets every packet writes nothing more inside the
    // window, and its counts stay pending for the next line.
    for _ in 0..300 {
        reports.record(Skew::Future(Duration::from_millis(855)));
    }
    let interval = u64::try_from(crate::audio::overloads::LOG_INTERVAL.as_nanos()).unwrap();
    assert_eq!(reports.take_due(second + interval / 2), None);
    assert_eq!(reports.take_due(second + interval), Some((0, 300, 855)));
    assert_eq!(
        reports.take_due(second + interval * 3),
        None,
        "nothing pending"
    );
}
