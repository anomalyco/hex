//! The engine's model as the GGUF transcriber that local API hosts and
//! background work run on, without loading or switching it.

use color_eyre::eyre::Result;

use super::Model;

/// A model the engine can hold: the GGUF transcriber on macOS, the one local
/// GGUF model on Linux and Windows.
#[cfg(target_os = "macos")]
pub(crate) type HeldModel = crate::transcription::Transcriber;
#[cfg(not(target_os = "macos"))]
pub(crate) type HeldModel = crate::transcription::local_transcriber::LocalTranscriber;

/// The engine's model when it is the GGUF `selection`, never loading or
/// switching one.
pub(crate) fn held<'a>(
    model: &'a mut Model,
    selection: &crate::transcription::models::TranscriptionSelection,
) -> Option<&'a mut HeldModel> {
    #[cfg(target_os = "macos")]
    let model = model
        .active()
        .filter(|model| matches!(model, crate::transcription::Transcriber::Gguf(_)))?;
    model.matches_selection(selection).then_some(model)
}

/// Transcribes a complete 16 kHz clip with a held model, padded as a
/// dictation's clip is.
pub(crate) fn transcribe_clip(model: &mut HeldModel, samples: Vec<f32>) -> Result<String> {
    #[cfg(target_os = "macos")]
    return model.transcribe(samples);
    #[cfg(not(target_os = "macos"))]
    model.transcribe_clip(samples)
}

/// Transcribes a complete 16 kHz clip with a held model and its own native
/// timings, never estimated ones.
pub(crate) fn transcribe_clip_timed(
    model: &mut HeldModel,
    samples: Vec<f32>,
) -> Result<crate::transcription::transcript::Transcript, String> {
    model
        .transcribe_timed(samples)
        .map_err(|error| format!("{error:#}"))
}

/// The finest native timings a held model gives. Dictation never asks; the
/// local API answers `422` for a level the model cannot produce.
pub(crate) fn timestamp_level(
    model: &HeldModel,
) -> crate::transcription::transcript::TimestampLevel {
    model.timestamps()
}
