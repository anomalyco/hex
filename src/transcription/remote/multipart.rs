//! RFC 7578 multipart bodies for OpenAI-compatible audio transcriptions.
//!
//! The optional prompt carries canonical hotwords only, so Whisper's trailing
//! prompt window keeps the term spelling hints.

use crate::console::RemoteModel;

use super::{random_hex_id, wav_bytes};

/// The largest multipart upload Hex sends without calling the provider.
pub(super) const MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;

pub(super) struct Prepared {
    pub boundary: String,
    pub body: Vec<u8>,
    /// Form fields including the file part.
    pub parts: usize,
}

pub(super) struct PromptText {
    pub text: Option<String>,
}

pub(super) fn prepare(
    model: &RemoteModel,
    samples: &[f32],
    hotwords: Option<&str>,
) -> Result<Prepared, String> {
    let wav = wav_bytes(samples)?;
    let model = model.wire_model();
    let prompt = prompt_text(hotwords);
    let parts = if prompt.text.is_some() { 4 } else { 3 };
    loop {
        let boundary = random_hex_id()?;
        let body = encode(&boundary, &model, prompt.text.as_deref(), &wav);
        // Each part delimiter plus the closing delimiter is the expected
        // count; any further occurrence came from the body bytes.
        if occurrences(&body, boundary.as_bytes()) > parts + 1 {
            continue;
        }
        check_upload_size(body.len())?;
        return Ok(Prepared {
            boundary,
            body,
            parts,
        });
    }
}

/// Plain comma-separated canonical terms; an empty or blank list sends no
/// prompt field at all. Existing hotwords are never truncated.
fn join_hotwords(hotwords: &str) -> Option<String> {
    let joined = hotwords
        .split('\n')
        .map(str::trim)
        .filter(|term| !term.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    (!joined.is_empty()).then_some(joined)
}

pub(super) fn prompt_text(hotwords: Option<&str>) -> PromptText {
    PromptText {
        text: hotwords.and_then(join_hotwords),
    }
}

pub(super) fn check_upload_size(len: usize) -> Result<(), String> {
    if len > MAX_UPLOAD_BYTES {
        return Err("the recording is too large to upload (limit 25 MiB)".into());
    }
    Ok(())
}

fn occurrences(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

fn encode(boundary: &str, model: &str, prompt: Option<&str>, wav: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav.len() + 512);
    field(&mut body, boundary, "model", model);
    field(&mut body, boundary, "response_format", "json");
    if let Some(prompt) = prompt {
        field(&mut body, boundary, "prompt", prompt);
    }
    body.extend_from_slice(b"--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(
        b"\r\nContent-Disposition: form-data; name=\"file\"; filename=\"dictation.wav\"\r\nContent-Type: audio/wav\r\n\r\n",
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(b"\r\n--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(b"--\r\n");
    body
}

fn field(body: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    body.extend_from_slice(b"--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
    body.extend_from_slice(name.as_bytes());
    body.extend_from_slice(b"\"\r\n\r\n");
    body.extend_from_slice(value.as_bytes());
    body.extend_from_slice(b"\r\n");
}
