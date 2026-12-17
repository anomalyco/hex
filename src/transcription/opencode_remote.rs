//! Remote dictation transcription (Labs › Transcribe with OpenCode).
//!
//! Exposes one kind-agnostic seam ([`transcribe_dictation`]) for the dictation
//! pipeline so future server kinds can live behind `remote.kind` without
//! changing the pipeline. Today only `remote.kind == "opencode"` is wired up,
//! talking to an already-running loopback OpenCode service via
//! [`crate::desktop::opencode_service`].
//!
//! Audio stays in memory only (never written to disk), and logs never record
//! transcript text, response bodies, URLs, or passwords.

use std::collections::HashSet;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, WrapErr, eyre};
use serde::Deserialize;

use crate::app_settings::{REMOTE_KIND_OPENCODE, parse_model_key};
use crate::desktop::opencode_service::{self, Missing, Service};
use crate::transcription::engine::{PendingTranscript, Source, Transcribed, TranscriptionEngine};
use crate::transcription::models::AUTO_LANGUAGE;

/// Clips longer than 5 minutes (~9.6 MB of 16 kHz mono 16-bit WAV) skip remote
/// transcription and run on the on-device model instead.
pub(crate) const MAX_REMOTE_SAMPLES: usize = 5 * 60 * 16_000;

/// Short loopback connect timeout, separate from the overall deadline.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(1_500);

/// Loopback `/api/info` discovery budget so a stalled service falls back fast.
const DISCOVERY_TIMEOUT: Duration = Duration::from_millis(1_500);

/// Deadline for loading the transcription model list in Settings › Labs.
const CATALOG_DEADLINE: Duration = Duration::from_secs(10);

const BASE_DEADLINE_SECS: f64 = 20.0;
const MAX_DEADLINE_SECS: f64 = 90.0;
const MODELS_PATH: &str = "/api/model?types=transcription";
const TRANSCRIBE_PATH: &str = "/api/experimental/generate/transcription";

/// One remote transcription model offered by OpenCode.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RemoteModel {
    pub(crate) provider_id: String,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) key: String,
}

/// A remote transcript ready to enter Hex's normal dictation output pipeline.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RemoteTranscript {
    pub(crate) text: String,
    pub(crate) language: Option<String>,
    pub(crate) finish_ms: u64,
}

/// A finished dictation job's transcript source: either already submitted to
/// the local engine, or routed through the remote seam with automatic
/// on-device fallback in the same job step.
pub(crate) enum DictationTranscript {
    Local(PendingTranscript),
    Remote {
        engine: Arc<TranscriptionEngine>,
        samples: Vec<f32>,
        language: String,
        vocabulary: Vec<String>,
        #[cfg(target_os = "macos")]
        offline: crate::transcription::engine::Offline,
    },
}

