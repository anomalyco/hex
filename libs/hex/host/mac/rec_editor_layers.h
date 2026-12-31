// Editable Drawing (live ink) and Camera PiP layer models, parsing, trim filtering,
// CoreGraphics rendering, camera preview layer sync, and sidecar path/rename/delete
// helpers for the native Recording Editor (#4247, #4260).
#ifndef HEX_REC_EDITOR_LAYERS_H
#define HEX_REC_EDITOR_LAYERS_H

#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define RE_MAX_STROKES 512u
#define RE_MAX_STROKE_PTS 2048u
#define RE_MAX_TOTAL_STROKE_PTS 65536u
#define RE_MAX_CAM_SPANS 512u
#define RE_LASER_TAIL_SEC 0.42
#define RE_CAM_ROUNDED_R_PT 24.0

typedef struct {
    float x;
    float y;
    double dtSec;
} HexReStrokePt;

@interface HexReStroke : NSObject
@property (nonatomic, assign) double startSec, liftSec, endSec, fadeSec;
@property (nonatomic, assign) CGFloat width, alpha, r, g, b;
@property (nonatomic, assign) BOOL isLaser;
@property (nonatomic, strong) NSData *pointsData; // packed HexReStrokePt[]
- (NSUInteger)pointCount;
- (const HexReStrokePt *)points;
@end

@implementation HexReStroke
- (NSUInteger)pointCount {
    return _pointsData ? (_pointsData.length / sizeof(HexReStrokePt)) : 0u;
}
- (const HexReStrokePt *)points {
    return _pointsData ? (const HexReStrokePt *)_pointsData.bytes : NULL;
}
@end

@interface HexReCamSpan : NSObject
@property (nonatomic, assign) double startSec, endSec, camStartSec;
@property (nonatomic, assign) int shape; // 0=circle, 1=square, 2=portrait
@property (nonatomic, assign) CGRect rect; // normalized [0..1], top-left origin
@end
@implementation HexReCamSpan @end

// ---- Sidecar path, validation, rename (with rollback), and cleanup helpers ----
// Camera sidecar path is strictly derived from the video path; never read from JSON.
static inline NSString *re_layers_sidecar_path(NSString *videoPath) {
    return videoPath.length ? [videoPath stringByAppendingString:@".hex-layers.json"] : @"";
}

static inline NSString *re_camera_sidecar_path(NSString *videoPath) {
    return videoPath.length ? [videoPath stringByAppendingString:@".hex-camera.mp4"] : @"";
}

static inline BOOL re_is_regular_nonempty_file(NSString *path) {
    if (!path.length) return NO;
    const char *fs = path.fileSystemRepresentation;
    if (!fs || !fs[0]) return NO;
    struct stat st;
    if (lstat(fs, &st) != 0) return NO;
    return S_ISREG(st.st_mode) && st.st_size > 0;
}

static inline BOOL re_is_regular_file(NSString *path) {
    if (!path.length) return NO;
    const char *fs = path.fileSystemRepresentation;
    if (!fs || !fs[0]) return NO;
    struct stat st;
    return (lstat(fs, &st) == 0 && S_ISREG(st.st_mode));
}

static inline BOOL re_path_exists_lstat(NSString *path) {
    if (!path.length) return NO;
    const char *fs = path.fileSystemRepresentation;
    if (!fs || !fs[0]) return NO;
    struct stat st;
    return (lstat(fs, &st) == 0);
}

// Renames `oldPath` and any existing regular `.hex-layers.json` / `.hex-camera.mp4`
// sidecars to `dstPath` (+ matching suffixes). Rolls back on partial failure.
static inline BOOL re_rename_recording_with_sidecars(NSString *oldPath, NSString *dstPath, BOOL *outExists) {
    if (outExists) *outExists = NO;
    if (!oldPath.length || !dstPath.length) return NO;
    NSString *oldSide = re_layers_sidecar_path(oldPath);
    NSString *dstSide = re_layers_sidecar_path(dstPath);
    NSString *oldCam = re_camera_sidecar_path(oldPath);
    NSString *dstCam = re_camera_sidecar_path(dstPath);
    BOOL hasSide = re_is_regular_file(oldSide);
    BOOL hasCam = re_is_regular_file(oldCam);

    if (re_path_exists_lstat(dstPath) ||
        (hasSide && re_path_exists_lstat(dstSide)) ||
        (hasCam && re_path_exists_lstat(dstCam))) {
        if (outExists) *outExists = YES;
        return NO;
    }
    if (rename(oldPath.fileSystemRepresentation, dstPath.fileSystemRepresentation) != 0) {
        return NO;
    }
    if (hasSide && rename(oldSide.fileSystemRepresentation, dstSide.fileSystemRepresentation) != 0) {
        (void)rename(dstPath.fileSystemRepresentation, oldPath.fileSystemRepresentation);
        return NO;
    }
    if (hasCam && rename(oldCam.fileSystemRepresentation, dstCam.fileSystemRepresentation) != 0) {
        if (hasSide) (void)rename(dstSide.fileSystemRepresentation, oldSide.fileSystemRepresentation);
        (void)rename(dstPath.fileSystemRepresentation, oldPath.fileSystemRepresentation);
        return NO;
    }
    return YES;
}

