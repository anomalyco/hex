//! Persisted OpenCode Console choices in General's speech model picker.
//!
//! Console authentication and live catalog state deliberately live outside
//! settings: only the selected backend, provider, model, and reasoning
//! variant IDs are saved here.

use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::console::RemoteModelApi;

static RUNTIME: OnceLock<RwLock<(bool, RemoteTranscriptionSettings)>> = OnceLock::new();

/// Whether Labs › OpenCode Console is enabled for `settings` under
/// `policy` (without reading the process switch bank).
pub(crate) fn console_dictation_available_under(
    settings: &super::AppSettings,
    policy: crate::policy::Policy,
) -> bool {
    crate::labs::Feature::ConsoleDictation.enabled_under(settings, policy)
}

/// Whether Labs › OpenCode Console is enabled for `settings` in this build,
/// OS, and managed policy.
pub fn console_dictation_available(settings: &super::AppSettings) -> bool {
    console_dictation_available_under(settings, crate::policy::Policy::current())
}

/// Whether Labs › OpenCode Console annotations, the secondary switch inside
/// the merged lab, is enabled for `settings` under `policy`, including its
/// DisableAnnotate lock.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn annotate_console_available_under(
    settings: &super::AppSettings,
    policy: crate::policy::Policy,
) -> bool {
    console_dictation_available_under(settings, policy)
        && settings.labs.annotate_console
        && !policy.locks(crate::policy::Lock::Annotate)
}

/// Whether Labs › OpenCode Console annotations is enabled for `settings` in
/// this build, OS, and managed policy.
#[cfg_attr(not(test), allow(dead_code))]
pub fn annotate_console_available(settings: &super::AppSettings) -> bool {
    annotate_console_available_under(settings, crate::policy::Policy::current())
}

/// Whether this settings snapshot sends hotkey dictations to Console.
pub fn remote_transcription_enabled(settings: &super::AppSettings) -> bool {
    console_dictation_available(settings)
        && settings.remote_transcription.backend == RemoteTranscriptionBackend::Console
}

pub(crate) fn apply_runtime(settings: &super::AppSettings) {
    *RUNTIME
        .get_or_init(|| RwLock::new((false, RemoteTranscriptionSettings::default())))
        .write()
        .unwrap_or_else(|error| error.into_inner()) = (
        remote_transcription_enabled(settings),
        settings.remote_transcription.clone(),
    );
}

pub(crate) fn runtime() -> (bool, RemoteTranscriptionSettings) {
    RUNTIME
        .get_or_init(|| RwLock::new((false, RemoteTranscriptionSettings::default())))
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn runtime_enabled() -> bool {
    runtime().0
}

/// The saved Console model, provider, and variant at the latest settings
/// snapshot, for capture paths that use the same choice as dictation.
pub(crate) fn runtime_console() -> ConsoleTranscriptionSettings {
    runtime().1.console
}

/// The speech source selected in General's model picker.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteTranscriptionBackend {
    /// Hex's local speech model, whose selection remains in `transcription`.
    #[default]
    Local,
    /// A model provided by the signed-in OpenCode Console account.
    Console,
}

