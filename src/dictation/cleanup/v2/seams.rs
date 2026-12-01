//! v2.3 seam guards: what a deletion leaves behind at its edges.
//!
//! The tagger decides each word on its own, so two cuts can each be right
//! while the seam between them is wrong. These passes only ever keep more or
//! take one stranded word with the cut, and they run in the v2.2 desktop path
//! alone, after the reference's own guards, so the frozen Round 4 renderer
//! still writes what the Python reference writes:
//! - a cut right after a bare negation at a sentence start drops the
//!   abandoned negation with it ("Not red, actually blue." -> "Blue."),
//!   never leaving it in front of the repair ("not blue"), and stays whole
//!   inside a clause where the negation may belong to its verb ("I did not
//!   say red, actually blue.");
//! - a stranded auxiliary left against a subject contraction ("Do we're",
//!   "Is it's", "Can I'm") goes, with what was deleted between them
//!   ("Do we, we're going" -> "We're going").

use super::decode::{Action, CONTRACTED_SUBJ_AUX};
use super::itn::norm;
use super::render::ends_sentence;

/// Bare negations a correction may leave in front of its repair.
const NEGATIONS: &[&str] = &["not", "never", "no"];

/// Auxiliaries and modals that can never stand directly before a subject
/// contraction in English.
const STRANDED_AUXILIARIES: &[&str] = &[
    "do", "does", "did", "am", "is", "are", "was", "were", "can", "could", "may", "might", "must",
    "shall", "will", "would", "should", "have", "has", "had",
];

/// A word as the recognizer wrote it, with no quote, bracket, or mark.
fn plain_word(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|ch| ch.is_alphabetic() || ch == '\'' || ch == '\u{2019}')
}

