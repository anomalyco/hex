// Headless unit tests for screen_ocr_mac.m and screen_ocr_mac.h (no screen capture,
// no windows, no display wake; Vision runs only on a synthetic temp PNG).
#import "hex_host.h"
#import "screen_ocr_mac.h"
#import "screen_picker_geom.h"
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#include <assert.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static uint64_t g_fake_now_ns = 1000000000ULL;
static uint32_t g_wake_count = 0;
static uint32_t g_discard_count = 0;
static uint32_t g_take_count = 0;
static uint32_t g_preflight_count = 0;

uint64_t hex_mac_now_ns(void) { return g_fake_now_ns; }
void hex_mac_wake_ui(void) { __atomic_fetch_add(&g_wake_count, 1u, __ATOMIC_RELAXED); }

CGImageRef hex_mac_picker_take_frozen_image(uint64_t mode, uint64_t display_id,
                                            CGRect global_rect_cg, uint64_t scale_1x) {
    (void)mode;
    (void)display_id;
    (void)global_rect_cg;
    (void)scale_1x;
    __atomic_fetch_add(&g_take_count, 1u, __ATOMIC_RELAXED);
    return NULL;
}

void hex_mac_picker_discard_frozen_images(void) {
    __atomic_fetch_add(&g_discard_count, 1u, __ATOMIC_RELAXED);
}

CGImageRef hex_screen_capture_image_for_ocr(uint64_t mode, uint64_t display_or_wid,
                                            double x, double y, double w, double h) {
    (void)mode;
    (void)display_or_wid;
    (void)x;
    (void)y;
    (void)w;
    (void)h;
    return NULL;
}

// Screen Recording always reads as denied, so any dependence on it shows up as DENIED.
static bool test_preflight_screen_capture(void) {
    __atomic_fetch_add(&g_preflight_count, 1u, __ATOMIC_RELAXED);
    return false;
}
#define CGPreflightScreenCaptureAccess test_preflight_screen_capture

#import "screen_ocr_mac.m"

static void reset_ocr_state(void) {
    pthread_mutex_lock(&g_ocr_mu);
    hex_ocr_clear_slot_locked();
    memset(&g_ocr, 0, sizeof(g_ocr));
    pthread_mutex_unlock(&g_ocr_mu);
    g_fake_now_ns = 1000000000ULL;
    g_wake_count = 0;
    g_discard_count = 0;
    g_take_count = 0;
    g_preflight_count = 0;
}

static void test_format_error_depth_and_privacy(void) {
    assert([hex_ocr_format_error(nil) isEqualToString:@"unknown:0"]);

    NSError *e3 = [NSError errorWithDomain:@"com.example.depth3" code:99
                                  userInfo:@{ NSLocalizedDescriptionKey: @"SECRET_DESC_3" }];
    NSError *e2 = [NSError errorWithDomain:@"E5RT" code:13
                                  userInfo:@{
                                      NSLocalizedDescriptionKey: @"SECRET_DESC_2",
                                      NSFilePathErrorKey: @"/private/secret/path.png",
                                      NSUnderlyingErrorKey: e3,
                                  }];
    NSError *e1 = [NSError errorWithDomain:@"com.apple.appleneuralengine" code:16
                                  userInfo:@{
                                      NSLocalizedDescriptionKey: @"SECRET_DESC_1",
                                      NSUnderlyingErrorKey: e2,
                                  }];
    NSError *e0 = [NSError errorWithDomain:@"com.apple.Vision" code:-7
                                  userInfo:@{
                                      NSLocalizedDescriptionKey: @"SECRET_DESC_0",
                                      NSUnderlyingErrorKey: e1,
                                  }];

    NSString *fmt = hex_ocr_format_error(e0);
    assert([fmt isEqualToString:@"com.apple.Vision:-7->com.apple.appleneuralengine:16->E5RT:13"]);
    assert([fmt rangeOfString:@"depth3"].location == NSNotFound);
    assert([fmt rangeOfString:@"SECRET"].location == NSNotFound);
    assert([fmt rangeOfString:@"secret"].location == NSNotFound);

    // Non-NSError underlying value stops cleanly.
    NSError *weird = [NSError errorWithDomain:@"com.example.top" code:1
                                     userInfo:@{ NSUnderlyingErrorKey: @"not-an-error" }];
    assert([hex_ocr_format_error(weird) isEqualToString:@"com.example.top:1"]);

    // Empty domain falls back to "unknown".
    NSError *empty_dom = [NSError errorWithDomain:@"" code:4 userInfo:nil];
    assert([hex_ocr_format_error(empty_dom) isEqualToString:@"unknown:4"]);
}

