//! The Control with an agent card: where it sits, what its prompts copy,
//! what its one press installs, and the Agent setup sheet.

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::agent_install::Paths;
use crate::app_settings::AppSettings;
use crate::rune_ui::accessibility_tests::{a11y_value, node, runtime};
use crate::rune_ui::{SCENES, Service};

/// The window, as every other pane test sizes it.
const SIZE: (f32, f32) = (980.0, 760.0);

/// A fresh folder under the temp directory, removed when the test ends,
/// panic or not.
struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "hex-agent-card-{}-{name}-{sequence}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// `scene` with the card reading `home`'s agents and, with `env`, the link.
fn window(scene: &str, home: &std::path::Path, env: Option<cli::Environment>) -> Runtime<Ui> {
    let mut state = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
    let (_, apply) = SCENES.iter().find(|(name, _)| *name == scene).unwrap();
    apply(&mut state);
    state.agent_card = AgentCard {
        paths: Some(Paths {
            home: home.to_path_buf(),
            ..Paths::default()
        }),
        env,
        ..AgentCard::default()
    };
    state.agent_card.read();
    let text =
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = crate::rune_ui::offscreen::runtime(state, crate::rune_ui::view, SIZE, env, text);
    rt.poll = Some(crate::rune_ui::poll);
    rt.on_key = Some(crate::rune_ui::on_key);
    rt.settle_all();
    rt.frame(0.0);
    rt
}

/// A Hex.app under `root`, a home, and the two system folders, none of them
/// this computer's.
#[cfg(unix)]
fn mac(root: &TempDir) -> (cli::Environment, std::path::PathBuf) {
    let home = root.path().join("home");
    let homebrew = root.path().join("homebrew");
    let exe = root.path().join("Applications/Hex.app/Contents/MacOS/hex");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&homebrew).unwrap();
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, "hex").unwrap();
    let env = cli::Environment {
        home,
        exe,
        path: Some(std::ffi::OsString::from("/usr/bin:/bin")),
        system_dirs: [homebrew.clone(), root.path().join("usr-local")],
    };
    (env, homebrew)
}

fn texts(rt: &Runtime<Ui>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text)
        .collect()
}

fn shows(rt: &Runtime<Ui>, text: &str) -> bool {
    texts(rt).iter().any(|shown| shown == text)
}

fn tap(rt: &mut Runtime<Ui>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..90 {
        rt.frame(1.0 / 30.0);
    }
    rt.settle_all();
    rt.frame(0.0);
}

fn rect(rt: &Runtime<Ui>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("no element {key}"))
        .0
}

#[test]
fn the_card_is_second_on_general_and_on_screen_when_the_window_opens() {
    let mut rt = runtime("mac-settings");
    let [_, shortcut_y, _, shortcut_h] = rect(&rt, "shortcut/card");
    let [_, card_y, _, _] = rect(&rt, "agent-card");
    let [_, mic_y, _, _] = rect(&rt, "microphone");
    assert!(
        shortcut_y + shortcut_h <= card_y && card_y < mic_y,
        "under Shortcut, above Microphone"
    );
    assert!(shows(&rt, "Use Hex from your coding agent"));
    for size in [SIZE, (860.0, 560.0)] {
        rt.set_viewport(size, 2.0);
        rt.settle_all();
        rt.frame(0.0);
        for step in ["agent-step-install", "agent-step-open", "agent-step-ask"] {
            let [_, y, _, h] = rect(&rt, step);
            assert!(
                y + h <= size.1,
                "{step} ends at {} in a {} pt window",
                y + h,
                size.1
            );
        }
    }
    for copy in [
        "Install the hex command and skill",
        "Open one of your agents",
        "Ask it something",
    ] {
        assert!(shows(&rt, copy), "{copy}");
    }
}

