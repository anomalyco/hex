// Capture History v4: empty states, toasts, the Settings, Shortcuts, and confirm sheets, the Send popover,
// and the context menu.
#ifndef HEX_CAPTURE_HISTORY_SHEETS_H
#define HEX_CAPTURE_HISTORY_SHEETS_H
#import "capture_history_inspector.h"

enum { CH_EMPTY_NONE = 0, CH_EMPTY_OFF, CH_EMPTY_NEW, CH_EMPTY_FILTER, CH_EMPTY_SEARCH };
// Saved files and recordings stay browsable while private history is off, as they do in the companion.
static inline int ch_empty_kind(HexChView *v) {
    if (v->list.count) return CH_EMPTY_NONE;
    BOOL off = !ch_has(v->cfg, CH_CFG_HISTORY_ENABLED);
    if (off && (!v->total || (!v->terms.count && (v->filter == 1 + CH_SHOT || v->source == CH_SRC_PRIVATE)))) return CH_EMPTY_OFF;
    if (!v->total) return CH_EMPTY_NEW;
    return v->terms.count ? CH_EMPTY_SEARCH : CH_EMPTY_FILTER;
}
static inline void ch_empty(HexChView *v, CGContextRef c, int kind) {
    if (kind == CH_EMPTY_NONE || !ch_base(v, c)) return;
    ChLayout *L = &v->L;
    static NSString *const none[] = { @"No matching captures", @"No screenshots", @"No recordings", @"No annotations", @"No OCR text captures" };
    NSString *ic, *title, *sub, *b1, *i1 = nil, *b2 = nil;
    int a1, k1 = HG_SOFT;
    if (kind == CH_EMPTY_OFF) {
        ic = @"eye.slash"; title = @"Screenshot history is off";
        sub = @"Turn on private screenshot history to keep recent captures here for quick copying, pinning, and markup. Saved files stay untouched.";
        b1 = @"Turn on history"; a1 = CH_A_ENABLE; k1 = HG_SOLID; b2 = @"Open settings";
    } else if (kind == CH_EMPTY_SEARCH) {
        ic = @"magnifyingglass"; title = [NSString stringWithFormat:@"No matches for “%@”", ch_trim(v->query)];
        sub = ch_ocr_mode(v->cfg) == CH_OCR_INDEXED ? @"Searched filenames, screenshot OCR text, and transcripts."
            : @"Searched filenames and transcripts. Turn on OCR indexing to search text inside screenshots.";
        b1 = @"Clear search"; a1 = CH_A_CLEAR;
    } else if (kind == CH_EMPTY_FILTER) {
        ic = ch_filter_icon(v->filter ?: 1); title = [none[v->filter] stringByAppendingString:@" in this view"];
        sub = [NSString stringWithFormat:@"There %@ %@ in your history.", v->total == 1 ? @"is" : @"are", ch_plural(v->total, @"other capture", @"other captures")];
        b1 = @"Show all captures"; a1 = CH_A_SHOW_ALL;
    } else {
        ic = @"camera.viewfinder"; title = @"No captures yet"; sub = @"Screenshots, screen recordings, and Annotate bundles appear here once captured.";
        b1 = @"Take screenshot"; i1 = @"crop"; a1 = CH_A_CAPTURE; k1 = HG_SOLID;
    }
    CGFloat cx = CGRectGetMidX(L->pane), sw = fmin(340, L->pane.size.width - 48);
    NSAttributedString *a = ch_attr(sub, 12.5, CH_REG, 1.45, ch_ink(v, HG_INK_2), nil, YES);
    CGFloat sh = ch_para_h(a, sw), y = round(L->top + (L->win.height - L->top - (60 + 28 + sh + 48)) / 2);
    CGRect box = ch_R(round(cx - 24), y, 48, 48);
    ch_well(c, v, box, 14); ch_stroke(c, box, 14, 0.5, ch_ink(v, HG_HAIR));
    ch_icon(c, ic, 20, cx, y + 24, ch_ink(v, HG_INK_2));
    ch_t(c, title, 15, CH_SEMI, L->pane.origin.x + 24, y + 70, L->pane.size.width - 48, 0, ch_ink(v, HG_INK));
    ch_para(c, a, cx - sw / 2, y + 88, sw, sh);
    y += 88 + sh + 16;
    CGFloat w1 = ch_btn_w(i1, b1, 13, k1, 0) + 4, w2 = b2 ? ch_btn_w(@"gearshape", b2, 13, HG_SOFT, 0) + 4 : 0, x = round(cx - (w1 + (b2 ? w2 + 8 : 0)) / 2);
    ch_btn(v, c, ch_R(x, y, w1, 32), a1, 0, k1, i1, b1, 13, 0);
    if (b2) ch_btn(v, c, ch_R(x + w1 + 8, y, w2, 32), CH_A_SETTINGS, 0, HG_SOFT, @"gearshape", b2, 13, 0);
}

