//! The cleaned line: the words as heard with the decoded deletions taken
//! out, the tagged spans written, and the edges of each gap repaired.
//!
//! Untouched words keep the recogniser's own punctuation and capitals
//! unless the model's case and punctuation heads are asked to rewrite them.
//! Around a deletion a promoted sentence start is capitalized, a dangling
//! leading comma is dropped, and a deleted word's sentence mark moves onto
//! the word before it. If every word would go, the line stays as heard.
//!
//! A line-for-line port of the reference's `apply_cleanup` (`itn.py`),
//! held to it by `parity_tests`: 600 recorded cases across every tag.

use std::sync::LazyLock;

use regex::Regex;

use super::decode::{
    Action, Case, Decode, Punct, Span, Tag, collapse_bridged_stutters, guard_corrections,
    guard_paired_fillers, guard_restarts,
};
use super::itn::{self, Kind, format_with_punctuation, norm};

static ENDS_IN_PUNCTUATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[,.?!;:]$").expect("a fixed pattern compiles"));
/// Never capitalized at a promoted sentence start: addresses, paths,
/// camelCase, and dotted names ("alex@acme.com", "useState", "acme.com").
static PATH_LIKE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[@/:_]|[a-z][A-Z]|\w\.\w").expect("a fixed pattern compiles"));
/// Dotted words such as domains, filenames, versions, or dotted abbreviations
/// ("example.com", "billing.ts", "v2.2", "e.g").
static DOTTED_WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\w\.\w").expect("a fixed pattern compiles"));

const CLOSERS: &[char] = &['"', '\'', '(', ')', '[', ']', '}', '\u{201d}', '\u{2019}'];
const OPENERS: &[char] = &['"', '\'', '(', '[', '{', '\u{201c}', '\u{2018}', '`'];
const DANGLING: &[char] = &[',', ';', ':', '-', '\u{2014}', '\u{2013}'];
const TRAILING: &[char] = &[',', '.', '?', '!', ';', ':'];
/// The right single quote a recognizer may write for an apostrophe.
const CURLY: char = '\u{2019}';

/// Minimum contiguous kept words with zero sentence-ending punctuation before
/// high-confidence `PERIOD`/`QUESTION` tags are rescued.
const RUNON_RESCUE_MIN_WORDS: usize = 15;
/// Minimum softmax probability in basis points (8_500 = 0.85) for rescuing a
/// `PERIOD` or `QUESTION` tag inside a long unpunctuated run-on.
const RUNON_RESCUE_MIN_PROB_BPS: u16 = 8_500;
/// Common undotted abbreviations that must never receive a rescued period.
const RESCUE_ABBREVS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "etc", "approx", "dept", "inc", "ltd",
    "corp", "fig", "vol",
];
/// Closed-class function words that cannot grammatically repeat verbatim
/// side-by-side within a clause (articles, conjunctions, non-object possessive
/// determiners, pure subject pronouns, and subject+auxiliary contractions).
const IMMEDIATE_STUTTER_WORDS: &[&str] = &[
    "the", "a", "an", "and", "but", "or", "because", "although", "unless", "whether", "our",
    "your", "their", "its", "i", "we", "she", "they", "i'm", "we're", "you're", "they're", "it's",
    "that's", "there's", "i've", "we've", "you've", "they've", "i'd", "we'd", "you'd", "they'd",
    "i'll", "we'll", "you'll", "they'll",
];
/// Negative and auxiliary contractions that also cannot repeat side by side
/// without a pause ("Don't don't do that"), collapsed only without the comma
/// that marks an emphatic repeat ("Don't, don't!").
const IMMEDIATE_CONTRACTION_STUTTER_WORDS: &[&str] = &[
    "don't",
    "doesn't",
    "didn't",
    "can't",
    "won't",
    "wouldn't",
    "shouldn't",
    "couldn't",
    "isn't",
    "aren't",
    "wasn't",
    "weren't",
    "haven't",
    "hasn't",
];

/// The sentence mark a word ends with, behind any closing quote or bracket.
fn terminal(word: &str) -> Option<char> {
    word.trim_end_matches(CLOSERS)
        .chars()
        .next_back()
        .filter(|last| ".?!".contains(*last))
}

pub(super) fn ends_sentence(word: &str) -> bool {
    terminal(word).is_some()
}

/// Whether a word's first letter is a capital, before any digit.
fn starts_upper(word: &str) -> bool {
    word.chars()
        .find(|ch| ch.is_alphabetic() || ch.is_ascii_digit())
        .is_some_and(char::is_uppercase)
}

fn capitalize_first_letter(word: &str) -> String {
    match word.char_indices().find(|(_, ch)| ch.is_alphabetic()) {
        Some((at, ch)) if !ch.is_uppercase() => {
            let mut out = String::with_capacity(word.len() + 2);
            out.push_str(&word[..at]);
            out.extend(ch.to_uppercase());
            out.push_str(&word[at + ch.len_utf8()..]);
            out
        }
        _ => word.to_owned(),
    }
}

