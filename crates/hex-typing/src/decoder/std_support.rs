//! `std`-enabled sidecar loaders, full-sentence streaming decoder (with causal `t-1` retroactive
//! revision + `.hxnm` state stepping), and prefix next-word prediction helper.

use super::{
    BeamScratch, DecodeReplacement, DecoderPolicy, HxnmInterpolator, KeyLayout, LanguageModel,
    PolicyMode, TapPoint, WordDecodeContext, contraction_continuation_tail_en, decide_word,
    next_word_suggestions, resolve_context_choice,
};
use crate::hxkg::Hxkg;
use crate::hxnm::{HXNM_VOCAB, HxnmState};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::string::String;
use std::vec::Vec;

/// Optional sidecar tables (`.valid`, `.capitals`, `never-suggest.tsv`).
#[derive(Default)]
pub struct Sidecars {
    pub valid_words: HashSet<String>,
    pub capitals_pct: HashMap<String, u8>,
    pub never_suggest_words: HashSet<String>,
    pub never_suggest_ids: HashSet<u32>,
}

impl Sidecars {
    pub fn load_valid_file(&mut self, path: &Path) -> std::io::Result<()> {
        let content = std::fs::read_to_string(path)?;
        for line in content.lines() {
            let trimmed = line.trim_end_matches('\r');
            if trimmed.is_empty() {
                continue;
            }
            let word = trimmed.split('\t').next().unwrap_or(trimmed);
            if !word.is_empty() {
                self.valid_words.insert(word.to_lowercase());
            }
        }
        Ok(())
    }

    pub fn load_capitals_file(&mut self, path: &Path) -> std::io::Result<()> {
        let content = std::fs::read_to_string(path)?;
        for line in content.lines() {
            let trimmed = line.trim_end_matches('\r');
            if let Some((w, pct_s)) = trimmed.split_once('\t')
                && let Ok(pct) = pct_s.trim().parse::<u8>()
            {
                self.capitals_pct.insert(w.to_lowercase(), pct);
            }
        }
        Ok(())
    }

    pub fn load_never_suggest_file<M: LanguageModel>(
        &mut self,
        model: &M,
        path: &Path,
    ) -> std::io::Result<()> {
        let content = std::fs::read_to_string(path)?;
        let lang = model.language();
        for line in content.lines() {
            let s = line.trim();
            if s.is_empty() || s.starts_with('#') {
                continue;
            }
            let mut parts = s.split('\t');
            let Some(scope) = parts.next() else {
                continue;
            };
            let _kind = parts.next();
            let Some(term) = parts.next().or(_kind) else {
                continue;
            };
            if scope == lang || scope == "*" {
                let low = term.to_lowercase();
                if !low.contains(' ')
                    && let Some(wid) = model.lookup_word(&low)
                {
                    self.never_suggest_ids.insert(wid);
                }
                self.never_suggest_words.insert(low);
            }
        }
        Ok(())
    }

    pub fn discover_for_model<M: LanguageModel>(
        model: &M,
        model_path: &Path,
        explicit_valid: Option<&Path>,
    ) -> Self {
        let mut out = Self::default();
        let lang = model.language();
        if let Some(vp) = explicit_valid {
            let _ = out.load_valid_file(vp);
        } else if let Some(dir) = model_path.parent() {
            let cand = dir.join(format!("{lang}.valid"));
            if cand.is_file() {
                let _ = out.load_valid_file(&cand);
            }
        }
        if let Some(dir) = model_path.parent() {
            let cap_cand = dir.join(format!("{lang}.capitals"));
            if cap_cand.is_file() {
                let _ = out.load_capitals_file(&cap_cand);
            }
            let ns_cand = dir.join("never-suggest.tsv");
            if ns_cand.is_file() {
                let _ = out.load_never_suggest_file(model, &ns_cand);
            } else if let Some(grand) = dir.parent().and_then(Path::parent) {
                let alt = grand.join("ios/HEXShared/FullKeyboard/never-suggest.tsv");
                if alt.is_file() {
                    let _ = out.load_never_suggest_file(model, &alt);
                }
            }
        }
        out
    }