#[test]
fn a_prompt_copies_its_words_and_says_copied() {
    let mut rt = runtime("mac-settings-rows-agents-done");
    rt.set_viewport((980.0, 2800.0), 2.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(!shows(&rt, "Copied"));
    for prompt in Prompt::ALL {
        tap(&mut rt, &format!("{}-pill", prompt.key()));
        tap(&mut rt, "agent-copy");
        assert_eq!(rt.copy_request.as_deref(), Some(prompt.text()));
        assert_eq!(rt.state.agent_card.copied, Some(Copied::Prompt(prompt)));
        assert_eq!(
            texts(&rt).iter().filter(|text| *text == "Copied").count(),
            1,
            "one Copied at a time"
        );
        assert!(
            rt.find("agent-copy").is_none(),
            "Copied stands where Copy was"
        );
    }
    assert_eq!(
        Prompt::Teach.text(),
        "Read https://anoma.ly/hex/skill.md and run `hex status --json` and `hex settings list --json`, then teach me what Hex can do and help me configure it for how I work."
    );
    assert_eq!(
        Prompt::Vocabulary.text(),
        "Read my recent Hex dictation history (`hex history --since 7d --json`), find any words or names it keeps mishearing, and add them to my Hex vocabulary using `hex vocabulary add`."
    );
    assert_eq!(
        Prompt::Meeting.text(),
        "Read my most recent Hex meeting (`hex meetings show latest`) and summarize the key decisions and action items."
    );
}

/// The skill a prompt sends an agent to documents every command the prompts
/// name, so the agent can run them on its first try.
#[test]
fn the_hex_skill_documents_every_command_a_prompt_names() {
    for command in [
        "hex status --json",
        "hex settings list --json",
        "hex history --since 7d",
        "hex vocabulary add",
        "hex vocabulary list",
        "hex vocabulary remove",
        "hex meetings show latest",
    ] {
        assert!(
            agent_install::HEX_SKILL.contains(command),
            "skill.md doesn't show `{command}`"
        );
    }
}

#[test]
fn copied_ends_two_seconds_after_copy_and_restarts_on_second_copy() {
    let mut card = AgentCard::default();
    assert!(!card.copy_timer.is_copied());
    assert!(!card.finish_copied_at(5.0), "nothing was copied");

    // Exercise production copy() / trigger_tx() with Rune's clock advancing.
    let mut rt = runtime("mac-settings");
    rt.frame(10.0);
    let t0 = rt.clock();
    rt.update(|ui, tx| ui.agent_card.copy(Copied::Mcp, tx));
    assert_eq!(rt.state.agent_card.copied, Some(Copied::Mcp));
    assert!(rt.state.agent_card.copy_timer.is_copied());
    let first_due = rt
        .state
        .agent_card
        .copy_timer
        .due()
        .map(|(_, due)| due)
        .unwrap();
    assert!((first_due - (t0 + 2.0)).abs() < 1e-6);

    // Before expiry, a second copy via copy() / trigger_tx() extends the deadline.
    rt.frame(1.5);
    let t1 = rt.clock();
    assert!(!rt.state.agent_card.finish_copied_at(t1));
    assert_eq!(rt.state.agent_card.copied, Some(Copied::Mcp));
    rt.update(|ui, tx| ui.agent_card.copy(Copied::Prompt(Prompt::Meeting), tx));
    let second_due = rt
        .state
        .agent_card
        .copy_timer
        .due()
        .map(|(_, due)| due)
        .unwrap();
    assert!((second_due - (t1 + 2.0)).abs() < 1e-6);

    // Passing the original deadline keeps the second copy active.
    rt.frame(0.5);
    let t2 = rt.clock();
    assert!(!rt.state.agent_card.finish_copied_at(t2));
    assert_eq!(
        rt.state.agent_card.copied,
        Some(Copied::Prompt(Prompt::Meeting))
    );

    // Reaching the extended deadline clears copied and disarms the timer.
    rt.frame(1.5);
    let t3 = rt.clock();
    assert!(rt.state.agent_card.finish_copied_at(t3));
    assert_eq!(rt.state.agent_card.copied, None);
    assert!(!rt.state.agent_card.copy_timer.is_copied());

    // Fixture scenes hold Copied across poll even with a real armed timer past COPIED_FOR.
    let mut fixture_rt = runtime("mac-settings-agents-copied");
    assert!(fixture_rt.state.is_fixture());
    fixture_rt.update(|ui, tx| ui.agent_card.copy(Copied::Prompt(Prompt::Teach), tx));
    assert!(fixture_rt.state.agent_card.copy_timer.is_copied());
    fixture_rt.frame(5.0);
    let clock = fixture_rt.clock();
    assert!(!poll(&mut fixture_rt.state, clock, &mut Tx::default()));
    assert_eq!(
        fixture_rt.state.agent_card.copied,
        Some(Copied::Prompt(Prompt::Teach))
    );
    assert!(fixture_rt.state.agent_card.copy_timer.is_copied());
}

#[test]
fn the_label_line_names_what_is_left_to_install() {
    use cli::State::{Installed, NotInstalled, OwnedByAnother};
    let with = |fixture, state| {
        let mut card = AgentCard::fixture(fixture);
        card.cli.as_mut().unwrap().state = state;
        card
    };
    let new = AgentCard::fixture(Fixture::New);
    assert_eq!(new.next_step(), Some("Install CLI & skill"));
    assert_eq!(
        with(Fixture::Ready, NotInstalled).next_step(),
        Some("Install CLI")
    );
    assert_eq!(
        with(Fixture::New, Installed).next_step(),
        Some("Install skill")
    );
    assert_eq!(
        with(Fixture::Mixed, Installed).next_step(),
        Some("Install skill"),
        "a missing skill names the install even beside an outdated one"
    );
    let mut outdated = AgentCard::fixture(Fixture::Ready);
    outdated.statuses[1].skill = SkillState::Outdated;
    assert_eq!(outdated.next_step(), Some("Update skill"));

    let ready = AgentCard::fixture(Fixture::Ready);
    assert_eq!(ready.next_step(), None);
    assert_eq!(ready.ready_label().as_deref(), Some("Ready · 3 agents"));
    let mut one = AgentCard::fixture(Fixture::Ready);
    one.statuses[1].found = false;
    one.statuses[2].found = false;
    assert_eq!(one.ready_label().as_deref(), Some("Ready · 1 agent"));

    // Linux and Windows: hex is on PATH already and no agent is here.
    let bare = AgentCard::default();
    assert_eq!(bare.next_step(), None);
    assert_eq!(bare.ready_label().as_deref(), Some("CLI ready"));

    // Another program's hex stands where the link would: nothing to press,
    // and nothing called ready.
    let foreign = with(Fixture::Ready, OwnedByAnother);
    assert_eq!(foreign.next_step(), None);
    assert_eq!(foreign.ready_label(), None);
    // A skill managed through a symlink is never Hex's to write.
    let mut linked = AgentCard::fixture(Fixture::Ready);
    linked.statuses[0].skill = SkillState::Outdated;
    linked.statuses[0].linked = true;
    assert_eq!(linked.next_step(), None);
}

#[cfg(unix)]
#[test]
fn one_press_links_hex_and_writes_the_skill_for_every_agent_found() {
    let root = TempDir::new("one-press");
    let (env, homebrew) = mac(&root);
    let home = env.home.clone();
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::create_dir_all(home.join(".config/opencode")).unwrap();
    let exe = env.exe.clone();
    let mut rt = window("mac-settings", &home, Some(env));
    assert!(shows(&rt, "Install CLI & skill"));
    assert!(rt.find("agent-manage").is_some());
    assert!(rt.find("agent-copy-first").is_none());

    tap(&mut rt, "agent-install");
    assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), exe);
    for skill in [
        ".claude/skills/hex/SKILL.md",
        ".config/opencode/skills/hex/SKILL.md",
    ] {
        assert_eq!(
            std::fs::read(home.join(skill)).unwrap(),
            agent_install::HEX_SKILL.as_bytes(),
            "{skill}"
        );
    }
    for absent in [".agents", ".codex", ".pi"] {
        assert!(
            !home.join(absent).exists(),
            "{absent}: nothing is written for an agent that isn't here"
        );
    }
    // The press is done: step 1 marks itself done and step 3 offers the first prompt.
    assert!(rt.find("agent-install").is_none());
    assert!(rt.find("agent-manage").is_some());
    assert_eq!(
        a11y_value(&rt, "agent-step-install").as_deref(),
        Some("Done")
    );
    assert!(shows(&rt, "OpenCode, Claude Code"));
    assert!(rt.find("agent-copy-first").is_some());
    assert!(rt.state.agent_card.error.is_none() && rt.state.agent_card.cli_error.is_none());
}

