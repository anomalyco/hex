//! General's Control with an agent card, second on the page: three prompts
//! to copy into a coding agent, each over the hex commands behind it, and on
//! the label's line one press that links hex onto PATH (macOS) and writes
//! the hex skill for every agent found here. Once that is done the line
//! shows a quiet status that opens the Agent setup sheet ([`sheet`]): the
//! Command-line tool, each agent's skill, and `hex mcp` for apps without a
//! shell.
//!
//! The folders are read when the window loads, when it comes forward, when
//! the sheet opens, and after an install, never while drawing. A scene reads
//! none: its state is a fixture.

mod sheet;

use std::path::{Path, PathBuf};
use std::time::Duration;

use rune::{El, Tx, col, row, text};

pub(super) use self::sheet::modal;
use super::controls::{ButtonKind, METRICS, Paint, card, icon_row, note, status_dot};
use super::icons::{BOOK, LIST, SPARKLES, TERMINAL};
use super::lists::{ROW_CONTROL_H, row_button};
use super::{Modal, Ui};
use crate::agent_install::{self, Agent, AgentStatus, SkillState, cli};
use crate::desktop::i18n::{tr, tr_fill};

/// Only the highlight is inset. Its padding makes up the rest of the
/// standard row inset, so the icons and text line up across cards.
const PROMPT_INSET: f32 = 4.0;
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
            Self::Vocabulary => ("hex history --since 7d · hex vocabulary add", true),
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
    /// The home folder a row's path reads from as `~`: this computer's, or
    /// a scene's own.
    home: Option<PathBuf>,
    statuses: Vec<AgentStatus>,
    /// The hex link. None reads as already on PATH.
    cli: Option<cli::Status>,
    copied: Option<Copied>,
    /// Confirmation timer for `copied`.
    copy_timer: rune_kit::CopyButtonState,
    error: Option<String>,
    cli_error: Option<String>,
}

/// A scene's card: before anything is installed, with everything installed,
/// one row in each state for the sheet, or every skill installed beside
/// another program's hex in a folder PATH doesn't name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fixture {
    New,
    Ready,
    Mixed,
    Foreign,
}

impl AgentCard {
    /// Reads every agent's folder and, with `links_cli`, the hex link.
    pub(super) fn refresh(&mut self, links_cli: bool) {
        self.paths = agent_install::Paths::current();
        self.env = links_cli.then(cli::Environment::current);
        self.home = crate::app_paths::home_dir();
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

    /// How many things an install would do: the link, and each skill.
    fn pending(&self) -> usize {
        let link = self.cli_state() == Some(cli::State::NotInstalled);
        self.unwritten().count() + usize::from(link)
    }

    /// What the sheet's one press for everything is called, while two or
    /// more things are left: a single one has its own row's button.
    fn install_all_label(&self) -> Option<&'static str> {
        if self.pending() < 2 {
            return None;
        }
        let installs = self.cli_state() == Some(cli::State::NotInstalled)
            || self
                .unwritten()
                .any(|status| status.skill == SkillState::Missing);
        Some(if installs {
            tr("Install all")
        } else {
            tr("Update all")
        })
    }

