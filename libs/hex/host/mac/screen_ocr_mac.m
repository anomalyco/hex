// Async, hardened macOS Apple Vision OCR shim (ported from Hex #4781).
// - Runs capture + VNRecognizeTextRequest off the live loop thread.
// - Enforces 45 s cold / 10 s warm deadlines (60 s cold window cap on hung prewarm).
// - Retries default-path failures once on GPU then CPU via setComputeDevice:forComputeStage:.
// - Logs NSError strictly as domain:code (NSUnderlyingErrorKey up to depth 2); never logs
//   localizedDescription, file paths, or recognized text.
// - Defers one-shot background prewarm while the session is locked or off-console, and skips
//   prewarm completely when NSApp is nil (headless daemon / unit tests).
#import "hex_host.h"
#import "screen_ocr_mac.h"
#import "screen_picker_geom.h"
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreML/CoreML.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <Vision/Vision.h>
#include <dispatch/dispatch.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef struct {
    bool prewarm_started;
    bool prewarm_done;
    bool any_finished;
    uint64_t prewarm_started_ns;
    uint64_t prewarm_cutoff_ns;
} HexOcrGate;

static inline void hex_ocr_gate_start_prewarm(HexOcrGate *g, uint64_t now_ns) {
    g->prewarm_started = true;
    g->prewarm_started_ns = now_ns;
    g->prewarm_cutoff_ns = now_ns + HEX_OCR_PREWARM_CUTOFF_NS;
}

static inline void hex_ocr_gate_finish_prewarm(HexOcrGate *g) {
    g->prewarm_done = true;
    g->any_finished = true;
}

static inline void hex_ocr_gate_mark_finished(HexOcrGate *g) {
    g->any_finished = true;
}

static inline bool hex_ocr_gate_is_cold(const HexOcrGate *g, uint64_t now_ns) {
    if (g->any_finished) return false;
    if (!g->prewarm_started) return true;
    if (now_ns < g->prewarm_started_ns) return true;
    return (now_ns - g->prewarm_started_ns) < HEX_OCR_COLD_WINDOW_NS;
}

static inline uint64_t hex_ocr_gate_timeout_ns(bool cold) {
    return cold ? HEX_OCR_COLD_TIMEOUT_NS : HEX_OCR_WARM_TIMEOUT_NS;
}

static inline bool hex_ocr_gate_prewarm_waiting(const HexOcrGate *g, uint64_t now_ns) {
    return g->prewarm_started && !g->prewarm_done && now_ns < g->prewarm_cutoff_ns;
}

// Formats an NSError strictly as `domain:code`, following NSUnderlyingErrorKey up to depth 2
// (at most 3 entries joined by `->`). Never reads localizedDescription, paths, or other userInfo.
static NSString *hex_ocr_format_error(NSError *error) {
    if (!error) return @"unknown:0";
    NSMutableArray<NSString *> *parts = [NSMutableArray arrayWithCapacity:3];
    NSError *current = error;
    int depth = 0;
    while (current && depth <= 2) {
        NSString *domain = (current.domain.length > 0) ? current.domain : @"unknown";
        [parts addObject:[NSString stringWithFormat:@"%@:%ld", domain, (long)current.code]];
        id next = current.userInfo[NSUnderlyingErrorKey];
        current = [next isKindOfClass:[NSError class]] ? (NSError *)next : nil;
        depth++;
    }
    return [parts componentsJoinedByString:@"->"];
}

// Returns true when a CGSession dictionary indicates a missing, locked, or off-console session.
static bool hex_ocr_dict_is_locked(CFDictionaryRef dict) {
    if (!dict) return true;
    CFTypeRef locked = CFDictionaryGetValue(dict, CFSTR("CGSSessionScreenIsLocked"));
    if (locked && CFGetTypeID(locked) == CFBooleanGetTypeID() && CFBooleanGetValue((CFBooleanRef)locked)) {
        return true;
    }
    CFTypeRef on_console = CFDictionaryGetValue(dict, kCGSessionOnConsoleKey);
    if (on_console && CFGetTypeID(on_console) == CFBooleanGetTypeID() && !CFBooleanGetValue((CFBooleanRef)on_console)) {
        return true;
    }
    return false;
}

static bool hex_ocr_session_is_locked(void) {
    CFDictionaryRef dict = CGSessionCopyCurrentDictionary();
    bool locked = hex_ocr_dict_is_locked(dict);
    if (dict) CFRelease(dict);
    return locked;
}

