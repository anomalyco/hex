//! Remote Dictation catalog choices, widths, and shared picker fixtures.

use super::super::super::controls::Paint;
use super::super::super::general::quiet_select_width;
use super::console::BalanceState;
use crate::app_settings::{
    OpencodeRemoteTranscriptionSettings, RemoteTranscriptionBackend, RemoteTranscriptionSettings,
};
use crate::console::{RemoteModel, RemoteModelApi, RemoteModelCost};
use crate::desktop::i18n::{tr, tr_fill};
use crate::desktop::opencode_catalog::provider_label;
use crate::rune_ui::Ui;

/// A provider's display name from the catalog, else the key's humanized name.
pub(in crate::rune_ui) fn provider_display(models: &[RemoteModel], provider_key: &str) -> String {
    let named = models
        .iter()
        .filter(|model| model.provider_key == provider_key)
        .find_map(|model| {
            let name = model.provider_name.trim();
            (!name.is_empty() && name != provider_key).then(|| name.to_owned())
        });
    named.unwrap_or_else(|| provider_label(provider_key))
}

/// A model's display name from the catalog, else its saved ID.
pub(in crate::rune_ui) fn model_display(
    models: &[RemoteModel],
    provider_key: &str,
    model_id: &str,
) -> String {
    models
        .iter()
        .find(|model| model.matches(provider_key, model_id))
        .and_then(|model| {
            let name = model.name.trim();
            (!name.is_empty()).then(|| name.to_owned())
        })
        .unwrap_or_else(|| model_id.to_owned())
}

/// Resolve a model name by provider, or by a unique model ID when unpinned.
#[cfg(test)]
pub(in crate::rune_ui) fn model_display_by_id(
    models: &[RemoteModel],
    provider_key: Option<&str>,
    model_id: &str,
) -> String {
    if let Some(provider_key) = provider_key {
        return model_display(models, provider_key, model_id);
    }
    let mut matches = models.iter().filter(|model| model.model_id == model_id);
    match (matches.next(), matches.next()) {
        (Some(model), None) => {
            let name = model.name.trim();
            if name.is_empty() {
                model_id.to_owned()
            } else {
                name.to_owned()
            }
        }
        _ => model_id.to_owned(),
    }
}

/// A reasoning effort's human-readable label; persisted values stay raw.
pub(in crate::rune_ui) fn variant_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
        return tr("Default").to_owned();
    }
    for (id, label) in [
        ("none", "None"),
        ("minimal", "Minimal"),
        ("low", "Low"),
        ("medium", "Medium"),
        ("high", "High"),
        ("xhigh", "XHigh"),
        ("max", "Max"),
    ] {
        if trimmed.eq_ignore_ascii_case(id) {
            return label.to_owned();
        }
    }
    let words: Vec<String> = trimmed
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut characters = part.chars();
            characters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(characters).collect()
            })
        })
        .collect();
    if words.is_empty() {
        trimmed.to_owned()
    } else {
        words.join(" ")
    }
}

/// Disambiguate repeated or reserved labels for label-based choice lookup.
pub(in crate::rune_ui) fn disambiguate_labels(
    items: &[(String, String)],
    reserved: &[&str],
) -> Vec<String> {
    items
        .iter()
        .map(|(id, display_name)| {
            let count = items
                .iter()
                .filter(|(_, other)| other == display_name)
                .count();
            let reserved_hit = reserved.iter().any(|slot| slot == display_name);
            if (count == 1 && !reserved_hit) || display_name == id {
                display_name.clone()
            } else {
                format!("{display_name} · {id}")
            }
        })
        .collect()
}

/// Fit a quiet select's labels between a readable floor and the card rail.
pub(super) fn select_width(p: Paint, labels: &[String], min_width: f32, max_width: f32) -> f32 {
    quiet_select_width(p, labels).clamp(min_width.min(max_width), max_width)
}

