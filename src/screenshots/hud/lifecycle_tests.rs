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
fn permission_resume_uses_latest_request_and_denial_never_opens() {
    let mut controller = HudController::default();
    controller.await_permission(HudOpenRequest {
        entry: HudEntry::Toolbar,
        target: RecordKind::Area,
        selection: area(),
    });
    let latest_settings = HudSettings {
        show_clicks: false,
        microphone: "Studio Display Microphone".into(),
        system_audio: true,
        ..HudSettings::default()
    };
    let _ = controller.apply_settings(latest_settings, T0);
    let _ = controller.set_availability(availability(), T0);
    controller.await_permission(HudOpenRequest {
        entry: HudEntry::Unified,
        target: RecordKind::Screen,
        selection: full(),
    });
    assert_eq!(controller.pending_permission().unwrap().selection, full());

    let denied = controller.permission_resolved(false, T0);
    assert!(denied.commands.is_empty());
    assert!(
        denied
            .effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::PermissionDenied))
    );
    assert!(controller.snapshot().is_none());

    controller.await_permission(HudOpenRequest {
        entry: HudEntry::Toolbar,
        target: RecordKind::Area,
        selection: area(),
    });
    controller.await_permission(HudOpenRequest {
        entry: HudEntry::Unified,
        target: RecordKind::Screen,
        selection: full(),
    });
    let out = controller.permission_resolved(true, T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.target, RecordKind::Screen);
    assert_eq!(snapshot.selection, full());
    assert!(!snapshot.visibility.show_clicks);
    assert!(snapshot.devices.system_audio);
    assert_eq!(
        snapshot.devices.microphones,
        vec!["Studio Display Microphone".to_owned()]
    );
    assert_camera_default_off(snapshot);
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Preview);
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::SessionOpened {
            entry: HudEntry::PermissionResume,
            ..
        }
    )));
    assert!(controller.pending_permission().is_none());
    assert!(controller.permission_resolved(true, T0).is_empty());
}

