//! Action-level guards over decoded cleanup tags: correction cue validation,
//! restart prefix protection, paired discourse fillers, bridged stutters, and
//! vocabulary/entity protection.

use super::super::super::guard::{CleanupGuard, Protection};
use super::super::super::words::Words;
use super::{Action, Tag};

const CUE_WORDS: &[&str] = &[
    "sorry",
    "actually",
    "wait",
    "rather",
    "correction",
    "oops",
    "nope",
    "no",
];
const CUE_PHRASES: &[&[&str]] = &[
    &["i", "mean"],
    &["i", "meant"],
    &["no", "wait"],
    &["scratch", "that"],
    &["strike", "that"],
    &["delete", "that"],
    &["never", "mind"],
    &["my", "bad"],
    &["hold", "on"],
    &["i'm", "sorry"],
    &["make", "that"],
    &["make", "it"],
    &["change", "that", "to"],
    &["let", "me", "correct", "that"],
    &["let", "me", "rephrase", "that"],
];
/// Hesitations a correction may carry besides its cue.
const HESITATIONS: &[&str] = &["um", "uh", "er", "erm", "ah", "hmm", "like"];
/// Discourse markers, never what a correction takes back on their own:
/// "Okay, sorry," takes nothing back.
const DISCOURSE: &[&str] = &["oh", "okay", "ok", "alright", "well", "so", "right", "yeah"];
/// How many kept words may separate a correction from a cue-less piece of
/// the same reparandum.
const SPLIT_WINDOW: usize = 3;

/// Contracted subject + auxiliary forms ("it's", "we're", "I've").
pub(crate) const CONTRACTED_SUBJ_AUX: &[&str] = &[
    "i'm", "we're", "you're", "he's", "she's", "they're", "it's", "that's", "there's", "i'd",
    "we'd", "you'd", "they'd", "i'll", "we'll", "you'll", "they'll", "i've", "we've", "you've",
    "they've",
];
/// Subjects a restart may take back with its auxiliaries.
pub(super) const RESTART_SUBJECTS: &[&str] = &[
    "i", "we", "you", "he", "she", "they", "it", "i'm", "we're", "you're", "he's", "she's",
    "they're", "it's", "that's", "there's", "i'd", "we'd", "you'd", "they'd", "i'll", "we'll",
    "you'll", "they'll", "i've", "we've", "you've", "they've",
];
/// Auxiliaries and modals that lead into a bare verb: "was going to", "needs to".
const RESTART_AUXILIARIES: &[&str] = &[
    "was", "were", "am", "is", "are", "be", "been", "going", "gonna", "to", "wanna", "want",
    "wants", "wanted", "gotta", "got", "have", "had", "has", "will", "would", "should", "could",
    "can", "might", "may", "must", "need", "needs", "needed", "try", "tries", "trying", "tried",
    "just", "plan", "plans", "planned", "planning", "hoping", "meant", "supposed",
];
/// Words that open a new clause, besides subjects, auxiliaries,
/// hesitations and discourse markers: a restart before one is a real one
/// ("I was going to, let's").
const RESTART_CLAUSE_OPENERS: &[&str] = &[
    "let's", "lets", "let", "and", "but", "or", "then", "maybe", "no", "not", "never", "the", "a",
    "an", "this", "that", "there", "here", "what", "how", "why", "when", "where", "who", "if",
    "please", "actually",
];
/// Conversational or emphatic reduplications that stay even if tagged as a
/// restart ("very, very", "way, way", "ha ha", "bye bye", "blah blah").
const EMPHATIC_REDUPLICATIONS: &[&str] = &["very", "really", "way", "ha", "bye", "blah"];
/// Linking words inside X-prep-X / X-and-X idioms ("back to back", "one on one", "more and more").
const REDUPLICATIVE_LINKS: &[&str] = &["to", "by", "on", "in", "for", "after", "and", "or"];
/// Closed-class words a single unpunctuated mid-clause restart may remove without a repeat.
const SINGLE_RESTART_EXTRA_FUNC: &[&str] = &[
    "in", "on", "at", "to", "for", "with", "of", "from", "by", "as", "into", "about", "my", "our",
    "your", "his", "her", "their", "its", "some", "any", "all", "one", "do", "does", "did",
    "don't", "doesn't", "didn't", "can't", "won't", "isn't", "aren't",
];
/// Two-word discourse fillers that must go or stay together ("I mean", "you know").
const PAIRED_FILLER_PHRASES: &[(&str, &str)] = &[("i", "mean"), ("you", "know")];
/// Words immediately before unpunctuated "like" where "like" is the verb or a comparison.
const STRICT_CONTENT_LIKE_PREV: &[&str] = &[
    "look",
    "looks",
    "looked",
    "sound",
    "sounds",
    "sounded",
    "feel",
    "feels",
    "felt",
    "seem",
    "seems",
    "seemed",
    "would",
    "i'd",
    "you'd",
    "we'd",
    "they'd",
    "don't",
    "didn't",
    "doesn't",
    "something",
    "anything",
    "nothing",
    "someone",
    "anyone",
    "everyone",
    "more",
    "less",
];
const SUBJ_PRONOUNS: &[&str] = &["i", "we", "you", "they", "he", "she"];
const INVERTED_MODALS: &[&str] = &[
    "can",
    "could",
    "should",
    "would",
    "will",
    "do",
    "does",
    "did",
    "can't",
    "couldn't",
    "shouldn't",
    "won't",
    "what",
    "how",
    "why",
    "when",
    "where",
];
/// Words that stay even when a deleted filler separates two copies ("very, um, very").
const BRIDGE_STUTTER_EXEMPT: &[&str] = &[
    "very", "really", "way", "ha", "bye", "blah", "so", "no", "yes", "yeah", "okay", "ok", "good",
    "wait", "stop", "please", "never", "ever", "many", "much", "far", "long", "more", "again",
    "over", "had", "that", "is", "do", "in", "on", "out", "up", "maybe", "probably", "perhaps",
    "honestly", "might", "roughly", "kinda", "sorta", "think", "guess", "suppose", "seem", "seems",
    "pretty", "kind", "sort",
];