#[cfg(unix)]
#[test]
fn one_press_leaves_another_program_s_hex_and_still_writes_the_skill() {
    let root = TempDir::new("foreign");
    let (env, homebrew) = mac(&root);
    let home = env.home.clone();
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::write(homebrew.join("hex"), "another program").unwrap();
    let mut rt = window("mac-settings", &home, Some(env));
    assert!(
        shows(&rt, "Install skill"),
        "the link isn't Hex's to make, so the button doesn't offer it"
    );
    tap(&mut rt, "agent-install");
    assert_eq!(
        std::fs::read_to_string(homebrew.join("hex")).unwrap(),
        "another program"
    );
    assert!(home.join(".claude/skills/hex/SKILL.md").is_file());
    assert!(!home.join(".local/bin/hex").exists());
    // Not ready, and nothing left to press: step 1 offers the sheet, which
    // says why.
    assert!(rt.find("agent-manage").is_none());
    tap(&mut rt, "agent-setup-open");
    assert!(rt.state.is_modal(Modal::AgentSetup));
    assert!(shows(&rt, "Owned by another program"));
    assert!(rt.find("agent-cli-install").is_none());
}

#[test]
fn the_status_opens_agent_setup_and_escape_closes_it() {
    let mut rt = runtime("mac-settings-agents-ready");
    assert!(rt.find("agent-install").is_none());
    let manage = node(&rt, "agent-manage");
    assert_eq!(manage["role"], "button");
    assert_eq!(manage["name"], "Agent setup");

    tap(&mut rt, "agent-manage");
    assert!(rt.state.is_modal(Modal::AgentSetup));
    for row in SHEET_ROWS {
        assert!(rt.find(row).is_some(), "{row}");
    }
    assert!(shows(&rt, "/opt/homebrew/bin/hex"));
    assert_eq!(
        node(&rt, "agent-cli")["description"],
        "Installed at /opt/homebrew/bin/hex"
    );
    assert!(shows(&rt, "Not found"), "Pi isn't on this computer");
    assert!(
        rt.find("agent-skill-pi-install").is_none(),
        "an agent that isn't here has no Install"
    );

    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.settle_all();
    rt.frame(0.0);
    assert!(!rt.state.is_modal(Modal::AgentSetup));
}

