use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use super::*;
use crate::app_settings::RecordingAudioBehavior;
use crate::audio::recording_environment::{Effect, RecordingEnvironmentController};
use crate::audio::{
    AudioInput, CaptureInstant, Opened, RecoveringAudioInput, RecoveringAudioInputEvent, Transport,
};
use crate::dictation::listener_wake::ListenerWake;
use crate::dictation::{MINIMUM_HOLD_DURATION, POST_RELEASE_TAIL};
use crate::suppression::PendingInputEvents;

use super::super::{CaptureKind, CaptureSlot, Command, DictationAudio, Owner};

fn capture_time() -> CaptureInstant {
    CaptureInstant::from_nanos(60_000_000_000)
}

#[test]
fn turning_stereo_off_releases_idle_stream_even_with_keep_warm() {
    let (mut owner, _) = owner_with_transport(
        Transport::Bluetooth,
        true,
        RecordingEnvironmentController::for_test(),
    );
    owner.bluetooth_policy.set_keep_warm_for_test(Some(true));
    owner.bluetooth_policy.stereo_enabled = Some(true);
    owner.reconcile_input_at(Instant::now());
    assert!(
        !owner.input.is_open(),
        "old stereo admission must be dropped"
    );
    assert!(
        owner.input.is_opening(),
        "warm policy reopens through the handshake"
    );
}

#[test]
fn turning_stereo_off_defers_stream_close_until_capture_finishes() {
    let (mut owner, _) = owner_with_transport(
        Transport::Bluetooth,
        true,
        RecordingEnvironmentController::for_test(),
    );
    owner.bluetooth_policy.set_keep_warm_for_test(Some(true));
    owner.bluetooth_policy.stereo_enabled = Some(true);
    owner.slot = CaptureSlot::Recording {
        kind: CaptureKind::Hotkey,
    };
    owner.reconcile_input_at(Instant::now());
    assert!(owner.input.is_open());
    owner.slot = CaptureSlot::Idle;
    owner.reconcile_input_at(Instant::now());
    assert!(!owner.input.is_open());
}

fn owner_with_transport(
    transport: Transport,
    open: bool,
    environment: RecordingEnvironmentController,
) -> (Owner, DictationAudio) {
    let (mut input, opened) = RecoveringAudioInput::pending_for_test();
    let (mut stream, samples) = AudioInput::channel_for_test();
    std::mem::forget(samples);
    stream.device_name = "Test microphone".into();
    stream.transport = transport;
    input.set_transport_for_test(transport);
    if open {
        opened
            .send((0, Ok(Opened::Input(Box::new(stream)))))
            .unwrap();
        assert!(matches!(
            input.recv_timeout(Duration::ZERO, true),
            RecoveringAudioInputEvent::Reopened
        ));
    } else {
        input.close();
        input.set_transport_for_test(transport);
    }
    let (owner, audio) = Owner::new(
        input,
        "Test microphone".into(),
        environment,
        PendingInputEvents::default(),
        false,
        None,
        ListenerWake::default(),
    );
    std::mem::forget(opened);
    audio.state.recovering.store(false, Ordering::Release);
    (owner, audio)
}

fn control<T>(owner: &mut Owner, command: impl FnOnce(SyncSender<T>) -> Command) -> T {
    let (reply, response) = mpsc::sync_channel(1);
    assert!(owner.handle(command(reply)));
    response.recv_timeout(Duration::from_secs(2)).unwrap()
}

fn record_utterance(owner: &mut Owner, start_at: CaptureInstant) -> CaptureInstant {
    assert!(control(owner, |reply| Command::Start {
        at: start_at,
        kind: CaptureKind::Hotkey,
        partials: None,
        reply,
    }));
    let intentional_at = start_at + MINIMUM_HOLD_DURATION;
    owner.handle_input(RecoveringAudioInputEvent::Chunk {
        samples: vec![0.25; 19_200],
        captured_through: start_at + Duration::from_millis(400),
    });
    let _ = control(owner, |reply| Command::BecomeIntentional {
        at: intentional_at,
        reply,
    });
    let release_at = start_at + Duration::from_millis(500);
    owner.handle_input(RecoveringAudioInputEvent::Chunk {
        samples: vec![0.25; 19_200],
        captured_through: release_at + POST_RELEASE_TAIL + Duration::from_millis(40),
    });
    release_at
}

