#include <stdbool.h>
#include <strings.h>

// Remote desktop clients that read synthetic Cmd+V as a bare "v" (Hex #1048, #4250).
static bool hex_is_remote_desktop_bundle_cstr(const char *bid) {
    if (!bid || bid[0] == '\0') return false;
    return strcasecmp(bid, "com.microsoft.rdc.macos") == 0
        || strcasecmp(bid, "com.microsoft.windowsapp") == 0
        || strcasecmp(bid, "com.apple.ScreenSharing") == 0;
}

#ifndef HEX_PASTE_RDP_HELPER_ONLY
#import "hex_host.h"
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>
#import <dispatch/dispatch.h>
#include <stdatomic.h>
#include <string.h>
#include <unistd.h>

@interface HexPbSnapshot : NSObject
@property (nonatomic, strong) NSArray<NSDictionary<NSPasteboardType, NSData *> *> *items;
@end

@implementation HexPbSnapshot
@end

// Only transient dictation text is promised. Markers stay eager: inspecting
// pasteboard types isn't evidence that anyone requested the actual text.
@interface HexPasteText : NSObject <NSPasteboardItemDataProvider>
@property (nonatomic, copy) NSString *text;
@property (atomic) BOOL requested;
@property (nonatomic) NSInteger changeCount;
@property (nonatomic, strong) HexPbSnapshot *deferred;
@end

@implementation HexPasteText
- (void)pasteboard:(NSPasteboard *)pb item:(NSPasteboardItem *)item provideDataForType:(NSPasteboardType)type {
    (void)pb;
    if ([item setString:self.text forType:type]) self.requested = YES;
}
@end

// Main thread only. A newer write supersedes the entire previous generation.
static HexPasteText *current_paste;
static pid_t g_paced_target_pid = 0;
static _Atomic uint64_t g_paced_typing_active = 0;

static void on_main(dispatch_block_t block) {
    if ([NSThread isMainThread]) block();
    else dispatch_sync(dispatch_get_main_queue(), block);
}

static bool should_skip_pasteboard_type(NSPasteboardType t) {
    if (!t) return true;
    // Skip file-promise types so Finder/Figma/Photoshop never materialize gigabytes on our UI thread.
    return [t hasPrefix:@"com.apple.pasteboard.promised-file"]
        || [t isEqualToString:@"com.apple.NSFilePromiseItemMetaData"]
        || [t isEqualToString:@"NSFilesPromisePboardType"]
        || [t isEqualToString:@"dyn.ah62d4rv4gu8y6y4grf0gn5xbrzw1gydcr7u1e3cytf2gn"];
}

// Resolves the virtual keycode that types `ch` in the active keyboard layout
// (fixes Dvorak/Colemak). `command` reads the layout's Command variant, which
// "… - QWERTY ⌘" layouts remap. Text Input Sources are main-thread only.
static CGKeyCode resolve_keycode(UniChar ch, bool command, CGKeyCode fallback) {
    __block CGKeyCode found = fallback;
    TISInputSourceRef src = TISCopyCurrentKeyboardLayoutInputSource();
    CFDataRef layout_data = src ? (CFDataRef)TISGetInputSourceProperty(src, kTISPropertyUnicodeKeyLayoutData) : NULL;
    if (!layout_data) {
        if (src) CFRelease(src);
        src = TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
        layout_data = src ? (CFDataRef)TISGetInputSourceProperty(src, kTISPropertyUnicodeKeyLayoutData) : NULL;
    }
    if (layout_data) {
        const UCKeyboardLayout *layout = (const UCKeyboardLayout *)CFDataGetBytePtr(layout_data);
        if (layout) {
            UInt32 kb_type = LMGetKbdType();
            for (UInt16 kc = 0; kc < 128; kc++) {
                UInt32 dead = 0;
                UniChar chars[4] = {0};
                UniCharCount len = 0;
                UInt32 mods = command ? ((cmdKey >> 8) & 0xFF) : 0;
                OSStatus st = UCKeyTranslate(layout, kc, kUCKeyActionDisplay, mods, kb_type, kUCKeyTranslateNoDeadKeysBit, &dead, 4, &len, chars);
                UniChar lower = (chars[0] >= 'A' && chars[0] <= 'Z') ? (UniChar)(chars[0] + 32) : chars[0];
                if (st == noErr && len == 1 && lower == ch) {
                    found = (CGKeyCode)kc;
                    break;
                }
            }
        }
    }
    if (src) CFRelease(src);
    return found;
}

