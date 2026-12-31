// What each state of the Meeting bar v2 (Option A) draws inside its glass, in flipped pill-local points.
// Shares button and chip fills with the Annotate island via hex_glass_kit.h.
#ifndef HEX_MEETING_CAPSULE_PAINT_H
#define HEX_MEETING_CAPSULE_PAINT_H

@implementation HexCapsuleSurfaceView (Paint)

- (void)sink:(CGFloat)k about:(CGRect)r ctx:(CGContextRef)ctx {
    if (stage.reduced || fabs(k - 1.0) < 1e-4) return;
    CGContextTranslateCTM(ctx, CGRectGetMidX(r), CGRectGetMidY(r));
    CGContextScaleCTM(ctx, k, k);
    CGContextTranslateCTM(ctx, -CGRectGetMidX(r), -CGRectGetMidY(r));
}

- (void)drawRoundChip:(uint32_t)tag cx:(CGFloat)cx cy:(CGFloat)cy sym:(NSString *)sym
                   pt:(CGFloat)pt quiet:(BOOL)quiet ctx:(CGContextRef)ctx {
    CGRect r = CGRectMake(cx - 15.0, cy - 15.0, 30.0, 30.0);
    [self addHit:r tag:tag];
    double h = hg_unit(hov[tag].x);
    double p = hg_unit(prs[tag].x);
    CGContextSaveGState(ctx);
    [self sink:1.0 + 0.03 * h - 0.06 * p about:r ctx:ctx];
    if (quiet) hg_draw_control(ctx, r, 15.0, HG_QUIET, (HgTouch){ h, p, 0.0 }, YES);
    else hg_draw_chip(ctx, r, 15.0, (HgTouch){ h, p, 0.0 });
    NSFontWeight wt = quiet ? NSFontWeightSemibold : NSFontWeightMedium;
    NSColor *ink = hg_white(quiet ? (0.72 + 0.28 * h) : (0.88 + 0.12 * h));
    hg_draw_symbol(ctx, sym, pt, wt, cx, cy, ink);
    CGContextRestoreGState(ctx);
}

- (CGFloat)drawPrimary:(uint32_t)tag right:(CGFloat)rx cy:(CGFloat)cy label:(NSString *)s ctx:(CGContextRef)ctx {
    CGFloat w = mb_solid_w(s);
    CGRect r = CGRectMake(rx - w, cy - 16.0, w, 32.0);
    [self addHit:r tag:tag];
    double h = hg_unit(hov[tag].x);
    double p = hg_unit(prs[tag].x);
    CGContextSaveGState(ctx);
    [self sink:1.0 + 0.02 * h - 0.035 * p about:r ctx:ctx];
    hg_draw_primary_fill(ctx, r, 16.0, h, p);
    hg_text(ctx, s, HG_F_STRONG, r.origin.x, cy, w, 0, hg_rgba(HG_DARK_INK, 0.95));
    CGContextRestoreGState(ctx);
    return rx - w;
}

- (CGFloat)drawSoft:(uint32_t)tag right:(CGFloat)rx cy:(CGFloat)cy label:(NSString *)s ctx:(CGContextRef)ctx {
    CGFloat w = mb_soft_w(s);
    CGRect r = CGRectMake(rx - w, cy - 15.0, w, 30.0);
    [self addHit:r tag:tag];
    double h = hg_unit(hov[tag].x);
    double p = hg_unit(prs[tag].x);
    CGContextSaveGState(ctx);
    [self sink:1.0 + 0.018 * h - 0.05 * p about:r ctx:ctx];
    hg_draw_chip(ctx, r, 15.0, (HgTouch){ h, p, 0.0 });
    hg_text(ctx, s, HG_F_BODY, r.origin.x, cy, w, 0, hg_white(0.88 + 0.12 * h));
    CGContextRestoreGState(ctx);
    return rx - w;
}

