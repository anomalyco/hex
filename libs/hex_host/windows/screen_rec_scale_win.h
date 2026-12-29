// Self-contained, zero-per-frame-alloc BGRA32 scaler for Windows screen recording.
// Operates on tightly packed 32-bit rows (stride = w * 4), so bottom-up and
// top-down DIB sections scale identically without flipping.
#ifndef HEX_SCREEN_REC_SCALE_WIN_H
#define HEX_SCREEN_REC_SCALE_WIN_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#if !defined(HX_SCALE_FORCE_SCALAR) && \
    (defined(__SSE2__) || (defined(_M_X64) && !defined(_M_ARM64EC)))
#define HX_SCALE_HAS_SSE2 1
#include <emmintrin.h>
#else
#define HX_SCALE_HAS_SSE2 0
#endif

#define HX_SCALE_MAX_DIM 16384u

typedef struct {
    uint32_t *x0;
    uint16_t *fx;
    uint32_t x_sw;
    uint32_t x_ow;
    uint32_t x_cap;
    uint8_t *mid;
    size_t mid_cap;
} HxScaleScratch;

static inline void hx_scale_scratch_free(HxScaleScratch *sc) {
    if (!sc) return;
    free(sc->x0);
    free(sc->fx);
    free(sc->mid);
    memset(sc, 0, sizeof(*sc));
}

static inline bool hx_scale_ensure_mid(HxScaleScratch *sc, size_t need) {
    if (need <= sc->mid_cap) return true;
    uint8_t *p = (uint8_t *)realloc(sc->mid, need);
    if (!p) return false;
    sc->mid = p;
    sc->mid_cap = need;
    return true;
}

static inline bool hx_scale_prepare_x(HxScaleScratch *sc, uint32_t sw, uint32_t ow) {
    if (sc->x_sw == sw && sc->x_ow == ow && sc->x0 && sc->fx) return true;
    if (ow > sc->x_cap) {
        uint32_t *nx0 = (uint32_t *)realloc(sc->x0, (size_t)ow * sizeof(uint32_t));
        if (!nx0) return false;
        sc->x0 = nx0;
        uint16_t *nfx = (uint16_t *)realloc(sc->fx, (size_t)ow * sizeof(uint16_t));
        if (!nfx) return false;
        sc->fx = nfx;
        sc->x_cap = ow;
    }
    // Caller guarantees sw >= 2; clamp the right edge to (sw - 2, fx = 256) so
    // x0 and x0 + 1 are always adjacent and in bounds for branchless 8-byte loads.
    double ratio = (double)sw / (double)ow;
    double hi = (double)(sw - 1u);
    for (uint32_t x = 0u; x < ow; x++) {
        double sx = ((double)x + 0.5) * ratio - 0.5;
        if (sx <= 0.0) {
            sc->x0[x] = 0u;
            sc->fx[x] = 0u;
        } else if (sx >= hi) {
            sc->x0[x] = sw - 2u;
            sc->fx[x] = 256u;
        } else {
            uint32_t ix = (uint32_t)sx;
            if (ix >= sw - 1u) {
                sc->x0[x] = sw - 2u;
                sc->fx[x] = 256u;
            } else {
                uint32_t f = (uint32_t)((sx - (double)ix) * 256.0 + 0.5);
                sc->x0[x] = ix;
                sc->fx[x] = (uint16_t)(f > 256u ? 256u : f);
            }
        }
    }
    sc->x_sw = sw;
    sc->x_ow = ow;
    return true;
}

