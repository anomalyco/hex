//! Response parsing for one remote transcription exchange.

use serde::Deserialize;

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

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

/// Extracts `{ "error": { "type", "message" } }` for a person-facing HTTP
/// failure; malformed or empty errors add nothing.
pub(super) fn parse_http_error(body: &[u8]) -> Option<String> {
    let envelope: ErrorEnvelope = serde_json::from_slice(body).ok()?;
    let kind = envelope
        .error
        .kind
        .map(|kind| kind.trim().to_owned())
        .filter(|kind| !kind.is_empty());
    let message = envelope
        .error
        .message
        .map(|message| message.trim().to_owned())
        .filter(|message| !message.is_empty());
    match (kind, message) {
        (Some(kind), Some(message)) => Some(format!("{kind}: {message}")),
        (None, Some(message)) => Some(message),
        (Some(kind), None) => Some(kind),
        (None, None) => None,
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
