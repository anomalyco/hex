//! Labs › Only my languages: a dictation on Auto is transcribed only in the
//! languages the person speaks (#1330).
//!
//! This is the one seam between Hex's settings and transcribe.cpp's language
//! limit (`RunOptions::allowed_languages`). [`ModelLanguages`] is what a
//! loaded model on Auto can be limited to, [`ModelLanguages::limit`] the
//! limit a dictation's run gets now, [`apply`] writes it into the run's
//! options, and [`ModelLanguages::heard`] reads what the run picked
//! ([`pick`]) and keeps it as that model's fallback for the rest of this run
//! of Hex.
//!
//! transcribe.cpp matches codes by primary subtag and folds the old aliases
//! (`nb`/`no`, `fil`/`tl`, …); a PICK model whose guess is too weak, or a
//! clip too short to judge, uses the fallback, so a run always gets one.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use super::models::{AUTO_LANGUAGE, AutoLanguages, ModelDefinition, TranscriptionModelId};

/// The language each model last picked among the chosen ones, in this run
/// of Hex: a clip too short or unclear to tell falls back to it.
static LAST_PICKED: LazyLock<Mutex<HashMap<TranscriptionModelId, String>>> =
    LazyLock::new(Default::default);

/// What a loaded model on Auto can be limited to. Only a model whose
/// selection is Auto and whose loaded file says the list applies has one.
#[derive(Clone, Debug)]
pub(crate) struct ModelLanguages {
    model: TranscriptionModelId,
    kind: AutoLanguages,
    /// Every language the model knows: its code as Settings saves it, and
    /// the code its runtime takes (Whisper's `tl` for `fil`).
    languages: Vec<(&'static str, String)>,
}

/// The limit one run gets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LanguageLimit {
    /// The chosen languages the model knows, as its runtime codes, in the
    /// order they were chosen.
    pub(crate) allowed: Vec<String>,
    /// What a clip too short or unclear to tell is transcribed in: the
    /// language the model last picked among them in this run of Hex, else
    /// the first one chosen. Only a model that picks has one.
    pub(crate) fallback: Option<String>,
}

/// What a limited run says it picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LanguagePick {
    /// The language it transcribed in; `None` from a model that reports
    /// none (the [`AutoLanguages::Script`] ones).
    pub(crate) language: Option<String>,
    /// How much of the model's language guess fell on the allowed languages.
    pub(crate) allowed_mass: Option<f32>,
    /// Whether the guess was too weak and the fallback was used.
    pub(crate) fell_back: bool,
}

impl ModelLanguages {
    /// What `definition` running `language` can be limited to: `None` unless
    /// the language is Auto and the model's Auto can be limited. `engine` is
    /// what the loaded file says (transcribe.cpp's capability), which decides
    /// over the catalog's [`ModelDefinition::auto_languages`].
    pub(crate) fn for_selection(
        definition: &ModelDefinition,
        language: &str,
        engine: Option<AutoLanguages>,
    ) -> Option<Self> {
        if language != AUTO_LANGUAGE {
            return None;
        }
        let catalog = definition.auto_languages();
        let kind = engine.unwrap_or(catalog);
        if kind != catalog {
            tracing::warn!(
                model = definition.id.as_str(),
                ?catalog,
                ?kind,
                "the loaded model limits Auto differently than its catalog entry says"
            );
        }
        (kind != AutoLanguages::None).then(|| Self {
            model: definition.id,
            kind,
            languages: definition
                .language_choices()
                .into_iter()
                .filter(|code| *code != AUTO_LANGUAGE)
                .map(|code| (code, definition.runtime_language(code).to_owned()))
                .collect(),
        })
    }