/// A kept word rewritten by the case and punctuation heads.
fn recased(word: &str, tag: Tag) -> String {
    let core = word.trim_end_matches(TRAILING);
    let mut out = match tag.case {
        Case::Keep => core.to_owned(),
        Case::Lower => core.to_lowercase(),
        Case::Upper => core.to_uppercase(),
        Case::Title => {
            let mut chars = core.chars();
            match chars.next() {
                Some(first) => first
                    .to_uppercase()
                    .chain(chars.as_str().to_lowercase().chars())
                    .collect(),
                None => String::new(),
            }
        }
    };
    out.push_str(tag.punct.text());
    out
}

/// A tagged span starting at `start`, formatted, and how many words it
/// took: the span's own words, or a span the model split in two and this
/// joins ("twenty" + "five milligrams", "eighteen hundred" + "and" + "fifty
/// dollars", "eight" + "twenty one"). `out` is what was kept so far: a link
/// or address may take its last word back ("notebook.app" + "slash new").
fn span_at(
    words: &[&str],
    actions: &[Action],
    spans: &[Span],
    start: usize,
    kind: Kind,
    out: &mut Vec<String>,
) -> Option<(String, usize)> {
    let count = words.len();
    let live = |index: usize| index < count && !actions[index].is_delete();
    let run_from = |from: usize, inside: Span| {
        let mut end = from;
        while live(end) && spans[end] == inside {
            end += 1;
        }
        end
    };
    let end = run_from(start + 1, Span::Inside(kind));
    let formatted = |kind: Kind, to: usize| format_with_punctuation(kind, &words[start..to]);
    let open_end = |index: usize| !ENDS_IN_PUNCTUATION.is_match(words[index - 1]);

    if matches!(kind, Kind::Number | Kind::Unit)
        && live(end)
        && matches!(
            spans[end],
            Span::Begin(Kind::Unit) | Span::Inside(Kind::Unit)
        )
    {
        let to = run_from(end + 1, Span::Inside(Kind::Unit));
        if let Some(piece) = formatted(Kind::Unit, to) {
            return Some((piece, to - start));
        }
    }
    if kind == Kind::Number
        && end + 1 < count
        && live(end)
        && spans[end] == Span::Outside
        && norm(words[end]) == "and"
        && open_end(end)
        && live(end + 1)
        && matches!(
            spans[end + 1],
            Span::Begin(Kind::Number) | Span::Inside(Kind::Number)
        )
    {
        let to = run_from(end + 2, Span::Inside(Kind::Number));
        if let Some(previous) = out.last()
            && !ENDS_IN_PUNCTUATION.is_match(previous)
            && matches!(norm(words[start]).as_str(), "hundred" | "thousand")
        {
            let prev_norm = norm(previous);
            if itn::is_ones(&prev_norm) || itn::is_tens(&prev_norm) {
                let mut tokens: Vec<&str> = vec![previous.as_str()];
                tokens.extend_from_slice(&words[start..to]);
                if let Some(piece) = format_with_punctuation(Kind::Number, &tokens) {
                    out.pop();
                    return Some((piece, to - start));
                }
            }
        }
        if let Some(piece) = formatted(Kind::Number, to) {
            return Some((piece, to - start));
        }
    }
    if kind == Kind::Number
        && spans[start] == Span::Inside(Kind::Number)
        && live(end)
        && spans[end] == Span::Begin(Kind::Number)
        && open_end(end)
    {
        let to = run_from(end + 1, Span::Inside(Kind::Number));
        if let Some(piece) = formatted(Kind::Number, to) {
            return Some((piece, to - start));
        }
    }
    if matches!(kind, Kind::Url | Kind::Email)
        && let Some(previous) = out.last()
        && !ends_sentence(previous)
        && matches!(
            norm(words[start]).as_str(),
            "slash" | "forward" | "dot" | "at"
        )
    {
        let mut tokens: Vec<&str> = vec![previous.as_str()];
        tokens.extend_from_slice(&words[start..end]);
        if let Some(piece) = format_with_punctuation(kind, &tokens) {
            out.pop();
            return Some((piece, end - start));
        }
    }
    if matches!(kind, Kind::Number | Kind::Unit)
        && let Some(previous) = out.last()
        && !ENDS_IN_PUNCTUATION.is_match(previous)
        && norm(words[start]) == "point"
    {
        let prev_norm = norm(previous);
        if itn::is_ones(&prev_norm) || itn::is_tens(&prev_norm) {
            let mut tokens: Vec<&str> = vec![previous.as_str()];
            tokens.extend_from_slice(&words[start..end]);
            if let Some(piece) = format_with_punctuation(kind, &tokens) {
                out.pop();
                return Some((piece, end - start));
            }
        }
    }
    if matches!(spans[start], Span::Begin(_)) || end - start >= 2 {
        // Never split a spoken compound across digits and words: neither the
        // tail ("twenty [six hours]") nor the head ("[four] hundred twelve").
        let previous = out.last().map(|word| norm(word)).unwrap_or_default();
        let last = norm(words[end - 1]);
        let following = if live(end) && spans[end] == Span::Outside && open_end(end) {
            norm(words[end])
        } else {
            String::new()
        };
        let first = norm(words[start]);
        let prev_open = out
            .last()
            .is_some_and(|word| !ENDS_IN_PUNCTUATION.is_match(word));
        let all_digit_span = words[start..end]
            .iter()
            .all(|word| itn::is_digit_word(&norm(word)));
        let splits_compound = matches!(kind, Kind::Number | Kind::Unit)
            && ((itn::is_digit_word(&first)
                && (itn::is_tens(&previous)
                    || matches!(previous.as_str(), "hundred" | "thousand" | "million")))
                || (matches!(
                    first.as_str(),
                    "hundred" | "thousand" | "million" | "billion" | "point"
                ) && (itn::is_ones(&previous) || itn::is_tens(&previous)))
                || matches!(
                    following.as_str(),
                    "hundred" | "thousand" | "million" | "billion" | "point"
                )
                || (itn::is_tens(&last) && itn::is_digit_word(&following))
                || (kind == Kind::Number
                    && all_digit_span
                    && ((prev_open && itn::is_digit_word(&previous))
                        || itn::is_digit_word(&following))));
        if !splits_compound && let Some(piece) = formatted(kind, end) {
            return Some((piece, end - start));
        }
    }
    None
}

