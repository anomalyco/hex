//! Strips vocabulary prompt or hotword-list echoes emitted by Whisper or
//! Qwen3-ASR on silence, noise, or clip boundaries without dropping genuine
//! speech.

use crate::transcription::cjk_spacing::join_pieces;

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
            let word = word.trim_matches(|character: char| {
                character.is_ascii_punctuation()
                    || matches!(
                        character,
                        '，' | '。' | '？' | '！' | '；' | '：' | '、' | '[' | ']' | '【' | '】'
                    )
            });
            if word.is_empty() {
                return None;
            }
            let word = word.to_ascii_lowercase();
            Some(match word.as_str() {
                "zero" => "0".to_string(),
                "one" => "1".to_string(),
                "two" => "2".to_string(),
                "three" => "3".to_string(),
                "four" => "4".to_string(),
                "five" => "5".to_string(),
                "six" => "6".to_string(),
                "seven" => "7".to_string(),
                "eight" => "8".to_string(),
                "nine" => "9".to_string(),
                _ => word,
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_separator(character: char) -> bool {
    matches!(character, ',' | ';' | '\n' | '，' | '；' | '、')
}

fn normalize_chunk(text: &str) -> String {
    normalize_spoken(&text.replace(is_separator, " "))
}

fn strip_wrapper_prefix(text: &str) -> Option<&str> {
    let trimmed = text.trim_start();
    for prefix in WRAPPER_PREFIXES {
        let Some(rest) = trimmed
            .get(..prefix.len())
            .filter(|head| head.eq_ignore_ascii_case(prefix))
            .and_then(|_| trimmed.get(prefix.len()..))
        else {
            continue;
        };
        let rest = rest.trim_start();
        if let Some(after_colon) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('：')) {
            return Some(after_colon.trim_start());
        }
    }
    None
}

/// Whether `text` is solely an echo of `terms` (normalized non-empty list):
/// - For 1 term: never a plain single dictation ("Ottobit."), only a 2+ repeat
///   loop ("Ottobit Ottobit") or a prompt wrapper ("Vocabulary: Ottobit").
/// - For 2+ terms: the whole list, or (when `terms.len() >= 3`) a contiguous
///   prefix/suffix of >=2 terms or interior slice of >=3 terms.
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
        if wrapped.is_some() && candidate == *single {
            return true;
        }
        return is_repeated_term(&candidate, single);
    }
    let full = terms.join(" ");
    if candidate == full {
        return true;
    }
    if terms.len() >= 3 {
        for len in 2..terms.len() {
            if candidate == terms[..len].join(" ")
                || candidate == terms[terms.len() - len..].join(" ")
            {
                return true;
            }
        }
        for len in 3..terms.len() {
            for start in 1..=terms.len() - len {
                if candidate == terms[start..start + len].join(" ") {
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
    let mut rest = candidate;
    let mut count = 0;
    while !rest.is_empty() {
        let Some(after) = rest.strip_prefix(single) else {
            return false;
        };
        count += 1;
        if after.is_empty() {
            return count >= 2;
        }
        let Some(trimmed) = after.strip_prefix(' ') else {
            return false;
        };
        rest = trimmed;
    }
    false
}

/// Strips a leading or trailing sentence-delimited echo clause inside one
/// unsegmented or merged string (e.g. `"Let's ship it. OpenCode, Qwen3, PR."`).
fn strip_edge_echo_clauses(text: &str, terms: &[String]) -> Option<String> {
    let mut clauses = split_sentence_clauses(text);
    if clauses.len() < 2 {
        return None;
    }
    let before = clauses.len();
    while clauses.first().is_some_and(|clause| is_echo(clause, terms)) {
        clauses.remove(0);
    }
    while clauses.last().is_some_and(|clause| is_echo(clause, terms)) {
        clauses.pop();
    }
    (clauses.len() != before).then(|| join_pieces(clauses.iter().copied()))
}

fn split_sentence_clauses(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        if matches!(ch, '.' | '!' | '?' | '。' | '！' | '？' | '\n') {
            let end = index + ch.len_utf8();
            let next_ok = text[end..]
                .chars()
                .next()
                .is_none_or(|next| next.is_whitespace() || matches!(ch, '。' | '！' | '？' | '\n'));
            if next_ok {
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
        .filter(|hint| !hint.is_empty())
        .collect();
    drop_terms_echo(transcript, &terms);
}

pub(crate) fn drop_vocabulary_echo(
    transcript: &mut transcribe_cpp::Transcript,
    vocabulary: &[String],
) {
    let terms: Vec<String> = vocabulary
        .iter()
        .map(|term| normalize_chunk(term))
        .filter(|term| !term.is_empty())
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
        } else if let Some(stripped) = strip_edge_echo_clauses(&transcript.text, terms) {
            transcript.text = stripped;
            if transcript.text.is_empty() {
                transcript.words.clear();
            }
        }
        return;
    }
    let any_segment_echo = transcript
        .segments
        .iter()
        .any(|segment| is_echo(&segment.text, terms));
    if !any_segment_echo {
        if let Some(stripped) = strip_edge_echo_clauses(&transcript.text, terms) {
            transcript.text = stripped;
        }
        return;
    }
    let words = std::mem::take(&mut transcript.words);
    let mut segments = Vec::new();
    for mut segment in std::mem::take(&mut transcript.segments) {
        if is_echo(&segment.text, terms) {
            continue;
        }
        let first = (segment.first_word.max(0) as usize).min(words.len());
        let last = (first + segment.n_words.max(0) as usize).min(words.len());
        segment.first_word = transcript.words.len() as i32;
        let index = segments.len() as i32;
        transcript
            .words
            .extend(words[first..last].iter().cloned().map(|mut word| {
                word.seg_index = index;
                word
            }));
        segments.push(segment);
    }
    transcript.text = join_pieces(segments.iter().map(|segment| segment.text.as_str()));
    transcript.segments = segments;
}
