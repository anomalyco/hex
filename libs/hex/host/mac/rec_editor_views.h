// The recording editor (#4177, #4241, #4247): its state and layout, and the transport and timeline, drawn with the
// shared controls and symbols (hex_glass_kit.h). The glass bars above and below are in rec_editor_chrome.h.
#ifndef HEX_REC_EDITOR_VIEWS_H
#define HEX_REC_EDITOR_VIEWS_H

#define HG_PANES HexRePanes
#include "hex_glass_panes.h"
#import "rec_editor_media.h"

enum { RE_POP_NONE = 0, RE_POP_AUDIO = 1, RE_POP_LAYERS = 2, RE_POP_SHORTCUTS = 3, RE_POP_SEND = 4, RE_POP_EXPORT = 5, RE_POP_TRASH = 6 };
enum {
    RE_HIT_NONE = 0, RE_HIT_HEADER_DRAG = 1, RE_HIT_FILENAME = 2, RE_HIT_RESET = 3,
    RE_HIT_LAYERS = 4, RE_HIT_AUDIO = 5, RE_HIT_CLOSE = 6,
    RE_HIT_SPEED = 10, RE_HIT_LOOP = 11, RE_HIT_PREV = 12, RE_HIT_PLAY = 13, RE_HIT_NEXT = 14,
    RE_HIT_ZOOM_OUT = 15, RE_HIT_ZOOM_SLIDER = 16, RE_HIT_ZOOM_IN = 17, RE_HIT_PRECISION = 18,
    RE_HIT_TIMELINE = 20, RE_HIT_PREC_FRAME_BASE = 30,
    RE_HIT_SHORTCUTS = 40, RE_HIT_COPY = 41, RE_HIT_SEND = 42, RE_HIT_EXPORT = 43,
    RE_HIT_TRASH = 44, RE_HIT_UNDO = 45, RE_HIT_REDO = 46,
    RE_HIT_POP_SHELL = 100, RE_HIT_SCRIM = 101,
    RE_HIT_AUDIO_MIC_ROW = 110, RE_HIT_AUDIO_MIC_SLIDER = 111,
    RE_HIT_AUDIO_SYS_ROW = 112, RE_HIT_AUDIO_SYS_SLIDER = 113,
    RE_HIT_LAYER_BASE = 120,
    RE_HIT_SEND_SEARCH = 130,
    RE_HIT_TRASH_CANCEL = 140, RE_HIT_TRASH_CONFIRM = 141,
    RE_HIT_EXP_RES = 160, RE_HIT_EXP_RES_ITEM_BASE = 170, RE_HIT_EXP_QUAL_BASE = 180,
    RE_HIT_EXP_MIC = 190, RE_HIT_EXP_SYS = 191, RE_HIT_EXP_CANCEL = 192, RE_HIT_EXP_CONFIRM = 193,
    RE_HIT_SEND_ROW_BASE = 1000,
};
enum {
    RE_IC_CHEVRON_DOWN = 0,
    RE_IC_LOOP, RE_IC_PREV, RE_IC_NEXT, RE_IC_PLAY, RE_IC_PAUSE,
    RE_IC_MINUS, RE_IC_PLUS, RE_IC_PRECISION,
    RE_IC_MIC, RE_IC_VOLUME, RE_IC_SEARCH, RE_IC_SESSION, RE_IC_CHECK,
};

static const CGFloat RE_WIN_W = 1024.0, RE_WIN_H = 679.0;
static const CGFloat RE_MIN_W = 560.0, RE_MIN_H = 480.0, RE_PREF_MIN_W = 760.0;
// The screenshot editor's measures: 38 pt capsules of glass, each 28 pt control 5 pt in from every edge.
static const CGFloat RE_PAD = 10.0, RE_GAP = 10.0, RE_BAR_H = 38.0, RE_PLATE_R = 19.0, RE_PLATE_IN = 5.0;
static const CGFloat RE_PLATE_GAP = 8.0, RE_ITEM_H = 28.0, RE_INNER_R = 8.0, RE_WELL_R = 16.0;
static const CGFloat RE_BAR_RESERVE = 58.0; // RE_PAD + RE_BAR_H + RE_GAP
static const CGFloat RE_BTN_H = 28.0, RE_TR_H = 32.0, RE_PREC_MAX_THUMB = 72.0, RE_STAGE_MIN_H = 60.0;
static const CGFloat RE_COMPACT_W = 760.0, RE_NARROW_W = 640.0;
static const CGFloat RE_WELL_EDGE = 12.0, RE_WELL_PAD = 8.0, RE_WELL_FOOT = 10.0, RE_RULER_H = 30.0;
static const CGFloat RE_VIDEO_H = 56.0, RE_WAVE_H = 26.0, RE_LANE_GAP = 4.0;
static const CGFloat RE_HANDLE_W = 10.0, RE_HANDLE_H = 64.0, RE_HANDLE_REACH = 12.0;
static const CGFloat RE_PLAYHEAD_RISE = 6.0, RE_MIN_TRIM = 0.1, RE_MAX_ZOOM = 8.0;
static const CGFloat RE_AUDIO_W = 292.0, RE_SHORTCUTS_W = 318.0, RE_SHORTCUTS_H = 350.0;
static const CGFloat RE_TRASH_W = 264.0, RE_TRASH_H = 108.0;
static const CGFloat RE_SEND_W = 332.0, RE_SEND_INSET = 6.0, RE_SEND_H = 3.0 * 6.0 + 6.0 * 32.0;
static const CGFloat RE_SHEET_W = 396.0, RE_SHEET_INSET = 14.0, RE_POP_GAP = 6.0;
static const CGFloat RE_PANEL_R = 29.0, RE_LANE_R = 6.0;

typedef struct { uint32_t hex; CGFloat a; } ReRgba;
typedef struct {
    BOOL dark;
    ReRgba bgBase, cardBg, wellBg, layer02, hover, textBase, textMuted, borderWeak, borderMuted, borderStrong;
    ReRgba micBg, micInk, sysBg, sysInk, trimDim, scrim, plate, edge;
} RePal;

