/* ARMv8.2+ sdot packed 8x8 int8 GEMM (compiled once with -march=armv8.2-a+dotprod).
 * Reused by both tstt_kernels_dotprod and tstt_kernels_fp16 so shared elementwise/f32/q4 kernels
 * in src/kernels.c are never compiled more than once. */
#include "internal.h"

#if defined(__ARM_NEON) && defined(__ARM_FEATURE_DOTPROD) && !defined(TSTT_NO_DOTPROD) && !defined(TSTT_SCALAR)
#include <arm_neon.h>

#if defined(__GNUC__) || defined(__clang__)
#define SDOT_AI static inline __attribute__((always_inline))
#else
#define SDOT_AI static inline
#endif
#if defined(__clang__)
#define SDOT_UNROLL _Pragma("unroll")
#elif defined(__GNUC__) && __GNUC__ >= 8
#define SDOT_UNROLL _Pragma("GCC unroll 32")
#else
#define SDOT_UNROLL
#endif

static float dot_q_sdot(const int8_t *x, const int8_t *w, const float *ws, int K, int G) {
    float acc = 0.f;
    for (int g = 0; g < K / G; g++) {
        int32x4_t a = vdupq_n_s32(0);
        for (int k = g * G; k < (g + 1) * G; k += 16) a = vdotq_s32(a, vld1q_s8(x + k), vld1q_s8(w + k));
        acc += (float)vaddvq_s32(a) * ws[g];
    }
    return acc;
}

SDOT_AI void neon_epilogue_4(int32x4_t c0, int32x4_t c1, int32x4_t c2, int32x4_t c3, float32x4_t wsv, float32x4_t bv,
                             float xs, float *y) {
    const int32x4_t s = vpaddq_s32(vpaddq_s32(c0, c1), vpaddq_s32(c2, c3));
    vst1q_f32(y, vfmaq_n_f32(bv, vmulq_f32(vcvtq_f32_s32(s), wsv), xs));
}

SDOT_AI void neon_epilogue_t4x4(int32x4_t c0, int32x4_t c1, int32x4_t c2, int32x4_t c3, float32x4_t wsv, float32x4_t bv,
                                const float *xs, float *y, int ldy) {
    const int32x4_t t0 = vtrn1q_s32(c0, c1), t1 = vtrn2q_s32(c0, c1), t2 = vtrn1q_s32(c2, c3), t3 = vtrn2q_s32(c2, c3);
    const int32x4_t r0 = vreinterpretq_s32_s64(vtrn1q_s64(vreinterpretq_s64_s32(t0), vreinterpretq_s64_s32(t2)));
    const int32x4_t r1 = vreinterpretq_s32_s64(vtrn1q_s64(vreinterpretq_s64_s32(t1), vreinterpretq_s64_s32(t3)));
    const int32x4_t r2 = vreinterpretq_s32_s64(vtrn2q_s64(vreinterpretq_s64_s32(t0), vreinterpretq_s64_s32(t2)));
    const int32x4_t r3 = vreinterpretq_s32_s64(vtrn2q_s64(vreinterpretq_s64_s32(t1), vreinterpretq_s64_s32(t3)));
    vst1q_f32(y, vfmaq_n_f32(bv, vmulq_f32(vcvtq_f32_s32(r0), wsv), xs[0]));
    vst1q_f32(y + ldy, vfmaq_n_f32(bv, vmulq_f32(vcvtq_f32_s32(r1), wsv), xs[1]));
    vst1q_f32(y + (size_t)2 * ldy, vfmaq_n_f32(bv, vmulq_f32(vcvtq_f32_s32(r2), wsv), xs[2]));
    vst1q_f32(y + (size_t)3 * ldy, vfmaq_n_f32(bv, vmulq_f32(vcvtq_f32_s32(r3), wsv), xs[3]));
}

