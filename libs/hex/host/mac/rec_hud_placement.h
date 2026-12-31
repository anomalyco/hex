// Pure shape-matched placement for the macOS recording HUD (ported from Hex #4318).
//
// Coordinate spaces:
//   - Display-local: origin at the screen's top-left corner, Y increasing downward.
//     Matches HexRecHudView (isFlipped = YES) and Rust Hex's `hud/placement.rs`.
//   - AppKit global: origin at the primary screen's bottom-left corner, Y increasing upward.
//     Matches NSScreen.{frame,visibleFrame} and NSWindow.frame.
//   - CG global:     origin at the primary screen's top-left corner, Y increasing downward.
//     Matches CGDisplayBounds, kCGWindowBounds, screen_picker_mac.m, and hex_mac_rec_hud_set_rect.
//
// Zero AppKit, clock, or I/O dependencies so native host tests run completely headless.
#ifndef HEX_REC_HUD_PLACEMENT_H
#define HEX_REC_HUD_PLACEMENT_H

#include <CoreGraphics/CoreGraphics.h>
#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Clears the 11 pt resize-handle hitbox overhang (RH_HANDLE_HIT = 22).
static const CGFloat RH_PLACE_GAP = 16.0;
// Inset inside the display's visibleFrame (clear of menu bar and Dock).
static const CGFloat RH_PLACE_MARGIN = 12.0;
// Reference height of the selection hint pill in #4318.
static const CGFloat RH_PLACE_HINT_H = 22.0;
// Air between the setup panel and the selection hint (or external dimension tag).
static const CGFloat RH_PLACE_HINT_CLEARANCE = 8.0;

typedef enum {
    // Boxy card with a side menu: below -> clear side (tie right) -> above -> any side -> inside.
    RH_PLACE_SETUP = 0,
    // Slim toolbar: below -> above -> clear side (tie right) -> any side -> inside.
    RH_PLACE_BAR = 1,
} RhPlacePref;

static inline bool rh_place_rect_finite(CGRect r) {
    return isfinite(r.origin.x) && isfinite(r.origin.y)
        && isfinite(r.size.width) && isfinite(r.size.height);
}

static inline bool rh_place_rect_valid(CGRect r) {
    return rh_place_rect_finite(r) && r.size.width > 0.0 && r.size.height > 0.0;
}

static inline bool rh_place_intersect(CGRect a, CGRect b, CGRect *out) {
    if (!rh_place_rect_finite(a) || !rh_place_rect_finite(b)) return false;
    CGFloat x = fmax(a.origin.x, b.origin.x);
    CGFloat y = fmax(a.origin.y, b.origin.y);
    CGFloat right = fmin(a.origin.x + a.size.width, b.origin.x + b.size.width);
    CGFloat bottom = fmin(a.origin.y + a.size.height, b.origin.y + b.size.height);
    CGFloat w = right - x;
    CGFloat h = bottom - y;
    if (!(w > 0.0 && h > 0.0)) return false;
    if (out) *out = CGRectMake(x, y, w, h);
    return true;
}

static inline CGRect rh_place_inset(CGRect r, CGFloat margin) {
    CGFloat ix = fmin(margin, r.size.width * 0.5);
    CGFloat iy = fmin(margin, r.size.height * 0.5);
    return CGRectMake(r.origin.x + ix, r.origin.y + iy, r.size.width - ix * 2.0, r.size.height - iy * 2.0);
}

static inline CGFloat rh_place_clamp_axis(CGFloat val, CGFloat size, CGFloat minV, CGFloat span) {
    CGFloat maxV = minV + span - size;
    if (maxV < minV) return minV + (span - size) * 0.5;
    return fmin(fmax(val, minV), maxV);
}

// Strict overlap of `a` with `b` expanded outward by `pad` on every side.
static inline bool rh_place_overlaps_padded(CGRect a, CGRect b, CGFloat pad) {
    return a.origin.x < b.origin.x + b.size.width + pad
        && a.origin.x + a.size.width > b.origin.x - pad
        && a.origin.y < b.origin.y + b.size.height + pad
        && a.origin.y + a.size.height > b.origin.y - pad;
}

// ---- Coordinate conversions ----

