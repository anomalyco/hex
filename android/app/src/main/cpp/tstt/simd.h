/* Tiny 4-lane SIMD abstraction so every kernel is written once.
 *   vf  : 4 x f32            vi : 4 x i32 accumulator        vb : 16 x i8 operand (pre-widened where needed)
 * Backends: ARM NEON (+dotprod if available), x86 AVX2+FMA (+AVX-VNNI), WASM SIMD128 (+relaxed SIMD), portable scalar.
 * Define TSTT_SCALAR to force the scalar reference path. Define TSTT_NO_DOTPROD to use the ARMv8.0 int8 path even
 * when the compiler targets dotprod (Apple clang's default arm64 target does).
 *
 * Numerics contract (checked by tests/test_kernels.c):
 *   vf_exp       bit-identical to tstt_fexp on the same platform (same operations, same FMA contraction)
 *   vf_qstore16  bit-identical to lrintf (round half to even) + saturation to int8
 *   vf_hsum4     lane i = (a_i0 + a_i1) + (a_i2 + a_i3), the same association as the scalar vf_sum
 *   vf_max(a, b) = a > b ? a : b   (so a NaN in a yields b) */
#ifndef TSTT_SIMD_H
#define TSTT_SIMD_H
#include <math.h>
#include <stdint.h>
#include <string.h>
#include "internal.h"

#define TSTT_EXP_LO (-87.0f)
#define TSTT_EXP_HI 88.0f
#define TSTT_LOG2E 1.44269504088896341f
#define TSTT_EXP_C1 0.693359375f
#define TSTT_EXP_C2 2.12194440e-4f

