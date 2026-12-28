//! Labs › New settings window: General's groups, the Figma rows-v2 spacing,
//! settings search by the lab's names, and the one-press agent install.
//! Runs on every OS, unlike `tests`, so the lab's layout is checked where
//! it's built.

use rune::text::TextSystem;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;

mod keyboard_shortcuts;

const TALL: (f32, f32) = (980.0, 2800.0);
const PANE: (f32, f32) = (980.0, 760.0);

const GROUPS: [&str; 8] = [
    "shortcut",
    "microphone",
    "transcription",
    "spelling",
    "while-dictating",
    "history",
    "app",
    "agent-card",
];

fn runtime(scene: &str, size: (f32, f32)) -> Runtime<Ui> {
    let mut state = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
    let (_, apply) = SCENES
        .iter()
        .find(|(name, _)| *name == scene)
        .unwrap_or_else(|| panic!("no scene {scene}"));
    apply(&mut state);
    let env = Env {
        system_dark: false,
        scale: 2.0,
    };
    let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let mut rt = offscreen::runtime(state, view, size, env, text);
    rt.poll = Some(poll);
    rt.on_key = Some(on_key);
    rt.settle_all();
    rt.frame(0.0);
    rt
}

fn settle(rt: &mut Runtime<Ui>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

fn element(rt: &Runtime<Ui>, key: &str) -> rune::ElementInfo {
    let suffix = format!("/{key}");
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && (e.key.as_deref() == Some(key) || e.path.ends_with(&suffix)))
        .unwrap_or_else(|| panic!("no element {key}"))
}

fn rect(rt: &Runtime<Ui>, key: &str) -> [f32; 4] {
    element(rt, key).rect
}

