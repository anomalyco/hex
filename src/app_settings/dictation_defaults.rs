//! Persisted default-on dictation preferences graduated from Labs:
//! `clean_up_what_i_say` (on-device 4-head English cleanup tagger),
//! `screen_vocabulary` (focused-window terms on macOS), and
//! `learn_from_corrections` (post-paste vocabulary learning on macOS).

use std::sync::atomic::{AtomicBool, Ordering};

use super::AppSettings;

static CLEAN_UP_WHAT_I_SAY: AtomicBool = AtomicBool::new(true);
static CLEAN_UP_MAY_RUN: AtomicBool = AtomicBool::new(true);
static SCREEN_VOCABULARY: AtomicBool = AtomicBool::new(true);
static LEARN_FROM_CORRECTIONS: AtomicBool = AtomicBool::new(true);

pub(super) const fn default_clean_up_what_i_say() -> bool {
    true
}

pub(super) const fn default_screen_vocabulary() -> bool {
    true
}

pub(super) const fn default_learn_from_corrections() -> bool {
    true
}

/// Every speech model and language a dictation can be asked for: the
/// dictation's, the modes' own speech choices, and the keyboard layouts'
/// while Labs › Switch model with keyboard language is on.
fn speech_choices(
    settings: &AppSettings,
) -> impl Iterator<Item = (crate::transcription::models::TranscriptionModelId, &str)> {
    let processing = &settings.dictation_processing;
    let layouts = settings
        .keyboard_model_switching
        .enabled
        .then_some(&settings.keyboard_model_switching.mappings);
    std::iter::once((
        settings.transcription.model,
        settings.transcription.language.as_str(),
    ))
    .chain(
        std::iter::once(&processing.default_mode)
            .chain(&processing.modes)
            .filter_map(|mode| mode.speech.as_ref())
            .chain(layouts.into_iter().flat_map(|mappings| mappings.values()))
            .map(|choice| (choice.model, choice.language.as_str())),
    )
}

/// Whether any language the cleanup tagger reads is English.
fn any_english_configured(settings: &AppSettings) -> bool {
    speech_choices(settings).any(|(_, language)| crate::dictation::cleanup::applies_to(language))
}

/// Whether Clean up what I say may run on some dictation: English is
/// configured, or a choice is Auto on a model that reports the language it
/// heard. The Output pane asks this of its settings, so a language changed
/// there reads honestly before any save.
pub(crate) fn clean_up_may_run(settings: &AppSettings) -> bool {
    any_english_configured(settings) || any_auto_reporting_language(settings)
}

/// Whether a speech choice is Auto on a model that says which language it
/// heard, so its dictations heard as English are cleaned.
fn any_auto_reporting_language(settings: &AppSettings) -> bool {
    speech_choices(settings).any(|(model, language)| {
        language
            .trim()
            .eq_ignore_ascii_case(crate::transcription::models::AUTO_LANGUAGE)
            && crate::transcription::models::definition(model).reports_language()
    })
}

pub(crate) fn apply_dictation_defaults(settings: &AppSettings) {
    CLEAN_UP_MAY_RUN.store(clean_up_may_run(settings), Ordering::Release);
    CLEAN_UP_WHAT_I_SAY.store(settings.clean_up_what_i_say, Ordering::Release);
    SCREEN_VOCABULARY.store(settings.screen_vocabulary, Ordering::Release);
    LEARN_FROM_CORRECTIONS.store(settings.learn_from_corrections, Ordering::Release);
    crate::dictation::cleanup::reconcile(settings.clean_up_what_i_say);
}

pub fn clean_up_what_i_say() -> bool {
    CLEAN_UP_WHAT_I_SAY.load(Ordering::Acquire)
}

