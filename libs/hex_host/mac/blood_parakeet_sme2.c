// Minimal runtime-dispatched ARM64 SME2 (Apple M4/M5, 512-bit SVL) INT8 GEMV shim.
// Kept in C only because Blood cannot yet emit streaming-SVE / ZA (`__arm_new("za")`,
// `svdot_lane_za32_s8_vg1x4`), which is 5-8x faster than NEON SDOT on M5.
// All quantization, m64xk4 panel packing, NEON SDOT GEMV/GEMM, LSTM gates, and
// the single-thread greedy TDT/RNN-T decoder live in pure Blood (libs/hex_dsp).
#include "blood_parakeet_dec.h"

#if defined(__aarch64__)
#include <dispatch/dispatch.h>
#include <stdlib.h>
#include <string.h>

#if defined(__APPLE__) && defined(__clang_major__) && __clang_major__ >= 17 && defined(__has_include)
#  if __has_include(<arm_sme.h>)
#    define HEX_HAVE_SME2 1
#  endif
#endif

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

// 4-accumulator SME2 ZA INT8 GEMV over m64xk4 panels (SVL=64B, rows % 64 == 0, cols % 16 == 0).
// Streams 256 bytes of weights per svld1_s8_x4 into 4 disjoint ZA.S vg1x4 groups to hide
// accumulator latency on a single P-core without GCD dispatch overhead.
#if defined(HEX_HAVE_SME2)
__attribute__((target("+sme2")))
__arm_locally_streaming
__arm_new("za")
void blood_sme2_gemv_i8_m64(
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
#else
void blood_sme2_gemv_i8_m64(
    const int8_t * __restrict Wp, const float * __restrict Ws,
    const int8_t * __restrict xq, float xs,
    const float * __restrict bias, float * __restrict out,
    int rows, int cols
) {
    (void)Wp; (void)Ws; (void)xq; (void)xs; (void)bias; (void)out; (void)rows; (void)cols;
}
#endif
#endif