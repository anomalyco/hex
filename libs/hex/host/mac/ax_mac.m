#import "hex_host.h"
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#include <pthread.h>
#include <stdatomic.h>
#include <string.h>
#include <time.h>

static pthread_mutex_t g_ax_mu = PTHREAD_MUTEX_INITIALIZER;
static uint8_t         g_ax_buf[192];
static uint64_t        g_ax_len = 0;
static uint8_t         g_ax_ctx_buf[1024];
static uint64_t        g_ax_ctx_len = 0;
static atomic_uint_fast64_t g_ax_gen = 0;

#define HEX_AX_URL_SLOTS 8u
typedef struct {
    uint64_t token;
    uint64_t len;
    bool     ready;
    uint8_t  buf[1024];
} HexAxUrlSlot;

static pthread_mutex_t g_ax_url_mu = PTHREAD_MUTEX_INITIALIZER;
static HexAxUrlSlot    g_ax_url_slots[HEX_AX_URL_SLOTS];
static atomic_uint_fast64_t g_ax_url_seq = 0;
static atomic_uint_fast64_t g_ax_url_sec_gen = 0;

static pthread_mutex_t g_corr_mu = PTHREAD_MUTEX_INITIALIZER;
static uint8_t         g_corr_buf[1024];
static uint64_t        g_corr_len = 0;
static bool            g_corr_ready = false;
static atomic_uint_fast64_t g_corr_gen = 0;

// Secure input can start after a prefetch, including while an AX IPC is in
// flight. Invalidate both generations before allowing any cached text out.
static bool secure_input(void) {
    if (!IsSecureEventInputEnabled()) return false;
    pthread_mutex_lock(&g_ax_mu);
    atomic_fetch_add(&g_ax_gen, 1);
    g_ax_len = g_ax_ctx_len = 0;
    memset(g_ax_buf, 0, sizeof(g_ax_buf));
    memset(g_ax_ctx_buf, 0, sizeof(g_ax_ctx_buf));
    pthread_mutex_unlock(&g_ax_mu);
    pthread_mutex_lock(&g_ax_url_mu);
    atomic_fetch_add_explicit(&g_ax_url_sec_gen, 1u, memory_order_acq_rel);
    for (uint32_t i = 0; i < HEX_AX_URL_SLOTS; i++) {
        g_ax_url_slots[i].len = 0;
        g_ax_url_slots[i].ready = true;
        memset(g_ax_url_slots[i].buf, 0, sizeof(g_ax_url_slots[i].buf));
    }
    pthread_mutex_unlock(&g_ax_url_mu);
    pthread_mutex_lock(&g_corr_mu);
    atomic_fetch_add(&g_corr_gen, 1);
    g_corr_len = 0;
    g_corr_ready = true; // Complete an outstanding poll with an empty result.
    memset(g_corr_buf, 0, sizeof(g_corr_buf));
    pthread_mutex_unlock(&g_corr_mu);
    return true;
}

static dispatch_queue_t ax_queue(void) {
    static dispatch_queue_t q = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
            DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.ax", attr);
    });
    return q;
}

static dispatch_queue_t ax_url_queue(void) {
    static dispatch_queue_t q = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
            DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.ax-url", attr);
    });
    return q;
}

static bool element_is_secure(AXUIElementRef el) {
    CFTypeRef subrole_cf = NULL;
    if (AXUIElementCopyAttributeValue(el, kAXSubroleAttribute, &subrole_cf) == kAXErrorSuccess && subrole_cf) {
        bool is_sec = CFGetTypeID(subrole_cf) == CFStringGetTypeID()
            && CFStringCompare((CFStringRef)subrole_cf, CFSTR("AXSecureTextField"), 0) == kCFCompareEqualTo;
        CFRelease(subrole_cf);
        if (is_sec) return true;
    }
    return false;
}

