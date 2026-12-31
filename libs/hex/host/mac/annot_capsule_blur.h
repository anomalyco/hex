// Plates: the bitmaps the Annotate island's content is drawn on (annot_capsule_view.h).
//   - Content is painted once, sharp, at the screen's own scale. Every softer look is made from that one bitmap,
//     so letters keep their shape and place all the way from haze to crisp, and dissolving never lays out text.
//   - The softer it is the fewer pixels it needs, so a plate shrinks as it blurs. Each step down happens where
//     the blur already hides it, with more than a plate pixel still left to blur on either side.
//   - Core Animation scales, fades and clips plates on the glass, live and offscreen alike.
#ifndef HEX_ANNOT_CAPSULE_BLUR_H
#define HEX_ANNOT_CAPSULE_BLUR_H

#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

// How many times smaller than the screen a plate blurred by `sigma` screen pixels may be.
static inline int ac_plate_shrink(double sigma) { return sigma < 2.4 ? 1 : sigma < 4.8 ? 2 : sigma < 9.6 ? 4 : 8; }

enum { AC_TAPS = 9 };
static const double AC_FAINT = 0.3; // in pixels: a blur too faint to change one
// Half of a Gaussian in 256ths, `k[0]` in the middle. Returns how many taps it reaches to each side.
static inline int ac_gauss(double sigma, unsigned k[AC_TAPS + 1]) {
    int reach = (int)fmin(AC_TAPS, ceil(sigma * 2.6));
    double sum = 0.0, g[AC_TAPS + 1];
    for (int i = 0; i <= reach; i++) { g[i] = exp(-0.5 * i * i / (sigma * sigma)); sum += i ? 2.0 * g[i] : g[i]; }
    unsigned side = 0;
    for (int i = 1; i <= reach; i++) { k[i] = (unsigned)lround(256.0 * g[i] / sum); side += 2 * k[i]; }
    k[0] = side < 256u ? 256u - side : 0u;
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
    if (sigma < AC_FAINT || w == 0 || h == 0) return;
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
// Sharp content on whole screen pixels, always on the same grid, so it doesn't shimmer as its area changes.
typedef struct { NSData *px; size_t w, h; long x0, y0; CGFloat dpp; } AcArt;
static const CGBitmapInfo AC_PX = (CGBitmapInfo)kCGImageAlphaPremultipliedFirst | (CGBitmapInfo)kCGBitmapByteOrder32Host;
static inline CGColorSpaceRef ac_srgb(void) {
    static CGColorSpaceRef cs = NULL;
    if (!cs) cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    return cs;
}
// Paints `area` (points, y down) for a screen of `dpp` pixels a point. `px` is nil when there is nothing to paint on.
static inline AcArt ac_art(CGRect area, CGFloat dpp, AcPaint paint) {
    AcArt art = { 0 };
    CGFloat x0 = floor(CGRectGetMinX(area) * dpp + 0.001), y0 = floor(CGRectGetMinY(area) * dpp + 0.001);
    CGFloat x1 = ceil(CGRectGetMaxX(area) * dpp - 0.001), y1 = ceil(CGRectGetMaxY(area) * dpp - 0.001);
    if (!(x1 > x0 && y1 > y0 && x1 - x0 <= 8192.0 && y1 - y0 <= 8192.0)) return art;
    size_t w = (size_t)(x1 - x0), h = (size_t)(y1 - y0);
    NSMutableData *px = [NSMutableData dataWithLength:w * h * 4];
    CGContextRef ctx = px ? CGBitmapContextCreate(px.mutableBytes, w, h, 8, w * 4, ac_srgb(), AC_PX) : NULL;
    if (!ctx) return art;
    CGContextSetShouldSmoothFonts(ctx, false); // smoothing fattens light text on dark
    CGContextTranslateCTM(ctx, -x0, (CGFloat)h + y0);
    CGContextScaleCTM(ctx, dpp, -dpp);
    paint(ctx);
    CGContextRelease(ctx);
    return (AcArt){ px, w, h, (long)x0, (long)y0, dpp };
}
static inline long ac_down(long v, long f) { return v >= 0 ? v / f : -((f - 1 - v) / f); } // rounds toward minus infinity
// Averages `art` into cells of `f` by `f` pixels, the first of them at `cx`, `cy` on the screen's grid.
static inline void ac_shrink(const AcArt *art, int f, long cx, long cy, uint8_t *out, size_t w, size_t h) {
    const uint8_t *src = (const uint8_t *)art->px.bytes;
    size_t row = art->w * 4, px = (size_t)(art->x0 - cx * f), py = (size_t)(art->y0 - cy * f), half = (size_t)(f * f) / 2;
    uint16_t *sum = (uint16_t *)malloc(row * sizeof(uint16_t));
    if (!sum) return;
    for (size_t y = 0; y < art->h;) {
        size_t cell = (py + y) / (size_t)f;
        if (cell >= h) break;
        memset(sum, 0, row * sizeof(uint16_t));
        for (; y < art->h && (py + y) / (size_t)f == cell; y++) ac_tap(sum, src + y * row, row, 1);
        uint8_t *dst = out + cell * w * 4;
        for (size_t x = 0; x < art->w;) {
            size_t to = (px + x) / (size_t)f;
            if (to >= w) break;
            size_t c[4] = { half, half, half, half };
            for (; x < art->w && (px + x) / (size_t)f == to; x++) for (int i = 0; i < 4; i++) c[i] += sum[x * 4 + (size_t)i];
            for (int i = 0; i < 4; i++) dst[to * 4 + (size_t)i] = (uint8_t)(c[i] / (size_t)(f * f));
        }
    }
    free(sum);
}
// `art` softened by `sigma` points, with room round it for the haze. `area` gets what the image covers.
static inline CGImageRef ac_soften(const AcArt *art, double sigma, CGRect *area) CF_RETURNS_RETAINED;
static inline CGImageRef ac_soften(const AcArt *art, double sigma, CGRect *area) {
    if (!art->px) return NULL;
    double s = sigma * art->dpp;
    BOOL crisp = !(s >= AC_FAINT);
    long f = crisp ? 1 : ac_plate_shrink(s), pad = crisp ? 0 : (long)ceil(s * 2.6);
    long cx = ac_down(art->x0 - pad, f), cy = ac_down(art->y0 - pad, f);
    size_t w = (size_t)(-ac_down(-(art->x0 + (long)art->w + pad), f) - cx), h = (size_t)(-ac_down(-(art->y0 + (long)art->h + pad), f) - cy);
    NSData *px = art->px;
    if (!crisp) {
        NSMutableData *soft = [NSMutableData dataWithLength:w * h * 4];
        if (!soft) return NULL;
        ac_shrink(art, (int)f, cx, cy, (uint8_t *)soft.mutableBytes, w, h);
        // Averaging and stretching back already soften by about half a plate pixel.
        double own = f > 1 ? f * 0.5 : 0.0;
        ac_blur((uint8_t *)soft.mutableBytes, w, h, sqrt(fmax(0.0, s * s - own * own)) / f);
        px = soft;
    }
    CGFloat unit = f / art->dpp;
    *area = CGRectMake(cx * unit, cy * unit, w * unit, h * unit);
    CGDataProviderRef data = CGDataProviderCreateWithCFData((__bridge CFDataRef)px);
    CGImageRef img = data ? CGImageCreate(w, h, 8, 32, w * 4, ac_srgb(), AC_PX, data, NULL, true, kCGRenderingIntentDefault) : NULL;
    CGDataProviderRelease(data);
    return img;
}
// Both at once, for what is only ever shown one way.
static inline CGImageRef ac_plate(CGRect *area, CGFloat dpp, double sigma, AcPaint paint) CF_RETURNS_RETAINED;
static inline CGImageRef ac_plate(CGRect *area, CGFloat dpp, double sigma, AcPaint paint) {
    AcArt art = ac_art(*area, dpp, paint);
    return ac_soften(&art, sigma, area);
}

#endif
