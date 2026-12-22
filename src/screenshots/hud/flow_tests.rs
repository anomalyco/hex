#![allow(unused_imports, clippy::unwrap_used)]

use super::controller::HudController;
use super::settings::{HudSettings, STOP_DEBOUNCE_NS};
use super::state::*;
use super::support_tests::*;
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind};
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_DEFAULT, HudAck, HudAckBody, HudAction, HudCameraFrame, HudCommand, HudCommandBody,
    HudCommandKind, HudDevice, HudDisplay, HudEffects, HudError, HudInputChannel, HudLevelFrame,
    HudMeterChannel, HudMeterLevel, HudOption, HudPhase, HudPreviewConfig, HudSelection, HudStatus,
    HudVisibility, HudWindow,
};

#[test]
fn preview_config_change_bumps_generation_and_fences_old_ack_and_frames() {
    let (mut controller, opened) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let first = command(&opened, HudCommandKind::Preview).clone();
    let epoch_before = controller.epoch().unwrap();
    let old_frame = HudStatus::Levels(HudLevelFrame {
        session_id: epoch_before.session_id,
        generation: epoch_before.generation,
        channel: HudMeterChannel::Microphone,
        peaks: [0.5; 5],
        host_ns: 10,
    });
    let _ = controller.handle_status(old_frame, T0);
    assert!(controller.snapshot().unwrap().meters.microphone.is_some());

    let out = controller.handle_action(
        HudAction::Device(HudDevice::Microphone("Studio Display Microphone".into())),
        T0,
    );
    let next = command(&out, HudCommandKind::Preview).clone();
    assert!(next.generation > first.generation);
    assert_eq!(
        next.body,
        HudCommandBody::Preview(HudPreviewConfig {
            microphone: "Studio Display Microphone".into(),
            system_audio: false,
            camera: None,
        })
    );
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Persist(HudPreference::Microphone(_))))
    );
    let old_ack = controller.handle_ack(ok(&first, HudAckBody::Preview), T0);
    assert!(old_ack.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().cmd_id,
        next.cmd_id
    );
    let old_frame_again = controller.handle_status(
        HudStatus::Levels(HudLevelFrame {
            session_id: epoch_before.session_id,
            generation: epoch_before.generation,
            channel: HudMeterChannel::Microphone,
            peaks: [0.9; 5],
            host_ns: 20,
        }),
        T0,
    );
    assert!(old_frame_again.is_empty());
    assert_eq!(
        controller
            .snapshot()
            .unwrap()
            .meters
            .microphone
            .unwrap()
            .peaks[0],
        0.5
    );
    let ack_out = controller.handle_ack(ok(&next, HudAckBody::Preview), T0);
    assert!(ack_out.is_empty());
    assert!(controller.snapshot().unwrap().pending_cmd.is_none());
    let frame = HudStatus::Levels(HudLevelFrame {
        session_id: epoch_before.session_id,
        generation: next.generation,
        channel: HudMeterChannel::Microphone,
        peaks: [0.7; 5],
        host_ns: 30,
    });
    let _ = controller.handle_status(frame, T0);
    assert_eq!(
        controller
            .snapshot()
            .unwrap()
            .meters
            .microphone
            .unwrap()
            .peaks[0],
        0.7
    );
}

