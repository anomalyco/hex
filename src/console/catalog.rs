//! The Console /api/v1/models catalog, narrowed to audio models Hex can
//! serve through Chat Completions or OpenAI-compatible audio transcriptions,
//! with each chat model's declared reasoning efforts.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteModelApi {
    #[default]
    Chat,
    Transcription,
}

impl RemoteModelApi {
    #[cfg(test)]
    pub const ALL: [Self; 2] = [Self::Chat, Self::Transcription];
}

/// Formatted USD rates for a model's billable units. Values are raw catalog
/// numbers in USD: per million tokens for text/cache/audio-token rates, or per
/// the declared audio unit otherwise. Unpriced fields stay `None`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemoteModelCost {
    pub input: Option<String>,
    pub output: Option<String>,
    pub cache_read: Option<String>,
    pub cache_write: Option<String>,
    pub audio_input: Option<String>,
    pub audio_unit: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteModel {
    pub provider_key: String,
    /// The provider's catalog display name, or its key when the catalog omits it.
    pub provider_name: String,
    pub model_id: String,
    pub name: String,
    pub api: RemoteModelApi,
    /// Whether the catalog declares JPEG or generic image input.
    pub image_input: bool,
    /// `capabilities.reasoning.effort` IDs in catalog order when the model
    /// supports reasoning; empty means Default only.
    pub variants: Vec<String>,
    /// Token or audio rates when the catalog declares them.
    pub cost: Option<RemoteModelCost>,
}

impl RemoteModel {
    /// The model ID Console's unified inference router expects. Managed
    /// OpenCode models alone are bare; Go and every BYOK provider are scoped.
    pub fn wire_model(&self) -> String {
        wire_model(&self.provider_key, &self.model_id)
    }

    pub fn matches(&self, provider_key: &str, model_id: &str) -> bool {
        self.provider_key == provider_key && self.model_id == model_id
    }
}

pub fn wire_model(provider_key: &str, model_id: &str) -> String {
    if provider_key == "opencode" {
        model_id.to_owned()
    } else {
        format!("{provider_key}/{model_id}")
    }
}

pub(crate) fn parse(document: &Value) -> Result<Vec<RemoteModel>, String> {
    let providers = document
        .as_object()
        .ok_or_else(|| "Console's model catalog is not an object".to_string())?;
    let mut models = Vec::new();
    for (provider_key, provider) in providers {
        let Some(entries) = provider.get("models").and_then(Value::as_object) else {
            continue;
        };
        let provider_name = provider
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(provider_key.as_str())
            .to_owned();
        for (model_id, model) in entries {
            let kind = model.get("type").and_then(Value::as_str);
            let deprecated = model.get("status").and_then(Value::as_str) == Some("deprecated");
            let audio = accepts_input(model, "audio", "wav");
            let text = declares_text_output(model);
            let chat = kind == Some("chat")
                && (has_protocol(model, "chat-completions")
                    || has_protocol(model, "generate-content"))
                && !deprecated
                && audio
                && text;
            let transcription = provider_key == "opencode"
                && kind == Some("transcription")
                && !deprecated
                && has_protocol(model, "transcriptions")
                && audio
                && text;
            if !chat && !transcription {
                continue;
            }
            if let Some(id) = model.get("id").and_then(Value::as_str)
                && id != model_id
            {
                // The selection key and model's own ID must not diverge: one
                // is persisted and the other is sent on the wire.
                continue;
            }
            let name = model
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(model_id.as_str())
                .to_owned();
            let (api, image_input, variants) = if transcription {
                (RemoteModelApi::Transcription, false, Vec::new())
            } else {
                (
                    RemoteModelApi::Chat,
                    accepts_input(model, "image", "jpeg"),
                    reasoning_variants(model),
                )
            };
            models.push(RemoteModel {
                provider_key: provider_key.clone(),
                provider_name: provider_name.clone(),
                model_id: model_id.clone(),
                name,
                api,
                image_input,
                variants,
                cost: parse_cost(model.get("cost")),
            });
        }
    }
    models.sort_by(|left, right| {
        (&left.provider_key, &left.model_id).cmp(&(&right.provider_key, &right.model_id))
    });
    Ok(models)
}

