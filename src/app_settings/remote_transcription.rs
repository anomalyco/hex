//! Persisted Remote Dictation choices in General's speech model picker.
//!
//! Console authentication, the local OpenCode catalog, and Custom API secrets
//! deliberately live outside settings: only non-secret backend selections,
//! provider/model/variant IDs, and context switches are saved here.

use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::console::RemoteModelApi;
pub use crate::transcription::remote::custom::CustomProtocol;

static RUNTIME: OnceLock<RwLock<(bool, bool, RemoteTranscriptionSettings)>> = OnceLock::new();

/// Whether Labs › Remote dictation is enabled for `settings` under
/// `policy` (without reading the process switch bank).
pub(crate) fn remote_dictation_available_under(
    settings: &super::AppSettings,
    policy: crate::policy::Policy,
) -> bool {
    crate::labs::Feature::RemoteDictation.enabled_under(settings, policy)
}

/// Whether Labs › Remote dictation is enabled for `settings` in this build,
/// OS, and managed policy.
pub fn remote_dictation_available(settings: &super::AppSettings) -> bool {
    remote_dictation_available_under(settings, crate::policy::Policy::current())
}

/// Whether `backend` may send requests under `policy`. Custom API stays
/// available under DisableOpenCodeProcessing; Console and both OpenCode
/// backends do not.
pub fn backend_allowed_under(
    backend: RemoteTranscriptionBackend,
    policy: crate::policy::Policy,
) -> bool {
    !backend.uses_opencode_processing() || !policy.locks(crate::policy::Lock::OpenCodeProcessing)
}

/// Whether the lab is on and `backend` is allowed under `policy`.
pub(crate) fn remote_backend_ready_under(
    settings: &super::AppSettings,
    policy: crate::policy::Policy,
) -> bool {
    remote_dictation_available_under(settings, policy)
        && backend_allowed_under(settings.remote_transcription.backend, policy)
}

/// Whether this settings snapshot sends hotkey dictations to a remote backend.
pub fn remote_transcription_enabled(settings: &super::AppSettings) -> bool {
    remote_transcription_enabled_under(settings, crate::policy::Policy::current())
}

pub(crate) fn remote_transcription_enabled_under(
    settings: &super::AppSettings,
    policy: crate::policy::Policy,
) -> bool {
    remote_backend_ready_under(settings, policy) && settings.remote_transcription.use_for.dictation
}

/// Whether Annotate screen captures send audio to the selected remote backend.
pub fn remote_annotate_enabled(settings: &super::AppSettings) -> bool {
    remote_annotate_enabled_under(settings, crate::policy::Policy::current())
}

pub(crate) fn remote_annotate_enabled_under(
    settings: &super::AppSettings,
    policy: crate::policy::Policy,
) -> bool {
    remote_backend_ready_under(settings, policy)
        && settings.remote_transcription.use_for.annotate
        && !policy.locks(crate::policy::Lock::Annotate)
}

/// Why a selected remote backend still needs setup before it can transcribe.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteSetupReason {
    SignInRequired,
    ModelMissing,
    InvalidServerUrl,
    InvalidBaseUrl,
}

/// Why a selected remote backend is blocked by managed policy.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteBlockedReason {
    OpenCodeProcessingDisabled,
}

/// Whether the selected remote backend can transcribe right now.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RemoteReadiness {
    Ready,
    NeedsSetup { reason: RemoteSetupReason },
    Blocked { reason: RemoteBlockedReason },
}

impl RemoteReadiness {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    pub fn summary(&self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::NeedsSetup {
                reason: RemoteSetupReason::SignInRequired,
            } => "Sign in to OpenCode Console",
            Self::NeedsSetup {
                reason: RemoteSetupReason::ModelMissing,
            } => "Choose a remote model",
            Self::NeedsSetup {
                reason: RemoteSetupReason::InvalidServerUrl,
            } => "Enter a valid OpenCode server URL",
            Self::NeedsSetup {
                reason: RemoteSetupReason::InvalidBaseUrl,
            } => "Enter a valid http:// or https:// URL",
            Self::Blocked {
                reason: RemoteBlockedReason::OpenCodeProcessingDisabled,
            } => "OpenCode processing is turned off by policy",
        }
    }
}