#[test]
fn availability_and_environment_updates_reconcile_setup_and_respect_recording() {
    let settings = HudSettings {
        system_audio: true,
        ..HudSettings::default()
    };
    let mut no_audio = availability();
    no_audio.system_audio_available = false;
    let (mut controller, opened) =
        setup(settings, no_audio, environment(), RecordKind::Area, area());
    let snapshot = controller.snapshot().unwrap();
    assert!(!snapshot.devices.system_audio);
    assert!(!snapshot.devices.system_audio_available);
    assert_camera_default_off(snapshot);
    assert_eq!(
        command(&opened, HudCommandKind::Preview).body,
        HudCommandBody::Preview(HudPreviewConfig {
            microphone: RECORD_MICROPHONE_DEFAULT.into(),
            system_audio: false,
            camera: None,
        })
    );

    let out = controller.handle_action(HudAction::Tile(HudInputChannel::SystemAudio), T0);
    assert!(out.commands.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().status,
        Some(ERR_SYSTEM_AUDIO_UNAVAILABLE)
    );
    let out = controller.set_availability(availability(), T0);
    let snapshot = controller.snapshot().unwrap();
    assert!(snapshot.devices.system_audio);
    assert_camera_default_off(snapshot);
    let preview = command(&out, HudCommandKind::Preview);
    assert_eq!(
        preview.body,
        HudCommandBody::Preview(HudPreviewConfig {
            microphone: RECORD_MICROPHONE_DEFAULT.into(),
            system_audio: true,
            camera: None,
        })
    );
    assert!(
        out.effects
            .iter()
            .all(|effect| !matches!(effect, HudEffect::Persist(_)))
    );

    let mut changed = availability();
    changed.microphones = vec!["USB Mic".into()];
    let out = controller.set_availability(changed, T0);
    assert!(out.commands.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().devices.microphones,
        vec!["USB Mic".to_owned()]
    );
    assert_camera_default_off(controller.snapshot().unwrap());

    let mut resized = environment();
    resized.displays[0].frame = [0.0, 0.0, 400.0, 300.0];
    let out = controller.set_environment(resized);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.selection.frame, [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(snapshot.status, Some(ERR_SELECTION_FALLBACK));

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let before = controller.snapshot().unwrap().clone();
    let mut changed = availability();
    changed.microphones.clear();
    changed.system_audio_available = false;
    let out = controller.set_availability(changed, T0);
    assert!(out.commands.is_empty());
    let mut env = environment();
    env.displays[0].frame = [0.0, 0.0, 800.0, 600.0];
    let out = controller.set_environment(env);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(snapshot.selection, before.selection);
    assert_eq!(snapshot.devices, before.devices);
    assert_eq!(snapshot.timer_start_host_ns, before.timer_start_host_ns);
    assert_camera_default_off(snapshot);
}

#[test]
fn empty_area_survives_refresh_and_requires_a_valid_drag_before_start() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        HudSelection::empty_area(display()),
    );
    let mut env = environment();
    env.displays[0].frame = [-800.0, 0.0, 800.0, 600.0];
    let display = env.displays[0];
    let _ = controller.set_environment(env);
    let _ = controller.apply_settings(
        HudSettings {
            target: RecordKind::Screen,
            ..HudSettings::default()
        },
        T0,
    );
    for action in [
        HudAction::Area([-700.0, 30.0, 47.0, 180.0]),
        HudAction::Dimension {
            width: 100.0,
            height: 120.0,
        },
        HudAction::Start,
    ] {
        let out = controller.handle_action(action, T0);
        assert!(out.commands.is_empty());
        let hud = controller.snapshot().unwrap();
        assert_eq!(hud.target, RecordKind::Area);
        assert_eq!(hud.selection, HudSelection::empty_area(display));
    }
    let frame = [-700.0, 30.0, 48.0, 180.0];
    let _ = controller.handle_action(HudAction::Area(frame), T0);
    let (command, _) = start_recording(&mut controller, T0);
    let HudCommandBody::Start(spec) = command.body else {
        unreachable!();
    };
    assert_eq!(spec.selection, HudSelection::area(display, frame));
}

#[test]
fn selection_actions_validate_clamp_targets_and_persist_kind_and_camera_frame() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.handle_action(HudAction::Area([-50.0, -20.0, 10_000.0, 10_000.0]), T0);
    assert!(out.commands.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().selection,
        HudSelection::area(display(), [0.0, 0.0, 1440.0, 900.0])
    );
    let before = controller.snapshot().unwrap().selection.clone();
    let out = controller.handle_action(
        HudAction::Dimension {
            width: 0.0,
            height: 100.0,
        },
        T0,
    );
    assert!(out.commands.is_empty());
    assert_eq!(controller.snapshot().unwrap().selection, before);
    let _ = controller.handle_action(
        HudAction::Dimension {
            width: 10.0,
            height: 9999.0,
        },
        T0,
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.selection.frame, [0.0, 0.0, 48.0, 900.0]);
    assert_eq!(snapshot.target, RecordKind::Area);

    let win = window(7, [300.0, 200.0, 400.0, 250.0]);
    let out = controller.handle_action(HudAction::Window(win.clone()), T0);
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::RecordKind(RecordKind::Window))
    )));
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.target, RecordKind::Window);
    assert_eq!(snapshot.selection.window.as_ref().unwrap().id, 7);
    assert!(snapshot.selection.valid_for(RecordKind::Window));
    let invalid =
        controller.handle_action(HudAction::Window(window(0, [0.0, 0.0, 10.0, 10.0])), T0);
    assert!(invalid.commands.is_empty());
    assert_eq!(
        controller
            .snapshot()
            .unwrap()
            .selection
            .window
            .as_ref()
            .unwrap()
            .id,
        7
    );

    let out = controller.handle_action(HudAction::Target(RecordKind::Screen), T0);
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::RecordKind(RecordKind::Screen))
    )));
    assert_eq!(controller.snapshot().unwrap().selection, full());
    let _ = controller.handle_action(HudAction::Target(RecordKind::Area), T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.target, RecordKind::Area);
    assert!(snapshot.selection.valid_for(RecordKind::Area));
    assert!(snapshot.selection.window.is_none());

    let out = controller.handle_action(HudAction::Option(HudOption::Fps(30)), T0);
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::Video(HudOption::Fps(30)))
    )));
    let out = controller.handle_action(
        HudAction::Option(HudOption::CameraFrame(HudCameraFrame::Square)),
        T0,
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::Video(HudOption::CameraFrame(
            HudCameraFrame::Square
        )))
    )));
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.options.fps, 30);
    assert_eq!(snapshot.camera_frame, HudCameraFrame::Square);
    assert_eq!(snapshot.devices.camera, CAMERA_DEFAULT);
    assert!(!snapshot.devices.camera_on);
    assert!(!snapshot.devices.camera_available);
}

