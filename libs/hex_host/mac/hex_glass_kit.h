// One glass, one set of symbols, type, controls and motion for every floating surface: the Annotate island,
// the capture toolbar, the screenshot editor, thumbnails, pins, the recording HUD and the Paste Picker.
//   - On macOS 26 and later the material is the system's own `NSGlassEffectView`, with content in its
//     `contentView`. Nothing is painted over it: its rim, highlights and shadow are the system's.
//   - Before that it is a dark blur with one hairline and a soft shadow that never darkens the blur itself.
// Functions and plain structs only. A class here would be defined once per file that imports it.
#ifndef HEX_GLASS_KIT_H
#define HEX_GLASS_KIT_H

#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>
#import <QuartzCore/QuartzCore.h>
#include <stdlib.h>
#include "hex_glass_tokens.h"
#import "hex_overlay_sharing.h"

// ---- Window level ----
// Above status panels (25), pop-up menus (101), tooltips (200), dragging (500), and screen-saver-level
// overlays (1000), while staying below assistive tech (1500) and cursor/shielding.
// Shared offsets keep canvas (8) < recording HUD (10) < keys (11) < capsule (12) < picker (20).
static inline NSWindowLevel hg_capture_overlay_level(NSInteger offset) {
    return NSScreenSaverWindowLevel + offset;
}

// ---- Colour ----
static inline NSColor *hg_rgba(uint32_t hex, CGFloat a) {
    return [NSColor colorWithSRGBRed:((hex >> 16) & 255u) / 255.0 green:((hex >> 8) & 255u) / 255.0
                                blue:(hex & 255u) / 255.0 alpha:a];
}
static inline NSColor *hg_white(CGFloat a) { return hg_rgba(0xFFFFFF, a); }
static inline NSColor *hg_black(CGFloat a) { return hg_rgba(0x000000, a); }
static inline NSColor *hg_ink(BOOL dark, CGFloat a) { return dark ? hg_white(a) : hg_black(a * 0.92); }
static inline NSColor *hg_mix(uint32_t h0, CGFloat a0, uint32_t h1, CGFloat a1, CGFloat t) {
    CGFloat c[3];
    for (int i = 0; i < 3; i++) {
        int sh = 16 - 8 * i;
        c[i] = (((h0 >> sh) & 255u) * (1.0 - t) + ((h1 >> sh) & 255u) * t) / 255.0;
    }
    return [NSColor colorWithSRGBRed:c[0] green:c[1] blue:c[2] alpha:a0 + (a1 - a0) * t];
}

// ---- Pixels: everything here draws the right way up whichever way y runs in `ctx` ----
// A live layer-backed NSView or NSButton receives an identity CTM (det = +1) even when flipped and on Retina:
// AppKit records the flip on NSGraphicsContext.isFlipped and the scale in the user-to-device transform.
// Raw offscreen CGBitmapContexts have no matching NSGraphicsContext and carry the flip in their CTM.
static inline bool hg_y_down(CGContextRef ctx) {
    NSGraphicsContext *gc = NSGraphicsContext.currentContext;
    if (gc && gc.CGContext == ctx) return gc.isFlipped;
    CGAffineTransform t = CGContextGetCTM(ctx);
    return t.a * t.d - t.b * t.c < 0.0;
}
// Set by a painter whose bitmap is not at the scale of the screen it is for, such as one about to be blurred:
// what is on it must sit where it will once it is sharp.
static CGFloat hg_screen_dpp = 0.0;
static inline CGFloat hg_dpp(CGContextRef ctx) { // whole, so a control that shrinks under a click keeps its pixels
    if (hg_screen_dpp > 0.0) return hg_screen_dpp;
    CGAffineTransform t = CGContextGetUserSpaceToDeviceSpaceTransform(ctx);
    return fmax(1.0, round(sqrt(fabs(t.a * t.d - t.b * t.c))));
}
static inline CGFloat hg_snap(CGFloat v, CGFloat dpp) { return round(v * dpp) / dpp; }

