// Unit tests for pause-safe timeline math, SCK editable-layer window exclusion,
// camera span normalization/coalescing, and v2 .hex-layers.json round-trip (#4247, #4260).
// Included by screen_rec_tests.m.

static void test_pause_safe_timeline_math(void) {
    HexFxTimeline tl;
    hex_fx_tl_clear(&tl);
    uint64_t ms = 999u;
    assert(!hex_fx_tl_map_ms(&tl, 100.0, &ms));
    assert(hex_fx_tl_current_ms(&tl, 100.0) == 0u);

    // Start at 100.0, first video frame arrives at 100.2 (retimed).
    hex_fx_tl_reset(&tl, 100.0);
    assert(tl.has_anchor && !tl.anchored_to_frame);
    hex_fx_tl_anchor_frame(&tl, 100.2);
    assert(tl.anchored_to_frame);

    // Pre-frame event clamps to 0 ms; pre-pause event maps directly.
    assert(hex_fx_tl_map_ms(&tl, 100.05, &ms) && ms == 0u);
    assert(hex_fx_tl_map_ms(&tl, 101.2, &ms) && ms == 1000u);

    // Pause #1: [102.0, 105.0] (3.0 s). Events during pause are dropped.
    hex_fx_tl_set_paused(&tl, true, 102.0);
    assert(hex_fx_tl_is_paused(&tl));
    // Duplicate pause call must not move pause_start_sec forward.
    hex_fx_tl_set_paused(&tl, true, 103.5);
    assert(!hex_fx_tl_map_ms(&tl, 102.0, &ms));
    assert(!hex_fx_tl_map_ms(&tl, 103.0, &ms));
    assert(!hex_fx_tl_map_ms(&tl, 104.9, &ms));
    assert(hex_fx_tl_current_ms(&tl, 104.0) == 1800u);

    // Resume #1 at 105.0 -> 106.0 maps to (106.0 - 3.0) - 100.2 = 2.8 s.
    hex_fx_tl_set_paused(&tl, false, 105.0);
    assert(!hex_fx_tl_is_paused(&tl));
    assert(hex_fx_tl_map_ms(&tl, 106.0, &ms) && ms == 2800u);

    // Pause #2: [107.0, 109.5] (2.5 s, total paused = 5.5 s).
    hex_fx_tl_set_paused(&tl, true, 107.0);
    assert(!hex_fx_tl_map_ms(&tl, 108.0, &ms));
    assert(hex_fx_tl_current_ms(&tl, 109.0) == 3800u);
    hex_fx_tl_set_paused(&tl, false, 109.5);
    // 110.7 -> (110.7 - 5.5) - 100.2 = 5.0 s.
    assert(hex_fx_tl_map_ms(&tl, 110.7, &ms) && ms == 5000u);

    // Pause before first video frame arrives: retimed startPTS already excludes pause.
    hex_fx_tl_reset(&tl, 200.0);
    hex_fx_tl_set_paused(&tl, true, 200.1);
    hex_fx_tl_set_paused(&tl, false, 201.1); // accum = 1.0
    hex_fx_tl_anchor_frame(&tl, 200.3);      // raw 201.3 - 1.0
    assert(hex_fx_tl_map_ms(&tl, 202.3, &ms) && ms == 1000u);

    // Non-finite timestamps rejected.
    assert(!hex_fx_tl_map_ms(&tl, NAN, &ms));
    assert(!hex_fx_tl_map_ms(&tl, INFINITY, &ms));
}

static void test_sck_exclusion_predicate(void) {
    pid_t selfPid = 1234, otherPid = 5678;
    // Other apps are never excluded.
    assert(!hex_screen_rec_should_exclude_window(otherPid, selfPid, NO, @"HexCameraPiP", NO));
    assert(!hex_screen_rec_should_exclude_window(otherPid, selfPid, NO, @"HexAnnotCanvas", NO));

    // Editable layer windows are ALWAYS excluded, even when show_overlays_in_recordings is YES
    // or isCapturableSelf is YES.
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, @"HexCameraPiP", NO));
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, @"HexCameraPiP", YES));
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, YES, @"HexCameraPiP", YES));
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, @"HexAnnotCanvas", NO));
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, @"HexAnnotCanvas", YES));

    // Other self overlays respect show_overlays_in_recordings and capturable-self.
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, @"HexRecHUD", NO));
    assert(!hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, @"HexRecHUD", YES));
    assert(!hex_screen_rec_should_exclude_window(selfPid, selfPid, YES, @"Hex", NO));
    assert(hex_screen_rec_should_exclude_window(selfPid, selfPid, NO, nil, NO));
}

