// The recording editor's frame in the screenshot editor's v4 language: floating 38 pt glass plates above and below
// (each group its own piece of glass, Export the one solid button), the video's lift off the canvas, and the
// window size a recording opens at.
#ifndef HEX_REC_EDITOR_CHROME_H
#define HEX_REC_EDITOR_CHROME_H

#import "rec_editor_views.h"

enum {
    RE_PLATE_CLOSE = 0, RE_PLATE_TITLE, RE_PLATE_CONTROLS, RE_PLATE_COPY, RE_PLATE_SHORTCUTS,
    RE_PLATE_TRASH, RE_PLATE_RESET, RE_PLATE_STATUS, RE_PLATE_HISTORY, RE_PLATE_SEND,
    RE_PLATE_COUNT,
};
enum { RE_PANE_POP = 0, RE_PANE_MENU, RE_PANE_COUNT };
_Static_assert(RE_PLATE_COUNT == 10 && RE_PLATE_COUNT <= HG_PANES_MAX, "bar plates must fit one HexRePanes");

static const HgPaneSpec RE_GLASS[RE_PLATE_COUNT] = {
    [RE_PLATE_CLOSE]     = { HG_FROSTED, 0.0 },
    [RE_PLATE_TITLE]     = { HG_FROSTED, 0.0 },
    [RE_PLATE_CONTROLS]  = { HG_FROSTED, 0.0 },
    [RE_PLATE_COPY]      = { HG_FROSTED, 0.0 },
    [RE_PLATE_SHORTCUTS] = { HG_FROSTED, 0.0 },
    [RE_PLATE_TRASH]     = { HG_FROSTED, 0.0 },
    [RE_PLATE_RESET]     = { HG_FROSTED, 0.0 },
    [RE_PLATE_STATUS]    = { HG_FROSTED, 0.0 },
    [RE_PLATE_HISTORY]   = { HG_FROSTED, 0.0 },
    [RE_PLATE_SEND]      = { HG_FROSTED, 0.0 },
};
static const HgPaneSpec RE_POP_GLASS[RE_PANE_COUNT] = {
    [RE_PANE_POP]  = { HG_FROSTED, HG_TINT_SHEET },
    [RE_PANE_MENU] = { HG_FROSTED, HG_TINT_SHEET },
};

enum { RE_G_CLOSE = 0, RE_G_LAYERS, RE_G_AUDIO, RE_G_COPY, RE_G_CHECK, RE_G_HELP, RE_G_TRASH, RE_G_RESET, RE_G_UNDO, RE_G_REDO, RE_G_OPENCODE };

static const CGFloat RE_TITLE_PAD = 14.0, RE_TITLE_MIN_W = 110.0, RE_TITLE_KEEP_W = 280.0, RE_RENAME_MIN_W = 220.0;
static const CGFloat RE_DIM_GAP = 6.0, RE_STATUS_PAD = 12.0, RE_STATUS_NOTE_W = 88.0, RE_STATUS_MIN_W = 56.0;
static const CGFloat RE_GLYPH_ADV = 21.0, RE_GLYPH_PT = 13.5, RE_CHIP_PAD = 8.0, RE_CHEV_ADV = 14.0, RE_SEP_W = 9.0;
static const CGFloat RE_HISTORY_CLEAR = 16.0, RE_TIGHT_GAP = 4.0, RE_SCREEN_MARGIN = 48.0;

typedef struct {
    CGRect plate[RE_PLATE_COUNT]; // view space; empty for a plate that is hidden
    CGRect exportBtn, layers, audio;
    CGFloat topGap, botGap;
    BOOL showDims, compactCopy, compactControls, shortStatus, compactReset, compactSend;
} ReBars;

