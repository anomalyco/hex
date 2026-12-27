// Headless macOS annotation media: AVFoundation keyframe extraction, CoreGraphics stroke/badge
// compositing with normalized autocrop, and a dark contact sheet (no AppKit windows).
#import "hex_host.h"
#import "annot_style.h"
#import <AVFoundation/AVFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <Foundation/Foundation.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
typedef struct { CGFloat r, g, b, a; } HexRGBA;
typedef struct { const char *name; HexRGBA c; } HexNamed;
static NSString *hex_annot_nsstring(const uint8_t *bytes, uint64_t len, uint64_t cap) {
    if (!bytes || len == 0) return @"";
    uint64_t n = hex_utf8_safe_prefix((const char *)bytes, len, cap);
    if (n == 0) return @"";
    NSString *s = [[NSString alloc] initWithBytes:bytes length:(NSUInteger)n encoding:NSUTF8StringEncoding];
    if (!s) s = [[NSString alloc] initWithBytes:bytes length:(NSUInteger)n encoding:NSISOLatin1StringEncoding];
    return s ?: @""; }
static NSString *hex_annot_path_string(const uint8_t *bytes, uint64_t len) {
    if (!bytes || len == 0 || len > 4096 || memchr(bytes, 0, (size_t)len)) return nil;
    return [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSUTF8StringEncoding];
}
static NSString *hex_annot_truncate(NSString *s, uint64_t cap) {
    const char *utf8 = s.length ? s.UTF8String : NULL;
    if (!utf8) return @"";
    uint64_t n = hex_utf8_safe_prefix(utf8, (uint64_t)strlen(utf8), cap);
    return n ? ([[NSString alloc] initWithBytes:utf8 length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @"") : @""; } static NSString *hex_annot_trim(NSString *s) {
    return [s stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet]; } static NSString *hex_annot_drop_cr(NSString *s) {
    return (s.length && [s characterAtIndex:s.length - 1] == '\r') ? [s substringToIndex:s.length - 1] : s; } static CGImageRef hex_annot_load_png(NSString *path) {
    if (!path.length) return NULL;
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:path], NULL);
    if (!src) return NULL;
    CGImageRef img = CGImageSourceCreateImageAtIndex(src, 0, NULL);
    CFRelease(src);
    return img; } static BOOL hex_annot_write_png(CGImageRef img, NSString *path) {
    if (!img || !path.length || [path hasSuffix:@"/"]) return NO;
    const char *destFs = path.fileSystemRepresentation;
    if (!destFs || !destFs[0] || strlen(destFs) > 4096) return NO;
    NSString *base = [path lastPathComponent];
    if (!base.length || [base isEqualToString:@"."] || [base isEqualToString:@".."] || [base isEqualToString:@"/"]) return NO;
    const char *baseFs = base.fileSystemRepresentation;
    if (!baseFs || !baseFs[0] || strchr(baseFs, '/')) return NO;
    NSString *parent = [path stringByDeletingLastPathComponent];
    if (!parent.length) parent = @".";
    const char *parentFs = parent.fileSystemRepresentation;
    if (!parentFs || !parentFs[0]) return NO;
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef dst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)data,
        (__bridge CFStringRef)UTTypePNG.identifier, 1, NULL);
    if (!dst) return NO;
    CGImageDestinationAddImage(dst, img, NULL);
    BOOL ok = CGImageDestinationFinalize(dst);
    CFRelease(dst);
    if (!ok || !data.length) return NO;
    (void)parentFs; (void)baseFs;
    const char *fullFs = path.fileSystemRepresentation;
    if (!fullFs || !fullFs[0]) return NO;
    return hex_mac_write_file_atomic((const uint8_t *)fullFs, (uint64_t)strlen(fullFs),
                                     (const uint8_t *)data.bytes, (uint64_t)data.length, 128u * 1024u * 1024u, 1) != 0; } static CGColorRef hex_annot_cgcolor(CGFloat r, CGFloat g, CGFloat b, CGFloat a) {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) return NULL;
    CGFloat comps[4] = { r, g, b, a };
    CGColorRef c = CGColorCreate(cs, comps);
    CGColorSpaceRelease(cs);
    return c; } static HexRGBA hex_annot_parse_color(NSString *raw) {
    static const HexNamed names[] = {
        { "red", { 1, .27, .23, 1 } }, { "orange", { 1, .58, 0, 1 } }, { "yellow", { 1, .84, .04, 1 } },
        { "green", { .19, .82, .35, 1 } }, { "blue", { .25, .61, 1, 1 } }, { "cyan", { .35, .78, .98, 1 } },
        { "purple", { .75, .45, 1, 1 } }, { "magenta", { 1, .2, .7, 1 } }, { "pink", { 1, .42, .65, 1 } },
        { "black", { .06, .07, .09, 1 } }, { "white", { .98, .99, 1, 1 } }, { "light", { .98, .99, 1, 1 } },
        { "gray", { .62, .65, .7, 1 } }, { "grey", { .62, .65, .7, 1 } } };
    HexRGBA d = { 1, .27, .23, 1 };
    NSString *s = [hex_annot_trim(raw) lowercaseString];
    for (size_t i = 0; i < sizeof(names) / sizeof(names[0]); i++)
        if ([s isEqualToString:[NSString stringWithUTF8String:names[i].name]]) return names[i].c;
    NSString *h = [s hasPrefix:@"#"] ? [s substringFromIndex:1] : @"";
    unsigned long long v = 0;
    NSScanner *sc = [NSScanner scannerWithString:h];
    sc.charactersToBeSkipped = nil;
    if (!h.length || ![sc scanHexLongLong:&v] || !sc.isAtEnd) return d;
    if (h.length == 3) return (HexRGBA){ ((v >> 8) & 0xF) / 15.0, ((v >> 4) & 0xF) / 15.0, (v & 0xF) / 15.0, 1 };
    if (h.length == 6) return (HexRGBA){ ((v >> 16) & 0xFF) / 255.0, ((v >> 8) & 0xFF) / 255.0, (v & 0xFF) / 255.0, 1 };
    if (h.length == 8) return (HexRGBA){ ((v >> 24) & 0xFF) / 255.0, ((v >> 16) & 0xFF) / 255.0, ((v >> 8) & 0xFF) / 255.0, (v & 0xFF) / 255.0 };
    return d; } static CTFontRef hex_annot_font(CGFloat size, BOOL bold) {
    CTFontRef f = CTFontCreateUIFontForLanguage(bold ? kCTFontUIFontEmphasizedSystem : kCTFontUIFontSystem, size, NULL);
    return f ?: CTFontCreateWithName(bold ? CFSTR("Helvetica-Bold") : CFSTR("Helvetica"), size, NULL); } static CTLineRef hex_annot_make_line(NSString *text, CGFloat size, BOOL bold, CGFloat r, CGFloat g, CGFloat b, CGFloat a) {
    if (!text.length) return NULL;
    CTFontRef font = hex_annot_font(size, bold); CGColorRef color = hex_annot_cgcolor(r, g, b, a);
    if (!font || !color) { if (font) CFRelease(font); if (color) CGColorRelease(color); return NULL; }
    NSDictionary *attrs = @{ (__bridge NSString *)kCTFontAttributeName: (__bridge id)font,
                             (__bridge NSString *)kCTForegroundColorAttributeName: (__bridge id)color };
    CFAttributedStringRef astr = CFAttributedStringCreate(kCFAllocatorDefault, (__bridge CFStringRef)text, (__bridge CFDictionaryRef)attrs);
    CTLineRef line = astr ? CTLineCreateWithAttributedString(astr) : NULL;
    if (astr) CFRelease(astr);
    CGColorRelease(color); CFRelease(font);
    return line; } static void hex_annot_draw_line(CGContextRef ctx, CTLineRef line, CGPoint pt, BOOL centered, BOOL flipY) {
    CGFloat asc = 0, desc = 0, lead = 0;
    double w = CTLineGetTypographicBounds(line, &asc, &desc, &lead); (void)lead;
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, pt.x, pt.y);
    if (flipY) CGContextScaleCTM(ctx, 1.0, -1.0);
    CGContextSetTextMatrix(ctx, CGAffineTransformIdentity);
    CGContextSetTextPosition(ctx, centered ? (CGFloat)(-w * 0.5) : 0.0, centered ? (CGFloat)((desc - asc) * 0.5) : 0.0);
    CTLineDraw(line, ctx);
    CGContextRestoreGState(ctx); } static void hex_annot_add_smooth_path(CGContextRef ctx, const CGPoint *pts, NSUInteger n) {
    CGContextMoveToPoint(ctx, pts[0].x, pts[0].y);
    if (n == 1) { CGContextAddLineToPoint(ctx, pts[0].x + 0.01, pts[0].y); return; }
    if (n == 2) { CGContextAddLineToPoint(ctx, pts[1].x, pts[1].y); return; }
    for (NSUInteger i = 1; i + 1 < n; i++) {
        CGPoint mid = CGPointMake((pts[i].x + pts[i + 1].x) * 0.5, (pts[i].y + pts[i + 1].y) * 0.5);
        CGContextAddQuadCurveToPoint(ctx, pts[i].x, pts[i].y, mid.x, mid.y);
    }
    CGContextAddLineToPoint(ctx, pts[n - 1].x, pts[n - 1].y); } static void hex_annot_draw_stroke(CGContextRef ctx, NSString *line, CGFloat outW, CGFloat outH,
                                  CGFloat cx0, CGFloat cy0, CGFloat cw, CGFloat ch) {
    NSArray<NSString *> *f = [line componentsSeparatedByString:@"\t"];
    if (f.count < 8) return;
    double fw = [f[2] doubleValue], fh = [f[3] doubleValue], width = [f[6] doubleValue];
    if (!isfinite(fw) || fw < 0.0) fw = 0.0;
    if (!isfinite(fh) || fh < 0.0) fh = 0.0;
    if (!isfinite(width) || width <= 0.0) width = 4.0;
    NSString *tool = [hex_annot_trim(f[4]) lowercaseString];
    HexRGBA col = hex_annot_parse_color(f[5]);
    NSString *ptsField = f.count > 8 ? [[f subarrayWithRange:NSMakeRange(7, f.count - 7)] componentsJoinedByString:@"\t"] : f[7];
    NSMutableData *pd = [NSMutableData data];
    double xv = 0.0, yv = 0.0; int phase = 0;
    for (NSString *tok in [ptsField componentsSeparatedByString:@","]) {
        NSString *t = hex_annot_trim(tok);
        if (!t.length) continue;
        if (phase == 0) { xv = [t doubleValue]; phase = 1; continue; }
        if (phase == 1) { yv = [t doubleValue]; phase = 2; continue; }
        phase = 0;
        if (!isfinite(xv) || !isfinite(yv)) continue;
        CGPoint p = CGPointMake((CGFloat)(((xv / 10000.0 - cx0) / cw) * outW), (CGFloat)(((yv / 10000.0 - cy0) / ch) * outH));
        [pd appendBytes:&p length:sizeof(p)];
    }
    NSUInteger n = pd.length / sizeof(CGPoint);
    if (n == 0) return;
    const CGPoint *pts = (const CGPoint *)pd.bytes;
    CGFloat scale = fw > 0.0 ? outW / ((CGFloat)fw * cw) : (fh > 0.0 ? outH / ((CGFloat)fh * ch) : 1.0);
    CGFloat lw = MAX(1.0, (CGFloat)width * scale);
    BOOL highlight = [tool containsString:@"highlight"] || [tool isEqualToString:@"marker"];
    BOOL arrow = [tool isEqualToString:@"arrow"];
    BOOL rectTool = [tool containsString:@"rect"];
    BOOL ellipseTool = [tool containsString:@"ellipse"] || [tool isEqualToString:@"oval"] || [tool isEqualToString:@"circle"];
    CGContextSaveGState(ctx);
    CGFloat alpha = highlight ? MIN(col.a, (CGFloat)HEX_ANNOT_HIGHLIGHT_ALPHA) : col.a;
    CGContextSetRGBStrokeColor(ctx, col.r, col.g, col.b, alpha);
    CGContextSetRGBFillColor(ctx, col.r, col.g, col.b, alpha);
    CGContextSetLineWidth(ctx, lw); CGContextSetLineCap(ctx, kCGLineCapRound); CGContextSetLineJoin(ctx, kCGLineJoinRound);
    if (rectTool || ellipseTool) {
        CGFloat minX = CGFLOAT_MAX, minY = CGFLOAT_MAX, maxX = -CGFLOAT_MAX, maxY = -CGFLOAT_MAX;
        for (NSUInteger i = 0; i < n; i++) {
            minX = fmin(minX, pts[i].x); minY = fmin(minY, pts[i].y);
            maxX = fmax(maxX, pts[i].x); maxY = fmax(maxY, pts[i].y);
        }
        CGRect r = CGRectMake(minX, minY, MAX(0.0, maxX - minX), MAX(0.0, maxY - minY));
        if (r.size.width > 0.5 && r.size.height > 0.5) {
            if (ellipseTool) CGContextStrokeEllipseInRect(ctx, r); else CGContextStrokeRect(ctx, r);
        }
    } else if (n == 1) {
        CGFloat rad = MAX(lw * 0.5, 1.5);
        CGContextFillEllipseInRect(ctx, CGRectMake(pts[0].x - rad, pts[0].y - rad, rad * 2.0, rad * 2.0));
    } else {
        CGContextBeginPath(ctx);
        hex_annot_add_smooth_path(ctx, pts, n);
        CGContextStrokePath(ctx);
        if (arrow && n >= 2) {
            CGPoint tip = pts[n - 1], prev = tip;
            BOOL foundPrev = NO;
            for (NSInteger i = (NSInteger)n - 2; i >= 0; i--) {
                if (hypot(pts[i].x - tip.x, pts[i].y - tip.y) > 0.5) { prev = pts[i]; foundPrev = YES; break; }
            }
            if (foundPrev) {
                CGFloat ang = atan2(tip.y - prev.y, tip.x - prev.x), len = (CGFloat)hex_annot_arrow_head_len((double)lw, (double)scale), spread = (CGFloat)HEX_ANNOT_ARROW_HEAD_ANGLE_RAD;
                CGPoint l = CGPointMake(tip.x - len * cos(ang - spread), tip.y - len * sin(ang - spread));
                CGPoint r = CGPointMake(tip.x - len * cos(ang + spread), tip.y - len * sin(ang + spread));
                CGContextBeginPath(ctx);
                CGContextMoveToPoint(ctx, tip.x, tip.y); CGContextAddLineToPoint(ctx, l.x, l.y);
                CGContextMoveToPoint(ctx, tip.x, tip.y); CGContextAddLineToPoint(ctx, r.x, r.y);
                CGContextStrokePath(ctx);
            }
        }
    }
    CGContextRestoreGState(ctx); } static CGFloat hex_annot_clamp_badge(CGFloat v, CGFloat lim, CGFloat r) {
    return lim <= 2.0 * r + 4.0 ? lim * 0.5 : fmin(fmax(v, r + 2.0), lim - r - 2.0); } static void hex_annot_draw_badge(CGContextRef ctx, NSString *label, CGFloat cx, CGFloat cy, CGFloat r, BOOL flipY) {
    CGRect er = CGRectMake(cx - r, cy - r, r * 2.0, r * 2.0);
    CGContextSaveGState(ctx);
    CGContextSetRGBFillColor(ctx, 0.055, 0.063, 0.078, 0.93); CGContextFillEllipseInRect(ctx, er);
    CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, 0.96); CGContextSetLineWidth(ctx, MAX(1.5, r * 0.14));
    CGContextStrokeEllipseInRect(ctx, er);
    CGContextRestoreGState(ctx);
    CTLineRef line = hex_annot_make_line(label, r * (label.length > 1 ? 0.92 : 1.18), YES, 1, 1, 1, 1);
    if (line) { hex_annot_draw_line(ctx, line, CGPointMake(cx, cy), YES, flipY); CFRelease(line); }
}
typedef struct { CGFloat x, y, r; } HexPlacedBadge;
static BOOL hex_annot_badge_fits(CGPoint p, CGFloat r, CGFloat outW, CGFloat outH) {
    const CGFloat pad = 2.0;
    return p.x >= r + pad && p.x <= outW - r - pad && p.y >= r + pad && p.y <= outH - r - pad;
}
static BOOL hex_annot_badge_clear(CGPoint p, CGFloat r, const HexPlacedBadge *placed, NSUInteger count) {
    for (NSUInteger i = 0; i < count; i++) {
        if (hypot(p.x - placed[i].x, p.y - placed[i].y) < r + placed[i].r + 4.0) return NO;
    }
    return YES;
}
static CGPoint hex_annot_place_badge(CGRect box, CGFloat r, CGFloat outW, CGFloat outH,
                                     const HexPlacedBadge *placed, NSUInteger count) {
    const CGFloat gap = 2.0;
    CGFloat x0 = CGRectGetMinX(box), y0 = CGRectGetMinY(box);
    CGFloat x1 = CGRectGetMaxX(box), y1 = CGRectGetMaxY(box);
    CGFloat cxClamp = hex_annot_clamp_badge(x0 + r, outW, r);
    CGFloat cyClamp = hex_annot_clamp_badge(y0 + r, outH, r);
    // Prefer outside top-left of box_norm; flip corners (then edges) when clipped or occupied.
    CGPoint cands[8] = {
        { x0 - r - gap, y0 - r - gap },
        { x1 + r + gap, y0 - r - gap },
        { x0 - r - gap, y1 + r + gap },
        { x1 + r + gap, y1 + r + gap },
        { cxClamp,      y0 - r - gap },
        { cxClamp,      y1 + r + gap },
        { x0 - r - gap, cyClamp      },
        { x1 + r + gap, cyClamp      },
    };
    BOOL haveFit = NO;
    CGPoint firstFit = CGPointZero;
    for (size_t i = 0; i < 8; i++) {
        if (!hex_annot_badge_fits(cands[i], r, outW, outH)) continue;
        if (!haveFit) { firstFit = cands[i]; haveFit = YES; }
        if (hex_annot_badge_clear(cands[i], r, placed, count)) return cands[i];
    }
    CGPoint pt = haveFit ? firstFit : CGPointMake(
        hex_annot_clamp_badge(cands[0].x, outW, r),
        hex_annot_clamp_badge(cands[0].y, outH, r));
    CGFloat minX = r + 2.0, maxX = outW - r - 2.0;
    CGFloat minY = r + 2.0, maxY = outH - r - 2.0;
    if (maxX <= minX && maxY <= minY) return pt;
    CGFloat step = r * 2.0 + 4.0;
    NSUInteger tries = MIN((NSUInteger)64, count * 4 + 8);
    for (NSUInteger t = 0; t < tries; t++) {
        if (hex_annot_badge_clear(pt, r, placed, count)) break;
        pt.x += step;
        if (maxX > minX && pt.x > maxX) {
            pt.x = minX;
            if (maxY > minY) {
                pt.y += step;
                if (pt.y > maxY) pt.y = minY;
            }
        }
        pt.x = hex_annot_clamp_badge(pt.x, outW, r);
        pt.y = hex_annot_clamp_badge(pt.y, outH, r);
    }
    return pt;
}
static void hex_annot_draw_badges(CGContextRef ctx, NSString *tsv, CGFloat outW, CGFloat outH,
                                  CGFloat cx0, CGFloat cy0, CGFloat cw, CGFloat ch) {
    CGFloat baseR = MAX(11.0, MIN(outW, outH) * 0.023);
    NSMutableData *placedBuf = [NSMutableData data];
    for (NSString *raw in [tsv componentsSeparatedByString:@"\n"]) {
        NSString *line = hex_annot_drop_cr(raw);
        if (!line.length) continue;
        NSArray<NSString *> *f = [line componentsSeparatedByString:@"\t"];
        if (f.count < 3) continue;
        NSString *label = hex_annot_truncate(hex_annot_trim(f[0]), 12);
        if (!label.length) continue;
        double bx0 = [f[1] doubleValue], by0 = [f[2] doubleValue];
        double bx1 = f.count >= 5 ? [f[3] doubleValue] : bx0;
        double by1 = f.count >= 5 ? [f[4] doubleValue] : by0;
        if (!isfinite(bx0) || !isfinite(by0) || !isfinite(bx1) || !isfinite(by1)) continue;
        if (bx1 < bx0) { double tmp = bx0; bx0 = bx1; bx1 = tmp; }
        if (by1 < by0) { double tmp = by0; by0 = by1; by1 = tmp; }
        if (bx1 < cx0 || bx0 > cx0 + cw || by1 < cy0 || by0 > cy0 + ch) continue;
        CGFloat px0 = (CGFloat)(((bx0 - cx0) / cw) * outW), py0 = (CGFloat)(((by0 - cy0) / ch) * outH);
        CGFloat px1 = (CGFloat)(((bx1 - cx0) / cw) * outW), py1 = (CGFloat)(((by1 - cy0) / ch) * outH);
        CGFloat r = baseR * (label.length > 1 ? MIN(1.6, 1.0 + 0.22 * (label.length - 1)) : 1.0);
        const HexPlacedBadge *placed = (const HexPlacedBadge *)placedBuf.bytes;
        NSUInteger nPlaced = placedBuf.length / sizeof(HexPlacedBadge);
        CGPoint pt = hex_annot_place_badge(CGRectMake(px0, py0, px1 - px0, py1 - py0), r, outW, outH, placed, nPlaced);
        HexPlacedBadge rec = { pt.x, pt.y, r };
        [placedBuf appendBytes:&rec length:sizeof(rec)];
        hex_annot_draw_badge(ctx, label, pt.x, pt.y, r, YES);
    }
}
uint64_t hex_mac_annot_extract_frame(const uint8_t *video_path, uint64_t vp_len, uint64_t seek_ms,
                                     uint64_t max_width, const uint8_t *out_png, uint64_t op_len) {
    @autoreleasepool {
        NSString *videoStr = hex_annot_path_string(video_path, vp_len);
        NSString *outStr = hex_annot_path_string(out_png, op_len);
        if (!videoStr || !outStr || seek_ms > (uint64_t)INT64_MAX) return 0;
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:videoStr]
                                                options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
        if (!asset) return 0;
        AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
        gen.appliesPreferredTrackTransform = YES;
        gen.requestedTimeToleranceBefore = CMTimeMake(50, 1000);
        gen.requestedTimeToleranceAfter = CMTimeMake(50, 1000);
        if (max_width > 0) gen.maximumSize = CGSizeMake((CGFloat)max_width, (CGFloat)max_width);
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        NSObject *lock = [NSObject new];
        __block CGImageRef captured = NULL;
        __block BOOL abandoned = NO;
        [gen generateCGImageAsynchronouslyForTime:CMTimeMake((int64_t)seek_ms, 1000)
            completionHandler:^(CGImageRef _Nullable image, CMTime actualTime, NSError * _Nullable error) {
            (void)actualTime; (void)error;
            CGImageRef retained = image ? CGImageRetain(image) : NULL;
            @synchronized(lock) { if (abandoned) { if (retained) CGImageRelease(retained); } else { captured = retained; } }
            dispatch_semaphore_signal(sem);
        }];
        long waited = dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(20 * NSEC_PER_SEC)));
        CGImageRef frame = NULL;
        @synchronized(lock) { if (waited != 0) abandoned = YES; frame = captured; captured = NULL; }
        if (waited != 0) [gen cancelAllCGImageGeneration];
        if (!frame) return 0;
        BOOL ok = hex_annot_write_png(frame, outStr);
        CGImageRelease(frame);
        return ok ? 1 : 0;
    }
}
// Crops `src` at native resolution first (top-left origin), scales down to `max_edge` when > 0,
// then composites strokes and non-occluding badges in the exact cropped coordinate frame.
static CGImageRef hex_annot_render_cgimage(CGImageRef src, uint64_t max_edge, BOOL opaque,
                                           double crop_x0, double crop_y0, double crop_x1, double crop_y1,
                                           NSString *strokes, NSString *badges) {
    if (!src) return NULL;
    size_t w0 = CGImageGetWidth(src), h0 = CGImageGetHeight(src);
    if (!w0 || !h0) return NULL;
    double cx0 = crop_x0, cy0 = crop_y0, cx1 = crop_x1, cy1 = crop_y1;
    if (!(isfinite(cx0) && isfinite(cy0) && isfinite(cx1) && isfinite(cy1)) || !(cx1 > cx0 && cy1 > cy0)) {
        cx0 = 0.0; cy0 = 0.0; cx1 = 1.0; cy1 = 1.0;
    }
    cx0 = fmin(fmax(cx0, 0.0), 1.0); cy0 = fmin(fmax(cy0, 0.0), 1.0);
    cx1 = fmin(fmax(cx1, 0.0), 1.0); cy1 = fmin(fmax(cy1, 0.0), 1.0);
    if (cx1 - cx0 < 0.5 / (double)w0 || cy1 - cy0 < 0.5 / (double)h0) {
        cx0 = 0.0; cy0 = 0.0; cx1 = 1.0; cy1 = 1.0;
    }
    size_t rx0 = (size_t)floor(cx0 * (double)w0), ry0 = (size_t)floor(cy0 * (double)h0);
    size_t rx1 = (size_t)ceil(cx1 * (double)w0), ry1 = (size_t)ceil(cy1 * (double)h0);
    if (rx0 >= w0) rx0 = w0 - 1;
    if (ry0 >= h0) ry0 = h0 - 1;
    if (rx1 > w0) rx1 = w0;
    if (ry1 > h0) ry1 = h0;
    size_t rw = rx1 > rx0 ? rx1 - rx0 : 1, rh = ry1 > ry0 ? ry1 - ry0 : 1;
    CGImageRef cropped = (rx0 == 0 && ry0 == 0 && rw == w0 && rh == h0)
        ? CGImageRetain(src)
        : CGImageCreateWithImageInRect(src, CGRectMake((CGFloat)rx0, (CGFloat)ry0, (CGFloat)rw, (CGFloat)rh));
    if (!cropped) return NULL;
    size_t outW = rw, outH = rh;
    if (max_edge > 0 && (rw > max_edge || rh > max_edge)) {
        double s = fmin((double)max_edge / (double)rw, (double)max_edge / (double)rh);
        outW = MAX((size_t)1, (size_t)llround((double)rw * s));
        outH = MAX((size_t)1, (size_t)llround((double)rh * s));
    }
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) { CGImageRelease(cropped); return NULL; }
    uint32_t alphaInfo = opaque ? kCGImageAlphaNoneSkipLast : kCGImageAlphaPremultipliedLast;
    CGContextRef ctx = CGBitmapContextCreate(NULL, outW, outH, 8, 0, cs, alphaInfo | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!ctx) { CGImageRelease(cropped); return NULL; }
    CGContextSetInterpolationQuality(ctx, (outW == rw && outH == rh) ? kCGInterpolationNone : kCGInterpolationHigh);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)outW, (CGFloat)outH), cropped);
    CGImageRelease(cropped);
    CGFloat ecx0 = (CGFloat)rx0 / (CGFloat)w0, ecy0 = (CGFloat)ry0 / (CGFloat)h0;
    CGFloat ecw = (CGFloat)rw / (CGFloat)w0, ech = (CGFloat)rh / (CGFloat)h0;
    if (strokes.length || badges.length) {
        CGContextSaveGState(ctx);
        CGContextTranslateCTM(ctx, 0, (CGFloat)outH);
        CGContextScaleCTM(ctx, 1.0, -1.0);
        for (NSString *raw in [strokes componentsSeparatedByString:@"\n"]) {
            NSString *line = hex_annot_drop_cr(raw);
            if (line.length) hex_annot_draw_stroke(ctx, line, (CGFloat)outW, (CGFloat)outH, ecx0, ecy0, ecw, ech);
        }
        if (badges.length) hex_annot_draw_badges(ctx, badges, (CGFloat)outW, (CGFloat)outH, ecx0, ecy0, ecw, ech);
        CGContextRestoreGState(ctx);
    }
    CGImageRef outImg = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return outImg;
}
static CGImageRef hex_annot_make_thumb(CGImageRef img, uint64_t maxW, uint64_t maxH) {
    if (!img || !maxW || !maxH) return NULL;
    size_t iw = CGImageGetWidth(img), ih = CGImageGetHeight(img);
    if (!iw || !ih) return NULL;
    if (iw <= maxW && ih <= maxH) return CGImageRetain(img);
    double s = fmin((double)maxW / (double)iw, (double)maxH / (double)ih);
    size_t tw = MAX((size_t)1, (size_t)llround((double)iw * s));
    size_t th = MAX((size_t)1, (size_t)llround((double)ih * s));
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) return NULL;
    CGContextRef ctx = CGBitmapContextCreate(NULL, tw, th, 8, 0, cs, kCGImageAlphaNoneSkipLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!ctx) return NULL;
    CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)tw, (CGFloat)th), img);
    CGImageRef out = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return out;
}
uint64_t hex_mac_annot_render_frame(const uint8_t *clean_png, uint64_t cp_len,
                                    const uint8_t *out_png, uint64_t op_len,
                                    double crop_x0, double crop_y0, double crop_x1, double crop_y1,
                                    const uint8_t *strokes_tsv, uint64_t st_len,
                                    const uint8_t *badges_tsv, uint64_t bg_len) {
    @autoreleasepool {
        if ((st_len > 0 && !strokes_tsv) || (bg_len > 0 && !badges_tsv) || st_len > (1u << 22) || bg_len > (1u << 20)) return 0;
        NSString *inStr = hex_annot_path_string(clean_png, cp_len);
        NSString *outStr = hex_annot_path_string(out_png, op_len);
        if (!inStr || !outStr) return 0;
        CGImageRef src = hex_annot_load_png(inStr);
        if (!src) return 0;
        NSString *strokes = hex_annot_nsstring(strokes_tsv, st_len, 1u << 22);
        NSString *badges = hex_annot_nsstring(badges_tsv, bg_len, 1u << 20);
        CGImageRef outImg = hex_annot_render_cgimage(src, 0, NO, crop_x0, crop_y0, crop_x1, crop_y1, strokes, badges);
        CGImageRelease(src);
        if (!outImg) return 0;
        BOOL ok = hex_annot_write_png(outImg, outStr);
        CGImageRelease(outImg);
        return ok ? 1 : 0;
    }
}
static CGContextRef hex_annot_begin_sheet(size_t sw, size_t sh, NSString *titleStr) {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) return NULL;
    CGContextRef ctx = CGBitmapContextCreate(NULL, sw, sh, 8, 0, cs, kCGImageAlphaNoneSkipLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!ctx) return NULL;
    CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
    CGContextSetRGBFillColor(ctx, 0x12 / 255.0, 0x13 / 255.0, 0x16 / 255.0, 1.0);
    CGContextFillRect(ctx, CGRectMake(0, 0, (CGFloat)sw, (CGFloat)sh));
    if (titleStr.length && sh >= 36) {
        CTLineRef tl = hex_annot_make_line(titleStr, 19.0, YES, 0.76, 0.79, 0.84, 0.94);
        if (tl) { hex_annot_draw_line(ctx, tl, CGPointMake(24.0, (CGFloat)sh - 32.0), NO, NO); CFRelease(tl); }
    }
    return ctx;
}
static void hex_annot_draw_sheet_cell(CGContextRef ctx, NSString *idx, CGRect cellRect, CGImageRef img) {
    CGRect fitRect = cellRect;
    if (img) {
        CGFloat iw = (CGFloat)CGImageGetWidth(img), ih = (CGFloat)CGImageGetHeight(img);
        if (iw > 0.0 && ih > 0.0) {
            CGFloat s = MIN(cellRect.size.width / iw, cellRect.size.height / ih);
            CGFloat fw = iw * s, fh = ih * s;
            CGRect cand = CGRectMake(cellRect.origin.x + (cellRect.size.width - fw) * 0.5,
                                     cellRect.origin.y + (cellRect.size.height - fh) * 0.5, fw, fh);
            if (isfinite(cand.origin.x) && isfinite(cand.origin.y) && isfinite(cand.size.width) && isfinite(cand.size.height)) fitRect = cand;
        }
    }
    CGFloat radius = MIN(10.0, MIN(fitRect.size.width, fitRect.size.height) * 0.06);
    CGPathRef rounded = CGPathCreateWithRoundedRect(fitRect, radius, radius, NULL);
    CGContextSaveGState(ctx);
    if (rounded) { CGContextAddPath(ctx, rounded); CGContextClip(ctx); }
    if (img) CGContextDrawImage(ctx, fitRect, img);
    else { CGContextSetRGBFillColor(ctx, 0.11, 0.12, 0.14, 1.0); CGContextFillRect(ctx, fitRect); }
    CGContextRestoreGState(ctx);
    if (rounded) {
        CGContextSaveGState(ctx); CGContextAddPath(ctx, rounded);
        CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, 0.13); CGContextSetLineWidth(ctx, 1.0);
        CGContextStrokePath(ctx); CGContextRestoreGState(ctx);
        CGPathRelease(rounded);
    }
    CTLineRef pline = hex_annot_make_line(idx, 12.5, YES, 1, 1, 1, 0.96);
    CGFloat asc = 0, desc = 0, lead = 0;
    double tw = pline ? CTLineGetTypographicBounds(pline, &asc, &desc, &lead) : 0.0; (void)lead;
    CGFloat ph = 22.0, padH = 8.0, inset = 8.0;
    CGFloat pw = MAX(ph, (CGFloat)tw + padH * 2.0);
    CGRect pill = CGRectMake(fitRect.origin.x + inset, fitRect.origin.y + fitRect.size.height - inset - ph, pw, ph);
    CGPathRef pillPath = CGPathCreateWithRoundedRect(pill, ph * 0.5, ph * 0.5, NULL);
    if (pillPath) {
        CGContextSaveGState(ctx); CGContextAddPath(ctx, pillPath);
        CGContextSetRGBFillColor(ctx, 0.055, 0.063, 0.078, 0.86); CGContextFillPath(ctx);
        CGContextAddPath(ctx, pillPath);
        CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, 0.22); CGContextSetLineWidth(ctx, 1.0);
        CGContextStrokePath(ctx); CGContextRestoreGState(ctx);
        CGPathRelease(pillPath);
    }
    if (pline) {
        hex_annot_draw_line(ctx, pline, CGPointMake(CGRectGetMidX(pill), CGRectGetMidY(pill)), YES, NO);
        CFRelease(pline);
    }
}
uint64_t hex_mac_annot_render_contact_sheet(uint64_t width, uint64_t height,
                                            const uint8_t *cells_tsv, uint64_t ct_len,
                                            const uint8_t *title, uint64_t title_len,
                                            const uint8_t *out_png, uint64_t op_len) {
    @autoreleasepool {
        if (!width || !height || width > 4096 || height > 4096 || !out_png || !op_len) return 0;
        if ((ct_len > 0 && !cells_tsv) || ct_len > (1u << 23) || (ct_len > 0 && memchr(cells_tsv, 0, (size_t)ct_len))) return 0;
        NSString *tsv = ct_len == 0 ? @"" : [[NSString alloc] initWithBytes:cells_tsv length:(NSUInteger)ct_len encoding:NSUTF8StringEncoding];
        NSString *outStr = hex_annot_path_string(out_png, op_len);
        if (!tsv || !outStr) return 0;
        size_t sw = (size_t)width, sh = (size_t)height;
        CGContextRef ctx = hex_annot_begin_sheet(sw, sh, hex_annot_nsstring(title, title_len, 240));
        if (!ctx) return 0;
        NSUInteger lineNo = 0;
        for (NSString *raw in [tsv componentsSeparatedByString:@"\n"]) {
            NSString *line = hex_annot_drop_cr(raw);
            if (!line.length) continue;
            NSArray<NSString *> *f = [line componentsSeparatedByString:@"\t"];
            if (f.count < 6) continue;
            double x = [f[1] doubleValue], y = [f[2] doubleValue], w = [f[3] doubleValue], h = [f[4] doubleValue];
            if (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h) || !(w > 0.0 && h > 0.0)) continue;
            NSString *path = f.count > 6 ? [[f subarrayWithRange:NSMakeRange(5, f.count - 5)] componentsJoinedByString:@"\t"] : f[5];
            if (!path.length || [path lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > 4096) continue;
            lineNo++;
            NSString *idx = hex_annot_truncate(hex_annot_trim(f[0]), 8);
            if (!idx.length) idx = [NSString stringWithFormat:@"%lu", (unsigned long)lineNo];
            CGRect cellRect = CGRectMake((CGFloat)x, (CGFloat)sh - (CGFloat)y - (CGFloat)h, (CGFloat)w, (CGFloat)h);
            if (!isfinite(cellRect.origin.x) || !isfinite(cellRect.origin.y)) continue;
            CGImageRef img = hex_annot_load_png(path);
            hex_annot_draw_sheet_cell(ctx, idx, cellRect, img);
            if (img) CGImageRelease(img);
        }
        CGImageRef outImg = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!outImg) return 0;
        BOOL ok = hex_annot_write_png(outImg, outStr);
        CGImageRelease(outImg);
        return ok ? 1 : 0;
    }
}

#import "annot_media_batch.h"
