use std::ops::Add;
#[cfg(target_os = "macos")]
use std::sync::OnceLock;
use std::time::Duration;
#[cfg(target_os = "windows")]
use std::time::Instant;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CaptureInstant(u64);

impl CaptureInstant {
    pub const ZERO: Self = Self(0);
    /// The saturated value an unusable driver report becomes, never a time.
    #[cfg(any(target_os = "windows", test))]
    pub const MAX: Self = Self(u64::MAX);

    pub const fn from_nanos(nanos: u64) -> Self {
        Self(nanos)
    }

    pub const fn as_nanos(self) -> u64 {
        self.0
    }

    #[cfg(target_os = "macos")]
    pub fn now() -> Self {
        unsafe extern "C" {
            fn mach_absolute_time() -> u64;
        }
        Self::from_mach_ticks(unsafe { mach_absolute_time() })
    }

    /// The monotonic clock. Linux's microphone streams count from when they
    /// opened, so the capture timeline anchors them to this.
    #[cfg(target_os = "linux")]
    pub fn now() -> Self {
        let mut now = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `now` is a valid timespec to fill.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
        Self(now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64)
    }

    /// The monotonic clock, counted from its first read (one second in, so
    /// it is never [`Self::ZERO`]). Windows' microphone streams keep their
    /// own clock, so the capture timeline anchors them to this.
    #[cfg(target_os = "windows")]
    pub fn now() -> Self {
        static ANCHOR: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
        let since = u64::try_from(ANCHOR.elapsed().as_nanos()).unwrap_or(u64::MAX);
        Self(since.saturating_add(1_000_000_000))
    }

    #[cfg(target_os = "macos")]
    pub fn from_mach_ticks(ticks: u64) -> Self {
        let Some((numerator, denominator)) = mach_timebase() else {
            return Self::ZERO;
        };
        Self(scale_mach_ticks(ticks, numerator, denominator))
    }

    pub fn from_stream(instant: cpal::StreamInstant) -> Self {
        Self(u64::try_from(instant.as_nanos()).unwrap_or(u64::MAX))
    }

    pub fn checked_add(self, duration: Duration) -> Option<Self> {
        let nanos = u64::try_from(duration.as_nanos()).ok()?;
        self.0.checked_add(nanos).map(Self)
    }

    pub fn checked_sub(self, duration: Duration) -> Option<Self> {
        let nanos = u64::try_from(duration.as_nanos()).ok()?;
        self.0.checked_sub(nanos).map(Self)
    }

    pub fn checked_duration_since(self, earlier: Self) -> Option<Duration> {
        self.0.checked_sub(earlier.0).map(Duration::from_nanos)
    }

    pub fn duration_since(self, earlier: Self) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(earlier.0))
    }

    pub fn sub_frames(self, frames: usize, sample_rate: u32) -> Self {
        self.checked_sub(duration_for_frames(frames, sample_rate))
            .unwrap_or(self)
    }
}

pub fn duration_for_frames(frames: usize, sample_rate: u32) -> Duration {
    let nanos = frames as u128 * 1_000_000_000 / u128::from(sample_rate);
    Duration::from_nanos(nanos as u64)
}

/// How far the audio fallback may lead the process clock. Audio delivered in
/// a burst briefly leads wall time; beyond this the timeline follows the clock,
/// so a long-lived stream cannot drift ahead and trim a release.
#[cfg(any(target_os = "windows", test))]
const FALLBACK_LEAD: Duration = Duration::from_millis(100);

/// Turns the capture time a driver reports for each packet into the timeline a
/// dictation hold is measured on. A driver that reports a usable, advancing
/// time keeps it untouched, including the jump a real stall shows. A driver
/// that stamps every packet with one unusable value (the saturated
/// `u64::MAX` a WASAPI QPC read of `0x8000_0000_0000_0000` becomes, #3228)
/// briefly falls back to the audio delivered plus the process clock. A later
/// report that overtakes the fallback restores the driver's own timing, so a
/// single glitch never latches the fallback.
#[cfg(any(target_os = "windows", test))]
#[derive(Default)]
pub(crate) struct CaptureClock {
    last: Option<CaptureInstant>,
    /// One non-advancing report is held for a packet before it is believed:
    /// a transient glitch recovers on the next report, a frozen clock does
    /// not.
    suspect: bool,
    fallback: Option<AudioFallback>,
}

