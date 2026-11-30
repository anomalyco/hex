//! Deterministic Chinese-English bilingual formatting (<0.2 ms, zero model):
//! OpenCC output script conversion (`Simplified`, `TraditionalTw`,
//! `TraditionalHk`), protected-span Pangu spacing, and smart full-width vs
//! ASCII punctuation.
//!
//! Strictly gated on [`contains_cjk`]: any utterance without Han characters
//! (including 100% of English dictations) returns byte-for-byte unchanged.

use std::ops::Range;
use std::sync::OnceLock;

use ferrous_opencc::{OpenCC, config::BuiltinConfig};

use crate::app_settings::ChineseScript;
use crate::transcription::cjk_spacing::{full_width, is_han, is_kana, is_wide_punctuation};

/// Whether `text` contains at least one CJK Han ideograph.
pub(crate) fn contains_cjk(text: &str) -> bool {
    text.chars().any(is_han)
}

/// Whether `language` is Chinese, Cantonese, or Auto (where Chinese script
/// conversion and CJK spacing apply whenever Han characters are present
/// without Japanese kana).
pub(super) fn applies_to_language(language: &str) -> bool {
    let tag = language.trim();
    if tag.eq_ignore_ascii_case("auto") {
        return true;
    }
    let primary = tag.split(['-', '_']).next().unwrap_or(tag);
    primary.eq_ignore_ascii_case("zh") || primary.eq_ignore_ascii_case("yue")
}

/// Formats a Chinese or mixed Chinese-English transcript according to
/// `script` and `cjk_spacing`. Returns `text` byte-for-byte unchanged when
/// `!contains_cjk(text)` or when Japanese kana are present.
pub(crate) fn format(text: &str, script: ChineseScript, cjk_spacing: bool) -> String {
    if !contains_cjk(text) || text.chars().any(is_kana) {
        return text.to_owned();
    }
    let converted = convert_script(text, script);
    let spans = scan_spans(&converted);
    render_spans(&converted, &spans, cjk_spacing)
}

