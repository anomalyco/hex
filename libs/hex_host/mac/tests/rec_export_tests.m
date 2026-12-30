// Unit tests for recording export presets, .hex-layers.json parsing/filtering/burning,
// .partial.mp4 atomic-save helpers, and camera PiP placement/TCC-grant state.
// Zero live camera/screen/mic capture, zero audio playback, zero focus stealing.
#include <assert.h>
#include <math.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static atomic_uint_fast64_t g_test_wakes = 0;
void hex_mac_wake_ui(void) {
    atomic_fetch_add_explicit(&g_test_wakes, 1u, memory_order_relaxed);
}

#import "rec_editor_media.h"
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#import "cam_pip_mac.m"
#pragma clang diagnostic pop

static NSString *make_temp_dir(void) {
    NSString *base = NSTemporaryDirectory();
    NSString *tmpl = [base stringByAppendingPathComponent:@"hex-rec-export-test-XXXXXX"];
    char *buf = strdup(tmpl.fileSystemRepresentation);
    assert(buf != NULL);
    char *made = mkdtemp(buf);
    assert(made != NULL);
    NSString *dir = [[NSFileManager defaultManager] stringWithFileSystemRepresentation:made length:strlen(made)];
    free(buf);
    return dir;
}

static void assert_no_partial_files(NSString *dir) {
    NSArray<NSString *> *items = [[NSFileManager defaultManager] contentsOfDirectoryAtPath:dir error:nil];
    assert(items != nil);
    for (NSString *name in items) {
        if ([name hasSuffix:@".partial.mp4"]) {
            fprintf(stderr, "leftover partial file: %s\n", name.UTF8String);
            assert(0 && "leftover .partial.mp4 file");
        }
    }
}

static void test_quality_preset_mapping(void) {
    for (int i = -1; i <= 5; i++) {
        assert([re_export_preset(i, YES) isEqualToString:AVAssetExportPresetPassthrough]);
    }
    NSString *p0 = re_export_preset(0, NO);
    NSString *p1 = re_export_preset(1, NO);
    NSString *p2 = re_export_preset(2, NO);
    NSString *p3 = re_export_preset(3, NO);
    NSString *p4 = re_export_preset(4, NO);
    assert([p0 isEqualToString:AVAssetExportPresetLowQuality]);
    assert([p1 isEqualToString:AVAssetExportPresetMediumQuality]);
    assert([p2 isEqualToString:AVAssetExportPreset1920x1080]);
    assert([p3 isEqualToString:AVAssetExportPresetHighestQuality]);
    assert([p4 isEqualToString:AVAssetExportPresetHEVCHighestQuality]);

    NSSet<NSString *> *distinct = [NSSet setWithArray:@[p0, p1, p2, p3, p4]];
    assert(distinct.count == 5u);

    assert([re_export_preset(-5, NO) isEqualToString:p0]);
    assert([re_export_preset(99, NO) isEqualToString:p4]);
}

