//! The cleanup stage shared by all desktop dictations.
//!
//! English speech passes through the structural tagger and permanent safety
//! kernel. Verbatim, numbers-only, typed, and cancelled requests stay as heard.
//! Missing models, deadlines, and runtime failures preserve the original text
//! and record counts and timing, never transcript contents.

use crate::app_settings::DictationStyle;
use crate::dictation::{processor::ProcessingObservation, vocabulary::VocabularyEntry};

use std::sync::atomic::{AtomicBool, Ordering};

/// Why a dictation that asked for a cleanup pasted as heard.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Skip {
    /// The model's answer was not there by the deadline.
    Late,
    /// The model is not installed yet; it downloads in the background.
    ModelMissing,
    /// Labs › Clean up what I say model folder is not installed.
    NotInstalled,
    /// The model could not load or run.
    Failed(String),
}

impl Skip {
    /// The reason History shows after "fell back:".
    pub(super) fn reason(&self) -> String {
        match self {
            Self::Late => "the cleanup exceeded its time budget".into(),
            Self::ModelMissing => "the cleanup model is still downloading".into(),
            Self::NotInstalled => "the cleanup model is not installed".into(),
            Self::Failed(why) => why.clone(),
        }
    }
}

/// What the step reads about one dictation, besides its words.
#[derive(Clone, Copy)]
pub(crate) struct Dictation<'a> {
    pub(crate) model: Option<crate::transcription::models::TranscriptionModelId>,
    /// The language the speech model was asked for: a BCP 47 tag, or "auto".
    pub(crate) language: &'a str,
    /// The language the speech model reported hearing, when it reports one:
    /// an "auto" dictation it heard as English is read as English.
    pub(crate) heard: Option<&'a str>,
    /// Labs › Dictation style's choice, while that lab is on.
    pub(crate) style: Option<DictationStyle>,
    /// Whether the words are numbers alone.
    pub(crate) numbers_only: bool,
    pub(crate) cancelled: &'a AtomicBool,
    /// The mode's own vocabulary; the shared list joins it.
    pub(crate) vocabulary: &'a [VocabularyEntry],
    /// Labs › Words on screen's terms read from the focused window for this capture.
    pub(crate) screen_terms: &'a [String],
}

/// Whether the tagger reads a dictation in `language`. Only English: "auto"
/// says nothing about the language, so it stays as heard, like every other
/// language.
pub(crate) fn applies_to(language: &str) -> bool {
    let primary = language.trim().split(['-', '_']).next().unwrap_or_default();
    primary.eq_ignore_ascii_case("en")
}

/// Whether the tagger reads a dictation asked for in `language`: English, or
/// an "auto" dictation the model reported hearing as English. Never a guess
/// from the words, and never over a language the person chose.
pub(crate) fn applies_to_heard(language: &str, heard: Option<&str>) -> bool {
    applies_to(language)
        || (language
            .trim()
            .eq_ignore_ascii_case(crate::transcription::models::AUTO_LANGUAGE)
            && heard.is_some_and(applies_to))
}

/// Whether one dictation is cleaned, over what its caller read: the lab's
/// switch, and the dictation itself. Pure, so every OS tests it.
pub(crate) fn wanted(lab: bool, text: &str, dictation: &Dictation<'_>) -> bool {
    lab && applies_to_heard(dictation.language, dictation.heard)
        && dictation.style != Some(DictationStyle::Verbatim)
        && !dictation.numbers_only
        && !dictation.cancelled.load(Ordering::Acquire)
        && !text.trim().is_empty()
}

