#![allow(unused_imports, clippy::unwrap_used)]

use super::COMMAND_TIMEOUT_NS;
use super::controller::HudController;
use super::settings::HudSettings;
use super::state::*;
use super::support_tests::*;
use crate::app_settings::RecordKind;
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_DEFAULT, CAMERA_NONE, HudAckBody, HudAction, HudCameraFrame, HudCommandBody,
    HudCommandKind, HudDevice, HudError, HudInputChannel, HudPhase, HudPreviewConfig, HudSelection,
    HudStatus,
};

fn camera_settings() -> HudSettings {
    HudSettings {
        camera: "cam-b".into(),
        camera_frame: HudCameraFrame::Portrait,
        ..HudSettings::default()
    }
}

fn preview_config(camera: Option<&str>) -> HudPreviewConfig {
    HudPreviewConfig {
        microphone: crate::app_settings::RECORD_MICROPHONE_DEFAULT.into(),
        system_audio: false,
        camera: camera.map(str::to_owned),
    }
}

fn camera_catalog() -> HudCameraCatalog {
    HudCameraCatalog {
        cameras: vec!["cam-a".into(), "cam-b".into()],
        labels: vec!["Built-in".into(), "Studio".into()],
        available: true,
        authorized: true,
    }
}

fn camera_controller(settings: HudSettings, catalog: HudCameraCatalog) -> HudController {
    let mut controller = HudController::default();
    let _ = controller.set_availability(availability(), T0);
    let _ = controller.set_environment(environment());
    let _ = controller.set_camera_catalog(catalog, T0);
    let _ = controller.apply_settings(settings, T0);
    controller
}

fn open_camera_setup(
    settings: HudSettings,
    catalog: HudCameraCatalog,
) -> (HudController, HudOutput) {
    let mut controller = camera_controller(settings, catalog);
    let out = controller.open(request(RecordKind::Area, area()), T0);
    (controller, out)
}

#[test]
fn new_setup_and_direct_sessions_start_camera_off_with_stable_selection() {
    let (controller, opened) = open_camera_setup(camera_settings(), camera_catalog());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(
        snapshot.devices.cameras,
        vec!["cam-a".to_owned(), "cam-b".to_owned()]
    );
    assert_eq!(
        snapshot.devices.camera_labels,
        vec!["Built-in".to_owned(), "Studio".to_owned()]
    );
    assert_eq!(snapshot.devices.camera, "cam-b");
    assert!(!snapshot.devices.camera_on);
    assert!(snapshot.devices.camera_available);
    assert_eq!(snapshot.camera_frame, HudCameraFrame::Portrait);
    assert_eq!(
        command(&opened, HudCommandKind::Preview).body,
        HudCommandBody::Preview(preview_config(None))
    );

    let mut direct = camera_controller(camera_settings(), camera_catalog());
    let out = direct.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection: HudSelection::area(display(), [10.0, 20.0, 36.0, 36.0]),
        },
        T0,
    );
    assert!(out.commands.is_empty());
    let snapshot = direct.snapshot().unwrap();
    assert_eq!(snapshot.devices.camera, "cam-b");
    assert!(!snapshot.devices.camera_on);
    assert!(snapshot.devices.camera_available);
}

#[test]
fn unauthorized_catalog_allows_request_without_devices_and_keeps_saved_id() {
    let catalog = HudCameraCatalog {
        cameras: Vec::new(),
        labels: Vec::new(),
        available: true,
        authorized: false,
    };
    let (controller, _) = open_camera_setup(camera_settings(), catalog);
    let snapshot = controller.snapshot().unwrap();
    assert!(snapshot.devices.cameras.is_empty());
    assert!(snapshot.devices.camera_available);
    assert_eq!(snapshot.devices.camera, "cam-b");
    assert!(!snapshot.devices.camera_on);
}

