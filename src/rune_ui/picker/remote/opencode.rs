//! Remote Dictation's local OpenCode tab: service status, catalog selection,
//! and its own state so switching tabs preserves both catalogs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use rune::{El, Tx};

use super::super::super::Ui;
use super::super::super::controls::{self, Paint};
use super::card::{self, remote_row_lines};
use super::model_rows;
use super::selection::ModelSlot;
use crate::app_settings::{
    RemoteTranscriptionBackend, backend_allowed_under, remote_dictation_available,
};
use crate::console::{RemoteModel, RemoteModelApi};
use crate::desktop::i18n::tr;
use crate::policy::Policy;
use crate::transcription::remote::opencode::{CatalogError, fetch_catalog};

#[derive(Default)]
pub(in crate::rune_ui) enum Catalog {
    #[default]
    Unknown,
    Loading,
    NotRunning,
    Outdated,
    Failed(String),
    Ready(Vec<RemoteModel>),
}

#[derive(Default)]
pub(in crate::rune_ui) struct State {
    pub(in crate::rune_ui) catalog: Catalog,
    events: Option<Receiver<Event>>,
    sender: Option<Sender<Event>>,
    cancel: Option<Arc<AtomicBool>>,
    generation: u64,
    pub(super) suppress_default: bool,
}

enum Event {
    Catalog {
        generation: u64,
        result: Result<Vec<RemoteModel>, CatalogError>,
    },
}

/// The selected OpenCode model's API and image capability from the loaded
/// catalog or the persisted selection.
pub(super) fn effective_caps(ui: &Ui) -> Option<(RemoteModelApi, bool)> {
    let saved = &ui.settings.remote_transcription.opencode;
    if saved.model_id.is_empty() {
        return None;
    }
    if let Catalog::Ready(models) = &ui.picker.remote.opencode.catalog
        && let Some(model) = models
            .iter()
            .find(|model| model.matches(&saved.provider_key, &saved.model_id))
    {
        return Some((model.api, model.image_input));
    }
    Some((saved.api, saved.effective_image_input()))
}

fn cancel_previous(state: &mut State) {
    if let Some(cancel) = state.cancel.take() {
        cancel.store(true, Ordering::Release);
    }
    state.generation = state.generation.wrapping_add(1);
    state.events = None;
    state.sender = None;
    if matches!(state.catalog, Catalog::Loading) {
        state.catalog = Catalog::Unknown;
    }
}

pub(super) fn deactivate(ui: &mut Ui) {
    cancel_previous(&mut ui.picker.remote.opencode);
}

fn refresh(ui: &mut Ui) {
    if !ui.live() || !remote_dictation_available(&ui.settings) {
        return;
    }
    let state = &mut ui.picker.remote.opencode;
    cancel_previous(state);
    let generation = state.generation;
    let cancel = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel();
    state.events = Some(receiver);
    state.sender = Some(sender.clone());
    state.cancel = Some(cancel.clone());
    state.catalog = Catalog::Loading;
    let spawned = std::thread::Builder::new()
        .name("hex-opencode-ui".into())
        .spawn(move || {
            let result = fetch_catalog(cancel.as_ref());
            let _ = sender.send(Event::Catalog { generation, result });
        });
    if let Err(error) = spawned {
        let state = &mut ui.picker.remote.opencode;
        state.events = None;
        state.sender = None;
        state.cancel = None;
        state.catalog = Catalog::Failed(error.to_string());
    }
}

pub(super) fn poll(ui: &mut Ui, tx: &mut Tx) -> bool {
    if !remote_dictation_available(&ui.settings) {
        let state = &ui.picker.remote.opencode;
        if state.events.is_some() || state.cancel.is_some() {
            deactivate(ui);
            return true;
        }
        return false;
    }
    if ui.settings.remote_transcription.backend != RemoteTranscriptionBackend::Opencode {
        let state = &ui.picker.remote.opencode;
        if state.events.is_some() || state.cancel.is_some() {
            cancel_previous(&mut ui.picker.remote.opencode);
            return true;
        }
        return false;
    }
    let mut changed = false;
    loop {
        let event = {
            let state = &ui.picker.remote.opencode;
            match state.events.as_ref().map(Receiver::try_recv) {
                Some(Ok(event)) => Some(event),
                Some(Err(TryRecvError::Empty)) | None => None,
                Some(Err(TryRecvError::Disconnected)) => {
                    let state = &mut ui.picker.remote.opencode;
                    state.events = None;
                    state.sender = None;
                    state.cancel = None;
                    if matches!(state.catalog, Catalog::Loading) {
                        state.catalog = Catalog::Unknown;
                    }
                    changed = true;
                    None
                }
            }
        };
        let Some(event) = event else { break };
        let Event::Catalog { generation, result } = event;
        if generation != ui.picker.remote.opencode.generation {
            continue;
        }
        changed = true;
        let state = &mut ui.picker.remote.opencode;
        state.events = None;
        state.sender = None;
        state.cancel = None;
        match result {
            Ok(models) => {
                super::selection::reconcile_catalog(ui, ModelSlot::Opencode, &models);
                ui.picker.remote.opencode.catalog = Catalog::Ready(models);
            }
            Err(error) => {
                ui.picker.remote.opencode.catalog = match error {
                    CatalogError::NotRunning => Catalog::NotRunning,
                    CatalogError::Outdated => Catalog::Outdated,
                    CatalogError::Locked | CatalogError::Failed(_) => {
                        Catalog::Failed(error.message())
                    }
                };
            }
        }
    }
    if ui.live()
        && remote_dictation_available(&ui.settings)
        && ui.settings.remote_transcription.backend == RemoteTranscriptionBackend::Opencode
        && matches!(ui.picker.remote.opencode.catalog, Catalog::Unknown)
    {
        refresh(ui);
        changed = true;
    }
    if ui.picker.remote.opencode.events.is_some() {
        tx.wake_after(Duration::from_millis(250));
    }
    changed
}

