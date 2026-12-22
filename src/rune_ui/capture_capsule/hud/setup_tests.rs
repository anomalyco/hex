use super::super::contract::{HudDisplay, HudInputChannel, HudMeterLevel, HudSelection};
use super::super::placement;
use super::super::selection::{self, Gesture};
use super::super::setup_view;
use super::*;
use crate::rune_ui::controls::Paint;
use rune::{Cx, El, Env, KeyEvent, Mods, Runtime, el};

const BOUNDS: [f32; 4] = [-960.0, 100.0, 960.0, 700.0];
const AREA: [f32; 4] = [-860.0, 200.0, 480.0, 300.0];

fn snapshot() -> HudSnapshot {
    let display = HudDisplay {
        id: 1,
        frame: BOUNDS,
        visible_frame: BOUNDS,
        scale: 2.0,
        safe_top: 0.0,
    };
    HudSnapshot::new(1, RecordKind::Area, HudSelection::area(display, AREA))
}

#[test]
fn active_area_reselect_is_local_and_cancellable() {
    let hud = snapshot();
    let mut state = SetupState::default();
    state.sync(&hud);
    assert_eq!(state.target(hud.target, RecordKind::Area), None);
    assert!(state.crop);
    assert!(!state.can_start(&hud));
    assert!(state.cancel());
    assert!(state.can_start(&hud));
    state.target(hud.target, RecordKind::Area);
    assert_eq!(
        state.target(hud.target, RecordKind::Screen),
        Some(HudAction::Target(RecordKind::Screen))
    );
    assert!(!state.crop);
    state.target(hud.target, RecordKind::Area);
    let mut next = hud;
    next.begin_new_session(2);
    state.sync(&next);
    assert!(state.can_start(&next));
}

#[test]
fn every_handle_resizes_against_the_opposite_edge() {
    for (dx, dy) in [
        (-1, -1),
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
    ] {
        let x = f32::from(dx);
        let y = f32::from(dy);
        let start = [-620.0 + x * 240.0, 350.0 + y * 150.0];
        assert_eq!(
            selection::gesture(AREA, start, false),
            Gesture::Resize(dx, dy)
        );
        let mut drag = Drag::new(AREA, BOUNDS, start, false);
        let result = drag
            .update([start[0] + x * 20.0, start[1] + y * 20.0])
            .unwrap();
        assert_eq!(
            result,
            [
                -860.0 + x.min(0.0) * 20.0,
                200.0 + y.min(0.0) * 20.0,
                480.0 + x.abs() * 20.0,
                300.0 + y.abs() * 20.0
            ]
        );
    }
}

#[test]
fn drag_threshold_clamp_and_reverse_crop_use_global_points() {
    let mut crop = Drag::new(AREA, BOUNDS, [-620.0, 350.0], true);
    assert_eq!(crop.update([-618.0, 352.0]), None);
    assert_eq!(
        crop.update([-617.0, 350.0]),
        Some([-620.0, 350.0, 3.0, 0.0])
    );
    assert_eq!(
        crop.update([-999.0, 0.0]),
        Some([-960.0, 100.0, 340.0, 250.0])
    );
    let mut moving = Drag::new(AREA, BOUNDS, [-620.0, 350.0], false);
    assert_eq!(
        moving.update([100.0, 900.0]),
        Some([-480.0, 500.0, 480.0, 300.0])
    );
    let mut resize = Drag::new(AREA, BOUNDS, [-860.0, 200.0], false);
    assert_eq!(
        resize.update([20.0, 900.0]),
        Some([-428.0, 452.0, 48.0, 48.0])
    );
    // Grabbing just inside a handle keeps the pointer's offset from the edge.
    let mut offset = Drag::new(AREA, BOUNDS, [-854.0, 205.0], false);
    assert_eq!(
        offset.update([-850.0, 205.0]),
        Some([-856.0, 200.0, 476.0, 300.0])
    );
}

#[test]
fn window_hit_testing_preserves_front_to_back_order() {
    let window = |id| HudWindow {
        id,
        label: String::new(),
        frame: AREA,
    };
    let windows = [window(0), window(3), window(4)];
    assert_eq!(
        selection::window_at(&windows, [-500.0, 300.0]),
        Some(HudAction::Window(window(3)))
    );
    assert_eq!(selection::window_at(&windows, [-300.0, 300.0]), None);
}