// The screenshot editor's window and ink, so the two read as one app.
static inline RePal re_palette(BOOL dark) {
    if (dark) {
        return (RePal){
            YES, {0x1C1C1E, 1}, {0xFFFFFF, 0.06}, {0x000000, 0.30}, {0x2E2E30, 1}, {0xFFFFFF, HG_HOVER},
            {0xFFFFFF, HG_INK}, {0xFFFFFF, 0.62}, {0xFFFFFF, 0.12}, {0xFFFFFF, 0.08}, {0x000000, 0.30},
            {0x233247, 1}, {0x8BB2ED, 1}, {0x1F372D, 1}, {0x9AD7BD, 1}, {0x141416, 0.72}, {0x000000, 0.46},
            {0xFFFFFF, 0.09}, {0xFFFFFF, 0.14},
        };
    }
    return (RePal){
        NO, {0xF3F3F6, 1}, {0x000000, 0.04}, {0xFFFFFF, 0.90}, {0xE4E4E8, 1}, {0x000000, HG_HOVER * 0.6},
        {0x000000, 0.88}, {0x000000, 0.56}, {0x000000, 0.12}, {0x000000, 0.08}, {0xFFFFFF, 0.60},
        {0xE8F1F7, 1}, {0x436895, 1}, {0xE4F3EB, 1}, {0x1A6650, 1}, {0x141416, 0.22}, {0x000000, 0.24},
        {0xFFFFFF, 0.90}, {0x000000, 0.10},
    };
}
typedef struct {
    int width, height;
    double durationSec, fps, playheadSec, trimStartSec, trimEndSec, rate, zoom, panSec;
    uint64_t fileBytes;
    BOOL playing, looping, precision, hasMic, hasSys, micOn, sysOn;
    int micPct, sysPct;
    ReLayerMask layers;
    BOOL hoveringTimeline;
    double hoverSec;
    BOOL showGrips, renaming, snapshotMode, exporting, sending, resMenuOpen, copiedFlash;
    BOOL canUndo, canRedo, hasFile;
    float exportProgress;
    int openPop, sendSelected, sendState;
    CGFloat sendScroll;
    int expResIdx, expQualityIdx;
    BOOL expMicOn, expSysOn;
    int hoverTag, pressedTag;
    int resCount, resLongEdges[5], resW[5], resH[5];
    CGRect renameRect, zoomSliderRect, sendSearchRect, sendListRect;
    CGRect audioMicSliderRect, audioSysSliderRect, sendBtnRect, exportConfirmRect, resBtnRect;
    CGRect layersBtnRect, audioBtnRect, shortcutsBtnRect, trashBtnRect;
    CGRect pops[2]; // the popover that is open, and a menu on top of it
} ReState;

typedef struct { CGRect rect; int tag; BOOL enabled; int cursorKind; } ReHit; // 0=arrow,1=ptr,2=ibeam,3=col
#define RE_MAX_HITS 96
typedef struct { ReHit items[RE_MAX_HITS]; int count; } ReHitList;

typedef struct {
    CGRect panel, header, preview, videoRect, transport, precision, timeline, footer;
    CGRect wellTracks;
    BOOL hasPrecision, compact, narrow;
    CGFloat trackW, tracksH, panelRadius;
} ReLayout;

static inline void re_hit_add(ReHitList *h, CGRect r, int tag, BOOL en, int cur) {
    if (h && h->count < RE_MAX_HITS) h->items[h->count++] = (ReHit){ r, tag, en, cur };
}
static inline const ReHit *re_hit_test(const ReHitList *h, CGPoint pt) {
    for (int i = h->count - 1; i >= 0; i--) if (CGRectContainsPoint(h->items[i].rect, pt)) return &h->items[i];
    return NULL;
}

static inline BOOL re_is_modified(const ReState *st) {
    return (st->durationSec > 0.0 && (st->trimStartSec > 0.005 || st->trimEndSec < st->durationSec - 0.005)) ||
           (st->hasMic && (!st->micOn || st->micPct != 100)) ||
           (st->hasSys && (!st->sysOn || st->sysPct != 100)) || re_layers_changed(st->layers);
}

static inline BOOL re_is_busy(const ReState *st) { return st->exporting || st->sending; }

static inline int re_wave_lane_count(const ReState *st) { return (st->hasMic ? 1 : 0) + (st->hasSys ? 1 : 0); }

static inline double re_visible_span(const ReState *st) {
    double z = fmax(1.0, fmin(RE_MAX_ZOOM, isfinite(st->zoom) ? st->zoom : 1.0));
    return st->durationSec > 0.0 ? st->durationSec / z : 0.0;
}

static inline CGFloat re_time_to_x(const ReLayout *ly, const ReState *st, double t) {
    double span = re_visible_span(st);
    CGFloat x0 = ly->timeline.origin.x + RE_WELL_EDGE;
    if (span <= 0.0) return x0;
    return x0 + (CGFloat)((t - st->panSec) / span) * ly->trackW;
}

static inline double re_x_to_time(const ReLayout *ly, const ReState *st, CGFloat x) {
    double span = re_visible_span(st);
    if (span <= 0.0 || ly->trackW <= 0.0) return 0.0;
    double frac = fmax(0.0, fmin(1.0, (x - (ly->timeline.origin.x + RE_WELL_EDGE)) / ly->trackW));
    return fmax(0.0, fmin(st->durationSec, st->panSec + frac * span));
}

// ---- Frame of the panel: top bar, the stage, transport, [precision strip,] timeline, bottom bar ----
static inline CGFloat re_tracks_h(int lanes) { return RE_VIDEO_H + (CGFloat)MAX(0, MIN(2, lanes)) * (RE_LANE_GAP + RE_WAVE_H); }
static inline CGFloat re_timeline_h(int lanes) { return RE_WELL_PAD + RE_RULER_H + re_tracks_h(lanes) + RE_WELL_FOOT; }
// All of the panel's height that is not the stage.
static inline CGFloat re_chrome_h(int lanes) { return 2.0 * RE_BAR_RESERVE + 2.0 * RE_GAP + RE_TR_H + re_timeline_h(lanes); }

