// Bounded, non-blocking macOS Accessibility reader for Slack desktop huddles
// (`com.tinyspeck.slackmacgap`). Runs strictly on a dedicated background serial
// queue while explicitly started and `AXIsProcessTrusted()` is already true
// (never prompts for Accessibility). Zero business logic: emits compact TSV
// snapshots of matched `p-huddle_peer_tile` `AXCell` nodes for pure Blood.
#import "hex_host.h"
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <string.h>

#define SLACK_BUNDLE_ID          @"com.tinyspeck.slackmacgap"
#define SLACK_TILE_CLASS         @"p-huddle_peer_tile"
#define SLACK_NAME_OVERLAY_CLASS @"p-huddle_peer_tile__name_overlay"
#define SLACK_SPEAKING_CLASS     @"p-huddle_peer_tile__overlay--active_speaker"

#define SLACK_MSG_TIMEOUT_SEC    0.25f
#define SLACK_MAX_STR_UNITS      512u
#define SLACK_MAX_VALUE_CHARS    4096
#define SLACK_MAX_CLASSES        64
#define SLACK_MAX_OVERLAY_NAMES  4u
#define SLACK_MAX_CACHED_TILES   32
#define SLACK_MAX_SNAPSHOT_BYTES 16384u
#define SLACK_RING_CAP           16u

#define SLACK_FULL_MAX_NODES     4000u
#define SLACK_FULL_MAX_DEPTH     80u
#define SLACK_FULL_DEADLINE_NS   400000000ULL

#define SLACK_LEAF_MAX_NODES     512u
#define SLACK_LEAF_MAX_DEPTH     16u
#define SLACK_LEAF_DEADLINE_NS   120000000ULL

#define SLACK_FULL_SWEEP_NS      1000000000ULL
#define SLACK_LEAF_POLL_MS       100ULL
#define SLACK_IDLE_POLL_MS       500ULL
#define SLACK_ABSENT_POLL_MS     1000ULL
#define SLACK_MAX_BACKOFF_MS     2000ULL

typedef struct {
    uint64_t len;
    uint8_t  *bytes;
} SlackSnapSlot;

static pthread_mutex_t       g_ss_mu = PTHREAD_MUTEX_INITIALIZER;
static SlackSnapSlot         g_ss_ring[SLACK_RING_CAP];
static uint32_t              g_ss_head = 0;
static uint32_t              g_ss_count = 0;
static atomic_bool           g_ss_running = false;
static atomic_uint_fast64_t  g_ss_gen = 0;

// Owned exclusively by `slack_speakers_queue()`.
static pid_t                 g_ss_pid = 0;
static AXUIElementRef        g_ss_app = NULL;
static CFArrayRef            g_ss_attrs = NULL;
static bool                  g_ss_web_tree_owed = true;
static AXUIElementRef        g_ss_cache_win = NULL;
static CFMutableArrayRef     g_ss_cache_tiles = NULL;
static uint64_t              g_ss_cache_swept_ns = 0;

static dispatch_queue_t slack_speakers_queue(void) {
    static dispatch_queue_t q = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
            DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.slack-speakers", attr);
    });
    return q;
}

static void ss_ring_clear_locked(void) {
    for (uint32_t i = 0; i < SLACK_RING_CAP; i++) {
        free(g_ss_ring[i].bytes);
        g_ss_ring[i].bytes = NULL;
        g_ss_ring[i].len = 0;
    }
    g_ss_head = 0;
    g_ss_count = 0;
}

static void ss_ring_push(uint64_t gen, const uint8_t *bytes, uint64_t len) {
    if (!bytes || len == 0 || len > SLACK_MAX_SNAPSHOT_BYTES) return;
    uint8_t *copy = (uint8_t *)malloc((size_t)len);
    if (!copy) return;
    memcpy(copy, bytes, (size_t)len);

    pthread_mutex_lock(&g_ss_mu);
    if (atomic_load_explicit(&g_ss_gen, memory_order_acquire) != gen ||
        !atomic_load_explicit(&g_ss_running, memory_order_acquire)) {
        pthread_mutex_unlock(&g_ss_mu);
        free(copy);
        return;
    }
    if (g_ss_count == SLACK_RING_CAP) {
        // Drop oldest unread snapshot so memory stays strictly bounded.
        free(g_ss_ring[g_ss_head].bytes);
        g_ss_ring[g_ss_head].bytes = NULL;
        g_ss_ring[g_ss_head].len = 0;
        g_ss_head = (g_ss_head + 1u) % SLACK_RING_CAP;
        g_ss_count--;
    }
    uint32_t idx = (g_ss_head + g_ss_count) % SLACK_RING_CAP;
    g_ss_ring[idx].bytes = copy;
    g_ss_ring[idx].len = len;
    g_ss_count++;
    pthread_mutex_unlock(&g_ss_mu);
}

