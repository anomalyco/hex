// Screenshot Editor v4: popovers (pickers incl. Arrow, Comment, Zoom, Shortcuts, Send) and snapshot scenes.
#ifndef HEX_SHOT_EDITOR_POPUPS_H
#define HEX_SHOT_EDITOR_POPUPS_H

#import "shot_editor_sidebar.h"

static inline int se_picker_choice_count(SePickerKind pk) {
    switch (pk) {
        case SE_PK_COLOR: return 10;
        case SE_PK_WIDTH: return 9;
        case SE_PK_FONT: return 16;
        case SE_PK_SHAPE: case SE_PK_SPOTLIGHT: return 3;
        case SE_PK_MASK: return 4;
        case SE_PK_TEXT: return 7;
        case SE_PK_OPACITY: case SE_PK_BACKGROUND: return 5;
        default: return 0;
    }
}

static inline SeStyle se_apply_picker_choice(SePickerKind pk, SeTool at, SeStyle s, int idx) {
    if (pk == SE_PK_COLOR && idx >= 0 && idx < 10) s.color = (at == SE_TOOL_HIGHLIGHT) ? SE_HIGHLIGHTERS[idx] : SE_PALETTE[idx];
    else if (pk == SE_PK_WIDTH && idx >= 0 && idx < 9) s.size = SE_WIDTHS[idx];
    else if (pk == SE_PK_FONT && idx >= 0 && idx < 16) s.size = SE_FONT_SIZES[idx];
    else if ((pk == SE_PK_SHAPE || pk == SE_PK_SPOTLIGHT) && idx >= 0 && idx < 3) s.shape = (SeShape)idx;
    else if (pk == SE_PK_MASK && idx >= 0 && idx < 4) s.redaction = (SeRedactMode)idx;
    else if (pk == SE_PK_TEXT && idx >= 0 && idx < 7) s.text = (SeTextStyle)idx;
    else if (pk == SE_PK_OPACITY && idx >= 0 && idx < 5) s.opacity = SE_OPACITIES[idx];
    else if (pk == SE_PK_BACKGROUND && idx >= 0 && idx < 5) s.bgOpacity = SE_OPACITIES[idx];
    return s;
}

// ---- Placement & surface helpers ----
static inline CGFloat se_clamp_pop_x(CGRect panel, CGFloat x, CGFloat w) {
    CGFloat minX = panel.origin.x + SE_PAD;
    return round(fmin(fmax(x, minX), fmax(CGRectGetMaxX(panel) - SE_PAD - w, minX)));
}
static inline CGFloat se_clamp_pop_y(CGRect panel, CGFloat y, CGFloat h) {
    CGFloat minY = panel.origin.y + SE_PAD;
    return round(fmin(fmax(y, minY), fmax(CGRectGetMaxY(panel) - SE_PAD - h, minY)));
}
static inline CGFloat se_top_bar_bottom(const SeLayout *L) {
    CGFloat y = L->panel.origin.y + SE_PAD + SE_TOOLS_H;
    static const int kTop[] = { SE_PLATE_CLOSE, SE_PLATE_MARKS_BTN, SE_PLATE_TOOLS, SE_PLATE_OPTIONS, SE_PLATE_SAVE, SE_PLATE_SHORTCUTS };
    for (size_t i = 0; i < sizeof(kTop) / sizeof(kTop[0]); i++) {
        CGRect r = se_plate_view_rect(L, kTop[i]);
        if (!CGRectIsEmpty(r)) y = fmax(y, CGRectGetMaxY(r));
    }
    return y;
}
static inline CGFloat se_bottom_bar_top(const SeLayout *L) {
    CGFloat y = CGRectGetMaxY(L->panel) - SE_PAD - SE_TOOLS_H, midY = CGRectGetMidY(L->panel);
    static const int kBot[] = { SE_PLATE_TRASH, SE_PLATE_CLEAR, SE_PLATE_ZOOM, SE_PLATE_HISTORY, SE_PLATE_PIN, SE_PLATE_NARRATE, SE_PLATE_SEND };
    for (size_t i = 0; i < sizeof(kBot) / sizeof(kBot[0]); i++) {
        CGRect r = se_plate_view_rect(L, kBot[i]);
        if (!CGRectIsEmpty(r) && r.origin.y >= midY) y = fmin(y, r.origin.y);
    }
    if (!CGRectIsEmpty(L->copy)) {
        CGRect cr = CGRectOffset(L->copy, L->panel.origin.x, L->panel.origin.y);
        if (cr.origin.y >= midY) y = fmin(y, cr.origin.y);
    }
    return y;
}
static inline void se_draw_popup_surface(CGContextRef ctx, const SeState *st, CGRect r, SeHitList *hits, BOOL drawBg) {
    se_hit_add(hits, r, SE_HIT_POPUP_SHELL, YES, NO);
    if (ctx && drawBg) hg_draw_sheet(ctx, r, HG_POP_R, st->dark);
}
static inline void se_draw_popup_row(CGContextRef ctx, const SeState *st, CGRect r, CGRect hitR, int tag, BOOL on, BOOL enabled, SeHitList *hits) {
    if (!CGRectIsEmpty(hitR)) se_hit_add(hits, hitR, tag, enabled, YES);
    if (ctx) hg_draw_control(ctx, r, HG_ROW_R, HG_QUIET, (HgTouch){ (enabled && st->hoverTag == tag) ? 1.0 : 0.0, 0.0, on ? 1.0 : 0.0 }, st->dark);
}
static inline NSString *se_mask_warning_text(void) {
    return @"Details may remain visible. Use Black Out for private data.";
}
static inline CGFloat se_mask_warning_h(CGFloat textW) {
    if (textW <= 4.0) return 0.0;
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.lineBreakMode = NSLineBreakByWordWrapping;
    NSDictionary *attrs = @{ NSFontAttributeName: hg_font(HG_F_SMALL), NSParagraphStyleAttributeName: ps };
    CGRect br = [se_mask_warning_text() boundingRectWithSize:CGSizeMake(textW, 200.0)
                                                     options:NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading
                                                  attributes:attrs];
    return ceil(fmax(br.size.height, 14.0));
}

