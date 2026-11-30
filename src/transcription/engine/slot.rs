use crate::transcription::SpeechBackend;
use crate::transcription::models::{
    TranscriptionModelId, TranscriptionSelection, definition, validate,
};

use super::Model;

/// The engine worker's model slot. Every state carries exactly the metadata
/// valid for it, so a loaded model, a parked selection, a reload failure, and
/// streaming capability can never disagree.
pub(super) enum ModelSlot {
    /// A model is loaded on the worker thread.
    Loaded(Box<Model>),
    /// Unloaded for idleness (Labs › Free memory when idle) or about to reload
    /// in place: still counts as held so callers never load a second copy, and
    /// reloads before the next command that needs it.
    Parked {
        selection: TranscriptionSelection,
        streams: bool,
        model_streams: bool,
    },
    /// Reloading `selection` failed: retried on the next command that needs
    /// it, never claims to stream, and does not count as held.
    ReloadFailed {
        selection: TranscriptionSelection,
        error: String,
    },
}

impl ModelSlot {
    pub(super) fn loaded(model: Model) -> Self {
        Self::Loaded(Box::new(model))
    }

    pub(super) fn parked(selection: TranscriptionSelection) -> Self {
        let streams = validate(&selection).is_ok_and(|model| model.streams);
        // Nothing has read an imported model's GGUF yet, so it is not blamed.
        let model_streams = defined_to_stream(selection.model);
        Self::Parked {
            selection,
            streams,
            model_streams,
        }
    }

    pub(super) fn model(&self) -> Option<&Model> {
        match self {
            Self::Loaded(model) => Some(model.as_ref()),
            Self::Parked { .. } | Self::ReloadFailed { .. } => None,
        }
    }

    pub(super) fn model_mut(&mut self) -> Option<&mut Model> {
        match self {
            Self::Loaded(model) => Some(model.as_mut()),
            Self::Parked { .. } | Self::ReloadFailed { .. } => None,
        }
    }

    /// Unloads a loaded GGUF model, freeing its memory while remembering its
    /// selection and streaming capability to reload. Apple Speech stays loaded
    /// because it holds no model weights of Hex's.
    pub(super) fn park(&mut self) -> Option<TranscriptionSelection> {
        let Self::Loaded(model) = self else {
            return None;
        };
        let selection = model.gguf_selection()?.clone();
        let streams = model.stream_options().is_some();
        let model_streams = streams_somewhere(model, &selection);
        *self = Self::Parked {
            selection: selection.clone(),
            streams,
            model_streams,
        };
        Some(selection)
    }

    /// The selection to reload when the slot has no loaded model.
    pub(super) fn reload_target(&self) -> Option<TranscriptionSelection> {
        match self {
            Self::Parked { selection, .. } | Self::ReloadFailed { selection, .. } => {
                Some(selection.clone())
            }
            Self::Loaded(_) => None,
        }
    }

    pub(super) fn reload_error(&self) -> Option<&str> {
        match self {
            Self::ReloadFailed { error, .. } => Some(error.as_str()),
            Self::Loaded(_) | Self::Parked { .. } => None,
        }
    }

    pub(super) fn snapshot(&self) -> HeldState {
        match self {
            Self::Loaded(model) => {
                #[cfg(not(target_os = "macos"))]
                let backend = Some(model.backend().clone());
                #[cfg(target_os = "macos")]
                let backend = None;
                let selection = model.gguf_selection().cloned();
                let model_streams = selection
                    .as_ref()
                    .is_some_and(|selection| streams_somewhere(model, selection));
                HeldState::Loaded {
                    selection,
                    backend,
                    streams: model.stream_options().is_some(),
                    model_streams,
                }
            }
            Self::Parked {
                selection,
                streams,
                model_streams,
            } => HeldState::Parked {
                selection: selection.clone(),
                streams: *streams,
                model_streams: *model_streams,
            },
            Self::ReloadFailed { .. } => HeldState::Empty,
        }
    }
}

/// Whether `model`'s catalog entry lets it stream. An imported model's entry
/// never claims to, but its GGUF decides once it loads, so it counts here.
fn defined_to_stream(model: TranscriptionModelId) -> bool {
    matches!(model, TranscriptionModelId::Custom(_)) || definition(model).streams
}

/// Whether a loaded model can stream on some device: its catalog entry allows
/// it and its GGUF's family streams (Qwen3-ASR's does not, issue 3121).
pub(super) fn streams_somewhere(model: &Model, selection: &TranscriptionSelection) -> bool {
    defined_to_stream(selection.model) && model.supports_streaming()
}

