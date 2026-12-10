//! Deterministic English casing post-pass for dictated speech.
//!
//! Repairs three recognizer casing defects that survive raw GGUF decoding and
//! span-preserving cleanup on English dictations:
//! 1. lowercase prose words immediately after sentence-ending `.`, `?`, or `!`;
//! 2. standalone lowercase pronoun `"i"` and its contractions (`"i'm"`, `"i'll"`,
//!    `"i've"`, `"i'd"`) outside code, paths, URLs, flags, and loop variables;
//! 3. stray mid-sentence capitals on pure continuation conjunctions,
//!    prepositions, and pre-verbal `"just"`/`"maybe"` after an unpunctuated
//!    lowercase word, while leaving missing-period question/clause starts
//!    (`"Are we"`, `"Do we"`, `"Is anyone"`, `"There's"`), Title Case titles,
//!    proper nouns, acronyms, camelCase, and active vocabulary untouched.
//!
//! It also joins a trailing subordinate clause the recognizer split off with
//! a period at a pause ("keep the layout. Until we confirm it works").

use crate::app_settings::DictationStyle;
use crate::dictation::vocabulary::VocabularyEntry;

const CLOSERS_AFTER_TERMINAL: &[char] =
    &['"', '\'', ')', ']', '}', '\u{201d}', '\u{2019}', '\u{00bb}'];
const LEAD_OPENERS_BEFORE_ABBREV: &[char] =
    &['(', '[', '{', '"', '\'', '\u{201c}', '\u{2018}', '\u{00ab}'];
const PROSE_SENTENCE_CLOSERS: &[char] = &[',', '?', '!', ';', ':', '"', '\u{201d}', ')', ']'];
const PRONOUN_I_OPENERS: &[char] = &['(', '"', '\u{201c}'];
const PRONOUN_I_CLOSERS: &[char] = &[',', '.', '?', '!', ';', ':', '"', '\u{201d}', ')'];

/// Sorted, deduplicated lowercase abbreviations whose trailing period does not
/// force capitalization of the following word.
const ABBREVIATIONS: &[&str] = &[
    "al", "am", "approx", "apr", "apt", "assn", "aug", "ave", "bldg", "blvd", "bros", "ca", "capt",
    "cf", "ch", "cm", "co", "col", "corp", "ct", "dec", "dept", "dr", "ed", "eds", "eg", "est",
    "et", "etc", "ext", "feb", "fig", "figs", "fl", "fri", "ft", "gen", "gov", "hon", "hr", "hrs",
    "ibid", "ie", "inc", "jan", "jr", "jul", "jun", "kg", "km", "lb", "lbs", "llc", "ln", "lt",
    "ltd", "mar", "max", "mg", "mi", "min", "mm", "mon", "mr", "mrs", "ms", "mt", "mx", "no",
    "nos", "nov", "oct", "oz", "plc", "pm", "pp", "prof", "pt", "rd", "rep", "rev", "sat", "sc",
    "sec", "sen", "sep", "sept", "seq", "sgt", "sq", "sr", "st", "ste", "sun", "thu", "thur",
    "thurs", "tue", "tues", "v", "viz", "vol", "vols", "vs", "wed",
];

/// Sorted, deduplicated CLI-only command names that stay lowercase even after a
/// sentence period.
const CLI_ONLY_COMMANDS: &[&str] = &[
    "bunx",
    "chmod",
    "chown",
    "journalctl",
    "kubectl",
    "mkdir",
    "npm",
    "npx",
    "pnpm",
    "podman",
    "pytest",
    "rustc",
    "rustup",
    "sudo",
    "systemctl",
];

/// Sorted, deduplicated git/cargo subcommands that confirm a CLI invocation
/// when immediately following `git` or `cargo` at a sentence start.
const CLI_SUBCOMMANDS: &[&str] = &[
    "branch", "build", "check", "checkout", "clippy", "clone", "commit", "diff", "fetch", "fmt",
    "install", "log", "merge", "nextest", "pull", "push", "rebase", "run", "stash", "status",
    "test",
];

