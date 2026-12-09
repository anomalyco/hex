//! Labs › Words on screen: the uncommon names and terms visible in the
//! focused window, as temporary vocabulary for one dictation.
//!
//! The macOS reader that collects the window's text lives in
//! [`crate::accessibility`]; [`extract`] is pure so every host's tests can
//! check it, and [`ScreenVocabulary`] is the bounded one-read state machine
//! `recognition::context_watch` starts. Nothing here saves a term or logs its
//! text.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
#[cfg(target_os = "macos")]
use std::thread;
use std::time::{Duration, Instant};

/// Most terms one capture adds.
pub const MAX_TERMS: usize = 24;
/// Shortest non-acronym token and the longest token, in characters.
const MIN_CHARS: usize = 3;
const MAX_CHARS: usize = 32;
/// Shortest and longest all-caps acronym kept: AI, UI, API, GPT, NVIDIA.
const MIN_ACRONYM_CHARS: usize = 2;
const MAX_ACRONYM_CHARS: usize = 6;
/// Common window words and log levels that are capitalized only because they
/// are labels.
const STOPLIST: [&str; 25] = [
    "Recent", "Sidebar", "Settings", "Search", "Home", "File", "Edit", "View", "Window", "Help",
    "New", "Open", "Save", "Close", "Share", "More", "Today", "INFO", "DEBUG", "ERROR", "WARN",
    "TODO", "FIXME", "NOTE", "TRACE",
];
/// Unit suffixes that make a digit token a measurement, not a name: 100ms,
/// 1080p, 30x.
const UNIT_SUFFIXES: [&str; 32] = [
    "fps", "khz", "mhz", "ghz", "px", "kb", "mb", "gb", "tb", "ms", "hz", "db", "kw", "cm", "mm",
    "km", "kg", "mg", "ml", "ns", "us", "ps", "s", "x", "p", "m", "g", "h", "w", "v", "k", "b",
];

/// Terms in `text` that look like names or technical terms, most frequent
/// first and then by tier and first appearance, each once, and never one in
/// `known` (case-insensitive).
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn extract(text: &str, known: &[String]) -> Vec<String> {
    use crate::dictation::short_terms::{is_known_short_tech_term, is_short_english_stopword};
    let known: HashSet<String> = known.iter().map(|term| term.to_lowercase()).collect();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut slots: HashMap<String, usize> = HashMap::new();
    for (index, token) in tokens(text).into_iter().enumerate() {
        let char_count = token.text.chars().count();
        let minimum = if acronym(token.text) {
            MIN_ACRONYM_CHARS
        } else {
            MIN_CHARS
        };
        if !(minimum..=MAX_CHARS).contains(&char_count)
            || is_stopword(token.text)
            || (char_count <= 4 && is_short_english_stopword(token.text))
        {
            continue;
        }
        let tier = if looks_like_a_term(&token) {
            0
        } else if is_known_short_tech_term(token.text) {
            1
        } else {
            continue;
        };
        let key = token.text.to_lowercase();
        if known.contains(&key) {
            continue;
        }
        match slots.get(&key) {
            Some(&slot) => {
                candidates[slot].count += 1;
                candidates[slot].tier = candidates[slot].tier.min(tier);
            }
            None => {
                slots.insert(key, candidates.len());
                candidates.push(Candidate {
                    term: token.text.into(),
                    count: 1,
                    tier,
                    first: index,
                });
            }
        }
    }
    candidates.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then(left.tier.cmp(&right.tier))
            .then(left.first.cmp(&right.first))
    });
    candidates
        .into_iter()
        .take(MAX_TERMS)
        .map(|candidate| candidate.term)
        .collect()
}

/// The accessible document/filename and text of the focused window of the
/// application in front, when Labs › Words on screen is on. Never Hex's own
/// window. Only the number of terms and the read time are logged.
#[cfg(target_os = "macos")]
pub(crate) fn from_focused_window() -> Option<Vec<String>> {
    let started = std::time::Instant::now();
    let entries = crate::dictation::vocabulary::entries();
    let terms = crate::dictation::context::frontmost_pid()
        .map(|pid| {
            let documents = crate::accessibility::focused_document_names(pid);
            let text = crate::accessibility::focused_window_text(pid).unwrap_or_default();
            extract_with_documents(&documents, &text, &entries)
        })
        .unwrap_or_default();
    tracing::debug!(
        terms = terms.len(),
        read_ms = started.elapsed().as_millis(),
        "screen vocabulary read"
    );
    (!terms.is_empty()).then_some(terms)
}