#[test]
fn camera_preview_failure_is_a_visible_fenced_notice() {
    let mut controller = HudController::default();
    let _ = controller.set_availability(availability(), T0);
    let _ = controller.set_environment(environment());
    let _ = controller.set_camera_catalog(
        HudCameraCatalog {
            cameras: vec!["cam-a".into()],
            labels: vec!["Studio camera".into()],
            available: true,
            authorized: true,
        },
        T0,
    );
    let _ = controller.apply_settings(
        HudSettings {
            camera: "cam-a".into(),
            ..HudSettings::default()
        },
        T0,
    );
    let _ = controller.open(request(RecordKind::Area, area()), T0);
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    let preview = command(&out, HudCommandKind::Preview).clone();
    assert_eq!(
        preview.body,
        HudCommandBody::Preview(HudPreviewConfig {
            microphone: RECORD_MICROPHONE_DEFAULT.into(),
            system_audio: false,
            camera: Some("cam-a".into()),
        })
    );
    assert!(controller.snapshot().unwrap().devices.camera_on);
    let out = controller.handle_status(
        HudStatus::Input {
            session_id: preview.session_id,
            generation: preview.generation,
            channel: HudInputChannel::Camera,
            on: false,
            reason: Some(ERR_CAMERA_ACCESS_DENIED),
        },
        T0 + 1,
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.devices.camera, "cam-a");
    assert!(!snapshot.devices.camera_on);
    assert!(!snapshot.devices.camera_available);
    assert_eq!(snapshot.status, Some(ERR_CAMERA_ACCESS_DENIED));
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::InputFailed {
            channel: HudInputChannel::Camera,
            error,
            ..
        } if error == &ERR_CAMERA_ACCESS_DENIED
    )));
    let epoch = controller.epoch().unwrap();
    assert!(
        controller
            .handle_status(
                HudStatus::Input {
                    session_id: epoch.session_id,
                    generation: epoch.generation - 1,
                    channel: HudInputChannel::Camera,
                    on: true,
                    reason: None,
                },
                T0 + 2,
            )
            .is_empty()
    );
    let snapshot = controller.snapshot().unwrap();
    assert!(!snapshot.devices.camera_on);
    assert!(!snapshot.devices.camera_available);
}

#[test]
fn settings_update_setup_but_never_mutate_an_active_recording() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = controller.handle_action(HudAction::ClickHighlights(true), T0);
    let _ = controller.handle_action(HudAction::Keystrokes(true), T0);
    let updated = HudSettings {
        show_clicks: false,
        show_shortcuts: true,
        target: RecordKind::Screen,
        options: crate::rune_ui::capture_capsule::hud::contract::HudOptions {
            fps: 30,
            ..Default::default()
        },
        microphone: "Studio Display Microphone".into(),
        system_audio: true,
        camera: CAMERA_DEFAULT.into(),
        camera_frame: HudCameraFrame::Circle,
    };
    let out = controller.apply_settings(updated.clone(), T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.target, RecordKind::Screen);
    assert_eq!(snapshot.selection.frame, display().frame);
    assert!(!snapshot.effects.clicks);
    assert!(snapshot.effects.keys);
    assert_eq!(snapshot.options.fps, 30);
    assert_eq!(snapshot.devices.microphone, "Studio Display Microphone");
    assert!(snapshot.devices.system_audio);
    assert_camera_default_off(snapshot);
    assert!(
        out.commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::Preview)
    );
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::VisibilityChanged { .. }))
    );
    // Echo of the same settings is a no-op.
    let epoch = controller.epoch().unwrap();
    let echo = controller.apply_settings(updated.clone(), T0);
    assert!(echo.is_empty());
    assert_eq!(controller.epoch().unwrap(), epoch);

    let _ = controller.handle_action(HudAction::ShowClicks(true), T0);
    let _ = controller.handle_action(HudAction::ClickHighlights(true), T0);
    assert!(controller.snapshot().unwrap().effects.clicks);
    let (start, _) = start_recording(&mut controller, T0);
    let before = controller.snapshot().unwrap().clone();
    let during = HudSettings {
        show_clicks: false,
        show_shortcuts: true,
        target: RecordKind::Area,
        options: crate::rune_ui::capture_capsule::hud::contract::HudOptions::default(),
        microphone: "None".into(),
        system_audio: false,
        camera: CAMERA_DEFAULT.into(),
        camera_frame: HudCameraFrame::Circle,
    };
    let out = controller.apply_settings(during.clone(), T0);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(snapshot.target, before.target);
    assert_eq!(snapshot.selection, before.selection);
    assert_eq!(snapshot.options, before.options);
    assert_eq!(snapshot.devices, before.devices);
    assert_eq!(snapshot.timer_start_host_ns, before.timer_start_host_ns);
    assert!(!snapshot.effects.clicks, "hiding disables the effect");
    assert!(!snapshot.visibility.show_clicks);
    assert_eq!(snapshot.pending_cmd, None);
    assert_eq!(start.session_id, snapshot.session_id);
    assert_camera_default_off(snapshot);
    // Showing again never re-enables the session effect.
    let shown = HudSettings {
        show_clicks: true,
        ..during
    };
    let _ = controller.apply_settings(shown, T0);
    assert!(!controller.snapshot().unwrap().effects.clicks);
    assert!(controller.snapshot().unwrap().visibility.show_clicks);
    assert_camera_default_off(controller.snapshot().unwrap());
}