SDOT_AI void pack_x8(const int8_t *x, int K, int8_t *dst) {
    const int8_t *x0 = x, *x1 = x0 + K, *x2 = x1 + K, *x3 = x2 + K;
    const int8_t *x4 = x3 + K, *x5 = x4 + K, *x6 = x5 + K, *x7 = x6 + K;
    for (int k = 0; k < K; k += 16, dst += 128) {
#define TR4(p0, p1, p2, p3, o0, o1, o2, o3) do {                                                                       \
    const uint32x4_t r0 = vreinterpretq_u32_s8(vld1q_s8((p0) + k)), r1 = vreinterpretq_u32_s8(vld1q_s8((p1) + k));     \
    const uint32x4_t r2 = vreinterpretq_u32_s8(vld1q_s8((p2) + k)), r3 = vreinterpretq_u32_s8(vld1q_s8((p3) + k));     \
    const uint32x4_t t0 = vtrn1q_u32(r0, r1), t1 = vtrn2q_u32(r0, r1), t2 = vtrn1q_u32(r2, r3), t3 = vtrn2q_u32(r2, r3); \
    vst1q_s8(dst + (o0), vreinterpretq_s8_u64(vtrn1q_u64(vreinterpretq_u64_u32(t0), vreinterpretq_u64_u32(t2))));      \
    vst1q_s8(dst + (o1), vreinterpretq_s8_u64(vtrn1q_u64(vreinterpretq_u64_u32(t1), vreinterpretq_u64_u32(t3))));      \
    vst1q_s8(dst + (o2), vreinterpretq_s8_u64(vtrn2q_u64(vreinterpretq_u64_u32(t0), vreinterpretq_u64_u32(t2))));      \
    vst1q_s8(dst + (o3), vreinterpretq_s8_u64(vtrn2q_u64(vreinterpretq_u64_u32(t1), vreinterpretq_u64_u32(t3))));      \
} while (0)
        TR4(x0, x1, x2, x3, 0, 32, 64, 96);
        TR4(x4, x5, x6, x7, 16, 48, 80, 112);
#undef TR4
    }
}

