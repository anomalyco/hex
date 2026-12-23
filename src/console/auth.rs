//! OAuth device-authorization data and response classification.

use std::time::{Duration, Instant};

use serde::Deserialize;

pub(crate) const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

#[derive(Clone)]
pub struct DeviceAuthorization {
    pub user_code: String,
    pub verification_url: String,
    device_code: String,
    interval: Duration,
    expires_at: Instant,
}

impl DeviceAuthorization {
    pub(crate) fn new(base: &str, response: DeviceCodeResponse) -> Result<Self, String> {
        if response.device_code.is_empty() || response.user_code.is_empty() {
            return Err("Console sent an incomplete device authorization".into());
        }
        if response.expires_in == 0 {
            return Err("Console sent a device authorization with no lifetime".into());
        }
        let lifetime = Duration::from_secs(response.expires_in);
        let expires_at = Instant::now()
            .checked_add(lifetime)
            .ok_or_else(|| "Console sent an invalid device authorization lifetime".to_string())?;
        let verification_url = verification_url(base, &response.verification_uri_complete)?;
        Ok(Self {
            user_code: response.user_code,
            verification_url,
            device_code: response.device_code,
            interval: Duration::from_secs(response.interval.max(1)),
            expires_at,
        })
    }

    pub(crate) fn device_code(&self) -> &str {
        &self.device_code
    }

    pub(crate) fn interval(&self) -> Duration {
        self.interval
    }

    pub(crate) fn slow_down(&mut self) {
        self.interval = self.interval.saturating_add(Duration::from_secs(5));
    }

    pub(crate) fn expires_at(&self) -> Instant {
        self.expires_at
    }
}

#[derive(Deserialize)]
pub(crate) struct DeviceCodeResponse {
    pub(crate) device_code: String,
    pub(crate) user_code: String,
    pub(crate) verification_uri_complete: String,
    pub(crate) expires_in: u64,
    pub(crate) interval: u64,
}

#[derive(Deserialize)]
pub(crate) struct TokenResponse {
    pub(crate) access_token: String,
    pub(crate) refresh_token: String,
    pub(crate) expires_in: u64,
    #[serde(default)]
    pub(crate) org_id: Option<String>,
    #[serde(default)]
    pub(crate) token_type: Option<String>,
}

impl TokenResponse {
    pub(crate) fn validate(self) -> Result<Self, String> {
        if self.access_token.is_empty()
            || self.refresh_token.is_empty()
            || self.expires_in == 0
            || self.token_type.as_deref() != Some("Bearer")
        {
            return Err("Console sent an invalid token response".into());
        }
        Ok(self)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum RefreshError {
    /// Only this OAuth answer proves the saved login is no longer usable.
    InvalidGrant,
    /// Transport, HTTP, and decoding failures leave the saved login alone.
    Transient(String),
}

pub(crate) fn classify_refresh_response(
    status: u16,
    body: &[u8],
) -> Result<TokenResponse, RefreshError> {
    if status == 200 {
        return serde_json::from_slice::<TokenResponse>(body)
            .ok()
            .and_then(|token| token.validate().ok())
            .ok_or_else(|| {
                RefreshError::Transient("Console sent an invalid token response".into())
            });
    }
    if status == 400 && oauth_error(body).as_deref() == Some("invalid_grant") {
        return Err(RefreshError::InvalidGrant);
    }
    Err(RefreshError::Transient(format!(
        "Console token refresh failed with HTTP {status}"
    )))
}

pub(crate) fn oauth_error(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()?
        .get("error")?
        .as_str()
        .map(str::to_owned)
}

/// Only RFC error identifiers are suitable for a person-facing error. A
/// server-controlled string is never copied wholesale into logs or UI.
pub(crate) fn safe_oauth_error(body: &[u8]) -> Option<String> {
    oauth_error(body).filter(|code| {
        !code.is_empty()
            && code.len() <= 64
            && code
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    })
}

fn verification_url(base: &str, candidate: &str) -> Result<String, String> {
    let base = url::Url::parse(base).map_err(|_| "Console's base URL is invalid".to_string())?;
    let url = base
        .join(candidate)
        .map_err(|_| "Console sent an invalid device verification URL".to_string())?;
    if url.origin() != base.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || (base.scheme() == "https" && url.scheme() != "https")
    {
        return Err("Console sent a device verification URL on another origin".into());
    }
    Ok(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> DeviceCodeResponse {
        DeviceCodeResponse {
            device_code: "device-secret".into(),
            user_code: "USER-CODE".into(),
            verification_uri_complete: "https://opencode.ai/console/device?user_code=USER-CODE"
                .into(),
            expires_in: 900,
            interval: 5,
        }
    }

    #[test]
    fn device_verification_must_stay_on_the_console_origin() {
        let authorization = DeviceAuthorization::new("https://opencode.ai/console", device())
            .expect("same-origin verification");
        assert_eq!(authorization.interval(), Duration::from_secs(5));

        let mut cross_origin = device();
        cross_origin.verification_uri_complete = "https://opencode.ai.evil.example/device".into();
        assert!(DeviceAuthorization::new("https://opencode.ai/console", cross_origin).is_err());

        let mut downgrade = device();
        downgrade.verification_uri_complete = "http://opencode.ai/console/device".into();
        assert!(DeviceAuthorization::new("https://opencode.ai/console", downgrade).is_err());
    }

    #[test]
    fn refresh_only_invalid_grant_is_terminal() {
        let invalid = br#"{"error":"invalid_grant","error_description":"revoked"}"#;
        assert!(matches!(
            classify_refresh_response(400, invalid),
            Err(RefreshError::InvalidGrant)
        ));
        for (status, body) in [
            (400, br#"{"error":"temporarily_unavailable"}"#.as_slice()),
            (401, br#"{"_tag":"Unauthorized"}"#.as_slice()),
            (503, b"unavailable".as_slice()),
            (200, b"not json".as_slice()),
        ] {
            assert!(matches!(
                classify_refresh_response(status, body),
                Err(RefreshError::Transient(_))
            ));
        }
    }

    #[test]
    fn a_refresh_success_requires_a_complete_rotated_pair() {
        let body = br#"{
            "access_token":"new-access",
            "refresh_token":"new-refresh",
            "token_type":"Bearer",
            "expires_in":3600,
            "org_id":"org_example"
        }"#;
        let token = classify_refresh_response(200, body).expect("valid token pair");
        assert_eq!(token.access_token, "new-access");
        assert_eq!(token.refresh_token, "new-refresh");
        assert_eq!(token.org_id.as_deref(), Some("org_example"));

        let missing_refresh = br#"{
            "access_token":"new-access",
            "refresh_token":"",
            "token_type":"Bearer",
            "expires_in":3600
        }"#;
        assert!(matches!(
            classify_refresh_response(200, missing_refresh),
            Err(RefreshError::Transient(_))
        ));
    }
}
