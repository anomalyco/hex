#![allow(clippy::unwrap_used)]

use super::super::state::{HudAvailability, HudCameraCatalog, HudPreference};
use super::effects::{ShiftArm, ShiftState};
use super::environment::{
    LoadedEnvironment, audio_availability, canonical_pointer_target, convert_windows,
    initial_selection, ready_selection, target_is_ready,
};
use super::runner::{
    DeferredStartState, accepts_host_event, complete_effects_reply, deferred_start_state,
    start_ready,
};
use super::settings::{apply_preference, hud_settings_from_settings};
use super::transport::{self, PendingRequest};
use crate::app_settings::{
    MaxResolution, RecordKind, RecordingCodec, RecordingQuality, ScreenshotSettings,
};
use crate::capture_host::CaptureTarget;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudCameraFrame, HudCommand, HudCommandBody, HudDisplay, HudOption, HudPhase, HudSelection,
    HudSnapshot,
};
use scrawl_capture::model::{CaptureMode, TargetFrame, TargetInfo};
use scrawl_capture::screens::Screen;

fn screen(id: u32, frame: [f64; 4]) -> Screen {
    Screen {
        id,
        frame,
        visible: frame,
        scale: 2.0,
        safe_top: 0.0,
    }
}

fn target(id: u32, frame: [f64; 4], app: &str, title: &str) -> TargetInfo {
    TargetInfo {
        mode: CaptureMode::Window,
        app: Some(app.into()),
        bundle_id: Some("com.example.app".into()),
        window_title: Some(title.into()),
        window_id: Some(id),
        display_id: 1,
        frame: TargetFrame {
            x: frame[0],
            y: frame[1],
            width: frame[2],
            height: frame[3],
            scale: 2.0,
        },
    }
}

#[test]
fn screenshot_settings_map_to_hud_settings_including_camera_preferences() {
    let mut settings = ScreenshotSettings::default();
    settings.show_clicks = false;
    settings.show_shortcuts = true;
    settings.record_kind = RecordKind::Window;
    settings.scale_to_1x = true;
    settings.max_resolution = MaxResolution::P1080;
    settings.frame_rate = 30;
    settings.record_codec = RecordingCodec::Hevc;
    settings.quality = RecordingQuality::Low;
    settings.record_microphone = "USB Mic".into();
    settings.record_system_audio = true;
    settings.record_camera = "camera-id".into();
    settings.record_camera_frame = "portrait".into();

    let hud = hud_settings_from_settings(&settings);
    assert!(!hud.show_clicks);
    assert!(hud.show_shortcuts);
    assert_eq!(hud.target, RecordKind::Window);
    assert!(hud.options.scale_to_1x);
    assert_eq!(hud.options.max_resolution, MaxResolution::P1080);
    assert_eq!(hud.options.fps, 30);
    assert_eq!(hud.options.codec, RecordingCodec::Hevc);
    assert_eq!(hud.options.quality, RecordingQuality::Low);
    assert_eq!(hud.microphone, "USB Mic");
    assert!(hud.system_audio);
    assert_eq!(hud.camera, "camera-id");
    assert_eq!(hud.camera_frame, HudCameraFrame::Portrait);
}

#[test]
fn preferences_persist_visibility_choices_camera_device_and_frame() {
    let mut settings = ScreenshotSettings::default();
    for preference in [
        HudPreference::ShowClicks(false),
        HudPreference::ShowShortcuts(false),
        HudPreference::RecordKind(RecordKind::Screen),
        HudPreference::Microphone("Studio Display Microphone".into()),
        HudPreference::SystemAudio(true),
        HudPreference::Camera("camera-id".into()),
        HudPreference::Video(HudOption::OneX(true)),
        HudPreference::Video(HudOption::MaxResolution(MaxResolution::P720)),
        HudPreference::Video(HudOption::Fps(30)),
        HudPreference::Video(HudOption::Codec(RecordingCodec::Hevc)),
        HudPreference::Video(HudOption::Quality(RecordingQuality::Medium)),
        HudPreference::Video(HudOption::CameraFrame(HudCameraFrame::Portrait)),
    ] {
        apply_preference(&mut settings, &preference);
    }
    assert!(!settings.show_clicks);
    assert!(!settings.show_shortcuts);
    assert_eq!(settings.record_kind, RecordKind::Screen);
    assert_eq!(settings.record_microphone, "Studio Display Microphone");
    assert!(settings.record_system_audio);
    assert_eq!(settings.record_camera, "camera-id");
    assert_eq!(settings.record_camera_frame, "portrait");
    assert!(settings.scale_to_1x);
    assert_eq!(settings.max_resolution, MaxResolution::P720);
    assert_eq!(settings.frame_rate, 30);
    assert_eq!(settings.record_codec, RecordingCodec::Hevc);
    assert_eq!(settings.quality, RecordingQuality::Medium);

    apply_preference(&mut settings, &HudPreference::Camera("none".into()));
    assert_eq!(settings.record_camera, "default");
    apply_preference(
        &mut settings,
        &HudPreference::Video(HudOption::CameraFrame(HudCameraFrame::Square)),
    );
    assert_eq!(settings.record_camera_frame, "square");
}

