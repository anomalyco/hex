//! Labs › Transcribe meetings again in a meeting's detail: the ⋯ menu's
//! Transcribe again… and Restore previous transcript, the language row a
//! run starts from, and the run's progress, Cancel, and failure.

use rune_kit::{Select, SelectAppearance};

use super::*;
use crate::meeting::retranscribe::{Progress, Request};
use crate::transcription::models::{definition, language_name, menu_order};

/// The language chosen for meeting `id`'s next run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::rune_ui) struct Pending {
    pub(in crate::rune_ui) id: String,
    pub(in crate::rune_ui) language: String,
}

/// Whether the lab is on here.
fn offered(ui: &Ui) -> bool {
    ui.platform.caps.meetings && crate::labs::Feature::MeetingRetranscribe.on(&ui.settings)
}

fn running(meeting: &Meeting) -> bool {
    matches!(meeting.again, Some(Progress::Running { .. }))
}

/// The languages the dictation model offers a run, or `None` when it hears
/// the language itself.
fn choices(ui: &Ui) -> Option<Vec<&'static str>> {
    crate::meeting::retranscribe::choices_for(ui.settings.transcription.model)
        .map(|choices| menu_order(&choices))
}

/// Adds the ⋯ menu's items for `meeting`, counting them into `items`.
pub(super) fn menu_items(
    ui: &Ui,
    meeting: &Meeting,
    mut menu: KitMenu,
    items: &mut usize,
) -> KitMenu {
    // A failed meeting's saved audio can run again too, as its retry; only
    // a finished one has a transcript to restore.
    let finished = meeting.status == Status::Complete;
    if !offered(ui)
        || !(finished || meeting.status == Status::Failed)
        || meeting.notes_running
        || running(meeting)
    {
        return menu;
    }
    if meeting.has_saved_audio {
        let id = meeting.id.clone();
        menu = menu.item(
            MenuItem::new(tr("Transcribe again…")).on_select(move |ui: &mut Ui| {
                ui.open = None;
                choose(ui, id.clone());
            }),
        );
        *items += 1;
    }
    if finished && meeting.has_previous {
        let id = meeting.id.clone();
        menu = menu.item(MenuItem::new(tr("Restore previous transcript")).on_select(
            move |ui: &mut Ui| {
                ui.open = None;
                ask(
                    ui,
                    MeetingRequest::Retranscribe(Request::Restore(id.clone())),
                );
            },
        ));
        *items += 1;
    }
    menu
}

/// Transcribe again…: a model that takes a language waits for one, starting
/// at dictation's; any other runs at once.
fn choose(ui: &mut Ui, id: String) {
    let Some(choices) = choices(ui) else {
        start(ui, id, None);
        return;
    };
    let saved = &ui.settings.transcription.language;
    let language = if choices.contains(&saved.as_str()) {
        saved.clone()
    } else {
        choices
            .first()
            .map_or_else(String::new, |code| (*code).to_string())
    };
    ui.meetings.again = Some(Pending { id, language });
}

fn start(ui: &mut Ui, id: String, language: Option<String>) {
    ui.meetings.again = None;
    ask(
        ui,
        MeetingRequest::Retranscribe(Request::Start { id, language }),
    );
}

/// The language row, the run's progress, or its failure, for `meeting`.
pub(super) fn panel(ui: &Ui, p: Paint, meeting: &Meeting, layer: &mut Vec<El>) -> Option<El> {
    match &meeting.again {
        Some(Progress::Running { done_ms, total_ms }) => {
            Some(progress(p, meeting, *done_ms, *total_ms))
        }
        Some(Progress::Failed(error)) => {
            let id = meeting.id.clone();
            Some(dismissible_error_panel(
                p,
                "again-error",
                tr("Meeting could not be transcribed again."),
                error,
                move |ui: &mut Ui| {
                    ask(
                        ui,
                        MeetingRequest::Retranscribe(Request::Dismiss(id.clone())),
                    );
                },
            ))
        }
        None => ui
            .meetings
            .again
            .as_ref()
            .filter(|pending| pending.id == meeting.id && offered(ui))
            .map(|pending| language_row(ui, p, pending, meeting.status, layer)),
    }
}