#[test]
fn transport_failures_and_stale_statuses_are_terminal_and_never_silent() {
    let (mut controller, opened) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let preview = command(&opened, HudCommandKind::Preview).clone();
    let failure = HudError::new("queue_closed", "The recording input did not respond");
    let out = controller.transport_failed(preview.cmd_id, failure.clone(), T0);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.status, Some(failure.clone()));
    assert!(snapshot.pending_cmd.is_none());
    assert!(
        controller
            .transport_failed(preview.cmd_id, failure, T0)
            .is_empty()
    );

    let _ = controller.handle_action(
        HudAction::Device(HudDevice::Microphone("Studio Display Microphone".into())),
        T0,
    );
    let pending = controller.pending_command().cloned().unwrap();
    assert_eq!(pending.kind(), HudCommandKind::Preview);
    let stale = HudStatus::Failed {
        session_id: pending.session_id,
        generation: pending.generation - 1,
        error: HudError::new("stale", "Stale failure"),
    };
    assert!(controller.handle_status(stale, T0).is_empty());
    assert!(controller.snapshot().unwrap().pending_cmd.is_some());
    let current = HudStatus::Failed {
        session_id: pending.session_id,
        generation: pending.generation,
        error: HudError::new("worker_stopped", "The recording input stopped"),
    };
    let out = controller.handle_status(current, T0);
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::WorkerFailed { .. }))
    );
    assert!(controller.snapshot().unwrap().pending_cmd.is_some());
}

#[test]
fn close_setup_and_open_never_replace_or_stop_an_active_recording() {
    let (mut controller, opened) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let old = &opened.commands[0];
    let closed = controller.close_setup(T0);
    assert_eq!(closed.commands.len(), 1);
    assert_eq!(closed.commands[0].kind(), HudCommandKind::StopPreview);
    assert_eq!(closed.commands[0].session_id, old.session_id);
    assert!(closed.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::SetupClosed,
            ..
        }
    )));
    assert!(controller.snapshot().is_none());
    assert!(controller.close_setup(T0).is_empty());

    let (mut controller, opened) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let replaced = controller.open(
        HudOpenRequest {
            entry: HudEntry::Unified,
            target: RecordKind::Screen,
            selection: full(),
        },
        T0,
    );
    assert_eq!(replaced.commands.len(), 2);
    assert_eq!(replaced.commands[0].kind(), HudCommandKind::StopPreview);
    assert_eq!(replaced.commands[1].kind(), HudCommandKind::Preview);
    assert_ne!(
        replaced.commands[1].session_id,
        opened.commands[0].session_id
    );
    let active_id = controller.snapshot().unwrap().session_id;

    let _ = start_recording(&mut controller, T0);
    let before = controller.snapshot().unwrap().clone();
    let refused_open = controller.open(
        HudOpenRequest {
            entry: HudEntry::Toolbar,
            target: RecordKind::Area,
            selection: area(),
        },
        T0,
    );
    assert!(refused_open.is_empty());
    assert!(controller.close_setup(T0).is_empty());
    assert!(
        controller
            .handle_action(HudAction::Start, T0)
            .commands
            .is_empty()
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.session_id, active_id);
    assert_eq!(snapshot, &before);
}

