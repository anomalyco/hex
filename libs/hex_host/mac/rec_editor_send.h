// Live OpenCode "Send to" helpers for the native macOS Recording Editor (#4177, #4241).
// Owns session TSV parsing, filtering, 5-row scroll math, the thread-safe event queue
// polled by Blood, unique temp MP4 paths, and compact contact-sheet PNG rendering.
#ifndef HEX_REC_EDITOR_SEND_H
#define HEX_REC_EDITOR_SEND_H

#import "hex_host.h"
#import "rec_editor_media.h"
#import "rec_editor_views.h"
#include <pthread.h>

enum {
    RE_SEND_IDLE = 0,
    RE_SEND_LOADING = 1,
    RE_SEND_READY = 2,
    RE_SEND_FAILED = 3,
};

enum {
    RE_SEND_STATUS_SENDING = 1,
    RE_SEND_STATUS_SENT = 2,
    RE_SEND_STATUS_FAILED = 3,
};

#define RE_SEND_MAX_SESSIONS 500
#define RE_SEND_VISIBLE_ROWS 5
#define RE_SEND_ROW_H 32.0
#define RE_SEND_EVENT_MAX 16384u

// A pending delivery close only fires while the same recording generation is still open.
static inline BOOL re_close_gen_matches(uint64_t scheduled, uint64_t current, uint64_t view) {
    return scheduled != 0 && scheduled == current && scheduled == view;
}

static inline NSString *re_send_utf8(const uint8_t *bytes, uint64_t len) {
    if (!bytes || len == 0) return @"";
    if (len > (1ULL << 22)) return @"";
    NSString *s = [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSUTF8StringEncoding];
    return s ?: @"";
}

static inline NSString *re_send_trim(NSString *s) {
    if (!s.length) return @"";
    static NSCharacterSet *ws = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{ ws = [NSCharacterSet characterSetWithCharactersInString:@" \t\r"]; });
    return [s stringByTrimmingCharactersInSet:ws];
}

static inline NSString *re_send_folder_name(NSString *dir) {
    NSString *d = re_send_trim(dir);
    while (d.length > 1 && ([d hasSuffix:@"/"] || [d hasSuffix:@"\\"])) {
        d = [d substringToIndex:d.length - 1];
    }
    if (!d.length || [d isEqualToString:@"/"] || [d isEqualToString:@"\\"]) return @"";
    NSRange sl = [d rangeOfString:@"/" options:NSBackwardsSearch];
    NSRange bs = [d rangeOfString:@"\\" options:NSBackwardsSearch];
    NSUInteger cut = NSNotFound;
    if (sl.location != NSNotFound && bs.location != NSNotFound) cut = MAX(sl.location, bs.location);
    else if (sl.location != NSNotFound) cut = sl.location;
    else if (bs.location != NSNotFound) cut = bs.location;
    return cut == NSNotFound ? d : [d substringFromIndex:cut + 1];
}

// Parses `id\ttitle\tdirectory[...]\n` rows (compatible with annot_format_capsule_sessions_tsv).
static inline NSArray<NSDictionary<NSString *, NSString *> *> *re_parse_sessions_tsv(NSString *tsv) {
    if (!tsv.length) return @[];
    NSMutableArray<NSDictionary<NSString *, NSString *> *> *out = [NSMutableArray array];
    NSArray<NSString *> *lines = [tsv componentsSeparatedByString:@"\n"];
    for (NSString *raw in lines) {
        if (out.count >= RE_SEND_MAX_SESSIONS) break;
        NSString *line = [raw hasSuffix:@"\r"] ? [raw substringToIndex:raw.length - 1] : raw;
        if (!line.length || [line hasPrefix:@"#"]) continue;
        NSArray<NSString *> *cols = [line componentsSeparatedByString:@"\t"];
        NSString *sid = cols.count >= 1 ? re_send_trim(cols[0]) : @"";
        if (!sid.length) continue;
        NSString *title = cols.count >= 2 ? re_send_trim(cols[1]) : @"";
        NSString *dir = cols.count >= 3 ? re_send_trim(cols[2]) : @"";
        NSString *folder = re_send_folder_name(dir);
        if (!title.length) title = sid;
        [out addObject:@{ @"id": sid, @"name": title, @"folder": folder }];
    }
    return [out copy];
}

