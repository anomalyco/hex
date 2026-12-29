// `.hex-layers.json` parsing, trim-offset filtering, and export CoreGraphics compositing (#4247).
#ifndef HEX_REC_EDITOR_EFFECTS_H
#define HEX_REC_EDITOR_EFFECTS_H

#import "rec_editor_layers.h"
#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#include <math.h>
#include <stdint.h>
#include <string.h>

#define RE_MAX_SIDECAR_BYTES (4ULL * 1024ULL * 1024ULL)
#define RE_FX_CLICK_DUR 0.45
#define RE_FX_KEY_DUR 0.90
#define RE_FX_KEY_FADE_IN 0.08
#define RE_FX_KEY_FADE_OUT_START 0.65

typedef struct {
    BOOL hasSidecar;
    BOOL capCam, capDraw, capClicks, capKeys;
    BOOL visCam, visDraw, visClicks, visKeys;
} ReLayerMask;

enum { RE_FX_CLICK = 0, RE_FX_KEY = 1 };

@interface HexReLayerEvent : NSObject
@property (nonatomic, assign) int kind;
@property (nonatomic, assign) BOOL rightBtn;
@property (nonatomic, assign) double timeSec, x, y;
@property (nonatomic, copy) NSString *label;
@end
@implementation HexReLayerEvent @end

static inline BOOL re_json_bool(NSDictionary *d, NSString *k) {
    id v = d[k];
    return [v isKindOfClass:[NSNumber class]] && [(NSNumber *)v boolValue];
}

// Parses `<video>.hex-layers.json` bytes written by screen_rec_effects.h (v1 and v2).
// Schema: { version, width, height, camera, camera_mirrored?, drawing, clicks, shortcuts,
//           events: [...], strokes?: [...], camera_spans?: [...] }
// (also accepts a nested `captured` dict for the layer flags and `t` in seconds).
static inline ReLayerMask re_parse_layers_sidecar_data_ex(
    NSData *data,
    NSArray<HexReLayerEvent *> * __autoreleasing *outEvents,
    NSArray<HexReStroke *> * __autoreleasing *outStrokes,
    NSArray<HexReCamSpan *> * __autoreleasing *outCamSpans,
    BOOL *outCamMirrored,
    CGSize *outRefSize) {
    ReLayerMask m;
    memset(&m, 0, sizeof(m));
    if (outEvents) *outEvents = @[];
    if (outStrokes) *outStrokes = @[];
    if (outCamSpans) *outCamSpans = @[];
    if (outCamMirrored) *outCamMirrored = NO;
    if (outRefSize) *outRefSize = CGSizeZero;
    if (!data || data.length == 0 || (uint64_t)data.length > RE_MAX_SIDECAR_BYTES) return m;

    id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    if (![obj isKindOfClass:[NSDictionary class]]) return m;
    NSDictionary *d = (NSDictionary *)obj;
    NSDictionary *cap = [d[@"captured"] isKindOfClass:[NSDictionary class]] ? d[@"captured"] : d;
    m.hasSidecar = YES;
    m.visCam = m.capCam = re_json_bool(cap, @"camera");
    m.visDraw = m.capDraw = re_json_bool(cap, @"drawing");
    m.visClicks = m.capClicks = re_json_bool(cap, @"clicks");
    m.visKeys = m.capKeys = re_json_bool(cap, @"shortcuts");
    if (outCamMirrored) *outCamMirrored = re_json_bool(d, @"camera_mirrored");
    if (outStrokes) *outStrokes = re_parse_strokes_array(d[@"strokes"]);
    if (outCamSpans) *outCamSpans = re_parse_cam_spans_array(d[@"camera_spans"]);

    if (outRefSize) {
        id rw = d[@"width"], rh = d[@"height"];
        if ([rw isKindOfClass:[NSNumber class]] && [rh isKindOfClass:[NSNumber class]]) {
            double w = [(NSNumber *)rw doubleValue], h = [(NSNumber *)rh doubleValue];
            if (isfinite(w) && isfinite(h) && w > 0.0 && h > 0.0) {
                *outRefSize = CGSizeMake((CGFloat)w, (CGFloat)h);
            }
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
                ev.kind = RE_FX_CLICK;
                ev.timeSec = tSec;
                ev.x = x;
                ev.y = y;
                ev.rightBtn = [ed[@"button"] isKindOfClass:[NSString class]] &&
                              [(NSString *)ed[@"button"] isEqualToString:@"right"];
                [parsed addObject:ev];
            } else if ([kind isEqualToString:@"key"]) {
                id lv = ed[@"label"];
                if (![lv isKindOfClass:[NSString class]]) continue;
                NSString *lbl = (NSString *)lv;
                if (lbl.length == 0 || lbl.length > 64) continue;
                HexReLayerEvent *ev = [HexReLayerEvent new];
                ev.kind = RE_FX_KEY;
                ev.timeSec = tSec;
                ev.label = lbl;
                [parsed addObject:ev];
            }
        }
        *outEvents = parsed;
    }
    return m;
}

