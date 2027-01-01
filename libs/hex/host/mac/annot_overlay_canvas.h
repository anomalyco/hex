// Canvas models, smoothed ink drawing, the laser's and the start glow's layers, custom pen cursor,
// and controller interface for annot_overlay_mac.m (matching Rust Hex capture_capsule/ink.rs).
#import "annot_style.h"
#include <stdlib.h>

@interface HexAnnotTSVLine : NSObject { @public NSString *text; } @end
@implementation HexAnnotTSVLine @end
static HexAnnotTSVLine *annot_make_line(NSString *text) {
    HexAnnotTSVLine *l = [[HexAnnotTSVLine alloc] init];
    l->text = [text copy];
    return l;
}
static void annot_push_line_for(uint64_t seq, HexAnnotTSVLine *line) {
    if (!line || seq == 0) return;
    pthread_mutex_lock(&g_annot_mu);
    if (seq == g_annot_open_seq && seq > g_annot_close_seq && !g_annot_terminal_latched) {
        if (!g_annot_lines) g_annot_lines = [[NSMutableArray alloc] init];
        if (g_annot_lines.count < 16384u) [g_annot_lines addObject:line];
    }
    pthread_mutex_unlock(&g_annot_mu);
}

@interface HexAnnotStroke : NSObject {
@public
    uint64_t strokeId, t0, t1, liftAt;
    BOOL laser;
    NSRect bbox;
    CALayer *beam; // a laser's own layers over the canvas
    NSMutableArray<NSValue *> *points;
    NSMutableArray<NSNumber *> *dts; // capture-relative ms
}
@end
@implementation HexAnnotStroke
- (instancetype)init {
    self = [super init];
    if (self) { points = [NSMutableArray array]; dts = [NSMutableArray array]; }
    return self;
}
@end