// Removes regular, non-symlink sidecar files for `videoPath` (never directories or symlinks).
static inline void re_remove_recording_sidecars(NSString *videoPath) {
    if (!videoPath.length) return;
    NSString *paths[2] = { re_layers_sidecar_path(videoPath), re_camera_sidecar_path(videoPath) };
    for (int i = 0; i < 2; i++) {
        if (re_is_regular_file(paths[i])) {
            (void)unlink(paths[i].fileSystemRepresentation);
        }
    }
}

// ---- Parsing ----
static inline int re_hex_nibble(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return 10 + (c - 'a');
    if (c >= 'A' && c <= 'F') return 10 + (c - 'A');
    return -1;
}

static inline void re_parse_hex_rgb(id raw, CGFloat *r, CGFloat *g, CGFloat *b) {
    // Default #FF3B30 matching annot_overlay_mac.m.
    *r = 1.0; *g = 59.0 / 255.0; *b = 48.0 / 255.0;
    if (![raw isKindOfClass:[NSString class]]) return;
    const char *s = [(NSString *)raw UTF8String];
    if (!s || s[0] != '#' || strlen(s) != 7u) return;
    int v[6];
    for (int i = 0; i < 6; i++) {
        v[i] = re_hex_nibble(s[1 + i]);
        if (v[i] < 0) return;
    }
    *r = (CGFloat)((v[0] << 4) | v[1]) / 255.0;
    *g = (CGFloat)((v[2] << 4) | v[3]) / 255.0;
    *b = (CGFloat)((v[4] << 4) | v[5]) / 255.0;
}