fn press(rt: &mut Runtime<Ui>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

fn tap(rt: &mut Runtime<Ui>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn focused(rt: &Runtime<Ui>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .map(|e| e.path)
        .unwrap_or_default()
}

#[test]
fn headings_sit_on_their_groups_edge_in_the_figma_type() {
    let rt = runtime("mac-settings-rows", TALL);
    let title = rect(&rt, "pane-title");
    let mut above: Option<[f32; 4]> = None;
    // The agent setup sits high until it's finished, so walk the groups
    // top to bottom.
    let mut groups = GROUPS.to_vec();
    groups.sort_by(|a, b| {
        let top = |group: &str| rect(&rt, &format!("{group}/card"))[1];
        top(a).total_cmp(&top(b))
    });
    for group in groups {
        let heading = element(&rt, &format!("{group}/header"));
        let card = rect(&rt, &format!("{group}/card"));
        let style = heading.text_style.expect("a heading is text");
        assert_eq!((style.size, style.weight), (13.0, 530.0), "{group}");
        assert_eq!(
            heading.rect[0], card[0],
            "{group}: heading on the group's edge"
        );
        assert_eq!(card[0], title[0], "{group}: group under the pane title");
        let gap = card[1] - heading.rect[1] - heading.rect[3];
        assert!((gap - 16.0).abs() < 0.5, "{group}: {gap} under the heading");
        if let Some(previous) = above {
            let between = heading.rect[1] - previous[1] - previous[3];
            assert!((between - 32.0).abs() < 0.5, "{group}: {between} above");
        } else {
            let below_title = heading.rect[1] - title[1] - title[3];
            assert!(
                (below_title - 24.0).abs() < 0.5,
                "{group}: {below_title} below the pane title"
            );
        }
        above = Some(card);
    }
}

#[test]
fn shortcut_reset_keeps_the_row_still_and_names_the_default() {
    use crate::app_settings::HotkeyBinding;

    let mut rt = runtime("mac-settings-rows-reset", PANE);
    let off = rect(&rt, "paste-last");
    let reset = element(&rt, "restore-paste-last");
    assert_eq!(reset.label.as_deref(), Some("Reset"));
    assert_eq!((reset.rect[2], reset.rect[3]), (24.0, 24.0));
    let cancel = element(&rt, "restore-cancel-shortcut");
    assert_eq!((cancel.rect[2], cancel.rect[3]), (24.0, 24.0));
    let keys = rect(&rt, "cancel-hotkey");
    let key = rect(&rt, "cancel-hotkey/content/face/keys/keycap0");
    assert_eq!(keys[3], 26.0);
    assert_eq!(key[3], 18.0);
    let paste_keys = rect(&rt, "paste-last-hotkey");
    assert_eq!(paste_keys[3], 26.0);
    let center = |r: [f32; 4]| r[1] + r[3] / 2.0;
    assert!((center(reset.rect) - center(paste_keys)).abs() < 0.5);
    assert!((center(cancel.rect) - center(keys)).abs() < 0.5);
    assert!((center(key) - center(keys)).abs() < 0.5);
    assert!(cancel.rect[0] + cancel.rect[2] < key[0]);
    assert!(reset.rect[0] + reset.rect[2] < rect(&rt, "paste-last-hotkey")[0]);
    let paste = HotkeyBinding::paste_last_default();
    let expected = if cfg!(target_os = "macos") {
        "Reset to ⌥⇧V".to_owned()
    } else {
        format!("Reset to {}", paste.keycaps().join("+"))
    };
    let (x, y) = rt.find("restore-paste-last").unwrap();
    rt.pointer_move(x, y);
    settle(&mut rt);
    assert_eq!(
        rt.help_tooltip().map(|(text, _)| text),
        Some(expected.as_str())
    );
    let escape = HotkeyBinding::cancel_default();

    // Cancel currently owns the paste shortcut. Release it before resetting Paste.
    tap(&mut rt, "restore-cancel-shortcut");
    assert_eq!(rt.state.settings.cancel_hotkey, escape);
    tap(&mut rt, "restore-paste-last");
    assert_eq!(rt.state.settings.paste_last_hotkey, Some(paste));
    assert!(rt.find("restore-paste-last").is_none());
    assert_eq!(rect(&rt, "paste-last"), off);
    tap(&mut rt, "paste-last-hotkey");
    assert_eq!(rect(&rt, "paste-last"), off);
    tap(&mut rt, "erase");
    assert_eq!(rt.state.settings.paste_last_hotkey, None);
    assert_eq!(rect(&rt, "paste-last"), off);
}

#[test]
fn rows_keep_the_figma_rhythm_and_dividers_stop_on_the_text_rail() {
    let mut rt = runtime("mac-settings-rows", TALL);
    assert_eq!(
        rt.state.settings.labs.new_settings_window_icons,
        crate::app_settings::SettingsRowsIcons::None,
        "rows start without icons"
    );
    assert!(rt.find("microphone-mode/copy/label").is_some());
    assert!(rt.find("microphone-mode/lead/icon").is_none());
    rt.update(|ui, _| {
        ui.settings.labs.new_settings_window_icons = crate::app_settings::SettingsRowsIcons::All;
    });
    settle(&mut rt);
    for row in ["microphone-mode", "transcription-language", "dock-icon"] {
        let [_, top, _, height] = rect(&rt, row);
        let label = rect(&rt, &format!("{row}/lead/copy/label"));
        let icon = rect(&rt, &format!("{row}/lead/icon"));
        assert!(
            (label[1] - top - 20.0).abs() < 0.5,
            "{row}: copy 20 pt down"
        );
        let line = label[1] + label[3] / 2.0;
        let mark = icon[1] + icon[3] / 2.0;
        assert!(
            (line - mark).abs() < 1.5,
            "{row}: icon level with the title"
        );
        assert!(height >= 56.0, "{row}: {height}");
    }
    for group in GROUPS {
        let card = rect(&rt, &format!("{group}/card"));
        // A folding slot that holds nothing skips its divider, so take the
        // group's first one.
        let line = rt
            .elements()
            .into_iter()
            .find(|e| e.path.contains(&format!("/{group}/card/sep")))
            .unwrap_or_else(|| panic!("{group} has a divider"))
            .rect;
        assert_eq!(line[0] - card[0], 20.0, "{group}");
        assert_eq!(card[0] + card[2] - line[0] - line[2], 20.0, "{group}");
    }
}

#[test]
fn search_finds_general_rows_by_the_labs_names_and_groups() {
    for (query, path, row) in [
        (
            "Keep the mic ready",
            "General › Microphone",
            "microphone-mode",
        ),
        ("Dictation sounds", "General › While dictating", "sound-set"),
        (
            "Use Hex from your coding agent",
            "General › Agents",
            "agent-step-install",
        ),
    ] {
        let mut rt = runtime("mac-settings-rows", PANE);
        let initial = rt.state.settings.clone();
        // The ⌘K palette: the lab's sidebar field leaves it in place.
        press(&mut rt, Key::Command('k'));
        settle(&mut rt);
        press(&mut rt, Key::Text(query.into()));
        settle(&mut rt);
        // The palette groups results under their pane and puts the section
        // beside the title; the row's name reads the whole path.
        let name = format!("{query}, {path}");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.label.as_deref() == Some(name.as_str())),
            "{query}: {path}"
        );
        press(&mut rt, Key::Enter);
        settle(&mut rt);
        assert!(focused(&rt).contains(row), "{query}: {}", focused(&rt));
        assert!(initial == rt.state.settings);
    }
}