@interface HexAnnotPanel : NSPanel
@property (nonatomic) BOOL allowKey;
@end
@implementation HexAnnotPanel
- (BOOL)canBecomeKeyWindow { return self.allowKey; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

static HexAnnotPanel *annot_make_panel(NSRect frame, NSInteger levelOffset, NSString *title) {
    HexAnnotPanel *p = [[HexAnnotPanel alloc] initWithContentRect:frame
                                                         styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                                                           backing:NSBackingStoreBuffered defer:NO];
    p.releasedWhenClosed = NO;
    p.allowKey = NO;
    p.title = title;
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    p.opaque = NO;
    p.backgroundColor = [NSColor clearColor];
    p.hidesOnDeactivate = NO;
    p.becomesKeyOnlyIfNeeded = YES;
    // Do not set floatingPanel = YES: NSPanel resets level back to NSFloatingWindowLevel (3).
    p.level = hg_capture_overlay_level(levelOffset);
    return p;
}
static void annot_drop_key(HexAnnotPanel *p, HexAnnotPanel *above) {
    if (!p || !p.isKeyWindow) return;
    BOOL vis = p.isVisible;
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    [p orderOut:nil];
    if (vis) [p orderFrontRegardless];
    if (above && above.isVisible) [above orderFrontRegardless];
    [CATransaction commit];
}
static NSScreen *annot_screen_under_mouse(void) {
    NSPoint m = [NSEvent mouseLocation];
    for (NSScreen *s in NSScreen.screens) if (NSMouseInRect(m, s.frame, NO)) return s;
    return [NSScreen mainScreen] ?: NSScreen.screens.firstObject;
}
static NSRect annot_pad(NSRect r, CGFloat d) {
    return NSMakeRect(r.origin.x - d, r.origin.y - d, r.size.width + 2.0 * d, r.size.height + 2.0 * d);
}
static NSRect annot_dot_rect(NSPoint p) { return NSMakeRect(p.x - 5.0, p.y - 5.0, 10.0, 10.0); }
static void annot_bbox_add(NSRect *b, NSPoint p) {
    CGFloat x0 = MIN(b->origin.x, p.x), y0 = MIN(b->origin.y, p.y);
    CGFloat x1 = MAX(NSMaxX(*b), p.x), y1 = MAX(NSMaxY(*b), p.y);
    *b = NSMakeRect(x0, y0, x1 - x0, y1 - y0);
}
static inline double annot_smoothstep(double a, double b, double x) {
    double t = (x - a) / (b - a);
    if (t < 0.0) t = 0.0;
    if (t > 1.0) t = 1.0;
    return t * t * (3.0 - 2.0 * t);
}
// Matches Rust Hex ink.rs: 0.45 * smooth(0, 120, ms) * (1 - smooth(350, 1100, ms)).
static const CGFloat ANNOT_GLOW_PEAK = 0.45;
static const uint64_t ANNOT_GLOW_MS = 1100;
static CGFloat annot_glow_alpha(uint64_t age) {
    if (age >= ANNOT_GLOW_MS) return 0.0;
    double ms = (double)age;
    return (CGFloat)(ANNOT_GLOW_PEAK * annot_smoothstep(0.0, 120.0, ms) * (1.0 - annot_smoothstep(350.0, (double)ANNOT_GLOW_MS, ms)));
}

// ---- Pure smoothing helpers (ported from Rust Hex crates/capture/src/sketch.rs) ----
typedef struct { CGFloat x, y, w; } HexAnnotSample;
typedef struct { CGFloat x, y; uint64_t t; } HexAnnotTimedPt;

static inline CGFloat annot_clampf(CGFloat v, CGFloat lo, CGFloat hi) {
    return v < lo ? lo : (v > hi ? hi : v);
}

// Streamline filter (0.45) + simulated velocity pressure + midpoint quadratic Bezier.
// Returns number of samples written to `out` (at most `out_cap`).
static size_t annot_smooth_ink_points(const CGPoint *pts, size_t n, HexAnnotSample *out, size_t out_cap) {
    if (!pts || n == 0 || !out || out_cap == 0) return 0;
    if (n == 1) {
        out[0] = (HexAnnotSample){ pts[0].x, pts[0].y, 0.85 };
        return 1;
    }
    HexAnnotSample *filt = (HexAnnotSample *)malloc((n + 1) * sizeof(HexAnnotSample));
    if (!filt) return 0;
    size_t fn = 0;
    const CGFloat alpha = 0.45;
    CGFloat pressure = 0.85;
    filt[fn++] = (HexAnnotSample){ pts[0].x, pts[0].y, 0.85 };
    for (size_t i = 1; i < n; i++) {
        HexAnnotSample prev = filt[fn - 1];
        CGFloat nx = prev.x + (pts[i].x - prev.x) * alpha;
        CGFloat ny = prev.y + (pts[i].y - prev.y) * alpha;
        CGFloat d = hypot(nx - prev.x, ny - prev.y);
        if (d >= 0.5) {
            CGFloat speed = annot_clampf(d / 14.0, 0.0, 1.0);
            CGFloat targetW = 1.08 - 0.36 * speed;
            pressure = pressure + (targetW - pressure) * 0.32;
            filt[fn++] = (HexAnnotSample){ nx, ny, annot_clampf(pressure, 0.65, 1.12) };
        }
    }
    CGPoint last = pts[n - 1];
    HexAnnotSample prev = filt[fn - 1];
    if (hypot(last.x - prev.x, last.y - prev.y) >= 0.5) {
        filt[fn++] = (HexAnnotSample){ last.x, last.y, annot_clampf(pressure, 0.65, 1.12) };
    } else {
        filt[fn - 1].x = last.x;
        filt[fn - 1].y = last.y;
    }
    size_t on = 0;
    if (fn <= 2) {
        for (size_t i = 0; i < fn && on < out_cap; i++) out[on++] = filt[i];
        free(filt);
        return on;
    }
    out[on++] = filt[0];
    for (size_t i = 1; i + 1 < fn && on < out_cap; i++) {
        HexAnnotSample p0 = filt[i - 1], ctrl = filt[i], p2 = filt[i + 1];
        HexAnnotSample a = { (p0.x + ctrl.x) * 0.5, (p0.y + ctrl.y) * 0.5, (p0.w + ctrl.w) * 0.5 };
        HexAnnotSample b = (i + 2 == fn)
            ? p2
            : (HexAnnotSample){ (ctrl.x + p2.x) * 0.5, (ctrl.y + p2.y) * 0.5, (ctrl.w + p2.w) * 0.5 };
        CGFloat span = hypot(ctrl.x - a.x, ctrl.y - a.y) + hypot(b.x - ctrl.x, b.y - ctrl.y);
        int steps = (int)annot_clampf(ceil(span / 3.0), 2.0, 8.0);
        for (int s = 0; s < steps && on < out_cap; s++) {
            CGFloat u = (CGFloat)s / (CGFloat)steps;
            CGFloat inv = 1.0 - u;
            out[on++] = (HexAnnotSample){
                inv * inv * a.x + 2.0 * inv * u * ctrl.x + u * u * b.x,
                inv * inv * a.y + 2.0 * inv * u * ctrl.y + u * u * b.y,
                inv * inv * a.w + 2.0 * inv * u * ctrl.w + u * u * b.w,
            };
        }
    }
    if (on < out_cap) out[on++] = filt[fn - 1];
    free(filt);
    return on;
}

// Extracts [now_ms - tail_ms, now_ms] with linearly interpolated cutoff vertex.
static size_t annot_slice_laser_window(const HexAnnotTimedPt *pts, size_t n, uint64_t now_ms,
                                       uint64_t tail_ms, HexAnnotSample *out, size_t out_cap) {
    if (!pts || n == 0 || tail_ms == 0 || !out || out_cap == 0) return 0;
    uint64_t cutoff = now_ms > tail_ms ? (now_ms - tail_ms) : 0;
    size_t on = 0;
    for (size_t i = 0; i < n && on < out_cap; i++) {
        uint64_t t = pts[i].t;
        if (t > now_ms + 50) break;
        if (t < cutoff) {
            if (i + 1 < n && pts[i + 1].t >= cutoff && pts[i + 1].t > t) {
                CGFloat frac = annot_clampf((CGFloat)(cutoff - t) / (CGFloat)(pts[i + 1].t - t), 0.0, 1.0);
                out[on++] = (HexAnnotSample){
                    pts[i].x + (pts[i + 1].x - pts[i].x) * frac,
                    pts[i].y + (pts[i + 1].y - pts[i].y) * frac,
                    0.0,
                };
            }
            continue;
        }
        uint64_t age = now_ms > t ? (now_ms - t) : 0;
        CGFloat life = annot_clampf(1.0 - (CGFloat)age / (CGFloat)tail_ms, 0.0, 1.0);
        out[on++] = (HexAnnotSample){ pts[i].x, pts[i].y, life };
    }
    return on;
}

// Streamline (0.47) + midpoint quadratic B-spline + arc-length taper * time-decay smoothstep.
static size_t annot_smooth_laser_points(const HexAnnotSample *pts, size_t n, HexAnnotSample *out, size_t out_cap) {
    if (!pts || n == 0 || !out || out_cap == 0) return 0;
    if (n == 1) { out[0] = pts[0]; return 1; }
    HexAnnotSample *filt = (HexAnnotSample *)malloc((n + 2) * sizeof(HexAnnotSample));
    if (!filt) return 0;
    size_t fn = 0;
    filt[fn++] = pts[0];
    for (size_t i = 1; i < n; i++) {
        HexAnnotSample prev = filt[fn - 1];
        CGFloat nx = prev.x + (pts[i].x - prev.x) * 0.47;
        CGFloat ny = prev.y + (pts[i].y - prev.y) * 0.47;
        if (hypot(nx - prev.x, ny - prev.y) >= 0.4) {
            filt[fn++] = (HexAnnotSample){ nx, ny, pts[i].w };
        }
    }
    HexAnnotSample last = pts[n - 1], prev = filt[fn - 1];
    if (hypot(last.x - prev.x, last.y - prev.y) >= 0.4) {
        filt[fn++] = (HexAnnotSample){ prev.x + (last.x - prev.x) * 0.65, prev.y + (last.y - prev.y) * 0.65, last.w };
        filt[fn++] = last;
    } else {
        filt[fn - 1] = last;
    }
    size_t on = 0;
    if (fn == 2) {
        int steps = (int)annot_clampf(ceil(hypot(filt[1].x - filt[0].x, filt[1].y - filt[0].y) / 2.5), 2.0, 16.0);
        for (int s = 0; s <= steps && on < out_cap; s++) {
            CGFloat t = (CGFloat)s / (CGFloat)steps;
            out[on++] = (HexAnnotSample){
                filt[0].x + (filt[1].x - filt[0].x) * t,
                filt[0].y + (filt[1].y - filt[0].y) * t,
                filt[0].w + (filt[1].w - filt[0].w) * t,
            };
        }
    } else {
        HexAnnotSample m0 = { (filt[0].x + filt[1].x) * 0.5, (filt[0].y + filt[1].y) * 0.5, (filt[0].w + filt[1].w) * 0.5 };
        int s0 = (int)annot_clampf(ceil(hypot(m0.x - filt[0].x, m0.y - filt[0].y) / 2.5), 2.0, 8.0);
        for (int s = 0; s < s0 && on < out_cap; s++) {
            CGFloat t = (CGFloat)s / (CGFloat)s0;
            out[on++] = (HexAnnotSample){
                filt[0].x + (m0.x - filt[0].x) * t,
                filt[0].y + (m0.y - filt[0].y) * t,
                filt[0].w + (m0.w - filt[0].w) * t,
            };
        }
        for (size_t i = 1; i + 1 < fn && on < out_cap; i++) {
            HexAnnotSample p0 = filt[i - 1], ctrl = filt[i], p2 = filt[i + 1];
            HexAnnotSample a = { (p0.x + ctrl.x) * 0.5, (p0.y + ctrl.y) * 0.5, (p0.w + ctrl.w) * 0.5 };
            HexAnnotSample b = (i + 2 == fn)
                ? p2
                : (HexAnnotSample){ (ctrl.x + p2.x) * 0.5, (ctrl.y + p2.y) * 0.5, (ctrl.w + p2.w) * 0.5 };
            CGFloat span = hypot(ctrl.x - a.x, ctrl.y - a.y) + hypot(b.x - ctrl.x, b.y - ctrl.y);
            int steps = (int)annot_clampf(ceil(span / 2.2), 3.0, 14.0);
            for (int s = 0; s < steps && on < out_cap; s++) {
                CGFloat u = (CGFloat)s / (CGFloat)steps;
                CGFloat inv = 1.0 - u;
                out[on++] = (HexAnnotSample){
                    inv * inv * a.x + 2.0 * inv * u * ctrl.x + u * u * b.x,
                    inv * inv * a.y + 2.0 * inv * u * ctrl.y + u * u * b.y,
                    inv * inv * a.w + 2.0 * inv * u * ctrl.w + u * u * b.w,
                };
            }
        }
        if (on < out_cap) out[on++] = filt[fn - 1];
    }
    free(filt);
    if (on < 2) return on;
    CGFloat totalLen = 0.0;
    for (size_t i = 1; i < on; i++) totalLen += hypot(out[i].x - out[i - 1].x, out[i].y - out[i - 1].y);
    CGFloat taperDist = annot_clampf(totalLen, 16.0, 140.0);
    CGFloat acc = 0.0;
    for (size_t i = 0; i < on; i++) {
        if (i > 0) acc += hypot(out[i].x - out[i - 1].x, out[i].y - out[i - 1].y);
        CGFloat u = annot_clampf(acc / taperDist, 0.0, 1.0);
        CGFloat arcTaper = u * (2.0 - u);
        CGFloat life = annot_clampf(out[i].w, 0.0, 1.0);
        CGFloat timeTaper = life * life * (3.0 - 2.0 * life);
        out[i].w = annot_clampf(arcTaper * timeTaper, 0.0, 1.0);
    }
    return on;
}

// ---- Canvas drawing ----
// Full-screen edge glow: 20 pt wide #ff3b30 perimeter stroke blurred 14 pt (ink.rs:659).
// `blur` is in the context's base space, so a bitmap scaled up for Retina needs it scaled too.
static void annot_draw_glow(CGContextRef ctx, NSRect bounds, CGFloat a, CGFloat blur) {
    if (a <= 0.002 || bounds.size.width <= 0.0 || bounds.size.height <= 0.0) return;
    CGRect cr = NSRectToCGRect(bounds);
    // Stroke strictly outside the clipped rect with a zero-offset shadow so the
    // glow stays centered on all four edges regardless of CTM / Retina scale
    // (CGContextSetShadowWithColor interprets non-zero offsets in base space).
    CGFloat w = (CGFloat)HEX_ANNOT_GLOW_WIDTH;
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx, cr);
    CGContextSetShadowWithColor(ctx, CGSizeZero, blur, hg_rgba(AC_INK, MIN(1.0, a * 1.6)).CGColor);
    CGContextSetStrokeColorWithColor(ctx, hg_rgba(AC_INK, 1.0).CGColor);
    CGContextSetLineWidth(ctx, w);
    CGContextSetLineJoin(ctx, kCGLineJoinMiter);
    CGContextStrokeRect(ctx, CGRectInset(cr, -w * 0.5, -w * 0.5));
    CGContextRestoreGState(ctx);
}
// Every edge glows evenly along its length, so one small tile holds all there is to see: corners whole,
// and a middle to stretch.
static const CGFloat ANNOT_GLOW_TILE = 81.0;
static CGImageRef annot_glow_tile(CGFloat scale) CF_RETURNS_RETAINED {
    size_t n = (size_t)lround(ANNOT_GLOW_TILE * scale);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, n, n, 8, 0, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (!ctx) return NULL;
    CGContextScaleCTM(ctx, scale, scale);
    annot_draw_glow(ctx, NSMakeRect(0.0, 0.0, ANNOT_GLOW_TILE, ANNOT_GLOW_TILE), ANNOT_GLOW_PEAK, HEX_ANNOT_GLOW_BLUR * scale);
    CGImageRef img = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return img;
}
// The glow lasts through the capsule's entrance, and blurring the edges of a Retina screen takes longer than
// a frame. So it is blurred once, and Core Animation fades it.
static CALayer *annot_glow_layer(NSRect bounds, CGFloat scale) {
    CALayer *l = [CALayer layer];
    l.frame = NSRectToCGRect(bounds);
    l.contents = (__bridge_transfer id)annot_glow_tile(scale);
    l.contentsScale = scale;
    l.contentsCenter = CGRectMake(0.5, 0.5, 0.0, 0.0);
    l.opacity = 0.0f;
    CAKeyframeAnimation *fade = [CAKeyframeAnimation animationWithKeyPath:@"opacity"];
    NSMutableArray<NSNumber *> *v = [NSMutableArray array];
    for (uint64_t i = 0; i <= 44; i++) [v addObject:@(annot_glow_alpha(ANNOT_GLOW_MS * i / 44) / ANNOT_GLOW_PEAK)];
    fade.values = v;
    fade.duration = (double)ANNOT_GLOW_MS / 1000.0;
    [l addAnimation:fade forKey:@"fade"];
    return l;
}

