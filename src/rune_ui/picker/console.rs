//! General's OpenCode Console card: account, catalog, variant, and context
//! controls.
//! Every blocking Console exchange runs on a worker. All workers clone the
//! process-wide Console session owner, including dictation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use rune::{El, Tx, col, row, text};

use super::super::controls::{self, ButtonKind, Paint};
use super::super::general::{quiet_select, quiet_select_sized};
use super::super::{Menu, Ui};
use crate::app_settings::RemoteTranscriptionBackend;

mod card;
mod selection;
use crate::console::{DeviceAuthorization, RemoteModel, RemoteModelApi, SessionInfo};
use crate::desktop::i18n::tr;
pub(super) use card::card;
use selection::{
    default_model, lowest_variant, models_for, providers, select_width, variant_choices,
};
pub(in crate::rune_ui) use selection::{fixture, general_summary};
#[cfg(all(test, target_os = "linux"))]
pub(in crate::rune_ui) use selection::{fixture_long, fixture_transcription};

#[derive(Default)]
pub(in crate::rune_ui) struct State {
    auth: AuthState,
    models: Vec<RemoteModel>,
    models_loaded: bool,
    device: Option<DeviceAuthorization>,
    busy: Option<Busy>,
    error: Option<String>,
    generation: u64,
    events: Option<Receiver<Event>>,
    sender: Option<Sender<Event>>,
    cancel_login: Option<Arc<AtomicBool>>,
    /// The next catalog follows a fresh sign-in: pick the preferred model
    /// and its `low` effort instead of leaving the model empty.
    default_on_login: bool,
    /// The person deliberately left the model empty in this process. An old
    /// empty selection from settings migrates on the first catalog, but a
    /// deliberate Choose a model, provider switch, or incompatible
    /// Screenshot clear keeps its scope until a model is chosen.
    suppress_default: bool,
}

#[derive(Default)]
enum AuthState {
    #[default]
    Unknown,
    SignedOut,
    SignedIn,
}

#[derive(Clone, Copy, Debug)]
enum Busy {
    Status,
    Login,
    Catalog,
    Refresh,
    Logout,
}

