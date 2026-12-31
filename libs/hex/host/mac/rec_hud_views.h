// What the screen recording HUD (#4247, #4268, #4281) is made of: its state, where a click on it lands, and the
// prompt, the area being chosen and the setup card.
//   - Every draw function also says what can be clicked: called with no `ctx` it only fills in `hits`.
//   - The card, the live bar and the menus are drawn on the shared glass (hex_glass_panes.h). What moves with the
//     area being dragged is drawn on the screen itself.
#ifndef HEX_REC_HUD_VIEWS_H
#define HEX_REC_HUD_VIEWS_H

#define HG_PANES HexRhPanes
#include "hex_glass_panes.h"
#include "rec_hud_placement.h"

// ---- Public FFI enums & bitmask (matches hex_host.h / src/host/parity_mac.blood) ----
enum {
    RH_KIND_HIDDEN = 0, RH_KIND_PROMPT = 1, RH_KIND_SETUP = 2,
    RH_KIND_LIVE = 3, RH_KIND_PROCESSING = 4, RH_KIND_SELECTION = 5,
};
enum { RH_MODE_AREA = 0, RH_MODE_WINDOW = 1, RH_MODE_SCREEN = 2 };
enum {
    RH_FLAG_MIC_ON = 1ull << 0, RH_FLAG_SYS_ON = 1ull << 1, RH_FLAG_CAM_ON = 1ull << 2,
    RH_FLAG_CLICKS_ON = 1ull << 3, RH_FLAG_KEYS_ON = 1ull << 4, RH_FLAG_ANNOT_ON = 1ull << 5,
    RH_FLAG_HEVC = 1ull << 6, RH_FLAG_RECORD_2X = 1ull << 7, RH_FLAG_DISCARD_CONFIRM = 1ull << 8,
    RH_FLAG_QUALITY_SHIFT = 9, RH_FLAG_QUALITY_MASK = 3ull << 9,
    RH_FLAG_CAM_FRAME_SHIFT = 11, RH_FLAG_CAM_FRAME_MASK = 3ull << 11,
    RH_FLAG_SHOW_KEYS_TILE = 1ull << 13, RH_FLAG_CAM_UNAVAILABLE = 1ull << 14,
    RH_FLAG_MIC_UNAVAIL = 1ull << 15, RH_FLAG_SYS_UNAVAIL = 1ull << 16,
    RH_FLAG_PAUSED = 1ull << 17, RH_FLAG_HIDE_CLICKS_TILE = 1ull << 18,
};
enum {
    RH_ACT_NONE = 0, RH_ACT_STOP = 1, RH_ACT_DISCARD = 2,
    RH_ACT_TOGGLE_MIC = 3, RH_ACT_TOGGLE_SYS = 4, RH_ACT_TOGGLE_CAM = 5,
    RH_ACT_TOGGLE_ANNOT = 6, RH_ACT_START_RECORD = 7, RH_ACT_CANCEL = 8,
    RH_ACT_SET_MODE = 9, RH_ACT_SET_FPS = 10, RH_ACT_SET_MAX_H = 11,
    RH_ACT_TOGGLE_HEVC = 12, RH_ACT_TOGGLE_2X = 13, RH_ACT_TOGGLE_CLICKS = 14,
    RH_ACT_TOGGLE_KEYS = 15, RH_ACT_SET_CAM_FRAME = 16, RH_ACT_RESTORE_DEFAULTS = 17,
    RH_ACT_SET_QUALITY = 18, RH_ACT_SELECT_MIC = 19, RH_ACT_SELECT_CAM = 20,
    RH_ACT_TOGGLE_PAUSE = 21,
};
enum {
    RH_HIT_NONE = 0,
    RH_HIT_MODE_0 = 100, RH_HIT_MODE_1 = 101, RH_HIT_MODE_2 = 102,
    RH_HIT_TILE_MIC = 110, RH_HIT_TILE_SYS = 111, RH_HIT_TILE_CAM = 112,
    RH_HIT_TILE_CLICKS = 113, RH_HIT_TILE_KEYS = 114, RH_HIT_TILE_OPTIONS = 115,
    RH_HIT_ARROW_MIC = 120, RH_HIT_ARROW_CAM = 121, RH_HIT_RECORD = 130,
    RH_HIT_LIVE_STOP = 200, RH_HIT_LIVE_MIC = 201, RH_HIT_LIVE_SYS = 202,
    RH_HIT_LIVE_CAM = 203, RH_HIT_LIVE_ANNOT = 204, RH_HIT_LIVE_ASK_DISCARD = 205,
    RH_HIT_LIVE_DISCARD = 206, RH_HIT_LIVE_KEEP = 207, RH_HIT_LIVE_GRIP = 208,
    RH_HIT_LIVE_PAUSE = 209,
    RH_HIT_MENU_SHELL = 300, RH_HIT_PANEL_SHELL = 400, RH_HIT_MENU_ITEM_BASE = 1000,
};
enum { RH_MENU_NONE = 0, RH_MENU_MIC = 1, RH_MENU_CAM = 2, RH_MENU_OPTIONS = 3 };
enum {
    RH_PAGE_ROOT = 0, RH_PAGE_SIZE = 1, RH_PAGE_RATE = 2,
    RH_PAGE_CODEC = 3, RH_PAGE_QUALITY = 4, RH_PAGE_CAM_FRAME = 5,
};