static void test_sidecar_parsing_and_safety(void) {
    NSArray<HexReLayerEvent *> *ev = nil;
    CGSize ref = CGSizeMake(9, 9);

    ReLayerMask m = re_parse_layers_sidecar_data(nil, &ev, &ref);
    assert(!m.hasSidecar && ev.count == 0 && ref.width == 0 && ref.height == 0);

    m = re_parse_layers_sidecar_data([NSData data], &ev, &ref);
    assert(!m.hasSidecar && ev.count == 0);

    const char *bad[] = { "{not json", "[]", "\"hello\"", "123", "null" };
    for (size_t i = 0; i < sizeof(bad) / sizeof(bad[0]); i++) {
        NSData *d = [NSData dataWithBytes:bad[i] length:strlen(bad[i])];
        m = re_parse_layers_sidecar_data(d, &ev, &ref);
        assert(!m.hasSidecar && ev.count == 0);
    }

    NSMutableData *huge = [NSMutableData dataWithLength:(NSUInteger)(RE_MAX_SIDECAR_BYTES + 1u)];
    m = re_parse_layers_sidecar_data(huge, &ev, &ref);
    assert(!m.hasSidecar && ev.count == 0);

    NSString *longLabel = [@"" stringByPaddingToLength:65 withString:@"A" startingAtIndex:0];
    NSString *json = [NSString stringWithFormat:
        @"{\"version\":1,\"width\":1440.5,\"height\":900,\"camera\":false,\"drawing\":false,"
        @"\"clicks\":true,\"shortcuts\":true,\"events\":["
        @"{\"kind\":\"click\",\"t_ms\":250,\"button\":\"left\",\"x\":100.5,\"y\":200.25},"
        @"{\"kind\":\"click\",\"t_ms\":500,\"button\":\"right\",\"x\":300,\"y\":400},"
        @"{\"kind\":\"key\",\"t_ms\":750,\"label\":\"⌘C\"},"
        @"{\"kind\":\"click\",\"t_ms\":-10,\"x\":1,\"y\":2},"
        @"{\"kind\":\"click\",\"t_ms\":100,\"x\":\"bad\",\"y\":2},"
        @"{\"kind\":\"key\",\"t_ms\":100,\"label\":\"\"},"
        @"{\"kind\":\"key\",\"t_ms\":100,\"label\":\"%@\"},"
        @"{\"kind\":\"unknown\",\"t_ms\":100},"
        @"\"not-a-dict\""
        @"]}", longLabel];
    m = re_parse_layers_sidecar_data([json dataUsingEncoding:NSUTF8StringEncoding], &ev, &ref);
    assert(m.hasSidecar && !m.capCam && !m.capDraw && m.capClicks && m.capKeys && m.visClicks && m.visKeys);
    assert(fabs(ref.width - 1440.5) < 1e-6 && fabs(ref.height - 900.0) < 1e-6);
    assert(ev.count == 3u);
    assert(ev[0].kind == RE_FX_CLICK && !ev[0].rightBtn && fabs(ev[0].timeSec - 0.25) < 1e-6);
    assert(fabs(ev[0].x - 100.5) < 1e-6 && fabs(ev[0].y - 200.25) < 1e-6);
    assert(ev[1].kind == RE_FX_CLICK && ev[1].rightBtn && fabs(ev[1].timeSec - 0.50) < 1e-6);
    assert(ev[2].kind == RE_FX_KEY && [ev[2].label isEqualToString:@"⌘C"] && fabs(ev[2].timeSec - 0.75) < 1e-6);

    // Nested `captured` dict + `t` in seconds + zero/negative dims ignored.
    NSString *nested = @"{\"width\":-10,\"height\":0,\"captured\":{\"clicks\":false,\"shortcuts\":true},"
                       @"\"events\":[{\"kind\":\"key\",\"t\":1.25,\"label\":\"Esc\"}]}";
    m = re_parse_layers_sidecar_data([nested dataUsingEncoding:NSUTF8StringEncoding], &ev, &ref);
    assert(m.hasSidecar && !m.capClicks && m.capKeys && m.visKeys);
    assert(ref.width == 0 && ref.height == 0);
    assert(ev.count == 1u && fabs(ev[0].timeSec - 1.25) < 1e-6);

    // File-based loading and symlink rejection.
    NSString *dir = make_temp_dir();
    NSString *vid = [dir stringByAppendingPathComponent:@"clip.mp4"];
    m = re_load_layers_sidecar_events(vid, &ev, &ref);
    assert(!m.hasSidecar && ev.count == 0);

    NSString *side = [vid stringByAppendingString:@".hex-layers.json"];
    assert([[json dataUsingEncoding:NSUTF8StringEncoding] writeToFile:side atomically:YES]);
    m = re_load_layers_sidecar_events(vid, &ev, &ref);
    assert(m.hasSidecar && ev.count == 3u);

    NSString *linkVid = [dir stringByAppendingPathComponent:@"link.mp4"];
    NSString *linkSide = [linkVid stringByAppendingString:@".hex-layers.json"];
    assert(symlink(side.fileSystemRepresentation, linkSide.fileSystemRepresentation) == 0);
    m = re_load_layers_sidecar_events(linkVid, &ev, &ref);
    assert(!m.hasSidecar && ev.count == 0);

    [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
}

static HexReLayerEvent *mk_click(double t, double x, double y) {
    HexReLayerEvent *e = [HexReLayerEvent new];
    e.kind = RE_FX_CLICK; e.timeSec = t; e.x = x; e.y = y;
    return e;
}

static HexReLayerEvent *mk_key(double t, NSString *lbl) {
    HexReLayerEvent *e = [HexReLayerEvent new];
    e.kind = RE_FX_KEY; e.timeSec = t; e.label = lbl;
    return e;
}

static void test_trim_offset_filtering(void) {
    NSArray<HexReLayerEvent *> *src = @[
        mk_click(1.50, 10, 20),  // inside -> +0.50
        mk_click(0.50, 10, 20),  // ends 0.95 <= 1.0 -> drop
        mk_click(0.80, 10, 20),  // ends 1.25 > 1.0 -> -0.20 (in-flight)
        mk_click(2.00, 10, 20),  // starts at end -> drop
        mk_key(0.05, @"A"),      // ends 0.95 <= 1.0 -> drop
        mk_key(0.30, @"⌘K"),     // ends 1.20 > 1.0 -> -0.70 (in-flight)
    ];
    ReLayerMask both = { YES, NO, NO, YES, YES, NO, NO, YES, YES };
    NSArray<HexReLayerEvent *> *f = re_filter_layer_events_for_export(src, both, 1.0, 2.0);
    assert(f.count == 3u);
    assert(f[0].kind == RE_FX_KEY && fabs(f[0].timeSec - (-0.70)) < 1e-6);
    assert(f[1].kind == RE_FX_CLICK && fabs(f[1].timeSec - (-0.20)) < 1e-6);
    assert(f[2].kind == RE_FX_CLICK && fabs(f[2].timeSec - 0.50) < 1e-6);
    assert(re_has_export_layer_events(src, both, 1.0, 2.0));

    ReLayerMask clicksOnly = both; clicksOnly.visKeys = NO;
    assert(re_filter_layer_events_for_export(src, clicksOnly, 1.0, 2.0).count == 2u);

    ReLayerMask keysOnly = both; keysOnly.visClicks = NO;
    assert(re_filter_layer_events_for_export(src, keysOnly, 1.0, 2.0).count == 1u);

    ReLayerMask none = both; none.visClicks = NO; none.visKeys = NO;
    assert(!re_has_export_layer_events(src, none, 1.0, 2.0));

    ReLayerMask noSide = both; noSide.hasSidecar = NO;
    assert(!re_has_export_layer_events(src, noSide, 1.0, 2.0));

    assert(re_filter_layer_events_for_export(src, both, 2.0, 1.0).count == 0u);
    assert(re_filter_layer_events_for_export(src, both, NAN, 2.0).count == 0u);
    assert(re_filter_layer_events_for_export(src, both, 0.0, INFINITY).count == 0u);
}

static void test_partial_mp4_helpers(void) {
    NSString *fn = hex_rec_partial_filename(@"hex-rec", 42, 7, 0x00ab12cd);
    assert([fn isEqualToString:@".hex-rec-42-7-00ab12cd.partial.mp4"]);
    NSString *defFn = hex_rec_partial_filename(@"", 1, 0, 0);
    assert([defFn hasPrefix:@".hex-rec-"] && [defFn hasSuffix:@".partial.mp4"]);

    assert(hex_rec_partial_url(nil, @"hex-rec") == nil);
    assert(hex_rec_partial_url([NSURL URLWithString:@"https://example.com/a.mp4"], @"hex-rec") == nil);

    NSString *dir = make_temp_dir();
    NSURL *dst = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"out.mp4"] isDirectory:NO];
    NSURL *p1 = hex_rec_partial_url(dst, @"hex-rec");
    NSURL *p2 = hex_rec_partial_url(dst, @"hex-rec");
    assert(p1 && p2 && ![p1.path isEqualToString:p2.path]);
    assert([p1.path.stringByDeletingLastPathComponent isEqualToString:dir]);
    assert([p1.lastPathComponent hasPrefix:@".hex-rec-"] && [p1.lastPathComponent hasSuffix:@".partial.mp4"]);
    // Must not pre-create the file (AVAssetWriter rejects existing 0-byte files).
    assert(![[NSFileManager defaultManager] fileExistsAtPath:p1.path]);

    NSData *payload1 = [@"first-movie" dataUsingEncoding:NSUTF8StringEncoding];
    assert([payload1 writeToURL:p1 atomically:NO]);
    assert(chmod(p1.path.fileSystemRepresentation, 0644) == 0);

    int err = -1;
    assert(hex_rec_publish_partial_excl(p1.path.fileSystemRepresentation, dst.path.fileSystemRepresentation, &err));
    assert(err == 0);
    assert(![[NSFileManager defaultManager] fileExistsAtPath:p1.path]);
    struct stat st;
    assert(lstat(dst.path.fileSystemRepresentation, &st) == 0);
    assert((st.st_mode & 0777) == 0600);

    // Must not overwrite existing destination.
    NSData *payload2 = [@"second-movie" dataUsingEncoding:NSUTF8StringEncoding];
    assert([payload2 writeToURL:p2 atomically:NO]);
    assert(!hex_rec_publish_partial_excl(p2.path.fileSystemRepresentation, dst.path.fileSystemRepresentation, &err));
    assert(err == EEXIST);
    assert([[NSData dataWithContentsOfURL:dst] isEqualToData:payload1]);
    assert([[NSFileManager defaultManager] fileExistsAtPath:p2.path]);

    // Cleanup removes regular file, tolerates missing file, refuses directory.
    assert(hex_rec_remove_partial_url(p2));
    assert(![[NSFileManager defaultManager] fileExistsAtPath:p2.path]);
    assert(hex_rec_remove_partial_url(p2));
    assert(!hex_rec_remove_partial_path(dir.fileSystemRepresentation));
    assert([[NSFileManager defaultManager] fileExistsAtPath:dir]);

    [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
}

