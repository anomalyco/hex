// Headless macOS unit tests for the Recording Editor's live "Send to OpenCode"
// session list, 5-row scrolling, event queue, and contact-sheet helper.
// Never opens a window, steals focus, or touches the network.
#import <assert.h>
#import <math.h>
#import <stdint.h>
#import <stdio.h>
#import <stdlib.h>
#import <string.h>
#import <ImageIO/ImageIO.h>

static uint64_t g_wake_count = 0;
void hex_mac_wake_ui(void) { g_wake_count++; }

#define HEX_PARITY_SNAPSHOT 1
#import "rec_editor_mac.m"

static NSEvent *re_mouse_event(NSEventType type, NSPoint pt) {
    return [NSEvent mouseEventWithType:type location:pt modifierFlags:0 timestamp:0
                          windowNumber:0 context:nil eventNumber:0 clickCount:1 pressure:1.0f];
}

static NSEvent *re_key_event(NSString *chars, unsigned short keyCode) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0 timestamp:0
                        windowNumber:0 context:nil characters:chars charactersIgnoringModifiers:chars
                          isARepeat:NO keyCode:keyCode];
}

static NSBitmapImageRep *re_render_view(NSView *v, BOOL dark) {
    NSSize sz = v.bounds.size;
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
    return rep;
}

