#import <AppKit/AppKit.h>
#import "hex_host.h"
#import "screen_picker_geom.h"
#import "meeting_capsule_wave.h"
#import "meeting_capsule_anim.h"
#define HEX_PASTE_RDP_HELPER_ONLY 1
#import "paste_mac.m"
#undef HEX_PASTE_RDP_HELPER_ONLY
#ifdef NDEBUG
#undef NDEBUG
#endif
#include <assert.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

// Headless ASan+UBSan regression suite for parity macOS host bridges
// (runtime_mac.m file helpers, shot_editor_mac.m, annot_media_mac.m).
// Opens no audio/video devices, displays no windows, uses mkdtemp under TMPDIR.

static void make_tmp_dir(char *buf, size_t cap) {
    const char *base = getenv("TMPDIR");
    if (!base || !base[0]) base = "/tmp";
    size_t bl = strlen(base);
    while (bl > 1 && base[bl - 1] == '/') bl--;
    int n = snprintf(buf, cap, "%.*s/hx-parity-XXXXXX", (int)bl, base);
    assert(n > 0 && (size_t)n < cap);
    assert(mkdtemp(buf) != NULL);
}

static void rm_rf_dir(const char *dir) {
    @autoreleasepool {
        NSString *p = [NSString stringWithUTF8String:dir];
        if (p) [[NSFileManager defaultManager] removeItemAtPath:p error:nil];
    }
}

static void write_png(const char *path, NSInteger w, NSInteger h) {
    @autoreleasepool {
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
            initWithBitmapDataPlanes:NULL pixelsWide:w pixelsHigh:h bitsPerSample:8
            samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSCalibratedRGBColorSpace
            bitmapFormat:0 bytesPerRow:0 bitsPerPixel:0];
        assert(rep != nil);
        NSData *d = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        assert(d != nil);
        assert([d writeToFile:[NSString stringWithUTF8String:path] atomically:YES]);
    }
}

static void test_file_helpers(const char *dir) {
    char reg[512], sym[512], sub[512], subsym[512], through[512];
    snprintf(reg, sizeof reg, "%s/r.txt", dir);
    snprintf(sym, sizeof sym, "%s/s.txt", dir);
    snprintf(sub, sizeof sub, "%s/sub", dir);
    snprintf(subsym, sizeof subsym, "%s/subsym", dir);
    snprintf(through, sizeof through, "%s/x.txt", subsym);

    assert(mkdir(sub, 0700) == 0);
    assert(symlink(sub, subsym) == 0);
    char real_x[512]; snprintf(real_x, sizeof real_x, "%s/x.txt", sub);
    assert(hex_mac_write_file_private((const uint8_t *)real_x, strlen(real_x), (const uint8_t *)"ok", 2) == 1);
    assert(hex_mac_write_file_private((const uint8_t *)reg, strlen(reg), (const uint8_t *)"hello", 5) == 1);
    struct stat st;
    assert(lstat(reg, &st) == 0 && S_ISREG(st.st_mode) && (st.st_mode & 0777) == 0600);
    assert(hex_mac_write_file_private((const uint8_t *)reg, strlen(reg), (const uint8_t *)"world!", 6) == 1);
    assert(symlink(reg, sym) == 0);
    assert(hex_mac_write_file_private((const uint8_t *)sym, strlen(sym), (const uint8_t *)"no", 2) == 0);
    assert(hex_mac_write_file_private((const uint8_t *)through, strlen(through), (const uint8_t *)"no", 2) == 0);
    assert(hex_mac_write_file_atomic((const uint8_t *)through, strlen(through), (const uint8_t *)"ok", 2, 1024, 1) == 1);
    assert(hex_mac_write_file_atomic((const uint8_t *)sym, strlen(sym), (const uint8_t *)"no", 2, 1024, 1) == 0);
    assert(hex_mac_write_file_atomic((const uint8_t *)dir, strlen(dir), (const uint8_t *)"no", 2, 1024, 1) == 0);
    assert(hex_mac_write_file_private((const uint8_t *)"a/", 2, (const uint8_t *)"x", 1) == 0);
    assert(hex_mac_write_file_private((const uint8_t *)"a\0b", 3, (const uint8_t *)"x", 1) == 0);

    uint64_t di[2] = {0, 0};
    assert(hex_mac_file_stat_dev_ino((const uint8_t *)reg, strlen(reg), di, 2) == 1 && di[1] != 0);
    assert(hex_mac_chmod_private((const uint8_t *)sym, strlen(sym), 0) == 0);
    assert(hex_mac_chmod_private((const uint8_t *)reg, strlen(reg), 0) == 1);
    uint8_t rp[1024];
    assert(hex_mac_realpath((const uint8_t *)reg, strlen(reg), rp, sizeof rp) > 0);
    assert(hex_mac_random_u64() != hex_mac_random_u64());
}

