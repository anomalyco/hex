#![allow(unused_imports, clippy::unwrap_used)]

use super::controller::HudController;
use super::settings::HudSettings;
use super::state::*;
use super::support_tests::*;
use crate::app_settings::RecordKind;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAckBody, HudAction, HudCommandBody, HudCommandKind, HudError, HudPhase, HudSelection,
};

fn start_spec(out: &HudOutput) -> &crate::rune_ui::capture_capsule::hud::contract::HudStartSpec {
    let start = out
        .commands
        .iter()
        .find(|command| command.kind() == HudCommandKind::Start)
        .expect("missing Start command");
    let HudCommandBody::Start(spec) = &start.body else {
        panic!("expected Start body");
    };
    spec
}

#[test]
fn direct_open_preserves_exact_picker_area_without_preview_or_second_click() {
    let mut controller = HudController::default();
    let _ = controller.set_availability(availability(), T0);
    let _ = controller.set_environment(environment());
    let _ = controller.apply_settings(HudSettings::default(), T0);
    let exact = HudSelection::area(display(), [100.0, 120.0, 36.0, 36.0]);
    assert!(
        !exact.valid_for(RecordKind::Area),
        "picker recording areas may be smaller than the setup editor minimum"
    );
    let out = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection: exact.clone(),
        },
        T0,
    );
    assert!(out.commands.is_empty(), "direct open starts no preview");
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::SessionOpened {
            entry: HudEntry::Direct,
            ..
        }
    )));
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Setup);
    assert_eq!(snapshot.target, RecordKind::Area);
    assert_eq!(snapshot.selection, exact);
    assert!(snapshot.pending_cmd.is_none());

    let out = controller.handle_action(HudAction::Start, T0);
    assert_eq!(
        out.commands.len(),
        1,
        "no StopPreview precedes direct Start"
    );
    let start = &out.commands[0];
    assert_eq!(start.kind(), HudCommandKind::Start);
    let spec = start_spec(&out);
    assert_eq!(spec.target, RecordKind::Area);
    assert_eq!(spec.selection, exact);
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::Start
    );

    let changed = HudSettings {
        target: RecordKind::Screen,
        show_clicks: false,
        ..HudSettings::default()
    };
    let out = controller.apply_settings(changed, T0);
    assert!(out.commands.is_empty());
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.selection, exact);
    assert_eq!(snapshot.target, RecordKind::Area);
    assert_eq!(snapshot.pending_cmd.unwrap().kind, HudCommandKind::Start);

    let started = controller.handle_ack(
        ok(
            start,
            HudAckBody::Started {
                start_host_ns: START_NS,
            },
        ),
        START_NS,
    );
    assert!(
        started
            .effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::RecordingStarted { .. }))
    );
    let snapshot = controller.snapshot().unwrap();
    assert_eq!(snapshot.phase, HudPhase::Recording);
    assert_eq!(snapshot.selection, exact);
    assert_eq!(snapshot.timer_start_host_ns, Some(START_NS));
}

#[test]
fn direct_open_preserves_exact_window_and_global_display_targets() {
    let mut controller = HudController::default();
    let win = window(9, [200.0, 150.0, 500.0, 300.0]);
    let env = HudEnvironment {
        displays: vec![display()],
        windows: vec![win.clone()],
    };
    let _ = controller.set_availability(availability(), T0);
    let _ = controller.set_environment(env);
    let _ = controller.apply_settings(HudSettings::default(), T0);
    let selection = HudSelection::window(display(), win);
    let out = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Window,
            selection: selection.clone(),
        },
        T0,
    );
    assert!(out.commands.is_empty());
    let out = controller.handle_action(HudAction::Start, T0);
    let spec = start_spec(&out);
    assert_eq!(spec.target, RecordKind::Window);
    assert_eq!(spec.selection, selection);
    assert_eq!(spec.selection.window.as_ref().unwrap().id, 9);
    assert_eq!(spec.selection.frame, [200.0, 150.0, 500.0, 300.0]);

    let mut controller = HudController::default();
    let _ = controller.set_environment(environment());
    let _ = controller.apply_settings(HudSettings::default(), T0);
    let selection = full();
    let out = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Screen,
            selection: selection.clone(),
        },
        T0,
    );
    assert!(out.commands.is_empty());
    let out = controller.handle_action(HudAction::Start, T0);
    let spec = start_spec(&out);
    assert_eq!(spec.target, RecordKind::Screen);
    assert_eq!(spec.selection, selection);
    assert_eq!(spec.selection.frame, display().frame);
}