/// What happens to each word once openers are kept (unless the decode
/// deletes them) and every correction carries its cue.
fn guarded(words: &[&str], tags: &[Tag], decode: &Decode) -> Vec<Action> {
    let mut actions: Vec<Action> = tags
        .iter()
        .map(|tag| match tag.action {
            Action::DeleteOpener if !decode.delete_openers => Action::Keep,
            action => action,
        })
        .collect();
    guard_corrections(words, &mut actions);
    guard_restarts(words, &mut actions);
    guard_paired_fillers(words, &mut actions);
    collapse_bridged_stutters(words, &mut actions);
    actions
}

/// Collapses immediate verbatim repetitions of closed-class function words
/// ("the the", "we we", "and and", "I'm I'm") that cannot occur legitimately
/// side-by-side, skipping quoted/bracketed/hyphenated/digit tokens and
/// sentence boundaries.
fn collapse_immediate_function_stutters(words: &[&str], tags: &[Tag], actions: &mut [Action]) {
    let count = actions.len();
    for index in 0..count.saturating_sub(1) {
        if actions[index] != Action::Keep
            || actions[index + 1] != Action::Keep
            || tags[index].span != Span::Outside
            || tags[index + 1].span != Span::Outside
        {
            continue;
        }
        let first = words[index];
        let second = words[index + 1];
        if first.starts_with(OPENERS)
            || second.starts_with(OPENERS)
            || first.ends_with(CLOSERS)
            || first.contains('-')
            || second.contains('-')
            || first.chars().any(|ch| ch.is_ascii_digit())
            || second.chars().any(|ch| ch.is_ascii_digit())
        {
            continue;
        }
        // Allow at most a trailing comma on the first copy ("the, the"); never
        // collapse across sentence marks, colons, semicolons, or dashes.
        let first_core = first.strip_suffix(',').unwrap_or(first);
        if first_core.is_empty()
            || !first_core
                .chars()
                .all(|ch| ch.is_alphabetic() || ch == '\'' || ch == '\u{2019}')
        {
            continue;
        }
        let left = norm(first).replace(CURLY, "'");
        let right = norm(second).replace(CURLY, "'");
        if left.is_empty() || left != right {
            continue;
        }
        let contraction =
            IMMEDIATE_CONTRACTION_STUTTER_WORDS.contains(&left.as_str()) && !first.ends_with(',');
        if contraction || IMMEDIATE_STUTTER_WORDS.contains(&left.as_str()) {
            actions[index] = Action::DeleteRestart;
        }
    }
}

/// Whether a kept word inside an unpunctuated run-on is safe to receive a
/// rescued `.` or `?` suffix: skips URLs, paths, emails, dotted tokens,
/// abbreviations, and already-punctuated words.
fn is_rescue_eligible(word: &str) -> bool {
    if word.is_empty() || ends_sentence(word) || word.ends_with('\n') {
        return false;
    }
    if !word.chars().next_back().is_some_and(char::is_alphanumeric) {
        return false;
    }
    if word.contains(['@', '/', '\\', ':']) || DOTTED_WORD.is_match(word) {
        return false;
    }
    let lowered = norm(word);
    !lowered.is_empty() && !RESCUE_ABBREVS.contains(&lowered.as_str())
}

