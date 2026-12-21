#![allow(dead_code, clippy::unwrap_used)]

use super::controller::HudController;
use super::state::{HudAvailability, HudEntry, HudEnvironment, HudOpenRequest, HudOutput};
use crate::app_settings::RecordKind;
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_DEFAULT, HudAck, HudAckBody, HudCameraFrame, HudCommand, HudCommandKind, HudDisplay,
    HudError, HudSelection, HudSnapshot, HudWindow,
};

pub(crate) const T0: u64 = 1_000_000_000;
pub(crate) const START_NS: u64 = 2_000_000_000;

pub(crate) fn display() -> HudDisplay {
    HudDisplay {
        id: 1,
        frame: [0.0, 0.0, 1440.0, 900.0],
        visible_frame: [0.0, 25.0, 1440.0, 875.0],
        scale: 2.0,
        safe_top: 25.0,
    }
}

pub(crate) fn area() -> HudSelection {
    HudSelection::area(display(), [100.0, 120.0, 480.0, 300.0])
}

pub(crate) fn full() -> HudSelection {
    HudSelection::full_display(display())
}

pub(crate) fn window(id: u32, frame: [f32; 4]) -> HudWindow {
    HudWindow {
        id,
        label: "Editor".into(),
        frame,
    }
}

pub(crate) fn environment() -> HudEnvironment {
    HudEnvironment {
        displays: vec![display()],
        windows: Vec::new(),
    }
}

pub(crate) fn availability() -> HudAvailability {
    HudAvailability {
        microphones: vec!["Studio Display Microphone".into()],
        system_audio_available: true,
    }
}

pub(crate) fn request(target: RecordKind, selection: HudSelection) -> HudOpenRequest {
    HudOpenRequest {
        entry: HudEntry::Toolbar,
        target,
        selection,
    }
}

pub(crate) fn setup(
    settings: super::settings::HudSettings,
    availability: HudAvailability,
    environment: HudEnvironment,
    target: RecordKind,
    selection: HudSelection,
) -> (HudController, HudOutput) {
    let mut controller = HudController::default();
    let _ = controller.set_availability(availability, T0);
    let _ = controller.set_environment(environment);
    let _ = controller.apply_settings(settings, T0);
    let out = controller.open(request(target, selection), T0);
    (controller, out)
}

pub(crate) fn ok(command: &HudCommand, body: HudAckBody) -> HudAck {
    HudAck {
        cmd_id: command.cmd_id,
        session_id: command.session_id,
        generation: command.generation,
        result: Ok(body),
    }
}

pub(crate) fn err(command: &HudCommand, error: HudError) -> HudAck {
    HudAck::failed(command, error)
}

pub(crate) fn command<'a>(out: &'a HudOutput, kind: HudCommandKind) -> &'a HudCommand {
    out.commands
        .iter()
        .find(|command| command.kind() == kind)
        .unwrap_or_else(|| panic!("missing {kind:?} in {:?}", out.commands))
}

pub(crate) fn start_recording(
    controller: &mut HudController,
    now_ns: u64,
) -> (HudCommand, HudOutput) {
    let _ = controller.handle_action(
        crate::rune_ui::capture_capsule::hud::contract::HudAction::Start,
        now_ns,
    );
    let command = controller.pending_command().cloned().unwrap();
    assert_eq!(command.kind(), HudCommandKind::Start);
    let out = controller.handle_ack(
        ok(
            &command,
            HudAckBody::Started {
                start_host_ns: START_NS,
            },
        ),
        START_NS,
    );
    (command, out)
}

/// Default catalog-less setup state: camera off, default device remembered,
/// no listed devices, unavailable, and the default Circle frame.
pub(crate) fn assert_camera_default_off(snapshot: &HudSnapshot) {
    assert!(snapshot.devices.cameras.is_empty());
    assert!(snapshot.devices.camera_labels.is_empty());
    assert_eq!(snapshot.devices.camera, CAMERA_DEFAULT);
    assert!(!snapshot.devices.camera_on);
    assert!(!snapshot.devices.camera_available);
    assert_eq!(snapshot.camera_frame, HudCameraFrame::Circle);
}
