// Capture History v4: ABI constants, model, formatting, search, burst grouping, geometry, and the view's
// shared state. Single translation unit; every internal symbol is ch_/Ch/CH_.
#ifndef HEX_CAPTURE_HISTORY_TYPES_H
#define HEX_CAPTURE_HISTORY_TYPES_H

#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreImage/CoreImage.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "hex_host.h"
#import "hex_glass_kit.h"
#import "thumb_stack_geom.h"
#define HG_PANES HexChPanes
#include "hex_glass_panes.h"
#include <pthread.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>

// ---- Host ABI (src/host/capture_history.blood) ----
#define CH_CFG_HISTORY_ENABLED (1ull << 0)
#define CH_CFG_CONFIRM_DELETE (1ull << 1)
#define CH_CFG_DEFAULT_RAIL (1ull << 2)
#define CH_CFG_DEFAULT_INSPECTOR (1ull << 3)
#define CH_CFG_REMEMBER_PANES (1ull << 4)
#define CH_CFG_SAVE_OCR_CAPTURES (1ull << 5)
#define CH_CFG_OCR_MODE_SHIFT 6
#define CH_CFG_OCR_MODE_MASK (3ull << 6)
#define CH_CFG_OCR_INDEXING (1ull << 8)
#define CH_CFG_THEME_SHIFT 9
#define CH_CFG_THEME_MASK (3ull << 9)
enum { CH_STATE_TOAST = 1, CH_STATE_UNDO, CH_STATE_SESSIONS, CH_STATE_SEND, CH_STATE_COPIED, CH_STATE_OCR_RESULT, CH_STATE_EXPORT_DIR };
enum {
    CH_EVT_NONE = 0, CH_EVT_CLOSED, CH_EVT_REFRESH, CH_EVT_COPY, CH_EVT_COPY_OCR, CH_EVT_EXTRACT_OCR, CH_EVT_OPEN_EDIT,
    CH_EVT_PIN, CH_EVT_REVEAL, CH_EVT_SAVE_AS, CH_EVT_DELETE, CH_EVT_UNDO, CH_EVT_DISMISS_UNDO, CH_EVT_SET_SETTING,
    CH_EVT_TRIGGER_CAPTURE, CH_EVT_REQUEST_SESSIONS, CH_EVT_SEND_SESSION, CH_EVT_OPEN_COMP_SETTINGS,
};
// Same values as SeSendStatus in shot_editor_types.h, which can't be imported twice.
enum { CH_SEND_IDLE = 0, CH_SEND_LOADING, CH_SEND_READY, CH_SEND_EMPTY, CH_SEND_DISCONNECTED, CH_SEND_SENDING, CH_SEND_SENT, CH_SEND_FAILED };
enum { CH_OCR_OFF = 0, CH_OCR_ON_DEMAND, CH_OCR_INDEXED };
enum { CH_OCR_IDLE = 0, CH_OCR_DONE, CH_OCR_PENDING };
#define CH_MAX_JSON (256ull << 20)
#define CH_MAX_PAYLOAD (1ull << 20)
#define CH_EVT_QUEUE_CAP 64

// ---- Event queue, shared by every thread ----
typedef struct { uint64_t flags, days, used, cap; } ChConfig;
static pthread_mutex_t g_ch_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_ch_gen = 0;
static int g_ch_open = 0;
static NSMutableArray<NSArray *> *g_ch_events;
static ChConfig g_ch_cfg = { CH_CFG_HISTORY_ENABLED | CH_CFG_DEFAULT_RAIL | CH_CFG_REMEMBER_PANES | (1ull << CH_CFG_OCR_MODE_SHIFT), 7, 0, 512ull << 20 };
static NSArray *g_ch_items;
static NSString *g_ch_export_dir;

