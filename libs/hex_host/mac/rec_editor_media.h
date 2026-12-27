// Async AVFoundation media helpers for the native Recording Editor (#4177, #4241, #4247).
#ifndef HEX_REC_EDITOR_MEDIA_H
#define HEX_REC_EDITOR_MEDIA_H

#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreMedia/CoreMedia.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#include <fcntl.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define RE_PATH_MAX 4096u
#define RE_MAX_VIDEO_BYTES (4ULL * 1024ULL * 1024ULL * 1024ULL)
#define RE_MAX_SIDECAR_BYTES (1024ULL * 1024ULL)
#define RE_PEAK_BUCKETS 300

typedef struct {
    BOOL hasSidecar;
    BOOL capCam, capDraw, capClicks, capKeys;
    BOOL visCam, visDraw, visClicks, visKeys;
} ReLayerMask;

typedef struct {
    int width, height;
    double durationSec, fps;
    uint64_t fileBytes;
    BOOL hasMic, hasSys;
    NSInteger micTrackIdx, sysTrackIdx;
} ReMediaMeta;

@interface HexReFilmFrame : NSObject
@property (nonatomic, assign) double timeSec;
@property (nonatomic, assign) CGImageRef image;
- (instancetype)initWithTime:(double)t image:(CGImageRef)img;
@end

@implementation HexReFilmFrame
- (instancetype)initWithTime:(double)t image:(CGImageRef)img {
    if ((self = [super init])) { _timeSec = t; _image = img ? CGImageRetain(img) : NULL; }
    return self;
}
- (void)dealloc { if (_image) { CGImageRelease(_image); _image = NULL; } }
@end

static inline int re_open_regular_fd(const char *path, uint64_t maxBytes, uint64_t *outBytes) {
    if (!path || !path[0]) return -1;
    size_t len = strlen(path);
    if (len == 0 || len >= RE_PATH_MAX || path[len - 1] == '/') return -1;
    const char *sl = strrchr(path, '/');
    const char *base = sl ? sl + 1 : path;
    if (!base[0] || strcmp(base, ".") == 0 || strcmp(base, "..") == 0) return -1;
    int fd = open(path, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return -1;
    struct stat st;
    if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_size <= 0 || (uint64_t)st.st_size > maxBytes) {
        close(fd); return -1;
    }
    if (outBytes) *outBytes = (uint64_t)st.st_size;
    return fd;
}

static inline BOOL re_validate_video_path_bytes(const uint8_t *path, uint64_t len,
                                                char out[RE_PATH_MAX], uint64_t *outBytes) {
    if (!path || len == 0 || len >= RE_PATH_MAX || memchr(path, '\0', (size_t)len) != NULL) return NO;
    memcpy(out, path, (size_t)len); out[len] = '\0';
    int fd = re_open_regular_fd(out, RE_MAX_VIDEO_BYTES, outBytes);
    if (fd < 0) return NO;
    close(fd);
    return YES;
}

static inline BOOL re_json_bool(NSDictionary *d, NSString *k) {
    id v = d[k]; return [v isKindOfClass:[NSNumber class]] && [(NSNumber *)v boolValue];
}

enum { RE_FX_CLICK = 0, RE_FX_KEY = 1 };

@interface HexReLayerEvent : NSObject
@property (nonatomic, assign) int kind;
@property (nonatomic, assign) BOOL rightBtn;
@property (nonatomic, assign) double timeSec, x, y;
@property (nonatomic, copy) NSString *label;
@end
@implementation HexReLayerEvent @end

