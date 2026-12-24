//! OpenCode Console authentication and its live model catalog.
//!
//! Secrets stay in the independent owner-only session store. This module does
//! not read OpenCode's local credentials or /api/v2/config overlays.

mod auth;
pub(crate) mod balance;
pub(crate) mod catalog;
pub(crate) mod http;
mod session;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use auth::DeviceAuthorization;
pub use balance::ConsoleBalance;
pub use catalog::{RemoteModel, RemoteModelApi, RemoteModelCost};
pub(crate) use http::Response as HttpResponse;
pub(crate) use session::Authorization;
pub use session::{SessionInfo, SessionStore};

use auth::{DeviceCodeResponse, TokenResponse, safe_oauth_error};

pub const CONSOLE_BASE: &str = "https://opencode.ai/console";
pub const INFERENCE_OPENAI_BASE: &str = "https://opencode.ai/inference/openai/v1";
pub const CLIENT_ID: &str = "hex";

const AUTH_TIMEOUT: Duration = Duration::from_secs(30);
const CATALOG_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_SLICE: Duration = Duration::from_millis(100);
const TOKEN_RESPONSE_BYTES: usize = 64 * 1024;
const CATALOG_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

/// The process-wide session owner. UI operations and every dictation worker
/// clone this value, so refresh-token rotation has one single-flight owner.
static SHARED: Mutex<Option<Console>> = Mutex::new(None);

pub fn shared() -> Result<Console, String> {
    let mut slot = SHARED.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(console) = slot.as_ref() {
        return Ok(console.clone());
    }
    let console = Console::new()?;
    *slot = Some(console.clone());
    Ok(console)
}

/// Whether the process-wide Console session is signed in. Checks only the
/// loaded local session and never starts a network refresh; an unavailable
/// session store reads as signed out.
pub(crate) fn is_signed_in() -> bool {
    shared().is_ok_and(|console| console.is_signed_in())
}

#[derive(Clone)]
pub struct Console {
    base: String,
    sessions: Arc<session::Sessions>,
}

impl Console {
    pub fn new() -> Result<Self, String> {
        Self::with_session_store(SessionStore::new()?)
    }

    fn with_session_store(store: SessionStore) -> Result<Self, String> {
        Self::with_base(CONSOLE_BASE, store)
    }

    fn with_base(base: &str, store: SessionStore) -> Result<Self, String> {
        let base = base.trim_end_matches('/');
        Ok(Self {
            base: base.to_owned(),
            sessions: session::Sessions::new(store, base)?,
        })
    }

    pub fn session_info(&self) -> Option<SessionInfo> {
        self.sessions.info()
    }

    /// Whether a saved Console session is currently loaded. Never refreshes.
    pub(crate) fn is_signed_in(&self) -> bool {
        self.session_info().is_some()
    }

    /// Starts a device login without changing the existing saved session.
    /// Open the returned same-origin URL and show its user code, then call
    /// poll_login on a background thread.
    pub fn begin_login(&self) -> Result<DeviceAuthorization, String> {
        let url = format!("{}/auth/device/code", self.base);
        let body = serde_json::to_vec(&serde_json::json!({
            "client_id": CLIENT_ID,
            "supports_org_scope": true,
        }))
        .map_err(|error| format!("could not encode device authorization: {error}"))?;
        let response = http::post_json(&url, &body, &[], AUTH_TIMEOUT, TOKEN_RESPONSE_BYTES)?;
        if response.status != 200 {
            return Err(http_failure("device authorization", response.status));
        }
        let device: DeviceCodeResponse = serde_json::from_slice(&response.body)
            .map_err(|_| "Console sent an invalid device authorization".to_string())?;
        DeviceAuthorization::new(&self.base, device)
    }

