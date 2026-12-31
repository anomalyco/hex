// Capture History v4: thumbnail and blur caches, background loading, and the one inline AVPlayer.
#ifndef HEX_CAPTURE_HISTORY_MEDIA_H
#define HEX_CAPTURE_HISTORY_MEDIA_H
#import "capture_history_types.h"

static inline CGImageRef ch_cg(id img) { return (__bridge CGImageRef)img; }
static inline CGSize ch_cg_size(id img) { return img ? CGSizeMake(CGImageGetWidth(ch_cg(img)), CGImageGetHeight(ch_cg(img))) : CGSizeZero; }
static inline CIContext *ch_ci(void) {
    static CIContext *c; static dispatch_once_t once;
    dispatch_once(&once, ^{ c = [CIContext contextWithOptions:@{ kCIContextCacheIntermediates: @NO }]; });
    return c;
}
static inline CGContextRef ch_bitmap(size_t w, size_t h) CF_RETURNS_RETAINED {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(NULL, w, h, 8, 0, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    return c;
}
// A 3:2 backdrop, covered and blurred by kCoverBlur as thumb cards are, or the image itself softened for hover.
static inline id ch_blur(id img, BOOL cover) {
    CGSize s = ch_cg_size(img);
    if (s.width < 1 || s.height < 1) return nil;
    CGFloat bw = cover ? 144 : fmax(1, round(s.width * fmin(1, 260 / fmax(s.width, s.height))));
    CGFloat bh = cover ? 96 : fmax(1, round(s.height * bw / s.width));
    CGFloat k = cover ? fmax(bw * kCoverScale / s.width, bh * kCoverScale / s.height) : bw / s.width;
    CGAffineTransform t = CGAffineTransformConcat(CGAffineTransformMakeScale(k, k), CGAffineTransformMakeTranslation((bw - s.width * k) / 2, (bh - s.height * k) / 2));
    CIImage *ci = [[[[CIImage imageWithCGImage:ch_cg(img)] imageByApplyingTransform:t] imageByClampingToExtent]
        imageByApplyingGaussianBlurWithSigma:cover ? kCoverBlur * bw / kCardW : kActionBlur];
    return CFBridgingRelease([ch_ci() createCGImage:ci fromRect:CGRectMake(0, 0, bw, bh)]);
}

@interface ChThumb : NSObject { @public id img, cover, soft; CGSize px; uint64_t used; BOOL full; }
@end
@implementation ChThumb @end
static inline ChThumb *ch_thumb_make(id img, CGSize px) {
    ChThumb *t = [ChThumb new];
    t->img = img; t->px = px; t->cover = ch_blur(img, YES);
    return t;
}
static inline BOOL ch_is_video(NSString *p) {
    UTType *u = p.pathExtension.length ? [UTType typeWithFilenameExtension:p.pathExtension] : nil;
    return [u conformsToType:UTTypeAudiovisualContent] && ![u conformsToType:UTTypeAudio];
}
static inline BOOL ch_is_file(NSString *p) {
    struct stat st;
    return p.length && p.isAbsolutePath && stat(p.fileSystemRepresentation, &st) == 0 && S_ISREG(st.st_mode);
}
static inline NSString *ch_media_path(ChItem *it) { return it->preview.length ? it->preview : it->path; }

static inline ChThumb *ch_decode_image(NSString *path, CGFloat maxPx) {
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:path], NULL);
    if (!src) return nil;
    NSDictionary *o = @{ (id)kCGImageSourceCreateThumbnailFromImageAlways: @YES, (id)kCGImageSourceCreateThumbnailWithTransform: @YES,
                         (id)kCGImageSourceShouldCacheImmediately: @YES, (id)kCGImageSourceThumbnailMaxPixelSize: @(maxPx) };
    NSDictionary *pr = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src, 0, NULL));
    CGFloat w = [pr[(id)kCGImagePropertyPixelWidth] doubleValue], h = [pr[(id)kCGImagePropertyPixelHeight] doubleValue];
    if ([pr[(id)kCGImagePropertyOrientation] integerValue] >= 5) { CGFloat t = w; w = h; h = t; }
    id img = CFBridgingRelease(CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)o));
    CFRelease(src);
    return img ? ch_thumb_make(img, w > 0 && h > 0 ? CGSizeMake(w, h) : ch_cg_size(img)) : nil;
}

