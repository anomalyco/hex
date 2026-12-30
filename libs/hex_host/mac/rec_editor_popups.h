// The recording editor's frame-by-frame strip, and what opens over it: Audio, Layers, Keyboard shortcuts, Send to,
// the Trash confirmation and the Export sheet.
#ifndef HEX_REC_EDITOR_POPUPS_H
#define HEX_REC_EDITOR_POPUPS_H

#import "rec_editor_chrome.h"
#import "rec_editor_send.h"

static inline CGFloat re_pop_radius(const ReState *st) { return st->openPop == RE_POP_EXPORT ? 22.0 : HG_POP_R; }

static inline void re_draw_precision(CGContextRef ctx, const RePal *p, const ReLayout *ly, const ReState *st,
                                     NSArray<HexReFilmFrame *> *frames, ReHitList *hits) {
    if (!ly->hasPrecision || st->durationSec <= 0.0) return;
    CGFloat w = (ly->precision.size.width - 6.0 * RE_LANE_GAP) / 7.0, h = ly->precision.size.height;
    double fps = st->fps > 1.0 ? st->fps : 60.0, step = 1.0 / fps;
    int centerIdx = (int)llround(st->playheadSec * fps);
    NSFont *mf = re_font(11.0, NSFontWeightRegular, YES);
    for (int i = 0; i < 7; i++) {
        int fi = centerIdx + (i - 3);
        double t = fmax(0.0, fmin(st->durationSec, (double)fi * step));
        CGRect cr = CGRectMake(ly->precision.origin.x + (CGFloat)i * (w + RE_LANE_GAP), ly->precision.origin.y, w, h);
        if (i == 3) { re_fill_rr(ctx, cr, 8.0, p->hover); re_stroke_rr(ctx, cr, 8.0, 1.5, p->textBase); }
        else if (st->hoverTag == RE_HIT_PREC_FRAME_BASE + i) re_fill_rr(ctx, cr, 8.0, p->hover);
        CGRect ir = CGRectMake(cr.origin.x + 3, cr.origin.y + 3, fmax(0, w - 6), fmax(0, h - 26));
        CGImageRef img = re_nearest_frame(frames, t);
        if (ctx && !CGRectIsEmpty(ir)) {
            CGContextSaveGState(ctx);
            hg_clip(ctx, ir, RE_LANE_R);
            re_fill_rr(ctx, ir, 0.0, (ReRgba){0x000000, 1});
            if (img) re_draw_img_aspect_fit(ctx, img, ir);
            CGContextRestoreGState(ctx);
        }
        NSString *lbl = [NSString stringWithFormat:@"Frame %d", (fi < 0 ? 0 : fi) + 1];
        re_text(ctx, lbl, CGRectMake(cr.origin.x, cr.origin.y + h - 21, w, 19), mf, i == 3 ? p->textBase : p->textMuted, NSTextAlignmentCenter, YES);
        re_hit_add(hits, cr, RE_HIT_PREC_FRAME_BASE + i, YES, 1);
    }
}

static inline void re_draw_hover_peek(CGContextRef ctx, const RePal *p, const ReLayout *ly, const ReState *st,
                                      NSArray<HexReFilmFrame *> *frames) {
    if (!st->hoveringTimeline || st->durationSec <= 0.0) return;
    double span = re_visible_span(st);
    if (st->hoverSec < st->panSec || st->hoverSec > st->panSec + span) return;
    CGFloat w = fmin(ly->timeline.size.width, 164.0), pad = 5.0, lblH = 20.0;
    CGFloat iw = w - 2.0 * pad;
    CGImageRef img = re_nearest_frame(frames, st->hoverSec);
    CGFloat aspect = (st->width > 0 && st->height > 0) ? (CGFloat)st->width / (CGFloat)st->height : 308.0 / 162.0;
    aspect = fmax(0.65, fmin(2.2, aspect));
    CGFloat ih = img ? (iw / aspect) : 0.0;
    if (ih > ly->preview.size.height - 40.0 && ih > 0.0) { // a tall frame shrinks to stay on the stage
        ih = fmax(40.0, ly->preview.size.height - 40.0);
        iw = ih * aspect; w = fmax(iw, 48.0) + 2.0 * pad;
    }
    CGFloat h = ih + lblH + 2.0 * pad;
    CGFloat cx = re_time_to_x(ly, st, st->hoverSec);
    CGFloat x = fmax(ly->timeline.origin.x, fmin(CGRectGetMaxX(ly->timeline) - w, cx - w * 0.5));
    CGFloat y = fmax(ly->preview.origin.y, CGRectGetMaxY(ly->preview) - h);
    CGRect br = CGRectMake(x, y, w, h);
    hg_draw_plate(ctx, br, 10.0); // it follows the pointer
    if (img) {
        CGRect ir = CGRectMake(x + (w - iw) * 0.5, y + pad, iw, ih);
        CGContextSaveGState(ctx);
        hg_clip(ctx, ir, 10.0 - pad);
        re_draw_img_aspect_fill(ctx, img, ir);
        CGContextRestoreGState(ctx);
    }
    hg_text(ctx, [NSString stringWithFormat:@"%.2fs", st->hoverSec], HG_F_BADGE, x, y + ih + pad + lblH * 0.5 + 1.0, w, 0, hg_white(HG_INK));
    (void)p;
}

