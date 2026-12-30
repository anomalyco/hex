// Recording Editor v4 chrome: undo/redo, Trash, window sizing, bar layout and live pane order.
// Included by rec_editor_tests.m after its helpers.
#ifndef HEX_REC_EDITOR_V4_TESTS_H
#define HEX_REC_EDITOR_V4_TESTS_H

static NSEvent *re_cmd_key(NSString *chars, NSEventModifierFlags mods) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:NSEventModifierFlagCommand | mods
                           timestamp:0 windowNumber:0 context:nil characters:chars charactersIgnoringModifiers:chars
                          isARepeat:NO keyCode:6];
}
static ReHit re_find_hit(HexRecEditorView *v, int tag) {
    for (int i = 0; i < v->_hits.count; i++) if (v->_hits.items[i].tag == tag) return v->_hits.items[i];
    return (ReHit){ CGRectZero, RE_HIT_NONE, NO, 0 };
}
static CGPoint re_mid(CGRect r) { return CGPointMake(CGRectGetMidX(r), CGRectGetMidY(r)); }
static void re_mouse(HexRecEditorView *v, NSEventType type, CGPoint pt) {
    NSEvent *e = re_mouse_event(type, [v convertPoint:pt toView:nil]);
    if (type == NSEventTypeLeftMouseDown) [v mouseDown:e];
    else if (type == NSEventTypeLeftMouseDragged) [v mouseDragged:e];
    else if (type == NSEventTypeMouseMoved) [v mouseMoved:e];
    else [v mouseUp:e];
}
static void re_click(HexRecEditorView *v, int tag) {
    [v plan];
    ReHit h = re_find_hit(v, tag);
    assert(h.tag == tag);
    re_mouse(v, NSEventTypeLeftMouseDown, re_mid(h.rect));
    re_mouse(v, NSEventTypeLeftMouseUp, re_mid(h.rect));
}
static void re_drag(HexRecEditorView *v, CGPoint a, CGFloat dx) {
    [v plan];
    re_mouse(v, NSEventTypeLeftMouseDown, a);
    re_mouse(v, NSEventTypeLeftMouseDragged, CGPointMake(a.x + dx * 0.5, a.y));
    re_mouse(v, NSEventTypeLeftMouseDragged, CGPointMake(a.x + dx, a.y));
    re_mouse(v, NSEventTypeLeftMouseUp, CGPointMake(a.x + dx, a.y));
}
static NSString *re_poll_str(void) {
    uint8_t buf[512];
    uint64_t n = hex_mac_rec_editor_poll(buf, sizeof(buf));
    return n ? [[NSString alloc] initWithBytes:buf length:(NSUInteger)n encoding:NSUTF8StringEncoding] : nil;
}
static HexRecEditorView *re_test_view(void) {
    HexRecEditorView *v = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, 1024, 679)];
    v->_st.durationSec = 10.0; v->_st.trimEndSec = 10.0;
    v->_st.hasMic = v->_st.hasSys = v->_st.hasFile = YES;
    v->_st.layers = (ReLayerMask){ YES, NO, YES, YES, YES, NO, YES, YES, YES };
    [v syncStageAndFields];
    return v;
}