static void re_write_png(CGImageRef img, NSString *path, double dpi) {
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

static void test_parse_and_filter_sessions(void) {
    @autoreleasepool {
        NSString *tsv =
            @"#meta\tscope=example.com\n"
            @"ses_1\tAlpha task\t/work/repos/hex\t0\t\n"
            @"ses_2\t\t/work/repos/design///\r\n"
            @"\tMissing id\t/work/skip\n"
            @"ses_3\tBeta fix\tC:\\code\\desktop\\\t1\tSite\n"
            @"ses_4\tRoot dir\t/\n";
        NSArray<NSDictionary<NSString *, NSString *> *> *rows = re_parse_sessions_tsv(tsv);
        assert(rows.count == 4);
        assert([rows[0][@"id"] isEqualToString:@"ses_1"]);
        assert([rows[0][@"name"] isEqualToString:@"Alpha task"]);
        assert([rows[0][@"folder"] isEqualToString:@"hex"]);
        assert([rows[1][@"id"] isEqualToString:@"ses_2"]);
        assert([rows[1][@"name"] isEqualToString:@"ses_2"]);
        assert([rows[1][@"folder"] isEqualToString:@"design"]);
        assert([rows[2][@"folder"] isEqualToString:@"desktop"]);
        assert([rows[3][@"folder"] isEqualToString:@""]);

        assert(re_filter_send_items(rows, @"", NO).count == 4);
        assert(re_filter_send_items(rows, @"   ", NO).count == 4);
        assert(re_filter_send_items(rows, @"ALPHA", NO).count == 1);
        assert(re_filter_send_items(rows, @"design", NO).count == 1);
        assert(re_filter_send_items(rows, @"task hex", NO).count == 1);
        assert(re_filter_send_items(rows, @"no-such-session", NO).count == 0);
        assert(re_filter_send_items(rows, @"no-such-session", YES).count == 4);

        // Enforce 500-session cap.
        NSMutableString *big = [NSMutableString string];
        for (int i = 0; i < RE_SEND_MAX_SESSIONS + 25; i++) {
            [big appendFormat:@"ses_%d\tTitle %d\t/work/p%d\t0\t\n", i, i, i];
        }
        assert(re_parse_sessions_tsv(big).count == RE_SEND_MAX_SESSIONS);
    }
}

static void test_empty_messages_and_scroll_math(void) {
    @autoreleasepool {
        assert([re_send_empty_message(RE_SEND_LOADING, @"") isEqualToString:@"Looking for sessions…"]);
        assert([re_send_empty_message(RE_SEND_LOADING, @"foo") isEqualToString:@"Looking for sessions…"]);
        assert([re_send_empty_message(RE_SEND_FAILED, @"") isEqualToString:@"Couldn't reach OpenCode"]);
        assert([re_send_empty_message(RE_SEND_READY, @"") isEqualToString:@"No OpenCode sessions"]);
        assert([re_send_empty_message(RE_SEND_READY, @"  ") isEqualToString:@"No OpenCode sessions"]);
        assert([re_send_empty_message(RE_SEND_READY, @"abc") isEqualToString:@"No sessions match"]);

        assert(fabs(re_send_max_scroll(0)) < 0.001);
        assert(fabs(re_send_max_scroll(5)) < 0.001);
        assert(fabs(re_send_max_scroll(8) - 3.0 * RE_SEND_ROW_H) < 0.001);
        assert(fabs(re_send_clamp_scroll(-10.0, 8)) < 0.001);
        assert(fabs(re_send_clamp_scroll(999.0, 8) - 3.0 * RE_SEND_ROW_H) < 0.001);
        assert(fabs(re_send_clamp_scroll(NAN, 8)) < 0.001);

        // Moving selection to row 5 scrolls down by 1 row; row 7 scrolls to bottom; row 0 returns to 0.
        assert(fabs(re_send_scroll_to_row(0.0, 4, 8)) < 0.001);
        assert(fabs(re_send_scroll_to_row(0.0, 5, 8) - 1.0 * RE_SEND_ROW_H) < 0.001);
        assert(fabs(re_send_scroll_to_row(0.0, 7, 8) - 3.0 * RE_SEND_ROW_H) < 0.001);
        assert(fabs(re_send_scroll_to_row(96.0, 1, 8) - 1.0 * RE_SEND_ROW_H) < 0.001);
        assert(fabs(re_send_scroll_to_row(96.0, 0, 8)) < 0.001);
    }
}

static void test_popover_anchor_and_scroll_hits(void) {
    @autoreleasepool {
        ReState st;
        memset(&st, 0, sizeof(st));
        st.width = 880;
        st.height = 462;
        st.openPop = RE_POP_SEND;
        ReLayout ly = re_compute_layout(CGRectMake(0, 0, 1024, 679), &st);
        RePal pal = re_palette(YES);
        ReBars bars = re_layout_bars(&ly, &st, @"clip.mp4", nil);
        re_store_anchors(&bars, &st);

        // Fixed height and anchor while loading, empty, and populated with >5 rows.
        ReHitList hits;
        hits.count = 0;
        st.sendState = RE_SEND_LOADING;
        re_draw_send_popover(NULL, &pal, &ly, &st, @[], @"", &hits);
        CGRect loadingRect = st.pops[0];
        assert(fabs(loadingRect.size.height - RE_SEND_H) < 0.001);

        NSMutableArray<NSDictionary<NSString *, NSString *> *> *rows = [NSMutableArray array];
        for (int i = 0; i < 30; i++) {
            [rows addObject:@{ @"id": [NSString stringWithFormat:@"ses_%d", i],
                               @"name": [NSString stringWithFormat:@"Session %d", i],
                               @"folder": @"hex" }];
        }
        st.sendState = RE_SEND_READY;
        st.sendScroll = 20.0 * RE_SEND_ROW_H;
        hits.count = 0;
        re_draw_send_popover(NULL, &pal, &ly, &st, rows, @"", &hits);
        assert(CGRectEqualToRect(loadingRect, st.pops[0]));

        // Row 20 is at the top of sendListRect; tag must not collide with RE_HIT_EXP_*.
        CGPoint topPt = CGPointMake(CGRectGetMidX(st.sendListRect), st.sendListRect.origin.y + 10.0);
        const ReHit *h0 = re_hit_test(&hits, topPt);
        assert(h0 && h0->tag == RE_HIT_SEND_ROW_BASE + 20);
        assert(h0->tag > RE_HIT_EXP_CONFIRM);

        // Search box above sendListRect must still hit RE_HIT_SEND_SEARCH when partially scrolled.
        st.sendScroll = 20.5 * RE_SEND_ROW_H;
        hits.count = 0;
        re_draw_send_popover(NULL, &pal, &ly, &st, rows, @"", &hits);
        CGPoint searchPt = CGPointMake(CGRectGetMidX(st.sendSearchRect), CGRectGetMidY(st.sendSearchRect));
        const ReHit *hs = re_hit_test(&hits, searchPt);
        assert(hs && hs->tag == RE_HIT_SEND_SEARCH);
        for (int i = 0; i < hits.count; i++) {
            if (hits.items[i].tag >= RE_HIT_SEND_ROW_BASE) {
                assert(CGRectContainsRect(CGRectInset(st.sendListRect, -0.01, -0.01), hits.items[i].rect));
            }
        }
    }
}

static void test_event_queue_and_poll(void) {
    @autoreleasepool {
        uint8_t buf[512];
        re_send_queue_clear();
        assert(hex_mac_rec_editor_poll(buf, sizeof(buf)) == 0);
        assert(hex_mac_rec_editor_poll(NULL, sizeof(buf)) == 0);

        // Delimiter injection rejected.
        assert(!re_send_queue_delivery(@"", 100, @"/tmp/a.mp4", @""));
        assert(!re_send_queue_delivery(@"ses_1\tbad", 100, @"/tmp/a.mp4", @""));
        assert(!re_send_queue_delivery(@"ses_1", 100, @"/tmp/a\nb.mp4", @""));
        assert(!re_send_queue_delivery(@"ses_1", 100, @"/tmp/a.mp4", @"/tmp/s\r.png"));

        re_send_queue_refresh();
        assert(re_send_queue_delivery(@"ses_42", 4500, @"/tmp/clip.mp4", @"/tmp/hex-rec-sheet-1.png"));
        uint64_t n1 = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *e1 = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n1 encoding:NSUTF8StringEncoding];
        assert([e1 isEqualToString:@"send\tses_42\t4500\t/tmp/clip.mp4\t/tmp/hex-rec-sheet-1.png"]);

        uint64_t n2 = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *e2 = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n2 encoding:NSUTF8StringEncoding];
        assert([e2 isEqualToString:@"refresh"]);
        assert(hex_mac_rec_editor_poll(buf, sizeof(buf)) == 0);

        // Undersized buffer returns 0 and clears the event instead of truncating or stalling.
        re_send_queue_refresh();
        assert(hex_mac_rec_editor_poll(buf, 3) == 0);
        assert(hex_mac_rec_editor_poll(buf, sizeof(buf)) == 0);

        re_send_queue_refresh();
        re_send_queue_clear();
        assert(hex_mac_rec_editor_poll(buf, sizeof(buf)) == 0);
    }
}

