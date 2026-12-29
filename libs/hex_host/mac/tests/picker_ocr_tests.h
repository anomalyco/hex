// Rendered-pixel and dirty-rect tests for the compact OCR pointer tag (Hex #4320).
// Included from glass_kit_tests.m so glass_kit_tests.m stays under the 800-line budget.

static void render_ocr_overlay_2x(uint8_t *buf, size_t pw, size_t ph, CGColorSpaceRef cs,
                                  uint64_t mode, CGFloat veil, BOOL dragging, BOOL has_sel,
                                  CGRect sel, NSString *badge_override, BOOL use_override,
                                  BOOL over_toolbar, NSPoint cursor_ak, NSPoint drag_start_ak,
                                  CGRect clip) {
    CGContextRef ctx = CGBitmapContextCreate(buf, pw, ph, 8, pw * 4, cs,
                                             kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
    assert(ctx != NULL);
    CGContextScaleCTM(ctx, 2.0, 2.0);
    CGRect b = CGRectMake(0.0, 0.0, (CGFloat)pw * 0.5, (CGFloat)ph * 0.5);
    if (!CGRectIsNull(clip)) {
        CGContextClipToRect(ctx, clip);
        CGContextClearRect(ctx, clip);
    } else {
        CGContextClearRect(ctx, b);
    }
    CGRect cut = CGRectNull;
    NSString *badge = has_sel ? hex_rt_area_selection(sel, b, dragging, &cut) : nil;
    BOOL hasCut = !CGRectIsNull(cut);
    if (use_override) badge = badge_override;
    BOOL areaDrag = (mode == 0 || mode == 3 || mode == 4) && hasCut;
    hex_rt_draw_overlay_ex(ctx, mode, b, veil, NO, hasCut, cut, cut, cut, badge,
                           areaDrag, dragging, YES, over_toolbar, cursor_ak, drag_start_ak,
                           2.0, NULL, NO);
    CGContextRelease(ctx);
}

static size_t count_opaque_tl_2x(const uint8_t *buf, size_t pw, CGRect r_tl, uint8_t min_alpha) {
    size_t x0 = (size_t)(r_tl.origin.x * 2.0);
    size_t y0 = (size_t)(r_tl.origin.y * 2.0);
    size_t x1 = (size_t)((r_tl.origin.x + r_tl.size.width) * 2.0);
    size_t y1 = (size_t)((r_tl.origin.y + r_tl.size.height) * 2.0);
    size_t count = 0;
    for (size_t y = y0; y < y1; y++) {
        for (size_t x = x0; x < x1; x++) {
            if (buf[(y * pw + x) * 4 + 3] >= min_alpha) count++;
        }
    }
    return count;
}

static void test_picker_ocr_tag_overlay(void) {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    const size_t pw = 1200, ph = 800, nbytes = pw * ph * 4;
    CGRect b = CGRectMake(0.0, 0.0, 600.0, 400.0);
    uint8_t *a = (uint8_t *)malloc(nbytes);
    uint8_t *ref = (uint8_t *)malloc(nbytes);
    assert(cs && a && ref);

    // 1. Floating W x H pill is suppressed in OCR mode (4), kept in Area (0) and Record (3).
    CGRect sel = CGRectMake(300.0, 120.0, 120.0, 80.0);
    NSPoint start = NSMakePoint(300.0, 200.0);
    NSPoint fwd = NSMakePoint(420.0, 120.0); // down-right in AppKit -> TL (420, 280)
    uint64_t area_modes[3] = { 0, 3, 4 };
    for (int i = 0; i < 3; i++) {
        uint64_t m = area_modes[i];
        render_ocr_overlay_2x(a, pw, ph, cs, m, 0.34, YES, YES, sel, @"120 × 80", YES, NO, fwd, start, CGRectNull);
        render_ocr_overlay_2x(ref, pw, ph, cs, m, 0.34, YES, YES, sel, nil, YES, NO, fwd, start, CGRectNull);
        if (m == 4) assert(memcmp(a, ref, nbytes) == 0);
        else assert(memcmp(a, ref, nbytes) != 0);
    }

    // 2. Idle -> press keeps the OCR tag at the exact same pixels (zero jump), and hides over toolbar.
    render_ocr_overlay_2x(a, pw, ph, cs, 4, 0.0, NO, NO, CGRectZero, nil, NO, NO, start, start, CGRectNull);
    render_ocr_overlay_2x(ref, pw, ph, cs, 4, 0.0, YES, NO, CGRectZero, nil, NO, NO, start, start, CGRectNull);
    CGRect idle_tag_tl = CGRectMake(300.0 + HEX_PICKER_OCR_TAG_OFFSET, 200.0 + HEX_PICKER_OCR_TAG_OFFSET,
                                    HEX_PICKER_OCR_TAG_W, HEX_PICKER_OCR_TAG_H);
    assert(count_opaque_tl_2x(ref, pw, idle_tag_tl, 180) > 800);
    for (size_t y = (size_t)((idle_tag_tl.origin.y + 1.0) * 2.0);
         y < (size_t)((CGRectGetMaxY(idle_tag_tl) - 1.0) * 2.0); y++) {
        size_t x0 = (size_t)((idle_tag_tl.origin.x + 1.0) * 2.0);
        size_t len = (size_t)((idle_tag_tl.size.width - 2.0) * 2.0) * 4;
        assert(memcmp(a + (y * pw + x0) * 4, ref + (y * pw + x0) * 4, len) == 0);
    }
    render_ocr_overlay_2x(a, pw, ph, cs, 4, 0.0, NO, NO, CGRectZero, nil, NO, YES, start, start, CGRectNull);
    assert(count_opaque_tl_2x(a, pw, b, 1) == 0);

    // 3. Forward drag (down-right in AppKit) places tag bottom-right outside selection;
    //    backward drag (up-left in AppKit) flips tag top-left outside selection.
    render_ocr_overlay_2x(a, pw, ph, cs, 4, 0.0, YES, YES, sel, nil, NO, NO, fwd, start, CGRectNull);
    CGRect fwd_out = CGRectMake(425.0, 285.0, HEX_PICKER_OCR_TAG_W, HEX_PICKER_OCR_TAG_H);
    CGRect fwd_in = CGRectMake(393.0, 259.0, HEX_PICKER_OCR_TAG_W, HEX_PICKER_OCR_TAG_H);
    assert(count_opaque_tl_2x(a, pw, fwd_out, 180) > 800);
    assert(count_opaque_tl_2x(a, pw, fwd_in, 180) == 0);

    NSPoint rev = NSMakePoint(180.0, 280.0); // up-left in AppKit -> TL (180, 120)
    CGRect rev_sel = CGRectMake(180.0, 200.0, 120.0, 80.0);
    render_ocr_overlay_2x(a, pw, ph, cs, 4, 0.0, YES, YES, rev_sel, nil, NO, NO, rev, start, CGRectNull);
    CGRect rev_out = CGRectMake(153.0, 99.0, HEX_PICKER_OCR_TAG_W, HEX_PICKER_OCR_TAG_H);
    CGRect rev_in = CGRectMake(185.0, 125.0, HEX_PICKER_OCR_TAG_W, HEX_PICKER_OCR_TAG_H);
    assert(count_opaque_tl_2x(a, pw, rev_out, 180) > 800);
    assert(count_opaque_tl_2x(a, pw, rev_in, 180) == 0);

    // 4. Incremental dirty-rect invalidation matches full redraw across press, forward,
    //    backward (both/up/left), and edge-flipping OCR drags (no trails or clipping).
    NSPoint seq[7] = {
        start,
        NSMakePoint(420.0, 120.0),
        NSMakePoint(180.0, 280.0),
        NSMakePoint(420.0, 280.0),
        NSMakePoint(180.0, 120.0),
        NSMakePoint(10.0, 390.0),
        NSMakePoint(590.0, 10.0),
    };
    BOOL prev_has = NO;
    CGRect prev_sel = CGRectZero;
    render_ocr_overlay_2x(a, pw, ph, cs, 4, 0.34, YES, NO, CGRectZero, nil, NO, NO, seq[0], start, CGRectNull);
    for (int i = 1; i < 7; i++) {
        double rx = 0.0, ry = 0.0, rw = 0.0, rh = 0.0;
        BOOL cur_has = hex_picker_finalize_rect(start.x, start.y, seq[i].x, seq[i].y,
                                                b.size.width, b.size.height, 0, &rx, &ry, &rw, &rh) != 0;
        CGRect cur_sel = cur_has ? CGRectMake(rx, ry, rw, rh) : CGRectZero;
        CGRect dirty = hex_rt_drag_dirty_rect(b, prev_has, prev_sel, seq[i - 1],
                                              cur_has, cur_sel, seq[i], NO);
        render_ocr_overlay_2x(a, pw, ph, cs, 4, 0.34, YES, cur_has, cur_sel, nil, NO, NO, seq[i], start, dirty);
        render_ocr_overlay_2x(ref, pw, ph, cs, 4, 0.34, YES, cur_has, cur_sel, nil, NO, NO, seq[i], start, CGRectNull);
        assert(memcmp(a, ref, nbytes) == 0);
        prev_has = cur_has;
        prev_sel = cur_sel;
    }

    CGColorSpaceRelease(cs);
    free(a);
    free(ref);
}
