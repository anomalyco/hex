//! The unified capture bar's Options: the button's override chip, the
//! panel's controls, and what closes it.

use std::cell::RefCell;

use super::unified::{BarAction, Purpose, RecordOption, RecordOptions};
use super::unified_tests::{a11y_nodes, runtime, sample_bar, unified_state};
use super::{Mode, tests as classic, unified_bar};
use crate::app_settings::{MaxResolution, RecordingCodec, RecordingQuality};

thread_local! {
    static ACTIONS: RefCell<Vec<BarAction>> = const { RefCell::new(Vec::new()) };
}

fn record(action: BarAction) {
    ACTIONS.with(|actions| actions.borrow_mut().push(action));
}

fn acted(action: &BarAction) -> bool {
    ACTIONS.with(|actions| actions.borrow().contains(action))
}

/// A record bar with `options`, its picker open over a screen.
fn record_bar(options: RecordOptions) -> rune::Runtime<super::PickerState> {
    let mut bar = sample_bar(Purpose::Record, true);
    bar.options = options;
    bar.act = record;
    let rt = runtime(
        unified_state(classic::aim(Mode::Screen, [640.0, 520.0]), bar),
        true,
    );
    ACTIONS.with(|actions| actions.borrow_mut().clear());
    rt
}

fn full() -> RecordOptions {
    sample_bar(Purpose::Record, true).options
}