// ---- Individual popover rect helpers (shared by se_popup_rect & se_draw_*) ----
static inline CGRect se_picker_rect(const SeLayout *L, SePickerKind pk, const CGRect pickerRects[SE_PK_COUNT], CGFloat *outFooterH) {
    if (outFooterH) *outFooterH = 0.0;
    if (pk < 0 || pk >= SE_PK_COUNT) return CGRectZero;
    CGRect optR = se_plate_view_rect(L, SE_PLATE_OPTIONS);
    CGFloat y = (!CGRectIsEmpty(optR) ? CGRectGetMaxY(optR) : (L->panel.origin.y + SE_PAD + SE_TOOLS_H)) + SE_POP_GAP;
    CGRect tr = pickerRects ? pickerRects[pk] : CGRectZero;
    CGFloat x = !CGRectIsEmpty(tr) ? (tr.origin.x - SE_PLATE_IN) : (!CGRectIsEmpty(optR) ? optR.origin.x : (L->panel.origin.x + SE_PAD));
    CGFloat maxW = fmax(L->panel.size.width - 2.0 * SE_PAD, 1.0);
    if (pk == SE_PK_COLOR) {
        CGFloat w = fmin(5.0 * 30.0 + 18.0, maxW), h = 2.0 * 30.0 + 18.0 + 18.0;
        return CGRectMake(se_clamp_pop_x(L->panel, x, w), se_clamp_pop_y(L->panel, y, h), w, h);
    }
    if (pk == SE_PK_ARROW) {
        CGFloat w = fmin(SE_ARROW_POP_W, maxW), h = 190.0; // 10 pad + 3*(16+4+30) + 2*10 gap + 10 pad
        return CGRectMake(se_clamp_pop_x(L->panel, x, w), se_clamp_pop_y(L->panel, y, h), w, h);
    }
    CGFloat w = fmin(pk == SE_PK_FONT ? 132.0 : (pk == SE_PK_MASK ? 216.0 : 200.0), maxW);
    CGFloat footerH = (pk == SE_PK_MASK) ? (9.0 + se_mask_warning_h(w - 2.0 * (HG_POP_PAD + 8.0)) + 4.0) : 0.0;
    if (outFooterH) *outFooterH = footerH;
    CGFloat contentH = se_picker_choice_count(pk) * SE_ITEM_H;
    CGFloat avail = fmax(SE_ITEM_H, se_bottom_bar_top(L) - SE_POP_GAP - y - 2.0 * HG_POP_PAD - footerH);
    CGFloat h = fmin(fmin(contentH, SE_ITEM_H * 9.5), avail) + 2.0 * HG_POP_PAD + footerH;
    return CGRectMake(se_clamp_pop_x(L->panel, x, w), se_clamp_pop_y(L->panel, y, h), w, h);
}

static inline CGRect se_comment_bubble_rect(const SeLayout *L, CGPoint anchor, BOOL expanded) {
    CGRect p = L->panel;
    CGFloat w = fmin(SE_LIST_W, fmax(p.size.width - 2.0 * SE_PAD, 1.0));
    CGFloat h = expanded ? (2.0 * SE_ROW_COMPACT + 20.0) : (SE_ROW_COMPACT + 16.0);
    CGFloat above = anchor.y - h - 10.0, below = anchor.y + 10.0;
    CGFloat top = (above >= p.origin.y + L->image.origin.y || below + h > CGRectGetMaxY(p) - SE_PAD) ? above : below;
    return CGRectMake(se_clamp_pop_x(p, anchor.x - w * 0.5, w), se_clamp_pop_y(p, top, h), w, h);
}
static inline CGRect se_comment_input_rect(CGRect pop, BOOL expanded) {
    return CGRectMake(pop.origin.x + 14.0, pop.origin.y + 8.0, fmax(pop.size.width - (expanded ? 28.0 : 58.0), 1.0), SE_ROW_COMPACT);
}
static inline CGRect se_comment_rect_for(const SeLayout *L, const SeState *st, NSArray<SeMark *> *marks,
                                         NSString *commentText, BOOL *outExpanded, BOOL *outHasVal) {
    if (outExpanded) *outExpanded = NO;
    if (outHasVal) *outHasVal = NO;
    if (st->commentMarkIdx < 0 || (NSUInteger)st->commentMarkIdx >= marks.count) return CGRectZero;
    SeMark *m = marks[(NSUInteger)st->commentMarkIdx];
    if (m.points.count == 0) return CGRectZero;
    CGPoint t = m.points[0].pointValue;
    CGPoint anchor = CGPointMake(L->panel.origin.x + L->image.origin.x + (t.x - L->viewport.origin.x) * L->fit,
                                 L->panel.origin.y + L->image.origin.y + (t.y - L->viewport.origin.y) * L->fit);
    BOOL hasVal = [[(commentText ?: @"") stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]] length] > 0;
    BOOL expanded = hasVal || m.comment.length > 0;
    if (outExpanded) *outExpanded = expanded;
    if (outHasVal) *outHasVal = hasVal;
    return se_comment_bubble_rect(L, anchor, expanded);
}

static inline CGRect se_zoom_rect(const SeLayout *L) {
    CGFloat w = fmin(SE_ZOOM_POP_W, fmax(L->panel.size.width - 2.0 * SE_PAD, 1.0));
    CGFloat h = 2.0 * HG_POP_PAD + 7.0 * SE_ROW_COMPACT + 11.0;
    CGRect zr = se_plate_view_rect(L, SE_PLATE_ZOOM);
    CGFloat anchorTop = !CGRectIsEmpty(zr) ? zr.origin.y : se_bottom_bar_top(L);
    CGFloat x = !CGRectIsEmpty(zr) ? zr.origin.x : (L->panel.origin.x + SE_PAD);
    return CGRectMake(se_clamp_pop_x(L->panel, x, w), se_clamp_pop_y(L->panel, anchorTop - SE_POP_GAP - h, h), w, h);
}

typedef struct { const char *label; const char *keys; } SeShortcutItem;
static inline const SeShortcutItem *se_shortcut_items(int *outCount) {
    static const SeShortcutItem kItems[] = {
        { "Select", "V" }, { "Pen", "P" }, { "Line", "L" }, { "Arrow", "A" }, { "Shape", "R" },
        { "Highlight", "H" }, { "Spotlight", "S" }, { "Redact", "B" }, { "Text", "T" }, { "Crop", "C" },
        { "New line in text", "\u21e7\u21a9" }, { "Commit text / close", "Esc" },
        { "Delete selected mark", "\u232b" }, { "Undo / Redo", "\u2318Z / \u21e7\u2318Z" },
        { "Zoom In / Out", "\u2318+ / \u2318\u2212" }, { "Fit Window / 100%", "\u23180 / \u23181" },
        { "Pan when zoomed", "Space+drag" }, { "Copy", "\u2318C" },
        { "Save / Save As", "\u2318S / \u21e7\u2318S" }, { "Paste image layer", "\u2318V" },
        { "Close", "\u2318W" }, { "Shortcuts", "?" },
    };
    if (outCount) *outCount = (int)(sizeof(kItems) / sizeof(kItems[0]));
    return kItems;
}

static inline CGRect se_shortcuts_rect(const SeLayout *L) {
    int cnt = 0;
    (void)se_shortcut_items(&cnt);
    CGFloat w = fmin(SE_LIST_W, fmax(L->panel.size.width - 2.0 * SE_PAD, 1.0));
    CGRect hr = se_plate_view_rect(L, SE_PLATE_SHORTCUTS);
    CGFloat y = round((!CGRectIsEmpty(hr) ? CGRectGetMaxY(hr) : (L->panel.origin.y + SE_PAD + SE_TOOLS_H)) + SE_POP_GAP);
    CGFloat wantH = 34.0 + 2.0 * HG_POP_PAD + cnt * 26.0;
    CGFloat maxH = fmax(se_bottom_bar_top(L) - SE_POP_GAP - y, 34.0 + 26.0);
    CGFloat h = round(fmin(wantH, maxH));
    CGFloat x = !CGRectIsEmpty(hr) ? (CGRectGetMaxX(hr) - w) : (CGRectGetMaxX(L->panel) - SE_PAD - w);
    return CGRectMake(se_clamp_pop_x(L->panel, x, w), se_clamp_pop_y(L->panel, y, h), w, h);
}

