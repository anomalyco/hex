//! `.hxnm` v1 Tiny Int8 Pre-Word 2-Layer CIFG-LSTM Neural Language Model (`2.25 MiB` mmap,
//! `<0.2 MB` dirty RAM, 100% bit-exact ARM64 NEON `vdotq_s32` + scalar reference).
//!
//! Recurrent cell uses Coupled Input and Forget Gate LSTM (`f_t = 1 - i_t`):
//! Klaus Greff, Rupesh K. Srivastava, Jan Koutník, Bas R. Steunebrink, and Jürgen Schmidhuber,
//! "LSTM: A Search Space Odyssey," *IEEE Trans. Neural Netw. Learn. Syst.*, 28(10):2222–2232, 2017.

#[cfg(feature = "std")]
mod builder;
pub mod kernel;
mod ring;

#[cfg(feature = "std")]
pub use builder::build_synthetic_hxnm_v1;
pub use kernel::{Kernel, SIGMOID_LUT_Q14, TANH_LUT_Q14, has_aarch64_sdot};
pub use ring::{HxnmState, PreWordQuery, StateRing};

use kernel::{
    dot_rows4_32, dot32_i8, f16_bits_to_q16, f32_bits_to_q16, f32_bits_to_q28, gemv_i8,
    sigmoid_q14_from_q4, tanh_q14_from_q4,
};

pub const HXNM_MAGIC: u32 = 0x4D4E_5848; // "HXNM"
pub const HXNM_VERSION_V1: u32 = 1;
pub const HXNM_PAGE_BYTES: usize = 16_384; // 16 KB page alignment (iOS & Android 16 KB pages)
pub const HXNM_VOCAB: usize = 20_000;
pub const HXNM_OOV: usize = 2_304; // 256 suffixes + 2,048 char-trigram hashes
pub const HXNM_OOV_SUFFIXES: usize = 256;
pub const HXNM_OOV_TRIGRAMS: usize = 2_048;
pub const HXNM_D_EMB: usize = 32;
pub const HXNM_D_IN: usize = 96;
pub const HXNM_H: usize = 384;
pub const HXNM_GATES: usize = 3; // coupled input/forget (f = 1 - i), cell g, output o
pub const HXNM_GATE_ROWS: usize = HXNM_GATES * HXNM_H; // 1,152
pub const HXNM_L1_COLS: usize = HXNM_D_IN + HXNM_H; // 480
pub const HXNM_L2_COLS: usize = HXNM_H + HXNM_H; // 768
pub const HXNM_RING_SLOTS: usize = 16;
pub const HXNM_MAX_RETRO: usize = 6;
pub const HXNM_SCALE_F32: u32 = 0;
pub const HXNM_SCALE_F16: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HxnmError {
    TooShort,
    BadMagic,
    UnsupportedVersion(u32),
    InvalidDimensions,
    UnalignedSection,
    SizeMismatch,
}

/// Zero-copy view over a 16 KB page-aligned `.hxnm` v1 file (`0 B` model dirty RAM).
#[derive(Clone, Copy)]
pub struct Hxnm<'a> {
    data: &'a [u8],
    kernel: Kernel,
    scale_format: u32,
    language: [u8; 4],
    lang_len: usize,
    word_emb_at: usize,
    word_scales_at: usize,
    unigram_bias_at: usize,
    oov_emb_at: usize,
    oov_scales_at: usize,
    up_w_at: usize,
    up_scales_at: usize,
    up_bias_at: usize,
    l1_w_at: usize,
    l1_scales_at: usize,
    l1_bias_at: usize,
    l2_w_at: usize,
    l2_scales_at: usize,
    l2_bias_at: usize,
    head_w_at: usize,
    head_scales_at: usize,
    head_bias_at: usize,
}

