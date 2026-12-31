// Recording-area frame overlay for macOS area screen recordings.
// Mirrors Rust Hex capture_capsule/hud/selection.rs during HudPhase::Recording:
// an outside black 0.22 shade plus a dual 1 pt outline strictly outside the
// recorded hole (white 0.72 inner ring, black 0.45 outer twin), no radius,
// no animation, no handles/tags. The panel is private HUD chrome: always
// NSWindowSharingNone (never registered with hg_overlay_apply_sharing) and
// always excluded from SCContentFilter by title.
#ifndef HEX_REC_AREA_FRAME_H
#define HEX_REC_AREA_FRAME_H

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <stdatomic.h>
#include <stdint.h>
#import "hex_glass_kit.h"

static const CGFloat RAF_SHADE_ALPHA = 0.22;
static const CGFloat RAF_RING_ALPHA = 0.72;
static const CGFloat RAF_EDGE_ALPHA = 0.45;
static const CGFloat RAF_RULE_WIDTH = 1.0;

static inline BOOL raf_rect_nonempty(CGRect r) {
    return isfinite(r.origin.x) && isfinite(r.origin.y) &&
           isfinite(r.size.width) && isfinite(r.size.height) &&
           r.size.width > 0.0 && r.size.height > 0.0;
}

static inline CGRect raf_local_hole(CGRect areaCG, CGRect displayBoundsCG) {
    if (!raf_rect_nonempty(areaCG) || !raf_rect_nonempty(displayBoundsCG)) return CGRectZero;
    CGFloat ix0 = fmax(areaCG.origin.x, displayBoundsCG.origin.x);
    CGFloat iy0 = fmax(areaCG.origin.y, displayBoundsCG.origin.y);
    CGFloat ix1 = fmin(CGRectGetMaxX(areaCG), CGRectGetMaxX(displayBoundsCG));
    CGFloat iy1 = fmin(CGRectGetMaxY(areaCG), CGRectGetMaxY(displayBoundsCG));
    if (!(ix1 > ix0) || !(iy1 > iy0)) return CGRectZero;
    CGFloat dw = displayBoundsCG.size.width, dh = displayBoundsCG.size.height;
    CGFloat lx0 = fmax(0.0, fmin(ix0 - displayBoundsCG.origin.x, dw));
    CGFloat ly0 = fmax(0.0, fmin(iy0 - displayBoundsCG.origin.y, dh));
    CGFloat lx1 = fmax(0.0, fmin(ix1 - displayBoundsCG.origin.x, dw));
    CGFloat ly1 = fmax(0.0, fmin(iy1 - displayBoundsCG.origin.y, dh));
    if (!(lx1 > lx0) || !(ly1 > ly0)) return CGRectZero;
    return CGRectMake(lx0, ly0, lx1 - lx0, ly1 - ly0);
}

// Four non-overlapping rects covering bounds minus the clamped hole: top, bottom, left, right.
static inline void raf_shade_rects(CGRect bounds, CGRect hole, CGRect out[4]) {
    if (!out) return;
    for (int i = 0; i < 4; i++) out[i] = CGRectZero;
    if (!raf_rect_nonempty(bounds) || !raf_rect_nonempty(hole)) return;
    CGFloat bx0 = bounds.origin.x, by0 = bounds.origin.y;
    CGFloat bx1 = CGRectGetMaxX(bounds), by1 = CGRectGetMaxY(bounds);
    CGFloat x0 = fmax(bx0, fmin(hole.origin.x, bx1));
    CGFloat y0 = fmax(by0, fmin(hole.origin.y, by1));
    CGFloat x1 = fmax(bx0, fmin(CGRectGetMaxX(hole), bx1));
    CGFloat y1 = fmax(by0, fmin(CGRectGetMaxY(hole), by1));
    if (!(x1 > x0) || !(y1 > y0)) return;
    if (y0 > by0) out[0] = CGRectMake(bx0, by0, bx1 - bx0, y0 - by0);
    if (by1 > y1) out[1] = CGRectMake(bx0, y1, bx1 - bx0, by1 - y1);
    if (x0 > bx0) out[2] = CGRectMake(bx0, y0, x0 - bx0, y1 - y0);
    if (bx1 > x1) out[3] = CGRectMake(x1, y0, bx1 - x1, y1 - y0);
}