static inline ReLayerMask re_load_layers_sidecar_events(NSString *videoPath,
                                                        NSArray<HexReLayerEvent *> * __autoreleasing *outEvents,
                                                        CGSize *outRefSize) {
    ReLayerMask m; memset(&m, 0, sizeof(m));
    if (outEvents) *outEvents = @[];
    if (outRefSize) *outRefSize = CGSizeZero;
    if (!videoPath.length) return m;
    NSString *side = [videoPath stringByAppendingString:@".hex-layers.json"];
    uint64_t sz = 0;
    int fd = re_open_regular_fd(side.fileSystemRepresentation, RE_MAX_SIDECAR_BYTES, &sz);
    if (fd < 0) return m;
    NSMutableData *buf = [NSMutableData dataWithLength:(NSUInteger)sz];
    ssize_t n = read(fd, buf.mutableBytes, (size_t)sz);
    close(fd);
    if (n <= 0) return m;
    id obj = [NSJSONSerialization JSONObjectWithData:[buf subdataWithRange:NSMakeRange(0, (NSUInteger)n)] options:0 error:nil];
    if (![obj isKindOfClass:[NSDictionary class]]) return m;
    NSDictionary *d = (NSDictionary *)obj;
    NSDictionary *cap = [d[@"captured"] isKindOfClass:[NSDictionary class]] ? d[@"captured"] : d;
    m.hasSidecar = YES;
    m.visCam = m.capCam = re_json_bool(cap, @"camera");
    m.visDraw = m.capDraw = re_json_bool(cap, @"drawing");
    m.visClicks = m.capClicks = re_json_bool(cap, @"clicks");
    m.visKeys = m.capKeys = re_json_bool(cap, @"shortcuts");
    if (outRefSize) {
        id rw = d[@"width"], rh = d[@"height"];
        if ([rw isKindOfClass:[NSNumber class]] && [rh isKindOfClass:[NSNumber class]]) {
            double w = [(NSNumber *)rw doubleValue], h = [(NSNumber *)rh doubleValue];
            if (isfinite(w) && isfinite(h) && w > 0.0 && h > 0.0) *outRefSize = CGSizeMake((CGFloat)w, (CGFloat)h);
        }
    }
    id evArr = d[@"events"];
    if (outEvents && [evArr isKindOfClass:[NSArray class]]) {
        NSArray *arr = (NSArray *)evArr;
        NSUInteger lim = arr.count > 4096u ? 4096u : arr.count;
        NSMutableArray<HexReLayerEvent *> *parsed = [NSMutableArray arrayWithCapacity:lim];
        for (NSUInteger i = 0; i < lim; i++) {
            id item = arr[i];
            if (![item isKindOfClass:[NSDictionary class]]) continue;
            NSDictionary *ed = (NSDictionary *)item;
            id tms = ed[@"t_ms"], ts = ed[@"t"];
            double tSec = -1.0;
            if ([tms isKindOfClass:[NSNumber class]]) tSec = [(NSNumber *)tms doubleValue] / 1000.0;
            else if ([ts isKindOfClass:[NSNumber class]]) tSec = [(NSNumber *)ts doubleValue];
            if (!isfinite(tSec) || tSec < 0.0) continue;
            id kindObj = ed[@"kind"];
            if (![kindObj isKindOfClass:[NSString class]]) continue;
            NSString *kind = (NSString *)kindObj;
            if ([kind isEqualToString:@"click"]) {
                id xv = ed[@"x"], yv = ed[@"y"];
                if (![xv isKindOfClass:[NSNumber class]] || ![yv isKindOfClass:[NSNumber class]]) continue;
                double x = [(NSNumber *)xv doubleValue], y = [(NSNumber *)yv doubleValue];
                if (!isfinite(x) || !isfinite(y)) continue;
                HexReLayerEvent *ev = [HexReLayerEvent new];
                ev.kind = RE_FX_CLICK; ev.timeSec = tSec; ev.x = x; ev.y = y;
                ev.rightBtn = [ed[@"button"] isKindOfClass:[NSString class]] && [(NSString *)ed[@"button"] isEqualToString:@"right"];
                [parsed addObject:ev];
            } else if ([kind isEqualToString:@"key"]) {
                id lv = ed[@"label"];
                if (![lv isKindOfClass:[NSString class]]) continue;
                NSString *lbl = (NSString *)lv;
                if (lbl.length == 0 || lbl.length > 64) continue;
                HexReLayerEvent *ev = [HexReLayerEvent new];
                ev.kind = RE_FX_KEY; ev.timeSec = tSec; ev.label = lbl;
                [parsed addObject:ev];
            }
        }
        *outEvents = parsed;
    }
    return m;
}

static inline ReLayerMask re_load_layers_sidecar(NSString *videoPath) {
    return re_load_layers_sidecar_events(videoPath, NULL, NULL);
}