#[test]
fn fields_filter_and_clamp_without_resetting_an_active_edit() {
    let mut hud = snapshot();
    let mut state = SetupState::default();
    state.sync(&hud);
    state.editing = Some((0, [10.0, 10.0, 70.0]));
    state.fields[0] = TextEdit::new("a0b1,2");
    assert_eq!(selection::digits(&mut state.fields[0]), Some(12.0));
    assert_eq!(state.fields[0].text, "012");
    state.sync(&hud);
    assert_eq!(state.fields[0].text, "012");
    assert_eq!(selection::digits(&mut TextEdit::new("no digits")), None);
    assert_eq!(
        selection::dimension(&hud.selection, 0, 12.0),
        HudAction::Dimension {
            width: 48.0,
            height: 300.0
        }
    );
    assert_eq!(
        selection::dimension(&hud.selection, 1, 9999.0),
        HudAction::Dimension {
            width: 480.0,
            height: 600.0
        }
    );
    hud.selection.frame[0] = -990.0;
    assert_eq!(
        selection::dimension(&hud.selection, 0, 200.0),
        HudAction::Area([-960.0, 200.0, 200.0, 300.0])
    );
    assert_eq!(
        selection::position([850.0, 44.0, 48.0, 50.0], 150.0, 960.0),
        [804.0, 6.0]
    );
    assert_eq!(
        selection::position([850.0, 43.0, 48.0, 50.0], 150.0, 960.0),
        [804.0, 53.0]
    );
}

#[test]
fn visibility_reflows_but_never_enables_effects() {
    let mut hud = snapshot();
    for (clicks, keys, count) in [
        (true, true, 6),
        (true, false, 5),
        (false, true, 5),
        (false, false, 4),
    ] {
        hud.set_show_clicks(clicks);
        hud.set_show_shortcuts(keys);
        let tiles = setup_view::tiles(&hud);
        assert_eq!(tiles.len(), count);
        assert_eq!(tiles[2].key, "hud-camera");
        assert!(!tiles[2].on);
        assert_eq!(tiles[2].action, None);
        assert_eq!(
            tiles[0].action,
            Some(HudAction::Tile(HudInputChannel::Microphone))
        );
        assert_eq!(tiles.iter().any(|t| t.key == "hud-clicks"), clicks);
        assert_eq!(tiles.iter().any(|t| t.key == "hud-keys"), keys);
        assert!(tiles[3..].iter().all(|t| !t.on));
        assert_eq!(tiles.last().unwrap().key, "hud-options");
        let [x, y, w, h] = setup_view::tile_rect(count - 1, count);
        assert_eq!(x + w, metrics::WIDTH);
        assert_eq!(y + h, metrics::HEIGHT - metrics::RECORD_H);
        assert_eq!(
            w,
            match count {
                4 => 129.5,
                5 => 173.0,
                _ => 86.0,
            }
        );
    }
}

#[test]
fn meters_respect_the_available_space() {
    assert_eq!(selection::meter_top(67.0, 90.0, 1, None), None);
    assert_eq!(selection::meter_top(68.0, 48.0, 1, None), Some(10.0));
    assert_eq!(selection::meter_top(180.0, 79.0, 2, Some(140.0)), None);
    assert_eq!(
        selection::meter_top(180.0, 80.0, 2, Some(140.0)),
        Some(46.0)
    );
    assert_eq!(
        selection::meter_top(268.0, 80.0, 2, Some(140.0)),
        Some(10.0)
    );
    let scales = selection::scales([0.0, 0.5, 1.0, f32::NAN, -1.0]);
    assert_eq!(scales, [0.16, 0.58, 1.16, 0.16, 0.16]);
}

struct Host {
    hud: HudSnapshot,
    state: SetupState,
    menu: Option<Menu>,
    actions: Vec<HudAction>,
    avoid: Option<[f32; 4]>,
}