#[test]
fn setup_camera_tile_and_chooser_toggle_preview_and_persist_stable_id() {
    let (mut controller, _) = open_camera_setup(HudSettings::default(), camera_catalog());
    let first = controller.snapshot().unwrap().clone();
    assert_eq!(first.devices.camera, CAMERA_DEFAULT);
    assert!(!first.devices.camera_on);

    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    let preview = command(&out, HudCommandKind::Preview).clone();
    assert!(controller.snapshot().unwrap().devices.camera_on);
    assert_eq!(
        preview.body,
        HudCommandBody::Preview(preview_config(Some(CAMERA_DEFAULT)))
    );
    assert!(
        !out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Persist(_)))
    );

    let out = controller.handle_action(HudAction::Device(HudDevice::Camera("cam-a".into())), T0);
    let preview = command(&out, HudCommandKind::Preview).clone();
    assert_eq!(
        preview.body,
        HudCommandBody::Preview(preview_config(Some("cam-a")))
    );
    assert_eq!(controller.snapshot().unwrap().devices.camera, "cam-a");
    assert!(controller.snapshot().unwrap().devices.camera_on);
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::Camera(id)) if id == "cam-a"
    )));

    let out = controller.handle_action(HudAction::Device(HudDevice::Camera("missing".into())), T0);
    assert!(out.commands.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().status,
        Some(ERR_CAMERA_UNAVAILABLE)
    );
    assert_eq!(controller.snapshot().unwrap().devices.camera, "cam-a");
    assert!(controller.snapshot().unwrap().devices.camera_on);

    let out =
        controller.handle_action(HudAction::Device(HudDevice::Camera(CAMERA_NONE.into())), T0);
    assert!(!controller.snapshot().unwrap().devices.camera_on);
    assert_eq!(controller.snapshot().unwrap().devices.camera, "cam-a");
    assert!(
        !out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Persist(_)))
    );
    let preview = command(&out, HudCommandKind::Preview);
    assert_eq!(preview.body, HudCommandBody::Preview(preview_config(None)));

    let out = controller.handle_action(
        HudAction::Device(HudDevice::Camera(CAMERA_DEFAULT.into())),
        T0,
    );
    assert_eq!(
        controller.snapshot().unwrap().devices.camera,
        CAMERA_DEFAULT
    );
    assert!(controller.snapshot().unwrap().devices.camera_on);
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::Camera(id)) if id == CAMERA_DEFAULT
    )));

    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    assert!(!controller.snapshot().unwrap().devices.camera_on);
    assert!(
        command(&out, HudCommandKind::Preview).body
            == HudCommandBody::Preview(preview_config(None))
    );
}

#[test]
fn unavailable_camera_rejects_tile_and_device_but_frame_and_live_availability_catalog_apply() {
    let (mut controller, _) = open_camera_setup(
        HudSettings::default(),
        HudCameraCatalog {
            cameras: Vec::new(),
            labels: Vec::new(),
            available: false,
            authorized: true,
        },
    );
    for action in [
        HudAction::Tile(HudInputChannel::Camera),
        HudAction::Device(HudDevice::Camera(CAMERA_DEFAULT.into())),
    ] {
        let out = controller.handle_action(action, T0);
        assert!(out.commands.is_empty());
        assert!(
            !out.effects
                .iter()
                .any(|effect| matches!(effect, HudEffect::Persist(_)))
        );
        assert_eq!(
            controller.snapshot().unwrap().status,
            Some(ERR_CAMERA_UNAVAILABLE)
        );
        assert!(!controller.snapshot().unwrap().devices.camera_on);
        assert!(!controller.snapshot().unwrap().devices.camera_available);
    }
    let out = controller.handle_action(
        HudAction::Option(
            crate::rune_ui::capture_capsule::hud::contract::HudOption::CameraFrame(
                HudCameraFrame::Square,
            ),
        ),
        T0,
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::Video(
            crate::rune_ui::capture_capsule::hud::contract::HudOption::CameraFrame(
                HudCameraFrame::Square
            )
        ))
    )));
    assert_eq!(
        controller.snapshot().unwrap().camera_frame,
        HudCameraFrame::Square
    );

    let out = controller.set_camera_catalog(camera_catalog(), T0);
    let snapshot = controller.snapshot().unwrap();
    assert!(snapshot.devices.camera_available);
    assert_eq!(
        snapshot.devices.cameras,
        vec!["cam-a".to_owned(), "cam-b".to_owned()]
    );
    assert_eq!(
        snapshot.devices.camera_labels,
        vec!["Built-in".to_owned(), "Studio".to_owned()]
    );
    assert_eq!(snapshot.status, None);
    let _ = out;
}

