//! Response parsing for one remote transcription exchange.

use serde::Deserialize;
use serde_json::Value;

use super::opencode_http::clean_field;

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: ResponseMessage,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct ResponseMessage {
    #[serde(default)]
    content: Option<ResponseContent>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ResponseContent {
    Text(String),
    Parts(Vec<ResponsePart>),
}

#[derive(Deserialize)]
struct ResponsePart {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
struct TranscriptionResponse {
    #[serde(default)]
    text: Option<String>,
}

/// Extracts a bounded, person-facing HTTP failure reason from common error
/// envelopes (nested error type/code/message, string error, or top-level
/// message/code/_tag/detail). Malformed or empty errors add nothing.
pub(super) fn parse_http_error(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    if !value.is_object() {
        return None;
    }
    let nested = value.get("error").filter(|error| error.is_object());
    let field = |name: &str| clean_field(value.get(name).and_then(Value::as_str));
    let nested_field = |name: &str| {
        clean_field(
            nested
                .and_then(|error| error.get(name))
                .and_then(Value::as_str),
        )
    };
    let kind = nested_field("type")
        .or_else(|| field("type"))
        .or_else(|| field("_tag"))
        .or_else(|| nested_field("code"))
        .or_else(|| field("code"));
    let message = nested_field("message")
        .or_else(|| clean_field(value.get("error").and_then(Value::as_str)))
        .or_else(|| field("message"))
        .or_else(|| field("detail"));
    match (kind, message) {
        (Some(kind), Some(message)) if kind != message => Some(format!("{kind}: {message}")),
        (Some(kind), _) => Some(kind),
        (None, message) => message,
    }
}

pub(super) fn parse_transcription_response(body: &[u8]) -> Result<String, String> {
    let response: TranscriptionResponse = serde_json::from_slice(body)
        .map_err(|_| "remote transcription sent an invalid response".to_string())?;
    let text = response
        .text
        .ok_or_else(|| "remote transcription returned no text".to_string())?;
    Ok(text.trim().to_owned())
}

pub(super) fn parse_response(body: &[u8]) -> Result<String, String> {
    let response: ChatResponse = serde_json::from_slice(body)
        .map_err(|_| "remote transcription sent an invalid response".to_string())?;
    let choice = response
        .choices
        .into_iter()
        .next()
        .ok_or_else(|| "remote transcription returned no choices".to_string())?;
    if matches!(
        choice.finish_reason.as_deref(),
        Some("content_filter" | "content-filter")
    ) {
        return Err("remote transcription was blocked by the provider content filter".into());
    }
    let content = choice
        .message
        .content
        .ok_or_else(|| "remote transcription returned no text".to_string())?;
    let text = match content {
        ResponseContent::Text(text) => text,
        ResponseContent::Parts(parts) => parts
            .into_iter()
            .filter(|part| part.kind == "text")
            .filter_map(|part| part.text)
            .collect(),
    };
    Ok(text.trim().to_owned())
}