static void annot_draw_ink(CGContextRef ctx, HexAnnotStroke *s, CGFloat alpha) {
    NSUInteger n = s->points.count;
    if (n == 0 || alpha <= 0.003) return;
    CGPoint *raw = (CGPoint *)malloc(n * sizeof(CGPoint));
    if (!raw) return;
    for (NSUInteger i = 0; i < n; i++) raw[i] = NSPointToCGPoint(s->points[i].pointValue);
    size_t cap = n * 8 + 4;
    HexAnnotSample *sm = (HexAnnotSample *)malloc(cap * sizeof(HexAnnotSample));
    if (!sm) { free(raw); return; }
    size_t sn = annot_smooth_ink_points(raw, (size_t)n, sm, cap);
    free(raw);
    if (sn == 0) { free(sm); return; }

    const CGFloat baseW = (CGFloat)HEX_ANNOT_INK_WIDTH;
    CGContextSaveGState(ctx);
    CGContextSetAlpha(ctx, alpha);
    CGContextBeginTransparencyLayerWithRect(ctx, NSRectToCGRect(annot_pad(s->bbox, baseW * 2.5)), NULL);
    CGColorRef ink = hg_rgba(AC_INK, 1.0).CGColor;
    if (sn == 1) {
        CGFloat d = baseW * annot_clampf(sm[0].w, 0.55, 1.15);
        CGContextSetFillColorWithColor(ctx, ink);
        CGContextFillEllipseInRect(ctx, CGRectMake(sm[0].x - d * 0.5, sm[0].y - d * 0.5, d, d));
    } else {
        CGContextSetStrokeColorWithColor(ctx, ink);
        CGContextSetLineCap(ctx, kCGLineCapRound);
        for (size_t i = 0; i + 1 < sn; i++) {
            CGFloat w0 = baseW * annot_clampf(sm[i].w, 0.55, 1.15);
            CGFloat w1 = baseW * annot_clampf(sm[i + 1].w, 0.55, 1.15);
            CGContextSetLineWidth(ctx, (w0 + w1) * 0.5);
            CGContextBeginPath(ctx);
            CGContextMoveToPoint(ctx, sm[i].x, sm[i].y);
            CGContextAddLineToPoint(ctx, sm[i + 1].x, sm[i + 1].y);
            CGContextStrokePath(ctx);
        }
    }
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);
    free(sm);
}