// Live it is a pane of glass, placed from `pops`; only a picture of the editor paints one. `i` is 1 for a menu
// opened from a popover.
static inline void re_draw_pop_shell(CGContextRef ctx, const RePal *p, ReState *st, int i, CGRect r, ReHitList *hits) {
    st->pops[i] = r;
    if (ctx && st->snapshotMode) hg_draw_sheet(ctx, r, i ? HG_POP_R : re_pop_radius(st), p->dark);
    re_hit_add(hits, r, RE_HIT_POP_SHELL, YES, 0);
}

static inline void re_draw_divider(CGContextRef ctx, const RePal *p, CGFloat x, CGFloat y, CGFloat w) {
    re_fill_rr(ctx, CGRectMake(x, y, w, 0.5), 0, p->borderWeak);
}
static inline void re_pop_row(CGContextRef ctx, const RePal *p, const ReState *st, CGRect r, int tag, BOOL on) {
    if (ctx) hg_draw_control(ctx, r, HG_ROW_R, HG_QUIET, (HgTouch){ st->hoverTag == tag, st->pressedTag == tag, on }, p->dark);
}

// Hangs a popover off the button that opened it, never nearer the panel's edge than RE_PAD.
static inline CGRect re_pop_rect(const ReLayout *ly, CGRect anchor, BOOL above, BOOL alignRight, CGFloat w, CGFloat h) {
    CGRect in = CGRectInset(ly->panel, RE_PAD, RE_PAD);
    if (CGRectIsEmpty(anchor)) anchor = above ? ly->footer : ly->header;
    w = fmin(w, in.size.width);
    CGFloat x = alignRight ? CGRectGetMaxX(anchor) - w : anchor.origin.x;
    CGFloat y = above ? anchor.origin.y - RE_POP_GAP - h : CGRectGetMaxY(anchor) + RE_POP_GAP;
    x = fmax(in.origin.x, fmin(CGRectGetMaxX(in) - w, x));
    y = fmax(in.origin.y, fmin(CGRectGetMaxY(in) - h, y));
    return CGRectMake(round(x), round(y), w, h);
}

static inline void re_draw_audio_popover(CGContextRef ctx, const RePal *p, const ReLayout *ly, ReState *st, ReHitList *hits) {
    int cnt = (st->hasMic ? 1 : 0) + (st->hasSys ? 1 : 0);
    CGFloat h = cnt == 0 ? 32.0 : (72.0 * (CGFloat)cnt + (CGFloat)(cnt - 1));
    CGRect r = re_pop_rect(ly, st->audioBtnRect, NO, NO, RE_AUDIO_W, h);
    re_draw_pop_shell(ctx, p, st, 0, r, hits);
    CGFloat px = 16.0, inner = RE_AUDIO_W - 2.0 * px, y = r.origin.y;
    NSFont *tf = re_font(13.0, NSFontWeightRegular, NO);
    NSFont *vf = re_font(12.0, NSFontWeightRegular, YES);
    if (cnt == 0) {
        re_text(ctx, @"None recorded", CGRectMake(r.origin.x + px, y, inner, 32.0), tf, p->textMuted, NSTextAlignmentLeft, YES);
        return;
    }
    struct { BOOL has, on; int pct, ic, rowTag, slTag; NSString *name; CGRect *outSl; } rows[2] = {
        { st->hasMic, st->micOn, st->micPct, RE_IC_MIC, RE_HIT_AUDIO_MIC_ROW, RE_HIT_AUDIO_MIC_SLIDER, @"Microphone", &st->audioMicSliderRect },
        { st->hasSys, st->sysOn, st->sysPct, RE_IC_VOLUME, RE_HIT_AUDIO_SYS_ROW, RE_HIT_AUDIO_SYS_SLIDER, @"System audio", &st->audioSysSliderRect },
    };
    int drawn = 0;
    for (int i = 0; i < 2; i++) {
        if (!rows[i].has) continue;
        if (drawn > 0) { re_draw_divider(ctx, p, r.origin.x + px, y, inner); y += 1.0; }
        CGFloat ry = y + 6.0;
        CGRect hr = CGRectMake(r.origin.x + px, ry, inner, 32.0);
        re_icon(ctx, rows[i].ic, CGRectMake(hr.origin.x, ry, 16.0, 32.0), 15.5, p->textMuted);
        re_text(ctx, rows[i].name, CGRectMake(hr.origin.x + 22.0, ry, inner - 62.0, 32.0), tf, p->textBase, NSTextAlignmentLeft, YES);
        re_draw_switch(ctx, p, CGRectGetMaxX(hr) - RE_SWITCH_W, CGRectGetMidY(hr), rows[i].on, YES);
        re_hit_add(hits, hr, rows[i].rowTag, YES, 1);

        CGFloat sy = ry + 36.0;
        CGFloat slW = inner - 42.0;
        CGRect slR = CGRectMake(r.origin.x + px, sy + 2.0, slW, 20.0);
        *(rows[i].outSl) = slR;
        re_draw_slider(ctx, p, slR, (double)rows[i].pct / 100.0, rows[i].on);
        re_hit_add(hits, CGRectInset(slR, -2, -4), rows[i].slTag, rows[i].on, 1);
        NSString *val = rows[i].on ? [NSString stringWithFormat:@"%d%%", rows[i].pct] : @"Off";
        re_text(ctx, val, CGRectMake(CGRectGetMaxX(slR), sy, 42.0, 24.0), vf, p->textMuted, NSTextAlignmentRight, YES);
        y += 72.0; drawn++;
    }
}

