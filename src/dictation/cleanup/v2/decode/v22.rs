//! Deterministic Cleanup v2.4 action-level guards ported from `cleanup/itn.py`:
//! - frame-verified sibling-anchor guard for multi-word correction retractions;
//! - semicolon and colon boundary guard for correction runs;
//! - parallel coordination guard for multi-word restart runs ending in `and`/`or`/`nor`;
//! - epistemic zero-complementizer matrix guard (`I was thinking we could...`).

use super::super::itn;
use super::super::render::ends_sentence;
use super::Action;
use super::guards::{CONTRACTED_SUBJ_AUX, RESTART_SUBJECTS};

const CUE_SINGLE_V22: &[&str] = &[
    "sorry",
    "actually",
    "wait",
    "correction",
    "oops",
    "nope",
    "no",
];

const CUE_PHRASES_V22: &[&[&str]] = &[
    &["i", "mean"],
    &["i", "meant"],
    &["no", "wait"],
    &["wait", "no"],
    &["actually", "no"],
    &["no", "sorry"],
    &["or", "rather"],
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
    &["let", "me", "rephrase"],
    &["let", "me", "correct", "that"],
    &["let", "me", "rephrase", "that"],
];

const HARD_ERASE_PHRASES: &[&str] = &[
    "scratch that",
    "strike that",
    "delete that",
    "never mind",
    "let me rephrase",
    "let me correct",
];

const REPARANDUM_FILLERS: &[&str] = &[
    "uh", "um", "er", "ah", "hmm", "mm", "like", "so", "well", "oh", "okay", "ok",
];

const BARE_INVERTED_AUXS: &[&str] = &[
    "do", "does", "did", "is", "are", "was", "were", "have", "has", "had", "can", "could", "will",
    "would", "should",
];

const EXTRA_META_VOCAB: &[&str] = &[
    "let's", "yes", "yeah", "wait", "actually", "sorry", "no", "thinking", "going", "trying",
    "saying", "say", "ask", "if", "to", "about",
];

const TEMPORAL_WORDS: &[&str] = &[
    "hundred",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "am",
    "pm",
    "a.m",
    "p.m",
    "o'clock",
];

const CLAUSE_OR_DASH_END: &[char] = &[',', '.', ';', ':', '?', '!', '\u{2014}', '\u{2013}', '-'];

pub(super) fn norm_v22(word: &str) -> String {
    itn::norm(word).replace('\u{2019}', "'")
}

pub(super) fn is_cue_word_v22(word: &str, hesitations: &[&str]) -> bool {
    CUE_SINGLE_V22.contains(&word)
        || hesitations.contains(&word)
        || CUE_PHRASES_V22.iter().any(|phrase| phrase.contains(&word))
}

/// Earliest retraction cue start index in `norms`, including explicit
/// `<X> not <X>` self-retractions ("in Denver, uh, not Denver, Dallas").
pub(super) fn first_cue_start(norms: &[String]) -> Option<usize> {
    let single = norms
        .iter()
        .position(|word| CUE_SINGLE_V22.contains(&word.as_str()));
    let phrase = CUE_PHRASES_V22
        .iter()
        .filter_map(|phrase| {
            norms
                .windows(phrase.len())
                .position(|window| window.iter().map(String::as_str).eq(phrase.iter().copied()))
        })
        .min();
    let repeated_not = (1..norms.len().saturating_sub(1)).find(|&idx| {
        norms[idx] == "not" && !norms[idx - 1].is_empty() && norms[idx - 1] == norms[idx + 1]
    });
    [single, phrase, repeated_not].into_iter().flatten().min()
}

/// Latest retraction cue end index in `norms`, including explicit `<X> not <X>`
/// self-retractions.
pub(super) fn last_cue_end(norms: &[String]) -> Option<usize> {
    let single = norms
        .iter()
        .rposition(|word| CUE_SINGLE_V22.contains(&word.as_str()));
    let phrase = CUE_PHRASES_V22
        .iter()
        .filter_map(|phrase| {
            norms
                .windows(phrase.len())
                .rposition(|window| window.iter().map(String::as_str).eq(phrase.iter().copied()))
                .map(|at| at + phrase.len() - 1)
        })
        .max();
    let repeated_not = (1..norms.len().saturating_sub(1))
        .rfind(|&idx| {
            norms[idx] == "not" && !norms[idx - 1].is_empty() && norms[idx - 1] == norms[idx + 1]
        })
        .map(|idx| idx + 1);
    [single, phrase, repeated_not].into_iter().flatten().max()
}

fn is_incomplete_meta_vocab(word: &str) -> bool {
    RESTART_SUBJECTS.contains(&word)
        || CONTRACTED_SUBJ_AUX.contains(&word)
        || BARE_INVERTED_AUXS.contains(&word)
        || EXTRA_META_VOCAB.contains(&word)
}

fn is_temporal_or_num(word: &str) -> bool {
    itn::is_ones(word)
        || itn::is_tens(word)
        || itn::is_scale(word)
        || itn::is_ordinal(word)
        || itn::is_amount_word(word)
        || TEMPORAL_WORDS.contains(&word)
}

