// Headless ASan+UBSan tests and env-gated 2x PNG snapshot exporter for Shot Editor v4.
// No window opens, no focus is stolen, no display wakes, and no sound plays.
#ifdef NDEBUG
#undef NDEBUG
#endif
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

void hex_mac_wake_ui(void) {}
#import "shot_editor_mac.m"

static BOOL se_near(CGFloat a, CGFloat b, CGFloat eps) { return fabs(a - b) <= eps; }

static SeState make_state(void) {
    SeState st;
    memset(&st, 0, sizeof(st));
    st.dark = YES;
    st.hasWindow = YES;
    st.hasFile = YES;
    st.tool = SE_TOOL_SELECT;
    for (int t = 0; t < SE_TOOL_COUNT; t++) st.toolStyles[t] = se_style_default();
    st.toolStyles[SE_TOOL_HIGHLIGHT] = se_style_highlight();
    st.toolStyles[SE_TOOL_TEXT] = se_style_text();
    st.typingStyle = se_style_text();
    st.dim = 50;
    st.zoomMode = SE_ZOOM_FIT;
    st.zoom = 1.0;
    st.shotScale = 2.0;
    st.selectedIdx = -1;
    st.commentMarkIdx = -1;
    st.editingTextIdx = -1;
    st.renderGen = 1;
    return st;
}

static void make_tmp_dir(char *buf, size_t cap) {
    const char *base = getenv("TMPDIR");
    if (!base || !base[0]) base = "/tmp";
    size_t bl = strlen(base);
    while (bl > 1 && base[bl - 1] == '/') bl--;
    int n = snprintf(buf, cap, "%.*s/hx-shot-XXXXXX", (int)bl, base);
    assert(n > 0 && (size_t)n < cap);
    assert(mkdtemp(buf) != NULL);
}

static void rm_rf_dir(const char *dir) {
    @autoreleasepool {
        NSString *p = [NSString stringWithUTF8String:dir];
        if (p) [[NSFileManager defaultManager] removeItemAtPath:p error:nil];
    }
}

static CGContextRef make_rgba_ctx(size_t w, size_t h, uint8_t *buf) {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    assert(cs != NULL);
    CGContextRef ctx = CGBitmapContextCreate(buf, w, h, 8, w * 4, cs,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    assert(ctx != NULL);
    return ctx;
}

static CGImageRef make_solid_image(size_t w, size_t h, uint8_t r, uint8_t g, uint8_t b) CF_RETURNS_RETAINED {
    CGContextRef ctx = make_rgba_ctx(w, h, NULL);
    CGContextSetRGBFillColor(ctx, r / 255.0, g / 255.0, b / 255.0, 1.0);
    CGContextFillRect(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h));
    CGImageRef img = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    assert(img != NULL);
    return img;
}

static void write_cgimage_png_dpi(CGImageRef img, NSString *path, double dpi) {
    assert(img != NULL && path.length > 0);
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef dst = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)data, (__bridge CFStringRef)UTTypePNG.identifier, 1, NULL);
    assert(dst != NULL);
    NSDictionary *props = @{
        (__bridge NSString *)kCGImagePropertyDPIWidth: @(dpi),
        (__bridge NSString *)kCGImagePropertyDPIHeight: @(dpi),
    };
    CGImageDestinationAddImage(dst, img, (__bridge CFDictionaryRef)props);
    assert(CGImageDestinationFinalize(dst));
    CFRelease(dst);
    assert([data writeToFile:path atomically:YES]);
}

// 1. HG_PANES_MAX & place:/redraw: bounds.
static void test_panes_bounds(void) {
    assert(SE_GLASS_COUNT <= HG_PANES_MAX);
    HexSePanes *panes = [[HexSePanes alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)
                                                     dark:YES
                                                    count:SE_GLASS_COUNT
                                                    specs:SE_GLASS
                                                   behind:NO
                                                    paint:^(CGContextRef ctx, int which) { (void)ctx; (void)which; }];
    assert(panes != nil && panes->count == SE_GLASS_COUNT);
    [panes place:-1 at:CGRectMake(0, 0, 40, 38) radius:19.0 kind:0];
    [panes place:99 at:CGRectMake(0, 0, 40, 38) radius:19.0 kind:0];
    [panes place:SE_GLASS_COUNT at:CGRectMake(0, 0, 40, 38) radius:19.0 kind:0];
    [panes redraw:-1 in:CGRectMake(0, 0, 10, 10)];
    [panes redraw:99 in:CGRectMake(0, 0, 10, 10)];
    for (int i = 0; i < panes->count; i++) assert(panes->glass[i].view.hidden);
}

