//! The Stereo HFP state machine: one deterministic pass decides whether to
//! engage, defer, rest or release. It reads and writes hardware only through
//! [`BluetoothHal`], so the worker drives CoreAudio while the tests drive a
//! fake with the same timing rules.

use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::traits::{AudioProfile, BluetoothHal, HeadsetTarget, pause};
use super::volume::VolumeGuard;

/// How often a deferral or a bring-up is retried.
const QUICK_RETRY: Duration = Duration::from_millis(250);
/// How often an engaged headset is re-checked once volume has settled.
const SLOW_CHECK: Duration = Duration::from_secs(2);
/// Consecutive target enumeration misses before releasing: one blip while the
/// headset re-IDs itself during a profile switch is not the microphone leaving.
const TARGET_MISSES: u32 = 2;

/// Whether a dictation capture is active. Every release waits for it to end,
/// so the headset never switches profile under a live recording.
static DICTATING: AtomicBool = AtomicBool::new(false);

/// Marks the start of an active dictation capture.
pub fn note_dictation_started() {
    DICTATING.store(true, Ordering::Release);
}

/// Marks the end of a dictation capture, on finish, cancel, or any other leave
/// path, so the flag can never stay stuck.
pub fn note_dictation_finished() {
    DICTATING.store(false, Ordering::Release);
}

/// Whether Hex is capturing a dictation right now.
pub fn is_dictating() -> bool {
    DICTATING.load(Ordering::Acquire)
}
const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(600);
const DEFAULT_SETTLE: Duration = Duration::from_millis(60);
const DEFAULT_PROFILE_TIMEOUT: Duration = Duration::from_millis(1_500);
const DEFAULT_RELEASE_IDLE_POLL: Duration = Duration::from_millis(10);
const DEFAULT_RELEASE_IDLE_TIMEOUT: Duration = Duration::from_millis(300);
const DEFAULT_A2DP_POLL: Duration = Duration::from_millis(10);
const DEFAULT_A2DP_TIMEOUT: Duration = Duration::from_secs(1);
const DEFAULT_FADE_STEP: Duration = Duration::from_millis(15);

/// What the worker should do after a pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wakeup {
    /// Nothing to watch: block on the command queue.
    Park,
    /// A deferral, bring-up or volume window is open: check again shortly.
    Soon,
    /// Engaged and settled: check slowly.
    Slow,
}

impl Wakeup {
    pub fn delay(self) -> Option<Duration> {
        match self {
            Self::Park => None,
            Self::Soon => Some(QUICK_RETRY),
            Self::Slow => Some(SLOW_CHECK),
        }
    }
}

/// How long each step of a transition waits. Production uses real times; the
/// tests use zeroes to run the same code with no sleeping.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub idle_timeout: Duration,
    pub settle: Duration,
    pub profile_timeout: Duration,
    pub release_idle_poll: Duration,
    pub release_idle_timeout: Duration,
    pub release_settle: Duration,
    pub a2dp_poll: Duration,
    pub a2dp_timeout: Duration,
    pub a2dp_settle: Duration,
    pub fade_step: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            settle: DEFAULT_SETTLE,
            profile_timeout: DEFAULT_PROFILE_TIMEOUT,
            release_idle_poll: DEFAULT_RELEASE_IDLE_POLL,
            release_idle_timeout: DEFAULT_RELEASE_IDLE_TIMEOUT,
            release_settle: DEFAULT_SETTLE,
            a2dp_poll: DEFAULT_A2DP_POLL,
            a2dp_timeout: DEFAULT_A2DP_TIMEOUT,
            a2dp_settle: Duration::from_millis(500),
            fade_step: DEFAULT_FADE_STEP,
        }
    }
}

#[cfg(test)]
impl Timing {
    fn immediate() -> Self {
        Self {
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            settle: Duration::ZERO,
            profile_timeout: Duration::ZERO,
            release_idle_poll: Duration::ZERO,
            release_idle_timeout: Duration::ZERO,
            release_settle: Duration::ZERO,
            a2dp_poll: Duration::ZERO,
            a2dp_timeout: Duration::ZERO,
            a2dp_settle: Duration::ZERO,
            fade_step: Duration::ZERO,
        }
    }
}