static void test_contact_sheet_and_offscreen_view(void) {
    @autoreleasepool {
        assert(re_write_contact_sheet_png(@[], 0.0, 1.0) == nil);
        CGImageRef logo = re_make_hex_logo_image();
        NSArray<HexReFilmFrame *> *frames = re_snap_frames(logo);
        if (logo) CGImageRelease(logo);
        NSString *sheet = re_write_contact_sheet_png(frames, 0.5, 3.5);
        assert(sheet.length > 0);
        NSData *png = [NSData dataWithContentsOfFile:sheet];
        assert(png.length > 8);
        const uint8_t *b = (const uint8_t *)png.bytes;
        assert(b[0] == 0x89 && b[1] == 'P' && b[2] == 'N' && b[3] == 'G');
        re_send_remove_file(sheet);

        // Offscreen view: starts with no stubbed Finder/QuickTime rows, applies sessions & status,
        // and enqueues unedited delivery without creating a window.
        re_send_queue_clear();
        HexRecEditorView *v = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, 1024, 679)];
        assert(v.sendItems.count == 0);
        [v applySendSessions:re_parse_sessions_tsv(@"ses_a\tAlpha\t/work/hex\t0\t\n") state:RE_SEND_READY];
        assert(v->_st.sendState == RE_SEND_READY && v.sendItems.count == 1);

        v.filePath = @"/tmp/sample-clip.mp4";
        v->_st.durationSec = 2.5;
        v->_st.trimStartSec = 0.0;
        v->_st.trimEndSec = 2.5;
        [v runSendAction:@"ses_a"];
        assert(v->_st.sending == YES);
        assert([v.statusNote isEqualToString:@"Sending…"]);

        uint8_t buf[512];
        uint64_t n = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *ev = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n encoding:NSUTF8StringEncoding];
        assert([ev isEqualToString:@"send\tses_a\t2500\t/tmp/sample-clip.mp4\t"]);

        [v applySendStatus:RE_SEND_STATUS_SENT message:@"Sent to Alpha"];
        assert(v->_st.sending == NO);
        assert([v.statusNote isEqualToString:@"Sent to Alpha"]);

        [v applySendStatus:RE_SEND_STATUS_FAILED message:@"Couldn't reach OpenCode"];
        assert(v->_st.sending == NO);
        assert([v.statusNote isEqualToString:@"Couldn't reach OpenCode"]);

        // Parity snapshot fixture keeps its 5 send_to rows in RE_SEND_READY state.
        HexRecEditorView *snap = (HexRecEditorView *)hex_snap_rec_editor(@"send_to", YES);
        assert(snap->_st.openPop == RE_POP_SEND);
        assert(snap->_st.sendState == RE_SEND_READY);
        assert(snap.sendItems.count == 5);

        // Safe no-ops when closed.
        hex_mac_rec_editor_set_sessions(RE_SEND_READY, (const uint8_t *)"ses_x\tX\t/x\n", 11);
        hex_mac_rec_editor_set_send_status(RE_SEND_STATUS_SENT, (const uint8_t *)"Sent", 4);
    }
}

static void test_delivery_auto_close_state(void) {
    @autoreleasepool {
        assert(!re_close_gen_matches(0, 0, 0));
        assert(!re_close_gen_matches(1, 2, 1));
        assert(!re_close_gen_matches(1, 1, 2));
        assert(re_close_gen_matches(1, 1, 1));
        assert(!re_close_gen_matches(1, 2, 2));

        HexRecEditorView *v = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, 1024, 679)];
        v.openGen = 7;
        __block int delivered = 0;
        v.onDelivered = ^{ delivered++; };
        [v applySendStatus:RE_SEND_STATUS_SENDING message:@"Sending…"];
        assert(v.pendingCloseGen == 0 && delivered == 0);
        [v applySendStatus:RE_SEND_STATUS_FAILED message:@"Couldn't reach OpenCode"];
        assert(v.pendingCloseGen == 0 && delivered == 0);
        [v applySendStatus:RE_SEND_STATUS_SENT message:@"Sent to Alpha"];
        assert(v.pendingCloseGen == 7 && delivered == 0);
        // Opening a new recording bumps the live generation; the old pending close must not match.
        assert(!re_close_gen_matches(v.pendingCloseGen, 8, v.openGen));
    }
}