impl DictationTranscript {
    /// Submits a finished dictation clip either to the remote seam (cancelling
    /// any live stream or pre-encoded pause chunks) or directly to `engine`.
    #[cfg(target_os = "macos")]
    pub(crate) fn submit(
        engine: &Arc<TranscriptionEngine>,
        allow_remote: bool,
        (stream, pause_chunks, samples): (
            Option<crate::transcription::engine::LiveStream>,
            Option<crate::transcription::engine::PauseChunks>,
            Vec<f32>,
        ),
        language: &str,
        offline: crate::transcription::engine::Offline,
    ) -> Result<Self, &'static str> {
        if allow_remote && should_try_remote(samples.len()) {
            drop(stream);
            drop(pause_chunks);
            Ok(Self::Remote {
                engine: Arc::clone(engine),
                samples,
                language: language.to_owned(),
                vocabulary: crate::dictation::vocabulary::terms(),
                offline,
            })
        } else {
            Ok(Self::Local(
                engine
                    .finish_with_chunks(stream, pause_chunks, samples, offline)
                    .map_err(|_| "dictation worker is unavailable")?,
            ))
        }
    }

    /// Submits a finished dictation clip either to the remote seam (cancelling
    /// any live stream or pre-encoded pause chunks) or directly to `engine`.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn submit(
        engine: &Arc<TranscriptionEngine>,
        allow_remote: bool,
        stream: Option<crate::transcription::engine::LiveStream>,
        pause_chunks: Option<crate::transcription::engine::PauseChunks>,
        samples: Vec<f32>,
        language: &str,
    ) -> Result<Self> {
        if allow_remote && should_try_remote(samples.len()) {
            drop(stream);
            drop(pause_chunks);
            Ok(Self::Remote {
                engine: Arc::clone(engine),
                samples,
                language: language.to_owned(),
                vocabulary: crate::dictation::vocabulary::terms(),
            })
        } else {
            Ok(Self::Local(engine.finish(stream, pause_chunks, samples)?))
        }
    }

    pub(crate) fn wait(self, cancelled: &AtomicBool) -> Result<Transcribed, String> {
        match self {
            Self::Local(pending) => pending.wait(),
            Self::Remote {
                engine,
                samples,
                language,
                vocabulary,
                #[cfg(target_os = "macos")]
                offline,
            } => {
                let stopping = || {
                    cancelled.load(Ordering::Acquire) || crate::desktop::process_exit::quitting()
                };
                if stopping() {
                    return Err("transcription was cancelled".into());
                }
                let deadline = transcription_deadline(samples.len());
                if let Some(remote) =
                    transcribe_dictation(&samples, &language, &vocabulary, deadline, cancelled)
                {
                    return Ok(Transcribed {
                        model: None,
                        text: remote.text,
                        language: remote.language,
                        source: Source::OpenCode,
                        finish_ms: remote.finish_ms,
                    });
                }
                // Do not start a fresh on-device fallback while shutting down.
                if stopping() {
                    return Err("transcription was cancelled".into());
                }
                #[cfg(target_os = "macos")]
                let pending = engine
                    .finish_with_chunks(None, None, samples, offline)
                    .map_err(|_| "dictation worker is unavailable".to_string())?;
                #[cfg(not(target_os = "macos"))]
                let pending = engine
                    .finish(None, None, samples)
                    .map_err(|_| "dictation worker is unavailable".to_string())?;
                pending.wait()
            }
        }
    }
}

/// Overall deadline for one remote clip: 20 s plus the clip's length, capped
/// at 90 s.
pub(crate) fn transcription_deadline(samples: usize) -> Duration {
    let clip_secs = samples as f64 / 16_000.0;
    Duration::from_secs_f64((BASE_DEADLINE_SECS + clip_secs).min(MAX_DEADLINE_SECS))
}

/// Whether a finished dictation clip should enter the remote seam ahead of the
/// on-device model. Checked at submission time so local streaming keeps
/// running undisturbed when remote transcription is off, unconfigured, or the
/// clip exceeds the 5-minute remote cap.
pub(crate) fn should_try_remote(samples_len: usize) -> bool {
    samples_len > 0
        && samples_len <= MAX_REMOTE_SAMPLES
        && crate::labs::remote_transcription()
        && crate::app_settings::remote_settings().is_configured()
}

/// Kind-agnostic seam in the dictation pipeline: tries the configured remote
/// backend for one finished 16 kHz mono clip and returns `Some(transcript)` on
/// non-empty text, or `None` to fall back to the on-device model.
///
/// `vocabulary` carries the user's personal vocabulary terms so backends can
/// bias recognition when supported; the OpenCode backend does not forward
/// vocabulary in `prompt` yet.
pub(crate) fn transcribe_dictation(
    samples: &[f32],
    language: &str,
    vocabulary: &[String],
    deadline: Duration,
    cancelled: &AtomicBool,
) -> Option<RemoteTranscript> {
    if samples.is_empty() || samples.len() > MAX_REMOTE_SAMPLES {
        return None;
    }
    if !crate::labs::remote_transcription() {
        return None;
    }
    let remote = crate::app_settings::remote_settings();
    match remote.kind.as_deref() {
        Some(REMOTE_KIND_OPENCODE) => transcribe_opencode(
            samples,
            &remote.model,
            language,
            vocabulary,
            deadline,
            cancelled,
        ),
        // Unset or unknown `remote.kind`: treat as unconfigured (on-device).
        _ => None,
    }
}

/// Loads available transcription models from the running OpenCode service.
/// Returns `Ok(None)` when OpenCode isn't running; call off the UI thread.
pub(crate) fn list_models() -> Result<Option<Vec<RemoteModel>>> {
    let service = match opencode_service::find() {
        Ok(service) => service,
        Err(Missing::NotRunning) => return Ok(None),
        Err(missing) => return Err(eyre!(missing.message())),
    };
    let workspace = crate::app_paths::opencode_workspace()?;
    let models = list_models_from(
        &service,
        Some(&workspace),
        CATALOG_DEADLINE,
        &AtomicBool::new(false),
    )?;
    Ok(Some(models))
}

