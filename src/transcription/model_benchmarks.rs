//! Where each catalog model's error rate comes from, as Labs › Benchmark
//! details shows it, and whether two figures may be compared.

use super::models::{ModelDefinition, TranscriptionModelId, choices_for_runtime};

/// The error measure a benchmark reports; lower is better for both.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorMetric {
    /// Word error rate.
    Wer,
    /// Character error rate, for languages written without spaces.
    Cer,
}

impl ErrorMetric {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Wer => "WER",
            Self::Cer => "CER",
        }
    }
}

/// Where one model's error rate comes from, as Labs › Model test details
/// shows it. Every `None` is something the source did not record and the
/// picker says is unknown; nothing is guessed. Speed figures (`realtime`)
/// have no record: they are upstream figures whose hardware and method are
/// unknown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BenchmarkRecord {
    pub metric: ErrorMetric,
    /// In percent.
    pub value: f64,
    /// The language code the benchmark measured.
    pub language: &'static str,
    /// The dataset and its split, such as "FLEURS test".
    pub dataset: Option<&'static str>,
    /// Plain text naming where the figure comes from.
    pub source: Option<&'static str>,
    /// The source record's revision; not an inference run.
    pub source_revision: Option<&'static str>,
    pub utterances: Option<u32>,
    pub batch_size: Option<u32>,
    /// Whether the run asked for timestamps.
    pub timestamps: Option<bool>,
    pub hardware: Option<&'static str>,
}

impl BenchmarkRecord {
    /// A record whose source, dataset, and conditions were not recorded.
    const fn unrecorded(metric: ErrorMetric, value: f64, language: &'static str) -> Self {
        Self {
            metric,
            value,
            language,
            dataset: None,
            source: None,
            source_revision: None,
            utterances: None,
            batch_size: None,
            timestamps: None,
            hardware: None,
        }
    }

    /// The raw figure: `7.57% CER`.
    pub fn rate_label(&self) -> String {
        format!("{:.2}% {}", self.value, self.metric.label())
    }

    /// Whether the two figures measure the same thing on the same data, so
    /// one may be called better than the other. An unknown dataset matches
    /// nothing.
    pub fn comparable(&self, other: &Self) -> bool {
        self.metric == other.metric
            && self.language == other.language
            && self.dataset.is_some()
            && self.dataset == other.dataset
    }
}

/// The transcription runtime's structured records for its Mandarin FLEURS
/// runs, both legacy-published with no engine revision: the original run
/// IDs and scoring or artifact revisions are unknown. The catalog's
/// `word_error_rate` keeps the narrative figures (7.64 and 10.11) as
/// alternate legacy values; cards with the Lab on show these instead.
const MANDARIN_FLEURS_SOURCE: &str = "transcribe.cpp benchmark record, legacy-published";
const MANDARIN_FLEURS_REVISION: &str = "7045d1c";

const QWEN3_ASR_RECORD: BenchmarkRecord = BenchmarkRecord {
    metric: ErrorMetric::Cer,
    value: 7.57,
    language: "zh",
    dataset: Some("FLEURS test"),
    source: Some(MANDARIN_FLEURS_SOURCE),
    source_revision: Some(MANDARIN_FLEURS_REVISION),
    utterances: Some(945),
    batch_size: Some(8),
    timestamps: Some(false),
    hardware: None,
};
const QWEN3_ASR_1_7B_RECORD: BenchmarkRecord = BenchmarkRecord {
    value: 7.14,
    ..QWEN3_ASR_RECORD
};
const QWENCLEO_RECORD: BenchmarkRecord = BenchmarkRecord {
    dataset: Some("Author's Egyptian Arabic test"),
    source: Some("The model author's own evaluation"),
    utterances: Some(3_699),
    ..BenchmarkRecord::unrecorded(ErrorMetric::Wer, 19.85, "ar")
};

/// Hex's own run of transcribe.cpp's WER harness (`scripts/wer/run.py` and
/// `score.py`, language `he`, greedy, no timestamps) over the full FLEURS
/// Hebrew test split on apollo. Stock Whisper large-v3-turbo scored 29.69%
/// on the same run, so the fine-tune makes 38% fewer word errors; the
/// reporter of #752 measured 18.46% against 29.51% (37%) on an RTX 3090.
const IVRIT_WHISPER_RECORD: BenchmarkRecord = BenchmarkRecord {
    metric: ErrorMetric::Wer,
    value: 18.45,
    language: "he",
    dataset: Some("FLEURS test"),
    source: Some("Hex's run of the transcribe.cpp WER harness"),
    source_revision: Some("7045d1c"),
    utterances: Some(792),
    batch_size: Some(1),
    timestamps: Some(false),
    hardware: Some("Radeon 8060S (Vulkan)"),
};