static inline void ch_wake(void) {
#ifndef HEX_PARITY_SNAPSHOT
    hex_mac_wake_ui();
#endif
}
static inline void ch_emit(uint64_t act, NSString *payload) {
    NSData *d = [payload ?: @"" dataUsingEncoding:NSUTF8StringEncoding allowLossyConversion:YES] ?: [NSData data];
    pthread_mutex_lock(&g_ch_lock);
    if (!g_ch_events) g_ch_events = [NSMutableArray array];
    while (g_ch_events.count >= CH_EVT_QUEUE_CAP) [g_ch_events removeObjectAtIndex:0];
    [g_ch_events addObject:@[ @(act), d ]];
    pthread_mutex_unlock(&g_ch_lock);
    ch_wake();
}
static inline uint64_t ch_gen_now(void) { pthread_mutex_lock(&g_ch_lock); uint64_t g = g_ch_gen; pthread_mutex_unlock(&g_ch_lock); return g; }
static inline void ch_on_main(void (^blk)(void)) { if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk); }

// ---- Metrics (points) ----
static const CGFloat CH_WIN_W = 1140, CH_WIN_H = 760, CH_MIN_W = 608, CH_MIN_H = 424;
static const CGFloat CH_INSET = 10, CH_PLATE = 38, CH_PLATE_IN = 5, CH_ITEM = 28, CH_PLATE_GAP = 8;
static const CGFloat CH_RAIL_W = 212, CH_INSP_W = 308, CH_DETAILS_W = 248, CH_SETTINGS_W = 412;
static const CGFloat CH_TILE_RATIO = 1.5, CH_TILE_MIN_H = 119, CH_TILE_R = 16, CH_GRID_GAP = 12, CH_CAP_H = 21, CH_SNIP_H = 16;
static const double CH_TOAST_S = 2.4, CH_COPIED_S = 1.6, CH_UNDO_S = 9.0;

enum { CH_SHOT = 0, CH_REC, CH_ANN, CH_OCR };                                  // filter f = kind + 1, 0 = all
enum { CH_SRC_ALL = 0, CH_SRC_PRIVATE, CH_SRC_SAVED, CH_SRC_PINNED };
enum { CH_SHEET_NONE = 0, CH_SHEET_SETTINGS, CH_SHEET_KEYS, CH_SHEET_SEND, CH_SHEET_CONFIRM };
enum { CH_SC_GRID = 0, CH_SC_RAIL, CH_SC_INSP, CH_SC_SHEET, CH_SC_OCR, CH_SC_BOX, CH_SC_COUNT };
// Glass panes, bottom to top. Those from CH_P_UNDO up sit over the live text fields and the modal scrim.
enum { CH_P_LEFT = 0, CH_P_MID, CH_P_NAV, CH_P_SAVE, CH_P_RIGHT, CH_P_TRASH, CH_P_BMID, CH_P_ACTS, CH_P_DETAILS, CH_P_RAIL, CH_P_INSP,
       CH_P_UNDO, CH_P_TOAST, CH_P_SHEET, CH_P_COUNT };
enum { CH_ONLY_ALL = -2, CH_ONLY_BASE = -1, CH_ONLY_SCRIM = 100 };
enum {
    CH_A_NONE = 0, CH_A_BLOCK, CH_A_TILE, CH_A_RAIL, CH_A_INSP, CH_A_SEARCH, CH_A_CLEAR, CH_A_FILTER, CH_A_SOURCE, CH_A_JUMP,
    CH_A_SETTINGS, CH_A_KEYS, CH_A_EXPAND, CH_A_BACK, CH_A_DETAILS, CH_A_STEP, CH_A_COPY, CH_A_COPY_OCR, CH_A_EXTRACT,
    CH_A_EDIT, CH_A_PIN, CH_A_REVEAL, CH_A_SAVE, CH_A_SEND, CH_A_DELETE, CH_A_PLAY, CH_A_MORE, CH_A_PREVIEW,
    CH_A_VID, CH_A_MUTE, CH_A_SEEK, CH_A_VOL, CH_A_ENABLE, CH_A_CAPTURE, CH_A_SHOW_ALL, CH_A_UNDO, CH_A_DISMISS,
    CH_A_SCRIM, CH_A_CLOSE, CH_A_TOGGLE, CH_A_OCRMODE, CH_A_DAYS, CH_A_COMP, CH_A_CONFIRM, CH_A_SEND_ROW, CH_A_SEND_INPUT,
};

