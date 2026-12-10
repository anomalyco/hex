//! Lossless schema-2 rendering for offline comparison, with closed-grammar ITN.
use super::decode::{Case, Decode, Span, Tag};
use super::itn::format_with_context;

const TRAILING: &[char] = &[',', '.', '?', '!', ';', ':'];

/// A kept word rewritten by the case and punctuation heads.
fn recased(word: &str, tag: Tag) -> String {
    let core = word.trim_end_matches(TRAILING);
    let mut out = match tag.case {
        Case::Keep => core.to_owned(),
        Case::Lower => core.to_lowercase(),
        Case::Upper => core.to_uppercase(),
        Case::Title => {
            let mut chars = core.chars();
            match chars.next() {
                Some(first) => first
                    .to_uppercase()
                    .chain(chars.as_str().to_lowercase().chars())
                    .collect(),
                None => String::new(),
            }
        }
    };
    out.push_str(tag.punct.text());
    out
}

/// Model-only ablation: closed-grammar ITN and explicit head edits, with
/// no guards, stutter collapse, seam repair, or punctuation rescue.
pub(super) fn render_pure(raw: &str, tags: &[Tag], decode: &Decode) -> String {
    let words: Vec<_> = raw.split_whitespace().collect();
    if words.is_empty() {
        return raw.to_owned();
    }
    let offsets: Vec<_> = words
        .iter()
        .map(|word| {
            let start = word.as_ptr() as usize - raw.as_ptr() as usize;
            start..start + word.len()
        })
        .collect();
    let mut pieces = Vec::new();
    let mut tails = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if tags[i].action.is_delete() {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        let formatted = if decode.use_itn
            && let Span::Begin(kind) = tags[i].span
        {
            while end < tags.len() && tags[end].span == Span::Inside(kind) {
                end += 1;
            }
            if tags[i..end].iter().all(|tag| !tag.action.is_delete()) {
                let prev = (0..i)
                    .rev()
                    .find(|&p| !tags[p].action.is_delete())
                    .map(|p| words[p]);
                let next = (end..tags.len())
                    .find(|&n| !tags[n].action.is_delete())
                    .map(|n| words[n]);
                format_with_context(kind, &words[i..end], prev, next)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(piece) = formatted {
            pieces.push(piece);
        } else {
            end = i + 1;
            pieces.push(
                if decode.apply_case_punct && !super::safety::case_locked(words[i]) {
                    recased(words[i], tags[i])
                } else {
                    words[i].to_owned()
                },
            );
        }
        tails.push(end - 1);
        i = end;
    }
    if pieces.is_empty() {
        return raw.to_owned();
    }
    let mut out = raw[..offsets[0].start].to_owned();
    for (at, (piece, &tail)) in pieces.iter().zip(&tails).enumerate() {
        out.push_str(piece);
        // Preserve the left survivor's original separator at interior gaps;
        // preserve the input's trailing whitespace at the end of the line.
        if at + 1 == pieces.len() {
            out.push_str(&raw[offsets.last().unwrap().end..]);
        } else {
            out.push_str(&raw[offsets[tail].end..offsets[tail + 1].start]);
        }
    }
    super::clock::format_text(&out)
}
