// Quick Access shutter flash and shot-to-card flight animation (Hex #2224).
// Mirrors Rust Hex screenshot_thumbnail/{shutter,flight}.rs using non-activating,
// click-through Core Animation overlay panels and pure, headless-testable math.
// Imported only by thumb_stack_mac.m; internal `tsf_*` symbols keep the 3-OS ABI untouched.
#ifndef HEX_THUMB_STACK_FLIGHT_H
#define HEX_THUMB_STACK_FLIGHT_H

#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <os/lock.h>
#import "hex_glass_kit.h"
#import "hex_overlay_sharing.h"
#import "thumb_stack_geom.h"
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

// Timing & curve constants (matching Rust Hex shutter.rs and flight.rs).
static const double kTsfFlashDur = 0.16;         // ~1/6 s critically damped fade-out
static const CGFloat kTsfFlashPeakSmall = 0.80;  // small region flash peak alpha
static const CGFloat kTsfFlashPeakFull = 0.40;   // full-display flash peak alpha (avoids dazzle)
static const double kTsfHoldSec = 0.05;          // brief rest at capture rect before lift-off
static const double kTsfFlyDur = 0.30;           // shot-to-card flight duration (s)
static const double kTsfLiftDur = 0.18;          // corner radius & shadow lead size slightly
static const double kTsfExpirySec = 2.5;         // pending captured-rect TTL (shutter::EXPECT_S)
static const double kTsfMaxStep = 1.0 / 30.0;    // max dt per pure spring step
static const double kTsfRestPt = 0.2;
static const double kTsfRestVel = 4.0;
static const CGFloat kTsfShadowPad = 40.0;
static const float kTsfShadowOpacity = 0.30f;
static const NSInteger kTsfProxyMaxPx = 960;
static const HgCurve kTsfFlashCurve = { 0.16, 0.0 };
static const HgCurve kTsfFlyCurve = { 0.32, 0.0 };
static const HgCurve kTsfLiftCurve = { 0.20, 0.0 };

#define kTsfRingSlots 4u
#define kTsfPathCap 4096u

// ---- Pure geometry, timing, and pending-rect ring (unit-tested headless) ----

static inline CGFloat tsf_mix(CGFloat a, CGFloat b, CGFloat t) {
    return a + (b - a) * t;
}

static inline CGFloat tsf_clamp01(CGFloat v) {
    if (!isfinite(v) || v <= 0.0) return 0.0;
    return v >= 1.0 ? 1.0 : v;
}

static inline BOOL tsf_rect_valid(CGRect r) {
    return isfinite(r.origin.x) && isfinite(r.origin.y) &&
           isfinite(r.size.width) && isfinite(r.size.height) &&
           r.size.width > 0.0 && r.size.height > 0.0;
}

// Converts a CoreGraphics global display rect (top-left origin of primary display, y down)
// into AppKit global screen coordinates (bottom-left origin of primary display, y up).
static inline NSRect tsf_cg_to_appkit(CGRect cgRect, CGFloat primaryH) {
    if (!tsf_rect_valid(cgRect) || !isfinite(primaryH) || primaryH <= 0.0) return NSZeroRect;
    return NSMakeRect(cgRect.origin.x,
                      primaryH - (cgRect.origin.y + cgRect.size.height),
                      cgRect.size.width,
                      cgRect.size.height);
}

// Peak shutter opacity scales down with sqrt(area share) so full-screen shots don't dazzle.
static inline CGFloat tsf_flash_peak(CGRect rect, CGSize screenSz) {
    if (!tsf_rect_valid(rect)) return 0.0;
    CGFloat sw = (isfinite(screenSz.width) && screenSz.width > 0.0) ? screenSz.width : 1.0;
    CGFloat sh = (isfinite(screenSz.height) && screenSz.height > 0.0) ? screenSz.height : 1.0;
    CGFloat share = tsf_clamp01((rect.size.width * rect.size.height) / fmax(sw * sh, 1.0));
    return tsf_mix(kTsfFlashPeakSmall, kTsfFlashPeakFull, sqrt(share));
}