- (void)drawSplitMeterAt:(CGFloat)x cy:(CGFloat)cy alpha:(double)a ctx:(CGContextRef)ctx {
    BOOL still = stage.reduced || (!meterActive && act <= 0.0);
    for (int i = 0; i < MB_BARS; i++) {
        MbBarSample s = mb_sample_bar(&you, &call, i, clock, still, mz.x, a);
        CGFloat bx = x + MB_BAR_STEP * (CGFloat)i;
        hg_fill(ctx, CGRectMake(bx, cy - 0.5 - s.you_h, MB_BAR_W, s.you_h), 1.0, hg_rgba(MB_YOU, s.you_a));
        hg_fill(ctx, CGRectMake(bx, cy + 0.5, MB_BAR_W, s.call_h), 1.0, hg_rgba(MB_CALL, s.call_a));
    }
}

- (void)paintHead:(CGContextRef)ctx {
    CGFloat cy = fmin((CGFloat)stage.h.x * 0.5, 22.0);
    CGFloat x = MB_PAD;
    double sw = hg_unit(pz.x);
    double mzt = hg_unit(mz.x);
    double out = hg_unit(1.0 - 2.2 * sw);
    double pza = hg_unit((sw - 0.42) / 0.58);
    CGFloat cw = mb_clock_w(_elapsedSec);
    hg_text(ctx, mb_clock_string(_elapsedSec), HG_F_CLOCK, x, cy, cw + 2.0, -1, hg_white(HG_INK - 0.24 * sw));
    CGFloat mx = x + cw + 10.0;
    if (out > 0.01) {
        [self drawSplitMeterAt:mx cy:cy alpha:out ctx:ctx];
        if (mzt > 0.01) {
            CGFloat ix = mx + mb_meter_w() + 8.0 + 6.0;
            hg_draw_symbol(ctx, @"mic.slash.fill", 11.0, NSFontWeightMedium, ix, cy, hg_rgba(MB_AMBER, out * mzt));
        }
    }
    if (pza > 0.01) {
        hg_text(ctx, @"Paused", HG_F_BODY, x + cw + 9.0, cy, 64.0, -1, hg_rgba(MB_AMBER, pza));
    }
}

- (void)drawTool:(uint32_t)tag rect:(CGRect)r sym:(NSString *)sym symOn:(NSString *)symOn
           label:(NSString *)s labelOn:(NSString *)sOn on:(double)on stop:(BOOL)stop ctx:(CGContextRef)ctx {
    [self addHit:r tag:tag];
    double h = hg_unit(hov[tag].x);
    double p = hg_unit(prs[tag].x);
    CGFloat rad = r.size.height * 0.5;
    CGContextSaveGState(ctx);
    [self sink:1.0 + 0.018 * h - 0.04 * p about:r ctx:ctx];
    if (stop) hg_draw_stop_fill(ctx, r, rad, h, p);
    else hg_draw_chip(ctx, r, rad, (HgTouch){ h, p, on });
    for (int k = 0; k < 2; k++) {
        if (k == 1 && !sOn) continue;
        double a = !sOn ? 1.0 : (k ? hg_unit((on - 0.42) / 0.58) : hg_unit(1.0 - 2.2 * on));
        if (a < 0.01) continue;
        NSString *t = k ? sOn : s;
        CGFloat tw = hg_text_w(t, HG_F_BODY);
        CGFloat iw = stop ? 9.0 : 13.0;
        CGFloat x = CGRectGetMidX(r) - (iw + 6.0 + tw) * 0.5;
        CGFloat cy = CGRectGetMidY(r);
        NSColor *ink = k ? hg_rgba(HG_DARK_INK, 0.95 * a) : hg_white((0.90 + 0.10 * h) * a);
        if (stop) {
            hg_fill(ctx, CGRectMake(x, cy - 4.5, 9.0, 9.0), 2.25, hg_white(0.98));
        } else {
            hg_draw_symbol(ctx, k ? symOn : sym, 12.0, NSFontWeightMedium, x + iw * 0.5, cy, ink);
        }
        hg_text(ctx, t, HG_F_BODY, x + iw + 6.0, cy, tw + 2.0, -1, ink);
    }
    CGContextRestoreGState(ctx);
}

