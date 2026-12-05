//! Keeping the headset's volume sane across the A2DP <-> Stereo HFP switch:
//! snapshot the media level (channels, balance, and mute) before the switch,
//! restore it once the headset is in `'tsco'`, reject the stale values
//! `bluetoothd` pushes during the bring-up window, and hand a manually chosen
//! call level back to A2DP when Hex lets the microphone go.
//!
//! A user's zero or very quiet level is real: this never discards it, and a
//! deliberate pan is restored channel by channel instead of being centered.

use std::time::{Duration, Instant};

use super::traits::{AudioProfile, BluetoothHal, pause};

/// `bluetoothd` pushes a cached near-zero level as a headset enters call audio.
const STALE_CEILING: f32 = 0.06;
/// How far an observed level may sit from the one written before it counts as
/// a deliberate change.
const LEVEL_TOLERANCE: f32 = 0.02;
/// How far L and R may differ before the balance counts as drifted.
const CENTER_TOLERANCE: f32 = 0.015;
/// `bluetoothd` re-pushes cached HFP levels for roughly this long after the
/// profile switch; the guard re-asserts the media level across the window.
const BRINGUP_WINDOW: Duration = Duration::from_millis(900);
const MAX_REMEMBERED_STALE: usize = 8;
const FADE_STEPS: u8 = 4;

/// The A2DP levels to return to, whether the user had the balance centered,
/// and whether the headset was muted.
#[derive(Clone, Copy, Debug)]
struct Snapshot {
    main: Option<f32>,
    left: Option<f32>,
    right: Option<f32>,
    muted: Option<bool>,
    centered: bool,
}

impl Snapshot {
    /// The two channel levels to restore. A deliberate pan keeps its own left
    /// and right levels; anything else picks the virtual main volume, or the
    /// channel average when only those were readable.
    fn levels(self) -> Option<(f32, f32)> {
        if !self.centered
            && let (Some(left), Some(right)) = (self.left, self.right)
        {
            return Some((left, right));
        }
        let level = self.main.or_else(|| match (self.left, self.right) {
            (Some(left), Some(right)) => Some((left + right) / 2.0),
            (Some(left), None) => Some(left),
            (None, Some(right)) => Some(right),
            (None, None) => None,
        })?;
        Some((level, level))
    }

    /// The scalar level used to recognise the value the guard wrote.
    fn level(self) -> Option<f32> {
        // Mirror `observed_level`, which reads the virtual main volume and
        // falls back to the left channel: a panned, main-less snapshot is
        // compared against the same channel it was applied through.
        self.main.or(self.left).or(self.right)
    }
}

/// The volume side of one Stereo HFP engagement.
#[derive(Debug)]
pub struct VolumeGuard {
    snapshot: Option<Snapshot>,
    /// A level the user chose while the headset ran Stereo HFP.
    manual: Option<f32>,
    /// The level this guard last wrote, so an observation far from it is the
    /// user, not `bluetoothd`.
    applied: Option<f32>,
    window_end: Option<Instant>,
    yielded: bool,
    stale: Vec<f32>,
    /// The level the guard started fading from, restored if the release never
    /// leaves SCO.
    fade_start: Option<(f32, f32)>,
    release_levels: Option<(f32, f32)>,
    already_a2dp: bool,
    /// This guard faded the output out, so a near-zero observation is ours,
    /// not the user's.
    faded_out: bool,
    fade_step: Duration,
}

impl VolumeGuard {
    pub fn new(fade_step: Duration) -> Self {
        Self {
            snapshot: None,
            manual: None,
            applied: None,
            window_end: None,
            yielded: false,
            stale: Vec::new(),
            fade_start: None,
            release_levels: None,
            already_a2dp: false,
            faded_out: false,
            fade_step,
        }
    }