fn list_models_from(
    service: &Service,
    directory: Option<&Path>,
    deadline: Duration,
    cancelled: &AtomicBool,
) -> Result<Vec<RemoteModel>> {
    let response = service.request_with_connect_timeout(
        "GET",
        MODELS_PATH,
        None,
        directory,
        CONNECT_TIMEOUT,
        deadline,
        cancelled,
    )?;
    if !(200..300).contains(&response.status) {
        return Err(eyre!(
            "OpenCode {MODELS_PATH} answered HTTP {}",
            response.status
        ));
    }
    parse_models_response(&response.body)
}

#[derive(Deserialize)]
struct ModelEntry {
    id: String,
    #[serde(rename = "providerID")]
    provider_id: String,
    #[serde(default)]
    name: String,
    #[serde(default = "default_enabled")]
    enabled: bool,
}

fn default_enabled() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ModelsPayload {
    Wrapped { data: Vec<ModelEntry> },
    Array(Vec<ModelEntry>),
}

fn parse_models_response(body: &[u8]) -> Result<Vec<RemoteModel>> {
    let value: serde_json::Value = serde_json::from_slice(body)
        .wrap_err("OpenCode /api/model?types=transcription returned invalid JSON")?;
    if let Some(message) = value.get("message").and_then(|message| message.as_str())
        && value.get("_tag").is_some()
    {
        return Err(eyre!("OpenCode /api/model failed: {message}"));
    }
    let payload: ModelsPayload = serde_json::from_value(value)
        .wrap_err("OpenCode /api/model?types=transcription returned an invalid response")?;
    let entries = match payload {
        ModelsPayload::Wrapped { data } | ModelsPayload::Array(data) => data,
    };
    let mut seen = HashSet::new();
    let mut models = Vec::with_capacity(entries.len());
    for entry in entries {
        if !entry.enabled {
            continue;
        }
        let provider_id = entry.provider_id.trim();
        let id = entry.id.trim();
        if provider_id.is_empty() || id.is_empty() {
            continue;
        }
        let key = format!("{provider_id}/{id}");
        if !seen.insert(key.clone()) {
            continue;
        }
        let name = if entry.name.trim().is_empty() {
            id.to_owned()
        } else {
            entry.name.trim().to_owned()
        };
        models.push(RemoteModel {
            provider_id: provider_id.to_owned(),
            id: id.to_owned(),
            name,
            key,
        });
    }
    Ok(models)
}

fn transcribe_opencode(
    samples: &[f32],
    model_key: &str,
    language: &str,
    vocabulary: &[String],
    deadline: Duration,
    cancelled: &AtomicBool,
) -> Option<RemoteTranscript> {
    let audio_ms = samples.len() as u64 / 16;
    let Some((provider_id, model_id)) = parse_model_key(model_key) else {
        tracing::info!(
            reason = "invalid_model",
            audio_ms,
            "OpenCode transcription fell back to on-device"
        );
        return None;
    };
    let started = Instant::now();
    let service =
        match opencode_service::find_cancellable(deadline.min(DISCOVERY_TIMEOUT), cancelled) {
            Ok(service) => service,
            Err(Missing::NotRunning) => {
                tracing::info!(
                    reason = "not_running",
                    audio_ms,
                    "OpenCode transcription fell back to on-device"
                );
                return None;
            }
            Err(Missing::Outdated) => {
                tracing::info!(
                    reason = "outdated",
                    audio_ms,
                    "OpenCode transcription fell back to on-device"
                );
                return None;
            }
        };
    let remaining = deadline.saturating_sub(started.elapsed());
    transcribe_opencode_with(
        &service,
        samples,
        provider_id,
        model_id,
        language,
        vocabulary,
        remaining,
        cancelled,
        started,
    )
}

#[derive(Deserialize)]
struct TranscriptionEnvelope {
    data: TranscriptionData,
}

