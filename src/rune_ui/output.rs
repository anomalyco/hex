//! The Output pane (the `modes` experiment): what Hex does to every
//! dictation before it pastes it, and what some apps use instead, read from
//! `dictation_processing`. The pane only shows the steps; the person's agent
//! changes them through `hex settings`, so the pane leads with Edit with
//! agent, which copies a prompt saying where the steps live and what each
//! can be.

use crate::rune_ui::lists::row_button;
use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};

use super::controls::{
    ButtonKind, CardRow, Choice, DESCRIPTION, METRICS, Paint, PushSize, button, card, folding,
    icon_toggle_row, nested, note, page, raised, select_sized, setting_row, status_dot, toggle_row,
};
use super::icons::{ERASER, MIC};
use super::lists::{STEP_BADGE, Tone, lead_mark, step_badge, tone_tag};
use super::modes::{application_icon, monogram};
use super::settings::toggle_menu;
use super::{Menu, ShortcutTarget, Ui};
use crate::app_settings::DictationMode;
use crate::desktop::i18n::{tr, tr_fill};
use crate::dictation::text_replacements::ReplacementSet;

mod examples;

/// The narrowest the agent card's lead (spark and copy) gets before its
/// actions wrap below it.
const AGENT_TEXT_MIN: f32 = 160.0;
/// Each app rule's folding steps, by its place in the list.
const RULE_STEPS: [&str; 8] = [
    "rule0-steps",
    "rule1-steps",
    "rule2-steps",
    "rule3-steps",
    "rule4-steps",
    "rule5-steps",
    "rule6-steps",
    "rule7-steps",
];
/// The transformation API's docs, written for coding agents.
const TRANSFORMS_DOCS: &str = "https://anoma.ly/hex/docs/transforms";
/// A step's number sits in a disc this wide, on the row text's edge.
/// An app rule's icon, as wide as a step's number.
const APP_ICON: f32 = STEP_BADGE;
/// Between a row's copy and what trails it (a tag, a chevron, a button).
const TRAIL_GAP: f32 = 12.0;
/// How far a trailing 16 pt chevron's box hangs past the control rail.
const CHEVRON_HANG: f32 = 5.0;
/// The Try input's height, the kit's regular field.
const TRY_FIELD: f32 = 28.0;

#[derive(Default)]
pub(super) struct OutputPane {
    /// The Try field's sentence.
    pub(super) trial: TextEdit,
    /// Edit with agent copied its prompt, until the pane is left.
    pub(super) prompt_copied: bool,
    /// The Try sentence Labs › Fix results in Output's Fix this copied a
    /// prompt for; it reads Copied while the sentence stays the same.
    pub(super) fix_copied: Option<String>,
    /// The app rule opened to show its steps.
    pub(super) expanded: Option<usize>,
    /// Where the agent card's examples stand.
    pub(super) examples: examples::Moment,
    /// The order they show in.
    pub(super) order: examples::Order,
}

impl OutputPane {
    /// The pane for a window, its examples in a fresh order.
    pub(super) fn shuffled() -> Self {
        Self {
            order: examples::Order::shuffled(),
            ..Self::default()
        }
    }
}

/// Steps the agent card's examples to `clock`; true when they changed.
pub(super) fn poll(ui: &mut Ui, clock: f64, tx: &mut Tx) -> bool {
    let (changed, wait) = examples::poll(&mut ui.output.examples, clock);
    if ui.window.as_ref().is_none_or(rune::AppHandle::is_visible) {
        tx.wake_after(std::time::Duration::from_secs_f64(wait.max(0.0)));
    }
    changed
}

/// What runs a step: Hex itself, a script from the person's config, or
/// OpenCode rewriting.
#[derive(Clone, Copy, PartialEq)]
enum Runner {
    BuiltIn,
    Script,
    Rewrite,
}

struct Step {
    title: String,
    detail: Option<String>,
    runner: Runner,
}