- (void)drawRow:(uint32_t)tag rect:(CGRect)r sym:(NSString *)sym label:(NSString *)s
           done:(NSString *)done doneT:(double)dz ctx:(CGContextRef)ctx {
    [self addHit:r tag:tag];
    double h = hg_unit(hov[tag].x);
    double p = hg_unit(prs[tag].x);
    CGFloat cy = CGRectGetMidY(r);
    if (h + p > 0.01) {
        hg_fill(ctx, r, MB_ROW_R, hg_white(0.14 * h + 0.06 * p));
        if (h > 0.01) hg_stroke(ctx, r, MB_ROW_R, 0.5, hg_white(0.10 * h));
    }
    if (dz < 0.99) {
        hg_draw_symbol(ctx, sym, 12.5, NSFontWeightRegular, 24.0, cy, hg_white((0.74 + 0.24 * h) * (1.0 - dz)));
        hg_text(ctx, s, HG_F_LEAD, 42.0, cy, 208.0, -1, hg_white((0.86 + 0.14 * h) * (1.0 - dz)));
    }
    if (dz > 0.01 && done.length > 0) {
        mb_draw_check(ctx, 24.0, cy, 11.5, (dz - 0.2) / 0.8, hg_rgba(MB_TICK, 1.0));
        hg_text(ctx, done, HG_F_LEAD, 42.0, cy, 208.0, -1, hg_white(0.92 * dz));
    }
}

- (void)paintPart:(double)alpha ctx:(CGContextRef)ctx body:(void (^)(void))body {
    if (alpha <= 0.01) return;
    BOOL prevHits = recordHits;
    if (alpha < 0.35) recordHits = NO;
    CGContextSaveGState(ctx);
    CGContextSetAlpha(ctx, alpha);
    CGContextBeginTransparencyLayer(ctx, NULL);
    body();
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);
    recordHits = prevHits;
}

- (void)paintCard:(CGContextRef)ctx {
    BOOL paused = (_flags & kCapFlagPaused) != 0;
    BOOL muted = (_flags & kCapFlagMuted) != 0;
    CGFloat hw = MB_PAD + mb_head_w(_elapsedSec, paused, muted) + 14.0;
    CGFloat maxTw = MB_CARD_W - 16.0 - hw;
    if (_titleText.length > 0 && maxTw > 12.0) {
        CGFloat tw = fmin(hg_text_w(_titleText, HG_F_LEAD), maxTw);
        double ta = stage.reduced ? 1.0 : hg_ease((stage.w.x - (hw + 20.0)) / 44.0);
        if (ta > 0.01) {
            hg_text_tail(ctx, _titleText, HG_F_LEAD, MB_CARD_W - 16.0 - tw, 22.0, tw, hg_white(0.62 * ta));
        }
    }
    BOOL showSwitches = (_flags & (kCapFlagShowSwitches | kCapFlagPaused | kCapFlagMuted)) != 0;
    double h = stage.reduced ? MB_CARD_H : stage.h.x;
    [self paintPart:mb_unveil(h, 44.0, 76.0) ctx:ctx body:^{
        if (showSwitches) {
            [self drawTool:kCapTagMute rect:mb_card_chip_rect(0) sym:@"mic.fill" symOn:@"mic.slash.fill"
                     label:@"Mute" labelOn:@"Unmute" on:hg_unit(mz.x) stop:NO ctx:ctx];
            [self drawTool:kCapTagPause rect:mb_card_chip_rect(1) sym:@"pause.fill" symOn:@"play.fill"
                     label:@"Pause" labelOn:@"Resume" on:hg_unit(pz.x) stop:NO ctx:ctx];
            [self drawTool:kCapTagStop rect:mb_card_chip_rect(2) sym:nil symOn:nil
                     label:@"Stop" labelOn:nil on:0.0 stop:YES ctx:ctx];
        } else {
            [self drawTool:kCapTagStop rect:mb_card_stop_only_rect() sym:nil symOn:nil
                     label:@"Stop" labelOn:nil on:0.0 stop:YES ctx:ctx];
        }
    }];
    [self paintPart:mb_unveil(h, 84.0, 100.0) ctx:ctx body:^{
        hg_fill(ctx, CGRectMake(16.0, MB_HAIR_Y, MB_CARD_W - 32.0, 0.5), 0.0, hg_white(HG_HAIR));
    }];
    [self paintPart:mb_unveil(h, 94.0, 122.0) ctx:ctx body:^{
        [self drawRow:kCapTagCopyPrompt rect:mb_card_row_rect(0) sym:@"terminal"
                label:@"Copy agent prompt" done:@"Copied" doneT:hg_unit(cp.x) ctx:ctx];
    }];
    [self paintPart:mb_unveil(h, 126.0, 154.0) ctx:ctx body:^{
        [self drawRow:kCapTagCopy rect:mb_card_row_rect(1) sym:@"doc.on.doc|square.on.square"
                label:@"Copy transcript" done:@"Copied" doneT:hg_unit(ct.x) ctx:ctx];
    }];
    [self paintPart:mb_unveil(h, 158.0, 186.0) ctx:ctx body:^{
        [self drawRow:kCapTagOpen rect:mb_card_row_rect(2) sym:@"arrow.up.forward.square"
                label:@"Open in Hex" done:@"" doneT:0.0 ctx:ctx];
    }];
}

