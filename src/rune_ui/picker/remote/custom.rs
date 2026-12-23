//! Remote Dictation's Custom API tab: provider presets from the bundled
//! models.dev snapshot plus a manual provider mode for custom endpoints.

use std::collections::{BTreeMap, HashMap};

use rune::TextEdit;
use rune_kit::ComboboxState;

use super::super::super::Ui;
use super::selection::lowest_variant;
use crate::app_settings::{
    CustomProtocol, CustomTranscriptionSettings, RemoteTranscriptionBackend,
};
use crate::models_dev;
use crate::transcription::remote::custom::{parse_extra_json_object, parse_headers_json};
use crate::transcription::remote::secrets::{self, CustomSecrets};

fn valid_base_url(value: &str) -> bool {
    crate::app_settings::valid_http_base_url(value)
}

fn headers_to_text(headers: &BTreeMap<String, String>) -> String {
    if headers.is_empty() {
        String::new()
    } else {
        serde_json::to_string(headers).unwrap_or_default()
    }
}

#[derive(Default)]
struct Mirror {
    base_url: String,
    model: String,
    extra_body: String,
    api_key: String,
    headers: String,
}

impl Mirror {
    fn from_settings(settings: &CustomTranscriptionSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            model: settings.model_id.clone(),
            extra_body: settings.extra_body.clone(),
            api_key: String::new(),
            headers: String::new(),
        }
    }
}

#[derive(Clone)]
struct ProviderDraft {
    protocol: CustomProtocol,
    base_url: String,
    model_id: String,
    image_input: bool,
    variant: String,
}

#[derive(Default)]
pub(in crate::rune_ui) struct State {
    initialized: bool,
    pub(in crate::rune_ui) base_url: TextEdit,
    pub(in crate::rune_ui) api_key: TextEdit,
    pub(in crate::rune_ui) model: TextEdit,
    pub(in crate::rune_ui) headers: TextEdit,
    pub(in crate::rune_ui) body: TextEdit,
    pub(in crate::rune_ui) advanced_open: bool,
    pub(in crate::rune_ui) provider_combo: ComboboxState,
    pub(in crate::rune_ui) model_combo: ComboboxState,
    provider_combo_was_open: bool,
    model_combo_was_open: bool,
    mirror: Mirror,
    secrets: CustomSecrets,
    active_headers: BTreeMap<String, String>,
    secrets_loaded: bool,
    secrets_error: Option<String>,
    base_url_invalid: bool,
    headers_invalid: bool,
    body_invalid: bool,
    drafts: HashMap<String, ProviderDraft>,
    loaded_slot: Option<String>,
}

impl State {
    #[cfg(all(test, target_os = "linux"))]
    pub(in crate::rune_ui) fn api_key_for_slot_test(&self, slot: &str) -> String {
        self.secrets.for_provider(slot).api_key
    }

    fn adopt(edit: &mut TextEdit, mirror: &mut String, persisted: &str) -> bool {
        if persisted != mirror.as_str() {
            if edit.text == *mirror {
                edit.text = persisted.to_owned();
            }
            *mirror = persisted.to_owned();
            true
        } else {
            false
        }
    }

    fn load_slot_buffers(&mut self, slot: &str) -> bool {
        let sec = self.secrets.for_provider(slot);
        let h_text = headers_to_text(&sec.headers);
        let changed = self.api_key.text != sec.api_key || self.headers.text != h_text;
        self.api_key = TextEdit::new(sec.api_key.clone());
        self.mirror.api_key = sec.api_key;
        self.headers = TextEdit::new(h_text.clone());
        self.mirror.headers = h_text;
        self.active_headers = sec.headers;
        self.headers_invalid = false;
        self.loaded_slot = Some(slot.to_owned());
        changed
    }

