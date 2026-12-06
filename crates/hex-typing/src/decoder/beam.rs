//! Deterministic `no_std` prefix beam search and 2-word missed-space split search (`0 B` heap).

use super::context::contraction_continuation_tail_en;
use super::math_layout::ScoredTap;
use super::policy::{DecoderPolicy, PolicyMode, is_strictly_sorted};
use super::{HxnmInterpolator, LanguageModel};
use crate::hextm::MAX_WORD_CODES;
use crate::hxnm::PreWordQuery;

pub const MAX_TAPS: usize = 32;
pub const MAX_BEAM: usize = 48;
pub const MAX_LAYERS: usize = MAX_TAPS + 6; // 38
const MAX_FOUND: usize = 64;

/// Single-word candidate in the noisy-channel beam lattice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub word_id: u32,
    pub spatial_cost: f32,
    pub lm_cost: f32,
    pub total_cost: f32,
}

/// Two-word missed-space split candidate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitReading {
    pub left_id: u32,
    pub right_id: u32,
    pub spatial_cost: f32,
    pub lm_cost: f32,
    pub total_cost: f32,
}

#[derive(Clone, Copy)]
struct BeamState {
    lo: u32,
    hi: u32,
    cost: f32,
    tap: u16,
    edits: u8,
}

impl BeamState {
    const ZERO: Self = Self {
        lo: 0,
        hi: 0,
        cost: 0.0,
        tap: 0,
        edits: 0,
    };
}

/// Reusable fixed-capacity arena for `no_std` beam search (`0 B` heap allocations).
pub struct BeamScratch {
    layers: [[BeamState; MAX_BEAM]; MAX_LAYERS],
    layer_lens: [u8; MAX_LAYERS],
    pub(crate) taps: [ScoredTap; MAX_TAPS],
}

impl Default for BeamScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl BeamScratch {
    pub const fn new() -> Self {
        const EMPTY_TAP: ScoredTap = ScoredTap {
            costs: [f32::INFINITY; 256],
            choices: [(0, f32::INFINITY); 16],
            choice_len: 0,
            below_letters: false,
            space_tap_cost: f32::INFINITY,
        };
        Self {
            layers: [[BeamState::ZERO; MAX_BEAM]; MAX_LAYERS],
            layer_lens: [0; MAX_LAYERS],
            taps: [EMPTY_TAP; MAX_TAPS],
        }
    }
}

#[inline]
fn insert_beam_state(layer: &mut [BeamState; MAX_BEAM], len: &mut u8, cap: usize, st: BeamState) {
    let n = usize::from(*len);
    if cap == 0 || !st.cost.is_finite() {
        return;
    }
    if n == cap && st.cost >= layer[n - 1].cost {
        return;
    }
    // Deduplicate identical `(lo, hi, tap, edits)` state in layer if already cheaper/equal.
    for existing in &mut layer[..n] {
        if existing.lo == st.lo
            && existing.hi == st.hi
            && existing.tap == st.tap
            && existing.edits == st.edits
        {
            if st.cost < existing.cost {
                existing.cost = st.cost;
                // Re-bubble upward to preserve sorted cost invariant.
                let mut k = 0usize;
                while k < n {
                    if layer[k].lo == st.lo
                        && layer[k].hi == st.hi
                        && layer[k].tap == st.tap
                        && layer[k].edits == st.edits
                    {
                        while k > 0 && layer[k].cost < layer[k - 1].cost {
                            layer.swap(k, k - 1);
                            k -= 1;
                        }
                        break;
                    }
                    k += 1;
                }
            }
            return;
        }
    }
    let mut pos = n;
    while pos > 0 && st.cost < layer[pos - 1].cost {
        pos -= 1;
    }
    let new_n = if n < cap { n + 1 } else { cap };
    let mut s = new_n - 1;
    while s > pos {
        layer[s] = layer[s - 1];
        s -= 1;
    }
    layer[pos] = st;
    *len = new_n as u8;
}

#[inline]
fn record_found(
    found: &mut [(u32, f32); MAX_FOUND],
    found_len: &mut usize,
    word_id: u32,
    cost: f32,
) {
    for slot in &mut found[..*found_len] {
        if slot.0 == word_id {
            if cost < slot.1 {
                slot.1 = cost;
            }
            return;
        }
    }
    if *found_len < MAX_FOUND {
        found[*found_len] = (word_id, cost);
        *found_len += 1;
    } else {
        let mut worst_idx = 0usize;
        for i in 1..MAX_FOUND {
            if found[i].1 > found[worst_idx].1 {
                worst_idx = i;
            }
        }
        if cost < found[worst_idx].1 {
            found[worst_idx] = (word_id, cost);
        }
    }
}