impl RemoteTranscriptionBackend {
    #[cfg(test)]
    pub const ALL: [Self; 2] = [Self::Local, Self::Console];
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

/// Console transcription choices. Context switches are used only while the
/// Console card is the selected speech source.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct RemoteTranscriptionSettings {
    pub backend: RemoteTranscriptionBackend,
    pub console: ConsoleTranscriptionSettings,
    /// Allow a screenshot to accompany a Console transcription request.
    pub include_screenshot: bool,
    /// Allow clipboard text to accompany a Console transcription request.
    pub include_clipboard: bool,
    /// Allow canonical Vocabulary hotwords to accompany a Console transcription request.
    pub include_hotwords: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_older_file_defaults_to_local_without_context() {
        let settings: RemoteTranscriptionSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.backend, RemoteTranscriptionBackend::Local);
        assert_eq!(settings.console, ConsoleTranscriptionSettings::default());
        assert_eq!(settings.console.variant, "");
        assert_eq!(settings.console.api, RemoteModelApi::Chat);
        assert_eq!(settings.console.image_input, None);
        assert!(settings.console.effective_image_input());
        assert!(!settings.include_screenshot);
        assert!(!settings.include_clipboard);
        assert!(!settings.include_hotwords);
    }

    #[test]
    fn console_dictation_requires_the_lab_and_preserves_saved_choices_across_toggles() {
        let mut settings = crate::app_settings::AppSettings::default();
        assert!(!console_dictation_available(&settings));
        assert!(!remote_transcription_enabled(&settings));

        // Saved backend=console with the Lab off projects back to Local.
        settings.remote_transcription.backend = RemoteTranscriptionBackend::Console;
        settings.remote_transcription.console.provider_key = "opencode".into();
        settings.remote_transcription.console.model_id = "gemini-4-hydrogen".into();
        settings.remote_transcription.console.variant = "low".into();
        settings.remote_transcription.include_clipboard = true;
        settings.remote_transcription.include_screenshot = true;
        settings.remote_transcription.include_hotwords = true;
        assert!(!console_dictation_available(&settings));
        assert!(!remote_transcription_enabled(&settings));

        // Turning the Lab on restores Console with every saved choice intact.
        settings.labs.console_dictation = true;
        assert!(console_dictation_available(&settings));
        assert!(remote_transcription_enabled(&settings));

        // Turning the Lab off again projects back to Local without rewriting
        // backend, provider, model, variant, or context switches.
        settings.labs.console_dictation = false;
        assert!(!console_dictation_available(&settings));
        assert!(!remote_transcription_enabled(&settings));
        assert_eq!(
            settings.remote_transcription.backend,
            RemoteTranscriptionBackend::Console
        );
        assert_eq!(
            settings.remote_transcription.console.provider_key,
            "opencode"
        );
        assert_eq!(
            settings.remote_transcription.console.model_id,
            "gemini-4-hydrogen"
        );
        assert_eq!(settings.remote_transcription.console.variant, "low");
        assert!(settings.remote_transcription.include_clipboard);
        assert!(settings.remote_transcription.include_screenshot);
        assert!(settings.remote_transcription.include_hotwords);

        // Turning it back on restores Console directly.
        settings.labs.console_dictation = true;
        assert!(remote_transcription_enabled(&settings));

        // Managed policy locks hold the Lab off without mutating saved state.
        let opencode_lock =
            crate::policy::Policy::default().with(crate::policy::Lock::OpenCodeProcessing);
        let labs_lock = crate::policy::Policy::default().with(crate::policy::Lock::Labs);
        assert!(!console_dictation_available_under(&settings, opencode_lock));
        assert!(!console_dictation_available_under(&settings, labs_lock));
    }

    #[test]
    fn annotate_console_is_opt_in_and_projects_local_under_managed_locks() {
        let mut settings = crate::app_settings::AppSettings::default();
        assert!(!annotate_console_available(&settings));
        // The secondary switch needs the merged OpenCode Console lab on.
        settings.labs.annotate_console = true;
        assert!(!annotate_console_available(&settings));
        settings.labs.console_dictation = true;
        assert!(annotate_console_available(&settings));
        settings.labs.annotate_console = false;
        assert!(!annotate_console_available(&settings));
        settings.labs.annotate_console = true;
        assert!(annotate_console_available(&settings));

        let opencode_lock =
            crate::policy::Policy::default().with(crate::policy::Lock::OpenCodeProcessing);
        let annotate_lock = crate::policy::Policy::default().with(crate::policy::Lock::Annotate);
        let labs_lock = crate::policy::Policy::default().with(crate::policy::Lock::Labs);
        assert!(!annotate_console_available_under(&settings, opencode_lock));
        assert!(!annotate_console_available_under(&settings, annotate_lock));
        assert!(!annotate_console_available_under(&settings, labs_lock));
        assert!(
            console_dictation_available_under(&settings, annotate_lock),
            "DisableAnnotate leaves Console dictation usable"
        );
        assert!(!console_dictation_available_under(&settings, opencode_lock));
        assert!(!console_dictation_available_under(&settings, labs_lock));

        // A lock never rewrites the saved switches or the local transcriber
        // choice: DisableAnnotate turns off only annotations in memory.
        settings.capture.transcriber = crate::app_settings::CaptureTranscriber::Apple;
        let mut enforced = settings.clone();
        annotate_lock.enforce(&mut enforced);
        assert!(enforced.labs.console_dictation);
        assert!(!enforced.labs.annotate_console);
        assert_eq!(
            enforced.capture.transcriber,
            crate::app_settings::CaptureTranscriber::Apple
        );
        annotate_lock.keep_saved(&mut enforced, &settings);
        assert!(enforced.labs.console_dictation);
        assert!(enforced.labs.annotate_console);
    }

    #[test]
    fn only_the_model_selection_and_explicit_context_choices_round_trip() {
        let settings: RemoteTranscriptionSettings = serde_json::from_value(json!({
            "backend": "console",
            "console": {
                "provider_key": "example-provider",
                "model_id": "example-model",
                "variant": "high",
                "access_token": "not persisted",
                "refresh_token": "not persisted",
                "device_code": "not persisted",
                "org_session": "not persisted"
            },
            "include_screenshot": true,
            "include_clipboard": true,
            "include_hotwords": true,
            "access_token": "not persisted",
            "refresh_token": "not persisted",
            "device_code": "not persisted",
            "org_session": "not persisted"
        }))
        .unwrap();

        let saved = serde_json::to_value(settings).unwrap();
        assert_eq!(saved["backend"], "console");
        assert_eq!(saved["console"]["provider_key"], "example-provider");
        assert_eq!(saved["console"]["model_id"], "example-model");
        assert_eq!(saved["console"]["variant"], "high");
        assert_eq!(saved["console"]["api"], "chat");
        assert!(saved["console"].get("image_input").is_none());
        assert_eq!(saved["include_screenshot"], true);
        assert_eq!(saved["include_clipboard"], true);
        assert_eq!(saved["include_hotwords"], true);
        assert!(!saved.to_string().contains("not persisted"));
        for section in [&saved, &saved["console"]] {
            for key in [
                "access_token",
                "refresh_token",
                "device_code",
                "org_session",
            ] {
                assert!(section.get(key).is_none());
            }
        }
    }
}
