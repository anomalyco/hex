// Silent, offscreen macOS host tests for picker options, toolbar clamping/dragging,
// cursor_info readout gating, Finder desktop-icon exclusion planning, and window
// framing geometry/compositing on synthetic CGImages (Hex #4051 / #4082).
// Never captures the live screen, never touches Finder/defaults, never steals focus.
#define HEX_SC_NO_SCK 1
#import "hex_host.h"
#import "screen_picker_geom.h"
#import "screen_capture_frame.h"
#import "screen_picker_options.h"
#import "screen_picker_reticle.h"
#import "screen_picker_toolbar.h"
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

static int g_wake_count = 0;
void hex_mac_wake_ui(void) { g_wake_count++; }

@interface HexPickerOptionsMenu (Test)
- (NSMenu *)buildMenu;
@end

@interface HexPickerBar (Test)
- (void)place;
@end

@interface DummyTarget : NSObject
- (void)noop:(id)sender;
@end
@implementation DummyTarget
- (void)noop:(id)sender { (void)sender; }
@end

static BOOL near_d(double a, double b, double eps) {
    return fabs(a - b) <= eps;
}

static CGImageRef make_solid_image(size_t w, size_t h, uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    assert(cs != NULL);
    CGContextRef ctx = CGBitmapContextCreate(
        NULL, w, h, 8, 0, cs, kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    assert(ctx != NULL);
    CGContextSetRGBFillColor(ctx, r / 255.0, g / 255.0, b / 255.0, a / 255.0);
    CGContextFillRect(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h));
    CGImageRef img = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    assert(img != NULL);
    return img;
}

// Reads premultiplied RGBA8 at top-left pixel (x, y).
static void read_pixel_tl(CGImageRef img, size_t x, size_t y, uint8_t out[4]) {
    size_t w = CGImageGetWidth(img), h = CGImageGetHeight(img);
    assert(x < w && y < h);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    uint8_t *buf = (uint8_t *)calloc(w * h * 4u, 1u);
    assert(cs && buf);
    CGContextRef ctx = CGBitmapContextCreate(
        buf, w, h, 8, w * 4u, cs, kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    assert(ctx != NULL);
    CGContextSetBlendMode(ctx, kCGBlendModeCopy);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), img);
    CGContextRelease(ctx);
    size_t off = (y * w + x) * 4u;
    out[0] = buf[off];
    out[1] = buf[off + 1];
    out[2] = buf[off + 2];
    out[3] = buf[off + 3];
    free(buf);
}

