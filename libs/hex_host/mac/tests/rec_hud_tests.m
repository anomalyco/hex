// Headless native macOS tests for Recording HUD actions, Pause/Resume live bar control,
// picker window-target flag (bit 2 = 4), TSV metadata parsing, and Camera PiP UID guards.
// Never opens a window, never steals focus, and never accesses live screen/camera/mic capture.
#include <assert.h>
#include <stdio.h>
#include <string.h>

void hex_mac_wake_ui(void) {}

#import "rec_hud_mac.m"
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#import "cam_pip_mac.m"
#pragma clang diagnostic pop
#import "screen_picker_geom.h"

static void drain_actions(void) {
    uint64_t w[2] = { 0, 0 };
    while (hex_mac_rec_hud_poll(w, 2) != 0) {}
}

static NSEvent *make_mouse(NSEventType type, NSPoint pt) {
    return [NSEvent mouseEventWithType:type location:pt modifierFlags:0 timestamp:0
                          windowNumber:0 context:nil eventNumber:0 clickCount:1 pressure:1.0f];
}

static void test_picker_record_confirm(void) {
    uint64_t out_mode = 99;
    // Plain still window capture does not emit record mode or flags.
    assert(hex_picker_record_confirm(1u, 0, 1, 1, &out_mode) == 0u && out_mode == 1u);
    // Record-window pick maps mode 1 -> mode 3 and sets bit 2 (4) alongside mic/sys bits.
    assert(hex_picker_record_confirm(1u, 1, 0, 0, &out_mode) == 4u && out_mode == 3u);
    assert(hex_picker_record_confirm(1u, 1, 1, 0, &out_mode) == 5u && out_mode == 3u);
    assert(hex_picker_record_confirm(1u, 1, 0, 1, &out_mode) == 6u && out_mode == 3u);
    assert(hex_picker_record_confirm(1u, 1, 1, 1, &out_mode) == 7u && out_mode == 3u);
    // Record area/fullscreen never sets bit 2.
    assert(hex_picker_record_confirm(3u, 0, 1, 1, &out_mode) == 3u && out_mode == 3u);
    assert(hex_picker_record_confirm(3u, 1, 1, 0, &out_mode) == 1u && out_mode == 3u);
    // Other still modes stay untouched.
    assert(hex_picker_record_confirm(0u, 1, 1, 1, &out_mode) == 0u && out_mode == 0u);
    assert(hex_picker_record_confirm(4u, 0, 1, 1, &out_mode) == 0u && out_mode == 4u);
}

static void test_meta_tsv_and_rect(void) {
    NSMutableArray<NSString *> *mics = [NSMutableArray array];
    NSMutableArray<NSString *> *cams = [NSMutableArray array];
    NSInteger ms = 9, cs = 9;
    rh_parse_meta_tsv(@"mic\tBuilt-in Mic\t0\nmic\tUSB Mic\t1\ncam\tFaceTime\t1\ncam\tExternal\t0\n",
                      mics, &ms, cams, &cs);
    assert(mics.count == 2 && ms == 1 && [mics[1] isEqualToString:@"USB Mic"]);
    assert(cams.count == 2 && cs == 0 && [cams[0] isEqualToString:@"FaceTime"]);

    double r[4] = { 0 };
    assert(hex_mac_rec_hud_set_rect(12.0, 24.0, 320.0, 200.0) == 1);
    assert(hex_mac_rec_hud_get_rect(r, 4) == 1);
    assert(r[0] == 12.0 && r[1] == 24.0 && r[2] == 320.0 && r[3] == 200.0);
    assert(hex_mac_rec_hud_set_rect(0.0, 0.0, 0.0, 0.0) == 1);
    assert(hex_mac_rec_hud_get_rect(r, 4) == 0);
}

