#include <math.h>
#include <stdint.h>

static uint32_t hex_even_dim(double v, uint32_t min_dim, uint32_t max_dim) {
    if (!isfinite(v) || v <= (double)min_dim) return min_dim;
    if (v >= (double)max_dim) return max_dim;
    uint32_t even = (uint32_t)(floor(v / 2.0) * 2.0);
    if (even < min_dim) return min_dim;
    if (even > max_dim) return max_dim;
    return even;
}

// Returns 1x1 when max_h == 1 because even rounding cannot fit a positive even height <= 1.
static void hex_screen_rec_fit_size(uint32_t src_w, uint32_t src_h, uint32_t max_h, uint32_t *out_w, uint32_t *out_h) {
    if (src_w == 0 || src_h == 0) {
        if (out_w) *out_w = 0;
        if (out_h) *out_h = 0;
        return;
    }
    uint32_t cap_h = 16384u;
    if (max_h > 0 && max_h < cap_h) {
        cap_h = (max_h >= 2u) ? (max_h & ~1u) : 1u;
    }
    uint32_t min_dim = (cap_h < 36u) ? cap_h : 36u;
    double target_w = (double)src_w;
    double target_h = (double)src_h;
    if (max_h > 0 && target_h > (double)cap_h) {
        target_w *= (double)cap_h / target_h;
        target_h = (double)cap_h;
    }
    double min_side = fmin(target_w, target_h);
    if (min_side > 0.0 && min_side < (double)min_dim) {
        double up = (double)min_dim / min_side;
        if (max_h > 0) {
            double max_up = (double)cap_h / target_h;
            if (up >= max_up) {
                target_w *= max_up;
                target_h = (double)cap_h;
                up = 0.0;
            }
        }
        if (up > 1.0) {
            target_w *= up;
            target_h *= up;
        }
    }
    if (max_h > 0 && target_h > (double)cap_h) target_h = (double)cap_h;
    if (out_w) *out_w = hex_even_dim(target_w, min_dim, 16384u);
    if (out_h) *out_h = hex_even_dim(target_h, min_dim, cap_h);
}

static void hex_screen_rec_cap_codec(uint32_t w, uint32_t h, int hevc, uint32_t *out_w, uint32_t *out_h) {
    if (w == 0u || h == 0u) {
        if (out_w) *out_w = 0u;
        if (out_h) *out_h = 0u;
        return;
    }
    uint32_t rw = w, rh = h;
    if (!hevc) {
        if (w > 4096u || h > 4096u || (uint64_t)w * (uint64_t)h > 4096ull * 2304ull) {
            uint32_t lim_w = (w >= h) ? 3840u : 2160u;
            uint32_t lim_h = (w >= h) ? 2160u : 3840u;
            double s = fmin((double)lim_w / (double)w, (double)lim_h / (double)h);
            rw = hex_even_dim(round((double)w * s), 2u, lim_w);
            rh = hex_even_dim(round((double)h * s), 2u, lim_h);
        }
    } else {
        uint32_t lim_w = (w >= h) ? 8192u : 4320u;
        uint32_t lim_h = (w >= h) ? 4320u : 8192u;
        if (w > lim_w || h > lim_h) {
            double s = fmin((double)lim_w / (double)w, (double)lim_h / (double)h);
            rw = hex_even_dim(round((double)w * s), 2u, lim_w);
            rh = hex_even_dim(round((double)h * s), 2u, lim_h);
        }
    }
    if (out_w) *out_w = rw;
    if (out_h) *out_h = rh;
}

#ifndef HEX_TEST_SCREEN_REC_FIT_ONLY
#import "hex_host.h"
#import "screen_rec_effects.h"
#import <Foundation/Foundation.h>
#import <AppKit/AppKit.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <CoreAudio/CoreAudio.h>
#include <errno.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

enum { HEX_REC_IDLE = 0, HEX_REC_STARTING = 1, HEX_REC_RECORDING = 2, HEX_REC_PAUSED = 3, HEX_REC_STOPPING = 4, HEX_REC_FAILED = 5 };
typedef struct { double start; double end; } HexPauseInterval;

@class HexScreenRecorder;
static pthread_mutex_t g_rec_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_rec_cond = PTHREAD_COND_INITIALIZER;
static atomic_uint_fast64_t g_state_atomic = HEX_REC_IDLE;
static uint64_t g_state = HEX_REC_IDLE;
static uint64_t g_elapsed_ms = 0;
static uint64_t g_run_since_ms = 0;
static BOOL g_cancel_latched = NO;
static BOOL g_committing = NO;
static _Atomic uint32_t g_mic_muted = 0;
static _Atomic uint32_t g_sys_muted = 0;
static _Atomic uint32_t g_mic_level_bits = 0;
static _Atomic uint32_t g_sys_level_bits = 0;
static _Atomic uint64_t g_video_offset_ms = 0;
static _Atomic uint32_t g_rec_quality = 1;
static char g_last_error[512];
static char g_mic_uid[256];
static HexScreenRecorder *g_rec = nil;