impl MenuHost for Host {
    fn hud_menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }
    fn hud_menu_actions(&mut self, actions: Vec<HudAction>, _: &mut Tx) {
        self.actions.extend(actions);
    }
}

impl SetupHost for Host {
    fn snapshot(&self) -> &HudSnapshot {
        &self.hud
    }
    fn setup(&self) -> &SetupState {
        &self.state
    }
    fn setup_mut(&mut self) -> &mut SetupState {
        &mut self.state
    }
    fn active_menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }
    fn windows(&self) -> &[HudWindow] {
        &[]
    }
    fn dispatch(&mut self, action: HudAction, _: &mut Tx) {
        match action {
            HudAction::Dimension { width, height } => {
                self.hud.target = RecordKind::Area;
                self.hud.selection.frame[2] = width;
                self.hud.selection.frame[3] = height;
            }
            HudAction::Area(frame) => self.hud.selection.frame = frame,
            _ => {}
        }
        self.state.sync(&self.hud);
        self.actions.push(action);
    }
}

fn view(host: &Host, cx: &mut Cx<Host>) -> El {
    let p = Paint::new(cx.system_dark(), 1.0);
    el().size(960.0, 700.0)
        .child(selection::view(p, host, None, true))
        .child(setup_view::view(p, host, [640.0, 200.0], true))
}

fn hint_view(host: &Host, cx: &mut Cx<Host>) -> El {
    let p = Paint::new(cx.system_dark(), 1.0);
    el().size(960.0, 700.0)
        .child(selection::view(p, host, host.avoid, true))
}

fn runtime(dark: bool) -> Runtime<Host> {
    let mut hud = snapshot();
    hud.meters.microphone = Some(HudMeterLevel::default());
    let mut state = SetupState::default();
    state.sync(&hud);
    let host = Host {
        hud,
        state,
        menu: None,
        actions: Vec::new(),
        avoid: None,
    };
    let mut rt = Runtime::new(host, view, (960.0, 700.0), Env::new(dark, 1.0));
    rt.frame(0.0);
    rt
}

#[test]
fn panel_anchors_to_selection_and_respects_visible_frame() {
    let display = HudDisplay {
        id: 1,
        frame: [0.0, 0.0, 1440.0, 900.0],
        visible_frame: [0.0, 24.0, 1440.0, 852.0],
        scale: 2.0,
        safe_top: 0.0,
    };
    let width = metrics::WIDTH;
    let height = metrics::HEIGHT;
    let gap = placement::GAP;
    let margin = placement::MARGIN;

    // Top-left target: below it, centered.
    let top = [120.0, 110.0, 320.0, 180.0];
    let panel = setup_view::placement(display, Some(top), None, None);
    assert_eq!(
        panel,
        [
            top[0] + (top[2] - width) * 0.5,
            top[1] + top[3] + gap,
            width,
            height,
        ]
    );
    assert!(!placement::overlaps_padded(panel, top, 0.0));

    // Tall bottom-left target: shape-matched to the right.
    let left = [80.0, 480.0, 220.0, 340.0];
    let panel = setup_view::placement(display, Some(left), None, None);
    assert_eq!(panel[0], left[0] + left[2] + gap);
    assert_eq!(panel[2..], [width, height]);
    assert!(!placement::overlaps_padded(panel, left, 0.0));

    // Tall bottom-right target: to the left.
    let right = [1140.0, 480.0, 220.0, 340.0];
    let panel = setup_view::placement(display, Some(right), None, None);
    assert_eq!(panel[0] + width, right[0] - gap);
    assert_eq!(panel[2..], [width, height]);
    assert!(!placement::overlaps_padded(panel, right, 0.0));

    // Wide bottom target: above it, centered.
    let wide = [200.0, 690.0, 1000.0, 160.0];
    let panel = setup_view::placement(display, Some(wide), None, None);
    assert_eq!(panel[0], wide[0] + (wide[2] - width) * 0.5);
    assert_eq!(panel[1] + height, wide[1] - gap);
    assert!(!placement::overlaps_padded(panel, wide, 0.0));

    // A readout above the target pushes the panel further up past the tag top.
    let tag = [
        wide[0] + metrics::TAG_INSET,
        wide[1] - metrics::TAG_INSET - metrics::TAG_H,
        170.0,
        metrics::TAG_H,
    ];
    let lifted = setup_view::placement(display, Some(wide), Some(tag), None);
    assert_eq!(lifted[0], panel[0]);
    assert_eq!(lifted[1], panel[1] - 38.0);

    // Full screen or empty selection: bottom-center inside the visible
    // frame, clear of the Dock and menu bar.
    let [vx, vy, vw, vh] = [0.0, 24.0, 1440.0, 852.0];
    let inside = setup_view::placement(display, None, None, None);
    assert_eq!(
        inside,
        [
            vx + (vw - width) * 0.5,
            vy + vh - margin - height,
            width,
            height,
        ]
    );
    assert!(inside[1] >= vy);
    assert!(inside[1] + height <= vy + vh);

    // A camera preview over the default spot nudges the panel clear of it.
    let preview = [inside[0] + 20.0, inside[1] + 80.0, 66.0, 84.0];
    let nudged = setup_view::placement(display, None, None, Some(preview));
    assert!(!placement::overlaps_padded(nudged, preview, 0.0));
    assert!(nudged[1] >= 24.0);
    assert!(nudged[1] + height <= 876.0);
}