static void test_export_defaults_and_helpers(void) {
    @autoreleasepool {
        assert(hex_mac_rec_editor_set_export_defaults(0, NULL, 0) == 1);
        assert(re_export_default_size_cap() == 0 && [re_export_default_folder() isEqualToString:@""]);

        ReState st;
        memset(&st, 0, sizeof(st));
        st.width = 1920; st.height = 1080; re_populate_resolutions(&st);
        assert(st.resCount == 4);
        assert(re_pick_default_res_idx(&st, 1080) == 1);
        assert(re_pick_default_res_idx(&st, 720) == 2);
        assert(re_pick_default_res_idx(&st, 0) == 0);
        assert(re_pick_default_res_idx(&st, 999) == 0);
        memset(&st, 0, sizeof(st));
        st.width = 1000; st.height = 500; re_populate_resolutions(&st);
        assert(st.resCount == 3);
        assert(re_pick_default_res_idx(&st, 1080) == 0);
        assert(re_pick_default_res_idx(&st, 720) == 1);
        memset(&st, 0, sizeof(st));
        st.width = 640; st.height = 360; re_populate_resolutions(&st);
        assert(st.resCount == 2);
        assert(re_pick_default_res_idx(&st, 720) == 0);

        assert(re_pref_size_cap(1080) == 1080 && re_pref_size_cap(720) == 720);
        assert(re_pref_size_cap(480) == 0 && re_pref_size_cap(0) == 0 && re_pref_size_cap(999) == 0);

        assert(hex_mac_rec_editor_set_export_defaults(999, (const uint8_t *)"/tmp/x", 6) == 0);
        assert(hex_mac_rec_editor_set_export_defaults(1080, NULL, 4) == 0);
        assert(hex_mac_rec_editor_set_export_defaults(1080, (const uint8_t *)"/tmp/a\0b", 8) == 0);
        assert(hex_mac_rec_editor_set_export_defaults(1080, (const uint8_t *)"/tmp/out", RE_PATH_MAX) == 0);
        const uint8_t bad[] = { 0xff, 0xfe };
        assert(hex_mac_rec_editor_set_export_defaults(1080, bad, 2) == 0);
        assert(re_export_default_size_cap() == 0 && [re_export_default_folder() isEqualToString:@""]);

        assert(hex_mac_rec_editor_set_export_defaults(1080, (const uint8_t *)"/tmp/out", 8) == 1);
        assert(re_export_default_size_cap() == 1080 && [re_export_default_folder() isEqualToString:@"/tmp/out"]);
        assert(hex_mac_rec_editor_set_export_defaults(720, (const uint8_t *)"", 0) == 1);
        assert(re_export_default_size_cap() == 720 && [re_export_default_folder() isEqualToString:@""]);

        // New views pick up the configured resolution and the poster layer applies/clears cleanly.
        assert(hex_mac_rec_editor_set_export_defaults(720, (const uint8_t *)"/tmp/out", 8) == 1);
        HexRecEditorView *v = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, 1024, 679)];
        assert(v->_st.resCount >= 2 && v->_st.resLongEdges[1] == 720 && v->_st.expResIdx == 1);
        CGImageRef img = re_make_synthetic_frame(0, 64, 36, NULL);
        assert(img != NULL);
        [v applyPosterLayerCGImage:img];
        assert(!v.posterLayer.hidden && v.posterLayer.contents != nil && v->_posterLayerImg == img);
        [v clearPosterLayer];
        assert(v.posterLayer.hidden && v.posterLayer.contents == nil && v->_posterLayerImg == NULL);
        [v applyPosterLayerCGImage:img];
        [v teardownMedia];
        assert(v.posterLayer.hidden && v.posterLayer.contents == nil && v->_posterLayerImg == NULL);
        CGImageRelease(img);
        assert(hex_mac_rec_editor_set_export_defaults(0, NULL, 0) == 1);
    }
}

static void test_export_pref_queue_and_resolve_dir(void) {
    @autoreleasepool {
        uint8_t buf[512];
        re_send_queue_clear();
        assert(!re_send_queue_export_pref(1080, @"/tmp/a\tb"));
        assert(!re_send_queue_export_pref(1080, @"/tmp/a\nb"));
        assert(re_send_queue_export_pref(1080, @"/tmp/hex-export"));
        uint64_t n = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *ev = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n encoding:NSUTF8StringEncoding];
        assert([ev isEqualToString:@"pref\t1080\t/tmp/hex-export"]);

        re_send_queue_refresh();
        assert(re_send_queue_delivery(@"ses_9", 10, @"/tmp/a.mp4", @""));
        assert(re_send_queue_export_pref(720, @""));
        uint64_t n1 = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *e1 = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n1 encoding:NSUTF8StringEncoding];
        assert([e1 isEqualToString:@"send\tses_9\t10\t/tmp/a.mp4\t"]);
        uint64_t n2 = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *e2 = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n2 encoding:NSUTF8StringEncoding];
        assert([e2 isEqualToString:@"pref\t720\t"]);
        uint64_t n3 = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *e3 = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n3 encoding:NSUTF8StringEncoding];
        assert([e3 isEqualToString:@"refresh"]);
        assert(hex_mac_rec_editor_poll(buf, sizeof(buf)) == 0);

        NSString *tmp = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"hex-re-dir-%@", NSUUID.UUID.UUIDString]];
        assert([[NSFileManager defaultManager] createDirectoryAtPath:tmp withIntermediateDirectories:YES attributes:nil error:nil]);
        NSString *file = [tmp stringByAppendingPathComponent:@"clip.mp4"];
        assert([re_resolve_export_dir(tmp, file) isEqualToString:tmp]);
        assert([re_resolve_export_dir([NSString stringWithFormat:@"  %@  ", tmp], file) isEqualToString:tmp]);
        assert([re_resolve_export_dir(@"/no/such/export/dir-xyz", file) isEqualToString:tmp]);
        assert([re_resolve_export_dir(tmp, @"") isEqualToString:tmp]);
        assert([re_resolve_export_dir(@"", file) isEqualToString:tmp]);
        assert([re_resolve_export_dir(@"", @"") isEqualToString:@""]);
        assert([[NSFileManager defaultManager] createFileAtPath:file contents:[NSData data] attributes:nil]);
        NSString *nested = [tmp stringByAppendingPathComponent:@"nested/out.mp4"];
        assert([re_resolve_export_dir(file, nested) isEqualToString:[nested stringByDeletingLastPathComponent]]);
        [[NSFileManager defaultManager] removeItemAtPath:tmp error:nil];
    }
}