static inline void re_draw_layer_events(CGContextRef ctx, CGRect previewRect, int videoW, int videoH,
                                        CGSize refSize, CGFloat backingScale, double curSec,
                                        ReLayerMask layers, NSArray<HexReLayerEvent *> *events) {
    if (!ctx || !events.count || !layers.hasSidecar || (!layers.visClicks && !layers.visKeys)) return;
    if (previewRect.size.width <= 2.0 || previewRect.size.height <= 2.0) return;
    CGFloat vw = fmax(1.0, (CGFloat)(videoW > 0 ? videoW : 1));
    CGFloat vh = fmax(1.0, (CGFloat)(videoH > 0 ? videoH : 1));
    CGFloat fit = fmin(previewRect.size.width / vw, previewRect.size.height / vh);
    CGRect vrect = CGRectMake(previewRect.origin.x + (previewRect.size.width - vw * fit) * 0.5,
                              previewRect.origin.y + (previewRect.size.height - vh * fit) * 0.5, vw * fit, vh * fit);
    double rw = (refSize.width > 0.0 && refSize.height > 0.0) ? (double)refSize.width : (double)vw;
    double rh = (refSize.width > 0.0 && refSize.height > 0.0) ? (double)refSize.height : (double)vh;
    if (layers.visClicks && !(refSize.width > 0.0 && refSize.height > 0.0) && backingScale > 1.01) {
        CGRect mainB = CGDisplayBounds(CGMainDisplayID());
        if (vw > mainB.size.width * 1.01 || vh > mainB.size.height * 1.01) {
            double maxX = 0.0, maxY = 0.0;
            for (HexReLayerEvent *ev in events) {
                if (ev.kind == RE_FX_CLICK) { if (ev.x > maxX) maxX = ev.x; if (ev.y > maxY) maxY = ev.y; }
            }
            if (maxX <= (double)vw / backingScale + 1.0 && maxY <= (double)vh / backingScale + 1.0) {
                rw = (double)vw / backingScale; rh = (double)vh / backingScale;
            }
        }
    }
    CGContextSaveGState(ctx);
    CGFloat cr = fmin(8.0, fmin(previewRect.size.width, previewRect.size.height) * 0.5);
    CGPathRef clip = CGPathCreateWithRoundedRect(previewRect, cr, cr, NULL);
    CGContextAddPath(ctx, clip); CGContextClip(ctx); CGPathRelease(clip);
    HexReLayerEvent *bestKey = nil;
    double bestKeyDt = 1e9;
    for (HexReLayerEvent *ev in events) {
        double dt = curSec - ev.timeSec;
        if (dt < 0.0) continue;
        if (ev.kind == RE_FX_CLICK && layers.visClicks && dt <= 0.45) {
            double u = dt / 0.45, e = 1.0 - (1.0 - u) * (1.0 - u);
            CGFloat a = (CGFloat)((1.0 - u) * 0.90), r = (CGFloat)(6.0 + e * 22.0);
            CGFloat cx = vrect.origin.x + (CGFloat)(ev.x / fmax(1.0, rw)) * vrect.size.width;
            CGFloat cy = vrect.origin.y + (CGFloat)(ev.y / fmax(1.0, rh)) * vrect.size.height;
            CGRect er = CGRectMake(cx - r, cy - r, r * 2.0, r * 2.0);
            CGFloat r0 = ev.rightBtn ? 0.635 : 1.0, g0 = ev.rightBtn ? 0.737 : 1.0;
            CGContextSetRGBFillColor(ctx, r0, g0, 1.0, (CGFloat)((1.0 - u) * (1.0 - u) * 0.16));
            CGContextFillEllipseInRect(ctx, er);
            CGContextSetRGBStrokeColor(ctx, 0.0, 0.0, 0.0, a * 0.35);
            CGContextSetLineWidth(ctx, 3.5); CGContextStrokeEllipseInRect(ctx, er);
            CGContextSetRGBStrokeColor(ctx, r0, g0, 1.0, a);
            CGContextSetLineWidth(ctx, 2.0); CGContextStrokeEllipseInRect(ctx, er);
        } else if (ev.kind == RE_FX_KEY && layers.visKeys && dt <= 0.90 && dt < bestKeyDt) {
            bestKey = ev; bestKeyDt = dt;
        }
    }
    if (bestKey && bestKey.label.length) {
        CGFloat fi = bestKeyDt < 0.08 ? (CGFloat)(bestKeyDt / 0.08) : 1.0;
        CGFloat fo = bestKeyDt > 0.65 ? (CGFloat)((0.90 - bestKeyDt) / 0.25) : 1.0;
        CGFloat a = fmax(0.0, fmin(1.0, fi * fo));
        if (a > 0.01) {
            NSFont *f = [NSFont systemFontOfSize:13.0 weight:NSFontWeightMedium];
            NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
            ps.alignment = NSTextAlignmentCenter; ps.lineBreakMode = NSLineBreakByTruncatingTail;
            NSDictionary *at = @{ NSFontAttributeName: f, NSParagraphStyleAttributeName: ps,
                                  NSForegroundColorAttributeName: [NSColor colorWithSRGBRed:0.98 green:0.98 blue:0.98 alpha:0.96 * a] };
            CGSize sz = [bestKey.label sizeWithAttributes:@{ NSFontAttributeName: f }];
            CGFloat ph = 28.0, pw = fmin(vrect.size.width - 24.0, ceil(sz.width) + 22.0);
            if (pw > 16.0 && vrect.size.height > ph + 20.0) {
                CGRect pr = CGRectMake(floor(CGRectGetMidX(vrect) - pw * 0.5), floor(CGRectGetMaxY(vrect) - 14.0 - ph), pw, ph);
                CGFloat pcr = fmin(8.0, fmin(pw, ph) * 0.5);
                CGPathRef pp = CGPathCreateWithRoundedRect(pr, pcr, pcr, NULL);
                CGContextSetRGBFillColor(ctx, 0.09, 0.09, 0.10, 0.82 * a);
                CGContextAddPath(ctx, pp); CGContextFillPath(ctx); CGPathRelease(pp);
                CGRect ir = CGRectInset(pr, 0.25, 0.25);
                CGPathRef sp = CGPathCreateWithRoundedRect(ir, fmax(0.0, pcr - 0.25), fmax(0.0, pcr - 0.25), NULL);
                CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, 0.18 * a);
                CGContextSetLineWidth(ctx, 0.5); CGContextAddPath(ctx, sp); CGContextStrokePath(ctx); CGPathRelease(sp);
                CGRect tr = CGRectMake(pr.origin.x + 8.0, pr.origin.y + floor((ph - sz.height) * 0.5) - 0.5, pw - 16.0, sz.height + 1.0);
                [bestKey.label drawInRect:tr withAttributes:at];
            }
        }
    }
    CGContextRestoreGState(ctx);
}

static inline BOOL re_valid_stem(NSString *stem) {
    if (!stem.length || stem.length > 100 || [stem isEqualToString:@"."] || [stem isEqualToString:@".."] ||
        [stem containsString:@"/"] || [stem containsString:@":"]) return NO;
    NSData *d = [stem dataUsingEncoding:NSUTF8StringEncoding];
    return d && memchr(d.bytes, '\0', d.length) == NULL;
}

static inline BOOL re_layers_changed(ReLayerMask m) {
    return m.hasSidecar && (m.visCam != m.capCam || m.visDraw != m.capDraw || m.visClicks != m.capClicks || m.visKeys != m.capKeys);
}

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"

static inline NSString *re_track_title(AVAssetTrack *t) {
    for (AVMetadataItem *it in t.commonMetadata) {
        if ([it.commonKey isEqualToString:AVMetadataCommonKeyTitle] && it.stringValue.length) return it.stringValue.lowercaseString;
    }
    for (AVMetadataItem *it in t.metadata) {
        if ([it.key isKindOfClass:[NSString class]] && [(NSString *)it.key isEqualToString:AVMetadataQuickTimeUserDataKeyTrackName] && it.stringValue.length)
            return it.stringValue.lowercaseString;
    }
    return @"";
}