/// Rescues high-confidence `PERIOD` / `QUESTION` predictions from the model's
/// `punct_after` head strictly inside contiguous runs of `>= 15` kept words
/// with zero sentence-ending punctuation, capitalizing the next kept word
/// (respecting `PATH_LIKE`).
fn rescue_runon_punctuation(out: &mut [String], meta: &[(Punct, u16, bool)]) {
    debug_assert_eq!(out.len(), meta.len());
    let len = out.len();
    let mut cursor = 0;
    while cursor < len {
        while cursor < len && (ends_sentence(&out[cursor]) || out[cursor].ends_with('\n')) {
            cursor += 1;
        }
        let run_start = cursor;
        while cursor < len && !ends_sentence(&out[cursor]) && !out[cursor].ends_with('\n') {
            cursor += 1;
        }
        let run_end = cursor;
        if run_end - run_start < RUNON_RESCUE_MIN_WORDS {
            continue;
        }
        for index in run_start..run_end {
            let (punct, prob_bps, skip_span) = meta[index];
            let mark = match punct {
                Punct::Period => '.',
                Punct::Question => '?',
                _ => continue,
            };
            if skip_span || prob_bps < RUNON_RESCUE_MIN_PROB_BPS || !is_rescue_eligible(&out[index])
            {
                continue;
            }
            out[index].push(mark);
            if let Some(next) = out.get_mut(index + 1)
                && !next.is_empty()
                && !PATH_LIKE.is_match(next)
            {
                *next = capitalize_first_letter(next);
            }
        }
    }
}

fn guarded_v22(words: &[&str], tags: &[Tag], decode: &Decode) -> Vec<Action> {
    let mut actions = guarded(words, tags, decode);
    super::seams::guard_negation_pivots(words, &mut actions);
    super::seams::guard_stranded_auxiliaries(words, &mut actions);
    collapse_immediate_function_stutters(words, tags, &mut actions);
    actions
}

/// What happens to each word as [`render_v22`] writes the line. When every
/// word would go, none does.
pub(crate) fn actions_v22(words: &[&str], tags: &[Tag], decode: &Decode) -> Vec<Action> {
    let mut actions = guarded_v22(words, tags, decode);
    if actions.iter().all(|action| action.is_delete()) {
        actions.fill(Action::Keep);
    }
    actions
}

/// The cleaned line for `words` as heard and each word's tag (frozen Round 4
/// parity contract).
pub(crate) fn render(words: &[&str], tags: &[Tag], decode: &Decode) -> String {
    render_inner(words, tags, decode, false)
}

/// The cleaned line with v2.2 desktop post-processing: spoken time meridiem
/// preservation, conservative long run-on punctuation rescue, immediate
/// closed-class function-word stutter collapse, and the v2.3 seam guards
/// ([super::seams]).
pub(super) fn render_v22(words: &[&str], tags: &[Tag], decode: &Decode) -> String {
    render_inner(words, tags, decode, true)
}