// 2. v4 layout & zero-overlap sweep across widths, sidebar, narrate, and tools.
static void test_layout_sweep(void) {
    const CGFloat widths[] = { 560.0, 720.0, 960.0, 1088.0, 1440.0 };
    const SeTool tools[] = { SE_TOOL_ARROW, SE_TOOL_TEXT, SE_TOOL_SELECT, SE_TOOL_CROP };
    SeMark *sample = [SeMark markWithTool:SE_TOOL_ARROW from:CGPointMake(40, 40) to:CGPointMake(200, 160) style:se_style_default()];
    NSArray<SeMark *> *marks = @[sample];

    for (size_t wi = 0; wi < sizeof widths / sizeof *widths; wi++) {
        CGFloat w = widths[wi];
        for (int sb = 0; sb < 2; sb++) {
            for (int nar = 0; nar < 2; nar++) {
                for (size_t ti = 0; ti < sizeof tools / sizeof *tools; ti++) {
                    SeState st = make_state();
                    st.sidebarOpen = sb != 0;
                    st.narrateAvailable = nar != 0;
                    st.tool = tools[ti];
                    SeLayout L = se_compute_layout(&st, marks, CGSizeMake(w, 720.0), CGSizeMake(1200.0, 800.0));
                    CGRect panelTol = CGRectInset(L.panel, -0.5, -0.5);
                    CGPoint po = L.panel.origin;

                    if (st.sidebarOpen) assert(L.sidebarOverlay == (w <= SE_SIDEBAR_OVERLAY_W));

                    CGRect rects[SE_PLATE_COUNT + 1];
                    int n = 0;
                    for (int p = 0; p < SE_PLATE_COUNT; p++) {
                        if (p == SE_PLATE_SIDEBAR && L.sidebarOverlay) continue;
                        if (CGRectIsEmpty(L.plate[p])) continue;
                        CGRect r = CGRectOffset(L.plate[p], po.x, po.y);
                        assert(CGRectContainsRect(panelTol, r));
                        rects[n++] = r;
                    }
                    assert(!CGRectIsEmpty(L.copy));
                    CGRect cp = CGRectOffset(L.copy, po.x, po.y);
                    assert(CGRectContainsRect(panelTol, cp));
                    rects[n++] = cp;

                    for (int i = 0; i < n; i++) {
                        CGRect a = CGRectInset(rects[i], 0.05, 0.05);
                        for (int j = i + 1; j < n; j++) {
                            CGRect b = CGRectInset(rects[j], 0.05, 0.05);
                            assert(!CGRectIntersectsRect(a, b));
                        }
                    }

                    CGRect hist = CGRectOffset(L.plate[SE_PLATE_HISTORY], po.x, po.y);
                    assert(!CGRectIsEmpty(hist));
                    assert(se_near(CGRectGetMidX(hist), CGRectGetMidX(L.panel), 1.0));

                    CGRect sc = CGRectOffset(L.plate[SE_PLATE_SHORTCUTS], po.x, po.y);
                    assert(!CGRectIsEmpty(sc) && CGRectGetMinX(sc) >= CGRectGetMaxX(cp) - 0.5);

                    CGRect tr = CGRectOffset(L.plate[SE_PLATE_TRASH], po.x, po.y);
                    CGRect clr = CGRectOffset(L.plate[SE_PLATE_CLEAR], po.x, po.y);
                    CGRect zm = CGRectOffset(L.plate[SE_PLATE_ZOOM], po.x, po.y);
                    assert(!CGRectIsEmpty(tr) && !CGRectIsEmpty(clr) && !CGRectIsEmpty(zm));
                    assert(CGRectGetMinX(clr) >= CGRectGetMaxX(tr) - 0.5);
                    assert(CGRectGetMaxX(clr) <= CGRectGetMinX(zm) + 0.5);

                    CGRect pin = CGRectOffset(L.plate[SE_PLATE_PIN], po.x, po.y);
                    CGRect nr = CGRectOffset(L.plate[SE_PLATE_NARRATE], po.x, po.y);
                    CGRect snd = CGRectOffset(L.plate[SE_PLATE_SEND], po.x, po.y);
                    assert(!CGRectIsEmpty(pin) && !CGRectIsEmpty(snd));
                    if (st.narrateAvailable) {
                        assert(!CGRectIsEmpty(nr));
                        assert(CGRectGetMinX(nr) >= CGRectGetMaxX(pin) - 0.5);
                        assert(CGRectGetMaxX(nr) <= CGRectGetMinX(snd) + 0.5);
                    } else {
                        assert(CGRectIsEmpty(nr));
                    }
                }
            }
        }
    }
}

// 3. Default zoom, 2x tiny-shot cap, and pan clamping.
static void test_zoom_and_pan(void) {
    SeState st = make_state();
    // 760x520 pt (1520x1040 px @ 2x) on 1088x640.
    SeLayout mid = se_compute_layout(&st, @[], CGSizeMake(1088.0, 640.0), CGSizeMake(1520.0, 1040.0));
    assert(!mid.capped2x);
    if (mid.stage.size.width >= 760.0 && mid.stage.size.height >= 520.0) {
        assert(mid.zoomPct == 100 && mid.fitPct == 100);
    } else {
        assert(mid.zoomPct > 0 && mid.zoomPct <= 100);
    }
    // 2000x1400 pt (4000x2800 px @ 2x) on 1088x640.
    SeLayout big = se_compute_layout(&st, @[], CGSizeMake(1088.0, 640.0), CGSizeMake(4000.0, 2800.0));
    assert(big.zoomPct > 0 && big.zoomPct < 100 && big.fitPct < 100 && !big.capped2x);

    // 220x140 pt (440x280 px @ 2x) caps at 200%.
    SeLayout tiny = se_compute_layout(&st, @[], CGSizeMake(1088.0, 640.0), CGSizeMake(440.0, 280.0));
    assert(tiny.fitPct == 200 && tiny.zoomPct == 200 && tiny.capped2x == YES);

    // Pan clamping: smaller than stage -> (0, 0); zoomed to 400% -> +/-(iw - stage.w)/2.
    CGSize stage = CGSizeMake(800.0, 500.0);
    CGPoint p0 = se_clamp_pan(CGPointMake(120.0, -90.0), stage, CGSizeMake(400.0, 300.0));
    assert(se_near(p0.x, 0.0, 0.01) && se_near(p0.y, 0.0, 0.01));

    CGSize zoomed = CGSizeMake(760.0 * 4.0, 520.0 * 4.0);
    CGFloat maxX = (zoomed.width - stage.width) * 0.5;
    CGFloat maxY = (zoomed.height - stage.height) * 0.5;
    CGPoint pPos = se_clamp_pan(CGPointMake(99999.0, 99999.0), stage, zoomed);
    CGPoint pNeg = se_clamp_pan(CGPointMake(-99999.0, -99999.0), stage, zoomed);
    assert(se_near(pPos.x, maxX, 0.5) && se_near(pPos.y, maxY, 0.5));
    assert(se_near(pNeg.x, -maxX, 0.5) && se_near(pNeg.y, -maxY, 0.5));
}