/// [`clean_up_may_run`] for the settings last applied.
pub fn clean_up_may_run_now() -> bool {
    CLEAN_UP_MAY_RUN.load(Ordering::Acquire)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn screen_vocabulary() -> bool {
    SCREEN_VOCABULARY.load(Ordering::Acquire)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn learn_from_corrections() -> bool {
    LEARN_FROM_CORRECTIONS.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};

    #[test]
    fn graduated_dictation_settings_default_on_and_track_english_configuration() {
        let mut settings = AppSettings::default();
        assert!(settings.clean_up_what_i_say);
        assert!(settings.screen_vocabulary);
        assert!(settings.learn_from_corrections);
        settings.transcription = TranscriptionSelection {
            model: TranscriptionModelId::Qwen3Asr17B,
            language: "en".into(),
        };
        apply_dictation_defaults(&settings);
        assert!(clean_up_what_i_say());
        assert!(crate::app_settings::clean_up_may_run_now());
        assert!(screen_vocabulary());
        assert!(learn_from_corrections());

        settings.transcription.language = "zh".into();
        apply_dictation_defaults(&settings);
        assert!(!crate::app_settings::clean_up_may_run_now());

        // Remote captures skip tagger per capture in stage::stage; local clean_up
        // settings globals stay unmasked so in-flight local captures still clean up.
        settings.transcription.language = "en".into();
        settings.labs.remote_dictation = true;
        settings.remote_transcription.use_for.dictation = true;
        apply_dictation_defaults(&settings);
        assert!(clean_up_what_i_say());
        assert_eq!(
            crate::app_settings::clean_up_may_run_now(),
            clean_up_may_run(&settings)
        );
        settings.labs.remote_dictation = false;
        apply_dictation_defaults(&settings);
        assert!(clean_up_what_i_say());
    }

    /// The cleanup model is prepared for Auto only when the Auto choice's
    /// model reports the language it heard.
    #[test]
    fn auto_prepares_the_cleanup_model_only_with_a_model_that_reports_its_language() {
        let mut settings = AppSettings::default();
        settings.transcription.language = "auto".into();
        for model in [
            TranscriptionModelId::WhisperLargeV3Turbo,
            TranscriptionModelId::Qwen3Asr06B,
            TranscriptionModelId::Qwen3Asr17B,
            TranscriptionModelId::CohereTranscribe2,
            TranscriptionModelId::CohereTranscribe2Nano,
        ] {
            settings.transcription.model = model;
            assert!(clean_up_may_run(&settings), "{model:?}");
        }
        for model in [
            TranscriptionModelId::ParakeetV3,
            TranscriptionModelId::Orukeet,
            TranscriptionModelId::FluidSpeechPro,
            TranscriptionModelId::ParakeetUltra,
            TranscriptionModelId::GraniteSpeech5,
        ] {
            settings.transcription.model = model;
            assert!(!clean_up_may_run(&settings), "{model:?}");
        }
        // A fixed language other than English never prepares it, whatever
        // the model; English always does.
        settings.transcription = TranscriptionSelection {
            model: TranscriptionModelId::WhisperLargeV3Turbo,
            language: "es".into(),
        };
        assert!(!clean_up_may_run(&settings));
        settings.transcription.language = "en".into();
        assert!(clean_up_may_run(&settings));
        // A mode on Auto with a reporting model prepares it too.
        settings.transcription.language = "es".into();
        settings.dictation_processing.default_mode.speech =
            Some(crate::app_settings::KeyboardModelChoice {
                model: TranscriptionModelId::Qwen3Asr06B,
                language: "auto".into(),
            });
        assert!(clean_up_may_run(&settings));
    }

    /// A keyboard layout's own language counts while its lab is on, so an
    /// English layout, or an Auto one on a model that reports its language,
    /// warms the cleanup (#3767).
    #[test]
    fn keyboard_layout_languages_count_while_switching_is_on() {
        let mut settings = AppSettings::default();
        settings.transcription.language = "ru".into();
        let choice = |language: &str| crate::app_settings::KeyboardModelChoice {
            model: TranscriptionModelId::Qwen3Asr17B,
            language: language.into(),
        };
        let mappings = &mut settings.keyboard_model_switching.mappings;
        mappings.insert("abc".into(), choice("en"));
        mappings.insert("us".into(), choice("auto"));
        assert!(!any_english_configured(&settings));
        assert!(!clean_up_may_run(&settings));
        settings.keyboard_model_switching.enabled = true;
        assert!(any_english_configured(&settings));
        settings.keyboard_model_switching.mappings.remove("abc");
        assert!(!any_english_configured(&settings));
        assert!(clean_up_may_run(&settings), "Auto on Qwen3-ASR");
    }
}