#[test]
fn bluetooth_input_starts_closed_while_idle_and_opens_on_press() {
    let (input, resolved_name) =
        open_initial_input(None, 0, None, false, |_, _| Some("Wireless Headset".into()));
    assert!(!input.is_open());
    assert!(!input.is_opening());
    assert!(!input.is_recovering());
    assert!(input.is_bluetooth());
    assert_eq!(resolved_name.as_deref(), Some("Wireless Headset"));

    let (mut owner, audio) = Owner::new(
        input,
        resolved_name.unwrap(),
        RecordingEnvironmentController::for_test(),
        PendingInputEvents::default(),
        false,
        None,
        ListenerWake::default(),
    );
    let now = Instant::now();
    owner.reconcile_input_at(now);
    assert!(!owner.input.is_active(), "idle Bluetooth never auto-opens");
    assert!(!audio.is_open());
    assert!(!audio.is_recovering());
    assert!(audio.is_bluetooth());
    assert_eq!(audio.device_name(), "Wireless Headset");

    // Pressing the hotkey enters PendingCapture and opens on demand.
    assert!(control(&mut owner, |reply| Command::Start {
        at: capture_time(),
        kind: CaptureKind::Hotkey,
        partials: None,
        reply,
    }));
    assert!(matches!(owner.slot, CaptureSlot::Pending(_)));
    assert!(owner.input.is_opening());
}

#[test]
fn bluetooth_quiet_finish_lingers_twenty_seconds_and_burst_resets_deadline() {
    let (mut owner, audio) = owner_with_transport(
        Transport::Bluetooth,
        true,
        RecordingEnvironmentController::for_test(),
    );
    owner
        .bluetooth_policy
        .set_output_probe_for_test(|| Some(false));

    let t0_capture = capture_time();
    let release_1 = record_utterance(&mut owner, t0_capture);
    let finish_1 = control(&mut owner, |reply| Command::Finish {
        at: release_1,
        tail: POST_RELEASE_TAIL,
        reply,
    });
    assert!(matches!(finish_1, Finish::Transcribe(_)));

    let t0 = Instant::now();
    owner.reconcile_input_at(t0);
    assert!(
        owner.input.is_open(),
        "quiet system holds 20 s burst window"
    );
    assert!(audio.is_open());

    // Still warm at +12 s: a back-to-back dictation starts in 0 ms on Recording
    // (not Pending) and resets the 20 s burst deadline when it finishes.
    owner.reconcile_input_at(t0 + Duration::from_secs(12));
    assert!(owner.input.is_open());

    let t1_capture = t0_capture + Duration::from_secs(12);
    assert!(control(&mut owner, |reply| Command::Start {
        at: t1_capture,
        kind: CaptureKind::Hotkey,
        partials: None,
        reply,
    }));
    assert!(
        matches!(owner.slot, CaptureSlot::Recording { .. }),
        "follow-up dictation within 20 s starts immediately on warm stream"
    );
    owner.reconcile_input_at(t0 + Duration::from_secs(25));
    assert!(
        owner.input.is_open(),
        "active capture never closes mid-speech"
    );

    let release_2 = t1_capture + Duration::from_millis(500);
    owner.handle_input(RecoveringAudioInputEvent::Chunk {
        samples: vec![0.25; 38_400],
        captured_through: release_2 + POST_RELEASE_TAIL + Duration::from_millis(40),
    });
    let _ = control(&mut owner, |reply| Command::Finish {
        at: release_2,
        tail: POST_RELEASE_TAIL,
        reply,
    });

    let ended_2 = Instant::now();
    owner.reconcile_input_at(ended_2);
    owner.reconcile_input_at(ended_2 + Duration::from_secs(19));
    assert!(owner.input.is_open(), "still open before 20 s expires");

    owner.reconcile_input_at(ended_2 + BLUETOOTH_BURST_WINDOW);
    assert!(!owner.input.is_open(), "closes cleanly once 20 s elapses");
    assert!(!audio.is_open());
    assert!(!audio.is_recovering());
    assert!(audio.is_bluetooth());
}

