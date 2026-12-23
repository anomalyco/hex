//! Labs › Tech terms: common developer acronyms and brand spellings come out
//! written the standard way in English, French, and Italian dictations, with
//! no vocabulary and no model involved.
//!
//! Two deterministic passes run over the finished text:
//! - letters spoken one at a time join into a listed term or a saved
//!   vocabulary term: "a p i", "A. P. I.", "a.p.i.", "p r s" become "API",
//!   "API", "API", "PRs". A run made only of the words "a" and "I" never
//!   joins, and the longest listed run wins, so "a p r" is "a PR";
//! - a whole word whose lowercase form is never an English word takes the
//!   listed spelling: "api" -> "API", "apis" -> "APIs", "api's" -> "API's",
//!   "github" -> "GitHub", "NPM" -> "npm", and "CI CD" -> "CI/CD".
//!
//! Each other language is checked on its own (#4396): its words that are
//! also listed terms stay as heard ("ci" in French and Italian, "api" in
//! Italian), its one-letter words never join on their own, and an elided
//! article or preposition ("l'api", "d'url", "qu'ios", "l'a p i") keeps its
//! spelling while the term after it is respelled. A language that has not
//! been checked, and Auto, stay as heard.
//!
//! Terms whose lowercase form is also a word or a command ("ram", "cd", "id",
//! "os") only join from spoken letters. Code, paths, addresses, and words
//! inside backticks stay as they are, and a saved vocabulary spelling of the
//! same letters wins over the list.

use std::collections::HashMap;

/// One built-in term.
struct Term {
    /// How the term is written.
    written: &'static str,
    /// The lowercase word may be recased on its own: it is never an English
    /// word or a shell command.
    recase: bool,
    /// The plural adds a lowercase "s" ("APIs") and that plural is not an
    /// English word either ("ides" is).
    plural: bool,
}

const fn term(written: &'static str, recase: bool, plural: bool) -> Term {
    Term {
        written,
        recase,
        plural,
    }
}

/// The built-in list, sorted by written form.
const TERMS: &[Term] = &[
    term("API", true, true),
    term("AWS", true, false),
    term("CD", false, true),
    term("CI", true, false),
    term("CI/CD", true, false),
    term("CLI", true, true),
    term("CPU", true, true),
    term("CSS", true, false),
    term("DNS", true, false),
    term("ER", false, false),
    term("GIF", true, true),
    term("GPU", true, true),
    term("GitHub", true, false),
    term("GitLab", true, false),
    term("HTML", true, false),
    term("HTTP", true, false),
    term("HTTPS", true, false),
    term("ID", false, true),
    term("IDE", true, false),
    term("IP", true, true),
    term("JSON", true, false),
    term("JWT", true, true),
    term("JavaScript", true, false),
    term("LLM", true, true),
    term("MCP", true, false),
    term("OS", false, false),
    term("PDF", true, true),
    term("PR", true, true),
    term("QA", true, false),
    term("RAM", false, false),
    term("SDK", true, true),
    term("SQL", true, false),
    term("SSH", true, false),
    term("SSL", true, false),
    term("TCP", true, false),
    term("TLS", true, false),
    term("TOML", true, false),
    term("TUI", true, true),
    term("TypeScript", true, false),
    term("UDP", true, false),
    term("UI", true, true),
    term("URL", true, true),
    term("UUID", true, true),
    term("UX", true, false),
    term("VPN", true, true),
    term("YAML", true, false),
    term("iOS", true, false),
    term("iPadOS", true, false),
    term("macOS", true, false),
    term("npm", true, false),
];

/// Two spoken words that make one listed term ("CI CD", "mac OS").
const PAIRS: &[(&str, &str, &str)] = &[
    ("ci", "cd", "CI/CD"),
    ("git", "hub", "GitHub"),
    ("mac", "os", "macOS"),
];

/// Longest letter run that may join.
const MAX_LETTERS: usize = 5;

const OPENERS: &[char] = &['(', '[', '{', '"', '\'', '\u{201c}', '\u{2018}'];
const CLOSERS: &[char] = &[
    ',', '.', '?', '!', ';', ':', ')', ']', '}', '"', '\'', '\u{201d}', '\u{2019}', '\u{2026}',
];

/// What one checked language needs from the pass.
struct Language {
    /// Primary language code.
    code: &'static str,
    /// Lowercase words of the language that are also listed terms: they only
    /// join from spoken letters or a listed pair, never on their own.
    kept: &'static [&'static str],
    /// One-letter words of the language: a run made only of them never joins.
    single: &'static [&'static str],
    /// Lowercase elided words written before an apostrophe ("l'", "qu'").
    elisions: &'static [&'static str],
}

