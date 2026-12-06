//! Deterministic integer LUTs (`sigmoid`, `tanh`) and bit-exact `int8 × int8 -> int32` kernels
//! (ARM64 NEON `vdotq_s32` 4-row unrolled GEMV + portable scalar reference).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kernel {
    /// Automatically selects ARM64 `sdot` (`vdotq_s32`) when available, otherwise scalar.
    Auto,
    /// Explicit ARM64 NEON `vdotq_s32` path (falls back to scalar on non-`aarch64` targets).
    Neon,
    /// Portable scalar `int8 × int8 -> int32` reference kernel.
    Scalar,
}

impl Kernel {
    #[inline]
    pub fn use_neon_sdot(self) -> bool {
        match self {
            Self::Scalar => false,
            Self::Neon => has_aarch64_sdot(),
            Self::Auto => has_aarch64_sdot(),
        }
    }
}

/// Returns `true` when ARMv8.2 `FEAT_DotProd` (`sdot` / `vdotq_s32`) is available.
///
/// On Apple `aarch64` targets (`target_vendor = "apple"`), `dotprod` is assumed unconditionally
/// because Hex requires Apple A12 Bionic+ (iOS 18+ deployment target, Armv8.3-A+) or Apple Silicon
/// M1+ (macOS, Armv8.5-A+), all of which implement hardware `dotprod`.
#[inline]
pub fn has_aarch64_sdot() -> bool {
    // Apple A12+ (iOS 18+) and all Apple Silicon Macs guarantee hardware `FEAT_DotProd`.
    #[cfg(all(
        target_arch = "aarch64",
        any(target_feature = "dotprod", target_vendor = "apple")
    ))]
    {
        true
    }
    #[cfg(all(
        target_arch = "aarch64",
        not(any(target_feature = "dotprod", target_vendor = "apple")),
        feature = "std"
    ))]
    {
        std::arch::is_aarch64_feature_detected!("dotprod")
    }
    #[cfg(all(
        target_arch = "aarch64",
        not(any(target_feature = "dotprod", target_vendor = "apple")),
        not(feature = "std")
    ))]
    {
        false
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        false
    }
}

/// 256-entry `sigmoid(x)` LUT in Q14 (`[0, 16384]`) over `x ∈ [-8.0, +7.9375]` (`step = 1/16`).
pub static SIGMOID_LUT_Q14: [i16; 256] = build_sigmoid_lut();

/// 256-entry `tanh(x)` LUT in Q14 (`[-16384, +16384]`) over `x ∈ [-8.0, +7.9375]` (`step = 1/16`).
pub static TANH_LUT_Q14: [i16; 256] = build_tanh_lut();

#[inline]
pub fn sigmoid_q14_from_q4(x_q4: i32) -> i16 {
    let idx = (x_q4.clamp(-128, 127) + 128) as usize;
    SIGMOID_LUT_Q14[idx]
}

#[inline]
pub fn tanh_q14_from_q4(x_q4: i32) -> i16 {
    let idx = (x_q4.clamp(-128, 127) + 128) as usize;
    TANH_LUT_Q14[idx]
}

const fn const_exp(x: f64) -> f64 {
    // Halve 5 times (`|u| <= 0.25`), evaluate 15-term Taylor series, then square 5 times.
    let u = x / 32.0;
    let mut sum = 1.0;
    let mut term = 1.0;
    let mut k = 1;
    while k <= 15 {
        term = term * u / (k as f64);
        sum += term;
        k += 1;
    }
    let e1 = sum * sum;
    let e2 = e1 * e1;
    let e3 = e2 * e2;
    let e4 = e3 * e3;
    e4 * e4
}

const fn round_i16(v: f64) -> i16 {
    if v >= 0.0 {
        (v + 0.5) as i16
    } else {
        (v - 0.5) as i16
    }
}

const fn build_sigmoid_lut() -> [i16; 256] {
    let mut lut = [0i16; 256];
    let mut i = 0;
    while i < 256 {
        let x = (i as f64 - 128.0) / 16.0;
        let s = 1.0 / (1.0 + const_exp(-x));
        lut[i] = round_i16(s * 16384.0);
        i += 1;
    }
    lut
}