static inline ReLayerMask re_parse_layers_sidecar_data(NSData *data,
                                                       NSArray<HexReLayerEvent *> * __autoreleasing *outEvents,
                                                       CGSize *outRefSize) {
    return re_parse_layers_sidecar_data_ex(data, outEvents, NULL, NULL, NULL, outRefSize);
}

// Filters enabled events whose visible lifetime overlaps [startSec, endSec), shifts their
// timestamps to be relative to max(0, startSec) (so in-flight events at the trim start have
// negative timeSec in (-dur, 0)), and returns them sorted ascending by timeSec.
static inline NSArray<HexReLayerEvent *> *re_filter_layer_events_for_export(
    NSArray<HexReLayerEvent *> *events, ReLayerMask layers, double startSec, double endSec) {
    if (!layers.hasSidecar || (!layers.visClicks && !layers.visKeys) || events.count == 0) return @[];
    if (!isfinite(startSec) || !isfinite(endSec)) return @[];
    double s0 = fmax(0.0, startSec);
    double clipDur = endSec - s0;
    if (clipDur <= 0.0) return @[];

    NSMutableArray<HexReLayerEvent *> *out = [NSMutableArray array];
    for (HexReLayerEvent *ev in events) {
        if (!isfinite(ev.timeSec) || ev.timeSec < 0.0) continue;
        double dur = 0.0;
        if (ev.kind == RE_FX_CLICK) {
            if (!layers.visClicks || !isfinite(ev.x) || !isfinite(ev.y)) continue;
            dur = RE_FX_CLICK_DUR;
        } else if (ev.kind == RE_FX_KEY) {
            if (!layers.visKeys || ev.label.length == 0) continue;
            dur = RE_FX_KEY_DUR;
        } else {
            continue;
        }
        double rel = ev.timeSec - s0;
        if (rel + dur <= 0.0 || rel >= clipDur) continue;
        HexReLayerEvent *cp = [HexReLayerEvent new];
        cp.kind = ev.kind;
        cp.rightBtn = ev.rightBtn;
        cp.timeSec = rel;
        cp.x = ev.x;
        cp.y = ev.y;
        cp.label = ev.label;
        [out addObject:cp];
    }
    if (out.count > 1) {
        [out sortUsingComparator:^NSComparisonResult(HexReLayerEvent *a, HexReLayerEvent *b) {
            return a.timeSec < b.timeSec ? NSOrderedAscending
                                         : (a.timeSec > b.timeSec ? NSOrderedDescending : NSOrderedSame);
        }];
    }
    return out;
}

