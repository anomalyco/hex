// Geometry and drawing for the Annotate island and its "Send to" list, on the shared glass (hex_glass_kit.h).
// Everything draws into a flipped context (y down).
#ifndef HEX_ANNOT_CAPSULE_DRAW_H
#define HEX_ANNOT_CAPSULE_DRAW_H

#import "hex_glass_kit.h"
#include "annot_capsule_anim.h"
#include "annot_capsule_blur.h"

// One radius runs through the whole island. The glass is AC_R, open or closed, and what nests AC_INSET inside
// it is AC_R - AC_INSET, so the gap is even all the way round every corner. An icon alone at an end sits at
// AC_R, the middle of the end cap.
static const CGFloat AC_H = 44.0, AC_R = 22.0, AC_INSET = 6.0, AC_BTN_H = 32.0, AC_CHIP_R = 16.0;
static const CGFloat AC_KEY_R = 15.0; // a round key, drawn a point inside its place so a row of them has air
static const CGFloat AC_TOP_GAP = 12.0;
static const CGFloat AC_PAD_X = 44.0, AC_PAD_TOP = 34.0, AC_PAD_BOT = 52.0; // room for the shadow

static const uint32_t AC_CORAL = 0xFF7A6E, AC_TICK = 0x4FE07A, AC_FROST = 0xF4F2EF, AC_PAPER = 0xF8F7F5;
static const uint32_t AC_INK = 0xFF3B30, AC_LASER = 0xFF2930, AC_LASER_HOT = 0xFFF7F7;

static inline CGFloat ac_snap(CGFloat v) { return hg_snap(v, hg_screen_dpp); } // set before each plate is painted

// ---- Shapes ----
static inline void ac_disc(CGContextRef ctx, CGFloat cx, CGFloat cy, CGFloat rad, NSColor *c) {
    CGContextSetFillColorWithColor(ctx, c.CGColor);
    CGContextFillEllipseInRect(ctx, CGRectMake(cx - rad, cy - rad, rad * 2.0, rad * 2.0));
}
static inline void ac_vfade(CGContextRef ctx, NSColor *top, NSColor *bottom, CGFloat y0, CGFloat y1) {
    CGGradientRef g = hg_gradient(@[ top, bottom ]);
    CGContextDrawLinearGradient(ctx, g, CGPointMake(0.0, y0), CGPointMake(0.0, y1), 0);
    CGGradientRelease(g);
}
static inline void ac_draw_image(CGContextRef ctx, CGRect r, CGImageRef img) { // upright, though y runs down
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, 0.0, 2.0 * CGRectGetMidY(r));
    CGContextScaleCTM(ctx, 1.0, -1.0);
    CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
    CGContextDrawImage(ctx, r, img);
    CGContextRestoreGState(ctx);
}
static inline BOOL ac_in_round(NSPoint p, NSRect r, CGFloat rad) {
    if (!NSPointInRect(p, r)) return NO;
    CGFloat dx = fmax(fmax(NSMinX(r) + rad - p.x, p.x - NSMaxX(r) + rad), 0.0);
    CGFloat dy = fmax(fmax(NSMinY(r) + rad - p.y, p.y - NSMaxY(r) + rad), 0.0);
    return dx * dx + dy * dy <= rad * rad;
}