static NSString *copy_range_string(AXUIElementRef el, CFIndex loc, CFIndex len) {
    if (len <= 0 || loc < 0 || secure_input()) return nil;
    CFRange r = CFRangeMake(loc, len);
    AXValueRef rv = AXValueCreate(kAXValueTypeCFRange, &r);
    if (!rv) return nil;
    NSString *res = nil;
    CFTypeRef sub_cf = NULL;
    if (AXUIElementCopyParameterizedAttributeValue(
            el, kAXStringForRangeParameterizedAttribute, rv, &sub_cf) == kAXErrorSuccess && sub_cf) {
        if (CFGetTypeID(sub_cf) == CFStringGetTypeID()) {
            res = CFBridgingRelease(sub_cf);
        } else {
            CFRelease(sub_cf);
        }
    }
    CFRelease(rv);
    return res;
}

static NSString *sanitize_http_url(NSString *raw, size_t max_bytes) {
    if (!raw || raw.length == 0 || raw.length > 4096) return nil;
    for (NSUInteger i = 0; i < raw.length; i++) {
        unichar ch = [raw characterAtIndex:i];
        if (ch < 0x20 || ch == 0x7f) return nil;
    }
    NSURLComponents *uc = [NSURLComponents componentsWithString:raw];
    if (!uc) return nil;
    NSString *scheme = uc.scheme.lowercaseString;
    if (![scheme isEqualToString:@"http"] && ![scheme isEqualToString:@"https"]) return nil;
    NSString *host = uc.host.lowercaseString;
    if (!host || host.length == 0) return nil;
    uc.scheme = scheme;
    uc.host = host;
    uc.percentEncodedUser = nil;
    uc.percentEncodedPassword = nil;
    uc.percentEncodedQuery = nil;
    uc.percentEncodedFragment = nil;
    NSString *clean = uc.string;
    if (!clean) return nil;
    if ([clean lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > max_bytes) {
        uc.percentEncodedPath = @"";
        clean = uc.string;
    }
    if (!clean || [clean lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > max_bytes) return nil;
    return clean;
}

static NSString *copy_ax_url_string(AXUIElementRef el, CFStringRef attr) {
    CFTypeRef v = NULL;
    if (AXUIElementCopyAttributeValue(el, attr, &v) != kAXErrorSuccess || !v) return nil;
    NSString *out = nil;
    if (CFGetTypeID(v) == CFURLGetTypeID()) {
        CFStringRef s = CFURLGetString((CFURLRef)v);
        if (s) out = [(__bridge NSString *)s copy];
        CFRelease(v);
    } else if (CFGetTypeID(v) == CFStringGetTypeID()) {
        out = CFBridgingRelease(v);
    } else {
        CFRelease(v);
    }
    return out;
}

// Applies the remaining monotonic deadline (capped at 8 ms; never 0.0f, which resets to 6 s).
static BOOL ax_apply_deadline(AXUIElementRef el, uint64_t deadline) {
    if (secure_input()) return NO;
    uint64_t now = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    if (now >= deadline) return NO;
    float sec = (float)(deadline - now) / 1e9f;
    if (sec > 0.008f) sec = 0.008f;
    if (sec < 0.001f) return NO;
    return AXUIElementSetMessagingTimeout(el, sec) == kAXErrorSuccess;
}

// Unconditionally overwrites *found on each AXWebArea so an outer non-HTTP, oversized, or
// unreadable WebArea clears any inner iframe URL instead of letting it pose as the top page.
static void ax_url_walk_visit(
    NSString *__strong *found, BOOL *reached_top, NSString *role, NSString *raw_url, size_t max_bytes
) {
    if ([role isEqualToString:@"AXWindow"] || [role isEqualToString:@"AXApplication"]) {
        *reached_top = YES;
        return;
    }
    if ([role isEqualToString:@"AXWebArea"]) {
        *found = sanitize_http_url(raw_url, max_bytes);
    }
}

static NSString *ax_url_walk_finish(NSString *found, BOOL reached_top, BOOL aborted) {
    return (reached_top && !aborted) ? found : nil;
}

// Generic AX page URL lookup (no hardcoded browser lists or AppleEvents):
// walks up to the outermost AXWebArea (so iframes report their top page) and verifies we reached
// AXWindow/AXApplication; falls back to the focused window's AXDocument within the same deadline.
static NSString *copy_focused_page_url(AXUIElementRef el, uint64_t deadline, size_t max_bytes) {
    NSString *walk_found = nil;
    BOOL reached_top = NO;
    BOOL aborted = NO;
    AXUIElementRef cur = (AXUIElementRef)CFRetain(el);
    AXUIElementRef seen_win = NULL;
    for (int depth = 0; depth < 48; depth++) {
        if (!ax_apply_deadline(cur, deadline)) { aborted = YES; break; }
        CFTypeRef role_cf = NULL;
        AXError rerr = AXUIElementCopyAttributeValue(cur, kAXRoleAttribute, &role_cf);
        if (rerr != kAXErrorSuccess || !role_cf || CFGetTypeID(role_cf) != CFStringGetTypeID()) {
            if (role_cf) CFRelease(role_cf);
            aborted = YES;
            break;
        }
        NSString *role = CFBridgingRelease(role_cf);
        NSString *raw_url = nil;
        if ([role isEqualToString:@"AXWindow"]) {
            if (!seen_win) seen_win = (AXUIElementRef)CFRetain(cur);
        } else if ([role isEqualToString:@"AXWebArea"]) {
            if (!ax_apply_deadline(cur, deadline)) { aborted = YES; break; }
            raw_url = copy_ax_url_string(cur, kAXURLAttribute);
        }
        ax_url_walk_visit(&walk_found, &reached_top, role, raw_url, max_bytes);
        if (reached_top) break;
        if (!ax_apply_deadline(cur, deadline)) { aborted = YES; break; }
        CFTypeRef par_cf = NULL;
        AXError perr = AXUIElementCopyAttributeValue(cur, kAXParentAttribute, &par_cf);
        if (perr != kAXErrorSuccess || !par_cf || CFGetTypeID(par_cf) != AXUIElementGetTypeID() || CFEqual(par_cf, cur)) {
            if (par_cf) CFRelease(par_cf);
            aborted = YES;
            break;
        }
        CFRelease(cur);
        cur = (AXUIElementRef)par_cf;
    }
    CFRelease(cur);
    NSString *found = ax_url_walk_finish(walk_found, reached_top, aborted);
    if (!found && !secure_input()) {
        AXUIElementRef win = seen_win;
        seen_win = NULL;
        if (!win && ax_apply_deadline(el, deadline)) {
            CFTypeRef win_cf = NULL;
            if (AXUIElementCopyAttributeValue(el, kAXWindowAttribute, &win_cf) == kAXErrorSuccess && win_cf) {
                if (CFGetTypeID(win_cf) == AXUIElementGetTypeID()) {
                    win = (AXUIElementRef)win_cf;
                } else {
                    CFRelease(win_cf);
                }
            }
        }
        if (win) {
            if (ax_apply_deadline(win, deadline)) {
                found = sanitize_http_url(copy_ax_url_string(win, kAXDocumentAttribute), max_bytes);
            }
            CFRelease(win);
        }
    }
    if (seen_win) CFRelease(seen_win);
    return found;
}

static uint64_t query_focused_url_until(uint64_t deadline, uint8_t *out, uint64_t cap) {
    if (!out || cap == 0 || secure_input() || !AXIsProcessTrusted()) return 0;
    if (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) >= deadline) return 0;
    @autoreleasepool {
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        if (!sys) return 0;
        if (!ax_apply_deadline(sys, deadline)) { CFRelease(sys); return 0; }
        CFTypeRef focused_cf = NULL;
        AXError err = AXUIElementCopyAttributeValue(sys, kAXFocusedUIElementAttribute, &focused_cf);
        CFRelease(sys);
        if (err != kAXErrorSuccess || !focused_cf) return 0;
        if (CFGetTypeID(focused_cf) != AXUIElementGetTypeID()) { CFRelease(focused_cf); return 0; }
        AXUIElementRef el = (AXUIElementRef)focused_cf;
        if (!ax_apply_deadline(el, deadline) || element_is_secure(el) || secure_input()) {
            CFRelease(el);
            return 0;
        }
        NSString *page_url = copy_focused_page_url(el, deadline, (size_t)cap);
        CFRelease(el);
        if (!page_url || secure_input()) return 0;
        NSData *u8 = [page_url dataUsingEncoding:NSUTF8StringEncoding];
        if (!u8 || u8.length == 0 || (uint64_t)u8.length > cap) return 0;
        memcpy(out, u8.bytes, (size_t)u8.length);
        return (uint64_t)u8.length;
    }
}

static NSString *copy_focused_window_title(AXUIElementRef el) {
    CFTypeRef win_cf = NULL;
    if (AXUIElementCopyAttributeValue(el, kAXWindowAttribute, &win_cf) != kAXErrorSuccess || !win_cf) {
        return nil;
    }
    AXUIElementRef win = (AXUIElementRef)win_cf;
    AXUIElementSetMessagingTimeout(win, 0.010f);
    NSString *title = nil;
    CFTypeRef t_cf = NULL;
    if (!secure_input() && AXUIElementCopyAttributeValue(win, kAXTitleAttribute, &t_cf) == kAXErrorSuccess && t_cf) {
        if (CFGetTypeID(t_cf) == CFStringGetTypeID()) {
            title = CFBridgingRelease(t_cf);
        } else {
            CFRelease(t_cf);
        }
    }
    CFRelease(win);
    return title;
}

static uint64_t copy_tail_utf8(NSString *s, uint8_t *out, uint64_t cap) {
    if (!s || s.length == 0 || !out || cap == 0) return 0;
    NSData *utf8 = [s dataUsingEncoding:NSUTF8StringEncoding];
    if (!utf8 || utf8.length == 0) return 0;
    uint64_t n = (uint64_t)utf8.length;
    if (n > cap) {
        const uint8_t *bytes = (const uint8_t *)utf8.bytes;
        uint64_t start = n - cap;
        while (start < n && (bytes[start] & 0xC0u) == 0x80u) start++;
        uint64_t out_n = n - start;
        if (out_n > 0) memcpy(out, bytes + start, (size_t)out_n);
        return out_n;
    }
    memcpy(out, utf8.bytes, (size_t)n);
    return n;
}

static void query_ax_snapshot_sync(
    bool require_selection,
    uint8_t *prefix_out, uint64_t prefix_cap, uint64_t *prefix_len_out,
    uint8_t *ctx_out, uint64_t ctx_cap, uint64_t *ctx_len_out
) {
    if (prefix_len_out) *prefix_len_out = 0;
    if (ctx_len_out) *ctx_len_out = 0;
    if ((!prefix_out || !prefix_len_out) && (!ctx_out || !ctx_len_out)) return;
    if (secure_input() || !AXIsProcessTrusted()) return;
    @autoreleasepool {
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        if (!sys) return;
        AXUIElementSetMessagingTimeout(sys, 0.012f);

        CFTypeRef focused_cf = NULL;
        AXError err = AXUIElementCopyAttributeValue(sys, kAXFocusedUIElementAttribute, &focused_cf);
        CFRelease(sys);
        if (err != kAXErrorSuccess || !focused_cf) return;

        AXUIElementRef el = (AXUIElementRef)focused_cf;
        AXUIElementSetMessagingTimeout(el, 0.012f);

        if (element_is_secure(el) || secure_input()) {
            CFRelease(el);
            return;
        }

        // Window titles supply vocabulary hints, never evidence of editor changes.
        NSString *win_title = (!require_selection && ctx_out) ? copy_focused_window_title(el) : nil;
        NSString *prefix_str = nil;
        NSString *nearby_str = nil;

        CFTypeRef range_cf = NULL;
        CFRange sel = CFRangeMake(0, 0);
        bool got_range = false;
        if (AXUIElementCopyAttributeValue(el, kAXSelectedTextRangeAttribute, &range_cf) == kAXErrorSuccess && range_cf) {
            got_range = (CFGetTypeID(range_cf) == AXValueGetTypeID())
                && AXValueGetValue((AXValueRef)range_cf, kAXValueTypeCFRange, &sel);
            CFRelease(range_cf);
        }

        // Static labels and title bars also expose AXValue. Only learn from
        // a field with an actual text selection or insertion point.
        if (require_selection && (!got_range || sel.location < 0)) {
            CFRelease(el);
            return;
        }

        if (got_range && sel.location > 0) {
            CFIndex want_pre = sel.location > 64 ? 64 : sel.location;
            if (prefix_out) {
                prefix_str = copy_range_string(el, sel.location - want_pre, want_pre);
            }
            if (ctx_out) {
                CFIndex back = sel.location > 384 ? 384 : sel.location;
                nearby_str = copy_range_string(el, sel.location - back, back + 128);
            }
        }

        if ((prefix_out && !prefix_str) || (ctx_out && !nearby_str)) {
            CFTypeRef val_cf = NULL;
            if (!secure_input() && AXUIElementCopyAttributeValue(el, kAXValueAttribute, &val_cf) == kAXErrorSuccess && val_cf) {
                if (CFGetTypeID(val_cf) == CFStringGetTypeID()) {
                    NSString *full = CFBridgingRelease(val_cf);
                    NSUInteger flen = full.length;
                    if (flen > 0) {
                        NSUInteger cur = (got_range && sel.location >= 0 && (NSUInteger)sel.location <= flen)
                            ? (NSUInteger)sel.location : flen;
                        if (prefix_out && !prefix_str && cur > 0) {
                            NSUInteger want_pre = cur > 64 ? 64 : cur;
                            prefix_str = [full substringWithRange:NSMakeRange(cur - want_pre, want_pre)];
                        }
                        if (ctx_out && !nearby_str) {
                            NSUInteger back = cur > 384 ? 384 : cur;
                            NSUInteger end = (cur + 128 <= flen) ? (cur + 128) : flen;
                            if (end > cur - back) {
                                nearby_str = [full substringWithRange:NSMakeRange(cur - back, end - (cur - back))];
                            }
                        }
                    }
                } else {
                    CFRelease(val_cf);
                }
            }
        }

        CFRelease(el);

        if (secure_input()) return;
        if (prefix_out && prefix_len_out && prefix_str) {
            *prefix_len_out = copy_tail_utf8(prefix_str, prefix_out, prefix_cap);
        }
        if (ctx_out && ctx_len_out) {
            NSMutableString *joined = [NSMutableString string];
            if (win_title && win_title.length > 0) {
                [joined appendString:win_title];
                [joined appendString:@"\n"];
            }
            if (nearby_str && nearby_str.length > 0) {
                [joined appendString:nearby_str];
            }
            if (joined.length > 0) {
                *ctx_len_out = copy_tail_utf8(joined, ctx_out, ctx_cap);
            }
        }
    }
}

// Kicks off an off-thread AX lookup for only the requested fields (bit 0 = prefix, bit 1 = context).
uint64_t hex_mac_ax_caret_prefetch(uint32_t mask) {
    bool want_pre = (mask & 1u) != 0;
    bool want_ctx = (mask & 2u) != 0;
    pthread_mutex_lock(&g_ax_mu);
    uint64_t my_gen = atomic_fetch_add_explicit(&g_ax_gen, 1u, memory_order_acq_rel) + 1u;
    g_ax_len = 0;
    g_ax_ctx_len = 0;
    memset(g_ax_buf, 0, sizeof(g_ax_buf));
    memset(g_ax_ctx_buf, 0, sizeof(g_ax_ctx_buf));
    pthread_mutex_unlock(&g_ax_mu);
    if ((!want_pre && !want_ctx) || secure_input() || !AXIsProcessTrusted()) return 0;
    dispatch_async(ax_queue(), ^{
        if (atomic_load_explicit(&g_ax_gen, memory_order_acquire) != my_gen) return;
        uint8_t pre_tmp[sizeof(g_ax_buf)];
        uint64_t pre_n = 0;
        uint8_t ctx_tmp[sizeof(g_ax_ctx_buf)];
        uint64_t ctx_n = 0;
        query_ax_snapshot_sync(
            false,
            want_pre ? pre_tmp : NULL, want_pre ? sizeof(pre_tmp) : 0, want_pre ? &pre_n : NULL,
            want_ctx ? ctx_tmp : NULL, want_ctx ? sizeof(ctx_tmp) : 0, want_ctx ? &ctx_n : NULL
        );
        pthread_mutex_lock(&g_ax_mu);
        if (atomic_load_explicit(&g_ax_gen, memory_order_acquire) != my_gen) {
            pthread_mutex_unlock(&g_ax_mu);
            return;
        }
        if (want_pre && pre_n > 0) memcpy(g_ax_buf, pre_tmp, (size_t)pre_n);
        g_ax_len = want_pre ? pre_n : 0;
        if (want_ctx && ctx_n > 0) memcpy(g_ax_ctx_buf, ctx_tmp, (size_t)ctx_n);
        g_ax_ctx_len = want_ctx ? ctx_n : 0;
        pthread_mutex_unlock(&g_ax_mu);
    });
    return 1u;
}

uint64_t hex_mac_ax_caret_prefix(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0 || secure_input()) return 0;
    uint64_t n = 0;
    pthread_mutex_lock(&g_ax_mu);
    n = hex_utf8_safe_prefix((const char *)g_ax_buf, g_ax_len, cap);
    if (n > 0) memcpy(out, g_ax_buf, (size_t)n);
    g_ax_len = 0;
    pthread_mutex_unlock(&g_ax_mu);
    return n;
}

