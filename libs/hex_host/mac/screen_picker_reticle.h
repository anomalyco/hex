// What the screen picker draws over the screen (Hex #4266 / ffd50dc96): the crosshair for each mode, a loupe on
// the frozen picture, the selection, and the size or position beside the pointer. The toolbar is in
// screen_picker_toolbar.h.
#ifndef HEX_SCREEN_PICKER_RETICLE_H
#define HEX_SCREEN_PICKER_RETICLE_H

#import "hex_glass_kit.h"
#import "screen_picker_geom.h"
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <QuartzCore/QuartzCore.h>
#include <math.h>
#include <stdint.h>

// Exact geometry & opacity constants from Hex src/rune_ui/capture_capsule/picker/reticle.rs
// and badge_layout.rs / picker.rs / unified.rs.
static const CGFloat HEX_RT_RETICLE = 20.0;
static const CGFloat HEX_RT_POINTER_DISC = 24.0;
static const CGFloat HEX_RT_SHOT_ARM = 10.0; // 20 pt total span for Shot / Area (mode 0)
static const CGFloat HEX_RT_ARM = 9.0;       // 18 pt total span for OCR (4) & Record (3)
static const CGFloat HEX_RT_ARM_W = 1.0;
static const CGFloat HEX_RT_CENTER_DISC = 7.0;
static const CGFloat HEX_RT_CENTER_OPACITY = 0.3;
static const CGFloat HEX_RT_HALO_OPACITY = 0.5;
static const CGFloat HEX_RT_OCR_HALO_OPACITY = 0.75;
static const CGFloat HEX_RT_RECORD_DOT = 4.5;
static const CGFloat HEX_RT_RECORD_DOT_OFFSET = 7.0;
static const CGFloat HEX_RT_OCR_TAG_OFFSET = HEX_PICKER_OCR_TAG_OFFSET;
static const CGFloat HEX_RT_OCR_TAG_W = HEX_PICKER_OCR_TAG_W;
static const CGFloat HEX_RT_OCR_TAG_H = HEX_PICKER_OCR_TAG_H;

static const CGFloat HEX_RT_BADGE_MARGIN = HEX_PICKER_BADGE_MARGIN;
static const CGFloat HEX_RT_BADGE_H = 26.0;
static const CGFloat HEX_RT_BADGE_PX = 11.0;
static const CGFloat HEX_RT_BADGE_MAX = 480.0;
static const CGFloat HEX_RT_READOUT_H = 22.0;
static const CGFloat HEX_RT_READOUT_PX = 8.0;
static const CGFloat HEX_RT_READOUT_GAP = 14.0;
static const CGFloat HEX_RT_LOUPE = 104.0;   // across, and what one pixel of the picture is in it
static const CGFloat HEX_RT_LOUPE_PX = 4.0;

static inline NSCursor *hex_rt_blank_cursor(void) {
    static NSCursor *blank = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSImage *img = [[NSImage alloc] initWithSize:NSMakeSize(1.0, 1.0)];
        blank = [[NSCursor alloc] initWithImage:img hotSpot:NSZeroPoint];
    });
    return blank;
}

// Convert between display-local top-left (Rune/CG) and AppKit bottom-left (isFlipped == NO).
static inline CGRect hex_rt_to_ak(CGRect tl, CGFloat sh) {
    return CGRectMake(tl.origin.x, sh - (tl.origin.y + tl.size.height), tl.size.width, tl.size.height);
}

static inline CGRect hex_rt_to_tl(CGRect ak, CGFloat sh) {
    return CGRectMake(ak.origin.x, sh - (ak.origin.y + ak.size.height), ak.size.width, ak.size.height);
}

static inline CGFloat hex_rt_hair(CGFloat scale) {
    return (isfinite(scale) && scale > 0.0) ? (1.0 / scale) : 0.5;
}

static inline CGPoint hex_rt_snap_center(CGPoint ptr_tl, CGFloat scale) {
    CGFloat hair = hex_rt_hair(scale);
    // On whole pixels, wherever between two of them the pointer is, or its lines blur as it moves.
    CGFloat nudge = 0.5 * MAX(0.0, 2.0 * hair - 1.0);
    return CGPointMake(floor(ptr_tl.x / hair + 0.001) * hair + nudge,
                       floor(ptr_tl.y / hair + 0.001) * hair + nudge);
}

static inline void hex_rt_flip_for_edge(uint64_t mode, CGPoint ptr_tl, CGSize screen, BOOL *flip_x, BOOL *flip_y) {
    BOOL fx = NO, fy = NO;
    if (mode == 3) {
        CGFloat reach = HEX_RT_RECORD_DOT_OFFSET + HEX_RT_RECORD_DOT * 0.5 + 1.0;
        fx = (ptr_tl.x + reach > screen.width);
        fy = (ptr_tl.y + reach > screen.height);
    } else if (mode == HEX_PICKER_MODE_OCR) {
        int ix = 0, iy = 0;
        hex_picker_ocr_tag_flip(ptr_tl.x, ptr_tl.y, 0, 0.0, 0.0, screen.width, screen.height, &ix, &iy);
        fx = (ix != 0);
        fy = (iy != 0);
    }
    if (flip_x) *flip_x = fx;
    if (flip_y) *flip_y = fy;
}