#[test]
fn camera_catalog_normalizes_ids_labels_and_authorized_availability() {
    let catalog = HudCameraCatalog {
        cameras: vec![
            " id-a ".into(),
            "id-b".into(),
            "id-a".into(),
            "default".into(),
            " ".into(),
        ],
        labels: vec![
            "Built-in".into(),
            "Studio".into(),
            "Duplicate".into(),
            "Default".into(),
            "Blank".into(),
        ],
        available: true,
        authorized: true,
    }
    .normalized();
    assert_eq!(catalog.cameras, vec!["id-a".to_owned(), "id-b".to_owned()]);
    assert_eq!(
        catalog.labels,
        vec!["Built-in".to_owned(), "Studio".to_owned()]
    );
    assert!(catalog.available && catalog.authorized);
}

#[test]
fn selectable_windows_convert_to_points_and_skip_invalid_ids() {
    let targets = vec![
        target(7, [200.0, 150.0, 400.0, 300.0], "Editor", "Notes"),
        target(0, [0.0, 0.0, 100.0, 100.0], "Ignored", "No id"),
        target(8, [10.0, 20.0, 0.0, 30.0], "Ignored", "Zero width"),
    ];
    let windows = convert_windows(&targets, 2.0);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, 7);
    assert_eq!(windows[0].frame, [100.0, 75.0, 200.0, 150.0]);
    assert_eq!(windows[0].label, "Editor — Notes");
}

#[test]
fn initial_selection_targets_pointer_display_and_window_under_pointer() {
    let screens = vec![
        screen(1, [0.0, 0.0, 1440.0, 900.0]),
        screen(2, [1440.0, 0.0, 1280.0, 800.0]),
    ];
    let displays: Vec<HudDisplay> = screens.iter().map(HudDisplay::from).collect();
    let windows = convert_windows(
        &[target(9, [1600.0, 100.0, 300.0, 200.0], "App", "Window")],
        1.0,
    );

    let screen_selection = initial_selection(
        &screens,
        &displays,
        &windows,
        Some([1500.0, 100.0]),
        RecordKind::Screen,
    )
    .unwrap();
    assert_eq!(screen_selection.display.id, 2);
    assert_eq!(screen_selection.frame, [1440.0, 0.0, 1280.0, 800.0]);

    let area_selection = initial_selection(
        &screens,
        &displays,
        &windows,
        Some([100.0, 100.0]),
        RecordKind::Area,
    )
    .unwrap();
    assert_eq!(area_selection.display.id, 1);
    assert!(area_selection.is_empty_area());
    assert!(!area_selection.valid_for(RecordKind::Area));

    let window_selection = initial_selection(
        &screens,
        &displays,
        &windows,
        Some([1650.0, 150.0]),
        RecordKind::Window,
    )
    .unwrap();
    assert_eq!(window_selection.window.as_ref().unwrap().id, 9);
    assert_eq!(window_selection.frame, [1600.0, 100.0, 300.0, 200.0]);
    assert_eq!(window_selection.display.id, 2);

    assert!(initial_selection(&[], &displays, &windows, None, RecordKind::Area).is_none());
}

#[test]
fn audio_availability_normalizes_microphones_without_touching_camera_catalog() {
    let availability: HudAvailability =
        audio_availability(vec!["Mic A".into(), " ".into(), "Mic A".into()]);
    assert_eq!(availability.microphones, vec!["Mic A".to_owned()]);
    assert!(availability.system_audio_available);
}

