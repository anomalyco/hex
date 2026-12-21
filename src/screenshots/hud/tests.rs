#![allow(unused_imports, clippy::unwrap_used)]

use super::COMMAND_TIMEOUT_NS;
use super::controller::HudController;
use super::settings::{
    HudSettings, STOP_DEBOUNCE_NS, normalize_camera_frame, normalize_camera_setting,
    normalize_microphone_setting, normalize_names,
};
use super::state::*;
use super::support_tests::*;
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind};
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_DEFAULT, HudAck, HudAckBody, HudAction, HudCameraFrame, HudCommand, HudCommandBody,
    HudCommandKind, HudDevice, HudDisplay, HudEffects, HudError, HudInputChannel, HudLevelFrame,
    HudMeterChannel, HudMeterLevel, HudOption, HudOptions, HudPhase, HudPreviewConfig,
    HudSelection, HudStatus, HudVisibility, HudWindow,
};

#[test]
fn settings_defaults_normalization_and_visibility_rules() {
    let defaults = HudSettings::default();
    assert!(defaults.show_clicks);
    assert!(defaults.show_shortcuts);
    assert_eq!(defaults.target, RecordKind::Area);
    assert_eq!(defaults.microphone, RECORD_MICROPHONE_DEFAULT);
    assert!(!defaults.system_audio);
    assert_eq!(defaults.camera, CAMERA_DEFAULT);
    assert_eq!(defaults.camera_frame, HudCameraFrame::Circle);
    assert_eq!(defaults.options, HudOptions::default());
    assert_eq!(normalize_camera_setting(""), CAMERA_DEFAULT);
    assert_eq!(normalize_camera_setting("NONE"), CAMERA_DEFAULT);
    assert_eq!(normalize_camera_setting(" Default "), CAMERA_DEFAULT);
    assert_eq!(normalize_camera_setting("camera-id"), "camera-id");
    assert_eq!(normalize_camera_frame("SQUARE"), HudCameraFrame::Square);
    assert_eq!(normalize_camera_frame("portrait"), HudCameraFrame::Portrait);
    assert_eq!(normalize_camera_frame("other"), HudCameraFrame::Circle);

    assert_eq!(normalize_microphone_setting(""), RECORD_MICROPHONE_NONE);
    assert_eq!(normalize_microphone_setting("NONE"), RECORD_MICROPHONE_NONE);
    assert_eq!(
        normalize_microphone_setting(" Default "),
        RECORD_MICROPHONE_DEFAULT
    );
    assert_eq!(normalize_microphone_setting("USB Mic"), "USB Mic");
    assert_eq!(
        normalize_names(vec![
            "Mic A".into(),
            " ".into(),
            "Mic A".into(),
            "Mic B".into()
        ]),
        vec!["Mic A".to_owned(), "Mic B".to_owned()]
    );
    assert_eq!(
        HudSettings {
            show_clicks: false,
            ..HudSettings::default()
        }
        .visibility(),
        HudVisibility {
            show_clicks: false,
            show_shortcuts: true,
        }
    );
}

#[test]
fn open_starts_with_visible_tiles_effects_off_and_audio_only_preview() {
    let settings = HudSettings {
        show_clicks: false,
        microphone: "Studio Display Microphone".into(),
        system_audio: true,
        ..HudSettings::default()
    };
    let (mut controller, opened) = setup(
        settings,
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.visibility.show_clicks, false);
    assert!(snapshot.visibility.show_shortcuts);
    assert_eq!(snapshot.effects, HudEffects::default());
    assert_camera_default_off(snapshot);
    assert_eq!(
        snapshot.devices.microphones,
        vec!["Studio Display Microphone"]
    );
    assert_eq!(snapshot.devices.microphone, "Studio Display Microphone");
    assert!(snapshot.devices.microphone_on);
    assert!(snapshot.devices.system_audio);
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Preview);
    assert_eq!(opened.commands.len(), 1);
    let preview = command(&opened, HudCommandKind::Preview);
    assert_eq!(
        preview.body,
        HudCommandBody::Preview(HudPreviewConfig {
            microphone: "Studio Display Microphone".into(),
            system_audio: true,
            camera: None,
        })
    );
    assert!(opened.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::SessionOpened {
            entry: HudEntry::Toolbar,
            ..
        }
    )));

    // Hidden clicks cannot be enabled; showing never captures; hiding disables.
    let out = controller.handle_action(HudAction::ClickHighlights(true), T0);
    assert!(out.commands.is_empty());
    assert!(!controller.snapshot().unwrap().effects.clicks);
    let out = controller.handle_action(HudAction::ShowClicks(true), T0);
    assert!(!controller.snapshot().unwrap().effects.clicks);
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Persist(HudPreference::ShowClicks(true))))
    );
    let _ = controller.handle_action(HudAction::ClickHighlights(true), T0);
    assert!(controller.snapshot().unwrap().effects.clicks);
    let out = controller.handle_action(HudAction::ShowClicks(false), T0);
    assert!(!controller.snapshot().unwrap().effects.clicks);
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Persist(HudPreference::ShowClicks(false))))
    );
}