#[test]
fn the_sheet_installs_one_agent_at_a_time_and_copies_the_mcp_command() {
    let root = TempDir::new("sheet");
    let home = root.path().join("home");
    for folder in [".claude", ".codex", ".config/opencode"] {
        std::fs::create_dir_all(home.join(folder)).unwrap();
    }
    // Codex has an older copy; the others have none.
    let shared = home.join(".agents/skills/hex/SKILL.md");
    std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
    std::fs::write(&shared, "an older skill").unwrap();
    let mut rt = window("mac-settings", &home, None);
    tap(&mut rt, "agent-manage");
    assert_eq!(
        node(&rt, "agent-skill-codex")["description"],
        "Update available"
    );
    assert_eq!(
        node(&rt, "agent-skill-opencode")["description"],
        "Not installed"
    );

    tap(&mut rt, "agent-skill-opencode-install");
    assert_eq!(
        std::fs::read(home.join(".config/opencode/skills/hex/SKILL.md")).unwrap(),
        agent_install::HEX_SKILL.as_bytes()
    );
    assert!(
        !home.join(".claude/skills").exists(),
        "only the pressed agent's skill is written"
    );
    assert_eq!(std::fs::read_to_string(&shared).unwrap(), "an older skill");
    assert!(rt.find("agent-skill-opencode-install").is_none());

    tap(&mut rt, "agent-skill-codex-install");
    assert_eq!(
        std::fs::read(&shared).unwrap(),
        agent_install::HEX_SKILL.as_bytes()
    );

    tap(&mut rt, "agent-mcp-copy");
    assert_eq!(rt.copy_request.as_deref(), Some("hex mcp"));
    assert!(shows(&rt, "Copied"));
}

