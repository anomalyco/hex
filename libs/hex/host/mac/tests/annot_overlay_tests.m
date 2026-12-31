// Headless ASan+UBSan tests for the Annotate overlay: ink, laser, the "Send to" list's keys and what the capsule
// waits for. The island itself is in annot_capsule_tests.h. Springs run on synthetic time and drawing goes into
// offscreen bitmaps, so no window opens and no display wakes.
#import <assert.h>
#import <stdio.h>
#import <string.h>
#import <math.h>

void hex_mac_wake_ui(void) {}

#import "annot_overlay_mac.m"
#import "annot_capsule_tests.h"
#import "annot_motion_tests.h"
#import "annot_rim_tests.h"
#import "annot_cursor_tests.h"

static void test_constants_match_rust_hex(void) {
    assert(AC_INK == 0xFF3B30);
    assert(AC_LASER == 0xFF2930);
    assert(fabs(HEX_ANNOT_INK_WIDTH - 4.5) < 1e-6);
    assert(HEX_ANNOT_LASER_TAIL_MS == 420u);
    assert(fabs(HEX_ANNOT_POINTER_DOT_D - 4.0) < 1e-6);
    assert(fabs(HEX_ANNOT_GLOW_WIDTH - 20.0) < 1e-6);
    assert(fabs(HEX_ANNOT_GLOW_BLUR - 14.0) < 1e-6);
    assert(fabs(annot_glow_alpha(0)) < 1e-6);
    assert(fabs(annot_glow_alpha(200) - 0.45) < 1e-6);
    assert(annot_glow_alpha(725) > 0.15 && annot_glow_alpha(725) < 0.30);
    assert(fabs(annot_glow_alpha(1100)) < 1e-6);
}

static void test_smooth_ink_and_laser(void) {
    HexAnnotSample out[256];
    assert(annot_smooth_ink_points(NULL, 0, out, 256) == 0);

    CGPoint one = CGPointMake(10.0, 20.0);
    assert(annot_smooth_ink_points(&one, 1, out, 256) == 1);
    assert(fabs(out[0].w - 0.85) < 1e-6);

    // Slow then fast stroke: fast segment gets thinner pressure than slow segment.
    CGPoint pts[6] = {
        { 0, 0 }, { 2, 0 }, { 4, 0 }, { 6, 0 }, { 50, 10 }, { 110, 25 }
    };
    size_t sn = annot_smooth_ink_points(pts, 6, out, 256);
    assert(sn > 6);
    assert(fabs(out[0].x - 0.0) < 1e-6);
    assert(fabs(out[sn - 1].x - 110.0) < 1e-6 && fabs(out[sn - 1].y - 25.0) < 1e-6);
    CGFloat maxW = 0.0, minW = 10.0;
    for (size_t i = 0; i < sn; i++) {
        assert(out[i].w >= 0.649 && out[i].w <= 1.121);
        if (out[i].w > maxW) maxW = out[i].w;
        if (out[i].w < minW) minW = out[i].w;
    }
    assert(maxW > minW + 0.05);

    // Laser 420 ms window + interpolated cutoff + taper.
    HexAnnotTimedPt tp[4] = {
        { 0, 0, 100 }, { 100, 0, 300 }, { 200, 0, 500 }, { 300, 0, 600 }
    };
    HexAnnotSample win[8];
    // now = 620 -> cutoff = 200 (halfway between t=100 x=0 and t=300 x=100 => x=50, life=0).
    size_t wn = annot_slice_laser_window(tp, 4, 620, 420, win, 8);
    assert(wn == 4);
    assert(fabs(win[0].x - 50.0) < 1e-3 && fabs(win[0].w) < 1e-6);
    assert(win[wn - 1].w > 0.9);

    HexAnnotSample lsm[512];
    size_t ln = annot_smooth_laser_points(win, wn, lsm, 512);
    assert(ln >= 4);
    assert(lsm[0].w < 1e-6); // needle tail
    assert(lsm[ln - 1].w > 0.8); // bright tip

    // Expired laser window.
    assert(annot_slice_laser_window(tp, 4, 1100, 420, win, 8) == 0);
}

