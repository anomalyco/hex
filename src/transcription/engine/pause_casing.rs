//! The seam between two pause-separated chunks of one dictation.
//!
//! Each sealed chunk is decoded as its own clip, so the offline decoder both
//! capitalizes its first word and sometimes ends it with a sentence period the
//! speaker never said. Gluing the pieces back together then reads wrong:
//! "along the lines that they No longer" gains a mid-sentence capital, and
//! "we should probably do. Onboarding audits" gains a period that splits one
//! clause in two. [join] repairs both at the seam only, never inside a chunk,
//! and leaves names, acronyms, camelCase, "I", and active terms alone.

/// Repairs the junction between `previous` and `next`, returning `next`
/// recased. A trailing period after a word that cannot end a sentence is
/// dropped from `previous`, and an ordinary word starting `next` loses the
/// capital it only had because it opened a fresh clip.
pub(crate) fn join(previous: &mut String, next: &str, terms: &[String]) -> String {
    strip_dangling_period(previous, next);
    lower_start(previous, next, terms)
}

/// Lowercases the leading word of `next` when `previous` did not end a
/// sentence and that word is an ordinary English word rather than a name.
fn lower_start(previous: &str, next: &str, terms: &[String]) -> String {
    if ends_sentence(previous) {
        return next.to_string();
    }
    let Some((index, first)) = next.char_indices().find(|(_, c)| c.is_alphabetic()) else {
        return next.to_string();
    };
    if !first.is_ascii_uppercase() {
        return next.to_string();
    }
    let word = leading_word(&next[index..]);
    if keeps_capital(word, terms) {
        return next.to_string();
    }
    let mut out = String::with_capacity(next.len() + 1);
    out.push_str(&next[..index]);
    out.push(first.to_ascii_lowercase());
    out.push_str(&next[index + first.len_utf8()..]);
    out
}

/// Removes a sentence-ending period the decoder put after a word that dangles
/// mid-clause, unless the next chunk plainly opens a new sentence.
fn strip_dangling_period(previous: &mut String, next: &str) {
    let trimmed = previous.trim_end();
    if !trimmed.ends_with('.') || trimmed.ends_with("..") {
        return;
    }
    let word = trailing_word(&trimmed[..trimmed.len() - 1]).to_lowercase();
    if !dangles(&word) || opens_sentence(next) {
        return;
    }
    let keep = trimmed.len() - 1;
    previous.truncate(keep);
    let keep = previous.trim_end().len();
    previous.truncate(keep);
}

/// Whether a chunk ends with a question mark (after any closing quote or
/// bracket). Decoded without the words after it, a clause that only sounds
/// complete on its own ("whether the backup finished") often gains one, and
/// text alone cannot tell it from a real question, so release decodes the
/// whole clip instead of joining at such a seam.
pub(crate) fn asks_at_seam(piece: &str) -> bool {
    piece
        .trim_end()
        .trim_end_matches(CLOSERS)
        .ends_with(['?', '\u{ff1f}'])
}

/// Closing quotes and brackets that may follow a chunk's final punctuation.
const CLOSERS: &[char] = &[
    '\'', '"', '\u{201d}', '\u{2019}', ')', ']', '}', '\u{ff09}', '\u{3011}', '\u{300d}',
    '\u{300f}', '\u{300b}', '\u{2014}',
];

/// The last run of letters before a chunk's final period.
fn trailing_word(text: &str) -> &str {
    let end = text.len();
    let start = text[..end]
        .rfind(|c: char| !c.is_alphabetic())
        .map_or(0, |index| {
            index + text[index..].chars().next().map_or(1, char::len_utf8)
        });
    &text[start..end]
}

/// Whether a word followed by a period is far more likely to be a clause cut
/// short than the end of a sentence.
fn dangles(word: &str) -> bool {
    DANGLING_WORDS.binary_search(&word).is_ok()
}

/// Whether `next` starts with a word that opens a new sentence, which makes a
/// period before it real.
fn opens_sentence(next: &str) -> bool {
    let word = first_word(next).to_lowercase().replace('\u{2019}', "'");
    SENTENCE_OPENERS.binary_search(&word.as_str()).is_ok()
}