/// Blocks multi-word deletions before weak cues ("We shipped backend, actually
/// frontend needs tests") unless the retracted span uses a hard erase cue,
/// consists of incomplete meta-speech tokens, contains a number/date/time/unit
/// token, or shares a `>= 2`-char lexical frame anchor with the kept repair.
pub(super) fn lacks_sibling_anchor(
    words: &[&str],
    actions: &[Action],
    corrections: &[usize],
    norms: &[String],
    cue_pos: usize,
    after: usize,
) -> bool {
    if cue_pos < 2 {
        return false;
    }
    let cue_tail = norms[cue_pos..].join(" ");
    if HARD_ERASE_PHRASES
        .iter()
        .any(|phrase| cue_tail.contains(phrase))
    {
        return false;
    }
    let rep_toks: Vec<&str> = norms[..cue_pos]
        .iter()
        .map(String::as_str)
        .filter(|tok| !tok.is_empty() && !REPARANDUM_FILLERS.contains(tok))
        .collect();
    if rep_toks.len() < 2 {
        return false;
    }
    let has_meta_start = rep_toks.iter().all(|tok| is_incomplete_meta_vocab(tok));
    let has_num_or_date = (0..cue_pos).any(|pos| {
        words[corrections[pos]].chars().any(char::is_numeric) || is_temporal_or_num(&norms[pos])
    });
    if has_meta_start || has_num_or_date {
        return false;
    }
    let mut post_kept = Vec::new();
    let mut scan = after;
    while scan < actions.len() && post_kept.len() < rep_toks.len() + 4 {
        if !actions[scan].is_delete() {
            let nw = norm_v22(words[scan]);
            if !nw.is_empty() {
                post_kept.push(nw);
            }
        }
        scan += 1;
    }
    let shares_frame = rep_toks
        .iter()
        .any(|tok| tok.chars().count() >= 2 && post_kept.iter().any(|kept| kept == tok));
    !shares_frame
}

/// Never reaches backward across `;` or `:` ("watcher and the writer; no API
/// changes").
pub(super) fn crosses_semicolon_or_colon(
    words: &[&str],
    corrections: &[usize],
    cue_pos: usize,
) -> bool {
    cue_pos > 0 && (0..cue_pos).any(|pos| words[corrections[pos]].ends_with([';', ':']))
}

pub(super) fn is_epistemic_restart_aux(word: &str) -> bool {
    matches!(word, "thinking" | "wondering" | "guessing" | "assuming")
}

/// Preserves emphatic imperative reduplication ("Don't, don't!") when the first
/// copy was tagged as a single-word restart.
pub(super) fn is_emphatic_dont_reduplication(
    words: &[&str],
    actions: &[Action],
    restarts: &[usize],
    norms: &[String],
    end: usize,
) -> bool {
    let count = actions.len();
    restarts.len() == 1
        && norms[0] == "don't"
        && end < count
        && actions[end] == Action::Keep
        && norm_v22(words[end]) == "don't"
        && (words[restarts[0]].ends_with(',')
            || words[end].ends_with('!')
            || ends_sentence(words[end])
            || end + 1 >= count)
}

/// Preserves parallel coordination ("once on [Friday and] once on, uh, Monday"):
/// a multi-word restart ending in unpunctuated `and`/`or`/`nor` whose
/// pre-conjunction content is not verbatim repeated after the conjunction.
pub(super) fn is_parallel_coordination(
    words: &[&str],
    actions: &[Action],
    restarts: &[usize],
    norms: &[String],
    end: usize,
) -> bool {
    if restarts.len() < 2
        || !matches!(norms.last().map(String::as_str), Some("and" | "or" | "nor"))
        || words[restarts[restarts.len() - 1]].ends_with(CLAUSE_OR_DASH_END)
    {
        return false;
    }
    let pre_non_conj: Vec<&str> = norms[..norms.len() - 1]
        .iter()
        .map(String::as_str)
        .filter(|tok| !tok.is_empty() && !matches!(*tok, "and" | "or" | "nor"))
        .collect();
    if pre_non_conj.is_empty() {
        return false;
    }
    let mut post_kept = Vec::new();
    let mut scan = end;
    while scan < actions.len() && post_kept.len() < restarts.len() + 4 {
        if !actions[scan].is_delete() {
            let nw = norm_v22(words[scan]);
            if !nw.is_empty() {
                post_kept.push(nw);
            }
        }
        scan += 1;
    }
    !pre_non_conj
        .iter()
        .all(|tok| post_kept.iter().any(|kept| kept == tok))
}

/// Preserves unpunctuated zero-complementizer epistemic matrix clauses ("I was
/// thinking we could...", "we were hoping they would...").
pub(super) fn is_epistemic_matrix(
    words: &[&str],
    actions: &[Action],
    restarts: &[usize],
    norms: &[String],
    end: usize,
) -> bool {
    let Some(&last_restart) = restarts.last() else {
        return false;
    };
    if !matches!(
        norms.last().map(String::as_str),
        Some("thinking" | "wondering" | "hoping" | "guessing" | "assuming")
    ) || end != last_restart + 1
        || words[last_restart].ends_with(CLAUSE_OR_DASH_END)
        || end >= actions.len()
        || actions[end] != Action::Keep
    {
        return false;
    }
    let nxt_compl = norm_v22(words[end]);
    let subj_in_run = norms
        .iter()
        .map(String::as_str)
        .find(|tok| RESTART_SUBJECTS.contains(tok))
        .unwrap_or("");
    (RESTART_SUBJECTS.contains(&nxt_compl.as_str()) || nxt_compl == "that")
        && nxt_compl != subj_in_run
}