#if defined(TSTT_SCALAR)
#define TSTT_SCALAR_PATH 1
#elif defined(__ARM_NEON) || defined(__ARM_NEON__)
#include <arm_neon.h>
#if defined(__ARM_FEATURE_DOTPROD) && !defined(TSTT_NO_DOTPROD) && defined(__ARM_FEATURE_FP16_VECTOR_ARITHMETIC)
#define TSTT_SIMD_NAME "neon+dotprod+fp16"
#define TSTT_USE_SDOT 1
#define TSTT_USE_FP16 1 /* f16 GEMM (kernels.c gemm_f16) */
#elif defined(__ARM_FEATURE_DOTPROD) && !defined(TSTT_NO_DOTPROD)
#define TSTT_SIMD_NAME "neon+dotprod"
#define TSTT_USE_SDOT 1
#else
#define TSTT_SIMD_NAME "neon"
#endif
typedef float32x4_t vf;
typedef int32x4_t vi;
typedef int8x16_t vb;
static inline vf vf_zero(void) { return vdupq_n_f32(0.f); }
static inline vf vf_set1(float s) { return vdupq_n_f32(s); }
static inline vf vf_load(const float *p) { return vld1q_f32(p); }
static inline void vf_store(float *p, vf a) { vst1q_f32(p, a); }
static inline vf vf_fma(vf acc, vf a, vf b) { return vfmaq_f32(acc, a, b); }
static inline vf vf_fma_s(vf acc, vf a, float s) { return vfmaq_n_f32(acc, a, s); }
static inline vf vf_add(vf a, vf b) { return vaddq_f32(a, b); }
static inline vf vf_sub(vf a, vf b) { return vsubq_f32(a, b); }
static inline vf vf_mul(vf a, vf b) { return vmulq_f32(a, b); }
static inline vf vf_div(vf a, vf b) { return vdivq_f32(a, b); }
static inline vf vf_mul_s(vf a, float s) { return vmulq_n_f32(a, s); }
static inline vf vf_abs(vf a) { return vabsq_f32(a); }
static inline vf vf_max(vf a, vf b) { return vbslq_f32(vcgtq_f32(a, b), a, b); }
static inline float vf_sum(vf a) { return vaddvq_f32(a); }
static inline float vf_hmax(vf a) { return vmaxvq_f32(a); }
static inline vf vf_hsum4(vf a, vf b, vf c, vf d) { return vpaddq_f32(vpaddq_f32(a, b), vpaddq_f32(c, d)); }
static inline vf vf_exp(vf x) {
    x = vbslq_f32(vcgtq_f32(x, vdupq_n_f32(TSTT_EXP_LO)), x, vdupq_n_f32(TSTT_EXP_LO));
    x = vbslq_f32(vcltq_f32(x, vdupq_n_f32(TSTT_EXP_HI)), x, vdupq_n_f32(TSTT_EXP_HI));
    const vf h = vbslq_f32(vcgeq_f32(x, vdupq_n_f32(0.f)), vdupq_n_f32(0.5f), vdupq_n_f32(-0.5f));
    const int32x4_t ni = vcvtq_s32_f32(vfmaq_n_f32(h, x, TSTT_LOG2E));
    const vf n = vcvtq_f32_s32(ni);
    const vf r = vfmaq_n_f32(vfmsq_n_f32(x, n, TSTT_EXP_C1), n, TSTT_EXP_C2);
    vf p = vdupq_n_f32(1.9875691500E-4f);
    p = vfmaq_f32(vdupq_n_f32(1.3981999507E-3f), p, r);
    p = vfmaq_f32(vdupq_n_f32(8.3334519073E-3f), p, r);
    p = vfmaq_f32(vdupq_n_f32(4.1665795894E-2f), p, r);
    p = vfmaq_f32(vdupq_n_f32(1.6666665459E-1f), p, r);
    p = vfmaq_f32(vdupq_n_f32(5.0000001201E-1f), p, r);
    p = vaddq_f32(vfmaq_f32(r, vmulq_f32(p, r), r), vdupq_n_f32(1.f));
    return vmulq_f32(p, vreinterpretq_f32_s32(vshlq_n_s32(vaddq_s32(ni, vdupq_n_s32(127)), 23)));
}
static inline void vf_qstore16(int8_t *q, vf a, vf b, vf c, vf d) {
    const int16x8_t lo = vcombine_s16(vqmovn_s32(vcvtnq_s32_f32(a)), vqmovn_s32(vcvtnq_s32_f32(b)));
    const int16x8_t hi = vcombine_s16(vqmovn_s32(vcvtnq_s32_f32(c)), vqmovn_s32(vcvtnq_s32_f32(d)));
    vst1q_s8(q, vcombine_s8(vqmovn_s16(lo), vqmovn_s16(hi)));
}
static inline vi vi_zero(void) { return vdupq_n_s32(0); }
static inline vb vb_load(const int8_t *p) { return vld1q_s8(p); }
static inline vi vi_dot(vi acc, vb a, vb b) {
#if defined(TSTT_USE_SDOT)
    return vdotq_s32(acc, a, b);
#else
    acc = vpadalq_s16(acc, vmull_s8(vget_low_s8(a), vget_low_s8(b)));
    return vpadalq_s16(acc, vmull_high_s8(a, b));
#endif
}
static inline vf vi_to_vf(vi a) { return vcvtq_f32_s32(a); }
static inline int32_t vi_sum(vi a) { return vaddvq_s32(a); }
static inline vi vi_hsum4(vi a, vi b, vi c, vi d) { return vpaddq_s32(vpaddq_s32(a, b), vpaddq_s32(c, d)); }