/// Strips schemes, queries, and directory paths from an `AXDocument` or
/// `AXFilename` attribute so only the final file basename remains.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn document_basename(raw: &str) -> Option<String> {
    let without_tail = raw.split(['?', '#']).next().unwrap_or(raw).trim();
    if without_tail.is_empty() {
        return None;
    }
    let path_part = if without_tail
        .get(..7)
        .is_some_and(|pre| pre.eq_ignore_ascii_case("file://"))
    {
        let rest = &without_tail[7..];
        rest.find('/').map_or(rest, |slash| &rest[slash..])
    } else {
        without_tail
    };
    let segment = path_part
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()?
        .trim();
    let decoded = percent_decode(segment)?;
    let cleaned = decoded.trim();
    if cleaned.is_empty()
        || matches!(cleaned, "." | "..")
        || cleaned.chars().count() > 128
        || !cleaned.chars().any(char::is_alphabetic)
    {
        return None;
    }
    Some(cleaned.to_owned())
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn percent_decode(input: &str) -> Option<String> {
    if !input.contains('%') {
        return Some(input.to_owned());
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex_str, 16)
        {
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Extracts screen terms for a capture from sanitized active document names
/// and window text, promoting active document terms first and keeping
/// `MAX_TERMS` priority slots even when saved vocabulary overflows.
#[cfg(test)]
pub(crate) fn extract_for_entries(
    text: &str,
    entries: &[crate::dictation::vocabulary::VocabularyEntry],
) -> Vec<String> {
    extract_with_documents(&[], text, entries)
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn extract_with_documents(
    documents: &[String],
    text: &str,
    entries: &[crate::dictation::vocabulary::VocabularyEntry],
) -> Vec<String> {
    use crate::dictation::short_terms::{is_known_short_tech_term, is_short_english_stopword};
    let mut known = Vec::new();
    let mut short_saved: HashMap<String, String> = HashMap::new();
    for entry in entries {
        let letters = entry.term.chars().filter(|ch| ch.is_alphabetic()).count();
        if (3..=4).contains(&letters) && entry.sounds_like.is_empty() {
            if !is_short_english_stopword(&entry.term) {
                short_saved
                    .entry(entry.term.to_lowercase())
                    .or_insert_with(|| entry.term.clone());
            }
        } else {
            known.push(entry.term.clone());
        }
    }

    let known_lower: HashSet<String> = known.iter().map(|term| term.to_lowercase()).collect();
    let mut out = Vec::with_capacity(MAX_TERMS);
    let push_unique = |out: &mut Vec<String>, candidate: &str| {
        if out.len() < MAX_TERMS
            && !known_lower.contains(&candidate.to_lowercase())
            && !out.iter().any(|kept| kept.eq_ignore_ascii_case(candidate))
        {
            out.push(candidate.to_owned());
        }
    };

    for doc in documents {
        for term in document_terms(doc) {
            push_unique(&mut out, &term);
        }
    }
    for term in extract(text, &known) {
        push_unique(&mut out, &term);
    }

    if !short_saved.is_empty() {
        let doc_joined = documents.join(" ");
        for token in tokens(&doc_joined).into_iter().chain(tokens(text)) {
            let key = token.text.to_lowercase();
            if let Some(canonical) = short_saved.remove(&key) {
                if let Some(slot) = out
                    .iter_mut()
                    .find(|existing| existing.eq_ignore_ascii_case(&canonical))
                {
                    *slot = canonical;
                } else if out.len() < MAX_TERMS {
                    out.push(canonical);
                } else if let Some(last) = out.last_mut() {
                    *last = canonical;
                }
            }
            if is_known_short_tech_term(token.text) && short_saved.is_empty() {
                break;
            }
        }
    }
    out
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn document_terms(basename: &str) -> Vec<String> {
    use crate::dictation::short_terms::{is_known_short_tech_term, is_short_english_stopword};
    const DOC_STOPLIST: &[&str] = &["untitled", "document", "index", "readme"];
    let mut found = Vec::new();
    let parts: Vec<&str> = basename
        .split('.')
        .filter(|part| !part.is_empty())
        .collect();
    if let Some(&stem) = parts.first() {
        let char_count = stem.chars().count();
        let blocked_doc = DOC_STOPLIST
            .iter()
            .any(|word| stem.eq_ignore_ascii_case(word));
        let token = Token {
            text: stem,
            sentence_start: false,
        };
        if (MIN_CHARS..=MAX_CHARS).contains(&char_count)
            && !blocked_doc
            && !is_stopword(stem)
            && !(char_count <= 4 && is_short_english_stopword(stem))
            && (looks_like_a_term(&token) || is_known_short_tech_term(stem))
        {
            found.push(stem.to_owned());
        }
    }
    for &ext in parts.iter().skip(1) {
        if is_known_short_tech_term(ext) && !found.iter().any(|kept| kept.eq_ignore_ascii_case(ext))
        {
            found.push(ext.to_owned());
        }
    }
    found
}

struct Candidate {
    term: String,
    count: usize,
    tier: u8,
    first: usize,
}

/// Longest a new live stream defers opening while this capture's focused-window
/// read is in flight (just above `accessibility::TEXT_DEADLINE`'s 150 ms soft
/// budget). Audio keeps buffering losslessly so the stream feeds from sample 0
/// with the capture's terms instead of opening empty and re-decoding at key-up.
const STREAM_WAIT_CAP: Duration = Duration::from_millis(200);

/// The recording capture's terms, as soon as its read finds them, for work
/// that runs before the capture finishes: live streams and pause chunks are
/// decoded with them (`transcription::engine`). Each read and each cancel
/// starts a new generation, so a read that lands late never reaches the next
/// capture.
static LIVE: Mutex<Live> = Mutex::new(Live {
    generation: 0,
    terms: Vec::new(),
    reading_since: None,
});

struct Live {
    generation: u64,
    terms: Vec<String>,
    reading_since: Option<Instant>,
}

fn live_slot() -> std::sync::MutexGuard<'static, Live> {
    LIVE.lock().unwrap_or_else(|error| error.into_inner())
}

/// Starts a new generation with no terms, and returns it.
fn renew() -> u64 {
    let mut live = live_slot();
    live.generation += 1;
    live.terms.clear();
    live.reading_since = None;
    live.generation
}

#[cfg(any(target_os = "macos", test))]
fn mark_reading(generation: u64, at: Instant) {
    let mut live = live_slot();
    if live.generation == generation {
        live.reading_since = Some(at);
    }
}

#[cfg(any(target_os = "macos", test))]
fn finish_reading(generation: u64) {
    let mut live = live_slot();
    if live.generation == generation {
        live.reading_since = None;
    }
}

/// Sets the terms for `generation`, unless a cancel or a newer read
/// started since.
fn publish(generation: u64, terms: &[String]) {
    let mut live = live_slot();
    if live.generation == generation {
        live.terms = terms.to_vec();
    }
}

/// The recording capture's terms so far: none until its read finishes.
pub(crate) fn live() -> Vec<String> {
    live_slot().terms.clone()
}

/// Whether this capture's window read is still running within
/// [`STREAM_WAIT_CAP`], so opening a live stream should wait for the next
/// audio chunk to include the terms.
pub(crate) fn awaiting_read() -> bool {
    live_slot()
        .reading_since
        .is_some_and(|since| since.elapsed() < STREAM_WAIT_CAP)
}

#[cfg(test)]
pub(crate) fn set_live_for_test(terms: &[&str]) {
    let mut live = live_slot();
    live.generation += 1;
    live.terms = terms.iter().map(|term| (*term).to_string()).collect();
    live.reading_since = None;
}

/// One capture's screen vocabulary read: at most one waiting result and at
/// most one running reader. `recognition::context_watch` starts it as the
/// capture becomes real and takes it when the capture finishes.
#[derive(Default)]
pub(crate) struct ScreenVocabulary {
    read: Option<mpsc::Receiver<Vec<String>>>,
    /// A reader thread that has not finished yet: only one runs at a time.
    running: Arc<AtomicBool>,
}

impl ScreenVocabulary {
    /// Starts this capture's one read, if it has a pending capture, the lab
    /// is on, and the selected model would use the terms. Off, or for a model
    /// that ignores the vocabulary, nothing reads Accessibility at all.
    #[cfg(target_os = "macos")]
    pub(crate) fn start(&mut self, pending: bool) {
        let reading =
            crate::app_settings::screen_vocabulary() && crate::dictation::vocabulary::uses_terms();
        let Some((sender, generation)) = self.begin(pending, reading) else {
            return;
        };
        let running = self.running.clone();
        running.store(true, Ordering::Release);
        mark_reading(generation, Instant::now());
        let spawned = thread::Builder::new()
            .name("screen-vocabulary".into())
            .spawn(move || {
                struct Done {
                    running: Arc<AtomicBool>,
                    generation: u64,
                }
                impl Drop for Done {
                    fn drop(&mut self) {
                        finish_reading(self.generation);
                        self.running.store(false, Ordering::Release);
                    }
                }
                let _done = Done {
                    running,
                    generation,
                };
                if let Some(terms) = from_focused_window() {
                    publish(generation, &terms);
                    let _ = sender.send(terms);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the screen vocabulary reader");
            finish_reading(generation);
            self.running.store(false, Ordering::Release);
            self.read = None;
        }
    }

    /// Claims the one read slot. `pending` is the capture's state and
    /// `reading` the lab and model gate; a read already waiting or a reader
    /// still running keeps this one from starting.
    fn begin(&mut self, pending: bool, reading: bool) -> Option<(mpsc::Sender<Vec<String>>, u64)> {
        if !pending || !reading || self.read.is_some() || self.running.load(Ordering::Acquire) {
            return None;
        }
        let (sender, read) = mpsc::channel();
        self.read = Some(read);
        Some((sender, renew()))
    }

    /// This capture's terms, if the read finished before its run.
    pub(crate) fn take(&mut self) -> Vec<String> {
        self.read
            .take()
            .and_then(|read| read.try_recv().ok())
            .unwrap_or_default()
    }

    /// The capture ended without transcribing, or a new one started: a late
    /// read is discarded instead of reaching another dictation.
    pub(crate) fn cancel(&mut self) {
        self.read = None;
        renew();
    }

    /// A read that answers at once, for the sequence tests.
    #[cfg(test)]
    fn read_now(&mut self, pending: bool, reading: bool, terms: &[&str]) -> bool {
        let Some((sender, generation)) = self.begin(pending, reading) else {
            return false;
        };
        let terms: Vec<String> = terms.iter().map(|term| (*term).to_string()).collect();
        publish(generation, &terms);
        sender.send(terms).expect("the read's receiver is held");
        true
    }

    /// Marks a reader thread running or done, for the single-flight test.
    #[cfg(test)]
    fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::Release);
    }
}

struct Token<'a> {
    text: &'a str,
    /// Whether only whitespace separates it from the start of its line or a
    /// sentence-ending mark, where a capitalized word is usually just the
    /// first word.
    sentence_start: bool,
}

/// The words in `text`, keeping `.`, `-`, and `_` inside a Latin/digit word
/// such as `Node.js`, `gpt-4o`, or `my_variable`, trimming them at its edges,
/// and splitting on transitions between East Asian (CJK) and Latin scripts so
/// technical identifiers inside Chinese UI text are extracted cleanly.
fn tokens(text: &str) -> Vec<Token<'_>> {
    use crate::transcription::cjk_spacing::is_cjk_script;
    let mut tokens = Vec::new();
    let mut begin = None;
    let mut in_cjk = None;
    for (index, character) in text.char_indices() {
        if character.is_alphanumeric() {
            let curr_cjk = is_cjk_script(character);
            if let (Some(start), Some(was_cjk)) = (begin, in_cjk)
                && was_cjk != curr_cjk
            {
                push_token(&mut tokens, text, start, index);
                begin = Some(index);
            } else {
                begin.get_or_insert(index);
            }
            in_cjk = Some(curr_cjk);
            continue;
        }
        if matches!(character, '.' | '-' | '_') {
            if in_cjk == Some(true) {
                if let Some(start) = begin.take() {
                    push_token(&mut tokens, text, start, index);
                }
                in_cjk = None;
            } else {
                begin.get_or_insert(index);
            }
            continue;
        }
        if let Some(start) = begin.take() {
            push_token(&mut tokens, text, start, index);
        }
        in_cjk = None;
    }
    if let Some(start) = begin {
        push_token(&mut tokens, text, start, text.len());
    }
    tokens
}

fn push_token<'a>(tokens: &mut Vec<Token<'a>>, text: &'a str, start: usize, end: usize) {
    let raw = &text[start..end];
    let trimmed = raw.trim_matches(|character: char| matches!(character, '.' | '-' | '_'));
    if trimmed.is_empty() {
        return;
    }
    let start = start + (trimmed.as_ptr() as usize - raw.as_ptr() as usize);
    tokens.push(Token {
        text: trimmed,
        sentence_start: at_a_sentence_start(text, start),
    });
}