static inline void re_probe_asset_async(AVURLAsset *asset, uint64_t fileBytes,
                                        void (^completion)(ReMediaMeta meta, NSArray<AVAssetTrack *> *audioTracks)) {
    dispatch_group_t grp = dispatch_group_create();
    __block double durSec = 0.0;
    __block NSArray<AVAssetTrack *> *vtracks = @[], *atracks = @[];
    dispatch_group_enter(grp);
    [asset loadValuesAsynchronouslyForKeys:@[@"duration"] completionHandler:^{
        if ([asset statusOfValueForKey:@"duration" error:nil] == AVKeyValueStatusLoaded) {
            double s = CMTimeGetSeconds(asset.duration); if (isfinite(s) && s > 0.0) durSec = s;
        }
        dispatch_group_leave(grp);
    }];
    dispatch_group_enter(grp);
    [asset loadTracksWithMediaType:AVMediaTypeVideo completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) { (void)e; if (tr) vtracks = tr; dispatch_group_leave(grp); }];
    dispatch_group_enter(grp);
    [asset loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) { (void)e; if (tr) atracks = tr; dispatch_group_leave(grp); }];
    dispatch_group_notify(grp, dispatch_get_main_queue(), ^{
        ReMediaMeta meta; memset(&meta, 0, sizeof(meta));
        meta.fileBytes = fileBytes; meta.durationSec = durSec; meta.fps = 60.0;
        meta.micTrackIdx = -1; meta.sysTrackIdx = -1;
        AVAssetTrack *vt = vtracks.firstObject;
        if (vt) {
            CGSize ns = CGSizeApplyAffineTransform(vt.naturalSize, vt.preferredTransform);
            meta.width = (int)llround(fabs(ns.width)); meta.height = (int)llround(fabs(ns.height));
            if (vt.nominalFrameRate > 1.0f && isfinite(vt.nominalFrameRate)) meta.fps = (double)vt.nominalFrameRate;
            if (meta.durationSec <= 0.0) { double ts = CMTimeGetSeconds(vt.timeRange.duration); if (isfinite(ts) && ts > 0.0) meta.durationSec = ts; }
        }
        if (meta.width <= 0) meta.width = 880;
        if (meta.height <= 0) meta.height = 462;
        for (NSUInteger i = 0; i < atracks.count; i++) {
            NSString *nm = re_track_title(atracks[i]);
            if (meta.micTrackIdx < 0 && ([nm containsString:@"mic"] || [nm containsString:@"voice"])) meta.micTrackIdx = (NSInteger)i;
            else if (meta.sysTrackIdx < 0 && ([nm containsString:@"sys"] || [nm containsString:@"desktop"] || [nm containsString:@"app"])) meta.sysTrackIdx = (NSInteger)i;
        }
        if (meta.micTrackIdx < 0 && meta.sysTrackIdx < 0) { if (atracks.count >= 1) meta.micTrackIdx = 0; if (atracks.count >= 2) meta.sysTrackIdx = 1; }
        else if (meta.micTrackIdx < 0 && atracks.count >= 2) meta.micTrackIdx = (meta.sysTrackIdx == 0) ? 1 : 0;
        else if (meta.sysTrackIdx < 0 && atracks.count >= 2) meta.sysTrackIdx = (meta.micTrackIdx == 0) ? 1 : 0;
        meta.hasMic = (meta.micTrackIdx >= 0); meta.hasSys = (meta.sysTrackIdx >= 0);
        if (completion) completion(meta, atracks);
    });
}

static inline AVMutableAudioMix * re_build_audio_mix(NSArray<AVAssetTrack *> *tracks,
                                                               NSInteger micIdx, BOOL micOn, int micPct,
                                                               NSInteger sysIdx, BOOL sysOn, int sysPct) {
    if (tracks.count == 0) return nil;
    NSMutableArray<AVAudioMixInputParameters *> *params = [NSMutableArray array];
    for (NSUInteger i = 0; i < tracks.count; i++) {
        float vol = 1.0f;
        if ((NSInteger)i == micIdx) vol = micOn ? (float)(fmax(0, fmin(100, micPct)) / 100.0) : 0.0f;
        else if ((NSInteger)i == sysIdx) vol = sysOn ? (float)(fmax(0, fmin(100, sysPct)) / 100.0) : 0.0f;
        AVMutableAudioMixInputParameters *p = [AVMutableAudioMixInputParameters audioMixInputParametersWithTrack:tracks[i]];
        [p setVolume:vol atTime:kCMTimeZero];
        [params addObject:p];
    }
    AVMutableAudioMix *mix = [AVMutableAudioMix audioMix];
    mix.inputParameters = params;
    return mix;
}

