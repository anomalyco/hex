// Separate, non-destructive camera-track writer sharing cam_pip_mac.m's single
// AVCaptureSession (#4260). Lazily opens a hidden sibling `.partial.mp4` (0600) on
// the first accepted frame and atomically publishes `<video>.hex-camera.mp4` on clean
// stop only when >= 1 frame was written. Always fails open so primary screen recording
// never fails. Imported only by cam_pip_mac.m (exports non-`hex_mac_` `ctw_*` hooks).
#ifndef HEX_CAM_TRACK_WRITER_H
#define HEX_CAM_TRACK_WRITER_H

#import "rec_layer_types.h"
#import "rec_partial_path.h"
#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>

static const uint64_t kCtwFrameGapMs = 33u;
static const int64_t kCtwFinishTimeoutNs = 3LL * (int64_t)NSEC_PER_SEC;

static atomic_bool g_ctw_recording = false;

// Layout snapshot updated from main thread / cam_pip_mac.m, read on ctw_queue().
static pthread_mutex_t g_ctw_layout_mu = PTHREAD_MUTEX_INITIALIZER;
static bool g_ctw_pip_visible = false;
static uint8_t g_ctw_pip_shape = 0;
static CGRect g_ctw_pip_cocoa = { { 0.0, 0.0 }, { 0.0, 0.0 } };
static CGFloat g_ctw_main_h = 0.0;

// Writer state owned strictly by ctw_queue().
static bool g_ctw_active = false;
static bool g_ctw_failed = false;
static NSString *g_ctw_video_path = nil;
static NSURL *g_ctw_temp_url = nil;
static CGRect g_ctw_cap_rect = { { 0.0, 0.0 }, { 0.0, 0.0 } };
static HexFxTimeline g_ctw_tl = { 0.0, 0.0, -1.0, false, false };
static AVAssetWriter *g_ctw_writer = nil;
static AVAssetWriterInput *g_ctw_input = nil;
static AVAssetWriterInputPixelBufferAdaptor *g_ctw_adaptor = nil;
static uint64_t g_ctw_frames = 0;
static bool g_ctw_has_last_cam = false;
static uint64_t g_ctw_last_cam_ms = 0;
static uint64_t g_ctw_last_movie_ms = 0;
static bool g_ctw_in_seg = false;
static uint64_t g_ctw_seg_movie_start_ms = 0;
static uint64_t g_ctw_seg_cam_start_ms = 0;
static bool g_ctw_has_open_span = false;
static HexCamSpan g_ctw_open_span;
static uint32_t g_ctw_span_count = 0;
static HexCamSpan g_ctw_spans[HEX_REC_MAX_CAM_SPANS];

static dispatch_queue_t ctw_queue(void) {
    static dispatch_queue_t q;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_autorelease_frequency(
            DISPATCH_QUEUE_SERIAL, DISPATCH_AUTORELEASE_FREQUENCY_WORK_ITEM);
        q = dispatch_queue_create("com.bloodhex.cam_pip.writer", attr);
    });
    return q;
}

static inline void ctw_close_open_span_q(uint64_t end_ms) {
    if (!g_ctw_has_open_span) return;
    HexCamSpan sp = g_ctw_open_span;
    g_ctw_has_open_span = false;
    uint64_t clamped = end_ms;
    if (clamped <= sp.start_ms) clamped = sp.start_ms + 1u;
    sp.end_ms = clamped;
    hex_cam_span_list_push(g_ctw_spans, &g_ctw_span_count, HEX_REC_MAX_CAM_SPANS, sp);
}

static inline void ctw_end_segment_q(uint64_t end_ms) {
    if (g_ctw_has_open_span) ctw_close_open_span_q(end_ms);
    g_ctw_in_seg = false;
}

