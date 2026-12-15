use rune::text::TextSystem;
use rune::{Env, Runtime};
use serde_json::Value;

use super::unified::{
    AnnotateAim, Bar, BarAction, Look, Purpose, READOUT_H, RecordOption, RecordOptions,
    badge_metrics, resolve_annotate_aim, text_enabled, veil_alpha,
};
use super::{Aim, Kind, Mode, PickerState, Scene, tests as classic, view};
use crate::app_settings::MaxResolution;
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
use crate::capture_host::CaptureTarget;

fn noop(_: BarAction) {}

#[test]
fn staging_places_and_opens_without_an_extra_follow_poll() {
    for unified in [false, true] {
        let mut s = PickerState::still(classic::aim(Mode::Area, [200.0, 200.0]), false);
        let mut tx = rune::Tx::default();
        s.open_session(
            7,
            Mode::Area,
            "Full screen",
            unified.then(|| sample_bar(Purpose::Shot, true)),
            Vec::new(),
            &mut tx,
        );
        assert_eq!(s.session_id, 7);
        if unified {
            assert!(
                !s.follow(&mut tx),
                "the open update already followed its mode"
            );
        } else {
            assert!(
                s.follow(&mut tx),
                "classic still commits its hidden pose in the host poll"
            );
        }
        assert_eq!(s.scene.on, unified);
        assert_eq!(
            s.lifecycle,
            if unified {
                super::Lifecycle::Open
            } else {
                super::Lifecycle::Opening
            }
        );
        assert!(s.shared.lock().unwrap().display.is_some());
        // Classic keeps its hidden-pose/fade transition. Unified is already on.
        super::poll(&mut s, 0.016, &mut tx);
        assert!(s.scene.on);
        assert_eq!(s.lifecycle, super::Lifecycle::Open);
    }
}

#[test]
fn unified_opens_opaque_on_its_first_frame() {
    let mut s = unified_state(
        classic::aim(Mode::Area, [200.0, 200.0]),
        sample_bar(Purpose::Shot, true),
    );
    s.lifecycle = super::Lifecycle::Closed;
    s.scene.on = false;
    let mut tx = rune::Tx::default();
    assert!(s.follow(&mut tx));
    assert_eq!(s.lifecycle, super::Lifecycle::Open);
    assert!(s.scene.on);
    let rt = runtime(s, true);
    assert_eq!(rt.presented("unified-island").unwrap().1, 1.0);
}
fn empty_mics() -> Vec<String> {
    Vec::new()
}

pub(super) fn sample_bar(purpose: Purpose, annotate: bool) -> Bar {
    Bar {
        purpose,
        annotate,
        microphone: RECORD_MICROPHONE_DEFAULT.into(),
        microphones: Some(vec!["Built-in Microphone".into()]),
        load_microphones: empty_mics,
        system_audio: true,
        options: full_quality(),
        options_open: false,
        over: false,
        act: noop,
        timer_seconds: 0,
        timer_armed: false,
    }
}

/// A record bar making a 1×, 1080p, 30 fps recording, which it says.
fn reduced_bar(options_open: bool) -> Bar {
    let mut bar = sample_bar(Purpose::Record, true);
    bar.options.set(RecordOption::OneX(true));
    bar.options
        .set(RecordOption::MaxResolution(MaxResolution::P1080));
    bar.options.set(RecordOption::Fps(30));
    bar.options_open = options_open;
    bar
}

/// Every Retina pixel at 60 fps: nothing for the bar to call out.
fn full_quality() -> RecordOptions {
    RecordOptions::of(&crate::app_settings::ScreenshotSettings::default())
}

