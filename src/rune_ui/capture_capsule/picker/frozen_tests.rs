use super::unified::Purpose;
use super::unified_tests::sample_bar;
use super::{FrozenDisplay, Mode, PickerState, tests as classic};
use crate::capture_host::DisplaySpace;

#[test]
fn screenshot_picker_intercepts_clicks_above_menus_without_taking_keys() {
    use super::PickerKind;
    let (shot, level) = PickerKind::Screenshot.policy();
    assert_eq!(level, Some(201));
    assert_eq!(shot.input, rune::OverlayInput::All);
    assert_eq!(shot.keys, rune::KeyPolicy::None);
    let (annotate, level) = PickerKind::Annotate.policy();
    assert_eq!(level, None);
    assert_eq!(annotate.level, rune::OverlayLevel::AboveStatus);
}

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
        state.aim().unwrap().target(state.purpose()),
        Some(crate::capture_host::CaptureTarget::Display { .. })
    ));
    assert!(state.frozen_display().is_some());
}

/// Drive the real follow/poll/pick loop against two virtual displays. Only
/// native pointer reads and window operations are substituted.
pub(crate) fn exercise_picker(
    id: u64,
    frames: Vec<FrozenDisplay>,
    events: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
) -> (super::PickerDisplay, crate::capture_host::CaptureTarget) {
    use super::{Action, PickerDisplay, presentation::Surface};
    use crate::rune_ui::offscreen;
    use rune::render::Gpu;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    };

    struct Panel {
        monitor: Arc<AtomicU32>,
        events: Arc<Mutex<Vec<&'static str>>>,
    }
    impl Surface for Panel {
        fn pointer(&self) -> Option<(u32, DisplaySpace, [f32; 4], [f32; 2])> {
            let id = self.monitor.load(Ordering::Relaxed);
            let x = if id == 1 { 0. } else { -640. };
            self.events.lock().unwrap().push("read pointer");
            Some((
                id,
                DisplaySpace::default(),
                [x, 0., 640., 360.],
                [x + 200., 185.],
            ))
        }
        fn place(&self, _: &DisplaySpace, bounds: [f32; 4]) {
            self.events.lock().unwrap().push(if bounds[0] == 0. {
                "place A"
            } else {
                "place B"
            });
        }
        fn input(&self, input: rune::OverlayInput) {
            self.events.lock().unwrap().push(match input {
                rune::OverlayInput::All => "accept input",
                rune::OverlayInput::None => "release input",
                _ => panic!("unexpected input policy"),
            });
        }
        fn visible(&self, shown: bool) {
            assert!(shown);
            self.events.lock().unwrap().push("show");
        }
    }

    fn render(state: PickerState, gpu: &Gpu, scale: f32, expected: [u8; 4]) -> PickerState {
        let text =
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = offscreen::runtime(
            state,
            super::view,
            (640., 360.),
            rune::Env::new(true, scale),
            text,
        );
        rt.frame(0.);
        let w = (640. * scale) as u32;
        let target = offscreen::target(&gpu.device, w, (360. * scale) as u32);
        let rgba = offscreen::paint(gpu, &mut offscreen::renderer(&gpu.device), &target, &mut rt);
        // Sample away from the toolbar, border and pointer on the very first frame.
        let offset = ((w * (260. * scale) as u32 + (100. * scale) as u32) * 4) as usize;
        // The full-screen selection has a 7% theme tint. Keep alpha exact
        // and bound the RGB difference by that compositing contribution.
        let pixel = &rgba[offset..offset + 4];
        assert_eq!(pixel[3], 255);
        for channel in 0..3 {
            assert!(
                pixel[channel].abs_diff(expected[channel]) <= 18,
                "{pixel:?} vs {expected:?}"
            );
        }
        rt.state
    }

    let monitor = Arc::new(AtomicU32::new(1));
    let mut state = PickerState::new();
    state.fixture = Some(Box::new(Panel {
        monitor: monitor.clone(),
        events: events.clone(),
    }));
    let shared = state.shared.clone();
    let (send, picked) = std::sync::mpsc::channel::<(PickerDisplay, _)>();
    state.set_act(Arc::new(move |action| {
        let Action::Start(target) = action else {
            panic!("expected a selection")
        };
        events.lock().unwrap().push("pick");
        send.send((shared.lock().unwrap().display.unwrap(), target))
            .unwrap();
    }));
    let mut tx = rune::Tx::default();
    state.open_session(
        id,
        Mode::Screen,
        "Full screen",
        Some(sample_bar(Purpose::Shot, true)),
        frames,
        &mut tx,
    );
    let gpu = Gpu::try_new(Gpu::instance(), None).expect("offscreen GPU");
    assert_eq!(state.aim().unwrap().pointer, Some([200., 185.]));
    let mut state = render(state, &gpu, 1., [255, 0, 0, 255]);
    monitor.store(2, Ordering::Relaxed);
    super::poll(&mut state, 0.2, &mut tx);
    assert_eq!(state.aim().unwrap().pointer, Some([200., 185.]));
    let mut state = render(state, &gpu, 2., [0, 255, 0, 255]);
    state.dragged(rune::Phase::Down, [200., 185.], false, &mut tx);
    picked.try_recv().unwrap()
}