const LANGUAGES: &[Language] = &[
    Language {
        code: "en",
        kept: &[],
        single: &["a", "i"],
        elisions: &[],
    },
    Language {
        code: "fr",
        // "celui-ci", "ceux ci".
        kept: &["ci"],
        single: &["a", "y"],
        elisions: &[
            "c", "d", "j", "jusqu", "l", "lorsqu", "m", "n", "puisqu", "qu", "s", "t",
        ],
    },
    Language {
        code: "it",
        // "ci vediamo"; "le api" are bees.
        kept: &["api", "ci"],
        single: &["a", "e", "i", "o"],
        elisions: &[
            "all", "dall", "d", "dell", "l", "nell", "quell", "sull", "un",
        ],
    },
];

/// The checked language a dictation in `language` is written in, if any.
fn language_of(language: &str) -> Option<&'static Language> {
    let primary = language.trim().split(['-', '_']).next().unwrap_or_default();
    LANGUAGES
        .iter()
        .find(|checked| primary.eq_ignore_ascii_case(checked.code))
}

/// Whether a dictation in `language` gets the pass: only languages whose
/// words were checked against the list.
pub(crate) fn applies_to(language: &str) -> bool {
    language_of(language).is_some()
}

/// `text` with tech terms written the standard way when the Lab is
/// `enabled` and the dictation's language was checked; saved vocabulary
/// `terms` join from spoken letters too and win over the list.
pub(crate) fn apply_if(text: &str, language: &str, enabled: bool, terms: &[String]) -> String {
    let Some(language) = language_of(language) else {
        return text.to_owned();
    };
    if !enabled || text.trim().is_empty() {
        return text.to_owned();
    }
    Lexicon::new(terms, language).apply(text)
}

/// The list plus the saved vocabulary, keyed by lowercase letters.
struct Lexicon {
    /// Letters spoken one by one -> written form.
    joined: HashMap<String, String>,
    /// A whole lowercase word -> written form.
    recased: HashMap<String, String>,
    /// Lowercase plural -> written plural.
    plurals: HashMap<String, String>,
    language: &'static Language,
}

impl Lexicon {
    fn new(saved: &[String], language: &'static Language) -> Self {
        let mut own: HashMap<String, String> = HashMap::new();
        for term in saved {
            let term = term.trim();
            if term.is_empty() || !term.chars().all(|c| c.is_ascii_alphanumeric() || c == '/') {
                continue;
            }
            own.entry(key(term)).or_insert_with(|| term.to_owned());
        }
        let spelled = |written: &str| own.get(&key(written)).cloned();
        let mut joined = HashMap::new();
        let mut recased = HashMap::new();
        let mut plurals = HashMap::new();
        for term in TERMS {
            let written = spelled(term.written).unwrap_or_else(|| term.written.to_owned());
            let letters = key(term.written);
            if letters.chars().all(|c| c.is_ascii_alphabetic())
                && (2..=MAX_LETTERS).contains(&letters.len())
            {
                joined.insert(letters.clone(), written.clone());
            }
            if term.recase {
                recased.insert(term.written.to_ascii_lowercase(), written.clone());
                // "cicd" as one word is CI/CD too.
                recased
                    .entry(letters.clone())
                    .or_insert_with(|| written.clone());
            }
            if term.plural {
                plurals.insert(format!("{letters}s"), format!("{written}s"));
            }
        }
        // A saved short term with capitals ("GPUI", "gRPC") joins from its
        // letters too; its own spelling is the vocabulary's job otherwise.
        for (letters, written) in own {
            if (2..=MAX_LETTERS).contains(&letters.len())
                && letters.chars().all(|c| c.is_ascii_alphabetic())
                && written.chars().filter(char::is_ascii_uppercase).count() >= 2
            {
                joined.entry(letters).or_insert(written);
            }
        }
        Self {
            joined,
            recased,
            plurals,
            language,
        }
    }

