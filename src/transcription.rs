pub(crate) mod app_model_switching;
pub(crate) mod artifacts;
pub(crate) mod auto_languages;
pub(crate) mod background_priority;
#[cfg(target_os = "macos")]
pub(crate) mod benchmark;
pub(crate) mod cjk_spacing;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "windows")
))]
pub(crate) mod cpu_floor;
pub(crate) mod custom_models;
pub(crate) mod definitions;
pub(crate) mod engine;
pub(crate) mod file_transcript;
pub(crate) mod found_models;
pub(crate) mod gguf_header;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(crate) mod gguf_session;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
pub(crate) mod gpu_empty_fallback;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) mod gpu_health;
pub(crate) mod hf_endpoint;
pub(crate) mod hotwords;
pub(crate) mod keyboard_model_switching;
pub(crate) mod languages;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) mod local_transcriber;
pub(crate) mod model_benchmarks;
pub(crate) mod model_details;
pub(crate) mod models;
pub(crate) mod noisy_speech;
pub(crate) mod other_model;
pub(crate) mod pause_segmenter;
pub(crate) mod pieces;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
pub(crate) mod preparation;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(crate) mod prompt_echo;
pub(crate) mod readiness;
pub(crate) mod remote;
pub(crate) mod remote_worker;
pub(crate) mod service;
pub(crate) mod speech_detector;
pub(crate) mod stream;
pub(crate) mod stream_tuning;
pub(crate) mod subtitle_credits;
pub(crate) mod transcript;

/// A local or remote transcription whose result is waited on once by the
/// dictation worker holding it, either the inference worker or the output
/// worker. Implementations consume the pending value so each submission is
/// waited once.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(crate) trait PendingTranscription: Send + 'static {
    fn wait(self: Box<Self>) -> Result<engine::Transcribed, String>;
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
impl PendingTranscription for engine::PendingTranscript {
    fn wait(self: Box<Self>) -> Result<engine::Transcribed, String> {
        (*self).wait()
    }
}

/// A submission that failed before a backend could accept it. It still
/// travels through the ordered output pipeline instead of killing capture.
/// Only Linux builds one; Windows uses its remote capture's pending request.
#[cfg(target_os = "linux")]
pub(crate) struct FailedTranscription(pub String);

#[cfg(target_os = "linux")]
impl PendingTranscription for FailedTranscription {
    fn wait(self: Box<Self>) -> Result<engine::Transcribed, String> {
        Err(self.0)
    }
}

#[cfg(target_os = "macos")]
use color_eyre::eyre::Result;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
use crate::apple_speech::AppleSpeech;
#[cfg(target_os = "macos")]
use crate::parakeet::Parakeet;
#[cfg(not(target_os = "macos"))]
use crate::transcription::models::TranscriptionModelId;
#[cfg(target_os = "macos")]
use crate::transcription::models::{
    ModelRuntime, TranscriptionModelId, TranscriptionSelection, validate,
};
pub use crate::transcription::transcript::Heard;
#[cfg(target_os = "macos")]
pub use crate::transcription::transcript::{Transcript, TranscriptSegment};

/// Silence after a Unified English clip (400 ms at 16 kHz), so the model
/// has the context to emit the final word and its closing punctuation
/// (issue 657: sentences lost their full stop or question mark).
pub(crate) const UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES: usize = 6_400;

/// Where a loaded speech model runs, for `hex status` and Settings.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct SpeechBackend {
    /// The backend that runs it: `cpu`, `vulkan`, `cuda`, `rocm`, `metal`, or
    /// another backend's name.
    pub kind: String,
    /// The device as the backend describes it: "AMD Radeon RX 9060 XT" on a
    /// GPU, or ggml's CPU description (usually the processor name) on the CPU.
    #[serde(default)]
    pub device: String,
    /// This launch runs on the CPU because the GPU crashed twice starting
    /// (Windows' `gpu-start.pending`, #662).
    #[serde(default)]
    pub crash_fallback: bool,
}

#[cfg(target_os = "macos")]
pub enum Transcriber {
    Gguf(Box<Parakeet>),
    AppleSpeech(AppleSpeech),
}

