// Shared pure-C geometry helper for Blood Hex's interactive screen picker (Hex #4152 / #4182).
// Shot and Copy Text (is_record == 0) accept any positive-area drag and reject zero-area clicks.
// Record (is_record != 0) snaps any axis shorter than 36 pt to min(36, limit), growing from the
// press point in the drag direction and shifting inward only to stay inside [0, limit].
#ifndef HEX_SCREEN_PICKER_GEOM_H
#define HEX_SCREEN_PICKER_GEOM_H

#include <math.h>
#include <stddef.h>
#include <stdint.h>

#define HEX_PICKER_MIN_RECORD_SIDE 36.0
#define HEX_PICKER_MODE_OCR 4u
#define HEX_PICKER_MODE_RECORD_WINDOW 5u
#define HEX_PICKER_FLAG_WINDOW 4u
#define HEX_PICKER_OCR_TAG_OFFSET 5.0
#define HEX_PICKER_OCR_TAG_W 22.0
#define HEX_PICKER_OCR_TAG_H 16.0
#define HEX_PICKER_BADGE_MARGIN 8.0
#define HEX_PICKER_BAR_MARGIN 12.0
#define HEX_PICKER_BAR_TOP_INSET 64.0
#define HEX_PICKER_POS_TOP 0u
#define HEX_PICKER_POS_BOTTOM 1u
#define HEX_PICKER_POS_CENTER 2u
#define HEX_PICKER_POS_CUSTOM 3u

// Maps a picker commit into its reported mode and record flags (bit 0 mic, bit 1 sys, bit 2 window target).
static inline uint64_t hex_picker_record_confirm(uint64_t mode, int rec_window, int rec_mic, int rec_sys, uint64_t *out_mode) {
    int is_rec_win = (mode == 1u && rec_window != 0);
    uint64_t reported = is_rec_win ? 3u : mode;
    if (out_mode) *out_mode = reported;
    if (reported != 3u) return 0u;
    return (rec_mic ? 1u : 0u) | (rec_sys ? 2u : 0u) | (is_rec_win ? HEX_PICKER_FLAG_WINDOW : 0u);
}

static inline double hex_pg_clamp(double v, double lo, double hi) {
    if (v < lo) return lo;
    if (v > hi) return hi;
    return v;
}

static inline unsigned long long hex_picker_normalize_timer(unsigned long long s) {
    return (s == 0ull || s == 2ull || s == 3ull || s == 5ull || s == 10ull) ? s : 0ull;
}

// Computes the clamped origin range [min_x, max_x] x [min_y, max_y] (AppKit bottom-left
// local coords) for a toolbar of size (bar_w, bar_h) inside visibleFrame (vx, vy, vw, vh).
static inline void hex_picker_bar_bounds(
    double bar_w, double bar_h,
    double vx, double vy, double vw, double vh, double margin,
    double *min_x, double *max_x, double *min_y, double *max_y
) {
    double m = (isfinite(margin) && margin >= 0.0) ? margin : 0.0;
    double bw = (isfinite(bar_w) && bar_w > 0.0) ? bar_w : 0.0;
    double bh = (isfinite(bar_h) && bar_h > 0.0) ? bar_h : 0.0;
    double rx = isfinite(vx) ? vx : 0.0;
    double ry = isfinite(vy) ? vy : 0.0;
    double rw = (isfinite(vw) && vw > 0.0) ? vw : 0.0;
    double rh = (isfinite(vh) && vh > 0.0) ? vh : 0.0;
    double lo_x = rx + m, hi_x = rx + rw - m - bw;
    if (hi_x < lo_x) { lo_x = hi_x = rx + (rw - bw) * 0.5; }
    double lo_y = ry + m, hi_y = ry + rh - m - bh;
    if (hi_y < lo_y) { lo_y = hi_y = ry + (rh - bh) * 0.5; }
    if (min_x) *min_x = lo_x;
    if (max_x) *max_x = hi_x;
    if (min_y) *min_y = lo_y;
    if (max_y) *max_y = hi_y;
}

static inline void hex_picker_bar_clamp(
    double x, double y, double bar_w, double bar_h,
    double vx, double vy, double vw, double vh, double margin,
    double *ox, double *oy
) {
    double lo_x = 0.0, hi_x = 0.0, lo_y = 0.0, hi_y = 0.0;
    hex_picker_bar_bounds(bar_w, bar_h, vx, vy, vw, vh, margin, &lo_x, &hi_x, &lo_y, &hi_y);
    double cx = isfinite(x) ? hex_pg_clamp(round(x), lo_x, hi_x) : lo_x + (hi_x - lo_x) * 0.5;
    double cy = isfinite(y) ? hex_pg_clamp(round(y), lo_y, hi_y) : hi_y;
    if (ox) *ox = cx;
    if (oy) *oy = cy;
}