    fn apply(&self, text: &str) -> String {
        let mut in_code = false;
        text.split('\n')
            .map(|line| self.line(line, &mut in_code))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn line(&self, line: &str, in_code: &mut bool) -> String {
        let tokens: Vec<&str> = line.split(' ').collect();
        // Words inside a backtick span keep their spelling.
        let code: Vec<bool> = tokens
            .iter()
            .map(|token| {
                let ticks = token.matches('`').count();
                let inside = *in_code || ticks > 0;
                if ticks % 2 == 1 {
                    *in_code = !*in_code;
                }
                inside
            })
            .collect();
        let mut out: Vec<String> = Vec::with_capacity(tokens.len());
        let mut index = 0;
        while index < tokens.len() {
            if code[index] {
                out.push(tokens[index].to_owned());
                index += 1;
                continue;
            }
            if let Some((joined, used)) = self.letters_at(&tokens, &code, index) {
                out.push(joined);
                index += used;
                continue;
            }
            if let Some(joined) = self.pair_at(&tokens, &code, index) {
                out.push(joined);
                index += 2;
                continue;
            }
            out.push(
                self.word(tokens[index])
                    .unwrap_or_else(|| tokens[index].to_owned()),
            );
            index += 1;
        }
        out.join(" ")
    }

    /// The longest run of single spoken letters from `start` that spells a
    /// term, written with the first token's opener and the last's closers,
    /// and how many tokens it used.
    fn letters_at(&self, tokens: &[&str], code: &[bool], start: usize) -> Option<(String, usize)> {
        let first = Letter::parse(tokens[start], Some(self.language))?;
        // One token of dotted letters: "a.p.i." or "A.P.I".
        if first.letters.len() >= 2 {
            let written = self.lookup(&first.letters)?;
            let closers = dotted_closers(&first, tokens.get(start + 1).copied());
            return Some((
                format!("{}{written}{}{closers}", first.lead, first.possessive),
                1,
            ));
        }
        let mut letters = vec![first];
        while letters.len() < MAX_LETTERS
            && start + letters.len() < tokens.len()
            && !code[start + letters.len()]
            && letters.last().is_some_and(Letter::continues)
        {
            match Letter::parse(tokens[start + letters.len()], None) {
                Some(next) if next.letters.len() == 1 => letters.push(next),
                _ => break,
            }
        }
        for len in (2..=letters.len()).rev() {
            let run = &letters[..len];
            if run
                .iter()
                .all(|l| self.language.single.contains(&l.letters.as_str()))
            {
                continue;
            }
            let spelled: String = run.iter().map(|l| l.letters.as_str()).collect();
            let Some(written) = self.lookup(&spelled) else {
                continue;
            };
            let last = &run[len - 1];
            let closers = if run.iter().all(|l| l.dotted) {
                dotted_closers(last, tokens.get(start + len).copied())
            } else {
                last.closers.clone()
            };
            return Some((
                format!("{}{written}{}{closers}", run[0].lead, last.possessive),
                len,
            ));
        }
        None
    }

    /// Joined letters ("api", "prs") as written ("API", "PRs").
    fn lookup(&self, letters: &str) -> Option<String> {
        self.joined
            .get(letters)
            .or_else(|| self.plurals.get(letters))
            .cloned()
    }

    /// Two words that make one listed term ("CI CD" -> "CI/CD").
    fn pair_at(&self, tokens: &[&str], code: &[bool], start: usize) -> Option<String> {
        let second = tokens.get(start + 1)?;
        if code.get(start + 1) == Some(&true) {
            return None;
        }
        let (lead, left, left_trail) = split_token(tokens[start]);
        let (elided, left) = split_elision(left, self.language);
        let (_, right, trail) = split_token(second);
        if !left_trail.is_empty() {
            return None;
        }
        let (left, right) = (left.to_ascii_lowercase(), right.to_ascii_lowercase());
        let (_, _, written) = PAIRS.iter().find(|(a, b, _)| *a == left && *b == right)?;
        let written = self
            .recased
            .get(&written.to_ascii_lowercase())
            .map_or(*written, String::as_str);
        Some(format!("{lead}{elided}{written}{trail}"))
    }

    /// One whole word recased to the listed spelling, if it is listed.
    fn word(&self, token: &str) -> Option<String> {
        let (lead, core, trail) = split_token(token);
        let (elided, core) = split_elision(core, self.language);
        let (body, possessive) = split_possessive(core);
        if body.is_empty() || !body.chars().all(|c| c.is_ascii_alphanumeric() || c == '/') {
            return None;
        }
        let lower = body.to_ascii_lowercase();
        let kept = |word: &str| self.language.kept.contains(&word);
        if kept(&lower) || lower.strip_suffix('s').is_some_and(kept) {
            return None;
        }
        let written = self
            .recased
            .get(&lower)
            .cloned()
            .or_else(|| self.recase_plural(&lower))?;
        let word = format!("{written}{possessive}");
        (word != core).then(|| format!("{lead}{elided}{word}{trail}"))
    }

    fn recase_plural(&self, lower: &str) -> Option<String> {
        let singular = lower.strip_suffix('s')?;
        self.recased.get(singular)?;
        self.plurals.get(lower).cloned()
    }
}

/// One token read as spoken letters: "p", "P.", "(a", "i,", "I's", "a.p.i.",
/// and, first in a run, "l'a" in a language that elides.
struct Letter {
    lead: String,
    /// Lowercase letters.
    letters: String,
    /// A possessive "'s" after the letters, which ends a run.
    possessive: &'static str,
    /// Every letter had its own dot.
    dotted: bool,
    /// What followed the letters: their dot, punctuation, a closing bracket.
    closers: String,
}

impl Letter {
    /// `first` carries the dictation's language for the token that starts a
    /// run, which may open with a bracket, a quote, or an elided word.
    fn parse(token: &str, first: Option<&Language>) -> Option<Self> {
        let body = match first {
            Some(language) => {
                let opened = token.trim_start_matches(OPENERS);
                split_elision(opened, language).1
            }
            None => token,
        };
        let lead = &token[..token.len() - body.len()];
        let (core, possessive) = split_possessive(body);
        let mut letters = String::new();
        let mut dots = 0;
        let mut chars = core.char_indices().peekable();
        let mut end = core.len();
        while let Some((at, c)) = chars.next() {
            if c.is_ascii_alphabetic() {
                if letters.len() > dots {
                    // Two letters in a row: a word, not spelled letters.
                    return None;
                }
                letters.push(c.to_ascii_lowercase());
                if chars.peek().is_some_and(|&(_, next)| next == '.') {
                    chars.next();
                    dots += 1;
                }
            } else {
                end = at;
                break;
            }
        }
        if letters.is_empty() || (letters.len() > 1 && dots + 1 < letters.len()) {
            return None;
        }
        let rest = &core[end..];
        if !rest.chars().all(|c| CLOSERS.contains(&c))
            || (!possessive.is_empty() && !rest.is_empty())
        {
            return None;
        }
        let dotted = dots == letters.len();
        let closers = if dotted && possessive.is_empty() {
            format!(".{rest}")
        } else {
            rest.to_owned()
        };
        Some(Self {
            lead: lead.to_owned(),
            letters,
            possessive,
            dotted,
            closers,
        })
    }