static VNRecognizeTextRequest *hex_ocr_make_request(void) {
    VNRecognizeTextRequest *request = [[VNRecognizeTextRequest alloc] init];
    request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
    if (@available(macOS 13.0, *)) {
        request.automaticallyDetectsLanguage = YES;
    }
    // Preserve identifiers, URLs, and code rather than spell-checking them (Hex #4781).
    request.usesLanguageCorrection = NO;
    return request;
}

static NSString *hex_ocr_perform(CGImageRef image, VNRecognizeTextRequest *request, NSError **out_error) {
    VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:image options:@{}];
    NSError *err = nil;
    if (![handler performRequests:@[request] error:&err]) {
        if (out_error) *out_error = err;
        return nil;
    }
    NSMutableArray<NSString *> *lines = [NSMutableArray array];
    for (VNRecognizedTextObservation *obs in request.results) {
        VNRecognizedText *top = [obs topCandidates:1].firstObject;
        NSString *line = top.string;
        if (line.length > 0) [lines addObject:line];
    }
    return [lines componentsJoinedByString:@"\n"];
}

// Runs Vision OCR on `image`. On default-path failure, retries once on GPU then once on CPU for
// VNComputeStageMain with a fresh request and handler. Returns @"" for valid images with no text,
// or nil on failure. `*fallback_out` is 0 (default), 1 (gpu), or 2 (cpu).
static NSString *hex_ocr_recognize_image(CGImageRef image, int32_t *fallback_out, NSString **error_out) {
    if (fallback_out) *fallback_out = 0;
    if (error_out) *error_out = nil;
    if (!image || CGImageGetWidth(image) == 0 || CGImageGetHeight(image) == 0) {
        if (error_out) *error_out = @"invalid-image";
        return nil;
    }

    NSMutableArray<NSString *> *failures = [NSMutableArray arrayWithCapacity:3];
    NSError *err = nil;
    NSString *text = hex_ocr_perform(image, hex_ocr_make_request(), &err);
    if (text) return text;
    [failures addObject:[NSString stringWithFormat:@"default=%@", hex_ocr_format_error(err)]];

    if (@available(macOS 14.0, *)) {
        struct {
            const char *label;
            int32_t code;
            Class cls;
        } fallbacks[2] = {
            { "gpu", 1, [MLGPUComputeDevice class] },
            { "cpu", 2, [MLCPUComputeDevice class] },
        };
        for (size_t i = 0; i < 2; i++) {
            VNRecognizeTextRequest *req = hex_ocr_make_request();
            NSError *dev_err = nil;
            NSDictionary<VNComputeStage, NSArray<id<MLComputeDeviceProtocol>> *> *map =
                [req supportedComputeStageDevicesAndReturnError:&dev_err];
            NSArray<id<MLComputeDeviceProtocol>> *devices = map[VNComputeStageMain];
            id<MLComputeDeviceProtocol> picked = nil;
            for (id<MLComputeDeviceProtocol> dev in devices) {
                if ([dev isKindOfClass:fallbacks[i].cls]) {
                    picked = dev;
                    break;
                }
            }
            if (!picked) continue;
            [req setComputeDevice:picked forComputeStage:VNComputeStageMain];
            NSError *fb_err = nil;
            NSString *fb_text = hex_ocr_perform(image, req, &fb_err);
            if (fb_text) {
                if (fallback_out) *fallback_out = fallbacks[i].code;
                if (error_out) *error_out = [failures componentsJoinedByString:@","];
                return fb_text;
            }
            [failures addObject:[NSString stringWithFormat:@"%s=%@",
                                 fallbacks[i].label, hex_ocr_format_error(fb_err)]];
        }
    }

    if (error_out) *error_out = [failures componentsJoinedByString:@","];
    return nil;
}

static const char *hex_ocr_fallback_name(int32_t code) {
    if (code == 1) return "gpu";
    if (code == 2) return "cpu";
    return "unknown";
}

