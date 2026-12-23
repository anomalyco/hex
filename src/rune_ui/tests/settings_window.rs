//! Navigation, keyboard ownership and layout in a live settings window.

use super::*;

#[test]
fn keyboard_shortcuts_goldens() {
    let _goldens = Goldens::collect();
    for dark in [true, false] {
        check_golden("mac-shortcuts", dark, PANE_SIZE);
        check_golden("mac-shortcuts-filtered", dark, PANE_SIZE);
    }
}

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
        // macOS keeps the unified Capture settings on screen: leaving the
        // Capture pane (or opening another pane) ends listening.
        tap(&mut annotate, "nav-history");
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
#[test]
fn system_text_scale_zooms_the_window_and_keeps_panes_unclipped() {
    use super::controls::MODAL;

    let mut rt = runtime("portal", true, PANE_SIZE);
    assert_eq!(rt.zoom(), 1.0);
    assert_eq!(rt.env().scale, GOLDEN_SCALE);
    assert_eq!(rt.viewport(), PANE_SIZE);

    for scale in [1.5_f32, 2.0] {
        let (view_w, view_h) = (PANE_SIZE.0 / scale, PANE_SIZE.1 / scale);
        rt.set_system_text_scale(scale);
        settle(&mut rt);
        assert!((rt.zoom() - scale).abs() < 1e-4, "zoom at {scale}");
        assert!(
            (rt.env().scale - GOLDEN_SCALE * scale).abs() < 1e-3,
            "env scale at {scale}"
        );
        let (vw, vh) = rt.viewport();
        assert!((vw - view_w).abs() < 0.5 && (vh - view_h).abs() < 0.5);

        let footer = element(&rt, "footer").rect;
        assert!(
            footer[1] + footer[3] <= view_h + 0.5,
            "sidebar footer stays inside {scale}× viewport: {footer:?} vs {view_h}"
        );
    }

    // History and Meetings keep both list and detail inside the panel at 1.5× and 2.0×.
    for scene in ["history", "meetings"] {
        for scale in [1.5_f32, 2.0] {
            let mut rt = runtime(scene, true, PANE_SIZE);
            rt.set_system_text_scale(scale);
            settle(&mut rt);
            let panel = element(&rt, "panel").rect;
            let list = element(&rt, "list-column").rect;
            let detail = element(&rt, "detail-card").rect;
            assert!(
                list[2] >= 140.0 && list[3] >= 100.0,
                "{scene} at {scale}× keeps list usable: {list:?}"
            );
            assert!(
                detail[0] >= panel[0] - 0.5
                    && detail[0] + detail[2] <= panel[0] + panel[2] + 0.5
                    && detail[2] >= 200.0,
                "{scene} at {scale}× keeps detail inside panel: {detail:?} vs {panel:?}"
            );
        }
    }

    // Setup screens fit inside the panel gutters at 1.5× and 2.0×.
    for scene in [
        "meetings-off",
        #[cfg(hex_capture)]
        "mac-scrawl-off",
    ] {
        for scale in [1.5_f32, 2.0] {
            let mut rt = runtime(scene, true, PANE_SIZE);
            rt.set_system_text_scale(scale);
            settle(&mut rt);
            let panel = element(&rt, "panel").rect;
            let column = element(&rt, "column").rect;
            assert!(
                column[0] >= panel[0] + METRICS.gutter - 1.0
                    && column[0] + column[2] <= panel[0] + panel[2] - METRICS.gutter + 1.0,
                "{scene} at {scale}× fits setup column in panel: {column:?} vs {panel:?}"
            );
        }
    }

    // Labs keeps its pane title visible alongside tabs and search at 1.5× and 2.0×.
    for scale in [1.5_f32, 2.0] {
        let mut rt = runtime("mac-labs", true, PANE_SIZE);
        rt.set_system_text_scale(scale);
        settle(&mut rt);
        let title = element(&rt, "pane-title").rect;
        let search = element(&rt, "labs-search").rect;
        let panel = element(&rt, "panel").rect;
        assert!(
            title[2] >= 28.0,
            "Labs title stays visible at {scale}×: {title:?}"
        );
        assert!(
            search[0] + search[2] <= panel[0] + panel[2] + 0.5,
            "Labs search stays in panel at {scale}×: {search:?} vs {panel:?}"
        );
    }

    // Modals (picker compare/all, shortcut mode, vocabulary, calls, stats) stay
    // inside the zoomed viewport margins at 1.5× and 2.0×.
    let modals = [
        ("picker", "transcription-picker", Some("close-picker")),
        (
            "picker-japanese-all",
            "transcription-picker",
            Some("close-picker"),
        ),
        (
            "shortcut-mode",
            "shortcut-mode-modal",
            Some("shortcut-mode-done"),
        ),
        (
            "mac-settings-vocabulary",
            "vocabulary",
            Some("close-vocabulary"),
        ),
        ("meetings-calls", "calls-sheet", Some("close-calls")),
        (
            "history-stats",
            "history-stats-dialog",
            Some("history-stats-close"),
        ),
    ];
    for (scene, dialog_key, action_key) in modals {
        for scale in [1.5_f32, 2.0] {
            let (view_w, view_h) = (PANE_SIZE.0 / scale, PANE_SIZE.1 / scale);
            let mut rt = runtime(scene, true, PANE_SIZE);
            rt.set_system_text_scale(scale);
            settle(&mut rt);
            let suffix = format!("/{dialog_key}");
            let dialog = rt
                .elements()
                .into_iter()
                .find(|e| {
                    !e.exiting
                        && e.role == "dialog"
                        && (e.key.as_deref() == Some(dialog_key) || e.path.ends_with(&suffix))
                })
                .unwrap_or_else(|| panic!("no dialog {dialog_key} in {scene}"))
                .rect;
            assert!(
                dialog[0] >= MODAL.margin - 1.0
                    && dialog[0] + dialog[2] <= view_w - MODAL.margin + 1.0
                    && dialog[1] >= MODAL.margin - 1.0
                    && dialog[1] + dialog[3] <= view_h - MODAL.margin + 1.0,
                "{scene} at {scale}× fits inside viewport margins: {dialog:?} vs ({view_w}, {view_h})"
            );
            if let Some(action) = action_key {
                let button = element(&rt, action).rect;
                assert!(
                    button[0] >= dialog[0] - 0.5
                        && button[0] + button[2] <= dialog[0] + dialog[2] + 0.5
                        && button[1] >= dialog[1] - 0.5
                        && button[1] + button[3] <= dialog[1] + dialog[3] + 0.5,
                    "{scene} at {scale}× keeps {action} inside dialog: {button:?} vs {dialog:?}"
                );
            }
        }
    }
}