static inline void hex_rt_draw_reticle(CGContextRef ctx, uint64_t mode, CGPoint ptr_tl,
                                       CGSize screen, CGFloat scale) {
    CGFloat hair = hex_rt_hair(scale);
    CGPoint c = hex_rt_snap_center(ptr_tl, scale);
    CGFloat cx = c.x, cy = c.y;
    CGFloat sh = screen.height;
    CGFloat arm = (mode == 0) ? HEX_RT_SHOT_ARM : HEX_RT_ARM;
    CGFloat halo_alpha = (mode == 4) ? HEX_RT_OCR_HALO_OPACITY : HEX_RT_HALO_OPACITY;
    BOOL flip_x = NO, flip_y = NO;
    hex_rt_flip_for_edge(mode, ptr_tl, screen, &flip_x, &flip_y);
    CGFloat dot_x = flip_x ? (cx - HEX_RT_RECORD_DOT_OFFSET - HEX_RT_RECORD_DOT * 0.5)
                           : (cx + HEX_RT_RECORD_DOT_OFFSET - HEX_RT_RECORD_DOT * 0.5);
    CGFloat dot_y = flip_y ? (cy - HEX_RT_RECORD_DOT_OFFSET - HEX_RT_RECORD_DOT * 0.5)
                           : (cy + HEX_RT_RECORD_DOT_OFFSET - HEX_RT_RECORD_DOT * 0.5);

    CGContextSaveGState(ctx);
    // Layer 1: white-haloed dark behind-arms 7 pt center disc.
    CGFloat ch_d = HEX_RT_CENTER_DISC + 2.0 * hair;
    CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, halo_alpha);
    CGContextFillEllipseInRect(ctx, hex_rt_to_ak(CGRectMake(cx - ch_d * 0.5, cy - ch_d * 0.5, ch_d, ch_d), sh));
    CGContextSetRGBFillColor(ctx, 0.0, 0.0, 0.0, HEX_RT_CENTER_OPACITY);
    CGContextFillEllipseInRect(ctx, hex_rt_to_ak(CGRectMake(cx - HEX_RT_CENTER_DISC * 0.5,
                                                            cy - HEX_RT_CENTER_DISC * 0.5,
                                                            HEX_RT_CENTER_DISC, HEX_RT_CENTER_DISC), sh));

    // Layer 2: isolated white halo container so crossing arms & record dot never double-brighten.
    CGFloat pad = HEX_RT_RETICLE * 0.5 + 4.0;
    CGRect layer_r = hex_rt_to_ak(CGRectMake(cx - pad, cy - pad, pad * 2.0, pad * 2.0), sh);
    CGContextSaveGState(ctx);
    CGContextSetAlpha(ctx, halo_alpha);
    CGContextBeginTransparencyLayerWithRect(ctx, layer_r, NULL);
    CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
    CGContextFillRect(ctx, hex_rt_to_ak(CGRectMake(cx - arm - hair, cy - HEX_RT_ARM_W * 0.5 - hair,
                                                   2.0 * arm + 2.0 * hair, HEX_RT_ARM_W + 2.0 * hair), sh));
    CGContextFillRect(ctx, hex_rt_to_ak(CGRectMake(cx - HEX_RT_ARM_W * 0.5 - hair, cy - arm - hair,
                                                   HEX_RT_ARM_W + 2.0 * hair, 2.0 * arm + 2.0 * hair), sh));
    if (mode == 3) {
        CGContextFillEllipseInRect(ctx, hex_rt_to_ak(CGRectMake(dot_x - hair, dot_y - hair,
                                                                HEX_RT_RECORD_DOT + 2.0 * hair,
                                                                HEX_RT_RECORD_DOT + 2.0 * hair), sh));
    }
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);

    // Layer 3: continuous crossing black arms.
    CGContextSetRGBFillColor(ctx, 0.0, 0.0, 0.0, 1.0);
    CGContextFillRect(ctx, hex_rt_to_ak(CGRectMake(cx - arm, cy - HEX_RT_ARM_W * 0.5, 2.0 * arm, HEX_RT_ARM_W), sh));
    CGContextFillRect(ctx, hex_rt_to_ak(CGRectMake(cx - HEX_RT_ARM_W * 0.5, cy - arm, HEX_RT_ARM_W, 2.0 * arm), sh));

    // Layer 4: Recording micro-cue (the OCR tag is drawn separately via hex_rt_draw_ocr_tag
    // so it stays visible while the crosshair hides during a drag, Hex #4320).
    if (mode == 3) {
        CGContextSetFillColorWithColor(ctx, hg_rgba(HG_RED, 1.0).CGColor);
        CGContextFillEllipseInRect(ctx, hex_rt_to_ak(CGRectMake(dot_x, dot_y, HEX_RT_RECORD_DOT, HEX_RT_RECORD_DOT), sh));
    }
    CGContextRestoreGState(ctx);
}

// Compact OCR pointer tag (Hex #4320): anchored on the same snapped center as the crosshair so
// it never jumps on press, flipping outside backward drags and inward at display edges.
static inline void hex_rt_draw_ocr_tag(CGContextRef ctx, CGPoint ptr_tl, BOOL has_drag,
                                       CGPoint drag_tl, CGSize screen, CGFloat scale) {
    CGPoint c = hex_rt_snap_center(ptr_tl, scale);
    double tx = 0.0, ty = 0.0, tw = 0.0, th = 0.0;
    hex_picker_ocr_tag_rect_tl(ptr_tl.x, ptr_tl.y, c.x, c.y, has_drag ? 1 : 0,
                               drag_tl.x, drag_tl.y, screen.width, screen.height,
                               &tx, &ty, &tw, &th);
    CGRect tag = hex_rt_to_ak(CGRectMake((CGFloat)tx, (CGFloat)ty, (CGFloat)tw, (CGFloat)th), screen.height);
    CGContextSaveGState(ctx);
    hg_draw_plate(ctx, tag, 5.0);
    hg_draw_symbol(ctx, @"textformat", 9.5, NSFontWeightSemibold,
                   CGRectGetMidX(tag), CGRectGetMidY(tag), hg_white(HG_INK));
    CGContextRestoreGState(ctx);
}