static void test_cam_span_norm_and_coalescing(void) {
    CGRect capQ = CGRectMake(100, 100, 800, 600);
    CGFloat mainH = 900.0;
    CGRect norm = CGRectZero;

    // Lower-left of capQ in Cocoa: capQ bottom is Quartz y=700 -> Cocoa y=200.
    // PiP 160x120 at Cocoa (100, 200) -> Quartz (100, 580) -> norm (0, 480/600=0.8, 0.2, 0.2).
    assert(hex_cam_norm_rect(CGRectMake(100, 200, 160, 120), mainH, capQ, &norm));
    assert(fabs(norm.origin.x - 0.0) < 1e-6 && fabs(norm.origin.y - 0.8) < 1e-6);
    assert(fabs(norm.size.width - 0.2) < 1e-6 && fabs(norm.size.height - 0.2) < 1e-6);

    // Partially overflowing left/bottom clamps safely into [0..1].
    assert(hex_cam_norm_rect(CGRectMake(60, 180, 160, 120), mainH, capQ, &norm));
    assert(fabs(norm.origin.x - 0.0) < 1e-6 && fabs(norm.origin.y - 0.8) < 1e-6);

    // Completely outside capture rect returns false.
    assert(!hex_cam_norm_rect(CGRectMake(1000, 200, 160, 120), mainH, capQ, &norm));
    assert(!hex_cam_norm_rect(CGRectMake(NAN, 200, 160, 120), mainH, capQ, &norm));

    // Coalescing contiguous same-layout spans & respecting cap.
    HexCamSpan list[4];
    uint32_t n = 0;
    HexCamSpan a = { 0, 500, 0, 0, 0.1, 0.7, 0.2, 0.2 };
    HexCamSpan b = { 500, 1000, 500, 0, 0.1005, 0.7, 0.2, 0.2 }; // within eps -> coalesce
    HexCamSpan c = { 1000, 1500, 1000, 1, 0.1, 0.7, 0.2, 0.2 };  // shape changed -> new
    HexCamSpan d = { 2000, 2500, 1533, 1, 0.1, 0.7, 0.2, 0.2 };  // gap -> new
    HexCamSpan e = { 2500, 3000, 2033, 2, 0.5, 0.5, 0.2, 0.3 };  // new (fills cap=4)
    HexCamSpan f = { 3000, 3400, 2533, 0, 0.2, 0.2, 0.2, 0.2 };  // at cap -> extends last
    hex_cam_span_list_push(list, &n, 4, a);
    hex_cam_span_list_push(list, &n, 4, b);
    assert(n == 1 && list[0].end_ms == 1000);
    hex_cam_span_list_push(list, &n, 4, c);
    hex_cam_span_list_push(list, &n, 4, d);
    hex_cam_span_list_push(list, &n, 4, e);
    assert(n == 4);
    hex_cam_span_list_push(list, &n, 4, f);
    assert(n == 4 && list[3].end_ms == 3400);

    // Split throttling: shape change splits immediately; drag waits for throttle_ms.
    assert(hex_cam_span_should_split(&a, 10, 1, CGRectMake(0.1, 0.7, 0.2, 0.2), 80));
    assert(!hex_cam_span_should_split(&a, 40, 0, CGRectMake(0.3, 0.7, 0.2, 0.2), 80));
    assert(hex_cam_span_should_split(&a, 80, 0, CGRectMake(0.3, 0.7, 0.2, 0.2), 80));
    assert(!hex_cam_span_should_split(&a, 200, 0, CGRectMake(0.1001, 0.7, 0.2, 0.2), 80));
}