// ---- Shapes ----
// Apple's continuous corner. Smoothing eases toward a circular arc as the sides get too short for it, so a
// pill's ends come out perfectly round.
static inline CGPathRef hg_squircle(CGRect r, CGFloat rad) CF_RETURNS_RETAINED;
static inline CGPathRef hg_squircle(CGRect r, CGFloat rad) {
    CGMutablePathRef path = CGPathCreateMutable();
    CGFloat half = MIN(CGRectGetWidth(r), CGRectGetHeight(r)) * 0.5;
    rad = MIN(rad, half);
    if (rad <= 0.0) { CGPathAddRect(path, NULL, r); return path; }
    CGFloat s = MAX(0.0, MIN(0.6, half / rad - 1.0));
    CGFloat p = (1.0 + s) * rad;
    CGFloat inset = M_PI_4 * s;
    CGFloat arc = 2.0 * rad * sin(M_PI_4 - inset) * M_SQRT1_2;
    CGFloat c = rad * tan(inset * 0.5) * cos(inset);
    CGFloat d = c * tan(inset);
    CGFloat b = (p - arc - c - d) / 3.0, a = b * 2.0;
    const CGPoint corner[4] = {
        {CGRectGetMaxX(r), CGRectGetMinY(r)}, {CGRectGetMaxX(r), CGRectGetMaxY(r)},
        {CGRectGetMinX(r), CGRectGetMaxY(r)}, {CGRectGetMinX(r), CGRectGetMinY(r)},
    };
    for (int i = 0; i < 4; i++) {
        CGAffineTransform m = CGAffineTransformRotate(CGAffineTransformMakeTranslation(corner[i].x, corner[i].y), i * M_PI_2);
        if (i == 0) CGPathMoveToPoint(path, &m, -p, 0); else CGPathAddLineToPoint(path, &m, -p, 0);
        CGPathAddCurveToPoint(path, &m, -p + a, 0, -p + a + b, 0, -p + a + b + c, d);
        CGPathAddArc(path, &m, -rad, rad, rad, -M_PI_2 + inset, -inset, false);
        CGPathAddCurveToPoint(path, &m, 0, p - a - b, 0, p - a, 0, p);
    }
    CGPathCloseSubpath(path);
    return path;
}
static inline void hg_add(CGContextRef ctx, CGRect r, CGFloat rad) {
    if (r.size.width <= 0.0 || r.size.height <= 0.0) return;
    CGPathRef p = hg_squircle(r, rad);
    CGContextAddPath(ctx, p);
    CGPathRelease(p);
}
static inline void hg_fill(CGContextRef ctx, CGRect r, CGFloat rad, NSColor *c) {
    CGContextBeginPath(ctx);
    hg_add(ctx, r, rad);
    CGContextSetFillColorWithColor(ctx, c.CGColor);
    CGContextFillPath(ctx);
}
static inline void hg_clip(CGContextRef ctx, CGRect r, CGFloat rad) {
    CGContextBeginPath(ctx);
    hg_add(ctx, r, rad);
    CGContextClip(ctx);
}
// A line of `lw` wholly inside `r`.
static inline void hg_stroke(CGContextRef ctx, CGRect r, CGFloat rad, CGFloat lw, NSColor *c) {
    CGContextBeginPath(ctx);
    hg_add(ctx, CGRectInset(r, lw * 0.5, lw * 0.5), hg_inner_r(rad, lw * 0.5));
    CGContextSetLineWidth(ctx, lw);
    CGContextSetStrokeColorWithColor(ctx, c.CGColor);
    CGContextStrokePath(ctx);
}
// Between two groups of controls.
static inline void hg_seam(CGContextRef ctx, CGFloat x, CGFloat midY, CGFloat tall, NSColor *c) {
    CGFloat dpp = hg_dpp(ctx);
    CGContextSetFillColorWithColor(ctx, c.CGColor);
    CGContextFillRect(ctx, CGRectMake(hg_snap(x, dpp), hg_snap(midY - tall * 0.5, dpp), fmax(0.5, 1.0 / dpp), tall));
}
static inline CGGradientRef hg_gradient(NSArray<NSColor *> *colors) CF_RETURNS_RETAINED;
static inline CGGradientRef hg_gradient(NSArray<NSColor *> *colors) {
    NSMutableArray *cg = [NSMutableArray arrayWithCapacity:colors.count];
    for (NSColor *c in colors) [cg addObject:(__bridge id)c.CGColor];
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGGradientRef g = CGGradientCreateWithColors(cs, (__bridge CFArrayRef)cg, NULL);
    CGColorSpaceRelease(cs);
    return g;
}
static inline void hg_vfade(CGContextRef ctx, NSColor *top, NSColor *bottom, CGFloat y0, CGFloat y1) {
    CGGradientRef g = hg_gradient(@[ top, bottom ]);
    CGContextDrawLinearGradient(ctx, g, CGPointMake(0.0, y0), CGPointMake(0.0, y1), 0);
    CGGradientRelease(g);
}
static inline void hg_glow(CGContextRef ctx, CGFloat cx, CGFloat cy, CGFloat rad, uint32_t hex, CGFloat a) {
    CGGradientRef g = hg_gradient(@[ hg_rgba(hex, a), hg_rgba(hex, a * 0.52), hg_rgba(hex, a * 0.19), hg_rgba(hex, a * 0.045), hg_rgba(hex, 0.0) ]);
    CGContextDrawRadialGradient(ctx, g, CGPointMake(cx, cy), 0.0, CGPointMake(cx, cy), rad, 0);
    CGGradientRelease(g);
}