#elif defined(__AVX2__) && defined(__FMA__)
#include <immintrin.h>
#if defined(__AVXVNNI__)
#define TSTT_SIMD_NAME "avx2+vnni"
#else
#define TSTT_SIMD_NAME "avx2"
#endif
typedef __m128 vf;
typedef __m128i vi;
typedef __m256i vb; /* 16 x i16 (sign-extended at load) */
static inline vf vf_zero(void) { return _mm_setzero_ps(); }
static inline vf vf_set1(float s) { return _mm_set1_ps(s); }
static inline vf vf_load(const float *p) { return _mm_loadu_ps(p); }
static inline void vf_store(float *p, vf a) { _mm_storeu_ps(p, a); }
static inline vf vf_fma(vf acc, vf a, vf b) { return _mm_fmadd_ps(a, b, acc); }
static inline vf vf_fma_s(vf acc, vf a, float s) { return _mm_fmadd_ps(a, _mm_set1_ps(s), acc); }
static inline vf vf_add(vf a, vf b) { return _mm_add_ps(a, b); }
static inline vf vf_sub(vf a, vf b) { return _mm_sub_ps(a, b); }
static inline vf vf_mul(vf a, vf b) { return _mm_mul_ps(a, b); }
static inline vf vf_div(vf a, vf b) { return _mm_div_ps(a, b); }
static inline vf vf_mul_s(vf a, float s) { return _mm_mul_ps(a, _mm_set1_ps(s)); }
static inline vf vf_abs(vf a) { return _mm_andnot_ps(_mm_set1_ps(-0.f), a); }
static inline vf vf_max(vf a, vf b) { return _mm_blendv_ps(b, a, _mm_cmp_ps(a, b, _CMP_GT_OQ)); }
static inline float vf_sum(vf a) {
    a = _mm_hadd_ps(a, a); /* (a0+a1), (a2+a3) */
    a = _mm_hadd_ps(a, a);
    return _mm_cvtss_f32(a);
}
static inline float vf_hmax(vf a) {
    a = _mm_max_ps(a, _mm_movehl_ps(a, a));
    a = _mm_max_ss(a, _mm_shuffle_ps(a, a, 1));
    return _mm_cvtss_f32(a);
}
static inline vf vf_hsum4(vf a, vf b, vf c, vf d) { return _mm_hadd_ps(_mm_hadd_ps(a, b), _mm_hadd_ps(c, d)); }
static inline vf vf_exp(vf x) {
    const vf lo = _mm_set1_ps(TSTT_EXP_LO), hi = _mm_set1_ps(TSTT_EXP_HI);
    x = _mm_blendv_ps(lo, x, _mm_cmp_ps(x, lo, _CMP_GT_OQ));
    x = _mm_blendv_ps(hi, x, _mm_cmp_ps(x, hi, _CMP_LT_OQ));
    const vf h = _mm_blendv_ps(_mm_set1_ps(-0.5f), _mm_set1_ps(0.5f), _mm_cmp_ps(x, _mm_setzero_ps(), _CMP_GE_OQ));
    const __m128i ni = _mm_cvttps_epi32(_mm_fmadd_ps(x, _mm_set1_ps(TSTT_LOG2E), h));
    const vf n = _mm_cvtepi32_ps(ni);
    const vf r = _mm_fmadd_ps(n, _mm_set1_ps(TSTT_EXP_C2), _mm_fnmadd_ps(n, _mm_set1_ps(TSTT_EXP_C1), x));
    vf p = _mm_set1_ps(1.9875691500E-4f);
    p = _mm_fmadd_ps(p, r, _mm_set1_ps(1.3981999507E-3f));
    p = _mm_fmadd_ps(p, r, _mm_set1_ps(8.3334519073E-3f));
    p = _mm_fmadd_ps(p, r, _mm_set1_ps(4.1665795894E-2f));
    p = _mm_fmadd_ps(p, r, _mm_set1_ps(1.6666665459E-1f));
    p = _mm_fmadd_ps(p, r, _mm_set1_ps(5.0000001201E-1f));
    p = _mm_add_ps(_mm_fmadd_ps(_mm_mul_ps(p, r), r, r), _mm_set1_ps(1.f));
    return _mm_mul_ps(p, _mm_castsi128_ps(_mm_slli_epi32(_mm_add_epi32(ni, _mm_set1_epi32(127)), 23)));
}
static inline void vf_qstore16(int8_t *q, vf a, vf b, vf c, vf d) {
    const __m128i lo = _mm_packs_epi32(_mm_cvtps_epi32(a), _mm_cvtps_epi32(b));
    const __m128i hi = _mm_packs_epi32(_mm_cvtps_epi32(c), _mm_cvtps_epi32(d));
    _mm_storeu_si128((__m128i *)q, _mm_packs_epi16(lo, hi));
}
static inline vi vi_zero(void) { return _mm_setzero_si128(); }
static inline vb vb_load(const int8_t *p) { return _mm256_cvtepi8_epi16(_mm_loadu_si128((const __m128i *)p)); }
static inline vi vi_dot(vi acc, vb a, vb b) {
    __m256i p = _mm256_madd_epi16(a, b);
    return _mm_add_epi32(acc, _mm_add_epi32(_mm256_castsi256_si128(p), _mm256_extracti128_si256(p, 1)));
}
static inline vf vi_to_vf(vi a) { return _mm_cvtepi32_ps(a); }
static inline int32_t vi_sum(vi a) {
    a = _mm_add_epi32(a, _mm_shuffle_epi32(a, 0x4e));
    a = _mm_add_epi32(a, _mm_shuffle_epi32(a, 0xb1));
    return _mm_cvtsi128_si32(a);
}
static inline vi vi_hsum4(vi a, vi b, vi c, vi d) { return _mm_hadd_epi32(_mm_hadd_epi32(a, b), _mm_hadd_epi32(c, d)); }
/* 8-lane exp for the 256-bit elementwise kernels (kernels.c, TSTT_X86_256): the same operations as vf_exp lane by lane,
 * so bit-identical to vf_exp and tstt_fexp */