static void test_cam_pip_placement_and_auth(void) {
    NSRect c = hex_cam_quartz_to_cocoa(CGRectMake(100, 100, 800, 600), 900);
    assert(c.origin.x == 100 && c.origin.y == 200 && c.size.width == 800 && c.size.height == 600);

    NSRect vf = NSMakeRect(0, 60, 1440, 815); // 60pt Dock at bottom, 25pt menu bar at top
    CGFloat rad = 0;

    // No selection: anchor-relative from visibleFrame.
    NSRect r0 = hex_cam_place_rect(0, 180, 48, 48, NO, CGRectZero, 900, vf, &rad);
    assert(r0.origin.x == 48 && r0.origin.y == 108 && r0.size.width == 180 && r0.size.height == 180 && rad == 90);

    // Large selection: lower-left + 12pt inset, full 180pt.
    NSRect r1 = hex_cam_place_rect(0, 180, 48, 48, YES, CGRectMake(100, 100, 800, 600), 900, vf, &rad);
    assert(r1.origin.x == 112 && r1.origin.y == 212 && r1.size.width == 180 && r1.size.height == 180 && rad == 90);

    // Small selection (400x300): shrinks to 0.35 * 300 = 105.
    NSRect r2 = hex_cam_place_rect(1, 180, 48, 48, YES, CGRectMake(200, 200, 400, 300), 900, vf, &rad);
    assert(r2.size.width == 105 && r2.size.height == 105 && rad == 24);
    assert(r2.origin.x == 212 && r2.origin.y == 412);

    // Tiny selection (100x100): floors at kHexCamMin (64).
    NSRect r3 = hex_cam_place_rect(2, 180, 48, 48, YES, CGRectMake(200, 200, 100, 100), 900, vf, &rad);
    assert(r3.size.width == round(64 * 0.78) && r3.size.height == round(64 * 1.12) && rad == 24);

    // Selection overlapping bottom Dock and left edge: clamped to visibleFrame.
    NSRect r4 = hex_cam_place_rect(0, 180, 48, 48, YES, CGRectMake(-50, 300, 800, 600), 900, vf, &rad);
    assert(r4.origin.x == 0 && r4.origin.y == 60);

    // Selection near right/top edge: clamped inside visibleFrame.
    NSRect r5 = hex_cam_place_rect(0, 180, 48, 48, YES, CGRectMake(1400, 0, 800, 600), 900, vf, &rad);
    assert(r5.origin.x == 1440 - 180 && r5.origin.y == 312);

    // Invalid NaN selection falls back to anchor placement.
    NSRect r6 = hex_cam_place_rect(0, 180, 48, 48, YES, CGRectMake(NAN, 0, 800, 600), 900, vf, &rad);
    assert(NSEqualRects(r6, r0));

    // Selection rect setter/clearer.
    hex_cam_pip_set_selection_rect(10, 20, 300, 200);
    assert(g_cam_has_sel && g_cam_sel_quartz.size.width == 300);
    hex_cam_pip_set_selection_rect(0, 0, 0, 0);
    assert(!g_cam_has_sel);

    // TCC auth result state transitions (NSApp is nil, so no UI or AVCaptureDevice is touched).
    assert(NSApp == nil);
    uint64_t w0 = atomic_load(&g_test_wakes);
    pthread_mutex_lock(&g_cam_mu);
    g_cam_want_visible = true;
    uint64_t g0 = ++g_cam_gen;
    pthread_mutex_unlock(&g_cam_mu);
    atomic_store(&g_cam_auth_requested, true);
    hex_cam_handle_auth_result(NO);
    assert(!atomic_load(&g_cam_auth_requested));
    assert(!g_cam_want_visible && g_cam_gen == g0 + 1);
    assert(atomic_load(&g_test_wakes) == w0 + 1);

    // Granted while still requested preserves want_visible and resets auth_requested.
    pthread_mutex_lock(&g_cam_mu);
    g_cam_want_visible = true;
    ++g_cam_gen;
    pthread_mutex_unlock(&g_cam_mu);
    atomic_store(&g_cam_auth_requested, true);
    hex_cam_handle_auth_result(YES);
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    assert(!atomic_load(&g_cam_auth_requested));
    assert(g_cam_want_visible);
    assert(hex_mac_cam_pip_set(0, 0, 0, 0, 0) == 1u);
    assert(!g_cam_want_visible);
}

