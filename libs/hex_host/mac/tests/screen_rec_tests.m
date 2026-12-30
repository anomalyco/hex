// Offscreen, silent ASan/UBSan tests for macOS screen_rec_mac.m / screen_rec_stream.h (#4809).
// Never creates a real SCStream, opens a window, touches displays/TCC, or plays audio.
#import <assert.h>
#import <dirent.h>
#import <fcntl.h>
#import <stdio.h>
#import <stdlib.h>
#import <string.h>
#import <unistd.h>

#define HEX_TEST_SCREEN_REC 1
#import "../screen_rec_mac.m"

static _Atomic uint32_t g_wake_count = 0;
void hex_mac_wake_ui(void) {
    atomic_fetch_add(&g_wake_count, 1u);
}
void hex_cam_pip_set_selection_rect(double x, double y, double w, double h) {
    (void)x; (void)y; (void)w; (void)h;
}

static int count_open_fds_in(const char *prefix) {
    char realPrefix[PATH_MAX];
    const char *p = realpath(prefix, realPrefix) ? realPrefix : prefix;
    size_t plen = strlen(p);
    DIR *d = opendir("/dev/fd");
    assert(d != NULL);
    int count = 0;
    struct dirent *ent = NULL;
    while ((ent = readdir(d)) != NULL) {
        if (ent->d_name[0] < '0' || ent->d_name[0] > '9') continue;
        int fd = atoi(ent->d_name);
        if (fd == dirfd(d)) continue;
        char buf[PATH_MAX];
        if (fcntl(fd, F_GETPATH, buf) == 0 && strncmp(buf, p, plen) == 0) {
            count++;
        }
    }
    closedir(d);
    return count;
}

static BOOL wait_for_fds_closed(const char *prefix, uint64_t timeoutMs) {
    uint64_t deadline = hex_now_ms() + timeoutMs;
    for (;;) {
        if (count_open_fds_in(prefix) == 0) return YES;
        if (hex_now_ms() >= deadline) return NO;
        usleep(10000);
    }
}

static BOOL dir_has_sb_file(NSString *dir) {
    NSArray<NSString *> *items = [[NSFileManager defaultManager] contentsOfDirectoryAtPath:dir error:nil];
    for (NSString *name in items) {
        if ([name containsString:@".sb-"]) return YES;
    }
    return NO;
}

static NSString *make_temp_root(const char *tag) {
    NSString *tmpl = [NSTemporaryDirectory() stringByAppendingPathComponent:
                      [NSString stringWithFormat:@"hex-srec-%s-XXXXXX", tag]];
    char *buf = strdup(tmpl.fileSystemRepresentation);
    assert(buf != NULL);
    assert(mkdtemp(buf) != NULL);
    NSString *out = [[NSFileManager defaultManager] stringWithFileSystemRepresentation:buf length:strlen(buf)];
    free(buf);
    return out;
}

static void drain_ctrl_queue(void) {
    dispatch_sync(hex_ctrl_queue(), ^{});
}

static BOOL wait_for_terminal(uint64_t timeoutMs) {
    uint64_t deadline = hex_now_ms() + timeoutMs;
    pthread_mutex_lock(&g_rec_mu);
    while (g_rec != nil) {
        uint64_t now = hex_now_ms();
        if (now >= deadline) break;
        uint64_t rem = deadline - now;
        struct timespec rel = { (time_t)(rem / 1000ULL), (long)((rem % 1000ULL) * 1000000ULL) };
        if (pthread_cond_timedwait_relative_np(&g_rec_cond, &g_rec_mu, &rel) == ETIMEDOUT) break;
    }
    BOOL done = (g_rec == nil);
    pthread_mutex_unlock(&g_rec_mu);
    return done;
}

static void reset_globals(void) {
    drain_ctrl_queue();
    pthread_mutex_lock(&g_rec_mu);
    g_rec = nil;
    g_cancel_latched = NO;
    g_committing = NO;
    g_elapsed_ms = 0;
    g_run_since_ms = 0;
    hex_rec_clear_error_locked();
    hex_state_set_locked(HEX_REC_IDLE);
    pthread_mutex_unlock(&g_rec_mu);
    g_stop_capture_timeout_ns = 6ULL * NSEC_PER_SEC;
    g_finish_writing_timeout_ns = 20ULL * NSEC_PER_SEC;
    atomic_store_explicit(&g_mic_muted, 0u, memory_order_release);
    atomic_store_explicit(&g_sys_muted, 0u, memory_order_release);
}

