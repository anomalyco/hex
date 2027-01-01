// Non-blocking browser page probe for Blood Hex Meetings:
//   - AXManualAccessibility BFS over focused element and browser windows
//   - Silent AppleScript fallback when Automation permission is already granted
// Zero business logic; returns cached TSV rows and refreshes asynchronously.

#import "hex_host.h"
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#include <pthread.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <sys/types.h>
#include <time.h>

// ---- Non-blocking browser page probe (AXManualAccessibility BFS + silent AppleScript fallback) ----

#define HEX_BP_BUF_CAP 4096u
#define HEX_BP_ASKED_MAX 32u

static pthread_mutex_t g_bp_mu = PTHREAD_MUTEX_INITIALIZER;
static char g_bp_bundle[96];
static char g_bp_payload[HEX_BP_BUF_CAP];
static size_t g_bp_payload_len = 0;
static uint64_t g_bp_fetched_ms = 0;
static uint64_t g_bp_empty_streak = 0;
static bool g_bp_in_flight = false;
static pid_t g_bp_asked_pids[HEX_BP_ASKED_MAX];
static size_t g_bp_asked_count = 0, g_bp_asked_next = 0;

static dispatch_queue_t hex_bp_queue(void) {
    static dispatch_queue_t q = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        q = dispatch_queue_create("com.kitlangton.blood-hex.browser-probe", DISPATCH_QUEUE_SERIAL);
    });
    return q;
}

static uint64_t hex_bp_now_ms(void) {
    return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ULL;
}

static NSString *hex_bp_script_for_bundle(NSString *bundle) {
    if ([bundle isEqualToString:@"com.brave.Browser"])
        return @"with timeout of 2 seconds\ntell application id \"com.brave.Browser\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"com.google.Chrome"])
        return @"with timeout of 2 seconds\ntell application id \"com.google.Chrome\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"company.thebrowser.Browser"])
        return @"with timeout of 2 seconds\ntell application id \"company.thebrowser.Browser\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"com.microsoft.edgemac"])
        return @"with timeout of 2 seconds\ntell application id \"com.microsoft.edgemac\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"com.apple.Safari"])
        return @"with timeout of 2 seconds\ntell application id \"com.apple.Safari\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of current tab of front window) & linefeed & (name of current tab of front window)\nend tell\nend timeout";
    return nil;
}

static NSString *hex_bp_clean_url(id val) {
    NSString *s = nil;
    if ([val isKindOfClass:[NSURL class]]) s = [(NSURL *)val absoluteString];
    else if ([val isKindOfClass:[NSString class]]) s = (NSString *)val;
    if (!s || s.length < 8) return nil;
    NSString *lo = [s lowercaseString];
    if (![lo hasPrefix:@"http://"] && ![lo hasPrefix:@"https://"]) return nil;
    NSRange cut = [s rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"?#\t\r\n"]];
    if (cut.location != NSNotFound) s = [s substringToIndex:cut.location];
    if (s.length < 8 || s.length > 512) return nil;
    return s;
}