#[test]
fn hint_sits_above_the_dock_and_hides_under_the_panel() {
    let display = HudDisplay {
        id: 1,
        frame: [0.0, 0.0, 960.0, 700.0],
        visible_frame: [0.0, 24.0, 960.0, 656.0],
        scale: 2.0,
        safe_top: 0.0,
    };
    let hud = HudSnapshot::new(
        1,
        RecordKind::Area,
        HudSelection::area(display, [120.0, 120.0, 300.0, 200.0]),
    );
    let mut state = SetupState::default();
    state.sync(&hud);
    let host = Host {
        hud,
        state,
        menu: None,
        actions: Vec::new(),
        avoid: None,
    };
    let mut rt = Runtime::new(host, hint_view, (960.0, 700.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let hint = rt
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some("hud-hint"))
        .unwrap();
    assert_eq!(hint.rect[3], placement::HINT_H);
    assert_eq!(hint.rect[1] + hint.rect[3], 680.0 - placement::MARGIN);
    assert!((hint.rect[0] + hint.rect[2] * 0.5 - 480.0).abs() < 0.001);

    rt.update(|host, _| host.avoid = Some([0.0, 0.0, 120.0, 120.0]));
    rt.frame(0.0);
    assert!(rt.find("hud-hint").is_some());

    let overlapping = hint.rect;
    rt.update(|host, _| host.avoid = Some(overlapping));
    rt.frame(0.0);
    assert!(rt.find("hud-hint").is_none());

    // In crop mode the hint is the only prompt, so move it to the top when the
    // panel covers the bottom slot.
    rt.update(|host, tx| {
        host.state.crop = true;
        host.avoid = Some(overlapping);
        tx.instant();
    });
    rt.frame(0.0);
    let crop_hint = rt
        .elements()
        .into_iter()
        .find(|el| !el.exiting && el.key.as_deref() == Some("hud-hint"))
        .expect("crop hint moves to the top");
    assert_eq!(crop_hint.rect[1], 24.0 + placement::MARGIN);
    rt.update(|host, _| {
        host.avoid = Some([0.0, 0.0, 960.0, 700.0]);
    });
    rt.frame(0.0);
    assert!(rt.find("hud-hint").is_none());
    rt.update(|host, _| host.state.crop = false);

    // Exact 8 pt clearance boundary does not suppress the hint.
    rt.update(|host, _| {
        host.avoid = Some([
            hint.rect[0],
            hint.rect[1] - placement::HINT_CLEARANCE - 10.0,
            hint.rect[2],
            10.0,
        ]);
    });
    rt.frame(0.0);
    assert!(rt.find("hud-hint").is_some());
}

#[test]
fn external_tag_tracks_frozen_edit_and_crop_waiting() {
    let p = Paint::new(false, 1.0);
    let mut hud = snapshot();
    let narrow = [400.0, 500.0, 80.0, 80.0];
    let wide = [400.0, 500.0, 500.0, 80.0];
    let mut state = SetupState::default();
    state.sync(&hud);
    let tag = selection::external_tag(p, &hud, &state, narrow).expect("narrow tag sits above");
    assert_eq!(tag[1], 500.0 - metrics::TAG_INSET - metrics::TAG_H);

    // Waiting for a fresh crop drag hides the readout.
    state.crop = true;
    assert!(selection::external_tag(p, &hud, &state, narrow).is_none());
    state.crop = false;

    // Frozen edit layout stays authoritative across the narrow/wide threshold.
    state.editing = Some((0, [tag[0], tag[1], 40.0]));
    hud.selection.frame = wide;
    assert!(selection::external_tag(p, &hud, &state, wide).is_some());
    state.editing = Some((0, [410.0, 510.0, 40.0]));
    assert!(selection::external_tag(p, &hud, &state, narrow).is_none());
}

#[test]
fn empty_area_ignores_enter_clicks_tiny_and_cancelled_drags() {
    let mut rt = runtime(false);
    rt.update(|host, tx| {
        host.hud.selection = HudSelection::empty_area(host.hud.selection.display);
        host.state.sync(&host.hud);
        tx.instant();
    });
    rt.frame(0.0);
    let mut tx = Tx::default();
    assert!(!key(&mut rt.state, &Key::Enter, &mut tx));
    assert!(!key(&mut rt.state, &Key::Escape, &mut tx));
    for end in [(0.0, 0.0), (47.0, 120.0), (150.0, 3.0)] {
        rt.pointer_down(0.0, 0.0);
        rt.pointer_move(180.0, 180.0);
        rt.frame(0.0);
        assert!(rt.find("hud-prompt").is_none());
        assert!(rt.find("hud-record").is_none());
        rt.pointer_up(end.0, end.1);
        rt.frame(0.0);
        assert!(rt.find("hud-prompt").is_some());
    }
    for escape in [false, true] {
        rt.pointer_down(120.0, 120.0);
        rt.pointer_move(300.0, 300.0);
        rt.frame(0.0);
        if escape {
            assert!(key(&mut rt.state, &Key::Escape, &mut tx));
            rt.pointer_up(300.0, 300.0);
        } else {
            rt.cancel_pointer();
        }
        rt.frame(0.0);
        assert!(rt.find("hud-prompt").is_some());
    }
    assert!(rt.state.actions.is_empty());
    assert!(key(&mut rt.state, &Key::Text(" ".into()), &mut tx));
    assert_eq!(rt.state.actions, [HudAction::Target(RecordKind::Screen)]);
}

#[test]
fn setup_shortcuts_respect_crop_and_text_focus() {
    let mut rt = runtime(false);
    let mut tx = Tx::default();
    click(&mut rt, "hud-area");
    assert!(!key(&mut rt.state, &Key::Enter, &mut tx));
    assert!(key(&mut rt.state, &Key::Escape, &mut tx));
    assert!(!rt.state.state.crop);
    assert!(key(&mut rt.state, &Key::Enter, &mut tx));
    rt.state.state.editing = Some((0, [0.0; 3]));
    assert!(key(&mut rt.state, &Key::Enter, &mut tx));
    assert_eq!(rt.state.actions, [HudAction::Start]);
}

#[test]
fn live_selection_has_real_meters_but_no_setup_controls() {
    let mut rt = runtime(true);
    rt.update(|host, _| {
        host.hud.phase = HudPhase::Recording;
        host.state.sync(&host.hud);
    });
    rt.frame(0.0);
    assert!(rt.find("hud-width").is_none());
    assert!(rt.find("hud-drag").is_none());
    assert!(rt.find("hud-record").is_none());
    assert!(rt.find("hud-levels").is_some());
    rt.update(|host, _| host.hud.meters.microphone = None);
    rt.frame(0.0);
    assert!(rt.find("hud-levels").is_none());
}

fn click(rt: &mut Runtime<Host>, key: &str) {
    let (x, y) = rt.find(key).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

#[test]
fn unavailable_camera_is_inert_and_microphone_menu_still_opens_in_both_themes() {
    for dark in [false, true] {
        let mut rt = runtime(dark);
        assert!(rt.find("hud-levels").is_some());
        assert!(rt.find("hud-choose-camera").is_none());
        assert!(rt.find("hud-camera-preview").is_none());
        let nodes = rt.elements();
        let camera = nodes
            .iter()
            .find(|el| el.key.as_deref() == Some("hud-camera"))
            .unwrap();
        assert!(camera.disabled && !camera.focusable);
        assert_eq!(
            camera.accessible_name.as_deref(),
            Some(crate::desktop::i18n::tr("Camera unavailable"))
        );
        click(&mut rt, "hud-camera");
        assert!(rt.state.menu.is_none());
        assert!(rt.state.actions.is_empty());
        click(&mut rt, "hud-clicks");
        click(&mut rt, "hud-keys");
        click(&mut rt, "hud-mic");
        click(&mut rt, "hud-record");
        click(&mut rt, "hud-choose-mic");
        assert_eq!(rt.state.menu.unwrap().kind, SetupMenu::Microphone);
        assert_eq!(
            rt.state.actions,
            [
                HudAction::ClickHighlights(true),
                HudAction::Keystrokes(true),
                HudAction::Tile(HudInputChannel::Microphone),
                HudAction::Start
            ]
        );
    }
}

#[test]
fn camera_toggle_and_chooser_are_independent_in_both_themes() {
    for dark in [false, true] {
        let mut rt = runtime(dark);
        rt.update(|host, _| host.hud.devices.camera_available = true);
        rt.frame(0.0);
        click(&mut rt, "hud-camera");
        assert_eq!(rt.state.actions, [HudAction::Tile(HudInputChannel::Camera)]);
        assert!(rt.state.menu.is_none());
        rt.update(|host, _| {
            let d = &mut host.hud.devices;
            d.camera_on = true;
            d.camera = "id-a".into();
            d.cameras = vec![d.camera.clone()];
            d.camera_labels = vec!["Studio camera".into()];
        });
        rt.frame(0.0);
        assert!(setup_view::tiles(&rt.state.hud)[2].on);
        assert!(rt.elements().iter().any(|node| {
            node.key.as_deref() == Some("hud-camera")
                && node
                    .accessible_name
                    .as_deref()
                    .is_some_and(|name| name.contains("Studio camera") && !name.contains("id-a"))
        }));
        click(&mut rt, "hud-choose-camera");
        assert_eq!(rt.state.menu.unwrap().kind, SetupMenu::Camera);
        assert_eq!(rt.state.actions.len(), 1);
    }
}

#[test]
fn rune_click_restores_crop_and_drag_commits_only_on_release() {
    let mut rt = runtime(false);
    click(&mut rt, "hud-area");
    assert!(rt.find("hud-width").is_none());
    rt.pointer_down(120.0, 120.0);
    rt.pointer_up(120.0, 120.0);
    rt.frame(0.0);
    assert!(!rt.state.state.crop);
    assert!(rt.state.actions.is_empty());
    click(&mut rt, "hud-area");
    rt.pointer_down(150.0, 200.0);
    rt.pointer_move(300.0, 400.0);
    rt.frame(0.0);
    assert!(rt.state.actions.is_empty());
    rt.pointer_up(300.0, 400.0);
    rt.frame(0.0);
    assert_eq!(
        rt.state.actions,
        [HudAction::Area([-810.0, 300.0, 150.0, 200.0])]
    );
}

#[test]
fn rune_dimension_edit_selects_all_keeps_origin_and_blurs_to_clamped_value() {
    let mut rt = runtime(true);
    rt.update(|_, tx| tx.focus("hud-width", true));
    rt.frame(0.0);
    let origin = rt.find("hud-width").unwrap();
    assert_eq!(rt.state.state.fields[0].selected(), "480");
    rt.key(KeyEvent {
        key: Key::Text("3".into()),
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(rt.find("hud-width"), Some(origin));
    assert_eq!(rt.state.hud.selection.frame[2], 48.0);
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(rt.state.state.fields[0].text, "48");
    assert!(rt.state.state.editing.is_none());
}
