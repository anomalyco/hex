// Offscreen tests for the macOS recording-area frame overlay (rec_area_frame.h).
// Included by screen_rec_tests.m. Never opens/orders a visible window or touches displays.

static BOOL raf_test_rect_near(CGRect a, CGRect b, CGFloat eps) {
    return fabs(a.origin.x - b.origin.x) <= eps && fabs(a.origin.y - b.origin.y) <= eps &&
           fabs(a.size.width - b.size.width) <= eps && fabs(a.size.height - b.size.height) <= eps;
}

static BOOL raf_test_rects_overlap(CGRect a, CGRect b) {
    CGRect inter = CGRectIntersection(a, b);
    return !CGRectIsNull(inter) && !CGRectIsEmpty(inter) &&
           inter.size.width > 1e-9 && inter.size.height > 1e-9;
}

static void test_raf_local_hole_geometry(void) {
    CGRect dPrimary = CGRectMake(0.0, 0.0, 1440.0, 900.0);
    CGRect h = raf_local_hole(CGRectMake(100.0, 50.0, 520.0, 340.0), dPrimary);
    assert(raf_test_rect_near(h, CGRectMake(100.0, 50.0, 520.0, 340.0), 1e-9));

    // Secondary display to the right (positive CG origin).
    CGRect dRight = CGRectMake(1440.0, 0.0, 1920.0, 1080.0);
    h = raf_local_hole(CGRectMake(1540.0, 100.0, 500.0, 300.0), dRight);
    assert(raf_test_rect_near(h, CGRectMake(100.0, 100.0, 500.0, 300.0), 1e-9));

    // Display above the primary has a negative CG y origin.
    CGRect dAbove = CGRectMake(0.0, -1080.0, 1920.0, 1080.0);
    h = raf_local_hole(CGRectMake(200.0, -980.0, 400.0, 250.0), dAbove);
    assert(raf_test_rect_near(h, CGRectMake(200.0, 100.0, 400.0, 250.0), 1e-9));

    // Display to the left and below has both negative CG origins.
    CGRect dLeft = CGRectMake(-1280.0, -200.0, 1280.0, 800.0);
    h = raf_local_hole(CGRectMake(-1200.0, -100.0, 300.0, 200.0), dLeft);
    assert(raf_test_rect_near(h, CGRectMake(80.0, 100.0, 300.0, 200.0), 1e-9));

    // Partial overlap clamps to the display-local rect.
    h = raf_local_hole(CGRectMake(-50.0, -20.0, 200.0, 100.0), dPrimary);
    assert(raf_test_rect_near(h, CGRectMake(0.0, 0.0, 150.0, 80.0), 1e-9));
    h = raf_local_hole(CGRectMake(1300.0, 800.0, 300.0, 300.0), dPrimary);
    assert(raf_test_rect_near(h, CGRectMake(1300.0, 800.0, 140.0, 100.0), 1e-9));

    // Disjoint, zero-size, negative-size, and non-finite inputs are empty.
    assert(CGRectIsEmpty(raf_local_hole(CGRectMake(1500.0, 0.0, 100.0, 100.0), dPrimary)));
    assert(CGRectIsEmpty(raf_local_hole(CGRectMake(-200.0, -200.0, 100.0, 100.0), dPrimary)));
    assert(CGRectIsEmpty(raf_local_hole(CGRectMake(100.0, 100.0, 0.0, 50.0), dPrimary)));
    assert(CGRectIsEmpty(raf_local_hole(CGRectMake(100.0, 100.0, -10.0, 50.0), dPrimary)));
    assert(CGRectIsEmpty(raf_local_hole(CGRectMake(NAN, 100.0, 100.0, 50.0), dPrimary)));
    assert(CGRectIsEmpty(raf_local_hole(CGRectMake(100.0, 100.0, 100.0, 50.0), CGRectZero)));
}