static inline CGRect se_send_rect(const SeLayout *L, const SeState *st, NSUInteger rowCount) {
    CGFloat w = fmin(SE_LIST_W, fmax(L->panel.size.width - 2.0 * SE_PAD, 1.0));
    CGFloat bodyH = (st->sendStatus == SE_SEND_READY && rowCount > 0) ? (fmin((CGFloat)rowCount, SE_SEND_VISIBLE_ROWS) * SE_LIST_ROW_H) : 40.0;
    CGFloat chromeH = 2.0 * HG_POP_PAD + SE_LIST_ROW_H + 5.0;
    CGRect sr = se_plate_view_rect(L, SE_PLATE_SEND);
    CGFloat anchorTop = !CGRectIsEmpty(sr) ? sr.origin.y : se_bottom_bar_top(L);
    CGFloat topLimit = se_top_bar_bottom(L) + SE_POP_GAP;
    CGFloat h = round(fmin(chromeH + bodyH, fmax(anchorTop - SE_POP_GAP - topLimit, chromeH + SE_LIST_ROW_H)));
    CGFloat y = fmax(anchorTop - SE_POP_GAP - h, topLimit);
    CGFloat x = !CGRectIsEmpty(sr) ? (CGRectGetMaxX(sr) - w) : (CGRectGetMaxX(L->panel) - SE_PAD - w);
    return CGRectMake(se_clamp_pop_x(L->panel, x, w), se_clamp_pop_y(L->panel, y, h), w, h);
}
static inline CGRect se_send_input_rect(CGRect pop) {
    return CGRectMake(pop.origin.x + HG_POP_PAD + 30.0, pop.origin.y + HG_POP_PAD, fmax(pop.size.width - 2.0 * HG_POP_PAD - 38.0, 1.0), SE_LIST_ROW_H);
}

static inline CGRect se_popup_rect(const SeLayout *L, const SeState *st, NSArray<SeMark *> *marks,
                                   const CGRect pickerRects[SE_PK_COUNT], NSArray<SeSendRow *> *sendRows, NSString *commentText) {
    if (!L || !st) return CGRectZero;
    switch (st->popup) {
        case SE_POPUP_NONE: return CGRectZero;
        case SE_POPUP_PICKER: return se_picker_rect(L, st->openPicker, pickerRects, NULL);
        case SE_POPUP_COMMENT: return se_comment_rect_for(L, st, marks, commentText, NULL, NULL);
        case SE_POPUP_SEND: return se_send_rect(L, st, sendRows.count);
        case SE_POPUP_ZOOM: return se_zoom_rect(L);
        case SE_POPUP_SHORTCUTS: return se_shortcuts_rect(L);
    }
    return CGRectZero;
}

// ---- Popover drawing ----
static inline void se_draw_arrow_section(CGContextRef ctx, const SeState *st, CGRect pr, CGFloat y,
                                         NSString *title, int count, int baseTag, int activeIdx, const SeIconId *icons, SeHitList *hits) {
    CGFloat pad = 10.0, gap = 4.0, innerW = fmax(pr.size.width - 2.0 * pad, 1.0);
    if (ctx) hg_text(ctx, title, HG_F_HEAD, pr.origin.x + pad + 2.0, y + 8.0, innerW - 4.0, -1, hg_ink(st->dark, HG_INK_2));
    CGFloat cellW = (innerW - gap * (count - 1)) / (CGFloat)count;
    for (int i = 0; i < count; i++) {
        CGRect cr = CGRectMake(pr.origin.x + pad + i * (cellW + gap), y + 20.0, cellW, 30.0);
        int tag = baseTag + i;
        se_hit_add(hits, cr, tag, YES, YES);
        if (!ctx) continue;
        HgTouch t = { st->hoverTag == tag ? 1.0 : 0.0, 0.0, (i == activeIdx) ? 1.0 : 0.0 };
        hg_draw_control(ctx, cr, 8.0, HG_QUIET, t, st->dark);
        se_draw_icon(ctx, icons[i], CGRectGetMidX(cr), CGRectGetMidY(cr), 13.5, hg_control_ink(HG_QUIET, t, NO, st->dark));
    }
}

