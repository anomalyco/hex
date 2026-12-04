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
    if let Some(display) = state.aim.as_ref().map(|a| a.display) {
        state.place_bar(None, display);
    }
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
    assert!(RECORDED.with(|r| {
        r.borrow().contains(&BarAction::Dock(Some((
            None,
            1440.0,
            super::bar_place::BAR_TOP,
        ))))
    }));
}

/// The bar sits centred under the menu bar, where Annotate's capsule does,
/// and never nearer a taller menu bar or a notch than the dock's gap.
#[test]
fn the_bar_rests_top_centre_under_the_menu_bar_clear_of_a_notch() {
    use super::bar_place::{BAR_TOP, bar_top};
    use crate::rune_ui::capture_capsule::{PANEL_MARGIN, surface::TOP};
    use crate::rune_ui::controls::CAPSULE;

    // Annotate's capsule: its panel's margin and the pill's place in it.
    assert_eq!(BAR_TOP, PANEL_MARGIN + TOP);
    // A plain 24 pt menu bar, one that hides, and a display that can't be
    // read: the capsule's own place, 12 pt under the bar.
    assert_eq!(bar_top(0.0), BAR_TOP);
    assert_eq!(bar_top(24.0), BAR_TOP);
    // A notch (32 pt at a MacBook Pro's default scale, 38 pt at its largest
    // text): 8 pt under it.
    assert_eq!(bar_top(32.0), 40.0);
    assert_eq!(bar_top(38.0), 46.0);

    for (mode, purpose) in [
        (Mode::Area, BarPurpose::Shot),
        (Mode::Window, BarPurpose::Record),
        (Mode::Screen, BarPurpose::Record),
    ] {
        let state = unified_state(
            classic::aim(mode, [300.0, 500.0]),
            sample_bar(purpose, true),
        );
        let [width, height] = state.scene.size;
        assert_eq!(state.bar_place.top(), BAR_TOP);
        let rt = runtime(state, true);
        let (island, _) = rt.presented("unified-island").expect("the bar's island");
        assert_eq!(island[1], BAR_TOP, "{mode:?}: under the menu bar");
        assert_eq!(island[3], CAPSULE.island_h);
        assert!(
            (island[0] + island[2] * 0.5 - width * 0.5).abs() < 0.5,
            "{mode:?}: centred, {island:?} on {width}"
        );
        assert!(
            island[1] + island[3] < height * 0.25,
            "{mode:?}: at the top"
        );
        // Its Audio menu hangs from the button's bottom edge, with the rest
        // of the display below it to open into.
        if purpose == BarPurpose::Record {
            let (audio, _) = rt.presented("audio").expect("the Audio button");
            assert!(audio[1] >= island[1] && audio[1] + audio[3] <= island[1] + island[3]);
            assert!(height - (audio[1] + audio[3]) > height * 0.75);
        }
    }
}