#[cfg(any(target_os = "windows", test))]
struct AudioFallback {
    anchor_through: CaptureInstant,
    anchor_wall: CaptureInstant,
    frames: usize,
}

#[cfg(any(target_os = "windows", test))]
impl CaptureClock {
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn captured_through(
        &mut self,
        reported_at: CaptureInstant,
        frames: usize,
        sample_rate: u32,
    ) -> CaptureInstant {
        self.captured_through_with(reported_at, frames, sample_rate, CaptureInstant::now)
    }

    /// A zero-frame callback carries no audio and cannot move either clock;
    /// ignoring it keeps one empty callback from looking like a frozen driver.
    fn captured_through_with(
        &mut self,
        reported_at: CaptureInstant,
        frames: usize,
        sample_rate: u32,
        now: impl FnOnce() -> CaptureInstant,
    ) -> CaptureInstant {
        if frames == 0 {
            return self.last.unwrap_or_else(now);
        }
        let duration = duration_for_frames(frames, sample_rate);
        let reported = reported_at
            .checked_add(duration)
            .unwrap_or(CaptureInstant::MAX);
        if let Some(mut fallback) = self.fallback.take() {
            // A driver report that has overtaken the synthetic timeline is
            // usable again; its timing, including a real stall, wins.
            if reported != CaptureInstant::MAX && self.last.is_some_and(|last| reported > last) {
                self.last = Some(reported);
                self.suspect = false;
                return reported;
            }
            let now = now();
            fallback.frames = fallback.frames.saturating_add(frames);
            let audio_total = duration_for_frames(fallback.frames, sample_rate);
            let wall_total = now.duration_since(fallback.anchor_wall);
            // Audio keeps each packet's spacing through a queued burst, a
            // genuine stall catches the timeline up to wall time, and the
            // lead over wall time stays bounded.
            let advance = audio_total.clamp(wall_total, wall_total + FALLBACK_LEAD);
            let through = fallback
                .anchor_through
                .checked_add(advance)
                .unwrap_or(CaptureInstant::MAX);
            let through = self.last.map_or(through, |last| last.max(through));
            self.fallback = Some(fallback);
            self.last = Some(through);
            return through;
        }
        match self.last {
            Some(last) if reported != CaptureInstant::MAX && reported > last => {
                self.last = Some(reported);
                self.suspect = false;
                return reported;
            }
            Some(last) if !self.suspect => {
                // Hold the timeline for one packet: the next advancing report
                // proves this was a glitch, and a repeated one is a freeze.
                self.suspect = true;
                return last;
            }
            None if reported != CaptureInstant::MAX => {
                self.last = Some(reported);
                return reported;
            }
            _ => {}
        }
        self.suspect = false;
        let now = now();
        let anchor_through = self.last.unwrap_or(now);
        let audio_total = duration_for_frames(frames, sample_rate);
        let through = anchor_through
            .checked_add(audio_total.min(FALLBACK_LEAD))
            .unwrap_or(CaptureInstant::MAX);
        self.fallback = Some(AudioFallback {
            anchor_through,
            anchor_wall: now,
            frames,
        });
        self.last = Some(through);
        through
    }

    #[cfg(test)]
    fn captured_through_at(
        &mut self,
        reported_at: CaptureInstant,
        frames: usize,
        sample_rate: u32,
        now: CaptureInstant,
    ) -> CaptureInstant {
        self.captured_through_with(reported_at, frames, sample_rate, || now)
    }
}

#[cfg(target_os = "macos")]
pub(super) fn scale_mach_ticks(ticks: u64, numerator: u32, denominator: u32) -> u64 {
    let nanos = u128::from(ticks) * u128::from(numerator) / u128::from(denominator);
    u64::try_from(nanos).unwrap_or(u64::MAX)
}

