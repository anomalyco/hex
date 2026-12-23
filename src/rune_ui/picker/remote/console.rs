//! Remote Dictation's Console state, session, device, and catalog workers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use super::super::super::Ui;
use super::console_rows::{Due, due};
use super::selection::{default_model, lowest_variant};
use crate::app_settings::{RemoteTranscriptionBackend, remote_dictation_available};
use crate::console::{
    ConsoleBalance, DeviceAuthorization, RemoteModel, RemoteModelApi, SessionInfo,
};
use rune::Tx;
#[derive(Default)]
pub(in crate::rune_ui) struct State {
    pub(in crate::rune_ui) auth: AuthState,
    pub(in crate::rune_ui) models: Vec<RemoteModel>,
    pub(in crate::rune_ui) models_loaded: bool,
    pub(in crate::rune_ui) balance: BalanceState,
    pub(in crate::rune_ui) device: Option<DeviceAuthorization>,
    pub(super) busy: Option<Busy>,
    pub(super) error: Option<String>,
    generation: u64,
    pub(super) events: Option<Receiver<Event>>,
    sender: Option<Sender<Event>>,
    cancel_login: Option<Arc<AtomicBool>>,
    /// The next catalog follows a fresh sign-in: pick the preferred model
    /// and its `low` effort instead of leaving the model empty.
    default_on_login: bool,
    /// An empty model that catalog reconciliation left empty (for example a
    /// saved model no longer in the catalog) stays empty on later refreshes
    /// until a model is chosen. An old empty selection from settings migrates
    /// on the first catalog instead.
    pub(super) suppress_default: bool,
}

#[derive(Default)]
pub(in crate::rune_ui) enum AuthState {
    #[default]
    Unknown,
    SignedOut,
    SignedIn,
}