/// A mode's steps in the order they run: the names it hears, its
/// corrections, OpenCode rewriting when it is on, then its transformations.
fn steps(ui: &Ui, mode: &DictationMode) -> Vec<Step> {
    let mut steps = Vec::new();
    if !mode.vocabulary.is_empty() {
        let terms = mode
            .vocabulary
            .iter()
            .map(|entry| entry.term.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        steps.push(Step {
            title: tr("Vocabulary").into(),
            detail: Some(terms),
            runner: Runner::BuiltIn,
        });
    }
    if !mode.replacements.is_empty() {
        let pairs = mode
            .replacements
            .iter()
            .filter(|pair| !pair.matched_phrase.trim().is_empty())
            .map(|pair| {
                let output = if pair.output.is_empty() {
                    tr("(nothing)")
                } else {
                    pair.output.as_str()
                };
                format!("{} → {output}", pair.matched_phrase)
            })
            .collect::<Vec<_>>()
            .join(" · ");
        steps.push(Step {
            title: tr("Replace words").into(),
            detail: (!pairs.is_empty()).then_some(pairs),
            runner: Runner::BuiltIn,
        });
    }
    if mode.post_processing.enabled {
        steps.push(Step {
            title: tr("Rewrite with OpenCode").into(),
            detail: mode.post_processing.model.clone(),
            runner: Runner::Rewrite,
        });
    }
    for id in &mode.transformations {
        steps.push(match builtin(id) {
            Some((title, detail)) => Step {
                title: title.into(),
                detail: Some(detail.into()),
                runner: Runner::BuiltIn,
            },
            None => {
                let script = ui
                    .modes
                    .status
                    .transformations
                    .iter()
                    .find(|transformation| transformation.id == *id);
                Step {
                    title: script.map_or_else(|| id.clone(), |script| script.name.clone()),
                    detail: script.and_then(|script| script.description.clone()),
                    runner: Runner::Script,
                }
            }
        });
    }
    steps
}

/// A built-in transformation's name and what it does.
fn builtin(id: &str) -> Option<(&'static str, &'static str)> {
    match id {
        "lowercase" => Some((tr("Lowercase"), tr("Lowercases everything"))),
        "no-trailing-punctuation" => Some((
            tr("No final period"),
            tr("Drops the final period, keeps ? and !"),
        )),
        "spongebob-case" => Some((tr("SpongeBob case"), tr("aLtErNaTeS every letter"))),
        _ => None,
    }
}

/// The Try field's sentence after every dictation's corrections and
/// built-in steps. Scripts and rewriting run only when dictating.
pub(super) fn preview(mode: &DictationMode, input: &str) -> String {
    let mut output = ReplacementSet::new(&mode.replacements).replace(input);
    for id in &mode.transformations {
        if let Some(next) = crate::personal_commands::apply_builtin_transformation(id, &output) {
            output = next;
        }
    }
    output
}

// ---------------------------------------------------------------------------
// View

pub(super) fn pane(ui: &Ui, p: Paint, reduced: bool, layer: &mut Vec<El>) -> El {
    let processing = &ui.settings.dictation_processing;
    let mut content = page("output-content")
        .children(trust_card(ui, p))
        .child(agent_card(ui, p, reduced));
    // Labs › Dictation style writes every dictation after the corrections
    // and any rewrite, before the transformations below.
    if ui.settings.labs.dictation_style {
        content = content.child(dictation_style(ui, p, layer));
    }
    content = content.child(clean_up_what_i_say(ui, p));
    if super::general::chinese::shown(ui) {
        content = content.child(chinese_spacing(ui, p));
    }
    content = content.child(every_dictation(ui, p, &processing.default_mode));
    #[cfg(target_os = "linux")]
    if ui.settings.labs.typed_text {
        content = content.child(typed_text(ui, p));
    }
    if !processing.modes.is_empty() {
        content = content.child(some_apps(ui, p, &processing.modes));
    }
    if ui.records_shortcuts() {
        content = content.child(without_processing(ui, p));
    }
    super::scroll_body(p.k, "output-scroll", content)
}

/// The pane's one action: the agent writes the steps, so this card is how
/// to change them.
fn agent_card(ui: &Ui, p: Paint, reduced: bool) -> El {
    let copy = if ui.output.prompt_copied {
        examples::copied(p)
    } else {
        examples::copy(p, ui.output.examples, &ui.output.order, reduced)
    };
    let open = Button::new(tr("Open file"))
        .variant(ButtonVariant::Ghost)
        .on_press(open_settings_file)
        .build_push(p.k)
        .key("open-settings-file");
    let edit = button(
        p,
        "edit-with-agent",
        if ui.output.prompt_copied && ui.output.fix_copied.is_none() {
            tr("Copied")
        } else {
            tr("Edit with agent")
        },
        ButtonKind::Secondary,
        |ui: &mut Ui, tx: &mut Tx| {
            tx.copy(agent_prompt(None));
            ui.output.prompt_copied = true;
            ui.output.fix_copied = None;
        },
    );
    raised(p, "agent-card").child(
        row()
            .key("agent")
            .px(METRICS.row_px)
            .py(14.0)
            .gaps(8.0, 14.0)
            .center_y()
            .flex_wrap()
            .child(
                row()
                    .key("lead")
                    .grow(1.0)
                    .min_w(AGENT_TEXT_MIN)
                    .center_y()
                    .child(copy),
            )
            .child(
                row()
                    .key("actions")
                    .gap(4.0)
                    .center_y()
                    // Below the window's usual minimum width the two labels
                    // no longer fit side by side; stack them instead of
                    // running past the card.
                    .shrink()
                    .flex_wrap()
                    .child(open)
                    .child(edit),
            ),
    )
}

/// The trust prompt: the config can reach the network or run programs, and
/// the person has not allowed this version of it. Until they do, those
/// transformations fail and dictation pastes the words unchanged.
fn trust_card(ui: &Ui, p: Paint) -> Option<El> {
    let permissions = ui.modes.status.permissions.as_ref()?;
    if ui.modes.approved.as_deref() == Some(permissions.hash.as_str()) {
        return None;
    }
    let title = match (permissions.fetch, permissions.exec) {
        (true, true) => tr("Your transformations want to use the network and run programs"),
        (true, false) => tr("Your transformations want to use the network"),
        _ => tr("Your transformations want to run programs"),
    };
    let more = if permissions.partial { ", …" } else { "" };
    let mut lines = Vec::new();
    if !permissions.hosts.is_empty() {
        lines.push(tr_fill(
            "Hosts: {}",
            &format!("{}{more}", permissions.hosts.join(", ")),
        ));
    }
    if !permissions.programs.is_empty() {
        lines.push(tr_fill(
            "Programs: {}",
            &format!("{}{more}", permissions.programs.join(", ")),
        ));
    }
    lines.push(
        tr("Hex asks again whenever the config changes. Until you allow it, they paste your words unchanged")
            .into(),
    );
    let hash = permissions.hash.clone();
    let allow = row_button(
        p,
        "allow-transformations",
        tr("Allow"),
        ButtonKind::Secondary,
        move |ui: &mut Ui, _: &mut Tx| allow_config(ui, &hash),
    );
    Some(
        raised(p, "trust-card").child(
            row()
                .key("trust")
                .px(METRICS.row_px)
                .py(14.0)
                .center_y()
                .child(lead_mark(status_dot(p.warning())))
                .child(
                    col()
                        .key("copy")
                        .grow(1.0)
                        .shrink()
                        .gap(2.0)
                        .child(
                            text(title)
                                .key("title")
                                .font(p.k.ty.ui)
                                .color(p.text())
                                .wrap(),
                        )
                        .children(lines.into_iter().enumerate().map(|(index, line)| {
                            text(line)
                                .key(format!("line{index}"))
                                .font(DESCRIPTION)
                                .color(p.muted())
                                .wrap()
                        })),
                )
                .child(allow.ml(TRAIL_GAP)),
        ),
    )
}

/// The steps every dictation goes through, numbered in order, then Try,
/// which runs them on a sentence.
fn every_dictation(ui: &Ui, p: Paint, mode: &DictationMode) -> El {
    let steps = steps(ui, mode);
    let mut rows: Vec<CardRow> = if steps.is_empty() {
        vec![
            note(
                "no-steps",
                tr("No steps yet. Hex pastes your words as it heard them"),
                p.muted(),
            )
            .min_h(METRICS.row_h)
            .center_y()
            .into(),
        ]
    } else {
        steps
            .iter()
            .enumerate()
            .map(|(index, step)| step_row(p, &format!("step{index}"), index, step).into())
            .collect()
    };
    rows.push(try_row(ui, p, mode).into());
    labeled(
        p,
        "every-dictation",
        tr("Every dictation"),
        tr("Runs top to bottom"),
        rows,
    )
}

/// On-device English cleanup tagger: removes disfluencies and formats spoken
/// numbers, emails, and links; anyone who wants verbatim output can switch it
/// off here.
///
/// The tagger reads only English, and "auto" says nothing about the
/// language, so a multilingual model left on Detect skips it. The row says
/// so rather than reading on over words it leaves as heard, whichever
/// language is on Detect (the dictation's, a mode's, or a keyboard
/// layout's): paused when nothing is English, else skipped on Detect (#3767).
fn clean_up_what_i_say(ui: &Ui, p: Paint) -> El {
    let on = ui.settings.clean_up_what_i_say;
    let english = crate::app_settings::any_english_configured(&ui.settings);
    let detect = on && crate::app_settings::any_detect_configured(&ui.settings);
    let description = if detect && !english {
        tr("Paused: dictation language is Detect")
    } else if detect {
        tr("Skipped when the dictation language is Detect")
    } else {
        tr("Removes ums and repeats, and writes numbers, emails, and links as text")
    };
    labeled(
        p,
        "clean-up-output",
        tr("Cleanup"),
        tr("English only"),
        vec![
            icon_toggle_row(
                p,
                "clean-up-what-i-say",
                &ERASER,
                tr("Clean up what I say"),
                description,
                ui.settings.clean_up_what_i_say,
                |ui: &mut Ui| {
                    let on = !ui.settings.clean_up_what_i_say;
                    ui.update(|settings| settings.clean_up_what_i_say = on);
                },
            )
            .into(),
        ],
    )
}

/// Space between Chinese characters and English words or numbers, shown in
/// Output while Chinese or Cantonese is the dictation language.
fn chinese_spacing(ui: &Ui, p: Paint) -> El {
    card(
        p,
        "chinese-output",
        vec![toggle_row(
            p,
            "cjk-spacing",
            tr("Space between Chinese and English"),
            tr("Adds a space between Chinese characters and English words or numbers"),
            ui.settings.cjk_spacing,
            |ui: &mut Ui| {
                let spacing = !ui.settings.cjk_spacing;
                ui.update(|settings| settings.cjk_spacing = spacing);
            },
        )],
    )
}

/// Labs › Dictation style: which of the iPhone app's four styles every
/// dictation is written as. The row is here only while the lab is on.
fn dictation_style(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    use crate::app_settings::DictationStyle;
    let current = ui.settings.labs.dictation_style_choice;
    let choices = DictationStyle::ALL
        .into_iter()
        .map(|style| Choice {
            label: tr(style.name()).to_owned(),
            detail: Some(tr(style.hint()).to_owned()),
            selected: style == current,
            choose: Box::new(move |ui| {
                ui.open = None;
                ui.update(|settings| settings.labs.dictation_style_choice = style);
            }),
        })
        .collect();
    let control = select_sized(
        p,
        "dictation-style-choice",
        tr("Style"),
        tr(current.name()),
        None,
        ui.open == Some(Menu::Pick("dictation-style")),
        choices,
        Vec::new(),
        |ui| toggle_menu(ui, Menu::Pick("dictation-style")),
        layer,
        200.0,
    );
    labeled(
        p,
        "dictation-style",
        tr("Dictation style"),
        tr("After the rewrite"),
        vec![
            setting_row(
                p,
                "dictation-style-row",
                tr("Style"),
                Some(tr(current.hint())),
                control,
            )
            .into(),
        ],
    )
}

/// Dictate without processing: a second dictation shortcut that skips
/// every step above. Unbound until the person records one.
fn without_processing(ui: &Ui, p: Paint) -> El {
    labeled(
        p,
        "without-processing",
        tr("Without processing"),
        tr("Skips every step"),
        super::general::shortcut_rows(
            ui,
            p,
            "raw-dictation",
            &MIC,
            tr("Dictate without processing"),
            ShortcutTarget::RawDictation,
            Some(tr("Pastes your words as Hex heard them")),
        ),
    )
}

/// A section label with a faint hint at its end, over a card.
fn labeled(p: Paint, key: &str, title: &str, hint: &str, rows: Vec<CardRow>) -> El {
    col()
        .key(key)
        .gap(METRICS.label_gap)
        .child(
            row()
                .key("header-row")
                .gap(8.0)
                .center_y()
                .child(p.section_label(title).grow(1.0))
                .child(text(hint).key("hint").font(p.k.ty.small).color(p.faint())),
        )
        .child(card(p, "card", rows))
}

fn step_row(p: Paint, key: &str, index: usize, step: &Step) -> El {
    let badge = step_badge(p, index + 1);
    // Hex's own steps need no tag; only the person's scripts and the AI
    // rewrite are marked.
    let tag = match step.runner {
        Runner::BuiltIn => None,
        Runner::Script => Some(tone_tag(p, "runner", tr("Custom"), Tone::Neutral)),
        Runner::Rewrite => Some(tone_tag(p, "runner", "AI", Tone::Accent)),
    };
    row()
        .key(key)
        .min_h(METRICS.row_h_described)
        .px(METRICS.row_px)
        .py(8.0)
        .center_y()
        .label(step.title.clone())
        .child(lead_mark(badge))
        .child(
            col()
                .key("copy")
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    text(step.title.clone())
                        .key("title")
                        .font(p.k.ty.ui)
                        .color(p.text()),
                )
                .children(step.detail.as_ref().map(|detail| {
                    text(detail.clone())
                        .key("detail")
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .wrap()
                })),
        )
        .children(tag.map(|tag| tag.ml(TRAIL_GAP)))
}

