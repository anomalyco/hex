// Screenshot Editor v4: bottom-bar layout & drawing, full panel/stage/zoom/pan layout, and plate dispatch.
// All layout rects inside SeLayout (plate[], copy, stage, image) are panel-local; use se_plate_at() for view space.
#ifndef HEX_SHOT_EDITOR_BOTTOM_H
#define HEX_SHOT_EDITOR_BOTTOM_H

#import "shot_editor_toolbar.h"

static inline CGFloat se_clear_w(void) { return se_plate_w(se_chip_w(@"Clear")); }
static inline CGFloat se_zoom_w(void) {
    return fmax(82.0, se_plate_w(10.0 + hg_text_w(@"400%", HG_F_CLOCK) + 6.0 + SE_CHEV_W + 10.0));
}
static inline CGFloat se_send_w(void) {
    return se_plate_w(10.0 + 16.0 + 6.0 + hg_text_w(@"Send", HG_F_BODY) + 12.0);
}
static inline CGFloat se_bot_left_w(CGFloat clearW, CGFloat zoomW, CGFloat gap) {
    return SE_TOOLS_H + gap + clearW + gap + zoomW;
}
static inline CGFloat se_bot_right_w(CGFloat sendW, BOOL narrate, CGFloat gap) {
    return SE_TOOLS_H + (narrate ? gap + SE_TOOLS_H : 0.0) + gap + sendW;
}

// Bottom bar: [Trash] [Clear] [Zoom]   [Undo|Redo] (centered)   [Pin] [Narrate?] [Send].
// Keeps >= 16 pt clearance on each side of centered History; collapses Clear/Send, then tightens gap 8 -> 4 -> 2.
static inline void se_layout_bottom_bar(SeLayout *l, const SeState *st, CGFloat pw, CGFloat ph) {
    const CGFloat kClearance = 16.0;
    CGFloat y = ph - SE_PAD - SE_TOOLS_H;
    CGFloat histW = se_plate_w(2.0 * SE_ROW_COMPACT);
    CGFloat hx = round((pw - histW) * 0.5);
    l->showHistory = YES;
    l->plate[SE_PLATE_HISTORY] = CGRectMake(hx, y, histW, SE_TOOLS_H);

    CGFloat leftAvail = fmax(0.0, hx - kClearance - SE_PAD);
    CGFloat rightAvail = fmax(0.0, (pw - SE_PAD) - (hx + histW + kClearance));
    CGFloat fullClear = se_clear_w(), zoomW = se_zoom_w(), fullSend = se_send_w();
    BOOL narrate = st->narrateAvailable;
    BOOL cClear = NO, cSend = NO;
    CGFloat gap = SE_PLATE_GAP;

    if (se_bot_left_w(fullClear, zoomW, gap) > leftAvail) cClear = YES;
    if (se_bot_right_w(fullSend, narrate, gap) > rightAvail) cSend = YES;
    CGFloat clearW = cClear ? SE_TOOLS_H : fullClear;
    CGFloat sendW = cSend ? SE_TOOLS_H : fullSend;
    if (se_bot_left_w(clearW, zoomW, gap) > leftAvail || se_bot_right_w(sendW, narrate, gap) > rightAvail) gap = 4.0;
    if (se_bot_left_w(clearW, zoomW, gap) > leftAvail || se_bot_right_w(sendW, narrate, gap) > rightAvail) gap = 2.0;

    l->compactClear = cClear;
    l->compactSend = cSend;
    l->botGap = gap;

    CGFloat x = SE_PAD;
    l->plate[SE_PLATE_TRASH] = CGRectMake(x, y, SE_TOOLS_H, SE_TOOLS_H);
    x += SE_TOOLS_H + gap;
    l->plate[SE_PLATE_CLEAR] = CGRectMake(x, y, clearW, SE_TOOLS_H);
    x += clearW + gap;
    l->plate[SE_PLATE_ZOOM] = CGRectMake(x, y, zoomW, SE_TOOLS_H);

    CGFloat rx = pw - SE_PAD;
    rx -= sendW;
    l->plate[SE_PLATE_SEND] = CGRectMake(rx, y, sendW, SE_TOOLS_H);
    if (narrate) {
        rx -= gap + SE_TOOLS_H;
        l->plate[SE_PLATE_NARRATE] = CGRectMake(rx, y, SE_TOOLS_H, SE_TOOLS_H);
    } else {
        l->plate[SE_PLATE_NARRATE] = CGRectZero;
    }
    rx -= gap + SE_TOOLS_H;
    l->plate[SE_PLATE_PIN] = CGRectMake(rx, y, SE_TOOLS_H, SE_TOOLS_H);
}