#define TSTT_X86_256 1
static inline __m256 vf8_exp(__m256 x) {
    const __m256 lo = _mm256_set1_ps(TSTT_EXP_LO), hi = _mm256_set1_ps(TSTT_EXP_HI);
    x = _mm256_blendv_ps(lo, x, _mm256_cmp_ps(x, lo, _CMP_GT_OQ));
    x = _mm256_blendv_ps(hi, x, _mm256_cmp_ps(x, hi, _CMP_LT_OQ));
    const __m256 h = _mm256_blendv_ps(_mm256_set1_ps(-0.5f), _mm256_set1_ps(0.5f), _mm256_cmp_ps(x, _mm256_setzero_ps(), _CMP_GE_OQ));
    const __m256i ni = _mm256_cvttps_epi32(_mm256_fmadd_ps(x, _mm256_set1_ps(TSTT_LOG2E), h));
    const __m256 n = _mm256_cvtepi32_ps(ni);
    const __m256 r = _mm256_fmadd_ps(n, _mm256_set1_ps(TSTT_EXP_C2), _mm256_fnmadd_ps(n, _mm256_set1_ps(TSTT_EXP_C1), x));
    __m256 p = _mm256_set1_ps(1.9875691500E-4f);
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(1.3981999507E-3f));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(8.3334519073E-3f));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(4.1665795894E-2f));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(1.6666665459E-1f));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(5.0000001201E-1f));
    p = _mm256_add_ps(_mm256_fmadd_ps(_mm256_mul_ps(p, r), r, r), _mm256_set1_ps(1.f));
    return _mm256_mul_ps(p, _mm256_castsi256_ps(_mm256_slli_epi32(_mm256_add_epi32(ni, _mm256_set1_epi32(127)), 23)));
}
/* 32 int8 values: lrintf + saturation as vf_qstore16 (packs work per 128-bit lane; the permute restores the order),
 * optionally ^ 0x80 (unsigned x + 128 for gemm_q8u) */
static inline void vf8_qstore32(int8_t *q, __m256 a, __m256 b, __m256 c, __m256 d, __m256i x) {
    const __m256i ab = _mm256_packs_epi32(_mm256_cvtps_epi32(a), _mm256_cvtps_epi32(b)); /* a0-3 b0-3 | a4-7 b4-7 */
    const __m256i cd = _mm256_packs_epi32(_mm256_cvtps_epi32(c), _mm256_cvtps_epi32(d));
    const __m256i v = _mm256_packs_epi16(ab, cd); /* dwords: a0-3 b0-3 c0-3 d0-3 | a4-7 b4-7 c4-7 d4-7 */
    _mm256_storeu_si256((__m256i *)q, _mm256_xor_si256(_mm256_permutevar8x32_epi32(v, _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7)), x));
}

#elif defined(__wasm_simd128__)
#include <wasm_simd128.h>
typedef v128_t vf;
typedef v128_t vi;
#if defined(__wasm_relaxed_simd__)
/* Relaxed SIMD: i32x4.relaxed_dot_i8x16_i7x16_add_s (sdot on arm64, vpmaddubsw / vpdpbusd on x86). Its second
 * operand must be 7-bit (0..127) for the result to be the same on every engine, so the activation goes in as |x|
 * and the weight as w * sign(x) (exact: pair sums <= 2 * 127 * 127, no saturation; needs no -128 operands, which
 * the quantizers guarantee). The activation's |x| and sign mask are computed once per load (va). */
