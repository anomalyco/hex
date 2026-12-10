//! `POST /v1/audio/transcriptions` on the phone listener: OpenAI's audio
//! transcription request, so any client written for it (a self-hosted
//! Whisper front end, a script) can use this computer's Hex with a paired
//! phone token as its API key. Same rules as a phone's clip: the model
//! dictation holds, at most 30 s, after dictation, never a second copy, and
//! nothing saved.
//!
//! Takes `multipart/form-data` with `file` (WAV, MP3, M4A/AAC, FLAC, Ogg
//! Vorbis or Opus, WebM/MKV audio) and optionally `model`, `language`,
//! `prompt`, `temperature` (accepted and ignored: the held model and
//! language decide) and `response_format` (`json`, the default, `text`, or
//! `verbose_json`).

use std::net::TcpStream;
use std::sync::atomic::Ordering;

use super::http::{BodyReadError, HttpResponse};
use super::{
    HttpContext, HttpRequest, RequestAction, TRANSCRIPTION_POLL_INTERVAL, UPLOAD_DEADLINE,
    client_aborted, read_body_bounded,
};
use crate::transcription::models::TranscriptionSelection;
use crate::transcription::service::{AudioAdmission, Placement, TranscriptionServiceError};
use crate::transcription::transcript::TimestampLevel;

/// The upload, with room for the form around a 6 MiB recording.
pub(super) const MAX_BYTES: usize = super::phones::MAX_CLIP_BYTES + 64 * 1024;
const MAX_PARTS: usize = 16;
const MAX_FIELD_BYTES: usize = 4 * 1024;
const MAX_CLIP_MS: u64 = 30_000;

pub(super) struct Admitted {
    selection: TranscriptionSelection,
    admission: AudioAdmission,
    boundary: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Json,
    Text,
    VerboseJson,
}

/// Admits a request before its body is read: its form's boundary, the held
/// model, and the one audio slot.
pub(super) fn action(request: HttpRequest, context: &HttpContext) -> RequestAction {
    let respond = |status, code, message| RequestAction::Respond(error(status, code, message));
    let Some(boundary) = request.content_type.as_deref().and_then(boundary) else {
        return respond(
            415,
            "unsupported_media_type",
            "Send multipart/form-data with a file field",
        );
    };
    let Some(content_length) = request.content_length else {
        return respond(411, "length_required", "Content-Length is required");
    };
    if content_length > MAX_BYTES {
        return respond(413, "file_too_large", "The file is larger than 6 MiB");
    }
    let Some(engine) = crate::transcription::engine::TranscriptionEngine::shared() else {
        return respond(
            503,
            "engine_unavailable",
            "Hex's dictation engine isn't running",
        );
    };
    let Some(selection) = engine.held_selection() else {
        return respond(503, "model_not_loaded", "Hex holds no speech model");
    };
    let Some(admission) = context.transcription.admit_audio() else {
        return respond(
            429,
            "queue_full",
            "Another transcription is running; retry shortly",
        );
    };
    RequestAction::OpenAi {
        admitted: Admitted {
            selection,
            admission,
            boundary,
        },
        content_length,
        body_prefix: request.body_prefix,
    }
}

/// Reads the form, transcribes its file, and answers in the asked format.
pub(super) fn transcribe(
    stream: &mut TcpStream,
    admitted: Admitted,
    content_length: usize,
    mut body: Vec<u8>,
    context: &HttpContext,
) -> Option<HttpResponse> {
    let Admitted {
        selection,
        admission,
        boundary,
    } = admitted;
    match read_body_bounded(
        stream,
        content_length,
        &mut body,
        &context.shutdown,
        MAX_BYTES,
        UPLOAD_DEADLINE,
    ) {
        Ok(()) => {}
        Err(BodyReadError::Shutdown) => return None,
        Err(BodyReadError::Deadline) => {
            return Some(error(408, "upload_timeout", "The upload took too long"));
        }
        Err(_) => return Some(error(400, "invalid_request", "The upload was incomplete")),
    }
    let Some(form) = parse_form(&body, &boundary) else {
        return Some(error(400, "invalid_request", "The form could not be read"));
    };
    let format = match form.field("response_format").as_deref() {
        None | Some("json") => Format::Json,
        Some("text") => Format::Text,
        Some("verbose_json") => Format::VerboseJson,
        Some(_) => {
            return Some(error(
                400,
                "unsupported_response_format",
                "response_format must be json, text, or verbose_json",
            ));
        }
    };
    let Some(file) = form.parts.into_iter().find(|part| part.name == "file") else {
        return Some(error(400, "invalid_request", "The form has no file field"));
    };
    let extension = file
        .filename
        .as_deref()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, extension)| extension.to_ascii_lowercase());
    let clip = match crate::transcription::pieces::decode_upload(
        file.data,
        extension.as_deref(),
        MAX_CLIP_MS,
    ) {
        Ok(clip) => clip,
        Err(crate::transcription::pieces::UploadError::TooLong) => {
            return Some(error(
                413,
                "audio_too_long",
                "Audio over 30 seconds isn't taken here",
            ));
        }
        Err(crate::transcription::pieces::UploadError::Unsupported) => {
            return Some(error(
                415,
                "unsupported_audio",
                "Hex can't decode this audio format",
            ));
        }
        Err(crate::transcription::pieces::UploadError::Invalid) => {
            return Some(error(400, "invalid_audio", "The file isn't readable audio"));
        }
    };
    let duration_ms = clip.duration_ms;
    let language = selection.language.clone();
    let job = match context.transcription.transcribe_placed(
        selection,
        clip,
        admission,
        TimestampLevel::None,
        Placement::SharedOnly,
    ) {
        Ok(job) => job,
        Err(failure) => return Some(service_error(failure)),
    };
    loop {
        match job.wait_timeout(TRANSCRIPTION_POLL_INTERVAL) {
            Ok(Some(Ok(transcript))) => {
                return Some(answer(format, &transcript.text, &language, duration_ms));
            }
            Ok(Some(Err(failure))) | Err(failure) => return Some(service_error(failure)),
            Ok(None) => {
                if context.shutdown.load(Ordering::Acquire) || client_aborted(stream) {
                    job.cancel();
                    return None;
                }
            }
        }
    }
}