static void test_gate_cold_window_and_timeouts(void) {
    uint64_t t0 = 5000000000ULL;
    HexOcrGate g = {0};
    assert(hex_ocr_gate_is_cold(&g, t0));
    assert(!hex_ocr_gate_prewarm_waiting(&g, t0));
    assert(hex_ocr_gate_timeout_ns(true) == 45ULL * 1000000000ULL);
    assert(hex_ocr_gate_timeout_ns(false) == 10ULL * 1000000000ULL);

    hex_ocr_gate_start_prewarm(&g, t0);
    assert(hex_ocr_gate_is_cold(&g, t0));
    assert(hex_ocr_gate_prewarm_waiting(&g, t0));
    assert(hex_ocr_gate_prewarm_waiting(&g, t0 + HEX_OCR_PREWARM_CUTOFF_NS - 1));
    assert(!hex_ocr_gate_prewarm_waiting(&g, t0 + HEX_OCR_PREWARM_CUTOFF_NS));
    assert(hex_ocr_gate_is_cold(&g, t0 + HEX_OCR_COLD_WINDOW_NS - 1));
    assert(!hex_ocr_gate_is_cold(&g, t0 + HEX_OCR_COLD_WINDOW_NS));
    assert(!hex_ocr_gate_is_cold(&g, t0 + HEX_OCR_COLD_WINDOW_NS + 1000000000ULL));

    HexOcrGate g_pw = {0};
    hex_ocr_gate_start_prewarm(&g_pw, t0);
    hex_ocr_gate_finish_prewarm(&g_pw);
    assert(g_pw.prewarm_done);
    assert(!hex_ocr_gate_is_cold(&g_pw, t0 + 1000));
    assert(!hex_ocr_gate_prewarm_waiting(&g_pw, t0 + 1000));

    HexOcrGate g_req = {0};
    hex_ocr_gate_start_prewarm(&g_req, t0);
    hex_ocr_gate_mark_finished(&g_req);
    assert(!g_req.prewarm_done);
    assert(!hex_ocr_gate_is_cold(&g_req, t0 + 1000));
}

static void test_session_lock_dict(void) {
    assert(hex_ocr_dict_is_locked(NULL));
    assert(!hex_ocr_dict_is_locked((__bridge CFDictionaryRef)@{}));
    assert(hex_ocr_dict_is_locked((__bridge CFDictionaryRef)@{ @"CGSSessionScreenIsLocked": @YES }));
    assert(!hex_ocr_dict_is_locked((__bridge CFDictionaryRef)@{ @"CGSSessionScreenIsLocked": @NO }));
    assert(hex_ocr_dict_is_locked((__bridge CFDictionaryRef)@{
        (__bridge NSString *)kCGSessionOnConsoleKey: @NO
    }));
    assert(!hex_ocr_dict_is_locked((__bridge CFDictionaryRef)@{
        @"CGSSessionScreenIsLocked": @NO,
        (__bridge NSString *)kCGSessionOnConsoleKey: @YES,
    }));
}

static void test_dpi_for_scale(void) {
    assert(hex_screen_dpi_for_scale(2.0, 1u) == 72.0);
    assert(hex_screen_dpi_for_scale(1.0, 0u) == 72.0);
    assert(hex_screen_dpi_for_scale(1.5, 0u) == 108.0);
    assert(hex_screen_dpi_for_scale(2.0, 0u) == 144.0);
    assert(hex_screen_dpi_for_scale(3.0, 0u) == 216.0);
    assert(hex_screen_dpi_for_scale(0.5, 0u) == 72.0);
    assert(hex_screen_dpi_for_scale(0.0, 0u) == 72.0);
    assert(hex_screen_dpi_for_scale(-2.0, 0u) == 72.0);
    assert(hex_screen_dpi_for_scale(NAN, 0u) == 72.0);
    assert(hex_screen_dpi_for_scale(INFINITY, 0u) == 72.0);
    assert(hex_screen_dpi_for_scale(8.0, 0u) == 576.0);
    assert(hex_screen_dpi_for_scale(12.0, 0u) == 576.0);
}