static CMSampleBufferRef make_video_sbuf(int w, int h, int idx, int fps) {
    CVPixelBufferRef pb = NULL;
    NSDictionary *attrs = @{ (id)kCVPixelBufferIOSurfacePropertiesKey: @{} };
    CVReturn cr = CVPixelBufferCreate(kCFAllocatorDefault, (size_t)w, (size_t)h,
                                      kCVPixelFormatType_32BGRA, (__bridge CFDictionaryRef)attrs, &pb);
    assert(cr == kCVReturnSuccess && pb != NULL);
    CVPixelBufferLockBaseAddress(pb, 0);
    uint8_t *base = (uint8_t *)CVPixelBufferGetBaseAddress(pb);
    size_t bpr = CVPixelBufferGetBytesPerRow(pb);
    for (int y = 0; y < h; y++) {
        memset(base + (size_t)y * bpr, (uint8_t)((idx * 29 + y) & 0xff), (size_t)w * 4u);
    }
    CVPixelBufferUnlockBaseAddress(pb, 0);
    CMVideoFormatDescriptionRef fmt = NULL;
    assert(CMVideoFormatDescriptionCreateForImageBuffer(kCFAllocatorDefault, pb, &fmt) == noErr);
    CMSampleTimingInfo ti = {
        .duration = CMTimeMake(1, fps),
        .presentationTimeStamp = CMTimeMake(idx, fps),
        .decodeTimeStamp = kCMTimeInvalid,
    };
    CMSampleBufferRef sb = NULL;
    assert(CMSampleBufferCreateForImageBuffer(kCFAllocatorDefault, pb, true, NULL, NULL, fmt, &ti, &sb) == noErr);
    CFRelease(fmt);
    CFRelease(pb);
    return sb;
}

static CMSampleBufferRef make_audio_sbuf(CMTime pts, int frames) {
    AudioStreamBasicDescription asbd = {
        .mSampleRate = 48000.0,
        .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        .mBytesPerPacket = 8,
        .mFramesPerPacket = 1,
        .mBytesPerFrame = 8,
        .mChannelsPerFrame = 2,
        .mBitsPerChannel = 32,
    };
    CMAudioFormatDescriptionRef fmt = NULL;
    assert(CMAudioFormatDescriptionCreate(kCFAllocatorDefault, &asbd, 0, NULL, 0, NULL, NULL, &fmt) == noErr);
    size_t bytes = (size_t)frames * 8u;
    CMBlockBufferRef bb = NULL;
    assert(CMBlockBufferCreateWithMemoryBlock(kCFAllocatorDefault, NULL, bytes, kCFAllocatorDefault,
                                              NULL, 0, bytes, kCMBlockBufferAssureMemoryNowFlag, &bb) == noErr);
    assert(CMBlockBufferFillDataBytes(0, bb, 0, bytes) == noErr);
    CMSampleBufferRef sb = NULL;
    assert(CMAudioSampleBufferCreateReadyWithPacketDescriptions(
        kCFAllocatorDefault, bb, fmt, frames, pts, NULL, &sb) == noErr);
    CFRelease(bb);
    CFRelease(fmt);
    return sb;
}

static HexScreenRecorder *make_recorder(NSString *root, NSString **outTempPath, NSURL **outFinalURL,
                                        uint64_t capSys, uint64_t capMic) {
    NSURL *finalURL = [NSURL fileURLWithPath:[root stringByAppendingPathComponent:@"recording.mp4"] isDirectory:NO];
    NSURL *tempURL = hex_rec_partial_url(finalURL, @"hex-rec-test");
    assert(tempURL != nil);
    HexScreenRecorder *rec = [[HexScreenRecorder alloc] initWithMode:0 wid:0 x:0 y:0 w:320 h:240
        fps:30 hevc:0 maxHeight:0 scale1x:1 capSys:capSys capMic:capMic
        finalURL:finalURL tempURL:tempURL];
    assert(rec != nil);
    if (outTempPath) *outTempPath = tempURL.path;
    if (outFinalURL) *outFinalURL = finalURL;
    return rec;
}

