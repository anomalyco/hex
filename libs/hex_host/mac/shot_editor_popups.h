// The screenshot editor's popovers: a setting's choices, a comment, More, the marks from front to back, and Send.
#ifndef HEX_SHOT_EDITOR_POPUPS_H
#define HEX_SHOT_EDITOR_POPUPS_H

#import "shot_editor_toolbar.h"

static inline NSString *se_mark_row_label(NSUInteger idx, SeMark *m) {
    NSString *name = se_tool_name(m.tool), *det = @"";
    if (m.tool == SE_TOOL_ARROW) det = m.comment ?: @"";
    else if (m.tool == SE_TOOL_TEXT) det = m.text ?: @"";
    else if (m.tool == SE_TOOL_SHAPE || m.tool == SE_TOOL_SPOTLIGHT) det = se_shape_name(m.style.shape);
    else if (m.tool == SE_TOOL_REDACT) det = se_redact_name(m.style.redaction);
    if (det.length > 0) return [NSString stringWithFormat:@"%lu. %@ · %@", (unsigned long)(idx + 1), name, det];
    return [NSString stringWithFormat:@"%lu. %@", (unsigned long)(idx + 1), name];
}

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

// Under a popover's own controls. Live it is glass, placed from this hit; only a picture of the editor paints it.
static inline void se_draw_popup_surface(CGContextRef ctx, const SeState *st, CGRect r, SeHitList *hits) {
    se_hit_add(hits, r, SE_HIT_POPUP_SHELL, YES, NO);
    if (ctx && st->snapshotMode) hg_draw_sheet(ctx, r, HG_POP_R, st->dark);
}
static inline CGRect se_draw_popup_row(CGContextRef ctx, const SeState *st, CGRect r, int tag, BOOL on, BOOL enabled, SeHitList *hits) {
    se_hit_add(hits, r, tag, enabled, YES);
    if (ctx) hg_draw_control(ctx, r, HG_ROW_R, HG_QUIET, (HgTouch){ enabled && st->hoverTag == tag, 0.0, on }, st->dark);
    return r;
}
// Popovers hang from the toolbar, an even gap under its glass, `x` in from the left if there is room.
static inline CGRect se_popup_rect(CGSize bounds, SeLayout l, CGFloat x, CGFloat w, CGFloat h) {
    CGFloat y = l.panel.origin.y + SE_PAD + SE_TOOLS_H + 6.0;
    return CGRectMake(round(fmin(fmax(x, 6.0), fmax(bounds.width - w - 6.0, 6.0))), round(fmax(6.0, fmin(y, bounds.height - h - 6.0))), w, h);
}
static inline CGRect se_send_rect(CGSize bounds, SeLayout l, NSUInteger rows) {
    CGFloat w = fmin(SE_LIST_W, fmax(bounds.width - 2.0 * SE_PAD, 1.0)), h = SE_LIST_ROW_H * (1.0 + (rows > 0 ? rows : 1)) + 2.0 * HG_POP_PAD + 5.0;
    CGFloat most = bounds.height - (l.panel.origin.y + SE_PAD + SE_TOOLS_H + 12.0);
    return se_popup_rect(bounds, l, CGRectGetMaxX(l.panel) - SE_PAD - w, w, fmin(h, fmax(most, 2.0 * SE_LIST_ROW_H + 2.0 * HG_POP_PAD + 5.0)));
}
static inline CGRect se_send_input_rect(CGRect pop) { return CGRectMake(pop.origin.x + HG_POP_PAD + 32.0, pop.origin.y + HG_POP_PAD, pop.size.width - 2.0 * HG_POP_PAD - 42.0, SE_LIST_ROW_H); }