static inline NSArray<NSNumber *> *re_read_track_peaks(AVAsset *asset, AVAssetTrack *track, int buckets) {
    if (!asset || !track || buckets <= 0) return @[];
    AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:nil];
    if (!reader) return @[];
    NSDictionary *set = @{ AVFormatIDKey: @(kAudioFormatLinearPCM), AVLinearPCMBitDepthKey: @32,
                           AVLinearPCMIsFloatKey: @YES, AVLinearPCMIsBigEndianKey: @NO, AVLinearPCMIsNonInterleaved: @NO };
    AVAssetReaderTrackOutput *out = [AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:track outputSettings:set];
    out.alwaysCopiesSampleData = NO;
    if (![reader canAddOutput:out]) return @[];
    [reader addOutput:out];
    if (![reader startReading]) return @[];
    double dur = CMTimeGetSeconds(asset.duration);
    if (!isfinite(dur) || dur <= 0.0) dur = CMTimeGetSeconds(track.timeRange.duration);
    if (!isfinite(dur) || dur <= 0.0) { [reader cancelReading]; return @[]; }
    float *peaks = (float *)calloc((size_t)buckets, sizeof(float));
    if (!peaks) { [reader cancelReading]; return @[]; }
    float gmax = 0.0f;
    while (reader.status == AVAssetReaderStatusReading) {
        CMSampleBufferRef sb = [out copyNextSampleBuffer];
        if (!sb) break;
        CMBlockBufferRef bb = CMSampleBufferGetDataBuffer(sb);
        double pts = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sb));
        CMFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(sb);
        const AudioStreamBasicDescription *asbd = fmt ? CMAudioFormatDescriptionGetStreamBasicDescription(fmt) : NULL;
        double sr = (asbd && asbd->mSampleRate > 0.0) ? asbd->mSampleRate : 48000.0;
        uint32_t ch = (asbd && asbd->mChannelsPerFrame > 0) ? asbd->mChannelsPerFrame : 1;
        size_t totalLen = 0; char *ptr = NULL;
        if (bb && CMBlockBufferGetDataPointer(bb, 0, NULL, &totalLen, &ptr) == kCMBlockBufferNoErr && ptr) {
            size_t nf = (totalLen / sizeof(float)) / ch, stride = nf > 4096 ? 4 : 1;
            const float *sm = (const float *)ptr;
            for (size_t f = 0; f < nf; f += stride) {
                int b = (int)floor(((pts + (double)f / sr) / dur) * (double)buckets);
                if (b < 0 || b >= buckets) continue;
                float a = 0.0f;
                for (uint32_t c = 0; c < ch; c++) { float v = fabsf(sm[f * ch + c]); if (v > a) a = v; }
                if (a > peaks[b]) peaks[b] = a;
                if (a > gmax) gmax = a;
            }
        }
        CFRelease(sb);
    }
    if (reader.status == AVAssetReaderStatusReading) [reader cancelReading];
    float norm = (gmax > 0.001f) ? (1.0f / gmax) : 1.0f;
    NSMutableArray<NSNumber *> *res = [NSMutableArray arrayWithCapacity:(NSUInteger)buckets];
    for (int i = 0; i < buckets; i++) [res addObject:@(fminf(1.0f, fmaxf(0.0f, peaks[i] * norm)))];
    free(peaks);
    return res;
}

static inline void re_extract_peaks_async(AVAsset *asset, NSArray<AVAssetTrack *> *tracks,
                                          NSInteger micIdx, NSInteger sysIdx,
                                          void (^completion)(NSArray<NSNumber *> *mic, NSArray<NSNumber *> *sys)) {
    AVAssetTrack *mt = (micIdx >= 0 && (NSUInteger)micIdx < tracks.count) ? tracks[(NSUInteger)micIdx] : nil;
    AVAssetTrack *st = (sysIdx >= 0 && (NSUInteger)sysIdx < tracks.count) ? tracks[(NSUInteger)sysIdx] : nil;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        @autoreleasepool {
            NSArray<NSNumber *> *mic = mt ? re_read_track_peaks(asset, mt, RE_PEAK_BUCKETS) : @[];
            NSArray<NSNumber *> *sys = st ? re_read_track_peaks(asset, st, RE_PEAK_BUCKETS) : @[];
            dispatch_async(dispatch_get_main_queue(), ^{ if (completion) completion(mic, sys); });
        }
    });
}

static inline AVAssetImageGenerator *re_generate_filmstrip_async(AVAsset *asset, double durationSec, int count, CGSize maxSize,
                                                                 void (^completion)(NSArray<HexReFilmFrame *> *frames)) {
    AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
    gen.appliesPreferredTrackTransform = YES; gen.maximumSize = maxSize;
    CMTime tol = CMTimeMakeWithSeconds(fmax(0.05, durationSec / (double)(count * 3 + 1)), 600);
    gen.requestedTimeToleranceBefore = tol; gen.requestedTimeToleranceAfter = tol;
    if (durationSec <= 0.0 || count <= 0) return gen;
    NSMutableArray<NSValue *> *times = [NSMutableArray arrayWithCapacity:(NSUInteger)count];
    for (int i = 0; i < count; i++) {
        double t = (count == 1) ? 0.0 : (durationSec * ((double)i + 0.5) / (double)count);
        [times addObject:[NSValue valueWithCMTime:CMTimeMakeWithSeconds(t, 600)]];
    }
    NSMutableArray<HexReFilmFrame *> *col = [NSMutableArray arrayWithCapacity:(NSUInteger)count];
    __block NSInteger rem = count;
    [gen generateCGImagesAsynchronouslyForTimes:times completionHandler:^(CMTime req, CGImageRef img, CMTime act, AVAssetImageGeneratorResult r, NSError *e) {
        (void)act; (void)e;
        @synchronized(col) {
            if (r == AVAssetImageGeneratorSucceeded && img) [col addObject:[[HexReFilmFrame alloc] initWithTime:CMTimeGetSeconds(req) image:img]];
            if (--rem == 0) {
                [col sortUsingComparator:^NSComparisonResult(HexReFilmFrame *a, HexReFilmFrame *b) {
                    return a.timeSec < b.timeSec ? NSOrderedAscending : (a.timeSec > b.timeSec ? NSOrderedDescending : NSOrderedSame);
                }];
                NSArray<HexReFilmFrame *> *snap = [col copy];
                dispatch_async(dispatch_get_main_queue(), ^{ if (completion) completion(snap); });
            }
        }
    }];
    return gen;
}