// ---- Laser: shapes the window server draws. Only their outlines change from frame to frame, so a sweep across
// a 5K screen costs this thread what a short one does. ----
// Drops samples that a straight run doesn't need: a fast sweep is mostly straight, and comes in 3 pt steps.
static size_t annot_thin_samples(HexAnnotSample *sm, size_t n) {
    if (n < 3) return n;
    size_t m = 1;
    for (size_t i = 1; i + 1 < n; i++) {
        HexAnnotSample a = sm[m - 1], b = sm[i], c = sm[i + 1];
        CGFloat ax = b.x - a.x, ay = b.y - a.y, bx = c.x - b.x, by = c.y - b.y, run = hypot(ax, ay);
        BOOL bends = ax * bx + ay * by < 0.9994 * run * hypot(bx, by); // by 2 degrees
        if (bends || run > 24.0 || fabs(b.w - a.w) > 0.04) sm[m++] = b;
    }
    sm[m++] = sm[n - 1];
    return m;
}
// Each part of the beam as a radius around its line, for a tail that is `w` alive there. The glow is a few faint
// shapes, one inside the other: a blur would have to be taken over all of the screen the tail spans.
enum { ANNOT_BEAM_GLOW = 8, ANNOT_BEAM_BODY = ANNOT_BEAM_GLOW, ANNOT_BEAM_CORE, ANNOT_BEAM_PARTS };
static const CGFloat ANNOT_BEAM_REACH = 12.0;
static CGFloat annot_beam_radius(int part, CGFloat w) {
    if (part == ANNOT_BEAM_CORE) return 0.9 * pow(w, 0.82);
    if (part == ANNOT_BEAM_BODY) return 2.45 * pow(w, 0.68);
    return (ANNOT_BEAM_REACH - 1.2 * part) * (0.28 + 0.72 * w) * MIN(1.0, w * 12.0);
}
// The outline of one part. Its pieces share an edge where they meet, a disc rounds off both ends and every turn
// too sharp for that, and all of them wind the same way: two that didn't would cancel out where the line crosses
// itself.
static CGPathRef annot_beam_path(const HexAnnotSample *sm, size_t sn, int part) CF_RETURNS_RETAINED {
    CGMutablePathRef p = CGPathCreateMutable();
    CGFloat px = 0.0, py = 0.0; // which way the last piece ran
    CGPoint a = CGPointZero, b = CGPointZero;
    for (size_t i = 0; i < sn; i++) {
        BOOL last = i + 1 == sn;
        CGFloat x = sm[i].x, y = sm[i].y, r = annot_beam_radius(part, annot_clampf(sm[i].w, 0.0, 1.0));
        CGFloat dx = last ? px : sm[i + 1].x - x, dy = last ? py : sm[i + 1].y - y, d = hypot(dx, dy);
        dx = d > 1e-6 ? dx / d : px;
        dy = d > 1e-6 ? dy / d : py;
        CGFloat nx = -(dy + py), ny = dx + px, n = hypot(nx, ny), k = n > 1e-6 ? r / n : 0.0;
        CGPoint a1 = { x + nx * k, y + ny * k }, b1 = { x - nx * k, y - ny * k };
        if (i > 0) {
            BOOL back = (b1.x - a.x) * (b.y - a1.y) - (b1.y - a.y) * (b.x - a1.x) < 0.0;
            CGPathAddLines(p, NULL, (const CGPoint[]){ a, back ? b : a1, b1, back ? a1 : b }, 4);
            CGPathCloseSubpath(p);
        }
        if (r > 0.01 && (i == 0 || last || dx * px + dy * py < 0.9)) {
            CGPathMoveToPoint(p, NULL, x + r, y);
            CGPathAddArc(p, NULL, x, y, r, 0.0, 2.0 * M_PI, false);
            CGPathCloseSubpath(p);
        }
        a = a1; b = b1; px = dx; py = dy;
    }
    return p;
}
// A soft glow, a ruby body (#ff2930) and a white-hot core (#fff7f7), outermost first.
static CALayer *annot_beam_layer(void) {
    CALayer *beam = hg_still([CALayer layer]);
    CGFloat lit = 0.0;
    for (int k = 0; k < ANNOT_BEAM_PARTS; k++) {
        CAShapeLayer *l = hg_still([CAShapeLayer layer]);
        CGFloat u = (CGFloat)(k + 1) / ANNOT_BEAM_GLOW, to = 0.50 * u * u * (3.0 - 2.0 * u);
        l.fillColor = (k == ANNOT_BEAM_CORE   ? hg_rgba(AC_LASER_HOT, 0.95)
                       : k == ANNOT_BEAM_BODY ? hg_rgba(AC_LASER, 0.88)
                                              : hg_rgba(AC_LASER, (to - lit) / (1.0 - lit))).CGColor;
        lit = to;
        [beam addSublayer:l];
    }
    return beam;
}
// Puts the beam where it is at `relNowMs`: along the last 420 ms of its stroke.
static void annot_beam_aim(CALayer *beam, HexAnnotStroke *s, uint64_t relNowMs) {
    NSUInteger n = s->points.count;
    HexAnnotTimedPt *tp = (HexAnnotTimedPt *)malloc((n + 1) * sizeof(HexAnnotTimedPt));
    HexAnnotSample *win = (HexAnnotSample *)malloc((n + 2) * sizeof(HexAnnotSample)), *sm = NULL;
    size_t sn = 0;
    if (tp && win) {
        for (NSUInteger i = 0; i < n; i++) {
            NSPoint p = s->points[i].pointValue;
            tp[i] = (HexAnnotTimedPt){ p.x, p.y, s->dts[i].unsignedLongLongValue };
        }
        size_t wn = annot_slice_laser_window(tp, (size_t)n, relNowMs, HEX_ANNOT_LASER_TAIL_MS, win, n + 2), cap = wn * 14 + 24;
        sm = wn > 1 ? (HexAnnotSample *)malloc(cap * sizeof(HexAnnotSample)) : NULL;
        if (sm) sn = annot_thin_samples(sm, annot_smooth_laser_points(win, wn, sm, cap));
    }
    int k = 0;
    for (CAShapeLayer *l in beam.sublayers) {
        CGPathRef p = sn > 1 ? annot_beam_path(sm, sn, k) : NULL;
        l.path = p;
        CGPathRelease(p);
        k++;
    }
    free(tp);
    free(win);
    free(sm);
}
// Crisp flat 4 pt #ff3b30 pointer dot (no halo), matching Rust Hex ink.rs:710.
static void annot_draw_pointer(NSPoint p) {
    const CGFloat d = (CGFloat)HEX_ANNOT_POINTER_DOT_D;
    [hg_rgba(AC_INK, 1.0) setFill];
    [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(p.x - d * 0.5, p.y - d * 0.5, d, d)] fill];
}

