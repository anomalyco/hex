// Screenshot Editor v4: left-docked Marks sidebar (reverse z-order, comments, delete).
#ifndef HEX_SHOT_EDITOR_SIDEBAR_H
#define HEX_SHOT_EDITOR_SIDEBAR_H

#import "shot_editor_bottom.h"

static inline CGRect se_plate_view_rect(const SeLayout *L, int which) {
    if (!L || which < 0 || which >= SE_PLATE_COUNT || CGRectIsEmpty(L->plate[which])) return CGRectZero;
    return CGRectOffset(L->plate[which], L->panel.origin.x, L->panel.origin.y);
}

static inline NSString *se_first_line_trimmed(NSString *s) {
    if (!s.length) return @"";
    NSRange nl = [s rangeOfCharacterFromSet:[NSCharacterSet newlineCharacterSet]];
    NSString *line = (nl.location != NSNotFound) ? [s substringToIndex:nl.location] : s;
    return [line stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
}

static inline NSString *se_mark_row_title(NSUInteger idx, SeMark *m, CGFloat shotScale) {
    NSString *name = @"";
    NSString *det = @"";
    if (m.isImage) {
        CGFloat sc = se_clamp_dpi_scale(shotScale);
        CGRect b = [m boundsWithScale:sc];
        long w = lround(b.size.width / sc);
        long h = lround(b.size.height / sc);
        name = @"Image layer";
        det = [NSString stringWithFormat:@"%ld\u00d7%ld", w, h];
    } else if (m.tool == SE_TOOL_ARROW) {
        name = @"Arrow";
        if (m.style.arrowKind != SE_ARROW_STRAIGHT) det = se_arrow_kind_name(m.style.arrowKind);
    } else if (m.tool == SE_TOOL_SHAPE) {
        name = @"Shape";
        det = se_shape_name(m.style.shape);
    } else if (m.tool == SE_TOOL_REDACT) {
        name = @"Redact";
        det = se_redact_name(m.style.redaction);
    } else if (m.tool == SE_TOOL_SPOTLIGHT) {
        name = @"Spotlight";
        det = se_shape_name(m.style.shape);
    } else if (m.tool == SE_TOOL_TEXT) {
        name = @"Text";
        det = se_first_line_trimmed(m.text);
    } else {
        name = se_tool_name(m.tool);
    }
    if (det.length > 0) {
        return [NSString stringWithFormat:@"%lu. %@ \u00b7 %@", (unsigned long)(idx + 1), name, det];
    }
    return [NSString stringWithFormat:@"%lu. %@", (unsigned long)(idx + 1), name];
}

static inline SeIconId se_mark_row_icon(SeMark *m) {
    if (m.isImage) return SE_IC_IMAGE;
    if (m.tool == SE_TOOL_ARROW) {
        if (m.style.arrowKind == SE_ARROW_CURVED) return SE_IC_ARROW_CURVED;
        if (m.style.arrowKind == SE_ARROW_ELBOW) return SE_IC_ARROW_ELBOW;
        return SE_IC_ARROW;
    }
    if (m.tool >= 0 && m.tool < SE_TOOL_COUNT) return (SeIconId)m.tool;
    return SE_IC_SELECT;
}

static inline BOOL se_mark_has_color_dot(SeMark *m) {
    if (m.isImage) return NO;
    switch (m.tool) {
        case SE_TOOL_PEN:
        case SE_TOOL_LINE:
        case SE_TOOL_ARROW:
        case SE_TOOL_SHAPE:
        case SE_TOOL_HIGHLIGHT:
        case SE_TOOL_TEXT:
            return YES;
        default:
            return NO;
    }
}

static inline void se_draw_sidebar(CGContextRef ctx, const SeLayout *L, const SeState *st,
                                   NSArray<SeMark *> *marks, SeHitList *hits,
                                   CGRect *outScrollR, CGFloat *outMaxScrollY, BOOL drawBg) {
    if (outScrollR) *outScrollR = CGRectZero;
    if (outMaxScrollY) *outMaxScrollY = 0.0;
    if (!L || !st || !st->sidebarOpen || CGRectIsEmpty(L->plate[SE_PLATE_SIDEBAR])) return;

    CGRect sr = se_plate_view_rect(L, SE_PLATE_SIDEBAR);
    BOOL dark = st->dark;
    if (ctx && drawBg) hg_draw_sheet(ctx, sr, HG_POP_R, dark);
    se_hit_add(hits, sr, SE_HIT_SIDEBAR_SHELL, YES, NO);

    // Header (38 pt): "Marks" + tabular count + trailing 24x24 circular close button + 0.5 pt hairline.
    CGFloat headH = fmin(SE_SIDEBAR_HEAD_H, sr.size.height);
    CGFloat headMid = sr.origin.y + headH * 0.5;
    CGRect closeR = CGRectMake(CGRectGetMaxX(sr) - 7.0 - 24.0, round(headMid - 12.0), 24.0, 24.0);
    se_hit_add(hits, closeR, SE_HIT_SIDEBAR_CLOSE, YES, YES);

    if (ctx) {
        CGFloat lx = sr.origin.x + 14.0;
        CGFloat titleW = hg_text_w(@"Marks", HG_F_BODY);
        CGFloat avail = fmax(closeR.origin.x - 6.0 - lx, 0.0);
        hg_text(ctx, @"Marks", HG_F_BODY, lx, headMid, fmin(titleW + 1.0, avail), -1, hg_ink(dark, HG_INK));
        NSString *cntStr = [NSString stringWithFormat:@"%lu", (unsigned long)marks.count];
        CGFloat cx = lx + titleW + 6.0;
        if (cx < closeR.origin.x - 8.0) {
            hg_text(ctx, cntStr, HG_F_BADGE, cx, headMid, closeR.origin.x - 6.0 - cx, -1, hg_ink(dark, 0.50));
        }
        HgTouch ct = { st->hoverTag == SE_HIT_SIDEBAR_CLOSE ? 1.0 : 0.0, 0.0, 0.0 };
        hg_draw_control(ctx, closeR, 12.0, HG_QUIET, ct, dark);
        se_draw_icon(ctx, SE_IC_CLOSE, CGRectGetMidX(closeR), CGRectGetMidY(closeR), 10.5,
                     hg_control_ink(HG_QUIET, ct, YES, dark));
        CGFloat hairW = fmax(sr.size.width - 20.0, 0.0);
        if (hairW > 0.0) {
            hg_fill(ctx, CGRectMake(sr.origin.x + 10.0, sr.origin.y + headH - 0.5, hairW, 0.5),
                    0.0, hg_ink(dark, HG_HAIR));
        }
    }

    // Body (clipped to scrollR, 6 pt padding).
    CGFloat pad = HG_POP_PAD;
    CGRect scrollR = CGRectMake(sr.origin.x + pad, sr.origin.y + headH + pad,
                                fmax(sr.size.width - 2.0 * pad, 0.0),
                                fmax(sr.size.height - headH - 2.0 * pad, 0.0));
    if (CGRectIsEmpty(scrollR)) return;
    if (outScrollR) *outScrollR = scrollR;

    NSUInteger cnt = marks.count;
    if (cnt == 0) {
        if (ctx) {
            hg_text(ctx, @"No marks", HG_F_LEAD, scrollR.origin.x, CGRectGetMidY(scrollR),
                    scrollR.size.width, 0, hg_ink(dark, HG_INK_3));
        }
        return;
    }

    CGFloat totalH = 0.0;
    for (NSUInteger row = 0; row < cnt; row++) {
        SeMark *m = marks[cnt - 1 - row];
        totalH += (m.comment.length > 0) ? 40.0 : 30.0;
    }
    CGFloat maxScroll = fmax(0.0, totalH - scrollR.size.height);
    if (outMaxScrollY) *outMaxScrollY = maxScroll;
    CGFloat scroll = fmin(fmax(st->sidebarScrollY, 0.0), maxScroll);
    CGFloat shotScale = L->scale > 0.0 ? L->scale : st->shotScale;

    if (ctx) {
        CGContextSaveGState(ctx);
        hg_clip(ctx, scrollR, HG_ROW_R);
    }

    CGFloat yOff = 0.0;
    for (NSUInteger row = 0; row < cnt; row++) {
        NSUInteger i = cnt - 1 - row;
        SeMark *m = marks[i];
        BOOL hasComment = m.comment.length > 0;
        CGFloat rowH = hasComment ? 40.0 : 30.0;
        CGRect r = CGRectMake(scrollR.origin.x, scrollR.origin.y + yOff - scroll, scrollR.size.width, rowH);
        yOff += rowH;

        CGRect vis = CGRectIntersection(r, scrollR);
        if (CGRectIsEmpty(vis)) continue;

        CGRect delR = CGRectMake(CGRectGetMaxX(r) - 4.0 - 24.0, round(CGRectGetMidY(r) - 12.0), 24.0, 24.0);
        int pickTag = SE_HIT_MARK_PICK_BASE + (int)i;
        int delTag = SE_HIT_MARK_DEL_BASE + (int)i;
        if (i < (NSUInteger)SE_MAX_MARKS) {
            se_hit_add(hits, vis, pickTag, YES, YES);
            CGRect delVis = CGRectIntersection(delR, scrollR);
            if (!CGRectIsEmpty(delVis)) se_hit_add(hits, delVis, delTag, YES, YES);
        }
        if (!ctx) continue;

        BOOL sel = (st->selectedIdx == (NSInteger)i);
        BOOL delHov = (st->hoverTag == delTag);
        BOOL rowHov = (st->hoverTag == pickTag || delHov);
        hg_draw_control(ctx, r, HG_ROW_R, HG_QUIET,
                        (HgTouch){ rowHov ? 1.0 : 0.0, 0.0, sel ? 1.0 : 0.0 }, dark);

        CGFloat icX = r.origin.x + 15.0;
        CGFloat icY = hasComment ? (r.origin.y + 13.5) : CGRectGetMidY(r);
        se_draw_icon(ctx, se_mark_row_icon(m), icX, icY, 12.5, hg_ink(dark, sel ? HG_INK : HG_INK_2));
        if (se_mark_has_color_dot(m)) {
            CGRect dot = CGRectMake(icX + 3.5, icY + 2.5, 5.0, 5.0);
            hg_fill(ctx, dot, 2.5, hg_rgba(m.style.color, 1.0));
            hg_stroke(ctx, dot, 2.5, 0.5, hg_ink(dark, 0.28));
        }

        CGFloat tx = r.origin.x + 30.0;
        CGFloat tw = fmax(delR.origin.x - 4.0 - tx, 0.0);
        NSString *title = se_mark_row_title(i, m, shotScale);
        if (hasComment) {
            hg_text(ctx, title, sel ? HG_F_BODY : HG_F_LEAD, tx, r.origin.y + 13.5, tw, -1, hg_ink(dark, HG_INK));
            NSString *preview = se_first_line_trimmed(m.comment);
            hg_text(ctx, preview, HG_F_SMALL, tx, r.origin.y + 28.0, tw, -1, hg_ink(dark, HG_INK_2));
        } else {
            hg_text(ctx, title, sel ? HG_F_BODY : HG_F_LEAD, tx, CGRectGetMidY(r), tw, -1, hg_ink(dark, HG_INK));
        }

        if (delHov) {
            hg_draw_control(ctx, delR, 12.0, HG_QUIET, (HgTouch){ 1.0, 0.0, 0.0 }, dark);
        }
        se_draw_icon(ctx, SE_IC_TRASH, CGRectGetMidX(delR), CGRectGetMidY(delR), 11.5,
                     hg_ink(dark, delHov ? HG_INK : HG_INK_2));
    }

    if (ctx) CGContextRestoreGState(ctx);
}

#endif // HEX_SHOT_EDITOR_SIDEBAR_H