// ---- Type: SF Pro in a few fixed roles. Digits that change hold their width ----
enum { HG_F_BODY = 0, HG_F_LEAD, HG_F_CLOCK, HG_F_SMALL, HG_F_HEAD, HG_F_BADGE, HG_F_STRONG, HG_F_COUNT };
static inline NSFont *hg_font(int f) {
    static NSFont *fonts[HG_F_COUNT];
    if (!fonts[0]) {
        fonts[HG_F_BODY] = [NSFont systemFontOfSize:13.0 weight:NSFontWeightMedium];
        fonts[HG_F_LEAD] = [NSFont systemFontOfSize:13.0 weight:NSFontWeightRegular];
        fonts[HG_F_CLOCK] = [NSFont monospacedDigitSystemFontOfSize:13.0 weight:NSFontWeightMedium];
        fonts[HG_F_SMALL] = [NSFont systemFontOfSize:11.5 weight:NSFontWeightRegular];
        fonts[HG_F_HEAD] = [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold];
        fonts[HG_F_BADGE] = [NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightMedium];
        fonts[HG_F_STRONG] = [NSFont systemFontOfSize:13.0 weight:NSFontWeightSemibold];
    }
    return fonts[f];
}
// A cached line that takes its colour from the context, so fades never lay text out again.
static inline id hg_line(NSString *s, int f) {
    static NSMutableDictionary<NSString *, id> *lines[HG_F_COUNT];
    if (!lines[f]) lines[f] = [NSMutableDictionary dictionary];
    id line = lines[f][s];
    if (line) return line;
    NSDictionary *at = @{ NSFontAttributeName: hg_font(f), (__bridge NSString *)kCTForegroundColorFromContextAttributeName: @YES };
    NSAttributedString *as = [[NSAttributedString alloc] initWithString:s attributes:at];
    line = CFBridgingRelease(CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)as));
    if (lines[f].count > 240) [lines[f] removeAllObjects];
    if (line) lines[f][s] = line;
    return line;
}
static inline CGFloat hg_line_w(id line) {
    return line ? (CGFloat)CTLineGetTypographicBounds((__bridge CTLineRef)line, NULL, NULL, NULL) : 0.0;
}
static inline CGFloat hg_text_w(NSString *s, int f) { return s.length ? ceil(hg_line_w(hg_line(s, f))) : 0.0; }
// Centres the capitals on `midY`: a line box is taller above them than below, so centring the box
// sits every label low beside a symbol.
static inline void hg_draw_line(CGContextRef ctx, id line, int f, CGFloat x, CGFloat midY, NSColor *c) {
    CGFloat down = hg_y_down(ctx) ? 1.0 : -1.0;
    CGContextSetFillColorWithColor(ctx, c.CGColor);
    CGContextSetTextMatrix(ctx, CGAffineTransformMakeScale(1.0, -down));
    CGContextSetTextPosition(ctx, x, midY + down * hg_snap(hg_font(f).capHeight * 0.5, hg_dpp(ctx)));
    CTLineDraw((__bridge CTLineRef)line, ctx);
}
// `align` is -1 left, 0 centre, 1 right inside `maxW`. Offsets are snapped, not positions, so text is sharp at
// rest and never jitters inside a control that moves.
static inline void hg_text(CGContextRef ctx, NSString *s, int f, CGFloat x, CGFloat midY, CGFloat maxW, int align, NSColor *c) {
    if (s.length == 0 || maxW < 4.0) return;
    id line = hg_line(s, f);
    CGFloat w = hg_line_w(line);
    if (w > maxW + 0.5) {
        id dots = hg_line(@"\u2026", f);
        id cut = CFBridgingRelease(CTLineCreateTruncatedLine((__bridge CTLineRef)line, maxW, kCTLineTruncationEnd, (__bridge CTLineRef)dots));
        if (cut) { line = cut; w = hg_line_w(cut); }
    }
    if (align >= 0) x += hg_snap((maxW - w) * (align > 0 ? 1.0 : 0.5), hg_dpp(ctx));
    hg_draw_line(ctx, line, f, x, midY, c);
}
// A line with nowhere to end: it fades out over its last letters instead of stopping at three dots.
static inline void hg_text_tail(CGContextRef ctx, NSString *s, int f, CGFloat x, CGFloat midY, CGFloat maxW, NSColor *c) {
    if (s.length == 0 || maxW < 4.0) return;
    id line = hg_line(s, f);
    if (hg_line_w(line) <= maxW + 0.5) {
        hg_draw_line(ctx, line, f, x, midY, c);
        return;
    }
    CGRect box = CGRectMake(x - 1.0, midY - 11.0, maxW + 1.0, 22.0);
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx, box);
    CGContextBeginTransparencyLayerWithRect(ctx, box, NULL);
    hg_draw_line(ctx, line, f, x, midY, c);
    CGContextSetBlendMode(ctx, kCGBlendModeDestinationIn);
    CGGradientRef g = hg_gradient(@[ hg_black(1.0), hg_black(0.0) ]);
    CGContextDrawLinearGradient(ctx, g, CGPointMake(x + fmax(0.0, maxW - 30.0), 0.0), CGPointMake(x + maxW, 0.0), kCGGradientDrawsBeforeStartLocation);
    CGGradientRelease(g);
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);
}