    /// Records the A2DP levels to restore, including a deliberate zero, mute,
    /// and an uncentered balance.
    pub fn snapshot<H: BluetoothHal>(&mut self, hal: &H, output_id: u32) {
        let main = hal.virtual_main_volume(output_id);
        let left = hal.channel_volume(output_id, 1);
        let right = hal.channel_volume(output_id, 2);
        let muted = hal.output_muted(output_id);
        let centered = match (left, right) {
            (Some(left), Some(right)) => (left - right).abs() <= CENTER_TOLERANCE,
            _ => true,
        };
        self.snapshot = (main.is_some() || left.is_some() || right.is_some()).then_some(Snapshot {
            main,
            left,
            right,
            muted,
            centered,
        });
        self.manual = None;
        self.applied = None;
        self.window_end = None;
        self.yielded = false;
        self.stale.clear();
        self.fade_start = None;
        self.release_levels = None;
        self.already_a2dp = false;
        self.faded_out = false;
    }

    /// Forgets every level: the engagement ended, or never started.
    pub fn reset(&mut self) {
        self.snapshot = None;
        self.manual = None;
        self.applied = None;
        self.window_end = None;
        self.yielded = false;
        self.stale.clear();
        self.fade_start = None;
        self.release_levels = None;
        self.already_a2dp = false;
        self.faded_out = false;
    }

    /// Restores the snapshotted level once the headset reports `'tsco'`, and
    /// opens the window in which cached HFP levels are rejected.
    pub fn restore_after_sco_entry<H: BluetoothHal>(
        &mut self,
        hal: &H,
        output_id: u32,
        now: Instant,
    ) {
        if !matches!(hal.current_profile(output_id), Some(AudioProfile::Sco)) {
            return;
        }
        let Some(snapshot) = self.snapshot else {
            return;
        };
        // Whatever the headset reports before this restore is the cached HFP
        // level `bluetoothd` may push again; remember it as stale.
        if let Some(observed) = self.observed_level(hal, output_id)
            && snapshot
                .level()
                .is_some_and(|level| (observed - level).abs() > LEVEL_TOLERANCE)
        {
            self.remember_stale(observed);
        }
        self.window_end = Some(now + BRINGUP_WINDOW);
        self.yielded = false;
        self.apply(hal, output_id, snapshot);
    }

    /// Advances the bring-up window: re-asserts the restored level whenever a
    /// cached HFP value lands, and stops the moment the user moves the slider.
    pub fn tick_settle<H: BluetoothHal>(&mut self, hal: &H, output_id: u32, now: Instant) {
        let Some(end) = self.window_end else {
            return;
        };
        if now >= end {
            self.window_end = None;
            return;
        }
        if self.yielded {
            return;
        }
        let Some(snapshot) = self.snapshot else {
            self.window_end = None;
            return;
        };
        if !matches!(hal.current_profile(output_id), Some(AudioProfile::Sco)) {
            self.window_end = None;
            return;
        }
        let Some(observed) = self.observed_level(hal, output_id) else {
            self.apply(hal, output_id, snapshot);
            return;
        };
        // Compare with the restored level first: a quiet but correct value
        // (including the user's own 0.02..=0.06) is not a stale spike.
        if snapshot
            .level()
            .is_some_and(|level| (observed - level).abs() <= LEVEL_TOLERANCE)
        {
            if self.balance_drifted(hal, output_id) {
                self.apply(hal, output_id, snapshot);
            }
            return;
        }
        if self.is_stale(observed) || observed <= STALE_CEILING {
            self.remember_stale(observed);
            self.apply(hal, output_id, snapshot);
            return;
        }
        if self
            .applied
            .is_some_and(|applied| (observed - applied).abs() <= LEVEL_TOLERANCE)
        {
            if self.balance_drifted(hal, output_id) {
                self.apply(hal, output_id, snapshot);
            }
            return;
        }
        // A change outside the cached-value pattern is the user taking over,
        // including turning the level all the way down.
        self.yielded = true;
        self.window_end = None;
        self.manual = Some(observed);
    }

    /// Whether the bring-up window still rejects cached levels.
    pub fn is_settling(&self, now: Instant) -> bool {
        self.window_end.is_some_and(|end| now < end) && !self.yielded
    }