static inline NSArray<HexReStroke *> *re_parse_strokes_array(id raw) {
    if (![raw isKindOfClass:[NSArray class]]) return @[];
    NSArray *arr = (NSArray *)raw;
    NSUInteger lim = arr.count > RE_MAX_STROKES ? RE_MAX_STROKES : arr.count;
    NSMutableArray<HexReStroke *> *out = [NSMutableArray arrayWithCapacity:lim];
    NSUInteger totalPts = 0u;
    for (NSUInteger i = 0; i < lim && totalPts < RE_MAX_TOTAL_STROKE_PTS; i++) {
        id item = arr[i];
        if (![item isKindOfClass:[NSDictionary class]]) continue;
        NSDictionary *sd = (NSDictionary *)item;
        id sm = sd[@"start_ms"], em = sd[@"end_ms"];
        if (![sm isKindOfClass:[NSNumber class]] || ![em isKindOfClass:[NSNumber class]]) continue;
        double startSec = [(NSNumber *)sm doubleValue] / 1000.0;
        double endSec = [(NSNumber *)em doubleValue] / 1000.0;
        if (!isfinite(startSec) || !isfinite(endSec) || startSec < 0.0 || endSec <= startSec) continue;

        double liftSec = endSec;
        if ([sd[@"lift_ms"] isKindOfClass:[NSNumber class]]) {
            double lv = [(NSNumber *)sd[@"lift_ms"] doubleValue] / 1000.0;
            if (isfinite(lv)) liftSec = fmax(startSec, fmin(endSec, lv));
        }
        double fadeSec = 0.0;
        if ([sd[@"fade_ms"] isKindOfClass:[NSNumber class]]) {
            double fv = [(NSNumber *)sd[@"fade_ms"] doubleValue] / 1000.0;
            if (isfinite(fv) && fv > 0.0) fadeSec = fmin(endSec - startSec, fv);
        }
        double width = 4.5;
        if ([sd[@"width"] isKindOfClass:[NSNumber class]]) {
            double wv = [(NSNumber *)sd[@"width"] doubleValue];
            if (isfinite(wv) && wv > 0.5) width = fmin(64.0, wv);
        }
        double alpha = 1.0;
        if ([sd[@"alpha"] isKindOfClass:[NSNumber class]]) {
            double av = [(NSNumber *)sd[@"alpha"] doubleValue];
            if (isfinite(av)) alpha = fmax(0.0, fmin(1.0, av));
        }
        BOOL isLaser = [sd[@"tool"] isKindOfClass:[NSString class]] &&
                       [(NSString *)sd[@"tool"] isEqualToString:@"laser"];

        id ptsObj = sd[@"points"];
        if (![ptsObj isKindOfClass:[NSArray class]]) continue;
        NSArray *ptsArr = (NSArray *)ptsObj;
        if (ptsArr.count == 0u) continue;
        NSUInteger rem = RE_MAX_TOTAL_STROKE_PTS - totalPts;
        NSUInteger pLim = ptsArr.count > RE_MAX_STROKE_PTS ? RE_MAX_STROKE_PTS : ptsArr.count;
        if (pLim > rem) pLim = rem;
        NSMutableData *buf = [NSMutableData dataWithCapacity:pLim * sizeof(HexReStrokePt)];
        for (NSUInteger p = 0; p < pLim; p++) {
            id po = ptsArr[p];
            if (![po isKindOfClass:[NSArray class]]) continue;
            NSArray *pa = (NSArray *)po;
            if (pa.count < 2u) continue;
            if (![pa[0] isKindOfClass:[NSNumber class]] || ![pa[1] isKindOfClass:[NSNumber class]]) continue;
            double px = [(NSNumber *)pa[0] doubleValue];
            double py = [(NSNumber *)pa[1] doubleValue];
            if (!isfinite(px) || !isfinite(py)) continue;
            double dtSec = 0.0;
            if (pa.count >= 3u && [pa[2] isKindOfClass:[NSNumber class]]) {
                double dv = [(NSNumber *)pa[2] doubleValue] / 1000.0;
                if (isfinite(dv) && dv > 0.0) dtSec = dv;
            }
            HexReStrokePt pt = { (float)px, (float)py, dtSec };
            [buf appendBytes:&pt length:sizeof(pt)];
        }
        if (buf.length == 0u) continue;
        totalPts += buf.length / sizeof(HexReStrokePt);

        HexReStroke *st = [HexReStroke new];
        st.startSec = startSec;
        st.liftSec = liftSec;
        st.endSec = endSec;
        st.fadeSec = fadeSec;
        st.width = (CGFloat)width;
        st.alpha = (CGFloat)alpha;
        st.isLaser = isLaser;
        CGFloat cr = 1.0, cg = 0.23, cb = 0.19;
        re_parse_hex_rgb(sd[@"color"], &cr, &cg, &cb);
        st.r = cr; st.g = cg; st.b = cb;
        st.pointsData = buf;
        [out addObject:st];
    }
    return out;
}

