//! `LanguageModel` trait over `.hextm` v3/v4 and `.hxnm` v1 log-linear interpolation seam.

use crate::hextm::{Alphabet, Hextm, HextmV3, HextmV4, MAX_WORD_CODES, MissedSpaceJoin};
use crate::hxnm::{Hxnm, PreWordQuery};

/// Unified zero-copy language-model interface implemented by `HextmV3`, `HextmV4`, and `Hextm`.
pub trait LanguageModel {
    fn language(&self) -> &str;
    fn alphabet(&self) -> &Alphabet;
    fn word_count(&self) -> usize;
    fn sentence_start_id(&self) -> Option<u32>;
    fn sorted_tiers(&self) -> ([(u32, u32); 3], usize);
    fn lookup_word(&self, word: &str) -> Option<u32>;
    fn lookup_word_codes(&self, codes: &[u8]) -> Option<u32>;
    fn narrow_prefix(&self, lo: u32, hi: u32, depth: usize, target_code: u8) -> (u32, u32);
    fn word_code_len(&self, word_id: u32) -> Option<usize>;
    fn word_codes_into(&self, word_id: u32, out: &mut [u8; MAX_WORD_CODES]) -> Option<usize>;
    fn unigram_cost(&self, word_id: u32) -> Option<f32>;
    fn bigram_cost(&self, prev_id: u32, word_id: u32) -> Option<f32>;
    fn trigram_cost(&self, prev2_id: u32, prev1_id: u32, word_id: u32) -> Option<f32>;
    fn classical_cost(
        &self,
        prev2_id: Option<u32>,
        prev1_id: Option<u32>,
        word_id: u32,
    ) -> Option<f32>;
    fn missed_space_split(&self, joined_codes: &[u8]) -> Option<MissedSpaceJoin>;
    fn top_next_words(&self, prev_id: u32, out_ids: &mut [u32]) -> usize;
    fn top_trigram_next_words(&self, prev2_id: u32, prev1_id: u32, out_ids: &mut [u32]) -> usize;
    fn word_bytes(&self, word_id: u32, out_utf8: &mut [u8]) -> Option<usize>;
}

impl LanguageModel for HextmV3<'_> {
    #[inline]
    fn language(&self) -> &str {
        HextmV3::language(self)
    }

    #[inline]
    fn alphabet(&self) -> &Alphabet {
        HextmV3::alphabet(self)
    }

    #[inline]
    fn word_count(&self) -> usize {
        HextmV3::word_count(self)
    }

    #[inline]
    fn sentence_start_id(&self) -> Option<u32> {
        None
    }

    #[inline]
    fn sorted_tiers(&self) -> ([(u32, u32); 3], usize) {
        let n = self.word_count() as u32;
        ([(0, n), (0, 0), (0, 0)], usize::from(n > 0))
    }

    #[inline]
    fn lookup_word(&self, word: &str) -> Option<u32> {
        self.word_id(word)
    }

    #[inline]
    fn lookup_word_codes(&self, codes: &[u8]) -> Option<u32> {
        self.word_id_by_codes(codes)
    }

    #[inline]
    fn narrow_prefix(&self, lo: u32, hi: u32, depth: usize, target_code: u8) -> (u32, u32) {
        self.narrow(lo, hi, depth, target_code)
    }

    #[inline]
    fn word_code_len(&self, word_id: u32) -> Option<usize> {
        self.word_codes(word_id).map(<[u8]>::len)
    }

    #[inline]
    fn word_codes_into(&self, word_id: u32, out: &mut [u8; MAX_WORD_CODES]) -> Option<usize> {
        let slice = self.word_codes(word_id)?;
        if slice.len() > MAX_WORD_CODES {
            return None;
        }
        out[..slice.len()].copy_from_slice(slice);
        Some(slice.len())
    }

    #[inline]
    fn unigram_cost(&self, word_id: u32) -> Option<f32> {
        HextmV3::unigram_cost(self, word_id)
    }

    #[inline]
    fn bigram_cost(&self, prev_id: u32, word_id: u32) -> Option<f32> {
        HextmV3::bigram_cost(self, prev_id, word_id)
    }

    #[inline]
    fn trigram_cost(&self, _prev2_id: u32, _prev1_id: u32, _word_id: u32) -> Option<f32> {
        None
    }

    #[inline]
    fn classical_cost(
        &self,
        _prev2_id: Option<u32>,
        prev1_id: Option<u32>,
        word_id: u32,
    ) -> Option<f32> {
        self.stupid_backoff_cost(prev1_id, word_id)
    }

    #[inline]
    fn missed_space_split(&self, _joined_codes: &[u8]) -> Option<MissedSpaceJoin> {
        None
    }

    #[inline]
    fn top_next_words(&self, prev_id: u32, out_ids: &mut [u32]) -> usize {
        HextmV3::top_next_words(self, prev_id, out_ids)
    }

    #[inline]
    fn top_trigram_next_words(
        &self,
        _prev2_id: u32,
        _prev1_id: u32,
        _out_ids: &mut [u32],
    ) -> usize {
        0
    }

    #[inline]
    fn word_bytes(&self, word_id: u32, out_utf8: &mut [u8]) -> Option<usize> {
        self.decode_word(word_id, out_utf8)
    }
}