#[derive(Default)]
pub(in crate::rune_ui) enum BalanceState {
    #[default]
    Unknown,
    Loaded(ConsoleBalance),
    Failed,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Busy {
    Status,
    Login,
    Catalog,
    Refresh,
    Logout,
}

pub(super) enum Event {
    Status {
        generation: u64,
        result: Result<Option<SessionInfo>, String>,
    },
    Device {
        generation: u64,
        authorization: DeviceAuthorization,
    },
    Login {
        generation: u64,
        result: Result<SessionInfo, String>,
    },
    Catalog {
        generation: u64,
        session: Option<SessionInfo>,
        result: Result<Vec<RemoteModel>, String>,
        balance: Result<ConsoleBalance, String>,
    },
    Logout {
        generation: u64,
        result: Result<(), String>,
    },
    Browser {
        generation: u64,
        result: Result<(), String>,
    },
    Failed {
        generation: u64,
        error: String,
    },
}

pub(super) fn sign_in(ui: &mut Ui) {
    let cancel = Arc::new(AtomicBool::new(false));
    ui.picker.remote.console.cancel_login = Some(cancel.clone());
    launch(
        ui,
        Busy::Login,
        move |console, generation, sender| match console.begin_login() {
            Ok(authorization) => {
                let _ = sender.send(Event::Device {
                    generation,
                    authorization: authorization.clone(),
                });
                let result = console.poll_login(authorization, cancel.as_ref());
                let _ = sender.send(Event::Login { generation, result });
            }
            Err(error) => {
                let _ = sender.send(Event::Login {
                    generation,
                    result: Err(error),
                });
            }
        },
    );
}

pub(super) fn cancel_login(ui: &mut Ui) {
    cancel_operation(ui);
    ui.picker.remote.console.error = None;
}

pub(super) fn sign_out(ui: &mut Ui) {
    cancel_operation(ui);
    launch(ui, Busy::Logout, |console, generation, sender| {
        let _ = sender.send(Event::Logout {
            generation,
            result: console.logout(),
        });
    });
}

pub(super) fn refresh_models(ui: &mut Ui) {
    launch(ui, Busy::Refresh, |console, generation, sender| {
        let result = console.refresh().and_then(|_| console.models());
        let balance = console.balance(true);
        let session = console.session_info();
        let _ = sender.send(Event::Catalog {
            generation,
            session,
            result,
            balance,
        });
    });
}

fn load_models(ui: &mut Ui) {
    launch(ui, Busy::Catalog, |console, generation, sender| {
        let result = console.models();
        let balance = console.balance(false);
        let session = console.session_info();
        let _ = sender.send(Event::Catalog {
            generation,
            session,
            result,
            balance,
        });
    });
}

pub(super) fn open_verification(ui: &mut Ui) {
    let Some(device) = &ui.picker.remote.console.device else {
        return;
    };
    let url = device.verification_url.clone();
    let generation = ui.picker.remote.console.generation;
    let Some(sender) = ui.picker.remote.console.sender.clone() else {
        return;
    };
    std::thread::spawn(move || {
        let result = crate::desktop::opencode_catalog::open_url(&url)
            .map_err(|_| "could not open the verification page".to_string());
        let _ = sender.send(Event::Browser { generation, result });
    });
}

fn launch(
    ui: &mut Ui,
    busy: Busy,
    work: impl FnOnce(crate::console::Console, u64, Sender<Event>) + Send + 'static,
) {
    if !ui.live() || !remote_dictation_available(&ui.settings) {
        return;
    }
    let state = &mut ui.picker.remote.console;
    state.generation = state.generation.wrapping_add(1);
    let generation = state.generation;
    let (sender, receiver) = mpsc::channel();
    state.events = Some(receiver);
    state.sender = Some(sender.clone());
    state.busy = Some(busy);
    state.error = None;
    let spawned = std::thread::Builder::new()
        .name("hex-console-ui".into())
        .spawn(move || match crate::console::shared() {
            Ok(console) => work(console, generation, sender),
            Err(error) => {
                let _ = sender.send(Event::Failed { generation, error });
            }
        });
    if let Err(error) = spawned {
        state.busy = None;
        state.events = None;
        state.sender = None;
        state.error = Some(format!("could not start the Console worker: {error}"));
    }
}

fn cancel_operation(ui: &mut Ui) {
    let state = &mut ui.picker.remote.console;
    if let Some(cancel) = state.cancel_login.take() {
        cancel.store(true, Ordering::Release);
    }
    state.generation = state.generation.wrapping_add(1);
    state.events = None;
    state.sender = None;
    state.busy = None;
    state.device = None;
}

pub(super) fn deactivate(ui: &mut Ui) {
    cancel_operation(ui);
}

pub(super) fn poll(ui: &mut Ui, tx: &mut Tx) -> bool {
    if !remote_dictation_available(&ui.settings) {
        let state = &ui.picker.remote.console;
        if state.busy.is_some()
            || state.events.is_some()
            || state.device.is_some()
            || state.cancel_login.is_some()
        {
            deactivate(ui);
            return true;
        }
        return false;
    }
    if ui.settings.remote_transcription.backend != RemoteTranscriptionBackend::Console {
        let state = &ui.picker.remote.console;
        if state.busy.is_some()
            || state.events.is_some()
            || state.device.is_some()
            || state.cancel_login.is_some()
        {
            cancel_operation(ui);
            return true;
        }
        return false;
    }
    let mut changed = false;
    loop {
        let event = {
            let state = &ui.picker.remote.console;
            match state.events.as_ref().map(Receiver::try_recv) {
                Some(Ok(event)) => Some(event),
                Some(Err(TryRecvError::Empty)) | None => None,
                Some(Err(TryRecvError::Disconnected)) => {
                    ui.picker.remote.console.events = None;
                    ui.picker.remote.console.sender = None;
                    ui.picker.remote.console.busy = None;
                    changed = true;
                    None
                }
            }
        };
        let Some(event) = event else { break };
        let generation = match &event {
            Event::Status { generation, .. }
            | Event::Device { generation, .. }
            | Event::Login { generation, .. }
            | Event::Catalog { generation, .. }
            | Event::Logout { generation, .. }
            | Event::Browser { generation, .. }
            | Event::Failed { generation, .. } => *generation,
        };
        if generation != ui.picker.remote.console.generation {
            continue;
        }
        changed = true;
        match event {
            Event::Status { result, .. } => {
                match result {
                    Ok(Some(_session)) => ui.picker.remote.console.auth = AuthState::SignedIn,
                    Ok(None) => {
                        ui.picker.remote.console.auth = AuthState::SignedOut;
                        ui.picker.remote.console.balance = BalanceState::Unknown;
                    }
                    Err(error) => {
                        ui.picker.remote.console.auth = AuthState::SignedOut;
                        ui.picker.remote.console.error = Some(error);
                    }
                }
                finish_operation(ui);
            }
            Event::Device { authorization, .. } => {
                ui.picker.remote.console.device = Some(authorization);
                open_verification(ui);
            }
            Event::Login { result, .. } => {
                ui.picker.remote.console.device = None;
                ui.picker.remote.console.cancel_login = None;
                match result {
                    Ok(_session) => {
                        ui.picker.remote.console.auth = AuthState::SignedIn;
                        ui.picker.remote.console.models.clear();
                        ui.picker.remote.console.models_loaded = false;
                        ui.picker.remote.console.balance = BalanceState::Unknown;
                        // This account's first catalog is the one that may
                        // choose a model for them; later refreshes never do.
                        ui.picker.remote.console.default_on_login = true;
                        ui.picker.remote.console.suppress_default = false;
                    }
                    Err(error) => {
                        ui.picker.remote.console.auth = AuthState::SignedOut;
                        ui.picker.remote.console.error = Some(error);
                    }
                }
                finish_operation(ui);
            }
            Event::Catalog {
                session,
                result,
                balance,
                ..
            } => {
                ui.picker.remote.console.auth = match session {
                    Some(_session) => AuthState::SignedIn,
                    None => AuthState::SignedOut,
                };
                ui.picker.remote.console.balance = match balance {
                    Ok(balance) => BalanceState::Loaded(balance),
                    Err(_) => BalanceState::Failed,
                };
                match result {
                    Ok(models) => {
                        let saved = ui.settings.remote_transcription.console.clone();
                        let login_default =
                            std::mem::take(&mut ui.picker.remote.console.default_on_login);
                        let suppress_default = ui.picker.remote.console.suppress_default;
                        let empty_needs_default = saved.model_id.is_empty() && !suppress_default;
                        if let Some(model) = models
                            .iter()
                            .find(|model| model.matches(&saved.provider_key, &saved.model_id))
                        {
                            let mut next = saved.clone();
                            let mut changed = false;
                            if next.api != model.api {
                                next.api = model.api;
                                changed = true;
                            }
                            if next.image_input != Some(model.image_input) {
                                next.image_input = Some(model.image_input);
                                changed = true;
                            }
                            if model.api == RemoteModelApi::Transcription
                                && !next.variant.is_empty()
                            {
                                next.variant.clear();
                                changed = true;
                            }
                            if changed {
                                let _ = ui.update(|settings| {
                                    settings.remote_transcription.console = next;
                                });
                            }
                        } else {
                            let provider_is_known = models
                                .iter()
                                .any(|model| model.provider_key == saved.provider_key);
                            let use_preferred = login_default || empty_needs_default;
                            let next = if use_preferred || !provider_is_known {
                                default_model(&models).map_or_else(
                                    || {
                                        (
                                            String::new(),
                                            String::new(),
                                            String::new(),
                                            RemoteModelApi::Chat,
                                            None,
                                        )
                                    },
                                    |model| {
                                        (
                                            model.provider_key.clone(),
                                            model.model_id.clone(),
                                            lowest_variant(model),
                                            model.api,
                                            Some(model.image_input),
                                        )
                                    },
                                )
                            } else {
                                (
                                    saved.provider_key.clone(),
                                    String::new(),
                                    String::new(),
                                    RemoteModelApi::Chat,
                                    None,
                                )
                            };
                            let next_suppress =
                                !use_preferred && provider_is_known && next.1.is_empty();
                            if (
                                saved.provider_key.as_str(),
                                saved.model_id.as_str(),
                                saved.variant.as_str(),
                                saved.api,
                                saved.image_input,
                            ) != (
                                next.0.as_str(),
                                next.1.as_str(),
                                next.2.as_str(),
                                next.3,
                                next.4,
                            ) {
                                if ui.update(|settings| {
                                    let console = &mut settings.remote_transcription.console;
                                    console.provider_key = next.0;
                                    console.model_id = next.1;
                                    console.variant = next.2;
                                    console.api = next.3;
                                    console.image_input = next.4;
                                }) {
                                    ui.picker.remote.console.suppress_default = next_suppress;
                                }
                            } else {
                                ui.picker.remote.console.suppress_default = next_suppress;
                            }
                        }
                        ui.picker.remote.console.models = models;
                        ui.picker.remote.console.models_loaded = true;
                    }
                    Err(error) => {
                        ui.picker.remote.console.models_loaded = true;
                        ui.picker.remote.console.error = Some(error);
                    }
                }
                finish_operation(ui);
            }
            Event::Logout { result, .. } => {
                ui.picker.remote.console.auth = AuthState::SignedOut;
                ui.picker.remote.console.models.clear();
                ui.picker.remote.console.models_loaded = false;
                ui.picker.remote.console.balance = BalanceState::Unknown;
                ui.picker.remote.console.default_on_login = false;
                ui.picker.remote.console.suppress_default = false;
                if let Err(error) = result {
                    ui.picker.remote.console.error = Some(error);
                }
                finish_operation(ui);
            }
            Event::Browser { result, .. } => {
                if let Err(error) = result {
                    ui.picker.remote.console.error = Some(error);
                }
            }
            Event::Failed { error, .. } => {
                ui.picker.remote.console.auth = AuthState::SignedOut;
                ui.picker.remote.console.models_loaded = true;
                ui.picker.remote.console.error = Some(error);
                finish_operation(ui);
            }
        }
    }

    if ui.live() && remote_dictation_available(&ui.settings) {
        match due(&ui.picker.remote.console) {
            Some(Due::Session) => {
                launch(ui, Busy::Status, |console, generation, sender| {
                    let _ = sender.send(Event::Status {
                        generation,
                        result: Ok(console.session_info()),
                    });
                });
                changed = true;
            }
            Some(Due::Catalog) => {
                load_models(ui);
                changed = true;
            }
            None => {}
        }
    }
    if ui.picker.remote.console.busy.is_some() {
        tx.wake_after(Duration::from_millis(250));
    }
    changed
}

fn finish_operation(ui: &mut Ui) {
    let state = &mut ui.picker.remote.console;
    state.busy = None;
    state.events = None;
    state.sender = None;
}

#[cfg(test)]
mod tests {
    use super::super::console_rows::effective_caps;
    use super::*;