static void test_v4_undo_redo(void) {
    @autoreleasepool {
        HexRecEditorView *v = re_test_view();
        ReState *st = &v->_st;
        assert(!st->canUndo && !st->canRedo);
        [v undoEdit]; [v redoEdit]; [v resetEdits];
        assert(!st->canUndo && !st->canRedo);
        assert([v handleKeyEvent:re_key_event(@"i", 34)] && !st->canUndo); // no change, no step

        // Trim by keyboard; redo clamps a playhead left outside.
        st->playheadSec = 2.0;
        assert([v handleKeyEvent:re_key_event(@"i", 34)] && st->trimStartSec == 2.0 && st->canUndo);
        st->playheadSec = 8.0;
        assert([v handleKeyEvent:re_key_event(@"o", 31)] && st->trimEndSec == 8.0);
        assert([v handleKeyEvent:re_cmd_key(@"z", 0)] && st->trimEndSec == 10.0 && st->canRedo);
        st->playheadSec = 9.5;
        assert([v handleKeyEvent:re_cmd_key(@"Z", NSEventModifierFlagShift)] && st->trimEndSec == 8.0);
        assert(st->playheadSec == 8.0 && !st->canRedo);

        // Audio and layers.
        [v activateTag:RE_HIT_AUDIO_MIC_ROW];
        [v activateTag:RE_HIT_AUDIO_SYS_ROW];
        [v activateTag:RE_HIT_LAYER_BASE + 1];
        [v activateTag:RE_HIT_LAYER_BASE + 0]; // not captured: no step
        assert(!st->micOn && !st->sysOn && !st->layers.visDraw && v->_undoCount == 5);
        re_click(v, RE_HIT_UNDO);
        assert(st->layers.visDraw && !st->sysOn);
        [v undoEdit]; assert(st->sysOn && !st->micOn);
        re_click(v, RE_HIT_REDO); assert(!st->sysOn && st->canRedo);

        // Reset is one step and drops the redo stack.
        ReEditSnap edited = re_edit_snap(st);
        re_click(v, RE_HIT_RESET);
        assert(!re_is_modified(st) && !st->canRedo && st->layers.visDraw);
        [v undoEdit]; assert(re_edit_same(edited, re_edit_snap(st)));

        // Blocked while busy or renaming.
        st->exporting = YES; [v undoEdit]; [v redoEdit];
        assert(re_edit_same(edited, re_edit_snap(st)));
        st->exporting = NO; st->sending = YES; [v undoEdit]; [v redoEdit];
        assert(re_edit_same(edited, re_edit_snap(st)));
        [v plan]; assert(!re_find_hit(v, RE_HIT_UNDO).enabled && !re_find_hit(v, RE_HIT_REDO).enabled);
        st->sending = NO; st->renaming = YES;
        assert(![v handleKeyEvent:re_cmd_key(@"z", 0)] && re_edit_same(edited, re_edit_snap(st)));
        st->renaming = NO;
        assert(re_is_history_key(re_cmd_key(@"z", NSEventModifierFlagCapsLock)));
        assert(!re_is_history_key(re_cmd_key(@"z", NSEventModifierFlagOption)));

        // The stack keeps the newest RE_UNDO_MAX steps.
        for (int i = 0; i < RE_UNDO_MAX + 10; i++) [v activateTag:RE_HIT_AUDIO_MIC_ROW];
        assert(v->_undoCount == RE_UNDO_MAX);
        for (int i = 0; i < RE_UNDO_MAX + 5; i++) [v undoEdit];
        assert(v->_undoCount == 0 && v->_redoCount == RE_UNDO_MAX && st->canRedo && !st->canUndo);

        // Loading clears both stacks.
        [v redoEdit];
        assert(st->canUndo && st->canRedo);
        [v loadVideoAtPath:@"/nonexistent/clip.mov" bytes:10];
        assert(!st->canUndo && !st->canRedo && v->_undoCount == 0 && v->_redoCount == 0 && st->hasFile);
        assert([v.stem isEqualToString:@"clip"] && [[v displayName] isEqualToString:@"clip.mov"]);
        [v teardownMedia];
    }
}

static void test_v4_drag_coalescing(void) {
    @autoreleasepool {
        HexRecEditorView *v = re_test_view();
        ReState *st = &v->_st;
        CGFloat y = CGRectGetMidY(v->_ly.wellTracks);
        CGPoint left = CGPointMake(re_time_to_x(&v->_ly, st, 0.0), y);
        re_drag(v, left, 0.0); // a click on the handle changes nothing
        assert(st->trimStartSec < 1e-9 && !st->canUndo);
        re_drag(v, left, 120.0);
        assert(st->trimStartSec > 0.5 && v->_undoCount == 1);
        re_drag(v, CGPointMake(re_time_to_x(&v->_ly, st, 10.0), y), -150.0);
        assert(st->trimEndSec < 9.5 && v->_undoCount == 2);
        [v undoEdit];
        assert(st->trimEndSec == 10.0 && st->canRedo);

        st->openPop = RE_POP_AUDIO; [v plan];
        CGRect ms = st->audioMicSliderRect, ss = st->audioSysSliderRect;
        re_drag(v, CGPointMake(hg_slider_x(ms, 1.0, 14.0), CGRectGetMidY(ms)), 0.0);
        assert(st->micPct == 100 && v->_undoCount == 1 && st->canRedo);
        re_drag(v, CGPointMake(hg_slider_x(ms, 1.0, 14.0), CGRectGetMidY(ms)), -80.0);
        assert(st->micPct < 80 && v->_undoCount == 2 && !st->canRedo);
        re_drag(v, CGPointMake(hg_slider_x(ss, 1.0, 14.0), CGRectGetMidY(ss)), -60.0);
        assert(st->sysPct < 90 && v->_undoCount == 3);
        [v undoEdit]; [v undoEdit]; [v undoEdit];
        assert(st->micPct == 100 && st->sysPct == 100 && st->trimStartSec == 0.0 && !st->canUndo);
    }
}