// Main-thread owned. Loads run on a small operation queue and land here only while `gen` still matches.
@interface ChMedia : NSObject {
@public
    NSMutableDictionary<NSString *, ChThumb *> *thumbs, *fulls;
    NSMutableDictionary<NSString *, NSArray<NSNumber *> *> *probes;
    NSMutableSet<NSString *> *pending, *failed;
    NSMutableDictionary<NSString *, AVAssetImageGenerator *> *gens;
    NSOperationQueue *queue;
    uint64_t gen, tick;
    void (^onLoad)(void);
    BOOL pinnedCache;
}
@end
@implementation ChMedia @end

static inline ChMedia *ch_media_new(void (^onLoad)(void)) {
    ChMedia *m = [ChMedia new];
    m->thumbs = [NSMutableDictionary new]; m->fulls = [NSMutableDictionary new];
    m->probes = [NSMutableDictionary new]; m->pending = [NSMutableSet new]; m->failed = [NSMutableSet new];
    m->gens = [NSMutableDictionary new]; m->onLoad = onLoad;
    m->queue = [NSOperationQueue new]; m->queue.maxConcurrentOperationCount = 3; m->queue.qualityOfService = NSQualityOfServiceUserInitiated;
    return m;
}
static inline void ch_media_clear(ChMedia *m) {
    if (!m) return;
    m->gen++;
    [m->queue cancelAllOperations];
    for (AVAssetImageGenerator *g in m->gens.allValues) [g cancelAllCGImageGeneration];
    for (id c in @[ m->thumbs, m->fulls, m->probes, m->pending, m->failed, m->gens ]) [c removeAllObjects];
    [ch_ci() clearCaches];
}
static inline void ch_media_put(ChMedia *m, NSString *key, ChThumb *t, BOOL full) {
    NSMutableDictionary<NSString *, ChThumb *> *d = full ? m->fulls : m->thumbs;
    NSUInteger cap = full ? 4 : 120;
    if (!m->pinnedCache && d.count >= cap) {
        NSArray *old = [d keysSortedByValueUsingComparator:^NSComparisonResult(ChThumb *a, ChThumb *b) { return a->used < b->used ? NSOrderedAscending : a->used > b->used ? NSOrderedDescending : NSOrderedSame; }];
        [d removeObjectsForKeys:[old subarrayWithRange:NSMakeRange(0, MAX(1, cap / 4))]];
    }
    t->used = ++m->tick; t->full = full;
    d[key] = t;
}
static inline void ch_media_land(ChMedia *m, NSString *key, NSString *pkey, ChThumb *t, BOOL full, uint64_t gen) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (m->gen != gen) return;
        [m->pending removeObject:pkey]; [m->gens removeObjectForKey:pkey];
        if (t) ch_media_put(m, key, t, full);
        else [m->failed addObject:pkey];
        if (m->onLoad) m->onLoad();
    });
}
static inline void ch_media_probe(ChMedia *m, NSString *path, uint64_t gen) {
    if (m->probes[path] || !path.length) return;
    m->probes[path] = @[];
    __weak ChMedia *wm = m;
    [m->queue addOperationWithBlock:^{
        if (!ch_is_file(path)) return;
        AVURLAsset *a = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:path] options:nil];
        [a loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray *atr, NSError *e1) {
            (void)e1;
            [a loadTracksWithMediaType:AVMediaTypeVideo completionHandler:^(NSArray<AVAssetTrack *> *vtr, NSError *e2) {
                (void)e2;
                AVAssetTrack *v = vtr.firstObject;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
                CGSize s = v ? CGSizeApplyAffineTransform(v.naturalSize, v.preferredTransform) : CGSizeZero;
                CMTime dt = v ? v.timeRange.duration : kCMTimeInvalid;
#pragma clang diagnostic pop
                double dur = CMTIME_IS_NUMERIC(dt) ? fmax(0, CMTimeGetSeconds(dt)) : 0;
                if (!v) return;
                NSArray *res = @[ @(atr.count > 0), @(fabs(s.width)), @(fabs(s.height)), @(dur) ];
                dispatch_async(dispatch_get_main_queue(), ^{
                    ChMedia *sm = wm;
                    if (!sm || sm->gen != gen) return;
                    sm->probes[path] = res;
                    if (sm->onLoad) sm->onLoad();
                });
            }];
        }];
    }];
}
static inline void ch_media_load(ChMedia *m, NSString *key, BOOL full) {
    NSString *pkey = full ? [@"full:" stringByAppendingString:key] : key;
    if (m->pinnedCache || [m->pending containsObject:pkey] || [m->failed containsObject:pkey]) return;
    [m->pending addObject:pkey];
    uint64_t gen = m->gen;
    CGFloat maxPx = full ? 2800 : 640;
    if (ch_is_video(key)) {
        if (!ch_is_file(key)) { [m->pending removeObject:pkey]; [m->failed addObject:pkey]; return; }
        AVAssetImageGenerator *g = [AVAssetImageGenerator assetImageGeneratorWithAsset:[AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:key] options:nil]];
        g.appliesPreferredTrackTransform = YES; g.maximumSize = CGSizeMake(maxPx, maxPx);
        m->gens[pkey] = g;
        NSOperationQueue *q = m->queue;
        [g generateCGImageAsynchronouslyForTime:kCMTimeZero completionHandler:^(CGImageRef img, CMTime at, NSError *e) {
            (void)at; (void)e;
            id keep = (__bridge id)img;
            [q addOperationWithBlock:^{ ch_media_land(m, key, pkey, keep ? ch_thumb_make(keep, ch_cg_size(keep)) : nil, full, gen); }];
        }];
        return;
    }
    [m->queue addOperationWithBlock:^{ @autoreleasepool { ch_media_land(m, key, pkey, ch_is_file(key) ? ch_decode_image(key, maxPx) : nil, full, gen); } }];
}
// What there is now, starting whatever load is missing. `full` falls back to the thumbnail meanwhile.
static inline ChThumb *ch_media_get(ChMedia *m, ChItem *it, BOOL full) {
    if (!m || !it || it->kind == CH_OCR) return nil;
    if (it->kind == CH_REC && !m->pinnedCache) {
        ch_media_probe(m, it->path, m->gen);
        NSArray<NSNumber *> *p = m->probes[it->path];
        if (p.count == 4) {
            if (it->audio < 0) it->audio = p[0].intValue;
            if (p[1].doubleValue > 0) it->px = CGSizeMake(p[1].doubleValue, p[2].doubleValue);
            if (!it->durMs) it->durMs = (uint64_t)llround(p[3].doubleValue * 1000);
        }
    }
    NSString *key = ch_media_path(it);
    if (!key.length) return nil;
    ChThumb *t = m->thumbs[key];
    if (!t) ch_media_load(m, key, NO);
    if (full) {
        NSString *fk = it->kind == CH_SHOT && it->path.length ? it->path : key;
        ChThumb *f = m->fulls[fk];
        if (f) t = f;
        else if (![fk isEqualToString:key] || !t || ch_is_video(key) || fmax(t->px.width, t->px.height) > 640) ch_media_load(m, fk, YES);
    }
    if (t) {
        t->used = ++m->tick;
        if (it->px.width <= 0 || (t->full && it->kind == CH_SHOT)) it->px = t->px;
    }
    return t;
}
static inline id ch_thumb_soft(ChThumb *t) { if (t && !t->soft) t->soft = ch_blur(t->img, NO); return t ? t->soft : nil; }