- (void)paintSaved:(CGFloat)w ctx:(CGContextRef)ctx {
    CGFloat cy = 22.0;
    CGFloat rx = w - 7.0;
    mb_draw_badge(ctx, 23.0, cy, hg_unit(q[MB_SAVED].x), stage.reduced);
    NSString *t = _titleText.length > 0 ? _titleText : @"Meeting";
    CGFloat tw = fmin(200.0, hg_text_w(t, HG_F_BODY));
    hg_text(ctx, t, HG_F_BODY, 41.0, cy, tw + 1.0, -1, hg_white(HG_INK));
    hg_text(ctx, mb_clock_string(_elapsedSec), HG_F_CLOCK, 41.0 + tw + 7.0, cy, 72.0, -1, hg_white(0.62));

    [self drawRoundChip:kCapTagDismiss cx:rx - 15.0 cy:cy sym:@"xmark" pt:10.0 quiet:YES ctx:ctx];
    mb_draw_ring(ctx, rx - 15.0, cy, 11.0, 1.25, _stayLeft / MB_READY_STAY, hg_white(0.12), hg_white(0.50));
    [self drawRoundChip:kCapTagOpen cx:rx - 50.0 cy:cy sym:@"arrow.up.forward" pt:12.0 quiet:NO ctx:ctx];

    double ctz = hg_unit(ct.x);
    CGRect cr = CGRectMake(rx - 86.0 - 15.0, cy - 15.0, 30.0, 30.0);
    [self addHit:cr tag:kCapTagCopy];
    CGContextSaveGState(ctx);
    double ch = hg_unit(hov[kCapTagCopy].x);
    double cpr = hg_unit(prs[kCapTagCopy].x);
    [self sink:1.0 + 0.03 * ch - 0.06 * cpr about:cr ctx:ctx];
    hg_draw_chip(ctx, cr, 15.0, (HgTouch){ ch, cpr, 0.0 });
    if (ctz < 0.99) {
        hg_draw_symbol(ctx, @"doc.on.doc|square.on.square", 12.0, NSFontWeightMedium,
                       rx - 86.0, cy, hg_white((0.90 + 0.08 * ch) * (1.0 - ctz)));
    }
    if (ctz > 0.01) {
        mb_draw_check(ctx, rx - 86.0, cy, 11.5, (ctz - 0.2) / 0.8, hg_rgba(MB_TICK, 1.0));
    }
    CGContextRestoreGState(ctx);

    double cpz = hg_unit(cp.x);
    CGFloat bw = mb_solid_w(@"Copy prompt") + 20.0;
    CGRect pr = CGRectMake(rx - 107.0 - bw, cy - 16.0, bw, 32.0);
    [self addHit:pr tag:kCapTagCopyPrompt];
    CGContextSaveGState(ctx);
    double ph = hg_unit(hov[kCapTagCopyPrompt].x);
    double pp = hg_unit(prs[kCapTagCopyPrompt].x);
    [self sink:1.0 + 0.02 * ph - 0.035 * pp about:pr ctx:ctx];
    hg_draw_primary_fill(ctx, pr, 16.0, ph, pp);
    if (cpz < 0.99) {
        hg_draw_symbol(ctx, @"terminal", 12.5, NSFontWeightMedium, pr.origin.x + 22.0, cy,
                       hg_rgba(HG_DARK_INK, 0.85 * (1.0 - cpz)));
        hg_text(ctx, @"Copy prompt", HG_F_STRONG, pr.origin.x + 35.0, cy, 120.0, -1,
                hg_rgba(HG_DARK_INK, 0.95 * (1.0 - cpz)));
    }
    if (cpz > 0.01) {
        CGFloat cw = hg_text_w(@"Copied", HG_F_STRONG);
        CGFloat x0 = CGRectGetMidX(pr) - (cw + 18.0) * 0.5;
        mb_draw_check(ctx, x0 + 6.0, cy, 11.5, (cpz - 0.2) / 0.8, hg_rgba(MB_TICK_DARK, 1.0));
        hg_text(ctx, @"Copied", HG_F_STRONG, x0 + 18.0, cy, 80.0, -1, hg_rgba(HG_DARK_INK, 0.95 * cpz));
    }
    CGContextRestoreGState(ctx);
}

