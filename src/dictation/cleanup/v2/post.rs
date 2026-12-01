//! Post-tagger consistency passes for Clean up what I say v2:
//! - preserve an explicit meridiem ("a.m." / "p.m.") deleted inside a spoken
//!   time self-correction when its immediate repair is a bare 12-hour clock
//!   time ("10 a.m., sorry, 10:30" -> "10:30 a.m."), never inventing one;
//! - join 2-3 adjacent plain words whose lowercase alphanumeric letters match
//!   an active mixed-case or technical hyphenated vocabulary term;
//! - normalize mixed-dot spoken emails where ASR already wrote dots but left
//!   "at" (or domain "dot") spoken ("Alex.smith at example.com" ->
//!   "alex.smith@example.com");
//! - align a "first.<near_last>@domain" email handle's surname to an explicit
//!   "First Last" name spoken in the same utterance when within one edit.

mod dev_itn;

use std::collections::HashMap;
use std::sync::LazyLock;

pub(super) use dev_itn::normalize_developer_tokens;

use regex::Regex;

use super::itn::{is_amount_word, is_ones, is_tens, norm};
use crate::dictation::screen_vocabulary::is_technical_kebab;

static ATTACHED_TIME_MERIDIEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(\d{1,2})(?:[:.][0-5]\d)?(a\.m\.?|p\.m\.?|am|pm)$")
        .expect("a fixed pattern compiles")
});

static STANDALONE_MERIDIEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(a\.m\.?|p\.m\.?|am|pm)$").expect("a fixed pattern compiles")
});

static CLOCK_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{1,2})(?:[:.][0-5]\d)?$").expect("a fixed pattern compiles"));

static BARE_CLOCK_REPAIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^([(\[{"\x{201c}\x{2018}]*)(\d{1,2})[:.]([0-5]\d)([,.?!:;)\]}"\x{201d}\x{2019}]*)$"#,
    )
    .expect("a fixed pattern compiles")
});

static EMAIL_HANDLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([A-Za-z]+)\.([A-Za-z]{4,})@([A-Za-z0-9](?:[A-Za-z0-9.-]*[A-Za-z0-9])?)")
        .expect("a fixed pattern compiles")
});

/// Matches a dotted email local part followed by spoken "at" and either a
/// dotted domain ("example.com") or a spoken-dot domain ("example dot com"),
/// never crossing newlines.
static MIXED_DOT_EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"([A-Za-z][A-Za-z0-9_-]*(?:\.[A-Za-z][A-Za-z0-9_-]*)+)[ \t]+[Aa][Tt][ \t]+([A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?:(?:\.|[ \t]+[Dd][Oo][Tt][ \t]+)[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?)+)",
    )
    .expect("a fixed pattern compiles")
});

static SPOKEN_DOT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ \t]+[Dd][Oo][Tt][ \t]+").expect("a fixed pattern compiles"));

/// Recognized email domain TLDs for mixed-dot email normalization (excludes
/// source-code extensions like `.rs`, `.ts`, `.sh`, `.so`).
const EMAIL_TLDS: &[&str] = &[
    "com", "org", "net", "io", "dev", "ai", "co", "app", "edu", "gov", "ly", "gg", "xyz", "me",
    "uk", "ca", "de", "fr", "jp", "us", "au", "eu", "nl", "ch", "se", "nz", "in", "br", "es", "it",
    "info", "biz",
];

/// File extensions and web TLDs that disqualify a dotted left-hand token from
/// being treated as an email local part ("billing.ts at github.com",
/// "example.com at github.com").
const LOCAL_BLOCKED_SUFFIXES: &[&str] = &[
    "rs",
    "ts",
    "tsx",
    "js",
    "jsx",
    "py",
    "go",
    "sh",
    "zsh",
    "so",
    "md",
    "mdx",
    "json",
    "jsonl",
    "ndjson",
    "toml",
    "yaml",
    "yml",
    "txt",
    "html",
    "css",
    "scss",
    "sql",
    "swift",
    "kt",
    "java",
    "rb",
    "php",
    "cpp",
    "hpp",
    "c",
    "h",
    "wgsl",
    "onnx",
    "gguf",
    "plist",
    "xcprivacy",
    "proto",
    "graphql",
    "tf",
    "nix",
    "lua",
    "zig",
    "csv",
    "xml",
    "pdf",
    "png",
    "jpg",
    "jpeg",
    "svg",
    "gif",
    "mp3",
    "mp4",
    "wav",
    "zip",
    "tar",
    "gz",
    "dmg",
    "pkg",
    "app",
    "exe",
    "dll",
    "log",
    "env",
    "lock",
    "bak",
    "tmp",
    "cfg",
    "ini",
    "conf",
    "com",
    "org",
    "net",
    "io",
    "dev",
    "ai",
    "edu",
    "gov",
    "xyz",
    "gg",
];