static inline void re_draw_layers_popover(CGContextRef ctx, const RePal *p, const ReLayout *ly, ReState *st, ReHitList *hits) {
    BOOL baked = !st->layers.hasSidecar;
    CGFloat px = 16.0, inner = RE_AUDIO_W - 2.0 * px, rowH = 36.0;
    CGFloat h = 2.0 * HG_POP_PAD + 4.0 * rowH + (baked ? 48.0 : 0.0);
    CGRect r = re_pop_rect(ly, st->layersBtnRect, NO, NO, RE_AUDIO_W, h);
    re_draw_pop_shell(ctx, p, st, 0, r, hits);
    struct { NSString *name; BOOL cap, vis; } items[4] = {
        { @"Camera", st->layers.capCam, st->layers.visCam },
        { @"Drawing", st->layers.capDraw, st->layers.visDraw },
        { @"Clicks", st->layers.capClicks, st->layers.visClicks },
        { @"Shortcuts", st->layers.capKeys, st->layers.visKeys },
    };
    NSFont *tf = re_font(13.0, NSFontWeightRegular, NO);
    NSFont *df = re_font(12.0, NSFontWeightRegular, NO);
    CGFloat y = r.origin.y + HG_POP_PAD;
    for (int i = 0; i < 4; i++) {
        CGRect rr = CGRectMake(r.origin.x + px, y, inner, rowH);
        BOOL avail = st->layers.hasSidecar && items[i].cap;
        if (avail) re_pop_row(ctx, p, st, CGRectInset(rr, HG_POP_PAD - px, 0.0), RE_HIT_LAYER_BASE + i, NO);
        re_text(ctx, items[i].name, CGRectMake(rr.origin.x, y, inner - 110.0, rowH), tf, avail ? p->textBase : p->textMuted, NSTextAlignmentLeft, YES);
        if (!avail && !baked) {
            re_text(ctx, @"Not captured", CGRectMake(rr.origin.x, y, inner - 42.0, rowH), df, p->textMuted, NSTextAlignmentRight, YES);
        }
        re_draw_switch(ctx, p, CGRectGetMaxX(rr) - RE_SWITCH_W, CGRectGetMidY(rr), items[i].vis, avail);
        re_hit_add(hits, CGRectInset(rr, HG_POP_PAD - px, 0.0), RE_HIT_LAYER_BASE + i, avail, avail ? 1 : 0);
        y += rowH;
    }
    if (baked) {
        re_draw_divider(ctx, p, r.origin.x + px, y, inner);
        re_text(ctx, @"Separate layers are unavailable for this recording",
                CGRectMake(r.origin.x + px, y + 10.0, inner, 36.0), df, p->textMuted, NSTextAlignmentLeft, NO);
    }
}

static inline CGFloat re_draw_keycap(CGContextRef ctx, const RePal *p, CGFloat rightX, CGFloat cy, NSString *legend) {
    CGFloat h = 20.0, w = fmax(h, hg_text_w(legend, HG_F_SMALL) + 12.0);
    if (!ctx) return w;
    CGRect r = CGRectMake(rightX - w, cy - h * 0.5, w, h);
    hg_fill(ctx, r, 5.5, hg_ink(p->dark, 0.12));
    hg_text(ctx, legend, HG_F_SMALL, r.origin.x, cy, w, 0, hg_ink(p->dark, 0.80));
    return w;
}
static inline void re_draw_shortcuts_popover(CGContextRef ctx, const RePal *p, const ReLayout *ly, ReState *st, ReHitList *hits) {
    CGRect r = re_pop_rect(ly, st->shortcutsBtnRect, NO, YES, RE_SHORTCUTS_W, RE_SHORTCUTS_H);
    re_draw_pop_shell(ctx, p, st, 0, r, hits);
    if (!ctx) return;
    CGFloat px = 16.0, x = r.origin.x + px, inner = r.size.width - 2.0 * px, y = r.origin.y + 13.0;
    NSColor *ink = re_col(p->textBase), *muted = re_col(p->textMuted);
    hg_text(ctx, @"Keyboard shortcuts", HG_F_STRONG, x, y + 11.0, inner - 30.0, -1, ink);
    re_draw_keycap(ctx, p, x + inner, y + 11.0, @"?");
    y += 22.0;

    // 13 + 22 + 2 * 26 + 9 * 27 + 7 + 13 = RE_SHORTCUTS_H
    struct { NSString *label; NSString *k1; NSString *k2; } pb[4] = {
        { @"Play or pause", @"Space", nil },
        { @"Loop selection", @"L", nil },
        { @"Step one frame", @"←", @"→" },
        { @"Jump one second", @"⇧", @"← / →" },
    };
    struct { NSString *label; NSString *k1; NSString *k2; } ed[5] = {
        { @"Set start or end", @"I", @"O" },
        { @"Precision frames", @"P", nil },
        { @"Undo", @"⌘Z", nil },
        { @"Redo", @"⇧⌘Z", nil },
        { @"Reset edits", @"R", nil },
    };
    for (int g = 0; g < 2; g++) {
        y += 8.0;
        hg_text(ctx, g == 0 ? @"Playback" : @"Edit", HG_F_HEAD, x, y + 9.0, inner, -1, muted);
        y += 18.0;
        int n = g == 0 ? 4 : 5;
        for (int i = 0; i < n; i++) {
            NSString *k1 = g == 0 ? pb[i].k1 : ed[i].k1, *k2 = g == 0 ? pb[i].k2 : ed[i].k2;
            CGFloat rh = 27.0, mid = y + rh * 0.5;
            hg_text(ctx, g == 0 ? pb[i].label : ed[i].label, HG_F_LEAD, x, mid, inner - 90.0, -1, ink);
            CGFloat kx = x + inner;
            if (k2) kx -= re_draw_keycap(ctx, p, kx, mid, k2) + 4.0;
            re_draw_keycap(ctx, p, kx, mid, k1);
            y += rh;
            if (i + 1 < n) { re_draw_divider(ctx, p, x, y, inner); y += 1.0; }
        }
    }
}

