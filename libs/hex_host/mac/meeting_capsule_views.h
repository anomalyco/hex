// Glass shell, layout, v2 painter (Option A), non-activating panel, and surface view for meeting_capsule_mac.m.
// All states sit on dark glass, even in macOS light mode, and share controls with hex_glass_kit.h.
#ifndef HEX_MEETING_CAPSULE_VIEWS_H
#define HEX_MEETING_CAPSULE_VIEWS_H

#import "hex_glass_kit.h"
#import "hex_glass_rim.h"
#include "meeting_capsule_motion.h"

static inline NSString *cap_string(const uint8_t *bytes, uint64_t len) {
    if (!bytes || len == 0) return @"";
    NSString *s = [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSUTF8StringEncoding];
    if (!s) s = [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSISOLatin1StringEncoding];
    return s ?: @"";
}

static inline float cap_clamp_level(float level) {
    if (!(level >= 0.0f)) return 0.0f;
    return level > 1.0f ? 1.0f : level;
}

static inline NSString *mb_clock_string(uint64_t secs) {
    unsigned long long h = secs / 3600u;
    unsigned long long m = (secs % 3600u) / 60u;
    unsigned long long s = secs % 60u;
    if (h > 0) return [NSString stringWithFormat:@"%llu:%02llu:%02llu", h, m, s];
    return [NSString stringWithFormat:@"%llu:%02llu", m, s];
}

static inline CGFloat mb_clock_w(uint64_t secs) {
    NSString *sample = secs >= 3600u ? @"0:00:00" : (secs >= 600u ? @"00:00" : @"0:00");
    if (secs >= 36000u) sample = @"00:00:00";
    return ceil(hg_text_w(sample, HG_F_CLOCK));
}

static inline CGFloat mb_head_w(uint64_t secs, BOOL paused, BOOL muted) {
    CGFloat w = mb_clock_w(secs);
    if (paused) return w + 9.0 + hg_text_w(@"Paused", HG_F_BODY);
    w += 10.0 + mb_meter_w();
    if (muted) w += 8.0 + 12.0;
    return w;
}

static inline CGFloat mb_solid_w(NSString *s) {
    return hg_text_w(s, HG_F_STRONG) + 28.0;
}

static inline CGFloat mb_soft_w(NSString *s) {
    return hg_text_w(s, HG_F_BODY) + 26.0;
}

static inline CGFloat mb_group_span(int g, uint64_t flags, uint64_t elapsed_sec, BOOL has_countdown,
                                    NSString *title, NSString *subtitle, NSString *url) {
    BOOL paused = (flags & kCapFlagPaused) != 0;
    BOOL muted = (flags & kCapFlagMuted) != 0;
    switch (g) {
    case MB_OFFER: {
        CGFloat tw = fmin(240.0, hg_text_w(title, HG_F_BODY));
        CGFloat moreW = subtitle.length > 0 ? 36.0 : 0.0;
        return mb_even(46.0 + tw + 16.0 + moreW + mb_solid_w(@"Record") + 5.0 + 30.0 + 7.0);
    }
    case MB_RULES: {
        NSString *from = subtitle.length > 0 ? subtitle : title;
        CGFloat fw = fmin(200.0, hg_text_w(from, HG_F_BODY));
        BOOL canAlways = (flags & kCapFlagOfferCanAlways) != 0;
        CGFloat alwaysW = canAlways ? (6.0 + mb_solid_w(@"Always record")) : 0.0;
        return mb_even(42.0 + fw + 16.0 + mb_soft_w(@"Don\u2019t offer") + alwaysW + 6.0);
    }
    case MB_HEAD:
        return mb_even(2.0 * MB_PAD + mb_head_w(elapsed_sec, paused, muted));
    case MB_CARD:
        return MB_CARD_W;
    case MB_SAVING:
        return mb_even(48.0 + hg_text_w(@"Saving transcript\u2026", HG_F_LEAD));
    case MB_SAVED: {
        NSString *t = title.length > 0 ? title : @"Meeting";
        CGFloat tw = fmin(200.0, hg_text_w(t, HG_F_BODY));
        CGFloat cw = hg_text_w(mb_clock_string(elapsed_sec), HG_F_CLOCK);
        CGFloat pw = mb_solid_w(@"Copy prompt") + 20.0;
        return mb_even(41.0 + tw + 7.0 + cw + 16.0 + pw + 6.0 + 30.0 + 6.0 + 30.0 + 5.0 + 30.0 + 7.0);
    }
    case MB_ENDED: {
        NSString *sub = has_countdown ? @"Stops in 00 s" : @"Still recording";
        CGFloat tw = hg_text_w(@"Call ended", HG_F_BODY);
        CGFloat sw = hg_text_w(sub, HG_F_LEAD);
        return mb_even(42.0 + tw + 7.0 + sw + 16.0 + mb_soft_w(@"Keep recording") + 6.0 + mb_solid_w(@"Stop now") + 6.0);
    }
    case MB_REMIND: {
        CGFloat tw = fmin(200.0, hg_text_w(title, HG_F_BODY));
        CGFloat dw = subtitle.length > 0 ? fmin(120.0, hg_text_w(subtitle, HG_F_LEAD)) : 0.0;
        CGFloat detW = dw > 0.0 ? (7.0 + dw) : 0.0;
        CGFloat joinW = url.length > 0 ? (mb_soft_w(@"Join") + 6.0) : 0.0;
        return mb_even(46.0 + tw + detW + 16.0 + joinW + mb_solid_w(@"Record") + 5.0 + 30.0 + 7.0);
    }
    default:
        return MB_BAR_H;
    }
}