// Draws only outside `hole`; every pixel strictly inside `hole` stays untouched.
static inline void raf_draw_frame(CGContextRef ctx, CGRect bounds, CGRect hole) {
    if (!ctx || !raf_rect_nonempty(bounds) || !raf_rect_nonempty(hole)) return;
    CGRect clipped = CGRectIntersection(bounds, hole);
    if (CGRectIsNull(clipped) || CGRectIsEmpty(clipped)) return;
    CGRect rects[4];
    raf_shade_rects(bounds, clipped, rects);
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx, bounds);
    // Hard-clip the hole out as well so antialias bleed can never touch its interior.
    CGContextBeginPath(ctx);
    CGContextAddRect(ctx, bounds);
    CGContextAddRect(ctx, clipped);
    CGContextEOClip(ctx);
    CGContextSetShouldAntialias(ctx, YES);
    NSColor *shade = [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:RAF_SHADE_ALPHA];
    CGContextSetFillColorWithColor(ctx, shade.CGColor);
    for (int i = 0; i < 4; i++) {
        if (raf_rect_nonempty(rects[i])) CGContextFillRect(ctx, rects[i]);
    }
    CGContextSetLineWidth(ctx, RAF_RULE_WIDTH);
    NSColor *edge = [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:RAF_EDGE_ALPHA];
    CGContextSetStrokeColorWithColor(ctx, edge.CGColor);
    CGContextStrokeRect(ctx, CGRectInset(clipped, -1.5, -1.5));
    NSColor *ring = [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:RAF_RING_ALPHA];
    CGContextSetStrokeColorWithColor(ctx, ring.CGColor);
    CGContextStrokeRect(ctx, CGRectInset(clipped, -0.5, -0.5));
    CGContextRestoreGState(ctx);
}

static inline uint64_t raf_screen_did(NSScreen *s) {
    NSNumber *n = s ? s.deviceDescription[@"NSScreenNumber"] : nil;
    return n ? (uint64_t)n.unsignedIntValue : 0u;
}

static inline CGFloat raf_primary_height(void) {
    CGFloat h = CGDisplayBounds(CGMainDisplayID()).size.height;
    if (isfinite(h) && h > 0.0) return h;
    NSScreen *p = NSScreen.screens.firstObject ?: NSScreen.mainScreen;
    return p ? NSHeight(p.frame) : 0.0;
}

static inline NSScreen *raf_pick_screen(uint32_t displayID, CGRect areaCG) {
    NSArray<NSScreen *> *screens = NSScreen.screens;
    if (screens.count == 0u) return nil;
    if (displayID != 0u) {
        for (NSScreen *s in screens) if (raf_screen_did(s) == (uint64_t)displayID) return s;
    }
    if (raf_rect_nonempty(areaCG)) {
        CGFloat primaryH = raf_primary_height();
        if (primaryH > 0.0) {
            CGRect ak = CGRectMake(areaCG.origin.x, primaryH - CGRectGetMaxY(areaCG),
                                   areaCG.size.width, areaCG.size.height);
            NSScreen *best = nil;
            double bestArea = 0.0;
            for (NSScreen *s in screens) {
                CGRect inter = CGRectIntersection(s.frame, ak);
                if (CGRectIsNull(inter) || CGRectIsEmpty(inter)) continue;
                double a = (double)inter.size.width * (double)inter.size.height;
                if (a > bestArea) { bestArea = a; best = s; }
            }
            if (best) return best;
        }
    }
    return NSScreen.mainScreen ?: screens.firstObject;
}

static inline CGRect raf_screen_bounds_cg(NSScreen *s) {
    if (!s) return CGRectZero;
    uint64_t did = raf_screen_did(s);
    if (did != 0u && did <= (uint64_t)UINT32_MAX) {
        CGRect b = CGDisplayBounds((CGDirectDisplayID)did);
        if (raf_rect_nonempty(b)) return b;
    }
    CGFloat primaryH = raf_primary_height();
    NSRect f = s.frame;
    if (!(primaryH > 0.0)) return CGRectZero;
    return CGRectMake(f.origin.x, primaryH - NSMaxY(f), f.size.width, f.size.height);
}