static inline uint64_t re_estimate_export_bytes(uint64_t origBytes, double durSec, double keptSec,
                                                int origW, int origH, int targetLongEdge, int qualityIdx) {
    if (origBytes == 0 || durSec <= 0.0) return 0;
    double frac = fmax(0.0, fmin(1.0, keptSec / durSec));
    int om = origW > origH ? origW : origH;
    double sc = (targetLongEdge > 0 && om > 0) ? fmin(1.0, (double)targetLongEdge / (double)om) : 1.0;
    static const double kQ[5] = { 0.25, 0.45, 0.70, 1.00, 1.40 };
    int qi = qualityIdx < 0 ? 0 : (qualityIdx > 4 ? 4 : qualityIdx);
    return (uint64_t)llround(fmax(0.0, (double)origBytes * frac * sc * sc * kQ[qi]));
}

static inline NSString *re_format_estimate(uint64_t bytes) {
    if (bytes == 0) return @"…";
    double mb = (double)bytes / 1000000.0;
    if (mb < 1.0) return [NSString stringWithFormat:@"~%.0f KB", fmax(1.0, ceil((double)bytes / 1000.0))];
    if (mb < 1000.0) return [NSString stringWithFormat:@"~%.2f MB", mb];
    return [NSString stringWithFormat:@"~%.1f GB", mb / 1000.0];
}

static inline NSString *re_export_preset(int qualityIdx, BOOL passthrough) {
    if (passthrough) return AVAssetExportPresetPassthrough;
    if (qualityIdx <= 0) return AVAssetExportPresetLowQuality;
    if (qualityIdx == 1) return AVAssetExportPresetMediumQuality;
    return AVAssetExportPresetHighestQuality;
}

