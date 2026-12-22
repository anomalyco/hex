use super::unified::{BarAction, Purpose, text_enabled};
use super::unified_tests::{runtime, sample_bar, unified_state};
use super::{Action, BADGE_MARGIN, Mode, PickerState, tests::aim};
use crate::app_settings::ScreenshotToolbar;
use crate::capture_host::{CaptureTarget, DisplaySpace};
use crate::desktop::overlay_dock::Edge;
use crate::rune_ui::controls::CAPSULE;
use rune::{Phase, Tx};
use std::sync::{Arc, Mutex};

fn drag_area(
    state: &mut PickerState,
    from: [f32; 2],
    to: [f32; 2],
    cancelled: bool,
) -> Option<CaptureTarget> {
    let starts = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&starts);
    state.set_act(Arc::new(move |action| {
        if let Action::Start(target) = action {
            sink.lock().unwrap().push(target);
        }
    }));
    let mut tx = Tx::default();
    state.dragged(Phase::Down, from, false, &mut tx);
    state.dragged(Phase::Move, to, false, &mut tx);
    let shortcut = state.shared.lock().unwrap().shortcut;
    if let Some(CaptureTarget::Area { rect }) = shortcut {
        // These fixtures have a zero display origin and 1× scale.
        assert_eq!(state.scene.target.map(f64::from), rect);
        if state.purpose() == Purpose::Record {
            assert_eq!(
                state.badge.text,
                super::size_label(rect[2] as f32, rect[3] as f32)
            );
        }
    } else {
        assert_eq!(shortcut, None);
        assert_eq!(state.scene.kind, super::Kind::None);
    }
    state.dragged(Phase::Up, to, cancelled, &mut tx);
    let started = starts.lock().unwrap().clone();
    assert!(started.len() <= 1);
    assert_eq!(
        started.first().copied(),
        if cancelled { None } else { shortcut }
    );
    started.first().copied()
}

fn classic_picker(purpose: Purpose) -> PickerState {
    let mut state = PickerState::still(aim(Mode::Area, [100.0, 100.0]), true);
    let mut tx = Tx::default();
    state.classic_purpose = purpose;
    state.open_session(1, Mode::Area, "Full screen", None, Vec::new(), &mut tx);
    state
}

#[test]
fn standalone_picker_snaps_reverse_drags_without_open_session() {
    let mut state = PickerState::new();
    let mut tx = Tx::default();
    state.want = Some(Mode::Area);
    assert!(state.place_on_display(
        None,
        &DisplaySpace::default(),
        Mode::Area,
        [0.0, 0.0, 960.0, 600.0],
        [100.0, 100.0],
        &mut tx,
    ));
    state.scene.on = true;
    state.lifecycle = super::Lifecycle::Open;
    assert_eq!(state.purpose(), Purpose::Record);
    assert_eq!(
        drag_area(&mut state, [100.0, 100.0], [99.0, 98.0], false),
        Some(CaptureTarget::Area {
            rect: [64.0, 64.0, 36.0, 36.0]
        })
    );
    assert!(state.lifecycle.is_picked());
}

#[test]
fn classic_area_limits_accept_tiny_shot_and_text_and_keep_36pt_for_record() {
    let tiny = [100.0, 100.0, 1.0, 0.5];
    for purpose in [Purpose::Shot, Purpose::Text] {
        let mut state = classic_picker(purpose);
        assert_eq!(state.purpose(), purpose);
        assert_eq!(
            drag_area(&mut state, [100.0, 100.0], [101.0, 100.5], false),
            Some(CaptureTarget::Area { rect: tiny })
        );
        assert!(state.lifecycle.is_picked());
    }
    for purpose in [Purpose::Shot, Purpose::Text, Purpose::Record] {
        for (to, cancelled) in [
            ([100.0, 100.0], false),
            ([100.0, 150.0], false),
            ([150.0, 100.0], false),
            ([101.0, 100.5], true),
        ] {
            let mut state = classic_picker(purpose);
            assert_eq!(drag_area(&mut state, [100.0, 100.0], to, cancelled), None);
            assert!(!state.lifecycle.is_picked());
            assert!(state.aim().unwrap().drag.is_none());
        }
    }
    let mut record = classic_picker(Purpose::Record);
    assert_eq!(record.purpose(), Purpose::Record);
    assert_eq!(
        drag_area(&mut record, [100.0, 100.0], [135.0, 180.0], false),
        Some(CaptureTarget::Area {
            rect: [100.0, 100.0, 36.0, 80.0]
        })
    );
    assert!(record.lifecycle.is_picked());
}