const fn build_tanh_lut() -> [i16; 256] {
    let mut lut = [0i16; 256];
    let mut i = 0;
    while i < 256 {
        let x = (i as f64 - 128.0) / 16.0;
        let e2x = const_exp(2.0 * x);
        let t = (e2x - 1.0) / (e2x + 1.0);
        lut[i] = round_i16(t * 16384.0);
        i += 1;
    }
    lut
}

/// Convert IEEE-754 `f32` bits to signed `Q28` fixed-point (`round(val * 2^28)`), zero float ops.
#[inline]
pub fn f32_bits_to_q28(bits: u32) -> i64 {
    let sign = if (bits >> 31) != 0 { -1i64 } else { 1i64 };
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = i64::from(bits & 0x7F_FFFF);
    if exp == 0 || exp == 255 {
        return 0;
    }
    let sig = (1i64 << 23) | mant; // sig * 2^(exp - 150)
    let shift = exp - 122; // (exp - 150) + 28
    let mag = if shift >= 0 {
        if shift >= 36 {
            1i64 << 59
        } else {
            sig << (shift as u32)
        }
    } else {
        let r = (-shift) as u32;
        if r >= 62 {
            0
        } else {
            (sig + (1i64 << (r - 1))) >> r
        }
    };
    sign * mag
}

/// Convert IEEE-754 `f16` bits to signed `Q16` fixed-point (`round(val * 2^16)`), zero float ops.
#[inline]
pub fn f16_bits_to_q16(bits: u16) -> i32 {
    let sign = if (bits >> 15) != 0 { -1i32 } else { 1i32 };
    let exp = i32::from((bits >> 10) & 0x1F);
    let mant = i32::from(bits & 0x03FF);
    if exp == 0 {
        // Subnormal: mant * 2^-24 -> * 2^16 = mant >> 8
        return sign * ((mant + 128) >> 8);
    }
    if exp == 31 {
        return 0;
    }
    let sig = (1i32 << 10) | mant; // sig * 2^(exp - 25)
    let shift = exp - 9; // (exp - 25) + 16
    let mag = if shift >= 0 {
        if shift >= 20 {
            i32::MAX / 2
        } else {
            sig << (shift as u32)
        }
    } else {
        let r = (-shift) as u32;
        if r >= 30 {
            0
        } else {
            (sig + (1i32 << (r - 1))) >> r
        }
    };
    sign * mag
}

/// Convert IEEE-754 `f32` bits to signed `Q16` fixed-point (`round(val * 2^16)`).
#[inline]
pub fn f32_bits_to_q16(bits: u32) -> i32 {
    let q28 = f32_bits_to_q28(bits);
    let rounded = if q28 >= 0 {
        (q28 + 2048) >> 12
    } else {
        -((-q28 + 2048) >> 12)
    };
    rounded.clamp(i64::from(i32::MIN / 2), i64::from(i32::MAX / 2)) as i32
}

/// Portable scalar `int8 × int8 -> int32` dot product (length 32).
#[inline]
pub fn dot32_i8_scalar(a: &[i8; 32], b: &[u8]) -> i32 {
    assert!(a.as_slice().len() >= 32 && b.len() >= 32);
    let mut sum = 0i32;
    for (&av, &bv) in a.iter().zip(b[..32].iter()) {
        sum += i32::from(av) * i32::from(bv as i8);
    }
    sum
}

#[inline]
pub fn dot32_i8(a: &[i8; 32], b: &[u8], kernel: Kernel) -> i32 {
    assert!(a.as_slice().len() >= 32 && b.len() >= 32);
    #[cfg(target_arch = "aarch64")]
    if kernel.use_neon_sdot() {
        // SAFETY: `has_aarch64_sdot()` checked above and `a`/`b` have at least 32 bytes.
        return unsafe { dot32_i8_neon(a, b) };
    }
    let _ = kernel;
    dot32_i8_scalar(a, b)
}