static inline CGPoint se_clamp_pan(CGPoint pan, CGSize stageSz, CGSize imageSz) {
    CGFloat px = isfinite(pan.x) ? pan.x : 0.0;
    CGFloat py = isfinite(pan.y) ? pan.y : 0.0;
    CGFloat mx = imageSz.width > stageSz.width ? (imageSz.width - stageSz.width) * 0.5 : 0.0;
    CGFloat my = imageSz.height > stageSz.height ? (imageSz.height - stageSz.height) * 0.5 : 0.0;
    return CGPointMake(mx > 0.0 ? fmin(fmax(px, -mx), mx) : 0.0,
                       my > 0.0 ? fmin(fmax(py, -my), my) : 0.0);
}

static const CGFloat SE_MIN_H = 380.0;

// Narrowest panel width that keeps the full top toolbar (including the tool-invariant
// options budget and a 1-mark badge) on a single row without wrapping or collapsing labels.
static inline CGFloat se_single_row_min_w(void) {
    CGFloat need = se_top_row_need(se_marks_btn_w(1, NO), se_save_w(), se_copy_w(), SE_PLATE_GAP);
    return ceil(2.0 * SE_PAD + need + SE_PLATE_GAP + se_plate_w(se_max_options_w()));
}

// Dynamic initial Shot Editor window frame (Hex #4267), centered on `visibleFrame`.
// Tiny shots (logical width < SE_TINY_SHOT_PT) target up to 2x; larger shots fit at <= 1x.
static inline CGRect se_initial_window_frame(CGSize shotPx, CGFloat shotScale, CGRect visibleFrame) {
    if (!isfinite(visibleFrame.origin.x) || !isfinite(visibleFrame.origin.y) ||
        !isfinite(visibleFrame.size.width) || !isfinite(visibleFrame.size.height) ||
        visibleFrame.size.width <= 0.0 || visibleFrame.size.height <= 0.0) {
        return CGRectMake(0.0, 0.0, 960.0, 640.0);
    }
    CGFloat vw = visibleFrame.size.width, vh = visibleFrame.size.height;
    CGFloat marginX = vw < 1024.0 ? 24.0 : SE_MARGIN;
    CGFloat marginY = vh < 700.0 ? 24.0 : SE_MARGIN;
    CGFloat availW = vw > 2.0 * marginX + 1.0 ? vw - 2.0 * marginX : vw;
    CGFloat availH = vh > 2.0 * marginY + 1.0 ? vh - 2.0 * marginY : vh;

    CGFloat scale = se_clamp_dpi_scale(shotScale);
    CGFloat imgW = (isfinite(shotPx.width) && shotPx.width > 0.0) ? shotPx.width : 1.0;
    CGFloat imgH = (isfinite(shotPx.height) && shotPx.height > 0.0) ? shotPx.height : 1.0;
    CGFloat logW = fmax(imgW / scale, 1.0);
    CGFloat logH = fmax(imgH / scale, 1.0);
    CGFloat cap = (logW < SE_TINY_SHOT_PT) ? 2.0 : 1.0;

    CGFloat minW = fmin(SE_MIN_W, availW);
    CGFloat prefMinW = fmin(fmax(se_single_row_min_w(), minW), availW);
    CGFloat minH = fmin(SE_MIN_H, availH);
    CGFloat botRes = SE_PAD + SE_TOOLS_H + SE_GAP;
    CGFloat topRes1 = SE_PAD + SE_TOOLS_H + SE_GAP;
    CGFloat roomW = fmax(availW - 2.0 * SE_PAD, 1.0);
    CGFloat budgetOpt = se_max_options_w();

    // First pass assumes a single-row top bar; if options wrap at the resulting width,
    // re-fit vertically with the wrapped second-row reserve (+ SE_SUBROW_GAP + SE_TOOLS_H).
    CGFloat topRes = topRes1;
    CGFloat pw = prefMinW, dispH = 1.0;
    for (int pass = 0; pass < 2; pass++) {
        CGFloat roomH = fmax(availH - topRes - botRes, 1.0);
        CGFloat fit = fmin(fmin(roomW / logW, roomH / logH), cap);
        CGFloat dispW = fmax(round(logW * fit), 1.0);
        dispH = fmax(round(logH * fit), 1.0);
        pw = fmin(fmax(dispW + 2.0 * SE_PAD, prefMinW), availW);
        SeLayout probe;
        memset(&probe, 0, sizeof(probe));
        se_layout_top_bar(&probe, pw, 0, budgetOpt, budgetOpt);
        CGFloat nextTop = topRes1 + (probe.optionsWrapped ? SE_SUBROW_GAP + SE_TOOLS_H : 0.0);
        if (fabs(nextTop - topRes) < 0.5) break;
        topRes = nextTop;
    }
    pw = fmin(fmax(round(pw), minW), availW);
    CGFloat ph = fmin(fmax(round(dispH + topRes + botRes), minH), availH);
    CGFloat x = visibleFrame.origin.x + round((vw - pw) * 0.5);
    CGFloat y = visibleFrame.origin.y + round((vh - ph) * 0.5);
    return CGRectMake(x, y, pw, ph);
}

