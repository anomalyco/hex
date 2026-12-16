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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteModel {
    pub provider_key: String,
    pub model_id: String,
    pub name: String,
    pub api: RemoteModelApi,
    /// Whether the catalog declares JPEG or generic image input.
    pub image_input: bool,
    /// `capabilities.reasoning.effort` IDs in catalog order when the model
    /// supports reasoning; empty means Default only.
    pub variants: Vec<String>,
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

pub(crate) fn parse(document: &Value, require_image: bool) -> Result<Vec<RemoteModel>, String> {
    let providers = document
        .as_object()
        .ok_or_else(|| "Console's model catalog is not an object".to_string())?;
    let mut models = Vec::new();
    for (provider_key, provider) in providers {
        let Some(entries) = provider.get("models").and_then(Value::as_object) else {
            continue;
        };
        for (model_id, model) in entries {
            let kind = model.get("type").and_then(Value::as_str);
            let deprecated = model.get("status").and_then(Value::as_str) == Some("deprecated");
            let free = provider_key == "opencode" && free_only(model.get("cost"));
            let audio = accepts_input(model, "audio", "wav");
            let text = declares_text_output(model);
            let image = !require_image || accepts_input(model, "image", "jpeg");
            let chat = kind == Some("chat")
                && (has_protocol(model, "chat-completions")
                    || has_protocol(model, "generate-content"))
                && !deprecated
                && !free
                && audio
                && text
                && image;
            let transcription = provider_key == "opencode"
                && kind == Some("transcription")
                && !deprecated
                && has_protocol(model, "transcriptions")
                && !free
                && audio
                && text
                && !require_image;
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
                .filter(|name| !name.is_empty())
                .unwrap_or(model_id)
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
                model_id: model_id.clone(),
                name,
                api,
                image_input,
                variants,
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

/// models.dev v2 prices live below cost, with price leaves and cache
/// read/write amounts. A priced model whose every such charge is zero is the
/// Free-only tier; an unpriced BYOK entry is not classified as Free.
fn free_only(cost: Option<&Value>) -> bool {
    let mut charges = Vec::new();
    if let Some(cost) = cost {
        collect_charges(cost, &mut charges);
    }
    !charges.is_empty() && charges.iter().all(|charge| *charge == 0.0)
}

fn collect_charges(value: &Value, charges: &mut Vec<f64>) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                if key == "price" || key == "read" || key == "write" {
                    if let Some(number) = value.as_f64() {
                        charges.push(number);
                    }
                } else {
                    collect_charges(value, charges);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_charges(value, charges);
            }
        }
        _ => {}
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
        let parsed = parse(&catalog(model("chat-completions")), false).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].wire_model(), "audio-model");
        assert_eq!(parsed[0].api, RemoteModelApi::Chat);

        assert_eq!(
            parse(&catalog(model("generate-content")), false)
                .unwrap()
                .len(),
            1
        );

        for unsupported in ["responses", "messages"] {
            assert!(
                parse(&catalog(model(unsupported)), false)
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn catalog_filters_deprecated_free_and_missing_modalities() {
        let mut deprecated = model("chat-completions");
        deprecated["status"] = json!("deprecated");
        assert!(parse(&catalog(deprecated), false).unwrap().is_empty());

        let mut free = model("chat-completions");
        free["cost"] =
            json!({"text": {"input": {"price": 0, "cache": {"read": 0}}, "output": {"price": 0}}});
        assert!(parse(&catalog(free), false).unwrap().is_empty());

        let mut no_audio = model("chat-completions");
        no_audio["modalities"]["input"] = json!(["text", "image/png"]);
        assert!(parse(&catalog(no_audio), false).unwrap().is_empty());

        let mut unpriced_byok = model("chat-completions");
        unpriced_byok.as_object_mut().unwrap().remove("cost");
        assert_eq!(parse(&catalog(unpriced_byok), false).unwrap().len(), 1);
    }

    #[test]
    fn screenshot_context_requires_an_image_input() {
        let parsed = parse(&catalog(model("generate-content")), true).unwrap();
        assert_eq!(parsed.len(), 1);
        let mut generic = model("generate-content");
        generic["modalities"]["input"] = json!(["text", "image", "audio"]);
        assert_eq!(parse(&catalog(generic), true).unwrap().len(), 1);
        let mut audio_only = model("generate-content");
        audio_only["modalities"]["input"] = json!(["text", "audio/*"]);
        assert!(
            parse(&catalog(audio_only.clone()), true)
                .unwrap()
                .is_empty()
        );
        audio_only["modalities"]["input"] = json!(["text", "audio/*", "image/jpeg"]);
        assert_eq!(parse(&catalog(audio_only.clone()), true).unwrap().len(), 1);
        audio_only["modalities"]["input"] = json!(["text", "audio/mpeg", "image/jpeg"]);
        assert!(parse(&catalog(audio_only), false).unwrap().is_empty());
        let mut jpeg_only = model("generate-content");
        jpeg_only["modalities"]["input"] = json!(["text", "audio/wav", "image/jpeg"]);
        assert_eq!(parse(&catalog(jpeg_only.clone()), true).unwrap().len(), 1);
        jpeg_only["modalities"]["input"] = json!(["text", "audio/wav", "image/png"]);
        assert!(parse(&catalog(jpeg_only), true).unwrap().is_empty());
        let mut no_text = model("generate-content");
        no_text["modalities"]["output"] = json!(["audio"]);
        assert!(parse(&catalog(no_text), false).unwrap().is_empty());
    }

    #[test]
    fn zero_priced_byok_and_self_hosted_models_stay_available() {
        let mut byok = catalog(model("chat-completions"));
        let provider = byok.as_object_mut().unwrap().remove("opencode").unwrap();
        byok["console-self-hosted"] = provider;
        byok["console-self-hosted"]["models"]["audio-model"]["cost"] =
            json!({"text": {"input": {"price": 0, "cache": {"read": 0}}, "output": {"price": 0}}});
        assert_eq!(parse(&byok, false).unwrap().len(), 1);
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
        let parsed = parse(&catalog(reasoned), false).unwrap();
        assert_eq!(parsed[0].variants, ["low", "high", "medium", "HIGH"]);

        let mut unsupported = model("chat-completions");
        unsupported["capabilities"] = json!({
            "reasoning": {"supported": false, "effort": ["low", "high"]}
        });
        assert!(
            parse(&catalog(unsupported), false).unwrap()[0]
                .variants
                .is_empty()
        );

        let mut absent = model("chat-completions");
        absent.as_object_mut().unwrap().remove("capabilities");
        assert!(
            parse(&catalog(absent), false).unwrap()[0]
                .variants
                .is_empty()
        );
    }

    #[test]
    fn a_nonzero_cache_charge_is_not_free_only() {
        let mut cached = model("chat-completions");
        cached["cost"] = json!({"text": {"input": {"price": 0, "cache": {"read": 0.01}}, "output": {"price": 0}}});
        assert_eq!(parse(&catalog(cached), false).unwrap().len(), 1);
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
        let parsed = parse(&document, false).unwrap();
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
        assert_eq!(parse(&document, false).unwrap().len(), 1);

        // Only managed OpenCode models are accepted as ASR.
        let byok = json!({
            "console-byok": {"id": "console-byok", "name": "BYOK", "models": {"asr-model": transcription_model()}}
        });
        assert!(parse(&byok, false).unwrap().is_empty());

        // Image-requiring callers (Annotate) still exclude audio-only ASR.
        let document = json!({
            "opencode": {"id": "opencode", "name": "OpenCode", "models": {"asr-model": transcription_model()}}
        });
        assert!(parse(&document, true).unwrap().is_empty());

        // Even a transcription entry claiming an image modality never exposes
        // image input, so Annotate's model lookup cannot attach frames to it.
        let mut image_asr = transcription_model();
        image_asr["modalities"]["input"] = json!(["text", "audio/wav", "image/jpeg"]);
        let document = json!({
            "opencode": {"id": "opencode", "name": "OpenCode", "models": {"asr-model": image_asr}}
        });
        assert!(parse(&document, true).unwrap().is_empty());
        let parsed = parse(&document, false).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].api, RemoteModelApi::Transcription);
        assert!(!parsed[0].image_input);
        assert!(parsed[0].variants.is_empty());

        let mutations: [fn(&mut Value); 5] = [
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
            |model: &mut Value| {
                model["cost"] = json!({"text": {"input": {"price": 0}, "output": {"price": 0}}});
            },
        ];
        for mutate in mutations {
            let mut model = transcription_model();
            mutate(&mut model);
            let document = json!({
                "opencode": {"id": "opencode", "name": "OpenCode", "models": {"asr-model": model}}
            });
            assert!(parse(&document, false).unwrap().is_empty());
        }
    }
}
