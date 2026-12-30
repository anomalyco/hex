// Capture History v4: the docked right inspector and the full-stage preview, sharing their detail blocks.
#ifndef HEX_CAPTURE_HISTORY_INSPECTOR_H
#define HEX_CAPTURE_HISTORY_INSPECTOR_H
#import "capture_history_draw.h"

static inline CGFloat ch_ocr_size(ChItem *it, BOOL small) { return small ? (it->mono ? 11 : 12.5) : (it->mono ? 12.5 : 14); }
static inline NSAttributedString *ch_ocr_attr(HexChView *v, ChItem *it, BOOL small) {
    return ch_attr(it->ocr, ch_ocr_size(it, small), it->mono ? CH_MONO : CH_REG, 1.55, ch_ink(v, HG_INK), v->terms, NO);
}
static inline CGFloat ch_ocr_card_h(HexChView *v, ChItem *it, CGFloat w, BOOL small) {
    CGFloat px = small ? 12 : 18, py = small ? 12 : 16;
    return 34 + 2 * py + fmax(20, ch_para_h(ch_ocr_attr(v, it, small), w - 2 * px));
}
// Live, a selectable text view covers `L.liveText` instead of the painted text.
static inline void ch_ocr_block(HexChView *v, CGContextRef c, ChItem *it, CGRect r, BOOL small) {
    CGFloat rad = small ? 12 : 16;
    if (c) {
        if (!small) ch_shadow(c, r, rad, 30, v->dark ? 0.28 : 0.10, ch_bg(v->dark, 1));
        CGContextSaveGState(c); hg_clip(c, r, rad); ch_card_bg(c, r, v->dark); CGContextRestoreGState(c);
        hg_stroke(c, r, rad, 0.5, ch_ink(v, HG_HAIR));
        ch_hair(c, v, r.origin.x, r.origin.y + 34, r.size.width);
        NSString *st = ch_ocr_stats(it);
        CGFloat mid = r.origin.y + 17, sw = ch_tw(st, 10.5, CH_REG);
        ch_icon(c, CH_IC_OCR, 11, r.origin.x + 18, mid, ch_ink(v, HG_INK_2));
        ch_t(c, @"OCR text · no image", 11, CH_SEMI, r.origin.x + 30, mid, r.size.width - 50 - sw, -1, ch_ink(v, HG_INK_2));
        ch_t(c, st, 10.5, CH_REG, CGRectGetMaxX(r) - 12 - sw, mid, sw, 1, ch_ink(v, CH_MUTED));
    }
    CGFloat px = small ? 12 : 18, py = small ? 12 : 16, by = r.origin.y + 34 + py;
    CGRect body = ch_R(r.origin.x + px, by, r.size.width - 2 * px, r.size.height - 34 - 2 * py), outer = v->outer;
    NSAttributedString *a = ch_ocr_attr(v, it, small);
    CGFloat th = ch_para_h(a, body.size.width);
    v->L.liveText = body; v->L.liveClip = small ? CGRectIntersection(body, v->clip) : body;
    CGFloat off = ch_sc_begin(v, c, CH_SC_OCR, body);
    if (c && v->snap) ch_para(c, a, body.origin.x, by - off, body.size.width, th);
    ch_sc_end(v, c, CH_SC_OCR, v->snap ? th : 0);
    v->outer = outer;
}