static inline BOOL re_has_export_layers(NSArray<HexReLayerEvent *> *events,
                                        NSArray<HexReStroke *> *strokes,
                                        NSArray<HexReCamSpan *> *camSpans,
                                        ReLayerMask layers, double startSec, double endSec) {
    if (!layers.hasSidecar) return NO;
    if (re_filter_layer_events_for_export(events, layers, startSec, endSec).count > 0) return YES;
    if (re_filter_strokes_for_export(strokes, layers.visDraw, startSec, endSec).count > 0) return YES;
    if (re_filter_cam_spans_for_export(camSpans, layers.visCam, startSec, endSec).count > 0) return YES;
    return NO;
}

static inline BOOL re_has_export_layer_events(NSArray<HexReLayerEvent *> *events, ReLayerMask layers,
                                              double startSec, double endSec) {
    return re_has_export_layers(events, nil, nil, layers, startSec, endSec);
}

static inline double re_fx_key_alpha(double dt) {
    if (dt < 0.0 || dt > RE_FX_KEY_DUR) return 0.0;
    double fi = dt < RE_FX_KEY_FADE_IN ? (dt / RE_FX_KEY_FADE_IN) : 1.0;
    double fo = dt > RE_FX_KEY_FADE_OUT_START
        ? ((RE_FX_KEY_DUR - dt) / (RE_FX_KEY_DUR - RE_FX_KEY_FADE_OUT_START))
        : 1.0;
    return fmax(0.0, fmin(1.0, fi * fo));
}

static inline CGImageRef re_make_key_pill_image(NSString *label, CGFloat scale, CGFloat maxVideoW) CF_RETURNS_RETAINED {
    if (!label.length || scale <= 0.0 || maxVideoW <= 24.0 * scale) return NULL;
    NSFont *font = [NSFont systemFontOfSize:13.0 * scale weight:NSFontWeightMedium];
    if (!font) return NULL;
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) return NULL;
    CGFloat fgComp[4] = { 0.98, 0.98, 0.98, 0.96 };
    CGColorRef fg = CGColorCreate(cs, fgComp);
    NSDictionary *attrs = @{
        (__bridge NSString *)kCTFontAttributeName: (__bridge id)(__bridge CTFontRef)font,
        (__bridge NSString *)kCTForegroundColorAttributeName: (__bridge id)fg,
    };
    NSAttributedString *as = [[NSAttributedString alloc] initWithString:label attributes:attrs];
    CTLineRef rawLine = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)as);
    if (!rawLine) {
        CGColorRelease(fg);
        CGColorSpaceRelease(cs);
        return NULL;
    }
    CGFloat ascent = 0.0, descent = 0.0, leading = 0.0;
    double textW = CTLineGetTypographicBounds(rawLine, &ascent, &descent, &leading);
    CGFloat ph = fmax(12.0, round(28.0 * scale));
    CGFloat pw = fmin(floor(maxVideoW - 24.0 * scale), ceil((CGFloat)textW + 22.0 * scale));
    if (pw <= 16.0 * scale) {
        CFRelease(rawLine);
        CGColorRelease(fg);
        CGColorSpaceRelease(cs);
        return NULL;
    }
    CTLineRef drawLine = (CTLineRef)CFRetain(rawLine);
    CGFloat availW = fmax(4.0, pw - 16.0 * scale);
    if ((CGFloat)textW > availW) {
        NSAttributedString *ell = [[NSAttributedString alloc] initWithString:@"…" attributes:attrs];
        CTLineRef tok = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)ell);
        CTLineRef trunc = tok ? CTLineCreateTruncatedLine(rawLine, availW, kCTLineTruncationEnd, tok) : NULL;
        if (tok) CFRelease(tok);
        if (trunc) {
            CFRelease(drawLine);
            drawLine = trunc;
        }
    }
    CFRelease(rawLine);
    CGColorRelease(fg);

    size_t iw = (size_t)pw, ih = (size_t)ph;
    CGContextRef ctx = CGBitmapContextCreate(NULL, iw, ih, 8, iw * 4u, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (!ctx) {
        CFRelease(drawLine);
        return NULL;
    }
    CGRect pr = CGRectMake(0.0, 0.0, (CGFloat)iw, (CGFloat)ih);
    CGFloat pcr = fmin(8.0 * scale, fmin(pr.size.width, pr.size.height) * 0.5);
    CGPathRef pp = CGPathCreateWithRoundedRect(pr, pcr, pcr, NULL);
    CGContextSetRGBFillColor(ctx, 0.09, 0.09, 0.10, 0.82);
    CGContextAddPath(ctx, pp);
    CGContextFillPath(ctx);
    CGPathRelease(pp);

    CGFloat lw = fmax(1.0, 0.5 * scale);
    CGRect ir = CGRectInset(pr, lw * 0.5, lw * 0.5);
    CGPathRef sp = CGPathCreateWithRoundedRect(ir, fmax(0.0, pcr - lw * 0.5), fmax(0.0, pcr - lw * 0.5), NULL);
    CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, 0.18);
    CGContextSetLineWidth(ctx, lw);
    CGContextAddPath(ctx, sp);
    CGContextStrokePath(ctx);
    CGPathRelease(sp);

    double drawW = CTLineGetTypographicBounds(drawLine, &ascent, &descent, &leading);
    CGFloat tx = ((CGFloat)iw - (CGFloat)drawW) * 0.5;
    CGFloat ty = ((CGFloat)ih - (ascent + descent)) * 0.5 + descent;
    CGContextSetTextPosition(ctx, tx, ty);
    CTLineDraw(drawLine, ctx);
    CFRelease(drawLine);

    CGImageRef img = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return img;
}