static void test_invalid_image_fixture_and_headless_prewarm(void) {
    reset_ocr_state();
    int32_t fb = 99;
    NSString *err = nil;
    assert(hex_ocr_recognize_image(NULL, &fb, &err) == nil);
    assert(fb == 0);
    assert([err isEqualToString:@"invalid-image"]);

    CGImageRef fixture = hex_ocr_make_synthetic_fixture();
    assert(fixture != NULL);
    assert(CGImageGetWidth(fixture) == 520);
    assert(CGImageGetHeight(fixture) == 96);
    CGImageRelease(fixture);

    // Without NSApp, prewarm must be a no-op and never mark prewarm_started.
    assert(NSApp == nil);
    assert(hex_mac_screen_ocr_prewarm() == 0u);
    assert(!g_ocr.gate.prewarm_started);
    assert(hex_mac_screen_ocr_is_cold() == 1u);
}

static void test_slot_poll_timeout_cancel_and_truncation(void) {
    reset_ocr_state();
    uint8_t buf[64] = {0};
    uint64_t st = 0;

    // Unknown job returns CANCELLED.
    assert(hex_mac_screen_ocr_poll(0, buf, sizeof(buf), &st, 1) == 0 && st == HEX_OCR_STATUS_CANCELLED);
    assert(hex_mac_screen_ocr_poll(42, buf, sizeof(buf), &st, 1) == 0 && st == HEX_OCR_STATUS_CANCELLED);

    // Simulate active cold job (45 s deadline).
    pthread_mutex_lock(&g_ocr_mu);
    g_ocr.active_id = 7;
    g_ocr.active_cold = true;
    g_ocr.deadline_ns = g_fake_now_ns + HEX_OCR_COLD_TIMEOUT_NS;
    g_ocr.in_flight = 1;
    assert(!hex_ocr_can_start_locked());
    pthread_mutex_unlock(&g_ocr_mu);

    // Starting while active is refused as busy and discards any staged frozen snapshot.
    assert(hex_mac_screen_ocr_start(0, 0, 0, 10, 10) == 0u);
    assert(g_discard_count == 1u);

    // Pending before 45 s, times out at 45 s.
    g_fake_now_ns += HEX_OCR_COLD_TIMEOUT_NS - 1;
    assert(hex_mac_screen_ocr_poll(7, buf, sizeof(buf), &st, 1) == 0 && st == HEX_OCR_STATUS_PENDING);
    g_fake_now_ns += 1;
    assert(hex_mac_screen_ocr_poll(7, buf, sizeof(buf), &st, 1) == 0 && st == HEX_OCR_STATUS_TIMED_OUT);
    assert(g_ocr.active_id == 0 && g_ocr.in_flight == 1);

    // Late completion of timed-out job is discarded without waking UI and releases in_flight.
    NSData *late = [@"late" dataUsingEncoding:NSUTF8StringEncoding];
    hex_ocr_finish_job(7, HEX_OCR_STATUS_OK, late);
    assert(g_ocr.in_flight == 0 && g_wake_count == 0);

    // Worker cap refuses start when HEX_OCR_MAX_WORKERS abandoned workers are still running.
    pthread_mutex_lock(&g_ocr_mu);
    g_ocr.in_flight = HEX_OCR_MAX_WORKERS;
    assert(!hex_ocr_can_start_locked());
    g_ocr.in_flight = 1;
    assert(hex_ocr_can_start_locked());
    // Active job completes with UTF-8 multibyte text and truncates safely.
    g_ocr.active_id = 8;
    g_ocr.deadline_ns = g_fake_now_ns + HEX_OCR_WARM_TIMEOUT_NS;
    pthread_mutex_unlock(&g_ocr_mu);

    NSData *utf8 = [@"caf\u00e9!" dataUsingEncoding:NSUTF8StringEncoding]; // 6 bytes: c a f C3 A9 !
    hex_ocr_finish_job(8, HEX_OCR_STATUS_OK, utf8);
    assert(g_wake_count == 1 && g_ocr.in_flight == 0);
    uint64_t n = hex_mac_screen_ocr_poll(8, buf, 4, &st, 1);
    assert(n == 3 && st == HEX_OCR_STATUS_TRUNCATED && memcmp(buf, "caf", 3) == 0);
    // Consumed: second poll is CANCELLED.
    assert(hex_mac_screen_ocr_poll(8, buf, sizeof(buf), &st, 1) == 0 && st == HEX_OCR_STATUS_CANCELLED);

    // Cancel clears matching job only.
    pthread_mutex_lock(&g_ocr_mu);
    g_ocr.active_id = 9;
    g_ocr.deadline_ns = g_fake_now_ns + HEX_OCR_WARM_TIMEOUT_NS;
    pthread_mutex_unlock(&g_ocr_mu);
    assert(hex_mac_screen_ocr_cancel(99) == 0u);
    assert(hex_mac_screen_ocr_cancel(9) == 1u);
    assert(hex_mac_screen_ocr_poll(9, buf, sizeof(buf), &st, 1) == 0 && st == HEX_OCR_STATUS_CANCELLED);
}

