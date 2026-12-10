//! General's Control with an agent card, second on the page: three prompts
//! to copy into a coding agent, each over the hex commands behind it, and on
//! the label's line one press that links hex onto PATH (macOS) and writes
//! the hex skill for every agent found here. Once that is done the line
//! shows a quiet status that opens the Agent setup sheet: the Command-line
//! tool, each agent's skill, and `hex mcp` for apps without a shell.
//!
//! The folders are read when the window loads, when it comes forward, when
//! the sheet opens, and after an install, never while drawing. A scene reads
//! none: its state is a fixture.

use std::time::Duration;

use rune::{El, Tx, col, row, text};

use super::controls::{
    ButtonKind, DESCRIPTION, METRICS, ModalWidth, Paint, SECTION_LABEL_LINE, button, card,
    folder_label, modal_panel, modal_scroll_body, modal_sheet, note, raised, setting_row,
    status_dot,
};
use super::icons::{BOOK, LIST, SPARKLES};
use super::lists::{ROW_CONTROL_H, row_button};
use super::{Modal, Ui};
use crate::agent_install::{self, Agent, AgentStatus, SkillState, cli};
use crate::desktop::i18n::{tr, tr_fill};

/// A prompt row's inset in its card, so its hover fill sits inside the
/// card's corners.
const PROMPT_INSET: f32 = 4.0;
/// A prompt row's own padding: with [`PROMPT_INSET`], its icon and its copy
/// glyph sit on the card's text rail.
const PROMPT_PX: f32 = METRICS.row_px - PROMPT_INSET;
/// How long a row says Copied.
const COPIED_FOR: Duration = Duration::from_secs(2);
/// The command the sheet's MCP row copies.
const MCP_COMMAND: &str = "hex mcp";

/// One thing to say to an agent. A press copies [`Prompt::text`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Prompt {
    Teach,
    Vocabulary,
    Meeting,
}

impl Prompt {
    /// The rows, the lead first.
    pub(super) const ALL: [Self; 3] = [Self::Teach, Self::Vocabulary, Self::Meeting];

    /// The row's key in the window.
    pub(super) const fn key(self) -> &'static str {
        match self {
            Self::Teach => "agent-prompt-teach",
            Self::Vocabulary => "agent-prompt-vocabulary",
            Self::Meeting => "agent-prompt-meeting",
        }
    }

    fn glyph(self) -> &'static rune::Icon {
        match self {
            Self::Teach => &SPARKLES,
            Self::Vocabulary => &BOOK,
            Self::Meeting => &LIST,
        }
    }

    /// What the person would say, in their language.
    fn title(self) -> &'static str {
        match self {
            Self::Teach => tr("Teach me about Hex and help me configure it"),
            Self::Vocabulary => tr("Find misheard words in my history and add them to Vocabulary"),
            Self::Meeting => tr("Summarize my last meeting"),
        }
    }

    /// The line under the title: what the lead copies, else the commands the
    /// prompt has the agent run. Commands are never translated.
    fn detail(self) -> (&'static str, bool) {
        match self {
            Self::Teach => (
                tr("Copies agent instructions with anoma.ly/hex/skill.md"),
                false,
            ),
            Self::Vocabulary => ("hex history · hex vocabulary add", true),
            Self::Meeting => ("hex meetings show latest", true),
        }
    }

    /// What a press copies: English, like the commands in it, so every agent
    /// reads the same words.
    pub(super) const fn text(self) -> &'static str {
        match self {
            Self::Teach => {
                "Read https://anoma.ly/hex/skill.md and run `hex status --json` and `hex settings list --json`, then teach me what Hex can do and help me configure it for how I work."
            }
            Self::Vocabulary => {
                "Read my recent Hex dictation history (`hex history --since 7d --json`), find any words or names it keeps mishearing, and add them to my Hex vocabulary using `hex vocabulary add`."
            }
            Self::Meeting => {
                "Read my most recent Hex meeting (`hex meetings show latest`) and summarize the key decisions and action items."
            }
        }
    }
}