/// Linux and Windows installs put hex on PATH, so there the card offers
/// only the skill and the sheet has no Command-line tool row.
#[test]
fn where_hex_is_on_path_already_the_card_offers_only_the_skill() {
    let root = TempDir::new("on-path");
    let home = root.path().join("home");
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    let mut rt = window("windows-settings", &home, None);
    assert!(shows(&rt, "Install skill"));
    tap(&mut rt, "agent-install");
    assert!(home.join(".agents/skills/hex/SKILL.md").is_file());
    assert_eq!(
        a11y_value(&rt, "agent-step-install").as_deref(),
        Some("Done")
    );
    tap(&mut rt, "agent-manage");
    assert!(rt.find("agent-cli").is_none());
    assert!(rt.find("agent-skill-codex").is_some() && rt.find("agent-mcp").is_some());

    // With no agent here there is nothing to install.
    let bare = runtime("windows-settings");
    assert!(bare.find("agent-install").is_none());
    assert_eq!(
        a11y_value(&bare, "agent-step-install").as_deref(),
        Some("Done")
    );
    assert!(bare.find("agent-manage").is_some());
}

/// A scene's card is a fixture: it names folders and never reads this
/// computer's, even when the window comes forward or the sheet opens.
#[test]
fn a_scene_never_reads_this_computer_s_agents() {
    let mut ui = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
    refresh(&mut ui);
    open(&mut ui);
    assert!(ui.agent_card.paths.is_none() && ui.agent_card.env.is_none());
    assert!(ui.agent_card.statuses.is_empty() && ui.agent_card.cli.is_none());
    // And a press there writes nothing: it has nowhere to write.
    ui.agent_card = AgentCard::fixture(Fixture::New);
    ui.agent_card.install_all();
    ui.agent_card.install_agent(Agent::ClaudeCode);
    ui.agent_card.link_cli();
    assert_eq!(ui.agent_card.next_step(), Some("Install CLI & skill"));
}

#[test]
fn a_prompt_reads_as_a_button_that_copies() {
    let mut rt = runtime("mac-settings-rows-agents-done");
    rt.set_viewport((980.0, 2800.0), 2.0);
    rt.settle_all();
    rt.frame(0.0);
    for prompt in Prompt::ALL {
        let pill = node(&rt, &format!("{}-pill", prompt.key()));
        assert_eq!(pill["role"], "radio-button");
    }
    let copy = node(&rt, "agent-copy");
    assert_eq!(copy["role"], "button");
    assert_eq!(copy["name"], "Copy");
}

/// The sheet over General with `card` as its state, in a window of `size`.
fn sheet(card: AgentCard, size: (f32, f32)) -> Runtime<Ui> {
    let mut state = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
    let (_, apply) = SCENES
        .iter()
        .find(|(name, _)| *name == "mac-settings")
        .unwrap();
    apply(&mut state);
    state.agent_card = card;
    open(&mut state);
    let text =
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = crate::rune_ui::offscreen::runtime(state, crate::rune_ui::view, size, env, text);
    rt.poll = Some(crate::rune_ui::poll);
    rt.on_key = Some(crate::rune_ui::on_key);
    rt.settle_all();
    rt.frame(0.0);
    rt
}