static inline void ch_box_head(HexChView *v, CGContextRef c, CGFloat x, CGFloat mid, CGFloat w, NSString *ic, NSString *t) {
    ch_icon(c, ic, 10.5, x + 6, mid, ch_ink(v, CH_MUTED));
    ch_t(c, t, 10.5, CH_SEMI, x + 17, mid, w - 17, -1, ch_ink(v, CH_MUTED));
}
static inline CGFloat ch_summary_box(HexChView *v, CGContextRef c, ChItem *it, CGFloat x, CGFloat y, CGFloat w) {
    if (!it->summary.length) return y;
    NSAttributedString *a = ch_attr(it->summary, 12, CH_REG, 1.45, ch_ink(v, HG_INK), v->terms, NO);
    CGFloat h = ch_para_h(a, w - 20) + 36;
    ch_well(c, v, ch_R(x, y, w, h), 10);
    ch_box_head(v, c, x + 10, y + 16, w - 20, @"waveform", it->kind == CH_ANN ? @"Annotate transcript" : it->kind == CH_REC ? @"Recording transcript" : @"Summary");
    ch_para(c, a, x + 10, y + 27, w - 20, 1e6);
    return y + h + 11;
}
static inline CGFloat ch_ocr_box(HexChView *v, CGContextRef c, ChItem *it, CGFloat x, CGFloat y, CGFloat w, CGFloat cap) {
    int mode = ch_ocr_mode(v->cfg);
    if (it->kind != CH_SHOT || mode == CH_OCR_OFF) return y;
    NSString *txt = it->ocrState == CH_OCR_DONE ? ch_trim(it->ocr) : @"";
    BOOL waiting = it->ocrState == CH_OCR_IDLE && mode == CH_OCR_INDEXED && ch_has(v->cfg, CH_CFG_OCR_INDEXING);
    BOOL extract = it->ocrState == CH_OCR_IDLE && !waiting;
    NSString *btn = txt.length ? (ch_ocr_copied(v, it) ? @"Copied" : @"Copy text") : extract ? @"Extract" : nil;
    NSString *empty = it->ocrState == CH_OCR_PENDING ? @"Extracting…" : waiting ? @"Waiting for indexing…"
        : extract ? (it->ocrFailed ? @"Couldn't read text. Try again." : mode == CH_OCR_ON_DEMAND ? @"Reads text on this Mac without storing it." : @"Not indexed yet.")
        : @"No text detected";
    NSAttributedString *a = txt.length ? ch_attr(txt, it->mono ? 11 : 12, it->mono ? CH_MONO : CH_REG, 1.45, ch_ink(v, HG_INK_2), mode == CH_OCR_INDEXED ? v->terms : nil, NO)
                                       : ch_attr(empty, 11.5, CH_REG, 1.4, ch_ink(v, CH_MUTED), nil, NO);
    CGFloat bw = btn ? ch_btn_w(@"x", btn, 10.5, HG_SOFT, CH_TIGHT) : 0, th = ch_para_h(a, w - 20), vh = fmin(th, cap), h = 35 + vh + 10;
    ch_well(c, v, ch_R(x, y, w, h), 10);
    ch_box_head(v, c, x + 10, y + 19, w - 24 - bw, CH_IC_OCR, @"Detected text (OCR)");
    if (btn) ch_btn(v, c, ch_R(x + w - 8 - bw, y + 8, bw, 22), extract ? CH_A_EXTRACT : CH_A_COPY_OCR, -1, HG_SOFT,
                    extract ? CH_IC_OCR : ch_ocr_copied(v, it) ? @"checkmark" : @"doc.on.doc", btn, 10.5, CH_TIGHT | (ch_ocr_copied(v, it) ? CH_OK : 0));
    CGRect body = ch_R(x + 10, y + 35, w - 20, vh), outer = v->outer;
    CGFloat off = ch_sc_begin(v, c, CH_SC_BOX, body);
    ch_para(c, a, body.origin.x, y + 35 - off, w - 20, th);
    ch_sc_end(v, c, CH_SC_BOX, th);
    v->outer = outer;
    return y + h + 11;
}
static inline NSString *ch_dims(ChItem *it, NSString *sep) {
    return it->px.width > 0 ? [NSString stringWithFormat:@"%.0f%@%.0f", it->px.width, sep, it->px.height] : @"";
}
static inline CGFloat ch_meta(HexChView *v, CGContextRef c, ChItem *it, CGFloat x, CGFloat y, CGFloat w, BOOL full) {
    NSMutableArray<NSString *> *m = [NSMutableArray new];
    void (^add)(NSString *, NSString *) = ^(NSString *k, NSString *val) { if (val.length) [m addObjectsFromArray:@[ k, val ]]; };
    static NSString *const kinds[] = { @"Screenshot", @"Screen recording", @"Annotation", @"OCR text (no image)" };
    if (full || it->kind == CH_OCR) add(@"Kind", kinds[it->kind]);
    if (full) add(@"Captured", [NSString stringWithFormat:@"%@, %@", ch_fmt_day(it->atMs, ch_wall(v)), it->clock]);
    if (it->kind == CH_OCR) add(@"Length", [NSString stringWithFormat:@"%@ · %@", ch_plural(it->chars, @"char", @"chars"), ch_plural(it->words, @"word", @"words")]);
    else add(@"Dimensions", ch_dims(it, @" × "));
    if (it->kind == CH_REC && it->durMs) add(@"Length", ch_fmt_dur(round(it->durMs / 1000.0)));
    add(@"Format", ch_format(it));
    if (ch_bytes(it)) add(@"Size", ch_fmt_size(ch_bytes(it), NO));
    add(@"Storage", ch_storage(it));
    if (it->kind == CH_REC && it->audio >= 0) add(@"Audio", it->audio ? @"Included" : @"None");
    if (it->sidecar) add(@"Sidecars", @"Layers / camera");
    if (it->conflict) add(@"Note", @"Saved despite clipboard conflict");
    ch_hair(c, v, x, y, w);
    y += 10;
    CGFloat kw = w < 240 ? 74 : 86;
    for (NSUInteger i = 0; i + 1 < m.count; i += 2) {
        ch_t(c, m[i], 11.5, CH_REG, x, y + 8, kw - 6, -1, ch_ink(v, CH_MUTED));
        y += fmax(16, ch_para(c, ch_attr(m[i + 1], 11.5, CH_REG, 1.4, ch_ink(v, HG_INK_2), nil, NO), x + kw, y, w - kw, 64)) + 5;
    }
    return y;
}
static inline CGFloat ch_name(HexChView *v, CGContextRef c, ChItem *it, CGFloat x, CGFloat y, CGFloat w, CGFloat sz) {
    return ch_para(c, ch_attr(it->name, sz, CH_SEMI, 1.35, ch_ink(v, HG_INK), nil, NO), x, y, w, round(sz * 1.35) * 3);
}