/// A correction that takes back what a bare negation introduced at a
/// sentence start ("Not Tuesday, actually Wednesday.") takes the negation
/// with it; inside a clause the negation may modify its own verb ("I did not
/// say Tuesday, actually Wednesday."), so the whole run stays. Either way
/// the line never reads "not Wednesday".
pub(crate) fn guard_negation_pivots(words: &[&str], actions: &mut [Action]) {
    let count = actions.len();
    let mut start = 0;
    while start < count {
        if actions[start] != Action::DeleteCorrection {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < count
            && matches!(
                actions[end],
                Action::DeleteCorrection | Action::DeleteFiller
            )
        {
            end += 1;
        }
        let before = (0..start).rev().find(|&index| !actions[index].is_delete());
        if let Some(before) = before
            && !ends_sentence(words[before])
            && NEGATIONS.contains(&norm(words[before]).as_str())
        {
            let opens_sentence = (0..before)
                .rev()
                .find(|&index| !actions[index].is_delete())
                .is_none_or(|previous| ends_sentence(words[previous]));
            if opens_sentence {
                actions[before] = Action::DeleteCorrection;
            } else {
                for action in &mut actions[start..end] {
                    if *action == Action::DeleteCorrection {
                        *action = Action::Keep;
                    }
                }
            }
        }
        start = end;
    }
}

/// An auxiliary or modal left against a subject contraction ("Do we're",
/// "Is it's", "Can I'm") is no English: the speaker restarted mid-clause and
/// the cut kept the auxiliary. It goes with the deleted words between them,
/// and a promoted sentence start capitalizes the contraction as it renders.
/// Only a seam the cut caused is touched, one with a deletion between the two
/// or one that opens the line, so a run-on the recogniser wrote in one breath
/// ("Here it is We're done") keeps every word it heard.
pub(crate) fn guard_stranded_auxiliaries(words: &[&str], actions: &mut [Action]) {
    let count = actions.len();
    for index in 0..count {
        if actions[index] != Action::Keep
            || !plain_word(words[index])
            || !STRANDED_AUXILIARIES.contains(&norm(words[index]).as_str())
        {
            continue;
        }
        let Some(next) = (index + 1..count).find(|&next| actions[next] == Action::Keep) else {
            continue;
        };
        let opens_line = index == 0 || actions[..index].iter().all(|action| action.is_delete());
        if !opens_line && next == index + 1
            || !plain_word(words[next])
            || !CONTRACTED_SUBJ_AUX.contains(&norm(words[next]).as_str())
            || words[index + 1..next]
                .iter()
                .any(|word| ends_sentence(word))
        {
            continue;
        }
        actions[index] = Action::DeleteRestart;
    }
}

#[cfg(test)]
mod tests {
    use super::super::decode::{Decode, Tag};
    use super::super::render::render_v22;
    use super::*;

    fn render(words: &str, actions: &[Action]) -> String {
        let words: Vec<&str> = words.split_whitespace().collect();
        assert_eq!(words.len(), actions.len(), "{words:?}");
        let tags: Vec<Tag> = actions
            .iter()
            .map(|&action| Tag {
                action,
                ..Tag::KEEP
            })
            .collect();
        render_v22(&words, &tags, &Decode::default())
    }

    #[test]
    fn a_correction_never_strands_a_negation_in_front_of_its_repair() {
        use Action::{DeleteCorrection as C, DeleteFiller as F, Keep as K};
        // A sentence-opening negation went with the clause it introduced.
        assert_eq!(render("Not red, actually blue", &[K, C, C, K]), "Blue");
        assert_eq!(
            render("Not Tuesday, actually Wednesday.", &[K, C, C, K]),
            "Wednesday."
        );
        assert_eq!(
            render("Um, not red, actually blue.", &[F, K, C, C, K]),
            "Blue."
        );
        // Inside a clause the negation may belong to its verb: the run stays
        // whole rather than reading "That is not blue", which says the
        // opposite of what was said.
        let said = "That is not red, actually blue.";
        let actions = [K, K, K, C, C, K];
        assert_eq!(render(said, &actions), said);
        let said = "It's not red, actually blue.";
        let actions = [K, K, C, C, K];
        assert_eq!(render(said, &actions), said);
        // A kept word between the negation and the run leaves the correction
        // alone: "I did not say blue" already reads right.
        assert_eq!(
            render("I did not say red, actually blue.", &[K, K, K, K, C, C, K]),
            "I did not say blue."
        );
        // A hedge is not a pivot: "not actually sure" stays as said.
        let said = "I am not actually sure.";
        assert_eq!(render(said, &[K, K, K, K, K]), said);
        assert_eq!(render(said, &[K, K, K, C, K]), said);
        // A complete negative sentence before a new sentence's correction stays whole.
        assert_eq!(
            render("No. Tuesday, actually Wednesday.", &[K, C, C, K]),
            "No. Wednesday."
        );
        assert_eq!(
            render(
                "I said no. Tuesday, actually Wednesday.",
                &[K, K, K, C, C, K]
            ),
            "I said no. Wednesday."
        );
        assert_eq!(
            render(
                "That is not red, um, actually blue.",
                &[K, K, K, C, F, C, K]
            ),
            "That is not red, actually blue."
        );
        // A correction the speaker opened with its own cue is untouched.
        assert_eq!(
            render("I said red, sorry, blue.", &[K, K, C, C, K]),
            "I said blue."
        );
    }

    #[test]
    fn only_an_incomplete_restart_auxiliary_before_a_subject_contraction_goes() {
        use Action::{DeleteFiller as F, DeleteRestart as R, Keep as K};
        assert_eq!(
            render("Do we're going to ship it", &[K, K, K, K, K, K]),
            "We're going to ship it"
        );
        assert_eq!(render("Is it's green", &[K, K, K]), "It's green");
        assert_eq!(render("Can I'm ready", &[K, K, K]), "I'm ready");

        // The deleted words between the two leave with the auxiliary.
        assert_eq!(
            render("Do we, we're going to ship it", &[K, R, K, K, K, K, K]),
            "We're going to ship it"
        );
        assert_eq!(
            render("Um, could I, I'm ready", &[F, K, R, K, K]),
            "I'm ready"
        );
        assert_eq!(render("Am I, I'm ready", &[K, R, K, K]), "I'm ready");
        assert_eq!(render("Had we, we've gone", &[K, R, K, K]), "We've gone");
        // Deleted words of any kind between them do not hide the seam.
        let said = "Do they, uh, they're going";
        let actions = [K, R, F, K, K];
        assert_eq!(render(said, &actions), "They're going");
        // Valid English keeps its auxiliary.
        for untouched in [
            "Do we ship it today",
            "Is it green",
            "Can they start now",
            "Have we finished",
            "Did she call you",
            "Is that it",
            "Do, we should ship",
            "Here it is We're done",
            "So was they're waiting",
        ] {
            let words: Vec<&str> = untouched.split_whitespace().collect();
            let actions = vec![K; words.len()];
            assert_eq!(render(untouched, &actions), untouched, "{untouched}");
        }
    }
}