    /// Polls until approval, cancellation, or the device code's own expiry.
    /// authorization_pending and slow_down are protocol progress, not request
    /// retries; every other failure is returned to the caller.
    pub fn poll_login(
        &self,
        mut authorization: DeviceAuthorization,
        cancel: &AtomicBool,
    ) -> Result<SessionInfo, String> {
        loop {
            wait_for_poll(authorization.interval(), authorization.expires_at(), cancel)?;
            let url = format!("{}/auth/device/token", self.base);
            let body = serde_json::to_vec(&serde_json::json!({
                "grant_type": auth::DEVICE_GRANT,
                "device_code": authorization.device_code(),
                "client_id": CLIENT_ID,
            }))
            .map_err(|error| format!("could not encode the device token request: {error}"))?;
            let response = http::post_json(&url, &body, &[], AUTH_TIMEOUT, TOKEN_RESPONSE_BYTES)?;
            match response.status {
                200 => {
                    let token = serde_json::from_slice::<TokenResponse>(&response.body)
                        .map_err(|_| "Console sent an invalid token response".to_string())?;
                    return self.install_if_not_cancelled(token.validate()?, cancel);
                }
                400 => match safe_oauth_error(&response.body).as_deref() {
                    Some("authorization_pending") => {}
                    Some("slow_down") => authorization.slow_down(),
                    Some(code) => {
                        return Err(format!("device authorization failed ({code})"));
                    }
                    None => {
                        return Err(http_failure("device authorization", response.status));
                    }
                },
                status => return Err(http_failure("device authorization", status)),
            }
        }
    }

    fn install_if_not_cancelled(
        &self,
        token: auth::TokenResponse,
        cancel: &AtomicBool,
    ) -> Result<SessionInfo, String> {
        if cancel.load(Ordering::Acquire) {
            return Err("device authorization was cancelled".into());
        }
        self.sessions.install(token)
    }

    /// Forces one refresh flight. Network and server failures preserve the
    /// saved login; invalid_grant retires it.
    pub fn refresh(&self) -> Result<SessionInfo, String> {
        self.sessions.refresh()?;
        self.session_info()
            .ok_or_else(|| "OpenCode Console is signed out; sign in again".into())
    }

    /// Clears the local session first, then revokes its refresh-token family
    /// through RFC 7009. A revocation/network error is reported but cannot
    /// restore the local login.
    pub fn logout(&self) -> Result<(), String> {
        let (refresh_token, removed) = self.sessions.take();
        let revoked = refresh_token.map_or(Ok(()), |refresh_token| {
            let url = format!("{}/auth/oauth/revoke", self.base);
            let body = serde_json::to_vec(&serde_json::json!({
                "token": refresh_token,
                "token_type_hint": "refresh_token",
                "client_id": CLIENT_ID,
            }))
            .map_err(|error| format!("could not encode token revocation: {error}"))?;
            let response = http::post_json(&url, &body, &[], AUTH_TIMEOUT, TOKEN_RESPONSE_BYTES)?;
            if response.status == 200 {
                Ok(())
            } else {
                Err(http_failure("token revocation", response.status))
            }
        });
        match (removed, revoked) {
            (Ok(()), result) => result,
            (Err(remove), Ok(())) => Err(remove),
            (Err(remove), Err(revoke)) => Err(format!("{remove}; {revoke}")),
        }
    }

    /// Fetches only /api/v1/models and filters it for this transcription
    /// client.
    pub fn models(&self) -> Result<Vec<RemoteModel>, String> {
        let url = format!("{}/api/v1/models", self.base);
        let response = self.send_authenticated(|authorization| {
            let bearer = format!("Bearer {}", authorization.access_token);
            let mut headers = vec![("Authorization", bearer.as_str())];
            if let Some(org_id) = authorization.org_id.as_deref() {
                headers.push(("x-org-id", org_id));
            }
            http::get(&url, &headers, CATALOG_TIMEOUT, CATALOG_RESPONSE_BYTES)
        })?;
        if response.status != 200 {
            return Err(http_failure("model catalog", response.status));
        }
        let document: serde_json::Value = serde_json::from_slice(&response.body)
            .map_err(|_| "Console sent an invalid model catalog".to_string())?;
        catalog::parse(&document)
    }