// Exact rounded 2x2 box average: (p00 + p01 + p10 + p11 + 2) >> 2.
// Safe in-place when dst == src because each iteration loads both source rows
// before writing strictly behind the next iteration's read cursor.
static inline void hx_scale_box2(const uint8_t *src, uint32_t sw,
                                 uint8_t *dst, uint32_t ow, uint32_t oh) {
    size_t sstride = (size_t)sw * 4u;
    size_t dstride = (size_t)ow * 4u;
#if HX_SCALE_HAS_SSE2
    const __m128i zero = _mm_setzero_si128();
    const __m128i two = _mm_set1_epi16(2);
#endif
    for (uint32_t y = 0u; y < oh; y++) {
        const uint8_t *r0 = src + (size_t)(y * 2u) * sstride;
        const uint8_t *r1 = r0 + sstride;
        uint8_t *dr = dst + (size_t)y * dstride;
        uint32_t x = 0u;
#if HX_SCALE_HAS_SSE2
        for (; x + 4u <= ow; x += 4u) {
            size_t so = (size_t)x * 8u;
            __m128i a0 = _mm_loadu_si128((const __m128i *)(r0 + so));
            __m128i b0 = _mm_loadu_si128((const __m128i *)(r1 + so));
            __m128i a1 = _mm_loadu_si128((const __m128i *)(r0 + so + 16u));
            __m128i b1 = _mm_loadu_si128((const __m128i *)(r1 + so + 16u));

            __m128i s0_lo = _mm_add_epi16(_mm_unpacklo_epi8(a0, zero), _mm_unpacklo_epi8(b0, zero));
            __m128i s0_hi = _mm_add_epi16(_mm_unpackhi_epi8(a0, zero), _mm_unpackhi_epi8(b0, zero));
            __m128i avg0 = _mm_srli_epi16(
                _mm_add_epi16(_mm_add_epi16(_mm_unpacklo_epi64(s0_lo, s0_hi),
                                            _mm_unpackhi_epi64(s0_lo, s0_hi)), two), 2);

            __m128i s1_lo = _mm_add_epi16(_mm_unpacklo_epi8(a1, zero), _mm_unpacklo_epi8(b1, zero));
            __m128i s1_hi = _mm_add_epi16(_mm_unpackhi_epi8(a1, zero), _mm_unpackhi_epi8(b1, zero));
            __m128i avg1 = _mm_srli_epi16(
                _mm_add_epi16(_mm_add_epi16(_mm_unpacklo_epi64(s1_lo, s1_hi),
                                            _mm_unpackhi_epi64(s1_lo, s1_hi)), two), 2);

            _mm_storeu_si128((__m128i *)(dr + (size_t)x * 4u), _mm_packus_epi16(avg0, avg1));
        }
        for (; x + 2u <= ow; x += 2u) {
            size_t so = (size_t)x * 8u;
            __m128i a = _mm_loadu_si128((const __m128i *)(r0 + so));
            __m128i b = _mm_loadu_si128((const __m128i *)(r1 + so));
            __m128i s_lo = _mm_add_epi16(_mm_unpacklo_epi8(a, zero), _mm_unpacklo_epi8(b, zero));
            __m128i s_hi = _mm_add_epi16(_mm_unpackhi_epi8(a, zero), _mm_unpackhi_epi8(b, zero));
            __m128i avg = _mm_srli_epi16(
                _mm_add_epi16(_mm_add_epi16(_mm_unpacklo_epi64(s_lo, s_hi),
                                            _mm_unpackhi_epi64(s_lo, s_hi)), two), 2);
            _mm_storel_epi64((__m128i *)(dr + (size_t)x * 4u), _mm_packus_epi16(avg, avg));
        }
#endif
        for (; x < ow; x++) {
            const uint8_t *p00 = r0 + (size_t)x * 8u;
            const uint8_t *p10 = r1 + (size_t)x * 8u;
            uint8_t *dp = dr + (size_t)x * 4u;
            for (uint32_t c = 0u; c < 4u; c++) {
                uint32_t sum = (uint32_t)p00[c] + p00[c + 4u] + p10[c] + p10[c + 4u] + 2u;
                dp[c] = (uint8_t)(sum >> 2);
            }
        }
    }
}