#[test]
fn discard_confirm_flow_returns_setup_with_same_valid_selection_devices_and_effects_off() {
    let settings = HudSettings {
        system_audio: true,
        ..HudSettings::default()
    };
    let (mut controller, _) = setup(
        settings,
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = controller.handle_action(HudAction::ClickHighlights(true), T0);
    let _ = controller.handle_action(HudAction::ShowShortcuts(false), T0);
    let old_epoch = controller.epoch().unwrap();
    let (_, _) = start_recording(&mut controller, T0);
    let _ = controller.handle_action(HudAction::Draw(true), T0);
    assert!(controller.snapshot().unwrap().effects.draw);
    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    assert!(controller.snapshot().unwrap().confirming_discard);
    let _ = controller.handle_action(HudAction::Keep, T0);
    assert!(!controller.snapshot().unwrap().confirming_discard);
    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let before = controller.snapshot().unwrap().clone();
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(snapshot.timer_start_host_ns, Some(START_NS));
    assert!(snapshot.confirming_discard);

    let out = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0 + 500);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert!(snapshot.session_id > old_epoch.session_id);
    assert_eq!(snapshot.selection, before.selection);
    assert_eq!(snapshot.target, before.target);
    assert_eq!(snapshot.devices, before.devices);
    assert_eq!(snapshot.options, before.options);
    assert_eq!(snapshot.visibility, before.visibility);
    assert_eq!(snapshot.effects, HudEffects::default());
    assert_eq!(snapshot.timer_start_host_ns, None);
    assert_eq!(snapshot.meters, Default::default());
    assert!(!snapshot.confirming_discard);
    assert_eq!(snapshot.status, None);
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Preview);
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::SessionReset { session_id, .. } if *session_id == snapshot.session_id
    )));
    let preview = command(&out, HudCommandKind::Preview);
    assert_eq!(preview.session_id, snapshot.session_id);
    assert!(preview.generation > old_epoch.generation);
    assert!(
        out.commands
            .iter()
            .all(|command| command.session_id == snapshot.session_id)
    );
    assert_eq!(snapshot.elapsed_seconds(T0 + 1_000), None);
    assert_camera_default_off(snapshot);
}

#[test]
fn discard_falls_back_to_nearest_valid_selection_with_notice() {
    let moved = window(7, [200.0, 150.0, 500.0, 300.0]);
    let mut env = environment();
    env.windows = vec![moved.clone()];
    let selection = HudSelection::window(display(), moved);
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        env,
        RecordKind::Window,
        selection,
    );
    let _ = start_recording(&mut controller, T0);
    let mut changed_env = environment();
    changed_env.windows = vec![window(7, [300.0, 200.0, 600.0, 320.0])];
    let ignored = controller.set_environment(changed_env.clone());
    assert!(ignored.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().selection.frame,
        [200.0, 150.0, 500.0, 300.0]
    );

    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let out = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.target, RecordKind::Window);
    assert_eq!(snapshot.selection.window.as_ref().unwrap().id, 7);
    assert_eq!(snapshot.selection.frame, [300.0, 200.0, 600.0, 320.0]);
    assert_eq!(snapshot.status, Some(ERR_SELECTION_FALLBACK));
    assert!(
        out.commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::Preview)
    );

    let selection = HudSelection::window(display(), window(9, [200.0, 150.0, 500.0, 300.0]));
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Window,
        selection,
    );
    let _ = start_recording(&mut controller, T0);
    let mut closed_env = environment();
    closed_env.windows = vec![window(0, [0.0, 0.0, 10.0, 10.0])];
    let _ = controller.set_environment(closed_env);
    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let _ = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.target, RecordKind::Area);
    assert!(snapshot.selection.window.is_none());
    assert!(snapshot.selection.valid_for(RecordKind::Area));
    assert_eq!(snapshot.selection.frame, [200.0, 150.0, 500.0, 300.0]);
    assert_eq!(snapshot.status, Some(ERR_SELECTION_FALLBACK));
}