// ---- Transport ----
static inline NSString *ch_timecode(ChPlayer *p) { return [NSString stringWithFormat:@"%@ / %@", ch_fmt_dur(p->pos), ch_fmt_dur(p->dur)]; }
static inline CGFloat ch_tc_w(ChPlayer *p) { NSString *d = ch_fmt_dur(p->dur); return ch_tw([NSString stringWithFormat:@"%@ / %@", d, d], 11.5, CH_MED) + 2; }
static inline void ch_slider(HexChView *v, CGContextRef c, CGRect r, int act, double val, CGFloat knob) {
    ch_hit(v, c, r, act, 0);
    if (!c) return;
    hg_draw_slider(c, r, val, knob, v->dark);
    CGFloat kx = hg_slider_x(r, val, knob);
    hg_stroke(c, ch_R(kx - knob / 2, CGRectGetMidY(r) - knob / 2, knob, knob), knob / 2, 0.5, hg_black(0.18));
}
static inline NSString *ch_vol_icon(ChPlayer *p) { return p->muted || p->vol <= 0 ? @"speaker.slash" : @"speaker.wave.2"; }

// ---- Docked inspector ----
static inline void ch_inspector(HexChView *v, CGContextRef c) {
    ChItem *it = ch_sel(v);
    ChLayout *L = &v->L;
    CGRect r = ch_R(L->win.width - CH_INSET - CH_INSP_W, CH_INSET, CH_INSP_W, L->win.height - 2 * CH_INSET);
    if (!L->insp || !it || !ch_plate(v, c, CH_P_INSP, r, HG_POP_R)) return;
    CGFloat x0 = r.origin.x, W = r.size.width, mx = CGRectGetMaxX(r);
    ch_t(c, ch_when(v, it), 12, CH_SEMI, x0 + 12, r.origin.y + 19, W - 84, -1, ch_ink(v, HG_INK));
    ch_ibtn(v, c, ch_R(mx - 62, r.origin.y + 6, 26, 26), CH_A_EXPAND, -1, CH_IC_EXPAND, 0);
    ch_ibtn(v, c, ch_R(mx - 34, r.origin.y + 6, 26, 26), CH_A_INSP, 0, @"sidebar.right", 0);
    ch_hair(c, v, x0, r.origin.y + 38, W);
    CGRect clip = ch_R(x0, r.origin.y + 39, W, r.size.height - 39 - 47);
    CGFloat top = clip.origin.y - ch_sc_begin(v, c, CH_SC_INSP, clip), x = x0 + 12, w = W - 24, y = top + 12;
    ChPlayer *p = v->player;
    if (it->kind == CH_OCR) {
        CGFloat h = fmin(34 + 220, ch_ocr_card_h(v, it, w, YES));
        ch_ocr_block(v, c, it, ch_R(x, y, w, h), YES);
        y += h + 11;
    } else {
        CGRect pr = ch_R(x, y, w, round(w / 1.5));
        ChThumb *t = ch_media_get(v->media, it, NO);
        L->media = pr; L->mediaClip = CGRectIntersection(pr, clip);
        ch_hit(v, c, pr, CH_A_PREVIEW, -1);
        if (c) {
            CGContextSaveGState(c); hg_clip(c, pr, 10);
            ch_media_draw(c, v, it, t, pr, YES, 0, NO);
            if (it->kind == CH_REC && !it->sidecar && !p->playing && p->pos <= 0) hg_draw_puck(c, ch_ctr(pr), 34, @"play.fill", 13, NSFontWeightMedium, (HgTouch){ 0 }, NO);
            if (it->kind == CH_REC && it->sidecar) ch_badge(c, pr, CGPointMake(8, 8), NO, @"square.3.layers.3d", @"", nil);
            CGContextRestoreGState(c);
            hg_stroke(c, pr, 10, 0.5, ch_ink(v, HG_HAIR));
        }
        y = CGRectGetMaxY(pr) + 11;
        if (ch_can_play(it)) {
            CGFloat tw = ch_tc_w(p), end = x + w;
            ch_ibtn(v, c, ch_R(x, y, 26, 26), CH_A_VID, 0, p->playing ? @"pause.fill" : @"play.fill", CH_ON);
            if (it->audio != 0) { ch_ibtn(v, c, ch_R(end - 26, y, 26, 26), CH_A_MUTE, 0, ch_vol_icon(p), 0); end -= 30; }
            ch_t(c, ch_timecode(p), 11.5, CH_MED, end - tw, y + 13, tw, 0, ch_ink(v, HG_INK_2));
            ch_slider(v, c, ch_R(x + 34, y, end - tw - 6 - x - 34, 26), CH_A_SEEK, ch_player_frac(p), 12);
            y += 37;
        } else if (it->kind == CH_REC) {
            ch_btn(v, c, ch_R(x, y, w, 28), CH_A_EDIT, -1, HG_SOFT, @"play", @"Open in Editor (has layers)", 12, 0);
            y += 39;
        }
    }
    y += ch_name(v, c, it, x, y, w, 13) + 11;
    y = ch_summary_box(v, c, it, x, y, w);
    y = ch_ocr_box(v, c, it, x, y, w, 112);
    y = ch_meta(v, c, it, x, y, w, NO);
    ch_sc_end(v, c, CH_SC_INSP, y - top + 12);

    CGFloat fy = CGRectGetMaxY(r) - 38, e = mx - 10 - 30;
    ch_hair(c, v, x0, fy - 8.5, W);
    ch_ibtn(v, c, ch_R(e, fy, 30, 30), CH_A_DELETE, -1, @"trash", CH_DANGER); e -= 34;
    if (it->kind != CH_OCR) { ch_ibtn(v, c, ch_R(e, fy, 30, 30), CH_A_SEND, -1, CH_IC_MARK, 0); e -= 34; }
    BOOL save = ch_can_save(it);
    ch_ibtn(v, c, ch_R(e, fy, 30, 30), save ? CH_A_SAVE : CH_A_REVEAL, -1, save ? @"square.and.arrow.down" : @"folder", 0);
    NSString *el = ch_edit_label(it->kind), *ei = ch_edit_icon(it->kind);
    CGFloat ew = ch_btn_w(ei, el, 12, HG_SOFT, CH_TIGHT) - 2;
    e -= ew + 4;
    ch_btn(v, c, ch_R(e, fy, ew, 30), it->kind == CH_OCR ? CH_A_SEND : CH_A_EDIT, -1, HG_SOFT, ei, el, 12, CH_TIGHT);
    BOOL done = ch_copied(v, it);
    ch_btn(v, c, ch_R(x0 + 10, fy, e - 4 - x0 - 10, 30), CH_A_COPY, -1, HG_SOLID, done ? @"checkmark" : @"doc.on.doc",
           done ? @"Copied" : it->kind == CH_OCR ? @"Copy text" : @"Copy", 12.5, done ? CH_OK : 0);
}