static inline void re_draw_export_fx_frame(CGContextRef ctx, CGSize dstSize, CGSize refSize,
                                           CGFloat scale, double curSec,
                                           NSArray<HexReLayerEvent *> *events,
                                           NSDictionary<NSString *, id> *pillCache) {
    double rw = fmax(1.0, (double)refSize.width);
    double rh = fmax(1.0, (double)refSize.height);
    CGContextSaveGState(ctx);
    // Flip from CGBitmapContext bottom-left to top-left (matching Quartz sidecar coordinates).
    CGContextTranslateCTM(ctx, 0.0, dstSize.height);
    CGContextScaleCTM(ctx, 1.0, -1.0);

    HexReLayerEvent *bestKey = nil;
    double bestKeyDt = 1e9;
    for (HexReLayerEvent *ev in events) {
        double dt = curSec - ev.timeSec;
        if (dt < 0.0) break; // events are sorted ascending by timeSec
        if (ev.kind == RE_FX_CLICK && dt <= RE_FX_CLICK_DUR) {
            double u = dt / RE_FX_CLICK_DUR;
            double e = 1.0 - (1.0 - u) * (1.0 - u);
            CGFloat a = (CGFloat)((1.0 - u) * 0.90);
            CGFloat r = (CGFloat)(6.0 + e * 22.0) * scale;
            CGFloat cx = (CGFloat)(ev.x / rw) * dstSize.width;
            CGFloat cy = (CGFloat)(ev.y / rh) * dstSize.height;
            CGRect er = CGRectMake(cx - r, cy - r, r * 2.0, r * 2.0);
            CGFloat r0 = ev.rightBtn ? 0.635 : 1.0;
            CGFloat g0 = ev.rightBtn ? 0.737 : 1.0;
            CGContextSetRGBFillColor(ctx, r0, g0, 1.0, (CGFloat)((1.0 - u) * (1.0 - u) * 0.16));
            CGContextFillEllipseInRect(ctx, er);
            CGContextSetRGBStrokeColor(ctx, 0.0, 0.0, 0.0, a * 0.35);
            CGContextSetLineWidth(ctx, fmax(1.0, 3.5 * scale));
            CGContextStrokeEllipseInRect(ctx, er);
            CGContextSetRGBStrokeColor(ctx, r0, g0, 1.0, a);
            CGContextSetLineWidth(ctx, fmax(1.0, 2.0 * scale));
            CGContextStrokeEllipseInRect(ctx, er);
        } else if (ev.kind == RE_FX_KEY && dt <= RE_FX_KEY_DUR && dt < bestKeyDt) {
            bestKey = ev;
            bestKeyDt = dt;
        }
    }

    if (bestKey && bestKey.label.length) {
        CGFloat a = (CGFloat)re_fx_key_alpha(bestKeyDt);
        id cached = pillCache[bestKey.label];
        if (a > 0.01 && cached) {
            CGImageRef img = (__bridge CGImageRef)cached;
            CGFloat iw = (CGFloat)CGImageGetWidth(img);
            CGFloat ih = (CGFloat)CGImageGetHeight(img);
            CGFloat ratio = (ih > 0.0) ? (round(28.0 * scale) / ih) : 1.0;
            CGFloat pw = round(iw * ratio);
            CGFloat ph = round(ih * ratio);
            if (pw > 1.0 && ph > 1.0 && dstSize.height > ph + 20.0 * scale) {
                CGFloat px = floor((dstSize.width - pw) * 0.5);
                CGFloat py = floor(dstSize.height - 14.0 * scale - ph);
                CGContextSaveGState(ctx);
                CGContextSetAlpha(ctx, a);
                CGContextTranslateCTM(ctx, px, py + ph);
                CGContextScaleCTM(ctx, 1.0, -1.0);
                CGContextDrawImage(ctx, CGRectMake(0.0, 0.0, pw, ph), img);
                CGContextRestoreGState(ctx);
            }
        }
    }
    CGContextRestoreGState(ctx);
}