static inline CGRect se_comment_bubble_rect(CGSize bounds, SeLayout l, CGPoint anchor, BOOL expanded) {
    CGFloat px = l.panel.origin.x, py = l.panel.origin.y, pw = l.panel.size.width;
    CGFloat sw = bounds.width, sh = bounds.height;
    CGFloat w = fmin(SE_LIST_W, fmax(fmin(pw, sw) - 8.0, 1.0));
    CGFloat h = expanded ? (2.0 * SE_ROW_COMPACT + 20.0) : (SE_ROW_COMPACT + 16.0);
    CGFloat above = anchor.y - h - 10.0, below = anchor.y + 10.0;
    CGFloat top = (above >= py + l.image.origin.y || below + h > sh - 6.0) ? above : below;
    CGFloat left = fmin(fmax(anchor.x - w * 0.5, px + 6.0), fmax(px + pw - w - 6.0, px + 6.0));
    left = fmin(fmax(left, 6.0), fmax(sw - w - 6.0, 6.0));
    top = fmin(fmax(top, 6.0), fmax(sh - h - 6.0, 6.0));
    return CGRectMake(round(left), round(top), w, h);
}
static inline CGRect se_comment_input_rect(CGRect pop, BOOL expanded) { return CGRectMake(pop.origin.x + 14.0, pop.origin.y + 8.0, pop.size.width - (expanded ? 28.0 : 58.0), SE_ROW_COMPACT); }

static inline void se_draw_picker_popup(CGContextRef ctx, CGSize bounds, const SeState *st, NSArray<SeMark *> *marks, SeLayout l,
                                        SeHitList *hits, const CGRect triggers[SE_PK_COUNT], CGRect *outScrollRect) {
    SePickerKind pk = st->openPicker;
    if (pk < 0 || pk >= SE_PK_COUNT) return;
    SeTool at = se_active_tool(st, marks);
    SeStyle as = se_active_style(st, marks);
    BOOL dark = st->dark;
    int cnt = se_picker_choice_count(pk);
    if (pk == SE_PK_COLOR) {
        const uint32_t *arr = (at == SE_TOOL_HIGHLIGHT) ? SE_HIGHLIGHTERS : SE_PALETTE;
        CGFloat cell = 30.0, pad = 9.0, w = 5.0 * cell + 2.0 * pad, h = 2.0 * cell + 2.0 * pad + 18.0;
        CGRect pr = se_popup_rect(bounds, l, triggers[pk].origin.x - SE_PLATE_IN, w, h);
        se_draw_popup_surface(ctx, st, pr, hits);
        for (int i = 0; i < 10; i++) {
            CGRect cr = CGRectMake(pr.origin.x + pad + (i % 5) * cell, pr.origin.y + pad + (i / 5) * cell, cell, cell);
            int tag = SE_HIT_CHOICE_BASE + i;
            se_hit_add(hits, cr, tag, YES, YES);
            if (ctx) se_draw_swatch(ctx, CGPointMake(CGRectGetMidX(cr), CGRectGetMidY(cr)), arr[i], st->hoverTag == tag ? 21.0 : 19.0, arr[i] == as.color, dark);
        }
        if (ctx) hg_text(ctx, [NSString stringWithFormat:@"#%06X", as.color], HG_F_BADGE, pr.origin.x, CGRectGetMaxY(pr) - pad - 7.0, w, 0, hg_ink(dark, HG_INK_2));
        return;
    }
    CGFloat rowH = SE_ITEM_H, w = pk == SE_PK_FONT ? 132.0 : 200.0, contentH = cnt * rowH, visH = fmin(contentH, rowH * 9.5);
    visH = fmin(visH, fmax(rowH, bounds.height - (l.panel.origin.y + SE_PAD + SE_TOOLS_H + 12.0) - 2.0 * HG_POP_PAD));
    CGRect pr = se_popup_rect(bounds, l, triggers[pk].origin.x - SE_PLATE_IN, w, visH + 2.0 * HG_POP_PAD), clip = CGRectInset(pr, HG_POP_PAD, HG_POP_PAD);
    se_draw_popup_surface(ctx, st, pr, hits);
    if (outScrollRect && contentH > visH) *outScrollRect = clip;
    CGFloat scroll = fmin(fmax(st->popupScrollY, 0.0), fmax(contentH - visH, 0.0));
    if (ctx) { CGContextSaveGState(ctx); hg_clip(ctx, clip, HG_ROW_R); }
    for (int i = 0; i < cnt; i++) {
        CGRect r = CGRectMake(clip.origin.x, clip.origin.y + i * rowH - scroll, clip.size.width, rowH);
        if (CGRectGetMaxY(r) <= clip.origin.y || r.origin.y >= CGRectGetMaxY(clip)) continue;
        SeStyle cs = se_apply_picker_choice(pk, at, as, i);
        BOOL sel = NO; NSString *lbl = @"";
        if (pk == SE_PK_WIDTH || pk == SE_PK_FONT) { sel = as.size == cs.size; lbl = [NSString stringWithFormat:@"%u px", cs.size]; }
        else if (pk == SE_PK_SHAPE || pk == SE_PK_SPOTLIGHT) { sel = as.shape == cs.shape; lbl = se_shape_name(cs.shape); }
        else if (pk == SE_PK_MASK) { sel = as.redaction == cs.redaction; lbl = se_redact_name(cs.redaction); }
        else if (pk == SE_PK_TEXT) { sel = as.text == cs.text; lbl = se_text_style_name(cs.text); }
        else if (pk == SE_PK_OPACITY) { sel = as.opacity == cs.opacity; lbl = se_opacity_name(cs.opacity); }
        else if (pk == SE_PK_BACKGROUND) { sel = as.bgOpacity == cs.bgOpacity; lbl = se_opacity_name(cs.bgOpacity); }
        se_draw_popup_row(ctx, st, r, SE_HIT_CHOICE_BASE + i, NO, YES, hits);
        if (!ctx) continue;
        CGFloat mid = CGRectGetMidY(r), x = r.origin.x + 10.0, right = CGRectGetMaxX(r) - 10.0;
        if (pk != SE_PK_FONT) { se_draw_picker_sample(ctx, pk, CGPointMake(x + 13.0, mid), cs, dark); x += 36.0; }
        if (sel) se_draw_icon(ctx, SE_IC_CHECK, right - 5.0, mid, 11.0, hg_ink(dark, HG_INK));
        hg_text(ctx, lbl, pk == SE_PK_WIDTH || pk == SE_PK_FONT ? HG_F_CLOCK : HG_F_LEAD, x, mid, right - 16.0 - x, -1, hg_ink(dark, HG_INK));
        if (pk == SE_PK_OPACITY || pk == SE_PK_BACKGROUND)
            hg_text(ctx, [NSString stringWithFormat:@"%u%%", pk == SE_PK_OPACITY ? cs.opacity : cs.bgOpacity], HG_F_BADGE, x, mid, right - 18.0 - x, 1, hg_ink(dark, HG_INK_2));
    }
    if (ctx) CGContextRestoreGState(ctx);
}