static inline void hex_picker_bar_to_norm(
    double x, double y, double bar_w, double bar_h,
    double vx, double vy, double vw, double vh, double margin,
    double *nx, double *ny
) {
    double lo_x = 0.0, hi_x = 0.0, lo_y = 0.0, hi_y = 0.0;
    hex_picker_bar_bounds(bar_w, bar_h, vx, vy, vw, vh, margin, &lo_x, &hi_x, &lo_y, &hi_y);
    double ux = (hi_x > lo_x && isfinite(x)) ? hex_pg_clamp((x - lo_x) / (hi_x - lo_x), 0.0, 1.0) : 0.5;
    double uy = (hi_y > lo_y && isfinite(y)) ? hex_pg_clamp((y - lo_y) / (hi_y - lo_y), 0.0, 1.0) : 0.5;
    if (nx) *nx = ux;
    if (ny) *ny = uy;
}

static inline void hex_picker_bar_resolve(
    unsigned long long pos_kind, double nx, double ny,
    double anchor_w, double bar_w, double bar_h, double host_h,
    double vx, double vy, double vw, double vh, double margin,
    double *ox, double *oy
) {
    double lo_x = 0.0, hi_x = 0.0, lo_y = 0.0, hi_y = 0.0;
    hex_picker_bar_bounds(bar_w, bar_h, vx, vy, vw, vh, margin, &lo_x, &hi_x, &lo_y, &hi_y);
    double aw = (isfinite(anchor_w) && anchor_w > 0.0) ? anchor_w : bar_w;
    double x = floor(vx + (vw - aw) * 0.5);
    double y = (isfinite(host_h) ? host_h : (vy + vh)) - HEX_PICKER_BAR_TOP_INSET - bar_h;
    if (pos_kind == HEX_PICKER_POS_BOTTOM) {
        y = vy + margin;
    } else if (pos_kind == HEX_PICKER_POS_CENTER) {
        y = floor(vy + (vh - bar_h) * 0.5);
    } else if (pos_kind == HEX_PICKER_POS_CUSTOM) {
        double ux = isfinite(nx) ? hex_pg_clamp(nx, 0.0, 1.0) : 0.5;
        double uy = isfinite(ny) ? hex_pg_clamp(ny, 0.0, 1.0) : 0.5;
        x = lo_x + ux * (hi_x - lo_x);
        y = lo_y + uy * (hi_y - lo_y);
    }
    hex_picker_bar_clamp(x, y, bar_w, bar_h, vx, vy, vw, vh, margin, ox, oy);
}

static inline void hex_pg_axis(double start, double end, double limit, int is_record, double *origin, double *length) {
    double len = fabs(end - start);
    if (!is_record || len >= HEX_PICKER_MIN_RECORD_SIDE) {
        *origin = (start < end) ? start : end;
        *length = len;
        return;
    }
    double snapped = (HEX_PICKER_MIN_RECORD_SIDE < limit) ? HEX_PICKER_MIN_RECORD_SIDE : limit;
    double orig = (end < start) ? (start - snapped) : start;
    *origin = hex_pg_clamp(orig, 0.0, limit - snapped);
    *length = snapped;
}

static inline int hex_picker_finalize_rect(
    double sx, double sy, double ex, double ey,
    double bw, double bh, int is_record,
    double *ox, double *oy, double *ow, double *oh
) {
    if (!isfinite(sx) || !isfinite(sy) || !isfinite(ex) || !isfinite(ey) || !isfinite(bw) || !isfinite(bh)) return 0;
    if (!(bw > 0.0) || !(bh > 0.0)) return 0;
    double ax = hex_pg_clamp(sx, 0.0, bw);
    double ay = hex_pg_clamp(sy, 0.0, bh);
    double bx = hex_pg_clamp(ex, 0.0, bw);
    double by = hex_pg_clamp(ey, 0.0, bh);
    if (ax == bx || ay == by) return 0;
    double x = 0.0, y = 0.0, w = 0.0, h = 0.0;
    hex_pg_axis(ax, bx, bw, is_record, &x, &w);
    hex_pg_axis(ay, by, bh, is_record, &y, &h);
    if (ox) *ox = x;
    if (oy) *oy = y;
    if (ow) *ow = w;
    if (oh) *oh = h;
    return 1;
}

