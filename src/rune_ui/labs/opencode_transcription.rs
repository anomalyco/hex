//! Labs › Transcribe with OpenCode's card while on: its speech model picker
//! loaded off the UI thread from OpenCode's `/api/model?types=transcription`,
//! unavailable notices when OpenCode isn't running or fails, and the reminder
//! that recordings leave this computer.

use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;
use std::time::Instant;

use rune::{El, col, row, text};
use rune_kit::{Placement, Select, SelectAppearance};

use super::super::controls::{self, ButtonKind, DESCRIPTION, Paint, button};
use super::super::settings::toggle_menu;
use super::super::{Menu, Ui};
use crate::app_settings::REMOTE_KIND_OPENCODE;
use crate::desktop::i18n::{tr, tr_fill};
use crate::desktop::opencode_catalog::{
    OPENCODE_RETRY_INTERVAL, OpenCodeFeature, UnavailableState, bounded_opencode_error,
    open_opencode_docs, provider_label, unavailable_copy,
};
use crate::transcription::opencode_remote::{RemoteModel, list_models};

const MENU: Menu = Menu::Pick("remote-transcription-model");
const KEY: &str = "remote-transcription-model";
const SELECT_WIDTH: f32 = 240.0;
const MENU_WIDTH: f32 = 260.0;

pub(in crate::rune_ui) enum CatalogState {
    Loading,
    Loaded(Vec<RemoteModel>),
    NotRunning,
    Failed(String),
}

pub(in crate::rune_ui) struct State {
    state: CatalogState,
    receiver: Option<Receiver<CatalogState>>,
    retry_at: Option<Instant>,
    menu_was_open: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            state: CatalogState::Loading,
            receiver: None,
            retry_at: None,
            menu_was_open: false,
        }
    }
}

impl State {
    fn start_load(&mut self) {
        self.retry_at = Some(Instant::now() + OPENCODE_RETRY_INTERVAL);
        let (sender, receiver) = sync_channel(1);
        thread::spawn(move || {
            let state = match list_models() {
                Ok(Some(models)) => CatalogState::Loaded(models),
                Ok(None) => CatalogState::NotRunning,
                Err(error) => {
                    let error = bounded_opencode_error(&error.to_string());
                    tracing::warn!(%error, "could not load OpenCode transcription models");
                    CatalogState::Failed(error)
                }
            };
            let _ = sender.send(state);
        });
        self.receiver = Some(receiver);
    }

    pub(super) fn reload(&mut self) {
        if self.receiver.is_some() {
            return;
        }
        self.state = CatalogState::Loading;
        self.start_load();
    }

    fn poll_inner(&mut self, wanted: bool, menu_open: bool) -> bool {
        let opened = menu_open && !self.menu_was_open;
        self.menu_was_open = menu_open;
        if wanted && opened && self.receiver.is_none() {
            self.start_load();
        }
        if let Some(receiver) = &self.receiver {
            let Ok(state) = receiver.try_recv() else {
                return false;
            };
            self.state = state;
            self.receiver = None;
            return true;
        }
        let due = match self.retry_at {
            None => true,
            Some(at) => matches!(self.state, CatalogState::NotRunning) && Instant::now() >= at,
        };
        if wanted && due {
            self.start_load();
        }
        false
    }

    pub(in crate::rune_ui) fn fixture_loaded() -> Self {
        let model = |provider: &str, id: &str, name: &str| RemoteModel {
            provider_id: provider.into(),
            id: id.into(),
            name: name.into(),
            key: format!("{provider}/{id}"),
        };
        Self {
            state: CatalogState::Loaded(vec![
                model(
                    "opencode",
                    "whisper-large-v3-turbo",
                    "Whisper Large v3 Turbo",
                ),
                model("opencode", "whisper-large-v3", "Whisper 3 Large"),
                model("opencode", "gpt-transcribe", "GPT-Transcribe"),
                model("opencode", "gemini-transcribe-1", "Gemini Transcribe 1"),
            ]),
            retry_at: Some(Instant::now() + OPENCODE_RETRY_INTERVAL),
            ..Self::default()
        }
    }

    pub(in crate::rune_ui) fn fixture_not_running() -> Self {
        Self {
            state: CatalogState::NotRunning,
            retry_at: Some(Instant::now() + OPENCODE_RETRY_INTERVAL),
            ..Self::default()
        }
    }
}

/// Polls the background transcription-model catalog load while Labs ›
/// Transcribe with OpenCode is open and turned on.
pub(in crate::rune_ui) fn poll(ui: &mut Ui) -> bool {
    let wanted =
        ui.live() && ui.labs_open && ui.settings.labs.remote_transcription && ui.is_on_screen();
    let menu_open = ui.open == Some(MENU);
    ui.lab_store
        .remote_transcription
        .poll_inner(wanted, menu_open)
}

pub(super) fn body(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let mut body = col().key("remote-transcription").gap(8.0);
    match &ui.lab_store.remote_transcription.state {
        CatalogState::Loading => {
            body = body.child(unavailable_panel(p, UnavailableState::Loading));
        }
        CatalogState::NotRunning => {
            body = body.child(unavailable_panel(p, UnavailableState::NotRunning));
        }
        CatalogState::Failed(error) => {
            body = body.child(unavailable_panel(p, UnavailableState::Failed(error)));
        }
        CatalogState::Loaded(models) => {
            body = body.child(loaded_controls(ui, p, models, layer));
        }
    }
    body.child(
        text(tr("Recordings leave this computer while this is on."))
            .key("remote-transcription-warning")
            .font(DESCRIPTION)
            .color(p.muted())
            .wrap(),
    )
}