impl LanguageModel for HextmV4<'_> {
    #[inline]
    fn language(&self) -> &str {
        HextmV4::language(self)
    }

    #[inline]
    fn alphabet(&self) -> &Alphabet {
        HextmV4::alphabet(self)
    }

    #[inline]
    fn word_count(&self) -> usize {
        HextmV4::word_count(self)
    }

    #[inline]
    fn sentence_start_id(&self) -> Option<u32> {
        Some(HextmV4::sentence_start_id(self))
    }

    #[inline]
    fn sorted_tiers(&self) -> ([(u32, u32); 3], usize) {
        HextmV4::sorted_tiers(self)
    }

    #[inline]
    fn lookup_word(&self, word: &str) -> Option<u32> {
        self.word_id(word)
    }

    #[inline]
    fn lookup_word_codes(&self, codes: &[u8]) -> Option<u32> {
        if codes.is_empty() {
            return None;
        }
        self.word_id_by_codes(codes)
    }

    #[inline]
    fn narrow_prefix(&self, lo: u32, hi: u32, depth: usize, target_code: u8) -> (u32, u32) {
        self.narrow(lo, hi, depth, target_code)
    }

    #[inline]
    fn word_code_len(&self, word_id: u32) -> Option<usize> {
        HextmV4::word_code_len(self, word_id)
    }

    #[inline]
    fn word_codes_into(&self, word_id: u32, out: &mut [u8; MAX_WORD_CODES]) -> Option<usize> {
        self.word_codes(word_id, out)
    }

    #[inline]
    fn unigram_cost(&self, word_id: u32) -> Option<f32> {
        HextmV4::unigram_cost(self, word_id)
    }

    #[inline]
    fn bigram_cost(&self, prev_id: u32, word_id: u32) -> Option<f32> {
        HextmV4::bigram_cost(self, prev_id, word_id)
    }

    #[inline]
    fn trigram_cost(&self, prev2_id: u32, prev1_id: u32, word_id: u32) -> Option<f32> {
        HextmV4::trigram_cost(self, prev2_id, prev1_id, word_id)
    }

    #[inline]
    fn classical_cost(
        &self,
        prev2_id: Option<u32>,
        prev1_id: Option<u32>,
        word_id: u32,
    ) -> Option<f32> {
        let bos = self.sentence_start_id();
        let eff_prev1 = prev1_id.or(Some(bos));
        let eff_prev2 = if prev1_id.is_some() {
            prev2_id.or(Some(bos))
        } else {
            None
        };
        self.lm_cost(eff_prev2, eff_prev1, word_id)
    }

    #[inline]
    fn missed_space_split(&self, joined_codes: &[u8]) -> Option<MissedSpaceJoin> {
        self.lookup_missed_space_codes(joined_codes)
    }

    #[inline]
    fn top_next_words(&self, prev_id: u32, out_ids: &mut [u32]) -> usize {
        HextmV4::top_next_words(self, prev_id, out_ids)
    }

    #[inline]
    fn top_trigram_next_words(&self, prev2_id: u32, prev1_id: u32, out_ids: &mut [u32]) -> usize {
        HextmV4::top_trigram_next_words(self, prev2_id, prev1_id, out_ids)
    }

    #[inline]
    fn word_bytes(&self, word_id: u32, out_utf8: &mut [u8]) -> Option<usize> {
        self.decode_word(word_id, out_utf8)
    }
}

