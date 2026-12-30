// Screenshot Editor v4 (#4176, #4267, #4319, #4658): z-order renderer, merged
// spotlight cutouts, cached live redaction over prior marks, multiline/wrapped
// text (7 styles), image layers, selection/hit-testing, DPI-aware load/export,
// and 2x chisel highlighter cursor.
#ifndef HEX_SHOT_EDITOR_RENDER_H
#define HEX_SHOT_EDITOR_RENDER_H

#import "shot_editor_arrow.h"

// ---- Exact pure-C separable box blur & redactions (`effects.rs` / `effects/blur.rs`) ----
static inline int se_box_radius(double sigma) { int r = (int)llround(sqrt(sigma * sigma + 0.25) - 0.5); return r < 1 ? 1 : r; }
static inline void se_blur_1d(const uint8_t *src, uint8_t *dst, int len, int stride, int ch, int rad, BOOL cLo, BOOL cHi, uint8_t padVal) {
    int cnt = rad * 2 + 1, half = cnt / 2;
    uint32_t s[3] = {0, 0, 0};
    for (int k = -rad; k <= rad; k++) {
        for (int c = 0; c < ch; c++) {
            uint8_t v = (k < 0) ? (cLo ? src[c] : padVal) : (k >= len ? (cHi ? src[(len - 1) * stride + c] : padVal) : src[k * stride + c]);
            s[c] += v;
        }
    }
    for (int i = 0; i < len; i++) {
        int lv = i - rad, en = i + rad + 1;
        for (int c = 0; c < ch; c++) {
            dst[i * stride + c] = (uint8_t)((s[c] + (uint32_t)half) / (uint32_t)cnt);
            uint8_t vl = (lv < 0) ? (cLo ? src[c] : padVal) : (lv >= len ? (cHi ? src[(len - 1) * stride + c] : padVal) : src[lv * stride + c]);
            uint8_t ve = (en < 0) ? (cLo ? src[c] : padVal) : (en >= len ? (cHi ? src[(len - 1) * stride + c] : padVal) : src[en * stride + c]);
            s[c] = s[c] + ve - vl;
        }
    }
}
static inline void se_box_blur_3pass(uint8_t *buf, int w, int h, int ch, int rad, BOOL cL, BOOL cR, BOOL cT, BOOL cB, uint8_t padVal) {
    uint8_t *tmp = (uint8_t *)malloc((size_t)w * (size_t)h * (size_t)ch);
    if (!tmp) return;
    int rs = w * ch;
    for (int p = 0; p < 3; p++) {
        for (int y = 0; y < h; y++) se_blur_1d(buf + y * rs, tmp + y * rs, w, ch, ch, rad, cL, cR, padVal);
        for (int x = 0; x < w; x++) se_blur_1d(tmp + x * ch, buf + x * ch, h, rs, ch, rad, cT, cB, padVal);
    }
    free(tmp);
}
static inline CGImageRef se_create_rgba_image(const uint8_t *rgba, int w, int h) CF_RETURNS_RETAINED {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef bctx = CGBitmapContextCreate(NULL, (size_t)w, (size_t)h, 8, (size_t)w * 4, cs,
                                              kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!bctx) return NULL;
    memcpy(CGBitmapContextGetData(bctx), rgba, (size_t)w * (size_t)h * 4);
    CGImageRef img = CGBitmapContextCreateImage(bctx); CGContextRelease(bctx); return img;
}
static inline CGImageRef se_make_redact_patch(CGImageRef base, CGSize shotPx, CGRect bounds, SeStyle st, CGFloat scale) CF_RETURNS_RETAINED {
    int imgW = (int)shotPx.width, imgH = (int)shotPx.height;
    int fl = (int)llround(bounds.origin.x), ft = (int)llround(bounds.origin.y);
    int fr = (int)llround(CGRectGetMaxX(bounds)), fb = (int)llround(CGRectGetMaxY(bounds));
    int x0 = fl < 0 ? 0 : fl, y0 = ft < 0 ? 0 : ft, x1 = fr > imgW ? imgW : fr, y1 = fb > imgH ? imgH : fb;
    int w = x1 - x0, h = y1 - y0;
    if (w <= 0 || h <= 0) return NULL;
    size_t area = (size_t)w * (size_t)h;
    uint8_t *out = (uint8_t *)calloc(area, 4);
    if (!out) return NULL;
    double strength = (double)(st.strength > 100 ? 100 : st.strength), sc = scale > 0.0 ? (double)scale : 1.0;

    if (st.redaction == SE_REDACT_SECURE) {
        int rad = se_box_radius((3.0 + strength * 0.23) * sc), pad = rad * 3;
        int ml = x0 - pad < fl ? fl : x0 - pad, mt = y0 - pad < ft ? ft : y0 - pad;
        int mr = x1 + pad > fr ? fr : x1 + pad, mb = y1 + pad > fb ? fb : y1 + pad;
        int mw = mr - ml, mh = mb - mt;
        uint8_t *mask = (uint8_t *)calloc((size_t)mw * (size_t)mh, 1);
        if (!mask) { free(out); return NULL; }
        double fullH = (double)(fb - ft), step = 12.0 * sc;
        long long k = ml > fl ? (long long)((ml - fl) / step) - 1 : 0; if (k < 0) k = 0;
        for (;; k++) {
            long long idx = k * 12; double bl = fl + idx * sc; if (bl >= mr) break;
            double bw = (double)(5 + (idx % 7)) * sc;
            if (bl + bw <= ml) continue;
            double bt = ft + fullH * 0.25, bh = fullH * (0.35 + 0.2 * sin((double)idx));
            int xs = (int)fmax(floor(bl), ml), xe = (int)fmin(ceil(bl + bw), mr);
            int ys = (int)fmax(floor(bt), mt), ye = (int)fmin(ceil(bt + bh), mb);
            for (int y = ys; y < ye; y++) if (y + 0.5 >= bt && y + 0.5 < bt + bh)
                for (int x = xs; x < xe; x++) if (x + 0.5 >= bl && x + 0.5 < bl + bw) mask[(y - mt) * mw + (x - ml)] = 255;
        }
        se_box_blur_3pass(mask, mw, mh, 1, rad, NO, NO, NO, NO, 0);
        const uint32_t bg[3] = {0xc7, 0xcb, 0xd1}, ink[3] = {0x67, 0x72, 0x7f};
        for (int ly = 0; ly < h; ly++) for (int lx = 0; lx < w; lx++) {
            uint32_t a = mask[(y0 - mt + ly) * mw + (x0 - ml + lx)];
            uint8_t *o = out + ((size_t)ly * (size_t)w + (size_t)lx) * 4;
            for (int c = 0; c < 3; c++) o[c] = (uint8_t)((bg[c] * (255u - a) + ink[c] * a + 127u) / 255u);
            o[3] = 255;
        }
        free(mask);
    } else if (base) {
        uint8_t *src = (uint8_t *)calloc(area, 4);
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef sctx = src ? CGBitmapContextCreate(src, (size_t)w, (size_t)h, 8, (size_t)w * 4, cs,
                                                        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big) : NULL;
        CGColorSpaceRelease(cs);
        if (sctx) {
            CGContextSetRGBFillColor(sctx, 1, 1, 1, 1); CGContextFillRect(sctx, CGRectMake(0, 0, w, h));
            CGImageRef sub = CGImageCreateWithImageInRect(base, CGRectMake(x0, y0, w, h));
            if (sub) { CGContextDrawImage(sctx, CGRectMake(0, 0, w, h), sub); CGImageRelease(sub); }
            CGContextRelease(sctx);
        }
        if (st.redaction == SE_REDACT_PIXELATE) {
            double block = (2.0 + strength * 0.24) * sc, fw = fmax((double)(fr - fl), 1.0), fh = fmax((double)(fb - ft), 1.0);
            int cols = (int)fmax(ceil(fw / block), 1.0), rows = (int)fmax(ceil(fh / block), 1.0);
            size_t cn = (size_t)cols * (size_t)rows;
            uint64_t *sum = (uint64_t *)calloc(cn * 3, sizeof(uint64_t));
            uint32_t *cnt = (uint32_t *)calloc(cn, sizeof(uint32_t));
            if (sum && cnt && src) {
                for (int pass = 0; pass < 2; pass++) for (int ly = 0; ly < h; ly++) {
                    int cr = (int)fmin(fmax(floor(((y0 + ly + 0.5 - ft) / fh) * rows), 0.0), rows - 1.0);
                    for (int lx = 0; lx < w; lx++) {
                        int cc = (int)fmin(fmax(floor(((x0 + lx + 0.5 - fl) / fw) * cols), 0.0), cols - 1.0);
                        size_t sl = (size_t)cr * (size_t)cols + (size_t)cc, off = ((size_t)ly * (size_t)w + (size_t)lx) * 4;
                        if (pass == 0) { sum[sl*3]+=src[off]; sum[sl*3+1]+=src[off+1]; sum[sl*3+2]+=src[off+2]; cnt[sl]++; }
                        else { uint32_t c = cnt[sl]; for (int k2 = 0; k2 < 3; k2++) out[off+k2] = c ? (uint8_t)((sum[sl*3+k2]+c/2)/c) : 255; out[off+3] = 255; }
                    }
                }
            }
            free(sum); free(cnt);
        } else {
            int rad = se_box_radius((1.0 + strength * 0.24) * sc);
            uint8_t *buf = (uint8_t *)malloc(area * 3);
            if (buf && src) {
                for (size_t i = 0; i < area; i++) { buf[i*3]=src[i*4]; buf[i*3+1]=src[i*4+1]; buf[i*3+2]=src[i*4+2]; }
                // Replicate the crop's own edge pixels on every side (fail-closed: never samples
                // outside the redacted rect, and never pads with white, which haloed dark shots).
                se_box_blur_3pass(buf, w, h, 3, rad, YES, YES, YES, YES, 0);
                for (size_t i = 0; i < area; i++) { out[i*4]=buf[i*3]; out[i*4+1]=buf[i*3+1]; out[i*4+2]=buf[i*3+2]; out[i*4+3]=255; }
            }
            free(buf);
        }
        free(src);
    }
    CGImageRef res = se_create_rgba_image(out, w, h); free(out); return res;
}