static inline NSArray<NSDictionary<NSString *, NSString *> *> *re_filter_send_items(
    NSArray<NSDictionary<NSString *, NSString *> *> *items,
    NSString *query,
    BOOL snapshotMode
) {
    if (snapshotMode || !query.length) return items ?: @[];
    NSString *q = [[query stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet] lowercaseString];
    if (!q.length) return items ?: @[];
    NSMutableArray<NSDictionary<NSString *, NSString *> *> *out = [NSMutableArray array];
    for (NSDictionary<NSString *, NSString *> *d in items) {
        NSString *n = d[@"name"] ?: @"";
        NSString *f = d[@"folder"] ?: @"";
        NSString *hay = f.length ? [[NSString stringWithFormat:@"%@ %@", n, f] lowercaseString] : n.lowercaseString;
        if ([hay containsString:q]) [out addObject:d];
    }
    return out;
}

static inline NSString *re_send_empty_message(int sendState, NSString *query) {
    if (sendState == RE_SEND_LOADING) return @"Looking for sessions…";
    if (sendState == RE_SEND_FAILED) return @"Couldn't reach OpenCode";
    NSString *q = [query stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    return q.length ? @"No sessions match" : @"No OpenCode sessions";
}

static inline CGFloat re_send_max_scroll(NSUInteger count) {
    if (count <= RE_SEND_VISIBLE_ROWS) return 0.0;
    return (CGFloat)(count - RE_SEND_VISIBLE_ROWS) * RE_SEND_ROW_H;
}

static inline CGFloat re_send_clamp_scroll(CGFloat scroll, NSUInteger count) {
    if (!isfinite(scroll) || scroll <= 0.0) return 0.0;
    CGFloat mx = re_send_max_scroll(count);
    return scroll > mx ? mx : scroll;
}

static inline CGFloat re_send_scroll_to_row(CGFloat scroll, int row, NSUInteger count) {
    if (count <= RE_SEND_VISIBLE_ROWS || row <= 0) return 0.0;
    CGFloat top = (CGFloat)row * RE_SEND_ROW_H;
    CGFloat bot = top + RE_SEND_ROW_H;
    CGFloat viewH = (CGFloat)RE_SEND_VISIBLE_ROWS * RE_SEND_ROW_H;
    CGFloat s = re_send_clamp_scroll(scroll, count);
    if (top < s) s = top;
    else if (bot > s + viewH) s = bot - viewH;
    return re_send_clamp_scroll(s, count);
}

// ---- Thread-safe event queue (Recording Editor -> Blood coordinator) ----
static pthread_mutex_t g_re_send_lock = PTHREAD_MUTEX_INITIALIZER;
static BOOL g_re_pend_refresh = NO;
static char g_re_pend_send[RE_SEND_EVENT_MAX];
static size_t g_re_pend_send_len = 0;
static char g_re_pend_pref[RE_SEND_EVENT_MAX];
static size_t g_re_pend_pref_len = 0;
static char g_re_pend_renamed[RE_SEND_EVENT_MAX];
static size_t g_re_pend_renamed_len = 0;
static char g_re_pend_exported[RE_SEND_EVENT_MAX];
static size_t g_re_pend_exported_len = 0;
static char g_re_pend_trash[RE_SEND_EVENT_MAX];
static size_t g_re_pend_trash_len = 0;

static inline void re_send_wake_ui(void) {
#ifndef HEX_PARITY_SNAPSHOT
    hex_mac_wake_ui();
#endif
}

static inline BOOL re_send_has_delim(NSString *s) {
    if (!s.length) return NO;
    NSData *d = [s dataUsingEncoding:NSUTF8StringEncoding];
    if (!d) return YES;
    const uint8_t *b = (const uint8_t *)d.bytes;
    for (NSUInteger i = 0; i < d.length; i++) {
        if (b[i] == '\0' || b[i] == '\t' || b[i] == '\n' || b[i] == '\r') return YES;
    }
    return NO;
}

static inline void re_send_queue_clear(void) {
    pthread_mutex_lock(&g_re_send_lock);
    g_re_pend_refresh = NO;
    g_re_pend_send_len = 0;
    g_re_pend_send[0] = '\0';
    g_re_pend_pref_len = 0;
    g_re_pend_pref[0] = '\0';
    g_re_pend_renamed_len = 0;
    g_re_pend_renamed[0] = '\0';
    g_re_pend_exported_len = 0;
    g_re_pend_exported[0] = '\0';
    g_re_pend_trash_len = 0;
    g_re_pend_trash[0] = '\0';
    pthread_mutex_unlock(&g_re_send_lock);
}

static inline void re_send_queue_refresh(void) {
    pthread_mutex_lock(&g_re_send_lock);
    g_re_pend_refresh = YES;
    pthread_mutex_unlock(&g_re_send_lock);
    re_send_wake_ui();
}

static inline BOOL re_send_queue_delivery(NSString *sessionId, uint64_t durationMs, NSString *videoPath, NSString *sheetPath) {
    if (!sessionId.length || !videoPath.length) return NO;
    NSString *sh = sheetPath ?: @"";
    if (re_send_has_delim(sessionId) || re_send_has_delim(videoPath) || re_send_has_delim(sh)) return NO;
    NSString *line = [NSString stringWithFormat:@"send\t%@\t%llu\t%@\t%@", sessionId, (unsigned long long)durationMs, videoPath, sh];
    NSData *d = [line dataUsingEncoding:NSUTF8StringEncoding];
    if (!d || d.length == 0 || d.length >= RE_SEND_EVENT_MAX) return NO;
    pthread_mutex_lock(&g_re_send_lock);
    memcpy(g_re_pend_send, d.bytes, d.length);
    g_re_pend_send[d.length] = '\0';
    g_re_pend_send_len = d.length;
    pthread_mutex_unlock(&g_re_send_lock);
    re_send_wake_ui();
    return YES;
}

static inline BOOL re_send_queue_export_pref(uint64_t sizeCap, NSString *folder) {
    NSString *dir = folder ?: @"";
    if (re_send_has_delim(dir)) return NO;
    NSString *line = [NSString stringWithFormat:@"pref\t%llu\t%@", (unsigned long long)sizeCap, dir];
    NSData *d = [line dataUsingEncoding:NSUTF8StringEncoding];
    if (!d || d.length == 0 || d.length >= RE_SEND_EVENT_MAX) return NO;
    pthread_mutex_lock(&g_re_send_lock);
    memcpy(g_re_pend_pref, d.bytes, d.length);
    g_re_pend_pref[d.length] = '\0';
    g_re_pend_pref_len = d.length;
    pthread_mutex_unlock(&g_re_send_lock);
    re_send_wake_ui();
    return YES;
}

static inline BOOL re_send_queue_renamed(NSString *oldPath, NSString *newPath) {
    if (!oldPath.length || !newPath.length) return NO;
    if (re_send_has_delim(oldPath) || re_send_has_delim(newPath)) return NO;
    NSString *line = [NSString stringWithFormat:@"renamed\t%@\t%@", oldPath, newPath];
    NSData *d = [line dataUsingEncoding:NSUTF8StringEncoding];
    if (!d || d.length == 0 || d.length >= RE_SEND_EVENT_MAX) return NO;
    pthread_mutex_lock(&g_re_send_lock);
    memcpy(g_re_pend_renamed, d.bytes, d.length);
    g_re_pend_renamed[d.length] = '\0';
    g_re_pend_renamed_len = d.length;
    pthread_mutex_unlock(&g_re_send_lock);
    re_send_wake_ui();
    return YES;
}

static inline BOOL re_send_queue_exported(NSString *path) {
    if (!path.length || re_send_has_delim(path)) return NO;
    NSString *line = [NSString stringWithFormat:@"exported\t%@", path];
    NSData *d = [line dataUsingEncoding:NSUTF8StringEncoding];
    if (!d || d.length == 0 || d.length >= RE_SEND_EVENT_MAX) return NO;
    pthread_mutex_lock(&g_re_send_lock);
    memcpy(g_re_pend_exported, d.bytes, d.length);
    g_re_pend_exported[d.length] = '\0';
    g_re_pend_exported_len = d.length;
    pthread_mutex_unlock(&g_re_send_lock);
    re_send_wake_ui();
    return YES;
}

// Asks Blood to move `path` to the Trash; Blood closes the editor once that succeeds.
static inline BOOL re_send_queue_trash(NSString *path) {
    if (!path.length || re_send_has_delim(path)) return NO;
    NSString *line = [NSString stringWithFormat:@"trash\t%@", path];
    NSData *d = [line dataUsingEncoding:NSUTF8StringEncoding];
    if (!d || d.length == 0 || d.length >= RE_SEND_EVENT_MAX) return NO;
    pthread_mutex_lock(&g_re_send_lock);
    memcpy(g_re_pend_trash, d.bytes, d.length);
    g_re_pend_trash[d.length] = '\0';
    g_re_pend_trash_len = d.length;
    pthread_mutex_unlock(&g_re_send_lock);
    re_send_wake_ui();
    return YES;
}

static inline uint64_t re_send_queue_poll(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0) return 0;
    uint64_t n = 0;
    pthread_mutex_lock(&g_re_send_lock);
    if (g_re_pend_send_len > 0) {
        size_t len = g_re_pend_send_len;
        g_re_pend_send_len = 0;
        if ((uint64_t)len <= cap) {
            memcpy(out, g_re_pend_send, len);
            n = (uint64_t)len;
        }
        g_re_pend_send[0] = '\0';
    } else if (g_re_pend_pref_len > 0) {
        size_t len = g_re_pend_pref_len;
        g_re_pend_pref_len = 0;
        if ((uint64_t)len <= cap) {
            memcpy(out, g_re_pend_pref, len);
            n = (uint64_t)len;
        }
        g_re_pend_pref[0] = '\0';
    } else if (g_re_pend_refresh) {
        static const char kRef[] = "refresh";
        const size_t len = sizeof(kRef) - 1;
        g_re_pend_refresh = NO;
        if ((uint64_t)len <= cap) {
            memcpy(out, kRef, len);
            n = (uint64_t)len;
        }
    } else if (g_re_pend_renamed_len > 0) {
        size_t len = g_re_pend_renamed_len;
        g_re_pend_renamed_len = 0;
        if ((uint64_t)len <= cap) {
            memcpy(out, g_re_pend_renamed, len);
            n = (uint64_t)len;
        }
        g_re_pend_renamed[0] = '\0';
    } else if (g_re_pend_exported_len > 0) {
        size_t len = g_re_pend_exported_len;
        g_re_pend_exported_len = 0;
        if ((uint64_t)len <= cap) {
            memcpy(out, g_re_pend_exported, len);
            n = (uint64_t)len;
        }
        g_re_pend_exported[0] = '\0';
    } else if (g_re_pend_trash_len > 0) {
        size_t len = g_re_pend_trash_len;
        g_re_pend_trash_len = 0;
        if ((uint64_t)len <= cap) {
            memcpy(out, g_re_pend_trash, len);
            n = (uint64_t)len;
        }
        g_re_pend_trash[0] = '\0';
    }
    pthread_mutex_unlock(&g_re_send_lock);
    return n;
}