#[test]
fn direct_open_rejects_invalid_exact_selection_without_opening() {
    let mut controller = HudController::default();
    let _ = controller.set_environment(environment());
    let outside = HudSelection::area(display(), [1400.0, 100.0, 100.0, 100.0]);
    let out = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection: outside,
        },
        T0,
    );
    assert!(out.is_empty());
    assert!(controller.snapshot().is_none());
}

#[test]
fn disabled_gate_closes_discarded_recording_without_preview() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let out = controller.set_enabled(false, T0);
    assert!(out.is_empty());
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Recording);

    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let out = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0 + 1);
    assert!(controller.snapshot().is_none());
    assert!(
        out.commands
            .iter()
            .all(|command| command.kind() != HudCommandKind::Preview)
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::SetupClosed,
            ..
        }
    )));
    assert!(
        !out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::SessionReset { .. }))
    );
}

#[test]
fn disabled_gate_rejects_fresh_and_permission_opens_until_reenabled() {
    let mut controller = HudController::default();
    let _ = controller.set_availability(availability(), T0);
    let _ = controller.set_environment(environment());
    let _ = controller.apply_settings(HudSettings::default(), T0);
    let _ = controller.open(
        HudOpenRequest {
            entry: HudEntry::Toolbar,
            target: RecordKind::Area,
            selection: area(),
        },
        T0,
    );
    assert!(controller.snapshot().is_some());
    let opened = controller.set_enabled(false, T0);
    assert!(controller.snapshot().is_none());
    assert!(
        opened
            .commands
            .iter()
            .all(|command| command.kind() != HudCommandKind::Preview)
    );

    let open = controller.open(
        HudOpenRequest {
            entry: HudEntry::Toolbar,
            target: RecordKind::Area,
            selection: area(),
        },
        T0 + 1,
    );
    assert!(open.is_empty());
    assert!(controller.snapshot().is_none());
    let direct = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection: HudSelection::area(display(), [10.0, 20.0, 36.0, 36.0]),
        },
        T0 + 2,
    );
    assert!(direct.is_empty());
    assert!(controller.snapshot().is_none());
    controller.await_permission(HudOpenRequest {
        entry: HudEntry::Toolbar,
        target: RecordKind::Area,
        selection: area(),
    });
    assert!(controller.pending_permission().is_none());
    assert!(controller.permission_resolved(true, T0 + 3).is_empty());
    assert!(controller.snapshot().is_none());

    let _ = controller.set_enabled(true, T0 + 4);
    let reopened = controller.open_direct(
        HudOpenRequest {
            entry: HudEntry::Direct,
            target: RecordKind::Area,
            selection: HudSelection::area(display(), [10.0, 20.0, 36.0, 36.0]),
        },
        T0 + 5,
    );
    assert!(reopened.commands.is_empty());
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Setup);
    let start = controller.handle_action(HudAction::Start, T0 + 6);
    assert_eq!(
        command(&start, HudCommandKind::Start).kind(),
        HudCommandKind::Start
    );
}