static BOOL write_silent_wav(NSURL *url, double seconds) {
    uint32_t sr = 48000, frames = (uint32_t)llround(seconds * (double)sr), dataBytes = frames * 2u;
    uint8_t *buf = (uint8_t *)calloc(44u + dataBytes, 1u);
    if (!buf) return NO;
    memcpy(buf + 0, "RIFF", 4); uint32_t riff = 36u + dataBytes; memcpy(buf + 4, &riff, 4);
    memcpy(buf + 8, "WAVEfmt ", 8); uint32_t fmtSize = 16u; memcpy(buf + 16, &fmtSize, 4);
    uint16_t pcm = 1u, ch = 1u, bits = 16u; uint32_t byteRate = sr * 2u;
    memcpy(buf + 20, &pcm, 2); memcpy(buf + 22, &ch, 2); memcpy(buf + 24, &sr, 4);
    memcpy(buf + 28, &byteRate, 4); memcpy(buf + 32, &ch, 2); memcpy(buf + 34, &bits, 2);
    memcpy(buf + 36, "data", 4); memcpy(buf + 40, &dataBytes, 4);
    NSData *d = [NSData dataWithBytes:buf length:(NSUInteger)(44u + dataBytes)];
    free(buf);
    return [d writeToURL:url atomically:YES];
}

