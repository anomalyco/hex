// Headless tests that nothing on the Annotate island jumps, blinks or empties out, whatever it is asked for halfway
// through something else. They use the synthetic clock and helpers in annot_capsule_tests.h.
#ifndef HEX_ANNOT_MOTION_TESTS_H
#define HEX_ANNOT_MOTION_TESTS_H

static NSString *const SESSIONS = @"#meta\tscope=Notes\ns1\tDocs\t/tmp/docs\t1\tApp rule\ns2\tWork\t/tmp/work\t0\t\ns3\tHome\t/tmp/home\t0\t\n";
static NSString *const RULES = @"#meta\tscope=a.example\talways=1\n#scope\tsite\ta.example/x\tThis page\t\t1\n#scope\tsite\ta.example\tThe whole site\t\t0\n"
                               @"#dest\tsession\tDocs\tThis session, always\t1\n#dest\tproject\tweb\tNewest session\t0\n";
static void give_sessions(HexAnnotCapsuleView *cv, NSString *tsv) {
    HexAnnotParsedSessions *ps = annot_parse_sessions_tsv(tsv);
    cv->picker->all = ps->rows;
    cv->picker->scope = ps->scope;
    [cv->picker refilter];
}
static void say(HexAnnotCapsuleView *cv, NSInteger mode, NSString *title) {
    cv->mode = mode;
    cv->recLive = mode == AC_REC;
    cv->title = title;
    lay(cv, YES);
}
static void open_rules(HexAnnotCapsuleView *cv, BOOL open) {
    cv->alwaysOpen = open;
    if (open) { cv->sheetIsAlways = YES; [cv->alwaysPop resetForOpenWithState:1]; }
    cv->alwaysPop->open.to = open ? 1.0 : 0.0;
    lay(cv, YES);
}
static BOOL sane(HexAnnotCapsuleView *cv) {
    NSRect r = [cv shellRect];
    CGFloat rad = cv->shell->radius;
    return isfinite(NSMinX(r) + NSMinY(r) + NSWidth(r) + NSHeight(r)) && isfinite(rad) && rad <= fmin(NSWidth(r), NSHeight(r)) * 0.5 + 1e-9;
}
// Steps one frame and checks that nothing moved, grew or faded further than a spring takes it in that time.
static void smooth(HexAnnotCapsuleView *cv) {
    NSRect was = [cv shellRect];
    NSMapTable<HexAnnotGroup *, NSValue *> *pose = [NSMapTable strongToStrongObjectsMapTable];
    NSMapTable<HexAnnotGroup *, NSNumber *> *seen = [NSMapTable strongToStrongObjectsMapTable];
    for (HexAnnotGroup *g in cv->groups) {
        CGAffineTransform t = [cv poseOf:g];
        [pose setObject:[NSValue valueWithBytes:&t objCType:@encode(CGAffineTransform)] forKey:g];
        [seen setObject:@(g->layer.opacity) forKey:g];
    }
    double q = cv->sheet->a.x, foot = CGPointApplyAffineTransform(CGPointMake(0.0, AC_H + [cv sheetTall]), [cv poseOf:cv->sheet]).y;
    run(cv, FRAME);
    NSRect now = [cv shellRect];
    assert(sane(cv));
    assert(fabs(NSWidth(now) - NSWidth(was)) < 32.0 && fabs(NSHeight(now) - NSHeight(was)) < 48.0 && fabs(NSMidX(now) - NSMidX(was)) < 16.0);
    for (HexAnnotGroup *g in cv->groups) {
        NSValue *v = [pose objectForKey:g];
        if (!v) continue; // only just come
        CGAffineTransform t0, t = [cv poseOf:g];
        [v getValue:&t0 size:sizeof t0];
        assert(fabs(t.a - t0.a) < 0.09 && fabs(g->layer.opacity - [seen objectForKey:g].floatValue) < 0.16);
    }
    // The list's last line is carried by the glass, and doesn't notice the spring coming to rest.
    if (q > 0.98 && cv->sheet->a.x > 0.98) {
        double next = CGPointApplyAffineTransform(CGPointMake(0.0, AC_H + [cv sheetTall]), [cv poseOf:cv->sheet]).y;
        assert(fabs(next - foot) < fabs(NSHeight(now) - NSHeight(was)) + 1.6);
    }
}
static void glide(HexAnnotCapsuleView *cv, int frames) { for (int i = 0; i < frames; i++) smooth(cv); }

