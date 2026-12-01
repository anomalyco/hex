//! Tier 0 deterministic command grammar (< 1 ms, zero allocations beyond
//! small token vectors, zero network or process I/O).
//!
//! Only standalone imperative utterances of at most MAX_COMMAND_WORDS (7)
//! words can match. Questions, multi-sentence prose, quoted literals, code or
//! path punctuation, negations, subordinate clauses, and trailing predicates
//! are rejected immediately so normal dictation passes through untouched.

/// Hard word-count ceiling for standalone Tier 0 voice remote commands.
pub(crate) const MAX_COMMAND_WORDS: usize = 7;

/// Direction for cursor-preserving smooth pixel scrolling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScrollDirection {
    Up,
    Down,
    Top,
    Bottom,
}

impl ScrollDirection {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Up => "scroll_up",
            Self::Down => "scroll_down",
            Self::Top => "scroll_top",
            Self::Bottom => "scroll_bottom",
        }
    }
}

/// Syntactic candidate produced by the Tier 0 FSM before session resolution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ParsedIntent {
    Scroll(ScrollDirection),
    GoBack,
    SwitchSession {
        query_tokens: Vec<String>,
        explicit_session_noun: bool,
        possessive: bool,
    },
}

const LEADING_HESITATIONS: &[&str] = &["um", "uh", "uhh", "umm", "erm", "er"];
const SESSION_NOUNS: &[&str] = &["session", "tab", "agent", "thread", "chat"];

/// Words that introduce clauses, predicates, prepositional modifiers,
/// pronouns, or relative phrases and therefore cannot belong to a short
/// standalone session slot.
#[rustfmt::skip]
const FORBIDDEN_TARGET_TOKENS: &[&str] = &[
    "and", "or", "but", "then", "so", "because", "while", "when", "if", "unless", "until",
    "before", "after", "once", "where", "which", "that", "who", "whom", "whose", "whether",
    "is", "are", "was", "were", "be", "been", "being", "am", "has", "have", "had", "does",
    "do", "did", "can", "could", "will", "would", "should", "must", "might", "may",
    "in", "on", "at", "from", "into", "onto", "with", "without", "by", "for", "about",
    "through", "during", "instead", "over", "under", "between", "within", "across", "to", "of",
    "it", "its", "them", "they", "their", "this", "these", "those", "something", "anything",
    "everything", "nothing", "someone", "anyone", "everyone", "another", "other", "others",
    "each", "every", "both", "all", "some", "any", "none", "not", "no", "never", "dont",
    "don't", "cant", "can't", "wont", "won't", "isnt", "isn't", "arent", "aren't",
    "now", "later", "today", "tomorrow", "yesterday", "soon", "already", "still", "just",
    "previous", "last", "next", "first",
];

/// Common English/editor destinations that should remain ordinary prose when
/// spoken as bare "go to X" or "switch to X" without "session"/"tab".
const BARE_IDIOM_PHRASES: &[&[&str]] = &[
    &["sleep"],
    &["bed"],
    &["lunch"],
    &["dinner"],
    &["breakfast"],
    &["work"],
    &["home"],
    &["school"],
    &["town"],
    &["definition"],
    &["declaration"],
    &["implementation"],
    &["references"],
    &["type", "definition"],
    &["line"],
    &["settings"],
    &["preferences"],
    &["system", "settings"],
    &["dark", "mode"],
    &["light", "mode"],
    &["release", "mode"],
    &["debug", "mode"],
    &["airplane", "mode"],
    &["focus", "mode"],
    &["full", "screen"],
    &["fullscreen"],
    &["production"],
    &["staging"],
    &["localhost"],
];

struct RawToken {
    word: String,
    ended_sentence: bool,
    had_comma: bool,
}

/// Parses text in < 1 ms into a Tier 0 command candidate, or None when text
/// is ordinary dictation prose.
pub(crate) fn parse_tier0(text: &str) -> Option<ParsedIntent> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 96 || trimmed.contains('\n') {
        return None;
    }
    if trimmed.ends_with('?')
        || trimmed.starts_with(['"', '\'', '\u{201c}', '\u{2018}', '`'])
        || trimmed.ends_with(['"', '\u{201d}', '`'])
    {
        return None;
    }
    if trimmed.contains([
        ':', ';', '/', '\\', '@', '=', '+', '*', '#', '$', '%', '^', '&', '(', ')', '[', ']', '{',
        '}', '<', '>',
    ]) {
        return None;
    }

    let raw = tokenize(trimmed)?;
    if raw.is_empty() || raw.len() > MAX_COMMAND_WORDS {
        return None;
    }
    // Any sentence-ending mark before the final word means multiple sentences.
    if raw[..raw.len() - 1]
        .iter()
        .any(|token| token.ended_sentence)
    {
        return None;
    }

    let mut start = 0usize;
    let mut end = raw.len();

    if start < end && LEADING_HESITATIONS.contains(&raw[start].word.as_str()) {
        start += 1;
    }
    if start < end && raw[start].word == "please" {
        start += 1;
    }
    if end > start && raw[end - 1].word == "please" {
        end -= 1;
    }

    let body = &raw[start..end];
    if body.len() < 2 {
        return None;
    }
    // Commas inside the core command body ("scroll down, then wait",
    // "go to hex, fix tests") indicate multi-clause prose; only a comma
    // immediately before a trailing "please" is harmless.
    let body_comma_limit = if end < raw.len() {
        body.len() - 1
    } else {
        body.len()
    };
    if body[..body_comma_limit].iter().any(|token| token.had_comma) {
        return None;
    }

    let words: Vec<&str> = body.iter().map(|token| token.word.as_str()).collect();
    if let Some(direction) = parse_scroll(&words) {
        return Some(ParsedIntent::Scroll(direction));
    }
    if is_go_back(&words) {
        return Some(ParsedIntent::GoBack);
    }
    parse_switch_session(&words)
}

