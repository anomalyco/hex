//! Pure, deterministic state machines for macOS meeting system-audio tap
//! supervision: active-output synthesis, stall detection without idle thrash,
//! 30-second silence-refresh cooldown, and 150 ms route-change debouncing.

use std::time::{Duration, Instant};

use crate::meeting::capture::STALL_TIMEOUT;

/// Minimum wait between digital-silence in-place refreshes so active silence
/// cannot trigger rapid back-to-back tap swaps.
pub(super) const SILENCE_REFRESH_COOLDOWN: Duration = Duration::from_secs(30);

/// Trailing-edge debounce window for CoreAudio route and device notifications.
/// Coalesces Bluetooth A2DP/HFP profile bounces into one swap while keeping
/// single route switches well under 250 ms.
pub(super) const ROUTE_DEBOUNCE: Duration = Duration::from_millis(150);

/// Upper bound on how long continuous route events can defer a pending swap.
pub(super) const ROUTE_DEBOUNCE_MAX: Duration = Duration::from_millis(750);

/// How long a chosen app or output tap that has never delivered an IO cycle
/// waits before a bounded repair rebuild. Idle `Scope::All` taps never run
/// this loop while no output is active.
pub(super) const NEVER_DELIVERED_REBUILD: Duration = Duration::from_secs(30);
pub(super) const NEVER_DELIVERED_REBUILD_MAX: Duration = Duration::from_secs(300);

/// The wait before the next rebuild of a chosen tap that still never
/// delivered: doubled, capped.
pub(super) fn next_rebuild_wait(wait: Duration) -> Duration {
    (wait * 2).clamp(NEVER_DELIVERED_REBUILD, NEVER_DELIVERED_REBUILD_MAX)
}

/// Combines CoreAudio's per-process output activity (excluding Hex itself)
/// with hardware output-device activity (excluding our own tap aggregate).
///
/// - If no non-Hex process is running output, returns `false` even when Hex's
///   own warm feedback tone keeps the hardware device running.
/// - If no hardware output device is running anywhere, returns `false` even if
///   a suspended process still reports a stale flag.
/// - If one query fails (`None`), trusts the other; if both fail, fails safe
///   to `false` so unreadable CoreAudio never starts a teardown loop.
#[cfg(test)]
pub(super) fn combine_output_running(
    other_process_running: Option<bool>,
    device_running: Option<bool>,
) -> bool {
    combine_output_running_with_mute(other_process_running, device_running, false)
}

/// Like `combine_output_running`, except while `muted_output` holds the tap in
/// `MutedWhenTapped`: CoreAudio silences the hardware output device even while
/// the call process actively feeds the tap, so an idle hardware device no
/// longer vetoes `other_process_running`.
pub(super) fn combine_output_running_with_mute(
    other_process_running: Option<bool>,
    device_running: Option<bool>,
    muted_output: bool,
) -> bool {
    let device = if muted_output { None } else { device_running };
    match (other_process_running, device) {
        (Some(true), Some(true)) => true,
        (Some(false), _) | (_, Some(false)) => false,
        (Some(true), None) | (None, Some(true)) => true,
        (None, None) => false,
    }
}

/// Decision returned by [`StallWatchdog::check_silence`] when no IOProc
/// callback has arrived for more than [`STALL_TIMEOUT`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StallVerdict {
    /// Tap is idle or still within its active-playback grace period.
    Healthy,
    /// Output is actively running yet no IOProc callbacks arrived for
    /// `STALL_TIMEOUT`: tear down / recover the tap.
    Stalled,
    /// A chosen app or output tap never delivered and reached its bounded
    /// repair interval.
    RebuildIdleChosen,
}

/// Tracks IOProc callback health across `IdleWarming` and `Streaming` states
/// so an idle `Scope::All` tap (which legitimately receives 0 callbacks on
/// macOS when nothing is playing) never triggers false 3-second stall kills.
#[derive(Debug)]
pub(super) struct StallWatchdog {
    delivered: bool,
    opened: Instant,
    last_callback: Instant,
    /// True once we observed `!output_running` past `STALL_TIMEOUT`. When
    /// playback later resumes, we grant a fresh `STALL_TIMEOUT` grace window
    /// from the resume instant so a tap isn't killed 50 ms after audio starts.
    idle_confirmed: bool,
    active_silence_since: Option<Instant>,
    rebuild_wait: Duration,
}