/// Sorted, deduplicated keywords and labels before bare `i` that mark code
/// loop variables, type bindings, CLI flags, or section numerals rather than
/// the English first-person pronoun.
const NON_PRONOUN_I_PREDECESSORS: &[&str] = &[
    "appendix",
    "chapter",
    "char",
    "const",
    "f32",
    "f64",
    "flag",
    "for",
    "i16",
    "i32",
    "i64",
    "i8",
    "idx",
    "index",
    "int",
    "isize",
    "item",
    "let",
    "letter",
    "mut",
    "option",
    "param",
    "parameter",
    "part",
    "section",
    "size_t",
    "u16",
    "u32",
    "u64",
    "u8",
    "uint",
    "usize",
    "var",
    "variable",
    "vol.",
    "volume",
];

/// Sorted, deduplicated pure continuation conjunctions, prepositions, and
/// pre-verbal `"just"` whose stray single-capital Title Case mid-clause after
/// an unpunctuated lowercase word is always a recognizer casing glitch.
///
/// Auxiliaries (`"Are"`, `"Do"`, `"Is"`, `"Can"`), existential/subject
/// contractions (`"There's"`, `"It's"`), and WH-words (`"What"`, `"Why"`,
/// `"How"`) are intentionally excluded so missing-period sentence/question
/// starts are never flattened into run-ons.
const PURE_CONTINUATION_WORDS: &[&str] = &[
    "about",
    "above",
    "across",
    "against",
    "along",
    "although",
    "among",
    "and",
    "around",
    "at",
    "because",
    "before",
    "behind",
    "below",
    "beneath",
    "beside",
    "besides",
    "between",
    "beyond",
    "but",
    "by",
    "despite",
    "during",
    "except",
    "for",
    "from",
    "in",
    "inside",
    "into",
    "just",
    "near",
    "nor",
    "of",
    "off",
    "on",
    "onto",
    "or",
    "outside",
    "over",
    "per",
    "since",
    "though",
    "through",
    "throughout",
    "to",
    "toward",
    "towards",
    "under",
    "underneath",
    "unless",
    "unlike",
    "until",
    "unto",
    "upon",
    "via",
    "whereas",
    "whether",
    "while",
    "with",
    "within",
    "without",
    "yet",
];

/// Sorted, deduplicated continuation adverbs lowercased only when preceded by a
/// clause-incomplete function word (`"for Maybe you"`, `"and Maybe we"`).
const DANGLING_CONTINUATION_ADVERBS: &[&str] = &[
    "actually",
    "basically",
    "certainly",
    "definitely",
    "literally",
    "maybe",
    "perhaps",
    "probably",
    "really",
    "simply",
];

/// Sorted, deduplicated function words that cannot end a clause before one of
/// [`DANGLING_CONTINUATION_ADVERBS`].
const CLAUSE_DANGLERS: &[&str] = &[
    "a", "am", "an", "and", "are", "at", "be", "been", "but", "by", "can", "could", "did", "do",
    "does", "for", "from", "had", "has", "have", "he", "i", "if", "in", "into", "is", "it", "it's",
    "may", "might", "must", "my", "of", "on", "or", "our", "she", "should", "that", "the", "their",
    "they", "this", "to", "was", "we", "were", "when", "whether", "which", "while", "who", "will",
    "with", "without", "would", "you", "your",
];

/// Sorted subordinators that cannot open a sentence on their own: a sentence
/// they start puts a comma before its main clause ("Until then, we wait"), so
/// one that reaches its end without a comma is a clause cut off by a period.
const TRAILING_SUBORDINATORS: &[&str] = &["although", "because", "unless", "until", "whereas"];

/// Sorted, deduplicated closed-class words that may open a sentence without
/// turning the following word into a Title Case proper title (`"And Just"`,
/// `"We Just"`, `"For Maybe"`).
const SENTENCE_INITIAL_FUNCTION_WORDS: &[&str] = &[
    "and", "but", "for", "he", "here", "i", "it", "nor", "or", "she", "so", "that", "there",
    "these", "they", "this", "those", "we", "yet", "you",
];

#[derive(Clone, Copy)]
struct TokenSpan {
    start: usize,
    end: usize,
    line_start: bool,
    in_code: bool,
}

/// Applies deterministic English casing normalization when `language` is
/// English (`en`, `en-US`, `en_GB`), `style` is not `Verbatim`, and the text
/// is not numbers-only.
pub(crate) fn apply_if(
    text: &str,
    language: &str,
    style: Option<DictationStyle>,
    numbers_only: bool,
    vocabulary: &[VocabularyEntry],
    screen_terms: &[String],
) -> String {
    if text.is_empty()
        || numbers_only
        || style == Some(DictationStyle::Verbatim)
        || !is_english(language)
    {
        return text.to_owned();
    }
    apply_with(text, || active_capitalized_terms(vocabulary, screen_terms))
}

