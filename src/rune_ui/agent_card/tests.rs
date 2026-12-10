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
    let rt = runtime("mac-settings");
    let [_, basics_y, _, basics_h] = rect(&rt, "basics");
    let [_, card_y, _, _] = rect(&rt, "agent-card");
    let [_, dictation_y, _, _] = rect(&rt, "more-dictation");
    assert!(
        basics_y + basics_h <= card_y && card_y < dictation_y,
        "under the basics, above Dictation"
    );
    assert!(shows(&rt, "Control with an agent"));
    for prompt in Prompt::ALL {
        let [_, y, _, h] = rect(&rt, prompt.key());
        assert!(
            y + h <= SIZE.1,
            "{} ends at {} in a {} pt window",
            prompt.key(),
            y + h,
            SIZE.1
        );
    }
    for title in [
        "Teach me about Hex and help me configure it",
        "Find misheard words in my history and add them to Vocabulary",
        "Summarize my last meeting",
        "Copies agent instructions with anoma.ly/hex/skill.md",
        "hex history · hex vocabulary add",
        "hex meetings show latest",
    ] {
        assert!(shows(&rt, title), "{title}");
    }
}

#[test]
fn a_prompt_copies_its_words_and_says_copied() {
    let mut rt = runtime("mac-settings");
    assert!(!shows(&rt, "Copied"));
    for prompt in Prompt::ALL {
        tap(&mut rt, prompt.key());
        assert_eq!(rt.copy_request.as_deref(), Some(prompt.text()));
        assert_eq!(rt.state.agent_card.copied, Some(Copied::Prompt(prompt)));
        assert_eq!(
            texts(&rt).iter().filter(|text| *text == "Copied").count(),
            1,
            "one Copied at a time"
        );
        assert!(
            rt.find(&format!("{}/copy", prompt.key())).is_none(),
            "Copied stands where the copy glyph was"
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
fn copied_ends_two_seconds_after_the_first_poll_sees_it() {
    let mut card = AgentCard::default();
    assert_eq!(card.copied_left(5.0), None, "nothing was copied");
    card.copy(Copied::Mcp);
    assert_eq!(card.copied_left(10.0), Some(2.0));
    assert_eq!(card.copied_left(11.5), Some(0.5));
    assert!(card.copied_left(12.0).is_some_and(|left| left <= 0.0));
    // A second copy starts its own two seconds.
    card.copy(Copied::Prompt(Prompt::Meeting));
    assert_eq!(card.copied_left(12.0), Some(2.0));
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
    assert!(rt.find("agent-status").is_none());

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
    // The press is done: the line shows the status instead.
    assert!(rt.find("agent-install").is_none());
    assert!(rt.find("agent-manage").is_none());
    assert_eq!(
        a11y_value(&rt, "agent-status").as_deref(),
        Some("Ready · 2 agents")
    );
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
    // Not ready, and nothing left to press: the line offers the sheet, which
    // says why.
    assert!(rt.find("agent-status").is_none());
    tap(&mut rt, "agent-manage");
    assert!(rt.state.is_modal(Modal::AgentSetup));
    assert!(shows(&rt, "Owned by another program"));
    assert!(rt.find("agent-cli-install").is_none());
}

#[test]
fn the_status_opens_agent_setup_and_escape_closes_it() {
    let mut rt = runtime("mac-settings-agents-ready");
    assert!(rt.find("agent-install").is_none());
    let status = node(&rt, "agent-status");
    assert_eq!(status["role"], "button");
    assert_eq!(status["name"], "Agent setup");
    assert_eq!(status["value"], "Ready · 3 agents");

    tap(&mut rt, "agent-status");
    assert!(rt.state.is_modal(Modal::AgentSetup));
    for row in [
        "agent-cli",
        "agent-skill-claude-code",
        "agent-skill-codex",
        "agent-skill-opencode",
        "agent-skill-pi",
        "agent-mcp",
    ] {
        assert!(rt.find(row).is_some(), "{row}");
    }
    assert!(shows(&rt, "Installed at /opt/homebrew/bin/hex"));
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
    assert!(shows(&rt, "Update available") && shows(&rt, "Not installed"));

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
        a11y_value(&rt, "agent-status").as_deref(),
        Some("Ready · 1 agent")
    );
    tap(&mut rt, "agent-status");
    assert!(rt.find("agent-cli").is_none());
    assert!(rt.find("agent-skill-codex").is_some() && rt.find("agent-mcp").is_some());

    // With no agent here there is nothing to install.
    let bare = runtime("windows-settings");
    assert!(bare.find("agent-install").is_none());
    assert_eq!(
        a11y_value(&bare, "agent-status").as_deref(),
        Some("CLI ready")
    );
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
    let rt = runtime("mac-settings");
    for prompt in Prompt::ALL {
        let row = node(&rt, prompt.key());
        assert_eq!(row["role"], "button");
        assert_eq!(row["name"], prompt.title());
        assert_eq!(row["description"], "Copies a prompt for your agent");
    }
}
