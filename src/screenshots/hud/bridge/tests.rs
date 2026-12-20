#![allow(clippy::unwrap_used)]

use super::super::state::{HudAvailability, HudPreference};
use super::effects::{ShiftArm, ShiftState};
use super::environment::{
    LoadedEnvironment, audio_availability, canonical_pointer_target, convert_windows,
    initial_selection, ready_selection, target_is_ready,
};
use super::runner::{DeferredStartState, deferred_start_state};
use super::settings::{apply_preference, hud_settings_from_settings};
use super::transport::{self, PendingRequest};
use crate::app_settings::{
    MaxResolution, RecordKind, RecordingCodec, RecordingQuality, ScreenshotSettings,
};
use crate::capture_host::CaptureTarget;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudCommand, HudCommandBody, HudDisplay, HudOption, HudPhase, HudSelection, HudSnapshot,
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
fn screenshot_settings_map_to_hud_settings_without_any_camera_preference() {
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
}

#[test]
fn preferences_persist_visibility_and_existing_choices_but_ignore_camera_frame() {
    let mut settings = ScreenshotSettings::default();
    for preference in [
        HudPreference::ShowClicks(false),
        HudPreference::ShowShortcuts(false),
        HudPreference::RecordKind(RecordKind::Screen),
        HudPreference::Microphone("Studio Display Microphone".into()),
        HudPreference::SystemAudio(true),
        HudPreference::Video(HudOption::OneX(true)),
        HudPreference::Video(HudOption::MaxResolution(MaxResolution::P720)),
        HudPreference::Video(HudOption::Fps(30)),
        HudPreference::Video(HudOption::Codec(RecordingCodec::Hevc)),
        HudPreference::Video(HudOption::Quality(RecordingQuality::Medium)),
        HudPreference::Video(HudOption::CameraFrame(
            crate::rune_ui::capture_capsule::hud::contract::HudCameraFrame::Portrait,
        )),
    ] {
        apply_preference(&mut settings, &preference);
    }
    assert!(!settings.show_clicks);
    assert!(!settings.show_shortcuts);
    assert_eq!(settings.record_kind, RecordKind::Screen);
    assert_eq!(settings.record_microphone, "Studio Display Microphone");
    assert!(settings.record_system_audio);
    assert!(settings.scale_to_1x);
    assert_eq!(settings.max_resolution, MaxResolution::P720);
    assert_eq!(settings.frame_rate, 30);
    assert_eq!(settings.record_codec, RecordingCodec::Hevc);
    assert_eq!(settings.quality, RecordingQuality::Medium);
    // Camera frame preference is never persisted (and the field does not
    // exist in deferred-camera settings).
    let json = serde_json::to_value(&settings).unwrap();
    assert!(json.get("record_camera").is_none());
    assert!(json.get("record_camera_frame").is_none());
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
    assert!(area_selection.valid_for(RecordKind::Area));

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
fn audio_availability_has_no_camera_field_and_normalizes_microphones() {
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