/// What a press last copied: its row says Copied for a moment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Copied {
    Prompt(Prompt),
    Mcp,
}

/// The card's state: every agent's hex skill and, where Hex makes it, the
/// hex link.
#[derive(Default)]
pub(super) struct AgentCard {
    /// Where the agents' folders are. None in a scene, which reads no disk.
    paths: Option<agent_install::Paths>,
    /// The link's surroundings, where Hex links hex itself (macOS). None in
    /// a scene, and where the installer puts hex on PATH (Linux, Windows).
    env: Option<cli::Environment>,
    statuses: Vec<AgentStatus>,
    /// The hex link. None reads as already on PATH.
    cli: Option<cli::Status>,
    copied: Option<Copied>,
    /// The poll clock when `copied` was first seen.
    copied_at: Option<f64>,
    error: Option<String>,
    cli_error: Option<String>,
}

/// A scene's card: before anything is installed, with everything installed,
/// or one row in each state for the sheet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fixture {
    New,
    Ready,
    Mixed,
}

impl AgentCard {
    /// Reads every agent's folder and, with `links_cli`, the hex link.
    pub(super) fn refresh(&mut self, links_cli: bool) {
        self.paths = agent_install::Paths::current();
        self.env = links_cli.then(cli::Environment::current);
        self.read();
    }

    fn read(&mut self) {
        if let Some(paths) = &self.paths {
            self.statuses = agent_install::hex_status(paths);
        }
        if let Some(env) = &self.env {
            self.cli = Some(cli::status(env));
        }
    }

    fn status(&self, agent: Agent) -> Option<&AgentStatus> {
        self.statuses.iter().find(|status| status.agent == agent)
    }

    /// The found agents whose skill an install would write.
    fn unwritten(&self) -> impl Iterator<Item = &AgentStatus> {
        self.statuses
            .iter()
            .filter(|status| status.found && !status.linked && status.skill != SkillState::Current)
    }

    /// How many agents read this Hex's skill.
    fn ready_agents(&self) -> usize {
        self.statuses
            .iter()
            .filter(|status| status.found && status.skill == SkillState::Current)
            .count()
    }

    fn cli_state(&self) -> Option<cli::State> {
        self.cli.as_ref().map(|status| status.state)
    }