// ---- Symbols: SF Symbols as masks at the screen's own scale, tinted as they are drawn ----
// `names` may list older names after a bar, for a system without the first. A name no system knows is a dot.
typedef struct { CGFloat w, h; CGRect ink; } HgMask;
static inline CGImageRef hg_symbol(NSString *names, CGFloat pt, NSFontWeight weight, CGFloat dpp, HgMask *out) {
    static NSMutableDictionary<NSString *, NSArray *> *cache;
    if (!cache) cache = [NSMutableDictionary dictionary];
    NSString *key = [NSString stringWithFormat:@"%@/%.2f/%.2f/%.0f", names, pt, weight, dpp];
    NSArray *hit = cache[key];
    if (!hit) {
        NSImage *img = nil;
        for (NSString *n in [names componentsSeparatedByString:@"|"]) {
            if ((img = [NSImage imageWithSystemSymbolName:n accessibilityDescription:nil])) break;
        }
        img = [img imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:pt weight:weight]] ?: img;
        NSSize s = img ? img.size : NSMakeSize(4.0, 4.0);
        size_t w = (size_t)ceil(s.width * dpp) + 2, h = (size_t)ceil(s.height * dpp) + 2;
        uint8_t *px = (uint8_t *)calloc(w * h, 4), *a = (uint8_t *)calloc(w * h, 1);
        if (!px || !a) { free(px); free(a); return NULL; }
        CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB), gray = CGColorSpaceCreateDeviceGray();
        CGContextRef ctx = CGBitmapContextCreate(px, w, h, 8, w * 4, rgb, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
        CGContextTranslateCTM(ctx, 1.0, 1.0);
        CGContextScaleCTM(ctx, dpp, dpp);
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:NO];
        if (img) [img drawInRect:NSMakeRect(0.0, 0.0, s.width, s.height)];
        else CGContextFillEllipseInRect(ctx, CGRectMake(0.0, 0.0, 4.0, 4.0));
        [NSGraphicsContext restoreGraphicsState];
        CGContextRelease(ctx);
        size_t x0 = w, y0 = h, x1 = 0, y1 = 0;
        for (size_t y = 0; y < h; y++) for (size_t x = 0; x < w; x++) {
            uint8_t v = a[y * w + x] = px[(y * w + x) * 4 + 3];
            if (v < 40) continue;
            x0 = MIN(x0, x); x1 = MAX(x1, x + 1); y0 = MIN(y0, y); y1 = MAX(y1, y + 1);
        }
        free(px);
        if (x1 <= x0) { x0 = y0 = 0; x1 = w; y1 = h; }
        CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, a, (CFIndex)(w * h), kCFAllocatorMalloc);
        CGDataProviderRef from = CGDataProviderCreateWithCFData(data);
        CGImageRef mask = CGImageCreate(w, h, 8, 8, w, gray, (CGBitmapInfo)kCGImageAlphaNone, from, NULL, true, kCGRenderingIntentDefault);
        CGDataProviderRelease(from);
        CFRelease(data);
        CGColorSpaceRelease(rgb);
        CGColorSpaceRelease(gray);
        NSRect ink = NSMakeRect(x0 / dpp, (h - y1) / dpp, (x1 - x0) / dpp, (y1 - y0) / dpp); // rows run down, y runs up
        hit = @[ (__bridge_transfer id)mask, [NSValue valueWithSize:NSMakeSize(w / dpp, h / dpp)], [NSValue valueWithRect:ink] ];
        if (cache.count > 200) [cache removeAllObjects];
        cache[key] = hit;
    }
    NSSize s = [hit[1] sizeValue];
    *out = (HgMask){ s.width, s.height, [hit[2] rectValue] };
    return (__bridge CGImageRef)hit[0];
}
// Centred on what can be seen of it, not on its line box. `shown` under 1 wipes it on from its left edge, the
// way a tick is written.
static inline void hg_draw_symbol_part(CGContextRef ctx, NSString *names, CGFloat pt, NSFontWeight weight, CGFloat cx, CGFloat cy, CGFloat shown, NSColor *c) {
    CGFloat dpp = hg_dpp(ctx);
    HgMask m;
    CGImageRef mask = shown > 0.0 ? hg_symbol(names, pt, weight, dpp, &m) : NULL;
    if (!mask) return;
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, cx, cy);
    if (hg_y_down(ctx)) CGContextScaleCTM(ctx, 1.0, -1.0);
    CGRect r = CGRectMake(-hg_snap(CGRectGetMidX(m.ink), dpp), -hg_snap(CGRectGetMidY(m.ink), dpp), m.w, m.h);
    if (shown < 1.0) CGContextClipToRect(ctx, CGRectMake(r.origin.x + m.ink.origin.x - 1.0, r.origin.y, (m.ink.size.width + 1.0) * shown, m.h));
    CGContextClipToMask(ctx, r, mask);
    CGContextSetFillColorWithColor(ctx, c.CGColor);
    CGContextFillRect(ctx, r);
    CGContextRestoreGState(ctx);
}
static inline void hg_draw_symbol(CGContextRef ctx, NSString *names, CGFloat pt, NSFontWeight weight, CGFloat cx, CGFloat cy, NSColor *c) {
    hg_draw_symbol_part(ctx, names, pt, weight, cx, cy, 1.0, c);
}