#[test]
fn ready_selection_preserves_exact_area_window_and_global_display() {
    let screens = vec![
        screen(1, [0.0, 0.0, 1440.0, 900.0]),
        screen(2, [1440.0, 0.0, 1280.0, 800.0]),
    ];
    let displays: Vec<HudDisplay> = screens.iter().map(HudDisplay::from).collect();
    let windows = convert_windows(
        &[target(9, [1600.0, 100.0, 300.0, 200.0], "App", "Window")],
        1.0,
    );
    let loaded = LoadedEnvironment {
        screens,
        displays,
        windows,
        pointer: Some([1500.0, 100.0]),
        availability: audio_availability(vec!["Mic".into()]),
    };

    let (kind, selection) = ready_selection(
        &loaded,
        CaptureTarget::Area {
            rect: [10.0, 20.0, 36.0, 44.0],
        },
    )
    .unwrap();
    assert_eq!(kind, RecordKind::Area);
    assert_eq!(selection.display.id, 1);
    assert_eq!(selection.frame, [10.0, 20.0, 36.0, 44.0]);
    assert!(selection.window.is_none());

    let (kind, selection) = ready_selection(
        &loaded,
        CaptureTarget::Area {
            rect: [1500.0, 50.0, 72.5, 36.0],
        },
    )
    .unwrap();
    assert_eq!(kind, RecordKind::Area);
    assert_eq!(selection.display.id, 2);
    assert_eq!(selection.frame, [1500.0, 50.0, 72.5, 36.0]);

    let (kind, selection) = ready_selection(&loaded, CaptureTarget::Window { id: 9 }).unwrap();
    assert_eq!(kind, RecordKind::Window);
    assert_eq!(selection.display.id, 2);
    assert_eq!(selection.frame, [1600.0, 100.0, 300.0, 200.0]);
    assert_eq!(selection.window.unwrap().id, 9);

    let (kind, selection) = ready_selection(
        &loaded,
        CaptureTarget::Display {
            at: [1500.0, 100.0],
        },
    )
    .unwrap();
    assert_eq!(kind, RecordKind::Screen);
    assert_eq!(selection.display.id, 2);
    assert_eq!(selection.frame, [1440.0, 0.0, 1280.0, 800.0]);

    let (kind, selection) = ready_selection(&loaded, CaptureTarget::Pointer).unwrap();
    assert_eq!(kind, RecordKind::Screen);
    assert_eq!(selection.display.id, 2);

    assert!(ready_selection(&loaded, CaptureTarget::Window { id: 404 }).is_none());
    assert!(ready_selection(&loaded, CaptureTarget::Phone).is_none());
    assert!(
        ready_selection(
            &loaded,
            CaptureTarget::Area {
                rect: [0.0, 0.0, 0.0, 10.0],
            },
        )
        .is_none()
    );
}

#[test]
fn pointer_target_canonicalizes_to_stable_global_display_target() {
    let screens = vec![
        screen(1, [0.0, 0.0, 1440.0, 900.0]),
        screen(2, [1440.0, 0.0, 1280.0, 800.0]),
    ];
    assert_eq!(
        canonical_pointer_target(&screens, Some([1500.0, 100.0])),
        CaptureTarget::Display {
            at: [1500.0, 100.0]
        }
    );
    assert_eq!(
        canonical_pointer_target(&screens, None),
        CaptureTarget::Display { at: [0.0, 0.0] }
    );
    assert!(!target_is_ready(CaptureTarget::Phone));
    assert!(!target_is_ready(CaptureTarget::Window { id: 0 }));
    assert!(target_is_ready(CaptureTarget::Display { at: [0.0, 0.0] }));
    assert!(target_is_ready(CaptureTarget::Area {
        rect: [10.0, 20.0, 36.0, 36.0]
    }));
}

#[test]
fn newer_request_supersedes_pending_direct_target() {
    transport::reset_requests();
    let first = transport::begin_request();
    let area = CaptureTarget::Area {
        rect: [10.0, 20.0, 36.0, 40.0],
    };
    transport::set_pending_open(PendingRequest::Direct { target: area }, first);
    let second = transport::begin_request();
    assert!(transport::pending_open().is_none());
    assert!(!transport::is_latest_request(first));
    assert!(transport::is_latest_request(second));
    assert!(transport::take_pending_open(first).is_none());

    let window = CaptureTarget::Window { id: 7 };
    transport::set_pending_open(PendingRequest::Direct { target: window }, second);
    let pending = transport::pending_open().unwrap();
    assert_eq!(pending.token, second);
    assert_eq!(pending.request, PendingRequest::Direct { target: window });
    assert!(transport::take_pending_open(second).is_some());
    transport::reset_requests();
}