static void test_timer_and_toolbar_geom(void) {
    assert(hex_picker_normalize_timer(0) == 0);
    assert(hex_picker_normalize_timer(2) == 2);
    assert(hex_picker_normalize_timer(3) == 3);
    assert(hex_picker_normalize_timer(5) == 5);
    assert(hex_picker_normalize_timer(10) == 10);
    assert(hex_picker_normalize_timer(1) == 0);
    assert(hex_picker_normalize_timer(4) == 0);
    assert(hex_picker_normalize_timer(99) == 0);

    // 1440x900 screen with 60 pt left Dock, 70 pt bottom Dock, 30 pt menu bar.
    double vx = 60.0, vy = 70.0, vw = 1380.0, vh = 800.0, m = HEX_PICKER_BAR_MARGIN;
    double bw = 400.0, bh = 44.0, ox = 0.0, oy = 0.0;

    // Clamping outside all four edges.
    hex_picker_bar_clamp(-500.0, -500.0, bw, bh, vx, vy, vw, vh, m, &ox, &oy);
    assert(near_d(ox, 72.0, 0.01) && near_d(oy, 82.0, 0.01));
    hex_picker_bar_clamp(5000.0, 5000.0, bw, bh, vx, vy, vw, vh, m, &ox, &oy);
    assert(near_d(ox, 60.0 + 1380.0 - 12.0 - 400.0, 0.01));
    assert(near_d(oy, 70.0 + 800.0 - 12.0 - 44.0, 0.01));

    // NaN/Inf fall back safely inside visibleFrame.
    hex_picker_bar_clamp(NAN, INFINITY, bw, bh, vx, vy, vw, vh, m, &ox, &oy);
    assert(ox >= 72.0 && ox <= 1028.0 && oy >= 82.0 && oy <= 814.0);

    // Narrow display where bar is wider than visibleFrame - 2*margin centers it.
    hex_picker_bar_clamp(0.0, 0.0, 500.0, 44.0, 0.0, 0.0, 300.0, 200.0, 12.0, &ox, &oy);
    assert(near_d(ox, -100.0, 0.01) && near_d(oy, 12.0, 0.01));

    // Presets: Top, Bottom, Center.
    hex_picker_bar_resolve(HEX_PICKER_POS_TOP, 0.5, 0.5, bw, bw, bh, 900.0, vx, vy, vw, vh, m, &ox, &oy);
    assert(near_d(ox, floor(60.0 + (1380.0 - 400.0) * 0.5), 0.01));
    assert(near_d(oy, 900.0 - 64.0 - 44.0, 0.01));

    // Tall notch/menu bar clamps Top below visibleFrame top - margin.
    hex_picker_bar_resolve(HEX_PICKER_POS_TOP, 0.5, 0.5, bw, bw, bh, 900.0, 0.0, 0.0, 1440.0, 820.0, m, &ox, &oy);
    assert(near_d(oy, 820.0 - 12.0 - 44.0, 0.01));

    hex_picker_bar_resolve(HEX_PICKER_POS_BOTTOM, 0.5, 0.5, bw, bw, bh, 900.0, vx, vy, vw, vh, m, &ox, &oy);
    assert(near_d(oy, 82.0, 0.01));

    hex_picker_bar_resolve(HEX_PICKER_POS_CENTER, 0.5, 0.5, bw, bw, bh, 900.0, vx, vy, vw, vh, m, &ox, &oy);
    assert(near_d(oy, floor(70.0 + (800.0 - 44.0) * 0.5), 0.01));

    // Custom round-trip via normalized coordinates.
    double nx = 0.0, ny = 0.0;
    hex_picker_bar_to_norm(310.0, 420.0, bw, bh, vx, vy, vw, vh, m, &nx, &ny);
    assert(nx > 0.0 && nx < 1.0 && ny > 0.0 && ny < 1.0);
    hex_picker_bar_resolve(HEX_PICKER_POS_CUSTOM, nx, ny, bw, bw, bh, 900.0, vx, vy, vw, vh, m, &ox, &oy);
    assert(near_d(ox, 310.0, 0.5) && near_d(oy, 420.0, 0.5));
}