// A sentence with nowhere to end: it fades out over its last letters instead of stopping at three dots.
static inline void ac_text_tail(CGContextRef ctx, NSString *s, int f, CGFloat x, CGFloat midY, CGFloat maxW, NSColor *c) {
    if (s.length == 0 || maxW < 4.0) return;
    id line = hg_line(s, f);
    if (hg_line_w(line) <= maxW + 0.5) { hg_draw_line(ctx, line, f, x, midY, c); return; }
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

// ---- Icons: DONE, WARN and SPIN are what a badge shows, the rest SF Symbols ----
enum {
    AC_G_NONE = 0, AC_G_PEN, AC_G_X, AC_G_COPY, AC_G_CHEVRON, AC_G_SEARCH, AC_G_RETURN, AC_G_SHIFT,
    AC_G_CHECK, AC_G_UNDO, AC_G_GLOBE, AC_G_FOLDER, AC_G_APP, AC_G_CHAT, AC_G_DONE, AC_G_WARN, AC_G_SPIN,
};
static inline void ac_icon(CGContextRef ctx, int g, CGFloat cx, CGFloat cy, CGFloat pt, NSFontWeight weight, NSColor *c) {
    NSString *const names[] = {
        @"", @"pencil", @"xmark", @"doc.on.doc|square.on.square", @"chevron.down", @"magnifyingglass",
        @"return", @"shift", @"checkmark", @"arrow.uturn.backward",
        @"globe", @"folder", @"macwindow|app", @"bubble.left|message",
    };
    if (g > AC_G_NONE && g <= AC_G_CHAT) hg_draw_symbol(ctx, names[g], pt, weight, cx, cy, c);
}
// The tick, written from its short arm up to `t` of its length.
static inline void ac_check(CGContextRef ctx, CGFloat cx, CGFloat cy, CGFloat pt, CGFloat t, NSColor *c) {
    hg_draw_symbol_part(ctx, @"checkmark", pt, NSFontWeightSemibold, cx, cy, hg_unit(t), c);
}

// ---- What a result shows at the island's left end ----
// An arc in orbit, bright at its head and gone by its tail: how the island says it is working when the light on
// its rim can't, without a GPU or with Reduce Motion.
static const CGFloat AC_ARC_R = 7.0, AC_ARC_W = 2.0;
static const double AC_ARC_TURN = 0.9;
static inline void ac_draw_arc(CGContextRef ctx, CGFloat cx, CGFloat cy, double turns) {
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, cx, cy);
    CGContextSetLineWidth(ctx, AC_ARC_W);
    CGContextSetStrokeColorWithColor(ctx, hg_white(0.13).CGColor);
    CGContextStrokeEllipseInRect(ctx, CGRectMake(-AC_ARC_R, -AC_ARC_R, AC_ARC_R * 2.0, AC_ARC_R * 2.0));
    CGContextRotateCTM(ctx, (turns - floor(turns)) * 2.0 * M_PI);
    const CGFloat head = 0.80 * 2.0 * M_PI, cap = AC_ARC_W * 0.5 / AC_ARC_R;
    CGContextBeginPath(ctx);
    CGContextAddArc(ctx, 0.0, 0.0, AC_ARC_R, cap * 2.0, head, 0);
    CGContextSetLineCap(ctx, kCGLineCapRound);
    CGContextReplacePathWithStrokedPath(ctx);
    CGContextClip(ctx);
    CGGradientRef g = hg_gradient(@[ hg_white(0.0), hg_white(0.10), hg_white(0.36), hg_white(0.74), hg_white(1.0), hg_white(1.0) ]);
    CGContextDrawConicGradient(ctx, g, CGPointZero, 0.0);
    CGGradientRelease(g);
    CGContextRestoreGState(ctx);
}
// The same arc for Core Animation to turn, so it costs no frames of ours.
static inline CALayer *ac_arc_layer(CGFloat dpp) {
    CALayer *l = hg_still([CALayer layer]);
    CGRect box = CGRectMake(-10.0, -10.0, 20.0, 20.0);
    l.contents = (__bridge_transfer id)ac_plate(&box, dpp, 0.0, ^(CGContextRef ctx) { ac_draw_arc(ctx, 0.0, 0.0, 0.0); });
    l.bounds = CGRectMake(0.0, 0.0, box.size.width, box.size.height);
    CABasicAnimation *turn = [CABasicAnimation animationWithKeyPath:@"transform.rotation.z"];
    turn.fromValue = @0.0;
    turn.toValue = @(2.0 * M_PI);
    turn.duration = AC_ARC_TURN;
    turn.beginTime = AC_ARC_TURN; // one turn after boot: in step with the drawn one
    turn.repeatCount = HUGE_VALF;
    turn.removedOnCompletion = NO;
    [l addAnimation:turn forKey:@"turn"];
    return l;
}
// A green badge that springs in, its tick writing itself. `s` runs to 1 as it lands, overshooting on the way.
static inline void ac_draw_badge(CGContextRef ctx, CGFloat cx, CGFloat cy, double s, BOOL still) {
    CGFloat k = still ? 1.0 : 0.62 + 0.38 * s;
    ac_disc(ctx, cx, cy, 10.0 * k, hg_rgba(HG_GREEN, 0.20));
    ac_check(ctx, cx, cy, 10.5, (s - 0.18) / 0.82, hg_rgba(AC_TICK, 1.0));
}

