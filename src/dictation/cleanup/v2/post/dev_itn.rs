//! Deterministic developer ITN for the live Cleanup v2.2+ path:
//! spoken version joins (`"v two dot one"` -> `"v2.1"`) and spoken file
//! extensions across a tight code/config allowlist (`"main dot rs"` ->
//! `"main.rs"`), never touching frozen `render::render` or normal prose.

use super::EMAIL_TLDS;

/// Tight allowlist of source-code and config file extensions for spoken
/// `<stem> dot <ext>` joins (excludes ambiguous 2-letter English words such as
/// `in`, `at`, `to`, `is`, `as`, `or`, `so`, `do`, `on`, `up`, `us`, `it`).
const DEV_FILE_EXTENSIONS: &[&str] = &[
    "c",
    "cpp",
    "css",
    "env",
    "gguf",
    "go",
    "graphql",
    "h",
    "hpp",
    "html",
    "java",
    "js",
    "json",
    "jsonl",
    "jsx",
    "kt",
    "lock",
    "lua",
    "md",
    "mdx",
    "ndjson",
    "nix",
    "onnx",
    "plist",
    "proto",
    "py",
    "rb",
    "rs",
    "scss",
    "sh",
    "sql",
    "swift",
    "tf",
    "toml",
    "ts",
    "tsx",
    "wgsl",
    "xcprivacy",
    "yaml",
    "yml",
    "zig",
    "zsh",
];

const COMPOUND_FILE_MIDDLES: &[&str] = &[
    "config",
    "d",
    "gen",
    "generated",
    "min",
    "module",
    "pb",
    "spec",
    "stories",
    "test",
];

const PROSE_STEM_STOPLIST: &[&str] = &[
    "a", "all", "also", "am", "an", "and", "any", "are", "as", "at", "be", "been", "big", "black",
    "blue", "both", "but", "by", "can", "connect", "could", "did", "do", "does", "each", "eight",
    "even", "every", "five", "for", "four", "from", "get", "got", "green", "had", "has", "have",
    "he", "her", "here", "him", "his", "how", "if", "in", "into", "is", "it", "its", "just", "let",
    "little", "may", "me", "might", "must", "my", "nine", "no", "nor", "not", "of", "on", "one",
    "only", "onto", "or", "our", "over", "polka", "put", "red", "say", "see", "set", "seven",
    "she", "should", "single", "six", "small", "so", "some", "ten", "than", "that", "the", "their",
    "them", "then", "there", "these", "they", "this", "those", "three", "tiny", "to", "too", "two",
    "under", "up", "us", "use", "very", "was", "we", "were", "what", "when", "where", "white",
    "who", "why", "will", "with", "would", "yet", "you", "your",
];

const OPEN_DEV_WRAPPERS: &[char] = &['(', '[', '{', '"', '\'', '\u{201c}', '\u{2018}', '`'];
const CLOSE_DEV_PUNCT: &[char] = &[
    ',', '.', '?', '!', ';', ':', ')', ']', '}', '"', '\'', '\u{201d}', '\u{2019}', '`',
];

pub(in crate::dictation::cleanup::v2) fn normalize_developer_tokens(text: &str) -> String {
    if !contains_spoken_dot(text) {
        return text.to_owned();
    }
    text.split('\n')
        .map(normalize_developer_line)
        .collect::<Vec<_>>()
        .join("\n")
}

fn contains_spoken_dot(text: &str) -> bool {
    text.as_bytes()
        .windows(3)
        .any(|window| window.eq_ignore_ascii_case(b"dot"))
}

fn normalize_developer_line(line: &str) -> String {
    let pieces = split_preserving_spaces(line);
    if pieces.len() < 3 {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len());
    let mut index = 0;
    while index < pieces.len() {
        let (gap, token) = pieces[index];
        if let Some((joined, consumed)) = try_spoken_version(&pieces[index..]) {
            out.push_str(gap);
            out.push_str(&joined);
            index += consumed;
            continue;
        }
        if let Some((joined, consumed)) = try_spoken_extension(&pieces[index..]) {
            out.push_str(gap);
            out.push_str(&joined);
            index += consumed;
            continue;
        }
        out.push_str(gap);
        out.push_str(token);
        index += 1;
    }
    out
}

