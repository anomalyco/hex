//! RFC 7578 multipart bodies for OpenAI-compatible audio transcriptions.
//!
//! The optional prompt carries local OCR context first and canonical hotwords
//! last so Whisper's trailing prompt window keeps the term spelling hints. OCR
//! text is never logged; metadata records only attachment flags and sizes.

use crate::console::RemoteModel;

use super::{random_hex_id, wav_bytes};

/// The largest multipart upload Hex sends without calling the provider.
pub(super) const MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;
/// The most Unicode characters the prompt field keeps when OCR is included.
pub(super) const MAX_OCR_PROMPT_CHARS: usize = 500;

pub(super) struct Prepared {
    pub boundary: String,
    pub body: Vec<u8>,
    /// Form fields including the file part.
    pub parts: usize,
    /// Whether OCR text made it into the prompt field.
    pub ocr_attached: bool,
    /// Bytes of the OCR portion actually included in the prompt.
    pub ocr_bytes: usize,
    /// The trimmed OCR prompt recorded on History, None when OCR was omitted.
    pub ocr_prompt: Option<String>,
}

pub(super) struct PromptText {
    pub text: Option<String>,
    pub ocr_attached: bool,
    pub ocr_bytes: usize,
    pub ocr_prompt: Option<String>,
}

pub(super) fn prepare(
    model: &RemoteModel,
    samples: &[f32],
    hotwords: Option<&str>,
    ocr: Option<&str>,
) -> Result<Prepared, String> {
    let wav = wav_bytes(samples)?;
    let model = model.wire_model();
    let prompt = prompt_text(ocr, hotwords);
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
            ocr_attached: prompt.ocr_attached,
            ocr_bytes: prompt.ocr_bytes,
            ocr_prompt: prompt.ocr_prompt,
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

fn normalize_ocr(ocr: &str) -> Option<String> {
    let normalized = ocr.split_whitespace().collect::<Vec<_>>().join(" ");
    (!normalized.is_empty()).then_some(normalized)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub(super) fn prompt_text(ocr: Option<&str>, hotwords: Option<&str>) -> PromptText {
    let hotwords = hotwords.and_then(join_hotwords);
    let normalized_ocr = ocr.and_then(normalize_ocr);
    let history_ocr = ocr
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    match (normalized_ocr, hotwords) {
        (None, hotwords) => PromptText {
            text: hotwords,
            ocr_attached: false,
            ocr_bytes: 0,
            ocr_prompt: None,
        },
        (Some(ocr), None) => {
            let used = truncate_chars(&ocr, MAX_OCR_PROMPT_CHARS);
            PromptText {
                text: Some(used.clone()),
                ocr_attached: true,
                ocr_bytes: used.len(),
                ocr_prompt: history_ocr,
            }
        }
        (Some(ocr), Some(hotwords)) => {
            let hotwords_chars = hotwords.chars().count();
            if hotwords_chars + 2 < MAX_OCR_PROMPT_CHARS {
                let budget = MAX_OCR_PROMPT_CHARS - hotwords_chars - 2;
                let used = truncate_chars(&ocr, budget);
                let text = format!("{used}, {hotwords}");
                PromptText {
                    text: Some(text),
                    ocr_attached: true,
                    ocr_bytes: used.len(),
                    ocr_prompt: history_ocr,
                }
            } else {
                PromptText {
                    text: Some(hotwords),
                    ocr_attached: false,
                    ocr_bytes: 0,
                    ocr_prompt: None,
                }
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::RemoteModelApi;

    fn model() -> RemoteModel {
        RemoteModel {
            provider_key: "opencode".into(),
            model_id: "asr-model".into(),
            name: "ASR model".into(),
            api: RemoteModelApi::Transcription,
            image_input: false,
            variants: Vec::new(),
        }
    }

    #[test]
    fn prompt_puts_ocr_first_and_preserves_full_hotwords_within_500_chars() {
        let hotwords = "alpha\nbeta\ngamma";
        let joined = "alpha, beta, gamma";
        let long_ocr = "x".repeat(700);
        let prompt = prompt_text(Some(&long_ocr), Some(hotwords));
        let text = prompt.text.as_deref().unwrap();
        assert!(text.ends_with(&format!(", {joined}")));
        assert_eq!(text.chars().count(), MAX_OCR_PROMPT_CHARS);
        assert_eq!(
            prompt.ocr_bytes,
            MAX_OCR_PROMPT_CHARS - joined.chars().count() - 2
        );
        assert!(prompt.ocr_attached);
        assert_eq!(prompt.ocr_prompt.as_deref(), Some(long_ocr.as_str()));

        // Whitespace is collapsed for OCR and ignored when empty.
        let prompt = prompt_text(Some("  first\n\tsecond   third  "), None);
        assert_eq!(prompt.text.as_deref(), Some("first second third"));
        let whitespace = "x ".repeat(600);
        let prompt = prompt_text(Some(&whitespace), None);
        assert_eq!(
            prompt.text.as_ref().unwrap().chars().count(),
            MAX_OCR_PROMPT_CHARS
        );
        assert!(prompt.ocr_attached);
        let prompt = prompt_text(Some(" \n\t "), Some("one\n\ntwo"));
        assert_eq!(prompt.text.as_deref(), Some("one, two"));
        assert!(!prompt.ocr_attached);
        assert_eq!(prompt.ocr_bytes, 0);
        assert_eq!(prompt.ocr_prompt, None);

        // Hotwords are never truncated; at >=498 chars they win over OCR.
        let hot_498 = "h".repeat(498);
        let prompt = prompt_text(Some("screen"), Some(&hot_498));
        assert_eq!(prompt.text.as_deref(), Some(hot_498.as_str()));
        assert!(!prompt.ocr_attached);
        assert_eq!(prompt.ocr_prompt, None);
        let hot_497 = "h".repeat(497);
        let prompt = prompt_text(Some("screen"), Some(&hot_497));
        assert_eq!(
            prompt.text.as_deref(),
            Some(format!("s, {hot_497}").as_str())
        );
        assert!(prompt.ocr_attached);
        let long_hot = "h".repeat(600);
        let prompt = prompt_text(Some("screen"), Some(&long_hot));
        assert_eq!(prompt.text.as_deref(), Some(long_hot.as_str()));
        assert!(!prompt.ocr_attached);
    }

    #[test]
    fn prepared_multipart_carries_the_combined_prompt() {
        let prepared = prepare(
            &model(),
            &[],
            Some("hot one\nhot two"),
            Some("screen\nwords"),
        )
        .unwrap();
        assert_eq!(prepared.parts, 4);
        assert!(prepared.ocr_attached);
        assert_eq!(prepared.ocr_bytes, "screen words".len());
        assert_eq!(prepared.ocr_prompt.as_deref(), Some("screen\nwords"));
        let body = String::from_utf8_lossy(&prepared.body);
        assert!(body.contains(
            "Content-Disposition: form-data; name=\"prompt\"\r\n\r\nscreen words, hot one, hot two\r\n"
        ));
        assert!(!body.contains("CANARY"));

        let hotwords_only = prepare(&model(), &[], Some("hot one"), Some(" \n ")).unwrap();
        assert_eq!(hotwords_only.parts, 4);
        assert!(!hotwords_only.ocr_attached);
        assert_eq!(hotwords_only.ocr_bytes, 0);
        assert_eq!(hotwords_only.ocr_prompt, None);
        let body = String::from_utf8_lossy(&hotwords_only.body);
        assert!(
            body.contains("Content-Disposition: form-data; name=\"prompt\"\r\n\r\nhot one\r\n")
        );
    }
}