static __attribute__((noinline)) void rows_q8_p8(const int8_t *xp0, int K, const int8_t *Wq, const float *ws0,
                                                 const float *xs, const float *bias0, float *y, int ldy, int n0, int n1) {
    int n = n0;
    for (; n + 8 <= n1; n += 8) {
        const int8_t *xp = xp0, *w0 = Wq + (size_t)n * K, *w1 = w0 + K, *w2 = w1 + K, *w3 = w2 + K;
        const int8_t *w4 = w3 + K, *w5 = w4 + K, *w6 = w5 + K, *w7 = w6 + K;
        int32x4_t c00 = vdupq_n_s32(0), c01 = c00, c02 = c00, c03 = c00, c04 = c00, c05 = c00, c06 = c00, c07 = c00;
        int32x4_t c10 = c00, c11 = c00, c12 = c00, c13 = c00, c14 = c00, c15 = c00, c16 = c00, c17 = c00;
        for (int rem = K; rem > 0; rem -= 16, xp += 128) {
            const int8x16_t b0 = vld1q_s8(w0), b1 = vld1q_s8(w1), b2 = vld1q_s8(w2), b3 = vld1q_s8(w3);
            const int8x16_t b4 = vld1q_s8(w4), b5 = vld1q_s8(w5), b6 = vld1q_s8(w6), b7 = vld1q_s8(w7);
            w0 += 16; w1 += 16; w2 += 16; w3 += 16; w4 += 16; w5 += 16; w6 += 16; w7 += 16;
#define LANE_8x8(L, off) do {                                                                                          \
    const int8x16_t a0 = vld1q_s8(xp + (off)), a1 = vld1q_s8(xp + (off) + 16);                                         \
    c00 = vdotq_laneq_s32(c00, a0, b0, L); c10 = vdotq_laneq_s32(c10, a1, b0, L);                                      \
    c01 = vdotq_laneq_s32(c01, a0, b1, L); c11 = vdotq_laneq_s32(c11, a1, b1, L);                                      \
    c02 = vdotq_laneq_s32(c02, a0, b2, L); c12 = vdotq_laneq_s32(c12, a1, b2, L);                                      \
    c03 = vdotq_laneq_s32(c03, a0, b3, L); c13 = vdotq_laneq_s32(c13, a1, b3, L);                                      \
    c04 = vdotq_laneq_s32(c04, a0, b4, L); c14 = vdotq_laneq_s32(c14, a1, b4, L);                                      \
    c05 = vdotq_laneq_s32(c05, a0, b5, L); c15 = vdotq_laneq_s32(c15, a1, b5, L);                                      \
    c06 = vdotq_laneq_s32(c06, a0, b6, L); c16 = vdotq_laneq_s32(c16, a1, b6, L);                                      \
    c07 = vdotq_laneq_s32(c07, a0, b7, L); c17 = vdotq_laneq_s32(c17, a1, b7, L);                                      \
} while (0)
            LANE_8x8(0, 0); LANE_8x8(1, 32); LANE_8x8(2, 64); LANE_8x8(3, 96);
#undef LANE_8x8
        }
        const float32x4_t wsv0 = vld1q_f32(ws0 + n), bv0 = bias0 ? vld1q_f32(bias0 + n) : vdupq_n_f32(0.f);
        const float32x4_t wsv1 = vld1q_f32(ws0 + n + 4), bv1 = bias0 ? vld1q_f32(bias0 + n + 4) : vdupq_n_f32(0.f);
        neon_epilogue_t4x4(c00, c01, c02, c03, wsv0, bv0, xs, y + n, ldy);
        neon_epilogue_t4x4(c04, c05, c06, c07, wsv1, bv1, xs, y + n + 4, ldy);
        neon_epilogue_t4x4(c10, c11, c12, c13, wsv0, bv0, xs + 4, y + (size_t)4 * ldy + n, ldy);
        neon_epilogue_t4x4(c14, c15, c16, c17, wsv1, bv1, xs + 4, y + (size_t)4 * ldy + n + 4, ldy);
    }
    for (; n + 4 <= n1; n += 4) {
        const int8_t *xp = xp0, *w0 = Wq + (size_t)n * K, *w1 = w0 + K, *w2 = w1 + K, *w3 = w2 + K;
        int32x4_t c00 = vdupq_n_s32(0), c01 = c00, c02 = c00, c03 = c00, c10 = c00, c11 = c00, c12 = c00, c13 = c00;
        for (int k = 0; k < K; k += 16, xp += 128) {
            const int8x16_t b0 = vld1q_s8(w0 + k), b1 = vld1q_s8(w1 + k), b2 = vld1q_s8(w2 + k), b3 = vld1q_s8(w3 + k);
#define LANE_8x4(L, off) do {                                                                                          \
    const int8x16_t a0 = vld1q_s8(xp + (off)), a1 = vld1q_s8(xp + (off) + 16);                                         \
    c00 = vdotq_laneq_s32(c00, a0, b0, L); c10 = vdotq_laneq_s32(c10, a1, b0, L);                                      \
    c01 = vdotq_laneq_s32(c01, a0, b1, L); c11 = vdotq_laneq_s32(c11, a1, b1, L);                                      \
    c02 = vdotq_laneq_s32(c02, a0, b2, L); c12 = vdotq_laneq_s32(c12, a1, b2, L);                                      \
    c03 = vdotq_laneq_s32(c03, a0, b3, L); c13 = vdotq_laneq_s32(c13, a1, b3, L);                                      \
} while (0)
            LANE_8x4(0, 0); LANE_8x4(1, 32); LANE_8x4(2, 64); LANE_8x4(3, 96);
#undef LANE_8x4
        }
        const float32x4_t wsv = vld1q_f32(ws0 + n), bv = bias0 ? vld1q_f32(bias0 + n) : vdupq_n_f32(0.f);
        neon_epilogue_t4x4(c00, c01, c02, c03, wsv, bv, xs, y + n, ldy);
        neon_epilogue_t4x4(c10, c11, c12, c13, wsv, bv, xs + 4, y + (size_t)4 * ldy + n, ldy);
    }
    for (; n < n1; n++) {
        const int8_t *xp = xp0, *w = Wq + (size_t)n * K;
        int32x4_t c0 = vdupq_n_s32(0), c1 = c0;
        for (int k = 0; k < K; k += 16, xp += 128) {
            const int8x16_t b = vld1q_s8(w + k);
            c0 = vdotq_laneq_s32(c0, vld1q_s8(xp + 0), b, 0);  c1 = vdotq_laneq_s32(c1, vld1q_s8(xp + 16), b, 0);
            c0 = vdotq_laneq_s32(c0, vld1q_s8(xp + 32), b, 1); c1 = vdotq_laneq_s32(c1, vld1q_s8(xp + 48), b, 1);
            c0 = vdotq_laneq_s32(c0, vld1q_s8(xp + 64), b, 2); c1 = vdotq_laneq_s32(c1, vld1q_s8(xp + 80), b, 2);
            c0 = vdotq_laneq_s32(c0, vld1q_s8(xp + 96), b, 3); c1 = vdotq_laneq_s32(c1, vld1q_s8(xp + 112), b, 3);
        }
        const float32x4_t bv = vdupq_n_f32(bias0 ? bias0[n] : 0.f);
        const float32x4_t r0 = vfmaq_f32(bv, vmulq_n_f32(vcvtq_f32_s32(c0), ws0[n]), vld1q_f32(xs));
        const float32x4_t r1 = vfmaq_f32(bv, vmulq_n_f32(vcvtq_f32_s32(c1), ws0[n]), vld1q_f32(xs + 4));
        y[n] = vgetq_lane_f32(r0, 0); y[ldy + n] = vgetq_lane_f32(r0, 1);
        y[(size_t)2 * ldy + n] = vgetq_lane_f32(r0, 2); y[(size_t)3 * ldy + n] = vgetq_lane_f32(r0, 3);
        y[(size_t)4 * ldy + n] = vgetq_lane_f32(r1, 0); y[(size_t)5 * ldy + n] = vgetq_lane_f32(r1, 1);
        y[(size_t)6 * ldy + n] = vgetq_lane_f32(r1, 2); y[(size_t)7 * ldy + n] = vgetq_lane_f32(r1, 3);
    }
}