static void test_v4_trash(void) {
    @autoreleasepool {
        re_send_queue_clear();
        assert(!re_send_queue_trash(nil) && !re_send_queue_trash(@""));
        assert(!re_send_queue_trash(@"/tmp/a\tb.mp4") && !re_send_queue_trash(@"/tmp/a\nb.mp4") && !re_send_queue_trash(@"/tmp/a\rb.mp4"));
        assert(re_poll_str() == nil);
        assert(re_send_queue_trash(@"/tmp/a.mp4") && [re_poll_str() isEqualToString:@"trash\t/tmp/a.mp4"]);
        assert(re_send_queue_trash(@"/tmp/a.mp4") && re_send_queue_exported(@"/tmp/o.mp4") && re_send_queue_renamed(@"/tmp/x.mp4", @"/tmp/a.mp4"));
        assert([re_poll_str() hasPrefix:@"renamed\t"] && [re_poll_str() isEqualToString:@"exported\t/tmp/o.mp4"]);
        assert([re_poll_str() isEqualToString:@"trash\t/tmp/a.mp4"] && re_poll_str() == nil);
        assert(re_send_queue_trash(@"/tmp/a.mp4"));
        re_send_queue_clear();
        assert(re_poll_str() == nil);

        HexRecEditorView *v = re_test_view();
        v.filePath = @"/tmp/clip.mp4";
        re_click(v, RE_HIT_TRASH); assert(v->_st.openPop == RE_POP_TRASH);
        [v plan];
        CGRect pop = v->_st.pops[0];
        assert(pop.size.width == RE_TRASH_W && pop.origin.x == v->_st.trashBtnRect.origin.x);
        assert(CGRectGetMaxY(pop) < v->_st.trashBtnRect.origin.y && re_pop_radius(&v->_st) == 16.0);
        re_click(v, RE_HIT_TRASH); assert(v->_st.openPop == RE_POP_NONE);
        re_click(v, RE_HIT_TRASH); re_click(v, RE_HIT_TRASH_CANCEL);
        assert(v->_st.openPop == RE_POP_NONE && re_poll_str() == nil);
        re_click(v, RE_HIT_TRASH); re_click(v, RE_HIT_TRASH_CONFIRM);
        assert(v->_st.openPop == RE_POP_NONE && [re_poll_str() isEqualToString:@"trash\t/tmp/clip.mp4"]);

        v->_st.sending = YES;
        [v activateTag:RE_HIT_TRASH_CONFIRM]; [v activateTag:RE_HIT_TRASH];
        assert(re_poll_str() == nil && v->_st.openPop == RE_POP_NONE);
        [v plan]; assert(!re_find_hit(v, RE_HIT_TRASH).enabled);
        v->_st.sending = NO; v.filePath = nil; v->_st.hasFile = NO;
        [v activateTag:RE_HIT_TRASH_CONFIRM];
        [v plan]; assert(re_poll_str() == nil && !re_find_hit(v, RE_HIT_TRASH).enabled);
    }
}

