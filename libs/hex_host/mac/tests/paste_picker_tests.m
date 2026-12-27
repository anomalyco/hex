#import <assert.h>
#import <stdint.h>
#import <stdio.h>

static uint64_t g_wake_count = 0;
void hex_mac_wake_ui(void) { g_wake_count++; }

#define HEX_PARITY_SNAPSHOT 1
#import "paste_picker_mac.m"

static void test_filtered_orig_idx_and_empty_guard(void) {
    @autoreleasepool {
        NSString *tsv =
            @"0\t1\tFirst dictation\tjust now\t\tFirst dictation\tToday\t\tNotes\t\t1000\n"
            @"1\t/c/shot.png\tshot.png\t1m ago\t/c/shot.png\t\tToday\t\t\t12 KB\t900\n"
            @"2\t/c/clip.mp4\tclip.mp4\t2m ago\t/c/clip.mp4\t\tToday\t\t\t1.2 MB\t800\n"
            @"3\tann-7\tFix glass rim\t3m ago\t/a/ann-7/contact-sheet.png\tFix glass rim\tToday\t\tRune\t4.0 s\t700\n";
        NSData *data = [tsv dataUsingEncoding:NSUTF8StringEncoding];
        NSArray<HexPPRow *> *rows = pp_parse(data, YES);
        assert(rows.count == 4);
        assert(rows[0].origIdx == 0 && rows[0].kind == 0);
        assert(rows[3].origIdx == 3 && rows[3].kind == 3);

        HexPPCtrl *ctrl = [[HexPPCtrl alloc] init];
        HexPPCard *card = [ctrl buildCard:YES];
        assert(card != nil);
        [ctrl populate:rows sel:0];

        // Scope filter to Annotations: visual row 0 must emit unfiltered origIdx 3.
        ctrl.scope = PPScopeAnnot;
        [ctrl refilterKeep:-1 top:YES];
        assert(ctrl.filt.count == 1 && ctrl.sel == 0);
        pthread_mutex_lock(&g_lock); g_open = 1; g_gen = 42; g_act = 0; g_act_idx = 0; pthread_mutex_unlock(&g_lock);
        ctrl.activeGen = 42;
        ctrl.uiOpen = YES;
        [ctrl emit:1u close:YES];
        uint64_t out[2] = {0, 0};
        assert(hex_mac_paste_picker_poll(out, 2) == 1u);
        assert(out[0] == 1u && out[1] == 3u);

        // Query filter matching only clip.mp4: visual row 0 must emit unfiltered origIdx 2.
        ctrl.scope = PPScopeAll;
        ctrl.query = @"clip";
        [ctrl refilterKeep:-1 top:YES];
        assert(ctrl.filt.count == 1 && ctrl.filt[0].origIdx == 2);
        pthread_mutex_lock(&g_lock); g_open = 1; g_gen = 43; g_act = 0; g_act_idx = 0; pthread_mutex_unlock(&g_lock);
        ctrl.activeGen = 43;
        ctrl.uiOpen = YES;
        [ctrl emit:2u close:NO];
        assert(hex_mac_paste_picker_poll(out, 2) == 2u);
        assert(out[0] == 2u && out[1] == 2u);

        // Empty query result: paste action must NOT emit origIdx 0.
        ctrl.query = @"zzzz-no-match";
        [ctrl refilterKeep:-1 top:YES];
        assert(ctrl.filt.count == 0);
        [ctrl emit:1u close:YES];
        assert(hex_mac_paste_picker_poll(out, 2) == 0u);
        assert(ctrl.uiOpen == YES);

        // Cancel (act 4) on empty filter emits UINT64_MAX and closes.
        [ctrl emit:4u close:YES];
        assert(hex_mac_paste_picker_poll(out, 2) == 4u);
        assert(out[1] == UINT64_MAX);
        assert(g_wake_count >= 3);
    }
}

static CGFloat luminance(CGFloat r, CGFloat g, CGFloat b) {
    CGFloat c[3] = {r, g, b};
    for (int i = 0; i < 3; i++) c[i] = c[i] <= 0.04045 ? c[i] / 12.92 : pow((c[i] + 0.055) / 1.055, 2.4);
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
}