static void test_layers_v1_v2_sidecar_and_popover(void) {
    @autoreleasepool {
        // v1 sidecar (no strokes, no camera_spans) parses cleanly.
        NSString *v1 = @"{\"version\":1,\"width\":800,\"height\":600,\"camera\":false,\"drawing\":false,"
                       @"\"clicks\":true,\"shortcuts\":false,\"events\":[]}";
        NSArray<HexReLayerEvent *> *ev = nil;
        NSArray<HexReStroke *> *strokes = nil;
        NSArray<HexReCamSpan *> *spans = nil;
        BOOL mir = YES;
        CGSize ref = CGSizeZero;
        ReLayerMask m1 = re_parse_layers_sidecar_data_ex([v1 dataUsingEncoding:NSUTF8StringEncoding],
                                                         &ev, &strokes, &spans, &mir, &ref);
        assert(m1.hasSidecar && !m1.capCam && !m1.capDraw && m1.capClicks && !m1.capKeys);
        assert(strokes.count == 0 && spans.count == 0 && !mir);

        // v2 sidecar with strokes + camera_spans (+ invalid entries skipped, rect clamped).
        NSString *v2 =
            @"{\"version\":2,\"width\":1000,\"height\":500,\"camera\":true,\"camera_mirrored\":true,"
            @"\"camera_file\":\"../../etc/passwd\","
            @"\"drawing\":true,\"clicks\":false,\"shortcuts\":false,\"events\":[],"
            @"\"strokes\":["
            @"{\"start_ms\":100,\"lift_ms\":300,\"end_ms\":900,\"fade_ms\":200,\"color\":\"#00AAFF\","
            @"\"width\":5.0,\"tool\":\"ink\",\"points\":[[10,20,0],[30,40,50]]},"
            @"{\"start_ms\":500,\"end_ms\":400,\"points\":[[1,2]]}"
            @"],\"camera_spans\":["
            @"{\"start_ms\":0,\"end_ms\":2000,\"cam_start_ms\":0,\"shape\":2,"
            @"\"rect\":{\"x\":0.9,\"y\":-0.1,\"w\":0.2,\"h\":0.3}},"
            @"{\"start_ms\":1000,\"end_ms\":1000,\"rect\":{\"x\":0,\"y\":0,\"w\":0.2,\"h\":0.2}}"
            @"]}";
        NSString *dir = [NSTemporaryDirectory() stringByAppendingPathComponent:
                         [NSString stringWithFormat:@"hex-re-lay-%@", NSUUID.UUID.UUIDString]];
        assert([[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil]);
        NSString *vid = [dir stringByAppendingPathComponent:@"clip.mp4"];
        assert([[@"mp4" dataUsingEncoding:NSUTF8StringEncoding] writeToFile:vid atomically:YES]);
        assert([[v2 dataUsingEncoding:NSUTF8StringEncoding] writeToFile:re_layers_sidecar_path(vid) atomically:YES]);

        // Missing .hex-camera.mp4 -> capCam forced NO (and JSON camera_file ignored).
        NSString *camPath = nil;
        ReLayerMask mMiss = re_load_layers_sidecar_full(vid, &ev, &strokes, &spans, &camPath, &mir, &ref);
        assert(mMiss.hasSidecar && !mMiss.capCam && !mMiss.visCam && mMiss.capDraw && mMiss.visDraw);
        assert(camPath.length == 0 && spans.count == 0 && strokes.count == 1);
        assert(fabs(strokes[0].b - 1.0) < 0.01 && strokes[0].pointCount == 2);

        // Draw-only re_has_export_layers.
        assert(re_has_export_layers(@[], strokes, @[], mMiss, 0.0, 1.0));
        assert(!re_has_export_layers(@[], strokes, @[], mMiss, 1.0, 2.0));
        ReLayerMask drawOff = mMiss; drawOff.visDraw = NO;
        assert(!re_has_export_layers(@[], strokes, @[], drawOff, 0.0, 1.0));

        // Symlink .hex-camera.mp4 is rejected; regular non-empty file enables capCam.
        NSString *realCam = [dir stringByAppendingPathComponent:@"real.bin"];
        assert([[@"camdata" dataUsingEncoding:NSUTF8StringEncoding] writeToFile:realCam atomically:YES]);
        NSString *expectedCam = re_camera_sidecar_path(vid);
        assert(symlink(realCam.fileSystemRepresentation, expectedCam.fileSystemRepresentation) == 0);
        ReLayerMask mSym = re_load_layers_sidecar_full(vid, &ev, &strokes, &spans, &camPath, &mir, &ref);
        assert(!mSym.capCam);
        assert(unlink(expectedCam.fileSystemRepresentation) == 0);
        assert([[@"camdata" dataUsingEncoding:NSUTF8StringEncoding] writeToFile:expectedCam atomically:YES]);
        ReLayerMask mOk = re_load_layers_sidecar_full(vid, &ev, &strokes, &spans, &camPath, &mir, &ref);
        assert(mOk.capCam && mOk.visCam && mir && [camPath isEqualToString:expectedCam]);
        assert(spans.count == 1 && spans[0].shape == 2);
        assert(fabs(spans[0].rect.origin.x - 0.8) < 1e-6 && fabs(spans[0].rect.origin.y - 0.0) < 1e-6);

        // Cam-only re_has_export_layers.
        ReLayerMask camOnly = mOk; camOnly.visDraw = NO;
        assert(re_has_export_layers(@[], strokes, spans, camOnly, 1.2, 2.0));
        assert(!re_has_export_layers(@[], strokes, spans, camOnly, 2.5, 3.0));
        camOnly.visCam = NO;
        assert(!re_has_export_layers(@[], strokes, spans, camOnly, 0.0, 2.0));

        // Rename moves video + both sidecars; collision on camera sidecar aborts cleanly.
        NSString *dst = [dir stringByAppendingPathComponent:@"renamed.mp4"];
        assert([[@"block" dataUsingEncoding:NSUTF8StringEncoding] writeToFile:re_camera_sidecar_path(dst) atomically:YES]);
        BOOL exists = NO;
        assert(!re_rename_recording_with_sidecars(vid, dst, &exists) && exists);
        assert(re_is_regular_file(vid) && re_is_regular_file(expectedCam));
        assert(unlink(re_camera_sidecar_path(dst).fileSystemRepresentation) == 0);
        assert(re_rename_recording_with_sidecars(vid, dst, &exists) && !exists);
        assert(!re_path_exists_lstat(vid) && !re_path_exists_lstat(re_layers_sidecar_path(vid)) && !re_path_exists_lstat(expectedCam));
        assert(re_is_regular_file(dst) && re_is_regular_file(re_layers_sidecar_path(dst)) && re_is_regular_file(re_camera_sidecar_path(dst)));

        // Remove sidecars leaves parent video intact.
        re_remove_recording_sidecars(dst);
        assert(re_is_regular_file(dst) && !re_path_exists_lstat(re_layers_sidecar_path(dst)) && !re_path_exists_lstat(re_camera_sidecar_path(dst)));

        // Layers popover hit-testing & toggleability for Camera and Drawing.
        HexRecEditorView *v = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, 1024, 679)];
        v->_st.openPop = RE_POP_LAYERS;
        v->_st.layers = mOk;
        ReLayout ly = re_compute_layout(v.bounds, &v->_st);
        RePal pal = re_palette(YES);
        ReHitList hits; hits.count = 0;
        re_draw_layers_popover(NULL, &pal, &ly, &v->_st, &hits);
        int enabledMask = 0;
        for (int i = 0; i < hits.count; i++) {
            int t = hits.items[i].tag;
            if (t >= RE_HIT_LAYER_BASE && t < RE_HIT_LAYER_BASE + 4 && hits.items[i].enabled) {
                enabledMask |= (1 << (t - RE_HIT_LAYER_BASE));
            }
        }
        assert(enabledMask == 0x3); // Camera (0) and Drawing (1) enabled; Clicks/Keys disabled
        [v activateTag:RE_HIT_LAYER_BASE + 0];
        [v activateTag:RE_HIT_LAYER_BASE + 1];
        [v activateTag:RE_HIT_LAYER_BASE + 2]; // disabled -> ignored
        assert(!v->_st.layers.visCam && !v->_st.layers.visDraw && !v->_st.layers.visClicks);
        [v activateTag:RE_HIT_LAYER_BASE + 0];
        assert(v->_st.layers.visCam);

        [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
    }
}