#[test]
fn bluetooth_closes_at_zero_seconds_when_other_audio_plays_or_starts_during_burst() {
    let playing = Arc::new(AtomicBool::new(true));
    let probe_playing = playing.clone();
    let (mut owner, audio) = owner_with_transport(
        Transport::Bluetooth,
        true,
        RecordingEnvironmentController::for_test(),
    );
    owner
        .bluetooth_policy
        .set_output_probe_for_test(move || Some(probe_playing.load(Ordering::SeqCst)));

    let release = record_utterance(&mut owner, capture_time());
    let finish = control(&mut owner, |reply| Command::Finish {
        at: release,
        tail: POST_RELEASE_TAIL,
        reply,
    });
    assert!(matches!(finish, Finish::Transcribe(_)));
    assert!(
        !owner.input.is_open(),
        "active output closes Bluetooth immediately at 0 s"
    );
    assert!(!audio.is_open());

    // Now test music starting 3 s into a quiet 20 s burst window.
    let (mut owner, audio) = owner_with_transport(
        Transport::Bluetooth,
        true,
        RecordingEnvironmentController::for_test(),
    );
    playing.store(false, Ordering::SeqCst);
    let probe_playing = playing.clone();
    owner
        .bluetooth_policy
        .set_output_probe_for_test(move || Some(probe_playing.load(Ordering::SeqCst)));

    let release = record_utterance(&mut owner, capture_time());
    let _ = control(&mut owner, |reply| Command::Finish {
        at: release,
        tail: POST_RELEASE_TAIL,
        reply,
    });
    let t0 = Instant::now();
    owner.reconcile_input_at(t0);
    assert!(owner.input.is_open());

    playing.store(true, Ordering::SeqCst);
    owner.reconcile_input_at(t0 + Duration::from_secs(3));
    assert!(
        !owner.input.is_open(),
        "music starting during the burst window closes Bluetooth on the next poll"
    );
    assert!(!audio.is_open());
}