// The video as large as fits `box`, centred, on whole points so its edge is sharp on any screen.
static inline CGRect re_fit_video_rect(CGRect box, int videoW, int videoH) {
    if (videoW <= 0 || videoH <= 0 || CGRectIsEmpty(box) || !isfinite(box.size.width) || !isfinite(box.size.height)) return box;
    CGFloat fit = fmin(box.size.width / (CGFloat)videoW, box.size.height / (CGFloat)videoH);
    CGFloat w = fmin(box.size.width, fmax(1.0, round((CGFloat)videoW * fit)));
    CGFloat h = fmin(box.size.height, fmax(1.0, round((CGFloat)videoH * fit)));
    return CGRectMake(fmin(CGRectGetMaxX(box) - w, round(box.origin.x + (box.size.width - w) * 0.5)),
                      fmin(CGRectGetMaxY(box) - h, round(box.origin.y + (box.size.height - h) * 0.5)), w, h);
}

static inline ReLayout re_compute_layout(CGRect bounds, const ReState *st) {
    ReLayout ly; memset(&ly, 0, sizeof(ly));
    int lanes = re_wave_lane_count(st);
    CGFloat pw = fmax(1.0, bounds.size.width), ph = fmax(1.0, bounds.size.height), px = 0.0, py = 0.0;
    CGFloat inner = fmax(1.0, pw - 2.0 * RE_PAD), x = px + RE_PAD;
    ly.panel = CGRectMake(px, py, pw, ph);
    ly.panelRadius = RE_PANEL_R;
    ly.compact = (pw <= RE_COMPACT_W);
    ly.narrow = (pw <= RE_NARROW_W);
    ly.tracksH = re_tracks_h(lanes);
    CGFloat tlH = re_timeline_h(lanes);

    ly.header = CGRectMake(x, py + RE_PAD, inner, RE_BAR_H);
    ly.footer = CGRectMake(x, py + ph - RE_PAD - RE_BAR_H, inner, RE_BAR_H);
    ly.timeline = CGRectMake(x, ly.footer.origin.y - RE_GAP - tlH, inner, tlH);
    CGFloat above = ly.timeline.origin.y - RE_GAP; // where whatever sits over the timeline ends
    if (st->precision) {
        CGFloat fw = (inner - 6.0 * RE_LANE_GAP) / 7.0, frameH = 25.0;
        CGFloat thumb = fmin(RE_PREC_MAX_THUMB, fmax(0.0, fw - 4.0) * 116.0 / 220.0);
        // A short window keeps some stage and a whole bottom bar rather than tall thumbnails.
        CGFloat room = above - (py + RE_BAR_RESERVE + RE_STAGE_MIN_H + 2.0 * RE_GAP + RE_TR_H) - frameH;
        CGFloat precH = round(frameH + fmax(16.0, fmin(thumb, room)));
        ly.hasPrecision = YES;
        ly.precision = CGRectMake(x, above - precH, inner, precH);
        above -= precH + RE_GAP;
    }
    ly.transport = CGRectMake(x, above - RE_TR_H, inner, RE_TR_H);
    CGFloat top = py + RE_BAR_RESERVE;
    ly.preview = CGRectMake(x, top, inner, fmax(1.0, ly.transport.origin.y - RE_GAP - top));
    ly.videoRect = re_fit_video_rect(ly.preview, st->width, st->height);
    ly.trackW = fmax(1.0, inner - 2.0 * RE_WELL_EDGE);
    ly.wellTracks = CGRectMake(x + RE_WELL_EDGE, ly.timeline.origin.y + RE_WELL_PAD + RE_RULER_H, ly.trackW, ly.tracksH);
    return ly;
}

// ---- Drawing. Without a `ctx` these paint nothing, for a pass that only asks what can be clicked ----
static inline NSColor *re_col(ReRgba c) { return hg_rgba(c.hex, c.a); }
static inline ReRgba re_alpha(ReRgba c, CGFloat a) { return (ReRgba){ c.hex, c.a * a }; }
static inline void re_fill_rr(CGContextRef ctx, CGRect r, CGFloat rad, ReRgba c) { if (ctx && c.a > 0.001) hg_fill(ctx, r, rad, re_col(c)); }
static inline void re_stroke_rr(CGContextRef ctx, CGRect r, CGFloat rad, CGFloat lw, ReRgba c) { if (ctx && c.a > 0.001) hg_stroke(ctx, r, rad, lw, re_col(c)); }
static inline void re_draw_img_flipped(CGContextRef ctx, CGImageRef img, CGRect r) {
    if (!ctx || !img || r.size.width <= 0 || r.size.height <= 0) return;
    CGContextSaveGState(ctx); CGContextTranslateCTM(ctx, 0.0, r.origin.y * 2.0 + r.size.height);
    CGContextScaleCTM(ctx, 1.0, -1.0); CGContextDrawImage(ctx, r, img); CGContextRestoreGState(ctx);
}
static inline CGRect re_img_aspect_rect(CGImageRef img, CGRect dst, BOOL cover) {
    CGFloat iw = (CGFloat)CGImageGetWidth(img), ih = (CGFloat)CGImageGetHeight(img);
    if (iw <= 0 || ih <= 0 || dst.size.width <= 0 || dst.size.height <= 0) return dst;
    CGFloat s = cover ? fmax(dst.size.width / iw, dst.size.height / ih) : fmin(dst.size.width / iw, dst.size.height / ih);
    CGFloat dw = iw * s, dh = ih * s;
    return CGRectMake(dst.origin.x + (dst.size.width - dw) * 0.5, dst.origin.y + (dst.size.height - dh) * 0.5, dw, dh);
}
static inline void re_draw_img_aspect_fill(CGContextRef ctx, CGImageRef img, CGRect dst) {
    if (!ctx || !img || dst.size.width <= 0 || dst.size.height <= 0) return;
    CGRect dr = re_img_aspect_rect(img, dst, YES);
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx, dst);
    re_draw_img_flipped(ctx, img, dr);
    CGContextRestoreGState(ctx);
}
static inline void re_draw_img_aspect_fit(CGContextRef ctx, CGImageRef img, CGRect dst) {
    if (!ctx || !img || dst.size.width <= 0 || dst.size.height <= 0) return;
    CGRect dr = re_img_aspect_rect(img, dst, NO);
    re_draw_img_flipped(ctx, img, dr);
}