static void test_raf_shade_rects(void) {
    CGRect bounds = CGRectMake(0.0, 0.0, 1000.0, 800.0);
    CGRect hole = CGRectMake(200.0, 150.0, 400.0, 300.0);
    CGRect out[4];
    raf_shade_rects(bounds, hole, out);
    assert(CGRectEqualToRect(out[0], CGRectMake(0.0, 0.0, 1000.0, 150.0)));
    assert(CGRectEqualToRect(out[1], CGRectMake(0.0, 450.0, 1000.0, 350.0)));
    assert(CGRectEqualToRect(out[2], CGRectMake(0.0, 150.0, 200.0, 300.0)));
    assert(CGRectEqualToRect(out[3], CGRectMake(600.0, 150.0, 400.0, 300.0)));
    double total = 0.0;
    for (int i = 0; i < 4; i++) {
        assert(!CGRectIsEmpty(out[i]));
        assert(!raf_test_rects_overlap(out[i], hole));
        assert(out[i].origin.x >= bounds.origin.x && out[i].origin.y >= bounds.origin.y);
        assert(CGRectGetMaxX(out[i]) <= CGRectGetMaxX(bounds) && CGRectGetMaxY(out[i]) <= CGRectGetMaxY(bounds));
        total += (double)out[i].size.width * (double)out[i].size.height;
        for (int j = i + 1; j < 4; j++) assert(!raf_test_rects_overlap(out[i], out[j]));
    }
    double want = (double)bounds.size.width * (double)bounds.size.height -
                  (double)hole.size.width * (double)hole.size.height;
    assert(fabs(total - want) < 1e-6);

    // Edge-flush hole: left side is empty, the other three cover the rest.
    CGRect edge = CGRectMake(0.0, 50.0, 300.0, 200.0);
    raf_shade_rects(bounds, edge, out);
    assert(CGRectIsEmpty(out[2]));
    assert(!CGRectIsEmpty(out[0]) && !CGRectIsEmpty(out[1]) && !CGRectIsEmpty(out[3]));
    total = 0.0;
    for (int i = 0; i < 4; i++) total += (double)out[i].size.width * (double)out[i].size.height;
    want = (double)bounds.size.width * (double)bounds.size.height -
           (double)edge.size.width * (double)edge.size.height;
    assert(fabs(total - want) < 1e-6);

    // Full-screen hole: nothing to shade.
    raf_shade_rects(bounds, bounds, out);
    for (int i = 0; i < 4; i++) assert(CGRectIsEmpty(out[i]));
    raf_shade_rects(bounds, CGRectZero, out);
    for (int i = 0; i < 4; i++) assert(CGRectIsEmpty(out[i]));
    raf_shade_rects(bounds, CGRectMake(2000.0, 2000.0, 10.0, 10.0), out);
    for (int i = 0; i < 4; i++) assert(CGRectIsEmpty(out[i]));
}

static void raf_test_render(uint8_t *px, int pw, int ph, CGFloat scale, CGRect bounds, CGRect hole) {
    memset(px, 0, (size_t)pw * (size_t)ph * 4u);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    assert(cs != NULL);
    CGContextRef c = CGBitmapContextCreate(px, (size_t)pw, (size_t)ph, 8, (size_t)pw * 4u, cs,
        (CGBitmapInfo)(kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big));
    CGColorSpaceRelease(cs);
    assert(c != NULL);
    // y-down user coordinates with (0,0) at the top-left of the bitmap.
    CGContextTranslateCTM(c, 0.0, (CGFloat)ph);
    CGContextScaleCTM(c, scale, -scale);
    raf_draw_frame(c, bounds, hole);
    CGContextRelease(c);
}

static void raf_test_px_at(const uint8_t *px, int pw, CGFloat scale, CGFloat x, CGFloat y, uint8_t out[4]) {
    int ix = (int)floor(x * scale), iy = (int)floor(y * scale);
    assert(ix >= 0 && iy >= 0);
    memcpy(out, px + ((size_t)iy * (size_t)pw + (size_t)ix) * 4u, 4u);
}

