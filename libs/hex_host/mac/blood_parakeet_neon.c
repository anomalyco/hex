// ARM64 NEON (M1+) and runtime-dispatched SME2 (M4+) kernels for the native Parakeet decoder.
#include "blood_parakeet_internal.h"
#include <dispatch/dispatch.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#if defined(__aarch64__)
#include <arm_neon.h>
#if defined(HEX_HAVE_SME2)
#include <arm_sme.h>
#include <sys/sysctl.h>

__attribute__((target("+sme2")))
__arm_locally_streaming
static uint64_t sme2_svl_bytes(void) {
    return svcntb();
}
#endif

bool blood_has_sme2(void) {
#if defined(HEX_HAVE_SME2)
    static dispatch_once_t once;
    static bool supported = false;
    dispatch_once(&once, ^{
        const char *dis = getenv("BLOOD_HEX_NO_SME2");
        if (dis && strcmp(dis, "1") == 0) return;
        int v = 0;
        size_t sz = sizeof(v);
        if (sysctlbyname("hw.optional.arm.FEAT_SME2", &v, &sz, NULL, 0) == 0 && v != 0) {
            // The m64xk4 panel layout assumes 512-bit (64-byte) streaming vectors (Apple M4/M5).
            supported = (sme2_svl_bytes() == 64u);
        }
    });
    return supported;
#else
    return false;
#endif
}

// 4-row register-blocked FP16 matrix-vector multiply + bias: out[r] = bias[r] + dot(W_f16[r], x_f32)
// Halves LSTM weight footprint (26.2 MB -> 13.1 MB, fits in Apple Silicon P-core L2 cache).
void neon_gemv_f16_add_bias(
    const __fp16 * __restrict W,
    const float  * __restrict x,
    const float  * __restrict bias,
    float        * __restrict out,
    int rows, int cols
) {
    int r = 0;
    for (; r + 3 < rows; r += 4) {
        const __fp16 *w0 = W + (size_t)(r + 0) * (size_t)cols;
        const __fp16 *w1 = W + (size_t)(r + 1) * (size_t)cols;
        const __fp16 *w2 = W + (size_t)(r + 2) * (size_t)cols;
        const __fp16 *w3 = W + (size_t)(r + 3) * (size_t)cols;
        float32x4_t a0 = vdupq_n_f32(0.0f), b0 = vdupq_n_f32(0.0f);
        float32x4_t a1 = vdupq_n_f32(0.0f), b1 = vdupq_n_f32(0.0f);
        float32x4_t a2 = vdupq_n_f32(0.0f), b2 = vdupq_n_f32(0.0f);
        float32x4_t a3 = vdupq_n_f32(0.0f), b3 = vdupq_n_f32(0.0f);
        int c = 0;
        for (; c + 7 < cols; c += 8) {
            float32x4_t xl = vld1q_f32(x + c);
            float32x4_t xh = vld1q_f32(x + c + 4);
            float16x8_t v0 = vld1q_f16(w0 + c);
            a0 = vfmaq_f32(a0, vcvt_f32_f16(vget_low_f16(v0)), xl);
            b0 = vfmaq_f32(b0, vcvt_f32_f16(vget_high_f16(v0)), xh);
            float16x8_t v1 = vld1q_f16(w1 + c);
            a1 = vfmaq_f32(a1, vcvt_f32_f16(vget_low_f16(v1)), xl);
            b1 = vfmaq_f32(b1, vcvt_f32_f16(vget_high_f16(v1)), xh);
            float16x8_t v2 = vld1q_f16(w2 + c);
            a2 = vfmaq_f32(a2, vcvt_f32_f16(vget_low_f16(v2)), xl);
            b2 = vfmaq_f32(b2, vcvt_f32_f16(vget_high_f16(v2)), xh);
            float16x8_t v3 = vld1q_f16(w3 + c);
            a3 = vfmaq_f32(a3, vcvt_f32_f16(vget_low_f16(v3)), xl);
            b3 = vfmaq_f32(b3, vcvt_f32_f16(vget_high_f16(v3)), xh);
        }
        float s0 = vaddvq_f32(vaddq_f32(a0, b0));
        float s1 = vaddvq_f32(vaddq_f32(a1, b1));
        float s2 = vaddvq_f32(vaddq_f32(a2, b2));
        float s3 = vaddvq_f32(vaddq_f32(a3, b3));
        for (; c < cols; ++c) {
            float xv = x[c];
            s0 += (float)w0[c] * xv;
            s1 += (float)w1[c] * xv;
            s2 += (float)w2[c] * xv;
            s3 += (float)w3[c] * xv;
        }
        out[r + 0] = (bias ? bias[r + 0] : 0.0f) + s0;
        out[r + 1] = (bias ? bias[r + 1] : 0.0f) + s1;
        out[r + 2] = (bias ? bias[r + 2] : 0.0f) + s2;
        out[r + 3] = (bias ? bias[r + 3] : 0.0f) + s3;
    }
    for (; r < rows; ++r) {
        const __fp16 *wr = W + (size_t)r * (size_t)cols;
        float s = 0.0f;
        for (int c = 0; c < cols; ++c) s += (float)wr[c] * x[c];
        out[r] = (bias ? bias[r] : 0.0f) + s;
    }
}