/// Labs › Transform typed text: a shortcut that runs the focused app's
/// Output steps on the text already typed in the focused field and replaces
/// it. Unbound until the person records one (Linux).
#[cfg(target_os = "linux")]
fn typed_text(ui: &Ui, p: Paint) -> El {
    labeled(
        p,
        "typed-text",
        tr("Typed text"),
        tr("Runs Output on what you typed"),
        super::general::shortcut_rows(
            ui,
            p,
            "typed-text",
            &super::icons::KEYBOARD,
            tr("Transform typed text"),
            ShortcutTarget::TypedText,
            Some(tr("Replaces what you typed where it is")),
        ),
    )
}

/// Every dictation's last row: a sentence in, and what Hex would paste for
/// it out, read-only, so it is text rather than a second field.
fn try_row(ui: &Ui, p: Paint, mode: &DictationMode) -> El {
    let c = &p.k.c;
    let input = TextInput::new(&ui.output.trial)
        .placeholder(tr("Type what you might say"))
        .width(None)
        .on_edit(|ui: &mut Ui| &mut ui.output.trial)
        .build(p.k)
        .key("try-input");
    let trial = ui.output.trial.text.trim();
    let (result, ink) = if trial.is_empty() {
        (tr("What Hex pastes").to_string(), p.faint())
    } else {
        (preview(mode, trial), p.text())
    };
    // As tall as the input, so the row keeps its height when text appears.
    let result = row()
        .key("try-result")
        .min_h(TRY_FIELD)
        .py(4.0)
        .center_y()
        .child(
            text(result)
                .key("text")
                .font(p.k.ty.ui_compact)
                .color(ink)
                .wrap()
                .grow(1.0),
        );
    let try_row = row()
        .key("try")
        .min_h(METRICS.row_h)
        .px(METRICS.row_px)
        .py((METRICS.row_h - TRY_FIELD) / 2.0)
        .gap(10.0)
        .center_y()
        .child(
            text(tr("Try"))
                .key("label")
                .font(p.k.ty.ui)
                .color(p.muted()),
        )
        .child(col().key("in").w(0.0).grow(1.0).child(input))
        .child(
            rune::icon(&rune_kit::glyphs::ARROW_RIGHT, 16.0)
                .key("arrow")
                .color(c.icon_faint),
        )
        .child(col().key("out").w(0.0).grow(1.0).child(result));
    if !ui.settings.labs.output_fixes {
        return try_row;
    }
    col()
        .key("try-row")
        .child(try_row)
        .child(fix_row(ui, p, trial))
}