static void test_picker_bar_options_and_drag(void) {
    NSView *host = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 1200, 800)];
    host.wantsLayer = YES;
    DummyTarget *tgt = [[DummyTarget alloc] init];
    HexPickerBar *bar = [[HexPickerBar alloc] initOn:host target:tgt modeAction:@selector(noop:)
                                                 mic:@selector(noop:) audio:@selector(noop:)
                                               start:@selector(noop:) cancel:@selector(noop:)];
    [bar setVisibleRect:NSMakeRect(40, 60, 1120, 700)];
    [bar setOptionsTarget:tgt action:@selector(noop:)];
    __block int commits = 0;
    __block double last_nx = -1.0, last_ny = -1.0;
    [bar setMovableWithHandler:^(double nx, double ny) {
        commits++;
        last_nx = nx;
        last_ny = ny;
    }];
    [bar showMode:0 mic:YES audio:NO];
    bar->width = hg_at(bar->width.to);
    [bar drop];
    [bar place];

    assert(!bar->options.hidden && bar->options->lone && !bar->options->on);
    assert(bar->showGrip && bar->dragView->showGrip);
    assert(near_d(NSMinX(bar->cancel.frame) - NSMaxX(bar->options.frame), 2.0, 0.01));
    CALayer *s1 = bar->seams[1];
    CGFloat before = NSMaxX(bar->modes.lastObject.frame);
    assert(fabs((CGRectGetMinX(s1.frame) - before) - (NSMinX(bar->options.frame) - CGRectGetMaxX(s1.frame))) <= 1.0);

    // Per-shot timer updates the Options button badge and expands the bar.
    CGFloat w0 = bar->width.to;
    [bar setShotTimer:2];
    bar->width = hg_at(bar->width.to);
    [bar drop];
    [bar place];
    assert(!bar->options->lone && bar->options->on && [bar->options.title isEqualToString:@"2s"]);
    assert(bar->width.to > w0);
    [bar setShotTimer:0];
    bar->width = hg_at(bar->width.to);
    [bar drop];
    [bar place];
    assert(bar->options->lone && !bar->options->on && near_d(bar->width.to, w0, 0.01));
    assert(bar->timer.hidden);

    // Opt-in timer toggle appears unarmed in still modes when defaultTimer > 0, keeps width
    // fixed when armed, hides in Record/Text, and restores armed state back in Area.
    [bar setTimerTarget:tgt action:@selector(noop:)];
    [bar setDefaultTimer:2];
    bar->width = hg_at(bar->width.to);
    [bar drop];
    [bar place];
    assert(!bar->timer.hidden && !bar->timer->on && bar->timer.state == NSControlStateValueOff);
    assert([bar->timer.title isEqualToString:@"2s"] && bar->options->lone && !bar->options->on);
    assert(near_d(NSMinX(bar->options.frame) - NSMaxX(bar->timer.frame), 2.0, 0.01));
    CGFloat wt = bar->width.to;
    assert(wt > w0);
    [bar setShotTimer:2];
    bar->width = hg_at(bar->width.to);
    [bar drop];
    [bar place];
    assert(!bar->timer.hidden && bar->timer->on && bar->timer.state == NSControlStateValueOn);
    assert(bar->options->lone && !bar->options->on && near_d(bar->width.to, wt, 0.01));
    for (uint64_t m = 3; m <= 4; m++) {
        [bar showMode:m mic:YES audio:NO];
        assert(bar->timer.hidden && bar->options->lone && !bar->options->on);
    }
    [bar showMode:0 mic:YES audio:NO];
    assert(!bar->timer.hidden && bar->timer->on && [bar->timer.title isEqualToString:@"2s"]);
    [bar setShotTimer:0];
    [bar setDefaultTimer:0];
    bar->width = hg_at(bar->width.to);
    [bar drop];
    [bar place];
    assert(bar->timer.hidden && near_d(bar->width.to, w0, 0.01));

    // Dragging clamps inside visibleRect and only fires handler on commit.
    [bar dragToOrigin:NSMakePoint(-100, -100) commit:NO];
    assert(commits == 0);
    assert(near_d(NSMinX(bar->glass.view.frame), 40.0 + HEX_PICKER_BAR_MARGIN, 0.5));
    assert(near_d(NSMinY(bar->glass.view.frame), 60.0 + HEX_PICKER_BAR_MARGIN, 0.5));
    [bar dragToOrigin:NSMakePoint(5000, 5000) commit:YES];
    assert(commits == 1 && near_d(last_nx, 1.0, 1e-6) && near_d(last_ny, 1.0, 1e-6));
    assert(near_d(NSMaxX(bar->glass.view.frame), 1160.0 - HEX_PICKER_BAR_MARGIN, 0.5));
    assert(near_d(NSMaxY(bar->glass.view.frame), 760.0 - HEX_PICKER_BAR_MARGIN, 0.5));
    [bar drop];
}