static inline NSArray<HexReCamSpan *> *re_parse_cam_spans_array(id raw) {
    if (![raw isKindOfClass:[NSArray class]]) return @[];
    NSArray *arr = (NSArray *)raw;
    NSUInteger lim = arr.count > RE_MAX_CAM_SPANS ? RE_MAX_CAM_SPANS : arr.count;
    NSMutableArray<HexReCamSpan *> *out = [NSMutableArray arrayWithCapacity:lim];
    for (NSUInteger i = 0; i < lim; i++) {
        id item = arr[i];
        if (![item isKindOfClass:[NSDictionary class]]) continue;
        NSDictionary *cd = (NSDictionary *)item;
        id sm = cd[@"start_ms"], em = cd[@"end_ms"], cm = cd[@"cam_start_ms"], ro = cd[@"rect"];
        if (![sm isKindOfClass:[NSNumber class]] || ![em isKindOfClass:[NSNumber class]] ||
            ![ro isKindOfClass:[NSDictionary class]]) continue;
        double startSec = [(NSNumber *)sm doubleValue] / 1000.0;
        double endSec = [(NSNumber *)em doubleValue] / 1000.0;
        double camStartSec = [cm isKindOfClass:[NSNumber class]] ? ([(NSNumber *)cm doubleValue] / 1000.0) : 0.0;
        if (!isfinite(startSec) || !isfinite(endSec) || !isfinite(camStartSec)) continue;
        if (startSec < 0.0 || endSec <= startSec || camStartSec < 0.0) continue;

        NSDictionary *rd = (NSDictionary *)ro;
        id xv = rd[@"x"], yv = rd[@"y"], wv = rd[@"w"], hv = rd[@"h"];
        if (![xv isKindOfClass:[NSNumber class]] || ![yv isKindOfClass:[NSNumber class]] ||
            ![wv isKindOfClass:[NSNumber class]] || ![hv isKindOfClass:[NSNumber class]]) continue;
        double x = [(NSNumber *)xv doubleValue], y = [(NSNumber *)yv doubleValue];
        double w = [(NSNumber *)wv doubleValue], h = [(NSNumber *)hv doubleValue];
        if (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h) || w <= 0.0 || h <= 0.0) continue;
        w = fmin(1.0, fmax(0.02, w));
        h = fmin(1.0, fmax(0.02, h));
        x = fmin(1.0 - w, fmax(0.0, x));
        y = fmin(1.0 - h, fmax(0.0, y));

        int shape = 0;
        if ([cd[@"shape"] isKindOfClass:[NSNumber class]]) {
            NSInteger sv = [(NSNumber *)cd[@"shape"] integerValue];
            if (sv >= 0 && sv <= 2) shape = (int)sv;
        }
        HexReCamSpan *sp = [HexReCamSpan new];
        sp.startSec = startSec;
        sp.endSec = endSec;
        sp.camStartSec = camStartSec;
        sp.shape = shape;
        sp.rect = CGRectMake((CGFloat)x, (CGFloat)y, (CGFloat)w, (CGFloat)h);
        [out addObject:sp];
    }
    if (out.count > 1u) {
        [out sortUsingComparator:^NSComparisonResult(HexReCamSpan *a, HexReCamSpan *b) {
            return a.startSec < b.startSec ? NSOrderedAscending
                                           : (a.startSec > b.startSec ? NSOrderedDescending : NSOrderedSame);
        }];
    }
    return out;
}

// ---- Trim-offset filtering & active-at queries ----
static inline NSArray<HexReStroke *> *re_filter_strokes_for_export(
    NSArray<HexReStroke *> *strokes, BOOL enabled, double startSec, double endSec) {
    if (!enabled || strokes.count == 0u || !isfinite(startSec) || !isfinite(endSec)) return @[];
    double s0 = fmax(0.0, startSec);
    double clipDur = endSec - s0;
    if (clipDur <= 0.0) return @[];
    NSMutableArray<HexReStroke *> *out = [NSMutableArray array];
    for (HexReStroke *s in strokes) {
        if (s.pointCount == 0u || s.endSec <= s0 || s.startSec >= s0 + clipDur) continue;
        HexReStroke *cp = [HexReStroke new];
        cp.startSec = s.startSec - s0;
        cp.liftSec = s.liftSec - s0;
        cp.endSec = s.endSec - s0;
        cp.fadeSec = s.fadeSec;
        cp.width = s.width;
        cp.alpha = s.alpha;
        cp.r = s.r; cp.g = s.g; cp.b = s.b;
        cp.isLaser = s.isLaser;
        cp.pointsData = s.pointsData;
        [out addObject:cp];
    }
    return out;
}

static inline NSArray<HexReCamSpan *> *re_filter_cam_spans_for_export(
    NSArray<HexReCamSpan *> *spans, BOOL enabled, double startSec, double endSec) {
    if (!enabled || spans.count == 0u || !isfinite(startSec) || !isfinite(endSec)) return @[];
    double s0 = fmax(0.0, startSec);
    double s1 = endSec;
    if (s1 <= s0) return @[];
    NSMutableArray<HexReCamSpan *> *out = [NSMutableArray array];
    double prevEnd = 0.0;
    for (HexReCamSpan *sp in spans) {
        double a = fmax(sp.startSec, s0);
        double b = fmin(sp.endSec, s1);
        if (b - a <= 0.001) continue;
        double relA = a - s0;
        double relB = b - s0;
        if (relA < prevEnd) {
            double bump = prevEnd - relA;
            relA = prevEnd;
            a += bump;
            if (relB - relA <= 0.001) continue;
        }
        HexReCamSpan *cp = [HexReCamSpan new];
        cp.startSec = relA;
        cp.endSec = relB;
        cp.camStartSec = sp.camStartSec + (a - sp.startSec);
        cp.shape = sp.shape;
        cp.rect = sp.rect;
        [out addObject:cp];
        prevEnd = relB;
    }
    return out;
}