// Inline NEON max-magnitude (ignores NaN via vmaxnm, preserves +Inf so caller zeros the scale).
static inline float neon_max_abs_f32(const float * __restrict x, int cols, float init) {
    float32x4_t m0 = vdupq_n_f32(init), m1 = m0, m2 = m0, m3 = m0;
    int c = 0;
    for (; c + 15 < cols; c += 16) {
        m0 = vmaxnmq_f32(m0, vabsq_f32(vld1q_f32(x + c +  0)));
        m1 = vmaxnmq_f32(m1, vabsq_f32(vld1q_f32(x + c +  4)));
        m2 = vmaxnmq_f32(m2, vabsq_f32(vld1q_f32(x + c +  8)));
        m3 = vmaxnmq_f32(m3, vabsq_f32(vld1q_f32(x + c + 12)));
    }
    for (; c + 3 < cols; c += 4) {
        m0 = vmaxnmq_f32(m0, vabsq_f32(vld1q_f32(x + c)));
    }
    float mx = vmaxnmvq_f32(vmaxnmq_f32(vmaxnmq_f32(m0, m1), vmaxnmq_f32(m2, m3)));
    for (; c < cols; ++c) {
        float av = fabsf(x[c]);
        if (av > mx) mx = av;
    }
    return mx;
}

static inline int32x4_t quantize_f32x4(float32x4_t v, float32x4_t vinv) {
    // Scalar tail maps NaN and +/-Inf to 0; mask non-finite lanes before converting.
    uint32x4_t finite = vcltq_f32(vabsq_f32(v), vdupq_n_f32(INFINITY));
    v = vbslq_f32(finite, v, vdupq_n_f32(0.0f));
    return vcvtnq_s32_f32(vmulq_f32(v, vinv));
}

static inline int8x16_t quantize_f32x16(const float * __restrict x, float32x4_t vinv) {
    int32x4_t q0 = quantize_f32x4(vld1q_f32(x +  0), vinv);
    int32x4_t q1 = quantize_f32x4(vld1q_f32(x +  4), vinv);
    int32x4_t q2 = quantize_f32x4(vld1q_f32(x +  8), vinv);
    int32x4_t q3 = quantize_f32x4(vld1q_f32(x + 12), vinv);
    int16x8_t s01 = vcombine_s16(vqmovn_s32(q0), vqmovn_s32(q1));
    int16x8_t s23 = vcombine_s16(vqmovn_s32(q2), vqmovn_s32(q3));
    int8x16_t b = vcombine_s8(vqmovn_s16(s01), vqmovn_s16(s23));
    return vmaxq_s8(vminq_s8(b, vdupq_n_s8(127)), vdupq_n_s8(-127));
}

static inline void quantize_span_with_inv(const float * __restrict x, int8_t * __restrict xq,
                                          int cols, float inv) {
    float32x4_t vinv = vdupq_n_f32(inv);
    int c = 0;
    for (; c + 15 < cols; c += 16) {
        vst1q_s8(xq + c, quantize_f32x16(x + c, vinv));
    }
    for (; c < cols; ++c) {
        int iv = isfinite(x[c]) ? (int)lrintf(x[c] * inv) : 0;
        if (iv > 127) iv = 127;
        else if (iv < -127) iv = -127;
        xq[c] = (int8_t)iv;
    }
}

float quantize_vec_i8(const float * __restrict x, int8_t * __restrict xq, int cols) {
    float mx = neon_max_abs_f32(x, cols, 0.0f);
    float sc = isfinite(mx) && mx > 1e-12f ? (mx / 127.0f) : 0.0f;
    float inv = sc > 0.0f ? (127.0f / mx) : 0.0f;
    quantize_span_with_inv(x, xq, cols, inv);
    return sc;
}

void blood_quantize_rows_i8(const float *src, int8_t *dst_q, float *dst_s, int rows, int cols) {
    for (int r = 0; r < rows; ++r) {
        size_t off = (size_t)r * (size_t)cols;
        dst_s[r] = quantize_vec_i8(src + off, dst_q + off, cols);
    }
}