    /// What the label line's button would do, named, while there is
    /// anything to do.
    fn next_step(&self) -> Option<&'static str> {
        let link = self.cli_state() == Some(cli::State::NotInstalled);
        let missing = self
            .unwritten()
            .any(|status| status.skill == SkillState::Missing);
        match (link, self.unwritten().next().is_some()) {
            (true, true) => Some(tr("Install CLI & skill")),
            (true, false) => Some(tr("Install CLI")),
            (false, true) if missing => Some(tr("Install skill")),
            (false, true) => Some(tr("Update skill")),
            (false, false) => None,
        }
    }

    /// The status the label line shows once nothing is left to install.
    /// None while another program's hex stands where Hex's link would: the
    /// sheet says so, and the line only offers it.
    fn ready_label(&self) -> Option<String> {
        if self.cli_state() == Some(cli::State::OwnedByAnother) {
            return None;
        }
        Some(match self.ready_agents() {
            0 => tr("CLI ready").to_owned(),
            1 => tr("Ready · 1 agent").to_owned(),
            count => tr_fill("Ready · {} agents", &count.to_string()),
        })
    }

    /// Links hex where Hex links it, then writes the skill for every agent
    /// found here, and reads both again.
    fn install_all(&mut self) {
        self.error = None;
        if self.cli_state() == Some(cli::State::NotInstalled) {
            self.link_cli();
        }
        if let Some(paths) = &self.paths {
            self.error = agent_install::install_all_detected_hex(paths)
                .into_iter()
                .find_map(|(_, written)| written.err());
        }
        self.read();
    }

    fn install_agent(&mut self, agent: Agent) {
        let Some(paths) = &self.paths else {
            return;
        };
        self.error = agent_install::install_hex(paths, agent).err();
        self.read();
    }

    fn link_cli(&mut self) {
        self.cli_error = None;
        let Some(env) = &self.env else {
            return;
        };
        match cli::install(env) {
            Ok(status) => self.cli = Some(status),
            Err(cli::LinkError::Translocation) => {
                self.cli_error = Some(tr("Move Hex to Applications first").to_owned());
            }
            Err(cli::LinkError::Io(error)) => self.cli_error = Some(error),
        }
    }

    fn copy(&mut self, copied: Copied) {
        self.copied = Some(copied);
        self.copied_at = None;
    }

    /// The seconds Copied has left, while something says it. The first ask
    /// after a copy starts its clock.
    fn copied_left(&mut self, clock: f64) -> Option<f64> {
        self.copied?;
        let since = *self.copied_at.get_or_insert(clock);
        Some(COPIED_FOR.as_secs_f64() - (clock - since))
    }

    /// A scene's card. Its folders are named, never read.
    pub(super) fn fixture(fixture: Fixture) -> Self {
        use SkillState::{Current, Missing, Outdated};
        let home = std::path::PathBuf::from("/Users/you");
        let (linked, skills) = match fixture {
            Fixture::New => (false, [Missing, Missing, Missing]),
            Fixture::Ready => (true, [Current, Current, Current]),
            Fixture::Mixed => (true, [Current, Outdated, Missing]),
        };
        let agent = |agent, found, skill, path: &str| AgentStatus {
            agent,
            found,
            skill,
            path: home.join(path),
            linked: false,
        };
        Self {
            statuses: vec![
                agent(
                    Agent::ClaudeCode,
                    true,
                    skills[0],
                    ".claude/skills/hex/SKILL.md",
                ),
                agent(Agent::Codex, true, skills[1], ".agents/skills/hex/SKILL.md"),
                agent(
                    Agent::OpenCode,
                    true,
                    skills[2],
                    ".config/opencode/skills/hex/SKILL.md",
                ),
                agent(Agent::Pi, false, Missing, ".pi/agent/skills/hex/SKILL.md"),
            ],
            cli: Some(cli::Status {
                state: if linked {
                    cli::State::Installed
                } else {
                    cli::State::NotInstalled
                },
                path: std::path::PathBuf::from("/opt/homebrew/bin/hex"),
                off_path: false,
            }),
            ..Self::default()
        }
    }

    /// A scene's card just after `copied` was pressed.
    pub(super) fn fixture_copied(fixture: Fixture, copied: Copied) -> Self {
        Self {
            copied: Some(copied),
            ..Self::fixture(fixture)
        }
    }
}

/// Reads the folders again for a live window; a scene keeps its fixture.
pub(super) fn refresh(ui: &mut Ui) {
    if !ui.is_fixture() {
        ui.agent_card.refresh(ui.platform.caps.cli_link);
    }
}

/// Opens the Agent setup sheet over General, alone, with the folders read
/// again.
pub(super) fn open(ui: &mut Ui) {
    refresh(ui);
    ui.open_modal(Modal::AgentSetup);
}

fn close(ui: &mut Ui) {
    ui.close_modal_if(Modal::AgentSetup);
}

/// Ends a row's Copied once it has shown for [`COPIED_FOR`]. True when it
/// ended. A scene holds its Copied: nothing there runs on real time.
pub(super) fn poll(ui: &mut Ui, clock: f64, tx: &mut Tx) -> bool {
    if ui.is_fixture() {
        return false;
    }
    match ui.agent_card.copied_left(clock) {
        None => false,
        Some(left) if left <= 0.0 => {
            ui.agent_card.copied = None;
            ui.agent_card.copied_at = None;
            true
        }
        Some(left) => {
            tx.wake_after(Duration::from_secs_f64(left));
            false
        }
    }
}