#[test]
fn bluetooth_closes_stream_before_resuming_paused_media() {
    let sequence: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let open_flag: Arc<Mutex<Option<DictationAudio>>> = Arc::new(Mutex::new(None));

    let env_seq = sequence.clone();
    let env_audio = open_flag.clone();
    let (resumed_tx, resumed_rx) = mpsc::sync_channel(1);
    let environment = RecordingEnvironmentController::for_test_behavior(
        RecordingAudioBehavior::PauseMedia,
        move |effect, _| {
            struct Guard {
                effect: Effect,
                seq: Arc<Mutex<Vec<&'static str>>>,
                audio: Arc<Mutex<Option<DictationAudio>>>,
                resumed: mpsc::SyncSender<()>,
            }
            impl Drop for Guard {
                fn drop(&mut self) {
                    if self.effect == Effect::Pause {
                        let bt_open = self
                            .audio
                            .lock()
                            .unwrap()
                            .as_ref()
                            .is_some_and(DictationAudio::is_open);
                        self.seq.lock().unwrap().push(if bt_open {
                            "resume_while_bt_open"
                        } else {
                            "resume_after_bt_closed"
                        });
                        let _ = self.resumed.send(());
                    }
                }
            }
            if effect == Effect::Pause {
                env_seq.lock().unwrap().push("pause_held");
            }
            Guard {
                effect,
                seq: env_seq.clone(),
                audio: env_audio.clone(),
                resumed: resumed_tx.clone(),
            }
        },
        |_| true,
    );

    let (mut owner, audio) = owner_with_transport(Transport::Bluetooth, true, environment);
    owner
        .bluetooth_policy
        .set_output_probe_for_test(|| Some(false));
    *open_flag.lock().unwrap() = Some(audio);

    let start_at = capture_time();
    assert!(control(&mut owner, |reply| Command::Start {
        at: start_at,
        kind: CaptureKind::Hotkey,
        partials: None,
        reply,
    }));
    owner.handle_input(RecoveringAudioInputEvent::Chunk {
        samples: vec![0.25; 19_200],
        captured_through: start_at + Duration::from_millis(400),
    });
    assert!(control(&mut owner, |reply| Command::BecomeIntentional {
        at: start_at + MINIMUM_HOLD_DURATION,
        reply,
    }));

    // Deliver the tail chunk only during Finish's drain_tail, proving Pause stays
    // held across drain_tail and resumes strictly after Bluetooth closes.
    let release_at = start_at + Duration::from_millis(500);
    owner.handle_input(RecoveringAudioInputEvent::Chunk {
        samples: vec![0.25; 19_200],
        captured_through: release_at + POST_RELEASE_TAIL + Duration::from_millis(40),
    });

    let finish = control(&mut owner, |reply| Command::Finish {
        at: release_at,
        tail: POST_RELEASE_TAIL,
        reply,
    });
    assert!(matches!(finish, Finish::Transcribe(_)));
    assert!(
        !owner.input.is_open(),
        "Bluetooth closed at 0 s on PauseMedia"
    );

    resumed_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("PauseMedia guard dropped");
    assert_eq!(
        *sequence.lock().unwrap(),
        vec!["pause_held", "resume_after_bt_closed"]
    );
}

#[test]
fn pause_media_setting_with_nothing_playing_keeps_twenty_second_bluetooth_burst() {
    let environment = RecordingEnvironmentController::for_test_behavior(
        RecordingAudioBehavior::PauseMedia,
        |_, _| (),
        |_| false,
    );
    let (mut owner, _audio) = owner_with_transport(Transport::Bluetooth, true, environment);
    owner
        .bluetooth_policy
        .set_output_probe_for_test(|| Some(false));

    let release = record_utterance(&mut owner, capture_time());
    let finish = control(&mut owner, |reply| Command::Finish {
        at: release,
        tail: POST_RELEASE_TAIL,
        reply,
    });
    assert!(matches!(finish, Finish::Transcribe(_)));
    assert!(
        owner.input.is_open(),
        "when PauseMedia found nothing playing, quiet Bluetooth still holds its 20 s burst"
    );
}

#[test]
fn built_in_and_usb_microphones_are_completely_unchanged() {
    for transport in [Transport::BuiltIn, Transport::Other, Transport::Virtual] {
        let environment = RecordingEnvironmentController::for_test_behavior(
            RecordingAudioBehavior::PauseMedia,
            |_, _| (),
            |_| true,
        );
        let (mut owner, audio) = owner_with_transport(transport, true, environment);
        owner
            .bluetooth_policy
            .set_output_probe_for_test(|| Some(true));

        assert!(!audio.is_bluetooth(), "{transport:?}");
        assert!(audio.is_open(), "{transport:?}");

        let release = record_utterance(&mut owner, capture_time());
        let finish = control(&mut owner, |reply| Command::Finish {
            at: release,
            tail: POST_RELEASE_TAIL,
            reply,
        });
        assert!(matches!(finish, Finish::Transcribe(_)));

        // Even with PauseMedia active, external audio playing, and 1 hour of
        // idle time, Built-In and USB microphones stay warm indefinitely!
        let t0 = Instant::now();
        for elapsed_secs in [0, 20, 60, 3_600] {
            owner.reconcile_input_at(t0 + Duration::from_secs(elapsed_secs));
            assert!(
                owner.input.is_open(),
                "{transport:?} closed at {elapsed_secs}s"
            );
            assert!(audio.is_open(), "{transport:?}");
        }

        // With release_while_idle + a 30-minute Labs linger window, non-Bluetooth
        // keeps the full 30-minute window rather than Bluetooth's 20 s cap.
        owner.release_while_idle = true;
        owner.linger.keep_open_for_test(Duration::from_secs(1_800));
        owner.reconcile_input_at(t0 + Duration::from_secs(3_600));
        owner.reconcile_input_at(t0 + Duration::from_secs(3_600 + 25));
        assert!(
            owner.input.is_open(),
            "{transport:?} was capped to Bluetooth's 20 s window"
        );
        owner.reconcile_input_at(t0 + Duration::from_secs(3_600 + 1_800));
        assert!(!owner.input.is_open(), "{transport:?}");
    }
}