uint64_t hex_mac_ax_screen_context(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0 || secure_input()) return 0;
    uint64_t n = 0;
    pthread_mutex_lock(&g_ax_mu);
    // ASR hints and post-decode vocabulary use the same generation.
    n = hex_utf8_safe_prefix((const char *)g_ax_ctx_buf, g_ax_ctx_len, cap);
    if (n > 0) memcpy(out, g_ax_ctx_buf, (size_t)n);
    pthread_mutex_unlock(&g_ax_mu);
    return n;
}

// Reads the focused window title fail-closed: only after confirming a non-secure focused element.
static uint64_t query_focused_window_title(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0 || secure_input() || !AXIsProcessTrusted()) return 0;
    @autoreleasepool {
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        if (!sys) return 0;
        AXUIElementSetMessagingTimeout(sys, 0.012f);
        NSString *title = nil;
        BOOL verified_nonsecure = NO;
        CFTypeRef focused_cf = NULL;
        if (AXUIElementCopyAttributeValue(sys, kAXFocusedUIElementAttribute, &focused_cf) == kAXErrorSuccess && focused_cf) {
            AXUIElementRef el = (AXUIElementRef)focused_cf;
            AXUIElementSetMessagingTimeout(el, 0.012f);
            if (!element_is_secure(el) && !secure_input()) {
                verified_nonsecure = YES;
                title = copy_focused_window_title(el);
            }
            CFRelease(el);
        }
        if (!title && verified_nonsecure && !secure_input()) {
            CFTypeRef app_cf = NULL;
            if (AXUIElementCopyAttributeValue(sys, kAXFocusedApplicationAttribute, &app_cf) == kAXErrorSuccess && app_cf) {
                AXUIElementRef app_el = (AXUIElementRef)app_cf;
                AXUIElementSetMessagingTimeout(app_el, 0.012f);
                CFTypeRef win_cf = NULL;
                if (!secure_input() && AXUIElementCopyAttributeValue(app_el, kAXFocusedWindowAttribute, &win_cf) == kAXErrorSuccess && win_cf) {
                    AXUIElementRef win = (AXUIElementRef)win_cf;
                    AXUIElementSetMessagingTimeout(win, 0.010f);
                    CFTypeRef t_cf = NULL;
                    if (!secure_input() && AXUIElementCopyAttributeValue(win, kAXTitleAttribute, &t_cf) == kAXErrorSuccess && t_cf) {
                        if (CFGetTypeID(t_cf) == CFStringGetTypeID()) title = CFBridgingRelease(t_cf);
                        else CFRelease(t_cf);
                    }
                    CFRelease(win);
                }
                CFRelease(app_el);
            }
        }
        CFRelease(sys);
        if (secure_input() || !title || title.length == 0) return 0;
        NSData *data = [title dataUsingEncoding:NSUTF8StringEncoding];
        if (!data || data.length == 0 || secure_input()) return 0;
        uint64_t n = hex_utf8_safe_prefix((const char *)data.bytes, (uint64_t)data.length, out_cap);
        if (secure_input() || n == 0) return 0;
        memcpy(out, data.bytes, (size_t)n);
        return n;
    }
}