- (void)paintBarGroup:(int)g span:(CGFloat)w ctx:(CGContextRef)ctx {
    CGFloat cy = 22.0;
    CGFloat rx = w - 7.0;
    switch (g) {
    case MB_OFFER: {
        hg_draw_symbol(ctx, @"video.fill", 13.5, NSFontWeightMedium, 25.0, cy, hg_white(0.86));
        [self drawRoundChip:kCapTagDismiss cx:rx - 15.0 cy:cy sym:@"xmark" pt:11.5 quiet:YES ctx:ctx];
        rx = [self drawPrimary:kCapTagRecord right:rx - 35.0 cy:cy label:@"Record" ctx:ctx];
        if (_subtitleText.length > 0) {
            [self drawRoundChip:kCapTagOfferMore cx:rx - 21.0 cy:cy sym:@"ellipsis" pt:13.0 quiet:NO ctx:ctx];
            rx -= 36.0;
        }
        hg_text(ctx, _titleText, HG_F_BODY, 46.0, cy, fmax(20.0, rx - 16.0 - 46.0 + 1.0), -1, hg_white(HG_INK));
        break;
    }
    case MB_RULES: {
        NSString *from = _subtitleText.length > 0 ? _subtitleText : _titleText;
        [self drawRoundChip:kCapTagOfferCancel cx:22.0 cy:cy sym:@"chevron.left" pt:12.0 quiet:YES ctx:ctx];
        rx = w - 6.0;
        if ((_flags & kCapFlagOfferCanAlways) != 0) {
            rx = [self drawPrimary:kCapTagAlways right:rx cy:cy label:@"Always record" ctx:ctx] - 6.0;
        }
        rx = [self drawSoft:kCapTagNever right:rx cy:cy label:@"Don\u2019t offer" ctx:ctx];
        hg_text(ctx, from, HG_F_BODY, 42.0, cy, fmax(20.0, rx - 16.0 - 42.0 + 1.0), -1, hg_white(HG_INK));
        break;
    }
    case MB_SAVING:
        hg_text(ctx, @"Saving transcript\u2026", HG_F_LEAD, 0.0, cy, w, 0, hg_white(HG_INK));
        break;
    case MB_SAVED:
        [self paintSaved:w ctx:ctx];
        break;
    case MB_ENDED: {
        BOOL hasCd = _countdownRem > 0.0;
        double frac = hasCd ? (_countdownRem / MB_AUTO_STOP_GRACE) : 1.0;
        mb_draw_ring(ctx, 23.0, cy, 8.0, 2.0, frac, hg_white(0.18), hg_white(hasCd ? 0.94 : 0.45));
        CGFloat tw = hg_text_w(@"Call ended", HG_F_BODY);
        hg_text(ctx, @"Call ended", HG_F_BODY, 42.0, cy, tw + 2.0, -1, hg_white(HG_INK));
        NSString *sub = hasCd ? [NSString stringWithFormat:@"Stops in %d s", (int)fmax(1.0, ceil(_countdownRem))]
                              : @"Still recording";
        hg_text(ctx, sub, HG_F_LEAD, 42.0 + tw + 7.0, cy, 120.0, -1, hg_white(0.70));
        CGFloat sw = mb_solid_w(@"Stop now");
        CGRect sr = CGRectMake(w - 6.0 - sw, cy - 16.0, sw, 32.0);
        [self addHit:sr tag:kCapTagStop];
        CGContextSaveGState(ctx);
        double sh = hg_unit(hov[kCapTagStop].x);
        double sp = hg_unit(prs[kCapTagStop].x);
        [self sink:1.0 + 0.02 * sh - 0.035 * sp about:sr ctx:ctx];
        hg_draw_stop_fill(ctx, sr, 16.0, sh, sp);
        hg_text(ctx, @"Stop now", HG_F_STRONG, sr.origin.x, cy, sw, 0, hg_white(0.98));
        CGContextRestoreGState(ctx);
        [self drawSoft:kCapTagKeep right:sr.origin.x - 6.0 cy:cy label:@"Keep recording" ctx:ctx];
        break;
    }
    case MB_REMIND: {
        hg_draw_symbol(ctx, @"calendar", 14.0, NSFontWeightMedium, 25.0, cy, hg_white(0.86));
        CGFloat tw = fmin(200.0, hg_text_w(_titleText, HG_F_BODY));
        hg_text(ctx, _titleText, HG_F_BODY, 46.0, cy, tw + 1.0, -1, hg_white(HG_INK));
        if (_subtitleText.length > 0) {
            CGFloat dw = fmin(120.0, hg_text_w(_subtitleText, HG_F_LEAD));
            hg_text(ctx, _subtitleText, HG_F_LEAD, 46.0 + tw + 7.0, cy, dw + 1.0, -1, hg_white(0.70));
        }
        [self drawRoundChip:kCapTagDismiss cx:rx - 15.0 cy:cy sym:@"xmark" pt:11.5 quiet:YES ctx:ctx];
        rx = [self drawPrimary:kCapTagRecord right:rx - 35.0 cy:cy label:@"Record" ctx:ctx];
        if (_urlText.length > 0) {
            [self drawSoft:kCapTagJoin right:rx - 6.0 cy:cy label:@"Join" ctx:ctx];
        }
        break;
    }
    default:
        break;
    }
}