// ---- Sizes. Every control is a capsule, and the card's corner is a capsule's radius plus the card's padding, so
// every corner in it shares a centre. Rows sit on a 4 pt grid: 12 in, 16 between ----
static const CGFloat RH_GAP = 6.0, RH_PAD = 12.0, RH_ROW_GAP = 16.0, RH_CTRL_H = 32.0, RH_SEG_IN = 2.0;
static const CGFloat RH_SETUP_W = 298.0, RH_SETUP_R = RH_CTRL_H * 0.5 + RH_PAD; // 28: concentric with every capsule in it
static const CGFloat RH_TOGGLE_D = 40.0, RH_LABEL_H = 20.0, RH_TOGGLE_ROW_H = RH_TOGGLE_D + 4.0 + RH_LABEL_H;
static const CGFloat RH_MODE_H = RH_CTRL_H, RH_TILE_Y = RH_PAD + RH_CTRL_H + RH_ROW_GAP, RH_TILE_H = RH_TOGGLE_ROW_H, RH_RECORD_H = RH_CTRL_H;
static const CGFloat RH_FOOT_Y = RH_TILE_Y + RH_TOGGLE_ROW_H + RH_ROW_GAP, RH_SETUP_H = RH_FOOT_Y + RH_CTRL_H + RH_PAD; // 192
static const CGFloat RH_PROMPT_H = 40.0, RH_HANDLE_HIT = 22.0, RH_HANDLE_DOT = 10.0;
static const CGFloat RH_TAG_INSET = 10.0, RH_TAG_H = 26.0, RH_CHANNEL_W = 38.0;
static const CGFloat RH_SETUP_SHADE = 0.26, RH_MIN_SEL_SIDE = 32.0;
// The live bar: stop, the time, the voice | six tools | a grip whose dots sit on the centre of the bar's end cap.
static const CGFloat RH_LIVE_CELL = 44.0, RH_LIVE_W = 378.0, RH_LIVE_CLOCK_X = 48.0, RH_LIVE_CLOCK_W = 38.0, RH_LIVE_METER_X = 94.0;
static const CGFloat RH_LIVE_HEAD = RH_LIVE_CLOCK_X + RH_LIVE_CLOCK_W, RH_LIVE_TOOLS = 142.0, RH_LIVE_STEP = 34.0;
static const CGFloat RH_LIVE_EDGE = 4.0, RH_HINT_H = 24.0, RH_HINT_PAD_X = 24.0;
static const CGFloat RH_PROC_SPIN_R = 7.5, RH_PROC_TEXT_X = 38.0, RH_PROC_TRAIL = 18.0;
static const CGFloat RH_SHADOW_PAD_X = 28.0, RH_SHADOW_PAD_TOP = 24.0, RH_SHADOW_PAD_BOT = 44.0;