static void re_assert_fits(NSRect f, NSRect vf, CGFloat mx, CGFloat my) {
    assert(f.origin.x >= vf.origin.x + mx - 1.0 && CGRectGetMaxX(f) <= CGRectGetMaxX(vf) - mx + 1.0);
    assert(f.origin.y >= vf.origin.y + my - 1.0 && CGRectGetMaxY(f) <= CGRectGetMaxY(vf) - my + 1.0);
    assert(fabs(CGRectGetMidX(f) - CGRectGetMidX(vf)) <= 1.0 && fabs(CGRectGetMidY(f) - CGRectGetMidY(vf)) <= 1.0);
}
static void test_v4_window_frame(void) {
    NSRect vf = NSMakeRect(100, 50, 1728, 1080);
    NSRect wide = re_initial_window_frame(3840, 2160, 2.0, 2, vf);
    re_assert_fits(wide, vf, 48, 48);
    assert(fabs((wide.size.width - 20.0) / (wide.size.height - re_chrome_h(2)) - 16.0 / 9.0) < 0.02);

    NSRect four = re_initial_window_frame(1600, 1200, 2.0, 0, vf);
    assert(four.size.width == 820.0 && four.size.height == 600.0 + re_chrome_h(0));
    assert(re_initial_window_frame(1600, 1200, 2.0, 2, vf).size.height == four.size.height + 2.0 * (RE_WAVE_H + RE_LANE_GAP));
    re_assert_fits(four, vf, 48, 48);

    NSRect tall = re_initial_window_frame(1080, 1920, 2.0, 2, vf);
    re_assert_fits(tall, vf, 48, 48);
    assert(tall.size.width == RE_PREF_MIN_W && tall.size.height == 1080.0 - 96.0);
    assert(re_initial_window_frame(2000, 100, 1.0, 0, vf).size.height == RE_MIN_H);

    NSRect small = NSMakeRect(0, 0, 1000, 640);
    NSRect s = re_initial_window_frame(3840, 2160, 1.0, 2, small);
    re_assert_fits(s, small, 24, 24);
    assert(s.size.width <= 952.0 && s.size.height <= 592.0);
    NSRect tiny = NSMakeRect(0, 0, 500, 400);
    NSRect t = re_initial_window_frame(1920, 1080, 1.0, 2, tiny);
    re_assert_fits(t, tiny, 24, 24);
    assert(NSEqualSizes(re_min_window_size(tiny), NSMakeSize(500, 400)));
    assert(re_default_window_frame(tiny).size.width == 500.0 && re_default_window_frame(vf).size.width == RE_WIN_W);

    NSRect bad[3] = { NSZeroRect, NSMakeRect(NAN, 0, 800, 600), NSMakeRect(0, 0, INFINITY, 600) };
    for (int i = 0; i < 3; i++) assert(NSEqualRects(re_initial_window_frame(1920, 1080, 2.0, 2, bad[i]), NSMakeRect(0, 0, RE_WIN_W, RE_WIN_H)));
    re_assert_fits(re_initial_window_frame(0, -5, NAN, 9, vf), vf, 48, 48);
    re_assert_fits(re_initial_window_frame(1920, 1080, NAN, -1, vf), vf, 48, 48);
}

static void re_assert_bars(const ReLayout *ly, const ReBars *b) {
    CGRect in = CGRectInset(ly->panel, RE_PAD, RE_PAD);
    CGRect all[RE_PLATE_COUNT + 1];
    memcpy(all, b->plate, sizeof(b->plate));
    all[RE_PLATE_COUNT] = b->exportBtn;
    for (int i = 0; i <= RE_PLATE_COUNT; i++) {
        if (CGRectIsEmpty(all[i])) { assert(i == RE_PLATE_STATUS); continue; }
        assert(all[i].size.height == RE_BAR_H && all[i].size.width >= RE_BAR_H);
        assert(CGRectContainsRect(in, all[i]) && !CGRectIntersectsRect(all[i], ly->preview) && !CGRectIntersectsRect(all[i], ly->timeline));
        for (int j = i + 1; j <= RE_PLATE_COUNT; j++) if (!CGRectIsEmpty(all[j])) assert(!CGRectIntersectsRect(all[i], all[j]));
    }
    CGRect h = b->plate[RE_PLATE_HISTORY];
    assert(h.size.width == 66.0 && fabs(CGRectGetMidX(h) - CGRectGetMidX(ly->panel)) <= 0.5);
    CGRect clear = CGRectInset(h, -15.99, 0);
    for (int i = RE_PLATE_TRASH; i < RE_PLATE_COUNT; i++)
        if (i != RE_PLATE_HISTORY && !CGRectIsEmpty(b->plate[i])) assert(!CGRectIntersectsRect(clear, b->plate[i]));
    // Only a name too long to fit is ever squeezed, and a long one collapses the labels around it first.
    if (b->compactCopy || b->compactControls) assert(b->plate[RE_PLATE_TITLE].size.width >= RE_TITLE_MIN_W);
}