static AVAssetTrack *load_first_audio_track(NSURL *url, double *outDurationSec) {
    AVURLAsset *a = [AVURLAsset URLAssetWithURL:url options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    __block NSArray<AVAssetTrack *> *tracks = @[];
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [a loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) {
        (void)e; if (tr) tracks = tr; dispatch_semaphore_signal(sem);
    }];
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) != 0) return nil;
    if (tracks.count == 0) return nil;
    if (outDurationSec) *outDurationSec = CMTimeGetSeconds(tracks.firstObject.timeRange.duration);
    return tracks.firstObject;
}

static BOOL write_black_mp4(NSURL *url, int w, int h, int fps, int frames) {
    NSError *err = nil;
    AVAssetWriter *wr = [[AVAssetWriter alloc] initWithURL:url fileType:AVFileTypeMPEG4 error:&err];
    if (!wr) return NO;
    NSDictionary *vset = @{
        AVVideoCodecKey: AVVideoCodecTypeH264,
        AVVideoWidthKey: @(w),
        AVVideoHeightKey: @(h),
    };
    AVAssetWriterInput *in = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:vset];
    in.expectsMediaDataInRealTime = NO;
    NSDictionary *pbAttrs = @{
        (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
        (NSString *)kCVPixelBufferWidthKey: @(w),
        (NSString *)kCVPixelBufferHeightKey: @(h),
    };
    AVAssetWriterInputPixelBufferAdaptor *ad =
        [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:in
                                                                         sourcePixelBufferAttributes:pbAttrs];
    if (![wr canAddInput:in]) return NO;
    [wr addInput:in];
    if (![wr startWriting]) return NO;
    [wr startSessionAtSourceTime:kCMTimeZero];
    for (int i = 0; i < frames; i++) {
        while (!in.isReadyForMoreMediaData) usleep(2000);
        CVPixelBufferRef pb = NULL;
        if (CVPixelBufferPoolCreatePixelBuffer(kCFAllocatorDefault, ad.pixelBufferPool, &pb) != kCVReturnSuccess || !pb) return NO;
        CVPixelBufferLockBaseAddress(pb, 0);
        uint8_t *base = (uint8_t *)CVPixelBufferGetBaseAddress(pb);
        size_t bpr = CVPixelBufferGetBytesPerRow(pb);
        for (int y = 0; y < h; y++) {
            uint8_t *row = base + (size_t)y * bpr;
            for (int x = 0; x < w; x++) {
                row[x * 4 + 0] = 0;
                row[x * 4 + 1] = 0;
                row[x * 4 + 2] = 0;
                row[x * 4 + 3] = 255;
            }
        }
        CVPixelBufferUnlockBaseAddress(pb, 0);
        BOOL ok = [ad appendPixelBuffer:pb withPresentationTime:CMTimeMake(i, fps)];
        CVPixelBufferRelease(pb);
        if (!ok) return NO;
    }
    [in markAsFinished];
    [wr endSessionAtSourceTime:CMTimeMake(frames, fps)];
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [wr finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(sem); }];
    long rc = dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC));
    return rc == 0 && wr.status == AVAssetWriterStatusCompleted;
}

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
static uint8_t max_luma_in_rect(NSURL *url, double sec, int rx, int ry, int rw, int rh) {
    AVURLAsset *a = [AVURLAsset URLAssetWithURL:url options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:a];
    gen.appliesPreferredTrackTransform = YES;
    gen.requestedTimeToleranceBefore = kCMTimeZero;
    gen.requestedTimeToleranceAfter = kCMTimeZero;
    NSError *err = nil;
    CGImageRef img = [gen copyCGImageAtTime:CMTimeMakeWithSeconds(sec, 600) actualTime:NULL error:&err];
    assert(img != NULL);
    size_t w = CGImageGetWidth(img), h = CGImageGetHeight(img);
    uint8_t *buf = (uint8_t *)calloc(w * h * 4u, 1u);
    assert(buf != NULL);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(buf, w, h, 8, w * 4u, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    assert(ctx != NULL);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), img);
    CGContextRelease(ctx);
    CGImageRelease(img);
    uint8_t mx = 0;
    int x0 = rx < 0 ? 0 : rx, y0 = ry < 0 ? 0 : ry;
    int x1 = (rx + rw > (int)w) ? (int)w : (rx + rw);
    int y1 = (ry + rh > (int)h) ? (int)h : (ry + rh);
    for (int y = y0; y < y1; y++) {
        for (int x = x0; x < x1; x++) {
            size_t o = ((size_t)y * w + (size_t)x) * 4u;
            uint8_t v = buf[o];
            if (buf[o + 1] > v) v = buf[o + 1];
            if (buf[o + 2] > v) v = buf[o + 2];
            if (v > mx) mx = v;
        }
    }
    free(buf);
    return mx;
}
#pragma clang diagnostic pop