// ---- Model ----
@interface ChItem : NSObject {
@public
    NSString *ident, *name, *path, *preview, *summary, *ocr, *clock, *hay, *snippet;
    int kind, ocrState, audio; // audio: -1 unknown
    int64_t atMs, day;
    uint64_t bytes, durMs;
    BOOL priv, pinned, sidecar, conflict, mono, ocrFailed;
    CGSize px;
    NSUInteger chars, lines, words;
}
@end
@implementation ChItem @end

@interface ChBurst : NSObject { @public NSRange range; CGFloat y, bottom; }
@end
@implementation ChBurst @end
@interface ChDay : NSObject { @public NSString *label; NSRange range; NSMutableArray<ChBurst *> *bursts; CGFloat y, bottom; }
@end
@implementation ChDay @end
@interface ChSession : NSObject { @public NSString *sid, *title, *folder; BOOL busy; }
@end
@implementation ChSession @end

static inline NSString *ch_kind_slug(int k) { static NSString *const n[] = { @"screenshot", @"recording", @"annotation", @"ocr" }; return n[k]; }
static inline NSString *ch_filter_label(int f, int style) { // 0 rail, 1 compact, 2 title
    static NSString *const n[3][5] = { { @"All", @"Screenshots", @"Recordings", @"Annotations", @"Text" },
        { @"All", @"Shots", @"Video", @"Notes", @"Text" }, { @"All captures", @"Screenshots", @"Recordings", @"Annotations", @"Text (OCR)" } };
    return n[style][f];
}
static inline NSString *ch_filter_icon(int f) {
    static NSString *const n[] = { @"square.grid.2x2", @"photo", @"video", @"pencil.circle", @"text.viewfinder" };
    return n[f];
}
#define CH_IC_OCR @"text.viewfinder"
#define CH_IC_OPEN @"arrow.up.right.square"
#define CH_IC_EXPAND @"arrow.up.left.and.arrow.down.right"
#define CH_IC_MARK @"@opencode"
static inline NSString *ch_edit_icon(int k) { return k == CH_REC ? @"scissors" : k == CH_ANN ? CH_IC_OPEN : k == CH_OCR ? CH_IC_MARK : @"pencil"; }
static inline NSString *ch_edit_label(int k) { return k == CH_REC ? @"Edit" : k == CH_ANN ? @"Open" : k == CH_OCR ? @"Send" : @"Annotate"; }