static CGKeyCode resolve_v_keycode(void) { return resolve_keycode('v', false, (CGKeyCode)9); }

// Cmd+Z for Hex's undo, resolved through the layout like paste's V (6 = ANSI Z).
CGKeyCode hex_mac_undo_keycode(void) {
    __block CGKeyCode code = (CGKeyCode)6;
    on_main(^{ code = resolve_keycode('z', true, (CGKeyCode)6); });
    return code;
}

#define HEX_V_KEYCODE_UNCACHED (-1)
static _Atomic int32_t g_cached_v_keycode = HEX_V_KEYCODE_UNCACHED;

static void hex_tis_input_source_changed(CFNotificationCenterRef c, void *o, CFStringRef n, const void *obj, CFDictionaryRef info) {
    (void)c, (void)o, (void)n, (void)obj, (void)info;
    atomic_store_explicit(&g_cached_v_keycode, HEX_V_KEYCODE_UNCACHED, memory_order_release);
}

static void ensure_tis_layout_observer(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        CFNotificationCenterRef dist = CFNotificationCenterGetDistributedCenter();
        if (dist) CFNotificationCenterAddObserver(dist, NULL, hex_tis_input_source_changed, kTISNotifySelectedKeyboardInputSourceChanged, NULL, CFNotificationSuspensionBehaviorDeliverImmediately);
    });
}

static CGKeyCode cached_v_keycode(void) {
    ensure_tis_layout_observer();
    int32_t cached = atomic_load_explicit(&g_cached_v_keycode, memory_order_acquire);
    if (cached >= 0) return (CGKeyCode)cached;
    __block CGKeyCode resolved = (CGKeyCode)9;
    on_main(^{ resolved = resolve_v_keycode(); });
    atomic_store_explicit(&g_cached_v_keycode, (int32_t)resolved, memory_order_release);
    return resolved;
}

uint64_t hex_mac_ax_trusted(void) {
    return AXIsProcessTrusted() ? 1u : 0u;
}

int64_t hex_mac_pb_change_count(void) {
    __block int64_t cc = 0;
    on_main(^{ @autoreleasepool { cc = (int64_t)[[NSPasteboard generalPasteboard] changeCount]; } });
    return cc;
}

uint64_t hex_mac_pb_snapshot(void) {
    __block uint64_t out = 0;
    on_main(^{
        @autoreleasepool {
            ensure_tis_layout_observer();
            if (atomic_load_explicit(&g_cached_v_keycode, memory_order_acquire) < 0) {
                atomic_store_explicit(&g_cached_v_keycode, (int32_t)resolve_v_keycode(), memory_order_release);
            }
            NSPasteboard *pb = [NSPasteboard generalPasteboard];
            NSInteger cc = pb.changeCount;
            // A second key-down during the slow-reader grace period must not
            // consume our own promise or replace the original clipboard.
            if (current_paste.deferred && current_paste.changeCount == cc) {
                out = (uint64_t)(uintptr_t)CFBridgingRetain(current_paste.deferred);
                return;
            }
            NSArray<NSPasteboardItem *> *items = pb.pasteboardItems;
            if (!items) return;
            NSMutableArray<NSDictionary<NSPasteboardType, NSData *> *> *saved = [NSMutableArray array];
            const NSUInteger kMaxTotalBytes = 16u * 1024u * 1024u;
            NSUInteger totalBytes = 0;
            for (NSPasteboardItem *item in items) {
                NSMutableDictionary<NSPasteboardType, NSData *> *dict = [NSMutableDictionary dictionary];
                for (NSPasteboardType t in item.types) {
                    // A partial snapshot is never safe to restore.
                    if (should_skip_pasteboard_type(t)) return;
                    NSData *d = [item dataForType:t];
                    if (!d || d.length > kMaxTotalBytes - totalBytes) return;
                    totalBytes += d.length;
                    dict[t] = [d copy];
                }
                if (dict.count > 0) [saved addObject:dict];
            }
            if (saved.count != items.count || pb.changeCount != cc) return;
            HexPbSnapshot *snap = [[HexPbSnapshot alloc] init];
            snap.items = saved;
            out = (uint64_t)(uintptr_t)CFBridgingRetain(snap);
        }
    });
    return out;
}