    #[inline]
    pub fn is_valid(&self, lower: &str) -> bool {
        self.valid_words.contains(lower) || self.capitals_pct.contains_key(lower)
    }

    #[inline]
    pub fn is_blocked_id(&self, word_id: u32) -> bool {
        self.never_suggest_ids.contains(&word_id)
    }

    #[inline]
    pub fn is_proper_noun(&self, lower: &str) -> bool {
        self.capitals_pct.get(lower).copied().unwrap_or(0) >= 80
    }
}

fn word_id_to_string<M: LanguageModel>(model: &M, wid: u32) -> Option<String> {
    let mut buf = [0u8; 256];
    let n = model.word_bytes(wid, &mut buf)?;
    core::str::from_utf8(&buf[..n]).ok().map(String::from)
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len() + 2);
    for c in first.to_uppercase() {
        out.push(c);
    }
    out.push_str(chars.as_str());
    out
}

fn apply_word_case(
    typed: &str,
    cand: &str,
    lang: &str,
    starts_sentence: bool,
    sidecars: &Sidecars,
) -> String {
    let low = cand.to_lowercase();
    if lang == "en" && (low == "i" || low.starts_with("i'")) {
        let mut out = String::from("I");
        out.push_str(&cand[1..]);
        return out;
    }
    let typed_first_upper = typed.chars().next().is_some_and(char::is_uppercase);
    let typed_mid_i =
        !starts_sentence && typed.starts_with("I'") && typed[2..].chars().all(char::is_lowercase);
    if typed_first_upper && !typed_mid_i && !cand.chars().skip(1).any(char::is_uppercase) {
        return capitalize_first(cand);
    }
    if cand == low && sidecars.capitals_pct.get(&low).copied().unwrap_or(0) >= 95 {
        return capitalize_first(cand);
    }
    String::from(cand)
}

fn split_trailing_prose_punct(tok: &str) -> (&str, &str) {
    if tok.len() < 2
        || tok.contains("://")
        || tok.contains('/')
        || tok.contains('@')
        || tok.contains('_')
    {
        return (tok, "");
    }
    let bytes = tok.as_bytes();
    let last = bytes[bytes.len() - 1];
    if matches!(last, b',' | b';' | b'!' | b'?') {
        let head = &tok[..tok.len() - 1];
        if head
            .chars()
            .all(|c| c.is_alphabetic() || c == '\'' || c == '\u{2019}')
        {
            return (head, &tok[tok.len() - 1..]);
        }
    } else if last == b'.' {
        let head = &tok[..tok.len() - 1];
        if !head.is_empty()
            && !head.contains('.')
            && head
                .chars()
                .all(|c| c.is_alphabetic() || c == '\'' || c == '\u{2019}')
        {
            return (head, ".");
        }
    }
    (tok, "")
}

struct CommittedToken {
    rendered: String,
    punct: String,
    typed_raw: String,
    typed_lower: String,
    prev2_lower: Option<String>,
    prev1_lower: Option<String>,
    started_sentence: bool,
    revisable: bool,
    hxnm_state_before: Option<HxnmState>,
}

fn step_hxnm_word<M: LanguageModel>(
    model: &M,
    interp: &HxnmInterpolator<'_>,
    prev_state: &HxnmState,
    word_lower: &str,
) -> HxnmState {
    let mut next = HxnmState::zeroed();
    if let Some(wid) = model.lookup_word(word_lower)
        && (wid as usize) < HXNM_VOCAB
    {
        interp.model.step(prev_state, wid, &mut next);
    } else {
        interp
            .model
            .step_oov_bytes(prev_state, word_lower.as_bytes(), &mut next);
    }
    next
}

