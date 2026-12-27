// The screenshot editor's one row of controls: tools, what the tool in hand can be set to, undo, and what to do
// with the picture. Each group is its own piece of glass (shot_editor_glass.h); Copy is the one solid button.
#ifndef HEX_SHOT_EDITOR_TOOLBAR_H
#define HEX_SHOT_EDITOR_TOOLBAR_H

#import "hex_glass_kit.h"
#import "shot_editor_render.h"

// ---- Symbols. A shape is drawn as the shape it makes; everything else is the system's ----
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
        default: return nil;
    }
}
static inline void se_draw_icon(CGContextRef ctx, SeIconId ic, CGFloat cx, CGFloat cy, CGFloat pt, NSColor *c) {
    NSString *name = se_symbol(ic);
    if (name) { hg_draw_symbol(ctx, name, pt, ic == SE_IC_CHECK || ic == SE_IC_ARROW_UP ? NSFontWeightSemibold : NSFontWeightMedium, cx, cy, c); return; }
    CGFloat w = round(pt * 1.3), h = round(pt), lw = 1.5;
    CGRect r = CGRectMake(cx - w * 0.5, cy - h * 0.5, w, h);
    BOOL solid = ic == SE_IC_SH_RECT_F || ic == SE_IC_SH_ROUND_F || ic == SE_IC_SH_OVAL_F, oval = ic == SE_IC_SH_OVAL || ic == SE_IC_SH_OVAL_F;
    CGFloat rad = ic == SE_IC_SH_ROUND || ic == SE_IC_SH_ROUND_F ? 4.0 : 0.0;
    if (oval) {
        CGContextSetFillColorWithColor(ctx, c.CGColor);
        CGContextSetStrokeColorWithColor(ctx, c.CGColor);
        CGContextSetLineWidth(ctx, lw);
        if (solid) CGContextFillEllipseInRect(ctx, r); else CGContextStrokeEllipseInRect(ctx, CGRectInset(r, lw * 0.5, lw * 0.5));
    } else if (solid) hg_fill(ctx, r, rad, c);
    else hg_stroke(ctx, r, rad, lw, c);
}

static inline SeIconId se_shape_icon_id(SeShape sh, BOOL filled) {
    if (sh == SE_SHAPE_ROUNDED) return filled ? SE_IC_SH_ROUND_F : SE_IC_SH_ROUND;
    if (sh == SE_SHAPE_ELLIPSE) return filled ? SE_IC_SH_OVAL_F : SE_IC_SH_OVAL;
    return filled ? SE_IC_SH_RECT_F : SE_IC_SH_RECT;
}
static inline SeIconId se_mask_icon_id(SeRedactMode m) {
    return m == SE_REDACT_PIXELATE ? SE_IC_MK_PIXELATE : (m == SE_REDACT_SECURE ? SE_IC_MK_SECURE : (m == SE_REDACT_SMOOTH ? SE_IC_MK_SMOOTH : SE_IC_MK_BLACK));
}