static inline CGRect rh_place_cg_to_appkit(CGRect cg, CGFloat primaryH) {
    return CGRectMake(cg.origin.x, primaryH - (cg.origin.y + cg.size.height), cg.size.width, cg.size.height);
}

static inline CGRect rh_place_appkit_to_cg(CGRect ak, CGFloat primaryH) {
    return CGRectMake(ak.origin.x, primaryH - (ak.origin.y + ak.size.height), ak.size.width, ak.size.height);
}

static inline CGRect rh_place_appkit_to_local(CGRect ak, CGRect screenAppKit) {
    CGFloat screenTop = screenAppKit.origin.y + screenAppKit.size.height;
    CGFloat rectTop = ak.origin.y + ak.size.height;
    return CGRectMake(ak.origin.x - screenAppKit.origin.x, screenTop - rectTop, ak.size.width, ak.size.height);
}

static inline CGRect rh_place_local_to_appkit(CGRect local, CGRect screenAppKit) {
    CGFloat screenTop = screenAppKit.origin.y + screenAppKit.size.height;
    return CGRectMake(screenAppKit.origin.x + local.origin.x,
                      screenTop - (local.origin.y + local.size.height),
                      local.size.width, local.size.height);
}

static inline CGRect rh_place_cg_to_local(CGRect cg, CGRect screenAppKit, CGFloat primaryH) {
    return rh_place_appkit_to_local(rh_place_cg_to_appkit(cg, primaryH), screenAppKit);
}

static inline CGRect rh_place_local_to_cg(CGRect local, CGRect screenAppKit, CGFloat primaryH) {
    return rh_place_appkit_to_cg(rh_place_local_to_appkit(local, screenAppKit), primaryH);
}

// ---- Display-local visible frame, target clipping & screen selection ----

// The display's visibleFrame in display-local top-left coordinates, clipped to
// the display frame. Falls back to the full display bounds when unusable.
static inline CGRect rh_place_local_visible_appkit(CGRect screenAppKit, CGRect visibleAppKit) {
    CGFloat dw = isfinite(screenAppKit.size.width) ? fmax(screenAppKit.size.width, 0.0) : 0.0;
    CGFloat dh = isfinite(screenAppKit.size.height) ? fmax(screenAppKit.size.height, 0.0) : 0.0;
    CGRect bounds = CGRectMake(0.0, 0.0, dw, dh);
    if (!rh_place_rect_finite(screenAppKit) || !rh_place_rect_finite(visibleAppKit)) return bounds;
    CGRect local = rh_place_appkit_to_local(visibleAppKit, screenAppKit);
    CGRect clipped = CGRectZero;
    return rh_place_intersect(local, bounds, &clipped) ? clipped : bounds;
}

// Converts an AppKit global target rect to display-local top-left coordinates,
// clipped to the display frame. Returns false when non-finite or empty after clipping.
static inline bool rh_place_local_target_appkit(CGRect screenAppKit, CGRect targetAppKit, CGRect *out) {
    if (!rh_place_rect_finite(screenAppKit) || !rh_place_rect_finite(targetAppKit)) return false;
    CGRect local = rh_place_appkit_to_local(targetAppKit, screenAppKit);
    return rh_place_intersect(local, CGRectMake(0.0, 0.0, screenAppKit.size.width, screenAppKit.size.height), out);
}

// Converts a CG global target rect to display-local top-left coordinates,
// clipped to the display frame. Returns false when non-finite or empty after clipping.
static inline bool rh_place_local_target_cg(CGRect screenAppKit, CGFloat primaryH, CGRect targetCG, CGRect *out) {
    if (!isfinite(primaryH) || !rh_place_rect_finite(targetCG)) return false;
    return rh_place_local_target_appkit(screenAppKit, rh_place_cg_to_appkit(targetCG, primaryH), out);
}