// ---- Hit regions & view state ----
#define RH_MAX_HITS 48
typedef struct { CGRect rect; int tag; BOOL enabled; BOOL pointerCursor; } RhHit;
typedef struct { RhHit items[RH_MAX_HITS]; int count; } RhHitList;

static inline void rh_hits_add(RhHitList *hits, CGRect r, int tag, BOOL enabled, BOOL ptr) {
    if (hits && hits->count < RH_MAX_HITS) hits->items[hits->count++] = (RhHit){ r, tag, enabled, ptr };
}
static inline int rh_hits_test(const RhHitList *hits, CGPoint pt) {
    if (!hits) return RH_HIT_NONE;
    for (int i = hits->count - 1; i >= 0; i--) {
        if (CGRectContainsPoint(hits->items[i].rect, pt)) return hits->items[i].tag;
    }
    return RH_HIT_NONE;
}
static inline BOOL rh_hits_is_pointer(const RhHitList *hits, int tag) {
    if (!hits || tag == RH_HIT_NONE) return NO;
    for (int i = hits->count - 1; i >= 0; i--) {
        if (hits->items[i].tag == tag) return hits->items[i].enabled && hits->items[i].pointerCursor;
    }
    return NO;
}

typedef struct {
    uint64_t kind, mode, flags, elapsedMs, fps, maxHeight;
    HgMeter mic, sys;
    double now; // for what is moving
    CGRect selRect, visibleRect, camRect;
    BOOL dark, hasSelRect, hasVisibleRect, hasCamRect, discardConfirmLocal, reducedMotion, snapshotMode, hideSetupInSelection, cropMode;
    int openMenu, optionsPage, hoverTag, pressedTag, focusTag;
    CGFloat menuAnchorLocalY;
} RhState;

static inline NSColor *rh_ink(const RhState *st, CGFloat a) { return hg_ink(st->dark, a); }
static inline HgTouch rh_touch(const RhState *st, int tag, BOOL on) { return (HgTouch){ st->hoverTag == tag, st->pressedTag == tag, on }; }
// Something to click, flat on the glass.
static inline void rh_control(CGContextRef ctx, const RhState *st, RhHitList *hits, CGRect r, CGFloat rad, int kind, int tag, BOOL on, BOOL enabled) {
    rh_hits_add(hits, r, tag, enabled, enabled);
    if (!ctx) return;
    hg_draw_control(ctx, r, rad, kind, enabled ? rh_touch(st, tag, on) : (HgTouch){ 0 }, st->dark);
    if (st->focusTag == tag) hg_stroke(ctx, CGRectInset(r, -2.0, -2.0), rad + 2.0, 2.0, hg_rgba(HG_BLUE, 1.0));
}

