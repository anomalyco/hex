// The recording HUD's live bar, its processing pill, and the setup card's menus: microphone, camera and options.
#ifndef HEX_REC_HUD_MENUS_H
#define HEX_REC_HUD_MENUS_H

#import "rec_hud_views.h"

static const CGFloat RH_MENU_GAP = 8.0, RH_DEV_W = 244.0, RH_OPT_W = 282.0, RH_DEV_H = 32.0, RH_OPT_H = 36.0;
static const CGFloat RH_HEAD_H = 28.0, RH_RULE_H = 13.0, RH_OPT_RISE = 0.0, RH_INSET = 10.0; // Options shares the card's top edge
static const CGFloat RH_OPT_H_TOTAL = 2.0 * 6.0 + 2.0 * 28.0 + 9.0 * 36.0 + 2.0 * 13.0; // 418
static const CGFloat RH_TRACK_W = 34.0, RH_TRACK_H = 20.0;

// ---- Live bar: stop and the time, the voice, what is being recorded, and a grip ----
static inline NSString *rh_clock(uint64_t ms) {
    return [NSString stringWithFormat:@"%llu:%02llu", (unsigned long long)(ms / 60000ull), (unsigned long long)(ms / 1000ull % 60ull)];
}
static inline CGRect rh_live_meter_rect(CGRect br) { return CGRectMake(br.origin.x + RH_LIVE_METER_X - 2.0, br.origin.y + 10.0, 36.0, 24.0); }
static inline BOOL rh_live_confirming(const RhState *st) { return st->discardConfirmLocal || (st->flags & RH_FLAG_DISCARD_CONFIRM) != 0; }
static inline void rh_draw_live_meter(CGContextRef ctx, CGRect br, const RhState *st) {
    BOOL mic = (st->flags & RH_FLAG_MIC_ON) != 0; // the voice if it is recorded, or else what the Mac is playing
    hg_draw_meter(ctx, br.origin.x + RH_LIVE_METER_X, CGRectGetMidY(br), 22.0, 7, 2.5, 4.5, mic ? &st->mic : &st->sys, st->now, st->reducedMotion, st->dark);
}
// Where the tools end: the confirmation's buttons end on the same line.
static inline CGFloat rh_live_tools_end(CGRect br) { return br.origin.x + RH_LIVE_TOOLS + 5.0 * RH_LIVE_STEP + HG_BTN; }
static inline void rh_draw_live_bar(CGContextRef ctx, CGRect br, const RhState *st, RhHitList *hits) {
    CGFloat mid = CGRectGetMidY(br), y = br.origin.y + HG_INSET, x = br.origin.x, end = rh_live_tools_end(br);
    BOOL paused = (st->flags & RH_FLAG_PAUSED) != 0;
    rh_hits_add(hits, CGRectMake(x, br.origin.y, RH_LIVE_HEAD, RH_LIVE_CELL), RH_HIT_LIVE_STOP, YES, YES);
    if (ctx) {
        CGRect stop = CGRectMake(x + HG_INSET, y, HG_BTN, HG_BTN); // on the centre of the end cap
        hg_draw_control(ctx, stop, HG_BTN * 0.5, HG_STOP, rh_touch(st, RH_HIT_LIVE_STOP, NO), st->dark);
        hg_draw_symbol(ctx, @"stop.fill", 12.0, NSFontWeightMedium, CGRectGetMidX(stop), mid, hg_white(1.0));
        hg_text(ctx, rh_clock(st->elapsedMs), HG_F_CLOCK, x + RH_LIVE_CLOCK_X, mid, RH_LIVE_CLOCK_W, -1, rh_ink(st, paused ? HG_INK_2 : HG_INK));
    }
    if (rh_live_confirming(st)) {
        // Two capsules where the voice and the tools were: Discard in red, then Keep Recording, ending with the tools.
        CGFloat keep = hg_text_w(@"Keep Recording", HG_F_BODY) + 32.0, left = x + RH_LIVE_METER_X - 2.0;
        CGRect k = CGRectMake(end - keep, y, keep, HG_BTN), d = CGRectMake(left, y, end - keep - RH_GAP - left, HG_BTN);
        rh_control(ctx, st, hits, d, HG_BTN * 0.5, HG_SOFT, RH_HIT_LIVE_DISCARD, NO, YES);
        rh_control(ctx, st, hits, k, HG_BTN * 0.5, HG_SOFT, RH_HIT_LIVE_KEEP, NO, YES);
        if (ctx) {
            hg_text(ctx, @"Discard", HG_F_BODY, d.origin.x, mid, d.size.width, 0, hg_rgba(st->dark ? 0xFF6961 : 0xB00011, 1.0));
            hg_text(ctx, @"Keep Recording", HG_F_BODY, k.origin.x, mid, k.size.width, 0, rh_ink(st, HG_INK));
        }
    } else {
        const struct { int tag; NSString *on, *off; uint64_t bit, gone; } tools[6] = {
            { RH_HIT_LIVE_PAUSE, @"play.fill", @"pause.fill", RH_FLAG_PAUSED, 0 },
            { RH_HIT_LIVE_MIC, @"mic.fill", @"mic.slash.fill", RH_FLAG_MIC_ON, RH_FLAG_MIC_UNAVAIL },
            { RH_HIT_LIVE_SYS, @"speaker.wave.2.fill", @"speaker.slash.fill", RH_FLAG_SYS_ON, RH_FLAG_SYS_UNAVAIL },
            { RH_HIT_LIVE_CAM, @"video.fill", @"video.slash.fill", RH_FLAG_CAM_ON, RH_FLAG_CAM_UNAVAILABLE },
            { RH_HIT_LIVE_ANNOT, @"pencil", @"pencil", RH_FLAG_ANNOT_ON, 0 },
            { RH_HIT_LIVE_ASK_DISCARD, @"trash", @"trash", 0, 0 },
        };
        if (ctx) {
            rh_draw_live_meter(ctx, br, st);
            // The seam sits halfway between the voice and the first tool's edge.
            hg_seam(ctx, x + (RH_LIVE_METER_X + 7.0 * 4.5 - 2.0 + RH_LIVE_TOOLS) * 0.5, mid, 18.0, rh_ink(st, HG_HAIR + 0.04));
        }
        for (int i = 0; i < 6; i++) {
            CGRect r = CGRectMake(x + RH_LIVE_TOOLS + i * RH_LIVE_STEP, y, HG_BTN, HG_BTN);
            BOOL gone = (st->flags & tools[i].gone) != 0, on = !gone && (st->flags & tools[i].bit) != 0;
            // What is recorded says so by its symbol. Only pause and drawing stay lit to show active modal state.
            BOOL lit = on && (tools[i].tag == RH_HIT_LIVE_ANNOT || tools[i].tag == RH_HIT_LIVE_PAUSE);
            rh_control(ctx, st, hits, r, HG_BTN * 0.5, HG_QUIET, tools[i].tag, lit, !gone);
            if (!ctx) continue;
            NSColor *ink = gone ? rh_ink(st, 0.30) : hg_control_ink(HG_QUIET, (HgTouch){ st->hoverTag == tools[i].tag, 0.0, on }, YES, st->dark);
            hg_draw_symbol(ctx, on ? tools[i].on : tools[i].off, 14.0, NSFontWeightMedium, CGRectGetMidX(r), mid, ink);
        }
    }
    CGRect grip = CGRectMake(end, br.origin.y, CGRectGetMaxX(br) - end, RH_LIVE_CELL);
    rh_hits_add(hits, grip, RH_HIT_LIVE_GRIP, YES, NO);
    if (!ctx) return;
    NSColor *dot = rh_ink(st, st->hoverTag == RH_HIT_LIVE_GRIP ? HG_INK_2 : HG_INK_3);
    CGFloat gx = CGRectGetMaxX(br) - RH_LIVE_CELL * 0.5 - 3.5; // the 2 x 3 dots centred on the end cap, as the stop button is
    for (int i = 0; i < 6; i++) hg_fill(ctx, CGRectMake(gx + (i % 2) * 5.0, mid - 6.0 + (i / 2) * 5.0, 2.0, 2.0), 1.0, dot);
}

