// Plates: the bitmaps the Annotate island's content is drawn on (annot_capsule_view.h).
//   - Content that is dissolving gets a real Gaussian blur. The softer it is the fewer pixels it needs, so
//     a plate shrinks as it blurs and a frame costs a fraction of a millisecond at any radius.
//   - Core Animation scales, fades and clips plates on the glass, live and offscreen alike.
#ifndef HEX_ANNOT_CAPSULE_BLUR_H
#define HEX_ANNOT_CAPSULE_BLUR_H

#import <CoreGraphics/CoreGraphics.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

// How many times smaller than the screen a plate blurred by `sigma` screen pixels may be. At 1 it is crisp:
// a blur too faint to see is not worth the one step that would have to touch every pixel.
static inline int ac_plate_shrink(double sigma) { return sigma < 0.6 ? 1 : sigma < 3.0 ? 2 : sigma < 7.0 ? 4 : 8; }

enum { AC_TAPS = 9 };
// Half of a Gaussian in 256ths, `k[0]` in the middle. Returns how many taps it reaches to each side.
static inline int ac_gauss(double sigma, unsigned k[AC_TAPS + 1]) {
    int reach = (int)fmin(AC_TAPS, ceil(sigma * 2.6));
    double sum = 0.0, g[AC_TAPS + 1];
    for (int i = 0; i <= reach; i++) { g[i] = exp(-0.5 * i * i / (sigma * sigma)); sum += i ? 2.0 * g[i] : g[i]; }
    unsigned side = 0;
    for (int i = 1; i <= reach; i++) { k[i] = (unsigned)lround(256.0 * g[i] / sum); side += 2 * k[i]; }
    k[0] = 256u - side;
    return reach;
}
static inline void ac_tap(uint16_t *restrict sum, const uint8_t *restrict src, size_t n, unsigned k) {
    for (size_t i = 0; i < n; i++) sum[i] = (uint16_t)(sum[i] + src[i] * k);
}
static inline void ac_tap_out(uint8_t *restrict dst, const uint16_t *restrict sum, size_t n) {
    for (size_t i = 0; i < n; i++) dst[i] = (uint8_t)((sum[i] + 128u) >> 8);
}
// Blurs premultiplied RGBA in place by `sigma` of its own pixels, across and then down. Beyond the edges it is clear.
static inline void ac_blur(uint8_t *px, size_t w, size_t h, double sigma) {
    if (sigma < 0.3 || w == 0 || h == 0) return;
    unsigned k[AC_TAPS + 1] = { 0 };
    int reach = ac_gauss(fmin(sigma, 3.4), k);
    size_t row = w * 4;
    uint8_t *mid = (uint8_t *)malloc(row * h);
    uint16_t *sum = (uint16_t *)malloc(row * sizeof(uint16_t));
    if (mid && sum) {
        for (size_t y = 0; y < h; y++) {
            const uint8_t *src = px + y * row;
            memset(sum, 0, row * sizeof(uint16_t));
            ac_tap(sum, src, row, k[0]);
            for (int i = 1; i <= reach && (size_t)i < w; i++) {
                size_t off = (size_t)i * 4;
                ac_tap(sum, src + off, row - off, k[i]);
                ac_tap(sum + off, src, row - off, k[i]);
            }
            ac_tap_out(mid + y * row, sum, row);
        }
        for (size_t y = 0; y < h; y++) {
            memset(sum, 0, row * sizeof(uint16_t));
            ac_tap(sum, mid + y * row, row, k[0]);
            for (int i = 1; i <= reach; i++) {
                if (y >= (size_t)i) ac_tap(sum, mid + (y - (size_t)i) * row, row, k[i]);
                if (y + (size_t)i < h) ac_tap(sum, mid + (y + (size_t)i) * row, row, k[i]);
            }
            ac_tap_out(px + y * row, sum, row);
        }
    }
    free(mid);
    free(sum);
}

typedef void (^AcPaint)(CGContextRef ctx);
static inline void ac_plate_free(void *px, const void *data, size_t n) { (void)data; (void)n; free(px); }

// Paints `area` (points, y down) for a screen of `dpp` pixels a point, softened by `sigma` points. `area` grows
// to whole pixels, always on the same grid, so content doesn't shimmer as the plate around it changes size.
static inline CGImageRef ac_plate(CGRect *area, CGFloat dpp, double sigma, AcPaint paint) CF_RETURNS_RETAINED;
static inline CGImageRef ac_plate(CGRect *area, CGFloat dpp, double sigma, AcPaint paint) {
    int f = ac_plate_shrink(sigma * dpp);
    CGFloat ppp = dpp / f;
    CGFloat x0 = floor(CGRectGetMinX(*area) * ppp + 0.001), y0 = floor(CGRectGetMinY(*area) * ppp + 0.001);
    CGFloat x1 = ceil(CGRectGetMaxX(*area) * ppp - 0.001), y1 = ceil(CGRectGetMaxY(*area) * ppp - 0.001);
    if (!(x1 > x0 && y1 > y0 && x1 - x0 <= 8192.0 && y1 - y0 <= 8192.0)) return NULL;
    size_t w = (size_t)(x1 - x0), h = (size_t)(y1 - y0), row = w * 4;
    *area = CGRectMake(x0 / ppp, y0 / ppp, (CGFloat)w / ppp, (CGFloat)h / ppp);
    uint8_t *px = (uint8_t *)calloc(h, row);
    if (!px) return NULL;
    const CGBitmapInfo fmt = (CGBitmapInfo)kCGImageAlphaPremultipliedFirst | (CGBitmapInfo)kCGBitmapByteOrder32Host;
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(px, w, h, 8, row, cs, fmt);
    if (ctx) {
        CGContextSetShouldSmoothFonts(ctx, false); // smoothing fattens light text on dark
        CGContextTranslateCTM(ctx, -x0, (CGFloat)h + y0);
        CGContextScaleCTM(ctx, ppp, -ppp);
        paint(ctx);
        CGContextRelease(ctx);
    }
    // Drawing small and stretching back already softens by about half a plate pixel.
    double own = f * 0.5, s = sigma * dpp;
    if (f > 1) ac_blur(px, w, h, sqrt(fmax(0.0, s * s - own * own)) / f);
    CGDataProviderRef data = CGDataProviderCreateWithData(px, px, row * h, ac_plate_free);
    CGImageRef img = data ? CGImageCreate(w, h, 8, 32, row, cs, fmt, data, NULL, true, kCGRenderingIntentDefault) : NULL;
    if (data) CGDataProviderRelease(data);
    else free(px);
    CGColorSpaceRelease(cs);
    return img;
}

#endif