#[test]
fn menu_effect_sync_shows_hidden_tiles_then_enables_only_the_current_take() {
    let settings = HudSettings {
        show_clicks: false,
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
    let initial = controller.snapshot().unwrap();
    assert_eq!(
        initial.visibility,
        HudVisibility {
            show_clicks: false,
            show_shortcuts: false,
        }
    );
    assert!(!initial.effects.clicks && !initial.effects.keys);

    // A hidden effect cannot be enabled until the leading show action runs.
    let hidden = controller.handle_action(HudAction::ClickHighlights(true), T0);
    assert!(hidden.is_empty());
    assert!(!controller.snapshot().unwrap().effects.clicks);

    let show_clicks = controller.handle_action(HudAction::ShowClicks(true), T0);
    assert!(show_clicks.commands.is_empty());
    assert!(
        show_clicks
            .effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Persist(HudPreference::ShowClicks(true))))
    );
    assert!(controller.snapshot().unwrap().visibility.show_clicks);
    assert!(!controller.snapshot().unwrap().effects.clicks);

    let enable_clicks = controller.handle_action(HudAction::ClickHighlights(true), T0);
    assert!(enable_clicks.is_empty());
    assert!(controller.snapshot().unwrap().effects.clicks);

    let disable_clicks = controller.handle_action(HudAction::ClickHighlights(false), T0);
    assert!(disable_clicks.is_empty());
    assert!(!controller.snapshot().unwrap().effects.clicks);
    assert!(controller.snapshot().unwrap().visibility.show_clicks);

    let show_shortcuts = controller.handle_action(HudAction::ShowShortcuts(true), T0);
    assert!(show_shortcuts.commands.is_empty());
    assert!(show_shortcuts.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::ShowShortcuts(true))
    )));
    assert!(controller.snapshot().unwrap().visibility.show_shortcuts);
    assert!(!controller.snapshot().unwrap().effects.keys);

    let enable_keys = controller.handle_action(HudAction::Keystrokes(true), T0);
    assert!(enable_keys.is_empty());
    assert!(controller.snapshot().unwrap().effects.keys);

    let disable_keys = controller.handle_action(HudAction::Keystrokes(false), T0);
    assert!(disable_keys.is_empty());
    assert!(!controller.snapshot().unwrap().effects.keys);
    assert!(controller.snapshot().unwrap().visibility.show_shortcuts);

    // Restore defaults' effect-off actions never persist an effect preference.
    let _ = controller.handle_action(HudAction::ClickHighlights(true), T0);
    let restored = controller.handle_action(HudAction::ClickHighlights(false), T0);
    assert!(restored.is_empty());
    assert!(!controller.snapshot().unwrap().effects.clicks);
    assert!(controller.snapshot().unwrap().visibility.show_clicks);

    // Re-enabling the surviving shortcut effect reaches Start without persisting capture.
    let enable_keys = controller.handle_action(HudAction::Keystrokes(true), T0);
    assert!(enable_keys.is_empty());
    let (start, _) = start_recording(&mut controller, T0);
    let HudCommandBody::Start(spec) = &start.body else {
        panic!("expected Start body");
    };
    assert!(!spec.clicks);
    assert!(spec.keys);
}