fn render_inner(words: &[&str], tags: &[Tag], decode: &Decode, v22: bool) -> String {
    let count = words.len();
    if count == 0 {
        return String::new();
    }
    let actions = if v22 {
        guarded_v22(words, tags, decode)
    } else {
        guarded(words, tags, decode)
    };
    if actions.iter().all(|action| action.is_delete()) {
        return words.join(" ");
    }
    let spans: Vec<Span> = tags.iter().map(|tag| tag.span).collect();

    let mut out: Vec<String> = Vec::with_capacity(count);
    let mut out_meta: Vec<(Punct, u16, bool)> = Vec::with_capacity(count);
    let mut deleted_correction: Vec<&str> = Vec::new();
    let mut meridiem_repairs: Vec<(usize, String)> = Vec::new();
    let mut index = 0;
    let mut after_gap = false;
    let mut gap_terminal: Option<char> = None;
    let mut gap_end: Option<char> = None;
    let mut sentence_start = true;
    while index < count {
        if actions[index].is_delete() {
            if v22 && actions[index] == Action::DeleteCorrection {
                deleted_correction.push(words[index]);
            }
            after_gap = true;
            gap_end = terminal(words[index]);
            if gap_end.is_some() {
                gap_terminal = gap_end;
            }
            index += 1;
            continue;
        }
        // "Thanks, um. See you": a deleted word's sentence mark, followed
        // by a new sentence, moves onto the kept word before the gap.
        if after_gap
            && !decode.apply_case_punct
            && starts_upper(words[index])
            && let (Some(mark), Some(last)) = (gap_end, out.last_mut())
            && !ends_sentence(last)
            && !last.ends_with('\n')
        {
            let kept = last.trim_end_matches([',', ';', ':']).len();
            last.truncate(kept);
            last.push(mark);
            sentence_start = true;
        }
        let pending_meridiem = if v22 && !deleted_correction.is_empty() {
            let found = super::post::deleted_time_meridiem(&deleted_correction);
            deleted_correction.clear();
            found
        } else {
            None
        };
        let span = spans[index]
            .kind()
            .filter(|_| decode.use_itn)
            .and_then(|kind| span_at(words, &actions, &spans, index, kind, &mut out));
        // `span_at` may have popped `out.last()` to join with the previous token.
        out_meta.truncate(out.len());
        if let Some((mut piece, taken)) = span {
            if sentence_start && after_gap {
                piece = piece.trim_start_matches(DANGLING).to_owned();
            }
            if !piece.is_empty() {
                if let Some(meridiem) = pending_meridiem {
                    meridiem_repairs.push((out.len(), meridiem));
                }
                sentence_start = ends_sentence(&piece);
                let tail_tag = tags[index + taken - 1];
                let non_prose = matches!(
                    spans[index].kind(),
                    Some(Kind::Email | Kind::Url | Kind::Code)
                );
                out.push(piece);
                out_meta.push((tail_tag.punct, tail_tag.punct_prob_bps, non_prose));
            }
            after_gap = false;
            gap_terminal = None;
            index += taken;
            continue;
        }
        let mut word = words[index].to_owned();
        if decode.apply_case_punct {
            word = recased(&word, tags[index]);
        } else if after_gap && sentence_start {
            word = word.trim_start_matches(DANGLING).to_owned();
            if !word.is_empty() && !PATH_LIKE.is_match(&word) {
                word = capitalize_first_letter(&word);
            }
        }
        if !word.is_empty() {
            if let Some(meridiem) = pending_meridiem {
                meridiem_repairs.push((out.len(), meridiem));
            }
            sentence_start = ends_sentence(&word) || word.ends_with('\n');
            out.push(word);
            out_meta.push((tags[index].punct, tags[index].punct_prob_bps, false));
        }
        after_gap = false;
        gap_terminal = None;
        index += 1;
    }
    // "Ship it, um." keeps its period.
    if after_gap
        && let (Some(mark), Some(last)) = (gap_terminal, out.last_mut())
        && !ends_sentence(last)
    {
        let kept = last.trim_end_matches([',', ';', ':']).len();
        last.truncate(kept);
        last.push(mark);
    }
    if out.is_empty() {
        return words.join(" ");
    }
    super::clock::clock_times(&mut out);
    if v22 && !meridiem_repairs.is_empty() {
        super::post::restore_meridiems(&mut out, &meridiem_repairs);
    }
    if v22 && !decode.apply_case_punct {
        rescue_runon_punctuation(&mut out, &out_meta);
    }
    let mut line = String::new();
    for word in &out {
        line.push_str(word);
        if !(word.ends_with('\n') || word.ends_with("\n- ")) {
            line.push(' ');
        }
    }
    line.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::super::decode::{Punct, Tag};
    use super::*;

    fn tagged(actions: &[Action], spans: &[Span]) -> Vec<Tag> {
        actions
            .iter()
            .zip(spans)
            .map(|(&action, &span)| Tag {
                action,
                span,
                ..Tag::KEEP
            })
            .collect()
    }

    fn cleaned(words: &str, actions: &[Action], spans: &[Span]) -> String {
        let words: Vec<&str> = words.split_whitespace().collect();
        render(&words, &tagged(actions, spans), &Decode::default())
    }

    #[test]
    fn a_deletion_leaves_a_sentence_that_reads_right() {
        use Action::{DeleteFiller as F, Keep as K};
        let o = Span::Outside;
        assert_eq!(
            cleaned(
                "Done. Um, ,next we ship it, uh.",
                &[K, F, K, K, K, K, F],
                &[o; 7]
            ),
            "Done. Next we ship it."
        );
        // Paired discourse fillers ("I mean", "you know") never half-delete
        // into "I we should" when one word stays (e.g. an opener).
        assert_eq!(
            cleaned(
                "I mean we should ship it.",
                &[Action::DeleteOpener, F, K, K, K, K],
                &[o; 6]
            ),
            "I mean we should ship it."
        );
        assert_eq!(
            cleaned("I mean we should ship it.", &[F, F, K, K, K, K], &[o; 6]),
            "We should ship it."
        );
        assert_eq!(
            cleaned("way, way better", &[Action::DeleteRestart, K, K], &[o; 3]),
            "way, way better"
        );
        // A deleted word's sentence mark moves back before a new sentence,
        // never doubled, never before a lowercase continuation.
        assert_eq!(
            cleaned("Thanks, um. See you", &[K, F, K, K], &[o; 4]),
            "Thanks. See you"
        );
        assert_eq!(
            cleaned("some ums um. Okay", &[K, K, F, K], &[o; 4]),
            "some ums. Okay"
        );
        assert_eq!(cleaned("Done. um? Next", &[K, F, K], &[o; 3]), "Done. Next");
        assert_eq!(
            cleaned("went to the, uh. store", &[K, K, K, F, K], &[o; 5]),
            "went to the, store"
        );
        // Every word would go: the line stays as heard.
        assert_eq!(cleaned("Um, uh.", &[F, F], &[o; 2]), "Um, uh.");
        // An opener stays unless the decode deletes openers.
        let opener = [Action::DeleteOpener, Action::DeleteOpener, K, K];
        assert_eq!(
            cleaned("Okay, so ship it.", &opener, &[o; 4]),
            "Okay, so ship it."
        );
        let words: Vec<&str> = "Okay, so write a function.".split_whitespace().collect();
        let openers = Decode {
            delete_openers: true,
            ..Decode::default()
        };
        let actions = [Action::DeleteOpener, Action::DeleteOpener, K, K, K];
        assert_eq!(
            render(&words, &tagged(&actions, &[o; 5]), &openers),
            "Write a function."
        );
    }

    /// One live dictation, line by line: each reads as said, minus its
    /// disfluencies.
    #[test]
    fn a_dictation_with_every_kind_of_disfluency_reads_right() {
        use Action::{DeleteCorrection as C, DeleteFiller as F, DeleteRestart as R, Keep as K};
        let o = Span::Outside;
        let keep = |count| vec![K; count];
        // A deleted sentence start capitalizes the next word.
        assert_eq!(
            cleaned(
                "Um, can you, uh, can you send me the, like, the final deck before three?",
                &[F, R, R, F, K, K, K, K, R, F, K, K, K, K, K],
                &[o; 15]
            ),
            "Can you send me the final deck before three?"
        );
        // An address, a dotted name, or camelCase keeps its own case.
        for (heard, want) in [
            ("Um, sam@example.com is mine.", "sam@example.com is mine."),
            ("Uh, example.com is down.", "example.com is down."),
            ("Um, useState breaks here.", "useState breaks here."),
        ] {
            assert_eq!(cleaned(heard, &[F, K, K, K], &[o; 4]), want);
        }
        // A dotted clock time gets its colon.
        assert_eq!(
            cleaned(
                "Let's meet on Tuesday. No wait Thursday at 2.30.",
                &[K, K, K, C, C, C, K, K, K],
                &[o; 9]
            ),
            "Let's meet on Thursday at 2:30."
        );
        assert_eq!(
            cleaned("Call me at 10.15 tomorrow", &keep(5), &[o; 5]),
            "Call me at 10:15 tomorrow"
        );
        assert_eq!(
            cleaned(
                "at two thirty.",
                &keep(3),
                &[o, Span::Begin(Kind::Number), Span::Inside(Kind::Number)]
            ),
            "at 2:30."
        );
        // A restart never leaves a broken imperative.
        let said = "I was going to email him, actually let's just drop it in Slack.";
        let mut restart = vec![R; 4];
        restart.extend(keep(9));
        assert_eq!(cleaned(said, &restart, &[o; 13]), said);
        let said = "I was gonna email him actually let's just drop it in Slack";
        let mut restart = vec![K, R, R];
        restart.extend(keep(9));
        assert_eq!(cleaned(said, &restart, &[o; 12]), said);
        assert_eq!(
            cleaned(
                "We wanted to, um, call Sam first.",
                &[R, R, R, F, K, K, K],
                &[o; 7]
            ),
            "We wanted to, call Sam first."
        );
        // A real restart before a new clause or its own repeat still goes.
        assert_eq!(
            cleaned(
                "I was going to, let's just call him.",
                &[R, R, R, R, K, K, K, K],
                &[o; 8]
            ),
            "Let's just call him."
        );
        assert_eq!(
            cleaned(
                "I was going to, I'll just call him.",
                &[R, R, R, R, K, K, K, K],
                &[o; 8]
            ),
            "I'll just call him."
        );
        assert_eq!(
            cleaned(
                "can you, uh, can you send it",
                &[R, R, F, K, K, K, K],
                &[o; 7]
            ),
            "Can you send it"
        );
        assert_eq!(
            cleaned(
                "We've we're going to need a bigger boat.",
                &[R, K, K, K, K, K, K, K],
                &[o; 8]
            ),
            "We're going to need a bigger boat."
        );
    }

    #[test]
    fn only_tagged_spans_are_written_and_split_spans_are_joined() {
        use Kind::{Email, Number, Unit, Url};
        use Span::{Begin as B, Inside as I, Outside as O};
        let keep = |count| vec![Action::Keep; count];
        assert_eq!(
            cleaned(
                "Latency is two hundred fifty milliseconds, not two hundred.",
                &keep(9),
                &[O, O, B(Unit), I(Unit), I(Unit), I(Unit), O, O, O]
            ),
            "Latency is 250 milliseconds, not two hundred."
        );
        assert_eq!(
            cleaned(
                "Call five five five zero one.",
                &keep(6),
                &[O, I(Number), I(Number), I(Number), I(Number), I(Number)]
            ),
            "Call 55501."
        );
        for middle in [B(Unit), I(Unit)] {
            assert_eq!(
                cleaned(
                    "not twenty five milligrams",
                    &keep(4),
                    &[O, B(Number), middle, I(Unit)]
                ),
                "not 25 milligrams"
            );
        }
        assert_eq!(
            cleaned("from twenty six hours", &keep(4), &[O, O, B(Unit), I(Unit)]),
            "from twenty six hours"
        );
        assert_eq!(
            cleaned(
                "Open notebook.app slash new.",
                &keep(4),
                &[O, O, I(Url), I(Url)]
            ),
            "Open notebook.app/new."
        );
        assert_eq!(
            cleaned(
                "Email ops at northwind.io.",
                &keep(4),
                &[O, O, I(Email), I(Email)]
            ),
            "Email ops@northwind.io."
        );
        assert_eq!(
            cleaned(
                "at eight twenty one.",
                &keep(4),
                &[O, I(Number), B(Number), I(Number)]
            ),
            "at 8:21."
        );
        assert_eq!(
            cleaned(
                "rent is eighteen hundred and fifty dollars,",
                &keep(7),
                &[O, O, B(Number), I(Number), O, B(Number), I(Number)]
            ),
            "rent is $1,850,"
        );
        // Without ITN the words stay as heard.
        let words: Vec<&str> = vec!["two", "hundred"];
        let plain = Decode {
            use_itn: false,
            ..Decode::default()
        };
        assert_eq!(
            render(&words, &tagged(&keep(2), &[B(Number), I(Number)]), &plain),
            "two hundred"
        );
    }

    #[test]
    fn the_case_and_punctuation_heads_rewrite_kept_words_when_asked() {
        let words = ["hello", "WORLD", "how", "are", "you", "ok"];
        let mut tags = vec![Tag::KEEP; 6];
        tags[0].case = Case::Title;
        tags[1].case = Case::Lower;
        tags[1].punct = Punct::Period;
        tags[2].case = Case::Title;
        tags[4].punct = Punct::Question;
        tags[5].case = Case::Upper;
        tags[5].punct = Punct::Bullet;
        let rewrite = Decode {
            apply_case_punct: true,
            ..Decode::default()
        };
        assert_eq!(
            render(&words, &tags, &rewrite),
            "Hello world. How are you? OK\n-"
        );
        assert_eq!(
            render(&words, &tags, &Decode::default()),
            "hello WORLD how are you ok"
        );
    }

    #[test]
    fn runon_punctuation_rescue_only_fires_on_long_unpunctuated_runs_with_high_confidence() {
        let decode = Decode::default();

        // 14 words (< 15): even with 0.99 PERIOD/QUESTION, stays completely untouched.
        let short_words: Vec<&str> =
            "we should check the build first then ask if the tests are green today"
                .split_whitespace()
                .collect();
        assert_eq!(short_words.len(), 14);
        let mut short_tags = vec![Tag::KEEP; short_words.len()];
        short_tags[5].punct = Punct::Period;
        short_tags[5].punct_prob_bps = 9_900;
        short_tags[13].punct = Punct::Question;
        short_tags[13].punct_prob_bps = 9_900;
        assert_eq!(
            render_v22(&short_words, &short_tags, &decode),
            short_words.join(" ")
        );

        // Already-punctuated 20-word dictation (runs of 9 and 9 words): stays untouched.
        let punct_words: Vec<&str> = concat!(
            "we checked the build logs early this morning already. ",
            "then we reviewed the draft plan with the whole team."
        )
        .split_whitespace()
        .collect();
        let mut punct_tags = vec![Tag::KEEP; punct_words.len()];
        punct_tags[4].punct = Punct::Period;
        punct_tags[4].punct_prob_bps = 9_800;
        punct_tags[14].punct = Punct::Question;
        punct_tags[14].punct_prob_bps = 9_800;
        assert_eq!(
            render_v22(&punct_words, &punct_tags, &decode),
            punct_words.join(" ")
        );

        // 19-word unpunctuated run-on: high-confidence PERIOD and QUESTION rescue,
        // capitalizing the next word (unless PATH_LIKE), while low-confidence and
        // non-terminal marks stay untouched.
        let long_words: Vec<&str> = concat!(
            "we should check the build first then review useState ",
            "and can we ship the release branch before Friday afternoon"
        )
        .split_whitespace()
        .collect();
        assert_eq!(long_words.len(), 19);
        let mut long_tags = vec![Tag::KEEP; long_words.len()];
        // High-confidence PERIOD after "first" (5) -> capitalizes "then" -> "Then".
        long_tags[5].punct = Punct::Period;
        long_tags[5].punct_prob_bps = 9_200;
        // High-confidence PERIOD after "review" (7) -> next word is PATH_LIKE "useState" (stays lowercase).
        long_tags[7].punct = Punct::Period;
        long_tags[7].punct_prob_bps = 9_100;
        // Below-threshold PERIOD (8_499 < 8_500) after "and" (9) -> ignored.
        long_tags[9].punct = Punct::Period;
        long_tags[9].punct_prob_bps = 8_499;
        // High-confidence COMMA after "branch" (15) -> ignored by rescue.
        long_tags[15].punct = Punct::Comma;
        long_tags[15].punct_prob_bps = 9_900;
        // High-confidence QUESTION at final word "afternoon" (18) -> rescued.
        long_tags[18].punct = Punct::Question;
        long_tags[18].punct_prob_bps = 9_600;

        assert_eq!(
            render_v22(&long_words, &long_tags, &decode),
            concat!(
                "we should check the build first. Then review. useState ",
                "and can we ship the release branch before Friday afternoon?"
            )
        );
        // Frozen Round 4 parity renderer ignores punct_after when apply_case_punct is false.
        assert_eq!(
            render(&long_words, &long_tags, &decode),
            long_words.join(" ")
        );
    }

    #[test]
    fn runon_punctuation_rescue_skips_urls_paths_emails_abbrevs_and_punctuated_words() {
        let decode = Decode::default();
        let words: Vec<&str> = concat!(
            "please ask Dr Smith to check example.com and src/main.rs ",
            "and alex@example.com right away, then confirm the build status today"
        )
        .split_whitespace()
        .collect();
        assert!(words.len() >= 15);
        let mut tags = vec![Tag::KEEP; words.len()];
        for index in [2, 6, 8, 10, 12] {
            // "Dr", "example.com", "src/main.rs", "alex@example.com", "away,"
            tags[index].punct = Punct::Period;
            tags[index].punct_prob_bps = 9_900;
        }
        // Only plain final word "today" should receive a rescued period.
        let last = words.len() - 1;
        tags[last].punct = Punct::Period;
        tags[last].punct_prob_bps = 9_500;
        assert_eq!(
            render_v22(&words, &tags, &decode),
            concat!(
                "please ask Dr Smith to check example.com and src/main.rs ",
                "and alex@example.com right away, then confirm the build status today."
            )
        );
    }

    #[test]
    fn immediate_closed_class_function_stutters_collapse_safely_in_v22() {
        let decode = Decode::default();
        let keep_all = |line: &str| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let tags = vec![Tag::KEEP; words.len()];
            (
                render_v22(&words, &tags, &decode),
                render(&words, &tags, &decode),
            )
        };

        assert_eq!(keep_all("The the build is green.").0, "The build is green.");
        assert_eq!(
            keep_all("We we should check the, the metrics and and ship it.").0,
            "We should check the metrics and ship it."
        );
        assert_eq!(
            keep_all("I'm I'm ready because because it's it's green.").0,
            "I'm ready because it's green."
        );
        // Frozen Round 4 renderer keeps them unchanged.
        assert_eq!(
            keep_all("The the build is green.").1,
            "The the build is green."
        );

        // Legitimate grammatical, emphatic, or quoted repetitions stay untouched.
        for untouched in [
            "He had had enough.",
            "I know that that works.",
            "What it is is clear.",
            "No, no, wait until Friday.",
            "Yes, yes, very, very fast.",
            "The repo I pushed to to test it.",
            r#"The "the" tag stays."#,
        ] {
            assert_eq!(keep_all(untouched).0, untouched, "{untouched}");
        }
    }

    #[test]
    fn a_repeated_negative_contraction_collapses_without_its_emphatic_comma() {
        let decode = Decode::default();
        let keep_all = |line: &str| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let tags = vec![Tag::KEEP; words.len()];
            (
                render_v22(&words, &tags, &decode),
                render(&words, &tags, &decode),
            )
        };

        for (heard, want) in [
            ("Don't don't do that.", "Don't do that."),
            ("I can't can't ship it.", "I can't ship it."),
            ("It won't won't work.", "It won't work."),
            ("We shouldn't shouldn't wait.", "We shouldn't wait."),
            ("It isn't isn't ready.", "It isn't ready."),
            (
                "Don\u{2019}t don\u{2019}t do that.",
                "Don\u{2019}t do that.",
            ),
        ] {
            assert_eq!(keep_all(heard).0, want, "{heard}");
            // The frozen Round 4 renderer leaves both copies.
            assert_eq!(keep_all(heard).1, heard, "{heard}");
        }

        // A comma marks the emphatic repeat the speaker meant ("Don't, don't!").
        for untouched in ["Don't, don't!", "Can't, can't!", "Don't, don't do that."] {
            assert_eq!(keep_all(untouched).0, untouched, "{untouched}");
        }
    }
}
