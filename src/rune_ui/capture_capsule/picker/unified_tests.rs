use rune::text::TextSystem;
use rune::{Env, Runtime};
use serde_json::Value;

use super::unified::{Bar, BarAction, BarPurpose, Look, READOUT_H, badge_metrics, veil_alpha};
use super::{Aim, Kind, Mode, PickerState, Scene, tests as classic, view};
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};

fn noop(_: BarAction) {}

fn sample_bar(purpose: BarPurpose, annotate: bool) -> Bar {
    Bar {
        purpose,
        annotate,
        microphone: RECORD_MICROPHONE_DEFAULT.into(),
        microphones: Some(vec!["Built-in Microphone".into()]),
        system_audio: true,
        over: false,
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
    assert!(find("audio").is_none(), "audio button hidden in Shot mode");
    let annotate = must("annotate");
    assert_eq!(annotate["name"].as_str(), Some("Annotate"));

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

    // When capture.enabled (annotate) is off, only Close + targets (Screenshot) remain:
    // purpose_track, sound_button, and annotate_button are all omitted.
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
fn unified_picker_tracks_hovered_window_for_shift_to_annotate_in_area_mode() {
    let mut state = unified_state(
        classic::aim(Mode::Area, [500.0, 300.0]),
        sample_bar(BarPurpose::Shot, true),
    );
    assert_eq!(
        *state.annotate.lock().unwrap(),
        Some(crate::capture_host::CaptureTarget::Window { id: 1 })
    );

    // Hovering the bar preserves the last window target instead of overwriting it.
    state.unified.as_mut().unwrap().over = true;
    state.aim.as_mut().unwrap().pointer = Some([20.0, 20.0]);
    state.restage();
    assert_eq!(
        *state.annotate.lock().unwrap(),
        Some(crate::capture_host::CaptureTarget::Window { id: 1 })
    );

    // Leaving the bar over desktop clears it.
    state.unified.as_mut().unwrap().over = false;
    state.restage();
    assert_eq!(*state.annotate.lock().unwrap(), None);

    // Closing via follow() clears both annotate and bar.over.
    state.aim.as_mut().unwrap().pointer = Some([500.0, 300.0]);
    state.restage();
    assert!(state.annotate.lock().unwrap().is_some());
    state.unified.as_mut().unwrap().over = true;
    state.want(None);
    let mut tx = rune::Tx::default();
    assert!(state.follow(&mut tx));
    assert_eq!(*state.annotate.lock().unwrap(), None);
    assert!(!state.unified.as_ref().unwrap().over);
}

#[test]
fn space_mid_drag_and_close_clear_picker_dragging_flag() {
    let mut state = unified_state(
        classic::aim(Mode::Area, [200.0, 200.0]),
        sample_bar(BarPurpose::Shot, true),
    );
    let mut tx = rune::Tx::default();
    crate::screenshots::set_picker_dragging(false);

    // Start an area drag: dragging flag turns on.
    state.dragged(rune::Phase::Down, [200.0, 200.0], false, &mut tx);
    assert!(crate::screenshots::picker_dragging_for_test());

    // Space switches Area -> Window mid-drag: follow() clears dragging flag.
    state.want(Some(Mode::Window));
    assert!(state.follow(&mut tx));
    assert!(!crate::screenshots::picker_dragging_for_test());

    // Starting another drag then closing also clears dragging flag.
    state.want(Some(Mode::Area));
    state.follow(&mut tx);
    state.dragged(rune::Phase::Down, [200.0, 200.0], false, &mut tx);
    assert!(crate::screenshots::picker_dragging_for_test());
    state.want(None);
    assert!(state.follow(&mut tx));
    assert!(!crate::screenshots::picker_dragging_for_test());

    // Moving to another display via place_on() clears dragging flag and bar.over.
    let mut state = unified_state(
        classic::aim(Mode::Area, [200.0, 200.0]),
        sample_bar(BarPurpose::Shot, true),
    );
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