/// Where the last cue in `norms` ends, if there is one.
fn last_cue_end(norms: &[String]) -> Option<usize> {
    let single = norms
        .iter()
        .rposition(|word| CUE_WORDS.contains(&word.as_str()));
    let phrase = CUE_PHRASES
        .iter()
        .filter_map(|phrase| {
            norms
                .windows(phrase.len())
                .rposition(|window| window.iter().map(String::as_str).eq(phrase.iter().copied()))
                .map(|at| at + phrase.len() - 1)
        })
        .max();
    single.max(phrase)
}

fn is_cue_word(word: &str) -> bool {
    CUE_WORDS.contains(&word)
        || HESITATIONS.contains(&word)
        || CUE_PHRASES.iter().any(|phrase| phrase.contains(&word))
}

/// Whether `words` consists solely of explicit repair cues, hesitations, or
/// discourse markers and carries at least one cue ("wait", "sorry", "no wait",
/// "I mean").
pub(crate) fn is_cue_token_run(words: &[&str]) -> bool {
    let norms: Vec<String> = words
        .iter()
        .map(|word| super::super::itn::norm(word))
        .collect();
    !norms.is_empty()
        && last_cue_end(&norms).is_some()
        && norms.iter().all(|word| {
            !word.is_empty() && (is_cue_word(word) || DISCOURSE.contains(&word.as_str()))
        })
}

/// Every run of correction deletions, with the fillers inside it, must
/// take something back, say so, and leave its repair and the sentence
/// around it whole.
pub(crate) fn guard_corrections(words: &[&str], actions: &mut [Action]) {
    guard_corrections_with(words, actions, false);
}