// ---- Shadows ----
// A soft shadow under `r` that leaves `r` itself clear, built in view space so `dy` is down whoever made `ctx`.
static inline void re_draw_soft_shadow(CGContextRef ctx, CGRect r, CGFloat rad, CGFloat blur, CGFloat dy, CGFloat alpha) {
    if (!ctx || CGRectIsEmpty(r) || alpha <= 0.0) return;
    const int n = 12;
    CGContextSaveGState(ctx);
    CGContextBeginPath(ctx);
    CGContextAddRect(ctx, CGRectInset(r, -(blur + dy + 2.0), -(blur + dy + 2.0)));
    hg_add(ctx, CGRectInset(r, 0.25, 0.25), rad - 0.25);
    CGContextEOClip(ctx);
    // Rings laid from the outside in, each a little darker, so the falloff has no visible steps.
    CGFloat done = 0.0;
    for (int i = 0; i < n; i++) {
        CGFloat t = ((CGFloat)i + 1.0) / (CGFloat)n;
        CGFloat want = alpha * (CGFloat)hg_ease(t);
        CGFloat a = (want - done) / (1.0 - done);
        done = want;
        CGFloat grow = blur * (0.75 - 1.1 * ((CGFloat)i + 0.5) / (CGFloat)n);
        CGRect ring = CGRectOffset(CGRectInset(r, -grow, -grow), 0.0, dy);
        if (ring.size.width > 0.0 && ring.size.height > 0.0) hg_fill(ctx, ring, fmax(0.0, rad + grow), hg_black(a));
    }
    CGContextRestoreGState(ctx);
}

static inline void re_draw_video_shadow(CGContextRef ctx, const RePal *p, const ReLayout *ly) {
    re_draw_soft_shadow(ctx, ly->videoRect, RE_INNER_R, 12.0, 4.0, p->dark ? 0.28 : 0.10);
}

// ---- Window sizing ----
static inline BOOL re_frame_valid(CGRect f) {
    return isfinite(f.origin.x) && isfinite(f.origin.y) && isfinite(f.size.width) && isfinite(f.size.height) &&
           f.size.width > 0.0 && f.size.height > 0.0;
}
static inline NSSize re_min_window_size(CGRect vf) {
    return re_frame_valid(vf) ? NSMakeSize(fmin(RE_MIN_W, vf.size.width), fmin(RE_MIN_H, vf.size.height))
                              : NSMakeSize(RE_MIN_W, RE_MIN_H);
}
static inline NSRect re_centered_frame(CGFloat w, CGFloat h, CGRect vf) {
    return NSMakeRect(vf.origin.x + round((vf.size.width - w) * 0.5), vf.origin.y + round((vf.size.height - h) * 0.5), w, h);
}
// Before the recording's size is known.
static inline NSRect re_default_window_frame(CGRect vf) {
    if (!re_frame_valid(vf)) return NSMakeRect(0.0, 0.0, RE_WIN_W, RE_WIN_H);
    return re_centered_frame(fmin(RE_WIN_W, vf.size.width), fmin(RE_WIN_H, vf.size.height), vf);
}

// Video pixels per point of what was recorded. A sidecar knows the recorded size in points, so a 1× or
// downscaled recording isn't taken for a Retina one; without a sidecar, assume the screen's scale.
static inline CGFloat re_clamp_video_scale(CGFloat s) { return (isfinite(s) && s > 0.0) ? fmax(0.5, fmin(8.0, s)) : 1.0; }
static inline CGFloat re_video_scale(int videoW, CGSize refSize, CGFloat screenScale) {
    if (videoW > 0 && isfinite(refSize.width) && refSize.width > 0.0) return re_clamp_video_scale((CGFloat)videoW / refSize.width);
    return re_clamp_video_scale(screenScale);
}

// The window a recording opens in, centred on `visibleFrame`: the video at up to its own size in points (twice
// that when tiny), room for the bars, transport and timeline, and never so narrow the timeline is cramped.
static inline NSRect re_initial_window_frame(int videoW, int videoH, CGFloat scale, int waveLanes, NSRect visibleFrame) {
    if (!re_frame_valid(visibleFrame)) return NSMakeRect(0.0, 0.0, RE_WIN_W, RE_WIN_H);
    CGFloat vw = visibleFrame.size.width, vh = visibleFrame.size.height;
    CGFloat marginX = vw < 1024.0 ? 24.0 : RE_SCREEN_MARGIN, marginY = vh < 700.0 ? 24.0 : RE_SCREEN_MARGIN;
    CGFloat availW = vw > 2.0 * marginX + 1.0 ? vw - 2.0 * marginX : vw;
    CGFloat availH = vh > 2.0 * marginY + 1.0 ? vh - 2.0 * marginY : vh;
    if (videoW <= 0 || videoH <= 0) return re_centered_frame(fmin(RE_WIN_W, availW), fmin(RE_WIN_H, availH), visibleFrame);

    CGFloat sc = re_clamp_video_scale(scale);
    CGFloat logW = fmax((CGFloat)videoW / sc, 1.0), logH = fmax((CGFloat)videoH / sc, 1.0);
    CGFloat cap = fmax(logW, logH) < 320.0 ? 2.0 : 1.0;
    CGFloat chrome = re_chrome_h(waveLanes);
    CGFloat roomW = fmax(availW - 2.0 * RE_PAD, 1.0), roomH = fmax(availH - chrome, 1.0);
    CGFloat fit = fmin(fmin(roomW / logW, roomH / logH), cap);
    CGFloat minW = fmin(fmax(RE_PREF_MIN_W, RE_MIN_W), availW), minH = fmin(RE_MIN_H, availH);
    CGFloat pw = fmin(fmax(round(logW * fit) + 2.0 * RE_PAD, minW), availW);
    CGFloat ph = fmin(fmax(round(logH * fit) + chrome, minH), availH);
    return re_centered_frame(pw, ph, visibleFrame);
}

