//! Row builders for Custom API's Unpicked, Known, and Manual provider modes.

use rune::{El, TextEdit, Tx, text};

use super::super::super::super::Ui;
use super::super::super::super::controls::{self, ButtonKind, Paint};
use super::super::{card, custom_fields, model_rows, search_picker, selection};
use super::{
    ProviderMode, State, known_default_base_url, matches_any_provider_default, provider_mode,
    select_catalog_model, select_free_text_model, switch_provider,
};
use crate::app_settings::CustomProtocol;
use crate::console::RemoteModelApi;
use crate::desktop::i18n::tr;
use crate::models_dev;

const FIELD_W: f32 = 260.0;

fn provider_items(selected_id: &str) -> Vec<search_picker::PickerItem> {
    let popular_group = tr("Popular").to_owned();
    let all_group = tr("All providers").to_owned();
    let mut items = Vec::new();
    for id in models_dev::POPULAR_PROVIDERS {
        if let Some(p) = models_dev::provider(id) {
            items.push(search_picker::PickerItem {
                id: p.id.clone(),
                label: p.name.clone(),
                detail: p.id.clone(),
                group: popular_group.clone(),
                trailing: None,
                selected: p.id == selected_id,
            });
        }
    }
    let mut others: Vec<&'static models_dev::Provider> = models_dev::providers()
        .iter()
        .filter(|p| !models_dev::POPULAR_PROVIDERS.contains(&p.id.as_str()))
        .collect();
    others.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    for p in others {
        items.push(search_picker::PickerItem {
            id: p.id.clone(),
            label: p.name.clone(),
            detail: p.id.clone(),
            group: all_group.clone(),
            trailing: None,
            selected: p.id == selected_id,
        });
    }
    items.push(search_picker::PickerItem {
        id: models_dev::CUSTOM_PROVIDER_ID.to_owned(),
        label: tr("Custom provider").to_owned(),
        detail: "manual local server ollama vllm litellm proxy custom".to_owned(),
        group: tr("Other").to_owned(),
        trailing: None,
        selected: selected_id == models_dev::CUSTOM_PROVIDER_ID,
    });
    items
}