// Custom 32x32 pt pen cursor matching Rust Hex's annotate-pen-cursor@2x.png (hotspot 3.5, 28.5).
static NSCursor *annot_pen_cursor(void) {
    static NSCursor *cur = nil;
    if (cur) return cur;
    NSImage *img = [NSImage imageWithSize:NSMakeSize(32.0, 32.0) flipped:YES drawingHandler:^BOOL(NSRect r) {
        (void)r;
        // Diagonal marker barrel from (6.8, 25.2) to (26.4, 5.6), rounded cap, red conical nib to (3.5, 28.5).
        const CGFloat ux = 0.70710678, uy = -0.70710678; // unit vector tip -> tail
        const CGFloat nx = -uy, ny = ux;                 // perpendicular
        const CGFloat hw = 3.1;                          // barrel half-width
        NSPoint tip = NSMakePoint(3.5, 28.5);
        NSPoint collar = NSMakePoint(7.2, 24.8);
        NSPoint tail = NSMakePoint(26.2, 5.8);
        NSPoint cL = NSMakePoint(collar.x + nx * hw, collar.y + ny * hw);
        NSPoint cR = NSMakePoint(collar.x - nx * hw, collar.y - ny * hw);
        NSPoint tL = NSMakePoint(tail.x + nx * hw, tail.y + ny * hw);
        NSPoint tR = NSMakePoint(tail.x - nx * hw, tail.y - ny * hw);

        NSBezierPath *outline = [NSBezierPath bezierPath];
        [outline moveToPoint:tip];
        [outline lineToPoint:cL];
        [outline lineToPoint:tL];
        [outline appendBezierPathWithArcWithCenter:tail radius:hw startAngle:45.0 endAngle:-135.0 clockwise:YES];
        [outline lineToPoint:cR];
        [outline closePath];
        outline.lineJoinStyle = NSLineJoinStyleRound;
        outline.lineWidth = 2.2;
        [[NSColor colorWithSRGBRed:1 green:1 blue:1 alpha:0.95] setStroke];
        [outline stroke];

        // Dark charcoal barrel.
        NSBezierPath *barrel = [NSBezierPath bezierPath];
        [barrel moveToPoint:cL];
        [barrel lineToPoint:tL];
        [barrel appendBezierPathWithArcWithCenter:tail radius:hw startAngle:45.0 endAngle:-135.0 clockwise:YES];
        [barrel lineToPoint:tR];
        [barrel lineToPoint:cR];
        [barrel closePath];
        [hg_rgba(0x161618, 1.0) setFill];
        [barrel fill];

        // Red conical nib (#ff3b30).
        NSBezierPath *nib = [NSBezierPath bezierPath];
        [nib moveToPoint:tip];
        [nib lineToPoint:cL];
        [nib lineToPoint:cR];
        [nib closePath];
        nib.lineJoinStyle = NSLineJoinStyleRound;
        [hg_rgba(AC_INK, 1.0) setFill];
        [nib fill];
        return YES;
    }];
    cur = [[NSCursor alloc] initWithImage:img hotSpot:NSMakePoint(3.5, 28.5)];
    return cur;
}