    fn sync(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        let persisted = ui.settings.remote_transcription.custom.clone();
        let slot = persisted.provider_id.clone();
        if !self.initialized {
            self.base_url = TextEdit::new(persisted.base_url.clone());
            self.model = TextEdit::new(persisted.model_id.clone());
            self.body = TextEdit::new(persisted.extra_body.clone());
            self.mirror = Mirror::from_settings(&persisted);
            self.initialized = true;
            self.loaded_slot = None;
            changed = true;
        }
        changed |= Self::adopt(
            &mut self.base_url,
            &mut self.mirror.base_url,
            &persisted.base_url,
        );
        changed |= Self::adopt(&mut self.model, &mut self.mirror.model, &persisted.model_id);
        changed |= Self::adopt(
            &mut self.body,
            &mut self.mirror.extra_body,
            &persisted.extra_body,
        );

        if !self.secrets_loaded
            && ui.live()
            && ui.settings.remote_transcription.backend == RemoteTranscriptionBackend::Custom
            && crate::app_settings::remote_dictation_available(&ui.settings)
        {
            match secrets::shared_secrets() {
                Ok(loaded) => {
                    self.secrets = loaded;
                    self.secrets_error = None;
                }
                Err(error) => self.secrets_error = Some(error),
            }
            self.secrets_loaded = true;
            self.loaded_slot = None;
            changed = true;
        }
        if self.loaded_slot.as_deref() != Some(slot.as_str()) {
            changed |= self.load_slot_buffers(&slot);
        }

        if self.base_url.text != self.mirror.base_url {
            let trimmed = self.base_url.text.trim().to_owned();
            let invalid = !trimmed.is_empty() && !valid_base_url(&trimmed);
            if invalid {
                if !self.base_url_invalid {
                    self.base_url_invalid = true;
                    changed = true;
                }
            } else {
                if self.base_url_invalid {
                    self.base_url_invalid = false;
                    changed = true;
                }
                if persisted.base_url != trimmed {
                    ui.update(|settings| {
                        settings.remote_transcription.custom.base_url = trimmed.clone();
                    });
                    self.mirror.base_url = trimmed;
                    changed = true;
                }
            }
        } else {
            let trimmed = self.base_url.text.trim();
            let invalid = !trimmed.is_empty() && !valid_base_url(trimmed);
            if self.base_url_invalid != invalid {
                self.base_url_invalid = invalid;
                changed = true;
            }
        }

        if self.model.text != self.mirror.model {
            self.mirror.model = self.model.text.clone();
            changed = true;
            if persisted.model_id != self.model.text {
                let model = self.model.text.clone();
                ui.update(|settings| settings.remote_transcription.custom.model_id = model.clone());
            }
        }

        if self.body.text != self.mirror.extra_body {
            match parse_extra_json_object(&self.body.text) {
                Ok(_) => {
                    if self.body_invalid {
                        self.body_invalid = false;
                        changed = true;
                    }
                    if persisted.extra_body != self.body.text {
                        let body = self.body.text.clone();
                        ui.update(|settings| {
                            settings.remote_transcription.custom.extra_body = body.clone();
                        });
                        changed = true;
                    }
                    self.mirror.extra_body = self.body.text.clone();
                }
                Err(_) => {
                    if !self.body_invalid {
                        self.body_invalid = true;
                        changed = true;
                    }
                }
            }
        }

        if self.headers.text != self.mirror.headers {
            match parse_headers_json(&self.headers.text) {
                Ok(parsed) => {
                    self.headers_invalid = false;
                    self.mirror.headers = self.headers.text.clone();
                    self.active_headers = parsed.clone();
                    let live = ui.live();
                    let key_now = self.api_key.text.clone();
                    write_slot_secrets(
                        &mut self.secrets,
                        &mut self.secrets_error,
                        live,
                        &slot,
                        key_now,
                        parsed,
                    );
                    changed = true;
                }
                Err(_) => {
                    if !self.headers_invalid {
                        self.headers_invalid = true;
                        changed = true;
                    }
                }
            }
        }

        if self.api_key.text != self.mirror.api_key {
            self.mirror.api_key = self.api_key.text.clone();
            changed = true;
            let live = ui.live();
            let headers_now = self.secrets.for_provider(&slot).headers;
            write_slot_secrets(
                &mut self.secrets,
                &mut self.secrets_error,
                live,
                &slot,
                self.api_key.text.clone(),
                headers_now,
            );
        }
        changed
    }
}