fn provider_picker(
    ui: &Ui,
    p: Paint,
    selected_id: &str,
    trigger: (String, bool),
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> El {
    search_picker::picker(
        search_picker::PickerSpec {
            key_prefix: "custom-provider",
            label: tr("Provider").to_owned(),
            trigger_text: trigger.0,
            trigger_muted: trigger.1,
            trigger_detail: None,
            search_placeholder: tr("Search providers").to_owned(),
            empty_copy: tr("No providers match").to_owned(),
            show_group_headers: true,
            max_trigger,
            max_menu,
            allow_free_text: false,
        },
        &ui.picker.remote.custom.provider_combo,
        provider_items(selected_id),
        |ui: &mut Ui| &mut ui.picker.remote.custom.provider_combo,
        |ui: &mut Ui, choice, _: &mut Tx| {
            if let search_picker::PickerChoice::Item(id) = choice {
                switch_provider(ui, &id);
            }
        },
        p,
        layer,
    )
}

fn model_text_input(edit: &TextEdit, placeholder: String, p: Paint) -> El {
    rune_kit::TextInput::new(edit)
        .label(tr("Model"))
        .placeholder(placeholder)
        .width(Some(FIELD_W))
        .on_edit(|ui: &mut Ui| &mut ui.picker.remote.custom.model)
        .build(p.k)
        .key("custom-model")
}

fn api_key_input(edit: &TextEdit, placeholder: String, p: Paint) -> El {
    rune_kit::TextInput::new(edit)
        .secure()
        .label(tr("API key"))
        .placeholder(placeholder)
        .width(Some(FIELD_W))
        .on_edit(|ui: &mut Ui| &mut ui.picker.remote.custom.api_key)
        .build(p.k)
        .key("custom-api-key")
}

fn image_toggle(ui: &Ui, p: Paint) -> El {
    controls::toggle_row(
        p,
        "custom-image-input",
        tr("Supports image input"),
        Some(tr("Allow screenshots and annotated frames with this model")),
        ui.settings.remote_transcription.custom.image_input,
        |ui| {
            ui.update(|settings| {
                settings.remote_transcription.custom.image_input =
                    !settings.remote_transcription.custom.image_input;
            });
        },
    )
}

fn json_fields_rows(state: &State, protocol: CustomProtocol, p: Paint) -> Vec<El> {
    let deepgram_note = if protocol == CustomProtocol::Deepgram {
        Some(tr("Deepgram sends audio directly and does not accept a JSON body").to_owned())
    } else {
        None
    };
    vec![
        custom_fields::json_field(
            p,
            "custom-headers",
            tr("Custom headers (JSON)"),
            "{\"X-Title\": \"Hex\"}",
            &state.headers,
            state.headers_invalid,
            "custom-headers-error",
            tr("Custom headers must be valid JSON with string values").to_owned(),
            None,
            |ui: &mut Ui| &mut ui.picker.remote.custom.headers,
        ),
        custom_fields::json_field(
            p,
            "custom-body",
            tr("Custom body (JSON)"),
            "{\"temperature\": 0}",
            &state.body,
            state.body_invalid,
            "custom-body-error",
            tr("Custom body must be a valid JSON object").to_owned(),
            deepgram_note,
            |ui: &mut Ui| &mut ui.picker.remote.custom.body,
        ),
    ]
}

fn unpicked_rows(
    ui: &Ui,
    p: Paint,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let picker = provider_picker(
        ui,
        p,
        "",
        (tr("Choose a provider").to_owned(), true),
        max_trigger,
        max_menu,
        layer,
    );
    vec![card::remote_row_extra(
        p,
        "custom-provider-row",
        tr("Provider"),
        Vec::new(),
        picker,
    )]
}

fn variant_effort_row(
    ui: &Ui,
    p: Paint,
    choices: Vec<(String, String)>,
    trigger_label: Option<String>,
    selected: usize,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> El {
    custom_fields::variant_row(
        ui,
        p,
        choices,
        trigger_label,
        selected,
        max_menu,
        layer,
        |ui: &mut Ui, raw: String| {
            ui.update(|settings| settings.remote_transcription.custom.variant = raw);
        },
    )
}

fn known_rows(
    ui: &Ui,
    p: Paint,
    prov: &'static models_dev::Provider,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let st = &ui.picker.remote.custom;
    let custom = &ui.settings.remote_transcription.custom;
    let matched = prov.models.iter().find(|m| m.id == custom.model_id.trim());
    let default_url = known_default_base_url(prov, custom);
    let provider_sub =
        if !custom.base_url.trim().is_empty() && custom.base_url.trim() != default_url.as_str() {
            vec![
                text(tr("Custom base URL"))
                    .key("base-url-note")
                    .font(controls::DESCRIPTION)
                    .color(p.muted())
                    .shrink()
                    .min_w(0.0)
                    .wrap(),
            ]
        } else {
            Vec::new()
        };
    let picker = provider_picker(
        ui,
        p,
        prov.id.as_str(),
        (prov.name.clone(), false),
        max_trigger,
        max_menu,
        layer,
    );
    let mut rows = vec![card::remote_row_extra(
        p,
        "custom-provider-row",
        tr("Provider"),
        provider_sub,
        picker,
    )];

    let api_input = api_key_input(
        &st.api_key,
        prov.env
            .clone()
            .unwrap_or_else(|| tr("Enter API key").to_owned()),
        p,
    );
    rows.push(custom_fields::field_row(
        p,
        "custom-api-key-row",
        tr("API key"),
        api_input,
        st.secrets_error
            .as_ref()
            .map(|error| ("custom-secrets-error", error.clone())),
    ));

    if !prov.models.is_empty() {
        let has_chat = prov.models.iter().any(|m| m.api == RemoteModelApi::Chat);
        let has_asr = prov.models.iter().any(|m| m.api != RemoteModelApi::Chat);
        let mut ordered: Vec<&models_dev::Model> = prov.models.iter().collect();
        ordered.sort_by(|a, b| {
            let a_asr = a.api != RemoteModelApi::Chat;
            let b_asr = b.api != RemoteModelApi::Chat;
            a_asr.cmp(&b_asr).then_with(|| a.name.cmp(&b.name))
        });
        let mut items = Vec::with_capacity(ordered.len());
        for m in &ordered {
            let group = if m.api == RemoteModelApi::Chat {
                tr("Chat")
            } else {
                tr("Transcription")
            };
            let label = if m.name.trim().is_empty() {
                m.id.clone()
            } else {
                m.name.clone()
            };
            items.push(search_picker::PickerItem {
                id: m.id.clone(),
                label,
                detail: m.id.clone(),
                group: group.to_owned(),
                trailing: m.cost.as_ref().and_then(model_rows::option_price),
                selected: matched.is_some_and(|sm| sm.id == m.id),
            });
        }
        let (trigger_text, trigger_muted) = if let Some(m) = matched {
            let name = if m.name.trim().is_empty() {
                m.id.clone()
            } else {
                m.name.clone()
            };
            (name, false)
        } else if !custom.model_id.trim().is_empty() {
            (custom.model_id.trim().to_owned(), false)
        } else {
            (tr("Choose a model").to_owned(), true)
        };
        let picker = search_picker::picker(
            search_picker::PickerSpec {
                key_prefix: "custom-model",
                label: tr("Model").to_owned(),
                trigger_text,
                trigger_muted,
                trigger_detail: None,
                search_placeholder: tr("Search available models").to_owned(),
                empty_copy: tr("No models match").to_owned(),
                show_group_headers: has_chat && has_asr,
                max_trigger,
                max_menu,
                allow_free_text: true,
            },
            &st.model_combo,
            items,
            |ui: &mut Ui| &mut ui.picker.remote.custom.model_combo,
            move |ui: &mut Ui, choice, _: &mut Tx| match choice {
                search_picker::PickerChoice::Item(id) => select_catalog_model(ui, prov, &id),
                search_picker::PickerChoice::FreeText(id) => select_free_text_model(ui, &id),
            },
            p,
            layer,
        );
        let pricing_extra = matched
            .and_then(|m| m.cost.as_ref())
            .and_then(model_rows::cost_subtitle)
            .into_iter()
            .map(|price| {
                text(price)
                    .key("pricing")
                    .font(p.tabular(controls::DESCRIPTION))
                    .color(p.muted())
                    .shrink()
                    .min_w(0.0)
                    .wrap()
            })
            .collect();
        rows.push(card::remote_row_extra(
            p,
            "custom-model-row",
            tr("Model"),
            pricing_extra,
            picker,
        ));
    } else {
        let input = model_text_input(&st.model, tr("Enter model ID").to_owned(), p);
        rows.push(custom_fields::field_row(
            p,
            "custom-model-row",
            tr("Model"),
            input,
            None,
        ));
    }

    if custom.protocol.is_chat()
        && let Some(ep) = matched.and_then(|m| m.endpoint(custom.protocol))
        && !ep.variants.is_empty()
        && let Some(remote) = matched.map(|m| m.to_remote_model(prov, Some(custom.protocol)))
    {
        let (choices, clean_labels, selected) =
            selection::variant_choices(&remote, &custom.variant);
        rows.push(variant_effort_row(
            ui,
            p,
            choices,
            clean_labels.get(selected).cloned(),
            selected,
            max_menu,
            layer,
        ));
    }

    rows.push(custom_fields::advanced_toggle(p, st.advanced_open));
    if st.advanced_open {
        let overridden =
            !custom.base_url.trim().is_empty() && custom.base_url.trim() != default_url.as_str();
        let reset = overridden.then(|| {
            let target = default_url.clone();
            card::row_button_enabled(
                p,
                "custom-reset-base-url",
                tr("Reset"),
                ButtonKind::Secondary,
                true,
                move |ui: &mut Ui, _: &mut Tx| {
                    ui.update(|settings| {
                        settings.remote_transcription.custom.base_url = target.clone();
                    });
                    let st = &mut ui.picker.remote.custom;
                    st.base_url.text = target.clone();
                    st.mirror.base_url = target.clone();
                    st.base_url_invalid = false;
                },
            )
        });
        rows.push(custom_fields::base_url_row(
            p,
            &st.base_url,
            default_url.clone(),
            st.base_url_invalid,
            reset,
        ));

        let protocol_options: Vec<CustomProtocol> = if prov.models.is_empty() {
            Vec::new()
        } else if let Some(m) = matched {
            if m.endpoints.len() > 1 {
                m.endpoints.iter().map(|ep| ep.protocol).collect()
            } else {
                Vec::new()
            }
        } else {
            CustomProtocol::ALL.to_vec()
        };
        if !protocol_options.is_empty() {
            rows.push(custom_fields::protocol_row(
                ui,
                p,
                &protocol_options,
                custom.protocol,
                max_menu,
                layer,
                move |ui: &mut Ui, next: CustomProtocol| {
                    let cur = ui.settings.remote_transcription.custom.clone();
                    let m_cur = prov.models.iter().find(|m| m.id == cur.model_id.trim());
                    let prev_default = m_cur
                        .and_then(|m| m.endpoint(cur.protocol))
                        .map_or_else(|| prov.default_base_url.clone(), |ep| ep.base_url.clone());
                    let new_ep = m_cur.and_then(|m| m.endpoint(next));
                    let cur_url = cur.base_url.trim();
                    let is_custom_url = !cur_url.is_empty()
                        && cur_url != prev_default.as_str()
                        && !matches_any_provider_default(prov, cur_url);
                    let next_url = match new_ep {
                        Some(ep) if !is_custom_url => ep.base_url.clone(),
                        _ if cur_url.is_empty() => next.default_base_url().to_owned(),
                        _ => cur.base_url.clone(),
                    };
                    let next_variant = match new_ep {
                        Some(ep) => {
                            if ep.variants.contains(&cur.variant) {
                                cur.variant.clone()
                            } else {
                                String::new()
                            }
                        }
                        None if next.is_chat() => cur.variant.clone(),
                        None => String::new(),
                    };
                    ui.update(|settings| {
                        let c = &mut settings.remote_transcription.custom;
                        c.protocol = next;
                        c.base_url = next_url.clone();
                        c.variant = next_variant;
                    });
                    let st = &mut ui.picker.remote.custom;
                    st.base_url.text = next_url.clone();
                    st.mirror.base_url = next_url;
                    st.base_url_invalid = false;
                },
            ));
        }

        if custom.protocol.is_chat() {
            rows.push(image_toggle(ui, p));
        }
        if custom.protocol.is_chat() && matched.is_none() && !custom.model_id.trim().is_empty() {
            let (choices, selected) = selection::effort_choices(&custom.variant);
            rows.push(variant_effort_row(
                ui, p, choices, None, selected, max_menu, layer,
            ));
        }
        rows.extend(json_fields_rows(st, custom.protocol, p));
    }
    rows
}

fn manual_rows(ui: &Ui, p: Paint, max_trigger: f32, max_menu: f32, layer: &mut Vec<El>) -> Vec<El> {
    let st = &ui.picker.remote.custom;
    let custom = &ui.settings.remote_transcription.custom;
    let protocol = custom.protocol;
    let trigger_text =
        if !custom.provider_id.is_empty() && custom.provider_id != models_dev::CUSTOM_PROVIDER_ID {
            custom.provider_id.clone()
        } else {
            tr("Custom provider").to_owned()
        };
    let picker = provider_picker(
        ui,
        p,
        custom.provider_id.as_str(),
        (trigger_text, false),
        max_trigger,
        max_menu,
        layer,
    );
    let mut rows = vec![card::remote_row_extra(
        p,
        "custom-provider-row",
        tr("Provider"),
        Vec::new(),
        picker,
    )];

    rows.push(custom_fields::protocol_row(
        ui,
        p,
        &CustomProtocol::ALL,
        protocol,
        max_menu,
        layer,
        move |ui: &mut Ui, next: CustomProtocol| {
            let old = ui.settings.remote_transcription.custom.protocol;
            let cur = ui.picker.remote.custom.base_url.text.trim().to_owned();
            let auto = cur.is_empty() || cur == old.default_base_url();
            let url = if auto {
                next.default_base_url().to_owned()
            } else {
                cur
            };
            ui.update(|settings| {
                let c = &mut settings.remote_transcription.custom;
                c.protocol = next;
                if auto {
                    c.base_url = url.clone();
                }
            });
            let st = &mut ui.picker.remote.custom;
            if auto {
                st.base_url.text = url.clone();
                st.mirror.base_url = url;
                st.base_url_invalid = false;
            }
        },
    ));

    rows.push(custom_fields::base_url_row(
        p,
        &st.base_url,
        protocol.default_base_url().to_owned(),
        st.base_url_invalid,
        None,
    ));
    rows.push(custom_fields::field_row(
        p,
        "custom-api-key-row",
        tr("API key"),
        api_key_input(&st.api_key, tr("Optional for local servers").to_owned(), p),
        st.secrets_error
            .as_ref()
            .map(|error| ("custom-secrets-error", error.clone())),
    ));
    rows.push(custom_fields::field_row(
        p,
        "custom-model-row",
        tr("Model"),
        model_text_input(&st.model, tr("Enter model ID").to_owned(), p),
        None,
    ));
    if protocol.is_chat() {
        rows.push(image_toggle(ui, p));
        let (choices, selected) = selection::effort_choices(&custom.variant);
        rows.push(variant_effort_row(
            ui, p, choices, None, selected, max_menu, layer,
        ));
    }
    rows.push(custom_fields::advanced_toggle(p, st.advanced_open));
    if st.advanced_open {
        rows.extend(json_fields_rows(st, protocol, p));
    }
    rows
}

pub(in crate::rune_ui::picker::remote) fn rows(
    ui: &Ui,
    p: Paint,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    match provider_mode(ui) {
        ProviderMode::Unpicked => unpicked_rows(ui, p, max_trigger, max_menu, layer),
        ProviderMode::Known(prov) => known_rows(ui, p, prov, max_trigger, max_menu, layer),
        ProviderMode::Manual => manual_rows(ui, p, max_trigger, max_menu, layer),
    }
}