    /// Before `btfo = 0`: remembers an intentional call-audio level and, while
    /// the output is playing, fades it out so the profile switch cannot pop.
    /// Outside the bring-up window any change is the user's, quiet or zero.
    pub fn prepare_release<H: BluetoothHal>(&mut self, hal: &H, output_id: u32, now: Instant) {
        self.already_a2dp = hal.current_profile(output_id) == Some(AudioProfile::A2dp);
        if self.already_a2dp {
            // The user can adjust media volume between losing SCO and this
            // pass. Nothing in A2DP belongs to the old engagement.
            return;
        }
        let outside_window = self.window_end.is_none_or(|end| now >= end);
        if outside_window
            && !self.faded_out
            && matches!(hal.current_profile(output_id), Some(AudioProfile::Sco))
            && let Some(observed) = self.observed_level(hal, output_id)
            && self
                .applied
                .is_some_and(|applied| (observed - applied).abs() > LEVEL_TOLERANCE)
        {
            self.manual = Some(observed);
        }
        self.window_end = None;
        if hal.is_running_somewhere(output_id) {
            self.fade_out(hal, output_id);
        }
        self.release_levels = channel_levels(hal, output_id);
    }

    /// Once the profile is back on A2DP: carries a manual call-audio level
    /// over, and writes it (or the snapshot) through the same channels so a
    /// deliberate balance survives. If the release never left SCO, undoes the
    /// fade instead of leaving the headset silent.
    pub fn finish_release<H: BluetoothHal>(&mut self, hal: &H, output_id: u32) {
        match hal.current_profile(output_id) {
            Some(AudioProfile::A2dp) => {
                let restored_by_system = self
                    .release_levels
                    .zip(channel_levels(hal, output_id))
                    .is_some_and(|(before, after)| levels_changed(before, after));
                if self.already_a2dp || restored_by_system {
                    // A newly applied A2DP level (including pan or mute) wins
                    // over the saved one. Do not write through this handoff.
                    self.reset();
                    return;
                }
                if let Some((left, right)) = self.restored_levels(hal, output_id) {
                    hal.set_output_volume(output_id, left, right, AudioProfile::A2dp);
                }
                self.restore_mute(hal, output_id);
            }
            Some(AudioProfile::Sco) => {
                if let Some((left, right)) =
                    self.restored_levels(hal, output_id).or(self.fade_start)
                {
                    hal.set_output_volume(output_id, left, right, AudioProfile::Sco);
                }
                self.restore_mute(hal, output_id);
            }
            _ => {}
        }
        self.reset();
    }

    /// The level the user chose during call audio, if the guard saw one.
    #[cfg(test)]
    pub fn manual_level(&self) -> Option<f32> {
        self.manual
    }

    fn restored_levels<H: BluetoothHal>(&self, hal: &H, output_id: u32) -> Option<(f32, f32)> {
        if let Some(manual) = self.manual {
            if let Some((left, right)) = self.snapshot.and_then(Snapshot::levels) {
                let mean = (left + right) / 2.0;
                if mean > 0.0 {
                    return Some((
                        (left * manual / mean).min(1.0),
                        (right * manual / mean).min(1.0),
                    ));
                }
            }
            return Some((manual, manual));
        }
        if let Some(snapshot) = self.snapshot
            && let Some(levels) = snapshot.levels()
        {
            return Some(levels);
        }
        if !self.faded_out
            && let Some(observed) = self.observed_level(hal, output_id)
        {
            return Some((observed, observed));
        }
        None
    }

    fn restore_mute<H: BluetoothHal>(&self, hal: &H, output_id: u32) {
        if let Some(muted) = self.snapshot.and_then(|snapshot| snapshot.muted) {
            hal.set_output_muted(output_id, muted);
        }
    }