static inline BOOL re_fx_any_active_at(NSArray<HexReLayerEvent *> *events, double curSec) {
    for (HexReLayerEvent *ev in events) {
        double dt = curSec - ev.timeSec;
        if (dt < 0.0) break;
        double dur = (ev.kind == RE_FX_CLICK) ? RE_FX_CLICK_DUR : RE_FX_KEY_DUR;
        if (dt <= dur) return YES;
    }
    return NO;
}

@interface HexReEffectsInstruction : NSObject <AVVideoCompositionInstruction>
@property (nonatomic, assign) CMTimeRange timeRange;
@property (nonatomic, assign) BOOL enablePostProcessing;
@property (nonatomic, assign) BOOL containsTweening;
@property (nonatomic, strong) NSArray<NSValue *> *requiredSourceTrackIDs;
@property (nonatomic, assign) CMPersistentTrackID passthroughTrackID;
@property (nonatomic, assign) CMPersistentTrackID trackID;
@property (nonatomic, assign) CMPersistentTrackID camTrackID;
@property (nonatomic, assign) BOOL camMirrored;
@property (nonatomic, assign) CGAffineTransform transform;
@property (nonatomic, assign) BOOL isIdentity;
@property (nonatomic, assign) CGSize renderSize;
@property (nonatomic, assign) CGSize refSize;
@property (nonatomic, assign) CGFloat scale;
@property (nonatomic, copy) NSArray<HexReLayerEvent *> *events;
@property (nonatomic, copy) NSArray<HexReStroke *> *strokes;
@property (nonatomic, copy) NSArray<HexReCamSpan *> *camSpans;
@property (nonatomic, copy) NSDictionary<NSString *, id> *pillCache;
@end
@implementation HexReEffectsInstruction @end

// Deterministic, headless-safe CoreGraphics compositor for burning click/key layers on export.
// Matches re_draw_layer_events visually without relying on AVVideoCompositionCoreAnimationTool's
// legacy CARenderer (which outputs a white frame on macOS 27).
@interface HexReEffectsCompositor : NSObject <AVVideoCompositing>
@end