// A small camera at the pointer for Window (mode 1) and Full Screen (mode 2), where a click takes the picture.
static inline void hex_rt_draw_window_pointer(CGContextRef ctx, CGPoint ptr_tl, CGFloat sh, CGFloat scale) {
    CGFloat d = HEX_RT_POINTER_DISC;
    CGRect disc = hex_rt_to_ak(CGRectMake(hg_snap(ptr_tl.x - d * 0.5, scale), hg_snap(ptr_tl.y - d * 0.5, scale), d, d), sh);
    hg_draw_plate(ctx, disc, d * 0.5);
    hg_draw_symbol(ctx, @"camera.fill", 10.0, NSFontWeightMedium, CGRectGetMidX(disc), CGRectGetMidY(disc), hg_white(HG_INK));
}

// The pixels under the pointer, large enough to count, with the one it is on boxed. `shot` is the whole screen.
static inline void hex_rt_draw_loupe(CGContextRef ctx, CGImageRef shot, CGPoint ptr_tl, CGSize screen, CGRect at_tl, CGFloat scale) {
    CGFloat iw = CGImageGetWidth(shot), ih = CGImageGetHeight(shot), kx = iw / fmax(1.0, screen.width), ky = ih / fmax(1.0, screen.height);
    CGFloat hair = hex_rt_hair(scale), cell = HEX_RT_LOUPE_PX, n = 2.0 * floor(HEX_RT_LOUPE / cell * 0.5) + 1.0;
    CGFloat px = floor(hex_pg_clamp(ptr_tl.x * kx, 0.0, iw - 1.0)), py = floor(hex_pg_clamp(ptr_tl.y * ky, 0.0, ih - 1.0));
    CGRect round = hex_rt_to_ak(at_tl, screen.height), want = CGRectMake(px - floor(n * 0.5), py - floor(n * 0.5), n, n);
    CGRect have = CGRectIntersection(want, CGRectMake(0.0, 0.0, iw, ih));
    CGFloat mx = CGRectGetMidX(round), my = CGRectGetMidY(round), x0 = mx - n * cell * 0.5, y1 = my + n * cell * 0.5;
    CGContextSaveGState(ctx);
    CGContextSetShadowWithColor(ctx, CGSizeMake(0.0, -4.0), 14.0, hg_black(0.42).CGColor);
    hg_fill(ctx, round, HEX_RT_LOUPE * 0.5, hg_rgba(0x17171B, 1.0));
    CGContextRestoreGState(ctx);
    CGContextSaveGState(ctx);
    hg_clip(ctx, round, HEX_RT_LOUPE * 0.5);
    CGImageRef part = CGRectIsEmpty(have) ? NULL : CGImageCreateWithImageInRect(shot, have);
    if (part) {
        CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
        CGContextDrawImage(ctx, CGRectMake(x0 + (have.origin.x - want.origin.x) * cell, y1 - (CGRectGetMaxY(have) - want.origin.y) * cell,
                                           have.size.width * cell, have.size.height * cell), part);
        CGImageRelease(part);
    }
    CGContextSetFillColorWithColor(ctx, hg_white(0.07).CGColor);
    for (CGFloat i = 1.0; i < n; i += 1.0) {
        CGContextFillRect(ctx, CGRectMake(x0 + i * cell, round.origin.y, hair, HEX_RT_LOUPE));
        CGContextFillRect(ctx, CGRectMake(round.origin.x, y1 - i * cell, HEX_RT_LOUPE, hair));
    }
    CGContextRestoreGState(ctx);
    CGRect dot = CGRectMake(mx - cell * 0.5, my - cell * 0.5, cell, cell);
    hg_stroke(ctx, CGRectInset(dot, -2.0 * hair - 1.0, -2.0 * hair - 1.0), 1.5, 2.0 * hair, hg_black(0.55));
    hg_stroke(ctx, CGRectInset(dot, -1.0 - hair, -1.0 - hair), 1.0, 1.0, hg_white(1.0));
    hg_stroke(ctx, round, HEX_RT_LOUPE * 0.5, 2.0, hg_white(0.92));
    hg_stroke(ctx, CGRectInset(round, 2.0, 2.0), HEX_RT_LOUPE * 0.5 - 2.0, hair, hg_black(0.30));
}