// Quantize 4 rows x 16 cols directly into an m64xk4 panel ([cols/4, 64, 4]) using a 4x4
// int32 transpose in registers (zero intermediate buffer, byte-aligned vst1q_s8 for UBSan).
static inline void quantize_pack4x16_m64(
    const float * __restrict r0, const float * __restrict r1,
    const float * __restrict r2, const float * __restrict r3,
    float32x4_t i0, float32x4_t i1, float32x4_t i2, float32x4_t i3,
    int8_t * __restrict panel_dst, int row_in_panel, int col_base
) {
    int32x4_t v0 = vreinterpretq_s32_s8(quantize_f32x16(r0, i0));
    int32x4_t v1 = vreinterpretq_s32_s8(quantize_f32x16(r1, i1));
    int32x4_t v2 = vreinterpretq_s32_s8(quantize_f32x16(r2, i2));
    int32x4_t v3 = vreinterpretq_s32_s8(quantize_f32x16(r3, i3));
    int32x4x2_t t01 = vtrnq_s32(v0, v1);
    int32x4x2_t t23 = vtrnq_s32(v2, v3);
    int8_t *d = panel_dst + (size_t)(col_base / 4) * 256u + (size_t)row_in_panel * 4u;
    vst1q_s8(d +   0, vreinterpretq_s8_s32(vcombine_s32(vget_low_s32(t01.val[0]),  vget_low_s32(t23.val[0]))));
    vst1q_s8(d + 256, vreinterpretq_s8_s32(vcombine_s32(vget_low_s32(t01.val[1]),  vget_low_s32(t23.val[1]))));
    vst1q_s8(d + 512, vreinterpretq_s8_s32(vcombine_s32(vget_high_s32(t01.val[0]), vget_high_s32(t23.val[0]))));
    vst1q_s8(d + 768, vreinterpretq_s8_s32(vcombine_s32(vget_high_s32(t01.val[1]), vget_high_s32(t23.val[1]))));
}

static void quantize_matrix_panel_range(
    const float *src_a, const float *src_b,
    int8_t *dst_q, float *dst_s,
    int r_start, int r_end, int rows_aligned, int cols_a, bool pack_sme2
) {
    const int total_cols = src_b ? (2 * cols_a) : cols_a;
    int r = r_start;
    if (pack_sme2) {
        for (; r + 63 < r_end && r < rows_aligned; r += 64) {
            int8_t *panel = dst_q + (size_t)r * (size_t)total_cols;
            for (int pr = 0; pr < 64; pr += 4) {
                const float *a[4], *b[4];
                float inv[4];
                for (int k = 0; k < 4; ++k) {
                    int rr = r + pr + k;
                    a[k] = src_a + (size_t)rr * (size_t)cols_a;
                    b[k] = src_b ? (src_b + (size_t)rr * (size_t)cols_a) : NULL;
                    float mx = neon_max_abs_f32(a[k], cols_a, 0.0f);
                    if (b[k]) mx = neon_max_abs_f32(b[k], cols_a, mx);
                    float sc = isfinite(mx) && mx > 1e-12f ? (mx / 127.0f) : 0.0f;
                    dst_s[rr] = sc;
                    inv[k] = sc > 0.0f ? (127.0f / mx) : 0.0f;
                }
                float32x4_t i0 = vdupq_n_f32(inv[0]), i1 = vdupq_n_f32(inv[1]);
                float32x4_t i2 = vdupq_n_f32(inv[2]), i3 = vdupq_n_f32(inv[3]);
                for (int c = 0; c < cols_a; c += 16) {
                    quantize_pack4x16_m64(a[0] + c, a[1] + c, a[2] + c, a[3] + c,
                                          i0, i1, i2, i3, panel, pr, c);
                }
                if (src_b) {
                    for (int c = 0; c < cols_a; c += 16) {
                        quantize_pack4x16_m64(b[0] + c, b[1] + c, b[2] + c, b[3] + c,
                                              i0, i1, i2, i3, panel, pr, cols_a + c);
                    }
                }
            }
        }
    }
    for (; r < r_end; ++r) {
        const float *ra = src_a + (size_t)r * (size_t)cols_a;
        const float *rb = src_b ? (src_b + (size_t)r * (size_t)cols_a) : NULL;
        float mx = neon_max_abs_f32(ra, cols_a, 0.0f);
        if (rb) mx = neon_max_abs_f32(rb, cols_a, mx);
        float sc = isfinite(mx) && mx > 1e-12f ? (mx / 127.0f) : 0.0f;
        float inv = sc > 0.0f ? (127.0f / mx) : 0.0f;
        dst_s[r] = sc;
        int8_t *dq = dst_q + (size_t)r * (size_t)total_cols;
        quantize_span_with_inv(ra, dq, cols_a, inv);
        if (rb) quantize_span_with_inv(rb, dq + cols_a, cols_a, inv);
    }
}