#[test]
fn unified_area_limits_accept_tiny_shot_and_text_and_keep_36pt_for_record() {
    let tiny = [100.0, 100.0, 1.0, 0.5];
    for purpose in [Purpose::Shot, Purpose::Text] {
        if purpose == Purpose::Text && !text_enabled() {
            continue;
        }
        let mut bar = sample_bar(purpose, true);
        bar.show_toolbar = false;
        let mut state = unified_state(aim(Mode::Area, [100.0, 100.0]), bar);
        assert_eq!(state.purpose(), purpose);
        assert_eq!(
            drag_area(&mut state, [100.0, 100.0], [101.0, 100.5], false),
            Some(CaptureTarget::Area { rect: tiny })
        );
        assert!(state.lifecycle.is_picked());
    }
    for purpose in [Purpose::Shot, Purpose::Text, Purpose::Record] {
        if purpose == Purpose::Text && !text_enabled() {
            continue;
        }
        for (to, cancelled) in [([100.0, 100.0], false), ([101.0, 100.5], true)] {
            let mut state =
                unified_state(aim(Mode::Area, [100.0, 100.0]), sample_bar(purpose, true));
            assert_eq!(drag_area(&mut state, [100.0, 100.0], to, cancelled), None);
            assert!(!state.lifecycle.is_picked());
            assert!(state.aim().unwrap().drag.is_none());
        }
    }
    let mut record = unified_state(
        aim(Mode::Area, [100.0, 100.0]),
        sample_bar(Purpose::Record, true),
    );
    record.unified.as_mut().unwrap().purpose = Purpose::Shot;
    assert_eq!(
        drag_area(&mut record, [100.0, 100.0], [101.0, 100.5], false),
        Some(CaptureTarget::Area { rect: tiny })
    );
    let mut record = unified_state(
        aim(Mode::Area, [100.0, 100.0]),
        sample_bar(Purpose::Record, true),
    );
    assert_eq!(
        drag_area(&mut record, [958.0, 598.0], [959.0, 599.0], false),
        Some(CaptureTarget::Area {
            rect: [924.0, 564.0, 36.0, 36.0]
        })
    );
}

#[test]
fn cursor_uses_local_points_even_when_the_engine_uses_retina_pixels() {
    let mut bar = sample_bar(Purpose::Shot, true);
    bar.controls.cursor_info = true;
    bar.controls.position = ScreenshotToolbar::None;
    let mut s = unified_state(aim(Mode::Area, [5.0, 9.0]), bar);
    let mut tx = Tx::default();
    let space = DisplaySpace {
        scale: 2.0,
        ..Default::default()
    };
    assert!(s.place_on_display(
        Some(2),
        &space,
        Mode::Area,
        [-960.0, -100.0, 960.0, 600.0],
        [-840.0, -20.0],
        &mut tx,
    ));
    assert_eq!(s.badge.text, "120, 80");
    assert_eq!(s.aim().unwrap().pointer, Some([120.0, 80.0]));
    assert_eq!(
        s.aim().unwrap().shortcut(s.purpose()),
        Some(CaptureTarget::Display {
            at: [-1680.0, -40.0]
        })
    );
    s.dragged(Phase::Down, [120.0, 80.0], false, &mut tx);
    s.dragged(Phase::Move, [320.0, 180.0], false, &mut tx);
    assert_eq!(s.badge.text, "200 × 100");
    assert_eq!(
        s.aim().unwrap().target(s.purpose()),
        Some(CaptureTarget::Area {
            rect: [-1680.0, -40.0, 400.0, 200.0]
        })
    );
    s.dragged(Phase::Up, [320.0, 180.0], false, &mut tx);
    assert!(s.lifecycle.is_picked());
}