// Picks the screen with the largest positive intersection area with `targetAppKit`.
// Returns SIZE_MAX when no screen intersects (caller falls back to mainScreen).
static inline size_t rh_place_best_screen_index(const CGRect *screensAppKit, size_t count, CGRect targetAppKit) {
    if (!screensAppKit || count == 0 || !rh_place_rect_valid(targetAppKit)) return SIZE_MAX;
    size_t best = SIZE_MAX;
    double bestArea = 0.0;
    for (size_t i = 0; i < count; i++) {
        CGRect inter = CGRectZero;
        if (!rh_place_intersect(screensAppKit[i], targetAppKit, &inter)) continue;
        double area = (double)inter.size.width * (double)inter.size.height;
        if (area > bestArea) {
            bestArea = area;
            best = i;
        }
    }
    return best;
}

// ---- Core shape-matched anchoring (display-local top-left, Y-down) ----

typedef struct {
    CGRect rect;
    bool present;
    bool clear;
    CGFloat space;
} RhPlaceSide;

static inline RhPlaceSide rh_place_side_candidate(CGFloat x, CGFloat space, CGFloat cy,
                                                  CGFloat pw, CGFloat ph, CGFloat sy, CGFloat sh,
                                                  bool hasTag, CGRect topTag) {
    CGRect rect = CGRectMake(x, rh_place_clamp_axis(cy - ph * 0.5, ph, sy, sh), pw, ph);
    bool clear = true;
    if (hasTag && rh_place_overlaps_padded(rect, topTag, RH_PLACE_HINT_CLEARANCE)) {
        CGFloat belowTag = topTag.origin.y + topTag.size.height + RH_PLACE_HINT_CLEARANCE;
        if (belowTag >= sy && belowTag + ph <= sy + sh) {
            rect.origin.y = belowTag;
        } else {
            clear = false;
        }
    }
    return (RhPlaceSide){ rect, true, clear, space };
}

static inline bool rh_place_pick_side(RhPlaceSide r, RhPlaceSide l, bool requireClear, CGRect *out) {
    bool hasR = r.present && (!requireClear || r.clear);
    bool hasL = l.present && (!requireClear || l.clear);
    if (hasR && hasL) {
        *out = (r.space >= l.space) ? r.rect : l.rect;
        return true;
    }
    if (hasR) { *out = r.rect; return true; }
    if (hasL) { *out = l.rect; return true; }
    return false;
}