// ---- Toasts ----
static inline void ch_toasts(HexChView *v, CGContextRef c) {
    ChLayout *L = &v->L;
    double now = ch_now(v);
    CGFloat cx = CGRectGetMidX(L->pane);
    if (v->undoEnd > now) {
        double rem = v->undoEnd - now;
        NSString *t = v->undoName.length ? [NSString stringWithFormat:@"Removed “%@”", v->undoName] : @"Removed capture";
        NSString *sec = [NSString stringWithFormat:@"%.0fs", ceil(rem)], *u = @"Undo ⌘Z";
        CGFloat sw = ch_tw(@"00s", 11, CH_REG), uw = ch_btn_w(nil, u, 12, HG_SOLID, CH_TIGHT) + 2, fixed = 14 + 10 + sw + 10 + uw + 6 + 26 + 6;
        CGFloat tw = fmin(fmin(280, ch_tw(t, 12.5, CH_REG)), L->pane.size.width - 24 - fixed), w = fixed + tw;
        CGRect r = ch_R(round(cx - w / 2), v->expanded ? L->botTop - 12 - CH_PLATE : L->win.height - 16 - CH_PLATE, w, CH_PLATE);
        if (ch_plate(v, c, CH_P_UNDO, r, 19)) {
            CGFloat x = r.origin.x + 14, mid = CGRectGetMidY(r);
            ch_t(c, t, 12.5, CH_REG, x, mid, tw, -1, ch_ink(v, HG_INK)); x += tw + 10;
            ch_t(c, sec, 11, CH_REG, x, mid, sw, 0, ch_ink(v, CH_MUTED)); x += sw + 10;
            ch_btn(v, c, ch_R(x, mid - 13, uw, 26), CH_A_UNDO, 0, HG_SOLID, nil, u, 12, CH_TIGHT); x += uw + 6;
            ch_ibtn(v, c, ch_R(x, mid - 13, 26, 26), CH_A_DISMISS, 0, @"xmark", 0);
            if (c) {
                CGRect track = ch_R(r.origin.x + 16, CGRectGetMaxY(r) - 4, w - 32, 2);
                hg_fill(c, track, 1, ch_ink(v, 0.10));
                track.size.width *= hg_unit(rem / fmax(v->undoTotal, 0.001));
                hg_fill(c, track, 1, ch_ink(v, HG_INK_2));
            }
        }
    }
    if (v->toastEnd > now && v->toast.length) {
        NSString *ic = v->toastKind == 1 ? @"checkmark.circle.fill" : v->toastKind == 2 ? @"exclamationmark.circle.fill" : nil;
        CGFloat iw = ic ? 20 : 0, tw = fmin(ch_tw(v->toast, 12, CH_MED), L->pane.size.width - 60 - iw), w = tw + iw + 28;
        CGRect r = ch_R(round(cx - w / 2), fmax(L->top, 58) + (L->topBar ? 6 : 0), w, 32);
        if (ch_plate(v, c, CH_P_TOAST, r, 16)) {
            ch_icon(c, ic, 12.5, r.origin.x + 21, CGRectGetMidY(r), hg_rgba(v->toastKind == 1 ? HG_GREEN : HG_RED, 1));
            ch_t(c, v->toast, 12, CH_MED, r.origin.x + 14 + iw, CGRectGetMidY(r), tw + 1, -1, ch_ink(v, HG_INK));
        }
    }
}