// ---- Glyphs ----
// Canonical 24x24 OpenCode provider mark, as se_draw_opencode_icon draws it.
static inline void re_draw_opencode_icon(CGContextRef ctx, CGFloat cx, CGFloat cy, CGFloat side, NSColor *c) {
    CGFloat s = side / 24.0;
    CGColorRef base = c.CGColor;
    CGColorRef dim = CGColorCreateCopyWithAlpha(base, CGColorGetAlpha(base) * 0.4);
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, cx, cy);
    CGContextScaleCTM(ctx, s, hg_y_down(ctx) ? s : -s);
    CGContextTranslateCTM(ctx, -12.0, -12.0);
    if (dim) {
        CGContextSetFillColorWithColor(ctx, dim);
        CGContextFillRect(ctx, CGRectMake(8.4, 10.2, 7.2, 7.2));
        CGColorRelease(dim);
    }
    CGContextBeginPath(ctx);
    CGContextAddRect(ctx, CGRectMake(4.8, 3.0, 14.4, 18.0));
    CGContextAddRect(ctx, CGRectMake(8.4, 6.6, 7.2, 10.8));
    CGContextSetFillColorWithColor(ctx, base);
    CGContextEOFillPath(ctx);
    CGContextRestoreGState(ctx);
}

static inline void re_glyph(CGContextRef ctx, int g, CGFloat cx, CGFloat cy, NSColor *c) {
    static const struct { __unsafe_unretained NSString *name; CGFloat pt; } kG[] = {
        [RE_G_CLOSE] = { @"xmark", 13.0 }, [RE_G_LAYERS] = { @"square.3.layers.3d", 13.0 },
        [RE_G_AUDIO] = { @"slider.horizontal.3", 13.0 }, [RE_G_COPY] = { @"doc.on.doc", 12.5 },
        [RE_G_CHECK] = { @"checkmark", 12.5 }, [RE_G_HELP] = { @"questionmark", 13.0 },
        [RE_G_TRASH] = { @"trash", 13.5 }, [RE_G_RESET] = { @"arrow.counterclockwise", 12.5 },
        [RE_G_UNDO] = { @"arrow.uturn.backward", 13.5 }, [RE_G_REDO] = { @"arrow.uturn.forward", 13.5 },
    };
    if (!ctx) return;
    if (g == RE_G_OPENCODE) { re_draw_opencode_icon(ctx, cx, cy, round(RE_GLYPH_PT * 1.2), c); return; }
    BOOL heavy = (g == RE_G_CHECK || g == RE_G_HELP);
    hg_draw_symbol(ctx, kG[g].name, kG[g].pt, heavy ? NSFontWeightSemibold : NSFontWeightMedium, cx, cy, c);
}

// ---- What the plates say and how wide that is ----
static inline NSString *re_display_name(NSString *stem, NSString *ext) {
    return [NSString stringWithFormat:@"%@.%@", stem.length ? stem : @"Hex Recording", ext.length ? ext : @"mp4"];
}
static inline NSString *re_dims_text(const ReState *st) { return [NSString stringWithFormat:@"· %d×%d", st->width, st->height]; }
static inline NSString *re_fmt_selection(double sec, BOOL brief) { return [NSString stringWithFormat:(brief ? @"%.2fs" : @"%.2fs selected"), fmax(0.0, sec)]; }
static inline NSString *re_status_text(const ReState *st, NSString *note, BOOL brief) {
    return note.length ? note : re_fmt_selection(st->trimEndSec - st->trimStartSec, brief);
}

