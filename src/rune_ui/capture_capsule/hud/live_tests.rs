use super::super::contract::{HudError, HudPending, HudSelection, HudWindow};
use super::super::live_view;
use super::super::placement::MARGIN;
use super::*;
use crate::app_settings::RecordKind;
use crate::rune_ui::controls::Paint;
use rune::{Cx, El, Env, KeyEvent, Mods, Runtime, el};

fn recording() -> HudSnapshot {
    let display = HudDisplay {
        id: 9,
        frame: [-960.0, 24.0, 960.0, 700.0],
        visible_frame: [-960.0, 48.0, 960.0, 676.0],
        scale: 2.0,
        safe_top: 24.0,
    };
    let mut s = HudSnapshot::new(1, RecordKind::Screen, HudSelection::full_display(display));
    s.phase = HudPhase::Recording;
    s.timer_start_host_ns = Some(3_000_000_000);
    s
}

fn target_recording(target: RecordKind, selection: HudSelection) -> HudSnapshot {
    let mut s = HudSnapshot::new(1, target, selection);
    s.phase = HudPhase::Recording;
    s.timer_start_host_ns = Some(3_000_000_000);
    s
}

fn area_at(local_frame: [f32; 4]) -> HudSnapshot {
    let display = recording().selection.display;
    let [dx, dy, ..] = display.frame;
    let [x, y, w, h] = local_frame;
    target_recording(
        RecordKind::Area,
        HudSelection::area(display, [dx + x, dy + y, w, h]),
    )
}

fn window_at(frame: [f32; 4]) -> HudSnapshot {
    let display = recording().selection.display;
    target_recording(
        RecordKind::Window,
        HudSelection::window(
            display,
            HudWindow {
                id: 11,
                label: "Window".into(),
                frame,
            },
        ),
    )
}

fn placed_bounds(s: &HudSnapshot) -> [f32; 4] {
    let mut state = LiveState::default();
    state.sync(s, 0.0, 0, false);
    state.placement(s).bounds()
}

#[test]
fn geometry_is_local_uniformly_scaled_and_reset_for_a_new_session() {
    let mut s = recording();
    let mut state = LiveState::default();
    state.sync(&s, 0.0, 0, false);
    assert_eq!(state.placement(&s).bounds(), [307.0, 644.0, 346.0, 44.0]);
    let display = s.selection.display;
    let origin = state.placement(&s).origin;
    assert_eq!(
        state.arrow(display, origin, &Key::Up),
        Some(HudAction::MoveBar {
            display_id: 9,
            origin: [307.0, 634.0]
        })
    );
    state.move_to(display, [999.0, -90.0]);
    assert_eq!(state.placement(&s).origin, [610.0, 4.0]);
    state.move_to(display, [-1.0, 700.0]);
    assert_eq!(state.placement(&s).origin, [4.0, 652.0]);
    s.session_id += 1;
    state.sync(&s, 0.1, 0, false);
    assert_eq!(state.placement(&s).origin, [307.0, 644.0]);
    s.selection.display.frame[2] = 181.0;
    assert_eq!(state.placement(&s).bounds(), [4.0, 666.0, 173.0, 22.0]);
    s.selection.display.frame[2] = 185.0;
    let [x, y, w, h] = state.placement(&s).bounds();
    // Fractional scaling preserves both edge insets, aspect ratio and bottom gap.
    assert!((x - 4.0).abs() < 0.001);
    assert!((x + w - 181.0).abs() < 0.001);
    assert!((h - w * 44.0 / 346.0).abs() < 0.001);
    assert!((y + h - 688.0).abs() < 0.001);
    s.selection.display.frame[2] = 354.0;
    assert_eq!(state.placement(&s).scale, 1.0);
}

#[test]
fn default_bar_clears_the_dock_using_the_visible_frame() {
    let mut s = recording();
    let mut state = LiveState::default();
    state.sync(&s, 0.0, 0, false);
    let [x, y, w, h] = state.placement(&s).bounds();
    assert_eq!([x, y, w, h], [307.0, 644.0, 346.0, 44.0]);
    assert_eq!(y + h, 688.0);

    s.selection.display.visible_frame[3] -= 56.0;
    let mut docked = LiveState::default();
    docked.sync(&s, 0.0, 0, false);
    let [x, y, w, h] = docked.placement(&s).bounds();
    let dock_top = s.selection.display.visible_frame[1] + s.selection.display.visible_frame[3]
        - s.selection.display.frame[1];
    assert_eq!(dock_top, 644.0);
    assert_eq!(x + w * 0.5, 480.0);
    assert_eq!(y + h, dock_top - 12.0);
    assert!(y + h < dock_top);
}