static inline void se_draw_comment_popup(CGContextRef ctx, CGSize bounds, const SeState *st, NSArray<SeMark *> *marks, NSString *commentText,
                                         SeLayout l, SeHitList *hits, CGRect *outInput) {
    if (st->commentMarkIdx < 0 || (NSUInteger)st->commentMarkIdx >= marks.count) return;
    SeMark *m = marks[(NSUInteger)st->commentMarkIdx];
    if (m.points.count == 0) return;
    CGPoint t = m.points[0].pointValue;
    CGPoint anchor = CGPointMake(l.panel.origin.x + l.image.origin.x + (t.x - l.viewport.origin.x) * l.fit,
                                 l.panel.origin.y + l.image.origin.y + (t.y - l.viewport.origin.y) * l.fit);
    NSString *val = commentText ?: @"";
    BOOL dark = st->dark, hasVal = [[val stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]] length] > 0;
    BOOL expanded = hasVal || m.comment.length > 0;
    CGRect br = se_comment_bubble_rect(bounds, l, anchor, expanded), in = se_comment_input_rect(br, expanded);
    se_draw_popup_surface(ctx, st, br, hits);
    if (outInput) *outInput = in;
    if (ctx && st->snapshotMode) {
        if (val.length) hg_fill(ctx, CGRectMake(in.origin.x, in.origin.y + 5.0, fmin(hg_text_w(val, HG_F_LEAD), in.size.width), 18.0), 2.0, hg_rgba(HG_BLUE, 0.42));
        hg_text(ctx, val.length ? val : @"Add a comment…", HG_F_LEAD, in.origin.x, CGRectGetMidY(in), in.size.width, -1, hg_ink(dark, val.length ? HG_INK : HG_INK_3));
    }
    CGFloat y = expanded ? br.origin.y + 12.0 + SE_ROW_COMPACT : br.origin.y + 8.0;
    if (m.comment.length > 0) se_draw_chip(ctx, st, CGRectMake(br.origin.x + 8.0, y, hg_text_w(@"Delete", HG_F_BODY) + 22.0, SE_ROW_COMPACT), SE_HIT_COMMENT_DELETE, @"Delete", HG_QUIET, YES, hits);
    CGRect save = CGRectMake(CGRectGetMaxX(br) - 8.0 - SE_ROW_COMPACT, y, SE_ROW_COMPACT, SE_ROW_COMPACT);
    se_hit_add(hits, save, SE_HIT_COMMENT_SAVE, expanded, YES);
    if (!ctx) return;
    HgTouch at = { expanded && st->hoverTag == SE_HIT_COMMENT_SAVE, 0.0, 0.0 };
    hg_draw_control(ctx, save, SE_ROW_COMPACT * 0.5, hasVal ? HG_SOLID : HG_SOFT, at, dark);
    se_draw_icon(ctx, SE_IC_ARROW_UP, CGRectGetMidX(save), CGRectGetMidY(save), 13.0, hasVal ? hg_control_ink(HG_SOLID, at, NO, dark) : hg_ink(dark, HG_INK_3));
}