#[inline]
pub fn dot_rows4_32(q: &[i8; 32], rows_128b: &[u8], kernel: Kernel) -> [i32; 4] {
    assert!(q.as_slice().len() >= 32 && rows_128b.len() >= 128);
    #[cfg(target_arch = "aarch64")]
    if kernel.use_neon_sdot() {
        // SAFETY: `has_aarch64_sdot()` checked above, `q` is 32 bytes, and `rows_128b` has >= 128 bytes.
        return unsafe { dot_rows4_32_neon(q, rows_128b) };
    }
    let _ = kernel;
    [
        dot32_i8_scalar(q, &rows_128b[0..32]),
        dot32_i8_scalar(q, &rows_128b[32..64]),
        dot32_i8_scalar(q, &rows_128b[64..96]),
        dot32_i8_scalar(q, &rows_128b[96..128]),
    ]
}

/// Matrix-vector product `out[r] = dot(weights[r * cols .. (r + 1) * cols], x[0..cols])`.
/// `cols` must be a multiple of 32 (`32`, `384`, `480`, `768`).
pub fn gemv_i8(weights: &[u8], cols: usize, x: &[i8], out: &mut [i32], kernel: Kernel) {
    assert!(
        cols.is_multiple_of(32)
            && x.len() == cols
            && out.len().checked_mul(cols) == Some(weights.len())
    );

    #[cfg(target_arch = "aarch64")]
    if kernel.use_neon_sdot() {
        // SAFETY: `has_aarch64_sdot()` checked and slice lengths verified by release `assert!` above.
        unsafe { gemv_i8_neon(weights, cols, x, out) };
        return;
    }
    let _ = kernel;
    gemv_i8_scalar(weights, cols, x, out);
}