// Renders a small black-on-white text image in memory for one-shot Vision warmup.
// Never reads the screen or clipboard and never touches the network.
static CGImageRef hex_ocr_make_synthetic_fixture(void) CF_RETURNS_RETAINED {
    const size_t width = 520;
    const size_t height = 96;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    if (!cs) return NULL;
    CGContextRef ctx = CGBitmapContextCreate(
        NULL, width, height, 8, width * 4, cs,
        (uint32_t)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (!ctx) return NULL;

    CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
    CGContextFillRect(ctx, CGRectMake(0.0, 0.0, (CGFloat)width, (CGFloat)height));

    CTFontRef font = CTFontCreateWithName(CFSTR("Helvetica"), 30.0, NULL);
    CGColorRef black = CGColorCreateGenericRGB(0.0, 0.0, 0.0, 1.0);
    if (font && black) {
        NSDictionary *attrs = @{
            (__bridge NSString *)kCTFontAttributeName: (__bridge id)font,
            (__bridge NSString *)kCTForegroundColorAttributeName: (__bridge id)black,
        };
        NSAttributedString *astr = [[NSAttributedString alloc]
            initWithString:@"Screenshot text recognition 123" attributes:attrs];
        CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)astr);
        if (line) {
            CGContextSetTextPosition(ctx, 16.0, 34.0);
            CTLineDraw(line, ctx);
            CFRelease(line);
        }
    }
    if (font) CFRelease(font);
    if (black) CGColorRelease(black);

    CGImageRef img = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return img;
}

typedef struct {
    HexOcrGate gate;
    bool logged_lock_defer;
    uint64_t next_id;
    uint64_t active_id;
    uint64_t deadline_ns;
    bool active_cold;
    bool done;
    uint64_t status;
    uint8_t *utf8;
    uint64_t utf8_len;
    uint32_t in_flight;
} HexOcrState;

static pthread_mutex_t g_ocr_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_ocr_cv = PTHREAD_COND_INITIALIZER;
static HexOcrState g_ocr = {0};

static void hex_ocr_clear_slot_locked(void) {
    if (g_ocr.utf8) {
        free(g_ocr.utf8);
        g_ocr.utf8 = NULL;
    }
    g_ocr.utf8_len = 0;
    g_ocr.active_id = 0;
    g_ocr.deadline_ns = 0;
    g_ocr.active_cold = false;
    g_ocr.done = false;
    g_ocr.status = HEX_OCR_STATUS_NO_TEXT;
}

static bool hex_ocr_can_start_locked(void) {
    if (g_ocr.active_id != 0 && !g_ocr.done) return false;
    if (g_ocr.in_flight >= HEX_OCR_MAX_WORKERS) return false;
    return true;
}

static void hex_ocr_wait_prewarm(uint64_t job_id, uint64_t deadline_ns) {
    pthread_mutex_lock(&g_ocr_mu);
    for (;;) {
        if (g_ocr.active_id != job_id) break;
        uint64_t now = hex_mac_now_ns();
        if (!hex_ocr_gate_prewarm_waiting(&g_ocr.gate, now) || now >= deadline_ns) break;
        uint64_t stop = g_ocr.gate.prewarm_cutoff_ns < deadline_ns ? g_ocr.gate.prewarm_cutoff_ns : deadline_ns;
        uint64_t rem = stop - now;
        if (rem > 250000000ull) rem = 250000000ull;
        struct timespec ts;
        ts.tv_sec = (time_t)(rem / 1000000000ull);
        ts.tv_nsec = (long)(rem % 1000000000ull);
        (void)pthread_cond_timedwait_relative_np(&g_ocr_cv, &g_ocr_mu, &ts);
    }
    pthread_mutex_unlock(&g_ocr_mu);
}

static void hex_ocr_finish_job(uint64_t job_id, uint64_t st, NSData *utf8) {
    uint8_t *copy = NULL;
    uint64_t len = 0;
    if (utf8 && utf8.length > 0) {
        len = (uint64_t)utf8.length;
        copy = (uint8_t *)malloc((size_t)len);
        if (copy) {
            memcpy(copy, utf8.bytes, (size_t)len);
        } else {
            len = 0;
            st = HEX_OCR_STATUS_VISION_FAILED;
        }
    }
    bool wake = false;
    pthread_mutex_lock(&g_ocr_mu);
    if (g_ocr.in_flight > 0) g_ocr.in_flight--;
    if (g_ocr.active_id == job_id && !g_ocr.done) {
        if (g_ocr.utf8) free(g_ocr.utf8);
        g_ocr.utf8 = copy;
        g_ocr.utf8_len = len;
        g_ocr.status = st;
        g_ocr.done = true;
        copy = NULL;
        wake = true;
    }
    pthread_mutex_unlock(&g_ocr_mu);
    if (copy) free(copy);
    if (wake) hex_mac_wake_ui();
}

