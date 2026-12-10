//! Delta edits only, after the final surviving set (including safety vetoes).
use super::super::{atoms::Atoms, decode::Action, itn, safety};
use super::{
    Logits,
    config::{Asr, Decode, PairReadout},
};

fn winner(logits: &[f32], floor: f64) -> usize {
    let peak = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let best = logits.iter().position(|&v| v == peak).unwrap_or(0);
    let total: f64 = logits.iter().map(|&v| f64::from(v - peak).exp()).sum();
    if total.recip() >= floor { best } else { 0 }
}

/// CAP_FIRST/LOWER_FIRST change only Unicode scalar zero, never the tail.
/// ALL_CAPS is explicitly a whole-atom transform; code surfaces lock it too.
fn casing(raw: &str, edit: usize) -> String {
    let mut chars = raw.chars();
    let Some(ch) = chars.next() else {
        return String::new();
    };
    match edit {
        1 => ch.to_uppercase().chain(chars).collect(),
        2 => ch.to_lowercase().chain(chars).collect(),
        3 => raw.to_uppercase(),
        _ => raw.to_owned(),
    }
}

fn punctuation(core: &str, sep: &str, edit: usize, next: Option<&str>) -> (String, String) {
    if edit == 0 || next.is_none() && matches!(edit, 7 | 8) {
        return (core.into(), sep.into());
    }
    let end = core
        .trim_end_matches(['"', '\'', '”', '’', ')', ']', '}'])
        .len();
    let bare = core[..end].trim_end_matches([',', '.', '?', '!', ';', ':', '—', '–']);
    let mark = match edit {
        2 => ",",
        3 => ".",
        4 => "?",
        5 => "!",
        6 => ":",
        _ => "",
    };
    let out = format!("{bare}{mark}{}", &core[end..]);
    let mut gap: String = sep
        .chars()
        .filter(|c| !matches!(c, '—' | '–' | '-'))
        .collect();
    match edit {
        7 => gap = "\n".into(),
        8 => gap = "\n- ".into(),
        _ if gap.is_empty()
            && !sep.is_empty()
            && next.is_some_and(|right| {
                !right.chars().next().is_some_and(super::super::atoms::cjk)
                    && !bare
                        .chars()
                        .next_back()
                        .is_some_and(super::super::atoms::cjk)
            }) =>
        {
            gap.push(' ')
        }
        _ => {}
    }
    (out, gap)
}

fn starts_uppercase_letter(word: &str) -> bool {
    word.trim_start_matches(['"', '\'', '(', '[', '{', '\u{201c}', '\u{2018}', '\u{00ab}'])
        .chars()
        .next()
        .is_some_and(char::is_uppercase)
}

fn dangling_nonseam_terminal(
    left_raw: &str,
    at_sentence_start: bool,
    right_raw: &str,
    clause_has_wh: bool,
) -> bool {
    let left = itn::norm(left_raw);
    if matches!(left.as_str(), "the" | "an")
        || left_raw == "a"
        || at_sentence_start && left_raw == "A"
    {
        return true;
    }
    if clause_has_wh {
        return false;
    }
    let is_preposition = matches!(
        left.as_str(),
        "about"
            | "against"
            | "among"
            | "at"
            | "between"
            | "by"
            | "despite"
            | "during"
            | "for"
            | "from"
            | "in"
            | "into"
            | "of"
            | "on"
            | "onto"
            | "through"
            | "to"
            | "toward"
            | "towards"
            | "under"
            | "upon"
            | "via"
            | "with"
            | "within"
            | "without"
    );
    let right = itn::norm(right_raw).replace('’', "'");
    let is_auxiliary = matches!(
        right.as_str(),
        "am" | "is"
            | "are"
            | "was"
            | "were"
            | "be"
            | "isn't"
            | "aren't"
            | "wasn't"
            | "weren't"
            | "do"
            | "does"
            | "did"
            | "don't"
            | "doesn't"
            | "didn't"
            | "have"
            | "has"
            | "had"
            | "haven't"
            | "hasn't"
            | "hadn't"
            | "can"
            | "can't"
            | "cannot"
            | "could"
            | "couldn't"
            | "should"
            | "shouldn't"
            | "would"
            | "wouldn't"
            | "will"
            | "won't"
            | "shall"
            | "may"
            | "might"
            | "must"
    );
    is_preposition && is_auxiliary
}

