//! Labs › Keep long dictations whole: a rewrite that lost most of a long
//! dictation is set aside, and the corrected transcript pastes instead, as
//! when a rewrite fails (#5071).
//!
//! Only the prompt Hex starts every mode with is held to this. A person's own
//! prompt may ask for something short, such as a summary. When in doubt the
//! rewrite stays.

use super::short_rewrite::words;
use super::{PostProcessingSettings, Source};

/// The fewest dictated words worth checking, several sentences' worth.
const LONG_WORDS: usize = 60;

/// A rewrite under one in this many of the dictated words lost most of them.
const KEPT_ONE_IN: usize = 4;

/// What the observation and the log say; never any dictated text.
const REASON: &str = "the rewrite dropped most of the dictation";

/// English phrases that take back what was said before them.
const RETRACTIONS: &[&[&str]] = &[
    &["scratch", "that"],
    &["strike", "that"],
    &["delete", "that"],
    &["forget", "that"],
    &["ignore", "that"],
    &["disregard", "that"],
    &["never", "mind"],
    &["nevermind"],
    &["start", "over"],
];

/// Why `rewritten` may not replace `dictated`, or `None` when it may.
pub(super) fn rejection(
    lab: bool,
    source: Source,
    prompt: &str,
    dictated: &str,
    rewritten: &str,
) -> Option<&'static str> {
    if !lab || source != Source::Dictation || !asks_to_keep_everything(prompt) {
        return None;
    }
    let said = words(after_retraction(dictated));
    (said >= LONG_WORDS && written(rewritten) * KEPT_ONE_IN < said).then_some(REASON)
}

/// Whether `prompt` is the one Hex gives a new mode, or empty.
fn asks_to_keep_everything(prompt: &str) -> bool {
    let prompt = prompt.trim();
    prompt.is_empty() || prompt == PostProcessingSettings::default().prompt
}

/// What is left of `text` after its last retraction: a rewrite may drop
/// everything before one.
fn after_retraction(text: &str) -> &str {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(token) = rest.split_whitespace().next() {
        let start = rest.len() - rest.trim_start().len();
        rest = &rest[start + token.len()..];
        let word = token
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        tokens.push((word, rest));
    }
    (0..tokens.len())
        .rev()
        .find_map(|index| {
            let phrase = RETRACTIONS.iter().find(|phrase| {
                tokens[index..].len() >= phrase.len()
                    && phrase
                        .iter()
                        .zip(&tokens[index..])
                        .all(|(wanted, (word, _))| wanted == word)
            })?;
            Some(tokens[index + phrase.len() - 1].1)
        })
        .unwrap_or(text)
}

/// How many dictated words `text` can stand for. Numbers, links, code, and
/// formulas are said a character at a time ("four one five", "h t t p s colon
/// slash slash"), so each of their characters counts as a word.
fn written(text: &str) -> usize {
    text.split_whitespace()
        .map(|token| {
            let inner = token.trim_matches(|c: char| ".,;:!?\"'()…“”‘’。、，！？".contains(c));
            let spelled = inner
                .chars()
                .any(|c| c.is_numeric() || (c.is_ascii_punctuation() && c != '\'' && c != '-'));
            if spelled {
                inner.chars().count()
            } else {
                words(token)
            }
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENTENCE: &str = "We should move the launch because the billing work is late. ";
    const SHORT: &str = "We should move the launch.";

    fn rejected(dictated: &str, rewritten: &str) -> bool {
        let prompt = PostProcessingSettings::default().prompt;
        rejection(true, Source::Dictation, &prompt, dictated, rewritten).is_some()
    }

    #[test]
    fn a_long_dictation_cut_to_a_sentence_is_rejected() {
        let long = SENTENCE.repeat(10);
        assert!(rejected(&long, SHORT));
        assert!(!rejected(&long, &SENTENCE.repeat(3)), "ordinary tightening");
        assert!(!rejected(&SENTENCE.repeat(5), SHORT), "not long");

        let chinese = "我们应该推迟发布因为账单工作还没有完成。".repeat(5);
        assert!(rejected(&chinese, "我们应该推迟发布。"));
        assert!(!rejected(&chinese, &chinese));
    }

    #[test]
    fn only_dictations_under_the_starting_prompt_with_the_lab_on_are_checked() {
        let long = SENTENCE.repeat(10);
        let prompt = PostProcessingSettings::default().prompt;
        let check = |lab, source, prompt| rejection(lab, source, prompt, &long, SHORT);
        assert_eq!(check(true, Source::Dictation, &prompt), Some(REASON));
        assert_eq!(check(true, Source::Dictation, " "), Some(REASON));
        assert_eq!(check(false, Source::Dictation, &prompt), None);
        assert_eq!(check(true, Source::TypedText, &prompt), None);
        assert_eq!(check(true, Source::Dictation, "Summarize this."), None);
    }

    #[test]
    fn a_retraction_excuses_only_what_came_before_it() {
        let long = SENTENCE.repeat(10);
        assert!(!rejected(&format!("{long}Scratch that. {SHORT}"), SHORT));
        assert!(!rejected(&format!("{long}Never mind."), "Never mind."));
        assert!(rejected(&format!("Hi Sam, scratch that. {long}"), SHORT));
    }

    #[test]
    fn spelled_out_numbers_and_links_may_shrink() {
        let digits = "four one five ".repeat(20);
        assert!(!rejected(&digits, &"415".repeat(20)));
        let link = format!("go to {}", "h t t p s colon slash slash a b c ".repeat(6));
        assert!(!rejected(&link, "Go to https://abc.example/abcabcabc."));
    }
}