// Quadrant-flipping badge placement from Hex picker.rs place_badge (top-left coords).
static inline CGRect hex_rt_place_badge(CGRect target_tl, CGSize badge, CGSize screen,
                                        BOOL use_pointer, CGPoint ptr_tl, CGFloat gap) {
    CGFloat bx, by;
    if (use_pointer) {
        CGFloat px = (CGFloat)hex_pg_clamp(ptr_tl.x, target_tl.origin.x, target_tl.origin.x + target_tl.size.width);
        CGFloat py = (CGFloat)hex_pg_clamp(ptr_tl.y, target_tl.origin.y, target_tl.origin.y + target_tl.size.height);
        CGFloat ax = px + gap, bx0 = px - gap - badge.width;
        CGFloat ay = py + gap, by0 = py - gap - badge.height;
        BOOL right_half = (px >= target_tl.origin.x + target_tl.size.width * 0.5);
        BOOL bot_half = (py >= target_tl.origin.y + target_tl.size.height * 0.5);
        CGFloat fx = right_half ? ax : bx0, sx = right_half ? bx0 : ax;
        CGFloat fy = bot_half ? ay : by0, sy = bot_half ? by0 : ay;
        BOOL fits_x = (fx >= HEX_RT_BADGE_MARGIN && fx + badge.width <= screen.width - HEX_RT_BADGE_MARGIN);
        BOOL fits_y = (fy >= HEX_RT_BADGE_MARGIN && fy + badge.height <= screen.height - HEX_RT_BADGE_MARGIN);
        bx = fits_x ? fx : sx;
        by = fits_y ? fy : sy;
    } else {
        bx = target_tl.origin.x + (target_tl.size.width - badge.width) * 0.5;
        by = target_tl.origin.y + (target_tl.size.height - badge.height) * 0.5;
    }
    CGFloat max_x = MAX(HEX_RT_BADGE_MARGIN, screen.width - HEX_RT_BADGE_MARGIN - badge.width);
    CGFloat max_y = MAX(HEX_RT_BADGE_MARGIN, screen.height - HEX_RT_BADGE_MARGIN - badge.height);
    return CGRectMake(floor((CGFloat)hex_pg_clamp(bx, HEX_RT_BADGE_MARGIN, max_x)),
                      floor((CGFloat)hex_pg_clamp(by, HEX_RT_BADGE_MARGIN, max_y)),
                      badge.width, badge.height);
}

// "Name  800 × 600", "800 × 600" or "812, 340": the name in full strength, numbers that hold their width, and
// what stands between them out of the way.
static inline CGFloat hex_rt_label(CGContextRef ctx, NSString *text, CGFloat x, CGFloat midY, CGFloat room, BOOL readout) {
    NSRange cut = [text rangeOfString:@"  " options:NSBackwardsSearch];
    NSString *name = cut.length ? [text substringToIndex:cut.location] : @"", *size = cut.length ? [text substringFromIndex:NSMaxRange(cut)] : text;
    int f = readout ? HG_F_BADGE : HG_F_CLOCK;
    BOOL times = [size containsString:@" × "];
    NSArray<NSString *> *nums = [size componentsSeparatedByString:times ? @" × " : @", "];
    NSString *mid = times ? @" × " : @", ";
    CGFloat sw = 0.0, nw = hg_text_w(name, HG_F_BODY), gap = name.length ? 8.0 : 0.0;
    for (NSUInteger i = 0; i < nums.count; i++) sw += hg_line_w(hg_line(nums[i], f)) + (i ? hg_line_w(hg_line(mid, f)) : 0.0);
    nw = MIN(nw, MAX(0.0, room - gap - sw));
    if (!ctx) return ceil(nw + gap + sw);
    hg_text(ctx, name, HG_F_BODY, x, midY, nw + 0.5, -1, hg_white(HG_INK));
    x += nw + gap;
    CGFloat a = name.length ? HG_INK_2 : HG_INK;
    for (NSUInteger i = 0; i < nums.count; i++) {
        if (i) { hg_draw_line(ctx, hg_line(mid, f), f, x, midY, hg_white(a * 0.56)); x += hg_line_w(hg_line(mid, f)); }
        hg_draw_line(ctx, hg_line(nums[i], f), f, x, midY, hg_white(a));
        x += hg_line_w(hg_line(nums[i], f));
    }
    return 0.0;
}

// `shot`, when there is a picture to look into, puts a loupe over the reading, and the two move as one.
static inline void hex_rt_draw_badge(CGContextRef ctx, NSString *text, CGRect target_tl, CGSize screen,
                                     BOOL use_pointer, CGPoint ptr_tl, BOOL readout, CGFloat scale, CGImageRef shot) {
    if (text.length == 0) return;
    CGFloat bh = readout ? HEX_RT_READOUT_H : HEX_RT_BADGE_H, px = readout ? HEX_RT_READOUT_PX : HEX_RT_BADGE_PX;
    CGFloat room = MIN(MAX(0.0, screen.width - 2.0 * (HEX_RT_BADGE_MARGIN + px)), HEX_RT_BADGE_MAX);
    CGFloat bw = hex_rt_label(NULL, text, 0.0, 0.0, room, readout) + 2.0 * px;
    CGSize all = shot ? CGSizeMake(MAX(bw, HEX_RT_LOUPE), HEX_RT_LOUPE + 8.0 + bh) : CGSizeMake(bw, bh);
    CGRect at = hex_rt_place_badge(target_tl, all, screen, use_pointer, ptr_tl, HEX_RT_READOUT_GAP);
    if (shot) hex_rt_draw_loupe(ctx, shot, ptr_tl, screen, CGRectMake(at.origin.x + floor((all.width - HEX_RT_LOUPE) * 0.5), at.origin.y, HEX_RT_LOUPE, HEX_RT_LOUPE), scale);
    CGRect pill = hex_rt_to_ak(CGRectMake(at.origin.x + floor((all.width - bw) * 0.5), at.origin.y + all.height - bh, bw, bh), screen.height);
    hg_draw_plate(ctx, pill, bh * 0.5);
    hex_rt_label(ctx, text, pill.origin.x + px, CGRectGetMidY(pill), room, readout);
}