const MERIDIEM_OR_OCLOCK: &[&str] = &["am", "pm", "a.m", "p.m", "a.m.", "p.m.", "o'clock"];
const NON_CLOCK_FOLLOWERS: &[&str] = &[
    "percent",
    "percentage",
    "per",
    "times",
    "x",
    "each",
    "apiece",
    "points",
    "point",
    "people",
    "person",
    "items",
    "days",
    "weeks",
    "months",
    "years",
];
const OPEN_QUOTES_BRACKETS: &[char] = &['(', '[', '{', '"', '\'', '\u{201c}', '\u{2018}'];
const CLOSE_PUNCT: &[char] = &[
    ',', '.', '?', '!', ';', ':', ')', ']', '}', '"', '\'', '\u{201d}', '\u{2019}',
];

fn canonical_meridiem(raw: &str) -> String {
    let dotted = raw.contains('.');
    let first = raw.chars().next().unwrap_or('a');
    let upper = first.is_uppercase();
    let is_am = first.eq_ignore_ascii_case(&'a');
    match (is_am, dotted, upper) {
        (true, true, true) => "A.M.".into(),
        (true, true, false) => "a.m.".into(),
        (true, false, true) => "AM".into(),
        (true, false, false) => "am".into(),
        (false, true, true) => "P.M.".into(),
        (false, true, false) => "p.m.".into(),
        (false, false, true) => "PM".into(),
        (false, false, false) => "pm".into(),
    }
}

fn is_clock_predecessor(token: &str) -> bool {
    let cleaned = norm(token);
    if cleaned.is_empty() || cleaned == "i" {
        return false;
    }
    if let Some(found) = CLOCK_TOKEN.captures(&cleaned) {
        return found[1]
            .parse::<u32>()
            .is_ok_and(|hour| (1..=12).contains(&hour));
    }
    cleaned == "o'clock" || is_ones(&cleaned) || is_tens(&cleaned)
}

/// Extracts the last explicit clock-time meridiem inside a deleted correction
/// run, if the speaker stated one ("10 a.m., sorry" -> Some("a.m.")).
/// Standalone "am" without a preceding clock token ("I am, sorry") is
/// ignored so the English verb never becomes a meridiem.
pub(super) fn deleted_time_meridiem(deleted_words: &[&str]) -> Option<String> {
    let mut found = None;
    for (index, &word) in deleted_words.iter().enumerate() {
        let trimmed = word
            .trim_matches(|ch| "\"\x27()[]{}\u{201c}\u{201d}\u{2018}\u{2019}\x60".contains(ch))
            .trim_end_matches([',', '?', '!', ';', ':']);
        if let Some(cap) = ATTACHED_TIME_MERIDIEM.captures(trimmed) {
            if cap[1]
                .parse::<u32>()
                .is_ok_and(|hour| (1..=12).contains(&hour))
            {
                found = Some(canonical_meridiem(&cap[2]));
            }
            continue;
        }
        if STANDALONE_MERIDIEM.is_match(trimmed)
            && index > 0
            && is_clock_predecessor(deleted_words[index - 1])
        {
            found = Some(canonical_meridiem(trimmed));
            continue;
        }
        if index >= 2 {
            let prev = norm(deleted_words[index - 1]);
            let curr = norm(word);
            if matches!((prev.as_str(), curr.as_str()), ("a", "m") | ("p", "m"))
                && is_clock_predecessor(deleted_words[index - 2])
            {
                let upper = deleted_words[index - 1]
                    .chars()
                    .find(|ch| ch.is_alphabetic())
                    .is_some_and(char::is_uppercase);
                let raw = format!("{prev}.{curr}.");
                found = Some(if upper { raw.to_uppercase() } else { raw });
            }
        }
    }
    found
}

