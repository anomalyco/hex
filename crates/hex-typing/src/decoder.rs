//! Shared `no_std` mobile spatial + language-model decoder over `.hextm` v3/v4, optional `.hxkg`
//! anisotropic 2D Gaussians, and optional `.hxnm` v1 int8 CIFG-LSTM log-linear interpolation.

mod beam;
mod context;
mod math_layout;
mod policy;

mod lm;
pub use beam::{BeamScratch, MAX_BEAM, MAX_TAPS, Reading, SplitReading};
pub use context::{contraction_continuation_tail_en, resolve_context_choice};
pub use math_layout::{
    KeyCenter, KeyLayout, MAX_LAYOUT_KEYS, MAX_TAP_CHOICES, SpaceRect, TapPoint,
};
pub use policy::{
    DecoderPolicy, PolicyMode, StructuralClass, StructuralSkipReason,
    check_proper_noun_shift_split, inspect_structural_token, is_builtin_proper_noun_en,
    is_english_shorthand, lookup_unambiguous_en_fix,
};

pub use lm::{HxnmInterpolator, LanguageModel};

use crate::hextm::MAX_WORD_CODES;
use crate::hxkg::Hxkg;
use crate::hxnm::PreWordQuery;
use beam::{calibrated_literal_lm, search_missed_space_splits, search_spatial_range};
use math_layout::ScoredTap;

/// Replacement outcome produced by `decide_word`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeReplacement {
    None,
    Word(u32),
    Split {
        left_id: u32,
        right_id: u32,
        preserve_right_capital: bool,
    },
    Static(&'static str),
}

/// Complete single-word decode decision with top-5 candidate lattice and literal cost.
#[derive(Debug, Clone, Copy)]
pub struct DecodeDecision {
    pub replacement: DecodeReplacement,
    pub literal_cost: f32,
    pub literal_spatial_cost: f32,
    pub readings: [Reading; 5],
    pub reading_count: usize,
    pub best_split: Option<SplitReading>,
    pub skipped: Option<StructuralSkipReason>,
}

impl DecodeDecision {
    const fn empty(skipped: Option<StructuralSkipReason>) -> Self {
        const ZERO_R: Reading = Reading {
            word_id: 0,
            spatial_cost: 0.0,
            lm_cost: 0.0,
            total_cost: 0.0,
        };
        Self {
            replacement: DecodeReplacement::None,
            literal_cost: 0.0,
            literal_spatial_cost: 0.0,
            readings: [ZERO_R; 5],
            reading_count: 0,
            best_split: None,
            skipped,
        }
    }
}

/// Input context for `decide_word` (`0 B` heap).
pub struct WordDecodeContext<'a> {
    pub prev2_id: Option<u32>,
    pub prev1_id: Option<u32>,
    pub prev2_str: Option<&'a str>,
    pub prev1_str: Option<&'a str>,
    pub starts_sentence: bool,
    pub literal_is_valid: bool,
    pub right_shift_is_proper_noun: bool,
    pub hxnm: Option<(&'a HxnmInterpolator<'a>, &'a PreWordQuery)>,
}

impl Default for WordDecodeContext<'_> {
    fn default() -> Self {
        Self {
            prev2_id: None,
            prev1_id: None,
            prev2_str: None,
            prev1_str: None,
            starts_sentence: true,
            literal_is_valid: false,
            right_shift_is_proper_noun: false,
            hxnm: None,
        }
    }
}

#[inline]
fn lowercase_into<'a>(raw: &str, buf: &'a mut [u8; 128]) -> Option<&'a str> {
    let mut pos = 0usize;
    let mut tmp = [0u8; 4];
    for ch in raw.chars() {
        let norm = if ch == '\u{2019}' { '\'' } else { ch };
        for lc in norm.to_lowercase() {
            let s = lc.encode_utf8(&mut tmp);
            if pos + s.len() > buf.len() {
                return None;
            }
            buf[pos..pos + s.len()].copy_from_slice(s.as_bytes());
            pos += s.len();
        }
    }
    core::str::from_utf8(&buf[..pos]).ok()
}