void blood_quantize_matrix_i8(const float *src_a, const float *src_b,
                              int8_t *dst_q, float *dst_s,
                              int rows, int cols_a, bool pack_sme2, bool parallel) {
    const int total_cols = src_b ? (2 * cols_a) : cols_a;
    const bool do_pack = pack_sme2 && (cols_a % 16 == 0) && rows >= 64;
    const int rows_aligned = do_pack ? (rows & ~63) : 0;
    const size_t elems = (size_t)rows * (size_t)total_cols;
    if (!parallel || elems < 262144u || rows < 256) {
        quantize_matrix_panel_range(src_a, src_b, dst_q, dst_s, 0, rows, rows_aligned, cols_a, do_pack);
        return;
    }
    const int n_panels = (rows + 63) / 64;
    const int workers = n_panels < 6 ? n_panels : 6;
    const int panels_per = (n_panels + workers - 1) / workers;
    dispatch_apply((size_t)workers, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^(size_t tid) {
        int r0 = (int)tid * panels_per * 64;
        int r1 = r0 + panels_per * 64;
        if (r1 > rows) r1 = rows;
        if (r0 < r1) {
            quantize_matrix_panel_range(src_a, src_b, dst_q, dst_s, r0, r1, rows_aligned, cols_a, do_pack);
        }
    });
}

// Zero-spill 4-row x 32-byte ARMv8.2 SDOT (vdotq_s32) INT8 GEMV slice [r_start, r_end).
static void neon_gemv_i8_sdot_range(
    const int8_t * __restrict Wq,
    const float  * __restrict Ws,
    const int8_t * __restrict xq,
    float xs,
    const float  * __restrict bias,
    float        * __restrict out,
    int r_start, int r_end, int cols
) {
    int r = r_start;
    for (; r + 3 < r_end; r += 4) {
        const int8_t *w0 = Wq + (size_t)(r + 0) * (size_t)cols;
        const int8_t *w1 = Wq + (size_t)(r + 1) * (size_t)cols;
        const int8_t *w2 = Wq + (size_t)(r + 2) * (size_t)cols;
        const int8_t *w3 = Wq + (size_t)(r + 3) * (size_t)cols;
        int32x4_t a0 = vdupq_n_s32(0), b0 = vdupq_n_s32(0);
        int32x4_t a1 = vdupq_n_s32(0), b1 = vdupq_n_s32(0);
        int32x4_t a2 = vdupq_n_s32(0), b2 = vdupq_n_s32(0);
        int32x4_t a3 = vdupq_n_s32(0), b3 = vdupq_n_s32(0);
        int c = 0;
        for (; c + 31 < cols; c += 32) {
            int8x16_t xl = vld1q_s8(xq + c);
            int8x16_t xh = vld1q_s8(xq + c + 16);
            a0 = vdotq_s32(a0, vld1q_s8(w0 + c), xl);
            b0 = vdotq_s32(b0, vld1q_s8(w0 + c + 16), xh);
            a1 = vdotq_s32(a1, vld1q_s8(w1 + c), xl);
            b1 = vdotq_s32(b1, vld1q_s8(w1 + c + 16), xh);
            a2 = vdotq_s32(a2, vld1q_s8(w2 + c), xl);
            b2 = vdotq_s32(b2, vld1q_s8(w2 + c + 16), xh);
            a3 = vdotq_s32(a3, vld1q_s8(w3 + c), xl);
            b3 = vdotq_s32(b3, vld1q_s8(w3 + c + 16), xh);
        }
        for (; c + 15 < cols; c += 16) {
            int8x16_t xv = vld1q_s8(xq + c);
            a0 = vdotq_s32(a0, vld1q_s8(w0 + c), xv);
            a1 = vdotq_s32(a1, vld1q_s8(w1 + c), xv);
            a2 = vdotq_s32(a2, vld1q_s8(w2 + c), xv);
            a3 = vdotq_s32(a3, vld1q_s8(w3 + c), xv);
        }
        int32_t s0 = vaddvq_s32(vaddq_s32(a0, b0));
        int32_t s1 = vaddvq_s32(vaddq_s32(a1, b1));
        int32_t s2 = vaddvq_s32(vaddq_s32(a2, b2));
        int32_t s3 = vaddvq_s32(vaddq_s32(a3, b3));
        for (; c < cols; ++c) {
            int32_t xv = (int32_t)xq[c];
            s0 += (int32_t)w0[c] * xv;
            s1 += (int32_t)w1[c] * xv;
            s2 += (int32_t)w2[c] * xv;
            s3 += (int32_t)w3[c] * xv;
        }
        out[r + 0] = (bias ? bias[r + 0] : 0.0f) + (float)s0 * (Ws[r + 0] * xs);
        out[r + 1] = (bias ? bias[r + 1] : 0.0f) + (float)s1 * (Ws[r + 1] * xs);
        out[r + 2] = (bias ? bias[r + 2] : 0.0f) + (float)s2 * (Ws[r + 2] * xs);
        out[r + 3] = (bias ? bias[r + 3] : 0.0f) + (float)s3 * (Ws[r + 3] * xs);
    }
    for (; r < r_end; ++r) {
        const int8_t *wr = Wq + (size_t)r * (size_t)cols;
        int32x4_t acc = vdupq_n_s32(0);
        int c = 0;
        for (; c + 15 < cols; c += 16) acc = vdotq_s32(acc, vld1q_s8(wr + c), vld1q_s8(xq + c));
        int32_t s = vaddvq_s32(acc);
        for (; c < cols; ++c) s += (int32_t)wr[c] * (int32_t)xq[c];
        out[r] = (bias ? bias[r] : 0.0f) + (float)s * (Ws[r] * xs);
    }
}