static inline BOOL se_is_sampling_redact(SeMark *m) {
    return m && !m.isImage && m.tool == SE_TOOL_REDACT &&
           (m.style.redaction == SE_REDACT_PIXELATE || m.style.redaction == SE_REDACT_SMOOTH);
}
static inline BOOL se_is_spotlight(SeMark *m) {
    return m && !m.isImage && m.tool == SE_TOOL_SPOTLIGHT && m.points.count >= 2;
}
static inline CGRect se_mark_pair_rect(SeMark *m) {
    CGPoint a = m.points.firstObject.pointValue, b = m.points.lastObject.pointValue;
    return CGRectMake(fmin(a.x, b.x), fmin(a.y, b.y), fabs(b.x - a.x), fabs(b.y - a.y));
}
static inline void se_draw_redact_patch(CGContextRef ctx, CGImageRef patch, CGRect br, CGSize shotPx, CGFloat fit, SeRedactMode mode) {
    CGRect vr = CGRectMake(br.origin.x * fit, br.origin.y * fit, br.size.width * fit, br.size.height * fit);
    if (!patch) { se_fill_rrect(ctx, vr, 0.0, se_rgba(0x000000, 1.0)); return; }
    int x0 = (int)fmax(0, llround(br.origin.x)), y0 = (int)fmax(0, llround(br.origin.y));
    int x1 = (int)fmin(shotPx.width, llround(CGRectGetMaxX(br))), y1 = (int)fmin(shotPx.height, llround(CGRectGetMaxY(br)));
    CGRect dr = CGRectMake(x0 * fit, y0 * fit, (x1 - x0) * fit, (y1 - y0) * fit);
    if (dr.size.width <= 0.0 || dr.size.height <= 0.0) return;
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, dr.origin.x, dr.origin.y + dr.size.height);
    CGContextScaleCTM(ctx, 1.0, -1.0);
    CGContextSetInterpolationQuality(ctx, mode == SE_REDACT_PIXELATE ? kCGInterpolationNone : kCGInterpolationMedium);
    CGContextDrawImage(ctx, CGRectMake(0, 0, dr.size.width, dr.size.height), patch);
    CGContextRestoreGState(ctx);
}

// ---- Live redaction patch cache (#4267) ----
@interface SeRedactCache : NSObject
@property (nonatomic) uint64_t gen;
@property (nonatomic) BOOL valid;
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, id> *patches;
@property (nonatomic, strong) id priorSnapshot;
- (void)clear;
@end
@implementation SeRedactCache
- (instancetype)init {
    if ((self = [super init])) _patches = [NSMutableDictionary dictionary];
    return self;
}
- (void)clear {
    [_patches removeAllObjects];
    _priorSnapshot = nil;
    _valid = NO;
}
@end