// ---- Player ----
@interface ChPassView : NSView
@end
@implementation ChPassView
- (NSView *)hitTest:(NSPoint)p { (void)p; return nil; }
@end

@interface ChPlayer : NSObject {
@public
    AVPlayer *av;
    AVPlayerLayer *layer;
    NSView *clip, *host; // `clip` bounds what shows; `host` holds the video inside it
    id tick, end;
    NSString *ident;
    double pos, dur, vol;
    BOOL playing, muted, scrubbing, headless;
    void (^onTick)(void);
}
@end
@implementation ChPlayer @end

static inline ChPlayer *ch_player_new(void) { ChPlayer *p = [ChPlayer new]; p->vol = 1.0; return p; }
static inline void ch_player_stop(ChPlayer *p) {
    if (!p) return;
    if (p->end) { [NSNotificationCenter.defaultCenter removeObserver:p->end]; p->end = nil; }
    if (p->tick) { [p->av removeTimeObserver:p->tick]; p->tick = nil; }
    [p->av pause]; [p->av replaceCurrentItemWithPlayerItem:nil];
    p->layer.player = nil;
    [p->layer removeFromSuperlayer]; [p->clip removeFromSuperview];
    p->av = nil; p->layer = nil; p->clip = nil; p->host = nil; p->ident = nil;
    p->pos = p->dur = 0; p->playing = p->scrubbing = NO;
}
static inline void ch_player_load(ChPlayer *p, ChItem *it) {
    if (it && [p->ident isEqualToString:it->ident]) { if (p->dur <= 0) p->dur = it->durMs / 1000.0; return; }
    ch_player_stop(p);
    if (!it) return;
    p->ident = it->ident; p->dur = it->durMs / 1000.0;
    if (p->headless || !ch_is_file(it->path)) return;
    AVPlayerItem *item = [AVPlayerItem playerItemWithURL:[NSURL fileURLWithPath:it->path]];
    p->av = [AVPlayer playerWithPlayerItem:item];
    p->av.actionAtItemEnd = AVPlayerActionAtItemEndPause; p->av.muted = p->muted; p->av.volume = p->vol;
    p->clip = [[ChPassView alloc] initWithFrame:NSZeroRect]; p->clip.wantsLayer = YES; p->clip.layer.masksToBounds = YES;
    p->host = [[ChPassView alloc] initWithFrame:NSZeroRect]; p->host.wantsLayer = YES;
    p->host.layer.masksToBounds = YES; p->host.layer.cornerCurve = kCACornerCurveContinuous;
    p->layer = [AVPlayerLayer playerLayerWithPlayer:p->av];
    p->layer.videoGravity = AVLayerVideoGravityResizeAspect;
    [p->host.layer addSublayer:p->layer]; [p->clip addSubview:p->host];
    __weak ChPlayer *wp = p;
    p->tick = [p->av addPeriodicTimeObserverForInterval:CMTimeMake(1, 30) queue:dispatch_get_main_queue() usingBlock:^(CMTime t) {
        ChPlayer *s = wp;
        if (!s || !s->av) return;
        CMTime d = s->av.currentItem.duration;
        if (CMTIME_IS_NUMERIC(d) && CMTimeGetSeconds(d) > 0) s->dur = CMTimeGetSeconds(d);
        double v = CMTimeGetSeconds(t);
        if (s->playing && !s->scrubbing && isfinite(v)) s->pos = v;
        if (s->onTick) s->onTick();
    }];
    p->end = [NSNotificationCenter.defaultCenter addObserverForName:AVPlayerItemDidPlayToEndTimeNotification object:item queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n) {
        (void)n; ChPlayer *s = wp;
        if (!s) return;
        s->playing = NO; s->pos = s->dur;
        if (s->onTick) s->onTick();
    }];
}
static inline void ch_player_seek(ChPlayer *p, double sec, BOOL precise) {
    p->pos = fmax(0, fmin(p->dur, sec));
    CMTime tol = precise ? kCMTimeZero : CMTimeMakeWithSeconds(0.05, 600);
    [p->av seekToTime:CMTimeMakeWithSeconds(p->pos, 600) toleranceBefore:tol toleranceAfter:tol];
}
static inline void ch_player_toggle(ChPlayer *p) {
    if (!p->ident || (!p->av && !p->headless)) return;
    if (p->playing) { [p->av pause]; p->playing = NO; return; }
    if (p->pos >= p->dur - 0.05) ch_player_seek(p, 0, YES);
    [p->av play]; p->playing = YES;
}
static inline void ch_player_audio(ChPlayer *p, double vol, BOOL muted) {
    p->vol = hg_unit(vol); p->muted = muted; p->av.volume = p->vol; p->av.muted = muted;
}
static inline double ch_player_frac(ChPlayer *p) { return p && p->dur > 0 ? hg_unit(p->pos / p->dur) : 0; }