// The veil, the hole in it, and a line round the hole: white with a dark edge, so it shows on any picture. An
// area gets corner brackets; a window (`rad` over 0) is outlined along its own round corners.
static inline void hex_rt_draw_selection_chrome(CGContextRef ctx, CGRect bounds, BOOL has_cut, CGRect cut,
                                                CGRect stroke, CGFloat veil_alpha, BOOL over_clear,
                                                CGFloat rad, CGFloat scale) {
    if (veil_alpha > 0.0) {
        CGContextSaveGState(ctx);
        // Over a freshly cleared transparent backing store, copy produces the exact same
        // premultiplied pixels as source-over without reading back 14.7 MP to alpha-blend.
        if (over_clear) CGContextSetBlendMode(ctx, kCGBlendModeCopy);
        CGContextSetRGBFillColor(ctx, 0.0, 0.0, 0.0, veil_alpha);
        if (!has_cut) {
            CGContextFillRect(ctx, bounds);
        } else {
            CGMutablePathRef path = CGPathCreateMutable();
            CGPathAddRect(path, NULL, bounds);
            CGPathRef hole = hg_squircle(cut, rad);
            CGPathAddPath(path, NULL, hole);
            CGPathRelease(hole);
            CGContextAddPath(ctx, path);
            CGContextEOFillPath(ctx);
            CGPathRelease(path);
        }
        CGContextRestoreGState(ctx);
    }
    if (CGRectIsNull(stroke)) return;
    CGFloat hair = hex_rt_hair(scale);
    if (rad > 0.0) {
        hg_stroke(ctx, CGRectInset(stroke, -2.0 - hair, -2.0 - hair), rad + 2.0 + hair, hair, hg_black(0.30));
        hg_stroke(ctx, CGRectInset(stroke, -2.0, -2.0), rad + 2.0, 2.5, hg_white(0.96));
        return;
    }
    CGFloat x0 = hg_snap(CGRectGetMinX(stroke), scale), x1 = hg_snap(CGRectGetMaxX(stroke), scale), y0 = hg_snap(CGRectGetMinY(stroke), scale), y1 = hg_snap(CGRectGetMaxY(stroke), scale);
    CGRect edge = CGRectMake(x0, y0, x1 - x0, y1 - y0);
    hg_stroke(ctx, CGRectInset(edge, -1.0 - hair, -1.0 - hair), 0.0, hair, hg_black(0.32));
    hg_stroke(ctx, CGRectInset(edge, -1.0, -1.0), 0.0, 1.0, hg_white(0.96));
    CGFloat arm = MIN(12.0, MIN(edge.size.width, edge.size.height) * 0.4), w = 2.5;
    if (arm < 4.0) return;
    CGContextSetFillColorWithColor(ctx, hg_white(1.0).CGColor);
    for (int i = 0; i < 4; i++) { // each bracket hugs the outside of its corner, so it never covers what is selected
        BOOL right = (i & 1) != 0, top = (i & 2) != 0;
        CGFloat cx = right ? x1 : x0 - w, cy = top ? y1 : y0 - w;
        CGContextFillRect(ctx, CGRectMake(right ? x1 - arm : x0 - w, cy, arm + w, w));
        CGContextFillRect(ctx, CGRectMake(cx, top ? y1 - arm : y0 - w, w, arm + w));
    }
}

static inline void hex_rt_add_cursor_rects(NSView *view, CGRect toolbar_frame, BOOL has_toolbar) {
    CGRect b = NSRectToCGRect(view.bounds);
    NSCursor *blank = hex_rt_blank_cursor();
    if (!has_toolbar || CGRectIsEmpty(toolbar_frame)) {
        [view addCursorRect:view.bounds cursor:blank];
        return;
    }
    CGRect tb = CGRectIntersection(b, toolbar_frame);
    if (CGRectIsEmpty(tb)) {
        [view addCursorRect:view.bounds cursor:blank];
        return;
    }
    // Four non-overlapping strips around the toolbar so cursor rects never collide.
    CGRect strips[4] = {
        CGRectMake(b.origin.x, b.origin.y, b.size.width, tb.origin.y - b.origin.y),
        CGRectMake(b.origin.x, CGRectGetMaxY(tb), b.size.width, CGRectGetMaxY(b) - CGRectGetMaxY(tb)),
        CGRectMake(b.origin.x, tb.origin.y, tb.origin.x - b.origin.x, tb.size.height),
        CGRectMake(CGRectGetMaxX(tb), tb.origin.y, CGRectGetMaxX(b) - CGRectGetMaxX(tb), tb.size.height),
    };
    for (int i = 0; i < 4; i++) {
        if (strips[i].size.width > 0.0 && strips[i].size.height > 0.0) {
            [view addCursorRect:NSRectFromCGRect(strips[i]) cursor:blank];
        }
    }
    [view addCursorRect:NSRectFromCGRect(tb) cursor:[NSCursor arrowCursor]];
}

// Show the 104 pt pixel loupe only while Control is held so it never crowds the crosshair
// and does not collide with Option (dictation), Shift, or Space (mode toggle).
static inline BOOL hex_rt_loupe_from_flags(NSEventModifierFlags flags) {
    return (flags & NSEventModifierFlagControl) != 0;
}

static inline CGImageRef hex_rt_loupe_image(uint64_t mode, CGSize screen, CGImageRef frozen, BOOL show_loupe) {
    return (show_loupe && mode == 0 && screen.width > HEX_RT_LOUPE * 4.0) ? frozen : NULL;
}

