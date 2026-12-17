//! Remote dictation transcription settings (`remote` in `settings.json`).
//!
//! Only `kind == "opencode"` is supported today. An unknown `kind` stays
//! preserved in the saved file and reads as unconfigured at runtime so future
//! server kinds survive round-trips through older builds.

use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

/// The only remote server kind supported today.
pub const REMOTE_KIND_OPENCODE: &str = "opencode";

/// Every remote server kind `hex settings set remote.kind` accepts today.
pub const REMOTE_KINDS: &[&str] = &[REMOTE_KIND_OPENCODE];

/// Persisted `remote` settings group in `settings.json`.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct RemoteSettings {
    /// Which kind of remote server to use (`Some("opencode")`, or `None` when
    /// unset). Unknown values stay preserved on save and read as unconfigured
    /// at runtime.
    pub kind: Option<String>,
    /// The chosen model identifier (`providerID/id`), or empty when none is
    /// chosen.
    pub model: String,
}

impl RemoteSettings {
    /// Whether `kind` selects the OpenCode server.
    pub fn is_opencode(&self) -> bool {
        self.kind.as_deref() == Some(REMOTE_KIND_OPENCODE)
    }

    /// The trimmed `providerID/id` model key when `kind` is `"opencode"` and
    /// `model` is a valid key; `None` otherwise (including unknown kinds).
    pub fn opencode_model(&self) -> Option<&str> {
        if !self.is_opencode() {
            return None;
        }
        let trimmed = self.model.trim();
        parse_model_key(trimmed).map(|_| trimmed)
    }

    /// Whether a supported remote backend and model are configured.
    pub fn is_configured(&self) -> bool {
        self.opencode_model().is_some()
    }
}

/// Splits a `providerID/id` remote model key, rejecting empty sides or
/// whitespace/control characters.
pub fn parse_model_key(raw: &str) -> Option<(&str, &str)> {
    let trimmed = raw.trim();
    let (provider, model) = trimmed.split_once('/')?;
    let valid = |part: &str| {
        !part.is_empty() && !part.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    };
    (valid(provider) && valid(model)).then_some((provider, model))
}

static REMOTE_SETTINGS: OnceLock<RwLock<RemoteSettings>> = OnceLock::new();

/// Publishes `settings` for runtime readers (the dictation pipeline).
pub(crate) fn apply_remote(settings: &RemoteSettings) {
    *REMOTE_SETTINGS
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings.clone();
}

/// The remote transcription settings last applied to this process.
pub(crate) fn remote_settings() -> RemoteSettings {
    REMOTE_SETTINGS
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}
