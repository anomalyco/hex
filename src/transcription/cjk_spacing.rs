//! Chinese and Japanese text written without spaces. Nemotron 3.5 ASR
//! spells each Han character as its own word piece, so its Chinese comes out
//! as `甚 至 出 现` with `, ` between clauses (#3120). The spaces between two
//! Han or kana characters, and around full-width punctuation, are dropped,
//! and a half-width `, ? ! ; :` (or a `.` ending a sentence) right after a
//! Han character becomes full-width. A space between Chinese and a Latin
//! word or a number is kept, and so is every space in Korean, which writes
//! spaces between words.

use crate::transcription::engine::Partial;

/// `text` with the spaces Chinese and Japanese do not write removed.
pub(crate) fn tidy(text: &str) -> String {
    if !text.chars().any(is_spaceless) {
        return text.to_string();
    }
    // Japanese writes 、 rather than ，, so a text with kana keeps its marks.
    let widen = !text.chars().any(is_kana);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let character = chars[index];
        if character.is_whitespace() {
            let end = chars[index..]
                .iter()
                .position(|character| !character.is_whitespace())
                .map_or(chars.len(), |offset| index + offset);
            let before = out.chars().next_back();
            let after = chars.get(end).copied();
            if !drops_space(before, after, widen) {
                out.extend(&chars[index..end]);
            }
            index = end;
            continue;
        }
        let after_han = out.chars().next_back().is_some_and(is_han);
        // A `.` between two characters is a decimal point or a name.
        let next = chars.get(index + 1).copied();
        let joined = character == '.' && next.is_some_and(|next| !next.is_whitespace());
        match full_width(character) {
            Some(wide) if widen && after_han && !joined => out.push(wide),
            _ => out.push(character),
        }
        index += 1;
    }
    out
}

/// Joins non-empty trimmed transcript pieces: single ASCII spaces between
/// spaced scripts, and no space between adjacent spaceless CJK characters or
/// around full-width punctuation.
pub(crate) fn join_pieces<'a>(pieces: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for piece in pieces {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        if let (Some(before), Some(after)) = (out.chars().next_back(), piece.chars().next())
            && !((is_spaceless(before) && is_spaceless(after))
                || is_wide_punctuation(before)
                || is_wide_punctuation(after))
        {
            out.push(' ');
        }
        out.push_str(piece);
    }
    out
}

/// A live partial with [`tidy`] applied, keeping `stable` a prefix that
/// only grows: a space it ends with after a Han or kana character waits for
/// the text that follows before it is kept or dropped.
pub(crate) fn tidy_partial(partial: Partial) -> Partial {
    let cjk = |text: &str| text.chars().any(is_spaceless);
    if !cjk(&partial.stable) && !cjk(&partial.tentative) {
        return partial;
    }
    let mut stable = tidy(&partial.stable);
    let trimmed = stable.trim_end_matches(char::is_whitespace);
    if trimmed.chars().next_back().is_some_and(is_spaceless) {
        let kept = trimmed.len();
        stable.truncate(kept);
    }
    let whole = tidy(&format!("{}{}", partial.stable, partial.tentative));
    let tentative = match whole.strip_prefix(&stable) {
        Some(rest) => rest.to_string(),
        None => tidy(&partial.tentative),
    };
    Partial { stable, tentative }
}

fn drops_space(before: Option<char>, after: Option<char>, widen: bool) -> bool {
    let (Some(before), Some(after)) = (before, after) else {
        return false;
    };
    (is_spaceless(before) && is_spaceless(after))
        || is_wide_punctuation(before)
        || is_wide_punctuation(after)
        // `情况 , 然后`: the mark joins the Han character and widens.
        || (widen && is_han(before) && full_width(after).is_some())
}

/// Spacing decision when joining `first` right after `previous` across CJK
/// characters or full-width punctuation; `None` when neither character triggers
/// a CJK rule so the caller's Latin rule decides.
pub(crate) fn cjk_join_space(previous: char, first: char, cjk_spacing: bool) -> Option<bool> {
    if is_wide_punctuation(previous)
        || is_wide_punctuation(first)
        || (is_spaceless(previous) && is_spaceless(first))
    {
        return Some(false);
    }
    if (is_han(previous) && first.is_ascii_alphanumeric())
        || (previous.is_ascii_alphanumeric() && is_han(first))
    {
        return Some(cjk_spacing);
    }
    None
}

/// A character Chinese or Japanese text sets without spaces around it.
pub(crate) fn is_spaceless(character: char) -> bool {
    is_han(character) || is_kana(character) || is_wide_punctuation(character)
}

/// Any East Asian script character (Han, Kana, or Hangul), used when breaking
/// mixed CJK and Latin identifier runs.
pub(crate) fn is_cjk_script(character: char) -> bool {
    is_han(character) || is_kana(character) || is_hangul(character)
}