/// Whether `raw` is an http(s) base URL with a host and no query, fragment,
/// or embedded whitespace/control characters.
pub(crate) fn valid_http_base_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
    {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed.has_host()
        && parsed.host_str().is_some_and(|host| !host.is_empty())
        && parsed.query().is_none()
        && parsed.fragment().is_none()
}

/// Normalizes a user-supplied remote OpenCode base URL and rejects anything
/// but http or https without a query or fragment.
pub fn normalize_remote_base_url(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Err("the OpenCode remote server URL is empty".to_owned());
    }
    if !valid_http_base_url(trimmed) {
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

/// Whether the selected remote backend is ready, or why it still needs setup
/// or is blocked by managed policy. Never performs network work.
pub fn remote_readiness(settings: &super::AppSettings) -> RemoteReadiness {
    remote_readiness_under(settings, crate::policy::Policy::current())
}

pub(crate) fn remote_readiness_under(
    settings: &super::AppSettings,
    policy: crate::policy::Policy,
) -> RemoteReadiness {
    let remote = &settings.remote_transcription;
    if !backend_allowed_under(remote.backend, policy) {
        return RemoteReadiness::Blocked {
            reason: RemoteBlockedReason::OpenCodeProcessingDisabled,
        };
    }
    let missing = || RemoteReadiness::NeedsSetup {
        reason: RemoteSetupReason::ModelMissing,
    };
    match remote.backend {
        RemoteTranscriptionBackend::Console => {
            if !crate::console::is_signed_in() {
                return RemoteReadiness::NeedsSetup {
                    reason: RemoteSetupReason::SignInRequired,
                };
            }
            if remote.console.provider_key.trim().is_empty()
                || remote.console.model_id.trim().is_empty()
            {
                missing()
            } else {
                RemoteReadiness::Ready
            }
        }
        RemoteTranscriptionBackend::Custom => {
            if !remote.custom.base_url.trim().is_empty()
                && !valid_http_base_url(&remote.custom.base_url)
            {
                RemoteReadiness::NeedsSetup {
                    reason: RemoteSetupReason::InvalidBaseUrl,
                }
            } else if remote.custom.model_id.trim().is_empty() {
                missing()
            } else {
                RemoteReadiness::Ready
            }
        }
        RemoteTranscriptionBackend::Opencode => {
            if remote.opencode.provider_key.trim().is_empty()
                || remote.opencode.model_id.trim().is_empty()
            {
                missing()
            } else {
                RemoteReadiness::Ready
            }
        }
        RemoteTranscriptionBackend::OpencodeRemote => {
            if !valid_http_base_url(&remote.opencode_remote.base_url) {
                return RemoteReadiness::NeedsSetup {
                    reason: RemoteSetupReason::InvalidServerUrl,
                };
            }
            if remote.opencode_remote.provider_key.trim().is_empty()
                || remote.opencode_remote.model_id.trim().is_empty()
            {
                missing()
            } else {
                RemoteReadiness::Ready
            }
        }
    }
}

pub(crate) fn apply_runtime(settings: &super::AppSettings) {
    *RUNTIME
        .get_or_init(|| RwLock::new((false, false, RemoteTranscriptionSettings::default())))
        .write()
        .unwrap_or_else(|error| error.into_inner()) = (
        remote_transcription_enabled(settings),
        remote_annotate_enabled(settings),
        settings.remote_transcription.clone(),
    );
}

pub(crate) fn runtime() -> (bool, RemoteTranscriptionSettings) {
    let (dictation, _, settings) = RUNTIME
        .get_or_init(|| RwLock::new((false, false, RemoteTranscriptionSettings::default())))
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    (dictation, settings)
}

pub(crate) fn runtime_enabled() -> bool {
    RUNTIME
        .get_or_init(|| RwLock::new((false, false, RemoteTranscriptionSettings::default())))
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .0
}

pub(crate) fn runtime_annotate_enabled() -> bool {
    RUNTIME
        .get_or_init(|| RwLock::new((false, false, RemoteTranscriptionSettings::default())))
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .1
}

/// The remote speech backend selected in General's model picker.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteTranscriptionBackend {
    /// A model provided by the signed-in OpenCode Console account.
    #[default]
    Console,
    /// A single-profile Custom API configured in General.
    Custom,
    /// A model served by a running local OpenCode service.
    Opencode,
    /// A model served by a user-supplied remote OpenCode V2 server.
    OpencodeRemote,
}