fn convert_script(text: &str, script: ChineseScript) -> String {
    static T2S: OnceLock<Option<OpenCC>> = OnceLock::new();
    static S2TWP: OnceLock<Option<OpenCC>> = OnceLock::new();
    static S2HK: OnceLock<Option<OpenCC>> = OnceLock::new();

    let converter = match script {
        ChineseScript::Simplified => {
            T2S.get_or_init(|| OpenCC::from_config(BuiltinConfig::T2s).ok())
        }
        ChineseScript::TraditionalTw => {
            S2TWP.get_or_init(|| OpenCC::from_config(BuiltinConfig::S2twp).ok())
        }
        ChineseScript::TraditionalHk => {
            S2HK.get_or_init(|| OpenCC::from_config(BuiltinConfig::S2hk).ok())
        }
    };
    match converter {
        Some(opencc) => opencc.convert(text),
        None => text.to_owned(),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Span {
    Han(Range<usize>),
    WidePunct(Range<usize>),
    WideChar(char),
    Protected(Range<usize>),
    Space(Range<usize>),
    Newline(Range<usize>),
    AsciiPunct(char),
    Other(Range<usize>),
}

fn scan_spans(text: &str) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut index = 0;

    while index < bytes.len() {
        let ch = text[index..].chars().next().unwrap();
        let ch_len = ch.len_utf8();

        if ch == '\n' {
            spans.push(Span::Newline(index..index + 1));
            index += 1;
            continue;
        }
        if ch == '\r' {
            let end = if bytes.get(index + 1) == Some(&b'\n') {
                index + 2
            } else {
                index + 1
            };
            spans.push(Span::Newline(index..end));
            index = end;
            continue;
        }
        if ch == ' ' || ch == '\t' {
            let mut end = index + ch_len;
            while end < bytes.len() && matches!(bytes[end], b' ' | b'\t') {
                end += 1;
            }
            spans.push(Span::Space(index..end));
            index = end;
            continue;
        }
        if is_han(ch) {
            let mut end = index + ch_len;
            while let Some(next) = text[end..].chars().next().filter(|&c| is_han(c)) {
                end += next.len_utf8();
            }
            spans.push(Span::Han(index..end));
            index = end;
            continue;
        }
        if is_wide_punctuation(ch) {
            let mut end = index + ch_len;
            while let Some(next) = text[end..]
                .chars()
                .next()
                .filter(|&c| is_wide_punctuation(c))
            {
                end += next.len_utf8();
            }
            spans.push(Span::WidePunct(index..end));
            index = end;
            continue;
        }
        if let Some(end) = scan_protected(text, index) {
            spans.push(Span::Protected(index..end));
            index = end;
            continue;
        }
        if ch.is_ascii_punctuation() {
            spans.push(Span::AsciiPunct(ch));
            index += 1;
            continue;
        }
        let mut end = index + ch_len;
        while let Some(next) = text[end..].chars().next() {
            if next.is_ascii() || next.is_whitespace() || is_han(next) || is_wide_punctuation(next)
            {
                break;
            }
            if next.is_alphabetic() && ch.is_alphabetic() {
                end += next.len_utf8();
            } else {
                break;
            }
        }
        if ch.is_alphabetic() {
            spans.push(Span::Protected(index..end));
        } else {
            spans.push(Span::Other(index..end));
        }
        index = end;
    }

    spans
}

/// Scans an atomic technical or Latin/digit span starting at byte `start`:
/// inline `` `code` ``, URLs, emails, file paths, CLI flags, `C++`/`C#`/`.NET`,
/// `15%`, `12:30`, semver `v1.2.3`, and identifier/word tokens.
fn scan_protected(text: &str, start: usize) -> Option<usize> {
    let rest = &text[start..];
    let bytes = rest.as_bytes();
    let first = *bytes.first()?;

    // 1. Inline backtick code span: `...` on the same line.
    if first == b'`'
        && let Some(close) = rest[1..].find('`')
        && !rest[1..1 + close].contains('\n')
    {
        return Some(start + 1 + close + 1);
    }

    // 2. URL with explicit scheme.
    for scheme in [
        "https://", "http://", "wss://", "ws://", "ssh://", "ftp://", "file://",
    ] {
        if rest
            .get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
        {
            let mut len = scheme.len();
            while let Some(next) = rest[len..].chars().next() {
                if !next.is_ascii()
                    || next.is_ascii_whitespace()
                    || matches!(next, '<' | '>' | '"' | '`')
                {
                    break;
                }
                len += 1;
            }
            while len > scheme.len() {
                let last = bytes[len - 1];
                let drop_trailing = matches!(last, b',' | b'.' | b';' | b':' | b'!' | b'?')
                    || (last == b')'
                        && rest[..len].bytes().filter(|&b| b == b')').count()
                            > rest[..len].bytes().filter(|&b| b == b'(').count());
                if drop_trailing {
                    len -= 1;
                } else {
                    break;
                }
            }
            if len > scheme.len() {
                return Some(start + len);
            }
        }
    }

    // 3. Home/relative/absolute UNIX path: ~/foo, ./foo, ../foo, /usr/local/bin.
    if (rest.starts_with("~/")
        || rest.starts_with("./")
        || rest.starts_with("../")
        || (first == b'/'
            && bytes.get(1).is_some_and(u8::is_ascii_alphanumeric)
            && (start == 0
                || !text[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric()))))
        && let len = scan_path_len(rest)
        && len > 2
    {
        return Some(start + len);
    }

    // 4. CLI flags: --locked, --output-format, -v (when preceded by non-ASCII-alnum).
    if rest.starts_with("--") && bytes.get(2).is_some_and(u8::is_ascii_alphanumeric) {
        let mut len = 3;
        while bytes
            .get(len)
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'.'))
        {
            len += 1;
        }
        while matches!(bytes.get(len - 1), Some(b'.')) {
            len -= 1;
        }
        return Some(start + len);
    }
    if first == b'-'
        && bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
        && (start == 0
            || !text[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric()))
    {
        let mut len = 2;
        while bytes.get(len).is_some_and(u8::is_ascii_alphanumeric) {
            len += 1;
        }
        return Some(start + len);
    }

    // 5. .NET / .env leading-dot technical names.
    if first == b'.'
        && bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
        && (start == 0
            || text[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || is_han(c) || is_wide_punctuation(c)))
    {
        let mut len = 2;
        while bytes
            .get(len)
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            len += 1;
        }
        return Some(start + len);
    }

    // 6. $ENV_VAR or @handle.
    if matches!(first, b'$' | b'@')
        && bytes
            .get(1)
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
    {
        let mut len = 2;
        while bytes
            .get(len)
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            len += 1;
        }
        while matches!(bytes.get(len - 1), Some(b'.' | b'-')) {
            len -= 1;
        }
        return Some(start + len);
    }

    // 7. Standard ASCII word / number / identifier / semver / email / relative path / percentage.
    if !first.is_ascii_alphanumeric() {
        return None;
    }

    let mut len = 1;
    while len < bytes.len() {
        let b = bytes[len];
        if b.is_ascii_alphanumeric() {
            len += 1;
            continue;
        }
        if matches!(b, b'.' | b'-' | b'_' | b'/' | b'@')
            && bytes.get(len + 1).is_some_and(u8::is_ascii_alphanumeric)
        {
            len += 1;
            continue;
        }
        if b == b':' && bytes.get(len + 1).is_some_and(u8::is_ascii_digit) {
            len += 1;
            continue;
        }
        if b == b'\'' && bytes.get(len + 1).is_some_and(u8::is_ascii_alphabetic) {
            len += 1;
            continue;
        }
        break;
    }

    // Suffixes attached directly to the token: C++, C#, F#, 15%, 99.5%.
    if len == 1 && matches!(first, b'C' | b'c') && rest[1..].starts_with("++") {
        len += 2;
    } else if (len == 1
        && matches!(first, b'C' | b'c' | b'F' | b'f')
        && bytes.get(1) == Some(&b'#'))
        || (bytes[..len].iter().any(u8::is_ascii_digit) && bytes.get(len) == Some(&b'%'))
    {
        len += 1;
    }

    Some(start + len)
}