static inline CGRect tsf_lerp_rect(CGRect from, CGRect to, CGFloat t) {
    CGFloat u = tsf_clamp01(t);
    return CGRectMake(tsf_mix(from.origin.x, to.origin.x, u),
                      tsf_mix(from.origin.y, to.origin.y, u),
                      fmax(1.0, tsf_mix(from.size.width, to.size.width, u)),
                      fmax(1.0, tsf_mix(from.size.height, to.size.height, u)));
}

static inline CGFloat tsf_corner_radius(CGFloat lift, CGFloat cardR) {
    return tsf_mix(0.0, fmax(0.0, cardR), tsf_clamp01(lift));
}

static inline BOOL tsf_should_animate(BOOL hasApp, BOOL reduceMotion, BOOL headlessOrTest, CGRect srcRect) {
    return hasApp && !reduceMotion && !headlessOrTest && tsf_rect_valid(srcRect);
}

// Critically-damped 5-track flight state matching Rust Hex flight.rs (x, y, w, h + lift).
typedef struct {
    HgTrack x, y, w, h, lift;
} TsfFlight;

static inline TsfFlight tsf_flight_make(CGRect from, CGRect to) {
    TsfFlight f;
    f.x = hg_from(from.origin.x, to.origin.x);
    f.y = hg_from(from.origin.y, to.origin.y);
    f.w = hg_from(fmax(1.0, from.size.width), fmax(1.0, to.size.width));
    f.h = hg_from(fmax(1.0, from.size.height), fmax(1.0, to.size.height));
    f.lift = hg_from(0.0, 1.0);
    return f;
}

static inline BOOL tsf_track_near(HgTrack t, double rest) {
    return fabs(t.x - t.to) <= rest && fabs(t.v) <= kTsfRestVel;
}

static inline BOOL tsf_flight_resting(const TsfFlight *f) {
    return tsf_track_near(f->x, kTsfRestPt) && tsf_track_near(f->y, kTsfRestPt) &&
           tsf_track_near(f->w, kTsfRestPt) && tsf_track_near(f->h, kTsfRestPt) &&
           tsf_track_near(f->lift, 0.005);
}

// Advances flight by `dt` seconds (clamped to kTsfMaxStep). Returns YES while still moving.
static inline BOOL tsf_flight_step(TsfFlight *f, double dt) {
    double step = (!isfinite(dt) || dt <= 0.0) ? 0.0 : fmin(dt, kTsfMaxStep);
    hg_spring(&f->x, kTsfFlyCurve, step);
    hg_spring(&f->y, kTsfFlyCurve, step);
    hg_spring(&f->w, kTsfFlyCurve, step);
    hg_spring(&f->h, kTsfFlyCurve, step);
    hg_spring(&f->lift, kTsfLiftCurve, step);
    if (tsf_flight_resting(f)) {
        f->x = hg_at(f->x.to); f->y = hg_at(f->y.to);
        f->w = hg_at(f->w.to); f->h = hg_at(f->h.to);
        f->lift = hg_at(f->lift.to);
        return NO;
    }
    return YES;
}

static inline CGRect tsf_flight_rect(const TsfFlight *f) {
    return CGRectMake(f->x.x, f->y.x, fmax(1.0, f->w.x), fmax(1.0, f->h.x));
}

static inline CGFloat tsf_flight_lift(const TsfFlight *f) {
    return tsf_clamp01(f->lift.x);
}

typedef struct {
    BOOL valid;
    double at;
    CGRect cgRect;
    char path[kTsfPathCap];
} TsfPendingSlot;

typedef struct {
    TsfPendingSlot slots[kTsfRingSlots];
    uint32_t next;
} TsfPendingRing;

static inline void tsf_ring_clear(TsfPendingRing *ring) {
    if (!ring) return;
    for (uint32_t i = 0; i < kTsfRingSlots; i++) ring->slots[i].valid = NO;
    ring->next = 0;
}

static inline BOOL tsf_ring_record(TsfPendingRing *ring, const char *path, CGRect cgRect, double now) {
    if (!ring || !path || path[0] == '\0' || !isfinite(now) || !tsf_rect_valid(cgRect)) return NO;
    size_t len = strnlen(path, kTsfPathCap);
    if (len == 0 || len >= kTsfPathCap) return NO;
    for (uint32_t i = 0; i < kTsfRingSlots; i++) {
        if (ring->slots[i].valid && strcmp(ring->slots[i].path, path) == 0) {
            ring->slots[i].cgRect = cgRect;
            ring->slots[i].at = now;
            return YES;
        }
    }
    TsfPendingSlot *s = &ring->slots[ring->next % kTsfRingSlots];
    ring->next = (ring->next + 1u) % kTsfRingSlots;
    memcpy(s->path, path, len + 1u);
    s->cgRect = cgRect;
    s->at = now;
    s->valid = YES;
    return YES;
}