#[test]
fn start_emits_stop_preview_then_start_with_only_enabled_effects_and_camera_off() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = controller.handle_action(HudAction::ClickHighlights(true), T0);
    let epoch_before = controller.epoch().unwrap();
    let out = controller.handle_action(HudAction::Start, T0);
    assert_eq!(out.commands.len(), 2);
    assert_eq!(out.commands[0].kind(), HudCommandKind::StopPreview);
    assert_eq!(out.commands[0].generation, epoch_before.generation);
    let start = out.commands[1].clone();
    assert_eq!(start.kind(), HudCommandKind::Start);
    assert!(start.generation > epoch_before.generation);
    let HudCommandBody::Start(spec) = &start.body else {
        panic!("expected Start body");
    };
    assert_eq!(spec.target, RecordKind::Area);
    assert!(spec.clicks);
    assert!(!spec.keys);
    assert!(spec.microphone_on);
    assert!(!spec.system_audio_on);
    assert!(!spec.camera_on);
    assert_eq!(spec.camera, CAMERA_DEFAULT);
    assert_eq!(spec.camera_frame, HudCameraFrame::Circle);
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Setup);
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::Start
    );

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
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::RecordingStarted {
            session_id,
            generation,
            start_host_ns,
        } if *session_id == start.session_id
            && *generation == start.generation
            && *start_host_ns == START_NS
    )));
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(snapshot.timer_start_host_ns, Some(START_NS));
    assert!(!snapshot.effects.draw);
    assert!(snapshot.pending_cmd.is_none());
    assert_eq!(snapshot.elapsed_seconds(START_NS + 1_999_999_999), Some(1));
}

#[test]
fn start_validates_selection_rejects_unavailable_camera_and_handles_failed_start() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Window,
        area(),
    );
    let out = controller.handle_action(HudAction::Start, T0);
    assert!(out.commands.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().status,
        Some(ERR_SELECTION_WINDOW)
    );

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    for action in [
        HudAction::Tile(HudInputChannel::Camera),
        HudAction::Device(HudDevice::Camera("FaceTime HD Camera".into())),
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
        assert_camera_default_off(controller.snapshot().unwrap());
    }

    // Camera frame selection is a real persisted preference now.
    let out = controller.handle_action(
        HudAction::Option(HudOption::CameraFrame(HudCameraFrame::Square)),
        T0,
    );
    assert_eq!(
        controller.snapshot().unwrap().camera_frame,
        HudCameraFrame::Square
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Persist(HudPreference::Video(HudOption::CameraFrame(
            HudCameraFrame::Square
        )))
    )));
    assert_eq!(
        controller.snapshot().unwrap().status,
        None,
        "a valid frame choice clears the previous camera unavailable notice"
    );

    // Camera off still carries the remembered device and frame for live enable.
    let out = controller.handle_action(HudAction::Start, T0);
    let start = out.commands[1].clone();
    let HudCommandBody::Start(spec) = &start.body else {
        panic!("expected Start body");
    };
    assert!(!spec.camera_on);
    assert_eq!(spec.camera, CAMERA_DEFAULT);
    assert_eq!(spec.camera_frame, HudCameraFrame::Square);
    let failure = HudError::new("start_failed", "Could not start the recording");
    let out = controller.handle_ack(err(&start, failure.clone()), T0);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.status, Some(failure));
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Preview);
    let preview = command(&out, HudCommandKind::Preview);
    assert!(preview.generation > start.generation);
    let stale = controller.handle_ack(
        ok(
            &start,
            HudAckBody::Started {
                start_host_ns: START_NS,
            },
        ),
        START_NS,
    );
    assert!(stale.is_empty());
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Setup);
}