/// transcribe.cpp's published conversion benchmark for the Q8_0 file
/// (handy-computer/parakeet-ultra-gguf's card): LibriSpeech test-clean in
/// full, batch 8, no timestamps, the `en` hint, decoded on CUDA at
/// transcribe.cpp 021aa17d. The benchmark artifact's digest and the scorer
/// versions are unrecorded; not measured in Hex.
const PARAKEET_ULTRA_RECORD: BenchmarkRecord = BenchmarkRecord {
    metric: ErrorMetric::Wer,
    value: 1.80,
    language: "en",
    dataset: Some("LibriSpeech test-clean"),
    source: Some("transcribe.cpp's published conversion benchmark"),
    source_revision: Some("021aa17d"),
    utterances: Some(2_620),
    batch_size: Some(8),
    timestamps: Some(false),
    hardware: Some("CUDA"),
};

/// transcribe.cpp's published conversion benchmark for the Q8_0 file
/// (`catalog/orukeet.json`, handy-computer/orukeet-gguf's card): LibriSpeech
/// test-clean in full, batch 8, no timestamps, the `en` hint, decoded on CUDA
/// at transcribe.cpp 37273409. The benchmark file's digest and the scorer
/// versions are unrecorded; not measured in Hex.
const ORUKEET_RECORD: BenchmarkRecord = BenchmarkRecord {
    metric: ErrorMetric::Wer,
    value: 1.86,
    language: "en",
    dataset: Some("LibriSpeech test-clean"),
    source: Some("transcribe.cpp's published conversion benchmark"),
    source_revision: Some("37273409"),
    utterances: Some(2_620),
    batch_size: Some(8),
    timestamps: Some(false),
    hardware: Some("CUDA"),
};

/// Hex's run of the same harness over LibriSpeech test-clean with the
/// `en-US` prompt on apollo. Its FLEURS test runs scored 7.91% English and
/// 10.39% German with the language set, 8.77% and 10.46% with Auto.
const NEMOTRON_3_5_ASR_RECORD: BenchmarkRecord = BenchmarkRecord {
    metric: ErrorMetric::Wer,
    value: 3.05,
    language: "en",
    dataset: Some("LibriSpeech test-clean"),
    source: Some("Hex's run of the transcribe.cpp WER harness"),
    source_revision: Some("7045d1c"),
    utterances: Some(2_620),
    batch_size: Some(1),
    timestamps: Some(false),
    hardware: Some("Radeon 8060S (Vulkan)"),
};

/// Hex's run of the same harness over the full FLEURS Russian test split
/// on apollo (#952). Parakeet v3 scored 6.52% and Whisper large-v3-turbo
/// (with `ru`) 5.36% on the same run; transcribe.cpp publishes 5.35%.
const GIGAAM_V3_RECORD: BenchmarkRecord = BenchmarkRecord {
    metric: ErrorMetric::Wer,
    value: 5.37,
    language: "ru",
    dataset: Some("FLEURS test"),
    source: Some("Hex's run of the transcribe.cpp WER harness"),
    source_revision: Some("7045d1c"),
    utterances: Some(775),
    batch_size: Some(1),
    timestamps: Some(false),
    hardware: Some("Radeon 8060S (Vulkan)"),
};

/// Hex's run of the same harness over the full FLEURS Norwegian (Bokmål)
/// test split on apollo, with the `no` hint (#1150). On the same run Whisper
/// large-v3-turbo scored 8.94%, NB-Whisper's distilled turbo beta 8.65%,
/// its Medium converted to Q8_0 6.75%, and its Large (Q8_0, twice the size
/// and half the speed) 5.62%.
const NB_WHISPER_MEDIUM_RECORD: BenchmarkRecord = BenchmarkRecord {
    value: 6.68,
    language: "no",
    utterances: Some(357),
    ..GIGAAM_V3_RECORD
};

/// KBLab's model card figure for KB-Whisper Medium on the FLEURS Swedish
/// test, for the default (`standard`) stage-2 checkpoint. The pinned GGML
/// files date from the repository's 2025-02 weights and were carried
/// unchanged into its later `strict` branch, so they are these weights; the
/// card records no utterance count, dataset revision, batch, hardware, or
/// scorer, and Hex has not run it. The card's CommonVoice (5.4%) and NST
/// (5.8%) figures are other Swedish datasets, not another language set.
const KB_WHISPER_MEDIUM_RECORD: BenchmarkRecord = BenchmarkRecord {
    dataset: Some("FLEURS test"),
    source: Some("The model card's own figure for its default checkpoint"),
    ..BenchmarkRecord::unrecorded(ErrorMetric::Wer, 6.6, "sv")
};

/// Hex's run of the same harness over the full FLEURS English test split on
/// apollo (#1252). On the same run Parakeet Unified English scored 4.01%,
/// Whisper large-v3-turbo 4.38%, Parakeet v3 4.88%, and Cohere 5.08%; in
/// French, German, Spanish, Portuguese, and Italian Granite trailed Parakeet
/// v3 (7.08, 5.51, 4.69, 8.21, and 4.24% against 5.35, 5.17, 3.78, 4.91, and
/// 3.06%), and in Japanese it tied Whisper turbo (5.04% CER against 5.02%).
/// transcribe.cpp's published conversion benchmark for the Q8_0 file
/// (`catalog/cohere-transcribe-2.0.json`, handy-computer/cohere-transcribe-2.0-gguf):
/// LibriSpeech test-clean in full, batch 8, no timestamps, the `en` hint,
/// decoded on CUDA at transcribe.cpp 4a4e08f9 (FLEURS Q8_0 14-language mean
/// 4.31%, English 3.27%). Not measured in Hex.
const COHERE_TRANSCRIBE_2_RECORD: BenchmarkRecord = BenchmarkRecord {
    metric: ErrorMetric::Wer,
    value: 1.37,
    language: "en",
    dataset: Some("LibriSpeech test-clean"),
    source: Some("transcribe.cpp's published conversion benchmark"),
    source_revision: Some("4a4e08f9"),
    utterances: Some(2_620),
    batch_size: Some(8),
    timestamps: Some(false),
    hardware: Some("CUDA"),
};

