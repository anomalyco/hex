//! Strips vocabulary prompt or hotword-list echoes emitted by Whisper or
//! Qwen3-ASR on silence, noise, or clip boundaries without dropping genuine
//! speech.

use crate::transcription::cjk_spacing::{is_han, join_pieces};
use crate::transcription::subtitle_credits::token_count;

const WRAPPER_PREFIXES: &[&str] = &[
    "vocabulary",
    "glossary",
    "hotwords",
    "hotword list",
    "terms",
    "keywords",
    "context",
    "prompt",
    "词汇",
    "詞彙",
    "词表",
    "詞表",
    "热词列表",
    "熱詞列表",
    "热词",
    "熱詞",
];

pub(crate) fn normalize_spoken(text: &str) -> String {
    text.split_whitespace()
        .filter_map(|word| {
            let word = word.trim_matches(|c: char| {
                c.is_ascii_punctuation()
                    || matches!(
                        c,
                        '，' | '。' | '？' | '！' | '；' | '：' | '、' | '[' | ']' | '【' | '】'
                    )
            });
            if word.is_empty() {
                return None;
            }
            let word = word.to_ascii_lowercase();
            Some(match word.as_str() {
                "zero" => "0".into(),
                "one" => "1".into(),
                "two" => "2".into(),
                "three" => "3".into(),
                "four" => "4".into(),
                "five" => "5".into(),
                "six" => "6".into(),
                "seven" => "7".into(),
                "eight" => "8".into(),
                "nine" => "9".into(),
                _ => word,
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_separator(c: char) -> bool {
    matches!(c, ',' | ';' | '\n' | '，' | '；' | '、')
}

fn normalize_chunk(text: &str) -> String {
    normalize_spoken(&text.replace(is_separator, " "))
}

fn strip_wrapper_prefix(text: &str) -> Option<&str> {
    let trimmed = text.trim_start();
    for prefix in WRAPPER_PREFIXES {
        if let Some(rest) = trimmed
            .get(..prefix.len())
            .filter(|h| h.eq_ignore_ascii_case(prefix))
            .and_then(|_| trimmed.get(prefix.len()..))
            && let Some(after) = rest.trim_start().strip_prefix([':', '：'])
        {
            return Some(after.trim_start());
        }
    }
    None
}

fn matches_slice(candidate: &str, spaceless_han: bool, slice: &[String]) -> bool {
    candidate == slice.join(" ") || (spaceless_han && candidate == slice.concat())
}

fn is_echo(text: &str, terms: &[String]) -> bool {
    if terms.is_empty() {
        return false;
    }
    let wrapped = strip_wrapper_prefix(text);
    let candidate = normalize_chunk(wrapped.unwrap_or(text));
    if candidate.is_empty() {
        return false;
    }
    if terms.len() == 1 {
        let single = &terms[0];
        return (wrapped.is_some() && candidate == *single) || is_repeated_term(&candidate, single);
    }
    let spaceless_han = !candidate.contains(' ') && candidate.chars().any(is_han);
    if matches_slice(&candidate, spaceless_han, terms) {
        return true;
    }
    if terms.len() >= 3 {
        for len in 2..terms.len() {
            if matches_slice(&candidate, spaceless_han, &terms[..len])
                || matches_slice(&candidate, spaceless_han, &terms[terms.len() - len..])
            {
                return true;
            }
        }
        for len in 3..terms.len() {
            for start in 1..=terms.len() - len {
                if matches_slice(&candidate, spaceless_han, &terms[start..start + len]) {
                    return true;
                }
            }
        }
    }
    false
}

fn is_repeated_term(candidate: &str, single: &str) -> bool {
    if single.is_empty() || candidate.len() <= single.len() {
        return false;
    }
    let (mut rest, mut count) = (candidate, 0usize);
    while let Some(after) = rest.strip_prefix(single) {
        count += 1;
        if after.is_empty() {
            return count >= 2;
        }
        match after.strip_prefix(' ') {
            Some(next) => rest = next,
            None if single.chars().all(is_han) => rest = after,
            None => return false,
        }
    }
    false
}

fn strip_edge_echo_clauses(text: &str, terms: &[String]) -> Option<(String, usize, usize)> {
    let clauses = split_sentence_clauses(text);
    if clauses.len() < 2 {
        return None;
    }
    let (mut lead, mut lead_toks, mut tail, mut tail_toks) = (0, 0, clauses.len(), 0);
    while lead < clauses.len() && is_echo(clauses[lead], terms) {
        lead_toks += token_count(clauses[lead]);
        lead += 1;
    }
    while tail > lead && is_echo(clauses[tail - 1], terms) {
        tail_toks += token_count(clauses[tail - 1]);
        tail -= 1;
    }
    (lead > 0 || tail < clauses.len()).then(|| {
        (
            join_pieces(clauses[lead..tail].iter().copied()),
            lead_toks,
            tail_toks,
        )
    })
}

fn trim_edge_words(words: &mut Vec<transcribe_cpp::Word>, mut lead: usize, mut tail: usize) {
    let mut drop_front = 0;
    while drop_front < words.len() && lead > 0 {
        let t = token_count(&words[drop_front].text);
        if t > lead {
            break;
        }
        lead -= t;
        drop_front += 1;
    }
    words.drain(..drop_front);
    while let Some(last) = words.last() {
        let t = token_count(&last.text);
        if tail == 0 || t > tail {
            break;
        }
        tail -= t;
        words.pop();
    }
}

fn split_sentence_clauses(text: &str) -> Vec<&str> {
    let (mut out, mut start) = (Vec::new(), 0);
    for (index, ch) in text.char_indices() {
        if matches!(ch, '.' | '!' | '?' | '。' | '！' | '？' | '\n') {
            let end = index + ch.len_utf8();
            if text[end..]
                .chars()
                .next()
                .is_none_or(|n| n.is_whitespace() || matches!(ch, '。' | '！' | '？' | '\n'))
            {
                let slice = text[start..end].trim();
                if !slice.is_empty() {
                    out.push(slice);
                }
                start = end;
            }
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

pub(crate) fn drop_prompt_echo(transcript: &mut transcribe_cpp::Transcript, prompt: &str) {
    let terms: Vec<String> = prompt
        .split(is_separator)
        .map(normalize_chunk)
        .filter(|h| !h.is_empty())
        .collect();
    drop_terms_echo(transcript, &terms);
}

#[cfg(test)]
pub(crate) fn drop_vocabulary_echo(
    transcript: &mut transcribe_cpp::Transcript,
    vocabulary: &[String],
) {
    let terms: Vec<String> = vocabulary
        .iter()
        .map(|t| normalize_chunk(t))
        .filter(|t| !t.is_empty())
        .collect();
    drop_terms_echo(transcript, &terms);
}

fn drop_terms_echo(transcript: &mut transcribe_cpp::Transcript, terms: &[String]) {
    if terms.is_empty() {
        return;
    }
    if transcript.segments.is_empty() {
        if is_echo(&transcript.text, terms) {
            transcript.text.clear();
            transcript.words.clear();
        } else if let Some((stripped, lead, tail)) =
            strip_edge_echo_clauses(&transcript.text, terms)
        {
            transcript.text = stripped;
            if transcript.text.is_empty() {
                transcript.words.clear();
            } else {
                trim_edge_words(&mut transcript.words, lead, tail);
            }
        }
        return;
    }
    let changed = transcript.segments.iter().any(|s| is_echo(&s.text, terms))
        || transcript
            .segments
            .first()
            .is_some_and(|s| strip_edge_echo_clauses(&s.text, terms).is_some())
        || transcript
            .segments
            .last()
            .is_some_and(|s| strip_edge_echo_clauses(&s.text, terms).is_some());
    if !changed {
        if let Some((stripped, _, _)) = strip_edge_echo_clauses(&transcript.text, terms) {
            transcript.text = stripped;
        }
        return;
    }
    let words = std::mem::take(&mut transcript.words);
    let mut kept: Vec<_> = std::mem::take(&mut transcript.segments)
        .into_iter()
        .filter(|s| !is_echo(&s.text, terms))
        .map(|s| {
            let first = (s.first_word.max(0) as usize).min(words.len());
            let last = (first + s.n_words.max(0) as usize).min(words.len());
            (s, words[first..last].to_vec())
        })
        .collect();
    let last_idx = kept.len().saturating_sub(1);
    for idx in [0, last_idx] {
        if let Some((seg, seg_words)) = kept.get_mut(idx)
            && let Some((stripped, lead, tail)) = strip_edge_echo_clauses(&seg.text, terms)
        {
            seg.text = stripped;
            trim_edge_words(seg_words, lead, tail);
        }
        if last_idx == 0 {
            break;
        }
    }
    kept.retain(|(seg, _)| !seg.text.is_empty());
    for (i, (mut seg, seg_words)) in kept.into_iter().enumerate() {
        seg.first_word = transcript.words.len() as i32;
        seg.n_words = seg_words.len() as i32;
        transcript.words.extend(seg_words.into_iter().map(|mut w| {
            w.seg_index = i as i32;
            w
        }));
        transcript.segments.push(seg);
    }
    transcript.text = join_pieces(transcript.segments.iter().map(|s| s.text.as_str()));
}