/// The first word of `text` after any leading punctuation.
fn first_word(text: &str) -> &str {
    match text.char_indices().find(|(_, c)| c.is_alphabetic()) {
        Some((index, _)) => leading_word(&text[index..]),
        None => "",
    }
}

/// Whether `prefix` ends a sentence, after any closing quote or bracket, so
/// the chunk after it starts a new one and keeps its capital.
fn ends_sentence(prefix: &str) -> bool {
    if prefix.trim_end().ends_with(['\n', '\r']) {
        return true;
    }
    prefix
        .trim_end()
        .trim_end_matches(CLOSERS)
        .ends_with([
            '.', '?', '!', '\u{3002}', '\u{ff1f}', '\u{ff01}', '\u{2026}', ':', ';', '\u{ff1a}',
            '\u{ff1b}',
        ])
}

/// The leading word of `text` (which starts with a letter): letters and
/// apostrophes, so "I'm" and "it's" stay whole.
fn leading_word(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_alphabetic() || c == '\'' || c == '\u{2019}'))
        .unwrap_or(text.len());
    &text[..end]
}

/// Whether a capitalized leading word must stay as it is.
fn keeps_capital(word: &str, terms: &[String]) -> bool {
    if word == "I" || word.starts_with("I'") || word.starts_with("I\u{2019}") {
        return true;
    }
    // Acronyms ("API", "URL") and camelCase or multi-hump names ("OpenCode",
    // "GitHub", "McDonald") carry a capital past their first letter.
    if word.chars().filter(|c| c.is_uppercase()).count() >= 2 {
        return true;
    }
    let word = word.to_lowercase().replace('\u{2019}', "'");
    names_term(&word, terms) || is_proper_noun(&word)
}

/// Whether any active term starts with `word`, keeping a saved or on-screen
/// spelling such as "Alice" or "Onboarding" capitalized.
fn names_term(word: &str, terms: &[String]) -> bool {
    terms.iter().any(|term| {
        term.split(|c: char| !c.is_alphanumeric())
            .find(|part| !part.is_empty())
            .is_some_and(|part| part.to_lowercase().replace('\u{2019}', "'") == word)
    })
}

fn is_proper_noun(word: &str) -> bool {
    PROPER_NOUNS.binary_search(&word).is_ok()
}

/// Days, months, languages, and well-known products a dictation is about:
/// the tight guard that keeps a name capitalized at a chunk start.
const PROPER_NOUNS: &[&str] = &[
    "amazon",
    "android",
    "anthropic",
    "apple",
    "april",
    "arabic",
    "august",
    "british",
    "chinese",
    "cloudflare",
    "css",
    "december",
    "dutch",
    "elixir",
    "english",
    "february",
    "figma",
    "french",
    "friday",
    "german",
    "github",
    "gitlab",
    "greek",
    "haskell",
    "hebrew",
    "hex",
    "hindi",
    "html",
    "india",
    "iphone",
    "italian",
    "italy",
    "january",
    "japanese",
    "java",
    "javascript",
    "july",
    "june",
    "korean",
    "kotlin",
    "latin",
    "linux",
    "london",
    "macos",
    "march",
    "may",
    "microsoft",
    "monday",
    "november",
    "october",
    "openai",
    "paris",
    "php",
    "polish",
    "portuguese",
    "python",
    "ruby",
    "russian",
    "rust",
    "saturday",
    "scala",
    "september",
    "slack",
    "spanish",
    "sql",
    "sunday",
    "swedish",
    "swift",
    "thai",
    "thursday",
    "tokyo",
    "tuesday",
    "turkish",
    "typescript",
    "vercel",
    "vietnamese",
    "vue",
    "wednesday",
];