static void test_fmt_clock_and_rate(void) {
    @autoreleasepool {
        assert([re_fmt_clock(8.596) isEqualToString:@"0:08.60"]);
        assert([re_fmt_clock(8.594) isEqualToString:@"0:08.59"]);
        assert([re_fmt_clock(59.996) isEqualToString:@"1:00.00"]);
        assert([re_fmt_clock(0.0) isEqualToString:@"0:00.00"]);
        assert([re_fmt_clock(-1.0) isEqualToString:@"0:00.00"]);
        assert([re_fmt_rate(0.25) isEqualToString:@"0.25×"]);
        assert([re_fmt_rate(0.5) isEqualToString:@"0.5×"]);
        assert([re_fmt_rate(1.0) isEqualToString:@"1×"]);
        assert([re_fmt_rate(1.5) isEqualToString:@"1.5×"]);
    }
}

static void test_renamed_and_exported_events(void) {
    @autoreleasepool {
        uint8_t buf[512];
        uint64_t n = 0;
        re_send_queue_clear();

        // Reject empty paths and delimiter injection in either path.
        assert(!re_send_queue_renamed(@"", @"/tmp/b.mp4"));
        assert(!re_send_queue_renamed(@"/tmp/a.mp4", @""));
        assert(!re_send_queue_renamed(@"/tmp/a\tb.mp4", @"/tmp/c.mp4"));
        assert(!re_send_queue_renamed(@"/tmp/a.mp4", @"/tmp/c\nd.mp4"));
        assert(!re_send_queue_renamed(@"/tmp/a.mp4", @"/tmp/c\rd.mp4"));
        assert(!re_send_queue_exported(@""));
        assert(!re_send_queue_exported(@"/tmp/a\tb.mp4"));
        assert(!re_send_queue_exported(@"/tmp/a\nb.mp4"));
        assert(hex_mac_rec_editor_poll(buf, sizeof(buf)) == 0);

        assert(re_send_queue_renamed(@"/tmp/a.mp4", @"/tmp/b.mp4"));
        n = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *r = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n encoding:NSUTF8StringEncoding];
        assert([r isEqualToString:@"renamed\t/tmp/a.mp4\t/tmp/b.mp4"]);

        assert(re_send_queue_exported(@"/tmp/out.mp4"));
        n = hex_mac_rec_editor_poll(buf, sizeof(buf));
        NSString *ex = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n encoding:NSUTF8StringEncoding];
        assert([ex isEqualToString:@"exported\t/tmp/out.mp4"]);

        // Poll order: send, pref, refresh, renamed, exported.
        re_send_queue_refresh();
        assert(re_send_queue_exported(@"/tmp/out2.mp4"));
        assert(re_send_queue_renamed(@"/tmp/x.mp4", @"/tmp/y.mp4"));
        assert(re_send_queue_export_pref(1080, @"/tmp/dir"));
        assert(re_send_queue_delivery(@"ses_7", 2500, @"/tmp/clip.mp4", @""));
        const char *expect[5] = {
            "send\tses_7\t2500\t/tmp/clip.mp4\t",
            "pref\t1080\t/tmp/dir",
            "refresh",
            "renamed\t/tmp/x.mp4\t/tmp/y.mp4",
            "exported\t/tmp/out2.mp4",
        };
        for (int i = 0; i < 5; i++) {
            n = hex_mac_rec_editor_poll(buf, sizeof(buf));
            NSString *e = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n encoding:NSUTF8StringEncoding];
            assert([e isEqualToString:[NSString stringWithUTF8String:expect[i]]]);
        }
        assert(hex_mac_rec_editor_poll(buf, sizeof(buf)) == 0);

        re_send_queue_renamed(@"/tmp/a.mp4", @"/tmp/b.mp4");
        re_send_queue_exported(@"/tmp/c.mp4");
        re_send_queue_clear();
        assert(hex_mac_rec_editor_poll(buf, sizeof(buf)) == 0);
    }
}