static void test_v4_bar_layout(void) {
    @autoreleasepool {
        NSString *longName = re_display_name([@"" stringByPaddingToLength:220 withString:@"A very long recording name " startingAtIndex:0], @"mp4");
        NSString *longNote = [@"" stringByPaddingToLength:200 withString:@"Couldn't send the recording " startingAtIndex:0];
        assert([re_display_name(@"a", nil) isEqualToString:@"a.mp4"] && [re_display_name(@"a", @"mov") isEqualToString:@"a.mov"]);
        const CGFloat widths[4] = { 1024, 760, 580, 560 };
        double durs[3] = { 8.5, 3600.0, 360000.0 };
        for (int w = 0; w < 4; w++) for (int d = 0; d < 3; d++) for (int mode = 0; mode < 4; mode++) {
            ReState st; memset(&st, 0, sizeof(st));
            st.width = 1106; st.height = 812; st.durationSec = st.trimEndSec = durs[d]; st.zoom = st.rate = 1.0;
            st.hasMic = st.hasSys = (mode & 1) == 0; st.renaming = (mode & 2) != 0;
            ReLayout ly = re_compute_layout(CGRectMake(0, 0, widths[w], RE_MIN_H), &st);
            for (NSString *name in @[ @"a.mp4", @"Hex Recording 2026-12-30.mp4", longName ]) {
                ReBars b = re_layout_bars(&ly, &st, name, nil);
                re_assert_bars(&ly, &b);
                if (d < 2) assert(!CGRectIsEmpty(b.plate[RE_PLATE_STATUS]));
                assert(CGRectIsEmpty(b.audio) == !st.hasMic);
                assert(!(b.compactControls && !b.compactCopy) && !(b.showDims && b.compactCopy));
                ReBars n = re_layout_bars(&ly, &st, name, longNote);
                re_assert_bars(&ly, &n);
            }
            // Transport controls never touch, and every popover stays on the panel.
            st.playheadSec = durs[d]; st.rate = 0.25;
            RePal pal = re_palette(NO);
            ReHitList hits = { .count = 0 };
            re_draw_transport(NULL, &pal, &ly, &st, &hits);
            for (int i = 0; i < hits.count; i++) for (int j = i + 1; j < hits.count; j++)
                if (d < 2) assert(!CGRectIntersectsRect(hits.items[i].rect, hits.items[j].rect));
            ReBars b = re_layout_bars(&ly, &st, longName, nil);
            re_store_anchors(&b, &st);
            re_populate_resolutions(&st);
            for (int pop = RE_POP_AUDIO; pop <= RE_POP_TRASH; pop++) {
                st.openPop = pop; st.pops[0] = CGRectZero;
                re_draw_popover(NULL, &pal, &ly, &st, @[], @"", @"clip", NULL);
                assert(!CGRectIsEmpty(st.pops[0]) && CGRectContainsRect(ly.panel, st.pops[0]));
            }
            st.precision = YES;
            ReLayout pl = re_compute_layout(ly.panel, &st);
            assert(CGRectGetMaxY(pl.preview) <= pl.transport.origin.y && CGRectGetMaxY(pl.precision) <= pl.timeline.origin.y);
        }

        // Wide keeps every label; narrow gives them up in order.
        ReState st; memset(&st, 0, sizeof(st));
        st.width = 1106; st.height = 812; st.durationSec = st.trimEndSec = 8.59; st.hasMic = st.hasSys = YES;
        ReLayout ly = re_compute_layout(CGRectMake(0, 0, 1024, 679), &st);
        ReBars b = re_layout_bars(&ly, &st, @"Hex Recording 2026-12-30.mp4", nil);
        assert(b.showDims && !b.compactCopy && !b.compactControls && !b.shortStatus && !b.compactReset && !b.compactSend);
        assert(ly.preview.origin.y == 58.0 && ly.preview.origin.x == 10.0);
        assert(fabs(CGRectGetMidX(ly.videoRect) - 512.0) <= 0.5 && fabs(ly.videoRect.size.width / ly.videoRect.size.height - 1106.0 / 812.0) < 0.01);
        ly = re_compute_layout(CGRectMake(0, 0, 580, 620), &st);
        b = re_layout_bars(&ly, &st, longName, nil);
        assert(!b.showDims && b.compactCopy && b.compactControls && b.shortStatus && !b.compactSend);
        assert(CGRectEqualToRect(re_fit_video_rect(ly.preview, 0, 100), ly.preview));
    }
}