static inline void se_draw_picker_popup(CGContextRef ctx, const SeLayout *L, const SeState *st, NSArray<SeMark *> *marks,
                                        const CGRect pickerRects[SE_PK_COUNT], SeHitList *hits, CGRect *outScrollR, CGFloat *outMaxScrollY, BOOL drawBg) {
    SePickerKind pk = st->openPicker;
    if (pk < 0 || pk >= SE_PK_COUNT) return;
    SeTool at = se_active_tool(st, marks);
    SeStyle as = se_active_style(st, marks);
    BOOL dark = st->dark;
    CGFloat footerH = 0.0;
    CGRect pr = se_picker_rect(L, pk, pickerRects, &footerH);
    if (CGRectIsEmpty(pr)) return;
    se_draw_popup_surface(ctx, st, pr, hits, drawBg);

    if (pk == SE_PK_COLOR) {
        const uint32_t *arr = (at == SE_TOOL_HIGHLIGHT) ? SE_HIGHLIGHTERS : SE_PALETTE;
        CGFloat cell = 30.0, pad = 9.0;
        for (int i = 0; i < 10; i++) {
            CGRect cr = CGRectMake(pr.origin.x + pad + (i % 5) * cell, pr.origin.y + pad + (i / 5) * cell, cell, cell);
            int tag = SE_HIT_CHOICE_BASE + i;
            se_hit_add(hits, cr, tag, YES, YES);
            if (ctx) se_draw_swatch(ctx, CGPointMake(CGRectGetMidX(cr), CGRectGetMidY(cr)), arr[i], st->hoverTag == tag ? 21.0 : 19.0, arr[i] == as.color, dark);
        }
        if (ctx) hg_text(ctx, [NSString stringWithFormat:@"#%06X", as.color], HG_F_BADGE, pr.origin.x, CGRectGetMaxY(pr) - pad - 7.0, pr.size.width, 0, hg_ink(dark, HG_INK_2));
        return;
    }
    if (pk == SE_PK_ARROW) {
        static const SeIconId kKinds[3] = { SE_IC_ARROW_STRAIGHT, SE_IC_ARROW_CURVED, SE_IC_ARROW_ELBOW };
        static const SeIconId kStarts[4] = { SE_IC_CAP_NONE, SE_IC_CAP_CHEVRON_S, SE_IC_CAP_TRI_S, SE_IC_CAP_DOT_S };
        static const SeIconId kEnds[4] = { SE_IC_CAP_NONE, SE_IC_CAP_CHEVRON_E, SE_IC_CAP_TRI_E, SE_IC_CAP_DOT_E };
        CGFloat y = pr.origin.y + 10.0;
        se_draw_arrow_section(ctx, st, pr, y, @"Style", 3, SE_HIT_ARROW_KIND_BASE, (int)as.arrowKind, kKinds, hits);
        se_draw_arrow_section(ctx, st, pr, y + 60.0, @"Start cap", 4, SE_HIT_ARROW_START_BASE, (int)as.arrowStartCap, kStarts, hits);
        se_draw_arrow_section(ctx, st, pr, y + 120.0, @"End cap", 4, SE_HIT_ARROW_END_BASE, (int)as.arrowEndCap, kEnds, hits);
        return;
    }

    int cnt = se_picker_choice_count(pk);
    CGRect clip = CGRectMake(pr.origin.x + HG_POP_PAD, pr.origin.y + HG_POP_PAD,
                             fmax(pr.size.width - 2.0 * HG_POP_PAD, 0.0), fmax(pr.size.height - 2.0 * HG_POP_PAD - footerH, 0.0));
    CGFloat maxScroll = fmax(0.0, cnt * SE_ITEM_H - clip.size.height);
    if (outMaxScrollY) *outMaxScrollY = maxScroll;
    if (outScrollR && maxScroll > 0.0) *outScrollR = clip;
    CGFloat scroll = fmin(fmax(st->popupScrollY, 0.0), maxScroll);
    if (ctx) { CGContextSaveGState(ctx); hg_clip(ctx, clip, HG_ROW_R); }
    for (int i = 0; i < cnt; i++) {
        CGRect r = CGRectMake(clip.origin.x, clip.origin.y + i * SE_ITEM_H - scroll, clip.size.width, SE_ITEM_H);
        CGRect vis = CGRectIntersection(r, clip);
        if (CGRectIsEmpty(vis)) continue;
        SeStyle cs = se_apply_picker_choice(pk, at, as, i);
        BOOL sel = NO; NSString *lbl = @"";
        if (pk == SE_PK_WIDTH || pk == SE_PK_FONT) { sel = as.size == cs.size; lbl = [NSString stringWithFormat:@"%u px", cs.size]; }
        else if (pk == SE_PK_SHAPE || pk == SE_PK_SPOTLIGHT) { sel = as.shape == cs.shape; lbl = se_shape_name(cs.shape); }
        else if (pk == SE_PK_MASK) { sel = as.redaction == cs.redaction; lbl = se_redact_name(cs.redaction); }
        else if (pk == SE_PK_TEXT) { sel = as.text == cs.text; lbl = se_text_style_name(cs.text); }
        else if (pk == SE_PK_OPACITY) { sel = as.opacity == cs.opacity; lbl = se_opacity_name(cs.opacity); }
        else if (pk == SE_PK_BACKGROUND) { sel = as.bgOpacity == cs.bgOpacity; lbl = se_opacity_name(cs.bgOpacity); }
        se_draw_popup_row(ctx, st, r, vis, SE_HIT_CHOICE_BASE + i, NO, YES, hits);
        if (!ctx) continue;
        CGFloat mid = CGRectGetMidY(r), x = r.origin.x + 10.0, right = CGRectGetMaxX(r) - 10.0;
        if (pk != SE_PK_FONT) { se_draw_picker_sample(ctx, pk, CGPointMake(x + 13.0, mid), cs, dark); x += 36.0; }
        if (sel) se_draw_icon(ctx, SE_IC_CHECK, right - 5.0, mid, 11.0, hg_ink(dark, HG_INK));
        hg_text(ctx, lbl, (pk == SE_PK_WIDTH || pk == SE_PK_FONT) ? HG_F_CLOCK : HG_F_LEAD, x, mid, right - 16.0 - x, -1, hg_ink(dark, HG_INK));
        if (pk == SE_PK_OPACITY || pk == SE_PK_BACKGROUND)
            hg_text(ctx, [NSString stringWithFormat:@"%u%%", pk == SE_PK_OPACITY ? cs.opacity : cs.bgOpacity], HG_F_BADGE, x, mid, right - 18.0 - x, 1, hg_ink(dark, HG_INK_2));
    }
    if (ctx) CGContextRestoreGState(ctx);
    if (ctx && pk == SE_PK_MASK && footerH > 0.0) {
        CGFloat fy = CGRectGetMaxY(clip);
        hg_fill(ctx, CGRectMake(pr.origin.x + 12.0, fy + 4.0, fmax(pr.size.width - 24.0, 0.0), 0.5), 0.0, hg_ink(dark, HG_HAIR + 0.04));
        CGRect nr = CGRectMake(pr.origin.x + HG_POP_PAD + 8.0, fy + 9.0, fmax(pr.size.width - 2.0 * (HG_POP_PAD + 8.0), 0.0), fmax(footerH - 13.0, 0.0));
        NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
        ps.lineBreakMode = NSLineBreakByWordWrapping;
        NSDictionary *attrs = @{ NSFontAttributeName: hg_font(HG_F_SMALL), NSForegroundColorAttributeName: hg_ink(dark, HG_INK_2), NSParagraphStyleAttributeName: ps };
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:hg_y_down(ctx)];
        [se_mask_warning_text() drawWithRect:nr options:NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading attributes:attrs context:nil];
        [NSGraphicsContext restoreGraphicsState];
    }
}

static inline void se_draw_comment_popup(CGContextRef ctx, const SeLayout *L, const SeState *st, NSArray<SeMark *> *marks,
                                         NSString *commentText, SeHitList *hits, CGRect *outInputR, BOOL drawBg) {
    BOOL expanded = NO, hasVal = NO;
    CGRect br = se_comment_rect_for(L, st, marks, commentText, &expanded, &hasVal);
    if (CGRectIsEmpty(br)) return;
    SeMark *m = marks[(NSUInteger)st->commentMarkIdx];
    NSString *val = commentText ?: @"";
    BOOL dark = st->dark;
    CGRect in = se_comment_input_rect(br, expanded);
    se_draw_popup_surface(ctx, st, br, hits, drawBg);
    if (outInputR) *outInputR = in;
    if (ctx && st->snapshotMode) {
        if (val.length) hg_fill(ctx, CGRectMake(in.origin.x, in.origin.y + 5.0, fmin(hg_text_w(val, HG_F_LEAD), in.size.width), 18.0), 2.0, hg_rgba(HG_BLUE, 0.42));
        hg_text(ctx, val.length ? val : @"Add a comment\u2026", HG_F_LEAD, in.origin.x, CGRectGetMidY(in), in.size.width, -1, hg_ink(dark, val.length ? HG_INK : HG_INK_3));
    }
    CGFloat y = expanded ? (br.origin.y + 12.0 + SE_ROW_COMPACT) : (br.origin.y + 8.0);
    if (m.comment.length > 0) {
        CGRect delR = CGRectMake(br.origin.x + 8.0, y, hg_text_w(@"Delete", HG_F_BODY) + 22.0, SE_ROW_COMPACT);
        se_hit_add(hits, delR, SE_HIT_COMMENT_DELETE, YES, YES);
        if (ctx) {
            HgTouch dt = { st->hoverTag == SE_HIT_COMMENT_DELETE ? 1.0 : 0.0, 0.0, 0.0 };
            hg_draw_control(ctx, delR, SE_ROW_COMPACT * 0.5, HG_QUIET, dt, dark);
            hg_text(ctx, @"Delete", HG_F_BODY, delR.origin.x, CGRectGetMidY(delR), delR.size.width, 0, hg_control_ink(HG_QUIET, dt, NO, dark));
        }
    }
    CGRect save = CGRectMake(CGRectGetMaxX(br) - 8.0 - SE_ROW_COMPACT, y, SE_ROW_COMPACT, SE_ROW_COMPACT);
    se_hit_add(hits, save, SE_HIT_COMMENT_SAVE, expanded, YES);
    if (!ctx) return;
    HgTouch at = { (expanded && st->hoverTag == SE_HIT_COMMENT_SAVE) ? 1.0 : 0.0, 0.0, 0.0 };
    hg_draw_control(ctx, save, SE_ROW_COMPACT * 0.5, hasVal ? HG_SOLID : HG_SOFT, at, dark);
    se_draw_icon(ctx, SE_IC_ARROW_UP, CGRectGetMidX(save), CGRectGetMidY(save), 13.0, hasVal ? hg_control_ink(HG_SOLID, at, NO, dark) : hg_ink(dark, HG_INK_3));
}

