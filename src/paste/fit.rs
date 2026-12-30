//! Labs › Fit dictation to the cursor: a pasted dictation's first capital
//! and final period follow the text already around the cursor.
//!
//! A single word loses the period the recognizer gives every clip. When the
//! app names the text around the cursor, a dictation that lands inside a
//! sentence starts lowercase and drops a final period the following text
//! would contradict, and one that starts a sentence gets its capital (and,
//! in full-sentence styles, its period). Only common English words lose a
//! capital, so names ("Obsidian"), acronyms, and "I" keep theirs. Without
//! the surrounding text the capitals stay exactly as dictated.
//!
//! Pure text in and out, so every OS tests it; only macOS reads the text
//! around the cursor and pastes through it.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::app_settings::DictationStyle;

/// `text` fitted to the focused app's text around the cursor, read as the
/// paste commits. With the lab off nothing is read and `text` is unchanged.
#[cfg(target_os = "macos")]
pub(crate) fn at_cursor(text: &str) -> String {
    if !crate::labs::fit_to_cursor() {
        return text.to_string();
    }
    let caret = crate::dictation::context::frontmost_pid()
        .and_then(crate::accessibility::insertion::text_at_insertion);
    let around = caret.as_ref().map(|caret| Around {
        before: &caret.before,
        after: &caret.after,
    });
    fit(text, around, ends_sentences(crate::labs::dictation_style()))
}

/// Whether a dictation style ends sentences with a period, so a fitted
/// sentence may gain one. Casual, Notes, and Verbatim leave them as they are.
fn ends_sentences(style: Option<DictationStyle>) -> bool {
    !matches!(
        style,
        Some(DictationStyle::Casual | DictationStyle::Notes | DictationStyle::Verbatim)
    )
}

/// The text on either side of the insertion point: before the selection a
/// paste replaces, and after it.
pub(crate) struct Around<'a> {
    pub(crate) before: &'a str,
    pub(crate) after: &'a str,
}

/// `text` fitted to where it lands. `around` is `None` when the app didn't
/// name the text around the cursor. `end_sentences` is whether the dictation
/// style ends sentences with a period, so a missing one may be added.
pub(crate) fn fit(text: &str, around: Option<Around<'_>>, end_sentences: bool) -> String {
    let single = word_count(text) == 1;
    let mut text = if single {
        without_final_period(text)
    } else {
        text.to_string()
    };
    let Some(around) = around else {
        return text;
    };
    match place(around.before, around.after) {
        Place::EmptyField if single => text = lowercased_start(&text),
        Place::EmptyField => {}
        Place::SentenceStart => {
            text = capitalized_start(&text);
            let ends_open = text
                .trim_end()
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
            if end_sentences
                && !single
                && ends_open
                && !around.before.trim().is_empty()
                && next_starts_sentence(around.after)
            {
                text = format!("{}.", text.trim_end());
            }
        }
        Place::InsideSentence => text = lowercased_start(&text),
    }
    if continues_sentence(around.after) {
        text = without_final_period(&text);
    }
    text
}

#[derive(Debug, PartialEq)]
enum Place {
    /// Nothing before or after the cursor.
    EmptyField,
    /// The start of the field, a line, or a sentence.
    SentenceStart,
    /// After a word or clause punctuation, inside a sentence.
    InsideSentence,
}

fn place(before: &str, after: &str) -> Place {
    let trimmed = before.trim_end_matches([' ', '\t', '\u{a0}']);
    if trimmed.is_empty() {
        return if after.trim().is_empty() {
            Place::EmptyField
        } else {
            Place::SentenceStart
        };
    }
    if trimmed.ends_with(['\n', '\r', '\u{2028}', '\u{2029}'])
        || trimmed.trim_end_matches(CLOSERS).ends_with(SENTENCE_ENDS)
    {
        Place::SentenceStart
    } else {
        Place::InsideSentence
    }
}

const SENTENCE_ENDS: &[char] = &['.', '?', '!', '…', '。', '？', '！'];

/// Closing quotes and brackets that may follow a sentence's end.
const CLOSERS: &[char] = &['"', '\'', '”', '’', ')', ']', '}', '»'];

/// Whether the text after the cursor carries on the sentence a dictation
/// lands in, so a period at the dictation's end would split it.
fn continues_sentence(after: &str) -> bool {
    after
        .trim_start_matches([' ', '\t', '\u{a0}'])
        .chars()
        .next()
        .is_some_and(|next| {
            next.is_lowercase()
                || next.is_ascii_digit()
                || matches!(
                    next,
                    ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '…' | '”' | '’' | '»'
                )
        })
}

/// Whether the text after the cursor is empty or starts a new sentence or
/// line, so a sentence dictated before it may end with a period.
fn next_starts_sentence(after: &str) -> bool {
    let rest = after.trim_start_matches([' ', '\t', '\u{a0}']);
    match rest.chars().next() {
        None => true,
        Some(next) => next.is_uppercase() || matches!(next, '\n' | '\r'),
    }
}

