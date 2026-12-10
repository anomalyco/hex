//! Closed grammar for model-tagged `CODE` spans: spoken symbol joins
//! (`foo_bar`, `src/main.rs`, `--dry-run`, `@/components`, `foo::bar`) and
//! spoken `lowerCamelCase` identifiers (`useState`, `getUserById`,
//! `camel case foo bar`).
//!
//! Ordinary English prose that the neural span head mislabels as `CODE`
//! (`"tuple variant"`, `"blank fill blank file"`, `"tokens rose"`,
//! `"extra slash icon"`) lacks code syntax or identifier cues and returns
//! `None` so the caller preserves the words as heard.

use super::{CODE_MARK, IDENTIFIER, norm};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Piece<'a> {
    Word(&'a str),
    Sym(&'static str),
}

/// UI, keyboard, and typography nouns that follow a symbol name in prose
/// (`"extra slash icon"`, `"slash command"`, `"forward slash key"`,
/// `"plus button"`, `"minus sign"`, `"hash mark"`). Sorted for binary search.
pub(super) const SYMBOL_META_NOUNS: &[&str] = &[
    "badge",
    "badges",
    "button",
    "buttons",
    "char",
    "character",
    "characters",
    "chars",
    "command",
    "commands",
    "delimiter",
    "delimiters",
    "glyph",
    "glyphs",
    "icon",
    "icons",
    "key",
    "keys",
    "literal",
    "literals",
    "mark",
    "marks",
    "menu",
    "menus",
    "operator",
    "operators",
    "pill",
    "pills",
    "prefix",
    "prefixes",
    "prompt",
    "prompts",
    "separator",
    "separators",
    "shortcut",
    "shortcuts",
    "sign",
    "signs",
    "stroke",
    "strokes",
    "suffix",
    "suffixes",
    "symbol",
    "symbols",
    "syntax",
    "token",
    "tokens",
];

/// Determiners and prose adjectives that modify `"slash"` in English prose
/// (`"extra slash ..."`, `"trailing slash ..."`, `"weird slash ..."`), never a
/// bare two-segment relative path `a/b`. Sorted for binary search.
pub(super) const SLASH_PROSE_MODIFIERS: &[&str] = &[
    "a",
    "an",
    "bare",
    "broken",
    "double",
    "duplicate",
    "extra",
    "leading",
    "literal",
    "missing",
    "my",
    "our",
    "random",
    "single",
    "stray",
    "that",
    "the",
    "these",
    "this",
    "those",
    "trailing",
    "unexpected",
    "weird",
    "your",
];

/// Function words, pronouns, auxiliaries, and prose adverbs that cannot appear
/// inside an unprefixed spoken `lowerCamelCase` identifier. Sorted.
pub(super) const PROSE_CAMEL_BLOCKLIST: &[&str] = &[
    "a", "already", "also", "although", "am", "an", "and", "are", "at", "be", "because", "been",
    "being", "but", "can", "could", "did", "do", "does", "even", "had", "have", "he", "her", "him",
    "his", "how", "i", "its", "just", "may", "me", "might", "must", "my", "no", "nor", "not",
    "only", "or", "our", "really", "shall", "she", "should", "so", "still", "that", "the", "their",
    "them", "these", "they", "this", "those", "though", "unless", "until", "us", "very", "was",
    "we", "were", "what", "when", "where", "whether", "which", "while", "who", "whom", "whose",
    "why", "will", "would", "yet", "you", "your",
];

/// Clause words immediately following `"camel case"` when the speaker is
/// discussing camelCase in prose (`"camel case in TypeScript"`, `"camel case or
/// snake case"`). Sorted.
pub(super) const EXPLICIT_CAMEL_HEAD_BLOCKLIST: &[&str] = &[
    "a", "an", "and", "are", "because", "but", "could", "for", "if", "in", "of", "or", "should",
    "that", "the", "this", "versus", "vs", "was", "were", "when", "where", "which", "while",
    "will", "with", "without", "would",
];

/// Math and prose nouns after `"dot"` (`"dot product"`, `"query dot product"`,
/// `"dot notation"`, `"dot matrix"`) that are never field accesses or extensions.
/// Sorted for binary search.
pub(super) const DOT_PROSE_NOUNS: &[&str] = &[
    "matrices",
    "matrix",
    "notation",
    "notations",
    "pitch",
    "plot",
    "plots",
    "product",
    "products",
];

/// Recognized dotfiles and file extensions allowed as a bare leading `".word"`
/// (`"dot env"` -> `".env"`, `"dot gitignore"` -> `".gitignore"`, `"dot rs"` ->
/// `".rs"`), while ordinary prose (`"dot products"`, `"dot word"`) returns `None`.
/// Sorted for binary search.
pub(super) const LEADING_DOT_ALLOWLIST: &[&str] = &[
    "bashrc",
    "cargo",
    "clangd",
    "config",
    "cpp",
    "css",
    "csv",
    "dockerignore",
    "editorconfig",
    "env",
    "eslintrc",
    "gguf",
    "git",
    "gitattributes",
    "github",
    "gitignore",
    "gitmodules",
    "go",
    "gz",
    "hpp",
    "htaccess",
    "html",
    "ini",
    "java",
    "js",
    "json",
    "jsx",
    "kt",
    "local",
    "lock",
    "log",
    "lua",
    "mailmap",
    "md",
    "mjs",
    "mp3",
    "mp4",
    "nix",
    "npmrc",
    "nvmrc",
    "onnx",
    "pdf",
    "php",
    "png",
    "prettierrc",
    "py",
    "rb",
    "rs",
    "rustfmt",
    "scss",
    "sh",
    "sql",
    "ssh",
    "svg",
    "swift",
    "tar",
    "toml",
    "ts",
    "tsx",
    "txt",
    "vimrc",
    "wasm",
    "wav",
    "webp",
    "xml",
    "yaml",
    "yml",
    "zig",
    "zip",
    "zshrc",
];

/// Canonical React and UI hook stems for `"use ..."` spans. Sorted.
pub(super) const REACT_HOOK_STEMS: &[&str] = &[
    "atom",
    "auth",
    "callback",
    "context",
    "debug",
    "deferred",
    "dispatch",
    "effect",
    "field",
    "focus",
    "form",
    "history",
    "hover",
    "id",
    "imperative",
    "knobs",
    "locale",
    "location",
    "memo",
    "motion",
    "mutation",
    "navigate",
    "optimistic",
    "params",
    "portal",
    "query",
    "reducer",
    "ref",
    "route",
    "router",
    "selector",
    "signal",
    "spring",
    "state",
    "store",
    "theme",
    "transition",
];

fn code_symbol(word: &str) -> Option<&'static str> {
    match word {
        "dot" => Some("."),
        "slash" => Some("/"),
        "backslash" => Some("\\"),
        "colon" => Some(":"),
        "dash" | "hyphen" | "minus" => Some("-"),
        "underscore" => Some("_"),
        "plus" => Some("+"),
        "hash" => Some("#"),
        "equals" => Some("="),
        "ampersand" => Some("&"),
        "tilde" => Some("~"),
        _ => None,
    }
}