#if defined(HEX_HAVE_SME2)
// 4-accumulator SME2 ZA INT8 GEMV over m64xk4 panels (SVL=64B, rows % 64 == 0, cols % 16 == 0).
// Streams 256 bytes of weights per svld1_s8_x4 into 4 disjoint ZA.S vg1x4 groups to hide
// accumulator latency on a single P-core without GCD dispatch overhead.
__attribute__((target("+sme2")))
__arm_locally_streaming
__arm_new("za")
static void sme2_gemv_i8_m64(
    const int8_t * __restrict Wp,
    const float  * __restrict Ws,
    const int8_t * __restrict xq,
    float xs,
    const float  * __restrict bias,
    float        * __restrict out,
    int rows, int cols
) {
    const svbool_t pg = svptrue_b8();
    const svbool_t pg32 = svptrue_b32();
    const svcount_t pc4 = svptrue_c8();
    const svfloat32_t vxs = svdup_f32(xs);
    const svfloat32_t vzero = svdup_f32(0.0f);
    for (int r = 0; r < rows; r += 64) {
        const int8_t *p = Wp + (size_t)r * (size_t)cols;
        svzero_za();
        for (int c = 0; c < cols; c += 16) {
            svint8_t xv = svld1rq_s8(pg, xq + c);
            svdot_lane_za32_s8_vg1x4(0, svld1_s8_x4(pc4, p +   0), xv, 0);
            svdot_lane_za32_s8_vg1x4(1, svld1_s8_x4(pc4, p + 256), xv, 1);
            svdot_lane_za32_s8_vg1x4(2, svld1_s8_x4(pc4, p + 512), xv, 2);
            svdot_lane_za32_s8_vg1x4(3, svld1_s8_x4(pc4, p + 768), xv, 3);
            p += 1024;
        }
        svint32x4_t a0 = svread_za32_s32_vg1x4(0);
        svint32x4_t a1 = svread_za32_s32_vg1x4(1);
        svint32x4_t a2 = svread_za32_s32_vg1x4(2);
        svint32x4_t a3 = svread_za32_s32_vg1x4(3);
#define HEX_SME2_STORE_G(G) do { \
            svint32_t s = svadd_s32_x(pg32, \
                svadd_s32_x(pg32, svget4(a0, (G)), svget4(a1, (G))), \
                svadd_s32_x(pg32, svget4(a2, (G)), svget4(a3, (G)))); \
            svfloat32_t bv = bias ? svld1_f32(pg32, bias + r + (G) * 16) : vzero; \
            svfloat32_t sc = svmul_f32_x(pg32, svld1_f32(pg32, Ws + r + (G) * 16), vxs); \
            svst1_f32(pg32, out + r + (G) * 16, svmla_f32_x(pg32, bv, svcvt_f32_s32_x(pg32, s), sc)); \
        } while (0)
        HEX_SME2_STORE_G(0);
        HEX_SME2_STORE_G(1);
        HEX_SME2_STORE_G(2);
        HEX_SME2_STORE_G(3);
#undef HEX_SME2_STORE_G
    }
}

#endif

static inline void fill_bias_only(const float *bias, float *out, int rows) {
    if (bias) memcpy(out, bias, (size_t)rows * sizeof(float));
    else memset(out, 0, (size_t)rows * sizeof(float));
}