static inline AVAssetExportSession * re_export_recording_async(
    AVAsset *asset, NSArray<AVAssetTrack *> *audioTracks,
    NSInteger micIdx, BOOL micOn, int micPct, NSInteger sysIdx, BOOL sysOn, int sysPct,
    double startSec, double endSec, int targetLongEdge, int qualityIdx, NSURL *destURL,
    void (^onProgress)(float progress), void (^onDone)(BOOL ok, NSString * errMsg)) {

    AVMutableComposition *comp = [AVMutableComposition composition];
    CMTimeRange range = CMTimeRangeMake(CMTimeMakeWithSeconds(fmax(0.0, startSec), 600),
                                        CMTimeMakeWithSeconds(fmax(0.05, endSec - startSec), 600));
    AVAssetTrack *vt = [asset tracksWithMediaType:AVMediaTypeVideo].firstObject;
    AVMutableVideoComposition *vcomp = nil;
    if (vt) {
        AVMutableCompositionTrack *cv = [comp addMutableTrackWithMediaType:AVMediaTypeVideo preferredTrackID:kCMPersistentTrackID_Invalid];
        if (![cv insertTimeRange:range ofTrack:vt atTime:kCMTimeZero error:nil]) {
            if (onDone) onDone(NO, @"Could not compose video track");
            return nil;
        }
        cv.preferredTransform = vt.preferredTransform;
        CGRect oriented = CGRectApplyAffineTransform(CGRectMake(0, 0, vt.naturalSize.width, vt.naturalSize.height), vt.preferredTransform);
        double natW = fabs(oriented.size.width), natH = fabs(oriented.size.height), maxE = fmax(natW, natH);
        if (targetLongEdge > 0 && natW > 0.0 && natH > 0.0 && (double)targetLongEdge < maxE) {
            double sc = (double)targetLongEdge / maxE;
            int tgtW = (int)fmax(16.0, round((natW * sc) / 2.0) * 2.0);
            int tgtH = (int)fmax(16.0, round((natH * sc) / 2.0) * 2.0);
            if (tgtW != (int)llround(natW) || tgtH != (int)llround(natH)) {
                CGAffineTransform norm = CGAffineTransformConcat(vt.preferredTransform, CGAffineTransformMakeTranslation(-oriented.origin.x, -oriented.origin.y));
                CGAffineTransform xf = CGAffineTransformConcat(norm, CGAffineTransformMakeScale((CGFloat)tgtW / (CGFloat)natW, (CGFloat)tgtH / (CGFloat)natH));
                AVMutableVideoComposition *vc = [AVMutableVideoComposition videoComposition];
                vc.renderSize = CGSizeMake((CGFloat)tgtW, (CGFloat)tgtH);
                CMTime minDur = vt.minFrameDuration;
                double mdSec = CMTIME_IS_NUMERIC(minDur) ? CMTimeGetSeconds(minDur) : 0.0;
                if (mdSec > 0.001 && mdSec <= 1.0) vc.frameDuration = minDur;
                else {
                    int32_t fps = (vt.nominalFrameRate > 1.0f && isfinite(vt.nominalFrameRate)) ? (int32_t)llroundf(vt.nominalFrameRate) : 60;
                    vc.frameDuration = CMTimeMake(1, fps < 1 ? 60 : (fps > 120 ? 120 : fps));
                }
                CMTime cDur = (CMTIME_IS_NUMERIC(comp.duration) && CMTimeGetSeconds(comp.duration) > 0.0) ? comp.duration : range.duration;
                AVMutableVideoCompositionInstruction *inst = [AVMutableVideoCompositionInstruction videoCompositionInstruction];
                inst.timeRange = CMTimeRangeMake(kCMTimeZero, cDur);
                AVMutableVideoCompositionLayerInstruction *li = [AVMutableVideoCompositionLayerInstruction videoCompositionLayerInstructionWithAssetTrack:cv];
                [li setTransform:xf atTime:kCMTimeZero];
                inst.layerInstructions = @[li];
                vc.instructions = @[inst];
                vcomp = vc;
            }
        }
    }
    BOOL audioModified = NO;
    NSMutableArray<AVAudioMixInputParameters *> *mixP = [NSMutableArray array];
    for (NSUInteger i = 0; i < audioTracks.count; i++) {
        BOOL inc = YES; float vol = 1.0f;
        if ((NSInteger)i == micIdx) { inc = micOn && micPct > 0; vol = (float)micPct / 100.0f; }
        else if ((NSInteger)i == sysIdx) { inc = sysOn && sysPct > 0; vol = (float)sysPct / 100.0f; }
        if (!inc) { audioModified = YES; continue; }
        if (fabsf(vol - 1.0f) > 0.001f) audioModified = YES;
        AVMutableCompositionTrack *ca = [comp addMutableTrackWithMediaType:AVMediaTypeAudio preferredTrackID:kCMPersistentTrackID_Invalid];
        if ([ca insertTimeRange:range ofTrack:audioTracks[i] atTime:kCMTimeZero error:nil]) {
            AVMutableAudioMixInputParameters *p = [AVMutableAudioMixInputParameters audioMixInputParametersWithTrack:ca];
            [p setVolume:vol atTime:kCMTimeZero];
            [mixP addObject:p];
        }
    }
    double origDur = CMTimeGetSeconds(asset.duration);
    if (!isfinite(origDur) || origDur <= 0.0) origDur = vt ? CMTimeGetSeconds(vt.timeRange.duration) : 0.0;
    BOOL trimmed = (startSec > 0.005) || (isfinite(origDur) && origDur > 0.0 && endSec < origDur - 0.005);
    BOOL canPass = (!vcomp && !audioModified && !trimmed && targetLongEdge <= 0 && qualityIdx >= 3);
    AVAssetExportSession *sess = [AVAssetExportSession exportSessionWithAsset:comp presetName:re_export_preset(qualityIdx, canPass)];
    BOOL usingPass = (canPass && sess && [sess.supportedFileTypes containsObject:AVFileTypeMPEG4]);
    if ((canPass && !usingPass) || !sess) sess = [AVAssetExportSession exportSessionWithAsset:comp presetName:AVAssetExportPresetHighestQuality];
    if (!sess) { if (onDone) onDone(NO, @"Export session unavailable"); return nil; }
    NSURL *tmpURL = [destURL.URLByDeletingLastPathComponent URLByAppendingPathComponent:[NSString stringWithFormat:@".hex-export-%@.mp4", NSUUID.UUID.UUIDString]];
    [[NSFileManager defaultManager] removeItemAtURL:tmpURL error:nil];
    sess.outputURL = tmpURL; sess.outputFileType = AVFileTypeMPEG4; sess.shouldOptimizeForNetworkUse = YES;
    if (vcomp && !usingPass) sess.videoComposition = vcomp;
    if (!usingPass && mixP.count > 0) { AVMutableAudioMix *m = [AVMutableAudioMix audioMix]; m.inputParameters = mixP; sess.audioMix = m; }

    dispatch_source_t timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
    dispatch_source_set_timer(timer, dispatch_time(DISPATCH_TIME_NOW, 0), 80ULL * NSEC_PER_MSEC, 20ULL * NSEC_PER_MSEC);
    __weak AVAssetExportSession *ws = sess;
    dispatch_source_set_event_handler(timer, ^{ AVAssetExportSession *s = ws; if (s && onProgress) onProgress(s.progress); });
    dispatch_resume(timer);

    [sess exportAsynchronouslyWithCompletionHandler:^{
        dispatch_async(dispatch_get_main_queue(), ^{
            dispatch_source_cancel(timer);
            NSFileManager *fm = [NSFileManager defaultManager];
            if (sess.status == AVAssetExportSessionStatusCompleted) {
                NSError *me = nil;
                if ([fm fileExistsAtPath:destURL.path]) [fm replaceItemAtURL:destURL withItemAtURL:tmpURL backupItemName:nil options:0 resultingItemURL:nil error:&me];
                else [fm moveItemAtURL:tmpURL toURL:destURL error:&me];
                if (me) { [fm removeItemAtURL:tmpURL error:nil]; if (onDone) onDone(NO, me.localizedDescription ?: @"Save failed"); }
                else if (onDone) onDone(YES, nil);
            } else {
                [fm removeItemAtURL:tmpURL error:nil];
                if (onDone) onDone(NO, sess.status == AVAssetExportSessionStatusCancelled ? nil : (sess.error.localizedDescription ?: @"Export failed"));
            }
        });
    }];
    return sess;
}

#pragma clang diagnostic pop