// Single-pass 8-bit fixed-point bilinear row (vertical then horizontal lerp).
// Each stage computes (a * (256 - f) + b * f + 128) >> 8; the max intermediate
// is 255 * 256 + 128 = 65408, which fits in unsigned 16-bit without overflow.
static inline void hx_scale_bilinear_row(const uint8_t *r0, const uint8_t *r1,
                                         uint8_t *dr, uint32_t ow, uint32_t fy,
                                         const uint32_t *x0, const uint16_t *fx) {
    uint32_t ify = 256u - fy;
    uint32_t x = 0u;
#if HX_SCALE_HAS_SSE2
    const __m128i zero = _mm_setzero_si128();
    const __m128i c256 = _mm_set1_epi16(256);
    const __m128i rnd = _mm_set1_epi16(128);
    const __m128i wy0 = _mm_set1_epi16((short)ify);
    const __m128i wy1 = _mm_set1_epi16((short)fy);
    for (; x + 2u <= ow; x += 2u) {
        size_t o0 = (size_t)x0[x] * 4u;
        size_t o1 = (size_t)x0[x + 1u] * 4u;
        __m128i a0 = _mm_unpacklo_epi8(_mm_loadl_epi64((const __m128i *)(r0 + o0)), zero);
        __m128i b0 = _mm_unpacklo_epi8(_mm_loadl_epi64((const __m128i *)(r1 + o0)), zero);
        __m128i v0 = _mm_srli_epi16(
            _mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(a0, wy0),
                                        _mm_mullo_epi16(b0, wy1)), rnd), 8);

        __m128i a1 = _mm_unpacklo_epi8(_mm_loadl_epi64((const __m128i *)(r0 + o1)), zero);
        __m128i b1 = _mm_unpacklo_epi8(_mm_loadl_epi64((const __m128i *)(r1 + o1)), zero);
        __m128i v1 = _mm_srli_epi16(
            _mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(a1, wy0),
                                        _mm_mullo_epi16(b1, wy1)), rnd), 8);

        __m128i p0 = _mm_unpacklo_epi64(v0, v1);
        __m128i p1 = _mm_unpackhi_epi64(v0, v1);

        uint32_t fpair = 0u;
        memcpy(&fpair, fx + x, sizeof(fpair));
        __m128i wf = _mm_cvtsi32_si128((int)fpair);
        wf = _mm_unpacklo_epi16(wf, wf);
        __m128i wx1 = _mm_unpacklo_epi32(wf, wf);
        __m128i wx0 = _mm_sub_epi16(c256, wx1);

        __m128i out = _mm_srli_epi16(
            _mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(p0, wx0),
                                        _mm_mullo_epi16(p1, wx1)), rnd), 8);
        _mm_storel_epi64((__m128i *)(dr + (size_t)x * 4u), _mm_packus_epi16(out, out));
    }
#endif
    for (; x < ow; x++) {
        size_t off = (size_t)x0[x] * 4u;
        const uint8_t *p00 = r0 + off;
        const uint8_t *p10 = r1 + off;
        uint32_t wx1 = fx[x];
        uint32_t wx0 = 256u - wx1;
        uint8_t *dp = dr + (size_t)x * 4u;
        for (uint32_t c = 0u; c < 4u; c++) {
            uint32_t v0 = ((uint32_t)p00[c] * ify + (uint32_t)p10[c] * fy + 128u) >> 8;
            uint32_t v1 = ((uint32_t)p00[c + 4u] * ify + (uint32_t)p10[c + 4u] * fy + 128u) >> 8;
            dp[c] = (uint8_t)((v0 * wx0 + v1 * wx1 + 128u) >> 8);
        }
    }
}