// Starts an isolated, token-scoped off-thread page URL snapshot (returns 0 if unavailable).
// Runs on its own serial queue so URL/title traversal never delays caret prefix or screen context.
static uint64_t ax_slot_prefetch(bool is_title) {
    if (secure_input() || !AXIsProcessTrusted()) return 0;
    pthread_mutex_lock(&g_ax_url_mu);
    uint64_t sec_gen = atomic_load_explicit(&g_ax_url_sec_gen, memory_order_acquire);
    uint64_t tok = atomic_fetch_add_explicit(&g_ax_url_seq, 1u, memory_order_acq_rel) + 1u;
    if (tok == 0) tok = atomic_fetch_add_explicit(&g_ax_url_seq, 1u, memory_order_acq_rel) + 1u;
    HexAxUrlSlot *slot = &g_ax_url_slots[tok & (HEX_AX_URL_SLOTS - 1u)];
    slot->token = tok;
    slot->len = 0;
    slot->ready = false;
    memset(slot->buf, 0, sizeof(slot->buf));
    pthread_mutex_unlock(&g_ax_url_mu);
    const uint64_t deadline = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) + 40000000ULL;
    dispatch_async(ax_url_queue(), ^{
        if (atomic_load_explicit(&g_ax_url_sec_gen, memory_order_acquire) != sec_gen || secure_input()) return;
        pthread_mutex_lock(&g_ax_url_mu);
        bool active = (g_ax_url_slots[tok & (HEX_AX_URL_SLOTS - 1u)].token == tok
            && !g_ax_url_slots[tok & (HEX_AX_URL_SLOTS - 1u)].ready);
        pthread_mutex_unlock(&g_ax_url_mu);
        if (!active) return;
        uint8_t tmp[1024];
        uint64_t n = is_title
            ? query_focused_window_title(tmp, sizeof(tmp))
            : query_focused_url_until(deadline, tmp, sizeof(tmp));
        bool sec_now = false;
        pthread_mutex_lock(&g_ax_url_mu);
        HexAxUrlSlot *s = &g_ax_url_slots[tok & (HEX_AX_URL_SLOTS - 1u)];
        if (s->token == tok && !s->ready) {
            if (IsSecureEventInputEnabled() || atomic_load_explicit(&g_ax_url_sec_gen, memory_order_acquire) != sec_gen) {
                s->len = 0;
                sec_now = true;
            } else if (n > 0 && n <= sizeof(s->buf)) {
                memcpy(s->buf, tmp, (size_t)n);
                s->len = n;
            } else {
                s->len = 0;
            }
            s->ready = true;
        }
        pthread_mutex_unlock(&g_ax_url_mu);
        if (sec_now) (void)secure_input();
    });
    return tok;
}