static inline void se_draw_more_popup(CGContextRef ctx, CGSize bounds, const SeState *st, NSArray<SeMark *> *marks, SeLayout l, SeHitList *hits, CGRect moreRect) {
    typedef struct { int tag; BOOL enabled; SeIconId icon; const char *label, *hint; } MoreItem;
    MoreItem items[12]; int n = 0;
    if (!l.showHistory) {
        items[n++] = (MoreItem){ SE_HIT_MORE_UNDO, st->canUndo, SE_IC_UNDO, "Undo", "⌘Z" };
        items[n++] = (MoreItem){ SE_HIT_MORE_REDO, st->canRedo, SE_IC_REDO, "Redo", "⇧⌘Z" };
    }
    items[n++] = (MoreItem){ SE_HIT_MORE_MARKS, marks.count > 0, SE_IC_LIST, NULL, "" };
    items[n++] = (MoreItem){ SE_HIT_MORE_DELETE, st->selectedIdx >= 0, SE_IC_TRASH, "Delete", "⌫" };
    items[n++] = (MoreItem){ SE_HIT_MORE_CLEAR, marks.count > 0 || st->hasCrop, SE_IC_RESET, "Reset All", "" };
    items[n++] = (MoreItem){ 0, NO, SE_IC_MORE, "", "" };
    items[n++] = (MoreItem){ SE_HIT_MORE_SAVE, YES, SE_IC_SAVE, "Save", "⌘S" };
    items[n++] = (MoreItem){ SE_HIT_MORE_PIN, YES, SE_IC_PIN, "Pin to Screen", "" };
    items[n++] = (MoreItem){ SE_HIT_MORE_REVEAL, YES, SE_IC_FOLDER, "Reveal in Finder", "" };
    items[n++] = (MoreItem){ SE_HIT_MORE_CLOSE, YES, SE_IC_CLOSE, "Close", "⌘W" };
    CGFloat h = 2.0 * HG_POP_PAD;
    for (int i = 0; i < n; i++) h += items[i].tag ? SE_ROW_COMPACT : 11.0;
    CGRect pr = se_popup_rect(bounds, l, CGRectGetMaxX(moreRect) + SE_PLATE_IN - SE_MORE_W, SE_MORE_W, h);
    se_draw_popup_surface(ctx, st, pr, hits);
    CGFloat y = pr.origin.y + HG_POP_PAD;
    for (int i = 0; i < n; i++) {
        if (!items[i].tag) {
            if (ctx) hg_fill(ctx, CGRectMake(pr.origin.x + 16.0, y + 5.0, SE_MORE_W - 32.0, 0.5), 0.0, hg_ink(st->dark, HG_HAIR + 0.04));
            y += 11.0; continue;
        }
        CGRect r = se_draw_popup_row(ctx, st, CGRectMake(pr.origin.x + HG_POP_PAD, y, SE_MORE_W - 2.0 * HG_POP_PAD, SE_ROW_COMPACT), items[i].tag, NO, items[i].enabled, hits);
        y += SE_ROW_COMPACT;
        if (!ctx) continue;
        CGFloat a = items[i].enabled ? 1.0 : HG_INK_3, mid = CGRectGetMidY(r), right = CGRectGetMaxX(r) - 10.0;
        NSString *label = items[i].label ? @(items[i].label) : [NSString stringWithFormat:@"Marks (%lu)", (unsigned long)marks.count];
        se_draw_icon(ctx, items[i].icon, r.origin.x + 18.0, mid, 12.5, hg_ink(st->dark, 0.88 * a));
        hg_text(ctx, label, HG_F_LEAD, r.origin.x + 34.0, mid, right - 44.0 - r.origin.x - 34.0, -1, hg_ink(st->dark, HG_INK * a));
        if (!items[i].label) se_draw_icon(ctx, SE_IC_CHEVRON_RIGHT, right - 3.0, mid, 10.0, hg_ink(st->dark, HG_INK_2 * a));
        hg_text(ctx, @(items[i].hint), HG_F_LEAD, right - 44.0, mid, 44.0, 1, hg_ink(st->dark, 0.5 * a));
    }
}