static dispatch_queue_t hex_ctrl_queue(void) {
    static dispatch_queue_t q;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_autorelease_frequency(
            DISPATCH_QUEUE_SERIAL, DISPATCH_AUTORELEASE_FREQUENCY_WORK_ITEM);
        q = dispatch_queue_create("com.bloodhex.screenrec.ctrl", attr);
    });
    return q;
}
static inline void hex_state_set_locked(uint64_t v) {
    g_state = v;
    atomic_store(&g_state_atomic, (uint_fast64_t)v);
}
static inline void hex_rec_clear_error_locked(void) {
    g_last_error[0] = '\0';
}
static void hex_rec_set_error(const char *msg, BOOL force) {
    if (!msg || msg[0] == '\0') return;
    pthread_mutex_lock(&g_rec_mu);
    if (force || g_last_error[0] == '\0') {
        uint64_t n = hex_utf8_safe_prefix(msg, (uint64_t)strlen(msg), sizeof(g_last_error) - 1u);
        if (n > 0u) memcpy(g_last_error, msg, (size_t)n);
        g_last_error[n] = '\0';
    }
    pthread_mutex_unlock(&g_rec_mu);
    fprintf(stderr, "[blood-hex] screen_rec: %s\n", msg);
}
static void hex_rec_set_error_ns(NSString *msg, BOOL force) {
    if (!msg || msg.length == 0u) return;
    const char *u = msg.UTF8String;
    if (u) hex_rec_set_error(u, force);
}
static void hex_rec_fmt_error(const char *ctx, NSError *err, BOOL force) {
    if (err) {
        hex_rec_set_error_ns([NSString stringWithFormat:@"%s: %@ (%@ %ld)",
                              ctx, err.localizedDescription ?: @"unknown error",
                              err.domain ?: @"err", (long)err.code], force);
    } else {
        hex_rec_set_error(ctx, force);
    }
}
static inline uint64_t hex_now_ms(void) { return (uint64_t)(clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ULL); }
static inline double hex_host_seconds(void) { return CMTimeGetSeconds(CMClockGetTime(CMClockGetHostTimeClock())); }
static void hex_set_track_name(AVAssetWriterInput *input, NSString *name) {
    AVMutableMetadataItem *item = [AVMutableMetadataItem metadataItem];
    item.keySpace = AVMetadataKeySpaceQuickTimeUserData;
    item.key = AVMetadataQuickTimeUserDataKeyTrackName;
    item.value = name;
    input.metadata = @[item];
}
static void hex_rec_update_audio_level(CMSampleBufferRef sbuf, _Atomic uint32_t *slot) {
    CMAudioFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(sbuf);
    const AudioStreamBasicDescription *asbd = fmt ? CMAudioFormatDescriptionGetStreamBasicDescription(fmt) : NULL;
    if (!asbd || asbd->mFormatID != kAudioFormatLinearPCM || asbd->mChannelsPerFrame == 0u) return;
    if ((asbd->mFormatFlags & kAudioFormatFlagIsBigEndian) != 0u) return;
    BOOL isFloat32 = ((asbd->mFormatFlags & kAudioFormatFlagIsFloat) != 0u && asbd->mBitsPerChannel == 32u);
    BOOL isInt16 = ((asbd->mFormatFlags & kAudioFormatFlagIsSignedInteger) != 0u && asbd->mBitsPerChannel == 16u);
    if (!isFloat32 && !isInt16) return;

    size_t needed = 0;
    OSStatus st = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sbuf, &needed, NULL, 0, NULL, NULL, 0, NULL);
    if (st != noErr || needed == 0 || needed > 65536u) return;

    uint8_t stackBuf[512] __attribute__((aligned(16)));
    AudioBufferList *heapAbl = NULL;
    AudioBufferList *abl = NULL;
    if (needed <= sizeof(stackBuf)) {
        abl = (AudioBufferList *)stackBuf;
    } else {
        heapAbl = (AudioBufferList *)malloc(needed);
        if (!heapAbl) return;
        abl = heapAbl;
    }
    CMBlockBufferRef blockBuf = NULL;
    st = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sbuf, NULL, abl, needed, kCFAllocatorDefault, kCFAllocatorDefault, 0, &blockBuf);
    if (st == noErr) {
        float peak = 0.0f;
        for (UInt32 bi = 0; bi < abl->mNumberBuffers; bi++) {
            const uint8_t *data = (const uint8_t *)abl->mBuffers[bi].mData;
            UInt32 bytes = abl->mBuffers[bi].mDataByteSize;
            if (!data || bytes == 0u) continue;
            if (isFloat32) {
                UInt32 count = bytes / (UInt32)sizeof(float);
                for (UInt32 i = 0; i < count; i++) {
                    float v = 0.0f;
                    memcpy(&v, data + (size_t)i * sizeof(float), sizeof(v));
                    if (isfinite(v)) {
                        float a = fabsf(v);
                        if (a > peak) peak = a;
                    }
                }
            } else {
                UInt32 count = bytes / (UInt32)sizeof(int16_t);
                for (UInt32 i = 0; i < count; i++) {
                    int16_t v = 0;
                    memcpy(&v, data + (size_t)i * sizeof(int16_t), sizeof(v));
                    float a = fabsf((float)v / 32768.0f);
                    if (a > peak) peak = a;
                }
            }
        }
        float boosted = fminf(1.0f, fmaxf(0.0f, peak * 2.5f));
        uint32_t prevBits = atomic_load_explicit(slot, memory_order_relaxed);
        float prev = 0.0f;
        memcpy(&prev, &prevBits, sizeof(prev));
        if (!isfinite(prev) || prev < 0.0f || prev > 1.0f) prev = 0.0f;
        float smoothed = fminf(1.0f, fmaxf(0.0f, prev * 0.55f + boosted * 0.45f));
        uint32_t nextBits = 0u;
        memcpy(&nextBits, &smoothed, sizeof(nextBits));
        atomic_store_explicit(slot, nextBits, memory_order_relaxed);
    }
    if (blockBuf) CFRelease(blockBuf);
    free(heapAbl);
}
static CMSampleBufferRef hex_rec_copy_shifted_buffer(CMSampleBufferRef sbuf, double shiftSec) {
    if (CMSampleBufferGetNumSamples(sbuf) <= 0) return NULL;
    CMSampleTimingInfo info;
    if (CMSampleBufferGetSampleTimingInfo(sbuf, 0, &info) != noErr) return NULL;
    if (!CMTIME_IS_VALID(info.presentationTimeStamp)) return NULL;
    int32_t timescale = info.presentationTimeStamp.timescale > 0 ? info.presentationTimeStamp.timescale : 1000000000;
    CMTime pts = CMTimeSubtract(info.presentationTimeStamp, CMTimeMakeWithSeconds(shiftSec, timescale));
    if (!CMTIME_IS_VALID(pts)) return NULL;
    if (CMTimeCompare(pts, kCMTimeZero) < 0) pts = kCMTimeZero;
    info.presentationTimeStamp = pts;
    info.decodeTimeStamp = kCMTimeInvalid;
    CMSampleBufferRef out = NULL;
    return (CMSampleBufferCreateCopyWithNewTiming(kCFAllocatorDefault, sbuf, 1, &info, &out) == noErr) ? out : NULL;
}