static void tile_q8_1x8_k32(const int8_t *x, int K, const int8_t *w, const float *ws, float xs0, const float *bias, float *y) {
    const int8_t *w0 = w, *w1 = w0 + K, *w2 = w1 + K, *w3 = w2 + K;
    const int8_t *w4 = w3 + K, *w5 = w4 + K, *w6 = w5 + K, *w7 = w6 + K;
    int32x4_t a0 = vdupq_n_s32(0), a1 = a0, a2 = a0, a3 = a0, a4 = a0, a5 = a0, a6 = a0, a7 = a0;
    int32x4_t b0 = a0, b1 = a0, b2 = a0, b3 = a0, b4 = a0, b5 = a0, b6 = a0, b7 = a0;
    int k = 0;
    for (; k + 32 <= K; k += 32) {
        const int8x16_t x0 = vld1q_s8(x + k), x1 = vld1q_s8(x + k + 16);
        a0 = vdotq_s32(a0, x0, vld1q_s8(w0 + k)); b0 = vdotq_s32(b0, x1, vld1q_s8(w0 + k + 16));
        a1 = vdotq_s32(a1, x0, vld1q_s8(w1 + k)); b1 = vdotq_s32(b1, x1, vld1q_s8(w1 + k + 16));
        a2 = vdotq_s32(a2, x0, vld1q_s8(w2 + k)); b2 = vdotq_s32(b2, x1, vld1q_s8(w2 + k + 16));
        a3 = vdotq_s32(a3, x0, vld1q_s8(w3 + k)); b3 = vdotq_s32(b3, x1, vld1q_s8(w3 + k + 16));
        a4 = vdotq_s32(a4, x0, vld1q_s8(w4 + k)); b4 = vdotq_s32(b4, x1, vld1q_s8(w4 + k + 16));
        a5 = vdotq_s32(a5, x0, vld1q_s8(w5 + k)); b5 = vdotq_s32(b5, x1, vld1q_s8(w5 + k + 16));
        a6 = vdotq_s32(a6, x0, vld1q_s8(w6 + k)); b6 = vdotq_s32(b6, x1, vld1q_s8(w6 + k + 16));
        a7 = vdotq_s32(a7, x0, vld1q_s8(w7 + k)); b7 = vdotq_s32(b7, x1, vld1q_s8(w7 + k + 16));
    }
    if (k < K) {
        const int8x16_t x0 = vld1q_s8(x + k);
        a0 = vdotq_s32(a0, x0, vld1q_s8(w0 + k)); a1 = vdotq_s32(a1, x0, vld1q_s8(w1 + k));
        a2 = vdotq_s32(a2, x0, vld1q_s8(w2 + k)); a3 = vdotq_s32(a3, x0, vld1q_s8(w3 + k));
        a4 = vdotq_s32(a4, x0, vld1q_s8(w4 + k)); a5 = vdotq_s32(a5, x0, vld1q_s8(w5 + k));
        a6 = vdotq_s32(a6, x0, vld1q_s8(w6 + k)); a7 = vdotq_s32(a7, x0, vld1q_s8(w7 + k));
    }
    a0 = vaddq_s32(a0, b0); a1 = vaddq_s32(a1, b1); a2 = vaddq_s32(a2, b2); a3 = vaddq_s32(a3, b3);
    a4 = vaddq_s32(a4, b4); a5 = vaddq_s32(a5, b5); a6 = vaddq_s32(a6, b6); a7 = vaddq_s32(a7, b7);
    neon_epilogue_4(a0, a1, a2, a3, vld1q_f32(ws), bias ? vld1q_f32(bias) : vdupq_n_f32(0.f), xs0, y);
    neon_epilogue_4(a4, a5, a6, a7, vld1q_f32(ws + 4), bias ? vld1q_f32(bias + 4) : vdupq_n_f32(0.f), xs0, y + 4);
}