static inline int hex_picker_is_click(
    double sx, double sy, double ex, double ey, double bw, double bh
) {
    if (!isfinite(sx) || !isfinite(sy) || !isfinite(ex) || !isfinite(ey) || !isfinite(bw) || !isfinite(bh)) return 0;
    if (!(bw > 0.0) || !(bh > 0.0)) return 0;
    double ax = hex_pg_clamp(sx, 0.0, bw), ay = hex_pg_clamp(sy, 0.0, bh);
    double bx = hex_pg_clamp(ex, 0.0, bw), by = hex_pg_clamp(ey, 0.0, bh);
    return (fabs(ax - bx) < 1.0 && fabs(ay - by) < 1.0) ? 1 : 0;
}

static inline int hex_picker_crop_span(
    double start, double len, double origin, double scale, size_t limit,
    size_t *out_first, size_t *out_end
) {
    if (limit == 0 || !isfinite(scale) || scale <= 0.0) return 0;
    double lo = (start - origin) * scale;
    double hi = (start + len - origin) * scale;
    double pixels = (double)limit;
    if (!isfinite(lo) || !isfinite(hi) || hi <= 0.0 || lo >= pixels) return 0;
    size_t first = (size_t)hex_pg_clamp(round(lo), 0.0, pixels);
    size_t end = (size_t)hex_pg_clamp(round(hi), 0.0, pixels);
    if (end <= first) {
        size_t px = (size_t)hex_pg_clamp(floor(lo), 0.0, (double)(limit - 1u));
        first = px;
        end = px + 1u;
    }
    if (out_first) *out_first = first;
    if (out_end) *out_end = end;
    return 1;
}

// Compact OCR pointer tag visibility (Hex #4320): stays mounted through idle, press, and drag
// in Text mode (4) while the pointer is on screen and outside the toolbar.
static inline int hex_picker_show_ocr_tag(uint64_t mode, int has_cursor, int over_toolbar) {
    return (mode == HEX_PICKER_MODE_OCR && has_cursor && !over_toolbar) ? 1 : 0;
}

// Text mode (4) uses its compact OCR pointer tag instead of the floating readout pill
// (both idle coordinates and the W x H area-drag pill, Hex #4320).
static inline int hex_picker_show_floating_badge(uint64_t mode) {
    return (mode != HEX_PICKER_MODE_OCR) ? 1 : 0;
}

static inline int hex_pg_flip_axis(double p, double reach, double limit, int prefer_before) {
    if (prefer_before) return (p - reach >= HEX_PICKER_BADGE_MARGIN) ? 1 : 0;
    return (p + reach > limit - HEX_PICKER_BADGE_MARGIN) ? 1 : 0;
}

// Top-left display-local coordinates (y grows downward): flips the OCR tag outside backward
// drags (left/up) and inward when it would cross a display edge (Hex #4320).
static inline void hex_picker_ocr_tag_flip(
    double px, double py, int has_drag, double dx, double dy,
    double sw, double sh, int *flip_x, int *flip_y
) {
    int prefer_left = (has_drag && isfinite(dx) && px < dx) ? 1 : 0;
    int prefer_up = (has_drag && isfinite(dy) && py < dy) ? 1 : 0;
    int fx = hex_pg_flip_axis(px, HEX_PICKER_OCR_TAG_OFFSET + HEX_PICKER_OCR_TAG_W, sw, prefer_left);
    int fy = hex_pg_flip_axis(py, HEX_PICKER_OCR_TAG_OFFSET + HEX_PICKER_OCR_TAG_H, sh, prefer_up);
    if (flip_x) *flip_x = fx;
    if (flip_y) *flip_y = fy;
}