- (void)paintPillInContext:(CGContextRef)ctx dpp:(CGFloat)dpp {
    CGFloat prevDpp = hg_screen_dpp;
    hg_screen_dpp = dpp;
    hitCount = 0;
    int mode = [self activeMode];
    CGFloat pw = (CGFloat)stage.w.x;
    BOOL right = (_corner == 1 || _corner == 3);
    BOOL hasCd = _countdownRem > 0.0 || _countdownSec > 0;
    for (int g = 0; g < MB_GROUPS; g++) {
        double qv = hg_unit(q[g].x);
        if (qv <= 0.004) continue;
        double a = ac_look_alpha(qv);
        BOOL isActive = !stage.leaving && (g == mode || (g == MB_CARD && mode == MB_HEAD && _expanded));
        recordHits = isActive && qv > 0.35;
        CGContextSaveGState(ctx);
        if (a < 0.999) {
            CGContextSetAlpha(ctx, a);
            CGContextBeginTransparencyLayer(ctx, NULL);
        }
        if (g == MB_HEAD) {
            hitToPill = CGAffineTransformIdentity;
            [self paintHead:ctx];
        } else if (g == MB_CARD) {
            CGFloat ox = right ? (pw - MB_CARD_W) : 0.0;
            hitToPill = CGAffineTransformMakeTranslation(ox, 0.0);
            CGContextTranslateCTM(ctx, ox, 0.0);
            [self paintCard:ctx];
        } else {
            CGFloat span = mb_group_span(g, _flags, _elapsedSec, hasCd, _titleText, _subtitleText, _urlText);
            CGFloat f = stage.reduced ? 1.0 : (CGFloat)(ac_fit(pw, span) * ac_look_scale(qv));
            CGAffineTransform t = CGAffineTransformMakeTranslation(pw * 0.5, 22.0);
            t = CGAffineTransformScale(t, f, f);
            t = CGAffineTransformTranslate(t, -span * 0.5, -22.0);
            hitToPill = t;
            CGContextConcatCTM(ctx, t);
            [self paintBarGroup:g span:span ctx:ctx];
        }
        if (a < 0.999) CGContextEndTransparencyLayer(ctx);
        CGContextRestoreGState(ctx);
    }
    recordHits = NO;
    hg_screen_dpp = prevDpp;
}

