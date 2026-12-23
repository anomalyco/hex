//! Local OpenCode V2 catalog and stateless transcription client, plus the
//! user-supplied remote OpenCode V2 client.
//!
//! Reuses Hex's existing loopback service discovery for the local backend.
//! Remote servers use crate::net with Basic auth from remote-secrets.json.
//! Catalog reads deserialize only allowlisted fields so provider secrets in
//! overlays never enter memory or diagnostics.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::RemoteImage;
use super::opencode_http::{
    self as http, TRANSCRIPTION_PATH, base64, clean_version, http_error, http_error_with_version,
    redact_password,
};
use crate::console::catalog::{format_usd_rate, is_zero_rate};
use crate::console::{RemoteModel, RemoteModelApi, RemoteModelCost};
use crate::desktop::opencode_service::{self, Missing, Service};
use crate::policy::{Lock, Policy};

const CATALOG_DEADLINE: Duration = Duration::from_secs(10);
const DISCOVERY_DEADLINE: Duration = Duration::from_secs(10);
const OPENCODE_REMOTE_BACKEND: &str = "opencode_remote";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum CatalogError {
    NotRunning,
    Outdated,
    Locked,
    Failed(String),
}

impl CatalogError {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::NotRunning => Missing::NotRunning.message().to_owned(),
            Self::Outdated => Missing::Outdated.message().to_owned(),
            Self::Locked => Lock::OpenCodeProcessing.refusal().to_owned(),
            Self::Failed(message) => message.clone(),
        }
    }
}

pub(crate) struct CatalogResult {
    pub(crate) version: Option<String>,
    pub(crate) models: Vec<RemoteModel>,
}

#[derive(Deserialize)]
struct ProvidersEnvelope {
    data: Vec<ProviderWire>,
}