static inline void ctw_reset_writer_q(bool remove_temp) {
    if (g_ctw_writer && g_ctw_writer.status == AVAssetWriterStatusWriting) {
        [g_ctw_writer cancelWriting];
    }
    g_ctw_adaptor = nil;
    g_ctw_input = nil;
    g_ctw_writer = nil;
    if (remove_temp && g_ctw_temp_url) {
        (void)hex_rec_remove_partial_url(g_ctw_temp_url);
    }
    g_ctw_temp_url = nil;
}

static inline void ctw_reset_state_q(bool remove_temp) {
    atomic_store_explicit(&g_ctw_recording, false, memory_order_release);
    ctw_reset_writer_q(remove_temp);
    g_ctw_active = false;
    g_ctw_failed = false;
    g_ctw_video_path = nil;
    g_ctw_cap_rect = CGRectZero;
    hex_fx_tl_clear(&g_ctw_tl);
    g_ctw_frames = 0;
    g_ctw_has_last_cam = false;
    g_ctw_last_cam_ms = 0;
    g_ctw_last_movie_ms = 0;
    g_ctw_in_seg = false;
    g_ctw_seg_movie_start_ms = 0;
    g_ctw_seg_cam_start_ms = 0;
    g_ctw_has_open_span = false;
    memset(&g_ctw_open_span, 0, sizeof(g_ctw_open_span));
    g_ctw_span_count = 0;
}

static inline void ctw_note_layout(bool visible, uint8_t shape, CGRect cocoaFrame, CGFloat mainH) {
    pthread_mutex_lock(&g_ctw_layout_mu);
    g_ctw_pip_visible = visible;
    g_ctw_pip_shape = (uint8_t)(shape % 3u);
    g_ctw_pip_cocoa = visible ? cocoaFrame : CGRectZero;
    g_ctw_main_h = visible ? mainH : 0.0;
    pthread_mutex_unlock(&g_ctw_layout_mu);

    if (!visible && atomic_load_explicit(&g_ctw_recording, memory_order_acquire)) {
        double nowSec = hex_fx_tl_host_sec();
        dispatch_async(ctw_queue(), ^{
            if (!g_ctw_active) return;
            uint64_t endMs = hex_fx_tl_current_ms(&g_ctw_tl, nowSec);
            if (g_ctw_has_last_cam && endMs > g_ctw_last_movie_ms + kCtwFrameGapMs) {
                endMs = g_ctw_last_movie_ms + kCtwFrameGapMs;
            }
            ctw_end_segment_q(endMs);
        });
    }
}