@end

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_meeting_capsule(uint64_t kind, BOOL expanded, BOOL dark, uint64_t flags,
                                 uint64_t elapsed_sec, uint64_t countdown_sec,
                                 float level, double phase,
                                 NSString *title, NSString *subtitle, NSString *url) {
    (void)dark; // all v2 states are dark glass
    NSString *t = title ?: @"";
    NSString *s = subtitle ?: @"";
    NSString *u = url ?: @"";
    uint64_t nf = (kind == MC_KIND_OFFER) ? (flags & kCapFlagOfferMask) : (flags & kCapFlagMask);
    NSSize sz = mb_compute_size(kind, expanded, nf, elapsed_sec, countdown_sec > 0, t, s, u);
    HexCapsuleSurfaceView *v = [[HexCapsuleSurfaceView alloc] initWithFrame:NSMakeRect(0.0, 0.0, sz.width, sz.height)];
    v.snapshotMode = YES;
    v.kind = kind;
    v.corner = 1;
    v.flags = nf;
    v.expanded = expanded;
    v.targetSize = sz;
    v.elapsedSec = elapsed_sec;
    v.countdownSec = countdown_sec;
    v.countdownRem = (double)countdown_sec;
    v.stayLeft = MB_READY_STAY;
    v.titleText = t;
    v.subtitleText = s;
    v.urlText = u;
    v.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    v->clock = phase;
    if (kind == MC_KIND_RECORDING && !(nf & kCapFlagPaused)) {
        float lv = cap_clamp_level(level);
        for (int i = 0; i < 16; i++) {
            hg_meter_feed(&v->you, (nf & kCapFlagMuted) ? 0.0 : lv);
            hg_meter_feed(&v->call, lv * 0.5);
            hg_meter_step(&v->you, 1.0 / 60.0);
            hg_meter_step(&v->call, 1.0 / 60.0);
        }
    }
    [v snapAll];
    v.layer.contentsScale = 2.0;
    NSView *wrap = [[NSView alloc] initWithFrame:v.bounds];
    wrap.wantsLayer = YES;
    wrap.layer.backgroundColor = nil;
    wrap.layer.opaque = NO;
    wrap.layer.contentsScale = 2.0;
    wrap.appearance = v.appearance;
    [wrap addSubview:v];
    v.needsDisplay = YES;
    [v.layer setNeedsDisplay];
    [wrap displayIfNeeded];
    [v.layer displayIfNeeded];
    return wrap;
}
#endif

#endif