static bool restore_items(NSPasteboard *pb, HexPbSnapshot *snap, NSInteger expected) {
    if (snap.items.count == 0) return false;
    NSMutableArray<NSPasteboardItem *> *objs = [NSMutableArray arrayWithCapacity:snap.items.count];
    bool from_remote = false;
    for (NSDictionary<NSPasteboardType, NSData *> *dict in snap.items) {
        NSPasteboardItem *item = [[NSPasteboardItem alloc] init];
        for (NSPasteboardType t in dict) {
            if ([t caseInsensitiveCompare:@"com.apple.is-remote-clipboard"] == NSOrderedSame) {
                from_remote = true;
            }
            if (![item setData:dict[t] forType:t]) return false;
        }
        [objs addObject:item];
    }
    if (pb.changeCount != expected) return false;
    if (from_remote) {
        [pb prepareForNewContentsWithOptions:NSPasteboardContentsCurrentHostOnly];
    } else {
        [pb clearContents];
    }
    return [pb writeObjects:objs];
}

uint64_t hex_mac_pb_restore(uint64_t snap_handle) {
    if (!snap_handle) return 0;
    __block uint64_t ok = 0;
    on_main(^{
        @autoreleasepool {
            HexPbSnapshot *snap = CFBridgingRelease((CFTypeRef)(uintptr_t)snap_handle);
            HexPasteText *paste = current_paste;
            if (!paste || snap.items.count == 0) return;
            NSPasteboard *pb = [NSPasteboard generalPasteboard];
            if (pb.changeCount != paste.changeCount) return;
            if (!paste.requested) {
                paste.deferred = snap;
                ok = 1;
                return;
            }
            current_paste = nil; g_paced_target_pid = 0;
            ok = restore_items(pb, snap, paste.changeCount);
        }
    });
    return ok;
}

uint64_t hex_mac_pb_drop(uint64_t snap_handle) {
    if (!snap_handle) return 0;
    @autoreleasepool { CFRelease((CFTypeRef)(uintptr_t)snap_handle); }
    return 1;
}

static bool mark_transient(NSPasteboardItem *item) {
    NSData *empty = [NSData data];
    return [item setData:empty forType:@"org.nspasteboard.TransientType"]
        && [item setData:empty forType:@"org.nspasteboard.AutoGeneratedType"];
}

static void schedule_paste_cleanup(HexPasteText *paste, NSPasteboard *pb, uint64_t delay_ns) {
    __weak HexPasteText *weakPaste = paste;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)delay_ns), dispatch_get_main_queue(), ^{
        HexPasteText *pending = weakPaste;
        if (!pending || current_paste != pending) return;
        if (atomic_load_explicit(&g_paced_typing_active, memory_order_acquire) != 0) {
            schedule_paste_cleanup(pending, pb, 500ULL * NSEC_PER_MSEC); return;
        }
        current_paste = nil; g_paced_target_pid = 0;
        if (pending.deferred && pending.requested) {
            restore_items(pb, pending.deferred, pending.changeCount);
        } else if (!pending.requested && pb.changeCount == pending.changeCount) {
            // Unread: rewrite without CurrentHostOnly, keeping clipboard-manager markers (Hex #4088).
            NSPasteboardItem *kept = [[NSPasteboardItem alloc] init];
            if ([kept setString:pending.text forType:NSPasteboardTypeString] && mark_transient(kept)) {
                [pb clearContents]; [pb writeObjects:@[kept]];
            }
        }
        pending.deferred = nil;
    });
}