pub(super) fn unified_state(aim: Aim, bar: Bar) -> PickerState {
    let mut state = PickerState::still(aim, true);
    state.session_id = 1;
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

pub(super) fn runtime(state: PickerState, dark: bool) -> Runtime<PickerState> {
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

pub(super) fn a11y_nodes(tree: &Value) -> Vec<&Value> {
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
            sample_bar(Purpose::Shot, true),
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
    if text_enabled() {
        let text = must("text");
        assert_eq!(text["name"].as_str(), Some("Text"));
        assert!(
            text["children"]
                .as_array()
                .is_none_or(std::vec::Vec::is_empty),
            "the Text segment's label is drawn, not announced twice: {text}"
        );
    } else {
        assert!(
            find("text").is_none(),
            "Text belongs to developer builds only"
        );
    }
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
    let mut rec_bar = sample_bar(Purpose::Record, true);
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
    if text_enabled() {
        assert_eq!(rec_find("text").unwrap()["name"].as_str(), Some("Text"));
    }

    // When capture.enabled (or active recording) disables annotate, Record and
    // its controls go; developer builds keep Text beside Screenshot.
    let off_bar = sample_bar(Purpose::Record, false);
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
    if text_enabled() {
        // Text keeps Screenshot company without Annotate's capture capability,
        // and Record, its audio and its Annotate keycap stay away.
        assert_eq!(
            off_find("purpose").unwrap()["name"].as_str(),
            Some("Capture")
        );
        assert_eq!(
            off_find("shot").unwrap()["name"].as_str(),
            Some("Screenshot")
        );
        assert_eq!(off_find("text").unwrap()["name"].as_str(), Some("Text"));
        assert!(
            off_find("record").is_none(),
            "Record needs Annotate's capture capability"
        );
    } else {
        assert!(
            off_find("purpose").is_none(),
            "purpose track hidden when capture is off"
        );
    }
    assert!(
        off_find("audio").is_none(),
        "audio button hidden when capture is off"
    );
    assert!(
        off_find("annotate").is_none(),
        "annotate cue hidden when capture is off"
    );
}

/// Developer builds' Text sits between Record and Annotate while Annotate is
/// available, and keeps Screenshot company when it isn't. The bar claims exactly
/// the width it draws, and choosing Text lands the pill on its segment at once.
#[test]
fn text_sits_between_record_and_annotate_and_beside_screenshot_without_it() {
    use super::unified_bar::{bar_width, purposes};

    assert_eq!(
        purposes(true, true),
        &[Purpose::Shot, Purpose::Record, Purpose::Text][..]
    );
    assert_eq!(purposes(true, false), &[Purpose::Shot, Purpose::Record][..]);
    assert_eq!(purposes(false, true), &[Purpose::Shot, Purpose::Text][..]);
    assert_eq!(purposes(false, false), &[Purpose::Shot][..]);

    // Whatever it offers, the drawn island is the pill the dock claims, so the
    // wider Text segment never leaves the claim behind or the bar clipped.
    for (annotate, purpose) in [
        (true, Purpose::Text),
        (false, Purpose::Text),
        (false, Purpose::Shot),
        (true, Purpose::Record),
    ] {
        let bar = sample_bar(purpose, annotate);
        let claimed = bar_width(&bar);
        let rt = runtime(
            unified_state(classic::aim(Mode::Area, [300.0, 500.0]), bar),
            true,
        );
        let island = rt.presented("unified-island").expect("the bar's island").0;
        assert!(
            (island[2] - claimed).abs() < 0.6,
            "{purpose:?} with annotate={annotate}: island {} wide, claimed {claimed}",
            island[2]
        );
    }

    // Choosing Text marks it in that frame, and the pill comes to rest on its
    // segment rather than on the old two-segment offsets.
    if text_enabled() {
        let mut rt = runtime(
            unified_state(
                classic::aim(Mode::Area, [300.0, 500.0]),
                sample_bar(Purpose::Shot, true),
            ),
            true,
        );
        rt.update(|s, tx| {
            s.unified.as_mut().unwrap().purpose = Purpose::Text;
            tx.animated();
        });
        rt.frame(1.0 / 60.0);
        let tree = rt.accessibility_json();
        let text = a11y_nodes(&tree)
            .into_iter()
            .find(|node| node["key"].as_str() == Some("text"))
            .expect("the Text segment");
        assert!(
            text["states"]
                .as_array()
                .is_some_and(|states| states.iter().any(|state| state.as_str() == Some("checked"))),
            "Text is selected in the frame it's chosen: {text}"
        );
        rt.settle_all();
        rt.frame(1.0);
        let pill = rt.presented("purpose-pill").expect("the purpose pill").0;
        let segment = rt.presented("text").expect("the Text segment").0;
        assert!(
            (pill[0] - segment[0]).abs() < 0.5 && (pill[2] - segment[2]).abs() < 0.5,
            "the pill sits on Text: {pill:?} on {segment:?}"
        );
    }

    // A stable build keeps its original bar: no Text segment, and with Annotate
    // off only Close and the targets.
    let stable = crate::dev_build::pretend_stable();
    assert!(!text_enabled());
    assert_eq!(
        purposes(true, text_enabled()),
        &[Purpose::Shot, Purpose::Record][..]
    );
    assert_eq!(purposes(false, text_enabled()), &[Purpose::Shot][..]);
    assert_eq!(
        sample_bar(Purpose::Text, true).shown_purpose(),
        Purpose::Shot,
        "a stale Text choice never reaches a stable bar"
    );
    let compact = bar_width(&sample_bar(Purpose::Shot, false));
    assert!(
        compact < 200.0,
        "the original Close + targets width: {compact}"
    );
    assert!(bar_width(&sample_bar(Purpose::Record, true)) > compact + 200.0);
    drop(stable);
}

#[test]
fn unified_picker_distinguishes_unresolved_from_desktop_for_fast_shift_to_annotate() {
    let mut pending = classic::aim(Mode::Area, [500.0, 300.0]);
    pending.windows = None;
    let mut state = unified_state(pending, sample_bar(Purpose::Shot, true));
    let annotate = |s: &PickerState| s.shared.lock().unwrap().annotate;
    assert_eq!(annotate(&state), AnnotateAim::Unresolved);
    assert_eq!(
        resolve_annotate_aim(annotate(&state), || Some(77)),
        CaptureTarget::Window { id: 77 }
    );
    assert_eq!(
        resolve_annotate_aim(annotate(&state), || None),
        CaptureTarget::Pointer
    );

    // Once windows arrive, restage() caches the hovered window.
    state.aim.as_mut().unwrap().windows = Some(classic::windows());
    state.restage();
    assert_eq!(annotate(&state), AnnotateAim::Window(1));
    assert_eq!(
        resolve_annotate_aim(annotate(&state), || panic!("cached")),
        CaptureTarget::Window { id: 1 }
    );

    // Hovering the bar preserves the last window target instead of overwriting it.
    state.unified.as_mut().unwrap().over = true;
    state.aim.as_mut().unwrap().pointer = Some([20.0, 20.0]);
    state.restage();
    assert_eq!(annotate(&state), AnnotateAim::Window(1));

    // Leaving the bar over empty desktop marks Desktop (not Unresolved).
    state.unified.as_mut().unwrap().over = false;
    state.restage();
    assert_eq!(annotate(&state), AnnotateAim::Desktop);
    assert_eq!(
        resolve_annotate_aim(annotate(&state), || Some(99)),
        CaptureTarget::Pointer
    );

    // Closing via follow() resets annotate back to Unresolved and clears bar.over / menu_open.
    state.aim.as_mut().unwrap().pointer = Some([500.0, 300.0]);
    state.restage();
    assert_eq!(annotate(&state), AnnotateAim::Window(1));
    state.unified.as_mut().unwrap().over = true;
    state.set_unified_menu(true);
    state.want(None);
    let mut tx = rune::Tx::default();
    assert!(state.follow(&mut tx));
    assert_eq!(annotate(&state), AnnotateAim::Unresolved);
    assert!(!state.unified.as_ref().unwrap().over);
    assert!(!state.unified_menu_open());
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

    let mut bar = sample_bar(Purpose::Shot, true);
    bar.act = record_act;
    let mut state = unified_state(classic::aim(Mode::Area, [200.0, 200.0]), bar);
    let mut tx = rune::Tx::default();
    crate::screenshots::unified::act(BarAction::Dragging(false));
    RECORDED.with(|r| r.borrow_mut().clear());

    // Start an area drag: dragging flag turns on through BarAction::Dragging(true).
    state.dragged(rune::Phase::Down, [200.0, 200.0], false, &mut tx);
    assert!(crate::screenshots::picker_dragging_for_test());

    // Space switches Area -> Window mid-drag: follow() clears dragging flag
    // without wiping the already-loaded window list.
    state.want(Some(Mode::Window));
    assert!(state.follow(&mut tx));
    assert!(!crate::screenshots::picker_dragging_for_test());
    assert!(state.aim().unwrap().windows.is_some());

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
    let mut bar2 = sample_bar(Purpose::Shot, true);
    bar2.act = record_act;
    let mut state = unified_state(classic::aim(Mode::Area, [200.0, 200.0]), bar2);
    state.dragged(rune::Phase::Down, [200.0, 200.0], false, &mut tx);
    state.unified.as_mut().unwrap().over = true;
    assert!(crate::screenshots::picker_dragging_for_test());
    RECORDED.with(|r| r.borrow_mut().clear());
    assert!(state.place_on_display(
        Some(2),
        &crate::capture_host::DisplaySpace::default(),
        Mode::Area,
        [1440.0, 0.0, 1440.0, 900.0],
        [1600.0, 300.0],
        &mut tx
    ));
    assert!(!crate::screenshots::picker_dragging_for_test());
    assert!(!state.unified.as_ref().unwrap().over);
    assert_eq!(
        state.shared.lock().unwrap().display.map(|d| d.target),
        Some(CaptureTarget::Display {
            at: [2160.0, 450.0],
        })
    );
    assert!(RECORDED.with(|r| {
        r.borrow().iter().any(|a| {
            matches!(a, BarAction::Dock(Some(c)) if c.display_width == Some(1440.0) && c.margin == super::bar_place::BAR_TOP)
        })
    }));
}

#[test]
fn bar_fades_in_place_on_close_and_drops_hit_during_area_drag_and_fade_out() {
    use super::bar_place::BAR_TOP;

    thread_local! {
        static ACTIONS: std::cell::RefCell<Vec<BarAction>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn record_action(action: BarAction) {
        ACTIONS.with(|a| a.borrow_mut().push(action));
    }

    let mut bar = sample_bar(Purpose::Shot, true);
    bar.act = record_action;
    let mut rt = runtime(
        unified_state(classic::aim(Mode::Area, [480.0, 300.0]), bar),
        true,
    );
    rt.poll = Some(super::poll);
    let (close_x, close_y) = rt.find("close").expect("close button");
    ACTIONS.with(|a| a.borrow_mut().clear());

    // Begin an Area drag and sweep right across the top-center bar:
    // bar is invisible and non-hit, so bar.over stays false and clicks cannot fire bar buttons.
    rt.pointer_move(300.0, 260.0);
    rt.pointer_down(300.0, 260.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(close_x, close_y);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.unified.as_ref().unwrap().over);
    rt.pointer_up(310.0, 270.0); // small drag cancels back to idle Area
    rt.settle_all();
    rt.frame(1.0 / 60.0);

    // Dismiss the picker (`want = None`): across the entire fade-out,
    // `unified-island` stays at `BAR_TOP` (never jumping up to y = 0 / notch),
    // and clicking the fading bar fires no action.
    ACTIONS.with(|a| a.borrow_mut().clear());
    rt.update(|s, _| s.want(None));
    for step in 1..=10 {
        rt.frame(0.03);
        let (island, _) = rt.presented("unified-island").expect("fading island");
        assert!(
            (island[1] - BAR_TOP).abs() < 0.5,
            "step {step}: bar jumped toward notch: {island:?}"
        );
        if step == 2 {
            rt.pointer_down(close_x, close_y);
            rt.pointer_up(close_x, close_y);
        }
    }
    assert!(
        !ACTIONS.with(|a| a.borrow().contains(&BarAction::Close)),
        "fading-out bar must not intercept clicks"
    );
    // Once HIDE_AFTER_S elapses, poll resets bar_place cleanly.
    rt.frame(0.2);
    assert_eq!(rt.state.bar_place.top(), 0.0);
}

/// The bar sits centred under the menu bar, where Annotate's capsule does,
/// and never nearer a taller menu bar or a notch than the dock's gap.
#[test]
fn the_bar_rests_top_centre_under_the_menu_bar_clear_of_a_notch() {
    use super::bar_place::{BAR_TOP, bar_top};
    use crate::rune_ui::capture_capsule::{PANEL_MARGIN, surface::TOP};
    use crate::rune_ui::controls::CAPSULE;

    assert_eq!(BAR_TOP, PANEL_MARGIN + TOP);
    assert_eq!(bar_top(0.0), BAR_TOP);
    assert_eq!(bar_top(24.0), BAR_TOP);
    assert_eq!(bar_top(32.0), 40.0);
    assert_eq!(bar_top(38.0), 46.0);

    for (mode, purpose) in [
        (Mode::Area, Purpose::Shot),
        (Mode::Window, Purpose::Record),
        (Mode::Screen, Purpose::Record),
        (Mode::Area, Purpose::Text),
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
        if purpose == Purpose::Record {
            let (audio, _) = rt.presented("audio").expect("the Audio button");
            assert!(audio[1] >= island[1] && audio[1] + audio[3] <= island[1] + island[3]);
            assert!(height - (audio[1] + audio[3]) > height * 0.75);
        }
    }
}

#[test]
fn audio_popup_loads_mics_resets_hover_and_ignores_stale_post_cancel_choices() {
    thread_local! {
        static ACTIONS: std::cell::RefCell<Vec<BarAction>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn record_action(action: BarAction) {
        ACTIONS.with(|a| a.borrow_mut().push(action));
    }
    fn lazy_mics() -> Vec<String> {
        vec!["USB Podcast Mic".into()]
    }

    let mut bar = sample_bar(Purpose::Shot, true);
    bar.microphones = None; // async mic enumeration hasn't returned yet
    bar.load_microphones = lazy_mics;
    bar.act = record_action;
    let mut rt = runtime(
        unified_state(classic::aim(Mode::Area, [300.0, 500.0]), bar),
        true,
    );
    ACTIONS.with(|a| a.borrow_mut().clear());

    let shot_pill = rt.presented("purpose-pill").expect("purpose-pill").0;

    // Flip Shot -> Record with animated transaction: purpose-pill glides smoothly.
    rt.update(|s, tx| {
        s.unified.as_mut().unwrap().purpose = Purpose::Record;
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

    // Cycle target Area -> Window: target-pill glides smoothly.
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
    assert!(mid_target[0] > area_pill[0]);
    rt.settle_all();
    rt.frame(1.0);
    let win_pill = rt.presented("target-pill").unwrap().0;
    assert!(mid_target[0] < win_pill[0]);

    // Hover and click Audio before async mics arrived: lazy_mics populates synchronously,
    // and resolving the menu clears both menu_open AND bar.over.
    let (ax, ay) = rt.find("audio").expect("audio button in Record bar");
    rt.pointer_move(ax, ay);
    rt.frame(0.016);
    assert!(rt.state.unified.as_ref().unwrap().over);
    rt.pointer_down(ax, ay);
    rt.pointer_up(ax, ay);
    rt.frame(0.016);
    assert!(rt.state.unified_menu_open());
    assert!(ACTIONS.with(|a| a.borrow().contains(&BarAction::MenuOpen(true))));
    assert_eq!(
        rt.state.unified.as_ref().unwrap().microphones.as_deref(),
        Some(&["USB Podcast Mic".to_string()][..])
    );
    rt.update(|s, _| s.unified.as_mut().unwrap().over = true);
    rt.resolve_popup(Some("device:USB Podcast Mic"))
        .expect("resolve audio popup");
    rt.frame(0.016);
    assert!(!rt.state.unified_menu_open());
    assert!(!rt.state.unified.as_ref().unwrap().over);
    assert!(ACTIONS.with(|a| a.borrow().contains(&BarAction::MenuOpen(false))));
    assert!(ACTIONS.with(|a| {
        a.borrow()
            .contains(&BarAction::Microphone("USB Podcast Mic".into()))
    }));

    // Reopen Audio, then cancel/supersede the session before popup resolves:
    // stale selection must not mutate bar or emit Microphone/SystemAudio actions.
    ACTIONS.with(|a| a.borrow_mut().clear());
    rt.pointer_down(ax, ay);
    rt.pointer_up(ax, ay);
    rt.frame(0.016);
    rt.update(|s, _| s.session_id = 99);
    rt.resolve_popup(Some("computer"))
        .expect("resolve stale popup");
    rt.frame(0.016);
    assert!(!rt.state.unified_menu_open());
    assert!(
        !ACTIONS.with(|a| {
            a.borrow()
                .iter()
                .any(|act| matches!(act, BarAction::SystemAudio(_) | BarAction::Microphone(_)))
        }),
        "stale popup selection after session change must be ignored"
    );
}

/// In the overlay dock the bar claims its actual pill width along the top edge:
/// it steps below a meeting thrown to the middle and Annotate's capsule, avoids
/// false collisions with corner pills when `annotate == false`, caches identical
/// claims, and moves the dictation HUD below the bar.
#[test]
fn the_bar_steps_below_a_capsule_in_its_place_and_the_hud_below_the_bar() {
    use super::bar_place::{BAR_TOP, bar_claim};
    use super::unified_bar::bar_width;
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

    let mut bar = sample_bar(Purpose::Shot, false);
    let compact_w = bar_width(&bar);
    assert!(compact_w < 400.0, "compact bar width={compact_w}");
    assert!(bar_width(&sample_bar(Purpose::Record, true)) > compact_w + 200.0);
    bar.act = record;
    let mut state = unified_state(classic::aim(Mode::Area, [300.0, 500.0]), bar);
    assert_eq!(
        last(),
        Some(BarAction::Dock(Some(bar_claim(
            None, width, compact_w, BAR_TOP
        ))))
    );
    let count_before = DOCKED.with(|d| d.borrow().len());
    assert!(!state.dock_bar(), "nothing in its way");
    assert_eq!(
        DOCKED.with(|d| d.borrow().len()),
        count_before,
        "cached claim skips redundant dock writes"
    );

    // Even on a 900 pt narrow display, the compact bar (`annotate == false`,
    // with Screenshot and Text) clears a 220 pt corner meeting pill (which a
    // hardcoded 520 pt box falsely hit).
    overlay_dock::claim(
        Surface::MeetingPill,
        Some(Claim {
            display: Display::Primary,
            display_width: Some(900.0),
            edge: Edge::Top,
            align: Align::End,
            inset: 12.0,
            margin: BAR_TOP,
            size: (220.0, 40.0),
        }),
    );
    let mut narrow_aim = classic::aim(Mode::Area, [200.0, 200.0]);
    narrow_aim.display = [0.0, 0.0, 900.0, 600.0];
    let narrow = unified_state(narrow_aim, sample_bar(Purpose::Shot, false));
    assert_eq!(narrow.bar_place.top(), BAR_TOP);
    overlay_dock::claim(Surface::MeetingPill, None);

    // Annotate's capsule is up where the bar rests: the bar steps below it.
    overlay_dock::claim(
        Surface::AnnotateCapsule,
        Some(top_centre(BAR_TOP, (300.0, 44.0))),
    );
    assert!(state.dock_bar(), "it moved");
    let below = BAR_TOP + 44.0 + GAP;
    assert_eq!(state.bar_place.top(), below);
    assert_eq!(
        last(),
        Some(BarAction::Dock(Some(bar_claim(
            None, width, compact_w, below
        ))))
    );
    assert!(!state.dock_bar(), "settled");
    let opened = unified_state(
        classic::aim(Mode::Area, [300.0, 500.0]),
        sample_bar(Purpose::Shot, false),
    );
    assert_eq!(opened.bar_place.top(), below);
    let rt = runtime(opened, true);
    assert_eq!(rt.presented("unified-island").unwrap().0[1], below);

    // A meeting panel thrown to the middle above them both: below that too.
    overlay_dock::claim(Surface::MeetingPanel, Some(top_centre(40.0, (360.0, 60.0))));
    assert!(state.dock_bar());
    assert!(state.bar_place.top() >= 40.0 + 60.0 + GAP);
    overlay_dock::claim(Surface::MeetingPanel, None);
    assert!(state.dock_bar());
    assert_eq!(state.bar_place.top(), below);

    // The capsule goes: back to its place.
    overlay_dock::claim(Surface::AnnotateCapsule, None);
    assert!(state.dock_bar());
    assert_eq!(state.bar_place.top(), BAR_TOP);

    // What it claims moves a dictation HUD under the menu bar below it.
    let bar_claim_top = bar_claim(None, 1440.0, compact_w, BAR_TOP);
    crate::screenshots::unified::dock(Some(bar_claim_top));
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
/// visual review (Area idle, Area dragged, Window, Screen, timer off/armed,
/// Record bar, Text bar).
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
            sample_bar(Purpose::Shot, true),
        ),
        ("area-drag", dragged, sample_bar(Purpose::Shot, true)),
        (
            "timer-off",
            classic::aim(Mode::Area, [480.0, 300.0]),
            Bar {
                timer_seconds: 5,
                ..sample_bar(Purpose::Shot, true)
            },
        ),
        (
            "timer-armed",
            classic::aim(Mode::Area, [480.0, 300.0]),
            Bar {
                timer_seconds: 5,
                timer_armed: true,
                ..sample_bar(Purpose::Shot, true)
            },
        ),
        (
            "window",
            classic::aim(Mode::Window, [500.0, 300.0]),
            sample_bar(Purpose::Shot, true),
        ),
        (
            "screen-record",
            classic::aim(Mode::Screen, [640.0, 380.0]),
            sample_bar(Purpose::Record, true),
        ),
        (
            "record-reduced",
            classic::aim(Mode::Screen, [640.0, 380.0]),
            reduced_bar(false),
        ),
        (
            "record-options",
            classic::aim(Mode::Screen, [640.0, 380.0]),
            Bar {
                options_open: true,
                ..sample_bar(Purpose::Record, true)
            },
        ),
        (
            "record-options-reduced",
            classic::aim(Mode::Screen, [640.0, 380.0]),
            reduced_bar(true),
        ),
        (
            "text",
            classic::aim(Mode::Area, [480.0, 300.0]),
            sample_bar(Purpose::Text, true),
        ),
        (
            "text-without-annotate",
            classic::aim(Mode::Area, [480.0, 300.0]),
            sample_bar(Purpose::Text, false),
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