// ---- Controls: flat on the glass. Nothing at rest, a wash under the pointer, one solid button a surface ----
typedef struct { CGFloat hover, press, on; } HgTouch;
enum { HG_QUIET = 0, HG_SOFT, HG_SOLID, HG_STOP };
static inline CGFloat hg_press_scale(CGFloat press) { return 1.0 - 0.06 * press; }
static inline void hg_draw_control(CGContextRef ctx, CGRect r, CGFloat rad, int kind, HgTouch t, BOOL dark) {
    CGFloat h = hg_unit(t.hover), p = hg_unit(t.press), on = hg_unit(t.on);
    NSColor *c;
    if (kind == HG_STOP) c = hg_mix(HG_RED, 1.0, p > 0.0 ? 0xC4261E : 0xFF6A60, 1.0, p > 0.0 ? p : 0.65 * h);
    else if (kind == HG_SOLID) c = hg_ink(dark, dark ? 0.88 + 0.12 * h - 0.16 * p : 0.84 + 0.16 * h - 0.14 * p);
    else {
        CGFloat a = (kind == HG_SOFT ? 0.12 : 0.0) + HG_ON * on;
        a += (1.0 - 0.5 * on) * (h * (kind == HG_SOFT ? 0.11 : HG_HOVER) + p * (HG_PRESS - HG_HOVER));
        c = hg_ink(dark, dark ? a : a * 0.62);
        if (a < 0.004) return;
    }
    hg_fill(ctx, r, rad, c);
    if (h > 0.004 && (kind == HG_QUIET || kind == HG_SOFT)) {
        hg_stroke(ctx, r, rad, 0.5, hg_ink(dark, (dark ? 0.14 : 0.08) * h));
    }
}
// What to write on a control of `kind`. `quiet` is for one that should wait its turn, such as a close button.
static inline NSColor *hg_control_ink(int kind, HgTouch t, BOOL quiet, BOOL dark) {
    if (kind == HG_STOP) return hg_white(1.0);
    if (kind == HG_SOLID) return dark ? hg_rgba(HG_DARK_INK, 0.95) : hg_white(1.0);
    CGFloat up = fmax(hg_unit(t.hover), hg_unit(t.on)), low = quiet ? HG_INK_2 : 0.88;
    return hg_ink(dark, low + (HG_INK + 0.03 - low) * up);
}
// Shared v2 dark-glass fills: quiet/latched chip, soft warm primary, and deep crimson Stop.
static inline void hg_draw_chip(CGContextRef ctx, CGRect r, CGFloat rad, HgTouch t) {
    CGFloat h = hg_unit(t.hover), p = hg_unit(t.press), on = hg_unit(t.on);
    hg_fill(ctx, r, rad, hg_white(HG_CHIP_REST + HG_CHIP_HOVER * h + HG_CHIP_PRESS * p));
    hg_stroke(ctx, r, rad, 0.5, hg_white(HG_CHIP_EDGE + HG_CHIP_EDGE_HOVER * h));
    if (on > 0.002) {
        CGFloat fa = hg_unit(HG_FROST_ON + (1.0 - HG_FROST_ON) * h - 0.12 * p) * on;
        hg_fill(ctx, r, rad, hg_mix(HG_FROST, fa, 0xFFFFFF, fa, h));
        if (h > 0.004) hg_stroke(ctx, r, rad, 0.5, hg_white(0.45 * h * on));
    }
}
static inline void hg_draw_primary_fill(CGContextRef ctx, CGRect r, CGFloat rad, CGFloat hov, CGFloat prs) {
    CGFloat h = hg_unit(hov), p = hg_unit(prs);
    CGFloat a = hg_unit(HG_PRIMARY_REST + (1.0 - HG_PRIMARY_REST) * h - 0.14 * p);
    hg_fill(ctx, r, rad, hg_mix(HG_PRIMARY, a, 0xFFFFFF, a, h));
    if (h > 0.004) hg_stroke(ctx, r, rad, 0.5, hg_white(0.55 * h));
}
static inline void hg_draw_stop_fill(CGContextRef ctx, CGRect r, CGFloat rad, CGFloat hov, CGFloat prs) {
    CGFloat h = hg_unit(hov), p = hg_unit(prs);
    BOOL down = hg_y_down(ctx);
    CGFloat y0 = down ? CGRectGetMinY(r) : CGRectGetMaxY(r);
    CGFloat y1 = down ? CGRectGetMaxY(r) : CGRectGetMinY(r);
    CGContextSaveGState(ctx);
    hg_clip(ctx, r, rad);
    hg_vfade(ctx, hg_mix(HG_STOP_TOP, 1.0, HG_STOP_TOP_HOT, 1.0, h),
             hg_mix(HG_STOP_BOT, 1.0, HG_STOP_BOT_HOT, 1.0, h), y0, y1);
    if (p > 0.0) hg_fill(ctx, r, rad, hg_black(0.22 * p));
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, r, rad, 0.5, hg_rgba(HG_STOP_EDGE, HG_STOP_EDGE_A + HG_STOP_EDGE_HOVER * h));
}
// A round button on a picture, where there is no glass to sit on: smoke with a hairline, white under the pointer.
static inline void hg_draw_puck(CGContextRef ctx, CGPoint c, CGFloat side, NSString *names, CGFloat pt, NSFontWeight weight, HgTouch t, BOOL danger) {
    CGFloat s = side * hg_press_scale(t.press), hot = fmax(t.hover * 0.72, t.press);
    CGRect r = CGRectMake(c.x - s * 0.5, c.y - s * 0.5, s, s);
    if (danger && hot > 0.0) hg_draw_control(ctx, r, s * 0.5, HG_STOP, (HgTouch){ 0.0, t.press, 0.0 }, YES);
    else hg_fill(ctx, r, s * 0.5, hg_mix(HG_SMOKE, 0.52, 0xFFFFFF, 0.36, hot));
    hg_stroke(ctx, r, s * 0.5, 0.5, hg_white(0.20));
    hg_draw_symbol(ctx, names, pt, weight, c.x, c.y, hg_white(1.0));
}
static inline void hg_draw_switch(CGContextRef ctx, CGRect r, CGFloat on, BOOL dark) {
    CGFloat t = hg_unit(on), kr = r.size.height * 0.5 - 2.0, kx = CGRectGetMinX(r) + 2.0 + kr + (r.size.width - 4.0 - 2.0 * kr) * t, cy = CGRectGetMidY(r);
    hg_fill(ctx, r, r.size.height, dark ? hg_mix(0xFFFFFF, 0.20, HG_GREEN, 1.0, t) : hg_mix(0x000000, 0.14, 0x34C759, 1.0, t));
    hg_glow(ctx, kx, cy + 0.5, kr + 2.5, 0x000000, 0.34);
    hg_fill(ctx, CGRectMake(kx - kr, cy - kr, kr * 2.0, kr * 2.0), kr, hg_white(1.0));
}
// `n` bars from `x`, about `midY`. `bar` is one bar and the gap after it.
static inline void hg_draw_meter(CGContextRef ctx, CGFloat x, CGFloat midY, CGFloat tall, int n, CGFloat wide, CGFloat bar,
                                 const HgMeter *m, double now, BOOL still, BOOL dark) {
    for (int i = 0; i < n; i++) {
        double v = hg_meter_bar(m, i, n, now, still);
        CGFloat h = wide + (tall - wide) * v;
        hg_fill(ctx, CGRectMake(x + bar * i, midY - h * 0.5, wide, h), wide * 0.5, hg_ink(dark, 0.42 + 0.55 * hg_unit(v * 3.2 - 0.25)));
    }
}