// ---- Placement ----
static inline uint64_t rh_screen_did(NSScreen *s) {
    NSNumber *n = s.deviceDescription[@"NSScreenNumber"];
    return n ? (uint64_t)n.unsignedIntValue : 0u;
}
static inline CGFloat rh_primary_height(void) {
    CGFloat h = CGDisplayBounds(CGMainDisplayID()).size.height;
    if (isfinite(h) && h > 0.0) return h;
    NSScreen *p = NSScreen.screens.firstObject ?: NSScreen.mainScreen;
    return p ? NSHeight(p.frame) : 900.0;
}
static inline NSScreen *rh_pick_screen(uint64_t targetDid, BOOL hasSel, CGRect selAppKit) {
    NSArray<NSScreen *> *screens = NSScreen.screens;
    if (targetDid != 0u) {
        for (NSScreen *s in screens) if (rh_screen_did(s) == targetDid) return s;
    }
    if (hasSel && screens.count > 0) {
        CGRect frames[32];
        size_t n = screens.count < 32 ? (size_t)screens.count : 32;
        for (size_t i = 0; i < n; i++) frames[i] = screens[i].frame;
        size_t best = rh_place_best_screen_index(frames, n, selAppKit);
        if (best != SIZE_MAX) return screens[best];
    } else {
        NSPoint loc = [NSEvent mouseLocation];
        for (NSScreen *s in screens) if (NSMouseInRect(loc, s.frame, NO)) return s;
    }
    return NSScreen.mainScreen ?: screens.firstObject;
}
static inline CGRect rh_state_visible(const RhState *st, CGRect stage) {
    return (st && st->hasVisibleRect) ? st->visibleRect : stage;
}
static inline CGRect rh_selection_tag_rect(CGRect stage, CGRect sel, BOOL *outAbove, CGFloat *outAw) {
    NSString *at = [NSString stringWithFormat:@"%.0f, %.0f", sel.origin.x, sel.origin.y];
    NSString *size = [NSString stringWithFormat:@"%.0f \u00D7 %.0f", sel.size.width, sel.size.height];
    CGFloat aw = hg_text_w(at, HG_F_BADGE), tagW = 12.0 + hg_text_w(size, HG_F_BADGE) + 10.0 + aw + 12.0;
    BOOL above = (sel.size.width < tagW + 2.0 * RH_TAG_INSET && sel.origin.y >= 44.0);
    if (outAbove) *outAbove = above;
    if (outAw) *outAw = aw;
    return CGRectMake(fmax(fmin(sel.origin.x + RH_TAG_INSET, stage.size.width - tagW - 6.0), 0.0),
                      fmax(above ? (sel.origin.y - RH_TAG_INSET - RH_TAG_H) : (sel.origin.y + RH_TAG_INSET), 0.0), tagW, RH_TAG_H);
}
static inline CGRect rh_selection_external_tag(CGRect stage, const RhState *st) {
    if (!st || st->cropMode || !st->hasSelRect || st->mode == RH_MODE_SCREEN) return CGRectNull;
    BOOL above = NO;
    CGRect tag = rh_selection_tag_rect(stage, st->selRect, &above, NULL);
    return (above && tag.origin.y < st->selRect.origin.y) ? tag : CGRectNull;
}
static inline CGRect rh_setup_placement_for(CGRect stage, CGRect visible, const RhState *st, BOOL includeTag) {
    CGRect target = CGRectNull;
    if (st && st->mode != RH_MODE_SCREEN && st->hasSelRect) {
        if (!rh_place_intersect(st->selRect, CGRectMake(0.0, 0.0, stage.size.width, stage.size.height), &target)) target = CGRectNull;
    }
    CGRect tag = (includeTag && rh_place_rect_valid(target)) ? rh_selection_external_tag(stage, st) : CGRectNull;
    CGRect cam = (st && st->hasCamRect) ? st->camRect : CGRectNull;
    return rh_place_anchor(visible, CGSizeMake(RH_SETUP_W, RH_SETUP_H), target, tag, cam, RH_PLACE_SETUP);
}
static inline CGRect rh_handle_hit_rect(CGRect sel, int dx, int dy) {
    return CGRectMake(sel.origin.x + (sel.size.width * (CGFloat)(dx + 1) - RH_HANDLE_HIT) * 0.5,
                      sel.origin.y + (sel.size.height * (CGFloat)(dy + 1) - RH_HANDLE_HIT) * 0.5,
                      RH_HANDLE_HIT, RH_HANDLE_HIT);
}