static inline CGFloat re_pop_button(CGContextRef ctx, const RePal *p, const ReState *st, CGFloat right, CGFloat y, NSString *label,
                                    int kind, int tag, BOOL en, ReHitList *hits) {
    CGFloat w = ceil(hg_text_w(label, HG_F_BODY)) + 28.0;
    CGRect r = CGRectMake(right - w, y, w, 30.0);
    re_hit_add(hits, r, tag, en, 1);
    if (ctx) {
        HgTouch t = { en && st->hoverTag == tag, en && st->pressedTag == tag, 0.0 };
        int look = en ? kind : HG_SOFT;
        hg_draw_control(ctx, r, 15.0, look, t, p->dark);
        hg_text(ctx, label, HG_F_BODY, r.origin.x, CGRectGetMidY(r), w, 0,
                en ? hg_control_ink(look, t, NO, p->dark) : hg_ink(p->dark, HG_INK_3));
    }
    return w;
}

static inline void re_draw_trash_popover(CGContextRef ctx, const RePal *p, const ReLayout *ly, ReState *st, ReHitList *hits) {
    CGRect r = re_pop_rect(ly, st->trashBtnRect, YES, NO, RE_TRASH_W, RE_TRASH_H);
    re_draw_pop_shell(ctx, p, st, 0, r, hits);
    if (ctx) {
        CGFloat x = r.origin.x + 16.0, w = r.size.width - 32.0;
        hg_text(ctx, @"Move recording to Trash?", HG_F_STRONG, x, r.origin.y + 24.0, w, -1, re_col(p->textBase));
        hg_text(ctx, @"You can restore it from the Trash.", HG_F_SMALL, x, r.origin.y + 44.0, w, -1, re_col(p->textMuted));
    }
    CGFloat right = CGRectGetMaxX(r) - 12.0, by = CGRectGetMaxY(r) - 12.0 - 30.0;
    right -= re_pop_button(ctx, p, st, right, by, @"Move to Trash", HG_STOP, RE_HIT_TRASH_CONFIRM, !re_is_busy(st), hits) + 8.0;
    (void)re_pop_button(ctx, p, st, right, by, @"Cancel", HG_SOFT, RE_HIT_TRASH_CANCEL, YES, hits);
}