#[test]
fn audio_popup_opens_downward_from_top_bar_and_purpose_and_target_pills_slide_smoothly() {
    thread_local! {
        static ACTIONS: std::cell::RefCell<Vec<BarAction>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn record_action(action: BarAction) {
        ACTIONS.with(|a| a.borrow_mut().push(action));
    }

    let mut bar = sample_bar(BarPurpose::Shot, true);
    bar.act = record_action;
    let mut rt = runtime(
        unified_state(classic::aim(Mode::Area, [300.0, 500.0]), bar),
        true,
    );
    ACTIONS.with(|a| a.borrow_mut().clear());

    let shot_pill = rt.presented("purpose-pill").expect("purpose-pill").0;

    // Flip Shot -> Record with animated transaction (as Tab / ⌘⇧5 does):
    // purpose-pill glides smoothly mid-flight before settling on Record.
    rt.update(|s, tx| {
        s.unified.as_mut().unwrap().purpose = BarPurpose::Record;
        tx.animated();
    });
    rt.frame(0.04);
    let mid_purpose = rt.presented("purpose-pill").unwrap().0;
    assert!(
        mid_purpose[0] > shot_pill[0],
        "purpose-pill starts sliding right: start={shot_pill:?} mid={mid_purpose:?}"
    );
    rt.settle_all();
    rt.frame(1.0);
    let rec_pill = rt.presented("purpose-pill").unwrap().0;
    assert!(
        mid_purpose[0] < rec_pill[0],
        "purpose-pill interpolated smoothly before landing: mid={mid_purpose:?} end={rec_pill:?}"
    );

    // Cycle target Area -> Window -> Screen -> Area (as repeated ⌘⇧4 / ⌘⇧5 does):
    // target-pill glides smoothly between segments inside the settled Record bar.
    let area_pill = rt.presented("target-pill").expect("target-pill").0;
    rt.update(|s, tx| {
        if let Some(aim) = &mut s.aim {
            aim.mode = Mode::Window;
        }
        s.want(Some(Mode::Window));
        s.restage();
        tx.animated();
    });
    rt.frame(0.04);
    let mid_target = rt.presented("target-pill").unwrap().0;
    assert!(
        mid_target[0] > area_pill[0],
        "target-pill starts sliding right: start={area_pill:?} mid={mid_target:?}"
    );
    rt.settle_all();
    rt.frame(1.0);
    let win_pill = rt.presented("target-pill").unwrap().0;
    assert!(
        mid_target[0] < win_pill[0],
        "target-pill interpolated smoothly before landing: mid={mid_target:?} end={win_pill:?}"
    );

    // Click Audio button in top-center bar: popup menu has no positioned item,
    // so AppKit drops it downward from the button's bottom-left without clipping.
    let (ax, ay) = rt.find("audio").expect("audio button in Record bar");
    rt.pointer_down(ax, ay);
    rt.pointer_up(ax, ay);
    rt.frame(0.016);
    assert!(rt.state.unified_menu_open());
    assert!(ACTIONS.with(|a| a.borrow().contains(&BarAction::MenuOpen(true))));
    let menu = rt.popup_menu().expect("audio popup menu opened");
    assert_ne!(
        menu.clone().selected("dictation"),
        *menu,
        "menu has no selected/positioned item, so AppKit drops it downward from the Audio button's bottom edge"
    );
    rt.resolve_popup(Some("device:Built-in Microphone"))
        .expect("resolve audio popup");
    rt.frame(0.016);
    assert!(!rt.state.unified_menu_open());
    assert!(ACTIONS.with(|a| a.borrow().contains(&BarAction::MenuOpen(false))));
    assert!(ACTIONS.with(|a| {
        a.borrow()
            .contains(&BarAction::Microphone("Built-in Microphone".into()))
    }));
}

/// In the overlay dock the bar claims the top edge: it steps below a meeting
/// thrown to the middle and Annotate's capsule, comes back once they go, and
/// the dictation HUD under the menu bar steps below the bar.
#[test]
fn the_bar_steps_below_a_capsule_in_its_place_and_the_hud_below_the_bar() {
    use super::bar_place::BAR_TOP;
    use crate::desktop::overlay_dock::{self, Align, Claim, Display, Edge, GAP, Surface};
    use crate::rune_ui::controls::CAPSULE;

    thread_local! {
        static DOCKED: std::cell::RefCell<Vec<BarAction>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn record(action: BarAction) {
        if matches!(action, BarAction::Dock(_)) {
            DOCKED.with(|d| d.borrow_mut().push(action));
        }
    }
    let last = || DOCKED.with(|d| d.borrow().last().cloned());
    let width = classic::aim(Mode::Area, [300.0, 500.0]).display[2];
    let top_centre = |margin: f32, size: (f32, f32)| Claim {
        display: Display::Primary,
        display_width: Some(width),
        edge: Edge::Top,
        align: Align::Center,
        inset: 0.0,
        margin,
        size,
    };

    let mut bar = sample_bar(BarPurpose::Shot, false);
    bar.act = record;
    let mut state = unified_state(classic::aim(Mode::Area, [300.0, 500.0]), bar);
    assert_eq!(last(), Some(BarAction::Dock(Some((None, width, BAR_TOP)))));
    assert!(!state.dock_bar(), "nothing in its way");

    // Annotate's capsule is up where the bar rests (a capture recording):
    // the bar steps below it, and says where it is now.
    overlay_dock::claim(
        Surface::AnnotateCapsule,
        Some(top_centre(BAR_TOP, (300.0, 44.0))),
    );
    assert!(state.dock_bar(), "it moved");
    let below = BAR_TOP + 44.0 + GAP;
    assert_eq!(state.bar_place.top(), below);
    assert_eq!(last(), Some(BarAction::Dock(Some((None, width, below)))));
    assert!(!state.dock_bar(), "settled");
    // A picker opened with the capsule already up is drawn below it at once.
    let opened = unified_state(
        classic::aim(Mode::Area, [300.0, 500.0]),
        sample_bar(BarPurpose::Shot, false),
    );
    assert_eq!(opened.bar_place.top(), below);
    let rt = runtime(opened, true);
    assert_eq!(rt.presented("unified-island").unwrap().0[1], below);

    // A meeting panel thrown to the middle above them both: below that too.
    overlay_dock::claim(Surface::MeetingPanel, Some(top_centre(40.0, (360.0, 60.0))));
    assert!(state.dock_bar());
    assert!(state.bar_place.top() >= 40.0 + 60.0 + GAP);
    // A meeting pill in a corner is nowhere near the middle.
    overlay_dock::claim(Surface::MeetingPanel, None);
    overlay_dock::claim(
        Surface::MeetingPill,
        Some(Claim {
            align: Align::End,
            inset: 12.0,
            ..top_centre(40.0, (220.0, 40.0))
        }),
    );
    assert!(state.dock_bar());
    assert_eq!(state.bar_place.top(), below);

    // The capsule goes: back to its place.
    overlay_dock::claim(Surface::AnnotateCapsule, None);
    overlay_dock::claim(Surface::MeetingPill, None);
    assert!(state.dock_bar());
    assert_eq!(state.bar_place.top(), BAR_TOP);

    // What it claims moves a dictation HUD under the menu bar below it, and
    // leaves one at the bottom alone.
    crate::screenshots::unified::dock(Some((None, 1440.0, BAR_TOP)));
    let hud = |edge| Claim {
        edge,
        ..top_centre(30.0, (120.0, 26.0))
    };
    assert_eq!(
        30.0 + overlay_dock::clearance(Surface::Dictation, &hud(Edge::Top)),
        BAR_TOP + CAPSULE.island_h + GAP
    );
    assert_eq!(
        overlay_dock::clearance(Surface::Dictation, &hud(Edge::Bottom)),
        0.0
    );
    crate::screenshots::unified::dock(None);
    assert_eq!(
        overlay_dock::clearance(Surface::Dictation, &hud(Edge::Top)),
        0.0
    );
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