// ---- Temp output & compact contact-sheet PNG ----
static inline void re_send_remove_file(NSString *path) {
    if (path.length) [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
}

static inline NSURL *re_send_temp_mp4_url(NSString *stem) {
    NSString *dirName = [NSString stringWithFormat:@"hex-rec-send-%@", NSUUID.UUID.UUIDString];
    NSURL *dir = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES] URLByAppendingPathComponent:dirName isDirectory:YES];
    if (![[NSFileManager defaultManager] createDirectoryAtURL:dir withIntermediateDirectories:YES attributes:nil error:nil]) return nil;
    NSString *safe = re_valid_stem(stem) ? stem : @"Hex Recording";
    return [dir URLByAppendingPathComponent:[NSString stringWithFormat:@"%@.mp4", safe]];
}

static inline NSString *re_write_contact_sheet_png(NSArray<HexReFilmFrame *> *frames, double startSec, double endSec) {
    if (!frames.count) return nil;
    NSMutableArray<HexReFilmFrame *> *kept = [NSMutableArray array];
    for (HexReFilmFrame *f in frames) {
        if (f.image && f.timeSec >= startSec - 0.05 && f.timeSec <= endSec + 0.05) [kept addObject:f];
    }
    if (!kept.count) {
        CGImageRef mid = re_nearest_frame(frames, (startSec + endSec) * 0.5);
        if (!mid) return nil;
        [kept addObject:[[HexReFilmFrame alloc] initWithTime:(startSec + endSec) * 0.5 image:mid]];
    }
    const NSUInteger maxCells = 6;
    NSMutableArray<HexReFilmFrame *> *pick = [NSMutableArray arrayWithCapacity:maxCells];
    if (kept.count <= maxCells) {
        [pick addObjectsFromArray:kept];
    } else {
        for (NSUInteger i = 0; i < maxCells; i++) {
            NSUInteger idx = (i * (kept.count - 1)) / (maxCells - 1);
            [pick addObject:kept[idx]];
        }
    }
    NSUInteger n = pick.count;
    NSUInteger cols = n >= 3 ? 3 : n;
    NSUInteger rows = (n + cols - 1) / cols;
    const size_t cellW = 320, cellH = 180, gap = 4;
    const size_t totalW = cols * cellW + (cols - 1) * gap;
    const size_t totalH = rows * cellH + (rows - 1) * gap;
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, totalW, totalH, 8, totalW * 4, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (!ctx) return nil;
    CGContextSetRGBFillColor(ctx, 0.07, 0.07, 0.08, 1.0);
    CGContextFillRect(ctx, CGRectMake(0, 0, (CGFloat)totalW, (CGFloat)totalH));
    for (NSUInteger i = 0; i < n; i++) {
        CGImageRef img = pick[i].image;
        if (!img) continue;
        NSUInteger c = i % cols, r = i / cols;
        CGFloat cx = (CGFloat)(c * (cellW + gap));
        CGFloat cy = (CGFloat)(totalH - (r + 1) * cellH - r * gap);
        CGFloat iw = (CGFloat)CGImageGetWidth(img), ih = (CGFloat)CGImageGetHeight(img);
        if (iw <= 0 || ih <= 0) continue;
        CGFloat sc = fmin((CGFloat)cellW / iw, (CGFloat)cellH / ih);
        CGFloat dw = iw * sc, dh = ih * sc;
        CGContextDrawImage(ctx, CGRectMake(cx + ((CGFloat)cellW - dw) * 0.5, cy + ((CGFloat)cellH - dh) * 0.5, dw, dh), img);
    }
    CGImageRef sheet = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!sheet) return nil;
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:sheet];
    CGImageRelease(sheet);
    NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    if (!png.length) return nil;
    NSString *path = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"hex-rec-sheet-%@.png", NSUUID.UUID.UUIDString]];
    return [png writeToFile:path atomically:YES] ? path : nil;
}