static inline void re_draw_send_popover(CGContextRef ctx, const RePal *p, const ReLayout *ly, ReState *st,
                                        NSArray<NSDictionary<NSString *, NSString *> *> *rows,
                                        NSString *query, ReHitList *hits) {
    CGRect r = re_pop_rect(ly, st->sendBtnRect, YES, YES, RE_SEND_W, RE_SEND_H);
    CGFloat x = r.origin.x, y = r.origin.y;
    re_draw_pop_shell(ctx, p, st, 0, r, hits);

    CGRect sr = CGRectMake(x + RE_SEND_INSET, y + RE_SEND_INSET, RE_SEND_W - 2.0 * RE_SEND_INSET, 32.0);
    st->sendSearchRect = sr;
    re_draw_divider(ctx, p, sr.origin.x + 8.0, CGRectGetMaxY(sr) + 2.5, sr.size.width - 16.0);
    re_icon(ctx, RE_IC_SEARCH, CGRectMake(sr.origin.x + 8.0, sr.origin.y, 16.0, 32.0), 14.5, p->textMuted);
    if (ctx && st->snapshotMode) {
        re_fill_rr(ctx, CGRectMake(sr.origin.x + 30.0, sr.origin.y + 8.0, 1.2, 16.0), 0.5, p->textBase);
        re_text(ctx, query.length ? query : @"Search sessions",
                CGRectMake(sr.origin.x + 32.0, sr.origin.y, sr.size.width - 40.0, 32.0),
                re_font(13.0, NSFontWeightRegular, NO), query.length ? p->textBase : p->textMuted, NSTextAlignmentLeft, YES);
    }
    re_hit_add(hits, sr, RE_HIT_SEND_SEARCH, YES, 2);

    CGFloat ly0 = CGRectGetMaxY(sr) + RE_SEND_INSET;
    CGFloat listH = (CGFloat)RE_SEND_VISIBLE_ROWS * RE_SEND_ROW_H;
    CGRect lr = CGRectMake(sr.origin.x, ly0, sr.size.width, listH);
    st->sendListRect = lr;
    NSFont *tf = re_font(13.0, NSFontWeightRegular, NO);
    NSFont *mf = re_font(11.0, NSFontWeightRegular, NO);
    if (rows.count == 0) {
        st->sendScroll = 0.0;
        re_text(ctx, re_send_empty_message(st->sendState, query),
                CGRectMake(sr.origin.x + 8.0, ly0, sr.size.width - 16.0, RE_SEND_ROW_H),
                re_font(12.0, NSFontWeightRegular, NO), p->textMuted, NSTextAlignmentLeft, YES);
        return;
    }
    st->sendScroll = re_send_clamp_scroll(st->sendScroll, rows.count);
    BOOL scrolls = rows.count > RE_SEND_VISIBLE_ROWS;
    CGFloat rightPad = scrolls ? 12.0 : 8.0;
    NSUInteger first = (NSUInteger)floor(st->sendScroll / RE_SEND_ROW_H);
    NSUInteger last = (NSUInteger)ceil((st->sendScroll + listH) / RE_SEND_ROW_H);
    if (last > rows.count) last = rows.count;
    if (ctx) { CGContextSaveGState(ctx); CGContextClipToRect(ctx, lr); }
    for (NSUInteger i = first; i < last; i++) {
        CGRect rr = CGRectMake(sr.origin.x, ly0 + (CGFloat)i * RE_SEND_ROW_H - st->sendScroll, sr.size.width, RE_SEND_ROW_H);
        re_pop_row(ctx, p, st, rr, RE_HIT_SEND_ROW_BASE + (int)i, (int)i == st->sendSelected);
        re_icon(ctx, RE_IC_SESSION, CGRectMake(rr.origin.x + 8.0, rr.origin.y, 16.0, RE_SEND_ROW_H), 15.0, p->textMuted);
        NSString *name = rows[i][@"name"] ?: @"";
        NSString *folder = rows[i][@"folder"] ?: @"";
        CGFloat fw = folder.length ? fmin(120.0, ceil(re_measure(folder, mf)) + 6.0) : 0.0;
        re_text(ctx, name, CGRectMake(rr.origin.x + 32.0, rr.origin.y, rr.size.width - 34.0 - rightPad - fw, RE_SEND_ROW_H), tf, p->textBase, NSTextAlignmentLeft, YES);
        if (folder.length) {
            re_text(ctx, folder, CGRectMake(CGRectGetMaxX(rr) - rightPad - fw, rr.origin.y, fw, RE_SEND_ROW_H), mf, p->textMuted, NSTextAlignmentRight, YES);
        }
        CGRect vis = CGRectIntersection(rr, lr);
        if (!CGRectIsEmpty(vis) && vis.size.height >= 4.0) {
            re_hit_add(hits, vis, RE_HIT_SEND_ROW_BASE + (int)i, YES, 1);
        }
    }
    if (ctx && scrolls) {
        CGFloat totalH = (CGFloat)rows.count * RE_SEND_ROW_H;
        CGFloat thumbH = fmax(20.0, listH * (listH / totalH));
        CGFloat maxS = re_send_max_scroll(rows.count);
        CGFloat frac = maxS > 0.0 ? (st->sendScroll / maxS) : 0.0;
        CGFloat ty = ly0 + 2.0 + frac * fmax(0.0, listH - 4.0 - thumbH);
        re_fill_rr(ctx, CGRectMake(CGRectGetMaxX(lr) - 4.0, ty, 3.0, thumbH), 1.5, re_alpha(p->textMuted, 0.38));
    }
    if (ctx) CGContextRestoreGState(ctx);
}

static inline void re_populate_resolutions(ReState *st) {
    int w = st->width > 0 ? st->width : 880, h = st->height > 0 ? st->height : 462, maxE = w > h ? w : h;
    st->resLongEdges[0] = 0; st->resW[0] = w; st->resH[0] = h; st->resCount = 1;
    static const int kCaps[3] = { 1080, 720, 480 };
    for (int i = 0; i < 3 && st->resCount < 5; i++) {
        if (kCaps[i] < maxE) {
            double sc = (double)kCaps[i] / (double)maxE;
            st->resLongEdges[st->resCount] = kCaps[i];
            st->resW[st->resCount] = (int)fmax(1.0, round((double)w * sc / 2.0)) * 2;
            st->resH[st->resCount] = (int)fmax(1.0, round((double)h * sc / 2.0)) * 2;
            st->resCount++;
        }
    }
    if (st->expResIdx >= st->resCount) st->expResIdx = 0;
}

static inline NSString *re_res_label(const ReState *st, int idx) {
    if (idx < 0 || idx >= st->resCount) return [NSString stringWithFormat:@"Original (%d × %d)", st->width, st->height];
    NSString *sz = [NSString stringWithFormat:@"%d × %d", st->resW[idx], st->resH[idx]];
    return idx == 0 ? [NSString stringWithFormat:@"Original (%@)", sz] : sz;
}