impl StallWatchdog {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            delivered: false,
            opened: now,
            last_callback: now,
            idle_confirmed: false,
            active_silence_since: None,
            rebuild_wait: NEVER_DELIVERED_REBUILD,
        }
    }

    /// Resets per-tap callback state after opening or swapping a tap while
    /// preserving the bounded `rebuild_wait` across never-delivered rebuilds.
    pub(super) fn reset_for_new_tap(&mut self, now: Instant) {
        self.delivered = false;
        self.opened = now;
        self.last_callback = now;
        self.idle_confirmed = false;
        self.active_silence_since = None;
    }

    pub(super) fn delivered(&self) -> bool {
        self.delivered
    }

    pub(super) fn rebuild_wait(&self) -> Duration {
        self.rebuild_wait
    }

    /// Records that at least one IOProc callback arrived at `now`.
    pub(super) fn note_callback(&mut self, now: Instant) {
        self.delivered = true;
        self.last_callback = now;
        self.idle_confirmed = false;
        self.active_silence_since = None;
        self.rebuild_wait = NEVER_DELIVERED_REBUILD;
    }

    /// Records that a never-delivered rebuild happened at `now`.
    pub(super) fn note_idle_rebuild(&mut self, now: Instant) {
        self.reset_for_new_tap(now);
        self.rebuild_wait = next_rebuild_wait(self.rebuild_wait);
    }

    /// Whether enough time has passed since the last IOProc callback to query
    /// CoreAudio output activity.
    pub(super) fn needs_activity_check(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_callback) > STALL_TIMEOUT
    }

    /// Evaluates callback silence past `STALL_TIMEOUT` given whether output
    /// is actively running for the current scope.
    pub(super) fn check_silence(
        &mut self,
        now: Instant,
        output_running: bool,
        is_scope_all: bool,
    ) -> StallVerdict {
        if !self.needs_activity_check(now) {
            self.active_silence_since = None;
            return StallVerdict::Healthy;
        }
        if !output_running {
            self.idle_confirmed = true;
            self.active_silence_since = None;
            // Idle `Scope::All` taps legitimately receive 0 callbacks while no
            // output plays: never churn them while idle. Chosen App/Output
            // taps keep their bounded 30s..300s never-delivered repair.
            if !is_scope_all
                && !self.delivered
                && now.saturating_duration_since(self.opened) >= self.rebuild_wait
            {
                return StallVerdict::RebuildIdleChosen;
            }
            return StallVerdict::Healthy;
        }
        if !self.idle_confirmed {
            // Output was already active (or tap never went idle) across the
            // entire `STALL_TIMEOUT` window since `last_callback`.
            return StallVerdict::Stalled;
        }
        let since = *self.active_silence_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= STALL_TIMEOUT {
            StallVerdict::Stalled
        } else {
            StallVerdict::Healthy
        }
    }
}

/// Decision for `SilentVerify` when 15 s of digital zeros arrive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RefreshDecision {
    Swap,
    SkipIdle,
    SkipCooldown,
}

/// Gates digital-silence in-place refreshes on active output and a 30-second
/// cooldown so quiet periods produce zero tap churn.
#[derive(Debug, Default)]
pub(super) struct SilenceRefreshGate {
    last_refresh: Option<Instant>,
}

impl SilenceRefreshGate {
    pub(super) fn decide(&mut self, now: Instant, output_running: bool) -> RefreshDecision {
        if !output_running {
            return RefreshDecision::SkipIdle;
        }
        if self
            .last_refresh
            .is_some_and(|at| now.saturating_duration_since(at) < SILENCE_REFRESH_COOLDOWN)
        {
            return RefreshDecision::SkipCooldown;
        }
        self.last_refresh = Some(now);
        RefreshDecision::Swap
    }
}