// 3b. Dynamic initial Shot Editor window sizing (Hex #4267).
static void test_initial_window_frame(void) {
    const CGRect vfStd = CGRectMake(0.0, 0.0, 1440.0, 900.0);
    const CGRect vfSmall = CGRectMake(0.0, 0.0, 800.0, 600.0);
    const CGRect vfNeg = CGRectMake(-1920.0, -120.0, 1440.0, 900.0);
    const CGRect vfOff = CGRectMake(1440.0, 40.0, 1440.0, 900.0);
    const CGFloat singleRowW = se_single_row_min_w();
    assert(singleRowW >= SE_MIN_W && singleRowW <= SE_MARKUP_W);

    const struct { CGSize px; CGFloat scale; } shots[] = {
        { { 440.0, 280.0 }, 2.0 },   // tiny: 220x140 pt (targets 2x = 440x280)
        { { 1520.0, 1040.0 }, 2.0 }, // standard: 760x520 pt
        { { 1920.0, 600.0 }, 1.0 },  // wide: 1920x600 pt
        { { 400.0, 1400.0 }, 1.0 },  // tall: 400x1400 pt
        { { 3840.0, 2160.0 }, 2.0 }, // huge: 1920x1080 pt (4K @ 2x)
        { { 3840.0, 2160.0 }, 1.0 }, // huge: 3840x2160 pt (4K @ 1x)
    };
    const CGRect vfs[] = { vfStd, vfSmall, vfNeg, vfOff };
    for (size_t vi = 0; vi < sizeof vfs / sizeof *vfs; vi++) {
        CGRect vf = vfs[vi];
        CGFloat mx = vf.size.width < 1024.0 ? 24.0 : SE_MARGIN;
        CGFloat my = vf.size.height < 700.0 ? 24.0 : SE_MARGIN;
        for (size_t si = 0; si < sizeof shots / sizeof *shots; si++) {
            CGRect f = se_initial_window_frame(shots[si].px, shots[si].scale, vf);
            assert(CGRectContainsRect(vf, f));
            assert(f.size.width >= fmin(SE_MIN_W, vf.size.width - 2.0 * mx));
            assert(f.size.width <= vf.size.width - 2.0 * mx + 0.5);
            assert(f.size.height >= fmin(SE_MIN_H, vf.size.height - 2.0 * my));
            assert(f.size.height <= vf.size.height - 2.0 * my + 0.5);
            assert(se_near(CGRectGetMidX(f), CGRectGetMidX(vf), 1.0));
            assert(se_near(CGRectGetMidY(f), CGRectGetMidY(vf), 1.0));
        }
    }

    // Tiny (220x140 pt @ 2x) fits at 200% in a compact single-row window (no 640 pt dead space).
    CGRect tiny = se_initial_window_frame(CGSizeMake(440.0, 280.0), 2.0, vfStd);
    assert(se_near(tiny.size.width, singleRowW, 0.5));
    assert(se_near(tiny.size.height, 280.0 + 2.0 * (SE_PAD + SE_TOOLS_H + SE_GAP), 0.5));
    SeState st = make_state();
    st.tool = SE_TOOL_ARROW;
    SeLayout tinyL = se_compute_layout(&st, @[], tiny.size, CGSizeMake(440.0, 280.0));
    assert(!tinyL.optionsWrapped && tinyL.fitPct == 200);

    // Standard (760x520 pt) opens at 100% with single-row toolbar and tight height.
    CGRect stdF = se_initial_window_frame(CGSizeMake(1520.0, 1040.0), 2.0, vfStd);
    assert(se_near(stdF.size.height, 520.0 + 2.0 * (SE_PAD + SE_TOOLS_H + SE_GAP), 0.5));
    SeLayout stdL = se_compute_layout(&st, @[], stdF.size, CGSizeMake(1520.0, 1040.0));
    assert(!stdL.optionsWrapped && stdL.fitPct == 100);

    // Wide (1920x600) uses full available width and stays shorter than 640 pt.
    CGRect wide = se_initial_window_frame(CGSizeMake(1920.0, 600.0), 1.0, vfStd);
    assert(se_near(wide.size.width, 1440.0 - 2.0 * SE_MARGIN, 0.5));
    assert(wide.size.height < 560.0 && wide.size.height >= SE_MIN_H);

    // Tall (400x1400) uses full available height while keeping single-row toolbar width.
    CGRect tall = se_initial_window_frame(CGSizeMake(400.0, 1400.0), 1.0, vfStd);
    assert(se_near(tall.size.height, 900.0 - 2.0 * SE_MARGIN, 0.5));
    assert(se_near(tall.size.width, singleRowW, 0.5));

    // Huge (3840x2160) fills available height and preserves 16:9 stage width.
    CGRect huge = se_initial_window_frame(CGSizeMake(3840.0, 2160.0), 2.0, vfStd);
    assert(se_near(huge.size.height, 900.0 - 2.0 * SE_MARGIN, 0.5));
    assert(huge.size.width > 1200.0 && huge.size.width <= 1440.0 - 2.0 * SE_MARGIN);

    // Small 800x600 display wraps options cleanly and reserves the extra subrow height.
    CGRect tinySm = se_initial_window_frame(CGSizeMake(440.0, 280.0), 2.0, vfSmall);
    SeLayout tinySmL = se_compute_layout(&st, @[], tinySm.size, CGSizeMake(440.0, 280.0));
    assert(tinySmL.optionsWrapped && tinySmL.fitPct == 200);
    assert(se_near(tinySm.size.height, 280.0 + 2.0 * (SE_PAD + SE_TOOLS_H + SE_GAP) + SE_SUBROW_GAP + SE_TOOLS_H, 0.5));

    // Secondary display origin shifts frame identically without altering size.
    CGRect neg = se_initial_window_frame(CGSizeMake(1520.0, 1040.0), 2.0, vfNeg);
    assert(CGSizeEqualToSize(neg.size, stdF.size));
    assert(se_near(neg.origin.x, stdF.origin.x - 1920.0, 0.5));
    assert(se_near(neg.origin.y, stdF.origin.y - 120.0, 0.5));

    // Degenerate / non-finite inputs never produce NaN or exceed tiny visibleFrames.
    CGRect bad = se_initial_window_frame(CGSizeMake(NAN, -5.0), 0.0, CGRectZero);
    assert(CGRectEqualToRect(bad, CGRectMake(0.0, 0.0, 960.0, 640.0)));
    CGRect micro = se_initial_window_frame(CGSizeMake(1000.0, 800.0), 1.0, CGRectMake(10.0, 20.0, 400.0, 300.0));
    assert(CGRectContainsRect(CGRectMake(10.0, 20.0, 400.0, 300.0), micro));
}