/// Labs › Fix results in Output: Vocabulary opens the shared vocabulary
/// sheet, and Fix this (once there is a sentence) copies Edit with agent's
/// prompt ending with the sentence and what Hex pastes for it.
fn fix_row(ui: &Ui, p: Paint, trial: &str) -> El {
    let vocabulary = Button::new(tr("Vocabulary"))
        .variant(ButtonVariant::Ghost)
        .on_press(|ui: &mut Ui| {
            if ui.settings.labs.output_fixes {
                super::vocabulary::open(ui);
            }
        })
        .build_push(p.k)
        .key("output-vocabulary");
    let fix = (!trial.is_empty()).then(|| {
        let copied = ui.output.prompt_copied && ui.output.fix_copied.as_deref() == Some(trial);
        Button::new(if copied { tr("Copied") } else { tr("Fix this") })
            .variant(ButtonVariant::Ghost)
            .on_press_tx(|ui: &mut Ui, tx: &mut Tx| fix_this(ui, tx))
            .build_push(p.k)
            .key("fix-this")
    });
    row()
        .key("try-fixes")
        .px(METRICS.row_px)
        .pb(10.0)
        .gap(4.0)
        .center_y()
        .child(el().key("spacer").grow(1.0))
        .child(vocabulary)
        .children(fix)
}

