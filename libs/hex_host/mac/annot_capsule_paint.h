// What each state of the Annotate island looks like, drawn from the island's middle and top edge
// (annot_capsule_view.h decides where and when).
#ifndef HEX_ANNOT_CAPSULE_PAINT_H
#define HEX_ANNOT_CAPSULE_PAINT_H

@implementation HexAnnotCapsuleView (Paint)
- (void)paint:(HexAnnotGroup *)g ctx:(CGContextRef)ctx {
    hg_screen_dpp = dpp;
    if (g == sheet) {
        CGContextTranslateCTM(ctx, -sheetW * 0.5, AC_H);
        CGFloat sh = [self sheetTall];
        if (sheetIsAlways) ac_draw_always_popover(ctx, alwaysPop, sheetW, sh, hover, pressed);
        else ac_draw_picker(ctx, picker, sheetW, sh, hover, pressed, clock);
        return;
    }
    for (HexAnnotElem *e in g->elems) {
        CGRect r = CGRectMake(e->x.x, AC_INSET, e->w.x, AC_BTN_H);
        CGContextSaveGState(ctx);
        if (e->el == AC_HIT_SEND) {
            for (HexAnnotElem *c in g->elems) if (c->el == AC_HIT_CHEVRON) { [self paintSend:e chevron:c ctx:ctx rect:r]; break; }
        } else {
            [self sink:e->el == AC_HIT_PEN ? ac_pen_scale(&pen) - 0.05 * e->press.x : 1.0 - 0.06 * e->press.x about:r ctx:ctx];
            [self paint:e of:g ctx:ctx rect:r];
        }
        CGContextRestoreGState(ctx);
    }
}
- (void)sink:(CGFloat)k about:(CGRect)r ctx:(CGContextRef)ctx {
    if (stage.reduced || fabs(k - 1.0) < 1e-4) return;
    CGContextTranslateCTM(ctx, CGRectGetMidX(r), CGRectGetMidY(r));
    CGContextScaleCTM(ctx, k, k);
    CGContextTranslateCTM(ctx, -CGRectGetMidX(r), -CGRectGetMidY(r));
}
// One button with two halves: the body sends, the chevron opens the list. The one solid thing on the island.
- (void)paintSend:(HexAnnotElem *)e chevron:(HexAnnotElem *)c ctx:(CGContextRef)ctx rect:(CGRect)r {
    CGFloat cy = CGRectGetMidY(r), seam = CGRectGetMaxX(r), open = 0.6 * hg_unit(picker->turn.x);
    CGRect all = CGRectMake(r.origin.x, r.origin.y, r.size.width + c->w.x, r.size.height);
    HgTouch body = { hg_unit(e->hover.x), hg_unit(e->press.x), 0.0 }, more = { fmax(hg_unit(c->hover.x), open), hg_unit(c->press.x), 0.0 };
    [self sink:1.0 - 0.03 * fmax(e->press.x, c->press.x) about:all ctx:ctx];
    for (int half = 0; half < 2; half++) {
        CGContextSaveGState(ctx);
        CGContextClipToRect(ctx, half ? CGRectMake(ac_snap(seam), r.origin.y, c->w.x + 1.0, r.size.height) : CGRectMake(r.origin.x, r.origin.y, ac_snap(seam) - r.origin.x, r.size.height));
        hg_draw_control(ctx, all, AC_CHIP_R, HG_SOLID, half ? more : body, YES);
        CGContextRestoreGState(ctx);
    }
    hg_seam(ctx, seam, cy, 16.0, hg_black(0.18));
    CGFloat x = r.origin.x + AC_CHIP_PX, lead = hg_line_w(hg_line(@"Send to ", HG_F_LEAD));
    hg_text(ctx, @"Send to ", HG_F_LEAD, x, cy, 90.0, -1, hg_rgba(0x101014, 0.62));
    hg_text(ctx, e->label, HG_F_STRONG, x + lead, cy, seam - 10.0 - x - lead, -1, hg_control_ink(HG_SOLID, body, NO, YES));
    CGContextTranslateCTM(ctx, seam + c->w.x * 0.5 - 1.0, cy);
    CGContextRotateCTM(ctx, M_PI * picker->turn.x);
    ac_icon(ctx, AC_G_CHEVRON, 0.0, 0.0, 10.5, NSFontWeightSemibold, hg_rgba(0x101014, 0.70 + 0.25 * more.hover));
}
- (void)paintThumb:(CGRect)r hover:(CGFloat)hov ctx:(CGContextRef)ctx {
    CGContextSaveGState(ctx);
    CGFloat rest = AC_THUMB_R, foot = [self thumbFoot];
    CGContextBeginPath(ctx);
    ac_add_nested(ctx, r, rest, AC_CHIP_R, foot);
    CGContextClip(ctx);
    hg_fill(ctx, r, 0.0, hg_white(HG_HAIR));
    CGImageRef img = (__bridge CGImageRef)thumb;
    if (img) {
        CGFloat iw = CGImageGetWidth(img), ih = CGImageGetHeight(img), k = fmax(r.size.width / iw, r.size.height / ih);
        CGContextSetAlpha(ctx, hg_unit(thumbIn.x));
        ac_draw_image(ctx, CGRectMake(CGRectGetMidX(r) - iw * k * 0.5, CGRectGetMidY(r) - ih * k * 0.5, iw * k, ih * k), img);
        CGContextSetAlpha(ctx, 1.0);
        if (hov > 0.002) hg_fill(ctx, r, 0.0, hg_white(0.12 * hov));
    }
    CGContextRestoreGState(ctx);
    CGContextBeginPath(ctx);
    ac_add_nested(ctx, CGRectInset(r, 0.25, 0.25), rest - 0.25, AC_CHIP_R - 0.25, foot - 0.25);
    CGContextSetLineWidth(ctx, 0.5);
    CGContextSetStrokeColorWithColor(ctx, hg_white(0.22 + 0.30 * hov).CGColor);
    CGContextStrokePath(ctx);
}
- (void)paint:(HexAnnotElem *)e of:(HexAnnotGroup *)g ctx:(CGContextRef)ctx rect:(CGRect)r {
    CGFloat hov = hg_unit(e->hover.x), prs = hg_unit(e->press.x), x = r.origin.x, w = r.size.width, cx = CGRectGetMidX(r), cy = CGRectGetMidY(r);
    HgTouch at = { hov, prs, 0.0 };
    double s = e->swap.x;
    BOOL still = stage.reduced;
    switch (e->el) {
    case AC_EL_ORB: ac_draw_orb(ctx, cx, cy, clock, hg_unit(meter.voice.level), still || !recLive); break;
    case AC_EL_CLOCK: hg_text(ctx, e->label, HG_F_CLOCK, x, cy, e->w.to + 1.0, -1, hg_white(HG_INK)); break;
    case AC_EL_METER: hg_draw_meter(ctx, x, cy, AC_BAR_H, AC_BARS, AC_BAR_W, AC_BAR_STEP, &meter, clock, still, YES); break;
    case AC_EL_BADGE:
        if (e->glyph == AC_G_DONE) ac_draw_badge(ctx, cx, cy, s, still);
        else if (e->glyph == AC_G_WARN) hg_draw_symbol(ctx, @"exclamationmark.triangle.fill", 15.5, NSFontWeightMedium, cx, cy - 0.5, hg_rgba(HG_AMBER, 1.0));
        else {
            // One arc over the other must stay as bright as either alone, so this one yields late.
            double over = ac_arc_show(g->a.x);
            CGContextSetAlpha(ctx, (1.0 - over) / (1.0 - 0.75 * over));
            ac_draw_arc(ctx, cx, cy, clock / AC_ARC_TURN);
        }
        break;
    case AC_EL_TITLE: {
        if (g->mode == AC_SAVED) { ac_text_tail(ctx, e->label, HG_F_LEAD, x, cy, w, hg_white(0.84)); break; }
        NSString *lead = ac_lead(e->label);
        CGFloat lw = lead.length ? hg_line_w(hg_line(lead, HG_F_LEAD)) : 0.0;
        hg_text(ctx, lead, HG_F_LEAD, x, cy, lw + 1.0, -1, hg_white(HG_INK_2 + 0.06));
        hg_text(ctx, [e->label substringFromIndex:lead.length], HG_F_BODY, x + lw, cy, e->w.to - lw + 0.5, -1, hg_white(HG_INK));
        break;
    }
    case AC_EL_DETAIL: hg_text(ctx, e->label, HG_F_SMALL, x, cy, e->w.to + 0.5, -1, hg_white(HG_INK_2)); break;
    case AC_HIT_PEN: ac_draw_pen(ctx, r, &pen, hov, prs); break;
    case AC_HIT_STOP: ac_draw_stop(ctx, r, hov, prs); break;
    case AC_HIT_X: case AC_HIT_DISMISS:
        hg_draw_control(ctx, r, AC_CHIP_R, HG_QUIET, at, YES);
        ac_icon(ctx, AC_G_X, cx, cy, 11.5, NSFontWeightSemibold, hg_control_ink(HG_QUIET, at, YES, YES));
        break;
    case AC_HIT_DISCARD: case AC_HIT_KEEP: {
        int kind = e->el == AC_HIT_DISCARD ? HG_STOP : HG_SOFT;
        hg_draw_control(ctx, r, AC_CHIP_R, kind, at, YES);
        hg_text(ctx, e->label, HG_F_BODY, x + AC_CHIP_PX, cy, w, -1, hg_control_ink(kind, at, NO, YES));
        break;
    }
    case AC_HIT_THUMB: [self paintThumb:r hover:hov ctx:ctx]; break;
    case AC_HIT_COPY: {
        // The sheets fade while a tick writes itself, and come back as it fades.
        BOOL named = e->label.length > 0, done = e->glyph == AC_G_CHECK;
        double tick = done ? s : e->oldGlyph == AC_G_CHECK ? 1.0 - hg_unit(s) : 0.0;
        CGFloat ix = named ? x + 20.0 : cx;
        int kind = named ? HG_SOLID : HG_QUIET;
        NSColor *ink = hg_control_ink(kind, at, NO, YES);
        hg_draw_control(ctx, r, AC_CHIP_R, kind, at, YES);
        CGContextSetAlpha(ctx, hg_unit(1.0 - 2.2 * tick));
        ac_icon(ctx, AC_G_COPY, ix, cy, 12.5, NSFontWeightMedium, ink);
        CGContextSetAlpha(ctx, done ? 1.0 : hg_unit(tick * 1.6));
        ac_check(ctx, ix, cy, 12.0, done ? (s - 0.2) / 0.8 : 1.0, named ? ink : hg_rgba(HG_GREEN, 1.0));
        CGContextSetAlpha(ctx, 1.0);
        if (named) hg_text(ctx, e->label, HG_F_BODY, x + 32.0, cy, w, -1, ink);
        break;
    }
    case AC_HIT_ALWAYS_POST: {
        // The word never moves; ellipsis yields to a tick in place, and the chip lights while open.
        double on = e->glyph == AC_G_CHECK ? hg_unit(s) : e->oldGlyph ? 1.0 - hg_unit(s) : 0.0;
        CGFloat lit = fmax(alwaysOpen ? 0.72 : 0.0, 0.72 * hg_unit(alwaysPop->open.x));
        hg_draw_control(ctx, r, AC_CHIP_R, HG_SOFT, (HgTouch){ hov, prs, lit * (1.0 - 0.35 * on) }, YES);
        if (lit > 0.01) hg_stroke(ctx, r, AC_CHIP_R, 0.5, hg_mix(0xFFFFFF, 0.20 * lit, HG_GREEN, 0.42 * lit, on));
        NSColor *ink = hg_mix(0xFFFFFF, 0.90 + 0.08 * lit, lit > 0.01 ? 0x5CE07E : HG_GREEN, 1.0, on);
        CGFloat baseW = hg_text_w(@"Always", HG_F_BODY);
        if (on <= 0.001 || on >= 0.999) {
            hg_text(ctx, e->label, HG_F_BODY, x + AC_CHIP_PX, cy, 96.0, -1, ink);
        } else {
            hg_text(ctx, @"Always", HG_F_BODY, x + AC_CHIP_PX, cy, 96.0, -1, ink);
            CGContextSetAlpha(ctx, hg_unit(1.0 - 1.8 * on));
            hg_text(ctx, @"\u2026", HG_F_BODY, x + AC_CHIP_PX + hg_line_w(hg_line(@"Always", HG_F_BODY)), cy, 24.0, -1, ink);
            CGContextSetAlpha(ctx, 1.0);
        }
        ac_check(ctx, x + AC_CHIP_PX + baseW + 9.5, cy, 10.5, (on - 0.2) / 0.8, ink);
        break;
    }
    case AC_HIT_UNDO:
        hg_draw_control(ctx, r, AC_CHIP_R, HG_SOFT, at, YES);
        ac_draw_ring(ctx, x + 16.0, cy, e->value, hg_white(0.18), hg_white(0.92));
        hg_text(ctx, e->label, HG_F_BODY, x + 31.0, cy, 90.0, -1, hg_control_ink(HG_SOFT, at, NO, YES));
        break;
    default: break;
    }
}
@end

#endif