/// Carries each deleted correction's meridiem onto its immediate repair token
/// when that repair is a bare 12-hour H:MM or H.MM clock time.
pub(super) fn restore_meridiems(out: &mut [String], repairs: &[(usize, String)]) {
    for (at, meridiem) in repairs {
        let Some(token) = out.get(*at).cloned() else {
            continue;
        };
        let Some(cap) = BARE_CLOCK_REPAIR.captures(&token) else {
            continue;
        };
        let Ok(hour) = cap[2].parse::<u32>() else {
            continue;
        };
        if !(1..=12).contains(&hour) {
            continue;
        }
        if let Some(next) = out.get(at + 1) {
            let next_norm = norm(next);
            if MERIDIEM_OR_OCLOCK.contains(&next_norm.as_str())
                || is_amount_word(&next_norm)
                || NON_CLOCK_FOLLOWERS.contains(&next_norm.as_str())
            {
                continue;
            }
        }
        let lead = &cap[1];
        let minute = &cap[3];
        let trail = &cap[4];
        let clean_trail = if meridiem.ends_with('.') && trail.starts_with('.') {
            &trail[1..]
        } else {
            trail
        };
        out[*at] = format!("{lead}{hour}:{minute} {meridiem}{clean_trail}");
    }
}

/// Active mixed-case and technical hyphenated vocabulary terms indexed by
/// their lowercase alphanumeric concatenation, in priority order.
#[derive(Default)]
pub(super) struct CompoundVocabulary {
    by_alnum: HashMap<String, String>,
}

impl CompoundVocabulary {
    /// The speaker's own vocabulary: a mixed-case name and a technical
    /// hyphenated term both join ("Cloud sync" to "CloudSync", "react query"
    /// to "react-query").
    pub(super) fn new<'a>(terms: impl IntoIterator<Item = &'a str>) -> Self {
        Self::with_screen(terms, std::iter::empty::<&str>())
    }

    /// The speaker's vocabulary first, then one capture's screen vocabulary.
    /// A screen scrape annotates a window, not the words the speaker chose, so
    /// an all-lowercase kebab slug read off it ("dark-mode" in a settings pane)
    /// never hyphenates an ordinary prose pair ("dark mode"): only its
    /// mixed-case names join. A lowercase slug joins when the speaker saved
    /// it; saved terms reach both constructors unchanged.
    pub(super) fn with_screen<'a, 'b>(
        terms: impl IntoIterator<Item = &'a str>,
        screen: impl IntoIterator<Item = &'b str>,
    ) -> Self {
        let mut by_alnum = HashMap::new();
        for raw in terms {
            add(&mut by_alnum, raw, true);
        }
        for raw in screen {
            add(&mut by_alnum, raw, false);
        }
        Self { by_alnum }
    }

    /// Joins 2-3 adjacent plain words whose lowercase alphanumeric letters
    /// match an active compound term, preserving edge punctuation and "'s".
    pub(super) fn join(&self, rendered: &str) -> String {
        if self.by_alnum.is_empty() || rendered.is_empty() {
            return rendered.to_owned();
        }
        rendered
            .split('\n')
            .map(|subline| self.join_subline(subline))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn join_subline(&self, line: &str) -> String {
        let leading_spaces = line.len() - line.trim_start_matches(' ').len();
        let trimmed = &line[leading_spaces..];
        if trimmed.is_empty() {
            return line.to_owned();
        }
        let tokens: Vec<&str> = trimmed.split(' ').collect();
        let mut out = Vec::with_capacity(tokens.len());
        let mut index = 0;
        while index < tokens.len() {
            let mut matched = None;
            for span in [3_usize, 2_usize] {
                if index + span <= tokens.len()
                    && let Some(joined) = self.try_span(&tokens[index..index + span])
                {
                    matched = Some((joined, span));
                    break;
                }
            }
            if let Some((joined, span)) = matched {
                out.push(joined);
                index += span;
            } else {
                out.push(tokens[index].to_owned());
                index += 1;
            }
        }
        format!("{}{}", &line[..leading_spaces], out.join(" "))
    }

    fn try_span(&self, span: &[&str]) -> Option<String> {
        let first = span.first()?;
        let lead_len = first.len() - first.trim_start_matches(OPEN_QUOTES_BRACKETS).len();
        let lead = &first[..lead_len];
        let first_core = &first[lead_len..];
        if !is_plain_alnum(first_core) {
            return None;
        }
        let mut key = alnum_lower(first_core);
        for &middle in &span[1..span.len() - 1] {
            if !is_plain_alnum(middle) {
                return None;
            }
            key.push_str(&alnum_lower(middle));
        }
        let last = *span.last()?;
        let trimmed_last = last.trim_end_matches(|ch: char| {
            matches!(
                ch,
                ',' | '.' | '?' | '!' | ';' | ':' | ')' | ']' | '}' | '"' | '\u{201d}'
            )
        });
        let trail = &last[trimmed_last.len()..];
        let (last_core, possessive) = if let Some(stem) = trimmed_last.strip_suffix("'s") {
            (stem, "'s")
        } else if let Some(stem) = trimmed_last.strip_suffix("\u{2019}s") {
            (stem, "\u{2019}s")
        } else {
            (trimmed_last, "")
        };
        if !is_plain_alnum(last_core) {
            return None;
        }
        key.push_str(&alnum_lower(last_core));
        if key.chars().count() < 5 {
            let mut cores = Vec::with_capacity(span.len());
            cores.push(first_core);
            cores.extend_from_slice(&span[1..span.len() - 1]);
            cores.push(last_core);
            let has_prose_word = cores.iter().any(|core| {
                core.chars().count() >= 2
                    && crate::dictation::short_terms::is_short_english_stopword(core)
            });
            let all_single_chars = cores.iter().all(|core| core.chars().count() == 1);
            if has_prose_word || (all_single_chars && cores.len() < 3) {
                return None;
            }
        }
        let canonical = self.by_alnum.get(&key)?;
        Some(format!("{lead}{canonical}{possessive}{trail}"))
    }
}