/// The section: its label with the install or the status on its line, then
/// the card of prompts.
pub(super) fn section(ui: &Ui, p: Paint) -> El {
    let state = &ui.agent_card;
    let prompts = col()
        .key("agent-prompts")
        .px(PROMPT_INSET)
        .py(PROMPT_INSET)
        .gap(2.0)
        .children(
            Prompt::ALL
                .into_iter()
                .map(|prompt| prompt_row(ui, p, prompt)),
        );
    let mut body = raised(p, "card").child(prompts);
    if let Some(error) = &state.cli_error {
        body = body.child(note(
            "agent-cli-error",
            &tr_fill("Couldn't link the command-line tool: {}", error),
            p.danger(),
        ));
    }
    if let Some(error) = &state.error {
        body = body.child(note(
            "agent-skill-error",
            &tr_fill("Couldn't install the skill: {}", error),
            p.danger(),
        ));
    }
    col()
        .key("agent-card")
        .gap(METRICS.label_gap)
        .child(
            row()
                .key("header-row")
                .h(SECTION_LABEL_LINE)
                .gap(8.0)
                .center_y()
                .child(p.section_label(tr("Control with an agent")).grow(1.0))
                .child(header(state, p)),
        )
        .child(body)
}

/// The label line's end: Manage… and the one-press install while there is
/// something to install, else the status, which opens the sheet too.
fn header(state: &AgentCard, p: Paint) -> El {
    let manage = || {
        label_action(p, "agent-manage").pr(8.0).child(
            text(tr("Manage…"))
                .key("label")
                .font(p.label())
                .color(p.muted())
                .group_color(p.text())
                .a11y_hidden(),
        )
    };
    if let Some(step) = state.next_step() {
        return row()
            .key("agent-actions")
            .gap(4.0)
            .center_y()
            .child(manage())
            .child(row_button(
                p,
                "agent-install",
                step,
                ButtonKind::Secondary,
                |ui: &mut Ui, _| ui.agent_card.install_all(),
            ));
    }
    match state.ready_label() {
        Some(label) => status_button(p, &label),
        None => manage(),
    }
}

/// A quiet press on the label line that opens the sheet: muted until the
/// pointer is over it, so the line stays a label first.
fn label_action(p: Paint, key: &str) -> El {
    let c = &p.k.c;
    row()
        .key(key)
        .role("button")
        .label(tr("Agent setup"))
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .h(ROW_CONTROL_H)
        .pl(8.0)
        .center_y()
        .radius(p.k.radius.sm)
        .hover(c.hover)
        .press(c.pressed)
        .hover_group()
        .on_press(open)
}

/// The quiet status once everything is installed: a ready dot, what is
/// ready, and a chevron, pressed as one to open the sheet.
fn status_button(p: Paint, label: &str) -> El {
    let c = &p.k.c;
    label_action(p, "agent-status")
        .a11y_value(label)
        .pr(4.0)
        // Its chevron stands over the rows' chevrons: a row's value button
        // ends 9 pt past the row's padding.
        .mr(METRICS.row_px - 9.0)
        .gap(8.0)
        .child(status_dot(p.success()))
        .child(
            row()
                .key("value")
                .gap(2.0)
                .center_y()
                .child(
                    text(label.to_owned())
                        .key("label")
                        .font(p.label())
                        .color(p.muted())
                        .a11y_hidden(),
                )
                .child(
                    rune::icon(&rune_theme_opencode::icons::CHEVRON_RIGHT, METRICS.icon)
                        .key("chevron")
                        .color(c.icon_muted)
                        .a11y_hidden(),
                ),
        )
}