#[test]
fn bar_shape_matches_area_selection_edges() {
    // Top-left wide area: below, centered on the area.
    let top_left = area_at([40.0, 60.0, 500.0, 200.0]);
    let [x, y, w, _] = placed_bounds(&top_left);
    assert!(y > 260.0);
    assert!((x + w * 0.5 - 290.0).abs() < 0.5);

    // Bottom-left wide area: above, centered (not to the right).
    let bottom_left = area_at([40.0, 520.0, 500.0, 160.0]);
    let [x, y, w, h] = placed_bounds(&bottom_left);
    assert!(y + h < 520.0);
    assert!((x + w * 0.5 - 290.0).abs() < 0.5);

    // Left-half tall area: right, vertically centered.
    let left_half = area_at([0.0, 0.0, 480.0, 700.0]);
    let [x, y, _, h] = placed_bounds(&left_half);
    assert!(x > 480.0);
    assert!((y + h * 0.5 - 350.0).abs() < 0.5);
}

#[test]
fn partially_offscreen_window_anchors_to_the_visible_display_edge() {
    // Window extends past the left display edge; only its visible part counts.
    let left = window_at([-1200.0, 100.0, 420.0, 80.0]);
    let [x, y, w, _] = placed_bounds(&left);
    assert_eq!(x, MARGIN);
    assert!(y > 156.0);
    assert!(x + w <= 960.0 - MARGIN);

    // Window extends past the right display edge; it clamps to the right edge.
    let right = window_at([-200.0, 100.0, 260.0, 80.0]);
    let [x, y, w, _] = placed_bounds(&right);
    assert_eq!(x + w, 960.0 - MARGIN);
    assert!(y > 156.0);
}

#[test]
fn arrow_nudges_from_the_anchored_origin_and_move_to_lasts_until_a_new_session() {
    let mut s = recording();
    let display = s.selection.display;
    let mut state = LiveState::default();
    state.sync(&s, 0.0, 0, false);
    let anchored = state.placement(&s).origin;
    assert_eq!(anchored, [307.0, 644.0]);
    assert_eq!(
        state.arrow(display, anchored, &Key::Up),
        Some(HudAction::MoveBar {
            display_id: 9,
            origin: [307.0, 634.0]
        })
    );
    // A rapid second keypress accumulates on top of the first nudge.
    assert_eq!(
        state.arrow(display, anchored, &Key::Right),
        Some(HudAction::MoveBar {
            display_id: 9,
            origin: [317.0, 634.0]
        })
    );
    assert_eq!(
        state.move_to(display, [140.0, 210.0]),
        HudAction::MoveBar {
            display_id: 9,
            origin: [140.0, 210.0]
        }
    );
    assert_eq!(state.placement(&s).origin, [140.0, 210.0]);
    assert_eq!(
        state.arrow(display, anchored, &Key::Left),
        Some(HudAction::MoveBar {
            display_id: 9,
            origin: [130.0, 210.0]
        })
    );
    s.session_id += 1;
    state.sync(&s, 0.1, 0, false);
    assert_eq!(state.placement(&s).origin, anchored);
}