    fn model(provider: &str, id: &str, image: bool) -> RemoteModel {
        RemoteModel {
            provider_key: provider.into(),
            provider_name: provider.into(),
            model_id: id.into(),
            name: id.into(),
            api: RemoteModelApi::Chat,
            image_input: image,
            variants: Vec::new(),
            cost: None,
        }
    }

    fn transcription(provider: &str, id: &str) -> RemoteModel {
        RemoteModel {
            provider_key: provider.into(),
            provider_name: provider.into(),
            model_id: id.into(),
            name: id.into(),
            api: RemoteModelApi::Transcription,
            image_input: false,
            variants: Vec::new(),
            cost: None,
        }
    }

    fn console_ui(
        saved: crate::app_settings::ConsoleTranscriptionSettings,
        screenshot: bool,
    ) -> Ui {
        let mut settings = crate::app_settings::AppSettings::default();
        settings.labs.remote_dictation = true;
        settings.remote_transcription.backend = RemoteTranscriptionBackend::Console;
        settings.remote_transcription.console = saved;
        settings.remote_transcription.include_screenshot = screenshot;
        let mut ui = Ui::with(settings, crate::rune_ui::Service::Fixture(Vec::new()));
        ui.picker.remote.console.auth = AuthState::SignedIn;
        ui
    }