static inline void hex_rt_draw_overlay_opts(CGContextRef ctx, uint64_t mode, CGRect bounds, CGFloat veil_alpha,
                                            BOOL over_clear, BOOL has_cut, CGRect cut, CGRect stroke, CGRect anchor_ak,
                                            NSString *badge, BOOL area_drag, BOOL dragging, BOOL has_cursor,
                                            BOOL over_toolbar, NSPoint cursor_ak, NSPoint drag_start_ak, CGFloat scale,
                                            CGImageRef frozen, BOOL show_loupe, BOOL show_cursor_info) {
    hex_rt_draw_selection_chrome(ctx, bounds, has_cut, cut, stroke, veil_alpha, over_clear,
                                 mode == 1 ? 12.0 : mode == 2 ? 10.0 : 0.0, scale);
    CGSize screen = bounds.size;
    CGPoint ptr_tl = CGPointMake(cursor_ak.x - bounds.origin.x, screen.height - (cursor_ak.y - bounds.origin.y));
    BOOL is_area_mode = (mode == 0 || mode == 3 || mode == 4);
    CGImageRef shot = hex_rt_loupe_image(mode, screen, frozen, show_loupe);

    if (has_cursor && !over_toolbar) {
        if (!is_area_mode) hex_rt_draw_window_pointer(ctx, ptr_tl, screen.height, scale);
        else if (!dragging) hex_rt_draw_reticle(ctx, mode, ptr_tl, screen, scale);
    }
    if (hex_picker_show_ocr_tag(mode, has_cursor ? 1 : 0, over_toolbar ? 1 : 0)) {
        CGPoint drag_tl = CGPointMake(drag_start_ak.x - bounds.origin.x,
                                      screen.height - (drag_start_ak.y - bounds.origin.y));
        hex_rt_draw_ocr_tag(ctx, ptr_tl, dragging, drag_tl, screen, scale);
    }

    BOOL show_badge = (hex_picker_show_floating_badge(mode) != 0);
    if (show_badge && !CGRectIsNull(anchor_ak) && badge.length > 0) {
        CGRect rel_ak = CGRectOffset(anchor_ak, -bounds.origin.x, -bounds.origin.y);
        CGRect target_tl = hex_rt_to_tl(rel_ak, screen.height);
        BOOL use_ptr = area_drag && has_cursor;
        if (!area_drag || show_cursor_info) {
            hex_rt_draw_badge(ctx, badge, target_tl, screen, use_ptr, ptr_tl, area_drag, scale, use_ptr ? shot : NULL);
        } else if (use_ptr && shot) {
            CGRect at = hex_rt_place_badge(target_tl, CGSizeMake(HEX_RT_LOUPE, HEX_RT_LOUPE), screen, YES, ptr_tl, HEX_RT_READOUT_GAP);
            hex_rt_draw_loupe(ctx, shot, ptr_tl, screen, at, scale);
        }
    } else if (show_badge && is_area_mode && !dragging && has_cursor && !over_toolbar) {
        // Text (mode 4) keeps its compact tag beside the pointer instead (Hex #4320).
        if (show_cursor_info) {
            long px_i = lround(hex_pg_clamp(ptr_tl.x, 0.0, screen.width));
            long py_i = lround(hex_pg_clamp(ptr_tl.y, 0.0, screen.height));
            NSString *coord = [NSString stringWithFormat:@"%ld, %ld", px_i, py_i];
            hex_rt_draw_badge(ctx, coord, CGRectMake(ptr_tl.x, ptr_tl.y, 0.0, 0.0), screen, YES, ptr_tl, YES, scale, shot);
        } else if (shot) {
            CGRect at = hex_rt_place_badge(CGRectMake(ptr_tl.x, ptr_tl.y, 0.0, 0.0),
                                           CGSizeMake(HEX_RT_LOUPE, HEX_RT_LOUPE), screen, YES, ptr_tl, HEX_RT_READOUT_GAP);
            hex_rt_draw_loupe(ctx, shot, ptr_tl, screen, at, scale);
        }
    }
#ifndef HEX_PARITY_SNAPSHOT
    if (mode == 3 && !dragging && !has_cut && has_cursor && !over_toolbar && screen.height > 96.0) {
        NSString *hint = @"Drag to record an area   ·   Space for full screen   ·   Esc to cancel";
        CGFloat px = 16.0, ph = 32.0, tw = MIN(hg_text_w(hint, HG_F_LEAD), screen.width - 24.0 - 2.0 * px);
        CGRect pill = CGRectMake(bounds.origin.x + floor((screen.width - tw) * 0.5 - px), bounds.origin.y + 56.0, tw + 2.0 * px, ph);
        if (tw < 40.0) return;
        hg_draw_plate(ctx, pill, ph * 0.5);
        hg_text(ctx, hint, HG_F_LEAD, pill.origin.x + px, CGRectGetMidY(pill), tw + 0.5, -1, hg_white(0.88));
    }
#endif
}

static inline void hex_rt_draw_overlay_ex(CGContextRef ctx, uint64_t mode, CGRect bounds, CGFloat veil_alpha,
                                          BOOL over_clear, BOOL has_cut, CGRect cut, CGRect stroke, CGRect anchor_ak,
                                          NSString *badge, BOOL area_drag, BOOL dragging, BOOL has_cursor,
                                          BOOL over_toolbar, NSPoint cursor_ak, NSPoint drag_start_ak, CGFloat scale,
                                          CGImageRef frozen, BOOL show_loupe) {
    hex_rt_draw_overlay_opts(ctx, mode, bounds, veil_alpha, over_clear, has_cut, cut, stroke, anchor_ak, badge,
                             area_drag, dragging, has_cursor, over_toolbar, cursor_ak, drag_start_ak, scale,
                             frozen, show_loupe, YES);
}