// ---- Processing pill ----
#define RH_PROC_TEXT @"Processing\u2026"
static inline CGFloat rh_processing_width(void) { return RH_PROC_TEXT_X + hg_text_w(RH_PROC_TEXT, HG_F_BODY) + RH_PROC_TRAIL; }
static inline void rh_draw_processing_pill(CGContextRef ctx, CGRect pr, const RhState *st) {
    if (!ctx) return;
    CGFloat mid = CGRectGetMidY(pr), cx = pr.origin.x + RH_LIVE_CELL * 0.5; // the spinner on the centre of the end cap
    double head = fmod(st->now * 8.0, 8.0);
    for (int k = 0; k < 8; k++) {
        CGContextSaveGState(ctx);
        CGContextTranslateCTM(ctx, cx, mid);
        CGContextRotateCTM(ctx, k * M_PI_4);
        hg_fill(ctx, CGRectMake(-1.0, -RH_PROC_SPIN_R, 2.0, 4.5), 1.0, rh_ink(st, fmax(0.20, 0.95 - fmod(head - k + 8.0, 8.0) / 7.5)));
        CGContextRestoreGState(ctx);
    }
    hg_text(ctx, RH_PROC_TEXT, HG_F_BODY, pr.origin.x + RH_PROC_TEXT_X, mid, pr.size.width - RH_PROC_TEXT_X, -1, rh_ink(st, HG_INK));
}
// ---- Option labels & subpage metadata ----
static inline NSString *rh_size_label(uint64_t h) {
    if (h == 1440) return @"1440p";
    if (h == 1080) return @"1080p";
    if (h == 720) return @"720p";
    return @"Original";
}
static inline NSString *rh_quality_label(uint64_t q) {
    if (q == 0) return @"Standard";
    if (q == 2) return @"Max";
    return @"High";
}
static inline NSString *rh_cam_frame_label(uint64_t cf) {
    if (cf == 1) return @"Square";
    if (cf == 2) return @"Portrait";
    return @"Circle";
}
static inline NSString *rh_page_title(int page) {
    switch (page) {
        case RH_PAGE_SIZE: return @"Maximum size";
        case RH_PAGE_RATE: return @"Frame rate";
        case RH_PAGE_CODEC: return @"Video codec";
        case RH_PAGE_QUALITY: return @"Quality";
        case RH_PAGE_CAM_FRAME: return @"Camera frame";
        default: return @"Recording options";
    }
}
static inline NSString *rh_page_hint(int page) {
    switch (page) {
        case RH_PAGE_SIZE: return @"The recording keeps its aspect ratio. Original applies no size limit.";
        case RH_PAGE_RATE: return @"60 fps keeps motion smooth. 30 fps produces smaller files.";
        case RH_PAGE_CODEC: return @"H.264 works with more players. HEVC saves space and supports up to 5K.";
        case RH_PAGE_QUALITY: return @"Higher quality keeps small text sharper and increases file size.";
        case RH_PAGE_CAM_FRAME: return @"Applies to the camera overlay. Its size adapts to the selected area.";
        default: return @"";
    }
}
static inline int rh_page_choice_count(int page) {
    if (page == RH_PAGE_SIZE) return 4;
    if (page == RH_PAGE_RATE || page == RH_PAGE_CODEC) return 2;
    return 3;
}
static inline NSString *rh_page_choice_label(int page, int idx, const RhState *st, BOOL *checked) {
    if (page == RH_PAGE_SIZE) {
        static const uint64_t kH[4] = { 0, 1440, 1080, 720 };
        if (checked) *checked = (st->maxHeight == kH[idx]);
        return rh_size_label(kH[idx]);
    }
    if (page == RH_PAGE_RATE) {
        uint64_t v = (idx == 0) ? 60 : 30;
        if (checked) *checked = ((st->fps == 30 ? 30u : 60u) == v);
        return (idx == 0) ? @"60 fps" : @"30 fps";
    }
    if (page == RH_PAGE_CODEC) {
        BOOL hevc = (st->flags & RH_FLAG_HEVC) != 0;
        if (checked) *checked = ((idx == 1) == hevc);
        return (idx == 0) ? @"H.264" : @"HEVC";
    }
    if (page == RH_PAGE_QUALITY) {
        uint64_t q = (st->flags & RH_FLAG_QUALITY_MASK) >> RH_FLAG_QUALITY_SHIFT;
        if (checked) *checked = (q == (uint64_t)idx);
        return rh_quality_label((uint64_t)idx);
    }
    uint64_t cf = (st->flags & RH_FLAG_CAM_FRAME_MASK) >> RH_FLAG_CAM_FRAME_SHIFT;
    if (checked) *checked = (cf == (uint64_t)idx);
    return rh_cam_frame_label((uint64_t)idx);
}