pub(crate) fn is_han(character: char) -> bool {
    matches!(character,
        '\u{3400}'..='\u{4dbf}' // CJK Extension A
        | '\u{4e00}'..='\u{9fff}' // CJK Unified Ideographs
        | '\u{f900}'..='\u{faff}' // CJK Compatibility Ideographs
        | '\u{20000}'..='\u{2fa1f}' // CJK Extensions B and later
    )
}

pub(crate) fn is_kana(character: char) -> bool {
    matches!(character, '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}')
}

pub(crate) fn is_hangul(character: char) -> bool {
    matches!(character,
        '\u{1100}'..='\u{11ff}'
        | '\u{3130}'..='\u{318f}'
        | '\u{ac00}'..='\u{d7af}'
    )
}

/// CJK and full-width punctuation such as 。，、？！：；「」（）.
pub(crate) fn is_wide_punctuation(character: char) -> bool {
    matches!(character,
        '\u{3000}'..='\u{303f}'
        | '\u{ff01}'..='\u{ff0f}'
        | '\u{ff1a}'..='\u{ff20}'
        | '\u{ff3b}'..='\u{ff40}'
        | '\u{ff5b}'..='\u{ff65}'
    )
}

/// The full-width form Chinese writes for a half-width mark.
pub(crate) fn full_width(character: char) -> Option<char> {
    Some(match character {
        ',' => '，',
        '?' => '？',
        '!' => '！',
        ';' => '；',
        ':' => '：',
        '.' => '。',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_loses_the_spaces_between_its_characters() {
        // #3120: Qwen's asr_zh.wav sample through Nemotron 3.5 ASR.
        assert_eq!(
            tidy("甚 至 出 现 交 易 几 乎 停 制 的 情 况。"),
            "甚至出现交易几乎停制的情况。"
        );
    }

    #[test]
    fn chinese_clauses_get_full_width_marks() {
        assert_eq!(tidy("我 们 走 吧, 好 吗? 好!"), "我们走吧，好吗？好！");
        assert_eq!(tidy("时 间: 3 点"), "时间：3 点");
        assert_eq!(tidy("情 况 . 然 后"), "情况。然后");
    }

    #[test]
    fn latin_words_and_numbers_keep_their_spaces() {
        assert_eq!(tidy("我 用 Hex 写 代 码"), "我用 Hex 写代码");
        assert_eq!(tidy("版 本 3.5 很 好"), "版本 3.5 很好");
        assert_eq!(
            tidy("Hello, world. Use v3.5 now!"),
            "Hello, world. Use v3.5 now!"
        );
        assert_eq!(tidy("Hex 很 好, ok"), "Hex 很好，ok");
    }

    #[test]
    fn korean_keeps_its_word_spaces() {
        assert_eq!(tidy("안녕하세요 반갑습니다."), "안녕하세요 반갑습니다.");
    }

    #[test]
    fn japanese_loses_its_spaces_and_keeps_its_marks() {
        assert_eq!(
            tidy("今 日 は いい 天 気 です ね, 本 当 に"),
            "今日はいい天気ですね, 本当に"
        );
        assert_eq!(tidy("東 京 へ 行 き ま す 。"), "東京へ行きます。");
    }

    #[test]
    fn join_pieces_omits_spaces_only_between_spaceless_cjk_pieces() {
        assert_eq!(
            join_pieces(["First chunk.", "Second chunk."]),
            "First chunk. Second chunk."
        );
        assert_eq!(
            join_pieces(["帮我把这个功能", "合并到主分支"]),
            "帮我把这个功能合并到主分支"
        );
        assert_eq!(
            join_pieces(["帮我把这个", "PR merge 一下"]),
            "帮我把这个 PR merge 一下"
        );
        assert_eq!(
            join_pieces(["你好。", "Let's ship it."]),
            "你好。Let's ship it."
        );
    }

    #[test]
    fn a_live_partial_keeps_its_stable_prefix_growing() {
        let tidy = |stable: &str, tentative: &str| {
            tidy_partial(Partial {
                stable: stable.into(),
                tentative: tentative.into(),
            })
        };
        let first = tidy("甚 至 ", "出 现");
        assert_eq!(first.stable, "甚至");
        assert_eq!(first.tentative, "出现");
        let second = tidy("甚 至 出 现 ", "交 易");
        assert!(second.stable.starts_with(&first.stable));
        assert_eq!(second.stable, "甚至出现");
        assert_eq!(second.tentative, "交易");
        let english = tidy("hello there ", "world");
        assert_eq!(english.stable, "hello there ");
        assert_eq!(english.tentative, "world");
    }
}