static BOOL run_export_with_tracks_sync(AVAsset *asset, NSArray<AVAssetTrack *> *audio, double s0, double s1,
                                        int targetLongEdge, int qIdx, NSURL *dst, NSString * __autoreleasing *outErr) {
    __block BOOL finished = NO, ok = NO;
    __block NSString *errMsg = nil;
    ReLayerMask none; memset(&none, 0, sizeof(none));
    re_export_recording_with_layers_async(
        asset, audio ?: @[], -1, NO, 100, -1, NO, 100, s0, s1, targetLongEdge, qIdx, none, @[], CGSizeZero, dst, nil,
        ^(BOOL success, NSString *err) {
            ok = success;
            errMsg = err;
            finished = YES;
        });
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:15.0];
    while (!finished && [deadline timeIntervalSinceNow] > 0.0) {
        [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                 beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    }
    if (outErr) *outErr = errMsg;
    return finished && ok;
}

static BOOL run_export_sync(AVAsset *asset, double s0, double s1, int targetLongEdge, int qIdx,
                            ReLayerMask layers, NSArray<HexReLayerEvent *> *ev, CGSize ref,
                            NSURL *dst, NSString * __autoreleasing *outPreset) {
    __block BOOL finished = NO, ok = NO;
    __block NSString *errMsg = nil;
    AVAssetExportSession *sess = re_export_recording_with_layers_async(
        asset, @[], -1, NO, 100, -1, NO, 100, s0, s1, targetLongEdge, qIdx, layers, ev, ref, dst, nil,
        ^(BOOL success, NSString *err) {
            ok = success;
            errMsg = err;
            finished = YES;
        });
    if (outPreset) *outPreset = sess.presetName;
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:15.0];
    while (!finished && [deadline timeIntervalSinceNow] > 0.0) {
        [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                 beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    }
    if (!finished || !ok) {
        fprintf(stderr, "export failed (finished=%d, err=%s)\n", (int)finished, errMsg.UTF8String ?: "(nil)");
    }
    return finished && ok;
}

static void test_synthetic_export_burns_effects_and_cleans_partial(void) {
    NSString *dir = make_temp_dir();
    NSURL *src = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"src.mp4"] isDirectory:NO];
    assert(write_black_mp4(src, 320, 180, 10, 10)); // 1.0s

    // 2x Retina-like refSize (160x90 -> 320x180). Click at (40, 20) -> pixel (80, 40) from top.
    NSString *sideJson =
        @"{\"version\":1,\"width\":160,\"height\":90,\"camera\":false,\"drawing\":false,"
        @"\"clicks\":true,\"shortcuts\":true,\"events\":["
        @"{\"kind\":\"click\",\"t_ms\":400,\"button\":\"left\",\"x\":40,\"y\":20},"
        @"{\"kind\":\"key\",\"t_ms\":500,\"label\":\"⌘K\"}"
        @"]}";
    NSString *sidePath = [src.path stringByAppendingString:@".hex-layers.json"];
    assert([[sideJson dataUsingEncoding:NSUTF8StringEncoding] writeToFile:sidePath atomically:YES]);

    NSArray<HexReLayerEvent *> *ev = nil;
    CGSize ref = CGSizeZero;
    ReLayerMask layers = re_load_layers_sidecar_events(src.path, &ev, &ref);
    assert(layers.hasSidecar && ev.count == 2u);

    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:src options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];

    // Trimmed [0.2, 1.0]: click at export t=0.2s, key at export t=0.3s.
    NSURL *burned = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"burned.mp4"] isDirectory:NO];
    NSString *preset = nil;
    assert(run_export_sync(asset, 0.2, 1.0, 0, 3, layers, ev, ref, burned, &preset));
    assert([preset isEqualToString:AVAssetExportPresetHighestQuality]);
    assert_no_partial_files(dir);
    struct stat st;
    assert(lstat(burned.path.fileSystemRepresentation, &st) == 0 && (st.st_mode & 0777) == 0600);

    uint8_t beforeClick = max_luma_in_rect(burned, 0.05, 40, 0, 80, 80);
    uint8_t beforeClickFar = max_luma_in_rect(burned, 0.05, 220, 0, 80, 80);
    uint8_t duringClickTop = max_luma_in_rect(burned, 0.25, 40, 0, 80, 80);
    uint8_t duringClickBot = max_luma_in_rect(burned, 0.25, 40, 100, 80, 80);
    uint8_t duringKeyPill = max_luma_in_rect(burned, 0.50, 90, 90, 140, 85);
    uint8_t afterClickTop = max_luma_in_rect(burned, 0.75, 40, 0, 80, 80);
    assert(beforeClick < 25 && beforeClickFar < 25);
    assert(duringClickTop > 100);
    assert(duringClickBot < 25);
    assert(duringKeyPill > 100);
    assert(afterClickTop < 25);

    // Downscaled export (320x180 -> 160x90) with burned effects exercises non-identity transform path.
    NSURL *scaled = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"scaled.mp4"] isDirectory:NO];
    assert(run_export_sync(asset, 0.2, 1.0, 160, 3, layers, ev, ref, scaled, &preset));
    assert(max_luma_in_rect(scaled, 0.25, 20, 0, 40, 40) > 100);
    assert(max_luma_in_rect(scaled, 0.05, 20, 0, 40, 40) < 25);
    assert_no_partial_files(dir);

    // Disabled layers + untrimmed + High -> fast passthrough path untouched.
    ReLayerMask disabled = layers;
    disabled.visClicks = NO;
    disabled.visKeys = NO;
    NSURL *pass = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"pass.mp4"] isDirectory:NO];
    assert(run_export_sync(asset, 0.0, 1.0, 0, 3, disabled, ev, ref, pass, &preset));
    assert([preset isEqualToString:AVAssetExportPresetPassthrough]);
    assert_no_partial_files(dir);

    // Distinct qualityIdx 2 (Good) and 4 (Maximum, trimmed so no passthrough) export cleanly.
    NSURL *q2 = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"q2.mp4"] isDirectory:NO];
    assert(run_export_sync(asset, 0.0, 1.0, 0, 2, disabled, ev, ref, q2, &preset));
    assert([preset isEqualToString:AVAssetExportPreset1920x1080]);
    NSURL *q4 = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"q4.mp4"] isDirectory:NO];
    assert(run_export_sync(asset, 0.1, 0.9, 0, 4, disabled, ev, ref, q4, &preset));
    assert([preset isEqualToString:AVAssetExportPresetHEVCHighestQuality] ||
           [preset isEqualToString:AVAssetExportPresetHighestQuality]);
    assert_no_partial_files(dir);

    [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
}

