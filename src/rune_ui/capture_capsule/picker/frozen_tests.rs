use super::unified::Purpose;
use super::unified_tests::sample_bar;
use super::{FrozenDisplay, Mode, PickerState, tests as classic};
use crate::capture_host::DisplaySpace;

fn frame(id: u32, display: [f32; 4]) -> FrozenDisplay {
    FrozenDisplay::new(
        id,
        display.map(f64::from),
        rune::Pixels::from_rgba(1, 1, vec![id as u8, 20, 30, 255]),
    )
}

#[test]
fn first_frame_and_display_switches_use_the_opening_pixels_without_moving_the_pointer() {
    for unified in [false, true] {
        let pointer = [207., 193.];
        let aim = classic::aim(Mode::Area, pointer);
        let first = aim.display;
        let second = [-1440., -90., 1440., 900.];
        let mut state = PickerState::still(aim, false);
        let mut tx = rune::Tx::default();
        state.open_session(
            7,
            Mode::Area,
            "Full screen",
            unified.then(|| sample_bar(Purpose::Shot, true)),
            vec![frame(1, first), frame(2, second)],
            &mut tx,
        );
        super::poll(&mut state, 0.016, &mut tx);
        assert_eq!(state.aim().unwrap().pointer, Some(pointer));
        assert_eq!(state.frozen_display().unwrap().display_id, 1);
        let mut rt = super::unified_tests::runtime(state, true);
        assert!(rt.presented("frozen").is_some());
        let state = &mut rt.state;

        for (id, display) in [(2, second), (1, first)] {
            let at = [display[0] + pointer[0], display[1] + pointer[1]];
            assert!(state.place_on_display(
                Some(id),
                &DisplaySpace::default(),
                Mode::Area,
                display,
                at,
                &mut tx
            ));
            assert_eq!(state.aim().unwrap().pointer, Some(pointer));
            assert_eq!(state.frozen_display().unwrap().display_id, id);
        }
        state.aim.as_mut().unwrap().display[2] += 1.;
        assert!(state.frozen_display().is_none());
        state.want(None);
        super::poll(state, 0.032, &mut tx);
        assert!(state.frozen.is_empty());
    }
}

#[test]
fn cancelling_before_first_placement_releases_the_opening_pixels() {
    let aim = classic::aim(Mode::Area, [200., 200.]);
    let frames = vec![frame(1, aim.display)];
    let mut state = PickerState::still(aim, false);
    let mut tx = rune::Tx::default();
    state.open_session(1, Mode::Area, "Full screen", None, frames, &mut tx);
    state.want(None);
    state.follow(&mut tx);
    assert!(state.frozen.is_empty());
}

#[test]
fn timer_and_record_hide_the_cache_and_text_and_disarming_restore_it() {
    let aim = classic::aim(Mode::Area, [200., 200.]);
    let frames = vec![frame(1, aim.display)];
    let mut state = PickerState::still(aim, false);
    let mut bar = sample_bar(Purpose::Record, true);
    bar.timer_seconds = 5;
    let mut tx = rune::Tx::default();
    state.open_session(9, Mode::Area, "Full screen", Some(bar), frames, &mut tx);
    assert!(state.frozen_display().is_none());
    state.unified.as_mut().unwrap().purpose = Purpose::Shot;
    assert!(state.frozen_display().is_some());
    state.unified.as_mut().unwrap().timer_armed = true;
    assert!(state.frozen_display().is_none());
    state.unified.as_mut().unwrap().purpose = Purpose::Text;
    assert!(state.frozen_display().is_some());
    state.unified.as_mut().unwrap().purpose = Purpose::Shot;
    state.unified.as_mut().unwrap().timer_armed = false;
    assert!(state.frozen_display().is_some());
    state.aim.as_mut().unwrap().mode = Mode::Window;
    assert!(state.frozen_display().is_none());
    state.aim.as_mut().unwrap().pointer = Some([20., 20.]);
    assert!(matches!(
        state.aim().unwrap().target(),
        Some(crate::capture_host::CaptureTarget::Display { .. })
    ));
    assert!(state.frozen_display().is_some());
}