// ---- Formatting ----
static inline struct tm ch_tm(int64_t ms) { time_t t = (time_t)(ms / 1000); struct tm out = { 0 }; localtime_r(&t, &out); return out; }
static inline int64_t ch_civil_day(struct tm t) { // days since 1970-01-01 in local civil time
    int64_t y = t.tm_year + 1900, m = t.tm_mon + 1; if (m <= 2) y--;
    int64_t era = (y >= 0 ? y : y - 399) / 400, yoe = y - era * 400;
    return era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * ((m + 9) % 12) + 2) / 5 + t.tm_mday - 1 - 719468;
}
static inline NSString *ch_fmt_clock(int64_t ms) {
    struct tm t = ch_tm(ms);
    return [NSString stringWithFormat:@"%d:%02d %@", t.tm_hour % 12 ?: 12, t.tm_min, t.tm_hour >= 12 ? @"PM" : @"AM"];
}
static inline NSString *ch_fmt_day(int64_t ms, int64_t now) {
    static NSString *const mon[] = { @"Jan", @"Feb", @"Mar", @"Apr", @"May", @"Jun", @"Jul", @"Aug", @"Sep", @"Oct", @"Nov", @"Dec" };
    struct tm t = ch_tm(ms), n = ch_tm(now);
    int64_t d = ch_civil_day(n) - ch_civil_day(t);
    if (d == 0) return @"Today";
    if (d == 1) return @"Yesterday";
    return t.tm_year == n.tm_year ? [NSString stringWithFormat:@"%@ %d", mon[t.tm_mon % 12], t.tm_mday]
                                  : [NSString stringWithFormat:@"%@ %d, %d", mon[t.tm_mon % 12], t.tm_mday, t.tm_year + 1900];
}
static inline NSString *ch_fmt_dur(double sec) {
    long long s = (long long)(isfinite(sec) && sec > 0 ? floor(fmin(sec, 1e9)) : 0);
    return s >= 3600 ? [NSString stringWithFormat:@"%lld:%02lld:%02lld", s / 3600, s / 60 % 60, s % 60] : [NSString stringWithFormat:@"%lld:%02lld", s / 60, s % 60];
}
static inline NSString *ch_fmt_size(uint64_t b, BOOL coarse) {
    double mib = (double)b / 1048576.0;
    if (b < 1024) return [NSString stringWithFormat:@"%llu B", (unsigned long long)b];
    if (b < 1048576) return [NSString stringWithFormat:@"%.0f KB", round((double)b / 1024.0)];
    if (mib < 1024) return [NSString stringWithFormat:(coarse && mib >= 10) ? @"%.0f MB" : @"%.1f MB", coarse && mib >= 10 ? round(mib) : mib];
    return [NSString stringWithFormat:@"%.1f GB", mib / 1024.0];
}
static inline NSString *ch_fmt_quota(uint64_t used, uint64_t cap) {
    double u = (double)used / 1048576.0, c = (double)cap / 1048576.0;
    if (!cap) return ch_fmt_size(used, YES);
    if (c >= 10000) return [NSString stringWithFormat:@"%.1f / %.0f GB", u / 1024.0, c / 1024.0];
    return [NSString stringWithFormat:(u > 0 && u < 10) ? @"%.1f / %.0f MB" : @"%.0f / %.0f MB", u, c];
}
static inline NSString *ch_plural(NSUInteger n, NSString *one, NSString *many) { return [NSString stringWithFormat:@"%lu %@", (unsigned long)n, n == 1 ? one : many]; }
static inline NSString *ch_captures(NSUInteger n) { return ch_plural(n, @"capture", @"captures"); }
static inline NSString *ch_ext(ChItem *it) {
    NSString *e = it->path.pathExtension.lowercaseString;
    if (!e.length) e = it->name.pathExtension.lowercaseString;
    return it->kind == CH_OCR ? @"txt" : e.length ? e : it->kind == CH_REC ? @"mp4" : @"png";
}
static inline NSString *ch_format(ChItem *it) { return it->kind == CH_OCR ? @"Plain text" : it->kind == CH_ANN ? @"Annotation bundle" : ch_ext(it).uppercaseString; }
static inline NSString *ch_storage(ChItem *it) { return it->kind == CH_OCR ? @"Local database" : it->priv ? @"Private archive" : @"Saved file"; }
static inline uint64_t ch_bytes(ChItem *it) { return it->bytes ?: (it->kind == CH_OCR ? [it->ocr lengthOfBytesUsingEncoding:NSUTF8StringEncoding] : 0); }
static inline NSString *ch_save_name(ChItem *it) {
    static NSString *const pre[] = { @"Screenshot", @"Recording", @"Annotation", @"OCR" };
    struct tm t = ch_tm(it->atMs);
    return [NSString stringWithFormat:@"%@ %04d-%02d-%02d %02d.%02d.%02d.%@", pre[it->kind], t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec, ch_ext(it)];
}
static inline BOOL ch_can_save(ChItem *it) { return it->kind == CH_SHOT || it->kind == CH_OCR; }
static inline BOOL ch_can_play(ChItem *it) { return it && it->kind == CH_REC && !it->sidecar; }