static inline void se_draw_zoom_popup(CGContextRef ctx, const SeLayout *L, const SeState *st, SeHitList *hits, BOOL drawBg) {
    CGRect pr = se_zoom_rect(L);
    se_draw_popup_surface(ctx, st, pr, hits, drawBg);
    BOOL dark = st->dark, manual = (st->zoomMode == SE_ZOOM_MANUAL);
    NSString *fitLbl = [NSString stringWithFormat:@"Fit Window (%ld%%)", (long)L->fitPct];
    typedef struct { int tag; BOOL enabled, checked; const char *label, *hint; } SeZoomRow;
    SeZoomRow rows[8] = {
        { SE_HIT_ZOOM_IN,  L->effZoom < SE_ZOOM_MAX - 0.001, NO, "Zoom In", "\u2318+" },
        { SE_HIT_ZOOM_OUT, L->effZoom > SE_ZOOM_MIN + 0.001, NO, "Zoom Out", "\u2318\u2212" },
        { SE_HIT_ZOOM_FIT, YES, st->zoomMode == SE_ZOOM_FIT, NULL, "\u23180" },
        { 0, NO, NO, "", "" },
        { SE_HIT_ZOOM_50,  YES, manual && L->zoomPct == 50,  "50%", "" },
        { SE_HIT_ZOOM_100, YES, manual && L->zoomPct == 100, "100%", "\u23181" },
        { SE_HIT_ZOOM_200, YES, manual && L->zoomPct == 200, "200%", "" },
        { SE_HIT_ZOOM_400, YES, manual && L->zoomPct == 400, "400%", "" },
    };
    CGFloat y = pr.origin.y + HG_POP_PAD, rw = fmax(pr.size.width - 2.0 * HG_POP_PAD, 0.0);
    for (int i = 0; i < 8; i++) {
        if (rows[i].tag == 0) {
            if (ctx) hg_fill(ctx, CGRectMake(pr.origin.x + 12.0, y + 5.0, fmax(pr.size.width - 24.0, 0.0), 0.5), 0.0, hg_ink(dark, HG_HAIR + 0.04));
            y += 11.0; continue;
        }
        CGRect r = CGRectMake(pr.origin.x + HG_POP_PAD, y, rw, SE_ROW_COMPACT);
        se_draw_popup_row(ctx, st, r, r, rows[i].tag, NO, rows[i].enabled, hits);
        y += SE_ROW_COMPACT;
        if (!ctx) continue;
        CGFloat a = rows[i].enabled ? 1.0 : HG_INK_3, mid = CGRectGetMidY(r), right = CGRectGetMaxX(r) - 10.0;
        NSString *lbl = rows[i].label ? @(rows[i].label) : fitLbl, *hint = @(rows[i].hint);
        CGFloat hintW = hint.length ? 36.0 : 0.0;
        if (rows[i].checked) se_draw_icon(ctx, SE_IC_CHECK, r.origin.x + 14.0, mid, 10.5, hg_ink(dark, HG_INK * a));
        hg_text(ctx, lbl, HG_F_LEAD, r.origin.x + 28.0, mid, fmax(right - hintW - (r.origin.x + 28.0), 0.0), -1, hg_ink(dark, HG_INK * a));
        if (hint.length) hg_text(ctx, hint, HG_F_LEAD, right - hintW, mid, hintW, 1, hg_ink(dark, 0.50 * a));
    }
}

static inline void se_draw_shortcuts_popup(CGContextRef ctx, const SeLayout *L, const SeState *st,
                                           SeHitList *hits, CGRect *outScrollR, CGFloat *outMaxScrollY, BOOL drawBg) {
    CGRect pr = se_shortcuts_rect(L);
    se_draw_popup_surface(ctx, st, pr, hits, drawBg);
    BOOL dark = st->dark;
    CGFloat headH = 34.0, headMid = pr.origin.y + headH * 0.5;
    CGRect closeR = CGRectMake(CGRectGetMaxX(pr) - 6.0 - 24.0, round(headMid - 12.0), 24.0, 24.0);
    se_hit_add(hits, closeR, SE_HIT_POPUP_CLOSE, YES, YES);
    if (ctx) {
        hg_text(ctx, @"Shortcuts", HG_F_BODY, pr.origin.x + 14.0, headMid, fmax(closeR.origin.x - 42.0 - (pr.origin.x + 14.0), 0.0), -1, hg_ink(dark, HG_INK));
        hg_text(ctx, @"Esc", HG_F_SMALL, closeR.origin.x - 36.0, headMid, 30.0, 1, hg_ink(dark, 0.50));
        HgTouch ct = { st->hoverTag == SE_HIT_POPUP_CLOSE ? 1.0 : 0.0, 0.0, 0.0 };
        hg_draw_control(ctx, closeR, 12.0, HG_QUIET, ct, dark);
        se_draw_icon(ctx, SE_IC_CLOSE, CGRectGetMidX(closeR), CGRectGetMidY(closeR), 10.5, hg_control_ink(HG_QUIET, ct, YES, dark));
        hg_fill(ctx, CGRectMake(pr.origin.x + 10.0, pr.origin.y + headH - 0.5, fmax(pr.size.width - 20.0, 0.0), 0.5), 0.0, hg_ink(dark, HG_HAIR + 0.04));
    }
    int cnt = 0;
    const SeShortcutItem *items = se_shortcut_items(&cnt);
    CGRect clip = CGRectMake(pr.origin.x + HG_POP_PAD, pr.origin.y + headH + HG_POP_PAD,
                             fmax(pr.size.width - 2.0 * HG_POP_PAD, 0.0), fmax(pr.size.height - headH - 2.0 * HG_POP_PAD, 0.0));
    CGFloat rowH = 26.0, maxScroll = fmax(0.0, cnt * rowH - clip.size.height);
    if (outMaxScrollY) *outMaxScrollY = maxScroll;
    if (outScrollR && maxScroll > 0.0) *outScrollR = clip;
    if (!ctx || CGRectIsEmpty(clip)) return;
    CGFloat scroll = fmin(fmax(st->popupScrollY, 0.0), maxScroll);
    CGContextSaveGState(ctx); hg_clip(ctx, clip, HG_ROW_R);
    for (int i = 0; i < cnt; i++) {
        CGFloat ry = clip.origin.y + i * rowH - scroll;
        if (ry + rowH <= clip.origin.y || ry >= CGRectGetMaxY(clip)) continue;
        CGFloat mid = ry + rowH * 0.5, lx = clip.origin.x + 8.0, right = CGRectGetMaxX(clip) - 8.0;
        NSString *keys = @(items[i].keys);
        CGFloat kw = fmin(hg_text_w(keys, HG_F_BADGE) + 2.0, 108.0);
        hg_text(ctx, @(items[i].label), HG_F_LEAD, lx, mid, fmax(right - kw - 8.0 - lx, 0.0), -1, hg_ink(dark, HG_INK));
        hg_text(ctx, keys, HG_F_BADGE, right - kw, mid, kw, 1, hg_ink(dark, 0.50));
    }
    CGContextRestoreGState(ctx);
}

