//! The single searchable Model row and the Variant row shared by Console and
//! both OpenCode servers.

use rune::{El, text};

use super::super::super::Menu;
use super::super::super::Ui;
use super::super::super::controls::{self, Paint};
use super::super::super::general::quiet_select_sized;
use super::card::{remote_row, remote_row_extra};
use super::opencode::Catalog;
use super::opencode_remote::Catalog as RemoteCatalog;
use super::search_picker::{self, PickerChoice, PickerItem, PickerSpec};
use super::selection::{
    DEFAULT_PROVIDER, ModelSlot, default_model, disambiguate_labels, model_display, models_for,
    provider_display, provider_labels, providers, select_model_choice, select_width,
    variant_choices,
};
use crate::console::{RemoteModel, RemoteModelApi, RemoteModelCost};
use crate::desktop::i18n::{tr, tr_fill, tr_named};

/// The muted pricing line shown under Model: USD rates from the catalog's raw
/// numbers, token rates per million tokens and audio by its declared unit.
pub(super) fn cost_subtitle(cost: &RemoteModelCost) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut token_parts: Vec<String> = Vec::new();
    if let Some(price) = &cost.input {
        token_parts.push(tr_named("{price} in", &[("price", price)]));
    }
    if let Some(price) = &cost.output {
        token_parts.push(tr_named("{price} out", &[("price", price)]));
    }
    match (&cost.cache_read, &cost.cache_write) {
        (Some(read), None) => token_parts.push(tr_named("{price} cached", &[("price", read)])),
        (Some(read), Some(write)) => {
            token_parts.push(tr_named("{price} cache read", &[("price", read)]));
            token_parts.push(tr_named("{price} cache write", &[("price", write)]));
        }
        (None, Some(write)) => {
            token_parts.push(tr_named("{price} cache write", &[("price", write)]))
        }
        (None, None) => {}
    }
    if !token_parts.is_empty() {
        parts.push(format!("{}{}", token_parts.join(" · "), tr(" / M tokens")));
    }
    if let Some(price) = &cost.audio_input {
        let audio = match cost.audio_unit.as_deref() {
            Some("minute") => tr_named("{price} / min", &[("price", price)]),
            Some("second") => tr_named("{price} / s", &[("price", price)]),
            Some("character") => tr_named("{price} / M chars", &[("price", price)]),
            _ => tr_named("Audio {price} in / M tokens", &[("price", price)]),
        };
        parts.push(audio);
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Status-line pricing per token / audio unit, compact enough for a picker row.
pub(super) fn option_price(cost: &RemoteModelCost) -> Option<String> {
    match (&cost.input, &cost.output) {
        (Some(input), Some(output)) => Some(format!("{input} / {output} /M")),
        (Some(input), None) => Some(format!("{input} /M")),
        (None, Some(output)) => Some(format!("{output} /M")),
        (None, None) => cost.audio_input.as_ref().map(|price| {
            let unit = match cost.audio_unit.as_deref() {
                Some("minute") => " / min",
                Some("second") => " / s",
                Some("character") => " / M chars",
                _ => " /M",
            };
            format!("{price}{unit}")
        }),
    }
}

fn choose_choice(ui: &mut Ui, slot: ModelSlot, model: &RemoteModel) {
    select_model_choice(ui, slot, model);
    ui.open = None;
    super::close_model_combo(ui);
}

struct ModelChoice<'a> {
    model: &'a RemoteModel,
    /// Disambiguated name without the `(recommended)` suffix, shown on the trigger.
    name: String,
    /// Dropdown option label, including `(recommended)` for the default model.
    label: String,
    provider: String,
}