// ---- Prompt and the area being chosen ----
#define RH_PROMPT_TEXT @"Drag to select an area to record"
static inline CGRect rh_prompt_rect(CGRect stage) {
    CGFloat w = fmin(RH_PROMPT_H * 0.5 + 16.0 + hg_text_w(RH_PROMPT_TEXT, HG_F_BODY) + 18.0, stage.size.width);
    return CGRectMake(round((stage.size.width - w) * 0.5), round((stage.size.height - RH_PROMPT_H) * 0.5), w, RH_PROMPT_H);
}
static inline void rh_draw_prompt(CGContextRef ctx, CGRect r, const RhState *st) {
    if (!ctx) return;
    CGFloat cap = RH_PROMPT_H * 0.5; // the symbol on the centre of the end cap, the words a symbol's width past it
    hg_draw_symbol(ctx, @"rectangle.dashed", 14.0, NSFontWeightMedium, r.origin.x + cap, CGRectGetMidY(r), rh_ink(st, HG_INK_2));
    hg_text(ctx, RH_PROMPT_TEXT, HG_F_BODY, r.origin.x + cap + 16.0, CGRectGetMidY(r), r.size.width - cap - 16.0, -1, rh_ink(st, HG_INK));
}
static inline void rh_draw_shade(CGContextRef ctx, CGRect stage, CGRect hole) {
    CGContextSetFillColorWithColor(ctx, hg_black(RH_SETUP_SHADE).CGColor);
    CGContextBeginPath(ctx);
    CGContextAddRect(ctx, stage);
    if (!CGRectIsEmpty(hole)) CGContextAddRect(ctx, hole);
    CGContextEOFillPath(ctx);
}

static inline void rh_draw_selection(CGContextRef ctx, CGRect stage, const RhState *st, CGRect avoid) {
    CGRect sel = st->selRect;
    CGFloat hair = 1.0 / hg_dpp(ctx);
    rh_draw_shade(ctx, stage, CGRectIntersection(sel, stage));
    hg_stroke(ctx, CGRectInset(sel, -1.0 - hair, -1.0 - hair), 0.0, hair, hg_black(0.32));
    hg_stroke(ctx, CGRectInset(sel, -1.0, -1.0), 0.0, 1.0, hg_white(0.95));

    NSString *hint = st->cropMode ? @"Drag a new area \u00B7 Esc to restore" : @"Drag to reposition \u00B7 Return to record";
    CGRect hr = CGRectZero;
    if (rh_place_hint(rh_state_visible(st, stage), hg_text_w(hint, HG_F_SMALL), RH_HINT_PAD_X, RH_HINT_H, st->cropMode, avoid, &hr)) {
        hr.origin.x = round(hr.origin.x);
        hr.origin.y = round(hr.origin.y);
        hg_draw_plate(ctx, hr, RH_HINT_H * 0.5);
        hg_text(ctx, hint, HG_F_SMALL, hr.origin.x + RH_HINT_PAD_X * 0.5, CGRectGetMidY(hr), hr.size.width - RH_HINT_PAD_X, 0, hg_white(0.88));
    }

    if (st->mode == RH_MODE_AREA) {
        static const int kH[8][2] = { {-1,-1},{0,-1},{1,-1},{1,0},{1,1},{0,1},{-1,1},{-1,0} };
        for (int i = 0; i < 8; i++) {
            CGRect h = rh_handle_hit_rect(sel, kH[i][0], kH[i][1]);
            hg_draw_handle(ctx, CGRectGetMidX(h), CGRectGetMidY(h), RH_HANDLE_DOT);
        }
    }

    NSString *at = [NSString stringWithFormat:@"%.0f, %.0f", sel.origin.x, sel.origin.y];
    NSString *size = [NSString stringWithFormat:@"%.0f \u00D7 %.0f", sel.size.width, sel.size.height];
    BOOL above = NO;
    CGFloat aw = 0.0;
    CGRect tag = rh_selection_tag_rect(stage, sel, &above, &aw);
    CGFloat tagW = tag.size.width;
    hg_draw_plate(ctx, tag, RH_TAG_H * 0.5);
    hg_text(ctx, size, HG_F_BADGE, tag.origin.x + 12.0, CGRectGetMidY(tag), tagW, -1, hg_white(HG_INK));
    hg_text(ctx, at, HG_F_BADGE, CGRectGetMaxX(tag) - 12.0 - aw, CGRectGetMidY(tag), aw + 1.0, -1, hg_white(0.58));

    BOOL on[2] = { (st->flags & RH_FLAG_MIC_ON) != 0, (st->flags & RH_FLAG_SYS_ON) != 0 };
    int n = on[0] + on[1];
    if (n == 0 || sel.size.width < 68.0 || sel.size.height < 48.0) return;
    BOOL drop = !above && sel.size.width < tagW + (CGFloat)n * RH_CHANNEL_W + 48.0; // no room beside the size
    if (drop && sel.size.height < 80.0) return;
    CGFloat w = 20.0 + n * RH_CHANNEL_W + (n - 1) * 8.0;
    CGRect mr = CGRectMake(CGRectGetMaxX(sel) - w - RH_TAG_INSET, sel.origin.y + RH_TAG_INSET + (drop ? RH_TAG_H + 8.0 : 0.0), w, RH_TAG_H);
    hg_draw_plate(ctx, mr, RH_TAG_H * 0.5);
    CGFloat x = mr.origin.x + 10.0, mid = CGRectGetMidY(mr);
    for (int i = 0; i < 2; i++) {
        if (!on[i]) continue;
        hg_draw_symbol(ctx, i ? @"speaker.wave.2.fill" : @"mic.fill", 10.0, NSFontWeightMedium, x + 6.0, mid, hg_white(0.80));
        hg_draw_meter(ctx, x + 17.0, mid, 14.0, 5, 2.0, 4.0, i ? &st->sys : &st->mic, st->now, YES, YES);
        x += RH_CHANNEL_W + 8.0;
    }
}

