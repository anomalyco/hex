// Headless tests for the Annotate island (annot_capsule_view.h): how its corners nest, what dissolves into what,
// what can be clicked, and its pixels. Time is synthetic and pictures come from the island's own layers, so no
// window opens and no display wakes.
#ifndef HEX_ANNOT_CAPSULE_TESTS_H
#define HEX_ANNOT_CAPSULE_TESTS_H

static const double FRAME = 1.0 / 120.0;
static double g_time = 1000.0;
static const NSInteger MODES[] = { AC_REC, AC_PROCESSING, AC_SAVED, AC_SENDING, AC_SENT, AC_ERROR };

// ---- An island on synthetic time ----
static CGColorSpaceRef srgb(void) {
    static CGColorSpaceRef cs = NULL;
    if (!cs) cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    return cs;
}
static id solid_thumb(uint32_t hex) {
    CGRect r = CGRectMake(0, 0, 100, 64);
    return (__bridge_transfer id)ac_plate(&r, 1.0, 0.0, ^(CGContextRef c) { hg_fill(c, r, 0.0, hg_rgba(hex, 1.0)); });
}
static HexAnnotCapsuleView *make_capsule(void) {
    return [[HexAnnotCapsuleView alloc] initWithFrame:NSMakeRect(0, 0, AC_SAVED_MAX_W + 2.0 * AC_PAD_X, 520)];
}
static void lay(HexAnnotCapsuleView *cv, BOOL animate) { [cv layoutWithMaxWidth:AC_SAVED_MAX_W animate:animate]; }
static void set_mode(HexAnnotCapsuleView *cv, NSInteger mode, BOOL animate) {
    static NSString *const titles[] = { @"", @"Processing\u2026", @"Saved", @"Sending to Docs\u2026", @"Sent to Docs", @"Couldn't start recording" };
    cv->mode = mode;
    cv->recLive = mode == AC_REC;
    cv->title = titles[mode];
    cv->alwaysState = 0;
    cv->undoWindowMs = 0;
    if (mode == AC_SAVED) {
        HexAnnotParsedSessions *ps = annot_parse_sessions_tsv(@"#meta\tscope=Notes\ns1\tDocs\t/tmp/docs\t1\tApp rule\ns2\tWork\t/tmp/work\t0\t\n");
        cv->picker->all = ps->rows;
        cv->picker->scope = ps->scope;
        [cv->picker refilter];
        cv->thumbSlot = YES;
        cv->thumb = solid_thumb(0x00FF00);
        cv->thumbIn = hg_at(1.0);
    }
    lay(cv, animate);
}
static int run(HexAnnotCapsuleView *cv, double secs) {
    int need = AC_FRAMES_NONE;
    for (int i = (int)lround(secs * 120.0); i > 0; i--) { g_time += FRAME; need = [cv stepTo:g_time]; }
    return need;
}
static HexAnnotCapsuleView *shown(NSInteger mode) {
    HexAnnotCapsuleView *cv = make_capsule();
    ac_stage_enter(&cv->stage);
    set_mode(cv, mode, NO);
    run(cv, 1.2);
    return cv;
}
static HexAnnotCapsuleView *sent(NSInteger always, uint64_t undoMs) {
    HexAnnotCapsuleView *cv = shown(AC_SENT);
    cv->alwaysState = always;
    cv->undoWindowMs = undoMs;
    cv->undoUntilMs = (uint64_t)(g_time * 1000.0) + undoMs;
    lay(cv, NO);
    return cv;
}
static void open_list(HexAnnotCapsuleView *cv, BOOL open) {
    cv->dropOpen = open;
    if (open) [cv->picker resetForOpen];
    cv->picker->open.to = cv->picker->turn.to = open ? 1.0 : 0.0;
    lay(cv, YES);
}
static NSPoint mid(NSRect r) { return NSMakePoint(NSMidX(r), NSMidY(r)); }
static BOOL near(double a, double b) { return fabs(a - b) < 1e-6; }
static HexAnnotGroup *going(HexAnnotCapsuleView *cv) { for (HexAnnotGroup *g in cv->groups) if (g->leaving) return g; return nil; }
static HexAnnotGroup *staying(HexAnnotCapsuleView *cv) { for (HexAnnotGroup *g in cv->groups) if (!g->leaving) return g; return nil; }