    fn feed_catalog(ui: &mut Ui, models: Vec<RemoteModel>) {
        let (sender, events) = std::sync::mpsc::channel();
        sender
            .send(Event::Catalog {
                generation: ui.picker.remote.console.generation,
                session: Some(SessionInfo),
                result: Ok(models),
                balance: Ok(super::super::selection::fixture_balance()),
            })
            .unwrap();
        ui.picker.remote.console.events = Some(events);
        poll(ui, &mut rune::Tx::default());
    }

    fn catalog(
        models: Vec<RemoteModel>,
        saved: crate::app_settings::ConsoleTranscriptionSettings,
        screenshot: bool,
    ) -> Ui {
        let mut ui = console_ui(saved, screenshot);
        feed_catalog(&mut ui, models);
        ui
    }

    fn catalog_on_login(
        models: Vec<RemoteModel>,
        saved: crate::app_settings::ConsoleTranscriptionSettings,
        screenshot: bool,
    ) -> Ui {
        let mut ui = console_ui(saved, screenshot);
        ui.picker.remote.console.default_on_login = true;
        feed_catalog(&mut ui, models);
        ui
    }

    fn saved(
        provider: &str,
        model: &str,
        variant: &str,
    ) -> crate::app_settings::ConsoleTranscriptionSettings {
        crate::app_settings::ConsoleTranscriptionSettings {
            provider_key: provider.into(),
            model_id: model.into(),
            variant: variant.into(),
            api: RemoteModelApi::Chat,
            image_input: None,
        }
    }