#[test]
fn processing_pill_inherits_the_anchored_bar_for_a_top_left_area() {
    let mut snapshot = area_at([40.0, 60.0, 500.0, 200.0]);
    snapshot.phase = HudPhase::Processing;
    let bar = LiveState::default().placement(&snapshot).bounds();
    assert!(bar[1] > 260.0);
    let mut fixture = Fixture {
        host: Host::default(),
        snapshot,
    };
    poll(
        &mut fixture.host,
        &fixture.snapshot,
        0,
        true,
        &mut Tx::default(),
    );
    let mut rt = Runtime::new(fixture, view, (960.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let pill = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("hud-processing"))
        .unwrap();
    assert_eq!(pill.rect[1], bar[1]);
    assert_eq!(pill.rect[3], 44.0);
    assert!((pill.rect[0] + pill.rect[2] * 0.5 - (bar[0] + bar[2] * 0.5)).abs() < 0.5);
}

#[test]
fn processing_keeps_live_bar_placement_and_advances_its_animation() {
    let mut s = recording();
    let display = s.selection.display;
    let mut local = LiveState::default();
    assert!(local.sync(&s, 0.0, 0, false));
    let moved = local.move_to(display, [120.0, 200.0]);
    match moved {
        HudAction::MoveBar { origin, .. } => assert_eq!(origin, [120.0, 200.0]),
        other => panic!("unexpected action {other:?}"),
    }
    let bounds = local.placement(&s).bounds();
    s.phase = HudPhase::Processing;
    assert!(local.sync(&s, 1.0, 0, false));
    assert_eq!(local.placement(&s).bounds(), bounds);
    assert_eq!(local.processing_seconds(), 0.0);
    assert!(!local.reduced());
    assert!(local.sync(&s, 1.5, 0, true));
    assert!((local.processing_seconds() - 0.5).abs() < 1e-6);
    assert!(local.reduced());
    s.phase = HudPhase::Recording;
    assert!(local.sync(&s, 2.0, 0, false));
    assert_eq!(local.placement(&s).bounds(), bounds);
    assert_eq!(local.processing_seconds(), 0.0);
}

#[test]
fn processing_pill_is_centered_on_the_live_bar_with_status_semantics() {
    let mut snapshot = recording();
    snapshot.phase = HudPhase::Processing;
    let mut fixture = Fixture {
        host: Host::default(),
        snapshot,
    };
    poll(
        &mut fixture.host,
        &fixture.snapshot,
        0,
        true,
        &mut Tx::default(),
    );
    let mut rt = Runtime::new(fixture, view, (960.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let pill = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("hud-processing"))
        .unwrap();
    // The live bar rests at [307, 644, 346, 44], centered at x = 480.
    assert_eq!(pill.rect[1], 644.0);
    assert_eq!(pill.rect[3], 44.0);
    assert!((pill.rect[0] + pill.rect[2] * 0.5 - 480.0).abs() < 0.5);
    assert_eq!(pill.radius, 14.0);
    assert_eq!(pill.role, "status");
    assert_eq!(pill.accessible_name.as_deref(), Some(tr("Processing…")));
    assert!(rt.find("hud-live").is_none());
    assert!(rt.find(Control::Finish.key()).is_none());
    assert!(rt.hit_regions().is_empty());
}

#[test]
fn timer_tracks_ack_and_confirmation_only_expires_while_idle() {
    let mut s = recording();
    let mut local = LiveState::default();
    local.sync(&s, 10.0, 3_999_999_999, false);
    assert_eq!(local.timer(), "0:00");
    s.confirming_discard = true;
    local.sync(&s, 20.0, 64_900_000_000, false);
    assert_eq!(local.timer(), "1:01");
    assert_eq!(local.motion, Some((0.0, 3.0)));
    assert!(!local.expired(23.999));
    local.hovered = true;
    local.sync(&s, 24.0, 3_604_000_000_000, false);
    assert_eq!(local.timer(), "60:01");
    assert!(local.motion.is_none());
    assert!(!local.expired(24.0));
    local.hovered = false;
    local.focus(Control::Keep, true, true);
    assert!(!local.expired(24.1));
    local.focus(Control::Keep, false, false);
    assert!(local.expired(24.2));
    assert!(!local.expired(24.3));
    s.confirming_discard = false;
    local.sync(&s, 25.0, 0, false);
    assert_eq!(local.motion, Some((0.0, -3.0)));
    local.sync(&s, 25.01, 0, true);
    assert!(local.motion.is_none());
}

#[test]
fn tooltip_delays_pointer_but_focus_replaces_it_immediately() {
    let mut tip = Tooltip::default();
    let mut tx = Tx::default();
    tip.hover("first", true, &mut tx);
    assert!(!tip.poll(1.499));
    assert_eq!(tip.visible(), None);
    assert!(tip.poll(1.5));
    assert_eq!(tip.visible(), Some("first"));
    tip.focus("second", true);
    tip.hover("first", false, &mut tx);
    assert_eq!(tip.visible(), Some("second"));
    assert!(
        tip.view(Paint::new(false, 1.0), "Draw", Some("Draw"))
            .is_none()
    );
    tip.focus("second", false);
    assert_eq!(tip.visible(), None);
    tip.hover("third", true, &mut tx);
    tip.hide();
    assert!(!tip.poll(5.0));
    assert_eq!(tip.visible(), None);
}

#[test]
fn unacknowledged_commands_do_not_flip_switches_or_duplicate_commands() {
    let mut s = recording();
    s.devices.microphone_on = false;
    s.devices.camera_available = true;
    for (control, channel) in [
        (Control::Mic, HudInputChannel::Microphone),
        (Control::Audio, HudInputChannel::SystemAudio),
        (Control::Camera, HudInputChannel::Camera),
    ] {
        assert_eq!(control.active(&s), Some(false));
        assert_eq!(control.action(&s), Some(HudAction::Tile(channel)));
        s.pending_cmd = Some(HudPending {
            cmd_id: 2,
            kind: HudCommandKind::SetInput(channel),
        });
        assert_eq!(control.action(&s), None);
        assert_eq!(control.active(&s), Some(false));
        s.pending_cmd = None;
    }
    assert_eq!(Control::Discard.action(&s), None);
    s.devices.camera_available = false;
    assert_eq!(Control::Camera.action(&s), None);
    assert_eq!(Control::Camera.active(&s), None);
    s.confirming_discard = true;
    assert_eq!(Control::Discard.action(&s), Some(HudAction::ConfirmDiscard));
    assert_eq!(Control::Finish.action(&s), Some(HudAction::Finish));
    assert_eq!(Control::Mic.action(&s), None);
}

#[derive(Default)]
struct Host {
    local: LiveState,
    actions: Vec<HudAction>,
}

impl LiveHost for Host {
    fn live_state(&mut self) -> &mut LiveState {
        &mut self.local
    }
    fn send(&mut self, action: HudAction, _: &mut Tx) {
        self.actions.push(action);
    }
}

#[test]
fn only_camera_wait_allows_recording_decisions_and_never_a_second_finish() {
    let mut s = recording();
    s.devices.camera_available = true;
    for kind in [
        HudCommandKind::SetInput(HudInputChannel::Camera),
        HudCommandKind::SetInput(HudInputChannel::Microphone),
        HudCommandKind::SetInput(HudInputChannel::SystemAudio),
        HudCommandKind::Finish,
        HudCommandKind::Discard,
    ] {
        s.pending_cmd = Some(HudPending { cmd_id: 3, kind });
        let camera = kind == HudCommandKind::SetInput(HudInputChannel::Camera);
        for confirming in [false, true] {
            s.confirming_discard = confirming;
            assert_eq!(
                Control::Finish.action(&s),
                camera.then_some(HudAction::Finish)
            );
            assert_eq!(
                Control::Ask.action(&s),
                (camera && !confirming).then_some(HudAction::AskDiscard)
            );
            assert_eq!(
                Control::Keep.action(&s),
                (camera && confirming).then_some(HudAction::Keep)
            );
            assert_eq!(
                Control::Discard.action(&s),
                (camera && confirming).then_some(HudAction::ConfirmDiscard)
            );
            for tool in [Control::Mic, Control::Audio, Control::Camera, Control::Draw] {
                assert_eq!(tool.action(&s), None);
            }
        }
    }
}

#[test]
fn escape_and_idle_timeout_can_keep_a_take_during_camera_wait() {
    let mut s = recording();
    s.pending_cmd = Some(HudPending {
        cmd_id: 3,
        kind: HudCommandKind::SetInput(HudInputChannel::Camera),
    });
    let mut host = Host::default();
    let mut tx = Tx::default();
    assert!(escape(&mut host, &s, &mut tx));
    s.confirming_discard = true;
    assert!(escape(&mut host, &s, &mut tx));
    assert_eq!(host.actions, [HudAction::AskDiscard, HudAction::Keep]);
    host.actions.clear();
    host.local.sync(&s, tx.clock() - CONFIRM_SECONDS, 0, true);
    poll(&mut host, &s, 0, true, &mut tx);
    poll(&mut host, &s, 0, true, &mut tx);
    assert_eq!(host.actions, [HudAction::Keep]);
}

#[test]
fn escape_keeps_before_leaving_draw_or_asking_to_discard() {
    let mut s = recording();
    let mut host = Host::default();
    let mut tx = Tx::default();
    s.confirming_discard = true;
    s.effects.draw = true;
    assert!(escape(&mut host, &s, &mut tx));
    s.confirming_discard = false;
    assert!(escape(&mut host, &s, &mut tx));
    s.effects.draw = false;
    assert!(escape(&mut host, &s, &mut tx));
    assert_eq!(
        host.actions,
        [
            HudAction::Keep,
            HudAction::Draw(false),
            HudAction::AskDiscard
        ]
    );
}

struct Fixture {
    host: Host,
    snapshot: HudSnapshot,
}

impl LiveHost for Fixture {
    fn live_state(&mut self) -> &mut LiveState {
        &mut self.host.local
    }

    fn send(&mut self, action: HudAction, tx: &mut Tx) {
        match action {
            HudAction::AskDiscard => self.snapshot.confirming_discard = true,
            HudAction::Keep => self.snapshot.confirming_discard = false,
            _ => {}
        }
        self.host.send(action, tx);
        poll(&mut self.host, &self.snapshot, 5_000_000_000, true, tx);
    }
}

fn view(state: &Fixture, cx: &mut Cx<Fixture>) -> El {
    el().size(960.0, 700.0).child(live_view::view::<Fixture>(
        Paint::new(cx.system_dark(), 1.0),
        &state.snapshot,
        &state.host.local,
    ))
}

fn click(rt: &mut Runtime<Fixture>, control: Control) {
    let (x, y) = rt.find(control.key()).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

#[test]
fn keyboard_confirmation_focuses_keep_and_restores_discard() {
    let mut fixture = Fixture {
        host: Host::default(),
        snapshot: recording(),
    };
    poll(
        &mut fixture.host,
        &fixture.snapshot,
        3_000_000_000,
        true,
        &mut Tx::default(),
    );
    let mut rt = Runtime::new(fixture, view, (960.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus(Control::Audio.key(), true));
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|el| el.focused && el.key.as_deref() == Some(Control::Draw.key()))
    );
    assert!(rt.state.host.actions.is_empty());
    exercise_keyboard_confirmation(&mut rt);
}

#[test]
fn camera_wait_keeps_keyboard_confirmation_and_finish_available() {
    let mut snapshot = recording();
    snapshot.devices.camera_available = true;
    snapshot.pending_cmd = Some(HudPending {
        cmd_id: 3,
        kind: HudCommandKind::SetInput(HudInputChannel::Camera),
    });
    let mut fixture = Fixture {
        host: Host::default(),
        snapshot,
    };
    poll(
        &mut fixture.host,
        &fixture.snapshot,
        3_000_000_000,
        true,
        &mut Tx::default(),
    );
    let mut rt = Runtime::new(fixture, view, (960.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    exercise_keyboard_confirmation(&mut rt);
    click(&mut rt, Control::Finish);
    assert_eq!(rt.state.host.actions.last(), Some(&HudAction::Finish));
    rt.update(|s, _| {
        s.snapshot.pending_cmd = Some(HudPending {
            cmd_id: 4,
            kind: HudCommandKind::Finish,
        })
    });
    rt.frame(0.0);
    click(&mut rt, Control::Finish);
    assert_eq!(rt.state.host.actions.len(), 3);
}

fn exercise_keyboard_confirmation(rt: &mut Runtime<Fixture>) {
    rt.update(|_, tx| tx.focus(Control::Ask.key(), true));
    rt.frame(0.0);
    assert_eq!(
        rt.state.host.local.tooltip.visible(),
        Some(Control::Ask.key())
    );
    for expected in [Control::Keep, Control::Ask] {
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements()
                .iter()
                .any(|el| el.focused && el.key.as_deref() == Some(expected.key()))
        );
    }
    assert_eq!(
        rt.state.host.actions,
        [HudAction::AskDiscard, HudAction::Keep]
    );
}

#[test]
fn camera_keyboard_toggle_waits_for_ack_and_disconnect_is_announced() {
    let mut snapshot = recording();
    snapshot.devices.camera_available = true;
    let fixture = Fixture {
        host: Host::default(),
        snapshot,
    };
    let mut rt = Runtime::new(fixture, view, (960.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus(Control::Camera.key(), true));
    rt.frame(0.0);
    assert_eq!(
        Control::Camera.title(&rt.state.snapshot),
        tr("Turn camera on")
    );
    rt.key(KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state.host.actions,
        [HudAction::Tile(HudInputChannel::Camera)]
    );
    rt.update(|s, _| {
        s.snapshot.pending_cmd = Some(HudPending {
            cmd_id: 7,
            kind: HudCommandKind::SetInput(HudInputChannel::Camera),
        })
    });
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|el| el.key.as_deref() == Some(Control::Camera.key()) && el.disabled && el.busy)
    );
    click(&mut rt, Control::Camera);
    assert_eq!(rt.state.host.actions.len(), 1);
    assert_eq!(Control::Camera.active(&rt.state.snapshot), Some(false));
    rt.update(|s, _| {
        s.snapshot.pending_cmd = None;
        s.snapshot.status = Some(HudError::new(
            "camera_failed",
            "The camera is not available",
        ));
    });
    rt.frame(0.0);
    assert!(rt.find("hud-live-status").is_some());
    assert_eq!(Control::Camera.active(&rt.state.snapshot), Some(false));
    click(&mut rt, Control::Camera);
    assert_eq!(rt.state.host.actions.len(), 2);
    rt.update(|s, _| {
        s.snapshot.status = None;
        s.snapshot.devices.camera_on = true;
    });
    rt.frame(0.0);
    assert_eq!(
        Control::Camera.title(&rt.state.snapshot),
        tr("Turn camera off")
    );
    assert_eq!(Control::Camera.active(&rt.state.snapshot), Some(true));
    click(&mut rt, Control::Camera);
    assert_eq!(rt.state.host.actions.len(), 3);
    rt.update(|s, _| {
        s.snapshot.devices.camera_on = false;
        s.snapshot.devices.camera_available = false;
        s.snapshot.status = Some(HudError::new("camera_disconnected", "Camera unavailable"));
    });
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("hud-live-status")
                && e.role == "status"
                && e.accessible_name.as_deref() == Some(tr("Camera unavailable")))
    );
    assert_eq!(Control::Camera.action(&rt.state.snapshot), None);
    assert!(rt.find("hud-choose-camera").is_none());
}