static bool ss_is_shell_role(NSString *role) {
    if (!role) return false;
    return [role isEqualToString:@"AXApplication"] ||
           [role isEqualToString:@"AXMenuBar"] ||
           [role isEqualToString:@"AXMenuBarItem"] ||
           [role isEqualToString:@"AXMenu"] ||
           [role isEqualToString:@"AXMenuItem"];
}

// Replaces TSV/record delimiters and control characters with spaces and caps
// length at `max_units` UTF-16 code units without splitting a surrogate pair.
static NSString *ss_sanitize_field(NSString *raw, NSUInteger max_units) {
    if (!raw || raw.length == 0 || max_units == 0) return @"";
    NSUInteger len = raw.length;
    if (len > max_units) {
        len = max_units;
        unichar last = [raw characterAtIndex:len - 1];
        if (last >= 0xD800 && last <= 0xDBFF) len--;
    }
    if (len == 0) return @"";
    NSMutableString *out = [NSMutableString stringWithCapacity:len];
    for (NSUInteger i = 0; i < len; i++) {
        unichar ch = [raw characterAtIndex:i];
        if (ch < 0x20 || ch == 0x7F) {
            [out appendString:@" "];
        } else {
            [out appendFormat:@"%C", ch];
        }
    }
    return out;
}

static bool ss_cf_has_class(CFTypeRef val, NSString *target) {
    if (!val || CFGetTypeID(val) != CFArrayGetTypeID()) return false;
    CFArrayRef arr = (CFArrayRef)val;
    CFIndex count = CFArrayGetCount(arr);
    if (count > SLACK_MAX_CLASSES) count = SLACK_MAX_CLASSES;
    for (CFIndex i = 0; i < count; i++) {
        CFTypeRef item = CFArrayGetValueAtIndex(arr, i);
        if (item && CFGetTypeID(item) == CFStringGetTypeID()) {
            if ([(__bridge NSString *)item isEqualToString:target]) return true;
        }
    }
    return false;
}

static NSString *ss_cf_string(CFTypeRef val) {
    if (!val || CFGetTypeID(val) != CFStringGetTypeID()) return nil;
    NSString *s = (__bridge NSString *)val;
    return s.length > 0 ? s : nil;
}

static int64_t ss_cf_i64(CFTypeRef val) {
    if (!val || CFGetTypeID(val) != CFNumberGetTypeID()) return -1;
    int64_t n = -1;
    if (!CFNumberGetValue((CFNumberRef)val, kCFNumberSInt64Type, &n)) return -1;
    return n;
}

static bool ss_is_tile(NSString *role, CFTypeRef classes_cf) {
    return role && [role isEqualToString:@"AXCell"] && ss_cf_has_class(classes_cf, SLACK_TILE_CLASS);
}

static void ss_append_tile_line(
    NSMutableString *out,
    uint32_t win_idx,
    bool speaking,
    NSString *dom_id,
    NSArray<NSString *> *overlay_names,
    NSString *title,
    NSString *desc
) {
    NSMutableString *joined = [NSMutableString string];
    for (NSUInteger i = 0; i < overlay_names.count && i < SLACK_MAX_OVERLAY_NAMES; i++) {
        NSString *clean = ss_sanitize_field(overlay_names[i], SLACK_MAX_STR_UNITS);
        if (clean.length == 0) continue;
        if (joined.length > 0) [joined appendString:@"\x1f"];
        [joined appendString:clean];
    }
    [out appendFormat:@"T\t%u\t%u\t%@\t%@\t%@\t%@\n",
        win_idx,
        speaking ? 1u : 0u,
        ss_sanitize_field(dom_id, SLACK_MAX_STR_UNITS),
        joined,
        ss_sanitize_field(title, SLACK_MAX_STR_UNITS),
        ss_sanitize_field(desc, SLACK_MAX_STR_UNITS)];
}