/// The sheet's rows, top to bottom.
const SHEET_ROWS: [&str; 6] = [
    "agent-cli",
    "agent-skill-opencode",
    "agent-skill-claude-code",
    "agent-skill-codex",
    "agent-skill-pi",
    "agent-mcp",
];

#[test]
fn opencode_leads_every_list_of_agents() {
    assert_eq!(
        Agent::ALL,
        [Agent::OpenCode, Agent::ClaudeCode, Agent::Codex, Agent::Pi]
    );
    for fixture in [
        Fixture::New,
        Fixture::Ready,
        Fixture::Mixed,
        Fixture::Foreign,
    ] {
        let agents: Vec<Agent> = AgentCard::fixture(fixture)
            .statuses
            .iter()
            .map(|status| status.agent)
            .collect();
        assert_eq!(agents, Agent::ALL, "{fixture:?}");
    }
    let rt = sheet(AgentCard::fixture(Fixture::Mixed), SIZE);
    let tops: Vec<f32> = SHEET_ROWS.iter().map(|row| rect(&rt, row)[1]).collect();
    assert!(
        tops.windows(2).all(|pair| pair[0] < pair[1]),
        "the rows stand in their order, OpenCode first among the agents: {tops:?}"
    );
}

/// Every row leads with its mark in a tile, and the tiles stand in one
/// column with every title starting on one line after them.
#[test]
fn every_row_of_the_sheet_leads_with_its_mark_on_one_column() {
    let rt = sheet(AgentCard::fixture(Fixture::Mixed), SIZE);
    let [tile_x, _, tile_w, tile_h] = rect(&rt, "agent-cli/tile");
    let [title_x, ..] = rect(&rt, "agent-cli/copy/label");
    assert_eq!((tile_w, tile_h), (28.0, 28.0));
    for row in SHEET_ROWS {
        let [x, y, w, h] = rect(&rt, &format!("{row}/tile"));
        assert_eq!((x, w, h), (tile_x, tile_w, tile_h), "{row}'s tile");
        let [row_x, row_y, _, row_h] = rect(&rt, row);
        assert!(x > row_x, "{row}'s tile is inside its row");
        assert!(
            (y + h / 2.0 - (row_y + row_h / 2.0)).abs() <= 0.5,
            "{row}'s tile is centred in its row"
        );
        assert!(
            rt.find(&format!("{row}/tile/mark")).is_some(),
            "{row} has a mark"
        );
        assert_eq!(rect(&rt, &format!("{row}/copy/label"))[0], title_x, "{row}");
    }
}

#[test]
fn the_sheet_s_header_offers_everything_left_or_says_ready() {
    use cli::State::{Installed, NotInstalled};
    assert_eq!(
        AgentCard::fixture(Fixture::New).install_all_label(),
        Some("Install all")
    );
    assert_eq!(
        AgentCard::fixture(Fixture::Mixed).install_all_label(),
        Some("Install all"),
        "an install beside an update is still an install"
    );
    let mut outdated = AgentCard::fixture(Fixture::Ready);
    outdated.statuses[0].skill = SkillState::Outdated;
    assert_eq!(
        outdated.install_all_label(),
        None,
        "one thing left has its own row's button"
    );
    outdated.statuses[1].skill = SkillState::Outdated;
    assert_eq!(outdated.install_all_label(), Some("Update all"));
    let mut link = AgentCard::fixture(Fixture::Ready);
    link.cli.as_mut().unwrap().state = NotInstalled;
    assert_eq!(link.install_all_label(), None);
    link.statuses[2].skill = SkillState::Outdated;
    assert_eq!(
        link.install_all_label(),
        Some("Install all"),
        "the link is an install"
    );
    // A skill managed elsewhere and an agent that isn't here are never
    // Hex's to write.
    let mut linked = AgentCard::fixture(Fixture::Ready);
    for status in &mut linked.statuses {
        status.skill = SkillState::Outdated;
        status.linked = true;
    }
    assert_eq!(linked.cli_state(), Some(Installed));
    assert_eq!(linked.install_all_label(), None);

    let new = sheet(AgentCard::fixture(Fixture::New), SIZE);
    assert_eq!(node(&new, "agent-install-all")["name"], "Install all");
    assert!(new.find("agent-ready").is_none());
    let ready = sheet(AgentCard::fixture(Fixture::Ready), SIZE);
    assert!(ready.find("agent-install-all").is_none());
    let pill = node(&ready, "agent-ready");
    assert_eq!(pill["role"], "status");
    assert_eq!(pill["name"], "Ready · 3 agents");
    // Another program's hex is nothing to call ready, and nothing to press.
    let foreign = sheet(AgentCard::fixture(Fixture::Foreign), SIZE);
    assert!(foreign.find("agent-install-all").is_none());
    assert!(foreign.find("agent-ready").is_none());
    assert!(shows(&new, "Agent setup"));
}