@interface HexScreenRecorder : NSObject {
@public
    atomic_bool _accepting;
    uint64_t _startReqMs;
@private
    NSMutableArray<NSData *> *_pauses;
    double _pauseStart;
    double _stopHostSec;
    BOOL _sessionStarted;
    BOOL _startCompleted;
    atomic_bool _stopInitiated;
    BOOL _finishInitiated;
    BOOL _failed;
    BOOL _sysFailed;
    BOOL _micFailed;
    BOOL _hasLastVideoPTS;
    BOOL _hasLastSysPTS;
    BOOL _hasLastMicPTS;
    BOOL _hasMicOffset;
    double _micOffsetSec;
    CMTime _sessionStartPTS;
    CMTime _lastPTS;
    CMTime _lastVideoPTS;
    CMTime _lastSysPTS;
    CMTime _lastMicPTS;
    uint64_t _mode, _wid, _fps, _maxHeight, _capSys, _capMic;
    double _ax, _ay, _aw, _ah;
    CGRect _captureRect;
    BOOL _effectsStarted;
    BOOL _hevc, _scale1x;
    NSURL *_finalURL, *_tempURL;
    NSString *_tempDir;
    dispatch_queue_t _outputQueue;
    SCStream *_stream;
    AVAssetWriter *_writer;
    AVAssetWriterInput *_videoInput, *_sysAudioInput, *_micAudioInput;
}
- (instancetype)initWithMode:(uint64_t)mode wid:(uint64_t)wid x:(double)x y:(double)y w:(double)w h:(double)h
    fps:(uint64_t)fps hevc:(uint64_t)hevc maxHeight:(uint64_t)mh scale1x:(uint64_t)scale1x capSys:(uint64_t)capSys capMic:(uint64_t)capMic
    finalURL:(NSURL *)finalURL tempURL:(NSURL *)tempURL tempDir:(NSString *)tempDir;
- (void)begin;
- (void)setStopHostSeconds:(double)sec;
- (void)requestStopOnCtrl;
- (void)updateEffectsLiveOnCtrl:(uint64_t)flags;
- (void)detachStreamOutputs:(SCStream *)stream;
- (void)removeTemp;
- (BOOL)isCancelledLockedCheck:(uint64_t *)outState isOwner:(BOOL *)outOwner;
- (void)completeOnCtrlWithState:(uint64_t)finalState;
- (void)abortStartupWithFailed:(BOOL)failed;
- (BOOL)stillStartingOwner;
- (void)handleStartCompletion:(NSError *)error;
- (void)stopCaptureNowOnCtrl;
@end
@interface HexScreenRecorder (Stream) <SCStreamOutput, SCStreamDelegate>
- (BOOL)setUserPaused:(BOOL)wantPaused;
- (void)configureWithContent:(SCShareableContent *)content;
- (CMTime)adjustedStopPTS;
- (void)finishOnOutputQueue;
- (void)notifyFailure;
- (CMSampleBufferRef)copyRetimedBuffer:(CMSampleBufferRef)sbuf;
@end

