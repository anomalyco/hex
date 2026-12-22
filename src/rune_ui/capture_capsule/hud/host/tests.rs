use super::super::contract::{HudDisplay, HudSelection};
use super::*;
use crate::app_settings::RecordKind;
use rune::{Env, Runtime};

pub(super) fn snapshot() -> HudSnapshot {
    let display = HudDisplay {
        id: 3,
        frame: [-960.0, 100.0, 960.0, 700.0],
        visible_frame: [-960.0, 124.0, 960.0, 676.0],
        scale: 2.0,
        safe_top: 24.0,
    };
    HudSnapshot::new(
        42,
        RecordKind::Area,
        HudSelection::area(display, [-860.0, 200.0, 480.0, 300.0]),
    )
}

fn element_rect(rt: &Runtime<Host>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .map(|e| e.rect)
}

#[test]
fn shape_matched_setup_and_live_placement_and_drag_stability() {
    let display = HudDisplay {
        id: 3,
        frame: [-1440.0, 0.0, 1440.0, 900.0],
        visible_frame: [-1440.0, 25.0, 1440.0, 819.0],
        scale: 2.0,
        safe_top: 25.0,
    };
    let hud = |frame: [f32; 4]| {
        HudSnapshot::new(42, RecordKind::Area, HudSelection::area(display, frame))
    };
    let runtime = |hud: HudSnapshot| {
        let mut rt = Runtime::new(
            Host::fixture(hud, 100),
            view,
            (1440.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    };

    // Top-left area: the setup panel sits centered below, and the hint clears
    // the bottom Dock by the 12 pt work-area margin.
    let mut rt = runtime(hud([-1344.0, 92.0, 380.0, 240.0]));
    assert_eq!(
        element_rect(&rt, "hud-setup"),
        Some([156.0, 348.0, 260.0, 196.0])
    );
    let hint = element_rect(&rt, "hud-hint").expect("hud-hint in top-left setup");
    assert_eq!(hint[1], 810.0);
    assert_eq!(hint[3], 22.0);

    // Dragging previews the moved selection while the panel stays anchored to
    // the committed frame until the controller publishes a new area.
    rt.pointer_down(286.0, 212.0);
    rt.pointer_move(326.0, 242.0);
    rt.frame(0.0);
    assert_eq!(
        element_rect(&rt, "hud-outline"),
        Some([136.0, 122.0, 380.0, 240.0])
    );
    assert_eq!(
        element_rect(&rt, "hud-setup"),
        Some([156.0, 348.0, 260.0, 196.0])
    );

    // Bottom-left area: the setup panel cannot fit below and moves beside the
    // selection, centered vertically on its right.
    let bottom_left = hud([-1380.0, 500.0, 400.0, 320.0]);
    let mut rt = runtime(bottom_left.clone());
    assert_eq!(
        element_rect(&rt, "hud-setup"),
        Some([476.0, 562.0, 260.0, 196.0])
    );

    // The shared-area live bar is wider than tall, so it shape-matches above
    // the same bottom-left selection instead of using the setup side slot.
    let mut recording = bottom_left;
    recording.phase = HudPhase::Recording;
    recording.timer_start_host_ns = Some(0);
    rt.update(|host, tx| {
        host.apply(Some(Scene::new(recording.clone(), 1, Arc::from([]))), tx);
    });
    rt.frame(0.0);
    assert!(element_rect(&rt, "hud-setup").is_none());
    assert_eq!(
        element_rect(&rt, "hud-live"),
        Some([87.0, 440.0, 346.0, 44.0])
    );

    // Bottom-center area: the panel fits below but its padded footprint reaches
    // the hint, so the hint is hidden instead of overlapping the panel.
    let rt = runtime(hud([-1070.0, 380.0, 700.0, 220.0]));
    assert_eq!(
        element_rect(&rt, "hud-setup"),
        Some([590.0, 616.0, 260.0, 196.0])
    );
    assert!(
        rt.elements()
            .iter()
            .all(|e| { e.exiting || e.key.as_deref() != Some("hud-hint") || e.opacity <= 0.0 })
    );
}

#[test]
fn private_registration_needs_ack_and_releases_once() {
    assert!(options().exclude_from_capture);
    assert_eq!(options().input, OverlayInput::None);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let record = calls.clone();
    let registration = Registration::new(move |id| {
        record.lock().unwrap().push(id);
        id != Some(7)
    });
    assert!(!registration.created(None));
    assert!(!registration.created(Some(0)));
    assert!(!registration.created(Some(7)));
    assert_eq!(registration.current(), None);
    assert!(registration.created(Some(8)));
    assert_eq!(registration.current(), Some(8));
    registration.release();
    drop(registration);
    assert_eq!(*calls.lock().unwrap(), [Some(7), None, Some(8), None]);
}

#[test]
fn losing_camera_availability_closes_only_the_camera_chooser() {
    use setup::SetupMenu;

    for (kind, trigger) in [
        (SetupMenu::Camera, "hud-choose-camera"),
        (SetupMenu::Microphone, "hud-choose-mic"),
        (SetupMenu::Options, "hud-options"),
    ] {
        let mut hud = snapshot();
        hud.devices.camera_available = true;
        let mut host = Host::fixture(hud.clone(), 100);
        let mut tx = Tx::default();
        host.menu = Some(Menu::open(kind, trigger, &mut tx));
        host.apply(Some(Scene::new(hud.clone(), 0, Arc::from([]))), &mut tx);
        assert_eq!(host.menu.map(|menu| menu.kind), Some(kind));

        hud.devices.camera_available = false;
        host.apply(Some(Scene::new(hud, 0, Arc::from([]))), &mut tx);
        assert_eq!(
            host.menu.map(|menu| menu.kind),
            (kind != SetupMenu::Camera).then_some(kind)
        );
    }
}

#[test]
fn newer_generation_rejects_stale_snapshots_and_resets_shift() {
    let mut inbox = Inbox::default();
    let scene = |generation| {
        let mut hud = snapshot();
        hud.phase = HudPhase::Recording;
        Scene::new(hud, generation, Arc::from([]))
    };
    assert!(inbox.publish(scene(0)));
    inbox.scene.as_mut().unwrap().shift = true;
    assert!(inbox.publish(scene(0)));
    assert!(inbox.scene.as_ref().unwrap().shift);
    assert!(inbox.publish(scene(1)));
    assert!(!inbox.publish(scene(0)));
    assert!(!inbox.scene.as_ref().unwrap().shift);
}

#[test]
#[cfg(target_os = "macos")]
fn live_feed_filters_stale_events_disabled_layers_and_invalid_chords() {
    use crate::screenshots::hud_effects::{ClickEvent, KeyEvent, LiveEffects, LiveStroke};
    use scrawl_capture::hud_fx::{Shortcut, ShortcutKey};

    let mut hud = snapshot();
    hud.effects.clicks = true;
    hud.effects.keys = true;
    let mut feed = LiveEffects {
        clicks: [9, 10, 21]
            .map(|host_ns| ClickEvent {
                x: 12.0,
                y: 20.0,
                host_ns,
            })
            .into(),
        keys: [false, true]
            .map(|command| KeyEvent {
                host_ns: 15,
                shortcut: Shortcut::chord(ShortcutKey::K, command, false, false, false),
            })
            .into(),
        strokes: [9, 12]
            .map(|host_ns| LiveStroke {
                host_ns,
                ttl_ms: 0,
                active: false,
                points: vec![[0.0, 1.0], [2.0, 3.0]],
            })
            .into(),
    };
    effects::filter(&mut feed, &hud, 10, 20);
    assert_eq!(feed.clicks.len(), 1);
    assert_eq!(feed.keys.len(), 1);
    assert_eq!(feed.keys[0].shortcut.label(), "⌘K");
    assert_eq!(feed.strokes.len(), 1);
    hud.effects.clicks = false;
    hud.effects.keys = false;
    effects::filter(&mut feed, &hud, 10, 20);
    assert!(feed.clicks.is_empty() && feed.keys.is_empty());
    assert_eq!(feed.strokes.len(), 1);
}

#[test]
fn release_keeps_the_drawn_frame_until_the_controller_commits() {
    let mut hud = snapshot();
    hud.selection = HudSelection::empty_area(hud.selection.display);
    let mut rt = Runtime::new(
        Host::fixture(hud.clone(), 100),
        view,
        (960.0, 700.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("hud-record").is_none());
    let (x, y) = rt.find("hud-prompt").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(100.0, 80.0);
    let outline = |rt: &Runtime<Host>| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("hud-outline"))
            .unwrap()
            .rect
    };
    let check = |rt: &mut Runtime<Host>, committed: bool| {
        rt.frame(0.0);
        assert_eq!(outline(rt), [100.0, 80.0, 380.0, 270.0]);
        assert!(rt.find("hud-prompt").is_none());
        assert_eq!(rt.find("hud-record").is_some(), committed);
        assert_eq!(rt.find("hud-width").is_some(), committed);
    };
    check(&mut rt, false);
    rt.pointer_up(100.0, 80.0);
    check(&mut rt, false);
    // An unrelated publication can beat the action to the UI.
    rt.update(|host, tx| {
        host.apply(Some(Scene::new(hud.clone(), 0, Arc::from([]))), tx);
    });
    check(&mut rt, false);
    hud.selection.frame = [-860.0, 180.0, 380.0, 270.0];
    rt.update(|host, tx| {
        host.apply(Some(Scene::new(hud.clone(), 0, Arc::from([]))), tx);
    });
    check(&mut rt, true);
}

#[test]
fn rejected_area_change_can_be_cancelled_or_expire() {
    let mut state = SetupState::default();
    state.released = Some(([10.0, 10.0, 150.0, 100.0], 2.0));
    assert!(state.cancel());
    assert!(!state.dragging());
    state.released = Some(([10.0, 10.0, 150.0, 100.0], 2.0));
    assert!(!state.expire_release(1.9));
    assert!(state.expire_release(2.0));
    assert!(!state.dragging());
}

#[test]
fn native_regions_only_cover_live_bar_and_armed_selection() {
    for dark in [false, true] {
        let mut hud = snapshot();
        let mut rt = Runtime::new(
            Host::fixture(hud.clone(), 100),
            view,
            (960.0, 700.0),
            Env::new(dark, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("hud-record").is_some());
        hud.phase = HudPhase::Recording;
        hud.timer_start_host_ns = Some(0);
        for (draw, confirm, ink) in [
            (false, false, false),
            (true, false, true),
            (true, true, false),
        ] {
            hud.effects.draw = draw;
            hud.confirming_discard = confirm;
            rt.update(|host, tx| {
                host.apply(Some(Scene::new(hud.clone(), 1, Arc::from([]))), tx);
            });
            rt.frame(0.0);
            assert!(rt.find("hud-record").is_none());
            assert_eq!(rt.find("hud-ink").is_some(), ink);
            let (bar_x, bar_y) = rt.find("hud-finish").unwrap();
            let hit = |x: f32, y: f32| {
                rt.hit_regions()
                    .iter()
                    .any(|&[l, t, r, b]| x >= l && x < r && y >= t && y < b)
            };
            assert!(hit(bar_x, bar_y));
            assert_eq!(hit(200.0, 200.0), ink);
            assert!(!hit(80.0, 200.0));
        }
    }
}

#[test]
fn failure_does_not_end_a_take_and_hiding_clears_scene() {
    let mut hud = snapshot();
    hud.phase = HudPhase::Recording;
    let mut host = Host::fixture(hud.clone(), 100);
    let mut tx = Tx::default();
    host.unavailable(&mut tx);
    assert_eq!(host.snapshot(), &hud);
    assert!(!host.presented);
    host.hide(&mut tx);
    assert!(host.scene.is_none());
    assert!(!host.tick(&mut tx));
}

#[cfg(target_os = "macos")]
mod input_state {
    use super::*;
    use crate::screenshots::hud_effects::HudInputState;

    fn mounted() -> (Host, HudInputState) {
        let state = HudInputState::default();
        let mut host = Host::fixture(snapshot(), 100);
        host.input_state = Some(input::Input::new(state.clone()));
        host.publish_input();
        (host, state)
    }

    #[test]
    fn global_regions_follow_drag_draw_shift_and_discard() {
        let (mut host, state) = mounted();
        let mut tx = Tx::default();
        let mut hud = snapshot();
        assert!(state.hit(-900.0, 150.0)); // Setup takes all pointer input.
        let display = hud.selection.display.frame;
        hud.phase = HudPhase::Recording;
        host.apply(Some(Scene::new(hud.clone(), 1, Arc::from([]))), &mut tx);
        assert!(!state.hit(-900.0, 150.0));
        let [bar_x, bar_y, bar_w, bar_h] = host.live.placement(&hud).bounds();
        let center = [
            f64::from(display[0] + bar_x + bar_w * 0.5),
            f64::from(display[1] + bar_y + bar_h * 0.5),
        ];
        assert!(state.hit(center[0], center[1]));
        assert!(!state.hit(480.0, 620.0));
        let action = host.live.move_to(hud.selection.display, [10.0, 10.0]);
        host.send(action, &mut tx);
        assert!(state.hit(-949.0, 111.0));
        assert!(!state.hit(center[0], center[1]));

        for (draw, shift, confirm, ink) in [
            (false, false, false, false), // Tap-owned Shift leaves the selection open.
            (false, true, false, true),   // Explicit host Shift arm.
            (true, false, false, true),
            (true, false, true, false),
            (false, false, false, false),
        ] {
            hud.effects.draw = draw;
            hud.confirming_discard = confirm;
            let mut scene = Scene::new(hud.clone(), 1, Arc::from([]));
            scene.shift = shift;
            host.apply(Some(scene), &mut tx);
            assert_eq!(state.hit(-850.0, 210.0), ink);
            assert!(!state.hit(-870.0, 210.0));
            assert!(state.hit(-949.0, 111.0));
        }
    }

    #[test]
    fn scaled_bar_replaces_old_display_regions() {
        let (mut host, state) = mounted();
        let mut hud = snapshot();
        hud.phase = HudPhase::Recording;
        hud.selection.display.frame = [50.0, -500.0, 181.0, 400.0];
        hud.selection.frame = hud.selection.display.frame;
        host.apply(
            Some(Scene::new(hud.clone(), 1, Arc::from([]))),
            &mut Tx::default(),
        );
        assert!(!state.hit(-900.0, 150.0));
        let [x, y, w, h] = host.live.placement(&hud).bounds();
        // Half scale keeps the 173 × 22 point bar inside its 181 pt display.
        assert!((w - 173.0).abs() < 0.001);
        assert!((h - 22.0).abs() < 0.001);
        let center_x = f64::from(50.0 + x + w * 0.5);
        let center_y = f64::from(-500.0 + y + h * 0.5);
        assert!(state.hit(center_x, center_y));
        assert!(!state.hit(center_x + f64::from(w), center_y));
    }

    #[test]
    fn native_focus_blocks_shortcuts_before_first_presentation() {
        let state = HudInputState::default();
        let mut host = Host {
            input_state: Some(input::Input::new(state.clone())),
            scene: Some(Scene::new(snapshot(), 1, Arc::from([]))),
            shown: true,
            ..Host::default()
        };
        let mut tx = Tx::default();
        input::focus(&mut host, true, &mut tx);
        host.publish_input();
        assert!(state.focused());
        assert!(!state.hit(-900.0, 150.0));
        input::focus(&mut host, false, &mut tx);
        assert!(!state.focused());
    }

    #[test]
    fn leaving_setup_draw_or_confirmation_waits_for_native_blur() {
        let (mut host, state) = mounted();
        let mut tx = Tx::default();
        input::focus(&mut host, true, &mut tx);
        let field = &mut host.setup.fields[0];
        field.focused = true;
        let _ = field.ime(&rune::Ime::Preedit("1".into(), None, Vec::new()));
        host.publish_keyboard();
        assert!(state.composition_active());

        let mut hud = snapshot();
        hud.phase = HudPhase::Recording;
        let mut apply = |host: &mut Host, draw, confirm, tx: &mut Tx| {
            hud.effects.draw = draw;
            hud.confirming_discard = confirm;
            host.apply(Some(Scene::new(hud.clone(), 1, Arc::from([]))), tx);
        };
        apply(&mut host, false, false, &mut tx);
        assert!(!state.composition_active());
        assert!(state.focused());
        input::focus(&mut host, false, &mut tx);
        for (draw, confirm) in [(true, false), (false, true)] {
            apply(&mut host, draw, confirm, &mut tx);
            assert!(!state.focused());
            input::focus(&mut host, true, &mut tx);
            apply(&mut host, false, false, &mut tx);
            assert!(state.focused());
            input::focus(&mut host, false, &mut tx);
            assert!(!state.focused());
        }
    }

    #[test]
    fn native_focus_composition_and_regions_clear_on_exit() {
        for failure in [false, true] {
            let (mut host, state) = mounted();
            let mut tx = Tx::default();
            input::focus(&mut host, true, &mut tx);
            assert!(state.focused());
            assert!(!state.composition_active());
            let field = &mut host.setup.fields[0];
            field.focused = true;
            let _ = field.ime(&rune::Ime::Preedit("1".into(), None, Vec::new()));
            host.publish_keyboard();
            assert!(state.composition_active());
            input::focus(&mut host, false, &mut tx);
            assert!(!state.focused() && !state.composition_active());
            input::focus(&mut host, true, &mut tx);
            if failure {
                availability(&mut host, Availability::Unavailable, &mut tx);
            } else {
                host.hide(&mut tx);
            }
            input::focus(&mut host, true, &mut tx);
            host.publish_input();
            assert!(!state.focused() && !state.composition_active());
            assert!(!state.hit(-900.0, 150.0));
        }
        let (mut host, state) = mounted();
        input::focus(&mut host, true, &mut Tx::default());
        drop(host);
        assert!(!state.focused() && !state.hit(-900.0, 150.0));
    }
}