/// Coalesced route/device property events waiting on [`RouteDebounce`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct RouteEvents {
    pub(super) default_output_changed: bool,
    pub(super) device_changed: bool,
    pub(super) devices_list_changed: bool,
}

impl RouteEvents {
    pub(super) fn any(self) -> bool {
        self.default_output_changed || self.device_changed || self.devices_list_changed
    }

    pub(super) fn merge(&mut self, other: Self) {
        self.default_output_changed |= other.default_output_changed;
        self.device_changed |= other.device_changed;
        self.devices_list_changed |= other.devices_list_changed;
    }
}

/// 150 ms trailing-edge debouncer (capped at 750 ms from burst start) that
/// merges rapid CoreAudio route/device notifications into a single swap.
#[derive(Debug, Default)]
pub(super) struct RouteDebounce {
    pending: RouteEvents,
    first_at: Option<Instant>,
    due_at: Option<Instant>,
}

impl RouteDebounce {
    /// Records new route events arriving at `now`.
    pub(super) fn record(&mut self, now: Instant, events: RouteEvents) {
        if !events.any() {
            return;
        }
        self.pending.merge(events);
        let first = *self.first_at.get_or_insert(now);
        let trailing = now + ROUTE_DEBOUNCE;
        let max_due = first + ROUTE_DEBOUNCE_MAX;
        self.due_at = Some(trailing.min(max_due));
    }

    /// Returns the merged events once the debounce window has elapsed at `now`.
    pub(super) fn take_due(&mut self, now: Instant) -> Option<RouteEvents> {
        let due = self.due_at?;
        if now < due {
            return None;
        }
        self.first_at = None;
        self.due_at = None;
        Some(std::mem::take(&mut self.pending))
    }