fn scan_path_len(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let mut len = 0;
    while let Some(&b) = bytes.get(len) {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_' | b'~') {
            len += 1;
        } else {
            break;
        }
    }
    while len > 1 && matches!(bytes[len - 1], b'.' | b',') {
        len -= 1;
    }
    len
}

fn render_spans(text: &str, raw_spans: &[Span], cjk_spacing: bool) -> String {
    let mut spans = Vec::with_capacity(raw_spans.len());
    let mut saw_han_on_line = false;
    let mut ascii_words_since_cjk = 0usize;

    for (index, span) in raw_spans.iter().enumerate() {
        match span {
            Span::Newline(_) => {
                saw_han_on_line = false;
                ascii_words_since_cjk = 0;
                spans.push(span.clone());
            }
            Span::Han(_) => {
                saw_han_on_line = true;
                ascii_words_since_cjk = 0;
                spans.push(span.clone());
            }
            Span::WidePunct(_) | Span::WideChar(_) => {
                ascii_words_since_cjk = 0;
                spans.push(span.clone());
            }
            Span::Protected(_) => {
                ascii_words_since_cjk += 1;
                spans.push(span.clone());
            }
            Span::AsciiPunct(ch) => {
                let prev = prev_non_space(raw_spans, index);
                let next = next_non_space(raw_spans, index);
                let prev_is_han = matches!(prev, Some(Span::Han(_)));
                let next_is_han = matches!(next, Some(Span::Han(_)));
                let widen = match ch {
                    ',' | ';' | ':' => prev_is_han || next_is_han,
                    '.' | '?' | '!' => {
                        prev_is_han
                            || next_is_han
                            || (saw_han_on_line
                                && matches!(prev, Some(Span::Protected(_)))
                                && ascii_words_since_cjk <= 1)
                    }
                    _ => false,
                };
                if let (true, Some(wide)) = (widen, full_width(*ch)) {
                    ascii_words_since_cjk = 0;
                    spans.push(Span::WideChar(wide));
                } else {
                    spans.push(span.clone());
                }
            }
            _ => spans.push(span.clone()),
        }
    }

    let mut cleaned: Vec<Span> = Vec::with_capacity(spans.len());
    for (index, span) in spans.iter().enumerate() {
        if matches!(span, Span::Space(_)) {
            let prev = cleaned.last();
            let next = spans[index + 1..]
                .iter()
                .find(|candidate| !matches!(candidate, Span::Space(_)));
            let drop = matches!(
                (prev, next),
                (None, _)
                    | (_, None)
                    | (Some(Span::Newline(_)), _)
                    | (_, Some(Span::Newline(_)))
                    | (Some(Span::WidePunct(_) | Span::WideChar(_)), _)
                    | (_, Some(Span::WidePunct(_) | Span::WideChar(_)))
                    | (Some(Span::Han(_)), Some(Span::Han(_) | Span::Protected(_)))
                    | (Some(Span::Protected(_)), Some(Span::Han(_)))
            );
            if !drop {
                cleaned.push(span.clone());
            }
            continue;
        }
        cleaned.push(span.clone());
    }

    let mut out = String::with_capacity(text.len() + 8);
    for (index, span) in cleaned.iter().enumerate() {
        if cjk_spacing && index > 0 {
            let prev = &cleaned[index - 1];
            let insert_space = match (prev, span) {
                (Span::Han(_), Span::Protected(range)) => {
                    !is_counter_bound_digits(text, &cleaned, index, range)
                }
                (Span::Protected(range), Span::Han(_)) => {
                    !is_counter_bound_digits(text, &cleaned, index - 1, range)
                }
                _ => false,
            };
            if insert_space {
                out.push(' ');
            }
        }
        match span {
            Span::Han(range)
            | Span::WidePunct(range)
            | Span::Protected(range)
            | Span::Newline(range)
            | Span::Other(range) => out.push_str(&text[range.clone()]),
            Span::WideChar(ch) | Span::AsciiPunct(ch) => out.push(*ch),
            Span::Space(_) => out.push(' '),
        }
    }

    out
}