pub(super) fn render(
    atoms: &Atoms<'_>,
    logits: &[Logits],
    actions: &[Action],
    spans: &[usize],
    pair: &PairReadout,
    decode: Decode,
    asr: Asr,
) -> String {
    let kept: Vec<usize> = actions
        .iter()
        .enumerate()
        .filter_map(|(i, a)| (!a.is_delete()).then_some(i))
        .collect();
    let mut out = atoms.leading.to_owned();
    let mut prev_ended_sentence = true;
    let mut prev_ended_prose_sentence = true;
    let mut clause_has_wh = false;
    let mut prev_survivor_end: Option<usize> = None;
    let mut m = 0;
    while m < kept.len() {
        let start = kept[m];
        let mut i = start;
        let mut core = atoms.items[i].core.to_owned();
        let mut consumed = 1;
        // Closed grammar ITN consumes only an intact BIO run of surviving atoms.
        if decode.use_itn && spans[i] % 2 == 1 {
            let mut end = i + 1;
            while end < actions.len() && spans[end] == spans[i] + 1 {
                end += 1;
            }
            let kind = [
                itn::Kind::Number,
                itn::Kind::Email,
                itn::Kind::Url,
                itn::Kind::Code,
                itn::Kind::Unit,
            ][(spans[i] - 1) / 2];
            let words: Vec<_> = atoms.items[i..end].iter().map(|a| a.core).collect();
            let prev_word = prev_survivor_end.map(|p| atoms.items[p].core);
            let next_after_span = kept.get(m + (end - i)).map(|&j| atoms.items[j].core);
            if actions[i..end].iter().all(|a| !a.is_delete())
                && let Some(formatted) =
                    itn::format_with_context(kind, &words, prev_word, next_after_span)
            {
                core = formatted;
                consumed = end - i;
                i = end - 1;
            }
        }
        if atoms.items[start..=i].iter().any(|a| {
            matches!(
                itn::norm(a.core).as_str(),
                "what" | "which" | "who" | "whom" | "where" | "whatever" | "whichever"
            )
        }) {
            clause_has_wh = true;
        }
        let atom = atoms.items[i];
        let next = kept.get(m + consumed).copied();
        let next_core = next.map(|j| atoms.items[j].core);
        let right = next.unwrap_or(actions.len());
        let seam = right > i + 1;
        let mut features = [0f32; 131];
        features[..64].copy_from_slice(&logits[i].left);
        if let Some(j) = next {
            features[64..128].copy_from_slice(&logits[j].right);
        }
        features[128] = u8::from(seam) as f32;
        features[129] = u8::from(
            atom.core.ends_with(',')
                || atom.trailing_sep.contains(['—', '–'])
                || atom.trailing_sep.contains("--"),
        ) as f32;
        features[130] = u8::from(atoms.items[i + 1..right].iter().any(|a| {
            a.core
                .trim_end_matches(['\"', '\'', '”', '’', ')', ']', '}'])
                .ends_with(['.', '?', '!'])
        })) as f32;
        let mut scores: Vec<f32> = pair
            .weight
            .iter()
            .zip(&pair.bias)
            .map(|(w, b)| b + w.iter().zip(features).map(|(w, x)| w * x).sum::<f32>())
            .collect();
        let raw_punct = atom
            .core
            .trim_end_matches(['"', '\'', '”', '’', ')', ']', '}'])
            .ends_with([',', '.', '?', '!', ';', ':'])
            || atom.trailing_sep.contains(['—', '–'])
            || atom.trailing_sep.contains("--");
        for (edit, score) in scores.iter_mut().enumerate().skip(1) {
            let allowed = if asr.punctuated() {
                (seam || raw_punct) && matches!(edit, 1..=4)
            } else {
                seam || !raw_punct && matches!(edit, 2..=4)
            };
            if !allowed || next.is_none() && matches!(edit, 7 | 8) {
                *score = f32::NEG_INFINITY;
            }
        }
        let locked = safety::surface_locked(&core)
            || atoms.items[start..=i]
                .iter()
                .any(|a| safety::surface_locked(a.core));
        let mut punct = if locked {
            0
        } else {
            winner(
                &scores,
                if asr.punctuated() && !seam {
                    f64::from(decode.min_nonseam_punct_edit_prob)
                } else {
                    decode.min_punct_edit_prob
                },
            )
        };
        if !seam
            && !raw_punct
            && matches!(punct, 3 | 4)
            && next_core.is_some_and(|right_core| {
                dangling_nonseam_terminal(atom.core, prev_ended_sentence, right_core, clause_has_wh)
            })
        {
            punct = 0;
        }
        let case = if safety::case_locked(&core)
            || atoms.items[start..=i]
                .iter()
                .any(|a| safety::case_locked(a.core))
        {
            0
        } else {
            let mut edit = winner(&logits[start].case, decode.min_case_edit_prob);
            let preserves_lower =
                crate::dictation::english_casing::preserves_lowercase_sentence_start(
                    &core, next_core,
                );
            if (!prev_ended_sentence || preserves_lower) && edit == 1 {
                edit = 0;
            }
            let deleted_from = prev_survivor_end.map_or(0, |p| p + 1);
            if prev_ended_prose_sentence
                && deleted_from < start
                && edit != 3
                && !preserves_lower
                && atoms.items[deleted_from..start]
                    .iter()
                    .any(|a| starts_uppercase_letter(a.core))
            {
                edit = 1;
            }
            edit
        };
        let core = casing(&core, case);
        let trailing = if next.is_none() && seam {
            atoms.items.last().unwrap().trailing_sep
        } else {
            atom.trailing_sep
        };
        let (core, sep) = punctuation(&core, trailing, punct, next_core);
        let ended_newline = sep.contains('\n');
        let stem = core.trim_end_matches(['"', '\'', '”', '’', ')', ']', '}', '\u{00bb}']);
        prev_ended_prose_sentence =
            ended_newline || stem.ends_with(['.', '?', '!', '。', '？', '！']);
        prev_ended_sentence = prev_ended_prose_sentence || stem.ends_with([':', '：']);
        if prev_ended_sentence {
            clause_has_wh = false;
        }
        prev_survivor_end = Some(i);
        out.push_str(&core);
        out.push_str(&sep);
        m += consumed;
    }
    if decode.use_itn {
        super::super::clock::format_text(&out)
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scalar_zero_edits_preserve_internal_capitals_and_quotes() {
        assert_eq!(casing("useState", 1), "UseState");
        assert_eq!(casing("IPhone", 2), "iPhone");
        assert_eq!(casing("“hello”", 1), "“hello”");
        assert_eq!(punctuation("can,”", " ", 1, Some("ship")).0, "can”");
        assert_eq!(
            punctuation("So", "—", 1, Some("the")),
            ("So".into(), " ".into())
        );
    }
}