fn word_count(text: &str) -> usize {
    text.split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .count()
}

/// `text` without one final period, unless it ends an ellipsis or an
/// abbreviation with dots inside ("U.S.", "e.g.").
fn without_final_period(text: &str) -> String {
    let trimmed = text.trim_end();
    let Some(body) = trimmed.strip_suffix('.') else {
        return text.to_string();
    };
    let last_word = body.rsplit(char::is_whitespace).next().unwrap_or_default();
    if body.ends_with('.') || last_word.contains('.') {
        return text.to_string();
    }
    body.to_string()
}

/// The byte index of `text`'s first letter, when only opening quotes or
/// brackets come before it, and the leading word starting there.
fn leading_word(text: &str) -> Option<(usize, &str)> {
    let index = text.find(|c: char| !matches!(c, '"' | '\'' | '“' | '‘' | '(' | '[' | '«'))?;
    let rest = &text[index..];
    if !rest.starts_with(char::is_alphabetic) {
        return None;
    }
    let end = rest
        .find(|c: char| !(c.is_alphabetic() || c == '\'' || c == '’'))
        .unwrap_or(rest.len());
    // A word glued to digits, a path, an address, or code is left alone.
    if rest[end..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '/' | '@')) {
        return None;
    }
    Some((index, &rest[..end]))
}

/// `text` with its leading word lowercased, when that word is a common
/// English word capitalized only because it opened the dictation.
fn lowercased_start(text: &str) -> String {
    let Some((index, word)) = leading_word(text) else {
        return text.to_string();
    };
    let mut letters = word.chars();
    let starts_capital = letters.next().is_some_and(char::is_uppercase);
    if !starts_capital || letters.any(char::is_uppercase) {
        return text.to_string();
    }
    let key = word.to_lowercase().replace('’', "'");
    if COMMON_WORDS.binary_search(&key.as_str()).is_err() {
        return text.to_string();
    }
    replace_first(text, index, char::to_lowercase)
}

/// `text` with its leading word capitalized, unless that word carries a
/// capital of its own past the first letter ("iPhone", "macOS").
fn capitalized_start(text: &str) -> String {
    let Some((index, word)) = leading_word(text) else {
        return text.to_string();
    };
    let mut letters = word.chars();
    let starts_lowercase = letters.next().is_some_and(char::is_lowercase);
    if !starts_lowercase || letters.any(char::is_uppercase) {
        return text.to_string();
    }
    replace_first(text, index, char::to_uppercase)
}

fn replace_first<I: Iterator<Item = char>>(
    text: &str,
    index: usize,
    recase: impl FnOnce(char) -> I,
) -> String {
    let first = text[index..].chars().next().expect("a letter at index");
    let mut out = String::with_capacity(text.len() + 2);
    out.push_str(&text[..index]);
    out.extend(recase(first));
    out.push_str(&text[index + first.len_utf8()..]);
    out
}