    fn apply<H: BluetoothHal>(&mut self, hal: &H, output_id: u32, snapshot: Snapshot) {
        let Some((left, right)) = snapshot.levels() else {
            return;
        };
        if hal.set_output_volume(output_id, left, right, AudioProfile::Sco) {
            self.applied = snapshot.level();
        }
        if let Some(muted) = snapshot.muted {
            hal.set_output_muted(output_id, muted);
        }
    }

    fn observed_level<H: BluetoothHal>(&self, hal: &H, output_id: u32) -> Option<f32> {
        hal.virtual_main_volume(output_id)
            .or_else(|| hal.channel_volume(output_id, 1))
    }

    fn is_stale(&self, level: f32) -> bool {
        self.stale
            .iter()
            .any(|stale| (level - stale).abs() <= LEVEL_TOLERANCE)
    }

    fn remember_stale(&mut self, level: f32) {
        if self.is_stale(level) {
            return;
        }
        if self.stale.len() == MAX_REMEMBERED_STALE {
            self.stale.remove(0);
        }
        self.stale.push(level);
    }

    fn balance_drifted<H: BluetoothHal>(&self, hal: &H, output_id: u32) -> bool {
        let Some(snapshot) = self.snapshot else {
            return false;
        };
        match (
            hal.channel_volume(output_id, 1),
            hal.channel_volume(output_id, 2),
        ) {
            (Some(left), Some(right)) if !snapshot.centered => {
                // A deliberate pan is restored channel by channel: drift means
                // it no longer matches the snapshot, not that L differs from R.
                match (snapshot.left, snapshot.right) {
                    (Some(want_left), Some(want_right)) => {
                        (left - want_left).abs() > CENTER_TOLERANCE
                            || (right - want_right).abs() > CENTER_TOLERANCE
                    }
                    _ => false,
                }
            }
            (Some(left), Some(right)) => (left - right).abs() > CENTER_TOLERANCE,
            _ => false,
        }
    }

    fn fade_out<H: BluetoothHal>(&mut self, hal: &H, output_id: u32) {
        let Some(start) = self.observed_level(hal, output_id) else {
            return;
        };
        self.fade_start = channel_levels(hal, output_id).or(Some((start, start)));
        self.faded_out = true;
        if start <= 0.0 {
            return;
        }
        for step in 1..=FADE_STEPS {
            let fraction = f32::from(step) / f32::from(FADE_STEPS);
            let scale = (0.5 + 0.5 * (std::f32::consts::PI * fraction).cos()).max(0.0);
            let (left, right) = self.fade_start.unwrap_or((start, start));
            if !hal.set_output_volume(output_id, left * scale, right * scale, AudioProfile::Sco) {
                break;
            }
            pause(self.fade_step);
        }
    }
}

fn channel_levels(hal: &impl BluetoothHal, output_id: u32) -> Option<(f32, f32)> {
    let main = hal.virtual_main_volume(output_id);
    Some((
        hal.channel_volume(output_id, 1).or(main)?,
        hal.channel_volume(output_id, 2).or(main)?,
    ))
}