/// Rules whose steps run instead of Every dictation's in the apps and
/// websites they name, each opening to show its steps.
fn some_apps(ui: &Ui, p: Paint, modes: &[DictationMode]) -> El {
    let mut rows: Vec<CardRow> = Vec::new();
    for (index, mode) in modes.iter().enumerate() {
        let steps = steps(ui, mode);
        rows.push(app_row(ui, p, index, mode, &steps).into());
        let open = ui.output.expanded == Some(index);
        rows.push(folding(
            RULE_STEPS.get(index).copied().unwrap_or("rule-steps"),
            steps
                .iter()
                .filter(|_| open)
                .enumerate()
                .map(|(step, item)| {
                    nested(step_row(p, &format!("rule{index}-step{step}"), step, item))
                }),
        ));
    }
    labeled(
        p,
        "some-apps",
        tr("In some apps"),
        tr("Used there instead"),
        rows,
    )
}

fn app_row(ui: &Ui, p: Paint, index: usize, mode: &DictationMode, steps: &[Step]) -> El {
    let c = &p.k.c;
    let places: Vec<&str> = mode
        .applications
        .iter()
        .chain(&mode.browser_hosts)
        .map(String::as_str)
        .collect();
    let title = if places.is_empty() {
        mode.name.clone()
    } else {
        places.join(", ")
    };
    let summary = if steps.is_empty() {
        tr("Pastes your words as Hex heard them").to_string()
    } else {
        tr_fill(
            "Only: {}",
            &steps
                .iter()
                .map(|step| step.title.as_str())
                .collect::<Vec<_>>()
                .join(" · "),
        )
    };
    let icon = mode
        .applications
        .first()
        .and_then(|name| ui.modes.named_icon(name))
        .map_or_else(
            || monogram(p, places.first().copied().unwrap_or(&mode.name), APP_ICON),
            |icon| application_icon("icon", &icon, APP_ICON),
        );
    let open = ui.output.expanded == Some(index);
    let chevron = if open {
        p.k.glyph.chevron_down
    } else {
        &rune_theme_opencode::icons::CHEVRON_RIGHT
    };
    row()
        .key(format!("rule{index}"))
        .role("button")
        .label(title.clone())
        .focusable(true)
        .focus_ring(2.0, -2.0, c.border_focus)
        .min_h(METRICS.row_h_described)
        .px(METRICS.row_px)
        .py(8.0)
        .center_y()
        .radius(p.k.radius.lg)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(move |ui: &mut Ui| {
            ui.output.expanded = if ui.output.expanded == Some(index) {
                None
            } else {
                Some(index)
            };
        })
        .child(lead_mark(icon))
        .child(
            col()
                .key("copy")
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    text(title)
                        .key("title")
                        .font(p.k.ty.ui)
                        .color(p.text())
                        .truncate(),
                )
                .child(
                    text(summary)
                        .key("summary")
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .truncate(),
                ),
        )
        .child(
            rune::icon(chevron, 16.0)
                .key("chevron")
                .color(c.icon_muted)
                .ml(TRAIL_GAP)
                // The glyph, not its box, ends where the rows' controls do.
                .mr(-CHEVRON_HANG),
        )
}

