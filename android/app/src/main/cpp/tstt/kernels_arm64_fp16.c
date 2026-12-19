/* ARMv8.2+ FP16 vector GEMM and conversion (compiled once with -march=armv8.2-a+dotprod+fp16).
 * Attached to tstt_kernels_fp16 without recompiling any other kernels in src/kernels.c. */
#include "internal.h"

#if defined(__ARM_NEON) && defined(__ARM_FEATURE_FP16_VECTOR_ARITHMETIC) && !defined(TSTT_SCALAR)
#include <arm_neon.h>

#if defined(__GNUC__) || defined(__clang__)
#define FP16_AI static inline __attribute__((always_inline))
#else
#define FP16_AI static inline
#endif
#if defined(__clang__)
#define FP16_UNROLL _Pragma("unroll")
#elif defined(__GNUC__) && __GNUC__ >= 8
#define FP16_UNROLL _Pragma("GCC unroll 32")
#else
#define FP16_UNROLL
#endif

#define F16_KB 128
typedef float16x8_t vh;

static float dot_f16(const __fp16 *a, const __fp16 *b, int K) {
    float32x4_t s = vdupq_n_f32(0.f);
    for (int k0 = 0; k0 < K; k0 += F16_KB) {
        const int k1 = k0 + F16_KB < K ? k0 + F16_KB : K;
        vh c = vdupq_n_f16(0);
        for (int k = k0; k < k1; k += 8) c = vfmaq_f16(c, vld1q_f16(a + k), vld1q_f16(b + k));
        s = vaddq_f32(vaddq_f32(s, vcvt_f32_f16(vget_low_f16(c))), vcvt_high_f32_f16(c));
    }
    return vaddvq_f32(s);
}

FP16_AI void tile_f16(const __fp16 *x, int K, const __fp16 *w, const float *bias, float *y, int ldy, const int MR,
                      const int NR) {
    float32x4_t s[24];
    FP16_UNROLL
    for (int i = 0; i < MR * NR; i++) s[i] = vdupq_n_f32(0.f);
    for (int k0 = 0; k0 < K; k0 += F16_KB) {
        const int k1 = k0 + F16_KB < K ? k0 + F16_KB : K;
        vh c[24];
        FP16_UNROLL
        for (int i = 0; i < MR * NR; i++) c[i] = vdupq_n_f16(0);
        for (int k = k0; k < k1; k += 8) {
            vh a[4];
            FP16_UNROLL
            for (int i = 0; i < MR; i++) a[i] = vld1q_f16(x + (size_t)i * K + k);
            FP16_UNROLL
            for (int j = 0; j < NR; j++) {
                const vh b = vld1q_f16(w + (size_t)j * K + k);
                FP16_UNROLL
                for (int i = 0; i < MR; i++) c[i * NR + j] = vfmaq_f16(c[i * NR + j], a[i], b);
            }
        }
        FP16_UNROLL
        for (int i = 0; i < MR * NR; i++)
            s[i] = vaddq_f32(vaddq_f32(s[i], vcvt_f32_f16(vget_low_f16(c[i]))), vcvt_high_f32_f16(c[i]));
    }
    FP16_UNROLL
    for (int i = 0; i < MR; i++)
        FP16_UNROLL
        for (int j = 0; j < NR; j += 4) {
            const float32x4_t *c = s + i * NR + j;
            float32x4_t r = vpaddq_f32(vpaddq_f32(c[0], c[1]), vpaddq_f32(c[2], c[3]));
            if (bias) r = vaddq_f32(r, vld1q_f32(bias + j));
            vst1q_f32(y + (size_t)i * ldy + j, r);
        }
}

#define F16_ROWS(MR, NR) do {                                                                                          \
    const __fp16 *x = X + (size_t)m * K;                                                                               \
    float *y = Y + (size_t)m * N;                                                                                      \
    int n = n0;                                                                                                        \
    for (; n + (NR) <= n1; n += (NR)) tile_f16(x, K, Wh + (size_t)n * K, bias ? bias + n : NULL, y + n, N, MR, NR);    \
    if ((NR) > 4)                                                                                                      \
        for (; n + 4 <= n1; n += 4) tile_f16(x, K, Wh + (size_t)n * K, bias ? bias + n : NULL, y + n, N, MR, 4);       \
    for (; n < n1; n++)                                                                                                \
        for (int i = 0; i < (MR); i++)                                                                                 \
            y[(size_t)i * N + n] = dot_f16(x + (size_t)i * K, Wh + (size_t)n * K, K) + (bias ? bias[n] : 0.f);         \
} while (0)

void tstt_gemm_f16_neon(const mat_t *W, const float *bias, const uint16_t *Xh, int M, float *Y, int n0, int n1) {
    const int N = W->N, K = W->K;
    const __fp16 *X = (const __fp16 *)Xh, *Wh = (const __fp16 *)W->h;
    int m = 0;
    for (; m + 4 <= M; m += 4) F16_ROWS(4, 4);
    switch (M - m) {
    case 3: F16_ROWS(3, 8); break;
    case 2: F16_ROWS(2, 8); break;
    case 1: F16_ROWS(1, 16); break;
    default: break;
    }
}

void tstt_to_f16_neon(const float *x, int n, uint16_t *out) {
    const float32x4_t hi = vdupq_n_f32(65504.f), lo = vdupq_n_f32(-65504.f);
    for (int i = 0; i < n; i += 8) {
        const float32x4_t a = vmaxq_f32(vminq_f32(vld1q_f32(x + i), hi), lo),
                          b = vmaxq_f32(vminq_f32(vld1q_f32(x + i + 4), hi), lo);
        vst1q_f16((__fp16 *)(out + i), vcvt_high_f16_f32(vcvt_f16_f32(a), b));
    }
}
#else
typedef int tstt_arm64_fp16_unused;
#endif