#[test]
fn start_and_preview_timeouts_report_visible_terminal_errors() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = controller.handle_action(HudAction::Start, T0);
    assert_eq!(controller.next_deadline_ns(), Some(T0 + COMMAND_TIMEOUT_NS));
    assert!(controller.expire(T0 + COMMAND_TIMEOUT_NS - 1).is_empty());
    let out = controller.expire(T0 + COMMAND_TIMEOUT_NS);
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.status, Some(ERR_COMMAND_TIMEOUT));
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Preview);
    assert!(
        out.commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::Preview)
    );

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let preview = controller.pending_command().cloned().unwrap();
    assert_eq!(preview.kind(), HudCommandKind::Preview);
    let out = controller.expire(T0 + COMMAND_TIMEOUT_NS);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.status, Some(ERR_COMMAND_TIMEOUT));
    assert!(snapshot.pending_cmd.is_none());
}

#[test]
fn live_audio_toggles_wait_for_ack_fail_without_flipping_and_reject_unavailable_camera() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let (_, started) = start_recording(&mut controller, T0);
    assert!(
        started
            .effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::RecordingStarted { .. }))
    );
    let epoch = controller.epoch().unwrap();

    let out = controller.handle_action(HudAction::Tile(HudInputChannel::SystemAudio), T0);
    let toggle = command(&out, HudCommandKind::SetInput(HudInputChannel::SystemAudio)).clone();
    assert_eq!(
        toggle.body,
        HudCommandBody::SetInput {
            channel: HudInputChannel::SystemAudio,
            on: true,
        }
    );
    assert!(!controller.snapshot().unwrap().devices.system_audio);
    let duplicate = controller.handle_action(HudAction::Tile(HudInputChannel::SystemAudio), T0);
    assert!(duplicate.commands.is_empty());
    let _ = controller.handle_ack(
        ok(
            &toggle,
            HudAckBody::Input {
                channel: HudInputChannel::SystemAudio,
                on: true,
                fallback: None,
            },
        ),
        T0,
    );
    assert!(controller.snapshot().unwrap().devices.system_audio);
    assert!(controller.snapshot().unwrap().pending_cmd.is_none());

    let failure = HudError::new("audio_failed", "The microphone is not available");
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Microphone), T0);
    let mute = command(&out, HudCommandKind::SetInput(HudInputChannel::Microphone)).clone();
    assert_eq!(
        mute.body,
        HudCommandBody::SetInput {
            channel: HudInputChannel::Microphone,
            on: false,
        }
    );
    assert!(controller.snapshot().unwrap().devices.microphone_on);
    let out = controller.handle_ack(err(&mute, failure.clone()), T0);
    assert!(out.commands.is_empty());
    assert!(controller.snapshot().unwrap().devices.microphone_on);
    assert_eq!(controller.snapshot().unwrap().status, Some(failure));
    assert!(controller.snapshot().unwrap().pending_cmd.is_none());

    // A failed mute stays on; the next action retries mute. Complete that
    // mute before enabling the microphone for the fallback check below.
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Microphone), T0);
    let retry_mute = command(&out, HudCommandKind::SetInput(HudInputChannel::Microphone)).clone();
    assert_eq!(
        retry_mute.body,
        HudCommandBody::SetInput {
            channel: HudInputChannel::Microphone,
            on: false,
        }
    );
    let out = controller.handle_ack(
        ok(
            &retry_mute,
            HudAckBody::Input {
                channel: HudInputChannel::Microphone,
                on: false,
                fallback: None,
            },
        ),
        T0,
    );
    assert!(out.commands.is_empty());
    assert!(!controller.snapshot().unwrap().devices.microphone_on);
    assert_eq!(controller.snapshot().unwrap().status, None);

    // Stale acks for wrong cmd/session/generation are ignored while pending.
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Microphone), T0);
    let enable = command(&out, HudCommandKind::SetInput(HudInputChannel::Microphone)).clone();
    assert_eq!(
        enable.body,
        HudCommandBody::SetInput {
            channel: HudInputChannel::Microphone,
            on: true,
        }
    );
    for stale in [
        HudAck {
            cmd_id: enable.cmd_id + 99,
            ..ok(
                &enable,
                HudAckBody::Input {
                    channel: HudInputChannel::Microphone,
                    on: true,
                    fallback: None,
                },
            )
        },
        HudAck {
            session_id: epoch.session_id + 9,
            ..ok(
                &enable,
                HudAckBody::Input {
                    channel: HudInputChannel::Microphone,
                    on: true,
                    fallback: None,
                },
            )
        },
        HudAck {
            generation: epoch.generation + 9,
            ..ok(
                &enable,
                HudAckBody::Input {
                    channel: HudInputChannel::Microphone,
                    on: true,
                    fallback: None,
                },
            )
        },
    ] {
        assert!(controller.handle_ack(stale, T0).is_empty());
        assert!(controller.snapshot().unwrap().pending_cmd.is_some());
    }
    let out = controller.handle_ack(
        ok(
            &enable,
            HudAckBody::Input {
                channel: HudInputChannel::Microphone,
                on: true,
                fallback: Some("USB Mic".into()),
            },
        ),
        T0,
    );
    let snapshot = controller.snapshot().unwrap();
    assert!(snapshot.devices.microphone_on);
    assert_eq!(snapshot.devices.microphone, "USB Mic");
    assert_eq!(snapshot.status, Some(ERR_MICROPHONE_FALLBACK));
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::InputFallback {
            channel: HudInputChannel::Microphone,
            device,
            ..
        } if device == "USB Mic"
    )));

    // An unavailable live camera toggle emits no SetInput and no preference.
    let out = controller.handle_action(HudAction::Tile(HudInputChannel::Camera), T0);
    assert!(out.commands.is_empty());
    assert!(
        !out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::Persist(_)))
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.status, Some(ERR_CAMERA_UNAVAILABLE));
    assert_camera_default_off(snapshot);
}