static uint64_t pb_write_impl(const uint8_t *utf8, uint64_t len, bool transient) {
    if (!utf8 && len > 0) return 0;
    NSString *s = len > 0 ? [[NSString alloc] initWithBytes:utf8 length:(NSUInteger)len encoding:NSUTF8StringEncoding] : @"";
    if (!s) return 0;
    __block uint64_t ok = 0;
    on_main(^{
        @autoreleasepool {
            NSPasteboardItem *item = [[NSPasteboardItem alloc] init];
            HexPasteText *paste = nil;
            if (transient) {
                paste = [HexPasteText new]; paste.text = s;
                if (![item setDataProvider:paste forTypes:@[NSPasteboardTypeString]] || !mark_transient(item)) return;
            } else if (![item setString:s forType:NSPasteboardTypeString]) return;
            NSPasteboard *pb = [NSPasteboard generalPasteboard];
            current_paste = nil; g_paced_target_pid = 0;
            if (transient) [pb prepareForNewContentsWithOptions:NSPasteboardContentsCurrentHostOnly];
            else [pb clearContents];
            ok = [pb writeObjects:@[item]] ? 1u : 0u;
            if (!ok || !paste) return;
            paste.changeCount = pb.changeCount; current_paste = paste;
            schedule_paste_cleanup(paste, pb, 2ULL * NSEC_PER_SEC);
        }
    });
    return ok;
}

uint64_t hex_mac_pb_write_text(const uint8_t *utf8, uint64_t len) { return pb_write_impl(utf8, len, true); }
uint64_t hex_mac_pb_write_user_text(const uint8_t *utf8, uint64_t len) { return pb_write_impl(utf8, len, false); }

static CGEventSourceRef make_private_event_source(void) {
    CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStatePrivate);
    if (src) CGEventSourceSetLocalEventsSuppressionInterval(src, 0.0);
    return src;
}

static bool post_key_pair(CGEventSourceRef src, CGKeyCode kc, CGEventFlags flags, const unichar *units, UniCharCount n) {
    CGEventRef down = CGEventCreateKeyboardEvent(src, kc, true);
    CGEventRef up = CGEventCreateKeyboardEvent(src, kc, false);
    bool ok = (down && up);
    if (ok) {
        CGEventSetFlags(down, flags);
        CGEventSetFlags(up, flags);
        if (units && n > 0) {
            CGEventKeyboardSetUnicodeString(down, n, units);
            CGEventKeyboardSetUnicodeString(up, n, units);
        }
        CGEventSetIntegerValueField(down, kCGEventSourceUserData, HEX_SYNTHETIC_EVENT_TAG);
        CGEventSetIntegerValueField(up, kCGEventSourceUserData, HEX_SYNTHETIC_EVENT_TAG);
        CGEventPost(kCGSessionEventTap, down);
        CGEventPost(kCGSessionEventTap, up);
    }
    if (down) CFRelease(down);
    if (up) CFRelease(up);
    return ok;
}

static dispatch_queue_t paced_typing_queue(void) {
    static dispatch_queue_t q = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.paced-typing", attr);
    });
    return q;
}