#ifdef HEX_PARITY_SNAPSHOT
static inline CGImageRef re_make_hex_logo_image(void) CF_RETURNS_RETAINED {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, 128, 128, 8, 512, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    if (!ctx) { CGColorSpaceRelease(cs); return NULL; }
    CGPathRef bg = CGPathCreateWithRoundedRect(CGRectMake(6, 6, 116, 116), 26, 26, NULL);
    CGContextSaveGState(ctx); CGContextAddPath(ctx, bg); CGContextClip(ctx);
    CGFloat locs[2] = {0, 1}, cols[8] = {0.16, 0.16, 0.17, 1, 0.03, 0.03, 0.04, 1};
    CGGradientRef gr = CGGradientCreateWithColorComponents(cs, cols, locs, 2);
    CGContextDrawLinearGradient(ctx, gr, CGPointMake(64, 122), CGPointMake(64, 6), 0);
    CGGradientRelease(gr); CGColorSpaceRelease(cs); CGContextRestoreGState(ctx);
    CGContextAddPath(ctx, bg); CGContextSetRGBStrokeColor(ctx, 1, 1, 1, 0.24); CGContextSetLineWidth(ctx, 2.0); CGContextStrokePath(ctx);
    CGPathRelease(bg);
    const CGFloat radii[3] = {39.0, 26.5, 12.5}, lws[3] = {4.5, 3.6, 0.0}, alphas[3] = {0.95, 0.88, 0.96};
    for (int k = 0; k < 3; k++) {
        CGMutablePathRef p = CGPathCreateMutable();
        for (int i = 0; i < 6; i++) {
            CGFloat a = (CGFloat)M_PI_2 + (CGFloat)i * (CGFloat)M_PI / 3.0;
            CGFloat px = 64.0 + radii[k] * cos(a), py = 64.0 + radii[k] * sin(a);
            if (i == 0) CGPathMoveToPoint(p, NULL, px, py); else CGPathAddLineToPoint(p, NULL, px, py);
        }
        CGPathCloseSubpath(p); CGContextAddPath(ctx, p);
        if (k == 2) { CGContextSetRGBFillColor(ctx, 0.94, 0.94, 0.95, alphas[k]); CGContextFillPath(ctx); }
        else { CGContextSetRGBStrokeColor(ctx, 0.92, 0.92, 0.94, alphas[k]); CGContextSetLineWidth(ctx, lws[k]); CGContextSetLineJoin(ctx, kCGLineJoinRound); CGContextStrokePath(ctx); }
        CGPathRelease(p);
    }
    CGImageRef img = CGBitmapContextCreateImage(ctx); CGContextRelease(ctx); return img;
}

static inline CGImageRef re_make_synthetic_frame(int frameIdx, int w, int h, CGImageRef logo) CF_RETURNS_RETAINED {
    uint8_t *buf = (uint8_t *)malloc((size_t)w * (size_t)h * 4u);
    if (!buf) return NULL;
    int rad = frameIdx * 2, tol = 3 + (w < 880 ? (880 / w) : 0);
    for (int y = 0; y < h; y++) {
        int oy = (y * 462) / h, dy = abs(oy - 231);
        for (int x = 0; x < w; x++) {
            int ox = (x * 880) / w, d = abs(ox - 440) + dy;
            int sh = 10 + (500 - (d < 500 ? d : 500)) / 36;
            if (abs(d - rad) < tol && ((ox + oy / 2) % 37) < 24) sh = 210;
            size_t o = ((size_t)y * (size_t)w + (size_t)x) * 4u;
            buf[o] = buf[o + 1] = buf[o + 2] = (uint8_t)sh; buf[o + 3] = 255;
        }
    }
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(buf, (size_t)w, (size_t)h, 8, (size_t)w * 4u, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (ctx && logo) {
        CGFloat lw = 128.0 * ((CGFloat)w / 880.0), lh = 128.0 * ((CGFloat)h / 462.0);
        CGContextDrawImage(ctx, CGRectMake((w - lw) * 0.5, (h - lh) * 0.5, lw, lh), logo);
    }
    CGImageRef img = ctx ? CGBitmapContextCreateImage(ctx) : NULL;
    if (ctx) CGContextRelease(ctx);
    free(buf); return img;
}
static inline NSArray<NSNumber *> *re_snap_peaks(int lane) {
    NSMutableArray<NSNumber *> *out = [NSMutableArray arrayWithCapacity:300];
    for (int i = 0; i < 300; i++) {
        int t = (i + 11 * lane) % 47, env = 23 - abs(t - 23), det = 40 + (i * 31 + lane * 7) % 60;
        [out addObject:@((lane == 0 && (i < 18 || i > 255)) ? 0.0f : (float)(env * det) / 2300.0f)];
    }
    return out;
}
static inline NSArray<HexReFilmFrame *> *re_snap_frames(CGImageRef logo) {
    static const int idxs[] = { 0, 30, 60, 90, 120, 132, 133, 134, 135, 136, 137, 138, 150, 175, 180, 210, 240, 269 };
    NSMutableArray<HexReFilmFrame *> *fr = [NSMutableArray arrayWithCapacity:18];
    for (size_t i = 0; i < sizeof(idxs) / sizeof(idxs[0]); i++) {
        CGImageRef im = re_make_synthetic_frame(idxs[i], 440, 231, logo);
        if (im) { [fr addObject:[[HexReFilmFrame alloc] initWithTime:(double)idxs[i] / 60.0 image:im]]; CGImageRelease(im); }
    }
    return fr;
}
#endif

#endif // HEX_REC_EDITOR_MEDIA_H