// ---- Settings ----
typedef struct { uint64_t flag; __unsafe_unretained NSString *key, *label, *sub, *group; } ChSetting;
static const ChSetting CH_SETTINGS[8] = {
    { CH_CFG_DEFAULT_RAIL, @"default_rail", @"Show sidebar rail", @"Open with filters, source, and search", @"Window layout" },
    { CH_CFG_DEFAULT_INSPECTOR, @"default_inspector", @"Show inspector", @"Right pane for preview, OCR, and details (I)", nil },
    { CH_CFG_REMEMBER_PANES, @"remember_panes", @"Remember panel state", @"Reopen with your last layout instead of defaults", nil },
    { CH_CFG_SAVE_OCR_CAPTURES, @"save_ocr_captures", @"Save Copy Text (OCR) captures", @"Opt-in · keep text-only OCR grabs (no screenshot)", @"OCR & text" },
    { 0, @"ocr_mode", @"Screenshot OCR", @"Read text locally", nil },
    { CH_CFG_HISTORY_ENABLED, @"history_enabled", @"Keep screenshot history", @"Private archive of recent screenshots", @"History & safety" },
    { 0, @"history_days", @"Retention", @"Private screenshots and OCR text", nil },
    { CH_CFG_CONFIRM_DELETE, @"confirm_delete", @"Confirm before removing", @"Ask before the 9-second undo starts", nil },
};
static const int CH_DAYS[4] = { 1, 3, 7, 30 };
// hg_draw_switch's track turns green when on; this window stays monochrome, so only the off state comes from it.
static inline void ch_switch(HexChView *v, CGContextRef c, CGRect r, BOOL on) {
    if (!c) return;
    if (!on) { hg_draw_switch(c, r, 0, v->dark); return; }
    CGFloat kr = r.size.height / 2 - 2, kx = CGRectGetMaxX(r) - 2 - kr, cy = CGRectGetMidY(r);
    hg_fill(c, r, r.size.height, ch_ink(v, v->dark ? 0.9 : 0.88));
    hg_fill(c, ch_R(kx - kr, cy - kr, kr * 2, kr * 2), kr, v->dark ? hg_rgba(0x141416, 1) : hg_white(1));
}
static inline CGFloat ch_seg_w(NSArray<NSString *> *o) { CGFloat w = 3; for (NSString *s in o) w += ch_tw(s, 11, CH_SEMI) + 17; return w; }
static inline void ch_seg(HexChView *v, CGContextRef c, CGFloat right, CGFloat mid, NSArray<NSString *> *o, int cur, int act) {
    CGFloat w = ch_seg_w(o), x = right - w + 2;
    ch_fill(c, ch_R(right - w, mid - 13, w, 26), 8, hg_black(v->dark ? 0.18 : 0.07));
    for (NSUInteger i = 0; i < o.count; i++) {
        CGRect r = ch_R(x, mid - 11, ch_tw(o[i], 11, CH_SEMI) + 16, 22);
        x += r.size.width + 1;
        ch_hit(v, c, r, act, (NSInteger)i);
        if (!c) continue;
        BOOL on = (int)i == cur;
        HgTouch at = ch_touch(v, act, (NSInteger)i, NO);
        NSColor *ink = hg_control_ink(on ? HG_SOLID : HG_QUIET, at, YES, v->dark);
        if (on) hg_draw_control(c, r, 6, HG_SOLID, at, v->dark);
        ch_t(c, o[i], 11, on ? CH_SEMI : CH_MED, r.origin.x, mid, r.size.width, 0, ink);
    }
}
static inline void ch_sheet_head(HexChView *v, CGContextRef c, CGRect r, NSString *t) {
    ch_t(c, t, 13.5, CH_SEMI, r.origin.x + 16, r.origin.y + 22, r.size.width - 60, -1, ch_ink(v, HG_INK));
    ch_ibtn(v, c, ch_R(CGRectGetMaxX(r) - 36, r.origin.y + 9, 26, 26), CH_A_CLOSE, 0, @"xmark", 0);
    ch_hair(c, v, r.origin.x, r.origin.y + 44, r.size.width);
}
static inline CGRect ch_centered(HexChView *v, CGFloat w, CGFloat h) {
    CGSize s = v->L.win;
    w = fmin(w, s.width - 32); h = fmin(h, s.height - 24);
    return ch_R(round((s.width - w) / 2), round((s.height - h) / 2), w, h);
}
static inline void ch_settings(HexChView *v, CGContextRef c) {
    const CGFloat rowH = 48;
    CGRect r = ch_centered(v, CH_SETTINGS_W, 44 + 12 + 3 * 20 + 2 * 12 + 8 * rowH + 14 + 44);
    if (!ch_plate(v, c, CH_P_SHEET, r, 18)) return;
    ch_sheet_head(v, c, r, @"Capture history settings");
    CGRect clip = ch_R(r.origin.x, r.origin.y + 45, r.size.width, r.size.height - 45 - 44);
    CGFloat top = clip.origin.y - ch_sc_begin(v, c, CH_SC_SHEET, clip), y = top + 11, x = r.origin.x + 14, w = r.size.width - 28;
    NSArray *modes = @[ @"Off", @"On-demand", @"Index" ], *days = @[ @"1d", @"3d", @"7d", @"30d" ];
    for (int i = 0; i < 8; i++) {
        ChSetting s = CH_SETTINGS[i];
        if (s.group) {
            if (i) y += 12;
            ch_t(c, s.group, 10.5, CH_SEMI, x + 4, y + 8, w, -1, ch_ink(v, CH_MUTED));
            int n = 1; while (i + n < 8 && !CH_SETTINGS[i + n].group) n++;
            y += 20;
            ch_fill(c, ch_R(x, y, w, n * rowH), 12, ch_ink(v, v->dark ? 0.07 : 0.06));
            ch_stroke(c, ch_R(x, y, w, n * rowH), 12, 0.5, ch_ink(v, HG_HAIR));
        } else ch_hair(c, v, x + 12, y, w - 24);
        CGFloat mid = y + rowH / 2, right = x + w - 12, cw = 34;
        if (s.flag) {
            ch_hit(v, c, ch_R(x, y, w, rowH), CH_A_TOGGLE, i);
            ch_switch(v, c, ch_R(right - 34, mid - 10, 34, 20), ch_has(v->cfg, s.flag));
        } else if (i == 4) { cw = ch_seg_w(modes); ch_seg(v, c, right, mid, modes, ch_ocr_mode(v->cfg), CH_A_OCRMODE); }
        else {
            int cur = -1;
            for (int k = 0; k < 4; k++) if (v->cfg.days == (uint64_t)CH_DAYS[k]) cur = k;
            cw = ch_seg_w(days); ch_seg(v, c, right, mid, days, cur, CH_A_DAYS);
        }
        CGFloat tw = w - 24 - cw - 10;
        ch_t(c, s.label, 12.5, CH_MED, x + 12, mid - 8, tw, -1, ch_ink(v, HG_INK));
        NSString *sub = i == 5 && v->cfg.cap ? [NSString stringWithFormat:@"Private archive capped at %@", ch_fmt_size(v->cfg.cap, YES)] : s.sub;
        ch_t(c, sub, 11, CH_REG, x + 12, mid + 8, tw, -1, ch_ink(v, CH_MUTED));
        y += rowH;
    }
    ch_sc_end(v, c, CH_SC_SHEET, y - top + 14);
    CGFloat fm = CGRectGetMaxY(r) - 22;
    ch_hair(c, v, r.origin.x, fm - 22, r.size.width);
    NSString *link = @"Companion → Captures → Settings";
    CGRect lr = ch_R(r.origin.x + 10, fm - 12, ch_tw(link, 11, CH_MED) + 30, 24);
    ch_hit(v, c, lr, CH_A_COMP, 0);
    if (c) {
        HgTouch at = ch_touch(v, CH_A_COMP, 0, NO);
        NSColor *ink = ch_ink(v, at.hover ? HG_INK : 0.6);
        hg_draw_control(c, lr, 8, HG_QUIET, at, v->dark);
        ch_t(c, link, 11, CH_MED, lr.origin.x + 6, fm, lr.size.width, -1, ink);
        ch_icon(c, @"arrow.up.right", 9, CGRectGetMaxX(lr) - 12, fm, ink);
    }
    ch_btn(v, c, ch_R(CGRectGetMaxX(r) - 14 - 62, fm - 14, 62, 28), CH_A_CLOSE, 1, HG_SOLID, nil, @"Done", 12.5, 0);
}