// 4. DPI pHYs clamp (1..=8) and export metadata.
static void test_dpi_clamp_and_export(const char *dir) {
    assert(se_near(se_clamp_dpi_scale(0.0), 2.0, 0.001));
    assert(se_near(se_clamp_dpi_scale(NAN), 2.0, 0.001));
    assert(se_near(se_clamp_dpi_scale(0.5), 1.0, 0.001));
    assert(se_near(se_clamp_dpi_scale(16.0), 8.0, 0.001));

    CGImageRef src = make_solid_image(64, 48, 40, 120, 220);
    const struct { double dpi; CGFloat want; } cases[] = {
        { 72.0, 1.0 }, { 144.0, 2.0 }, { 36.0, 1.0 }, { 1200.0, 8.0 },
    };
    for (size_t i = 0; i < sizeof cases / sizeof *cases; i++) {
        char path[512];
        snprintf(path, sizeof path, "%s/dpi_%zu.png", dir, i);
        write_cgimage_png_dpi(src, [NSString stringWithUTF8String:path], cases[i].dpi);
        CGFloat scale = 0.0;
        CGImageRef loaded = se_load_cgimage_ex(path, &scale);
        assert(loaded != NULL);
        assert(se_near(scale, cases[i].want, 0.05));
        CGImageRelease(loaded);
    }

    NSData *out = se_export_flattened(src, 2.0, @[], 50, NO, CGRectZero, NO, NULL);
    assert(out != nil && out.length > 0);
    CGImageSourceRef isrc = CGImageSourceCreateWithData((__bridge CFDataRef)out, NULL);
    assert(isrc != NULL && CGImageSourceGetCount(isrc) == 1);
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(isrc, 0, NULL);
    assert(props != NULL);
    NSNumber *dpiW = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyDPIWidth);
    assert(dpiW != nil && fabs(dpiW.doubleValue - 144.0) < 1.0);
    CFRelease(props);
    CFRelease(isrc);
    CGImageRelease(src);
}

// 5. Merged Spotlight cutouts: overlap & single cutouts stay pure white; outside dimmed once.
static void test_merged_spotlight(void) {
    const size_t w = 200, h = 120;
    uint8_t *px = (uint8_t *)calloc(w * h * 4, 1);
    assert(px != NULL);
    CGImageRef base = make_solid_image(w, h, 255, 255, 255);
    CGContextRef ctx = make_rgba_ctx(w, h, px);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), base);
    CGContextTranslateCTM(ctx, 0, (CGFloat)h);
    CGContextScaleCTM(ctx, 1.0, -1.0);

    SeStyle st = se_style_default();
    st.shape = SE_SHAPE_RECT;
    SeMark *m1 = [SeMark markWithTool:SE_TOOL_SPOTLIGHT from:CGPointMake(20, 20) to:CGPointMake(110, 100) style:st];
    SeMark *m2 = [SeMark markWithTool:SE_TOOL_SPOTLIGHT from:CGPointMake(70, 20) to:CGPointMake(160, 100) style:st];
    SeRedactCache *cache = [[SeRedactCache alloc] init];
    se_draw_marks_live(ctx, base, CGSizeMake((CGFloat)w, (CGFloat)h), @[m1, m2], nil, -1, 60, 1.0, 1, cache);

    // Row 60 in top-down buffer coordinates.
    const uint8_t *only1 = px + (60 * w + 40) * 4;
    const uint8_t *both = px + (60 * w + 90) * 4;
    const uint8_t *only2 = px + (60 * w + 140) * 4;
    const uint8_t *outside = px + (60 * w + 185) * 4;
    assert(only1[0] >= 253 && only1[1] >= 253 && only1[2] >= 253);
    assert(both[0] >= 253 && both[1] >= 253 && both[2] >= 253);
    assert(only2[0] >= 253 && only2[1] >= 253 && only2[2] >= 253);
    // 60% dim over 255 -> ~102; double-dimmed would be ~41.
    assert(outside[0] >= 85 && outside[0] <= 120);
    assert(outside[1] >= 85 && outside[1] <= 120);
    assert(outside[2] >= 85 && outside[2] <= 120);

    CGContextRelease(ctx);
    CGImageRelease(base);
    free(px);
}

