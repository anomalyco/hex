//! Labs › New settings window: Agents as a setup you finish. Three steps
//! (install the hex command and skill, open an agent, ask it something)
//! tick themselves off; the first copied prompt finishes it, and the group
//! folds to the ready status and a prompt to copy, picked from pills.
use rune::{El, Tx, col, el, row, text};

use super::*;
use crate::rune_ui::controls::{self, CardRow, section};
use crate::rune_ui::lists::{STEP_BADGE, lead_mark, step_badge};

/// Whether the setup is finished: everything installed and a prompt copied.
pub(in crate::rune_ui) fn tutorial_done(ui: &Ui) -> bool {
    ui.settings.labs.new_settings_window_agents_done && ui.agent_card.next_step().is_none()
}

/// The group's first row, where settings search lands.
pub(in crate::rune_ui) fn first_row_key(ui: &Ui) -> &'static str {
    if tutorial_done(ui) {
        "agent-ready"
    } else {
        "agent-step-install"
    }
}

/// The group: the three steps until the setup is finished, then the ready
/// status and the prompts.
pub(in crate::rune_ui) fn rows_v2(ui: &Ui, p: Paint) -> El {
    let state = &ui.agent_card;
    let (title, rows) = if tutorial_done(ui) {
        (tr("Agents"), done_rows(ui, p))
    } else {
        (tr("Use Hex from your coding agent"), step_rows(ui, p))
    };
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
    section(p, "agent-card", title, rows).children(errors.into_iter().flatten())
}

fn step_rows(ui: &Ui, p: Paint) -> Vec<CardRow> {
    let state = &ui.agent_card;
    let installed = state.next_step().is_none();
    let found = state.statuses.iter().any(|status| status.found);
    let install = match (state.next_step(), state.ready_label()) {
        (Some(step), _) => Some(
            row()
                .key("agent-actions")
                .gap(4.0)
                .center_y()
                .child(manage_action(p))
                .child(row_button(
                    p,
                    "agent-install",
                    step,
                    ButtonKind::Primary,
                    |ui: &mut Ui, _| ui.agent_card.install_all(),
                )),
        ),
        (None, Some(_)) => Some(manage_action(p)),
        // Another program's hex stands where Hex's would: the sheet says so.
        (None, None) => Some(row_button(
            p,
            "agent-setup-open",
            tr("Set up…"),
            ButtonKind::Secondary,
            |ui: &mut Ui, _| open(ui),
        )),
    };
    let install = if installed {
        let ready: Vec<&str> = ready_agents(state);
        step(
            p,
            "agent-step-install",
            1,
            true,
            tr("hex command and skill installed"),
            (!ready.is_empty()).then(|| ready.join(", ")),
            None,
            install,
        )
    } else {
        step(
            p,
            "agent-step-install",
            1,
            false,
            tr("Install the hex command and skill"),
            Some(tr("Lets your agent read history, meetings and settings").to_owned()),
            None,
            install,
        )
    };
    let chips = row().key("agents").gap(6.0).flex_wrap().children(
        state
            .statuses
            .iter()
            .map(|status| agent_chip(p, status.agent, status.found)),
    );
    let open_agent = step(
        p,
        "agent-step-open",
        2,
        installed && found,
        tr("Open one of your agents"),
        None,
        Some(chips),
        None,
    );
    let ask = if installed {
        let copy = if state.copied == Some(Copied::Prompt(Prompt::Teach)) {
            copied_hint(p)
        } else {
            row_button(
                p,
                "agent-copy-first",
                tr("Copy"),
                ButtonKind::Primary,
                |ui: &mut Ui, tx: &mut Tx| copy_prompt(ui, tx, Prompt::Teach),
            )
        };
        let body = col()
            .key("first-prompt")
            .gap(8.0)
            .items_start()
            .child(transcript(p))
            .child(copy);
        step(
            p,
            "agent-step-ask",
            3,
            false,
            tr("Ask it something"),
            Some(tr("Paste this into your agent").to_owned()),
            Some(body),
            None,
        )
    } else {
        step(
            p,
            "agent-step-ask",
            3,
            false,
            tr("Ask it something"),
            Some(tr("A first prompt to paste, after the install").to_owned()),
            None,
            None,
        )
        .opacity(0.5)
    };
    vec![install.into(), open_agent.into(), ask.into()]
}