#[cfg(target_os = "macos")]
fn mach_timebase() -> Option<(u32, u32)> {
    #[repr(C)]
    struct MachTimebaseInfo {
        numer: u32,
        denom: u32,
    }

    unsafe extern "C" {
        fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
    }

    static TIMEBASE: OnceLock<Option<(u32, u32)>> = OnceLock::new();
    *TIMEBASE.get_or_init(|| {
        let mut info = MachTimebaseInfo { numer: 0, denom: 0 };
        let status = unsafe { mach_timebase_info(&mut info) };
        (status == 0 && info.denom != 0).then_some((info.numer, info.denom))
    })
}

impl Add<Duration> for CaptureInstant {
    type Output = Self;

    fn add(self, duration: Duration) -> Self::Output {
        self.checked_add(duration)
            .expect("capture instant overflowed")
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    const RATE: u32 = 48_000;
    /// 20 ms, a common WASAPI packet.
    const FRAMES: usize = 960;

    fn period() -> Duration {
        duration_for_frames(FRAMES, RATE)
    }

    fn anchor() -> CaptureInstant {
        CaptureInstant::from_nanos(1_000_000_000)
    }

    fn later(instant: CaptureInstant, duration: Duration) -> CaptureInstant {
        instant.checked_add(duration).expect("capture time")
    }

    /// The Windows QPC read a virtual microphone driver returns
    /// (0x8000_0000_0000_0000) saturates to this sentinel.
    fn frozen() -> CaptureInstant {
        CaptureInstant::from_nanos(u64::MAX)
    }

    #[test]
    fn a_saturated_windows_qpc_read_is_not_a_capture_time() {
        // cpal 0.18 turns the raw 0x8000_0000_0000_0000 QPC into these
        // seconds/nanoseconds; the capture conversion must not leak it in.
        let qpc = cpal::StreamInstant::new(922_337_203_685, 477_580_800);
        assert_eq!(
            CaptureInstant::from_stream(qpc),
            CaptureInstant::from_nanos(u64::MAX)
        );
    }

    #[test]
    fn a_frozen_driver_clock_advances_by_delivered_audio() {
        let mut clock = CaptureClock::default();
        let mut now = anchor();
        let first = clock.captured_through_with(frozen(), FRAMES, RATE, || now);
        assert!(
            first > anchor() && first < CaptureInstant::MAX,
            "the saturated report must not leak in"
        );
        let mut previous = first;
        for _ in 0..399 {
            now = later(now, period());
            let next = clock.captured_through_with(frozen(), FRAMES, RATE, || now);
            assert_eq!(
                next.duration_since(previous),
                period(),
                "each packet must move the timeline by its audio"
            );
            previous = next;
        }
        assert_eq!(previous.duration_since(first), period() * 399);
    }

    #[test]
    fn a_frozen_driver_clock_still_passes_the_dictation_hold_threshold() {
        let mut clock = CaptureClock::default();
        let mut now = anchor();
        let first = clock.captured_through_with(frozen(), FRAMES, RATE, || now);
        let mut through = first;
        for _ in 0..399 {
            now = later(now, period());
            through = clock.captured_through_with(frozen(), FRAMES, RATE, || now);
        }
        assert!(
            through.duration_since(first) >= crate::dictation::MINIMUM_HOLD_DURATION,
            "an 8 s hold must not measure as a tap"
        );
    }

    /// The end-to-end Windows failure: a frozen driver made an 8 s hold look
    /// like a 0 ms tap, so `finish_with_tail` discarded it. Through the
    /// fallback, the same hold becomes a transcribable capture.
    #[test]
    fn a_frozen_driver_clock_turns_a_discarded_hold_into_a_transcribe() {
        // The saturated QPC sentinel and a driver stuck on device position
        // zero are both unusable clocks.
        for reported in [frozen(), CaptureInstant::ZERO] {
            let mut clock = CaptureClock::default();
            let mut capture = crate::dictation::DictationCapture::new(RATE);
            let audio = vec![0.01_f32; FRAMES];
            let mut now = anchor();
            let first = clock.captured_through_with(reported, FRAMES, RATE, || now);
            capture.start_hotkey_at(first, Duration::ZERO);
            let mut through = first;
            for _ in 0..400 {
                now = later(now, period());
                through = clock.captured_through_with(reported, FRAMES, RATE, || now);
                capture.ingest_with_pending(&audio, through, None);
            }
            assert!(capture.become_intentional(through));
            assert!(capture.would_transcribe(through));
            assert!(matches!(
                capture.finish_with_tail(through, Duration::ZERO),
                crate::dictation::Finish::Transcribe(_)
            ));
        }
    }

    /// A zero-frame callback carries no audio; it must neither start the
    /// fallback nor move the timeline off a later real driver report.
    #[test]
    fn a_zero_frame_callback_does_not_start_the_fallback() {
        let mut clock = CaptureClock::default();
        let first_at = CaptureInstant::from_nanos(50_000_000_000);
        let first = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        let empty = clock.captured_through_with(frozen(), 0, RATE, || {
            panic!("an empty callback must not read the process clock")
        });
        assert_eq!(empty, first);
        let resumed_at = later(first_at, Duration::from_secs(2));
        let resumed = clock.captured_through_at(resumed_at, FRAMES, RATE, anchor());
        assert_eq!(
            resumed,
            later(resumed_at, period()),
            "a real report after an empty callback stays the driver's"
        );
    }

    /// One non-advancing report is a glitch, not a permanently frozen clock:
    /// the next report that overtakes the audio timeline wins again.
    #[test]
    fn a_single_non_advancing_report_does_not_latch_the_fallback() {
        let mut clock = CaptureClock::default();
        let first_at = CaptureInstant::from_nanos(50_000_000_000);
        let first = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        // The same report again holds the timeline for one packet but does
        // not latch the fallback.
        let glitch = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        assert_eq!(glitch, first);
        // The next packet advances normally, so the driver's clock wins.
        let resumed_at = later(first_at, period());
        let resumed = clock.captured_through_at(resumed_at, FRAMES, RATE, anchor());
        assert_eq!(resumed, later(resumed_at, period()));
        // A later real stall is still the driver's own time, not audio.
        let stalled_at = later(resumed, Duration::from_secs(2));
        let stalled = clock.captured_through_at(stalled_at, FRAMES, RATE, anchor());
        assert_eq!(stalled, later(stalled_at, period()));
    }

    /// A single saturated report is a timestamp error, not a frozen clock:
    /// the next advancing report restores the driver's timing.
    #[test]
    fn a_single_saturated_report_does_not_latch_the_fallback() {
        let mut clock = CaptureClock::default();
        let first_at = CaptureInstant::from_nanos(50_000_000_000);
        let first = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        let held = clock.captured_through_at(frozen(), FRAMES, RATE, anchor());
        assert_eq!(held, first);
        let resumed_at = later(first_at, period());
        let resumed = clock.captured_through_at(resumed_at, FRAMES, RATE, anchor());
        assert_eq!(resumed, later(resumed_at, period()));
    }

    /// A driver report that overtakes the fallback is usable again and is
    /// kept, including its own future stalls.
    #[test]
    fn a_driver_time_that_overtakes_the_fallback_is_used_again() {
        let mut clock = CaptureClock::default();
        let first_at = CaptureInstant::from_nanos(50_000_000_000);
        let _first = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        let _held = clock.captured_through_at(frozen(), FRAMES, RATE, anchor());
        let _fallback = clock.captured_through_at(frozen(), FRAMES, RATE, anchor());
        let resumed_at = later(first_at, Duration::from_secs(2));
        let resumed = clock.captured_through_at(resumed_at, FRAMES, RATE, anchor());
        assert_eq!(resumed, later(resumed_at, period()));
        let next_at = later(resumed_at, period());
        let next = clock.captured_through_at(next_at, FRAMES, RATE, anchor());
        assert_eq!(next, later(next_at, period()));
    }

    /// A real delivery stall while the fallback is active still advances the
    /// timeline by the stall, so gaps and meeting alignment stay truthful.
    #[test]
    fn a_stall_in_the_fallback_advances_by_the_arrival_gap() {
        let mut clock = CaptureClock::default();
        let first_at = CaptureInstant::from_nanos(50_000_000_000);
        let first = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        // The first non-advancing report is held for a packet; the second
        // starts the fallback.
        let held = clock.captured_through_at(frozen(), FRAMES, RATE, anchor());
        assert_eq!(held, first);
        let second = clock.captured_through_at(frozen(), FRAMES, RATE, anchor());
        assert_eq!(second.duration_since(first), period());
        let stalled_now = later(anchor(), Duration::from_secs(2));
        let stalled = clock.captured_through_with(frozen(), FRAMES, RATE, || stalled_now);
        assert_eq!(
            stalled,
            later(first, Duration::from_secs(2)),
            "the fallback must include the time the stream delivered nothing"
        );
    }

    /// The fallback may lead the process clock only briefly; a burst of
    /// queued audio must not run the timeline arbitrarily ahead of it.
    #[test]
    fn the_fallback_lead_over_wall_time_is_bounded() {
        let mut clock = CaptureClock::default();
        let first_at = CaptureInstant::from_nanos(50_000_000_000);
        let first = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        let mut through = first;
        for _ in 0..100 {
            through = clock.captured_through_at(frozen(), FRAMES, RATE, anchor());
        }
        assert!(
            through.duration_since(first) <= FALLBACK_LEAD + period(),
            "the fallback ran {} past its anchor",
            through.duration_since(first).as_millis()
        );
    }

    #[test]
    fn a_real_driver_clock_is_kept_including_a_stall() {
        let mut clock = CaptureClock::default();
        let first_at = CaptureInstant::from_nanos(50_000_000_000);
        let first = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        assert_eq!(
            first,
            first_at.checked_add(period()).expect("first capture time")
        );
        // The next packet starts where the previous one ended.
        let second = clock.captured_through_at(first, FRAMES, RATE, anchor());
        assert_eq!(second, first.checked_add(period()).expect("second"));
        // A driver that delivered nothing for two seconds reports the jump,
        // and that real timing is kept rather than smoothed away.
        let stalled_at = second
            .checked_add(Duration::from_secs(2))
            .expect("stalled capture time");
        let stalled = clock.captured_through_at(stalled_at, FRAMES, RATE, anchor());
        assert_eq!(
            stalled,
            stalled_at.checked_add(period()).expect("stalled through")
        );
    }

    #[test]
    fn a_reported_time_that_stops_or_goes_back_never_moves_the_timeline_back() {
        let mut clock = CaptureClock::default();
        let first_at = CaptureInstant::from_nanos(50_000_000_000);
        let first = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        // The first repeat is held for a packet; a second non-advancing
        // report starts the audio fallback.
        let repeated = clock.captured_through_at(first_at, FRAMES, RATE, anchor());
        assert_eq!(repeated, first);
        let backwards_at = first_at
            .checked_sub(Duration::from_secs(1))
            .expect("earlier capture time");
        let backwards = clock.captured_through_at(backwards_at, FRAMES, RATE, anchor());
        assert_eq!(backwards.duration_since(repeated), period());
    }

    /// A failed or reopened stream gets a fresh clock: a real report on the
    /// new stream is trusted again rather than carried over from the old one.
    #[test]
    fn a_reopened_stream_starts_from_its_own_driver_time() {
        let mut first = CaptureClock::default();
        let _ = first.captured_through_at(frozen(), FRAMES, RATE, anchor());
        let _ = first.captured_through_at(frozen(), FRAMES, RATE, anchor());
        let mut reopened = CaptureClock::default();
        let at = CaptureInstant::from_nanos(70_000_000_000);
        assert_eq!(
            reopened.captured_through_at(at, FRAMES, RATE, anchor()),
            at.checked_add(period()).expect("reopened capture time")
        );
    }

    #[test]
    fn a_zero_starting_driver_clock_is_trusted_before_it_moves() {
        let mut clock = CaptureClock::default();
        let first = clock.captured_through_at(CaptureInstant::ZERO, FRAMES, RATE, anchor());
        assert_eq!(
            first,
            CaptureInstant::from_nanos(period().as_nanos() as u64)
        );
        // The next packet starts where the first one ended.
        let second = clock.captured_through_at(first, FRAMES, RATE, anchor());
        assert_eq!(
            second,
            CaptureInstant::from_nanos((period() * 2).as_nanos() as u64)
        );
    }
}
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::scale_mach_ticks;

    #[test]
    fn mach_event_ticks_are_converted_to_nanoseconds() {
        assert_eq!(scale_mach_ticks(72_000_000, 125, 3), 3_000_000_000);
        assert_eq!(scale_mach_ticks(3_000_000_000, 1, 1), 3_000_000_000);
    }
}