// ---- Setup card ----
// Laid out the way Control Center and the Screenshot toolbar are: what to record on one segmented track, what it
// hears and shows as a row of round toggles that is always evenly spaced however many there are, and the two
// things to do at the foot, Options beside the one red button.
typedef struct { int tag; NSString *on, *off, *name; uint64_t bit; int arrow, menu; } RhTile; // `off` stands in while the bit is clear
static const RhTile RH_TILES[5] = {
    { RH_HIT_TILE_MIC, @"mic.fill", @"mic.slash.fill", @"Mic", RH_FLAG_MIC_ON, RH_HIT_ARROW_MIC, RH_MENU_MIC },
    { RH_HIT_TILE_SYS, @"speaker.wave.2.fill", @"speaker.slash.fill", @"Audio", RH_FLAG_SYS_ON, 0, RH_MENU_NONE },
    { RH_HIT_TILE_CAM, @"video.fill", @"video.slash.fill", @"Camera", RH_FLAG_CAM_ON, RH_HIT_ARROW_CAM, RH_MENU_CAM },
    { RH_HIT_TILE_CLICKS, @"cursorarrow.rays", @"cursorarrow", @"Clicks", RH_FLAG_CLICKS_ON, 0, RH_MENU_NONE },
    { RH_HIT_TILE_KEYS, @"keyboard.fill|keyboard", @"keyboard", @"Keys", RH_FLAG_KEYS_ON, 0, RH_MENU_NONE },
};
static inline CGFloat rh_options_w(void) { return 14.0 + hg_text_w(@"Options", HG_F_BODY) + 5.0 + 8.0 + 13.0; }

// A tile label only takes its hover ink when the tile actually has a chevron and that chevron is hovered;
// `hoverTag == 0` is "nothing hovered", so it must never match an arrow-less tile's zero arrow tag.
static inline BOOL rh_toggle_label_hot(const RhState *st, const RhTile *t, BOOL arrow) {
    return arrow && t->arrow != 0 && st->hoverTag == t->arrow;
}

