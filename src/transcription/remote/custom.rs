//! Remote Dictation custom API protocols, mapped onto opencode-ai over Hex's net stack.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use opencode_ai::providers::assemblyai::AssemblyAi;
use opencode_ai::providers::deepgram::Deepgram;
use opencode_ai::providers::elevenlabs::ElevenLabs;
use opencode_ai::providers::google::Google;
use opencode_ai::providers::openai::OpenAi;
use opencode_ai::providers::openai_compatible::OpenAiCompatible;
use opencode_ai::{
    AuthSource, Client, FinishReason, HttpOptions, MediaAsset, MediaPart, Message, Model, Request,
    TextPart, TextResponse, TranscriptionRequest, Transport, UserContentPart,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::sdk_transport::HexTransport;
use super::secrets::CustomSecrets;

const CANCELLED: &str = "remote transcription was cancelled";
const MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CustomProtocol {
    #[default]
    OpenaiChat,
    OpenaiResponses,
    GoogleGemini,
    OpenaiTranscriptions,
    GoogleTranscriptions,
    Deepgram,
    Elevenlabs,
    Assemblyai,
}

impl CustomProtocol {
    pub const ALL: [Self; 8] = [
        Self::OpenaiChat,
        Self::OpenaiResponses,
        Self::GoogleGemini,
        Self::OpenaiTranscriptions,
        Self::GoogleTranscriptions,
        Self::Deepgram,
        Self::Elevenlabs,
        Self::Assemblyai,
    ];
    pub fn is_chat(self) -> bool {
        matches!(
            self,
            Self::OpenaiChat | Self::OpenaiResponses | Self::GoogleGemini
        )
    }
    pub fn api(self) -> crate::console::RemoteModelApi {
        if self.is_chat() {
            crate::console::RemoteModelApi::Chat
        } else {
            crate::console::RemoteModelApi::Transcription
        }
    }
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenaiChat | Self::OpenaiResponses | Self::OpenaiTranscriptions => {
                "https://api.openai.com/v1"
            }
            Self::GoogleGemini | Self::GoogleTranscriptions => {
                "https://generativelanguage.googleapis.com/v1beta"
            }
            Self::Deepgram => "https://api.deepgram.com",
            Self::Elevenlabs => "https://api.elevenlabs.io",
            Self::Assemblyai => "https://api.assemblyai.com",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenaiChat => "OpenAI Chat Completions",
            Self::OpenaiResponses => "OpenAI Responses",
            Self::GoogleGemini => "Google Gemini",
            Self::OpenaiTranscriptions => "OpenAI Transcriptions",
            Self::GoogleTranscriptions => "Google Transcriptions",
            Self::Deepgram => "Deepgram",
            Self::Elevenlabs => "ElevenLabs",
            Self::Assemblyai => "AssemblyAI",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenaiChat => "openai-chat",
            Self::OpenaiResponses => "openai-responses",
            Self::GoogleGemini => "google-gemini",
            Self::OpenaiTranscriptions => "openai-transcriptions",
            Self::GoogleTranscriptions => "google-transcriptions",
            Self::Deepgram => "deepgram",
            Self::Elevenlabs => "elevenlabs",
            Self::Assemblyai => "assemblyai",
        }
    }
}

/// Parse the optional JSON object merged into the final provider body.
pub fn parse_extra_json_object(raw: &str) -> Result<Map<String, Value>, String> {
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    let value: Value =
        serde_json::from_str(raw).map_err(|_| "extra body is not valid JSON".to_string())?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err("extra body must be a JSON object".into()),
    }
}

/// Parse the optional custom headers object (no blank names or line breaks).
pub fn parse_headers_json(raw: &str) -> Result<BTreeMap<String, String>, String> {
    if raw.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let value: Value =
        serde_json::from_str(raw).map_err(|_| "custom headers are not valid JSON".to_string())?;
    let object = match value {
        Value::Object(map) => map,
        _ => return Err("custom headers must be a JSON object".into()),
    };
    let mut headers = BTreeMap::new();
    for (name, value) in object {
        let Value::String(value) = value else {
            return Err("custom header values must be strings".into());
        };
        validate_header(&name, &value)?;
        headers.insert(name, value);
    }
    Ok(headers)
}