/// Decode a whitespace-tokenized sentence with spatial beam, missed-space splits, structural guards,
/// optional `.hxnm` state tracking, and causal `t-1` two-sided context revision.
#[allow(clippy::too_many_arguments)]
pub fn decode_sentence<M: LanguageModel>(
    model: &M,
    layout: &KeyLayout,
    hxkg: Option<&Hxkg<'_>>,
    hxnm: Option<&HxnmInterpolator<'_>>,
    policy: &DecoderPolicy,
    sidecars: &Sidecars,
    scratch: &mut BeamScratch,
    sentence: &str,
    char_points: Option<&[TapPoint]>,
) -> String {
    let trimmed = sentence.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let chars_vec: Vec<char> = sentence.chars().collect();
    let has_points = char_points.is_some_and(|pts| pts.len() == chars_vec.len());

    let mut raw_spans: Vec<(&str, usize, usize)> = Vec::new();
    let mut char_pos = 0usize;
    let mut byte_pos = 0usize;
    while byte_pos < sentence.len() {
        let rest = &sentence[byte_pos..];
        let ws_bytes: usize = rest
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(char::len_utf8)
            .sum();
        let ws_chars = rest[..ws_bytes].chars().count();
        byte_pos += ws_bytes;
        char_pos += ws_chars;
        if byte_pos >= sentence.len() {
            break;
        }
        let rem = &sentence[byte_pos..];
        let tok_bytes: usize = rem
            .chars()
            .take_while(|c| !c.is_whitespace())
            .map(char::len_utf8)
            .sum();
        let tok_chars = rem[..tok_bytes].chars().count();
        raw_spans.push((
            &sentence[byte_pos..byte_pos + tok_bytes],
            char_pos,
            tok_chars,
        ));
        byte_pos += tok_bytes;
        char_pos += tok_chars;
    }

    let mut hxnm_state = HxnmState::zeroed();
    if let Some(interp) = hxnm
        && interp.lambda > 0.0
    {
        interp.model.init_state(&mut hxnm_state);
        if model.sentence_start_id() == Some(0) {
            let init = hxnm_state;
            interp.model.step(&init, 0, &mut hxnm_state);
        }
    }

    let allow_word = |wid: u32| !sidecars.is_blocked_id(wid);
    let mut committed: Vec<CommittedToken> = Vec::with_capacity(raw_spans.len() + 4);
    let mut prev2_lower: Option<String> = None;
    let mut prev1_lower: Option<String> = None;
    let mut starts_sentence = true;

    for (raw_full, c_start, c_len) in raw_spans {
        let (core_tok, trailing_punct) = split_trailing_prose_punct(raw_full);
        let core_char_len = core_tok.chars().count();
        let tok_taps = if has_points && core_char_len <= c_len {
            char_points.map(|pts| &pts[c_start..c_start + core_char_len])
        } else {
            None
        };

        let typed_low = core_tok.replace('\u{2019}', "'").to_lowercase();
        if sidecars.never_suggest_words.contains(&typed_low) {
            committed.push(CommittedToken {
                rendered: String::from(core_tok),
                punct: String::from(trailing_punct),
                typed_raw: String::from(core_tok),
                typed_lower: typed_low.clone(),
                prev2_lower: prev2_lower.clone(),
                prev1_lower: prev1_lower.clone(),
                started_sentence: starts_sentence,
                revisable: false,
                hxnm_state_before: None,
            });
            prev2_lower = prev1_lower.take();
            prev1_lower = Some(typed_low);
            starts_sentence = matches!(trailing_punct, "." | "!" | "?");
            continue;
        }

        let right_proper = core_tok
            .char_indices()
            .skip(1)
            .find(|&(_, c)| c.is_uppercase())
            .is_some_and(|(idx, _)| sidecars.is_proper_noun(&core_tok[idx..].to_lowercase()));

        let prev2_id = prev2_lower.as_deref().and_then(|w| model.lookup_word(w));
        let prev1_id = prev1_lower.as_deref().and_then(|w| model.lookup_word(w));
        let state_snapshot = hxnm.filter(|i| i.lambda > 0.0).map(|_| hxnm_state);
        let hxnm_ctx = hxnm
            .filter(|i| i.lambda > 0.0)
            .map(|interp| (interp, &hxnm_state.query));

        let ctx = WordDecodeContext {
            prev2_id,
            prev1_id,
            prev2_str: prev2_lower.as_deref(),
            prev1_str: prev1_lower.as_deref(),
            starts_sentence,
            literal_is_valid: sidecars.is_valid(&typed_low),
            right_shift_is_proper_noun: right_proper,
            hxnm: hxnm_ctx,
        };

        let dec = decide_word(
            model,
            layout,
            hxkg,
            policy,
            scratch,
            core_tok,
            tok_taps,
            &ctx,
            &allow_word,
        );

        let mut produced_words: Vec<(String, bool)> = Vec::with_capacity(2);
        match dec.replacement {
            DecodeReplacement::None => {
                let cased = if dec.skipped.is_some() {
                    String::from(core_tok)
                } else {
                    apply_word_case(
                        core_tok,
                        core_tok,
                        model.language(),
                        starts_sentence,
                        sidecars,
                    )
                };
                let can_revise = dec.skipped.is_none()
                    && !core_tok.contains('\'')
                    && !core_tok.contains('\u{2019}');
                produced_words.push((cased, can_revise));
            }
            DecodeReplacement::Static(s) => {
                let cased =
                    apply_word_case(core_tok, s, model.language(), starts_sentence, sidecars);
                let can_revise = matches!(typed_low.as_str(), "theyre" | "youre");
                produced_words.push((cased, can_revise));
            }
            DecodeReplacement::Word(wid) => {
                let raw_w = word_id_to_string(model, wid).unwrap_or_else(|| String::from(core_tok));
                let cased = apply_word_case(
                    core_tok,
                    &raw_w,
                    model.language(),
                    starts_sentence,
                    sidecars,
                );
                produced_words.push((cased, false));
            }
            DecodeReplacement::Split {
                left_id,
                right_id,
                preserve_right_capital,
            } => {
                let lw = word_id_to_string(model, left_id).unwrap_or_default();
                let rw = word_id_to_string(model, right_id).unwrap_or_default();
                let left_cased =
                    apply_word_case(core_tok, &lw, model.language(), starts_sentence, sidecars);
                let right_cased = if preserve_right_capital {
                    capitalize_first(&rw)
                } else {
                    apply_word_case(&rw, &rw, model.language(), false, sidecars)
                };
                produced_words.push((left_cased, false));
                produced_words.push((right_cased, false));
            }
        }

        // Causal `t-1` retroactive revision using the first produced word of `t`.
        if let Some(first_curr) = produced_words.first()
            && let Some(prev_item) = committed.last_mut()
            && prev_item.revisable
            && prev_item.punct.is_empty()
        {
            let next_low = first_curr.0.replace('\u{2019}', "'").to_lowercase();
            let prev_hx = hxnm
                .filter(|i| i.lambda > 0.0)
                .zip(prev_item.hxnm_state_before.as_ref())
                .map(|(interp, st)| (interp, &st.query));
            if let Some(rev) = resolve_context_choice(
                model,
                prev_hx,
                policy,
                &prev_item.typed_lower,
                prev_item.prev2_lower.as_deref(),
                prev_item.prev1_lower.as_deref(),
                Some(&next_low),
                prev_item.started_sentence,
            ) {
                let rev_cased = apply_word_case(
                    &prev_item.typed_raw,
                    rev,
                    model.language(),
                    prev_item.started_sentence,
                    sidecars,
                );
                prev_item.rendered = rev_cased;
                prev1_lower = Some(rev.to_lowercase());
                if let (Some(interp), Some(st_before)) = (
                    hxnm.filter(|i| i.lambda > 0.0),
                    prev_item.hxnm_state_before.as_ref(),
                ) {
                    hxnm_state = step_hxnm_word(model, interp, st_before, &rev.to_lowercase());
                }
            }
        }

        let last_idx = produced_words.len() - 1;
        for (idx, (w_str, can_rev)) in produced_words.into_iter().enumerate() {
            let p_str = if idx == last_idx {
                String::from(trailing_punct)
            } else {
                String::new()
            };
            let w_low = w_str.replace('\u{2019}', "'").to_lowercase();
            let snap = if idx == 0 { state_snapshot } else { None };
            committed.push(CommittedToken {
                rendered: w_str,
                punct: p_str,
                typed_raw: String::from(core_tok),
                typed_lower: typed_low.clone(),
                prev2_lower: prev2_lower.clone(),
                prev1_lower: prev1_lower.clone(),
                started_sentence: starts_sentence && idx == 0,
                revisable: can_rev && idx == 0,
                hxnm_state_before: snap,
            });
            if let Some(interp) = hxnm
                && interp.lambda > 0.0
            {
                hxnm_state = step_hxnm_word(model, interp, &hxnm_state, &w_low);
            }
            prev2_lower = prev1_lower.take();
            prev1_lower = Some(w_low);
        }

        if matches!(trailing_punct, "." | "!" | "?") {
            starts_sentence = true;
            prev2_lower = None;
            prev1_lower = None;
            if let Some(interp) = hxnm
                && interp.lambda > 0.0
            {
                interp.model.init_state(&mut hxnm_state);
                if model.sentence_start_id() == Some(0) {
                    let init = hxnm_state;
                    interp.model.step(&init, 0, &mut hxnm_state);
                }
            }
        } else {
            starts_sentence = false;
        }
    }

    // End-of-sentence `t-1` check (e.g. sentence-final `chilly to -> chilly too`).
    if policy.mode == PolicyMode::H1
        && committed.len() >= 2
        && let Some(last) = committed.last_mut()
        && last.revisable
        && last.typed_lower == "to"
        && matches!(
            last.prev1_lower.as_deref(),
            Some(
                "chilly"
                    | "cold"
                    | "warm"
                    | "tired"
                    | "hungry"
                    | "excited"
                    | "happy"
                    | "invited"
                    | "coming"
            )
        )
    {
        last.rendered = apply_word_case(
            &last.typed_raw,
            "too",
            model.language(),
            last.started_sentence,
            sidecars,
        );
    }

    let mut out = String::with_capacity(sentence.len() + 8);
    for (i, item) in committed.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&item.rendered);
        out.push_str(&item.punct);
    }
    out
}