// ---------------------------------------------------------------------------
// Actions

fn open_settings_file(ui: &mut Ui) {
    if !ui.live() {
        return;
    }
    let opened = crate::app_settings::path()
        .and_then(|path| crate::desktop::opencode_catalog::open_url(&path.display().to_string()));
    if let Err(error) = opened {
        ui.error = Some(format!("{error:#}"));
    }
}

/// Allows the config whose files hash to `hash` to use `fetch` and
/// programs, from the next transformation on.
fn allow_config(ui: &mut Ui, hash: &str) {
    if ui.live()
        && let Err(error) = crate::personal_commands::approve_config(hash)
    {
        ui.error = Some(format!("{error:#}"));
        return;
    }
    ui.modes.approved = Some(hash.into());
}

/// Fix this: copies the agent prompt naming the Try sentence and what Hex
/// pastes for it (Labs › Fix results in Output).
fn fix_this(ui: &mut Ui, tx: &mut Tx) {
    if !ui.settings.labs.output_fixes {
        return;
    }
    let trial = ui.output.trial.text.trim().to_string();
    if trial.is_empty() {
        return;
    }
    let result = preview(&ui.settings.dictation_processing.default_mode, &trial);
    tx.copy(agent_prompt(Some((&trial, &result))));
    ui.output.prompt_copied = true;
    ui.output.fix_copied = Some(trial);
}