fn is_english(language: &str) -> bool {
    let primary = language.trim().split(['-', '_']).next().unwrap_or_default();
    primary.eq_ignore_ascii_case("en")
}

#[cfg(test)]
pub(crate) fn apply(text: &str, language: &str, terms: &[&str]) -> String {
    if text.is_empty() || !is_english(language) {
        return text.to_owned();
    }
    apply_with(text, || {
        terms
            .iter()
            .filter_map(|term| first_capitalized_word_lower(term))
            .collect()
    })
}

fn active_capitalized_terms(
    vocabulary: &[VocabularyEntry],
    screen_terms: &[String],
) -> Vec<String> {
    let merged =
        crate::dictation::vocabulary::merged(vocabulary, &crate::dictation::vocabulary::entries());
    merged
        .iter()
        .map(|entry| entry.term.as_str())
        .chain(screen_terms.iter().map(String::as_str))
        .filter_map(first_capitalized_word_lower)
        .collect()
}

fn first_capitalized_word_lower(term: &str) -> Option<String> {
    let first = term
        .split(|c: char| !c.is_alphanumeric())
        .find(|part| !part.is_empty())?;
    first
        .chars()
        .next()
        .is_some_and(char::is_uppercase)
        .then(|| first.to_ascii_lowercase())
}

fn tokenize(text: &str) -> Vec<TokenSpan> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut index = 0;
    let mut line_start = true;
    let mut in_fence = false;
    let mut in_inline_code = false;

    while index < len {
        let ch = text[index..].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            if ch == '\n' {
                line_start = true;
                in_inline_code = false;
            }
            index += ch.len_utf8();
            continue;
        }
        let start = index;
        let mut token_in_code = in_fence || in_inline_code;
        while index < len {
            let cur = text[index..].chars().next().unwrap_or(' ');
            if cur.is_whitespace() {
                break;
            }
            if text[index..].starts_with("```") {
                token_in_code = true;
                in_fence = !in_fence;
                in_inline_code = false;
                index += 3;
                continue;
            }
            if cur == '`' && !in_fence {
                if in_inline_code {
                    token_in_code = true;
                    in_inline_code = false;
                } else if has_closing_backtick_on_line(&text[index + 1..]) {
                    token_in_code = true;
                    in_inline_code = true;
                }
            }
            index += cur.len_utf8();
        }
        spans.push(TokenSpan {
            start,
            end: index,
            line_start,
            in_code: token_in_code,
        });
        line_start = false;
    }
    spans
}

fn has_closing_backtick_on_line(rest: &str) -> bool {
    for ch in rest.chars() {
        if ch == '\n' {
            return false;
        }
        if ch == '`' {
            return true;
        }
    }
    false
}