fn done_rows(ui: &Ui, p: Paint) -> Vec<CardRow> {
    let state = &ui.agent_card;
    let ready = ready_agents(state);
    let title = if ready.is_empty() {
        state.ready_label().unwrap_or_default()
    } else {
        tr_fill("Ready in {}", &ready.join(", "))
    };
    // The check is a status, not a row icon: it shows whichever icons the
    // lab draws.
    let status = Paint {
        icons: true,
        icon_rows: None,
        ..p
    };
    let ready_row = icon_row(
        status,
        "agent-ready",
        &rune_theme_opencode::icons::CHECK,
        &title,
        Some(tr("hex command and skill installed")),
        manage_action(p),
    );
    let pick = state.pick.unwrap_or(match state.copied {
        Some(Copied::Prompt(prompt)) => prompt,
        _ => Prompt::Vocabulary,
    });
    let copy = if state.copied == Some(Copied::Prompt(pick)) {
        copied_hint(p)
    } else {
        row_button(
            p,
            "agent-copy",
            tr("Copy"),
            ButtonKind::Secondary,
            move |ui: &mut Ui, tx: &mut Tx| copy_prompt(ui, tx, pick),
        )
    };
    let c = &p.k.c;
    let bubble = row()
        .key("bubble")
        .gap(12.0)
        .center_y()
        .px(12.0)
        .py(8.0)
        .radius(p.k.radius.md)
        .fill(c.bg_base)
        .border(p.hair.max(0.5), c.border_muted)
        .child(
            text(lab_title(pick))
                .key("prompt")
                .font(p.row_title())
                .color(p.text())
                .grow(1.0)
                .shrink()
                .wrap(),
        )
        .child(copy);
    let runs = row()
        .key("runs")
        .gap(6.0)
        .center_y()
        .child(
            el().key("rule")
                .w(2.0)
                .h(16.0)
                .radius(1.0)
                .fill(c.border_muted)
                .mr(4.0)
                .a11y_hidden(),
        )
        .child(
            text(tr("Runs"))
                .key("label")
                .font(p.k.ty.text_xsmall)
                .color(p.muted()),
        )
        .child(
            text(commands(pick).join(" · "))
                .key("commands")
                .font(p.k.ty.mono)
                .color(p.muted())
                .shrink()
                .wrap(),
        );
    let pills = row()
        .key("pills")
        .gap(6.0)
        .flex_wrap()
        .role("radiogroup")
        .label(tr("Things to ask"))
        .children(
            Prompt::ALL
                .into_iter()
                .map(|prompt| pill(p, prompt, prompt == pick)),
        );
    let prompts = col()
        .key("agent-prompts")
        .px(controls::row_px(p))
        .pt(if p.rows_v2 { 16.0 } else { 12.0 })
        .pb(if p.rows_v2 { controls::ROW_PAD } else { 14.0 })
        .gap(10.0)
        .child(bubble)
        .child(runs)
        .child(pills);
    vec![ready_row.into(), prompts.into()]
}

/// One step: its number, or a check once done, on the title's line; the
/// title and its line; anything the step shows under them; and its button.
#[allow(clippy::too_many_arguments)]
fn step(
    p: Paint,
    key: &str,
    number: usize,
    done: bool,
    title: &str,
    detail: Option<String>,
    body: Option<El>,
    control: Option<El>,
) -> El {
    let mark = if done {
        row()
            .key("number")
            .size(STEP_BADGE, STEP_BADGE)
            .center()
            .radius(STEP_BADGE / 2.0)
            .fill(p.text())
            .child(
                rune::icon(&rune_theme_opencode::icons::CHECK_SMALL, 14.0)
                    .key("check")
                    .color(p.k.c.bg_base),
            )
    } else {
        step_badge(p, number)
    };
    let copy = col()
        .key("copy")
        .grow(1.0)
        .shrink()
        .gap(4.0)
        .child(
            text(title.to_owned())
                .key("label")
                .font(controls::row_title(p))
                .color(p.text())
                .wrap()
                .a11y_hidden(),
        )
        .children(detail.map(|detail| {
            text(detail)
                .key("description")
                .font(controls::row_description(p))
                .color(p.muted())
                .wrap()
        }))
        .children(body.map(|body| body.mt(4.0)));
    row()
        .key(key)
        .px(controls::row_px(p))
        .py(if p.rows_v2 { controls::ROW_PAD } else { 14.0 })
        .gap(12.0)
        .center_y()
        .label(title)
        .a11y_value(if done { tr("Done") } else { "" })
        .child(
            row()
                .key("lead")
                .items_start()
                .grow(1.0)
                .shrink()
                .child(lead_mark(mark))
                .child(copy),
        )
        .children(control)
}