#[derive(Deserialize)]
struct TranscriptionData {
    text: String,
    #[serde(default)]
    language: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn transcribe_opencode_with(
    service: &Service,
    samples: &[f32],
    provider_id: &str,
    model_id: &str,
    language: &str,
    _vocabulary: &[String],
    deadline: Duration,
    cancelled: &AtomicBool,
    started: Instant,
) -> Option<RemoteTranscript> {
    // Vocabulary terms are passed through the seam for future backends; the
    // OpenCode endpoint does not receive personal vocabulary in `prompt` yet.
    let audio_ms = samples.len() as u64 / 16;
    let mut wav = Cursor::new(Vec::with_capacity(44 + samples.len() * 2));
    if crate::history::recordings::write_pcm16_wav(&mut wav, samples).is_err() {
        tracing::info!(
            reason = "wav_encode",
            audio_ms,
            "OpenCode transcription fell back to on-device"
        );
        return None;
    }
    let encoded_wav = opencode_service::base64(&wav.into_inner());
    let mut payload = serde_json::json!({
        "model": {
            "providerID": provider_id,
            "id": model_id,
        },
        "audio": {
            "data": encoded_wav,
            "mime": "audio/wav",
        },
    });
    let lang = language.trim();
    if !lang.is_empty()
        && !lang.eq_ignore_ascii_case(AUTO_LANGUAGE)
        && let Some(object) = payload.as_object_mut()
    {
        object.insert(
            "language".into(),
            serde_json::Value::String(lang.to_owned()),
        );
    }
    let Ok(body) = serde_json::to_vec(&payload) else {
        tracing::info!(
            reason = "serialize",
            audio_ms,
            "OpenCode transcription fell back to on-device"
        );
        return None;
    };
    let response = match service.request_with_connect_timeout(
        "POST",
        TRANSCRIBE_PATH,
        Some(&body),
        None,
        CONNECT_TIMEOUT,
        deadline,
        cancelled,
    ) {
        Ok(response) => response,
        Err(error) => {
            let message = error.to_string();
            let reason = if message.contains("exceeded") {
                "timeout"
            } else if message.contains("cancelled") {
                "cancelled"
            } else {
                "transport"
            };
            tracing::info!(
                reason,
                audio_ms,
                "OpenCode transcription fell back to on-device"
            );
            return None;
        }
    };
    if response.status != 200 {
        tracing::info!(
            reason = "http_status",
            status = response.status,
            audio_ms,
            "OpenCode transcription fell back to on-device"
        );
        return None;
    }
    let parsed: TranscriptionEnvelope = match serde_json::from_slice(&response.body) {
        Ok(parsed) => parsed,
        Err(_) => {
            tracing::info!(
                reason = "invalid_response",
                audio_ms,
                "OpenCode transcription fell back to on-device"
            );
            return None;
        }
    };
    if parsed.data.text.trim().is_empty() {
        tracing::info!(
            reason = "empty",
            audio_ms,
            "OpenCode transcription fell back to on-device"
        );
        return None;
    }
    let finish_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    tracing::info!(
        backend = "opencode",
        model = %format!("{provider_id}/{model_id}"),
        finish_ms,
        audio_ms,
        "transcribed dictation with OpenCode"
    );
    Some(RemoteTranscript {
        text: parsed.data.text,
        language: parsed.data.language,
        finish_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::opencode_service::tests::{fixture, serve};

    fn decode_base64_prefix(encoded: &str) -> Vec<u8> {
        let val = |b: u8| -> Option<u32> {
            match b {
                b'A'..=b'Z' => Some(u32::from(b - b'A')),
                b'a'..=b'z' => Some(u32::from(b - b'a' + 26)),
                b'0'..=b'9' => Some(u32::from(b - b'0' + 52)),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        };
        let mut out = Vec::new();
        for chunk in encoded.as_bytes().chunks(4) {
            if chunk.len() < 4 {
                break;
            }
            let a = val(chunk[0]).unwrap();
            let b = val(chunk[1]).unwrap();
            out.push(((a << 2) | (b >> 4)) as u8);
            if chunk[2] != b'=' {
                let c = val(chunk[2]).unwrap();
                out.push((((b & 0x0f) << 4) | (c >> 2)) as u8);
                if chunk[3] != b'=' {
                    let d = val(chunk[3]).unwrap();
                    out.push((((c & 0x03) << 6) | d) as u8);
                }
            }
        }
        out
    }

    #[test]
    fn transcription_request_sends_model_wav_and_optional_language() {
        let ok_body =
            r#"{"data":{"text":"hello from opencode","language":"en","duration":0.5}}"#.to_owned();
        let (url, server) = serve(vec![
            (format!("POST {TRANSCRIBE_PATH}"), 200, ok_body.clone()),
            (format!("POST {TRANSCRIBE_PATH}"), 200, ok_body),
        ]);
        let service = fixture(&url);
        let samples = vec![0.25_f32; 8_000];

        let with_lang = transcribe_opencode_with(
            &service,
            &samples,
            "opencode",
            "whisper-large-v3-turbo",
            "en",
            &["OpenCode".into()],
            Duration::from_secs(5),
            &AtomicBool::new(false),
            Instant::now(),
        )
        .expect("transcript returned");
        assert_eq!(with_lang.text, "hello from opencode");
        assert_eq!(with_lang.language.as_deref(), Some("en"));

        let auto_lang = transcribe_opencode_with(
            &service,
            &samples,
            "opencode",
            "whisper-large-v3-turbo",
            AUTO_LANGUAGE,
            &[],
            Duration::from_secs(5),
            &AtomicBool::new(false),
            Instant::now(),
        )
        .expect("auto transcript returned");
        assert_eq!(auto_lang.text, "hello from opencode");

        let received = server.join().unwrap();
        let first: serde_json::Value = serde_json::from_slice(&received[0].1).unwrap();
        assert_eq!(first["model"]["providerID"], "opencode");
        assert_eq!(first["model"]["id"], "whisper-large-v3-turbo");
        assert_eq!(first["audio"]["mime"], "audio/wav");
        assert_eq!(first["language"], "en");
        assert!(first.get("prompt").is_none());
        let wav = decode_base64_prefix(first["audio"]["data"].as_str().unwrap());
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + samples.len() * 2);

        let second: serde_json::Value = serde_json::from_slice(&received[1].1).unwrap();
        assert!(second.get("language").is_none(), "auto omits language");
    }

    #[test]
    fn model_list_parses_object_and_array_and_skips_disabled() {
        let wrapped = r#"{"data":[
            {"providerID":"opencode","id":"whisper-large-v3-turbo","name":"Whisper Large v3 Turbo","enabled":true,"type":"transcription"},
            {"providerID":"opencode","id":"disabled-model","name":"Disabled","enabled":false,"type":"transcription"}
        ]}"#;
        let array = r#"[
            {"providerID":"openai","id":"gpt-transcribe","name":"GPT-Transcribe","enabled":true},
            {"providerID":"openai","id":"off","name":"Off","enabled":false}
        ]"#;
        let (url, server) = serve(vec![
            (format!("GET {MODELS_PATH}"), 200, wrapped.into()),
            (format!("GET {MODELS_PATH}"), 200, array.into()),
        ]);
        let service = fixture(&url);

        let first = list_models_from(
            &service,
            None,
            Duration::from_secs(5),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].key, "opencode/whisper-large-v3-turbo");
        assert_eq!(first[0].name, "Whisper Large v3 Turbo");

