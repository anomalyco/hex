//! Navigation, keyboard ownership and layout in a live settings window.

use super::*;

#[test]
fn leaving_a_recorder_releases_the_keyboard() {
    let mut general = runtime("mac-settings-recording", true, PANE_SIZE);
    assert!(matches!(general.state.capture, Capture::Listening { .. }));
    let (x, y) = general.find("nav-labs").unwrap();
    general.pointer_down(x, y);
    general.frame(1.0 / 60.0);
    assert!(
        general.state.labs_open,
        "Labs selects on press like its neighbours"
    );
    assert_eq!(general.state.capture, Capture::Idle);
    general.pointer_up(x, y);
    key(&mut general, Key::Command('f'), Mods::default());
    assert!(general.state.lab_store.search.focused);

    let mut meetings = runtime("meetings-settings", true, PANE_SIZE);
    meetings.state.settings.labs.meeting_shortcut = true;
    meetings.invalidate();
    settle(&mut meetings);
    tap(&mut meetings, "meeting-hotkey");
    assert!(matches!(meetings.state.capture, Capture::Listening { .. }));
    tap(&mut meetings, "meetings-view/segment0");
    assert_eq!(meetings.state.capture, Capture::Idle);

    #[cfg(hex_capture)]
    {
        let mut annotate = runtime("mac-scrawl", true, PANE_SIZE);
        settings::begin_capture(&mut annotate.state, ShortcutTarget::Capture);
        annotate.invalidate();
        settle(&mut annotate);
        assert!(matches!(annotate.state.capture, Capture::Listening { .. }));
        tap(&mut annotate, "annotate-view/segment0");
        assert_eq!(annotate.state.capture, Capture::Idle);
    }
}

#[test]
fn search_has_a_visible_anchor_even_during_setup() {
    for scene in [
        "meetings-off",
        #[cfg(hex_capture)]
        "mac-scrawl-off",
    ] {
        let mut rt = runtime(scene, true, (860.0, 560.0));
        assert!(rt.find("pane-header").is_none());
        let initial = rt.state.settings.clone();
        key(&mut rt, Key::Tab, Mods::default());
        let pane = focused(&rt);
        key(&mut rt, Key::Command('k'), Mods::default());
        settle(&mut rt);
        let field = element(&rt, "find-field").rect;
        assert!(
            field[0] >= 0.0
                && field[1] > 0.0
                && field[0] + field[2] < 860.0
                && field[1] + field[3] < 560.0,
            "{scene}: {field:?}"
        );
        assert!(focused(&rt).contains("find-field"));
        key(&mut rt, Key::Escape, Mods::default());
        settle(&mut rt);
        assert_eq!(focused(&rt), pane);
        tap(&mut rt, "find-settings");
        key(
            &mut rt,
            Key::Text("History retention".into()),
            Mods::default(),
        );
        key(&mut rt, Key::Enter, Mods::default());
        settle(&mut rt);
        assert_eq!(rt.state.pane, Pane::General);
        assert!(focused(&rt).contains("history-retention-row"));
        let control = element(&rt, "history-retention-row").rect;
        assert!(
            control[1] > METRICS.header_h && control[1] + control[3] <= 560.0 - SCROLL_FADE.1,
            "{scene}: {control:?}"
        );
        assert!(initial == rt.state.settings);
    }
}

/// A missing groove is too small to trip the whole-window pixel threshold.
#[test]
fn the_selected_tab_sits_inside_the_track_at_either_end() {
    for (scene, dark) in [("mac-labs", true), ("mac-labs-on", false)] {
        let rt = runtime(scene, dark, (860.0, 560.0));
        let track = element(&rt, "labs-tab");
        let tab = element(&rt, "labs-tab/indicator");
        let [x, y, w, h] = track.rect;
        let [u, v, width, height] = tab.rect;
        let end = (u - x).min(x + w - u - width);
        for gap in [end, v - y, y + h - v - height] {
            assert!(
                gap > 0.0 && (gap + tab.radius - track.radius).abs() < 0.5,
                "{scene}: gap {gap}, radii {} and {}",
                tab.radius,
                track.radius
            );
        }
    }
}

#[test]
fn prompt_icons_share_the_row_centre_and_clearance_on_hover() {
    let mut rt = runtime("mac-settings", true, (860.0, 560.0));
    let title = element(&rt, "agent-card/header-row/header").rect;
    let [x, _, w, _] = element(&rt, "agent-install").rect;
    for key in [
        "agent-prompt-teach",
        "agent-prompt-vocabulary",
        "agent-prompt-meeting",
    ] {
        let (u, v) = rt.find(key).unwrap();
        rt.pointer_move(u, v);
        rt.frame(1.0 / 60.0);
        let row = element(&rt, key);
        assert!(row.hover > 0.0);
        let [left, top, width, height] = row.rect;
        let mark = element(&rt, &format!("{key}/icon")).rect;
        let copy = element(&rt, &format!("{key}/copy")).rect;
        let words = element(&rt, &format!("{key}/copy-lines")).rect;
        let gap = mark[0] - left;
        for space in [
            mark[1] - top,
            top + height - mark[1] - mark[3],
            words[0] - mark[0] - mark[2],
            copy[1] - top,
            top + height - copy[1] - copy[3],
            left + width - copy[0] - copy[2],
        ] {
            assert!((space - gap).abs() < 0.5, "{key}: {space} vs {gap}");
        }
        assert!((title[0] - mark[0]).abs() < 0.5, "{key}: title and icon");
        assert!(
            (x + w - copy[0] - copy[2]).abs() < 0.5,
            "{key}: install and copy"
        );
    }
}

#[test]
fn output_keeps_the_preview_readable_when_the_window_narrows() {
    let mut rt = runtime("output", true, PANE_SIZE);
    let field = |rt: &Runtime<Ui>, key| element(rt, key).rect;
    let input = field(&rt, "try-input");
    let result = field(&rt, "try-result");
    assert!(input[0] + input[2] < result[0] && input[1] == result[1]);
    for width in [860.0, 536.0] {
        rt.set_viewport((width, 760.0), GOLDEN_SCALE);
        settle(&mut rt);
        let input = field(&rt, "try-input");
        let result = field(&rt, "try-result");
        assert!(
            input[1] + input[3] < result[1],
            "{width}: {input:?} {result:?}"
        );
        for [x, _, w, _] in [input, result] {
            assert!(x + w <= width - METRICS.gutter, "{width}: {x} + {w}");
        }
    }
}

#[test]
fn a_static_output_example_does_not_request_another_frame() {
    for reduced in [true, false] {
        let mut rt = runtime("output", true, PANE_SIZE);
        if reduced {
            rt.set_system_reduced_motion(true);
        } else {
            tap(&mut rt, "edit-with-agent");
            assert!(rt.state.output.prompt_copied);
        }
        settle(&mut rt);
        // Let the previously scheduled example change come due.
        rt.frame(10.0);
        assert_eq!(rt.wake_deadline(), None);
    }
}