    /// A path as a row shows it: under the home folder it reads from `~`.
    fn path_label(&self, path: &Path) -> String {
        let home = self.home.as_deref();
        match home.and_then(|home| path.strip_prefix(home).ok()) {
            Some(relative) => format!("~/{}", relative.display()),
            None => path.display().to_string(),
        }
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

    fn copy(&mut self, copied: Copied, tx: &mut Tx) {
        self.copied = Some(copied);
        self.copy_timer.trigger_tx(COPIED_FOR.as_secs_f64(), tx);
    }

    /// Clears `copied` once its confirmation timer has elapsed.
    fn finish_copied_at(&mut self, clock: f64) -> bool {
        if self.copy_timer.poll(clock) {
            self.copied = None;
            true
        } else {
            false
        }
    }

    /// A scene's card. Its folders are named, never read.
    pub(super) fn fixture(fixture: Fixture) -> Self {
        use SkillState::{Current, Missing, Outdated};
        use cli::State::{Installed, NotInstalled, OwnedByAnother};
        let home = PathBuf::from("/Users/you");
        // OpenCode, Claude Code, and Codex; Pi is never found.
        let (link, skills) = match fixture {
            Fixture::New => (NotInstalled, [Missing, Missing, Missing]),
            Fixture::Ready => (Installed, [Current, Current, Current]),
            Fixture::Mixed => (Installed, [Current, Outdated, Missing]),
            Fixture::Foreign => (OwnedByAnother, [Current, Current, Current]),
        };
        let agent = |agent, found, skill, path: &str| AgentStatus {
            agent,
            found,
            skill,
            path: home.join(path),
            linked: false,
        };
        let opencode = ".config/opencode/skills/hex/SKILL.md";
        let foreign = fixture == Fixture::Foreign;
        Self {
            statuses: vec![
                agent(Agent::OpenCode, true, skills[0], opencode),
                agent(
                    Agent::ClaudeCode,
                    true,
                    skills[1],
                    ".claude/skills/hex/SKILL.md",
                ),
                agent(Agent::Codex, true, skills[2], ".agents/skills/hex/SKILL.md"),
                agent(Agent::Pi, false, Missing, ".pi/agent/skills/hex/SKILL.md"),
            ],
            cli: Some(cli::Status {
                state: link,
                path: if foreign {
                    home.join(".local/bin/hex")
                } else {
                    PathBuf::from("/opt/homebrew/bin/hex")
                },
                off_path: foreign,
            }),
            home: Some(home),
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
pub(super) fn poll(ui: &mut Ui, clock: f64, _tx: &mut Tx) -> bool {
    if ui.is_fixture() {
        return false;
    }
    ui.agent_card.finish_copied_at(clock)
}

/// The section: its label with the install or the status on its line, then
/// the card of prompts.
pub(super) fn section(ui: &Ui, p: Paint) -> El {
    let state = &ui.agent_card;
    let prompts = Prompt::ALL
        .into_iter()
        .map(|prompt| prompt_row(ui, p, prompt))
        .collect();
    let mut body = card(p, "card", prompts);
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
        .child(p.section_header(tr("Control with an agent"), header(state, p)))
        .child(body)
}

/// The label line's end: Manage… and the one-press install while there is
/// something to install, else the status, which opens the sheet too.
/// Labs › New settings layout: setup as a row that opens the sheet, then each
/// prompt as a row with a Copy button; any error goes under the group.
pub(super) fn rows_v2(ui: &Ui, p: Paint) -> El {
    let state = &ui.agent_card;
    // While something is missing, one press installs it and Manage… opens
    // the sheet; once everything is in, the status opens it.
    let setup = match (state.next_step(), state.ready_label()) {
        (Some(step), _) => row()
            .key("agent-actions")
            .gap(4.0)
            .center_y()
            .child(manage_action(p))
            .child(row_button(
                p,
                "agent-install",
                step,
                ButtonKind::Secondary,
                |ui: &mut Ui, _| ui.agent_card.install_all(),
            )),
        (None, Some(label)) => status_button(p, &label),
        (None, None) => row_button(
            p,
            "agent-setup-open",
            tr("Set up…"),
            ButtonKind::Secondary,
            |ui: &mut Ui, _| open(ui),
        ),
    };
    let mut rows = vec![icon_row(
        p,
        "agent-setup",
        &TERMINAL,
        tr("Agent setup"),
        Some(tr(
            "Command-line tool and the Hex skill for OpenCode, Claude Code, Codex",
        )),
        setup,
    )];
    rows.extend(Prompt::ALL.into_iter().map(|prompt| {
        let control = if ui.agent_card.copied == Some(Copied::Prompt(prompt)) {
            copied_hint(p)
        } else {
            row_button(
                p,
                "copy",
                tr("Copy"),
                ButtonKind::Secondary,
                move |ui: &mut Ui, tx: &mut Tx| {
                    tx.copy(prompt.text().to_owned());
                    ui.agent_card.copy(Copied::Prompt(prompt), tx);
                },
            )
        };
        let (title, detail) = match prompt {
            Prompt::Teach => (
                tr("Teach me about Hex and help me set it up"),
                tr("Copies a prompt that points your agent at the Hex skill"),
            ),
            Prompt::Vocabulary => (
                tr("Find misheard words and add them to Vocabulary"),
                tr("Copies a prompt that uses hex history and hex vocabulary"),
            ),
            Prompt::Meeting => (
                tr("Summarize my last meeting"),
                tr("Copies a prompt that uses hex meetings"),
            ),
        };
        icon_row(
            p,
            prompt.key(),
            prompt.glyph(),
            title,
            Some(detail),
            control,
        )
    }));
    let errors = [
        state.cli_error.as_ref().map(|error| {
            note(
                "agent-cli-error",
                &tr_fill("Couldn't link the command-line tool: {}", error),
                p.danger(),
            )
        }),
        state.error.as_ref().map(|error| {
            note(
                "agent-skill-error",
                &tr_fill("Couldn't install the skill: {}", error),
                p.danger(),
            )
        }),
    ];
    super::controls::section(p, "agent-card", tr("Agents"), rows)
        .children(errors.into_iter().flatten())
}

/// Manage…: a quiet press that opens the setup sheet.
fn manage_action(p: Paint) -> El {
    label_action(p, "agent-manage").pr(8.0).child(
        text(tr("Manage…"))
            .key("label")
            .font(p.row_title())
            .color(p.muted())
            .group_color(p.text())
            .a11y_hidden(),
    )
}

fn header(state: &AgentCard, p: Paint) -> El {
    let manage = || manage_action(p);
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
        .mr(-METRICS.value_bleed)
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
    let m = METRICS;
    let (detail, command) = prompt.detail();
    let title = text(prompt.title())
        .key("title")
        .font(p.row_title())
        .color(p.text())
        .wrap()
        .a11y_hidden();
    let detail = text(detail)
        .key("detail")
        .font(if command {
            p.k.ty.mono
        } else {
            p.k.ty.text_xsmall
        })
        .color(p.muted())
        .truncate()
        .a11y_hidden();
    let end = if ui.agent_card.copied == Some(Copied::Prompt(prompt)) {
        copied_hint(p)
    } else {
        rune::icon(super::list_detail::COPY_ICON, m.icon)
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
        .mx(PROMPT_INSET)
        .my(PROMPT_INSET)
        .min_h(m.row_h_described - 2.0 * PROMPT_INSET)
        .px(m.row_px - PROMPT_INSET)
        .py(4.0)
        .gap(m.icon_lead - m.icon)
        .center_y()
        .radius(p.k.radius.sm)
        .hover(c.hover)
        .press(c.pressed)
        .hover_group()
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            tx.copy(prompt.text().to_owned());
            ui.agent_card.copy(Copied::Prompt(prompt), tx);
        })
        .child(
            rune::icon(prompt.glyph(), m.icon)
                .key("icon")
                .color(c.icon_muted)
                .a11y_hidden(),
        )
        .child(
            col()
                .key("copy-lines")
                .pb(m.copy_tail)
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(title)
                .child(detail),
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

#[cfg(test)]
mod tests;