static inline BOOL re_cam_spans_overlap_duration(NSArray<HexReCamSpan *> *spans, double durationSec) {
    if (spans.count == 0u) return NO;
    if (!isfinite(durationSec) || durationSec <= 0.0) return YES;
    for (HexReCamSpan *sp in spans) {
        if (sp.endSec > 0.0 && sp.startSec < durationSec) return YES;
    }
    return NO;
}

static inline HexReCamSpan *re_cam_span_at(NSArray<HexReCamSpan *> *spans, double curSec) {
    if (!isfinite(curSec) || spans.count == 0u) return nil;
    for (HexReCamSpan *sp in spans) {
        if (curSec >= sp.startSec && curSec < sp.endSec) return sp;
        if (sp.startSec > curSec) break;
    }
    return nil;
}

static inline BOOL re_strokes_any_active_at(NSArray<HexReStroke *> *strokes, double curSec) {
    if (!isfinite(curSec) || strokes.count == 0u) return NO;
    for (HexReStroke *s in strokes) {
        if (curSec >= s.startSec && curSec < s.endSec) return YES;
    }
    return NO;
}

// ---- Shared geometry & CoreGraphics rendering (top-left coordinates) ----
static inline CGRect re_video_fit_rect(CGRect box, int videoW, int videoH) {
    CGFloat vw = fmax(1.0, (CGFloat)(videoW > 0 ? videoW : 1));
    CGFloat vh = fmax(1.0, (CGFloat)(videoH > 0 ? videoH : 1));
    CGFloat fit = fmin(box.size.width / vw, box.size.height / vh);
    return CGRectMake(box.origin.x + (box.size.width - vw * fit) * 0.5,
                      box.origin.y + (box.size.height - vh * fit) * 0.5,
                      vw * fit, vh * fit);
}

static inline CGFloat re_cam_corner_radius(int shape, CGRect pipRect, CGFloat scale) {
    CGFloat halfMin = fmin(pipRect.size.width, pipRect.size.height) * 0.5;
    if (shape == 0) return halfMin;
    CGFloat sc = (isfinite(scale) && scale > 0.0) ? scale : 1.0;
    return fmin(RE_CAM_ROUNDED_R_PT * sc, halfMin);
}

static inline CGFloat re_stroke_alpha_at(HexReStroke *s, double curSec) {
    if (!s || curSec < s.startSec || curSec >= s.endSec) return 0.0;
    if (s.fadeSec > 0.0001) {
        double fadeStart = fmax(s.startSec, s.endSec - s.fadeSec);
        if (curSec > fadeStart) {
            double u = fmin(1.0, (curSec - fadeStart) / s.fadeSec);
            return s.alpha * (CGFloat)((1.0 - u) * (1.0 - u));
        }
    }
    return s.alpha;
}