// Places a HUD surface of `size` inside display-local `visible` (from
// rh_place_local_visible_appkit). Pass CGRectNull or CGRectZero for absent
// `target`, `topTag`, or `camera`.
static inline CGRect rh_place_anchor(CGRect visible, CGSize size,
                                     CGRect target, CGRect topTag, CGRect camera,
                                     RhPlacePref pref) {
    if (!rh_place_rect_finite(visible)) visible = CGRectZero;
    visible.size.width = fmax(visible.size.width, 0.0);
    visible.size.height = fmax(visible.size.height, 0.0);
    CGRect safe = rh_place_inset(visible, RH_PLACE_MARGIN);
    CGFloat sx = safe.origin.x, sy = safe.origin.y, sw = safe.size.width, sh = safe.size.height;
    CGFloat sRight = sx + sw, sBottom = sy + sh;
    CGFloat pw = size.width, ph = size.height;
    bool hasTag = rh_place_rect_valid(topTag);

    if (rh_place_rect_valid(target)) {
        CGFloat tx = target.origin.x, ty = target.origin.y;
        CGFloat tw = target.size.width, th = target.size.height;
        CGFloat cx = tx + tw * 0.5, cy = ty + th * 0.5;

        CGFloat belowY = ty + th + RH_PLACE_GAP;
        bool hasBelow = (belowY >= sy && belowY + ph <= sBottom);
        CGRect below = CGRectMake(rh_place_clamp_axis(cx - pw * 0.5, pw, sx, sw), belowY, pw, ph);

        CGFloat ceiling = hasTag ? fmin(ty, topTag.origin.y) : ty;
        CGFloat aboveY = ceiling - RH_PLACE_GAP - ph;
        bool hasAbove = (aboveY >= sy && aboveY + ph <= sBottom);
        CGRect above = CGRectMake(rh_place_clamp_axis(cx - pw * 0.5, pw, sx, sw), aboveY, pw, ph);

        CGFloat rightX = tx + tw + RH_PLACE_GAP;
        RhPlaceSide right = (rightX >= sx && rightX + pw <= sRight)
            ? rh_place_side_candidate(rightX, sRight - rightX, cy, pw, ph, sy, sh, hasTag, topTag)
            : (RhPlaceSide){ CGRectZero, false, false, 0.0 };

        CGFloat leftX = tx - RH_PLACE_GAP - pw;
        RhPlaceSide left = (leftX >= sx && leftX + pw <= sRight)
            ? rh_place_side_candidate(leftX, (tx - RH_PLACE_GAP) - sx, cy, pw, ph, sy, sh, hasTag, topTag)
            : (RhPlaceSide){ CGRectZero, false, false, 0.0 };

        CGRect clearSide = CGRectZero, anySide = CGRectZero;
        bool hasClearSide = rh_place_pick_side(right, left, true, &clearSide);
        bool hasAnySide = rh_place_pick_side(right, left, false, &anySide);

        if (hasBelow) return below;
        if (pref == RH_PLACE_SETUP) {
            if (hasClearSide) return clearSide;
            if (hasAbove) return above;
            if (hasAnySide) return anySide;
        } else {
            if (hasAbove) return above;
            if (hasClearSide) return clearSide;
            if (hasAnySide) return anySide;
        }
    }

    // Inside fallback: bottom-center of the visible-clipped target (or visible area).
    CGRect box = visible;
    CGRect clipped = CGRectZero;
    if (rh_place_intersect(target, visible, &clipped)) box = clipped;
    CGFloat ix = rh_place_clamp_axis(box.origin.x + (box.size.width - pw) * 0.5, pw, sx, sw);
    CGFloat iy = rh_place_clamp_axis(box.origin.y + box.size.height - ph - RH_PLACE_MARGIN, ph, sy, sh);
    if (rh_place_rect_valid(camera) && rh_place_overlaps_padded(CGRectMake(ix, iy, pw, ph), camera, RH_PLACE_MARGIN)) {
        CGFloat nudged = camera.origin.x + camera.size.width + RH_PLACE_MARGIN;
        CGFloat maxRight = fmin(box.origin.x + box.size.width - RH_PLACE_MARGIN, sRight);
        if (nudged >= sx && nudged + pw <= maxRight) ix = nudged;
    }
    return CGRectMake(ix, iy, pw, ph);
}

// Places the selection hint pill inside display-local `visible`, 12 pt above the
// bottom edge (clear of the Dock). Hides when overlapping `avoid` (8 pt clearance),
// except in crop mode where it moves to 12 pt below the top of `visible` if clear.
// Pass CGRectNull or CGRectZero for no `avoid` rect.
static inline bool rh_place_hint(CGRect visible, CGFloat textW, CGFloat padX, CGFloat hintH,
                                 bool cropMode, CGRect avoid, CGRect *out) {
    if (!rh_place_rect_finite(visible) || !isfinite(textW) || !isfinite(padX) || !isfinite(hintH)) return false;
    CGFloat vx = visible.origin.x, vy = visible.origin.y;
    CGFloat vw = visible.size.width, vh = visible.size.height;
    CGFloat width = fmin(ceil(fmax(textW, 0.0)) + padX, fmax(vw - 2.0 * RH_PLACE_MARGIN, 0.0));
    if (vh < hintH || width <= padX) return false;
    CGFloat x = vx + (vw - width) * 0.5;
    CGFloat bottomY = fmax(vy + vh - RH_PLACE_MARGIN - hintH, vy);
    bool hasAvoid = rh_place_rect_valid(avoid);
    CGFloat y = bottomY;
    if (hasAvoid && rh_place_overlaps_padded(CGRectMake(x, bottomY, width, hintH), avoid, RH_PLACE_HINT_CLEARANCE)) {
        if (!cropMode) return false;
        CGFloat topY = fmin(vy + RH_PLACE_MARGIN, fmax(vy + vh - hintH, vy));
        if (rh_place_overlaps_padded(CGRectMake(x, topY, width, hintH), avoid, RH_PLACE_HINT_CLEARANCE)) return false;
        y = topY;
    }
    if (out) *out = CGRectMake(x, y, width, hintH);
    return true;
}

// ---- AppKit window-frame helpers (including shadow padding) ----