// ---- Text analysis ----
static inline BOOL ch_looks_like_code(NSString *s) {
    if (s.length > 2000) s = [s substringWithRange:[s rangeOfComposedCharacterSequencesForRange:NSMakeRange(0, 2000)]];
    double score = 0;
    for (NSString *tok in @[ @"{", @"}", @";", @"=>", @"->", @"()", @"</", @"--", @"::", @" = ", @"==", @"./", @"\n  ", @"\":", @"$ ", @"&&", @"_" ])
        if ([s containsString:tok]) score += 1;
    NSUInteger sym = 0, n = s.length;
    for (NSUInteger i = 0; i < n; i++) { unichar c = [s characterAtIndex:i]; if (c < 128 && strchr("{}[]=<>/\\_$#|`", c) && c) sym++; }
    if (n && (double)sym / n > 0.025) score += 1.5;
    return score >= 1.5;
}
static inline void ch_item_refresh(ChItem *it) {
    NSString *o = it->ocr;
    it->chars = o.length;
    it->lines = o.length ? [o componentsSeparatedByString:@"\n"].count : 0;
    __block NSUInteger w = 0;
    [o enumerateSubstringsInRange:NSMakeRange(0, o.length) options:NSStringEnumerationByWords | NSStringEnumerationSubstringNotRequired
                       usingBlock:^(NSString *s, NSRange a, NSRange b, BOOL *stop) { (void)s; (void)a; (void)b; (void)stop; w++; }];
    it->words = w;
    it->mono = ch_looks_like_code(o);
    it->hay = [NSString stringWithFormat:@"%@ %@ %@ %@ %@ %@", it->name, it->kind == CH_OCR ? o : @"", it->summary, ch_kind_slug(it->kind),
               ch_format(it), ch_ext(it)].lowercaseString;
}