static void hex_ocr_install_unlock_observers_once(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        [[NSDistributedNotificationCenter defaultCenter]
            addObserverForName:@"com.apple.screenIsUnlocked"
                        object:nil
                         queue:nil
                    usingBlock:^(__unused NSNotification *note) {
                        hex_mac_wake_ui();
                    }];
        [[[NSWorkspace sharedWorkspace] notificationCenter]
            addObserverForName:NSWorkspaceDidWakeNotification
                        object:nil
                         queue:nil
                    usingBlock:^(__unused NSNotification *note) {
                        hex_mac_wake_ui();
                    }];
    });
}

uint64_t hex_mac_screen_ocr_is_cold(void) {
    uint64_t now = hex_mac_now_ns();
    pthread_mutex_lock(&g_ocr_mu);
    bool cold = hex_ocr_gate_is_cold(&g_ocr.gate, now);
    pthread_mutex_unlock(&g_ocr_mu);
    return cold ? 1u : 0u;
}

uint64_t hex_mac_screen_ocr_prewarm(void) {
    // Never prewarm in headless daemons or unit tests without AppKit.
    if (!NSApp) return 0u;

    pthread_mutex_lock(&g_ocr_mu);
    if (g_ocr.gate.prewarm_started || g_ocr.gate.any_finished) {
        pthread_mutex_unlock(&g_ocr_mu);
        return 1u;
    }
    pthread_mutex_unlock(&g_ocr_mu);

    if (hex_ocr_session_is_locked()) {
        bool should_log = false;
        pthread_mutex_lock(&g_ocr_mu);
        if (!g_ocr.logged_lock_defer) {
            g_ocr.logged_lock_defer = true;
            should_log = true;
        }
        pthread_mutex_unlock(&g_ocr_mu);
        if (should_log) {
            fprintf(stderr, "[blood-hex] ocr: deferring Vision OCR prewarm while session is locked\n");
        }
        hex_ocr_install_unlock_observers_once();
        return 0u;
    }

    uint64_t now = hex_mac_now_ns();
    pthread_mutex_lock(&g_ocr_mu);
    if (g_ocr.gate.prewarm_started || g_ocr.gate.any_finished) {
        pthread_mutex_unlock(&g_ocr_mu);
        return 1u;
    }
    hex_ocr_gate_start_prewarm(&g_ocr.gate, now);
    pthread_mutex_unlock(&g_ocr_mu);

    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        @autoreleasepool {
            uint64_t t0 = hex_mac_now_ns();
            CGImageRef fixture = hex_ocr_make_synthetic_fixture();
            NSString *reason = nil;
            bool ok = false;
            if (!fixture) {
                reason = @"fixture-failed";
            } else {
                // Default compute path only so logs reflect whether ANE/default warmup succeeded.
                NSError *err = nil;
                NSString *text = hex_ocr_perform(fixture, hex_ocr_make_request(), &err);
                CGImageRelease(fixture);
                if (!text) {
                    reason = [NSString stringWithFormat:@"default=%@", hex_ocr_format_error(err)];
                } else if (text.length == 0) {
                    reason = @"empty-result";
                } else {
                    ok = true;
                }
            }
            uint64_t t1 = hex_mac_now_ns();
            uint64_t elapsed_ms = (t1 >= t0) ? ((t1 - t0) / 1000000ull) : 0ull;
            pthread_mutex_lock(&g_ocr_mu);
            hex_ocr_gate_finish_prewarm(&g_ocr.gate);
            pthread_cond_broadcast(&g_ocr_cv);
            pthread_mutex_unlock(&g_ocr_mu);
            if (ok) {
                fprintf(stderr, "[blood-hex] ocr: Vision OCR prewarm finished elapsed_ms=%llu\n",
                        (unsigned long long)elapsed_ms);
            } else {
                fprintf(stderr, "[blood-hex] ocr: WARN Vision OCR prewarm failed elapsed_ms=%llu error=%s\n",
                        (unsigned long long)elapsed_ms, reason.UTF8String ?: "unknown");
            }
        }
    });
    return 1u;
}