fn validate_header(name: &str, value: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("custom header names must not be empty".into());
    }
    if name.bytes().any(|byte| matches!(byte, b'\r' | b'\n'))
        || value.bytes().any(|byte| matches!(byte, b'\r' | b'\n'))
    {
        return Err("custom headers must not contain line breaks".into());
    }
    Ok(())
}

/// One custom API request. No Debug implementation: audio, image and context
/// contents must not accidentally enter logs.
pub struct CustomCall {
    pub protocol: CustomProtocol,
    pub base_url: String,
    pub model_id: String,
    pub variant: Option<String>,
    pub extra_body: String,
    pub wav: Vec<u8>,
    pub image_mime: Option<String>,
    pub image_bytes: Vec<u8>,
    pub hotwords_context: Option<String>,
    pub asr_prompt: Option<String>,
    pub system_prompt: &'static str,
    pub instruction: &'static str,
}

pub(crate) fn transcribe(
    call: CustomCall,
    secrets: &CustomSecrets,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let base_url = call.base_url.trim().trim_end_matches('/').to_owned();
    if base_url.is_empty() {
        return Err("custom API base URL is empty".into());
    }
    if !crate::app_settings::valid_http_base_url(&base_url) {
        return Err(
            "custom API base URL must use http:// or https:// without a query or fragment".into(),
        );
    }
    if call.model_id.trim().is_empty() {
        return Err("custom API model is empty".into());
    }
    for (name, value) in &secrets.headers {
        validate_header(name, value)?;
    }
    let extra = parse_extra_json_object(&call.extra_body)?;
    if call.protocol == CustomProtocol::Deepgram && !extra.is_empty() {
        return Err("Deepgram sends audio directly and does not accept a JSON body".into());
    }
    if call.protocol == CustomProtocol::OpenaiTranscriptions && call.wav.len() > MAX_UPLOAD_BYTES {
        return Err("the recording is too large to upload (limit 25 MiB)".into());
    }
    if call.protocol.is_chat() {
        let _ = image_mime(&call)?;
    }
    let runtime = runtime()?;
    let task_cancel = Arc::clone(&cancel);
    let result = runtime.block_on(async move {
        let cancel = task_cancel;
        let transport: Arc<dyn Transport> = Arc::new(HexTransport::new(Arc::clone(&cancel)));
        let client = Client::builder()
            .transport(transport)
            .build()
            .map_err(|error| failed(&error, secrets, &cancel))?;
        match call.protocol {
            CustomProtocol::OpenaiChat => {
                let provider = openai_compatible(&base_url, secrets);
                let model = provider.chat(call.model_id.as_str());
                let http = openai_chat_http(&call, secrets, &extra)?;
                let request = with_variant(
                    Request::prompt(model, call.instruction).http(http),
                    call.variant.as_deref(),
                );
                generate_text(&client, request, secrets, &cancel).await
            }
            CustomProtocol::OpenaiResponses => {
                let model = openai(&base_url, secrets).responses(call.model_id.as_str());
                let request = chat_request(model, &call, secrets, &extra)?;
                generate_text(&client, request, secrets, &cancel).await
            }
            CustomProtocol::GoogleGemini => {
                let model = google(&base_url, secrets).gemini(call.model_id.as_str());
                let request = chat_request(model, &call, secrets, &extra)?;
                generate_text(&client, request, secrets, &cancel).await
            }
            CustomProtocol::OpenaiTranscriptions => {
                let model = openai(&base_url, secrets).transcription(call.model_id.as_str());
                let request = audio_request(model, &call, secrets, &extra, true);
                transcribe_request(&client, request, secrets, &cancel).await
            }
            CustomProtocol::GoogleTranscriptions => {
                let model = google(&base_url, secrets).transcription(call.model_id.as_str());
                let request = audio_request(model, &call, secrets, &extra, false);
                transcribe_request(&client, request, secrets, &cancel).await
            }
            CustomProtocol::Deepgram => {
                let model = deepgram(&base_url, secrets).transcription(call.model_id.as_str());
                let request = audio_request(model, &call, secrets, &extra, false);
                transcribe_request(&client, request, secrets, &cancel).await
            }
            CustomProtocol::Elevenlabs => {
                let model = elevenlabs(&base_url, secrets).transcription(call.model_id.as_str());
                let request = audio_request(model, &call, secrets, &extra, false);
                transcribe_request(&client, request, secrets, &cancel).await
            }
            CustomProtocol::Assemblyai => {
                let model = assemblyai(&base_url, secrets).transcription(call.model_id.as_str());
                let mut body_extra = extra.clone();
                if let Some(prompt) = asr_prompt(&call)
                    && !body_extra.contains_key("keyterms_prompt")
                {
                    let terms: Vec<&str> = prompt
                        .split(", ")
                        .map(str::trim)
                        .filter(|term| !term.is_empty())
                        .collect();
                    if !terms.is_empty() {
                        body_extra.insert("keyterms_prompt".to_owned(), json!(terms));
                    }
                }
                let request = audio_request(model, &call, secrets, &body_extra, false);
                transcribe_request(&client, request, secrets, &cancel).await
            }
        }
    });
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    result
}
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    if let Some(runtime) = RUNTIME.get() {
        return Ok(runtime);
    }
    let built = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|error| format!("could not start the custom API runtime: {error}"))?;
    let _ = RUNTIME.set(built);
    RUNTIME
        .get()
        .ok_or_else(|| "could not start the custom API runtime".to_string())
}
async fn generate_text(
    client: &Client,
    request: Request,
    secrets: &CustomSecrets,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let response = client
        .generate(request)
        .await
        .map_err(|error| failed(&error, secrets, cancel))?;
    chat_text(response)
}
async fn transcribe_request(
    client: &Client,
    request: TranscriptionRequest,
    secrets: &CustomSecrets,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let response = client
        .transcription()
        .generate(request)
        .await
        .map_err(|error| failed(&error, secrets, cancel))?;
    Ok(response.text.trim().to_owned())
}
fn key(secrets: &CustomSecrets) -> Option<&str> {
    Some(secrets.api_key.as_str()).filter(|key| !key.is_empty())
}
fn bearer(secrets: &CustomSecrets) -> AuthSource {
    key(secrets).map_or(AuthSource::None, AuthSource::bearer)
}
fn key_header(name: &str, secrets: &CustomSecrets) -> AuthSource {
    key(secrets).map_or(AuthSource::None, |key| AuthSource::header(name, key))
}
fn token_header(secrets: &CustomSecrets) -> AuthSource {
    key(secrets).map_or(AuthSource::None, |key| {
        AuthSource::header("authorization", format!("Token {key}"))
    })
}
fn openai_compatible(base_url: &str, secrets: &CustomSecrets) -> OpenAiCompatible {
    OpenAiCompatible::new(base_url).auth(bearer(secrets))
}
fn openai(base_url: &str, secrets: &CustomSecrets) -> OpenAi {
    OpenAi::from_env().base_url(base_url).auth(bearer(secrets))
}
fn google(base_url: &str, secrets: &CustomSecrets) -> Google {
    let p = Google::from_env().base_url(base_url);
    p.auth(key_header("x-goog-api-key", secrets))
}
fn deepgram(base_url: &str, secrets: &CustomSecrets) -> Deepgram {
    let p = Deepgram::from_env().base_url(base_url);
    p.auth(token_header(secrets))
}
fn elevenlabs(base_url: &str, secrets: &CustomSecrets) -> ElevenLabs {
    let p = ElevenLabs::from_env().base_url(base_url);
    p.auth(key_header("xi-api-key", secrets))
}
fn assemblyai(base_url: &str, secrets: &CustomSecrets) -> AssemblyAi {
    let p = AssemblyAi::from_env().base_url(base_url);
    p.auth(key_header("authorization", secrets))
}
fn chat_text(response: TextResponse) -> Result<String, String> {
    if matches!(response.finish.reason, FinishReason::ContentFilter) {
        return Err("remote transcription was blocked by the provider content filter".into());
    }
    Ok(response.message.text().trim().to_owned())
}
fn with_variant(request: Request, variant: Option<&str>) -> Request {
    match variant.and_then(super::clean_variant) {
        Some(effort) => request.reasoning_effort(effort.to_owned()),
        None => request,
    }
}
fn asr_prompt(call: &CustomCall) -> Option<&str> {
    call.asr_prompt.as_deref().filter(|p| !p.trim().is_empty())
}
fn image_mime(call: &CustomCall) -> Result<Option<&str>, String> {
    let Some(mime) = call.image_mime.as_deref().filter(|mime| !mime.is_empty()) else {
        return Ok(None);
    };
    if !mime.starts_with("image/") || mime.bytes().any(|byte| matches!(byte, b'\r' | b'\n')) {
        return Err("remote image MIME type is invalid".into());
    }
    if call.image_bytes.is_empty() {
        return Ok(None);
    }
    Ok(Some(mime))
}
fn request_http(secrets: &CustomSecrets, extra: &Map<String, Value>) -> HttpOptions {
    let mut http = HttpOptions::default();
    http.headers = secrets.headers.clone();
    if extra.is_empty() {
        http
    } else {
        http.body(Value::Object(extra.clone()))
    }
}
fn openai_chat_http(
    call: &CustomCall,
    secrets: &CustomSecrets,
    extra: &Map<String, Value>,
) -> Result<HttpOptions, String> {
    let mut overlay = Map::new();
    overlay.insert(
        "messages".to_owned(),
        Value::Array(openai_chat_messages(call)?),
    );
    let mut http = HttpOptions::default();
    http.headers = secrets.headers.clone();
    let http = http.body(Value::Object(overlay));
    if extra.is_empty() {
        Ok(http)
    } else {
        Ok(http.body(Value::Object(extra.clone())))
    }
}
fn chat_request(
    model: Model,
    call: &CustomCall,
    secrets: &CustomSecrets,
    extra: &Map<String, Value>,
) -> Result<Request, String> {
    let request = Request::messages(model, [Message::user_parts(chat_parts(call)?)])
        .system(call.system_prompt.trim())
        .http(request_http(secrets, extra));
    Ok(with_variant(request, call.variant.as_deref()))
}
fn audio_asset(call: &CustomCall) -> MediaAsset {
    MediaAsset::from_bytes(call.wav.clone(), "audio/wav")
}
fn audio_request(
    model: Model,
    call: &CustomCall,
    secrets: &CustomSecrets,
    extra: &Map<String, Value>,
    allow_prompt: bool,
) -> TranscriptionRequest {
    let mut request =
        TranscriptionRequest::new(model, audio_asset(call)).http(request_http(secrets, extra));
    if allow_prompt && let Some(prompt) = asr_prompt(call) {
        request = request.prompt(prompt);
    }
    request
}
fn instruction_text(instruction: &str) -> String {
    format!("<system-reminder>\n{instruction}\n</system-reminder>")
}
fn push_context(parts: &mut Vec<UserContentPart>, text: Option<&str>) {
    if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
        parts.push(UserContentPart::Text(TextPart::new(text)));
    }
}
fn chat_parts(call: &CustomCall) -> Result<Vec<UserContentPart>, String> {
    let mut parts = Vec::new();
    push_context(&mut parts, call.hotwords_context.as_deref());
    if let Some(mime) = image_mime(call)? {
        parts.push(UserContentPart::Media(MediaPart::new(
            MediaAsset::from_bytes(call.image_bytes.clone(), mime),
        )));
    }
    parts.push(UserContentPart::Text(TextPart::new("<audio-starts>")));
    parts.push(UserContentPart::Media(MediaPart::new(audio_asset(call))));
    parts.push(UserContentPart::Text(TextPart::new("<audio-ends>")));
    parts.push(UserContentPart::Text(TextPart::new(instruction_text(
        call.instruction,
    ))));
    Ok(parts)
}
fn openai_chat_messages(call: &CustomCall) -> Result<Vec<Value>, String> {
    let mut content = Vec::new();
    if let Some(text) = call
        .hotwords_context
        .as_deref()
        .filter(|t| !t.trim().is_empty())
    {
        content.push(json!({"type": "text", "text": text}));
    }
    if let Some(mime) = image_mime(call)? {
        content.push(json!({
            "type": "image_url",
            "image_url": {"url": format!("data:{mime};base64,{}", super::base64(&call.image_bytes))}
        }));
    }
    content.push(json!({"type": "text", "text": "<audio-starts>"}));
    content.push(json!({
        "type": "input_audio",
        "input_audio": {"data": super::base64(&call.wav), "format": "wav"}
    }));
    content.push(json!({"type": "text", "text": "<audio-ends>"}));
    content.push(json!({"type": "text", "text": instruction_text(call.instruction)}));
    Ok(vec![
        json!({"role": "system", "content": call.system_prompt.trim()}),
        json!({"role": "user", "content": content}),
    ])
}
fn failed(error: &opencode_ai::AiError, secrets: &CustomSecrets, cancel: &AtomicBool) -> String {
    if cancel.load(Ordering::Acquire) || error.message() == CANCELLED {
        return CANCELLED.into();
    }
    // Redact before truncating so a secret straddling the cap cannot leak in part.
    let detail = redacted(error.message().to_owned(), secrets);
    let detail = super::opencode_http::clean_field(Some(&detail));
    match (error.status(), detail) {
        (Some(status), Some(detail)) => {
            format!("custom API request failed with HTTP {status}: {detail}")
        }
        (Some(status), None) => format!("custom API request failed with HTTP {status}"),
        (None, Some(detail)) => format!("custom API request failed: {detail}"),
        (None, None) => "custom API request failed".into(),
    }
}
fn is_sensitive_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["auth", "key", "token", "secret", "cookie"]
        .iter()
        .any(|word| name.contains(word))
}