/// Whether the catalog exposes `protocol` for this model.
fn has_protocol(model: &Value, protocol: &str) -> bool {
    model
        .get("api")
        .and_then(Value::as_object)
        .is_some_and(|api| api.contains_key(protocol))
}

fn accepts_input(model: &Value, kind: &str, subtype: &str) -> bool {
    let generic = format!("{kind}/*");
    let exact = format!("{kind}/{subtype}");
    model
        .get("modalities")
        .and_then(|modalities| modalities.get("input"))
        .and_then(Value::as_array)
        .is_some_and(|input| {
            input
                .iter()
                .filter_map(Value::as_str)
                .any(|mime| mime == kind || mime == generic || mime == exact)
        })
}

fn declares_text_output(model: &Value) -> bool {
    model
        .get("modalities")
        .and_then(|modalities| modalities.get("output"))
        .and_then(Value::as_array)
        .is_some_and(|output| {
            output
                .iter()
                .filter_map(Value::as_str)
                .any(|mime| matches!(mime, "text" | "text/*" | "text/plain"))
        })
}

/// `capabilities.reasoning.effort` when the catalog declares reasoning
/// support: trimmed non-empty IDs, without its "default" pseudo-choice, in
/// the catalog's order and once each.
fn reasoning_variants(model: &Value) -> Vec<String> {
    let Some(reasoning) = model
        .get("capabilities")
        .and_then(|capabilities| capabilities.get("reasoning"))
    else {
        return Vec::new();
    };
    if reasoning.get("supported").and_then(Value::as_bool) != Some(true) {
        return Vec::new();
    }
    let mut variants: Vec<String> = Vec::new();
    for effort in reasoning
        .get("effort")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|effort| !effort.is_empty() && !effort.eq_ignore_ascii_case("default"))
    {
        if !variants.iter().any(|known| known.as_str() == effort) {
            variants.push(effort.to_owned());
        }
    }
    variants
}

/// Formats a raw USD rate preserving catalog precision without scientific
/// notation: exact integers have no decimals, fractional values keep at least
/// two and trim trailing zeros beyond them.
pub(crate) fn format_usd_rate(value: f64) -> Option<String> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    if value == 0.0 {
        return Some("$0".to_owned());
    }
    if value.fract() == 0.0 {
        return Some(format!("${value:.0}"));
    }
    // `f64` Display never emits scientific notation.
    let mut text = format!("{value}");
    if !text.contains('.') {
        text.push_str(".00");
    } else {
        let decimals = text.split('.').nth(1).unwrap_or_default().len();
        if decimals < 2 {
            text.push_str(&"0".repeat(2 - decimals));
        } else {
            while text.ends_with('0') && text.split('.').nth(1).is_some_and(|part| part.len() > 2) {
                text.pop();
            }
        }
    }
    Some(format!("${text}"))
}

pub(crate) fn is_zero_rate(value: f64) -> bool {
    value == 0.0
}

fn rate(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_f64).and_then(format_usd_rate)
}

fn positive_rate(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_f64)
        .filter(|rate| *rate > 0.0)
        .and_then(format_usd_rate)
}