static inline NSSize mb_compute_size(uint64_t kind, BOOL expanded, uint64_t flags, uint64_t elapsed_sec,
                                     BOOL has_countdown, NSString *title, NSString *subtitle, NSString *url) {
    int mode = mb_mode_for_kind(kind, expanded);
    if (mode == MB_HEAD) {
        if (expanded) return NSMakeSize(MB_CARD_W, MB_CARD_H);
        return NSMakeSize(mb_group_span(MB_HEAD, flags, elapsed_sec, NO, title, subtitle, url), MB_REST_H);
    }
    if (mode < 0) return NSMakeSize(MB_BAR_H, MB_REST_H);
    return NSMakeSize(mb_group_span(mode, flags, elapsed_sec, has_countdown, title, subtitle, url), MB_BAR_H);
}

static inline NSPoint cap_corner_origin(uint64_t corner, NSSize size, NSRect vf) {
    BOOL right = (corner == 1 || corner == 3);
    BOOL bottom = (corner >= 2);
    CGFloat x = right ? (NSMaxX(vf) - MB_SCREEN_INSET - size.width) : (NSMinX(vf) + MB_SCREEN_INSET);
    CGFloat y = bottom ? (NSMinY(vf) + MB_SCREEN_INSET) : (NSMaxY(vf) - MB_SCREEN_INSET - size.height);
    return NSMakePoint(round(x), round(y));
}

static inline NSScreen *cap_screen_at(NSPoint mid) {
    NSArray<NSScreen *> *screens = [NSScreen screens];
    for (NSScreen *s in screens) {
        if (NSPointInRect(mid, s.frame)) return s;
    }
    NSScreen *best = nil;
    CGFloat bestD = CGFLOAT_MAX;
    for (NSScreen *s in screens) {
        NSRect f = s.frame;
        CGFloat cx = fmax(NSMinX(f), fmin(NSMaxX(f), mid.x));
        CGFloat cy = fmax(NSMinY(f), fmin(NSMaxY(f), mid.y));
        CGFloat d = (mid.x - cx) * (mid.x - cx) + (mid.y - cy) * (mid.y - cy);
        if (d < bestD) {
            bestD = d;
            best = s;
        }
    }
    return best ?: ([NSScreen mainScreen] ?: screens.firstObject);
}

static inline NSRect cap_pill_in_bounds(NSSize bounds, NSSize pill, uint64_t corner, BOOL snapshot) {
    if (snapshot) return NSMakeRect(0.0, 0.0, bounds.width, bounds.height);
    BOOL right = (corner == 1 || corner == 3);
    BOOL bottom = (corner >= 2);
    CGFloat px = right ? (bounds.width - MB_PAD_X - pill.width) : MB_PAD_X;
    CGFloat py = bottom ? (bounds.height - MB_PAD_BOT - pill.height) : MB_PAD_TOP;
    return NSMakeRect(px, py, pill.width, pill.height);
}

static inline NSRect mb_shell_rect(NSSize bounds, NSSize pill, CGFloat scale, CGFloat rise,
                                   uint64_t corner, BOOL snapshot) {
    NSRect base = cap_pill_in_bounds(bounds, pill, corner, snapshot);
    if (snapshot) return base;
    BOOL right = (corner == 1 || corner == 3);
    BOOL bottom = (corner >= 2);
    CGFloat k = fmax(scale, 0.01);
    CGFloat w = base.size.width * k;
    CGFloat h = base.size.height * k;
    CGFloat x = right ? (NSMaxX(base) - w) : NSMinX(base);
    CGFloat y = bottom ? (NSMaxY(base) - h - rise) : (NSMinY(base) + rise);
    return NSMakeRect(x, y, w, h);
}