pub(crate) fn guard_corrections_v22(words: &[&str], actions: &mut [Action]) {
    guard_corrections_with(words, actions, true);
}

fn guard_corrections_with(words: &[&str], actions: &mut [Action], v22: bool) {
    let count = actions.len();
    let mut cueless = vec![false; count];
    let mut start = 0;
    while start < count {
        if actions[start] != Action::DeleteCorrection {
            start += 1;
            continue;
        }
        let mut end = start;
        let mut corrections = Vec::new();
        while end < count
            && matches!(
                actions[end],
                Action::DeleteCorrection | Action::DeleteFiller
            )
        {
            if actions[end] == Action::DeleteCorrection {
                corrections.push(end);
            }
            end += 1;
        }
        let norms: Vec<String> = corrections
            .iter()
            .map(|&index| {
                if v22 {
                    super::v22::norm_v22(words[index])
                } else {
                    super::super::itn::norm(words[index])
                }
            })
            .collect();
        let cue_end_opt = if v22 {
            super::v22::last_cue_end(&norms)
        } else {
            last_cue_end(&norms)
        };
        let Some(cue_end) = cue_end_opt else {
            for &index in &corrections {
                actions[index] = Action::Keep;
                cueless[index] = true;
            }
            start = end;
            continue;
        };
        for (position, &index) in corrections.iter().enumerate().skip(cue_end + 1) {
            if !HESITATIONS.contains(&norms[position].as_str()) {
                actions[index] = Action::Keep;
            }
        }
        let taken_back = norms[..=cue_end].iter().any(|word| {
            let cue = if v22 {
                super::v22::is_cue_word_v22(word, HESITATIONS)
            } else {
                is_cue_word(word)
            };
            !word.is_empty() && !cue && !DISCOURSE.contains(&word.as_str())
        });
        let mut last_deleted = start;
        while last_deleted + 1 < end && actions[last_deleted + 1].is_delete() {
            last_deleted += 1;
        }
        let before = (0..start).rev().find(|&index| !actions[index].is_delete());
        let after = (last_deleted + 1..count)
            .find(|&index| !actions[index].is_delete())
            .unwrap_or(count);
        let leaves_open = before.is_some_and(|before| {
            super::super::render::ends_sentence(words[last_deleted])
                && !super::super::render::ends_sentence(words[before])
        });
        let mut split = false;
        for back in (start.saturating_sub(SPLIT_WINDOW)..start).rev() {
            if cueless[back] {
                split = true;
                break;
            }
            if super::super::render::ends_sentence(words[back]) {
                break;
            }
        }
        let strands_affirmative = norms.iter().any(|word| word == "no")
            && before.is_some_and(|before| {
                matches!(
                    super::super::itn::norm(words[before]).as_str(),
                    "yes" | "yeah"
                ) && (before == 0 || super::super::render::ends_sentence(words[before - 1]))
            });
        let v22_blocked = v22 && {
            let cue_pos = super::v22::first_cue_start(&norms).unwrap_or(0);
            super::v22::lacks_sibling_anchor(words, actions, &corrections, &norms, cue_pos, after)
                || super::v22::crosses_semicolon_or_colon(words, &corrections, cue_pos)
        };
        if !taken_back || leaves_open || split || strands_affirmative || v22_blocked {
            for index in corrections {
                actions[index] = Action::Keep;
            }
        }
        start = end;
    }
}

fn is_restart_aux(word: &str, v22: bool) -> bool {
    RESTART_AUXILIARIES.contains(&word) || (v22 && super::v22::is_epistemic_restart_aux(word))
}

fn opens_clause(word: &str, v22: bool) -> bool {
    RESTART_SUBJECTS.contains(&word)
        || is_restart_aux(word, v22)
        || HESITATIONS.contains(&word)
        || DISCOURSE.contains(&word)
        || RESTART_CLAUSE_OPENERS.contains(&word)
}