static inline bool ctw_open_writer_q(size_t srcW, size_t srcH) {
    if (!g_ctw_video_path.length || srcW < 16u || srcH < 16u) return false;
    double w = (double)srcW, h = (double)srcH;
    if (w > 1280.0 || h > 720.0) {
        double s = fmin(1280.0 / w, 720.0 / h);
        w *= s;
        h *= s;
    }
    uint32_t outW = (uint32_t)fmax(16.0, floor(w / 2.0) * 2.0);
    uint32_t outH = (uint32_t)fmax(16.0, floor(h / 2.0) * 2.0);
    NSString *camFinal = [g_ctw_video_path stringByAppendingString:@".hex-camera.mp4"];
    NSURL *tmpURL = hex_rec_partial_url([NSURL fileURLWithPath:camFinal isDirectory:NO], @"hex-cam");
    if (!tmpURL) return false;

    NSError *err = nil;
    AVAssetWriter *wr = [[AVAssetWriter alloc] initWithURL:tmpURL fileType:AVFileTypeMPEG4 error:&err];
    if (!wr) {
        fprintf(stderr, "[blood-hex] cam_track: writer init failed: %s\n",
                (err.localizedDescription ?: @"unknown").UTF8String ?: "unknown");
        return false;
    }
    wr.shouldOptimizeForNetworkUse = NO;
    wr.movieFragmentInterval = CMTimeMakeWithSeconds(10, 1);

    int64_t bitrate = (int64_t)llround((double)outW * (double)outH * 30.0 * 0.16);
    if (bitrate < 800000) bitrate = 800000;
    if (bitrate > 4000000) bitrate = 4000000;
    NSDictionary *vset = @{
        AVVideoCodecKey: AVVideoCodecTypeH264,
        AVVideoWidthKey: @(outW),
        AVVideoHeightKey: @(outH),
        AVVideoCompressionPropertiesKey: @{
            AVVideoAverageBitRateKey: @(bitrate),
            AVVideoExpectedSourceFrameRateKey: @30,
            AVVideoMaxKeyFrameIntervalKey: @60,
            AVVideoAllowFrameReorderingKey: @NO,
            AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
        },
    };
    if (![wr canApplyOutputSettings:vset forMediaType:AVMediaTypeVideo]) return false;
    AVAssetWriterInput *vin = nil;
    @try {
        vin = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:vset];
    } @catch (NSException *ex) {
        (void)ex;
        return false;
    }
    if (!vin || ![wr canAddInput:vin]) return false;
    vin.expectsMediaDataInRealTime = YES;
    NSDictionary *pbAttrs = @{
        (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
        (NSString *)kCVPixelBufferWidthKey: @(outW),
        (NSString *)kCVPixelBufferHeightKey: @(outH),
    };
    AVAssetWriterInputPixelBufferAdaptor *ad =
        [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:vin
                                                                         sourcePixelBufferAttributes:pbAttrs];
    [wr addInput:vin];
    if (![wr startWriting]) {
        fprintf(stderr, "[blood-hex] cam_track: startWriting failed: %s\n",
                (wr.error.localizedDescription ?: @"unknown").UTF8String ?: "unknown");
        (void)hex_rec_remove_partial_url(tmpURL);
        return false;
    }
    const char *tmpFs = tmpURL.path.fileSystemRepresentation;
    if (tmpFs && tmpFs[0] != '\0') (void)chmod(tmpFs, S_IRUSR | S_IWUSR);
    [wr startSessionAtSourceTime:kCMTimeZero];
    g_ctw_temp_url = tmpURL;
    g_ctw_writer = wr;
    g_ctw_input = vin;
    g_ctw_adaptor = ad;
    return true;
}