/// What the route and settings hooks ask of Stereo HFP on one pass.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DesiredState {
    /// Labs › Stereo HFP is on.
    pub enabled: bool,
    /// The display or system is asleep, or the session is locked.
    pub away: bool,
    /// Release once idle even while other audio plays (dictation is quiet).
    pub release_while_idle: bool,
    /// A dictation or meeting is capturing now: every release waits.
    pub recording: bool,
    /// Hex's current Bluetooth microphone, when it is one Hex can upgrade.
    pub target: Option<HeadsetTarget>,
}

/// One headset Hex holds in Stereo HFP.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngagedHeadset {
    pub output_id: u32,
    pub input_id: u32,
    pub input_uid: String,
    pub output_uid: String,
    pub holding_warm_input: bool,
    pub engaged_at: Instant,
    pub last_activity_at: Instant,
}

#[derive(Clone, Debug)]
enum Phase {
    Idle,
    /// One stale-SCO bounce, bounded by the A2DP deadline.
    Returning {
        target: HeadsetTarget,
        until: Instant,
        a2dp_at: Option<Instant>,
    },
    /// `btfo = 1` written; waiting for `'tsco'`.
    Bringing {
        target: HeadsetTarget,
        until: Instant,
    },
    /// In SCO; waiting out the short settle before the warm hold starts.
    Warming {
        target: HeadsetTarget,
        until: Instant,
    },
}