#[test]
fn agent_setup_installs_in_one_press_while_something_is_missing() {
    let rt = runtime("mac-settings-rows", TALL);
    let row = rect(&rt, "agent-step-install");
    for control in ["agent-install", "agent-manage"] {
        let [x, y, w, h] = rect(&rt, control);
        assert!(
            x >= row[0] && y >= row[1] && x + w <= row[0] + row[2] && y + h <= row[1] + row[3],
            "{control} sits in the install step"
        );
    }
    assert!(rt.find("agent-setup-open").is_none());
}

#[test]
fn the_agent_setup_sits_high_until_a_copied_prompt_folds_it_to_the_end() {
    let mut rt = runtime("mac-settings-rows-agents-installed", TALL);
    let top = |rt: &Runtime<Ui>, group: &str| rect(rt, &format!("{group}/card"))[1];
    assert!(
        top(&rt, "agent-card") < top(&rt, "microphone"),
        "after Shortcut"
    );
    assert!(rt.find("agent-ready").is_none());
    tap(&mut rt, "agent-copy-first");
    assert!(rt.state.settings.labs.new_settings_window_agents_done);
    assert!(rt.find("agent-step-ask").is_none(), "the steps fold away");
    assert!(
        top(&rt, "agent-card") > top(&rt, "app"),
        "and the group moves last"
    );
    assert!(rt.find("agent-ready").is_some());
}

#[test]
fn a_pill_picks_the_prompt_the_finished_setup_copies() {
    let mut rt = runtime("mac-settings-rows-agents-done", TALL);
    let prompt = |rt: &Runtime<Ui>| element(rt, "bubble/prompt").text.unwrap_or_default();
    assert_eq!(
        prompt(&rt),
        "Find misheard words and add them to Vocabulary"
    );
    tap(&mut rt, "agent-prompt-meeting-pill");
    assert_eq!(prompt(&rt), "Summarize my last meeting");
    let pills = element(&rt, "agent-prompts/pills");
    assert_eq!(pills.role, "radiogroup");
}

#[test]
fn labs_bars_and_footer_span_the_panel_width() {
    let default_w = (980.0, 2400.0);
    let wide = (1100.0, 2400.0);
    let mut refined = runtime("mac-labs-refined", default_w);
    refined.update(|ui, _| ui.settings.labs.new_settings_window = true);
    settle(&mut refined);
    let base_card_w = rect(&refined, "new/featured")[2];
    refined.set_viewport(wide, 2.0);
    settle(&mut refined);
    let panel = rect(&refined, "panel");
    let title = rect(&refined, "pane-title");
    let rail = rect(&refined, "labs-rail");
    let heading = rect(&refined, "new-heading");
    let card = rect(&refined, "new/featured");
    let search = rect(&refined, "labs-search");
    let footer = rect(&refined, "content/footer");
    assert!((card[2] - base_card_w - 120.0).abs() < 0.5);
    assert!((card[0] - panel[0] - 20.5).abs() <= 0.5);
    assert_eq!(title[0], card[0]);
    assert_eq!(rail[0], card[0]);
    assert_eq!(heading[0], card[0]);
    assert_eq!(footer[0], card[0]);
    assert_eq!(rail[0] + rail[2], card[0] + card[2]);
    assert_eq!(search[0] + search[2], card[0] + card[2]);
    assert_eq!(footer[0] + footer[2], card[0] + card[2]);

    let mut plain = runtime("mac-labs", wide);
    plain.update(|ui, _| ui.settings.labs.new_settings_window = true);
    settle(&mut plain);
    let p_title = rect(&plain, "pane-title");
    let p_card = rect(&plain, "new/featured");
    let p_chip_label = rect(&plain, "chip-all/label");
    let p_heading = rect(&plain, "new-heading");
    let p_footer = rect(&plain, "content/footer");
    assert_eq!(p_title[0], p_card[0]);
    assert_eq!(p_heading[0], p_card[0]);
    assert_eq!(p_chip_label[0], p_card[0]);
    assert_eq!(p_footer[0], p_card[0]);
    assert_eq!(p_footer[0] + p_footer[2], p_card[0] + p_card[2]);
}