static void ss_clear_cache(void) {
    if (g_ss_cache_win) {
        CFRelease(g_ss_cache_win);
        g_ss_cache_win = NULL;
    }
    if (g_ss_cache_tiles) {
        CFRelease(g_ss_cache_tiles);
        g_ss_cache_tiles = NULL;
    }
    g_ss_cache_swept_ns = 0;
}

static void ss_clear_app(void) {
    ss_clear_cache();
    if (g_ss_app) {
        CFRelease(g_ss_app);
        g_ss_app = NULL;
    }
    g_ss_pid = 0;
    g_ss_web_tree_owed = true;
}

static CFArrayRef ss_ensure_attrs(void) {
    if (g_ss_attrs) return g_ss_attrs;
    const void *names[7] = {
        CFSTR("AXRole"),
        CFSTR("AXTitle"),
        CFSTR("AXDescription"),
        CFSTR("AXDOMIdentifier"),
        CFSTR("AXDOMClassList"),
        CFSTR("AXNumberOfCharacters"),
        CFSTR("AXChildren"),
    };
    g_ss_attrs = CFArrayCreate(kCFAllocatorDefault, names, 7, &kCFTypeArrayCallBacks);
    return g_ss_attrs;
}

static bool ss_pid_running(pid_t pid) {
    if (pid <= 0) return false;
    return kill(pid, 0) == 0 || errno != ESRCH;
}

static bool ss_ensure_app(void) {
    if (g_ss_app && !ss_pid_running(g_ss_pid)) ss_clear_app();
    if (!g_ss_app) {
        NSArray<NSRunningApplication *> *apps =
            [NSRunningApplication runningApplicationsWithBundleIdentifier:SLACK_BUNDLE_ID];
        NSRunningApplication *found = nil;
        for (NSRunningApplication *app in apps) {
            if (!app.terminated && app.processIdentifier > 0) {
                found = app;
                break;
            }
        }
        if (!found) return false;
        AXUIElementRef el = AXUIElementCreateApplication(found.processIdentifier);
        if (!el) return false;
        if (AXUIElementSetMessagingTimeout(el, SLACK_MSG_TIMEOUT_SEC) != kAXErrorSuccess) {
            CFRelease(el);
            return false;
        }
        g_ss_app = el;
        g_ss_pid = found.processIdentifier;
        g_ss_web_tree_owed = true;
    }
    if (g_ss_web_tree_owed) {
        AXError err = AXUIElementSetAttributeValue(
            g_ss_app, CFSTR("AXManualAccessibility"), kCFBooleanTrue);
        if (err == kAXErrorSuccess) g_ss_web_tree_owed = false;
    }
    return ss_ensure_attrs() != NULL;
}

static bool ss_window_unavailable(AXUIElementRef win) {
    if (!win) return true;
    CFTypeRef role_cf = NULL;
    if (AXUIElementCopyAttributeValue(win, kAXRoleAttribute, &role_cf) != kAXErrorSuccess || !role_cf) {
        return true;
    }
    bool ok = CFGetTypeID(role_cf) == CFStringGetTypeID();
    CFRelease(role_cf);
    if (!ok) return true;

    CFTypeRef min_cf = NULL;
    if (AXUIElementCopyAttributeValue(win, kAXMinimizedAttribute, &min_cf) == kAXErrorSuccess && min_cf) {
        bool minimized = CFGetTypeID(min_cf) == CFBooleanGetTypeID() && CFBooleanGetValue((CFBooleanRef)min_cf);
        CFRelease(min_cf);
        if (minimized) return true;
    }
    return false;
}

typedef struct {
    uint32_t       nodes;
    uint32_t       max_nodes;
    uint32_t       max_depth;
    uint64_t       deadline_ns;
    bool           cut_short;
    uint32_t       unreadable;
    CFMutableSetRef visited;
} SlackWalkCtx;