fn parse_pieces(norms: &[String]) -> Vec<Piece<'_>> {
    let has_slash = norms.iter().any(|w| w == "slash");
    let mut pieces = Vec::with_capacity(norms.len());
    let mut i = 0;
    while i < norms.len() {
        let word = norms[i].as_str();
        let next = norms.get(i + 1).map(String::as_str);
        if word == "forward" && next == Some("slash") {
            pieces.push(Piece::Sym("/"));
            i += 2;
            continue;
        }
        if word == "colon" && next == Some("colon") {
            pieces.push(Piece::Sym("::"));
            i += 2;
            continue;
        }
        if i == 0 && word == "at" && has_slash {
            pieces.push(Piece::Sym("@"));
            i += 1;
            continue;
        }
        if let Some(sym) = code_symbol(word) {
            pieces.push(Piece::Sym(sym));
        } else {
            pieces.push(Piece::Word(word));
        }
        i += 1;
    }
    pieces
}

fn symbol_code(norms: &[String]) -> Option<String> {
    let pieces = parse_pieces(norms);
    let sym_count = pieces.iter().filter(|p| matches!(p, Piece::Sym(_))).count();
    if sym_count == 0 || pieces.len() < 2 {
        return None;
    }
    for pair in pieces.windows(2) {
        if let [Piece::Word(a), Piece::Word(b)] = pair {
            let spelled = a.len() == 1 && (b.len() == 1 || b.bytes().all(|c| c.is_ascii_digit()));
            if !spelled {
                return None;
            }
        }
    }
    if pieces
        .windows(2)
        .any(|pair| matches!(pair, [Piece::Sym("."), Piece::Word(right)] if DOT_PROSE_NOUNS.binary_search(right).is_ok()))
    {
        return None;
    }
    let embedded_code = pieces
        .iter()
        .any(|p| matches!(p, Piece::Word(w) if CODE_MARK.is_match(w)));
    if !embedded_code
        && let [Piece::Sym("."), Piece::Word(right), ..] = pieces.as_slice()
        && right.len() > 1
        && LEADING_DOT_ALLOWLIST.binary_search(right).is_err()
    {
        return None;
    }
    if sym_count == 1 && !embedded_code {
        if matches!(pieces.last(), Some(Piece::Sym(_))) {
            return None;
        }
        if let [Piece::Sym(_), Piece::Word(right)] = pieces.as_slice()
            && SYMBOL_META_NOUNS.binary_search(right).is_ok()
        {
            return None;
        }
        if let [Piece::Word(left), Piece::Sym(sym), Piece::Word(right)] = pieces.as_slice()
            && !matches!(*sym, "_" | "::")
        {
            if SYMBOL_META_NOUNS.binary_search(right).is_ok() {
                return None;
            }
            if *sym == "/" && SLASH_PROSE_MODIFIERS.binary_search(left).is_ok() {
                return None;
            }
            if *sym == "." && matches!(*left, "a" | "an" | "the" | "these" | "those") {
                return None;
            }
        }
    }
    let mut joined = String::new();
    for piece in pieces {
        match piece {
            Piece::Word(w) | Piece::Sym(w) => joined.push_str(w),
        }
    }
    CODE_MARK.is_match(&joined).then_some(joined)
}