fn unavailable_panel(p: Paint, state: UnavailableState<'_>) -> El {
    let copy = unavailable_copy(state, OpenCodeFeature::Transcription);
    let mut actions = row().key("actions").gap(8.0);
    if copy.can_retry {
        actions = actions.child(button(
            p,
            "retry-remote-opencode",
            copy.retry_label,
            ButtonKind::Secondary,
            |ui: &mut Ui, _| ui.lab_store.remote_transcription.reload(),
        ));
    }
    if copy.can_open_setup {
        actions = actions.child(button(
            p,
            "open-remote-opencode-setup",
            tr("Open OpenCode setup"),
            ButtonKind::Secondary,
            |_: &mut Ui, _| open_opencode_docs(),
        ));
    }
    let description = copy
        .error
        .clone()
        .unwrap_or_else(|| copy.description.to_owned());
    let color = if copy.error.is_some() {
        p.danger()
    } else {
        p.muted()
    };
    col()
        .key("remote-opencode-unavailable")
        .gap(6.0)
        .child(
            text(copy.title)
                .key("title")
                .font(p.k.ty.ui_medium)
                .color(p.text()),
        )
        .child(
            text(description)
                .key("description")
                .font(DESCRIPTION)
                .color(color)
                .wrap(),
        )
        .child(actions)
}

fn loaded_controls(ui: &Ui, p: Paint, models: &[RemoteModel], layer: &mut Vec<El>) -> El {
    let saved = ui.settings.remote.opencode_model();
    if models.is_empty() {
        let mut block = col().key("remote-models-empty").gap(6.0).child(
            row()
                .key("empty-row")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("No speech models available in OpenCode."))
                        .key("empty-copy")
                        .font(DESCRIPTION)
                        .color(p.muted()),
                )
                .child(button(
                    p,
                    "refresh-remote-models",
                    tr("Refresh"),
                    ButtonKind::Secondary,
                    |ui: &mut Ui, _| ui.lab_store.remote_transcription.reload(),
                )),
        );
        if let Some(saved) = saved {
            block = block.child(
                text(tr_fill("{} (unavailable)", saved))
                    .key("saved-unavailable")
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
            );
        }
        return block;
    }

    let (choices, missing_saved) = build_choices(models, saved);
    let labels: Vec<String> = choices.iter().map(|(_, label)| label.clone()).collect();
    let selected = choices
        .iter()
        .position(|(key, _)| key.as_deref() == saved)
        .unwrap_or(0);
    let current = labels.get(selected).cloned().unwrap_or_default();
    let open = ui.open == Some(MENU);
    let select = Select::new(KEY, &labels)
        .appearance(SelectAppearance::Field)
        .width(SELECT_WIDTH)
        .current(Some(current.as_str()))
        .open(open)
        .placement(Placement::BottomStart)
        .menu_width(MENU_WIDTH)
        .on_close(|ui: &mut Ui| ui.open = None)
        .on_choose(move |ui: &mut Ui, value: &str, _: &mut rune::Tx| {
            ui.open = None;
            if let Some((key, _)) = choices.iter().find(|(_, label)| label == value) {
                let key = key.clone();
                ui.update(|settings| match key {
                    Some(model) => {
                        settings.remote.kind = Some(REMOTE_KIND_OPENCODE.to_owned());
                        settings.remote.model = model;
                    }
                    None => {
                        settings.remote.model.clear();
                    }
                });
            }
        })
        .build(p.k, layer)
        .on_press(controls::revealing_press(
            open,
            format!("{KEY}-content"),
            Some(format!("option{selected}")),
            |ui: &mut Ui| toggle_menu(ui, MENU),
        ))
        .label(tr("Speech model"))
        .a11y_value(current);

    let mut block = col().key("remote-model-picker").gap(6.0).child(
        row()
            .key("remote-model-row")
            .gap(8.0)
            .center_y()
            .flex_wrap()
            .child(
                text(tr("Speech model"))
                    .key("label")
                    .font(DESCRIPTION)
                    .color(p.muted()),
            )
            .child(select)
            .child(button(
                p,
                "refresh-remote-models",
                tr("Refresh"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| ui.lab_store.remote_transcription.reload(),
            )),
    );
    if missing_saved {
        block = block.child(
            text(tr(
                "The saved model isn't offered by OpenCode right now. Hex will transcribe on this computer instead.",
            ))
            .key("remote-model-unavailable")
            .font(DESCRIPTION)
            .color(p.muted())
            .wrap(),
        );
    }
    block
}

fn build_choices(
    models: &[RemoteModel],
    saved: Option<&str>,
) -> (Vec<(Option<String>, String)>, bool) {
    let mut choices = vec![(None, tr("None (on-device)").to_owned())];
    for model in models {
        let duplicate_name = models
            .iter()
            .filter(|other| other.name == model.name)
            .count()
            > 1;
        let label = if !duplicate_name && model.provider_id.eq_ignore_ascii_case("opencode") {
            model.name.clone()
        } else {
            format!("{} ({})", model.name, provider_label(&model.provider_id))
        };
        choices.push((Some(model.key.clone()), label));
    }
    let missing_saved = if let Some(saved) = saved
        && !models.iter().any(|model| model.key == saved)
    {
        choices.push((Some(saved.to_owned()), tr_fill("{} (unavailable)", saved)));
        true
    } else {
        false
    };
    (choices, missing_saved)
}