static CFArrayRef ss_copy_attrs(AXUIElementRef el, SlackWalkCtx *ctx) {
    if (hex_mac_now_ns() >= ctx->deadline_ns) {
        ctx->cut_short = true;
        return NULL;
    }
    if (ctx->nodes >= ctx->max_nodes) {
        ctx->cut_short = true;
        return NULL;
    }
    ctx->nodes++;
    CFArrayRef vals = NULL;
    AXError err = AXUIElementCopyMultipleAttributeValues(el, g_ss_attrs, 0, &vals);
    if (err != kAXErrorSuccess || !vals || CFArrayGetCount(vals) != 7) {
        if (vals) CFRelease(vals);
        ctx->unreadable++;
        return NULL;
    }
    return vals;
}

// Walks inside a matched `p-huddle_peer_tile` to read active-speaker overlay
// and `AXStaticText` values inside `p-huddle_peer_tile__name_overlay`.
static void ss_walk_tile_subtree(
    AXUIElementRef el,
    uint32_t depth,
    bool in_name_overlay,
    SlackWalkCtx *ctx,
    bool *speaking_out,
    NSMutableArray<NSString *> *names_out
) {
    if (ctx->cut_short) return;
    if (depth > ctx->max_depth) {
        ctx->cut_short = true;
        return;
    }
    if (CFSetContainsValue(ctx->visited, el)) return;
    CFSetAddValue(ctx->visited, el);

    CFArrayRef vals = ss_copy_attrs(el, ctx);
    if (!vals) return;

    NSString *role = ss_cf_string(CFArrayGetValueAtIndex(vals, 0));
    CFTypeRef classes_cf = CFArrayGetValueAtIndex(vals, 4);
    int64_t num_chars = ss_cf_i64(CFArrayGetValueAtIndex(vals, 5));
    CFTypeRef children_cf = CFArrayGetValueAtIndex(vals, 6);

    if (ss_cf_has_class(classes_cf, SLACK_SPEAKING_CLASS)) *speaking_out = true;
    bool now_overlay = in_name_overlay || ss_cf_has_class(classes_cf, SLACK_NAME_OVERLAY_CLASS);

    if (now_overlay && role && [role isEqualToString:@"AXStaticText"] &&
        names_out.count < SLACK_MAX_OVERLAY_NAMES &&
        (num_chars < 0 || num_chars <= SLACK_MAX_VALUE_CHARS)) {
        if (hex_mac_now_ns() >= ctx->deadline_ns) {
            ctx->cut_short = true;
            CFRelease(vals);
            return;
        }
        CFTypeRef val_cf = NULL;
        if (AXUIElementCopyAttributeValue(el, kAXValueAttribute, &val_cf) == kAXErrorSuccess && val_cf) {
            NSString *txt = ss_cf_string(val_cf);
            if (txt) [names_out addObject:[txt copy]];
            CFRelease(val_cf);
        }
    }

    if (!ss_is_shell_role(role) && children_cf && CFGetTypeID(children_cf) == CFArrayGetTypeID()) {
        CFArrayRef children = (CFArrayRef)children_cf;
        CFIndex count = CFArrayGetCount(children);
        for (CFIndex i = 0; i < count && !ctx->cut_short; i++) {
            CFTypeRef item = CFArrayGetValueAtIndex(children, i);
            if (!item || CFGetTypeID(item) != AXUIElementGetTypeID() || CFEqual(item, el)) continue;
            AXUIElementRef child = (AXUIElementRef)item;
            if (AXUIElementSetMessagingTimeout(child, SLACK_MSG_TIMEOUT_SEC) != kAXErrorSuccess) continue;
            ss_walk_tile_subtree(child, depth + 1u, now_overlay, ctx, speaking_out, names_out);
        }
    }
    CFRelease(vals);
}

