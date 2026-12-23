//! Bundled models.dev v2 provider/model snapshot plus built-in ASR providers.
//!
//! Static and offline-only: `src/models_dev/snapshot.json.gz` is embedded at
//! compile time and decoded once on first access. No network, disk cache, or
//! build-time download is involved.

use std::io::Read;
use std::sync::OnceLock;

use serde::{Deserialize, Deserializer};

use crate::app_settings::CustomProtocol;
use crate::console::catalog::{RemoteModel, RemoteModelApi, RemoteModelCost, parse_cost};

pub const CUSTOM_PROVIDER_ID: &str = "custom";
pub const POPULAR_PROVIDERS: &[&str] = &[
    "openai",
    "google",
    "groq",
    "openrouter",
    "elevenlabs",
    "mistral",
    "deepgram",
    "assemblyai",
];

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct Provider {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub env: Option<String>,
    #[serde(default)]
    pub default_protocol: CustomProtocol,
    #[serde(default)]
    pub default_base_url: String,
    #[serde(default)]
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct Model {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub api: RemoteModelApi,
    #[serde(default)]
    pub image_input: bool,
    #[serde(default)]
    pub endpoints: Vec<Endpoint>,
    #[serde(default, deserialize_with = "deserialize_cost")]
    pub cost: Option<RemoteModelCost>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct Endpoint {
    #[serde(default)]
    pub protocol: CustomProtocol,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub variants: Vec<String>,
}

impl Model {
    pub fn default_endpoint(&self) -> Option<&Endpoint> {
        self.endpoints.first()
    }

    pub fn endpoint(&self, protocol: CustomProtocol) -> Option<&Endpoint> {
        self.endpoints
            .iter()
            .find(|endpoint| endpoint.protocol == protocol)
    }

    pub fn to_remote_model(
        &self,
        provider: &Provider,
        protocol: Option<CustomProtocol>,
    ) -> RemoteModel {
        let endpoint = protocol
            .and_then(|protocol| self.endpoint(protocol))
            .or_else(|| self.default_endpoint());
        RemoteModel {
            provider_key: provider.id.clone(),
            provider_name: provider.name.clone(),
            model_id: self.id.clone(),
            name: self.name.clone(),
            api: endpoint.map_or(self.api, |endpoint| endpoint.protocol.api()),
            image_input: self.image_input,
            variants: endpoint.map_or_else(Vec::new, |endpoint| endpoint.variants.clone()),
            cost: self.cost.clone(),
        }
    }
}

#[derive(Deserialize)]
struct Snapshot {
    #[serde(default)]
    providers: Vec<Provider>,
}

fn deserialize_cost<'de, D>(deserializer: D) -> Result<Option<RemoteModelCost>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(|cost| parse_cost(Some(cost))))
}

static PROVIDERS: OnceLock<Vec<Provider>> = OnceLock::new();

fn load() -> Vec<Provider> {
    let bytes = include_bytes!("models_dev/snapshot.json.gz");
    let mut decoder = flate2::read::GzDecoder::new(&bytes[..]);
    let mut json = Vec::new();
    decoder
        .read_to_end(&mut json)
        .expect("bundled models.dev snapshot must decompress");
    let snapshot: Snapshot =
        serde_json::from_slice(&json).expect("bundled models.dev snapshot must parse");
    let mut providers = snapshot.providers;
    for provider in &mut providers {
        if let Some(endpoint) = provider
            .models
            .first()
            .and_then(|model| model.endpoints.first())
        {
            provider.default_protocol = endpoint.protocol;
            provider.default_base_url = endpoint.base_url.clone();
        } else {
            provider.default_protocol = CustomProtocol::OpenaiChat;
            provider.default_base_url.clear();
        }
    }
    if !providers.iter().any(|provider| provider.id == "deepgram") {
        providers.push(Provider {
            id: "deepgram".to_owned(),
            name: "Deepgram".to_owned(),
            env: Some("DEEPGRAM_API_KEY".to_owned()),
            default_protocol: CustomProtocol::Deepgram,
            default_base_url: "https://api.deepgram.com".to_owned(),
            models: Vec::new(),
        });
    }
    if !providers.iter().any(|provider| provider.id == "assemblyai") {
        providers.push(Provider {
            id: "assemblyai".to_owned(),
            name: "AssemblyAI".to_owned(),
            env: Some("ASSEMBLYAI_API_KEY".to_owned()),
            default_protocol: CustomProtocol::Assemblyai,
            default_base_url: "https://api.assemblyai.com".to_owned(),
            models: Vec::new(),
        });
    }
    providers.sort_by(|left, right| left.id.cmp(&right.id));
    providers
}

pub fn providers() -> &'static [Provider] {
    PROVIDERS.get_or_init(load).as_slice()
}