/// transcribe.cpp's published conversion benchmark for the Q8_0 file
/// (`catalog/cohere-transcribe-2.0-nano.json`,
/// handy-computer/cohere-transcribe-2.0-nano-gguf): LibriSpeech test-clean in
/// full, batch 8, no timestamps, the `en` hint, decoded on CUDA at
/// transcribe.cpp 4a4e08f9 (FLEURS Q8_0 14-language mean 5.67%, English 4.05%).
/// Not measured in Hex.
const COHERE_TRANSCRIBE_2_NANO_RECORD: BenchmarkRecord = BenchmarkRecord {
    value: 1.59,
    ..COHERE_TRANSCRIBE_2_RECORD
};

/// The KoASR Nano 450M model card's figure for v5.1.3 on the full FLEURS
/// Korean (`ko_kr`) test split, decoded in BF16 on an NVIDIA L4 (#4463). The
/// model trained on FLEURS Korean's train split, so this test is in-domain.
/// The card records no batch, timestamps, or scorer, and Hex has not run it
/// or the Q8_0 file it downloads.
const KOASR_NANO_RECORD: BenchmarkRecord = BenchmarkRecord {
    dataset: Some("FLEURS test"),
    source: Some("The model card's own figure"),
    source_revision: Some("f052263e"),
    utterances: Some(382),
    hardware: Some("NVIDIA L4 (BF16)"),
    ..BenchmarkRecord::unrecorded(ErrorMetric::Cer, 4.33, "ko")
};

const GRANITE_SPEECH_5_RECORD: BenchmarkRecord = BenchmarkRecord {
    value: 4.77,
    language: "en",
    utterances: Some(647),
    ..GIGAAM_V3_RECORD
};

/// `model`'s benchmark record, or `None` when the system manages the model
/// and publishes no figure (Apple Speech) or its card publishes no single
/// comparable figure (Fluid Speech Pro).
pub fn benchmark(model: &ModelDefinition) -> Option<BenchmarkRecord> {
    match model.id {
        TranscriptionModelId::Qwen3Asr06B => Some(QWEN3_ASR_RECORD),
        TranscriptionModelId::Qwen3Asr17B => Some(QWEN3_ASR_1_7B_RECORD),
        TranscriptionModelId::QwenCleoAsr17B => Some(QWENCLEO_RECORD),
        TranscriptionModelId::IvritWhisperLargeV3Turbo => Some(IVRIT_WHISPER_RECORD),
        TranscriptionModelId::ParakeetUltra => Some(PARAKEET_ULTRA_RECORD),
        TranscriptionModelId::Orukeet => Some(ORUKEET_RECORD),
        TranscriptionModelId::Nemotron35Asr => Some(NEMOTRON_3_5_ASR_RECORD),
        TranscriptionModelId::GigaAmV3 => Some(GIGAAM_V3_RECORD),
        TranscriptionModelId::NbWhisperMedium => Some(NB_WHISPER_MEDIUM_RECORD),
        TranscriptionModelId::KbWhisperMedium => Some(KB_WHISPER_MEDIUM_RECORD),
        TranscriptionModelId::CohereTranscribe2 => Some(COHERE_TRANSCRIBE_2_RECORD),
        TranscriptionModelId::CohereTranscribe2Nano => Some(COHERE_TRANSCRIBE_2_NANO_RECORD),
        TranscriptionModelId::KoAsrNano450M => Some(KOASR_NANO_RECORD),
        TranscriptionModelId::GraniteSpeech5 => Some(GRANITE_SPEECH_5_RECORD),
        // The catalog's English figures: their dataset, source, and
        // conditions were not recorded.
        _ => model
            .word_error_rate
            .map(|rate| BenchmarkRecord::unrecorded(ErrorMetric::Wer, rate, "en")),
    }
}

/// Whether `model` may keep a "Most accurate" badge for `language` with
/// Labs › Model test details on: it has a record, and every other
/// recommended model for the language that has one is comparable to it.
pub(crate) fn most_accurate_is_comparable(model: &ModelDefinition, language: &str) -> bool {
    let Some(record) = benchmark(model) else {
        return false;
    };
    record.dataset.is_some()
        && choices_for_runtime(language)
            .iter()
            .filter(|choice| choice.model.id != model.id)
            .filter_map(|choice| benchmark(&choice.model))
            .all(|other| record.comparable(&other))
}