// ---- What each tool can be set to, and how wide that is ----
static inline int se_pickers_for(SeTool tool, SeStyle st, SePickerKind out[4]) {
    switch (tool) {
        case SE_TOOL_PEN: case SE_TOOL_LINE: case SE_TOOL_ARROW: out[0]=SE_PK_COLOR; out[1]=SE_PK_WIDTH; return 2;
        case SE_TOOL_SHAPE: out[0]=SE_PK_COLOR; out[1]=SE_PK_WIDTH; out[2]=SE_PK_SHAPE; return 3;
        case SE_TOOL_HIGHLIGHT: out[0]=SE_PK_COLOR; out[1]=SE_PK_OPACITY; return 2;
        case SE_TOOL_SPOTLIGHT: out[0]=SE_PK_SPOTLIGHT; return 1;
        case SE_TOOL_REDACT: out[0]=SE_PK_MASK; return 1;
        case SE_TOOL_TEXT:
            out[0]=SE_PK_COLOR; out[1]=SE_PK_FONT; out[2]=SE_PK_TEXT;
            if (se_text_is_backed(st.text)) { out[3]=SE_PK_BACKGROUND; return 4; }
            return 3;
        default: return 0;
    }
}
static const CGFloat SE_SLOT_IN = 8.0, SE_CHEV_W = 8.0; // a setting's own edges, and the chevron that says it opens
static inline CGFloat se_sample_w(SePickerKind pk) {
    if (pk == SE_PK_FONT) return 0.0;
    if (pk == SE_PK_TEXT) return 28.0;
    return pk == SE_PK_WIDTH || pk == SE_PK_OPACITY || pk == SE_PK_BACKGROUND ? 24.0 : 18.0;
}
// A round swatch sits on the centre of its capsule's end cap; wider samples keep the slot's own inset.
static inline CGFloat se_sample_in(SePickerKind pk) { return pk == SE_PK_COLOR ? (SE_ITEM_H - se_sample_w(pk)) * 0.5 : SE_SLOT_IN; }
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
    SePickerKind pks[4]; int n = se_pickers_for(tool, st, pks);
    if (n == 0) return 0.0;
    CGFloat w = 0.0;
    for (int i = 0; i < n; i++) w += se_picker_w(pks[i]) + (i > 0 ? SE_OPT_GAP : 0.0);
    if (tool == SE_TOOL_ARROW || tool == SE_TOOL_SHAPE) w += SE_OPT_GAP + SE_ITEM_H;
    for (int i = 0; i < n; i++) if (se_picker_has_slider(pks[i], st)) { w += SE_OPT_GAP + se_slider_ideal_w(pks[i] == SE_PK_SPOTLIGHT); break; }
    return w;
}
static inline CGFloat se_max_options_w(void) {
    SeStyle def = se_style_default(), txt = se_style_text(), pill = txt, red = def;
    pill.text = SE_TS_PILL; red.redaction = SE_REDACT_PIXELATE;
    CGFloat m = se_options_w_for(SE_TOOL_CROP, def);
    for (int t = 0; t < SE_TOOL_COUNT; t++) {
        m = fmax(m, se_options_w_for((SeTool)t, def));
        m = fmax(m, se_options_w_for((SeTool)t, txt));
        m = fmax(m, se_options_w_for((SeTool)t, pill));
    }
    return fmax(m, se_options_w_for(SE_TOOL_REDACT, red));
}

// ---- Where each piece of glass goes ----
static inline CGFloat se_plate_w(CGFloat inner) { return inner + 2.0 * SE_PLATE_IN; }
static inline CGFloat se_copy_w(void) { return hg_text_w(@"Copied", HG_F_STRONG) + 21.0 + 30.0; } // room for either word
static inline CGFloat se_right_w(BOOL history, BOOL compact, CGFloat copyW) {
    CGFloat w = se_plate_w((compact ? 2.0 : 3.0) * SE_ROW_COMPACT) + SE_PLATE_GAP + (compact ? SE_TOOLS_H : copyW);
    return history ? w + se_plate_w(2.0 * SE_ROW_COMPACT) + SE_PLATE_GAP : w;
}
static inline void se_fill_bar_layout(SeLayout *l, CGFloat pw, CGFloat optW, CGFloat budgetOpt) {
    CGFloat right = pw - SE_PAD, ox = SE_PAD + SE_TOOLS_W + SE_PLATE_GAP, copyW = se_copy_w();
    CGFloat room = right - ox - se_plate_w(budgetOpt) - SE_PLATE_GAP;
    l->showHistory = room >= se_right_w(YES, NO, copyW);
    l->compactCopy = !l->showHistory && room < se_right_w(NO, NO, copyW);
    CGFloat w = l->compactCopy ? SE_TOOLS_H : copyW;
    l->copy = CGRectMake(right - w, SE_PAD, w, SE_TOOLS_H);
    right -= w + SE_PLATE_GAP;
    w = se_plate_w((l->compactCopy ? 2.0 : 3.0) * SE_ROW_COMPACT);
    l->plate[SE_PLATE_ACTIONS] = CGRectMake(right - w, SE_PAD, w, SE_TOOLS_H);
    right -= w + SE_PLATE_GAP;
    w = se_plate_w(2.0 * SE_ROW_COMPACT);
    l->plate[SE_PLATE_HISTORY] = l->showHistory ? CGRectMake(right - w, SE_PAD, w, SE_TOOLS_H) : CGRectZero;
    if (l->showHistory) right -= w + SE_PLATE_GAP;
    l->plate[SE_PLATE_TOOLS] = CGRectMake(SE_PAD, SE_PAD, SE_TOOLS_W, SE_TOOLS_H);
    l->plate[SE_PLATE_OPTIONS] = optW > 0.0 && right - ox > 48.0 ? CGRectMake(ox, SE_PAD, fmin(se_plate_w(optW), right - ox), SE_TOOLS_H) : CGRectZero;
}