#[cfg(target_os = "macos")]
#[derive(Default)]
pub struct WarmTranscriber {
    active: Option<Transcriber>,
}

#[cfg(target_os = "macos")]
impl Transcriber {
    pub fn load() -> Result<Self> {
        let (_, selection) = crate::app_settings::transcription_selection();
        Self::load_selection(&selection)
    }

    pub fn load_selection(selection: &TranscriptionSelection) -> Result<Self> {
        match validate(selection)?.runtime {
            ModelRuntime::Gguf(_) => Parakeet::load_selection(selection)
                .map(Box::new)
                .map(Self::Gguf),
            ModelRuntime::AppleSpeech => AppleSpeech::load(selection).map(Self::AppleSpeech),
        }
    }

    pub fn matches_selection(&self, selection: &TranscriptionSelection) -> bool {
        match self {
            Self::Gguf(model) => model.matches_selection(selection),
            Self::AppleSpeech(model) => model.matches_selection(selection),
        }
    }

    /// Brings an idle GGUF model's weights back before audio arrives (see
    /// [`Parakeet::prewarm`]). Apple Speech has no weights of Hex's to warm.
    pub fn prewarm(&mut self) -> Result<()> {
        match self {
            Self::Gguf(model) => model.prewarm(),
            Self::AppleSpeech(_) => Ok(()),
        }
    }

    /// Transcribe normalized 16 kHz audio. Backend padding is applied once here,
    /// before GGUF chunking or any hex retranscription.
    pub fn transcribe(&mut self, samples: Vec<f32>) -> Result<String> {
        self.transcribe_with_language(samples)
            .map(|heard| heard.text)
    }

    /// [`Self::transcribe`] with the language the model reported hearing;
    /// Apple Speech reports none.
    pub fn transcribe_with_language(&mut self, mut samples: Vec<f32>) -> Result<Heard> {
        match self {
            Self::Gguf(model) => {
                pad_gguf_samples(&mut samples, model.model_id());
                model.transcribe_with_language(&samples)
            }
            Self::AppleSpeech(model) => model.transcribe(&samples).map(|result| result.text.into()),
        }
    }

    /// Transcribe one normalized segment with the same input preparation as
    /// plain dictation. The caller retains ownership of segment offsets.
    pub fn transcribe_segments(&mut self, mut samples: Vec<f32>) -> Result<Transcript> {
        match self {
            Self::Gguf(model) => {
                pad_gguf_samples(&mut samples, model.model_id());
                model.transcribe_segments(&samples)
            }
            Self::AppleSpeech(model) => model.transcribe(&samples),
        }
    }

    /// [`Self::transcribe_segments`] in `language` for this run only. Apple
    /// Speech keeps the locale it was loaded with.
    pub fn transcribe_segments_in(
        &mut self,
        mut samples: Vec<f32>,
        language: &str,
    ) -> Result<Transcript> {
        match self {
            Self::Gguf(model) => {
                pad_gguf_samples(&mut samples, model.model_id());
                model.transcribe_segments_in(&samples, language)
            }
            Self::AppleSpeech(model) => model.transcribe(&samples),
        }
    }

    /// A complete clip with its native timings, padded exactly as
    /// [`Self::transcribe`] pads it so the text matches an untimed request.
    pub fn transcribe_timed(&mut self, mut samples: Vec<f32>) -> Result<Transcript> {
        match self {
            Self::Gguf(model) => {
                pad_gguf_samples(&mut samples, model.model_id());
                model.transcribe_timed(&samples)
            }
            // Apple Speech segments the whole clip itself.
            Self::AppleSpeech(model) => model.transcribe(&samples),
        }
    }

    /// The finest native timings this backend gives: Apple Speech segments,
    /// and a GGUF model what its metadata advertises.
    pub fn timestamps(&self) -> crate::transcription::transcript::TimestampLevel {
        match self {
            Self::Gguf(model) => model.timestamps(),
            Self::AppleSpeech(_) => crate::transcription::transcript::TimestampLevel::Segment,
        }
    }
}

