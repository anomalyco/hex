//! Labs › Paste short dictations fast: a dictation under its mode's
//! word cutoff pastes its corrected text without waiting on the OpenCode
//! rewrite, which seldom changes a sentence or two (#3206).

use super::Source;

/// Whether this text skips the mode's rewrite: the lab is on, and a dictation
/// (never typed text, which Labs › Transform typed text sends to be
/// rewritten) is under the mode's cutoff.
pub(super) fn chosen(lab: bool, under_words: u32, text: &str, source: Source) -> bool {
    lab && source == Source::Dictation && skips(text, under_words)
}

/// Whether `text` skips the rewrite under a cutoff of `under_words`. A
/// cutoff of 0, every mode's saved default, never skips.
fn skips(text: &str, under_words: u32) -> bool {
    under_words > 0 && words(text) < under_words as usize
}

/// How many words `text` holds. Chinese and Japanese, written without
/// spaces, count each ideograph or kana as one, so a long Chinese dictation is
/// never one "word"; a token with no letter or digit, such as a lone dash,
/// counts as none.
pub(super) fn words(text: &str) -> usize {
    text.split_whitespace()
        .map(|token| {
            let unspaced = token.chars().filter(|c| unspaced_script(*c)).count();
            let spaced = token
                .split(unspaced_script)
                .any(|part| part.chars().any(char::is_alphanumeric));
            unspaced + usize::from(spaced)
        })
        .sum()
}

/// CJK ideographs and kana: characters a word count takes one at a time,
/// since Chinese and Japanese leave no spaces between words.
fn unspaced_script(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF   // Hiragana, Katakana
        | 0x3400..=0x4DBF // CJK Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0x20000..=0x2FFFF // CJK Extensions B and later
    )
}

#[cfg(test)]
mod tests {
    use super::{Source, chosen, skips, words};

    #[test]
    fn words_count_spaced_and_unspaced_scripts() {
        assert_eq!(words(""), 0);
        assert_eq!(words("Sounds good."), 2);
        assert_eq!(words("Run rust-analyzer — then commit, please."), 5);
        assert_eq!(words("我们明天开会"), 6);
        assert_eq!(words("Hex で文字起こし"), 7);
    }

    #[test]
    fn only_a_set_cutoff_skips_and_only_below_it() {
        let short = "Yes, that works for me.";
        assert!(!skips(short, 0), "Off always rewrites");
        assert!(skips(short, 10));
        assert!(!skips(short, 5), "five words is not under five");
        assert!(!skips(short, 4));
    }

    #[test]
    fn only_a_dictation_with_the_lab_on_skips() {
        let short = "Sounds good.";
        assert!(chosen(true, 10, short, Source::Dictation));
        assert!(!chosen(false, 10, short, Source::Dictation), "lab off");
        assert!(
            !chosen(true, 10, short, Source::TypedText),
            "typed text is sent to be rewritten"
        );
    }
}