#[test]
fn keep_bluetooth_mic_warm_lab_keeps_stream_warm_across_media_and_idle_hours() {
    // Startup with the lab on skips `closed_for_bluetooth`: the Bluetooth lookup
    // isn't even needed to park it closed.
    let lookup_called = Arc::new(AtomicBool::new(false));
    let flag = lookup_called.clone();
    let _ = open_initial_input_with(
        Some("Hex nonexistent Bluetooth test mic"),
        0,
        None,
        false,
        true,
        move |_, _| {
            flag.store(true, Ordering::SeqCst);
            Some("Wireless Headset".into())
        },
    );
    assert!(
        !lookup_called.load(Ordering::SeqCst),
        "startup with Keep Bluetooth microphone warm opens instead of parking closed"
    );

    // Runtime: even with PauseMedia active, external audio playing, and 1 hour of
    // idle time, Bluetooth stays warm and starts follow-up dictations in Recording
    // (`0 ms`) with zero start/stop codec switching.
    let environment = RecordingEnvironmentController::for_test_behavior(
        RecordingAudioBehavior::PauseMedia,
        |_, _| (),
        |_| true,
    );
    let (mut owner, audio) = owner_with_transport(Transport::Bluetooth, true, environment);
    owner.bluetooth_policy.set_keep_warm_for_test(Some(true));
    owner
        .bluetooth_policy
        .set_output_probe_for_test(|| Some(true));

    assert!(audio.is_bluetooth());
    assert!(audio.is_open());

    let t0_capture = capture_time();
    let release_1 = record_utterance(&mut owner, t0_capture);
    let finish_1 = control(&mut owner, |reply| Command::Finish {
        at: release_1,
        tail: POST_RELEASE_TAIL,
        reply,
    });
    assert!(matches!(finish_1, Finish::Transcribe(_)));

    let t0 = Instant::now();
    for elapsed_secs in [0, 20, 60, 3_600] {
        owner.reconcile_input_at(t0 + Duration::from_secs(elapsed_secs));
        assert!(
            owner.input.is_open(),
            "warm Bluetooth closed at {elapsed_secs}s"
        );
        assert!(audio.is_open());
    }

    let t1_capture = t0_capture + Duration::from_secs(3_600);
    assert!(control(&mut owner, |reply| Command::Start {
        at: t1_capture,
        kind: CaptureKind::Hotkey,
        partials: None,
        reply,
    }));
    assert!(
        matches!(owner.slot, CaptureSlot::Recording { .. }),
        "follow-up dictation starts immediately on the warm Bluetooth stream"
    );
    control(&mut owner, |reply| Command::Cancel { reply });

    // Turning the lab off at runtime returns to BluetoothPolicy: active output
    // closes the stream on the next poll.
    owner.bluetooth_policy.set_keep_warm_for_test(Some(false));
    owner.reconcile_input_at(t0 + Duration::from_secs(3_601));
    assert!(
        !owner.input.is_open(),
        "turning the lab off closes Bluetooth"
    );
    assert!(!audio.is_open());

    // Turning the lab back on while idle opens the closed Bluetooth stream via
    // plain `request_open` (not failure recovery) on the next reconcile pass.
    owner.bluetooth_policy.set_keep_warm_for_test(Some(true));
    owner.reconcile_input_at(t0 + Duration::from_secs(3_602));
    assert!(owner.input.is_opening());
    assert!(!audio.is_recovering());

    // Away (display asleep / locked / Mac asleep) alone — even without
    // `SetReleaseWhileIdle(true)` — releases the warm stream and keeps it
    // closed until the person returns.
    let (mut owner, audio) = owner_with_transport(
        Transport::Bluetooth,
        true,
        RecordingEnvironmentController::for_test(),
    );
    owner.bluetooth_policy.set_keep_warm_for_test(Some(true));
    assert!(owner.handle(Command::SetAway(true)));
    owner.reconcile_input_at(t0);
    assert!(!owner.input.is_open());
    assert!(!owner.input.is_active());
    assert!(!audio.is_open());
    owner.reconcile_input_at(t0 + Duration::from_secs(10));
    assert!(!owner.input.is_active(), "stays closed while away");

    assert!(owner.handle(Command::SetAway(false)));
    owner.reconcile_input_at(t0 + Duration::from_secs(11));
    assert!(
        owner.input.is_opening(),
        "returning from away warms Bluetooth back up"
    );
}