static inline CGRect rh_place_pad_appkit(CGRect contentAppKit, CGFloat padX, CGFloat padTop, CGFloat padBot) {
    return CGRectMake(round(contentAppKit.origin.x - padX),
                      round(contentAppKit.origin.y - padBot),
                      contentAppKit.size.width + padX * 2.0,
                      contentAppKit.size.height + padTop + padBot);
}

// Computes the AppKit window frame for RH_KIND_LIVE (preserving a user-dragged origin).
static inline CGRect rh_place_live_window(CGRect sf, CGRect vf, CGSize barSize,
                                          CGRect targetLocal, CGRect camLocal,
                                          CGFloat edge, CGFloat padX, CGFloat padTop, CGFloat padBot,
                                          bool hasSavedOrigin, CGPoint savedOrigin) {
    if (hasSavedOrigin) {
        return CGRectMake(savedOrigin.x, savedOrigin.y,
                          barSize.width + padX * 2.0, barSize.height + padTop + padBot);
    }
    CGRect vis = rh_place_local_visible_appkit(sf, vf);
    CGRect bar = rh_place_anchor(vis, barSize, targetLocal, CGRectNull, camLocal, RH_PLACE_BAR);
    CGFloat maxX = fmax(sf.size.width - barSize.width - edge, edge);
    CGFloat maxY = fmax(sf.size.height - barSize.height - edge, edge);
    bar.origin.x = fmin(fmax(bar.origin.x, edge), maxX);
    bar.origin.y = fmin(fmax(bar.origin.y, edge), maxY);
    return rh_place_pad_appkit(rh_place_local_to_appkit(bar, sf), padX, padTop, padBot);
}

// Computes the AppKit window frame for RH_KIND_PROCESSING, centered on the live
// bar's horizontal midpoint at the same Y and clamped inside `vf` (inset by `edge`).
static inline CGRect rh_place_processing_window(CGRect sf, CGRect vf, CGRect liveWinAppKit,
                                                CGFloat pillW, CGFloat pillH,
                                                CGFloat edge, CGFloat padX, CGFloat padTop, CGFloat padBot) {
    CGFloat midX = liveWinAppKit.origin.x + liveWinAppKit.size.width * 0.5;
    CGFloat barY = liveWinAppKit.origin.y + padBot;
    CGRect visAppKit = rh_place_local_to_appkit(rh_place_local_visible_appkit(sf, vf), sf);
    CGRect safe = rh_place_inset(visAppKit, edge);
    CGFloat px = round(rh_place_clamp_axis(midX - pillW * 0.5, pillW, safe.origin.x, safe.size.width));
    CGFloat py = round(rh_place_clamp_axis(barY, pillH, safe.origin.y, safe.size.height));
    return rh_place_pad_appkit(CGRectMake(px, py, pillW, pillH), padX, padTop, padBot);
}

// Computes the AppKit window frame for RH_KIND_SETUP wrapping the anchored card
// (and optional open menu, both display-local top-left) with shadow padding,
// keeping the card at its exact anchored screen position even near right/bottom edges.
static inline CGRect rh_place_setup_window(CGRect sf, CGRect cardLocal, CGRect menuLocal,
                                           CGFloat padX, CGFloat padTop, CGFloat padBot,
                                           CGPoint *outCardInView, CGRect *outWinLocal) {
    CGRect card = CGRectMake(round(cardLocal.origin.x), round(cardLocal.origin.y),
                             cardLocal.size.width, cardLocal.size.height);
    CGRect content = rh_place_rect_valid(menuLocal) ? CGRectUnion(card, menuLocal) : card;
    CGFloat x0 = floor(content.origin.x) - padX;
    CGFloat y0 = floor(content.origin.y) - padTop;
    CGFloat x1 = ceil(content.origin.x + content.size.width) + padX;
    CGFloat y1 = ceil(content.origin.y + content.size.height) + padBot;
    CGRect winLocal = CGRectMake(x0, y0, x1 - x0, y1 - y0);
    if (outCardInView) *outCardInView = CGPointMake(card.origin.x - x0, card.origin.y - y0);
    if (outWinLocal) *outWinLocal = winLocal;
    return rh_place_local_to_appkit(winLocal, sf);
}

#endif