// ---- Laser ----
static HexAnnotStroke *laser_stroke(int n, uint64_t step, NSPoint (^at)(double u)) {
    HexAnnotStroke *s = [[HexAnnotStroke alloc] init];
    s->laser = YES;
    for (int i = 0; i < n; i++) {
        [s->points addObject:[NSValue valueWithPoint:at((double)i / (n - 1))]];
        [s->dts addObject:@(step * (uint64_t)i)];
    }
    s->t1 = step * (uint64_t)(n - 1);
    return s;
}
static void test_laser_is_whole_and_nests(void) {
    // A figure eight, which crosses itself, with a sharp turn at the end.
    HexAnnotStroke *s = laser_stroke(52, 8, ^NSPoint(double u) {
        return u < 0.9 ? NSMakePoint(300.0 + 160.0 * sin(u * 7.0), 200.0 + 90.0 * sin(u * 14.0)) : NSMakePoint(303.0 - 900.0 * (u - 0.9), 216.0 + 40.0 * u);
    });
    CALayer *beam = annot_beam_layer();
    annot_beam_aim(beam, s, 410);
    assert(beam.sublayers.count == ANNOT_BEAM_PARTS);
    HexAnnotTimedPt tp[52];
    HexAnnotSample win[60], sm[900];
    for (int i = 0; i < 52; i++) tp[i] = (HexAnnotTimedPt){ s->points[i].pointValue.x, s->points[i].pointValue.y, s->dts[i].unsignedLongLongValue };
    size_t wn = annot_slice_laser_window(tp, 52, 410, HEX_ANNOT_LASER_TAIL_MS, win, 60), sn = annot_smooth_laser_points(win, wn, sm, 900);
    assert(sn > 200);
    CGRect wider = CGRectInfinite;
    for (int k = 0; k < ANNOT_BEAM_PARTS; k++) {
        CAShapeLayer *l = (CAShapeLayer *)beam.sublayers[k];
        CGRect box = CGPathGetBoundingBox(l.path);
        assert([l.fillRule isEqualToString:kCAFillRuleNonZero] && CGRectContainsRect(wider, box)); // outermost first
        wider = box;
        for (size_t i = 0; i < sn; i++) {
            // No holes along the line, least of all where it crosses itself or turns back.
            CGFloat r = annot_beam_radius(k, sm[i].w);
            if (r > 0.5) assert(CGPathContainsPoint(l.path, NULL, CGPointMake(sm[i].x, sm[i].y), false));
        }
    }
    CGRect line = CGPathGetBoundingBox(((CAShapeLayer *)beam.sublayers[ANNOT_BEAM_CORE]).path), glow = CGPathGetBoundingBox(((CAShapeLayer *)beam.sublayers[0]).path);
    assert(CGRectContainsRect(CGRectInset(line, -ANNOT_BEAM_REACH, -ANNOT_BEAM_REACH), glow));

    // Thinning keeps the ends, and never strays from the line it thins.
    HexAnnotSample few[900];
    memcpy(few, sm, sizeof few);
    size_t fn = annot_thin_samples(few, sn);
    assert(fn < sn && few[0].x == sm[0].x && few[fn - 1].x == sm[sn - 1].x);
    for (size_t i = 0; i < sn; i++) {
        double best = 1e9;
        for (size_t j = 1; j < fn; j++) {
            double dx = few[j].x - few[j - 1].x, dy = few[j].y - few[j - 1].y, dd = dx * dx + dy * dy;
            double u = dd > 0.0 ? hg_unit(((sm[i].x - few[j - 1].x) * dx + (sm[i].y - few[j - 1].y) * dy) / dd) : 0.0;
            best = fmin(best, hypot(few[j - 1].x + dx * u - sm[i].x, few[j - 1].y + dy * u - sm[i].y));
        }
        assert(best < 0.25);
    }
    HexAnnotStroke *far = laser_stroke(52, 8, ^NSPoint(double u) { return NSMakePoint(80.0 + 2400.0 * u, 120.0 + 1200.0 * u); });
    for (int i = 0; i < 52; i++) tp[i] = (HexAnnotTimedPt){ far->points[i].pointValue.x, far->points[i].pointValue.y, far->dts[i].unsignedLongLongValue };
    wn = annot_slice_laser_window(tp, 52, 410, HEX_ANNOT_LASER_TAIL_MS, win, 60);
    sn = annot_smooth_laser_points(win, wn, sm, 900);
    assert(sn > 600 && annot_thin_samples(sm, sn) < 160); // straight across a 5K screen
}
static void test_laser_goes_with_its_tail(void) {
    HexAnnotController *c = [[HexAnnotController alloc] init];
    c->canvasOnly = YES;
    c->canvas = [[HexAnnotCanvasView alloc] initWithFrame:NSMakeRect(0, 0, 700, 420)];
    c->canvas.wantsLayer = YES;
    CALayer *layer = c->canvas.layer;
    HexAnnotStroke *s = laser_stroke(60, 10, ^NSPoint(double u) { return NSMakePoint(40.0 + 600.0 * u, 210.0); });
    [c->strokes addObject:s];
    c->capStart = 1000;
    assert([c tickCanvas:1600] && layer.sublayers.count == 1 && s->beam.superlayer == layer);
    CGRect now = CGPathGetBoundingBox(((CAShapeLayer *)s->beam.sublayers[0]).path);
    assert(CGRectGetMinX(now) > 180.0 && CGRectGetMaxX(now) > 640.0); // the last 420 ms of it
    assert([c tickCanvas:1900] && CGPathGetBoundingBox(((CAShapeLayer *)s->beam.sublayers[0]).path).size.width < now.size.width);
    assert(![c tickCanvas:2100] && c->strokes.count == 0 && layer.sublayers.count == 0); // nothing left behind
    // Discarding takes all of it at once.
    [c->strokes addObject:s];
    c->active = laser_stroke(20, 10, ^NSPoint(double u) { return NSMakePoint(40.0 + 60.0 * u, 100.0); });
    s->beam = nil;
    assert([c tickCanvas:1500] && layer.sublayers.count == 2);
    c->activeFromPtr = YES;
    [c wipe];
    assert(layer.sublayers.count == 0 && c->strokes.count == 0 && c->active == nil && !c->activeFromPtr);
}
static void test_discard_without_active_stroke(void) {
    // Clicking Discard on the capsule happens with active == nil (not mid-stroke).
    HexAnnotController *c = [[HexAnnotController alloc] init];
    c->canvasOnly = NO;
    c->recActive = YES;
    c->canvas = [[HexAnnotCanvasView alloc] initWithFrame:NSMakeRect(0, 0, 700, 420)];
    c->canvas.wantsLayer = YES;
    CALayer *layer = c->canvas.layer;

    // Empty wipe with active == nil must not dereference active->beam.
    assert(c->active == nil);
    [c wipe];
    assert(layer.sublayers.count == 0 && c->strokes.count == 0 && c->active == nil);

    // Wipe with a finished laser stroke and active == nil removes its beam cleanly.
    HexAnnotStroke *done = laser_stroke(20, 10, ^NSPoint(double u) { return NSMakePoint(40.0 + 120.0 * u, 180.0); });
    [c->strokes addObject:done];
    c->capStart = 1000;
    [c shine:done at:150];
    assert(layer.sublayers.count == 1 && c->active == nil);
    [c wipe];
    assert(layer.sublayers.count == 0 && c->strokes.count == 0 && c->active == nil);

    // Full capsule X -> Discard flow with active == nil emits ANNOT_ACT_CANCEL once and clears queued lines.
    while (hex_mac_annot_overlay_poll_action() != 0) {}
    pthread_mutex_lock(&g_annot_mu);
    uint64_t seq = ++g_annot_seq;
    g_annot_open_seq = seq;
    g_annot_terminal_latched = NO;
    if (!g_annot_lines) g_annot_lines = [[NSMutableArray alloc] init];
    [g_annot_lines addObject:annot_make_line(@"0\t10\t700\t420\t0\t#FF3B30\t4.5\t0,0,0\n")];
    pthread_mutex_unlock(&g_annot_mu);

    c->openSeq = seq;
    c->capView = shown(AC_REC);
    c->capView.host = c;
    done->beam = nil;
    [c->strokes addObject:done];
    [c shine:done at:150];
    assert(layer.sublayers.count == 1 && c->active == nil);

    [c capsuleHit:AC_HIT_X shift:NO];
    assert(c->capView->confirmDiscard);
    [c capsuleHit:AC_HIT_DISCARD shift:NO];
    assert(layer.sublayers.count == 0 && c->strokes.count == 0 && c->active == nil);
    // Second Discard is ignored once the terminal cancel action is latched.
    [c capsuleHit:AC_HIT_DISCARD shift:NO];

    pthread_mutex_lock(&g_annot_mu);
    assert(g_annot_terminal_latched);
    assert(g_annot_lines.count == 0);
    assert(g_annot_ring_n == 1 && g_annot_ring[g_annot_ring_head] == ANNOT_ACT_CANCEL);
    g_annot_ring_head = 0;
    g_annot_ring_n = 0;
    g_annot_close_seq = seq;
    g_annot_terminal_latched = NO;
    pthread_mutex_unlock(&g_annot_mu);

    [c leave];
    [c teardown];
}
static void test_one_glow_tile_fits_every_screen(void) {
    // One glow tile, stretched through its middle, is the glow of a screen of any size.
    const size_t W = 300, H = 220, N = (size_t)ANNOT_GLOW_TILE;
    uint8_t *whole = (uint8_t *)calloc(W * H, 4), *tile = (uint8_t *)calloc(N * N, 4);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef a = CGBitmapContextCreate(whole, W, H, 8, W * 4, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGContextRef b = CGBitmapContextCreate(tile, N, N, 8, N * 4, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    assert(whole && tile && a && b);
    annot_draw_glow(a, NSMakeRect(0, 0, W, H), ANNOT_GLOW_PEAK, HEX_ANNOT_GLOW_BLUR);
    CGImageRef img = annot_glow_tile(1.0);
    CGContextDrawImage(b, CGRectMake(0, 0, N, N), img);
    CGImageRelease(img);
    for (size_t y = 0; y < H; y++) for (size_t x = 0; x < W; x++) {
        size_t tx = x < N / 2 ? x : (x + N / 2 >= W ? x + N - W : N / 2), ty = y < N / 2 ? y : (y + N / 2 >= H ? y + N - H : N / 2);
        assert(abs((int)whole[(y * W + x) * 4 + 3] - tile[(ty * N + tx) * 4 + 3]) <= 1);
    }
    CGContextRelease(a);
    CGContextRelease(b);
    free(whole);
    free(tile);
    CALayer *glow = annot_glow_layer(NSMakeRect(0, 0, 300, 220), 2.0);
    assert(glow.opacity == 0.0f && glow.animationKeys.count == 1); // fades by itself and stays gone
}
static void test_offscreen_render_smoke(void) {
    const size_t W = 460, H = 360;
    uint8_t *buf = (uint8_t *)calloc(W * H * 4, 1);
    assert(buf != NULL);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(buf, W, H, 8, W * 4, cs,
                                             (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    assert(ctx != NULL);

    // 1. Full-screen edge glow lights the edge and leaves the center untouched.
    annot_draw_glow(ctx, NSMakeRect(0, 0, W, H), ANNOT_GLOW_PEAK, HEX_ANNOT_GLOW_BLUR);
    uint8_t edgeA = buf[(2 * W + (W / 2)) * 4 + 3];
    uint8_t midA = buf[((H / 2) * W + (W / 2)) * 4 + 3];
    assert(edgeA > 10);
    assert(midA == 0);

    // 2. Smoothed ink and the pointer draw without UB/ASan faults.
    memset(buf, 0, W * H * 4);
    NSGraphicsContext *ngc = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES];
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = ngc;
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, 0, H);
    CGContextScaleCTM(ctx, 1, -1);

    HexAnnotStroke *ink = [[HexAnnotStroke alloc] init];
    ink->t0 = 0; ink->t1 = 100; ink->bbox = NSMakeRect(20, 20, 120, 60);
    [ink->points addObject:[NSValue valueWithPoint:NSMakePoint(20, 20)]];
    [ink->points addObject:[NSValue valueWithPoint:NSMakePoint(70, 50)]];
    [ink->points addObject:[NSValue valueWithPoint:NSMakePoint(140, 80)]];
    [ink->dts addObjectsFromArray:@[ @0, @50, @100 ]];
    annot_draw_ink(ctx, ink, 0.8);
    annot_draw_pointer(NSMakePoint(250, 160));
    assert(abs(buf[(20 * W + 20) * 4 + 3] - 204) <= 2 && buf[(160 * W + 250) * 4 + 3] == 255); // ink at 80%, and a solid dot

    CGContextRestoreGState(ctx);
    [NSGraphicsContext restoreGraphicsState];
    CGContextRelease(ctx);
    CGColorSpaceRelease(cs);
    free(buf);

    // Custom pen cursor hotspot matches Rust Hex (3.5, 28.5).
    NSCursor *pc = annot_pen_cursor();
    assert(pc != nil);
    assert(fabs(pc.hotSpot.x - 3.5) < 1e-6 && fabs(pc.hotSpot.y - 28.5) < 1e-6);
}

static void test_list_parses_filters_and_takes_keys(void) {
    NSString *tsv =
        @"#meta\tscope=github.com\tundo_ms=12000\talways=1\n"
        @"ses_1\tAlpha\t/tmp/alpha\t1\tSite rule\n"
        @"ses_2\tBeta\t/tmp/beta\t0\t\n"
        @"ses_3\tGamma\t/tmp/gamma-repo\t0\t\n";
    HexAnnotParsedSessions *ps = annot_parse_sessions_tsv(tsv);
    assert([ps->scope isEqualToString:@"github.com"]);
    assert(ps->undoMs == 12000);
    assert(ps->alwaysState == 1);
    assert(ps->rows.count == 3);
    // #meta must not shift 0-based origIndex.
    assert(ps->rows[0]->origIndex == 0 && ps->rows[0]->suggested);
    assert([ps->rows[0]->reason isEqualToString:@"Site rule"]);
    assert(ps->rows[1]->origIndex == 1 && !ps->rows[1]->suggested);
    assert(ps->rows[2]->origIndex == 2);

    HexAnnotPickerState *pk = [[HexAnnotPickerState alloc] init];
    pk->all = ps->rows;
    pk->scope = ps->scope;
    [pk resetForOpen];
    assert(pk->filtered.count == 3);
    CGFloat h = [pk layoutForWidth:360.0];
    assert(h > 180.0);
    // Should have Suggested header + 1 row + Recent header + 2 rows = 5 slots.
    assert(pk->slotN == 5);
    assert(pk->slots[0].kind == 0 && pk->slots[0].isSuggestedHeader);
    assert(pk->slots[2].kind == 0 && !pk->slots[2].isSuggestedHeader);
    assert(pk->alwaysR.size.height > 0.0);
    assert([pk hitLocal:mid(pk->alwaysR) height:h] == AC_HIT_ALWAYS_TOGGLE);
    assert([pk hitLocal:mid(pk->alwaysR) height:h - 60.0] != AC_HIT_ALWAYS_TOGGLE); // it hangs from the bottom edge

    // Filter by typing "gam".
    BOOL close = NO, send = NO, rem = NO;
    assert([pk handleKeyCode:5 chars:@"g" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert([pk handleKeyCode:0 chars:@"a" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert([pk handleKeyCode:46 chars:@"m" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert(pk->filtered.count == 1);
    assert([pk selectedRow]->origIndex == 2);

    // Shift+Return sends with remember=YES.
    assert([pk handleKeyCode:36 chars:@"\r" mods:NSEventModifierFlagShift outClose:&close outSend:&send outRemember:&rem]);
    assert(send && rem && !close);

    // Plain Return with alwaysChecked=YES also remembers.
    pk->alwaysChecked = YES;
    assert([pk handleKeyCode:36 chars:@"\r" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert(send && rem && !close);

    // Plain Return with alwaysChecked=NO sends without remembering.
    pk->alwaysChecked = NO;
    assert([pk handleKeyCode:36 chars:@"\r" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert(send && !rem && !close);

    // Cmd+Backspace clears query; Down/Up navigates; Esc closes.
    assert([pk handleKeyCode:51 chars:@"" mods:NSEventModifierFlagCommand outClose:&close outSend:&send outRemember:&rem]);
    assert(pk->filtered.count == 3);
    assert([pk handleKeyCode:125 chars:@"" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert(pk->selected == 1);
    assert([pk handleKeyCode:126 chars:@"" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert(pk->selected == 0);
    assert([pk handleKeyCode:53 chars:@"" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert(close);

    // Opens at once, then closes, landing exactly both times.
    pk->open.to = 1.0;
    assert([pk stepBy:FRAME reduced:NO] && pk->open.x > 0.0);
    int n = 0;
    while ([pk stepBy:FRAME reduced:NO] && ++n < 240) {}
    assert(n < 120 && pk->open.x == 1.0);
    pk->open.to = 0.0;
    for (n = 0; [pk stepBy:FRAME reduced:NO] && ++n < 240;) {}
    assert(n < 60 && pk->open.x == 0.0);

    // Fewer sessions make a shorter list, and none at all still leaves a line that says so.
    CGFloat full = [pk layoutForWidth:360.0];
    pk->query = @"gam";
    [pk refilter];
    CGFloat fewer = [pk layoutForWidth:360.0];
    pk->query = @"nothing like it";
    [pk refilter];
    assert(fewer < full && [pk layoutForWidth:360.0] < fewer && pk->slotN == 1 && pk->slots[0].kind == 2);

    // 500-session TSV (> 64 KiB) passes annot_str_cap untruncated, caps at AC_MAX_SESSIONS (500),
    // supports empty-title fallback, multi-word search across title + dir, and high-index send actions.
    NSMutableString *big = [NSMutableString stringWithString:@"#meta\tscope=example.com\n"];
    for (int i = 0; i < 520; i++) {
        NSString *title = i == 250 ? @"Polish annotation capsule picker"
                        : (i == 499 ? @"" : [NSString stringWithFormat:@"Synthetic task number %03d with padding words for size", i]);
        NSString *dir = i == 250 ? @"/tmp/workspace/alpha-hex-repo"
                      : [NSString stringWithFormat:@"/tmp/workspace/projects/synthetic-folder-%03d/subdirectory-padding", i];
        [big appendFormat:@"ses_syn_%03d\t%@\t%@\t%d\t%@\n", i, title, dir, i == 0 ? 1 : 0, i == 0 ? @"Site rule" : @""];
    }
    NSData *bigUtf8 = [big dataUsingEncoding:NSUTF8StringEncoding];
    assert(bigUtf8.length > ANNOT_STR_CAP);
    NSString *roundTrip = annot_str_cap((const uint8_t *)bigUtf8.bytes, (uint64_t)bigUtf8.length, ANNOT_SESSIONS_TSV_CAP);
    assert(roundTrip.length == big.length);
    assert(annot_str((const uint8_t *)bigUtf8.bytes, (uint64_t)bigUtf8.length).length < big.length);

    HexAnnotParsedSessions *bps = annot_parse_sessions_tsv(roundTrip);
    assert(bps->rows.count == AC_MAX_SESSIONS && bps->rows.count == 500);
    assert(bps->rows[250]->origIndex == 250);
    assert(bps->rows[499]->origIndex == 499 && [bps->rows[499]->title isEqualToString:@"ses_syn_499"]);

    HexAnnotPickerState *bpk = [[HexAnnotPickerState alloc] init];
    bpk->all = bps->rows;
    bpk->scope = bps->scope;
    [bpk resetForOpen];
    assert(bpk->filtered.count == 500);
    [bpk moveSelection:20];
    assert(bpk->selected == 20 && bpk->scrollTop > 0);
    // Multi-word query splits on whitespace and matches across title + dir, resetting selection & scroll.
    bpk->query = @"  alpha-hex   CAPSULE ";
    [bpk refilter];
    assert(bpk->filtered.count == 1 && bpk->selected == 0 && bpk->scrollTop == 0);
    assert([bpk selectedRow]->origIndex == 250);
    // Typing after navigating also resets selection & scroll to the top match.
    bpk->query = @"";
    [bpk refilter];
    [bpk moveSelection:15];
    assert(bpk->selected == 15 && bpk->scrollTop > 0);
    assert([bpk handleKeyCode:0 chars:@"4" mods:0 outClose:&close outSend:&send outRemember:&rem]);
    assert(bpk->selected == 0 && bpk->scrollTop == 0 && bpk->filtered.count > 10);

    // Action IDs for origIndex = 250 and 499 (plain and Always) do not collide or get dropped.
    while (hex_mac_annot_overlay_poll_action() != 0) {}
    HexAnnotController *sc = [[HexAnnotController alloc] init];
    [sc sendSessionOrigIndex:250 remember:NO];
    [sc sendSessionOrigIndex:250 remember:YES];
    [sc sendSessionOrigIndex:499 remember:NO];
    [sc sendSessionOrigIndex:499 remember:YES];
    [sc sendSessionOrigIndex:ANNOT_ACT_SEND_SPAN remember:NO];
    assert(hex_mac_annot_overlay_poll_action() == 350);
    assert(hex_mac_annot_overlay_poll_action() == 10250);
    assert(hex_mac_annot_overlay_poll_action() == 599);
    assert(hex_mac_annot_overlay_poll_action() == 10499);
    assert(hex_mac_annot_overlay_poll_action() == 0);
}

// ---- What the capsule waits for ----
static void test_one_deadline_at_a_time(void) {
    // And none at all while something is being read under the pointer.
    HexAnnotController *c = [[HexAnnotController alloc] init];
    assert([c nextDeadline:5000] == 0);
    c->capView = shown(AC_SAVED);
    c->resShownAt = c->hoverLeftAt = 5000;
    assert([c nextDeadline:6000] == 30000);
    c->copiedUntil = 7000;
    assert([c nextDeadline:6000] == 7000);
    c->copiedUntil = 0;
    c->held = YES;
    assert([c nextDeadline:6000] == 0);
    c->held = NO;
    c->capView->dropOpen = YES;
    c->capView->picker->caretOriginSec = 6.0;
    assert([c nextDeadline:6100] == 6530); // the caret's next blink
    assert([c nextDeadline:6000 + 60000] == 0);
    c->capView->dropOpen = NO;
    set_mode(c->capView, AC_REC, NO);
    assert([c nextDeadline:6000] == 0);
    c->capView->confirmDiscard = YES;
    c->confirmAt = 6000;
    assert([c nextDeadline:6100] == 10000);
}
static void test_a_pointer_holds_undo(void) {
    // A countdown that starts under a pointer at rest runs. Moving on the capsule holds it, and leaving lets it go
    // on from where it stood.
    NSPoint rest = NSMakePoint(700, 900);
    assert(!annot_holds(YES, NO, rest, NSMakePoint(701, 901)));
    assert(annot_holds(YES, NO, rest, NSMakePoint(704, 900)) && annot_holds(YES, YES, rest, rest));
    assert(!annot_holds(NO, YES, rest, NSMakePoint(704, 900)));
    HexAnnotController *c = [[HexAnnotController alloc] init];
    HexAnnotCapsuleView *cv = c->capView = shown(AC_SENT);
    cv->undoWindowMs = 12000;
    cv->undoUntilMs = 100000;
    c->undoLimit = 100000 + AC_UNDO_STRETCH_MS;
    assert([c nextDeadline:91000] == 100000);
    [c holdUndo:YES at:91000];
    assert(cv->undoHeld && cv->undoHeldLeftMs == 9000 && [cv undoActiveAt:110000]);
    [c holdUndo:NO at:97000];
    assert(!cv->undoHeld && cv->undoUntilMs == 106000 && [cv undoActiveAt:105000]);

    // It can't be held for ever: whoever does the undoing stops waiting. So the ring runs out in time however long
    // the pointer stays, and never shows time that isn't there.
    [c holdUndo:YES at:104000];
    assert(cv->undoHeldLeftMs == 2000 && [c nextDeadline:104000] == 123000);
    [c runDeadlines:122000];
    assert(cv->undoHeld);
    [c runDeadlines:123000];
    assert(!cv->undoHeld && cv->undoUntilMs == 125000 && [cv undoActiveAt:124000]);
    [c holdUndo:YES at:124000];
    assert(!cv->undoHeld && ![cv undoActiveAt:125000]);
    [c->deadline invalidate];
}
static void test_always_popover_parses_hits_keys_and_pauses(void) {
    NSString *tsv =
        @"#meta\tscope=github.com/acme/web-app\tscope_kind=site\tundo_ms=12000\talways=1\tsaved_scope=0\tsaved_dest=0\n"
        @"#scope\tsite\tgithub.com/acme/web-app\tThis page and pages under it\t\t1\n"
        @"#scope\tsite\tgithub.com\tThe whole site\t\t0\n"
        @"#scope\tapp\tSafari\tAny window of this app\tcom.apple.Safari\t0\n"
        @"#dest\tsession\tFix layout\tThis session, always\t1\n"
        @"#dest\tproject\tweb-app\tNewest session in ~/code/web-app\t0\n"
        @"ses_1\tFix layout\t/tmp/web-app\t0\t\n";
    HexAnnotParsedSessions *ps = annot_parse_sessions_tsv(tsv);
    assert(ps->scopeKind == AC_SK_SITE && ps->alwaysState == 1 && ps->undoMs == 12000);
    assert(ps->scopes.count == 3 && ps->dests.count == 2);
    assert(ps->rows.count == 1 && ps->rows[0]->origIndex == 0); // #scope/#dest do not advance rowIdx
    assert(ps->scopes[0]->kind == AC_SK_SITE && ps->scopes[0]->isDefault);
    assert(ps->scopes[2]->kind == AC_SK_APP && [ps->scopes[2]->bundleId isEqualToString:@"com.apple.Safari"]);
    assert(ps->dests[1]->kind == AC_DK_PROJECT && !ps->dests[1]->isDefault);

    // Drain any queued actions.
    while (hex_mac_annot_overlay_poll_action() != 0) {}

    // Legacy fallback: 0 #scope lines emits ANNOT_ACT_ALWAYS (13) on click.
    HexAnnotController *c = [[HexAnnotController alloc] init];
    HexAnnotCapsuleView *cv = c->capView = sent(1, 12000);
    cv->title = @"Sent to Fix layout";
    [c capsuleHit:AC_HIT_ALWAYS_POST shift:NO];
    assert(!cv->alwaysOpen && hex_mac_annot_overlay_poll_action() == ANNOT_ACT_ALWAYS);

    // With #scope lines: chip toggles popover, enforces >= 320 pt width, pauses Undo & auto-dismiss.
    [cv->alwaysPop loadFromParsed:ps];
    cv->title = @"Sent to A";
    cv->undoWindowMs = 0;
    lay(cv, NO);
    assert([[[cv elem:AC_HIT_ALWAYS_POST] valueForKey:@"description"] length] > 0);
    assert([[cv elem:AC_HIT_ALWAYS_POST]->label isEqualToString:@"Always\u2026"]);
    uint64_t now = annot_now_ms();
    cv->undoWindowMs = 12000;
    cv->undoUntilMs = now + 9000;
    c->undoLimit = cv->undoUntilMs + AC_UNDO_STRETCH_MS;
    c->resShownAt = c->hoverLeftAt = now - 3500;
    [c capsuleHit:AC_HIT_ALWAYS_POST shift:NO];
    assert(cv->alwaysOpen && cv->sheetIsAlways && cv->undoHeld);
    assert([c nextDeadline:now + 50000] == 0);
    [c runDeadlines:now + 50000];
    assert(cv->undoHeld && cv->undoWindowMs == 12000 && !c->dismissing);
    // Moving pointer off while open keeps Undo paused.
    [c hold:NO];
    assert(cv->undoHeld);

    // Settle layout & verify >= 320 pt, hit testing, and offscreen 2x render under ASan/UBSan.
    cv->undoWindowMs = 0;
    cv->undoHeld = NO;
    lay(cv, NO);
    cv->alwaysPop->open = hg_at(1.0);
    cv->sheet->a = hg_at(1.0);
    [cv sync];
    assert([cv shellRect].size.width >= AC_ALWAYS_MIN_W);
    assert(cv->stage.h.x == AC_H + cv->alwaysPop->cachedH);
    assert([cv hitAt:mid(in_sheet(cv, cv->alwaysPop->scopeR[1]))] == AC_HIT_ALWAYS_SCOPE + 1);
    assert([cv hitAt:mid(in_sheet(cv, cv->alwaysPop->destR[1]))] == AC_HIT_ALWAYS_DEST + 1);
    assert([cv hitAt:mid(in_sheet(cv, cv->alwaysPop->leftBtnR))] == AC_HIT_ALWAYS_LEFT);
    assert([cv hitAt:mid(in_sheet(cv, cv->alwaysPop->saveBtnR))] == AC_HIT_ALWAYS_SAVE);
    free(shoot(cv).buf);

    // Keyboard: Down moves scope, Up wraps, Esc closes without emitting.
    BOOL cl = NO, cm = NO;
    assert([cv->alwaysPop handleKeyCode:125 outClose:&cl outCommit:&cm] && !cl && !cm && cv->alwaysPop->selScope == 1);
    assert([cv->alwaysPop handleKeyCode:126 outClose:&cl outCommit:&cm] && cv->alwaysPop->selScope == 0);
    assert([cv->alwaysPop handleKeyCode:126 outClose:&cl outCommit:&cm] && cv->alwaysPop->selScope == 2);
    assert([cv->alwaysPop handleKeyCode:36 outClose:&cl outCommit:&cm] && cm);
    assert([cv->alwaysPop handleKeyCode:53 outClose:&cl outCommit:&cm] && cl);
    assert(![cv->alwaysPop handleKeyCode:0 outClose:&cl outCommit:&cm]);

    // Select scope 1 + dest 1 and Save rule -> 20000 + 1*4 + 1 = 20005, closes with fresh 4 s grace.
    [c capsuleHit:AC_HIT_ALWAYS_SCOPE + 1 shift:NO];
    [c capsuleHit:AC_HIT_ALWAYS_DEST + 1 shift:NO];
    [c capsuleHit:AC_HIT_ALWAYS_SAVE shift:NO];
    assert(!cv->alwaysOpen);
    assert(hex_mac_annot_overlay_poll_action() == ANNOT_ACT_ALWAYS_SAVE_BASE + 5u);
    assert([c nextDeadline:c->resShownAt + 100] == c->resShownAt + 4000);

    // Reopen saved rule (alwaysState == 2): Done closes cleanly; changing shows Update rule; left emits Remove (15).
    ps->alwaysState = 2;
    ps->savedScope = 1;
    ps->savedDest = 1;
    cv->alwaysState = 2;
    [cv->alwaysPop loadFromParsed:ps];
    [c capsuleHit:AC_HIT_ALWAYS_POST shift:NO];
    assert(cv->alwaysOpen && cv->alwaysPop->selScope == 1 && cv->alwaysPop->selDest == 1);
    assert([[cv->alwaysPop leftLabel] isEqualToString:@"Remove rule"]);
    assert([[cv->alwaysPop saveLabel] isEqualToString:@"Done"]);
    [c capsuleHit:AC_HIT_ALWAYS_SAVE shift:NO];
    assert(!cv->alwaysOpen && hex_mac_annot_overlay_poll_action() == 0);

    [c capsuleHit:AC_HIT_ALWAYS_POST shift:NO];
    [c capsuleHit:AC_HIT_ALWAYS_SCOPE + 2 shift:NO];
    assert([[cv->alwaysPop saveLabel] isEqualToString:@"Update rule"]);
    [c capsuleHit:AC_HIT_ALWAYS_LEFT shift:NO];
    assert(!cv->alwaysOpen && hex_mac_annot_overlay_poll_action() == ANNOT_ACT_ALWAYS_REMOVE);
    [c->deadline invalidate];
    [c removeEscMonitors];
}

static void test_panel_levels_stay_above_popups_and_ordered(void) {
    NSRect r = NSMakeRect(0, 0, 100, 100);
    HexAnnotPanel *canvas = annot_make_panel(r, 8, @"HexAnnotCanvas");
    HexAnnotPanel *keys = annot_make_panel(r, 11, @"HexAnnotKeys");
    HexAnnotPanel *capsule = annot_make_panel(r, 12, @"HexAnnotCapsule");
    NSWindowLevel recHud = hg_capture_overlay_level(10);
    NSWindowLevel assistive = CGWindowLevelForKey(kCGAssistiveTechHighWindowLevelKey);
    assert(canvas.level > NSFloatingWindowLevel);
    assert(canvas.level > NSStatusWindowLevel);
    assert(canvas.level > NSPopUpMenuWindowLevel);
    assert(canvas.level > CGWindowLevelForKey(kCGHelpWindowLevelKey));
    assert(canvas.level > NSScreenSaverWindowLevel);
    assert(canvas.level < recHud && recHud < keys.level && keys.level < capsule.level);
    assert(capsule.level < assistive);
    [canvas close];
    [keys close];
    [capsule close];
}

int main(void) {
    @autoreleasepool {
        test_panel_levels_stay_above_popups_and_ordered();
        test_pen_cursor_tracks_mode_and_hover();
        test_pen_cursor_yields_to_covering_hud();
        test_pen_cursor_reconciles_on_mouse_up_after_drag_out();
        test_constants_match_rust_hex();
        test_smooth_ink_and_laser();
        test_laser_is_whole_and_nests();
        test_laser_goes_with_its_tail();
        test_discard_without_active_stroke();
        test_one_glow_tile_fits_every_screen();
        test_offscreen_render_smoke();
        test_list_parses_filters_and_takes_keys();
        test_one_deadline_at_a_time();
        test_a_pointer_holds_undo();
        test_always_popover_parses_hits_keys_and_pauses();
        test_springs_are_exact();
        test_plates_blur_like_a_gaussian();
        test_everything_nests();
        test_width_morphs_between_all_modes();
        test_one_state_dissolves_into_the_next();
        test_changes_within_a_mode_keep_the_rest_still();
        test_enter_exit_and_turning_back();
        test_reduced_motion_only_fades();
        test_only_the_springs_move_anything();
        test_shift_sinks_the_draw_button();
        test_hits_follow_what_is_drawn();
        test_the_island_opens_into_the_list();
        test_meter();
        test_content_lives_in_the_glass();
        test_the_end_cap_in_pixels();
        test_the_shell_is_glass_not_paint();
        test_capsule_pixels();
        test_the_spinner_turns_by_itself();
        test_leaving_twice_and_turning_back();
        test_the_list_folds_at_any_speed();
        test_nothing_snaps_as_it_lands();
        test_blur_never_steps();
        test_the_shell_is_whole_at_any_size();
        test_what_leaves_keeps_its_looks();
        test_words_ride_the_wall_they_hang_from();
        test_quick_changes_never_leave_it_bare();
        test_frames_run_until_all_is_still();
        test_the_panel_holds_still();
        test_a_state_without_a_picture_keeps_the_last();
        test_icons_are_ready_before_the_list_opens();
        test_the_light_runs_and_lands();
        test_it_leaves_as_a_pill_first();
        test_the_light_says_what_it_is_doing(); // from here on islands have a light
        test_the_light_fits_any_glass_and_is_drawn_once();
        printf("ok: annot_overlay_tests (49 suites)\n");
    }
    return 0;
}
