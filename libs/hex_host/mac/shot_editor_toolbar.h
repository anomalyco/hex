// Screenshot Editor v4: icons, tool option pickers, top-bar layout & drawing, and the solid Copy pill.
// Each group is its own piece of glass (shot_editor_glass.h); Copy is the one solid button.
#ifndef HEX_SHOT_EDITOR_TOOLBAR_H
#define HEX_SHOT_EDITOR_TOOLBAR_H

#import "hex_glass_kit.h"
#import "shot_editor_render.h"

// ---- Symbols. Shapes, arrows/caps, and the OpenCode mark are drawn as vectors; everything else is SF Symbols ----
static inline NSString *se_symbol(SeIconId ic) {
    switch (ic) {
        case SE_IC_SELECT: return @"cursorarrow";
        case SE_IC_PEN: return @"scribble.variable";
        case SE_IC_LINE: return @"line.diagonal";
        case SE_IC_ARROW: return @"arrow.up.right";
        case SE_IC_BOX: return @"rectangle";
        case SE_IC_HIGHLIGHT: return @"highlighter";
        case SE_IC_SPOTLIGHT: return @"flashlight.on.fill";
        case SE_IC_REDACT: return @"text.redaction";
        case SE_IC_TEXT: return @"textformat";
        case SE_IC_CROP: return @"crop";
        case SE_IC_UNDO: return @"arrow.uturn.backward";
        case SE_IC_REDO: return @"arrow.uturn.forward";
        case SE_IC_SEND: return @"square.and.arrow.up";
        case SE_IC_SAVE: return @"square.and.arrow.down";
        case SE_IC_COPY: return @"doc.on.doc";
        case SE_IC_MORE: return @"ellipsis";
        case SE_IC_CHEVRON_DOWN: return @"chevron.down";
        case SE_IC_CHEVRON_RIGHT: return @"chevron.right";
        case SE_IC_CHECK: return @"checkmark";
        case SE_IC_TRASH: return @"trash";
        case SE_IC_RESET: return @"arrow.counterclockwise";
        case SE_IC_LIST: return @"list.bullet";
        case SE_IC_PIN: return @"pin";
        case SE_IC_FOLDER: return @"folder";
        case SE_IC_CLOSE: return @"xmark";
        case SE_IC_SEARCH: return @"magnifyingglass";
        case SE_IC_COMMENT: return @"text.bubble";
        case SE_IC_ARROW_UP: return @"arrow.up";
        case SE_IC_MK_PIXELATE: return @"mosaic.fill|checkerboard.rectangle";
        case SE_IC_MK_SECURE: return @"lock.fill";
        case SE_IC_MK_SMOOTH: return @"drop.fill";
        case SE_IC_MK_BLACK: return @"rectangle.fill";
        case SE_IC_SIDEBAR_LEFT: return @"sidebar.left";
        case SE_IC_HELP: return @"questionmark.circle";
        case SE_IC_MIC: return @"mic";
        case SE_IC_IMAGE: return @"photo";
        default: return nil;
    }
}