// ---- Recording ----
enum { AC_BARS = 9 };
static const CGFloat AC_BAR_W = 2.0, AC_BAR_STEP = 4.0, AC_BAR_H = 16.0;
static inline CGFloat ac_meter_w(void) { return AC_BAR_STEP * (AC_BARS - 1) + AC_BAR_W; }
// Quiet bars: the light on the rim leads, and these only follow.
static inline void ac_draw_meter(CGContextRef ctx, CGFloat x, CGFloat midY, const HgMeter *m, double now, BOOL still) {
    for (int i = 0; i < AC_BARS; i++) {
        double v = hg_meter_bar(m, i, AC_BARS, now, still);
        CGFloat h = AC_BAR_W + (AC_BAR_H - AC_BAR_W) * v;
        hg_fill(ctx, CGRectMake(x + AC_BAR_STEP * i, midY - h * 0.5, AC_BAR_W, h), AC_BAR_W * 0.5, hg_white(0.30 + 0.38 * hg_unit(v * 2.4 - 0.2)));
    }
}
static inline CGRect ac_key(CGRect r) { return CGRectInset(r, 1.0, 1.0); }
static inline void ac_draw_key(CGContextRef ctx, CGRect r, CGFloat hov, CGFloat prs) {
    hg_fill(ctx, ac_key(r), AC_KEY_R, hg_white(0.085 + 0.06 * hov + 0.03 * prs));
    hg_stroke(ctx, ac_key(r), AC_KEY_R, 0.5, hg_white(0.07));
}
// Deep crimson glass, lit from above, and a square that stays the brightest thing on it.
static inline void ac_draw_stop(CGContextRef ctx, CGRect r, CGFloat hov, CGFloat prs) {
    CGRect key = ac_key(r);
    CGContextSaveGState(ctx);
    hg_clip(ctx, key, AC_KEY_R);
    ac_vfade(ctx, hg_mix(0xB8332E, 1.0, 0xDA443D, 1.0, hov), hg_mix(0x8C1C1C, 1.0, 0xAE2826, 1.0, hov), CGRectGetMinY(key), CGRectGetMaxY(key));
    if (prs > 0.0) hg_fill(ctx, key, AC_KEY_R, hg_black(0.22 * prs));
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, key, AC_KEY_R, 0.5, hg_rgba(0xFFB4AA, 0.34));
    hg_fill(ctx, CGRectMake(CGRectGetMidX(r) - 4.5, CGRectGetMidY(r) - 4.5, 9.0, 9.0), 2.25, hg_white(0.98));
}
// At rest the pen is as quiet a key as its neighbours. While it draws it is lit: dark ink on frost. The laser is
// the same lit key with a hot red pencil, edge and glow.
static inline void ac_draw_pen(CGContextRef ctx, CGRect r, const AcPen *pen, CGFloat hov, CGFloat prs) {
    CGFloat on = hg_unit(pen->on.x), hot = hg_unit(pen->laser.x), cx = CGRectGetMidX(r), cy = CGRectGetMidY(r);
    CGRect key = ac_key(r);
    ac_draw_key(ctx, r, hov, prs);
    if (on > 0.002) {
        if (hot > 0.002) hg_glow(ctx, cx, cy, 21.0, AC_LASER, 0.85 * on * hot);
        hg_fill(ctx, key, AC_KEY_R, hg_rgba(AC_FROST, 0.92 * on));
        if (hot > 0.002) hg_stroke(ctx, key, AC_KEY_R, 1.5, hg_rgba(AC_LASER, on * hot));
    }
    ac_icon(ctx, AC_G_PEN, cx, cy, 14.0, NSFontWeightMedium, hg_white((0.88 + 0.12 * hov) * (1.0 - on)));
    if (on > 0.002) ac_icon(ctx, AC_G_PEN, cx, cy, 14.0, hot > 0.5 ? NSFontWeightSemibold : NSFontWeightMedium, hg_mix(0x101014, 0.95 * on, 0xE0141C, on, hot));
}

// ---- Sent ----
// A dial round its arrow that drains clockwise from the top.
static inline void ac_draw_ring(CGContextRef ctx, CGFloat cx, CGFloat cy, double left, NSColor *track, NSColor *c) {
    const CGFloat r = 8.0;
    CGContextSaveGState(ctx);
    CGContextSetLineWidth(ctx, 1.5);
    CGContextSetStrokeColorWithColor(ctx, track.CGColor);
    CGContextStrokeEllipseInRect(ctx, CGRectMake(cx - r, cy - r, r * 2.0, r * 2.0));
    double on = hg_unit(left);
    if (on > 0.004) {
        CGContextSetLineCap(ctx, kCGLineCapRound);
        CGContextSetStrokeColorWithColor(ctx, c.CGColor);
        CGContextBeginPath(ctx);
        CGContextAddArc(ctx, cx, cy, r, -M_PI_2 + (1.0 - on) * 2.0 * M_PI, 1.5 * M_PI, 0);
        CGContextStrokePath(ctx);
    }
    CGContextRestoreGState(ctx);
    ac_icon(ctx, AC_G_UNDO, cx, cy, 7.5, NSFontWeightBold, c);
}

#endif