@interface HexAnnotCanvasView : NSView {
    NSTrackingArea *track;
}
@property (nonatomic, weak) HexAnnotController *ctrl;
@end

// What Shift, Option, pen mode and the draw shortcut add up to. The pointer draws by this and the draw
// button shows it, so the two can't disagree. `waitShiftUp` ignores a Shift that is part of typing or
// of the shortcut that started the recording.
static AcPenState annot_pen_state(CGEventFlags f, BOOL penToggle, BOOL holdDraw, BOOL waitShiftUp, BOOL stroking, BOOL strokeLaser) {
    BOOL chord = (f & (kCGEventFlagMaskCommand | kCGEventFlagMaskControl)) != 0, option = (f & kCGEventFlagMaskAlternate) != 0;
    AcPenState s = { .locked = penToggle, .stroking = stroking };
    s.held = holdDraw || ((f & kCGEventFlagMaskShift) != 0 && !chord && !waitShiftUp);
    s.laser = stroking ? strokeLaser : (option && !holdDraw && (s.locked || s.held));
    return s;
}

// The pointer holds a countdown once it has moved on the capsule. One that starts under a pointer at rest,
// such as the one that just clicked Send, runs: nobody is reading it yet.
static BOOL annot_holds(BOOL inside, BOOL held, NSPoint rest, NSPoint at) {
    return inside && (held || hypot(at.x - rest.x, at.y - rest.y) > 2.0);
}