// ---- JSON ----
static inline NSString *ch_jstr(id v) { return [v isKindOfClass:NSString.class] ? v : [v isKindOfClass:NSNumber.class] ? [v stringValue] : @""; }
static inline double ch_jnum(id v) {
    double d = ([v isKindOfClass:NSNumber.class] || [v isKindOfClass:NSString.class]) ? [v doubleValue] : 0;
    return isfinite(d) ? fmin(fmax(d, 0), 9e15) : 0;
}
static inline BOOL ch_jbool(id v) {
    if ([v isKindOfClass:NSNumber.class]) return [v boolValue];
    if ([v isKindOfClass:NSString.class]) return [v length] && ![@[ @"0", @"false" ] containsObject:[v lowercaseString]];
    return [v respondsToSelector:@selector(count)] && [v count] > 0;
}
static inline ChItem *ch_item_parse(NSDictionary *d) {
    if (![d isKindOfClass:NSDictionary.class]) return nil;
    ChItem *it = [ChItem new];
    it->ident = ch_jstr(d[@"id"]);
    NSString *k = ch_jstr(d[@"kind"]).lowercaseString;
    it->kind = -1;
    for (int i = 0; i < 4; i++) if ([k isEqualToString:ch_kind_slug(i)]) it->kind = i;
    if (!it->ident.length || it->kind < 0) return nil;
    it->path = ch_jstr(d[@"path"]); it->preview = ch_jstr(d[@"preview"]);
    it->name = ch_jstr(d[@"name"]); if (!it->name.length) it->name = it->path.lastPathComponent ?: @"";
    it->summary = ch_jstr(d[@"summary"]); it->ocr = ch_jstr(d[@"ocr"]);
    if (it->kind == CH_OCR && !it->ocr.length) { it->ocr = it->summary; it->summary = @""; }
    if (it->kind == CH_OCR && [it->summary isEqualToString:it->ocr]) it->summary = @"";
    if (it->kind == CH_OCR) it->ocr = [it->ocr stringByTrimmingCharactersInSet:NSCharacterSet.newlineCharacterSet];
    it->atMs = (int64_t)fmin(ch_jnum(d[@"at_ms"]), 253402300799000.0);
    it->bytes = (uint64_t)ch_jnum(d[@"size_bytes"]); it->durMs = (uint64_t)ch_jnum(d[@"duration_ms"]);
    it->priv = ch_jbool(d[@"private"]); it->pinned = ch_jbool(d[@"pinned"]);
    it->sidecar = ch_jbool(d[@"sidecar"]); it->conflict = ch_jbool(d[@"conflict"]);
    it->ocrState = (int)fmin(ch_jnum(d[@"ocr_state"]), 2);
    if (it->ocrState == CH_OCR_IDLE && it->ocr.length) it->ocrState = CH_OCR_DONE;
    it->audio = -1;
    it->clock = ch_fmt_clock(it->atMs); it->day = ch_civil_day(ch_tm(it->atMs)); it->snippet = @"";
    ch_item_refresh(it);
    return it;
}
// nil for anything but a JSON array. Bad entries are skipped. Newest first.
static inline NSArray<ChItem *> *ch_parse_items(const uint8_t *json, uint64_t len) {
    if (!json || !len || len > CH_MAX_JSON) return nil;
    id root = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:json length:(NSUInteger)len] options:0 error:nil];
    if (![root isKindOfClass:NSArray.class]) return nil;
    NSMutableArray<ChItem *> *out = [NSMutableArray arrayWithCapacity:[root count]];
    NSMutableSet *seen = [NSMutableSet set];
    for (id d in root) {
        ChItem *it = ch_item_parse(d);
        if (it && ![seen containsObject:it->ident]) { [seen addObject:it->ident]; [out addObject:it]; }
    }
    [out sortWithOptions:NSSortStable usingComparator:^NSComparisonResult(ChItem *a, ChItem *b) {
        return a->atMs > b->atMs ? NSOrderedAscending : a->atMs < b->atMs ? NSOrderedDescending : NSOrderedSame;
    }];
    return out;
}
static inline NSArray<ChSession *> *ch_parse_sessions(NSString *tsv) {
    NSMutableArray *out = [NSMutableArray array];
    for (NSString *line in [tsv componentsSeparatedByString:@"\n"]) {
        NSArray<NSString *> *c = [([line hasSuffix:@"\r"] ? [line substringToIndex:line.length - 1] : line) componentsSeparatedByString:@"\t"];
        if (!c[0].length || out.count >= 500) continue;
        ChSession *s = [ChSession new];
        s->sid = c[0]; s->title = c.count > 1 && c[1].length ? c[1] : c[0]; s->folder = c.count > 2 ? c[2] : @"";
        NSString *b = c.count > 3 ? c[3].lowercaseString : @"";
        s->busy = [b isEqualToString:@"1"] || [b isEqualToString:@"true"];
        [out addObject:s];
    }
    return out;
}

// ---- Config, filtering, search ----
static inline int ch_ocr_mode(ChConfig c) { return (int)MIN((c.flags & CH_CFG_OCR_MODE_MASK) >> CH_CFG_OCR_MODE_SHIFT, 2ull); }
static inline int ch_theme(ChConfig c) { return (int)((c.flags & CH_CFG_THEME_MASK) >> CH_CFG_THEME_SHIFT); }
static inline BOOL ch_has(ChConfig c, uint64_t f) { return (c.flags & f) != 0; }
static inline int ch_filter_count(ChConfig c) { return ch_has(c, CH_CFG_SAVE_OCR_CAPTURES) ? 5 : 4; }
static inline NSString *ch_trim(NSString *s) { return [s ?: @"" stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet]; }
static inline NSArray<NSString *> *ch_terms(NSString *q) {
    NSMutableArray *out = [NSMutableArray array];
    for (NSString *t in [q.lowercaseString componentsSeparatedByCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet])
        if (t.length) [out addObject:t];
    return out;
}
static inline BOOL ch_src_match(ChItem *it, int src) {
    return src == CH_SRC_PRIVATE ? it->priv : src == CH_SRC_SAVED ? !it->priv : src == CH_SRC_PINNED ? it->pinned : YES;
}
// 0 no match, 1 match, 2 matched only through a screenshot's OCR text.
static inline int ch_match(ChItem *it, NSArray<NSString *> *terms, BOOL searchOcr) {
    int r = 1;
    for (NSString *t in terms) {
        if ([it->hay containsString:t]) continue;
        if (!searchOcr || it->kind == CH_OCR || ![it->ocr localizedCaseInsensitiveContainsString:t]) return 0;
        r = 2;
    }
    return r;
}
static inline NSString *ch_snippet(ChItem *it, NSArray<NSString *> *terms) {
    NSString *first = @"";
    for (NSString *raw in [it->ocr componentsSeparatedByCharactersInSet:NSCharacterSet.newlineCharacterSet]) {
        NSString *ln = ch_trim(raw);
        if (!ln.length) continue;
        if (!first.length) first = ln;
        for (NSString *t in terms) {
            NSRange r = [ln rangeOfString:t options:NSCaseInsensitiveSearch];
            if (r.location == NSNotFound) continue;
            if (r.location > 16) ln = [@"…" stringByAppendingString:[ln substringFromIndex:[ln rangeOfComposedCharacterSequenceAtIndex:r.location - 10].location]];
            return ln;
        }
    }
    return first;
}