static void test_picker_options_state_and_menu(void) {
    g_wake_count = 0;
    assert(hex_mac_picker_set_options(2, HEX_PO_FLAG_CURSOR_INFO, HEX_PICKER_POS_BOTTOM, 0.5, 0.5) == 1u);
    uint64_t words[2] = { 0, 0 };
    double pos[2] = { 0.0, 0.0 };
    assert(hex_mac_picker_poll_options(words, 2, pos, 2) == 0u);
    assert(hex_po_cursor_info() && !hex_po_hide_desktop_icons());
    // Saved timer_seconds configures default_timer, while every new session starts unarmed.
    HexPickerOptsSnapshot init_snap = hex_po_snapshot();
    assert(init_snap.default_timer == 2u && init_snap.shot_timer == 0u);
    assert(hex_po_commit_shot_timer() == 0u);
    assert(hex_po_take_shot_timer() == 1ull);
    // Toggle arms and disarms default_timer; session reset clears armed state without dropping default_timer.
    assert(hex_po_toggle_default_timer() == 2u);
    assert(hex_po_toggle_default_timer() == 0u);
    assert(hex_po_toggle_default_timer() == 2u);
    assert(hex_po_commit_shot_timer() == 2u);
    hex_po_reset_session_timer();
    assert(hex_po_snapshot().default_timer == 2u && hex_po_snapshot().shot_timer == 0u);
    assert(hex_po_take_shot_timer() == 0u);

    // Shared frozen-frame predicate and late-attach guards (mid-drag pin, icon-toggle invalidation,
    // and Area -> arm -> Text (late attach) -> Area (hidden) -> disarm (resynced visible)).
    assert(hex_picker_frozen_active(0u, 0u) == 1 && hex_picker_frozen_active(0u, 2u) == 0);
    assert(hex_picker_frozen_active(2u, 0u) == 1 && hex_picker_frozen_active(2u, 5u) == 0);
    assert(hex_picker_frozen_active(HEX_PICKER_MODE_OCR, 0u) == 1 && hex_picker_frozen_active(HEX_PICKER_MODE_OCR, 2u) == 1);
    assert(hex_picker_frozen_active(1u, 0u) == 0 && hex_picker_frozen_active(3u, 0u) == 0);
    assert(hex_picker_can_attach_frozen(0u, 0u, 0, 0, 0, 1) == 1);
    assert(hex_picker_can_attach_frozen(0u, 0u, 0, 0, 1, 1) == 0); // active live drag pinned
    assert(hex_picker_can_attach_frozen(0u, 0u, 0, 0, 0, 0) == 0); // hide_desktop_icons changed
    assert(hex_picker_can_attach_frozen(0u, 0u, 1, 0, 0, 1) == 0); // completed
    assert(hex_picker_can_attach_frozen(0u, 0u, 0, 1, 0, 1) == 0); // already frozen
    assert(hex_picker_can_attach_frozen(0u, 2u, 0, 0, 0, 1) == 0); // armed still mode
    assert(hex_picker_can_attach_frozen(HEX_PICKER_MODE_OCR, 2u, 0, 0, 0, 1) == 1);
    {
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        uint32_t px = 0xFF0000FFu;
        CGContextRef ctx = CGBitmapContextCreate(&px, 1, 1, 8, 4, cs, kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
        CGImageRef img = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        CGColorSpaceRelease(cs);
        CALayer *fl = [CALayer layer];
        fl.hidden = YES;
        // Text accepts late frame while 2 s timer is armed -> visible.
        hex_rt_sync_frozen_layer(fl, img, hex_picker_frozen_active(HEX_PICKER_MODE_OCR, 2u) != 0);
        assert(!fl.hidden && fl.contents != nil);
        // Switch back to Area while still armed -> hidden.
        hex_rt_sync_frozen_layer(fl, img, hex_picker_frozen_active(0u, 2u) != 0);
        assert(fl.hidden && fl.contents == nil);
        // Disarm timer in Area -> resynced visible so preview and staged commit always match.
        hex_rt_sync_frozen_layer(fl, img, hex_picker_frozen_active(0u, 0u) != 0);
        assert(!fl.hidden && fl.contents != nil);
        CGImageRelease(img);
    }

    // Per-shot timer override does not mark sticky options dirty.
    hex_po_set_shot_timer(10);
    assert(hex_mac_picker_poll_options(words, 2, pos, 2) == 0u);
    hex_po_commit_shot_timer();
    assert(hex_po_take_shot_timer() == (1ull | (10ull << 1u)));
    assert(hex_po_take_shot_timer() == 0u);

    // Explicit Off override encodes bit 0 set and seconds == 0.
    hex_po_set_shot_timer(0);
    hex_po_commit_shot_timer();
    assert(hex_po_take_shot_timer() == 1ull);

    // Toggling flags and dragging position sets exact dirty bits and clears on poll.
    hex_po_toggle_flag(HEX_PO_FLAG_HIDE_ICONS, HEX_PO_DIRTY_HIDE_ICONS);
    hex_po_record_position(HEX_PICKER_POS_CUSTOM, 0.25, 0.75);
    assert(g_wake_count == 2);
    uint64_t dirty = hex_mac_picker_poll_options(words, 2, pos, 2);
    assert(dirty == (HEX_PO_DIRTY_HIDE_ICONS | HEX_PO_DIRTY_POSITION));
    assert(words[0] == (HEX_PO_FLAG_CURSOR_INFO | HEX_PO_FLAG_HIDE_ICONS));
    assert(words[1] == HEX_PICKER_POS_CUSTOM);
    assert(near_d(pos[0], 0.25, 1e-9) && near_d(pos[1], 0.75, 1e-9));
    assert(hex_mac_picker_poll_options(words, 2, pos, 2) == 0u);

    HexPickerOptionsMenu *om = [[HexPickerOptionsMenu alloc] init];
    NSMenu *menu = [om buildMenu];
    assert([menu itemWithTitle:@"Off"].state == NSControlStateValueOn);
    assert([menu itemWithTitle:@"2 seconds"] != nil);
    assert([menu itemWithTitle:@"3 seconds"] != nil);
    assert([menu itemWithTitle:@"5 seconds"] != nil);
    assert([menu itemWithTitle:@"10 seconds"] != nil);
    assert([menu itemWithTitle:@"Show cursor coordinates and selection size"].state == NSControlStateValueOn);
    assert([menu itemWithTitle:@"Hide desktop icons"].state == NSControlStateValueOn);
    assert([menu itemWithTitle:@"Top"].state == NSControlStateValueOff);
}

static size_t count_inked_overlay(uint64_t mode, BOOL dragging, BOOL show_cursor_info) {
    size_t w = 240, h = 180;
    uint8_t *buf = (uint8_t *)calloc(w * h * 4u, 1u);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(buf, w, h, 8, w * 4u, cs, kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    assert(ctx && buf);
    CGRect b = CGRectMake(0, 0, w, h);
    CGRect cut = dragging ? CGRectMake(20, 40, 80, 60) : CGRectNull;
    NSString *badge = dragging ? @"80 × 60" : nil;
    NSPoint start = dragging ? NSMakePoint(20, 40) : NSMakePoint(100, 100);
    hex_rt_draw_overlay_opts(ctx, mode, b, 0.0, YES, dragging, cut, cut, cut, badge,
                             dragging, dragging, YES, NO, NSMakePoint(100, 100), start, 1.0,
                             NULL, NO, show_cursor_info);
    CGContextRelease(ctx);
    size_t n = 0;
    for (size_t i = 0; i < w * h; i++) {
        if (buf[i * 4u + 3u] > 0) n++;
    }
    free(buf);
    return n;
}

static void test_cursor_info_gating(void) {
    // Idle Area: readout pill adds substantial inked pixels when enabled.
    size_t idle_off = count_inked_overlay(0, NO, NO);
    size_t idle_on = count_inked_overlay(0, NO, YES);
    assert(idle_off > 0 && idle_on > idle_off + 200);

    // Dragging Area: dimension pill adds substantial inked pixels when enabled.
    size_t drag_off = count_inked_overlay(0, YES, NO);
    size_t drag_on = count_inked_overlay(0, YES, YES);
    assert(drag_off > 0 && drag_on > drag_off + 200);

    // Idle and dragging OCR (mode 4): compact tag is unaffected by cursor_info; no W x H pill.
    assert(count_inked_overlay(4, NO, NO) == count_inked_overlay(4, NO, YES));
    assert(count_inked_overlay(4, YES, NO) == count_inked_overlay(4, YES, YES));
}

static void test_desktop_icon_exclusion_plan(void) {
    int32_t icon_lvl = (int32_t)kCGDesktopIconWindowLevel;
    HexScWindowFact wins[] = {
        { 1, 100, icon_lvl, "com.apple.finder" },
        { 2, 100, 0, "com.apple.finder" },
        { 3, 100, (int32_t)kCGFloatingWindowLevel, "com.apple.finder" },
        { 4, 100, (int32_t)kCGModalPanelWindowLevel, "com.apple.finder" },
        { 5, 200, (int32_t)kCGDesktopWindowLevel, "com.apple.dock" },
        { 6, 200, (int32_t)kCGDockWindowLevel, "com.apple.dock" },
        { 7, 300, 0, "com.kitlangton.blood-hex.dev" },
        { 8, 400, 0, "com.example.editor" },
        { 9, 100, icon_lvl, "com.apple.finder" }, // second display
    };
    uint32_t out[16] = { 0 };
    size_t n = 0;
    assert(hex_sc_plan_desktop_icon_exclusions(0, wins, 9, 300, icon_lvl, out, 16, &n) == 1);
    assert(n == 3 && out[0] == 1 && out[1] == 7 && out[2] == 9);

    // Fails closed when Finder is absent or has no desktop-icon window.
    HexScWindowFact no_finder[] = { { 8, 400, 0, "com.example.editor" } };
    assert(hex_sc_plan_desktop_icon_exclusions(0, no_finder, 1, 300, icon_lvl, out, 16, &n) == 0);
    HexScWindowFact no_icons[] = { { 2, 100, 0, "com.apple.finder" } };
    assert(hex_sc_plan_desktop_icon_exclusions(1, no_icons, 1, 300, icon_lvl, out, 16, &n) == 0);
}

static void test_window_framing(void) {
    HexWindowFrameLayout lay;
    assert(hex_wf_compute_layout(0, 100, 2.0, 16, 0, &lay) == 0);
    assert(hex_wf_compute_layout(100, 80, 2.0, 200, 0, &lay) == 1);
    assert(lay.content == 256 && lay.width == 612 && lay.height == 592); // clamped at 128 pt * 2

    assert(hex_wf_compute_layout(100, 80, 99.0, 10, 0, &lay) == 1);
    assert(lay.content == 40); // scale clamped at 4.0
    assert(hex_wf_compute_layout(100, 80, NAN, 10, 0, &lay) == 1);
    assert(lay.content == 10); // NaN -> 1.0

    // > 48 MP rejected cleanly.
    assert(hex_wf_compute_layout(8000, 8000, 1.0, 0, 0, &lay) == 0);

    // Shadow with 0 padding gets room (3*10 + 6 + 1 = 37 px at 1x); larger padding absorbs it.
    assert(hex_wf_compute_layout(60, 40, 1.0, 0, 1, &lay) == 1);
    assert(lay.content == 37 && lay.shadow_offset_px == 6 && lay.width == 134 && lay.height == 114);
    assert(hex_wf_compute_layout(60, 40, 1.0, 64, 1, &lay) == 1);
    assert(lay.content == 64);

    // Cover rect preserves aspect ratio and covers target.
    CGRect cr = hex_wf_cover_rect(400, 100, 200, 200);
    assert(near_d(cr.size.width, 800.0, 0.01) && near_d(cr.size.height, 200.0, 0.01));
    assert(near_d(cr.origin.x, -300.0, 0.01) && near_d(cr.origin.y, 0.0, 0.01));

    CGImageRef win = make_solid_image(60, 40, 240, 20, 20, 255);

    // Unstyled returns the exact same image without copying.
    CGImageRef same = hex_wf_style_window_image(CGImageRetain(win), 0, 2.0, NO, 0, NO);
    assert(same == win);
    CGImageRelease(same);

    // Padding only: transparent corner, red center.
    assert(hex_wf_compute_layout(60, 40, 1.0, 16, 0, &lay) == 1);
    CGImageRef padded = hex_wf_compose_image(win, NULL, &lay);
    assert(padded && CGImageGetWidth(padded) == 92 && CGImageGetHeight(padded) == 72);
    uint8_t px[4] = { 0 };
    read_pixel_tl(padded, 0, 0, px);
    assert(px[3] == 0);
    read_pixel_tl(padded, 46, 36, px);
    assert(px[0] >= 235 && px[1] <= 25 && px[2] <= 25 && px[3] == 255);
    CGImageRelease(padded);

    // Shadow only: drops downward (alpha below > alpha symmetrically above).
    assert(hex_wf_compute_layout(60, 40, 1.0, 0, 1, &lay) == 1);
    CGImageRef shadowed = hex_wf_compose_image(win, NULL, &lay);
    assert(shadowed && CGImageGetWidth(shadowed) == 134 && CGImageGetHeight(shadowed) == 114);
    uint8_t above[4] = { 0 }, below[4] = { 0 }, corner[4] = { 0 };
    read_pixel_tl(shadowed, 67, lay.content - 8, above);
    read_pixel_tl(shadowed, 67, lay.content + 40 + 8, below);
    read_pixel_tl(shadowed, 0, 0, corner);
    assert(below[3] > 0 && below[3] > above[3]);
    assert(corner[3] <= 2);
    CGImageRelease(shadowed);

    // Wallpaper + padding + shadow: opaque blue corner, darkened blue below window, red center.
    CGImageRef wp = make_solid_image(16, 8, 20, 80, 220, 255);
    assert(hex_wf_compute_layout(60, 40, 1.0, 48, 1, &lay) == 1);
    CGImageRef framed = hex_wf_compose_image(win, wp, &lay);
    assert(framed && CGImageGetWidth(framed) == 156 && CGImageGetHeight(framed) == 136);
    read_pixel_tl(framed, 2, 2, corner);
    assert(corner[3] == 255 && corner[2] >= 210 && corner[0] <= 30);
    read_pixel_tl(framed, 78, lay.content + 40 + 6, below);
    assert(below[3] == 255 && below[2] < corner[2] - 10);
    read_pixel_tl(framed, 78, 68, px);
    assert(px[3] == 255 && px[0] >= 235 && px[2] <= 25);
    CGImageRelease(framed);
    CGImageRelease(wp);
    CGImageRelease(win);
}

static void test_picker_stale_watchdog(void) {
    uint64_t t0 = 1000000000ull;
    assert(hex_picker_is_stale(0u, t0, t0 + HEX_PICKER_FREEZE_TIMEOUT_NS * 2u, 0, 0, 1) == 0);
    // Phase 1 (freezing / awaiting present): stays alive until deadline, ignores clock skew and unset open_ns.
    assert(hex_picker_is_stale(1u, 0u, t0 + HEX_PICKER_FREEZE_TIMEOUT_NS * 2u, 0, 0, 0) == 0);
    assert(hex_picker_is_stale(1u, t0, t0 - 1u, 0, 0, 0) == 0);
    assert(hex_picker_is_stale(1u, t0, t0 + HEX_PICKER_FREEZE_TIMEOUT_NS - 1u, 0, 0, 0) == 0);
    assert(hex_picker_is_stale(1u, t0, t0 + HEX_PICKER_FREEZE_TIMEOUT_NS, 0, 0, 0) == 1);
    // Phase 2 (visible): stale whenever controller is gone, no panel is visible, or app is hidden.
    assert(hex_picker_is_stale(2u, t0, t0, 1, 1, 0) == 0);
    assert(hex_picker_is_stale(2u, t0, t0, 0, 1, 0) == 1);
    assert(hex_picker_is_stale(2u, t0, t0, 1, 0, 0) == 1);
    assert(hex_picker_is_stale(2u, t0, t0, 1, 1, 1) == 1);
    // Unknown phase is treated as stale.
    assert(hex_picker_is_stale(3u, t0, t0, 1, 1, 0) == 1);
}

int main(void) {
    @autoreleasepool {
        test_picker_stale_watchdog();
        test_timer_and_toolbar_geom();
        test_picker_bar_options_and_drag();
        test_picker_options_state_and_menu();
        test_cursor_info_gating();
        test_desktop_icon_exclusion_plan();
        test_window_framing();
        printf("picker_options_tests: all passed\n");
    }
    return 0;
}