/// The merged OpenCode tab: its Local | Remote server switch, then the active
/// server's connection rows, model picker, and variant row.
pub(super) fn tab_rows(
    ui: &Ui,
    p: Paint,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    if !backend_allowed_under(RemoteTranscriptionBackend::Opencode, Policy::current()) {
        return vec![card::locked_note(p, "opencode-locked")];
    }
    let remote =
        ui.settings.remote_transcription.backend == RemoteTranscriptionBackend::OpencodeRemote;
    let server = controls::segmented_tx(
        p,
        "opencode-server",
        tr("Server"),
        &[tr("Local"), tr("Remote")],
        if remote { 1 } else { 0 },
        move |ui: &mut Ui, index: usize, tx: &mut Tx| {
            super::switch_opencode_mode(ui, tx, index == 1);
        },
    );
    let mut tab = vec![card::remote_row(
        p,
        "opencode-server-row",
        tr("Server"),
        None,
        server,
    )];
    tab.extend(if remote {
        super::opencode_remote::rows(ui, p, max_trigger, max_menu, layer)
    } else {
        rows(ui, p, max_trigger, max_menu, layer)
    });
    tab
}

pub(super) fn rows(
    ui: &Ui,
    p: Paint,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let state = &ui.picker.remote.opencode;
    let loading = matches!(state.catalog, Catalog::Loading) || state.events.is_some();
    let mut lines: Vec<(&'static str, String, rune::Color)> = Vec::new();
    match &state.catalog {
        Catalog::Unknown => lines.push(("status", tr("Checking…").to_owned(), p.muted())),
        Catalog::Loading => lines.push(("status", tr("Loading models…").to_owned(), p.muted())),
        Catalog::Ready(_) => lines.push(("status", tr("Connected").to_owned(), p.muted())),
        Catalog::NotRunning => {
            lines.push((
                "status",
                tr("OpenCode is not running").to_owned(),
                p.muted(),
            ));
            lines.push((
                "opencode-hint",
                tr("Start OpenCode to use its configured models.").to_owned(),
                p.muted(),
            ));
        }
        Catalog::Outdated => lines.push((
            "status",
            tr("Update OpenCode to use remote dictation").to_owned(),
            p.muted(),
        )),
        Catalog::Failed(error) => lines.push(("status", error.clone(), p.muted())),
    }
    let refresh_button = card::row_button_enabled(
        p,
        "opencode-refresh",
        tr("Refresh"),
        controls::ButtonKind::Secondary,
        !loading && ui.live(),
        |ui, _| refresh(ui),
    );
    let mut rows = vec![remote_row_lines(
        p,
        "opencode-status",
        tr("Status"),
        lines,
        refresh_button,
    )];
    let Catalog::Ready(models) = &state.catalog else {
        return rows;
    };
    if models.is_empty() {
        rows.push(model_rows::empty_row(
            p,
            "opencode-empty",
            tr("No compatible OpenCode models are available"),
        ));
        return rows;
    }
    rows.extend(model_rows::controls(
        ui,
        p,
        ModelSlot::Opencode,
        max_trigger,
        max_menu,
        layer,
    ));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ready_opencode_catalog_picks_default_and_syncs_capabilities() {
        let mut settings = crate::app_settings::AppSettings::default();
        settings.labs.remote_dictation = true;
        settings.remote_transcription.backend = RemoteTranscriptionBackend::Opencode;
        let mut ui = Ui::with(settings, crate::rune_ui::Service::Fixture(Vec::new()));
        let models = vec![
            RemoteModel {
                provider_key: "opencode".into(),
                provider_name: "OpenCode".into(),
                model_id: "chat".into(),
                name: "Chat".into(),
                api: RemoteModelApi::Chat,
                image_input: true,
                variants: vec!["low".into(), "high".into()],
                cost: None,
            },
            RemoteModel {
                provider_key: "opencode".into(),
                provider_name: "OpenCode".into(),
                model_id: "asr".into(),
                name: "ASR".into(),
                api: RemoteModelApi::Transcription,
                image_input: false,
                variants: Vec::new(),
                cost: None,
            },
        ];
        let (sender, events) = std::sync::mpsc::channel();
        sender
            .send(Event::Catalog {
                generation: ui.picker.remote.opencode.generation,
                result: Ok(models),
            })
            .unwrap();
        ui.picker.remote.opencode.events = Some(events);
        ui.picker.remote.opencode.catalog = Catalog::Loading;
        poll(&mut ui, &mut rune::Tx::default());
        assert_eq!(
            ui.settings.remote_transcription.opencode.model_id, "chat",
            "default_model prefers a chat model"
        );
        assert_eq!(ui.settings.remote_transcription.opencode.variant, "low");
        assert_eq!(
            ui.settings.remote_transcription.opencode.image_input,
            Some(true)
        );
        assert!(!ui.picker.remote.opencode.suppress_default);
    }
}