/// Every model in every provider, labeled and ordered for the single Model
/// picker: the catalog's recommended default first, then OpenCode's managed
/// provider, then other providers, sorted by provider display, model label,
/// and model ID.
fn model_choices<'a>(all: &'a [RemoteModel]) -> Vec<ModelChoice<'a>> {
    let keys = providers(all);
    let provider_names = provider_labels(all, &keys);
    let recommended = default_model(all);
    let choose = tr("Choose a model");
    let mut choices = Vec::new();
    for (provider_key, provider) in keys.into_iter().zip(provider_names) {
        let models = models_for(all, &provider_key);
        let items: Vec<(String, String)> = models
            .iter()
            .map(|model| {
                (
                    model.model_id.clone(),
                    model_display(all, &provider_key, &model.model_id),
                )
            })
            .collect();
        let labels = disambiguate_labels(&items, &[choose]);
        for (model, name) in models.into_iter().zip(labels) {
            let label = if recommended
                .is_some_and(|winner| winner.matches(&model.provider_key, &model.model_id))
            {
                tr_fill("{} (recommended)", &name)
            } else {
                name.clone()
            };
            choices.push(ModelChoice {
                model,
                name,
                label,
                provider: provider.clone(),
            });
        }
    }
    choices.sort_by(|left, right| {
        let left_default = recommended
            .is_some_and(|winner| winner.matches(&left.model.provider_key, &left.model.model_id));
        let right_default = recommended
            .is_some_and(|winner| winner.matches(&right.model.provider_key, &right.model.model_id));
        right_default
            .cmp(&left_default)
            .then_with(|| {
                let left_opencode = left.model.provider_key == DEFAULT_PROVIDER;
                let right_opencode = right.model.provider_key == DEFAULT_PROVIDER;
                right_opencode.cmp(&left_opencode)
            })
            .then_with(|| left.provider.cmp(&right.provider))
            .then_with(|| left.label.cmp(&right.label))
            .then_with(|| left.model.model_id.cmp(&right.model.model_id))
    });
    choices
}

fn slot_models(ui: &Ui, slot: ModelSlot) -> &[RemoteModel] {
    match slot {
        ModelSlot::Console => &ui.picker.remote.console.models,
        ModelSlot::Opencode => match &ui.picker.remote.opencode.catalog {
            Catalog::Ready(models) => models,
            _ => &[],
        },
        ModelSlot::OpencodeRemote => match &ui.picker.remote.opencode_remote.catalog {
            RemoteCatalog::Ready { models, .. } => models,
            _ => &[],
        },
    }
}

pub(super) fn controls(
    ui: &Ui,
    p: Paint,
    slot: ModelSlot,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let all = slot_models(ui, slot);
    let choices = model_choices(all);
    if choices.is_empty() {
        return Vec::new();
    }
    let (model_menu, variant_menu) = match slot {
        ModelSlot::Console => ("console-model", "console-variant"),
        ModelSlot::Opencode => ("opencode-model", "opencode-variant"),
        ModelSlot::OpencodeRemote => ("opencode-remote-model", "opencode-remote-variant"),
    };
    let selected = slot.get(&ui.settings.remote_transcription);
    let chosen_index = choices.iter().position(|choice| {
        choice
            .model
            .matches(selected.provider_key, selected.model_id)
    });
    let chosen = chosen_index.map(|index| &choices[index]);
    let (trigger_text, trigger_detail, placeholder) = match chosen {
        Some(choice) => (
            choice.name.clone(),
            (!choice.provider.is_empty()).then(|| choice.provider.clone()),
            false,
        ),
        None if !selected.model_id.trim().is_empty() => {
            let provider = if selected.provider_key.trim().is_empty() {
                String::new()
            } else {
                provider_display(all, selected.provider_key)
            };
            (
                selected.model_id.to_owned(),
                (!provider.is_empty()).then_some(provider),
                false,
            )
        }
        None => (tr("Choose a model").to_owned(), None, true),
    };
    let items: Vec<PickerItem> = choices
        .iter()
        .enumerate()
        .map(|(index, choice)| PickerItem {
            id: index.to_string(),
            label: choice.label.clone(),
            detail: choice.provider.clone(),
            group: choice.provider.clone(),
            trailing: choice.model.cost.as_ref().and_then(option_price),
            selected: chosen_index == Some(index),
        })
        .collect();
    let targets: Vec<(String, String)> = choices
        .iter()
        .map(|choice| {
            (
                choice.model.provider_key.clone(),
                choice.model.model_id.clone(),
            )
        })
        .collect();
    let combo = search_picker::picker(
        PickerSpec {
            key_prefix: model_menu,
            label: tr("Model").to_owned(),
            trigger_text,
            trigger_muted: placeholder,
            trigger_detail,
            search_placeholder: tr("Search available models").to_owned(),
            empty_copy: tr("No models match").to_owned(),
            show_group_headers: true,
            max_trigger,
            max_menu,
            allow_free_text: false,
        },
        &ui.picker.remote.model_combo,
        items,
        |ui: &mut Ui| &mut ui.picker.remote.model_combo,
        move |ui: &mut Ui, choice, _: &mut rune::Tx| {
            if let PickerChoice::Item(id) = choice
                && let Ok(index) = id.parse::<usize>()
                && let Some((provider_key, model_id)) = targets.get(index)
                && let Some(model) = slot_models(ui, slot)
                    .iter()
                    .find(|m| m.matches(provider_key, model_id))
                    .cloned()
            {
                choose_choice(ui, slot, &model);
            }
        },
        p,
        layer,
    );
    let pricing = chosen
        .and_then(|choice| choice.model.cost.as_ref())
        .and_then(cost_subtitle)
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
    let mut rows = vec![remote_row_extra(
        p,
        &format!("{model_menu}-row"),
        tr("Model"),
        pricing,
        combo,
    )];

    if let Some(choice) = chosen
        && choice.model.api != RemoteModelApi::Transcription
        && !(choice.model.variants.is_empty() && selected.variant.trim().is_empty())
    {
        let (variants, clean_labels, variant_index) =
            variant_choices(choice.model, selected.variant);
        let variant_labels: Vec<String> = variants.iter().map(|(_, label)| label.clone()).collect();
        let variant_width = select_width(p, &variant_labels, 160.0, max_menu);
        let picked = variants;
        let trigger_label = clean_labels.get(variant_index).cloned();
        let variant_select = quiet_select_sized(
            ui,
            p,
            Menu::Pick(variant_menu),
            variant_menu.into(),
            tr("Variant"),
            variant_labels,
            variant_index,
            move |ui, index| {
                let variant = picked
                    .get(index)
                    .map(|(raw, _)| raw.clone())
                    .unwrap_or_default();
                ui.update(|settings| {
                    slot.set_variant(&mut settings.remote_transcription, variant);
                });
            },
            layer,
            variant_width,
            None,
            trigger_label,
        )
        .max_w(max_trigger)
        .shrink()
        .min_w(0.0);
        rows.push(remote_row(
            p,
            &format!("{variant_menu}-row"),
            tr("Variant"),
            None,
            variant_select,
        ));
    }
    rows
}