/// Variant choices (raw, label) with Default first and any saved stale ID appended.
pub(super) fn variant_choices(model: &RemoteModel, saved: &str) -> (Vec<(String, String)>, usize) {
    let saved = saved.trim();
    let default_label = tr("Default");
    let default = saved.is_empty() || saved.eq_ignore_ascii_case("default");
    let mut raw_values: Vec<String> = model.variants.to_vec();
    if !default
        && !model
            .variants
            .iter()
            .any(|variant| variant.as_str() == saved)
    {
        raw_values.push(saved.to_owned());
    }
    let items: Vec<(String, String)> = raw_values
        .into_iter()
        .map(|raw| {
            let label = variant_label(&raw);
            (raw, label)
        })
        .collect();
    let recommended = lowest_variant(model);
    let labels = disambiguate_labels(&items, &[default_label]);
    let mut choices = vec![(String::new(), default_label.to_owned())];
    choices.extend(items.into_iter().zip(labels).map(|((raw, _), label)| {
        let label = if !recommended.is_empty() && raw == recommended {
            tr_fill("{} (recommended)", &label)
        } else {
            label
        };
        (raw, label)
    }));
    let selected = if default {
        0
    } else {
        choices
            .iter()
            .position(|(raw, _)| raw == saved)
            .unwrap_or(0)
    };
    (choices, selected)
}

/// The fixed effort list for Custom API chat protocols, keeping a saved
/// effort the standard list lacks.
pub(super) fn effort_choices(saved: &str) -> (Vec<(String, String)>, usize) {
    let saved = saved.trim();
    let default_label = tr("Default");
    let default = saved.is_empty() || saved.eq_ignore_ascii_case("default");
    let mut choices: Vec<(String, String)> =
        std::iter::once((String::new(), default_label.to_owned()))
            .chain(
                EFFORT_ORDER
                    .iter()
                    .map(|effort| ((*effort).to_owned(), variant_label(effort))),
            )
            .collect();
    if !default
        && !EFFORT_ORDER
            .iter()
            .any(|known| known.eq_ignore_ascii_case(saved))
    {
        choices.push((saved.to_owned(), variant_label(saved)));
    }
    let selected = if default {
        0
    } else {
        choices
            .iter()
            .position(|(raw, _)| raw == saved)
            .unwrap_or(0)
    };
    (choices, selected)
}

pub(super) fn providers(models: &[RemoteModel]) -> Vec<String> {
    let mut providers: Vec<String> = models
        .iter()
        .map(|model| model.provider_key.clone())
        .collect();
    providers.sort();
    providers.dedup();
    providers
}

/// Provider dropdown labels, in the same provider-key order as `providers`.
pub(super) fn provider_labels(models: &[RemoteModel], providers: &[String]) -> Vec<String> {
    let items: Vec<(String, String)> = providers
        .iter()
        .map(|key| (key.clone(), provider_display(models, key)))
        .collect();
    disambiguate_labels(&items, &[])
}

pub(super) fn models_for(models: &[RemoteModel], provider: &str) -> Vec<RemoteModel> {
    let mut models: Vec<RemoteModel> = models
        .iter()
        .filter(|model| model.provider_key == provider)
        .cloned()
        .collect();
    models.sort_by(|left, right| left.model_id.cmp(&right.model_id));
    models
}

/// Console's General audio model: the first choice when no provider is saved.
pub(super) const DEFAULT_PROVIDER: &str = "opencode";
const DEFAULT_MODEL: &str = "gemini-helium";

/// Console's preferred order for a default choice: the general audio model,
/// then any managed chat model, then managed transcription, then remaining
/// chat, then anything else. Ties keep catalog (provider, model) order.
pub(super) fn default_model(models: &[RemoteModel]) -> Option<&RemoteModel> {
    models.iter().min_by_key(|model| {
        let managed = model.provider_key == DEFAULT_PROVIDER;
        if managed && model.model_id == DEFAULT_MODEL {
            0
        } else if managed && model.api == RemoteModelApi::Chat {
            1
        } else if managed && model.api == RemoteModelApi::Transcription {
            2
        } else if model.api == RemoteModelApi::Chat {
            3
        } else {
            4
        }
    })
}

/// Canonical reasoning efforts from lowest to highest; custom efforts rank
/// after them, keeping the first in catalog order.
pub(super) const EFFORT_ORDER: [&str; 7] =
    ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The lowest effort a model offers, returned as its original catalog string;
/// empty means Default or no reasoning support. Transcription never sends one.
pub(super) fn lowest_variant(model: &RemoteModel) -> String {
    if model.api == RemoteModelApi::Transcription {
        return String::new();
    }
    let mut best: Option<(usize, &str)> = None;
    for variant in &model.variants {
        let trimmed = variant.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
            continue;
        }
        let rank = EFFORT_ORDER
            .iter()
            .position(|known| trimmed.eq_ignore_ascii_case(known))
            .unwrap_or(EFFORT_ORDER.len());
        let better = match best {
            Some((best_rank, _)) => rank < best_rank,
            None => true,
        };
        if better {
            best = Some((rank, variant.as_str()));
        }
    }
    best.map(|(_, variant)| variant.to_owned())
        .unwrap_or_default()
}