static void test_optional_audio_tracks_skip_broken_and_keep_valid(void) {
    NSString *dir = make_temp_dir();
    NSURL *src = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"video-only.mp4"] isDirectory:NO];
    assert(write_black_mp4(src, 320, 180, 10, 10)); // 1.0s video, no audio
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:src options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];

    NSURL *shortWav = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"short.wav"] isDirectory:NO];
    NSURL *longWav = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"long.wav"] isDirectory:NO];
    assert(write_silent_wav(shortWav, 0.15));
    assert(write_silent_wav(longWav, 1.2));
    double shortDur = 0.0, longDur = 0.0;
    AVAssetTrack *shortTrack = load_first_audio_track(shortWav, &shortDur);
    AVAssetTrack *longTrack = load_first_audio_track(longWav, &longDur);
    assert(shortTrack != nil && longTrack != nil);
    assert(shortDur > 0.05 && shortDur < 0.5 && longDur > 1.0);

    // Export range [0.5, 1.0] does not overlap the 0.15 s optional track (skip it) but does
    // overlap the 1.2 s track (keep it). The broken optional track must not fail the video export.
    NSURL *out = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"mixed.mp4"] isDirectory:NO];
    NSString *err = nil;
    assert(run_export_with_tracks_sync(asset, @[shortTrack, longTrack], 0.5, 1.0, 160, 3, out, &err));
    AVURLAsset *exported = [AVURLAsset URLAssetWithURL:out options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    __block NSArray<AVAssetTrack *> *vtr = @[], *atr = @[];
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [exported loadTracksWithMediaType:AVMediaTypeVideo completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) { (void)e; if (tr) vtr = tr; dispatch_semaphore_signal(sem); }];
    assert(dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
    [exported loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) { (void)e; if (tr) atr = tr; dispatch_semaphore_signal(sem); }];
    assert(dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
    assert(vtr.count == 1);
    assert(atr.count == 1);
    assert_no_partial_files(dir);

    // The primary video track failing still fails the export (audio-only asset has no video track).
    AVURLAsset *audioOnly = [AVURLAsset URLAssetWithURL:longWav options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    NSURL *badOut = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"bad.mp4"] isDirectory:NO];
    NSString *badErr = nil;
    assert(!run_export_with_tracks_sync(audioOnly, @[], 0.0, 0.5, 0, 3, badOut, &badErr));
    assert(badErr != nil && [badErr isEqualToString:@"Could not compose video track"]);
    assert_no_partial_files(dir);

    [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
}