/// What callers outside the engine thread can observe about the worker's
/// model slot: one snapshot so selection, backend, and streaming capability
/// never drift apart.
#[derive(Clone, Default)]
pub(super) enum HeldState {
    #[default]
    Empty,
    Loaded {
        selection: Option<TranscriptionSelection>,
        backend: Option<SpeechBackend>,
        /// Whether a stream can open on the device it loaded on.
        streams: bool,
        /// Whether the model streams on some device: `false` names the model,
        /// not the device, as the reason it doesn't stream.
        model_streams: bool,
    },
    /// Unloaded for idleness (Labs › Free memory when idle): still counts as
    /// held so callers never load a second copy, and reports no live device.
    Parked {
        selection: TranscriptionSelection,
        streams: bool,
        model_streams: bool,
    },
}

impl HeldState {
    pub(super) fn streams(&self) -> bool {
        match self {
            Self::Loaded { streams, .. } | Self::Parked { streams, .. } => *streams,
            Self::Empty => false,
        }
    }

    pub(super) fn holds(&self, selection: &TranscriptionSelection) -> bool {
        match self {
            Self::Loaded {
                selection: Some(held),
                ..
            }
            | Self::Parked {
                selection: held, ..
            } => held == selection,
            Self::Empty
            | Self::Loaded {
                selection: None, ..
            } => false,
        }
    }

    pub(super) fn selection(&self) -> Option<TranscriptionSelection> {
        match self {
            Self::Loaded { selection, .. } => selection.clone(),
            Self::Parked { selection, .. } => Some(selection.clone()),
            Self::Empty => None,
        }
    }

    /// Whether a dictation with no live words to show should skip the held
    /// model's stream. Unified English's stream must end in a closing mark to
    /// be trusted, most don't, and the whole clip then runs after the stream's
    /// own finalize, so decoding the clip once is faster (issue 1933).
    pub(super) fn skips_stream_without_live_text(&self) -> bool {
        crate::transcription::requires_closing_mark(self.selection().map(|held| held.model))
    }

    pub(super) fn backend(&self) -> Option<SpeechBackend> {
        match self {
            Self::Loaded { backend, .. } => backend.clone(),
            Self::Empty | Self::Parked { .. } => None,
        }
    }

    /// Why a live stream cannot open for a capture, when it can't: the
    /// model itself doesn't stream (its catalog entry, or once loaded its
    /// GGUF's family), or it streams in principle but not on the device it
    /// loaded on (a CPU, or a GPU whose stream probe failed). `None` when a
    /// stream can open.
    pub(super) fn stream_refusal(&self) -> Option<&'static str> {
        if self.streams() {
            return None;
        }
        let model_streams = match self {
            Self::Loaded {
                selection: Some(_),
                model_streams,
                ..
            }
            | Self::Parked { model_streams, .. } => *model_streams,
            Self::Empty
            | Self::Loaded {
                selection: None, ..
            } => return Some("no streaming speech model is loaded"),
        };
        if model_streams {
            Some(
                "the speech model isn't streaming on this device (a CPU, or a GPU that could not start streaming)",
            )
        } else {
            Some("the selected speech model doesn't stream")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parked_counts_as_held_while_reload_failed_does_not_and_clears_streaming() {
        let streaming = TranscriptionSelection {
            model: TranscriptionModelId::ParakeetUnifiedEnglish,
            language: "en".into(),
        };
        let parked = ModelSlot::parked(streaming.clone()).snapshot();
        assert!(parked.holds(&streaming));
        assert_eq!(parked.selection(), Some(streaming.clone()));
        assert!(parked.backend().is_none());
        assert!(parked.streams());
        assert_eq!(parked.stream_refusal(), None);

        let failed = ModelSlot::ReloadFailed {
            selection: streaming.clone(),
            error: "boom".into(),
        }
        .snapshot();
        assert!(
            !failed.holds(&streaming),
            "a failed reload must not claim to hold the model"
        );
        assert_eq!(failed.selection(), None);
        assert!(failed.backend().is_none());
        assert!(
            !failed.streams(),
            "a failed reload must never keep stale streaming capability"
        );
        assert_eq!(
            failed.stream_refusal(),
            Some("no streaming speech model is loaded")
        );
    }

    #[test]
    fn non_streaming_parked_model_refuses_streams_naming_the_model() {
        let non_streaming = TranscriptionSelection {
            model: TranscriptionModelId::ParakeetV3,
            language: "en".into(),
        };
        let parked = ModelSlot::parked(non_streaming.clone()).snapshot();
        assert!(parked.holds(&non_streaming));
        assert!(!parked.streams());
        assert_eq!(
            parked.stream_refusal(),
            Some("the selected speech model doesn't stream")
        );
    }
}