static inline CGFloat re_plate_w(CGFloat inner) { return inner + 2.0 * RE_PLATE_IN; }
static inline CGFloat re_chip_w(NSString *label) { return re_plate_w(9.0 + RE_GLYPH_ADV + hg_text_w(label, HG_F_BODY) + 11.0); }
static inline CGFloat re_copy_w(void) { return re_chip_w(@"Copied"); } // fixed width for Copy / Copied
static inline CGFloat re_export_w(void) { return hg_text_w(@"Export", HG_F_STRONG) + 32.0; }
static inline CGFloat re_menu_chip_w(NSString *label, BOOL compact) {
    return compact ? RE_ITEM_H : RE_CHIP_PAD + RE_GLYPH_ADV + hg_text_w(label, HG_F_BODY) + RE_CHEV_ADV + RE_CHIP_PAD - 1.0;
}
static inline BOOL re_has_audio(const ReState *st) { return st->hasMic || st->hasSys; }
static inline CGFloat re_controls_w(const ReState *st, BOOL compact) {
    CGFloat w = re_menu_chip_w(@"Layers", compact);
    if (re_has_audio(st)) w += RE_SEP_W + re_menu_chip_w(@"Audio", compact);
    return re_plate_w(w);
}
static inline CGFloat re_title_w(NSString *name) { return ceil(hg_text_w(name, HG_F_BODY)) + 2.0 * RE_TITLE_PAD; }
static inline CGFloat re_dims_w(const ReState *st) { return RE_DIM_GAP + hg_text_w(re_dims_text(st), HG_F_BADGE); }
// Everything on the top bar but the title, gaps included.
static inline CGFloat re_top_fixed_w(const ReState *st, const ReBars *b) {
    return 2.0 * RE_BAR_H + re_controls_w(st, b->compactControls) + (b->compactCopy ? RE_BAR_H : re_copy_w()) +
           re_export_w() + 5.0 * b->topGap;
}

// Top bar: [×] [name · W×H] [Layers | Audio] … [Copy] [Export] [?]. As room runs out the size goes, then Copy's
// label, then Layers' and Audio's, then the gaps tighten, and last the name is cut short. A very long name only
// holds RE_TITLE_KEEP_W before that, rather than stripping every label off a wide window.
static inline void re_layout_top_bar(ReBars *b, const ReLayout *ly, const ReState *st, NSString *name) {
    CGFloat x = ly->header.origin.x, y = ly->header.origin.y, avail = ly->header.size.width;
    CGFloat titleFull = fmax(re_title_w(name), RE_TITLE_MIN_W), keep = fmin(titleFull, RE_TITLE_KEEP_W);
    b->topGap = RE_PLATE_GAP;
    b->showDims = !ly->compact && st->width > 0 && st->height > 0;
    if (b->showDims && re_top_fixed_w(st, b) + keep + re_dims_w(st) > avail) b->showDims = NO;
    if (re_top_fixed_w(st, b) + keep > avail) b->compactCopy = YES;
    if (re_top_fixed_w(st, b) + keep > avail) b->compactControls = YES;
    if (re_top_fixed_w(st, b) + keep > avail) b->topGap = RE_TIGHT_GAP;

    CGFloat room = fmax(RE_BAR_H, avail - re_top_fixed_w(st, b));
    CGFloat want = titleFull + (b->showDims ? re_dims_w(st) : 0.0);
    if (st->renaming) { b->showDims = NO; want = fmax(RE_RENAME_MIN_W, titleFull + 16.0); }
    CGFloat titleW = fmin(want, room); // the collapsed bar leaves more than RE_TITLE_MIN_W even at RE_MIN_W

    b->plate[RE_PLATE_CLOSE] = CGRectMake(x, y, RE_BAR_H, RE_BAR_H);
    x += RE_BAR_H + b->topGap;
    b->plate[RE_PLATE_TITLE] = CGRectMake(x, y, titleW, RE_BAR_H);
    x += titleW + b->topGap;
    b->plate[RE_PLATE_CONTROLS] = CGRectMake(x, y, re_controls_w(st, b->compactControls), RE_BAR_H);
    b->layers = CGRectMake(x + RE_PLATE_IN, y + RE_PLATE_IN, re_menu_chip_w(@"Layers", b->compactControls), RE_ITEM_H);
    b->audio = re_has_audio(st) ? CGRectMake(CGRectGetMaxX(b->layers) + RE_SEP_W, y + RE_PLATE_IN,
                                             re_menu_chip_w(@"Audio", b->compactControls), RE_ITEM_H) : CGRectZero;

    CGFloat rx = CGRectGetMaxX(ly->header) - RE_BAR_H;
    b->plate[RE_PLATE_SHORTCUTS] = CGRectMake(rx, y, RE_BAR_H, RE_BAR_H);
    CGFloat ew = re_export_w();
    rx -= b->topGap + ew;
    b->exportBtn = CGRectMake(rx, y, ew, RE_BAR_H);
    CGFloat cw = b->compactCopy ? RE_BAR_H : re_copy_w();
    rx -= b->topGap + cw;
    b->plate[RE_PLATE_COPY] = CGRectMake(rx, y, cw, RE_BAR_H);
}

