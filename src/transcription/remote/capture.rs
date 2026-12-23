//! Pinned Remote Dictation target and its bounded capture context.

use std::time::Duration;

use crate::app_settings::{
    ConsoleTranscriptionSettings, RemoteTranscriptionBackend, RemoteTranscriptionSettings,
};
use crate::console::{RemoteModel, RemoteModelApi};
use crate::dictation::attachment::{ContextRequest, PendingContext};
use crate::dictation::context::ContextSnapshot;
use crate::transcription::hotwords::Hotwords;

use super::custom::CustomProtocol;
use super::{RemoteRequest, chosen_variant, failure, log_context_metadata, request_with_context};

/// Where one remote request goes. No Debug implementation: the Custom target
/// carries non-secret request fields and the variants carry model metadata.
#[derive(Clone)]
pub enum RemoteTarget {
    Console {
        model: RemoteModel,
        variant: Option<String>,
    },
    Custom {
        protocol: CustomProtocol,
        base_url: String,
        model_id: String,
        variant: Option<String>,
        extra_body: String,
        provider_id: String,
    },
    Opencode {
        model: RemoteModel,
        variant: Option<String>,
    },
    OpencodeRemote {
        base_url: String,
        model: RemoteModel,
        variant: Option<String>,
    },
}

impl RemoteTarget {
    pub(super) fn console_model(&self) -> Result<RemoteModel, String> {
        match self {
            Self::Console { model, .. }
            | Self::Opencode { model, .. }
            | Self::OpencodeRemote { model, .. } => Ok(model.clone()),
            Self::Custom { .. } => Err("request is not a Console request".into()),
        }
    }
}

/// Which kind of capture pinned a remote choice.
///
/// A shortcut capture follows the card's Screenshot switch. A programmatic
/// capture pins the same remote target but is audio-only: its attachment
/// worker never starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureOrigin {
    Hotkey,
    Programmatic,
}

impl CaptureOrigin {
    /// The optional context this origin asks the remote request to carry.
    /// Programmatic captures ask for none, so no screenshot worker starts for
    /// them. A hotkey capture skips a screenshot the selected model does not
    /// accept instead of failing closed.
    pub(super) fn context(
        self,
        settings: &RemoteTranscriptionSettings,
        image_input: bool,
    ) -> ContextRequest {
        match self {
            Self::Hotkey => ContextRequest {
                screenshot: settings.include_screenshot && image_input,
            },
            Self::Programmatic => ContextRequest::default(),
        }
    }
}

/// The remote target and optional context pinned when a capture starts. A
/// shortcut capture takes the card's context; a programmatic one is
/// audio-only. No network or local speech-model work happens here.
pub(crate) struct RemoteCapture {
    pub(super) backend: RemoteTranscriptionBackend,
    pub(super) target: Result<RemoteTarget, String>,
    pub(super) context: PendingContext,
    /// Canonical hotwords pinned at capture start for a hotkey capture;
    /// programmatic captures stay audio-only and carry none.
    pub(super) hotwords: Option<Hotwords>,
}

impl RemoteCapture {
    #[cfg(target_os = "macos")]
    pub(crate) fn active() -> bool {
        crate::app_settings::runtime_enabled()
    }

    /// Pins the remote choice for a hotkey capture from macOS's runtime
    /// snapshot and this press's foreground context.
    #[cfg(target_os = "macos")]
    pub(crate) fn start_current_with_context(context: &ContextSnapshot) -> Option<Self> {
        let (enabled, settings) = crate::app_settings::runtime();
        let hotwords = enabled.then(|| crate::transcription::hotwords::pin_from_runtime(context));
        Self::start_selected_for(CaptureOrigin::Hotkey, enabled, &settings, hotwords)
    }