fn split_preserving_spaces(line: &str) -> Vec<(&str, &str)> {
    let mut pieces = Vec::new();
    let mut cursor = 0;
    let bytes = line.as_bytes();
    while cursor < bytes.len() {
        let gap_start = cursor;
        while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
            cursor += 1;
        }
        let tok_start = cursor;
        while cursor < bytes.len() && !matches!(bytes[cursor], b' ' | b'\t') {
            cursor += 1;
        }
        if tok_start < cursor {
            pieces.push((&line[gap_start..tok_start], &line[tok_start..cursor]));
        } else if gap_start < cursor {
            pieces.push((&line[gap_start..cursor], ""));
        }
    }
    pieces
}

fn is_bare_dot(piece: (&str, &str)) -> bool {
    piece.0 == " " && piece.1.eq_ignore_ascii_case("dot")
}

fn parse_version_number_at<'a>(
    pieces: &[(&'a str, &'a str)],
    require_single_space: bool,
) -> Option<(String, usize, &'a str)> {
    let (gap, raw) = *pieces.first()?;
    if require_single_space && gap != " " {
        return None;
    }
    if raw.is_empty() || raw.starts_with(OPEN_DEV_WRAPPERS) {
        return None;
    }
    let core = raw.trim_end_matches(CLOSE_DEV_PUNCT);
    let trail = &raw[core.len()..];
    if core.is_empty() {
        return None;
    }
    if is_numeric_version_segment(core) {
        return Some((core.to_owned(), 1, trail));
    }
    if let Some((tens_val, true)) = spoken_cardinal(core)
        && trail.is_empty()
        && let Some(&(next_gap, next_raw)) = pieces.get(1)
        && next_gap == " "
        && !next_raw.starts_with(OPEN_DEV_WRAPPERS)
    {
        let next_core = next_raw.trim_end_matches(CLOSE_DEV_PUNCT);
        let next_trail = &next_raw[next_core.len()..];
        if let Some(ones_val) = spoken_ones_nonzero(next_core) {
            return Some((format!("{}", tens_val + ones_val), 2, next_trail));
        }
    }
    if let Some((val, _)) = spoken_cardinal(core) {
        return Some((val.to_string(), 1, trail));
    }
    None
}