/// Whether a word's first letter is lowercase, before any digit.
fn starts_lower(word: &str) -> bool {
    word.chars()
        .find(|ch| ch.is_alphabetic() || ch.is_ascii_digit())
        .is_some_and(char::is_lowercase)
}

/// Every run of restart deletions, with the fillers inside it, is kept
/// when it takes back only a subject and its auxiliaries and a bare verb
/// follows: "[I was going to] email him" would leave "Email him", and "I
/// [was gonna] email him" would leave "I email him". A run before a new
/// clause ("I was going to, let's") or its own repeat ("can you, uh, can
/// you send") still goes. The reference's `_guard_restart_runs`.
pub(crate) fn guard_restarts(words: &[&str], actions: &mut [Action]) {
    guard_restarts_with(words, actions, false);
}

pub(crate) fn guard_restarts_v22(words: &[&str], actions: &mut [Action]) {
    guard_restarts_with(words, actions, true);
}

fn guard_restarts_with(words: &[&str], actions: &mut [Action], v22: bool) {
    let count = actions.len();
    let mut start = 0;
    while start < count {
        if actions[start] != Action::DeleteRestart {
            start += 1;
            continue;
        }
        let mut end = start;
        let mut restarts = Vec::new();
        while end < count && matches!(actions[end], Action::DeleteRestart | Action::DeleteFiller) {
            if actions[end] == Action::DeleteRestart {
                restarts.push(end);
            }
            end += 1;
        }
        let norms: Vec<String> = restarts
            .iter()
            .map(|&index| {
                if v22 {
                    super::v22::norm_v22(words[index])
                } else {
                    super::super::itn::norm(words[index])
                }
            })
            .collect();
        if !norms.is_empty()
            && norms
                .iter()
                .all(|word| EMPHATIC_REDUPLICATIONS.contains(&word.as_str()))
        {
            for index in restarts {
                actions[index] = Action::Keep;
            }
            start = end;
            continue;
        }
        if v22 && super::v22::is_emphatic_dont_reduplication(words, actions, &restarts, &norms, end)
        {
            actions[restarts[0]] = Action::Keep;
            start = end;
            continue;
        }
        if !norms.is_empty()
            && restarts.iter().zip(&norms).all(|(&index, word)| {
                super::super::itn::is_digit_word(word)
                    && !words[index].ends_with([',', '.', '?', '!', ';', ':'])
            })
        {
            for index in restarts {
                actions[index] = Action::Keep;
            }
            start = end;
            continue;
        }
        if restarts.len() == 1
            && !(v22 && super::v22::is_epistemic_matrix(words, actions, &restarts, &norms, end))
        {
            let index = restarts[0];
            let word = words[index];
            let norm = &norms[0];
            let at_clause_edge =
                index == 0 || words[index - 1].ends_with([',', '.', '?', '!', ';', ':']);
            let has_pause_or_cutoff =
                word.ends_with('-') || word.ends_with([',', '.', '?', '!', ';', ':']);
            let next1 = if end < count && actions[end] == Action::Keep {
                super::super::itn::norm(words[end])
            } else {
                String::new()
            };
            let next2 = if end + 1 < count && actions[end + 1] == Action::Keep {
                super::super::itn::norm(words[end + 1])
            } else {
                String::new()
            };
            let is_repeated = !norm.is_empty() && (norm == &next1 || norm == &next2);
            let is_func =
                opens_clause(norm, v22) || SINGLE_RESTART_EXTRA_FUNC.contains(&norm.as_str());
            if !at_clause_edge && !has_pause_or_cutoff && !is_repeated && !is_func {
                actions[index] = Action::Keep;
                start = end;
                continue;
            }
        }
        if restarts.len() == 2
            && restarts[1] == restarts[0] + 1
            && end < count
            && actions[end] == Action::Keep
            && REDUPLICATIVE_LINKS.contains(&norms[1].as_str())
            && norms[0] == super::super::itn::norm(words[end])
            && !is_restart_aux(&norms[0], v22)
            && !super::super::render::ends_sentence(words[restarts[0]])
            && !super::super::render::ends_sentence(words[restarts[1]])
        {
            for index in restarts {
                actions[index] = Action::Keep;
            }
            start = end;
            continue;
        }
        if v22
            && (super::v22::is_parallel_coordination(words, actions, &restarts, &norms, end)
                || super::v22::is_epistemic_matrix(words, actions, &restarts, &norms, end))
        {
            for index in restarts {
                actions[index] = Action::Keep;
            }
            start = end;
            continue;
        }
        let prefix_only = norms
            .iter()
            .all(|word| RESTART_SUBJECTS.contains(&word.as_str()) || is_restart_aux(word, v22))
            && norms.iter().any(|word| {
                is_restart_aux(word, v22) || CONTRACTED_SUBJ_AUX.contains(&word.as_str())
            });
        let bare_verb = end < count && actions[end] == Action::Keep && {
            let next = super::super::itn::norm(words[end]);
            !next.is_empty()
                && next.chars().all(char::is_alphabetic)
                && starts_lower(words[end])
                && !opens_clause(&next, v22)
        };
        let last = restarts[restarts.len() - 1];
        if prefix_only && bare_verb && !super::super::render::ends_sentence(words[last]) {
            for index in restarts {
                actions[index] = Action::Keep;
            }
        }
        start = end;
    }
}