void blood_matvec_i8(
    const int8_t * __restrict Wq,
    const float  * __restrict Ws,
    const int8_t * __restrict xq,
    float xs,
    const float  * __restrict bias,
    float        * __restrict out,
    int rows, int cols, int nt
) {
    if (xs == 0.0f) {
        fill_bias_only(bias, out, rows);
        return;
    }
    if (nt <= 1 || rows < 1024) {
        neon_gemv_i8_sdot_range(Wq, Ws, xq, xs, bias, out, 0, rows, cols);
        return;
    }
    int chunk = ((rows / nt) + 3) & ~3;
    dispatch_apply((size_t)nt, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^(size_t tid) {
        int r0 = (int)tid * chunk;
        int r1 = ((int)tid == nt - 1) ? rows : (r0 + chunk);
        if (r1 > rows) r1 = rows;
        if (r0 < r1) neon_gemv_i8_sdot_range(Wq, Ws, xq, xs, bias, out, r0, r1, cols);
    });
}

void blood_matvec_i8_dispatch(
    const int8_t * __restrict Wq,
    const float  * __restrict Ws,
    const int8_t * __restrict xq,
    float xs,
    const float  * __restrict bias,
    float        * __restrict out,
    int rows, int cols, int nt, bool sme2_packed
) {
    if (xs == 0.0f) {
        fill_bias_only(bias, out, rows);
        return;
    }
#if defined(HEX_HAVE_SME2)
    if (sme2_packed) {
        int rows_aligned = rows & ~63;
        if (rows_aligned > 0) {
            sme2_gemv_i8_m64(Wq, Ws, xq, xs, bias, out, rows_aligned, cols);
        }
        if (rows_aligned < rows) {
            neon_gemv_i8_sdot_range(Wq, Ws, xq, xs, bias, out, rows_aligned, rows, cols);
        }
        return;
    }
#else
    (void)sme2_packed;
#endif
    blood_matvec_i8(Wq, Ws, xq, xs, bias, out, rows, cols, nt);
}

