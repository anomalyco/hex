//! On-device cleanup: schema-3 structural decoding with permanent safety.
//! Schema-2 Pure remains available for explicit model overrides and evaluation.

mod atoms;
mod bpe;
mod budget;
mod clock;
mod crf;
mod decode;
pub(crate) mod eval;
mod itn;
mod live;
#[cfg(any(not(target_os = "macos"), test))]
mod onnx;
mod pipeline;
mod post;
mod render;
mod runtime;
mod safety;
mod v3;

use std::time::Instant;

use super::guard::ProtectedTerms;
use super::stage::Skip;
use crate::app_settings::DictationStyle;
use crate::dictation::processor::ProcessingObservation;
use crate::dictation::vocabulary::VocabularyEntry;
use budget::Budget;
use decode::Action;
#[cfg(test)]
use runtime::Scored;

/// The step's name in History and the live log.
pub(super) const PROFILE: &str = "Clean up what I say";

#[cfg(not(test))]
static TAGGER: super::tagger::Tagger<live::Runtime> = super::tagger::Tagger::new(live::Runtime);

/// Loads the model in the background (compiling it the first time on macOS,
/// or optimizing the ONNX graph on Windows and Linux), so the next dictation
/// finds it warm.
#[cfg(not(test))]
pub(super) fn warm() {
    TAGGER.warm();
}

/// Frees the loaded model.
pub(super) fn release() {
    #[cfg(not(test))]
    TAGGER.release();
}

/// Whether the cleanup tagger model is already warm and loaded in memory.
pub(super) fn is_loaded() -> bool {
    #[cfg(not(test))]
    {
        TAGGER.loaded()
    }
    #[cfg(test)]
    {
        false
    }
}

/// Whether the default folder holds the current, validated schema-3 bundle.
pub(super) fn is_installed(folder: &std::path::Path) -> bool {
    if !folder.join(runtime::TOKENIZER).is_file() {
        return false;
    }
    #[cfg(target_os = "macos")]
    let artifact = &super::model::TAGGER_V3_MACOS;
    #[cfg(not(target_os = "macos"))]
    let artifact = &super::model::TAGGER_V3_ONNX;
    if !super::model::pin_matches(folder, artifact) {
        return false;
    }
    let Ok(json) = std::fs::read_to_string(folder.join(runtime::RUNTIME)) else {
        return false;
    };
    if live::schema(Some(&json)) != Ok(3) || v3::config::Config::parse(&json).is_err() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        folder.join("CleanupTaggerV3.mlpackage").is_dir()
    }
    #[cfg(not(target_os = "macos"))]
    {
        folder.join("cleanup_tagger_v3.int8.onnx").is_file()
    }
}

/// Compiles the schema-selected package inside `folder` ahead of the first run.
#[cfg(all(target_os = "macos", not(test)))]
pub(super) fn precompile_macos(folder: &std::path::Path) -> Result<(), Skip> {
    let schema = live::schema_at(folder).map_err(Skip::Failed)?;
    runtime::compiled_for(
        folder,
        if schema == 3 {
            "CleanupTaggerV3.mlpackage"
        } else {
            runtime::PACKAGE
        },
        super::tagger::compile,
    )
    .map(|_| ())
}

#[cfg(not(test))]
pub(super) fn clean(
    text: &str,
    model: Option<crate::transcription::models::TranscriptionModelId>,
    style: Option<DictationStyle>,
    vocabulary: &[VocabularyEntry],
    screen_terms: &[String],
) -> (String, Option<ProcessingObservation>) {
    let vocabulary =
        crate::dictation::vocabulary::merged(vocabulary, &crate::dictation::vocabulary::entries());
    let saved = vocabulary.iter().map(|entry| entry.term.as_str());
    let screen = screen_terms.iter().map(String::as_str);
    let protected = ProtectedTerms::new(saved.clone().chain(screen.clone()));
    let compounds = post::CompoundVocabulary::with_screen(saved, screen);
    // A model still loading (the first dictation after launch) is given
    // the time a load and its warm-up run take; a warm one, time for each
    // of its windows.
    let budget = Budget::for_text(text, TAGGER.loaded());
    let asr = model.map_or(v3::config::Asr::Qwen3, live::asr);
    clean_with_lines(text, &protected, &compounds, budget, |lines, deadline| {
        TAGGER.score(
            lines
                .into_iter()
                .map(|text| live::Input { text, asr, style })
                .collect(),
            deadline,
        )
    })
}