/// What Edit with agent copies: where the steps live, their shape, the
/// built-in ones, and how to change them while Hex runs, so any coding
/// agent can do it. With `fix`, a sentence and what Hex pastes for it,
/// it ends asking for the right result.
fn agent_prompt(fix: Option<(&str, &str)>) -> String {
    let want = match fix {
        Some((said, pasted)) => {
            format!("When I say \"{said}\", Hex pastes \"{pasted}\". It should paste: ")
        }
        None => String::new(),
    };
    let path = crate::app_settings::path().map_or_else(
        |_| "Hex's settings.json".into(),
        |path| path.display().to_string(),
    );
    let builtins = crate::personal_commands::builtin_transformation_ids()
        .map(|id| format!("\"{id}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "I use Hex for dictation. Change what it does to my words before it pastes them.\n\
         \n\
         The steps live in {path} under `dictation_processing`:\n\
         - `default_mode` runs on every dictation, in this order: `replacements` (a \
         list of {{\"matched_phrase\", \"output\"}}), then `post_processing` (an \
         optional AI rewrite), then `transformations` (ids, in order).\n\
         - `modes` are rules for some apps: each names `applications` (app names) or \
         `browser_hosts` (sites). There, `default_mode`'s replacements run first, then \
         the mode's own `replacements`, `post_processing`, and `transformations` \
         instead of `default_mode`'s.\n\
         \n\
         `post_processing` rewrites the text with a model through OpenCode: \
         {{\"enabled\": true, \"prompt\": \"<how to rewrite>\", \"model\": \
         \"<provider/model>\", \"deadline_seconds\": 30}}. Leave `model` out and Hex \
         picks a fast one you have connected; set it only if I ask for a particular \
         model (`opencode2 models` lists them). \
         If the rewrite fails or runs past the deadline, Hex pastes the text without it.\n\
         \n\
         Built-in transformations: {builtins}. Others are functions in ~/.config/hex/hex.config.ts \
         (run `hex commands init` for its typings; the API, including fetch and \
         node:child_process, is documented at {TRANSFORMS_DOCS}).\n\
         \n\
         Names Hex should know (people, products, projects) go in a vocabulary, not in \
         replacements. Hex hears them better and the AI rewrite spells them right. The \
         shared list covers every app: `hex vocabulary add <term> --sounds-like a,b` \
         (and `list`, `remove`). A mode can add its own in `vocabulary`, a list of \
         terms (\"Rune\") or {{\"term\", \"sounds_like\": [...]}} for words it's often \
         heard as. Use replacements for fixed swaps and deletions, such as a word to an \
         emoji or dropping \"um\".\n\
         \n\
         Read the current value with `hex settings get dictation_processing`, then \
         change it with `hex settings set dictation_processing.default_mode '<json>'` \
         (or `dictation_processing.modes`), which Hex applies at once. Don't edit the \
         file while Hex runs.\n\
         \n\
         What I want: {want}"
    )
}

// ---------------------------------------------------------------------------
// Fixture

/// Every dictation corrects words, lowercases, and drops the final period,
/// then a script; chat apps add one more step.
pub(super) fn fixture(ui: &mut Ui) {
    use crate::dictation::text_replacements::TextReplacement;
    use crate::personal_commands::StatusTransformation;
    super::modes::fixture(ui);
    let pair = |phrase: &str, output: &str| TextReplacement {
        matched_phrase: phrase.into(),
        output: output.into(),
    };
    let global = &mut ui.settings.dictation_processing.default_mode;
    global.replacements = vec![
        pair("open code", "OpenCode"),
        pair("hex app", "Hex"),
        pair("um", ""),
    ];
    global.transformations = vec![
        "lowercase".into(),
        "no-trailing-punctuation".into(),
        "smart-quotes".into(),
    ];
    ui.modes.status.transformations.push(StatusTransformation {
        id: "smart-quotes".into(),
        name: "Smart quotes".into(),
        description: Some("Curly quotes around quoted words".into()),
    });
    let modes = &mut ui.settings.dictation_processing.modes;
    modes[0].post_processing.enabled = false;
    modes[0].transformations = vec!["smart-punctuation".into()];
    modes[1].applications = vec!["WezTerm".into(), "Zed".into()];
    modes[1].replacements = vec![pair("dash dash", "--")];
    ui.output.trial = TextEdit::new("Um, open code shipped the hex app today.".to_string());
}

/// The fixture with a config asking to fetch and run programs.
pub(super) fn trust_fixture(ui: &mut Ui) {
    fixture(ui);
    ui.modes.status.permissions = Some(crate::personal_commands::Permissions {
        hash: "0".repeat(64),
        fetch: true,
        exec: true,
        hosts: vec!["localhost".into()],
        programs: vec!["pandoc".into(), "say".into()],
        partial: false,
    });
    ui.pane = super::Pane::Output;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_transformation_has_a_step_name() {
        for id in crate::personal_commands::builtin_transformation_ids() {
            assert!(builtin(id).is_some(), "{id:?} has no step name");
        }
    }

    #[test]
    fn the_preview_runs_corrections_then_built_in_steps_in_order() {
        let mode = DictationMode {
            replacements: vec![crate::dictation::text_replacements::TextReplacement {
                matched_phrase: "open code".into(),
                output: "OpenCode".into(),
            }],
            transformations: vec![
                "lowercase".into(),
                "a-script".into(),
                "no-trailing-punctuation".into(),
            ],
            ..DictationMode::default()
        };
        assert_eq!(preview(&mode, "Open code shipped."), "opencode shipped");
    }

    #[test]
    fn fix_this_ends_edit_with_agents_prompt_with_the_sentence_and_its_result() {
        let plain = agent_prompt(None);
        assert!(plain.ends_with("What I want: "));
        let fix = agent_prompt(Some(("open code shipped", "opencode shipped")));
        assert!(fix.starts_with(plain.as_str()));
        assert!(fix.ends_with(
            "What I want: When I say \"open code shipped\", Hex pastes \"opencode shipped\". It should paste: "
        ));
    }
}