fn levels_changed(before: (f32, f32), after: (f32, f32)) -> bool {
    (before.0 - after.0).abs() > LEVEL_TOLERANCE || (before.1 - after.1).abs() > LEVEL_TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::super::traits::fake::{FakeHal, OUTPUT_ID};
    use super::*;

    const LEVEL: f32 = 0.55;

    fn close(left: f32, right: f32) -> bool {
        (left - right).abs() < 1e-6
    }

    fn started(hal: &FakeHal, now: Instant) -> VolumeGuard {
        let mut guard = VolumeGuard::new(Duration::ZERO);
        guard.snapshot(hal, OUTPUT_ID);
        let _ = hal.set_stereo_hfp(OUTPUT_ID, true);
        guard.restore_after_sco_entry(hal, OUTPUT_ID, now + Duration::from_millis(20));
        guard
    }

    #[test]
    fn snapshots_and_restores_the_media_level() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = LEVEL;
            state.left = LEVEL;
            state.right = LEVEL;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let _guard = started(&hal, now);
        assert!(close(hal.main(), LEVEL));
        assert_eq!(hal.channels(), (LEVEL, LEVEL));
        assert_eq!(hal.centered_writes().first().copied(), Some(LEVEL));
    }

    #[test]
    fn preserves_a_zero_and_muted_snapshot() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.0;
            state.left = 0.0;
            state.right = 0.0;
            state.muted = true;
            state.sco_entry_volume = Some(0.5);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        assert!(close(hal.main(), 0.0));
        assert_eq!(hal.channels(), (0.0, 0.0));
        assert!(hal.read(|state| state.muted));

        guard.prepare_release(&hal, OUTPUT_ID, now + Duration::from_secs(2));
        let _ = hal.set_stereo_hfp(OUTPUT_ID, false);
        guard.finish_release(&hal, OUTPUT_ID);
        assert!(close(hal.main(), 0.0));
        assert_eq!(hal.channels(), (0.0, 0.0));
        assert!(hal.read(|state| state.muted));
    }

    #[test]
    fn keeps_a_quiet_level_unchanged_in_the_window() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.04;
            state.left = 0.04;
            state.right = 0.04;
            state.sco_entry_volume = Some(0.5);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        guard.tick_settle(&hal, OUTPUT_ID, now + Duration::from_millis(300));
        assert!(close(hal.main(), 0.04));
        assert_eq!(hal.centered_writes().len(), 1);
    }

    #[test]
    fn rejects_the_stale_level_bluetoothd_pushes() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = LEVEL;
            state.left = LEVEL;
            state.right = LEVEL;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        // bluetoothd pushes its cached call level after the restore.
        hal.configure(|state| {
            state.main = 0.02;
            state.left = 0.02;
            state.right = 0.02;
        });
        guard.tick_settle(&hal, OUTPUT_ID, now + Duration::from_millis(300));
        assert!(close(hal.main(), LEVEL));
        assert_eq!(hal.centered_writes().len(), 2);
    }

    #[test]
    fn rejects_a_cached_level_seen_before_the_restore() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = LEVEL;
            state.left = LEVEL;
            state.right = LEVEL;
            state.sco_entry_volume = Some(0.25);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        hal.configure(|state| {
            state.main = 0.25;
            state.left = 0.25;
            state.right = 0.25;
        });
        guard.tick_settle(&hal, OUTPUT_ID, now + Duration::from_millis(400));
        assert!(close(hal.main(), LEVEL));
        assert_eq!(hal.centered_writes().len(), 2);
    }

    #[test]
    fn yields_to_a_manual_change_outside_the_stale_pattern() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.5;
            state.left = 0.5;
            state.right = 0.5;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        hal.configure(|state| {
            state.main = 0.35;
            state.left = 0.35;
            state.right = 0.35;
        });
        guard.tick_settle(&hal, OUTPUT_ID, now + Duration::from_millis(300));
        assert!(!guard.is_settling(now + Duration::from_millis(300)));
        assert!(close(hal.main(), 0.35));
        assert_eq!(guard.manual_level(), Some(0.35));
        guard.tick_settle(&hal, OUTPUT_ID, now + Duration::from_millis(600));
        assert!(close(hal.main(), 0.35));
    }

    #[test]
    fn fades_out_before_release_while_playing() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.6;
            state.left = 0.6;
            state.right = 0.6;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        hal.configure(|state| state.output_running = true);
        guard.prepare_release(&hal, OUTPUT_ID, now + Duration::from_secs(2));
        let writes = hal.centered_writes();
        let fade = &writes[1..];
        assert!(fade.len() >= usize::from(FADE_STEPS));
        assert!(
            fade.windows(2)
                .all(|pair| pair[1] <= pair[0] + f32::EPSILON)
        );
        assert!(close(*fade.last().unwrap(), 0.0));
        assert!(close(hal.main(), 0.0));
    }

    #[test]
    fn does_not_fade_when_the_output_is_idle() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.6;
            state.left = 0.6;
            state.right = 0.6;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        guard.prepare_release(&hal, OUTPUT_ID, now + Duration::from_secs(2));
        assert_eq!(hal.centered_writes().len(), 1);
        assert!(close(hal.main(), 0.6));
    }

    #[test]
    fn restores_the_fade_after_a_release_that_never_left_sco() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.6;
            state.left = 0.6;
            state.right = 0.6;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        hal.configure(|state| state.output_running = true);
        guard.prepare_release(&hal, OUTPUT_ID, now + Duration::from_secs(2));
        assert!(close(hal.main(), 0.0));

        // The profile switch timed out: the output is still in SCO.
        guard.finish_release(&hal, OUTPUT_ID);
        assert_eq!(hal.profile(), AudioProfile::Sco);
        assert!(close(hal.main(), 0.6));
    }

    #[test]
    fn syncs_a_manual_call_level_back_to_a2dp() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.5;
            state.left = 0.5;
            state.right = 0.5;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        hal.configure(|state| {
            state.main = 0.35;
            state.left = 0.35;
            state.right = 0.35;
        });
        guard.tick_settle(&hal, OUTPUT_ID, now + Duration::from_millis(300));
        guard.prepare_release(&hal, OUTPUT_ID, now + Duration::from_secs(2));
        let _ = hal.set_stereo_hfp(OUTPUT_ID, false);
        guard.finish_release(&hal, OUTPUT_ID);
        assert!(close(hal.main(), 0.35));
        assert_eq!(hal.channels(), (0.35, 0.35));
        assert_eq!(guard.manual_level(), None);
    }

    #[test]
    fn keeps_a_level_lowered_to_a_whisper_on_release() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.5;
            state.left = 0.5;
            state.right = 0.5;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        hal.configure(|state| {
            state.main = 0.03;
            state.left = 0.03;
            state.right = 0.03;
        });
        guard.prepare_release(&hal, OUTPUT_ID, now + Duration::from_secs(2));
        let _ = hal.set_stereo_hfp(OUTPUT_ID, false);
        guard.finish_release(&hal, OUTPUT_ID);
        assert!(close(hal.main(), 0.03));
        assert_eq!(hal.channels(), (0.03, 0.03));
    }

    #[test]
    fn restores_a_deliberate_balance_instead_of_centering_it() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.4;
            state.left = 0.6;
            state.right = 0.2;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        assert_eq!(hal.channels(), (0.6, 0.2));

        // The deliberate pan is not "drift" inside the bring-up window.
        guard.tick_settle(&hal, OUTPUT_ID, now + Duration::from_millis(300));
        assert_eq!(hal.channels(), (0.6, 0.2));
        assert_eq!(hal.centered_writes().len(), 1);

        guard.prepare_release(&hal, OUTPUT_ID, now + Duration::from_secs(2));
        let _ = hal.set_stereo_hfp(OUTPUT_ID, false);
        guard.finish_release(&hal, OUTPUT_ID);
        assert_eq!(hal.channels(), (0.6, 0.2));
    }

    #[test]
    fn recenters_a_balance_that_drifted() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = 0.5;
            state.left = 0.5;
            state.right = 0.5;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        hal.configure(|state| {
            state.left = 0.5;
            state.right = 0.2;
        });
        guard.prepare_release(&hal, OUTPUT_ID, now + Duration::from_secs(2));
        let _ = hal.set_stereo_hfp(OUTPUT_ID, false);
        guard.finish_release(&hal, OUTPUT_ID);
        assert_eq!(hal.channels(), (0.5, 0.5));
    }

    #[test]
    fn the_settle_window_ends() {
        let hal = FakeHal::new(true);
        hal.configure(|state| {
            state.main = LEVEL;
            state.left = LEVEL;
            state.right = LEVEL;
            state.sco_entry_volume = Some(0.02);
        });
        let now = Instant::now();
        let mut guard = started(&hal, now);
        assert!(guard.is_settling(now + Duration::from_millis(500)));
        let after = now + Duration::from_secs(1);
        guard.tick_settle(&hal, OUTPUT_ID, after);
        assert!(!guard.is_settling(after));
    }
}