/// Pads a GGUF clip as dictation prepares it on every OS: the backend's
/// minimum duration, then the model's trailing silence. Applied after any
/// pause cut, so a trailing pause cannot trim that silence.
pub(crate) fn pad_gguf_samples(samples: &mut Vec<f32>, model: Option<TranscriptionModelId>) {
    crate::dictation::pad_for_parakeet(samples);
    samples.resize(samples.len() + trailing_silence_samples(model), 0.0);
}

/// Silence a clip of `model` gets after its audio, whole clip or stream.
pub(crate) fn trailing_silence_samples(model: Option<TranscriptionModelId>) -> usize {
    if model == Some(TranscriptionModelId::ParakeetUnifiedEnglish) {
        UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES
    } else {
        0
    }
}

/// Whether a live stream of `model` must end its text with closing sentence
/// punctuation before it is trusted: Unified English's chunked decode drops
/// the mark its whole-clip run keeps (issue 1933).
pub(crate) fn requires_closing_mark(model: Option<TranscriptionModelId>) -> bool {
    model == Some(TranscriptionModelId::ParakeetUnifiedEnglish)
}

#[cfg(target_os = "macos")]
impl WarmTranscriber {
    /// A warm transcriber already serving `model`, for opt-in harnesses.
    #[cfg(test)]
    pub(crate) fn serving(model: Transcriber) -> Self {
        Self {
            active: Some(model),
        }
    }

    pub fn load() -> Result<Self> {
        Ok(Self {
            active: Some(Transcriber::load()?),
        })
    }

    pub(crate) fn model_id(&self) -> Option<TranscriptionModelId> {
        match &self.active {
            Some(Transcriber::Gguf(model)) => model.model_id(),
            Some(Transcriber::AppleSpeech(_)) => Some(TranscriptionModelId::AppleSpeech),
            None => None,
        }
    }

    /// The selection of the warm model when it is a GGUF model.
    pub(crate) fn gguf_selection(&self) -> Option<&TranscriptionSelection> {
        match &self.active {
            Some(Transcriber::Gguf(model)) => model.selection(),
            _ => None,
        }
    }

    /// Silence a live stream of the warm model hears before it finalizes,
    /// the same trailing silence its whole-clip runs get.
    pub(crate) fn stream_trailing_silence(&self) -> usize {
        match &self.active {
            Some(Transcriber::Gguf(model)) => trailing_silence_samples(model.model_id()),
            _ => 0,
        }
    }

    /// Whether a live stream of the warm model must end its text with closing
    /// sentence punctuation before it is trusted, as Unified English's does
    /// (issue 1933).
    pub(crate) fn stream_requires_closing_mark(&self) -> bool {
        match &self.active {
            Some(Transcriber::Gguf(model)) => requires_closing_mark(model.model_id()),
            _ => false,
        }
    }

    /// Whether the warm model streams with Parakeet's buffered chunk menus,
    /// whose first-word timestamp lags its audio.
    pub(crate) fn streams_buffered_parakeet(&mut self) -> bool {
        match &mut self.active {
            Some(Transcriber::Gguf(model)) => model.streams_buffered_parakeet(),
            _ => false,
        }
    }

    /// Stream options of the warm model, when it can stream on its device.
    pub(crate) fn stream_options(&self) -> Option<&transcribe_cpp::StreamOptions> {
        match &self.active {
            Some(Transcriber::Gguf(model)) => model.stream_options(),
            _ => None,
        }
    }

    /// Whether the warm model's family can stream on some device.
    pub(crate) fn supports_streaming(&self) -> bool {
        match &self.active {
            Some(Transcriber::Gguf(model)) => model.supports_streaming(),
            _ => false,
        }
    }

    /// Re-probes the live stream when Labs › Faster live text or an env
    /// override changed, so the next capture streams with it.
    pub(crate) fn refresh_stream(&mut self) {
        if let Some(Transcriber::Gguf(model)) = &mut self.active {
            model.refresh_stream();
        }
    }