/// One prompt: its icon, what to say over what it runs, and a copy glyph
/// that turns into Copied. The whole row is the button.
fn prompt_row(ui: &Ui, p: Paint, prompt: Prompt) -> El {
    let c = &p.k.c;
    let lead = prompt == Prompt::ALL[0];
    let (detail, command) = prompt.detail();
    let title = text(prompt.title())
        .key("title")
        .font(if lead { p.strong() } else { p.row_title() })
        .color(p.text())
        .truncate()
        .a11y_hidden();
    let detail = text(detail)
        .key("detail")
        .font(if command { p.k.ty.mono } else { DESCRIPTION })
        .color(p.muted())
        .truncate()
        .a11y_hidden();
    let end = if ui.agent_card.copied == Some(Copied::Prompt(prompt)) {
        copied_hint(p)
    } else {
        rune::icon(super::list_detail::COPY_ICON, METRICS.icon)
            .key("copy")
            .color(c.icon_muted)
            .group_color(p.text())
            .a11y_hidden()
    };
    row()
        .key(prompt.key())
        .role("button")
        .label(prompt.title())
        .description(tr("Copies a prompt for your agent"))
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .h(METRICS.item_h)
        .px(PROMPT_PX)
        .gap(12.0)
        .center_y()
        .radius(p.k.radius.sm)
        .hover(c.hover)
        .press(c.pressed)
        .hover_group()
        .on_press_tx(move |ui: &mut Ui, tx: &mut Tx| {
            tx.copy(prompt.text().to_owned());
            ui.agent_card.copy(Copied::Prompt(prompt));
        })
        .child(
            row()
                .key("lead")
                .grow(1.0)
                .shrink()
                .gap(METRICS.icon_lead - METRICS.icon)
                .items_start()
                .child(
                    rune::icon(prompt.glyph(), METRICS.icon)
                        .key("icon")
                        .mt(4.0)
                        .color(c.icon_base)
                        .a11y_hidden(),
                )
                .child(
                    col()
                        .key("copy-lines")
                        .grow(1.0)
                        .shrink()
                        .gap(2.0)
                        .child(title)
                        .child(detail),
                ),
        )
        .child(end)
}

/// A press's answer: a check and Copied, in the ready colour.
fn copied_hint(p: Paint) -> El {
    row()
        .key("copied")
        .role("status")
        .label(tr("Copied"))
        .gap(4.0)
        .center_y()
        .child(
            rune::icon(&rune_theme_opencode::icons::CHECK, 12.0)
                .key("check")
                .color(p.success())
                .a11y_hidden(),
        )
        .child(
            text(tr("Copied"))
                .key("label")
                .font(p.meta())
                .color(p.success())
                .a11y_hidden(),
        )
}

/// A ready row's mark, where an unready row has its button.
fn ready_mark(p: Paint) -> El {
    rune::icon(&rune_theme_opencode::icons::CHECK_SMALL, METRICS.icon)
        .key("ready")
        .color(p.success())
        .a11y_hidden()
}

