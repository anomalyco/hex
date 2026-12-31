// Integration tests for editable Camera PiP + Drawing (live ink) export compositing
// and synthetic cam_track_writer.h lifecycle (#4247, #4260).
// Included by rec_export_tests.m. Zero live camera/SCK capture.

static BOOL write_solid_mp4(NSURL *url, int w, int h, int fps, int frames, uint8_t r, uint8_t g, uint8_t b) {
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
                row[x * 4 + 0] = b;
                row[x * 4 + 1] = g;
                row[x * 4 + 2] = r;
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
static void sample_rgb_at(NSURL *url, double sec, int px, int py, uint8_t *outR, uint8_t *outG, uint8_t *outB) {
    AVURLAsset *a = [AVURLAsset URLAssetWithURL:url options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:a];
    gen.appliesPreferredTrackTransform = YES;
    gen.requestedTimeToleranceBefore = kCMTimeZero;
    gen.requestedTimeToleranceAfter = kCMTimeZero;
    NSError *err = nil;
    CGImageRef img = [gen copyCGImageAtTime:CMTimeMakeWithSeconds(sec, 600) actualTime:NULL error:&err];
    assert(img != NULL);
    size_t w = CGImageGetWidth(img), h = CGImageGetHeight(img);
    assert(px >= 0 && py >= 0 && (size_t)px < w && (size_t)py < h);
    uint8_t *buf = (uint8_t *)calloc(w * h * 4u, 1u);
    assert(buf != NULL);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(buf, w, h, 8, w * 4u, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    assert(ctx != NULL);
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), img);
    CGContextRelease(ctx);
    CGImageRelease(img);
    size_t o = ((size_t)py * w + (size_t)px) * 4u;
    *outR = buf[o];
    *outG = buf[o + 1];
    *outB = buf[o + 2];
    free(buf);
}
#pragma clang diagnostic pop

static BOOL run_sidecar_export_sync(AVAsset *asset, double s0, double s1, ReLayerMask layers,
                                    NSArray<HexReLayerEvent *> *ev, NSArray<HexReStroke *> *strokes,
                                    NSArray<HexReCamSpan *> *spans, NSString *camPath, BOOL mirrored,
                                    CGSize ref, NSURL *dst, NSString * __autoreleasing *outPreset) {
    __block BOOL finished = NO, ok = NO;
    __block NSString *errMsg = nil;
    AVAssetExportSession *sess = re_export_recording_with_sidecar_async(
        asset, @[], -1, NO, 100, -1, NO, 100, s0, s1, 0, 3,
        layers, ev, strokes, spans, camPath, mirrored, ref, dst, nil,
        ^(BOOL success, NSString *err) { ok = success; errMsg = err; finished = YES; });
    if (outPreset) *outPreset = sess.presetName;
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:15.0];
    while (!finished && [deadline timeIntervalSinceNow] > 0.0) {
        [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                 beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    }
    if (!finished || !ok) {
        fprintf(stderr, "sidecar export failed (finished=%d, err=%s)\n", (int)finished, errMsg.UTF8String ?: "(nil)");
    }
    return finished && ok;
}