impl RemoteTranscriptionBackend {
    #[cfg(test)]
    pub const ALL: [Self; 4] = [
        Self::Console,
        Self::Custom,
        Self::Opencode,
        Self::OpencodeRemote,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Console => "console",
            Self::Custom => "custom",
            Self::Opencode => "opencode",
            Self::OpencodeRemote => "opencode_remote",
        }
    }

    pub fn uses_opencode_processing(self) -> bool {
        matches!(self, Self::Console | Self::Opencode | Self::OpencodeRemote)
    }
}

/// Which features use the selected remote backend. Both default off so an
/// older file or a fresh install keeps local speech until chosen explicitly.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct RemoteUseFor {
    pub dictation: bool,
    pub annotate: bool,
}

/// The non-secret Console model selection. Empty strings mean no selection;
/// an empty `variant` means the model's Default (no reasoning_effort).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ConsoleTranscriptionSettings {
    pub provider_key: String,
    pub model_id: String,
    /// One capability reasoning effort ID, empty for Default.
    pub variant: String,
    /// Which OpenAI-compatible API the selected model uses.
    pub api: RemoteModelApi,
    /// Last catalog-reported image-input capability for the selected model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_input: Option<bool>,
}

impl ConsoleTranscriptionSettings {
    /// Whether the selected model can receive a screenshot. Traditional ASR
    /// never can, and an older config without a known capability assumes the
    /// chat behavior until the catalog syncs it.
    pub fn effective_image_input(&self) -> bool {
        self.api == RemoteModelApi::Chat && self.image_input.unwrap_or(true)
    }
}

/// The local OpenCode backend shares the same saved model selection shape.
pub type OpencodeTranscriptionSettings = ConsoleTranscriptionSettings;

/// The remote OpenCode V2 connection. Its Basic auth password lives only in
/// the owner-only remote-secrets.json, never in settings.json.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct OpencodeRemoteTranscriptionSettings {
    pub base_url: String,
    pub provider_key: String,
    pub model_id: String,
    /// One capability reasoning effort ID, empty for Default.
    pub variant: String,
    /// Which OpenCode API the selected model uses.
    pub api: RemoteModelApi,
    /// Last catalog-reported image-input capability for the selected model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_input: Option<bool>,
}

impl OpencodeRemoteTranscriptionSettings {
    /// Traditional ASR never accepts screenshots; an older config without a
    /// known capability assumes the chat behavior until the catalog syncs it.
    pub fn effective_image_input(&self) -> bool {
        self.api == RemoteModelApi::Chat && self.image_input.unwrap_or(true)
    }
}

/// The Custom API profile. The API key and custom headers live in the
/// owner-only remote-secrets.json, never here.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomTranscriptionSettings {
    pub protocol: CustomProtocol,
    #[serde(default)]
    pub provider_id: String,
    pub base_url: String,
    pub model_id: String,
    /// Whether chat requests may attach a screenshot; default true.
    pub image_input: bool,
    /// Optional reasoning effort for chat protocols; empty means Default.
    pub variant: String,
    /// Optional JSON object merged into the provider request body.
    pub extra_body: String,
}

impl Default for CustomTranscriptionSettings {
    fn default() -> Self {
        Self {
            protocol: CustomProtocol::default(),
            provider_id: String::new(),
            base_url: String::new(),
            model_id: String::new(),
            image_input: true,
            variant: String::new(),
            extra_body: String::new(),
        }
    }
}

impl CustomTranscriptionSettings {
    /// Traditional ASR protocols never accept screenshots.
    pub fn effective_image_input(&self) -> bool {
        self.protocol.is_chat() && self.image_input
    }

    /// The trimmed base URL, or the protocol's default when empty.
    pub fn effective_base_url(&self) -> String {
        let trimmed = self.base_url.trim();
        if trimmed.is_empty() {
            self.protocol.default_base_url().to_owned()
        } else {
            trimmed.to_owned()
        }
    }
}