static inline NSFont *re_font(CGFloat sz, NSFontWeight w, BOOL tab) { return tab ? [NSFont monospacedDigitSystemFontOfSize:sz weight:w] : [NSFont systemFontOfSize:sz weight:w]; }
static inline CGFloat re_measure(NSString *s, NSFont *f) { return s.length ? [s sizeWithAttributes:@{ NSFontAttributeName: f }].width : 0.0; }
// On one line, the capitals sit on the middle of `r`, level with a symbol beside them.
static inline void re_text(CGContextRef ctx, NSString *s, CGRect r, NSFont *f, ReRgba c, NSTextAlignment align, BOOL trunc) {
    if (!ctx || !s.length || r.size.width <= 0 || r.size.height <= 0) return;
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.alignment = align; ps.lineBreakMode = trunc ? NSLineBreakByTruncatingTail : NSLineBreakByWordWrapping;
    NSDictionary *at = @{ NSFontAttributeName: f, NSForegroundColorAttributeName: re_col(c), NSParagraphStyleAttributeName: ps };
    if (trunc) r = CGRectMake(r.origin.x, hg_snap(CGRectGetMidY(r) + f.capHeight * 0.5 - f.ascender, hg_dpp(ctx)), r.size.width, ceil(f.ascender - f.descender) + 2.0);
    [s drawInRect:r withAttributes:at];
}

static inline NSString *re_fmt_clock(double sec) {
    long long cs = llround(fmax(0.0, sec) * 100.0);
    if (cs < 0) cs = 0;
    return [NSString stringWithFormat:@"%lld:%02lld.%02lld", cs / 6000LL, (cs / 100LL) % 60LL, cs % 100LL];
}
static inline NSString *re_fmt_rate(double r) {
    if (fabs(r - round(r)) < 0.01) return [NSString stringWithFormat:@"%.0f×", round(r)];
    if (fabs(r * 10.0 - round(r * 10.0)) < 0.01) return [NSString stringWithFormat:@"%.1f×", r];
    return [NSString stringWithFormat:@"%.2f×", r];
}

// `sz` is the box the symbol is set in; how much of one each fills is its own.
static inline void re_icon(CGContextRef ctx, int kind, CGRect box, CGFloat sz, ReRgba col) {
    static const struct { __unsafe_unretained NSString *name; CGFloat fill; } kSymbols[] = {
        [RE_IC_CHEVRON_DOWN] = { @"chevron.down", 0.70 }, [RE_IC_LOOP] = { @"repeat", 0.78 },
        [RE_IC_PREV] = { @"backward.frame.fill", 0.76 }, [RE_IC_NEXT] = { @"forward.frame.fill", 0.76 }, [RE_IC_PLAY] = { @"play.fill", 0.80 }, [RE_IC_PAUSE] = { @"pause.fill", 0.80 },
        [RE_IC_MINUS] = { @"minus", 0.78 }, [RE_IC_PLUS] = { @"plus", 0.78 }, [RE_IC_PRECISION] = { @"film", 0.80 },
        [RE_IC_MIC] = { @"mic.fill", 0.80 }, [RE_IC_VOLUME] = { @"speaker.wave.2.fill", 0.78 }, [RE_IC_SEARCH] = { @"magnifyingglass", 0.86 },
        [RE_IC_SESSION] = { @"text.bubble", 0.84 }, [RE_IC_CHECK] = { @"checkmark", 0.84 },
    };
    if (ctx) hg_draw_symbol(ctx, kSymbols[kind].name, sz * kSymbols[kind].fill, NSFontWeightMedium, CGRectGetMidX(box), CGRectGetMidY(box), re_col(col));
}