/// A test's dictation is tagged by the stand-in its thread names, and stays
/// as heard without one: no test loads the real model.
#[cfg(test)]
pub(super) fn clean(
    text: &str,
    _model: Option<crate::transcription::models::TranscriptionModelId>,
    _style: Option<DictationStyle>,
    vocabulary: &[VocabularyEntry],
    screen_terms: &[String],
) -> (String, Option<ProcessingObservation>) {
    let Some(tagger) = tests::STAND_IN.with(|tagger| tagger.borrow().clone()) else {
        return (text.to_owned(), None);
    };
    let saved = vocabulary.iter().map(|entry| entry.term.as_str());
    let screen = screen_terms.iter().map(String::as_str);
    let protected = ProtectedTerms::new(saved.clone().chain(screen.clone()));
    let compounds = post::CompoundVocabulary::with_screen(saved, screen);
    clean_with_lines(
        text,
        &protected,
        &compounds,
        Budget::Warm(budget::WARM),
        |lines, _| {
            tagger.map(|delete| {
                lines
                    .iter()
                    .map(|line| {
                        let atoms = atoms::Atoms::new(line);
                        let logits = atoms
                            .items
                            .iter()
                            .map(|atom| {
                                let mut row = v3::Logits::default();
                                row.action[if delete.contains(&itn::norm(atom.core).as_str()) {
                                    3
                                } else {
                                    0
                                }] = 20.;
                                row.case[0] = 20.;
                                row.span[0] = 20.;
                                row
                            })
                            .collect();
                        let mut config = v3::test_config();
                        config.punct_pair.bias[0] = 20.;
                        live::Scored::V3 {
                            logits,
                            config: std::sync::Arc::new(config),
                            asr: v3::config::Asr::Qwen3,
                        }
                    })
                    .collect()
            })
        },
    )
}

/// Stands a schema-3 tagger in for the real one on this test's thread: one that
/// deletes exactly these words as fillers, or one that cannot answer.
#[cfg(test)]
pub(crate) fn stand_in(tagger: Option<Result<&'static [&'static str], Skip>>) {
    tests::STAND_IN.with(|current| *current.borrow_mut() = tagger);
}

/// How many words one cleanup removed, by what they were, and how many the
/// guards kept.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Removed {
    fillers: usize,
    openers: usize,
    restarts: usize,
    corrections: usize,
    protected: usize,
}

/// One cleanup with its model and time budget handed in. `score` answers
/// each line's words by the deadline it is given.
#[cfg(test)]
fn clean_with(
    text: &str,
    protected: &ProtectedTerms,
    compounds: &post::CompoundVocabulary,
    budget: Budget,
    score: impl FnOnce(Vec<Vec<String>>, Instant) -> Result<Vec<Scored>, Skip>,
) -> (String, Option<ProcessingObservation>) {
    clean_with_lines(text, protected, compounds, budget, |lines, deadline| {
        let words = lines
            .iter()
            .map(|line| line.split_whitespace().map(str::to_owned).collect())
            .collect();
        score(words, deadline).map(|scores| scores.into_iter().map(live::Scored::V2).collect())
    })
}

fn clean_with_lines(
    text: &str,
    protected: &ProtectedTerms,
    compounds: &post::CompoundVocabulary,
    budget: Budget,
    score: impl FnOnce(Vec<String>, Instant) -> Result<Vec<live::Scored>, Skip>,
) -> (String, Option<ProcessingObservation>) {
    let started = Instant::now();
    let deadline = started + budget.duration();
    let outcome = tagged(text, protected, compounds, deadline, score);
    let latency_ms = started.elapsed().as_millis() as u64;
    let observation = |fallback| ProcessingObservation {
        profile: PROFILE.into(),
        latency_ms,
        // The tagger runs on this Mac; no OpenCode model is asked.
        model: None,
        fallback,
    };
    match outcome {
        Ok((cleaned, words, changed, removed)) => {
            tracing::info!(
                latency_ms,
                words,
                changed_lines = changed,
                fillers = removed.fillers,
                openers = removed.openers,
                restarts = removed.restarts,
                corrections = removed.corrections,
                protected = removed.protected,
                "dictation cleanup completed"
            );
            (cleaned, Some(observation(None)))
        }
        Err(skip) => {
            let reason = match skip {
                Skip::Late => budget.late(),
                _ => skip.reason(),
            };
            // A late answer's own run time is logged by the tagger when it
            // lands; this is how long the dictation waited.
            tracing::warn!(
                latency_ms,
                budget_ms = budget.duration().as_millis() as u64,
                %reason,
                "dictation cleanup kept the words as heard"
            );
            (text.to_owned(), Some(observation(Some(reason))))
        }
    }
}