fn apply_with(text: &str, load_terms: impl Fn() -> Vec<String>) -> String {
    let spans = tokenize(text);
    if spans.is_empty() {
        return text.to_owned();
    }
    let mut words: Vec<String> = spans
        .iter()
        .map(|span| text[span.start..span.end].to_owned())
        .collect();
    let mut changed = false;

    // 0. A trailing subordinate clause split off by a period at a pause.
    for idx in 1..words.len() {
        if let Some((previous, joined)) = join_false_break(&spans, &words, idx) {
            words[idx - 1] = previous;
            words[idx] = joined;
            changed = true;
        }
    }

    // 1. Standalone English pronoun "i" and its contractions ("i'm", "i'll", "i've", "i'd").
    for idx in 0..words.len() {
        if spans[idx].in_code {
            continue;
        }
        if let Some(recased) = recase_pronoun_i(&spans, &words, idx) {
            words[idx] = recased;
            changed = true;
        }
    }

    // 2. Stray mid-sentence capitals on pure continuation conjunctions/prepositions
    //    (run before sentence-start capitalization so ". and Just" lowers "Just"
    //    even before "and" becomes "And").
    let mut active_terms: Option<Vec<String>> = None;
    for idx in 1..words.len() {
        if spans[idx].in_code || spans[idx].line_start {
            continue;
        }
        if let Some(lowered) = lowercase_stray_continuation(&spans, &words, idx, |candidate| {
            active_terms
                .get_or_insert_with(&load_terms)
                .iter()
                .any(|term| term == candidate)
        }) {
            words[idx] = lowered;
            changed = true;
        }
    }

    // 3. Lowercase prose words immediately after sentence-ending '.', '?', or '!'.
    for idx in 1..words.len() {
        if spans[idx].in_code || spans[idx - 1].in_code {
            continue;
        }
        if ends_prose_sentence(&words[idx - 1], spans[idx - 1].line_start)
            && let Some(capitalized) = capitalize_sentence_follower(&words, idx)
        {
            words[idx] = capitalized;
            changed = true;
        }
    }

    if !changed {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut prev_end = 0;
    for (span, word) in spans.iter().zip(&words) {
        out.push_str(&text[prev_end..span.start]);
        out.push_str(word);
        prev_end = span.end;
    }
    out.push_str(&text[prev_end..]);
    out
}

fn recase_pronoun_i(spans: &[TokenSpan], words: &[String], idx: usize) -> Option<String> {
    let tok = &words[idx];
    let lead_len = tok.len() - tok.trim_start_matches(PRONOUN_I_OPENERS).len();
    let lead = &tok[..lead_len];
    let rest = &tok[lead_len..];
    let core = rest.trim_end_matches(PRONOUN_I_CLOSERS);
    let trail = &rest[core.len()..];

    let is_bare_i = core == "i";
    let is_contraction = matches!(
        core,
        "i'm"
            | "i'll"
            | "i've"
            | "i'd"
            | "i\u{2019}m"
            | "i\u{2019}ll"
            | "i\u{2019}ve"
            | "i\u{2019}d"
    );
    if !is_bare_i && !is_contraction {
        return None;
    }

    if is_bare_i {
        // Skip parenthesized Roman numeral "(i)", colon key/label "i:", and
        // line-initial Roman numeral list marker "i. item".
        if (lead.contains('(') && trail.contains(')'))
            || trail.starts_with(':')
            || (spans[idx].line_start && trail == "." && idx + 1 < words.len())
        {
            return None;
        }
        if idx > 0 {
            let prev = &words[idx - 1];
            if prev.ends_with([
                '=', '+', '-', '*', '/', '%', '<', '>', '&', '|', '^', '[', '{',
            ]) || prev == "!"
                || prev.ends_with("!=")
                || prev.ends_with("::")
                || prev.ends_with("->")
                || prev.ends_with("=>")
            {
                return None;
            }
            let prev_clean = prev
                .trim_start_matches(['(', '[', '{', '"', '\'', '\u{201c}', '\u{2018}'])
                .to_ascii_lowercase();
            if NON_PRONOUN_I_PREDECESSORS
                .binary_search(&prev_clean.as_str())
                .is_ok()
            {
                return None;
            }
        }
        if let Some(next) = words.get(idx + 1)
            && (next.starts_with([
                '=', '<', '>', '+', '-', '*', '/', '%', '[', ']', '{', '}', '&', '|', '^',
            ]) || next.starts_with("!=")
                || next.starts_with("::")
                || next.starts_with(".."))
        {
            return None;
        }
    }

    Some(format!("{lead}I{}{trail}", &core[1..]))
}

fn is_single_title_ascii_word(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_uppercase()
        && bytes[1..].iter().all(u8::is_ascii_lowercase)
}

fn is_pure_lowercase_prose_word(word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let bytes = word.as_bytes();
    if !bytes[0].is_ascii_lowercase() || !bytes[bytes.len() - 1].is_ascii_lowercase() {
        return false;
    }
    let mut apostrophes = 0usize;
    for ch in word.chars() {
        if ch.is_ascii_lowercase() {
            continue;
        }
        if ch == '\'' || ch == '\u{2019}' {
            apostrophes += 1;
            if apostrophes > 1 {
                return false;
            }
            continue;
        }
        return false;
    }
    true
}

fn is_pronoun_i_token(word: &str) -> bool {
    word == "I"
        || matches!(
            word,
            "I'm"
                | "I'll"
                | "I've"
                | "I'd"
                | "I\u{2019}m"
                | "I\u{2019}ll"
                | "I\u{2019}ve"
                | "I\u{2019}d"
        )
}

fn lowercase_stray_continuation(
    spans: &[TokenSpan],
    words: &[String],
    idx: usize,
    mut is_protected_term: impl FnMut(&str) -> bool,
) -> Option<String> {
    if spans[idx - 1].in_code || idx + 1 >= words.len() || spans[idx + 1].line_start {
        return None;
    }
    let tok = &words[idx];
    let (core, trail) = match tok.strip_suffix(',') {
        Some(stem) => (stem, ","),
        None => (tok.as_str(), ""),
    };
    if !is_single_title_ascii_word(core) {
        return None;
    }
    let lower = core.to_ascii_lowercase();
    let is_pure_cont = PURE_CONTINUATION_WORDS
        .binary_search(&lower.as_str())
        .is_ok();
    let is_dangling_adv = !is_pure_cont
        && DANGLING_CONTINUATION_ADVERBS
            .binary_search(&lower.as_str())
            .is_ok();
    if !is_pure_cont && !is_dangling_adv {
        return None;
    }

    // Preceding token must not carry sentence/clause-opening punctuation and must
    // be lowercase prose, "I"/"I'*", or a sentence-initial function word.
    let prev = &words[idx - 1];
    let (prev_stem, prev_had_comma) = match prev.strip_suffix(',') {
        Some(stem) => (stem, true),
        None => (prev.as_str(), false),
    };
    let prev_core = prev_stem.trim_start_matches(['(', '"', '\u{201c}']);
    let prev_at_sentence_start = idx - 1 == 0
        || spans[idx - 1].line_start
        || (idx >= 2 && ends_prose_sentence(&words[idx - 2], spans[idx - 2].line_start));
    let prev_lower = prev_core.replace('\u{2019}', "'").to_ascii_lowercase();
    let prev_multi_upper = prev_core.chars().filter(|c| c.is_uppercase()).count() >= 2
        && prev_core
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '\'' || c == '\u{2019}');
    let prev_ok = is_pure_lowercase_prose_word(prev_core)
        || is_pronoun_i_token(prev_core)
        || prev_multi_upper
        || (prev_at_sentence_start
            && is_single_title_ascii_word(prev_core)
            && SENTENCE_INITIAL_FUNCTION_WORDS
                .binary_search(&prev_lower.as_str())
                .is_ok());
    if !prev_ok {
        return None;
    }
    if is_dangling_adv
        && (prev_had_comma || CLAUSE_DANGLERS.binary_search(&prev_lower.as_str()).is_err())
    {
        return None;
    }

    // Following token must look like continuing prose (lowercase start, "I", or
    // multi-capital acronym/camelCase), never a single-capital Title Case title
    // word ("watched In Bruges", "read Into the Wild").
    let next = &words[idx + 1];
    let next_core = next
        .trim_start_matches(['(', '"', '\u{201c}'])
        .trim_end_matches(PROSE_SENTENCE_CLOSERS)
        .trim_end_matches('.');
    let next_starts_lower = next_core
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_lowercase);
    let next_multi_upper = next_core.chars().filter(|c| c.is_uppercase()).count() >= 2;
    if !next_starts_lower && !is_pronoun_i_token(next_core) && !next_multi_upper {
        return None;
    }
    if matches!(next_core, "the" | "a" | "an")
        && idx + 2 < words.len()
        && !spans[idx + 2].line_start
    {
        let next2 = words[idx + 2]
            .trim_end_matches(PROSE_SENTENCE_CLOSERS)
            .trim_end_matches('.');
        if is_single_title_ascii_word(next2) {
            return None;
        }
    }

    if is_protected_term(&lower) {
        return None;
    }

    Some(format!("{lower}{trail}"))
}

