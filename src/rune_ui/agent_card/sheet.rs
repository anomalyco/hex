//! The Agent setup sheet: the Command-line tool where Hex links it, each
//! agent's skill, and `hex mcp` for apps without a shell. Every row leads
//! with its mark in a tile, so the sheet reads down one icon column, and
//! no state makes a row taller: a path trims, it never wraps, so the sheet
//! is one height whatever this computer has and fits the smallest window
//! whole.

use rune::{Color, El, Icon, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

use super::{AgentCard, Copied, MCP_COMMAND, close};
use crate::agent_install::{Agent, SkillState, cli};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::Ui;
use crate::rune_ui::controls::{
    ButtonKind, DESCRIPTION, METRICS, ModalWidth, Paint, PushSize, button, card, modal_header,
    modal_panel_under, modal_scroll_body, modal_sheet, note,
};
use crate::rune_ui::lists::{ROW_CONTROL_H, Tone, row_button, status_pill};

/// A row's tile: the icon column's width, so a tile fills it.
const TILE: f32 = METRICS.icon_lead;
/// From a tile to the row's words: a row icon's gap.
const TILE_GAP: f32 = METRICS.icon_lead - METRICS.icon;
/// How far the mono face stands under the interface face's baseline in a
/// line of the same height.
const MONO_LIFT: f32 = 1.0;

static OPENCODE_MARK: Icon = Icon::svg(
    "hex-agent-opencode",
    include_str!("../../../assets/icons/agents/opencode.svg"),
);
static CLAUDE_MARK: Icon = Icon::svg(
    "hex-agent-claude",
    include_str!("../../../assets/icons/agents/claude.svg"),
);
static CODEX_MARK: Icon = Icon::svg(
    "hex-agent-codex",
    include_str!("../../../assets/icons/agents/codex.svg"),
);
static PI_MARK: Icon = Icon::svg(
    "hex-agent-pi",
    include_str!("../../../assets/icons/agents/pi.svg"),
);
static TERMINAL_MARK: Icon = Icon::svg(
    "hex-agent-terminal",
    include_str!("../../../assets/icons/agents/terminal.svg"),
);
static MCP_MARK: Icon = Icon::svg(
    "hex-agent-mcp",
    include_str!("../../../assets/icons/agents/mcp.svg"),
);

/// An agent's own mark, drawn in the text colour like every other icon.
const fn mark(agent: Agent) -> &'static Icon {
    match agent {
        Agent::OpenCode => &OPENCODE_MARK,
        Agent::ClaudeCode => &CLAUDE_MARK,
        Agent::Codex => &CODEX_MARK,
        Agent::Pi => &PI_MARK,
    }
}