// `t` 0 to 1 along a line with a white knob `knob` across; the knob's middle never leaves `r`.
static inline CGFloat hg_slider_x(CGRect r, CGFloat t, CGFloat knob) { return r.origin.x + knob * 0.5 + hg_unit(t) * fmax(0.0, r.size.width - knob); }
static inline void hg_draw_slider(CGContextRef ctx, CGRect r, CGFloat t, CGFloat knob, BOOL dark) {
    CGFloat x = hg_slider_x(r, t, knob), y = CGRectGetMidY(r);
    hg_fill(ctx, CGRectMake(r.origin.x, y - 2.0, r.size.width, 4.0), 2.0, hg_ink(dark, 0.18));
    hg_fill(ctx, CGRectMake(r.origin.x, y - 2.0, x - r.origin.x, 4.0), 2.0, hg_ink(dark, 0.88));
    hg_glow(ctx, x, y + 0.5, knob * 0.5 + 3.0, 0x000000, 0.36);
    hg_fill(ctx, CGRectMake(x - knob * 0.5, y - knob * 0.5, knob, knob), knob * 0.5, hg_white(1.0));
}
// A white dot to pull a corner or an end by.
static inline void hg_draw_handle(CGContextRef ctx, CGFloat x, CGFloat y, CGFloat side) {
    CGRect r = CGRectMake(x - side * 0.5, y - side * 0.5, side, side);
    hg_glow(ctx, x, y, side * 0.5 + 3.5, 0x000000, 0.46);
    hg_fill(ctx, r, side * 0.5, hg_white(1.0));
    hg_stroke(ctx, r, side * 0.5, 0.5, hg_black(0.38));
}

// ---- Drawn stand-ins for glass, where real glass can't go ----
// For what moves with the pointer or is painted on a whole screen: a real one would trail behind.
static inline void hg_draw_plate(CGContextRef ctx, CGRect r, CGFloat rad) {
    CGContextSaveGState(ctx);
    CGContextSetShadowWithColor(ctx, CGSizeZero, 9.0, hg_black(0.38).CGColor); // which way is down depends on who made `ctx`
    hg_fill(ctx, r, rad, hg_rgba(0x17171B, 0.86));
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, r, rad, fmax(0.5, 1.0 / hg_dpp(ctx)), hg_white(0.18));
}
// For a picture of a surface, which has no screen behind it to bend.
static inline void hg_draw_sheet(CGContextRef ctx, CGRect r, CGFloat rad, BOOL dark) {
    CGContextSaveGState(ctx);
    CGContextSetShadowWithColor(ctx, CGSizeZero, 22.0, hg_black(dark ? 0.44 : 0.20).CGColor);
    hg_fill(ctx, r, rad, hg_rgba(dark ? 0x2B2B2F : 0xFFFFFF, 1.0));
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, r, rad, 0.5, hg_ink(dark, dark ? 0.16 : 0.12));
}

