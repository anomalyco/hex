//! #3416: the write is a request, not proof of a 48 kHz link.
use super::*;
use crate::audio::airpods_stereo::session::Session;
use crate::audio::airpods_stereo::traits::fake::{FakeHal, INPUT_UID, OUTPUT_ID};

fn desired(hal: &FakeHal) -> DesiredState {
    DesiredState {
        enabled: true,
        target: hal.find_headset_for_input_uid(INPUT_UID),
        ..DesiredState::default()
    }
}

fn session() -> Session<FakeHal> {
    let hal = FakeHal::new(true);
    hal.configure(|s| {
        s.main = 0.4;
        s.left = 0.6;
        s.right = 0.2;
        s.output_running = true;
        s.sco_entry_volume = Some(0.5);
    });
    Session {
        hal,
        controller: StereoController::with_timing(Timing::immediate()),
    }
}

fn step(session: &mut Session<FakeHal>, at: Instant) -> Wakeup {
    let want = desired(&session.hal);
    session.controller.reconcile(&mut session.hal, want, at)
}

#[test]
fn playback_attempt_measures_both_rates_before_retaining_a_warm_hold() {
    let mut session = session();
    step(&mut session, Instant::now());
    assert!(session.controller.engaged().is_some());
    assert_eq!(session.hal.stereo_calls(), [true]);
    assert_eq!(session.hal.channels(), (0.6, 0.2));
}

#[test]
fn busy_output_below_48_khz_releases_and_parks_instead_of_retrying() {
    for rate in [16_000, 24_000, 44_100, 47_999] {
        let mut session = session();
        session.hal.configure(|s| s.engaged_rate = rate);
        let now = Instant::now();
        assert_eq!(step(&mut session, now), Wakeup::Park);
        assert!(session.controller.ready_for_open());
        assert!(session.controller.engaged().is_none());
        assert_eq!(session.hal.warm_input(), None);
        assert_eq!(session.hal.stereo_calls(), [true, false]);
        assert_eq!(session.hal.profile(), AudioProfile::A2dp);
        assert_eq!(session.hal.channels(), (0.6, 0.2));
        step(&mut session, now + Duration::from_secs(5));
        assert_eq!(session.hal.stereo_calls(), [true, false]);
    }
}

#[test]
fn stale_sco_bounces_once_and_snapshots_the_restored_media_balance() {
    let mut session = session();
    session.hal.configure(|s| {
        s.profile = AudioProfile::Sco;
        s.a2dp_levels = Some((0.3, 0.1));
    });
    let now = Instant::now();
    step(&mut session, now);
    assert_eq!(session.hal.stereo_calls(), [false]);
    step(&mut session, now + Duration::from_millis(20));
    assert_eq!(session.hal.stereo_calls(), [false, true]);
    assert!(session.controller.engaged().is_some());
    assert_eq!(session.hal.channels(), (0.3, 0.1));
}

#[test]
fn a_stale_sco_bounce_that_times_out_never_requests_stereo() {
    let mut session = session();
    session.hal.configure(|s| {
        s.profile = AudioProfile::Sco;
        s.ignore_disable = true;
    });
    let now = Instant::now();
    step(&mut session, now);
    step(&mut session, now + Duration::from_secs(2));
    assert!(session.controller.ready_for_open());
    assert!(!session.hal.stereo_calls().contains(&true));
    assert_eq!(session.hal.channels(), (0.6, 0.2));
}

#[test]
fn failed_stale_bounce_restores_channels_without_attempting_an_upgrade() {
    let mut session = session();
    session.hal.configure(|s| {
        s.profile = AudioProfile::Sco;
        s.fail_disable = true;
    });
    step(&mut session, Instant::now());
    assert_eq!(session.hal.stereo_calls(), [false]);
    assert_eq!(session.hal.channels(), (0.6, 0.2));
    assert!(session.controller.ready_for_open());
}

#[test]
fn another_captures_sco_is_never_bounced() {
    let mut session = session();
    session.hal.configure(|s| {
        s.profile = AudioProfile::Sco;
        s.input_running = true;
    });
    step(&mut session, Instant::now());
    assert!(session.hal.stereo_calls().is_empty());
    assert!(session.controller.ready_for_open());
}

#[test]
fn unsupported_or_disabled_never_writes_format_or_volume() {
    for enabled in [false, true] {
        let mut session = session();
        session.hal.configure(|s| s.capable = !enabled);
        let want = DesiredState {
            enabled,
            ..desired(&session.hal)
        };
        session
            .controller
            .reconcile(&mut session.hal, want, Instant::now());
        assert!(session.hal.stereo_calls().is_empty());
        assert!(session.hal.read(|s| s.writes.is_empty()));
    }
}