// Canonical 24x24 OpenCode provider mark (opencode_provider):
//   M15.6 17.4H8.4V10.2h7.2Z (fill-opacity 0.4)
//   M15.6 6.6H8.4V17.4h7.2ZM19.2 21H4.8V3H19.2Z (even-odd / opposite winding)
static inline void se_draw_opencode_icon(CGContextRef ctx, CGFloat cx, CGFloat cy, CGFloat side, NSColor *c) {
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

static inline void se_draw_icon(CGContextRef ctx, SeIconId ic, CGFloat cx, CGFloat cy, CGFloat pt, NSColor *c) {
    NSString *name = se_symbol(ic);
    if (name) {
        NSFontWeight wt = (ic == SE_IC_CHECK || ic == SE_IC_ARROW_UP) ? NSFontWeightSemibold : NSFontWeightMedium;
        hg_draw_symbol(ctx, name, pt, wt, cx, cy, c);
        return;
    }
    if (ic == SE_IC_OPENCODE) {
        se_draw_opencode_icon(ctx, cx, cy, round(pt * 1.2), c);
        return;
    }
    CGFloat w = round(pt * 1.3), h = round(pt);
    CGRect r = CGRectMake(cx - w * 0.5, cy - h * 0.5, w, h);
    if (ic >= SE_IC_ARROW_STRAIGHT && ic <= SE_IC_CAP_DOT_E) {
        se_draw_arrow_icon(ctx, ic, r, c);
        return;
    }
    CGFloat lw = 1.5;
    BOOL solid = ic == SE_IC_SH_RECT_F || ic == SE_IC_SH_ROUND_F || ic == SE_IC_SH_OVAL_F;
    BOOL oval = ic == SE_IC_SH_OVAL || ic == SE_IC_SH_OVAL_F;
    CGFloat rad = (ic == SE_IC_SH_ROUND || ic == SE_IC_SH_ROUND_F) ? 4.0 : 0.0;
    if (oval) {
        CGContextSetFillColorWithColor(ctx, c.CGColor);
        CGContextSetStrokeColorWithColor(ctx, c.CGColor);
        CGContextSetLineWidth(ctx, lw);
        if (solid) CGContextFillEllipseInRect(ctx, r);
        else CGContextStrokeEllipseInRect(ctx, CGRectInset(r, lw * 0.5, lw * 0.5));
    } else if (solid) {
        hg_fill(ctx, r, rad, c);
    } else {
        hg_stroke(ctx, r, rad, lw, c);
    }
}

static inline SeIconId se_shape_icon_id(SeShape sh, BOOL filled) {
    if (sh == SE_SHAPE_ROUNDED) return filled ? SE_IC_SH_ROUND_F : SE_IC_SH_ROUND;
    if (sh == SE_SHAPE_ELLIPSE) return filled ? SE_IC_SH_OVAL_F : SE_IC_SH_OVAL;
    return filled ? SE_IC_SH_RECT_F : SE_IC_SH_RECT;
}
static inline SeIconId se_mask_icon_id(SeRedactMode m) {
    if (m == SE_REDACT_PIXELATE) return SE_IC_MK_PIXELATE;
    if (m == SE_REDACT_SECURE) return SE_IC_MK_SECURE;
    if (m == SE_REDACT_SMOOTH) return SE_IC_MK_SMOOTH;
    return SE_IC_MK_BLACK;
}
static inline SeIconId se_arrow_icon_id(SeArrowKind k) {
    if (k == SE_ARROW_CURVED) return SE_IC_ARROW_CURVED;
    if (k == SE_ARROW_ELBOW) return SE_IC_ARROW_ELBOW;
    return SE_IC_ARROW_STRAIGHT;
}

// ---- What each tool can be set to, and how wide that is ----
static inline int se_pickers_for(SeTool tool, SeStyle st, SePickerKind out[4]) {
    switch (tool) {
        case SE_TOOL_PEN:
        case SE_TOOL_LINE:
            out[0] = SE_PK_COLOR; out[1] = SE_PK_WIDTH; return 2;
        case SE_TOOL_ARROW:
            out[0] = SE_PK_COLOR; out[1] = SE_PK_WIDTH; out[2] = SE_PK_ARROW; return 3;
        case SE_TOOL_SHAPE:
            out[0] = SE_PK_COLOR; out[1] = SE_PK_WIDTH; out[2] = SE_PK_SHAPE; return 3;
        case SE_TOOL_HIGHLIGHT:
            out[0] = SE_PK_COLOR; out[1] = SE_PK_OPACITY; return 2;
        case SE_TOOL_SPOTLIGHT:
            out[0] = SE_PK_SPOTLIGHT; return 1;
        case SE_TOOL_REDACT:
            out[0] = SE_PK_MASK; return 1;
        case SE_TOOL_TEXT:
            out[0] = SE_PK_COLOR; out[1] = SE_PK_FONT; out[2] = SE_PK_TEXT;
            if (se_text_is_backed(st.text)) { out[3] = SE_PK_BACKGROUND; return 4; }
            return 3;
        default:
            return 0;
    }
}

static const CGFloat SE_SLOT_IN = 8.0, SE_CHEV_W = 8.0;
static inline CGFloat se_sample_w(SePickerKind pk) {
    if (pk == SE_PK_FONT) return 0.0;
    if (pk == SE_PK_TEXT) return 28.0;
    return (pk == SE_PK_WIDTH || pk == SE_PK_OPACITY || pk == SE_PK_BACKGROUND) ? 24.0 : 18.0;
}
// A round swatch sits on the centre of its capsule's end cap; wider samples keep the slot's own inset.
static inline CGFloat se_sample_in(SePickerKind pk) {
    return pk == SE_PK_COLOR ? (SE_ITEM_H - se_sample_w(pk)) * 0.5 : SE_SLOT_IN;
}
static inline CGFloat se_picker_w(SePickerKind pk) {
    CGFloat w = se_sample_in(pk) + se_sample_w(pk) + 6.0 + SE_CHEV_W + SE_SLOT_IN;
    if (pk == SE_PK_WIDTH) w += 6.0 + hg_text_w(@"24 px", HG_F_CLOCK);
    if (pk == SE_PK_FONT) w += 2.0 + hg_text_w(@"144 px", HG_F_CLOCK);
    return w;
}
static inline BOOL se_picker_has_slider(SePickerKind pk, SeStyle st) {
    return pk == SE_PK_SPOTLIGHT || (pk == SE_PK_MASK && st.redaction != SE_REDACT_BLACK);
}
static inline CGFloat se_slider_value_w(BOOL dim) { return hg_text_w(dim ? @"95%" : @"100", HG_F_CLOCK); }
static inline CGFloat se_slider_ideal_w(BOOL dim) { return SE_SLIDER_W + 8.0 + se_slider_value_w(dim) + 8.0; }
static inline CGFloat se_chip_w(NSString *label) { return hg_text_w(label, HG_F_BODY) + 28.0; }

static inline CGFloat se_options_w_for(SeTool tool, SeStyle st) {
    if (tool == SE_TOOL_CROP) return se_chip_w(@"Reset") + SE_OPT_GAP + se_chip_w(@"Done");
    SePickerKind pks[4];
    int n = se_pickers_for(tool, st, pks);
    if (n == 0) return 0.0;
    CGFloat w = 0.0;
    for (int i = 0; i < n; i++) w += se_picker_w(pks[i]) + (i > 0 ? SE_OPT_GAP : 0.0);
    if (tool == SE_TOOL_ARROW || tool == SE_TOOL_SHAPE) w += SE_OPT_GAP + SE_ITEM_H;
    for (int i = 0; i < n; i++) {
        if (se_picker_has_slider(pks[i], st)) {
            w += SE_OPT_GAP + se_slider_ideal_w(pks[i] == SE_PK_SPOTLIGHT);
            break;
        }
    }
    return w;
}
static inline CGFloat se_max_options_w(void) {
    SeStyle def = se_style_default(), txt = se_style_text(), pill = txt, red = def;
    pill.text = SE_TS_PILL;
    red.redaction = SE_REDACT_PIXELATE;
    CGFloat m = se_options_w_for(SE_TOOL_CROP, def);
    for (int t = 0; t < SE_TOOL_COUNT; t++) {
        m = fmax(m, se_options_w_for((SeTool)t, def));
        m = fmax(m, se_options_w_for((SeTool)t, txt));
        m = fmax(m, se_options_w_for((SeTool)t, pill));
    }
    return fmax(m, se_options_w_for(SE_TOOL_REDACT, red));
}

// ---- Plate geometry helpers (layout rects are panel-local; se_plate_at converts to view space) ----
static inline CGFloat se_plate_w(CGFloat inner) { return inner + 2.0 * SE_PLATE_IN; }
static inline CGFloat se_plate_radius(int plateIdx) {
    return plateIdx == SE_PLATE_SIDEBAR ? HG_POP_R : SE_TOOLS_H * 0.5;
}
static inline CGRect se_plate_at(SeLayout l, int which) {
    if (which < 0 || which >= SE_PLATE_COUNT || CGRectIsEmpty(l.plate[which])) return CGRectZero;
    return CGRectOffset(l.plate[which], l.panel.origin.x, l.panel.origin.y);
}
static inline CGFloat se_copy_w(void) {
    return hg_text_w(@"Copied", HG_F_STRONG) + 21.0 + 30.0; // fixed width for Copy / Copied
}
static inline CGFloat se_save_w(void) {
    return se_plate_w(fmax(se_chip_w(@"Save"), hg_text_w(@"Saved", HG_F_BODY) + 20.0)); // fixed width for Save / Saved
}
static inline CGFloat se_marks_btn_w(NSUInteger markCount, BOOL compact) {
    if (markCount == 0 || compact) return SE_TOOLS_H;
    NSString *cnt = [NSString stringWithFormat:@"%lu", (unsigned long)markCount];
    return fmax(58.0, se_plate_w(8.0 + 14.0 + 5.0 + hg_text_w(cnt, HG_F_BADGE) + 9.0));
}
static inline CGFloat se_top_row_need(CGFloat marksW, CGFloat saveW, CGFloat copyW, CGFloat gap) {
    CGFloat left = SE_TOOLS_H + gap + marksW + gap + SE_TOOLS_W;
    CGFloat right = saveW + gap + copyW + gap + SE_TOOLS_H;
    return left + gap + right;
}

// Responsive collapse order on row 1: compactCopy -> compactMarks -> compactSave -> topGap = 4.
// Options wrap to row 2 using the tool-invariant se_max_options_w() budget so switching tools never jumps.
static inline void se_layout_top_bar(SeLayout *l, CGFloat pw, NSUInteger markCount, CGFloat optW, CGFloat budgetOpt) {
    CGFloat avail = fmax(pw - 2.0 * SE_PAD, 0.0);
    CGFloat fullCopy = se_copy_w(), fullSave = se_save_w(), fullMarks = se_marks_btn_w(markCount, NO);
    BOOL cCopy = NO, cMarks = NO, cSave = NO;
    CGFloat gap = SE_PLATE_GAP;
    if (se_top_row_need(fullMarks, fullSave, fullCopy, gap) > avail) cCopy = YES;
    if (se_top_row_need(fullMarks, fullSave, cCopy ? SE_TOOLS_H : fullCopy, gap) > avail) cMarks = YES;
    if (se_top_row_need(cMarks ? SE_TOOLS_H : fullMarks, fullSave, cCopy ? SE_TOOLS_H : fullCopy, gap) > avail) cSave = YES;
    CGFloat marksW = cMarks ? SE_TOOLS_H : fullMarks;
    CGFloat saveW = cSave ? SE_TOOLS_H : fullSave;
    CGFloat copyW = cCopy ? SE_TOOLS_H : fullCopy;
    if (se_top_row_need(marksW, saveW, copyW, gap) > avail) gap = 4.0;

    l->compactCopy = cCopy;
    l->compactMarks = cMarks;
    l->compactSave = cSave;
    l->topGap = gap;

    CGFloat topY = SE_PAD;
    CGFloat x = SE_PAD;
    l->plate[SE_PLATE_CLOSE] = CGRectMake(x, topY, SE_TOOLS_H, SE_TOOLS_H);
    x += SE_TOOLS_H + gap;
    l->plate[SE_PLATE_MARKS_BTN] = CGRectMake(x, topY, marksW, SE_TOOLS_H);
    x += marksW + gap;
    l->plate[SE_PLATE_TOOLS] = CGRectMake(x, topY, SE_TOOLS_W, SE_TOOLS_H);
    CGFloat ox = x + SE_TOOLS_W + gap;

    CGFloat rx = pw - SE_PAD;
    rx -= SE_TOOLS_H;
    l->plate[SE_PLATE_SHORTCUTS] = CGRectMake(rx, topY, SE_TOOLS_H, SE_TOOLS_H);
    rx -= gap + copyW;
    l->copy = CGRectMake(rx, topY, copyW, SE_TOOLS_H);
    rx -= gap + saveW;
    l->plate[SE_PLATE_SAVE] = CGRectMake(rx, topY, saveW, SE_TOOLS_H);

    CGFloat optRoom = (rx - gap) - ox;
    l->optionsWrapped = optRoom < se_plate_w(budgetOpt);
    if (optW <= 0.0) {
        l->plate[SE_PLATE_OPTIONS] = CGRectZero;
    } else if (!l->optionsWrapped) {
        CGFloat w = fmin(se_plate_w(optW), optRoom);
        l->plate[SE_PLATE_OPTIONS] = w > 48.0 ? CGRectMake(ox, topY, w, SE_TOOLS_H) : CGRectZero;
    } else {
        CGFloat row2X = SE_PAD + (pw > 600.0 ? SE_TOOLS_H + gap : 0.0);
        CGFloat row2Y = topY + SE_TOOLS_H + SE_SUBROW_GAP;
        CGFloat w = fmin(se_plate_w(optW), fmax(0.0, (pw - SE_PAD) - row2X));
        l->plate[SE_PLATE_OPTIONS] = w > 48.0 ? CGRectMake(row2X, row2Y, w, SE_TOOLS_H) : CGRectZero;
    }
}

// ---- Samples of a setting ----
static inline void se_draw_swatch(CGContextRef ctx, CGPoint c, uint32_t hex, CGFloat side, BOOL checked, BOOL dark) {
    CGRect dot = CGRectMake(c.x - side * 0.5, c.y - side * 0.5, side, side);
    if (checked) hg_stroke(ctx, CGRectInset(dot, -3.0, -3.0), side, 1.5, hg_ink(dark, HG_INK));
    hg_fill(ctx, dot, side * 0.5, hg_rgba(hex, 1.0));
    hg_stroke(ctx, dot, side * 0.5, 0.5, hg_ink(dark, 0.24));
}
static inline void se_draw_opacity_tile(CGContextRef ctx, CGRect r, SeStyle st, BOOL isBg) {
    CGFloat a = (CGFloat)(isBg ? st.bgOpacity : st.opacity) / 100.0;
    uint32_t base = isBg ? 0x404040 : (st.color == 0xffffff ? 0x3a3a3a : 0xffffff);
    uint32_t fill = se_mix_hex(base, st.color, a);
    hg_fill(ctx, r, 5.0, hg_rgba(fill, 1.0));
    hg_text(ctx, @"Aa", HG_F_HEAD, r.origin.x, CGRectGetMidY(r), r.size.width, 0, hg_rgba(se_contrast_ink(fill), 1.0));
}
static inline void se_draw_text_tile(CGContextRef ctx, CGRect r, SeStyle st) {
    SeStyle mini = st;
    mini.size = 11;
    NSFont *f = se_mark_font(st.text, 11.0);
    CGFloat tw = se_measure_text(@"Aa", f), lh = 11.0 * 1.25;
    if (!se_text_is_backed(st.text)) {
        uint32_t lum = ((st.color >> 16) & 255) * 30 + ((st.color >> 8) & 255) * 59 + (st.color & 255) * 11;
        BOOL darkInk = (se_contrast_ink(st.color) == 0xffffff && lum < 5000);
        hg_fill(ctx, r, 5.0, hg_rgba(darkInk ? 0xffffff : 0x000000, 1.0));
    }
    se_draw_text_label(ctx, CGPointMake(r.origin.x + (r.size.width - tw) * 0.5, r.origin.y + (r.size.height - lh) * 0.5), @"Aa", mini, 1.0);
}
static inline void se_draw_picker_sample(CGContextRef ctx, SePickerKind pk, CGPoint c, SeStyle st, BOOL dark) {
    NSColor *ink = hg_ink(dark, HG_INK);
    switch (pk) {
        case SE_PK_COLOR: se_draw_swatch(ctx, c, st.color, 18.0, NO, dark); break;
        case SE_PK_WIDTH: {
            CGFloat bh = fmax((CGFloat)st.size * 0.75, 1.0);
            hg_fill(ctx, CGRectMake(c.x - 12.0, c.y - bh * 0.5, 24.0, bh), bh * 0.5, ink);
            break;
        }
        case SE_PK_SHAPE: se_draw_icon(ctx, se_shape_icon_id(st.shape, st.filled), c.x, c.y, 12.0, ink); break;
        case SE_PK_ARROW: se_draw_icon(ctx, se_arrow_icon_id(st.arrowKind), c.x, c.y, 13.0, ink); break;
        case SE_PK_SPOTLIGHT: se_draw_icon(ctx, se_shape_icon_id(st.shape, NO), c.x, c.y, 12.0, ink); break;
        case SE_PK_MASK: se_draw_icon(ctx, se_mask_icon_id(st.redaction), c.x, c.y, 12.5, ink); break;
        case SE_PK_OPACITY:
        case SE_PK_BACKGROUND:
            se_draw_opacity_tile(ctx, CGRectMake(c.x - 12.0, c.y - 9.0, 24.0, 18.0), st, pk == SE_PK_BACKGROUND);
            break;
        case SE_PK_TEXT: se_draw_text_tile(ctx, CGRectMake(c.x - 14.0, c.y - 10.0, 28.0, 20.0), st); break;
        default: break;
    }
}

// ---- Controls on glass. With `ctx` NULL nothing is drawn, only hit rects are recorded ----
static inline void se_draw_button(CGContextRef ctx, const SeState *st, CGRect r, int tag, SeIconId ic, BOOL on, BOOL enabled, SeHitList *hits) {
    se_hit_add(hits, r, tag, enabled, YES);
    if (!ctx) return;
    HgTouch t = { enabled && st->hoverTag == tag, 0.0, on ? 1.0 : 0.0 };
    BOOL slid = on && st->hasWindow && tag >= SE_HIT_TOOL_BASE && tag < SE_HIT_TOOL_BASE + SE_TOOL_COUNT;
    if (!slid) hg_draw_control(ctx, r, r.size.height * 0.5, HG_QUIET, t, st->dark);
    NSColor *ink = enabled ? hg_control_ink(HG_QUIET, t, NO, st->dark) : hg_ink(st->dark, HG_INK_3);
    se_draw_icon(ctx, ic, CGRectGetMidX(r), CGRectGetMidY(r), 13.5, ink);
}
// Standalone 38x38 icon plate: full plate is clickable, hover/on pill sits 5 pt inset (28x28, r=14).
static inline void se_draw_solo_icon_plate(CGContextRef ctx, const SeState *st, CGRect plate, int tag, SeIconId ic, BOOL on, BOOL enabled, SeHitList *hits) {
    se_hit_add(hits, plate, tag, enabled, YES);
    if (!ctx) return;
    CGRect inner = CGRectInset(plate, SE_PLATE_IN, SE_PLATE_IN);
    HgTouch t = { enabled && st->hoverTag == tag, 0.0, on ? 1.0 : 0.0 };
    hg_draw_control(ctx, inner, inner.size.height * 0.5, HG_QUIET, t, st->dark);
    NSColor *ink = enabled ? hg_control_ink(HG_QUIET, t, NO, st->dark) : hg_ink(st->dark, HG_INK_3);
    se_draw_icon(ctx, ic, CGRectGetMidX(inner), CGRectGetMidY(inner), 13.5, ink);
}
static inline void se_draw_chip(CGContextRef ctx, const SeState *st, CGRect r, int tag, NSString *label, int kind, BOOL enabled, SeHitList *hits) {
    se_hit_add(hits, r, tag, enabled, YES);
    if (!ctx) return;
    HgTouch t = { enabled && st->hoverTag == tag, 0.0, 0.0 };
    hg_draw_control(ctx, r, r.size.height * 0.5, kind, t, st->dark);
    NSColor *ink = enabled ? hg_control_ink(kind, t, NO, st->dark) : hg_ink(st->dark, HG_INK_3);
    hg_text(ctx, label, HG_F_BODY, r.origin.x, CGRectGetMidY(r), r.size.width, 0, ink);
}
static inline CGFloat se_draw_slider(CGContextRef ctx, const SeState *st, CGFloat x, CGFloat midY, CGFloat right, BOOL isDim, int val, SeHitList *hits, CGRect *outTrack) {
    CGFloat valW = se_slider_value_w(isDim), sw = fmin(fmax(right - x - valW - 16.0, 64.0), SE_SLIDER_W);
    int mn = isDim ? 0 : 1, mx = isDim ? 95 : 100;
    val = MAX(mn, MIN(mx, val));
    CGRect track = CGRectMake(x, midY - SE_ITEM_H * 0.5, sw, SE_ITEM_H);
    if (outTrack) *outTrack = track;
    se_hit_add(hits, track, SE_HIT_SLIDER, YES, YES);
    if (ctx) {
        hg_draw_slider(ctx, track, (CGFloat)(val - mn) / (CGFloat)(mx - mn), SE_SLIDER_KNOB, st->dark);
        NSString *v = [NSString stringWithFormat:isDim ? @"%d%%" : @"%d", val];
        hg_text(ctx, v, HG_F_CLOCK, x + sw + 8.0, midY, valW + 1.0, 1, hg_ink(st->dark, HG_INK));
    }
    return x + sw + 8.0 + valW + 8.0;
}
static inline void se_draw_options(CGContextRef ctx, const SeState *st, NSArray<SeMark *> *marks, CGRect plate, SeHitList *hits,
                                   CGRect outTriggers[SE_PK_COUNT], CGRect *outSliderTrack) {
    SeTool at = se_active_tool(st, marks);
    SeStyle as = se_active_style(st, marks);
    CGFloat x = plate.origin.x + SE_PLATE_IN, mid = CGRectGetMidY(plate), y = mid - SE_ITEM_H * 0.5;
    CGFloat right = CGRectGetMaxX(plate) - SE_PLATE_IN;
    if (st->tool == SE_TOOL_CROP) {
        CGFloat rw = se_chip_w(@"Reset"), dw = se_chip_w(@"Done");
        se_draw_chip(ctx, st, CGRectMake(x, y, rw, SE_ITEM_H), SE_HIT_CROP_RESET, @"Reset", HG_QUIET, st->hasCrop, hits);
        se_draw_chip(ctx, st, CGRectMake(x + rw + SE_OPT_GAP, y, dw, SE_ITEM_H), SE_HIT_CROP_DONE, @"Done", HG_SOLID, YES, hits);
        return;
    }
    SePickerKind pks[4];
    int n = se_pickers_for(at, as, pks);
    for (int i = 0; i < n; i++) {
        SePickerKind pk = pks[i];
        CGRect tr = CGRectMake(x, y, se_picker_w(pk), SE_ITEM_H);
        if (outTriggers) outTriggers[pk] = tr;
        int tag = SE_HIT_PICKER_BASE + (int)pk;
        BOOL off = at == SE_TOOL_SHAPE && as.filled && pk == SE_PK_WIDTH;
        se_hit_add(hits, tr, tag, !off, YES);
        if (ctx) {
            CGContextSaveGState(ctx);
            if (off) CGContextSetAlpha(ctx, HG_INK_3);
            BOOL open = st->popup == SE_POPUP_PICKER && st->openPicker == pk;
            hg_draw_control(ctx, tr, SE_ITEM_H * 0.5, HG_QUIET, (HgTouch){ !off && st->hoverTag == tag, 0.0, open ? 1.0 : 0.0 }, st->dark);
            CGFloat sw = se_sample_w(pk), in = se_sample_in(pk);
            CGFloat chev = CGRectGetMaxX(tr) - SE_SLOT_IN - SE_CHEV_W * 0.5;
            CGFloat lx = x + in + (sw > 0.0 ? sw + 6.0 : 2.0);
            if (sw > 0.0) se_draw_picker_sample(ctx, pk, CGPointMake(x + in + sw * 0.5, mid), as, st->dark);
            if (pk == SE_PK_WIDTH || pk == SE_PK_FONT) {
                hg_text(ctx, [NSString stringWithFormat:@"%u px", as.size], HG_F_CLOCK, lx, mid, chev - SE_CHEV_W * 0.5 - 4.0 - lx, -1, hg_ink(st->dark, HG_INK));
            }
            hg_draw_symbol(ctx, se_symbol(SE_IC_CHEVRON_DOWN), 8.0, NSFontWeightSemibold, chev, mid + 0.5, hg_ink(st->dark, 0.5));
            CGContextRestoreGState(ctx);
        }
        x = CGRectGetMaxX(tr) + SE_OPT_GAP;
        if (se_picker_has_slider(pk, as)) {
            int val = pk == SE_PK_SPOTLIGHT ? st->dim : as.strength;
            x = se_draw_slider(ctx, st, x + 4.0, mid, right, pk == SE_PK_SPOTLIGHT, val, hits, outSliderTrack) + SE_OPT_GAP;
        }
    }
    if (at != SE_TOOL_SHAPE && at != SE_TOOL_ARROW) return;
    BOOL fill = at == SE_TOOL_SHAPE;
    se_draw_button(ctx, st, CGRectMake(x, y, SE_ITEM_H, SE_ITEM_H),
                   fill ? SE_HIT_TOGGLE_FILL : SE_HIT_TOGGLE_COMMENT,
                   fill ? se_shape_icon_id(as.shape, YES) : SE_IC_COMMENT,
                   fill ? as.filled : st->arrowComment, YES, hits);
}

static inline void se_draw_top_plate(CGContextRef ctx, int which, const SeState *st, NSArray<SeMark *> *marks,
                                     SeLayout l, CGRect plate, SeHitList *hits,
                                     CGRect outTriggers[SE_PK_COUNT], CGRect *outSliderTrack) {
    CGFloat mid = CGRectGetMidY(plate);
    CGRect inner = CGRectInset(plate, SE_PLATE_IN, SE_PLATE_IN);
    switch (which) {
        case SE_PLATE_CLOSE:
            se_draw_solo_icon_plate(ctx, st, plate, SE_HIT_CLOSE, SE_IC_CLOSE, NO, YES, hits);
            break;
        case SE_PLATE_MARKS_BTN: {
            se_hit_add(hits, plate, SE_HIT_MARKS_TOGGLE, YES, YES);
            if (!ctx) return;
            HgTouch t = { st->hoverTag == SE_HIT_MARKS_TOGGLE, 0.0, st->sidebarOpen ? 1.0 : 0.0 };
            hg_draw_control(ctx, inner, inner.size.height * 0.5, HG_QUIET, t, st->dark);
            NSColor *ink = hg_control_ink(HG_QUIET, t, NO, st->dark);
            if (marks.count == 0 || l.compactMarks) {
                se_draw_icon(ctx, SE_IC_SIDEBAR_LEFT, CGRectGetMidX(inner), mid, 13.5, ink);
            } else {
                NSString *cnt = [NSString stringWithFormat:@"%lu", (unsigned long)marks.count];
                CGFloat cw = hg_text_w(cnt, HG_F_BADGE);
                CGFloat x = inner.origin.x + round((inner.size.width - (14.0 + 5.0 + cw)) * 0.5);
                se_draw_icon(ctx, SE_IC_SIDEBAR_LEFT, x + 7.0, mid, 13.0, ink);
                hg_text(ctx, cnt, HG_F_BADGE, x + 19.0, mid, cw + 1.0, -1, ink);
            }
            break;
        }
        case SE_PLATE_TOOLS: {
            CGRect b = CGRectMake(plate.origin.x + SE_PLATE_IN, mid - SE_ROW_COMPACT * 0.5, SE_ROW_COMPACT, SE_ROW_COMPACT);
            for (int i = 0; i < SE_TOOL_COUNT; i++, b.origin.x += SE_ROW_COMPACT) {
                se_draw_button(ctx, st, b, SE_HIT_TOOL_BASE + i, (SeIconId)i, st->tool == (SeTool)i, YES, hits);
            }
            break;
        }
        case SE_PLATE_OPTIONS:
            if (ctx) { CGContextSaveGState(ctx); hg_clip(ctx, plate, SE_TOOLS_H * 0.5); }
            se_draw_options(ctx, st, marks, plate, hits, outTriggers, outSliderTrack);
            if (ctx) CGContextRestoreGState(ctx);
            break;
        case SE_PLATE_SAVE: {
            se_hit_add(hits, plate, SE_HIT_SAVE, YES, YES);
            if (!ctx) return;
            HgTouch t = { st->hoverTag == SE_HIT_SAVE, 0.0, 0.0 };
            hg_draw_control(ctx, inner, inner.size.height * 0.5, HG_QUIET, t, st->dark);
            NSColor *ink = hg_control_ink(HG_QUIET, t, NO, st->dark);
            NSColor *done = hg_rgba(st->dark ? HG_GREEN : 0x1B8F45, 1.0);
            if (l.compactSave) {
                se_draw_icon(ctx, st->savedFlash ? SE_IC_CHECK : SE_IC_SAVE, CGRectGetMidX(inner), mid, 13.5, st->savedFlash ? done : ink);
            } else {
                hg_text(ctx, st->savedFlash ? @"Saved" : @"Save", HG_F_BODY, inner.origin.x, mid, inner.size.width, 0, st->savedFlash ? done : ink);
            }
            break;
        }
        case SE_PLATE_SHORTCUTS:
            se_draw_solo_icon_plate(ctx, st, plate, SE_HIT_SHORTCUTS, SE_IC_HELP, st->popup == SE_POPUP_SHORTCUTS, YES, hits);
            break;
        default:
            break;
    }
}

// Steps back while a crop is being made, when Done is the thing to press.
static inline void se_draw_copy(CGContextRef ctx, const SeState *st, SeLayout l, SeHitList *hits) {
    CGRect r = CGRectOffset(l.copy, l.panel.origin.x, l.panel.origin.y);
    se_hit_add(hits, r, SE_HIT_COPY, YES, YES);
    if (!ctx) return;
    int kind = st->tool == SE_TOOL_CROP ? HG_SOFT : HG_SOLID;
    HgTouch t = { st->hoverTag == SE_HIT_COPY, 0.0, 0.0 };
    NSColor *ink = hg_control_ink(kind, t, NO, st->dark);
    NSColor *done = (kind == HG_SOLID && st->dark) ? hg_rgba(0x1B8F45, 1.0) : hg_rgba(HG_GREEN, 1.0);
    SeIconId ic = st->copiedFlash ? SE_IC_CHECK : SE_IC_COPY;
    CGFloat mid = CGRectGetMidY(r);
    hg_draw_control(ctx, r, r.size.height * 0.5, kind, t, st->dark);
    if (l.compactCopy) {
        se_draw_icon(ctx, ic, CGRectGetMidX(r), mid, 13.0, st->copiedFlash ? done : ink);
        return;
    }
    NSString *label = st->copiedFlash ? @"Copied" : @"Copy";
    CGFloat lw = hg_text_w(label, HG_F_STRONG), x = r.origin.x + round((r.size.width - 21.0 - lw) * 0.5);
    se_draw_icon(ctx, ic, x + 7.0, mid, 12.5, st->copiedFlash ? done : ink);
    hg_text(ctx, label, HG_F_STRONG, x + 21.0, mid, lw + 1.0, -1, ink);
}

#endif // HEX_SHOT_EDITOR_TOOLBAR_H