#[test]
fn camera_options_and_settings_update_setup_but_recording_keeps_live_camera_state() {
    let (mut controller, _) = open_camera_setup(HudSettings::default(), camera_catalog());
    let out = controller.handle_action(
        HudAction::Option(
            crate::rune_ui::capture_capsule::hud::contract::HudOption::CameraFrame(
                HudCameraFrame::Square,
            ),
        ),
        T0,
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::Video(
            crate::rune_ui::capture_capsule::hud::contract::HudOption::CameraFrame(
                HudCameraFrame::Square
            )
        ))
    )));
    let updated = HudSettings {
        camera: "cam-a".into(),
        camera_frame: HudCameraFrame::Portrait,
        ..HudSettings::default()
    };
    let out = controller.apply_settings(updated, T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.devices.camera, "cam-a");
    assert_eq!(snapshot.camera_frame, HudCameraFrame::Portrait);
    assert!(
        out.commands
            .iter()
            .all(|command| { !matches!(command.body, HudCommandBody::Preview(_)) })
    );

    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    let preview = command(&out, HudCommandKind::Preview).clone();
    assert_eq!(
        preview.body,
        HudCommandBody::Preview(preview_config(Some("cam-a")))
    );
    let _ = start_recording(&mut controller, T0);
    let before = controller.snapshot().unwrap().clone();
    assert!(before.devices.camera_on);
    let changed = HudSettings {
        camera: "cam-b".into(),
        camera_frame: HudCameraFrame::Square,
        ..HudSettings::default()
    };
    let out = controller.apply_settings(changed, T0);
    assert!(out.commands.is_empty());
    let during = controller.snapshot().unwrap();
    assert_eq!(during.phase, HudPhase::Recording);
    assert_eq!(during.devices.camera, before.devices.camera);
    assert!(during.devices.camera_on);
    assert_eq!(during.camera_frame, before.camera_frame);
}

#[test]
fn start_spec_carries_remembered_camera_and_frame_for_live_enable() {
    let (mut controller, _) = open_camera_setup(camera_settings(), camera_catalog());
    let out = controller.handle_action(HudAction::Start, T0);
    let start = command(&out, HudCommandKind::Start);
    let HudCommandBody::Start(spec) = &start.body else {
        panic!("expected Start body");
    };
    assert!(!spec.camera_on);
    assert_eq!(spec.camera, "cam-b");
    assert_eq!(spec.camera_frame, HudCameraFrame::Portrait);

    let (mut controller, _) = open_camera_setup(camera_settings(), camera_catalog());
    let _ = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    assert!(controller.snapshot().unwrap().devices.camera_on);
    let out = controller.handle_action(HudAction::Start, T0);
    let start = command(&out, HudCommandKind::Start);
    let HudCommandBody::Start(spec) = &start.body else {
        panic!("expected Start body");
    };
    assert!(spec.camera_on);
    assert_eq!(spec.camera, "cam-b");
    assert_eq!(spec.camera_frame, HudCameraFrame::Portrait);
}

#[test]
fn discard_returns_setup_camera_off_and_preserves_selection_only_while_listed() {
    let (mut controller, _) = open_camera_setup(camera_settings(), camera_catalog());
    let _ = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    let _ = start_recording(&mut controller, T0);
    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let _ = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0 + 1);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.devices.camera, "cam-b");
    assert!(!snapshot.devices.camera_on);
    assert!(snapshot.devices.camera_available);
    assert_eq!(snapshot.camera_frame, HudCameraFrame::Portrait);

    let (mut controller, _) = open_camera_setup(camera_settings(), camera_catalog());
    let _ = start_recording(&mut controller, T0);
    let _ = controller.set_camera_catalog(
        HudCameraCatalog {
            cameras: vec!["cam-a".into()],
            labels: vec!["Built-in".into()],
            available: true,
            authorized: true,
        },
        T0,
    );
    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let _ = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0 + 1);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.devices.camera, CAMERA_DEFAULT);
    assert_eq!(snapshot.devices.cameras, vec!["cam-a".to_owned()]);
    assert!(!snapshot.devices.camera_on);
}