/// The cleaned text, how many words were heard, how many lines changed,
/// and what went. Each line is cleaned on its own and keeps the space
/// around it, so spoken formatting's line breaks stay where they are.
fn tagged(
    text: &str,
    protected: &ProtectedTerms,
    compounds: &post::CompoundVocabulary,
    deadline: Instant,
    score: impl FnOnce(Vec<String>, Instant) -> Result<Vec<live::Scored>, Skip>,
) -> Result<(String, usize, usize, Removed), Skip> {
    let lines: Vec<(&str, usize)> = text
        .split('\n')
        .map(|line| (line, line.split_whitespace().count()))
        .collect();
    let asked: Vec<String> = lines
        .iter()
        .filter(|(_, words)| *words != 0)
        .map(|(line, _)| (*line).to_owned())
        .collect();
    let heard = lines.iter().map(|(_, words)| *words).sum();
    if asked.is_empty() {
        return Ok((text.to_owned(), 0, 0, Removed::default()));
    }
    let count = asked.len();
    let scores = score(asked, deadline)?;
    if scores.len() != count {
        return Err(Skip::Failed(
            "the cleanup model answered fewer lines than it was given".into(),
        ));
    }
    let mut scores = scores.into_iter();
    let mut removed = Removed::default();
    let mut changed = 0;
    let mut cleaned = Vec::with_capacity(lines.len());
    for (line, words) in &lines {
        if *words == 0 {
            cleaned.push((*line).to_owned());
            continue;
        }
        let Some(scored) = scores.next() else {
            return Err(Skip::Failed(
                "the cleanup model answered fewer words than it was given".into(),
            ));
        };
        let (rendered, actions, restored) = scored
            .render(line, protected, compounds)
            .map_err(Skip::Failed)?;
        removed.protected += restored;
        for action in actions {
            match action {
                Action::Keep => {}
                Action::DeleteFiller => removed.fillers += 1,
                Action::DeleteOpener => removed.openers += 1,
                Action::DeleteRestart => removed.restarts += 1,
                Action::DeleteCorrection => removed.corrections += 1,
            }
        }
        changed += usize::from(rendered != *line);
        cleaned.push(rendered);
    }
    let joined = cleaned.join("\n");
    let developer = pipeline::finish(&joined);
    if developer != joined {
        changed = changed.max(1);
    }
    Ok((developer, heard, changed, removed))
}