/// models.dev v2 cost: text input/output, positive cache read/write, and an
/// optional audio input rate and unit (default token). An audio-token price
/// identical to text input is redundant and dropped.
pub(crate) fn parse_cost(cost: Option<&Value>) -> Option<RemoteModelCost> {
    let cost = cost?;
    if !cost.is_object() {
        return None;
    }
    let text = cost.get("text");
    let input_node = text.and_then(|value| value.get("input"));
    let input = rate(input_node.and_then(|value| value.get("price")));
    let output = rate(
        text.and_then(|value| value.get("output"))
            .and_then(|value| value.get("price")),
    );
    let cache = input_node.and_then(|value| value.get("cache"));
    let cache_read = positive_rate(cache.and_then(|value| value.get("read")));
    let cache_write = positive_rate(cache.and_then(|value| value.get("write")));
    let audio_node = cost.get("audio").and_then(|value| value.get("input"));
    let mut audio_input = rate(audio_node.and_then(|value| value.get("price")));
    let mut audio_unit = audio_input.as_ref().map(|_| {
        audio_node
            .and_then(|value| value.get("unit"))
            .and_then(Value::as_str)
            .map(|unit| unit.trim().to_ascii_lowercase())
            .filter(|unit| !unit.is_empty())
            .unwrap_or_else(|| "token".to_owned())
    });
    if audio_unit.as_deref() == Some("token") && audio_input.is_some() && audio_input == input {
        audio_input = None;
        audio_unit = None;
    }
    let parsed = RemoteModelCost {
        input,
        output,
        cache_read,
        cache_write,
        audio_input,
        audio_unit,
    };
    if parsed.input.is_none()
        && parsed.output.is_none()
        && parsed.cache_read.is_none()
        && parsed.cache_write.is_none()
        && parsed.audio_input.is_none()
    {
        None
    } else {
        Some(parsed)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn model(protocol: &str) -> Value {
        json!({
            "id": "audio-model",
            "name": "Audio model",
            "type": "chat",
            "status": "active",
            "modalities": {"input": ["text", "audio/wav", "image/jpeg"], "output": ["text"]},
            "cost": {"text": {"input": {"price": 1.0, "cache": {"read": 0.1}}, "output": {"price": 2.0}}},
            "api": {protocol: {"base_url": "https://opencode.ai/inference/openai/v1"}}
        })
    }

    fn catalog(model: Value) -> Value {
        json!({"opencode": {"id": "opencode", "name": "OpenCode", "models": {"audio-model": model}}})
    }

    #[test]
    fn model_ids_follow_managed_go_and_byok_routing() {
        assert_eq!(wire_model("opencode", "gemini-x"), "gemini-x");
        assert_eq!(wire_model("opencode-go", "glm-x"), "opencode-go/glm-x");
        assert_eq!(
            wire_model("console-openai", "gpt-x"),
            "console-openai/gpt-x"
        );
    }

    #[test]
    fn catalog_keeps_only_supported_audio_chat_models() {
        let parsed = parse(&catalog(model("chat-completions"))).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].wire_model(), "audio-model");
        assert_eq!(parsed[0].api, RemoteModelApi::Chat);

        assert_eq!(parse(&catalog(model("generate-content"))).unwrap().len(), 1);

        for unsupported in ["responses", "messages"] {
            assert!(parse(&catalog(model(unsupported))).unwrap().is_empty());
        }
    }

    #[test]
    fn image_input_reflects_catalog_modalities_without_filtering_audio_chat() {
        let parsed = parse(&catalog(model("generate-content"))).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].image_input);
        let mut generic = model("generate-content");
        generic["modalities"]["input"] = json!(["text", "image", "audio"]);
        let parsed = parse(&catalog(generic)).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].image_input);
        let mut audio_only = model("generate-content");
        audio_only["modalities"]["input"] = json!(["text", "audio/*"]);
        let parsed = parse(&catalog(audio_only.clone())).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(!parsed[0].image_input);
        audio_only["modalities"]["input"] = json!(["text", "audio/*", "image/jpeg"]);
        let parsed = parse(&catalog(audio_only.clone())).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].image_input);
        audio_only["modalities"]["input"] = json!(["text", "audio/mpeg", "image/jpeg"]);
        assert!(parse(&catalog(audio_only)).unwrap().is_empty());
        let mut jpeg_only = model("generate-content");
        jpeg_only["modalities"]["input"] = json!(["text", "audio/wav", "image/jpeg"]);
        let parsed = parse(&catalog(jpeg_only.clone())).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].image_input);
        jpeg_only["modalities"]["input"] = json!(["text", "audio/wav", "image/png"]);
        let parsed = parse(&catalog(jpeg_only)).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(!parsed[0].image_input);
        let mut no_text = model("generate-content");
        no_text["modalities"]["output"] = json!(["audio"]);
        assert!(parse(&catalog(no_text)).unwrap().is_empty());
    }

    #[test]
    fn reasoning_efforts_are_trimmed_deduped_and_skip_default() {
        let mut reasoned = model("chat-completions");
        reasoned["capabilities"] = json!({
            "reasoning": {
                "supported": true,
                "effort": [" low ", "high", "default", "low", "", "medium", "HIGH"]
            }
        });
        let parsed = parse(&catalog(reasoned)).unwrap();
        assert_eq!(parsed[0].variants, ["low", "high", "medium", "HIGH"]);

        let mut unsupported = model("chat-completions");
        unsupported["capabilities"] = json!({
            "reasoning": {"supported": false, "effort": ["low", "high"]}
        });
        assert!(parse(&catalog(unsupported)).unwrap()[0].variants.is_empty());

        let mut absent = model("chat-completions");
        absent.as_object_mut().unwrap().remove("capabilities");
        assert!(parse(&catalog(absent)).unwrap()[0].variants.is_empty());
    }

    fn transcription_model() -> Value {
        json!({
            "id": "asr-model",
            "name": "ASR model",
            "type": "transcription",
            "status": "active",
            "modalities": {"input": ["text", "audio/wav"], "output": ["text"]},
            "cost": {"text": {"input": {"price": 0.1}, "output": {"price": 0.2}}},
            "capabilities": {"reasoning": {"supported": true, "effort": ["low", "high"]}},
            "api": {"transcriptions": {"base_url": "https://opencode.ai/inference/openai/v1"}}
        })
    }

    #[test]
    fn catalog_accepts_managed_transcription_models_without_variants_or_images() {
        let document = json!({
            "opencode": {"id": "opencode", "name": "OpenCode", "models": {"asr-model": transcription_model()}}
        });
        let parsed = parse(&document).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].wire_model(), "asr-model");
        assert_eq!(parsed[0].api, RemoteModelApi::Transcription);
        assert!(!parsed[0].image_input);
        assert!(parsed[0].variants.is_empty());

        // Generic audio input also counts for transcription models.
        let mut generic = transcription_model();
        generic["modalities"]["input"] = json!(["audio"]);
        let document = json!({
            "opencode": {"id": "opencode", "name": "OpenCode", "models": {"asr-model": generic}}
        });
        assert_eq!(parse(&document).unwrap().len(), 1);

        // Only managed OpenCode models are accepted as ASR.
        let byok = json!({
            "console-byok": {"id": "console-byok", "name": "BYOK", "models": {"asr-model": transcription_model()}}
        });
        assert!(parse(&byok).unwrap().is_empty());

        // Even a transcription entry claiming an image modality never exposes
        // image input, so Annotate's model lookup cannot attach frames to it.
        let mut image_asr = transcription_model();
        image_asr["modalities"]["input"] = json!(["text", "audio/wav", "image/jpeg"]);
        let document = json!({
            "opencode": {"id": "opencode", "name": "OpenCode", "models": {"asr-model": image_asr}}
        });
        let parsed = parse(&document).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].api, RemoteModelApi::Transcription);
        assert!(!parsed[0].image_input);
        assert!(parsed[0].variants.is_empty());

        let mutations: [fn(&mut Value); 4] = [
            |model: &mut Value| model["status"] = json!("deprecated"),
            |model: &mut Value| {
                model["modalities"]["input"] = json!(["text", "audio/mpeg"]);
            },
            |model: &mut Value| {
                model["modalities"]["output"] = json!(["audio"]);
            },
            |model: &mut Value| {
                model["api"] = json!({"chat-completions": {}});
            },
        ];
        for mutate in mutations {
            let mut model = transcription_model();
            mutate(&mut model);
            let document = json!({
                "opencode": {"id": "opencode", "name": "OpenCode", "models": {"asr-model": model}}
            });
            assert!(parse(&document).unwrap().is_empty());
        }
    }
}
