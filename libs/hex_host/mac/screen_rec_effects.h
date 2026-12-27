// Passive, thread-safe recording effect-layer capture (Hex #4247).
// Records clicks and allowlisted non-text shortcuts during active screen
// recording and atomically writes `<video_path>.hex-layers.json` on clean stop.
// Default flags are 0, so no global event monitor is installed unless enabled.
#ifndef HEX_SCREEN_REC_EFFECTS_H
#define HEX_SCREEN_REC_EFFECTS_H

#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#include <errno.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

enum {
    HEX_REC_FX_CLICKS = 1ull << 0,
    HEX_REC_FX_KEYS   = 1ull << 1,
    HEX_REC_FX_MAX_EVENTS = 2048u,
};

typedef enum {
    HEX_FX_EV_CLICK = 0,
    HEX_FX_EV_KEY   = 1,
} HexFxEventKind;

typedef struct {
    uint8_t kind;
    uint8_t button;
    uint64_t t_ms;
    double x;
    double y;
    char label[32];
} HexFxEvent;

static _Atomic uint64_t g_fx_flags = 0;
static pthread_mutex_t g_fx_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_fx_gen = 0;
static bool g_fx_active = false;
static bool g_fx_session_open = false;
static bool g_fx_track_clicks = false;
static bool g_fx_track_keys = false;
static CGRect g_fx_rect = { { 0.0, 0.0 }, { 0.0, 0.0 } };
static uint64_t g_fx_start_ms = 0;
static uint32_t g_fx_count = 0;
static HexFxEvent g_fx_events[HEX_REC_FX_MAX_EVENTS];
static id g_fx_monitor = nil;

static inline uint64_t hex_fx_now_ms(void) {
    return (uint64_t)(clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ULL);
}

static inline void hex_rec_effects_set_flags(uint64_t flags) {
    atomic_store_explicit(&g_fx_flags, flags & (HEX_REC_FX_CLICKS | HEX_REC_FX_KEYS), memory_order_release);
}

static inline uint64_t hex_rec_effects_get_flags(void) {
    return atomic_load_explicit(&g_fx_flags, memory_order_acquire);
}

static inline const char *hex_fx_special_key_name(uint16_t kc) {
    switch (kc) {
        case kVK_Escape:        return "Esc";
        case kVK_Tab:           return "Tab";
        case kVK_Return:        return "Return";
        case kVK_ANSI_KeypadEnter: return "Enter";
        case kVK_Delete:        return "Delete";
        case kVK_ForwardDelete: return "FwdDel";
        case kVK_LeftArrow:     return "Left";
        case kVK_RightArrow:    return "Right";
        case kVK_UpArrow:       return "Up";
        case kVK_DownArrow:     return "Down";
        case kVK_Home:          return "Home";
        case kVK_End:           return "End";
        case kVK_PageUp:        return "PgUp";
        case kVK_PageDown:      return "PgDn";
        case kVK_F1:  return "F1";  case kVK_F2:  return "F2";  case kVK_F3:  return "F3";
        case kVK_F4:  return "F4";  case kVK_F5:  return "F5";  case kVK_F6:  return "F6";
        case kVK_F7:  return "F7";  case kVK_F8:  return "F8";  case kVK_F9:  return "F9";
        case kVK_F10: return "F10"; case kVK_F11: return "F11"; case kVK_F12: return "F12";
        default: return NULL;
    }
}

static inline const char *hex_fx_chord_key_name(uint16_t kc) {
    switch (kc) {
        case kVK_ANSI_A: return "A"; case kVK_ANSI_B: return "B"; case kVK_ANSI_C: return "C";
        case kVK_ANSI_D: return "D"; case kVK_ANSI_E: return "E"; case kVK_ANSI_F: return "F";
        case kVK_ANSI_G: return "G"; case kVK_ANSI_H: return "H"; case kVK_ANSI_I: return "I";
        case kVK_ANSI_J: return "J"; case kVK_ANSI_K: return "K"; case kVK_ANSI_L: return "L";
        case kVK_ANSI_M: return "M"; case kVK_ANSI_N: return "N"; case kVK_ANSI_O: return "O";
        case kVK_ANSI_P: return "P"; case kVK_ANSI_Q: return "Q"; case kVK_ANSI_R: return "R";
        case kVK_ANSI_S: return "S"; case kVK_ANSI_T: return "T"; case kVK_ANSI_U: return "U";
        case kVK_ANSI_V: return "V"; case kVK_ANSI_W: return "W"; case kVK_ANSI_X: return "X";
        case kVK_ANSI_Y: return "Y"; case kVK_ANSI_Z: return "Z";
        case kVK_ANSI_0: return "0"; case kVK_ANSI_1: return "1"; case kVK_ANSI_2: return "2";
        case kVK_ANSI_3: return "3"; case kVK_ANSI_4: return "4"; case kVK_ANSI_5: return "5";
        case kVK_ANSI_6: return "6"; case kVK_ANSI_7: return "7"; case kVK_ANSI_8: return "8";
        case kVK_ANSI_9: return "9";
        default: return NULL;
    }
}