static inline void se_draw_send_status(CGContextRef ctx, CGRect area, SeSendStatus status, NSString *msg, BOOL dark) {
    CGFloat mid = CGRectGetMidY(area), x = area.origin.x + 8.0, w = fmax(area.size.width - 16.0, 0.0);
    if (status == SE_SEND_SENT) {
        NSString *txt = msg.length ? msg : @"Sent to OpenCode";
        CGFloat tw = fmin(hg_text_w(txt, HG_F_LEAD), fmax(w - 20.0, 0.0)), sx = x + round((w - (tw + 18.0)) * 0.5);
        se_draw_icon(ctx, SE_IC_CHECK, sx + 6.0, mid, 11.5, hg_rgba(HG_GREEN, 1.0));
        hg_text(ctx, txt, HG_F_LEAD, sx + 18.0, mid, tw + 1.0, -1, hg_ink(dark, HG_INK));
        return;
    }
    NSString *txt = @"Loading sessions\u2026";
    NSColor *col = hg_ink(dark, HG_INK_3);
    if (status == SE_SEND_DISCONNECTED) { txt = msg.length ? msg : @"OpenCode isn't running"; col = hg_ink(dark, HG_INK_2); }
    else if (status == SE_SEND_EMPTY) txt = @"No open sessions";
    else if (status == SE_SEND_SENDING) { txt = msg.length ? [NSString stringWithFormat:@"Sending\u2026 %@", msg] : @"Sending\u2026"; col = hg_ink(dark, HG_INK_2); }
    else if (status == SE_SEND_FAILED) { txt = msg.length ? msg : @"Couldn't send screenshot"; col = hg_rgba(HG_RED, 1.0); }
    else if (status == SE_SEND_READY) txt = @"No matching sessions";
    hg_text(ctx, txt, HG_F_LEAD, x, mid, w, 0, col);
}

static inline void se_draw_send_popup(CGContextRef ctx, const SeLayout *L, const SeState *st, NSArray<SeSendRow *> *rows,
                                      NSString *query, NSString *sendMsg, SeHitList *hits,
                                      CGRect *outScrollR, CGFloat *outMaxScrollY, CGRect *outInputR, BOOL drawBg) {
    CGRect pr = se_send_rect(L, st, rows.count), in = se_send_input_rect(pr);
    BOOL dark = st->dark;
    se_draw_popup_surface(ctx, st, pr, hits, drawBg);
    if (outInputR) *outInputR = in;
    se_hit_add(hits, in, SE_HIT_SEND_INPUT, YES, NO);
    CGFloat x = pr.origin.x + HG_POP_PAD, listY = CGRectGetMaxY(in) + 5.0, w = fmax(pr.size.width - 2.0 * HG_POP_PAD, 0.0);
    if (ctx) {
        CGFloat mid = CGRectGetMidY(in);
        se_draw_icon(ctx, SE_IC_SEARCH, x + 15.0, mid, 12.5, hg_ink(dark, HG_INK_2));
        hg_fill(ctx, CGRectMake(pr.origin.x + 12.0, listY - 2.5, fmax(pr.size.width - 24.0, 0.0), 0.5), 0.0, hg_ink(dark, HG_HAIR + 0.04));
        if (st->snapshotMode) {
            hg_text(ctx, query.length ? query : @"Search OpenCode sessions\u2026", HG_F_LEAD, in.origin.x, mid, in.size.width, -1, hg_ink(dark, query.length ? HG_INK : HG_INK_3));
            CGFloat caretX = in.origin.x + (query.length ? hg_text_w(query, HG_F_LEAD) + 1.0 : 0.0);
            hg_fill(ctx, CGRectMake(fmin(caretX, CGRectGetMaxX(in) - 2.0), mid - 8.0, 1.5, 16.0), 0.75, hg_rgba(HG_BLUE, 1.0));
        }
    }
    CGRect clip = CGRectMake(x, listY, w, fmax(CGRectGetMaxY(pr) - HG_POP_PAD - listY, 0.0));
    if (st->sendStatus != SE_SEND_READY || rows.count == 0) {
        if (ctx && !CGRectIsEmpty(clip)) se_draw_send_status(ctx, clip, st->sendStatus, sendMsg, dark);
        return;
    }
    CGFloat maxScroll = fmax(0.0, (CGFloat)rows.count * SE_LIST_ROW_H - clip.size.height);
    if (outMaxScrollY) *outMaxScrollY = maxScroll;
    if (outScrollR && maxScroll > 0.0) *outScrollR = clip;
    CGFloat scroll = fmin(fmax(st->popupScrollY, 0.0), maxScroll);
    if (ctx) { CGContextSaveGState(ctx); hg_clip(ctx, clip, HG_ROW_R); }
    for (NSUInteger i = 0; i < rows.count; i++) {
        CGRect r = CGRectMake(x, listY + (CGFloat)i * SE_LIST_ROW_H - scroll, w, SE_LIST_ROW_H);
        CGRect vis = CGRectIntersection(r, clip);
        if (CGRectIsEmpty(vis)) continue;
        int tag = SE_HIT_SEND_ROW_BASE + (int)i;
        se_draw_popup_row(ctx, st, r, tag < SE_HIT_SEND_INPUT ? vis : CGRectZero, tag, (NSInteger)i == st->sendSelected, YES, hits);
        if (!ctx) continue;
        SeSendRow *row = rows[i];
        CGFloat mid = CGRectGetMidY(r), right = CGRectGetMaxX(r) - 10.0, tx = r.origin.x + 12.0;
        NSString *folder = row.folder.length ? (row.folder.lastPathComponent ?: row.folder) : @"";
        CGFloat fw = folder.length ? fmin(hg_text_w(folder, HG_F_SMALL), 104.0) : 0.0;
        CGFloat titleRight = right - (fw > 0.0 ? fw + 8.0 : 0.0) - (row.busy ? 12.0 : 0.0);
        hg_text(ctx, row.title, HG_F_BODY, tx, mid, fmax(titleRight - tx, 0.0), -1, hg_ink(dark, HG_INK));
        if (row.busy) hg_fill(ctx, CGRectMake(right - (fw > 0.0 ? fw + 12.0 : 6.0), mid - 2.75, 5.5, 5.5), 2.75, hg_rgba(HG_GREEN, 0.85));
        if (fw > 0.0) hg_text(ctx, folder, HG_F_SMALL, right - fw, mid, fw + 0.5, 1, hg_ink(dark, 0.50));
    }
    if (ctx) CGContextRestoreGState(ctx);
}

static inline void se_draw_popups(CGContextRef ctx, const SeLayout *L, const SeState *st, NSArray<SeMark *> *marks,
                                  const CGRect pickerRects[SE_PK_COUNT], NSArray<SeSendRow *> *sendRows,
                                  NSString *sendQuery, NSString *sendMsg, NSString *commentText, SeHitList *hits,
                                  CGRect *outScrollR, CGFloat *outMaxScrollY, CGRect *outInputR, BOOL drawBg) {
    if (outScrollR) *outScrollR = CGRectZero;
    if (outMaxScrollY) *outMaxScrollY = 0.0;
    if (outInputR) *outInputR = CGRectZero;
    if (!L || !st) return;
    switch (st->popup) {
        case SE_POPUP_NONE: break;
        case SE_POPUP_PICKER: se_draw_picker_popup(ctx, L, st, marks, pickerRects, hits, outScrollR, outMaxScrollY, drawBg); break;
        case SE_POPUP_COMMENT: se_draw_comment_popup(ctx, L, st, marks, commentText, hits, outInputR, drawBg); break;
        case SE_POPUP_SEND: se_draw_send_popup(ctx, L, st, sendRows, sendQuery, sendMsg, hits, outScrollR, outMaxScrollY, outInputR, drawBg); break;
        case SE_POPUP_ZOOM: se_draw_zoom_popup(ctx, L, st, hits, drawBg); break;
        case SE_POPUP_SHORTCUTS: se_draw_shortcuts_popup(ctx, L, st, hits, outScrollR, outMaxScrollY, drawBg); break;
    }
}

