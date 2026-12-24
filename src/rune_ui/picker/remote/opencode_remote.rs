//! Remote Dictation's remote OpenCode tab: server URL, optional password,
//! connection status, catalog selection, and its own state so switching tabs
//! preserves Console, local OpenCode, and remote OpenCode catalogs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use rune::{El, TextEdit, Tx};

use super::super::super::Ui;
use super::super::super::controls::{self, Paint};
use super::card::{self, remote_row_lines};
use super::custom_fields::field_row;
use super::model_rows;
use super::selection::ModelSlot;
use crate::app_settings::{
    RemoteTranscriptionBackend, remote_dictation_available, valid_http_base_url,
};
use crate::console::{RemoteModel, RemoteModelApi};
use crate::desktop::i18n::tr;
use crate::transcription::remote::opencode::{CatalogError, CatalogResult, fetch_catalog_remote};
use crate::transcription::remote::secrets::{CustomSecrets, shared_secrets, update_shared_secrets};

const FIELD_W: f32 = 260.0;
const PLACEHOLDER_URL: &str = "http://127.0.0.1:49374";

#[derive(Default)]
pub(in crate::rune_ui) enum Catalog {
    #[default]
    Unknown,
    Loading,
    Outdated,
    Failed(String),
    Ready {
        models: Vec<RemoteModel>,
        version: Option<String>,
    },
}

#[derive(Default)]
pub(in crate::rune_ui) struct State {
    initialized: bool,
    pub(in crate::rune_ui) base_url: TextEdit,
    pub(in crate::rune_ui) password: TextEdit,
    pub(in crate::rune_ui) base_url_invalid: bool,
    pub(in crate::rune_ui) catalog: Catalog,
    mirror_base_url: String,
    mirror_password: String,
    secrets_loaded: bool,
    pub(super) secrets_error: Option<String>,
    secrets: Option<CustomSecrets>,
    events: Option<Receiver<Event>>,
    sender: Option<Sender<Event>>,
    cancel: Option<Arc<AtomicBool>>,
    generation: u64,
    catalog_url: Option<String>,
    auto_pending: bool,
    active: bool,
    pub(super) suppress_default: bool,
}

enum Event {
    Catalog {
        generation: u64,
        result: Result<CatalogResult, CatalogError>,
    },
}

/// The selected OpenCode remote model's API and image capability from the
/// loaded catalog or the persisted selection.
pub(super) fn effective_caps(ui: &Ui) -> Option<(RemoteModelApi, bool)> {
    let saved = &ui.settings.remote_transcription.opencode_remote;
    if saved.model_id.trim().is_empty() {
        return None;
    }
    if let Catalog::Ready { models, .. } = &ui.picker.remote.opencode_remote.catalog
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
    let state = &mut ui.picker.remote.opencode_remote;
    cancel_previous(state);
    state.active = false;
    state.auto_pending = true;
}

/// Whether entering the tab should fetch the saved valid URL once.
pub(super) fn due(state: &State, base_url: &str) -> bool {
    state.active
        && state.auto_pending
        && state.events.is_none()
        && matches!(state.catalog, Catalog::Unknown)
        && valid_http_base_url(base_url.trim())
}

fn refresh(ui: &mut Ui) {
    if !ui.live() || !remote_dictation_available(&ui.settings) {
        return;
    }
    let state = &mut ui.picker.remote.opencode_remote;
    let base_url = state.base_url.text.trim().to_owned();
    if base_url.is_empty() || !valid_http_base_url(&base_url) {
        return;
    }
    let password = state.password.text.clone();
    cancel_previous(state);
    let generation = state.generation;
    let cancel = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel();
    state.events = Some(receiver);
    state.sender = Some(sender.clone());
    state.cancel = Some(cancel.clone());
    state.catalog = Catalog::Loading;
    state.catalog_url = Some(base_url.clone());
    state.auto_pending = false;
    let spawned = std::thread::Builder::new()
        .name("hex-opencode-remote-ui".into())
        .spawn(move || {
            let result = fetch_catalog_remote(&base_url, &password, cancel.as_ref());
            let _ = sender.send(Event::Catalog { generation, result });
        });
    if let Err(error) = spawned {
        let state = &mut ui.picker.remote.opencode_remote;
        state.events = None;
        state.sender = None;
        state.cancel = None;
        state.catalog = Catalog::Failed(error.to_string());
    }
}