// ---- Menus ----
static inline NSAttributedString *rh_hint(int page, const RhState *st) {
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.minimumLineHeight = ps.maximumLineHeight = 16.0;
    return [[NSAttributedString alloc] initWithString:rh_page_hint(page)
        attributes:@{ NSFontAttributeName: hg_font(HG_F_SMALL), NSForegroundColorAttributeName: rh_ink(st, HG_INK_2), NSParagraphStyleAttributeName: ps }];
}
static inline CGRect rh_menu_rect(const RhState *st, CGRect bounds, CGRect panel, NSUInteger devRowCount) {
    BOOL isOpt = (st->openMenu == RH_MENU_OPTIONS);
    CGFloat w = isOpt ? fmin(RH_OPT_W, 0.96 * bounds.size.width) : RH_DEV_W;
    w = fmin(w, fmax(bounds.size.width - RH_MENU_GAP, 0.0));
    CGFloat h = isOpt ? RH_OPT_H_TOTAL : (2.0 * HG_POP_PAD + RH_HEAD_H + RH_DEV_H * (CGFloat)devRowCount);
    h = fmin(h, fmax(bounds.size.height - 2.0 * RH_MENU_GAP, 0.0));
    CGFloat right = CGRectGetMaxX(panel) + RH_MENU_GAP, left = panel.origin.x - w - RH_MENU_GAP;
    CGFloat x; BOOL overlap = NO;
    if (right + w + RH_MENU_GAP <= CGRectGetMaxX(bounds)) x = right;
    else if (left >= bounds.origin.x + RH_MENU_GAP) x = left;
    else { x = bounds.origin.x + (bounds.size.width - w) * 0.5; overlap = YES; }
    CGFloat top = bounds.origin.y + RH_MENU_GAP, bot = CGRectGetMaxY(bounds) - RH_MENU_GAP;
    CGFloat above = panel.origin.y - RH_MENU_GAP - h, below = CGRectGetMaxY(panel) + RH_MENU_GAP;
    CGFloat pref = (overlap && above >= top) ? above
                 : (overlap && below + h <= bot) ? below
                 : panel.origin.y - RH_OPT_RISE; // every menu shares the card's top edge: one line, whichever opens
    CGFloat y = fmin(fmax(pref, top), fmax(bot - h, top));
    if (isOpt && st->optionsPage != RH_PAGE_ROOT) { // a page of choices is only as tall as they are, from the same top
        CGSize hint = [rh_hint(st->optionsPage, st) boundingRectWithSize:NSMakeSize(w - 2.0 * (HG_POP_PAD + RH_INSET), 200.0) options:NSStringDrawingUsesLineFragmentOrigin].size;
        h = 2.0 * HG_POP_PAD + RH_OPT_H + RH_RULE_H + rh_page_choice_count(st->optionsPage) * RH_OPT_H + 2.0 * RH_MENU_GAP + ceil(hint.height);
    }
    return CGRectMake(x, y, w, h);
}