static inline SeLayout se_compute_layout(const SeState *st, NSArray<SeMark *> *marks, CGSize bounds, CGSize shotPx) {
    SeLayout l;
    memset(&l, 0, sizeof(l));
    CGFloat sw = fmax(bounds.width, 1.0), sh = fmax(bounds.height, 1.0);
    CGFloat imgW = fmax(shotPx.width, 1.0), imgH = fmax(shotPx.height, 1.0);
    l.shotPx = CGSizeMake(imgW, imgH);
    l.scale = se_clamp_dpi_scale(st->shotScale);
    CGFloat native = 1.0 / l.scale;
    l.viewport = (st->tool != SE_TOOL_CROP && st->hasCrop && st->crop.size.width > 1.0 && st->crop.size.height > 1.0)
        ? st->crop : CGRectMake(0.0, 0.0, imgW, imgH);
    CGFloat vw = l.viewport.size.width, vh = l.viewport.size.height;
    CGFloat logW = vw * native, logH = vh * native;
    l.cropPad = (st->tool == SE_TOOL_CROP) ? SE_CROP_PAD : 0.0;
    CGFloat optW = se_options_w_for(se_active_tool(st, marks), se_active_style(st, marks));
    CGFloat budgetOpt = se_max_options_w();
    CGFloat cap = (logW < SE_TINY_SHOT_PT) ? 2.0 : 1.0;
    BOOL snapCapped2x = NO;

    if (st->hasWindow) {
        l.panel = CGRectMake(0.0, 0.0, sw, sh);
    } else {
        CGFloat botRes = SE_PAD + SE_TOOLS_H + SE_GAP;
        CGFloat topRes1 = SE_PAD + SE_TOOLS_H + SE_GAP;
        CGFloat minPanel = fmin(fmin(fmax(sw - 2.0 * SE_PAD, SE_MIN_W), SE_MARKUP_W), sw);
        CGFloat maxPanelW = fmax(sw - 2.0 * SE_MARGIN, minPanel);
        CGFloat maxPanelH = fmax(sh - 2.0 * SE_MARGIN, 1.0);
        CGFloat sideExtra = (st->sidebarOpen && maxPanelW > SE_SIDEBAR_OVERLAY_W) ? (SE_SIDEBAR_W + SE_GAP) : 0.0;
        CGFloat roomW = fmax(maxPanelW - 2.0 * SE_PAD - sideExtra, 1.0);
        CGFloat roomH = fmax(maxPanelH - topRes1 - botRes, 1.0);
        CGFloat rawEst = fmin(roomW / fmax(logW, 1.0), roomH / fmax(logH, 1.0));
        snapCapped2x = (logW < SE_TINY_SHOT_PT && rawEst > 2.0);
        CGFloat estZoom = fmin(fmax(fmin(rawEst, cap), SE_ZOOM_MIN), SE_ZOOM_MAX);
        CGFloat estW = fmax(round(logW * estZoom), 1.0);
        CGFloat estH = fmax(round(logH * estZoom), 1.0);
        CGFloat pw = fmin(sw, fmax(estW + sideExtra + 2.0 * SE_PAD, minPanel));
        se_layout_top_bar(&l, pw, marks.count, optW, budgetOpt);
        CGFloat topRes = SE_PAD + SE_TOOLS_H + (l.optionsWrapped ? SE_SUBROW_GAP + SE_TOOLS_H : 0.0) + SE_GAP;
        CGFloat minStageH = st->sidebarOpen ? 260.0 : 1.0;
        CGFloat ph = fmin(sh, topRes + fmax(estH, minStageH) + botRes);
        if (sh > 2.0 * SE_MARGIN + topRes + botRes + 40.0) ph = fmin(ph, sh - 2.0 * SE_MARGIN);
        l.panel = CGRectMake(round(fmax(0.0, (sw - pw) * 0.5)), round(fmax(0.0, (sh - ph) * 0.5)), pw, ph);
    }

    CGFloat pw = l.panel.size.width, ph = l.panel.size.height;
    se_layout_top_bar(&l, pw, marks.count, optW, budgetOpt);
    se_layout_bottom_bar(&l, st, pw, ph);

    l.topReserve = SE_PAD + SE_TOOLS_H + (l.optionsWrapped ? SE_SUBROW_GAP + SE_TOOLS_H : 0.0) + SE_GAP;
    l.botReserve = SE_PAD + SE_TOOLS_H + SE_GAP;
    l.sidebarOverlay = st->sidebarOpen && pw <= SE_SIDEBAR_OVERLAY_W;
    l.plate[SE_PLATE_SIDEBAR] = st->sidebarOpen
        ? CGRectMake(SE_PAD, l.topReserve, SE_SIDEBAR_W, fmax(0.0, ph - l.topReserve - l.botReserve))
        : CGRectZero;

    CGFloat sideShift = (st->sidebarOpen && !l.sidebarOverlay) ? (SE_SIDEBAR_W + SE_GAP) : 0.0;
    CGFloat sx = SE_PAD + l.cropPad + sideShift;
    CGFloat sy = l.topReserve + l.cropPad;
    CGFloat stageW = fmax((pw - SE_PAD - l.cropPad) - sx, 1.0);
    CGFloat stageH = fmax((ph - l.botReserve - l.cropPad) - sy, 1.0);
    l.stage = CGRectMake(sx, sy, stageW, stageH);

    CGFloat rawFitZoom = fmin(stageW / fmax(logW, 1.0), stageH / fmax(logH, 1.0));
    CGFloat fitZoom = fmin(fmax(fmin(rawFitZoom, cap), SE_ZOOM_MIN), SE_ZOOM_MAX);
    l.capped2x = (logW < SE_TINY_SHOT_PT && (rawFitZoom > 2.0 || (snapCapped2x && fitZoom >= 2.0 - 1e-6)));
    l.fitPct = (NSInteger)llround(fitZoom * 100.0);
    l.effZoom = (st->zoomMode == SE_ZOOM_FIT) ? fitZoom : fmin(fmax(st->zoom, SE_ZOOM_MIN), SE_ZOOM_MAX);
    l.zoomPct = (NSInteger)llround(l.effZoom * 100.0);
    l.baseFit = fitZoom * native;
    l.fit = l.effZoom * native;

    CGFloat iw = vw * l.fit, ih = vh * l.fit;
    CGPoint clampedPan = se_clamp_pan(st->pan, l.stage.size, CGSizeMake(iw, ih));
    l.image = CGRectMake(round(CGRectGetMidX(l.stage) - iw * 0.5 + clampedPan.x),
                         round(CGRectGetMidY(l.stage) - ih * 0.5 + clampedPan.y),
                         iw, ih);
    return l;
}

