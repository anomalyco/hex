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
fn a_shortcut_and_a_select_take_one_line_each_and_the_rules_span_their_cards() {
    let rt = runtime("mac-settings", true, MIN_WINDOW_SIZE);
    let shortcut = element(&rt, "basics/dictation-shortcut").rect;
    let mode = element(&rt, "basics/shortcut-mode").rect;
    assert_eq!(shortcut[3], mode[3]);
    for key in ["basics", "agent-card/card"] {
        let card = element(&rt, key).rect;
        let line = element(&rt, &format!("{key}/sep0")).rect;
        assert_eq!((line[0], line[2]), (card[0], card[2]), "{key}");
    }
}

#[test]
fn hovered_prompts_keep_the_same_icon_and_text_columns_as_settings() {
    let mut rt = runtime("mac-settings", true, MIN_WINDOW_SIZE);
    let icon = element(&rt, "dictation-shortcut/lead/icon").rect;
    let label = element(&rt, "dictation-shortcut/lead/copy/label").rect;
    let card = element(&rt, "agent-card/card");
    let heading = element(&rt, "agent-card/header-row/header").rect;
    let [x, _, w, _] = element(&rt, "agent-install").rect;
    assert_eq!(heading[0], icon[0]);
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
        assert_eq!(mark[0], icon[0], "{key}");
        assert_eq!(words[0], label[0], "{key}");
        for glyph in [mark, copy] {
            assert_eq!(glyph[2..], icon[2..], "{key}");
            let above = glyph[1] - top;
            let below = top + height - glyph[1] - glyph[3];
            assert!((above - below).abs() < 0.5, "{key}: {above} vs {below}");
        }
        let inset = left - card.rect[0];
        assert!((inset + row.radius - card.radius).abs() < 0.5, "{key}");
        let right = copy[0] + copy[2];
        assert!((x + w - right).abs() < 0.5, "{key}: install and copy");
        assert!(
            (mark[0] - left - (left + width - right)).abs() < 0.5,
            "{key}"
        );
    }
}

#[test]
fn whats_new_follows_labs_and_the_idle_footer_has_no_empty_status_line() {
    let rt = runtime("mac-settings", false, MIN_WINDOW_SIZE);
    let rect = |key| element(&rt, key).rect;
    let pitch = rect("nav-output")[1] - rect("nav-general")[1];
    assert_eq!(rect("nav-whats-new")[1] - rect("nav-labs")[1], pitch);
    let sidebar = rect("sidebar");
    let rule = rect("footer-rule");
    assert_eq!((rule[0], rule[2]), (sidebar[0], sidebar[2]));
    let check = rect("update-check");
    let credit = rect("built-with-opencode");
    assert_eq!(check[1] + check[3], credit[1]);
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