static bool frontmost_matches_rdp(pid_t target_pid, NSString *target_bid) {
    __block bool same = false;
    on_main(^{
        NSRunningApplication *front = [[NSWorkspace sharedWorkspace] frontmostApplication];
        NSString *bid = front.bundleIdentifier;
        same = front.processIdentifier == target_pid && bid && [bid caseInsensitiveCompare:target_bid] == NSOrderedSame && hex_is_remote_desktop_bundle_cstr(bid.UTF8String);
    });
    return same;
}

static void start_paced_typing(NSString *text, pid_t target_pid, NSString *target_bid, HexPasteText *pasteObj) {
    atomic_fetch_add_explicit(&g_paced_typing_active, 1u, memory_order_acq_rel);
    dispatch_async(paced_typing_queue(), ^{
        @autoreleasepool {
            usleep(50000);
            bool completed = false;
            CGEventSourceRef src = make_private_event_source();
            if (src) {
                NSUInteger i = 0, len = text.length;
                while (i < len) {
                    if (!frontmost_matches_rdp(target_pid, target_bid)) break;
                    unichar units[2] = { [text characterAtIndex:i++], 0 };
                    BOOL is_nl = (units[0] == '\n' || units[0] == '\r');
                    UniCharCount n = 1;
                    if (units[0] == '\r' && i < len && [text characterAtIndex:i] == '\n') i++;
                    else if (!is_nl && units[0] >= 0xD800 && units[0] <= 0xDBFF && i < len) {
                        unichar lo = [text characterAtIndex:i];
                        if (lo >= 0xDC00 && lo <= 0xDFFF) units[n++] = [text characterAtIndex:i++];
                    }
                    if (is_nl) post_key_pair(src, (CGKeyCode)36, kCGEventFlagMaskShift, NULL, 0);
                    else post_key_pair(src, (CGKeyCode)0, (CGEventFlags)0, units, n);
                    if (i < len) usleep(4000);
                }
                completed = (i >= len);
                CFRelease(src);
            }
            if (completed && pasteObj) {
                on_main(^{ if (current_paste == pasteObj) { pasteObj.requested = YES; g_paced_target_pid = target_pid; } });
            }
            atomic_fetch_sub_explicit(&g_paced_typing_active, 1u, memory_order_release);
        }
    });
}