// ---- Multiline / wrapped text (#4658) & mark drawing (flipped shot space) ----
static inline void se_draw_text_label_ex(CGContextRef ctx, CGPoint origin, NSString *text, SeStyle st, CGFloat factor, CGFloat maxWidth) {
    if (!text.length) return;
    CGFloat fsz = (CGFloat)st.size * factor;
    NSFont *font = se_mark_font(st.text, fsz);
    CGFloat lineH = ceil(fmax(fsz * 1.25, font.ascender - font.descender + font.leading));
    CGSize sz = se_measure_text_block(text, st.text, fsz, maxWidth);
    uint32_t fgHex = st.color, cHex = se_contrast_ink(st.color);
    if (se_text_is_backed(st.text)) {
        BOOL pill = (st.text == SE_TS_PILL);
        CGFloat px = fsz * (pill ? 0.56 : 0.32), py = fsz * 0.15;
        CGFloat bh = sz.height + 2.0 * py;
        CGFloat rad = pill ? fmin(bh * 0.5, (lineH + 2.0 * py) * 0.5)
                           : (st.text == SE_TS_MONO_LABEL ? 2.0 * factor : fsz * 0.22);
        se_fill_rrect(ctx, CGRectMake(origin.x - px, origin.y - py, sz.width + 2.0 * px, bh),
                      rad, se_rgba(st.color, (CGFloat)(st.bgOpacity > 100 ? 100 : st.bgOpacity) / 100.0));
        fgHex = cHex;
    }
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.lineBreakMode = maxWidth > 1.0 ? NSLineBreakByWordWrapping : NSLineBreakByClipping;
    NSStringDrawingOptions opts = NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading;
    CGFloat drawW = maxWidth > 1.0 ? ceil(maxWidth) : sz.width + 2.0;
    CGRect drawR = CGRectMake(origin.x, origin.y, drawW, sz.height + 2.0);
    NSGraphicsContext *prev = [NSGraphicsContext currentContext];
    [NSGraphicsContext setCurrentContext:[NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES]];
    if (st.text == SE_TS_OUTLINED) {
        CGContextSaveGState(ctx);
        CGContextSetLineJoin(ctx, kCGLineJoinRound);
        [text drawWithRect:drawR options:opts attributes:@{
            NSFontAttributeName: font, NSParagraphStyleAttributeName: ps,
            NSStrokeColorAttributeName: se_nscolor(se_rgba(cHex, 1)), NSStrokeWidthAttributeName: @(18.0),
        }];
        CGContextRestoreGState(ctx);
    }
    [text drawWithRect:drawR options:opts attributes:@{
        NSFontAttributeName: font, NSParagraphStyleAttributeName: ps,
        NSForegroundColorAttributeName: se_nscolor(se_rgba(fgHex, 1)),
    }];
    [NSGraphicsContext setCurrentContext:prev];
}
static inline void se_draw_text_label(CGContextRef ctx, CGPoint origin, NSString *text, SeStyle st, CGFloat factor) {
    se_draw_text_label_ex(ctx, origin, text, st, factor, 0.0);
}
static inline CGPoint se_clamp_text_origin(CGPoint pt, NSString *text, SeStyle st, CGFloat maxWidthPx, CGFloat scale, CGRect boundsPx) {
    CGFloat fsz = (CGFloat)st.size * scale;
    CGSize sz = se_measure_text_block(text, st.text, fsz, maxWidthPx);
    CGFloat px = 0.0, py = 0.0;
    if (se_text_is_backed(st.text) && text.length) {
        px = fsz * (st.text == SE_TS_PILL ? 0.56 : 0.32);
        py = fsz * 0.15;
    }
    CGFloat minX = boundsPx.origin.x + px, maxX = CGRectGetMaxX(boundsPx) - sz.width - px;
    CGFloat minY = boundsPx.origin.y + py, maxY = CGRectGetMaxY(boundsPx) - sz.height - py;
    return CGPointMake(maxX >= minX ? fmin(fmax(pt.x, minX), maxX) : minX,
                       maxY >= minY ? fmin(fmax(pt.y, minY), maxY) : minY);
}

static inline void se_add_shape_path(CGContextRef ctx, SeShape sh, CGRect r, CGFloat scaleFit) {
    if (sh == SE_SHAPE_ELLIPSE) CGContextAddEllipseInRect(ctx, r);
    else if (sh == SE_SHAPE_ROUNDED) se_add_rrect(ctx, r, fmin(fmin(22.0 * scaleFit, r.size.width * 0.25), r.size.height * 0.25));
    else CGContextAddRect(ctx, r);
}

// ---- Merged single-pass Spotlight cutouts (#4267): no double-dim or overlap re-dim ----
static inline void se_draw_spotlights_merged_ex(CGContextRef ctx, CGRect fullRect, NSArray<SeMark *> *marks,
                                                SeMark *draft, uint8_t dim, CGFloat fit, CGFloat scale) {
    CGFloat aDim = (CGFloat)(dim > 100 ? 100 : dim) / 100.0;
    if (!ctx || aDim <= 0.0 || CGRectIsEmpty(fullRect)) return;
    BOOL any = se_is_spotlight(draft);
    for (NSUInteger i = 0; !any && i < marks.count; i++) any = se_is_spotlight(marks[i]);
    if (!any) return;
    CGContextSaveGState(ctx);
    CGContextBeginTransparencyLayerWithRect(ctx, fullRect, NULL);
    se_set_fill(ctx, se_rgba(0x000000, aDim));
    CGContextFillRect(ctx, fullRect);
    CGContextSetBlendMode(ctx, kCGBlendModeClear);
    CGContextSetRGBFillColor(ctx, 0, 0, 0, 1);
    NSUInteger total = marks.count + (draft ? 1 : 0);
    for (NSUInteger i = 0; i < total; i++) {
        SeMark *m = (i < marks.count) ? marks[i] : draft;
        if (!se_is_spotlight(m)) continue;
        CGRect br = se_mark_pair_rect(m);
        CGRect vr = CGRectMake(br.origin.x * fit, br.origin.y * fit, br.size.width * fit, br.size.height * fit);
        if (vr.size.width > 0.5 && vr.size.height > 0.5) {
            CGContextBeginPath(ctx);
            se_add_shape_path(ctx, m.style.shape, vr, scale * fit);
            CGContextFillPath(ctx);
        }
    }
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);
}
static inline void se_draw_spotlights_merged(CGContextRef ctx, CGRect fullRect, NSArray<SeMark *> *marks, SeMark *draft, uint8_t dim) {
    se_draw_spotlights_merged_ex(ctx, fullRect, marks, draft, dim, 1.0, 1.0);
}
static inline NSInteger se_last_spotlight_index(NSArray<SeMark *> *marks, SeMark *draft) {
    if (se_is_spotlight(draft)) return (NSInteger)marks.count;
    for (NSInteger i = (NSInteger)marks.count - 1; i >= 0; i--) {
        if (se_is_spotlight(marks[(NSUInteger)i])) return i;
    }
    return -1;
}