/// Adds one join target under its lowercase alphanumeric letters. When
/// slug is false the term is screen vocabulary, whose all-lowercase kebab
/// identifiers are read off a window rather than saved by the speaker, so
/// only its mixed-case names join.
fn add(by_alnum: &mut HashMap<String, String>, raw: &str, slug: bool) {
    let term = raw.trim();
    if term.is_empty() || term.contains(char::is_whitespace) || term.contains(['@', '/', '\\', ':'])
    {
        return;
    }
    let mixed_case =
        term.chars().skip(1).any(char::is_uppercase) && term.chars().any(char::is_lowercase);
    let short_alnum_id = term.chars().any(|ch| ch.is_ascii_digit())
        && term.chars().any(char::is_alphabetic)
        && crate::dictation::short_terms::is_corroborated_short_identifier(term, false);
    let hyphenated = term.contains('-')
        && !term.starts_with('-')
        && !term.ends_with('-')
        && (mixed_case || (slug && is_technical_kebab(term)));
    if !mixed_case && !hyphenated && !short_alnum_id {
        return;
    }
    let key = alnum_lower(term);
    let len = key.chars().count();
    if len >= 5
        || ((3..=4).contains(&len)
            && !crate::dictation::short_terms::is_short_english_stopword(&key))
    {
        by_alnum.entry(key).or_insert_with(|| term.to_owned());
    }
}

fn is_plain_alnum(token: &str) -> bool {
    !token.is_empty() && token.chars().all(char::is_alphanumeric)
}

fn alnum_lower(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_title_name(word: &str, min_chars: usize) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_alphabetic() || !first.is_uppercase() {
        return false;
    }
    let mut count = 1;
    for ch in chars {
        if !ch.is_alphabetic() || !ch.is_lowercase() {
            return false;
        }
        count += 1;
    }
    count >= min_chars
}