fn trimmed_core(raw: &str) -> &str {
    raw.trim_matches(|ch| "\"'()[]{}\u{201c}\u{201d}\u{2018}\u{2019}`".contains(ch))
        .trim_end_matches(|ch| ",.?!;:".contains(ch))
}

fn has_internal_upper(raw: &str) -> bool {
    let core = trimmed_core(raw);
    core.chars()
        .zip(core.chars().skip(1))
        .any(|(a, b)| a.is_lowercase() && b.is_uppercase())
}

fn has_casing_style_tail(words: &[(&str, String)]) -> bool {
    words.windows(2).any(|pair| {
        pair[1].1 == "case"
            && matches!(
                pair[0].1.as_str(),
                "camel" | "snake" | "kebab" | "pascal" | "title" | "upper" | "lower"
            )
    })
}

fn lower_camel(words: &[(&str, String)]) -> String {
    let mut out = String::new();
    for (idx, (raw, lower)) in words.iter().enumerate() {
        if has_internal_upper(raw) {
            let core = trimmed_core(raw);
            let mut chars = core.chars();
            if let Some(first) = chars.next() {
                if idx == 0 {
                    out.extend(first.to_lowercase());
                } else {
                    out.extend(first.to_uppercase());
                }
                out.push_str(chars.as_str());
                continue;
            }
        }
        if idx == 0 {
            out.push_str(lower);
        } else {
            out.push_str(&lower[..1].to_ascii_uppercase());
            out.push_str(&lower[1..]);
        }
    }
    out
}