static inline void ch_keys(HexChView *v, CGContextRef c) {
    static NSString *const k[][2] = {
        { @"Move selection / Prev & Next", @"← → ↑ ↓" }, { @"Open capture", @"⏎" }, { @"Play / Pause recording", @"Space" },
        { @"Search captures", @"⌘F or /" }, { @"Copy", @"⌘C" }, { @"Remove (9s undo)", @"⌫" }, { @"Undo removal", @"⌘Z" },
        { @"Save as…", @"⇧⌘S" }, { @"Toggle inspector", @"I" }, { @"Toggle sidebar", @"⌃⌘S" }, { @"Refresh", @"⌘R" },
        { @"Settings", @"⌘," }, { @"Back / Close window", @"Esc · ⌘W" }, { @"Show or hide this sheet", @"?" },
    };
    const int n = sizeof k / sizeof k[0];
    CGRect r = ch_centered(v, 340, 44 + 20 + n * 26);
    if (!ch_plate(v, c, CH_P_SHEET, r, 18)) return;
    ch_sheet_head(v, c, r, @"Keyboard shortcuts");
    CGRect clip = ch_R(r.origin.x, r.origin.y + 45, r.size.width, r.size.height - 49);
    CGFloat top = clip.origin.y - ch_sc_begin(v, c, CH_SC_SHEET, clip);
    for (int i = 0; c && i < n; i++) {
        CGFloat mid = top + 22 + i * 26;
        ch_t(c, k[i][0], 12.5, CH_REG, r.origin.x + 16, mid, 200, -1, ch_ink(v, HG_INK));
        ch_t(c, k[i][1], 11.5, CH_MED, CGRectGetMaxX(r) - 116, mid, 100, 1, ch_ink(v, CH_MUTED));
    }
    ch_sc_end(v, c, CH_SC_SHEET, n * 26 + 16);
}
static inline void ch_confirm(HexChView *v, CGContextRef c) {
    ChItem *it = ch_find(v, v->sheetId);
    if (!it) return;
    NSString *msg = [NSString stringWithFormat:@"%@ will be %@. You can still undo for 9 seconds.", it->name,
                     it->kind == CH_OCR ? @"removed from history" : it->priv ? @"removed from the private archive" : @"moved to Trash"];
    NSAttributedString *a = ch_attr(msg, 12, CH_REG, 1.4, ch_ink(v, HG_INK_2), nil, NO);
    CGFloat th = fmin(ch_para_h(a, 300), 102);
    CGRect r = ch_centered(v, 332, 44 + th + 16 + 30 + 16);
    if (!ch_plate(v, c, CH_P_SHEET, r, 18)) return;
    ch_t(c, @"Remove from history?", 13.5, CH_SEMI, r.origin.x + 16, r.origin.y + 26, 300, -1, ch_ink(v, HG_INK));
    ch_para(c, a, r.origin.x + 16, r.origin.y + 44, 300, th);
    CGFloat y = CGRectGetMaxY(r) - 46;
    ch_btn(v, c, ch_R(r.origin.x + 16, y, 146, 30), CH_A_CLOSE, 0, HG_SOFT, nil, @"Cancel", 13, 0);
    ch_btn(v, c, ch_R(r.origin.x + 170, y, 146, 30), CH_A_CONFIRM, 0, HG_STOP, nil, @"Remove", 13, 0);
}