// ---- Springs and blur ----
static void test_springs_are_exact(void) {
    // The same motion at 60, 120 and 240 Hz, and after one long stall.
    const HgCurve curves[] = { AC_C_SHELL, AC_C_OUT, AC_C_IN, HG_C_UP };
    for (int c = 0; c < 4; c++) {
        double at[4];
        const int hz[4] = { 60, 120, 240, 10 };
        for (int k = 0; k < 4; k++) {
            HgTrack t = hg_from(0.0, 100.0);
            for (int i = 0; i < hz[k] / 10; i++) hg_spring(&t, curves[c], 1.0 / hz[k]);
            at[k] = t.x;
        }
        for (int k = 1; k < 4; k++) assert(near(at[k], at[0]));
    }
    // Walls overshoot by a hair at most, then land exactly and report being done.
    HgTrack t = hg_from(200.0, 430.0);
    double most = 0.0;
    int n = 0;
    while (hg_step(&t, AC_C_SHELL, FRAME, 0.04)) { most = fmax(most, t.x); assert(++n < 90); }
    assert(t.x == 430.0 && t.v == 0.0 && most > 430.0 && most < 430.0 + 230.0 * 0.02);
    assert(!hg_step(&t, AC_C_SHELL, FRAME, 0.04));
}
static double plate_alpha(CGImageRef img, CGRect area, CGFloat x, CGFloat y) {
    uint8_t p[4] = { 0 };
    CGFloat ppp = CGImageGetWidth(img) / area.size.width;
    CGContextRef c = CGBitmapContextCreate(p, 1, 1, 8, 4, srgb(), (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGContextSetInterpolationQuality(c, kCGInterpolationNone);
    CGContextDrawImage(c, CGRectMake(-floor((x - area.origin.x) * ppp), 1.0 - (CGFloat)CGImageGetHeight(img) + floor((y - area.origin.y) * ppp),
                                     CGImageGetWidth(img), CGImageGetHeight(img)), img);
    CGContextRelease(c);
    return p[3] / 255.0;
}
static void test_plates_blur_like_a_gaussian(void) {
    // Across a straight edge a Gaussian blur is the error function, however few pixels it was made with.
    size_t was = SIZE_MAX;
    for (int i = 0; i < 6; i++) {
        const double sigmas[] = { 0.0, 1.0, 2.0, 4.0, 8.0, 12.0 }, s = sigmas[i];
        CGRect area = CGRectMake(-60, -50, 120, 100);
        CGImageRef img = ac_plate(&area, 2.0, s, ^(CGContextRef c) { hg_fill(c, CGRectMake(0, -200, 200, 400), 0.0, hg_white(1.0)); });
        assert(img && CGRectContainsRect(area, CGRectMake(-60, -50, 120, 100)));
        CGFloat step = area.size.width / CGImageGetWidth(img);
        for (CGFloat x = -24.0; x <= 24.0; x += step) {
            CGFloat at = area.origin.x + (floor((x - area.origin.x) / step) + 0.5) * step; // a pixel stands for its middle
            double want = s > 0.0 ? 0.5 * (1.0 + erf(at / (s * M_SQRT2))) : at > 0.0;
            assert(fabs(plate_alpha(img, area, x, 0.0) - want) < 0.045);
        }
        size_t n = CGImageGetWidth(img) * CGImageGetHeight(img);
        assert(n * 0.7 <= was); // softer is no dearer, but for the room its haze takes
        if (s >= 8.0) assert(n < 120 * 100 * 4 / 24);
        was = n;
        CGImageRelease(img);
    }
}

// ---- One radius runs through the island: the gap is the same along every edge and round every corner ----
enum { TL = 1, TR = 2, BR = 4, BL = 8 };
// Corners nest when both turn about one point.
static void assert_nested(NSRect outer, CGFloat R, NSRect in, CGFloat r, int corners) {
    assert(near(r, R - AC_INSET));
    if (corners & (TL | BL)) assert(near(NSMinX(in) + r, NSMinX(outer) + R));
    if (corners & (TR | BR)) assert(near(NSMaxX(in) - r, NSMaxX(outer) - R));
    if (corners & (TL | TR)) assert(near(NSMinY(in) + r, NSMinY(outer) + R));
    if (corners & (BL | BR)) assert(near(NSMaxY(in) - r, NSMaxY(outer) - R));
}
static NSRect in_sheet(HexAnnotCapsuleView *cv, NSRect r) {
    NSRect p = [cv shellRect];
    return NSOffsetRect(r, NSMidX(p) - cv->sheetW * 0.5, NSMinY(p) + AC_H);
}
static void test_everything_nests(void) {
    assert(AC_R == AC_H * 0.5 && AC_CHIP_R == AC_BTN_H * 0.5 && AC_CHIP_R == AC_FIELD_H * 0.5);
    // The pill and the control at its end, in every state that has one.
    HexAnnotCapsuleView *ends[] = { shown(AC_REC), shown(AC_SAVED), sent(1, 12000), sent(2, 0), shown(AC_ERROR), shown(AC_REC) };
    const NSInteger last[] = { AC_HIT_X, AC_HIT_DISMISS, AC_HIT_DISMISS, AC_HIT_DISMISS, AC_HIT_DISMISS, AC_HIT_KEEP };
    ends[5]->confirmDiscard = YES;
    lay(ends[5], NO);
    for (int i = 0; i < 6; i++) {
        HexAnnotCapsuleView *cv = ends[i];
        assert(cv->shell->radius == AC_R);
        assert_nested([cv shellRect], cv->shell->radius, [cv rectOf:[cv elem:last[i]]], AC_CHIP_R, TR | BR);
        // Neighbours stand as far from each other as from the glass, and what discards a recording a little further.
        NSMutableArray<HexAnnotElem *> *row = [NSMutableArray array];
        for (HexAnnotElem *e in cv->groups[0]->elems) if (e->el < AC_HIT_PILL_BG && e->el != AC_HIT_THUMB) [row addObject:e];
        for (NSUInteger k = 1; k < row.count; k++) assert(near(NSMinX([cv rectOf:row[k]]) - NSMaxX([cv rectOf:row[k - 1]]), row[k]->el == AC_HIT_CHEVRON ? 0.0 : row[k]->el == AC_HIT_X ? AC_INSET + AC_X_AIR : AC_INSET));
    }
    // The thumbnail is a picture, not a cap: small corners of its own, clear of the glass's all the way round.
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    assert(near(NSMinX([cv rectOf:[cv elem:AC_HIT_THUMB]]) - NSMinX([cv shellRect]), AC_THUMB_X));
    CGFloat dx = AC_R - AC_THUMB_X - AC_THUMB_R, dy = AC_THUMB_H * 0.5 - AC_THUMB_R;
    assert(AC_R - hypot(dx, dy) - AC_THUMB_R > AC_INSET);

    // The open list: same glass, same radius. The search field keeps the header's gap above it, and the walls'
    // beside it. The highlighted row keeps the walls', and the last row turns with the glass's bottom corners.
    open_list(cv, YES);
    run(cv, 1.2);
    NSRect glass = [cv shellRect], field = in_sheet(cv, cv->picker->searchR), row = in_sheet(cv, cv->picker->slots[1].rect);
    assert(cv->shell->radius == AC_R && glass.size.height > 200.0 && cv->sheetW == glass.size.width);
    assert(near(NSMinY(field) - NSMaxY([cv rectOf:[cv elem:AC_HIT_SEND]]), AC_INSET));
    assert(near(NSMinX(field) - NSMinX(glass), AC_INSET) && near(NSMaxX(glass) - NSMaxX(field), AC_INSET));
    assert(cv->picker->slots[1].kind == 1 && cv->picker->selected == cv->picker->slots[1].filteredIdx);
    assert(near(NSMinX(row) - NSMinX(glass), AC_INSET) && near(NSMaxX(glass) - NSMaxX(row), AC_INSET));
    assert_nested(glass, AC_R, in_sheet(cv, cv->picker->alwaysR), AC_CHIP_R, BL | BR);
    assert_nested(glass, AC_R, [cv rectOf:[cv elem:AC_HIT_DISMISS]], AC_CHIP_R, TR);
    cv->picker->scope = @""; // without the switch it is a session that nests there
    open_list(cv, YES);
    run(cv, 1.2);
    assert_nested([cv shellRect], AC_R, in_sheet(cv, cv->picker->slots[cv->picker->slotN - 1].rect), AC_CHIP_R, BL | BR);
}

// ---- Motion ----
static void test_width_morphs_between_all_modes(void) {
    for (int a = 0; a < 6; a++) for (int b = 0; b < 6; b++) {
        if (a == b) continue;
        HexAnnotCapsuleView *cv = shown(MODES[a]);
        double from = cv->stage.w.x;
        assert(from == cv->stage.w.to && fmod(from, 2.0) == 0.0);
        set_mode(cv, MODES[b], YES);
        double to = cv->stage.w.to;
        assert(cv->stage.w.x == from); // never jumps
        run(cv, 0.05);
        if (fabs(to - from) > 8.0) assert((cv->stage.w.x - from) * (to - cv->stage.w.x) > 0.0); // in between
        for (int i = 0; i < 100; i++) {
            run(cv, FRAME);
            assert(near(NSMidX([cv shellRect]), NSMidX(cv.bounds)) && [cv shellRect].size.height == AC_H); // both walls move alike
        }
        assert(cv->stage.w.x == to && cv->groups.count == 1 && [cv->groups[0] settled]);
        for (HexAnnotElem *e in cv->groups[0]->elems) {
            assert(e->x.x == e->x.to && e->w.x == e->w.to);
            NSRect r = [cv rectOf:e], p = [cv shellRect];
            assert(NSMinX(r) >= NSMinX(p) + AC_INSET - 0.01 && NSMaxX(r) <= NSMaxX(p) - AC_INSET + 0.01);
        }
        // Only what loops still asks for frames. The spinner turns without them.
        assert(run(cv, FRAME) == (MODES[b] == AC_REC ? AC_FRAMES_LOOP : AC_FRAMES_NONE));
    }
}
static void test_one_state_dissolves_into_the_next(void) {
    for (int a = 0; a < 6; a++) for (int b = 0; b < 6; b++) {
        if (a == b) continue;
        HexAnnotCapsuleView *cv = shown(MODES[a]);
        set_mode(cv, MODES[b], YES);
        assert(cv->groups.count == 2 && going(cv)->a.x == 1.0 && staying(cv)->a.x == 0.0);
        double both = 0.0, least = 1.0, crowded = 0.0;
        for (int f = 1; f <= 60; f++) {
            run(cv, FRAME);
            HexAnnotGroup *out = going(cv), *in = staying(cv);
            double o = out ? ac_look_alpha(out->a.x) : 0.0, i = ac_look_alpha(in->a.x);
            both = fmax(both, fmin(o, i));
            least = fmin(least, fmax(o, i));
            if (fmin(o, i) > 0.20) assert(fmin(out->sigma, in->sigma) > 2.0 && fmax(out->sigma, in->sigma) > 3.5); // one haze over another, never words over words
            if (f == 4) assert(o < 0.70 && i > 0.05 && i < 0.25); // both set off at once
            if (f == 12) assert(o < 0.15 && (!out || (out->sigma > 6.0 && ac_look_scale(out->a.x) < 0.94))); // and the old goes faster
            if (f == 27) assert(o < 0.01 && i > 0.88);
            if (f == 36) assert(!out);
            for (HexAnnotGroup *g in cv->groups) {
                if (g->a.x <= 0.0) continue;
                // It shrinks toward the island's middle: never up or down, and never into a wall.
                CGAffineTransform t = [cv poseOf:g];
                CGPoint m = CGPointApplyAffineTransform(CGPointMake(0.0, AC_H * 0.5), t);
                assert(near(m.x, NSMidX([cv shellRect])) && near(m.y, AC_PAD_TOP + AC_H * 0.5));
                assert(t.a <= 1.0 && (g->a.x == 1.0 || t.a <= ac_look_scale(g->a.x) + 1e-9));
                for (HexAnnotElem *e in g->elems) {
                    NSRect r = [cv rectOf:e], p = [cv shellRect];
                    crowded = fmax(crowded, fmax(NSMinX(p) - NSMinX(r), NSMaxX(r) - NSMaxX(p)));
                }
            }
        }
        assert(both < 0.42 && least > 0.30); // and one turns into the other without leaving the glass bare between them
        assert(crowded <= 0.0);
    }

    // Changing its mind mid-morph keeps every wall continuous, and what was on its way out goes on leaving.
    HexAnnotCapsuleView *cv = shown(AC_PROCESSING);
    set_mode(cv, AC_SAVED, YES);
    run(cv, 0.1);
    double w = cv->stage.w.x, v = cv->stage.w.v;
    HexAnnotGroup *half = staying(cv);
    double q = half->a.x;
    assert(q > 0.0 && q < 1.0);
    set_mode(cv, AC_ERROR, YES);
    assert(cv->stage.w.x == w && cv->stage.w.v == v && half->leaving && half->a.x == q);
    run(cv, 0.8);
    assert(cv->stage.w.x == cv->stage.w.to && cv->groups.count == 1 && cv->groups[0]->elems.count == 3);
}
static void test_changes_within_a_mode_keep_the_rest_still(void) {
    HexAnnotCapsuleView *cv = sent(1, 12000);
    HexAnnotElem *always = [cv elem:AC_HIT_ALWAYS_POST], *undo = [cv elem:AC_HIT_UNDO], *badge = [cv elem:AC_EL_BADGE];
    // Undo runs down, and hovering stops it without spending a frame.
    assert(run(cv, 0.5) == AC_FRAMES_LOOP && undo->value > 0.94 && undo->value < 0.97);
    cv->undoHeld = YES;
    cv->undoHeldLeftMs = 9000;
    assert(run(cv, 0.1) == AC_FRAMES_NONE && undo->value == 0.75);
    cv->undoHeld = NO;

    // "Always" gets its tick in place.
    CGFloat w0 = cv->stage.w.x;
    cv->alwaysState = 2;
    lay(cv, YES);
    assert([cv elem:AC_HIT_ALWAYS_POST] == always && always->glyph == AC_G_CHECK && always->swap.x == 0.0 && cv->groups.count == 1);
    assert(run(cv, 0.1) == AC_FRAMES_SPRING && always->swap.x > 0.5 && always->swap.x < 1.0);
    run(cv, 0.6);
    CGFloat w1 = cv->stage.w.x;
    assert(w1 > w0 && w1 == cv->stage.w.to);

    // Undo runs out: it alone dissolves, and the rest closes up around it.
    cv->undoWindowMs = 0;
    lay(cv, YES);
    assert(cv->stage.w.to < w1 && cv->stage.w.x == w1 && going(cv)->elems.count == 1 && going(cv)->elems[0] == undo);
    run(cv, 0.8);
    assert([cv elem:AC_HIT_UNDO] == nil && [cv elem:AC_EL_BADGE] == badge && cv->groups.count == 1);

    // Discard and Keep take the place of three buttons, beside a clock that never blinks. Changing back halfway
    // turns the same buttons around.
    cv = shown(AC_REC);
    HexAnnotElem *clock = [cv elem:AC_EL_CLOCK], *stop = [cv elem:AC_HIT_STOP];
    cv->confirmDiscard = YES;
    lay(cv, YES);
    assert(going(cv)->elems.count == 3 && [cv groupShowing:AC_EL_CLOCK]->a.x == 1.0);
    run(cv, 0.05);
    double q = going(cv)->a.x;
    cv->confirmDiscard = NO;
    lay(cv, YES);
    assert([cv elem:AC_HIT_STOP] == stop && ![cv groupShowing:AC_HIT_STOP]->leaving && [cv groupShowing:AC_HIT_STOP]->a.x == q);
    run(cv, 0.8);
    assert(cv->groups.count == 1 && cv->groups[0]->elems.count == 5 && [cv elem:AC_EL_CLOCK] == clock);
    CGFloat narrow = cv->stage.w.x;
    cv->elapsedMs = 3600000;
    lay(cv, YES);
    assert([cv elem:AC_EL_CLOCK] == clock && [clock->label isEqualToString:@"1:00:00"] && cv->groups.count == 1);
    run(cv, 0.8);
    assert(cv->stage.w.x > narrow);
}
static void test_enter_exit_and_turning_back(void) {
    HexAnnotCapsuleView *cv = make_capsule();
    ac_stage_enter(&cv->stage);
    set_mode(cv, AC_REC, NO);
    double w = cv->stage.w.to;
    assert(cv->stage.alpha.x == 0.0 && cv->stage.w.x == ac_seed(w) && cv->stage.w.x < w * 0.3 && cv->stage.rise.x < 0.0); // a small bead under the menu bar
    run(cv, 0.05);
    assert(cv->stage.alpha.x > 0.2 && cv->stage.alpha.x < 0.95 && cv->stage.w.x > ac_seed(w) && cv->stage.w.x < w);
    run(cv, 0.9);
    assert(cv->stage.scale.x == 1.0 && cv->stage.rise.x == 0.0 && cv->stage.alpha.x == 1.0 && cv->stage.w.x == w);

    [cv clear];
    ac_stage_leave(&cv->stage);
    run(cv, 9.0 * FRAME); // whole for its first 70 ms
    assert(cv->stage.alpha.x == 1.0 && cv->stage.w.x < w * 0.9);
    double last = 1.0;
    for (int i = 0; i < 6; i++) { run(cv, FRAME); assert(cv->stage.alpha.x < last && !ac_stage_gone(&cv->stage)); last = cv->stage.alpha.x; }
    // Shown again halfway: it turns around from where it is.
    ac_stage_enter(&cv->stage);
    set_mode(cv, AC_REC, YES);
    run(cv, FRAME);
    assert(fabs(cv->stage.alpha.x - last) < 0.12);
    run(cv, 0.8);
    assert(cv->stage.alpha.x == 1.0 && cv->stage.scale.x == 1.0 && cv->stage.w.x == w && cv->groups.count == 1);
    [cv clear];
    ac_stage_leave(&cv->stage);
    int n = 0;
    while (!ac_stage_gone(&cv->stage)) { run(cv, FRAME); assert(++n < 60); }
    assert(cv->stage.w.x < w && cv->stage.scale.x < 1.0 && cv->shell->ink.opacity == 0.0f && cv->shell->shadow.opacity == 0.0f);
}
static void test_reduced_motion_only_fades(void) {
    HexAnnotCapsuleView *cv = make_capsule();
    cv->stage.reduced = true;
    ac_stage_enter(&cv->stage);
    set_mode(cv, AC_REC, NO);
    run(cv, 2.0 * FRAME);
    assert(cv->stage.scale.x == 1.0 && cv->stage.rise.x == 0.0 && cv->stage.w.x == cv->stage.w.to);
    assert(cv->stage.alpha.x > 0.0 && cv->stage.alpha.x < 1.0);
    run(cv, 0.5);
    set_mode(cv, AC_SAVED, YES);
    assert(going(cv) == nil); // the glass is about to change size under it
    run(cv, 2.0 * FRAME);
    HexAnnotGroup *g = staying(cv);
    CGAffineTransform t = [cv poseOf:g];
    assert(cv->stage.w.x == cv->stage.w.to && t.a == 1.0 && g->sigma == 0.0 && g->a.x > 0.0 && g->a.x < 1.0);
    open_list(cv, YES);
    run(cv, 2.0 * FRAME);
    assert(cv->stage.h.x == cv->stage.h.to && [cv poseOf:cv->sheet].a == 1.0 && cv->sheet->sigma == 0.0);
    run(cv, 0.5);
    assert([cv->sheet settled] && run(cv, FRAME) == AC_FRAMES_NONE);
}
static void assert_still(CALayer *l) {
    for (NSString *key in @[ @"sublayers", @"contents", @"opacity", @"bounds", @"position", @"transform", @"hidden" ]) assert(l.actions[key] == (id<CAAction>)NSNull.null);
    for (CALayer *s in l.sublayers) assert_still(s);
    if (l.mask) assert_still(l.mask);
}
static void test_only_the_springs_move_anything(void) {
    // Left to itself Core Animation cross-fades a layer whose sublayers change, so the words of one state would
    // show through the whole morph into the next.
    HexAnnotCapsuleView *cv = shown(AC_REC);
    set_mode(cv, AC_PROCESSING, YES);
    for (int i = 0; i < 2; i++) {
        run(cv, 0.05 + 0.3 * i);
        assert(cv->shell->ink.sublayers.count == (i ? 2u : 3u) && (i ? staying(cv)->arc != nil : going(cv) != nil));
        for (CALayer *l in @[ cv->shell->shadow, cv->shell->ink, cv->shell->rim ]) assert_still(l);
    }
    assert_still(annot_beam_layer());
}
static void test_shift_sinks_the_draw_button(void) {
    const CGEventFlags S = kCGEventFlagMaskShift, O = kCGEventFlagMaskAlternate, C = kCGEventFlagMaskCommand;
    AcPenState s = annot_pen_state(0, NO, NO, NO, NO, NO);
    assert(!s.held && !s.locked && !s.laser);
    s = annot_pen_state(S, NO, NO, NO, NO, NO);
    assert(s.held && !s.laser);
    assert(!annot_pen_state(S | C, NO, NO, NO, NO, NO).held); // a shortcut, not drawing
    assert(!annot_pen_state(S, NO, NO, YES, NO, NO).held);    // a capital letter
    assert(annot_pen_state(S | O, NO, NO, NO, NO, NO).laser);
    s = annot_pen_state(O, NO, NO, NO, NO, NO);
    assert(!s.held && !s.laser);
    assert(annot_pen_state(O, YES, NO, NO, NO, NO).laser);
    s = annot_pen_state(O, NO, YES, NO, NO, NO);
    assert(s.held && !s.laser); // Option can be part of the draw shortcut itself
    assert(annot_pen_state(0, YES, NO, NO, YES, YES).laser); // a laser stroke stays one to its end

    HexAnnotCapsuleView *cv = shown(AC_REC);
    HexAnnotElem *button = [cv elem:AC_HIT_PEN];
    NSRect rest = [cv rectOf:button];
    assert(ac_pen_scale(&cv->pen) == 1.0);
    ac_pen_aim(&cv->pen, (AcPenState){ .held = true });
    run(cv, 0.1);
    assert(ac_pen_scale(&cv->pen) < 0.93 && cv->pen.on.x > 0.9); // down within a tenth of a second
    run(cv, 0.4);
    assert(near(ac_pen_scale(&cv->pen), 0.92) && cv->pen.laser.x == 0.0);
    assert(NSEqualRects([cv rectOf:button], rest)); // only looks smaller: the target keeps its size
    ac_pen_aim(&cv->pen, (AcPenState){ .held = true, .laser = true });
    run(cv, 0.4);
    assert(cv->pen.laser.x == 1.0);
    ac_pen_aim(&cv->pen, (AcPenState){ 0 });
    double most = 0.0;
    for (int i = 0; i < 100; i++) { run(cv, FRAME); most = fmax(most, ac_pen_scale(&cv->pen)); }
    assert(most > 1.002 && ac_pen_scale(&cv->pen) == 1.0 && cv->pen.on.x == 0.0); // springs back past flush
    // Latched pen mode rests between the two and sinks further under Shift or a stroke.
    ac_pen_aim(&cv->pen, (AcPenState){ .locked = true });
    run(cv, 0.6);
    double latched = ac_pen_scale(&cv->pen);
    assert(latched < 0.99 && latched > 0.93 && cv->pen.on.x == 1.0);
    ac_pen_aim(&cv->pen, (AcPenState){ .locked = true, .held = true });
    run(cv, 0.6);
    assert(ac_pen_scale(&cv->pen) < latched - 0.02);
}

// ---- The pointer ----
static void test_hits_follow_what_is_drawn(void) {
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    NSRect p = [cv shellRect];
    assert(near(NSMidX(p), NSMidX(cv.bounds)) && p.size.height == AC_H && NSMinY(p) == AC_PAD_TOP);
    const NSPoint outside[] = { { NSMinX(p) - 1.0, NSMidY(p) }, { NSMidX(p), NSMaxY(p) + 1.0 }, { NSMinX(p) + 3.0, NSMinY(p) + 3.0 }, { NSMaxX(p) - 3.0, NSMaxY(p) - 3.0 } };
    for (int i = 0; i < 4; i++) assert([cv hitAt:outside[i]] == AC_HIT_NONE && [cv hitTest:outside[i]] == nil); // the shadow, and past a corner
    assert([cv hitTest:mid(p)] == cv);
    for (HexAnnotElem *e in cv->groups[0]->elems) assert([cv hitAt:mid([cv rectOf:e])] == (e->el < AC_HIT_PILL_BG ? e->el : AC_HIT_PILL_BG));
    // The last button reaches the glass's end, and nothing between two controls is dead.
    assert([cv hitAt:NSMakePoint(NSMaxX(p) - 0.5, NSMidY(p))] == AC_HIT_DISMISS);
    CGFloat seam = NSMaxX([cv rectOf:[cv elem:AC_HIT_SEND]]), end = NSMaxX([cv rectOf:[cv elem:AC_HIT_CHEVRON]]);
    assert([cv hitAt:NSMakePoint(seam - 0.5, NSMidY(p))] == AC_HIT_SEND && [cv hitAt:NSMakePoint(seam + 0.5, NSMidY(p))] == AC_HIT_CHEVRON);
    assert([cv hitAt:NSMakePoint(end + 2.5, NSMidY(p))] == AC_HIT_CHEVRON && [cv hitAt:NSMakePoint(end + 3.5, NSMidY(p))] == AC_HIT_DISMISS);

    // Mid-morph the glass is where it is drawn, and nothing coming or going can be clicked: the second half of a
    // double click must not land on whatever replaced its first.
    NSPoint send = mid([cv rectOf:[cv elem:AC_HIT_SEND]]), wall = NSMakePoint(NSMinX(p) + 6.0, NSMidY(p));
    set_mode(cv, AC_SENT, YES);
    cv->alwaysState = 1;
    lay(cv, YES);
    run(cv, 0.05);
    assert([cv hitAt:send] == AC_HIT_PILL_BG);
    for (HexAnnotGroup *g in cv->groups) for (HexAnnotElem *e in g->elems) assert([cv hitAt:mid([cv rectOf:e])] >= AC_HIT_PILL_BG || [cv hitAt:mid([cv rectOf:e])] == AC_HIT_NONE);
    run(cv, 0.8);
    assert([cv hitAt:wall] == AC_HIT_NONE);
    assert([cv hitAt:mid([cv rectOf:[cv elem:AC_HIT_ALWAYS_POST]])] == AC_HIT_ALWAYS_POST);
    // Nor can anything on an island that is hardly there yet, or hardly there any more.
    ac_stage_leave(&cv->stage);
    run(cv, 0.2);
    assert(cv->stage.alpha.x < 0.5 && !ac_stage_gone(&cv->stage) && [cv hitTest:mid([cv shellRect])] == nil);
}
static void test_the_island_opens_into_the_list(void) {
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    HexAnnotPickerState *pk = cv->picker;
    open_list(cv, YES);
    double tall = cv->stage.h.to, last = AC_H;
    assert(tall == AC_H + pk->cachedH && cv->stage.w.to >= AC_SHEET_W && cv->stage.h.x == AC_H);
    for (int i = 0; i < 100; i++) {
        run(cv, FRAME);
        NSRect p = [cv shellRect];
        assert(NSMinY(p) == AC_PAD_TOP && near(NSMidX(p), NSMidX(cv.bounds)) && cv->shell->radius == AC_R); // it only grows down
        if (i < 12) assert(p.size.height > last);
        last = p.size.height;
        // The glass uncovers it like a drawer: it is nearly its own size throughout, and cut off where the glass ends.
        double k = [cv poseOf:cv->sheet].a;
        assert(k >= 0.955 && k <= 1.0 && cv->shell->ink.masksToBounds && cv->shell->ink.cornerRadius == AC_R);
    }
    assert(cv->stage.h.x == tall && [cv->sheet settled]);
    NSRect d = [cv shellRect];
    assert([cv hitAt:mid(in_sheet(cv, pk->slots[1].rect))] == AC_HIT_ROW && [cv hitAt:mid(in_sheet(cv, pk->searchR))] == AC_HIT_SEARCH);
    assert([cv hitAt:mid(in_sheet(cv, pk->alwaysR))] == AC_HIT_ALWAYS_TOGGLE);
    assert([cv hitAt:NSMakePoint(NSMinX(d) + 2.0, NSMaxY(d) - 2.0)] == AC_HIT_NONE && [cv hitAt:NSMakePoint(NSMidX(d), NSMaxY(d) + 1.0)] == AC_HIT_NONE);

    // A shorter list draws the glass up. The switch rides its bottom edge, and is hit where it is drawn.
    pk->query = @"wor";
    [pk refilter];
    [cv fitSheet];
    assert(cv->stage.h.to < tall && cv->stage.h.x == tall);
    run(cv, 0.05);
    CGFloat slid = cv->stage.h.x - AC_H - pk->cachedH;
    assert(slid > 1.0 && [cv hitAt:mid(NSOffsetRect(in_sheet(cv, pk->alwaysR), 0.0, slid))] == AC_HIT_ALWAYS_TOGGLE);

    // Folding up never dips under the pill's own height.
    open_list(cv, NO);
    double least = 1e9;
    for (int i = 0; i < 100; i++) { run(cv, FRAME); least = fmin(least, cv->stage.h.x); }
    assert(least == AC_H && cv->sheet->a.x == 0.0 && cv->sheet->layer.contents == nil && pk->turn.x == 0.0);
}
static double bar(HexAnnotCapsuleView *cv, int i) { return hg_meter_bar(&cv->meter, i, AC_BARS, g_time, true); }
static void test_meter(void) {
    HexAnnotCapsuleView *cv = shown(AC_REC);
    const int mid = AC_BARS / 2;
    double rest = bar(cv, mid);
    assert(run(cv, FRAME) == AC_FRAMES_LOOP && rest < 0.05);
    hg_meter_feed(&cv->meter, 0.02); // speech at arm's length from a laptop, as RMS
    assert(run(cv, 0.05) == AC_FRAMES_METER);
    double loud = bar(cv, mid);
    assert(loud > 0.4 && bar(cv, 0) < loud * 0.5 && near(bar(cv, 0), bar(cv, AC_BARS - 1))); // a word starts in the middle and ripples outward
    run(cv, 0.35);
    assert(bar(cv, mid) > rest && bar(cv, mid) < loud); // up fast, down slowly
    assert(run(cv, 2.0) == AC_FRAMES_LOOP && bar(cv, mid) == rest);
}
static void test_content_lives_in_the_glass(void) {
    // Only a glass's content view is lit with it, and only without the system's glass does the shell paint a rim.
    for (int liquid = 0; liquid < 2; liquid++) {
        HexAnnotCapsuleView *cv = make_capsule();
        [cv->shell useGlass:liquid on:cv];
        ac_stage_enter(&cv->stage);
        set_mode(cv, AC_SAVED, NO);
        run(cv, 1.2);
        HgGlass *g = &cv->shell->glass;
        NSRect p = [cv shellRect];
        assert(cv->shell->ink.superlayer == g->content.layer && NSEqualRects(g->view.frame, p) && !g->view.hidden);
        assert(NSEqualRects(cv->shell->ink.frame, NSMakeRect(0, 0, NSWidth(p), NSHeight(p))) && cv->shell->ink.opacity == 1.0f);
        assert(g->content.isFlipped && g->content.layer.borderWidth == (g->liquid ? 0.5 : 0.0) && g->shade == nil && g->radius == AC_R);
        assert((cv->shell->rim.superlayer == nil) == g->liquid && (cv->shell->shadow.superlayer == nil) == g->liquid);
        [cv clear];
        ac_stage_leave(&cv->stage);
        run(cv, 0.6);
        assert(g->view.hidden);
    }
}
// ---- Pixels at 2x ----
typedef struct { uint8_t r, g, b, a; } Px;
typedef struct { size_t w, h; uint8_t *buf; } Shot;
static Shot shoot(HexAnnotCapsuleView *cv) {
    Shot s = { (size_t)(cv.bounds.size.width * 2.0), (size_t)(cv.bounds.size.height * 2.0), NULL };
    s.buf = (uint8_t *)calloc(s.w * s.h, 4);
    CGContextRef ctx = CGBitmapContextCreate(s.buf, s.w, s.h, 8, s.w * 4, srgb(), (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    assert(s.buf && ctx);
    CGContextTranslateCTM(ctx, 0, (CGFloat)s.h);
    CGContextScaleCTM(ctx, 2, -2);
    [cv.layer renderInContext:ctx];
    CGContextRelease(ctx);
    return s;
}
static Px px(Shot s, CGFloat x, CGFloat y) {
    assert(x >= 0.0 && y >= 0.0 && x * 2.0 < s.w && y * 2.0 < s.h);
    const uint8_t *p = s.buf + ((size_t)(y * 2.0) * s.w + (size_t)(x * 2.0)) * 4;
    return (Px){ p[0], p[1], p[2], p[3] };
}
// How far from `c` along `deg` the picture first gets clearer than `a`.
static CGFloat reach(Shot s, NSPoint c, double deg, int a) {
    for (CGFloat r = 0.0; r < 60.0; r += 0.1) if (px(s, c.x + r * cos(deg * M_PI / 180.0), c.y + r * sin(deg * M_PI / 180.0)).a < a) return r;
    return 60.0;
}
static void only(HexAnnotCapsuleView *cv, CALayer *l) { for (CALayer *o in @[ cv->shell->shadow, cv->shell->ink, cv->shell->rim ]) o.hidden = o != l; }
static void test_the_end_cap_in_pixels(void) {
    // Rays from the middle of the end cap find the glass's edge equally far all the way round, and the thumbnail is
    // the same picture inside it on the pill and over the open list.
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    for (int open = 0; open < 2; open++) {
        only(cv, cv->shell->ink);
        NSRect p = [cv shellRect];
        NSPoint c = NSMakePoint(NSMinX(p) + AC_R, NSMinY(p) + AC_R);
        Shot s = shoot(cv);
        for (double deg = open ? 185.0 : 100.0; deg <= 260.0; deg += 5.0) {
            assert(fabs(reach(s, c, deg, 110) - AC_R) < 0.8);
        }
        CGFloat x0 = NSMinX(p) + AC_THUMB_X, y0 = NSMinY(p) + (AC_H - AC_THUMB_H) * 0.5, x1 = x0 + AC_THUMB_W, y1 = y0 + AC_THUMB_H;
        const NSPoint in[] = { { x0 + 1, y0 + 14 }, { x1 - 1, y0 + 14 }, { x0 + 22, y0 + 1 }, { x0 + 22, y1 - 1 }, { x0 + 3, y0 + 3 }, { x1 - 3, y1 - 3 } };
        const NSPoint out[] = { { x0 - 1, y0 + 14 }, { x1 + 1, y0 + 14 }, { x0 + 22, y0 - 1 }, { x0 + 22, y1 + 1 }, { x0 + 1, y0 + 1 }, { x1 - 1, y1 - 1 } };
        for (int i = 0; i < 6; i++) assert(px(s, in[i].x, in[i].y).g > 120 && px(s, out[i].x, out[i].y).g < 60);
        free(s.buf);
        open_list(cv, YES);
        run(cv, 1.2);
    }
}
static void test_the_shell_is_glass_not_paint(void) {
    // The light behind reaches the glass undimmed: its shadow stops at its edge, and dies out inside the panel.
    HexAnnotCapsuleView *cv = [[HexAnnotCapsuleView alloc] initWithFrame:NSMakeRect(0, 0, AC_SAVED_MAX_W + 2.0 * AC_PAD_X, AC_PAD_TOP + AC_H + AC_PAD_BOT)];
    ac_stage_enter(&cv->stage);
    set_mode(cv, AC_SAVED, NO);
    cv->title = @"A sentence long enough to fill the island from end to end, and then some more of it";
    cv->picker->all[0]->title = @"A session with quite a long name too";
    lay(cv, NO);
    run(cv, 1.2);
    NSRect p = [cv shellRect];
    assert(p.size.width > AC_SAVED_MAX_W - 4.0);
    only(cv, cv->shell->shadow);
    Shot s = shoot(cv);
    for (CGFloat x = NSMinX(p) + 24.0; x < NSMaxX(p) - 24.0; x += 7.0) for (CGFloat y = 2.0; y < AC_H - 1.0; y += 4.0) assert(px(s, x, NSMinY(p) + y).a == 0);
    assert(px(s, NSMidX(p), NSMaxY(p) + 2.0).a > 60 && px(s, NSMidX(p), NSMaxY(p) + 2.0).a > px(s, NSMidX(p), NSMinY(p) - 2.0).a);
    for (size_t x = 0; x < s.w; x++) assert(s.buf[x * 4 + 3] <= 3 && s.buf[((s.h - 1) * s.w + x) * 4 + 3] <= 3);
    for (size_t y = 0; y < s.h; y++) assert(s.buf[y * s.w * 4 + 3] <= 3 && s.buf[(y * s.w + s.w - 1) * 4 + 3] <= 3);
    free(s.buf);
    // One hairline, brightest along the top lip, and whole pixels wide so it is as thin round the corners.
    only(cv, cv->shell->rim);
    s = shoot(cv);
    CGFloat x = NSMidX(p);
    assert(px(s, x, NSMinY(p) + 0.25).a > 130 && px(s, x, NSMinY(p) + 0.75).a == 0 && px(s, x, NSMidY(p)).a == 0);
    assert(px(s, x, NSMaxY(p) - 0.25).a > 40 && px(s, x, NSMaxY(p) - 0.25).a < px(s, x, NSMinY(p) + 0.25).a);
    free(s.buf);
    for (int k = 1; k <= 3; k++) {
        [cv->shell moveTo:p scale:1.0 alpha:1.0 dpp:k];
        CGFloat wide = cv->shell->line.borderWidth * k;
        assert(near(wide, round(wide)) && wide >= 1.0 && wide <= 2.0);
        // Core Animation only stretches the middle of the shadow while its corners fit.
        CGRect mid9 = cv->shell->shadow.contentsCenter, b = cv->shell->shadow.bounds;
        CGFloat side = CGImageGetWidth((__bridge CGImageRef)cv->shell->shadow.contents) / (CGFloat)k;
        assert(near(side, 2.0 * (AC_R + AC_SHADOW_REACH)) && side * (1.0 - mid9.size.width) < AC_H + 2.0 * AC_SHADOW_REACH && b.size.height == AC_H + 2.0 * AC_SHADOW_REACH);
    }
}
static void test_capsule_pixels(void) {
    // At rest the draw button is as quiet as its neighbours. Shift lights it, dark ink on frost, and nothing outside
    // it changes. Laser gives the lit key a hot red edge, pencil and glow.
    HexAnnotCapsuleView *cv = shown(AC_REC);
    NSRect r = [cv rectOf:[cv elem:AC_HIT_PEN]];
    Shot s = shoot(cv);
    Px bare = px(s, NSMinX(r) + 6.0, NSMidY(r));
    Px bareOut = px(s, NSMidX(r), NSMinY(r) - 2.5);
    assert(abs(bare.r - bare.g) < 12 && bare.r < 70);
    free(s.buf);
    ac_pen_aim(&cv->pen, (AcPenState){ .held = true });
    run(cv, 0.6);
    s = shoot(cv);
    Px low = px(s, NSMidX(r), NSMaxY(r) - 4.0), out = px(s, NSMidX(r), NSMinY(r) - 2.5);
    assert(low.r > 200 && abs((int)low.r - (int)low.g) < 8 && abs((int)low.r - (int)low.b) < 10);
    assert(abs((int)out.r - (int)bareOut.r) <= 1 && abs((int)out.a - (int)bareOut.a) <= 1);
    free(s.buf);
    ac_pen_aim(&cv->pen, (AcPenState){ .held = true, .laser = true });
    run(cv, 0.6);
    s = shoot(cv);
    CGFloat edge = NSMidY(r) - (AC_KEY_R - 0.75) * ac_pen_scale(&cv->pen);
    Px hot = px(s, NSMidX(r), edge);
    low = px(s, NSMidX(r), NSMaxY(r) - 4.0);
    out = px(s, NSMidX(r), NSMinY(r) - 1.0);
    assert(hot.r > hot.g + 80 && low.r > 180 && out.r > out.g + 3);
    free(s.buf);

    // Every pair of states mid-morph: nothing spills over the glass, and what is on it stays on its centre line.
    for (int a = 0; a < 6; a++) for (int b = 0; b < 6; b++) {
        if (a == b) continue;
        cv = shown(MODES[a]);
        set_mode(cv, MODES[b], YES);
        for (int step = 0; step < 3; step++) {
            run(cv, 0.045);
            only(cv, cv->shell->ink);
            NSRect p = [cv shellRect];
            s = shoot(cv);
            double sum = 0.0, at = 0.0;
            for (size_t y = 0; y < s.h; y++) for (size_t x = 0; x < s.w; x++) {
                const uint8_t *q = s.buf + (y * s.w + x) * 4;
                if (!NSPointInRect(NSMakePoint(x * 0.5 + 0.25, y * 0.5 + 0.25), NSInsetRect(p, -1.0, -1.0))) assert(q[3] == 0);
                double lit = fmax(0.0, fmax(q[0], q[1]) - 24.0);
                sum += lit;
                at += lit * (y * 0.5 + 0.25);
            }
            if (sum > 0.0) assert(fabs(at / sum - NSMidY(p)) < 1.6); // lower case hangs a little low
            free(s.buf);
        }
    }

    // The caret stands clear of the hint: a lit bar, then the field, before the first letter.
    cv = shown(AC_SAVED);
    open_list(cv, YES);
    cv->picker->shiftHeld = YES;
    run(cv, 0.06);
    free(shoot(cv).buf);
    run(cv, 0.8);
    cv->picker->caretOriginSec = g_time;
    [cv redrawList];
    s = shoot(cv);
    NSRect f = in_sheet(cv, cv->picker->searchR);
    CGFloat cx = NSMinX(f) - AC_INSET + AC_SPINE_TEXT;
    assert(px(s, cx + 0.5, NSMidY(f)).r > 160);
    for (CGFloat y = NSMidY(f) - 6.0; y < NSMidY(f) + 6.0; y += 0.5) assert(px(s, cx + 2.0, y).r < 50 && px(s, cx + 3.0, y).r < 50);
    free(s.buf);

    // Everything else that draws itself, for the sanitizers.
    cv = sent(1, 5000);
    run(cv, 2.0);
    free(shoot(cv).buf);
    cv->alwaysState = 2;
    lay(cv, YES);
    run(cv, 0.1);
    free(shoot(cv).buf);
    cv = shown(AC_REC);
    cv->elapsedMs = 3723000;
    ac_pen_aim(&cv->pen, (AcPenState){ .locked = true, .laser = true, .stroking = true });
    lay(cv, YES);
    run(cv, 0.05);
    free(shoot(cv).buf);
}
static void test_the_spinner_turns_by_itself(void) {
    // It is saving that keeps this thread busy, so Core Animation turns it: in its place, going when that goes.
    HexAnnotCapsuleView *cv = make_capsule();
    ac_stage_enter(&cv->stage);
    set_mode(cv, AC_PROCESSING, NO);
    assert(run(cv, 1.2) == AC_FRAMES_NONE);
    HexAnnotGroup *g = staying(cv);
    NSRect at = [cv rectOf:[cv elem:AC_EL_BADGE]], p = [cv shellRect];
    CGPoint on = [g->layer convertPoint:g->arc.position toLayer:cv->shell->ink];
    assert(!g->arc.hidden && g->arc.opacity == 1.0f && [g->arc animationForKey:@"turn"] != nil);
    assert(near(on.x + NSMinX(p), NSMidX(at)) && near(on.y + NSMinY(p), NSMidY(at)));
    set_mode(cv, AC_SENT, YES);
    run(cv, 0.03);
    assert(g->leaving && g->arc.opacity < 1.0f);
    run(cv, 0.3);
    assert(g->layer.superlayer == nil && staying(cv)->arc == nil);
}
#endif