static void test_popover_self_toggle_and_speed(void) {
    @autoreleasepool {
        HexRecEditorView *v = (HexRecEditorView *)hex_snap_rec_editor(@"default", NO);
        assert(v != nil && v.window == nil);
        (void)re_render_view(v, NO);

        const int pops[4] = { RE_POP_AUDIO, RE_POP_LAYERS, RE_POP_SHORTCUTS, RE_POP_SEND };
        const int tags[4] = { RE_HIT_AUDIO, RE_HIT_LAYERS, RE_HIT_SHORTCUTS, RE_HIT_SEND };
        for (int i = 0; i < 4; i++) {
            v->_st.openPop = pops[i];
            (void)re_render_view(v, NO);
            CGRect tr = CGRectZero;
            for (int j = 0; j < v->_hits.count; j++) {
                if (v->_hits.items[j].tag == tags[i]) { tr = v->_hits.items[j].rect; break; }
            }
            assert(!CGRectIsEmpty(tr));
            NSPoint mid = NSMakePoint(CGRectGetMidX(tr), CGRectGetMidY(tr));
            const ReHit *h = re_hit_test(&v->_hits, mid);
            assert(h && h->tag == tags[i]);
            NSPoint wpt = [v convertPoint:mid toView:nil];
            [v mouseDown:re_mouse_event(NSEventTypeLeftMouseDown, wpt)];
            assert(v->_st.openPop == RE_POP_NONE);
            [v mouseUp:re_mouse_event(NSEventTypeLeftMouseUp, wpt)];
            assert(v->_st.openPop == RE_POP_NONE);
        }

        // '?' toggles shortcuts closed when open.
        v->_st.openPop = RE_POP_SHORTCUTS;
        assert([v handleKeyEvent:re_key_event(@"?", 44)] == YES);
        assert(v->_st.openPop == RE_POP_NONE);

        // Speed cycles through all five steps including 0.25x.
        const double cycle[6] = { 0.5, 1.0, 1.5, 2.0, 0.25, 0.5 };
        v->_st.rate = 0.25;
        for (int i = 0; i < 6; i++) {
            [v activateTag:RE_HIT_SPEED];
            assert(fabs(v->_st.rate - cycle[i]) < 1e-6);
        }
        v->_st.rate = 2.0;
        [v activateTag:RE_HIT_SPEED];
        assert(fabs(v->_st.rate - 0.25) < 1e-6);
        assert([re_fmt_rate(v->_st.rate) isEqualToString:@"0.25×"]);
    }
}

static void test_slider_drag_edges(void) {
    @autoreleasepool {
        CGRect r = CGRectMake(100.0, 40.0, 206.0, 20.0);
        assert(fabs(hg_slider_x(r, 0.0, 14.0) - (r.origin.x + 7.0)) < 1e-6);
        assert(fabs(hg_slider_x(r, 1.0, 14.0) - (CGRectGetMaxX(r) - 7.0)) < 1e-6);
        assert(fabs(re_slider_fraction(r, hg_slider_x(r, 0.0, 14.0))) < 1e-6);
        assert(fabs(re_slider_fraction(r, hg_slider_x(r, 1.0, 14.0)) - 1.0) < 1e-6);
        assert(fabs(re_slider_fraction(r, hg_slider_x(r, 0.5, 14.0)) - 0.5) < 1e-6);
        assert(fabs(re_slider_fraction(r, r.origin.x)) < 1e-6);
        assert(fabs(re_slider_fraction(r, CGRectGetMaxX(r)) - 1.0) < 1e-6);

        HexRecEditorView *v = (HexRecEditorView *)hex_snap_rec_editor(@"default", NO);
        v->_st.zoomSliderRect = r;
        v.dragKind = RE_DRAG_ZOOM;
        [v dragSliderAt:hg_slider_x(r, 0.0, 14.0)];
        assert(fabs(v->_st.zoom - 1.0) < 1e-6);
        [v dragSliderAt:hg_slider_x(r, 1.0, 14.0)];
        assert(fabs(v->_st.zoom - RE_MAX_ZOOM) < 1e-6);

        v->_st.audioMicSliderRect = r;
        v.dragKind = RE_DRAG_MIC;
        v->_st.micOn = YES;
        [v dragSliderAt:hg_slider_x(r, 0.0, 14.0)];
        assert(v->_st.micPct == 0);
        [v dragSliderAt:hg_slider_x(r, 1.0, 14.0)];
        assert(v->_st.micPct == 100);

        v->_st.audioSysSliderRect = r;
        v.dragKind = RE_DRAG_SYS;
        v->_st.sysOn = YES;
        [v dragSliderAt:hg_slider_x(r, 0.0, 14.0)];
        assert(v->_st.sysPct == 0);
        [v dragSliderAt:hg_slider_x(r, 1.0, 14.0)];
        assert(v->_st.sysPct == 100);
    }
}