static inline NSPoint cap_win_origin_for_pill(NSPoint pillScreenOrigin, NSSize winSize, NSSize pill, uint64_t corner) {
    NSRect pr = cap_pill_in_bounds(winSize, pill, corner, NO);
    return NSMakePoint(pillScreenOrigin.x - pr.origin.x, pillScreenOrigin.y - (winSize.height - NSMaxY(pr)));
}

static inline BOOL mb_in_round(NSPoint p, NSRect r, CGFloat rad) {
    if (!NSPointInRect(p, r)) return NO;
    CGFloat dx = fmax(fmax(NSMinX(r) + rad - p.x, p.x - NSMaxX(r) + rad), 0.0);
    CGFloat dy = fmax(fmax(NSMinY(r) + rad - p.y, p.y - NSMaxY(r) + rad), 0.0);
    return dx * dx + dy * dy <= rad * rad;
}

static inline void mb_draw_ring(CGContextRef ctx, CGFloat cx, CGFloat cy, CGFloat r, CGFloat lw,
                                double left, NSColor *track, NSColor *arc) {
    CGContextSaveGState(ctx);
    CGContextSetLineWidth(ctx, lw);
    CGContextSetStrokeColorWithColor(ctx, track.CGColor);
    CGContextStrokeEllipseInRect(ctx, CGRectMake(cx - r, cy - r, r * 2.0, r * 2.0));
    double on = hg_unit(left);
    if (on > 0.004) {
        CGContextSetLineCap(ctx, kCGLineCapRound);
        CGContextSetStrokeColorWithColor(ctx, arc.CGColor);
        CGContextBeginPath(ctx);
        CGContextAddArc(ctx, cx, cy, r, -M_PI_2 + (1.0 - on) * 2.0 * M_PI, 1.5 * M_PI, 0);
        CGContextStrokePath(ctx);
    }
    CGContextRestoreGState(ctx);
}

static inline void mb_draw_check(CGContextRef ctx, CGFloat cx, CGFloat cy, CGFloat pt, CGFloat t, NSColor *c) {
    hg_draw_symbol_part(ctx, @"checkmark", pt, NSFontWeightSemibold, cx, cy, hg_unit(t), c);
}

static inline void mb_draw_badge(CGContextRef ctx, CGFloat cx, CGFloat cy, double s, BOOL still) {
    CGFloat k = still ? 1.0 : (0.62 + 0.38 * s);
    CGFloat r = 10.0 * k;
    CGContextSetFillColorWithColor(ctx, hg_rgba(HG_GREEN, 0.20).CGColor);
    CGContextFillEllipseInRect(ctx, CGRectMake(cx - r, cy - r, r * 2.0, r * 2.0));
    mb_draw_check(ctx, cx, cy, 10.5, (s - 0.18) / 0.82, hg_rgba(MB_TICK, 1.0));
}

// ---- Panel, display-link proxy, and glass shell ----
@interface HexCapsulePanel : NSPanel
@end
@implementation HexCapsulePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface HexCapLinkProxy : NSObject
@property (nonatomic, weak) id target;
@property (nonatomic, assign) SEL action;
- (void)tick:(id)sender;
@end
@implementation HexCapLinkProxy
- (void)tick:(id)sender {
    id t = _target;
    if (t && _action) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Warc-performSelector-leaks"
        [t performSelector:_action withObject:sender];
#pragma clang diagnostic pop
    }
}
@end

@interface HexMeetGround : NSView
@end
@implementation HexMeetGround
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point {
    (void)point;
    return nil;
}
@end

@class HexCapsuleSurfaceView;
@interface HexMeetInkLayer : CALayer
@property (nonatomic, weak) HexCapsuleSurfaceView *owner;
@end

// Mirrors annot_capsule_shell.h: smoke on glass.content.layer, metalRim.layer under ink,
// borderWidth = 0 when Metal rim is active, clipsToBounds = NO after layoutSubtreeIfNeeded,
// and only win.alphaValue fades when hosted in a window.
@interface HexMeetShell : NSObject {
@public
    HgGlass glass;
    HexMeetInkLayer *ink;
    HexGlassRim *metalRim;
    HexGlassRimState light;
    CGFloat bead, radius, smoke, base;
}
- (instancetype)initWithInk:(HexMeetInkLayer *)inkLayer;
- (void)useGlass:(BOOL)liquidOK on:(NSView *)host;
- (void)moveTo:(NSRect)r scale:(CGFloat)k alpha:(CGFloat)a dpp:(CGFloat)dpp;
@end