// Consumes a fresh pending rect matching `path` (purging expired slots along the way).
static inline BOOL tsf_ring_take(TsfPendingRing *ring, const char *path, double now,
                                 double expirySec, CGRect *outRect) {
    if (outRect) *outRect = CGRectZero;
    if (!ring || !path || path[0] == '\0' || !isfinite(now)) return NO;
    double ttl = (isfinite(expirySec) && expirySec > 0.0) ? expirySec : kTsfExpirySec;
    for (uint32_t i = 0; i < kTsfRingSlots; i++) {
        TsfPendingSlot *s = &ring->slots[i];
        if (!s->valid) continue;
        double age = now - s->at;
        if (age < 0.0 || age > ttl) { s->valid = NO; continue; }
        if (strcmp(s->path, path) == 0) {
            if (outRect) *outRect = s->cgRect;
            s->valid = NO;
            return YES;
        }
    }
    return NO;
}

// ---- Non-activating, click-through overlay panels (main thread only) ----

@interface TsfOverlayPanel : NSPanel
@end
@implementation TsfOverlayPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface TsfActiveFlight : NSObject
@property (nonatomic, strong) TsfOverlayPanel *panel;
@property (nonatomic, weak) NSPanel *targetPanel;
@property (nonatomic, assign) BOOL done;
@end
@implementation TsfActiveFlight
@end

static os_unfair_lock gTsfLock = OS_UNFAIR_LOCK_INIT;
static TsfPendingRing gTsfRing;
static NSMutableArray<TsfActiveFlight *> *gTsfFlights = nil;
static NSMutableArray<TsfOverlayPanel *> *gTsfFlashes = nil;

static inline BOOL tsf_is_headless_or_test(void) {
#if defined(HEX_THUMB_TEST) || defined(HEX_PARITY_SNAPSHOT)
    return YES;
#else
    if (!NSApp || NSApp.activationPolicy == NSApplicationActivationPolicyProhibited) return YES;
    const char *hl = getenv("BLOOD_HEX_HEADLESS");
    if (hl && strcmp(hl, "1") == 0) return YES;
    const char *nd = getenv("BLOOD_HEX_NO_DIALOG");
    if (nd && strcmp(nd, "1") == 0) return YES;
    return NO;
#endif
}

static inline CGFloat tsf_primary_screen_height(void) {
    NSScreen *primary = NSScreen.screens.firstObject;
    if (primary && primary.frame.size.height > 0.0) return primary.frame.size.height;
    CGRect mb = CGDisplayBounds(CGMainDisplayID());
    return mb.size.height > 0.0 ? mb.size.height : 900.0;
}

static inline CGSize tsf_screen_size_for_rect(NSRect r) {
    NSScreen *best = nil;
    CGFloat bestArea = 0.0;
    for (NSScreen *s in NSScreen.screens) {
        NSRect inter = NSIntersectionRect(s.frame, r);
        CGFloat area = inter.size.width * inter.size.height;
        if (area > bestArea) { bestArea = area; best = s; }
    }
    if (!best) best = NSScreen.mainScreen ?: NSScreen.screens.firstObject;
    return best ? best.frame.size : CGSizeMake(1440.0, 900.0);
}

static inline TsfOverlayPanel *tsf_make_overlay_panel(NSRect frame, NSWindowLevel level) {
    TsfOverlayPanel *p = [[TsfOverlayPanel alloc]
        initWithContentRect:frame
                  styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                    backing:NSBackingStoreBuffered
                      defer:NO];
    p.level = level;
    hg_overlay_apply_sharing(p);
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                           NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorFullScreenAuxiliary |
                           NSWindowCollectionBehaviorIgnoresCycle;
    p.opaque = NO;
    p.backgroundColor = [NSColor clearColor];
    p.hasShadow = NO;
    p.hidesOnDeactivate = NO;
    p.releasedWhenClosed = NO;
    p.animationBehavior = NSWindowAnimationBehaviorNone;
    p.ignoresMouseEvents = YES;
    [p setAccessibilityElement:NO];
    NSView *cv = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, frame.size.width, frame.size.height)];
    cv.wantsLayer = YES;
    hg_still(cv.layer);
    p.contentView = cv;
    return p;
}