SDOT_AI void tile_q8_sdot(const int8_t *x, int K, const int8_t *w, const float *ws, const float *xs, const float *bias,
                          float *y, int ldy, const int MR, const int NR) {
    int32x4_t c[24];
    SDOT_UNROLL
    for (int i = 0; i < MR * NR; i++) c[i] = vdupq_n_s32(0);
    for (int k = 0; k < K; k += 16) {
        int8x16_t a[4];
        SDOT_UNROLL
        for (int i = 0; i < MR; i++) a[i] = vld1q_s8(x + (size_t)i * K + k);
        SDOT_UNROLL
        for (int j = 0; j < NR; j++) {
            const int8x16_t b = vld1q_s8(w + (size_t)j * K + k);
            SDOT_UNROLL
            for (int i = 0; i < MR; i++) c[i * NR + j] = vdotq_s32(c[i * NR + j], a[i], b);
        }
    }
    SDOT_UNROLL
    for (int j = 0; j < NR; j += 4) {
        const float32x4_t wsv = vld1q_f32(ws + j), bv = bias ? vld1q_f32(bias + j) : vdupq_n_f32(0.f);
        SDOT_UNROLL
        for (int i = 0; i < MR; i++)
            neon_epilogue_4(c[i * NR + j], c[i * NR + j + 1], c[i * NR + j + 2], c[i * NR + j + 3], wsv, bv, xs[i],
                            y + (size_t)i * ldy + j);
    }
}