/// Never half-deletes "I mean" or "you know": when one word stays and the
/// other would go as a filler or non-stutter restart, both stay so the line
/// never reads "I we should" or "you it works". Verbatim single-word stutters
/// ("I, I mean it", "I mean mean it") still go.
pub(crate) fn guard_paired_fillers(words: &[&str], actions: &mut [Action]) {
    let count = actions.len();
    for index in 0..count.saturating_sub(1) {
        if super::super::render::ends_sentence(words[index]) {
            continue;
        }
        let first = super::super::itn::norm(words[index]);
        let second = super::super::itn::norm(words[index + 1]);
        if !PAIRED_FILLER_PHRASES.contains(&(first.as_str(), second.as_str())) {
            continue;
        }
        if (first.as_str(), second.as_str()) == ("i", "mean")
            && index > 0
            && super::super::render::ends_sentence(words[index - 1])
            && actions[index] == Action::DeleteFiller
            && actions[index + 1] == Action::DeleteFiller
        {
            actions[index] = Action::Keep;
            actions[index + 1] = Action::Keep;
            continue;
        }
        match (actions[index], actions[index + 1]) {
            (Action::Keep, Action::DeleteFiller) | (Action::DeleteFiller, Action::Keep) => {
                actions[index] = Action::Keep;
                actions[index + 1] = Action::Keep;
            }
            (Action::Keep, Action::DeleteRestart) => {
                let second_stutter =
                    index + 2 < count && super::super::itn::norm(words[index + 2]) == second;
                if !second_stutter {
                    actions[index] = Action::Keep;
                    actions[index + 1] = Action::Keep;
                }
            }
            (Action::DeleteRestart, Action::Keep) => {
                let first_stutter = index > 0
                    && actions[index - 1] == Action::Keep
                    && !super::super::render::ends_sentence(words[index - 1])
                    && super::super::itn::norm(words[index - 1]) == first;
                if !first_stutter {
                    actions[index] = Action::Keep;
                    actions[index + 1] = Action::Keep;
                }
            }
            _ => {}
        }
    }
    for index in 1..count {
        if actions[index] != Action::DeleteFiller || super::super::itn::norm(words[index]) != "like"
        {
            continue;
        }
        if words[index].ends_with(',') || words[index - 1].ends_with([',', ';', ':', '.', '?', '!'])
        {
            continue;
        }
        let prev = super::super::itn::norm(words[index - 1]);
        if STRICT_CONTENT_LIKE_PREV.contains(&prev.as_str()) {
            actions[index] = Action::Keep;
        } else if SUBJ_PRONOUNS.contains(&prev.as_str()) {
            let prev2 = if index >= 2 && !super::super::render::ends_sentence(words[index - 2]) {
                super::super::itn::norm(words[index - 2])
            } else {
                String::new()
            };
            if !INVERTED_MODALS.contains(&prev2.as_str()) {
                actions[index] = Action::Keep;
            }
        }
    }
}