// Top-left display-local rect for the compact OCR tag anchored at pixel-snapped (cx, cy),
// using raw pointer (px, py) and optional drag origin (dx, dy) for flip decisions.
static inline void hex_picker_ocr_tag_rect_tl(
    double px, double py, double cx, double cy,
    int has_drag, double dx, double dy, double sw, double sh,
    double *ox, double *oy, double *ow, double *oh
) {
    int fx = 0, fy = 0;
    hex_picker_ocr_tag_flip(px, py, has_drag, dx, dy, sw, sh, &fx, &fy);
    double tx = fx ? (cx - HEX_PICKER_OCR_TAG_OFFSET - HEX_PICKER_OCR_TAG_W)
                   : (cx + HEX_PICKER_OCR_TAG_OFFSET);
    double ty = fy ? (cy - HEX_PICKER_OCR_TAG_OFFSET - HEX_PICKER_OCR_TAG_H)
                   : (cy + HEX_PICKER_OCR_TAG_OFFSET);
    if (ox) *ox = tx;
    if (oy) *oy = ty;
    if (ow) *ow = HEX_PICKER_OCR_TAG_W;
    if (oh) *oh = HEX_PICKER_OCR_TAG_H;
}

#ifdef __OBJC__
#import <CoreGraphics/CoreGraphics.h>
#ifdef __cplusplus
extern "C" {
#endif
// Consumes the pending frozen pre-input display snapshot staged when the picker committed
// a still/OCR selection (Hex #4076). `mode` uses screen_capture_mac conventions: 0 = full
// screen, 2 = area crop in global CG display points. Returns an owned CGImageRef (+1) or NULL.
CGImageRef hex_mac_picker_take_frozen_image(uint64_t mode, uint64_t display_id,
                                            CGRect global_rect_cg, uint64_t scale_1x) CF_RETURNS_RETAINED;
void hex_mac_picker_discard_frozen_images(void);
#ifdef __cplusplus
}
#endif

typedef struct { uint64_t display_id; CGImageRef image; CGRect bounds_cg; } HexFrozenEntry;

static inline size_t hex_picker_select_frozen(const HexFrozenEntry *entries, size_t count,
                                              uint64_t mode, uint64_t req_id, CGRect rect_cg) {
    if (!entries || count == 0) return SIZE_MAX;
    if (req_id != 0) {
        for (size_t i = 0; i < count; i++) { if (entries[i].display_id == req_id) return i; }
        return SIZE_MAX;
    }
    if (mode == 2) {
        size_t best = SIZE_MAX; CGFloat best_area = 0.0;
        for (size_t i = 0; i < count; i++) {
            CGRect inter = CGRectIntersection(entries[i].bounds_cg, rect_cg);
            if (CGRectIsNull(inter) || CGRectIsEmpty(inter)) continue;
            CGFloat area = inter.size.width * inter.size.height;
            if (area > best_area) { best_area = area; best = i; }
        }
        return best;
    }
    uint64_t main_id = (uint64_t)CGMainDisplayID();
    for (size_t i = 0; i < count; i++) { if (entries[i].display_id == main_id) return i; }
    return 0;
}