// Claims the single OCR slot shared by screen and file jobs. Returns 0 when busy.
// File OCR passes a lower `max_in_flight` so one worker stays reserved for live screen OCR
// while a cancelled file job is still finishing inside Vision.
static uint64_t hex_ocr_claim_slot(uint32_t max_in_flight, uint64_t *deadline_out, bool *cold_out) {
    uint64_t now = hex_mac_now_ns();
    pthread_mutex_lock(&g_ocr_mu);
    if (!hex_ocr_can_start_locked() || g_ocr.in_flight >= max_in_flight) {
        pthread_mutex_unlock(&g_ocr_mu);
        return 0u;
    }
    if (g_ocr.active_id != 0) hex_ocr_clear_slot_locked();
    g_ocr.next_id++;
    if (g_ocr.next_id == 0) g_ocr.next_id = 1;
    uint64_t job_id = g_ocr.next_id;
    bool cold = hex_ocr_gate_is_cold(&g_ocr.gate, now);
    uint64_t deadline_ns = now + hex_ocr_gate_timeout_ns(cold);
    g_ocr.active_id = job_id;
    g_ocr.deadline_ns = deadline_ns;
    g_ocr.active_cold = cold;
    g_ocr.done = false;
    g_ocr.status = HEX_OCR_STATUS_PENDING;
    g_ocr.in_flight++;
    pthread_mutex_unlock(&g_ocr_mu);
    *deadline_out = deadline_ns;
    *cold_out = cold;
    return job_id;
}

// Worker tail shared by screen and file jobs: waits for prewarm, recognizes `image` if the job
// is still live, releases `image`, and finishes the job.
static void hex_ocr_run_image_job(uint64_t job_id, uint64_t deadline_ns, bool cold, CGImageRef image) {
    uint64_t st = HEX_OCR_STATUS_CANCELLED;
    NSData *utf8 = nil;

    hex_ocr_wait_prewarm(job_id, deadline_ns);
    pthread_mutex_lock(&g_ocr_mu);
    bool still_active = (g_ocr.active_id == job_id) && (hex_mac_now_ns() < deadline_ns);
    pthread_mutex_unlock(&g_ocr_mu);

    if (still_active) {
        int32_t fallback = 0;
        NSString *err_summary = nil;
        NSString *text = hex_ocr_recognize_image(image, &fallback, &err_summary);
        if (![err_summary isEqualToString:@"invalid-image"]) {
            pthread_mutex_lock(&g_ocr_mu);
            hex_ocr_gate_mark_finished(&g_ocr.gate);
            pthread_mutex_unlock(&g_ocr_mu);
        }
        if (!text) {
            fprintf(stderr, "[blood-hex] ocr: WARN Vision OCR failed cold=%d error=%s\n",
                    cold ? 1 : 0, err_summary.UTF8String ?: "unknown");
            st = HEX_OCR_STATUS_VISION_FAILED;
        } else {
            if (fallback != 0) {
                fprintf(stderr, "[blood-hex] ocr: WARN Vision OCR recovered fallback=%s error=%s\n",
                        hex_ocr_fallback_name(fallback), err_summary.UTF8String ?: "unknown");
            }
            if (text.length > 0) {
                utf8 = [text dataUsingEncoding:NSUTF8StringEncoding];
                st = (utf8.length > 0) ? HEX_OCR_STATUS_OK : HEX_OCR_STATUS_NO_TEXT;
            } else {
                st = HEX_OCR_STATUS_NO_TEXT;
            }
        }
    }
    CFRelease(image);
    hex_ocr_finish_job(job_id, st, utf8);
}