static inline bool hx_scale_bilinear(const uint8_t *src, uint32_t sw, uint32_t sh,
                                     uint8_t *dst, uint32_t ow, uint32_t oh,
                                     HxScaleScratch *sc) {
    if (sw >= 2u && !hx_scale_prepare_x(sc, sw, ow)) return false;
    size_t sstride = (size_t)sw * 4u;
    size_t dstride = (size_t)ow * 4u;
    double yratio = (double)sh / (double)oh;
    double yhi = (double)(sh - 1u);
    for (uint32_t y = 0u; y < oh; y++) {
        uint32_t y0 = 0u;
        uint32_t y1 = 0u;
        uint32_t fy = 0u;
        if (sh >= 2u) {
            double sy = ((double)y + 0.5) * yratio - 0.5;
            if (sy >= yhi) {
                y0 = sh - 1u;
                y1 = y0;
            } else if (sy > 0.0) {
                y0 = (uint32_t)sy;
                if (y0 >= sh - 1u) {
                    y0 = sh - 1u;
                    y1 = y0;
                } else {
                    y1 = y0 + 1u;
                    fy = (uint32_t)((sy - (double)y0) * 256.0 + 0.5);
                    if (fy > 256u) fy = 256u;
                }
            }
        }
        const uint8_t *r0 = src + (size_t)y0 * sstride;
        const uint8_t *r1 = src + (size_t)y1 * sstride;
        uint8_t *dr = dst + (size_t)y * dstride;
        if (sw == 1u) {
            uint8_t px[4];
            uint32_t ify = 256u - fy;
            for (uint32_t c = 0u; c < 4u; c++) {
                px[c] = (uint8_t)(((uint32_t)r0[c] * ify + (uint32_t)r1[c] * fy + 128u) >> 8);
            }
            for (uint32_t x = 0u; x < ow; x++) {
                memcpy(dr + (size_t)x * 4u, px, 4u);
            }
            continue;
        }
        hx_scale_bilinear_row(r0, r1, dr, ow, fy, sc->x0, sc->fx);
    }
    return true;
}

// Scales tightly packed BGRA32 from (sw, sh) to (ow, oh).
// Uses exact 2x2 box halving for 2:1 and >2x cascades (preserving 1-px lines),
// then pixel-center-aligned 8-bit fixed-point bilinear for the remainder.
static inline bool hx_win_scale_bgra(const uint8_t *src, uint32_t sw, uint32_t sh,
                                     uint8_t *dst, uint32_t ow, uint32_t oh,
                                     HxScaleScratch *sc) {
    if (!src || !dst || !sc) return false;
    if (sw == 0u || sh == 0u || ow == 0u || oh == 0u) return false;
    if (sw > HX_SCALE_MAX_DIM || sh > HX_SCALE_MAX_DIM ||
        ow > HX_SCALE_MAX_DIM || oh > HX_SCALE_MAX_DIM) {
        return false;
    }
    if ((size_t)sw > SIZE_MAX / 4u / (size_t)sh ||
        (size_t)ow > SIZE_MAX / 4u / (size_t)oh) {
        return false;
    }
    if (sw == ow && sh == oh) {
        if (src != dst) memcpy(dst, src, (size_t)ow * (size_t)oh * 4u);
        return true;
    }
    const uint8_t *cur = src;
    uint32_t cw = sw;
    uint32_t ch = sh;
    while (cw >= ow * 2u && ch >= oh * 2u) {
        uint32_t hw = cw / 2u;
        uint32_t hh = ch / 2u;
        if (hw == ow && hh == oh) {
            hx_scale_box2(cur, cw, dst, ow, oh);
            return true;
        }
        if (cur == src) {
            size_t need = (size_t)hw * (size_t)hh * 4u;
            if (!hx_scale_ensure_mid(sc, need)) return false;
        }
        hx_scale_box2(cur, cw, sc->mid, hw, hh);
        cur = sc->mid;
        cw = hw;
        ch = hh;
    }
    return hx_scale_bilinear(cur, cw, ch, dst, ow, oh, sc);
}

#endif // HEX_SCREEN_REC_SCALE_WIN_H