#[test]
fn start_requires_camera_stop_ack_and_overlay_exclusion() {
    assert!(!start_ready(Some(5), 4, None, Some(42)));
    assert!(!start_ready(Some(5), 5, None, None));
    assert!(start_ready(Some(5), 5, None, Some(42)));
    assert!(!start_ready(None, 0, None, None));
    assert!(start_ready(None, 0, None, Some(42)));
    assert!(!start_ready(None, 0, Some(7), Some(42)));
    assert!(start_ready(None, 0, Some(42), Some(42)));
}

#[test]
fn deferred_direct_start_waits_for_exclusion_and_drops_stale_command() {
    let deferred = HudCommand::new(7, 11, 13, HudCommandBody::Finish);
    assert_eq!(
        deferred_start_state(None, Some(&deferred), &deferred),
        DeferredStartState::Waiting
    );
    assert_eq!(
        deferred_start_state(Some(42), Some(&deferred), &deferred),
        DeferredStartState::Ready
    );
    let stale = HudCommand::new(8, 11, 13, HudCommandBody::Finish);
    assert_eq!(
        deferred_start_state(Some(42), Some(&stale), &deferred),
        DeferredStartState::Stale
    );
    assert_eq!(
        deferred_start_state(Some(42), None, &deferred),
        DeferredStartState::Stale
    );
}

#[test]
fn shift_arm_latches_held_or_joined_shift_until_release() {
    let held = ShiftState {
        held: true,
        other_modifiers: false,
    };
    let released = ShiftState::default();
    let mut arm = ShiftArm::new(true);
    assert!(!arm.update(held), "held at start waits for release");
    assert!(!arm.update(released), "release only clears the latch");
    assert!(arm.update(held), "next fresh press arms temporary ink");
    let joined = ShiftState {
        held: true,
        other_modifiers: true,
    };
    assert!(!arm.update(joined), "another modifier disarms Shift ink");
    assert!(!arm.update(held), "Shift alone after a chord still waits");
    assert!(!arm.update(released));
    assert!(arm.update(held), "full release re-arms the next press");
}

#[test]
fn live_escape_routes_only_active_hud_interaction_while_overlay_unfocused() {
    let display = HudDisplay {
        id: 1,
        frame: [0.0, 0.0, 1440.0, 900.0],
        visible_frame: [0.0, 25.0, 1440.0, 875.0],
        scale: 2.0,
        safe_top: 25.0,
    };
    let selection = HudSelection::full_display(display);
    let mut snapshot = HudSnapshot::new(1, RecordKind::Area, selection);
    snapshot.phase = HudPhase::Recording;
    assert!(
        !transport::live_escape_allowed(&snapshot),
        "normal recording leaves Escape with the app"
    );
    snapshot.effects.draw = true;
    assert!(transport::live_escape_allowed(&snapshot));
    snapshot.effects.draw = false;
    snapshot.confirming_discard = true;
    assert!(transport::live_escape_allowed(&snapshot));
    snapshot.confirming_discard = false;
    snapshot.phase = HudPhase::Setup;
    assert!(!transport::live_escape_allowed(&snapshot));
    assert!(super::should_route_live_escape(true, false));
    assert!(!super::should_route_live_escape(true, true));
    assert!(!super::should_route_live_escape(false, false));
}

#[test]
fn processing_session_is_open_but_not_recording() {
    let display = HudDisplay {
        id: 1,
        frame: [0.0, 0.0, 1440.0, 900.0],
        visible_frame: [0.0, 25.0, 1440.0, 875.0],
        scale: 2.0,
        safe_top: 25.0,
    };
    let selection = HudSelection::full_display(display);
    let mut snapshot = HudSnapshot::new(9, RecordKind::Area, selection);
    snapshot.phase = HudPhase::Processing;
    snapshot.effects.draw = true;
    snapshot.confirming_discard = true;
    let epoch = super::super::session::Epoch {
        session_id: 9,
        generation: 3,
    };
    transport::update_session_state(Some(&snapshot), Some(epoch));
    assert!(transport::session_active());
    assert!(!transport::session_recording());
    assert!(transport::session_processing());
    assert!(!transport::live_escape_allowed(&snapshot));
    assert_eq!(transport::session_epoch(), Some(epoch));

    snapshot.phase = HudPhase::Recording;
    transport::update_session_state(Some(&snapshot), Some(epoch));
    assert!(transport::session_active());
    assert!(transport::session_recording());
    assert!(!transport::session_processing());
    assert!(transport::live_escape_allowed(&snapshot));

    transport::update_session_state(None, None);
    assert!(!transport::session_active());
    assert!(!transport::session_recording());
    assert!(!transport::session_processing());
    assert!(transport::session_epoch().is_none());
}