uint64_t hex_mac_screen_ocr_start(uint64_t display_or_wid,
                                  double x, double y, double w, double h) {
    uint64_t mode = (w > 0.0 && h > 0.0) ? 2u : 0u;
    uint64_t deadline_ns = 0;
    bool cold = false;
    uint64_t job_id = hex_ocr_claim_slot(HEX_OCR_MAX_WORKERS, &deadline_ns, &cold);
    if (job_id == 0u) {
        hex_mac_picker_discard_frozen_images();
        fprintf(stderr, "[blood-hex] ocr: WARN request refused (busy)\n");
        return 0u;
    }

    // Take any staged frozen picker snapshot immediately (fast mutex swap) before it expires.
    CGImageRef frozen = NULL;
    if (mode == 0u || (isfinite(x) && isfinite(y) && isfinite(w) && isfinite(h) && w > 0.0 && h > 0.0)) {
        CGRect req_rect = (mode == 2u) ? CGRectMake(x, y, w, h) : CGRectZero;
        frozen = hex_mac_picker_take_frozen_image(mode, display_or_wid, req_rect, 0u);
    } else {
        hex_mac_picker_discard_frozen_images();
    }

    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            CGImageRef image = frozen;
            uint64_t st = HEX_OCR_STATUS_NO_TEXT;

            if (!image) {
                if (!CGPreflightScreenCaptureAccess()) {
                    st = HEX_OCR_STATUS_DENIED;
                } else {
                    image = hex_screen_capture_image_for_ocr(mode, display_or_wid, x, y, w, h);
                    if (!image) {
                        st = CGPreflightScreenCaptureAccess() ? HEX_OCR_STATUS_CAPTURE_FAILED : HEX_OCR_STATUS_DENIED;
                    }
                }
            }

            if (image) {
                hex_ocr_run_image_job(job_id, deadline_ns, cold, image);
                return;
            }
            if (st == HEX_OCR_STATUS_CAPTURE_FAILED) {
                fprintf(stderr, "[blood-hex] ocr: WARN screen capture failed for OCR\n");
            }
            hex_ocr_finish_job(job_id, st, nil);
        }
    });
    return job_id;
}

// Decodes the first frame of an image file. Returns an owned CGImageRef (+1) or NULL.
static CGImageRef hex_ocr_load_image_file(NSString *path) CF_RETURNS_RETAINED {
    NSURL *url = [NSURL fileURLWithPath:path isDirectory:NO];
    if (!url) return NULL;
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
    if (!src) return NULL;
    CGImageRef image = CGImageSourceCreateImageAtIndex(src, 0, NULL);
    CFRelease(src);
    return image;
}

// Async OCR of an existing image file, using the same slot as screen OCR.
// Needs no Screen Recording permission and never touches staged picker snapshots.
uint64_t hex_mac_image_ocr_start(const uint8_t *path, uint64_t path_len) {
    if (!path || path_len == 0 || path_len > 4096u) return 0u;
    if (memchr(path, 0, (size_t)path_len) != NULL) return 0u;

    NSString *file = [[NSString alloc] initWithBytes:path
                                              length:(NSUInteger)path_len
                                            encoding:NSUTF8StringEncoding];
    // nil for invalid UTF-8; empty when the input is only a stripped byte order mark.
    if (file.length == 0) return 0u;

    uint64_t deadline_ns = 0;
    bool cold = false;
    uint32_t file_cap = HEX_OCR_MAX_WORKERS > 1u ? HEX_OCR_MAX_WORKERS - 1u : 1u;
    uint64_t job_id = hex_ocr_claim_slot(file_cap, &deadline_ns, &cold);
    if (job_id == 0u) return 0u;

    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            CGImageRef image = hex_ocr_load_image_file(file);
            if (!image) {
                hex_ocr_finish_job(job_id, HEX_OCR_STATUS_CAPTURE_FAILED, nil);
                return;
            }
            hex_ocr_run_image_job(job_id, deadline_ns, cold, image);
        }
    });
    return job_id;
}

uint64_t hex_mac_screen_ocr_poll(uint64_t job_id,
                                 uint8_t *out, uint64_t out_cap,
                                 uint64_t *status_out, uint64_t status_cap) {
    uint64_t now = hex_mac_now_ns();
    uint64_t written = 0;
    uint64_t st = HEX_OCR_STATUS_CANCELLED;
    bool timed_out = false;
    bool was_cold = false;

    pthread_mutex_lock(&g_ocr_mu);
    if (job_id == 0 || g_ocr.active_id != job_id) {
        st = HEX_OCR_STATUS_CANCELLED;
    } else if (g_ocr.done) {
        st = g_ocr.status;
        if (st == HEX_OCR_STATUS_OK && g_ocr.utf8 && g_ocr.utf8_len > 0) {
            if (out && out_cap > 0) {
                uint64_t n = hex_utf8_safe_prefix((const char *)g_ocr.utf8, g_ocr.utf8_len, out_cap);
                if (n > 0) {
                    memcpy(out, g_ocr.utf8, (size_t)n);
                    written = n;
                    if (n < g_ocr.utf8_len) st = HEX_OCR_STATUS_TRUNCATED;
                } else {
                    st = HEX_OCR_STATUS_NO_TEXT;
                }
            } else {
                st = HEX_OCR_STATUS_NO_TEXT;
            }
        }
        hex_ocr_clear_slot_locked();
    } else if (now >= g_ocr.deadline_ns) {
        was_cold = g_ocr.active_cold;
        timed_out = true;
        st = HEX_OCR_STATUS_TIMED_OUT;
        hex_ocr_clear_slot_locked();
        pthread_cond_broadcast(&g_ocr_cv);
    } else {
        st = HEX_OCR_STATUS_PENDING;
    }
    pthread_mutex_unlock(&g_ocr_mu);

    if (timed_out) {
        uint64_t timeout_ms = hex_ocr_gate_timeout_ns(was_cold) / 1000000ull;
        fprintf(stderr, "[blood-hex] ocr: WARN request timed out cold=%d timeout_ms=%llu\n",
                was_cold ? 1 : 0, (unsigned long long)timeout_ms);
    }
    if (status_out && status_cap > 0) status_out[0] = st;
    return written;
}