impl LanguageModel for Hextm<'_> {
    #[inline]
    fn language(&self) -> &str {
        match self {
            Self::V3(m) => m.language(),
            Self::V4(m) => m.language(),
        }
    }
    #[inline]
    fn alphabet(&self) -> &Alphabet {
        match self {
            Self::V3(m) => m.alphabet(),
            Self::V4(m) => m.alphabet(),
        }
    }
    #[inline]
    fn word_count(&self) -> usize {
        match self {
            Self::V3(m) => m.word_count(),
            Self::V4(m) => m.word_count(),
        }
    }
    #[inline]
    fn sentence_start_id(&self) -> Option<u32> {
        match self {
            Self::V3(m) => LanguageModel::sentence_start_id(m),
            Self::V4(m) => LanguageModel::sentence_start_id(m),
        }
    }
    #[inline]
    fn sorted_tiers(&self) -> ([(u32, u32); 3], usize) {
        match self {
            Self::V3(m) => m.sorted_tiers(),
            Self::V4(m) => m.sorted_tiers(),
        }
    }
    #[inline]
    fn lookup_word(&self, word: &str) -> Option<u32> {
        match self {
            Self::V3(m) => m.lookup_word(word),
            Self::V4(m) => m.lookup_word(word),
        }
    }
    #[inline]
    fn lookup_word_codes(&self, codes: &[u8]) -> Option<u32> {
        match self {
            Self::V3(m) => m.lookup_word_codes(codes),
            Self::V4(m) => m.lookup_word_codes(codes),
        }
    }
    #[inline]
    fn narrow_prefix(&self, lo: u32, hi: u32, depth: usize, target_code: u8) -> (u32, u32) {
        match self {
            Self::V3(m) => m.narrow_prefix(lo, hi, depth, target_code),
            Self::V4(m) => m.narrow_prefix(lo, hi, depth, target_code),
        }
    }
    #[inline]
    fn word_code_len(&self, word_id: u32) -> Option<usize> {
        match self {
            Self::V3(m) => m.word_code_len(word_id),
            Self::V4(m) => m.word_code_len(word_id),
        }
    }
    #[inline]
    fn word_codes_into(&self, word_id: u32, out: &mut [u8; MAX_WORD_CODES]) -> Option<usize> {
        match self {
            Self::V3(m) => m.word_codes_into(word_id, out),
            Self::V4(m) => m.word_codes_into(word_id, out),
        }
    }
    #[inline]
    fn unigram_cost(&self, word_id: u32) -> Option<f32> {
        match self {
            Self::V3(m) => m.unigram_cost(word_id),
            Self::V4(m) => m.unigram_cost(word_id),
        }
    }
    #[inline]
    fn bigram_cost(&self, prev_id: u32, word_id: u32) -> Option<f32> {
        match self {
            Self::V3(m) => m.bigram_cost(prev_id, word_id),
            Self::V4(m) => m.bigram_cost(prev_id, word_id),
        }
    }
    #[inline]
    fn trigram_cost(&self, prev2_id: u32, prev1_id: u32, word_id: u32) -> Option<f32> {
        match self {
            Self::V3(m) => m.trigram_cost(prev2_id, prev1_id, word_id),
            Self::V4(m) => m.trigram_cost(prev2_id, prev1_id, word_id),
        }
    }
    #[inline]
    fn classical_cost(
        &self,
        prev2_id: Option<u32>,
        prev1_id: Option<u32>,
        word_id: u32,
    ) -> Option<f32> {
        match self {
            Self::V3(m) => m.classical_cost(prev2_id, prev1_id, word_id),
            Self::V4(m) => m.classical_cost(prev2_id, prev1_id, word_id),
        }
    }
    #[inline]
    fn missed_space_split(&self, joined_codes: &[u8]) -> Option<MissedSpaceJoin> {
        match self {
            Self::V3(m) => m.missed_space_split(joined_codes),
            Self::V4(m) => m.missed_space_split(joined_codes),
        }
    }
    #[inline]
    fn top_next_words(&self, prev_id: u32, out_ids: &mut [u32]) -> usize {
        match self {
            Self::V3(m) => m.top_next_words(prev_id, out_ids),
            Self::V4(m) => m.top_next_words(prev_id, out_ids),
        }
    }
    #[inline]
    fn top_trigram_next_words(&self, prev2_id: u32, prev1_id: u32, out_ids: &mut [u32]) -> usize {
        match self {
            Self::V3(m) => m.top_trigram_next_words(prev2_id, prev1_id, out_ids),
            Self::V4(m) => m.top_trigram_next_words(prev2_id, prev1_id, out_ids),
        }
    }
    #[inline]
    fn word_bytes(&self, word_id: u32, out_utf8: &mut [u8]) -> Option<usize> {
        match self {
            Self::V3(m) => m.word_bytes(word_id, out_utf8),
            Self::V4(m) => m.word_bytes(word_id, out_utf8),
        }
    }
}