// Crops (when mode == 2) and optionally downscales a frozen display CGImageRef to 1x points.
// Consumes ownership of `src` (always releases or returns it); returns owned CGImageRef (+1) or NULL.
static inline CGImageRef hex_picker_crop_scale_image(
    CGImageRef src CF_CONSUMED, CGRect bounds_cg, uint64_t mode, CGRect global_rect_cg, uint64_t scale_1x
) CF_RETURNS_RETAINED {
    if (!src) return NULL;
    size_t img_w = CGImageGetWidth(src), img_h = CGImageGetHeight(src);
    if (img_w == 0 || img_h == 0 || !isfinite(bounds_cg.origin.x) || !isfinite(bounds_cg.origin.y) ||
        !isfinite(bounds_cg.size.width) || !isfinite(bounds_cg.size.height) ||
        bounds_cg.size.width <= 0.0 || bounds_cg.size.height <= 0.0) {
        CGImageRelease(src); return NULL;
    }
    double sx = (double)img_w / (double)bounds_cg.size.width;
    double sy = (double)img_h / (double)bounds_cg.size.height;
    if (!isfinite(sx) || !isfinite(sy) || sx <= 0.0 || sy <= 0.0) { CGImageRelease(src); return NULL; }
    CGImageRef cropped = src;
    double pt_w = (double)bounds_cg.size.width, pt_h = (double)bounds_cg.size.height;
    if (mode == 2) {
        if (!isfinite(global_rect_cg.origin.x) || !isfinite(global_rect_cg.origin.y) ||
            !isfinite(global_rect_cg.size.width) || !isfinite(global_rect_cg.size.height) ||
            global_rect_cg.size.width <= 0.0 || global_rect_cg.size.height <= 0.0) {
            CGImageRelease(src); return NULL;
        }
        CGRect clipped = CGRectIntersection(global_rect_cg, bounds_cg);
        size_t x0 = 0, x1 = 0, y0 = 0, y1 = 0;
        if (CGRectIsNull(clipped) || CGRectIsEmpty(clipped) ||
            !hex_picker_crop_span((double)global_rect_cg.origin.x, (double)global_rect_cg.size.width,
                                  (double)bounds_cg.origin.x, sx, img_w, &x0, &x1) ||
            !hex_picker_crop_span((double)global_rect_cg.origin.y, (double)global_rect_cg.size.height,
                                  (double)bounds_cg.origin.y, sy, img_h, &y0, &y1)) {
            CGImageRelease(src); return NULL;
        }
        pt_w = (double)clipped.size.width;
        pt_h = (double)clipped.size.height;
        if (x0 != 0 || y0 != 0 || x1 != img_w || y1 != img_h) {
            cropped = CGImageCreateWithImageInRect(
                src, CGRectMake((CGFloat)x0, (CGFloat)y0, (CGFloat)(x1 - x0), (CGFloat)(y1 - y0)));
            CGImageRelease(src);
            if (!cropped) return NULL;
        }
    }
    size_t cw = CGImageGetWidth(cropped), ch = CGImageGetHeight(cropped);
    size_t tw = (size_t)llround(hex_pg_clamp(pt_w, 1.0, 100000.0));
    size_t th = (size_t)llround(hex_pg_clamp(pt_h, 1.0, 100000.0));
    if (scale_1x != 0 && (cw > tw || ch > th)) {
        if (tw > cw) tw = cw;
        if (th > ch) th = ch;
        CGColorSpaceRef cs = CGImageGetColorSpace(cropped);
        BOOL owned_cs = NO;
        if (!cs || CGColorSpaceGetModel(cs) != kCGColorSpaceModelRGB || !CGColorSpaceSupportsOutput(cs)) {
            cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            owned_cs = YES;
        }
        CGContextRef ctx = cs ? CGBitmapContextCreate(
            NULL, tw, th, 8, 0, cs, kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst) : NULL;
        if (owned_cs && cs) CGColorSpaceRelease(cs);
        if (!ctx) { CGImageRelease(cropped); return NULL; }
        CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
        CGContextDrawImage(ctx, CGRectMake(0.0, 0.0, (CGFloat)tw, (CGFloat)th), cropped);
        CGImageRef scaled = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        CGImageRelease(cropped);
        return scaled;
    }
    return cropped;
}
#endif

// Single source of truth for whether a frozen display snapshot may be shown,
// sampled by the loupe, or staged for commit in picker `mode`.
static inline int hex_picker_frozen_active(uint64_t mode, uint64_t shot_timer) {
    if (mode == HEX_PICKER_MODE_OCR) return 1;
    if (mode == 0u || mode == 2u) return (shot_timer == 0u) ? 1 : 0;
    return 0;
}

// Returns 1 when a late frozen display snapshot may attach to a picker view.
// Rejects attachments after completion, when already frozen, during an active
// live drag (pinning the selection source at mouse-down), when desktop-icon
// visibility changed since the freeze started, or when frozen pixels are inactive.
static inline int hex_picker_can_attach_frozen(
    uint64_t mode, uint64_t shot_timer, int completed,
    int has_frozen, int dragging, int same_hide_icons
) {
    if (completed || has_frozen || dragging || !same_hide_icons) return 0;
    return hex_picker_frozen_active(mode, shot_timer);
}

// Max time a picker open may remain in phase 1 (awaiting freeze / main-thread present)
// before the poll watchdog cancels it so keyboard interception can never stay stuck (#4867).
#define HEX_PICKER_FREEZE_TIMEOUT_NS (3000000000ull)

// Returns 1 when an active picker tap state (phase 1 = freezing, phase 2 = visible) has
// outlived its UI or freeze deadline and must be cancelled.
static inline int hex_picker_is_stale(
    uint64_t phase, uint64_t open_ns, uint64_t now_ns,
    int has_live_ctrl, int has_visible_panel, int app_hidden
) {
    if (phase == 0u) return 0;
    if (phase == 1u) {
        return (open_ns != 0u && now_ns >= open_ns && (now_ns - open_ns) >= HEX_PICKER_FREEZE_TIMEOUT_NS) ? 1 : 0;
    }
    if (phase == 2u) {
        return (!has_live_ctrl || !has_visible_panel || app_hidden) ? 1 : 0;
    }
    return 1;
}

#endif