// ---- Full stage ----
typedef struct { int act; __unsafe_unretained NSString *ic, *t; int fl; } ChAct;
static inline CGFloat ch_act_w(ChAct a) { return a.t ? ch_btn_w(a.ic, a.t, 13, HG_QUIET, CH_TIGHT) + 2 : CH_ITEM; }
static inline CGFloat ch_acts_w(ChAct *a, int n) { CGFloat w = 2 * CH_PLATE_IN + 2 * (n - 1); for (int i = 0; i < n; i++) w += ch_act_w(a[i]); return w; }
static inline void ch_acts(HexChView *v, CGContextRef c, int pane, CGFloat x, CGFloat y, ChAct *a, int n) {
    if (!n || !ch_plate(v, c, pane, ch_R(x, y, ch_acts_w(a, n), CH_PLATE), 19)) return;
    x = v->L.plates[pane].origin.x + CH_PLATE_IN;
    for (int i = 0; i < n; i++) {
        CGFloat w = ch_act_w(a[i]);
        ch_btn(v, c, ch_R(x, y + CH_PLATE_IN, w, CH_ITEM), a[i].act, a[i].act == CH_A_STEP ? (i ? 1 : -1) : -1, HG_QUIET, a[i].ic, a[i].t, 13, a[i].fl | CH_TIGHT);
        x += w + 2;
    }
}
static inline void ch_pill(HexChView *v, CGContextRef c, int pane, CGFloat lo, CGFloat hi, CGFloat y, NSString *t, NSString *sub, BOOL meta) {
    CGFloat sz = meta ? 11.5 : 12.5, tw = ch_tw(t, sz, CH_MED), sw = sub.length ? ch_tw(sub, 12.5, CH_REG) + 8 : 0;
    if (tw + sw + 26 > hi - lo) { sw = 0; sub = nil; }
    if (tw + 26 > hi - lo) return;
    CGFloat w = tw + sw + 26, x = ch_center_x(v->L.pane, lo, hi, w);
    if (!ch_plate(v, c, pane, ch_R(x, y, w, CH_PLATE), 19)) return;
    ch_t(c, t, sz, CH_MED, x + 13, y + 19, tw + 1, -1, ch_ink(v, meta ? HG_INK_2 : HG_INK));
    ch_t(c, sub, 12.5, CH_REG, x + 21 + tw, y + 19, sw, -1, ch_ink(v, CH_MUTED));
}
static inline void ch_transport(HexChView *v, CGContextRef c, ChItem *it, CGFloat lo, CGFloat hi, CGFloat y) {
    ChPlayer *p = v->player;
    BOOL au = it->audio != 0;
    CGFloat tw = ch_tc_w(p), fixed = 10 + CH_ITEM + 4 + tw + 8 + 8, volw = au && hi - lo > fixed + 28 + 64 + 120 ? 64 : 0;
    if (au) fixed += CH_ITEM + 4 + volw + 4;
    CGFloat sw = fmin(v->L.narrow ? 110 : 180, hi - lo - fixed), w = fixed + sw, x = ch_center_x(v->L.pane, lo, hi, w);
    if (sw < 30 || !ch_plate(v, c, CH_P_BMID, ch_R(x, y, w, CH_PLATE), 19)) return;
    CGFloat cx = x + CH_PLATE_IN, cy = y + CH_PLATE_IN;
    ch_ibtn(v, c, ch_in(v->L.plates[CH_P_BMID], cx), CH_A_VID, 0, p->playing ? @"pause.fill" : @"play.fill", 0);
    cx += CH_ITEM + 4;
    ch_t(c, ch_timecode(p), 11.5, CH_MED, cx, y + 19, tw, -1, ch_ink(v, HG_INK_2));
    cx += tw + 8;
    ch_slider(v, c, ch_R(cx, cy, sw, CH_ITEM), CH_A_SEEK, ch_player_frac(p), 13);
    cx += sw + 8;
    if (!au) return;
    ch_ibtn(v, c, ch_R(cx, cy, CH_ITEM, CH_ITEM), CH_A_MUTE, 0, ch_vol_icon(p), 0);
    if (volw > 0) ch_slider(v, c, ch_R(cx + CH_ITEM + 4, cy, volw - 4, CH_ITEM), CH_A_VOL, p->muted ? 0 : p->vol, 12);
}
static inline void ch_stage_media(HexChView *v, CGContextRef c, ChItem *it) {
    ChLayout *L = &v->L;
    CGRect st = L->stage;
    if (it->kind == CH_OCR) {
        CGFloat w = fmin(580, st.size.width), h = fmin(st.size.height, ch_ocr_card_h(v, it, w, NO));
        CGRect r = ch_R(round(CGRectGetMidX(st) - w / 2), round(CGRectGetMidY(st) - h / 2), w, h);
        L->media = r;
        if (ch_base(v, c)) ch_ocr_block(v, c, it, r, NO);
        return;
    }
    ChThumb *t = ch_media_get(v->media, it, YES);
    CGSize s = it->px.width > 0 ? it->px : t ? ch_cg_size(t->img) : CGSizeMake(1600, 1000);
    CGRect m = ch_aspect(s, st, NO);
    if (m.size.width > s.width) m = ch_R(CGRectGetMidX(st) - s.width / 2, CGRectGetMidY(st) - s.height / 2, s.width, s.height); // never blown up past 1x
    m = ch_R(round(m.origin.x), round(m.origin.y), round(m.size.width), round(m.size.height));
    L->media = L->mediaClip = m;
    if (!ch_base(v, c)) return;
    if (ch_can_play(it)) ch_hit(v, c, m, CH_A_PREVIEW, -1);
    if (c) {
        ch_shadow(c, m, 8, 30, v->dark ? 0.34 : 0.18, ch_bg(v->dark, 1));
        CGContextSaveGState(c); hg_clip(c, m, 8);
        ch_media_draw(c, v, it, t, m, NO, 0, NO);
        if (it->kind == CH_REC && it->sidecar) {
            ch_img(c, ch_thumb_soft(t), m);
            hg_fill(c, m, 0, hg_rgba(HG_SMOKE, 0.48));
        }
        CGContextRestoreGState(c);
        hg_stroke(c, m, 8, 0.5, ch_ink(v, HG_HAIR));
    }
    if (it->kind == CH_REC && it->sidecar) {
        CGFloat nw = fmin(340, m.size.width - 40);
        NSAttributedString *a = ch_attr(@"This recording has layer or camera edits. Open it in the Recording Editor to preview it.", 12, CH_REG, 1.4, hg_white(0.85), nil, YES);
        CGFloat nh = ch_para_h(a, nw), y = CGRectGetMidY(m) - (nh + 44) / 2, bw = ch_btn_w(@"play", @"Open in Recording Editor", 13, HG_SOLID, 0) + 4;
        ch_para(c, a, CGRectGetMidX(m) - nw / 2, y, nw, nh);
        BOOL d = v->dark; v->dark = YES;
        ch_btn(v, c, ch_R(round(CGRectGetMidX(m) - bw / 2), y + nh + 12, bw, 32), CH_A_EDIT, -1, HG_SOLID, @"play", @"Open in Recording Editor", 13, 0);
        v->dark = d;
    }
}
static inline void ch_stage(HexChView *v, CGContextRef c) {
    ChLayout *L = &v->L;
    ChItem *it = ch_sel(v);
    BOOL nr = L->narrow, play = ch_can_play(it), done = ch_copied(v, it);
    CGFloat lo = L->pane.origin.x + CH_INSET, hi = CGRectGetMaxX(L->pane) - CH_INSET, y = CH_INSET, by = L->win.height - CH_INSET - CH_PLATE;

    // Top
    ChAct back[2] = { { CH_A_BACK, @"arrow.left", nr ? nil : @"Back", 0 }, { CH_A_DETAILS, @"sidebar.left", nil, v->details ? CH_ON : 0 } };
    CGFloat bx = L->rail ? lo : ch_left_edge(v);
    ch_acts(v, c, CH_P_LEFT, bx, y, back, 2);
    CGFloat cw = nr ? CH_PLATE : 96, rx = hi - cw;
    L->copy = ch_R(rx, y, cw, CH_PLATE);
    if (ch_base(v, c)) {
        if (c) ch_shadow(c, L->copy, 19, 14, 0.2, ch_bg(v->dark, 1));
        ch_btn(v, c, L->copy, CH_A_COPY, -1, HG_SOLID, done ? @"checkmark" : @"doc.on.doc", nr ? nil : done ? @"Copied" : @"Copy", 13, done ? CH_OK : 0);
    }
    rx -= CH_PLATE_GAP;
    if (ch_can_save(it)) {
        ChAct s = { CH_A_SAVE, nr ? @"square.and.arrow.down" : nil, nr ? nil : it->kind == CH_OCR ? @"Save .txt…" : @"Save as…", 0 };
        rx -= ch_acts_w(&s, 1);
        ch_acts(v, c, CH_P_SAVE, rx, y, &s, 1);
        rx -= CH_PLATE_GAP;
    }
    ChAct nav[2] = { { CH_A_STEP, @"chevron.left", nil, v->selIdx > 0 ? 0 : CH_OFF }, { CH_A_STEP, @"chevron.right", nil, v->selIdx + 1 < (NSInteger)v->list.count ? 0 : CH_OFF } };
    rx -= ch_acts_w(nav, 2);
    ch_acts(v, c, CH_P_NAV, rx, y, nav, 2);
    NSString *of = [NSString stringWithFormat:@"%ld of %lu", (long)v->selIdx + 1, (unsigned long)v->list.count];
    ch_pill(v, c, CH_P_MID, bx + ch_acts_w(back, 2) + CH_PLATE_GAP, rx - CH_PLATE_GAP, y, ch_when(v, it), of, NO);

    // Bottom
    ch_circle(v, c, CH_P_TRASH, lo, by, CH_A_DELETE, -1, @"trash", CH_DANGER);
    ChAct a[5]; int n = 0;
    if (it->kind == CH_SHOT) {
        if (ch_ocr_mode(v->cfg)) a[n++] = (ChAct){ CH_A_COPY_OCR, ch_ocr_copied(v, it) ? @"checkmark" : CH_IC_OCR, nil, ch_ocr_copied(v, it) ? CH_OK : 0 };
        a[n++] = (ChAct){ CH_A_PIN, it->pinned ? @"pin.fill" : @"pin", nil, it->pinned ? CH_ON : 0 };
    }
    if (!it->priv) a[n++] = (ChAct){ CH_A_REVEAL, @"folder", nil, 0 };
    int first = n;
    if (it->kind != CH_OCR) a[n++] = (ChAct){ CH_A_EDIT, ch_edit_icon(it->kind), nr ? nil : it->kind == CH_REC ? @"Edit recording" : ch_edit_label(it->kind), 0 };
    a[n++] = (ChAct){ CH_A_SEND, CH_IC_MARK, nr ? nil : @"Send", 0 };
    CGFloat need = play ? 300 : 0;
    if (hi - lo - ch_acts_w(a, n) - CH_PLATE - 2 * CH_PLATE_GAP < need) for (int i = first; i < n; i++) a[i].t = nil;
    CGFloat ax = hi - ch_acts_w(a, n), bl = lo + CH_PLATE + CH_PLATE_GAP, bh = ax - CH_PLATE_GAP;
    ch_acts(v, c, CH_P_ACTS, ax, by, a, n);
    CGFloat stageBottom = by - 16;
    if (play) {
        if (bh - bl < 280) { stageBottom = by - 8 - CH_PLATE - 12; ch_transport(v, c, it, lo, hi, by - CH_PLATE - 8); }
        else ch_transport(v, c, it, bl, bh, by);
    } else {
        NSMutableArray *m = [NSMutableArray new];
        if (it->kind == CH_OCR) [m addObjectsFromArray:@[ ch_plural(it->chars, @"char", @"chars"), ch_plural(it->words, @"word", @"words"), @"Plain text · no image" ]];
        else {
            if (it->px.width > 0) [m addObject:ch_dims(it, @"×")];
            if (it->kind == CH_REC && it->durMs) [m addObject:ch_fmt_dur(round(it->durMs / 1000.0))];
            [m addObject:ch_format(it)];
            if (it->bytes) [m addObject:ch_fmt_size(it->bytes, NO)];
            if (it->priv) [m addObject:@"Private"];
        }
        if (!nr) ch_pill(v, c, CH_P_BMID, bl, bh, by, [m componentsJoinedByString:@"  ·  "], nil, YES);
    }
    L->top = y + CH_PLATE + 10; L->botTop = stageBottom + 16;

    // Stage, then details over it
    BOOL dock = v->details && L->pane.size.width > 680;
    CGFloat sx = L->pane.origin.x + (dock ? CH_INSET + CH_DETAILS_W + 18 : 24);
    L->stage = ch_R(sx, L->top + 6, CGRectGetMaxX(L->pane) - 24 - sx, stageBottom - L->top - 6);
    ch_stage_media(v, c, it);
    CGRect sb = ch_R(lo, L->top, CH_DETAILS_W, L->botTop - 10 - L->top);
    if (!v->details || !ch_plate(v, c, CH_P_DETAILS, sb, HG_POP_R)) return;
    ch_t(c, it->kind == CH_ANN ? @"Transcript & details" : @"Details", 12, CH_SEMI, lo + 12, sb.origin.y + 18, 180, -1, ch_ink(v, HG_INK));
    ch_ibtn(v, c, ch_R(CGRectGetMaxX(sb) - 32, sb.origin.y + 6, 24, 24), CH_A_DETAILS, -1, @"xmark", 0);
    ch_hair(c, v, lo, sb.origin.y + 36, CH_DETAILS_W);
    CGRect clip = ch_R(lo, sb.origin.y + 37, CH_DETAILS_W, sb.size.height - 41);
    CGFloat top = clip.origin.y - ch_sc_begin(v, c, CH_SC_INSP, clip), x = lo + 12, w = CH_DETAILS_W - 24;
    CGFloat cy = ch_ocr_box(v, c, it, x, ch_summary_box(v, c, it, x, top + 12, w), w, 180);
    cy += ch_name(v, c, it, x, cy, w, 12) + 11;
    cy = ch_meta(v, c, it, x, cy, w, YES);
    ch_sc_end(v, c, CH_SC_INSP, cy - top + 10);
}
#endif