uint64_t hex_mac_screen_ocr_cancel(uint64_t job_id) {
    uint64_t cancelled = 0;
    pthread_mutex_lock(&g_ocr_mu);
    if (g_ocr.active_id != 0 && (job_id == 0 || g_ocr.active_id == job_id)) {
        hex_ocr_clear_slot_locked();
        pthread_cond_broadcast(&g_ocr_cv);
        cancelled = 1u;
    }
    pthread_mutex_unlock(&g_ocr_mu);
    return cancelled;
}

// Synchronous compatibility entrypoint (kept for 3-OS ABI parity with Linux/Windows).
// Live macOS capture uses hex_mac_screen_ocr_start / hex_mac_screen_ocr_poll instead.
uint64_t hex_mac_screen_ocr_area(uint64_t display_or_wid,
                                 double x, double y, double w, double h,
                                 uint8_t *out, uint64_t out_cap,
                                 uint64_t *status_out, uint64_t status_cap) {
    if (status_out && status_cap > 0) status_out[0] = HEX_OCR_STATUS_NO_TEXT;
    if (!out || out_cap == 0) return 0;
    if (!CGPreflightScreenCaptureAccess()) {
        if (status_out && status_cap > 0) status_out[0] = HEX_OCR_STATUS_DENIED;
        return 0;
    }
    uint64_t mode = (w > 0.0 && h > 0.0) ? 2u : 0u;
    uint64_t result = 0;
    uint64_t st = HEX_OCR_STATUS_NO_TEXT;
    @autoreleasepool {
        CGImageRef image = hex_screen_capture_image_for_ocr(mode, display_or_wid, x, y, w, h);
        if (!image) {
            st = CGPreflightScreenCaptureAccess() ? HEX_OCR_STATUS_CAPTURE_FAILED : HEX_OCR_STATUS_DENIED;
        } else {
            int32_t fallback = 0;
            NSString *err_summary = nil;
            NSString *text = hex_ocr_recognize_image(image, &fallback, &err_summary);
            if (![err_summary isEqualToString:@"invalid-image"]) {
                pthread_mutex_lock(&g_ocr_mu);
                hex_ocr_gate_mark_finished(&g_ocr.gate);
                pthread_mutex_unlock(&g_ocr_mu);
            }
            if (!text) {
                fprintf(stderr, "[blood-hex] ocr: WARN Vision OCR failed error=%s\n",
                        err_summary.UTF8String ?: "unknown");
                st = HEX_OCR_STATUS_VISION_FAILED;
            } else {
                if (fallback != 0) {
                    fprintf(stderr, "[blood-hex] ocr: WARN Vision OCR recovered fallback=%s error=%s\n",
                            hex_ocr_fallback_name(fallback), err_summary.UTF8String ?: "unknown");
                }
                if (text.length > 0) {
                    NSData *utf8 = [text dataUsingEncoding:NSUTF8StringEncoding];
                    if (utf8.length > 0) {
                        uint64_t n = hex_utf8_safe_prefix((const char *)utf8.bytes,
                                                          (uint64_t)utf8.length, out_cap);
                        if (n > 0) {
                            memcpy(out, utf8.bytes, (size_t)n);
                            result = n;
                            st = (n < (uint64_t)utf8.length) ? HEX_OCR_STATUS_TRUNCATED : HEX_OCR_STATUS_OK;
                        }
                    }
                }
            }
            CGImageRelease(image);
        }
    }
    if (status_out && status_cap > 0) status_out[0] = st;
    return result;
}