#[test]
fn keep_bluetooth_mic_warm_backs_off_cleanly_on_open_failed_instead_of_spinning() {
    use color_eyre::eyre::eyre;
    use std::sync::atomic::AtomicUsize;

    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_for_opener = attempts.clone();
    let mut input = RecoveringAudioInput::with_stream_opener_for_test(None, move || {
        attempts_for_opener.fetch_add(1, Ordering::SeqCst);
        Err(eyre!("AirPods are in their closed case"))
    });
    input.set_transport_for_test(Transport::Bluetooth);

    let (mut owner, audio) = Owner::new(
        input,
        "Wireless Headset".into(),
        RecordingEnvironmentController::for_test(),
        PendingInputEvents::default(),
        false,
        None,
        ListenerWake::default(),
    );
    owner.bluetooth_policy.set_keep_warm_for_test(Some(true));

    // Initial reconcile triggers a single policy open (`!is_recovering()`).
    owner.reconcile_input();
    assert!(owner.input.is_opening());
    assert!(!audio.is_recovering());

    // Wait for the background opener thread to fail, then pump `recv_timeout`
    // + `handle_input` + `reconcile_input` across several 5 ms ticks (< 250 ms
    // initial backoff). Zero extra opener threads may spawn during backoff!
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let ev = owner.input.recv_timeout(Duration::from_millis(5), true);
        let failed = matches!(ev, RecoveringAudioInputEvent::OpenFailed(_));
        owner.handle_input(ev);
        owner.reconcile_input();
        if failed {
            break;
        }
        assert!(Instant::now() < deadline, "opener did not complete");
    }

    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    assert!(
        owner.input.is_recovering() && audio.is_recovering(),
        "OpenFailed transitions warm Bluetooth into backed-off recovery"
    );
    assert!(!owner.input.is_opening());

    // Tight idle passes inside the 250 ms backoff window spawn zero new opens.
    for _ in 0..5 {
        let ev = owner.input.recv_timeout(Duration::ZERO, true);
        owner.handle_input(ev);
        owner.reconcile_input();
    }
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "zero-backoff reopen storm regressed"
    );

    // Turning the lab off while backed off immediately clears recovery without
    // arming a 20 s burst window on a stream that never opened.
    owner.bluetooth_policy.set_keep_warm_for_test(Some(false));
    owner.reconcile_input();
    assert!(!owner.input.is_active());
    assert!(!audio.is_recovering());
}