/// Optional `.hxnm` v1 log-linear interpolation seam:
/// `lm_cost(w | ctx) = (1 - lambda) * classical_cost(w | w_{t-2}, w_{t-1}) + lambda * hxnm_cost(w | q_{t-1})`.
#[derive(Clone, Copy)]
pub struct HxnmInterpolator<'a> {
    pub model: &'a Hxnm<'a>,
    /// Interpolation weight `lambda` in `[0.0, 1.0]` (`0.0` disables `.hxnm`).
    pub lambda: f32,
    /// Scale factor converting `.hxnm` Q8 NCE log-scores into nats (`1.0` default).
    pub hxnm_weight: f32,
}

impl<'a> HxnmInterpolator<'a> {
    #[inline]
    pub fn new(model: &'a Hxnm<'a>, lambda: f32) -> Self {
        let clean_lambda = if lambda.is_finite() {
            lambda.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            model,
            lambda: clean_lambda,
            hxnm_weight: 1.0,
        }
    }

    #[inline]
    pub fn with_hxnm_weight(mut self, hxnm_weight: f32) -> Self {
        if hxnm_weight.is_finite() && hxnm_weight >= 0.0 {
            self.hxnm_weight = hxnm_weight;
        }
        self
    }

    /// Positive neural NLL cost in nats (`-score_q8 / 256.0 * hxnm_weight`, clamped to `[0, 32]`).
    #[inline]
    pub fn hxnm_cost(&self, query: &PreWordQuery, word_id: u32) -> f32 {
        let raw_q8 = self.model.score_single(query, word_id);
        let nats = (-f64::from(raw_q8) / 256.0).clamp(0.0, 32.0) as f32;
        nats * self.hxnm_weight
    }

    /// Log-linearly interpolated language-model cost in nats.
    #[inline]
    pub fn lm_cost<M: LanguageModel>(
        &self,
        classical_model: &M,
        prev2_id: Option<u32>,
        prev1_id: Option<u32>,
        query: Option<&PreWordQuery>,
        word_id: u32,
    ) -> Option<f32> {
        let classical = classical_model.classical_cost(prev2_id, prev1_id, word_id)?;
        if self.lambda <= 0.0 {
            return Some(classical);
        }
        let Some(q) = query else {
            return Some(classical);
        };
        let lam = self.lambda.clamp(0.0, 1.0);
        let neural = self.hxnm_cost(q, word_id);
        Some((1.0 - lam) * classical + lam * neural)
    }
}