#[test]
fn camera_catalog_maps_authorized_only_listing_states() {
    use scrawl_capture::capture::hud_camera::{
        CameraAuthorization, CameraDevice, CameraDevices, CameraError, CameraErrorCode,
    };

    let listing = CameraDevices {
        authorization: CameraAuthorization::Authorized,
        devices: vec![
            CameraDevice {
                id: "id-a".into(),
                name: "Built-in".into(),
                is_default: true,
            },
            CameraDevice {
                id: "id-a".into(),
                name: "Duplicate".into(),
                is_default: false,
            },
            CameraDevice {
                id: "id-b".into(),
                name: "Studio".into(),
                is_default: false,
            },
            CameraDevice {
                id: " ".into(),
                name: "Blank".into(),
                is_default: false,
            },
            CameraDevice {
                id: "id-c".into(),
                name: " ".into(),
                is_default: false,
            },
        ],
        default_id: Some("id-a".into()),
    };
    let catalog = super::camera::catalog_from_devices(Ok(listing));
    assert_eq!(catalog.cameras, vec!["id-a".to_owned(), "id-b".to_owned()]);
    assert_eq!(
        catalog.labels,
        vec!["Built-in".to_owned(), "Studio".to_owned()]
    );
    assert!(catalog.available);
    assert!(catalog.authorized);

    let not_determined = super::camera::catalog_from_devices(Ok(CameraDevices {
        authorization: CameraAuthorization::NotDetermined,
        devices: Vec::new(),
        default_id: None,
    }));
    assert!(not_determined.available);
    assert!(!not_determined.authorized);
    assert!(not_determined.cameras.is_empty());

    let denied = super::camera::catalog_from_devices(Ok(CameraDevices {
        authorization: CameraAuthorization::Denied,
        devices: Vec::new(),
        default_id: None,
    }));
    assert!(!denied.available);
    assert!(!denied.authorized);

    let failed = super::camera::catalog_from_devices(Err(CameraError::new(
        CameraErrorCode::HelperUnavailable,
    )));
    assert!(!failed.available);
    assert!(!failed.authorized);
    assert!(failed.cameras.is_empty());
    assert!(
        super::camera::catalog_update(Err(CameraError::new(CameraErrorCode::HelperUnavailable)))
            .is_none(),
        "a transient listing error must not wipe the existing catalog"
    );
}

#[test]
fn latest_camera_frame_is_fenced_by_epoch_and_host_time() {
    use scrawl_capture::capture::hud_camera::CameraPreviewFrame;

    let frame = |host_ns| CameraPreviewFrame::new(host_ns, 2, 2, vec![1, 2, 3]).unwrap();
    super::frames::clear_all();
    let _ = super::frames::take_changed();

    super::frames::publish_camera_frame(10, 2, Some(frame(100)));
    assert_eq!(super::frames::camera_frame(10, 2).unwrap().host_ns, 100);
    assert!(super::frames::take_changed());
    assert!(!super::frames::take_changed());

    super::frames::publish_camera_frame(10, 2, Some(frame(90)));
    assert_eq!(
        super::frames::camera_frame(10, 2).unwrap().host_ns,
        100,
        "older same-epoch frame is ignored"
    );
    super::frames::publish_camera_frame(10, 2, Some(frame(110)));
    assert_eq!(super::frames::camera_frame(10, 2).unwrap().host_ns, 110);

    super::frames::publish_camera_frame(10, 1, Some(frame(200)));
    assert!(
        super::frames::camera_frame(10, 1).is_none(),
        "stale older generation cannot replace a newer epoch"
    );
    assert_eq!(super::frames::camera_frame(10, 2).unwrap().host_ns, 110);
    super::frames::publish_camera_frame(10, 1, None);
    assert_eq!(
        super::frames::camera_frame(10, 2).unwrap().host_ns,
        110,
        "stale stop callback cannot clear a newer epoch"
    );

    super::frames::publish_camera_frame(11, 3, Some(frame(50)));
    assert!(super::frames::camera_frame(10, 2).is_none());
    assert_eq!(super::frames::camera_frame(11, 3).unwrap().host_ns, 50);
    super::frames::publish_camera_frame(10, 2, None);
    assert!(super::frames::camera_frame(11, 3).is_some());
    super::frames::publish_camera_frame(11, 3, None);
    assert!(super::frames::camera_frame(11, 3).is_none());
    assert!(super::frames::take_changed());
    super::frames::clear_all();
}