@implementation HexReEffectsCompositor
- (NSDictionary<NSString *, id> *)sourcePixelBufferAttributes {
    return @{ (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA) };
}
- (NSDictionary<NSString *, id> *)requiredPixelBufferAttributesForRenderContext {
    return @{ (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA) };
}
- (void)renderContextChanged:(AVVideoCompositionRenderContext *)newRenderContext {
    (void)newRenderContext;
}
- (void)startVideoCompositionRequest:(AVAsynchronousVideoCompositionRequest *)req {
    @autoreleasepool {
        if (![req.videoCompositionInstruction isKindOfClass:[HexReEffectsInstruction class]]) {
            [req finishWithError:[NSError errorWithDomain:@"com.bloodhex.rec_export" code:1 userInfo:nil]];
            return;
        }
        HexReEffectsInstruction *inst = (HexReEffectsInstruction *)req.videoCompositionInstruction;
        CVPixelBufferRef src = [req sourceFrameByTrackID:inst.trackID];
        if (!src) {
            [req finishWithError:[NSError errorWithDomain:@"com.bloodhex.rec_export" code:2 userInfo:nil]];
            return;
        }
        double curSec = CMTimeGetSeconds(req.compositionTime);
        BOOL fxActive = isfinite(curSec) && re_fx_any_active_at(inst.events, curSec);
        BOOL drawActive = isfinite(curSec) && re_strokes_any_active_at(inst.strokes, curSec);
        HexReCamSpan *camSpan = (isfinite(curSec) && inst.camTrackID != kCMPersistentTrackID_Invalid)
            ? re_cam_span_at(inst.camSpans, curSec) : nil;
        CVPixelBufferRef camBuf = camSpan ? [req sourceFrameByTrackID:inst.camTrackID] : NULL;
        BOOL camActive = (camSpan != nil && camBuf != NULL);
        BOOL active = fxActive || drawActive || camActive;
        size_t srcW = CVPixelBufferGetWidth(src), srcH = CVPixelBufferGetHeight(src);
        CGSize ctxSz = req.renderContext.size;
        BOOL sameDims = ((size_t)llround(ctxSz.width) == srcW && (size_t)llround(ctxSz.height) == srcH);
        if (inst.isIdentity && sameDims && !active) {
            [req finishWithComposedVideoFrame:src];
            return;
        }
        CVPixelBufferRef dst = [req.renderContext newPixelBuffer];
        if (!dst) {
            [req finishWithError:[NSError errorWithDomain:@"com.bloodhex.rec_export" code:3 userInfo:nil]];
            return;
        }
        size_t dstW = CVPixelBufferGetWidth(dst), dstH = CVPixelBufferGetHeight(dst);
        CVPixelBufferLockBaseAddress(src, kCVPixelBufferLock_ReadOnly);
        CVPixelBufferLockBaseAddress(dst, 0);
        const uint8_t *srcBase = (const uint8_t *)CVPixelBufferGetBaseAddress(src);
        uint8_t *dstBase = (uint8_t *)CVPixelBufferGetBaseAddress(dst);
        size_t srcBpr = CVPixelBufferGetBytesPerRow(src);
        size_t dstBpr = CVPixelBufferGetBytesPerRow(dst);
        BOOL ok = (srcBase != NULL && dstBase != NULL);
        if (ok) {
            const CGBitmapInfo bgraInfo = (CGBitmapInfo)kCGImageAlphaNoneSkipFirst | (CGBitmapInfo)kCGBitmapByteOrder32Little;
            CGColorSpaceRef cs = NULL;
            CGContextRef dctx = NULL;
            if (inst.isIdentity && srcW == dstW && srcH == dstH) {
                size_t rowBytes = dstW * 4u;
                for (size_t y = 0; y < dstH; y++) {
                    memcpy(dstBase + y * dstBpr, srcBase + y * srcBpr, rowBytes);
                }
            } else {
                cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
                CGContextRef sctx = cs ? CGBitmapContextCreate((void *)srcBase, srcW, srcH, 8, srcBpr, cs, bgraInfo) : NULL;
                CGImageRef simg = sctx ? CGBitmapContextCreateImage(sctx) : NULL;
                if (sctx) CGContextRelease(sctx);
                dctx = cs ? CGBitmapContextCreate(dstBase, dstW, dstH, 8, dstBpr, cs, bgraInfo) : NULL;
                if (dctx && simg) {
                    CGContextSetInterpolationQuality(dctx, kCGInterpolationHigh);
                    CGContextSetRGBFillColor(dctx, 0.0, 0.0, 0.0, 1.0);
                    CGContextFillRect(dctx, CGRectMake(0.0, 0.0, (CGFloat)dstW, (CGFloat)dstH));
                    CGContextSaveGState(dctx);
                    CGContextTranslateCTM(dctx, 0.0, (CGFloat)dstH);
                    CGContextScaleCTM(dctx, (CGFloat)dstW / fmax(1.0, inst.renderSize.width),
                                            -(CGFloat)dstH / fmax(1.0, inst.renderSize.height));
                    CGContextConcatCTM(dctx, inst.transform);
                    CGContextTranslateCTM(dctx, 0.0, (CGFloat)srcH);
                    CGContextScaleCTM(dctx, 1.0, -1.0);
                    CGContextDrawImage(dctx, CGRectMake(0.0, 0.0, (CGFloat)srcW, (CGFloat)srcH), simg);
                    CGContextRestoreGState(dctx);
                } else {
                    ok = NO;
                }
                if (simg) CGImageRelease(simg);
            }
            if (ok && active) {
                if (!cs) cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
                if (!dctx && cs) dctx = CGBitmapContextCreate(dstBase, dstW, dstH, 8, dstBpr, cs, bgraInfo);
                if (dctx) {
                    CGSize dstSz = CGSizeMake((CGFloat)dstW, (CGFloat)dstH);
                    CGFloat s = inst.scale * ((CGFloat)dstW / fmax(1.0, inst.renderSize.width));
                    // Z-order: screen -> camera -> ink -> clicks -> keys.
                    if (camActive || drawActive) {
                        CGContextSaveGState(dctx);
                        CGContextTranslateCTM(dctx, 0.0, dstSz.height);
                        CGContextScaleCTM(dctx, 1.0, -1.0);
                        CGRect vr = CGRectMake(0.0, 0.0, dstSz.width, dstSz.height);
                        if (camActive) {
                            re_draw_cam_frame_top_left(dctx, vr, s, camSpan, camBuf, inst.camMirrored, cs);
                        }
                        if (drawActive) {
                            re_draw_strokes_top_left(dctx, vr, inst.refSize, s, curSec, inst.strokes);
                        }
                        CGContextRestoreGState(dctx);
                    }
                    if (fxActive) {
                        re_draw_export_fx_frame(dctx, dstSz, inst.refSize, s, curSec, inst.events, inst.pillCache);
                    }
                }
            }
            if (dctx) CGContextRelease(dctx);
            if (cs) CGColorSpaceRelease(cs);
        }
        CVPixelBufferUnlockBaseAddress(dst, 0);
        CVPixelBufferUnlockBaseAddress(src, kCVPixelBufferLock_ReadOnly);
        if (ok) [req finishWithComposedVideoFrame:dst];
        else [req finishWithError:[NSError errorWithDomain:@"com.bloodhex.rec_export" code:4 userInfo:nil]];
        CVPixelBufferRelease(dst);
    }
}
@end