    /// The limit a run gets now: only a dictation's (meetings, Annotate, and
    /// files keep plain Auto), only while the lab is on, and only with a
    /// chosen language this model knows.
    pub(crate) fn limit(&self) -> Option<LanguageLimit> {
        if !crate::dictation::vocabulary::dictating() {
            return None;
        }
        let chosen = crate::labs::auto_languages()?;
        let last = LAST_PICKED
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&self.model)
            .cloned();
        self.limit_for(&chosen, last.as_deref())
    }

    /// [`Self::limit`] for `chosen` languages and the model's `last` pick.
    fn limit_for(&self, chosen: &[String], last: Option<&str>) -> Option<LanguageLimit> {
        let allowed: Vec<String> = chosen
            .iter()
            .filter_map(|code| {
                self.languages
                    .iter()
                    .find(|(known, _)| *known == code.as_str())
                    .map(|(_, runtime)| runtime.clone())
            })
            .fold(Vec::new(), |mut allowed, code| {
                if !allowed.iter().any(|listed| same_language(listed, &code)) {
                    allowed.push(code);
                }
                allowed
            });
        let first = allowed.first()?.clone();
        // Short clips often fall under the guess's threshold, and with no
        // fallback a PICK model writes them in whichever language scored
        // best ("Hello" came out "Hola."), so a run always gets one.
        let fallback = match self.kind {
            AutoLanguages::Pick => Some(
                last.and_then(|last| {
                    allowed
                        .iter()
                        .find(|code| same_language(code, last))
                        .cloned()
                })
                .unwrap_or(first),
            ),
            AutoLanguages::Script | AutoLanguages::None => None,
        };
        Some(LanguageLimit { allowed, fallback })
    }

    /// Records what a run under `limit` picked: a confident pick becomes this
    /// model's fallback, and the log gets the code and how sure the model
    /// was, never the words.
    pub(crate) fn heard(&self, limit: &LanguageLimit, pick: &LanguagePick) {
        tracing::info!(
            allowed = limit.allowed.join(","),
            language = pick.language.as_deref(),
            allowed_mass = pick.allowed_mass,
            fell_back = pick.fell_back,
            "transcribed an Auto dictation among the chosen languages"
        );
        if let Some(language) = &pick.language
            && !pick.fell_back
            && limit
                .allowed
                .iter()
                .any(|code| same_language(code, language))
        {
            LAST_PICKED
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(self.model, language.clone());
        }
    }
}

/// Writes `limit` into a run's options. The guess's threshold stays the
/// model's own (`min_allowed_mass` unset).
pub(crate) fn apply(options: &mut transcribe_cpp::RunOptions, limit: &LanguageLimit) {
    options.allowed_languages = Some(limit.allowed.clone());
    options.fallback_language = limit.fallback.clone();
}

/// What a run under a limit picked.
pub(crate) fn pick(transcript: &transcribe_cpp::Transcript) -> LanguagePick {
    LanguagePick {
        language: transcript.language.clone(),
        allowed_mass: transcript.language_allowed_mass,
        fell_back: transcript.language_fell_back,
    }
}

/// Whether two codes name one language, as transcribe.cpp matches them: by
/// primary subtag, ignoring case (`es` and `es-MX`).
fn same_language(a: &str, b: &str) -> bool {
    let primary = |code: &str| code.split(['-', '_']).next().unwrap_or(code).to_owned();
    primary(a).eq_ignore_ascii_case(&primary(b))
}

/// The languages `raw` lists, for `hex settings set labs.auto_languages` and
/// `hex model use --language en,es`: a JSON list or a comma list of codes,
/// trimmed, lowercased, and each once. Auto and codes Hex doesn't know are
/// refused.
pub(crate) fn parse_list(raw: &str) -> Result<Vec<String>, String> {
    let raw = raw.trim();
    let codes: Vec<String> = if raw.starts_with('[') {
        serde_json::from_str(raw).map_err(|error| error.to_string())?
    } else {
        raw.split(',').map(str::to_owned).collect()
    };
    let mut list = Vec::new();
    for code in codes {
        let code = code.trim().to_ascii_lowercase();
        if code.is_empty() {
            continue;
        }
        if code == AUTO_LANGUAGE {
            return Err("list the languages Auto picks among, not auto itself".into());
        }
        let Some(known) = super::models::known_language(&code) else {
            return Err(format!(
                "unknown language `{code}`; use language codes such as en, es, de"
            ));
        };
        if !list.iter().any(|listed| listed == known) {
            list.push(known.to_owned());
        }
    }
    Ok(list)
}