#[test]
fn cursor_badges_follow_the_capture_purpose_while_aiming_and_dragging() {
    for (purpose, label, drag) in [
        (Purpose::Shot, "120, 80", "200 × 100"),
        (Purpose::Record, "120, 80", "200 × 100"),
    ] {
        for cursor_info in [false, true] {
            let mut bar = sample_bar(purpose, true);
            bar.controls.cursor_info = cursor_info;
            let mut s = unified_state(aim(Mode::Area, [120.0, 80.0]), bar);
            assert_eq!(
                s.scene.badge.as_ref().map(|b| b.text.as_str()),
                cursor_info.then_some(label),
                "{purpose:?} cursor_info={cursor_info}"
            );
            let mut tx = Tx::default();
            s.dragged(Phase::Down, [120.0, 80.0], false, &mut tx);
            s.dragged(Phase::Move, [320.0, 180.0], false, &mut tx);
            assert_eq!(
                s.scene.badge.as_ref().map(|b| b.text.as_str()),
                Some(drag),
                "{purpose:?} dragging"
            );
            assert_eq!(s.badge.text, drag);
        }
    }
    if text_enabled() {
        // Text always uses the compact pointer OCR tag (never the floating pill),
        // staying put at full opacity across press and drag in Area mode, and
        // sharing the same tag in Window and Screen modes regardless of cursor_info.
        for cursor_info in [false, true] {
            let mut bar = sample_bar(Purpose::Text, true);
            bar.controls.cursor_info = cursor_info;
            let hidden = |rt: &rune::Runtime<PickerState>, key: &str| {
                rt.presented(key).is_none_or(|(_, a)| a == 0.0)
            };
            let mut rt = runtime(unified_state(aim(Mode::Area, [120.0, 80.0]), bar), true);
            assert!(rt.state.scene.badge.is_none());
            assert!(hidden(&rt, "badge"));
            let (idle_rect, idle_alpha) = rt
                .presented("reticle-ocr-tag")
                .expect("compact OCR tag while aiming");
            assert_eq!(idle_alpha, 1.0);

            rt.update(|s, tx| s.dragged(Phase::Down, [120.0, 80.0], false, tx));
            rt.frame(1.0 / 60.0);
            assert!(rt.state.scene.badge.is_none());
            assert!(hidden(&rt, "badge"));
            let (down_rect, down_alpha) = rt
                .presented("reticle-ocr-tag")
                .expect("compact OCR tag on press");
            assert_eq!(down_rect, idle_rect, "OCR tag must not jump on drag start");
            assert_eq!(down_alpha, 1.0, "OCR tag must not fade on drag start");

            rt.update(|s, tx| s.dragged(Phase::Move, [320.0, 180.0], false, tx));
            rt.settle_all();
            rt.frame(0.0);
            assert!(rt.state.scene.badge.is_none());
            assert!(hidden(&rt, "badge"));
            assert!(hidden(&rt, "reticle"));
            let (drag_rect, drag_alpha) = rt
                .presented("reticle-ocr-tag")
                .expect("compact OCR tag while dragging");
            assert_eq!(drag_alpha, 1.0);
            assert_eq!([drag_rect[2], drag_rect[3]], [idle_rect[2], idle_rect[3]]);
            assert!(drag_rect[0] > 320.0 && drag_rect[1] > 180.0);

            // Dragging backward flips the same compact OCR tag outside the area.
            rt.update(|s, tx| s.dragged(Phase::Move, [60.0, 40.0], false, tx));
            rt.settle_all();
            rt.frame(0.0);
            let (rev_rect, rev_alpha) = rt
                .presented("reticle-ocr-tag")
                .expect("compact OCR tag while reverse-dragging");
            assert_eq!(rev_alpha, 1.0);
            assert_eq!([rev_rect[2], rev_rect[3]], [idle_rect[2], idle_rect[3]]);
            assert!(rev_rect[0] + rev_rect[2] < 60.0 && rev_rect[1] + rev_rect[3] < 40.0);

            for (mode, pointer) in [
                (Mode::Window, [500.0, 300.0]),
                (Mode::Screen, [640.0, 380.0]),
            ] {
                let mut bar = sample_bar(Purpose::Text, true);
                bar.controls.cursor_info = cursor_info;
                let s = unified_state(aim(mode, pointer), bar);
                assert!(
                    s.scene.badge.is_none(),
                    "{mode:?} cursor_info={cursor_info}"
                );
                let rt = runtime(s, true);
                assert!(hidden(&rt, "badge"));
                let (rect, alpha) = rt
                    .presented("reticle-ocr-tag")
                    .expect("compact OCR tag on Window/Screen");
                assert_eq!(alpha, 1.0, "{mode:?} cursor_info={cursor_info}");
                assert_eq!([rect[2], rect[3]], [idle_rect[2], idle_rect[3]]);
                assert!(rect[0] > pointer[0] && rect[1] > pointer[1]);
            }
        }
    }
}