static inline void rh_row(CGContextRef ctx, const RhState *st, RhHitList *hits, CGRect r, int item) {
    rh_control(ctx, st, hits, r, HG_ROW_R, HG_QUIET, RH_HIT_MENU_ITEM_BASE + item, NO, YES);
}
static inline void rh_row_text(CGContextRef ctx, const RhState *st, CGRect r, NSString *s, CGFloat left, int align, CGFloat ink) {
    if (ctx) hg_text(ctx, s, HG_F_LEAD, r.origin.x + left, CGRectGetMidY(r), r.size.width - left - RH_INSET, align, rh_ink(st, ink));
}
static inline CGFloat rh_menu_head(CGContextRef ctx, const RhState *st, CGFloat x, CGFloat y, CGFloat w, NSString *s) {
    if (ctx) hg_text(ctx, s, HG_F_HEAD, x + RH_INSET, y + RH_HEAD_H * 0.5, w, -1, rh_ink(st, HG_INK_2));
    return y + RH_HEAD_H;
}
static inline CGFloat rh_menu_rule(CGContextRef ctx, const RhState *st, CGFloat x, CGFloat y, CGFloat w) {
    if (ctx) hg_fill(ctx, CGRectMake(x + RH_INSET, y + 6.0, w - 2.0 * RH_INSET, 0.5), 0.0, rh_ink(st, HG_HAIR));
    return y + RH_RULE_H;
}
static inline void rh_choice_row(CGContextRef ctx, const RhState *st, RhHitList *hits, CGRect r, NSString *label, BOOL checked, int item) {
    rh_row(ctx, st, hits, r, item);
    if (ctx && checked) hg_draw_symbol(ctx, @"checkmark", 11.0, NSFontWeightSemibold, r.origin.x + RH_INSET + 6.0, CGRectGetMidY(r), rh_ink(st, HG_INK));
    rh_row_text(ctx, st, r, label, RH_INSET + 21.0, -1, HG_INK);
}
static inline void rh_switch_row(CGContextRef ctx, const RhState *st, RhHitList *hits, CGRect r, NSString *label, BOOL on, int item) {
    rh_row(ctx, st, hits, r, item);
    rh_row_text(ctx, st, r, label, RH_INSET, -1, HG_INK);
    if (ctx) hg_draw_switch(ctx, CGRectMake(CGRectGetMaxX(r) - RH_INSET - RH_TRACK_W, CGRectGetMidY(r) - RH_TRACK_H * 0.5, RH_TRACK_W, RH_TRACK_H), on, st->dark);
}