static void test_shot_editor_and_annot_media(const char *dir) {
    char miss[512], bad[512], png[512], sym[512], rendered[512], sheet[512];
    snprintf(miss, sizeof miss, "%s/miss.png", dir);
    snprintf(bad, sizeof bad, "%s/bad.png", dir);
    snprintf(png, sizeof png, "%s/ok.png", dir);
    snprintf(sym, sizeof sym, "%s/sym.png", dir);
    snprintf(rendered, sizeof rendered, "%s/rendered.png", dir);
    snprintf(sheet, sizeof sheet, "%s/sheet.png", dir);

    assert(hex_mac_write_file_private((const uint8_t *)bad, strlen(bad), (const uint8_t *)"nope", 4) == 1);
    write_png(png, 32, 24);
    assert(symlink(png, sym) == 0);

    assert(hex_mac_shot_editor_open((const uint8_t *)miss, strlen(miss)) == 0);
    assert(hex_mac_shot_editor_open((const uint8_t *)bad, strlen(bad)) == 0);
    assert(hex_mac_shot_editor_open((const uint8_t *)sym, strlen(sym)) == 0);
    assert(hex_mac_shot_editor_open((const uint8_t *)dir, strlen(dir)) == 0);
    assert(hex_mac_shot_editor_open((const uint8_t *)"a\0b", 3) == 0);
    assert(hex_mac_shot_editor_is_open() == 0);
    hex_mac_shot_editor_close();
    uint64_t dark = hex_mac_system_is_dark();
    assert(dark == 0 || dark == 1);

    // annot_media_mac.m: reject missing/symlink/NUL, render valid frame + contact sheet
    assert(hex_mac_annot_extract_frame((const uint8_t *)miss, strlen(miss), 0, 640, (const uint8_t *)rendered, strlen(rendered)) == 0);
    assert(hex_mac_annot_extract_frame((const uint8_t *)sym, strlen(sym), 0, 640, (const uint8_t *)rendered, strlen(rendered)) == 0);
    assert(hex_mac_annot_extract_frame((const uint8_t *)"a\0b", 3, 0, 640, (const uint8_t *)rendered, strlen(rendered)) == 0);
    assert(hex_mac_annot_render_frame((const uint8_t *)png, strlen(png), (const uint8_t *)rendered, strlen(rendered), 0.0, 0.0, 1.0, 1.0, NULL, 0, NULL, 0) == 1);
    struct stat st;
    assert(lstat(rendered, &st) == 0 && S_ISREG(st.st_mode) && st.st_size > 0);
    assert(hex_mac_annot_render_frame((const uint8_t *)png, strlen(png), (const uint8_t *)sym, strlen(sym), 0.0, 0.0, 1.0, 1.0, NULL, 0, NULL, 0) == 0);
    char cells[600]; snprintf(cells, sizeof cells, "0\t0\t64\t48\t0:00\t%s\n", png);
    assert(hex_mac_annot_render_contact_sheet(128, 96, (const uint8_t *)cells, strlen(cells), (const uint8_t *)"Sheet", 5, (const uint8_t *)sheet, strlen(sheet)) == 1);
    assert(lstat(sheet, &st) == 0 && S_ISREG(st.st_mode) && st.st_size > 0);
}