#[test]
fn discard_failure_keeps_recording_and_requires_confirmation() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let ignored = controller.handle_action(HudAction::ConfirmDiscard, T0);
    assert!(ignored.commands.is_empty());
    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let failure = HudError::new("discard_failed", "Could not discard the recording");
    let out = controller.handle_ack(err(&discard, failure.clone()), T0);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(snapshot.timer_start_host_ns, Some(START_NS));
    assert_eq!(snapshot.status, Some(failure));
    assert!(!snapshot.confirming_discard);
    assert!(snapshot.pending_cmd.is_none());
}

#[test]
fn finish_and_hotkey_stop_have_debounce_error_continuity_and_close_scope() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let mut idle = HudController::default();
    assert_eq!(idle.press_record_hotkey(T0).outcome, HudHotkeyOutcome::Open);
    assert_eq!(
        controller.press_record_hotkey(T0).outcome,
        HudHotkeyOutcome::AlreadyOpen
    );
    let _ = start_recording(&mut controller, T0);

    let debounced = controller.press_record_hotkey(START_NS + STOP_DEBOUNCE_NS - 1);
    assert_eq!(debounced.outcome, HudHotkeyOutcome::Debounced);
    assert!(debounced.output.commands.is_empty());
    let stop = controller.press_record_hotkey(START_NS + STOP_DEBOUNCE_NS);
    assert_eq!(stop.outcome, HudHotkeyOutcome::Finish);
    let finish = command(&stop.output, HudCommandKind::Finish).clone();
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    assert_eq!(
        controller
            .press_record_hotkey(START_NS + STOP_DEBOUNCE_NS + 100)
            .outcome,
        HudHotkeyOutcome::Busy
    );

    let failure = HudError::new("finish_failed", "Could not finish the recording");
    let out = controller.handle_ack(err(&finish, failure.clone()), START_NS);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(snapshot.timer_start_host_ns, Some(START_NS));
    assert_eq!(snapshot.status, Some(failure));
    assert!(snapshot.pending_cmd.is_none());

    let retry = controller.press_record_hotkey(START_NS + STOP_DEBOUNCE_NS + 200);
    assert_eq!(retry.outcome, HudHotkeyOutcome::Finish);
    let finish = command(&retry.output, HudCommandKind::Finish).clone();
    let session_id = finish.session_id;
    let out = controller.handle_ack(ok(&finish, HudAckBody::Finished), START_NS + 1_000);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Processing);
    assert!(snapshot.pending_cmd.is_none());
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::RecordingFinished {
            session_id: finished,
            ..
        } if *finished == session_id
    )));
    assert!(!out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::Finished,
            ..
        }
    )));

    let closed = controller.finish_delivery(session_id, Ok(()));
    assert!(controller.snapshot().is_none());
    assert!(closed.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::Finished,
            session_id: closed_id,
        } if *closed_id == session_id
    )));

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let out = controller.handle_action(HudAction::Finish, T0);
    let finish = command(&out, HudCommandKind::Finish).clone();
    assert!(
        controller
            .handle_action(HudAction::Finish, T0)
            .commands
            .is_empty()
    );
    let session_id = finish.session_id;
    let _ = controller.handle_ack(ok(&finish, HudAckBody::Finished), T0);
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    let _ = controller.finish_delivery(session_id, Ok(()));
    assert!(controller.snapshot().is_none());
}