static void test_export_camera_and_ink_layers(void) {
    NSString *dir = make_temp_dir();
    NSURL *src = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"screen.mp4"] isDirectory:NO];
    NSURL *cam = [NSURL fileURLWithPath:re_camera_sidecar_path(src.path) isDirectory:NO];
    // 2.0 s dark screen (400x300) + 2.0 s bright teal/green camera (160x120).
    assert(write_solid_mp4(src, 400, 300, 10, 20, 12, 12, 16));
    assert(write_solid_mp4(cam, 160, 120, 10, 20, 0, 210, 160));

    // Circle PiP at (0.05, 0.50, 0.30, 0.40) -> pixel rect (20, 150, 120, 120), center (80, 210), corner (24, 154).
    // Bright red horizontal ink stroke at y=60 from x=200..360 (width 12) active [200ms, 1800ms].
    NSString *json =
        @"{\"version\":2,\"width\":400,\"height\":300,\"camera\":true,\"camera_mirrored\":true,"
        @"\"drawing\":true,\"clicks\":false,\"shortcuts\":false,\"events\":[],"
        @"\"strokes\":[{\"start_ms\":200,\"lift_ms\":400,\"end_ms\":1800,\"fade_ms\":0,"
        @"\"color\":\"#FF2020\",\"width\":12,\"tool\":\"ink\","
        @"\"points\":[[200,60,0],[280,60,50],[360,60,100]]}],"
        @"\"camera_spans\":[{\"start_ms\":0,\"end_ms\":2000,\"cam_start_ms\":0,\"shape\":0,"
        @"\"rect\":{\"x\":0.05,\"y\":0.50,\"w\":0.30,\"h\":0.40}}]}";
    assert([[json dataUsingEncoding:NSUTF8StringEncoding] writeToFile:re_layers_sidecar_path(src.path) atomically:YES]);

    NSArray<HexReLayerEvent *> *ev = nil;
    NSArray<HexReStroke *> *strokes = nil;
    NSArray<HexReCamSpan *> *spans = nil;
    NSString *camPath = nil;
    BOOL mirrored = NO;
    CGSize ref = CGSizeZero;
    ReLayerMask m = re_load_layers_sidecar_full(src.path, &ev, &strokes, &spans, &camPath, &mirrored, &ref);
    assert(m.hasSidecar && m.capCam && m.visCam && m.capDraw && m.visDraw && mirrored);
    assert(strokes.count == 1u && spans.count == 1u);

    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:src options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];

    // 1. Both ON (untrimmed, no clicks/keys) -> must NOT passthrough; burns camera circle + red ink.
    NSURL *outOn = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"on.mp4"] isDirectory:NO];
    NSString *preset = nil;
    assert(run_sidecar_export_sync(asset, 0.0, 2.0, m, ev, strokes, spans, camPath, mirrored, ref, outOn, &preset));
    assert(![preset isEqualToString:AVAssetExportPresetPassthrough]);
    uint8_t r = 0, g = 0, b = 0;
    sample_rgb_at(outOn, 0.8, 80, 210, &r, &g, &b);   // inside circle PiP -> bright teal/green
    assert(g > 150 && b > 100 && r < 60);
    sample_rgb_at(outOn, 0.8, 24, 154, &r, &g, &b);   // outside circle corner (inside bbox) -> dark screen
    assert(g < 45 && b < 45 && r < 45);
    sample_rgb_at(outOn, 0.8, 280, 60, &r, &g, &b);   // on ink stroke -> bright red
    assert(r > 170 && g < 70 && b < 70);
    sample_rgb_at(outOn, 0.05, 280, 60, &r, &g, &b);  // before stroke start_ms -> dark screen
    assert(r < 40 && g < 40 && b < 40);

    // 2. Both OFF -> clean screen (passthrough when untrimmed).
    ReLayerMask off = m;
    off.visCam = NO;
    off.visDraw = NO;
    NSURL *outOff = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"off.mp4"] isDirectory:NO];
    assert(run_sidecar_export_sync(asset, 0.0, 2.0, off, ev, strokes, spans, camPath, mirrored, ref, outOff, &preset));
    assert([preset isEqualToString:AVAssetExportPresetPassthrough]);
    sample_rgb_at(outOff, 0.8, 80, 210, &r, &g, &b);
    assert(r < 40 && g < 40 && b < 40);
    sample_rgb_at(outOff, 0.8, 280, 60, &r, &g, &b);
    assert(r < 40 && g < 40 && b < 40);

    // 3. Trimmed export [0.5, 1.5] with both ON -> in-flight stroke and camera both visible at t=0.3.
    NSURL *outTrim = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"trim.mp4"] isDirectory:NO];
    assert(run_sidecar_export_sync(asset, 0.5, 1.5, m, ev, strokes, spans, camPath, mirrored, ref, outTrim, &preset));
    sample_rgb_at(outTrim, 0.3, 80, 210, &r, &g, &b);
    assert(g > 150 && r < 60);
    sample_rgb_at(outTrim, 0.3, 280, 60, &r, &g, &b);
    assert(r > 170 && g < 70);

    // 4. Corrupt & missing .hex-camera.mp4 -> primary export still succeeds cleanly (and keeps ink).
    NSString *corruptPath = [dir stringByAppendingPathComponent:@"corrupt.hex-camera.mp4"];
    assert([[@"not-an-mp4" dataUsingEncoding:NSUTF8StringEncoding] writeToFile:corruptPath atomically:YES]);
    NSURL *outCorrupt = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"corrupt-out.mp4"] isDirectory:NO];
    assert(run_sidecar_export_sync(asset, 0.0, 1.5, m, ev, strokes, spans, corruptPath, mirrored, ref, outCorrupt, &preset));
    sample_rgb_at(outCorrupt, 0.8, 80, 210, &r, &g, &b);
    assert(g < 40);
    sample_rgb_at(outCorrupt, 0.8, 280, 60, &r, &g, &b);
    assert(r > 170);

    NSString *missingPath = [dir stringByAppendingPathComponent:@"missing.hex-camera.mp4"];
    NSURL *outMissing = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"missing-out.mp4"] isDirectory:NO];
    assert(run_sidecar_export_sync(asset, 0.0, 1.5, m, ev, strokes, spans, missingPath, mirrored, ref, outMissing, &preset));
    assert_no_partial_files(dir);

    [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
}