static CGFloat contrast_over_white(PPCol text) {
    // Worst case: the material passes a pure white wallpaper through untouched.
    CGFloat rgb[3] = {1.0, 1.0, 1.0};
    for (int i = 0; i < 2; i++) {
        NSColor *s = hg_rgba(HG_SMOKE, i ? PP_WASH_A : PP_TINT_A);
        CGFloat a = s.alphaComponent, c[3] = {s.redComponent, s.greenComponent, s.blueComponent};
        for (int k = 0; k < 3; k++) rgb[k] = rgb[k] * (1.0 - a) + c[k] * a;
    }
    NSColor *t = pp_col(text);
    return (luminance(t.redComponent, t.greenComponent, t.blueComponent) + 0.05) / (luminance(rgb[0], rgb[1], rgb[2]) + 0.05);
}

static void test_smoke_keeps_text_legible(void) {
    @autoreleasepool {
        assert(contrast_over_white(PPCText) >= 7.0);
        assert(contrast_over_white(PPCMuted) >= 4.5);
        assert(contrast_over_white(PPCFaint) >= 3.0);
    }
}

static void test_concentric_geometry(void) {
    @autoreleasepool {
        NSString *tsv =
            @"0\t1\tHello\tjust now\t\tHello there\tToday\thello um there\tNotes\t\t1000\n"
            @"3\tann-7\tFix rim\t3m ago\t\tFix rim\tToday\t\tSafari\t4.0 s\t700\n";
        HexPPCtrl *ctrl = [[HexPPCtrl alloc] init];
        HexPPCard *card = [ctrl buildCard:YES];
        [ctrl populate:pp_parse([tsv dataUsingEncoding:NSUTF8StringEncoding], YES) sel:0];

        // Search field, rows and preview pane share one inset from the panel edge.
        NSRect f = card.fieldRect, pane = card.insp.frame, row = [card.rail rectForRow:0];
        assert(PP_R1 == PP_RAD - NSMinX(f) && NSMinX(f) == NSMinY(f) && NSMaxX(f) == PP_W - PP_IN);
        assert(PP_R1 == PP_RAD - (PP_W - NSMaxX(pane)) && PP_W - NSMaxX(pane) == PP_H - NSMaxY(pane));
        assert(PP_R1 == PP_RAD - NSMinX(row) && NSMaxX(row) + PP_IN == NSMinX(pane));

        // Filter pills inside the search field.
        assert(card.chips.count == 3);
        for (HexPPBtn *b in card.chips) {
            assert(b.rad == PP_R1 - (NSMinY(b.frame) - NSMinY(f)));
            assert(NSMaxY(f) - NSMaxY(b.frame) == NSMinY(b.frame) - NSMinY(f));
        }
        assert(NSMaxX(f) - NSMaxX(card.chips.lastObject.frame) == PP_CHIN);

        // Buttons in the preview pane, and the Cleaned / Raw halves inside their track.
        NSUInteger seen = 0;
        for (NSView *v in card.insp.subviews) {
            if (![v isKindOfClass:[HexPPBtn class]] || v.hidden) continue;
            HexPPBtn *b = (HexPPBtn *)v;
            CGFloat below = NSHeight(pane) - NSMaxY(b.frame);
            assert(b.rad == PP_R1 - below);
            if (b.tag == 1) assert(NSWidth(pane) - NSMaxX(b.frame) == below);
            if (b.tag == 10) assert(NSMinX(b.frame) == below);
            seen++;
        }
        assert(seen == 4);
        assert(PP_RKEY > 0 && PP_RSEG > 0);
    }
}

static bool rect_near(CGRect a, CGRect b) {
    return fabs(a.origin.x - b.origin.x) < 0.01 && fabs(a.origin.y - b.origin.y) < 0.01 &&
           fabs(a.size.width - b.size.width) < 0.01 && fabs(a.size.height - b.size.height) < 0.01;
}