#[test]
fn cursor_flips_at_every_corner_and_hides_over_controls() {
    let mut bar = sample_bar(Purpose::Shot, true);
    bar.controls.cursor_info = true;
    let mut s = unified_state(aim(Mode::Area, [5.0, 9.0]), bar);
    let mut tx = Tx::default();
    for x in [1.0, 959.0] {
        for y in [1.0, 599.0] {
            s.moved([x, y], &mut tx);
            let [left, top, w, h] = s.badge.rect;
            assert!(left >= BADGE_MARGIN && left + w <= 960.0 - BADGE_MARGIN);
            assert!(top >= BADGE_MARGIN && top + h <= 600.0 - BADGE_MARGIN);
            assert!(x < left || x > left + w);
            assert!(y < top || y > top + h);
        }
    }
    s.unified.as_mut().unwrap().over = true;
    assert!(runtime(s, false).presented("badge").is_none());
    if text_enabled() {
        // Text hides both the floating badge and its compact OCR tag over the controls.
        let mut bar = sample_bar(Purpose::Text, true);
        bar.over = true;
        let s = unified_state(aim(Mode::Area, [120.0, 80.0]), bar);
        assert!(s.scene.badge.is_none());
        let rt = runtime(s, false);
        assert!(rt.presented("badge").is_none());
        assert_eq!(rt.presented("reticle-ocr-tag").map(|(_, a)| a), Some(0.0));
    }
}

#[test]
fn recording_and_stills_have_independent_controls() {
    for (stills, recording, annotate) in [
        (false, true, false),
        (true, true, false),
        (true, false, true),
        (false, false, false),
    ] {
        let mut bar = sample_bar(Purpose::Record, annotate);
        bar.controls.stills = stills;
        bar.controls.recording = recording;
        bar.timer_seconds = 5;
        let s = unified_state(aim(Mode::Screen, [300.0, 180.0]), bar);
        let rt = runtime(s, false);
        let has = |name: &str| rt.presented(name).is_some();
        assert_eq!(has("unified-island"), stills || recording);
        assert_eq!(has("audio"), recording);
        assert_eq!(has("options"), recording);
        assert_eq!(has("annotate"), annotate);
        assert_eq!(has("record"), recording && stills);
        assert_eq!(has("text"), stills && text_enabled());
        if !stills {
            assert!(!has("shot") && !has("timer"));
        }
    }
}

#[test]
fn bottom_opens_menus_up_and_center_releases_the_edge() {
    thread_local! {
        static CLAIM: std::cell::Cell<Option<Edge>> = const { std::cell::Cell::new(None) };
    }
    fn record(action: BarAction) {
        if let BarAction::Dock(claim) = action {
            CLAIM.set(claim.map(|c| c.edge));
        }
    }
    let mut bar = sample_bar(Purpose::Record, true);
    bar.act = record;
    bar.controls.position = ScreenshotToolbar::Bottom;
    bar.options_open = true;
    let mut rt = runtime(unified_state(aim(Mode::Area, [300.0, 180.0]), bar), true);
    let [_, top, _, h] = rt.presented("unified-island").unwrap().0;
    let [_, y, _, panel] = rt.presented("record-options").unwrap().0;
    assert!(top + h <= 600.0 && top > 300.0);
    assert!(y >= 0.0 && y + panel < top);
    assert_eq!(CLAIM.get(), Some(Edge::Bottom));
    rt.update(|s, tx| {
        s.set_options_open(false);
        tx.instant();
    });
    rt.settle_all();
    rt.frame(0.016);
    let (x, y) = rt.find("audio").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.016);
    assert_eq!(rt.popup_menu().unwrap().selected_id(), Some("computer"));
    rt.resolve_popup(None).unwrap();
    let s = &mut rt.state;
    s.unified.as_mut().unwrap().controls.position = ScreenshotToolbar::Center;
    assert!(s.dock_bar());
    assert_eq!(CLAIM.get(), None);
    assert_eq!(s.bar_place.top(), (600.0 - CAPSULE.island_h) * 0.5);
    s.place_bar(None, [-300.0, 100.0, 320.0, 64.0]);
    assert!(s.bar_place.top() >= 0.0 && s.bar_place.top() + CAPSULE.island_h <= 64.0);
}