#[cfg(all(test, target_os = "macos"))]
#[path = "auto_languages_proof.rs"]
mod proof;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::models::{MODELS, definition};

    fn chosen(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|code| (*code).to_owned()).collect()
    }

    #[test]
    fn catalog_models_say_how_their_auto_is_limited() {
        use TranscriptionModelId::*;
        let kind = |model| definition(model).auto_languages();
        for model in [
            WhisperLargeV3Turbo,
            Qwen3Asr06B,
            Qwen3Asr17B,
            CohereTranscribe2,
            CohereTranscribe2Nano,
        ] {
            assert_eq!(kind(model), AutoLanguages::Pick, "{model:?}");
        }
        for model in [
            ParakeetV3,
            Orukeet,
            FluidSpeechPro,
            ParakeetUltra,
            GraniteSpeech5,
        ] {
            assert_eq!(kind(model), AutoLanguages::Script, "{model:?}");
        }
        // Nemotron 3.5 decodes through Parakeet, so it blocks scripts too.
        assert_eq!(kind(Nemotron35Asr), AutoLanguages::Script);
        // No Auto: single-language heads, Cohere 1, Apple Speech.
        for model in [
            ParakeetUnifiedEnglish,
            ParakeetV2,
            CohereTranscribe,
            GigaAmV3,
            IvritWhisperLargeV3Turbo,
            AppleSpeech,
        ] {
            assert_eq!(kind(model), AutoLanguages::None, "{model:?}");
        }
        for model in MODELS {
            let choices = model.auto_language_choices();
            assert_eq!(
                choices.is_empty(),
                model.auto_languages() == AutoLanguages::None,
                "{}",
                model.name
            );
            assert!(!choices.contains(&AUTO_LANGUAGE));
        }
    }

    #[test]
    fn only_auto_on_a_limitable_model_has_languages() {
        let whisper = definition(TranscriptionModelId::WhisperLargeV3Turbo);
        assert!(ModelLanguages::for_selection(&whisper, AUTO_LANGUAGE, None).is_some());
        assert!(ModelLanguages::for_selection(&whisper, "en", None).is_none());
        let v2 = definition(TranscriptionModelId::ParakeetV2);
        assert!(ModelLanguages::for_selection(&v2, AUTO_LANGUAGE, None).is_none());
    }

    #[test]
    fn a_limit_keeps_the_chosen_languages_the_model_knows_as_it_takes_them() {
        let whisper = definition(TranscriptionModelId::WhisperLargeV3Turbo);
        let languages = ModelLanguages::for_selection(&whisper, AUTO_LANGUAGE, None).unwrap();
        assert_eq!(
            languages.limit_for(&chosen(&["es", "en", "fil", "es"]), None),
            Some(LanguageLimit {
                allowed: chosen(&["es", "en", "tl"]),
                fallback: Some("es".into()),
            })
        );
        // The last pick is the fallback while it is still chosen; otherwise
        // the first language chosen is.
        let limit = languages.limit_for(&chosen(&["en", "es"]), Some("es"));
        assert_eq!(limit.unwrap().fallback.as_deref(), Some("es"));
        let limit = languages.limit_for(&chosen(&["en", "es"]), Some("de"));
        assert_eq!(limit.unwrap().fallback.as_deref(), Some("en"));
        let limit = languages.limit_for(&chosen(&["en", "es"]), None);
        assert_eq!(limit.unwrap().fallback.as_deref(), Some("en"));
        // Nothing chosen, or nothing the model knows, leaves Auto alone.
        assert_eq!(languages.limit_for(&[], None), None);
        let qwen = definition(TranscriptionModelId::Qwen3Asr06B);
        let qwen = ModelLanguages::for_selection(&qwen, AUTO_LANGUAGE, None).unwrap();
        assert_eq!(qwen.limit_for(&chosen(&["haw"]), None), None);
    }

    #[test]
    fn a_model_that_reports_no_language_gets_no_fallback() {
        let v3 = definition(TranscriptionModelId::ParakeetV3);
        let languages = ModelLanguages::for_selection(&v3, AUTO_LANGUAGE, None).unwrap();
        assert_eq!(
            languages.limit_for(&chosen(&["en", "es", "ja"]), Some("en")),
            Some(LanguageLimit {
                allowed: chosen(&["en", "es"]),
                fallback: None,
            })
        );
    }

    #[test]
    fn a_pick_becomes_the_next_fallback() {
        let cohere = definition(TranscriptionModelId::CohereTranscribe2Nano);
        let languages = ModelLanguages::for_selection(&cohere, AUTO_LANGUAGE, None).unwrap();
        let limit = languages.limit_for(&chosen(&["en", "es"]), None).unwrap();
        let picked = |language: &str| LanguagePick {
            language: Some(language.into()),
            ..LanguagePick::default()
        };
        // A language outside the limit, or a fallback, is never remembered.
        languages.heard(&limit, &picked("fr"));
        languages.heard(
            &limit,
            &LanguagePick {
                fell_back: true,
                ..picked("en")
            },
        );
        let last = || {
            LAST_PICKED
                .lock()
                .unwrap()
                .get(&TranscriptionModelId::CohereTranscribe2Nano)
                .cloned()
        };
        assert_eq!(last(), None);
        languages.heard(&limit, &picked("es"));
        assert_eq!(last().as_deref(), Some("es"));
    }

    #[test]
    fn the_loaded_model_decides_how_its_auto_is_limited() {
        let whisper = definition(TranscriptionModelId::WhisperLargeV3Turbo);
        let none =
            ModelLanguages::for_selection(&whisper, AUTO_LANGUAGE, Some(AutoLanguages::None));
        assert!(none.is_none());
        let v3 = definition(TranscriptionModelId::ParakeetV3);
        let pick = ModelLanguages::for_selection(&v3, AUTO_LANGUAGE, Some(AutoLanguages::Pick));
        let limit = pick.unwrap().limit_for(&chosen(&["es"]), None).unwrap();
        assert_eq!(limit.fallback.as_deref(), Some("es"));
    }

    #[test]
    fn codes_match_by_primary_subtag() {
        assert!(same_language("es", "ES-mx"));
        assert!(same_language("de-DE", "de"));
        assert!(!same_language("en", "es"));
    }

    /// The catalog's mapping, which Settings shows before a model loads,
    /// agrees with what transcribe.cpp says of every installed catalog model
    /// on Auto. Loads each file on the CPU; run with `--ignored` where models
    /// are downloaded.
    #[test]
    #[ignore = "loads every downloaded catalog model"]
    fn the_engine_agrees_with_the_catalog_on_installed_models() {
        let mut checked = 0;
        for model in MODELS {
            if !model.runtime.is_gguf()
                || !model.supports_language_detection
                || !crate::transcription::models::is_installed(model, AUTO_LANGUAGE)
            {
                continue;
            }
            let path = crate::transcription::models::model_path(model).unwrap();
            let loaded = transcribe_cpp::Model::load_with(
                &path,
                &transcribe_cpp::ModelOptions {
                    backend: transcribe_cpp::Backend::Cpu,
                    ..Default::default()
                },
            )
            .unwrap();
            let engine: AutoLanguages = loaded.capabilities().unwrap().allowed_languages.into();
            assert_eq!(engine, model.auto_languages(), "{}", model.name);
            checked += 1;
        }
        eprintln!("checked {checked} installed models");
    }

    #[test]
    fn a_list_is_json_or_commas_of_known_codes() {
        assert_eq!(parse_list("en, ES ,,en"), Ok(chosen(&["en", "es"])));
        assert_eq!(parse_list(r#"["de","fr"]"#), Ok(chosen(&["de", "fr"])));
        assert_eq!(parse_list(""), Ok(Vec::new()));
        assert_eq!(parse_list("[]"), Ok(Vec::new()));
        assert!(parse_list("en,auto").is_err());
        assert!(parse_list("en,klingon").is_err());
        assert!(parse_list("[1]").is_err());
    }
}