/// An agent by its mark and name, faint where it isn't installed here.
fn agent_chip(p: Paint, agent: Agent, found: bool) -> El {
    let c = &p.k.c;
    let ink = if found { p.text() } else { p.faint() };
    row()
        .key(format!(
            "agent-{}",
            agent.name().to_lowercase().replace(' ', "-")
        ))
        .h(22.0)
        .px(6.0)
        .gap(4.0)
        .center_y()
        .radius(p.k.radius.sm)
        .fill(c.bg_base)
        .border(p.hair.max(0.5), c.border_muted)
        .opacity(if found { 1.0 } else { 0.6 })
        .label(agent.name())
        .child(rune::icon(sheet::mark(agent), 12.0).key("mark").color(ink))
        .child(
            text(agent.name())
                .key("name")
                .font(p.k.ty.text_xsmall)
                .color(ink),
        )
}

/// The first prompt as a short terminal session: what you paste, the
/// commands your agent runs, and what it says back.
fn transcript(p: Paint) -> El {
    let k = rune_theme_opencode::kit(true);
    let line = |key: &str, copy: String, color| {
        text(copy)
            .key(key.to_owned())
            .font(p.k.ty.mono)
            .color(color)
            .wrap()
    };
    let mut session = col()
        .key("transcript")
        .gap(2.0)
        .px(12.0)
        .py(10.0)
        .radius(p.k.radius.md)
        .fill(k.c.bg_deep)
        .border(p.hair.max(0.5), k.c.border_muted)
        .child(line(
            "you",
            format!("› {}", lab_title(Prompt::Teach)),
            k.c.text_base,
        ));
    for (index, command) in commands(Prompt::Teach).iter().enumerate() {
        session = session.child(line(
            &format!("run{index}"),
            format!("$ {command}"),
            k.c.text_muted,
        ));
    }
    session.child(line(
        "reply",
        tr("Here's what Hex can do. Want me to turn on Learn from your fixes?").to_owned(),
        k.c.text_base,
    ))
}

/// A prompt to pick, as a pill; the picked one is filled.
fn pill(p: Paint, prompt: Prompt, picked: bool) -> El {
    let c = &p.k.c;
    let (fill, ink) = if picked {
        (p.text(), c.bg_base)
    } else {
        (c.bg_base, p.text())
    };
    let mut pill = row()
        .key(format!("{}-pill", prompt.key()))
        .role("radio")
        .label(pill_label(prompt))
        .a11y_value(if picked { tr("Selected") } else { "" })
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .h(26.0)
        .px(10.0)
        .center()
        .radius(13.0)
        .fill(fill)
        .on_press(move |ui: &mut Ui| ui.agent_card.pick = Some(prompt))
        .child(
            text(pill_label(prompt))
                .key("label")
                .font(p.k.ty.text_xsmall)
                .color(ink)
                .a11y_hidden(),
        );
    if !picked {
        pill = pill.border(p.hair.max(0.5), c.border_muted).hover(c.hover);
    }
    pill
}

/// Copies a prompt, and the first copy finishes the setup.
fn copy_prompt(ui: &mut Ui, tx: &mut Tx, prompt: Prompt) {
    tx.copy(prompt.text().to_owned());
    ui.agent_card.copy(Copied::Prompt(prompt), tx);
    ui.agent_card.pick = Some(prompt);
    if !ui.settings.labs.new_settings_window_agents_done {
        ui.update(|settings| settings.labs.new_settings_window_agents_done = true);
    }
}

/// The agents whose skill is current, by name.
fn ready_agents(state: &AgentCard) -> Vec<&'static str> {
    state
        .statuses
        .iter()
        .filter(|status| status.found && status.skill == SkillState::Current)
        .map(|status| status.agent.name())
        .collect()
}

/// What you'd say, as the lab words it.
fn lab_title(prompt: Prompt) -> &'static str {
    match prompt {
        Prompt::Teach => tr("Teach me about Hex and help me set it up"),
        Prompt::Vocabulary => tr("Find misheard words and add them to Vocabulary"),
        Prompt::Meeting => tr("Summarize my last meeting"),
    }
}

/// A prompt's pill.
fn pill_label(prompt: Prompt) -> &'static str {
    match prompt {
        Prompt::Teach => tr("Teach me about Hex"),
        Prompt::Vocabulary => tr("Fix misheard words"),
        Prompt::Meeting => tr("Summarize my last meeting"),
    }
}

/// The commands a prompt has the agent run. Commands are never translated.
const fn commands(prompt: Prompt) -> &'static [&'static str] {
    match prompt {
        Prompt::Teach => &["hex status --json", "hex settings list --json"],
        Prompt::Vocabulary => &["hex history --since 7d", "hex vocabulary add"],
        Prompt::Meeting => &["hex meetings show latest"],
    }
}