static inline void se_draw_mark_ex(CGContextRef ctx, SeMark *m, CGImageRef base, CGSize shotPx,
                                   CGFloat fit, CGFloat scale, uint8_t dim, BOOL skipSpotlight) {
    if (!m || m.points.count == 0) return;
    if (m.isImage) {
        if (!m.image || m.points.count < 2) return;
        CGRect br = se_mark_pair_rect(m);
        CGRect vr = CGRectMake(br.origin.x * fit, br.origin.y * fit, br.size.width * fit, br.size.height * fit);
        if (vr.size.width <= 0.1 || vr.size.height <= 0.1) return;
        NSRect prop = NSMakeRect(0, 0, br.size.width, br.size.height);
        CGImageRef cg = [m.image CGImageForProposedRect:&prop context:nil hints:nil];
        if (!cg) return;
        CGContextSaveGState(ctx);
        CGContextTranslateCTM(ctx, vr.origin.x, vr.origin.y + vr.size.height);
        CGContextScaleCTM(ctx, 1.0, -1.0);
        CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
        CGContextDrawImage(ctx, CGRectMake(0, 0, vr.size.width, vr.size.height), cg);
        CGContextRestoreGState(ctx);
        return;
    }
    SeStyle st = m.style; CGFloat sf = scale * fit, lw = (st.size > 0 ? (CGFloat)st.size : 4.0) * sf;
    SeRgba col = se_rgba(st.color, 1.0);
    if (m.tool == SE_TOOL_TEXT) {
        CGPoint p = m.points[0].pointValue;
        se_draw_text_label_ex(ctx, CGPointMake(p.x * fit, p.y * fit), m.text, st, sf, m.maxWidth > 0.0 ? m.maxWidth * fit : 0.0);
        return;
    }
    if (m.tool == SE_TOOL_PEN) {
        CGContextSaveGState(ctx); CGContextSetLineCap(ctx, kCGLineCapRound); CGContextSetLineJoin(ctx, kCGLineJoinRound);
        CGContextSetLineWidth(ctx, lw); se_set_stroke(ctx, col);
        CGPoint p0 = m.points[0].pointValue; CGContextMoveToPoint(ctx, p0.x * fit, p0.y * fit);
        if (m.points.count == 1) CGContextAddLineToPoint(ctx, p0.x * fit + 0.01, p0.y * fit);
        for (NSUInteger i = 1; i < m.points.count; i++) { CGPoint p = m.points[i].pointValue; CGContextAddLineToPoint(ctx, p.x * fit, p.y * fit); }
        CGContextStrokePath(ctx); CGContextRestoreGState(ctx); return;
    }
    CGPoint a = m.points.firstObject.pointValue, b = m.points.lastObject.pointValue;
    CGPoint pa = CGPointMake(a.x * fit, a.y * fit), pb = CGPointMake(b.x * fit, b.y * fit);
    CGRect br = CGRectMake(fmin(a.x, b.x), fmin(a.y, b.y), fabs(b.x - a.x), fabs(b.y - a.y));
    CGRect vr = CGRectMake(br.origin.x * fit, br.origin.y * fit, br.size.width * fit, br.size.height * fit);

    if (m.tool == SE_TOOL_ARROW) {
        se_draw_arrow_mark(ctx, pa, pb, st, m.bend * fit, sf);
    } else if (m.tool == SE_TOOL_LINE) {
        CGContextSaveGState(ctx); CGContextSetLineCap(ctx, kCGLineCapRound); CGContextSetLineJoin(ctx, kCGLineJoinRound);
        CGContextSetLineWidth(ctx, lw); se_set_stroke(ctx, col);
        CGContextMoveToPoint(ctx, pa.x, pa.y); CGContextAddLineToPoint(ctx, pb.x, pb.y);
        CGContextStrokePath(ctx); CGContextRestoreGState(ctx);
    } else if (m.tool == SE_TOOL_SHAPE) {
        CGContextSaveGState(ctx); CGContextBeginPath(ctx); se_add_shape_path(ctx, st.shape, vr, sf);
        if (st.filled) { se_set_fill(ctx, col); CGContextFillPath(ctx); }
        else { CGContextSetLineWidth(ctx, lw); CGContextSetLineJoin(ctx, kCGLineJoinRound); se_set_stroke(ctx, col); CGContextStrokePath(ctx); }
        CGContextRestoreGState(ctx);
    } else if (m.tool == SE_TOOL_HIGHLIGHT) {
        CGFloat op = (CGFloat)(st.opacity > 100 ? 100 : st.opacity) / 100.0;
        if (op <= 0.0 || vr.size.width <= 0.1 || vr.size.height <= 0.1) return;
        CGContextSaveGState(ctx);
        // Normal alpha keeps colored highlighters legible on dark screenshots (Multiply
        // vanished into near-black) while staying translucent over light text.
        CGContextSetBlendMode(ctx, kCGBlendModeNormal);
        CGContextBeginPath(ctx); se_add_shape_path(ctx, st.shape, vr, sf);
        se_set_fill(ctx, se_rgba(st.color, op)); CGContextFillPath(ctx); CGContextRestoreGState(ctx);
    } else if (m.tool == SE_TOOL_SPOTLIGHT) {
        if (skipSpotlight) return;
        se_draw_spotlights_merged_ex(ctx, CGRectMake(0, 0, shotPx.width * fit, shotPx.height * fit), nil, m, dim, fit, scale);
    } else if (m.tool == SE_TOOL_REDACT && vr.size.width > 0.5 && vr.size.height > 0.5) {
        if (st.redaction == SE_REDACT_BLACK) { se_fill_rrect(ctx, vr, 0.0, se_rgba(0x000000, 1.0)); return; }
        CGImageRef patch = se_make_redact_patch(base, shotPx, br, st, scale);
        se_draw_redact_patch(ctx, patch, br, shotPx, fit, st.redaction);
        if (patch) CGImageRelease(patch);
    }
}
static inline void se_draw_mark(CGContextRef ctx, SeMark *m, CGImageRef base, CGSize shotPx, CGFloat fit, CGFloat scale, uint8_t dim) {
    se_draw_mark_ex(ctx, m, base, shotPx, fit, scale, dim, NO);
}