/// The muted "no compatible models" row a backend's loaded empty catalog
/// shows.
pub(super) fn empty_row(p: Paint, key: &str, message: &str) -> El {
    rune::row()
        .key(key.to_owned())
        .px(controls::METRICS.row_px)
        .py(12.0)
        .min_w(0.0)
        .child(
            rune::text(message.to_owned())
                .key("no-models")
                .font(controls::DESCRIPTION)
                .color(p.muted())
                .wrap(),
        )
}

#[cfg(test)]
mod tests {
    use super::super::selection::model_display_by_id;
    use super::*;

    fn plain_model(provider: &str, id: &str) -> RemoteModel {
        RemoteModel {
            provider_key: provider.into(),
            provider_name: provider.into(),
            model_id: id.into(),
            name: id.into(),
            api: RemoteModelApi::Chat,
            image_input: false,
            variants: Vec::new(),
            cost: None,
        }
    }

    #[test]
    fn model_choices_order_and_label_models_with_recommended_first() {
        let all = vec![
            plain_model("anthropic", "sonnet"),
            plain_model("opencode", "audio-general"),
            plain_model("opencode", "gemini-helium"),
        ];
        let choices = model_choices(&all);
        assert_eq!(
            choices
                .iter()
                .map(|choice| (
                    choice.model.model_id.as_str(),
                    choice.label.as_str(),
                    choice.provider.as_str()
                ))
                .collect::<Vec<_>>(),
            [
                ("gemini-helium", "gemini-helium (recommended)", "OpenCode"),
                ("audio-general", "audio-general", "OpenCode"),
                ("sonnet", "sonnet", "Anthropic"),
            ]
        );

        struct RestoreEnglish;
        impl Drop for RestoreEnglish {
            fn drop(&mut self) {
                crate::desktop::i18n::apply(Some("en"));
            }
        }
        let _restore = RestoreEnglish;
        crate::desktop::i18n::apply(Some("zh"));
        let choices = model_choices(&all);
        assert_eq!(
            choices
                .iter()
                .map(|choice| choice.label.as_str())
                .collect::<Vec<_>>(),
            ["gemini-helium（推荐）", "audio-general", "sonnet"],
            "Chinese localized recommended suffix"
        );
        assert_eq!(
            choices
                .iter()
                .filter(|choice| choice.label.contains("推荐"))
                .count(),
            1,
            "only the default model is recommended"
        );
        let display = model_display_by_id(&all, Some("opencode"), "gemini-helium");
        assert_eq!(
            display, "gemini-helium",
            "summary and history labels stay untouched"
        );
        assert!(!display.contains("推荐"));
    }
}