static inline SeLayout se_compute_layout(const SeState *st, NSArray<SeMark *> *marks, CGSize bounds, CGSize shotPx) {
    SeLayout l; memset(&l, 0, sizeof(l));
    CGFloat sw = fmax(bounds.width, 1.0), sh = fmax(bounds.height, 1.0);
    CGFloat imgW = fmax(shotPx.width, 1.0), imgH = fmax(shotPx.height, 1.0);
    l.shotPx = CGSizeMake(imgW, imgH); l.scale = st->shotScale > 0.0 ? st->shotScale : 1.0;
    l.viewport = (st->tool != SE_TOOL_CROP && st->hasCrop && st->crop.size.width > 1 && st->crop.size.height > 1)
        ? st->crop : CGRectMake(0, 0, imgW, imgH);
    CGFloat vw = l.viewport.size.width, vh = l.viewport.size.height;
    l.cropPad = (st->tool == SE_TOOL_CROP) ? SE_CROP_PAD : 0.0;
    CGFloat optW = se_options_w_for(se_active_tool(st, marks), se_active_style(st, marks)), budgetOpt = se_max_options_w();

    if (st->hasWindow) {
        l.panel = CGRectMake(0, 0, sw, sh);
        se_fill_bar_layout(&l, sw, optW, budgetOpt);
        CGFloat sy = SE_PAD + SE_TOOLS_H + SE_GAP + l.cropPad;
        CGFloat stageW = fmax(sw - 2.0 * (SE_PAD + l.cropPad), 1.0), stageH = fmax(sh - sy - (SE_PAD + l.cropPad), 1.0);
        l.fit = fmin(stageW / vw, stageH / vh) * fmax(st->zoom, 0.25);
        CGFloat iw = round(vw * l.fit), ih = round(vh * l.fit);
        l.image = CGRectMake(round((sw - iw) * 0.5), round(sy + (stageH - ih) * 0.5), iw, ih);
        return l;
    }
    CGFloat roomW = fmax(sw - 2.0 * (SE_MARGIN + SE_PAD), 1.0);
    CGFloat minPanel = fmin(fmin(fmax(sw - 2.0 * SE_PAD, SE_MIN_W), SE_MARKUP_W), sw);
    CGFloat minInner = fmax(minPanel - 2.0 * SE_PAD, 1.0);
    CGFloat roomH = sh - 2.0 * (SE_MARGIN + SE_PAD + SE_GAP);
    CGFloat native = 1.0 / fmax(l.scale, 1.0), cap = (vw * native < SE_MIN_W * 0.5) ? 2.0 * native : native;
    CGFloat fit = fmin(fmin(roomW / vw, cap), fmax(roomH - SE_TOOLS_H, 1.0) / vh);
    BOOL cropped = (st->tool != SE_TOOL_CROP && st->hasCrop);
    CGFloat extW = cropped ? (vw * fit) : fmax(round(vw * fit), 1.0);
    CGFloat baseInner = fmax(extW, minInner), pw = baseInner + 2.0 * SE_PAD;
    CGFloat baseIH = cropped ? (vh * fit) : fmax(round(vh * fit), 1.0);
    CGFloat canvasTop = SE_PAD + SE_TOOLS_H + SE_GAP, iw = extW, ih = baseIH, iy = canvasTop;
    if (l.cropPad > 0.0) {
        fit = fmin(fit, fmin(fmax(pw - 2.0 * (SE_PAD + l.cropPad), 1.0) / vw, fmax(baseIH - 2.0 * l.cropPad, 1.0) / vh));
        iw = fmax(round(vw * fit), 1.0); ih = fmax(round(vh * fit), 1.0); iy = canvasTop + (baseIH - ih) * 0.5;
    }
    CGFloat ph = canvasTop + baseIH + SE_PAD;
    l.panel = CGRectMake(fmax(0.0, (sw - pw) * 0.5), fmax(0.0, (sh - ph) * 0.5), pw, ph);
    l.image = CGRectMake(round((pw - iw) * 0.5), iy, iw, ih);
    l.fit = fit;
    se_fill_bar_layout(&l, pw, optW, budgetOpt);
    return l;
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
    uint32_t base = isBg ? 0x404040 : (st.color == 0xffffff ? 0x3a3a3a : 0xffffff), fill = se_mix_hex(base, st.color, a);
    hg_fill(ctx, r, 5.0, hg_rgba(fill, 1.0));
    hg_text(ctx, @"Aa", HG_F_HEAD, r.origin.x, CGRectGetMidY(r), r.size.width, 0, hg_rgba(se_contrast_ink(fill), 1.0));
}
static inline void se_draw_text_tile(CGContextRef ctx, CGRect r, SeStyle st) {
    SeStyle mini = st; mini.size = 11;
    NSFont *f = se_mark_font(st.text, 11.0);
    CGFloat tw = se_measure_text(@"Aa", f), lh = 11.0 * 1.25;
    if (!se_text_is_backed(st.text)) {
        BOOL darkInk = (se_contrast_ink(st.color) == 0xffffff && (((st.color>>16)&255)*30 + ((st.color>>8)&255)*59 + (st.color&255)*11) < 5000);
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
            hg_fill(ctx, CGRectMake(c.x - 12.0, c.y - bh * 0.5, 24.0, bh), bh * 0.5, ink); break;
        }
        case SE_PK_SHAPE: se_draw_icon(ctx, se_shape_icon_id(st.shape, st.filled), c.x, c.y, 12.0, ink); break;
        case SE_PK_SPOTLIGHT: se_draw_icon(ctx, se_shape_icon_id(st.shape, NO), c.x, c.y, 12.0, ink); break;
        case SE_PK_MASK: se_draw_icon(ctx, se_mask_icon_id(st.redaction), c.x, c.y, 12.5, ink); break;
        case SE_PK_OPACITY: case SE_PK_BACKGROUND: se_draw_opacity_tile(ctx, CGRectMake(c.x - 12.0, c.y - 9.0, 24.0, 18.0), st, pk == SE_PK_BACKGROUND); break;
        case SE_PK_TEXT: se_draw_text_tile(ctx, CGRectMake(c.x - 14.0, c.y - 10.0, 28.0, 20.0), st); break;
        default: break;
    }
}

