use super::unified::{BarAction, Purpose, text_enabled};
use super::unified_tests::{runtime, sample_bar, unified_state};
use super::{BADGE_MARGIN, Mode, tests::aim};
use crate::app_settings::ScreenshotToolbar;
use crate::capture_host::{CaptureTarget, DisplaySpace};
use crate::desktop::overlay_dock::Edge;
use crate::rune_ui::controls::CAPSULE;
use rune::{Phase, Tx};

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
        s.aim().unwrap().shortcut(),
        Some(CaptureTarget::Display {
            at: [-1680.0, -40.0]
        })
    );
    s.dragged(Phase::Down, [120.0, 80.0], false, &mut tx);
    s.dragged(Phase::Move, [320.0, 180.0], false, &mut tx);
    assert_eq!(s.badge.text, "200 × 100");
    assert_eq!(
        s.aim().unwrap().target(),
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
        (Purpose::Record, "Record · 120, 80", "200 × 100"),
        (Purpose::Text, "OCR", "OCR"),
    ] {
        if purpose == Purpose::Text && !text_enabled() {
            continue;
        }
        for cursor_info in [false, true] {
            let mut bar = sample_bar(purpose, true);
            bar.controls.cursor_info = cursor_info;
            let mut s = unified_state(aim(Mode::Area, [120.0, 80.0]), bar);
            let visible = cursor_info || purpose == Purpose::Text;
            assert_eq!(
                s.scene.badge.as_ref().map(|b| b.text.as_str()),
                visible.then_some(label)
            );
            let mut tx = Tx::default();
            s.dragged(Phase::Down, [120.0, 80.0], false, &mut tx);
            s.dragged(Phase::Move, [320.0, 180.0], false, &mut tx);
            assert_eq!(s.badge.text, drag);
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
        let mut bar = sample_bar(Purpose::Text, true);
        bar.over = true;
        let s = unified_state(aim(Mode::Area, [120.0, 80.0]), bar);
        assert!(runtime(s, false).presented("badge").is_none());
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
        rt.state.aim().unwrap().shortcut(),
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
pub(super) fn control_stills() -> [(&'static str, super::Aim, super::unified::Bar); 3] {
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
    [
        ("record-bottom", aim(Mode::Area, [200.0, 150.0]), bottom),
        ("cursor-none", aim(Mode::Area, [949.0, 590.0]), cursor),
        ("cursor-center", aim(Mode::Area, [200.0, 150.0]), center),
    ]
}