@implementation HexScreenRecorder
- (instancetype)initWithMode:(uint64_t)mode wid:(uint64_t)wid x:(double)x y:(double)y w:(double)w h:(double)h
    fps:(uint64_t)fps hevc:(uint64_t)hevc maxHeight:(uint64_t)mh scale1x:(uint64_t)scale1x capSys:(uint64_t)capSys capMic:(uint64_t)capMic
    finalURL:(NSURL *)finalURL tempURL:(NSURL *)tempURL tempDir:(NSString *)tempDir {
    if (!(self = [super init])) return nil;
    _mode = mode; _wid = wid; _ax = x; _ay = y; _aw = w; _ah = h;
    _fps = fps; _hevc = (hevc != 0); _scale1x = (scale1x != 0); _maxHeight = mh; _capSys = capSys; _capMic = capMic;
    _finalURL = finalURL; _tempURL = tempURL; _tempDir = [tempDir copy];
    atomic_init(&_accepting, false);
    atomic_init(&_stopInitiated, false);
    _pauses = [NSMutableArray array]; _pauseStart = -1.0; _stopHostSec = -1.0;
    _sessionStartPTS = kCMTimeZero; _lastPTS = kCMTimeZero;
    _lastVideoPTS = kCMTimeInvalid; _lastSysPTS = kCMTimeInvalid; _lastMicPTS = kCMTimeInvalid;
    dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_autorelease_frequency(
        DISPATCH_QUEUE_SERIAL, DISPATCH_AUTORELEASE_FREQUENCY_WORK_ITEM);
    _outputQueue = dispatch_queue_create("com.bloodhex.screenrec.output", attr);
    return self;
}
- (void)detachStreamOutputs:(SCStream *)stream {
    if (!stream) return;
    NSError *rmErr = nil;
    [stream removeStreamOutput:self type:SCStreamOutputTypeScreen error:&rmErr];
    if (_capSys != 0) [stream removeStreamOutput:self type:SCStreamOutputTypeAudio error:&rmErr];
    if (_capMic != 0) {
        if (@available(macOS 15.0, *)) [stream removeStreamOutput:self type:SCStreamOutputTypeMicrophone error:&rmErr];
    }
}
- (void)removeTemp {
    if (_tempDir.length > 0) {
        [[NSFileManager defaultManager] removeItemAtPath:_tempDir error:nil];
        _tempDir = nil;
    }
}
- (BOOL)isCancelledLockedCheck:(uint64_t *)outState isOwner:(BOOL *)outOwner {
    pthread_mutex_lock(&g_rec_mu);
    BOOL owner = (g_rec == self);
    uint64_t st = owner ? g_state : HEX_REC_IDLE;
    BOOL c = owner ? g_cancel_latched : YES;
    pthread_mutex_unlock(&g_rec_mu);
    if (outState) *outState = st;
    if (outOwner) *outOwner = owner;
    return c;
}
- (void)completeOnCtrlWithState:(uint64_t)finalState {
    atomic_store(&_accepting, false);
    if (_effectsStarted) { hex_rec_effects_finish(NULL, false); _effectsStarted = NO; }
    [self removeTemp];
    [self detachStreamOutputs:_stream];
    _stream = nil; _writer = nil; _videoInput = nil; _sysAudioInput = nil; _micAudioInput = nil;
    pthread_mutex_lock(&g_rec_mu);
    if (g_rec == self) {
        uint64_t resolved = (g_cancel_latched && !g_committing) ? HEX_REC_IDLE : finalState;
        hex_state_set_locked(resolved);
        g_elapsed_ms = 0;
        g_run_since_ms = 0;
        atomic_store_explicit(&g_mic_level_bits, 0u, memory_order_relaxed);
        atomic_store_explicit(&g_sys_level_bits, 0u, memory_order_relaxed);
        if (resolved == HEX_REC_IDLE) hex_rec_clear_error_locked();
        g_cancel_latched = NO;
        g_committing = NO;
        g_rec = nil;
        pthread_cond_broadcast(&g_rec_cond);
    }
    pthread_mutex_unlock(&g_rec_mu);
    hex_mac_wake_ui();
}
/// Startup never writes a file, so any non-cancelled abort reports FAILED so callers never publish a missing path.
- (void)abortStartupWithFailed:(BOOL)failed {
    if (_finishInitiated) return;
    _finishInitiated = YES;
    atomic_store(&_accepting, false);
    pthread_mutex_lock(&g_rec_mu);
    if (failed) _failed = YES;
    BOOL owner = (g_rec == self);
    BOOL cancel = owner ? g_cancel_latched : YES;
    pthread_mutex_unlock(&g_rec_mu);
    if (_writer) [_writer cancelWriting];
    if (!owner) {
        if (_effectsStarted) { hex_rec_effects_finish(NULL, false); _effectsStarted = NO; }
        [self removeTemp]; [self detachStreamOutputs:_stream]; _stream = nil; _writer = nil; return;
    }
    [self completeOnCtrlWithState:(cancel ? HEX_REC_IDLE : HEX_REC_FAILED)];
}
- (BOOL)stillStartingOwner {
    if (_finishInitiated) return NO;
    pthread_mutex_lock(&g_rec_mu);
    BOOL ok = (g_rec == self && g_state == HEX_REC_STARTING && !g_cancel_latched);
    BOOL owner = (g_rec == self);
    pthread_mutex_unlock(&g_rec_mu);
    if (!owner) return NO;
    if (!ok) { [self abortStartupWithFailed:NO]; return NO; }
    return YES;
}
- (void)begin {
    if (![self stillStartingOwner]) return;
    if (!CGPreflightScreenCaptureAccess()) {
        hex_rec_set_error("Screen Recording permission is not granted", NO);
        [self abortStartupWithFailed:YES]; return;
    }
    HexScreenRecorder *keep = self;
    [SCShareableContent getShareableContentWithCompletionHandler:^(SCShareableContent *content, NSError *error) {
        dispatch_async(hex_ctrl_queue(), ^{ @autoreleasepool {
            if (error || !content) {
                BOOL owner = NO; (void)[keep isCancelledLockedCheck:NULL isOwner:&owner];
                if (owner && !keep->_finishInitiated) {
                    hex_rec_fmt_error("Failed to list shareable content", error, NO);
                    [keep abortStartupWithFailed:YES];
                }
            } else {
                [keep configureWithContent:content];
            }
        } });
    }];
}
- (void)handleStartCompletion:(NSError *)error {
    _startCompleted = YES;
    if (_finishInitiated) {
        if (!error && _stream) {
            SCStream *st = _stream;
            _stream = nil;
            HexScreenRecorder *keep = self;
            [st stopCaptureWithCompletionHandler:^(NSError *e) {
                @autoreleasepool {
                    if (e) fprintf(stderr, "[blood-hex] screen_rec: stopCapture warning: %s\n",
                                   e.localizedDescription.UTF8String ?: "unknown");
                    [keep detachStreamOutputs:st];
                }
            }];
        }
        return;
    }
    if (error) {
        BOOL cancel = [self isCancelledLockedCheck:NULL isOwner:NULL];
        if (!cancel) hex_rec_fmt_error("Failed to start screen capture", error, NO);
        else fprintf(stderr, "[blood-hex] screen_rec: startCapture ended during cancel: %s\n",
                     error.localizedDescription.UTF8String ?: "unknown");
        [self abortStartupWithFailed:!cancel];
        return;
    }
    BOOL shouldStop = NO;
    pthread_mutex_lock(&g_rec_mu);
    if (g_rec == self && g_state == HEX_REC_STARTING && !g_cancel_latched && !_failed) {
        hex_state_set_locked(HEX_REC_RECORDING);
        atomic_store(&_accepting, true);
        g_run_since_ms = hex_now_ms();
        g_elapsed_ms = 0;
    } else {
        shouldStop = YES;
    }
    pthread_mutex_unlock(&g_rec_mu);
    if (shouldStop) {
        [self stopCaptureNowOnCtrl];
    } else {
        uint64_t fx = hex_rec_effects_get_flags();
        if (fx != 0u) {
            hex_rec_effects_start(_captureRect, (fx & HEX_REC_FX_CLICKS) != 0u, (fx & HEX_REC_FX_KEYS) != 0u);
            _effectsStarted = YES;
        }
        hex_mac_wake_ui();
    }
}
- (void)updateEffectsLiveOnCtrl:(uint64_t)flags {
    if (_finishInitiated) return;
    uint64_t originMs = 0;
    pthread_mutex_lock(&g_rec_mu);
    BOOL active = (g_rec == self && (g_state == HEX_REC_RECORDING || g_state == HEX_REC_PAUSED));
    if (active) {
        uint64_t now = hex_now_ms();
        uint64_t el = g_elapsed_ms + (g_state == HEX_REC_RECORDING && now > g_run_since_ms ? (now - g_run_since_ms) : 0u);
        originMs = (now > el) ? (now - el) : 0u;
    }
    pthread_mutex_unlock(&g_rec_mu);
    if (!active) return;
    uint64_t masked = flags & (HEX_REC_FX_CLICKS | HEX_REC_FX_KEYS);
    if (!_effectsStarted && masked == 0u) return;
    hex_rec_effects_update_live(_captureRect, masked, originMs);
    if (masked != 0u) _effectsStarted = YES;
}
- (void)setStopHostSeconds:(double)sec {
    @synchronized(self) { if (_stopHostSec < 0.0 || sec < _stopHostSec) _stopHostSec = sec; }
}
- (void)requestStopOnCtrl {
    if (_finishInitiated) return;
    if (!_stream) { [self abortStartupWithFailed:NO]; return; }
    if (!_startCompleted) return;
    [self stopCaptureNowOnCtrl];
}
- (void)stopCaptureNowOnCtrl {
    atomic_store(&_accepting, false);
    if (atomic_load(&_stopInitiated) || _finishInitiated) return;
    atomic_store(&_stopInitiated, true);
    SCStream *stream = _stream;
    if (!stream) { [self abortStartupWithFailed:NO]; return; }
    HexScreenRecorder *keep = self;
    [stream stopCaptureWithCompletionHandler:^(NSError *stopError) {
        @autoreleasepool {
            if (stopError) {
                fprintf(stderr, "[blood-hex] screen_rec: stopCapture warning: %s (%s %ld)\n",
                        stopError.localizedDescription.UTF8String ?: "unknown",
                        stopError.domain.UTF8String ?: "err", (long)stopError.code);
            }
            dispatch_async(keep->_outputQueue, ^{ @autoreleasepool { [keep finishOnOutputQueue]; } });
        }
    }];
}
@end

