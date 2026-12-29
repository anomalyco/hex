// Headless macOS unit tests for the Recording Editor's live "Send to OpenCode"
// session list, 5-row scrolling, event queue, and contact-sheet helper.
// Never opens a window, steals focus, or touches the network.
#import <assert.h>
#import <math.h>
#import <stdint.h>
#import <stdio.h>
#import <string.h>

static uint64_t g_wake_count = 0;
void hex_mac_wake_ui(void) { g_wake_count++; }

#define HEX_PARITY_SNAPSHOT 1
#import "rec_editor_mac.m"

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
        re_draw_footer(NULL, &pal, &ly, &st, nil, NULL);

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

int main(void) {
    @autoreleasepool {
        test_parse_and_filter_sessions();
        test_empty_messages_and_scroll_math();
        test_popover_anchor_and_scroll_hits();
        test_event_queue_and_poll();
        test_contact_sheet_and_offscreen_view();
        test_delivery_auto_close_state();
        printf("ok: rec_editor_tests\n");
    }
    return 0;
}