#define SDOT_ROWS(MR, NR) do {                                                                                         \
    const int8_t *x = X + (size_t)m * K;                                                                               \
    float *y = Y + (size_t)m * N;                                                                                      \
    int n = n0;                                                                                                        \
    for (; n + (NR) <= n1; n += (NR))                                                                                  \
        tile_q8_sdot(x, K, W->q + (size_t)n * K, W->s + n, xs + m, bias ? bias + n : NULL, y + n, N, MR, NR);          \
    if ((NR) > 4)                                                                                                      \
        for (; n + 4 <= n1; n += 4)                                                                                    \
            tile_q8_sdot(x, K, W->q + (size_t)n * K, W->s + n, xs + m, bias ? bias + n : NULL, y + n, N, MR, 4);       \
    for (; n < n1; n++)                                                                                                \
        for (int i = 0; i < (MR); i++)                                                                                 \
            y[(size_t)i * N + n] = TSTT_FMAF(dot_q_sdot(x + (size_t)i * K, W->q + (size_t)n * K, W->s + n, K, K),      \
                                             xs[m + i], bias ? bias[n] : 0.f);                                         \
} while (0)

#ifndef TSTT_NO_Q4_GROUPED
static void gemm_q8_grouped_sdot(const mat_t *W, const float *bias, const int8_t *X, const float *xs, int M, float *Y,
                                 int n0, int n1) {
    const int N = W->N, K = W->K, G = W->G, NG = K / G;
    int m = 0;
    for (; m + 4 <= M; m += 4) {
        const int8_t *x0 = X + (size_t)m * K, *x1 = x0 + K, *x2 = x1 + K, *x3 = x2 + K;
        int n = n0;
        for (; n + 4 <= n1; n += 4) {
            const int8_t *w0 = W->q + (size_t)n * K, *w1 = w0 + K, *w2 = w1 + K, *w3 = w2 + K;
            const float *s0 = W->s + (size_t)n * NG, *s1 = s0 + NG, *s2 = s1 + NG, *s3 = s2 + NG;
            float32x4_t f[4][4];
            for (int i = 0; i < 4; i++)
                for (int j = 0; j < 4; j++) f[i][j] = vdupq_n_f32(0.f);
            for (int g = 0; g < NG; g++) {
                int32x4_t c[4][4];
                for (int i = 0; i < 4; i++)
                    for (int j = 0; j < 4; j++) c[i][j] = vdupq_n_s32(0);
                for (int k = g * G; k < (g + 1) * G; k += 16) {
                    const int8x16_t a0 = vld1q_s8(x0 + k), a1 = vld1q_s8(x1 + k), a2 = vld1q_s8(x2 + k), a3 = vld1q_s8(x3 + k);
                    const int8x16_t b0 = vld1q_s8(w0 + k), b1 = vld1q_s8(w1 + k), b2 = vld1q_s8(w2 + k), b3 = vld1q_s8(w3 + k);
                    c[0][0] = vdotq_s32(c[0][0], a0, b0); c[0][1] = vdotq_s32(c[0][1], a0, b1);
                    c[0][2] = vdotq_s32(c[0][2], a0, b2); c[0][3] = vdotq_s32(c[0][3], a0, b3);
                    c[1][0] = vdotq_s32(c[1][0], a1, b0); c[1][1] = vdotq_s32(c[1][1], a1, b1);
                    c[1][2] = vdotq_s32(c[1][2], a1, b2); c[1][3] = vdotq_s32(c[1][3], a1, b3);
                    c[2][0] = vdotq_s32(c[2][0], a2, b0); c[2][1] = vdotq_s32(c[2][1], a2, b1);
                    c[2][2] = vdotq_s32(c[2][2], a2, b2); c[2][3] = vdotq_s32(c[2][3], a2, b3);
                    c[3][0] = vdotq_s32(c[3][0], a3, b0); c[3][1] = vdotq_s32(c[3][1], a3, b1);
                    c[3][2] = vdotq_s32(c[3][2], a3, b2); c[3][3] = vdotq_s32(c[3][3], a3, b3);
                }
                const float sc[4] = {s0[g], s1[g], s2[g], s3[g]};
                for (int i = 0; i < 4; i++)
                    for (int j = 0; j < 4; j++) f[i][j] = vfmaq_n_f32(f[i][j], vcvtq_f32_s32(c[i][j]), sc[j]);
            }
            const float32x4_t bv = bias ? vld1q_f32(bias + n) : vdupq_n_f32(0.f);
            for (int i = 0; i < 4; i++) {
                const float32x4_t h = vpaddq_f32(vpaddq_f32(f[i][0], f[i][1]), vpaddq_f32(f[i][2], f[i][3]));
                vst1q_f32(Y + (size_t)(m + i) * N + n, vfmaq_n_f32(bv, h, xs[m + i]));
            }
        }
        for (; n < n1; n++)
            for (int i = 0; i < 4; i++)
                Y[(size_t)(m + i) * N + n] = dot_q_sdot(X + (size_t)(m + i) * K, W->q + (size_t)n * K, W->s + (size_t)n * NG, K, G) *
                                                 xs[m + i] + (bias ? bias[n] : 0.f);
    }
    for (; m < M; m++)
        for (int n = n0; n < n1; n++)
            Y[(size_t)m * N + n] =
                dot_q_sdot(X + (size_t)m * K, W->q + (size_t)n * K, W->s + (size_t)n * NG, K, G) * xs[m] + (bias ? bias[n] : 0.f);
}
#endif