#[test]
fn live_runtime_toggle_wakes_parked_dictation_audio_worker_immediately() {
    let mut input = RecoveringAudioInput::with_stream_opener_for_test(None, move || {
        let (mut stream, samples) = AudioInput::channel_for_test();
        std::mem::forget(samples);
        stream.device_name = "AirPods Pro".into();
        stream.transport = Transport::Bluetooth;
        Ok(Opened::Input(Box::new(stream)))
    });
    input.set_transport_for_test(Transport::Bluetooth);

    let base_labs = crate::app_settings::LabsSettings::default();
    crate::labs::apply(&base_labs);

    let audio = DictationAudio::with_input(
        input,
        "AirPods Pro".into(),
        RecordingEnvironmentController::for_test(),
        PendingInputEvents::default(),
        false,
        None,
        ListenerWake::default(),
    )
    .unwrap();
    assert!(!audio.is_open());

    // Give `Owner::run` a moment to park inside `self.commands.recv()`.
    std::thread::sleep(Duration::from_millis(20));
    assert!(!audio.is_open());

    // Flipping `labs.keep_bluetooth_mic_warm` at runtime via `labs::apply`
    // sends `Command::ReconcilePolicy`, waking `Owner::run` immediately.
    let mut warm_labs = base_labs.clone();
    warm_labs.keep_bluetooth_mic_warm = true;
    crate::labs::apply(&warm_labs);

    let deadline = Instant::now() + Duration::from_secs(2);
    while !audio.is_open() {
        assert!(
            Instant::now() < deadline,
            "DictationAudio stayed parked after toggling KeepBluetoothMicWarm on"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(audio.device_name(), "AirPods Pro");

    // Flipping it back off wakes and closes once output is running or idle window passes;
    // restore process-wide Labs defaults before returning.
    crate::labs::apply(&base_labs);
    drop(audio);
}

#[test]
fn release_while_idle_with_keep_bluetooth_mic_warm_closes_before_resuming_paused_media() {
    let sequence: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let open_flag: Arc<Mutex<Option<DictationAudio>>> = Arc::new(Mutex::new(None));

    let env_seq = sequence.clone();
    let env_audio = open_flag.clone();
    let (resumed_tx, resumed_rx) = mpsc::sync_channel(1);
    let environment = RecordingEnvironmentController::for_test_behavior(
        RecordingAudioBehavior::PauseMedia,
        move |effect, _| {
            struct Guard {
                effect: Effect,
                seq: Arc<Mutex<Vec<&'static str>>>,
                audio: Arc<Mutex<Option<DictationAudio>>>,
                resumed: mpsc::SyncSender<()>,
            }
            impl Drop for Guard {
                fn drop(&mut self) {
                    if self.effect == Effect::Pause {
                        let bt_open = self
                            .audio
                            .lock()
                            .unwrap()
                            .as_ref()
                            .is_some_and(DictationAudio::is_open);
                        self.seq.lock().unwrap().push(if bt_open {
                            "resume_while_bt_open"
                        } else {
                            "resume_after_bt_closed"
                        });
                        let _ = self.resumed.send(());
                    }
                }
            }
            if effect == Effect::Pause {
                env_seq.lock().unwrap().push("pause_held");
            }
            Guard {
                effect,
                seq: env_seq.clone(),
                audio: env_audio.clone(),
                resumed: resumed_tx.clone(),
            }
        },
        |_| true,
    );

    let (mut owner, audio) = owner_with_transport(Transport::Bluetooth, true, environment);
    owner.release_while_idle = true;
    owner.bluetooth_policy.set_keep_warm_for_test(Some(true));
    owner
        .bluetooth_policy
        .set_output_probe_for_test(|| Some(false));
    *open_flag.lock().unwrap() = Some(audio);

    let release = record_utterance(&mut owner, capture_time());
    let finish = control(&mut owner, |reply| Command::Finish {
        at: release,
        tail: POST_RELEASE_TAIL,
        reply,
    });
    assert!(matches!(finish, Finish::Transcribe(_)));
    assert!(!owner.input.is_open());

    resumed_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("PauseMedia guard dropped");
    assert_eq!(
        *sequence.lock().unwrap(),
        vec!["pause_held", "resume_after_bt_closed"]
    );
}