static void raf_test_check_draw(CGFloat scale) {
    CGRect bounds = CGRectMake(0.0, 0.0, 200.0, 150.0);
    CGRect hole = CGRectMake(40.0, 30.0, 80.0, 60.0);
    int pw = (int)(200.0 * scale), ph = (int)(150.0 * scale);
    uint8_t *px = (uint8_t *)malloc((size_t)pw * (size_t)ph * 4u);
    assert(px != NULL);
    raf_test_render(px, pw, ph, scale, bounds, hole);

    // Every pixel strictly inside the hole stays completely untouched.
    for (int y = (int)(30.0 * scale); y < (int)(90.0 * scale); y++) {
        for (int x = (int)(40.0 * scale); x < (int)(120.0 * scale); x++) {
            const uint8_t *p = px + ((size_t)y * (size_t)pw + (size_t)x) * 4u;
            assert(p[0] == 0 && p[1] == 0 && p[2] == 0 && p[3] == 0);
        }
    }

    // Outside shade is black 0.22.
    uint8_t c[4];
    raf_test_px_at(px, pw, scale, 10.5, 10.5, c);
    assert(c[0] == 0 && c[1] == 0 && c[2] == 0);
    assert(c[3] >= 53 && c[3] <= 59);
    raf_test_px_at(px, pw, scale, 190.5, 140.5, c);
    assert(c[0] == 0 && c[1] == 0 && c[2] == 0 && c[3] >= 53 && c[3] <= 59);

    // Inner 1 pt ring is white 0.72 composited over the 0.22 shade (premultiplied ~184, alpha ~199).
    const CGFloat ringPts[4][2] = { {39.25, 75.25}, {120.25, 75.25}, {80.25, 29.25}, {80.25, 90.25} };
    for (int i = 0; i < 4; i++) {
        raf_test_px_at(px, pw, scale, ringPts[i][0], ringPts[i][1], c);
        assert(c[0] == c[1] && c[1] == c[2]);
        assert(c[0] >= 176 && c[0] <= 192);
        assert(c[3] >= 192 && c[3] <= 207);
    }

    // Outer 1 pt twin is black 0.45 composited over the 0.22 shade (alpha ~146, RGB 0).
    const CGFloat twinPts[4][2] = { {38.25, 75.25}, {121.25, 75.25}, {80.25, 28.25}, {80.25, 91.25} };
    for (int i = 0; i < 4; i++) {
        raf_test_px_at(px, pw, scale, twinPts[i][0], twinPts[i][1], c);
        assert(c[0] == 0 && c[1] == 0 && c[2] == 0);
        assert(c[3] >= 139 && c[3] <= 153);
    }

    // Edge-flush hole clips strokes cleanly at bounds and never touches inside pixels.
    uint8_t *edgePx = (uint8_t *)malloc((size_t)pw * (size_t)ph * 4u);
    assert(edgePx != NULL);
    raf_test_render(edgePx, pw, ph, scale, bounds, CGRectMake(0.0, 0.0, 80.0, 60.0));
    for (int y = 0; y < (int)(60.0 * scale); y++) {
        for (int x = 0; x < (int)(80.0 * scale); x++) {
            const uint8_t *p = edgePx + ((size_t)y * (size_t)pw + (size_t)x) * 4u;
            assert(p[0] == 0 && p[1] == 0 && p[2] == 0 && p[3] == 0);
        }
    }
    raf_test_px_at(edgePx, pw, scale, 140.5, 110.5, c);
    assert(c[0] == 0 && c[1] == 0 && c[2] == 0 && c[3] >= 53 && c[3] <= 59);
    free(edgePx);

    // Empty hole renders nothing.
    raf_test_render(px, pw, ph, scale, bounds, CGRectZero);
    for (int i = 0; i < pw * ph; i++) assert(px[(size_t)i * 4u + 3u] == 0);
    free(px);
}

static void test_raf_draw_frame(void) {
    raf_test_check_draw(1.0);
    raf_test_check_draw(2.0);
}