static bool ss_read_tile(
    AXUIElementRef tile,
    CFArrayRef pre_vals,
    uint32_t win_idx,
    uint32_t depth,
    SlackWalkCtx *ctx,
    NSMutableString *lines_out
) {
    CFArrayRef vals = pre_vals ? (CFArrayRef)CFRetain(pre_vals) : ss_copy_attrs(tile, ctx);
    if (!vals) return false;

    NSString *role = ss_cf_string(CFArrayGetValueAtIndex(vals, 0));
    CFTypeRef classes_cf = CFArrayGetValueAtIndex(vals, 4);
    if (!ss_is_tile(role, classes_cf)) {
        CFRelease(vals);
        return false;
    }
    NSString *title = [ss_cf_string(CFArrayGetValueAtIndex(vals, 1)) copy];
    NSString *desc = [ss_cf_string(CFArrayGetValueAtIndex(vals, 2)) copy];
    NSString *dom_id = [ss_cf_string(CFArrayGetValueAtIndex(vals, 3)) copy];
    bool speaking = ss_cf_has_class(classes_cf, SLACK_SPEAKING_CLASS);
    bool in_overlay = ss_cf_has_class(classes_cf, SLACK_NAME_OVERLAY_CLASS);
    NSMutableArray<NSString *> *names = [NSMutableArray array];

    CFTypeRef children_cf = CFArrayGetValueAtIndex(vals, 6);
    if (children_cf && CFGetTypeID(children_cf) == CFArrayGetTypeID()) {
        CFArrayRef children = (CFArrayRef)children_cf;
        CFIndex count = CFArrayGetCount(children);
        for (CFIndex i = 0; i < count && !ctx->cut_short; i++) {
            CFTypeRef item = CFArrayGetValueAtIndex(children, i);
            if (!item || CFGetTypeID(item) != AXUIElementGetTypeID() || CFEqual(item, tile)) continue;
            AXUIElementRef child = (AXUIElementRef)item;
            if (AXUIElementSetMessagingTimeout(child, SLACK_MSG_TIMEOUT_SEC) != kAXErrorSuccess) continue;
            ss_walk_tile_subtree(child, depth + 1u, in_overlay, ctx, &speaking, names);
        }
    }
    CFRelease(vals);
    if (ctx->cut_short) return false;
    ss_append_tile_line(lines_out, win_idx, speaking, dom_id, names, title, desc);
    return true;
}

static void ss_walk_window(
    AXUIElementRef el,
    uint32_t win_idx,
    uint32_t depth,
    SlackWalkCtx *ctx,
    NSMutableString *lines_out,
    CFMutableArrayRef matched_tiles,
    uint32_t *win_tile_count
) {
    if (ctx->cut_short) return;
    if (depth > ctx->max_depth) {
        ctx->cut_short = true;
        return;
    }
    if (CFSetContainsValue(ctx->visited, el)) return;
    CFSetAddValue(ctx->visited, el);

    CFArrayRef vals = ss_copy_attrs(el, ctx);
    if (!vals) return;

    NSString *role = ss_cf_string(CFArrayGetValueAtIndex(vals, 0));
    CFTypeRef classes_cf = CFArrayGetValueAtIndex(vals, 4);
    if (ss_is_tile(role, classes_cf)) {
        // A tile is never searched for nested tiles (matches Rust Hex `slack.rs`).
        if (ss_read_tile(el, vals, win_idx, depth, ctx, lines_out)) {
            (*win_tile_count)++;
            if (matched_tiles && CFArrayGetCount(matched_tiles) <= SLACK_MAX_CACHED_TILES) {
                CFArrayAppendValue(matched_tiles, el);
            }
        }
        CFRelease(vals);
        return;
    }

    CFTypeRef children_cf = CFArrayGetValueAtIndex(vals, 6);
    if (!ss_is_shell_role(role) && children_cf && CFGetTypeID(children_cf) == CFArrayGetTypeID()) {
        CFArrayRef children = (CFArrayRef)children_cf;
        CFIndex count = CFArrayGetCount(children);
        for (CFIndex i = 0; i < count && !ctx->cut_short; i++) {
            CFTypeRef item = CFArrayGetValueAtIndex(children, i);
            if (!item || CFGetTypeID(item) != AXUIElementGetTypeID() || CFEqual(item, el)) continue;
            AXUIElementRef child = (AXUIElementRef)item;
            if (AXUIElementSetMessagingTimeout(child, SLACK_MSG_TIMEOUT_SEC) != kAXErrorSuccess) continue;
            ss_walk_window(child, win_idx, depth + 1u, ctx, lines_out, matched_tiles, win_tile_count);
        }
    }
    CFRelease(vals);
}