enum Event {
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

fn model_controls(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let state = &ui.picker.console;
    let providers = providers(&state.models);
    let mut body = col().key("console-catalog").gap(8.0);
    if providers.is_empty() {
        if state.models_loaded && state.busy.is_none() && state.error.is_none() {
            body = body.child(
                text(tr("No compatible Console models are available"))
                    .key("no-models")
                    .font(controls::DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
            );
        }
    } else {
        let saved_provider = ui
            .settings
            .remote_transcription
            .console
            .provider_key
            .as_str();
        let provider = providers
            .iter()
            .find(|provider| *provider == saved_provider)
            .unwrap_or(&providers[0])
            .clone();
        let provider_index = providers
            .iter()
            .position(|known| *known == provider)
            .unwrap_or(0);
        body = body.child(
            row()
                .key("console-provider-row")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("Provider"))
                        .key("label")
                        .font(controls::DESCRIPTION)
                        .color(p.muted()),
                )
                .child(quiet_select(
                    ui,
                    p,
                    Menu::Pick("console-provider"),
                    "console-provider".into(),
                    tr("Provider"),
                    providers.clone(),
                    provider_index,
                    |ui, index| {
                        let providers = self::providers(&ui.picker.console.models);
                        let Some(provider) = providers.get(index).cloned() else {
                            return;
                        };
                        clear_model_choice(ui, Some(provider));
                    },
                    layer,
                )),
        );
        let models = models_for(&state.models, &provider);
        let selected = &ui.settings.remote_transcription.console;
        let selected_model = models
            .iter()
            .find(|model| model.matches(&provider, &selected.model_id))
            .cloned();
        let mut labels = vec![tr("Choose a model").to_owned()];
        labels.extend(models.iter().map(|model| {
            if model.name == model.model_id {
                model.model_id.clone()
            } else {
                format!("{} · {}", model.name, model.model_id)
            }
        }));
        let selected_index = models
            .iter()
            .position(|model| model.matches(&provider, &selected.model_id))
            .map_or(0, |index| index + 1);
        let model_width = select_width(p, &labels);
        body = body.child(
            row()
                .key("console-model-row")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("Model"))
                        .key("label")
                        .font(controls::DESCRIPTION)
                        .color(p.muted()),
                )
                .child(
                    quiet_select_sized(
                        ui,
                        p,
                        Menu::Pick("console-model"),
                        "console-model".into(),
                        tr("Model"),
                        labels,
                        selected_index,
                        move |ui, index| {
                            let Some(model) = index
                                .checked_sub(1)
                                .and_then(|index| models.get(index))
                                .cloned()
                            else {
                                clear_model_choice(ui, None);
                                return;
                            };
                            select_model_choice(ui, provider.clone(), model);
                        },
                        layer,
                        model_width,
                    )
                    .w(model_width),
                ),
        );
        if let Some(model) = &selected_model
            && model.api != RemoteModelApi::Transcription
            && !(model.variants.is_empty() && selected.variant.trim().is_empty())
        {
            let (choices, variant_index) = variant_choices(model, &selected.variant);
            let variant_width = select_width(p, &choices);
            let picked = choices.clone();
            body = body.child(
                row()
                    .key("console-variant-row")
                    .gap(8.0)
                    .center_y()
                    .flex_wrap()
                    .child(
                        text(tr("Variant"))
                            .key("label")
                            .font(controls::DESCRIPTION)
                            .color(p.muted()),
                    )
                    .child(
                        quiet_select_sized(
                            ui,
                            p,
                            Menu::Pick("console-variant"),
                            "console-variant".into(),
                            tr("Variant"),
                            choices,
                            variant_index,
                            move |ui, index| {
                                let variant = picked.get(index).cloned().unwrap_or_default();
                                ui.update(|settings| {
                                    settings.remote_transcription.console.variant =
                                        if index == 0 { String::new() } else { variant };
                                });
                            },
                            layer,
                            variant_width,
                        )
                        .w(variant_width),
                    ),
            );
        }
    }
    body.child(controls::button_enabled(
        p,
        "console-refresh-models",
        tr("Refresh models"),
        ButtonKind::Secondary,
        state.busy.is_none() && ui.live(),
        |ui, _| refresh_models(ui),
    ))
}

/// Clears the model after a deliberate Choose a model or provider switch.
/// The provider may change in the same save; only the model, variant, and
/// cached API capability clear. The empty selection must survive later
/// catalog refreshes.
fn clear_model_choice(ui: &mut Ui, provider: Option<String>) {
    if ui.update(|settings| {
        let console = &mut settings.remote_transcription.console;
        if let Some(provider) = provider {
            console.provider_key = provider;
        }
        console.model_id.clear();
        console.variant.clear();
        console.api = RemoteModelApi::Chat;
        console.image_input = None;
    }) {
        ui.picker.console.suppress_default = true;
    }
}

/// Saves a concrete provider/model pair with its API capability. A changed
/// model starts at its lowest reasoning effort; choosing the same model again
/// keeps its variant.
fn select_model_choice(ui: &mut Ui, provider: String, model: RemoteModel) {
    if ui.update(|settings| {
        let console = &mut settings.remote_transcription.console;
        let changed = console.provider_key != provider || console.model_id != model.model_id;
        console.provider_key = provider;
        console.model_id = model.model_id.clone();
        console.api = model.api;
        console.image_input = Some(model.image_input);
        if changed {
            console.variant = lowest_variant(&model);
        } else if model.api == RemoteModelApi::Transcription {
            console.variant.clear();
        }
    }) {
        ui.picker.console.suppress_default = false;
    }
}

/// Flips Screenshot without touching the persisted model or variant. Models
/// that cannot accept an image simply hide the row while keeping the saved
/// switch.
fn toggle_screenshot_choice(ui: &mut Ui) {
    ui.update(|settings| {
        settings.remote_transcription.include_screenshot =
            !settings.remote_transcription.include_screenshot;
    });
}