// Show the pen cursor only while mouse drawing is active over the capture rect and no window covers it.
static BOOL annot_wants_pen_cursor(BOOL mouseDrawing, BOOL inTarget, BOOL covered) {
    return mouseDrawing && inTarget && !covered;
}

// True when another visible, mouse-accepting window sits above `canvasWin` at screen point `loc`.
// `orderedWinNums` (front-to-back) resolves same-level ties and windows owned by other apps.
static BOOL annot_canvas_covered(NSWindow *canvasWin, NSPoint loc, NSArray<NSWindow *> *appWindows,
                                 NSInteger hitWinNum, NSArray<NSNumber *> *orderedWinNums) {
    if (!canvasWin) return NO;
    NSInteger canvasNum = canvasWin.windowNumber;
    for (NSWindow *w in appWindows) {
        if (w == canvasWin || !w.isVisible || w.ignoresMouseEvents || w.alphaValue <= 0.0) continue;
        if (!NSPointInRect(loc, w.frame)) continue;
        if (w.level > canvasWin.level) return YES;
        if (w.level == canvasWin.level && orderedWinNums && canvasNum > 0 && w.windowNumber > 0) {
            NSUInteger wi = [orderedWinNums indexOfObject:@(w.windowNumber)];
            NSUInteger ci = [orderedWinNums indexOfObject:@(canvasNum)];
            if (wi != NSNotFound && ci != NSNotFound && wi < ci) return YES;
        }
    }
    if (orderedWinNums && canvasNum > 0 && hitWinNum > 0 && hitWinNum != canvasNum) {
        NSUInteger hi = [orderedWinNums indexOfObject:@(hitWinNum)];
        NSUInteger ci = [orderedWinNums indexOfObject:@(canvasNum)];
        if (hi != NSNotFound && ci != NSNotFound && hi < ci) return YES;
    }
    return NO;
}
static BOOL annot_canvas_covered_at(NSWindow *canvasWin, NSPoint loc) {
    NSArray<NSWindow *> *wins = NSApp.windows;
    if (annot_canvas_covered(canvasWin, loc, wins, 0, nil)) return YES;
    NSInteger canvasNum = canvasWin ? canvasWin.windowNumber : 0;
    if (canvasNum <= 0) return NO;
    NSInteger hit = [NSWindow windowNumberAtPoint:loc belowWindowWithWindowNumber:0];
    if (hit <= 0 || hit == canvasNum) return NO;
    NSArray<NSNumber *> *order = [NSWindow windowNumbersWithOptions:NSWindowNumberListAllApplications];
    return annot_canvas_covered(canvasWin, loc, wins, hit, order);
}

// The display link retains its target; this keeps it from retaining the controller.
@interface HexAnnotLink : NSObject
@property (nonatomic, weak) HexAnnotController *ctrl;
- (void)tick:(CADisplayLink *)link;
@end