// Batched INT8 joint out_w GEMM: SME2 m64xk4 when packed, else 2-row x 4-frame NEON SDOT.
void neon_gemm_i8_sdot_batch4(
    const int8_t * __restrict Wq,     /* [jn, jh] (or m64xk4 + row-major tail) */
    const float  * __restrict Ws,     /* [jn] */
    const int8_t * __restrict Xq,     /* [nb, jh] */
    const float  * __restrict Xs,     /* [nb] */
    const float  * __restrict bias,   /* [jn] */
    float        * __restrict out,    /* [nb, jn] */
    int nb, int jn, int jh, int nt, bool sme2_packed
) {
    if (nb == 1) {
        blood_matvec_i8_dispatch(Wq, Ws, Xq, Xs[0], bias, out, jn, jh, nt, sme2_packed);
        return;
    }
#if defined(HEX_HAVE_SME2)
    if (sme2_packed) {
        for (int b = 0; b < nb; ++b) {
            blood_matvec_i8_dispatch(Wq, Ws, Xq + (size_t)b * (size_t)jh, Xs[b],
                                     bias, out + (size_t)b * (size_t)jn, jn, jh, 1, true);
        }
        return;
    }
#endif
    int r = 0;
    if (nb == 4 && jh % 16 == 0) {
        const int8_t *x0 = Xq + (size_t)0 * (size_t)jh;
        const int8_t *x1 = Xq + (size_t)1 * (size_t)jh;
        const int8_t *x2 = Xq + (size_t)2 * (size_t)jh;
        const int8_t *x3 = Xq + (size_t)3 * (size_t)jh;
        float xs0 = Xs[0], xs1 = Xs[1], xs2 = Xs[2], xs3 = Xs[3];
        for (; r + 1 < jn; r += 2) {
            const int8_t *wa = Wq + (size_t)(r + 0) * (size_t)jh;
            const int8_t *wb = Wq + (size_t)(r + 1) * (size_t)jh;
            int32x4_t a0 = vdupq_n_s32(0), a1 = vdupq_n_s32(0), a2 = vdupq_n_s32(0), a3 = vdupq_n_s32(0);
            int32x4_t b0 = vdupq_n_s32(0), b1 = vdupq_n_s32(0), b2 = vdupq_n_s32(0), b3 = vdupq_n_s32(0);
            int c = 0;
            for (; c + 31 < jh; c += 32) {
                int8x16_t wa0 = vld1q_s8(wa + c), wa1 = vld1q_s8(wa + c + 16);
                int8x16_t wb0 = vld1q_s8(wb + c), wb1 = vld1q_s8(wb + c + 16);
                int8x16_t u0 = vld1q_s8(x0 + c), u1 = vld1q_s8(x0 + c + 16);
                a0 = vdotq_s32(vdotq_s32(a0, wa0, u0), wa1, u1);
                b0 = vdotq_s32(vdotq_s32(b0, wb0, u0), wb1, u1);
                u0 = vld1q_s8(x1 + c); u1 = vld1q_s8(x1 + c + 16);
                a1 = vdotq_s32(vdotq_s32(a1, wa0, u0), wa1, u1);
                b1 = vdotq_s32(vdotq_s32(b1, wb0, u0), wb1, u1);
                u0 = vld1q_s8(x2 + c); u1 = vld1q_s8(x2 + c + 16);
                a2 = vdotq_s32(vdotq_s32(a2, wa0, u0), wa1, u1);
                b2 = vdotq_s32(vdotq_s32(b2, wb0, u0), wb1, u1);
                u0 = vld1q_s8(x3 + c); u1 = vld1q_s8(x3 + c + 16);
                a3 = vdotq_s32(vdotq_s32(a3, wa0, u0), wa1, u1);
                b3 = vdotq_s32(vdotq_s32(b3, wb0, u0), wb1, u1);
            }
            for (; c + 15 < jh; c += 16) {
                int8x16_t wa0 = vld1q_s8(wa + c), wb0 = vld1q_s8(wb + c);
                int8x16_t u0 = vld1q_s8(x0 + c); a0 = vdotq_s32(a0, wa0, u0); b0 = vdotq_s32(b0, wb0, u0);
                int8x16_t u1 = vld1q_s8(x1 + c); a1 = vdotq_s32(a1, wa0, u1); b1 = vdotq_s32(b1, wb0, u1);
                int8x16_t u2 = vld1q_s8(x2 + c); a2 = vdotq_s32(a2, wa0, u2); b2 = vdotq_s32(b2, wb0, u2);
                int8x16_t u3 = vld1q_s8(x3 + c); a3 = vdotq_s32(a3, wa0, u3); b3 = vdotq_s32(b3, wb0, u3);
            }
            float ba = bias ? bias[r + 0] : 0.0f, bb = bias ? bias[r + 1] : 0.0f;
            float wsa = Ws[r + 0], wsb = Ws[r + 1];
            out[(size_t)0 * (size_t)jn + (size_t)(r + 0)] = ba + (float)vaddvq_s32(a0) * (wsa * xs0);
            out[(size_t)1 * (size_t)jn + (size_t)(r + 0)] = ba + (float)vaddvq_s32(a1) * (wsa * xs1);
            out[(size_t)2 * (size_t)jn + (size_t)(r + 0)] = ba + (float)vaddvq_s32(a2) * (wsa * xs2);
            out[(size_t)3 * (size_t)jn + (size_t)(r + 0)] = ba + (float)vaddvq_s32(a3) * (wsa * xs3);
            out[(size_t)0 * (size_t)jn + (size_t)(r + 1)] = bb + (float)vaddvq_s32(b0) * (wsb * xs0);
            out[(size_t)1 * (size_t)jn + (size_t)(r + 1)] = bb + (float)vaddvq_s32(b1) * (wsb * xs1);
            out[(size_t)2 * (size_t)jn + (size_t)(r + 1)] = bb + (float)vaddvq_s32(b2) * (wsb * xs2);
            out[(size_t)3 * (size_t)jn + (size_t)(r + 1)] = bb + (float)vaddvq_s32(b3) * (wsb * xs3);
        }
    }
    for (; r < jn; ++r) {
        const int8_t *wr = Wq + (size_t)r * (size_t)jh;
        float br = bias ? bias[r] : 0.0f;
        float wsr = Ws[r];
        for (int b = 0; b < nb; ++b) {
            const int8_t *xb = Xq + (size_t)b * (size_t)jh;
            int32x4_t acc = vdupq_n_s32(0);
            int c = 0;
            for (; c + 15 < jh; c += 16) acc = vdotq_s32(acc, vld1q_s8(wr + c), vld1q_s8(xb + c));
            int32_t s = vaddvq_s32(acc);
            for (; c < jh; ++c) s += (int32_t)wr[c] * (int32_t)xb[c];
            out[(size_t)b * (size_t)jn + (size_t)r] = br + (float)s * (wsr * Xs[b]);
        }
    }
}