/// Words that dangle at a clause boundary far more often than they end a
/// sentence: articles, prepositions, subordinators, auxiliaries, transitive
/// verbs, and pre-verbal adverbs.
const DANGLING_WORDS: &[&str] = &[
    "a",
    "about",
    "actually",
    "against",
    "almost",
    "although",
    "among",
    "an",
    "and",
    "any",
    "anyway",
    "are",
    "at",
    "automatically",
    "basically",
    "be",
    "because",
    "been",
    "being",
    "between",
    "but",
    "by",
    "can",
    "certainly",
    "cleanly",
    "clearly",
    "completely",
    "could",
    "definitely",
    "did",
    "directly",
    "do",
    "does",
    "during",
    "easily",
    "especially",
    "every",
    "exactly",
    "for",
    "from",
    "fully",
    "generally",
    "get",
    "got",
    "had",
    "has",
    "have",
    "her",
    "his",
    "however",
    "if",
    "in",
    "into",
    "is",
    "its",
    "keep",
    "let",
    "literally",
    "make",
    "may",
    "might",
    "mostly",
    "must",
    "my",
    "nearly",
    "need",
    "nor",
    "obviously",
    "of",
    "on",
    "onto",
    "or",
    "our",
    "particularly",
    "partly",
    "probably",
    "properly",
    "put",
    "quickly",
    "rarely",
    "really",
    "shall",
    "should",
    "simply",
    "since",
    "some",
    "store",
    "surely",
    "than",
    "the",
    "their",
    "though",
    "through",
    "to",
    "toward",
    "towards",
    "truly",
    "try",
    "unless",
    "until",
    "use",
    "usually",
    "want",
    "was",
    "were",
    "whether",
    "which",
    "while",
    "will",
    "with",
    "without",
    "would",
];