@interface FakeWriterInput : NSObject
@property (nonatomic, assign) BOOL readyForMoreMediaData;
@property (nonatomic, assign) BOOL appendResult;
@property (nonatomic, assign) int appendCount;
@property (nonatomic, assign) int markFinishedCount;
@end
@implementation FakeWriterInput
- (instancetype)init {
    if (!(self = [super init])) return nil;
    _readyForMoreMediaData = YES;
    _appendResult = YES;
    return self;
}
- (BOOL)isReadyForMoreMediaData {
    return _readyForMoreMediaData;
}
- (BOOL)appendSampleBuffer:(CMSampleBufferRef)sbuf {
    (void)sbuf;
    _appendCount++;
    return _appendResult;
}
- (void)markAsFinished {
    _markFinishedCount++;
}
@end

@interface FakeAssetWriter : NSObject
@property (atomic, assign) AVAssetWriterStatus status;
@property (atomic, strong) NSError *error;
@property (atomic, assign) int cancelCount;
@property (atomic, assign) int finishCount;
@property (atomic, assign) BOOL holdFinish;
@property (atomic, copy) void (^heldHandler)(void);
@property (nonatomic, copy) NSString *checkDirOnDealloc;
@property (nonatomic, assign) _Atomic int *dirExistedOnDealloc;
@property (nonatomic, strong) dispatch_semaphore_t finishEntered;
@end
@implementation FakeAssetWriter
- (instancetype)init {
    if (!(self = [super init])) return nil;
    _status = AVAssetWriterStatusWriting;
    return self;
}
- (void)endSessionAtSourceTime:(CMTime)endTime {
    (void)endTime;
}
- (void)cancelWriting {
    self.cancelCount = self.cancelCount + 1;
    self.status = AVAssetWriterStatusCancelled;
}
- (void)finishWritingWithCompletionHandler:(void (^)(void))handler {
    self.finishCount = self.finishCount + 1;
    if (self.holdFinish) {
        self.heldHandler = handler;
        if (self.finishEntered) dispatch_semaphore_signal(self.finishEntered);
        return;
    }
    self.status = AVAssetWriterStatusCompleted;
    if (self.finishEntered) dispatch_semaphore_signal(self.finishEntered);
    if (handler) handler();
}
- (void)dealloc {
    if (_checkDirOnDealloc && _dirExistedOnDealloc) {
        BOOL exists = [[NSFileManager defaultManager] fileExistsAtPath:_checkDirOnDealloc];
        atomic_store(_dirExistedOnDealloc, exists ? 1 : 0);
    }
}
@end

@interface FakeSCStream : NSObject
@property (atomic, assign) int removeOutputCount;
@property (atomic, assign) int stopCount;
@property (atomic, copy) void (^heldStopHandler)(NSError *);
@end
@implementation FakeSCStream
- (BOOL)removeStreamOutput:(id)output type:(SCStreamOutputType)type error:(NSError **)error {
    (void)output;
    (void)type;
    (void)error;
    self.removeOutputCount = self.removeOutputCount + 1;
    return YES;
}
- (void)stopCaptureWithCompletionHandler:(void (^)(NSError *))handler {
    self.stopCount = self.stopCount + 1;
    self.heldStopHandler = handler;
}
@end