uint64_t hex_mac_send_cmd_v(void) {
    if (!AXIsProcessTrusted()) return 0;
    __block bool use_paced = false; __block pid_t target_pid = 0;
    __block NSString *paced_text = nil, *target_bid = nil;
    __block HexPasteText *paste_obj = nil;
    on_main(^{
        NSRunningApplication *front = [[NSWorkspace sharedWorkspace] frontmostApplication];
        NSString *bid = front.bundleIdentifier;
        if (bid && hex_is_remote_desktop_bundle_cstr(bid.UTF8String) && current_paste && current_paste.changeCount == [NSPasteboard generalPasteboard].changeCount) {
            use_paced = true; paste_obj = current_paste; paced_text = current_paste.text;
            target_bid = [bid copy]; target_pid = front.processIdentifier;
        }
    });
    if (use_paced) {
        if (paced_text.length > 0) start_paced_typing(paced_text, target_pid, target_bid, paste_obj);
        return 1u;
    }
    CGEventSourceRef src = make_private_event_source();
    if (!src) return 0;
    bool ok = post_key_pair(src, cached_v_keycode(), kCGEventFlagMaskCommand, NULL, 0);
    CFRelease(src);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_send_return(void) {
    if (!AXIsProcessTrusted() || IsSecureEventInputEnabled()) return 0;
    if (atomic_load_explicit(&g_paced_typing_active, memory_order_acquire) != 0) return 0;
    // Never submit an editor's previous contents while Cmd+V is still queued.
    __block bool ready = false;
    on_main(^{
        if (atomic_load_explicit(&g_paced_typing_active, memory_order_acquire) != 0) return;
        ready = current_paste.requested && current_paste.changeCount == [NSPasteboard generalPasteboard].changeCount;
        if (ready && g_paced_target_pid != 0) ready = ([[NSWorkspace sharedWorkspace] frontmostApplication].processIdentifier == g_paced_target_pid);
    });
    if (!ready) return 0;
    CGEventSourceRef src = make_private_event_source();
    if (!src) return 0;
    bool ok = post_key_pair(src, (CGKeyCode)36, (CGEventFlags)0, NULL, 0);
    CFRelease(src);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_frontmost_app(uint8_t *bundle_out, uint64_t bundle_cap, int64_t *pid_out, uint64_t pid_cap) {
    __block uint64_t out_n = 0;
    on_main(^{
        @autoreleasepool {
            NSRunningApplication *app = [[NSWorkspace sharedWorkspace] frontmostApplication];
            if (!app) return;
            if (pid_out && pid_cap > 0) pid_out[0] = (int64_t)app.processIdentifier;
            NSString *bid = app.bundleIdentifier ?: @"";
            const char *utf8 = bid.UTF8String;
            uint64_t len = utf8 ? strlen(utf8) : 0;
            uint64_t n = hex_utf8_safe_prefix(utf8, len, bundle_cap);
            if (bundle_out && n > 0) memcpy(bundle_out, utf8, (size_t)n);
            out_n = n;
        }
    });
    return out_n;
}

uint64_t hex_mac_open_settings_pane(uint64_t kind) {
    static NSString *const urls[] = {
        @"x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        @"x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        @"x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent",
        @"https://opencode.ai",
        @"x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        @"x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars",
    };
    NSURL *url = kind < sizeof(urls) / sizeof(urls[0]) ? [NSURL URLWithString:urls[kind]] : nil;
    if (!url) return 0;
    __block uint64_t ok = 0;
    on_main(^{ @autoreleasepool { // Register a TCC row on explicit user clicks; kind 4 is shared with system audio.
        if (kind == 1 && !AXIsProcessTrusted())
            (void)AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)@{ (__bridge NSString *)kAXTrustedCheckOptionPrompt : @YES });
        else if (kind == 2 && !CGPreflightListenEventAccess()) (void)CGRequestListenEventAccess();
        ok = [[NSWorkspace sharedWorkspace] openURL:url] ? 1u : 0u;
    } });
    return ok;
}

uint64_t hex_mac_bundle_resources_dir(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0) return 0;
    @autoreleasepool {
        NSString *res = [[NSBundle mainBundle] resourcePath];
        if (!res || res.length == 0) return 0;
        const char *utf8 = res.UTF8String;
        uint64_t len = utf8 ? strlen(utf8) : 0;
        uint64_t n = hex_utf8_safe_prefix(utf8, len, cap);
        if (n > 0) memcpy(out, utf8, (size_t)n);
        return n;
    }
}

static dispatch_queue_t wav_archive_queue(void) {
    static dispatch_queue_t q = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        q = dispatch_queue_create("com.kitlangton.blood-hex.wav-archive", dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0));
    });
    return q;
}

uint64_t hex_mac_write_file_async(const uint8_t *path, uint64_t path_len, const uint8_t *bytes, uint64_t len) {
    if (!path || path_len == 0 || (!bytes && len > 0) || memchr(path, '\0', (size_t)path_len) != NULL) return 0;
    @autoreleasepool {
        NSString *ns_path = [[NSString alloc] initWithBytes:path length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
        if (!ns_path || ns_path.length == 0) return 0;
        NSData *payload = len > 0 ? [NSData dataWithBytes:bytes length:(NSUInteger)len] : [NSData data];
        if (!payload) return 0;
        dispatch_async(wav_archive_queue(), ^{
            @autoreleasepool {
                NSString *dir = [ns_path stringByDeletingLastPathComponent];
                if (dir.length > 0) [[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
                [payload writeToFile:ns_path options:NSDataWritingAtomic error:nil];
            }
        });
        return 1u;
    }
}
#endif