thread_local! {
    static CAPTURE_REMOTE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct RemotePinScope(bool);

impl Drop for RemotePinScope {
    fn drop(&mut self) {
        let _ = CAPTURE_REMOTE.try_with(|pin| pin.set(self.0));
    }
}

/// Runs `run` with one capture's remote pin set, restoring the previous flag
/// on return (including unwinds). Remote-pinned captures skip the local tagger
/// even if remote dictation later turns off, and local captures still run it
/// when remote dictation turns on mid-capture.
pub(crate) fn for_capture<T>(remote: bool, run: impl FnOnce() -> T) -> T {
    let previous = CAPTURE_REMOTE.with(|pin| pin.replace(remote));
    let _scope = RemotePinScope(previous);
    run()
}

/// The step for one dictation: the words to paste and, when Clean up what I
/// say ran, the observation History and the live log record.
pub(crate) fn stage(
    enabled: bool,
    text: &str,
    dictation: &Dictation<'_>,
) -> (String, Option<ProcessingObservation>) {
    if CAPTURE_REMOTE.with(std::cell::Cell::get) {
        return (text.to_owned(), None);
    }
    if !wanted(enabled, text, dictation) {
        return (text.to_owned(), skipped_on_detect(enabled, text, dictation));
    }
    super::v2::clean(
        text,
        dictation.model,
        dictation.style,
        dictation.vocabulary,
        dictation.screen_terms,
    )
}

/// The reason History gives an Auto dictation left as heard because its
/// model didn't say which language it heard.
const DETECT_SKIP: &str =
    "the dictation language is Auto, and the speech model doesn't say which language it heard";

/// Whether `observation` is this step's Detect skip: an expected outcome,
/// logged as information rather than as a failed processing step (macOS's
/// dictation worker is the one that logs fallbacks).
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn skipped_on_detect_language(observation: &ProcessingObservation) -> bool {
    observation.profile == super::v2::PROFILE
        && observation.fallback.as_deref() == Some(DETECT_SKIP)
}

/// An Auto dictation cleanup would have read but for its model not saying
/// which language it heard records why it was left as heard, so the skip
/// shows in History and the live log instead of passing silently (#3767).
/// One the model heard as another language, a language picked other than
/// English, Verbatim, and numbers alone stay unrecorded: each is as asked.
fn skipped_on_detect(
    enabled: bool,
    text: &str,
    dictation: &Dictation<'_>,
) -> Option<ProcessingObservation> {
    let detect = dictation
        .language
        .trim()
        .eq_ignore_ascii_case(crate::transcription::models::AUTO_LANGUAGE);
    let english = Dictation {
        language: "en",
        ..*dictation
    };
    (detect && dictation.heard.is_none() && wanted(enabled, text, &english)).then(|| {
        ProcessingObservation {
            profile: super::v2::PROFILE.into(),
            latency_ms: 0,
            model: None,
            fallback: Some(DETECT_SKIP.into()),
        }
    })
}

/// As a capture starts: while Clean up what I say is on and may run (English
/// is configured, or Auto on a model that reports the language it heard),
/// the cleanup model downloads in the background if missing and warms on its
/// worker thread behind the person talking.
pub(crate) fn prepare() {
    #[cfg(not(test))]
    if crate::app_settings::runtime_enabled() {
        return;
    }
    #[cfg(not(test))]
    if crate::app_settings::clean_up_what_i_say() && crate::app_settings::clean_up_may_run_now() {
        super::v2::warm();
    }
}

/// Whether the loaded cleanup tagger will run and punctuate a dictation with
/// `processes` (not raw paste or service) in `language`.
pub(crate) fn will_punctuate(processes: bool, language: &str) -> bool {
    will_punctuate_when(
        processes,
        crate::app_settings::clean_up_what_i_say(),
        language,
        crate::labs::dictation_style(),
        super::v2::is_loaded(),
    )
}

fn will_punctuate_when(
    processes: bool,
    enabled: bool,
    language: &str,
    style: Option<DictationStyle>,
    model_loaded: bool,
) -> bool {
    processes
        && enabled
        && applies_to(language)
        && style != Some(DictationStyle::Verbatim)
        && model_loaded
}

/// Turning Clean up what I say off frees its loaded model.
pub(crate) fn reconcile(enabled: bool) {
    if !enabled {
        super::v2::release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictation<'a>(language: &'a str, cancelled: &'a AtomicBool) -> Dictation<'a> {
        Dictation {
            model: None,
            language,
            heard: None,
            style: None,
            numbers_only: false,
            cancelled,
            vocabulary: &[],
            screen_terms: &[],
        }
    }

    #[test]
    fn only_an_english_dictation_with_words_to_clean_is_cleaned() {
        let live = AtomicBool::new(false);
        let english = dictation("en", &live);
        assert!(wanted(true, "um hello", &english));
        assert!(!wanted(false, "um hello", &english), "the lab is off");
        assert!(!wanted(true, " \n ", &english), "nothing was said");
        assert!(!wanted(
            true,
            "um hello",
            &Dictation {
                numbers_only: true,
                ..english
            }
        ));
        assert!(!wanted(
            true,
            "um hello",
            &Dictation {
                style: Some(DictationStyle::Verbatim),
                ..english
            }
        ));
        for style in [
            DictationStyle::Polished,
            DictationStyle::Casual,
            DictationStyle::Notes,
        ] {
            assert!(wanted(
                true,
                "um hello",
                &Dictation {
                    style: Some(style),
                    ..english
                }
            ));
        }
        let cancelled = AtomicBool::new(true);
        assert!(!wanted(true, "um hello", &dictation("en", &cancelled)));
    }

    #[test]
    fn will_punctuate_requires_processed_english_non_verbatim_loaded_tagger() {
        assert!(will_punctuate_when(true, true, "en", None, true));
        assert!(will_punctuate_when(
            true,
            true,
            "en-US",
            Some(DictationStyle::Polished),
            true
        ));
        assert!(!will_punctuate_when(false, true, "en", None, true));
        assert!(!will_punctuate_when(true, false, "en", None, true));
        assert!(!will_punctuate_when(true, true, "auto", None, true));
        assert!(!will_punctuate_when(true, true, "es", None, true));
        assert!(!will_punctuate_when(
            true,
            true,
            "en",
            Some(DictationStyle::Verbatim),
            true
        ));
        assert!(!will_punctuate_when(true, true, "en", None, false));
    }

    /// Clean up what I say runs the v2 tagger on English dictations when
    /// enabled, and leaves other languages untouched.
    #[test]
    fn clean_up_what_i_say_cleans_english_and_skips_other_languages() {
        let live = AtomicBool::new(false);
        super::super::v2::stand_in(Some(Ok(&["um", "so"])));
        let said = "Um, so we go";
        let (text, observation) = stage(true, said, &dictation("en", &live));
        assert_eq!(text, "We go");
        assert_eq!(observation.unwrap().profile, "Clean up what I say");
        assert_eq!(
            stage(true, said, &dictation("es", &live)),
            (said.to_owned(), None)
        );
        super::super::v2::stand_in(None);
    }

    /// The tagger only knows English: on Spanish it took the "no" out of
    /// "Te digo que no puedo ir".
    #[test]
    fn every_language_but_english_stays_as_heard() {
        for language in ["en", "EN", "en-US", "en_GB", " en "] {
            assert!(applies_to(language), "{language}");
        }
        for language in ["es", "de", "nb", "auto", "", "eng", "es-en", "zh-Hant"] {
            assert!(!applies_to(language), "{language}");
        }
        let live = AtomicBool::new(false);
        let text = "Te digo que no puedo ir";
        assert!(!wanted(true, text, &dictation("es", &live)));
        assert!(!wanted(true, text, &dictation("auto", &live)));
        // The whole step, with a tagger that would take the "no" out.
        super::super::v2::stand_in(Some(Ok(&["no"])));
        assert_eq!(
            stage(true, text, &dictation("es", &live)),
            (text.to_owned(), None)
        );
        // Detect stays as heard too, and says why (#3767).
        let (kept, observation) = stage(true, text, &dictation("auto", &live));
        assert_eq!(kept, text);
        let observation = observation.unwrap();
        assert!(skipped_on_detect_language(&observation));
        assert_eq!(observation.fallback.as_deref(), Some(DETECT_SKIP));
        super::super::v2::stand_in(None);
    }

    /// An Auto dictation is read as English only when the model said it
    /// heard English; another language or no report leave it as heard, and
    /// only no report is recorded as a skip.
    #[test]
    fn an_auto_dictation_is_cleaned_only_when_the_model_heard_english() {
        let live = AtomicBool::new(false);
        let auto = |heard: Option<&'static str>| Dictation {
            heard,
            ..dictation("auto", &live)
        };
        let said = "Um, so we go";
        super::super::v2::stand_in(Some(Ok(&["um", "so"])));
        for heard in ["en", "EN", "en-US"] {
            let (text, observation) = stage(true, said, &auto(Some(heard)));
            assert_eq!(text, "We go", "{heard}");
            assert!(observation.is_some());
        }
        for heard in ["es", "eng", "zh-Hant"] {
            assert_eq!(
                stage(true, said, &auto(Some(heard))),
                (said.to_owned(), None),
                "{heard}"
            );
        }
        let (kept, observation) = stage(true, said, &auto(None));
        assert_eq!(kept, said);
        assert!(skipped_on_detect_language(&observation.unwrap()));
        // Clean up what I say off still wins.
        assert_eq!(
            stage(false, said, &auto(Some("en"))),
            (said.to_owned(), None)
        );
        // A language the person chose is never overridden by what the model
        // heard.
        let spanish = Dictation {
            heard: Some("en"),
            ..dictation("es", &live)
        };
        assert_eq!(stage(true, said, &spanish), (said.to_owned(), None));
        super::super::v2::stand_in(None);

        // The Spanish sentence the tagger once broke stays as heard on Auto
        // when the model heard Spanish, or said nothing.
        super::super::v2::stand_in(Some(Ok(&["no"])));
        let text = "Te digo que no puedo ir";
        assert_eq!(
            stage(true, text, &auto(Some("es"))),
            (text.to_owned(), None)
        );
        assert_eq!(stage(true, text, &auto(None)).0, text);
        super::super::v2::stand_in(None);
    }

    #[test]
    fn turning_clean_up_off_asks_no_tagger_and_changes_nothing() {
        let live = AtomicBool::new(false);
        super::super::v2::stand_in(Some(Ok(&["um"])));
        let (text, observation) = stage(false, "Um, so we go", &dictation("en", &live));
        assert_eq!(text, "Um, so we go");
        assert_eq!(observation, None);
        let (text, observation) = stage(true, "Um, so we go", &dictation("en", &live));
        assert_eq!(text, "So we go");
        assert_eq!(observation.unwrap().fallback, None);
        super::super::v2::stand_in(None);
    }

    #[test]
    fn per_capture_remote_pin_skips_tagged_cleanup_only_for_remote_captures() {
        let live = AtomicBool::new(false);
        super::super::v2::stand_in(Some(Ok(&["um", "so"])));
        let said = "Um, so we go";
        let remote = for_capture(true, || stage(true, said, &dictation("en", &live)));
        assert_eq!(remote, (said.to_owned(), None));
        let local = for_capture(false, || stage(true, said, &dictation("en", &live)));
        assert_eq!(local.0, "We go");
        assert_eq!(stage(true, said, &dictation("en", &live)).0, "We go");
        super::super::v2::stand_in(None);
    }
}