static inline void ctw_handle_pixel_buffer_q(CVPixelBufferRef pb, double hostSec) {
    if (!g_ctw_active || g_ctw_failed || !pb) return;
    if (!g_ctw_tl.anchored_to_frame) return;

    uint64_t movieMs = 0u;
    if (!hex_fx_tl_map_ms(&g_ctw_tl, hostSec, &movieMs)) return;

    bool vis = false;
    uint8_t shape = 0;
    CGRect pipCocoa = CGRectZero;
    CGFloat mainH = 0.0;
    pthread_mutex_lock(&g_ctw_layout_mu);
    vis = g_ctw_pip_visible;
    shape = g_ctw_pip_shape;
    pipCocoa = g_ctw_pip_cocoa;
    mainH = g_ctw_main_h;
    pthread_mutex_unlock(&g_ctw_layout_mu);

    CGRect norm = CGRectZero;
    if (!vis || !hex_cam_norm_rect(pipCocoa, mainH, g_ctw_cap_rect, &norm)) {
        if (g_ctw_in_seg) {
            uint64_t endMs = g_ctw_has_last_cam ? (g_ctw_last_movie_ms + kCtwFrameGapMs) : movieMs;
            if (endMs > movieMs) endMs = movieMs;
            ctw_end_segment_q(endMs);
        }
        return;
    }

    if (!g_ctw_writer) {
        if (!ctw_open_writer_q(CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb))) {
            g_ctw_failed = true;
            ctw_reset_writer_q(true);
            return;
        }
    }
    if (g_ctw_writer.status != AVAssetWriterStatusWriting) {
        g_ctw_failed = true;
        ctw_reset_writer_q(true);
        return;
    }
    if (!g_ctw_input.isReadyForMoreMediaData) return;

    bool startingSeg = !g_ctw_in_seg || (movieMs < g_ctw_seg_movie_start_ms);
    uint64_t camMs = 0u;
    if (startingSeg) {
        camMs = g_ctw_has_last_cam ? (g_ctw_last_cam_ms + kCtwFrameGapMs) : 0u;
    } else {
        camMs = g_ctw_seg_cam_start_ms + (movieMs - g_ctw_seg_movie_start_ms);
        if (g_ctw_has_last_cam && camMs <= g_ctw_last_cam_ms) return;
    }

    CMTime pts = CMTimeMake((int64_t)camMs, 1000);
    if (![g_ctw_adaptor appendPixelBuffer:pb withPresentationTime:pts]) {
        fprintf(stderr, "[blood-hex] cam_track: appendPixelBuffer failed; disabling camera track\n");
        g_ctw_failed = true;
        ctw_reset_writer_q(true);
        return;
    }

    if (startingSeg) {
        if (g_ctw_has_open_span) ctw_close_open_span_q(g_ctw_last_movie_ms + kCtwFrameGapMs);
        g_ctw_in_seg = true;
        g_ctw_seg_movie_start_ms = movieMs;
        g_ctw_seg_cam_start_ms = camMs;
        g_ctw_open_span = (HexCamSpan){
            .start_ms = movieMs, .end_ms = movieMs, .cam_start_ms = camMs, .shape = shape,
            .x = (double)norm.origin.x, .y = (double)norm.origin.y,
            .w = (double)norm.size.width, .h = (double)norm.size.height,
        };
        g_ctw_has_open_span = true;
    } else if (!g_ctw_has_open_span) {
        g_ctw_open_span = (HexCamSpan){
            .start_ms = movieMs, .end_ms = movieMs, .cam_start_ms = camMs, .shape = shape,
            .x = (double)norm.origin.x, .y = (double)norm.origin.y,
            .w = (double)norm.size.width, .h = (double)norm.size.height,
        };
        g_ctw_has_open_span = true;
    } else if (hex_cam_span_should_split(&g_ctw_open_span, movieMs, shape, norm, HEX_REC_CAM_SPAN_THROTTLE_MS)) {
        ctw_close_open_span_q(movieMs);
        g_ctw_open_span = (HexCamSpan){
            .start_ms = movieMs, .end_ms = movieMs, .cam_start_ms = camMs, .shape = shape,
            .x = (double)norm.origin.x, .y = (double)norm.origin.y,
            .w = (double)norm.size.width, .h = (double)norm.size.height,
        };
        g_ctw_has_open_span = true;
    }

    g_ctw_frames++;
    g_ctw_has_last_cam = true;
    g_ctw_last_cam_ms = camMs;
    g_ctw_last_movie_ms = movieMs;
}

@interface HexCamTrackOutputDelegate : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate>
@end
@implementation HexCamTrackOutputDelegate
- (void)captureOutput:(AVCaptureOutput *)output
didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
       fromConnection:(AVCaptureConnection *)connection {
    (void)output;
    (void)connection;
    if (!atomic_load_explicit(&g_ctw_recording, memory_order_acquire)) return;
    if (!sampleBuffer || !CMSampleBufferDataIsReady(sampleBuffer)) return;
    CVPixelBufferRef pb = CMSampleBufferGetImageBuffer(sampleBuffer);
    if (!pb) return;
    double nowSec = hex_fx_tl_host_sec();
    CMTime rawPts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer);
    double ptsSec = CMTIME_IS_NUMERIC(rawPts) ? CMTimeGetSeconds(rawPts) : nowSec;
    if (!isfinite(ptsSec) || fabs(ptsSec - nowSec) > 0.5) ptsSec = nowSec;
    ctw_handle_pixel_buffer_q(pb, ptsSec);
}
@end

static HexCamTrackOutputDelegate *ctw_delegate(void) {
    static HexCamTrackOutputDelegate *d;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ d = [[HexCamTrackOutputDelegate alloc] init]; });
    return d;
}