// Draws active ink/laser strokes into `ctx`, which MUST already be in top-left (y-down) space.
static inline void re_draw_strokes_top_left(CGContextRef ctx, CGRect vrect, CGSize refSize,
                                            CGFloat scale, double curSec,
                                            NSArray<HexReStroke *> *strokes) {
    if (!ctx || strokes.count == 0u || vrect.size.width <= 1.0 || vrect.size.height <= 1.0) return;
    double rw = (refSize.width > 0.0 && isfinite(refSize.width)) ? (double)refSize.width : (double)vrect.size.width;
    double rh = (refSize.height > 0.0 && isfinite(refSize.height)) ? (double)refSize.height : (double)vrect.size.height;
    CGFloat sx = vrect.size.width / (CGFloat)fmax(1.0, rw);
    CGFloat sy = vrect.size.height / (CGFloat)fmax(1.0, rh);
    CGFloat sc = (isfinite(scale) && scale > 0.0) ? scale : fmin(sx, sy);

    for (HexReStroke *s in strokes) {
        CGFloat a = re_stroke_alpha_at(s, curSec);
        if (a <= 0.003) continue;
        NSUInteger n = s.pointCount;
        const HexReStrokePt *pts = s.points;
        if (!pts || n == 0u) continue;

        double rel = curSec - s.startSec;
        double minDt = s.isLaser ? (rel - RE_LASER_TAIL_SEC) : -1.0;
        NSUInteger first = n, last = 0u;
        for (NSUInteger i = 0; i < n; i++) {
            if (pts[i].dtSec > rel + 0.001) break;
            if (pts[i].dtSec >= minDt) {
                if (first == n) first = i;
                last = i;
            }
        }
        if (first == n) continue;
        NSUInteger visN = last - first + 1u;
        CGFloat lw = fmax(1.0, s.width * sc);

        CGContextSaveGState(ctx);
        CGContextClipToRect(ctx, vrect);
        if (a < 0.999) {
            CGContextSetAlpha(ctx, a);
            CGContextBeginTransparencyLayer(ctx, NULL);
        }
        if (visN == 1u) {
            CGFloat px = vrect.origin.x + (CGFloat)pts[first].x * sx;
            CGFloat py = vrect.origin.y + (CGFloat)pts[first].y * sy;
            CGContextSetRGBFillColor(ctx, s.r, s.g, s.b, 1.0);
            CGContextFillEllipseInRect(ctx, CGRectMake(px - lw * 0.5, py - lw * 0.5, lw, lw));
        } else {
            CGMutablePathRef path = CGPathCreateMutable();
            CGPoint p0 = CGPointMake(vrect.origin.x + (CGFloat)pts[first].x * sx,
                                     vrect.origin.y + (CGFloat)pts[first].y * sy);
            CGPathMoveToPoint(path, NULL, p0.x, p0.y);
            if (visN == 2u) {
                CGPoint p1 = CGPointMake(vrect.origin.x + (CGFloat)pts[last].x * sx,
                                         vrect.origin.y + (CGFloat)pts[last].y * sy);
                CGPathAddLineToPoint(path, NULL, p1.x, p1.y);
            } else {
                for (NSUInteger i = first + 1u; i < last; i++) {
                    CGPoint cur = CGPointMake(vrect.origin.x + (CGFloat)pts[i].x * sx,
                                              vrect.origin.y + (CGFloat)pts[i].y * sy);
                    CGPoint nxt = CGPointMake(vrect.origin.x + (CGFloat)pts[i + 1u].x * sx,
                                              vrect.origin.y + (CGFloat)pts[i + 1u].y * sy);
                    CGPoint mid = CGPointMake((cur.x + nxt.x) * 0.5, (cur.y + nxt.y) * 0.5);
                    CGPathAddQuadCurveToPoint(path, NULL, cur.x, cur.y, mid.x, mid.y);
                }
                CGPoint pe = CGPointMake(vrect.origin.x + (CGFloat)pts[last].x * sx,
                                         vrect.origin.y + (CGFloat)pts[last].y * sy);
                CGPathAddLineToPoint(path, NULL, pe.x, pe.y);
            }
            CGContextSetLineCap(ctx, kCGLineCapRound);
            CGContextSetLineJoin(ctx, kCGLineJoinRound);
            if (s.isLaser) {
                CGContextSetRGBStrokeColor(ctx, s.r, s.g, s.b, 0.30);
                CGContextSetLineWidth(ctx, lw * 2.6);
                CGContextAddPath(ctx, path);
                CGContextStrokePath(ctx);
                CGContextSetRGBStrokeColor(ctx, s.r, s.g, s.b, 0.90);
                CGContextSetLineWidth(ctx, lw);
                CGContextAddPath(ctx, path);
                CGContextStrokePath(ctx);
                CGContextSetRGBStrokeColor(ctx, 1.0, 0.97, 0.97, 0.95);
                CGContextSetLineWidth(ctx, fmax(1.0, lw * 0.38));
                CGContextAddPath(ctx, path);
                CGContextStrokePath(ctx);
            } else {
                CGContextSetRGBStrokeColor(ctx, s.r, s.g, s.b, 1.0);
                CGContextSetLineWidth(ctx, lw);
                CGContextAddPath(ctx, path);
                CGContextStrokePath(ctx);
            }
            CGPathRelease(path);
        }
        if (a < 0.999) CGContextEndTransparencyLayer(ctx);
        CGContextRestoreGState(ctx);
    }
}