static inline NSArray<SeSendRow *> *se_filter_send_rows(NSArray<SeSendRow *> *rows, NSString *query) {
    if (!rows.count) return @[];
    NSString *q = [[query ?: @"" stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]] lowercaseString];
    if (!q.length) return rows;
    NSMutableArray<SeSendRow *> *out = [NSMutableArray array];
    for (SeSendRow *r in rows)
        if ([r.title.lowercaseString containsString:q] || [r.folder.lowercaseString containsString:q]) [out addObject:r];
    return out;
}

static inline CGRect se_drag_crop_rect(CGRect startR, CGPoint startPt, CGPoint curPt, int handle, CGSize shotPx) {
    CGFloat x0 = startR.origin.x, y0 = startR.origin.y, x1 = CGRectGetMaxX(startR), y1 = CGRectGetMaxY(startR);
    if (handle == 8) {
        CGFloat cw = x1 - x0, ch = y1 - y0;
        x0 = fmin(fmax(x0 + (curPt.x - startPt.x), 0.0), fmax(shotPx.width - cw, 0.0));
        y0 = fmin(fmax(y0 + (curPt.y - startPt.y), 0.0), fmax(shotPx.height - ch, 0.0));
        return CGRectMake(x0, y0, cw, ch);
    }
    if (handle == 0 || handle == 6 || handle == 7) x0 = curPt.x;
    if (handle == 2 || handle == 3 || handle == 4) x1 = curPt.x;
    if (handle == 0 || handle == 1 || handle == 2) y0 = curPt.y;
    if (handle == 4 || handle == 5 || handle == 6) y1 = curPt.y;
    return CGRectMake(fmin(x0, x1), fmin(y0, y1), fmax(fabs(x1 - x0), 4.0), fmax(fabs(y1 - y0), 4.0));
}

#ifdef HEX_PARITY_SNAPSHOT
static inline CGImageRef se_snap_mock_shot(int w, int h) CF_RETURNS_RETAINED {
    uint8_t *rgba = (uint8_t *)malloc((size_t)w * (size_t)h * 4);
    if (!rgba) return NULL;
    for (int y = 0; y < h; y++) {
        BOOL wy = (y > h / 5 && y < h * 4 / 5), bar = wy && (y < h / 5 + h / 14);
        uint8_t g = (uint8_t)(90 + (50 * y) / h);
        for (int x = 0; x < w; x++) {
            uint8_t *p = rgba + ((size_t)y * (size_t)w + (size_t)x) * 4;
            BOOL win = wy && (x > w / 6 && x < w * 5 / 6);
            if (win && bar) { p[0] = 222; p[1] = 222; p[2] = 226; p[3] = 255; }
            else if (win) { p[0] = 250; p[1] = 250; p[2] = 250; p[3] = 255; }
            else { p[0] = (uint8_t)(40 + (60 * x) / w); p[1] = g; p[2] = 180; p[3] = 255; }
        }
    }
    CGImageRef img = se_create_rgba_image(rgba, w, h); free(rgba); return img;
}
static inline NSImage *se_snap_mini_image(int w, int h) {
    uint8_t *rgba = (uint8_t *)malloc((size_t)w * (size_t)h * 4);
    if (!rgba) return nil;
    for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
        uint8_t *p = rgba + ((size_t)y * (size_t)w + (size_t)x) * 4;
        if (x < 4 || y < 4 || x >= w - 4 || y >= h - 4) { p[0] = 255; p[1] = 255; p[2] = 255; p[3] = 255; }
        else { p[0] = (uint8_t)(36 + (120 * x) / w); p[1] = (uint8_t)(119 + (80 * y) / h); p[2] = 237; p[3] = 255; }
    }
    CGImageRef cg = se_create_rgba_image(rgba, w, h); free(rgba);
    if (!cg) return nil;
    NSImage *img = [[NSImage alloc] initWithCGImage:cg size:NSMakeSize(w * 0.5, h * 0.5)];
    CGImageRelease(cg);
    return img;
}
static inline SeMark *se_snap_txt(CGFloat x, CGFloat y, NSString *s, SeStyle st) {
    SeMark *m = [SeMark markWithTool:SE_TOOL_TEXT at:CGPointMake(x, y) style:st]; m.text = s; return m;
}
static inline void se_snap_add_v4_marks(NSMutableArray<SeMark *> *marks) {
    SeStyle sh = se_style_default(); sh.color = SE_PALETTE[6]; sh.shape = SE_SHAPE_ROUNDED; sh.size = 6;
    SeStyle ca = se_style_default(); ca.color = SE_PALETTE[1]; ca.size = 5; ca.arrowKind = SE_ARROW_CURVED;
    SeMark *curved = [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(960, 240) to:CGPointMake(710, 340) style:ca];
    curved.bend = -90.0; curved.comment = @"Align header baseline with card edge";
    SeStyle ea = se_style_default(); ea.color = SE_PALETTE[4]; ea.size = 5;
    ea.arrowKind = SE_ARROW_ELBOW; ea.arrowStartCap = SE_CAP_DOT; ea.arrowEndCap = SE_CAP_TRIANGLE;
    SeStyle ts = se_style_text(); ts.color = SE_PALETTE[7]; ts.text = SE_TS_LABEL; ts.size = 20;
    SeMark *txt = se_snap_txt(830, 420, @"Check contrast on\nsecondary labels", ts); txt.maxWidth = 340.0;
    SeStyle rd = se_style_default(); rd.redaction = SE_REDACT_SMOOTH; rd.strength = 50;
    [marks addObjectsFromArray:@[
        [SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(280, 240) to:CGPointMake(700, 500) style:sh],
        curved,
        [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(340, 650) to:CGPointMake(760, 530) style:ea],
        txt,
        [SeMark markWithTool:SE_TOOL_REDACT from:CGPointMake(560, 400) to:CGPointMake(790, 520) style:rd],
        [SeMark imageMark:se_snap_mini_image(160, 112) rect:CGRectMake(960, 590, 160, 112)],
    ]];
}