@interface HexAnnotController : NSObject {
@public
    uint64_t openSeq, capStart, openedAt;
    BOOL recActive, canvasOnly, passthrough, hideFromRec, penToggle, holdDraw, waitShiftUp, stopRequested;
    BOOL ptrArmed, ptrLaser, ptrIn, ptrHasAnchor, activeFromPtr, haveElapsed, penCursorSet;
    BOOL held, localProcessing, dismissing, dropRoom, thumbGone;
    NSPoint ptrAnchor, ptrPos, restAt;
    NSScreen *screen;
    NSRect screenFrame, targetRect;
    long long targetFW, targetFH;
    HexAnnotPanel *canvasPanel, *capsulePanel, *keyPanel;
    NSRect placed;                // the capsule panel's frame as last set here; any other origin is a drag
    CGFloat anchorX, anchorTop;   // where the pill's top centre belongs on screen
    HexAnnotCanvasView *canvas;
    HexAnnotCapsuleView *capView;
    NSMutableArray<HexAnnotStroke *> *strokes;
    HexAnnotStroke *active;
    uint64_t resShownAt, hoverLeftAt, confirmAt, copiedUntil, turnAt, deadlineAt; // turnAt: last began to appear or leave
    uint64_t undoLimit;           // however long the pointer rests on the capsule, Undo is over by then
    NSString *thumbPathCur;
    CADisplayLink *link;
    int pace;
    NSTimer *deadline;
    HexAnnotController *selfHold;
    id localMon, globalMon, escLocal, escGlobal, mouseLocal, mouseGlobal;
}
- (BOOL)mouseDrawing;
- (CGFloat)alphaFor:(HexAnnotStroke *)s now:(uint64_t)now;
- (void)canvasDown:(NSPoint)p laser:(BOOL)laser;
- (void)canvasDrag:(NSPoint)p;
- (void)canvasUp:(NSPoint)p;
- (BOOL)openRectX:(double)x y:(double)y w:(double)w h:(double)h flags:(uint64_t)flags from:(HexAnnotController *)old;
- (BOOL)openCapsuleOnly;
- (void)installRecordingMonitors;
- (void)removeRecordingMonitors;
- (void)installEscMonitors;
- (void)closeDropIfOutside;
- (void)removeEscMonitors;
- (BOOL)handleEvent:(NSEvent *)e global:(BOOL)global;
- (BOOL)handleEsc;
- (NSPoint)pointerLocation;
- (void)setPenCursor:(BOOL)on force:(BOOL)force;
- (void)syncCursorAt:(NSPoint)p covered:(BOOL)covered force:(BOOL)force;
- (void)syncCursor:(BOOL)force;
- (void)applyMouseMode;
- (void)setPen:(BOOL)on notify:(BOOL)notify;
- (void)setHoldDraw:(BOOL)on;
- (NSPoint)canvasPoint:(NSPoint)loc;
- (void)updatePointerDraw;
- (void)pointerMoved;
- (void)emitPassthroughClick;
- (void)normPoint:(NSPoint)p x:(long long *)ox y:(long long *)oy;
- (NSString *)serializeStroke:(HexAnnotStroke *)s;
- (void)beginStrokeAt:(NSPoint)p fromPointer:(BOOL)fromPtr laser:(BOOL)laser;
- (void)addPoint:(NSPoint)p;
- (void)endStroke;
@end

@interface HexAnnotController (Capsule) <HexAnnotCapsuleHost>
- (void)runFrames;
- (void)frameAt:(double)nowSec;
- (BOOL)tickCanvas:(uint64_t)now;
- (void)shine:(HexAnnotStroke *)s at:(uint64_t)relNow;
- (void)wipe;
- (void)armDeadline;
- (void)runDeadlines:(uint64_t)now;
- (void)buildCapsule;
- (NSScreen *)home;
- (void)adoptCapsuleFrom:(HexAnnotController *)o;
- (void)relayoutCapsule:(BOOL)animate;
- (void)placePanel:(BOOL)animate;
- (void)installPointerMonitors;
- (BOOL)overCapsule;
- (void)syncPointer;
- (void)hold:(BOOL)on;
- (void)holdUndo:(BOOL)on at:(uint64_t)now;
- (void)syncPen;
- (void)applyElapsed:(uint64_t)ms mic:(float)mic;
- (void)sendSessionOrigIndex:(uint64_t)origIdx remember:(BOOL)remember;
- (BOOL)handlePickerKey:(NSEvent *)e;
- (void)setDropOpen:(BOOL)open animate:(BOOL)anim;
- (void)stopRecordingParts;
- (void)showResultKind:(NSInteger)kind title:(NSString *)title detail:(NSString *)detail thumbPath:(NSString *)thumbPath sessions:(NSString *)tsv;
- (void)showLocalProcessing;
- (void)dismissResult:(BOOL)emit;
- (void)leave;
- (void)finishLeaving;
- (void)teardown;
@end

@implementation HexAnnotCanvasView
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (BOOL)needsPanelToBecomeKey { return NO; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (track) [self removeTrackingArea:track];
    NSTrackingAreaOptions opts = NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved |
        NSTrackingActiveAlways | NSTrackingInVisibleRect;
    track = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:opts owner:self userInfo:nil];
    [self addTrackingArea:track];
}
- (void)resetCursorRects {
    HexAnnotController *c = self.ctrl;
    if (c && [c mouseDrawing]) [self addCursorRect:c->targetRect cursor:annot_pen_cursor()];
}
- (void)mouseEntered:(NSEvent *)e { (void)e; [self.ctrl syncCursor:YES]; }
- (void)mouseMoved:(NSEvent *)e { (void)e; [self.ctrl syncCursor:NO]; }
- (void)mouseExited:(NSEvent *)e { (void)e; [self.ctrl setPenCursor:NO force:NO]; }
- (void)mouseDown:(NSEvent *)e {
    BOOL laser = (e.modifierFlags & NSEventModifierFlagOption) != 0;
    [self.ctrl canvasDown:[self convertPoint:e.locationInWindow fromView:nil] laser:laser];
}
- (void)mouseDragged:(NSEvent *)e { [self.ctrl canvasDrag:[self convertPoint:e.locationInWindow fromView:nil]]; }
- (void)mouseUp:(NSEvent *)e { [self.ctrl canvasUp:[self convertPoint:e.locationInWindow fromView:nil]]; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    HexAnnotController *c = self.ctrl;
    if (!c) return;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    uint64_t now = annot_now_ms();
    for (HexAnnotStroke *s in c->strokes) if (!s->laser) annot_draw_ink(ctx, s, [c alphaFor:s now:now]);
    if (c->active && !c->active->laser) annot_draw_ink(ctx, c->active, 1.0);
    if (c->ptrArmed && c->ptrIn) annot_draw_pointer(c->ptrPos);
}
@end