#[test]
fn levels_are_fenced_by_epoch_ordered_and_finite() {
    let (mut controller, opened) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let preview = command(&opened, HudCommandKind::Preview).clone();
    let old_generation = preview.generation;
    let _ = start_recording(&mut controller, T0);
    let epoch = controller.epoch().unwrap();

    let stale = HudStatus::Levels(HudLevelFrame {
        session_id: epoch.session_id,
        generation: old_generation,
        channel: HudMeterChannel::Microphone,
        peaks: [0.9; 5],
        host_ns: 10,
    });
    assert!(controller.handle_status(stale, T0).is_empty());
    assert!(controller.snapshot().unwrap().meters.microphone.is_none());

    let current = HudStatus::Levels(HudLevelFrame {
        session_id: epoch.session_id,
        generation: epoch.generation,
        channel: HudMeterChannel::Microphone,
        peaks: [0.2, 0.4, 0.6, 0.4, 0.2],
        host_ns: 50,
    });
    let _ = controller.handle_status(current, T0);
    assert_eq!(
        controller.snapshot().unwrap().meters.microphone,
        Some(HudMeterLevel {
            peaks: [0.2, 0.4, 0.6, 0.4, 0.2],
            host_ns: 50,
        })
    );
    let older = HudStatus::Levels(HudLevelFrame {
        session_id: epoch.session_id,
        generation: epoch.generation,
        channel: HudMeterChannel::Microphone,
        peaks: [1.0; 5],
        host_ns: 49,
    });
    let _ = controller.handle_status(older, T0);
    assert_eq!(
        controller
            .snapshot()
            .unwrap()
            .meters
            .microphone
            .unwrap()
            .host_ns,
        50
    );
    let invalid = HudStatus::Levels(HudLevelFrame {
        session_id: epoch.session_id,
        generation: epoch.generation,
        channel: HudMeterChannel::SystemAudio,
        peaks: [f32::NAN, 0.0, 0.0, 0.0, 0.0],
        host_ns: 60,
    });
    let _ = controller.handle_status(invalid, T0);
    assert!(controller.snapshot().unwrap().meters.system_audio.is_none());
    let system = HudStatus::Levels(HudLevelFrame {
        session_id: epoch.session_id,
        generation: epoch.generation,
        channel: HudMeterChannel::SystemAudio,
        peaks: [1.4, 0.3, 0.0, 0.0, 0.0],
        host_ns: 61,
    });
    let _ = controller.handle_status(system, T0);
    assert_eq!(
        controller
            .snapshot()
            .unwrap()
            .meters
            .system_audio
            .unwrap()
            .peaks[0],
        1.0
    );
}