static inline void se_snap_populate(NSString *scene, BOOL dark, SeState *st, NSMutableArray<SeMark *> *marks,
                                    NSArray<SeSendRow *> *__autoreleasing *outSendRows, CGSize *outViewSz,
                                    CGImageRef *outImg, NSString *__autoreleasing *outComment, NSString *__autoreleasing *outSendMsg) {
    NSString *sc = scene.length ? scene : @"v4";
    if (outSendRows) *outSendRows = nil;
    if (outComment) *outComment = @"";
    if (outSendMsg) *outSendMsg = @"";
    st->dark = dark; st->snapshotMode = YES; st->hasFile = YES; st->narrateAvailable = YES; st->hasWindow = YES;
    st->zoomMode = SE_ZOOM_FIT; st->zoom = 1.0; st->pan = CGPointZero; st->shotScale = 2.0;
    st->sidebarOpen = NO; st->popup = SE_POPUP_NONE; st->sendStatus = SE_SEND_IDLE;
    st->selectedIdx = -1; st->commentMarkIdx = -1; st->editingTextIdx = -1;
    CGSize viewSz = CGSizeMake(1088.0, 640.0);
    int imgW = 1440, imgH = 900;

    if ([sc isEqualToString:@"styles"]) {
        imgH = 960;
        for (int i = 0; i <= SE_TS_PILL; i++) { SeStyle s = se_style_text(); s.color = SE_PALETTE[1 + (i % 8)]; s.text = (SeTextStyle)i; [marks addObject:se_snap_txt(260, 190 + i * 80, se_text_style_name(s.text), s)]; }
        for (int i = 0; i < 3; i++) { SeStyle s = se_style_default(); s.color = SE_PALETTE[3 + i * 2]; s.shape = (SeShape)i; s.size = 6; [marks addObject:[SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(760, 240 + i * 160) to:CGPointMake(1040, 350 + i * 160) style:s]]; }
        for (int i = 0; i < 4; i++) { SeStyle s = se_style_default(); s.redaction = (SeRedactMode)i; s.strength = 40; [marks addObject:[SeMark markWithTool:SE_TOOL_REDACT from:CGPointMake(200 + i * 260, 760) to:CGPointMake(400 + i * 260, 850) style:s]]; }
        st->tool = SE_TOOL_TEXT; st->canUndo = YES;
    } else if ([sc isEqualToString:@"marks"]) {
        se_snap_add_v4_marks(marks);
        SeStyle ln = se_style_default(); ln.color = SE_PALETTE[2]; ln.size = 4;
        [marks addObject:[SeMark markWithTool:SE_TOOL_HIGHLIGHT from:CGPointMake(300, 300) to:CGPointMake(620, 356) style:se_style_highlight()]];
        [marks addObject:[SeMark markWithTool:SE_TOOL_LINE from:CGPointMake(300, 560) to:CGPointMake(560, 560) style:ln]];
        st->sidebarOpen = YES; st->tool = SE_TOOL_SELECT; st->selectedIdx = 2; st->canUndo = YES;
    } else if ([sc isEqualToString:@"zoom"]) {
        se_snap_add_v4_marks(marks); st->tool = SE_TOOL_SELECT; st->popup = SE_POPUP_ZOOM; st->canUndo = YES;
    } else if ([sc isEqualToString:@"shortcuts"]) {
        se_snap_add_v4_marks(marks); st->tool = SE_TOOL_ARROW; st->popup = SE_POPUP_SHORTCUTS; st->canUndo = YES;
    } else if ([sc isEqualToString:@"send"]) {
        [marks addObjectsFromArray:@[
            [SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(300, 260) to:CGPointMake(760, 520) style:se_style_default()],
            [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(1060, 740) to:CGPointMake(790, 540) style:se_style_default()],
            se_snap_txt(1076, 720, @"Too tight", se_style_text()),
            [SeMark markWithTool:SE_TOOL_REDACT from:CGPointMake(380, 590) to:CGPointMake(700, 650) style:se_style_default()],
        ]];
        st->tool = SE_TOOL_ARROW; st->canUndo = YES; st->popup = SE_POPUP_SEND; st->sendStatus = SE_SEND_READY; st->sendSelected = 0;
        if (outSendRows) *outSendRows = @[
            [SeSendRow session:@"ses_1" title:@"Shot editor v4 layout" folder:@"hex" busy:YES],
            [SeSendRow session:@"ses_2" title:@"Fix picker crosshair" folder:@"hex" busy:NO],
            [SeSendRow session:@"ses_3" title:@"Sidebar scroll clamping" folder:@"opencode" busy:NO],
            [SeSendRow session:@"ses_4" title:@"Metal backend warmup" folder:@"transcribe.cpp" busy:YES],
            [SeSendRow session:@"ses_5" title:@"Glass kit token audit" folder:@"hex" busy:NO],
            [SeSendRow session:@"ses_6" title:@"Release notes draft" folder:@"docs" busy:NO],
            [SeSendRow session:@"ses_7" title:@"SIMD mel filterbank" folder:@"blood" busy:NO],
            [SeSendRow session:@"ses_8" title:@"Keyboard shortcut map" folder:@"opencode" busy:NO],
        ];
    } else if ([sc isEqualToString:@"arrow"]) {
        se_snap_add_v4_marks(marks);
        st->tool = SE_TOOL_ARROW; st->selectedIdx = 1; st->popup = SE_POPUP_PICKER; st->openPicker = SE_PK_ARROW; st->canUndo = YES;
    } else if ([sc isEqualToString:@"spotlight"]) {
        SeStyle rnd = se_style_default(); rnd.shape = SE_SHAPE_ROUNDED;
        [marks addObjectsFromArray:@[
            [SeMark markWithTool:SE_TOOL_HIGHLIGHT from:CGPointMake(320, 360) to:CGPointMake(680, 420) style:se_style_highlight()],
            [SeMark markWithTool:SE_TOOL_SPOTLIGHT from:CGPointMake(260, 210) to:CGPointMake(800, 520) style:rnd],
            [SeMark markWithTool:SE_TOOL_SPOTLIGHT from:CGPointMake(580, 340) to:CGPointMake(1120, 660) style:rnd],
            se_snap_txt(320, 260, @"Focus", se_style_text()),
        ]];
        st->dim = 50; st->tool = SE_TOOL_SPOTLIGHT; st->canUndo = YES;
    } else if ([sc isEqualToString:@"narrow"]) {
        viewSz = CGSizeMake(560.0, 640.0);
        SeMark *arr = [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(260, 260) to:CGPointMake(820, 500) style:se_style_default()];
        arr.comment = @"Too wide";
        [marks addObjectsFromArray:@[
            [SeMark markWithTool:SE_TOOL_HIGHLIGHT from:CGPointMake(320, 320) to:CGPointMake(680, 380) style:se_style_highlight()],
            arr, se_snap_txt(460, 560, @"Narrow", se_style_text()),
        ]];
        st->sidebarOpen = NO; st->tool = SE_TOOL_HIGHLIGHT; st->canUndo = YES;
    } else if ([sc isEqualToString:@"narrow-marks"]) {
        viewSz = CGSizeMake(560.0, 640.0);
        se_snap_add_v4_marks(marks); st->sidebarOpen = YES; st->tool = SE_TOOL_SELECT; st->selectedIdx = 1; st->canUndo = YES;
    } else if ([sc isEqualToString:@"crop"]) {
        st->hasCrop = YES; st->crop = CGRectMake(220, 150, 960, 580); st->tool = SE_TOOL_CROP; st->canUndo = YES;
    } else if ([sc isEqualToString:@"tiny"]) {
        imgW = 440; imgH = 280; st->tool = SE_TOOL_ARROW;
    } else if ([sc isEqualToString:@"comments"]) {
        SeMark *a1 = [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(560, 320) to:CGPointMake(320, 620) style:se_style_default()];
        a1.comment = @"Align with the label";
        [marks addObjectsFromArray:@[ se_snap_txt(280, 220, @"Check spacing", se_style_text()), a1,
            [SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(740, 540) to:CGPointMake(980, 680) style:se_style_default()] ]];
        st->tool = SE_TOOL_ARROW; st->popup = SE_POPUP_COMMENT; st->commentMarkIdx = 1; st->selectedIdx = 1;
        if (outComment) *outComment = @"Align with the label";
    } else {
        se_snap_add_v4_marks(marks); st->sidebarOpen = YES; st->tool = SE_TOOL_ARROW; st->selectedIdx = 1; st->canUndo = YES;
    }
    if (outViewSz) *outViewSz = viewSz;
    if (outImg) *outImg = se_snap_mock_shot(imgW, imgH);
}
#endif // HEX_PARITY_SNAPSHOT
#endif // HEX_SHOT_EDITOR_POPUPS_H