/// Joins "layout. Until we confirm it works." into one sentence: the
/// recognizer ended the sentence at a pause, but a clause opened by a
/// [TRAILING_SUBORDINATORS] word with no comma or other clause mark before its
/// own sentence end cannot stand alone. A break after `?` or `!`, at a line
/// start, or in code stays, as does a clause that ends in a question or is
/// only one word long.
fn join_false_break(spans: &[TokenSpan], words: &[String], idx: usize) -> Option<(String, String)> {
    if spans[idx].in_code || spans[idx - 1].in_code || spans[idx].line_start {
        return None;
    }
    let previous = &words[idx - 1];
    let stem = previous.strip_suffix('.')?;
    if !stem.ends_with(|c: char| c.is_ascii_lowercase())
        || !ends_prose_sentence(previous, spans[idx - 1].line_start)
    {
        return None;
    }
    let opener = &words[idx];
    let mut letters = opener.chars();
    let lower = opener.to_ascii_lowercase();
    if !letters.next().is_some_and(|c| c.is_ascii_uppercase())
        || !letters.all(|c| c.is_ascii_lowercase())
        || TRAILING_SUBORDINATORS
            .binary_search(&lower.as_str())
            .is_err()
    {
        return None;
    }
    let mut clause_words = 0;
    for (word, span) in words[idx + 1..].iter().zip(&spans[idx + 1..]) {
        if span.in_code || span.line_start {
            return None;
        }
        clause_words += 1;
        let core = word.trim_end_matches(CLOSERS_AFTER_TERMINAL);
        if core.contains([',', ';', ':', '?', '\u{2014}']) || core.ends_with("...") {
            return None;
        }
        if core.ends_with(['.', '!']) {
            break;
        }
    }
    (clause_words >= 2).then(|| (stem.to_owned(), lower))
}