    fn synced(
        provider: &str,
        model: &str,
        variant: &str,
        api: RemoteModelApi,
        image_input: bool,
    ) -> crate::app_settings::ConsoleTranscriptionSettings {
        let mut settings = saved(provider, model, variant);
        settings.api = api;
        settings.image_input = Some(image_input);
        settings
    }

    fn gemini_with_low() -> RemoteModel {
        let mut gemini = model("opencode", "gemini-helium", true);
        gemini.variants = vec!["low".into(), "high".into()];
        gemini
    }

    #[test]
    fn turning_the_lab_off_cancels_in_flight_console_work() {
        let mut ui = console_ui(saved("opencode", "audio-vision", "high"), false);
        let cancel = Arc::new(AtomicBool::new(false));
        let (_sender, events) = std::sync::mpsc::channel();
        ui.picker.remote.console.busy = Some(Busy::Login);
        ui.picker.remote.console.events = Some(events);
        ui.picker.remote.console.device = Some(crate::console::fixture_device_authorization());
        ui.picker.remote.console.cancel_login = Some(cancel.clone());
        let before_generation = ui.picker.remote.console.generation;

        ui.settings.labs.remote_dictation = false;
        assert!(poll(&mut ui, &mut rune::Tx::default()));
        assert!(cancel.load(Ordering::Acquire));
        assert!(ui.picker.remote.console.busy.is_none());
        assert!(ui.picker.remote.console.events.is_none());
        assert!(ui.picker.remote.console.device.is_none());
        assert_ne!(ui.picker.remote.console.generation, before_generation);
        assert!(
            !poll(&mut ui, &mut rune::Tx::default()),
            "steady state with Lab off starts no Console work"
        );
    }