static const CGFloat RE_SWITCH_W = 34.0, RE_SWITCH_H = 20.0;
static inline void re_draw_switch(CGContextRef ctx, const RePal *p, CGFloat x, CGFloat midY, BOOL on, BOOL enabled) {
    if (!ctx) return;
    CGContextSaveGState(ctx);
    if (!enabled) CGContextSetAlpha(ctx, 0.45);
    hg_draw_switch(ctx, CGRectMake(x, midY - RE_SWITCH_H * 0.5, RE_SWITCH_W, RE_SWITCH_H), on && enabled, p->dark);
    CGContextRestoreGState(ctx);
}
static inline void re_draw_slider(CGContextRef ctx, const RePal *p, CGRect r, double frac, BOOL enabled) {
    if (!ctx) return;
    CGContextSaveGState(ctx);
    if (!enabled) CGContextSetAlpha(ctx, 0.45);
    hg_draw_slider(ctx, r, frac, 14.0, p->dark);
    CGFloat kx = hg_slider_x(r, (CGFloat)frac, 14.0), ky = CGRectGetMidY(r);
    hg_stroke(ctx, CGRectMake(kx - 7.0, ky - 7.0, 14.0, 14.0), 7.0, 0.5, p->dark ? hg_black(0.18) : hg_black(0.16));
    CGContextRestoreGState(ctx);
}
static inline void re_button(CGContextRef ctx, const RePal *p, CGRect r, int kind, int tag, BOOL on, const ReState *st) {
    if (ctx) hg_draw_control(ctx, r, r.size.height * 0.5, kind, (HgTouch){ st->hoverTag == tag, st->pressedTag == tag, on }, p->dark);
}
static inline ReRgba re_button_ink(const RePal *p, int kind) { return kind == HG_SOLID ? (p->dark ? (ReRgba){ 0x101014, 0.95 } : (ReRgba){ 0xFFFFFF, 1.0 }) : p->textBase; }
static inline void re_draw_btn_bg(CGContextRef ctx, const RePal *p, CGRect r, int tag, BOOL active, const ReState *st) { re_button(ctx, p, r, HG_QUIET, tag, active, st); }
static inline void re_draw_transport(CGContextRef ctx, const RePal *p, const ReLayout *ly, ReState *st, ReHitList *hits) {
    CGRect tb = ly->transport;
    CGFloat stepW = 32.0, playW = 36.0, grpW = 2.0 * stepW + playW, inset = 6.0;
    CGFloat gx = tb.origin.x + floor((tb.size.width - grpW) * 0.5);
    CGFloat cy = tb.origin.y;

    // Left: clock + speed + loop. The whole length shows whenever it leaves room beside the centre group.
    NSFont *clkF = ly->narrow ? hg_font(HG_F_BADGE) : re_font(12.5, NSFontWeightMedium, YES);
    NSFont *spdF = re_font(ly->narrow ? 11.5 : 12.5, NSFontWeightMedium, YES);
    NSString *spd = re_fmt_rate(st->rate);
    CGFloat sw = fmax(ly->narrow ? 32.0 : 36.0, ceil(re_measure(spd, spdF)) + 14.0), lead = ly->narrow ? 2.0 : 6.0;
    CGFloat lx = tb.origin.x + inset;
    NSString *curT = re_fmt_clock(st->playheadSec), *totT = [NSString stringWithFormat:@" / %@", re_fmt_clock(st->durationSec)];
    CGFloat cw = ceil(re_measure(curT, clkF)), tw = ceil(re_measure(totT, clkF));
    re_text(ctx, curT, CGRectMake(lx, cy, cw + 2.0, RE_TR_H), clkF, p->textBase, NSTextAlignmentLeft, YES);
    lx += cw;
    if (!ly->narrow && lx + tw + lead + sw + RE_TR_H <= gx - 4.0) {
        re_text(ctx, totT, CGRectMake(lx, cy, tw + 2.0, RE_TR_H), clkF, p->textMuted, NSTextAlignmentLeft, YES);
        lx += tw;
    }
    lx += lead;
    CGRect spdR = CGRectMake(lx, cy + 2.0, sw, RE_BTN_H);
    re_draw_btn_bg(ctx, p, spdR, RE_HIT_SPEED, NO, st);
    re_text(ctx, spd, spdR, spdF, p->textBase, NSTextAlignmentCenter, YES);
    re_hit_add(hits, spdR, RE_HIT_SPEED, YES, 1);
    lx += sw;

    CGRect loopR = CGRectMake(lx, cy, RE_TR_H, RE_TR_H);
    re_draw_btn_bg(ctx, p, loopR, RE_HIT_LOOP, st->looping, st);
    re_icon(ctx, RE_IC_LOOP, loopR, 16.0, st->looping ? p->textBase : p->textMuted);
    re_hit_add(hits, loopR, RE_HIT_LOOP, YES, 1);

    // Center: prev / play-pause / next
    CGRect prevR = CGRectMake(gx, cy, stepW, RE_TR_H);
    CGRect playR = CGRectMake(gx + stepW, cy, playW, RE_TR_H);
    CGRect nextR = CGRectMake(gx + stepW + playW, cy, stepW, RE_TR_H);
    re_draw_btn_bg(ctx, p, prevR, RE_HIT_PREV, NO, st); re_icon(ctx, RE_IC_PREV, prevR, 15.5, p->textBase); re_hit_add(hits, prevR, RE_HIT_PREV, YES, 1);
    re_draw_btn_bg(ctx, p, playR, RE_HIT_PLAY, NO, st); re_icon(ctx, st->playing ? RE_IC_PAUSE : RE_IC_PLAY, playR, 18.0, p->textBase); re_hit_add(hits, playR, RE_HIT_PLAY, YES, 1);
    re_draw_btn_bg(ctx, p, nextR, RE_HIT_NEXT, NO, st); re_icon(ctx, RE_IC_NEXT, nextR, 15.5, p->textBase); re_hit_add(hits, nextR, RE_HIT_NEXT, YES, 1);

    // Right: - slider + [gap] precision
    CGFloat rx = CGRectGetMaxX(tb) - inset;
    CGRect precR = CGRectMake(rx - RE_TR_H, cy, RE_TR_H, RE_TR_H);
    re_draw_btn_bg(ctx, p, precR, RE_HIT_PRECISION, st->precision, st);
    re_icon(ctx, RE_IC_PRECISION, precR, 16.0, st->precision ? p->textBase : p->textMuted);
    re_hit_add(hits, precR, RE_HIT_PRECISION, YES, 1);
    rx -= RE_TR_H + (ly->narrow ? 6.0 : 12.0);

    CGFloat side = ly->narrow ? 22.0 : 24.0, gsz = 13.0;
    CGFloat slW = ly->narrow ? 56.0 : (ly->compact ? 76.0 : fmax(76.0, fmin(112.0, round(ly->panel.size.width * 0.1))));
    slW = fmax(28.0, fmin(slW, rx - (gx + grpW) - 2.0 * side - 10.0));
    BOOL canIn = st->zoom < RE_MAX_ZOOM - 0.01, canOut = st->zoom > 1.01;
    CGRect ziR = CGRectMake(rx - side, cy + 2.0, side, RE_BTN_H);
    if (canIn) re_draw_btn_bg(ctx, p, ziR, RE_HIT_ZOOM_IN, NO, st);
    re_icon(ctx, RE_IC_PLUS, ziR, gsz, canIn ? p->textMuted : re_alpha(p->textMuted, 0.35));
    re_hit_add(hits, ziR, RE_HIT_ZOOM_IN, canIn, 1);
    rx -= side + 2.0;

    CGRect slR = CGRectMake(rx - slW, cy + 6.0, slW, 20.0);
    st->zoomSliderRect = slR;
    re_draw_slider(ctx, p, slR, (st->zoom - 1.0) / (RE_MAX_ZOOM - 1.0), YES);
    re_hit_add(hits, CGRectInset(slR, -2, -4), RE_HIT_ZOOM_SLIDER, YES, 1);
    rx -= slW + 2.0;

    CGRect zoR = CGRectMake(rx - side, cy + 2.0, side, RE_BTN_H);
    if (canOut) re_draw_btn_bg(ctx, p, zoR, RE_HIT_ZOOM_OUT, NO, st);
    re_icon(ctx, RE_IC_MINUS, zoR, gsz, canOut ? p->textMuted : re_alpha(p->textMuted, 0.35));
    re_hit_add(hits, zoR, RE_HIT_ZOOM_OUT, canOut, 1);
}

