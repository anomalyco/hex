use rune::text::TextSystem;
use rune::{Env, Runtime};
use serde_json::Value;

use super::unified::{
    AnnotateAim, Bar, BarAction, BarPurpose, Look, READOUT_H, badge_metrics, resolve_annotate_aim,
    veil_alpha,
};
use super::{Aim, Kind, Mode, PickerState, Scene, tests as classic, view};
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
use crate::capture_host::CaptureTarget;

fn noop(_: BarAction) {}

fn sample_bar(purpose: BarPurpose, annotate: bool) -> Bar {
    Bar {
        purpose,
        annotate,
        microphone: RECORD_MICROPHONE_DEFAULT.into(),
        microphones: Some(vec!["Built-in Microphone".into()]),
        system_audio: true,
        over: false,
        menu_open: false,
        act: noop,
    }
}

fn unified_state(aim: Aim, bar: Bar) -> PickerState {
    let mut state = PickerState::still(aim, true);
    state.screen_label = crate::desktop::i18n::tr("Full screen");
    state.unified = Some(bar);
    if let Some(pointer) = state.aim.as_ref().and_then(|a| a.pointer) {
        state.camera.set(state.pointer_offset(pointer));
    }
    state.restage();
    state
}

fn runtime(state: PickerState, dark: bool) -> Runtime<PickerState> {
    let size = (state.scene.size[0], state.scene.size[1]);
    let mut rt = crate::rune_ui::offscreen::runtime(
        state,
        view,
        size,
        Env {
            system_dark: dark,
            scale: 2.0,
        },
        TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.0);
    rt
}

fn a11y_nodes(tree: &Value) -> Vec<&Value> {
    fn walk<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
        out.push(node);
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(tree, &mut out);
    out
}

#[test]
fn unified_veil_is_zero_before_drag_and_on_screen_and_light_on_window_and_area() {
    assert_eq!(veil_alpha(Kind::None, 0.0, 0.0), 0.0);
    assert_eq!(veil_alpha(Kind::Area, 2.0, 3.0), 0.0);
    assert!(veil_alpha(Kind::Area, 4.0, 2.0) > 0.0);
    assert!(veil_alpha(Kind::Area, 200.0, 120.0) > veil_alpha(Kind::Window, 500.0, 300.0));
    assert!(veil_alpha(Kind::Window, 500.0, 300.0) > 0.0);
    assert_eq!(veil_alpha(Kind::Screen, 1440.0, 900.0), 0.0);
}

#[test]
fn unified_readout_and_screen_badge_have_expected_metrics_and_no_middots() {
    let mut area = classic::aim(Mode::Area, [300.0, 200.0]);
    let idle = Scene::labelled(&area, [300.0, 200.0], "Full screen", Look::Unified);
    assert_eq!(idle.kind, Kind::None);
    assert!(idle.badge.is_none());

    area.drag = Some([100.0, 120.0]);
    let drag = Scene::labelled(&area, [100.0, 120.0], "Full screen", Look::Unified);
    let badge = drag.badge.expect("area readout");
    assert_eq!(badge.text, "200 × 80");
    assert!(!badge.text.contains('·'));
    assert_eq!(badge.rect[3], READOUT_H);
    assert_eq!(badge_metrics(Kind::Area).1, READOUT_H);

    let screen = Scene::labelled(
        &classic::aim(Mode::Screen, [400.0, 300.0]),
        [400.0, 300.0],
        "Full screen",
        Look::Unified,
    );
    let tag = screen.badge.expect("screen tag");
    assert_eq!(tag.text, "Full screen");
    assert!(!tag.text.contains('·'));
}

