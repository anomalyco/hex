//! Schema-selected live cleanup on the existing single warm tagger thread.
use std::{path::Path, sync::Arc};

use super::super::guard::ProtectedTerms;
#[cfg(not(test))]
use super::super::{stage::Skip, tagger};
use super::{atoms::Atoms, pipeline, post, runtime, v3};
#[cfg(not(test))]
use crate::app_settings::DictationStyle;
#[cfg(not(test))]
use std::time::{Duration, Instant};

pub(super) enum Scored {
    V2(runtime::Scored),
    V3 {
        logits: Vec<v3::Logits>,
        config: Arc<v3::config::Config>,
        asr: v3::config::Asr,
    },
}

impl Scored {
    pub(super) fn render(
        &self,
        text: &str,
        protected: &ProtectedTerms,
        compounds: &post::CompoundVocabulary,
    ) -> Result<(String, Vec<super::decode::Action>, usize), String> {
        match self {
            Self::V2(scored) => pipeline::line(text, scored, protected, compounds),
            Self::V3 {
                logits,
                config,
                asr,
            } => {
                // Schema 3 always uses its structural decoder and permanent safety.
                let (rendered, states) =
                    v3::decode(&Atoms::new(text), logits, config, *asr, protected)?;
                let actions = states.into_iter().map(v3::action).collect();
                Ok((compounds.join(&rendered), actions, 0))
            }
        }
    }
}

/// Validate the schema before selecting either model loader. An absent runtime
/// file/version retains the historical v2 calibration.
pub(super) fn schema(json: Option<&str>) -> Result<u64, String> {
    let Some(json) = json else { return Ok(2) };
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    match value.get("schema_version") {
        None if value.is_object() => Ok(2),
        Some(v) if v.as_u64() == Some(2) => Ok(2),
        Some(v) if v.as_u64() == Some(3) => Ok(3),
        _ => Err("unsupported cleanup schema".into()),
    }
}

pub(super) fn schema_at(folder: &Path) -> Result<u64, String> {
    match std::fs::read_to_string(folder.join(runtime::RUNTIME)) {
        Ok(json) => schema(Some(&json)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => schema(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Non-Parakeet recognizers use the conservative punctuated-ASR policy.
pub(super) fn asr(model: crate::transcription::models::TranscriptionModelId) -> v3::config::Asr {
    use crate::transcription::models::TranscriptionModelId::*;
    match model {
        AppleSpeech => v3::config::Asr::Apple,
        ParakeetUnifiedEnglish | ParakeetV2 | ParakeetV3 | ParakeetUltra => {
            v3::config::Asr::Parakeet
        }
        _ => v3::config::Asr::Qwen3,
    }
}

#[cfg(not(test))]
pub(super) struct Input {
    pub text: String,
    pub asr: v3::config::Asr,
    pub style: Option<DictationStyle>,
}

#[cfg(all(not(target_os = "macos"), not(test)))]
use super::onnx::OnnxV2 as Platform;
#[cfg(all(target_os = "macos", not(test)))]
use runtime::CoreMlV2 as Platform;

#[cfg(not(test))]
pub(super) enum Model {
    V2(Box<<Platform as tagger::Runtime>::Model>),
    V3(Box<v3::runtime::Runtime>),
}

#[cfg(not(test))]
#[derive(Clone, Copy)]
pub(super) struct Runtime;

#[cfg(not(test))]
impl tagger::Runtime for Runtime {
    type Model = Model;
    type Input = Input;
    type Output = Scored;

    fn load(&self) -> Result<Model, Skip> {
        let folder = runtime::folder().map_err(|e| Skip::Failed(e.to_string()))?;
        if runtime::uses_default_folder() && !super::is_installed(&folder) {
            super::super::model::start_install();
            return Err(Skip::ModelMissing);
        }
        match schema_at(&folder).map_err(Skip::Failed)? {
            3 => v3::runtime::Runtime::load(&folder)
                .map(|model| Model::V3(Box::new(model)))
                .map_err(Skip::Failed),
            _ => Platform.load().map(|model| Model::V2(Box::new(model))),
        }
    }

    fn run(model: &Model, input: &Input) -> Result<Scored, String> {
        Self::run_before(model, input, Instant::now() + Duration::from_secs(1))
    }

    fn run_before(model: &Model, input: &Input, deadline: Instant) -> Result<Scored, String> {
        match model {
            Model::V2(model) => {
                let words = super::super::words::Words::new(&input.text)
                    .iter()
                    .map(str::to_owned)
                    .collect();
                Platform::run_before(model, &words, deadline).map(Scored::V2)
            }
            Model::V3(model) => {
                let words = Atoms::new(&input.text).model_words();
                let logits = model.score(
                    &words,
                    input.asr,
                    input.style == Some(DictationStyle::Casual),
                    deadline,
                )?;
                Ok(Scored::V3 {
                    logits,
                    config: model.config.clone(),
                    asr: input.asr,
                })
            }
        }
    }

    fn idle(&self) -> Option<Duration> {
        crate::labs::unload_idle()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_and_asr_families_select_explicit_policies() {
        assert_eq!(schema(None).unwrap(), 2);
        assert_eq!(schema(Some("{}")).unwrap(), 2);
        assert_eq!(schema(Some(r#"{"schema_version":2}"#)).unwrap(), 2);
        assert_eq!(schema(Some(r#"{"schema_version":3}"#)).unwrap(), 3);
        for json in [
            r#"{"schema_version":4}"#,
            r#"{"schema_version":"3"}"#,
            "null",
            "{",
        ] {
            assert!(schema(Some(json)).is_err());
        }
        use crate::transcription::models::TranscriptionModelId::*;
        for (model, family) in [
            (Qwen3Asr17B, "qwen3"),
            (ParakeetUnifiedEnglish, "parakeet"),
            (ParakeetV3, "parakeet"),
            (AppleSpeech, "apple"),
        ] {
            assert_eq!(asr(model).name(), family);
        }
        let scratch = super::super::super::archive::tests::Scratch::new("cleanup-schema");
        std::fs::write(scratch.0.join(runtime::RUNTIME), r#"{"schema_version":3}"#).unwrap();
        assert_eq!(schema_at(&scratch.0).unwrap(), 3);
    }
}