@implementation HexMeetShell
- (instancetype)initWithInk:(HexMeetInkLayer *)inkLayer {
    self = [super init];
    if (!self) return nil;
    ink = hg_still(inkLayer);
    ink.opaque = NO;
    ink.masksToBounds = YES;
    ink.needsDisplayOnBoundsChange = YES;
    ink.zPosition = 1.0;
    base = 0.80;
    smoke = -1.0;
    return self;
}
- (void)useGlass:(BOOL)liquidOK on:(NSView *)host {
    if (glass.view) return;
    HexMeetGround *ground = [[HexMeetGround alloc] initWithFrame:NSZeroRect];
    glass = hg_glass_make(liquidOK, HG_CLEAR, HG_TINT_PILL, YES, ground);
    hg_still(ground.layer);
    base = glass.liquid ? 0.0 : HG_TINT_BLUR;
    if (!glass.liquid) {
        ground.layer.backgroundColor = nil;
    }
    metalRim = [HexGlassRim make];
    if (metalRim) {
        ground.layer.borderWidth = 0.0;
        [ground.layer addSublayer:metalRim.layer];
        ink.backgroundColor = nil;
        smoke = -1.0;
    }
    [ground.layer addSublayer:ink];
    glass.view.hidden = YES;
    radius = 0.0;
    [host addSubview:glass.view];
}
- (void)moveTo:(NSRect)r scale:(CGFloat)k alpha:(CGFloat)a dpp:(CGFloat)dpp {
    k = fmax(k, 0.01);
    CGFloat w = r.size.width;
    CGFloat h = r.size.height;
    CGFloat tight = fmin(w, h) * 0.5;
    CGFloat rad = fmin(MB_R * k, tight);
    rad += (fmin((CGFloat)AC_DROP_R * k, tight) - rad) * (CGFloat)hg_unit(bead);
    NSView *v = glass.view;
    NSWindow *win = v.window;
    if (win) {
        if (fabs(win.alphaValue - a) > 0.0005 || (a <= 0.0) != (win.alphaValue <= 0.0) || (a >= 1.0) != (win.alphaValue >= 1.0)) {
            win.alphaValue = a;
        }
        a = 1.0;
    }
    BOOL off = a <= 0.004 || w < 2.0 || h < 2.0;
    radius = rad;
    if (v) {
        hg_glass_place(&glass, r, rad);
        if (glass.liquid) [v layoutSubtreeIfNeeded];
        if (metalRim && glass.content.clipsToBounds) glass.content.clipsToBounds = NO;
        if (v.alphaValue != a) v.alphaValue = a;
        if (v.hidden != off) v.hidden = off;
    }
    if (ink.contentsScale != dpp) ink.contentsScale = dpp;
    CGRect inRect = CGRectMake(0.0, 0.0, w, h);
    if (!CGRectEqualToRect(ink.frame, inRect)) ink.frame = inRect;
    BOOL pill = rad * 2.0 >= fmin(w, h) - 1.0;
    ink.cornerRadius = rad;
    ink.cornerCurve = (pill || !glass.liquid) ? kCACornerCurveCircular : kCACornerCurveContinuous;
    CGFloat tint = base + (1.0 - base) * MB_DEEP_TINT * hg_ease((h / k - MB_BAR_H) / 160.0);
    CALayer *under = metalRim ? glass.content.layer : ink;
    if (tint != smoke) {
        under.backgroundColor = hg_rgba(HG_SMOKE, tint).CGColor;
        smoke = tint;
    }
    light.width = (float)w;
    light.height = (float)h;
    light.radius = (float)rad;
    light.dpp = (float)dpp;
    light.reach_from = MB_REACH_FROM;
    light.reach_to = MB_REACH_TO;
    if (off || !win) [metalRim hide];
    else [metalRim show:light at:CGPointZero];
}
@end

// ---- Surface view ----
typedef struct {
    CGRect rect;
    uint32_t tag;
} CapHit;