fn is_numeric_version_segment(core: &str) -> bool {
    let parts: Vec<&str> = core.split('.').collect();
    (1..=2).contains(&parts.len())
        && parts
            .iter()
            .all(|part| (1..=4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
}

fn spoken_ones_nonzero(word: &str) -> Option<u32> {
    match word.to_ascii_lowercase().as_str() {
        "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        _ => None,
    }
}

fn spoken_cardinal(word: &str) -> Option<(u32, bool)> {
    let lower = word.to_ascii_lowercase();
    if let Some((left, right)) = lower.split_once('-') {
        let (tens, true) = spoken_cardinal(left)? else {
            return None;
        };
        let ones = spoken_ones_nonzero(right)?;
        return Some((tens + ones, false));
    }
    match lower.as_str() {
        "zero" => Some((0, false)),
        "one" => Some((1, false)),
        "two" => Some((2, false)),
        "three" => Some((3, false)),
        "four" => Some((4, false)),
        "five" => Some((5, false)),
        "six" => Some((6, false)),
        "seven" => Some((7, false)),
        "eight" => Some((8, false)),
        "nine" => Some((9, false)),
        "ten" => Some((10, false)),
        "eleven" => Some((11, false)),
        "twelve" => Some((12, false)),
        "thirteen" => Some((13, false)),
        "fourteen" => Some((14, false)),
        "fifteen" => Some((15, false)),
        "sixteen" => Some((16, false)),
        "seventeen" => Some((17, false)),
        "eighteen" => Some((18, false)),
        "nineteen" => Some((19, false)),
        "twenty" => Some((20, true)),
        "thirty" => Some((30, true)),
        "forty" => Some((40, true)),
        "fifty" => Some((50, true)),
        "sixty" => Some((60, true)),
        "seventy" => Some((70, true)),
        "eighty" => Some((80, true)),
        "ninety" => Some((90, true)),
        _ => None,
    }
}

fn try_spoken_version(pieces: &[(&str, &str)]) -> Option<(String, usize)> {
    let (_, first_tok) = *pieces.first()?;
    if first_tok.is_empty() {
        return None;
    }
    let lead_len = first_tok.len() - first_tok.trim_start_matches(OPEN_DEV_WRAPPERS).len();
    let lead = &first_tok[..lead_len];
    let head = &first_tok[lead_len..];

    let (prefix, mut cursor, mut segments) = if matches!(head, "v" | "V") {
        let (major, step, major_trail) = parse_version_number_at(pieces.get(1..)?, true)?;
        if !major_trail.is_empty() {
            return None;
        }
        (head.to_owned(), 1 + step, vec![major])
    } else if head.eq_ignore_ascii_case("version") && head.chars().all(char::is_alphabetic) {
        let (major, step, major_trail) = parse_version_number_at(pieces.get(1..)?, true)?;
        if !major_trail.is_empty() {
            return None;
        }
        (format!("{head} "), 1 + step, vec![major])
    } else if let Some(rest) = head.strip_prefix('v').or_else(|| head.strip_prefix('V'))
        && is_numeric_version_segment(rest)
    {
        let v_char = &head[..1];
        (v_char.to_owned(), 1, vec![rest.to_owned()])
    } else {
        return None;
    };

    let mut dots = 0_usize;
    let mut final_trail = "";
    while dots < 3
        && let Some(&dot_piece) = pieces.get(cursor)
        && is_bare_dot(dot_piece)
        && let Some((seg, step, trail)) = parse_version_number_at(pieces.get(cursor + 1..)?, true)
    {
        segments.push(seg);
        cursor += 1 + step;
        dots += 1;
        final_trail = trail;
        if !trail.is_empty() {
            break;
        }
    }

    if dots == 0 {
        return None;
    }
    Some((
        format!("{lead}{prefix}{}{final_trail}", segments.join(".")),
        cursor,
    ))
}

fn try_spoken_extension(pieces: &[(&str, &str)]) -> Option<(String, usize)> {
    let (_, first_tok) = *pieces.first()?;
    if first_tok.is_empty() {
        return None;
    }
    let lead_len = first_tok.len() - first_tok.trim_start_matches(OPEN_DEV_WRAPPERS).len();
    let lead = &first_tok[..lead_len];
    let stem = &first_tok[lead_len..];
    if !is_valid_filename_stem(stem) || !is_bare_dot(*pieces.get(1)?) {
        return None;
    }

    let (gap2, tok2) = *pieces.get(2)?;
    if gap2 != " " || tok2.is_empty() || tok2.starts_with(OPEN_DEV_WRAPPERS) {
        return None;
    }

    let mid_lower = tok2.to_ascii_lowercase();
    if COMPOUND_FILE_MIDDLES
        .binary_search(&mid_lower.as_str())
        .is_ok()
        && let Some(&dot2) = pieces.get(3)
        && is_bare_dot(dot2)
        && let Some(&(gap4, tok4)) = pieces.get(4)
        && gap4 == " "
        && !tok4.is_empty()
        && !tok4.starts_with(OPEN_DEV_WRAPPERS)
    {
        let ext_core = tok4.trim_end_matches(CLOSE_DEV_PUNCT);
        let trail = &tok4[ext_core.len()..];
        let ext_lower = ext_core.to_ascii_lowercase();
        if DEV_FILE_EXTENSIONS
            .binary_search(&ext_lower.as_str())
            .is_ok()
            && !followed_by_spoken_domain_tld(pieces, 5, trail)
        {
            return Some((format!("{lead}{stem}.{mid_lower}.{ext_lower}{trail}"), 5));
        }
    }

    let ext_core = tok2.trim_end_matches(CLOSE_DEV_PUNCT);
    let trail = &tok2[ext_core.len()..];
    let ext_lower = ext_core.to_ascii_lowercase();
    if DEV_FILE_EXTENSIONS
        .binary_search(&ext_lower.as_str())
        .is_err()
        || followed_by_spoken_domain_tld(pieces, 3, trail)
    {
        return None;
    }
    Some((format!("{lead}{stem}.{ext_lower}{trail}"), 3))
}

fn followed_by_spoken_domain_tld(pieces: &[(&str, &str)], next_idx: usize, trail: &str) -> bool {
    if !trail.is_empty() {
        return false;
    }
    let Some(&dot_piece) = pieces.get(next_idx) else {
        return false;
    };
    let Some(&(gap, tld_raw)) = pieces.get(next_idx + 1) else {
        return false;
    };
    if !is_bare_dot(dot_piece) || gap != " " {
        return false;
    }
    let tld = tld_raw
        .trim_end_matches(CLOSE_DEV_PUNCT)
        .to_ascii_lowercase();
    EMAIL_TLDS.contains(&tld.as_str())
}

fn is_valid_filename_stem(stem: &str) -> bool {
    if stem.is_empty() || stem.contains('@') || stem.contains("://") || stem.contains("..") {
        return false;
    }
    let base = match stem.rsplit_once('/') {
        Some((dir, base)) => {
            if dir.is_empty()
                || !dir
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'))
            {
                return false;
            }
            base
        }
        None => stem,
    };
    let bytes = base.as_bytes();
    if !(2..=64).contains(&bytes.len()) {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() && bytes[0] != b'_' {
        return false;
    }
    if !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return false;
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        || !bytes.iter().any(u8::is_ascii_alphabetic)
    {
        return false;
    }
    let lower = base.to_ascii_lowercase();
    PROSE_STEM_STOPLIST.binary_search(&lower.as_str()).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn developer_itn_joins_spoken_versions_and_allowlisted_extensions_without_touching_prose() {
        for index in 1..DEV_FILE_EXTENSIONS.len() {
            assert!(
                DEV_FILE_EXTENSIONS[index - 1] < DEV_FILE_EXTENSIONS[index],
                "unsorted extension at {index}"
            );
        }
        for index in 1..COMPOUND_FILE_MIDDLES.len() {
            assert!(
                COMPOUND_FILE_MIDDLES[index - 1] < COMPOUND_FILE_MIDDLES[index],
                "unsorted middle at {index}"
            );
        }
        for index in 1..PROSE_STEM_STOPLIST.len() {
            assert!(
                PROSE_STEM_STOPLIST[index - 1] < PROSE_STEM_STOPLIST[index],
                "unsorted stem stopword at {index}"
            );
        }

        assert_eq!(normalize_developer_tokens("v two dot one"), "v2.1");
        assert_eq!(normalize_developer_tokens("v2 dot 1"), "v2.1");
        assert_eq!(normalize_developer_tokens("version 2 dot 1"), "version 2.1");
        assert_eq!(
            normalize_developer_tokens("Version two dot one."),
            "Version 2.1."
        );
        assert_eq!(normalize_developer_tokens("v 1 dot 2 dot 3"), "v1.2.3");
        assert_eq!(
            normalize_developer_tokens("Ship (V twenty four dot zero dot one), please."),
            "Ship (V24.0.1), please."
        );

        assert_eq!(normalize_developer_tokens("main dot rs"), "main.rs");
        assert_eq!(normalize_developer_tokens("index dot tsx"), "index.tsx");
        assert_eq!(
            normalize_developer_tokens("package dot json"),
            "package.json"
        );
        assert_eq!(normalize_developer_tokens("cargo dot toml"), "cargo.toml");
        assert_eq!(normalize_developer_tokens("Cargo dot lock"), "Cargo.lock");
        assert_eq!(normalize_developer_tokens("readme dot md"), "readme.md");
        assert_eq!(
            normalize_developer_tokens(
                "Edit `src/rune_hud dot wgsl`, model dot gguf, and types dot d dot ts."
            ),
            "Edit `src/rune_hud.wgsl`, model.gguf, and types.d.ts."
        );
        assert_eq!(
            normalize_developer_tokens("Check vocabulary dot h and vocabulary dot cpp."),
            "Check vocabulary.h and vocabulary.cpp."
        );

        let prose_traps = [
            "put a dot on it",
            "connect the dots",
            "go to work",
            "at dot com",
            "send it to user at dot com",
            "hit the dot go button",
            "see a red dot c on the chart",
            "section two dot one of the doc",
            "version two of the roadmap",
            "v two dot com",
            "notes dot in the folder",
            "look dot at that",
            "file dot to send",
        ];
        for trap in prose_traps {
            assert_eq!(normalize_developer_tokens(trap), trap, "{trap}");
        }
    }
}