// Draws all marks + optional draft in y-down shot-pixel coordinates (caller scales ctx by fit).
static inline void se_draw_marks_live(CGContextRef ctx, CGImageRef baseImg, CGSize shotPx,
                                      NSArray<SeMark *> *marks, SeMark *draft, NSInteger editingTextIdx,
                                      uint8_t dim, CGFloat scale, uint64_t renderGen, SeRedactCache *cache) {
    if (!ctx) return;
    if (cache && (!cache.valid || cache.gen != renderGen)) {
        [cache clear];
        cache.gen = renderGen;
        cache.valid = YES;
    }
    NSMutableDictionary<NSNumber *, id> *patches = cache ? cache.patches : [NSMutableDictionary dictionary];
    CGRect full = CGRectMake(0, 0, shotPx.width, shotPx.height);
    NSInteger lastSpot = se_last_spotlight_index(marks, draft);
    BOOL sawPrior = NO, needOffscreen = NO;
    for (NSUInteger i = 0; i < marks.count; i++) {
        if ((NSInteger)i == editingTextIdx) continue;
        SeMark *m = marks[i];
        if (sawPrior && se_is_sampling_redact(m) && !patches[@(i)]) { needOffscreen = YES; break; }
        if (m.points.count > 0) sawPrior = YES;
    }
    BOOL draftNeedsSnap = sawPrior && se_is_sampling_redact(draft) && !(cache && cache.priorSnapshot);
    if (!needOffscreen && !draftNeedsSnap && se_is_sampling_redact(draft) && !(cache && cache.priorSnapshot)) {
        for (NSUInteger i = 0; i < marks.count; i++) {
            if ((NSInteger)i != editingTextIdx && marks[i].points.count > 0) { draftNeedsSnap = YES; break; }
        }
    }
    CGImageRef localSnap = NULL;
    size_t bw = baseImg ? CGImageGetWidth(baseImg) : 0, bh = baseImg ? CGImageGetHeight(baseImg) : 0;
    if ((needOffscreen || draftNeedsSnap) && bw > 0 && bh > 0) {
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef off = CGBitmapContextCreate(NULL, bw, bh, 8, bw * 4, cs,
                                                 kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(cs);
        if (off) {
            CGContextDrawImage(off, CGRectMake(0, 0, (CGFloat)bw, (CGFloat)bh), baseImg);
            CGContextTranslateCTM(off, 0, (CGFloat)bh);
            CGContextScaleCTM(off, 1.0, -1.0);
            for (NSUInteger i = 0; i < marks.count; i++) {
                if ((NSInteger)i == editingTextIdx) continue;
                SeMark *m = marks[i];
                if (se_is_sampling_redact(m) && m.points.count >= 2) {
                    CGRect br = se_mark_pair_rect(m);
                    if (br.size.width > 0.5 && br.size.height > 0.5) {
                        CGImageRef p = (__bridge CGImageRef)patches[@(i)];
                        if (!p) {
                            CGImageRef cur = CGBitmapContextCreateImage(off);
                            CGImageRef made = se_make_redact_patch(cur ?: baseImg, shotPx, br, m.style, scale);
                            if (cur) CGImageRelease(cur);
                            if (made) { patches[@(i)] = CFBridgingRelease(made); p = (__bridge CGImageRef)patches[@(i)]; }
                        }
                        se_draw_redact_patch(off, p, br, shotPx, 1.0, m.style.redaction);
                    }
                } else {
                    se_draw_mark_ex(off, m, baseImg, shotPx, 1.0, scale, dim, YES);
                }
                if ((NSInteger)i == lastSpot) se_draw_spotlights_merged_ex(off, full, marks, draft, dim, 1.0, scale);
            }
            if (draftNeedsSnap) {
                CGImageRef snap = CGBitmapContextCreateImage(off);
                if (snap) {
                    if (cache) cache.priorSnapshot = CFBridgingRelease(snap);
                    else localSnap = snap;
                }
            }
            CGContextRelease(off);
        }
    }

    for (NSUInteger i = 0; i < marks.count; i++) {
        if ((NSInteger)i == editingTextIdx) continue;
        SeMark *m = marks[i];
        if (!m.isImage && m.tool == SE_TOOL_REDACT && m.style.redaction != SE_REDACT_BLACK && m.points.count >= 2) {
            CGRect br = se_mark_pair_rect(m);
            if (br.size.width > 0.5 && br.size.height > 0.5) {
                CGImageRef p = (__bridge CGImageRef)patches[@(i)];
                if (!p) {
                    CGImageRef made = se_make_redact_patch(baseImg, shotPx, br, m.style, scale);
                    if (made) { patches[@(i)] = CFBridgingRelease(made); p = (__bridge CGImageRef)patches[@(i)]; }
                }
                se_draw_redact_patch(ctx, p, br, shotPx, 1.0, m.style.redaction);
            }
        } else {
            se_draw_mark_ex(ctx, m, baseImg, shotPx, 1.0, scale, dim, YES);
        }
        if ((NSInteger)i == lastSpot) se_draw_spotlights_merged_ex(ctx, full, marks, draft, dim, 1.0, scale);
    }
    if (draft) {
        CGImageRef draftBase = baseImg;
        if (se_is_sampling_redact(draft)) {
            CGImageRef snap = localSnap ?: (cache ? (__bridge CGImageRef)cache.priorSnapshot : NULL);
            if (snap) draftBase = snap;
        }
        se_draw_mark_ex(ctx, draft, draftBase, shotPx, 1.0, scale, dim, YES);
        if (lastSpot == (NSInteger)marks.count) se_draw_spotlights_merged_ex(ctx, full, marks, draft, dim, 1.0, scale);
    }
    if (localSnap) CGImageRelease(localSnap);
}

static inline void se_draw_selection(CGContextRef ctx, const SeState *st, NSArray<SeMark *> *marks, CGFloat fit, CGFloat scale) {
    if (st->isTyping || st->selectedIdx < 0 || (NSUInteger)st->selectedIdx >= marks.count) return;
    SeMark *m = marks[(NSUInteger)st->selectedIdx];
    CGRect br = [m boundsWithScale:scale], vr = CGRectMake(br.origin.x * fit, br.origin.y * fit, br.size.width * fit, br.size.height * fit);
    NSColor *line = hg_rgba(HG_BLUE, 1.0);
    if (m.isImage || m.tool == SE_TOOL_SHAPE || m.tool == SE_TOOL_REDACT || m.tool == SE_TOOL_SPOTLIGHT) {
        if (m.isImage || m.tool == SE_TOOL_REDACT) hg_stroke(ctx, CGRectInset(vr, -0.75, -0.75), 0.0, 1.5, line);
        else if (m.tool == SE_TOOL_SPOTLIGHT) {
            CGContextBeginPath(ctx); se_add_shape_path(ctx, m.style.shape, vr, scale * fit);
            CGContextSetLineWidth(ctx, 1.5); CGContextSetStrokeColorWithColor(ctx, line.CGColor); CGContextStrokePath(ctx);
        }
        CGFloat x1 = CGRectGetMaxX(vr), y1 = CGRectGetMaxY(vr);
        CGPoint cs[4] = {{vr.origin.x,vr.origin.y},{x1,vr.origin.y},{x1,y1},{vr.origin.x,y1}};
        for (int i = 0; i < 4; i++) hg_draw_handle(ctx, cs[i].x, cs[i].y, SE_HANDLE_SIZE);
    } else if ((m.tool == SE_TOOL_LINE || m.tool == SE_TOOL_ARROW) && st->tool == SE_TOOL_SELECT) {
        CGPoint a = m.points.firstObject.pointValue, b = m.points.lastObject.pointValue;
        hg_draw_handle(ctx, a.x * fit, a.y * fit, SE_HANDLE_SIZE);
        hg_draw_handle(ctx, b.x * fit, b.y * fit, SE_HANDLE_SIZE);
        if (m.tool == SE_TOOL_ARROW) {
            CGPoint bp = se_arrow_bend_point(a, b, m.style.arrowKind, m.bend);
            CGFloat bx = bp.x * fit, by = bp.y * fit;
            CGRect hr = CGRectMake(bx - 4.0, by - 4.0, 8.0, 8.0);
            hg_glow(ctx, bx, by, 7.0, 0x000000, 0.42);
            hg_fill(ctx, hr, 4.0, hg_white(1.0));
            hg_stroke(ctx, hr, 4.0, 1.25, line);
        }
    } else if (m.tool == SE_TOOL_TEXT && st->tool == SE_TOOL_SELECT) {
        CGRect box = CGRectInset(vr, -6.0, -6.0);
        hg_stroke(ctx, box, 5.0, 1.5, line);
        CGFloat midY = CGRectGetMidY(box), ph = fmin(16.0, fmax(10.0, box.size.height - 6.0));
        CGFloat xs[2] = { box.origin.x, CGRectGetMaxX(box) };
        for (int i = 0; i < 2; i++) {
            CGRect pr = CGRectMake(xs[i] - 2.5, midY - ph * 0.5, 5.0, ph);
            hg_glow(ctx, xs[i], midY, 6.0, 0x000000, 0.38);
            hg_fill(ctx, pr, 2.5, hg_white(1.0));
            hg_stroke(ctx, pr, 2.5, 1.0, line);
        }
    } else if (st->tool == SE_TOOL_SELECT) {
        hg_stroke(ctx, CGRectInset(vr, -6.0, -6.0), 5.0, 1.5, line);
    }
}

// The part to be cut away darkens. What stays has a fine line, thirds to compose by, and a grip at each corner
// and side, all outside it so they hide nothing.
static inline void se_draw_crop_overlay(CGContextRef ctx, const SeState *st, SeLayout l) {
    if (st->tool != SE_TOOL_CROP) return;
    CGRect fr = st->hasCrop ? st->crop : CGRectMake(0, 0, l.shotPx.width, l.shotPx.height);
    CGRect ir = CGRectOffset(l.image, l.panel.origin.x, l.panel.origin.y);
    CGRect cr = CGRectMake(ir.origin.x + fr.origin.x * l.fit, ir.origin.y + fr.origin.y * l.fit, fr.size.width * l.fit, fr.size.height * l.fit);
    CGContextSaveGState(ctx); hg_clip(ctx, ir, SE_INNER_RADIUS);
    CGContextBeginPath(ctx); CGContextAddRect(ctx, ir); CGContextAddRect(ctx, cr);
    CGContextSetFillColorWithColor(ctx, hg_black(0.55).CGColor); CGContextEOFillPath(ctx); CGContextRestoreGState(ctx);
    CGFloat x0 = cr.origin.x, y0 = cr.origin.y, w = cr.size.width, h = cr.size.height, x1 = x0 + w, y1 = y0 + h;
    CGContextSetFillColorWithColor(ctx, hg_white(0.34).CGColor);
    for (int i = 1; i < 3; i++) {
        CGContextFillRect(ctx, CGRectMake(round(x0 + w * i / 3.0), y0, 0.5, h));
        CGContextFillRect(ctx, CGRectMake(x0, round(y0 + h * i / 3.0), w, 0.5));
    }
    CGContextSaveGState(ctx);
    CGContextSetShadowWithColor(ctx, CGSizeZero, 2.0, hg_black(0.55).CGColor);
    CGContextBeginTransparencyLayer(ctx, NULL);
    hg_stroke(ctx, CGRectInset(cr, -1.0, -1.0), 0.0, 1.0, hg_white(1.0));
    CGFloat t = 3.0, arm = fmin(20.0, fmin(w, h) * 0.3), bar = fmin(24.0, fmin(w, h) * 0.3);
    CGContextSetFillColorWithColor(ctx, hg_white(1.0).CGColor);
    for (int i = 0; i < 4; i++) {
        BOOL r = (i & 1) != 0, b = (i & 2) != 0;
        CGContextFillRect(ctx, CGRectMake(r ? x1 - arm : x0 - t, b ? y1 : y0 - t, arm + t, t));
        CGContextFillRect(ctx, CGRectMake(r ? x1 : x0 - t, b ? y1 - arm : y0 - t, t, arm + t));
    }
    CGContextFillRect(ctx, CGRectMake(x0 + (w - bar) * 0.5, y0 - t, bar, t));
    CGContextFillRect(ctx, CGRectMake(x0 + (w - bar) * 0.5, y1, bar, t));
    CGContextFillRect(ctx, CGRectMake(x0 - t, y0 + (h - bar) * 0.5, t, bar));
    CGContextFillRect(ctx, CGRectMake(x1, y0 + (h - bar) * 0.5, t, bar));
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);
}