// Strict non-text policy: never inspects typed Unicode characters or secure input.
static inline bool hex_fx_format_key(NSEvent *event, char *out, size_t cap) {
    if (!event || !out || cap == 0 || event.isARepeat || IsSecureEventInputEnabled()) return false;
    NSEventModifierFlags mods = event.modifierFlags;
    bool ctrl = (mods & NSEventModifierFlagControl) != 0;
    bool opt = (mods & NSEventModifierFlagOption) != 0;
    bool shift = (mods & NSEventModifierFlagShift) != 0;
    bool cmd = (mods & NSEventModifierFlagCommand) != 0;
    uint16_t kc = event.keyCode;
    if (kc == kVK_Space) return false;
    const char *key = hex_fx_special_key_name(kc);
    if (!key && (cmd || ctrl)) key = hex_fx_chord_key_name(kc);
    if (!key) return false;
    int n = snprintf(out, cap, "%s%s%s%s%s",
                     ctrl ? "\xE2\x8C\x83" : "",
                     opt ? "\xE2\x8C\xA5" : "",
                     shift ? "\xE2\x87\xA7" : "",
                     cmd ? "\xE2\x8C\x98" : "",
                     key);
    return n > 0 && (size_t)n < cap;
}

static inline void hex_fx_handle_event(uint64_t gen, NSEvent *event) {
    if (!event) return;
    NSEventType ty = event.type;
    HexFxEvent ev;
    memset(&ev, 0, sizeof(ev));
    bool isClick = (ty == NSEventTypeLeftMouseDown || ty == NSEventTypeRightMouseDown);
    if (isClick) {
        ev.kind = HEX_FX_EV_CLICK;
        ev.button = (ty == NSEventTypeRightMouseDown) ? 1u : 0u;
    } else if (ty == NSEventTypeKeyDown) {
        if (!hex_fx_format_key(event, ev.label, sizeof(ev.label))) return;
        ev.kind = HEX_FX_EV_KEY;
    } else {
        return;
    }
    NSPoint loc = NSEvent.mouseLocation;
    CGFloat mainH = CGDisplayBounds(CGMainDisplayID()).size.height;
    double qx = (double)loc.x;
    double qy = (double)mainH - (double)loc.y;
    uint64_t now = hex_fx_now_ms();

    pthread_mutex_lock(&g_fx_mu);
    if (g_fx_active && g_fx_gen == gen && g_fx_count < HEX_REC_FX_MAX_EVENTS) {
        bool accept = false;
        if (isClick && g_fx_track_clicks) {
            if (g_fx_rect.size.width > 0.0 && g_fx_rect.size.height > 0.0 &&
                isfinite(qx) && isfinite(qy) &&
                CGRectContainsPoint(g_fx_rect, CGPointMake(qx, qy))) {
                ev.x = qx - g_fx_rect.origin.x;
                ev.y = qy - g_fx_rect.origin.y;
                accept = isfinite(ev.x) && isfinite(ev.y);
            }
        } else if (!isClick && g_fx_track_keys) {
            accept = true;
        }
        if (accept) {
            ev.t_ms = (now >= g_fx_start_ms) ? (now - g_fx_start_ms) : 0u;
            g_fx_events[g_fx_count++] = ev;
        }
    }
    pthread_mutex_unlock(&g_fx_mu);
}

static inline void hex_fx_remove_monitor_async(id mon) {
    if (!mon) return;
    if ([NSThread isMainThread]) {
        [NSEvent removeMonitor:mon];
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{
            [NSEvent removeMonitor:mon];
        });
    }
}

static inline void hex_fx_install_monitor_async(uint64_t gen, bool track_clicks, bool track_keys) {
    if ((!track_clicks && !track_keys) || !NSApp) return;
    NSEventMask mask = 0;
    if (track_clicks) mask |= NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown;
    if (track_keys) mask |= NSEventMaskKeyDown;
    dispatch_async(dispatch_get_main_queue(), ^{
        id mon = [NSEvent addGlobalMonitorForEventsMatchingMask:mask handler:^(NSEvent *event) {
            hex_fx_handle_event(gen, event);
        }];
        if (!mon) return;
        bool keep = false;
        pthread_mutex_lock(&g_fx_mu);
        if (g_fx_gen == gen && g_fx_active) {
            g_fx_monitor = mon;
            keep = true;
        }
        pthread_mutex_unlock(&g_fx_mu);
        if (!keep) [NSEvent removeMonitor:mon];
    });
}