static inline NSTextField *re_send_make_field(id<NSTextFieldDelegate> delegate, BOOL dark) {
    NSTextField *tf = [[NSTextField alloc] initWithFrame:NSZeroRect];
    tf.bordered = NO;
    tf.bezeled = NO;
    tf.drawsBackground = NO;
    tf.focusRingType = NSFocusRingTypeNone;
    tf.font = re_font(13.0, NSFontWeightRegular, NO);
    tf.textColor = re_col(re_palette(dark).textBase);
    tf.placeholderString = @"Search sessions";
    tf.accessibilityLabel = @"Search OpenCode sessions";
    tf.delegate = delegate;
    tf.cell.wraps = NO;
    tf.cell.scrollable = YES;
    return tf;
}

static inline BOOL re_send_scroll_wheel(ReState *st, NSEvent *ev, CGPoint pt, NSUInteger count, BOOL *outDirty) {
    if (outDirty) *outDirty = NO;
    if (st->openPop != RE_POP_SEND || !CGRectContainsPoint(st->pops[0], pt)) return NO;
    CGFloat dy = ev.hasPreciseScrollingDeltas ? ev.scrollingDeltaY : ev.scrollingDeltaY * 16.0;
    CGFloat ns = re_send_clamp_scroll(st->sendScroll - dy, count);
    if (fabs(ns - st->sendScroll) > 0.01) {
        st->sendScroll = ns;
        if (outDirty) *outDirty = YES;
    }
    return YES;
}