// Passes the path without a trailing NUL so ASan catches any overread.
static uint64_t start_image_ocr(NSString *path) {
    NSData *bytes = [path dataUsingEncoding:NSUTF8StringEncoding];
    uint8_t *copy = (uint8_t *)malloc(bytes.length);
    assert(copy != NULL);
    memcpy(copy, bytes.bytes, bytes.length);
    uint64_t job_id = hex_mac_image_ocr_start(copy, (uint64_t)bytes.length);
    free(copy);
    return job_id;
}

static void wait_workers_idle(void) {
    for (int i = 0; i < 6000; i++) {
        pthread_mutex_lock(&g_ocr_mu);
        uint32_t in_flight = g_ocr.in_flight;
        pthread_mutex_unlock(&g_ocr_mu);
        if (in_flight == 0) return;
        usleep(10000);
    }
    assert(!"OCR worker did not finish");
}

// The fake clock never advances, so the wait is bounded by the worker drain instead.
static uint64_t await_ocr(uint64_t job_id, uint8_t *buf, uint64_t cap, uint64_t *len) {
    wait_workers_idle();
    uint64_t st = HEX_OCR_STATUS_PENDING;
    uint64_t n = hex_mac_screen_ocr_poll(job_id, buf, cap, &st, 1);
    if (len) *len = n;
    return st;
}

static void assert_wakes(uint32_t want) {
    for (int i = 0; i < 500 && __atomic_load_n(&g_wake_count, __ATOMIC_RELAXED) < want; i++) usleep(2000);
    assert(__atomic_load_n(&g_wake_count, __ATOMIC_RELAXED) == want);
}

static void assert_picker_and_permission_untouched(void) {
    assert(g_discard_count == 0u && g_take_count == 0u && g_preflight_count == 0u);
}

static NSString *temp_image_path(void) {
    NSString *name = [NSString stringWithFormat:@"screen-ocr-test-%@.png", [NSUUID UUID].UUIDString];
    return [NSTemporaryDirectory() stringByAppendingPathComponent:name];
}

static void write_png(CGImageRef image, NSString *path) {
    NSURL *url = [NSURL fileURLWithPath:path isDirectory:NO];
    CGImageDestinationRef dst = CGImageDestinationCreateWithURL(
        (__bridge CFURLRef)url, CFSTR("public.png"), 1, NULL);
    assert(dst != NULL);
    CGImageDestinationAddImage(dst, image, NULL);
    bool ok = CGImageDestinationFinalize(dst);
    CFRelease(dst);
    assert(ok);
}