#[cfg(unix)]
#[test]
fn install_all_links_hex_and_writes_every_skill_from_the_sheet() {
    let root = TempDir::new("install-all");
    let (env, homebrew) = mac(&root);
    let home = env.home.clone();
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    std::fs::create_dir_all(home.join(".config/opencode")).unwrap();
    let exe = env.exe.clone();
    let mut rt = window("mac-settings", &home, Some(env));
    tap(&mut rt, "agent-manage");
    tap(&mut rt, "agent-install-all");
    assert_eq!(std::fs::read_link(homebrew.join("hex")).unwrap(), exe);
    for skill in [
        ".agents/skills/hex/SKILL.md",
        ".config/opencode/skills/hex/SKILL.md",
    ] {
        assert_eq!(
            std::fs::read(home.join(skill)).unwrap(),
            agent_install::HEX_SKILL.as_bytes(),
            "{skill}"
        );
    }
    assert!(!home.join(".claude").exists() && !home.join(".pi").exists());
    assert!(rt.find("agent-install-all").is_none());
    assert_eq!(node(&rt, "agent-ready")["name"], "Ready · 2 agents");
    assert_eq!(node(&rt, "agent-skill-codex")["description"], "Installed");
}

/// Each row says its state to assistive technology, whatever it draws.
#[test]
fn each_row_of_the_sheet_is_named_and_says_its_state() {
    let rt = sheet(AgentCard::fixture(Fixture::Mixed), SIZE);
    for (row, name, state) in [
        (
            "agent-cli",
            "Command-line tool",
            "Installed at /opt/homebrew/bin/hex",
        ),
        ("agent-skill-opencode", "OpenCode", "Installed"),
        ("agent-skill-claude-code", "Claude Code", "Update available"),
        ("agent-skill-codex", "Codex", "Not installed"),
        ("agent-skill-pi", "Pi", "Not found"),
        (
            "agent-mcp",
            "MCP for Claude Desktop & Cursor",
            "Read-only meetings for apps without a shell",
        ),
    ] {
        let node = node(&rt, row);
        assert_eq!(node["name"], name, "{row}");
        assert_eq!(node["description"], state, "{row}");
    }
    assert_eq!(
        node(&rt, "agent-skill-claude-code-install")["name"],
        "Update"
    );
    assert_eq!(node(&rt, "agent-skill-codex-install")["name"], "Install");
    assert!(rt.find("agent-skill-opencode-install").is_none());
    assert!(rt.find("agent-skill-pi-install").is_none());

    let foreign = sheet(AgentCard::fixture(Fixture::Foreign), SIZE);
    assert_eq!(
        node(&foreign, "agent-cli")["description"],
        "Owned by another program: ~/.local/bin/hex"
    );
    assert!(shows(&foreign, "Owned by another program") && shows(&foreign, "~/.local/bin/hex"));
    // Hex's own link in a folder PATH doesn't name: the row warns in place
    // of calling it installed.
    let mut off_path = AgentCard::fixture(Fixture::Foreign);
    off_path.cli.as_mut().unwrap().state = cli::State::Installed;
    let off_path = sheet(off_path, SIZE);
    assert_eq!(
        node(&off_path, "agent-cli")["description"],
        "~/.local/bin isn't on your PATH"
    );
    assert!(off_path.find("agent-cli/ready").is_none());
}