static inline void se_draw_bottom_plate(CGContextRef ctx, int which, const SeState *st, NSArray<SeMark *> *marks,
                                        SeLayout l, CGRect plate, SeHitList *hits) {
    CGFloat mid = CGRectGetMidY(plate);
    CGRect inner = CGRectInset(plate, SE_PLATE_IN, SE_PLATE_IN);
    switch (which) {
        case SE_PLATE_TRASH: {
            BOOL en = st->hasFile;
            se_hit_add(hits, plate, SE_HIT_TRASH, en, YES);
            if (!ctx) return;
            BOOL hov = en && st->hoverTag == SE_HIT_TRASH;
            if (hov) hg_fill(ctx, inner, inner.size.height * 0.5, hg_rgba(HG_RED, st->dark ? 0.20 : 0.14));
            NSColor *ink = !en ? hg_ink(st->dark, HG_INK_3)
                         : (hov ? hg_rgba(HG_RED, 1.0) : hg_control_ink(HG_QUIET, (HgTouch){ 0.0, 0.0, 0.0 }, NO, st->dark));
            se_draw_icon(ctx, SE_IC_TRASH, CGRectGetMidX(inner), mid, 13.5, ink);
            break;
        }
        case SE_PLATE_CLEAR: {
            BOOL en = marks.count > 0 || st->hasCrop;
            se_hit_add(hits, plate, SE_HIT_CLEAR, en, YES);
            if (!ctx) return;
            HgTouch t = { en && st->hoverTag == SE_HIT_CLEAR, 0.0, 0.0 };
            hg_draw_control(ctx, inner, inner.size.height * 0.5, HG_QUIET, t, st->dark);
            NSColor *ink = en ? hg_control_ink(HG_QUIET, t, NO, st->dark) : hg_ink(st->dark, HG_INK_3);
            if (l.compactClear) se_draw_icon(ctx, SE_IC_RESET, CGRectGetMidX(inner), mid, 13.5, ink);
            else hg_text(ctx, @"Clear", HG_F_BODY, inner.origin.x, mid, inner.size.width, 0, ink);
            break;
        }
        case SE_PLATE_ZOOM: {
            se_hit_add(hits, plate, SE_HIT_ZOOM, YES, YES);
            if (!ctx) return;
            HgTouch t = { st->hoverTag == SE_HIT_ZOOM, 0.0, st->popup == SE_POPUP_ZOOM ? 1.0 : 0.0 };
            hg_draw_control(ctx, inner, inner.size.height * 0.5, HG_QUIET, t, st->dark);
            NSColor *ink = hg_control_ink(HG_QUIET, t, NO, st->dark);
            NSString *label = [NSString stringWithFormat:@"%ld%%", (long)l.zoomPct];
            CGFloat lw = hg_text_w(label, HG_F_CLOCK);
            CGFloat x = inner.origin.x + round((inner.size.width - (lw + 6.0 + SE_CHEV_W)) * 0.5);
            hg_text(ctx, label, HG_F_CLOCK, x, mid, lw + 1.0, -1, ink);
            hg_draw_symbol(ctx, se_symbol(SE_IC_CHEVRON_DOWN), 8.0, NSFontWeightSemibold,
                           x + lw + 6.0 + SE_CHEV_W * 0.5, mid + 0.5, hg_ink(st->dark, 0.5));
            break;
        }
        case SE_PLATE_HISTORY: {
            CGRect b = CGRectMake(plate.origin.x + SE_PLATE_IN, mid - SE_ROW_COMPACT * 0.5, SE_ROW_COMPACT, SE_ROW_COMPACT);
            se_draw_button(ctx, st, b, SE_HIT_UNDO, SE_IC_UNDO, NO, st->canUndo, hits);
            b.origin.x += SE_ROW_COMPACT;
            se_draw_button(ctx, st, b, SE_HIT_REDO, SE_IC_REDO, NO, st->canRedo, hits);
            break;
        }
        case SE_PLATE_PIN:
            se_draw_solo_icon_plate(ctx, st, plate, SE_HIT_PIN, SE_IC_PIN, st->pinned, YES, hits);
            break;
        case SE_PLATE_NARRATE:
            if (st->narrateAvailable) se_draw_solo_icon_plate(ctx, st, plate, SE_HIT_NARRATE, SE_IC_MIC, NO, YES, hits);
            break;
        case SE_PLATE_SEND: {
            se_hit_add(hits, plate, SE_HIT_SEND, YES, YES);
            if (!ctx) return;
            HgTouch t = { st->hoverTag == SE_HIT_SEND, 0.0, st->popup == SE_POPUP_SEND ? 1.0 : 0.0 };
            hg_draw_control(ctx, inner, inner.size.height * 0.5, HG_QUIET, t, st->dark);
            NSColor *ink = hg_control_ink(HG_QUIET, t, NO, st->dark);
            if (l.compactSend) {
                se_draw_icon(ctx, SE_IC_OPENCODE, CGRectGetMidX(inner), mid, 13.5, ink);
            } else {
                CGFloat lw = hg_text_w(@"Send", HG_F_BODY);
                CGFloat x = inner.origin.x + round((inner.size.width - (16.0 + 6.0 + lw)) * 0.5);
                se_draw_icon(ctx, SE_IC_OPENCODE, x + 8.0, mid, 13.5, ink);
                hg_text(ctx, @"Send", HG_F_BODY, x + 22.0, mid, lw + 1.0, -1, ink);
            }
            break;
        }
        default:
            break;
    }
}

// Dispatches top and bottom bar plates; SE_PLATE_SIDEBAR is a no-op (drawn via se_draw_sidebar in shot_editor_mac.m).
static inline void se_draw_plate(CGContextRef ctx, int which, const SeState *st, NSArray<SeMark *> *marks,
                                 SeLayout l, SeHitList *hits, CGRect outTriggers[SE_PK_COUNT], CGRect *outSliderTrack) {
    if (which <= SE_PLATE_SIDEBAR || which >= SE_PLATE_COUNT) return;
    CGRect plate = se_plate_at(l, which);
    if (CGRectIsEmpty(plate)) return;
    if (which <= SE_PLATE_SHORTCUTS) {
        se_draw_top_plate(ctx, which, st, marks, l, plate, hits, outTriggers, outSliderTrack);
    } else {
        se_draw_bottom_plate(ctx, which, st, marks, l, plate, hits);
    }
}

#endif // HEX_SHOT_EDITOR_BOTTOM_H