#[test]
fn unified_capture_bar_exposes_accessible_controls_for_shot_and_record() {
    let shot = runtime(
        unified_state(
            classic::aim(Mode::Area, [300.0, 200.0]),
            sample_bar(BarPurpose::Shot, true),
        ),
        true,
    );
    let tree = shot.accessibility_json();
    let all = a11y_nodes(&tree);
    let find = |key: &str| all.iter().find(|n| n["key"].as_str() == Some(key)).copied();
    let must = |key: &str| {
        find(key).unwrap_or_else(|| {
            panic!(
                "missing key {key} in tree:\n{}",
                serde_json::to_string_pretty(&tree).unwrap()
            )
        })
    };

    let bar = must("unified-island");
    assert_eq!(bar["role"].as_str(), Some("group"));
    assert_eq!(bar["name"].as_str(), Some("Capture bar"));
    assert_eq!(must("close")["name"].as_str(), Some("Close"));
    let purpose = must("purpose");
    assert_eq!(purpose["role"].as_str(), Some("radio-group"));
    assert_eq!(purpose["name"].as_str(), Some("Capture"));
    assert_eq!(must("shot")["name"].as_str(), Some("Screenshot"));
    assert_eq!(must("record")["name"].as_str(), Some("Record"));
    assert_eq!(must("targets")["name"].as_str(), Some("Screenshot"));
    for (key, label) in [
        ("area", "Area"),
        ("window", "Window"),
        ("screen", "Full screen"),
    ] {
        let seg = must(key);
        assert_eq!(seg["role"].as_str(), Some("radio-button"), "key={key}");
        assert_eq!(seg["name"].as_str(), Some(label), "key={key}");
    }
    assert!(
        find("segment").is_none(),
        "target radio nodes carry unique keys directly rather than duplicate 'segment' wrappers"
    );
    assert!(find("audio").is_none(), "audio button hidden in Shot mode");
    let annotate = must("annotate");
    assert_eq!(annotate["name"].as_str(), Some("Annotate"));
    assert!(
        annotate["children"]
            .as_array()
            .is_none_or(std::vec::Vec::is_empty),
        "decorative keycap and inner label are hidden from screen readers: {annotate}"
    );

    // Record mode with annotate enabled shows purpose, target (Record), audio, and Annotate.
    let mut rec_bar = sample_bar(BarPurpose::Record, true);
    rec_bar.microphone = RECORD_MICROPHONE_NONE.into();
    rec_bar.system_audio = false;
    let rec = runtime(
        unified_state(classic::aim(Mode::Window, [500.0, 300.0]), rec_bar),
        false,
    );
    let rec_tree = rec.accessibility_json();
    let rec_all = a11y_nodes(&rec_tree);
    let rec_find = |key: &str| {
        rec_all
            .iter()
            .find(|n| n["key"].as_str() == Some(key))
            .copied()
    };
    assert!(rec_find("purpose").is_some());
    assert_eq!(
        rec_find("targets").unwrap()["name"].as_str(),
        Some("Record")
    );
    assert_eq!(
        rec_find("audio").unwrap()["name"].as_str(),
        Some("No microphone")
    );
    assert!(rec_find("annotate").is_some());

    // When capture.enabled (or active recording) disables annotate, only Close + targets remain.
    let off_bar = sample_bar(BarPurpose::Record, false);
    let off = runtime(
        unified_state(classic::aim(Mode::Window, [500.0, 300.0]), off_bar),
        false,
    );
    let off_tree = off.accessibility_json();
    let off_all = a11y_nodes(&off_tree);
    let off_find = |key: &str| {
        off_all
            .iter()
            .find(|n| n["key"].as_str() == Some(key))
            .copied()
    };
    assert_eq!(off_find("close").unwrap()["name"].as_str(), Some("Close"));
    assert_eq!(
        off_find("targets").unwrap()["name"].as_str(),
        Some("Screenshot")
    );
    assert!(
        off_find("purpose").is_none(),
        "purpose track hidden when capture is off"
    );
    assert!(
        off_find("audio").is_none(),
        "audio button hidden when capture is off"
    );
    assert!(
        off_find("annotate").is_none(),
        "annotate cue hidden when capture is off"
    );
}