#[derive(Deserialize)]
struct ProviderWire {
    id: String,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct ModelsEnvelope {
    data: Vec<ModelWire>,
}

#[derive(Deserialize)]
struct ModelWire {
    id: String,
    #[serde(rename = "providerID")]
    provider_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    status: Option<String>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    capabilities: Option<CapabilitiesWire>,
    #[serde(default)]
    variants: Vec<VariantWire>,
    #[serde(default)]
    cost: Option<Vec<WireCost>>,
}

#[derive(Deserialize)]
struct WireCost {
    #[serde(default)]
    tier: Option<Value>,
    #[serde(default)]
    input: Option<f64>,
    #[serde(default)]
    output: Option<f64>,
    #[serde(default)]
    cache: Option<WireCache>,
}

#[derive(Deserialize)]
struct WireCache {
    #[serde(default)]
    read: Option<f64>,
    #[serde(default)]
    write: Option<f64>,
}

#[derive(Deserialize)]
struct CapabilitiesWire {
    #[serde(default)]
    input: Vec<String>,
    #[serde(default)]
    output: Vec<String>,
}

#[derive(Deserialize)]
struct VariantWire {
    #[serde(default)]
    id: String,
}

#[derive(Deserialize)]
struct TranscriptionEnvelope {
    data: TranscriptionData,
}

#[derive(Deserialize)]
struct TranscriptionData {
    text: String,
}

/// Lists compatible local OpenCode models: dedicated transcription models plus
/// audio-input chat models.
pub(crate) fn fetch_catalog(cancelled: &AtomicBool) -> Result<Vec<RemoteModel>, CatalogError> {
    if Policy::current().locks(Lock::OpenCodeProcessing) {
        return Err(CatalogError::Locked);
    }
    let service =
        opencode_service::find_cancellable(CATALOG_DEADLINE, cancelled).map_err(|missing| {
            match missing {
                Missing::NotRunning => CatalogError::NotRunning,
                Missing::Outdated => CatalogError::Outdated,
            }
        })?;
    let providers = catalog_get(&service, "/api/provider", cancelled)?;
    let models = catalog_get(
        &service,
        "/api/model?types=chat&types=transcription",
        cancelled,
    )?;
    parse_catalog(&providers, &models).map_err(CatalogError::Failed)
}

fn catalog_get(
    service: &Service,
    path: &str,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, CatalogError> {
    let response = service
        .request("GET", path, None, None, CATALOG_DEADLINE, cancelled)
        .map_err(|error| CatalogError::Failed(format!("{error:#}")))?;
    if response.status != 200 {
        return Err(CatalogError::Failed(status_error(
            service,
            path,
            response.status,
        )));
    }
    Ok(response.body)
}

fn status_error(service: &Service, path: &str, status: u16) -> String {
    let version = service
        .version()
        .map(str::trim)
        .filter(|version| !version.is_empty() && !version.chars().any(char::is_control));
    match version {
        Some(version) => format!("OpenCode {version} {path} answered HTTP {status}"),
        None => format!("OpenCode {path} answered HTTP {status}"),
    }
}

/// Fetches the catalog from a user-supplied remote OpenCode server. Reads
/// only allowlisted catalog fields; the server overlays never enter memory.
pub(crate) fn fetch_catalog_remote(
    base_url: &str,
    password: &str,
    cancelled: &AtomicBool,
) -> Result<CatalogResult, CatalogError> {
    if Policy::current().locks(Lock::OpenCodeProcessing) {
        return Err(CatalogError::Locked);
    }
    let base = http::normalize_base_url(base_url)
        .map_err(|error| CatalogError::Failed(redact_password(&error, password)))?;
    let info = http::request(
        &base,
        "GET",
        "/api/info",
        None,
        password,
        Some(CATALOG_DEADLINE),
        cancelled,
    )
    .map_err(|error| remote_catalog_failure(&error, password, 0))?;
    let version = match info.status {
        200 => parse_info_version(&info.body)
            .map_err(|error| CatalogError::Failed(redact_password(&error, password)))?,
        401 => {
            return Err(CatalogError::Failed(
                "OpenCode rejected the password or token (HTTP 401)".into(),
            ));
        }
        404 => return Err(CatalogError::Outdated),
        status => {
            return Err(CatalogError::Failed(remote_status_error(
                "/api/info",
                status,
                None,
                password,
            )));
        }
    };
    let providers = remote_catalog_get(
        &base,
        "/api/provider",
        password,
        version.as_deref(),
        cancelled,
    )?;
    let models = remote_catalog_get(
        &base,
        "/api/model?types=chat&types=transcription",
        password,
        version.as_deref(),
        cancelled,
    )?;
    let models = parse_catalog(&providers, &models)
        .map_err(|error| CatalogError::Failed(redact_password(&error, password)))?;
    let result = CatalogResult { version, models };
    tracing::debug!(
        backend = OPENCODE_REMOTE_BACKEND,
        version = result.version.as_deref().unwrap_or("unknown"),
        models = result.models.len(),
        "OpenCode remote catalog loaded"
    );
    Ok(result)
}

fn remote_catalog_get(
    base: &str,
    path: &str,
    password: &str,
    version: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, CatalogError> {
    let response = http::request(
        base,
        "GET",
        path,
        None,
        password,
        Some(CATALOG_DEADLINE),
        cancelled,
    )
    .map_err(|error| remote_catalog_failure(&error, password, 0))?;
    match response.status {
        200 => Ok(response.body),
        401 => Err(CatalogError::Failed(
            "OpenCode rejected the password or token (HTTP 401)".into(),
        )),
        status => Err(CatalogError::Failed(remote_status_error(
            path, status, version, password,
        ))),
    }
}

fn remote_catalog_failure(error: &str, password: &str, status: u16) -> CatalogError {
    let error = redact_password(error, password);
    tracing::warn!(
        backend = OPENCODE_REMOTE_BACKEND,
        status,
        error = %error,
        "OpenCode catalog request failed"
    );
    CatalogError::Failed(error)
}

fn remote_status_error(path: &str, status: u16, version: Option<&str>, password: &str) -> String {
    let message = match version {
        Some(version) => format!("OpenCode {version} {path} answered HTTP {status}"),
        None => format!("OpenCode {path} answered HTTP {status}"),
    };
    let message = redact_password(&message, password);
    tracing::warn!(
        backend = OPENCODE_REMOTE_BACKEND,
        status,
        error = %message,
        "OpenCode catalog request failed"
    );
    message
}

fn parse_info_version(body: &[u8]) -> Result<Option<String>, String> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| "OpenCode /api/info returned invalid JSON".to_owned())?;
    Ok(value
        .get("version")
        .and_then(Value::as_str)
        .and_then(clean_version))
}

/// Narrows provider and model JSON to the fields Hex can show, ignoring
/// overlays, settings, headers, body, costs, and every other provider field.
pub(crate) fn parse_catalog(
    providers_json: &[u8],
    models_json: &[u8],
) -> Result<Vec<RemoteModel>, String> {
    let providers: ProvidersEnvelope = serde_json::from_slice(providers_json)
        .map_err(|_| "OpenCode provider catalog returned invalid JSON".to_owned())?;
    let models: ModelsEnvelope = serde_json::from_slice(models_json)
        .map_err(|_| "OpenCode model catalog returned invalid JSON".to_owned())?;
    let mut provider_names = BTreeMap::new();
    for provider in providers.data {
        let id = provider.id.trim();
        if id.is_empty() {
            continue;
        }
        let name = provider
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(id);
        provider_names.insert(id.to_owned(), name.to_owned());
    }
    let mut catalog = Vec::new();
    for model in models.data {
        if !model.enabled
            || model
                .status
                .as_deref()
                .map(str::trim)
                .is_some_and(|status| status.eq_ignore_ascii_case("deprecated"))
        {
            continue;
        }
        let provider_key = model.provider_id.trim();
        let model_id = model.id.trim();
        if provider_key.is_empty() || model_id.is_empty() {
            continue;
        }
        let kind = model.kind.as_deref().map(str::trim);
        let (api, image_input, variants) = match kind {
            Some("transcription") => (RemoteModelApi::Transcription, false, Vec::new()),
            None | Some("chat") => {
                let Some(capabilities) = model.capabilities.as_ref() else {
                    continue;
                };
                let has_audio = capabilities
                    .input
                    .iter()
                    .any(|entry| starts_with_ascii_ci(entry, "audio"));
                let has_text = capabilities
                    .output
                    .iter()
                    .any(|entry| starts_with_ascii_ci(entry, "text"));
                if !has_audio || !has_text {
                    continue;
                }
                let image_input = capabilities
                    .input
                    .iter()
                    .any(|entry| starts_with_ascii_ci(entry, "image"));
                let variants = parse_variants(&model.variants);
                (RemoteModelApi::Chat, image_input, variants)
            }
            Some(_) => continue,
        };
        let provider_name = provider_names
            .get(provider_key)
            .cloned()
            .unwrap_or_else(|| provider_key.to_owned());
        let name = model
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(model_id)
            .to_owned();
        let cost = parse_cost(model.cost.as_deref(), api);
        catalog.push(RemoteModel {
            provider_key: provider_key.to_owned(),
            provider_name,
            model_id: model_id.to_owned(),
            name,
            api,
            image_input,
            variants,
            cost,
        });
    }
    catalog.sort_by(|left, right| {
        (&left.provider_key, &left.model_id).cmp(&(&right.provider_key, &right.model_id))
    });
    Ok(catalog)
}

/// The first base cost tier (no `tier` marker), else the first declared
/// tier. Zero-only transcription costs come from minute-billed models and are
/// hidden instead of reading as free per-token rates.
fn parse_cost(costs: Option<&[WireCost]>, api: RemoteModelApi) -> Option<RemoteModelCost> {
    let costs = costs.filter(|costs| !costs.is_empty())?;
    let chosen = costs
        .iter()
        .find(|cost| cost.tier.is_none())
        .unwrap_or(&costs[0]);
    let cache_read_raw = chosen.cache.as_ref().and_then(|cache| cache.read);
    let cache_write_raw = chosen.cache.as_ref().and_then(|cache| cache.write);
    if api == RemoteModelApi::Transcription {
        let present = [chosen.input, chosen.output, cache_read_raw, cache_write_raw];
        let any_present = present.iter().any(Option::is_some);
        let all_zero = present.into_iter().flatten().all(is_zero_rate);
        if any_present && all_zero {
            return None;
        }
    }
    let parsed = RemoteModelCost {
        input: chosen.input.and_then(format_usd_rate),
        output: chosen.output.and_then(format_usd_rate),
        cache_read: cache_read_raw
            .filter(|value| *value > 0.0)
            .and_then(format_usd_rate),
        cache_write: cache_write_raw
            .filter(|value| *value > 0.0)
            .and_then(format_usd_rate),
        audio_input: None,
        audio_unit: None,
    };
    if parsed.input.is_none()
        && parsed.output.is_none()
        && parsed.cache_read.is_none()
        && parsed.cache_write.is_none()
    {
        None
    } else {
        Some(parsed)
    }
}

fn parse_variants(variants: &[VariantWire]) -> Vec<String> {
    let mut parsed: Vec<String> = Vec::new();
    for variant in variants {
        let id = variant.id.trim();
        if id.is_empty() || id.eq_ignore_ascii_case("default") {
            continue;
        }
        if !parsed.iter().any(|known| known == id) {
            parsed.push(id.to_owned());
        }
    }
    parsed
}

fn starts_with_ascii_ci(value: &str, prefix: &str) -> bool {
    value
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn ensure_unlocked() -> Result<(), String> {
    if Policy::current().locks(Lock::OpenCodeProcessing) {
        Err(Lock::OpenCodeProcessing.refusal().to_owned())
    } else {
        Ok(())
    }
}

/// Transcribes a WAV recording through the discovered local OpenCode service.
pub(crate) fn transcribe(
    model: &RemoteModel,
    variant: Option<&str>,
    wav: &[u8],
    image: Option<&RemoteImage>,
    prompt: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<String, String> {
    ensure_unlocked()?;
    let service = opencode_service::find_cancellable(DISCOVERY_DEADLINE, cancelled)
        .map_err(|missing| missing.message().to_owned())?;
    transcribe_with_service(&service, model, variant, wav, image, prompt, cancelled)
}

/// One transcription against an already discovered local service, for direct
/// tests.
pub(crate) fn transcribe_with_service(
    service: &Service,
    model: &RemoteModel,
    variant: Option<&str>,
    wav: &[u8],
    image: Option<&RemoteImage>,
    prompt: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<String, String> {
    ensure_unlocked()?;
    let data = transcription_body(model, variant, wav, image, prompt)?;
    let response = service
        .request_unbounded("POST", TRANSCRIPTION_PATH, Some(&data), None, cancelled)
        .map_err(|error| {
            let error = format!("{error:#}");
            tracing::warn!(
                backend = "opencode",
                status = 0_u16,
                error = %error,
                "OpenCode transcription request failed"
            );
            error
        })?;
    if response.status == 200 {
        parse_transcription(&response.body)
    } else {
        let error = http_error_with_version(response.status, &response.body, service.version());
        tracing::warn!(
            backend = "opencode",
            status = response.status,
            error = %error,
            "OpenCode transcription failed"
        );
        Err(error)
    }
}

/// Transcribes through a user-supplied remote OpenCode V2 server.
#[allow(clippy::too_many_arguments)]
pub(crate) fn transcribe_remote(
    base_url: &str,
    password: &str,
    model: &RemoteModel,
    variant: Option<&str>,
    wav: &[u8],
    image: Option<&RemoteImage>,
    prompt: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<String, String> {
    ensure_unlocked()?;
    if cancelled.load(Ordering::Acquire) {
        return Err("remote transcription was cancelled".to_owned());
    }
    let data = transcription_body(model, variant, wav, image, prompt)?;
    let response = http::request(
        base_url,
        "POST",
        TRANSCRIPTION_PATH,
        Some(&data),
        password,
        None,
        cancelled,
    )
    .map_err(|error| {
        let error = redact_password(&error, password);
        tracing::warn!(
            backend = OPENCODE_REMOTE_BACKEND,
            status = 0_u16,
            error = %error,
            "OpenCode remote transcription request failed"
        );
        error
    })?;
    if response.status == 200 {
        parse_transcription(&response.body).map_err(|error| redact_password(&error, password))
    } else {
        let error = redact_password(&http_error(response.status, &response.body), password);
        tracing::warn!(
            backend = OPENCODE_REMOTE_BACKEND,
            status = response.status,
            error = %error,
            "OpenCode remote transcription failed"
        );
        Err(error)
    }
}

fn transcription_body(
    model: &RemoteModel,
    variant: Option<&str>,
    wav: &[u8],
    image: Option<&RemoteImage>,
    prompt: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut model_ref = serde_json::json!({
        "providerID": &model.provider_key,
        "id": &model.model_id,
    });
    if let Some(variant) = variant
        .map(str::trim)
        .filter(|variant| !variant.is_empty() && !variant.eq_ignore_ascii_case("default"))
    {
        model_ref["variant"] = serde_json::Value::String(variant.to_owned());
    }
    let mut body = serde_json::json!({
        "model": model_ref,
        "audio": {
            "data": base64(wav),
            "mime": "audio/wav",
            "name": "dictation.wav",
        },
    });
    if let Some(image) = image {
        body["images"] = serde_json::json!([{
            "data": base64(&image.bytes),
            "mime": &image.mime,
            "name": "context.jpg",
        }]);
    }
    if let Some(prompt) = prompt.filter(|prompt| !prompt.trim().is_empty()) {
        body["prompt"] = serde_json::Value::String(prompt.to_owned());
    }
    serde_json::to_vec(&body)
        .map_err(|_| "could not encode the OpenCode transcription request".to_owned())
}

fn parse_transcription(body: &[u8]) -> Result<String, String> {
    let envelope: TranscriptionEnvelope = serde_json::from_slice(body)
        .map_err(|_| "OpenCode transcription returned an invalid response".to_owned())?;
    Ok(envelope.data.text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::opencode_service::tests::{fixture, serve};
    use serde_json::Value;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn model(api: RemoteModelApi) -> RemoteModel {
        RemoteModel {
            provider_key: "opencode".into(),
            provider_name: "OpenCode".into(),
            model_id: "gemini-helium".into(),
            name: "Gemini Helium".into(),
            api,
            image_input: true,
            variants: vec!["high".into()],
            cost: None,
        }
    }

    #[test]
    fn catalog_keeps_only_safe_compatible_models_in_order() {
        let providers = serde_json::json!({
            "data": [
                {
                    "id": "opencode",
                    "name": " OpenCode ",
                    "settings": {"apiKey": "provider-secret"},
                    "headers": {"authorization": "Bearer secret"},
                    "body": {"secret": "secret"},
                },
                {"id": "acme", "name": "   "},
                {"id": "missing-name"}
            ]
        });
        let models = serde_json::json!({
            "location": {"directory": "/private/path"},
            "data": [
                {
                    "id": "z-chat",
                    "providerID": "opencode",
                    "name": " Z Chat ",
                    "enabled": true,
                    "status": "active",
                    "type": "chat",
                    "capabilities": {
                        "input": ["text", "audio/wav", "IMAGE/JPEG"],
                        "output": ["TEXT"]
                    },
                    "variants": [
                        {"id": " default "},
                        {"id": "high"},
                        {"id": ""},
                        {"id": "low"},
                        {"id": "high"}
                    ],
                    "cost": [{"input": 0, "output": 0}],
                    "settings": {"apiKey": "model-secret"},
                    "headers": {"authorization": "model-secret"},
                    "body": {"secret": "model-secret"}
                },
                {
                    "id": "untyped",
                    "providerID": "acme",
                    "name": "",
                    "enabled": true,
                    "status": "beta",
                    "capabilities": {
                        "input": ["Audio/mpeg", "text"],
                        "output": ["text/plain"]
                    }
                },
                {
                    "id": "asr",
                    "providerID": "missing-name",
                    "name": "  ",
                    "enabled": true,
                    "status": "active",
                    "type": "transcription",
                    "capabilities": {"input": ["audio/wav"], "output": ["text"]},
                    "variants": [{"id": "high"}]
                },
                {
                    "id": "no-image",
                    "providerID": "acme",
                    "enabled": true,
                    "capabilities": {"input": ["audio"], "output": ["text"]},
                    "variants": [{"id": "low"}]
                },
                {
                    "id": "speech-only",
                    "providerID": "acme",
                    "enabled": true,
                    "capabilities": {"input": ["audio"], "output": ["audio"]}
                },
                {
                    "id": "text-chat",
                    "providerID": "acme",
                    "enabled": true,
                    "capabilities": {"input": ["text"], "output": ["text"]}
                },
                {
                    "id": "old-asr",
                    "providerID": "acme",
                    "enabled": true,
                    "status": "deprecated",
                    "type": "transcription"
                },
                {
                    "id": "off",
                    "providerID": "acme",
                    "enabled": false,
                    "type": "chat",
                    "capabilities": {"input": ["audio"], "output": ["text"]}
                },
                {
                    "id": "image-model",
                    "providerID": "acme",
                    "enabled": true,
                    "type": "image",
                    "capabilities": {"input": ["text"], "output": ["image"]}
                }
            ]
        });
        let parsed = parse_catalog(
            providers.to_string().as_bytes(),
            models.to_string().as_bytes(),
        )
        .unwrap();
        let keys: Vec<(&str, &str)> = parsed
            .iter()
            .map(|entry| (entry.provider_key.as_str(), entry.model_id.as_str()))
            .collect();
        assert_eq!(
            keys,
            [
                ("acme", "no-image"),
                ("acme", "untyped"),
                ("missing-name", "asr"),
                ("opencode", "z-chat"),
            ]
        );
        let chat = &parsed[3];
        assert_eq!(chat.provider_name, "OpenCode");
        assert_eq!(chat.name, "Z Chat");
        assert_eq!(chat.api, RemoteModelApi::Chat);
        assert!(chat.image_input);
        assert_eq!(chat.variants, vec!["high".to_owned(), "low".to_owned()]);
        let asr = &parsed[2];
        assert_eq!(asr.provider_name, "missing-name");
        assert_eq!(asr.name, "asr");
        assert_eq!(asr.api, RemoteModelApi::Transcription);
        assert!(!asr.image_input);
        assert!(asr.variants.is_empty());
        assert_eq!(parsed[0].provider_name, "acme");
        assert_eq!(parsed[1].name, "untyped");
        assert!(!parsed[0].image_input);
        assert!(!parsed[1].image_input);
        assert!(!asr.image_input);
        assert!(!format!("{parsed:?}").contains("secret"));
    }

    #[test]
    fn catalog_rejects_invalid_envelopes_without_echoing_content() {
        let error = parse_catalog(b"{not json secret-body", b"{\"data\":[]}").unwrap_err();
        assert!(!error.contains("secret-body"));
        let error = parse_catalog(b"{\"data\":[]}", b"<html>raw</html>").unwrap_err();
        assert!(!error.contains("html"));
    }

    #[test]
    fn tagged_errors_are_safe_and_status_fallbacks_do_not_dump_body() {
        let tagged = http_error(
            422,
            br#"{"_tag":"UnsupportedModelError","message":"chat model has no audio input","extra":"raw-secret"}"#,
        );
        assert!(tagged.contains("UnsupportedModelError"));
        assert!(tagged.contains("chat model has no audio input"));
        assert!(tagged.contains("HTTP 422"));
        assert!(!tagged.contains("raw-secret"));
        assert_eq!(
            http_error(503, br#"{"code":"service_starting"}"#),
            "OpenCode service_starting (HTTP 503)"
        );
        let fallback = http_error(400, b"<html>raw secret body</html>");
        assert_eq!(
            fallback,
            "OpenCode rejected the transcription request (HTTP 400)"
        );
        assert!(!fallback.contains("secret"));
        let long = format!(
            "{{\"_tag\":\"InvalidRequestError\",\"message\":\"{}\"}}",
            "x".repeat(2000)
        );
        let bounded = http_error(400, long.as_bytes());
        assert!(bounded.contains('…'));
        assert!(
            bounded.chars().count() <= 600,
            "got {} chars",
            bounded.chars().count()
        );
    }

    #[test]
    fn transcription_omits_optional_fields_when_absent() {
        let (url, server) = serve(vec![(
            "POST /api/experimental/generate/transcription".into(),
            200,
            r#"{"data":{"text":"ok"}}"#.into(),
        )]);
        let service = fixture(&url);
        let result = transcribe_with_service(
            &service,
            &model(RemoteModelApi::Transcription),
            Some(" default "),
            b"abc",
            None,
            Some("   "),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result, "ok");
        let (_, body) = server.join().unwrap().remove(0);
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert!(body["model"].get("variant").is_none());
        assert!(body.get("images").is_none());
        assert!(body.get("prompt").is_none());
        assert_eq!(body["audio"]["data"], base64(b"abc"));
    }

    struct Received {
        request_line: String,
        headers: BTreeMap<String, String>,
        body: Vec<u8>,
    }

    fn remote_serve(routes: Vec<(u16, String)>) -> (String, thread::JoinHandle<Vec<Received>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            routes
                .into_iter()
                .map(|(status, response)| {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut reader = BufReader::new(&mut stream);
                    let mut request_line = String::new();
                    assert!(reader.read_line(&mut request_line).unwrap() > 0);
                    let request_line = request_line.trim_end().to_owned();
                    let mut headers = BTreeMap::new();
                    loop {
                        let mut line = String::new();
                        assert!(reader.read_line(&mut line).unwrap() > 0);
                        if line == "\r\n" {
                            break;
                        }
                        if let Some((name, value)) = line.split_once(':') {
                            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
                        }
                    }
                    let length: usize = headers
                        .get("content-length")
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0);
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    write!(
                        stream,
                        "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .unwrap();
                    Received {
                        request_line,
                        headers,
                        body,
                    }
                })
                .collect()
        });
        (url, server)
    }

    const REMOTE_PASSWORD: &str = "oc-remote-secret-123";

    #[test]
    fn remote_catalog_fetches_info_provider_and_models_with_basic_auth() {
        let (url, server) = remote_serve(vec![
            (200, r#"{"version":"2.1.0"}"#.into()),
            (
                200,
                r#"{"data":[{"id":"demo","name":"Demo Provider","settings":{"apiKey":"raw-secret"}}]}"#
                    .into(),
            ),
            (
                200,
                r#"{"data":[{"id":"audio-model","providerID":"demo","name":"Audio Model","enabled":true,"type":"chat","capabilities":{"input":["audio/wav","image/jpeg"],"output":["text"]},"variants":[{"id":"high"},{"id":"default"}],"headers":{"authorization":"raw-secret"}}]}"#
                    .into(),
            ),
        ]);
        let base = format!("{url}prefix/");
        let result = fetch_catalog_remote(&base, REMOTE_PASSWORD, &AtomicBool::new(false)).unwrap();
        assert_eq!(result.version.as_deref(), Some("2.1.0"));
        assert_eq!(result.models.len(), 1);
        assert_eq!(result.models[0].provider_name, "Demo Provider");
        assert_eq!(result.models[0].model_id, "audio-model");
        assert_eq!(result.models[0].variants, vec!["high".to_owned()]);
        let received = server.join().unwrap();
        let expected_auth = format!(
            "Basic {}",
            base64(format!("opencode:{REMOTE_PASSWORD}").as_bytes())
        );
        for (request, path) in received.iter().zip([
            "/prefix/api/info",
            "/prefix/api/provider",
            "/prefix/api/model?types=chat&types=transcription",
        ]) {
            assert_eq!(request.request_line, format!("GET {path} HTTP/1.1"));
            assert_eq!(
                request.headers.get("authorization").map(String::as_str),
                Some(expected_auth.as_str())
            );
        }
    }

    #[test]
    fn remote_catalog_401_returns_auth_message_and_empty_password_sends_no_auth() {
        let (url, server) = remote_serve(vec![(401, "unauthorized".into())]);
        let error = fetch_catalog_remote(&url, REMOTE_PASSWORD, &AtomicBool::new(false))
            .err()
            .unwrap();
        assert_eq!(
            error.message(),
            "OpenCode rejected the password or token (HTTP 401)"
        );
        let received = server.join().unwrap();
        assert!(received[0].headers.contains_key("authorization"));

        let (url, server) = remote_serve(vec![
            (200, r#"{"version":"2.0.0"}"#.into()),
            (200, r#"{"data":[]}"#.into()),
            (200, r#"{"data":[]}"#.into()),
        ]);
        fetch_catalog_remote(&url, "", &AtomicBool::new(false)).unwrap();
        let received = server.join().unwrap();
        assert!(
            received
                .iter()
                .all(|request| !request.headers.contains_key("authorization"))
        );
    }

    #[test]
    fn remote_transcribe_posts_audio_image_prompt_and_reads_sse_result() {
        let (url, server) = remote_serve(vec![(
            200,
            r#"{"data":{"text":"  hello from remote opencode \n"}}"#.into(),
        )]);
        let request_model = model(RemoteModelApi::Chat);
        let image = RemoteImage::new("image/jpeg", vec![0xff, 0xd8, 0xff]);
        let result = transcribe_remote(
            &url,
            REMOTE_PASSWORD,
            &request_model,
            Some("high"),
            b"RIFF",
            Some(&image),
            Some("names: Hex"),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result, "hello from remote opencode");
        let received = server.join().unwrap();
        let request = &received[0];
        assert_eq!(
            request.request_line,
            "POST /api/experimental/generate/transcription HTTP/1.1"
        );
        let expected_auth = format!(
            "Basic {}",
            base64(format!("opencode:{REMOTE_PASSWORD}").as_bytes())
        );
        assert_eq!(
            request.headers.get("authorization").map(String::as_str),
            Some(expected_auth.as_str())
        );
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(body["model"]["providerID"], "opencode");
        assert_eq!(body["model"]["id"], "gemini-helium");
        assert_eq!(body["model"]["variant"], "high");
        assert_eq!(body["audio"]["data"], base64(b"RIFF"));
        assert_eq!(body["audio"]["mime"], "audio/wav");
        assert_eq!(body["audio"]["name"], "dictation.wav");
        assert_eq!(body["images"][0]["data"], base64(&image.bytes));
        assert_eq!(body["images"][0]["mime"], "image/jpeg");
        assert_eq!(body["prompt"], "names: Hex");
    }

    #[test]
    fn remote_transcribe_redacts_password_and_rejects_bad_urls_or_line_breaks() {
        let leaked = format!("{{\"message\":\"provider rejected {REMOTE_PASSWORD}\"}}");
        let (url, server) = remote_serve(vec![(400, leaked)]);
        let error = transcribe_remote(
            &url,
            REMOTE_PASSWORD,
            &model(RemoteModelApi::Chat),
            None,
            b"wav",
            None,
            None,
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert!(error.contains("<redacted>"), "{error}");
        assert!(!error.contains(REMOTE_PASSWORD), "{error}");
        server.join().unwrap();

        let error = transcribe_remote(
            "ftp://example.test",
            REMOTE_PASSWORD,
            &model(RemoteModelApi::Chat),
            None,
            b"wav",
            None,
            None,
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert!(error.contains("http://") && error.contains("https://"));
        let error = transcribe_remote(
            "http://127.0.0.1:1",
            "line\nbreak",
            &model(RemoteModelApi::Chat),
            None,
            b"wav",
            None,
            None,
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert!(error.contains("line breaks"));
        assert!(
            fetch_catalog_remote(
                "ftp://example.test",
                REMOTE_PASSWORD,
                &AtomicBool::new(false)
            )
            .is_err()
        );
    }
}