fn at_a_sentence_start(text: &str, start: usize) -> bool {
    for character in text[..start].chars().rev() {
        if matches!(character, '\n' | '\r') {
            return true;
        }
        if character.is_whitespace() {
            continue;
        }
        return matches!(character, '.' | '!' | '?' | '。' | '！' | '？');
    }
    true
}

/// Whether a word is an all-caps acronym: AI, UI, API, GPT, NVIDIA.
fn acronym(text: &str) -> bool {
    let mut letters = 0;
    for character in text.chars() {
        if !character.is_alphabetic() || !character.is_uppercase() {
            return false;
        }
        letters += 1;
    }
    (MIN_ACRONYM_CHARS..=MAX_ACRONYM_CHARS).contains(&letters)
}

/// Whether a token is a common window label rather than a name.
fn is_stopword(text: &str) -> bool {
    STOPLIST.iter().any(|word| text.eq_ignore_ascii_case(word))
}

/// Whether a word is more than an ordinary lowercase word or a capitalized
/// one at the start of a sentence: an acronym, a mixed-case name, a letter
/// with digits, or a capitalized word away from a sentence's start.
fn looks_like_a_term(token: &Token<'_>) -> bool {
    let characters: Vec<char> = token.text.chars().collect();
    let letters = characters
        .iter()
        .filter(|character| character.is_alphabetic())
        .count();
    if letters == 0 {
        return false;
    }
    // gpt4o, Qwen3, gpt-4o, ES2015. Hashes, ordinals, times, units, and random
    // tokens are not names.
    if characters
        .iter()
        .any(|character| character.is_ascii_digit())
    {
        return plausible_digits(&characters);
    }
    if acronym(token.text) {
        return true;
    }
    let uppercase = characters
        .iter()
        .filter(|character| character.is_uppercase())
        .count();
    // WARNING, DEPRECATED, CHANGELOG: all caps, but not an allowed acronym.
    if uppercase == letters {
        return false;
    }
    // PostgreSQL, OpenCode, iPhone.
    if characters
        .iter()
        .skip(1)
        .any(|character| character.is_uppercase())
    {
        return true;
    }
    // react-query, date-fns, tree-sitter, cargo-nextest.
    if is_technical_kebab(token.text) {
        return true;
    }
    // Qdrant, away from the start of a sentence.
    characters[0].is_uppercase() && !token.sentence_start
}