static void test_raf_panel_exclusion_and_lifecycle(void) {
    pid_t selfPid = getpid(), otherPid = selfPid + 1;
    assert(!hex_screen_rec_should_exclude_window(otherPid, selfPid, NO, @"HexRecAreaFrame", NO));
    assert(!hex_screen_rec_should_exclude_window(otherPid, selfPid, YES, @"HexRecAreaFrame", YES));
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, @"HexRecAreaFrame", NO));
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, @"HexRecAreaFrame", YES));
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, YES, @"HexRecAreaFrame", YES));

    [NSApplication sharedApplication];
    assert(hex_mac_overlays_set_show_in_recordings(1) == 1);
    HexRecAreaFramePanel *p = raf_ensure_panel();
    assert(p != nil);
    assert([p.title isEqualToString:@"HexRecAreaFrame"]);
    assert(p.opaque == NO);
    assert(p.hasShadow == NO);
    assert(p.ignoresMouseEvents == YES);
    assert(p.hidesOnDeactivate == NO);
    assert(p.movable == NO);
    assert(p.releasedWhenClosed == NO);
    assert(p.animationBehavior == NSWindowAnimationBehaviorNone);
    assert(p.sharingType == NSWindowSharingNone);
    assert(!p.canBecomeKeyWindow);
    assert(!p.canBecomeMainWindow);
    assert((p.styleMask & NSWindowStyleMaskTitled) == 0);
    assert((p.styleMask & NSWindowStyleMaskClosable) == 0);
    assert((p.styleMask & NSWindowStyleMaskNonactivatingPanel) != 0);
    // Above normal windows, Dock, and menu bar; below HexAnnotCanvas (8), HUD pill (10), keys/capsule.
    assert(p.level > NSStatusWindowLevel);
    assert(p.level > NSMainMenuWindowLevel);
    assert(p.level < hg_capture_overlay_level(8));
    assert(p.level < hg_capture_overlay_level(10));
    assert(p.level < hg_capture_overlay_level(11));
    NSWindowCollectionBehavior cb = p.collectionBehavior;
    assert((cb & NSWindowCollectionBehaviorCanJoinAllSpaces) != 0);
    assert((cb & NSWindowCollectionBehaviorStationary) != 0);
    assert((cb & NSWindowCollectionBehaviorFullScreenAuxiliary) != 0);
    assert((cb & NSWindowCollectionBehaviorIgnoresCycle) != 0);
    HexRecAreaFrameView *v = (HexRecAreaFrameView *)p.contentView;
    assert([v isKindOfClass:[HexRecAreaFrameView class]] && v.isFlipped);
    assert(!p.isVisible);
    assert(hex_mac_overlays_set_show_in_recordings(0) == 1);
    assert(hex_mac_overlays_set_show_in_recordings(1) == 1);
    assert(p.sharingType == NSWindowSharingNone);
    assert(hex_mac_overlays_set_show_in_recordings(0) == 1);
    assert(p.sharingType == NSWindowSharingNone);

    // Async show followed immediately by hide must leave the panel hidden and never order it front.
    uint64_t gen0 = atomic_load(&g_raf_gen);
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        raf_show(1u, CGRectMake(10.0, 10.0, 100.0, 80.0));
        raf_hide();
        dispatch_async(dispatch_get_main_queue(), ^{ dispatch_semaphore_signal(done); });
    });
    uint64_t deadline = hex_now_ms() + 2000ULL;
    while (dispatch_semaphore_wait(done, DISPATCH_TIME_NOW) != 0) {
        assert(hex_now_ms() < deadline);
        [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                 beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
    }
    assert(atomic_load(&g_raf_gen) == gen0 + 2u);
    assert(!p.isVisible);
    assert(p.sharingType == NSWindowSharingNone);

    // raf_hide is idempotent and keeps private sharing.
    raf_hide();
    raf_hide();
    assert(!p.isVisible);
    assert(p.sharingType == NSWindowSharingNone);
}