#[test]
fn pending_start_keeps_in_flight_state_stable_against_settings_and_permission() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.handle_action(HudAction::Start, T0);
    let start = out.commands[1].clone();
    let updated = HudSettings {
        show_clicks: false,
        ..HudSettings::default()
    };
    let out = controller.apply_settings(updated, T0);
    assert!(out.commands.is_empty());
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::VisibilityChanged { .. }))
    );
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::Start
    );
    assert!(!controller.snapshot().unwrap().visibility.show_clicks);
    assert_camera_default_off(controller.snapshot().unwrap());
    controller.await_permission(request(RecordKind::Area, area()));
    let permission = controller.permission_resolved(true, T0);
    assert!(permission.is_empty());
    assert!(controller.snapshot().unwrap().pending_cmd.is_some());
    let out = controller.handle_ack(
        ok(
            &start,
            HudAckBody::Started {
                start_host_ns: START_NS,
            },
        ),
        START_NS,
    );
    assert!(out.commands.is_empty());
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Recording);
    assert_camera_default_off(controller.snapshot().unwrap());
}

#[test]
fn discard_return_resets_effects_off_and_keeps_visibility_and_camera_off() {
    let settings = HudSettings {
        show_clicks: true,
        show_shortcuts: false,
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
    let hidden = controller.handle_action(HudAction::Keystrokes(true), T0);
    assert!(hidden.commands.is_empty());
    assert!(!controller.snapshot().unwrap().effects.keys);
    assert!(controller.snapshot().unwrap().effects.clicks);
    let _ = start_recording(&mut controller, T0);
    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let _ = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(
        snapshot.visibility,
        HudVisibility {
            show_clicks: true,
            show_shortcuts: false,
        }
    );
    assert_eq!(snapshot.effects, HudEffects::default());
    assert!(!snapshot.effects.clicks);
    assert!(!snapshot.effects.keys);
    assert_camera_default_off(snapshot);
}

#[test]
fn explicit_stop_supersedes_pending_input_without_debounce() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::SystemAudio), T0);
    let input = command(&out, HudCommandKind::SetInput(HudInputChannel::SystemAudio)).clone();
    let out = controller.stop_recording(T0 + 1);
    let finish = command(&out, HudCommandKind::Finish).clone();
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Processing);
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Finish);
    // The superseded input ack is stale and ignored; Finish stays in flight.
    assert!(
        controller
            .handle_ack(
                ok(
                    &input,
                    HudAckBody::Input {
                        channel: HudInputChannel::SystemAudio,
                        on: true,
                        fallback: None,
                    },
                ),
                T0 + 2,
            )
            .is_empty()
    );
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    assert!(controller.stop_recording(T0 + 3).commands.is_empty());
    let out = controller.handle_ack(ok(&finish, HudAckBody::Finished), T0 + 4);
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::RecordingFinished { .. }))
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Processing);
    assert!(snapshot.pending_cmd.is_none());
    let session_id = snapshot.session_id;
    let out = controller.finish_delivery(session_id, Ok(()));
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::Finished,
            session_id: closed,
        } if *closed == session_id
    )));
    assert!(controller.snapshot().is_none());
}