pub fn provider(id: &str) -> Option<&'static Provider> {
    providers().iter().find(|provider| provider.id == id)
}

pub fn model(provider_id: &str, model_id: &str) -> Option<&'static Model> {
    provider(provider_id)?
        .models
        .iter()
        .find(|model| model.id == model_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_loads_providers_and_excludes_filtered_entries() {
        let all = providers();
        assert!(!all.is_empty());
        assert!(all.windows(2).all(|pair| pair[0].id < pair[1].id));

        for id in ["openai", "google", "groq"] {
            let p = provider(id).unwrap_or_else(|| panic!("missing provider {id}"));
            assert!(!p.models.is_empty(), "{id} has no models");
            assert!(
                !p.default_base_url.is_empty(),
                "{id} has empty default_base_url"
            );
            assert!(
                p.models
                    .first()
                    .and_then(Model::default_endpoint)
                    .is_some_and(
                        |ep| ep.protocol == p.default_protocol && ep.base_url == p.default_base_url
                    ),
                "{id} default protocol/URL must come from first model endpoint"
            );
        }

        let deepgram = provider("deepgram").expect("deepgram built-in");
        assert_eq!(deepgram.name, "Deepgram");
        assert_eq!(deepgram.env.as_deref(), Some("DEEPGRAM_API_KEY"));
        assert_eq!(deepgram.default_protocol, CustomProtocol::Deepgram);
        assert_eq!(deepgram.default_base_url, "https://api.deepgram.com");
        assert!(deepgram.models.is_empty());

        let assemblyai = provider("assemblyai").expect("assemblyai built-in");
        assert_eq!(assemblyai.name, "AssemblyAI");
        assert_eq!(assemblyai.env.as_deref(), Some("ASSEMBLYAI_API_KEY"));
        assert_eq!(assemblyai.default_protocol, CustomProtocol::Assemblyai);
        assert_eq!(assemblyai.default_base_url, "https://api.assemblyai.com");
        assert!(assemblyai.models.is_empty());

        assert!(provider("opencode").is_none());
        assert!(provider("opencode-go").is_none());
        assert!(model("xai", "grok-voice-transcribe-2.0").is_none());
        assert!(
            !all.iter()
                .flat_map(|p| &p.models)
                .any(|m| m.id.starts_with("grok-voice-transcribe"))
        );

        for p in all {
            for m in &p.models {
                assert!(
                    !m.endpoints.is_empty(),
                    "{}/{} has no endpoints",
                    p.id,
                    m.id
                );
                for ep in &m.endpoints {
                    assert!(
                        ep.base_url.starts_with("https://") || ep.base_url.starts_with("http://"),
                        "{}/{} non-http base_url {}",
                        p.id,
                        m.id,
                        ep.base_url
                    );
                    assert!(
                        !ep.base_url.contains('$'),
                        "{}/{} template base_url {}",
                        p.id,
                        m.id,
                        ep.base_url
                    );
                }
            }
        }
        assert_eq!(CUSTOM_PROVIDER_ID, "custom");
        assert!(POPULAR_PROVIDERS.contains(&"deepgram"));
    }
}