/// Words that open a new sentence, so a period before them is real.
const SENTENCE_OPENERS: &[&str] = &[
    "actually",
    "again",
    "alright",
    "also",
    "and",
    "anyway",
    "but",
    "finally",
    "first",
    "he",
    "here",
    "hey",
    "hi",
    "how",
    "however",
    "i",
    "if",
    "in",
    "it",
    "just",
    "lastly",
    "let's",
    "maybe",
    "meanwhile",
    "next",
    "no",
    "now",
    "oh",
    "ok",
    "okay",
    "or",
    "otherwise",
    "so",
    "somehow",
    "still",
    "suddenly",
    "then",
    "there",
    "therefore",
    "these",
    "they",
    "this",
    "those",
    "thus",
    "today",
    "tomorrow",
    "wait",
    "we",
    "well",
    "what",
    "when",
    "where",
    "whether",
    "which",
    "why",
    "yeah",
    "yes",
    "yesterday",
    "yet",
    "you",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn join_at(previous: &str, next: &str) -> String {
        let mut previous = previous.to_string();
        let next = join(&mut previous, next, &[]);
        crate::transcription::cjk_spacing::join_pieces([previous.as_str(), next.as_str()])
    }

    #[test]
    fn the_lookup_tables_are_sorted_and_unique() {
        for table in [PROPER_NOUNS, DANGLING_WORDS, SENTENCE_OPENERS] {
            assert!(
                table.windows(2).all(|pair| pair[0] < pair[1]),
                "binary searched, so each table must be sorted and unique"
            );
            assert!(table.iter().all(|word| word.to_lowercase() == *word));
        }
    }

    #[test]
    fn an_ordinary_word_started_mid_sentence_loses_its_capital() {
        for (previous, next, joined) in [
            (
                "along the lines that they",
                "No longer allow it.",
                "along the lines that they no longer allow it.",
            ),
            (
                "let someone know",
                "In the right place.",
                "let someone know in the right place.",
            ),
            (
                "maybe store",
                "These best practices.",
                "maybe store these best practices.",
            ),
            (
                "comparing to the phone",
                "Various other things.",
                "comparing to the phone various other things.",
            ),
            (
                "the big plan for",
                "Maybe you should.",
                "the big plan for maybe you should.",
            ),
            (
                "and then he said",
                "How will that work?",
                "and then he said how will that work?",
            ),
            ("he told me", "It's fine.", "he told me it's fine."),
        ] {
            assert_eq!(join_at(previous, next), joined);
        }
    }

    #[test]
    fn a_capital_after_a_sentence_end_is_kept() {
        for (previous, next, joined) in [
            (
                "finish the work.",
                "No longer needed.",
                "finish the work. No longer needed.",
            ),
            ("Is it done?", "No.", "Is it done? No."),
            (
                "we are done!",
                "Then we ship.",
                "we are done! Then we ship.",
            ),
            (
                "he said \"stop.\"",
                "Then left.",
                "he said \"stop.\" Then left.",
            ),
            (
                "\u{5b8c}\u{6210}\u{4e86}\u{3002}",
                "No.",
                "\u{5b8c}\u{6210}\u{4e86}\u{3002}No.",
            ),
        ] {
            assert_eq!(join_at(previous, next), joined);
        }
    }

    #[test]
    fn a_bogus_period_after_a_dangling_word_is_dropped() {
        for (previous, next, joined) in [
            (
                "we should probably do.",
                "Onboarding audits every so often.",
                "we should probably do onboarding audits every so often.",
            ),
            (
                "so it can easily.",
                "Audit that once in a while.",
                "so it can easily audit that once in a while.",
            ),
            (
                "that I think the old library got.",
                "named like this.",
                "that I think the old library got named like this.",
            ),
            (
                "send it to.",
                "the team first.",
                "send it to the team first.",
            ),
            ("ask about.", "my plan.", "ask about my plan."),
        ] {
            assert_eq!(join_at(previous, next), joined);
        }
    }

    #[test]
    fn a_real_period_after_a_dangling_word_is_kept() {
        for (previous, next, joined) in [
            (
                "I think we should.",
                "So let's start tomorrow.",
                "I think we should. So let's start tomorrow.",
            ),
            (
                "there are many opinions on this.",
                "So it would be good.",
                "there are many opinions on this. So it would be good.",
            ),
            (
                "I know he did.",
                "Wait for it.",
                "I know he did. Wait for it.",
            ),
            (
                "that is what it is.",
                "I agree.",
                "that is what it is. I agree.",
            ),
            (
                "we ship on Monday.",
                "Onboarding starts after.",
                "we ship on Monday. Onboarding starts after.",
            ),
        ] {
            assert_eq!(join_at(previous, next), joined);
        }
    }

    #[test]
    fn periods_after_abbreviations_ellipses_and_quotes_are_never_touched() {
        for (previous, next) in [
            ("we use etc.", "and more."),
            ("as in e.g.", "this one."),
            ("ask Mr.", "Smith about it."),
            ("and then.", "And then again."),
            ("he said \"do.\"", "Next."),
            ("we need 3.", "More items."),
        ] {
            let original = previous.to_string();
            let mut joined_previous = original.clone();
            join(&mut joined_previous, next, &[]);
            assert_eq!(
                joined_previous, original,
                "{previous:?} must keep its period"
            );
        }
    }

    #[test]
    fn a_question_mark_at_a_seam_is_flagged_for_a_whole_clip_decode() {
        for piece in [
            "Can you check whether the backup finished?",
            "make exports faster?",
            "he asked \"why?\"",
            "\u{597d}\u{5417}\u{ff1f}",
            "is it done? ",
        ] {
            assert!(asks_at_seam(piece), "{piece:?} ends in a question mark");
        }
        for piece in ["I tried it last night.", "what? no", "send it to", "wow!"] {
            assert!(!asks_at_seam(piece), "{piece:?} does not");
        }
    }

    #[test]
    fn names_acronyms_camel_case_and_i_keep_their_capital() {
        for word in ["I", "I'm", "API", "URL", "PR", "OpenCode", "GitHub", "iOS"] {
            assert!(keeps_capital(word, &[]), "{word} keeps its capital");
        }
        for word in ["Monday", "Friday", "English", "Apple", "Rust", "September"] {
            assert!(keeps_capital(word, &[]), "{word} is a proper noun");
        }
        for word in [
            "No",
            "In",
            "Maybe",
            "These",
            "Various",
            "Onboarding",
            "Audit",
        ] {
            assert!(!keeps_capital(word, &[]), "{word} lowers");
        }
        // A saved or on-screen term keeps its own capital.
        assert!(keeps_capital("Alice", &["Alice".into()]));
        assert!(keeps_capital("Onboarding", &["Onboarding audits".into()]));
        assert!(!keeps_capital("Alice", &[]));
    }
}