fn answer(format: Format, text: &str, language: &str, duration_ms: u64) -> HttpResponse {
    match format {
        Format::Json => HttpResponse::json(200, &serde_json::json!({ "text": text })),
        Format::Text => HttpResponse {
            status: 200,
            reason: super::http::reason(200),
            content_type: Some("text/plain; charset=utf-8"),
            body: text.as_bytes().to_vec(),
        },
        Format::VerboseJson => HttpResponse::json(
            200,
            &serde_json::json!({
                "task": "transcribe",
                "language": language,
                "duration": duration_ms as f64 / 1_000.0,
                "text": text,
                "segments": [],
            }),
        ),
    }
}

fn service_error(failure: TranscriptionServiceError) -> HttpResponse {
    match failure {
        TranscriptionServiceError::EngineBusy => error(
            503,
            "computer_busy",
            "Hex's dictation kept the engine busy; retry shortly",
        ),
        TranscriptionServiceError::TooLong => error(
            413,
            "audio_too_long",
            "Audio over 30 seconds isn't taken here",
        ),
        TranscriptionServiceError::QueueFull => {
            error(429, "queue_full", "Another transcription is running")
        }
        _ => error(500, "transcription_failed", "Transcription failed"),
    }
}

/// OpenAI's error body.
fn error(status: u16, code: &str, message: &str) -> HttpResponse {
    let kind = if status >= 500 {
        "server_error"
    } else {
        "invalid_request_error"
    };
    HttpResponse::json(
        status,
        &serde_json::json!({ "error": { "message": message, "type": kind, "code": code } }),
    )
}

/// `multipart/form-data; boundary=…`'s boundary.
fn boundary(content_type: &str) -> Option<String> {
    let mut parts = content_type.split(';');
    if !parts
        .next()?
        .trim()
        .eq_ignore_ascii_case("multipart/form-data")
    {
        return None;
    }
    parts.find_map(|part| {
        let (name, value) = part.trim().split_once('=')?;
        if !name.trim().eq_ignore_ascii_case("boundary") {
            return None;
        }
        let value = value.trim().trim_matches('"');
        (!value.is_empty() && value.len() <= 70).then(|| value.to_owned())
    })
}

struct Part {
    name: String,
    filename: Option<String>,
    data: Vec<u8>,
}

struct Form {
    parts: Vec<Part>,
}

impl Form {
    fn field(&self, name: &str) -> Option<String> {
        self.parts
            .iter()
            .find(|part| part.name == name && part.filename.is_none())
            .and_then(|part| std::str::from_utf8(&part.data).ok())
            .map(|value| value.trim().to_owned())
    }
}

/// The form's parts, or `None` for anything malformed.
fn parse_form(body: &[u8], boundary: &str) -> Option<Form> {
    let delimiter = format!("--{boundary}");
    let separator = format!("\r\n--{boundary}");
    let mut rest = body.strip_prefix(delimiter.as_bytes())?;
    let mut parts = Vec::new();
    loop {
        if rest.starts_with(b"--") {
            return Some(Form { parts });
        }
        rest = rest.strip_prefix(b"\r\n")?;
        let header_end = find(rest, b"\r\n\r\n")?;
        let headers = std::str::from_utf8(&rest[..header_end]).ok()?;
        let content = &rest[header_end + 4..];
        let end = find(content, separator.as_bytes())?;
        let (name, filename) = disposition(headers)?;
        if filename.is_none() && end > MAX_FIELD_BYTES {
            return None;
        }
        parts.push(Part {
            name,
            filename,
            data: content[..end].to_vec(),
        });
        if parts.len() > MAX_PARTS {
            return None;
        }
        rest = &content[end + separator.len()..];
    }
}