const KEBAB_PREFIX_STOPLIST: &[&str] = &[
    "re", "pre", "post", "non", "sub", "co", "de", "un", "anti", "auto", "bi", "inter", "intra",
    "macro", "micro", "mid", "mini", "multi", "over", "under", "out", "self", "cross", "semi",
    "super", "ultra", "hyper", "meta", "pseudo", "quasi", "vice", "ex", "pro", "all", "well",
    "ill", "high", "low", "long", "short", "full", "part", "real", "end", "one", "two", "three",
    "four", "five", "six", "seven", "eight", "nine", "ten", "twenty", "thirty", "forty", "fifty",
    "sixty", "seventy", "eighty", "ninety", "first", "second", "third", "next", "last", "old",
    "new", "good", "bad", "hard", "soft", "fast", "slow", "open", "closed", "free", "read",
    "write", "opt", "log", "sign", "check", "set", "follow", "stand", "start", "break", "roll",
    "drop", "pick", "pop", "pull", "push", "put", "cut", "run", "hand", "hands", "side", "step",
    "day", "year", "time", "user", "client", "server", "fine", "top", "bottom", "left", "right",
    "front", "back", "in", "on", "up", "off", "by", "to", "for", "of", "at", "no", "so", "as",
];

const KEBAB_SUFFIX_STOPLIST: &[&str] = &[
    "in", "out", "up", "down", "on", "off", "by", "to", "for", "of", "at", "into", "onto", "over",
    "under", "away", "back", "through", "around", "along", "apart", "aside", "ahead", "only",
    "free", "safe", "wise", "like", "wide", "based", "driven", "oriented", "aware", "friendly",
    "ready", "specific", "related", "bound", "first", "last", "most", "less", "more", "known",
    "made", "built", "born", "grown", "held", "kept", "left", "sent", "seen", "done", "gone",
    "run", "set", "cut", "put", "led", "fed", "paid", "said", "read", "time", "term", "scale",
    "level", "grade", "style", "type", "kind", "side", "hand", "way", "day", "days", "week",
    "weeks", "month", "months", "year", "years", "hour", "hours", "minute", "minutes", "second",
    "seconds", "old", "new", "offs", "ups", "ins", "outs", "ons",
];