fn write_slot_secrets(
    store: &mut CustomSecrets,
    error_slot: &mut Option<String>,
    live: bool,
    slot: &str,
    api_key: String,
    headers: BTreeMap<String, String>,
) {
    let existing = store.for_provider(slot);
    if existing.api_key == api_key && existing.headers == headers {
        return;
    }
    if live {
        match secrets::update_shared_secrets(|all| {
            all.set_provider(slot, api_key.clone(), headers.clone());
        }) {
            Ok(updated) => {
                *store = updated;
                *error_slot = None;
            }
            Err(error) => *error_slot = Some(error),
        }
    } else {
        store.set_provider(slot, api_key, headers);
    }
}

fn draft_key(id: &str) -> String {
    if id.is_empty() {
        models_dev::CUSTOM_PROVIDER_ID.to_owned()
    } else {
        id.to_owned()
    }
}

pub(super) fn close_combos(ui: &mut Ui) {
    let st = &mut ui.picker.remote.custom;
    st.provider_combo.close();
    st.provider_combo.search_mut().clear();
    st.provider_combo_was_open = false;
    st.model_combo.close();
    st.model_combo.search_mut().clear();
    st.model_combo_was_open = false;
}

pub(super) fn close_overlay(ui: &mut Ui) -> bool {
    let st = &mut ui.picker.remote.custom;
    if st.provider_combo.is_open() {
        st.provider_combo.close();
        st.provider_combo.search_mut().clear();
        st.provider_combo_was_open = false;
        return true;
    }
    if st.model_combo.is_open() {
        st.model_combo.close();
        st.model_combo.search_mut().clear();
        st.model_combo_was_open = false;
        return true;
    }
    false
}

pub(super) fn poll_combos(ui: &mut Ui, shared_combo_new: bool) -> bool {
    let mut changed = false;
    let p_open = ui.picker.remote.custom.provider_combo.is_open();
    let m_open = ui.picker.remote.custom.model_combo.is_open();
    let p_new = p_open && !ui.picker.remote.custom.provider_combo_was_open;
    let m_new = m_open && !ui.picker.remote.custom.model_combo_was_open;
    if p_new {
        close_combos_keep_provider(ui);
        super::close_model_combo(ui);
        if ui.open.is_some() {
            ui.open = None;
        }
        changed = true;
    } else if m_new {
        close_combos_keep_model(ui);
        super::close_model_combo(ui);
        if ui.open.is_some() {
            ui.open = None;
        }
        changed = true;
    } else if (p_open || m_open) && (ui.open.is_some() || shared_combo_new) {
        close_combos(ui);
        changed = true;
    } else {
        ui.picker.remote.custom.provider_combo_was_open = p_open;
        ui.picker.remote.custom.model_combo_was_open = m_open;
    }
    changed
}

fn close_combos_keep_provider(ui: &mut Ui) {
    let st = &mut ui.picker.remote.custom;
    st.model_combo.close();
    st.model_combo.search_mut().clear();
    st.model_combo_was_open = false;
    st.provider_combo_was_open = st.provider_combo.is_open();
}