    /// Pins the remote choice for a programmatic capture from macOS's runtime
    /// snapshot, without starting any attachment worker or hotwords.
    #[cfg(target_os = "macos")]
    pub(crate) fn start_current_for(origin: CaptureOrigin) -> Option<Self> {
        let (enabled, settings) = crate::app_settings::runtime();
        Self::start_selected_for(origin, enabled, &settings, None)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn start(settings: &crate::app_settings::AppSettings) -> Option<Self> {
        let enabled = crate::app_settings::remote_transcription_enabled(settings);
        if !enabled {
            return None;
        }
        let context = crate::linux::context::hotword_context();
        let sources = crate::transcription::hotwords::HotwordSources::from_settings(settings);
        Self::start_hotkey_with_context(enabled, &settings.remote_transcription, &sources, &context)
    }

    /// Pins a hotkey capture from an explicit settings snapshot, hotword
    /// sources, and start context. Programmatic captures never call this.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(crate) fn start_hotkey_with_context(
        enabled: bool,
        settings: &RemoteTranscriptionSettings,
        sources: &crate::transcription::hotwords::HotwordSources,
        context: &ContextSnapshot,
    ) -> Option<Self> {
        let hotwords = enabled.then(|| sources.pin(context));
        Self::start_selected_for(CaptureOrigin::Hotkey, enabled, settings, hotwords)
    }

    /// Pins the remote choice from a listener's settings snapshot with the
    /// capture origin's context policy. Linux and Windows use this for a
    /// programmatic capture; hotkey captures call `start_hotkey_with_context`.
    #[cfg(any(target_os = "linux", target_os = "windows", test))]
    pub(crate) fn start_for(
        origin: CaptureOrigin,
        enabled: bool,
        settings: &RemoteTranscriptionSettings,
    ) -> Option<Self> {
        Self::start_selected_for(origin, enabled, settings, None)
    }

    #[cfg(test)]
    pub(crate) fn start_selected(
        enabled: bool,
        settings: &RemoteTranscriptionSettings,
    ) -> Option<Self> {
        Self::start_selected_for(CaptureOrigin::Hotkey, enabled, settings, None)
    }

    fn start_selected_for(
        origin: CaptureOrigin,
        enabled: bool,
        settings: &RemoteTranscriptionSettings,
        hotwords: Option<Hotwords>,
    ) -> Option<Self> {
        if !enabled {
            return None;
        }
        let hotwords = (origin == CaptureOrigin::Hotkey)
            .then_some(hotwords)
            .flatten();
        let (target, capabilities) = selected_target(settings.backend, settings);
        let image_input = capabilities.is_some_and(|(_, image)| image);
        let context = PendingContext::start(origin.context(settings, image_input));
        Some(Self {
            backend: settings.backend,
            target,
            context,
            hotwords,
        })
    }

    /// The remote model ID this capture pinned, for History's model label.
    pub(crate) fn model_label(&self) -> Option<String> {
        match &self.target {
            Ok(RemoteTarget::Console { model, .. })
            | Ok(RemoteTarget::Opencode { model, .. })
            | Ok(RemoteTarget::OpencodeRemote { model, .. }) => Some(model.model_id.clone()),
            Ok(RemoteTarget::Custom { model_id, .. }) => Some(model_id.clone()),
            Err(_) => None,
        }
    }

    /// [`Self::model_label`] for an optional remote capture.
    pub(crate) fn model_label_of(remote: Option<&Self>) -> Option<String> {
        remote.and_then(Self::model_label)
    }

    /// The pinned backend for the local API's start reply.
    pub(crate) fn pinned_backend(&self) -> crate::dictation::service::PinnedBackend {
        use crate::dictation::service::PinnedBackend;
        match self.backend {
            RemoteTranscriptionBackend::Console => PinnedBackend::Console,
            RemoteTranscriptionBackend::Custom => PinnedBackend::Custom,
            RemoteTranscriptionBackend::Opencode => PinnedBackend::Opencode,
            RemoteTranscriptionBackend::OpencodeRemote => PinnedBackend::OpencodeRemote,
        }
    }

    /// A pin with no model and no context workers, for tests that only need
    /// the pin's ownership.
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            backend: RemoteTranscriptionBackend::Console,
            target: Err(failure("test capture")),
            context: PendingContext::default(),
            hotwords: None,
        }
    }

    /// Adds canonical screen terms already read for this capture, bounded
    /// with the pinned list. A programmatic capture stays audio-only and
    /// ignores them.
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(crate) fn extend_screen_terms(&mut self, terms: &[String]) {
        if let Some(hotwords) = &mut self.hotwords {
            hotwords.extend_screen(terms);
        }
    }

    /// Converts this recording's bounded context into its one request. An
    /// unusable model fails without waiting for attachments: press-time reads
    /// may already be running and are simply discarded, and no request is
    /// built. A requested attachment that failed never turns into a request
    /// without it.
    pub(crate) fn request(
        self,
        samples: Vec<f32>,
        wait: Duration,
    ) -> Result<RemoteRequest, String> {
        let Self {
            target,
            context,
            hotwords,
            ..
        } = self;
        let target = target?;
        let context = context.finish(wait);
        log_context_metadata(&context);
        request_with_context(target, samples, context, hotwords)
    }
}