/// Predict top-`limit` next-word strings after `before_prefix` (matching mobile suggestion strip).
pub fn predict_next_words_for_prefix<M: LanguageModel>(
    model: &M,
    hxnm: Option<&HxnmInterpolator<'_>>,
    policy: &DecoderPolicy,
    sidecars: &Sidecars,
    before_prefix: &str,
    limit: usize,
) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }
    let mut text = String::from(before_prefix);
    if let Some(last) = text.chars().last()
        && (last.is_alphabetic() || last == '\'' || last == '\u{2019}')
    {
        text.push(' ');
    }
    let stripped = text.trim_end_matches([' ', '\t']);
    let trimmed_quotes = stripped.trim_end_matches(['"', '\'', '\u{2019}', '\u{201d}', ')', ']']);
    let starts_sent = stripped.is_empty()
        || stripped.ends_with('\n')
        || trimmed_quotes.ends_with('.')
        || trimmed_quotes.ends_with('!')
        || trimmed_quotes.ends_with('?');

    let raw_candidates: Vec<String> = if starts_sent {
        if model.language() == "en" {
            vec![String::from("I"), String::from("the"), String::from("I'm")]
        } else {
            Vec::new()
        }
    } else if !text.ends_with(char::is_whitespace) {
        return Vec::new();
    } else {
        let body = &text[..text.len() - text.chars().last().map_or(0, char::len_utf8)];
        if let Some(last_body) = body.chars().last()
            && matches!(
                last_body,
                ',' | ';' | ':' | ')' | '"' | '\'' | '\u{201d}' | '\u{2019}' | '\u{2014}'
            )
        {
            if model.language() == "en" {
                vec![String::from("I"), String::from("but"), String::from("and")]
            } else {
                Vec::new()
            }
        } else {
            // Extract trailing alphabetic/apostrophe word and verify boundary safety.
            let mut end_idx = body.len();
            while end_idx > 0 {
                let ch = body[..end_idx].chars().last().unwrap();
                if ch.is_whitespace() {
                    end_idx -= ch.len_utf8();
                } else {
                    break;
                }
            }
            let mut start_idx = end_idx;
            while start_idx > 0 {
                let ch = body[..start_idx].chars().last().unwrap();
                if ch.is_alphabetic() || ch == '\'' || ch == '\u{2019}' {
                    start_idx -= ch.len_utf8();
                } else {
                    break;
                }
            }
            if start_idx == end_idx {
                return Vec::new();
            }
            if start_idx > 0 {
                let prev_ch = body[..start_idx].chars().last().unwrap();
                if matches!(prev_ch, '@' | '/' | '.' | '#' | '_' | '-' | ':')
                    || prev_ch.is_ascii_digit()
                {
                    return Vec::new();
                }
            }
            let prev_tok = body[start_idx..end_idx]
                .replace('\u{2019}', "'")
                .to_lowercase();

            // Extract optional `prev2` word for trigram / `.hxnm` context.
            let words: Vec<String> = body[..end_idx]
                .split_whitespace()
                .map(|t| {
                    t.trim_matches(|c: char| !c.is_alphabetic() && c != '\'' && c != '\u{2019}')
                        .replace('\u{2019}', "'")
                        .to_lowercase()
                })
                .filter(|s| !s.is_empty())
                .collect();
            let prev2_tok = (words.len() >= 2).then(|| words[words.len() - 2].as_str());

            let mut hx_state = HxnmState::zeroed();
            let hx_ctx = if let Some(interp) = hxnm
                && interp.lambda > 0.0
            {
                interp.model.init_state(&mut hx_state);
                if model.sentence_start_id() == Some(0) {
                    let init = hx_state;
                    interp.model.step(&init, 0, &mut hx_state);
                }
                for w in &words {
                    hx_state = step_hxnm_word(model, interp, &hx_state, w);
                }
                Some((interp, &hx_state.query))
            } else {
                None
            };

            let p1_id = model.lookup_word(&prev_tok);
            let p2_id = prev2_tok.and_then(|s| model.lookup_word(s));
            let mut ids = [0u32; 8];
            let mut n_ids = if p1_id.is_some() || hx_ctx.is_some() {
                next_word_suggestions(model, p2_id, p1_id, hx_ctx, 8, &mut ids)
            } else {
                0
            };

            // H1 contraction continuation fallback when `.hextm` v3 has 0 outgoing contraction pairs.
            if n_ids == 0
                && policy.mode == PolicyMode::H1
                && model.language() == "en"
                && let Some(tail) = contraction_continuation_tail_en(&prev_tok)
                && let Some(tail_id) = model.lookup_word(tail)
            {
                n_ids = next_word_suggestions(model, p1_id, Some(tail_id), hx_ctx, 8, &mut ids);
            }

            let mut cands: Vec<String> = Vec::with_capacity(8);
            for &wid in &ids[..n_ids] {
                if sidecars.is_blocked_id(wid) {
                    continue;
                }
                if let Some(w_str) = word_id_to_string(model, wid)
                    && !sidecars.never_suggest_words.contains(&w_str.to_lowercase())
                {
                    cands.push(w_str);
                }
            }
            if model.language() == "en" {
                for cw in ["the", "to", "and", "a", "I", "of"] {
                    let cw_low = cw.to_lowercase();
                    if cw_low != prev_tok && !sidecars.never_suggest_words.contains(&cw_low) {
                        cands.push(String::from(cw));
                    }
                }
            }
            cands
        }
    };

    let mut out: Vec<String> = Vec::with_capacity(limit);
    for w in raw_candidates {
        let shown = if starts_sent {
            capitalize_first(&w)
        } else {
            apply_word_case(&w, &w, model.language(), false, sidecars)
        };
        if !out
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&shown))
        {
            out.push(shown);
        }
        if out.len() >= limit {
            break;
        }
    }
    out
}