    /// Remaining time until the pending debounce expires, if any.
    pub(super) fn remaining(&self, now: Instant) -> Option<Duration> {
        self.due_at.map(|due| due.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combine_output_running_ignores_hex_feedback_tones_and_fails_safe() {
        assert!(combine_output_running(Some(true), Some(true)));
        assert!(!combine_output_running(Some(false), Some(true)));
        assert!(!combine_output_running(Some(false), Some(false)));
        assert!(!combine_output_running(Some(true), Some(false)));
        assert!(combine_output_running(Some(true), None));
        assert!(combine_output_running(None, Some(true)));
        assert!(!combine_output_running(None, None));
        // When playback is muted-to-ears via MutedWhenTapped, hardware output
        // legitimately reports false while the call process still streams.
        assert!(combine_output_running_with_mute(
            Some(true),
            Some(false),
            true
        ));
        assert!(!combine_output_running_with_mute(
            Some(false),
            Some(false),
            true
        ));
    }

    #[test]
    fn idle_scope_all_has_zero_teardowns_over_sixty_seconds() {
        let start = Instant::now();
        let mut watchdog = StallWatchdog::new(start);
        for second in 0..=65 {
            let now = start + Duration::from_secs(second);
            assert_eq!(
                watchdog.check_silence(now, false, true),
                StallVerdict::Healthy,
                "idle Scope::All must never stall or rebuild at {second}s"
            );
        }
    }

    #[test]
    fn idle_tap_gets_full_stall_grace_when_audio_resumes() {
        let start = Instant::now();
        let mut watchdog = StallWatchdog::new(start);

        assert_eq!(
            watchdog.check_silence(start + Duration::from_secs(20), false, true),
            StallVerdict::Healthy
        );

        let resume = start + Duration::from_secs(25);
        assert_eq!(
            watchdog.check_silence(resume, true, true),
            StallVerdict::Healthy
        );
        assert_eq!(
            watchdog.check_silence(resume + Duration::from_millis(2_900), true, true),
            StallVerdict::Healthy
        );

        watchdog.note_callback(resume + Duration::from_millis(50));
        assert!(watchdog.delivered());
        assert_eq!(
            watchdog.check_silence(resume + Duration::from_secs(3), true, true),
            StallVerdict::Healthy
        );
    }

    #[test]
    fn idle_tap_that_stays_silent_for_three_seconds_after_audio_starts_stalls() {
        let start = Instant::now();
        let mut watchdog = StallWatchdog::new(start);

        assert_eq!(
            watchdog.check_silence(start + Duration::from_secs(10), false, true),
            StallVerdict::Healthy
        );
        let resume = start + Duration::from_secs(12);
        assert_eq!(
            watchdog.check_silence(resume, true, true),
            StallVerdict::Healthy
        );
        assert_eq!(
            watchdog.check_silence(resume + STALL_TIMEOUT, true, true),
            StallVerdict::Stalled
        );
    }

    #[test]
    fn active_tap_that_stops_delivering_stalls_after_three_seconds() {
        let start = Instant::now();
        let mut watchdog = StallWatchdog::new(start);
        watchdog.note_callback(start + Duration::from_secs(1));
        assert_eq!(
            watchdog.check_silence(start + Duration::from_secs(4), true, true),
            StallVerdict::Healthy
        );
        assert_eq!(
            watchdog.check_silence(start + Duration::from_millis(4_100), true, true),
            StallVerdict::Stalled
        );
    }

    #[test]
    fn silence_refresh_gate_skips_idle_and_enforces_thirty_second_cooldown() {
        let start = Instant::now();
        let mut gate = SilenceRefreshGate::default();
        assert_eq!(gate.decide(start, false), RefreshDecision::SkipIdle);
        assert_eq!(gate.decide(start, true), RefreshDecision::Swap);
        assert_eq!(
            gate.decide(start + Duration::from_secs(15), true),
            RefreshDecision::SkipCooldown
        );
        assert_eq!(
            gate.decide(start + Duration::from_secs(29), true),
            RefreshDecision::SkipCooldown
        );
        assert_eq!(
            gate.decide(start + SILENCE_REFRESH_COOLDOWN, true),
            RefreshDecision::Swap
        );
    }

    #[test]
    fn six_rapid_route_bounces_coalesce_into_one_swap() {
        let start = Instant::now();
        let mut debounce = RouteDebounce::default();
        let mut swaps = 0u32;

        for step in 0..6 {
            let now = start + Duration::from_millis(step * 40);
            debounce.record(
                now,
                RouteEvents {
                    default_output_changed: true,
                    device_changed: step == 2,
                    devices_list_changed: false,
                },
            );
            if debounce.take_due(now).is_some() {
                swaps += 1;
            }
        }
        assert_eq!(swaps, 0, "bounces still settling inside debounce window");
        assert!(
            debounce
                .take_due(start + Duration::from_millis(349))
                .is_none()
        );

        let fired = debounce
            .take_due(start + Duration::from_millis(350))
            .expect("coalesced swap fires after 150 ms quiet");
        assert!(fired.default_output_changed);
        assert!(fired.device_changed);
        assert!(!fired.devices_list_changed);
        assert!(debounce.take_due(start + Duration::from_secs(1)).is_none());
    }

    #[test]
    fn continuous_route_storm_is_capped_by_max_debounce() {
        let start = Instant::now();
        let mut debounce = RouteDebounce::default();
        for step in 0..8 {
            let now = start + Duration::from_millis(step * 100);
            debounce.record(
                now,
                RouteEvents {
                    device_changed: true,
                    ..Default::default()
                },
            );
            if step < 7 {
                assert!(debounce.take_due(now).is_none());
            }
        }
        assert!(
            debounce
                .take_due(start + ROUTE_DEBOUNCE_MAX)
                .is_some_and(|events| events.device_changed)
        );
    }

    #[test]
    fn a_never_delivered_chosen_tap_backs_off_its_rebuild() {
        let mut waits = Vec::new();
        let mut wait = NEVER_DELIVERED_REBUILD;
        for _ in 0..6 {
            waits.push(wait);
            wait = next_rebuild_wait(wait);
        }
        assert_eq!(waits, [30, 60, 120, 240, 300, 300].map(Duration::from_secs));
        assert_eq!(next_rebuild_wait(Duration::ZERO), NEVER_DELIVERED_REBUILD);
    }
}