// ---- Send to OpenCode, after shot_editor_popups.h ----
static inline NSArray<ChSession *> *ch_send_rows(HexChView *v) {
    if (v->sendState != CH_SEND_READY) return @[];
    NSString *q = ch_trim(v->sendQuery);
    if (!q.length) return v->sessions ?: @[];
    NSMutableArray *out = [NSMutableArray new];
    for (ChSession *s in v->sessions) if ([s->title localizedCaseInsensitiveContainsString:q] || [s->folder localizedCaseInsensitiveContainsString:q]) [out addObject:s];
    return out;
}
static inline void ch_send(HexChView *v, CGContextRef c) {
    NSArray<ChSession *> *rows = ch_send_rows(v);
    CGFloat w = 320, h = 41 + 38 + 6 + (rows.count ? MIN(rows.count, 5u) * 32.0 : 40), x, y;
    CGRect an = v->anchor, box = CGRectInset(v.bounds, CH_INSET, CH_INSET);
    if (CGRectIsEmpty(an)) { CGRect m = ch_centered(v, w, h); x = m.origin.x; y = m.origin.y; }
    else {
        x = CGRectGetMaxX(an) - w;
        y = CGRectGetMidY(an) > v->L.win.height / 2 || an.origin.y + an.size.height + 8 + h > CGRectGetMaxY(box) ? an.origin.y - 8 - h : CGRectGetMaxY(an) + 8;
    }
    CGRect r = ch_R(round(fmax(box.origin.x, fmin(x, CGRectGetMaxX(box) - w))), round(fmax(box.origin.y, fmin(y, CGRectGetMaxY(box) - h))), w, h);
    if (!ch_plate(v, c, CH_P_SHEET, r, HG_POP_R)) return;
    CGFloat x0 = r.origin.x, mid = r.origin.y + 20;
    ch_icon(c, CH_IC_MARK, 12, x0 + 22, mid, ch_ink(v, HG_INK));
    ch_t(c, @"Send to OpenCode", 13, CH_SEMI, x0 + 38, mid, 220, -1, ch_ink(v, HG_INK));
    ch_ibtn(v, c, ch_R(x0 + w - 34, mid - 12, 24, 24), CH_A_CLOSE, 0, @"xmark", 0);
    CGRect in = ch_R(x0 + 10, r.origin.y + 40, w - 20, 32);
    v->L.sendField = ch_R(in.origin.x + 30, CGRectGetMidY(in) - 8.5, in.size.width - 40, 17);
    ch_hit(v, c, in, CH_A_SEND_INPUT, 0);
    ch_well(c, v, in, HG_ROW_R);
    ch_icon(c, @"magnifyingglass", 12.5, in.origin.x + 16, CGRectGetMidY(in), ch_ink(v, CH_MUTED));
    if (v->snap) ch_t(c, v->sendQuery.length ? v->sendQuery : @"Search OpenCode sessions…", 12.5, CH_REG, v->L.sendField.origin.x + 2, CGRectGetMidY(in), 240, -1, ch_ink(v, v->sendQuery.length ? HG_INK : CH_MUTED));
    CGRect clip = ch_R(x0 + 6, r.origin.y + 79, w - 12, h - 85);
    if (!rows.count) {
        if (!c) return;
        int s = v->sendState;
        NSString *m = v->sendMsg.length ? v->sendMsg : nil, *t = @"Loading sessions…";
        NSColor *col = ch_ink(v, HG_INK_2);
        if (s == CH_SEND_SENT) { t = m ?: @"Sent to OpenCode"; col = ch_ink(v, HG_INK); }
        else if (s == CH_SEND_DISCONNECTED) t = m ?: @"OpenCode isn't running";
        else if (s == CH_SEND_EMPTY) t = @"No open sessions";
        else if (s == CH_SEND_SENDING) t = m ?: @"Sending…";
        else if (s == CH_SEND_FAILED) { t = m ?: @"Couldn't send capture"; col = hg_rgba(v->dark ? 0xFF6961 : 0xB00011, 1); }
        else if (s == CH_SEND_READY) t = @"No matching sessions";
        CGFloat tw = fmin(ch_tw(t, 13, CH_REG), clip.size.width - 40), tx = CGRectGetMidX(clip) - tw / 2;
        if (s == CH_SEND_SENT) { tx += 9; ch_icon(c, @"checkmark", 11.5, tx - 12, CGRectGetMidY(clip), hg_rgba(HG_GREEN, 1)); }
        ch_t(c, t, 13, CH_REG, tx, CGRectGetMidY(clip), tw + 1, -1, col);
        return;
    }
    CGFloat top = clip.origin.y - ch_sc_begin(v, c, CH_SC_SHEET, clip);
    for (NSUInteger i = 0; i < rows.count; i++) {
        CGRect b = ch_R(clip.origin.x, top + i * 32.0, clip.size.width, 32);
        if (!CGRectIntersectsRect(b, clip)) continue;
        ch_hit(v, c, b, CH_A_SEND_ROW, (NSInteger)i);
        if (!c) continue;
        ChSession *s = rows[i];
        hg_draw_control(c, b, HG_ROW_R, HG_QUIET, ch_touch(v, CH_A_SEND_ROW, (NSInteger)i, (NSInteger)i == v->sendSel), v->dark);
        NSString *f = s->folder.lastPathComponent ?: @"";
        CGFloat bm = CGRectGetMidY(b), right = CGRectGetMaxX(b) - 10, fw = fmin(ch_tw(f, 11.5, CH_REG), 104);
        ch_t(c, f, 11.5, CH_REG, right - fw, bm, fw + 0.5, 1, ch_ink(v, CH_MUTED));
        if (fw > 0) right -= fw + 8;
        if (s->busy) { hg_fill(c, ch_R(right - 6, bm - 3, 6, 6), 3, hg_rgba(HG_GREEN, 0.85)); right -= 12; }
        ch_t(c, s->title, 13, CH_MED, b.origin.x + 12, bm, right - b.origin.x - 12, -1, ch_ink(v, HG_INK));
    }
    ch_sc_end(v, c, CH_SC_SHEET, rows.count * 32.0);
}

