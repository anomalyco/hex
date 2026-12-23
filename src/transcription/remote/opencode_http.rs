//! HTTP(S) transport for a user-supplied remote OpenCode server.
//!
//! Remote OpenCode URLs are explicit user choices; only http and https are
//! accepted. Loopback hosts bypass the system proxy and refuse anything that
//! resolves off this computer, while other hosts use Hex's normal net client.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const RESPONSE_LIMIT: usize = 16 * 1024 * 1024;
pub(super) const TRANSCRIPTION_PATH: &str = "/api/experimental/generate/transcription";
pub(super) const MAX_ERROR_CHARS: usize = 512;

pub(super) struct HttpResponse {
    pub(super) status: u16,
    pub(super) body: Vec<u8>,
}

/// Normalizes a user-supplied base URL and rejects anything but http/https.
pub(super) fn normalize_base_url(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Err("the OpenCode remote server URL is empty".to_owned());
    }
    if !crate::app_settings::valid_http_base_url(trimmed) {
        return Err(match url::Url::parse(trimmed) {
            Ok(parsed) if !matches!(parsed.scheme(), "http" | "https") => {
                "the OpenCode remote server URL must use http:// or https://".to_owned()
            }
            Ok(parsed) if parsed.query().is_some() || parsed.fragment().is_some() => {
                "the OpenCode remote server URL must not include a query or fragment".to_owned()
            }
            _ => "the OpenCode remote server URL is invalid".to_owned(),
        });
    }
    Ok(trimmed.trim_end_matches('/').to_owned())
}

/// Sends one request to a remote OpenCode endpoint with optional Basic auth.
pub(super) fn request(
    base_url: &str,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    password: &str,
    timeout: Option<Duration>,
    cancelled: &AtomicBool,
) -> Result<HttpResponse, String> {
    if cancelled.load(Ordering::Acquire) {
        return Err("remote transcription was cancelled".to_owned());
    }
    let base = normalize_base_url(base_url)?;
    let auth = authorization(password)?;
    let url = format!("{base}{path}");
    let parsed = url::Url::parse(&url)
        .map_err(|_| "the OpenCode remote server URL is invalid".to_owned())?;
    let loopback = is_loopback(&parsed);
    let configure = move |config: crate::net::Config| {
        config
            .https_only(false)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(timeout)
    };
    let agent = if loopback {
        crate::net::loopback_agent(configure)
    } else {
        crate::net::agent(&url, configure)
    };
    let method = ureq::http::Method::from_bytes(method.as_bytes())
        .map_err(|_| "the OpenCode request method is invalid".to_owned())?;
    let mut builder = ureq::http::Request::builder().method(method).uri(&url);
    if let Some(auth) = auth.as_deref() {
        builder = builder.header("Authorization", auth);
    }
    let response = match body {
        Some(body) => {
            let request = builder
                .header("Content-Type", "application/json")
                .body(body.to_vec())
                .map_err(|_| "the OpenCode request is invalid".to_owned())?;
            agent.run(request)
        }
        None => {
            let request = builder
                .body(())
                .map_err(|_| "the OpenCode request is invalid".to_owned())?;
            agent.run(request)
        }
    }
    .map_err(|error| format!("{error:#}"))?;
    let mut response = response;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(RESPONSE_LIMIT as u64)
        .read_to_vec()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => "OpenCode response is too large".to_owned(),
            error => format!("{error:#}"),
        })?;
    Ok(HttpResponse { status, body })
}

fn authorization(password: &str) -> Result<Option<String>, String> {
    if password.contains(['\r', '\n']) {
        return Err("the OpenCode remote password must not contain line breaks".to_owned());
    }
    if password.is_empty() {
        return Ok(None);
    }
    let mut credentials = String::from("opencode:");
    credentials.push_str(password);
    Ok(Some(format!("Basic {}", base64(credentials.as_bytes()))))
}

fn is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

pub(super) fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = u32::from_be_bytes([
            0,
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ]);
        let ch = |shift: u32| char::from(TABLE[((n >> shift) & 63) as usize]);
        out.extend([
            ch(18),
            ch(12),
            if chunk.len() > 1 { ch(6) } else { '=' },
            if chunk.len() > 2 { ch(0) } else { '=' },
        ]);
    }
    out
}

pub(super) fn clean_version(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && !value.chars().any(char::is_control)).then(|| value.to_owned())
}

pub(super) fn http_error(status: u16, body: &[u8]) -> String {
    http_error_with_version(status, body, None)
}