fn ends_prose_sentence(prev: &str, at_line_start: bool) -> bool {
    let stem = prev.trim_end_matches(CLOSERS_AFTER_TERMINAL);
    if stem.ends_with('?') || stem.ends_with('!') {
        return !stem.contains("://");
    }
    if !stem.ends_with('.') || stem.ends_with("..") || stem.contains('\u{2026}') {
        return false;
    }
    let before_dot = &stem[..stem.len() - 1];
    let clean = before_dot.trim_start_matches(LEAD_OPENERS_BEFORE_ABBREV);
    if clean.is_empty() || clean.starts_with('-') {
        return false;
    }
    // Single-letter initials ("J.", "v.", "p.") and line-initial list numbers ("1.").
    if clean.len() == 1 && clean.as_bytes()[0].is_ascii_alphabetic() {
        return false;
    }
    if at_line_start && clean.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    // Dotted initialisms/abbreviations ("e.g.", "i.e.", "a.m.", "p.m.", "U.S.", "Ph.D.").
    if clean.contains('.')
        && clean.split('.').all(|seg| {
            !seg.is_empty() && seg.len() <= 3 && seg.bytes().all(|b| b.is_ascii_alphabetic())
        })
    {
        return false;
    }
    let lower = clean.to_ascii_lowercase();
    ABBREVIATIONS.binary_search(&lower.as_str()).is_err()
}

pub(crate) fn preserves_lowercase_sentence_start(word: &str, next: Option<&str>) -> bool {
    let rest = word.trim_start_matches(LEAD_OPENERS_BEFORE_ABBREV);
    let rest_no_close = rest.trim_end_matches(PROSE_SENTENCE_CLOSERS);
    let core = match rest_no_close.strip_suffix('.') {
        Some(stem) if !stem.contains('.') => stem,
        _ => rest_no_close,
    };
    if matches!(core, "etc" | "vs") || CLI_ONLY_COMMANDS.binary_search(&core).is_ok() {
        return true;
    }
    if matches!(core, "git" | "cargo")
        && let Some(arg) = next
    {
        let arg_core = arg
            .trim_end_matches(PROSE_SENTENCE_CLOSERS)
            .trim_end_matches('.');
        if arg_core.starts_with('-') || CLI_SUBCOMMANDS.binary_search(&arg_core).is_ok() {
            return true;
        }
    }
    false
}