#[test]
fn concrete_private_registration_tracks_and_releases_window_guards() {
    let registration = super::PrivateRegistration::default();
    assert!(registration.set(Some(7301)));
    assert!(crate::capture_host::is_hud_window(7301));
    assert!(registration.set(Some(7302)));
    assert!(!crate::capture_host::is_hud_window(7301));
    assert!(crate::capture_host::is_hud_window(7302));
    assert!(registration.set(Some(0)));
    assert!(!crate::capture_host::is_hud_window(7302));
    assert!(registration.set(None));
    assert!(registration.set(Some(7303)));
    registration.clear();
    assert!(!crate::capture_host::is_hud_window(7303));
    registration.clear();
}

#[test]
fn stale_generation_unavailable_and_cancel_setup_stay_valid() {
    use crate::rune_ui::capture_capsule::hud::host::Body;

    assert!(!accepts_host_event(7, 3, 8, 3, &Body::Unavailable));
    assert!(accepts_host_event(7, 3, 7, 3, &Body::Unavailable));
    assert!(accepts_host_event(7, 3, 7, 2, &Body::Unavailable));
    assert!(accepts_host_event(7, 3, 7, 2, &Body::CancelSetup));
    assert!(!accepts_host_event(7, 3, 7, 2, &Body::Actions(Vec::new())));
}

#[test]
fn start_validation_failure_restores_setup_preview_after_camera_stop() {
    use super::super::controller::HudController;
    use super::super::state::ERR_SELECTION_AREA;
    use super::super::support_tests::{T0, availability, display, environment, request};
    use crate::rune_ui::capture_capsule::hud::contract::{
        HudAction, HudCommandKind, HudInputChannel,
    };

    let mut controller = HudController::default();
    let _ = controller.set_availability(availability(), T0);
    let _ = controller.set_environment(environment());
    let _ = controller.set_camera_catalog(
        HudCameraCatalog {
            cameras: vec!["cam-a".into()],
            labels: vec!["Built-in".into()],
            available: true,
            authorized: true,
        },
        T0,
    );
    let _ = controller.open(
        request(RecordKind::Area, HudSelection::empty_area(display())),
        T0,
    );
    let toggle = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    assert!(
        toggle
            .commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::Preview)
    );
    assert!(controller.snapshot().unwrap().devices.camera_on);
    let before = controller.epoch().unwrap();
    let failed = controller.handle_action(HudAction::Start, T0 + 1);
    assert!(failed.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.status, Some(ERR_SELECTION_AREA));
    assert!(snapshot.devices.camera_on);
    let restored = controller.restore_setup_preview(T0 + 2);
    let preview = restored
        .commands
        .iter()
        .find(|command| command.kind() == HudCommandKind::Preview)
        .expect("failed Start validation restarts preview");
    assert!(preview.generation > before.generation);
    assert!(matches!(
        &preview.body,
        HudCommandBody::Preview(config) if config.camera.is_some()
    ));
    let restored_snapshot = controller.snapshot().unwrap();
    assert!(restored_snapshot.devices.camera_on);
    assert_eq!(
        restored_snapshot.pending_cmd.unwrap().kind,
        HudCommandKind::Preview
    );
}

#[test]
fn failed_finish_effects_reply_keeps_finished_effects() {
    use crate::screenshots::hud_effects::{
        EFFECTS_SCHEMA_VERSION, EffectMask, EffectsData, SelectionRect,
    };
    use std::sync::mpsc;

    let session_id = u64::MAX - 9;
    let (reply, receiver) = mpsc::sync_channel(1);
    drop(receiver);
    let data = EffectsData {
        version: EFFECTS_SCHEMA_VERSION,
        session_id,
        generation: 1,
        start_host_ns: 10,
        stop_host_ns: 20,
        target: SelectionRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        },
        enabled: EffectMask::default(),
        captured: EffectMask::default(),
        dropped: Default::default(),
        clicks: Vec::new(),
        keys: Vec::new(),
        strokes: Vec::new(),
    };
    complete_effects_reply(reply, session_id, Some(data.clone()));
    assert_eq!(transport::take_finished_effects(session_id), Some(data));
}