static void test_squircle_path(void) {
    CGRect r = CGRectMake(3, 5, 120, 80);
    CGPathRef p = hg_squircle(r, 22);
    assert(rect_near(CGPathGetPathBoundingBox(p), r));
    // Symmetric across both axes, and it cuts the corner like a radius does.
    for (int i = 0; i < 40; i++) {
        CGFloat x = i * 0.7 + 0.1, y = (i * 7 % 40) * 0.7 + 0.1;
        bool in = CGPathContainsPoint(p, NULL, CGPointMake(3 + x, 5 + y), false);
        assert(in == CGPathContainsPoint(p, NULL, CGPointMake(123 - x, 5 + y), false));
        assert(in == CGPathContainsPoint(p, NULL, CGPointMake(3 + x, 85 - y), false));
        assert(in == CGPathContainsPoint(p, NULL, CGPointMake(3 + y, 5 + x), false));
    }
    CGFloat edge = 22.0 * (1.0 - M_SQRT1_2);
    assert(!CGPathContainsPoint(p, NULL, CGPointMake(3 + edge - 0.6, 5 + edge - 0.6), false));
    assert(CGPathContainsPoint(p, NULL, CGPointMake(3 + edge + 0.6, 5 + edge + 0.6), false));
    CGPathRelease(p);
    // A radius past half the height becomes a capsule instead of folding over.
    p = hg_squircle(CGRectMake(0, 0, 60, 26), 40);
    assert(rect_near(CGPathGetPathBoundingBox(p), CGRectMake(0, 0, 60, 26)));
    CGPathRelease(p);
}

static void check_stage(BOOL glass) {
    @autoreleasepool {
        NSView *card = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, PP_W, PP_H)];
        card.wantsLayer = YES;
        HexPPStage *stage = [[HexPPStage alloc] initWithCard:card radius:PP_RAD glass:glass];
        assert(NSWidth(stage.frame) == PP_W + PP_OUT_X * 2.0);
        assert(NSHeight(stage.frame) == PP_H + PP_OUT_TOP + PP_OUT_BOT);
        [stage layoutSubtreeIfNeeded];

        Class glass_cls = NSClassFromString(@"NSGlassEffectView");
        BOOL is_glass = glass_cls && [stage.backing isKindOfClass:glass_cls];
        if (@available(macOS 26.0, *)) assert(is_glass == glass); else assert(!is_glass);
        if (is_glass) {
            assert([[stage.backing valueForKey:@"cornerRadius"] doubleValue] == PP_RAD);
            assert([stage.backing valueForKey:@"tintColor"] != nil);
        } else {
            NSVisualEffectView *ev = (NSVisualEffectView *)stage.backing;
            assert([ev isKindOfClass:[NSVisualEffectView class]]);
            assert(ev.material == NSVisualEffectMaterialHUDWindow && ev.blendingMode == NSVisualEffectBlendingModeBehindWindow);
            assert(ev.maskImage != nil);
        }
        // The system's glass has a rim and a shadow of its own. Only the older blur is given one of each, on the same
        // continuous curve as the material.
        assert(NSEqualSizes(stage.rim.frame.size, card.frame.size));
        assert(stage.rim.layer.cornerRadius == PP_RAD && stage.rim.layer.borderWidth == 0.5);
        NSUInteger shadows = 0;
        for (CALayer *l in stage.shell.layer.sublayers) shadows += l.mask != nil && l.sublayers.firstObject.shadowOpacity > 0.0f;
        assert(shadows == (is_glass ? 0u : 1u));
        assert([stage.rim.layer.cornerCurve isEqualToString:kCACornerCurveContinuous]);
        assert(card.layer.borderWidth == 0.0 && stage.shell.layer.borderWidth == 0.0);

        CALayer *move = stage.shell.layer;
        [stage animateOpen:NO];
        assert([[move animationForKey:@"pp_move"] isKindOfClass:[CASpringAnimation class]]);
        assert([card.layer animationForKey:@"pp_fade"] && [stage.backing.layer animationForKey:@"pp_fade"]);
        assert(![move animationForKey:@"pp_fade"]);
        [stage animateOpen:YES];
        assert(![move animationForKey:@"pp_move"] && [card.layer animationForKey:@"pp_fade"]);
        [stage animateClose:^{}];
        assert([card.layer animationForKey:@"pp_fade"].duration <= 0.1);
        [stage resetTransform];
        assert(![move animationForKey:@"pp_move"] && ![card.layer animationForKey:@"pp_fade"]);
        assert(card.layer.opacity == 1.0f && CATransform3DIsIdentity(move.transform));
    }
}

int main(void) {
    test_filtered_orig_idx_and_empty_guard();
    test_smoke_keeps_text_legible();
    test_concentric_geometry();
    test_squircle_path();
    check_stage(YES);
    check_stage(NO);
    printf("ok: paste_picker_tests\n");
    return 0;
}