#[test]
fn live_camera_toggle_waits_for_ack_failure_disconnect_and_stale_statuses() {
    let (mut controller, _) = open_camera_setup(camera_settings(), camera_catalog());
    let _ = start_recording(&mut controller, T0);
    let epoch = controller.epoch().unwrap();
    assert!(!controller.snapshot().unwrap().devices.camera_on);

    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    let enable = command(&out, HudCommandKind::SetInput(HudInputChannel::Camera)).clone();
    assert_eq!(
        enable.body,
        HudCommandBody::SetInput {
            channel: HudInputChannel::Camera,
            on: true,
        }
    );
    assert!(!controller.snapshot().unwrap().devices.camera_on);
    assert!(
        controller
            .handle_action(HudAction::Tile(HudInputChannel::Camera), T0)
            .commands
            .is_empty()
    );
    assert!(
        controller.next_deadline_ns().unwrap() > T0 + COMMAND_TIMEOUT_NS,
        "explicit camera enable covers the permission prompt without blocking"
    );
    let _ = controller.handle_ack(
        ok(
            &enable,
            HudAckBody::Input {
                channel: HudInputChannel::Camera,
                on: true,
                fallback: None,
            },
        ),
        T0 + 1,
    );
    let snapshot = controller.snapshot().unwrap();
    assert!(snapshot.devices.camera_on);
    assert_eq!(snapshot.status, None);
    assert!(snapshot.pending_cmd.is_none());

    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0 + 2);
    let disable = command(&out, HudCommandKind::SetInput(HudInputChannel::Camera)).clone();
    assert_eq!(
        disable.body,
        HudCommandBody::SetInput {
            channel: HudInputChannel::Camera,
            on: false,
        }
    );
    assert!(controller.snapshot().unwrap().devices.camera_on);
    let failure = ERR_CAMERA_UNAVAILABLE;
    let out = controller.handle_ack(err(&disable, failure), T0 + 3);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert!(snapshot.devices.camera_on);
    assert_eq!(snapshot.status, Some(ERR_CAMERA_UNAVAILABLE));
    assert!(snapshot.pending_cmd.is_none());

    let out = controller.handle_status(
        HudStatus::Input {
            session_id: epoch.session_id,
            generation: epoch.generation,
            channel: HudInputChannel::Camera,
            on: false,
            reason: Some(ERR_CAMERA_DISCONNECTED),
        },
        T0 + 4,
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert!(!snapshot.devices.camera_on);
    assert_eq!(snapshot.status, Some(ERR_CAMERA_DISCONNECTED));
    assert_eq!(snapshot.timer_start_host_ns, Some(START_NS));
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::InputFailed {
            channel: HudInputChannel::Camera,
            error,
            ..
        } if error == &ERR_CAMERA_DISCONNECTED
    )));
    let before = controller.snapshot().unwrap().clone();
    assert!(
        controller
            .handle_status(
                HudStatus::Input {
                    session_id: epoch.session_id,
                    generation: epoch.generation + 1,
                    channel: HudInputChannel::Camera,
                    on: true,
                    reason: None,
                },
                T0 + 5,
            )
            .is_empty()
    );
    assert_eq!(controller.snapshot().unwrap(), &before);
}

#[test]
fn pending_camera_toggle_allows_finish_and_discard_with_late_ack_fenced() {
    let (mut controller, _) = open_camera_setup(camera_settings(), camera_catalog());
    let _ = start_recording(&mut controller, T0);
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    let camera_enable = command(&out, HudCommandKind::SetInput(HudInputChannel::Camera)).clone();
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::SetInput(HudInputChannel::Camera)
    );

    let out = controller.handle_action(HudAction::Finish, T0 + 1);
    let finish = command(&out, HudCommandKind::Finish).clone();
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Processing);
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Finish);
    assert!(!snapshot.confirming_discard);
    let late = controller.handle_ack(
        ok(
            &camera_enable,
            HudAckBody::Input {
                channel: HudInputChannel::Camera,
                on: true,
                fallback: None,
            },
        ),
        T0 + 2,
    );
    assert!(
        late.is_empty(),
        "late camera ack is fenced by the Finish command"
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Processing);
    assert!(!snapshot.devices.camera_on);
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Finish);
    let session_id = snapshot.session_id;
    let out = controller.handle_ack(ok(&finish, HudAckBody::Finished), T0 + 3);
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    assert!(
        !out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Closed { .. }))
    );
    let out = controller.finish_delivery(session_id, Ok(()));
    assert!(controller.snapshot().is_none());
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::Finished,
            ..
        }
    )));

    let (mut controller, _) = open_camera_setup(camera_settings(), camera_catalog());
    let _ = start_recording(&mut controller, T0);
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    let camera_enable = command(&out, HudCommandKind::SetInput(HudInputChannel::Camera)).clone();
    let _ = controller.handle_action(HudAction::AskDiscard, T0 + 1);
    assert!(controller.snapshot().unwrap().confirming_discard);
    let _ = controller.handle_action(HudAction::Keep, T0 + 2);
    assert!(!controller.snapshot().unwrap().confirming_discard);
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::SetInput(HudInputChannel::Camera)
    );
    let _ = controller.handle_action(HudAction::AskDiscard, T0 + 3);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0 + 4);
    let discard = command(&out, HudCommandKind::Discard).clone();
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::Discard
    );
    let late = controller.handle_ack(
        ok(
            &camera_enable,
            HudAckBody::Input {
                channel: HudInputChannel::Camera,
                on: true,
                fallback: None,
            },
        ),
        T0 + 5,
    );
    assert!(
        late.is_empty(),
        "late camera ack is fenced by the Discard command"
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert!(!snapshot.devices.camera_on);
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Discard);
    let _ = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0 + 6);
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Setup);
}