#[test]
fn unavailable_pending_start_discards_without_preview_and_gate_disabled_recording_stops() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.handle_action(HudAction::Start, T0);
    let start = command(&out, HudCommandKind::Start).clone();
    let _ = controller.presentation_unavailable(T0);
    let _ = controller.handle_ack(
        ok(
            &start,
            HudAckBody::Started {
                start_host_ns: START_NS,
            },
        ),
        START_NS,
    );
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Recording);
    let _ = controller.handle_action(HudAction::AskDiscard, START_NS + 1);
    let out = controller.handle_action(HudAction::ConfirmDiscard, START_NS + 1);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let out = controller.handle_ack(ok(&discard, HudAckBody::Discarded), START_NS + 2);
    assert!(controller.snapshot().is_none());
    assert!(
        out.commands
            .iter()
            .all(|command| command.kind() != HudCommandKind::Preview)
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::SetupClosed,
            ..
        }
    )));

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.handle_action(HudAction::Start, T0);
    let start = command(&out, HudCommandKind::Start).clone();
    let _ = controller.set_enabled(false, T0);
    let out = controller.handle_ack(
        ok(
            &start,
            HudAckBody::Started {
                start_host_ns: START_NS,
            },
        ),
        START_NS,
    );
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::RecordingStarted { .. }))
    );
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Recording);
    let out = controller.stop_recording(START_NS + 1);
    let finish = command(&out, HudCommandKind::Finish).clone();
    let session_id = finish.session_id;
    let out = controller.handle_ack(ok(&finish, HudAckBody::Finished), START_NS + 2);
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
}

#[test]
fn disabled_gate_closes_failed_start_and_availability_race_without_preview() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.handle_action(HudAction::Start, T0);
    let start = command(&out, HudCommandKind::Start).clone();
    let out = controller.set_enabled(false, T0);
    assert!(out.is_empty());
    assert_eq!(
        controller.snapshot().unwrap().pending_cmd.unwrap().kind,
        HudCommandKind::Start
    );

    let mut changed = availability();
    changed.system_audio_available = false;
    let out = controller.set_availability(changed, T0);
    assert!(out.commands.is_empty());
    assert!(controller.snapshot().unwrap().pending_cmd.is_some());

    let out = controller.handle_ack(
        err(
            &start,
            HudError::new("start_failed", "The recording stopped"),
        ),
        T0 + 1,
    );
    assert!(controller.snapshot().is_none());
    assert!(
        !out.commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::Preview)
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::SetupClosed,
            ..
        }
    )));

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.set_enabled(false, T0);
    assert!(
        out.commands
            .iter()
            .all(|command| command.kind() != HudCommandKind::Preview)
    );
    assert!(controller.snapshot().is_none());
    let mut changed = availability();
    changed.microphones = vec!["Other Mic".into()];
    let out = controller.set_availability(changed, T0 + 1);
    assert!(out.commands.is_empty());
    assert!(controller.snapshot().is_none());
}

#[test]
fn unavailable_closes_setup_releases_preview_and_allows_reopen() {
    let (mut controller, opened) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let preview = command(&opened, HudCommandKind::Preview).clone();
    assert_eq!(controller.pending_command(), Some(&preview));
    let out = controller.presentation_unavailable(T0);
    assert!(controller.snapshot().is_none());
    assert!(
        out.commands
            .iter()
            .all(|command| command.kind() != HudCommandKind::Preview)
    );
    assert!(
        out.commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::StopPreview)
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::SetupClosed,
            ..
        }
    )));

    let out = controller.open(
        HudOpenRequest {
            entry: HudEntry::Toolbar,
            target: RecordKind::Area,
            selection: area(),
        },
        T0 + 1,
    );
    let reopened = controller.snapshot().unwrap().clone();
    assert!(reopened.session_id > preview.session_id);
    assert_eq!(reopened.phase, HudPhase::Setup);
    assert!(
        out.commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::Preview)
    );
    assert!(
        controller
            .handle_ack(ok(&preview, HudAckBody::Preview), T0 + 2)
            .is_empty()
    );
    assert_eq!(controller.snapshot().unwrap(), &reopened);
}