static inline CGImageRef re_nearest_frame(NSArray<HexReFilmFrame *> *frames, double t) {
    if (frames.count == 0) return NULL;
    HexReFilmFrame *best = frames[0]; double bd = fabs(best.timeSec - t);
    for (NSUInteger i = 1; i < frames.count; i++) {
        double d = fabs(frames[i].timeSec - t);
        if (d < bd) { bd = d; best = frames[i]; }
    }
    return best.image;
}

static inline double re_tick_step(const ReLayout *ly, const ReState *st) {
    double span = re_visible_span(st);
    BOOL full = (st->zoom <= 1.001);
    double minStep = span * (full ? 60.0 : 92.0) / fmax(1.0, (double)ly->trackW);
    static const double bases[6] = { 0.1, 0.25, 0.5, 1.0, 2.0, 5.0 };
    for (double sc = 1.0; sc < 1e6; sc *= 10.0) {
        for (int i = 0; i < 6; i++) {
            double s = bases[i] * sc;
            if (s >= minStep && (!full || s >= 1.0)) return s;
        }
    }
    return 10.0;
}

static inline void re_draw_needle(CGContextRef ctx, const RePal *p, CGFloat x, CGFloat topY, CGFloat h, BOOL ghost) {
    ReRgba ink = p->dark ? (ReRgba){0xFFFFFF, 1} : (ReRgba){0x161618, 1};
    ReRgba halo = p->dark ? (ReRgba){0x000000, 0.33} : (ReRgba){0xFFFFFF, 0.60};
    if (!ctx) return;
    CGContextSaveGState(ctx);
    if (ghost) CGContextSetAlpha(ctx, 0.45);
    re_fill_rr(ctx, CGRectMake(x - 1.5, topY, 3.0, h), 0, halo);
    re_fill_rr(ctx, CGRectMake(x - 0.75, topY, 1.5, h), 0, ink);
    if (!ghost) {
        re_fill_rr(ctx, CGRectMake(x - 4.5, topY - 8.0, 9.0, 9.0), 4.5, ink);
        CGContextSetFillColorWithColor(ctx, re_col(ink).CGColor);
        CGContextMoveToPoint(ctx, x - 4.2, topY - 2.0);
        CGContextAddLineToPoint(ctx, x + 4.2, topY - 2.0);
        CGContextAddLineToPoint(ctx, x, topY + 4.0);
        CGContextClosePath(ctx); CGContextFillPath(ctx);
    }
    CGContextRestoreGState(ctx);
}

static inline void re_draw_waveform(CGContextRef ctx, const RePal *p, const ReLayout *ly, const ReState *st,
                                    CGRect r, NSArray<NSNumber *> *peaks, BOOL isSys, BOOL on, int pct) {
    if (!ctx) return;
    ReRgba bg = isSys ? p->sysBg : p->micBg;
    ReRgba ink = isSys ? p->sysInk : p->micInk;
    double gain = on ? fmax(0.0, fmin(1.0, (double)pct / 100.0)) : 0.0;
    CGContextSaveGState(ctx);
    hg_clip(ctx, r, RE_LANE_R);
    if (gain <= 0.001) CGContextSetAlpha(ctx, 0.25);
    re_fill_rr(ctx, r, 0.0, bg);
    NSUInteger n = peaks.count;
    CGFloat mid = CGRectGetMidY(r);
    if (n > 0 && st->durationSec > 0.0) {
        CGContextSetFillColorWithColor(ctx, re_col(ink).CGColor);
        int nb = (int)ceil(r.size.width / 3.0);
        for (int i = 0; i < nb; i++) {
            CGFloat bx = (CGFloat)i * 3.0;
            double t0 = re_x_to_time(ly, st, r.origin.x + bx);
            double t1 = re_x_to_time(ly, st, r.origin.x + bx + 3.0);
            NSUInteger i0 = (NSUInteger)fmax(0, floor(t0 / st->durationSec * (double)n));
            NSUInteger i1 = (NSUInteger)fmin((double)n, ceil(t1 / st->durationSec * (double)n));
            if (i1 <= i0 && i0 < n) i1 = i0 + 1;
            float pk = 0.0f;
            for (NSUInteger k = i0; k < i1 && k < n; k++) { float v = peaks[k].floatValue; if (v > pk) pk = v; }
            if (pk > 1.0f) pk = 1.0f;
            CGFloat half = fmax(0.75, (CGFloat)pk * (0.25 + 0.75 * (CGFloat)gain) * (RE_WAVE_H * 0.5 - 1.0));
            CGContextFillRect(ctx, CGRectMake(r.origin.x + bx, mid - half, 1.5, half * 2.0));
        }
    } else {
        // No peaks yet, or the asset had no samples: keep the lane quiet, no fake silence bars.
        CGContextSetFillColorWithColor(ctx, re_col(re_alpha(ink, 0.30)).CGColor);
        CGContextFillRect(ctx, CGRectMake(r.origin.x, mid - 0.25, r.size.width, 0.5));
    }
    CGContextRestoreGState(ctx);
}