static inline void se_draw_comment_pins(CGContextRef ctx, const SeState *st, NSArray<SeMark *> *marks, SeLayout l, SeHitList *hits) {
    CGFloat ox = l.panel.origin.x + l.image.origin.x, oy = l.panel.origin.y + l.image.origin.y;
    for (NSUInteger i = 0; i < marks.count; i++) {
        SeMark *m = marks[i];
        if (m.isImage || m.tool != SE_TOOL_ARROW || m.points.count == 0 || m.comment.length == 0) continue;
        if (st->popup == SE_POPUP_COMMENT && st->commentMarkIdx == (NSInteger)i) continue;
        CGPoint t = m.points[0].pointValue;
        if (!CGRectContainsPoint(CGRectInset(l.viewport, -0.5, -0.5), t)) continue;
        CGPoint p = CGPointMake(ox + (t.x - l.viewport.origin.x) * l.fit, oy + (t.y - l.viewport.origin.y) * l.fit);
        if (ctx) {
            hg_glow(ctx, p.x, p.y + 0.5, 10.0, 0x000000, 0.46);
            hg_fill(ctx, CGRectMake(p.x - 6, p.y - 6, 12, 12), 6, hg_white(1.0));
            hg_fill(ctx, CGRectMake(p.x - 4, p.y - 4, 8, 8), 4, hg_rgba(m.style.color, 1.0));
        }
        se_hit_add(hits, CGRectMake(p.x - 14, p.y - 14, 28, 28), SE_HIT_PIN_BASE + (int)i, YES, YES);
    }
}