    /// Fetches the Console billing drawer balance. Non-admin members may get
    /// `funded` without numeric balances; `fresh` bypasses the replica read.
    pub fn balance(&self, fresh: bool) -> Result<ConsoleBalance, String> {
        let path = if fresh {
            balance::DRAWER_STATUS_FRESH_PATH
        } else {
            balance::DRAWER_STATUS_PATH
        };
        let url = format!("{}{path}", self.base);
        let response = self.send_authenticated(|authorization| {
            let bearer = format!("Bearer {}", authorization.access_token);
            let mut headers = vec![("Authorization", bearer.as_str())];
            if let Some(org_id) = authorization.org_id.as_deref() {
                headers.push(("x-org-id", org_id));
            }
            http::get(
                &url,
                &headers,
                CATALOG_TIMEOUT,
                balance::BALANCE_RESPONSE_BYTES,
            )
        })?;
        if response.status != 200 {
            return Err(http_failure("balance", response.status));
        }
        balance::parse_drawer_status(&response.body)
    }

    /// Runs one protected exchange. Only a 401 causes a refresh and one
    /// replay; transport errors and other statuses never retry. If the replay
    /// is still unauthorized, only that replay's access token is retired.
    pub(crate) fn send_authenticated(
        &self,
        send: impl Fn(&Authorization) -> Result<HttpResponse, String>,
    ) -> Result<HttpResponse, String> {
        let first = self.sessions.authorization()?;
        let response = send(&first)?;
        if response.status != 401 {
            return Ok(response);
        }
        let refreshed = self.sessions.after_unauthorized(&first)?;
        let response = send(&refreshed)?;
        if response.status == 401 {
            self.sessions.invalidate_after_unauthorized(&refreshed);
        }
        Ok(response)
    }
}

fn wait_for_poll(
    interval: Duration,
    expires_at: Instant,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let wake = Instant::now()
        .checked_add(interval)
        .unwrap_or(expires_at)
        .min(expires_at);
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("device authorization was cancelled".into());
        }
        let now = Instant::now();
        if now >= expires_at {
            return Err("device authorization expired; start again".into());
        }
        if now >= wake {
            return Ok(());
        }
        std::thread::sleep(
            wake.min(expires_at)
                .saturating_duration_since(now)
                .min(POLL_SLICE),
        );
    }
}

pub(crate) fn fixture_device_authorization() -> DeviceAuthorization {
    DeviceAuthorization::new(
        CONSOLE_BASE,
        auth::DeviceCodeResponse {
            device_code: "fixture-device-secret".into(),
            user_code: "TEST-CODE".into(),
            verification_uri_complete: "https://opencode.ai/console/device?user_code=TEST-CODE"
                .into(),
            expires_in: 900,
            interval: 5,
        },
    )
    .expect("the fixture device authorization is same-origin")
}

fn http_failure(operation: &str, status: u16) -> String {
    format!("Console {operation} failed with HTTP {status}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_successful_token_response_cannot_install_a_cancelled_login() {
        let root = std::env::temp_dir().join(format!(
            "hex-console-cancel-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = SessionStore::at(root.join("console-session.json"));
        let console = Console::with_session_store(store).unwrap();
        let cancel = AtomicBool::new(true);
        let token = auth::TokenResponse {
            access_token: "fixture-access".into(),
            refresh_token: "fixture-refresh".into(),
            expires_in: 3600,
            org_id: None,
            token_type: Some("Bearer".into()),
        };
        assert!(console.install_if_not_cancelled(token, &cancel).is_err());
        assert!(console.session_info().is_none());
        assert!(!root.join("console-session.json").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn cancelled_device_polling_does_not_sleep_the_whole_interval() {
        let cancel = AtomicBool::new(true);
        let started = Instant::now();
        assert!(
            wait_for_poll(
                Duration::from_secs(60),
                started + Duration::from_secs(60),
                &cancel,
            )
            .is_err()
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