static void test_v4_live_view(void) {
    @autoreleasepool {
        HexRecEditorView *v = re_test_view();
        v->_forceDarkSet = YES; v->_forceDark = NO;
        v->_st.width = 1106; v->_st.height = 812;
        [v viewWillDraw];
        assert(CGRectEqualToRect(v.stageView.frame, v->_ly.videoRect) && v.stageView.layer.cornerRadius == RE_INNER_R);
        assert(v.platePanes->count == RE_PLATE_COUNT && v.popPanes->count == RE_PANE_COUNT);
        for (int i = 0; i < RE_PLATE_COUNT; i++) assert(CGRectEqualToRect(v.platePanes->glass[i].view.frame, v->_bars.plate[i]));

        re_mouse(v, NSEventTypeMouseMoved, re_mid(v->_bars.plate[RE_PLATE_CLOSE]));
        assert([v.toolTip isEqualToString:@"Close (Esc)"]);
        re_mouse(v, NSEventTypeMouseMoved, re_mid(v->_ly.videoRect));
        assert(v.toolTip == nil);
        assert([re_tooltip(RE_HIT_REDO) isEqualToString:@"Redo (⇧⌘Z)"] && re_tooltip(RE_HIT_HEADER_DRAG) == nil);

        // Anchors and the rename field are fresh before the first draw and through a resize.
        HexRecEditorView *fresh = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, 900, 600)];
        [fresh beginRename];
        assert([fresh.renameField.accessibilityLabel isEqualToString:@"Recording filename"]);
        assert(fresh->_st.renameRect.size.width > 100.0 && CGRectContainsRect(fresh->_st.renameRect, fresh.renameField.frame));
        assert(!CGRectIsEmpty(fresh->_st.layersBtnRect) && !CGRectIsEmpty(fresh->_st.sendBtnRect));
        [fresh setFrameSize:NSMakeSize(600, 560)];
        assert(CGRectContainsRect(fresh->_st.renameRect, fresh.renameField.frame));

        // Recreating the glass for a new appearance keeps the order, with fields on top.
        v->_st.openPop = RE_POP_SEND; [v openSendField];
        re_send_queue_clear();
        assert([v.sendField.accessibilityLabel isEqualToString:@"Search OpenCode sessions"]);
        assert(CGRectContainsRect(v->_st.sendSearchRect, v.sendField.frame));
        [v viewWillDraw];
        v->_forceDark = YES; [v viewDidChangeEffectiveAppearance]; [v viewWillDraw];
        assert(v.platePanes->dark && v.popPanes->dark);
        assert([v.subviews isEqualToArray:(@[ v.stageView, v.platePanes, v.overlayView, v.popPanes, v.sendField ])]);
        (void)re_render_view(v, YES);
        [v dismissSendField];
    }
}