static inline NSInteger se_hit_test_marks(NSArray<SeMark *> *marks, CGPoint pt, CGFloat scale) {
    CGFloat pad = 7.0 * scale;
    for (NSInteger i = (NSInteger)marks.count - 1; i >= 0; i--) {
        SeMark *m = marks[(NSUInteger)i]; if (m.points.count == 0) continue;
        if (m.isImage) {
            if (CGRectContainsPoint(CGRectInset([m boundsWithScale:scale], -pad, -pad), pt)) return i;
        } else if (m.tool == SE_TOOL_ARROW) {
            if (se_hit_arrow_mark(m.points.firstObject.pointValue, m.points.lastObject.pointValue,
                                  m.style, m.bend, pt, pad + m.style.size * scale * 0.5)) return i;
        } else if (m.tool == SE_TOOL_LINE) {
            if (se_dist_seg(pt, m.points.firstObject.pointValue, m.points.lastObject.pointValue) <= pad + m.style.size * scale * 0.5) return i;
        } else if (m.tool == SE_TOOL_PEN) {
            if (m.points.count == 1 && hypot(pt.x - m.points[0].pointValue.x, pt.y - m.points[0].pointValue.y) <= pad) return i;
            for (NSUInteger k = 1; k < m.points.count; k++)
                if (se_dist_seg(pt, m.points[k-1].pointValue, m.points[k].pointValue) <= pad + m.style.size * scale * 0.5) return i;
        } else if (CGRectContainsPoint(CGRectInset([m boundsWithScale:scale], -pad, -pad), pt)) return i;
    }
    return -1;
}
static inline int se_hit_crop_handle(CGRect crop, CGPoint pt, CGFloat fit) {
    CGFloat r = 10.0 / fmax(fit, 0.05), x0 = crop.origin.x, y0 = crop.origin.y, x1 = CGRectGetMaxX(crop), y1 = CGRectGetMaxY(crop), xm = (x0+x1)*0.5, ym = (y0+y1)*0.5;
    CGPoint pts[8] = {{x0,y0},{xm,y0},{x1,y0},{x1,ym},{x1,y1},{xm,y1},{x0,y1},{x0,ym}};
    for (int i = 0; i < 8; i++) if (fabs(pt.x - pts[i].x) <= r && fabs(pt.y - pts[i].y) <= r) return i;
    return CGRectContainsPoint(crop, pt) ? 8 : -1;
}
static inline int se_hit_mark_handle(SeMark *m, CGPoint pt, CGFloat fit, CGFloat scale) {
    if (!m || m.points.count == 0) return -1;
    CGFloat inv = 1.0 / fmax(fit, 0.05), reach = 8.0 * inv;
    if (m.isImage || m.tool == SE_TOOL_SHAPE || m.tool == SE_TOOL_REDACT || m.tool == SE_TOOL_SPOTLIGHT) {
        CGRect r = [m boundsWithScale:scale];
        CGPoint cs[4] = {{r.origin.x,r.origin.y},{CGRectGetMaxX(r),r.origin.y},{CGRectGetMaxX(r),CGRectGetMaxY(r)},{r.origin.x,CGRectGetMaxY(r)}};
        for (int i = 0; i < 4; i++) if (fabs(pt.x - cs[i].x) <= reach && fabs(pt.y - cs[i].y) <= reach) return i;
    } else if (m.tool == SE_TOOL_LINE || m.tool == SE_TOOL_ARROW) {
        CGPoint a = m.points.firstObject.pointValue, b = m.points.lastObject.pointValue;
        if (hypot(pt.x - a.x, pt.y - a.y) <= reach) return 0;
        if (hypot(pt.x - b.x, pt.y - b.y) <= reach) return 1;
        if (m.tool == SE_TOOL_ARROW) {
            CGPoint bp = se_arrow_bend_point(a, b, m.style.arrowKind, m.bend);
            if (hypot(pt.x - bp.x, pt.y - bp.y) <= reach) return SE_HANDLE_ARROW_BEND;
        }
    } else if (m.tool == SE_TOOL_TEXT) {
        CGRect r = [m boundsWithScale:scale];
        CGFloat pad = 6.0 * inv, rx = 7.0 * inv, ry = 12.0 * inv, my = CGRectGetMidY(r);
        if (fabs(pt.x - (r.origin.x - pad)) <= rx && fabs(pt.y - my) <= ry) return SE_HANDLE_TEXT_LEFT;
        if (fabs(pt.x - (CGRectGetMaxX(r) + pad)) <= rx && fabs(pt.y - my) <= ry) return SE_HANDLE_TEXT_RIGHT;
    }
    return -1;
}

// ---- 2x chisel highlighter cursor (#4267) ----
static inline NSCursor *se_highlight_cursor(void) {
    static NSCursor *cur = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef ctx = CGBitmapContextCreate(NULL, 48, 48, 8, 48 * 4, cs,
                                                 kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(cs);
        if (!ctx) return;
        CGContextTranslateCTM(ctx, 0, 48);
        CGContextScaleCTM(ctx, 2.0, -2.0);
        CGContextSetLineCap(ctx, kCGLineCapRound);
        CGContextSetLineJoin(ctx, kCGLineJoinRound);
        void (^addBarrel)(void) = ^{
            CGContextMoveToPoint(ctx, 5.5, 13.0);
            CGContextAddLineToPoint(ctx, 15.0, 3.5);
            CGContextAddLineToPoint(ctx, 20.5, 9.0);
            CGContextAddLineToPoint(ctx, 11.0, 18.5);
            CGContextClosePath(ctx);
        };
        void (^addNib)(void) = ^{
            CGContextMoveToPoint(ctx, 6.5, 14.0);
            CGContextAddLineToPoint(ctx, 3.5, 18.0);
            CGContextAddLineToPoint(ctx, 4.0, 20.0);
            CGContextAddLineToPoint(ctx, 6.5, 20.0);
            CGContextAddLineToPoint(ctx, 10.0, 17.5);
            CGContextClosePath(ctx);
        };
        // White halo for legibility over dark screenshots.
        CGContextBeginPath(ctx); addBarrel(); addNib();
        CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, 0.96);
        CGContextSetLineWidth(ctx, 3.2);
        CGContextStrokePath(ctx);
        // Barrel fill + dark chisel nib + crisp dark outline.
        CGContextBeginPath(ctx); addBarrel();
        CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 0.96);
        CGContextFillPath(ctx);
        CGContextBeginPath(ctx); addNib();
        CGContextSetRGBFillColor(ctx, 0.09, 0.09, 0.09, 0.92);
        CGContextFillPath(ctx);
        CGContextBeginPath(ctx); addBarrel(); addNib();
        CGContextSetRGBStrokeColor(ctx, 0.09, 0.09, 0.09, 1.0);
        CGContextSetLineWidth(ctx, 1.4);
        CGContextStrokePath(ctx);
        CGImageRef cg = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!cg) return;
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:cg];
        CGImageRelease(cg);
        rep.size = NSMakeSize(24.0, 24.0);
        NSImage *img = [[NSImage alloc] initWithSize:NSMakeSize(24.0, 24.0)];
        [img addRepresentation:rep];
        cur = [[NSCursor alloc] initWithImage:img hotSpot:NSMakePoint(4.0, 20.0)];
    });
    return cur ?: [NSCursor crosshairCursor];
}