static inline void re_draw_export_sheet(CGContextRef ctx, const RePal *p, const ReLayout *ly, ReState *st,
                                        NSString *stem, ReHitList *hits) {
    re_hit_add(hits, ly->panel, RE_HIT_SCRIM, YES, 0);
    int acnt = (st->hasMic ? 1 : 0) + (st->hasSys ? 1 : 0);
    CGFloat audioCardH = 8.0 + 28.0 + (acnt == 0 ? 8.0 : (CGFloat)acnt * 37.0);
    CGFloat setCardH = 44.0 + 1.0 + 48.0;
    CGFloat sumH = 24.0 + 3.0 * 21.0 + 4.0 + (st->exporting ? 18.0 : 0.0);
    CGFloat sh = 24.0 + 26.0 + 12.0 + setCardH + 12.0 + audioCardH + sumH + 30.0;
    CGFloat sw = fmin(RE_SHEET_W, ly->panel.size.width - 24.0);
    CGRect sr = CGRectMake(floor(ly->panel.origin.x + (ly->panel.size.width - sw) * 0.5),
                           floor(ly->panel.origin.y + (ly->panel.size.height - sh) * 0.5), sw, sh);
    re_draw_pop_shell(ctx, p, st, 0, sr, hits);

    CGFloat ix = sr.origin.x + RE_SHEET_INSET, iw = sw - 2.0 * RE_SHEET_INSET, y = sr.origin.y + RE_SHEET_INSET;
    re_text(ctx, @"Export recording", CGRectMake(ix, y, iw, 26.0), re_font(17.0, NSFontWeightSemibold, NO), p->textBase, NSTextAlignmentLeft, YES);
    y += 26.0 + 12.0;

    // Settings card
    CGRect sc = CGRectMake(ix, y, iw, setCardH);
    re_fill_rr(ctx, sc, HG_ROW_R, p->cardBg);
    NSFont *sf = re_font(13.0, NSFontWeightRegular, NO);
    NSFont *smf = re_font(13.0, NSFontWeightMedium, NO);
    re_text(ctx, @"Resolution", CGRectMake(ix + 12, y, iw * 0.45, 44.0), sf, p->textBase, NSTextAlignmentLeft, YES);
    NSString *rlbl = re_res_label(st, st->expResIdx);
    CGFloat rw = ceil(re_measure(rlbl, smf)) + 36.0;
    CGRect resR = CGRectMake(CGRectGetMaxX(sc) - 6.0 - rw, y + 6.0, rw, 32.0);
    re_draw_btn_bg(ctx, p, resR, RE_HIT_EXP_RES, st->resMenuOpen, st);
    re_text(ctx, rlbl, CGRectMake(resR.origin.x + 8.0, resR.origin.y, rw - 30.0, 32.0), smf, p->textBase, NSTextAlignmentRight, YES);
    re_icon(ctx, RE_IC_CHEVRON_DOWN, CGRectMake(CGRectGetMaxX(resR) - 18.0, resR.origin.y, 12.0, 32.0), 11.0, p->textMuted);
    re_hit_add(hits, resR, RE_HIT_EXP_RES, !st->exporting, 1);
    st->resBtnRect = resR;

    re_draw_divider(ctx, p, ix, y + 44.0, iw);
    CGFloat qy = y + 45.0;
    re_text(ctx, @"Quality", CGRectMake(ix + 12, qy, 70.0, 48.0), sf, p->textBase, NSTextAlignmentLeft, YES);
    CGFloat segW = fmin(280.0, iw - 24.0 - 60.0);
    CGRect segR = CGRectMake(CGRectGetMaxX(sc) - 12.0 - segW, qy + 8.0, segW, 32.0);
    re_fill_rr(ctx, segR, 16.0, p->cardBg);
    static NSString *const kQNames[5] = { @"Low", @"Medium", @"Good", @"High", @"Maximum" };
    NSFont *qf = re_font(12.0, NSFontWeightRegular, NO), *qaf = re_font(12.0, NSFontWeightMedium, NO);
    CGFloat tw[5], sumTw = 0;
    for (int i = 0; i < 5; i++) { tw[i] = ceil(re_measure(kQNames[i], qaf)) + 10.0; sumTw += tw[i]; }
    CGFloat innerSeg = segW - 4.0 - 8.0, extra = fmax(0.0, innerSeg - sumTw) / 5.0, qx = segR.origin.x + 2.0;
    for (int i = 0; i < 5; i++) {
        CGFloat bw = (sumTw > innerSeg) ? (innerSeg * tw[i] / sumTw) : (tw[i] + extra);
        CGRect br = CGRectMake(qx, segR.origin.y + 2.0, bw, 28.0);
        BOOL act = (i == st->expQualityIdx);
        re_button(ctx, p, br, HG_QUIET, RE_HIT_EXP_QUAL_BASE + i, act, st);
        re_text(ctx, kQNames[i], br, act ? qaf : qf, act ? p->textBase : p->textMuted, NSTextAlignmentCenter, YES);
        re_hit_add(hits, br, RE_HIT_EXP_QUAL_BASE + i, !st->exporting, 1);
        qx += bw + 2.0;
    }
    y += setCardH + 12.0;

    // Audio card
    CGRect ac = CGRectMake(ix, y, iw, audioCardH);
    re_fill_rr(ctx, ac, HG_ROW_R, p->cardBg);
    re_text(ctx, @"Audio", CGRectMake(ix + 12, y + 8.0, iw - 24, 28.0), sf, p->textBase, NSTextAlignmentLeft, YES);
    if (acnt == 0) re_text(ctx, @"None recorded", CGRectMake(ix + 12, y + 8.0, iw - 24, 28.0), sf, p->textMuted, NSTextAlignmentRight, YES);
    CGFloat ay = y + 36.0;
    struct { BOOL has, on; int pct, tag; NSString *name; } er[2] = {
        { st->hasMic, st->expMicOn, st->micPct, RE_HIT_EXP_MIC, @"Microphone" },
        { st->hasSys, st->expSysOn, st->sysPct, RE_HIT_EXP_SYS, @"System audio" },
    };
    for (int i = 0; i < 2; i++) {
        if (!er[i].has) continue;
        re_draw_divider(ctx, p, ix + 12, ay, iw - 24); ay += 1.0;
        CGRect rr = CGRectMake(ix + 12, ay, iw - 24, 36.0);
        NSString *lbl = [NSString stringWithFormat:@"%@ · %d%%", er[i].name, er[i].pct];
        re_text(ctx, lbl, CGRectMake(rr.origin.x, ay, rr.size.width - 42, 36.0), sf, p->textBase, NSTextAlignmentLeft, YES);
        re_draw_switch(ctx, p, CGRectGetMaxX(rr) - RE_SWITCH_W, CGRectGetMidY(rr), er[i].on, !st->exporting);
        re_hit_add(hits, rr, er[i].tag, !st->exporting, 1);
        ay += 36.0;
    }
    y += audioCardH + 12.0;

    // Summary
    double kept = fmax(0.0, st->trimEndSec - st->trimStartSec);
    int le = (st->expResIdx >= 0 && st->expResIdx < st->resCount) ? st->resLongEdges[st->expResIdx] : 0;
    uint64_t est = re_estimate_export_bytes(st->fileBytes, st->durationSec, kept, st->width, st->height, le, st->expQualityIdx);
    // The summary reads on the same left and right lines as the cards' rows above it.
    CGFloat sx = ix + 12.0, sw2 = iw - 24.0;
    re_text(ctx, @"Estimated file size", CGRectMake(sx, y, sw2 * 0.65, 21.0), sf, p->textMuted, NSTextAlignmentLeft, YES);
    re_text(ctx, re_format_estimate(est), CGRectMake(sx, y, sw2, 21.0), re_font(13.0, NSFontWeightRegular, YES), p->textMuted, NSTextAlignmentRight, YES);
    y += 23.0;
    BOOL em = st->hasMic && st->expMicOn && st->micPct > 0, es = st->hasSys && st->expSysOn && st->sysPct > 0;
    NSString *aud = (em && es) ? @"Mic + system" : (em ? @"Mic only" : (es ? @"System only" : @"No audio"));
    NSString *det = [NSString stringWithFormat:@"MP4 · %.2fs · %.0f fps · %@", kept, st->fps > 0 ? st->fps : 60.0, aud];
    re_text(ctx, det, CGRectMake(sx, y, sw2, 21.0), re_font(12.0, NSFontWeightRegular, NO), p->textMuted, NSTextAlignmentLeft, YES);
    y += 23.0;
    NSString *fn = [NSString stringWithFormat:@"%@.mp4", stem.length ? stem : @"Hex Recording"];
    re_text(ctx, fn, CGRectMake(sx, y, sw2, 21.0), sf, p->textBase, NSTextAlignmentLeft, YES);
    y += 21.0;
    if (st->exporting) {
        y += 6.0;
        re_fill_rr(ctx, CGRectMake(sx, y, sw2, 4.0), 2.0, p->borderWeak);
        re_fill_rr(ctx, CGRectMake(sx, y, sw2 * fmax(0.05, fmin(1.0, st->exportProgress)), 4.0), 2.0, p->textBase);
        y += 12.0;
    }
    y += 12.0;

    // Actions
    NSFont *bf = re_font(13.0, NSFontWeightMedium, NO);
    CGFloat cw = ceil(re_measure(@"Cancel", bf)) + 32.0;
    CGRect canR = CGRectMake(ix, y, cw, 30.0);
    re_button(ctx, p, canR, HG_SOFT, RE_HIT_EXP_CANCEL, NO, st);
    re_text(ctx, @"Cancel", canR, bf, p->textBase, NSTextAlignmentCenter, YES);
    re_hit_add(hits, canR, RE_HIT_EXP_CANCEL, YES, 1);

    NSString *elbl = st->exporting ? [NSString stringWithFormat:@"Exporting %.0f%%", st->exportProgress * 100.0] : @"Export";
    CGFloat ew = ceil(re_measure(elbl, bf)) + 32.0;
    CGRect conR = CGRectMake(ix + iw - ew, y, ew, 30.0);
    st->exportConfirmRect = conR;
    BOOL expBusy = st->exporting || st->sending;
    int look = expBusy ? HG_SOFT : HG_SOLID;
    re_button(ctx, p, conR, look, RE_HIT_EXP_CONFIRM, NO, st);
    re_text(ctx, elbl, conR, bf, expBusy ? p->textMuted : re_button_ink(p, look), NSTextAlignmentCenter, YES);
    re_hit_add(hits, conR, RE_HIT_EXP_CONFIRM, !expBusy, 1);
}