// Builds a HexReEffectsInstruction for already-filtered, trim-relative layers.
// Pre-renders shortcut pill bitmaps on the calling thread so compositing is lock-free.
// Returns nil when no layers can be drawn at `renderSize`.
static inline HexReEffectsInstruction *re_build_effects_instruction_ex(
    CMPersistentTrackID trackID, CMPersistentTrackID camTrackID, BOOL camMirrored,
    CMTimeRange timeRange, CGAffineTransform transform,
    NSArray<HexReLayerEvent *> *events, NSArray<HexReStroke *> *strokes,
    NSArray<HexReCamSpan *> *camSpans,
    CGSize renderSize, CGSize naturalSize, CGSize refSize) {
    BOOL hasCam = (camTrackID != kCMPersistentTrackID_Invalid && camSpans.count > 0);
    if ((events.count == 0 && strokes.count == 0 && !hasCam) ||
        renderSize.width <= 2.0 || renderSize.height <= 2.0) return nil;
    double natW = naturalSize.width > 0.0 ? (double)naturalSize.width : (double)renderSize.width;
    double natH = naturalSize.height > 0.0 ? (double)naturalSize.height : (double)renderSize.height;
    BOOL hasRef = (refSize.width > 0.0 && refSize.height > 0.0 &&
                   isfinite(refSize.width) && isfinite(refSize.height));
    double rw = hasRef ? (double)refSize.width : natW;
    double rh = hasRef ? (double)refSize.height : natH;
    CGFloat scale = (CGFloat)fmin((double)renderSize.width / fmax(1.0, rw),
                                  (double)renderSize.height / fmax(1.0, rh));
    scale = (CGFloat)fmax(0.5, fmin(4.0, (double)scale));

    NSMutableDictionary<NSString *, id> *pills = [NSMutableDictionary dictionary];
    BOOL canDrawKeys = (renderSize.height > (28.0 + 20.0) * scale);
    BOOL hasDrawable = (strokes.count > 0 || hasCam);
    for (HexReLayerEvent *ev in events) {
        if (ev.kind == RE_FX_CLICK) {
            hasDrawable = YES;
        } else if (ev.kind == RE_FX_KEY && canDrawKeys && ev.label.length > 0) {
            if (!pills[ev.label]) {
                CGImageRef img = re_make_key_pill_image(ev.label, scale, renderSize.width);
                if (img) {
                    pills[ev.label] = (__bridge id)img;
                    CGImageRelease(img);
                }
            }
            if (pills[ev.label]) hasDrawable = YES;
        }
    }
    if (!hasDrawable) return nil;

    HexReEffectsInstruction *inst = [[HexReEffectsInstruction alloc] init];
    inst.timeRange = timeRange;
    inst.enablePostProcessing = NO;
    inst.containsTweening = YES;
    inst.requiredSourceTrackIDs = hasCam ? @[ @(trackID), @(camTrackID) ] : @[ @(trackID) ];
    inst.passthroughTrackID = kCMPersistentTrackID_Invalid;
    inst.trackID = trackID;
    inst.camTrackID = hasCam ? camTrackID : kCMPersistentTrackID_Invalid;
    inst.camMirrored = camMirrored;
    inst.transform = transform;
    inst.isIdentity = CGAffineTransformIsIdentity(transform);
    inst.renderSize = renderSize;
    inst.refSize = CGSizeMake((CGFloat)rw, (CGFloat)rh);
    inst.scale = scale;
    inst.events = events ?: @[];
    inst.strokes = strokes ?: @[];
    inst.camSpans = hasCam ? camSpans : @[];
    inst.pillCache = pills;
    return inst;
}

static inline HexReEffectsInstruction *re_build_effects_instruction(
    CMPersistentTrackID trackID, CMTimeRange timeRange, CGAffineTransform transform,
    NSArray<HexReLayerEvent *> *events, CGSize renderSize, CGSize naturalSize, CGSize refSize) {
    return re_build_effects_instruction_ex(trackID, kCMPersistentTrackID_Invalid, NO,
                                           timeRange, transform, events, nil, nil,
                                           renderSize, naturalSize, refSize);
}

#endif // HEX_REC_EDITOR_EFFECTS_H