        let second = list_models_from(
            &service,
            None,
            Duration::from_secs(5),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].key, "openai/gpt-transcribe");
        assert_eq!(second[0].provider_id, "openai");
        server.join().unwrap();
    }

    #[test]
    fn error_status_or_empty_text_selects_fallback() {
        let (url, server) = serve(vec![
            (
                format!("POST {TRANSCRIBE_PATH}"),
                402,
                r#"{"error":"insufficient balance"}"#.into(),
            ),
            (
                format!("POST {TRANSCRIBE_PATH}"),
                200,
                r#"{"data":{"text":"   "}}"#.into(),
            ),
        ]);
        let service = fixture(&url);
        let samples = vec![0.1_f32; 1_600];

        let payment_err = transcribe_opencode_with(
            &service,
            &samples,
            "opencode",
            "whisper-large-v3-turbo",
            "en",
            &[],
            Duration::from_secs(5),
            &AtomicBool::new(false),
            Instant::now(),
        );
        assert!(payment_err.is_none());

        let empty_answer = transcribe_opencode_with(
            &service,
            &samples,
            "opencode",
            "whisper-large-v3-turbo",
            "en",
            &[],
            Duration::from_secs(5),
            &AtomicBool::new(false),
            Instant::now(),
        );
        assert!(empty_answer.is_none());
        server.join().unwrap();
    }
}