impl<'a> Hxnm<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self, HxnmError> {
        if data.len() < HXNM_PAGE_BYTES {
            return Err(HxnmError::TooShort);
        }
        if read_u32_le(data, 0) != HXNM_MAGIC {
            return Err(HxnmError::BadMagic);
        }
        let version = read_u32_le(data, 4);
        if version != HXNM_VERSION_V1 {
            return Err(HxnmError::UnsupportedVersion(version));
        }
        let page_size = read_u32_le(data, 8) as usize;
        let vocab = read_u32_le(data, 12) as usize;
        let oov = read_u32_le(data, 16) as usize;
        let d_emb = read_u32_le(data, 20) as usize;
        let d_in = read_u32_le(data, 24) as usize;
        let d_hidden = read_u32_le(data, 28) as usize;
        let layers = read_u32_le(data, 32) as usize;
        let scale_format = read_u32_le(data, 36);

        if page_size != HXNM_PAGE_BYTES
            || vocab != HXNM_VOCAB
            || oov != HXNM_OOV
            || d_emb != HXNM_D_EMB
            || d_in != HXNM_D_IN
            || d_hidden != HXNM_H
            || layers != 2
            || (scale_format != HXNM_SCALE_F32 && scale_format != HXNM_SCALE_F16)
        {
            return Err(HxnmError::InvalidDimensions);
        }

        let sec_emb = read_u32_le(data, 40) as usize;
        let sec_l1 = read_u32_le(data, 44) as usize;
        let sec_l2 = read_u32_le(data, 48) as usize;
        let sec_head = read_u32_le(data, 52) as usize;
        let total = read_u32_le(data, 56) as usize;

        if !sec_emb.is_multiple_of(HXNM_PAGE_BYTES)
            || !sec_l1.is_multiple_of(HXNM_PAGE_BYTES)
            || !sec_l2.is_multiple_of(HXNM_PAGE_BYTES)
            || !sec_head.is_multiple_of(HXNM_PAGE_BYTES)
            || !total.is_multiple_of(HXNM_PAGE_BYTES)
        {
            return Err(HxnmError::UnalignedSection);
        }
        if total != data.len() || sec_emb < HXNM_PAGE_BYTES {
            return Err(HxnmError::SizeMismatch);
        }

        let word_scale_bytes = if scale_format == HXNM_SCALE_F16 {
            HXNM_VOCAB * 2
        } else {
            HXNM_VOCAB * 4
        };
        let word_emb_at = sec_emb;
        let word_scales_at = word_emb_at
            .checked_add(HXNM_VOCAB * HXNM_D_EMB)
            .ok_or(HxnmError::SizeMismatch)?;
        let unigram_bias_at = word_scales_at
            .checked_add(word_scale_bytes)
            .ok_or(HxnmError::SizeMismatch)?;
        let oov_emb_at = unigram_bias_at
            .checked_add(HXNM_VOCAB * 2)
            .ok_or(HxnmError::SizeMismatch)?;
        let oov_scales_at = oov_emb_at
            .checked_add(HXNM_OOV * HXNM_D_EMB)
            .ok_or(HxnmError::SizeMismatch)?;
        let up_w_at = oov_scales_at
            .checked_add(HXNM_OOV * 4)
            .ok_or(HxnmError::SizeMismatch)?;
        let up_scales_at = up_w_at
            .checked_add(HXNM_D_IN * HXNM_D_EMB)
            .ok_or(HxnmError::SizeMismatch)?;
        let up_bias_at = up_scales_at
            .checked_add(HXNM_D_IN * 4)
            .ok_or(HxnmError::SizeMismatch)?;
        let emb_end = up_bias_at
            .checked_add(HXNM_D_IN * 4)
            .ok_or(HxnmError::SizeMismatch)?;

        let l1_w_at = sec_l1;
        let l1_scales_at = l1_w_at
            .checked_add(HXNM_GATE_ROWS * HXNM_L1_COLS)
            .ok_or(HxnmError::SizeMismatch)?;
        let l1_bias_at = l1_scales_at
            .checked_add(HXNM_GATE_ROWS * 4)
            .ok_or(HxnmError::SizeMismatch)?;
        let l1_end = l1_bias_at
            .checked_add(HXNM_GATE_ROWS * 4)
            .ok_or(HxnmError::SizeMismatch)?;

        let l2_w_at = sec_l2;
        let l2_scales_at = l2_w_at
            .checked_add(HXNM_GATE_ROWS * HXNM_L2_COLS)
            .ok_or(HxnmError::SizeMismatch)?;
        let l2_bias_at = l2_scales_at
            .checked_add(HXNM_GATE_ROWS * 4)
            .ok_or(HxnmError::SizeMismatch)?;
        let l2_end = l2_bias_at
            .checked_add(HXNM_GATE_ROWS * 4)
            .ok_or(HxnmError::SizeMismatch)?;

        let head_w_at = sec_head;
        let head_scales_at = head_w_at
            .checked_add(HXNM_D_EMB * HXNM_H)
            .ok_or(HxnmError::SizeMismatch)?;
        let head_bias_at = head_scales_at
            .checked_add(HXNM_D_EMB * 4)
            .ok_or(HxnmError::SizeMismatch)?;
        let head_end = head_bias_at
            .checked_add(HXNM_D_EMB * 4)
            .ok_or(HxnmError::SizeMismatch)?;

        if emb_end > sec_l1 || l1_end > sec_l2 || l2_end > sec_head || head_end > total {
            return Err(HxnmError::SizeMismatch);
        }

        let mut language = [0u8; 4];
        let mut lang_len = 0usize;
        for &b in &data[60..64] {
            if b != 0 {
                language[lang_len] = b;
                lang_len += 1;
            }
        }

        Ok(Self {
            data,
            kernel: Kernel::Auto,
            scale_format,
            language,
            lang_len,
            word_emb_at,
            word_scales_at,
            unigram_bias_at,
            oov_emb_at,
            oov_scales_at,
            up_w_at,
            up_scales_at,
            up_bias_at,
            l1_w_at,
            l1_scales_at,
            l1_bias_at,
            l2_w_at,
            l2_scales_at,
            l2_bias_at,
            head_w_at,
            head_scales_at,
            head_bias_at,
        })
    }

    #[inline]
    pub fn with_kernel(mut self, kernel: Kernel) -> Self {
        self.kernel = kernel;
        self
    }

    #[inline]
    pub fn kernel(&self) -> Kernel {
        self.kernel
    }

    #[inline]
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn language(&self) -> &str {
        core::str::from_utf8(&self.language[..self.lang_len]).unwrap_or("")
    }

    pub fn init_state(&self, state: &mut HxnmState) {
        *state = HxnmState::zeroed();
        state.query = self.project_head(&state.h2);
    }

    #[inline]
    fn word_scale_q16(&self, wid: usize) -> i32 {
        if self.scale_format == HXNM_SCALE_F16 {
            f16_bits_to_q16(read_u16_le(self.data, self.word_scales_at + 2 * wid))
        } else {
            f32_bits_to_q16(read_u32_le(self.data, self.word_scales_at + 4 * wid))
        }
    }

    #[inline]
    fn unigram_bias_q8(&self, wid: usize) -> i32 {
        i32::from(read_i16_le(self.data, self.unigram_bias_at + 2 * wid))
    }

    #[inline]
    fn score_from_dot(&self, dot: i32, q_scale_q16: u32, w_scale_q16: i32, bias_q8: i32) -> i32 {
        let prod_q32 = i128::from(q_scale_q16) * i128::from(w_scale_q16);
        let logit_q8 = (i128::from(dot) * prod_q32) >> 24;
        (logit_q8 + i128::from(bias_q8)).clamp(i128::from(i32::MIN / 2), i128::from(i32::MAX / 2))
            as i32
    }

    #[inline]
    pub fn score_single(&self, q_prev: &PreWordQuery, word_id: u32) -> i32 {
        let wid = word_id as usize;
        if wid < HXNM_VOCAB {
            let row = &self.data[self.word_emb_at + wid * HXNM_D_EMB..][..HXNM_D_EMB];
            let dot = dot32_i8(&q_prev.q, row, self.kernel);
            self.score_from_dot(
                dot,
                q_prev.scale_q16,
                self.word_scale_q16(wid),
                self.unigram_bias_q8(wid),
            )
        } else {
            let slot = wid % HXNM_OOV;
            let row = &self.data[self.oov_emb_at + slot * HXNM_D_EMB..][..HXNM_D_EMB];
            let dot = dot32_i8(&q_prev.q, row, self.kernel);
            let oov_scale = f32_bits_to_q16(read_u32_le(self.data, self.oov_scales_at + 4 * slot));
            self.score_from_dot(dot, q_prev.scale_q16, oov_scale, -3072)
        }
    }

    /// Score `K` candidates (e.g. `K = 32`) against `q_prev` using `K × 32` int8 dot products
    /// (`0` recurrent LSTM steps!).
    #[inline]
    pub fn score_candidates<const K: usize>(
        &self,
        q_prev: &PreWordQuery,
        candidate_ids: &[u32; K],
    ) -> [i32; K] {
        let mut out = [0i32; K];
        for (dst, &cid) in out.iter_mut().zip(candidate_ids.iter()) {
            *dst = self.score_single(q_prev, cid);
        }
        out
    }

    pub fn score_candidates_slice(
        &self,
        q_prev: &PreWordQuery,
        candidate_ids: &[u32],
        out_scores: &mut [i32],
    ) -> usize {
        let n = candidate_ids.len().min(out_scores.len());
        for (dst, &cid) in out_scores[..n].iter_mut().zip(candidate_ids[..n].iter()) {
            *dst = self.score_single(q_prev, cid);
        }
        n
    }

    /// Encode an OOV token via deterministic char-trigram + morphological suffix hashing over
    /// `OOV[2304 × 32]` (`0..256` suffix slots + `256..2304` char-trigram slots).
    pub fn encode_oov_bytes(&self, bytes: &[u8]) -> [i8; HXNM_D_EMB] {
        let mut acc = [0i32; HXNM_D_EMB];
        let mut count = 0i32;

        if !bytes.is_empty() {
            let suf_start = bytes.len().saturating_sub(3);
            let suf_slot = (fnv1a32(&bytes[suf_start..]) as usize) % HXNM_OOV_SUFFIXES;
            let row = &self.data[self.oov_emb_at + suf_slot * HXNM_D_EMB..][..HXNM_D_EMB];
            for (a, &rb) in acc.iter_mut().zip(row.iter()) {
                *a += i32::from(rb as i8);
            }
            count += 1;
        }

        let mut padded = [b'^'; 34];
        let copy_len = bytes.len().min(32);
        for (dst, &src) in padded[1..1 + copy_len]
            .iter_mut()
            .zip(bytes[..copy_len].iter())
        {
            *dst = src.to_ascii_lowercase();
        }
        padded[1 + copy_len] = b'$';
        let total = copy_len + 2;
        if total >= 3 {
            for i in 0..(total - 2) {
                let h = fnv1a32(&padded[i..i + 3]) as usize;
                let slot = HXNM_OOV_SUFFIXES + (h % HXNM_OOV_TRIGRAMS);
                let row = &self.data[self.oov_emb_at + slot * HXNM_D_EMB..][..HXNM_D_EMB];
                for (a, &rb) in acc.iter_mut().zip(row.iter()) {
                    *a += i32::from(rb as i8);
                }
                count += 1;
            }
        }

        let mut out = [0i8; HXNM_D_EMB];
        if count > 0 {
            for (dst, &a) in out.iter_mut().zip(acc.iter()) {
                let avg = if a >= 0 {
                    (a + count / 2) / count
                } else {
                    (a - count / 2) / count
                };
                *dst = avg.clamp(-127, 127) as i8;
            }
        }
        out
    }

    /// Advance 1 CIFG-LSTM step on Space commit using `word_id` (`0..20,000` vocab or OOV slot).
    pub fn step(&self, prev_state: &HxnmState, word_id: u32, next_state: &mut HxnmState) {
        let mut emb = [0i8; HXNM_D_EMB];
        let wid = word_id as usize;
        let src = if wid < HXNM_VOCAB {
            &self.data[self.word_emb_at + wid * HXNM_D_EMB..][..HXNM_D_EMB]
        } else {
            let slot = wid % HXNM_OOV;
            &self.data[self.oov_emb_at + slot * HXNM_D_EMB..][..HXNM_D_EMB]
        };
        for (dst, &b) in emb.iter_mut().zip(src.iter()) {
            *dst = b as i8;
        }
        self.step_with_embedding(prev_state, &emb, word_id, next_state);
    }

    /// Advance 1 CIFG-LSTM step for an arbitrary OOV word string/bytes via `OOV[2304 × 32]`.
    pub fn step_oov_bytes(
        &self,
        prev_state: &HxnmState,
        oov_bytes: &[u8],
        next_state: &mut HxnmState,
    ) {
        let emb = self.encode_oov_bytes(oov_bytes);
        let pseudo_id = HXNM_VOCAB as u32 + (fnv1a32(oov_bytes) % (HXNM_OOV as u32));
        self.step_with_embedding(prev_state, &emb, pseudo_id, next_state);
    }

    fn step_with_embedding(
        &self,
        prev_state: &HxnmState,
        emb: &[i8; HXNM_D_EMB],
        word_id: u32,
        next_state: &mut HxnmState,
    ) {
        let mut up_dots = [0i32; HXNM_D_IN];
        let up_w = &self.data[self.up_w_at..self.up_w_at + HXNM_D_IN * HXNM_D_EMB];
        gemv_i8(up_w, HXNM_D_EMB, emb, &mut up_dots, self.kernel);

        let mut in1 = [0i8; HXNM_L1_COLS];
        for (i, &dot) in up_dots.iter().enumerate() {
            let bias = read_i32_le(self.data, self.up_bias_at + 4 * i);
            let scale_q28 = f32_bits_to_q28(read_u32_le(self.data, self.up_scales_at + 4 * i));
            in1[i] = q14_to_q7_i8(tanh_q14_from_q4(scaled_to_q4(
                dot.saturating_add(bias),
                scale_q28,
            )));
        }
        for (dst, &h) in in1[HXNM_D_IN..].iter_mut().zip(prev_state.h1.iter()) {
            *dst = q14_to_q7_i8(h);
        }

        let mut gates = [0i32; HXNM_GATE_ROWS];
        let l1_w = &self.data[self.l1_w_at..self.l1_w_at + HXNM_GATE_ROWS * HXNM_L1_COLS];
        gemv_i8(l1_w, HXNM_L1_COLS, &in1, &mut gates, self.kernel);
        self.apply_cifg_gates(
            &gates,
            self.l1_scales_at,
            self.l1_bias_at,
            &prev_state.c1,
            &mut next_state.h1,
            &mut next_state.c1,
        );

        let mut in2 = [0i8; HXNM_L2_COLS];
        for j in 0..HXNM_H {
            in2[j] = q14_to_q7_i8(next_state.h1[j]);
            in2[HXNM_H + j] = q14_to_q7_i8(prev_state.h2[j]);
        }
        let l2_w = &self.data[self.l2_w_at..self.l2_w_at + HXNM_GATE_ROWS * HXNM_L2_COLS];
        gemv_i8(l2_w, HXNM_L2_COLS, &in2, &mut gates, self.kernel);
        self.apply_cifg_gates(
            &gates,
            self.l2_scales_at,
            self.l2_bias_at,
            &prev_state.c2,
            &mut next_state.h2,
            &mut next_state.c2,
        );

        next_state.query = self.project_head(&next_state.h2);
        next_state.word_id = word_id;
    }

    fn apply_cifg_gates(
        &self,
        dots: &[i32; HXNM_GATE_ROWS],
        scales_at: usize,
        bias_at: usize,
        c_prev: &[i16; HXNM_H],
        h_next: &mut [i16; HXNM_H],
        c_next: &mut [i16; HXNM_H],
    ) {
        for j in 0..HXNM_H {
            let g_idx = HXNM_H + j;
            let o_idx = 2 * HXNM_H + j;

            let zi = scaled_to_q4(
                dots[j].saturating_add(read_i32_le(self.data, bias_at + 4 * j)),
                f32_bits_to_q28(read_u32_le(self.data, scales_at + 4 * j)),
            );
            let zg = scaled_to_q4(
                dots[g_idx].saturating_add(read_i32_le(self.data, bias_at + 4 * g_idx)),
                f32_bits_to_q28(read_u32_le(self.data, scales_at + 4 * g_idx)),
            );
            let zo = scaled_to_q4(
                dots[o_idx].saturating_add(read_i32_le(self.data, bias_at + 4 * o_idx)),
                f32_bits_to_q28(read_u32_le(self.data, scales_at + 4 * o_idx)),
            );

            let i_q14 = i32::from(sigmoid_q14_from_q4(zi));
            let f_q14 = 16384 - i_q14;
            let g_q14 = i32::from(tanh_q14_from_q4(zg));
            let o_q14 = i32::from(sigmoid_q14_from_q4(zo));

            let f_term = (f_q14 * i32::from(c_prev[j]) + 8192) >> 14;
            let ig_prod = i_q14 * g_q14;
            let i_term = if ig_prod >= 0 {
                (ig_prod + 65536) >> 17
            } else {
                -(((-ig_prod) + 65536) >> 17)
            };
            let c_val = (f_term + i_term).clamp(-32767, 32767);
            c_next[j] = c_val as i16;

            let c_q4 = if c_val >= 0 {
                (c_val + 64) >> 7
            } else {
                -(((-c_val) + 64) >> 7)
            };
            let tanh_c_q14 = i32::from(tanh_q14_from_q4(c_q4));
            let h_prod = o_q14 * tanh_c_q14;
            let h_val = if h_prod >= 0 {
                (h_prod + 8192) >> 14
            } else {
                -(((-h_prod) + 8192) >> 14)
            };
            h_next[j] = h_val.clamp(-16384, 16384) as i16;
        }
    }

    fn project_head(&self, h2: &[i16; HXNM_H]) -> PreWordQuery {
        let mut h2_q7 = [0i8; HXNM_H];
        for (dst, &h) in h2_q7.iter_mut().zip(h2.iter()) {
            *dst = q14_to_q7_i8(h);
        }
        let mut dots = [0i32; HXNM_D_EMB];
        let head_w = &self.data[self.head_w_at..self.head_w_at + HXNM_D_EMB * HXNM_H];
        gemv_i8(head_w, HXNM_H, &h2_q7, &mut dots, self.kernel);

        let mut raw_q16 = [0i32; HXNM_D_EMB];
        let mut max_abs = 1i32;
        for (d, (&dot, dst)) in dots.iter().zip(raw_q16.iter_mut()).enumerate() {
            let bias = read_i32_le(self.data, self.head_bias_at + 4 * d);
            let scale_q28 = f32_bits_to_q28(read_u32_le(self.data, self.head_scales_at + 4 * d));
            let prod = i128::from(dot.saturating_add(bias)) * i128::from(scale_q28);
            let v_q16 = if prod >= 0 {
                (prod + 2048) >> 12
            } else {
                -((-prod + 2048) >> 12)
            };
            let clamped = v_q16.clamp(-16_777_216, 16_777_216) as i32;
            *dst = clamped;
            if clamped.abs() > max_abs {
                max_abs = clamped.abs();
            }
        }

        let scale_q16 = ((max_abs + 63) / 127).max(1) as u32;
        let denom = scale_q16 as i32;
        let mut q = [0i8; HXNM_D_EMB];
        for (dst, &v) in q.iter_mut().zip(raw_q16.iter()) {
            let qv = if v >= 0 {
                (v + denom / 2) / denom
            } else {
                (v - denom / 2) / denom
            };
            *dst = qv.clamp(-127, 127) as i8;
        }
        PreWordQuery { q, scale_q16 }
    }

    /// Exact causal 2-word retroactive score from `state_t_minus_2` for up to 6 `t-1` competitors.
    pub fn score_retroactive_2word(
        &self,
        state_t_minus_2: &HxnmState,
        prev_candidates: &[u32],
        curr_word: u32,
    ) -> ([i32; HXNM_MAX_RETRO], usize) {
        let n = prev_candidates.len().min(HXNM_MAX_RETRO);
        let mut joint = [0i32; HXNM_MAX_RETRO];
        let mut tmp_state = HxnmState::zeroed();
        for (dst, &cand) in joint[..n].iter_mut().zip(prev_candidates[..n].iter()) {
            let s1 = self.score_single(&state_t_minus_2.query, cand);
            self.step(state_t_minus_2, cand, &mut tmp_state);
            let s2 = self.score_single(&tmp_state.query, curr_word);
            *dst = s1.saturating_add(s2);
        }
        (joint, n)
    }

    /// Scan all `V = 20,000` words (skipping `<s>` = 0) and write top-`k` `(word_id, score)` pairs.
    pub fn next_word_top_k(
        &self,
        q_prev: &PreWordQuery,
        k: usize,
        out: &mut [(u32, i32)],
    ) -> usize {
        let cap = k.min(out.len()).min(16);
        if cap == 0 {
            return 0;
        }
        let mut count = 0usize;
        let mut min_score = i32::MIN;

        let mut insert = |wid: u32, score: i32, out: &mut [(u32, i32)]| {
            if count == cap && score <= min_score {
                return;
            }
            let mut pos = count;
            while pos > 0 && score > out[pos - 1].1 {
                pos -= 1;
            }
            if count < cap {
                count += 1;
            }
            let mut s = count - 1;
            while s > pos {
                out[s] = out[s - 1];
                s -= 1;
            }
            out[pos] = (wid, score);
            min_score = out[count - 1].1;
        };

        for wid in 1..4 {
            let row = &self.data[self.word_emb_at + wid * HXNM_D_EMB..][..HXNM_D_EMB];
            let dot = dot32_i8(&q_prev.q, row, self.kernel);
            let sc = self.score_from_dot(
                dot,
                q_prev.scale_q16,
                self.word_scale_q16(wid),
                self.unigram_bias_q8(wid),
            );
            insert(wid as u32, sc, out);
        }

        let mut wid = 4usize;
        while wid + 4 <= HXNM_VOCAB {
            let block = &self.data[self.word_emb_at + wid * HXNM_D_EMB..][..4 * HXNM_D_EMB];
            let dots = dot_rows4_32(&q_prev.q, block, self.kernel);
            for (lane, &dot) in dots.iter().enumerate() {
                let w = wid + lane;
                let sc = self.score_from_dot(
                    dot,
                    q_prev.scale_q16,
                    self.word_scale_q16(w),
                    self.unigram_bias_q8(w),
                );
                insert(w as u32, sc, out);
            }
            wid += 4;
        }
        count
    }
}

#[cfg(feature = "std")]
#[inline]
pub(crate) const fn align_up_page(n: usize) -> usize {
    (n + (HXNM_PAGE_BYTES - 1)) & !(HXNM_PAGE_BYTES - 1)
}

#[inline]
fn q14_to_q7_i8(v_q14: i16) -> i8 {
    let v = i32::from(v_q14);
    let q7 = if v >= 0 {
        (v + 64) >> 7
    } else {
        -(((-v) + 64) >> 7)
    };
    q7.clamp(-127, 127) as i8
}

#[inline]
fn scaled_to_q4(val: i32, scale_q28: i64) -> i32 {
    let prod = i128::from(val) * i128::from(scale_q28);
    let q4 = if prod >= 0 {
        (prod + (1 << 23)) >> 24
    } else {
        -((-prod + (1 << 23)) >> 24)
    };
    q4.clamp(-1024, 1024) as i32
}

#[inline]
fn fnv1a32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[inline]
fn read_u16_le(data: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([data[off], data[off + 1]])
}

#[inline]
fn read_i16_le(data: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([data[off], data[off + 1]])
}

#[inline]
fn read_u32_le(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}

#[inline]
fn read_i32_le(data: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}