static void ss_add_window_candidate(CFMutableArrayRef out, AXUIElementRef app, CFTypeRef cand) {
    if (!cand || CFGetTypeID(cand) != AXUIElementGetTypeID() || CFEqual(cand, app)) return;
    AXUIElementRef win = (AXUIElementRef)cand;
    if (AXUIElementSetMessagingTimeout(win, SLACK_MSG_TIMEOUT_SEC) != kAXErrorSuccess) return;
    CFIndex n = CFArrayGetCount(out);
    for (CFIndex i = 0; i < n; i++) {
        if (CFEqual(CFArrayGetValueAtIndex(out, i), win)) return;
    }
    CFTypeRef role_cf = NULL;
    if (AXUIElementCopyAttributeValue(win, kAXRoleAttribute, &role_cf) == kAXErrorSuccess && role_cf) {
        bool shell = ss_is_shell_role(ss_cf_string(role_cf));
        CFRelease(role_cf);
        if (shell) return;
    }
    CFArrayAppendValue(out, win);
}

static CFMutableArrayRef ss_copy_windows(AXUIElementRef app) {
    CFMutableArrayRef out = CFArrayCreateMutable(kCFAllocatorDefault, 0, &kCFTypeArrayCallBacks);
    if (!out) return NULL;
    CFStringRef singles[2] = { kAXFocusedWindowAttribute, kAXMainWindowAttribute };
    for (int i = 0; i < 2; i++) {
        CFTypeRef v = NULL;
        if (AXUIElementCopyAttributeValue(app, singles[i], &v) == kAXErrorSuccess && v) {
            ss_add_window_candidate(out, app, v);
            CFRelease(v);
        }
    }
    CFTypeRef list = NULL;
    if (AXUIElementCopyAttributeValue(app, kAXWindowsAttribute, &list) == kAXErrorSuccess && list) {
        if (CFGetTypeID(list) == CFArrayGetTypeID()) {
            CFArrayRef arr = (CFArrayRef)list;
            CFIndex count = CFArrayGetCount(arr);
            for (CFIndex i = 0; i < count; i++) {
                ss_add_window_candidate(out, app, CFArrayGetValueAtIndex(arr, i));
            }
        }
        CFRelease(list);
    }
    return out;
}

static void ss_publish_snapshot(uint64_t gen, uint64_t sample_ns, uint64_t took_ms, NSString *status, NSString *body) {
    NSString *full = body.length > 0
        ? [NSString stringWithFormat:@"S\t%llu\t%llu\t%@\n%@",
            (unsigned long long)sample_ns, (unsigned long long)took_ms, status, body]
        : [NSString stringWithFormat:@"S\t%llu\t%llu\t%@\n",
            (unsigned long long)sample_ns, (unsigned long long)took_ms, status];
    NSData *u8 = [full dataUsingEncoding:NSUTF8StringEncoding];
    if (!u8 || u8.length == 0) return;
    if ((uint64_t)u8.length > SLACK_MAX_SNAPSHOT_BYTES) {
        NSString *cut = [NSString stringWithFormat:@"S\t%llu\t%llu\tcut_short\n",
            (unsigned long long)sample_ns, (unsigned long long)took_ms];
        NSData *cu8 = [cut dataUsingEncoding:NSUTF8StringEncoding];
        if (cu8) ss_ring_push(gen, (const uint8_t *)cu8.bytes, (uint64_t)cu8.length);
        return;
    }
    ss_ring_push(gen, (const uint8_t *)u8.bytes, (uint64_t)u8.length);
}