static inline void se_draw_marks_popup(CGContextRef ctx, CGSize bounds, const SeState *st, NSArray<SeMark *> *marks, SeLayout l, SeHitList *hits, CGRect moreRect, CGRect *outScrollRect) {
    NSUInteger cnt = marks.count;
    CGFloat w = fmin(SE_LIST_W, fmax(bounds.width - 12.0, 1.0)), rowH = SE_ROW_COMPACT, most = bounds.height - (l.panel.origin.y + SE_PAD + SE_TOOLS_H + 12.0);
    CGFloat h = fmin((cnt > 0 ? cnt : 1) * rowH + 2.0 * HG_POP_PAD, fmax(most, rowH + 2.0 * HG_POP_PAD));
    CGRect pr = se_popup_rect(bounds, l, CGRectGetMaxX(moreRect) + SE_PLATE_IN - w, w, h), clip = CGRectInset(pr, HG_POP_PAD, HG_POP_PAD);
    se_draw_popup_surface(ctx, st, pr, hits);
    if (cnt * rowH > clip.size.height && outScrollRect) *outScrollRect = clip;
    CGFloat scroll = fmin(fmax(st->popupScrollY, 0.0), fmax(cnt * rowH - clip.size.height, 0.0));
    if (cnt == 0 && ctx) hg_text(ctx, @"No marks", HG_F_LEAD, clip.origin.x, CGRectGetMidY(clip), clip.size.width, 0, hg_ink(st->dark, HG_INK_3));
    if (ctx) { CGContextSaveGState(ctx); hg_clip(ctx, clip, HG_ROW_R); }
    for (NSUInteger row = 0; row < cnt; row++) {
        NSUInteger i = cnt - 1 - row;
        CGRect all = CGRectMake(clip.origin.x, clip.origin.y + row * rowH - scroll, clip.size.width, rowH);
        if (CGRectGetMaxY(all) <= clip.origin.y || all.origin.y >= CGRectGetMaxY(clip)) continue;
        CGRect del = CGRectMake(CGRectGetMaxX(all) - rowH, all.origin.y, rowH, rowH);
        BOOL sel = st->selectedIdx == (NSInteger)i;
        se_draw_popup_row(ctx, st, CGRectMake(all.origin.x, all.origin.y, all.size.width - rowH - 2.0, rowH), SE_HIT_MARK_PICK_BASE + (int)i, sel, YES, hits);
        se_draw_popup_row(ctx, st, del, SE_HIT_MARK_DEL_BASE + (int)i, NO, YES, hits);
        if (!ctx) continue;
        CGFloat mid = CGRectGetMidY(all);
        se_draw_icon(ctx, (SeIconId)marks[i].tool, all.origin.x + 18.0, mid, 12.5, hg_ink(st->dark, 0.88));
        hg_text(ctx, se_mark_row_label(i, marks[i]), sel ? HG_F_BODY : HG_F_LEAD, all.origin.x + 34.0, mid, all.size.width - rowH - 46.0, -1, hg_ink(st->dark, HG_INK));
        se_draw_icon(ctx, SE_IC_TRASH, CGRectGetMidX(del), mid, 12.0, hg_ink(st->dark, st->hoverTag == SE_HIT_MARK_DEL_BASE + (int)i ? HG_INK : HG_INK_2));
    }
    if (ctx) CGContextRestoreGState(ctx);
}

