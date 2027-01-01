//! Labs › Mode vocabulary (Windows and Linux): a shortcut dictation's local
//! transcription hears with the vocabulary of the mode its focused app picks,
//! ahead of the shared list, as macOS always does.
//!
//! The listener pins the terms at the press. The engine's commands copy them
//! as they are sent, so a dictation still transcribing keeps its own terms
//! when the next one starts in another app. Only the listener's thread pins,
//! so a meeting, a dropped file, or a `/streams` client never hears them.

use std::cell::RefCell;

use crate::dictation::vocabulary::VocabularyEntry;
#[cfg(any(not(target_os = "macos"), test))]
use crate::{app_settings::DictationProcessingSettings, dictation::context::ContextSnapshot};

thread_local! {
    /// On the listener's thread, the terms of the capture it last started; on
    /// the engine's, those of the capture it is transcribing ([`hearing`]).
    static TERMS: RefCell<Vec<VocabularyEntry>> = const { RefCell::new(Vec::new()) };
}

/// Pins the terms for a capture starting now, replacing the last one's.
/// `context` reads the focused app, and only runs while the lab is on and a
/// mode has terms of its own. A remote dictation (`local` false) has none.
#[cfg(any(not(target_os = "macos"), test))]
pub(crate) fn pin(
    local: bool,
    processing: &DictationProcessingSettings,
    context: impl FnOnce() -> ContextSnapshot,
) {
    pin_when(local && crate::labs::mode_vocabulary(), processing, context);
}

#[cfg(any(not(target_os = "macos"), test))]
fn pin_when(
    on: bool,
    processing: &DictationProcessingSettings,
    context: impl FnOnce() -> ContextSnapshot,
) {
    let any = std::iter::once(&processing.default_mode)
        .chain(&processing.modes)
        .any(|mode| !mode.vocabulary.is_empty());
    let terms = if on && any {
        crate::dictation::processor::Profiles::from_settings(processing).vocabulary_for(&context())
    } else {
        Vec::new()
    };
    TERMS.with(|slot| *slot.borrow_mut() = terms);
}

/// Forgets the last capture's terms: a local API client's dictation hears
/// the shared list alone.
#[cfg(any(not(target_os = "macos"), test))]
pub(crate) fn clear() {
    TERMS.with(|slot| slot.borrow_mut().clear());
}

/// This thread's terms: the pinned ones where a command is sent, the running
/// job's where it transcribes. Always empty on macOS.
pub(crate) fn terms() -> Vec<VocabularyEntry> {
    TERMS.with(|slot| slot.borrow().clone())
}

/// Runs one job's transcription with the terms its command carried, then
/// restores what this thread had.
pub(crate) fn hearing<R>(terms: Vec<VocabularyEntry>, work: impl FnOnce() -> R) -> R {
    struct Restore(Vec<VocabularyEntry>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TERMS.with(|slot| *slot.borrow_mut() = std::mem::take(&mut self.0));
        }
    }
    let _restore = Restore(TERMS.with(|slot| slot.replace(terms)));
    work()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::DictationMode;

    fn entry(term: &str) -> VocabularyEntry {
        VocabularyEntry {
            term: term.into(),
            sounds_like: Vec::new(),
        }
    }

    fn settings() -> DictationProcessingSettings {
        DictationProcessingSettings {
            modes: vec![DictationMode {
                applications: vec!["code".into()],
                vocabulary: vec![entry("useEffect")],
                ..DictationMode::default()
            }],
            ..DictationProcessingSettings::default()
        }
    }

    fn app(name: &str) -> ContextSnapshot {
        ContextSnapshot {
            application: Some(name.into()),
            ..ContextSnapshot::default()
        }
    }

    #[test]
    fn each_capture_pins_only_its_own_apps_terms() {
        pin_when(true, &settings(), || app("code"));
        assert_eq!(terms(), [entry("useEffect")]);
        pin_when(true, &settings(), || app("slack"));
        assert!(terms().is_empty(), "another app's mode has none");

        pin_when(true, &settings(), || app("code"));
        clear();
        assert!(terms().is_empty(), "an API client's dictation has none");
    }

    #[test]
    fn nothing_asks_for_the_app_while_off_or_without_mode_terms() {
        pin_when(true, &settings(), || app("code"));
        pin_when(false, &settings(), || panic!("the lab is off"));
        assert!(terms().is_empty());
        pin_when(true, &DictationProcessingSettings::default(), || {
            panic!("no mode has terms")
        });
        assert!(terms().is_empty());
    }

    #[test]
    fn a_jobs_terms_leave_with_it() {
        hearing(vec![entry("useEffect")], || {
            hearing(Vec::new(), || assert!(terms().is_empty()));
            assert_eq!(terms(), [entry("useEffect")]);
        });
        assert!(terms().is_empty());
    }

    #[test]
    fn a_queued_dictation_keeps_its_terms_when_the_next_starts_elsewhere() {
        use crate::transcription::engine::{Command, TranscriptionEngine};
        let (engine, commands) = TranscriptionEngine::for_test();
        let finish = |stream| {
            let offline = Box::new(|_: &mut _, _| Err("unused".into()));
            drop(engine.finish_with(stream, vec![0.0; 16_000], offline));
        };
        pin_when(true, &settings(), || app("code"));
        finish(engine.begin());
        pin_when(true, &settings(), || app("slack"));
        finish(None);

        let carried: Vec<_> = commands
            .try_iter()
            .filter_map(|command| match command {
                Command::Begin { mode_terms, .. } | Command::Finish { mode_terms, .. } => {
                    Some(mode_terms)
                }
                _ => None,
            })
            .collect();
        let code = vec![entry("useEffect")];
        assert_eq!(carried, [code.clone(), code, Vec::new()]);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn only_a_dictation_hears_mode_terms_and_ahead_of_the_shared_list() {
        use crate::dictation::vocabulary::{
            VocabularyBoost, apply, for_dictation, transcription_prompt,
        };
        apply(&[entry("OpenCode")], VocabularyBoost::Normal);
        let prompt = || transcription_prompt(500).expect("a prompt");
        let shared = prompt();
        hearing(vec![entry("useEffect")], || {
            let heard = for_dictation(prompt);
            let position = |term| heard.find(term).expect(term);
            assert!(position("useEffect") < position("OpenCode"));
            assert_eq!(prompt(), shared, "a meeting hears the shared list");
        });
        assert_eq!(for_dictation(prompt), shared);
    }
}