static inline void re_draw_res_menu(CGContextRef ctx, const RePal *p, ReState *st, ReHitList *hits) {
    if (st->openPop != RE_POP_EXPORT || !st->resMenuOpen || st->resCount <= 0) return;
    CGFloat mw = 218.0, rowH = 30.0;
    CGRect mr = CGRectMake(CGRectGetMaxX(st->resBtnRect) - mw, CGRectGetMaxY(st->resBtnRect) + 4.0, mw, 2.0 * HG_POP_PAD + (CGFloat)st->resCount * rowH);
    re_draw_pop_shell(ctx, p, st, 1, mr, hits);
    for (int i = 0; i < st->resCount; i++) {
        CGRect ir = CGRectMake(mr.origin.x + HG_POP_PAD, mr.origin.y + HG_POP_PAD + (CGFloat)i * rowH, mw - 2.0 * HG_POP_PAD, rowH);
        re_pop_row(ctx, p, st, ir, RE_HIT_EXP_RES_ITEM_BASE + i, NO);
        ReRgba ink = st->exporting ? p->textMuted : p->textBase;
        if (i == st->expResIdx) re_icon(ctx, RE_IC_CHECK, CGRectMake(ir.origin.x + 8, ir.origin.y, 14, rowH), 13.0, ink);
        re_text(ctx, re_res_label(st, i), CGRectMake(ir.origin.x + 28, ir.origin.y, ir.size.width - 34, rowH), re_font(13.0, NSFontWeightRegular, NO), ink, NSTextAlignmentLeft, YES);
        re_hit_add(hits, ir, RE_HIT_EXP_RES_ITEM_BASE + i, !st->exporting, 1);
    }
}