static inline CAMediaTimingFunction *tsf_glide_timing(void) {
    return [CAMediaTimingFunction functionWithControlPoints:0.18f :1.0f :0.30f :1.0f];
}

static inline CABasicAnimation *tsf_anim(NSString *key, id from, id to, CFTimeInterval begin,
                                         CFTimeInterval dur, CAMediaTimingFunction *tf) {
    CABasicAnimation *a = [CABasicAnimation animationWithKeyPath:key];
    a.fromValue = from;
    a.toValue = to;
    a.beginTime = begin;
    a.duration = dur;
    a.timingFunction = tf;
    a.fillMode = kCAFillModeBoth;
    a.removedOnCompletion = NO;
    return a;
}

static inline void tsf_close_flash(TsfOverlayPanel *p) {
    if (!p) return;
    [gTsfFlashes removeObjectIdenticalTo:p];
    [p.contentView.layer removeAllAnimations];
    [p orderOut:nil];
    [p close];
}

static inline void tsf_show_shutter_flash(CGRect cgRect) {
    if (!tsf_should_animate(NSApp != nil, hg_reduce_motion(), tsf_is_headless_or_test(), cgRect)) return;
    NSRect frame = tsf_cg_to_appkit(cgRect, tsf_primary_screen_height());
    if (!tsf_rect_valid(frame)) return;
    CGFloat peak = tsf_flash_peak(frame, tsf_screen_size_for_rect(frame));
    if (peak <= 0.0) return;

    if (!gTsfFlashes) gTsfFlashes = [NSMutableArray array];
    while (gTsfFlashes.count >= 4u) tsf_close_flash(gTsfFlashes.firstObject);

    TsfOverlayPanel *p = tsf_make_overlay_panel(frame, hg_capture_overlay_level(9));
    CALayer *l = p.contentView.layer;
    l.backgroundColor = hg_white(1.0).CGColor;
    l.opacity = 0.0f;
    [gTsfFlashes addObject:p];
    [p orderFrontRegardless];

    [CATransaction begin];
    [CATransaction setCompletionBlock:^{ tsf_close_flash(p); }];
    CABasicAnimation *fade = tsf_anim(@"opacity", @(peak), @(0.0), 0.0, kTsfFlashDur,
                                      [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut]);
    [l addAnimation:fade forKey:@"tsf_flash"];
    [CATransaction commit];

    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)((kTsfFlashDur + 0.12) * NSEC_PER_SEC)),
                   dispatch_get_main_queue(), ^{ tsf_close_flash(p); });
}

static inline void tsf_finish_flight(TsfActiveFlight *fl, BOOL reveal) {
    if (!fl || fl.done) return;
    fl.done = YES;
    [gTsfFlights removeObjectIdenticalTo:fl];
    if (reveal) {
        NSPanel *tp = fl.targetPanel;
        if (tp && tp.isVisible) tp.alphaValue = 1.0;
    }
    TsfOverlayPanel *p = fl.panel;
    fl.panel = nil;
    if (p) {
        for (CALayer *sub in p.contentView.layer.sublayers) [sub removeAllAnimations];
        [p orderOut:nil];
        [p close];
    }
}

static inline void tsf_cancel_for_panel(NSPanel *targetPanel) {
    if (!targetPanel || gTsfFlights.count == 0) return;
    for (TsfActiveFlight *fl in [gTsfFlights copy]) {
        if (fl.targetPanel == targetPanel) tsf_finish_flight(fl, NO);
    }
}

static inline void tsf_cancel_all(void) {
    os_unfair_lock_lock(&gTsfLock);
    tsf_ring_clear(&gTsfRing);
    os_unfair_lock_unlock(&gTsfLock);
    for (TsfActiveFlight *fl in [gTsfFlights copy]) tsf_finish_flight(fl, NO);
    for (TsfOverlayPanel *fp in [gTsfFlashes copy]) tsf_close_flash(fp);
}