static inline void hex_rec_effects_start(CGRect capture_rect, bool track_clicks, bool track_keys) {
    pthread_mutex_lock(&g_fx_mu);
    id oldMon = g_fx_monitor;
    g_fx_monitor = nil;
    uint64_t gen = ++g_fx_gen;
    g_fx_count = 0;
    g_fx_track_clicks = track_clicks;
    g_fx_track_keys = track_keys;
    g_fx_rect = capture_rect;
    g_fx_start_ms = hex_fx_now_ms();
    g_fx_session_open = true;
    g_fx_active = (track_clicks || track_keys);
    pthread_mutex_unlock(&g_fx_mu);

    hex_fx_remove_monitor_async(oldMon);
    hex_fx_install_monitor_async(gen, track_clicks, track_keys);
}

static inline void hex_rec_effects_update_live(CGRect capture_rect, uint64_t flags, uint64_t rec_start_ms) {
    bool track_clicks = (flags & HEX_REC_FX_CLICKS) != 0u;
    bool track_keys = (flags & HEX_REC_FX_KEYS) != 0u;
    bool want = (track_clicks || track_keys);
    bool reinstall = false;
    uint64_t gen = 0;
    id oldMon = nil;

    pthread_mutex_lock(&g_fx_mu);
    if (!g_fx_active) {
        if (want) {
            if (!g_fx_session_open) {
                g_fx_count = 0;
                g_fx_rect = capture_rect;
                g_fx_start_ms = (rec_start_ms > 0u) ? rec_start_ms : hex_fx_now_ms();
                g_fx_session_open = true;
            }
            oldMon = g_fx_monitor;
            g_fx_monitor = nil;
            gen = ++g_fx_gen;
            g_fx_active = true;
            g_fx_track_clicks = track_clicks;
            g_fx_track_keys = track_keys;
            reinstall = true;
        }
    } else if (!want) {
        oldMon = g_fx_monitor;
        g_fx_monitor = nil;
        ++g_fx_gen;
        g_fx_active = false;
        g_fx_track_clicks = false;
        g_fx_track_keys = false;
    } else {
        bool maskChanged = (track_clicks != g_fx_track_clicks) || (track_keys != g_fx_track_keys);
        g_fx_track_clicks = track_clicks;
        g_fx_track_keys = track_keys;
        if (maskChanged) {
            oldMon = g_fx_monitor;
            g_fx_monitor = nil;
            gen = ++g_fx_gen;
            reinstall = true;
        }
    }
    pthread_mutex_unlock(&g_fx_mu);

    hex_fx_remove_monitor_async(oldMon);
    if (reinstall) hex_fx_install_monitor_async(gen, track_clicks, track_keys);
}

static inline void hex_fx_append_cstr(NSMutableData *buf, const char *s) {
    if (s && s[0] != '\0') [buf appendBytes:s length:strlen(s)];
}

static inline void hex_fx_append_json_str(NSMutableData *buf, const char *s) {
    [buf appendBytes:"\"" length:1];
    for (const unsigned char *p = (const unsigned char *)s; p && *p != '\0'; p++) {
        unsigned char c = *p;
        if (c == '"')       [buf appendBytes:"\\\"" length:2];
        else if (c == '\\') [buf appendBytes:"\\\\" length:2];
        else if (c == '\b') [buf appendBytes:"\\b" length:2];
        else if (c == '\f') [buf appendBytes:"\\f" length:2];
        else if (c == '\n') [buf appendBytes:"\\n" length:2];
        else if (c == '\r') [buf appendBytes:"\\r" length:2];
        else if (c == '\t') [buf appendBytes:"\\t" length:2];
        else if (c < 0x20u) {
            char esc[7];
            int n = snprintf(esc, sizeof(esc), "\\u%04x", (unsigned)c);
            if (n > 0) [buf appendBytes:esc length:(NSUInteger)n];
        } else {
            [buf appendBytes:p length:1];
        }
    }
    [buf appendBytes:"\"" length:1];
}

static inline bool hex_fx_write_all_fd(int fd, const uint8_t *bytes, size_t len) {
    size_t off = 0;
    while (off < len) {
        ssize_t nw = write(fd, bytes + off, len - off);
        if (nw > 0) off += (size_t)nw;
        else if (nw < 0 && errno == EINTR) continue;
        else return false;
    }
    return true;
}