// ---- Motion ----
static inline BOOL hg_reduce_motion(void) { return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion; }
static inline void hg_quiet(void (^work)(void)) { // changes layers without Core Animation easing them there
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    work();
    [CATransaction commit];
}
// The same for good: this layer goes only where it is put. Left to itself it would slide, and cross-fade
// whenever a sublayer came or went.
static inline id hg_still(CALayer *l) {
    static NSDictionary<NSString *, id<CAAction>> *none;
    if (!none) {
        NSMutableDictionary *d = [NSMutableDictionary dictionary];
        for (NSString *k in @[ @"bounds", @"position", @"transform", @"opacity", @"hidden", @"contents", @"contentsScale", @"sublayers", @"mask", @"path",
                               @"backgroundColor", @"borderColor", @"borderWidth", @"cornerRadius", @"shadowPath", @"shadowOpacity", @"zPosition",
                               @"colors", @"locations", @"strokeEnd", @"fillColor", @"strokeColor", @"lineWidth", @"shadowRadius", @"shadowOffset", @"shadowColor", @"onOrderIn", @"onOrderOut" ]) d[k] = NSNull.null;
        none = d;
    }
    l.actions = none;
    return l;
}
static inline CASpringAnimation *hg_spring_to(NSString *key, HgCurve c, id from, id to) {
    CASpringAnimation *s = [CASpringAnimation animationWithKeyPath:key];
    s.mass = 1.0;
    s.stiffness = (2.0 * M_PI / c.dur) * (2.0 * M_PI / c.dur);
    s.damping = 4.0 * M_PI * (1.0 - c.bounce) / c.dur;
    s.fromValue = from;
    s.toValue = to;
    s.duration = fmin(s.settlingDuration, 1.2);
    return s;
}
// Scale about the middle and a drop, for a layer anchored at its corner as AppKit's are.
static inline CATransform3D hg_scale_about(CGSize sz, CGFloat s, CGFloat dy) {
    CATransform3D t = CATransform3DMakeTranslation(sz.width * 0.5, sz.height * 0.5 + dy, 0.0);
    t = CATransform3DScale(t, s, s, 1.0);
    return CATransform3DTranslate(t, -sz.width * 0.5, -sz.height * 0.5, 0.0);
}
// Grows a surface into place as it appears. Glass must not be faded as a group with what is behind it, so
// only the move is here; fade the window, or each layer.
static inline void hg_enter(NSView *v, CGFloat from, CGFloat dy) {
    v.wantsLayer = YES;
    if (!v.layer || hg_reduce_motion()) return;
    CATransform3D t = CGPointEqualToPoint(v.layer.anchorPoint, CGPointZero) ? hg_scale_about(v.bounds.size, from, dy)
                    : CATransform3DScale(CATransform3DMakeTranslation(0.0, dy, 0.0), from, from, 1.0);
    [v.layer addAnimation:hg_spring_to(@"transform", HG_C_ENTER, [NSValue valueWithCATransform3D:t], [NSValue valueWithCATransform3D:CATransform3DIdentity])
                   forKey:@"hg_enter"];
}

// The next redraw of `v` dissolves in rather than cutting.
static inline void hg_fade(NSView *v, double sec) {
    CATransition *t = [CATransition animation];
    t.type = kCATransitionFade;
    t.duration = sec;
    t.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut];
    [v.layer addAnimation:t forKey:@"hg_fade"];
}
// For what only takes a curve, such as a window's frame: quick off the mark and just past its place.
static inline CAMediaTimingFunction *hg_springy(void) {
    return hg_reduce_motion() ? [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut] : [CAMediaTimingFunction functionWithControlPoints:0.22f :1.16f :0.36f :1.0f];
}
// Gives under a click and springs back past flush. Held down for as long as `down` is.
static inline void hg_sink(NSView *v, BOOL down) {
    CALayer *l = v.layer;
    if (!l || hg_reduce_motion()) return;
    CATransform3D low = CGPointEqualToPoint(l.anchorPoint, CGPointZero) ? hg_scale_about(v.bounds.size, 0.94, 0.0) : CATransform3DMakeScale(0.94, 0.94, 1.0);
    NSValue *from = [NSValue valueWithCATransform3D:l.presentationLayer ? l.presentationLayer.transform : l.transform];
    CASpringAnimation *s = hg_spring_to(@"transform", down ? HG_C_DOWN : HG_C_UP, from, [NSValue valueWithCATransform3D:down ? low : CATransform3DIdentity]);
    if (down) { s.fillMode = kCAFillModeForwards; s.removedOnCompletion = NO; }
    [l addAnimation:s forKey:@"hg_sink"];
}

// ---- The glass ----
enum { HG_FROSTED = 0, HG_CLEAR = 1 }; // NSGlassEffectView.Style: frosted for sheets of small text, clear for pills
typedef struct {
    NSView *view;    // put this where the surface goes
    NSView *content; // and what is on it in here
    CALayer *shade;  // under `view`, only before macOS 26
    BOOL liquid;
    CGFloat radius;
} HgGlass;