// One column of the toggle row: a round button, and under it its name, which opens a menu where it has a chevron.
static inline void rh_draw_toggle(CGContextRef ctx, CGRect col, const RhTile *t, const RhState *st, RhHitList *hits) {
    BOOL gone = t->tag == RH_HIT_TILE_CAM && (st->flags & RH_FLAG_CAM_UNAVAILABLE) != 0;
    BOOL on = !gone && (st->flags & t->bit) != 0, arrow = t->arrow != 0 && !gone;
    CGFloat cx = round(CGRectGetMidX(col)), top = col.origin.y;
    CGRect disc = CGRectMake(cx - RH_TOGGLE_D * 0.5, top, RH_TOGGLE_D, RH_TOGGLE_D);
    rh_hits_add(hits, CGRectMake(col.origin.x, top, col.size.width, RH_TOGGLE_D + 2.0), t->tag, !gone, !gone);
    NSString *name = t->name;
    // The name is centred under its disc like every other; a chevron hangs off its end rather than pulling it aside.
    CGFloat nw = hg_text_w(name, HG_F_SMALL), nx = round(cx - nw * 0.5), ly = top + RH_TOGGLE_D + 4.0;
    CGRect label = CGRectMake(nx - 6.0, ly, nw + (arrow ? 3.0 + 8.0 : 0.0) + 12.0, RH_LABEL_H);
    if (arrow) rh_hits_add(hits, CGRectMake(col.origin.x, ly - 2.0, col.size.width, RH_LABEL_H + 4.0), t->arrow, YES, YES);
    if (!ctx) return;
    HgTouch touch = gone ? (HgTouch){ 0 } : rh_touch(st, t->tag, NO);
    CGFloat hot = fmax(touch.hover * 0.5, touch.press);
    NSColor *fill = gone ? rh_ink(st, 0.06) : on ? hg_mix(HG_BLUE, 1.0, 0xFFFFFF, 1.0, 0.14 * hot) : rh_ink(st, 0.12 + 0.08 * hot);
    hg_fill(ctx, disc, RH_TOGGLE_D * 0.5, fill);
    if (st->focusTag == t->tag) hg_stroke(ctx, CGRectInset(disc, -3.0, -3.0), RH_TOGGLE_D * 0.5 + 3.0, 2.0, hg_rgba(HG_BLUE, 1.0));
    NSColor *glyph = gone ? rh_ink(st, 0.30) : on ? hg_white(1.0) : rh_ink(st, HG_INK_2);
    hg_draw_symbol(ctx, on ? t->on : t->off, 15.0, NSFontWeightMedium, cx, CGRectGetMidY(disc), glyph);
    BOOL open = arrow && st->openMenu == t->menu;
    BOOL labelHot = rh_toggle_label_hot(st, t, arrow);
    if (arrow) hg_draw_control(ctx, label, RH_LABEL_H * 0.5, HG_QUIET, (HgTouch){ labelHot, st->pressedTag == t->arrow, open }, st->dark);
    NSColor *ink = rh_ink(st, gone ? 0.30 : (on || open || labelHot) ? HG_INK : HG_INK_2);
    CGFloat mid = CGRectGetMidY(label);
    hg_text(ctx, name, HG_F_SMALL, nx, mid, nw + 1.0, -1, ink);
    if (arrow) hg_draw_symbol(ctx, @"chevron.down", 7.5, NSFontWeightBold, nx + nw + 3.0 + 4.0, mid + 0.5, rh_ink(st, open ? HG_INK : HG_INK_2));
}
static inline void rh_draw_setup_panel(CGContextRef ctx, CGRect pr, const RhState *st, RhHitList *hits) {
    rh_hits_add(hits, pr, RH_HIT_PANEL_SHELL, YES, NO);
    CGFloat x = pr.origin.x + RH_PAD, w = pr.size.width - 2.0 * RH_PAD;

    // What to record: one track, the choice on a lighter thumb inset by its own even gap.
    CGRect track = CGRectMake(x, pr.origin.y + RH_PAD, w, RH_CTRL_H);
    if (ctx) hg_fill(ctx, track, RH_CTRL_H * 0.5, rh_ink(st, 0.08));
    static NSString *const kModes[3][2] = { { @"rectangle.dashed", @"Area" }, { @"macwindow", @"Window" }, { @"display", @"Screen" } };
    CGFloat seg = (w - 2.0 * RH_SEG_IN) / 3.0;
    for (int i = 0; i < 3; i++) {
        int tag = RH_HIT_MODE_0 + i;
        CGRect hit = CGRectMake(track.origin.x + RH_SEG_IN + i * seg, track.origin.y, seg, RH_CTRL_H);
        CGRect thumb = CGRectInset(hit, 0.0, RH_SEG_IN);
        BOOL on = st->mode == (uint64_t)i;
        rh_hits_add(hits, hit, tag, YES, YES);
        if (!ctx) continue;
        hg_draw_control(ctx, thumb, thumb.size.height * 0.5, HG_QUIET, rh_touch(st, tag, on), st->dark);
        if (on) hg_stroke(ctx, thumb, thumb.size.height * 0.5, 0.5, rh_ink(st, 0.10));
        if (st->focusTag == tag) hg_stroke(ctx, CGRectInset(thumb, -2.0, -2.0), thumb.size.height * 0.5 + 2.0, 2.0, hg_rgba(HG_BLUE, 1.0));
        NSColor *ink = rh_ink(st, on || st->hoverTag == tag ? HG_INK : HG_INK_2);
        CGFloat tw = hg_text_w(kModes[i][1], HG_F_BODY), left = round(CGRectGetMidX(hit) - (16.0 + 6.0 + tw) * 0.5);
        hg_draw_symbol(ctx, kModes[i][0], 12.5, NSFontWeightMedium, left + 8.0, CGRectGetMidY(hit), ink);
        hg_text(ctx, kModes[i][1], HG_F_BODY, left + 22.0, CGRectGetMidY(hit), tw + 1.0, -1, ink);
    }

    // What it hears and shows: equal columns, so three, four or five toggles are evenly spread edge to edge.
    BOOL showClicks = (st->flags & RH_FLAG_HIDE_CLICKS_TILE) == 0;
    BOOL showKeys = (st->flags & RH_FLAG_SHOW_KEYS_TILE) != 0;
    const RhTile *tiles[5];
    int n = 0;
    for (int i = 0; i < 5; i++) {
        if (RH_TILES[i].tag == RH_HIT_TILE_CLICKS && !showClicks) continue;
        if (RH_TILES[i].tag == RH_HIT_TILE_KEYS && !showKeys) continue;
        tiles[n++] = &RH_TILES[i];
    }
    CGFloat col = w / n;
    for (int i = 0; i < n; i++) rh_draw_toggle(ctx, CGRectMake(x + i * col, pr.origin.y + RH_TILE_Y, col, RH_TOGGLE_ROW_H), tiles[i], st, hits);

    // What to do: Options opens beside the card, and the one red button records.
    CGFloat fy = pr.origin.y + RH_FOOT_Y, ow = rh_options_w();
    CGRect opt = CGRectMake(x, fy, ow, RH_CTRL_H), rec = CGRectMake(x + ow + 8.0, fy, w - ow - 8.0, RH_CTRL_H);
    rh_control(ctx, st, hits, opt, RH_CTRL_H * 0.5, HG_SOFT, RH_HIT_TILE_OPTIONS, st->openMenu == RH_MENU_OPTIONS, YES);
    rh_control(ctx, st, hits, rec, RH_CTRL_H * 0.5, HG_STOP, RH_HIT_RECORD, NO, YES);
    if (!ctx) return;
    CGFloat mid = CGRectGetMidY(opt), otw = hg_text_w(@"Options", HG_F_BODY);
    hg_text(ctx, @"Options", HG_F_BODY, opt.origin.x + 14.0, mid, otw + 1.0, -1, rh_ink(st, HG_INK));
    hg_draw_symbol(ctx, @"chevron.down", 8.0, NSFontWeightBold, opt.origin.x + 14.0 + otw + 5.0 + 4.0, mid + 0.5, rh_ink(st, HG_INK_2));
    NSString *label = st->mode == RH_MODE_WINDOW ? @"Record Window" : st->mode == RH_MODE_SCREEN ? @"Record Screen" : @"Record Area";
    CGFloat tw = hg_text_w(label, HG_F_STRONG), left = round(CGRectGetMidX(rec) - (14.0 + 7.0 + tw) * 0.5);
    hg_draw_symbol(ctx, @"record.circle.fill|record.circle", 13.5, NSFontWeightSemibold, left + 7.0, mid, hg_white(1.0));
    hg_text(ctx, label, HG_F_STRONG, left + 21.0, mid, tw + 1.0, -1, hg_white(1.0));
}

#endif