pub(super) fn http_error_with_version(status: u16, body: &[u8], version: Option<&str>) -> String {
    let fields = error_fields(body);
    let label = fields
        .tag
        .clone()
        .or(fields.nested_type.clone())
        .or(fields.code.clone())
        .or(fields.nested_code.clone());
    let message = fields
        .message
        .clone()
        .or(fields.nested_message.clone())
        .or(fields.detail.clone());
    if label.is_none() && message.is_none() {
        return match status {
            400 => "OpenCode rejected the transcription request (HTTP 400)".to_owned(),
            401 => "OpenCode rejected the password or token (HTTP 401)".to_owned(),
            404 => format!(
                "OpenCode does not support {TRANSCRIPTION_PATH} (HTTP 404{}); update OpenCode or check the server URL.",
                version_suffix(version)
            ),
            422 => "OpenCode cannot transcribe with this model (HTTP 422)".to_owned(),
            502 => "OpenCode transcription provider failed (HTTP 502)".to_owned(),
            503 => "OpenCode is unavailable (HTTP 503)".to_owned(),
            _ => format!("OpenCode transcription failed (HTTP {status})"),
        };
    }
    let mut text = match (&label, &message) {
        (Some(label), Some(message)) => format!("OpenCode {label}: {message}"),
        (Some(label), None) => format!("OpenCode {label}"),
        (None, Some(message)) => format!("OpenCode: {message}"),
        (None, None) => unreachable!("handled above"),
    };
    let mut details = Vec::new();
    if let Some(value) = fields.provider_id.as_deref() {
        details.push(format!("providerID={value}"));
    }
    if let Some(value) = fields.model_id.as_deref() {
        details.push(format!("modelID={value}"));
    }
    if let Some(value) = fields.reference.as_deref() {
        details.push(format!("ref={value}"));
    }
    if let Some(value) = fields.code.as_deref()
        && label.as_deref() != Some(value)
    {
        details.push(format!("code={value}"));
    }
    if let Some(value) = fields.nested_code.as_deref()
        && fields.code.is_none()
        && label.as_deref() != Some(value)
    {
        details.push(format!("code={value}"));
    }
    if let Some(value) = fields.detail.as_deref()
        && message.as_deref() != Some(value)
    {
        details.push(format!("detail={value}"));
    }
    if !details.is_empty() {
        text.push_str(" [");
        text.push_str(&details.join(", "));
        text.push(']');
    }
    text.push_str(&format!(" (HTTP {status})"));
    text
}

fn version_suffix(version: Option<&str>) -> String {
    match version.and_then(clean_version).as_deref() {
        Some(version) => format!(", OpenCode {version}"),
        None => String::new(),
    }
}

#[derive(Default)]
struct ErrorFields {
    tag: Option<String>,
    message: Option<String>,
    code: Option<String>,
    provider_id: Option<String>,
    model_id: Option<String>,
    reference: Option<String>,
    detail: Option<String>,
    nested_type: Option<String>,
    nested_message: Option<String>,
    nested_code: Option<String>,
}

fn error_fields(body: &[u8]) -> ErrorFields {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return ErrorFields::default();
    };
    let clean = |field: &str| clean_field(value.get(field).and_then(Value::as_str));
    let nested = value.get("error");
    let nested_obj = nested.filter(|value| value.is_object());
    let nested_str = |field: &str| {
        nested_obj
            .and_then(|value| value.get(field))
            .and_then(Value::as_str)
    };
    ErrorFields {
        tag: clean("_tag"),
        message: clean("message"),
        code: clean("code"),
        provider_id: clean("providerID"),
        model_id: clean("modelID"),
        reference: clean("ref"),
        detail: clean("detail"),
        nested_type: clean_field(nested_str("type")),
        nested_message: clean_field(nested_str("message"))
            .or_else(|| clean_field(nested.and_then(Value::as_str))),
        nested_code: clean_field(nested_str("code")),
    }
}

fn clean_field(value: Option<&str>) -> Option<String> {
    let value = value?;
    let mut cleaned = String::new();
    let mut count = 0_usize;
    let mut truncated = false;
    for ch in value.chars() {
        let normalized = if ch == '\n' {
            '\n'
        } else if ch.is_control() {
            ' '
        } else {
            ch
        };
        if normalized == ' '
            && (cleaned.is_empty() || cleaned.ends_with(' ') || cleaned.ends_with('\n'))
        {
            continue;
        }
        if count >= MAX_ERROR_CHARS {
            truncated = true;
            break;
        }
        cleaned.push(normalized);
        count += 1;
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = trimmed.to_owned();
    if truncated {
        while out.chars().count() >= MAX_ERROR_CHARS {
            out.pop();
        }
        out.push('…');
    }
    Some(out)
}

pub(super) fn redact_password(text: &str, password: &str) -> String {
    if password.len() >= 4 {
        text.replace(password, "<redacted>")
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_hosts_are_localhost_and_loopback_addresses_only() {
        for url in [
            "http://localhost:4096/",
            "http://127.0.0.1:4096/",
            "http://[::1]:4096/",
        ] {
            assert!(is_loopback(&url::Url::parse(url).unwrap()), "{url}");
        }
        for url in ["https://example.test/", "http://203.0.113.2/"] {
            assert!(!is_loopback(&url::Url::parse(url).unwrap()), "{url}");
        }
    }
}