static inline SeIconId se_send_icon(NSInteger act) {
    return act == SE_SEND_ACT_COPY ? SE_IC_COPY : act == SE_SEND_ACT_SAVE_AS ? SE_IC_SAVE : act == SE_SEND_ACT_PIN ? SE_IC_PIN : act == SE_SEND_ACT_REVEAL ? SE_IC_FOLDER : SE_IC_COMMENT;
}
static inline void se_draw_send_popup(CGContextRef ctx, CGSize bounds, const SeState *st, NSString *query, NSArray<SeSendRow *> *rows, SeLayout l, SeHitList *hits, CGRect *outInput) {
    CGRect pr = se_send_rect(bounds, l, rows.count), in = se_send_input_rect(pr);
    BOOL dark = st->dark;
    se_draw_popup_surface(ctx, st, pr, hits);
    if (outInput) *outInput = in;
    se_hit_add(hits, in, SE_HIT_SEND_INPUT, YES, NO);
    CGFloat x = pr.origin.x + HG_POP_PAD, y = CGRectGetMaxY(in) + 5.0, w = pr.size.width - 2.0 * HG_POP_PAD;
    if (ctx) {
        CGFloat mid = CGRectGetMidY(in);
        se_draw_icon(ctx, SE_IC_SEARCH, x + 18.0, mid, 12.5, hg_ink(dark, HG_INK_2));
        hg_fill(ctx, CGRectMake(pr.origin.x + 16.0, y - 2.5, pr.size.width - 32.0, 0.5), 0.0, hg_ink(dark, HG_HAIR + 0.04));
        if (st->snapshotMode) {
            hg_text(ctx, query.length ? query : @"Search actions…", HG_F_LEAD, in.origin.x, mid, in.size.width, -1, hg_ink(dark, query.length ? HG_INK : HG_INK_3));
            hg_fill(ctx, CGRectMake(in.origin.x + hg_text_w(query, HG_F_LEAD) + 1.0, mid - 8.0, 1.5, 16.0), 0.75, hg_rgba(HG_BLUE, 1.0));
        }
        if (rows.count == 0) hg_text(ctx, @"No results", HG_F_LEAD, x, y + SE_LIST_ROW_H * 0.5, w, 0, hg_ink(dark, HG_INK_3));
    }
    for (NSUInteger i = 0; i < rows.count; i++) {
        SeSendRow *row = rows[i];
        CGRect r = CGRectMake(x, y + SE_LIST_ROW_H * i, w, SE_LIST_ROW_H);
        if (CGRectGetMaxY(r) > CGRectGetMaxY(pr)) break;
        se_draw_popup_row(ctx, st, r, SE_HIT_SEND_ROW_BASE + (int)i, (NSInteger)i == st->sendSelected, YES, hits);
        if (!ctx) continue;
        CGFloat mid = CGRectGetMidY(r), fw = fmin(hg_text_w(row.folder, HG_F_LEAD), 120.0);
        se_draw_icon(ctx, se_send_icon(row.actionId), x + 18.0, mid, 12.5, hg_ink(dark, 0.88));
        hg_text(ctx, row.title, HG_F_BODY, x + 34.0, mid, w - 34.0 - 20.0 - fw, -1, hg_ink(dark, HG_INK));
        hg_text(ctx, row.folder, HG_F_LEAD, CGRectGetMaxX(r) - 10.0 - fw, mid, fw + 0.5, 1, hg_ink(dark, 0.5));
    }
}

static inline void se_draw_popups(CGContextRef ctx, CGSize bounds, const SeState *st, NSArray<SeMark *> *marks, NSString *commentText,
                                  NSString *sendQuery, NSArray<SeSendRow *> *sendRows, SeLayout l, SeHitList *hits,
                                  const CGRect triggers[SE_PK_COUNT], CGRect moreRect, CGRect *outCommentInput, CGRect *outSendInput, CGRect *outScrollRect) {
    if (outCommentInput) *outCommentInput = CGRectZero;
    if (outSendInput) *outSendInput = CGRectZero;
    if (outScrollRect) *outScrollRect = CGRectZero;
    switch (st->popup) {
        case SE_POPUP_NONE: break;
        case SE_POPUP_PICKER: se_draw_picker_popup(ctx, bounds, st, marks, l, hits, triggers, outScrollRect); break;
        case SE_POPUP_COMMENT: se_draw_comment_popup(ctx, bounds, st, marks, commentText, l, hits, outCommentInput); break;
        case SE_POPUP_MORE: se_draw_more_popup(ctx, bounds, st, marks, l, hits, moreRect); break;
        case SE_POPUP_MARKS: se_draw_marks_popup(ctx, bounds, st, marks, l, hits, moreRect, outScrollRect); break;
        case SE_POPUP_SEND: se_draw_send_popup(ctx, bounds, st, sendQuery, sendRows, l, hits, outSendInput); break;
    }
}