// Draws a 32BGRA camera CVPixelBuffer into `ctx` (MUST be in top-left y-down space inside a
// bottom-left-base CGBitmapContext) clipped to `span.shape` / `span.rect` with aspect-fill,
// subtle drop shadow, 0.5pt white 30% border, and a single horizontal mirror when `mirrored`.
static inline void re_draw_cam_frame_top_left(CGContextRef ctx, CGRect vrect, CGFloat scale,
                                              HexReCamSpan *span, CVPixelBufferRef camBuf,
                                              BOOL mirrored, CGColorSpaceRef cs) {
    if (!ctx || !span || !camBuf || !cs) return;
    CGRect pip = CGRectMake(vrect.origin.x + span.rect.origin.x * vrect.size.width,
                            vrect.origin.y + span.rect.origin.y * vrect.size.height,
                            span.rect.size.width * vrect.size.width,
                            span.rect.size.height * vrect.size.height);
    if (pip.size.width < 2.0 || pip.size.height < 2.0) return;

    size_t cw = CVPixelBufferGetWidth(camBuf), ch = CVPixelBufferGetHeight(camBuf);
    if (cw == 0u || ch == 0u) return;
    CVPixelBufferLockBaseAddress(camBuf, kCVPixelBufferLock_ReadOnly);
    const uint8_t *base = (const uint8_t *)CVPixelBufferGetBaseAddress(camBuf);
    size_t bpr = CVPixelBufferGetBytesPerRow(camBuf);
    const CGBitmapInfo bgra = (CGBitmapInfo)kCGImageAlphaNoneSkipFirst | (CGBitmapInfo)kCGBitmapByteOrder32Little;
    CGContextRef cctx = base ? CGBitmapContextCreate((void *)base, cw, ch, 8, bpr, cs, bgra) : NULL;
    CGImageRef cimg = cctx ? CGBitmapContextCreateImage(cctx) : NULL;
    if (cctx) CGContextRelease(cctx);
    CVPixelBufferUnlockBaseAddress(camBuf, kCVPixelBufferLock_ReadOnly);
    if (!cimg) return;

    CGFloat sc = (isfinite(scale) && scale > 0.0) ? scale : 1.0;
    CGFloat cr = re_cam_corner_radius(span.shape, pip, sc);
    CGPathRef shapePath = (span.shape == 0)
        ? CGPathCreateWithEllipseInRect(pip, NULL)
        : CGPathCreateWithRoundedRect(pip, cr, cr, NULL);

    // Subtle drop shadow behind the PiP (base space is bottom-left, so negative Y is downward).
    CGContextSaveGState(ctx);
    CGFloat shComp[4] = { 0.0, 0.0, 0.0, 0.34 };
    CGColorRef shCol = CGColorCreate(cs, shComp);
    CGContextSetShadowWithColor(ctx, CGSizeMake(0.0, -4.0 * sc), 12.0 * sc, shCol);
    CGContextSetRGBFillColor(ctx, 0.08, 0.08, 0.09, 1.0);
    CGContextAddPath(ctx, shapePath);
    CGContextFillPath(ctx);
    CGColorRelease(shCol);
    CGContextRestoreGState(ctx);

    // Clipped aspect-fill camera frame (unflip Y for CGContextDrawImage; mirror X once if requested).
    CGContextSaveGState(ctx);
    CGContextAddPath(ctx, shapePath);
    CGContextClip(ctx);
    CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
    CGFloat fill = fmax(pip.size.width / (CGFloat)cw, pip.size.height / (CGFloat)ch);
    CGFloat dw = (CGFloat)cw * fill, dh = (CGFloat)ch * fill;
    CGFloat dx = pip.origin.x + (pip.size.width - dw) * 0.5;
    CGFloat dy = pip.origin.y + (pip.size.height - dh) * 0.5;
    if (mirrored) {
        CGContextTranslateCTM(ctx, dx + dw, dy + dh);
        CGContextScaleCTM(ctx, -1.0, -1.0);
    } else {
        CGContextTranslateCTM(ctx, dx, dy + dh);
        CGContextScaleCTM(ctx, 1.0, -1.0);
    }
    CGContextDrawImage(ctx, CGRectMake(0.0, 0.0, dw, dh), cimg);
    CGContextRestoreGState(ctx);
    CGImageRelease(cimg);
    CGPathRelease(shapePath);

    // Subtle 0.5pt white 30% inset border matching cam_pip_mac.m.
    CGFloat bw = fmax(1.0, 0.5 * sc);
    CGRect ir = CGRectInset(pip, bw * 0.5, bw * 0.5);
    if (ir.size.width > 1.0 && ir.size.height > 1.0) {
        CGPathRef bp = (span.shape == 0)
            ? CGPathCreateWithEllipseInRect(ir, NULL)
            : CGPathCreateWithRoundedRect(ir, fmax(0.0, cr - bw * 0.5), fmax(0.0, cr - bw * 0.5), NULL);
        CGContextSaveGState(ctx);
        CGContextSetRGBStrokeColor(ctx, 1.0, 1.0, 1.0, 0.30);
        CGContextSetLineWidth(ctx, bw);
        CGContextAddPath(ctx, bp);
        CGContextStrokePath(ctx);
        CGContextRestoreGState(ctx);
        CGPathRelease(bp);
    }
}