/// Remote Dictation choices. `use_for` assigns the selected remote backend to
/// Dictation and/or Annotate.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct RemoteTranscriptionSettings {
    pub backend: RemoteTranscriptionBackend,
    pub use_for: RemoteUseFor,
    pub console: ConsoleTranscriptionSettings,
    pub custom: CustomTranscriptionSettings,
    pub opencode: OpencodeTranscriptionSettings,
    pub opencode_remote: OpencodeRemoteTranscriptionSettings,
    /// Allow a screenshot to accompany a remote transcription request.
    pub include_screenshot: bool,
}

impl Default for RemoteTranscriptionSettings {
    fn default() -> Self {
        Self {
            backend: RemoteTranscriptionBackend::Console,
            use_for: RemoteUseFor::default(),
            console: ConsoleTranscriptionSettings::default(),
            custom: CustomTranscriptionSettings::default(),
            opencode: OpencodeTranscriptionSettings::default(),
            opencode_remote: OpencodeRemoteTranscriptionSettings::default(),
            include_screenshot: false,
        }
    }
}

impl RemoteTranscriptionSettings {
    /// Whether the selected backend's model can receive a screenshot.
    pub fn effective_image_input(&self) -> bool {
        match self.backend {
            RemoteTranscriptionBackend::Console => self.console.effective_image_input(),
            RemoteTranscriptionBackend::Custom => self.custom.effective_image_input(),
            RemoteTranscriptionBackend::Opencode => self.opencode.effective_image_input(),
            RemoteTranscriptionBackend::OpencodeRemote => {
                self.opencode_remote.effective_image_input()
            }
        }
    }