    #[test]
    fn a_catalog_keeps_a_chosen_pair_and_variant_and_clears_an_invalid_one() {
        let models = vec![model("opencode", "audio-vision", true)];
        let ui = catalog(models, saved("opencode", "audio-vision", "high"), false);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "audio-vision",
                "high",
                RemoteModelApi::Chat,
                true
            )
        );
        assert_eq!(ui.saved, 1, "the catalog syncs the image capability");

        let ui = catalog(
            vec![model("opencode", "audio-general", true)],
            saved("opencode", "audio-vision", "high"),
            false,
        );
        assert_eq!(
            ui.settings.remote_transcription.console,
            saved("opencode", "", "")
        );
        assert_eq!(ui.saved, 1);
    }

    #[test]
    fn a_catalog_syncs_transcription_api_and_clears_its_variant() {
        let ui = catalog(
            vec![transcription("opencode", "asr-model")],
            saved("opencode", "asr-model", "high"),
            true,
        );
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "asr-model",
                "",
                RemoteModelApi::Transcription,
                false
            )
        );
        assert!(ui.settings.remote_transcription.include_screenshot);
        assert_eq!(ui.saved, 1);
    }

    #[test]
    fn a_refresh_after_the_first_catalog_never_fills_a_known_provider() {
        let models = vec![gemini_with_low()];
        let mut ui = catalog_on_login(models.clone(), saved("opencode", "", ""), false);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-helium",
                "low",
                RemoteModelApi::Chat,
                true
            )
        );
        // An empty known-provider selection (the UI no longer offers clearing
        // a model) still survives a catalog refresh once suppressed.
        ui.update(|settings| {
            let console = &mut settings.remote_transcription.console;
            console.provider_key = "opencode".into();
            console.model_id.clear();
            console.variant.clear();
            console.api = RemoteModelApi::Chat;
            console.image_input = None;
        });
        ui.picker.remote.console.suppress_default = true;
        feed_catalog(&mut ui, models);
        assert_eq!(
            ui.settings.remote_transcription.console,
            saved("opencode", "", "")
        );
    }

    #[test]
    fn effective_caps_use_the_catalog_then_persisted_state_and_hide_without_a_model() {
        let mut ui = console_ui(
            synced(
                "opencode",
                "audio-vision",
                "high",
                RemoteModelApi::Chat,
                true,
            ),
            false,
        );
        ui.picker.remote.console.models = vec![transcription("opencode", "asr-model")];
        assert_eq!(
            effective_caps(&ui),
            Some((RemoteModelApi::Chat, true)),
            "an unloaded catalog model falls back to the persisted capability"
        );
        ui.picker.remote.console.models = vec![model("opencode", "audio-vision", false)];
        assert_eq!(effective_caps(&ui), Some((RemoteModelApi::Chat, false)));
        ui.settings.remote_transcription.console.model_id.clear();
        assert_eq!(effective_caps(&ui), None);
    }

    #[test]
    fn console_catalog_balance_event_stores_usd_and_failures() {
        let mut ui = console_ui(saved("opencode", "audio-vision", "high"), false);
        feed_catalog(&mut ui, vec![model("opencode", "audio-vision", true)]);
        match &ui.picker.remote.console.balance {
            BalanceState::Loaded(balance) => {
                assert_eq!(balance.formatted_balance().as_deref(), Some("$12.35"));
            }
            _ => panic!("balance should be loaded"),
        }
        let (sender, events) = std::sync::mpsc::channel();
        sender
            .send(Event::Catalog {
                generation: ui.picker.remote.console.generation,
                session: Some(SessionInfo),
                result: Ok(vec![model("opencode", "audio-vision", true)]),
                balance: Err("no billing".into()),
            })
            .unwrap();
        ui.picker.remote.console.events = Some(events);
        poll(&mut ui, &mut rune::Tx::default());
        assert!(matches!(
            ui.picker.remote.console.balance,
            BalanceState::Failed
        ));
        assert_eq!(
            due(&ui.picker.remote.console),
            None,
            "a failed balance is not fetched forever"
        );
    }
}