static void test_sidecar_v2_strokes_pause_and_roundtrip(void) {
    NSString *root = make_temp_root("fxv2");
    NSString *vid = [root stringByAppendingPathComponent:@"demo.mp4"];
    const char *vpath = vid.fileSystemRepresentation;

    // Plain recording with no clicks/keys/strokes/camera must NOT write a sidecar.
    hex_rec_effects_start_at(CGRectMake(100, 50, 800, 600), false, false, 10.0);
    hex_rec_effects_finish_with_cam(vpath, true, 12.0, false, false, NULL, 0u);
    NSString *side = [vid stringByAppendingString:@".hex-layers.json"];
    assert(![[NSFileManager defaultManager] fileExistsAtPath:side]);

    // Recording with strokes across a pause + clear + camera spans (clicks/keys still off).
    hex_rec_effects_start_at(CGRectMake(100, 50, 800, 600), false, false, 10.0);
    hex_rec_effects_anchor_frame(10.1);
    hex_fx_stroke_begin_at(1, 150.0, 100.0, 0xFF3B30u, 4.5, HEX_FX_TOOL_INK, 10.6); // 500 ms, rel (50, 50)
    hex_fx_stroke_point_at(1, 180.0, 120.0, 10.7);                                  // dt 100 ms, rel (80, 70)
    hex_fx_stroke_end_at(1, 1800, 800, 10.8);                                       // lift 700, end 3300

    // Pause [11.1, 13.1] (2.0 s). Stroke 2 started while paused must be dropped.
    hex_rec_effects_set_paused(true, 11.1);
    hex_fx_stroke_begin_at(2, 200.0, 200.0, 0xFF3B30u, 4.5, HEX_FX_TOOL_INK, 12.0);
    hex_fx_stroke_end_at(2, 1800, 800, 12.2);
    hex_rec_effects_set_paused(false, 13.1);

    // Clear at host 13.6 -> movie 1500 ms, fade 120 ms -> stroke 1 end_ms clamped to 1620.
    hex_fx_strokes_clear_at(120, 13.6);

    // Stroke 3 after resume with > HEX_REC_FX_MAX_STROKE_PTS points to verify downsampling cap.
    hex_fx_stroke_begin_at(3, 110.0, 60.0, 0x00FF88u, 6.0, HEX_FX_TOOL_LASER, 14.1); // 2000 ms
    for (int i = 1; i <= 700; i++) {
        hex_fx_stroke_point_at(3, 110.0 + (double)(i % 200) * 2.5, 60.0 + (double)(i / 200) * 5.0,
                               14.1 + (double)i * 0.001);
    }
    // Leave stroke 3 open on finish at host 15.1 -> movie 3000 ms.
    HexCamSpan span = { 0, 2800, 0, 0, 0.02, 0.72, 0.18, 0.24 };
    hex_rec_effects_finish_with_cam(vpath, true, 15.1, true, true, &span, 1u);

    NSData *data = [NSData dataWithContentsOfFile:side];
    assert(data != nil && data.length > 0);
    NSDictionary *j = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    assert([j isKindOfClass:[NSDictionary class]]);
    assert([j[@"version"] intValue] == 2);
    assert([j[@"camera"] boolValue] == YES);
    assert([j[@"camera_mirrored"] boolValue] == YES);
    assert([j[@"drawing"] boolValue] == YES);
    assert([j[@"clicks"] boolValue] == NO && [j[@"shortcuts"] boolValue] == NO);

    NSArray *strokes = j[@"strokes"];
    assert(strokes.count == 2u);
    NSDictionary *s1 = strokes[0];
    assert([s1[@"start_ms"] unsignedLongLongValue] == 500u);
    assert([s1[@"lift_ms"] unsignedLongLongValue] == 700u);
    assert([s1[@"end_ms"] unsignedLongLongValue] == 1620u);
    assert([s1[@"fade_ms"] unsignedLongLongValue] == 120u);
    assert([s1[@"color"] isEqualToString:@"#FF3B30"]);
    assert([s1[@"tool"] isEqualToString:@"ink"]);
    NSArray *p1 = s1[@"points"];
    assert(p1.count == 2u);
    assert(fabs([p1[0][0] doubleValue] - 50.0) < 0.2 && fabs([p1[0][1] doubleValue] - 50.0) < 0.2);
    assert([p1[1][2] unsignedIntValue] == 100u);

    NSDictionary *s3 = strokes[1];
    assert([s3[@"start_ms"] unsignedLongLongValue] == 2000u);
    assert([s3[@"end_ms"] unsignedLongLongValue] == 3000u);
    assert([s3[@"tool"] isEqualToString:@"laser"]);
    assert(((NSArray *)s3[@"points"]).count <= HEX_REC_FX_MAX_STROKE_PTS);

    NSArray *csp = j[@"camera_spans"];
    assert(csp.count == 1u);
    assert([csp[0][@"start_ms"] unsignedLongLongValue] == 0u);
    assert([csp[0][@"end_ms"] unsignedLongLongValue] == 2800u);
    assert([csp[0][@"shape"] intValue] == 0);
    assert(fabs([csp[0][@"rect"][@"x"] doubleValue] - 0.02) < 1e-4);

    [[NSFileManager defaultManager] removeItemAtPath:root error:nil];
}