fn capitalize_sentence_follower(words: &[String], idx: usize) -> Option<String> {
    let next = &words[idx];
    let lead_len = next.len() - next.trim_start_matches(['"', '\u{201c}']).len();
    let lead = &next[..lead_len];
    let rest = &next[lead_len..];
    let rest_no_close = rest.trim_end_matches(PROSE_SENTENCE_CLOSERS);
    let core = match rest_no_close.strip_suffix('.') {
        Some(stem) if !stem.contains('.') => stem,
        _ => rest_no_close,
    };
    let trail = &rest[core.len()..];

    if !is_pure_lowercase_prose_word(core)
        || preserves_lowercase_sentence_start(next, words.get(idx + 1).map(String::as_str))
    {
        return None;
    }

    let first_upper = core.as_bytes()[0].to_ascii_uppercase() as char;
    Some(format!("{lead}{first_upper}{}{trail}", &core[1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_tables_are_sorted_and_unique() {
        for (name, table) in [
            ("ABBREVIATIONS", ABBREVIATIONS),
            ("CLI_ONLY_COMMANDS", CLI_ONLY_COMMANDS),
            ("CLI_SUBCOMMANDS", CLI_SUBCOMMANDS),
            ("NON_PRONOUN_I_PREDECESSORS", NON_PRONOUN_I_PREDECESSORS),
            ("PURE_CONTINUATION_WORDS", PURE_CONTINUATION_WORDS),
            (
                "DANGLING_CONTINUATION_ADVERBS",
                DANGLING_CONTINUATION_ADVERBS,
            ),
            ("CLAUSE_DANGLERS", CLAUSE_DANGLERS),
            ("TRAILING_SUBORDINATORS", TRAILING_SUBORDINATORS),
            (
                "SENTENCE_INITIAL_FUNCTION_WORDS",
                SENTENCE_INITIAL_FUNCTION_WORDS,
            ),
        ] {
            assert!(
                table.windows(2).all(|pair| pair[0] < pair[1]),
                "{name} must be strictly sorted and deduplicated"
            );
            assert!(
                table
                    .iter()
                    .all(|entry| entry.to_ascii_lowercase() == *entry),
                "{name} entries must be lowercase"
            );
        }
    }

    #[test]
    fn capitalizes_lowercase_words_after_sentence_terminators() {
        for (heard, expected) in [
            (
                "of the other images. and the canvas UI",
                "of the other images. And the canvas UI",
            ),
            (
                "does that make sense? really",
                "does that make sense? Really",
            ),
            (
                "check the header. at the top",
                "check the header. At the top",
            ),
            (
                "keep the fallback. for safety",
                "keep the fallback. For safety",
            ),
            (
                "ship the patch. when it passes",
                "ship the patch. When it passes",
            ),
            ("did that fail? too", "did that fail? Too"),
            ("great job! don't touch it", "great job! Don't touch it"),
            ("it passed. it's green now.", "it passed. It's green now."),
            ("first line.\nsecond line.", "first line.\nSecond line."),
            (
                r#"he said "stop." then left"#,
                r#"he said "stop." Then left"#,
            ),
        ] {
            assert_eq!(apply(heard, "en", &[]), expected, "{heard}");
            // Idempotence check.
            assert_eq!(apply(expected, "en", &[]), expected, "{expected}");
        }
    }

    #[test]
    fn sentence_capitalizer_skips_abbreviations_ellipses_brands_paths_and_code() {
        for untouched in [
            "Use e.g. foo and i.e. bar.",
            "Bring apples, pears, etc. and oranges.",
            "Compare a vs. b and c v. d.",
            "Ask Dr. smith and Mr. jones or Ms. lee and Prof. clark.",
            "Meet at 10 a.m. tomorrow or 2 p.m. on Friday.",
            "Check Fig. two, No. five, approx. ten, Dept. six, Inc. and Ltd. or Corp. filings.",
            "Born in Jan. or Feb. or Sept. or Dec. last year.",
            "Wait... and then check again.",
            "Hmm\u{2026} maybe tomorrow.",
            "Check version 1. iOS is ready.",
            "Ship the build. macOS stays fast.",
            "Test the client. gRPC and eBay work.",
            "Inspect foo.rs bar and baz.ts qux.",
            "Done. foo.rs is clean.",
            "Done. anoma.ly/hex is live.",
            "Done. https://a.b/c works.",
            "Done. v2.3 shipped.",
            "Done. --flag works.",
            "Done. npm install passed.",
            "Done. git status is clean.",
            "Done. git status.",
            "Done. cargo check.",
            "Done. git --version",
            "1. first list item",
            "Run `done. and` now.",
        ] {
            assert_eq!(apply(untouched, "en", &[]), untouched, "{untouched}");
        }
        assert_eq!(
            apply("Done. git history is clean.", "en", &[]),
            "Done. Git history is clean."
        );
    }

    #[test]
    fn recases_standalone_english_pronoun_i_and_contractions_safely() {
        for (heard, expected) in [
            ("yeah i don't know", "yeah I don't know"),
            ("i didn't know that", "I didn't know that"),
            (
                "i'm sure i'll see what i've missed and i'd fix it",
                "I'm sure I'll see what I've missed and I'd fix it",
            ),
            (
                "i\u{2019}m ready and i\u{2019}ll go",
                "I\u{2019}m ready and I\u{2019}ll go",
            ),
            ("wait, am i muted?", "wait, am I muted?"),
            ("(i think so)", "(I think so)"),
        ] {
            assert_eq!(apply(heard, "en", &[]), expected, "{heard}");
            assert_eq!(apply(expected, "en", &[]), expected, "{expected}");
        }

        for untouched in [
            "for i in range",
            "let i = 0",
            "var i = 1",
            "int i = 0;",
            "const i = 2",
            "check arr[i] and matrix[i][j]",
            "pass -i to grep",
            "when i = 0 or i == 1 or i < 10 or i > 0",
            "increment i++ or i-- or i += 1",
            "open a/i/b and foo.i",
            "check `i` and `for i in xs`",
            "char 'i' in ASCII",
            "(i) first clause, (ii) second clause",
            "i. first roman item",
            "object { i: 0 }",
            "say i'",
        ] {
            assert_eq!(apply(untouched, "en", &[]), untouched, "{untouched}");
        }
    }

    #[test]
    fn lowercases_mid_sentence_stray_continuation_capitals_without_touching_boundaries_or_names() {
        for (heard, expected) in [
            (
                "could be nicer And sort of clean",
                "could be nicer and sort of clean",
            ),
            (
                "slopped up With agents today",
                "slopped up with agents today",
            ),
            (
                "swarms and Just wanted to check",
                "swarms and just wanted to check",
            ),
            ("plan for Maybe you can help", "plan for maybe you can help"),
            (
                "talking About OpenCode With the team",
                "talking about OpenCode with the team",
            ),
            ("I Just wanted to ask", "I just wanted to ask"),
            (
                "done. and Just wanted to check With them",
                "done. And just wanted to check with them",
            ),
        ] {
            assert_eq!(apply(heard, "en", &[]), expected, "{heard}");
            assert_eq!(apply(expected, "en", &[]), expected, "{expected}");
        }

        // Real missing-period sentence/question starts, Title Case titles,
        // proper nouns, acronyms, camelCase, colons, and active vocabulary stay untouched.
        for untouched in [
            "that for them Are we supposed to wait",
            "check the math Do we use floats",
            "bugs or issues Is anyone looking",
            "nothing in here There's an extra file",
            "look at this What do you think",
            "we ship on Monday with OpenCode",
            "watched Gone With the Wind yesterday",
            "built on Ruby On Rails today",
            "watched In Bruges last night",
            "read Into the Wild on vacation",
            "Note: With this flag enabled it passes",
        ] {
            assert_eq!(apply(untouched, "en", &[]), untouched, "{untouched}");
        }

        // Active vocabulary or screen terms protect capitalized names/tools ("Just").
        assert_eq!(
            apply("run Just build in the repo", "en", &["Just"]),
            "run Just build in the repo"
        );
    }

    #[test]
    fn non_english_and_auto_languages_are_never_modified() {
        let sample = "dimmi i nomi. e poi And vai";
        for lang in [
            "it", "it-IT", "es", "de", "fr", "pt-BR", "zh-CN", "auto", "",
        ] {
            assert_eq!(apply(sample, lang, &[]), sample, "{lang}");
        }
    }

    #[test]
    fn joins_a_trailing_clause_split_off_by_a_pause_period() {
        for (heard, expected) in [
            (
                "I want to keep the current layout. Until we confirm the new one works.",
                "I want to keep the current layout until we confirm the new one works.",
            ),
            (
                "leave it running. Unless the build fails",
                "leave it running unless the build fails",
            ),
            (
                "I skipped the call. Because the agenda moved. Then I wrote the notes.",
                "I skipped the call because the agenda moved. Then I wrote the notes.",
            ),
        ] {
            assert_eq!(apply(heard, "en", &[]), expected, "{heard}");
        }
    }

    #[test]
    fn keeps_real_sentences_opened_by_a_subordinator() {
        for text in [
            "keep the layout. Until then, we wait.",
            "keep the layout. Until we confirm it, nothing ships.",
            "why did it fail? Because the disk was full.",
            "it stopped! Because the disk was full.",
            "keep the layout. Until when?",
            "keep the layout. Until.",
            "keep the layout.\nUntil we confirm the new one works.",
            "ship it Jan. Until we hear back.",
            "we use the API. Until we confirm the new one works.",
            "keep the layout. Until we confirm\nthe new one works.",
        ] {
            assert_eq!(apply(text, "en", &[]), text, "{text}");
        }
    }
}