pub(crate) fn selected_target(
    backend: RemoteTranscriptionBackend,
    settings: &RemoteTranscriptionSettings,
) -> (Result<RemoteTarget, String>, Option<(RemoteModelApi, bool)>) {
    match backend {
        RemoteTranscriptionBackend::Console => {
            selected_model_target(&settings.console, RemoteTranscriptionBackend::Console)
        }
        RemoteTranscriptionBackend::Opencode => {
            selected_model_target(&settings.opencode, RemoteTranscriptionBackend::Opencode)
        }
        RemoteTranscriptionBackend::OpencodeRemote => {
            let selected = &settings.opencode_remote;
            let api = selected.api;
            let image_input = selected.effective_image_input();
            let base_url = selected.base_url.trim().trim_end_matches('/');
            let provider_key = selected.provider_key.trim();
            let model_id = selected.model_id.trim();
            if base_url.is_empty() || provider_key.is_empty() || model_id.is_empty() {
                return (
                    Err(failure(
                        "choose an OpenCode remote server and model before dictating",
                    )),
                    None,
                );
            }
            let model = RemoteModel {
                provider_key: provider_key.to_owned(),
                provider_name: provider_key.to_owned(),
                model_id: model_id.to_owned(),
                name: model_id.to_owned(),
                api,
                image_input,
                variants: Vec::new(),
                cost: None,
            };
            let variant = (api == RemoteModelApi::Chat)
                .then(|| chosen_variant(&selected.variant))
                .flatten();
            (
                Ok(RemoteTarget::OpencodeRemote {
                    base_url: base_url.to_owned(),
                    model,
                    variant,
                }),
                Some((api, image_input)),
            )
        }
        RemoteTranscriptionBackend::Custom => {
            let selected = &settings.custom;
            let protocol = selected.protocol;
            let image_input = selected.effective_image_input();
            let api = protocol.api();
            if selected.model_id.trim().is_empty() {
                return (
                    Err(failure("choose a custom API model before dictating")),
                    None,
                );
            }
            let variant = protocol
                .is_chat()
                .then(|| chosen_variant(&selected.variant))
                .flatten();
            (
                Ok(RemoteTarget::Custom {
                    protocol,
                    base_url: selected.effective_base_url(),
                    model_id: selected.model_id.trim().to_owned(),
                    variant,
                    extra_body: selected.extra_body.clone(),
                    provider_id: selected.provider_id.clone(),
                }),
                Some((api, image_input)),
            )
        }
    }
}

fn selected_model_target(
    selected: &ConsoleTranscriptionSettings,
    backend: RemoteTranscriptionBackend,
) -> (Result<RemoteTarget, String>, Option<(RemoteModelApi, bool)>) {
    let label = if backend == RemoteTranscriptionBackend::Console {
        "Console"
    } else {
        "OpenCode"
    };
    if selected.provider_key.is_empty() || selected.model_id.is_empty() {
        return (
            Err(failure(format!("choose a {label} model before dictating"))),
            None,
        );
    }
    let api = selected.api;
    let image_input = selected.effective_image_input();
    let model = RemoteModel {
        provider_key: selected.provider_key.clone(),
        provider_name: selected.provider_key.clone(),
        model_id: selected.model_id.clone(),
        name: selected.model_id.clone(),
        api,
        image_input,
        variants: Vec::new(),
        cost: None,
    };
    let variant = (api == RemoteModelApi::Chat)
        .then(|| chosen_variant(&selected.variant))
        .flatten();
    let target = if backend == RemoteTranscriptionBackend::Console {
        RemoteTarget::Console { model, variant }
    } else {
        RemoteTarget::Opencode { model, variant }
    };
    (Ok(target), Some((api, image_input)))
}