// 6. Live redaction over prior marks includes the prior filled shape in its snapshot.
static void test_live_redact_over_prior_mark(void) {
    const size_t w = 200, h = 120;
    uint8_t *px = (uint8_t *)calloc(w * h * 4, 1);
    assert(px != NULL);
    CGImageRef base = make_solid_image(w, h, 255, 255, 255);
    CGContextRef ctx = make_rgba_ctx(w, h, px);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), base);
    CGContextTranslateCTM(ctx, 0, (CGFloat)h);
    CGContextScaleCTM(ctx, 1.0, -1.0);

    SeStyle redSt = se_style_default();
    redSt.color = 0xff0000;
    redSt.shape = SE_SHAPE_RECT;
    redSt.filled = YES;
    SeMark *box = [SeMark markWithTool:SE_TOOL_SHAPE from:CGPointMake(20, 20) to:CGPointMake(100, 100) style:redSt];

    SeStyle blurSt = se_style_default();
    blurSt.redaction = SE_REDACT_SMOOTH;
    blurSt.strength = 80;
    SeMark *redact = [SeMark markWithTool:SE_TOOL_REDACT from:CGPointMake(70, 30) to:CGPointMake(130, 90) style:blurSt];

    SeRedactCache *cache = [[SeRedactCache alloc] init];
    se_draw_marks_live(ctx, base, CGSizeMake((CGFloat)w, (CGFloat)h), @[box, redact], nil, -1, 50, 1.0, 1, cache);

    // Just inside (99, 60) and just outside (101, 60) the red box edge should blend to pink,
    // neither sharp red (g == 0) nor pure white (g == 255).
    const uint8_t *inEdge = px + (60 * w + 99) * 4;
    const uint8_t *outEdge = px + (60 * w + 101) * 4;
    assert(inEdge[0] > 200 && inEdge[1] > 10 && inEdge[1] < 245);
    assert(outEdge[0] > 200 && outEdge[1] > 10 && outEdge[1] < 245);

    CGContextRelease(ctx);
    CGImageRelease(base);
    free(px);
}

// 6b. Smooth redaction clamps to its own crop edges (no white halo on dark, no dark halo on light).
static void check_smooth_redact_patch(CGImageRef base, CGRect bounds, BOOL dark) {
    SeStyle st = se_style_default();
    st.redaction = SE_REDACT_SMOOTH; st.strength = 50;
    CGImageRef patch = se_make_redact_patch(base, CGSizeMake(CGImageGetWidth(base), CGImageGetHeight(base)),
                                            bounds, st, 2.0);
    assert(patch != NULL);
    size_t pw = CGImageGetWidth(patch), ph = CGImageGetHeight(patch);
    uint8_t *px = (uint8_t *)calloc(pw * ph * 4, 1);
    CGContextRef ctx = make_rgba_ctx(pw, ph, px);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)pw, (CGFloat)ph), patch);
    CGContextRelease(ctx);
    const size_t pts[8][2] = { {1,1},{pw/2,1},{pw-2,1},{1,ph/2},{pw-2,ph/2},{1,ph-2},{pw/2,ph-2},{pw-2,ph-2} };
    for (size_t i = 0; i < 8; i++) {
        const uint8_t *p = px + (pts[i][1] * pw + pts[i][0]) * 4;
        if (dark) assert(p[0] < 30 && p[1] < 30 && p[2] < 30);
        else assert(p[0] > 225 && p[1] > 225 && p[2] > 225);
        assert(p[3] == 255);
    }
    free(px); CGImageRelease(patch);
}
static void test_smooth_redact_edge_clamp(void) {
    const size_t w = 200, h = 140;
    CGImageRef dark = make_solid_image(w, h, 10, 10, 12);
    CGImageRef light = make_solid_image(w, h, 245, 245, 247);
    const CGRect rects[] = {
        CGRectMake(50, 30, 100, 80), CGRectMake(0, 30, 100, 80),
        CGRectMake(100, 30, 100, 80), CGRectMake(50, 0, 100, 140),
    };
    for (size_t i = 0; i < sizeof rects / sizeof *rects; i++) {
        check_smooth_redact_patch(dark, rects[i], YES);
        check_smooth_redact_patch(light, rects[i], NO);
    }
    // A white band immediately outside the redacted rect must never bleed into the blur.
    uint8_t *src = (uint8_t *)calloc(w * h * 4, 1);
    for (size_t y = 0; y < h; y++) for (size_t x = 0; x < w; x++) {
        uint8_t *p = src + (y * w + x) * 4;
        uint8_t v = (x >= 150 && x < 160) ? 255 : 10;
        p[0] = v; p[1] = v; p[2] = v; p[3] = 255;
    }
    CGImageRef banded = se_create_rgba_image(src, (int)w, (int)h); free(src);
    assert(banded != NULL);
    check_smooth_redact_patch(banded, CGRectMake(50, 30, 100, 80), YES);
    CGImageRelease(banded);
    SeStyle rd = se_style_default(); rd.redaction = SE_REDACT_SMOOTH; rd.strength = 50;
    SeMark *m = [SeMark markWithTool:SE_TOOL_REDACT from:CGPointMake(50, 30) to:CGPointMake(150, 110) style:rd];
    const BOOL darks[2] = { YES, NO };
    for (int i = 0; i < 2; i++) {
        CGImageRef base = darks[i] ? dark : light;
        uint8_t *px = (uint8_t *)calloc(w * h * 4, 1);
        CGContextRef ctx = make_rgba_ctx(w, h, px);
        CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), base);
        CGContextTranslateCTM(ctx, 0, (CGFloat)h); CGContextScaleCTM(ctx, 1.0, -1.0);
        se_draw_marks_live(ctx, base, CGSizeMake((CGFloat)w, (CGFloat)h), @[m], nil, -1, 0, 2.0, 1, nil);
        const uint8_t *p = px + (70 * w + 51) * 4;
        if (darks[i]) assert(p[0] < 30 && p[1] < 30 && p[2] < 30);
        else assert(p[0] > 225 && p[1] > 225 && p[2] > 225);
        CGContextRelease(ctx); free(px);
        NSData *png = se_export_flattened(base, 2.0, @[m], 0, NO, CGRectZero, NO, NULL);
        assert(png != nil);
        CGImageSourceRef isrc = CGImageSourceCreateWithData((__bridge CFDataRef)png, NULL);
        assert(isrc != NULL);
        CGImageRef out = CGImageSourceCreateImageAtIndex(isrc, 0, NULL);
        assert(out != NULL);
        uint8_t *ep = (uint8_t *)calloc(w * h * 4, 1);
        CGContextRef ectx = make_rgba_ctx(w, h, ep);
        CGContextDrawImage(ectx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), out);
        const uint8_t *q = ep + (70 * w + 51) * 4;
        if (darks[i]) assert(q[0] < 30 && q[1] < 30 && q[2] < 30);
        else assert(q[0] > 225 && q[1] > 225 && q[2] > 225);
        CGContextRelease(ectx); free(ep);
        CGImageRelease(out); CFRelease(isrc);
    }
    CGImageRelease(dark); CGImageRelease(light);
}