fn is_unprefixed_camel_identifier(words: &[(&str, String)]) -> bool {
    if !(2..=6).contains(&words.len())
        || !words.iter().all(|(_, w)| IDENTIFIER.is_match(w))
        || has_casing_style_tail(words)
        || words
            .iter()
            .any(|(_, w)| PROSE_CAMEL_BLOCKLIST.binary_search(&w.as_str()).is_ok())
        || (1..words.len()).any(|i| words[..i].iter().any(|(_, prev)| prev == &words[i].1))
    {
        return false;
    }
    if words.iter().any(|(raw, _)| has_internal_upper(raw)) {
        return true;
    }
    let head = words[0].1.as_str();
    let tail = &words[1..];
    match head {
        "use" => {
            tail.iter()
                .any(|(_, w)| REACT_HOOK_STEMS.binary_search(&w.as_str()).is_ok())
                || words.len() >= 3
                    && matches!(
                        (tail[0].1.as_str(), tail[1].1.as_str()),
                        ("layout", "effect") | ("local" | "session", "storage")
                    )
        }
        "get" | "set" if words.len() == 2 => matches!(
            tail[0].1.as_str(),
            "attribute" | "immediate" | "interval" | "item" | "property" | "state" | "timeout"
        ),
        "get" | "find" | "fetch" | "load" | "select" | "query" | "delete" | "remove" | "lookup"
        | "filter" | "sort" | "group"
            if words.len() >= 4 =>
        {
            words[2..words.len() - 1].iter().any(|(_, w)| w == "by")
        }
        "on" | "handle" if words.len() == 2 => matches!(
            tail[0].1.as_str(),
            "blur"
                | "change"
                | "click"
                | "close"
                | "focus"
                | "input"
                | "keydown"
                | "keypress"
                | "keyup"
                | "mousedown"
                | "mousemove"
                | "mouseup"
                | "press"
                | "submit"
        ),
        "on" | "handle" if words.len() == 3 => {
            matches!(tail[0].1.as_str(), "key" | "mouse" | "pointer" | "touch")
                && matches!(
                    tail[1].1.as_str(),
                    "down" | "enter" | "leave" | "move" | "press" | "up"
                )
        }
        _ => false,
    }
}

/// A CODE span: `"foo underscore bar"` is `foo_bar`, `"use state"` is `useState`.
pub(in crate::dictation::cleanup::v2) fn code(tokens: &[&str]) -> Option<String> {
    let pairs: Vec<(&str, String)> = tokens
        .iter()
        .filter_map(|&t| {
            let n = norm(t);
            (!n.is_empty()).then_some((t, n))
        })
        .collect();
    if pairs.is_empty() {
        return None;
    }
    let norms: Vec<String> = pairs.iter().map(|(_, n)| n.clone()).collect();
    if let Some(joined) = symbol_code(&norms) {
        return Some(joined);
    }
    // Never fall through to camelCase if any spoken code symbol was present.
    if parse_pieces(&norms)
        .iter()
        .any(|p| matches!(p, Piece::Sym(_)))
    {
        return None;
    }
    let explicit = match pairs.as_slice() {
        [(_, a), (_, b), rest @ ..] if a == "camel" && b == "case" => Some(rest),
        [(_, a), (_, b), (_, c), rest @ ..] if a == "lower" && b == "camel" && c == "case" => {
            Some(rest)
        }
        [(_, a), rest @ ..] if a == "camelcase" => Some(rest),
        _ => None,
    };
    if let Some(rest) = explicit {
        if (2..=6).contains(&rest.len())
            && rest.iter().all(|(_, w)| IDENTIFIER.is_match(w))
            && !has_casing_style_tail(rest)
            && EXPLICIT_CAMEL_HEAD_BLOCKLIST
                .binary_search(&rest[0].1.as_str())
                .is_err()
        {
            return Some(lower_camel(rest));
        }
        return None;
    }
    is_unprefixed_camel_identifier(&pairs).then(|| lower_camel(&pairs))
}