// ---- Bursts, as captures_day_groups in src/capture/history.blood: 30 min apart or 60 min span breaks,
// then same-day groups under 3 join their nearest neighbour ----
static inline ChBurst *ch_burst(NSUInteger at, NSUInteger n) { ChBurst *b = [ChBurst new]; b->range = NSMakeRange(at, n); return b; }
static inline NSMutableArray<ChBurst *> *ch_bursts(NSArray<ChItem *> *l, NSRange day) {
    NSMutableArray<ChBurst *> *g = [NSMutableArray array];
    NSUInteger s = day.location, end = NSMaxRange(day);
    while (s < end) {
        NSUInteger e = s + 1;
        while (e < end && llabs(l[e - 1]->atMs / 60000 - l[e]->atMs / 60000) <= 30 && llabs(l[s]->atMs / 60000 - l[e]->atMs / 60000) <= 60) e++;
        [g addObject:ch_burst(s, e - s)];
        s = e;
    }
    while (g.count > 1) {
        NSInteger best = -1;
        for (int pass = 0; pass < 2 && best < 0; pass++) {
            int64_t bg = 0;
            for (NSUInteger i = 0; i + 1 < g.count; i++) {
                BOOL a = g[i]->range.length < 3, b = g[i + 1]->range.length < 3;
                if (pass == 0 ? !(a && b) : !(a || b)) continue;
                int64_t gap = llabs(l[NSMaxRange(g[i]->range) - 1]->atMs - l[g[i + 1]->range.location]->atMs);
                if (best < 0 || gap < bg) { best = (NSInteger)i; bg = gap; }
            }
        }
        if (best < 0) break;
        g[(NSUInteger)best]->range.length += g[(NSUInteger)best + 1]->range.length;
        [g removeObjectAtIndex:(NSUInteger)best + 1];
    }
    return g;
}
static inline NSArray<ChDay *> *ch_days(NSArray<ChItem *> *l, int64_t now) {
    NSMutableArray *out = [NSMutableArray array];
    for (NSUInteger s = 0, e; s < l.count; s = e) {
        for (e = s + 1; e < l.count && l[e]->day == l[s]->day; e++) {}
        ChDay *d = [ChDay new];
        d->range = NSMakeRange(s, e - s); d->label = ch_fmt_day(l[s]->atMs, now); d->bursts = ch_bursts(l, d->range);
        [out addObject:d];
    }
    return out;
}