@interface HexRecAreaFrameView : NSView
@property (nonatomic, assign) CGRect hole;
@end
@implementation HexRecAreaFrameView
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    if (!ctx) return;
    CGContextClearRect(ctx, self.bounds);
    raf_draw_frame(ctx, self.bounds, self.hole);
}
@end

@interface HexRecAreaFramePanel : NSPanel
@end
@implementation HexRecAreaFramePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

static _Atomic uint64_t g_raf_gen = 0;
static HexRecAreaFramePanel *g_raf_panel = nil;

static HexRecAreaFramePanel *raf_ensure_panel(void) {
    if (g_raf_panel) return g_raf_panel;
    HexRecAreaFramePanel *p = [[HexRecAreaFramePanel alloc]
        initWithContentRect:NSMakeRect(0.0, 0.0, 100.0, 100.0)
                  styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                    backing:NSBackingStoreBuffered defer:NO];
    p.title = @"HexRecAreaFrame";
    p.opaque = NO;
    p.backgroundColor = NSColor.clearColor;
    p.hasShadow = NO;
    p.ignoresMouseEvents = YES;
    p.hidesOnDeactivate = NO;
    p.movable = NO;
    p.releasedWhenClosed = NO;
    p.animationBehavior = NSWindowAnimationBehaviorNone;
    // Private HUD chrome: never registered with hg_overlay_apply_sharing, so it stays
    // excluded from ScreenCaptureKit even when show_overlays_in_recordings is on.
    p.sharingType = NSWindowSharingNone;
    p.level = hg_capture_overlay_level(7);
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                           NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorFullScreenAuxiliary |
                           NSWindowCollectionBehaviorIgnoresCycle;
    HexRecAreaFrameView *v = [[HexRecAreaFrameView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 100.0, 100.0)];
    v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    p.contentView = v;
    g_raf_panel = p;
    return p;
}

static inline void raf_order_out_main(void) {
    if (!g_raf_panel) return;
    [g_raf_panel orderOut:nil];
    g_raf_panel.sharingType = NSWindowSharingNone;
}

static void raf_hide(void);

static void raf_show(uint32_t displayID, CGRect areaCG) {
    if (!raf_rect_nonempty(areaCG)) {
        raf_hide();
        return;
    }
    uint64_t gen = atomic_fetch_add_explicit(&g_raf_gen, 1u, memory_order_acq_rel) + 1u;
    void (^apply)(void) = ^{
        @autoreleasepool {
            if (gen != atomic_load_explicit(&g_raf_gen, memory_order_acquire)) return;
            if (!NSApp) {
                raf_order_out_main();
                return;
            }
            NSScreen *scr = raf_pick_screen(displayID, areaCG);
            if (!scr) {
                raf_order_out_main();
                return;
            }
            CGRect hole = raf_local_hole(areaCG, raf_screen_bounds_cg(scr));
            if (!raf_rect_nonempty(hole)) {
                raf_order_out_main();
                return;
            }
            HexRecAreaFramePanel *p = raf_ensure_panel();
            if (!p) return;
            NSRect sf = scr.frame;
            [p setFrame:sf display:NO];
            HexRecAreaFrameView *v = (HexRecAreaFrameView *)p.contentView;
            v.frame = NSMakeRect(0.0, 0.0, sf.size.width, sf.size.height);
            v.hole = hole;
            v.needsDisplay = YES;
            p.sharingType = NSWindowSharingNone;
            [p orderFrontRegardless];
        }
    };
    if ([NSThread isMainThread]) apply();
    else dispatch_async(dispatch_get_main_queue(), apply);
}

static void raf_hide(void) {
    uint64_t gen = atomic_fetch_add_explicit(&g_raf_gen, 1u, memory_order_acq_rel) + 1u;
    void (^apply)(void) = ^{
        @autoreleasepool {
            if (gen != atomic_load_explicit(&g_raf_gen, memory_order_acquire)) return;
            raf_order_out_main();
        }
    };
    if ([NSThread isMainThread]) apply();
    else dispatch_async(dispatch_get_main_queue(), apply);
}

#endif // HEX_REC_AREA_FRAME_H