static inline void rh_draw_menu(CGContextRef ctx, CGRect mr, const RhState *st, NSArray<NSString *> *devLabels, NSInteger devCheckedIdx, RhHitList *hits) {
    rh_hits_add(hits, mr, RH_HIT_MENU_SHELL, YES, NO);
    CGFloat x = mr.origin.x + HG_POP_PAD, y = mr.origin.y + HG_POP_PAD, w = mr.size.width - 2.0 * HG_POP_PAD;
    if (st->openMenu != RH_MENU_OPTIONS) {
        y = rh_menu_head(ctx, st, x, y, w, st->openMenu == RH_MENU_CAM ? @"Camera" : @"Microphone");
        for (NSUInteger i = 0; i < devLabels.count; i++, y += RH_DEV_H)
            rh_choice_row(ctx, st, hits, CGRectMake(x, y, w, RH_DEV_H), devLabels[i], (NSInteger)i == devCheckedIdx, (int)i);
        return;
    }
    if (st->optionsPage != RH_PAGE_ROOT) {
        CGRect back = CGRectMake(x, y, w, RH_OPT_H);
        rh_row(ctx, st, hits, back, 0);
        if (ctx) {
            hg_draw_symbol(ctx, @"chevron.left", 11.0, NSFontWeightSemibold, x + RH_INSET + 5.0, CGRectGetMidY(back), rh_ink(st, HG_INK_2));
            hg_text(ctx, rh_page_title(st->optionsPage), HG_F_STRONG, x + RH_INSET + 21.0, CGRectGetMidY(back), w - 40.0, -1, rh_ink(st, HG_INK));
        }
        y = rh_menu_rule(ctx, st, x, y + RH_OPT_H, w);
        for (int i = 0; i < rh_page_choice_count(st->optionsPage); i++, y += RH_OPT_H) {
            BOOL chk = NO;
            NSString *lbl = rh_page_choice_label(st->optionsPage, i, st, &chk);
            rh_choice_row(ctx, st, hits, CGRectMake(x, y, w, RH_OPT_H), lbl, chk, 1 + i);
        }
        if (ctx) [rh_hint(st->optionsPage, st) drawWithRect:NSMakeRect(x + RH_INSET, y + RH_MENU_GAP, w - 2.0 * RH_INSET, 120.0) options:NSStringDrawingUsesLineFragmentOrigin];
        return;
    }
    y = rh_menu_head(ctx, st, x, y, w, @"Video");
    rh_switch_row(ctx, st, hits, CGRectMake(x, y, w, RH_OPT_H), @"Record at 2\u00D7", (st->flags & RH_FLAG_RECORD_2X) != 0, 0);
    y += RH_OPT_H;
    NSString *vals[5] = {
        rh_size_label(st->maxHeight), st->fps == 30 ? @"30 fps" : @"60 fps", (st->flags & RH_FLAG_HEVC) ? @"HEVC" : @"H.264",
        rh_quality_label((st->flags & RH_FLAG_QUALITY_MASK) >> RH_FLAG_QUALITY_SHIFT),
        rh_cam_frame_label((st->flags & RH_FLAG_CAM_FRAME_MASK) >> RH_FLAG_CAM_FRAME_SHIFT),
    };
    for (int i = 0; i < 5; i++, y += RH_OPT_H) {
        CGRect r = CGRectMake(x, y, w, RH_OPT_H);
        rh_row(ctx, st, hits, r, 1 + i);
        rh_row_text(ctx, st, r, rh_page_title(RH_PAGE_SIZE + i), RH_INSET, -1, HG_INK);
        rh_row_text(ctx, st, CGRectMake(x, y, w - 6.0 - 6.0, RH_OPT_H), vals[i], RH_INSET, 1, HG_INK_2);
        if (ctx) hg_draw_symbol(ctx, @"chevron.right", 9.5, NSFontWeightSemibold, CGRectGetMaxX(r) - RH_INSET - 3.0, CGRectGetMidY(r), rh_ink(st, HG_INK_3));
    }
    y = rh_menu_head(ctx, st, x, rh_menu_rule(ctx, st, x, y, w), w, @"Recording effects");
    rh_switch_row(ctx, st, hits, CGRectMake(x, y, w, RH_OPT_H), @"Click highlights", (st->flags & RH_FLAG_CLICKS_ON) && (st->flags & RH_FLAG_HIDE_CLICKS_TILE) == 0, 6);
    rh_switch_row(ctx, st, hits, CGRectMake(x, y + RH_OPT_H, w, RH_OPT_H), @"Keyboard shortcuts", (st->flags & RH_FLAG_KEYS_ON) && (st->flags & RH_FLAG_SHOW_KEYS_TILE), 7);
    y = rh_menu_rule(ctx, st, x, y + 2.0 * RH_OPT_H, w);

    // Both 8 pt in from the popover's bottom and sides, so their corners share its centre; Restore's words stay on
    // the same line as every row's.
    CGFloat fr = hg_inner_r(HG_POP_R, HG_POP_PAD + 2.0);
    CGFloat rw = hg_text_w(@"Restore Defaults", HG_F_LEAD) + 2.0 * (RH_INSET - 2.0), dw = hg_text_w(@"Done", HG_F_STRONG) + 32.0;
    CGRect restore = CGRectMake(x + 2.0, y + 2.0, rw, RH_OPT_H - 4.0), done = CGRectMake(x + w - 2.0 - dw, y + 2.0, dw, RH_OPT_H - 4.0);
    rh_control(ctx, st, hits, restore, fr, HG_QUIET, RH_HIT_MENU_ITEM_BASE + 8, NO, YES);
    if (ctx) hg_text(ctx, @"Restore Defaults", HG_F_LEAD, restore.origin.x + RH_INSET - 2.0, CGRectGetMidY(restore), rw, -1, rh_ink(st, HG_INK_2));
    rh_control(ctx, st, hits, done, fr, HG_SOFT, RH_HIT_MENU_ITEM_BASE + 9, NO, YES);
    if (ctx) hg_text(ctx, @"Done", HG_F_STRONG, done.origin.x, CGRectGetMidY(done), dw, 0, rh_ink(st, HG_INK));
}

#endif