const KEBAB_NUMBER_WORDS: &[&str] = &[
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
    "thirty",
    "forty",
    "fifty",
    "sixty",
    "seventy",
    "eighty",
    "ninety",
    "hundred",
    "thousand",
    "half",
    "quarter",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
];

/// Whether text is a lowercase kebab-case technical identifier (react-query,
/// date-fns, cargo-nextest, tree-sitter) rather than an ordinary English
/// hyphenated modifier (well-known, up-to-date, real-time, set-up).
pub(crate) fn is_technical_kebab(text: &str) -> bool {
    if !(5..=MAX_CHARS).contains(&text.len()) || !text.contains('-') {
        return false;
    }
    let parts: Vec<&str> = text.split('-').collect();
    if !(2..=3).contains(&parts.len()) {
        return false;
    }
    if !parts
        .iter()
        .all(|part| part.len() >= 2 && part.bytes().all(|b| b.is_ascii_lowercase()))
    {
        return false;
    }
    if !parts.iter().any(|part| part.len() >= 3) {
        return false;
    }
    if parts.iter().any(|part| KEBAB_NUMBER_WORDS.contains(part)) {
        return false;
    }
    if KEBAB_PREFIX_STOPLIST.contains(&parts[0])
        || KEBAB_SUFFIX_STOPLIST.contains(parts.last().expect("2..=3 parts"))
    {
        return false;
    }
    if parts.len() == 3
        && matches!(
            parts[1],
            "to" | "by"
                | "of"
                | "in"
                | "on"
                | "or"
                | "and"
                | "for"
                | "the"
                | "a"
                | "an"
                | "as"
                | "at"
        )
    {
        return false;
    }
    true
}