// ---- The controls on each piece of glass. With `ctx` NULL nothing is drawn, only where to click is noted ----
static inline void se_draw_button(CGContextRef ctx, const SeState *st, CGRect r, int tag, SeIconId ic, BOOL on, BOOL enabled, SeHitList *hits) {
    se_hit_add(hits, r, tag, enabled, YES);
    if (!ctx) return;
    HgTouch t = { enabled && st->hoverTag == tag, 0.0, on };
    BOOL slid = on && st->hasWindow && tag >= SE_HIT_TOOL_BASE && tag < SE_HIT_TOOL_BASE + SE_TOOL_COUNT; // its pill is a layer that moves
    if (!slid) hg_draw_control(ctx, r, r.size.height * 0.5, HG_QUIET, t, st->dark);
    se_draw_icon(ctx, ic, CGRectGetMidX(r), CGRectGetMidY(r), 13.5, enabled ? hg_control_ink(HG_QUIET, t, NO, st->dark) : hg_ink(st->dark, HG_INK_3));
}
static inline void se_draw_chip(CGContextRef ctx, const SeState *st, CGRect r, int tag, NSString *label, int kind, BOOL enabled, SeHitList *hits) {
    se_hit_add(hits, r, tag, enabled, YES);
    if (!ctx) return;
    HgTouch t = { enabled && st->hoverTag == tag, 0.0, 0.0 };
    hg_draw_control(ctx, r, r.size.height * 0.5, kind, t, st->dark);
    hg_text(ctx, label, HG_F_BODY, r.origin.x, CGRectGetMidY(r), r.size.width, 0, enabled ? hg_control_ink(kind, t, NO, st->dark) : hg_ink(st->dark, HG_INK_3));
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
static inline void se_draw_options(CGContextRef ctx, const SeState *st, NSArray<SeMark *> *marks, CGRect plate, SeHitList *hits, CGRect outTriggers[SE_PK_COUNT], CGRect *outSliderTrack) {
    SeTool at = se_active_tool(st, marks);
    SeStyle as = se_active_style(st, marks);
    CGFloat x = plate.origin.x + SE_PLATE_IN, mid = CGRectGetMidY(plate), y = mid - SE_ITEM_H * 0.5, right = CGRectGetMaxX(plate) - SE_PLATE_IN;
    if (st->tool == SE_TOOL_CROP) {
        CGFloat rw = se_chip_w(@"Reset"), dw = se_chip_w(@"Done");
        se_draw_chip(ctx, st, CGRectMake(x, y, rw, SE_ITEM_H), SE_HIT_CROP_RESET, @"Reset", HG_QUIET, st->hasCrop, hits);
        se_draw_chip(ctx, st, CGRectMake(x + rw + SE_OPT_GAP, y, dw, SE_ITEM_H), SE_HIT_CROP_DONE, @"Done", HG_SOLID, YES, hits);
        return;
    }
    SePickerKind pks[4]; int n = se_pickers_for(at, as, pks);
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
            hg_draw_control(ctx, tr, SE_ITEM_H * 0.5, HG_QUIET, (HgTouch){ !off && st->hoverTag == tag, 0.0, st->popup == SE_POPUP_PICKER && st->openPicker == pk }, st->dark);
            CGFloat sw = se_sample_w(pk), in = se_sample_in(pk), chev = CGRectGetMaxX(tr) - SE_SLOT_IN - SE_CHEV_W * 0.5, lx = x + in + (sw > 0.0 ? sw + 6.0 : 2.0);
            if (sw > 0.0) se_draw_picker_sample(ctx, pk, CGPointMake(x + in + sw * 0.5, mid), as, st->dark);
            if (pk == SE_PK_WIDTH || pk == SE_PK_FONT)
                hg_text(ctx, [NSString stringWithFormat:@"%u px", as.size], HG_F_CLOCK, lx, mid, chev - SE_CHEV_W * 0.5 - 4.0 - lx, -1, hg_ink(st->dark, HG_INK));
            hg_draw_symbol(ctx, se_symbol(SE_IC_CHEVRON_DOWN), 8.0, NSFontWeightSemibold, chev, mid + 0.5, hg_ink(st->dark, 0.5));
            CGContextRestoreGState(ctx);
        }
        x = CGRectGetMaxX(tr) + SE_OPT_GAP;
        if (se_picker_has_slider(pk, as)) x = se_draw_slider(ctx, st, x + 4.0, mid, right, pk == SE_PK_SPOTLIGHT, pk == SE_PK_SPOTLIGHT ? st->dim : as.strength, hits, outSliderTrack) + SE_OPT_GAP;
    }
    if (at != SE_TOOL_SHAPE && at != SE_TOOL_ARROW) return;
    BOOL fill = at == SE_TOOL_SHAPE;
    se_draw_button(ctx, st, CGRectMake(x, y, SE_ITEM_H, SE_ITEM_H), fill ? SE_HIT_TOGGLE_FILL : SE_HIT_TOGGLE_COMMENT,
                   fill ? se_shape_icon_id(as.shape, YES) : SE_IC_COMMENT, fill ? as.filled : st->arrowComment, YES, hits);
}
static inline CGRect se_plate_at(SeLayout l, int which) { // in the view, or empty when there is no room for it
    return CGRectIsEmpty(l.plate[which]) ? CGRectZero : CGRectOffset(l.plate[which], l.panel.origin.x, l.panel.origin.y);
}
static inline void se_draw_plate(CGContextRef ctx, int which, const SeState *st, NSArray<SeMark *> *marks, SeLayout l, SeHitList *hits,
                                 CGRect outTriggers[SE_PK_COUNT], CGRect *outSliderTrack, CGRect *outMoreRect) {
    CGRect plate = which < SE_PLATE_COUNT ? se_plate_at(l, which) : CGRectZero;
    if (CGRectIsEmpty(plate)) return;
    CGRect b = CGRectMake(plate.origin.x + SE_PLATE_IN, CGRectGetMidY(plate) - SE_ROW_COMPACT * 0.5, SE_ROW_COMPACT, SE_ROW_COMPACT);
    if (which == SE_PLATE_TOOLS) {
        for (int i = 0; i < SE_TOOL_COUNT; i++, b.origin.x += SE_ROW_COMPACT) se_draw_button(ctx, st, b, SE_HIT_TOOL_BASE + i, (SeIconId)i, st->tool == (SeTool)i, YES, hits);
    } else if (which == SE_PLATE_OPTIONS) {
        if (ctx) { CGContextSaveGState(ctx); hg_clip(ctx, plate, SE_TOOLS_H * 0.5); }
        se_draw_options(ctx, st, marks, plate, hits, outTriggers, outSliderTrack);
        if (ctx) CGContextRestoreGState(ctx);
    } else if (which == SE_PLATE_HISTORY) {
        se_draw_button(ctx, st, b, SE_HIT_UNDO, SE_IC_UNDO, NO, st->canUndo, hits);
        b.origin.x += SE_ROW_COMPACT;
        se_draw_button(ctx, st, b, SE_HIT_REDO, SE_IC_REDO, NO, st->canRedo, hits);
    } else {
        if (!l.compactCopy) { se_draw_button(ctx, st, b, SE_HIT_MORE_SAVE, st->savedFlash ? SE_IC_CHECK : SE_IC_SAVE, NO, YES, hits); b.origin.x += SE_ROW_COMPACT; }
        se_draw_button(ctx, st, b, SE_HIT_SEND, SE_IC_SEND, st->popup == SE_POPUP_SEND, YES, hits);
        b.origin.x += SE_ROW_COMPACT;
        se_draw_button(ctx, st, b, SE_HIT_MORE, SE_IC_MORE, st->popup == SE_POPUP_MORE || st->popup == SE_POPUP_MARKS, YES, hits);
        if (outMoreRect) *outMoreRect = b;
    }
}
// Steps back while a crop is being made, when Done is the thing to press.
static inline void se_draw_copy(CGContextRef ctx, const SeState *st, SeLayout l, SeHitList *hits) {
    CGRect r = CGRectOffset(l.copy, l.panel.origin.x, l.panel.origin.y);
    se_hit_add(hits, r, SE_HIT_COPY, YES, YES);
    if (!ctx) return;
    int kind = st->tool == SE_TOOL_CROP ? HG_SOFT : HG_SOLID;
    HgTouch t = { st->hoverTag == SE_HIT_COPY, 0.0, 0.0 };
    NSColor *ink = hg_control_ink(kind, t, NO, st->dark), *done = kind == HG_SOLID && st->dark ? hg_rgba(0x1B8F45, 1.0) : hg_rgba(HG_GREEN, 1.0);
    SeIconId ic = st->copiedFlash ? SE_IC_CHECK : SE_IC_COPY;
    CGFloat mid = CGRectGetMidY(r);
    hg_draw_control(ctx, r, r.size.height * 0.5, kind, t, st->dark);
    if (l.compactCopy) { se_draw_icon(ctx, ic, CGRectGetMidX(r), mid, 13.0, st->copiedFlash ? done : ink); return; }
    NSString *label = st->copiedFlash ? @"Copied" : @"Copy";
    CGFloat lw = hg_text_w(label, HG_F_STRONG), x = r.origin.x + round((r.size.width - 21.0 - lw) * 0.5);
    se_draw_icon(ctx, ic, x + 7.0, mid, 12.5, st->copiedFlash ? done : ink);
    hg_text(ctx, label, HG_F_STRONG, x + 21.0, mid, lw + 1.0, -1, ink);
}

#endif // HEX_SHOT_EDITOR_TOOLBAR_H