static void test_live_pause_and_selection_click(void) {
    drain_actions();
    HexRecHudView *v = [[HexRecHudView alloc] initWithFrame:NSMakeRect(0, 0, 500, 140)];
    assert([v acceptsFirstResponder]);
    v->_st.snapshotMode = YES;
    v->_st.kind = RH_KIND_LIVE;
    v->_st.flags = RH_FLAG_MIC_ON;
    v->_st.elapsedMs = 42000;
    [v plan];

    CGRect pauseRect = CGRectZero;
    for (int i = 0; i < v->_hits.count; i++) {
        if (v->_hits.items[i].tag == RH_HIT_LIVE_PAUSE) { pauseRect = v->_hits.items[i].rect; break; }
    }
    assert(!CGRectIsEmpty(pauseRect));
    NSPoint mid = [v convertPoint:NSMakePoint(CGRectGetMidX(pauseRect), CGRectGetMidY(pauseRect)) toView:nil];
    [v mouseDown:make_mouse(NSEventTypeLeftMouseDown, mid)];
    [v mouseUp:make_mouse(NSEventTypeLeftMouseUp, mid)];
    uint64_t ev[2] = { 0, 0 };
    assert(hex_mac_rec_hud_poll(ev, 2) == 2);
    assert(ev[0] == RH_ACT_TOGGLE_PAUSE && ev[1] == 0);
    // Pause state stays authoritative from Blood (not optimistically flipped).
    assert((v->_st.flags & RH_FLAG_PAUSED) == 0);

    // Zero-drag click outside the setup card in SELECTION restores the prior selection rect.
    HexRecHudView *sv = [[HexRecHudView alloc] initWithFrame:NSMakeRect(0, 0, 800, 600)];
    sv->_st.snapshotMode = YES;
    sv->_st.kind = RH_KIND_SELECTION;
    sv->_st.mode = RH_MODE_AREA;
    sv->_st.hideSetupInSelection = YES;
    sv->_st.selRect = CGRectMake(100, 100, 200, 150);
    sv->_st.hasSelRect = YES;
    [sv plan];
    NSPoint outside = [sv convertPoint:NSMakePoint(20, 20) toView:nil];
    [sv mouseDown:make_mouse(NSEventTypeLeftMouseDown, outside)];
    [sv mouseUp:make_mouse(NSEventTypeLeftMouseUp, outside)];
    assert(CGRectEqualToRect(sv->_st.selRect, CGRectMake(100, 100, 200, 150)));
}

static void test_toggle_label_hover_at_rest(void) {
    RhState st;
    memset(&st, 0, sizeof(st));
    st.hoverTag = RH_HIT_NONE;
    // Arrow-less tiles (Audio, Clicks, Keys) must keep their resting label ink when hoverTag == 0.
    assert(!rh_toggle_label_hot(&st, &RH_TILES[1], NO));
    assert(!rh_toggle_label_hot(&st, &RH_TILES[3], NO));
    assert(!rh_toggle_label_hot(&st, &RH_TILES[4], NO));
    // Arrow tiles (Mic, Camera) only light their label while the chevron itself is hovered.
    assert(!rh_toggle_label_hot(&st, &RH_TILES[0], YES));
    st.hoverTag = RH_HIT_ARROW_MIC;
    assert(rh_toggle_label_hot(&st, &RH_TILES[0], YES));
    assert(!rh_toggle_label_hot(&st, &RH_TILES[0], NO));
    st.hoverTag = RH_HIT_TILE_MIC;
    assert(!rh_toggle_label_hot(&st, &RH_TILES[0], YES));
    // Unavailable camera hides the chevron, so its label never becomes hot.
    st.hoverTag = RH_HIT_ARROW_CAM;
    assert(rh_toggle_label_hot(&st, &RH_TILES[2], YES));
    assert(!rh_toggle_label_hot(&st, &RH_TILES[2], NO));
}

static void test_cam_pip_uid_guards(void) {
    // Test binary has no Info.plist NSCameraUsageDescription, so list must fail closed without touching AVCaptureDevice.
    uint8_t buf[256] = { 0 };
    assert(hex_mac_cam_pip_list_tsv(NULL, 16) == 0u);
    assert(hex_mac_cam_pip_list_tsv(buf, 0) == 0u);
    assert(hex_mac_cam_pip_list_tsv(buf, sizeof(buf)) == 0u);

    const uint8_t nul_uid[4] = { 'a', 0, 'b', 'c' };
    assert(hex_mac_cam_pip_set_device_uid(NULL, 4) == 0u);
    assert(hex_mac_cam_pip_set_device_uid(nul_uid, sizeof(nul_uid)) == 0u);
    assert(hex_mac_cam_pip_set_device_uid((const uint8_t *)"cam-1", 5) == 1u);
    assert(strcmp(g_cam_uid, "cam-1") == 0);
    assert(hex_mac_cam_pip_set_device_uid(NULL, 0) == 1u);
    assert(g_cam_uid[0] == '\0');
}

int main(void) {
    @autoreleasepool {
        test_picker_record_confirm();
        test_meta_tsv_and_rect();
        test_live_pause_and_selection_click();
        test_toggle_label_hover_at_rest();
        test_cam_pip_uid_guards();
        printf("ok: rec_hud_tests (picker_window_flag, meta_tsv, rect, live_pause, selection_click, toggle_hover, cam_pip_uid)\n");
    }
    return 0;
}