static bool ss_try_cached_leaf_poll(uint64_t start_ns, NSMutableString *body_out) {
    if (!g_ss_cache_win || !g_ss_cache_tiles) return false;
    if (start_ns < g_ss_cache_swept_ns || (start_ns - g_ss_cache_swept_ns) >= SLACK_FULL_SWEEP_NS) {
        return false;
    }
    if (ss_window_unavailable(g_ss_cache_win)) return false;

    CFMutableSetRef visited = CFSetCreateMutable(kCFAllocatorDefault, 0, &kCFTypeSetCallBacks);
    if (!visited) return false;
    SlackWalkCtx ctx = {
        .nodes = 0,
        .max_nodes = SLACK_LEAF_MAX_NODES,
        .max_depth = SLACK_LEAF_MAX_DEPTH,
        .deadline_ns = start_ns + SLACK_LEAF_DEADLINE_NS,
        .cut_short = false,
        .unreadable = 0,
        .visited = visited,
    };
    CFIndex count = CFArrayGetCount(g_ss_cache_tiles);
    bool all_ok = count > 0;
    for (CFIndex i = 0; i < count; i++) {
        AXUIElementRef tile = (AXUIElementRef)CFArrayGetValueAtIndex(g_ss_cache_tiles, i);
        CFSetAddValue(visited, tile);
        if (!ss_read_tile(tile, NULL, 0u, 0u, &ctx, body_out)) {
            all_ok = false;
            break;
        }
    }
    CFRelease(visited);
    if (!all_ok || ctx.cut_short || ctx.unreadable > 0 || hex_mac_now_ns() >= ctx.deadline_ns) {
        [body_out setString:@""];
        return false;
    }
    return true;
}

static uint64_t ss_poll_once(uint64_t gen) {
    if (!AXIsProcessTrusted()) {
        ss_clear_app();
        return SLACK_ABSENT_POLL_MS;
    }
    if (!ss_ensure_app()) {
        return SLACK_ABSENT_POLL_MS;
    }

    uint64_t start_ns = hex_mac_now_ns();
    NSMutableString *body = [NSMutableString string];
    if (ss_try_cached_leaf_poll(start_ns, body)) {
        uint64_t took_ms = (hex_mac_now_ns() - start_ns) / 1000000ULL;
        ss_publish_snapshot(gen, start_ns, took_ms, @"ok", body);
        return SLACK_LEAF_POLL_MS;
    }
    ss_clear_cache();

    start_ns = hex_mac_now_ns();
    CFMutableArrayRef wins = ss_copy_windows(g_ss_app);
    CFIndex win_count = wins ? CFArrayGetCount(wins) : 0;
    if (win_count == 0) {
        if (wins) CFRelease(wins);
        uint64_t took_ms = (hex_mac_now_ns() - start_ns) / 1000000ULL;
        ss_publish_snapshot(gen, start_ns, took_ms, @"no_windows", @"");
        return SLACK_IDLE_POLL_MS;
    }

    CFMutableSetRef visited = CFSetCreateMutable(kCFAllocatorDefault, 0, &kCFTypeSetCallBacks);
    CFMutableArrayRef matched = CFArrayCreateMutable(kCFAllocatorDefault, 0, &kCFTypeArrayCallBacks);
    if (!visited || !matched) {
        if (visited) CFRelease(visited);
        if (matched) CFRelease(matched);
        CFRelease(wins);
        return SLACK_IDLE_POLL_MS;
    }

    SlackWalkCtx ctx = {
        .nodes = 0,
        .max_nodes = SLACK_FULL_MAX_NODES,
        .max_depth = SLACK_FULL_MAX_DEPTH,
        .deadline_ns = start_ns + SLACK_FULL_DEADLINE_NS,
        .cut_short = false,
        .unreadable = 0,
        .visited = visited,
    };
    uint32_t wins_with_tiles = 0;
    CFIndex first_tile_win = -1;
    for (CFIndex i = 0; i < win_count && !ctx.cut_short; i++) {
        AXUIElementRef win = (AXUIElementRef)CFArrayGetValueAtIndex(wins, i);
        uint32_t wcount = 0;
        ss_walk_window(win, (uint32_t)i, 0u, &ctx, body, matched, &wcount);
        if (wcount > 0) {
            wins_with_tiles++;
            if (first_tile_win < 0) first_tile_win = i;
        }
    }
    uint64_t end_ns = hex_mac_now_ns();
    if (end_ns >= ctx.deadline_ns) ctx.cut_short = true;
    uint64_t took_ms = end_ns > start_ns ? (end_ns - start_ns) / 1000000ULL : 0ULL;

    if (ctx.cut_short) {
        ss_publish_snapshot(gen, start_ns, took_ms, @"cut_short", @"");
    } else {
        ss_publish_snapshot(gen, start_ns, took_ms, @"ok", body);
        CFIndex mcount = CFArrayGetCount(matched);
        if (wins_with_tiles == 1 && first_tile_win >= 0 && mcount > 0 && mcount <= SLACK_MAX_CACHED_TILES) {
            g_ss_cache_win = (AXUIElementRef)CFRetain(CFArrayGetValueAtIndex(wins, first_tile_win));
            g_ss_cache_tiles = (CFMutableArrayRef)CFRetain(matched);
            g_ss_cache_swept_ns = end_ns;
        }
    }

    CFRelease(matched);
    CFRelease(visited);
    CFRelease(wins);

    uint64_t base_ms = g_ss_cache_tiles ? SLACK_LEAF_POLL_MS : SLACK_IDLE_POLL_MS;
    if (took_ms > 200ULL) {
        uint64_t backoff = took_ms * 2ULL;
        if (backoff > SLACK_MAX_BACKOFF_MS) backoff = SLACK_MAX_BACKOFF_MS;
        return backoff > base_ms ? backoff : base_ms;
    }
    return base_ms;
}