// Names a lane, clear of the left trim handle and on a backing the waveform doesn't show through.
static inline void re_draw_lane_label(CGContextRef ctx, const RePal *p, CGRect r, BOOL isSys, BOOL live) {
    NSFont *f = re_font(10.0, NSFontWeightSemibold, NO);
    CGFloat w = ceil(re_measure(@"Mic", f)) + 12.0, h = 16.0;
    CGRect b = CGRectMake(r.origin.x + 10.0, CGRectGetMidY(r) - h * 0.5, w, h);
    re_fill_rr(ctx, b, h * 0.5, re_alpha(isSys ? p->sysBg : p->micBg, 0.94));
    re_fill_rr(ctx, b, h * 0.5, p->dark ? (ReRgba){0x121216, 0.55} : (ReRgba){0xFFFFFF, 0.72});
    ReRgba ink = isSys ? p->sysInk : p->micInk;
    re_text(ctx, isSys ? @"Sys" : @"Mic", b, f, live ? ink : re_alpha(ink, 0.55), NSTextAlignmentCenter, YES);
}

// The selection's frame and its 10 pt handles. Faded as one piece, so the frame never shows through a handle.
static inline void re_draw_trim(CGContextRef ctx, const RePal *p, const ReLayout *ly, const ReState *st) {
    CGRect tr = ly->wellTracks;
    double span = re_visible_span(st);
    BOOL trimmed = st->trimStartSec > 0.005 || st->trimEndSec < st->durationSec - 0.005;
    ReRgba fill = p->dark ? (ReRgba){0xF5F5F7, 1} : (ReRgba){0x161618, 1};
    ReRgba rim = p->dark ? (ReRgba){0x000000, 0.38} : (ReRgba){0xFFFFFF, 0.68};
    CGContextSaveGState(ctx);
    CGContextSetAlpha(ctx, (trimmed || st->showGrips || st->hoveringTimeline) ? 1.0 : 0.65);
    CGContextBeginTransparencyLayer(ctx, NULL);
    // Ends that are zoomed out of view run past the well and are cut off there.
    CGFloat lim = 4.0 * RE_LANE_R;
    CGFloat ax = fmax(tr.origin.x - lim, re_time_to_x(ly, st, st->trimStartSec));
    CGFloat bx = fmin(CGRectGetMaxX(tr) + lim, re_time_to_x(ly, st, st->trimEndSec));
    if (bx > ax + 2.0) {
        CGContextSaveGState(ctx);
        CGContextClipToRect(ctx, CGRectInset(tr, -1.0, -1.0));
        re_stroke_rr(ctx, CGRectMake(ax - 0.75, tr.origin.y - 0.5, bx - ax + 1.5, tr.size.height + 1.0), RE_LANE_R + 0.5, 1.5, re_alpha(fill, 0.92));
        CGContextRestoreGState(ctx);
    }
    double ends[2] = { st->trimStartSec, st->trimEndSec };
    CGFloat gh = fmin(RE_HANDLE_H, tr.size.height);
    for (int i = 0; i < 2; i++) {
        if (ends[i] < st->panSec - 1e-6 || ends[i] > st->panSec + span + 1e-6) continue;
        CGFloat gx = re_time_to_x(ly, st, ends[i]);
        CGRect gr = CGRectMake(gx - RE_HANDLE_W * 0.5, round(CGRectGetMidY(tr) - gh * 0.5), RE_HANDLE_W, gh);
        CGContextSaveGState(ctx);
        CGContextSetShadowWithColor(ctx, CGSizeZero, 4.0, hg_black(p->dark ? 0.45 : 0.22).CGColor);
        re_fill_rr(ctx, gr, RE_HANDLE_W * 0.5, fill);
        CGContextRestoreGState(ctx);
        re_stroke_rr(ctx, gr, RE_HANDLE_W * 0.5, 0.5, rim);
        re_fill_rr(ctx, CGRectMake(gx - 1.0, CGRectGetMidY(gr) - 7.0, 2.0, 14.0), 1.0, p->bgBase);
    }
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);
}