static inline CGFloat re_status_w(NSString *s) { return fmax(RE_BAR_H, hg_text_w(s, HG_F_BADGE) + 2.0 * RE_STATUS_PAD); }
// Sized for the whole recording, so the plate holds still while a trim is dragged.
static inline CGFloat re_status_full_w(const ReState *st, NSString *note, BOOL brief) {
    return re_status_w(note.length ? note : re_fmt_selection(st->durationSec, brief));
}

// Bottom bar: [Trash] [Reset] [status] … [Undo|Redo], centred with 16 pt clear each side … [Send].
// Shortens the status, then collapses Reset, Send and the gaps, and only then drops the status.
static inline void re_layout_bottom_bar(ReBars *b, const ReLayout *ly, const ReState *st, NSString *note) {
    CGFloat y = ly->footer.origin.y, histW = re_plate_w(2.0 * RE_ITEM_H);
    CGFloat hx = round(ly->panel.origin.x + (ly->panel.size.width - histW) * 0.5);
    b->plate[RE_PLATE_HISTORY] = CGRectMake(hx, y, histW, RE_BAR_H);
    CGFloat left = fmax(0.0, hx - RE_HISTORY_CLEAR - ly->footer.origin.x);
    CGFloat right = fmax(0.0, CGRectGetMaxX(ly->footer) - (hx + histW + RE_HISTORY_CLEAR));
    CGFloat fullReset = re_chip_w(@"Reset"), fullSend = re_chip_w(@"Send");
    CGFloat longS = re_status_full_w(st, note, NO), shortS = re_status_full_w(st, note, YES);
    if (note.length) shortS = fmin(longS, RE_STATUS_NOTE_W + 2.0 * RE_STATUS_PAD); // a long message is cut instead

    BOOL hasStatus = note.length > 0 || st->durationSec > 0.0;
    CGFloat lead = RE_BAR_H; // Trash
    b->botGap = RE_PLATE_GAP;
    b->shortStatus = hasStatus && lead + fullReset + 2.0 * b->botGap + longS > left;
    CGFloat need = hasStatus ? (b->shortStatus ? shortS : longS) : 0.0;
    for (int step = 0; step < 4; step++) {
        CGFloat lw = lead + b->botGap + (b->compactReset ? RE_BAR_H : fullReset) + (need > 0.0 ? b->botGap + need : 0.0);
        CGFloat rw = b->compactSend ? RE_BAR_H : fullSend;
        if (lw <= left && rw <= right) break;
        if (step == 0) b->compactReset = YES;
        else if (step == 1) b->compactSend = YES;
        else if (step == 2) b->botGap = RE_TIGHT_GAP;
        else if (lw > left) need = note.length ? RE_STATUS_MIN_W : 0.0;
    }

    CGFloat x = ly->footer.origin.x, resetW = b->compactReset ? RE_BAR_H : fullReset;
    b->plate[RE_PLATE_TRASH] = CGRectMake(x, y, RE_BAR_H, RE_BAR_H);
    x += RE_BAR_H + b->botGap;
    b->plate[RE_PLATE_RESET] = CGRectMake(x, y, resetW, RE_BAR_H);
    x += resetW + b->botGap;
    CGFloat room = ly->footer.origin.x + left - x;
    b->plate[RE_PLATE_STATUS] = (need > 0.0 && room >= need)
        ? CGRectMake(x, y, fmin(room, re_status_full_w(st, note, b->shortStatus)), RE_BAR_H) : CGRectZero;

    CGFloat sendW = b->compactSend ? RE_BAR_H : fullSend;
    b->plate[RE_PLATE_SEND] = CGRectMake(CGRectGetMaxX(ly->footer) - sendW, y, sendW, RE_BAR_H);
}