#[test]
fn abandon_setup_drops_unsent_pending_start_and_preserves_recording() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.handle_action(HudAction::Start, T0);
    let _start = command(&out, HudCommandKind::Start).clone();
    assert!(controller.snapshot().unwrap().pending_cmd.is_some());
    let out = controller.abandon_setup(T0 + 1);
    assert!(controller.snapshot().is_none());
    assert!(
        out.commands
            .iter()
            .all(|command| command.kind() != HudCommandKind::Preview)
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::SetupClosed,
            ..
        }
    )));

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let before = controller.snapshot().unwrap().clone();
    assert!(controller.abandon_setup(T0 + 1).is_empty());
    assert_eq!(controller.snapshot().unwrap(), &before);
}

#[test]
fn unavailable_pending_start_keeps_active_take_or_closes_failed_start() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.handle_action(HudAction::Start, T0);
    let start = command(&out, HudCommandKind::Start).clone();
    let out = controller.presentation_unavailable(T0);
    assert!(out.is_empty());
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Setup);
    let out = controller.handle_ack(
        ok(
            &start,
            HudAckBody::Started {
                start_host_ns: START_NS,
            },
        ),
        START_NS,
    );
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Recording);
    assert!(
        out.effects
            .iter()
            .any(|effect| matches!(effect, HudEffect::RecordingStarted { .. }))
    );
    let out = controller.stop_recording(START_NS + 1);
    let finish = command(&out, HudCommandKind::Finish).clone();
    let session_id = finish.session_id;
    let _ = controller.handle_ack(ok(&finish, HudAckBody::Finished), START_NS + 2);
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Processing);
    let _ = controller.finish_delivery(session_id, Ok(()));
    assert!(controller.snapshot().is_none());

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let out = controller.handle_action(HudAction::Start, T0);
    let start = command(&out, HudCommandKind::Start).clone();
    let _ = controller.presentation_unavailable(T0);
    let out = controller.handle_ack(
        err(
            &start,
            HudError::new("start_failed", "The recording stopped"),
        ),
        T0 + 1,
    );
    assert!(controller.snapshot().is_none());
    assert!(
        !out.commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::Preview)
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::SetupClosed,
            ..
        }
    )));
    let out = controller.abandon_setup(T0 + 2);
    assert!(out.is_empty());
}

#[test]
fn unavailable_recording_is_preserved_and_discard_closes_setup_without_preview() {
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let out = controller.presentation_unavailable(T0);
    assert!(out.is_empty());
    assert_eq!(controller.snapshot().unwrap().phase, HudPhase::Recording);
    let out = controller.stop_recording(T0 + 1);
    assert_eq!(
        command(&out, HudCommandKind::Finish).kind(),
        HudCommandKind::Finish
    );

    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let _ = start_recording(&mut controller, T0);
    let _ = controller.presentation_unavailable(T0);
    let _ = controller.handle_action(HudAction::AskDiscard, T0);
    let out = controller.handle_action(HudAction::ConfirmDiscard, T0);
    let discard = command(&out, HudCommandKind::Discard).clone();
    let out = controller.handle_ack(ok(&discard, HudAckBody::Discarded), T0 + 1);
    assert!(controller.snapshot().is_none());
    assert!(
        !out.commands
            .iter()
            .any(|command| command.kind() == HudCommandKind::Preview)
    );
    assert!(out.effects.iter().any(|effect| matches!(
        effect,
        HudEffect::Closed {
            reason: HudCloseReason::SetupClosed,
            ..
        }
    )));
}

#[test]
fn open_settings_action_is_inert_in_setup_and_recording() {
    let mut idle = HudController::default();
    assert!(idle.handle_action(HudAction::OpenSettings, T0).is_empty());
    let (mut controller, _) = setup(
        HudSettings::default(),
        availability(),
        environment(),
        RecordKind::Area,
        area(),
    );
    let before = controller.snapshot().unwrap().clone();
    assert!(
        controller
            .handle_action(HudAction::OpenSettings, T0)
            .is_empty()
    );
    assert_eq!(controller.snapshot().unwrap(), &before);
    let _ = start_recording(&mut controller, T0);
    let before = controller.snapshot().unwrap().clone();
    assert!(
        controller
            .handle_action(HudAction::OpenSettings, T0)
            .is_empty()
    );
    assert_eq!(controller.snapshot().unwrap(), &before);
}