// 6c. Colored highlighters use normal alpha so they stay legible on dark and light shots.
static void test_highlighter_normal_alpha(void) {
    const size_t w = 200, h = 120;
    SeStyle hs = se_style_highlight();
    hs.shape = SE_SHAPE_RECT;
    SeMark *m = [SeMark markWithTool:SE_TOOL_HIGHLIGHT from:CGPointMake(40, 30) to:CGPointMake(160, 90) style:hs];
    CGImageRef dark = make_solid_image(w, h, 10, 10, 12);
    uint8_t *px = (uint8_t *)calloc(w * h * 4, 1);
    CGContextRef ctx = make_rgba_ctx(w, h, px);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), dark);
    CGContextTranslateCTM(ctx, 0, (CGFloat)h); CGContextScaleCTM(ctx, 1.0, -1.0);
    se_draw_marks_live(ctx, dark, CGSizeMake((CGFloat)w, (CGFloat)h), @[m], nil, -1, 0, 2.0, 1, nil);
    const uint8_t *c = px + (60 * w + 100) * 4;
    assert(c[0] > 70 && c[1] > 60 && c[2] < 60);
    const uint8_t *out = px + (15 * w + 15) * 4;
    assert(out[0] <= 12 && out[1] <= 12 && out[2] <= 14);
    CGContextRelease(ctx); free(px);
    uint8_t *lb = (uint8_t *)calloc(w * h * 4, 1);
    for (size_t y = 0; y < h; y++) for (size_t x = 0; x < w; x++) {
        uint8_t *p = lb + (y * w + x) * 4;
        BOOL ink = x >= 60 && x < 140 && y >= 40 && y < 80;
        p[0] = ink ? 0 : 245; p[1] = ink ? 0 : 245; p[2] = ink ? 0 : 247; p[3] = 255;
    }
    CGImageRef light = se_create_rgba_image(lb, (int)w, (int)h); free(lb);
    assert(light != NULL);
    uint8_t *lpx = (uint8_t *)calloc(w * h * 4, 1);
    CGContextRef lctx = make_rgba_ctx(w, h, lpx);
    CGContextDrawImage(lctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), light);
    CGContextTranslateCTM(lctx, 0, (CGFloat)h); CGContextScaleCTM(lctx, 1.0, -1.0);
    se_draw_marks_live(lctx, light, CGSizeMake((CGFloat)w, (CGFloat)h), @[m], nil, -1, 0, 2.0, 1, nil);
    const uint8_t *bg = lpx + (35 * w + 50) * 4;
    const uint8_t *ink = lpx + (60 * w + 100) * 4;
    assert(bg[0] > 235 && bg[0] - bg[2] > 60 && bg[0] - bg[1] >= 8);
    assert(ink[0] > 70 && ink[0] < 145 && ink[0] + 80 < bg[0]);
    assert(ink[1] < bg[1] - 70);
    CGContextRelease(lctx); free(lpx); CGImageRelease(light); CGImageRelease(dark);
    uint8_t *opx = (uint8_t *)calloc(w * h * 4, 1);
    CGImageRef base = make_solid_image(w, h, 245, 245, 247);
    CGContextRef octx = make_rgba_ctx(w, h, opx);
    CGContextDrawImage(octx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), base);
    CGContextTranslateCTM(octx, 0, (CGFloat)h); CGContextScaleCTM(octx, 1.0, -1.0);
    se_draw_marks_live(octx, base, CGSizeMake((CGFloat)w, (CGFloat)h), @[m, m], nil, -1, 0, 2.0, 1, nil);
    const uint8_t *ov = opx + (60 * w + 100) * 4;
    assert(ov[0] > 230 && ov[2] < 120);
    CGContextRelease(octx); free(opx); CGImageRelease(base);
}