/// Run bounded prefix beam search over `taps[from..end]` and return sorted `(word_id, spatial_cost)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn search_spatial_range<M: LanguageModel, F: Fn(u32) -> bool>(
    model: &M,
    scratch: &mut BeamScratch,
    from: usize,
    end: usize,
    max_edits: u8,
    policy: &DecoderPolicy,
    allow_word: &F,
    out: &mut [(u32, f32)],
) -> usize {
    let n = end.saturating_sub(from);
    if n == 0 || n > MAX_TAPS || out.is_empty() {
        return 0;
    }
    let beam_cap = policy.beam_width.clamp(1, MAX_BEAM);
    let max_depth = (n + usize::from(max_edits) + 2).min(MAX_LAYERS - 1);
    for l in &mut scratch.layer_lens[..=max_depth] {
        *l = 0;
    }

    let (tiers, tier_count) = model.sorted_tiers();
    for &(lo, hi) in &tiers[..tier_count] {
        insert_beam_state(
            &mut scratch.layers[0],
            &mut scratch.layer_lens[0],
            beam_cap,
            BeamState {
                lo,
                hi,
                cost: 0.0,
                tap: 0,
                edits: 0,
            },
        );
    }

    let alpha = model.alphabet();
    let alpha_len = alpha.len();
    let apos = alpha.apostrophe_code();

    let mut extra_tap_costs = [0.0f32; MAX_TAPS];
    if max_edits > 0 {
        for i in 0..n {
            let t = &scratch.taps[from + i];
            if t.choice_len == 0 {
                extra_tap_costs[i] = policy.insertion_cost;
                continue;
            }
            let top_code = t.choices[0].0;
            let key_base = alpha.base_code(top_code);
            let mut repeat_neighbor = false;
            if i > 0 {
                let prev_t = &scratch.taps[from + i - 1];
                if prev_t.choice_len > 0 && alpha.base_code(prev_t.choices[0].0) == key_base {
                    repeat_neighbor = true;
                }
            }
            if !repeat_neighbor && i + 1 < n {
                let next_t = &scratch.taps[from + i + 1];
                if next_t.choice_len > 0 && alpha.base_code(next_t.choices[0].0) == key_base {
                    repeat_neighbor = true;
                }
            }
            if repeat_neighbor {
                extra_tap_costs[i] = policy.insertion_cost;
            } else {
                let mut gap = policy.max_tap_cost;
                for &(c, cost) in &t.choices[..usize::from(t.choice_len)] {
                    if alpha.base_code(c) != key_base {
                        gap = cost;
                        break;
                    }
                }
                extra_tap_costs[i] = policy.insertion_cost + gap.min(4.0);
            }
        }
    }

    let mut found = [(0u32, f32::INFINITY); MAX_FOUND];
    let mut found_len = 0usize;
    let mut cur_queue = [BeamState::ZERO; MAX_BEAM * 3];

    for depth in 0..=max_depth {
        let initial_len = usize::from(scratch.layer_lens[depth]);
        cur_queue[..initial_len].copy_from_slice(&scratch.layers[depth][..initial_len]);
        let mut q_len = initial_len;
        let mut q_idx = 0usize;

        while q_idx < q_len {
            let s = cur_queue[q_idx];
            q_idx += 1;
            let tap = usize::from(s.tap);

            if tap == n && model.word_code_len(s.lo) == Some(depth) && allow_word(s.lo) {
                record_found(&mut found, &mut found_len, s.lo, s.cost);
            }
            if depth == max_depth {
                continue;
            }

            if tap < n {
                let st_tap = &scratch.taps[from + tap];
                for &(code, c) in &st_tap.choices[..usize::from(st_tap.choice_len)] {
                    let cand_cost = s.cost + c;
                    let next_len = usize::from(scratch.layer_lens[depth + 1]);
                    if next_len == beam_cap
                        && cand_cost >= scratch.layers[depth + 1][beam_cap - 1].cost
                    {
                        break; // `choices` are sorted ascending by `c`!
                    }
                    let (a, b) = model.narrow_prefix(s.lo, s.hi, depth, code);
                    if a < b {
                        insert_beam_state(
                            &mut scratch.layers[depth + 1],
                            &mut scratch.layer_lens[depth + 1],
                            beam_cap,
                            BeamState {
                                lo: a,
                                hi: b,
                                cost: cand_cost,
                                tap: (tap + 1) as u16,
                                edits: s.edits,
                            },
                        );
                    }
                }
            }

            // Free mid-word apostrophe transition ("dont" -> "don't").
            if depth > 0
                && let Some(ap_code) = apos
            {
                let (a, b) = model.narrow_prefix(s.lo, s.hi, depth, ap_code);
                if a < b {
                    insert_beam_state(
                        &mut scratch.layers[depth + 1],
                        &mut scratch.layer_lens[depth + 1],
                        beam_cap,
                        BeamState {
                            lo: a,
                            hi: b,
                            cost: s.cost,
                            tap: s.tap,
                            edits: s.edits,
                        },
                    );
                }
            }

            if s.edits >= max_edits {
                continue;
            }
            let next_e = s.edits + 1;

            // Missing letter (deletion from intended word): skip all 26 binary searches when cutoff exceeded!
            let del_cost = s.cost + policy.deletion_cost;
            let next_len = usize::from(scratch.layer_lens[depth + 1]);
            if next_len < beam_cap || del_cost < scratch.layers[depth + 1][beam_cap - 1].cost {
                for code_idx in 1..=alpha_len {
                    let code = code_idx as u8;
                    if Some(code) == apos {
                        continue;
                    }
                    let (a, b) = model.narrow_prefix(s.lo, s.hi, depth, code);
                    if a < b {
                        insert_beam_state(
                            &mut scratch.layers[depth + 1],
                            &mut scratch.layer_lens[depth + 1],
                            beam_cap,
                            BeamState {
                                lo: a,
                                hi: b,
                                cost: del_cost,
                                tap: s.tap,
                                edits: next_e,
                            },
                        );
                    }
                }
            }

            // Extra tap (insertion in typed input) stays at same depth.
            if tap < n && q_len < cur_queue.len() {
                cur_queue[q_len] = BeamState {
                    lo: s.lo,
                    hi: s.hi,
                    cost: s.cost + extra_tap_costs[tap],
                    tap: (tap + 1) as u16,
                    edits: next_e,
                };
                q_len += 1;
            }

            // Adjacent letter transposition.
            if tap + 1 < n && depth + 2 <= max_depth {
                let t_first = &scratch.taps[from + tap + 1];
                let t_second = &scratch.taps[from + tap];
                let n1 = usize::from(t_first.choice_len).min(3);
                let n2 = usize::from(t_second.choice_len).min(3);
                for &(a_code, ca) in &t_first.choices[..n1] {
                    let (lo2, hi2) = model.narrow_prefix(s.lo, s.hi, depth, a_code);
                    if lo2 >= hi2 {
                        continue;
                    }
                    for &(b_code, cb) in &t_second.choices[..n2] {
                        if b_code == a_code {
                            continue;
                        }
                        let tr_cost = s.cost + ca + cb + policy.transposition_cost;
                        let l2_len = usize::from(scratch.layer_lens[depth + 2]);
                        if l2_len == beam_cap
                            && tr_cost >= scratch.layers[depth + 2][beam_cap - 1].cost
                        {
                            continue;
                        }
                        let (lo3, hi3) = model.narrow_prefix(lo2, hi2, depth + 1, b_code);
                        if lo3 < hi3 {
                            insert_beam_state(
                                &mut scratch.layers[depth + 2],
                                &mut scratch.layer_lens[depth + 2],
                                beam_cap,
                                BeamState {
                                    lo: lo3,
                                    hi: hi3,
                                    cost: tr_cost,
                                    tap: (tap + 2) as u16,
                                    edits: next_e,
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    found[..found_len].sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let copy_n = found_len.min(out.len());
    out[..copy_n].copy_from_slice(&found[..copy_n]);
    copy_n
}

const _: () = {
    assert!(is_strictly_sorted(BOUND_PREFIXES_EN));
    assert!(is_strictly_sorted(NOUN_CONTEXT_BEFORE_DEVERBAL));
};

const BOUND_PREFIXES_EN: &[&str] = &[
    "anti", "auto", "hyper", "meta", "micro", "multi", "non", "pre", "pseudo", "semi", "sub",
];

const NOUN_CONTEXT_BEFORE_DEVERBAL: &[&str] = &[
    "a", "after", "an", "before", "clean", "each", "every", "from", "into", "local", "my", "our",
    "squash", "that", "the", "their", "this", "your",
];

#[inline]
fn can_stand_alone<M: LanguageModel>(model: &M, wid: u32, policy: &DecoderPolicy) -> bool {
    let len = model.word_code_len(wid).unwrap_or(0);
    len >= 2 || model.unigram_cost(wid).unwrap_or(32.0) < policy.one_letter_word_cost
}

#[inline]
fn is_closed_compound_blocked<M: LanguageModel>(
    model: &M,
    policy: &DecoderPolicy,
    prev1_str: Option<&str>,
    lit_spatial: f32,
    w1: u32,
    w2: u32,
) -> bool {
    if policy.mode != PolicyMode::H1 || model.language() != "en" || lit_spatial > 0.25 {
        return false;
    }
    let mut b1 = [0u8; 64];
    let mut b2 = [0u8; 64];
    let (Some(n1), Some(n2)) = (model.word_bytes(w1, &mut b1), model.word_bytes(w2, &mut b2))
    else {
        return false;
    };
    let (Ok(s1), Ok(s2)) = (
        core::str::from_utf8(&b1[..n1]),
        core::str::from_utf8(&b2[..n2]),
    ) else {
        return false;
    };
    if BOUND_PREFIXES_EN.binary_search(&s1).is_ok() {
        return true;
    }
    if s2 == "i" && !model.bigram_cost(w1, w2).is_some_and(|c| c <= 4.2) {
        return true;
    }
    if s2 == "a" && !model.bigram_cost(w1, w2).is_some_and(|c| c <= 4.0) {
        return true;
    }
    // Deverbal particle noun/adjective compounds (`fixup`, `standup`, `heldout`, `workaround`).
    if matches!(s2, "up" | "out" | "around")
        && n1 >= 3
        && prev1_str.is_some_and(|p| NOUN_CONTEXT_BEFORE_DEVERBAL.binary_search(&p).is_ok())
    {
        return true;
    }
    // Two 3+ letter words joined cleanly on center taps must form a coherent conversational bigram
    // (`bi <= 6.2` nats, or contraction tail like `don't -> not -> know`), preventing splits of
    // closed technical compounds (`nameserver`, `backpressure`, `worktree`, `hotfix`).
    if n1 >= 3 && n2 >= 3 {
        if let Some(bi) = model.bigram_cost(w1, w2) {
            if bi > 6.2 {
                return true;
            }
        } else if let Some(tail) = contraction_continuation_tail_en(s1)
            && let Some(tid) = model.lookup_word(tail)
            && model.bigram_cost(tid, w2).is_some_and(|c| c <= 6.2)
        {
            return false;
        } else {
            return true;
        }
    }
    false
}

/// Search 2-word missed-space splits using `.hextm` v4 empirical join table first (when present)
/// plus 0-edit / bottom-row missed-space split beam.
#[allow(clippy::too_many_arguments)]
pub(crate) fn search_missed_space_splits<M: LanguageModel, F: Fn(u32) -> bool>(
    model: &M,
    hxnm: Option<(&HxnmInterpolator<'_>, &PreWordQuery)>,
    scratch: &mut BeamScratch,
    letters: &[u8],
    typed_first_upper: bool,
    lit_spatial: f32,
    prev2_id: Option<u32>,
    prev1_id: Option<u32>,
    prev1_str: Option<&str>,
    policy: &DecoderPolicy,
    allow_word: &F,
    out: &mut [SplitReading],
) -> usize {
    let n = letters.len();
    if !(3..=MAX_TAPS).contains(&n) || out.is_empty() {
        return 0;
    }
    let mut count = 0usize;
    let mut push_split = |cand: SplitReading| {
        for existing in &mut out[..count] {
            if existing.left_id == cand.left_id && existing.right_id == cand.right_id {
                if cand.total_cost < existing.total_cost {
                    *existing = cand;
                }
                return;
            }
        }
        if count < out.len() {
            out[count] = cand;
            count += 1;
        } else {
            let mut worst = 0usize;
            for i in 1..count {
                if out[i].total_cost > out[worst].total_cost {
                    worst = i;
                }
            }
            if cand.total_cost < out[worst].total_cost {
                out[worst] = cand;
            }
        }
    };

    let score_word1 = |w1: u32| -> f32 {
        if let Some((interp, q)) = hxnm
            && let Some(c) = interp.lm_cost(model, prev2_id, prev1_id, Some(q), w1)
        {
            return c;
        }
        model.classical_cost(prev2_id, prev1_id, w1).unwrap_or(22.0)
    };

    // 1. Empirical `.hextm` v4 missed-space join table lookup (`O(log J)`).
    if let Some(join) = model.missed_space_split(letters)
        && allow_word(join.w1)
        && allow_word(join.w2)
    {
        let lm1 = score_word1(join.w1);
        let lm2 = model
            .classical_cost(prev1_id, Some(join.w1), join.w2)
            .unwrap_or(join.cost_nats)
            .min(join.cost_nats);
        let lm = lm1 + lm2;
        let total = lit_spatial + policy.lm_weight * lm + 2.5;
        push_split(SplitReading {
            left_id: join.w1,
            right_id: join.w2,
            spatial_cost: lit_spatial,
            lm_cost: lm,
            total_cost: total,
        });
    }

    // 2. General 0-edit prefix+suffix split + bottom-row space-tap split.
    let mut left_buf = [(0u32, 0.0f32); 3];
    let mut right_buf = [(0u32, 0.0f32); 3];
    for k in 1..n {
        let nl = search_spatial_range(model, scratch, 0, k, 0, policy, allow_word, &mut left_buf);
        if nl > 0 {
            let nr =
                search_spatial_range(model, scratch, k, n, 0, policy, allow_word, &mut right_buf);
            for &(l, ls) in &left_buf[..nl] {
                if !can_stand_alone(model, l, policy) {
                    continue;
                }
                let lm1 = score_word1(l);
                for &(r, rs) in &right_buf[..nr] {
                    let cap_short_i =
                        typed_first_upper && n <= 4 && model.word_code_len(r) == Some(1);
                    if cap_short_i
                        || !can_stand_alone(model, r, policy)
                        || is_closed_compound_blocked(model, policy, prev1_str, lit_spatial, l, r)
                    {
                        continue;
                    }
                    let lm2 = model.classical_cost(prev1_id, Some(l), r).unwrap_or(22.0);
                    let spatial = ls + rs + policy.space_omission_cost;
                    let lm = lm1 + lm2;
                    push_split(SplitReading {
                        left_id: l,
                        right_id: r,
                        spatial_cost: spatial,
                        lm_cost: lm,
                        total_cost: spatial + policy.lm_weight * lm,
                    });
                }
            }
        }

        if k + 1 >= n {
            continue;
        }
        let mid_tap = &scratch.taps[k];
        if mid_tap.below_letters {
            if nl > 0 {
                let nr = search_spatial_range(
                    model,
                    scratch,
                    k + 1,
                    n,
                    0,
                    policy,
                    allow_word,
                    &mut right_buf,
                );
                for &(l, ls) in &left_buf[..nl] {
                    if !can_stand_alone(model, l, policy) {
                        continue;
                    }
                    let lm1 = score_word1(l);
                    for &(r, rs) in &right_buf[..nr] {
                        if !can_stand_alone(model, r, policy) {
                            continue;
                        }
                        let lm2 = model.classical_cost(prev1_id, Some(l), r).unwrap_or(22.0);
                        let spatial = ls + rs + policy.space_omission_cost;
                        let lm = lm1 + lm2;
                        push_split(SplitReading {
                            left_id: l,
                            right_id: r,
                            spatial_cost: spatial,
                            lm_cost: lm,
                            total_cost: spatial + policy.lm_weight * lm,
                        });
                    }
                }
            }
        } else if mid_tap.space_tap_cost.is_finite()
            && let (Some(l), Some(r)) = (
                model.lookup_word_codes(&letters[..k]),
                model.lookup_word_codes(&letters[k + 1..]),
            )
            && allow_word(l)
            && allow_word(r)
            && can_stand_alone(model, l, policy)
            && can_stand_alone(model, r, policy)
        {
            let mut ls = 0.0f32;
            for (i, &c) in letters[..k].iter().enumerate() {
                ls += scratch.taps[i].costs[usize::from(c)];
            }
            let mut rs = 0.0f32;
            for (i, &c) in letters[k + 1..].iter().enumerate() {
                rs += scratch.taps[k + 1 + i].costs[usize::from(c)];
            }
            let spatial = ls + rs + mid_tap.space_tap_cost;
            let lm = score_word1(l) + model.classical_cost(prev1_id, Some(l), r).unwrap_or(22.0);
            push_split(SplitReading {
                left_id: l,
                right_id: r,
                spatial_cost: spatial,
                lm_cost: lm,
                total_cost: spatial + policy.lm_weight * lm,
            });
        }
    }

    out[..count].sort_unstable_by(|a, b| {
        a.total_cost
            .total_cmp(&b.total_cost)
            .then_with(|| a.left_id.cmp(&b.left_id))
            .then_with(|| a.right_id.cmp(&b.right_id))
    });
    count
}

/// Calibrated literal LM cost with inflected English stem inheritance (`-s`, `-es`, `-ed`, `-er`, `-ly`, `-ing`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn calibrated_literal_lm<M: LanguageModel>(
    model: &M,
    hxnm: Option<(&HxnmInterpolator<'_>, &PreWordQuery)>,
    letters: &[u8],
    literal_id: Option<u32>,
    literal_is_valid: bool,
    prev2_id: Option<u32>,
    prev1_id: Option<u32>,
    policy: &DecoderPolicy,
) -> f32 {
    let mut lm = if let Some(wid) = literal_id {
        if let Some((interp, q)) = hxnm
            && let Some(c) = interp.lm_cost(model, prev2_id, prev1_id, Some(q), wid)
        {
            c
        } else {
            model
                .classical_cost(prev2_id, prev1_id, wid)
                .unwrap_or(policy.unknown_valid_cost)
        }
    } else if literal_is_valid {
        policy.unknown_valid_cost
    } else {
        policy.unknown_cost
    };

    if literal_is_valid && letters.len() >= 4 {
        lm = lm.min(policy.unknown_valid_cost);
    }
    if model.language() == "en"
        && letters.len() >= 5
        && let Some(stem_lm) = inflected_stem_lm(model, letters)
    {
        lm = lm.min(stem_lm);
    }
    lm
}

fn inflected_stem_lm<M: LanguageModel>(model: &M, letters: &[u8]) -> Option<f32> {
    let alpha = model.alphabet();
    let s = alpha.encode_char('s')?;
    let e = alpha.encode_char('e')?;
    let d = alpha.encode_char('d')?;
    let i = alpha.encode_char('i')?;
    let n_c = alpha.encode_char('n')?;
    let g = alpha.encode_char('g')?;
    let l = alpha.encode_char('l')?;
    let y = alpha.encode_char('y')?;
    let r = alpha.encode_char('r')?;

    let mut best = f32::INFINITY;
    let mut try_stem = |stem: &[u8], extra: Option<u8>, penalty: f32| {
        let total_len = stem.len() + usize::from(extra.is_some());
        if !(4..=MAX_WORD_CODES).contains(&total_len) {
            return;
        }
        let mut buf = [0u8; MAX_WORD_CODES];
        buf[..stem.len()].copy_from_slice(stem);
        if let Some(ex) = extra {
            buf[stem.len()] = ex;
        }
        if let Some(wid) = model.lookup_word_codes(&buf[..total_len])
            && let Some(uni) = model.unigram_cost(wid)
        {
            let c = 0.92 + uni + penalty;
            if c < best {
                best = c;
            }
        }
    };

    let len = letters.len();
    if letters[len - 1] == s {
        try_stem(&letters[..len - 1], None, 1.4);
        if len >= 6 && letters[len - 2] == e {
            try_stem(&letters[..len - 2], None, 1.6);
        }
    } else if len >= 6 && letters[len - 2..] == [e, d] {
        try_stem(&letters[..len - 2], None, 1.6);
        try_stem(&letters[..len - 1], None, 1.6);
    } else if len >= 6 && (letters[len - 2..] == [l, y] || letters[len - 2..] == [e, r]) {
        try_stem(&letters[..len - 2], None, 1.8);
    } else if len >= 7 && letters[len - 3..] == [i, n_c, g] {
        try_stem(&letters[..len - 3], None, 1.8);
        try_stem(&letters[..len - 3], Some(e), 1.8);
    }
    best.is_finite().then_some(best)
}