// Cephes degree-6 minimax expf for non-positive inputs (clamped to [-87.3, 0], ~1 ULP).
static inline float32x4_t neon_expf_nonpos(float32x4_t x) {
    x = vmaxnmq_f32(x, vdupq_n_f32(-87.3f));
    float32x4_t fx = vrndnq_f32(vmulq_f32(x, vdupq_n_f32(1.4426950408889634f)));
    int32x4_t emm = vcvtq_s32_f32(fx);
    float32x4_t r = vfmaq_f32(vfmaq_f32(x, fx, vdupq_n_f32(-0.693359375f)), fx, vdupq_n_f32(2.12194440e-4f));
    float32x4_t p = vdupq_n_f32(1.9875691500e-4f);
    p = vfmaq_f32(vdupq_n_f32(1.3981999507e-3f), p, r);
    p = vfmaq_f32(vdupq_n_f32(8.3334519073e-3f), p, r);
    p = vfmaq_f32(vdupq_n_f32(4.1665795894e-2f), p, r);
    p = vfmaq_f32(vdupq_n_f32(1.6666665459e-1f), p, r);
    p = vfmaq_f32(vdupq_n_f32(5.0000001201e-1f), p, r);
    p = vfmaq_f32(vaddq_f32(r, vdupq_n_f32(1.0f)), p, vmulq_f32(r, r));
    int32x4_t pow2n = vshlq_n_s32(vaddq_s32(emm, vdupq_n_s32(127)), 23);
    return vmulq_f32(p, vreinterpretq_f32_s32(pow2n));
}

static inline float32x4_t neon_sigmoid_f32x4(float32x4_t x) {
    const float32x4_t one = vdupq_n_f32(1.0f);
    float32x4_t e = neon_expf_nonpos(vnegq_f32(vabsq_f32(x)));
    float32x4_t inv = vdivq_f32(one, vaddq_f32(one, e));
    float32x4_t res = vbslq_f32(vcgeq_f32(x, vdupq_n_f32(0.0f)), inv, vmulq_f32(e, inv));
    return vbslq_f32(vceqq_f32(x, x), res, x);
}

static inline float32x4_t neon_tanh_f32x4(float32x4_t x) {
    const float32x4_t one = vdupq_n_f32(1.0f);
    float32x4_t ax = vabsq_f32(x);
    float32x4_t e = neon_expf_nonpos(vmulq_n_f32(vminnmq_f32(ax, vdupq_n_f32(20.0f)), -2.0f));
    float32x4_t t = vdivq_f32(vsubq_f32(one, e), vaddq_f32(one, e));
    float32x4_t res = vbslq_f32(vcltq_f32(x, vdupq_n_f32(0.0f)), vnegq_f32(t), t);
    // Avoid cancellation near zero and preserve signed zero (|x|^3 / 3 < 4e-13 for |x| < 1e-4).
    res = vbslq_f32(vcltq_f32(ax, vdupq_n_f32(1e-4f)), x, res);
    return vbslq_f32(vceqq_f32(x, x), res, x);
}

void neon_lstm_gates_step(const float * __restrict gates, const float * __restrict prev_c,
                          int hidden, float * __restrict out_h, float * __restrict out_c) {
    const float *gi = gates;
    const float *gf = gates + (size_t)hidden;
    const float *gg = gates + (size_t)2 * (size_t)hidden;
    const float *go = gates + (size_t)3 * (size_t)hidden;
    int k = 0;
    for (; k + 3 < hidden; k += 4) {
        float32x4_t vi = neon_sigmoid_f32x4(vld1q_f32(gi + k));
        float32x4_t vf = neon_sigmoid_f32x4(vld1q_f32(gf + k));
        float32x4_t vg = neon_tanh_f32x4(vld1q_f32(gg + k));
        float32x4_t vo = neon_sigmoid_f32x4(vld1q_f32(go + k));
        float32x4_t vc = vfmaq_f32(vmulq_f32(vf, vld1q_f32(prev_c + k)), vi, vg);
        vst1q_f32(out_c + k, vc);
        vst1q_f32(out_h + k, vmulq_f32(vo, neon_tanh_f32x4(vc)));
    }
    for (; k < hidden; ++k) {
        double di = (double)gi[k], df = (double)gf[k], do_ = (double)go[k];
        float vi = (float)(di >= 0.0 ? 1.0 / (1.0 + exp(-di)) : exp(di) / (1.0 + exp(di)));
        float vf = (float)(df >= 0.0 ? 1.0 / (1.0 + exp(-df)) : exp(df) / (1.0 + exp(df)));
        float vg = (float)tanh((double)gg[k]);
        float vo = (float)(do_ >= 0.0 ? 1.0 / (1.0 + exp(-do_)) : exp(do_) / (1.0 + exp(do_)));
        float nc = vf * prev_c[k] + vi * vg;
        out_c[k] = nc;
        out_h[k] = vo * (float)tanh((double)nc);
    }
}
#endif