// 7. Arrow bend round-trip, curved hit-testing, and arrow/cap icon drawing.
static void test_arrows(void) {
    CGPoint da = CGPointMake(20.0, 40.0), db = CGPointMake(220.0, 160.0);
    const SeArrowKind kinds[] = { SE_ARROW_CURVED, SE_ARROW_ELBOW };
    const CGFloat bends[] = { 48.0, -36.0 };
    for (size_t ki = 0; ki < 2; ki++) {
        for (size_t bi = 0; bi < 2; bi++) {
            CGPoint bp = se_arrow_bend_point(da, db, kinds[ki], bends[bi]);
            CGFloat rt = se_arrow_bend_from_point(da, db, kinds[ki], bp);
            assert(se_near(rt, bends[bi], 1.0));
        }
    }

    CGPoint ha = CGPointMake(20.0, 100.0), hb = CGPointMake(220.0, 100.0);
    SeStyle st = se_style_default();
    st.arrowKind = SE_ARROW_CURVED;
    st.size = 4;
    CGPoint apex = se_arrow_bend_point(ha, hb, SE_ARROW_CURVED, 60.0);
    CGPoint chordMid = CGPointMake(120.0, 100.0);
    assert(se_hit_arrow_mark(ha, hb, st, 60.0, apex, 9.0));
    assert(!se_hit_arrow_mark(ha, hb, st, 60.0, chordMid, 9.0));

    CGContextRef ctx = make_rgba_ctx(32, 32, NULL);
    CGRect iconBox = CGRectMake(4.0, 4.0, 24.0, 24.0);
    const SeIconId arrowIcons[] = {
        SE_IC_ARROW_STRAIGHT, SE_IC_ARROW_CURVED, SE_IC_ARROW_ELBOW,
        SE_IC_CAP_NONE, SE_IC_CAP_CHEVRON_S, SE_IC_CAP_CHEVRON_E,
        SE_IC_CAP_TRI_S, SE_IC_CAP_TRI_E, SE_IC_CAP_DOT_S, SE_IC_CAP_DOT_E,
    };
    for (size_t i = 0; i < sizeof arrowIcons / sizeof *arrowIcons; i++) {
        assert(se_draw_arrow_icon(ctx, arrowIcons[i], iconBox, NSColor.whiteColor) == YES);
    }
    assert(se_draw_arrow_icon(ctx, SE_IC_COPY, iconBox, NSColor.whiteColor) == NO);
    CGContextRelease(ctx);
}

// 8. Multiline text measurement, maxWidth wrapping, and origin clamping.
static void test_text_measure_and_clamp(void) {
    NSString *sentence = @"The quick brown fox jumps over the lazy dog";
    CGSize one = se_measure_text_block(sentence, SE_TS_STANDARD, 20.0, 0.0);
    CGSize wrap = se_measure_text_block(sentence, SE_TS_STANDARD, 20.0, 120.0);
    assert(wrap.width <= 120.0 && wrap.height > one.height * 1.5);

    CGSize multi = se_measure_text_block(@"Line one\nLine two\nLine three", SE_TS_STANDARD, 20.0, 0.0);
    assert(multi.height > one.height * 2.0);
    CGSize single = se_measure_text_block(@"Line one", SE_TS_STANDARD, 20.0, 0.0);
    CGSize trail = se_measure_text_block(@"Line one\n", SE_TS_STANDARD, 20.0, 0.0);
    assert(trail.height > single.height);

    CGRect boundsPx = CGRectMake(0.0, 0.0, 400.0, 300.0);
    CGRect tol = CGRectInset(boundsPx, -1.0, -1.0);
    const SeTextStyle styles[] = { SE_TS_STANDARD, SE_TS_LABEL, SE_TS_PILL };
    const CGPoint probes[] = { { -200.0, -200.0 }, { 900.0, 900.0 } };
    for (size_t si = 0; si < sizeof styles / sizeof *styles; si++) {
        SeStyle st = se_style_text();
        st.text = styles[si];
        st.size = 18;
        for (size_t pi = 0; pi < 2; pi++) {
            CGPoint clamped = se_clamp_text_origin(probes[pi], @"Hello", st, 0.0, 2.0, boundsPx);
            SeMark *m = [SeMark markWithTool:SE_TOOL_TEXT at:clamped style:st];
            m.text = @"Hello";
            assert(CGRectContainsRect(tol, [m boundsWithScale:2.0]));
        }
    }
}

// 9. Image layer mark contract.
static void test_image_mark(void) {
    NSImage *img = [[NSImage alloc] initWithSize:NSMakeSize(40, 30)];
    CGRect r = CGRectMake(25.0, 40.0, 120.0, 90.0);
    SeMark *m = [SeMark imageMark:img rect:r];
    assert(m.isImage == YES && m.tool == SE_TOOL_SELECT && m.image == img);
    SeMark *cp = [m copy];
    assert(cp != m && cp.isImage == YES && cp.tool == SE_TOOL_SELECT && cp.image == img);
    assert(CGRectEqualToRect([m boundsWithScale:2.0], r));
    assert(CGRectEqualToRect([cp boundsWithScale:1.0], r));

    SeState st = make_state();
    st.tool = SE_TOOL_SELECT;
    st.selectedIdx = 0;
    assert(se_active_tool(&st, @[m]) == SE_TOOL_SELECT);
}

// 10. C-ABI smoke including empty and NULL-safe inputs.
static void test_c_abi_smoke(void) {
    (void)hex_mac_shot_editor_set_config(SE_CFG_COPY_CLOSES | SE_CFG_CONFIRM_DELETE | SE_CFG_NARRATE_AVAIL);
    (void)hex_mac_shot_editor_set_config(0);

    uint64_t act[1] = { 99 };
    uint8_t buf[256] = { 0 };
    assert(hex_mac_shot_editor_poll(act, 1, buf, sizeof buf) == 0);
    assert(act[0] == 0);
    assert(hex_mac_shot_editor_poll(NULL, 0, NULL, 0) == 0);

    (void)hex_mac_shot_editor_set_sessions(SE_SEND_EMPTY, NULL, 0);
    const char *tsv = "ses_1\tFix toolbar\thex\t0\n";
    (void)hex_mac_shot_editor_set_sessions(SE_SEND_READY, (const uint8_t *)tsv, (uint64_t)strlen(tsv));
    (void)hex_mac_shot_editor_set_sessions(SE_SEND_DISCONNECTED, (const uint8_t *)"", 0);

    (void)hex_mac_shot_editor_set_send_state(SE_SEND_IDLE, NULL, 0);
    const char *msg = "Sent";
    (void)hex_mac_shot_editor_set_send_state(SE_SEND_SENT, (const uint8_t *)msg, (uint64_t)strlen(msg));
    (void)hex_mac_shot_editor_set_send_state(SE_SEND_FAILED, (const uint8_t *)"", 0);
    assert(hex_mac_shot_editor_is_open() == 0);
}

