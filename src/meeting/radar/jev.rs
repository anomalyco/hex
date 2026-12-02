//! Stage 2 optional Jev semantic check for Labs › Meeting radar, over `crate::net`.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Value, json};

use super::JevCheck;

const JEV_ENDPOINT: &str = "https://opencode.ai/inference/systemone/v1/systemone";
const JEV_MODEL: &str = "jev-1.13";
const JEV_USER_AGENT: &str = concat!("hex/", env!("CARGO_PKG_VERSION"));
const JEV_TIMEOUT: Duration = Duration::from_secs(3);
const JEV_MENTION_THRESHOLD: f64 = 0.78;
const JEV_CHOICE_THRESHOLD: f64 = 0.60;
const KEY_CACHE_TTL: Duration = Duration::from_secs(300);

/// Builds the System One (`jev-1.13`) JSON request body for `check`.
pub(crate) fn jev_request_body(check: &JevCheck) -> Vec<u8> {
    let mut questions = serde_json::Map::new();
    questions.insert(
        "mentioned".into(),
        json!({
            "type": "noul",
            "instructions": {
                "question": "Are the remote call participants in `remote_transcript_excerpt` indirectly addressing, asking for, or discussing any person or topic listed in `watch_terms`?",
                "context": "Transcript text comes from live speech recognition and may contain phonetic mishearings, nicknames, or indirect references to a watched name or topic."
            },
            "criteria": {
                "true": "Remote speakers clearly address, ask a question to, or substantively discuss one of `watch_terms`, including speech-to-text mishearings of a watched name or topic",
                "false": "Ordinary call chatter unrelated to `watch_terms`, generic small talk, or insufficient evidence"
            }
        }),
    );
    if check.terms.len() > 1 {
        let mut criteria = serde_json::Map::new();
        for (index, term) in check.terms.iter().enumerate() {
            criteria.insert(
                format!("t{index}"),
                Value::String(format!("Refers to watched name or topic: {term}")),
            );
        }
        questions.insert(
            "which_term".into(),
            json!({
                "type": "choice",
                "instructions": "Which entry in `watch_terms` is being addressed or discussed in `remote_transcript_excerpt`?",
                "criteria": criteria,
            }),
        );
    }
    serde_json::to_vec(&json!({
        "model": JEV_MODEL,
        "state": {
            "remote_transcript_excerpt": check.excerpt,
            "watch_terms": check.terms,
        },
        "questions": questions,
    }))
    .unwrap_or_default()
}

#[derive(Deserialize)]
struct JevReply {
    answers: Option<HashMap<String, JevAnswer>>,
}

#[derive(Deserialize)]
struct JevAnswer {
    noul: Option<f64>,
    choice: Option<String>,
    #[serde(default)]
    probabilities: HashMap<String, f64>,
}

/// Parses Jev's response and returns the matched watched term when calibrated
/// probabilities clear `JEV_MENTION_THRESHOLD` (and `JEV_CHOICE_THRESHOLD`).
pub(crate) fn parse_jev_match(body: &[u8], terms: &[String]) -> Option<String> {
    if terms.is_empty() {
        return None;
    }
    let reply: JevReply = serde_json::from_slice(body).ok()?;
    let answers = reply.answers?;
    let noul = answers.get("mentioned")?.noul?;
    if !noul.is_finite() || noul < JEV_MENTION_THRESHOLD {
        return None;
    }
    if terms.len() == 1 {
        return Some(terms[0].clone());
    }
    let which = answers.get("which_term")?;
    let key = which.choice.as_deref()?;
    let prob = which.probabilities.get(key).copied().unwrap_or(0.0);
    if !prob.is_finite() || prob < JEV_CHOICE_THRESHOLD {
        return None;
    }
    let index = key.strip_prefix('t')?.parse::<usize>().ok()?;
    terms.get(index).cloned()
}

struct CachedKey {
    checked_at: Instant,
    key: Option<String>,
}

static JEV_KEY_CACHE: LazyLock<Mutex<Option<CachedKey>>> = LazyLock::new(|| Mutex::new(None));

fn resolve_jev_api_key() -> Option<String> {
    if let Ok(key) = std::env::var("OPENCODE_API_KEY")
        && !key.trim().is_empty()
    {
        return Some(key.trim().to_owned());
    }
    let now = Instant::now();
    {
        let guard = JEV_KEY_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(cached) = guard.as_ref()
            && now.saturating_duration_since(cached.checked_at) < KEY_CACHE_TTL
        {
            return cached.key.clone();
        }
    }
    let resolved = read_opencode_auth_file().or_else(read_opencode_sqlite_key);
    *JEV_KEY_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(CachedKey {
        checked_at: now,
        key: resolved.clone(),
    });
    resolved
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn extract_credential_token(credential: &Value) -> Option<String> {
    if let Some(expires) = credential.get("expires").and_then(Value::as_u64)
        && expires <= now_epoch_ms()
    {
        return None;
    }
    credential
        .get("access")
        .or_else(|| credential.get("key"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn opencode_share_dir() -> Option<PathBuf> {
    crate::app_paths::home_dir().map(|home| home.join(".local/share/opencode"))
}

fn read_opencode_auth_file() -> Option<String> {
    let auth_path = opencode_share_dir()?.join("auth.json");
    let raw = fs::read_to_string(auth_path).ok()?;
    let parsed: Value = serde_json::from_str(&raw).ok()?;
    extract_credential_token(parsed.get("opencode")?)
}

#[cfg(target_os = "macos")]
fn read_opencode_sqlite_key() -> Option<String> {
    let db = std::env::var_os("OPENCODE_DB")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            let candidate = opencode_share_dir()?.join("opencode.db");
            candidate.is_file().then_some(candidate)
        })?;
    if !std::path::Path::new("/usr/bin/sqlite3").is_file() {
        return None;
    }
    let output = crate::desktop::background_process::command("/usr/bin/sqlite3")
        .args(["-readonly", "-json"])
        .arg(&db)
        .arg("select value from credential where integration_id='opencode' and active=1 limit 1")
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.trim_ascii().is_empty() {
        return None;
    }
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout).ok()?;
    let raw_val = rows.first()?.get("value")?.as_str()?;
    let credential: Value = serde_json::from_str(raw_val).ok()?;
    extract_credential_token(&credential)
}

#[cfg(not(target_os = "macos"))]
fn read_opencode_sqlite_key() -> Option<String> {
    None
}

pub(super) fn call_jev_gateway(check: &JevCheck) -> Option<String> {
    let key = resolve_jev_api_key()?;
    let body = jev_request_body(check);
    if body.is_empty() {
        return None;
    }
    let agent = crate::net::agent(JEV_ENDPOINT, |config| {
        config
            .timeout_global(Some(JEV_TIMEOUT))
            .http_status_as_error(true)
    });
    let mut response = agent
        .post(JEV_ENDPOINT)
        .header("Authorization", &format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .header("User-Agent", JEV_USER_AGENT)
        .send(&body[..])
        .ok()?;
    let bytes = response.body_mut().read_to_vec().ok()?;
    parse_jev_match(&bytes, &check.terms)
}