// Whichever popover is open, into `pops`, `hits` and `ctx` as each is given.
static inline void re_draw_popover(CGContextRef ctx, const RePal *p, const ReLayout *ly, ReState *st, NSArray<NSDictionary<NSString *, NSString *> *> *rows,
                                   NSString *query, NSString *stem, ReHitList *hits) {
    if (st->openPop == RE_POP_AUDIO) re_draw_audio_popover(ctx, p, ly, st, hits);
    else if (st->openPop == RE_POP_LAYERS) re_draw_layers_popover(ctx, p, ly, st, hits);
    else if (st->openPop == RE_POP_SHORTCUTS) re_draw_shortcuts_popover(ctx, p, ly, st, hits);
    else if (st->openPop == RE_POP_SEND) re_draw_send_popover(ctx, p, ly, st, rows, query, hits);
    else if (st->openPop == RE_POP_EXPORT) re_draw_export_sheet(ctx, p, ly, st, stem, hits);
    else if (st->openPop == RE_POP_TRASH) re_draw_trash_popover(ctx, p, ly, st, hits);
}

// Drawn above the AVPlayerLayer, and passes every click to the editor.
@interface HexReOverlayView : NSView
@property (nonatomic, copy) void (^drawBlock)(CGContextRef ctx);
@end
@implementation HexReOverlayView
- (BOOL)isFlipped { return YES; } - (BOOL)isOpaque { return NO; }
- (NSView *)hitTest:(NSPoint)pt { (void)pt; return nil; }
- (void)drawRect:(NSRect)r { (void)r; CGContextRef c = NSGraphicsContext.currentContext.CGContext; if (c && self.drawBlock) self.drawBlock(c); }
@end

#ifdef HEX_PARITY_SNAPSHOT
static inline void re_snap_apply_scene(ReState *st, NSString *sc, NSArray<NSDictionary<NSString *, NSString *> *> * __autoreleasing *outSend) {
    st->snapshotMode = YES; st->hasFile = YES; st->width = 880; st->height = 462; st->fps = 60.0;
    if ([sc isEqualToString:@"four_three"]) { st->width = 1106; st->height = 812; }
    else if ([sc isEqualToString:@"portrait"]) { st->width = 540; st->height = 960; }
    st->durationSec = 4.5; st->trimStartSec = 0.0; st->trimEndSec = 4.5; st->playheadSec = 0.0;
    st->fileBytes = 1230000; st->hasMic = YES; st->hasSys = YES;
    st->micOn = YES; st->sysOn = YES; st->micPct = 100; st->sysPct = 100;
    st->expMicOn = YES; st->expSysOn = YES; st->expQualityIdx = 3;
    re_populate_resolutions(st);
    if ([sc isEqualToString:@"audio"] || [sc isEqualToString:@"export"]) { st->micPct = 85; st->sysPct = 45; }
    if ([sc isEqualToString:@"trimmed"] || [sc isEqualToString:@"trimmed_hover"] || [sc isEqualToString:@"precision"]) {
        st->trimStartSec = 0.9; st->trimEndSec = 3.6; st->playheadSec = 2.25;
    }
    if ([sc isEqualToString:@"four_three"]) { st->trimEndSec = 4.41; st->playheadSec = 1.45; }
    if ([sc isEqualToString:@"narrow"]) { st->trimEndSec = 4.41; st->playheadSec = 1.45; }
    if ([sc isEqualToString:@"trimmed_hover"]) { st->hoveringTimeline = YES; st->hoverSec = 2.916667; }
    st->canUndo = re_is_modified(st);
    if ([sc isEqualToString:@"precision"]) st->precision = YES;
    if ([sc isEqualToString:@"audio"]) st->openPop = RE_POP_AUDIO;
    else if ([sc isEqualToString:@"layers"]) { st->openPop = RE_POP_LAYERS; st->layers = (ReLayerMask){ YES, NO, YES, YES, YES, NO, YES, YES, YES }; }
    else if ([sc isEqualToString:@"baked_only"]) st->openPop = RE_POP_LAYERS;
    else if ([sc isEqualToString:@"shortcuts"]) st->openPop = RE_POP_SHORTCUTS;
    else if ([sc isEqualToString:@"export"]) st->openPop = RE_POP_EXPORT;
    else if ([sc isEqualToString:@"trash"]) st->openPop = RE_POP_TRASH;
    else if ([sc isEqualToString:@"send_to"]) {
        st->openPop = RE_POP_SEND;
        st->sendState = RE_SEND_READY;
        if (outSend) {
            *outSend = @[ @{@"id":@"f0",@"name":@"Hex editor",@"folder":@"hex"},
                          @{@"id":@"f1",@"name":@"Fix the picker crosshair",@"folder":@"hex"},
                          @{@"id":@"f2",@"name":@"Review audio levels",@"folder":@"hex"},
                          @{@"id":@"f3",@"name":@"Timeline interactions",@"folder":@"design"},
                          @{@"id":@"f4",@"name":@"Release notes",@"folder":@"desktop"} ];
        }
    }
}
#endif

#endif // HEX_REC_EDITOR_POPUPS_H