fn connected_status(version: Option<&str>) -> String {
    match version.map(str::trim).filter(|version| !version.is_empty()) {
        Some(version) => format!("{} · {}", tr("Connected"), version),
        None => tr("Connected").to_owned(),
    }
}

fn sync_state(state: &mut State, ui: &mut Ui) -> bool {
    let persisted = ui.settings.remote_transcription.opencode_remote.clone();
    let mut changed = false;
    if !state.initialized {
        state.base_url = TextEdit::new(persisted.base_url.clone());
        state.password = TextEdit::new(String::new());
        state.mirror_base_url = persisted.base_url.clone();
        state.mirror_password = String::new();
        state.initialized = true;
        state.auto_pending = true;
        changed = true;
    }
    if persisted.base_url != state.mirror_base_url {
        if state.base_url.text == state.mirror_base_url {
            state.base_url.text = persisted.base_url.clone();
        }
        state.mirror_base_url = persisted.base_url.clone();
        changed = true;
    }
    if state.base_url.text != state.mirror_base_url {
        state.mirror_base_url = state.base_url.text.clone();
        changed = true;
        let trimmed = state.base_url.text.trim().to_owned();
        if ui.settings.remote_transcription.opencode_remote.base_url != trimmed {
            ui.update(|settings| {
                settings.remote_transcription.opencode_remote.base_url = trimmed.clone();
            });
        }
        // Typing a URL validates and saves it, but never starts a request.
        state.auto_pending = false;
        if state
            .catalog_url
            .as_deref()
            .is_some_and(|loaded| loaded != trimmed)
            && !matches!(state.catalog, Catalog::Unknown)
        {
            cancel_previous(state);
            state.catalog = Catalog::Unknown;
            state.catalog_url = None;
        }
    }
    let trimmed = state.base_url.text.trim();
    let invalid = !trimmed.is_empty() && !valid_http_base_url(trimmed);
    if state.base_url_invalid != invalid {
        state.base_url_invalid = invalid;
        changed = true;
    }

    let active =
        ui.settings.remote_transcription.backend == RemoteTranscriptionBackend::OpencodeRemote;
    if !state.secrets_loaded && ui.live() && active && remote_dictation_available(&ui.settings) {
        match shared_secrets() {
            Ok(secrets) => {
                state.password = TextEdit::new(secrets.opencode_remote_password.clone());
                state.mirror_password = secrets.opencode_remote_password.clone();
                state.secrets = Some(secrets);
                state.secrets_error = None;
            }
            Err(error) => state.secrets_error = Some(error),
        }
        state.secrets_loaded = true;
        changed = true;
    }
    if state.password.text != state.mirror_password {
        let typed = state.password.text.clone();
        state.mirror_password = typed.clone();
        changed = true;
        if ui.live()
            && remote_dictation_available(&ui.settings)
            && state
                .secrets
                .as_ref()
                .is_some_and(|secrets| secrets.opencode_remote_password != typed)
        {
            match update_shared_secrets(|secrets| {
                secrets.opencode_remote_password = typed.clone();
            }) {
                Ok(updated) => {
                    state.secrets = Some(updated);
                    state.secrets_error = None;
                }
                Err(error) => state.secrets_error = Some(error),
            }
        }
    }
    changed
}

pub(super) fn sync(ui: &mut Ui) -> bool {
    let mut state = std::mem::take(&mut ui.picker.remote.opencode_remote);
    let changed = sync_state(&mut state, ui);
    ui.picker.remote.opencode_remote = state;
    changed
}