static void ss_schedule(uint64_t gen, uint64_t delay_ms) {
    dispatch_after(
        dispatch_time(DISPATCH_TIME_NOW, (int64_t)(delay_ms * 1000000ULL)),
        slack_speakers_queue(),
        ^{
            if (atomic_load_explicit(&g_ss_gen, memory_order_acquire) != gen ||
                !atomic_load_explicit(&g_ss_running, memory_order_acquire)) {
                return;
            }
            uint64_t next_ms = SLACK_IDLE_POLL_MS;
            @autoreleasepool {
                next_ms = ss_poll_once(gen);
            }
            if (atomic_load_explicit(&g_ss_gen, memory_order_acquire) == gen &&
                atomic_load_explicit(&g_ss_running, memory_order_acquire)) {
                ss_schedule(gen, next_ms);
            }
        }
    );
}

uint64_t hex_mac_slack_speakers_start(void) {
    pthread_mutex_lock(&g_ss_mu);
    if (atomic_load_explicit(&g_ss_running, memory_order_acquire)) {
        pthread_mutex_unlock(&g_ss_mu);
        return 1u;
    }
    ss_ring_clear_locked();
    uint64_t gen = atomic_fetch_add_explicit(&g_ss_gen, 1u, memory_order_acq_rel) + 1u;
    atomic_store_explicit(&g_ss_running, true, memory_order_release);
    pthread_mutex_unlock(&g_ss_mu);

    ss_schedule(gen, 0ULL);
    return 1u;
}

uint64_t hex_mac_slack_speakers_stop(void) {
    pthread_mutex_lock(&g_ss_mu);
    atomic_store_explicit(&g_ss_running, false, memory_order_release);
    uint64_t gen = atomic_fetch_add_explicit(&g_ss_gen, 1u, memory_order_acq_rel) + 1u;
    ss_ring_clear_locked();
    pthread_mutex_unlock(&g_ss_mu);

    dispatch_async(slack_speakers_queue(), ^{
        if (atomic_load_explicit(&g_ss_gen, memory_order_acquire) == gen) {
            ss_clear_app();
        }
    });
    return 1u;
}

uint64_t hex_mac_slack_speakers_poll(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0u;
    uint64_t n = 0u;
    pthread_mutex_lock(&g_ss_mu);
    if (g_ss_count > 0) {
        SlackSnapSlot slot = g_ss_ring[g_ss_head];
        g_ss_ring[g_ss_head].bytes = NULL;
        g_ss_ring[g_ss_head].len = 0;
        g_ss_head = (g_ss_head + 1u) % SLACK_RING_CAP;
        g_ss_count--;
        if (slot.bytes && slot.len <= out_cap) {
            memcpy(out, slot.bytes, (size_t)slot.len);
            n = slot.len;
        }
        free(slot.bytes);
    }
    pthread_mutex_unlock(&g_ss_mu);
    return n;
}