static void test_image_ocr_rejects_invalid_paths_and_busy(void) {
    reset_ocr_state();
    const char *valid = "/nonexistent/hex-ocr.png";
    uint64_t valid_len = (uint64_t)strlen(valid);
    static const uint8_t embedded_nul[] = { '/', 'a', 0, 'b', '.', 'p', 'n', 'g' };
    static const uint8_t bad_utf8[] = { '/', 0xC3, 0x28, '.', 'p', 'n', 'g' };
    uint8_t too_long[4097];
    memset(too_long, 'a', sizeof(too_long));
    too_long[0] = '/';

    // Check both an idle slot and a busy one, where screen OCR would discard picker snapshots.
    for (uint64_t active = 0; active <= 7; active += 7) {
        pthread_mutex_lock(&g_ocr_mu);
        g_ocr.active_id = active;
        g_ocr.deadline_ns = active ? g_fake_now_ns + HEX_OCR_WARM_TIMEOUT_NS : 0;
        g_ocr.in_flight = active ? 1 : 0;
        HexOcrState before = g_ocr;
        pthread_mutex_unlock(&g_ocr_mu);

        assert(hex_mac_image_ocr_start(NULL, valid_len) == 0u);
        assert(hex_mac_image_ocr_start((const uint8_t *)valid, 0) == 0u);
        assert(hex_mac_image_ocr_start(too_long, sizeof(too_long)) == 0u);
        assert(hex_mac_image_ocr_start((const uint8_t *)valid, UINT64_MAX) == 0u);
        assert(hex_mac_image_ocr_start(embedded_nul, sizeof(embedded_nul)) == 0u);
        assert(hex_mac_image_ocr_start(bad_utf8, sizeof(bad_utf8)) == 0u);
        if (active) assert(hex_mac_image_ocr_start((const uint8_t *)valid, valid_len) == 0u);

        pthread_mutex_lock(&g_ocr_mu);
        assert(g_ocr.active_id == before.active_id && g_ocr.next_id == before.next_id);
        assert(g_ocr.deadline_ns == before.deadline_ns && g_ocr.in_flight == before.in_flight);
        pthread_mutex_unlock(&g_ocr_mu);
        assert_picker_and_permission_untouched();
    }

    // File OCR reserves one worker slot for live screen OCR while a cancelled job unwinds.
    pthread_mutex_lock(&g_ocr_mu);
    hex_ocr_clear_slot_locked();
    g_ocr.in_flight = HEX_OCR_MAX_WORKERS - 1u;
    assert(hex_ocr_can_start_locked());
    pthread_mutex_unlock(&g_ocr_mu);
    assert(hex_mac_image_ocr_start((const uint8_t *)valid, valid_len) == 0u);

    // Full worker cap refuses too.
    pthread_mutex_lock(&g_ocr_mu);
    g_ocr.in_flight = HEX_OCR_MAX_WORKERS;
    pthread_mutex_unlock(&g_ocr_mu);
    assert(hex_mac_image_ocr_start((const uint8_t *)valid, valid_len) == 0u);
    assert_picker_and_permission_untouched();
}