fn close_combos_keep_model(ui: &mut Ui) {
    let st = &mut ui.picker.remote.custom;
    st.provider_combo.close();
    st.provider_combo.search_mut().clear();
    st.provider_combo_was_open = false;
    st.model_combo_was_open = st.model_combo.is_open();
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ProviderMode {
    Unpicked,
    Known(&'static models_dev::Provider),
    Manual,
}

pub(super) fn provider_mode(ui: &Ui) -> ProviderMode {
    let saved = &ui.settings.remote_transcription.custom;
    if saved.provider_id == models_dev::CUSTOM_PROVIDER_ID {
        return ProviderMode::Manual;
    }
    if !saved.provider_id.is_empty() {
        return match models_dev::provider(&saved.provider_id) {
            Some(prov) => ProviderMode::Known(prov),
            None => ProviderMode::Manual,
        };
    }
    let st = &ui.picker.remote.custom;
    let has_manual = !saved.model_id.trim().is_empty()
        || !saved.base_url.trim().is_empty()
        || saved.protocol != CustomProtocol::OpenaiChat
        || !saved.extra_body.trim().is_empty()
        || !st.secrets.api_key.is_empty()
        || !st.secrets.headers.is_empty();
    if has_manual {
        ProviderMode::Manual
    } else {
        ProviderMode::Unpicked
    }
}

fn default_draft_for_provider(prov: &models_dev::Provider) -> ProviderDraft {
    if prov.models.len() == 1 {
        let m = &prov.models[0];
        let ep = m.default_endpoint();
        let protocol = ep.map_or(prov.default_protocol, |e| e.protocol);
        let base_url = ep.map_or_else(|| prov.default_base_url.clone(), |e| e.base_url.clone());
        return ProviderDraft {
            protocol,
            base_url,
            model_id: m.id.clone(),
            image_input: m.image_input && protocol.is_chat(),
            variant: lowest_variant(&m.to_remote_model(prov, Some(protocol))),
        };
    }
    ProviderDraft {
        protocol: prov.default_protocol,
        base_url: prov.default_base_url.clone(),
        model_id: String::new(),
        image_input: prov.default_protocol.is_chat(),
        variant: String::new(),
    }
}

fn matches_any_provider_default(prov: &models_dev::Provider, url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || prov.default_base_url == trimmed {
        return true;
    }
    prov.models
        .iter()
        .flat_map(|m| m.endpoints.iter())
        .any(|ep| ep.base_url == trimmed)
}

fn known_default_base_url(
    prov: &models_dev::Provider,
    custom: &CustomTranscriptionSettings,
) -> String {
    let model_id = custom.model_id.trim();
    if let Some(m) = prov.models.iter().find(|m| m.id == model_id)
        && let Some(ep) = m.endpoint(custom.protocol).or_else(|| m.default_endpoint())
    {
        return ep.base_url.clone();
    }
    if !prov.default_base_url.is_empty() {
        prov.default_base_url.clone()
    } else {
        custom.protocol.default_base_url().to_owned()
    }
}

fn switch_provider(ui: &mut Ui, new_id: &str) {
    let old_mode = provider_mode(ui);
    let current_id = ui.settings.remote_transcription.custom.provider_id.clone();
    if current_id == new_id
        || (new_id == models_dev::CUSTOM_PROVIDER_ID
            && current_id.is_empty()
            && matches!(old_mode, ProviderMode::Manual))
    {
        close_combos(ui);
        ui.open = None;
        return;
    }
    let old_slot = current_id;
    if !matches!(old_mode, ProviderMode::Unpicked) {
        let s = &ui.settings.remote_transcription.custom;
        let draft = ProviderDraft {
            protocol: s.protocol,
            base_url: s.base_url.clone(),
            model_id: s.model_id.clone(),
            image_input: s.image_input,
            variant: s.variant.clone(),
        };
        ui.picker
            .remote
            .custom
            .drafts
            .insert(draft_key(&old_slot), draft);
    }
    let live = ui.live();
    let (old_key, old_headers) = {
        let st = &ui.picker.remote.custom;
        let headers = parse_headers_json(&st.headers.text)
            .unwrap_or_else(|_| st.secrets.for_provider(&old_slot).headers);
        (st.api_key.text.clone(), headers)
    };
    write_slot_secrets(
        &mut ui.picker.remote.custom.secrets,
        &mut ui.picker.remote.custom.secrets_error,
        live,
        &old_slot,
        old_key,
        old_headers,
    );

    let new_draft = {
        let st = &ui.picker.remote.custom;
        if let Some(saved) = st.drafts.get(&draft_key(new_id)).cloned() {
            saved
        } else if new_id == models_dev::CUSTOM_PROVIDER_ID {
            ProviderDraft {
                protocol: CustomProtocol::OpenaiChat,
                base_url: String::new(),
                model_id: String::new(),
                image_input: true,
                variant: String::new(),
            }
        } else if let Some(prov) = models_dev::provider(new_id) {
            default_draft_for_provider(prov)
        } else {
            ProviderDraft {
                protocol: CustomProtocol::OpenaiChat,
                base_url: String::new(),
                model_id: String::new(),
                image_input: true,
                variant: String::new(),
            }
        }
    };
    ui.update(|settings| {
        let custom = &mut settings.remote_transcription.custom;
        custom.provider_id = new_id.to_owned();
        custom.protocol = new_draft.protocol;
        custom.base_url = new_draft.base_url.clone();
        custom.model_id = new_draft.model_id.clone();
        custom.image_input = new_draft.image_input;
        custom.variant = new_draft.variant.clone();
    });
    {
        let st = &mut ui.picker.remote.custom;
        let sec = st.secrets.for_provider(new_id);
        let h_text = headers_to_text(&sec.headers);
        st.api_key.text = sec.api_key.clone();
        st.mirror.api_key = sec.api_key;
        st.headers.text = h_text.clone();
        st.mirror.headers = h_text;
        st.active_headers = sec.headers;
        st.headers_invalid = false;
        st.base_url.text = new_draft.base_url.clone();
        st.mirror.base_url = new_draft.base_url;
        st.model.text = new_draft.model_id.clone();
        st.mirror.model = new_draft.model_id;
        st.base_url_invalid = false;
        st.loaded_slot = Some(new_id.to_owned());
    }
    close_combos(ui);
    ui.open = None;
}

fn select_catalog_model(ui: &mut Ui, prov: &'static models_dev::Provider, model_id: &str) {
    let Some(m) = prov.models.iter().find(|m| m.id == model_id) else {
        close_combos(ui);
        return;
    };
    let saved = ui.settings.remote_transcription.custom.clone();
    if m.id == saved.model_id.trim() {
        close_combos(ui);
        return;
    }
    let ep = m.default_endpoint();
    let ep_protocol = ep.map_or(prov.default_protocol, |e| e.protocol);
    let ep_base = ep.map_or_else(|| prov.default_base_url.clone(), |e| e.base_url.clone());
    let cur_url = saved.base_url.trim().to_owned();
    let was_custom = !cur_url.is_empty() && !matches_any_provider_default(prov, &cur_url);
    let next_url = if was_custom { cur_url } else { ep_base };
    let next_variant = lowest_variant(&m.to_remote_model(prov, Some(ep_protocol)));
    let next_image = m.image_input && ep_protocol.is_chat();
    ui.update(|settings| {
        let custom = &mut settings.remote_transcription.custom;
        custom.protocol = ep_protocol;
        custom.base_url = next_url.clone();
        custom.model_id = m.id.clone();
        custom.image_input = next_image;
        custom.variant = next_variant.clone();
    });
    {
        let st = &mut ui.picker.remote.custom;
        st.base_url.text = next_url.clone();
        st.mirror.base_url = next_url;
        st.model.text = m.id.clone();
        st.mirror.model = m.id.clone();
        st.base_url_invalid = false;
    }
    close_combos(ui);
    ui.open = None;
}

fn select_free_text_model(ui: &mut Ui, model_id: &str) {
    let id = model_id.trim().to_owned();
    ui.update(|settings| {
        settings.remote_transcription.custom.model_id = id.clone();
    });
    {
        let st = &mut ui.picker.remote.custom;
        st.model.text = id.clone();
        st.mirror.model = id;
    }
    close_combos(ui);
    ui.open = None;
}

mod rows;
pub(super) use rows::rows;

/// A configured Custom API profile for the picker's Custom scene.
pub(in crate::rune_ui) fn fixture_custom(ui: &mut Ui) {
    ui.settings.labs.remote_dictation = true;
    ui.settings.remote_transcription.backend = RemoteTranscriptionBackend::Custom;
    ui.settings.remote_transcription.use_for = crate::app_settings::RemoteUseFor {
        dictation: true,
        annotate: true,
    };
    ui.settings.remote_transcription.custom = CustomTranscriptionSettings {
        protocol: CustomProtocol::OpenaiChat,
        provider_id: String::new(),
        base_url: "https://api.openai.com/v1".into(),
        model_id: "gemini-helium".into(),
        image_input: true,
        variant: "high".into(),
        extra_body: String::new(),
    };
    let mirror = Mirror::from_settings(&ui.settings.remote_transcription.custom);
    ui.picker.remote.custom = State {
        initialized: true,
        secrets_loaded: true,
        base_url: TextEdit::new("https://api.openai.com/v1"),
        model: TextEdit::new("gemini-helium"),
        mirror,
        loaded_slot: Some(String::new()),
        ..State::default()
    };
}

/// Syncs the detached Custom API state with `ui` and puts it back.
pub(super) fn sync(ui: &mut Ui) -> bool {
    let mut state = std::mem::take(&mut ui.picker.remote.custom);
    let changed = state.sync(ui);
    ui.picker.remote.custom = state;
    changed
}