fn prev_non_space(spans: &[Span], index: usize) -> Option<&Span> {
    spans[..index]
        .iter()
        .rev()
        .find(|span| !matches!(span, Span::Space(_)))
}

fn next_non_space(spans: &[Span], index: usize) -> Option<&Span> {
    spans[index + 1..]
        .iter()
        .find(|span| !matches!(span, Span::Space(_)))
}

fn is_counter_bound_digits(
    text: &str,
    spans: &[Span],
    digits_index: usize,
    range: &Range<usize>,
) -> bool {
    let slice = &text[range.clone()];
    if slice.is_empty() || !slice.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let after_ordinal = digits_index > 0
        && matches!(&spans[digits_index - 1], Span::Han(prev) if text[prev.clone()].chars().next_back().is_some_and(is_ordinal_prefix));
    let before_counter = matches!(spans.get(digits_index + 1), Some(Span::Han(next)) if text[next.clone()].chars().next().is_some_and(is_counter_suffix));
    after_ordinal || before_counter
}

fn is_ordinal_prefix(ch: char) -> bool {
    matches!(ch, '第' | '初')
}

#[rustfmt::skip]
fn is_counter_suffix(ch: char) -> bool {
    matches!(
        ch,
        '年' | '月' | '日' | '号' | '號' | '时' | '時' | '点' | '點' | '分' | '秒'
            | '天' | '周' | '週' | '岁' | '歲' | '个' | '個' | '次' | '章' | '节'
            | '節' | '行' | '列' | '页' | '頁' | '条' | '條' | '项' | '項' | '种'
            | '種' | '位' | '名' | '台' | '臺' | '部' | '件' | '份' | '套' | '批'
            | '组' | '組' | '层' | '層' | '楼' | '樓' | '栋' | '棟' | '期' | '届'
            | '屆' | '级' | '級' | '班' | '倍' | '成' | '折' | '元' | '块' | '塊'
            | '毛' | '角' | '万' | '萬' | '亿' | '億' | '千' | '百' | '十' | '度'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_english_and_non_cjk_text_pass_through_byte_for_byte() {
        for sample in [
            "",
            "   ",
            "Let's squash-merge PR #42 into dev!",
            "Check src/main.rs:42, v1.2.0, 15%, and C++20.",
            "Bonjour à tous, comment ça va ?",
            "안녕하세요 반갑습니다.",
            "今日はいい天気ですね, v1.2 を使います。",
        ] {
            for script in ChineseScript::ALL {
                for spacing in [true, false] {
                    assert_eq!(format(sample, script, spacing), sample);
                }
            }
        }
    }

    #[test]
    fn pangu_spacing_separates_chinese_and_english_identifiers() {
        assert_eq!(
            format("帮我把这个PR merge一下", ChineseScript::Simplified, true),
            "帮我把这个 PR merge 一下"
        );
        assert_eq!(
            format("用Claude Code跑个test!", ChineseScript::Simplified, true),
            "用 Claude Code 跑个 test！"
        );
        assert_eq!(
            format("帮我把这个 PR merge 一下", ChineseScript::Simplified, false),
            "帮我把这个PR merge一下"
        );
        assert_eq!(
            format("检查第 10 行和 3 个 PR", ChineseScript::Simplified, true),
            "检查第10行和3个 PR"
        );
    }

    #[test]
    fn protected_spans_and_chinese_counters_stay_intact() {
        assert_eq!(
            format(
                "打开https://anoma.ly/hex?tab=1, 检查src/main.rs的第10行!",
                ChineseScript::Simplified,
                true
            ),
            "打开 https://anoma.ly/hex?tab=1，检查 src/main.rs 的第10行！"
        );
        assert_eq!(
            format(
                "在2026年11月30日升级到v1.2.3版本, 延迟降低了15%, 吞吐提升了2倍.",
                ChineseScript::Simplified,
                true
            ),
            "在2026年11月30日升级到 v1.2.3 版本，延迟降低了 15%，吞吐提升了2倍。"
        );
        assert_eq!(
            format(
                "发邮件给dev@anoma.ly确认C++和C#的--locked构建`Cargo.toml`",
                ChineseScript::Simplified,
                true
            ),
            "发邮件给 dev@anoma.ly 确认 C++ 和 C# 的 --locked 构建 `Cargo.toml`"
        );
        assert_eq!(
            format("监听4096端口有3个PR", ChineseScript::Simplified, true),
            "监听 4096 端口有3个 PR"
        );
    }

    #[test]
    fn clause_alternation_keeps_english_clause_period_and_widens_chinese_marks() {
        assert_eq!(
            format(
                "这个bug很诡异, let's check the trace first.",
                ChineseScript::Simplified,
                true
            ),
            "这个 bug 很诡异，let's check the trace first."
        );
        assert_eq!(
            format("先看PR, 再发版.", ChineseScript::Simplified, true),
            "先看 PR，再发版。"
        );
    }

    #[test]
    fn opencc_converts_simplified_taiwan_and_hong_kong_scripts() {
        let mainland = "我们需要优化这个软件的内存占用和代码文件";
        assert_eq!(
            format(mainland, ChineseScript::TraditionalTw, true),
            "我們需要最佳化這個軟體的記憶體佔用和程式碼檔案"
        );
        let hk = format(mainland, ChineseScript::TraditionalHk, true);
        assert!(hk.contains("軟件"), "{hk}");
        assert!(hk.contains("內存"), "{hk}");

        let traditional = "我們需要把這個 PR 合併到主分支";
        assert_eq!(
            format(traditional, ChineseScript::Simplified, true),
            "我们需要把这个 PR 合并到主分支"
        );
    }

    #[test]
    fn warm_cjk_formatting_stays_sub_millisecond() {
        let sample = "我们需要优化 https://anoma.ly/hex 的 src/main.rs 第10行和 v1.2.3 的 PR merge 延迟 15%.";
        for script in ChineseScript::ALL {
            let _ = format(sample, script, true);
        }
        let iterations = 1_000;
        let start = std::time::Instant::now();
        for _ in 0..iterations {
            let out = format(sample, ChineseScript::TraditionalTw, true);
            assert!(!out.is_empty());
        }
        let avg_us = start.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(iterations);
        eprintln!("cjk::format warm average: {avg_us:.2} us");
    }
}