#define TSTT_SIMD_NAME "wasm-relaxed-simd"
#define TSTT_HAVE_VA 1
typedef v128_t vb;                     /* 16 x i8 */
typedef struct { v128_t abs, neg; } va; /* |x|, and 0xff where x < 0 */
static inline vb vb_load(const int8_t *p) { return wasm_v128_load(p); }
static inline va va_load(const int8_t *p) {
    const v128_t x = wasm_v128_load(p);
    va r = {wasm_i8x16_abs(x), wasm_i8x16_lt(x, wasm_i8x16_splat(0))};
    return r;
}
static inline vi vi_dota(vi acc, va a, vb w) { /* sum x * w = sum |x| * (w * sign(x)) */
    return wasm_i32x4_relaxed_dot_i8x16_i7x16_add(wasm_i8x16_sub(wasm_v128_xor(w, a.neg), a.neg), a.abs, acc);
}
static inline vi vi_dot(vi acc, vb a, vb b) { return vi_dota(acc, va_load((const int8_t *)&a), b); }
#else
#define TSTT_SIMD_NAME "wasm-simd128"
typedef v128_t vb; /* 16 x i8 */
#endif
static inline vf vf_zero(void) { return wasm_f32x4_splat(0.f); }
static inline vf vf_set1(float s) { return wasm_f32x4_splat(s); }
static inline vf vf_load(const float *p) { return wasm_v128_load(p); }
static inline void vf_store(float *p, vf a) { wasm_v128_store(p, a); }
static inline vf vf_fma(vf acc, vf a, vf b) { return wasm_f32x4_add(acc, wasm_f32x4_mul(a, b)); }
static inline vf vf_fma_s(vf acc, vf a, float s) { return wasm_f32x4_add(acc, wasm_f32x4_mul(a, wasm_f32x4_splat(s))); }
static inline vf vf_add(vf a, vf b) { return wasm_f32x4_add(a, b); }
static inline vf vf_sub(vf a, vf b) { return wasm_f32x4_sub(a, b); }
static inline vf vf_mul(vf a, vf b) { return wasm_f32x4_mul(a, b); }
static inline vf vf_div(vf a, vf b) { return wasm_f32x4_div(a, b); }
static inline vf vf_mul_s(vf a, float s) { return wasm_f32x4_mul(a, wasm_f32x4_splat(s)); }
static inline vf vf_abs(vf a) { return wasm_f32x4_abs(a); }
static inline vf vf_max(vf a, vf b) { return wasm_f32x4_pmax(b, a); } /* b < a ? a : b */
static inline float vf_sum(vf a) {
    return (wasm_f32x4_extract_lane(a, 0) + wasm_f32x4_extract_lane(a, 1)) +
           (wasm_f32x4_extract_lane(a, 2) + wasm_f32x4_extract_lane(a, 3));
}
static inline float vf_hmax(vf a) {
    a = wasm_f32x4_pmax(a, wasm_i32x4_shuffle(a, a, 2, 3, 0, 1));
    a = wasm_f32x4_pmax(a, wasm_i32x4_shuffle(a, a, 1, 0, 3, 2));
    return wasm_f32x4_extract_lane(a, 0);
}
static inline vf vf_hsum4(vf a, vf b, vf c, vf d) {
    const v128_t ab0 = wasm_i32x4_shuffle(a, b, 0, 2, 4, 6), ab1 = wasm_i32x4_shuffle(a, b, 1, 3, 5, 7);
    const v128_t cd0 = wasm_i32x4_shuffle(c, d, 0, 2, 4, 6), cd1 = wasm_i32x4_shuffle(c, d, 1, 3, 5, 7);
    const v128_t ab = wasm_f32x4_add(ab0, ab1), cd = wasm_f32x4_add(cd0, cd1); /* a0+a1 a2+a3 b0+b1 b2+b3 */
    return wasm_f32x4_add(wasm_i32x4_shuffle(ab, cd, 0, 2, 4, 6), wasm_i32x4_shuffle(ab, cd, 1, 3, 5, 7));
}
static inline vf vf_exp(vf x) {
    const vf lo = wasm_f32x4_splat(TSTT_EXP_LO), hi = wasm_f32x4_splat(TSTT_EXP_HI);
    x = wasm_f32x4_pmax(lo, x);
    x = wasm_f32x4_pmin(hi, x);
    const vf h = wasm_v128_bitselect(wasm_f32x4_splat(0.5f), wasm_f32x4_splat(-0.5f), wasm_f32x4_ge(x, wasm_f32x4_splat(0.f)));
    const v128_t ni = wasm_i32x4_trunc_sat_f32x4(wasm_f32x4_add(wasm_f32x4_mul(x, wasm_f32x4_splat(TSTT_LOG2E)), h));
    const vf n = wasm_f32x4_convert_i32x4(ni);
    const vf r = wasm_f32x4_add(wasm_f32x4_sub(x, wasm_f32x4_mul(n, wasm_f32x4_splat(TSTT_EXP_C1))),
                                wasm_f32x4_mul(n, wasm_f32x4_splat(TSTT_EXP_C2)));
    vf p = wasm_f32x4_splat(1.9875691500E-4f);
    p = wasm_f32x4_add(wasm_f32x4_mul(p, r), wasm_f32x4_splat(1.3981999507E-3f));
    p = wasm_f32x4_add(wasm_f32x4_mul(p, r), wasm_f32x4_splat(8.3334519073E-3f));
    p = wasm_f32x4_add(wasm_f32x4_mul(p, r), wasm_f32x4_splat(4.1665795894E-2f));
    p = wasm_f32x4_add(wasm_f32x4_mul(p, r), wasm_f32x4_splat(1.6666665459E-1f));
    p = wasm_f32x4_add(wasm_f32x4_mul(p, r), wasm_f32x4_splat(5.0000001201E-1f));
    p = wasm_f32x4_add(wasm_f32x4_add(wasm_f32x4_mul(wasm_f32x4_mul(p, r), r), r), wasm_f32x4_splat(1.f));
    return wasm_f32x4_mul(p, wasm_i32x4_shl(wasm_i32x4_add(ni, wasm_i32x4_splat(127)), 23));
}
static inline void vf_qstore16(int8_t *q, vf a, vf b, vf c, vf d) {
#define TSTT_QN(x) wasm_i32x4_trunc_sat_f32x4(wasm_f32x4_nearest(x))
    const v128_t lo = wasm_i16x8_narrow_i32x4(TSTT_QN(a), TSTT_QN(b)), hi = wasm_i16x8_narrow_i32x4(TSTT_QN(c), TSTT_QN(d));
#undef TSTT_QN
    wasm_v128_store(q, wasm_i8x16_narrow_i16x8(lo, hi));
}
static inline vi vi_zero(void) { return wasm_i32x4_splat(0); }
#if !defined(__wasm_relaxed_simd__)
static inline vb vb_load(const int8_t *p) { return wasm_v128_load(p); }
static inline vi vi_dot(vi acc, vb a, vb b) {
    const v128_t p = wasm_i16x8_add(wasm_i16x8_extmul_low_i8x16(a, b), wasm_i16x8_extmul_high_i8x16(a, b));
    return wasm_i32x4_add(acc, wasm_i32x4_extadd_pairwise_i16x8(p));
}
#endif
static inline vf vi_to_vf(vi a) { return wasm_f32x4_convert_i32x4(a); }
static inline int32_t vi_sum(vi a) {
    return wasm_i32x4_extract_lane(a, 0) + wasm_i32x4_extract_lane(a, 1) + wasm_i32x4_extract_lane(a, 2) +
           wasm_i32x4_extract_lane(a, 3);
}
static inline vi vi_hsum4(vi a, vi b, vi c, vi d) {
    const v128_t ab = wasm_i32x4_add(wasm_i32x4_shuffle(a, b, 0, 2, 4, 6), wasm_i32x4_shuffle(a, b, 1, 3, 5, 7));
    const v128_t cd = wasm_i32x4_add(wasm_i32x4_shuffle(c, d, 0, 2, 4, 6), wasm_i32x4_shuffle(c, d, 1, 3, 5, 7));
    return wasm_i32x4_add(wasm_i32x4_shuffle(ab, cd, 0, 2, 4, 6), wasm_i32x4_shuffle(ab, cd, 1, 3, 5, 7));
}
#else
#define TSTT_SCALAR_PATH 1
#endif