static NSString *hex_bp_clean_title(id val) {
    if (![val isKindOfClass:[NSString class]]) return nil;
    NSString *s = [(NSString *)val stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (s.length == 0) return nil;
    s = [s stringByReplacingOccurrencesOfString:@"\t" withString:@" "];
    s = [s stringByReplacingOccurrencesOfString:@"\r" withString:@" "];
    s = [s stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
    if (s.length > 256) s = [s substringToIndex:256];
    return s;
}

static void hex_bp_append_unique(NSMutableArray<NSString *> *list, NSString *item, NSUInteger cap) {
    if (!item || item.length == 0 || list.count >= cap) return;
    if (![list containsObject:item]) [list addObject:item];
}

static id hex_bp_ax_copy(AXUIElementRef el, CFStringRef attr) {
    CFTypeRef ref = NULL;
    if (AXUIElementCopyAttributeValue(el, attr, &ref) != kAXErrorSuccess || !ref) return nil;
    return CFBridgingRelease(ref);
}

static void hex_bp_request_manual_ax(pid_t pid, AXUIElementRef appEl) {
    bool seen = false;
    pthread_mutex_lock(&g_bp_mu);
    for (size_t i = 0; i < g_bp_asked_count; i++) {
        if (g_bp_asked_pids[i] == pid) { seen = true; break; }
    }
    if (!seen) {
        g_bp_asked_pids[g_bp_asked_next] = pid;
        g_bp_asked_next = (g_bp_asked_next + 1u) % HEX_BP_ASKED_MAX;
        if (g_bp_asked_count < HEX_BP_ASKED_MAX) g_bp_asked_count++;
    }
    pthread_mutex_unlock(&g_bp_mu);
    if (!seen) {
        (void)AXUIElementSetAttributeValue(appEl, CFSTR("AXManualAccessibility"), kCFBooleanTrue);
    }
}

static void hex_bp_probe_ax_pid(pid_t pid, NSMutableArray<NSString *> *urls, NSMutableArray<NSString *> *titles, uint64_t deadline_ns) {
    if (pid <= 0 || !AXIsProcessTrusted() || clock_gettime_nsec_np(CLOCK_UPTIME_RAW) >= deadline_ns) return;
    AXUIElementRef appEl = AXUIElementCreateApplication(pid);
    if (!appEl) return;
    AXUIElementSetMessagingTimeout(appEl, 0.05f);
    hex_bp_request_manual_ax(pid, appEl);

    id focused = hex_bp_ax_copy(appEl, kAXFocusedUIElementAttribute);
    if (focused && CFGetTypeID((__bridge CFTypeRef)focused) == AXUIElementGetTypeID()) {
        id cur = focused; NSString *outerUrl = nil, *outerTitle = nil;
        for (int d = 0; d < 32 && cur && clock_gettime_nsec_np(CLOCK_UPTIME_RAW) < deadline_ns; d++) {
            AXUIElementRef cel = (__bridge AXUIElementRef)cur;
            AXUIElementSetMessagingTimeout(cel, 0.02f);
            id role = hex_bp_ax_copy(cel, kAXRoleAttribute);
            if ([role isKindOfClass:[NSString class]] && [(NSString *)role isEqualToString:@"AXWebArea"]) {
                NSString *u = hex_bp_clean_url(hex_bp_ax_copy(cel, kAXURLAttribute));
                NSString *t = hex_bp_clean_title(hex_bp_ax_copy(cel, kAXTitleAttribute));
                if (u) outerUrl = u;
                if (t) outerTitle = t;
            }
            if ([role isKindOfClass:[NSString class]] && ([(NSString *)role isEqualToString:@"AXWindow"] || [(NSString *)role isEqualToString:@"AXApplication"])) break;
            id par = hex_bp_ax_copy(cel, kAXParentAttribute);
            if (!par || CFGetTypeID((__bridge CFTypeRef)par) != AXUIElementGetTypeID() || CFEqual((__bridge CFTypeRef)par, cel)) break;
            cur = par;
        }
        hex_bp_append_unique(urls, outerUrl, 16);
        hex_bp_append_unique(titles, outerTitle, 16);
    }

    NSMutableArray *wins = [NSMutableArray array];
    CFStringRef winAttrs[2] = { kAXFocusedWindowAttribute, kAXMainWindowAttribute };
    for (int i = 0; i < 2; i++) {
        id w = hex_bp_ax_copy(appEl, winAttrs[i]);
        if (w && CFGetTypeID((__bridge CFTypeRef)w) == AXUIElementGetTypeID()) {
            BOOL dup = NO;
            for (id ex in wins) { if (CFEqual((__bridge CFTypeRef)ex, (__bridge CFTypeRef)w)) { dup = YES; break; } }
            if (!dup) [wins addObject:w];
        }
    }
    id allWins = hex_bp_ax_copy(appEl, kAXWindowsAttribute);
    if ([allWins isKindOfClass:[NSArray class]]) {
        for (id w in (NSArray *)allWins) {
            if (wins.count >= 6) break;
            if (CFGetTypeID((__bridge CFTypeRef)w) != AXUIElementGetTypeID()) continue;
            BOOL dup = NO;
            for (id ex in wins) { if (CFEqual((__bridge CFTypeRef)ex, (__bridge CFTypeRef)w)) { dup = YES; break; } }
            if (!dup) [wins addObject:w];
        }
    }
    CFRelease(appEl);

    for (id w in wins) {
        if (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) >= deadline_ns) break;
        AXUIElementRef wel = (__bridge AXUIElementRef)w;
        AXUIElementSetMessagingTimeout(wel, 0.02f);
        hex_bp_append_unique(titles, hex_bp_clean_title(hex_bp_ax_copy(wel, kAXTitleAttribute)), 16);
        hex_bp_append_unique(urls, hex_bp_clean_url(hex_bp_ax_copy(wel, kAXDocumentAttribute)), 16);

        NSMutableArray *queue = [NSMutableArray arrayWithObject:w];
        NSMutableArray<NSNumber *> *depths = [NSMutableArray arrayWithObject:@0];
        NSUInteger head = 0, read = 0;
        while (head < queue.count && read < 320 && clock_gettime_nsec_np(CLOCK_UPTIME_RAW) < deadline_ns) {
            id node = queue[head];
            int depth = depths[head].intValue;
            head++; read++;
            AXUIElementRef nel = (__bridge AXUIElementRef)node;
            AXUIElementSetMessagingTimeout(nel, 0.015f);
            id role = hex_bp_ax_copy(nel, kAXRoleAttribute);
            if ([role isKindOfClass:[NSString class]] && [(NSString *)role isEqualToString:@"AXWebArea"]) {
                hex_bp_append_unique(urls, hex_bp_clean_url(hex_bp_ax_copy(nel, kAXURLAttribute)), 16);
                hex_bp_append_unique(titles, hex_bp_clean_title(hex_bp_ax_copy(nel, kAXTitleAttribute)), 16);
                continue;
            }
            if (depth < 32) {
                id kids = hex_bp_ax_copy(nel, kAXChildrenAttribute);
                if ([kids isKindOfClass:[NSArray class]]) {
                    for (id k in (NSArray *)kids) {
                        if (queue.count >= 640) break;
                        if (CFGetTypeID((__bridge CFTypeRef)k) == AXUIElementGetTypeID()) {
                            [queue addObject:k];
                            [depths addObject:@(depth + 1)];
                        }
                    }
                }
            }
        }
    }
}

static void hex_bp_probe_applescript_if_permitted(NSString *bundle, NSMutableArray<NSString *> *urls, NSMutableArray<NSString *> *titles) {
    NSString *src = hex_bp_script_for_bundle(bundle);
    if (!src) return;
    NSAppleEventDescriptor *target = [NSAppleEventDescriptor descriptorWithBundleIdentifier:bundle];
    if (!target) return;
    OSStatus perm = AEDeterminePermissionToAutomateTarget(target.aeDesc, typeWildCard, typeWildCard, false);
    if (perm != noErr) return;
    NSAppleScript *script = [[NSAppleScript alloc] initWithSource:src];
    NSDictionary *err = nil;
    NSAppleEventDescriptor *res = [script executeAndReturnError:&err];
    NSString *raw = res.stringValue;
    if (!raw || raw.length == 0) return;
    NSArray<NSString *> *lines = [raw componentsSeparatedByCharactersInSet:[NSCharacterSet newlineCharacterSet]];
    if (lines.count >= 1) hex_bp_append_unique(urls, hex_bp_clean_url(lines[0]), 16);
    if (lines.count >= 2) hex_bp_append_unique(titles, hex_bp_clean_title(lines[1]), 16);
}

static bool hex_bp_is_allowed_bundle(NSString *bundle) {
    return [bundle isEqualToString:@"com.brave.Browser"]
        || [bundle isEqualToString:@"com.google.Chrome"]
        || [bundle isEqualToString:@"company.thebrowser.Browser"]
        || [bundle isEqualToString:@"com.apple.Safari"]
        || [bundle isEqualToString:@"org.mozilla.firefox"]
        || [bundle isEqualToString:@"com.microsoft.edgemac"];
}

uint64_t hex_mac_browser_call_pages(const uint8_t *bundle, uint64_t bundle_len, uint8_t *out, uint64_t out_cap) {
    if (!bundle || bundle_len == 0 || bundle_len >= sizeof(g_bp_bundle) || !out || out_cap == 0 || !NSApp) return 0;
    if (memchr(bundle, 0, (size_t)bundle_len) != NULL) return 0;
    @autoreleasepool {
        NSString *bid = [[NSString alloc] initWithBytes:bundle length:(NSUInteger)bundle_len encoding:NSUTF8StringEncoding];
        if (!bid || !hex_bp_is_allowed_bundle(bid)) return 0;
        const char *b_cstr = bid.UTF8String;
        uint64_t now_ms = hex_bp_now_ms();
        uint64_t copied = 0;
        bool launch = false;
        uint64_t streak = 0;

        pthread_mutex_lock(&g_bp_mu);
        bool same = (strcmp(g_bp_bundle, b_cstr) == 0);
        if (same && g_bp_payload_len > 0 && now_ms >= g_bp_fetched_ms && (now_ms - g_bp_fetched_ms) < 60000ULL) {
            size_t n = g_bp_payload_len < (size_t)out_cap ? g_bp_payload_len : (size_t)out_cap;
            memcpy(out, g_bp_payload, n);
            copied = (uint64_t)n;
        }
        uint64_t interval = (same && g_bp_payload_len > 0) ? 2000ULL : 1000ULL;
        if (!g_bp_in_flight && (!same || g_bp_fetched_ms == 0 || now_ms >= g_bp_fetched_ms + interval)) {
            g_bp_in_flight = true;
            if (!same) g_bp_empty_streak = 0;
            streak = g_bp_empty_streak;
            launch = true;
        }
        pthread_mutex_unlock(&g_bp_mu);

        if (launch) {
            dispatch_async(hex_bp_queue(), ^{
                @autoreleasepool {
                    NSMutableArray<NSString *> *urls = [NSMutableArray array];
                    NSMutableArray<NSString *> *titles = [NSMutableArray array];
                    NSArray<NSRunningApplication *> *apps = [NSRunningApplication runningApplicationsWithBundleIdentifier:bid];
                    uint64_t deadline = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) + 120000000ULL;
                    for (NSRunningApplication *app in apps) {
                        if (!app.isTerminated) hex_bp_probe_ax_pid(app.processIdentifier, urls, titles, deadline);
                    }
                    if (urls.count == 0 && streak >= 2 && apps.count > 0) {
                        hex_bp_probe_applescript_if_permitted(bid, urls, titles);
                    }
                    NSMutableString *tsv = [NSMutableString string];
                    for (NSString *u in urls) [tsv appendFormat:@"U\t%@\n", u];
                    for (NSString *t in titles) [tsv appendFormat:@"T\t%@\n", t];
                    NSData *data = [tsv dataUsingEncoding:NSUTF8StringEncoding];
                    uint64_t done_ms = hex_bp_now_ms();
                    pthread_mutex_lock(&g_bp_mu);
                    strlcpy(g_bp_bundle, bid.UTF8String, sizeof(g_bp_bundle));
                    if (data && data.length > 0) {
                        size_t n = data.length < (HEX_BP_BUF_CAP - 1u) ? data.length : (HEX_BP_BUF_CAP - 1u);
                        while (n > 0 && ((const uint8_t *)data.bytes)[n - 1] != '\n') n--;
                        memcpy(g_bp_payload, data.bytes, n);
                        g_bp_payload_len = n;
                        g_bp_empty_streak = (urls.count == 0) ? (g_bp_empty_streak + 1u) : 0u;
                    } else {
                        g_bp_payload_len = 0;
                        g_bp_empty_streak++;
                    }
                    g_bp_fetched_ms = done_ms;
                    g_bp_in_flight = false;
                    pthread_mutex_unlock(&g_bp_mu);
                }
            });
        }
        return copied;
    }
}