static inline NSArray<SeSendRow *> *se_filter_send_rows(NSArray<SeSendRow *> *fixture, NSString *query) {
    NSArray<SeSendRow *> *all = fixture ?: @[
        [SeSendRow row:@"Copy Image" folder:@"⌘C" action:SE_SEND_ACT_COPY],
        [SeSendRow row:@"Save As…" folder:@"⇧⌘S" action:SE_SEND_ACT_SAVE_AS],
        [SeSendRow row:@"Pin to Screen" folder:@"" action:SE_SEND_ACT_PIN],
        [SeSendRow row:@"Reveal in Finder" folder:@"" action:SE_SEND_ACT_REVEAL],
    ];
    NSString *q = [[query ?: @"" stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]] lowercaseString];
    if (!q.length) return all;
    NSMutableArray *out = [NSMutableArray array];
    for (SeSendRow *r in all) if ([r.title.lowercaseString containsString:q] || [r.folder.lowercaseString containsString:q]) [out addObject:r];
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
            if (win && bar) { p[0]=222; p[1]=222; p[2]=226; p[3]=255; }
            else if (win) { p[0]=250; p[1]=250; p[2]=250; p[3]=255; }
            else { p[0]=(uint8_t)(40 + (60 * x) / w); p[1]=g; p[2]=180; p[3]=255; }
        }
    }
    CGImageRef img = se_create_rgba_image(rgba, w, h); free(rgba); return img;
}
static inline SeMark *se_snap_txt(CGFloat x, CGFloat y, NSString *s, SeStyle st) {
    SeMark *m = [SeMark markWithTool:SE_TOOL_TEXT at:CGPointMake(x, y) style:st]; m.text = s; return m;
}
static inline void se_snap_populate(NSString *sc, SeState *st, NSMutableArray<SeMark *> *marks,
                                    NSString **outComment, NSString **outQuery, NSArray<SeSendRow *> **outRows) {
    if ([sc isEqualToString:@"styles"]) {
        for (int i = 0; i <= SE_TS_PILL; i++) { SeStyle s = se_style_text(); s.color = SE_PALETTE[1 + (i % 8)]; s.text = (SeTextStyle)i; [marks addObject:se_snap_txt(250, 200 + i * 82, se_text_style_name(s.text), s)]; }
        for (int i = 0; i < 3; i++) { SeStyle s = se_style_default(); s.color = SE_PALETTE[3 + i * 2]; s.shape = (SeShape)i; s.size = 6; [marks addObject:[SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(680, 260 + i * 160) to:CGPointMake(920, 370 + i * 160) style:s]]; }
        for (int i = 0; i < 4; i++) { SeStyle s = se_style_default(); s.redaction = (SeRedactMode)i; s.strength = 40; [marks addObject:[SeMark markWithTool:SE_TOOL_REDACT from:CGPointMake(130 + i * 240, 770) to:CGPointMake(320 + i * 240, 860) style:s]]; }
        st->tool = SE_TOOL_TEXT; st->canUndo = YES;
    } else if ([sc isEqualToString:@"crop"]) {
        st->hasCrop = YES; st->crop = CGRectMake(220, 160, 760, 480); st->tool = SE_TOOL_CROP;
    } else if ([sc isEqualToString:@"spotlight"]) {
        SeStyle rnd = se_style_default(), ell = se_style_default(), blu = se_style_highlight();
        rnd.shape = SE_SHAPE_ROUNDED; ell.shape = SE_SHAPE_ELLIPSE; blu.color = SE_HIGHLIGHTERS[5];
        [marks addObjectsFromArray:@[
            [SeMark markWithTool:SE_TOOL_HIGHLIGHT from:CGPointMake(280, 340) to:CGPointMake(640, 400) style:se_style_highlight()],
            [SeMark markWithTool:SE_TOOL_HIGHLIGHT from:CGPointMake(290, 430) to:CGPointMake(760, 472) style:blu],
            [SeMark markWithTool:SE_TOOL_SPOTLIGHT from:CGPointMake(230, 180) to:CGPointMake(780, 520) style:rnd],
            [SeMark markWithTool:SE_TOOL_SPOTLIGHT from:CGPointMake(820, 560) to:CGPointMake(1090, 720) style:ell],
            se_snap_txt(300, 245, @"Focus", se_style_text()),
        ]];
        st->dim = 40; st->tool = SE_TOOL_SPOTLIGHT; st->canUndo = YES;
    } else if ([sc isEqualToString:@"comments"]) {
        SeMark *a1 = [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(520, 300) to:CGPointMake(300, 620) style:se_style_default()]; a1.comment = @"Align with the label";
        SeMark *a2 = [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(760, 300) to:CGPointMake(900, 540) style:se_style_default()]; a2.comment = @"Too tight";
        [marks addObjectsFromArray:@[ se_snap_txt(250, 210, @"Check spacing", se_style_text()), a1, a2, [SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(660, 560) to:CGPointMake(880, 680) style:se_style_default()] ]];
        st->tool = SE_TOOL_ARROW; st->popup = SE_POPUP_COMMENT; st->commentMarkIdx = 1; st->selectedIdx = 1;
        *outComment = @"Align with the label";
    } else if ([sc isEqualToString:@"marks"]) {
        SeMark *arr = [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(330, 250) to:CGPointMake(760, 500) style:se_style_default()]; arr.comment = @"Move this up";
        SeStyle bs = se_style_default(); bs.color = SE_PALETTE[6]; bs.shape = SE_SHAPE_ROUNDED; bs.size = 6;
        [marks addObjectsFromArray:@[
            [SeMark markWithTool:SE_TOOL_HIGHLIGHT from:CGPointMake(270, 300) to:CGPointMake(620, 360) style:se_style_highlight()],
            arr, se_snap_txt(690, 560, @"Note", se_style_text()),
            [SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(240, 450) to:CGPointMake(500, 620) style:bs],
            [SeMark markWithTool:SE_TOOL_REDACT from:CGPointMake(820, 590) to:CGPointMake(1060, 680) style:se_style_default()],
        ]];
        st->tool = SE_TOOL_SELECT; st->selectedIdx = 3; st->popup = SE_POPUP_MARKS;
    } else if ([sc isEqualToString:@"narrow"]) {
        SeMark *arr = [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(220, 240) to:CGPointMake(720, 470) style:se_style_default()]; arr.comment = @"Too wide";
        [marks addObjectsFromArray:@[
            [SeMark markWithTool:SE_TOOL_HIGHLIGHT from:CGPointMake(280, 300) to:CGPointMake(620, 360) style:se_style_highlight()],
            arr, se_snap_txt(420, 520, @"Narrow", se_style_text()),
        ]];
        st->tool = SE_TOOL_HIGHLIGHT; st->canUndo = YES;
    } else if ([sc isEqualToString:@"send"]) {
        [marks addObjectsFromArray:@[
            [SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(300, 260) to:CGPointMake(760, 520) style:se_style_default()],
            [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(1080, 770) to:CGPointMake(790, 540) style:se_style_default()],
            se_snap_txt(1096, 750, @"Too tight", se_style_text()),
            [SeMark markWithTool:SE_TOOL_REDACT from:CGPointMake(380, 590) to:CGPointMake(700, 650) style:se_style_default()],
        ]];
        st->hasCrop = YES; st->crop = CGRectMake(160, 120, 1180, 720); st->tool = SE_TOOL_ARROW; st->canUndo = YES;
        st->popup = SE_POPUP_SEND; st->sendSelected = 0; *outQuery = @"hex";
        *outRows = @[ [SeSendRow row:@"Hex editor" folder:@"hex" action:SE_SEND_ACT_SESSION], [SeSendRow row:@"Fix the picker crosshair" folder:@"hex" action:SE_SEND_ACT_SESSION] ];
    }
}
#endif
#endif // HEX_SHOT_EDITOR_POPUPS_H