static inline ReBars re_layout_bars(const ReLayout *ly, const ReState *st, NSString *name, NSString *note) {
    ReBars b; memset(&b, 0, sizeof(b));
    re_layout_top_bar(&b, ly, st, name);
    re_layout_bottom_bar(&b, ly, st, note);
    return b;
}

// Where popovers and the rename field hang from. Anchors span their plate's outer edge.
static inline CGRect re_plate_anchor(CGRect item, CGRect plate) {
    return CGRectIsEmpty(item) ? CGRectZero : CGRectMake(item.origin.x - RE_PLATE_IN, plate.origin.y, item.size.width + 2.0 * RE_PLATE_IN, plate.size.height);
}
static inline void re_store_anchors(const ReBars *b, ReState *st) {
    st->layersBtnRect = re_plate_anchor(b->layers, b->plate[RE_PLATE_CONTROLS]);
    st->audioBtnRect = re_plate_anchor(b->audio, b->plate[RE_PLATE_CONTROLS]);
    st->shortcutsBtnRect = b->plate[RE_PLATE_SHORTCUTS];
    st->trashBtnRect = b->plate[RE_PLATE_TRASH];
    st->sendBtnRect = b->plate[RE_PLATE_SEND];
    st->renameRect = CGRectInset(b->plate[RE_PLATE_TITLE], RE_PLATE_IN, RE_PLATE_IN);
}

// ---- Controls on glass. With `ctx` NULL nothing is drawn, only hit rects are recorded ----
static inline NSColor *re_control(CGContextRef ctx, const RePal *p, const ReState *st, CGRect r, int tag, BOOL on, BOOL en) {
    HgTouch t = { en && st->hoverTag == tag, en && st->pressedTag == tag, on ? 1.0 : 0.0 };
    hg_draw_control(ctx, r, r.size.height * 0.5, HG_QUIET, t, p->dark);
    return en ? hg_control_ink(HG_QUIET, t, NO, p->dark) : hg_ink(p->dark, HG_INK_3);
}
static inline void re_glyph_button(CGContextRef ctx, const RePal *p, const ReState *st, CGRect hit, CGRect r, int tag, int g,
                                   BOOL on, BOOL en, ReHitList *hits) {
    re_hit_add(hits, hit, tag, en, 1);
    if (ctx) re_glyph(ctx, g, CGRectGetMidX(r), CGRectGetMidY(r), re_control(ctx, p, st, r, tag, on, en));
}
// A plate that is one button: a glyph, and its label unless collapsed.
static inline void re_chip_plate(CGContextRef ctx, const RePal *p, const ReState *st, CGRect plate, int tag, int g, NSString *label,
                                 BOOL compact, BOOL on, BOOL en, NSColor *tint, ReHitList *hits) {
    re_hit_add(hits, plate, tag, en, 1);
    if (!ctx) return;
    CGRect inner = CGRectInset(plate, RE_PLATE_IN, RE_PLATE_IN);
    CGFloat mid = CGRectGetMidY(plate);
    NSColor *ink = re_control(ctx, p, st, inner, tag, on, en);
    if (tint) ink = tint;
    if (compact) { re_glyph(ctx, g, CGRectGetMidX(inner), mid, ink); return; }
    CGFloat lw = hg_text_w(label, HG_F_BODY);
    CGFloat x = inner.origin.x + round((inner.size.width - (RE_GLYPH_ADV + lw)) * 0.5);
    re_glyph(ctx, g, x + 8.0, mid, ink);
    hg_text(ctx, label, HG_F_BODY, x + RE_GLYPH_ADV, mid, lw + 1.0, -1, ink);
}
static inline void re_menu_chip(CGContextRef ctx, const RePal *p, const ReState *st, const ReBars *b, CGRect hit, CGRect r,
                                int tag, int g, NSString *label, BOOL on, ReHitList *hits) {
    if (b->compactControls) { re_glyph_button(ctx, p, st, hit, r, tag, g, on, YES, hits); return; }
    re_hit_add(hits, hit, tag, YES, 1);
    if (!ctx) return;
    NSColor *ink = re_control(ctx, p, st, r, tag, on, YES);
    CGFloat mid = CGRectGetMidY(r), x = r.origin.x + RE_CHIP_PAD, lw = hg_text_w(label, HG_F_BODY);
    re_glyph(ctx, g, x + 8.0, mid, ink);
    hg_text(ctx, label, HG_F_BODY, x + RE_GLYPH_ADV, mid, lw + 1.0, -1, ink);
    hg_draw_symbol(ctx, @"chevron.down", 8.0, NSFontWeightSemibold, x + RE_GLYPH_ADV + lw + RE_CHEV_ADV - 4.0, mid + 0.5, hg_ink(p->dark, 0.5));
}

