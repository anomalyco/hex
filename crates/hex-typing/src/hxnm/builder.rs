//! Deterministic synthetic `.hxnm` v1 image generator (`2,359,296` B = `2.25 MiB`, 16 KB aligned)
//! for H2/H4 hardware benchmarks and bit-exactness verification.

use super::{
    HXNM_D_EMB, HXNM_D_IN, HXNM_GATE_ROWS, HXNM_H, HXNM_L1_COLS, HXNM_L2_COLS, HXNM_MAGIC,
    HXNM_OOV, HXNM_PAGE_BYTES, HXNM_SCALE_F16, HXNM_SCALE_F32, HXNM_VERSION_V1, HXNM_VOCAB,
    align_up_page,
};
use std::vec::Vec;

#[inline]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn f32_to_f16_bits(val: f32) -> u16 {
    let b = val.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xFF) as i32 - 127 + 15;
    let mant = b & 0x7F_FFFF;
    if exp <= 0 {
        return sign;
    }
    if exp >= 31 {
        return sign | 0x7BFF;
    }
    sign | ((exp as u16) << 10) | ((mant >> 13) as u16)
}

/// Build a deterministic `HXNM` v1 binary image with realistic QAT weight/scale/bias distributions.
/// With `use_f16_word_scales = false` (`f32` per-row scales), total size is `2,359,296` bytes
/// (`144 × 16 KB = 2.250000 MiB`); with `true` (`f16` scales), `2,310,144` bytes (`2.203 MiB`).
pub fn build_synthetic_hxnm_v1(seed: u64, language: &str, use_f16_word_scales: bool) -> Vec<u8> {
    let mut rng = seed;
    let scale_fmt = if use_f16_word_scales {
        HXNM_SCALE_F16
    } else {
        HXNM_SCALE_F32
    };
    let word_scale_bytes = if use_f16_word_scales {
        HXNM_VOCAB * 2
    } else {
        HXNM_VOCAB * 4
    };

    let sec_emb_raw = HXNM_VOCAB * HXNM_D_EMB
        + word_scale_bytes
        + HXNM_VOCAB * 2
        + HXNM_OOV * HXNM_D_EMB
        + HXNM_OOV * 4
        + HXNM_D_IN * HXNM_D_EMB
        + HXNM_D_IN * 4
        + HXNM_D_IN * 4;
    let sec_l1_raw = HXNM_GATE_ROWS * HXNM_L1_COLS + HXNM_GATE_ROWS * 4 + HXNM_GATE_ROWS * 4;
    let sec_l2_raw = HXNM_GATE_ROWS * HXNM_L2_COLS + HXNM_GATE_ROWS * 4 + HXNM_GATE_ROWS * 4;
    let sec_head_raw = HXNM_D_EMB * HXNM_H + HXNM_D_EMB * 4 + HXNM_D_EMB * 4;

    let sec_emb_off = HXNM_PAGE_BYTES;
    let sec_l1_off = sec_emb_off + align_up_page(sec_emb_raw);
    let sec_l2_off = sec_l1_off + align_up_page(sec_l1_raw);
    let sec_head_off = sec_l2_off + align_up_page(sec_l2_raw);
    let total_bytes = sec_head_off + align_up_page(sec_head_raw);

    let mut out = std::vec![0u8; total_bytes];

    // Header (Page 0).
    let put_u32 = |buf: &mut [u8], off: usize, v: u32| {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    };
    put_u32(&mut out, 0, HXNM_MAGIC);
    put_u32(&mut out, 4, HXNM_VERSION_V1);
    put_u32(&mut out, 8, HXNM_PAGE_BYTES as u32);
    put_u32(&mut out, 12, HXNM_VOCAB as u32);
    put_u32(&mut out, 16, HXNM_OOV as u32);
    put_u32(&mut out, 20, HXNM_D_EMB as u32);
    put_u32(&mut out, 24, HXNM_D_IN as u32);
    put_u32(&mut out, 28, HXNM_H as u32);
    put_u32(&mut out, 32, 2);
    put_u32(&mut out, 36, scale_fmt);
    put_u32(&mut out, 40, sec_emb_off as u32);
    put_u32(&mut out, 44, sec_l1_off as u32);
    put_u32(&mut out, 48, sec_l2_off as u32);
    put_u32(&mut out, 52, sec_head_off as u32);
    put_u32(&mut out, 56, total_bytes as u32);
    for (i, &b) in language.as_bytes().iter().take(4).enumerate() {
        out[60 + i] = b;
    }

    let fill_i8 = |buf: &mut [u8], rng: &mut u64| {
        let mut i = 0usize;
        while i + 8 <= buf.len() {
            let r = splitmix64(rng).to_le_bytes();
            for (k, &rb) in r.iter().enumerate() {
                let v = (rb as i8).max(-127);
                buf[i + k] = v as u8;
            }
            i += 8;
        }
        while i < buf.len() {
            let v = ((splitmix64(rng) & 0xFF) as i8).max(-127);
            buf[i] = v as u8;
            i += 1;
        }
    };

    // Section 1: Embeddings + OOV + Up-Projection.
    let mut pos = sec_emb_off;
    fill_i8(&mut out[pos..pos + HXNM_VOCAB * HXNM_D_EMB], &mut rng);
    pos += HXNM_VOCAB * HXNM_D_EMB;

    for v in 0..HXNM_VOCAB {
        let jitter = ((splitmix64(&mut rng) & 0x3FF) as f32) * 1e-6;
        let scale = 0.0045 + jitter + (1.0 / (100.0 + v as f32)) * 0.002;
        if use_f16_word_scales {
            let bits = f32_to_f16_bits(scale);
            out[pos..pos + 2].copy_from_slice(&bits.to_le_bytes());
            pos += 2;
        } else {
            out[pos..pos + 4].copy_from_slice(&scale.to_bits().to_le_bytes());
            pos += 4;
        }
    }

    // Zipf-shaped Q8 log-prior unigram bias (`i16`, higher = commoner).
    for v in 0..HXNM_VOCAB {
        let bias: i16 = if v == 0 {
            -4096
        } else {
            let rank_pen = ((v as f32 + 4.0).ln() * 190.0) as i32;
            (-rank_pen).clamp(-8192, 0) as i16
        };
        out[pos..pos + 2].copy_from_slice(&bias.to_le_bytes());
        pos += 2;
    }

    fill_i8(&mut out[pos..pos + HXNM_OOV * HXNM_D_EMB], &mut rng);
    pos += HXNM_OOV * HXNM_D_EMB;
    for _ in 0..HXNM_OOV {
        let scale: f32 = 0.0040 + ((splitmix64(&mut rng) & 0xFF) as f32) * 2e-6;
        out[pos..pos + 4].copy_from_slice(&scale.to_bits().to_le_bytes());
        pos += 4;
    }

    fill_i8(&mut out[pos..pos + HXNM_D_IN * HXNM_D_EMB], &mut rng);
    pos += HXNM_D_IN * HXNM_D_EMB;
    for _ in 0..HXNM_D_IN {
        let scale: f32 = 1.0 / (127.0 * 32.0);
        out[pos..pos + 4].copy_from_slice(&scale.to_bits().to_le_bytes());
        pos += 4;
    }
    for _ in 0..HXNM_D_IN {
        let b = ((splitmix64(&mut rng) as i32) % 512) - 256;
        out[pos..pos + 4].copy_from_slice(&b.to_le_bytes());
        pos += 4;
    }

    // Section 2: CIFG-LSTM Layer 1.
    let fill_lstm_section = |out: &mut [u8], base: usize, cols: usize, rng: &mut u64| {
        let mut p = base;
        let w_len = HXNM_GATE_ROWS * cols;
        fill_i8(&mut out[p..p + w_len], rng);
        p += w_len;
        let base_scale = 1.0 / (127.0 * (cols as f32).sqrt() * 24.0);
        for _ in 0..HXNM_GATE_ROWS {
            let s = base_scale * (0.85 + ((splitmix64(rng) & 0xFF) as f32) * 0.0012);
            out[p..p + 4].copy_from_slice(&s.to_bits().to_le_bytes());
            p += 4;
        }
        for row in 0..HXNM_GATE_ROWS {
            // Slight negative bias on input gate `i` (`0..H`) -> `f = 1 - i` remembers context!
            let gate_offset = if row < HXNM_H { -1200 } else { 0 };
            let b = gate_offset + ((splitmix64(rng) as i32) % 600);
            out[p..p + 4].copy_from_slice(&b.to_le_bytes());
            p += 4;
        }
    };
    fill_lstm_section(&mut out, sec_l1_off, HXNM_L1_COLS, &mut rng);
    fill_lstm_section(&mut out, sec_l2_off, HXNM_L2_COLS, &mut rng);

    // Section 4: Head projection (`32 × 384`).
    let mut hp = sec_head_off;
    fill_i8(&mut out[hp..hp + HXNM_D_EMB * HXNM_H], &mut rng);
    hp += HXNM_D_EMB * HXNM_H;
    for _ in 0..HXNM_D_EMB {
        let s: f32 = 1.0 / (127.0 * 96.0);
        out[hp..hp + 4].copy_from_slice(&s.to_bits().to_le_bytes());
        hp += 4;
    }
    for _ in 0..HXNM_D_EMB {
        let b = ((splitmix64(&mut rng) as i32) % 400) - 200;
        out[hp..hp + 4].copy_from_slice(&b.to_le_bytes());
        hp += 4;
    }

    out
}