#[cfg(any(hex_live_knobs, target_os = "linux", target_os = "macos"))]
fn knobs_chord(rt: &mut Runtime<Ui>) {
    rt.key(KeyEvent {
        key: Key::Command('k'),
        mods: Mods {
            ctrl: true,
            alt: true,
            logo: cfg!(target_os = "macos"),
            shift: !cfg!(target_os = "macos"),
            ..Mods::default()
        },
    });
    settle(rt);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn stable_ignores_knobs_chord() {
    let _stable = crate::dev_build::pretend_stable();
    let mut rt = runtime("mac-settings", PANE);
    knobs_chord(&mut rt);
    assert!(rt.find("knobs-layer").is_none());
    assert!(!rt.state.find.open);
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_edit_copy_reset_undo_and_pick() {
    for scene in ["mac-settings", "mac-settings-rows"] {
        let mut rt = runtime(scene, PANE);
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        let initial = rt.state.settings.clone();
        let width = rect(&rt, "sidebar")[2];
        assert!(rt.find("knobs-panel").is_none());
        knobs_chord(&mut rt);
        assert!(rt.find("knobs-panel").is_some());
        assert_eq!(rect(&rt, "sidebar")[2], width);
        tap(&mut rt, "knobs-knob-0");
        let edited = rect(&rt, "sidebar")[2];
        assert!(edited > width);
        tap(&mut rt, "knobs-copy");
        assert!(
            clipboard
                .text()
                .unwrap()
                .contains(&format!("Sidebar width = {edited}"))
        );
        tap(&mut rt, "knobs-reset");
        assert_eq!(rect(&rt, "sidebar")[2], width);
        tap(&mut rt, "knobs-undo");
        assert_eq!(rect(&rt, "sidebar")[2], edited);
        tap(&mut rt, "knobs-repick");
        let search = if scene == "mac-settings" {
            "find-settings"
        } else {
            "sidebar-search"
        };
        let (x, y) = rt.find(search).unwrap();
        rt.pointer_move(x, y);
        settle(&mut rt);
        tap(&mut rt, search);
        assert_eq!(rt.state.knobs.group.as_deref(), Some("Search"));
        tap(&mut rt, "knobs-knob-0");
        assert_eq!(rect(&rt, search)[3], 38.0);
        press(&mut rt, Key::Escape);
        settle(&mut rt);
        assert!(rt.find("knobs-panel").is_none());
        assert_eq!(rect(&rt, "sidebar")[2], edited);
        assert!(initial == rt.state.settings);
        assert_eq!(rect(&runtime(scene, PANE), "sidebar")[2], width);
    }
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_pick_repeated_controls_without_selecting_the_window() {
    for size in [PANE, (PANE.0 + rune_knobs::SIDE_W, PANE.1)] {
        let mut rt = runtime("mac-settings-rows", size);
        knobs_chord(&mut rt);
        for (key, group) in [
            ("shortcut-mode", "Settings rows"),
            ("microphone/header", "Section headings"),
        ] {
            tap(&mut rt, "knobs-repick");
            let [x, y, w, h] = rect(&rt, key);
            let (x, y) = (x + w / 2.0, y + h / 2.0);
            rt.pointer_move(x, y);
            settle(&mut rt);
            assert_eq!(rect(&rt, "settings-outline"), rect(&rt, key));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(&mut rt);
            assert_eq!(rt.state.knobs.group.as_deref(), Some(group));
        }
        tap(&mut rt, "knobs-repick");
        let (hx, hy) = (PANE.0 - 3.0, 3.0);
        rt.pointer_move(hx, hy);
        settle(&mut rt);
        assert!(rt.find("settings-outline").is_none());
        assert!(rt.find("knobs-outline").is_none());
        rt.pointer_down(hx, hy);
        rt.pointer_up(hx, hy);
        settle(&mut rt);
        assert!(rt.state.knobs.picking);
        assert_eq!(rt.state.knobs.group.as_deref(), Some("Section headings"));
        let [x, y, _, h] = rect(&rt, "shortcut-mode");
        rt.pointer_move(x + 4.0, y + h / 2.0);
        settle(&mut rt);
        assert_eq!(rect(&rt, "settings-outline"), rect(&rt, "shortcut/card"));
        rt.pointer_down(x + 4.0, y + h / 2.0);
        rt.pointer_up(x + 4.0, y + h / 2.0);
        settle(&mut rt);
        assert_eq!(rt.state.knobs.group.as_deref(), Some("Groups"));
    }
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_group_menu_changes_real_layout() {
    let mut rt = runtime("mac-settings-rows", PANE);
    rt.update(|ui, _| {
        ui.settings.labs.new_settings_window_icons = crate::app_settings::SettingsRowsIcons::All;
    });
    settle(&mut rt);
    knobs_chord(&mut rt);
    for (group, element, axis) in [
        (1, "dictation-shortcut/lead/icon", 0),
        (2, "shortcut/header", 0),
        (3, "agent-card", 1),
        (5, "panel", 1),
    ] {
        let original = rect(&rt, element)[axis];
        tap(&mut rt, "knobs-group");
        tap(&mut rt, &format!("knobs-group-hit-{group}"));
        let (x, y) = rt.find("knobs-knob-0").unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_move(x + 80.0, y);
        settle(&mut rt);
        assert!(rect(&rt, element)[axis] > original, "{element} during drag");
        rt.pointer_up(x + 80.0, y);
        settle(&mut rt);
        tap(&mut rt, "knobs-reset");
        assert_eq!(rect(&rt, element)[axis], original, "{element} after reset");
    }
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_dock_beside_the_window_and_keep_edits_on_resize() {
    let wide = (PANE.0 + rune_knobs::SIDE_W, PANE.1);
    let mut rt = runtime("mac-settings", wide);
    assert_eq!(rect(&rt, "window")[2], wide.0);
    knobs_chord(&mut rt);
    assert_eq!(rect(&rt, "window")[2], PANE.0);
    assert_eq!(rect(&rt, "knobs-panel")[0], PANE.0);
    tap(&mut rt, "knobs-sec-0/head");
    tap(&mut rt, "knobs-knob-0");
    let width = rect(&rt, "sidebar")[2];
    assert!(width > METRICS.sidebar_w);
    rt.set_viewport(PANE, 2.0);
    settle(&mut rt);
    assert!(rt.find("knobs-layer").is_some());
    assert_eq!(rect(&rt, "sidebar")[2], width);
    rt.set_viewport(wide, 2.0);
    settle(&mut rt);
    assert_eq!(rect(&rt, "sidebar")[2], width);
    knobs_chord(&mut rt);
    assert_eq!(rect(&rt, "window")[2], wide.0);
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_can_tune_the_open_search_palette() {
    let mut rt = runtime("mac-settings-search", PANE);
    knobs_chord(&mut rt);
    assert!(rt.state.find.open);
    tap(&mut rt, "knobs-group");
    tap(&mut rt, "knobs-group-hit-4");
    tap(&mut rt, "knobs-knob-4");
    assert!(rt.state.find.open);
    assert_eq!(rect(&rt, "find-field")[3], 36.0);
}

#[cfg(hex_live_knobs)]
fn pick_at(rt: &mut Runtime<Ui>, x: f32, y: f32, group: &str) -> [f32; 4] {
    tap(rt, "knobs-repick");
    rt.pointer_move(x, y);
    settle(rt);
    let outline = rect(rt, "settings-outline");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
    assert_eq!(rt.state.knobs.group.as_deref(), Some(group), "at {x}, {y}");
    assert!(!rt.state.knobs.picking);
    outline
}

#[cfg(hex_live_knobs)]
fn pick_part(rt: &mut Runtime<Ui>, key: &str, group: &str) {
    let [x, y, w, h] = rect(rt, key);
    pick_at(rt, x + w / 2.0, y + h / 2.0, group);
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_pick_title_gap_above_tagged_meetings_search() {
    let mut rt = runtime("meetings-tags", PANE);
    knobs_chord(&mut rt);
    let [x, y, _, _] = rect(&rt, "meetings-search-row/meetings-search");
    let [_, top, _, height] = rect(&rt, "pane-title");
    let band = pick_at(&mut rt, x + 4.0, y - 4.0, "Groups");
    assert_eq!(band[1], top + height);
    assert_eq!(band[1] + band[3], y);
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_meetings_heading_segments_gaps_and_view() {
    for v2 in [false, true] {
        let mut rt = runtime("meetings-settings", PANE);
        rt.update(|ui, _| ui.settings.labs.new_settings_window = v2);
        settle(&mut rt);
        let initial = rt.state.settings.clone();
        knobs_chord(&mut rt);
        pick_part(&mut rt, "pane-title", "View heading");
        let height = rect(&rt, "pane-header")[3];
        tap(&mut rt, "knobs-knob-0");
        assert_ne!(rect(&rt, "pane-header")[3], height);
        pick_part(&mut rt, "meetings-view", "Segmented controls");
        tap(&mut rt, "knobs-knob-0");
        assert_eq!(rect(&rt, "meetings-view")[3], 32.0);
        let [x, y, w, h] = rect(&rt, "call-start/card");
        let next = rect(&rt, "recording/header")[1];
        let band = pick_at(&mut rt, x + w / 2.0, y + h + 3.0, "Groups");
        assert_eq!(band, [x, y + h, w, next - y - h]);
        tap(&mut rt, "knobs-knob-0");
        assert_ne!(rect(&rt, "recording/header")[1], next);
        tap(&mut rt, "knobs-reset");
        assert_eq!(rect(&rt, "recording/header")[1], next);
        pick_at(&mut rt, x - 4.0, y + h / 2.0, "View container");
        let slider = rect(&rt, "knobs-knob-0");
        let (sx, sy) = (slider[0] + slider[2] - 4.0, slider[1] + slider[3] / 2.0);
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        settle(&mut rt);
        assert_ne!(rect(&rt, "call-start/card")[0], x);
        assert!(initial == rt.state.settings);
    }
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_voice_filter_targets_and_layout() {
    let mut rt = runtime("mac-voice-filter", (1040.0, 1100.0));
    tap(&mut rt, "advanced-toggle");
    let initial = rt.state.settings.clone();
    let mode = rt.state.platform.tuning.mode;
    knobs_chord(&mut rt);
    for (key, group) in [
        ("pane-title", "View heading"),
        ("hex-mic-driver", "Settings rows"),
        ("effect/header", "Section headings"),
        ("advanced-toggle", "Section headings"),
        ("fun-demo-record", "Buttons"),
        ("fun-waveform", "Voice preview"),
        ("fun-mode", "Voice effects"),
    ] {
        pick_part(&mut rt, key, group);
    }
    let tile = rect(&rt, "muffled/apply");
    tap(&mut rt, "knobs-knob-2");
    assert_ne!(rect(&rt, "muffled/apply")[3], tile[3]);
    pick_part(&mut rt, "fun-demo-source", "Segmented controls");
    tap(&mut rt, "knobs-knob-0");
    assert_eq!(rect(&rt, "fun-demo-source")[3], 32.0);
    pick_part(&mut rt, "fun-slider-wall", "Voice adjustments");
    tap(&mut rt, "knobs-knob-3");
    assert_ne!(rect(&rt, "fun-slider-wall")[2], fun::SLIDER_WIDTH);
    assert_eq!(rt.state.platform.tuning.mode, mode);
    assert!(initial == rt.state.settings);
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_unedited_agent_heading_keeps_its_own_gap() {
    // The original section keeps 8 pt under the new theme. The separate
    // rows-v2 tutorial uses the ordinary 16 pt section gap.
    let mut ui = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
    ui.settings.labs.new_settings_window = true;
    let mut rt = offscreen::runtime(
        ui,
        |ui, _| {
            let p = controls::settings_paint(Paint::window(false, 2.0), ui);
            assert!(p.rows_v2);
            agent_card::section(ui, knobs::paint(p, ui))
        },
        PANE,
        Env::new(false, 2.0),
        TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    let gap = |rt: &Runtime<Ui>| {
        let [_, y, _, h] = rect(rt, "header-row");
        rect(rt, "card")[1] - y - h
    };
    settle(&mut rt);
    assert_eq!(gap(&rt), 8.0);
    for (name, value, expected) in [
        ("Sidebar width", 240.0, 8.0),
        ("Heading to group gap", 16.0, 16.0),
    ] {
        rt.update(|ui, _| {
            ui.knobs.values.insert(name.into(), value);
        });
        settle(&mut rt);
        assert_eq!(gap(&rt), expected);
    }
    rt.update(|ui, _| {
        ui.knobs.values.remove("Heading to group gap");
    });
    settle(&mut rt);
    assert_eq!(gap(&rt), 8.0);
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_shared_controls_pick_edit_and_reset() {
    for (scene, target, group, measured, axis) in [
        (
            "meetings",
            "meeting-preview-notes/leading/leading-icon",
            "List rows",
            "meeting-preview-notes",
            3,
        ),
        #[cfg(all(target_os = "macos", hex_capture))]
        (
            "mac-history",
            "history-entry2",
            "List rows",
            "history-entry2",
            3,
        ),
        (
            "meetings",
            "detail-title",
            "Reading panes",
            "list-column",
            2,
        ),
        #[cfg(all(target_os = "macos", hex_capture))]
        (
            "mac-history",
            "search-row",
            "Reading panes",
            "list-column",
            2,
        ),
        (
            "history-empty",
            "history-empty/badge",
            "Empty states",
            "history-empty/badge",
            2,
        ),
        (
            "meetings-empty",
            "meetings-empty/badge",
            "Empty states",
            "meetings-empty/badge",
            2,
        ),
        (
            "meetings-empty",
            "start-meeting",
            "Buttons",
            "start-meeting",
            3,
        ),
        (
            "mac-voice-filter",
            "hex-mic-driver/controls/uninstall",
            "Buttons",
            "hex-mic-driver/controls/uninstall",
            3,
        ),
        (
            "mac-voice-filter",
            "hex-mic-driver/copy/description",
            "Descriptions",
            "hex-mic-driver/copy/description",
            1,
        ),
    ] {
        let mut rt = runtime(scene, (1120.0, 840.0));
        let settings = rt.state.settings.clone();
        knobs_chord(&mut rt);
        let original = rect(&rt, measured);
        pick_part(&mut rt, target, group);
        tap(&mut rt, "knobs-knob-0");
        assert_ne!(
            rect(&rt, measured)[axis],
            original[axis],
            "{scene}: {target}"
        );
        tap(&mut rt, "knobs-reset");
        assert_eq!(rect(&rt, measured), original, "{scene}: {target}");
        assert!(settings == rt.state.settings);
    }
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_pick_heading_gap_edit_and_reset() {
    for (scene, v2, group, heading) in [
        ("mac-settings", false, "audio", "header"),
        ("mac-settings", false, "agent-card", "header-row"),
        ("mac-settings-rows-knobs", true, "shortcut", "header"),
        ("mac-settings-rows-knobs", true, "agent-card", "header"),
        ("meetings-settings", false, "call-start", "header"),
        ("meetings-settings", true, "call-start", "header"),
        ("mac-voice-filter", false, "effect", "header"),
        ("mac-voice-filter", true, "effect", "header"),
    ] {
        let mut rt = runtime(scene, (1100.0, 880.0));
        rt.update(|ui, _| ui.settings.labs.new_settings_window = v2);
        settle(&mut rt);
        let settings = rt.state.settings.clone();
        knobs_chord(&mut rt);
        let key = format!("{group}/card");
        let [x, y, w, _] = rect(&rt, &key);
        let [_, top, _, h] = rect(&rt, &format!("{group}/{heading}"));
        let gap = if v2 { 16.0 } else { 8.0 };
        assert_eq!(y - top - h, gap, "{scene} {group}");
        // Near the edge, away from the heading's text and any accessories.
        let band = pick_at(&mut rt, x + 2.0, y - 2.0, "Groups");
        assert_eq!(band, [x, y - gap, w, gap], "{scene} {group}");
        let (sx, sy) = rt.find("knobs-knob-1").unwrap();
        rt.pointer_down(sx, sy);
        rt.pointer_move(sx + 80.0, sy);
        rt.pointer_up(sx + 80.0, sy);
        settle(&mut rt);
        assert!(rect(&rt, &key)[1] > y, "{scene} {group}");
        assert!(rt.state.knobs.values.contains_key("Heading to group gap"));
        assert!(!rt.state.knobs.values.contains_key("Gap between groups"));
        tap(&mut rt, "knobs-reset");
        assert_eq!(rect(&rt, &key)[1], y, "{scene} {group}");
        assert!(settings == rt.state.settings);
    }
}

#[cfg(hex_live_knobs)]
#[test]
fn live_knobs_pick_view_title_gap_edit_and_reset() {
    for (scene, v2, first, next) in [
        ("mac-settings", false, "basics", "agent-card/header-row"),
        (
            "mac-settings-rows-knobs",
            true,
            "shortcut/header",
            "agent-card/header",
        ),
        ("meetings-settings", false, "meetings", "call-start/header"),
        ("meetings-settings", true, "meetings", "call-start/header"),
        (
            "mac-voice-filter",
            false,
            "fun-hex-microphone",
            "effect/header",
        ),
        (
            "mac-voice-filter",
            true,
            "fun-hex-microphone",
            "effect/header",
        ),
    ] {
        let mut rt = runtime(scene, (1100.0, 880.0));
        rt.update(|ui, _| ui.settings.labs.new_settings_window = v2);
        settle(&mut rt);
        knobs_chord(&mut rt);
        let title = rect(&rt, "pane-title");
        let bottom = title[1] + title[3];
        let [x, y, w, h] = rect(&rt, first);
        let following = rect(&rt, next)[1] - y;
        let settings = rt.state.settings.clone();
        for py in [bottom + 2.0, y - 2.0] {
            let band = pick_at(&mut rt, x + 4.0, py, "Groups");
            assert_eq!(band, [x, bottom, w, y - bottom], "{scene} {v2}");
        }
        tap(&mut rt, "knobs-knob-2");
        let moved = rect(&rt, first)[1];
        assert_ne!(moved - bottom, y - bottom, "{scene} {v2}");
        assert_eq!(rect(&rt, first), [x, moved, w, h]);
        assert_eq!(rect(&rt, next)[1] - moved, following);
        assert_eq!(rect(&rt, "pane-title"), title);
        assert!(rt.state.knobs.values.contains_key("Gap below view title"));
        tap(&mut rt, "knobs-reset");
        assert_eq!(rect(&rt, first), [x, y, w, h]);
        assert!(settings == rt.state.settings);
    }
}

#[cfg(all(hex_live_knobs, target_os = "macos", hex_capture))]
#[test]
fn live_knobs_preview_title_gap_drag_in_groups_and_filtered_results() {
    for (pane, tab, first, next) in [
        (
            "output",
            "",
            "output-content/agent-card",
            "clean-up-output/header",
        ),
        ("meetings", "", "meetings-search", "detail-title"),
        (
            "meetings",
            "meetings-view/segment1",
            "content/meetings",
            "call-start/header",
        ),
        ("capture", "", "shortcuts/header", "shortcuts/card"),
        ("voice-filter", "", "fun-hex-microphone", "effect/header"),
        ("whats-new", "", "header", "card"),
        ("labs", "", "chip-all", "scroll"),
        ("labs", "labs-tab/segment1", "chip-all", "scroll"),
    ] {
        let mut rt = runtime("mac-settings-rows-knobs", (1320.0, 760.0));
        assert!(rt.state.settings.labs.new_settings_window);
        tap(&mut rt, &format!("nav-{pane}"));
        if !tab.is_empty() {
            tap(&mut rt, tab);
        }
        knobs_chord(&mut rt);
        let title = rect(&rt, "pane-title");
        let [_, top, _, height] = rect(&rt, "pane-header");
        let [x, y, _, _] = rect(&rt, first);
        let delta = rect(&rt, next)[1] - y;
        assert_eq!(y, top + height + 10.0, "{pane} {tab}");
        let band = pick_at(&mut rt, x.max(title[0]) + 4.0, y - 4.0, "Groups");
        assert_eq!(band[1] + band[3], y, "{pane} {tab}");
        let settings = rt.state.settings.clone();
        for filtered in [false, true] {
            if filtered {
                tap(&mut rt, "knobs-filter");
                press(&mut rt, Key::Text("Gap below view title".into()));
                settle(&mut rt);
            }
            for (change, expected) in [(-24.0, 0.0), (36.0, 36.0)] {
                let [left, row, width, h] = rect(&rt, "knobs-sec-3/body/knobs-card/knobs-knob-2");
                let sx = left + width * 0.5;
                let sy = row + h * 0.5;
                let end = sx + width * change / 48.0;
                rt.pointer_down(sx, sy);
                rt.pointer_move(end, sy);
                rt.pointer_up(end, sy);
                settle(&mut rt);
                let moved = rect(&rt, first)[1];
                assert_eq!(
                    moved - top - height,
                    expected,
                    "{pane} {tab} filtered={filtered}"
                );
                assert_eq!(rect(&rt, next)[1] - moved, delta, "{pane} {tab}");
                assert_eq!(rect(&rt, "pane-title"), title);
            }
            tap(&mut rt, "knobs-reset");
            assert_eq!(rect(&rt, first)[1], y);
            assert!(settings == rt.state.settings);
        }
    }
}