/// Whether a token's digits look like part of a name rather than a hash,
/// ordinal, clock time, measurement, or random id.
fn plausible_digits(characters: &[char]) -> bool {
    let length = characters.len();
    let digits = characters
        .iter()
        .filter(|character| character.is_ascii_digit())
        .count();
    let letters = characters
        .iter()
        .filter(|character| character.is_alphabetic())
        .count();
    if digits == 0 || letters == 0 {
        return false;
    }
    // A hexadecimal id or git short SHA: 353ad51d, cafe2, deadbeef2.
    if characters
        .iter()
        .all(|character| character.is_ascii_hexdigit())
    {
        return false;
    }
    let lower: String = characters.iter().flat_map(|c| c.to_lowercase()).collect();
    // 2nd, 10am, 5pm, 10.30am, 100ms, 1080p, 30x.
    if ordinal(&lower) || time_of_day(&lower) || unit(&lower) {
        return false;
    }
    // More than about two-thirds digits: 1080p, 1000000.
    if digits * 3 > length * 2 {
        return false;
    }
    let uppercase = characters.iter().any(|character| character.is_uppercase());
    // All lowercase (or caseless) with at least half digits: v10, x9y9z9,
    // abc123.
    if !uppercase && digits * 2 >= length {
        return false;
    }
    // A long random token mixing case and digits: aB3xY9zQ7wE1rT5.
    if length > 12 && uppercase && characters.iter().any(|character| character.is_lowercase()) {
        return false;
    }
    true
}

/// Whether `lower` is an ordinal such as 2nd or 10th.
fn ordinal(lower: &str) -> bool {
    ["st", "nd", "rd", "th"].iter().any(|suffix| {
        lower.strip_suffix(suffix).is_some_and(|prefix| {
            !prefix.is_empty() && prefix.chars().all(|character| character.is_ascii_digit())
        })
    })
}

/// Whether `lower` is a clock time such as 10am, 5pm, or 10.30am.
fn time_of_day(lower: &str) -> bool {
    ["am", "pm"].iter().any(|suffix| {
        lower.strip_suffix(suffix).is_some_and(|prefix| {
            !prefix.is_empty()
                && prefix
                    .chars()
                    .all(|character| character.is_ascii_digit() || matches!(character, '.' | ':'))
                && prefix.chars().any(|character| character.is_ascii_digit())
        })
    })
}