static BOOL re_menu_ok(HexRecEditorView *v, SEL a) {
    NSMenuItem *it = [[NSMenuItem alloc] initWithTitle:@"" action:a keyEquivalent:@""];
    return [v validateMenuItem:it];
}
static void test_v4_chords_menu_scale(void) {
    @autoreleasepool {
        for (NSString *k in @[ @"z", @"c", @"w", @"e", @"s" ]) {
            assert(re_is_editor_chord(re_cmd_key(k, 0)) && !re_is_editor_chord(re_key_event(k, 8)));
            assert(!re_is_editor_chord(re_cmd_key(k, NSEventModifierFlagOption)));
        }
        assert(!re_is_editor_chord(re_cmd_key(@"v", 0)));

        HexRecEditorView *v = re_test_view();
        ReState *st = &v->_st;
        __block int closed = 0;
        v.onRequestClose = ^{ closed++; };
        st->renaming = YES;
        assert(![v handleKeyEvent:re_cmd_key(@"c", 0)] && ![v handleKeyEvent:re_cmd_key(@"w", 0)] && closed == 0);
        st->renaming = NO;
        assert([v handleKeyEvent:re_cmd_key(@"w", 0)] && closed == 1);
        assert([v handleKeyEvent:re_cmd_key(@"e", 0)] && st->openPop == RE_POP_EXPORT);
        assert([v handleKeyEvent:re_cmd_key(@"s", 0)] && st->openPop == RE_POP_NONE);

        assert(!re_menu_ok(v, @selector(undo:)) && !re_menu_ok(v, @selector(redo:)) && re_menu_ok(v, @selector(copy:)));
        st->hasFile = NO; assert(!re_menu_ok(v, @selector(copy:))); st->hasFile = YES;
        st->playheadSec = 2.0;
        assert([v handleKeyEvent:re_key_event(@"i", 34)] && re_menu_ok(v, @selector(undo:)));
        st->sending = YES; assert(!re_menu_ok(v, @selector(undo:)) && !re_menu_ok(v, @selector(copy:))); st->sending = NO;
        v.dragKind = RE_DRAG_TRIM_START;
        assert(!re_menu_ok(v, @selector(undo:)));
        st->playheadSec = 5.0;
        assert([v handleKeyEvent:re_key_event(@"i", 34)] && [v handleKeyEvent:re_key_event(@"o", 31)] && [v handleKeyEvent:re_key_event(@"r", 15)]);
        assert(st->trimStartSec == 2.0 && st->trimEndSec == 10.0);
        v.dragKind = RE_DRAG_NONE;
        [v undo:nil]; assert(st->trimStartSec == 0.0 && re_menu_ok(v, @selector(redo:)));
        [v redo:nil]; assert(st->trimStartSec == 2.0);

        // A step in the Export sheet only moves the track it changed.
        [v activateTag:RE_HIT_AUDIO_MIC_ROW];
        st->openPop = RE_POP_EXPORT; st->expMicOn = NO; st->expSysOn = NO;
        [v undoEdit]; assert(st->expMicOn && !st->expSysOn);
        st->openPop = RE_POP_NONE;

        // A drag whose mouse-up was lost is committed by the next mouse-down.
        [v plan];
        CGPoint h = CGPointMake(re_time_to_x(&v->_ly, st, 10.0), CGRectGetMidY(v->_ly.wellTracks));
        re_mouse(v, NSEventTypeLeftMouseDown, h);
        re_mouse(v, NSEventTypeLeftMouseDragged, CGPointMake(h.x - 100.0, h.y));
        re_mouse(v, NSEventTypeLeftMouseDown, re_mid(v->_ly.videoRect));
        assert(v.dragKind == RE_DRAG_NONE && !v->_dragSnapHeld && v->_undoCount == 2);

        assert(re_video_scale(1512, CGSizeMake(1512, 982), 2.0) == 1.0);
        assert(re_video_scale(3024, CGSizeMake(1512, 982), 1.0) == 2.0);
        assert(re_video_scale(1512, CGSizeZero, 2.0) == 2.0);
        assert(re_video_scale(100, CGSizeMake(1512, 982), 2.0) == 0.5 && re_video_scale(9000, CGSizeMake(100, 100), 2.0) == 8.0);
        assert(re_initial_window_frame(600, 400, 0.5, 0, NSMakeRect(0, 0, 2000, 1400)).size.width == 1220.0);
    }
}

static void test_v4_all(void) {
    test_v4_chords_menu_scale();
    test_v4_undo_redo();
    test_v4_drag_coalescing();
    test_v4_trash();
    test_v4_window_frame();
    test_v4_bar_layout();
    test_v4_live_view();
}

#endif // HEX_REC_EDITOR_V4_TESTS_H