static inline CGImageRef tsf_create_proxy_image(NSString *path) CF_RETURNS_RETAINED;
static inline CGImageRef tsf_create_proxy_image(NSString *path) {
    if (path.length == 0) return NULL;
    NSURL *url = [NSURL fileURLWithPath:path];
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
    if (!src) return NULL;
    NSDictionary *opts = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(kTsfProxyMaxPx),
    };
    CGImageRef img = CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)opts);
    CFRelease(src);
    return img;
}

static inline BOOL tsf_begin_flight(NSString *path, NSRect dstRect, NSPanel *targetPanel, BOOL dark) {
    const char *utf8 = path.UTF8String;
    if (!utf8 || !targetPanel || !tsf_rect_valid(dstRect)) return NO;
    CGRect cgSrc = CGRectZero;
    os_unfair_lock_lock(&gTsfLock);
    BOOL matched = tsf_ring_take(&gTsfRing, utf8, CACurrentMediaTime(), kTsfExpirySec, &cgSrc);
    os_unfair_lock_unlock(&gTsfLock);
    if (!matched) return NO;
    if (!tsf_should_animate(NSApp != nil, hg_reduce_motion(), tsf_is_headless_or_test(), cgSrc)) return NO;

    NSRect srcRect = tsf_cg_to_appkit(cgSrc, tsf_primary_screen_height());
    if (!tsf_rect_valid(srcRect)) return NO;
    CGImageRef img = tsf_create_proxy_image(path);
    if (!img) return NO;

    // Settle any earlier in-flight proxy so its real card reflows cleanly to its new slot.
    for (TsfActiveFlight *prev in [gTsfFlights copy]) tsf_finish_flight(prev, YES);

    targetPanel.alphaValue = 0.0;
    [targetPanel setFrame:dstRect display:YES];
    [targetPanel orderFrontRegardless];

    NSRect host = NSInsetRect(NSUnionRect(srcRect, dstRect), -kTsfShadowPad, -kTsfShadowPad);
    CGRect from = CGRectOffset(srcRect, -host.origin.x, -host.origin.y);
    CGRect to = CGRectOffset(dstRect, -host.origin.x, -host.origin.y);
    CGPoint fromPos = CGPointMake(CGRectGetMidX(from), CGRectGetMidY(from));
    CGPoint toPos = CGPointMake(CGRectGetMidX(to), CGRectGetMidY(to));
    CGRect fromB = CGRectMake(0.0, 0.0, from.size.width, from.size.height);
    CGRect toB = CGRectMake(0.0, 0.0, to.size.width, to.size.height);

    TsfOverlayPanel *op = tsf_make_overlay_panel(host, NSFloatingWindowLevel + 1);
    NSColor *bg = dark ? [NSColor colorWithSRGBRed:0.10 green:0.10 blue:0.11 alpha:1.0]
                       : [NSColor colorWithSRGBRed:0.95 green:0.95 blue:0.96 alpha:1.0];

    CALayer *shade = hg_still([CALayer layer]);
    shade.backgroundColor = bg.CGColor;
    shade.cornerCurve = kCACornerCurveContinuous;
    shade.cornerRadius = kCardR;
    shade.shadowColor = NSColor.blackColor.CGColor;
    shade.shadowOffset = CGSizeMake(0.0, -10.0);
    shade.shadowRadius = 16.0;
    shade.shadowOpacity = kTsfShadowOpacity;
    shade.position = toPos;
    shade.bounds = toB;

    CALayer *proxy = hg_still([CALayer layer]);
    proxy.backgroundColor = bg.CGColor;
    proxy.contents = (__bridge id)img;
    proxy.contentsGravity = kCAGravityResizeAspect;
    proxy.cornerCurve = kCACornerCurveContinuous;
    proxy.cornerRadius = kCardR;
    proxy.masksToBounds = YES;
    proxy.borderWidth = 0.5;
    proxy.borderColor = hg_white(0.24).CGColor;
    proxy.position = toPos;
    proxy.bounds = toB;
    CGImageRelease(img);

    [op.contentView.layer addSublayer:shade];
    [op.contentView.layer addSublayer:proxy];

    TsfActiveFlight *fl = [[TsfActiveFlight alloc] init];
    fl.panel = op;
    fl.targetPanel = targetPanel;
    if (!gTsfFlights) gTsfFlights = [NSMutableArray array];
    [gTsfFlights addObject:fl];
    [op orderFrontRegardless];

    CFTimeInterval t0 = CACurrentMediaTime() + kTsfHoldSec;
    CAMediaTimingFunction *glide = tsf_glide_timing();
    NSValue *fp = [NSValue valueWithPoint:fromPos], *tp = [NSValue valueWithPoint:toPos];
    NSValue *fb = [NSValue valueWithRect:fromB], *tb = [NSValue valueWithRect:toB];

    [CATransaction begin];
    [CATransaction setCompletionBlock:^{ tsf_finish_flight(fl, YES); }];
    [shade addAnimation:tsf_anim(@"position", fp, tp, t0, kTsfFlyDur, glide) forKey:@"pos"];
    [shade addAnimation:tsf_anim(@"bounds", fb, tb, t0, kTsfFlyDur, glide) forKey:@"bnds"];
    [shade addAnimation:tsf_anim(@"cornerRadius", @(0.0), @(kCardR), t0, kTsfLiftDur, glide) forKey:@"rad"];
    [shade addAnimation:tsf_anim(@"shadowOpacity", @(0.0), @(kTsfShadowOpacity), t0, kTsfLiftDur, glide) forKey:@"shd"];
    [proxy addAnimation:tsf_anim(@"position", fp, tp, t0, kTsfFlyDur, glide) forKey:@"pos"];
    [proxy addAnimation:tsf_anim(@"bounds", fb, tb, t0, kTsfFlyDur, glide) forKey:@"bnds"];
    [proxy addAnimation:tsf_anim(@"cornerRadius", @(0.0), @(kCardR), t0, kTsfLiftDur, glide) forKey:@"rad"];
    [CATransaction commit];

    double guardSec = kTsfHoldSec + kTsfFlyDur + 0.15;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(guardSec * NSEC_PER_SEC)),
                   dispatch_get_main_queue(), ^{ tsf_finish_flight(fl, YES); });
    return YES;
}