#[test]
fn failed_or_ignored_enable_and_warm_open_failure_leave_no_lease() {
    for failure in 0..3 {
        let mut session = session();
        session.hal.configure(|s| match failure {
            0 => s.fail_stereo = true,
            1 => s.ignore_enable = true,
            _ => s.warm_fails = true,
        });
        let now = Instant::now();
        step(&mut session, now);
        step(&mut session, now + Duration::from_secs(2));
        assert!(session.controller.engaged().is_none());
        assert_eq!(session.hal.warm_input(), None);
        assert_eq!(session.hal.channels(), (0.6, 0.2));
    }
}

#[test]
fn failed_release_restores_pan_even_when_playback_was_faded() {
    let mut session = session();
    step(&mut session, Instant::now());
    session.hal.configure(|s| s.fail_disable = true);
    session.controller.shutdown(&mut session.hal);
    assert_eq!(session.hal.profile(), AudioProfile::Sco);
    assert_eq!(session.hal.channels(), (0.6, 0.2));
    assert_eq!(session.hal.warm_input(), None);
}

#[test]
fn dropping_the_worker_session_restores_volume_and_releases_the_transport() {
    let mut session = session();
    step(&mut session, Instant::now());
    let hardware = session.hal.clone();
    drop(session);
    assert_eq!(hardware.stereo_calls(), [true, false]);
    assert_eq!(hardware.channels(), (0.6, 0.2));
    assert_eq!(hardware.warm_input(), None);
}

#[test]
fn disabling_during_bringup_restores_the_snapshot() {
    let mut session = session();
    session.controller.timing.settle = Duration::from_secs(1);
    step(&mut session, Instant::now());
    session
        .controller
        .reconcile(&mut session.hal, DesiredState::default(), Instant::now());
    assert_eq!(session.hal.stereo_calls(), [true, false]);
    assert_eq!(session.hal.channels(), (0.6, 0.2));
}

#[test]
fn a_user_change_after_returning_to_a2dp_is_not_overwritten() {
    let mut session = session();
    step(&mut session, Instant::now());
    session.hal.configure(|s| {
        s.profile = AudioProfile::A2dp;
        s.main = 0.2;
        s.left = 0.1;
        s.right = 0.3;
        s.muted = true;
    });
    session.controller.shutdown(&mut session.hal);
    assert_eq!(session.hal.channels(), (0.1, 0.3));
    assert!(session.hal.output_muted(OUTPUT_ID).unwrap());
}

#[test]
fn macos_reapplied_a2dp_level_wins_over_the_old_snapshot() {
    let mut session = session();
    step(&mut session, Instant::now());
    session.hal.configure(|s| s.a2dp_levels = Some((0.2, 0.4)));
    session.controller.shutdown(&mut session.hal);
    assert_eq!(session.hal.channels(), (0.2, 0.4));
}

#[test]
fn missing_sample_rate_is_not_proof_of_stereo() {
    let mut session = session();
    session.hal.configure(|s| s.rate_missing = true);
    step(&mut session, Instant::now());
    assert!(session.controller.engaged().is_none());
    assert_eq!(session.hal.stereo_calls(), [true, false]);
    assert_eq!(session.hal.channels(), (0.6, 0.2));
}

#[test]
fn bounce_waits_for_the_a2dp_volume_to_settle_before_resnapshotting() {
    let mut session = session();
    session.controller.timing.a2dp_settle = Duration::from_millis(500);
    session.hal.configure(|s| s.profile = AudioProfile::Sco);
    let now = Instant::now();
    step(&mut session, now);
    step(&mut session, now + Duration::from_millis(20));
    assert_eq!(session.hal.stereo_calls(), [false]);
    session.hal.configure(|s| {
        s.main = 0.2;
        s.left = 0.3;
        s.right = 0.1;
    });
    step(&mut session, now + Duration::from_millis(520));
    assert_eq!(session.hal.stereo_calls(), [false, true]);
    assert_eq!(session.hal.channels(), (0.3, 0.1));
}

#[test]
fn a_unified_device_can_play_music_without_blocking_the_upgrade() {
    let mut session = session();
    session.hal.configure(|s| s.input_id = s.output_id);
    step(&mut session, Instant::now());
    assert!(session.controller.engaged().is_some());
    assert_eq!(session.hal.stereo_calls(), [true]);
}

#[test]
fn low_input_rate_after_warm_open_drops_the_hold_and_restores_balance() {
    let mut session = session();
    session.hal.configure(|s| s.warm_rate = Some(24_000));
    step(&mut session, Instant::now());
    assert!(session.controller.engaged().is_none());
    assert_eq!(session.hal.warm_input(), None);
    assert_eq!(session.hal.read(|s| (s.warm_starts, s.warm_stops)), (1, 1));
    assert_eq!(session.hal.channels(), (0.6, 0.2));
}

#[test]
fn an_enable_error_after_mutating_hardware_restores_even_if_release_fails() {
    let mut session = session();
    session.hal.configure(|s| {
        s.fail_after_enable = true;
        s.fail_disable = true;
    });
    step(&mut session, Instant::now());
    assert!(session.controller.engaged().is_none());
    assert_eq!(session.hal.stereo_calls(), [true, false]);
    assert_eq!(session.hal.channels(), (0.6, 0.2));
}