static inline void re_draw_title_plate(CGContextRef ctx, const RePal *p, const ReState *st, const ReBars *b, CGRect plate,
                                       NSString *name, ReHitList *hits) {
    CGRect inner = CGRectInset(plate, RE_PLATE_IN, RE_PLATE_IN);
    BOOL en = !re_is_busy(st);
    re_hit_add(hits, plate, RE_HIT_FILENAME, en && !st->renaming, 2);
    if (!ctx) return;
    if (st->renaming) {
        hg_draw_control(ctx, inner, RE_ITEM_H * 0.5, HG_SOFT, (HgTouch){ 0.0, 0.0, 0.0 }, p->dark);
        hg_stroke(ctx, inner, RE_ITEM_H * 0.5, 1.0, hg_ink(p->dark, 0.40));
        return;
    }
    (void)re_control(ctx, p, st, inner, RE_HIT_FILENAME, NO, en);
    CGFloat mid = CGRectGetMidY(plate);
    CGFloat dw = b->showDims ? re_dims_w(st) : 0.0;
    CGFloat room = plate.size.width - 2.0 * RE_TITLE_PAD - dw, nw = fmin(room, hg_text_w(name, HG_F_BODY));
    CGFloat x = plate.origin.x + RE_TITLE_PAD + floor(fmax(0.0, room - nw) * 0.5);
    hg_text(ctx, name, HG_F_BODY, x, mid, room, -1, en ? re_col(p->textBase) : re_col(p->textMuted));
    if (b->showDims) hg_text(ctx, re_dims_text(st), HG_F_BADGE, x + nw + RE_DIM_GAP, mid, dw, -1, re_col(p->textMuted));
}

static inline void re_draw_controls_plate(CGContextRef ctx, const RePal *p, const ReState *st, const ReBars *b, CGRect plate, ReHitList *hits) {
    BOOL audio = !CGRectIsEmpty(b->audio);
    CGFloat split = audio ? CGRectGetMaxX(b->layers) + RE_SEP_W * 0.5 : CGRectGetMaxX(plate);
    CGRect lh = CGRectMake(plate.origin.x, plate.origin.y, split - plate.origin.x, plate.size.height);
    re_menu_chip(ctx, p, st, b, lh, b->layers, RE_HIT_LAYERS, RE_G_LAYERS, @"Layers", st->openPop == RE_POP_LAYERS, hits);
    if (!audio) return;
    if (ctx) hg_seam(ctx, split, CGRectGetMidY(plate), 16.0, hg_ink(p->dark, HG_HAIR));
    CGRect ah = CGRectMake(split, plate.origin.y, CGRectGetMaxX(plate) - split, plate.size.height);
    re_menu_chip(ctx, p, st, b, ah, b->audio, RE_HIT_AUDIO, RE_G_AUDIO, @"Audio", st->openPop == RE_POP_AUDIO, hits);
}