/// The sheet: what it is for and what is left to do, then the Command-line
/// tool where Hex links it, each agent's skill, and the MCP command.
pub(in crate::rune_ui) fn modal(ui: &Ui, p: Paint) -> [El; 2] {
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
    let title = tr("Agent setup");
    let header = modal_header(
        p,
        title,
        tr("Let your coding agents control Hex"),
        summary(state, p),
    );
    let panel = modal_panel_under(
        p,
        "agent-setup",
        title,
        header,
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

/// The header's end: one press for everything left while two or more
/// things are, and the ready status once nothing is. One thing left has its
/// own row's button, which is enough.
fn summary(state: &AgentCard, p: Paint) -> Option<El> {
    if let Some(label) = state.install_all_label() {
        return Some(row_button(
            p,
            "agent-install-all",
            label,
            ButtonKind::Primary,
            |ui: &mut Ui, _| ui.agent_card.install_all(),
        ));
    }
    let nothing_left = state.pending() == 0;
    let ready = nothing_left && (state.ready_agents() > 0 || state.cli_state().is_some());
    let label = state.ready_label().filter(|_| ready)?;
    Some(status_pill(p, "agent-ready", &label, Tone::Success))
}

/// A row's mark in its tile. `dim` for something that isn't on this
/// computer.
fn tile(p: Paint, mark: &'static Icon, dim: bool) -> El {
    let c = &p.k.c;
    el().key("tile")
        .size(TILE, TILE)
        .center()
        .radius(p.k.radius.md)
        .fill(c.layer_01)
        .border(p.hair, c.border_muted)
        .child(rune::icon(mark, METRICS.icon).key("mark").color(if dim {
            c.icon_faint
        } else {
            c.text_base
        }))
        .a11y_hidden()
}

/// What a row says under its title: words, a path, or the words then the
/// path. A path never wraps, so no folder makes a row taller: it trims, and
/// after words it trims first. Words alone wrap, as a row's description
/// does, where a longer language needs a second line.
fn detail(p: Paint, words: Option<(&str, Color)>, path: Option<&str>) -> El {
    let said = words.map(|(words, color)| {
        text(words)
            .key("words")
            .font(DESCRIPTION)
            .color(color)
            .a11y_hidden()
    });
    let Some(path) = path else {
        return said.map_or_else(row, El::wrap);
    };
    let lift = if said.is_some() { MONO_LIFT } else { 0.0 };
    let path = text(path)
        .key("path")
        .font(p.k.ty.mono.lh(DESCRIPTION.line_height))
        .color(if said.is_some() { p.faint() } else { p.muted() })
        .truncate()
        .shrink()
        .min_w(0.0)
        // After words, the path stands on their baseline: the mono face
        // sits a point lower in the same line.
        .mt(-lift)
        .mb(lift)
        .a11y_hidden();
    row()
        .key("detail")
        .gap(8.0)
        .center_y()
        .children(said.map(El::truncate))
        .child(path)
}

/// One row of the sheet: its tile, its title over an optional detail, and
/// its state or control at the end. `said` is the state in words, read as
/// the row's description; the words drawn stay out of the tree.
fn sheet_row(
    p: Paint,
    key: &str,
    lead: El,
    title: (&str, Color),
    detail: Option<El>,
    said: &str,
    end: Option<El>,
) -> El {
    let height = if detail.is_some() {
        METRICS.row_h_described
    } else {
        METRICS.row_h
    };
    let (title, color) = title;
    row()
        .key(key)
        .min_h(height)
        .px(METRICS.row_px)
        .py(8.0)
        .gap(TILE_GAP)
        .center_y()
        .label(title)
        .description(said)
        .child(lead)
        .child(
            col()
                .key("copy")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .key("label")
                        .font(p.k.ty.ui)
                        .color(color)
                        .truncate()
                        .a11y_hidden(),
                )
                .children(detail),
        )
        .children(end)
}

/// A ready row's end: a check in the ready colour and the word.
fn installed(p: Paint) -> El {
    row()
        .key("ready")
        .gap(4.0)
        .center_y()
        .child(
            rune::icon(&rune_theme_opencode::icons::CHECK_SMALL, METRICS.icon)
                .key("check")
                .color(p.success())
                .a11y_hidden(),
        )
        .child(
            text(tr("Installed"))
                .key("label")
                .font(DESCRIPTION)
                .color(p.muted())
                .a11y_hidden(),
        )
}

/// The end of a row with nothing to press: why, in a word or two.
fn stated(p: Paint, words: &str) -> El {
    text(words)
        .key("state")
        .font(DESCRIPTION)
        .color(p.faint())
        .a11y_hidden()
}

/// The Command-line tool row: where the link is, or Install, or whose hex
/// stands there, then what went wrong, if anything.
fn cli_rows(state: &AgentCard, p: Paint, status: &cli::Status) -> Vec<El> {
    let path = state.path_label(&status.path);
    let off_path = status
        .path
        .parent()
        .filter(|_| status.off_path)
        .map(|folder| tr_fill("{} isn't on your PATH", &state.path_label(folder)));
    let (said, detail, end) = match (status.state, off_path) {
        // Linked, but no shell would find it: the row warns in place of
        // calling it installed.
        (cli::State::Installed, Some(warning)) => {
            let line = detail(p, Some((&warning, p.warning())), None);
            (warning, line, None)
        }
        (cli::State::Installed, None) => (
            tr_fill("Installed at {}", &path),
            detail(p, None, Some(&path)),
            Some(installed(p)),
        ),
        (cli::State::OwnedByAnother, _) => {
            let words = tr("Owned by another program");
            (
                format!("{words}: {path}"),
                detail(p, Some((words, p.muted())), Some(&path)),
                None,
            )
        }
        (cli::State::NotInstalled, _) => {
            let words = tr("Not installed");
            (
                words.to_owned(),
                detail(p, Some((words, p.muted())), None),
                Some(row_button(
                    p,
                    "agent-cli-install",
                    tr("Install"),
                    ButtonKind::Secondary,
                    |ui: &mut Ui, _| ui.agent_card.link_cli(),
                )),
            )
        }
    };
    let mut rows = vec![sheet_row(
        p,
        "agent-cli",
        tile(p, &TERMINAL_MARK, false),
        (tr("Command-line tool"), p.text()),
        Some(detail),
        &said,
        end,
    )];
    if let Some(error) = &state.cli_error {
        rows.push(note(
            "agent-cli-error",
            &tr_fill("Couldn't link the command-line tool: {}", error),
            p.danger(),
        ));
    }
    rows
}

/// One agent's row: its mark, its name, and whether it reads this Hex's
/// skill, with Install or Update where Hex can write it. An agent that
/// isn't installed and a skill someone manages through a symlink have no
/// button.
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
    let found = state.status(agent).filter(|status| status.found);
    let (said, end) = match found {
        None => (tr("Not found"), stated(p, tr("Not found"))),
        Some(status) if status.linked => {
            let words = tr("Managed elsewhere");
            (words, stated(p, words))
        }
        Some(status) => match status.skill {
            SkillState::Missing => (tr("Not installed"), install(tr("Install"))),
            SkillState::Outdated => (tr("Update available"), install(tr("Update"))),
            SkillState::Current => (tr("Installed"), installed(p)),
        },
    };
    let here = found.is_some();
    sheet_row(
        p,
        &key,
        tile(p, mark(agent), !here),
        (agent.name(), if here { p.text() } else { p.muted() }),
        None,
        said,
        Some(end),
    )
}