/// Score a single token `raw_token` (with optional 2D `taps`, or center-tap synthesis when `None`).
#[allow(clippy::too_many_arguments)]
pub fn decide_word<M: LanguageModel, F: Fn(u32) -> bool>(
    model: &M,
    layout: &KeyLayout,
    hxkg: Option<&Hxkg<'_>>,
    policy: &DecoderPolicy,
    scratch: &mut BeamScratch,
    raw_token: &str,
    taps: Option<&[TapPoint]>,
    ctx: &WordDecodeContext<'_>,
    allow_word: &F,
) -> DecodeDecision {
    match inspect_structural_token(raw_token, model.language(), policy) {
        StructuralClass::Skip(reason) => return DecodeDecision::empty(Some(reason)),
        StructuralClass::MidWordProperNounShift { split_at } => {
            if let Some((l, r)) = check_proper_noun_shift_split(
                model,
                raw_token,
                split_at,
                ctx.right_shift_is_proper_noun,
            ) && allow_word(l)
                && allow_word(r)
            {
                let mut dec = DecodeDecision::empty(None);
                dec.replacement = DecodeReplacement::Split {
                    left_id: l,
                    right_id: r,
                    preserve_right_capital: true,
                };
                return dec;
            }
            return DecodeDecision::empty(Some(StructuralSkipReason::CamelCase));
        }
        StructuralClass::Normal => {}
    }

    let mut low_buf = [0u8; 128];
    let Some(lower) = lowercase_into(raw_token, &mut low_buf) else {
        return DecodeDecision::empty(Some(StructuralSkipReason::IdentifierOrSymbols));
    };

    // 1. Forward contextual contraction check (`yes id -> yes I'd`, `lets keep -> let's keep`).
    if let Some(choice) = resolve_context_choice(
        model,
        ctx.hxnm,
        policy,
        lower,
        ctx.prev2_str,
        ctx.prev1_str,
        None,
        ctx.starts_sentence,
    ) {
        let mut dec = DecodeDecision::empty(None);
        dec.replacement = DecodeReplacement::Static(choice);
        return dec;
    }

    // 2. Deterministic English contractions & high-frequency QWERTY transpositions (`teh -> the`, `dont -> don't`).
    if model.language() == "en"
        && taps.is_none()
        && let Some(fix) = lookup_unambiguous_en_fix(lower)
    {
        let mut dec = DecodeDecision::empty(None);
        dec.replacement = DecodeReplacement::Static(fix);
        return dec;
    }

    let char_count = lower.chars().count();
    if !(2..=MAX_TAPS).contains(&char_count) {
        if model.language() == "en"
            && lower == "i"
            && let Some(fix) = lookup_unambiguous_en_fix("i")
        {
            let mut dec = DecodeDecision::empty(None);
            dec.replacement = DecodeReplacement::Static(fix);
            return dec;
        }
        return DecodeDecision::empty(None);
    }

    let alpha = model.alphabet();
    let mut letters = [0u8; MAX_WORD_CODES];
    let Some(n) = alpha.encode_str(lower, &mut letters) else {
        return DecodeDecision::empty(None);
    };
    if n != char_count
        || (alpha
            .apostrophe_code()
            .is_some_and(|ap| letters[..n].contains(&ap)))
    {
        return DecodeDecision::empty(None);
    }

    // Synthesize exact key-center taps when 2D coordinates are omitted, or validate explicit taps.
    let mut synth_taps = [TapPoint::new(0.0, 0.0); MAX_TAPS];
    let tap_slice: &[TapPoint] = if let Some(explicit) = taps {
        if explicit.len() != n {
            return DecodeDecision::empty(None);
        }
        explicit
    } else {
        for (i, ch) in lower.chars().enumerate() {
            let Some(pt) = layout.center_of(ch) else {
                return DecodeDecision::empty(None);
            };
            synth_taps[i] = pt;
        }
        &synth_taps[..n]
    };

    let synthesized_centers = taps.is_none();
    for (i, &pt) in tap_slice.iter().enumerate() {
        let Some(mut scored) = ScoredTap::compute(layout, pt, alpha, hxkg, policy.max_tap_cost)
        else {
            return DecodeDecision::empty(None);
        };
        if synthesized_centers {
            scored.space_tap_cost = f32::INFINITY;
        }
        scratch.taps[i] = scored;
    }

    let mut lit_spatial = 0.0f32;
    for (i, &code) in letters[..n].iter().enumerate() {
        let c = scratch.taps[i].costs[usize::from(code)];
        if !c.is_finite() {
            return DecodeDecision::empty(None);
        }
        lit_spatial += c;
    }

    let literal_id = model.lookup_word_codes(&letters[..n]);
    let is_known_word = literal_id.is_some() || ctx.literal_is_valid;
    let lit_lm = calibrated_literal_lm(
        model,
        ctx.hxnm,
        &letters[..n],
        literal_id,
        ctx.literal_is_valid,
        ctx.prev2_id,
        ctx.prev1_id,
        policy,
    );
    let literal_cost = lit_spatial + policy.lm_weight * lit_lm;

    let score_lm = |wid: u32| -> f32 {
        if let Some((interp, q)) = ctx.hxnm
            && let Some(c) = interp.lm_cost(model, ctx.prev2_id, ctx.prev1_id, Some(q), wid)
        {
            return c;
        }
        model
            .classical_cost(ctx.prev2_id, ctx.prev1_id, wid)
            .unwrap_or(policy.unknown_cost)
    };

    let mut raw_spatial = [(0u32, 0.0f32); 8];
    let n_found = search_spatial_range(
        model,
        scratch,
        0,
        n,
        policy.max_edits,
        policy,
        allow_word,
        &mut raw_spatial,
    );

    let mut readings = [Reading {
        word_id: 0,
        spatial_cost: 0.0,
        lm_cost: 0.0,
        total_cost: 0.0,
    }; 5];
    let mut r_count = 0usize;
    for &(wid, sp) in &raw_spatial[..n_found] {
        if Some(wid) == literal_id || r_count >= 5 {
            continue;
        }
        let lm = score_lm(wid);
        let tot = sp + policy.lm_weight * lm;
        if tot < literal_cost {
            readings[r_count] = Reading {
                word_id: wid,
                spatial_cost: sp,
                lm_cost: lm,
                total_cost: tot,
            };
            r_count += 1;
        }
    }
    readings[..r_count].sort_unstable_by(|a, b| {
        a.total_cost
            .total_cmp(&b.total_cost)
            .then_with(|| a.word_id.cmp(&b.word_id))
    });

    let mut split_buf = [SplitReading {
        left_id: 0,
        right_id: 0,
        spatial_cost: 0.0,
        lm_cost: 0.0,
        total_cost: 0.0,
    }; 4];
    let n_splits = if policy.enable_splits && n >= 3 {
        let typed_first_upper = raw_token.chars().next().is_some_and(char::is_uppercase);
        search_missed_space_splits(
            model,
            ctx.hxnm,
            scratch,
            &letters[..n],
            typed_first_upper,
            lit_spatial,
            ctx.prev2_id,
            ctx.prev1_id,
            ctx.prev1_str,
            policy,
            allow_word,
            &mut split_buf,
        )
    } else {
        0
    };
    let best_split = (n_splits > 0 && split_buf[0].total_cost < literal_cost).then(|| split_buf[0]);

    // Compare best single-word reading vs best missed-space split reading.
    let best_word = (r_count > 0).then(|| readings[0]);
    let mut replacement = DecodeReplacement::None;

    let word_beats_split = match (best_word, best_split) {
        (Some(w), Some(s)) => w.total_cost <= s.total_cost,
        (Some(_), None) => true,
        _ => false,
    };

    if word_beats_split && let Some(best) = best_word {
        let mut margin = if is_known_word {
            let lm_gain = lit_lm - best.lm_cost;
            let sp_delta = best.spatial_cost - lit_spatial;
            let has_ctx_hit = ctx
                .prev1_id
                .is_some_and(|p1| model.bigram_cost(p1, best.word_id).is_some())
                || ctx
                    .prev2_id
                    .zip(ctx.prev1_id)
                    .is_some_and(|(p2, p1)| model.trigram_cost(p2, p1, best.word_id).is_some())
                || ctx.hxnm.is_some_and(|(interp, _)| interp.lambda > 0.0);
            let center_tap_ok = !synthesized_centers || (n <= 4 && best.lm_cost <= 2.5);
            if let Some(ctx_margin) = policy.valid_margin_contextual
                && has_ctx_hit
                && center_tap_ok
                && lm_gain >= policy.min_lm_gain
                && sp_delta <= policy.max_contextual_spatial_delta
            {
                ctx_margin
            } else {
                policy.valid_margin_default
            }
        } else {
            policy.auto_margin
        };

        if is_known_word && r_count >= 2 && readings[1].total_cost - best.total_cost < 0.75 {
            margin += 0.75;
        }

        // Clean-aimed unknown-word guard: when every tap landed squarely on its intended key
        // (`lit_spatial <= 0.25`) and the word is unknown, treat letter-altering edits (`best.spatial_cost > 0.5`)
        // against a calibrated rare-word ceiling (`unknown_valid_cost`, margin `5.5`), unless the
        // candidate is an unambiguous English typo (`teh`, `fomr`).
        let effective_lit_cost = if !is_known_word
            && policy.enable_center_tap_unknown_guard
            && lit_spatial <= 0.25
            && best.spatial_cost > 0.5
            && lookup_unambiguous_en_fix(lower).is_none()
        {
            margin = margin.max(5.5);
            lit_spatial + policy.lm_weight * policy.unknown_valid_cost
        } else {
            literal_cost
        };

        if effective_lit_cost - best.total_cost >= margin {
            replacement = DecodeReplacement::Word(best.word_id);
        }
    }

    if matches!(replacement, DecodeReplacement::None)
        && let Some(split) = best_split
    {
        let margin = if is_known_word {
            policy.valid_margin_default
        } else {
            policy.auto_margin
        };
        if literal_cost - split.total_cost >= margin {
            replacement = DecodeReplacement::Split {
                left_id: split.left_id,
                right_id: split.right_id,
                preserve_right_capital: false,
            };
        }
    }

    DecodeDecision {
        replacement,
        literal_cost,
        literal_spatial_cost: lit_spatial,
        readings,
        reading_count: r_count,
        best_split,
        skipped: None,
    }
}