static inline void hex_rt_draw_overlay(CGContextRef ctx, uint64_t mode, CGRect bounds, CGFloat veil_alpha,
                                       BOOL has_cut, CGRect cut, CGRect stroke, CGRect anchor_ak, NSString *badge,
                                       BOOL area_drag, BOOL dragging, BOOL has_cursor, BOOL over_toolbar,
                                       NSPoint cursor_ak, CGFloat scale, CGImageRef frozen, BOOL show_loupe) {
    hex_rt_draw_overlay_ex(ctx, mode, bounds, veil_alpha, NO, has_cut, cut, stroke, anchor_ak, badge,
                           area_drag, dragging, has_cursor, over_toolbar, cursor_ak, cursor_ak, scale, frozen, show_loupe);
}

static inline BOOL hex_rt_show_frozen(uint64_t mode) {
    return mode == 0 || mode == 2 || mode == 4;
}

// Places a dedicated layer-hosting backdrop view behind `overlay` so Core Animation composites the
// frozen screenshot on the GPU once instead of re-blitting it in `drawRect:` on every pointer event.
static inline NSView *hex_rt_make_frozen_host(NSView *overlay, CALayer * __strong *out_layer) {
    NSView *root = [[NSView alloc] initWithFrame:overlay.frame];
    root.wantsLayer = YES;
    root.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    root.layer.opaque = NO;
    root.layer.backgroundColor = NSColor.clearColor.CGColor;

    NSView *frozen = [[NSView alloc] initWithFrame:root.bounds];
    frozen.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    CALayer *layer = [CALayer layer];
    frozen.layer = layer;
    frozen.wantsLayer = YES;
    layer.contentsGravity = kCAGravityResize;
    layer.magnificationFilter = kCAFilterNearest;
    layer.minificationFilter = kCAFilterNearest;
    layer.opaque = NO;
    layer.hidden = YES;
    layer.actions = @{
        @"contents": [NSNull null],
        @"hidden": [NSNull null],
        @"bounds": [NSNull null],
        @"position": [NSNull null],
    };
    [root addSubview:frozen];

    overlay.frame = root.bounds;
    overlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [root addSubview:overlay];

    if (out_layer) *out_layer = layer;
    return root;
}

static inline void hex_rt_sync_frozen_layer(CALayer *layer, CGImageRef img, BOOL show) {
    if (!layer) return;
    id want = (show && img) ? (__bridge id)img : nil;
    if (layer.contents != want) layer.contents = want;
    BOOL hide = (want == nil);
    if (layer.hidden != hide) layer.hidden = hide;
}

static inline void hex_rt_release_frozen(CGImageRef *img, CALayer * __strong *layer, BOOL detach_layer) {
    if (img && *img) {
        CGImageRelease(*img);
        *img = NULL;
    }
    if (layer && *layer) {
        hex_rt_sync_frozen_layer(*layer, NULL, NO);
        if (detach_layer) *layer = nil;
    }
}

// Bounding rect (AppKit bottom-left, clamped to `bounds`) covering the local reticle or window
// pointer, OCR tag, quadrant-flipped coordinate/size readout, optional loupe, and their shadows.
static inline CGRect hex_rt_cursor_dirty_rect(CGRect bounds, NSPoint cursor_ak, BOOL with_loupe) {
    CGFloat pad = with_loupe ? 40.0 : 28.0;
    CGFloat rx = MAX(HEX_RT_READOUT_GAP + 160.0, HEX_RT_OCR_TAG_OFFSET + HEX_RT_OCR_TAG_W + 1.0) + pad;
    CGFloat body_h = with_loupe ? (HEX_RT_LOUPE + 8.0 + HEX_RT_READOUT_H) : HEX_RT_READOUT_H;
    CGFloat ry = MAX(HEX_RT_READOUT_GAP + body_h, HEX_RT_OCR_TAG_OFFSET + HEX_RT_OCR_TAG_H + 1.0) + pad;
    CGRect r = CGRectMake(cursor_ak.x - rx, cursor_ak.y - ry, rx * 2.0, ry * 2.0);
    return CGRectIntersection(CGRectIntegral(r), bounds);
}

static inline CGRect hex_rt_drag_dirty_rect(CGRect bounds, BOOL old_has, CGRect old_sel, NSPoint old_pt,
                                            BOOL new_has, CGRect new_sel, NSPoint new_pt, BOOL with_loupe) {
    CGRect dirty = CGRectUnion(hex_rt_cursor_dirty_rect(bounds, old_pt, with_loupe),
                               hex_rt_cursor_dirty_rect(bounds, new_pt, with_loupe));
    if (old_has) dirty = CGRectUnion(dirty, CGRectInset(old_sel, -8.0, -8.0));
    if (new_has) dirty = CGRectUnion(dirty, CGRectInset(new_sel, -8.0, -8.0));
    return CGRectIntersection(CGRectIntegral(dirty), bounds);
}

static inline void hex_rt_invalidate_cursor_move(NSView *view, BOOL old_has, BOOL old_over, NSPoint old_pt,
                                                 BOOL new_has, BOOL new_over, NSPoint new_pt, BOOL with_loupe) {
    // Full redraw on visibility or toolbar transitions so the mode-3 hint pill stays in sync.
    if (old_has != new_has || old_over != new_over) {
        [view setNeedsDisplay:YES];
        return;
    }
    if (!new_has || new_over) return;
    CGRect b = NSRectToCGRect(view.bounds);
    CGRect dirty = CGRectUnion(hex_rt_cursor_dirty_rect(b, old_pt, with_loupe),
                               hex_rt_cursor_dirty_rect(b, new_pt, with_loupe));
    if (!CGRectIsEmpty(dirty)) [view setNeedsDisplayInRect:NSRectFromCGRect(dirty)];
}