// ---- Geometry ----
static inline int ch_cols(CGFloat w) { return w > 840 ? 4 : w > 665 ? 3 : w > 370 ? 2 : 1; }
static inline BOOL ch_needs_blur(CGSize s) {
    if (s.width <= 0 || s.height <= 0) return NO;
    CGFloat r = s.width / s.height;
    return r < CH_TILE_RATIO * 0.78 || r > CH_TILE_RATIO * 1.38;
}
static inline CGRect ch_aspect(CGSize s, CGRect r, BOOL cover) {
    if (s.width <= 0 || s.height <= 0) return r;
    CGFloat k = cover ? fmax(r.size.width / s.width, r.size.height / s.height) : fmin(r.size.width / s.width, r.size.height / s.height);
    return CGRectMake(CGRectGetMidX(r) - s.width * k / 2, CGRectGetMidY(r) - s.height * k / 2, s.width * k, s.height * k);
}
static inline CGRect ch_R(CGFloat x, CGFloat y, CGFloat w, CGFloat h) { return CGRectMake(x, y, fmax(0, w), fmax(0, h)); }

// The thumb stack's controls on a tile of any size. Laid out in a virtual box `k` times smaller under 190 pt.
typedef struct { CGFloat k; CGSize box; ThumbCardLayout lay; } ChHover;
static inline ChHover ch_hover_geom(CGSize tile) {
    CGFloat k = tile.width < 190 ? fmax(0.6, fmin(0.86, tile.width / 190)) : 1;
    CGSize box = CGSizeMake(tile.width / k, tile.height / k);
    return (ChHover){ k, box, thumbCardLayout(box.width, box.height) };
}
static inline CGRect ch_hover_rect(ChHover h, CGRect tile, CGRect r) {
    return CGRectMake(tile.origin.x + r.origin.x * h.k, tile.origin.y + r.origin.y * h.k, r.size.width * h.k, r.size.height * h.k);
}

typedef struct { CGRect r; int act; NSInteger arg; } ChHit;
#define CH_MAX_HITS 1024

typedef struct {
    CGSize win;
    CGRect pane, plates[CH_P_COUNT], copy, stage, media, field, sendField, liveText, liveClip;
    CGRect bar, mediaClip, scClip[CH_SC_COUNT];
    CGFloat scMax[CH_SC_COUNT], pr[CH_P_COUNT];
    CGFloat top, padX, tileW, tileH, headH, contentH, botTop;
    int cols;
    BOOL rail, railOverlay, insp, inspOverlay, topBar, wrap, compact, searchCircle, narrow;
} ChLayout;

@class ChMedia, ChPlayer;
@interface HexChCanvas : NSView
@property (nonatomic, copy) void (^paint)(CGContextRef ctx);
@end

@interface HexChView : NSView <NSTextFieldDelegate, NSTextViewDelegate> {
@public
    ChConfig cfg;
    ChLayout L;
    ChHit hits[CH_MAX_HITS], hover, press;
    int nhits, filter, source, sheet, sendState, toastKind, drag, fcount[5], scount[4], total, only;
    NSArray<ChItem *> *items, *list;
    NSArray<ChDay *> *days;
    NSArray<NSString *> *terms;
    NSArray<ChSession *> *sessions;
    NSMutableData *tileBuf;
    NSString *query, *selId, *hoverId, *hoverId2, *copiedId, *ocrCopiedId, *sheetId, *deletedId, *toast, *undoName, *sendQuery, *sendMsg, *liveKey;
    NSInteger selIdx, sendSel;
    BOOL snap, dark, railOn, railForced, inspOn, expanded, details, searchFocus, panesTouched, configured, replan, restore, stale;
    CGFloat scroll[CH_SC_COUNT], jumpFrom, jumpTo, trafficRight, trafficY;
    CGRect clip, outer, anchor;
    double scrolledAt, fixedNow, toastEnd, copiedEnd, ocrCopiedEnd, undoEnd, undoTotal, jumpStart;
    int64_t fixedWall;
    ChMedia *media;
    ChPlayer *player;
    HexChPanes *glass, *glassTop;
    HexChCanvas *scrim;
    NSTextField *field, *sendField;
    NSScrollView *textScroll;
    NSView *liveClip;
    NSTrackingArea *track;
    NSTimer *timer;
    uint64_t openGen;
    void (^onClose)(void);
    void (^onTheme)(void);
}
- (void)chMenu:(NSMenuItem *)i;
@end
#endif