#[test]
fn pending_audio_toggle_still_blocks_finish_and_discard_confirmation() {
    let (mut controller, _) = open_camera_setup(camera_settings(), camera_catalog());
    let _ = start_recording(&mut controller, T0);
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::SystemAudio), T0);
    let _audio = command(&out, HudCommandKind::SetInput(HudInputChannel::SystemAudio)).clone();
    let out = controller.handle_action(HudAction::AskDiscard, T0 + 1);
    assert!(out.is_empty());
    assert!(!controller.snapshot().unwrap().confirming_discard);
    let out = controller.handle_action(HudAction::Finish, T0 + 2);
    assert!(out.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::SetInput(HudInputChannel::SystemAudio)
    );
}

#[test]
fn direct_open_catalog_update_keeps_no_setup_preview() {
    let mut controller = camera_controller(camera_settings(), HudCameraCatalog::default());
    let out = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection: HudSelection::area(display(), [10.0, 20.0, 36.0, 36.0]),
        },
        T0,
    );
    assert!(out.commands.is_empty());
    let out = controller.set_camera_catalog(camera_catalog(), T0 + 1);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert!(snapshot.devices.camera_available);
    assert!(!snapshot.devices.camera_on);
    assert!(snapshot.pending_cmd.is_none());
    let out = controller.handle_action(HudAction::Start, T0 + 2);
    assert_eq!(out.commands.len(), 1);
    assert_eq!(out.commands[0].kind(), HudCommandKind::Start);
}

#[test]
fn direct_open_settings_and_availability_wait_for_start_but_failed_start_recovers_preview() {
    let mut controller = camera_controller(camera_settings(), camera_catalog());
    let out = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection: HudSelection::area(display(), [10.0, 20.0, 36.0, 36.0]),
        },
        T0,
    );
    assert!(out.commands.is_empty());
    let changed = HudSettings {
        show_clicks: false,
        ..camera_settings()
    };
    let out = controller.apply_settings(changed, T0 + 1);
    assert!(out.commands.is_empty());
    let mut availability = availability();
    availability.microphones = vec!["Other Mic".into()];
    let out = controller.set_availability(availability, T0 + 2);
    assert!(out.commands.is_empty());
    let out = controller.handle_action(HudAction::Start, T0 + 3);
    let start = command(&out, HudCommandKind::Start).clone();
    assert_eq!(start.kind(), HudCommandKind::Start);
    let out = controller.handle_ack(
        err(
            &start,
            HudError::new("start_failed", "Could not start the recording"),
        ),
        T0 + 4,
    );
    let preview = command(&out, HudCommandKind::Preview);
    assert_eq!(preview.body, HudCommandBody::Preview(preview_config(None)));
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::Preview
    );
}

#[cfg(all(target_os = "macos", hex_capture))]
#[test]
fn transient_camera_listing_error_keeps_existing_catalog() {
    use scrawl_capture::capture::hud_camera::{CameraError, CameraErrorCode};

    let (mut controller, _) = open_camera_setup(HudSettings::default(), camera_catalog());
    let before = controller.snapshot().unwrap().clone();
    assert!(before.devices.camera_available);
    let failed =
        super::bridge::catalog_update(Err(CameraError::new(CameraErrorCode::HelperUnavailable)));
    assert!(failed.is_none());
    if let Some(catalog) = failed {
        let _ = controller.set_camera_catalog(catalog, T0);
    }
    let after = controller.snapshot().unwrap();
    assert_eq!(after.devices.cameras, before.devices.cameras);
    assert_eq!(after.devices.camera_labels, before.devices.camera_labels);
    assert!(after.devices.camera_available);
}

#[test]
fn recording_catalog_updates_expose_live_availability_without_switching_devices() {
    let mut controller = camera_controller(camera_settings(), HudCameraCatalog::default());
    let selection = HudSelection::area(display(), [10.0, 20.0, 36.0, 36.0]);
    let out = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection,
        },
        T0,
    );
    assert!(out.commands.is_empty());
    let _ = start_recording(&mut controller, T0);
    let _ = controller.set_camera_catalog(camera_catalog(), T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(
        snapshot.devices.cameras,
        vec!["cam-a".to_owned(), "cam-b".to_owned()]
    );
    assert_eq!(
        snapshot.devices.camera_labels,
        vec!["Built-in".to_owned(), "Studio".to_owned()]
    );
    assert!(snapshot.devices.camera_available);
    assert_eq!(snapshot.devices.camera, "cam-b");
    assert!(!snapshot.devices.camera_on);
}