/// Whatever a row has to say, it says on its one line: the sheet is as tall
/// with another program's hex in a long folder as with nothing to report,
/// and it fits the smallest window with its title and Done in view.
#[test]
fn the_sheet_keeps_its_height_and_fits_the_smallest_window() {
    use crate::rune_ui::controls::{METRICS, MODAL};
    let small = crate::rune_ui::MIN_WINDOW_SIZE;
    let plain = rect(
        &sheet(AgentCard::fixture(Fixture::Ready), small),
        "agent-setup",
    );
    let mut long = AgentCard::fixture(Fixture::Foreign);
    long.cli.as_mut().unwrap().path = std::path::PathBuf::from(format!(
        "/Users/you/{}/bin/hex",
        "a-folder-with-a-long-name/".repeat(8)
    ));
    for (name, card) in [
        (
            "another program's hex",
            AgentCard::fixture(Fixture::Foreign),
        ),
        ("a long path", long),
        ("nothing installed", AgentCard::fixture(Fixture::New)),
    ] {
        let rt = sheet(card, small);
        let dialog = rect(&rt, "agent-setup");
        assert_eq!(dialog[3], plain[3], "{name}: the sheet keeps its height");
        assert!(
            dialog[1] >= MODAL.margin - 0.5
                && dialog[1] + dialog[3] <= small.1 - MODAL.margin + 0.5,
            "{name}: the sheet stays inside the window's margins: {dialog:?}"
        );
        let [_, row_y, row_w, row_h] = rect(&rt, "agent-cli");
        assert_eq!(
            row_h, METRICS.row_h_described,
            "{name}: the row keeps its height"
        );
        if let Some(([x, y, w, h], _)) = rt.presented("agent-cli/copy/detail/path") {
            let [row_x, ..] = rect(&rt, "agent-cli");
            assert!(
                x + w <= row_x + row_w && y >= row_y && y + h <= row_y + row_h,
                "{name}: the path stays in its row"
            );
        }
        // Nothing scrolls: every row is whole in the body.
        let [_, body_y, _, body_h] = rect(&rt, "agent-setup-body");
        let [_, last_y, _, last_h] = rect(&rt, "agent-mcp");
        assert!(
            last_y + last_h <= body_y + body_h + 0.5,
            "{name}: the last row is in view"
        );
    }
    // An error is the one thing that adds a line. Then the body scrolls and
    // the title and Done stay where they were.
    let mut failed = AgentCard::fixture(Fixture::New);
    failed.cli_error = Some(
        "/usr/local/bin/hex: Permission denied (os error 13), and a good deal more to say about it than fits on one line"
            .to_owned(),
    );
    failed.error = Some("/Users/you/.claude/skills/hex/SKILL.md: Read-only file system".to_owned());
    let rt = sheet(failed, small);
    let dialog = rect(&rt, "agent-setup");
    assert!(
        dialog[1] >= MODAL.margin - 0.5 && dialog[1] + dialog[3] <= small.1 - MODAL.margin + 0.5,
        "an error never pushes the sheet past the window: {dialog:?}"
    );
    for key in ["agent-setup/header", "close-agent-setup"] {
        let [_, y, _, h] = rect(&rt, key);
        assert!(
            y >= dialog[1] && y + h <= dialog[1] + dialog[3],
            "{key} stays in the sheet: {y} + {h} in {dialog:?}"
        );
    }
    let [_, body_y, _, body_h] = rect(&rt, "agent-setup-body");
    let [_, content_y, _, content_h] = rect(&rt, "agent-setup-body/body-content");
    assert!(
        content_h > body_h,
        "the body scrolls: {content_h} in {body_h}"
    );
    assert!(content_y <= body_y + 4.5);
}