impl Phase {
    fn target(&self) -> Option<&HeadsetTarget> {
        match self {
            Self::Idle => None,
            Self::Returning { target, .. }
            | Self::Bringing { target, .. }
            | Self::Warming { target, .. } => Some(target),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReleaseMode {
    /// Fade, stop the warm input, wait for it to idle, switch the profile and
    /// wait for A2DP before restoring the level.
    Full,
    /// Fade and release without polling: quitting must not wait.
    Fast,
}

/// Hex's Stereo HFP decision layer.
#[derive(Debug)]
pub struct StereoController<H: BluetoothHal> {
    engaged: Option<EngagedHeadset>,
    phase: Phase,
    volume: VolumeGuard,
    timing: Timing,
    /// Released after the idle timeout; waits for a dictation to wake it.
    resting: bool,
    last_target: Option<(String, String)>,
    /// Consecutive passes with no target while one is expected.
    target_misses: u32,
    _hal: PhantomData<fn() -> H>,
}

impl<H: BluetoothHal> Default for StereoController<H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<H: BluetoothHal> StereoController<H> {
    pub fn new() -> Self {
        Self::with_timing(Timing::default())
    }

    pub fn with_timing(timing: Timing) -> Self {
        Self {
            engaged: None,
            phase: Phase::Idle,
            volume: VolumeGuard::new(timing.fade_step),
            timing,
            resting: false,
            last_target: None,
            target_misses: 0,
            _hal: PhantomData,
        }
    }

    pub fn engaged(&self) -> Option<&EngagedHeadset> {
        self.engaged.as_ref()
    }

    /// An opener can proceed once the attempt has settled or fallen back.
    pub fn ready_for_open(&self) -> bool {
        self.engaged.is_some() || (matches!(self.phase, Phase::Idle) && self.resting)
    }

    /// Abandon an unfinished attempt before opening the default profile.
    pub fn fallback(&mut self, hal: &mut H, now: Instant) {
        self.release(hal, ReleaseMode::Full, now);
        self.resting = true;
    }

    /// A dictation started or ended: the headset is in use again.
    pub fn note_activity(&mut self, now: Instant) {
        self.resting = false;
        if let Some(engaged) = &mut self.engaged {
            engaged.last_activity_at = now;
        }
    }

    /// One pass of the machine.
    pub fn reconcile(&mut self, hal: &mut H, desired: DesiredState, now: Instant) -> Wakeup {
        // A dead headset is forgotten at once, even mid-recording: there is
        // nothing left to hold, and its A2DP profile no longer exists.
        if let Some(engaged) = self.engaged.clone()
            && !hal.is_alive(engaged.output_id)
        {
            self.forget_dead(hal);
            self.last_target = None;
            return Wakeup::Park;
        }

        // Never switch profiles under a live capture: refresh the idle clock
        // and defer every non-shutdown release until the capture ends.
        if desired.recording {
            return self.hold_through_recording(hal, now);
        }

        if !desired.enabled {
            self.last_target = None;
            self.resting = false;
            self.target_misses = 0;
            self.release(hal, ReleaseMode::Full, now);
            return Wakeup::Park;
        }
        if desired.away {
            self.last_target = None;
            self.resting = false;
            self.target_misses = 0;
            self.release(hal, ReleaseMode::Fast, now);
            return Wakeup::Park;
        }

        let Some(target) = desired.target.clone() else {
            if self.engaged.is_some() || !matches!(self.phase, Phase::Idle) {
                self.target_misses += 1;
                if self.target_misses < TARGET_MISSES {
                    // A profile switch re-IDs CoreAudio devices for a moment;
                    // keep the engagement and look again shortly.
                    if let Some(engaged) = &mut self.engaged {
                        engaged.last_activity_at = now;
                    }
                    return Wakeup::Soon;
                }
            }
            self.last_target = None;
            self.resting = false;
            self.target_misses = 0;
            self.release(hal, ReleaseMode::Full, now);
            return Wakeup::Park;
        };
        self.target_misses = 0;

        if !target.stereo_hfp_capable {
            self.last_target = None;
            self.resting = false;
            self.release(hal, ReleaseMode::Full, now);
            return Wakeup::Park;
        }

        let key = (target.output_uid.clone(), target.input_uid.clone());
        if self.last_target.as_ref() != Some(&key) {
            self.last_target = Some(key);
            self.resting = false;
        }
        self.reset_mismatched_phase(hal, &target);

        if let Some(engaged) = self.engaged.clone()
            && (engaged.output_uid != target.output_uid || engaged.input_uid != target.input_uid)
        {
            self.release(hal, ReleaseMode::Full, now);
        }

        if let Some(engaged) = self.engaged.clone() {
            // A slow check that still reads the headset's UIDs, not its
            // transient IDs: if it dropped out of SCO or lost the warm hold,
            // release what is left and let the next pass re-engage cleanly.
            let in_sco = matches!(
                hal.current_profile(engaged.output_id),
                Some(AudioProfile::Sco)
            );
            let warm_alive =
                !engaged.holding_warm_input || hal.is_running_somewhere(engaged.input_id);
            if !in_sco || !warm_alive {
                tracing::info!(
                    output_id = engaged.output_id,
                    in_sco,
                    warm_alive,
                    "Stereo HFP dropped out; re-engaging"
                );
                self.drop_engagement(hal);
                return Wakeup::Soon;
            }
            self.volume.tick_settle(hal, engaged.output_id, now);
            let idle =
                now.saturating_duration_since(engaged.last_activity_at) >= self.timing.idle_timeout;
            let playing = hal.is_running_somewhere(engaged.output_id);
            if idle && (!playing || desired.release_while_idle) {
                tracing::info!(
                    output_id = engaged.output_id,
                    "released Stereo HFP after the idle timeout"
                );
                self.resting = true;
                self.release(hal, ReleaseMode::Full, now);
                return Wakeup::Park;
            }
            return if self.volume.is_settling(now) {
                Wakeup::Soon
            } else {
                Wakeup::Slow
            };
        }

        if self.resting {
            return Wakeup::Park;
        }
        self.advance(hal, &target, now)
    }

    /// A capture is running: keep the headset where it is and refresh both the
    /// idle clock and the volume window. Any in-flight bring-up is left warm
    /// until the capture ends, so no profile switch happens now.
    fn hold_through_recording(&mut self, hal: &mut H, now: Instant) -> Wakeup {
        if let Some(engaged) = &mut self.engaged {
            engaged.last_activity_at = now;
            let output_id = engaged.output_id;
            self.volume.tick_settle(hal, output_id, now);
            return if self.volume.is_settling(now) {
                Wakeup::Soon
            } else {
                Wakeup::Slow
            };
        }
        Wakeup::Soon
    }

    /// Quitting: release now, without waiting for A2DP to come back.
    pub fn shutdown(&mut self, hal: &mut H) {
        self.release(hal, ReleaseMode::Fast, Instant::now());
        self.resting = false;
        self.last_target = None;
        self.target_misses = 0;
    }

    fn advance(&mut self, hal: &mut H, target: &HeadsetTarget, now: Instant) -> Wakeup {
        enum Step {
            Idle,
            Returning(Instant, Option<Instant>),
            Bringing(Instant),
            Warming(Instant),
        }
        let step = match &self.phase {
            Phase::Idle => Step::Idle,
            Phase::Returning { until, a2dp_at, .. } => Step::Returning(*until, *a2dp_at),
            Phase::Bringing { until, .. } => Step::Bringing(*until),
            Phase::Warming { until, .. } => Step::Warming(*until),
        };
        match step {
            Step::Returning(until, a2dp_at) => {
                if hal.current_profile(target.output_id) == Some(AudioProfile::A2dp) {
                    let first_seen = a2dp_at.unwrap_or(now);
                    if now < first_seen + self.timing.a2dp_settle {
                        self.phase = Phase::Returning {
                            target: target.clone(),
                            until,
                            a2dp_at: Some(first_seen),
                        };
                        return Wakeup::Soon;
                    }
                    // macOS has reapplied the person's media level. Never
                    // replace it with a cached SCO snapshot.
                    self.volume.reset();
                } else if now < until {
                    return Wakeup::Soon;
                } else {
                    self.fallback(hal, now);
                    return Wakeup::Park;
                }
            }
            Step::Bringing(until) => {
                if matches!(
                    hal.current_profile(target.output_id),
                    Some(AudioProfile::Sco)
                ) {
                    return self.enter_sco(hal, target, now);
                }
                if now < until {
                    return Wakeup::Soon;
                }
                tracing::warn!(
                    output_id = target.output_id,
                    "Stereo HFP did not switch in time; returning to A2DP"
                );
                self.fallback(hal, now);
                return Wakeup::Soon;
            }
            Step::Warming(until) => {
                self.volume.tick_settle(hal, target.output_id, now);
                if now < until {
                    return Wakeup::Soon;
                }
                self.phase = Phase::Idle;
                return self.start_warm_input(hal, target, now);
            }
            Step::Idle => {}
        }
        self.phase = Phase::Idle;

        if !hal.is_alive(target.output_id) {
            return Wakeup::Park;
        }
        // Playback on a unified device is not evidence of an active capture.
        // The HAL's input-only probe fails closed if it cannot distinguish them.
        if hal.input_running(target) {
            self.resting = true;
            return Wakeup::Park;
        }
        if hal.current_profile(target.output_id) == Some(AudioProfile::Sco) {
            self.volume.snapshot(hal, target.output_id);
            self.phase = Phase::Returning {
                target: target.clone(),
                until: now + self.timing.a2dp_timeout,
                a2dp_at: None,
            };
            if hal.set_stereo_hfp(target.output_id, false).is_err() {
                self.volume.finish_release(hal, target.output_id);
                self.phase = Phase::Idle;
                self.resting = true;
                return Wakeup::Park;
            }
            return Wakeup::Soon;
        }
        if hal.current_profile(target.output_id) != Some(AudioProfile::A2dp) {
            self.resting = true;
            return Wakeup::Park;
        }

        self.volume.snapshot(hal, target.output_id);
        // Record ownership before the write: even a failed HAL call may
        // have changed the profile or its volume.
        self.phase = Phase::Bringing {
            target: target.clone(),
            until: now + self.timing.profile_timeout,
        };
        match hal.set_stereo_hfp(target.output_id, true) {
            Ok(()) => {
                if matches!(
                    hal.current_profile(target.output_id),
                    Some(AudioProfile::Sco)
                ) {
                    self.enter_sco(hal, target, now)
                } else {
                    self.phase = Phase::Bringing {
                        target: target.clone(),
                        until: now + self.timing.profile_timeout,
                    };
                    Wakeup::Soon
                }
            }
            Err(status) => {
                tracing::warn!(
                    status,
                    output_id = target.output_id,
                    "could not enable Stereo HFP"
                );
                self.fallback(hal, now);
                Wakeup::Park
            }
        }
    }

    fn enter_sco(&mut self, hal: &mut H, target: &HeadsetTarget, now: Instant) -> Wakeup {
        self.volume
            .restore_after_sco_entry(hal, target.output_id, now);
        if self.timing.settle.is_zero() {
            self.start_warm_input(hal, target, now)
        } else {
            self.phase = Phase::Warming {
                target: target.clone(),
                until: now + self.timing.settle,
            };
            Wakeup::Soon
        }
    }

    fn start_warm_input(&mut self, hal: &mut H, target: &HeadsetTarget, now: Instant) -> Wakeup {
        // Leaving a zero-settle `Bringing` phase must not leave it behind: the
        // warm hold is the settled state.
        self.phase = Phase::Warming {
            target: target.clone(),
            until: now,
        };
        if hal
            .nominal_sample_rate(target.output_id)
            .is_none_or(|rate| rate < 48_000)
        {
            tracing::info!("Stereo HFP did not settle at 48 kHz; using the default profile");
            self.fallback(hal, now);
            return Wakeup::Park;
        }
        if !hal.hold_warm_input(target.input_id) {
            tracing::warn!(
                input_id = target.input_id,
                "could not hold the headset's microphone open; returning to A2DP"
            );
            self.fallback(hal, now);
            return Wakeup::Soon;
        }
        if hal
            .nominal_sample_rate(target.input_id)
            .is_none_or(|rate| rate < 48_000)
        {
            hal.release_warm_input(target.input_id);
            self.fallback(hal, now);
            return Wakeup::Park;
        }
        self.phase = Phase::Idle;
        tracing::info!(
            output_id = target.output_id,
            input_id = target.input_id,
            "Stereo HFP engaged"
        );
        let settling = self.volume.is_settling(now);
        self.engaged = Some(EngagedHeadset {
            output_id: target.output_id,
            input_id: target.input_id,
            input_uid: target.input_uid.clone(),
            output_uid: target.output_uid.clone(),
            holding_warm_input: true,
            engaged_at: now,
            last_activity_at: now,
        });
        if settling { Wakeup::Soon } else { Wakeup::Slow }
    }

    fn release(&mut self, hal: &mut H, mode: ReleaseMode, now: Instant) {
        let phase = std::mem::replace(&mut self.phase, Phase::Idle);
        let engaged = self.engaged.take();
        self.target_misses = 0;
        let output_id = engaged
            .as_ref()
            .map(|engaged| engaged.output_id)
            .or_else(|| phase.target().map(|target| target.output_id));
        let Some(output_id) = output_id else {
            self.volume.reset();
            return;
        };
        self.volume.prepare_release(hal, output_id, now);
        if let Some(engaged) = &engaged {
            if engaged.holding_warm_input {
                hal.release_warm_input(engaged.input_id);
            }
            if mode == ReleaseMode::Full {
                let deadline = Instant::now() + self.timing.release_idle_timeout;
                while hal.is_running_somewhere(engaged.input_id) && Instant::now() < deadline {
                    pause(self.timing.release_idle_poll);
                }
                pause(self.timing.release_settle);
            }
        }
        // A2DP already belongs to the user. A stale-SCO bounce also already
        // requested btfo=0: do not write it twice after a timeout.
        let released = matches!(phase, Phase::Returning { .. })
            || hal.current_profile(output_id) == Some(AudioProfile::A2dp)
            || hal.set_stereo_hfp(output_id, false).is_ok();
        if released && mode == ReleaseMode::Full && hal.is_alive(output_id) {
            // A device that vanished has no A2DP profile to wait for; the
            // switch back is moot and polling it would only burn the timeout.
            let deadline = Instant::now() + self.timing.a2dp_timeout;
            while !matches!(hal.current_profile(output_id), Some(AudioProfile::A2dp))
                && Instant::now() < deadline
            {
                pause(self.timing.a2dp_poll);
            }
        }
        self.volume.finish_release(hal, output_id);
    }

    /// Drops an engagement that no longer matches the hardware, without
    /// waiting for A2DP: the next pass re-engages from a clean state.
    fn drop_engagement(&mut self, hal: &mut H) {
        self.release(hal, ReleaseMode::Fast, Instant::now());
    }

    fn forget_dead(&mut self, hal: &mut H) {
        if let Some(engaged) = self.engaged.take() {
            if engaged.holding_warm_input {
                hal.release_warm_input(engaged.input_id);
            }
            tracing::info!(
                output_id = engaged.output_id,
                "the Stereo HFP headset disappeared"
            );
        }
        self.phase = Phase::Idle;
        self.volume.reset();
        self.target_misses = 0;
    }

    fn reset_mismatched_phase(&mut self, hal: &mut H, target: &HeadsetTarget) {
        let mismatched = self.phase.target().is_some_and(|current| {
            current.output_uid != target.output_uid || current.input_uid != target.input_uid
        });
        if !mismatched {
            return;
        }
        self.release(hal, ReleaseMode::Full, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::super::traits::fake::{FakeHal, INPUT_ID, INPUT_UID, OUTPUT_ID};
    use super::*;

    fn target(input_uid: &str, output_id: u32, input_id: u32) -> HeadsetTarget {
        HeadsetTarget {
            output_id,
            input_id,
            input_uid: input_uid.to_owned(),
            output_uid: format!("{output_id}:output"),
            stereo_hfp_capable: true,
        }
    }

    fn headset() -> HeadsetTarget {
        target(INPUT_UID, OUTPUT_ID, INPUT_ID)
    }

    fn desired(target: HeadsetTarget) -> DesiredState {
        DesiredState {
            enabled: true,
            away: false,
            release_while_idle: false,
            recording: false,
            target: Some(target),
        }
    }

    fn controller() -> StereoController<FakeHal> {
        StereoController::with_timing(Timing::immediate())
    }

    fn engage(hal: &mut FakeHal, controller: &mut StereoController<FakeHal>, at: Instant) {
        controller.reconcile(hal, desired(headset()), at);
        assert!(controller.engaged().is_some());
    }

    #[test]
    fn engages_at_48_khz_and_holds_the_input() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);
        assert_eq!(hal.warm_input(), Some(INPUT_ID));
        assert_eq!(hal.read(|state| state.sample_rate), 48_000);
        assert_eq!(hal.stereo_calls(), vec![true]);
        assert_eq!(
            controller
                .engaged()
                .map(|engaged| engaged.input_uid.clone()),
            Some(INPUT_UID.to_owned())
        );
    }

    #[test]
    fn engages_while_output_audio_plays() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        hal.configure(|state| state.output_running = true);
        engage(&mut hal, &mut controller, Instant::now());
        assert_eq!(hal.stereo_calls(), vec![true]);
    }

    #[test]
    fn defers_when_another_app_already_owns_sco() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        hal.configure(|state| {
            state.profile = AudioProfile::Sco;
            state.input_running = true;
        });
        let wake = controller.reconcile(&mut hal, desired(headset()), now);
        assert!(controller.engaged().is_none());
        assert_eq!(wake, Wakeup::Park);
        assert!(hal.stereo_calls().is_empty());

        controller.note_activity(now);
        hal.configure(|state| {
            state.profile = AudioProfile::A2dp;
            state.input_running = false;
        });
        controller.reconcile(&mut hal, desired(headset()), now + QUICK_RETRY);
        assert!(controller.engaged().is_some());
        assert_eq!(hal.stereo_calls(), vec![true]);
    }

    #[test]
    fn releases_the_old_headset_before_engaging_a_new_one() {
        let mut hal = FakeHal::new(true);
        hal.configure(|state| {
            state.input_uid = "first:input".to_owned();
            state.output_id = 55;
            state.input_id = 44;
        });
        let mut controller = controller();
        let now = Instant::now();
        controller.reconcile(&mut hal, desired(target("first:input", 55, 44)), now);
        assert_eq!(
            controller.engaged().map(|engaged| engaged.output_id),
            Some(55)
        );

        hal.configure(|state| {
            state.input_uid = "second:input".to_owned();
            state.output_id = 66;
            state.input_id = 65;
        });
        controller.reconcile(
            &mut hal,
            desired(target("second:input", 66, 65)),
            now + Duration::from_secs(1),
        );
        assert_eq!(
            controller.engaged().map(|engaged| engaged.output_id),
            Some(66)
        );
        assert_eq!(hal.stereo_calls(), vec![true, false, true]);
    }

    #[test]
    fn forgets_a_dead_device_without_touching_its_format() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);
        hal.configure(|state| state.alive = false);
        let wake = controller.reconcile(&mut hal, desired(headset()), now + Duration::from_secs(2));
        assert_eq!(wake, Wakeup::Park);
        assert!(controller.engaged().is_none());
        assert_eq!(hal.warm_input(), None);
        assert_eq!(hal.stereo_calls(), vec![true]);
    }

    #[test]
    fn releases_immediately_when_away() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);
        let away = DesiredState {
            away: true,
            ..desired(headset())
        };
        let wake = controller.reconcile(&mut hal, away, now + Duration::from_secs(1));
        assert_eq!(wake, Wakeup::Park);
        assert!(controller.engaged().is_none());
        assert_eq!(hal.warm_input(), None);
        assert_eq!(hal.stereo_calls(), vec![true, false]);
        assert_eq!(hal.profile(), AudioProfile::A2dp);
    }

    #[test]
    fn idle_timeout_waits_for_quiet_then_releases() {
        let mut hal = FakeHal::new(true);
        let mut controller = StereoController::with_timing(Timing {
            idle_timeout: Duration::from_secs(60),
            ..Timing::immediate()
        });
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);

        hal.configure(|state| state.output_running = true);
        controller.reconcile(&mut hal, desired(headset()), now + Duration::from_secs(61));
        assert!(controller.engaged().is_some());

        hal.configure(|state| state.output_running = false);
        let wake =
            controller.reconcile(&mut hal, desired(headset()), now + Duration::from_secs(62));
        assert_eq!(wake, Wakeup::Park);
        assert!(controller.engaged().is_none());
        assert_eq!(hal.stereo_calls(), vec![true, false]);
    }

    #[test]
    fn dictation_activity_resets_the_idle_timeout() {
        let mut hal = FakeHal::new(true);
        let mut controller = StereoController::with_timing(Timing {
            idle_timeout: Duration::from_secs(60),
            ..Timing::immediate()
        });
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);
        controller.note_activity(now + Duration::from_secs(50));
        controller.reconcile(&mut hal, desired(headset()), now + Duration::from_secs(70));
        assert!(controller.engaged().is_some());
    }

    #[test]
    fn shutdown_releases_synchronously() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);
        controller.shutdown(&mut hal);
        assert!(controller.engaged().is_none());
        assert_eq!(hal.warm_input(), None);
        assert_eq!(hal.stereo_calls(), vec![true, false]);
        assert_eq!(hal.profile(), AudioProfile::A2dp);
        assert_eq!(hal.main(), 0.5);
    }

    #[test]
    fn disabled_or_missing_target_parks_without_engaging() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        let disabled = DesiredState {
            enabled: false,
            ..desired(headset())
        };
        assert_eq!(controller.reconcile(&mut hal, disabled, now), Wakeup::Park);
        assert!(hal.stereo_calls().is_empty());
        assert_eq!(
            controller.reconcile(&mut hal, DesiredState::default(), now),
            Wakeup::Park
        );
    }

    #[test]
    fn an_active_recording_defers_the_idle_release() {
        let mut hal = FakeHal::new(true);
        let mut controller = StereoController::with_timing(Timing {
            idle_timeout: Duration::from_secs(60),
            ..Timing::immediate()
        });
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);
        let recording = DesiredState {
            recording: true,
            ..desired(headset())
        };
        let wake = controller.reconcile(&mut hal, recording.clone(), now + Duration::from_secs(90));
        assert_eq!(wake, Wakeup::Slow);
        assert!(controller.engaged().is_some());
        assert_eq!(hal.warm_input(), Some(INPUT_ID));

        // Once the capture ends and playback is quiet, the idle release lands.
        // The recording refreshed the idle clock, so wait it out again.
        let wake =
            controller.reconcile(&mut hal, desired(headset()), now + Duration::from_secs(152));
        assert_eq!(wake, Wakeup::Park);
        assert!(controller.engaged().is_none());
        assert_eq!(hal.stereo_calls(), vec![true, false]);
    }

    #[test]
    fn an_active_recording_defers_away_and_lab_off_releases() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);

        let away = DesiredState {
            away: true,
            recording: true,
            ..desired(headset())
        };
        assert_eq!(
            controller.reconcile(&mut hal, away, now + Duration::from_secs(1)),
            Wakeup::Slow
        );
        assert_eq!(hal.warm_input(), Some(INPUT_ID));

        let off = DesiredState {
            enabled: false,
            recording: true,
            target: None,
            ..desired(headset())
        };
        assert_eq!(
            controller.reconcile(&mut hal, off, now + Duration::from_secs(2)),
            Wakeup::Slow
        );
        assert!(controller.engaged().is_some());
        assert_eq!(hal.stereo_calls(), vec![true]);

        let off_done = DesiredState {
            enabled: false,
            target: None,
            ..desired(headset())
        };
        assert_eq!(
            controller.reconcile(&mut hal, off_done, now + Duration::from_secs(3)),
            Wakeup::Park
        );
        assert!(controller.engaged().is_none());
        assert_eq!(hal.stereo_calls(), vec![true, false]);
    }

    #[test]
    fn an_active_recording_defers_a_vanished_target() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);

        let gone = DesiredState {
            recording: true,
            target: None,
            ..desired(headset())
        };
        assert_eq!(
            controller.reconcile(&mut hal, gone, now + Duration::from_secs(1)),
            Wakeup::Slow
        );
        assert!(controller.engaged().is_some());
        assert_eq!(hal.stereo_calls(), vec![true]);
    }

    #[test]
    fn one_target_miss_does_not_release_during_a_profile_switch() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);

        let gone = DesiredState {
            target: None,
            ..desired(headset())
        };
        assert_eq!(
            controller.reconcile(&mut hal, gone.clone(), now + Duration::from_secs(1)),
            Wakeup::Soon
        );
        assert!(controller.engaged().is_some());

        assert_eq!(
            controller.reconcile(&mut hal, gone, now + Duration::from_millis(1_250)),
            Wakeup::Park
        );
        assert!(controller.engaged().is_none());
        assert_eq!(hal.stereo_calls(), vec![true, false]);
    }

    #[test]
    fn a_reidentified_headset_stays_engaged_by_uid() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);

        // CoreAudio reports a new AudioObjectID for the same headset while the
        // output switches profiles; the UIDs are what identify it.
        hal.configure(|state| state.output_id = 77);
        let mut moved = headset();
        moved.output_id = 77;
        controller.reconcile(&mut hal, desired(moved), now + Duration::from_millis(250));
        assert!(controller.engaged().is_some());
        assert_eq!(hal.stereo_calls(), vec![true]);
    }

    #[test]
    fn a_headset_that_lost_sco_reengages() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);

        hal.configure(|state| state.profile = AudioProfile::A2dp);
        let wake = controller.reconcile(&mut hal, desired(headset()), now + Duration::from_secs(2));
        assert_eq!(wake, Wakeup::Soon);
        assert!(controller.engaged().is_none());
        assert_eq!(hal.warm_input(), None);
        assert_eq!(hal.stereo_calls(), vec![true]);
    }

    #[test]
    fn a_headset_that_lost_the_warm_hold_reengages() {
        let mut hal = FakeHal::new(true);
        let mut controller = controller();
        let now = Instant::now();
        engage(&mut hal, &mut controller, now);

        hal.configure(|state| {
            state.warm_input = None;
            state.input_running = false;
        });
        let wake = controller.reconcile(&mut hal, desired(headset()), now + Duration::from_secs(2));
        assert_eq!(wake, Wakeup::Soon);
        assert!(controller.engaged().is_none());
        assert_eq!(hal.stereo_calls(), vec![true, false]);
    }
}

#[cfg(test)]
#[path = "regression.rs"]
mod regression;