static void test_leaving_twice_and_turning_back(void) {
    AcStage s;
    ac_stage_init(&s, AC_H);
    s.w = hg_at(300.0);
    ac_stage_enter(&s);
    assert(s.w.to == 300.0);
    ac_stage_leave(&s);
    double small = s.w.to;
    ac_stage_leave(&s);
    assert(small < 300.0 && s.w.to == small); // asked twice, it still shrinks once
    for (int i = 0; i < 9; i++) ac_stage_step(&s, FRAME);
    double x = s.w.x, v = s.w.v;
    ac_stage_enter(&s);
    assert(s.w.to == 300.0 && s.w.x == x && s.w.v == v && !s.leaving);
    for (int i = 0; i < 2; i++) { // down to a drop, and never narrower than it is round
        ac_stage_enter(&s);
        s.w = hg_at(i ? 40.0 : 60.0);
        ac_stage_leave(&s);
        assert(s.w.to == (i ? AC_H : AC_DROP_W));
    }
    // Held off its middle, it stays there: at rest, on a spring and with Reduce Motion.
    ac_stage_init(&s, AC_H);
    ac_stage_enter(&s);
    s.dx = hg_from(0.0, -80.0);
    int n = 0;
    while (ac_stage_step(&s, FRAME)) assert(++n < 200);
    assert(s.dx.x == -80.0);
    s.reduced = true;
    s.dx.to = -20.0;
    assert(ac_stage_step(&s, FRAME) && s.dx.x == -20.0 && !ac_stage_step(&s, FRAME));

    // The whole island, turned around at every point of its way out.
    for (int at = 0; at < 24; at += 3) {
        HexAnnotCapsuleView *cv = shown(AC_SAVED);
        double w = cv->stage.w.x;
        [cv clear];
        ac_stage_leave(&cv->stage);
        [cv clear];
        ac_stage_leave(&cv->stage);
        glide(cv, at);
        ac_stage_enter(&cv->stage);
        set_mode(cv, AC_SAVED, YES);
        glide(cv, 120);
        assert(cv->stage.w.x == w && cv->stage.alpha.x == 1.0 && cv->groups.count == 1 && run(cv, FRAME) == AC_FRAMES_NONE);
    }
}
static void test_the_list_folds_at_any_speed(void) {
    for (int rules = 0; rules < 2; rules++) for (int at = 1; at < 40; at += 3) {
        HexAnnotCapsuleView *cv = rules ? sent(1, 0) : shown(AC_SAVED);
        [cv->alwaysPop loadFromParsed:annot_parse_sessions_tsv(RULES)];
        void (^open)(BOOL) = ^(BOOL on) { if (rules) open_rules(cv, on); else open_list(cv, on); };
        // Clicked shut while it is still on its way down, open again on its way up, and shut.
        for (int i = 0; i < 3; i++) {
            open(i != 1);
            for (int f = 0; f < at; f++) { smooth(cv); assert(cv->stage.h.x >= AC_H); }
        }
        open(NO);
        for (int f = 0; f < 120; f++) { smooth(cv); assert(cv->stage.h.x >= AC_H); }
        assert(cv->stage.h.x == AC_H && cv->sheet->layer.contents == nil && run(cv, FRAME) == AC_FRAMES_NONE);
    }
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    open_list(cv, YES);
    cv->picker->alwaysChecked = YES;
    run(cv, 1.0);
    NSData *art = cv->sheet->art.px;
    open_list(cv, NO);
    cv->picker->alwaysChecked = NO; // what happens to it now no longer shows
    run(cv, 0.05);
    assert(cv->sheet->art.px == art && cv->sheet->a.x > 0.0);
    double tick = cv->picker->tick.x;
    open_list(cv, YES);
    assert(cv->picker->wait == 0.0 && cv->picker->tick.x == tick);
    glide(cv, 100);
    assert(cv->sheet->art.px != art && [cv->sheet settled]);
}
// How strong `img`, covering `area`, is over 80 by 44 points of a 2x screen, stretched as the window server does it.
static void stretch(CGImageRef img, CGRect area, uint8_t *px) {
    CFDataRef data = CGDataProviderCopyData(CGImageGetDataProvider(img));
    const uint8_t *p = CFDataGetBytePtr(data) + 3; // alpha comes last, in blue-first pixels
    long w = (long)CGImageGetWidth(img), h = (long)CGImageGetHeight(img);
    double unit = area.size.width / (double)w;
    for (int y = 0; y < 88; y++) for (int x = 0; x < 160; x++) {
        double u = (x * 0.5 + 0.25 - 40.0 - area.origin.x) / unit - 0.5, v = (y * 0.5 + 0.25 - area.origin.y) / unit - 0.5, sum = 0.0;
        for (int k = 0; k < 4; k++) {
            long i = (long)floor(u) + (k & 1), j = (long)floor(v) + (k >> 1);
            if (i >= 0 && j >= 0 && i < w && j < h) sum += p[(j * w + i) * 4] * (1.0 - fabs(u - (double)i)) * (1.0 - fabs(v - (double)j));
        }
        px[y * 160 + x] = (uint8_t)lround(sum);
    }
    CFRelease(data);
}
static void test_nothing_snaps_as_it_lands(void) {
    // Walls spring past their mark and back. What has arrived between them only ever grows to its full size.
    for (int a = 0; a < 6; a++) for (int b = 0; b < 6; b++) {
        if (a == b) continue;
        HexAnnotCapsuleView *cv = shown(MODES[a]);
        set_mode(cv, MODES[b], YES);
        double last = 0.0;
        for (int f = 0; f < 100; f++) {
            run(cv, FRAME);
            double k = [cv poseOf:staying(cv)].a;
            assert(k >= last - 1e-9 && k <= 1.0);
            last = k;
        }
        assert(last == 1.0);
    }
    // The last line of a long list keeps its place above the glass's edge while that settles.
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    NSMutableString *many = [NSMutableString stringWithString:@"#meta\tscope=Notes\n"];
    for (int i = 0; i < 12; i++) [many appendFormat:@"s%d\tSession %d\t/tmp/d%d\t0\t\n", i, i, i];
    give_sessions(cv, many);
    open_list(cv, YES);
    double gap = -1.0, most = 0.0;
    for (int f = 0; f < 120; f++) {
        run(cv, FRAME);
        most = fmax(most, cv->stage.h.x - cv->stage.h.to);
        if (cv->sheet->a.x < 0.97) continue;
        double now = NSMaxY([cv shellRect]) - CGPointApplyAffineTransform(CGPointMake(0.0, AC_H + cv->sheet->tall), [cv poseOf:cv->sheet]).y;
        if (gap >= 0.0) assert(fabs(now - gap) < 0.6);
        gap = now;
    }
    assert(most > 3.0 && fabs(gap) < 1e-6);
    // Flung shut, the glass stops at the pill and doesn't dent it.
    AcStage s;
    ac_stage_init(&s, AC_H);
    s.h = (HgTrack){ 60.0, -6000.0, AC_H };
    for (int f = 0; f < 60; f++) { ac_stage_step(&s, FRAME); assert(s.h.x >= AC_H); }
    assert(s.h.x == AC_H && s.h.v == 0.0);
}
static void test_blur_never_steps(void) {
    for (double sigma = AC_FAINT; sigma <= 3.4; sigma += 0.01) {
        unsigned k[AC_TAPS + 1] = { 0 }, sum = 0;
        int reach = ac_gauss(sigma, k);
        assert(reach >= 1 && reach <= AC_TAPS);
        for (int i = 0; i <= reach; i++) { sum += i ? 2 * k[i] : k[0]; if (i) assert(k[i] <= k[i - 1] + (i == 1 ? 4 : 0)); } // the middle takes up what rounding left
        assert(sum == 256);
    }
    // Words, softened by as much either side of each point where the plate gets smaller, look the same.
    CGRect box = CGRectMake(-40, 0, 80, 44);
    AcArt art = ac_art(box, 2.0, ^(CGContextRef c) { hg_text(c, @"Saving\u2026", HG_F_BODY, -30.0, 22.0, 80.0, -1, hg_white(1.0)); });
    const double at[] = { 2.4, 4.8, 9.6 };
    for (int i = 0; i < 3; i++) {
        uint8_t px[2][160 * 88];
        for (int side = 0; side < 2; side++) {
            CGRect area = CGRectZero;
            CGImageRef img = ac_soften(&art, (at[i] + (side ? 0.005 : -0.005)) * 0.5, &area);
            stretch(img, area, px[side]);
            CGImageRelease(img);
        }
        int worst = 0, most = 0;
        for (int p = 0; p < 160 * 88; p++) { worst = MAX(worst, abs(px[0][p] - px[1][p])); most = MAX(most, px[0][p]); }
        assert(ac_plate_shrink(at[i] - 0.005) < ac_plate_shrink(at[i] + 0.005) && most > 20 && worst <= 10);
    }
    // Nothing to draw on, or nothing to draw, is nothing to show.
    CGRect none = CGRectNull;
    assert(ac_plate(&none, 2.0, 4.0, ^(CGContextRef c) { (void)c; }) == NULL);
}
static void test_the_shell_is_whole_at_any_size(void) {
    HexAnnotCapsuleView *cv = shown(AC_REC);
    const CGFloat sizes[][3] = { { 0, 0, 1 }, { 1, 44, 1 }, { 30, 44, 1 }, { 300, 20, 0.4 }, { 300, 44, 0 }, { 44, 44, 1.02 }, { 400, 600, 1 } };
    for (int i = 0; i < 7; i++) {
        [cv->shell moveTo:NSMakeRect(10, 10, sizes[i][0], sizes[i][1]) scale:sizes[i][2] alpha:1.0 dpp:2.0];
        assert(isfinite(cv->shell->radius) && cv->shell->radius >= 0.0 && cv->shell->radius <= fmin(sizes[i][0], sizes[i][1]) * 0.5);
        assert(isfinite(cv->shell->shadow.bounds.size.width) && isfinite(cv->shell->smoke));
    }
}
static void test_what_leaves_keeps_its_looks(void) {
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    say(cv, AC_SENDING, @"Sending to Docs\u2026");
    HexAnnotGroup *out = going(cv);
    NSData *art = out->art.px;
    cv->thumb = nil;
    cv->thumbSlot = NO;
    cv->title = @"Something else";
    give_sessions(cv, @"");
    smooth(cv);
    smooth(cv);
    assert(art && out->leaving && out->a.x > 0.0 && out->art.px == art);

    // Send and its chevron are one button, and are only ever drawn as one.
    cv = shown(AC_SAVED);
    give_sessions(cv, @"s2\tA new session\t/tmp/work\t0\t\ns1\tDocs\t/tmp/docs\t0\t\n");
    lay(cv, YES);
    for (int f = 0; f < 90; f++) {
        for (HexAnnotGroup *g in cv->groups) {
            int send = 0, more = 0;
            for (HexAnnotElem *e in g->elems) { send += e->el == AC_HIT_SEND; more += e->el == AC_HIT_CHEVRON; }
            assert(send == more);
        }
        smooth(cv);
    }
    assert([[cv elem:AC_HIT_SEND]->label isEqualToString:@"A new session"] && cv->groups.count == 1);

    // Changed while it was still appearing, what goes starts from where it stood.
    cv = shown(AC_REC);
    set_mode(cv, AC_SAVED, YES);
    run(cv, 0.1);
    HexAnnotGroup *all = staying(cv);
    HexAnnotElem *send = [cv elem:AC_HIT_SEND];
    CGAffineTransform t = [cv poseOf:all];
    assert(all->a.x > 0.0 && ![all settled]);
    give_sessions(cv, @"s2\tA new session\t/tmp/work\t0\t\n");
    lay(cv, YES);
    HexAnnotGroup *part = nil;
    for (HexAnnotGroup *g in cv->groups) if ([g->elems containsObject:send]) part = g;
    assert(part && part != all && part->leaving && part->a.x == all->a.x && CGAffineTransformEqualToTransform([cv poseOf:part], t));
    glide(cv, 100);
    assert(cv->groups.count == 1);
}
static void test_words_ride_the_wall_they_hang_from(void) {
    HexAnnotCapsuleView *cv = shown(AC_PROCESSING);
    HexAnnotElem *was = [cv elem:AC_EL_TITLE];
    say(cv, AC_PROCESSING, @"Transcribing a rather long recording\u2026");
    assert(cv->stage.w.to > cv->stage.w.x + 40.0);
    for (int f = 0; f < 60; f++) {
        for (HexAnnotGroup *g in cv->groups) if ([g->elems containsObject:was]) {
            assert(near(g->pivot.x + g->ride.x - (NSMinX([cv shellRect]) - NSMidX([cv shellRect])), AC_TEXT_X + was->w.x * 0.5));
        }
        smooth(cv);
    }
}
static void test_quick_changes_never_leave_it_bare(void) {
    // Processing, transcribing, saving and saved, each arriving `gap` frames after the last, and the list after that.
    for (int gap = 0; gap < 30; gap += gap < 6 ? 1 : 6) {
        HexAnnotCapsuleView *cv = shown(AC_REC);
        NSString *const steps[] = { @"Processing\u2026", @"Transcribing\u2026", @"Saving\u2026" };
        for (int i = 0; i < 3; i++) { say(cv, AC_PROCESSING, steps[i]); glide(cv, gap); }
        cv->thumbSlot = YES;
        cv->thumb = solid_thumb(0x00FF00);
        cv->thumbIn = hg_at(1.0);
        give_sessions(cv, @"");
        cv->detail = @"Checking\u2026";
        say(cv, AC_SAVED, @"Saved");
        glide(cv, gap);
        cv->detail = @"";
        for (int i = 0; i < 3; i++) { give_sessions(cv, i & 1 ? @"s1\tDocs\t/tmp/docs\t0\t\n" : SESSIONS); say(cv, AC_SAVED, @"Saved"); glide(cv, gap); }
        if (gap == 0) assert(cv->groups.count == 2 && staying(cv)->a.x == 0.0 && staying(cv)->elems.count == 5); // what was never seen isn't dissolved
        glide(cv, 120);
        assert(cv->groups.count == 1 && cv->stage.w.x == cv->stage.w.to && cv->groups[0]->elems.count == 5 && run(cv, FRAME) == AC_FRAMES_NONE);
    }
    // Something not yet seen doesn't start its wait over each time it changes.
    HexAnnotCapsuleView *cv = shown(AC_REC);
    for (int i = 0; i < 12; i++) { say(cv, AC_PROCESSING, i & 1 ? @"One" : @"Two"); smooth(cv); }
    assert([cv groupShowing:AC_EL_BADGE]->a.x > 0.0);
    // One arc hands over to the other without the ring going dim.
    for (double q = 0.5; q <= 1.0; q += 0.01) {
        double top = ac_arc_show(q), under = (1.0 - top) / (1.0 - 0.75 * top);
        for (double ink = 0.1; ink <= 1.0; ink += 0.1) {
            double both = 1.0 - (1.0 - top * ink) * (1.0 - under * ink);
            assert(both > ink * 0.85 && both < ink * 1.3);
        }
    }
}
static void test_frames_run_until_all_is_still(void) {
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    void (^const acts[])(void) = {
        ^{ open_list(cv, YES); }, ^{ cv->picker->alwaysChecked = YES; }, ^{ open_list(cv, NO); }, ^{ cv->stage.dx.to = 40.0; },
        ^{ cv->stage.dy.x = -90.0; }, ^{ cv->copied = YES; lay(cv, YES); }, ^{ set_mode(cv, AC_ERROR, YES); }, ^{ [cv clear]; ac_stage_leave(&cv->stage); },
    };
    for (int i = 0; i < 8; i++) {
        acts[i]();
        int n = 0;
        while (run(cv, FRAME) != AC_FRAMES_NONE) assert(++n < 200);
        assert(n > 5 && !ac_stage_step(&cv->stage, FRAME) && ![cv->picker stepBy:FRAME reduced:NO]);
        for (HexAnnotGroup *g in cv->groups) assert([g settled] && g->sigma == 0.0 && !g->stale);
    }
    // A stalled main thread, or a clock that runs backwards, resumes the motion where it stopped.
    cv = shown(AC_REC);
    set_mode(cv, AC_SAVED, YES);
    double from = cv->stage.w.x, to = cv->stage.w.to;
    run(cv, FRAME);
    [cv stepTo:g_time += 30.0];
    assert(fabs(cv->stage.w.x - to) > 0.25 * fabs(to - from));
    double x = cv->stage.w.x;
    [cv stepTo:g_time - 5.0];
    assert(cv->stage.w.x == x && sane(cv));
    [cv stepTo:g_time];
    glide(cv, 100);
}
static void test_the_panel_holds_still(void) {
    const NSRect area = NSMakeRect(-1440, 100, 1440, 860);
    const CGFloat top = NSMaxY(area) - AC_TOP_GAP;
    // One panel for every state, wherever along the menu bar the pill is.
    for (CGFloat at = NSMinX(area) - 50.0; at <= NSMaxX(area) + 50.0; at += 35.0) {
        AcPlace one = annot_place(area, at, top, 120.0, 0.0, NO);
        for (CGFloat w = 120.0; w <= AC_SAVED_MAX_W; w += 44.0) for (CGFloat tall = 0.0; tall < 500.0; tall += 90.0) {
            AcPlace p = annot_place(area, at, top, w, tall, tall > 0.0);
            CGFloat x = NSMidX(p.frame) + p.x;
            assert(NSEqualRects(p.frame, one.frame));
            assert(x - w * 0.5 >= NSMinX(area) + 11.0 && x + w * 0.5 <= NSMaxX(area) - 11.0);                    // on screen
            assert(NSWidth(p.frame) * 0.5 - fabs(p.x) - w * 0.5 >= AC_PAD_X - 1.0 && p.x == round(p.x)); // and its shadow in the panel
        }
    }
    // Low on the screen it reaches no further than the screen does, or it would belong to a display below. A list
    // that opens there lifts it by just enough.
    AcPlace low = annot_place(area, -700.0, NSMinY(area) + 120.0, 200.0, 0.0, NO), up = annot_place(area, -700.0, NSMinY(area) + 120.0, 200.0, 400.0, YES);
    assert(NSMinY(low.frame) >= NSMinY(area) - AC_PAD_BOT - 1.0 && NSMaxY(low.frame) - AC_PAD_TOP == NSMinY(area) + 120.0);
    assert(NSMaxY(up.frame) - AC_PAD_TOP - AC_H - 400.0 == NSMinY(area) + 8.0 && NSHeight(up.frame) >= AC_PAD_TOP + AC_H + 400.0);
    AcPlace tight = annot_place(NSMakeRect(0, 0, 400, 300), 10.0, 290.0, 200.0, 0.0, NO); // narrower than the panel
    assert(NSMidX(tight.frame) == 200.0 && tight.x == 112.0 - 200.0);

    // Off its middle the island still opens, morphs and closes on one line.
    HexAnnotCapsuleView *cv = shown(AC_SAVED);
    cv->stage.dx = hg_at(-60.0);
    open_list(cv, YES);
    for (int i = 0; i < 100; i++) { smooth(cv); assert(near(NSMidX([cv shellRect]), NSMidX(cv.bounds) - 60.0)); }
    open_list(cv, NO);
    glide(cv, 100);
    assert(run(cv, FRAME) == AC_FRAMES_NONE);
}
static void test_a_state_without_a_picture_keeps_the_last(void) {
    HexAnnotController *c = [[HexAnnotController alloc] init];
    HexAnnotCapsuleView *cv = c->capView = shown(AC_SAVED);
    id green = cv->thumb;
    c->thumbPathCur = @"/nonexistent/a.png";
    [c loadThumb:@""];
    assert(cv->thumb == green && !cv->thumbSlot);
    [c loadThumb:@"/nonexistent/a.png"]; // back again, as after Undo
    assert(cv->thumb == green && cv->thumbSlot && cv->thumbIn.x == 1.0);
    [c loadThumb:@"/nonexistent/b.png"];
    assert(cv->thumb == nil && cv->thumbSlot && cv->thumbIn.x == 0.0);
    c->thumbGone = YES; // it could not be read
    [c loadThumb:@"/nonexistent/b.png"];
    assert(!cv->thumbSlot);

    // The next recording takes the island over with its picture's name, and without the last one's voice.
    HexAnnotController *next = [[HexAnnotController alloc] init];
    for (int i = 0; i < 20; i++) { hg_meter_feed(&cv->meter, 0.1); hg_meter_step(&cv->meter, FRAME); }
    assert(cv->meter.voice.level > 0.1);
    [next adoptCapsuleFrom:c];
    assert(next->capView == cv && !c->capView && cv->meter.voice.level == 0.0 && [next->thumbPathCur isEqualToString:c->thumbPathCur] && next->thumbGone);
    [NSEvent removeMonitor:next->mouseLocal];
    [NSEvent removeMonitor:next->mouseGlobal];
    next->mouseLocal = next->mouseGlobal = nil;

    // While no frames run the caret still blinks, on the deadline's clock.
    HexAnnotController *lists = [[HexAnnotController alloc] init];
    cv = lists->capView = shown(AC_SAVED);
    open_list(cv, YES);
    run(cv, 1.0);
    cv->picker->caretOriginSec = 5000.0;
    [lists runDeadlines:5000100];
    NSData *on = [cv->sheet->art.px copy];
    [lists runDeadlines:5000100 + (uint64_t)(AC_CARET_HALF * 1000.0)];
    assert(cv->clock > 5000.5 && ![on isEqualToData:cv->sheet->art.px]);
}
static void test_icons_are_ready_before_the_list_opens(void) {
    HexAnnotAlwaysState *ap = [[HexAnnotAlwaysState alloc] init];
    [ap loadFromParsed:annot_parse_sessions_tsv(@"#meta\talways=1\n#scope\tapp\tFinder\tAny window\tcom.apple.finder\t1\n#scope\tsite\ta.example\tSite\t\t0\n")];
    [ap warmIcons:2.0];
    assert(ap->iconCache.count == 1); // one app, and nothing for the site
    [ap warmIcons:2.0];
    assert(ap->iconCache.count == 1);
}
#endif