fn edit_distance(left: &str, right: &str) -> usize {
    let right_chars: Vec<char> = right.chars().collect();
    let mut prev: Vec<usize> = (0..=right_chars.len()).collect();
    let mut curr = vec![0; right_chars.len() + 1];
    for (i, lc) in left.chars().enumerate() {
        curr[0] = i + 1;
        for (j, &rc) in right_chars.iter().enumerate() {
            let cost = usize::from(lc != rc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[right_chars.len()]
}

fn match_case(template: &str, lower_value: &str) -> String {
    if template.chars().all(char::is_uppercase) {
        return lower_value.to_uppercase();
    }
    let mut t_chars = template.chars();
    if t_chars.next().is_some_and(char::is_uppercase) && t_chars.all(char::is_lowercase) {
        let mut out_chars = lower_value.chars();
        if let Some(first) = out_chars.next() {
            return first.to_uppercase().chain(out_chars).collect();
        }
    }
    lower_value.to_owned()
}

/// Normalizes mixed-dot spoken emails where ASR already inserted dots into the
/// local part (and usually the domain) while leaving "at" as a spoken word
/// ("Alex.smith at example.com" -> "alex.smith@example.com").
///
/// Guarded strictly so normal prose ("meet at noon", "look at example.com",
/// "check billing.ts at github.com", "v2.1 at example.com") stays untouched.
pub(super) fn normalize_mixed_dot_emails(text: &str) -> String {
    if !text.contains('.') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for caps in MIXED_DOT_EMAIL.captures_iter(text) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        let left_ok = text[..full.start()]
            .chars()
            .next_back()
            .is_none_or(|ch| ch.is_whitespace() || OPEN_QUOTES_BRACKETS.contains(&ch));
        let right_ok = text[full.end()..]
            .chars()
            .next()
            .is_none_or(|ch| ch.is_whitespace() || CLOSE_PUNCT.contains(&ch));
        if !left_ok || !right_ok {
            continue;
        }
        let local_lower = caps[1].to_lowercase();
        let segments: Vec<&str> = local_lower.split('.').collect();
        if !segments.iter().any(|seg| seg.len() >= 2) {
            continue;
        }
        if segments
            .last()
            .is_some_and(|suffix| LOCAL_BLOCKED_SUFFIXES.contains(suffix))
        {
            continue;
        }
        let domain_lower = SPOKEN_DOT.replace_all(&caps[2], ".").to_lowercase();
        let Some((_, tld)) = domain_lower.rsplit_once('.') else {
            continue;
        };
        if !EMAIL_TLDS.contains(&tld) {
            continue;
        }
        out.push_str(&text[last..full.start()]);
        out.push_str(&local_lower);
        out.push('@');
        out.push_str(&domain_lower);
        last = full.end();
    }
    if last == 0 {
        return text.to_owned();
    }
    out.push_str(&text[last..]);
    out
}

/// Aligns "first.<near_last>@domain" email handles to an explicit "First Last"
/// name spoken elsewhere in the same utterance when "near_last" is within one
/// edit of "Last" and unambiguous.
pub(super) fn align_email_handles(text: &str) -> String {
    if !text.contains('@') {
        return text.to_owned();
    }
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut spoken_names: Vec<(String, String)> = Vec::new();
    for pair in tokens.windows(2) {
        let first_raw = pair[0].trim_start_matches(OPEN_QUOTES_BRACKETS);
        if !is_title_name(first_raw, 3) {
            continue;
        }
        let second_trimmed = pair[1].trim_end_matches(CLOSE_PUNCT);
        let second_raw = second_trimmed
            .strip_suffix("'s")
            .or_else(|| second_trimmed.strip_suffix("\u{2019}s"))
            .unwrap_or(second_trimmed);
        if !is_title_name(second_raw, 4) {
            continue;
        }
        let entry = (first_raw.to_lowercase(), second_raw.to_lowercase());
        if !spoken_names.contains(&entry) {
            spoken_names.push(entry);
        }
    }
    if spoken_names.is_empty() {
        return text.to_owned();
    }
    EMAIL_HANDLE
        .replace_all(text, |caps: &regex::Captures<'_>| {
            let raw_first = &caps[1];
            let raw_last = &caps[2];
            let domain = &caps[3];
            let first_lower = raw_first.to_lowercase();
            let last_lower = raw_last.to_lowercase();
            if spoken_names
                .iter()
                .any(|(f, l)| f == &first_lower && l == &last_lower)
            {
                return caps[0].to_owned();
            }
            let mut candidate: Option<&str> = None;
            for (f, l) in &spoken_names {
                if f == &first_lower && edit_distance(&last_lower, l) == 1 {
                    if candidate.is_some_and(|prev| prev != l.as_str()) {
                        return caps[0].to_owned();
                    }
                    candidate = Some(l.as_str());
                }
            }
            match candidate {
                Some(target_last) => {
                    let aligned_last = match_case(raw_last, target_last);
                    format!("{raw_first}.{aligned_last}@{domain}")
                }
                None => caps[0].to_owned(),
            }
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::super::decode::{Action, Decode, Span, Tag};
    use super::super::itn::Kind;
    use super::super::render::render_v22;
    use super::*;

    fn rendered(words: &str, actions: &[Action], spans: &[Span]) -> String {
        let words: Vec<&str> = words.split_whitespace().collect();
        let tags: Vec<Tag> = actions
            .iter()
            .zip(spans)
            .map(|(&action, &span)| Tag {
                action,
                span,
                ..Tag::KEEP
            })
            .collect();
        render_v22(&words, &tags, &Decode::default())
    }

    #[test]
    fn meridiem_is_preserved_across_time_self_correction_and_never_invented() {
        use Action::{DeleteCorrection as C, DeleteFiller as F, Keep as K};
        let o = Span::Outside;

        assert_eq!(
            rendered("10 a.m., sorry, 10:30", &[C, C, C, K], &[o; 4]),
            "10:30 a.m."
        );
        assert_eq!(
            rendered("10 a.m. Sorry, 10.30.", &[C, C, C, K], &[o; 4]),
            "10:30 a.m."
        );
        assert_eq!(
            rendered(
                "Let's meet at 2 p.m., um, no wait, 2:15?",
                &[K, K, K, C, C, F, C, C, K],
                &[o; 9]
            ),
            "Let's meet at 2:15 p.m.?"
        );
        assert_eq!(
            rendered("Call at 10am, sorry, 10:45.", &[K, K, C, C, K], &[o; 5]),
            "Call at 10:45 am."
        );
        assert_eq!(
            rendered(
                "at ten a.m., sorry, ten thirty.",
                &[K, C, C, C, K, K],
                [
                    o,
                    o,
                    o,
                    o,
                    Span::Begin(Kind::Number),
                    Span::Inside(Kind::Number)
                ]
                .as_slice()
            ),
            "at 10:30 a.m."
        );
        // Earlier bare times in the same sentence stay untouched; only the repair gets it.
        assert_eq!(
            rendered(
                "We met at 10:30, and tomorrow let's do 10 a.m., sorry, 10:30.",
                &[K, K, K, K, K, K, K, K, C, C, C, K],
                &[o; 12]
            ),
            "We met at 10:30, and tomorrow let's do 10:30 a.m."
        );
        // Never invent a meridiem when none was spoken.
        assert_eq!(
            rendered(
                "Let's meet at 10:00, sorry, 10:30.",
                &[K, K, K, C, C, K],
                &[o; 6]
            ),
            "Let's meet at 10:30."
        );
        // Never treat the verb "am" in "I am" as a clock meridiem.
        assert_eq!(
            rendered("I am, sorry, 10:30 works.", &[C, C, C, K, K], &[o; 5]),
            "10:30 works."
        );
        // Never duplicate a meridiem already spoken on the repair.
        assert_eq!(
            rendered(
                "Meet at 10 a.m., sorry, 11:30 a.m.",
                &[K, K, C, C, C, K, K],
                &[o; 7]
            ),
            "Meet at 11:30 a.m."
        );
    }

    #[test]
    fn active_compound_vocabulary_joins_matching_spans_safely() {
        let vocab = CompoundVocabulary::new([
            "CloudSync",
            "GraphEngine",
            "stream-kit",
            "query-core",
            "INLINE",
            "set-up",
        ]);
        assert_eq!(
            vocab.join("Switch the Cloud sync worker to stream kit."),
            "Switch the CloudSync worker to stream-kit."
        );
        assert_eq!(
            vocab.join("Update Graph Engine's cache and (query core), please."),
            "Update GraphEngine's cache and (query-core), please."
        );
        assert_eq!(
            vocab.join("Cloud. Sync starts now."),
            "Cloud. Sync starts now."
        );
        assert_eq!(
            vocab.join("Keep it in line and set up the test."),
            "Keep it in line and set up the test."
        );

        let ordered = CompoundVocabulary::new(["StreamKit", "stream-kit"]);
        assert_eq!(ordered.join("Use stream kit here."), "Use StreamKit here.");
    }

    #[test]
    fn screen_vocabulary_never_hyphenates_an_ordinary_prose_pair() {
        let vocab = CompoundVocabulary::with_screen(
            ["CloudSync"],
            ["dark-mode", "login-flow", "react-query"],
        );
        // A screen-scraped name still joins its spoken pair.
        assert_eq!(
            vocab.join("Switch to Cloud sync now."),
            "Switch to CloudSync now."
        );
        // Its lowercase kebab slugs annotate the window, not the speaker, so
        // ordinary prose pairs stay two words.
        assert_eq!(
            vocab.join("Turn on dark mode, then fix the login flow."),
            "Turn on dark mode, then fix the login flow."
        );
        assert_eq!(
            vocab.join("Warm the react query cache."),
            "Warm the react query cache."
        );
        // Saved vocabulary still joins its own hyphenated term.
        let saved = CompoundVocabulary::new(["react-query"]);
        assert_eq!(
            saved.join("Warm the react query cache."),
            "Warm the react-query cache."
        );
    }

    #[test]
    fn intra_utterance_name_aligns_one_edit_email_surname() {
        assert_eq!(
            align_email_handles(
                "Hi Elena Morales, I sent the summary to elena.morals@example.com today."
            ),
            "Hi Elena Morales, I sent the summary to elena.morales@example.com today."
        );
        assert_eq!(
            align_email_handles(
                "Ask Jonah Lindqvist at jonah.lindquist@acme.org for the staging credentials."
            ),
            "Ask Jonah Lindqvist at jonah.lindqvist@acme.org for the staging credentials."
        );
        assert_eq!(
            align_email_handles(
                "Hi Clara Lindholm,\n\nPlease copy clara.lindhom@company.io on the thread."
            ),
            "Hi Clara Lindholm,\n\nPlease copy clara.lindholm@company.io on the thread."
        );
        let unchanged = [
            "Email Elena Morales at elena.m@example.com.",
            "Email elena.morals@example.com directly.",
            "Email Marco Morales at elena.morals@example.com.",
            "CC Elena Morales and Elena Morals at elena.morals@example.com.",
        ];
        for line in unchanged {
            assert_eq!(align_email_handles(line), line);
        }
    }

    #[test]
    fn mixed_dot_spoken_emails_normalize_to_lowercase_without_touching_prose() {
        assert_eq!(
            normalize_mixed_dot_emails("Alex.smith at example.com"),
            "alex.smith@example.com"
        );
        assert_eq!(
            normalize_mixed_dot_emails("Send it to First.Last at Gmail.com."),
            "Send it to first.last@gmail.com."
        );
        assert_eq!(
            normalize_mixed_dot_emails("Copy (alex.j.smith at mail.company.co.uk), please."),
            "Copy (alex.j.smith@mail.company.co.uk), please."
        );
        assert_eq!(
            normalize_mixed_dot_emails("Reach J.Doe at acme.org or alex.m at northwind.io."),
            "Reach j.doe@acme.org or alex.m@northwind.io."
        );
        assert_eq!(
            normalize_mixed_dot_emails(
                "Email first.last at example dot com and first.last at example dot co dot uk."
            ),
            "Email first.last@example.com and first.last@example.co.uk."
        );

        let unchanged = [
            "Let's meet at noon.",
            "Look at file.rs",
            "Look at example.com",
            "Check billing.ts at github.com",
            "Read README.md at example.org",
            "Compare example.com at acme.io",
            "Upgrade v2.1 at example.com",
            "Meet at 10 a.m. at example.com",
            "Check https://alex.smith at example.com",
            "Email alex.smith at example.com/docs",
            "Alex.smith\nat example.com",
            "Alex.smith. At example.com",
            "Alex.smith at file.rs",
        ];
        for line in unchanged {
            assert_eq!(normalize_mixed_dot_emails(line), line, "{line}");
        }
    }

    #[test]
    fn corroborated_short_compounds_join_without_collapsing_prose_pairs() {
        let vocab = CompoundVocabulary::new(["NaN", "gRPC", "GPT4", "iOS", "InAn", "OnA"]);
        assert_eq!(
            vocab.join("Handle n a n in g rpc on i os with gpt 4."),
            "Handle NaN in gRPC on iOS with GPT4."
        );
        assert_eq!(
            vocab.join("Wait in an hour and put it on a shelf, as a test."),
            "Wait in an hour and put it on a shelf, as a test."
        );
    }
}