/// `Content-Disposition: form-data; name="…"; filename="…"`.
fn disposition(headers: &str) -> Option<(String, Option<String>)> {
    let line = headers.split("\r\n").find(|line| {
        line.split_once(':')
            .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("content-disposition"))
    })?;
    let (_, value) = line.split_once(':')?;
    let mut name = None;
    let mut filename = None;
    for parameter in value.split(';').skip(1) {
        let Some((key, value)) = parameter.trim().split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_owned();
        match key.trim() {
            "name" => name = Some(value),
            "filename" => filename = Some(value),
            _ => {}
        }
    }
    Some((name?, filename))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(boundary: &str, parts: &[(&str, Option<&str>, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (name, filename, data) in parts {
            body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            match filename {
                Some(filename) => body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes(),
                ),
                None => body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
                ),
            }
            body.extend_from_slice(data);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        body
    }

    #[test]
    fn the_boundary_comes_from_a_form_data_content_type_only() {
        assert_eq!(
            boundary("multipart/form-data; boundary=----abc123").as_deref(),
            Some("----abc123")
        );
        assert_eq!(
            boundary("Multipart/Form-Data; charset=utf-8; boundary=\"x y\"").as_deref(),
            Some("x y")
        );
        assert_eq!(boundary("audio/wav"), None);
        assert_eq!(boundary("multipart/form-data"), None);
        assert_eq!(
            boundary(&format!("multipart/form-data; boundary={}", "x".repeat(71))),
            None
        );
    }

    #[test]
    fn a_clients_form_reads_back_with_its_file_and_fields() {
        let audio = b"RIFF\r\n--not-the-boundary\x00\xff";
        let body = form(
            "XyZ",
            &[
                ("model", None, b"whisper-1"),
                ("response_format", None, b"verbose_json"),
                ("file", Some("clip.m4a"), audio),
            ],
        );
        let form = parse_form(&body, "XyZ").unwrap();
        assert_eq!(form.field("model").as_deref(), Some("whisper-1"));
        assert_eq!(
            form.field("response_format").as_deref(),
            Some("verbose_json")
        );
        let file = form.parts.iter().find(|part| part.name == "file").unwrap();
        assert_eq!(file.filename.as_deref(), Some("clip.m4a"));
        assert_eq!(file.data, audio);
    }

    #[test]
    fn malformed_forms_are_refused() {
        let good = form("b", &[("file", Some("a.wav"), b"x")]);
        assert!(parse_form(&good, "other").is_none());
        assert!(parse_form(&good[..good.len() - 8], "b").is_none());
        assert!(parse_form(b"--b\r\nno headers end", "b").is_none());
        let unnamed = b"--b\r\nContent-Disposition: form-data\r\n\r\nx\r\n--b--\r\n";
        assert!(parse_form(unnamed, "b").is_none());
        let huge_field = form("b", &[("prompt", None, &vec![b'a'; MAX_FIELD_BYTES + 1])]);
        assert!(parse_form(&huge_field, "b").is_none());
        let many: Vec<(&str, Option<&str>, &[u8])> =
            (0..=MAX_PARTS).map(|_| ("x", None, &b"1"[..])).collect();
        assert!(parse_form(&form("b", &many), "b").is_none());
    }

    #[test]
    fn an_upload_decodes_in_memory_and_stops_past_thirty_seconds() {
        use crate::transcription::pieces::{UploadError, decode_upload, wav_bytes};
        let second = wav_bytes(&vec![0.1; 16_000]).unwrap();
        let clip = decode_upload(second, Some("wav"), MAX_CLIP_MS).unwrap();
        assert_eq!(clip.duration_ms, 1_000);
        let long = wav_bytes(&vec![0.1; 31 * 16_000]).unwrap();
        assert_eq!(
            decode_upload(long, None, MAX_CLIP_MS).err(),
            Some(UploadError::TooLong)
        );
        assert!(decode_upload(b"not audio at all".to_vec(), Some("mp3"), MAX_CLIP_MS).is_err());
    }

    #[test]
    fn answers_take_openais_shapes() {
        let json = answer(Format::Json, "hello", "en", 1_500);
        assert_eq!(json.body, br#"{"text":"hello"}"#);
        let text = answer(Format::Text, "hello", "en", 1_500);
        assert_eq!(text.body, b"hello");
        assert_eq!(text.content_type, Some("text/plain; charset=utf-8"));
        let verbose: serde_json::Value =
            serde_json::from_slice(&answer(Format::VerboseJson, "hello", "en", 1_500).body)
                .unwrap();
        assert_eq!(verbose["duration"], 1.5);
        assert_eq!(verbose["language"], "en");
        let refused: serde_json::Value =
            serde_json::from_slice(&error(429, "queue_full", "busy").body).unwrap();
        assert_eq!(refused["error"]["code"], "queue_full");
        assert_eq!(refused["error"]["type"], "invalid_request_error");
    }
}