/// Common English words that are almost never a name, so a capital on one
/// at the start of a dictation only marks where the clip began. Sorted for
/// binary search; names that are also words ("Will", "May", "Mark") and app
/// names ("Notes", "Mail") stay out.
#[rustfmt::skip]
const COMMON_WORDS: &[&str] = &[
    "a", "about", "above", "across", "actually", "after", "afternoon", "again", "against",
    "ago", "agree", "all", "almost", "along", "already", "also", "although", "always", "am",
    "an", "and", "another", "any", "anyone", "anything", "anyway", "anywhere", "are", "around",
    "as", "ask", "asked", "at", "away", "back", "bad", "be", "because", "been", "before",
    "behind", "being", "below", "best", "better", "between", "big", "both", "bring", "but",
    "buy", "by", "call", "called", "can", "can't", "cancel", "cannot", "check", "close", "come",
    "could", "couldn't", "day", "days", "did", "didn't", "do", "does", "doesn't", "doing",
    "don't", "done", "down", "during", "each", "early", "either", "else", "end", "enough",
    "even", "evening", "ever", "every", "everyone", "everything", "exactly", "fine", "first",
    "fix", "for", "from", "get", "gets", "getting", "give", "go", "goes", "going", "gone",
    "good", "got", "great", "had", "has", "hasn't", "have", "haven't", "having", "he", "he's",
    "her", "here", "hers", "him", "his", "how", "however", "if", "in", "into", "is", "isn't",
    "it", "it's", "its", "just", "keep", "know", "last", "later", "least", "leave", "left",
    "less", "let", "let's", "like", "little", "look", "looks", "lot", "lots", "love", "made",
    "make", "many", "maybe", "me", "mean", "might", "mine", "more", "morning", "most", "much",
    "must", "my", "need", "needs", "never", "new", "next", "nice", "night", "no", "nobody",
    "none", "not", "nothing", "now", "of", "off", "often", "ok", "okay", "old", "on", "once",
    "one", "only", "open", "or", "other", "our", "ours", "out", "over", "own", "please",
    "probably", "put", "quite", "rather", "read", "ready", "really", "right", "same", "saw",
    "say", "says", "see", "seems", "send", "sent", "set", "she", "she's", "should", "shouldn't",
    "show", "since", "so", "some", "someone", "something", "sometimes", "soon", "sorry",
    "start", "still", "stop", "such", "sure", "take", "tell", "than", "thank", "thanks", "that",
    "that's", "the", "their", "theirs", "them", "then", "there", "there's", "these", "they",
    "they're", "thing", "things", "think", "this", "those", "though", "through", "to", "today",
    "together", "tomorrow", "tonight", "too", "try", "under", "until", "up", "update", "us",
    "use", "used", "very", "wait", "want", "wanted", "was", "wasn't", "way", "we", "we're",
    "well", "went", "were", "weren't", "what", "what's", "when", "where", "whether", "which",
    "while", "who", "whole", "whom", "whose", "why", "with", "without", "won't", "work",
    "would", "wouldn't", "wrong", "yeah", "yes", "yesterday", "yet", "you", "you're", "your",
    "yours",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, before: &str, after: &str) -> String {
        fit(text, Some(Around { before, after }), true)
    }

    #[test]
    fn common_words_are_sorted_lowercase_and_unique() {
        assert!(COMMON_WORDS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(COMMON_WORDS.iter().all(|word| word.to_lowercase() == *word));
    }

    #[test]
    fn the_reported_inserts_fit_where_they_land() {
        // An empty field.
        assert_eq!(at("Tomorrow.", "", ""), "tomorrow");
        // Inside a sentence, with more of it after the cursor.
        assert_eq!(at("Send it.", "I can ", " after lunch"), "send it");
        // After a finished sentence.
        assert_eq!(
            at("check your inbox", "I sent it. ", ""),
            "Check your inbox."
        );
        // A name keeps its capital mid-sentence.
        assert_eq!(at("Obsidian.", "I use ", " for notes"), "Obsidian");
    }

    #[test]
    fn a_single_word_loses_its_period_even_without_the_surrounding_text() {
        assert_eq!(fit("Tomorrow.", None, true), "Tomorrow");
        assert_eq!(fit("Send it.", None, true), "Send it.");
        // Ellipses and dotted abbreviations keep their dots.
        assert_eq!(fit("Wait...", None, true), "Wait...");
        assert_eq!(fit("U.S.", None, true), "U.S.");
        // A question stays one.
        assert_eq!(fit("Really?", None, true), "Really?");
    }

    #[test]
    fn names_acronyms_and_i_keep_their_capitals_mid_sentence() {
        for (text, fitted) in [
            ("I think so.", "I think so."),
            ("I'm out.", "I'm out."),
            ("API keys", "API keys"),
            ("GitHub issues", "GitHub issues"),
            ("Will said so", "Will said so"),
        ] {
            assert_eq!(at(text, "and then ", ""), fitted, "{text}");
        }
        assert_eq!(at("The rest", "and then ", ""), "the rest");
        assert_eq!(at("Don't", "we ", ""), "don't");
    }

    #[test]
    fn a_sentence_start_capitalizes_without_breaking_cased_words() {
        assert_eq!(at("send it", "Done.\n", ""), "Send it.");
        assert_eq!(at("iPhone works", "Done. ", ""), "iPhone works.");
        // Before a lowercase continuation, no period is added.
        assert_eq!(at("send it", "Done. ", " today"), "Send it");
        // After a closing quote.
        assert_eq!(at("then go", "He said \"stop.\" ", ""), "Then go.");
        // A single word starts the sentence but gets no period.
        assert_eq!(at("thanks", "Done. ", ""), "Thanks");
    }

    #[test]
    fn styles_without_periods_get_none_added() {
        let around = Around {
            before: "I sent it. ",
            after: "",
        };
        assert_eq!(
            fit("check your inbox", Some(around), false),
            "Check your inbox"
        );
    }

    #[test]
    fn punctuation_after_the_cursor_takes_the_place_of_the_period() {
        assert_eq!(at("Send it.", "I can ", ", then"), "send it");
        assert_eq!(at("Send it.", "I can ", "."), "send it");
        // A new sentence after the cursor keeps the period.
        assert_eq!(at("Send it.", "Done. ", " Then wait."), "Send it.");
    }

    #[test]
    fn code_paths_and_numbers_are_left_alone() {
        assert_eq!(at("src/main.rs", "Open ", ""), "src/main.rs");
        assert_eq!(at("The2nd one", "and ", ""), "The2nd one");
        assert_eq!(at("42 items", "and ", ""), "42 items");
    }
}