fn redacted(mut text: String, secrets: &CustomSecrets) -> String {
    if secrets.api_key.len() >= 4 {
        text = text.replace(&secrets.api_key, "<redacted>");
    }
    for (name, value) in &secrets.headers {
        if !value.is_empty() && (is_sensitive_header(name) || value.len() >= 8) {
            text = text.replace(value, "<redacted>");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::mpsc::{self, Receiver};
    use std::thread::JoinHandle;

    struct Captured {
        request_line: String,
        headers: BTreeMap<String, String>,
        body: Vec<u8>,
    }

    fn test_secrets(api_key: &str, headers: BTreeMap<String, String>) -> CustomSecrets {
        let mut secrets = CustomSecrets::default();
        secrets.api_key = api_key.to_owned();
        secrets.headers = headers;
        secrets
    }

    fn serve(content_type: &str, body: &[u8]) -> (String, Receiver<Captured>, JoinHandle<()>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let content_type = content_type.to_owned();
        let body = body.to_vec();
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buf = [0_u8; 4096];
            let header_end = loop {
                let n = stream.read(&mut buf).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buf[..n]);
                if let Some(pos) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
            };
            let header_text = String::from_utf8_lossy(&bytes[..header_end]).into_owned();
            let mut lines = header_text.split("\r\n");
            let request_line = lines.next().unwrap_or_default().to_owned();
            let mut headers = BTreeMap::new();
            let mut length = 0_usize;
            for line in lines {
                if let Some((name, value)) = line.split_once(':') {
                    let name = name.trim().to_ascii_lowercase();
                    let value = value.trim().to_owned();
                    if name == "content-length" {
                        length = value.parse().unwrap_or(0);
                    }
                    headers.insert(name, value);
                }
            }
            while bytes.len() < header_end + 4 + length {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&buf[..n]);
            }
            let start = header_end + 4;
            let end = (start + length).min(bytes.len());
            let _ = tx.send(Captured {
                request_line,
                headers,
                body: bytes[start..end].to_vec(),
            });
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
            let _ = stream.flush();
        });
        (format!("http://127.0.0.1:{port}/v1"), rx, handle)
    }

    fn base_call(protocol: CustomProtocol, base_url: String) -> CustomCall {
        CustomCall {
            protocol,
            base_url,
            model_id: "gpt-test".into(),
            variant: None,
            extra_body: String::new(),
            wav: b"RIFF1234WAVEfmt ".to_vec(),
            image_mime: None,
            image_bytes: Vec::new(),
            hotwords_context: None,
            asr_prompt: None,
            system_prompt: "System prompt.",
            instruction: "Transcribe the audio.",
        }
    }

    fn chat_sse() -> Vec<u8> {
        concat!(
            r#"data: {"choices":[{"delta":{"content":" hello "},"finish_reason":null}]}"#,
            "\n\n",
            r#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
            "\n\n",
            "data: [DONE]\n\n",
        )
        .as_bytes()
        .to_vec()
    }

    #[test]
    fn openai_chat_mock_carries_audio_image_headers_extra_and_variant() {
        let (base, rx, server) = serve("text/event-stream", &chat_sse());
        let mut call = base_call(CustomProtocol::OpenaiChat, base);
        let wav_b64 = super::super::base64(&call.wav);
        call.variant = Some("high".into());
        call.extra_body = r#"{"temperature":0.2,"custom_option":{"trace":"abc"}}"#.into();
        call.image_mime = Some("image/jpeg".into());
        call.image_bytes = vec![1, 2, 3];
        call.hotwords_context = Some("<TRANSCRIPTION_CONTEXT>terms</TRANSCRIPTION_CONTEXT>".into());
        let secrets = test_secrets(
            "custom-secret",
            BTreeMap::from([("x-custom".into(), "custom-value".into())]),
        );
        let text = transcribe(call, &secrets, Arc::new(AtomicBool::new(false))).unwrap();
        assert_eq!(text, "hello");
        let captured = rx.recv().unwrap();
        server.join().unwrap();
        assert!(
            captured
                .request_line
                .starts_with("POST /v1/chat/completions HTTP/1.1")
        );
        assert_eq!(
            captured.headers.get("authorization").map(String::as_str),
            Some("Bearer custom-secret")
        );
        assert_eq!(
            captured.headers.get("x-custom").map(String::as_str),
            Some("custom-value")
        );
        let body: Value = serde_json::from_slice(&captured.body).unwrap();
        assert_eq!(body["model"], "gpt-test");
        assert_eq!(body["reasoning_effort"], "high");
        assert_eq!(body["temperature"], json!(0.2));
        assert_eq!(body["custom_option"]["trace"], "abc");
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], "System prompt.");
        let content = body["messages"][1]["content"].as_array().unwrap();
        let audio = content
            .iter()
            .find(|part| part["type"] == "input_audio")
            .unwrap();
        assert_eq!(audio["input_audio"]["format"], "wav");
        assert_eq!(audio["input_audio"]["data"], wav_b64.as_str());
        let image = content
            .iter()
            .find(|part| part["type"] == "image_url")
            .unwrap();
        assert!(
            image["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,")
        );
        let texts: Vec<&str> = content
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect();
        assert!(texts.iter().any(|text| text.contains("terms")));
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Transcribe the audio."))
        );
    }

    #[test]
    fn openai_chat_skips_default_variant_and_auth_without_key() {
        let (base, rx, server) = serve("text/event-stream", &chat_sse());
        let mut call = base_call(CustomProtocol::OpenaiChat, base);
        call.variant = Some(" DEFAULT ".into());
        let text = transcribe(
            call,
            &CustomSecrets::default(),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(text, "hello");
        let captured = rx.recv().unwrap();
        server.join().unwrap();
        assert_eq!(captured.headers.get("authorization"), None);
        let body: Value = serde_json::from_slice(&captured.body).unwrap();
        assert!(body.get("reasoning_effort").is_none());
    }

    #[test]
    fn openai_transcriptions_mock_is_multipart_with_prompt_and_extra() {
        let (base, rx, server) = serve("application/json", br#"{"text":" transcribed "}"#);
        let mut call = base_call(CustomProtocol::OpenaiTranscriptions, base);
        call.model_id = "gpt-4o-transcribe".into();
        call.asr_prompt = Some("hint words".into());
        call.extra_body = r#"{"custom_field":"custom-value"}"#.into();
        let secrets = test_secrets("transcribe-secret", BTreeMap::new());
        let text = transcribe(call, &secrets, Arc::new(AtomicBool::new(false))).unwrap();
        assert_eq!(text, "transcribed");
        let captured = rx.recv().unwrap();
        server.join().unwrap();
        assert!(
            captured
                .request_line
                .starts_with("POST /v1/audio/transcriptions HTTP/1.1")
        );
        assert_eq!(
            captured.headers.get("authorization").map(String::as_str),
            Some("Bearer transcribe-secret")
        );
        assert!(
            captured
                .headers
                .get("content-type")
                .unwrap()
                .starts_with("multipart/form-data; boundary=")
        );
        let body = String::from_utf8_lossy(&captured.body);
        assert!(body.contains(r#"name="model""#));
        assert!(body.contains("gpt-4o-transcribe"));
        assert!(body.contains(r#"name="prompt""#));
        assert!(body.contains("hint words"));
        assert!(body.contains(r#"filename="audio.wav""#));
        assert!(body.contains("Content-Type: audio/wav"));
        assert!(body.contains("custom_field"));
        assert!(body.contains("custom-value"));
    }

    #[test]
    fn extra_body_and_headers_json_validate_objects_and_line_breaks() {
        assert!(parse_extra_json_object("  ").unwrap().is_empty());
        let map = parse_extra_json_object(r#"{"a":1,"b":{"c":true}}"#).unwrap();
        assert_eq!(map["a"], 1);
        assert!(parse_extra_json_object("[]").is_err());
        assert!(parse_extra_json_object("null").is_err());
        assert!(parse_extra_json_object("{bad").is_err());
        assert!(parse_headers_json(" ").unwrap().is_empty());
        let headers = parse_headers_json(r#"{"X-Custom":"value","x-other":"one"}"#).unwrap();
        assert_eq!(headers.get("X-Custom").map(String::as_str), Some("value"));
        assert!(parse_headers_json("[]").is_err());
        assert!(parse_headers_json(r#"{"x":1}"#).is_err());
        assert!(parse_headers_json(r#"{"":"value"}"#).is_err());
        assert!(parse_headers_json(r#"{"x":"a\rb"}"#).is_err());
        assert!(parse_headers_json(r#"{"a\nb":"value"}"#).is_err());
    }

    #[test]
    fn redacted_keeps_short_non_sensitive_values_and_hides_secrets() {
        let secrets = test_secrets(
            "sk-e2e-dummy-secret-999",
            BTreeMap::from([
                ("X-Flag".into(), "1".into()),
                ("X-Api-Key".into(), "short-key".into()),
                ("Authorization".into(), "Bearer auth-secret".into()),
                ("X-Custom".into(), "long-custom-value".into()),
                ("X-Cookie".into(), "tiny".into()),
            ]),
        );
        assert_eq!(
            redacted("custom API request failed with HTTP 401".into(), &secrets),
            "custom API request failed with HTTP 401"
        );
        assert_eq!(
            redacted("key sk-e2e-dummy-secret-999 rejected".into(), &secrets),
            "key <redacted> rejected"
        );
        assert_eq!(
            redacted("value short-key failed".into(), &secrets),
            "value <redacted> failed"
        );
        assert_eq!(
            redacted("Bearer auth-secret".into(), &secrets),
            "<redacted>"
        );
        assert_eq!(redacted("long-custom-value".into(), &secrets), "<redacted>");
        assert_eq!(
            redacted("cookie tiny".into(), &secrets),
            "cookie <redacted>"
        );
        assert_eq!(
            redacted(
                "api-key sk-e2e-dummy-secret-999".into(),
                &CustomSecrets::default()
            ),
            "api-key sk-e2e-dummy-secret-999"
        );
        let short_key = test_secrets("abc", BTreeMap::new());
        assert_eq!(
            redacted("value abc stays".into(), &short_key),
            "value abc stays"
        );
    }

    fn gemini_sse() -> Vec<u8> {
        concat!(
            r#"data: {"candidates":[{"content":{"role":"model","parts":[{"text":" hello gemini "}]},"finishReason":"STOP"}]}"#,
            "\n\n",
        )
        .as_bytes()
        .to_vec()
    }

    #[test]
    fn google_gemini_mock_carries_audio_image_and_thinking_level() {
        let (base, rx, server) = serve("text/event-stream", &gemini_sse());
        let mut call = base_call(CustomProtocol::GoogleGemini, base);
        call.model_id = "gemini-test".into();
        call.variant = Some("minimal".into());
        call.image_mime = Some("image/jpeg".into());
        call.image_bytes = vec![4, 5, 6];
        let wav_b64 = super::super::base64(&call.wav);
        let image_b64 = super::super::base64(&call.image_bytes);
        let secrets = test_secrets("gemini-secret", BTreeMap::new());
        let text = transcribe(call, &secrets, Arc::new(AtomicBool::new(false))).unwrap();
        assert_eq!(text, "hello gemini");
        let captured = rx.recv().unwrap();
        server.join().unwrap();
        assert!(
            captured
                .request_line
                .starts_with("POST /v1/models/gemini-test:streamGenerateContent?alt=sse HTTP/1.1"),
            "{}",
            captured.request_line
        );
        assert_eq!(
            captured.headers.get("x-goog-api-key").map(String::as_str),
            Some("gemini-secret")
        );
        let body: Value = serde_json::from_slice(&captured.body).unwrap();
        assert_eq!(
            body["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "minimal"
        );
        let wire = String::from_utf8(captured.body).unwrap();
        assert!(wire.contains("\"inlineData\""), "{wire}");
        assert!(wire.contains("audio/wav"), "{wire}");
        assert!(wire.contains(&wav_b64), "audio WAV base64 missing");
        assert!(wire.contains("image/jpeg"), "{wire}");
        assert!(wire.contains(&image_b64), "image base64 missing");
        assert!(wire.contains("Transcribe the audio."), "{wire}");
    }
}