static uint8_t *load_rgba(const char *path, size_t *ow, size_t *oh) {
    NSURL *u = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)u, NULL);
    assert(src != NULL);
    CGImageRef img = CGImageSourceCreateImageAtIndex(src, 0, NULL);
    CFRelease(src);
    assert(img != NULL);
    size_t w = CGImageGetWidth(img), h = CGImageGetHeight(img);
    uint8_t *px = (uint8_t *)calloc(w * h, 4);
    assert(px != NULL);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(px, w, h, 8, w * 4, cs, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    assert(ctx != NULL);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), img);
    CGContextRelease(ctx);
    CGImageRelease(img);
    *ow = w; *oh = h;
    return px;
}

static size_t count_dark_in_rect(const uint8_t *px, size_t w, size_t x0, size_t y0, size_t x1, size_t y1) {
    size_t n = 0;
    for (size_t y = y0; y < y1; y++) {
        for (size_t x = x0; x < x1; x++) {
            const uint8_t *p = px + (y * w + x) * 4;
            if (p[0] < 45 && p[1] < 45 && p[2] < 45) n++;
        }
    }
    return n;
}

static void test_annot_badges_non_occluding(const char *dir) {
    @autoreleasepool {
        char bg_png[512], out1[512], out2[512], out5[512];
        snprintf(bg_png, sizeof bg_png, "%s/green.png", dir);
        snprintf(out1, sizeof out1, "%s/badge1.png", dir);
        snprintf(out2, sizeof out2, "%s/badge2.png", dir);
        snprintf(out5, sizeof out5, "%s/badge5.png", dir);
        const size_t W = 300, H = 200;
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef ctx = CGBitmapContextCreate(NULL, W, H, 8, 0, cs, kCGImageAlphaNoneSkipLast | kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(cs);
        CGContextSetRGBFillColor(ctx, 0.0, 0.8, 0.0, 1.0);
        CGContextFillRect(ctx, CGRectMake(0, 0, W, H));
        CGImageRef img = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        CGImageDestinationRef dst = CGImageDestinationCreateWithURL(
            (__bridge CFURLRef)[NSURL fileURLWithPath:[NSString stringWithUTF8String:bg_png]],
            CFSTR("public.png"), 1, NULL);
        CGImageDestinationAddImage(dst, img, NULL);
        assert(CGImageDestinationFinalize(dst));
        CFRelease(dst);
        CGImageRelease(img);

        // 1. Center box [120..180, 80..120]: badge lands outside top-left, box interior untouched.
        const char *b1 = "1\t0.4\t0.4\t0.6\t0.6\n";
        assert(hex_mac_annot_render_frame((const uint8_t *)bg_png, strlen(bg_png),
            (const uint8_t *)out1, strlen(out1), 0, 0, 1, 1, NULL, 0, (const uint8_t *)b1, strlen(b1)) == 1);
        size_t ow = 0, oh = 0;
        uint8_t *px1 = load_rgba(out1, &ow, &oh);
        assert(ow == W && oh == H);
        assert(count_dark_in_rect(px1, W, 120, 80, 180, 120) == 0);
        size_t one_dark = count_dark_in_rect(px1, W, 90, 50, 120, 80);
        assert(one_dark > 100);
        free(px1);

        // 2. Top-left clipped box [3..30, 2..20]: badge flips to bottom-right outside the box.
        const char *b2 = "1\t0.01\t0.01\t0.10\t0.10\n";
        assert(hex_mac_annot_render_frame((const uint8_t *)bg_png, strlen(bg_png),
            (const uint8_t *)out2, strlen(out2), 0, 0, 1, 1, NULL, 0, (const uint8_t *)b2, strlen(b2)) == 1);
        uint8_t *px2 = load_rgba(out2, &ow, &oh);
        assert(count_dark_in_rect(px2, W, 0, 0, 30, 20) == 0);
        assert(count_dark_in_rect(px2, W, 30, 20, 62, 52) > 100);
        free(px2);

        // 3. Five identical dot boxes at center: all 5 badges placed without stacking onto one circle.
        const char *b5 = "1\t0.5\t0.5\t0.5\t0.5\n2\t0.5\t0.5\t0.5\t0.5\n3\t0.5\t0.5\t0.5\t0.5\n4\t0.5\t0.5\t0.5\t0.5\n5\t0.5\t0.5\t0.5\t0.5\n";
        assert(hex_mac_annot_render_frame((const uint8_t *)bg_png, strlen(bg_png),
            (const uint8_t *)out5, strlen(out5), 0, 0, 1, 1, NULL, 0, (const uint8_t *)b5, strlen(b5)) == 1);
        uint8_t *px5 = load_rgba(out5, &ow, &oh);
        size_t five_dark = count_dark_in_rect(px5, W, 0, 0, W, H);
        assert(five_dark > one_dark * 4);
        assert(count_dark_in_rect(px5, W, 149, 99, 152, 102) == 0);
        free(px5);
    }
}

#import "annot_media_tests.h"

static void test_picker_geom(void) {
    double x = 0, y = 0, w = 0, h = 0;
    // Non-finite inputs and zero-area clicks are rejected.
    assert(hex_picker_finalize_rect(NAN, 10, 20, 20, 1000, 800, 0, &x, &y, &w, &h) == 0);
    assert(hex_picker_finalize_rect(10, 10, 20, INFINITY, 1000, 800, 1, &x, &y, &w, &h) == 0);
    assert(hex_picker_finalize_rect(100, 100, 100, 100, 1000, 800, 0, &x, &y, &w, &h) == 0);
    assert(hex_picker_finalize_rect(100, 100, 100, 150, 1000, 800, 0, &x, &y, &w, &h) == 0);
    assert(hex_picker_finalize_rect(100, 100, 150, 100, 1000, 800, 1, &x, &y, &w, &h) == 0);
    // Tiny 1x1 and 3x5 screenshot/OCR drags are accepted verbatim.
    assert(hex_picker_finalize_rect(10, 20, 11, 21, 1000, 800, 0, &x, &y, &w, &h) == 1);
    assert(x == 10.0 && y == 20.0 && w == 1.0 && h == 1.0);
    assert(hex_picker_finalize_rect(50, 50, 47, 45, 1000, 800, 0, &x, &y, &w, &h) == 1);
    assert(x == 47.0 && y == 45.0 && w == 3.0 && h == 5.0);
    // Small recording drag snaps to 36x36 from press point in drag direction.
    assert(hex_picker_finalize_rect(240, 160, 262, 178, 1000, 800, 1, &x, &y, &w, &h) == 1);
    assert(x == 240.0 && y == 160.0 && w == 36.0 && h == 36.0);
    assert(hex_picker_finalize_rect(240, 160, 230, 150, 1000, 800, 1, &x, &y, &w, &h) == 1);
    assert(x == 204.0 && y == 124.0 && w == 36.0 && h == 36.0);
    // Near-edge recording drag shifts inward to stay within display bounds.
    assert(hex_picker_finalize_rect(990, 790, 995, 795, 1000, 800, 1, &x, &y, &w, &h) == 1);
    assert(x == 964.0 && y == 764.0 && w == 36.0 && h == 36.0);
    assert(hex_picker_finalize_rect(5, 5, 2, 2, 1000, 800, 1, &x, &y, &w, &h) == 1);
    assert(x == 0.0 && y == 0.0 && w == 36.0 && h == 36.0);
    // Click vs zero-height/zero-width drag (1D drag must not trigger full-display Record).
    assert(hex_picker_is_click(100, 100, 100, 100, 1000, 800) == 1);
    assert(hex_picker_is_click(100, 100, 100, 100.5, 1000, 800) == 1);
    assert(hex_picker_is_click(100, 100, 200, 100, 1000, 800) == 0);
    assert(hex_picker_is_click(100, 100, 100, 200, 1000, 800) == 0);
}

static void test_picker_ocr_tag_geom(void) {
    // Visibility and floating W x H / coordinate badge suppression (Hex #4320).
    for (uint64_t m = 0; m <= 4; m++) {
        int is_ocr = (m == HEX_PICKER_MODE_OCR) ? 1 : 0;
        assert(hex_picker_show_ocr_tag(m, 1, 0) == is_ocr);
        assert(hex_picker_show_ocr_tag(m, 0, 0) == 0);
        assert(hex_picker_show_ocr_tag(m, 1, 1) == 0);
        assert(hex_picker_show_ocr_tag(m, 0, 1) == 0);
        assert(hex_picker_show_floating_badge(m) == (is_ocr ? 0 : 1));
    }

    const double sw = 960.0, sh = 600.0;
    const double off = HEX_PICKER_OCR_TAG_OFFSET;
    const double tw = HEX_PICKER_OCR_TAG_W;
    const double th = HEX_PICKER_OCR_TAG_H;
    const double margin = HEX_PICKER_BADGE_MARGIN;
    double x = 0, y = 0, w = 0, h = 0;
    double px = 0, py = 0, pw = 0, ph = 0;

    // Idle center: sits bottom-right of the pointer (top-left coords).
    hex_picker_ocr_tag_rect_tl(480, 300, 480, 300, 0, 0, 0, sw, sh, &x, &y, &w, &h);
    assert(x == 480 + off && y == 300 + off && w == tw && h == th);

    // Press (drag active, pointer == drag origin): zero jump from idle, including near edges.
    hex_picker_ocr_tag_rect_tl(480, 300, 480, 300, 1, 480, 300, sw, sh, &px, &py, &pw, &ph);
    assert(px == x && py == y && pw == w && ph == h);
    hex_picker_ocr_tag_rect_tl(955, 595, 955, 595, 0, 0, 0, sw, sh, &x, &y, &w, &h);
    hex_picker_ocr_tag_rect_tl(955, 595, 955, 595, 1, 955, 595, sw, sh, &px, &py, &pw, &ph);
    assert(x == 955 - off - tw && y == 595 - off - th);
    assert(px == x && py == y && pw == w && ph == h);

    // Forward drag (right and down): stays bottom-right, outside the selection.
    hex_picker_ocr_tag_rect_tl(560, 380, 560, 380, 1, 180, 120, sw, sh, &x, &y, &w, &h);
    assert(x == 560 + off && y == 380 + off);

    // Backward drag: left only, up only, and both flip outside the selection.
    hex_picker_ocr_tag_rect_tl(200, 380, 200, 380, 1, 480, 300, sw, sh, &x, &y, &w, &h);
    assert(x == 200 - off - tw && y == 380 + off);
    hex_picker_ocr_tag_rect_tl(560, 150, 560, 150, 1, 480, 300, sw, sh, &x, &y, &w, &h);
    assert(x == 560 + off && y == 150 - off - th);
    hex_picker_ocr_tag_rect_tl(200, 150, 200, 150, 1, 480, 300, sw, sh, &x, &y, &w, &h);
    assert(x == 200 - off - tw && y == 150 - off - th);

    // Exact right/bottom edge flip boundaries (idle and forward drag).
    int fx = -1, fy = -1;
    double rx_edge = sw - margin - (off + tw);
    double by_edge = sh - margin - (off + th);
    hex_picker_ocr_tag_flip(rx_edge, by_edge, 1, 100, 100, sw, sh, &fx, &fy);
    assert(fx == 0 && fy == 0);
    hex_picker_ocr_tag_flip(rx_edge + 0.5, by_edge + 0.5, 1, 100, 100, sw, sh, &fx, &fy);
    assert(fx == 1 && fy == 1);

    // Exact left/top edge flip-back boundaries during backward drag.
    double lx_edge = margin + off + tw;
    double ty_edge = margin + off + th;
    hex_picker_ocr_tag_flip(lx_edge, ty_edge, 1, 480, 300, sw, sh, &fx, &fy);
    assert(fx == 1 && fy == 1);
    hex_picker_ocr_tag_flip(lx_edge - 0.5, ty_edge - 0.5, 1, 480, 300, sw, sh, &fx, &fy);
    assert(fx == 0 && fy == 0);
    hex_picker_ocr_tag_flip(10.0, 10.0, 1, 480, 300, sw, sh, &fx, &fy);
    assert(fx == 0 && fy == 0);

    // Non-finite drag origin does not trigger a backward flip.
    hex_picker_ocr_tag_flip(200.0, 150.0, 1, NAN, INFINITY, sw, sh, &fx, &fy);
    assert(fx == 0 && fy == 0);
}

static void test_rdp_bundle_matching(void) {
    assert(hex_is_remote_desktop_bundle_cstr("com.microsoft.rdc.macos"));
    assert(hex_is_remote_desktop_bundle_cstr("COM.MICROSOFT.RDC.MACOS"));
    assert(hex_is_remote_desktop_bundle_cstr("com.microsoft.windowsapp"));
    assert(hex_is_remote_desktop_bundle_cstr("COM.MICROSOFT.WINDOWSAPP"));
    assert(hex_is_remote_desktop_bundle_cstr("com.apple.ScreenSharing"));
    assert(hex_is_remote_desktop_bundle_cstr("com.apple.screensharing"));
    assert(hex_is_remote_desktop_bundle_cstr("COM.APPLE.SCREENSHARING"));
    assert(!hex_is_remote_desktop_bundle_cstr(NULL));
    assert(!hex_is_remote_desktop_bundle_cstr(""));
    assert(!hex_is_remote_desktop_bundle_cstr("com.apple.Terminal"));
    assert(!hex_is_remote_desktop_bundle_cstr("com.apple.Safari"));
    assert(!hex_is_remote_desktop_bundle_cstr("com.apple.ScreenSharing.beta"));
    assert(!hex_is_remote_desktop_bundle_cstr("com.microsoft.rdc.macos.beta"));
    assert(!hex_is_remote_desktop_bundle_cstr("com.microsoft.Word"));
    assert(!hex_is_remote_desktop_bundle_cstr(" com.apple.ScreenSharing"));
}

static void test_meeting_capsule_anim_and_wave(void) {
    // 1. Track width-lead + smooth momentum-preserving retarget + settle.
    CapStage st;
    cap_stage_begin_enter(&st, 150.0f, 36.0f, 14.0f, 78.0f, 0, false, false);
    assert(st.initialized && st.presence.x == 0.0f && st.w.x == 150.0f && st.h.x == 36.0f);
    assert(fabsf(cap_stage_scale(&st) - CAP_PRESENCE_SCALE) < 1e-4f);
    bool moving = false;
    for (int i = 0; i < 120; i++) {
        moving = cap_stage_step(&st, 1.0f / 120.0f, 150.0f, 36.0f, 14.0f, 78.0f, 1.0f, 0, false, false);
    }
    assert(!moving && fabsf(st.presence.x - 1.0f) < 1e-3f && fabsf(cap_stage_scale(&st) - 1.0f) < 1e-4f);

    // 2. Open: width leads height (WIDTH_LEAD = 0.82), rows stagger in, veil appears while travelling.
    for (int i = 0; i < 10; i++) {
        moving = cap_stage_step(&st, 1.0f / 120.0f, 252.0f, 244.0f, 14.0f, 180.0f, 1.0f, 6, false, false);
    }
    assert(moving);
    float wp = (st.w.x - 150.0f) / (252.0f - 150.0f);
    float hp = (st.h.x - 36.0f) / (244.0f - 36.0f);
    assert(wp > hp + 0.05f);
    assert(st.rows[0].x > st.rows[4].x);
    assert(st.veil_x > 0.5f && st.veil_y > 0.5f);

    // Mid-flight reversal bends velocity instead of snapping direction in one step.
    float vh_before = st.h.v;
    assert(vh_before > 100.0f);
    (void)cap_stage_step(&st, 1.0f / 120.0f, 150.0f, 36.0f, 14.0f, 78.0f, 1.0f, 0, false, false);
    assert(st.h.v > 0.0f && st.h.ease > 0.0f);
    for (int i = 0; i < 240; i++) {
        moving = cap_stage_step(&st, 1.0f / 120.0f, 150.0f, 36.0f, 14.0f, 78.0f, 1.0f, 0, false, false);
    }
    assert(!moving && fabsf(st.w.x - 150.0f) < 0.1f && fabsf(st.h.x - 36.0f) < 0.1f && st.veil_x == 0.0f && st.veil_y == 0.0f);

    // 3. Offer page split crosses at 0.69 (0.5 under Reduce Motion).
    bool rules = false;
    st.offer_t = cap_track_at(0.5f);
    float a_ask = cap_stage_offer_page(&st, &rules);
    assert(!rules && a_ask > 0.3f && a_ask <= 1.0f);
    st.offer_t = cap_track_at(0.85f);
    float a_rules = cap_stage_offer_page(&st, &rules);
    assert(rules && a_rules > 0.5f && a_rules <= 1.0f);

    // 4. Reduce Motion snaps outline, keeps scale 1.0, zeroes veil, splits offer at 0.5.
    (void)cap_stage_step(&st, 1.0f / 60.0f, 252.0f, 244.0f, 14.0f, 180.0f, 0.5f, 6, true, true);
    assert(st.w.x == 252.0f && st.h.x == 244.0f && cap_stage_scale(&st) == 1.0f && st.veil_x == 0.0f);
    st.offer_t = cap_track_at(0.6f);
    (void)cap_stage_offer_page(&st, &rules);
    assert(rules);

    // 5. Throw/glide physics: velocity window, coast prediction, mid-glide catch, settle.
    CapThrow th;
    cap_throw_reset(&th);
    cap_throw_press(&th, 1.00, 100.0f, 200.0f);
    cap_throw_sample(&th, 1.02, 140.0f, 210.0f);
    cap_throw_sample(&th, 1.04, 180.0f, 220.0f);
    float vx = 0.0f, vy = 0.0f, cdx = 0.0f, cdy = 0.0f;
    cap_throw_velocity(&th, &vx, &vy);
    assert(fabsf(vx - 2000.0f) < 5.0f && fabsf(vy - 500.0f) < 5.0f);
    cap_throw_coast(vx, vy, &cdx, &cdy);
    assert(cdx > 900.0f && cdy > 200.0f);
    cap_throw_start_glide(&th, 180.0f, 220.0f, vx, vy, 2000.0f, 900.0f, 1);
    assert(cap_throw_step_glide(&th, 1.0f / 120.0f));
    assert(th.x > 180.0f && th.y > 220.0f);
    // Press catches mid-glide and clears velocity.
    cap_throw_press(&th, 1.06, th.x, th.y);
    assert(!th.gliding && th.vx == 0.0f && th.vy == 0.0f);
    cap_throw_start_glide(&th, 500.0f, 400.0f, 800.0f, -200.0f, 12.0f, 12.0f, 2);
    for (int i = 0; i < 300; i++) {
        if (!cap_throw_step_glide(&th, 1.0f / 120.0f)) break;
    }
    assert(!th.gliding && fabsf(th.x - 12.0f) < 0.01f && fabsf(th.y - 12.0f) < 0.01f);

    // 6. Waveform span resize preserves dot phosphor anchored to held edge.
    HexDotScope *ws = (HexDotScope *)calloc(1, sizeof(HexDotScope));
    assert(ws != NULL);
    hex_wave_reset(ws, 78.0f, true);
    int old_cols = ws->columns;
    assert(old_cols > 10);
    ws->dots_power[4 * old_cols + (old_cols - 1)] = 0.77f;
    ws->head[0][2 * old_cols + (old_cols - 2)] = 0.42f;
    hex_wave_update_span(ws, 180.0f, true);
    int new_cols = ws->columns;
    assert(new_cols > old_cols);
    assert(fabsf(ws->dots_power[4 * new_cols + (new_cols - 1)] - 0.77f) < 1e-5f);
    assert(fabsf(ws->head[0][2 * new_cols + (new_cols - 2)] - 0.42f) < 1e-5f);
    // Shrink anchored left preserves leftmost column.
    ws->dots_power[3 * new_cols + 0] = 0.91f;
    hex_wave_update_span(ws, 78.0f, false);
    assert(fabsf(ws->dots_power[3 * ws->columns + 0] - 0.91f) < 1e-5f);
    free(ws);
}

int main(void) {
    char dir[256];
    make_tmp_dir(dir, sizeof dir);
    test_file_helpers(dir);
    test_shot_editor_and_annot_media(dir);
    test_annot_badges_non_occluding(dir);
    test_annot_media_batch_async(dir);
    test_picker_geom();
    test_picker_ocr_tag_geom();
    test_rdp_bundle_matching();
    test_meeting_capsule_anim_and_wave();
    rm_rf_dir(dir);
    printf("ok: 7 parity native host suites (ASan + UBSan)\n");
    return 0;
}