@protocol HexCapsuleSurfaceDelegate <NSObject>
- (void)capsuleSurfaceHoverChanged:(BOOL)inside;
- (void)capsuleSurfaceControlTouched;
- (void)capsuleSurfaceDragBeganAt:(CFTimeInterval)now;
- (void)capsuleSurfaceDraggedTo:(NSPoint)winOrigin at:(CFTimeInterval)now;
- (void)capsuleSurfaceDragEndedAt:(CFTimeInterval)now;
- (void)capsuleSurfaceClickedBackground;
- (void)capsuleSurfaceAction:(uint32_t)tag;
@end

@interface HexCapsuleSurfaceView : NSView {
@public
    MbStage stage;
    HgTrack q[MB_GROUPS];
    double wait[MB_GROUPS];
    HgTrack pz, mz, cp, ct;
    HgTrack hov[kCapTagCount];
    HgTrack prs[kCapTagCount];
    HgMeter you, call;
    HexRimMotion rim;
    double act, clock;
    int rimStatus;
    BOOL meterActive;
    HexMeetShell *shell;
    CapHit hits[16];
    int hitCount;
    CGAffineTransform hitToPill;
    BOOL recordHits;
}
@property (nonatomic, weak) id<HexCapsuleSurfaceDelegate> delegate;
@property (nonatomic, assign) uint64_t kind, corner, flags, elapsedSec, countdownSec;
@property (nonatomic, assign) BOOL expanded, snapshotMode, pointerInside, pointerInTarget;
@property (nonatomic, assign) double countdownRem, stayLeft;
@property (nonatomic, assign) NSSize targetSize;
@property (nonatomic, copy) NSString *titleText, *subtitleText, *urlText;
@property (nonatomic, assign, readonly) BOOL dragging;
@property (nonatomic, assign) uint32_t hoveredTag, pressedTag;
- (void)installGlass:(BOOL)liquidOK;
- (int)activeMode;
- (void)aimControls;
- (void)snapAll;
- (BOOL)stepBy:(double)dt reduced:(BOOL)reduced;
- (void)syncShell;
- (void)markInkDirty;
- (NSRect)currentPillRect;
- (NSRect)currentShellRect;
- (NSRect)targetPillRect;
- (CGRect)hitRectForTag:(uint32_t)tag;
- (uint32_t)hitTagAt:(NSPoint)pt;
- (void)handlePointerAt:(NSPoint)pt;
- (void)handlePointerOutside;
- (void)cancelDrag;
@end

@interface HexCapsuleSurfaceView ()
@property (nonatomic, assign) BOOL dragging, moved;
@property (nonatomic, assign) NSPoint downMouse, downOrigin;
@property (nonatomic, strong) NSTrackingArea *trackArea;
@end

@interface HexCapsuleSurfaceView (Paint)
- (void)paintPillInContext:(CGContextRef)ctx dpp:(CGFloat)dpp;
@end

@implementation HexMeetInkLayer
- (void)drawInContext:(CGContextRef)ctx {
    HexCapsuleSurfaceView *o = self.owner;
    if (!ctx || !o || o.kind == 0) return;
    CGFloat dpp = self.contentsScale > 0.0 ? self.contentsScale : 2.0;
    CGContextSaveGState(ctx);
    if (!self.contentsAreFlipped) {
        CGContextTranslateCTM(ctx, 0.0, self.bounds.size.height);
        CGContextScaleCTM(ctx, 1.0, -1.0);
    }
    CGFloat k = fmax((CGFloat)o->stage.scale.x, 0.01);
    if (fabs(k - 1.0) > 1e-4) CGContextScaleCTM(ctx, k, k);
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES];
    [o paintPillInContext:ctx dpp:dpp];
    [NSGraphicsContext restoreGraphicsState];
    CGContextRestoreGState(ctx);
}
@end