#import "screen_rec_stream.h"

uint64_t hex_mac_screen_rec_start(uint64_t mode, uint64_t display_or_wid, double x, double y, double w, double h,
    uint64_t fps, uint64_t codec_hevc, uint64_t max_height, uint64_t scale_1x, uint64_t cap_system_audio, uint64_t cap_mic,
    const uint8_t *out_path, uint64_t out_len) {
    if (!NSApp) { hex_rec_set_error("AppKit is not initialized", YES); return 0; }
    if (!CGPreflightScreenCaptureAccess()) { hex_rec_set_error("Screen Recording permission is not granted", YES); return 0; }
    uint64_t curSt = (uint64_t)atomic_load(&g_state_atomic);
    if (curSt != HEX_REC_IDLE && curSt != HEX_REC_FAILED) {
        hex_rec_set_error("A recording is already in progress", NO);
        return 0;
    }
    if (mode > 2 || !out_path || out_len == 0 || out_len > 4096 || memchr(out_path, 0, (size_t)out_len) != NULL) {
        hex_rec_set_error("Invalid recording start parameters", YES);
        return 0;
    }
    @autoreleasepool {
        NSString *path = [[NSString alloc] initWithBytes:out_path length:(NSUInteger)out_len encoding:NSUTF8StringEncoding];
        if (!path || path.length == 0) {
            hex_rec_set_error("Recording output path is not valid UTF-8", YES);
            return 0;
        }
        const char *dstFs = path.fileSystemRepresentation;
        struct stat dstSt;
        if (!dstFs || dstFs[0] == '\0' || (lstat(dstFs, &dstSt) == 0 && (S_ISDIR(dstSt.st_mode) || S_ISLNK(dstSt.st_mode)))) {
            hex_rec_set_error("Recording output path is a directory or symlink", YES);
            return 0;
        }
        NSString *parent = [path stringByDeletingLastPathComponent];
        if (parent.length == 0) parent = @".";
        NSError *dirErr = nil;
        if (![[NSFileManager defaultManager] createDirectoryAtPath:parent withIntermediateDirectories:YES attributes:nil error:&dirErr]) {
            hex_rec_fmt_error("Failed to create output directory", dirErr, YES);
            return 0;
        }
        NSString *tmpl = [parent stringByAppendingPathComponent:@".hex-rec-XXXXXX"];
        char *tdirBuf = tmpl.fileSystemRepresentation ? strdup(tmpl.fileSystemRepresentation) : NULL;
        if (!tdirBuf || !mkdtemp(tdirBuf)) {
            int e = errno;
            free(tdirBuf);
            hex_rec_set_error_ns([NSString stringWithFormat:@"Failed to create temporary directory: %s", strerror(e)], YES);
            return 0;
        }
        NSString *tempDir = [[NSFileManager defaultManager] stringWithFileSystemRepresentation:tdirBuf length:strlen(tdirBuf)];
        free(tdirBuf);
        NSURL *finalURL = [NSURL fileURLWithPath:path];
        NSURL *tempURL = [NSURL fileURLWithPath:[tempDir stringByAppendingPathComponent:@"recording.mp4"]];
        HexScreenRecorder *rec = [[HexScreenRecorder alloc] initWithMode:mode wid:display_or_wid x:x y:y w:w h:h
            fps:fps hevc:codec_hevc maxHeight:max_height scale1x:scale_1x capSys:cap_system_audio capMic:cap_mic
            finalURL:finalURL tempURL:tempURL tempDir:tempDir];
        if (!rec) {
            [[NSFileManager defaultManager] removeItemAtPath:tempDir error:nil];
            hex_rec_set_error("Failed to allocate screen recorder", YES);
            return 0;
        }
        pthread_mutex_lock(&g_rec_mu);
        if (g_rec != nil || (g_state != HEX_REC_IDLE && g_state != HEX_REC_FAILED)) {
            pthread_mutex_unlock(&g_rec_mu);
            [[NSFileManager defaultManager] removeItemAtPath:tempDir error:nil];
            hex_rec_set_error("A recording is already in progress", NO);
            return 0;
        }
        hex_rec_clear_error_locked();
        rec->_startReqMs = hex_now_ms();
        g_rec = rec;
        g_cancel_latched = NO;
        g_committing = NO;
        atomic_store_explicit(&g_mic_muted, 0u, memory_order_release);
        atomic_store_explicit(&g_sys_muted, 0u, memory_order_release);
        atomic_store_explicit(&g_mic_level_bits, 0u, memory_order_relaxed);
        atomic_store_explicit(&g_sys_level_bits, 0u, memory_order_relaxed);
        atomic_store_explicit(&g_video_offset_ms, 0u, memory_order_release);
        g_elapsed_ms = 0;
        g_run_since_ms = 0;
        hex_state_set_locked(HEX_REC_STARTING);
        pthread_mutex_unlock(&g_rec_mu);
        dispatch_async(hex_ctrl_queue(), ^{ @autoreleasepool { [rec begin]; } });
        return 1;
    }
}
uint64_t hex_mac_screen_rec_pause(uint64_t paused) {
    pthread_mutex_lock(&g_rec_mu);
    HexScreenRecorder *rec = g_rec;
    pthread_mutex_unlock(&g_rec_mu);
    if (!rec) return 0;
    return [rec setUserPaused:(paused != 0)] ? 1u : 0u;
}
uint64_t hex_mac_screen_rec_set_audio_mute(uint64_t mic_muted, uint64_t sys_muted) {
    uint32_t mm = mic_muted != 0u ? 1u : 0u;
    uint32_t sm = sys_muted != 0u ? 1u : 0u;
    atomic_store_explicit(&g_mic_muted, mm, memory_order_release);
    atomic_store_explicit(&g_sys_muted, sm, memory_order_release);
    if (mm != 0u) atomic_store_explicit(&g_mic_level_bits, 0u, memory_order_relaxed);
    if (sm != 0u) atomic_store_explicit(&g_sys_level_bits, 0u, memory_order_relaxed);
    return 1u;
}
uint64_t hex_mac_screen_rec_set_effects_flags(uint64_t flags) {
    hex_rec_effects_set_flags(flags);
    pthread_mutex_lock(&g_rec_mu);
    HexScreenRecorder *rec = (g_state == HEX_REC_RECORDING || g_state == HEX_REC_PAUSED) ? g_rec : nil;
    pthread_mutex_unlock(&g_rec_mu);
    if (rec) {
        dispatch_async(hex_ctrl_queue(), ^{ @autoreleasepool { [rec updateEffectsLiveOnCtrl:flags]; } });
    }
    return 1u;
}
uint64_t hex_mac_screen_rec_stop(uint64_t mode) {
    BOOL cancel = (mode == 1);
    BOOL waitDrain = (mode == 2);
    HexScreenRecorder *rec = nil;
    BOOL needDispatch = NO;
    pthread_mutex_lock(&g_rec_mu);
    if (g_rec == nil || g_state == HEX_REC_IDLE || g_state == HEX_REC_FAILED) {
        pthread_mutex_unlock(&g_rec_mu);
        return 0;
    }
    if (cancel) {
        if (g_committing) {
            pthread_mutex_unlock(&g_rec_mu);
            return 0;
        }
        g_cancel_latched = YES;
    }
    rec = g_rec;
    atomic_store(&rec->_accepting, false);
    atomic_store_explicit(&g_mic_level_bits, 0u, memory_order_relaxed);
    atomic_store_explicit(&g_sys_level_bits, 0u, memory_order_relaxed);
    double stopSec = -1.0;
    if (g_state == HEX_REC_STARTING || g_state == HEX_REC_RECORDING || g_state == HEX_REC_PAUSED) {
        stopSec = hex_host_seconds();
        if (g_state == HEX_REC_RECORDING) {
            uint64_t now = hex_now_ms();
            if (now > g_run_since_ms) g_elapsed_ms += now - g_run_since_ms;
        }
        hex_state_set_locked(HEX_REC_STOPPING);
        needDispatch = YES;
    }
    pthread_mutex_unlock(&g_rec_mu);
    if (needDispatch) {
        if (stopSec >= 0.0) { [rec setStopHostSeconds:stopSec]; }
        dispatch_async(hex_ctrl_queue(), ^{ @autoreleasepool { [rec requestStopOnCtrl]; } });
    }
    if (waitDrain) {
        if ([NSThread isMainThread]) {
            uint64_t deadline = hex_now_ms() + 5000ULL;
            BOOL drained = NO;
            for (;;) {
                pthread_mutex_lock(&g_rec_mu);
                drained = (g_rec != rec);
                pthread_mutex_unlock(&g_rec_mu);
                if (drained || hex_now_ms() >= deadline) break;
                [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                         beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
            }
            return drained ? 1u : 0u;
        }
        uint64_t deadline = hex_now_ms() + 3000ULL;
        pthread_mutex_lock(&g_rec_mu);
        while (g_rec == rec) {
            uint64_t now = hex_now_ms();
            if (now >= deadline) break;
            uint64_t rem = deadline - now;
            struct timespec rel = { (time_t)(rem / 1000ULL), (long)((rem % 1000ULL) * 1000000ULL) };
            if (pthread_cond_timedwait_relative_np(&g_rec_cond, &g_rec_mu, &rel) == ETIMEDOUT) break;
        }
        BOOL drained = (g_rec != rec);
        pthread_mutex_unlock(&g_rec_mu);
        return drained ? 1u : 0u;
    }
    return 1;
}
uint64_t hex_mac_screen_rec_status(void) { return (uint64_t)atomic_load(&g_state_atomic); }
uint64_t hex_mac_screen_rec_elapsed_ms(void) {
    pthread_mutex_lock(&g_rec_mu);
    if (g_state == HEX_REC_IDLE || g_state == HEX_REC_FAILED) {
        pthread_mutex_unlock(&g_rec_mu);
        return 0;
    }
    uint64_t elapsed = g_elapsed_ms;
    if (g_state == HEX_REC_RECORDING) {
        uint64_t now = hex_now_ms();
        if (now > g_run_since_ms) elapsed += now - g_run_since_ms;
    }
    pthread_mutex_unlock(&g_rec_mu);
    return elapsed;
}
uint64_t hex_mac_screen_rec_last_error(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0u) return 0u;
    pthread_mutex_lock(&g_rec_mu);
    uint64_t len = (uint64_t)strlen(g_last_error);
    uint64_t n = hex_utf8_safe_prefix(g_last_error, len, cap);
    if (n > 0u) memcpy(out, g_last_error, (size_t)n);
    pthread_mutex_unlock(&g_rec_mu);
    return n;
}
uint64_t hex_mac_screen_rec_levels(float *out, uint64_t cap) {
    if (!out || cap < 2u) return 0u;
    uint32_t mb = atomic_load_explicit(&g_mic_level_bits, memory_order_relaxed);
    uint32_t sb = atomic_load_explicit(&g_sys_level_bits, memory_order_relaxed);
    float mv = 0.0f, sv = 0.0f;
    memcpy(&mv, &mb, sizeof(mv));
    memcpy(&sv, &sb, sizeof(sv));
    out[0] = mv;
    out[1] = sv;
    return 2u;
}
uint64_t hex_mac_screen_rec_set_mic_uid(const uint8_t *uid, uint64_t len) {
    pthread_mutex_lock(&g_rec_mu);
    if (!uid || len == 0u) {
        g_mic_uid[0] = '\0';
    } else {
        if (memchr(uid, 0, (size_t)len) != NULL) {
            pthread_mutex_unlock(&g_rec_mu);
            return 0u;
        }
        uint64_t n = hex_utf8_safe_prefix((const char *)uid, len, sizeof(g_mic_uid) - 1u);
        if (n > 0u) memcpy(g_mic_uid, uid, (size_t)n);
        g_mic_uid[n] = '\0';
    }
    pthread_mutex_unlock(&g_rec_mu);
    return 1u;
}
uint64_t hex_mac_screen_rec_set_quality(uint64_t quality) {
    atomic_store_explicit(&g_rec_quality, (uint32_t)(quality <= 2u ? quality : 1u), memory_order_release);
    return 1u;
}
uint64_t hex_mac_screen_rec_video_offset_ms(void) {
    return atomic_load_explicit(&g_video_offset_ms, memory_order_acquire);
}
uint64_t hex_mac_cursor_display_rect(uint64_t *out_did, uint64_t did_cap, double *out_xywh, uint64_t rect_cap) {
    if (!out_did || did_cap < 1u || !out_xywh || rect_cap < 4u) return 0u;
    __block CGDirectDisplayID did = kCGNullDirectDisplay;
    void (^lookup)(void) = ^{
        @autoreleasepool {
            NSPoint loc = [NSEvent mouseLocation];
            NSScreen *scr = nil;
            for (NSScreen *s in NSScreen.screens) {
                if (NSMouseInRect(loc, s.frame, NO)) { scr = s; break; }
            }
            if (!scr) scr = NSScreen.mainScreen;
            NSNumber *num = scr.deviceDescription[@"NSScreenNumber"];
            if (num) did = (CGDirectDisplayID)num.unsignedIntValue;
        }
    };
    if ([NSThread isMainThread]) lookup();
    else if (NSApp) dispatch_sync(dispatch_get_main_queue(), lookup);
    if (did == kCGNullDirectDisplay) did = CGMainDisplayID();
    if (did == kCGNullDirectDisplay) return 0u;
    CGRect b = CGDisplayBounds(did);
    if (CGRectIsEmpty(b) || !isfinite(b.origin.x) || !isfinite(b.origin.y) || !isfinite(b.size.width) || !isfinite(b.size.height)) {
        return 0u;
    }
    out_did[0] = (uint64_t)did;
    out_xywh[0] = (double)b.origin.x;
    out_xywh[1] = (double)b.origin.y;
    out_xywh[2] = (double)b.size.width;
    out_xywh[3] = (double)b.size.height;
    return 1u;
}
uint64_t hex_mac_display_rect(uint64_t did, double *out_xywh, uint64_t rect_cap) {
    if (did == 0u || did > (uint64_t)UINT32_MAX || !out_xywh || rect_cap < 4u) return 0u;
    CGRect b = CGDisplayBounds((CGDirectDisplayID)did);
    if (CGRectIsEmpty(b) || !isfinite(b.origin.x) || !isfinite(b.origin.y) || !isfinite(b.size.width) || !isfinite(b.size.height)) {
        return 0u;
    }
    out_xywh[0] = (double)b.origin.x;
    out_xywh[1] = (double)b.origin.y;
    out_xywh[2] = (double)b.size.width;
    out_xywh[3] = (double)b.size.height;
    return 1u;
}
#endif // HEX_TEST_SCREEN_REC_FIT_ONLY