    pub(crate) fn with_stream<R>(
        &mut self,
        stream_options: &transcribe_cpp::StreamOptions,
        cancel: &transcribe_cpp::CancelToken,
        drive: impl FnOnce(&mut transcribe_cpp::Stream<'_>) -> R,
    ) -> transcribe_cpp::Result<R> {
        match &mut self.active {
            Some(Transcriber::Gguf(model)) => model.with_stream(stream_options, cancel, drive),
            _ => Err(transcribe_cpp::Error::NotImplemented(
                "the active transcriber cannot stream".into(),
            )),
        }
    }

    /// Brings the loaded model's weights back before a dictation's audio
    /// arrives (see [`Transcriber::prewarm`]); nothing loaded, nothing to warm.
    pub(crate) fn prewarm(&mut self) -> Result<()> {
        self.active.as_mut().map_or(Ok(()), Transcriber::prewarm)
    }

    /// The loaded model, without switching or loading one.
    pub(crate) fn active(&mut self) -> Option<&mut Transcriber> {
        self.active.as_mut()
    }

    pub fn activate(&mut self, selection: &TranscriptionSelection) -> Result<&mut Transcriber> {
        if !self
            .active
            .as_ref()
            .is_some_and(|model| model.matches_selection(selection))
        {
            let candidate = Transcriber::load_selection(selection)?;
            self.active = Some(candidate);
        }
        Ok(self
            .active
            .as_mut()
            .expect("activated transcriber must be available"))
    }
}

#[cfg(all(test, target_os = "macos"))]
mod apple_speech_tests {
    use super::Transcript;

    #[test]
    fn apple_bridge_transcript_uses_the_canonical_wire_shape() {
        let transcript: Transcript = serde_json::from_str(
            r#"{"text":"hello","segments":[{"startMs":10,"endMs":40,"text":"hello"}]}"#,
        )
        .unwrap();

        assert_eq!(transcript.text, "hello");
        assert_eq!(transcript.segments.len(), 1);
        assert_eq!(transcript.segments[0].start_ms, 10);
        assert_eq!(transcript.segments[0].end_ms, 40);
    }
}

#[cfg(test)]
mod padding_tests {
    use super::{UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES, pad_gguf_samples};
    use crate::transcription::models::TranscriptionModelId;

    #[test]
    fn unified_english_gets_trailing_silence_for_final_token_context() {
        let mut samples = vec![0.5; 32_000];

        pad_gguf_samples(
            &mut samples,
            Some(TranscriptionModelId::ParakeetUnifiedEnglish),
        );

        assert_eq!(
            samples.len(),
            32_000 + UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES
        );
        assert!(samples[..32_000].iter().all(|sample| *sample == 0.5));
        assert!(samples[32_000..].iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn other_gguf_models_do_not_get_trailing_silence() {
        let mut samples = vec![0.5; 32_000];

        pad_gguf_samples(&mut samples, Some(TranscriptionModelId::ParakeetV2));

        assert_eq!(samples.len(), 32_000);
    }

    #[test]
    fn short_unified_input_is_minimum_padded_before_trailing_context() {
        let mut samples = vec![0.5; 1_600];
        pad_gguf_samples(
            &mut samples,
            Some(TranscriptionModelId::ParakeetUnifiedEnglish),
        );

        // The 400 ms context is additional to the 1.5 s minimum, not part of it.
        assert_eq!(
            samples.len(),
            24_000 + UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES
        );
        assert!(samples[..1_600].iter().all(|sample| *sample == 0.5));
        assert!(samples[1_600..].iter().all(|sample| *sample == 0.0));
    }
}

#[cfg(test)]
mod closing_mark_tests {
    use super::requires_closing_mark;
    use crate::transcription::models::{CustomModelId, TranscriptionModelId};

    #[test]
    fn only_unified_english_streams_require_a_closing_mark() {
        assert!(requires_closing_mark(Some(
            TranscriptionModelId::ParakeetUnifiedEnglish
        )));
        assert!(!requires_closing_mark(None));
        assert!(!requires_closing_mark(Some(
            TranscriptionModelId::ParakeetV2
        )));
        assert!(!requires_closing_mark(Some(TranscriptionModelId::Custom(
            CustomModelId::parse("custom-0123456789abcdef").expect("16 hex digits")
        ))));
    }
}