/// Whether `lower` is a measurement such as 100ms, 1080p, or 30x.
fn unit(lower: &str) -> bool {
    UNIT_SUFFIXES.iter().any(|suffix| {
        lower.strip_suffix(suffix).is_some_and(|prefix| {
            !prefix.is_empty()
                && prefix
                    .chars()
                    .all(|character| character.is_ascii_digit() || matches!(character, '.' | '-'))
                && prefix.chars().any(|character| character.is_ascii_digit())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(text: &str) -> Vec<String> {
        extract(text, &[])
    }

    #[test]
    fn qdrant_mid_sentence_is_kept_and_ordinary_words_are_not() {
        assert_eq!(
            terms("We store vectors in Qdrant, not a quadrant. It is fast."),
            ["Qdrant"]
        );
    }

    #[test]
    fn a_capitalized_word_only_at_a_sentence_start_is_dropped() {
        assert!(terms("Qdrant is a vector database. The database stores vectors.").is_empty());
        assert!(
            terms("Loading\nQdrant").is_empty(),
            "a line break starts one"
        );
    }

    #[test]
    fn mixed_case_acronyms_and_digits_are_kept() {
        assert_eq!(
            terms("PostgreSQL and OpenCode ship gpt4o through the API for iPhone."),
            ["PostgreSQL", "OpenCode", "gpt4o", "API", "iPhone"]
        );
    }

    #[test]
    fn two_letter_acronyms_are_kept() {
        assert_eq!(terms("Use AI in the UI with the API."), ["AI", "UI", "API"]);
    }

    #[test]
    fn common_window_labels_are_not_terms() {
        assert!(
            terms(
                "Open the Settings window and search Recent files. File Edit View Help. New Save Close Share More Today Home Sidebar."
            )
            .is_empty()
        );
    }

    #[test]
    fn log_levels_and_markers_are_not_terms() {
        assert!(terms("Use INFO, DEBUG, ERROR, WARN, TODO, FIXME, NOTE, TRACE.").is_empty());
    }

    #[test]
    fn long_all_caps_words_are_not_terms() {
        assert!(terms("Use WARNING here. Then DEPRECATED and CHANGELOG follow.").is_empty());
        assert_eq!(
            terms("Use NVIDIA with PostgreSQL."),
            ["NVIDIA", "PostgreSQL"]
        );
    }

    #[test]
    fn hashes_ordinals_times_units_and_random_tokens_are_not_terms() {
        for token in [
            "353ad51d",
            "cafe2",
            "deadbeef2",
            "2nd",
            "10am",
            "5pm",
            "100ms",
            "3x",
            "1080p",
            "v2",
            "v10",
            "abc123",
            "aB3xY9zQ7wE1rT5",
            "123456",
        ] {
            assert!(terms(&format!("Use {token} here.")).is_empty(), "{token}");
        }
        for token in ["gpt4o", "Qwen3", "ES2015", "GPT4"] {
            assert_eq!(terms(&format!("Use {token} here.")), [token], "{token}");
        }
    }

    #[test]
    fn the_most_frequent_term_comes_first_then_the_earliest() {
        assert_eq!(
            terms("Use Qdrant here. Then OpenCode calls Qdrant again."),
            ["Qdrant", "OpenCode"]
        );
    }

    #[test]
    fn extracts_english_identifiers_and_acronyms_embedded_in_chinese_text() {
        assert_eq!(
            terms("在Cargo.toml和Node.js里修复OpenCode的PR，调用gpt-4o和tree-sitter以及Claude"),
            [
                "Cargo.toml",
                "Node.js",
                "OpenCode",
                "PR",
                "gpt-4o",
                "tree-sitter",
                "Claude",
            ]
        );
    }

    #[test]
    fn internal_punctuation_stays_in_the_term() {
        assert_eq!(
            terms("We run Node.js and call gpt-4o, not my_variable."),
            ["Node.js", "gpt-4o"]
        );
        assert_eq!(terms("Use Node.js."), ["Node.js"]);
    }

    #[test]
    fn technical_kebab_case_is_kept_and_english_hyphenation_is_dropped() {
        assert_eq!(
            terms(
                "Install react-query, date-fns, and tree-sitter for the well-known, up-to-date real-time set-up."
            ),
            ["react-query", "date-fns", "tree-sitter"]
        );
        for prose in [
            "end-to-end",
            "long-term",
            "high-level",
            "read-only",
            "follow-up",
            "twenty-five",
            "self-hosted",
            "non-blocking",
            "client-side",
            "type-safe",
        ] {
            assert!(terms(&format!("Use {prose} here.")).is_empty(), "{prose}");
        }
    }

    #[test]
    fn short_saved_terms_visible_on_screen_are_corroborated() {
        use crate::dictation::vocabulary::VocabularyEntry;
        let saved = vec![
            VocabularyEntry {
                term: "git".into(),
                sounds_like: Vec::new(),
            },
            VocabularyEntry {
                term: "Jest".into(),
                sounds_like: Vec::new(),
            },
            VocabularyEntry {
                term: "OpenCode".into(),
                sounds_like: Vec::new(),
            },
        ];
        assert_eq!(
            extract_for_entries("Run git status and OpenCode before the Jest suite.", &saved),
            ["Jest", "git"]
        );
        assert!(extract_for_entries("Everything is clean today.", &saved).is_empty());
    }

    #[test]
    fn document_basenames_strip_paths_and_promote_active_file_terms() {
        assert_eq!(
            document_basename("file:///workspace/project/src/QwenDecoder.tsx?line=12#top")
                .as_deref(),
            Some("QwenDecoder.tsx")
        );
        assert_eq!(
            document_basename("/workspace/project/src/My%20Component.wgsl").as_deref(),
            Some("My Component.wgsl")
        );
        assert_eq!(document_basename("   "), None);
        assert_eq!(document_basename("12345"), None);

        let docs = vec!["QdrantStore.tsx".to_owned(), "Untitled.txt".to_owned()];
        assert_eq!(
            extract_with_documents(&docs, " Run the sql migration with ssh. ", &[]),
            ["QdrantStore", "tsx", "sql", "ssh"]
        );
    }

    #[test]
    fn short_english_stopwords_on_screen_never_extract_even_when_capitalized() {
        assert!(
            terms(
                "Press Key or View Log in the Top Bar, then Run Set and Add New Job to the Map Box."
            )
            .is_empty()
        );
        assert_eq!(
            terms("Check NaN handling in tsx, sql, ssh, jwt, mcp, cli, sdk, orm, dom, and ast."),
            [
                "NaN", "tsx", "sql", "ssh", "jwt", "mcp", "cli", "sdk", "orm", "dom", "ast"
            ]
        );
    }

    #[test]
    fn saved_terms_beyond_qwens_limit_do_not_consume_screen_slots() {
        use crate::dictation::vocabulary::VocabularyEntry;
        let mut saved: Vec<VocabularyEntry> = (0..140)
            .map(|i| VocabularyEntry {
                term: format!("SavedTerm{i}"),
                sounds_like: Vec::new(),
            })
            .collect();
        saved.push(VocabularyEntry {
            term: "Abattoir".into(),
            sounds_like: vec!["a bat war".into()],
        });
        let extracted = extract_for_entries("Deploy Abattoir and Qdrant now.", &saved);
        assert_eq!(extracted, ["Qdrant"]);
    }

    #[test]
    fn one_term_is_listed_once_in_the_spelling_first_seen() {
        assert_eq!(
            terms("Use Qdrant. Later QDRANT and Qdrant stay."),
            ["Qdrant"]
        );
    }

    #[test]
    fn the_list_stops_at_the_cap() {
        let mut text = String::new();
        for index in 0..MAX_TERMS + 6 {
            text.push_str(&format!("uses Term{index} here. "));
        }
        let terms = terms(&text);
        assert_eq!(terms.len(), MAX_TERMS);
        assert_eq!(terms.first().map(String::as_str), Some("Term0"));
        assert_eq!(terms.last().map(String::as_str), Some("Term23"));
    }

    #[test]
    fn known_terms_are_left_out_in_any_case() {
        let known = vec!["qdrant".into(), "OPENCODE".into()];
        assert_eq!(
            extract("We use Qdrant and OpenCode, plus PostgreSQL.", &known),
            ["PostgreSQL"]
        );
    }

    #[test]
    fn a_long_word_is_not_a_term() {
        let long = format!(
            "We call Supercalifragilisticexpialidocious{} now.",
            "x".repeat(4)
        );
        assert!(terms(&long).is_empty());
    }
}

/// The pending-capture and single-flight half of the reader
/// `recognition::context_watch` starts.
#[cfg(test)]
mod context_watch {
    use super::ScreenVocabulary;

    /// begin -> intend -> cancel -> intend -> finish: a cancelled capture's
    /// read never reaches the next dictation, and an intend with no pending
    /// capture starts nothing.
    #[test]
    fn a_cancelled_capture_leaves_no_stale_screen_terms() {
        let mut screen = ScreenVocabulary::default();
        // begin: a press that is not a real capture yet.
        assert!(!screen.read_now(false, true, &["Stale"]));
        assert!(screen.take().is_empty());
        // intend: the first real capture reads its window.
        assert!(screen.read_now(true, true, &["Qdrant"]));
        // cancel: its read is dropped, and finish sees nothing stale.
        screen.cancel();
        assert!(screen.take().is_empty());
        // intend without a pending capture, such as a loop pass after finish.
        assert!(!screen.read_now(false, true, &["Stale"]));
        assert!(screen.take().is_empty());
        // The next capture's own read is the only one that reaches it.
        assert!(screen.read_now(true, true, &["Rune"]));
        assert_eq!(screen.take(), ["Rune"]);
    }

    /// A long dictation's pause chunks see the terms as soon as the read
    /// lands, and a read cancelled or replaced never reaches the next capture.
    #[test]
    fn the_recording_captures_terms_are_live_until_the_next_capture() {
        let mut screen = ScreenVocabulary::default();
        screen.cancel();
        assert!(super::live().is_empty());
        assert!(screen.read_now(true, true, &["Qdrant"]));
        assert_eq!(super::live(), ["Qdrant"]);
        // Finishing takes the read but keeps the terms for chunks sealed
        // by the release.
        assert_eq!(screen.take(), ["Qdrant"]);
        assert_eq!(super::live(), ["Qdrant"]);
        // The next press cancels them.
        screen.cancel();
        assert!(super::live().is_empty());
        // A reader of an earlier generation publishes nothing.
        let (_, stale) = screen.begin(true, true).expect("a read starts");
        screen.cancel();
        super::publish(stale, &["Stale".to_string()]);
        assert!(super::live().is_empty());
    }

    #[test]
    fn one_screen_read_runs_at_a_time() {
        let mut screen = ScreenVocabulary::default();
        screen.set_running(true);
        assert!(
            !screen.read_now(true, true, &["OpenCode"]),
            "a running reader is not doubled"
        );
        screen.set_running(false);
        assert!(screen.read_now(true, true, &["Qdrant"]));
        assert!(
            !screen.read_now(true, true, &["OpenCode"]),
            "a waiting read is not replaced"
        );
        assert_eq!(screen.take(), ["Qdrant"]);
        assert!(
            !screen.read_now(true, false, &["OpenCode"]),
            "a model that ignores terms reads nothing"
        );
        assert!(screen.take().is_empty());
    }

    #[test]
    fn awaiting_read_tracks_in_flight_generation_and_respects_wait_cap() {
        let mut screen = ScreenVocabulary::default();
        screen.cancel();
        assert!(!super::awaiting_read());

        let (_, first) = screen.begin(true, true).expect("read starts");
        super::mark_reading(first, std::time::Instant::now());
        assert!(super::awaiting_read());

        // Finishing clears the wait only for the matching generation.
        super::finish_reading(first.saturating_sub(1));
        assert!(super::awaiting_read());
        super::finish_reading(first);
        assert!(!super::awaiting_read());

        // Cancel clears an active read wait immediately, and a stale reader
        // cannot re-arm it.
        screen.cancel();
        let (_, second) = screen.begin(true, true).expect("second read starts");
        super::mark_reading(second, std::time::Instant::now());
        assert!(super::awaiting_read());
        screen.cancel();
        assert!(!super::awaiting_read());
        super::mark_reading(second, std::time::Instant::now());
        assert!(!super::awaiting_read());

        // An expired read past STREAM_WAIT_CAP stops holding back live stream.
        let (_, slow) = screen.begin(true, true).expect("slow read starts");
        if let Some(expired) = std::time::Instant::now().checked_sub(super::STREAM_WAIT_CAP) {
            super::mark_reading(slow, expired);
            assert!(!super::awaiting_read());
        }
        screen.cancel();
    }
}