static void test_image_ocr_missing_and_undecodable(void) {
    reset_ocr_state();
    uint8_t buf[64] = {0};
    NSString *path = temp_image_path();

    uint64_t job = start_image_ocr(path);
    assert(job != 0u);
    assert(await_ocr(job, buf, sizeof(buf), NULL) == HEX_OCR_STATUS_CAPTURE_FAILED);
    assert_wakes(1u);
    // A failed load never reached Vision, so the gate stays cold.
    assert(hex_mac_screen_ocr_is_cold() == 1u);

    assert([[NSData dataWithBytes:"not an image" length:12] writeToFile:path atomically:NO]);
    job = start_image_ocr(path);
    uint64_t st = job ? await_ocr(job, buf, sizeof(buf), NULL) : HEX_OCR_STATUS_PENDING;
    [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
    assert(job != 0u && st == HEX_OCR_STATUS_CAPTURE_FAILED);

    // Exactly 4096 bytes is accepted.
    uint8_t longest[4096];
    memset(longest, 'a', sizeof(longest));
    longest[0] = '/';
    job = hex_mac_image_ocr_start(longest, sizeof(longest));
    assert(job != 0u);
    assert(await_ocr(job, buf, sizeof(buf), NULL) == HEX_OCR_STATUS_CAPTURE_FAILED);
    assert_wakes(3u);
    assert_picker_and_permission_untouched();
}

static void test_image_ocr_png_and_cancel(void) {
    reset_ocr_state();
    uint8_t buf[256] = {0};
    uint64_t st = 0;
    uint64_t len = 0;
    NSString *path = temp_image_path();

    // hex_ocr_make_synthetic_fixture renders text with CGBitmapContext.
    CGImageRef fixture = hex_ocr_make_synthetic_fixture();
    assert(fixture != NULL);
    write_png(fixture, path);
    CGImageRelease(fixture);

    // Park the worker behind an unfinished prewarm so the job is certainly still active.
    pthread_mutex_lock(&g_ocr_mu);
    hex_ocr_gate_start_prewarm(&g_ocr.gate, g_fake_now_ns);
    pthread_mutex_unlock(&g_ocr_mu);

    uint64_t job = start_image_ocr(path);
    assert(job != 0u);
    pthread_mutex_lock(&g_ocr_mu);
    assert(g_ocr.active_id == job && g_ocr.active_cold && g_ocr.in_flight == 1);
    assert(g_ocr.deadline_ns == g_fake_now_ns + HEX_OCR_COLD_TIMEOUT_NS);
    pthread_mutex_unlock(&g_ocr_mu);
    assert(hex_mac_screen_ocr_poll(job, buf, sizeof(buf), &st, 1) == 0 && st == HEX_OCR_STATUS_PENDING);
    assert(start_image_ocr(path) == 0u);

    assert(hex_mac_screen_ocr_cancel(job) == 1u);
    wait_workers_idle();
    assert(hex_mac_screen_ocr_poll(job, buf, sizeof(buf), &st, 1) == 0 && st == HEX_OCR_STATUS_CANCELLED);
    assert(__atomic_load_n(&g_wake_count, __ATOMIC_RELAXED) == 0u);
    assert(!g_ocr.gate.any_finished);

    pthread_mutex_lock(&g_ocr_mu);
    g_ocr.gate = (HexOcrGate){0};
    pthread_mutex_unlock(&g_ocr_mu);

    job = start_image_ocr(path);
    st = job ? await_ocr(job, buf, sizeof(buf), &len) : HEX_OCR_STATUS_PENDING;
    [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
    assert(job != 0u && st == HEX_OCR_STATUS_OK && len > 0);
    NSString *text = [[NSString alloc] initWithBytes:buf length:(NSUInteger)len encoding:NSUTF8StringEncoding];
    assert([text.lowercaseString containsString:@"screenshot"]);
    assert_wakes(1u);
    assert(hex_mac_screen_ocr_is_cold() == 0u);
    assert_picker_and_permission_untouched();

    // Blank image: NO_TEXT on the warm path.
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate(NULL, 200, 100, 8, 800, cs,
                                             (uint32_t)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    assert(ctx != NULL);
    CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
    CGContextFillRect(ctx, CGRectMake(0, 0, 200, 100));
    CGImageRef blank = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    assert(blank != NULL);
    write_png(blank, path);
    CGImageRelease(blank);

    job = start_image_ocr(path);
    pthread_mutex_lock(&g_ocr_mu);
    bool warm = !g_ocr.active_cold && g_ocr.deadline_ns == g_fake_now_ns + HEX_OCR_WARM_TIMEOUT_NS;
    pthread_mutex_unlock(&g_ocr_mu);
    st = job ? await_ocr(job, buf, sizeof(buf), &len) : HEX_OCR_STATUS_PENDING;
    [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
    assert(job != 0u && warm && st == HEX_OCR_STATUS_NO_TEXT && len == 0);
    assert_wakes(2u);
    assert_picker_and_permission_untouched();
}

int main(void) {
    @autoreleasepool {
        test_format_error_depth_and_privacy();
        test_gate_cold_window_and_timeouts();
        test_session_lock_dict();
        test_dpi_for_scale();
        test_invalid_image_fixture_and_headless_prewarm();
        test_slot_poll_timeout_cancel_and_truncation();
        test_image_ocr_rejects_invalid_paths_and_busy();
        test_image_ocr_missing_and_undecodable();
        test_image_ocr_png_and_cancel();
        printf("screen_ocr_tests: ok\n");
    }
    return 0;
}