#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod real_model_tests;

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use super::decode::{ACTIONS, CASES, Decode, PUNCTS, SPANS, WordLogits};
    use super::*;

    thread_local! {
        /// The tagger [`stand_in`] named for this thread.
        pub(super) static STAND_IN: RefCell<Option<Result<&'static [&'static str], Skip>>> =
            const { RefCell::new(None) };
    }

    /// A tagger sure that each word in `delete`, read without its
    /// punctuation, is a filler, and sure of nothing else.
    pub(super) fn deleting(delete: &[&str], lines: &[Vec<String>]) -> Vec<Scored> {
        lines
            .iter()
            .map(|words| Scored {
                words: words
                    .iter()
                    .map(|word| {
                        let goes = delete.contains(&itn::norm(word).as_str());
                        let mut action = [-8.0; ACTIONS];
                        action[usize::from(goes)] = 8.0;
                        WordLogits {
                            action,
                            punct: [0.0; PUNCTS],
                            case: [0.0; CASES],
                            span: [0.0; SPANS],
                        }
                    })
                    .collect(),
                decode: Decode::default(),
            })
            .collect()
    }

    fn cleaned(
        text: &str,
        terms: &[&str],
        delete: &'static [&'static str],
    ) -> (String, Option<ProcessingObservation>) {
        let protected = ProtectedTerms::new(terms.iter().copied());
        let compounds = post::CompoundVocabulary::new(terms.iter().copied());
        clean_with(
            text,
            &protected,
            &compounds,
            Budget::Warm(Duration::from_secs(5)),
            |lines, _| Ok(deleting(delete, &lines)),
        )
    }

    #[test]
    fn each_line_is_cleaned_and_its_spacing_and_breaks_stay() {
        let (text, observation) = cleaned(
            "Hi Sam,\n\nUm, the build is green.\n  We can, uh, ship today.  \nThanks",
            &[],
            &["um", "uh"],
        );
        assert_eq!(
            text,
            "Hi Sam,\n\nthe build is green.\n  We can, ship today.  \nThanks"
        );
        let observation = observation.unwrap();
        assert_eq!(observation.profile, "Clean up what I say");
        assert_eq!((observation.model, observation.fallback), (None, None));
        // A clean dictation comes back exactly, spacing included.
        let said = "  Ship it on  Thursday.\n\nThanks!  ";
        assert_eq!(cleaned(said, &[], &[]).0, said);
    }

    /// Permanent safety keeps vocabulary (including saved names), digits, and negations,
    /// however sure the model is.
    #[test]
    fn the_guard_keeps_what_the_model_may_not_remove() {
        let said = "Tell Priya the kubectl rollout did not finish by 5pm.";
        let (text, _) = cleaned(
            said,
            &["Priya", "kubectl"],
            &["priya", "kubectl", "not", "5pm"],
        );
        assert_eq!(text, said);
    }

    #[test]
    fn post_tagger_v21_joins_active_compounds_and_aligns_intra_utterance_emails() {
        let (text, _) = cleaned(
            "Hi Elena Morales, um, switch the stream kit client to Cloud sync and email elena.morals@example.com.",
            &["CloudSync", "stream-kit"],
            &["um"],
        );
        assert_eq!(
            text,
            "Hi Elena Morales, switch the stream-kit client to CloudSync and email elena.morales@example.com."
        );
    }

    #[test]
    fn post_tagger_normalizes_mixed_dot_emails() {
        // Mixed-dot email normalizes and feeds straight into surname alignment.
        let (text, _) = cleaned(
            "Hi Elena Morales, email Elena.morals at example.com.",
            &[],
            &[],
        );
        assert_eq!(text, "Hi Elena Morales, email elena.morales@example.com.");
    }

    #[test]
    fn a_missing_late_or_failing_model_keeps_the_words_as_heard() {
        let said = "Um, so we go";
        let protected = ProtectedTerms::default();
        let compounds = post::CompoundVocabulary::default();
        for (skip, why) in [
            (Skip::NotInstalled, "the cleanup model is not installed"),
            (Skip::Late, "the cleanup took longer than 350 ms"),
            (Skip::Failed("no model".into()), "no model"),
        ] {
            let (text, observation) = clean_with(
                said,
                &protected,
                &compounds,
                Budget::Warm(budget::WARM),
                |_, _| Err(skip),
            );
            assert_eq!(text, said);
            assert_eq!(observation.unwrap().fallback.as_deref(), Some(why));
        }
        // A model still loading past the cold budget says so.
        let (_, observation) = clean_with(said, &protected, &compounds, Budget::Loading, |_, _| {
            Err(Skip::Late)
        });
        assert_eq!(
            observation.unwrap().fallback.as_deref(),
            Some("the cleanup model was still loading after 1000 ms")
        );
        // An answer of the wrong shape is no answer.
        let (text, observation) = clean_with(
            said,
            &protected,
            &compounds,
            Budget::Warm(Duration::from_secs(5)),
            |lines, _| {
                let mut scored = deleting(&["um"], &lines);
                scored[0].words.pop();
                Ok(scored)
            },
        );
        assert_eq!(text, said);
        assert!(observation.unwrap().fallback.is_some());
        let (_, observation) = clean_with(
            said,
            &protected,
            &compounds,
            Budget::Warm(Duration::from_secs(5)),
            |_, _| Ok(Vec::new()),
        );
        assert!(observation.unwrap().fallback.is_some());
        // Nothing said asks nothing.
        let (text, _) = clean_with(
            " \n ",
            &protected,
            &compounds,
            Budget::Warm(Duration::from_secs(5)),
            |_, _| panic!("asked about no words"),
        );
        assert_eq!(text, " \n ");
    }
}