fn progress(p: Paint, meeting: &Meeting, done_ms: u64, total_ms: u64) -> El {
    let percent = (done_ms * 100).checked_div(total_ms).unwrap_or(0).min(99);
    let id = meeting.id.clone();
    row()
        .key("again-running")
        .gap(8.0)
        .center_y()
        .child(Loader::new().build(p.k))
        .child(
            text(tr_fill("Transcribing again… {}%", &percent.to_string()))
                .key("again-progress")
                .font(DESCRIPTION)
                .color(p.faint())
                .grow(1.0),
        )
        .child(button(
            p,
            "again-cancel",
            tr("Cancel"),
            ButtonKind::Secondary,
            move |ui: &mut Ui, _| {
                ask(
                    ui,
                    MeetingRequest::Retranscribe(Request::Cancel(id.clone())),
                );
            },
        ))
}

/// The run's language, Transcribe, and Cancel, above what it replaces: a
/// finished meeting's transcript, kept as Previous, or nothing for a failed
/// meeting, which gets its first transcript and keeps its live chapters.
fn language_row(ui: &Ui, p: Paint, pending: &Pending, status: Status, layer: &mut Vec<El>) -> El {
    let choices = choices(ui).unwrap_or_default();
    let labels: Vec<&'static str> = choices.iter().copied().map(language_name).collect();
    let model = definition(ui.settings.transcription.model).name.clone();
    let current = tr_named(
        "{model} · Language: {language}",
        &[
            ("model", model.as_ref()),
            ("language", language_name(&pending.language)),
        ],
    );
    let open = ui.open == Some(Menu::MeetingAgainLanguage);
    let chosen = choices
        .iter()
        .position(|code| *code == pending.language)
        .map(|index| format!("option{index}"));
    let languages = Select::new("again-language", &labels)
        .appearance(SelectAppearance::Inline)
        .current(Some(&current))
        .open(open)
        .on_close(|ui: &mut Ui| ui.open = None)
        .on_choose(move |ui: &mut Ui, choice: &str, _: &mut Tx| {
            ui.open = None;
            if let Some(pending) = &mut ui.meetings.again
                && let Some(code) = choices
                    .iter()
                    .copied()
                    .find(|code| language_name(code) == choice)
            {
                pending.language = code.into();
            }
        })
        .build(p.k, layer)
        .on_press_tx(super::super::controls::revealing_press(
            open,
            "again-language-content".into(),
            chosen,
            |ui: &mut Ui| {
                ui.open = (ui.open != Some(Menu::MeetingAgainLanguage))
                    .then_some(Menu::MeetingAgainLanguage);
            },
        ))
        .label(tr("Language"))
        .a11y_value(current.clone());
    let id = pending.id.clone();
    let language = pending.language.clone();
    col()
        .key("again-pending")
        .gap(6.0)
        .child(
            row()
                .key("again-choose")
                .gap(8.0)
                .center_y()
                .child(languages)
                .child(button(
                    p,
                    "again-start",
                    tr("Transcribe"),
                    ButtonKind::Secondary,
                    move |ui: &mut Ui, _| start(ui, id.clone(), Some(language.clone())),
                ))
                .child(button(
                    p,
                    "again-dismiss",
                    tr("Cancel"),
                    ButtonKind::Secondary,
                    |ui: &mut Ui, _| ui.meetings.again = None,
                )),
        )
        .child(
            text(if status == Status::Failed {
                tr(
                    "Writes this meeting's first transcript from its saved audio. Its chapters are kept.",
                )
            } else {
                tr(
                    "Replaces the transcript, summary, and chapters. The current transcript is kept as Previous.",
                )
            })
            .key("again-note")
            .font(DESCRIPTION)
            .color(p.muted())
            .wrap(),
        )
}