    /// Another spoken letter may follow: nothing but its own dot came after it.
    fn continues(&self) -> bool {
        self.possessive.is_empty() && (self.closers.is_empty() || self.dotted_only())
    }

    /// Its only closer is the letter's own dot.
    fn dotted_only(&self) -> bool {
        self.dotted && self.closers == "."
    }
}

/// A dotted run's last dot is a full stop only at the end of the text or
/// before a capital; otherwise it belonged to the letters.
fn dotted_closers(last: &Letter, next: Option<&str>) -> String {
    if !last.dotted {
        return last.closers.clone();
    }
    let rest = last.closers.strip_prefix('.').unwrap_or(&last.closers);
    if !rest.is_empty() {
        return rest.to_owned();
    }
    let ends = match next {
        None => true,
        Some(next) => next
            .trim_start_matches(OPENERS)
            .chars()
            .next()
            .is_none_or(char::is_uppercase),
    };
    if ends { ".".to_owned() } else { String::new() }
}

/// `"(api's),"` -> `("(", "api's", "),")`.
fn split_token(token: &str) -> (&str, &str, &str) {
    let body = token.trim_start_matches(OPENERS);
    let lead = &token[..token.len() - body.len()];
    let core = body.trim_end_matches(CLOSERS);
    (lead, core, &body[core.len()..])
}

/// `"l'api"` -> `("l'", "api")` when `language` elides "l"; any other word
/// comes back whole.
fn split_elision<'a>(word: &'a str, language: &Language) -> (&'a str, &'a str) {
    let Some(at) = word.find(['\'', '\u{2019}']) else {
        return ("", word);
    };
    let apostrophe = word[at..].chars().next().map_or(1, char::len_utf8);
    let (elided, rest) = word.split_at(at + apostrophe);
    if rest.is_empty()
        || !language
            .elisions
            .contains(&word[..at].to_lowercase().as_str())
    {
        return ("", word);
    }
    (elided, rest)
}

/// `"api's"` -> `("api", "'s")`; a possessive a model wrote in capitals
/// ("API'S") comes back lowercase.
fn split_possessive(word: &str) -> (&str, &'static str) {
    for (suffix, written) in [
        ("'s", "'s"),
        ("'S", "'s"),
        ("\u{2019}s", "\u{2019}s"),
        ("\u{2019}S", "\u{2019}s"),
    ] {
        if let Some(body) = word.strip_suffix(suffix) {
            return (body, written);
        }
    }
    (word, "")
}

fn key(term: &str) -> String {
    term.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
#[path = "tech_words_tests.rs"]
mod tests;