#[test]
fn unified_picker_distinguishes_unresolved_from_desktop_for_fast_shift_to_annotate() {
    // Before load_windows() finishes (`windows == None`), annotate stays Unresolved
    // so an immediate Shift press falls back to live window resolution instead of
    // mistaking `None` for empty desktop.
    let mut pending = classic::aim(Mode::Area, [500.0, 300.0]);
    pending.windows = None;
    let mut state = unified_state(pending, sample_bar(BarPurpose::Shot, true));
    assert_eq!(*state.annotate.lock().unwrap(), AnnotateAim::Unresolved);
    assert_eq!(
        resolve_annotate_aim(*state.annotate.lock().unwrap(), || Some(77)),
        CaptureTarget::Window { id: 77 }
    );
    assert_eq!(
        resolve_annotate_aim(*state.annotate.lock().unwrap(), || None),
        CaptureTarget::Pointer
    );

    // Once windows arrive, restage() caches the hovered window.
    state.aim.as_mut().unwrap().windows = Some(classic::windows());
    state.restage();
    assert_eq!(*state.annotate.lock().unwrap(), AnnotateAim::Window(1));
    assert_eq!(
        resolve_annotate_aim(*state.annotate.lock().unwrap(), || panic!("cached")),
        CaptureTarget::Window { id: 1 }
    );

    // Hovering the bar preserves the last window target instead of overwriting it.
    state.unified.as_mut().unwrap().over = true;
    state.aim.as_mut().unwrap().pointer = Some([20.0, 20.0]);
    state.restage();
    assert_eq!(*state.annotate.lock().unwrap(), AnnotateAim::Window(1));

    // Leaving the bar over empty desktop marks Desktop (not Unresolved).
    state.unified.as_mut().unwrap().over = false;
    state.restage();
    assert_eq!(*state.annotate.lock().unwrap(), AnnotateAim::Desktop);
    assert_eq!(
        resolve_annotate_aim(*state.annotate.lock().unwrap(), || Some(99)),
        CaptureTarget::Pointer
    );

    // Closing via follow() resets annotate back to Unresolved and clears bar.over / menu_open.
    state.aim.as_mut().unwrap().pointer = Some([500.0, 300.0]);
    state.restage();
    assert_eq!(*state.annotate.lock().unwrap(), AnnotateAim::Window(1));
    state.unified.as_mut().unwrap().over = true;
    state.unified.as_mut().unwrap().menu_open = true;
    state.want(None);
    let mut tx = rune::Tx::default();
    assert!(state.follow(&mut tx));
    assert_eq!(*state.annotate.lock().unwrap(), AnnotateAim::Unresolved);
    assert!(!state.unified.as_ref().unwrap().over);
    assert!(!state.unified.as_ref().unwrap().menu_open);
}