static inline void re_draw_timeline(CGContextRef ctx, const RePal *p, const ReLayout *ly, const ReState *st,
                                    NSArray<HexReFilmFrame *> *frames, NSArray<NSNumber *> *micPeaks,
                                    NSArray<NSNumber *> *sysPeaks, ReHitList *hits) {
    CGRect wb = ly->timeline;
    re_hit_add(hits, wb, RE_HIT_TIMELINE, st->durationSec > 0.0, 3);
    if (!ctx) return;
    re_fill_rr(ctx, wb, RE_WELL_R, p->wellBg);
    re_stroke_rr(ctx, wb, RE_WELL_R, 0.5, p->borderMuted);

    // Ruler
    CGFloat rx0 = wb.origin.x + RE_WELL_EDGE, ry0 = wb.origin.y + RE_WELL_PAD;
    if (st->durationSec > 0.0) {
        double step = re_tick_step(ly, st), span = re_visible_span(st);
        NSFont *rf = re_font(11.0, NSFontWeightRegular, YES);
        double at = ceil(st->panSec / step) * step;
        while (at <= st->panSec + span + 1e-6 && at < st->durationSec - 1e-6) {
            CGFloat x = re_time_to_x(ly, st, at) - rx0;
            int sec = (int)floor(at + 1e-6);
            NSString *lbl = (step < 0.999)
                ? [NSString stringWithFormat:@"%02d:%02d.%02d", sec / 60, sec % 60, (int)llround((at - floor(at)) * 100.0) % 100]
                : [NSString stringWithFormat:@"%02d:%02d", sec / 60, sec % 60];
            CGFloat lw = ceil(re_measure(lbl, rf));
            CGFloat lx = (at < 1e-6) ? x : x - lw * 0.5;
            if (lx >= 0.0 && lx + lw <= ly->trackW) {
                re_text(ctx, lbl, CGRectMake(rx0 + lx, ry0 - 2.0, lw + 2.0, 14.0), rf, p->textMuted, NSTextAlignmentLeft, YES);
                re_fill_rr(ctx, CGRectMake(rx0 + x, ry0 + 19.0, 1.0, 6.0), 0, re_alpha(p->textMuted, 0.40));
            }
            at += step;
        }
    }

    // Tracks: filmstrip + waveforms
    CGRect tr = ly->wellTracks;
    CGRect fsR = CGRectMake(tr.origin.x, tr.origin.y, tr.size.width, RE_VIDEO_H);
    CGContextSaveGState(ctx);
    hg_clip(ctx, fsR, RE_LANE_R);
    re_fill_rr(ctx, fsR, 0.0, p->layer02);
    if (frames.count > 0 && st->durationSec > 0.0) {
        CGFloat full = re_time_to_x(ly, st, st->durationSec) - re_time_to_x(ly, st, 0.0);
        CGFloat aspect = (st->width > 0 && st->height > 0) ? (CGFloat)st->width / (CGFloat)st->height : 106.0 / RE_VIDEO_H;
        CGFloat tileW = RE_VIDEO_H * fmax(0.75, fmin(2.0, aspect));
        int cnt = (int)fmax(4.0, round(full / tileW));
        CGFloat cell = full / (CGFloat)cnt;
        CGFloat orig = re_time_to_x(ly, st, 0.0);
        int i0 = (int)fmax(0.0, floor((tr.origin.x - orig) / cell));
        ReRgba seam = p->dark ? (ReRgba){0xFFFFFF, 0.12} : (ReRgba){0x000000, 0.10};
        for (int i = i0; i < cnt; i++) {
            CGFloat cx = orig + (CGFloat)i * cell;
            if (cx >= CGRectGetMaxX(tr)) break;
            double at = st->durationSec * ((double)i + 0.5) / (double)cnt;
            CGImageRef img = re_nearest_frame(frames, at);
            if (img) re_draw_img_aspect_fill(ctx, img, CGRectMake(floor(cx), fsR.origin.y, ceil(cx + cell) - floor(cx), RE_VIDEO_H));
            if (cx > tr.origin.x + 0.5) re_fill_rr(ctx, CGRectMake(floor(cx), fsR.origin.y, 0.5, RE_VIDEO_H), 0, seam);
        }
    }
    CGContextRestoreGState(ctx);

    CGRect lanes[3] = { fsR, CGRectZero, CGRectZero };
    int nl = 1;
    CGFloat wy = CGRectGetMaxY(fsR) + RE_LANE_GAP;
    if (st->hasMic) {
        lanes[nl] = CGRectMake(tr.origin.x, wy, tr.size.width, RE_WAVE_H);
        re_draw_waveform(ctx, p, ly, st, lanes[nl++], micPeaks, NO, st->micOn, st->micPct);
        wy += RE_WAVE_H + RE_LANE_GAP;
    }
    if (st->hasSys) {
        lanes[nl] = CGRectMake(tr.origin.x, wy, tr.size.width, RE_WAVE_H);
        re_draw_waveform(ctx, p, ly, st, lanes[nl++], sysPeaks, YES, st->sysOn, st->sysPct);
    }
    if (st->durationSec <= 0.0) {
        if (st->hasMic) re_draw_lane_label(ctx, p, lanes[1], NO, YES);
        if (st->hasSys) re_draw_lane_label(ctx, p, lanes[nl - 1], YES, YES);
        return;
    }

    // What is cut is shaded inside each lane's own rounded bounds, leaving the gaps between them clean.
    CGFloat ax = fmax(tr.origin.x, fmin(CGRectGetMaxX(tr), re_time_to_x(ly, st, st->trimStartSec)));
    CGFloat bx = fmax(tr.origin.x, fmin(CGRectGetMaxX(tr), re_time_to_x(ly, st, st->trimEndSec)));
    if (ax > tr.origin.x || bx < CGRectGetMaxX(tr)) {
        CGContextSaveGState(ctx);
        CGContextBeginPath(ctx);
        for (int i = 0; i < nl; i++) hg_add(ctx, lanes[i], RE_LANE_R);
        CGContextClip(ctx);
        if (ax > tr.origin.x) re_fill_rr(ctx, CGRectMake(tr.origin.x, tr.origin.y, ax - tr.origin.x, tr.size.height), 0, p->trimDim);
        if (bx < CGRectGetMaxX(tr)) re_fill_rr(ctx, CGRectMake(bx, tr.origin.y, CGRectGetMaxX(tr) - bx, tr.size.height), 0, p->trimDim);
        CGContextRestoreGState(ctx);
    }
    if (st->hasMic) re_draw_lane_label(ctx, p, lanes[1], NO, st->micOn && st->micPct > 0);
    if (st->hasSys) re_draw_lane_label(ctx, p, lanes[nl - 1], YES, st->sysOn && st->sysPct > 0);

    CGFloat needleTop = tr.origin.y - RE_PLAYHEAD_RISE, needleH = tr.size.height + RE_PLAYHEAD_RISE + 1.0;
    double span = re_visible_span(st);
    if (st->hoveringTimeline && st->hoverSec >= st->panSec && st->hoverSec <= st->panSec + span) {
        CGFloat hx = re_time_to_x(ly, st, st->hoverSec);
        CGFloat px = re_time_to_x(ly, st, st->playheadSec);
        if (fabs(hx - ax) >= 7.0 && fabs(hx - bx) >= 7.0 && fabs(hx - px) >= 7.0) {
            re_draw_needle(ctx, p, hx, needleTop, needleH, YES);
        }
    }
    re_draw_trim(ctx, p, ly, st);
    if (st->playheadSec >= st->panSec - 1e-6 && st->playheadSec <= st->panSec + span + 1e-6) {
        re_draw_needle(ctx, p, re_time_to_x(ly, st, st->playheadSec), needleTop, needleH, NO);
    }
}

#endif // HEX_REC_EDITOR_VIEWS_H