static void test_audio_track_classification(void) {
    NSInteger mic = -99, sys = -99;
    re_classify_audio_tracks(@[], &mic, &sys);
    assert(mic == -1 && sys == -1);

    re_classify_audio_tracks(@[@""], &mic, &sys);
    assert(mic == 0 && sys == -1);

    // Untitled pair: writer adds system audio first (track 0), microphone second (track 1).
    re_classify_audio_tracks(@[@"", @""], &mic, &sys);
    assert(mic == 1 && sys == 0);

    re_classify_audio_tracks(@[@"Microphone", @"System audio"], &mic, &sys);
    assert(mic == 0 && sys == 1);

    re_classify_audio_tracks(@[@"System audio", @"Microphone"], &mic, &sys);
    assert(mic == 1 && sys == 0);

    re_classify_audio_tracks(@[@"Desktop", @"Voice"], &mic, &sys);
    assert(mic == 1 && sys == 0);

    re_classify_audio_tracks(@[@"Voice"], &mic, &sys);
    assert(mic == 0 && sys == -1);

    re_classify_audio_tracks(@[@"Mic", @"Extra"], &mic, &sys);
    assert(mic == 0 && sys == 1);

    re_classify_audio_tracks(@[@"App", @"Extra"], &mic, &sys);
    assert(mic == 1 && sys == 0);
}

static void test_valid_stem(void) {
    assert(re_valid_stem(@"Hex Recording 2026-12-18"));
    assert(re_valid_stem([@"a" stringByPaddingToLength:235 withString:@"a" startingAtIndex:0]));
    assert(!re_valid_stem([@"a" stringByPaddingToLength:236 withString:@"a" startingAtIndex:0]));
    // 78 CJK chars = 234 UTF-8 bytes (fits); 79 = 237 bytes (exceeds 255 - 20).
    assert(re_valid_stem([@"中" stringByPaddingToLength:78 withString:@"中" startingAtIndex:0]));
    assert(!re_valid_stem([@"中" stringByPaddingToLength:79 withString:@"中" startingAtIndex:0]));
    assert(!re_valid_stem(@""));
    assert(!re_valid_stem(@"."));
    assert(!re_valid_stem(@".."));
    assert(!re_valid_stem(@".hidden"));
    assert(!re_valid_stem(@"bad/name"));
    assert(!re_valid_stem(@"bad:name"));
    assert(!re_valid_stem(@"line\nbreak"));
    assert(!re_valid_stem(@"tab\there"));
    assert(!re_valid_stem(@"del\x7f!"));
}

static void test_export_range_clipped_to_video_track(void) {
    NSString *dir = make_temp_dir();
    NSURL *src = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"short-video.mp4"] isDirectory:NO];
    assert(write_black_mp4(src, 160, 90, 10, 10)); // 1.0s video
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:src options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];

    NSURL *longWav = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"long.wav"] isDirectory:NO];
    assert(write_silent_wav(longWav, 1.6));
    double longDur = 0.0;
    AVAssetTrack *longTrack = load_first_audio_track(longWav, &longDur);
    assert(longTrack != nil && longDur > 1.4);

    // Requested range extends past video end; audio also runs longer than video.
    NSURL *out = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"clipped.mp4"] isDirectory:NO];
    NSString *err = nil;
    assert(run_export_with_tracks_sync(asset, @[longTrack], 0.0, 1.8, 0, 3, out, &err));
    assert_no_partial_files(dir);

    AVURLAsset *exported = [AVURLAsset URLAssetWithURL:out options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    __block NSArray<AVAssetTrack *> *vtr = @[], *atr = @[];
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [exported loadTracksWithMediaType:AVMediaTypeVideo completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) { (void)e; if (tr) vtr = tr; dispatch_semaphore_signal(sem); }];
    assert(dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
    [exported loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) { (void)e; if (tr) atr = tr; dispatch_semaphore_signal(sem); }];
    assert(dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
    assert(vtr.count == 1 && atr.count == 1);
    double outDur = CMTimeGetSeconds(vtr.firstObject.timeRange.duration);
    assert(outDur > 0.8 && outDur < 1.1);

    // Requested range entirely past video end fails cleanly without leaving partial files.
    NSURL *miss = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"miss.mp4"] isDirectory:NO];
    NSString *missErr = nil;
    assert(!run_export_with_tracks_sync(asset, @[longTrack], 1.2, 1.6, 0, 3, miss, &missErr));
    assert(missErr != nil && [missErr isEqualToString:@"Could not compose video track"]);
    assert_no_partial_files(dir);

    [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
}

#import "rec_export_layers_tests.h"

int main(void) {
    @autoreleasepool {
        test_quality_preset_mapping();
        test_sidecar_parsing_and_safety();
        test_trim_offset_filtering();
        test_partial_mp4_helpers();
        test_cam_pip_placement_and_auth();
        test_synthetic_export_burns_effects_and_cleans_partial();
        test_optional_audio_tracks_skip_broken_and_keep_valid();
        test_export_camera_and_ink_layers();
        test_cam_track_writer_synthetic_lifecycle();
        test_audio_track_classification();
        test_valid_stem();
        test_export_range_clipped_to_video_track();
        printf("rec_export_tests: ok (12 suites)\n");
    }
    return 0;
}