// 10b. Window defaults & fresh NSWindow on reopen (never orders a window front).
static void test_window_reopen_fresh(void) {
    @autoreleasepool {
        HexShotEditorController *ctrl = [[HexShotEditorController alloc] init];
        NSDictionary *reg = [[NSUserDefaults standardUserDefaults] volatileDomainForName:NSRegistrationDomain];
        id val = reg[@"NSScreenLayoutAdjustOnWindowMove"];
        assert([val isKindOfClass:[NSNumber class]] && ![val boolValue]);

        HexShotEditorWindow *first = ctrl.window;
        HexShotEditorView *view = ctrl.editorView;
        assert(first != nil && view != nil && !first.isVisible);

        // Initial open (activeGen == 0) keeps the window created in -init.
        [ctrl ensureFreshWindowIfHidden];
        assert(ctrl.window == first && first.contentView == view && first.delegate == ctrl);

        // Reopening after a prior close replaces the hidden NSWindow and detaches the old one.
        ctrl.activeGen = 1;
        [ctrl closeEditor];
        [ctrl ensureFreshWindowIfHidden];
        assert(ctrl.window != nil && ctrl.window != first);
        assert(first.delegate == nil && first.contentView == nil);
        assert(ctrl.window.delegate == ctrl && ctrl.window.contentView == view);
        assert(ctrl.window.releasedWhenClosed == NO && !ctrl.window.isVisible);
    }
}

// 11. Snapshot scenes rendered at 2x, with optional HEX_SHOT_SNAP_DIR PNG export.
static void test_snapshot_scenes(void) {
    NSArray<NSString *> *scenes = @[
        @"v4", @"styles", @"marks", @"zoom", @"shortcuts", @"send",
        @"arrow", @"spotlight", @"narrow", @"narrow-marks", @"crop", @"tiny",
    ];
    const char *envDir = getenv("HEX_SHOT_SNAP_DIR");
    NSString *outDir = (envDir && envDir[0]) ? [NSString stringWithUTF8String:envDir] : nil;
    if (outDir.length) {
        NSError *err = nil;
        assert([[NSFileManager defaultManager] createDirectoryAtPath:outDir withIntermediateDirectories:YES attributes:nil error:&err]);
    }

    for (NSString *scene in scenes) {
        for (int di = 0; di < 2; di++) {
            @autoreleasepool {
                BOOL dark = (di == 0);
                NSView *v = hex_snap_shot_editor(scene, dark);
                assert(v != nil && v.window == nil);
                NSSize sz = v.bounds.size;
                assert(sz.width > 0.0 && sz.height > 0.0);
                NSInteger pw = (NSInteger)llround(sz.width * 2.0);
                NSInteger ph = (NSInteger)llround(sz.height * 2.0);
                NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
                    initWithBitmapDataPlanes:NULL pixelsWide:pw pixelsHigh:ph bitsPerSample:8
                    samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSCalibratedRGBColorSpace
                    bitmapFormat:0 bytesPerRow:0 bitsPerPixel:0];
                assert(rep != nil);
                rep.size = sz;

                NSGraphicsContext *gc = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
                assert(gc != nil);
                [NSGraphicsContext saveGraphicsState];
                CGContextRef ctx = gc.CGContext;
                if (v.isFlipped) {
                    CGContextTranslateCTM(ctx, 0.0, sz.height);
                    CGContextScaleCTM(ctx, 1.0, -1.0);
                }
                [NSGraphicsContext setCurrentContext:[NSGraphicsContext graphicsContextWithCGContext:ctx flipped:v.isFlipped]];
                NSAppearance *app = v.appearance ?: [NSAppearance appearanceNamed:(dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua)];
                [app performAsCurrentDrawingAppearance:^{
                    [v viewWillDraw];
                    [v drawRect:v.bounds];
                }];
                [NSGraphicsContext restoreGraphicsState];

                assert(rep.pixelsWide == pw && rep.pixelsHigh == ph && rep.CGImage != NULL);
                if (outDir.length) {
                    NSString *name = [NSString stringWithFormat:@"%@-%@.png", scene, dark ? @"dark" : @"light"];
                    write_cgimage_png_dpi(rep.CGImage, [outDir stringByAppendingPathComponent:name], 144.0);
                }
            }
        }
    }
}

int main(void) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyProhibited];

        char tmp[512];
        make_tmp_dir(tmp, sizeof tmp);

        test_panes_bounds();
        test_layout_sweep();
        test_zoom_and_pan();
        test_initial_window_frame();
        test_dpi_clamp_and_export(tmp);
        test_merged_spotlight();
        test_live_redact_over_prior_mark();
        test_smooth_redact_edge_clamp();
        test_highlighter_normal_alpha();
        test_arrows();
        test_text_measure_and_clamp();
        test_image_mark();
        test_c_abi_smoke();
        test_window_reopen_fresh();
        test_snapshot_scenes();

        rm_rf_dir(tmp);
        printf("ok: shot_editor_tests (panes, layout, zoom_pan, dpi, spotlight, redact, redact_clamp, highlight, arrows, text, image, c_abi, snapshots)\n");
    }
    return 0;
}