#[test]
fn native_buttons_keep_timer_and_grip_fixed_in_both_themes() {
    for dark in [false, true] {
        let mut fixture = Fixture {
            host: Host::default(),
            snapshot: recording(),
        };
        poll(
            &mut fixture.host,
            &fixture.snapshot,
            3_000_000_000,
            true,
            &mut Tx::default(),
        );
        let mut rt = Runtime::new(fixture, view, (960.0, 700.0), Env::new(dark, 1.0));
        rt.frame(0.0);
        let timer = rt.find(Control::Finish.key()).unwrap();
        let grip = rt.find(Control::Grip.key()).unwrap();
        let nodes = rt.elements();
        let camera = nodes
            .iter()
            .find(|el| el.key.as_deref() == Some(Control::Camera.key()))
            .unwrap();
        assert!(camera.disabled && !camera.focusable);
        assert_eq!(
            camera.accessible_name.as_deref(),
            Some(tr("Camera unavailable"))
        );
        click(&mut rt, Control::Camera);
        assert!(rt.state.host.actions.is_empty());
        click(&mut rt, Control::Ask);
        assert!(rt.find(Control::Camera.key()).is_none());
        assert_eq!(rt.find(Control::Finish.key()), Some(timer));
        assert_eq!(rt.find(Control::Grip.key()), Some(grip));
        click(&mut rt, Control::Keep);
        click(&mut rt, Control::Finish);
        assert_eq!(
            rt.state.host.actions,
            [HudAction::AskDiscard, HudAction::Keep, HudAction::Finish,]
        );
        rt.update(|state, tx| {
            state.snapshot.status = Some(HudError::new(
                "hud_busy",
                "Could not update recording controls",
            ));
            tx.focus(Control::Grip.key(), true);
        });
        rt.frame(0.0);
        assert!(rt.find("hud-live-status").is_some());
        rt.key(KeyEvent {
            key: Key::Right,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert_eq!(
            rt.state.host.actions.last(),
            Some(&HudAction::MoveBar {
                display_id: 9,
                origin: [317.0, 644.0],
            })
        );
    }
}