static void test_cam_track_writer_synthetic_lifecycle(void) {
    NSString *dir = make_temp_dir();
    NSString *vid = [dir stringByAppendingPathComponent:@"take.mp4"];
    NSString *camOut = re_camera_sidecar_path(vid);

    // 0 frames -> returns 0 and leaves no sidecar or partial file.
    ctw_rec_begin(vid.fileSystemRepresentation, CGRectMake(0, 0, 800, 600), 10.0);
    ctw_rec_anchor_frame(10.0);
    HexCamSpan spans[8];
    uint32_t n = 0;
    int mir = 0;
    assert(ctw_rec_finish(vid.fileSystemRepresentation, 1, 11.0, spans, 8, &n, &mir) == 0);
    assert(n == 0 && ![[NSFileManager defaultManager] fileExistsAtPath:camOut]);
    assert_no_partial_files(dir);

    // Synthetic frames with pause/resume + shape change -> publishes 0600 .hex-camera.mp4 + spans.
    CVPixelBufferRef pb = NULL;
    assert(CVPixelBufferCreate(kCFAllocatorDefault, 160, 120, kCVPixelFormatType_32BGRA, NULL, &pb) == kCVReturnSuccess);
    CVPixelBufferLockBaseAddress(pb, 0);
    memset(CVPixelBufferGetBaseAddress(pb), 0x80, CVPixelBufferGetBytesPerRow(pb) * 120u);
    CVPixelBufferUnlockBaseAddress(pb, 0);

    ctw_note_layout(true, 0, CGRectMake(20, 20, 160, 160), 600.0);
    ctw_rec_begin(vid.fileSystemRepresentation, CGRectMake(0, 0, 800, 600), 50.0);
    ctw_rec_anchor_frame(50.0);
    dispatch_sync(ctw_queue(), ^{
        ctw_handle_pixel_buffer_q(pb, 50.0);
        ctw_handle_pixel_buffer_q(pb, 50.1);
        ctw_handle_pixel_buffer_q(pb, 50.2);
    });
    ctw_rec_set_paused(1, 50.25);
    dispatch_sync(ctw_queue(), ^{
        ctw_handle_pixel_buffer_q(pb, 51.0); // dropped while paused
    });
    ctw_rec_set_paused(0, 52.25); // 2.0 s pause
    ctw_note_layout(true, 1, CGRectMake(20, 20, 160, 160), 600.0); // shape -> square
    dispatch_sync(ctw_queue(), ^{
        ctw_handle_pixel_buffer_q(pb, 52.3); // movie 300 ms
        ctw_handle_pixel_buffer_q(pb, 52.4); // movie 400 ms
    });
    assert(ctw_rec_finish(vid.fileSystemRepresentation, 1, 52.5, spans, 8, &n, &mir) == 1);
    assert(mir == 1 && n == 2u);
    assert(spans[0].shape == 0 && spans[0].start_ms == 0u && spans[0].cam_start_ms == 0u);
    assert(spans[1].shape == 1 && spans[1].start_ms == 300u && spans[1].cam_start_ms > 200u);
    struct stat st;
    assert(lstat(camOut.fileSystemRepresentation, &st) == 0 && S_ISREG(st.st_mode) && (st.st_mode & 0777) == 0600);
    assert_no_partial_files(dir);

    // Cancel discards partial file.
    NSString *vid2 = [dir stringByAppendingPathComponent:@"cancel.mp4"];
    ctw_rec_begin(vid2.fileSystemRepresentation, CGRectMake(0, 0, 800, 600), 60.0);
    ctw_rec_anchor_frame(60.0);
    dispatch_sync(ctw_queue(), ^{ ctw_handle_pixel_buffer_q(pb, 60.0); });
    assert(ctw_rec_finish(NULL, 0, -1.0, NULL, 0, NULL, NULL) == 0);
    assert(![[NSFileManager defaultManager] fileExistsAtPath:re_camera_sidecar_path(vid2)]);
    assert_no_partial_files(dir);

    ctw_note_layout(false, 0, CGRectZero, 0.0);
    CVPixelBufferRelease(pb);
    [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
}