// Attaches a single BGRA AVCaptureVideoDataOutput to cam_pip_mac.m's AVCaptureSession.
// Keeps the output unmirrored; `.hex-layers.json` records `camera_mirrored: true` so
// preview and export mirror once to match AVCaptureVideoPreviewLayer.
static inline void ctw_attach_output(AVCaptureSession *sess) {
    if (!sess) return;
    AVCaptureVideoDataOutput *out = [[AVCaptureVideoDataOutput alloc] init];
    out.videoSettings = @{ (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA) };
    out.alwaysDiscardsLateVideoFrames = YES;
    [out setSampleBufferDelegate:ctw_delegate() queue:ctw_queue()];
    if ([sess canAddOutput:out]) {
        [sess addOutput:out];
        AVCaptureConnection *conn = [out connectionWithMediaType:AVMediaTypeVideo];
        if (conn && conn.isVideoMirroringSupported) {
            conn.automaticallyAdjustsVideoMirroring = NO;
            conn.videoMirrored = NO;
        }
    }
}

// ---- Process-local hooks called from screen_rec_mac.m via dlsym(RTLD_DEFAULT, ...) ----
__attribute__((visibility("default"), used))
void ctw_rec_begin(const char *video_path, CGRect capture_rect, double start_host_sec);
__attribute__((visibility("default"), used))
void ctw_rec_begin(const char *video_path, CGRect capture_rect, double start_host_sec) {
    if (!video_path || video_path[0] == '\0' || !hex_cam_rect_finite_pos(capture_rect)) return;
    NSString *vp = [NSString stringWithUTF8String:video_path];
    if (!vp.length) return;
    dispatch_sync(ctw_queue(), ^{
        ctw_reset_state_q(true);
        g_ctw_video_path = [vp copy];
        g_ctw_cap_rect = capture_rect;
        hex_fx_tl_reset(&g_ctw_tl, start_host_sec);
        g_ctw_active = true;
        atomic_store_explicit(&g_ctw_recording, true, memory_order_release);
    });
}

__attribute__((visibility("default"), used))
void ctw_rec_anchor_frame(double frame_retimed_sec);
__attribute__((visibility("default"), used))
void ctw_rec_anchor_frame(double frame_retimed_sec) {
    if (!atomic_load_explicit(&g_ctw_recording, memory_order_acquire)) return;
    dispatch_async(ctw_queue(), ^{
        if (g_ctw_active) hex_fx_tl_anchor_frame(&g_ctw_tl, frame_retimed_sec);
    });
}

__attribute__((visibility("default"), used))
void ctw_rec_set_paused(int paused, double host_sec);
__attribute__((visibility("default"), used))
void ctw_rec_set_paused(int paused, double host_sec) {
    if (!atomic_load_explicit(&g_ctw_recording, memory_order_acquire)) return;
    bool want = (paused != 0);
    dispatch_async(ctw_queue(), ^{
        if (!g_ctw_active) return;
        if (want) {
            uint64_t endMs = hex_fx_tl_current_ms(&g_ctw_tl, host_sec);
            if (g_ctw_has_last_cam && endMs > g_ctw_last_movie_ms + kCtwFrameGapMs) {
                endMs = g_ctw_last_movie_ms + kCtwFrameGapMs;
            }
            ctw_end_segment_q(endMs);
        }
        hex_fx_tl_set_paused(&g_ctw_tl, want, host_sec);
    });
}

__attribute__((visibility("default"), used))
int ctw_rec_finish(const char *final_video_path, int save, double stop_host_sec,
                   HexCamSpan *out_spans, uint32_t max_spans, uint32_t *out_count,
                   int *out_mirrored);