#ifdef HEX_PARITY_SNAPSHOT
// ---- Synthetic captures for snapshots: drawn in memory, nothing read from disk ----
static inline void ch_mock(CGContextRef c, CGFloat x, CGFloat y, CGFloat w, CGFloat h, CGFloat r, uint32_t col, CGFloat a) {
    hg_fill(c, CGRectMake(x, y, w, h), r, hg_rgba(col, a));
}
// kind 0 editor, 1 light settings, 2 phone, 3 slide, 4 wide pill, 5 chart, 6 annotate, 7 terminal, 8 palette
static inline id ch_mock_image(int kind, int W, int H) {
    CGContextRef c = ch_bitmap(W, H);
    CGContextTranslateCTM(c, 0, H); CGContextScaleCTM(c, 1, -1);
    BOOL dark = kind == 0 || kind == 3 || kind == 7 || kind == 4;
    uint32_t bg = dark ? 0x16161A : 0xFAFAFB, fg = dark ? 0xFFFFFF : 0x1A1A1E;
    static const uint32_t acc[] = { 0x7C9CF5, 0x34C759, 0xE58A4A, 0xC779D0, 0xF2C14E, 0x3FB8AF, 0xE5484D, 0x8BD17C };
    CGFloat u = fmin(W, H) / 100.0;
    ch_mock(c, 0, 0, W, H, 0, bg, 1);
    if (kind == 8) {
        CGGradientRef g = hg_gradient(@[ hg_rgba(0xD97742, 1), hg_rgba(0x7A3E2E, 1) ]);
        CGContextDrawLinearGradient(c, g, CGPointZero, CGPointMake(W, H), 0); CGGradientRelease(g);
        uint32_t sw[] = { 0x1C1B1A, 0xE5C07B, 0x2B7A78, 0xF3E9DC };
        for (int i = 0; i < 4; i++) ch_mock(c, W * (0.12 + 0.2 * i), H * 0.25, W * 0.16, H * 0.5, 4 * u, sw[i], 1);
    } else if (kind == 2) {
        CGGradientRef g = hg_gradient(@[ hg_rgba(0xF0A35E, 1), hg_rgba(0xB5476B, 1) ]);
        CGContextDrawLinearGradient(c, g, CGPointZero, CGPointMake(W, H), 0); CGGradientRelease(g);
        ch_mock(c, 35 * u, 5 * u, 30 * u, 9 * u, 4.5 * u, 0x000000, 1);
        ch_mock(c, 25 * u, 28 * u, 50 * u, 16 * u, 4 * u, 0xFFFFFF, 0.9);
        for (int i = 0; i < 4; i++) {
            ch_mock(c, 8 * u, (60 + i * 26) * u, 84 * u, 22 * u, 6 * u, 0xFFFFFF, 0.28);
            ch_mock(c, 14 * u, (66 + i * 26) * u, (50 - i * 7) * u, 4 * u, 2 * u, 0xFFFFFF, 0.9);
            ch_mock(c, 14 * u, (73 + i * 26) * u, 34 * u, 3 * u, 1.5 * u, 0xFFFFFF, 0.55);
        }
        ch_mock(c, 8 * u, H - 30 * u, 84 * u, 22 * u, 8 * u, 0xFFFFFF, 0.3);
    } else if (kind == 3) {
        ch_mock(c, 0, 0, W, H, 0, 0x23343F, 1);
        ch_mock(c, 14 * u, 22 * u, 70 * u, 8 * u, 3 * u, 0xFFFFFF, 0.92);
        ch_mock(c, 14 * u, 36 * u, 48 * u, 5 * u, 2 * u, 0xFFFFFF, 0.5);
        for (int i = 0; i < 3; i++) {
            ch_mock(c, (14 + i * 50) * u, 52 * u, 44 * u, 30 * u, 4 * u, 0xFFFFFF, 0.1);
            ch_mock(c, (19 + i * 50) * u, 58 * u, 10 * u, 10 * u, 5 * u, acc[i + 3], 1);
        }
    } else if (kind == 4) {
        ch_mock(c, 0, 0, W, H, 0, 0x2A2A30, 1);
        for (int i = 0; i < 5; i++) {
            CGFloat x = W * (0.06 + 0.18 * i);
            if (!i) ch_mock(c, x, H * 0.25, W * 0.16, H * 0.5, H * 0.25, 0xFFFFFF, 0.16);
            ch_mock(c, x + W * 0.03, H * 0.45, W * 0.1, H * 0.1, H * 0.05, 0xFFFFFF, 0.8);
        }
    } else if (kind == 5) {
        ch_mock(c, 10 * u, 10 * u, 50 * u, 6 * u, 2 * u, fg, 0.85);
        for (int i = 0; i < 9; i++) {
            CGFloat h = (20 + 34 * fabs(sin(i * 0.9 + 0.4))) * u;
            ch_mock(c, (12 + i * 12.5) * u, 88 * u - h, 8 * u, h, 2 * u, acc[i % 3 ? 5 : 2], 1);
        }
    } else {
        BOOL side = kind != 7;
        CGFloat x0 = side ? 40 * u : 10 * u;
        if (side) {
            ch_mock(c, 0, 0, 32 * u, H, 0, fg, 0.05);
            for (int i = 0; i < 7; i++) ch_mock(c, 5 * u, (14 + i * 9) * u, (14 + (i * 5) % 8) * u, 3.5 * u, 1.5 * u, i == 2 ? acc[kind] : fg, i == 2 ? 1 : 0.3);
        }
        ch_mock(c, 0, 0, W, 8 * u, 0, fg, 0.06);
        for (int i = 0; i < 3; i++) ch_mock(c, (4 + i * 5) * u, 2.5 * u, 3 * u, 3 * u, 1.5 * u, (uint32_t[]){ 0xFF5F57, 0xFEBC2E, 0x28C840 }[i], 1);
        if (kind == 0 || kind == 7) {
            for (int i = 0; i < 13; i++) {
                CGFloat x = x0 + (kind ? 0 : (i % 4 ? (i % 3 + 1) * 5 * u : 0)), y = (15 + i * 6.4) * u;
                for (int k = 0; k < 4 - i % 3; k++) {
                    CGFloat w = (8 + ((i * 7 + k * 13) % 20)) * u;
                    ch_mock(c, x, y, fmin(w, W - x - 6 * u), 3 * u, 1.5 * u, k % 2 ? fg : acc[(i + k + kind) % 8], k % 2 ? 0.45 : 0.85);
                    x += w + 3 * u;
                }
            }
        } else {
            ch_mock(c, x0, 15 * u, 44 * u, 6 * u, 2 * u, fg, 0.85);
            for (int i = 0; i < 4; i++) {
                CGFloat y = (30 + i * 16) * u;
                ch_mock(c, x0, y, W - x0 - 10 * u, 13 * u, 3 * u, fg, 0.05);
                ch_mock(c, x0 + 5 * u, y + 5 * u, (26 + i * 6) * u, 3.5 * u, 1.5 * u, fg, 0.5);
                ch_mock(c, W - 28 * u, y + 3.5 * u, 13 * u, 6 * u, 3 * u, i % 2 ? fg : acc[1], i % 2 ? 0.18 : 1);
            }
            if (kind == 6) {
                CGContextSetStrokeColorWithColor(c, hg_rgba(0xE5484D, 1).CGColor); CGContextSetLineWidth(c, 1.6 * u);
                CGContextStrokeEllipseInRect(c, CGRectMake(W - 38 * u, 40 * u, 32 * u, 24 * u));
                CGContextMoveToPoint(c, W - 70 * u, 78 * u); CGContextAddLineToPoint(c, W - 40 * u, 58 * u); CGContextStrokePath(c);
            }
        }
    }
    id img = CFBridgingRelease(CGBitmapContextCreateImage(c));
    CGContextRelease(c);
    return img;
}
static inline int64_t ch_mock_at(int y, int mo, int d, int h, int mi) {
    struct tm t = { .tm_year = y - 1900, .tm_mon = mo - 1, .tm_mday = d, .tm_hour = h, .tm_min = mi, .tm_sec = 12, .tm_isdst = -1 };
    return (int64_t)mktime(&t) * 1000;
}
typedef struct { const char *kind; int mock, w, h, mo, d, hh, mm, kb, sec, bits; const char *text; } ChMock; // bits: 1 private 2 pinned 4 sidecar 8 conflict
static inline NSArray<ChItem *> *ch_mock_items(ChMedia *m) {
    const char *code = "priv fn open_capture_history(mut app: LiveRuntime) -> bool {\n  let win = ui.Window.open(1140.0, 760.0)\n  win.set_glass(true)\n}\nPASS 42 tests (0 failed)";
    const ChMock f[] = {
        { "screenshot", 0, 1440, 900, 12, 30, 14, 38, 1434, 0, 3, code },
        { "annotation", 6, 1280, 800, 12, 30, 14, 31, 2150, 0, 0, "Tighten the gap between the secondary label and the primary pill button." },
        { "ocr", 0, 0, 0, 12, 30, 14, 27, 0, 0, 1, "BLOOD_TOOLCHAIN=local .toolchain/blood test --filter capture_history\nError: expected 1140.0, got 880.0 (line 142)" },
        { "screenshot", 2, 1179, 2556, 12, 30, 14, 24, 980, 0, 1, "Morning brief\nSync active · 98%\nBattery 84% · 14°C" },
        { "recording", 3, 1920, 1080, 12, 30, 14, 12, 18432, 18, 0, "Walkthrough of the floating glass toolbar and how it collapses at narrow widths." },
        { "screenshot", 4, 1040, 300, 12, 30, 14, 9, 118, 0, 1, "All 20  Screenshots 11  Recordings 3" },
        { "screenshot", 1, 1200, 800, 12, 30, 10, 29, 640, 0, 1, "Captures\nKeep screenshot history · On\nRetention · 7 days" },
        { "ocr", 0, 0, 0, 12, 30, 10, 20, 0, 0, 1, "Keep floating glass plates to a handful per frame, and reserve blur-fill backdrops for thumbnails that were blurred ahead of time. The rest of the grid should stay cheap to draw." },
        { "recording", 5, 1920, 1080, 12, 30, 10, 11, 43212, 47, 4, "Release recap with camera bubble and zoom keyframes." },
        { "screenshot", 8, 1500, 1000, 12, 30, 10, 5, 1126, 0, 0, "Warm editorial palette" },
        { "screenshot", 8, 1500, 1000, 12, 29, 17, 42, 1100, 0, 0, "" },
        { "annotation", 6, 1440, 900, 12, 29, 17, 28, 1740, 0, 0, "Keep the dictation pill dark even in light appearance." },
        { "ocr", 0, 0, 0, 12, 29, 17, 19, 0, 0, 9, "{\n  \"mode\": \"idle\",\n  \"sample_rate\": 16000\n}" },
        { "screenshot", 7, 1280, 800, 12, 29, 11, 15, 410, 0, 1, "$ ./scripts/test.sh\nPASS line budget (<=800)\nPASS color-lint audit src --allow 0" },
        { "screenshot", 5, 1360, 850, 12, 28, 15, 48, 480, 0, 0, "Transcription latency\np95 18.4 ms" },
        { "screenshot", 1, 1360, 850, 12, 28, 15, 32, 620, 0, 1, "Board review\nImage OCR host call" },
        { "screenshot", 0, 1360, 850, 12, 28, 15, 20, 720, 0, 1, code },
        { "recording", 3, 1600, 1000, 12, 27, 16, 9, 9625, 12, 0, "" },
        { "screenshot", 8, 1024, 1024, 12, 27, 15, 54, 520, 0, 0, "Garnet swatch study" },
        { "screenshot", 2, 520, 1280, 12, 23, 18, 14, 1331, 0, 0, "Changelog\nGlass & OCR" },
    };
    static NSMutableDictionary *cache;
    if (!cache) cache = [NSMutableDictionary new];
    m->pinnedCache = YES;
    NSMutableArray *out = [NSMutableArray new];
    for (int i = 0; i < (int)(sizeof f / sizeof f[0]); i++) {
        ChMock k = f[i];
        NSString *kind = @(k.kind), *text = @(k.text), *ident = [NSString stringWithFormat:@"m%d", i];
        BOOL rec = [kind isEqualToString:@"recording"], ann = [kind isEqualToString:@"annotation"], ocr = [kind isEqualToString:@"ocr"];
        NSString *name = [NSString stringWithFormat:@"%@ 2026-%02d-%02d %02d.%02d.12%@", ocr ? @"OCR" : kind.capitalizedString, k.mo, k.d, k.hh, k.mm, ocr ? @"" : rec ? @".mp4" : ann ? @"" : @".png"];
        ChItem *it = ch_item_parse(@{ @"id": ident, @"kind": kind, @"name": name, @"path": ocr ? @"" : [@"/mock/" stringByAppendingString:name],
            @"at_ms": @(ch_mock_at(2026, k.mo, k.d, k.hh, k.mm) - (rec ? 1 : 0)), @"size_bytes": @(k.kb * 1024), @"duration_ms": @(k.sec * 1000),
            @"private": @((k.bits & 1) != 0), @"pinned": @((k.bits & 2) != 0), @"sidecar": @((k.bits & 4) != 0), @"conflict": @((k.bits & 8) != 0),
            (rec || ann ? @"summary" : @"ocr"): text, @"ocr_state": @1 });
        if (rec || ann) it->ocrState = 0;
        if (!ocr) {
            NSString *key = [NSString stringWithFormat:@"%d/%d/%d", k.mock, k.w, k.h];
            CGFloat s = fmin(1, 1200.0 / MAX(k.w, k.h));
            ChThumb *t = cache[key] ?: ch_thumb_make(ch_mock_image(k.mock, lround(k.w * s), lround(k.h * s)), CGSizeMake(k.w, k.h));
            cache[key] = t; m->thumbs[it->path] = t; m->fulls[it->path] = t;
            it->px = t->px;
            if (rec) it->audio = k.sec > 12;
        }
        [out addObject:it];
    }
    return out;
}
#endif
#endif