static void test_writer_config_no_sb_and_readable(void) {
    NSString *root = make_temp_root("cfg");
    NSURL *url = [NSURL fileURLWithPath:[root stringByAppendingPathComponent:@"recording.mp4"]];
    @autoreleasepool {
        NSError *err = nil;
        AVAssetWriter *w = [[AVAssetWriter alloc] initWithURL:url fileType:AVFileTypeMPEG4 error:&err];
        assert(w != nil && err == nil);
        hex_screen_rec_configure_writer(w);
        assert(w.shouldOptimizeForNetworkUse == NO);
        assert(CMTimeCompare(w.movieFragmentInterval, CMTimeMakeWithSeconds(10, 1)) == 0);
        // Use a 2 s fragment interval over 6 s of synthetic media so multiple fragments flush.
        w.movieFragmentInterval = CMTimeMakeWithSeconds(2, 1);

        AVAssetWriterInput *vin = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:@{
            AVVideoCodecKey: AVVideoCodecTypeH264,
            AVVideoWidthKey: @320,
            AVVideoHeightKey: @240,
            AVVideoCompressionPropertiesKey: @{
                AVVideoAverageBitRateKey: @1000000,
                AVVideoAllowFrameReorderingKey: @NO,
            },
        }];
        vin.expectsMediaDataInRealTime = YES;
        [w addInput:vin];

        AudioChannelLayout acl;
        memset(&acl, 0, sizeof(acl));
        acl.mChannelLayoutTag = kAudioChannelLayoutTag_Stereo;
        AVAssetWriterInput *ain = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:@{
            AVFormatIDKey: @(kAudioFormatMPEG4AAC),
            AVSampleRateKey: @48000,
            AVNumberOfChannelsKey: @2,
            AVEncoderBitRateKey: @128000,
            AVChannelLayoutKey: [NSData dataWithBytes:&acl length:sizeof(acl)],
        }];
        ain.expectsMediaDataInRealTime = YES;
        [w addInput:ain];

        assert([w startWriting]);
        [w startSessionAtSourceTime:kCMTimeZero];
        for (int i = 0; i < 60; i++) {
            while (!vin.isReadyForMoreMediaData) usleep(1000);
            CMSampleBufferRef vs = make_video_sbuf(320, 240, i, 10);
            assert([vin appendSampleBuffer:vs]);
            CFRelease(vs);
            while (!ain.isReadyForMoreMediaData) usleep(1000);
            CMSampleBufferRef as = make_audio_sbuf(CMTimeMake((int64_t)i * 4800, 48000), 4800);
            assert([ain appendSampleBuffer:as]);
            CFRelease(as);
            if (i == 30) {
                assert(!dir_has_sb_file(root));
                NSDictionary *attrs = [[NSFileManager defaultManager] attributesOfItemAtPath:url.path error:nil];
                assert([attrs fileSize] > 0);
            }
        }
        [vin markAsFinished];
        [ain markAsFinished];
        [w endSessionAtSourceTime:CMTimeMake(6, 1)];
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        [w finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(sem); }];
        assert(dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC)) == 0);
        assert(w.status == AVAssetWriterStatusCompleted);
        assert(!dir_has_sb_file(root));
        vin = nil;
        ain = nil;
        w = nil;
    }
    assert(count_open_fds_in(root.fileSystemRepresentation) == 0);

    @autoreleasepool {
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url
                                                options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
        dispatch_semaphore_t lsem = dispatch_semaphore_create(0);
        __block BOOL hasVideo = NO;
        __block BOOL hasAudio = NO;
        [asset loadTracksWithMediaType:AVMediaTypeVideo completionHandler:^(NSArray<AVAssetTrack *> *tracks, NSError *e) {
            hasVideo = (e == nil && tracks.count == 1);
            dispatch_semaphore_signal(lsem);
        }];
        assert(dispatch_semaphore_wait(lsem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
        [asset loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray<AVAssetTrack *> *tracks, NSError *e) {
            hasAudio = (e == nil && tracks.count == 1);
            dispatch_semaphore_signal(lsem);
        }];
        assert(dispatch_semaphore_wait(lsem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
        assert(hasVideo && hasAudio);

        AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
        gen.requestedTimeToleranceBefore = kCMTimeZero;
        gen.requestedTimeToleranceAfter = kCMTimeZero;
        __block BOOL gotImage = NO;
        [gen generateCGImageAsynchronouslyForTime:CMTimeMake(3, 1)
                                completionHandler:^(CGImageRef img, CMTime actual, NSError *e) {
            (void)actual;
            gotImage = (e == nil && img != NULL);
            dispatch_semaphore_signal(lsem);
        }];
        assert(dispatch_semaphore_wait(lsem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
        assert(gotImage);
    }
    [[NSFileManager defaultManager] removeItemAtPath:root error:nil];
}

static void test_normal_finish_releases_fds_immediately(void) {
    reset_globals();
    NSString *root = make_temp_root("norm");
    NSString *tempDir = nil;
    NSURL *finalURL = nil;
    @autoreleasepool {
        HexScreenRecorder *rec = make_recorder(root, &tempDir, &finalURL, 0, 0);
        AVAssetWriter *w = [[AVAssetWriter alloc] initWithURL:rec->_tempURL fileType:AVFileTypeMPEG4 error:nil];
        assert(w != nil);
        hex_screen_rec_configure_writer(w);
        AVAssetWriterInput *vin = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:@{
            AVVideoCodecKey: AVVideoCodecTypeH264,
            AVVideoWidthKey: @320,
            AVVideoHeightKey: @240,
        }];
        vin.expectsMediaDataInRealTime = YES;
        [w addInput:vin];
        assert([w startWriting]);
        [w startSessionAtSourceTime:kCMTimeZero];
        CMSampleBufferRef vs = make_video_sbuf(320, 240, 0, 10);
        assert([vin appendSampleBuffer:vs]);
        CFRelease(vs);

        rec->_writer = w;
        rec->_videoInput = vin;
        rec->_sessionStarted = YES;
        rec->_sessionStartPTS = kCMTimeZero;
        rec->_lastPTS = CMTimeMake(1, 10);
        [rec setStopHostSeconds:0.2];
        pthread_mutex_lock(&g_rec_mu);
        g_rec = rec;
        hex_state_set_locked(HEX_REC_STOPPING);
        pthread_mutex_unlock(&g_rec_mu);

        // Calling scheduleFinishOnce twice must only run finishOnOutputQueue once.
        [rec scheduleFinishOnce];
        [rec scheduleFinishOnce];
        vin = nil;
        w = nil;
        rec = nil;
    }
    assert(wait_for_terminal(10000));
    drain_ctrl_queue();
    assert(hex_mac_screen_rec_status() == HEX_REC_IDLE);
    assert(![[NSFileManager defaultManager] fileExistsAtPath:tempDir]);
    NSDictionary *attrs = [[NSFileManager defaultManager] attributesOfItemAtPath:finalURL.path error:nil];
    assert([attrs fileSize] > 0);
    // Cancellable finish timer must not keep AVAssetWriter (and its FD) alive for 20 s.
    assert(count_open_fds_in(root.fileSystemRepresentation) == 0);
    [[NSFileManager defaultManager] removeItemAtPath:root error:nil];
}

static void test_stop_capture_timeout_detaches_and_finishes_once(void) {
    reset_globals();
    g_stop_capture_timeout_ns = 100ULL * NSEC_PER_MSEC;
    NSString *root = make_temp_root("stoptmo");
    NSString *tempDir = nil;
    NSURL *finalURL = nil;
    FakeSCStream *fakeStream = [[FakeSCStream alloc] init];
    FakeAssetWriter *fakeWriter = [[FakeAssetWriter alloc] init];
    FakeWriterInput *fakeVin = [[FakeWriterInput alloc] init];
    HexScreenRecorder *rec = make_recorder(root, &tempDir, &finalURL, 0, 1);
    assert([@"mp4" writeToURL:rec->_tempURL atomically:YES encoding:NSUTF8StringEncoding error:nil]);
    rec->_stream = (SCStream *)fakeStream;
    rec->_writer = (AVAssetWriter *)fakeWriter;
    rec->_videoInput = (AVAssetWriterInput *)fakeVin;
    rec->_startCompleted = YES;
    rec->_sessionStarted = YES;
    rec->_sessionStartPTS = kCMTimeZero;
    rec->_lastPTS = CMTimeMake(1, 10);
    pthread_mutex_lock(&g_rec_mu);
    g_rec = rec;
    hex_state_set_locked(HEX_REC_STOPPING);
    pthread_mutex_unlock(&g_rec_mu);

    dispatch_async(hex_ctrl_queue(), ^{ [rec stopCaptureNowOnCtrl]; });
    assert(wait_for_terminal(5000));
    drain_ctrl_queue();
    assert(fakeStream.stopCount == 1);
    assert(fakeStream.removeOutputCount >= 2);
    assert(fakeWriter.finishCount == 1);
    assert(hex_mac_screen_rec_status() == HEX_REC_IDLE);

    // Late stopCapture callback must not invoke finishOnOutputQueue a second time.
    void (^late)(NSError *) = fakeStream.heldStopHandler;
    fakeStream.heldStopHandler = nil;
    assert(late != nil);
    late(nil);
    dispatch_sync(rec->_outputQueue, ^{});
    drain_ctrl_queue();
    assert(fakeWriter.finishCount == 1);
    [[NSFileManager defaultManager] removeItemAtPath:root error:nil];
}

static void test_finish_timeout_cancels_and_defers_temp_removal(void) {
    reset_globals();
    g_finish_writing_timeout_ns = 100ULL * NSEC_PER_MSEC;
    NSString *root = make_temp_root("fintmo");
    NSString *tempDir = nil;
    NSURL *finalURL = nil;
    FakeAssetWriter *fakeWriter = [[FakeAssetWriter alloc] init];
    fakeWriter.holdFinish = YES;
    FakeWriterInput *fakeVin = [[FakeWriterInput alloc] init];
    HexScreenRecorder *rec = make_recorder(root, &tempDir, &finalURL, 0, 0);
    assert([@"mp4" writeToURL:rec->_tempURL atomically:YES encoding:NSUTF8StringEncoding error:nil]);
    rec->_writer = (AVAssetWriter *)fakeWriter;
    rec->_videoInput = (AVAssetWriterInput *)fakeVin;
    rec->_sessionStarted = YES;
    rec->_sessionStartPTS = kCMTimeZero;
    rec->_lastPTS = CMTimeMake(1, 10);
    pthread_mutex_lock(&g_rec_mu);
    g_rec = rec;
    hex_state_set_locked(HEX_REC_STOPPING);
    pthread_mutex_unlock(&g_rec_mu);

    [rec scheduleFinishOnce];
    assert(wait_for_terminal(5000));
    drain_ctrl_queue();
    assert(hex_mac_screen_rec_status() == HEX_REC_FAILED);
    assert(fakeWriter.cancelCount == 1);
    assert(rec->_writer == nil);
    uint8_t errBuf[256];
    uint64_t errLen = hex_mac_screen_rec_last_error(errBuf, sizeof(errBuf) - 1u);
    errBuf[errLen] = '\0';
    assert(strstr((const char *)errBuf, "Timed out finalizing recording") != NULL);
    // Temp dir must stay intact while finishWritingWithCompletionHandler is still in flight.
    assert([[NSFileManager defaultManager] fileExistsAtPath:tempDir]);

    void (^held)(void) = fakeWriter.heldHandler;
    fakeWriter.heldHandler = nil;
    assert(held != nil);
    held();
    drain_ctrl_queue();
    assert(![[NSFileManager defaultManager] fileExistsAtPath:tempDir]);
    [[NSFileManager defaultManager] removeItemAtPath:root error:nil];
}

static void test_cancel_while_stopping_cancels_in_flight_finish(void) {
    reset_globals();
    NSString *root = make_temp_root("canstop");
    NSString *tempDir = nil;
    NSURL *finalURL = nil;
    FakeAssetWriter *fakeWriter = [[FakeAssetWriter alloc] init];
    fakeWriter.holdFinish = YES;
    fakeWriter.finishEntered = dispatch_semaphore_create(0);
    FakeWriterInput *fakeVin = [[FakeWriterInput alloc] init];
    HexScreenRecorder *rec = make_recorder(root, &tempDir, &finalURL, 0, 0);
    assert([@"mp4" writeToURL:rec->_tempURL atomically:YES encoding:NSUTF8StringEncoding error:nil]);
    rec->_writer = (AVAssetWriter *)fakeWriter;
    rec->_videoInput = (AVAssetWriterInput *)fakeVin;
    rec->_sessionStarted = YES;
    rec->_sessionStartPTS = kCMTimeZero;
    rec->_lastPTS = CMTimeMake(1, 10);
    pthread_mutex_lock(&g_rec_mu);
    g_rec = rec;
    hex_state_set_locked(HEX_REC_STOPPING);
    pthread_mutex_unlock(&g_rec_mu);

    [rec scheduleFinishOnce];
    assert(dispatch_semaphore_wait(fakeWriter.finishEntered, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
    assert(hex_mac_screen_rec_stop(1) == 1u);
    assert(wait_for_terminal(5000));
    drain_ctrl_queue();
    assert(hex_mac_screen_rec_status() == HEX_REC_IDLE);
    assert(fakeWriter.cancelCount == 1);
    assert([[NSFileManager defaultManager] fileExistsAtPath:tempDir]);

    void (^held)(void) = fakeWriter.heldHandler;
    fakeWriter.heldHandler = nil;
    assert(held != nil);
    held();
    drain_ctrl_queue();
    assert(![[NSFileManager defaultManager] fileExistsAtPath:tempDir]);
    [[NSFileManager defaultManager] removeItemAtPath:root error:nil];
}

static void test_writer_released_before_remove_temp_and_cancel_closes_fd(void) {
    reset_globals();
    NSString *root = make_temp_root("order");
    NSString *tempDir = nil;
    NSURL *finalURL = nil;
    _Atomic int dirExisted = -1;
    @autoreleasepool {
        HexScreenRecorder *rec = make_recorder(root, &tempDir, &finalURL, 0, 0);
        assert([@"mp4" writeToURL:rec->_tempURL atomically:YES encoding:NSUTF8StringEncoding error:nil]);
        FakeAssetWriter *fw = [[FakeAssetWriter alloc] init];
        fw.checkDirOnDealloc = tempDir;
        fw.dirExistedOnDealloc = &dirExisted;
        rec->_writer = (AVAssetWriter *)fw;
        rec->_sessionStarted = YES;
        pthread_mutex_lock(&g_rec_mu);
        g_rec = rec;
        g_cancel_latched = YES;
        hex_state_set_locked(HEX_REC_STOPPING);
        pthread_mutex_unlock(&g_rec_mu);
        [rec scheduleFinishOnce];
        fw = nil;
        rec = nil;
    }
    assert(wait_for_terminal(5000));
    drain_ctrl_queue();
    assert(atomic_load(&dirExisted) == 1);
    assert(![[NSFileManager defaultManager] fileExistsAtPath:tempDir]);

    // Real AVAssetWriter cancelled mid-write must leave zero open FDs and remove tempDir.
    reset_globals();
    NSString *tempDir2 = nil;
    NSURL *finalURL2 = nil;
    @autoreleasepool {
        HexScreenRecorder *rec = make_recorder(root, &tempDir2, &finalURL2, 0, 0);
        AVAssetWriter *w = [[AVAssetWriter alloc] initWithURL:rec->_tempURL fileType:AVFileTypeMPEG4 error:nil];
        hex_screen_rec_configure_writer(w);
        AVAssetWriterInput *vin = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:@{
            AVVideoCodecKey: AVVideoCodecTypeH264,
            AVVideoWidthKey: @320,
            AVVideoHeightKey: @240,
        }];
        vin.expectsMediaDataInRealTime = YES;
        [w addInput:vin];
        assert([w startWriting]);
        [w startSessionAtSourceTime:kCMTimeZero];
        CMSampleBufferRef vs = make_video_sbuf(320, 240, 0, 10);
        assert([vin appendSampleBuffer:vs]);
        CFRelease(vs);
        rec->_writer = w;
        rec->_videoInput = vin;
        rec->_sessionStarted = YES;
        pthread_mutex_lock(&g_rec_mu);
        g_rec = rec;
        g_cancel_latched = YES;
        hex_state_set_locked(HEX_REC_STOPPING);
        pthread_mutex_unlock(&g_rec_mu);
        [rec scheduleFinishOnce];
        vin = nil;
        w = nil;
        rec = nil;
    }
    assert(wait_for_terminal(5000));
    drain_ctrl_queue();
    assert(![[NSFileManager defaultManager] fileExistsAtPath:tempDir2]);
    // AVFoundation finishes closing a cancelled writer's FD asynchronously on its internal queue.
    assert(wait_for_fds_closed(root.fileSystemRepresentation, 2000));
    [[NSFileManager defaultManager] removeItemAtPath:root error:nil];
}

static void test_audio_append_failure_marks_finished_once(void) {
    reset_globals();
    NSString *root = make_temp_root("audfail");
    NSString *tempDir = nil;
    NSURL *finalURL = nil;
    FakeAssetWriter *fw = [[FakeAssetWriter alloc] init];
    FakeWriterInput *vin = [[FakeWriterInput alloc] init];
    FakeWriterInput *sin = [[FakeWriterInput alloc] init];
    FakeWriterInput *min = [[FakeWriterInput alloc] init];
    sin.appendResult = NO;
    min.appendResult = NO;
    HexScreenRecorder *rec = make_recorder(root, &tempDir, &finalURL, 1, 1);
    assert([@"mp4" writeToURL:rec->_tempURL atomically:YES encoding:NSUTF8StringEncoding error:nil]);
    rec->_writer = (AVAssetWriter *)fw;
    rec->_videoInput = (AVAssetWriterInput *)vin;
    rec->_sysAudioInput = (AVAssetWriterInput *)sin;
    rec->_micAudioInput = (AVAssetWriterInput *)min;
    rec->_sessionStarted = YES;
    double nowSec = hex_host_seconds();
    rec->_sessionStartPTS = CMTimeMakeWithSeconds(nowSec, 48000);
    rec->_lastPTS = rec->_sessionStartPTS;
    atomic_store(&rec->_accepting, true);
    pthread_mutex_lock(&g_rec_mu);
    g_rec = rec;
    hex_state_set_locked(HEX_REC_RECORDING);
    pthread_mutex_unlock(&g_rec_mu);

    FakeSCStream *fakeStream = [[FakeSCStream alloc] init];
    SCStream *streamArg = (SCStream *)fakeStream;
    CMSampleBufferRef sb = make_audio_sbuf(CMTimeMakeWithSeconds(nowSec + 0.05, 48000), 1024);
    dispatch_sync(rec->_outputQueue, ^{
        [rec stream:streamArg didOutputSampleBuffer:sb ofType:SCStreamOutputTypeAudio];
        [rec stream:streamArg didOutputSampleBuffer:sb ofType:SCStreamOutputTypeMicrophone];
        // Second call must be ignored once failed.
        [rec stream:streamArg didOutputSampleBuffer:sb ofType:SCStreamOutputTypeAudio];
        [rec stream:streamArg didOutputSampleBuffer:sb ofType:SCStreamOutputTypeMicrophone];
    });
    CFRelease(sb);

    assert(rec->_sysFailed && rec->_sysFinished && sin.markFinishedCount == 1 && sin.appendCount == 1);
    assert(rec->_micFailed && rec->_micFinished && min.markFinishedCount == 1 && min.appendCount == 1);

    atomic_store(&rec->_accepting, false);
    pthread_mutex_lock(&g_rec_mu);
    hex_state_set_locked(HEX_REC_STOPPING);
    pthread_mutex_unlock(&g_rec_mu);
    [rec scheduleFinishOnce];
    assert(wait_for_terminal(5000));
    drain_ctrl_queue();
    // finishOnOutputQueue must not call markAsFinished a second time on already-failed inputs.
    assert(vin.markFinishedCount == 1);
    assert(sin.markFinishedCount == 1);
    assert(min.markFinishedCount == 1);
    assert(hex_mac_screen_rec_status() == HEX_REC_IDLE);
    [[NSFileManager defaultManager] removeItemAtPath:root error:nil];
}

#import "screen_rec_layers_tests.h"
#import "rec_area_frame_tests.h"

int main(void) {
    @autoreleasepool {
        test_writer_config_no_sb_and_readable();
        test_normal_finish_releases_fds_immediately();
        test_stop_capture_timeout_detaches_and_finishes_once();
        test_finish_timeout_cancels_and_defers_temp_removal();
        test_cancel_while_stopping_cancels_in_flight_finish();
        test_writer_released_before_remove_temp_and_cancel_closes_fd();
        test_audio_append_failure_marks_finished_once();
        test_pause_safe_timeline_math();
        test_sck_exclusion_predicate();
        test_cam_span_norm_and_coalescing();
        test_sidecar_v2_strokes_pause_and_roundtrip();
        test_raf_local_hole_geometry();
        test_raf_shade_rects();
        test_raf_draw_frame();
        test_raf_panel_exclusion_and_lifecycle();
        printf("screen_rec_tests: 15/15 passed\n");
    }
    return 0;
}