pub fn gemv_i8_scalar(weights: &[u8], cols: usize, x: &[i8], out: &mut [i32]) {
    assert!(
        cols.is_multiple_of(32)
            && x.len() == cols
            && out.len().checked_mul(cols) == Some(weights.len())
    );
    for (r, slot) in out.iter_mut().enumerate() {
        let row = &weights[r * cols..(r + 1) * cols];
        let mut acc = 0i32;
        for (&wb, &xv) in row.iter().zip(x.iter()) {
            acc += i32::from(wb as i8) * i32::from(xv);
        }
        *slot = acc;
    }
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon,dotprod")]
unsafe fn dot32_i8_neon(a: &[i8; 32], b: &[u8]) -> i32 {
    use core::arch::aarch64::{vaddvq_s32, vdotq_s32, vdupq_n_s32, vld1q_s8};
    debug_assert!(b.len() >= 32);
    let ap = a.as_ptr();
    let bp = b.as_ptr().cast::<i8>();
    // SAFETY: `a` is 32 bytes and caller ensures `b.len() >= 32`.
    unsafe {
        let va0 = vld1q_s8(ap);
        let va1 = vld1q_s8(ap.add(16));
        let vb0 = vld1q_s8(bp);
        let vb1 = vld1q_s8(bp.add(16));
        let z = vdupq_n_s32(0);
        let s0 = vdotq_s32(z, va0, vb0);
        let s1 = vdotq_s32(s0, va1, vb1);
        vaddvq_s32(s1)
    }
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon,dotprod")]
unsafe fn dot_rows4_32_neon(q: &[i8; 32], rows_128b: &[u8]) -> [i32; 4] {
    use core::arch::aarch64::{vaddvq_s32, vdotq_s32, vdupq_n_s32, vld1q_s8};
    debug_assert!(rows_128b.len() >= 128);
    let qp = q.as_ptr();
    let rp = rows_128b.as_ptr().cast::<i8>();
    // SAFETY: `q` is 32 bytes and `rows_128b` is at least 128 bytes.
    unsafe {
        let vq0 = vld1q_s8(qp);
        let vq1 = vld1q_s8(qp.add(16));
        let z = vdupq_n_s32(0);

        let r0 = vdotq_s32(vdotq_s32(z, vld1q_s8(rp), vq0), vld1q_s8(rp.add(16)), vq1);
        let r1 = vdotq_s32(
            vdotq_s32(z, vld1q_s8(rp.add(32)), vq0),
            vld1q_s8(rp.add(48)),
            vq1,
        );
        let r2 = vdotq_s32(
            vdotq_s32(z, vld1q_s8(rp.add(64)), vq0),
            vld1q_s8(rp.add(80)),
            vq1,
        );
        let r3 = vdotq_s32(
            vdotq_s32(z, vld1q_s8(rp.add(96)), vq0),
            vld1q_s8(rp.add(112)),
            vq1,
        );
        [
            vaddvq_s32(r0),
            vaddvq_s32(r1),
            vaddvq_s32(r2),
            vaddvq_s32(r3),
        ]
    }
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon,dotprod")]
unsafe fn gemv_i8_neon(weights: &[u8], cols: usize, x: &[i8], out: &mut [i32]) {
    use core::arch::aarch64::{vaddq_s32, vaddvq_s32, vdotq_s32, vdupq_n_s32, vld1q_s8};
    let rows = out.len();
    let wp = weights.as_ptr().cast::<i8>();
    let xp = x.as_ptr();
    let mut r = 0usize;

    // 4-row × 32-col unrolled loop with 8 independent `int32x4_t` accumulators.
    while r + 4 <= rows {
        // SAFETY: `r + 4 <= rows` and `weights.len() == rows * cols`, `x.len() == cols`.
        unsafe {
            let p0 = wp.add(r * cols);
            let p1 = p0.add(cols);
            let p2 = p1.add(cols);
            let p3 = p2.add(cols);
            let mut a0 = vdupq_n_s32(0);
            let mut b0 = vdupq_n_s32(0);
            let mut a1 = vdupq_n_s32(0);
            let mut b1 = vdupq_n_s32(0);
            let mut a2 = vdupq_n_s32(0);
            let mut b2 = vdupq_n_s32(0);
            let mut a3 = vdupq_n_s32(0);
            let mut b3 = vdupq_n_s32(0);

            let mut c = 0usize;
            while c < cols {
                let vx0 = vld1q_s8(xp.add(c));
                let vx1 = vld1q_s8(xp.add(c + 16));
                a0 = vdotq_s32(a0, vld1q_s8(p0.add(c)), vx0);
                b0 = vdotq_s32(b0, vld1q_s8(p0.add(c + 16)), vx1);
                a1 = vdotq_s32(a1, vld1q_s8(p1.add(c)), vx0);
                b1 = vdotq_s32(b1, vld1q_s8(p1.add(c + 16)), vx1);
                a2 = vdotq_s32(a2, vld1q_s8(p2.add(c)), vx0);
                b2 = vdotq_s32(b2, vld1q_s8(p2.add(c + 16)), vx1);
                a3 = vdotq_s32(a3, vld1q_s8(p3.add(c)), vx0);
                b3 = vdotq_s32(b3, vld1q_s8(p3.add(c + 16)), vx1);
                c += 32;
            }
            out[r] = vaddvq_s32(vaddq_s32(a0, b0));
            out[r + 1] = vaddvq_s32(vaddq_s32(a1, b1));
            out[r + 2] = vaddvq_s32(vaddq_s32(a2, b2));
            out[r + 3] = vaddvq_s32(vaddq_s32(a3, b3));
        }
        r += 4;
    }

    while r < rows {
        // SAFETY: `r < rows` and `cols` is a multiple of 32.
        unsafe {
            let p = wp.add(r * cols);
            let mut a = vdupq_n_s32(0);
            let mut b = vdupq_n_s32(0);
            let mut c = 0usize;
            while c < cols {
                a = vdotq_s32(a, vld1q_s8(p.add(c)), vld1q_s8(xp.add(c)));
                b = vdotq_s32(b, vld1q_s8(p.add(c + 16)), vld1q_s8(xp.add(c + 16)));
                c += 32;
            }
            out[r] = vaddvq_s32(vaddq_s32(a, b));
        }
        r += 1;
    }
}