#ifdef TSTT_SCALAR_PATH
#if defined(__x86_64__) && !defined(TSTT_SCALAR)
#define TSTT_SIMD_NAME "x86-64-base" /* scalar code; the compiler may auto-vectorize it with SSE2 */
#else
#define TSTT_SIMD_NAME "scalar"
#endif
typedef struct { float v[4]; } vf;
typedef struct { int32_t v[4]; } vi;
typedef struct { int8_t v[16]; } vb;
static inline vf vf_zero(void) { vf r = {{0, 0, 0, 0}}; return r; }
static inline vf vf_set1(float s) { vf r = {{s, s, s, s}}; return r; }
static inline vf vf_load(const float *p) { vf r; memcpy(r.v, p, sizeof r.v); return r; }
static inline void vf_store(float *p, vf a) { memcpy(p, a.v, sizeof a.v); }
static inline vf vf_fma(vf acc, vf a, vf b) { for (int i = 0; i < 4; i++) acc.v[i] += a.v[i] * b.v[i]; return acc; }
static inline vf vf_fma_s(vf acc, vf a, float s) { for (int i = 0; i < 4; i++) acc.v[i] += a.v[i] * s; return acc; }
static inline vf vf_add(vf a, vf b) { for (int i = 0; i < 4; i++) a.v[i] += b.v[i]; return a; }
static inline vf vf_sub(vf a, vf b) { for (int i = 0; i < 4; i++) a.v[i] -= b.v[i]; return a; }
static inline vf vf_mul(vf a, vf b) { for (int i = 0; i < 4; i++) a.v[i] *= b.v[i]; return a; }
static inline vf vf_div(vf a, vf b) { for (int i = 0; i < 4; i++) a.v[i] /= b.v[i]; return a; }
static inline vf vf_mul_s(vf a, float s) { for (int i = 0; i < 4; i++) a.v[i] *= s; return a; }
static inline vf vf_abs(vf a) { for (int i = 0; i < 4; i++) a.v[i] = fabsf(a.v[i]); return a; }
static inline vf vf_max(vf a, vf b) { for (int i = 0; i < 4; i++) a.v[i] = a.v[i] > b.v[i] ? a.v[i] : b.v[i]; return a; }
static inline float vf_sum(vf a) { return (a.v[0] + a.v[1]) + (a.v[2] + a.v[3]); }
static inline float vf_hmax(vf a) {
    float m = a.v[0];
    for (int i = 1; i < 4; i++) m = a.v[i] > m ? a.v[i] : m;
    return m;
}
static inline vf vf_hsum4(vf a, vf b, vf c, vf d) { vf r = {{vf_sum(a), vf_sum(b), vf_sum(c), vf_sum(d)}}; return r; }
static inline vf vf_exp(vf x) { for (int i = 0; i < 4; i++) x.v[i] = tstt_fexp(x.v[i]); return x; }
static inline void vf_qstore16(int8_t *q, vf a, vf b, vf c, vf d) {
    const vf *s[4] = {&a, &b, &c, &d};
    for (int j = 0; j < 4; j++)
        for (int i = 0; i < 4; i++) {
            long v = lrintf(s[j]->v[i]);
            q[4 * j + i] = (int8_t)(v > 127 ? 127 : v < -128 ? -128 : v);
        }
}
static inline vi vi_zero(void) { vi r = {{0, 0, 0, 0}}; return r; }
static inline vb vb_load(const int8_t *p) { vb r; memcpy(r.v, p, 16); return r; }
static inline vi vi_dot(vi acc, vb a, vb b) {
    for (int i = 0; i < 16; i++) acc.v[i >> 2] += (int32_t)a.v[i] * b.v[i];
    return acc;
}
static inline vf vi_to_vf(vi a) { vf r; for (int i = 0; i < 4; i++) r.v[i] = (float)a.v[i]; return r; }
static inline int32_t vi_sum(vi a) { return a.v[0] + a.v[1] + a.v[2] + a.v[3]; }
static inline vi vi_hsum4(vi a, vi b, vi c, vi d) { vi r = {{vi_sum(a), vi_sum(b), vi_sum(c), vi_sum(d)}}; return r; }
#endif

/* Activation operand of the int8 dot product. Backends that prepare the activation side once per load (WASM relaxed
 * SIMD: |x| and sign) define TSTT_HAVE_VA; for the others it is the plain operand. */
#ifndef TSTT_HAVE_VA
typedef vb va;
static inline va va_load(const int8_t *p) { return vb_load(p); }
static inline vi vi_dota(vi acc, va a, vb w) { return vi_dot(acc, a, w); }
#endif

#endif