#[test]
fn space_mid_drag_close_and_display_move_route_actions_and_dock_cleanly() {
    thread_local! {
        static RECORDED: std::cell::RefCell<Vec<BarAction>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn record_act(action: BarAction) {
        RECORDED.with(|r| r.borrow_mut().push(action.clone()));
        crate::screenshots::unified::act(action);
    }

    let mut bar = sample_bar(BarPurpose::Shot, true);
    bar.act = record_act;
    let mut state = unified_state(classic::aim(Mode::Area, [200.0, 200.0]), bar);
    let mut tx = rune::Tx::default();
    crate::screenshots::unified::act(BarAction::Dragging(false));
    RECORDED.with(|r| r.borrow_mut().clear());

    // Start an area drag: dragging flag turns on through BarAction::Dragging(true).
    state.dragged(rune::Phase::Down, [200.0, 200.0], false, &mut tx);
    assert!(crate::screenshots::picker_dragging_for_test());

    // Space switches Area -> Window mid-drag: follow() clears dragging flag.
    state.want(Some(Mode::Window));
    assert!(state.follow(&mut tx));
    assert!(!crate::screenshots::picker_dragging_for_test());

    // Starting another drag then closing clears dragging flag AND releases dock.
    state.want(Some(Mode::Area));
    state.follow(&mut tx);
    state.dragged(rune::Phase::Down, [200.0, 200.0], false, &mut tx);
    assert!(crate::screenshots::picker_dragging_for_test());
    state.want(None);
    assert!(state.follow(&mut tx));
    assert!(!crate::screenshots::picker_dragging_for_test());
    assert!(RECORDED.with(|r| r.borrow().contains(&BarAction::Dock(None))));

    // Moving to another display via place_on() clears dragging, bar.over, and updates dock.
    let mut bar2 = sample_bar(BarPurpose::Shot, true);
    bar2.act = record_act;
    let mut state = unified_state(classic::aim(Mode::Area, [200.0, 200.0]), bar2);
    state.dragged(rune::Phase::Down, [200.0, 200.0], false, &mut tx);
    state.unified.as_mut().unwrap().over = true;
    assert!(crate::screenshots::picker_dragging_for_test());
    assert!(state.place_on(
        Mode::Area,
        [1440.0, 0.0, 1440.0, 900.0],
        [1600.0, 300.0],
        &mut tx
    ));
    assert!(!crate::screenshots::picker_dragging_for_test());
    assert!(!state.unified.as_ref().unwrap().over);
    assert!(RECORDED.with(|r| r.borrow().contains(&BarAction::Dock(Some((None, 1440.0))))));

    // Unified dock claim clears a bottom Dictation HUD above the 40 pt bar + 64 pt margin.
    use crate::desktop::overlay_dock::{self, Align, Claim, Display, Edge, Surface};
    crate::screenshots::unified::dock(Some((Some(7), 1440.0)));
    let hud_claim = Claim {
        display: Display::Id("7".into()),
        display_width: Some(1440.0),
        edge: Edge::Bottom,
        align: Align::Center,
        inset: 0.0,
        margin: 48.0,
        size: (220.0, 36.0),
    };
    assert!(overlay_dock::clearance(Surface::Dictation, &hud_claim) > 0.0);
    crate::screenshots::unified::dock(None);
    assert_eq!(overlay_dock::clearance(Surface::Dictation, &hud_claim), 0.0);
}

/// `HEX_UNIFIED_PICKER_SNAPS=<folder>` writes light & dark overlay stills for
/// visual review (Area idle, Area dragged, Window, Screen, Record bar).
#[test]
#[ignore = "writes stills only when HEX_UNIFIED_PICKER_SNAPS is set"]
fn renders_unified_picker_stills() {
    let Some(folder) = std::env::var_os("HEX_UNIFIED_PICKER_SNAPS") else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        eprintln!("skipping unified picker stills: no GPU adapter");
        return;
    };
    let mut dragged = classic::aim(Mode::Area, [560.0, 380.0]);
    dragged.drag = Some([180.0, 120.0]);
    let cases = [
        (
            "area-idle",
            classic::aim(Mode::Area, [480.0, 300.0]),
            sample_bar(BarPurpose::Shot, true),
        ),
        ("area-drag", dragged, sample_bar(BarPurpose::Shot, true)),
        (
            "window",
            classic::aim(Mode::Window, [500.0, 300.0]),
            sample_bar(BarPurpose::Shot, true),
        ),
        (
            "screen-record",
            classic::aim(Mode::Screen, [640.0, 380.0]),
            sample_bar(BarPurpose::Record, true),
        ),
    ];
    for (name, aim, bar) in cases {
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            let mut rt = runtime(unified_state(aim.clone(), bar.clone()), dark);
            let (w, h) = ((aim.display[2] * 2.0) as u32, (aim.display[3] * 2.0) as u32);
            let mut renderer = crate::rune_ui::offscreen::renderer(&gpu.device);
            let target = crate::rune_ui::offscreen::target(&gpu.device, w, h);
            let pixels = crate::rune_ui::offscreen::paint(&gpu, &mut renderer, &target, &mut rt);
            rune::render::write_png(&folder.join(format!("{name}-{theme}.png")), w, h, &pixels)
                .unwrap();
        }
    }
}