#[test]
fn stop_ack_and_delivery_failure_are_distinct() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let session_id = controller.snapshot().unwrap().session_id;
    let out = controller.handle_action(HudAction::Finish, T0);
    let finish = command(&out, HudCommandKind::Finish).clone();
    let stopped = controller.handle_ack(ok(&finish, HudAckBody::Finished), T0);
    assert!(stopped.commands.is_empty());
    assert!(
        stopped
            .effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::RecordingFinished { .. }))
    );
    assert!(
        !stopped
            .effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Closed { .. }))
    );
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    assert!(controller.snapshot().unwrap().pending_cmd.is_none());

    let delivered = controller.finish_delivery(session_id, Ok(()));
    assert!(delivered.commands.is_empty());
    assert!(delivered.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::Finished,
            session_id: closed,
        } if *closed == session_id
    )));
    assert!(
        !delivered
            .effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::DeliveryFailed { .. }))
    );
    assert!(controller.snapshot().is_none());

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let session_id = controller.snapshot().unwrap().session_id;
    let out = controller.handle_action(HudAction::Finish, T0);
    let finish = command(&out, HudCommandKind::Finish).clone();
    let _ = controller.handle_ack(ok(&finish, HudAckBody::Finished), T0);
    let delivery_error = HudError::new("delivery_failed", "Could not save the recording");
    let failed = controller.finish_delivery(session_id, Err(delivery_error.clone()));
    assert!(failed.commands.is_empty());
    assert!(failed.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::Finished,
            session_id: closed,
        } if *closed == session_id
    )));
    assert!(failed.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::DeliveryFailed {
            session_id: failed_id,
            error,
        } if *failed_id == session_id && *error == delivery_error
    )));
    assert!(controller.snapshot().is_none());

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let before = controller.snapshot().unwrap().clone();
    let out = controller.finish_delivery(before.session_id + 100, Ok(()));
    assert!(out.commands.is_empty());
    assert!(out.effects.is_empty());
    assert_eq!(controller.snapshot().unwrap(), &before);
}

#[test]
fn mid_take_worker_failure_returns_to_setup_with_error_and_fresh_epoch() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let old_epoch = controller.epoch().unwrap();
    let toggle =
        controller.handle_action(HudAction::Tile(HudInputChannel::SystemAudio), START_NS + 1);
    assert!(
        toggle
            .commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::SetInput(HudInputChannel::SystemAudio))
    );
    assert_eq!(
        controller.pending_command().map(|command| command.kind()),
        Some(HudCommandKind::SetInput(HudInputChannel::SystemAudio))
    );
    let failure = HudError::new("recording_stopped", "The recording stopped");
    let out = controller.handle_status(
        HudStatus::Failed {
            session_id: old_epoch.session_id,
            generation: old_epoch.generation,
            error: failure.clone(),
        },
        START_NS + 2,
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.status, Some(failure.clone()));
    assert!(snapshot.session_id > old_epoch.session_id);
    let epoch = controller.epoch().unwrap();
    assert_eq!(epoch.session_id, snapshot.session_id);
    assert_ne!(epoch.generation, old_epoch.generation);
    assert_eq!(snapshot.timer_start_host_ns, None);
    assert_eq!(snapshot.effects, HudEffects::default());
    assert!(!snapshot.confirming_discard);
    assert_eq!(
        snapshot.pending_cmd.map(|pending| pending.kind),
        Some(HudCommandKind::Preview)
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::WorkerFailed {
            session_id,
            generation,
            error,
        } if *session_id == old_epoch.session_id
            && *generation == old_epoch.generation
            && *error == failure
    )));
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::SessionReset { session_id, .. } if *session_id == snapshot.session_id
    )));
    let preview = command(&out, HudCommandKind::Preview);
    assert_eq!(preview.session_id, snapshot.session_id);
    assert!(preview.generation > old_epoch.generation);
    assert!(
        out.commands
            .iter()
            .all(|command| command.session_id == snapshot.session_id)
    );
}