static inline void re_send_clamp_selection(ReState *st, NSUInteger count) {
    if (st->sendSelected < 0 || (NSUInteger)st->sendSelected >= count) st->sendSelected = 0;
    st->sendScroll = re_send_clamp_scroll(st->sendScroll, count);
}

static inline NSArray<NSDictionary<NSString *, NSString *> *> *re_send_decode_sessions(
    uint64_t state, const uint8_t *tsv, uint64_t len, int *outState
) {
    int st = (state <= RE_SEND_FAILED) ? (int)state : RE_SEND_FAILED;
    if (outState) *outState = st;
    if (st != RE_SEND_READY) return @[];
    NSArray<NSDictionary<NSString *, NSString *> *> *items = nil;
    @autoreleasepool { items = re_parse_sessions_tsv(re_send_utf8(tsv, len)); }
    return items ?: @[];
}

static inline NSString *re_send_decode_message(const uint8_t *msg, uint64_t len) {
    NSString *text = nil;
    @autoreleasepool { text = re_send_utf8(msg, len); }
    return text ?: @"";
}

static inline void re_send_on_main(void (^block)(void)) {
    if ([NSThread isMainThread]) block();
    else dispatch_async(dispatch_get_main_queue(), block);
}

static inline AVAssetExportSession *re_send_export_temp_async(
    AVAsset *asset, NSArray<AVAssetTrack *> *audioTracks,
    NSInteger micIdx, NSInteger sysIdx, const ReState *st,
    NSArray<HexReLayerEvent *> *layerEvents, NSArray<HexReStroke *> *layerStrokes,
    NSArray<HexReCamSpan *> *camSpans, NSString *camPath, BOOL camMirrored,
    CGSize layerRefSize, NSString *stem, void (^onProgress)(float p),
    void (^onDone)(BOOL ok, NSString *path, NSString *err)
) {
    NSURL *dst = re_send_temp_mp4_url(stem);
    if (!dst) {
        if (onDone) onDone(NO, nil, @"Couldn't create temp file");
        return nil;
    }
    return re_export_recording_with_sidecar_async(
        asset, audioTracks ?: @[], micIdx, st->micOn, st->micPct,
        sysIdx, st->sysOn, st->sysPct, st->trimStartSec, st->trimEndSec,
        0, 3, st->layers, layerEvents, layerStrokes, camSpans, camPath, camMirrored,
        layerRefSize, dst, onProgress, ^(BOOL ok, NSString *err) {
            if (!ok) [[NSFileManager defaultManager] removeItemAtURL:dst.URLByDeletingLastPathComponent error:nil];
            if (onDone) onDone(ok, ok ? dst.path : nil, err);
        }
    );
}

#endif // HEX_REC_EDITOR_SEND_H