// Reads a token-scoped URL snapshot: UINT64_MAX = still pending, 0 = empty/evicted/oversized, else byte length.
uint64_t hex_mac_ax_url_read(uint64_t token, uint8_t *out, uint64_t cap) {
    if (token == 0 || !out || cap == 0 || secure_input()) return 0;
    uint64_t res = 0;
    pthread_mutex_lock(&g_ax_url_mu);
    const HexAxUrlSlot *s = &g_ax_url_slots[token & (HEX_AX_URL_SLOTS - 1u)];
    if (s->token == token) {
        if (!s->ready) {
            res = UINT64_MAX;
        } else if (s->len > 0 && s->len <= cap) {
            memcpy(out, s->buf, (size_t)s->len);
            res = s->len;
        }
    }
    pthread_mutex_unlock(&g_ax_url_mu);
    return res;
}

uint64_t hex_mac_ax_url_prefetch(void) { return ax_slot_prefetch(false); }
uint64_t hex_mac_ax_title_prefetch(void) { return ax_slot_prefetch(true); }
uint64_t hex_mac_ax_title_read(uint64_t token, uint8_t *out, uint64_t cap) {
    return hex_mac_ax_url_read(token, out, cap);
}

// Kicks off an off-thread post-paste AX check (~4.5 s later) to detect single-word user corrections.
uint64_t hex_mac_ax_correction_prefetch(void) {
    bool available = !secure_input() && AXIsProcessTrusted();
    pthread_mutex_lock(&g_corr_mu);
    uint64_t my_gen = atomic_fetch_add_explicit(&g_corr_gen, 1u, memory_order_acq_rel) + 1u;
    g_corr_len = 0;
    g_corr_ready = !available;
    pthread_mutex_unlock(&g_corr_mu);
    if (!available) return 0;
    dispatch_async(ax_queue(), ^{
        if (atomic_load_explicit(&g_corr_gen, memory_order_acquire) != my_gen) return;
        uint8_t tmp[sizeof(g_corr_buf)];
        uint64_t n = 0;
        query_ax_snapshot_sync(true, NULL, 0, NULL, tmp, sizeof(tmp), &n);
        pthread_mutex_lock(&g_corr_mu);
        if (atomic_load_explicit(&g_corr_gen, memory_order_acquire) != my_gen) {
            pthread_mutex_unlock(&g_corr_mu);
            return;
        }
        if (n > 0) memcpy(g_corr_buf, tmp, (size_t)n);
        g_corr_len = n;
        g_corr_ready = true;
        pthread_mutex_unlock(&g_corr_mu);
    });
    return 1u;
}

