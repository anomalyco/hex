//! Persisted default-on dictation preferences graduated from Labs:
//! `clean_up_what_i_say` (on-device 4-head English cleanup tagger),
//! `screen_vocabulary` (focused-window terms on macOS), and
//! `learn_from_corrections` (post-paste vocabulary learning on macOS).

use std::sync::atomic::{AtomicBool, Ordering};

use super::AppSettings;

static CLEAN_UP_WHAT_I_SAY: AtomicBool = AtomicBool::new(true);
static CLEAN_UP_USES_ENGLISH: AtomicBool = AtomicBool::new(true);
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

/// Every language a dictation can be asked for: the dictation's, the modes'
/// own speech choices, and the keyboard layouts' while Labs › Switch model with
/// keyboard language is on.
fn configured_languages(settings: &AppSettings) -> impl Iterator<Item = &str> {
    let processing = &settings.dictation_processing;
    let layouts = settings
        .keyboard_model_switching
        .enabled
        .then_some(&settings.keyboard_model_switching.mappings);
    std::iter::once(settings.transcription.language.as_str())
        .chain(
            std::iter::once(&processing.default_mode)
                .chain(&processing.modes)
                .filter_map(|mode| mode.speech.as_ref())
                .map(|choice| choice.language.as_str()),
        )
        .chain(
            layouts
                .into_iter()
                .flat_map(|mappings| mappings.values())
                .map(|choice| choice.language.as_str()),
        )
}

/// Whether any language the cleanup tagger reads is English. The Output pane
/// asks this of its settings, so a language changed there reads honestly
/// before any save.
pub(crate) fn any_english_configured(settings: &AppSettings) -> bool {
    configured_languages(settings).any(crate::dictation::cleanup::applies_to)
}

/// Whether any dictation is asked to detect its language, which the English
/// cleanup leaves as heard (#3767).
pub(crate) fn any_detect_configured(settings: &AppSettings) -> bool {
    configured_languages(settings).any(|language| {
        language
            .trim()
            .eq_ignore_ascii_case(crate::transcription::models::AUTO_LANGUAGE)
    })
}

pub(crate) fn apply_dictation_defaults(settings: &AppSettings) {
    CLEAN_UP_USES_ENGLISH.store(any_english_configured(settings), Ordering::Release);
    CLEAN_UP_WHAT_I_SAY.store(settings.clean_up_what_i_say, Ordering::Release);
    SCREEN_VOCABULARY.store(settings.screen_vocabulary, Ordering::Release);
    LEARN_FROM_CORRECTIONS.store(settings.learn_from_corrections, Ordering::Release);
    crate::dictation::cleanup::reconcile(settings.clean_up_what_i_say);
}

pub fn clean_up_what_i_say() -> bool {
    CLEAN_UP_WHAT_I_SAY.load(Ordering::Acquire)
}

pub fn clean_up_uses_english() -> bool {
    CLEAN_UP_USES_ENGLISH.load(Ordering::Acquire)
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
        assert!(crate::app_settings::clean_up_uses_english());
        assert!(screen_vocabulary());
        assert!(learn_from_corrections());

        settings.transcription.language = "zh".into();
        apply_dictation_defaults(&settings);
        assert!(!crate::app_settings::clean_up_uses_english());
    }

    /// A keyboard layout's own language counts while its lab is on, so an
    /// English layout warms the cleanup and a Detect one is named (#3767).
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
        assert!(!any_detect_configured(&settings));
        settings.keyboard_model_switching.enabled = true;
        assert!(any_english_configured(&settings));
        assert!(any_detect_configured(&settings));
    }
}