fn tap(rt: &mut rune::Runtime<super::PickerState>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

/// The accessibility name of the node keyed `key`, if it's in the tree.
fn name(rt: &rune::Runtime<super::PickerState>, key: &str) -> Option<String> {
    let tree = rt.accessibility_json();
    a11y_nodes(&tree)
        .into_iter()
        .find(|node| node["key"].as_str() == Some(key))
        .map(|node| node["name"].as_str().unwrap_or_default().to_owned())
}

#[test]
fn a_reduced_recording_is_named_on_the_bar_and_never_a_full_one() {
    assert_eq!(
        full().reduced(),
        None,
        "Retina, 60 fps, High: nothing to say"
    );
    // Either codec keeps every pixel and frame.
    let mut hevc = full();
    hevc.set(RecordOption::Codec(RecordingCodec::Hevc));
    assert_eq!(hevc.reduced(), None);

    let rt = record_bar(full());
    assert_eq!(name(&rt, "options").as_deref(), Some("Options"));
    assert!(rt.presented("reduced").is_none(), "no chip at full quality");
    let plain = rt.presented("unified-island").expect("the bar").0;
    assert!(
        (plain[2] - unified_bar::bar_width(rt.state.unified.as_ref().unwrap())).abs() < 0.5,
        "the dock claims the bar's width with its Options button: {plain:?}"
    );

    let mut reduced = full();
    reduced.set(RecordOption::OneX(true));
    reduced.set(RecordOption::Fps(30));
    assert_eq!(reduced.reduced().as_deref(), Some("1× · 30 fps"));
    let rt = record_bar(reduced);
    assert_eq!(
        name(&rt, "options").as_deref(),
        Some("Options: 1× · 30 fps"),
        "assistive technology hears what the chip shows"
    );
    let chip = rt.presented("reduced").expect("the override chip").0;
    let island = rt.presented("unified-island").expect("the bar").0;
    assert!(chip[0] >= island[0] && chip[0] + chip[2] <= island[0] + island[2]);
    assert!(island[2] > plain[2], "the bar grows by its chip");
    assert!(
        (island[2] - unified_bar::bar_width(rt.state.unified.as_ref().unwrap())).abs() < 0.5,
        "the dock claims the bar's width with its chip: {island:?}"
    );

    let mut all = reduced;
    all.set(RecordOption::MaxResolution(MaxResolution::P1080));
    all.set(RecordOption::Quality(RecordingQuality::Medium));
    assert_eq!(
        all.reduced().as_deref(),
        Some("1× · 1080p · 30 fps · Medium")
    );

    // A screenshot has no recording to configure.
    let shot = runtime(
        unified_state(
            classic::aim(Mode::Area, [300.0, 200.0]),
            sample_bar(Purpose::Shot, true),
        ),
        true,
    );
    assert!(name(&shot, "options").is_none());
}

#[test]
fn the_options_are_named_controls_and_a_pick_is_saved_and_shown_at_once() {
    let mut rt = record_bar(full());
    assert!(
        rt.presented("record-options").is_none(),
        "closed until asked"
    );
    tap(&mut rt, "options");
    assert!(rt.state.options_open());
    assert!(acted(&BarAction::OptionsOpen(true)));

    let (panel, alpha) = rt.presented("record-options").expect("the Options");
    assert_eq!(alpha, 1.0);
    let island = rt.presented("unified-island").unwrap().0;
    assert!(
        panel[1] >= island[1] + island[3],
        "under the bar: {panel:?}"
    );
    assert!(
        ((panel[0] + panel[2] * 0.5) - (island[0] + island[2] * 0.5)).abs() <= 1.0,
        "centred on it: {panel:?} {island:?}"
    );

    let tree = rt.accessibility_json();
    let all = a11y_nodes(&tree);
    let named = |role: &str| -> Vec<&str> {
        all.iter()
            .filter(|node| node["role"].as_str() == Some(role))
            .filter_map(|node| node["name"].as_str())
            .collect()
    };
    let groups = named("radio-group");
    for option in [
        "Resolution",
        "Max resolution",
        "Frame rate",
        "Codec",
        "Quality",
    ] {
        assert_eq!(
            groups.iter().filter(|name| **name == option).count(),
            1,
            "one {option} control: {groups:?}"
        );
    }
    let choices = named("radio-button");
    for choice in [
        "Retina 2×",
        "1× (half size)",
        "Original",
        "1440p",
        "1080p",
        "720p",
        "60 fps",
        "30 fps",
        "H.264",
        "HEVC",
        "High",
        "Medium",
        "Low",
    ] {
        assert!(choices.contains(&choice), "no {choice} in {choices:?}");
    }
    assert_eq!(
        name(&rt, "record-options").as_deref(),
        Some("Options"),
        "the panel is a named group"
    );

    // 30 fps: saved through the controller, and on the bar before it answers.
    let before = rt.presented("unified-island").unwrap().0[2];
    tap(&mut rt, "options-frame-rate/control/segment1");
    assert!(acted(&BarAction::Option(RecordOption::Fps(30))));
    assert_eq!(rt.state.unified.as_ref().unwrap().options.fps, 30);
    assert_eq!(name(&rt, "options").as_deref(), Some("Options: 30 fps"));
    assert!(rt.presented("unified-island").unwrap().0[2] > before);
    assert!(
        ACTIONS.with(|actions| {
            actions
                .borrow()
                .iter()
                .any(|action| matches!(action, BarAction::Dock(Some(_))))
        }),
        "the wider bar claims its place in the overlay dock again"
    );
    assert!(rt.state.options_open(), "a pick leaves the Options open");

    tap(&mut rt, "options-resolution/control/segment1");
    tap(&mut rt, "options-max-resolution/control/segment2");
    tap(&mut rt, "options-codec/choices/control/segment1");
    tap(&mut rt, "options-quality/control/segment2");
    for option in [
        RecordOption::OneX(true),
        RecordOption::MaxResolution(MaxResolution::ALL[2]),
        RecordOption::Codec(RecordingCodec::Hevc),
        RecordOption::Quality(RecordingQuality::ALL[2]),
    ] {
        assert!(acted(&BarAction::Option(option)), "{option:?} not saved");
    }
    // What a pick saves is what the settings then hold.
    let mut settings = crate::app_settings::ScreenshotSettings::default();
    for option in [
        RecordOption::OneX(true),
        RecordOption::Fps(30),
        RecordOption::Codec(RecordingCodec::Hevc),
    ] {
        option.remember(&mut settings);
    }
    assert!(settings.scale_to_1x);
    assert_eq!(settings.fps(), 30);
    assert_eq!(settings.record_codec, RecordingCodec::Hevc);
    assert_eq!(
        RecordOptions::of(&settings).reduced().as_deref(),
        Some("1× · 30 fps")
    );
}

#[test]
fn a_press_outside_the_options_closes_them_without_capturing() {
    let mut rt = record_bar(full());
    tap(&mut rt, "options");
    assert!(rt.state.options_open());
    ACTIONS.with(|actions| actions.borrow_mut().clear());

    // Away from the bar and the panel: on a classic picker this starts a capture.
    rt.pointer_move(120.0, 500.0);
    rt.pointer_down(120.0, 500.0);
    rt.pointer_up(120.0, 500.0);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.options_open());
    assert!(acted(&BarAction::OptionsOpen(false)));
    assert!(
        !acted(&BarAction::Dragging(true)),
        "the press only closed the Options"
    );
    assert!(rt.presented("record-options").is_none());

    // The button closes them too, and a press on the panel itself doesn't.
    tap(&mut rt, "options");
    let (panel, _) = rt.presented("record-options").expect("open again");
    let inside = (panel[0] + 6.0, panel[1] + 6.0);
    rt.pointer_move(inside.0, inside.1);
    rt.pointer_down(inside.0, inside.1);
    rt.pointer_up(inside.0, inside.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.options_open(), "its padding takes the press");
    assert!(!acted(&BarAction::Dragging(true)));
    tap(&mut rt, "options");
    assert!(!rt.state.options_open());

    // A bar that turns to screenshots has no Options to leave open, so the
    // next Escape is the picker's.
    tap(&mut rt, "options");
    ACTIONS.with(|actions| actions.borrow_mut().clear());
    rt.update(|s, _| {
        s.unified.as_mut().unwrap().purpose = Purpose::Shot;
        s.close_options_off_record();
    });
    rt.frame(1.0 / 60.0);
    assert!(acted(&BarAction::OptionsOpen(false)));
    assert!(!rt.state.unified.as_ref().unwrap().options_open);
}