/// `hex mcp` for the apps that can't run hex: the command in its chip and
/// the Copy that answers Copied.
fn mcp_row(state: &AgentCard, p: Paint) -> El {
    let c = &p.k.c;
    let copied = state.copied == Some(Copied::Mcp);
    let chip = row()
        .key("chip")
        .h(ROW_CONTROL_H)
        .px(8.0)
        .center_y()
        .radius(p.k.radius.sm)
        .fill(c.layer_01)
        .border(p.hair, c.border_muted)
        .child(
            text(MCP_COMMAND)
                .key("line")
                .font(p.k.ty.mono)
                .color(p.text())
                .a11y_hidden(),
        );
    let copy = if copied {
        Button::new(tr("Copied")).icon(&rune_theme_opencode::icons::CHECK_SMALL)
    } else {
        Button::new(tr("Copy"))
    };
    let copy = copy
        .variant(ButtonVariant::Neutral)
        .on_press(|ui: &mut Ui, tx: &mut rune::Tx| {
            tx.copy(MCP_COMMAND.to_owned());
            ui.agent_card.copy(Copied::Mcp, tx);
        })
        .build_small_push(p.k)
        .key("agent-mcp-copy");
    let words = tr("Read-only meetings for apps without a shell");
    sheet_row(
        p,
        "agent-mcp",
        tile(p, &MCP_MARK, false),
        (tr("MCP for Claude Desktop & Cursor"), p.text()),
        Some(detail(p, Some((words, p.muted())), None)),
        words,
        Some(
            row()
                .key("command")
                .gap(8.0)
                .center_y()
                .child(chip)
                .child(copy),
        ),
    )
}