@implementation HexCapsuleSurfaceView
- (instancetype)initWithFrame:(NSRect)frameRect {
    self = [super initWithFrame:frameRect];
    if (!self) return nil;
    _titleText = @"";
    _subtitleText = @"";
    _urlText = @"";
    _targetSize = NSMakeSize(120.0, MB_REST_H);
    _stayLeft = MB_READY_STAY;
    mb_stage_reset(&stage);
    rim = hex_rim_at_rest(false);
    self.wantsLayer = YES;
    self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawOnSetNeedsDisplay;
    self.layer.backgroundColor = nil;
    self.layer.opaque = NO;
    HexMeetInkLayer *ink = [HexMeetInkLayer layer];
    ink.owner = self;
    shell = [[HexMeetShell alloc] initWithInk:ink];
    return self;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    (void)event;
    return YES;
}
- (void)installGlass:(BOOL)liquidOK {
    [shell useGlass:liquidOK on:self];
}
- (int)activeMode {
    return mb_mode_for_kind(_kind, _expanded);
}
- (void)aimControls {
    int mode = [self activeMode];
    if (!stage.leaving) {
        stage.w.to = _targetSize.width;
        stage.h.to = _targetSize.height;
    }
    for (int g = 0; g < MB_GROUPS; g++) {
        BOOL on = !stage.leaving && (g == mode || (g == MB_CARD && mode == MB_HEAD && _expanded));
        double to = on ? 1.0 : 0.0;
        if (to != q[g].to) {
            q[g].to = to;
            wait[g] = (to > 0.0 && !stage.reduced) ? MB_GROUP_WAIT : 0.0;
        }
    }
    pz.to = (_flags & kCapFlagPaused) ? 1.0 : 0.0;
    mz.to = (_flags & kCapFlagMuted) ? 1.0 : 0.0;
    cp.to = (_flags & kCapFlagCopiedPrompt) ? 1.0 : 0.0;
    ct.to = (_flags & kCapFlagCopiedMd) ? 1.0 : 0.0;
}
- (void)snapAll {
    [self aimControls];
    stage.w = hg_at(stage.w.to);
    stage.h = hg_at(stage.h.to);
    stage.scale = hg_at(1.0);
    stage.rise = hg_at(0.0);
    stage.alpha = hg_at(stage.leaving ? 0.0 : 1.0);
    stage.round = hg_at(0.0);
    stage.hold = 0.0;
    stage.initialized = true;
    for (int g = 0; g < MB_GROUPS; g++) {
        q[g] = hg_at(q[g].to);
        wait[g] = 0.0;
    }
    pz = hg_at(pz.to);
    mz = hg_at(mz.to);
    cp = hg_at(cp.to);
    ct = hg_at(ct.to);
}
- (BOOL)stepBy:(double)dt reduced:(BOOL)reduced {
    dt = fmin(fmax(dt, 0.0), 0.05);
    clock += dt;
    int mode = [self activeMode];
    BOOL paused = (_flags & kCapFlagPaused) != 0;
    BOOL muted = (_flags & kCapFlagMuted) != 0;
    BOOL live = !stage.leaving && !paused && (mode == MB_HEAD || mode == MB_ENDED);
    if (!live) {
        hg_meter_feed(&you, 0.0);
        hg_meter_feed(&call, 0.0);
    } else if (muted) {
        hg_meter_feed(&you, 0.0);
    }
    bool ya = hg_meter_step(&you, dt);
    bool ca = hg_meter_step(&call, dt);
    meterActive = live && (ya || ca);
    double youLvl = (live && !muted) ? you.voice.level : 0.0;
    double callLvl = live ? call.voice.level : 0.0;
    double comb = fmax(youLvl, MB_CALL_RIM_WEIGHT * callLvl);
    act = (live && !reduced) ? mb_act_step(act, comb, dt) : 0.0;

    stage.reduced = reduced;
    [self aimControls];
    bool mv = mb_stage_step(&stage, dt, reduced);
    HgCurve inC = reduced ? AC_C_REDUCED : AC_C_IN;
    HgCurve outC = reduced ? AC_C_REDUCED : AC_C_OUT;
    for (int g = 0; g < MB_GROUPS; g++) {
        if (wait[g] > 0.0 && q[g].to > 0.0) {
            wait[g] -= dt;
            mv = true;
            continue;
        }
        mv |= hg_step(&q[g], q[g].to > 0.0 ? inC : outC, dt, 0.003);
    }
    HgCurve swC = reduced ? AC_C_REDUCED : AC_C_SWAP;
    mv |= hg_step(&pz, swC, dt, 0.003);
    mv |= hg_step(&mz, swC, dt, 0.003);
    mv |= hg_step(&cp, swC, dt, 0.003);
    mv |= hg_step(&ct, swC, dt, 0.003);
    for (int i = 1; i < kCapTagCount; i++) {
        hov[i].to = (_hoveredTag == (uint32_t)i) ? 1.0 : 0.0;
        prs[i].to = (_pressedTag == (uint32_t)i) ? 1.0 : 0.0;
        mv |= hg_step_two(&hov[i], HG_C_HOVER_IN, HG_C_HOVER_OUT, dt, 0.004);
        mv |= hg_step_two(&prs[i], HG_C_DOWN, HG_C_UP, dt, 0.004);
    }
    HexRimAim aim = mb_rim_aim(mode, paused, stage.leaving, reduced, youLvl, callLvl, act);
    rimStatus = hex_rim_step(&rim, aim, dt);
    return mv;
}
- (NSRect)currentPillRect {
    return cap_pill_in_bounds(self.bounds.size, NSMakeSize(stage.w.x, stage.h.x), _corner, _snapshotMode);
}
- (NSRect)currentShellRect {
    return mb_shell_rect(self.bounds.size, NSMakeSize(stage.w.x, stage.h.x),
                         (CGFloat)stage.scale.x, (CGFloat)stage.rise.x, _corner, _snapshotMode);
}
- (NSRect)targetPillRect {
    return cap_pill_in_bounds(self.bounds.size, _targetSize, _corner, _snapshotMode);
}
- (void)syncShell {
    CGFloat dpp = self.window.backingScaleFactor > 0.0 ? self.window.backingScaleFactor : 2.0;
    shell->bead = (CGFloat)hg_unit(stage.round.x);
    shell->light = hex_rim_state(&rim);
    NSRect sr = [self currentShellRect];
    hg_quiet(^{
        [shell moveTo:sr scale:(CGFloat)stage.scale.x alpha:(CGFloat)hg_unit(stage.alpha.x) dpp:dpp];
    });
}
- (void)markInkDirty {
    if (shell->glass.view) [shell->ink setNeedsDisplay];
    else self.needsDisplay = YES;
}
- (void)viewDidChangeBackingProperties {
    [super viewDidChangeBackingProperties];
    [self syncShell];
    [self markInkDirty];
}
- (NSView *)hitTest:(NSPoint)point {
    if (_snapshotMode) return [super hitTest:point];
    NSPoint local = self.superview ? [self convertPoint:point fromView:self.superview] : point;
    NSRect sr = [self currentShellRect];
    CGFloat rad = shell->radius > 0.0 ? shell->radius : mb_stage_radius(&stage);
    return mb_in_round(local, sr, rad) ? self : nil;
}
- (void)cancelDrag {
    _dragging = NO;
    _moved = NO;
    _pressedTag = 0;
    _hoveredTag = 0;
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_trackArea) {
        [self removeTrackingArea:_trackArea];
        _trackArea = nil;
    }
    if (_snapshotMode) return;
    NSTrackingAreaOptions opts = NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved
        | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    _trackArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:opts owner:self userInfo:nil];
    [self addTrackingArea:_trackArea];
}
- (void)addHit:(CGRect)local tag:(uint32_t)tag {
    if (!recordHits || tag == 0 || hitCount >= 16) return;
    CGRect inPill = CGRectApplyAffineTransform(local, hitToPill);
    NSRect sr = [self currentShellRect];
    CGFloat k = _snapshotMode ? 1.0 : fmax((CGFloat)stage.scale.x, 0.01);
    CGRect inView = CGRectMake(sr.origin.x + inPill.origin.x * k, sr.origin.y + inPill.origin.y * k,
                               inPill.size.width * k, inPill.size.height * k);
    hits[hitCount++] = (CapHit){ inView, tag };
}
- (CGRect)hitRectForTag:(uint32_t)tag {
    for (int i = hitCount - 1; i >= 0; i--) {
        if (hits[i].tag == tag) return hits[i].rect;
    }
    return CGRectNull;
}
- (uint32_t)hitTagAt:(NSPoint)pt {
    for (int i = hitCount - 1; i >= 0; i--) {
        if (CGRectContainsPoint(hits[i].rect, pt)) return hits[i].tag;
    }
    return 0;
}
- (void)updateCursorForPoint:(NSPoint)pt inside:(BOOL)inside {
    if (!inside && !_dragging) return;
    if (_dragging) [[NSCursor closedHandCursor] set];
    else if ([self hitTagAt:pt] != 0) [[NSCursor pointingHandCursor] set];
    else [[NSCursor openHandCursor] set];
}
- (void)drawRect:(NSRect)dirtyRect {
    if (shell->glass.view) return;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    if (!ctx || _kind == 0) return;
    CGContextClearRect(ctx, NSRectToCGRect(dirtyRect));
    NSRect sr = [self currentShellRect];
    CGFloat rad = mb_stage_radius(&stage);
    CGContextSaveGState(ctx);
    hg_fill(ctx, sr, rad, hg_rgba(HG_SMOKE, 0.80));
    hg_clip(ctx, sr, rad);
    CGContextTranslateCTM(ctx, sr.origin.x, sr.origin.y);
    [self paintPillInContext:ctx dpp:2.0];
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, sr, rad, 0.5, hg_white(0.18));
}
- (void)handlePointerAt:(NSPoint)pt {
    NSRect sr = [self currentShellRect];
    CGFloat rad = shell->radius > 0.0 ? shell->radius : mb_stage_radius(&stage);
    BOOL inPill = mb_in_round(pt, sr, rad);
    _pointerInTarget = NSPointInRect(pt, [self targetPillRect]);
    uint32_t tag = inPill ? [self hitTagAt:pt] : 0;
    if (tag != _hoveredTag) {
        _hoveredTag = tag;
        [self markInkDirty];
        [self.delegate capsuleSurfaceControlTouched];
    }
    if (inPill != _pointerInside) {
        _pointerInside = inPill;
        if (!inPill && !_dragging) [[NSCursor arrowCursor] set];
        [self.delegate capsuleSurfaceHoverChanged:inPill];
    }
    [self updateCursorForPoint:pt inside:inPill];
}
- (void)mouseEntered:(NSEvent *)event {
    [self handlePointerAt:[self convertPoint:event.locationInWindow fromView:nil]];
}
- (void)mouseMoved:(NSEvent *)event {
    [self handlePointerAt:[self convertPoint:event.locationInWindow fromView:nil]];
}
- (void)handlePointerOutside {
    _pointerInTarget = NO;
    if (_hoveredTag != 0) {
        _hoveredTag = 0;
        [self markInkDirty];
        [self.delegate capsuleSurfaceControlTouched];
    }
    if (_pointerInside) {
        _pointerInside = NO;
        if (!_dragging) [[NSCursor arrowCursor] set];
        [self.delegate capsuleSurfaceHoverChanged:NO];
    }
}
- (void)mouseExited:(NSEvent *)event {
    (void)event;
    [self handlePointerOutside];
}
- (void)mouseDown:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    NSRect sr = [self currentShellRect];
    CGFloat rad = shell->radius > 0.0 ? shell->radius : mb_stage_radius(&stage);
    if (!mb_in_round(pt, sr, rad)) return;
    uint32_t tag = [self hitTagAt:pt];
    _downMouse = [NSEvent mouseLocation];
    _moved = NO;
    if (tag != 0) {
        _pressedTag = tag;
        _dragging = NO;
        [self markInkDirty];
        [self.delegate capsuleSurfaceControlTouched];
        return;
    }
    if (!self.window) return;
    _downOrigin = self.window.frame.origin;
    _dragging = YES;
    _pressedTag = 0;
    [self.delegate capsuleSurfaceDragBeganAt:CACurrentMediaTime()];
    [[NSCursor closedHandCursor] set];
}
- (void)mouseDragged:(NSEvent *)event {
    NSPoint now = [NSEvent mouseLocation];
    CGFloat dx = now.x - _downMouse.x;
    CGFloat dy = now.y - _downMouse.y;
    if (_pressedTag != 0) {
        if (hypot(dx, dy) > 4.0) _moved = YES;
        uint32_t htag = [self hitTagAt:[self convertPoint:event.locationInWindow fromView:nil]];
        if (htag != _hoveredTag) {
            _hoveredTag = htag;
            [self markInkDirty];
            [self.delegate capsuleSurfaceControlTouched];
        }
        return;
    }
    if (!_dragging || !self.window) return;
    if (!_moved && (fabs(dx) + fabs(dy)) > 3.0) _moved = YES;
    if (_moved) {
        [self.delegate capsuleSurfaceDraggedTo:NSMakePoint(_downOrigin.x + dx, _downOrigin.y + dy)
                                            at:CACurrentMediaTime()];
    }
}
- (void)mouseUp:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    if (_pressedTag != 0) {
        uint32_t tag = _pressedTag;
        BOOL swiped = _moved;
        _pressedTag = 0;
        [self markInkDirty];
        [self.delegate capsuleSurfaceControlTouched];
        if (!swiped && [self hitTagAt:pt] == tag) [self.delegate capsuleSurfaceAction:tag];
        return;
    }
    if (!_dragging) return;
    _dragging = NO;
    [self updateCursorForPoint:pt inside:NSPointInRect(pt, [self currentShellRect])];
    if (_moved) [self.delegate capsuleSurfaceDragEndedAt:CACurrentMediaTime()];
    else [self.delegate capsuleSurfaceClickedBackground];
}
@end

#import "meeting_capsule_paint.h"

#endif