static inline void ch_sheet(HexChView *v, CGContextRef c) {
    if (!v->sheet) return;
    ch_hit(v, c, v.bounds, CH_A_SCRIM, 0);
    if (c && v->sheet != CH_SHEET_SEND && (v->only == CH_ONLY_ALL || v->only == CH_ONLY_SCRIM))
        hg_fill(c, v.bounds, 0, hg_black(v->dark ? 0.5 : 0.24));
    switch (v->sheet) {
        case CH_SHEET_SETTINGS: ch_settings(v, c); break;
        case CH_SHEET_KEYS: ch_keys(v, c); break;
        case CH_SHEET_CONFIRM: ch_confirm(v, c); break;
        case CH_SHEET_SEND: ch_send(v, c); break;
    }
}

static inline void ch_paint(HexChView *v, CGContextRef c, int only) {
    v->only = only; v->clip = v->outer = CGRectNull;
    if (c && ch_base(v, c)) hg_fill(c, v.bounds, 0, ch_bg(v->dark, 1));
    if (v->expanded) ch_stage(v, c);
    else {
        if (v->list.count) { if (ch_base(v, c)) ch_gallery(v, c); }
        else ch_empty(v, c, ch_empty_kind(v));
        ch_topbar(v, c);
    }
    ch_rail(v, c);
    if (v->snap && c) // stand-ins for the window's traffic lights
        for (int i = 0; i < 3; i++) hg_fill(c, ch_R(19 + 23 * i, v->trafficY - 7, 14, 14), 7, hg_rgba((uint32_t[]){ 0xFF5F57, 0xFEBC2E, 0x28C840 }[i], 1));
    if (!v->expanded) ch_inspector(v, c);
    ch_toasts(v, c);
    ch_sheet(v, c);
}

