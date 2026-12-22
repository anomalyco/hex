//! The unified capture bar's opt-in timer toggle: visibility, local session
//! state, width claim, and hiding the frozen preview while armed.

use rune::rune_json::Value;

use super::unified::{Bar, BarAction, Purpose};
use super::unified_tests::{a11y_nodes, runtime, sample_bar, unified_state};
use super::{Mode, PickerState, tests as classic};

/// `bar_width` rounds each measured label up to whole points, so the dock
/// claim can sit slightly above the drawn pill.
const CLAIM_SLACK: f32 = 1.5;

fn a11y_states(node: &Value) -> Vec<&str> {
    node["states"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

#[test]
fn timer_control_is_off_for_off_text_record_and_stable_builds() {
    for (purpose, annotate, seconds) in [
        (Purpose::Shot, true, 0),
        (Purpose::Text, true, 5),
        (Purpose::Record, true, 5),
        (Purpose::Record, false, 5),
    ] {
        let mut bar = sample_bar(purpose, annotate);
        bar.timer_seconds = seconds;
        let rt = runtime(
            unified_state(classic::aim(Mode::Area, [300.0, 200.0]), bar),
            true,
        );
        let tree = rt.accessibility_json();
        let all = a11y_nodes(&tree);
        assert!(
            all.iter().all(|node| node["key"].as_str() != Some("timer")),
            "{purpose:?} with annotate={annotate} and timer_seconds={seconds} has no timer"
        );
        assert!(rt.presented("timer").is_none());
    }

    let stable = crate::dev_build::pretend_stable();
    let rt = runtime(
        unified_state(
            classic::aim(Mode::Area, [300.0, 200.0]),
            Bar {
                timer_seconds: 5,
                ..sample_bar(Purpose::Shot, true)
            },
        ),
        true,
    );
    assert!(
        rt.presented("timer").is_none(),
        "the timer toggle is a developer-build control"
    );
    drop(stable);
}

#[test]
fn timer_toggle_is_local_accessible_and_keeps_its_width() {
    thread_local! {
        static ACTIONS: std::cell::RefCell<Vec<BarAction>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    fn record(action: BarAction) {
        ACTIONS.with(|actions| actions.borrow_mut().push(action));
    }

    let mut bar = sample_bar(Purpose::Shot, true);
    bar.timer_seconds = 5;
    bar.act = record;
    let claimed = super::unified_bar::bar_width(&bar);
    let mut rt = runtime(
        unified_state(classic::aim(Mode::Area, [300.0, 200.0]), bar),
        true,
    );
    ACTIONS.with(|actions| actions.borrow_mut().clear());

    let timer = |rt: &rune::Runtime<PickerState>| {
        let tree = rt.accessibility_json();
        let all = a11y_nodes(&tree);
        all.into_iter()
            .find(|node| node["key"].as_str() == Some("timer"))
            .expect("the timer toggle")
            .clone()
    };
    let before = timer(&rt);
    assert_eq!(before["role"].as_str(), Some("button"));
    assert_eq!(before["name"].as_str(), Some("Timer 5s"));
    assert!(!a11y_states(&before).contains(&"checked"));
    assert!(a11y_states(&before).contains(&"unchecked"));
    assert!(!a11y_states(&before).contains(&"disabled"));
    assert!(
        before["children"]
            .as_array()
            .is_none_or(|children| children.is_empty()),
        "the icon and duration are drawn, not announced twice: {before}"
    );

    let island = rt.presented("unified-island").expect("the bar").0;
    assert!(
        (island[2] - claimed).abs() < CLAIM_SLACK,
        "the dock claims the timer width: island {} wide, claimed {claimed}",
        island[2]
    );

    let (x, y) = rt.find("timer").expect("the timer hit target");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!(rt.state.unified.as_ref().unwrap().timer_armed);
    assert_eq!(
        ACTIONS.with(|actions| actions.borrow().clone()),
        vec![BarAction::Timer(true)]
    );
    assert!(rt.state.showing(), "toggling the timer does not pick");
    let armed = timer(&rt);
    assert!(a11y_states(&armed).contains(&"checked"));
    assert!(!a11y_states(&armed).contains(&"unchecked"));
    let after = rt.presented("unified-island").expect("the bar").0;
    assert!(
        (after[0] - island[0]).abs() < 0.01
            && (after[1] - island[1]).abs() < 0.01
            && (after[2] - island[2]).abs() < 0.01,
        "arming the timer does not move or resize the bar: {island:?} -> {after:?}"
    );

    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.unified.as_ref().unwrap().timer_armed);
    assert_eq!(
        ACTIONS.with(|actions| actions.borrow().clone()),
        vec![BarAction::Timer(true), BarAction::Timer(false)]
    );
    let off = timer(&rt);
    assert!(a11y_states(&off).contains(&"unchecked"));
    let off_island = rt.presented("unified-island").expect("the bar").0;
    assert!(
        (off_island[0] - island[0]).abs() < 0.01
            && (off_island[1] - island[1]).abs() < 0.01
            && (off_island[2] - island[2]).abs() < 0.01,
        "disarming the timer does not move or resize the bar: {island:?} -> {off_island:?}"
    );
}

#[test]
fn timer_armed_survives_purpose_switches_and_new_sessions_start_unarmed() {
    let mut staged = sample_bar(Purpose::Shot, true);
    staged.timer_seconds = 5;
    staged.timer_armed = true;
    let mut state = PickerState::still(classic::aim(Mode::Area, [200.0, 200.0]), false);
    let mut tx = rune::Tx::default();
    state.open_session(
        9,
        Mode::Area,
        "Full screen",
        Some(staged),
        Vec::new(),
        &mut tx,
    );
    assert!(
        !state.unified.as_ref().unwrap().timer_armed,
        "a new session always starts unarmed"
    );
    state.want(None);
    state.follow(&mut tx);

    let mut bar = sample_bar(Purpose::Shot, true);
    bar.timer_seconds = 5;
    let mut rt = runtime(
        unified_state(classic::aim(Mode::Area, [300.0, 200.0]), bar),
        true,
    );
    let (x, y) = rt.find("timer").expect("timer toggle");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!(rt.state.unified.as_ref().unwrap().timer_armed);

    for purpose in [Purpose::Text, Purpose::Record] {
        rt.update(move |s, _| {
            if let Some(bar) = &mut s.unified {
                bar.purpose = purpose;
            }
            s.close_options_off_record();
            s.dock_bar();
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.unified.as_ref().unwrap().timer_armed,
            "leaving Screenshot preserves the armed switch for {purpose:?}"
        );
        assert!(rt.find("timer").is_none(), "no timer in {purpose:?}");
        assert!(rt.presented("timer").is_none());
    }

    rt.update(|s, _| {
        if let Some(bar) = &mut s.unified {
            bar.purpose = Purpose::Shot;
        }
        s.dock_bar();
    });
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!(rt.state.unified.as_ref().unwrap().timer_armed);
    let tree = rt.accessibility_json();
    let all = a11y_nodes(&tree);
    let timer = all
        .into_iter()
        .find(|node| node["key"].as_str() == Some("timer"))
        .expect("the timer returns with Screenshot");
    assert!(a11y_states(timer).contains(&"checked"));
    let claimed = super::unified_bar::bar_width(rt.state.unified.as_ref().unwrap());
    let island = rt.presented("unified-island").expect("the bar").0;
    assert!((island[2] - claimed).abs() < CLAIM_SLACK);
}

#[test]
fn timer_width_is_claimed_for_every_delay_and_cached_for_dock_polls() {
    use super::unified_bar::bar_width;

    for annotate in [false, true] {
        let base_w = bar_width(&sample_bar(Purpose::Shot, annotate));
        for seconds in [2, 3, 5, 10] {
            let mut off = sample_bar(Purpose::Shot, annotate);
            off.timer_seconds = seconds;
            let mut armed = off.clone();
            armed.timer_armed = true;
            assert!((bar_width(&off) - bar_width(&armed)).abs() < 0.01);
            assert!(bar_width(&off) > base_w);
            for bar in [off, armed] {
                let claimed = bar_width(&bar);
                let rt = runtime(
                    unified_state(classic::aim(Mode::Area, [300.0, 500.0]), bar),
                    true,
                );
                let island = rt.presented("unified-island").expect("the bar").0;
                assert!(
                    (island[2] - claimed).abs() < CLAIM_SLACK,
                    "{seconds}s: island {} wide, claimed {claimed}",
                    island[2]
                );
            }
        }
        for purpose in [Purpose::Text, Purpose::Record] {
            let mut bar = sample_bar(purpose, annotate);
            bar.timer_seconds = 5;
            assert_eq!(
                bar_width(&bar),
                bar_width(&sample_bar(purpose, annotate)),
                "{purpose:?} never reserves timer width"
            );
        }
    }

    let mut bar = sample_bar(Purpose::Shot, true);
    bar.timer_seconds = 5;
    let _ = bar_width(&bar);
    super::super::surface::take_measurements();
    for _ in 0..10 {
        let _ = bar_width(&bar);
    }
    assert_eq!(
        super::super::surface::take_measurements(),
        0,
        "an unchanged timer bar must not reshape its labels"
    );
}