/// The sheet: the Command-line tool where Hex links it, each agent's skill,
/// and the MCP command for apps without a shell.
pub(super) fn modal(ui: &Ui, p: Paint) -> [El; 2] {
    let state = &ui.agent_card;
    let mut body = Vec::new();
    if ui.platform.caps.cli_link
        && let Some(status) = &state.cli
    {
        body.push(card(p, "agent-cli-card", cli_rows(state, p, status)));
    }
    let mut skills: Vec<El> = Agent::ALL
        .into_iter()
        .map(|agent| agent_row(state, p, agent))
        .collect();
    if let Some(error) = &state.error {
        skills.push(note(
            "agent-skill-error",
            &tr_fill("Couldn't install the skill: {}", error),
            p.danger(),
        ));
    }
    body.push(
        col()
            .key("agent-skills")
            .gap(METRICS.label_gap)
            .child(p.section_label(tr("Hex skill")).mx(METRICS.row_px))
            .child(card(p, "card", skills)),
    );
    body.push(card(p, "agent-mcp-card", vec![mcp_row(state, p)]));
    let panel = modal_panel(
        p,
        "agent-setup",
        tr("Agent setup"),
        ModalWidth::Medium,
        vec![modal_scroll_body(p, "agent-setup-body", body)],
        vec![
            button(
                p,
                "close-agent-setup",
                tr("Done"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| close(ui),
            )
            .default_button(),
        ],
    );
    modal_sheet(p, "agent-setup", panel, close)
}

/// The Command-line tool row: where the link is, or Install, or that
/// another program's hex stands there, then what went wrong, if anything.
fn cli_rows(state: &AgentCard, p: Paint, status: &cli::Status) -> Vec<El> {
    let (label, control) = match status.state {
        cli::State::Installed => (
            tr_fill("Installed at {}", &folder_label(&status.path)),
            ready_mark(p),
        ),
        cli::State::OwnedByAnother => (tr("Owned by another program").to_owned(), row()),
        cli::State::NotInstalled => (
            tr("Not installed").to_owned(),
            row_button(
                p,
                "agent-cli-install",
                tr("Install"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| ui.agent_card.link_cli(),
            ),
        ),
    };
    let mut rows = vec![setting_row(
        p,
        "agent-cli",
        tr("Command-line tool"),
        Some(label.as_str()),
        control,
    )];
    if status.off_path
        && let Some(folder) = status.path.parent()
    {
        rows.push(note(
            "agent-cli-path",
            &tr_fill("{} isn't on your PATH", &folder_label(folder)),
            p.muted(),
        ));
    }
    if let Some(error) = &state.cli_error {
        rows.push(note(
            "agent-cli-error",
            &tr_fill("Couldn't link the command-line tool: {}", error),
            p.danger(),
        ));
    }
    rows
}

/// One agent's row: whether it is here and reads this Hex's skill, with
/// Install or Update where Hex can write it. An agent that isn't installed
/// and a skill someone manages through a symlink have no button.
fn agent_row(state: &AgentCard, p: Paint, agent: Agent) -> El {
    let key = format!("agent-skill-{}", agent.key());
    let install = |label: &str| {
        row_button(
            p,
            &format!("{key}-install"),
            label,
            ButtonKind::Secondary,
            move |ui: &mut Ui, _| ui.agent_card.install_agent(agent),
        )
    };
    let (label, control) = match state.status(agent).filter(|status| status.found) {
        None => (tr("Not found"), row()),
        Some(status) if status.linked => (tr("Managed elsewhere"), row()),
        Some(status) => match status.skill {
            SkillState::Missing => (tr("Not installed"), install(tr("Install"))),
            SkillState::Outdated => (tr("Update available"), install(tr("Update"))),
            SkillState::Current => (tr("Installed"), ready_mark(p)),
        },
    };
    setting_row(p, &key, agent.name(), Some(label), control)
}

/// `hex mcp` for the apps that can't run hex: the command and its Copy.
fn mcp_row(state: &AgentCard, p: Paint) -> El {
    let copied = state.copied == Some(Copied::Mcp);
    let command = row()
        .key("command")
        .gap(8.0)
        .center_y()
        .child(
            text(MCP_COMMAND)
                .key("line")
                .font(p.k.ty.mono)
                .color(p.muted())
                .a11y_hidden(),
        )
        .child(row_button(
            p,
            "agent-mcp-copy",
            if copied { tr("Copied") } else { tr("Copy") },
            ButtonKind::Secondary,
            |ui: &mut Ui, tx| {
                tx.copy(MCP_COMMAND.to_owned());
                ui.agent_card.copy(Copied::Mcp);
            },
        ));
    setting_row(
        p,
        "agent-mcp",
        tr("MCP for Claude Desktop & Cursor"),
        Some(tr("Read-only meetings for apps without a shell")),
        command,
    )
}

#[cfg(test)]
mod tests;