// ---- Flattened export & DPI-aware image loading (#4319) ----
static inline NSData *se_export_flattened(CGImageRef base, CGFloat scale, NSArray<SeMark *> *marks,
                                          uint8_t dim, BOOL hasCrop, CGRect crop, BOOL isJPEG, NSData **outTIFF) {
    if (!base) return nil;
    size_t bw = CGImageGetWidth(base), bh = CGImageGetHeight(base);
    CGRect full = CGRectMake(0, 0, (CGFloat)bw, (CGFloat)bh);
    CGRect vp = (hasCrop && crop.size.width >= 1 && crop.size.height >= 1) ? CGRectIntersection(full, crop) : full;
    size_t ow = (size_t)fmax(1.0, llround(vp.size.width)), oh = (size_t)fmax(1.0, llround(vp.size.height));
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, bw, bh, 8, bw * 4, cs, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!ctx) return nil;
    CGContextDrawImage(ctx, full, base);
    CGContextTranslateCTM(ctx, 0, (CGFloat)bh); CGContextScaleCTM(ctx, 1.0, -1.0);
    NSInteger lastSpot = se_last_spotlight_index(marks, nil);
    for (NSUInteger i = 0; i < marks.count; i++) {
        SeMark *m = marks[i];
        CGImageRef cur = se_is_sampling_redact(m) ? CGBitmapContextCreateImage(ctx) : NULL;
        se_draw_mark_ex(ctx, m, cur ?: base, full.size, 1.0, scale, dim, YES);
        if (cur) CGImageRelease(cur);
        if ((NSInteger)i == lastSpot) se_draw_spotlights_merged_ex(ctx, full, marks, nil, dim, 1.0, scale);
    }
    CGImageRef flat = CGBitmapContextCreateImage(ctx); CGContextRelease(ctx);
    if (!flat) return nil;
    CGImageRef outImg = (ow != bw || oh != bh)
        ? CGImageCreateWithImageInRect(flat, CGRectMake(floor(vp.origin.x), floor(vp.origin.y), (CGFloat)ow, (CGFloat)oh))
        : CGImageRetain(flat);
    CGImageRelease(flat);
    if (!outImg) return nil;
    CGFloat dpi = 72.0 * se_clamp_dpi_scale(scale);
    NSDictionary *dpiProps = @{
        (__bridge NSString *)kCGImagePropertyDPIWidth: @(dpi),
        (__bridge NSString *)kCGImagePropertyDPIHeight: @(dpi),
    };
    NSMutableDictionary *dstProps = [dpiProps mutableCopy];
    if (isJPEG) dstProps[(__bridge NSString *)kCGImageDestinationLossyCompressionQuality] = @(0.92);
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef dst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)data,
        (__bridge CFStringRef)(isJPEG ? UTTypeJPEG.identifier : UTTypePNG.identifier), 1, NULL);
    if (dst) { CGImageDestinationAddImage(dst, outImg, (__bridge CFDictionaryRef)dstProps); CGImageDestinationFinalize(dst); CFRelease(dst); }
    if (outTIFF) {
        NSMutableData *td = [NSMutableData data];
        CGImageDestinationRef tdst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)td, (__bridge CFStringRef)UTTypeTIFF.identifier, 1, NULL);
        if (tdst) { CGImageDestinationAddImage(tdst, outImg, (__bridge CFDictionaryRef)dpiProps); CGImageDestinationFinalize(tdst); CFRelease(tdst); }
        *outTIFF = td.length ? td : nil;
    }
    CGImageRelease(outImg);
    return data.length ? data : nil;
}

static inline NSData *se_read_regular_file(const char *path, size_t max_bytes) {
    if (!path || !path[0]) return nil;
    size_t plen = strlen(path);
    if (plen >= SE_PATH_MAX || path[plen - 1] == '/') return nil;
    char copy[SE_PATH_MAX]; memcpy(copy, path, plen + 1);
    char *sl = strrchr(copy, '/');
    const char *dir = sl ? (sl == copy ? "/" : copy) : ".", *base = sl ? sl + 1 : copy;
    if (!base[0] || !strcmp(base, ".") || !strcmp(base, "..")) return nil;
    if (sl && sl != copy) *sl = '\0';
    int pfd = open(dir, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (pfd < 0) return nil;
    int fd = openat(pfd, base, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
    close(pfd);
    if (fd < 0) return nil;
    struct stat st;
    if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_size <= 0 || (uint64_t)st.st_size > max_bytes) { close(fd); return nil; }
    size_t sz = (size_t)st.st_size, off = 0;
    uint8_t *buf = (uint8_t *)malloc(sz);
    if (!buf) { close(fd); return nil; }
    for (;;) {
        uint8_t extra = 0;
        ssize_t n = read(fd, (off < sz) ? (buf + off) : &extra, (off < sz) ? (sz - off) : 1u);
        if (n > 0) { if (off >= sz) { free(buf); close(fd); return nil; } off += (size_t)n; continue; }
        if (n == 0) break;
        if (errno == EINTR) continue;
        free(buf); close(fd); return nil;
    }
    close(fd);
    return off ? [NSData dataWithBytesNoCopy:buf length:off freeWhenDone:YES] : (free(buf), (NSData *)nil);
}
static inline CGImageRef se_load_cgimage_ex(const char *path, CGFloat *outScale) CF_RETURNS_RETAINED {
    if (outScale) *outScale = 0.0;
    NSData *data = se_read_regular_file(path, (size_t)SE_MAX_FILE_BYTES);
    if (!data) return NULL;
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!src || CGImageSourceGetCount(src) == 0) { if (src) CFRelease(src); return NULL; }
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
    NSInteger orient = 1, pw = 0, ph = 0;
    CGFloat parsedScale = 0.0;
    if (props) {
        NSNumber *on = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyOrientation);
        NSNumber *wn = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelWidth);
        NSNumber *hn = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelHeight);
        NSNumber *dn = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyDPIWidth);
        if (!dn) dn = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyDPIHeight);
        if (on) orient = on.integerValue;
        if (wn) pw = wn.integerValue;
        if (hn) ph = hn.integerValue;
        if ([dn isKindOfClass:[NSNumber class]]) {
            double dpi = dn.doubleValue;
            if (isfinite(dpi) && dpi > 0.0) parsedScale = se_clamp_dpi_scale((CGFloat)(dpi / 72.0));
        }
        CFRelease(props);
    }
    if (pw <= 0 || ph <= 0 || pw > 16384 || ph > 16384) { CFRelease(src); return NULL; }
    CGImageRef img = (orient > 1 && orient <= 8)
        ? CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)@{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
            (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(pw > ph ? pw : ph) })
        : CGImageSourceCreateImageAtIndex(src, 0, NULL);
    CFRelease(src);
    if (img && (CGImageGetWidth(img) == 0 || CGImageGetHeight(img) == 0)) { CGImageRelease(img); return NULL; }
    if (img && outScale) *outScale = parsedScale;
    return img;
}
static inline CGImageRef se_load_cgimage(const char *path) CF_RETURNS_RETAINED {
    return se_load_cgimage_ex(path, NULL);
}
#endif // HEX_SHOT_EDITOR_RENDER_H