/// Which saved remote model slot a selection row edits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ModelSlot {
    Console,
    Opencode,
    OpencodeRemote,
}

/// The provider, model, and variant a selection row reads from its slot.
pub(super) struct SelectedModel<'a> {
    pub(super) provider_key: &'a str,
    pub(super) model_id: &'a str,
    pub(super) variant: &'a str,
}

impl ModelSlot {
    pub(super) fn get(self, settings: &RemoteTranscriptionSettings) -> SelectedModel<'_> {
        match self {
            Self::Console => SelectedModel {
                provider_key: &settings.console.provider_key,
                model_id: &settings.console.model_id,
                variant: &settings.console.variant,
            },
            Self::Opencode => SelectedModel {
                provider_key: &settings.opencode.provider_key,
                model_id: &settings.opencode.model_id,
                variant: &settings.opencode.variant,
            },
            Self::OpencodeRemote => SelectedModel {
                provider_key: &settings.opencode_remote.provider_key,
                model_id: &settings.opencode_remote.model_id,
                variant: &settings.opencode_remote.variant,
            },
        }
    }

    fn fields_mut(
        self,
        settings: &mut RemoteTranscriptionSettings,
    ) -> (
        &mut String,
        &mut String,
        &mut String,
        &mut RemoteModelApi,
        &mut Option<bool>,
    ) {
        match self {
            Self::Console => (
                &mut settings.console.provider_key,
                &mut settings.console.model_id,
                &mut settings.console.variant,
                &mut settings.console.api,
                &mut settings.console.image_input,
            ),
            Self::Opencode => (
                &mut settings.opencode.provider_key,
                &mut settings.opencode.model_id,
                &mut settings.opencode.variant,
                &mut settings.opencode.api,
                &mut settings.opencode.image_input,
            ),
            Self::OpencodeRemote => (
                &mut settings.opencode_remote.provider_key,
                &mut settings.opencode_remote.model_id,
                &mut settings.opencode_remote.variant,
                &mut settings.opencode_remote.api,
                &mut settings.opencode_remote.image_input,
            ),
        }
    }

    fn select_fields(
        self,
        settings: &mut RemoteTranscriptionSettings,
        provider: String,
        model: &RemoteModel,
    ) -> bool {
        let (provider_key, model_id, variant, api, image_input) = self.fields_mut(settings);
        let changed = *provider_key != provider || *model_id != model.model_id;
        *provider_key = provider;
        *model_id = model.model_id.clone();
        *api = model.api;
        *image_input = Some(model.image_input);
        if changed {
            *variant = lowest_variant(model);
        } else if model.api == RemoteModelApi::Transcription {
            variant.clear();
        }
        changed
    }

    pub(super) fn set_variant(self, settings: &mut RemoteTranscriptionSettings, value: String) {
        let (_, _, variant, _, _) = self.fields_mut(settings);
        *variant = value;
    }

    fn saved(
        self,
        settings: &RemoteTranscriptionSettings,
    ) -> (String, String, String, RemoteModelApi, Option<bool>) {
        match self {
            Self::Console => (
                settings.console.provider_key.clone(),
                settings.console.model_id.clone(),
                settings.console.variant.clone(),
                settings.console.api,
                settings.console.image_input,
            ),
            Self::Opencode => (
                settings.opencode.provider_key.clone(),
                settings.opencode.model_id.clone(),
                settings.opencode.variant.clone(),
                settings.opencode.api,
                settings.opencode.image_input,
            ),
            Self::OpencodeRemote => (
                settings.opencode_remote.provider_key.clone(),
                settings.opencode_remote.model_id.clone(),
                settings.opencode_remote.variant.clone(),
                settings.opencode_remote.api,
                settings.opencode_remote.image_input,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn store(
        self,
        settings: &mut RemoteTranscriptionSettings,
        provider_key: String,
        model_id: String,
        variant: String,
        api: RemoteModelApi,
        image_input: Option<bool>,
    ) {
        let (pk, mid, var, a, img) = self.fields_mut(settings);
        *pk = provider_key;
        *mid = model_id;
        *var = variant;
        *a = api;
        *img = image_input;
    }

    pub(super) fn suppress_default(self, ui: &mut Ui) -> &mut bool {
        match self {
            Self::Console => &mut ui.picker.remote.console.suppress_default,
            Self::Opencode => &mut ui.picker.remote.opencode.suppress_default,
            Self::OpencodeRemote => &mut ui.picker.remote.opencode_remote.suppress_default,
        }
    }
}

/// Reconciles a freshly loaded catalog with the saved model choice for `slot`:
/// sync capability fields, keep a stale provider/model when the catalog dropped
/// it, or choose the preferred model when the slot is empty or the provider is
/// unknown.
pub(super) fn reconcile_catalog(ui: &mut Ui, slot: ModelSlot, models: &[RemoteModel]) {
    let saved = slot.saved(&ui.settings.remote_transcription);
    let (saved_provider, saved_model, saved_variant, saved_api, saved_image) = saved.clone();
    let suppress = *slot.suppress_default(ui);
    if let Some(model) = models
        .iter()
        .find(|model| model.matches(&saved_provider, &saved_model))
    {
        let variant = if model.api == RemoteModelApi::Transcription {
            String::new()
        } else {
            saved_variant.clone()
        };
        let next = (
            saved_provider.clone(),
            saved_model.clone(),
            variant,
            model.api,
            Some(model.image_input),
        );
        let differs = (
            saved_provider,
            saved_model,
            saved_variant,
            saved_api,
            saved_image,
        ) != next;
        if differs {
            let (provider, model_id, variant, api, image_input) = next;
            ui.update(|settings| {
                slot.store(
                    &mut settings.remote_transcription,
                    provider,
                    model_id,
                    variant,
                    api,
                    image_input,
                );
            });
        }
        return;
    }
    let provider_is_known = models
        .iter()
        .any(|model| model.provider_key == saved_provider);
    let empty_needs_default = saved_model.trim().is_empty() && !suppress;
    let use_preferred = empty_needs_default || !provider_is_known;
    let next = if use_preferred {
        default_model(models).map_or_else(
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
            saved_provider.clone(),
            String::new(),
            String::new(),
            RemoteModelApi::Chat,
            None,
        )
    };
    let next_suppress = !use_preferred && provider_is_known;
    let differs = (
        saved_provider,
        saved_model,
        saved_variant,
        saved_api,
        saved_image,
    ) != next;
    if differs {
        let (provider, model_id, variant, api, image_input) = next;
        if ui.update(|settings| {
            slot.store(
                &mut settings.remote_transcription,
                provider,
                model_id,
                variant,
                api,
                image_input,
            );
        }) {
            *slot.suppress_default(ui) = next_suppress;
        }
    } else if next_suppress != suppress {
        *slot.suppress_default(ui) = next_suppress;
    }
}

/// Saves a concrete provider/model pair with its API capability. A changed
/// model starts at its lowest reasoning effort; choosing the same model again
/// keeps its variant.
pub(super) fn select_model_choice(
    ui: &mut Ui,
    slot: ModelSlot,
    provider: String,
    model: RemoteModel,
) -> bool {
    let changed = ui.update(|settings| {
        slot.select_fields(&mut settings.remote_transcription, provider, &model);
    });
    if changed {
        match slot {
            ModelSlot::Console => ui.picker.remote.console.suppress_default = false,
            ModelSlot::Opencode => ui.picker.remote.opencode.suppress_default = false,
            ModelSlot::OpencodeRemote => ui.picker.remote.opencode_remote.suppress_default = false,
        }
    }
    changed
}

/// The account catalog fixture shared by the Console scenes and tests.
pub(super) fn console_models() -> Vec<RemoteModel> {
    vec![
        RemoteModel {
            provider_key: "opencode".into(),
            provider_name: "OpenCode".into(),
            model_id: "audio-general".into(),
            name: "General audio".into(),
            api: RemoteModelApi::Chat,
            image_input: false,
            variants: Vec::new(),
            cost: Some(RemoteModelCost {
                audio_input: Some("$0.00045".into()),
                audio_unit: Some("minute".into()),
                ..RemoteModelCost::default()
            }),
        },
        RemoteModel {
            provider_key: "opencode".into(),
            provider_name: "OpenCode".into(),
            model_id: "audio-vision".into(),
            name: "Vision audio".into(),
            api: RemoteModelApi::Chat,
            image_input: true,
            variants: vec!["low".into(), "medium".into(), "high".into()],
            cost: Some(RemoteModelCost {
                input: Some("$1.50".into()),
                output: Some("$7.50".into()),
                cache_read: Some("$0.075".into()),
                ..RemoteModelCost::default()
            }),
        },
    ]
}

/// The balance fixture shown in the Console scene: $12.35 prepaid.
pub(super) fn fixture_balance() -> crate::console::ConsoleBalance {
    crate::console::ConsoleBalance {
        balance_micro_cents: Some(1_235_000_000),
        billing_mode: Some("prepaid".into()),
        funded: true,
        overdue: false,
        auto_recharge_enabled: false,
    }
}

/// General's signed-in Console card with the catalog and account state a
/// scene needs.
pub(in crate::rune_ui) fn fixture(ui: &mut Ui) {
    ui.settings.labs.remote_dictation = true;
    ui.settings.remote_transcription.backend = RemoteTranscriptionBackend::Console;
    ui.settings.remote_transcription.use_for = crate::app_settings::RemoteUseFor {
        dictation: true,
        annotate: true,
    };
    ui.picker.remote.console.auth = super::console::AuthState::SignedIn;
    ui.picker.remote.console.models = console_models();
    ui.picker.remote.console.models_loaded = true;
    ui.picker.remote.console.balance = BalanceState::Loaded(fixture_balance());
    ui.settings.remote_transcription.console.provider_key = "opencode".into();
    ui.settings.remote_transcription.console.model_id = "audio-vision".into();
}

/// The signed-out Console card showing the device authorization block.
pub(in crate::rune_ui) fn fixture_device(ui: &mut Ui) {
    fixture(ui);
    ui.picker.remote.console.auth = super::console::AuthState::SignedOut;
    ui.picker.remote.console.models.clear();
    ui.picker.remote.console.models_loaded = false;
    ui.picker.remote.console.balance = BalanceState::Unknown;
    ui.picker.remote.console.device = Some(crate::console::fixture_device_authorization());
}

/// The remote OpenCode card: connected with its own catalog and selection.
pub(in crate::rune_ui) fn fixture_opencode_remote(ui: &mut Ui) {
    let base_url = "https://opencode.example.com";
    ui.settings.labs.remote_dictation = true;
    ui.settings.remote_transcription.backend = RemoteTranscriptionBackend::OpencodeRemote;
    ui.picker.remote.opencode_remote_preferred = true;
    ui.settings.remote_transcription.use_for = crate::app_settings::RemoteUseFor {
        dictation: true,
        annotate: true,
    };
    ui.settings.remote_transcription.opencode_remote = OpencodeRemoteTranscriptionSettings {
        base_url: base_url.into(),
        provider_key: "opencode".into(),
        model_id: "audio-vision".into(),
        variant: "high".into(),
        api: RemoteModelApi::Chat,
        image_input: Some(true),
    };
    ui.picker.remote.opencode_remote =
        super::opencode_remote::fixture_state(base_url, console_models(), Some("1.2.3".into()));
}

/// The picker scene for the remote OpenCode card.
pub(in crate::rune_ui) fn fixture_opencode_remote_scene(ui: &mut Ui) {
    *ui = crate::rune_ui::scenes::mac_fixture();
    fixture_opencode_remote(ui);
    ui.open_modal(crate::rune_ui::Modal::RemoteDictation);
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn the_console_default_prefers_the_general_audio_model_and_a_stable_fallback() {
        let models = vec![
            model("anthropic", "sonnet", true),
            model("opencode", "audio-general", true),
            model("opencode", "gemini-helium", true),
        ];
        assert_eq!(
            default_model(&models).map(|model| model.wire_model()),
            Some("gemini-helium".into())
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
    fn the_variant_choices_show_default_then_efforts_and_keep_a_stale_id() {
        let mut model = model("opencode", "audio-vision", true);
        model.variants = vec!["low".into(), "high".into()];
        let (choices, selected) = variant_choices(&model, "");
        assert_eq!(
            choices,
            [
                (String::new(), tr("Default").to_owned()),
                ("low".to_owned(), tr_fill("{} (recommended)", "Low")),
                ("high".to_owned(), "High".to_owned()),
            ]
        );
        assert_eq!(selected, 0);

        let (choices, selected) = variant_choices(&model, "high");
        assert_eq!(selected, 2);
        assert_eq!(choices[selected].0, "high");
        assert_eq!(choices[selected].1, "High");

        let (_choices, selected) = variant_choices(&model, "default");
        assert_eq!(selected, 0);

        let (choices, selected) = variant_choices(&model, "ultra");
        assert_eq!(
            choices
                .last()
                .map(|(raw, label)| (raw.as_str(), label.as_str())),
            Some(("ultra", "Ultra"))
        );
        assert_eq!(
            choices[selected].1, "Ultra",
            "stale is never shown as Default"
        );
    }
}