void tstt_gemm_q8_sdot(const mat_t *W, const float *bias, const int8_t *X, const float *xs, int M, float *Y, int n0, int n1) {
#ifndef TSTT_NO_Q4_GROUPED
    if (W->G != W->K) { gemm_q8_grouped_sdot(W, bias, X, xs, M, Y, n0, n1); return; }
#endif
    const int N = W->N, K = W->K;
    int m = 0;
    if (K <= 2048 && M >= 8 && (n1 - n0) >= 8) {
        int8_t xbuf[16384]; /* <=16 KiB: holds 8..64 packed rows depending on K */
        int mb_max = (int)(sizeof(xbuf) / (size_t)K) & ~7;
        if (mb_max > 64) mb_max = 64;
        int nb = (32768 / K) & ~7;
        if (nb < 16) nb = 16;
        if (nb > 256) nb = 256;
        for (; m + 8 <= M; ) {
            int mb = (M - m) & ~7;
            if (mb > mb_max) mb = mb_max;
            for (int r = 0; r < mb; r += 8) pack_x8(X + (size_t)(m + r) * K, K, xbuf + (size_t)r * K);
            for (int p = n0; p < n1; p += nb) {
                const int p1 = p + nb < n1 ? p + nb : n1;
                for (int r = 0; r < mb; r += 8)
                    rows_q8_p8(xbuf + (size_t)r * K, K, W->q, W->s, xs + m + r, bias, Y + (size_t)(m + r) * N, N, p, p1);
            }
            m += mb;
        }
    }
    for (; m + 4 <= M; m += 4) SDOT_ROWS(4, 4);
    if (M - m == 1) {
        const int8_t *x = X + (size_t)m * K;
        float *y = Y + (size_t)m * N;
        int n = n0;
        for (; n + 8 <= n1; n += 8)
            tile_q8_1x8_k32(x, K, W->q + (size_t)n * K, W->s + n, xs[m], bias ? bias + n : NULL, y + n);
        for (; n + 4 <= n1; n += 4)
            tile_q8_sdot(x, K, W->q + (size_t)n * K, W->s + n, xs + m, bias ? bias + n : NULL, y + n, N, 1, 4);
        for (; n < n1; n++)
            y[n] = TSTT_FMAF(dot_q_sdot(x, W->q + (size_t)n * K, W->s + n, K, K), xs[m], bias ? bias[n] : 0.f);
        return;
    }
    switch (M - m) {
    case 3: SDOT_ROWS(3, 8); break;
    case 2: SDOT_ROWS(2, 8); break;
    default: break;
    }
}
#else
typedef int tstt_arm64_sdot_unused;
#endif