// Places a newly pushed Quick Access card: flies still screenshots from their captured rect
// when available, otherwise sets up the standard corner slide-in (or instant snap on Reduce Motion).
static inline BOOL tsf_place_incoming_card(NSString *path, uint64_t kind, uint64_t corner,
                                           NSRect dest, NSPanel *panel, BOOL dark) {
    if ((kind & 0xffu) == 0u && tsf_begin_flight(path, dest, panel, dark)) return YES;
    if (hg_reduce_motion()) {
        panel.alphaValue = 1.0;
        [panel setFrame:dest display:YES];
        [panel orderFrontRegardless];
        return YES;
    }
    NSRect start = dest;
    BOOL left = (corner == 0 || corner == 2), top = (corner == 0 || corner == 1);
    start.origin.x += left ? -14.0 : 14.0;
    start.origin.y += top ? 14.0 : -14.0;
    panel.alphaValue = 0.0;
    [panel setFrame:start display:NO];
    [panel orderFrontRegardless];
    return NO;
}

// Process-local hook called from screen_capture_mac.m via dlsym(RTLD_DEFAULT, ...).
// Intentionally omits the `hex_mac_` prefix so the 3-OS host ABI stays unchanged.
__attribute__((visibility("default"), used))
void tsf_note_captured_rect(const char *path, CGRect cgRect, int flash);
__attribute__((visibility("default"), used))
void tsf_note_captured_rect(const char *path, CGRect cgRect, int flash) {
    if (!tsf_rect_valid(cgRect)) return;
    if (path && path[0] != '\0') {
        os_unfair_lock_lock(&gTsfLock);
        tsf_ring_record(&gTsfRing, path, cgRect, CACurrentMediaTime());
        os_unfair_lock_unlock(&gTsfLock);
    }
    if (flash != 0 && !tsf_is_headless_or_test()) {
        if ([NSThread isMainThread]) tsf_show_shutter_flash(cgRect);
        else dispatch_async(dispatch_get_main_queue(), ^{ tsf_show_shutter_flash(cgRect); });
    }
}

#endif // HEX_THUMB_STACK_FLIGHT_H