static inline void hex_fx_write_sidecar(const char *video_path, CGRect rect, bool clicks, bool keys,
                                        const HexFxEvent *events, uint32_t count) {
    @autoreleasepool {
        NSMutableData *buf = [NSMutableData dataWithCapacity:160u + (NSUInteger)count * 64u];
        double rw = isfinite(rect.size.width) && rect.size.width > 0.0 ? (double)rect.size.width : 0.0;
        double rh = isfinite(rect.size.height) && rect.size.height > 0.0 ? (double)rect.size.height : 0.0;
        char hdr[224];
        int hn = snprintf(hdr, sizeof(hdr),
                          "{\"version\":1,\"width\":%.2f,\"height\":%.2f,\"camera\":false,\"drawing\":false,\"clicks\":%s,\"shortcuts\":%s,\"events\":[",
                          rw, rh, clicks ? "true" : "false", keys ? "true" : "false");
        if (hn > 0) [buf appendBytes:hdr length:(NSUInteger)hn];
        for (uint32_t i = 0; i < count; i++) {
            if (i > 0) [buf appendBytes:"," length:1];
            const HexFxEvent *ev = &events[i];
            if (ev->kind == HEX_FX_EV_CLICK) {
                char row[160];
                double x = isfinite(ev->x) ? ev->x : 0.0;
                double y = isfinite(ev->y) ? ev->y : 0.0;
                int rn = snprintf(row, sizeof(row),
                                  "{\"kind\":\"click\",\"t_ms\":%llu,\"button\":\"%s\",\"x\":%.2f,\"y\":%.2f}",
                                  (unsigned long long)ev->t_ms,
                                  ev->button ? "right" : "left", x, y);
                if (rn > 0) [buf appendBytes:row length:(NSUInteger)rn];
            } else {
                char pre[64];
                int pn = snprintf(pre, sizeof(pre),
                                  "{\"kind\":\"key\",\"t_ms\":%llu,\"label\":",
                                  (unsigned long long)ev->t_ms);
                if (pn > 0) [buf appendBytes:pre length:(NSUInteger)pn];
                hex_fx_append_json_str(buf, ev->label);
                [buf appendBytes:"}" length:1];
            }
        }
        hex_fx_append_cstr(buf, "]}");

        char *finalPath = NULL;
        char *tmpPath = NULL;
        if (asprintf(&finalPath, "%s.hex-layers.json", video_path) < 0 || !finalPath) { free(finalPath); return; }
        struct stat st;
        if (lstat(finalPath, &st) == 0 && (S_ISDIR(st.st_mode) || S_ISLNK(st.st_mode))) { free(finalPath); return; }
        if (asprintf(&tmpPath, "%s.hex-layers.XXXXXX", video_path) < 0 || !tmpPath) { free(finalPath); free(tmpPath); return; }
        int fd = mkstemp(tmpPath);
        if (fd >= 0) {
            bool ok = hex_fx_write_all_fd(fd, (const uint8_t *)buf.bytes, (size_t)buf.length) &&
                      (fchmod(fd, S_IRUSR | S_IWUSR) == 0);
            if (close(fd) != 0) ok = false;
            if (!ok || rename(tmpPath, finalPath) != 0) unlink(tmpPath);
        }
        free(tmpPath);
        free(finalPath);
    }
}

static inline void hex_rec_effects_finish(const char *video_path, bool save) {
    bool clicks = false, keys = false;
    CGRect rect = CGRectZero;
    uint32_t count = 0;
    HexFxEvent *copy = NULL;
    bool shouldWrite = false;

    pthread_mutex_lock(&g_fx_mu);
    id oldMon = g_fx_monitor;
    g_fx_monitor = nil;
    ++g_fx_gen;
    clicks = g_fx_track_clicks;
    keys = g_fx_track_keys;
    rect = g_fx_rect;
    count = g_fx_count;
    if (save && video_path && video_path[0] != '\0' && (clicks || keys || count > 0)) {
        shouldWrite = true;
        if (count > 0) {
            copy = (HexFxEvent *)malloc((size_t)count * sizeof(HexFxEvent));
            if (copy) memcpy(copy, g_fx_events, (size_t)count * sizeof(HexFxEvent));
            else count = 0;
        }
    }
    g_fx_active = false;
    g_fx_session_open = false;
    g_fx_track_clicks = false;
    g_fx_track_keys = false;
    g_fx_count = 0;
    pthread_mutex_unlock(&g_fx_mu);

    hex_fx_remove_monitor_async(oldMon);
    if (shouldWrite) hex_fx_write_sidecar(video_path, rect, clicks, keys, copy, count);
    free(copy);
}

#endif // HEX_SCREEN_REC_EFFECTS_H