/// The selected model's effective API and image capability: the loaded
/// catalog entry when present, otherwise the persisted Console choice. No
/// selected model means neither Screenshot nor Clipboard applies.
pub(super) fn effective_caps(ui: &Ui) -> Option<(RemoteModelApi, bool)> {
    let saved = &ui.settings.remote_transcription.console;
    if saved.model_id.is_empty() {
        return None;
    }
    if let Some(model) = ui
        .picker
        .console
        .models
        .iter()
        .find(|model| model.matches(&saved.provider_key, &saved.model_id))
    {
        return Some((model.api, model.image_input));
    }
    Some((saved.api, saved.effective_image_input()))
}

fn sign_in(ui: &mut Ui) {
    let cancel = Arc::new(AtomicBool::new(false));
    ui.picker.console.cancel_login = Some(cancel.clone());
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

fn cancel_login(ui: &mut Ui) {
    cancel_operation(ui);
    ui.picker.console.error = None;
}

fn sign_out(ui: &mut Ui) {
    cancel_operation(ui);
    launch(ui, Busy::Logout, |console, generation, sender| {
        let _ = sender.send(Event::Logout {
            generation,
            result: console.logout(),
        });
    });
}

fn refresh_models(ui: &mut Ui) {
    launch(ui, Busy::Refresh, |console, generation, sender| {
        let result = console.refresh().and_then(|_| console.models(false));
        let session = console.session_info();
        let _ = sender.send(Event::Catalog {
            generation,
            session,
            result,
        });
    });
}

fn load_models(ui: &mut Ui) {
    launch(ui, Busy::Catalog, |console, generation, sender| {
        let result = console.models(false);
        let session = console.session_info();
        let _ = sender.send(Event::Catalog {
            generation,
            session,
            result,
        });
    });
}

fn open_verification(ui: &mut Ui) {
    let Some(device) = &ui.picker.console.device else {
        return;
    };
    let url = device.verification_url.clone();
    let generation = ui.picker.console.generation;
    let Some(sender) = ui.picker.console.sender.clone() else {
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
    if !ui.live() || !crate::app_settings::console_dictation_available(&ui.settings) {
        return;
    }
    let state = &mut ui.picker.console;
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
    let state = &mut ui.picker.console;
    if let Some(cancel) = state.cancel_login.take() {
        cancel.store(true, Ordering::Release);
    }
    state.generation = state.generation.wrapping_add(1);
    state.events = None;
    state.sender = None;
    state.busy = None;
    state.device = None;
}

pub(in crate::rune_ui) fn deactivate(ui: &mut Ui) {
    cancel_operation(ui);
}

/// What the selected Console card must read now. `None` once the card is
/// settled, so a signed-in card with its catalog, or a signed-out one
/// waiting for the person, schedules no further frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Due {
    /// Read the session before sign-in is known.
    Session,
    /// Read the catalog of a signed-in card.
    Catalog,
}

fn due(state: &State) -> Option<Due> {
    if state.busy.is_some() || state.events.is_some() {
        return None;
    }
    match state.auth {
        AuthState::Unknown => Some(Due::Session),
        AuthState::SignedIn if !state.models_loaded => Some(Due::Catalog),
        AuthState::SignedIn | AuthState::SignedOut => None,
    }
}

pub(in crate::rune_ui) fn poll(ui: &mut Ui, tx: &mut Tx) -> bool {
    if !crate::app_settings::remote_transcription_enabled(&ui.settings) {
        let state = &ui.picker.console;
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
    let mut changed = false;
    loop {
        let event = {
            let state = &ui.picker.console;
            match state.events.as_ref().map(Receiver::try_recv) {
                Some(Ok(event)) => Some(event),
                Some(Err(TryRecvError::Empty)) | None => None,
                Some(Err(TryRecvError::Disconnected)) => {
                    ui.picker.console.events = None;
                    ui.picker.console.sender = None;
                    ui.picker.console.busy = None;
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
        if generation != ui.picker.console.generation {
            continue;
        }
        changed = true;
        match event {
            Event::Status { result, .. } => {
                match result {
                    Ok(Some(_session)) => ui.picker.console.auth = AuthState::SignedIn,
                    Ok(None) => ui.picker.console.auth = AuthState::SignedOut,
                    Err(error) => {
                        ui.picker.console.auth = AuthState::SignedOut;
                        ui.picker.console.error = Some(error);
                    }
                }
                finish_operation(ui);
            }
            Event::Device { authorization, .. } => {
                ui.picker.console.device = Some(authorization);
                open_verification(ui);
            }
            Event::Login { result, .. } => {
                ui.picker.console.device = None;
                ui.picker.console.cancel_login = None;
                match result {
                    Ok(_session) => {
                        ui.picker.console.auth = AuthState::SignedIn;
                        ui.picker.console.models.clear();
                        ui.picker.console.models_loaded = false;
                        // This account's first catalog is the one that may
                        // choose a model for them; later refreshes never do.
                        ui.picker.console.default_on_login = true;
                        ui.picker.console.suppress_default = false;
                    }
                    Err(error) => {
                        ui.picker.console.auth = AuthState::SignedOut;
                        ui.picker.console.error = Some(error);
                    }
                }
                finish_operation(ui);
            }
            Event::Catalog {
                session, result, ..
            } => {
                ui.picker.console.auth = match session {
                    Some(_session) => AuthState::SignedIn,
                    None => AuthState::SignedOut,
                };
                match result {
                    Ok(models) => {
                        let saved = ui.settings.remote_transcription.console.clone();
                        let login_default = std::mem::take(&mut ui.picker.console.default_on_login);
                        // An empty model from an older signed-in config gets
                        // the same migration as a fresh login. Only an
                        // explicit clear in this process suppresses it.
                        let empty_needs_default =
                            saved.model_id.is_empty() && !ui.picker.console.suppress_default;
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
                            // A provider the catalog still has is the person's
                            // chosen scope: only its stale model and variant
                            // are cleared, so a refresh never picks a model
                            // for them. An old empty model migrates unless
                            // deliberately cleared; a fresh login or a vanished
                            // provider chooses the preferred model and its
                            // lowest reasoning variant.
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
                                    ui.picker.console.suppress_default = next_suppress;
                                }
                            } else {
                                ui.picker.console.suppress_default = next_suppress;
                            }
                        }
                        ui.picker.console.models = models;
                        ui.picker.console.models_loaded = true;
                    }
                    Err(error) => {
                        ui.picker.console.models_loaded = true;
                        ui.picker.console.error = Some(error);
                    }
                }
                finish_operation(ui);
            }
            Event::Logout { result, .. } => {
                ui.picker.console.auth = AuthState::SignedOut;
                ui.picker.console.models.clear();
                ui.picker.console.models_loaded = false;
                ui.picker.console.default_on_login = false;
                ui.picker.console.suppress_default = false;
                if let Err(error) = result {
                    ui.picker.console.error = Some(error);
                }
                finish_operation(ui);
            }
            Event::Browser { result, .. } => {
                if let Err(error) = result {
                    ui.picker.console.error = Some(error);
                }
            }
            Event::Failed { error, .. } => {
                ui.picker.console.auth = AuthState::SignedOut;
                ui.picker.console.models_loaded = true;
                ui.picker.console.error = Some(error);
                finish_operation(ui);
            }
        }
    }

    // Only the selected speech source reads Console's session and catalog.
    // Browsing Compare under Local starts nothing: the inactive card offers
    // Use and nothing that needs an account. A settled card reports no
    // change, so the pane stops asking for frames of its own.
    if ui.live() && crate::app_settings::remote_transcription_enabled(&ui.settings) {
        match due(&ui.picker.console) {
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
    if ui.picker.console.busy.is_some() {
        tx.wake_after(Duration::from_millis(250));
    }
    changed
}

fn finish_operation(ui: &mut Ui) {
    let state = &mut ui.picker.console;
    state.busy = None;
    state.events = None;
    state.sender = None;
}

pub(in crate::rune_ui) fn fixture_device(ui: &mut Ui) {
    ui.settings.labs.console_dictation = true;
    ui.settings.remote_transcription.backend = RemoteTranscriptionBackend::Console;
    ui.picker.console.auth = AuthState::SignedOut;
    ui.picker.console.device = Some(crate::console::fixture_device_authorization());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(provider: &str, id: &str, image: bool) -> RemoteModel {
        RemoteModel {
            provider_key: provider.into(),
            model_id: id.into(),
            name: id.into(),
            api: RemoteModelApi::Chat,
            image_input: image,
            variants: Vec::new(),
        }
    }

    fn transcription(provider: &str, id: &str) -> RemoteModel {
        RemoteModel {
            provider_key: provider.into(),
            model_id: id.into(),
            name: id.into(),
            api: RemoteModelApi::Transcription,
            image_input: false,
            variants: Vec::new(),
        }
    }

    #[test]
    fn provider_and_model_choices_include_every_audio_model() {
        let models = vec![
            model("z-provider", "audio-only", false),
            model("a-provider", "vision", true),
            transcription("opencode", "asr-model"),
        ];
        assert_eq!(providers(&models), ["a-provider", "opencode", "z-provider"]);
        assert_eq!(models_for(&models, "z-provider").len(), 1);
        assert_eq!(models_for(&models, "a-provider").len(), 1);
        assert_eq!(models_for(&models, "opencode").len(), 1);
    }

    #[test]
    fn the_console_default_prefers_the_general_audio_model_and_a_stable_fallback() {
        let models = vec![
            model("anthropic", "sonnet", true),
            model("opencode", "audio-general", true),
            model("opencode", "gemini-4-hydrogen", true),
        ];
        assert_eq!(
            default_model(&models).map(|model| model.wire_model()),
            Some("gemini-4-hydrogen".into())
        );

        let without_gemini = vec![
            model("anthropic", "sonnet", true),
            model("opencode", "audio-general", true),
        ];
        assert_eq!(
            default_model(&without_gemini).map(|model| model.wire_model()),
            Some("audio-general".into())
        );

        let without_opencode = vec![model("anthropic", "sonnet", true)];
        assert_eq!(
            default_model(&without_opencode).map(|model| model.wire_model()),
            Some("anthropic/sonnet".into())
        );
        assert!(default_model(&[]).is_none());
    }

    #[test]
    fn the_console_default_falls_back_to_transcription_before_other_chat() {
        let models = vec![
            model("anthropic", "sonnet", true),
            transcription("opencode", "asr-model"),
        ];
        assert_eq!(
            default_model(&models).map(|model| model.wire_model()),
            Some("asr-model".into())
        );

        let only_other = vec![
            model("anthropic", "sonnet", true),
            transcription("other", "asr-model"),
        ];
        assert_eq!(
            default_model(&only_other).map(|model| model.wire_model()),
            Some("anthropic/sonnet".into())
        );

        // The general audio model stays first even when it cannot take images.
        let non_image_gemini = vec![
            model("opencode", "audio-vision", true),
            model("opencode", "gemini-4-hydrogen", false),
        ];
        assert_eq!(
            default_model(&non_image_gemini).map(|model| model.model_id.as_str()),
            Some("gemini-4-hydrogen")
        );
    }

    #[test]
    fn lowest_variant_ranks_canonical_efforts_then_custom_catalog_order() {
        let mut reasoned = model("opencode", "audio-vision", true);
        reasoned.variants = vec![
            "high".into(),
            "Low".into(),
            "default".into(),
            String::new(),
            "max".into(),
            "custom".into(),
            "medium".into(),
        ];
        assert_eq!(lowest_variant(&reasoned), "Low");

        reasoned.variants = vec!["beta".into(), "alpha".into()];
        assert_eq!(lowest_variant(&reasoned), "beta");

        reasoned.variants = vec!["minimal".into(), "none".into()];
        assert_eq!(lowest_variant(&reasoned), "none");

        reasoned.variants.clear();
        assert_eq!(lowest_variant(&reasoned), "");

        let mut asr = transcription("opencode", "asr-model");
        asr.variants = vec!["low".into(), "high".into()];
        assert_eq!(lowest_variant(&asr), "");
    }

    fn console_ui(
        saved: crate::app_settings::ConsoleTranscriptionSettings,
        screenshot: bool,
    ) -> Ui {
        let mut settings = crate::app_settings::AppSettings::default();
        settings.labs.console_dictation = true;
        settings.remote_transcription.backend = RemoteTranscriptionBackend::Console;
        settings.remote_transcription.console = saved;
        settings.remote_transcription.include_screenshot = screenshot;
        let mut ui = Ui::with(settings, crate::rune_ui::Service::Fixture(Vec::new()));
        ui.picker.console.auth = AuthState::SignedIn;
        ui
    }

    fn feed_catalog(ui: &mut Ui, models: Vec<RemoteModel>) {
        let (sender, events) = std::sync::mpsc::channel();
        sender
            .send(Event::Catalog {
                generation: ui.picker.console.generation,
                session: Some(SessionInfo),
                result: Ok(models),
            })
            .unwrap();
        ui.picker.console.events = Some(events);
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

    /// The catalog a fresh sign-in loads.
    fn catalog_on_login(
        models: Vec<RemoteModel>,
        saved: crate::app_settings::ConsoleTranscriptionSettings,
        screenshot: bool,
    ) -> Ui {
        let mut ui = console_ui(saved, screenshot);
        ui.picker.console.default_on_login = true;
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

    /// A settled card starts nothing, so its frame only redraws when
    /// something else changed. Reporting a change here asked for a new frame
    /// every 250 ms for as long as the pane stayed open.
    #[test]
    fn a_settled_console_card_starts_nothing() {
        let mut ui = console_ui(saved("opencode", "audio-vision", "high"), false);
        ui.picker.console.auth = AuthState::Unknown;
        assert_eq!(due(&ui.picker.console), Some(Due::Session));
        ui.picker.console.auth = AuthState::SignedIn;
        assert_eq!(due(&ui.picker.console), Some(Due::Catalog));

        feed_catalog(&mut ui, vec![model("opencode", "audio-vision", true)]);
        assert_eq!(due(&ui.picker.console), None, "the catalog is here");
        assert!(!poll(&mut ui, &mut rune::Tx::default()));

        ui.picker.console.auth = AuthState::SignedOut;
        assert_eq!(due(&ui.picker.console), None, "signing in is the person's");
        assert!(!poll(&mut ui, &mut rune::Tx::default()));
    }

    #[test]
    fn turning_the_lab_off_cancels_in_flight_console_work() {
        let mut ui = console_ui(saved("opencode", "audio-vision", "high"), false);
        let cancel = Arc::new(AtomicBool::new(false));
        let (_sender, events) = std::sync::mpsc::channel();
        ui.picker.console.busy = Some(Busy::Login);
        ui.picker.console.events = Some(events);
        ui.picker.console.device = Some(crate::console::fixture_device_authorization());
        ui.picker.console.cancel_login = Some(cancel.clone());
        let before_generation = ui.picker.console.generation;

        ui.settings.labs.console_dictation = false;
        assert!(poll(&mut ui, &mut rune::Tx::default()));
        assert!(cancel.load(Ordering::Acquire));
        assert!(ui.picker.console.busy.is_none());
        assert!(ui.picker.console.events.is_none());
        assert!(ui.picker.console.device.is_none());
        assert_ne!(ui.picker.console.generation, before_generation);
        assert!(
            !poll(&mut ui, &mut rune::Tx::default()),
            "steady state with Lab off starts no Console work"
        );
    }

    #[test]
    fn a_catalog_keeps_a_chosen_pair_and_variant_and_clears_an_invalid_one() {
        let models = vec![model("opencode", "audio-vision", true)];
        let ui = catalog(
            models.clone(),
            saved("opencode", "audio-vision", "high"),
            false,
        );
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
    fn a_known_provider_keeps_a_non_image_model_even_with_screenshot_on() {
        let ui = catalog(
            vec![model("opencode", "audio-only", false)],
            saved("opencode", "audio-only", "high"),
            true,
        );
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "audio-only",
                "high",
                RemoteModelApi::Chat,
                false
            )
        );
        assert_eq!(ui.saved, 1);
    }

    #[test]
    fn an_absent_provider_gets_the_default_model_and_its_lowest_variant() {
        let models = vec![
            model("anthropic", "sonnet", true),
            model("opencode", "audio-general", true),
            model("opencode", "gemini-4-hydrogen", true),
        ];
        let ui = catalog(models, saved("", "", ""), false);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-4-hydrogen",
                "",
                RemoteModelApi::Chat,
                true
            )
        );
        assert_eq!(ui.saved, 1);

        let ui = catalog(Vec::new(), saved("gone", "dead", "high"), false);
        assert_eq!(ui.settings.remote_transcription.console, saved("", "", ""));
    }

    #[test]
    fn the_variant_choices_show_default_then_efforts_and_keep_a_stale_id() {
        let mut model = model("opencode", "audio-vision", true);
        model.variants = vec!["low".into(), "high".into()];
        let (choices, selected) = variant_choices(&model, "");
        assert_eq!(
            choices,
            [crate::desktop::i18n::tr("Default"), "low", "high"]
        );
        assert_eq!(selected, 0);

        let (choices, selected) = variant_choices(&model, "high");
        assert_eq!(selected, 2);
        assert_eq!(choices[selected], "high");

        let (_choices, selected) = variant_choices(&model, "default");
        assert_eq!(selected, 0);

        let (choices, selected) = variant_choices(&model, "ultra");
        assert_eq!(choices.last().map(String::as_str), Some("ultra"));
        assert_eq!(
            choices[selected], "ultra",
            "stale is never shown as Default"
        );
    }

    fn gemini_with_low() -> RemoteModel {
        let mut gemini = model("opencode", "gemini-4-hydrogen", true);
        gemini.variants = vec!["low".into(), "high".into()];
        gemini
    }

    #[test]
    fn the_first_catalog_after_signing_in_picks_the_preferred_model_and_low() {
        let models = vec![model("anthropic", "sonnet", true), gemini_with_low()];

        // A brand-new account: no provider yet.
        let ui = catalog_on_login(models.clone(), saved("", "", ""), false);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-4-hydrogen",
                "low",
                RemoteModelApi::Chat,
                true
            )
        );

        // The reported case: a provider the catalog has, but no model yet.
        let ui = catalog_on_login(models, saved("opencode", "", ""), false);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-4-hydrogen",
                "low",
                RemoteModelApi::Chat,
                true
            )
        );
    }

    #[test]
    fn the_first_catalog_after_signing_in_keeps_a_chosen_pair_and_variant() {
        let mut chosen = model("opencode", "audio-vision", true);
        chosen.variants = vec!["low".into(), "high".into()];
        let models = vec![chosen, gemini_with_low()];
        let ui = catalog_on_login(models, saved("opencode", "audio-vision", "high"), false);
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
    }

    #[test]
    fn the_first_catalog_after_signing_in_keeps_default_when_the_model_lacks_low() {
        let models = vec![
            model("anthropic", "sonnet", true),
            model("opencode", "gemini-4-hydrogen", true),
        ];
        let ui = catalog_on_login(models, saved("opencode", "", ""), false);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-4-hydrogen",
                "",
                RemoteModelApi::Chat,
                true
            )
        );
    }

    #[test]
    fn a_refresh_after_the_first_catalog_never_fills_a_known_provider() {
        let models = vec![gemini_with_low()];
        let mut ui = catalog_on_login(models.clone(), saved("opencode", "", ""), false);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-4-hydrogen",
                "low",
                RemoteModelApi::Chat,
                true
            )
        );
        // Choose a model clears deliberately; Refresh keeps that scope.
        clear_model_choice(&mut ui, None);
        feed_catalog(&mut ui, models);
        assert_eq!(
            ui.settings.remote_transcription.console,
            saved("opencode", "", "")
        );
    }

    #[test]
    fn an_existing_empty_model_is_migrated_without_a_new_login() {
        let models = vec![model("anthropic", "sonnet", true), gemini_with_low()];
        // catalog() has no fresh-login flag: this is the old persisted state.
        let ui = catalog(models, saved("opencode", "", ""), false);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-4-hydrogen",
                "low",
                RemoteModelApi::Chat,
                true
            )
        );
    }

    #[test]
    fn an_empty_model_screenshot_toggle_does_not_suppress_migration() {
        let mut ui = console_ui(saved("opencode", "", ""), false);
        ui.picker.console.models_loaded = false;
        toggle_screenshot_choice(&mut ui);
        assert!(!ui.picker.console.suppress_default);
        feed_catalog(&mut ui, vec![gemini_with_low()]);
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-4-hydrogen",
                "low",
                RemoteModelApi::Chat,
                true
            )
        );
    }

    #[test]
    fn selecting_a_different_model_picks_its_lowest_variant_and_same_model_keeps_it() {
        let mut ui = console_ui(saved("opencode", "audio-vision", "high"), false);
        let mut gemini = gemini_with_low();
        gemini.variants = vec!["high".into(), "low".into()];
        select_model_choice(&mut ui, "opencode".into(), gemini.clone());
        assert_eq!(
            ui.settings.remote_transcription.console,
            synced(
                "opencode",
                "gemini-4-hydrogen",
                "low",
                RemoteModelApi::Chat,
                true
            )
        );
        select_model_choice(&mut ui, "opencode".into(), gemini);
        assert_eq!(ui.settings.remote_transcription.console.variant, "low");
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
        ui.picker.console.models = vec![transcription("opencode", "asr-model")];
        assert_eq!(
            effective_caps(&ui),
            Some((RemoteModelApi::Chat, true)),
            "an unloaded catalog model falls back to the persisted capability"
        );
        ui.picker.console.models = vec![model("opencode", "audio-vision", false)];
        assert_eq!(effective_caps(&ui), Some((RemoteModelApi::Chat, false)));
        ui.settings.remote_transcription.console.model_id.clear();
        assert_eq!(effective_caps(&ui), None);
    }

    #[test]
    fn the_screenshot_switch_keeps_an_image_capable_pair_on_and_off() {
        let mut chosen = model("opencode", "audio-vision", true);
        chosen.variants = vec!["low".into(), "high".into()];
        let saved = synced(
            "opencode",
            "audio-vision",
            "high",
            RemoteModelApi::Chat,
            true,
        );
        let mut ui = console_ui(saved.clone(), false);
        ui.picker.console.models = vec![chosen];
        ui.picker.console.models_loaded = true;

        toggle_screenshot_choice(&mut ui);
        assert!(ui.settings.remote_transcription.include_screenshot);
        assert_eq!(ui.settings.remote_transcription.console, saved);
        toggle_screenshot_choice(&mut ui);
        assert!(!ui.settings.remote_transcription.include_screenshot);
        assert_eq!(ui.settings.remote_transcription.console, saved);
    }

    #[test]
    fn the_screenshot_switch_keeps_a_non_image_model_and_its_variant() {
        let mut audio = model("opencode", "audio-only", false);
        audio.variants = vec!["high".into()];
        let saved = synced(
            "opencode",
            "audio-only",
            "high",
            RemoteModelApi::Chat,
            false,
        );
        let mut ui = console_ui(saved.clone(), false);
        ui.picker.console.models = vec![audio.clone()];
        ui.picker.console.models_loaded = true;

        toggle_screenshot_choice(&mut ui);
        assert!(ui.settings.remote_transcription.include_screenshot);
        assert_eq!(ui.settings.remote_transcription.console, saved);
        feed_catalog(&mut ui, vec![audio]);
        assert_eq!(ui.settings.remote_transcription.console, saved);
    }

    #[test]
    fn the_screenshot_switch_keeps_a_pair_whose_capability_is_not_loaded() {
        let saved = synced(
            "opencode",
            "audio-vision",
            "high",
            RemoteModelApi::Chat,
            true,
        );
        let mut ui = console_ui(saved.clone(), false);
        ui.picker.console.models = vec![model("opencode", "audio-vision", true)];
        ui.picker.console.models_loaded = false;

        toggle_screenshot_choice(&mut ui);
        assert!(ui.settings.remote_transcription.include_screenshot);
        assert_eq!(ui.settings.remote_transcription.console, saved);
    }
}