// ---- Context menu ----
static inline NSMenu *ch_menu(HexChView *v, ChItem *it, SEL sel) {
    NSMenu *m = [[NSMenu alloc] initWithTitle:@""];
    void (^add)(int, NSString *, NSString *, NSString *, NSEventModifierFlags) = ^(int a, NSString *t, NSString *ic, NSString *key, NSEventModifierFlags mod) {
        NSMenuItem *i = [m addItemWithTitle:t action:sel keyEquivalent:key];
        i.target = v; i.tag = a; i.representedObject = it->ident; i.keyEquivalentModifierMask = mod;
        i.image = [NSImage imageWithSystemSymbolName:ic accessibilityDescription:nil];
    };
    NSEventModifierFlags cmd = NSEventModifierFlagCommand;
    add(it->kind == CH_REC ? CH_A_PLAY : CH_A_EXPAND, it->kind == CH_REC ? @"Play" : @"Preview", it->kind == CH_REC ? @"play" : @"eye", @"\r", 0);
    add(CH_A_COPY, it->kind == CH_OCR ? @"Copy Text" : @"Copy", @"doc.on.doc", @"c", cmd);
    if (it->kind == CH_SHOT && ch_ocr_mode(v->cfg)) add(CH_A_COPY_OCR, @"Copy Text (OCR)", CH_IC_OCR, @"", 0);
    if (it->kind != CH_OCR) add(CH_A_EDIT, it->kind == CH_REC ? @"Edit Recording" : it->kind == CH_ANN ? @"Open" : @"Annotate", ch_edit_icon(it->kind), @"", 0);
    if (it->kind == CH_SHOT) add(CH_A_PIN, @"Pin to Screen", it->pinned ? @"pin.fill" : @"pin", @"", 0);
    if (ch_can_save(it)) add(CH_A_SAVE, it->kind == CH_OCR ? @"Save as Text…" : @"Save As…", @"square.and.arrow.down", @"s", cmd | NSEventModifierFlagShift);
    if (!it->priv) add(CH_A_REVEAL, @"Show in Finder", @"folder", @"", 0);
    add(CH_A_SEND, @"Send to OpenCode…", @"paperplane", @"", 0);
    [m addItem:NSMenuItem.separatorItem];
    add(CH_A_DELETE, @"Remove from History", @"trash", @"\b", 0);
    return m;
}
#endif