static inline void re_draw_bar_plate(CGContextRef ctx, int which, const RePal *p, const ReState *st, const ReBars *b,
                                     NSString *name, NSString *note, ReHitList *hits) {
    if (which < 0 || which >= RE_PLATE_COUNT) return;
    CGRect plate = b->plate[which];
    if (CGRectIsEmpty(plate)) return;
    CGRect inner = CGRectInset(plate, RE_PLATE_IN, RE_PLATE_IN);
    BOOL busy = re_is_busy(st);
    CGFloat mid = CGRectGetMidY(plate);
    switch (which) {
        case RE_PLATE_CLOSE:
            re_glyph_button(ctx, p, st, plate, inner, RE_HIT_CLOSE, RE_G_CLOSE, NO, YES, hits);
            break;
        case RE_PLATE_TITLE:
            re_draw_title_plate(ctx, p, st, b, plate, name, hits);
            break;
        case RE_PLATE_CONTROLS:
            re_draw_controls_plate(ctx, p, st, b, plate, hits);
            break;
        case RE_PLATE_COPY: {
            NSColor *done = st->copiedFlash ? hg_rgba(p->dark ? HG_GREEN : 0x1B8F45, 1.0) : nil;
            re_chip_plate(ctx, p, st, plate, RE_HIT_COPY, st->copiedFlash ? RE_G_CHECK : RE_G_COPY,
                          st->copiedFlash ? @"Copied" : @"Copy", b->compactCopy, NO, !busy, done, hits);
            break;
        }
        case RE_PLATE_SHORTCUTS:
            re_glyph_button(ctx, p, st, plate, inner, RE_HIT_SHORTCUTS, RE_G_HELP, st->openPop == RE_POP_SHORTCUTS, YES, hits);
            break;
        case RE_PLATE_TRASH: {
            BOOL en = st->hasFile && !busy;
            re_hit_add(hits, plate, RE_HIT_TRASH, en, 1);
            if (!ctx) return;
            BOOL hot = en && (st->hoverTag == RE_HIT_TRASH || st->pressedTag == RE_HIT_TRASH || st->openPop == RE_POP_TRASH);
            if (hot) hg_fill(ctx, inner, inner.size.height * 0.5, hg_rgba(HG_RED, p->dark ? 0.20 : 0.14));
            NSColor *ink = !en ? hg_ink(p->dark, HG_INK_3)
                         : (hot ? hg_rgba(HG_RED, 1.0) : hg_control_ink(HG_QUIET, (HgTouch){ 0.0, 0.0, 0.0 }, NO, p->dark));
            re_glyph(ctx, RE_G_TRASH, CGRectGetMidX(inner), mid, ink);
            break;
        }
        case RE_PLATE_RESET:
            re_chip_plate(ctx, p, st, plate, RE_HIT_RESET, RE_G_RESET, @"Reset", b->compactReset, NO, re_is_modified(st) && !busy, nil, hits);
            break;
        case RE_PLATE_STATUS:
            if (ctx) hg_text(ctx, re_status_text(st, note, b->shortStatus), HG_F_BADGE, plate.origin.x + RE_STATUS_PAD, mid,
                             plate.size.width - 2.0 * RE_STATUS_PAD, 0, re_col(p->textMuted));
            break;
        case RE_PLATE_HISTORY: {
            CGRect u = CGRectMake(inner.origin.x, inner.origin.y, RE_ITEM_H, RE_ITEM_H);
            re_glyph_button(ctx, p, st, u, u, RE_HIT_UNDO, RE_G_UNDO, NO, st->canUndo && !busy, hits);
            u.origin.x += RE_ITEM_H;
            re_glyph_button(ctx, p, st, u, u, RE_HIT_REDO, RE_G_REDO, NO, st->canRedo && !busy, hits);
            break;
        }
        case RE_PLATE_SEND:
            re_chip_plate(ctx, p, st, plate, RE_HIT_SEND, RE_G_OPENCODE, @"Send", b->compactSend, st->openPop == RE_POP_SEND, !busy, nil, hits);
            break;
        default: break;
    }
}

// Stand-in glass for a picture of the editor.
static inline void re_draw_flat_plate(CGContextRef ctx, const RePal *p, CGRect r) {
    if (!ctx || CGRectIsEmpty(r)) return;
    re_draw_soft_shadow(ctx, r, RE_PLATE_R, 6.0, 2.0, p->dark ? 0.22 : 0.06);
    re_fill_rr(ctx, r, RE_PLATE_R, p->plate);
    re_stroke_rr(ctx, r, RE_PLATE_R, 0.5, p->edge);
}

// The one solid button, painted by the view itself as the screenshot editor's Copy is.
static inline void re_draw_export(CGContextRef ctx, const RePal *p, const ReState *st, const ReBars *b, ReHitList *hits) {
    CGRect r = b->exportBtn;
    BOOL en = !re_is_busy(st);
    re_hit_add(hits, r, RE_HIT_EXPORT, en, 1);
    if (!ctx) return;
    int kind = en ? HG_SOLID : HG_SOFT;
    HgTouch t = { en && st->hoverTag == RE_HIT_EXPORT, en && st->pressedTag == RE_HIT_EXPORT, 0.0 };
    if (en) re_draw_soft_shadow(ctx, r, RE_PLATE_R, 6.0, 2.0, p->dark ? 0.30 : 0.14);
    hg_draw_control(ctx, r, RE_PLATE_R, kind, t, p->dark);
    hg_text(ctx, @"Export", HG_F_STRONG, r.origin.x, CGRectGetMidY(r), r.size.width, 0,
            en ? hg_control_ink(kind, t, NO, p->dark) : re_col(p->textMuted));
}

#endif // HEX_REC_EDITOR_CHROME_H