__attribute__((visibility("default"), used))
int ctw_rec_finish(const char *final_video_path, int save, double stop_host_sec,
                   HexCamSpan *out_spans, uint32_t max_spans, uint32_t *out_count,
                   int *out_mirrored) {
    if (out_count) *out_count = 0u;
    if (out_mirrored) *out_mirrored = 0;
    atomic_store_explicit(&g_ctw_recording, false, memory_order_release);

    __block AVAssetWriter *wr = nil;
    __block NSURL *tmpURL = nil;
    __block uint32_t nSpans = 0u;
    __block bool canPublish = false;
    __block HexCamSpan *localSpans = NULL;
    NSString *dstVideo = (save != 0 && final_video_path && final_video_path[0] != '\0')
        ? [NSString stringWithUTF8String:final_video_path] : nil;

    dispatch_sync(ctw_queue(), ^{
        if (!g_ctw_active) {
            ctw_reset_state_q(true);
            return;
        }
        double endSec = (isfinite(stop_host_sec) && stop_host_sec >= 0.0) ? stop_host_sec : hex_fx_tl_host_sec();
        uint64_t stopMs = hex_fx_tl_current_ms(&g_ctw_tl, endSec);
        if (g_ctw_has_last_cam) {
            uint64_t tailMs = g_ctw_last_movie_ms + kCtwFrameGapMs;
            if (stopMs == 0u || stopMs > tailMs) stopMs = tailMs;
        }
        ctw_end_segment_q(stopMs);

        if (dstVideo.length > 0 && !g_ctw_failed && g_ctw_frames > 0u && g_ctw_span_count > 0u &&
            g_ctw_writer && g_ctw_writer.status == AVAssetWriterStatusWriting && g_ctw_temp_url) {
            HexCamSpan *buf = (HexCamSpan *)malloc((size_t)g_ctw_span_count * sizeof(HexCamSpan));
            if (buf) {
                memcpy(buf, g_ctw_spans, (size_t)g_ctw_span_count * sizeof(HexCamSpan));
                localSpans = buf;
                [g_ctw_input markAsFinished];
                CMTime endPts = CMTimeMake((int64_t)(g_ctw_last_cam_ms + kCtwFrameGapMs), 1000);
                [g_ctw_writer endSessionAtSourceTime:endPts];
                wr = g_ctw_writer;
                tmpURL = g_ctw_temp_url;
                nSpans = g_ctw_span_count;
                g_ctw_writer = nil;
                g_ctw_input = nil;
                g_ctw_adaptor = nil;
                g_ctw_temp_url = nil;
                canPublish = true;
            }
        }
        ctw_reset_state_q(true);
    });

    if (!canPublish || !wr || !tmpURL) { free(localSpans); return 0; }

    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [wr finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(sem); }];
    long waited = dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, kCtwFinishTimeoutNs));
    bool ok = (waited == 0 && wr.status == AVAssetWriterStatusCompleted && wr.error == nil);
    if (!ok) {
        if (wr.status == AVAssetWriterStatusWriting) [wr cancelWriting];
        fprintf(stderr, "[blood-hex] cam_track: finishWriting failed or timed out; discarding camera sidecar\n");
        wr = nil;
        (void)hex_rec_remove_partial_url(tmpURL);
        free(localSpans);
        return 0;
    }
    wr = nil;

    NSString *dstCam = [dstVideo stringByAppendingString:@".hex-camera.mp4"];
    const char *tmpFs = tmpURL.path.fileSystemRepresentation;
    const char *dstFs = dstCam.fileSystemRepresentation;
    int pubErr = 0;
    if (!tmpFs || !dstFs || !hex_rec_publish_partial_excl(tmpFs, dstFs, &pubErr)) {
        fprintf(stderr, "[blood-hex] cam_track: publish failed (errno=%d); discarding camera sidecar\n", pubErr);
        (void)hex_rec_remove_partial_url(tmpURL);
        free(localSpans);
        return 0;
    }
    if (out_spans && max_spans > 0u && localSpans) {
        uint32_t copyN = (nSpans < max_spans) ? nSpans : max_spans;
        memcpy(out_spans, localSpans, (size_t)copyN * sizeof(HexCamSpan));
        if (out_count) *out_count = copyN;
    } else if (out_count) {
        *out_count = 0u;
    }
    free(localSpans);
    if (out_mirrored) *out_mirrored = 1;
    return 1;
}

#endif // HEX_CAM_TRACK_WRITER_H