// ---- Live editor preview layer sync (inside unflipped `_stageView.layer`) ----
static inline void re_sync_cam_preview(CALayer *shadowLayer, CALayer *clipLayer,
                                       AVPlayerLayer *camLayer, AVPlayer *camPlayer,
                                       CGRect stageBounds, int videoW, int videoH, CGSize refSize,
                                       NSArray<HexReCamSpan *> *spans, BOOL visCam, BOOL mirrored,
                                       double playheadSec, BOOL playing, double rate,
                                       BOOL forceSeek, BOOL precise) {
    if (!shadowLayer || !clipLayer || !camLayer) return;
    HexReCamSpan *sp = (visCam && camPlayer && stageBounds.size.width > 2.0 && stageBounds.size.height > 2.0)
        ? re_cam_span_at(spans, playheadSec) : nil;
    if (!sp) {
        if (!shadowLayer.hidden) {
            [CATransaction begin];
            [CATransaction setDisableActions:YES];
            shadowLayer.hidden = YES;
            [CATransaction commit];
        }
        if (camPlayer && camPlayer.rate != 0.0f) [camPlayer pause];
        return;
    }
    CGRect vrect = re_video_fit_rect(stageBounds, videoW, videoH);
    CGFloat pw = sp.rect.size.width * vrect.size.width;
    CGFloat ph = sp.rect.size.height * vrect.size.height;
    CGFloat px = vrect.origin.x + sp.rect.origin.x * vrect.size.width;
    CGFloat pyTop = vrect.origin.y + sp.rect.origin.y * vrect.size.height;
    // `_stageView` is a plain (non-flipped) NSView, so convert top-left Y to bottom-left.
    CGFloat py = stageBounds.size.height - (pyTop + ph);
    double rw = (refSize.width > 0.0) ? (double)refSize.width : fmax(1.0, (double)videoW);
    double rh = (refSize.height > 0.0) ? (double)refSize.height : fmax(1.0, (double)videoH);
    CGFloat sc = (CGFloat)fmin((double)vrect.size.width / fmax(1.0, rw),
                               (double)vrect.size.height / fmax(1.0, rh));
    CGRect frame = CGRectMake(px, py, pw, ph);
    CGFloat cr = re_cam_corner_radius(sp.shape, frame, sc);

    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    shadowLayer.hidden = NO;
    shadowLayer.frame = frame;
    shadowLayer.cornerRadius = cr;
    shadowLayer.cornerCurve = (sp.shape == 0) ? kCACornerCurveCircular : kCACornerCurveContinuous;
    clipLayer.frame = CGRectMake(0.0, 0.0, pw, ph);
    clipLayer.cornerRadius = cr;
    clipLayer.cornerCurve = shadowLayer.cornerCurve;
    camLayer.bounds = CGRectMake(0.0, 0.0, pw, ph);
    camLayer.position = CGPointMake(pw * 0.5, ph * 0.5);
    camLayer.transform = mirrored ? CATransform3DMakeScale(-1.0, 1.0, 1.0) : CATransform3DIdentity;
    [CATransaction commit];

    double targetSec = sp.camStartSec + fmax(0.0, playheadSec - sp.startSec);
    double curSec = CMTimeGetSeconds(camPlayer.currentTime);
    if (forceSeek || !isfinite(curSec) || fabs(curSec - targetSec) > 0.12) {
        CMTime tol = precise ? kCMTimeZero : CMTimeMakeWithSeconds(0.03, 600);
        [camPlayer seekToTime:CMTimeMakeWithSeconds(targetSec, 600) toleranceBefore:tol toleranceAfter:tol];
    }
    if (playing) {
        if (fabsf(camPlayer.rate - (float)rate) > 0.01f) [camPlayer playImmediatelyAtRate:(float)rate];
    } else if (camPlayer.rate != 0.0f) {
        [camPlayer pause];
    }
}

#endif // HEX_REC_EDITOR_LAYERS_H