pub(super) fn poll(ui: &mut Ui, tx: &mut Tx) -> bool {
    if !remote_dictation_available(&ui.settings) {
        let state = &ui.picker.remote.opencode_remote;
        if state.events.is_some() || state.cancel.is_some() {
            deactivate(ui);
            return true;
        }
        return false;
    }
    if ui.settings.remote_transcription.backend != RemoteTranscriptionBackend::OpencodeRemote {
        let state = &mut ui.picker.remote.opencode_remote;
        let was_active = state.active;
        state.active = false;
        if state.events.is_some() || state.cancel.is_some() {
            cancel_previous(state);
            return true;
        }
        return was_active;
    }
    let mut changed = false;
    if !ui.picker.remote.opencode_remote.active {
        let state = &mut ui.picker.remote.opencode_remote;
        state.active = true;
        if matches!(state.catalog, Catalog::Unknown) {
            state.auto_pending = true;
        }
        changed = true;
    }
    loop {
        let event = {
            let state = &ui.picker.remote.opencode_remote;
            match state.events.as_ref().map(Receiver::try_recv) {
                Some(Ok(event)) => Some(event),
                Some(Err(TryRecvError::Empty)) | None => None,
                Some(Err(TryRecvError::Disconnected)) => {
                    let state = &mut ui.picker.remote.opencode_remote;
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
        if generation != ui.picker.remote.opencode_remote.generation {
            continue;
        }
        changed = true;
        let state = &mut ui.picker.remote.opencode_remote;
        state.events = None;
        state.sender = None;
        state.cancel = None;
        match result {
            Ok(result) => {
                super::selection::reconcile_catalog(
                    ui,
                    ModelSlot::OpencodeRemote,
                    &result.models,
                    false,
                );
                ui.picker.remote.opencode_remote.catalog = Catalog::Ready {
                    models: result.models,
                    version: result.version,
                };
            }
            Err(error) => {
                ui.picker.remote.opencode_remote.catalog = match error {
                    CatalogError::Outdated => Catalog::Outdated,
                    CatalogError::Locked | CatalogError::Failed(_) | CatalogError::NotRunning => {
                        Catalog::Failed(error.message())
                    }
                };
            }
        }
    }
    let should_refresh = {
        let state = &ui.picker.remote.opencode_remote;
        ui.live()
            && remote_dictation_available(&ui.settings)
            && due(state, state.base_url.text.trim())
    };
    if should_refresh {
        ui.picker.remote.opencode_remote.auto_pending = false;
        refresh(ui);
        changed = true;
    }
    if ui.picker.remote.opencode_remote.events.is_some() {
        tx.wake_after(Duration::from_millis(250));
    }
    changed
}

pub(super) fn rows(
    ui: &Ui,
    p: Paint,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let state = &ui.picker.remote.opencode_remote;
    let base_url = state.base_url.text.trim();
    let valid = !base_url.is_empty() && valid_http_base_url(base_url);
    let url_input = rune_kit::TextInput::new(&state.base_url)
        .label(tr("Server URL"))
        .placeholder(PLACEHOLDER_URL)
        .width(Some(FIELD_W))
        .invalid(state.base_url_invalid)
        .on_edit(|ui: &mut Ui| &mut ui.picker.remote.opencode_remote.base_url)
        .build(p.k)
        .key("opencode-remote-base-url");
    let mut rows = vec![field_row(
        p,
        "opencode-remote-base-url-row",
        tr("Server URL"),
        url_input,
        state.base_url_invalid.then(|| {
            (
                "opencode-remote-base-url-error",
                tr("Enter a valid http:// or https:// URL").to_owned(),
            )
        }),
    )];
    let password = rune_kit::TextInput::new(&state.password)
        .secure()
        .label(tr("Password"))
        .placeholder(tr("Optional password or token"))
        .width(Some(FIELD_W))
        .on_edit(|ui: &mut Ui| &mut ui.picker.remote.opencode_remote.password)
        .build(p.k)
        .key("opencode-remote-password");
    rows.push(field_row(
        p,
        "opencode-remote-password-row",
        tr("Password"),
        password,
        state
            .secrets_error
            .as_ref()
            .map(|error| ("opencode-remote-secrets-error", error.clone())),
    ));

    let (status, color) = if !valid {
        (tr("Enter a server URL").to_owned(), p.muted())
    } else {
        match &state.catalog {
            Catalog::Unknown => (tr("Checking…").to_owned(), p.muted()),
            Catalog::Loading => (tr("Loading models…").to_owned(), p.muted()),
            Catalog::Outdated => (
                tr("Update OpenCode to use remote dictation").to_owned(),
                p.muted(),
            ),
            Catalog::Failed(error) => (error.clone(), p.danger()),
            Catalog::Ready { version, .. } => (connected_status(version.as_deref()), p.muted()),
        }
    };
    let loading = matches!(state.catalog, Catalog::Loading) || state.events.is_some();
    let refresh_button = card::row_button_enabled(
        p,
        "opencode-remote-refresh",
        tr("Refresh"),
        controls::ButtonKind::Secondary,
        valid && !loading && ui.live(),
        |ui, _| refresh(ui),
    );
    rows.push(remote_row_lines(
        p,
        "opencode-remote-status",
        tr("Status"),
        vec![("status", status, color)],
        refresh_button,
    ));
    let Catalog::Ready { models, .. } = &state.catalog else {
        return rows;
    };
    if !valid {
        return rows;
    }
    if models.is_empty() {
        rows.push(model_rows::empty_row(
            p,
            "opencode-remote-empty",
            tr("No compatible OpenCode models are available"),
        ));
        return rows;
    }
    rows.extend(model_rows::controls(
        ui,
        p,
        ModelSlot::OpencodeRemote,
        max_trigger,
        max_menu,
        layer,
    ));
    rows
}

pub(super) fn fixture_state(
    base_url: &str,
    models: Vec<RemoteModel>,
    version: Option<String>,
) -> State {
    State {
        initialized: true,
        base_url: TextEdit::new(base_url.to_owned()),
        mirror_base_url: base_url.to_owned(),
        catalog: Catalog::Ready { models, version },
        ..State::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_a_url_validates_saves_without_starting_a_fetch() {
        let mut settings = crate::app_settings::AppSettings::default();
        settings.labs.remote_dictation = true;
        settings.remote_transcription.backend = RemoteTranscriptionBackend::OpencodeRemote;
        let mut ui = Ui::with(settings, crate::rune_ui::Service::Fixture(Vec::new()));
        assert!(sync(&mut ui));
        assert!(!ui.picker.remote.opencode_remote.base_url_invalid);
        ui.picker.remote.opencode_remote.base_url = TextEdit::new("  ftp://bad  ");
        assert!(sync(&mut ui));
        assert_eq!(
            ui.settings.remote_transcription.opencode_remote.base_url,
            "ftp://bad"
        );
        assert!(ui.picker.remote.opencode_remote.base_url_invalid);
        assert!(ui.picker.remote.opencode_remote.events.is_none());
        assert!(ui.picker.remote.opencode_remote.cancel.is_none());
        assert!(!ui.picker.remote.opencode_remote.secrets_loaded);
        assert!(ui.picker.remote.opencode_remote.secrets.is_none());
        ui.picker.remote.opencode_remote.base_url = TextEdit::new(" http://localhost:49374 ");
        assert!(sync(&mut ui));
        assert!(!ui.picker.remote.opencode_remote.base_url_invalid);
        assert_eq!(
            ui.settings.remote_transcription.opencode_remote.base_url,
            "http://localhost:49374"
        );
        assert!(ui.picker.remote.opencode_remote.events.is_none());
        assert!(!ui.picker.remote.opencode_remote.auto_pending);
    }

    #[test]
    fn a_ready_remote_catalog_picks_default_and_syncs_capabilities() {
        let mut settings = crate::app_settings::AppSettings::default();
        settings.labs.remote_dictation = true;
        settings.remote_transcription.backend = RemoteTranscriptionBackend::OpencodeRemote;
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
                generation: ui.picker.remote.opencode_remote.generation,
                result: Ok(CatalogResult {
                    version: Some("1.2.3".into()),
                    models,
                }),
            })
            .unwrap();
        ui.picker.remote.opencode_remote.events = Some(events);
        ui.picker.remote.opencode_remote.catalog = Catalog::Loading;
        poll(&mut ui, &mut rune::Tx::default());
        assert_eq!(
            ui.settings.remote_transcription.opencode_remote.model_id, "chat",
            "default_model prefers a chat model"
        );
        assert_eq!(
            ui.settings.remote_transcription.opencode_remote.variant,
            "low"
        );
        assert_eq!(
            ui.settings.remote_transcription.opencode_remote.image_input,
            Some(true)
        );
        match &ui.picker.remote.opencode_remote.catalog {
            Catalog::Ready { version, .. } => assert_eq!(version.as_deref(), Some("1.2.3")),
            _ => panic!("expected a ready catalog"),
        }
    }
}