fn tokenize(trimmed: &str) -> Option<Vec<RawToken>> {
    let mut out = Vec::with_capacity(8);
    for piece in trimmed.split_whitespace() {
        let ended_sentence = piece.ends_with(['.', '!', '?']);
        let had_comma = piece.ends_with(',');
        let stripped = piece
            .trim_matches(|ch: char| matches!(ch, '.' | '!' | ',' | '-' | '\u{2014}' | '\u{2013}'));
        if stripped.is_empty() {
            if (ended_sentence || had_comma)
                && let Some(prev) = out.last_mut()
            {
                let prev: &mut RawToken = prev;
                prev.ended_sentence |= ended_sentence;
                prev.had_comma |= had_comma;
            }
            continue;
        }
        let mut word = String::with_capacity(stripped.len());
        for ch in stripped.chars() {
            if ch.is_alphanumeric() {
                word.extend(ch.to_lowercase());
            } else if matches!(ch, '\'' | '\u{2019}' | '-' | '_') {
                word.push(if ch == '\u{2019}' { '\'' } else { ch });
            } else {
                return None;
            }
        }
        let word = word.trim_matches(['\'', '-', '_']).to_owned();
        if word.is_empty() {
            continue;
        }
        out.push(RawToken {
            word,
            ended_sentence,
            had_comma,
        });
        if out.len() > MAX_COMMAND_WORDS {
            return None;
        }
    }
    Some(out)
}

fn parse_scroll(words: &[&str]) -> Option<ScrollDirection> {
    match words {
        ["scroll", "up"]
        | ["scroll", "up", "now"]
        | ["scroll", "up", "a", "bit"]
        | ["scroll", "up", "a", "little"]
        | ["page", "up"] => Some(ScrollDirection::Up),
        ["scroll", "down"]
        | ["scroll", "down", "now"]
        | ["scroll", "down", "a", "bit"]
        | ["scroll", "down", "a", "little"]
        | ["page", "down"] => Some(ScrollDirection::Down),
        ["scroll" | "go" | "jump" | "back", "to", "top"]
        | ["scroll" | "go" | "jump" | "back", "to", "the", "top"]
        | ["scroll", "all", "the", "way", "up"] => Some(ScrollDirection::Top),
        ["scroll" | "go" | "jump", "to", "bottom"]
        | ["scroll" | "go" | "jump", "to", "the", "bottom"]
        | ["scroll", "all", "the", "way", "down"] => Some(ScrollDirection::Bottom),
        _ => None,
    }
}

fn is_go_back(words: &[&str]) -> bool {
    matches!(
        words,
        ["go", "back"]
            | ["switch", "back"]
            | ["previous", "session"]
            | ["last", "session"]
            | [
                "go" | "switch" | "back",
                "to",
                "previous" | "last",
                "session" | "tab"
            ]
            | [
                "go" | "switch" | "back",
                "to",
                "the" | "my",
                "previous" | "last",
                "session" | "tab"
            ]
    )
}

fn parse_switch_session(words: &[&str]) -> Option<ParsedIntent> {
    let rest = match words {
        ["go" | "switch", "to", rest @ ..] if !rest.is_empty() => rest,
        _ => return None,
    };

    let mut possessive = false;
    let mut rest = match rest.first().copied() {
        Some("my") => {
            possessive = true;
            &rest[1..]
        }
        Some("the") => &rest[1..],
        _ => rest,
    };
    if rest.is_empty() {
        return None;
    }

    let mut explicit_session_noun = false;
    if rest.len() >= 2 && SESSION_NOUNS.contains(&rest[rest.len() - 1]) {
        explicit_session_noun = true;
        rest = &rest[..rest.len() - 1];
    } else if rest.len() >= 2 && SESSION_NOUNS.contains(&rest[0]) {
        explicit_session_noun = true;
        rest = &rest[1..];
        if matches!(rest.first().copied(), Some("the" | "my")) {
            possessive |= rest[0] == "my";
            rest = &rest[1..];
        }
    }

    if rest.is_empty() || rest.len() > 4 {
        return None;
    }
    if rest
        .iter()
        .any(|word| FORBIDDEN_TARGET_TOKENS.contains(word))
    {
        return None;
    }
    let mut query_tokens = Vec::with_capacity(rest.len());
    for raw_word in rest {
        let base = raw_word.strip_suffix("'s").unwrap_or(raw_word);
        if base.contains('\'') {
            return None;
        }
        for sub in base.split(['-', '_']) {
            if !sub.is_empty() {
                if FORBIDDEN_TARGET_TOKENS.contains(&sub) {
                    return None;
                }
                query_tokens.push(sub.to_owned());
            }
        }
    }
    if query_tokens.is_empty() || query_tokens.len() > 4 {
        return None;
    }

    if !explicit_session_noun {
        let refs: Vec<&str> = query_tokens.iter().map(String::as_str).collect();
        if BARE_IDIOM_PHRASES.contains(&refs.as_slice()) {
            return None;
        }
        if matches!(
            refs.first().copied(),
            Some("line" | "step" | "page" | "row" | "column" | "item")
        ) {
            return None;
        }
    }

    Some(ParsedIntent::SwitchSession {
        query_tokens,
        explicit_session_noun,
        possessive,
    })
}