#[test]
fn none_unmounts_the_entire_toolbar_and_keeps_window_picking() {
    let mut bar = sample_bar(Purpose::Record, true);
    bar.options_open = true;
    bar.over = true;
    let mut s = unified_state(aim(Mode::Window, [500.0, 300.0]), bar);
    s.set_unified_menu(true);
    s.unified.as_mut().unwrap().controls.position = ScreenshotToolbar::None;
    s.dock_bar();
    assert!(!s.options_open() && !s.unified_menu_open() && !s.bar_visible());
    let mut rt = runtime(s, false);
    for key in [
        "unified-bar",
        "unified-island",
        "close",
        "audio",
        "record-options",
        "options-scrim",
    ] {
        assert!(rt.presented(key).is_none(), "{key}");
    }
    assert!(matches!(
        rt.state.aim().unwrap().shortcut(rt.state.purpose()),
        Some(CaptureTarget::Window { .. })
    ));
    rt.state
        .dragged(Phase::Down, [500.0, 300.0], false, &mut Tx::default());
    assert!(rt.state.lifecycle.is_picked());
}

#[test]
fn direct_picker_hides_the_toolbar_without_hit_regions() {
    for position in [
        ScreenshotToolbar::Top,
        ScreenshotToolbar::Bottom,
        ScreenshotToolbar::Center,
    ] {
        let mut bar = sample_bar(Purpose::Shot, true);
        bar.controls.position = position;
        bar.show_toolbar = false;
        bar.options_open = true;
        bar.over = true;
        let mut s = unified_state(aim(Mode::Window, [500.0, 300.0]), bar);
        assert!(!s.unified.as_ref().unwrap().has_toolbar());
        assert!(!s.options_open() && !s.unified_menu_open() && !s.bar_visible());
        s.dock_bar();
        let mut rt = runtime(s, false);
        for key in [
            "unified-bar",
            "unified-island",
            "close",
            "purpose",
            "shot",
            "text",
            "timer",
            "record-options",
            "options-scrim",
        ] {
            assert!(rt.presented(key).is_none(), "{position:?}: {key}");
        }
        // Hiding the toolbar for a direct capture leaves the saved position
        // intact so a later regular launch shows it there.
        let bar = rt.state.unified.as_ref().unwrap();
        assert!(!bar.show_toolbar && bar.controls.position == position);
        // A click where the toolbar would rest picks the window instead of
        // hitting an invisible toolbar control.
        rt.pointer_down(720.0, 24.0);
        rt.pointer_up(720.0, 24.0);
        rt.frame(0.016);
        assert!(rt.state.lifecycle.is_picked(), "{position:?}");
    }
}

/// Additional stills for the existing HEX_UNIFIED_PICKER_SNAPS fixture.
pub(super) fn control_stills() -> [(&'static str, super::Aim, super::unified::Bar); 8] {
    let mut bottom = sample_bar(Purpose::Record, true);
    bottom.options_open = true;
    bottom.controls.position = ScreenshotToolbar::Bottom;
    bottom.annotate = false;
    bottom.controls.stills = false;
    let mut cursor = sample_bar(Purpose::Text, false);
    cursor.controls.cursor_info = true;
    cursor.controls.position = ScreenshotToolbar::None;
    let mut center = sample_bar(Purpose::Shot, true);
    center.controls.cursor_info = true;
    center.controls.position = ScreenshotToolbar::Center;
    let mut record = sample_bar(Purpose::Record, true);
    record.controls.cursor_info = true;
    let mut reverse = aim(Mode::Area, [474.0, 295.0]);
    reverse.drag = Some([480.0, 300.0]);
    let mut text_drag = aim(Mode::Area, [560.0, 380.0]);
    text_drag.drag = Some([180.0, 120.0]);
    let mut text_drag_reverse = aim(Mode::Area, [180.0, 120.0]);
    text_drag_reverse.drag = Some([560.0, 380.0]);
    [
        ("record-reverse", reverse, sample_bar(Purpose::Record, true)),
        ("record-bottom", aim(Mode::Area, [200.0, 150.0]), bottom),
        ("area-record", aim(Mode::Area, [480.0, 300.0]), record),
        ("cursor-none", aim(Mode::Area, [949.0, 590.0]), cursor),
        ("cursor-center", aim(Mode::Area, [200.0, 150.0]), center),
        ("text-drag", text_drag, sample_bar(Purpose::Text, true)),
        (
            "text-drag-reverse",
            text_drag_reverse,
            sample_bar(Purpose::Text, true),
        ),
        (
            "text-window",
            aim(Mode::Window, [500.0, 300.0]),
            sample_bar(Purpose::Text, true),
        ),
    ]
}
