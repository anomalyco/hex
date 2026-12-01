//! Rolling-chunk seam deduplication and echo token helpers for meeting
//! transcripts, including CJK character/word overlap matching.

use super::{ECHO_SIMILARITY, SEAM_ANCHOR_MS, SEAM_MAX_WORDS, TranscriptSegment};
use crate::transcription::cjk_spacing::{is_cjk_script, is_wide_punctuation};

const SEAM_MAX_CJK_UNITS: usize = 24;

/// A word both chunks heard inside their overlap, at nearly the same time,
/// closest to the overlap's middle: the earlier chunk keeps it and the words
/// before it, the later chunk supplies what follows.
pub(super) fn seam_anchor(
    previous: &[TranscriptSegment],
    incoming: &[TranscriptSegment],
    overlap_start_ms: u64,
    overlap_ms: u64,
) -> Option<(usize, usize)> {
    let start = overlap_start_ms as i64;
    let end = start + overlap_ms as i64;
    let middle = start + overlap_ms as i64 / 2;
    let in_overlap = |word: &TranscriptSegment| word.start_ms >= start && word.start_ms < end;
    let mut best: Option<(i64, usize, usize)> = None;
    for (kept, old) in previous
        .iter()
        .enumerate()
        .filter(|(_, word)| in_overlap(word))
    {
        let old_text = normalize_word(&old.text);
        if old_text.is_empty() {
            continue;
        }
        for (skipped, new) in incoming
            .iter()
            .enumerate()
            .filter(|(_, word)| in_overlap(word))
        {
            if (old.start_ms - new.start_ms).abs() <= SEAM_ANCHOR_MS
                && normalize_word(&new.text) == old_text
            {
                let distance = (old.start_ms - middle).abs();
                if best.is_none_or(|(best, _, _)| distance < best) {
                    best = Some((distance, kept + 1, skipped + 1));
                }
            }
        }
    }
    best.map(|(_, kept, skipped)| (kept, skipped))
}

/// Removes words (or CJK character/word units) at the start of `next` that
/// repeat the end of `previous`.
pub(super) fn strip_repeated_prefix(previous: &str, next: &str) -> String {
    if previous.chars().any(is_cjk_script) || next.chars().any(is_cjk_script) {
        return strip_repeated_cjk_prefix(previous, next);
    }
    let previous_words = previous
        .split_whitespace()
        .map(normalize_word)
        .collect::<Vec<_>>();
    let next_words = next.split_whitespace().collect::<Vec<_>>();
    let normalized_next = next_words
        .iter()
        .map(|word| normalize_word(word))
        .collect::<Vec<_>>();
    next_words[repeated_prefix(&previous_words, &normalized_next)..].join(" ")
}

fn strip_repeated_cjk_prefix(previous: &str, next: &str) -> String {
    let prev_units = cjk_units(previous);
    let next_units = cjk_units(next);
    let longest = prev_units
        .len()
        .min(next_units.len())
        .min(SEAM_MAX_CJK_UNITS);
    let matched = (2..=longest)
        .rev()
        .find(|&count| {
            prev_units[prev_units.len() - count..]
                .iter()
                .map(|(_, token, _)| token)
                .eq(next_units[..count].iter().map(|(_, token, _)| token))
        })
        .unwrap_or(0);
    if matched == 0 {
        return next.trim().to_string();
    }
    if matched >= next_units.len() {
        return String::new();
    }
    let last_removed_end = next_units[matched - 1].2;
    next[last_removed_end..]
        .trim_start_matches(|ch: char| {
            ch.is_whitespace() || ch.is_ascii_punctuation() || is_wide_punctuation(ch)
        })
        .to_string()
}

/// Splits mixed CJK + Latin text into `(byte_start, normalized_unit, byte_end)`
/// where each CJK character is one unit and each non-CJK alphanumeric run is
/// one lowercased unit.
fn cjk_units(text: &str) -> Vec<(usize, String, usize)> {
    let mut out = Vec::new();
    let mut word_start = None;
    for (index, ch) in text.char_indices() {
        if is_cjk_script(ch) {
            if let Some(start) = word_start.take() {
                out.push((start, text[start..index].to_lowercase(), index));
            }
            let end = index + ch.len_utf8();
            out.push((index, ch.to_string(), end));
        } else if ch.is_alphanumeric() {
            word_start.get_or_insert(index);
        } else if let Some(start) = word_start.take() {
            out.push((start, text[start..index].to_lowercase(), index));
        }
    }
    if let Some(start) = word_start {
        out.push((start, text[start..].to_lowercase(), text.len()));
    }
    out
}

pub(super) fn repeated_prefix(previous: &[String], next: &[String]) -> usize {
    let longest = previous.len().min(next.len()).min(SEAM_MAX_WORDS);
    (2..=longest)
        .rev()
        .find(|&count| previous[previous.len() - count..] == next[..count])
        .unwrap_or(0)
}

pub(super) fn normalize_word(word: &str) -> String {
    word.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(super) fn tokens(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub(super) fn tokens_match(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    let left = left.chars().collect::<Vec<_>>();
    let right = right.chars().collect::<Vec<_>>();
    if left.len() < 3 || right.len() < 3 {
        return false;
    }
    let distance = edit_distance(&left, &right);
    1.0 - distance as f32 / left.len().max(right.len()) as f32 >= ECHO_SIMILARITY
}

fn edit_distance(left: &[char], right: &[char]) -> usize {
    let mut previous = (0..=right.len()).collect::<Vec<_>>();
    let mut current = vec![0; right.len() + 1];
    for (row, left_char) in left.iter().enumerate() {
        current[0] = row + 1;
        for (column, right_char) in right.iter().enumerate() {
            let substitution = previous[column] + usize::from(left_char != right_char);
            current[column + 1] = substitution
                .min(previous[column + 1] + 1)
                .min(current[column] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::strip_repeated_prefix;

    #[test]
    fn strips_cjk_and_bilingual_chunk_overlaps_without_injecting_spaces() {
        assert_eq!(
            strip_repeated_prefix("先把这个功能做完", "这个功能做完之后再发版"),
            "之后再发版"
        );
        assert_eq!(
            strip_repeated_prefix("今天我们讨论一下这个 PR 的合并", "这个 PR 的合并时间安排"),
            "时间安排"
        );
        assert_eq!(
            strip_repeated_prefix("we should ship this now", "ship this now to prod"),
            "to prod"
        );
    }
}