static inline void hex_rt_apply_drag(NSView *view, NSPoint start, NSPoint old_pt, NSPoint cur,
                                     BOOL is_rec, BOOL with_loupe, NSRect *sel, BOOL *has_sel) {
    CGRect b = NSRectToCGRect(view.bounds);
    BOOL old_has = *has_sel;
    CGRect old_sel = NSRectToCGRect(*sel);
    double rx = 0.0, ry = 0.0, rw = 0.0, rh = 0.0;
    if (hex_picker_finalize_rect(start.x, start.y, cur.x, cur.y, b.size.width, b.size.height,
                                 is_rec ? 1 : 0, &rx, &ry, &rw, &rh)) {
        *sel = NSMakeRect(rx, ry, rw, rh);
        *has_sel = YES;
    } else {
        *sel = NSZeroRect;
        *has_sel = NO;
    }
    CGRect dirty = hex_rt_drag_dirty_rect(b, old_has, old_sel, old_pt,
                                          *has_sel, NSRectToCGRect(*sel), cur, with_loupe);
    if (!CGRectIsEmpty(dirty)) [view setNeedsDisplayInRect:NSRectFromCGRect(dirty)];
}

static inline void hex_rt_draw_bg(CGContextRef ctx, CGRect b, CGImageRef frozen, BOOL show_frozen) {
    if (show_frozen && frozen) {
        CGContextSaveGState(ctx);
        CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
        CGContextDrawImage(ctx, b, frozen);
        CGContextRestoreGState(ctx);
    } else {
        CGContextClearRect(ctx, b);
    }
}

static inline NSString *hex_rt_area_selection(CGRect sel, CGRect b, BOOL dragging, CGRect *out_rect) {
    if (sel.size.width <= 0.0 || sel.size.height <= 0.0) return nil;
    // Keep tiny sub-point positive-area drags visible with a >= 1 pt cutout (Hex #4152).
    CGFloat vw = dragging ? MAX(1.0, sel.size.width) : sel.size.width;
    CGFloat vh = dragging ? MAX(1.0, sel.size.height) : sel.size.height;
    CGFloat vx = MIN(sel.origin.x, MAX(b.origin.x, b.origin.x + b.size.width - vw));
    CGFloat vy = MIN(sel.origin.y, MAX(b.origin.y, b.origin.y + b.size.height - vh));
    if (out_rect) *out_rect = CGRectMake(vx, vy, vw, vh);
    return [NSString stringWithFormat:@"%.0f × %.0f", MAX(1.0, sel.size.width), MAX(1.0, sel.size.height)];
}

#ifdef HEX_PARITY_SNAPSHOT
static inline void hex_rt_draw_backdrop_grid(CGContextRef ctx, CGRect b, BOOL dark) {
    CGContextSaveGState(ctx);
    if (dark) CGContextSetRGBFillColor(ctx, 0.11, 0.11, 0.12, 1.0);
    else      CGContextSetRGBFillColor(ctx, 0.92, 0.92, 0.93, 1.0);
    CGContextFillRect(ctx, b);
    CGContextSetLineWidth(ctx, 1.0);
    for (int major = 0; major < 2; major++) {
        CGFloat step = major ? 64.0 : 16.0;
        CGFloat alpha = major ? 0.12 : 0.055;
        if (dark) CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, alpha);
        else      CGContextSetRGBStrokeColor(ctx, 0.0, 0.0, 0.0, alpha);
        for (CGFloat x = 0.0; x <= b.size.width; x += step) {
            CGContextMoveToPoint(ctx, b.origin.x + x + 0.5, b.origin.y);
            CGContextAddLineToPoint(ctx, b.origin.x + x + 0.5, CGRectGetMaxY(b));
        }
        for (CGFloat y = 0.0; y <= b.size.height; y += step) {
            CGContextMoveToPoint(ctx, b.origin.x, b.origin.y + y + 0.5);
            CGContextAddLineToPoint(ctx, CGRectGetMaxX(b), b.origin.y + y + 0.5);
        }
        CGContextStrokePath(ctx);
    }
    CGContextRestoreGState(ctx);
}

static inline void hex_rt_draw_snapshot(NSView *view, uint64_t mode, BOOL dragging, CGRect sel, NSPoint cursor, BOOL dark) {
    CGContextRef ctx = [[NSGraphicsContext currentContext] CGContext];
    if (!ctx) return;
    CGRect b = NSRectToCGRect(view.bounds), cut = CGRectNull;
    hex_rt_draw_backdrop_grid(ctx, b, dark);
    NSString *badge = (dragging && sel.size.width > 0.0 && sel.size.height > 0.0)
        ? hex_rt_area_selection(sel, b, YES, &cut) : nil;
    BOOL hasCut = !CGRectIsNull(cut);
    BOOL areaDrag = (mode == 0 || mode == 3 || mode == 4) && hasCut;
    CGFloat scale = (view.window && view.window.backingScaleFactor > 0.0) ? view.window.backingScaleFactor : 2.0;
    NSPoint start = cursor;
    if (dragging && hasCut) {
        start = NSMakePoint(cursor.x < CGRectGetMidX(sel) ? CGRectGetMaxX(sel) : CGRectGetMinX(sel),
                            cursor.y < CGRectGetMidY(sel) ? CGRectGetMaxY(sel) : CGRectGetMinY(sel));
    }
    hex_rt_draw_overlay_ex(ctx, mode, b, hasCut ? 0.34 : 0.0, NO, hasCut, cut, cut, cut, areaDrag ? badge : nil,
                           areaDrag, dragging, YES, NO, cursor, start, scale, NULL, NO);
}
#endif

#endif