    pub fn model_label(&self) -> Option<String> {
        let model = match self.backend {
            RemoteTranscriptionBackend::Console => self.console.model_id.trim(),
            RemoteTranscriptionBackend::Custom => self.custom.model_id.trim(),
            RemoteTranscriptionBackend::Opencode => self.opencode.model_id.trim(),
            RemoteTranscriptionBackend::OpencodeRemote => self.opencode_remote.model_id.trim(),
        };
        (!model.is_empty()).then(|| model.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn backend_choice_gates_dictation_and_annotate_separately() {
        let mut settings = crate::app_settings::AppSettings::default();
        let default = crate::policy::Policy::default();
        assert!(!remote_transcription_enabled_under(&settings, default));
        assert!(!remote_annotate_enabled_under(&settings, default));

        settings.labs.remote_dictation = true;
        settings.remote_transcription.backend = RemoteTranscriptionBackend::Console;
        settings.remote_transcription.console.provider_key = "opencode".into();
        settings.remote_transcription.console.model_id = "audio-vision".into();
        settings.remote_transcription.console.variant = "low".into();
        settings.remote_transcription.include_screenshot = true;
        assert!(
            !remote_transcription_enabled_under(&settings, default),
            "use_for.dictation defaults off"
        );
        settings.remote_transcription.use_for.dictation = true;
        assert!(remote_transcription_enabled_under(&settings, default));
        assert!(!remote_annotate_enabled_under(&settings, default));
        settings.remote_transcription.use_for.annotate = true;
        assert!(remote_annotate_enabled_under(&settings, default));

        let opencode_lock =
            crate::policy::Policy::default().with(crate::policy::Lock::OpenCodeProcessing);
        let annotate_lock = crate::policy::Policy::default().with(crate::policy::Lock::Annotate);
        let labs_lock = crate::policy::Policy::default().with(crate::policy::Lock::Labs);
        assert!(!remote_transcription_enabled_under(&settings, labs_lock));
        assert!(!remote_annotate_enabled_under(&settings, labs_lock));
        assert!(remote_transcription_enabled_under(&settings, annotate_lock));
        assert!(!remote_annotate_enabled_under(&settings, annotate_lock));
        assert!(!remote_transcription_enabled_under(
            &settings,
            opencode_lock
        ));
        assert!(!remote_annotate_enabled_under(&settings, opencode_lock));

        // Custom API stays usable under DisableOpenCodeProcessing.
        settings.remote_transcription.backend = RemoteTranscriptionBackend::Custom;
        assert!(!backend_allowed_under(
            RemoteTranscriptionBackend::Console,
            opencode_lock
        ));
        assert!(!backend_allowed_under(
            RemoteTranscriptionBackend::Opencode,
            opencode_lock
        ));
        assert!(!backend_allowed_under(
            RemoteTranscriptionBackend::OpencodeRemote,
            opencode_lock
        ));
        assert!(backend_allowed_under(
            RemoteTranscriptionBackend::Custom,
            opencode_lock
        ));
        assert!(remote_transcription_enabled_under(&settings, opencode_lock));
        assert!(remote_annotate_enabled_under(&settings, opencode_lock));

        // Lab off returns to local while preserving saved settings.
        settings.labs.remote_dictation = false;
        assert!(!remote_transcription_enabled_under(&settings, default));
        assert!(!remote_annotate_enabled_under(&settings, default));
        assert_eq!(
            settings.remote_transcription.backend,
            RemoteTranscriptionBackend::Custom
        );
        assert_eq!(settings.remote_transcription.console.variant, "low");
        assert!(settings.remote_transcription.include_screenshot);
    }

    #[test]
    fn only_the_model_selection_and_explicit_context_choices_round_trip() {
        let settings: RemoteTranscriptionSettings = serde_json::from_value(json!({
            "backend": "console",
            "use_for": {"dictation": true, "annotate": false},
            "console": {
                "provider_key": "example-provider",
                "model_id": "example-model",
                "variant": "high",
                "access_token": "not persisted",
                "refresh_token": "not persisted",
                "device_code": "not persisted",
                "org_session": "not persisted"
            },
            "custom": {
                "protocol": "deepgram",
                "base_url": "https://api.example.test",
                "model_id": "custom-model",
                "image_input": false,
                "variant": "low",
                "extra_body": "{\"a\":1}",
                "api_key": "not persisted",
                "headers": {"Authorization": "not persisted"}
            },
            "opencode": {
                "provider_key": "opencode",
                "model_id": "local-model",
                "api": "chat"
            },
            "opencode_remote": {
                "base_url": "https://opencode.example.test",
                "provider_key": "demo",
                "model_id": "remote-model",
                "variant": "high",
                "api": "chat",
                "opencode_remote_password": "not persisted"
            },
            "include_screenshot": true
        }))
        .unwrap();

        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(saved["backend"], "console");
        assert_eq!(
            saved["use_for"],
            json!({"dictation": true, "annotate": false})
        );
        assert_eq!(saved["console"]["provider_key"], "example-provider");
        assert_eq!(saved["console"]["model_id"], "example-model");
        assert_eq!(saved["console"]["variant"], "high");
        assert_eq!(saved["console"]["api"], "chat");
        assert!(saved["console"].get("image_input").is_none());
        assert_eq!(saved["custom"]["protocol"], "deepgram");
        assert_eq!(saved["custom"]["model_id"], "custom-model");
        assert_eq!(saved["custom"]["image_input"], false);
        assert_eq!(saved["custom"]["extra_body"], "{\"a\":1}");
        assert_eq!(saved["opencode"]["model_id"], "local-model");
        assert_eq!(
            saved["opencode_remote"]["base_url"],
            "https://opencode.example.test"
        );
        assert_eq!(saved["opencode_remote"]["provider_key"], "demo");
        assert_eq!(saved["opencode_remote"]["model_id"], "remote-model");
        assert_eq!(saved["opencode_remote"]["variant"], "high");
        assert_eq!(saved["opencode_remote"]["api"], "chat");
        assert!(saved["opencode_remote"].get("image_input").is_none());
        assert_eq!(saved["include_screenshot"], true);
        let text = saved.to_string();
        assert!(!text.contains("not persisted"));
        for section in [
            &saved,
            &saved["console"],
            &saved["custom"],
            &saved["opencode_remote"],
        ] {
            for key in [
                "access_token",
                "refresh_token",
                "device_code",
                "org_session",
                "api_key",
                "headers",
                "opencode_remote_password",
            ] {
                assert!(section.get(key).is_none());
            }
        }
    }
}