/// Deterministic `no_std` next-word predictor combining `.hextm` v3/v4 and optional `.hxnm` v1.
pub fn next_word_suggestions<M: LanguageModel>(
    model: &M,
    prev2_id: Option<u32>,
    prev1_id: Option<u32>,
    hxnm: Option<(&HxnmInterpolator<'_>, &PreWordQuery)>,
    k: usize,
    out_ids: &mut [u32],
) -> usize {
    let cap = k.min(out_ids.len()).min(16);
    if cap == 0 {
        return 0;
    }

    let mut pool = [0u32; 40];
    let mut pool_len = 0usize;
    let bos = model.sentence_start_id();
    let mut push_unique = |wid: u32| {
        if Some(wid) == bos || (wid as usize) >= model.word_count() || pool_len >= pool.len() {
            return;
        }
        if !pool[..pool_len].contains(&wid) {
            pool[pool_len] = wid;
            pool_len += 1;
        }
    };

    let eff_p1 = prev1_id.or(bos);
    let eff_p2 = if prev1_id.is_some() {
        prev2_id.or(bos)
    } else {
        None
    };

    if let (Some(p2), Some(p1)) = (eff_p2, eff_p1) {
        let mut tri_ids = [0u32; 16];
        let nt = model.top_trigram_next_words(p2, p1, &mut tri_ids[..cap.clamp(8, 16)]);
        for &wid in &tri_ids[..nt] {
            push_unique(wid);
        }
    }

    if let Some(p1) = eff_p1 {
        let mut bi_ids = [0u32; 16];
        let nb = model.top_next_words(p1, &mut bi_ids[..cap.clamp(8, 16)]);
        for &wid in &bi_ids[..nb] {
            push_unique(wid);
        }
    }

    if let Some((interp, q)) = hxnm
        && interp.lambda > 0.0
    {
        let mut nn_pairs = [(0u32, 0i32); 16];
        let nn_k = cap.clamp(8, 16);
        let nn_n = interp.model.next_word_top_k(q, nn_k, &mut nn_pairs[..nn_k]);
        for &(wid, _) in &nn_pairs[..nn_n] {
            push_unique(wid);
        }
    }

    if pool_len == 0 {
        return 0;
    }

    // Fast path when no trigram or neural reranking is active: preserve exact CSR `(pair*256 + uni)` order!
    let has_rerank = eff_p2.is_some() && model.sentence_start_id().is_some()
        || hxnm.is_some_and(|(i, _)| i.lambda > 0.0);
    if !has_rerank {
        let n = pool_len.min(cap);
        out_ids[..n].copy_from_slice(&pool[..n]);
        return n;
    }

    let mut scored = [(0u32, f32::INFINITY); 40];
    for (i, &wid) in pool[..pool_len].iter().enumerate() {
        let c = if let Some((interp, q)) = hxnm {
            interp
                .lm_cost(model, eff_p2, eff_p1, Some(q), wid)
                .unwrap_or(32.0)
        } else {
            model.classical_cost(eff_p2, eff_p1, wid).unwrap_or(32.0)
        };
        let tie_uni = model.unigram_cost(wid).unwrap_or(32.0) * 1e-4;
        scored[i] = (wid, c + tie_uni);
    }
    scored[..pool_len].sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

    let n = pool_len.min(cap);
    for (dst, &(wid, _)) in out_ids[..n].iter_mut().zip(scored[..n].iter()) {
        *dst = wid;
    }
    n
}

#[cfg(feature = "std")]
mod std_support;
#[cfg(feature = "std")]
pub use std_support::{Sidecars, decode_sentence, predict_next_words_for_prefix};
