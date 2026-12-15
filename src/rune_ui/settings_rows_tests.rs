//! Labs › New settings window: General's groups, the Figma rows-v2 spacing,
//! settings search by the lab's names, and the one-press agent install.
//! Runs on every OS, unlike `tests`, so the lab's layout is checked where
//! it's built.

use rune::text::TextSystem;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;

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
        assert!((gap - 12.0).abs() < 0.5, "{group}: {gap} under the heading");
        if let Some(previous) = above {
            let between = heading.rect[1] - previous[1] - previous[3];
            assert!((between - 28.0).abs() < 0.5, "{group}: {between} above");
        }
        above = Some(card);
    }
}

#[test]
fn rows_keep_the_figma_rhythm_and_dividers_stop_on_the_text_rail() {
    let rt = runtime("mac-settings-rows", TALL);
    for row in ["microphone-mode", "transcription-language", "dock-icon"] {
        let [_, top, _, height] = rect(&rt, row);
        let label = rect(&rt, &format!("{row}/lead/copy/label"));
        let icon = rect(&rt, &format!("{row}/lead/icon"));
        assert!(
            (label[1] - top - 14.0).abs() < 0.5,
            "{row}: copy 14 pt down"
        );
        let line = label[1] + label[3] / 2.0;
        let mark = icon[1] + icon[3] / 2.0;
        assert!(
            (line - mark).abs() < 1.5,
            "{row}: icon level with the title"
        );
        assert!(height >= 44.0, "{row}: {height}");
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
        assert_eq!(line[0] - card[0], METRICS.row_px, "{group}");
        assert_eq!(
            card[0] + card[2] - line[0] - line[2],
            METRICS.row_px,
            "{group}"
        );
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
