use crate::capture_host::DisplaySpace;

use super::FrozenDisplay;
use super::tests as classic;
use super::unified::Purpose;
use super::unified_tests::{sample_bar, unified_state};

thread_local! {
    static FREEZE_REQUESTS: std::cell::RefCell<Vec<(u64, u32, [f64; 4])>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static FREEZE_TOKEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn record_freeze(id: u64, display_id: u32, frame: [f64; 4]) -> u64 {
    FREEZE_REQUESTS.with(|requests| requests.borrow_mut().push((id, display_id, frame)));
    FREEZE_TOKEN.with(|token| {
        let next = token.get() + 1;
        token.set(next);
        next
    })
}

#[test]
fn display_switches_request_a_fresh_freeze_and_reject_stale_or_mismatched_frames() {
    FREEZE_REQUESTS.with(|requests| requests.borrow_mut().clear());
    FREEZE_TOKEN.with(|token| token.set(0));
    let mut bar = sample_bar(Purpose::Shot, true);
    bar.freeze_display = Some(record_freeze);
    let mut state = unified_state(classic::aim(super::Mode::Area, [200.0, 200.0]), bar);
    let id = state.session_id;
    let pixels = || rune::Pixels::from_rgba(1, 1, vec![10, 20, 30, 255]);
    let old_frame = [0.0, 0.0, 960.0, 600.0];
    state.freeze_token = 7;
    assert!(state.accept_frozen(
        id,
        7,
        FrozenDisplay::new(1, old_frame.map(f64::from), pixels())
    ));
    assert!(state.frozen_display().is_some());
    assert!(
        !state.accept_frozen(
            id,
            6,
            FrozenDisplay::new(1, old_frame.map(f64::from), pixels())
        ),
        "a superseded capture token is ignored"
    );
    assert!(
        !state.accept_frozen(
            id,
            7,
            FrozenDisplay::new(1, [0.0, 0.0, 961.0, 600.0], pixels())
        ),
        "a frozen frame whose geometry differs is rejected"
    );
    assert!(
        !state.accept_frozen(
            id,
            7,
            FrozenDisplay::new(2, old_frame.map(f64::from), pixels())
        ),
        "another display's result is rejected"
    );

    FREEZE_REQUESTS.with(|requests| requests.borrow_mut().clear());
    let mut tx = rune::Tx::default();
    let space = DisplaySpace::default();
    let display = [1440.0, 0.0, 1440.0, 900.0];
    assert!(state.place_on_display(
        Some(2),
        &space,
        super::Mode::Area,
        display,
        [1600.0, 300.0],
        &mut tx
    ));
    assert_eq!(
        FREEZE_REQUESTS.with(|requests| requests.borrow().clone()),
        vec![(id, 2, display.map(f64::from))]
    );
    assert_eq!(state.freeze_token, 1);
    assert!(state.frozen.is_none());
    assert!(state.frozen_display().is_none());
    assert!(
        !state.accept_frozen(
            id,
            7,
            FrozenDisplay::new(1, old_frame.map(f64::from), pixels())
        ),
        "the old display's delayed result is discarded"
    );
    assert!(state.accept_frozen(
        id,
        1,
        FrozenDisplay::new(2, display.map(f64::from), pixels())
    ));
    assert!(state.frozen_display().is_some());

    state.unified.as_mut().unwrap().purpose = Purpose::Record;
    assert!(state.frozen_display().is_none());
    FREEZE_REQUESTS.with(|requests| requests.borrow_mut().clear());
    assert!(state.place_on_display(
        Some(3),
        &space,
        super::Mode::Area,
        [0.0, 900.0, 1440.0, 900.0],
        [100.0, 1000.0],
        &mut tx
    ));
    assert!(
        FREEZE_REQUESTS.with(|requests| requests.borrow().is_empty()),
        "moving displays while recording never freezes"
    );
    assert_eq!(state.freeze_token, 0);

    state.unified.as_mut().unwrap().purpose = Purpose::Shot;
    state.request_freeze();
    assert_eq!(
        FREEZE_REQUESTS.with(|requests| requests.borrow().clone()),
        vec![(id, 3, [0.0, 900.0, 1440.0, 900.0])]
    );
    let token = state.freeze_token;
    assert!(token > 1);
    assert!(state.accept_frozen(
        id,
        token,
        FrozenDisplay::new(3, [0.0, 900.0, 1440.0, 900.0], pixels())
    ));
    assert!(state.frozen_display().is_some());

    state.aim.as_mut().unwrap().mode = super::Mode::Window;
    assert!(state.frozen_display().is_none());
    state.aim.as_mut().unwrap().mode = super::Mode::Area;
    assert!(state.frozen_display().is_some());
    state.unified.as_mut().unwrap().purpose = Purpose::Text;
    assert!(state.frozen_display().is_some());
    state.want(None);
    assert!(!state.accept_frozen(
        id,
        token,
        FrozenDisplay::new(3, [0.0, 900.0, 1440.0, 900.0], pixels())
    ));
}

#[test]
fn timer_arm_hides_the_frozen_preview_but_keeps_and_restores_the_cache() {
    FREEZE_REQUESTS.with(|requests| requests.borrow_mut().clear());
    FREEZE_TOKEN.with(|token| token.set(0));
    let mut bar = sample_bar(Purpose::Shot, true);
    bar.timer_seconds = 5;
    bar.freeze_display = Some(record_freeze);
    let mut state = unified_state(classic::aim(super::Mode::Area, [200.0, 200.0]), bar);
    let id = state.session_id;
    let pixels = || rune::Pixels::from_rgba(1, 1, vec![10, 20, 30, 255]);
    let display = [0.0, 0.0, 960.0, 600.0];
    state.freeze_token = 3;
    assert!(state.accept_frozen(
        id,
        3,
        FrozenDisplay::new(1, display.map(f64::from), pixels())
    ));
    assert!(state.frozen_display().is_some());

    state.unified.as_mut().unwrap().timer_armed = true;
    assert!(
        state.frozen_display().is_none(),
        "an armed Shot shows the live screen"
    );
    assert!(
        state.frozen.is_some(),
        "the cached frame is kept while armed"
    );
    assert_eq!(state.freeze_token, 3);

    state.unified.as_mut().unwrap().purpose = Purpose::Text;
    assert!(
        state.frozen_display().is_some(),
        "Text always keeps its frozen frame"
    );
    state.unified.as_mut().unwrap().purpose = Purpose::Record;
    assert!(state.frozen_display().is_none());
    state.unified.as_mut().unwrap().purpose = Purpose::Shot;
    assert!(state.frozen_display().is_none());

    // A late frame arriving while armed is cached for disarming.
    assert!(state.accept_frozen(
        id,
        3,
        FrozenDisplay::new(1, display.map(f64::from), pixels())
    ));
    assert!(state.frozen_display().is_none());

    FREEZE_REQUESTS.with(|requests| requests.borrow_mut().clear());
    state.unified.as_mut().unwrap().timer_armed = false;
    assert!(state.frozen_display().is_some());
    assert!(
        FREEZE_REQUESTS.with(|requests| requests.borrow().is_empty()),
        "disarming shows the cached frame without requesting another"
    );

    state.unified.as_mut().unwrap().timer_armed = true;
    let mut tx = rune::Tx::default();
    let space = DisplaySpace::default();
    let moved = [1440.0, 0.0, 1440.0, 900.0];
    assert!(state.place_on_display(
        Some(2),
        &space,
        super::Mode::Area,
        moved,
        [1600.0, 300.0],
        &mut tx
    ));
    assert!(state.frozen_display().is_none());
    let token = state.freeze_token;
    assert!(token > 0);
    assert!(state.accept_frozen(
        id,
        token,
        FrozenDisplay::new(2, moved.map(f64::from), pixels())
    ));
    assert!(state.frozen_display().is_none());
    state.unified.as_mut().unwrap().timer_armed = false;
    assert!(state.frozen_display().is_some());
}