/// When a deleted filler or restart run sits immediately between two
/// identical kept words ("and I [you know] I think", "the, [the,] the file"),
/// drops the first copy too so removing the filler never leaves a duplicate.
pub(crate) fn collapse_bridged_stutters(words: &[&str], actions: &mut [Action]) {
    let count = actions.len();
    let mut start = 0;
    while start < count {
        if !matches!(actions[start], Action::DeleteFiller | Action::DeleteRestart) {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < count && matches!(actions[end], Action::DeleteFiller | Action::DeleteRestart) {
            end += 1;
        }
        if start > 0
            && end < count
            && actions[start - 1] == Action::Keep
            && actions[end] == Action::Keep
            && !super::super::render::ends_sentence(words[start - 1])
            && !words[start - 1].contains('-')
            && !words[start - 1].chars().any(|ch| ch.is_ascii_digit())
        {
            let previous = super::super::itn::norm(words[start - 1]);
            let following = super::super::itn::norm(words[end]);
            if !previous.is_empty()
                && previous == following
                && !BRIDGE_STUTTER_EXEMPT.contains(&previous.as_str())
            {
                actions[start - 1] = Action::DeleteRestart;
            }
        }
        start = end;
    }
}

/// Keeps every run of deletions outside a correction, whole, when the
/// guard protects any of its words, unless a restart run is said verbatim
/// again right after it ("can't we can't we"). A content adverb is left to
/// the model, which was measured to keep every hedge: "actually" is also a
/// cue.
pub(crate) fn protect(words: &Words, tags: &mut [Tag], guard: &CleanupGuard<'_>) -> usize {
    let heard: Vec<&str> = words.iter().collect();
    let protections = guard.protections(words);
    let protected = |index: usize| {
        protections
            .get(index)
            .copied()
            .flatten()
            .is_some_and(|protection| protection != Protection::Adverb)
    };
    let mut kept = 0;
    let mut start = 0;
    while start < tags.len() {
        let action = tags[start].action;
        if !action.is_delete() || action == Action::DeleteCorrection {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < tags.len() && tags[end].action == action {
            end += 1;
        }
        let verbatim_stutter = action == Action::DeleteRestart && {
            let len = end - start;
            let mut next = end;
            while next < tags.len() && tags[next].action == Action::DeleteFiller {
                next += 1;
            }
            let norms: Vec<String> = heard[start..end]
                .iter()
                .map(|word| super::super::itn::norm(word))
                .collect();
            let bare_negation = norms.len() == 1
                && matches!(norms[0].as_str(), "no" | "not" | "never")
                || norms
                    .iter()
                    .all(|word| EMPHATIC_REDUPLICATIONS.contains(&word.as_str()));
            !bare_negation
                && next + len <= tags.len()
                && !heard[start..end]
                    .iter()
                    .any(|word| super::super::render::ends_sentence(word))
                && tags[next..next + len]
                    .iter()
                    .all(|tag| tag.action == Action::Keep)
                && norms.iter().all(|word| !word.is_empty())
                && (0..len)
                    .all(|offset| super::super::itn::norm(heard[next + offset]) == norms[offset])
        };
        if !verbatim_stutter && (start..end).any(protected) {
            for tag in &mut tags[start..end] {
                tag.action = Action::Keep;
            }
            kept += end - start;
        }
        start = end;
    }
    kept
}