static void test_export_lock(void) {
    @autoreleasepool {
        HexRecEditorView *v = (HexRecEditorView *)hex_snap_rec_editor(@"default", NO);
        v->_st.trimStartSec = 0.5;
        v->_st.trimEndSec = 3.0;
        v->_st.playheadSec = 1.5;
        v->_st.micOn = NO;
        v->_st.micPct = 40;
        v->_st.sysOn = NO;
        v->_st.sysPct = 30;
        v->_st.layers.visCam = NO;
        v->_st.layers.visDraw = NO;
        v->_st.exporting = YES;

        [v resetEdits];
        assert(fabs(v->_st.trimStartSec - 0.5) < 1e-6 && fabs(v->_st.trimEndSec - 3.0) < 1e-6);
        assert(v->_st.micOn == NO && v->_st.micPct == 40 && v->_st.sysOn == NO && v->_st.sysPct == 30);
        assert(v->_st.layers.visCam == NO && v->_st.layers.visDraw == NO);

        [v activateTag:RE_HIT_RESET];
        assert(fabs(v->_st.trimStartSec - 0.5) < 1e-6 && v->_st.micPct == 40);

        assert([v handleKeyEvent:re_key_event(@"i", 34)] == NO);
        assert(fabs(v->_st.trimStartSec - 0.5) < 1e-6 && fabs(v->_st.playheadSec - 1.5) < 1e-6);
        assert([v handleKeyEvent:re_key_event(@"o", 31)] == NO);
        assert(fabs(v->_st.trimEndSec - 3.0) < 1e-6);
        assert([v handleKeyEvent:re_key_event(@"r", 15)] == NO);
        assert(v->_st.micPct == 40 && v->_st.micOn == NO);

        // beginRename is blocked only by exporting on a non-snapshot view.
        HexRecEditorView *live = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, 1024, 679)];
        live.stem = @"Before";
        live->_st.exporting = YES;
        [live beginRename];
        assert(live->_st.renaming == NO && live.renameField == nil && [live.stem isEqualToString:@"Before"]);
        [live activateTag:RE_HIT_FILENAME];
        assert(live->_st.renaming == NO && live.renameField == nil);
    }
}

static void test_snapshot_scenes(void) {
    NSArray<NSString *> *scenes = @[
        @"default", @"trimmed", @"trimmed_hover", @"precision", @"audio",
        @"layers", @"baked_only", @"shortcuts", @"export", @"send_to", @"narrow",
        @"trash", @"four_three", @"portrait",
    ];
    const char *envDir = getenv("HEX_REC_SNAP_DIR");
    NSString *outDir = (envDir && envDir[0]) ? [NSString stringWithUTF8String:envDir] : nil;
    if (outDir.length) {
        NSError *err = nil;
        assert([[NSFileManager defaultManager] createDirectoryAtPath:outDir withIntermediateDirectories:YES attributes:nil error:&err]);
    }
    for (NSString *scene in scenes) {
        for (int di = 0; di < 2; di++) {
            @autoreleasepool {
                BOOL dark = (di == 0);
                NSView *v = hex_snap_rec_editor(scene, dark);
                assert(v != nil && v.window == nil);
                NSSize sz = v.bounds.size;
                assert(sz.width > 0.0 && sz.height > 0.0);
                NSInteger pw = (NSInteger)llround(sz.width * 2.0);
                NSInteger ph = (NSInteger)llround(sz.height * 2.0);
                NSBitmapImageRep *rep = re_render_view(v, dark);
                assert(rep.pixelsWide == pw && rep.pixelsHigh == ph && rep.CGImage != NULL);
                if (outDir.length) {
                    NSString *name = [NSString stringWithFormat:@"%@-%@.png", scene, dark ? @"dark" : @"light"];
                    re_write_png(rep.CGImage, [outDir stringByAppendingPathComponent:name], 144.0);
                }
            }
        }
    }

    // Failed waveform extraction: nil peaks still draw the quiet baseline without crashing.
    @autoreleasepool {
        HexRecEditorView *v = (HexRecEditorView *)hex_snap_rec_editor(@"default", YES);
        v.micPeaks = nil;
        v.sysPeaks = nil;
        NSBitmapImageRep *rep = re_render_view(v, YES);
        assert(rep != nil && rep.CGImage != NULL);
    }
}

#include "rec_editor_v4_tests.h"

int main(void) {
    @autoreleasepool {
        test_parse_and_filter_sessions();
        test_empty_messages_and_scroll_math();
        test_popover_anchor_and_scroll_hits();
        test_event_queue_and_poll();
        test_contact_sheet_and_offscreen_view();
        test_delivery_auto_close_state();
        test_export_defaults_and_helpers();
        test_export_pref_queue_and_resolve_dir();
        test_layers_v1_v2_sidecar_and_popover();
        test_fmt_clock_and_rate();
        test_renamed_and_exported_events();
        test_popover_self_toggle_and_speed();
        test_slider_drag_edges();
        test_export_lock();
        test_v4_all();
        test_snapshot_scenes();
        printf("ok: rec_editor_tests\n");
    }
    return 0;
}