static inline void hg_set(NSView *v, NSString *key, id value) { // properties newer than the SDK floor
    NSString *set = [NSString stringWithFormat:@"set%@%@:", [key substringToIndex:1].uppercaseString, [key substringFromIndex:1]];
    if (![v respondsToSelector:NSSelectorFromString(set)]) return;
    @try { [v setValue:value forKey:key]; } @catch (NSException *e) { (void)e; }
}
// For a blur of what is behind the window, which ignores its layer's corners.
static inline NSImage *hg_corner_mask(CGFloat rad, BOOL pill) {
    CGFloat cap = pill ? rad : ceil(rad * 1.6), side = cap * 2.0 + 1.0;
    NSImage *i = [NSImage imageWithSize:NSMakeSize(side, side) flipped:NO drawingHandler:^BOOL(NSRect r) {
        hg_fill(NSGraphicsContext.currentContext.CGContext, r, rad, hg_black(1.0));
        return YES;
    }];
    i.capInsets = NSEdgeInsetsMake(cap, cap, cap, cap);
    i.resizingMode = NSImageResizingModeStretch;
    return i;
}
// Soft shadows of `shape` with the shape itself cut out, so they never show through what floats on them.
static inline void hg_shade_fit(CALayer *host, CGRect shape, CGFloat rad) {
    static const struct { CGFloat dy, blur; float alpha; } spec[2] = {{-10.0, 16.0, 0.30f}, {-1.0, 1.5, 0.22f}};
    CGPathRef edge = hg_squircle(shape, rad), hole = hg_squircle(CGRectInset(shape, 0.5, 0.5), hg_inner_r(rad, 0.5));
    for (NSUInteger i = 0; i < 2; i++) {
        if (host.sublayers.count <= i) [host addSublayer:hg_still([CALayer layer])];
        CALayer *l = host.sublayers[i];
        l.shadowColor = NSColor.blackColor.CGColor;
        l.shadowPath = edge;
        l.shadowOffset = CGSizeMake(0.0, host.contentsAreFlipped ? -spec[i].dy : spec[i].dy);
        l.shadowRadius = spec[i].blur;
        l.shadowOpacity = spec[i].alpha;
    }
    if (!host.mask) host.mask = hg_still([CAShapeLayer layer]);
    CGMutablePathRef cut = CGPathCreateMutable();
    CGPathAddRect(cut, NULL, CGRectInset(shape, -80.0, -80.0));
    CGPathAddPath(cut, NULL, hole);
    ((CAShapeLayer *)host.mask).path = cut;
    ((CAShapeLayer *)host.mask).fillRule = kCAFillRuleEvenOdd;
    CGPathRelease(cut);
    CGPathRelease(hole);
    CGPathRelease(edge);
}
static inline void hg_glass_round(HgGlass *g, CGFloat rad) {
    if (g->radius == rad) return;
    g->radius = rad;
    CALayer *l = g->content.layer;
    BOOL pill = rad * 2.0 >= MIN(NSWidth(g->view.frame), NSHeight(g->view.frame)) - 1.0;
    l.cornerRadius = rad;
    l.cornerCurve = pill ? kCACornerCurveCircular : kCACornerCurveContinuous;
    if (g->liquid) hg_set(g->view, @"cornerRadius", @(rad));
    else ((NSVisualEffectView *)g->view).maskImage = hg_corner_mask(rad, pill);
}
// `tint` is how much smoke (or paper, in a light appearance) is in the glass itself. `content` may be nil.
static inline HgGlass hg_glass_make(BOOL liquid, NSInteger style, CGFloat tint, BOOL dark, NSView *content) {
    HgGlass g = { 0 };
    g.content = content ?: [[NSView alloc] initWithFrame:NSZeroRect];
    g.content.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    g.content.wantsLayer = YES;
    g.radius = -1.0;
    if (@available(macOS 26.0, *)) {
        Class cls = liquid ? NSClassFromString(@"NSGlassEffectView") : Nil;
        if (cls && [cls isSubclassOfClass:NSView.class]) {
            NSView *v = [[cls alloc] initWithFrame:g.content.frame];
            v.appearance = [NSAppearance appearanceNamed:dark ? NSAppearanceNameVibrantDark : NSAppearanceNameVibrantLight];
            hg_set(v, @"style", @(style));
            hg_set(v, @"tintColor", tint > 0.0 ? hg_rgba(dark ? HG_SMOKE : HG_PAPER, tint) : nil);
            hg_set(v, @"contentView", g.content);
            if (g.content.superview) {
                // One 0.5 pt hairline on the glass's own corner curve keeps dark-tinted pills and palettes
                // cleanly bounded over near-black windows where refraction alone has no edge contrast.
                g.content.layer.borderWidth = 0.5;
                g.content.layer.borderColor = (dark ? hg_white(0.18) : hg_black(0.10)).CGColor;
                g.view = v; g.liquid = YES; return g;
            }
        }
    }
    NSVisualEffectView *v = [[NSVisualEffectView alloc] initWithFrame:g.content.frame];
    v.appearance = [NSAppearance appearanceNamed:dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    v.material = NSVisualEffectMaterialHUDWindow;
    v.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    v.state = NSVisualEffectStateActive;
    g.content.layer.backgroundColor = hg_rgba(dark ? HG_SMOKE : HG_PAPER, fmax(tint, HG_TINT_BLUR)).CGColor;
    g.content.layer.borderWidth = 0.5;
    g.content.layer.borderColor = (dark ? hg_white(0.22) : hg_black(0.12)).CGColor;
    [v addSubview:g.content];
    g.view = v;
    g.shade = hg_still([CALayer layer]);
    return g;
}
static inline HgGlass hg_glass(NSInteger style, CGFloat tint, BOOL dark, NSView *content) { return hg_glass_make(YES, style, tint, dark, content); }
// Moves the glass, what is on it and any shadow under it as one.
static inline void hg_glass_place(HgGlass *g, NSRect r, CGFloat rad) {
    if (!NSEqualRects(g->view.frame, r)) g->view.frame = r;
    NSRect in = NSMakeRect(0.0, 0.0, NSWidth(r), NSHeight(r));
    if (!NSEqualRects(g->content.frame, in)) g->content.frame = in;
    hg_glass_round(g, rad);
    if (!g->shade) return;
    if (!g->shade.superlayer && g->view.superview.layer) {
        g->shade.zPosition = -1.0;
        [g->view.superview.layer addSublayer:g->shade];
    }
    hg_shade_fit(g->shade, r, rad);
}

#endif