// Returns >= 0 bytes copied when ready (clearing the buffer), or -1 while still in flight.
int64_t hex_mac_ax_correction_poll(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0) return -1;
    (void)secure_input();
    int64_t res = -1;
    pthread_mutex_lock(&g_corr_mu);
    if (g_corr_ready) {
        uint64_t n = hex_utf8_safe_prefix((const char *)g_corr_buf, g_corr_len, cap);
        if (n > 0) memcpy(out, g_corr_buf, (size_t)n);
        g_corr_len = 0;
        g_corr_ready = false;
        res = (int64_t)n;
    }
    pthread_mutex_unlock(&g_corr_mu);
    return res;
}

// Each message can take the entire timeout. Never run this sequence on the event loop.
static bool focused_is_text_input(void) {
    if (!AXIsProcessTrusted()) return 0;
    @autoreleasepool {
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        if (!sys) return 0;
        AXUIElementSetMessagingTimeout(sys, 0.008f);
        CFTypeRef focused_cf = NULL;
        AXError err = AXUIElementCopyAttributeValue(sys, kAXFocusedUIElementAttribute, &focused_cf);
        CFRelease(sys);
        if (err != kAXErrorSuccess || !focused_cf) return false;
        AXUIElementRef el = (AXUIElementRef)focused_cf;
        AXUIElementSetMessagingTimeout(el, 0.008f);
        bool is_text = false;
        CFTypeRef role_cf = NULL;
        err = AXUIElementCopyAttributeValue(el, kAXRoleAttribute, &role_cf);
        if (err == kAXErrorSuccess && role_cf) {
            if (CFGetTypeID(role_cf) == CFStringGetTypeID()) {
                NSString *role = (__bridge NSString *)role_cf;
                if ([role isEqualToString:(NSString *)kAXTextFieldRole] ||
                    [role isEqualToString:(NSString *)kAXTextAreaRole] ||
                    [role isEqualToString:(NSString *)kAXComboBoxRole] ||
                    [role isEqualToString:@"AXSearchField"]) {
                    is_text = true;
                }
            }
            CFRelease(role_cf);
        }
        if (!is_text) {
            Boolean settable = false;
            err = AXUIElementIsAttributeSettable(el, kAXSelectedTextRangeAttribute, &settable);
            is_text = err == kAXErrorSuccess && settable;
        }
        CFRelease(el);
        return is_text ? 1u : 0u;
    }
}
// Only the most recent click matters. Polling never crosses a process boundary.
static atomic_uint_fast64_t g_click_ticket;
static atomic_uint_fast64_t g_click_answer;

uint64_t hex_mac_ax_click_begin(void) {
    uint64_t ticket = atomic_fetch_add(&g_click_ticket, 1) + 1;
    dispatch_async(ax_queue(), ^{
        if (ticket != atomic_load(&g_click_ticket)) return;
        bool text = focused_is_text_input();
        atomic_store(&g_click_answer, (ticket << 1) | text);
        hex_mac_wake_ui();
    });
    return ticket;
}

int64_t hex_mac_ax_click_poll(uint64_t ticket) {
    uint64_t answer = atomic_load(&g_click_answer);
    return (answer >> 1) == ticket ? (int64_t)(answer & 1) : -1;
}