#[test]
fn processing_session_stays_open_and_rejects_reopen_or_hotkey_until_delivery() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let session_id = controller.snapshot().unwrap().session_id;
    let out = controller.handle_action(HudAction::Finish, T0 + 1);
    let finish = command(&out, HudCommandKind::Finish).clone();
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Processing);
    assert!(!snapshot.confirming_discard);
    assert!(snapshot.status.is_none());
    assert!(controller.is_open());
    assert!(!controller.is_recording());
    assert_eq!(
        controller.press_record_hotkey(T0 + 2).outcome,
        HudHotkeyOutcome::Busy
    );
    let before = controller.snapshot().unwrap().clone();
    let reopened = controller.open(
        HudOpenRequest {
            entry: HudEntry::Toolbar,
            target: RecordKind::Area,
            selection: area(),
        },
        T0 + 3,
    );
    assert!(reopened.is_empty());
    let direct = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection: area(),
        },
        T0 + 4,
    );
    assert!(direct.is_empty());
    assert_eq!(controller.snapshot().unwrap(), &before);

    let out = controller.handle_ack(ok(&finish, HudAckBody::Finished), T0 + 5);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Processing);
    assert!(snapshot.pending_cmd.is_none());
    assert!(controller.is_open());
    assert!(!controller.is_recording());
    assert_eq!(
        controller.press_record_hotkey(T0 + 6).outcome,
        HudHotkeyOutcome::Busy
    );
    let before = controller.snapshot().unwrap().clone();
    assert!(
        controller
            .open(
                HudOpenRequest {
                    entry: HudEntry::Toolbar,
                    target: RecordKind::Area,
                    selection: area(),
                },
                T0 + 7,
            )
            .is_empty()
    );
    assert_eq!(controller.snapshot().unwrap(), &before);

    let closed = controller.finish_delivery(session_id, Ok(()));
    assert!(closed.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::Finished,
            session_id: closed,
        } if *closed == session_id
    )));
    assert!(controller.snapshot().is_none());
    assert!(!controller.is_open());
}

#[test]
fn finish_error_reverts_to_recording_and_stale_delivery_is_ignored() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let session_id = controller.snapshot().unwrap().session_id;
    let out = controller.handle_action(HudAction::Finish, T0 + 1);
    let finish = command(&out, HudCommandKind::Finish).clone();
    let failure = HudError::new("finish_failed", "Could not finish the recording");
    let out = controller.handle_ack(err(&finish, failure.clone()), T0 + 2);
    assert!(out.commands.is_empty());
    assert!(out.effects.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(snapshot.status, Some(failure));
    assert!(snapshot.pending_cmd.is_none());

    let retry = controller.stop_recording(T0 + 3);
    let finish = command(&retry, HudCommandKind::Finish).clone();
    let _ = controller.handle_ack(ok(&finish, HudAckBody::Finished), T0 + 4);
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    let stale = controller.finish_delivery(session_id + 100, Ok(()));
    assert!(stale.commands.is_empty());
    assert!(stale.effects.is_empty());
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    let _ = controller.finish_delivery(session_id, Ok(()));
    assert!(controller.snapshot().is_none());

    let reopened = controller.open(
        HudOpenRequest {
            entry: HudEntry::Toolbar,
            target: RecordKind::Area,
            selection: area(),
        },
        T0 + 5,
    );
    let next_session = controller.snapshot().unwrap().session_id;
    assert_ne!(next_session, session_id);
    let before = controller.snapshot().unwrap().clone();
    let stale_again = controller.finish_delivery(session_id, Ok(()));
    assert!(stale_again.commands.is_empty());
    assert!(stale_again.effects.is_empty());
    assert_eq!(controller.snapshot().unwrap(), &before);
    assert!(
        reopened
            .commands
            .iter()
            .any(|command| { command.kind() == HudCommandKind::Preview })
    );
}

#[test]
fn processing_survives_gate_disable_and_presentation_loss_until_delivery() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let session_id = controller.snapshot().unwrap().session_id;
    let out = controller.stop_recording(T0 + 1);
    let finish = command(&out, HudCommandKind::Finish).clone();
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    assert!(controller.set_enabled(false, T0 + 2).is_empty());
    assert!(controller.presentation_unavailable(T0 + 3).is_empty());
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    let out = controller.handle_ack(ok(&finish, HudAckBody::Finished), T0 + 4);
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::RecordingFinished { .. }))
    );
    assert!(controller.snapshot().is_some());
    let closed = controller.finish_delivery(session_id, Ok(()));
    assert!(closed.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::Finished,
            ..
        }
    )));
    assert!(controller.snapshot().is_none());
}
