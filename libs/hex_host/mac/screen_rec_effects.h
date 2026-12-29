// Passive, thread-safe recording effect-layer capture (Hex #4247, #4260).
// Records clicks, allowlisted non-text shortcuts, live ink strokes (via srfx_*),
// and camera PiP spans during active screen recording using a pause-safe
// host-clock timeline, and atomically writes `<video_path>.hex-layers.json` on clean stop.
// Default flags are 0, so no global event monitor is installed unless clicks/keys are enabled.
// Imported only by screen_rec_mac.m (exports internal non-`hex_mac_` `srfx_*` hooks).
#ifndef HEX_SCREEN_REC_EFFECTS_H
#define HEX_SCREEN_REC_EFFECTS_H

#import "rec_layer_types.h"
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
#include <unistd.h>

enum {
    HEX_REC_FX_CLICKS = 1ull << 0,
    HEX_REC_FX_KEYS   = 1ull << 1,
    HEX_REC_FX_MAX_EVENTS = 2048u,
    HEX_REC_FX_MAX_STROKES = 256u,
    HEX_REC_FX_MAX_STROKE_PTS = 512u,
    HEX_REC_FX_MAX_TOTAL_PTS = 32768u,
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

typedef struct {
    float x;
    float y;
    uint32_t dt_ms;
} HexFxStrokePt;

typedef struct {
    uint64_t id;
    uint64_t start_ms;
    uint64_t lift_ms;
    uint64_t end_ms;
    uint64_t fade_ms;
    uint32_t rgb;
    float width;
    uint8_t tool; // HEX_FX_TOOL_INK or HEX_FX_TOOL_LASER
    bool open;
    uint32_t pt_count;
    uint32_t pt_cap;
    HexFxStrokePt *pts;
} HexFxStroke;

static _Atomic uint64_t g_fx_flags = 0;
static pthread_mutex_t g_fx_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_fx_gen = 0;
static bool g_fx_active = false;
static bool g_fx_session_open = false;
static bool g_fx_track_clicks = false;
static bool g_fx_track_keys = false;
static CGRect g_fx_rect = { { 0.0, 0.0 }, { 0.0, 0.0 } };
static HexFxTimeline g_fx_tl = { 0.0, 0.0, -1.0, false, false };
static uint32_t g_fx_count = 0;
static HexFxEvent g_fx_events[HEX_REC_FX_MAX_EVENTS];
static uint32_t g_fx_stroke_count = 0;
static uint32_t g_fx_total_pts = 0;
static HexFxStroke g_fx_strokes[HEX_REC_FX_MAX_STROKES];
static id g_fx_monitor = nil;

static inline void hex_fx_free_strokes(HexFxStroke *arr, uint32_t count) {
    if (!arr) return;
    for (uint32_t i = 0; i < count; i++) {
        free(arr[i].pts);
        arr[i].pts = NULL;
        arr[i].pt_count = 0;
        arr[i].pt_cap = 0;
    }
}

static inline void hex_fx_clear_strokes_locked(void) {
    hex_fx_free_strokes(g_fx_strokes, g_fx_stroke_count);
    g_fx_stroke_count = 0;
    g_fx_total_pts = 0;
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
    double nowSec = hex_fx_tl_host_sec();

    pthread_mutex_lock(&g_fx_mu);
    if (g_fx_active && g_fx_gen == gen && g_fx_count < HEX_REC_FX_MAX_EVENTS) {
        uint64_t tMs = 0u;
        bool accept = hex_fx_tl_map_ms(&g_fx_tl, nowSec, &tMs);
        if (accept && isClick) {
            accept = false;
            if (g_fx_track_clicks && g_fx_rect.size.width > 0.0 && g_fx_rect.size.height > 0.0 &&
                isfinite(qx) && isfinite(qy) &&
                CGRectContainsPoint(g_fx_rect, CGPointMake(qx, qy))) {
                ev.x = qx - g_fx_rect.origin.x;
                ev.y = qy - g_fx_rect.origin.y;
                accept = isfinite(ev.x) && isfinite(ev.y);
            }
        } else if (accept && !isClick) {
            accept = g_fx_track_keys;
        }
        if (accept) {
            ev.t_ms = tMs;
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

static inline void hex_rec_effects_start_at(CGRect capture_rect, bool track_clicks, bool track_keys, double start_host_sec) {
    pthread_mutex_lock(&g_fx_mu);
    id oldMon = g_fx_monitor;
    g_fx_monitor = nil;
    uint64_t gen = ++g_fx_gen;
    g_fx_count = 0;
    hex_fx_clear_strokes_locked();
    g_fx_track_clicks = track_clicks;
    g_fx_track_keys = track_keys;
    g_fx_rect = capture_rect;
    hex_fx_tl_reset(&g_fx_tl, start_host_sec);
    g_fx_session_open = true;
    g_fx_active = (track_clicks || track_keys);
    pthread_mutex_unlock(&g_fx_mu);

    hex_fx_remove_monitor_async(oldMon);
    hex_fx_install_monitor_async(gen, track_clicks, track_keys);
}

static inline void hex_rec_effects_start(CGRect capture_rect, bool track_clicks, bool track_keys) {
    hex_rec_effects_start_at(capture_rect, track_clicks, track_keys, hex_fx_tl_host_sec());
}

static inline void hex_rec_effects_anchor_frame(double frame_retimed_sec) {
    pthread_mutex_lock(&g_fx_mu);
    if (g_fx_session_open) hex_fx_tl_anchor_frame(&g_fx_tl, frame_retimed_sec);
    pthread_mutex_unlock(&g_fx_mu);
}

static inline void hex_rec_effects_set_paused(bool paused, double host_sec) {
    pthread_mutex_lock(&g_fx_mu);
    if (g_fx_session_open) hex_fx_tl_set_paused(&g_fx_tl, paused, host_sec);
    pthread_mutex_unlock(&g_fx_mu);
}

static inline void hex_rec_effects_update_live(CGRect capture_rect, uint64_t flags, double fallback_anchor_sec) {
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
                hex_fx_clear_strokes_locked();
                g_fx_rect = capture_rect;
                double a = (isfinite(fallback_anchor_sec) && fallback_anchor_sec > 0.0)
                    ? fallback_anchor_sec : hex_fx_tl_host_sec();
                hex_fx_tl_reset(&g_fx_tl, a);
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

// ---- Live ink stroke capture (Quartz global top-left -> capture-rect-relative top-left) ----
static inline bool hex_fx_stroke_push_pt_locked(HexFxStroke *s, float x, float y, uint32_t dt_ms) {
    if (!s) return false;
    if (s->pt_count > 0u) {
        HexFxStrokePt prev = s->pts[s->pt_count - 1u];
        if (hypotf(x - prev.x, y - prev.y) < 1.5f) return false;
    }
    if (s->pt_count >= HEX_REC_FX_MAX_STROKE_PTS) {
        // Downsample in-place: keep every 2nd point plus the current last point.
        uint32_t oldN = s->pt_count;
        uint32_t w = 0u;
        for (uint32_t i = 0; i < oldN; i += 2u) s->pts[w++] = s->pts[i];
        if (oldN > 1u && (oldN % 2u) == 0u) s->pts[w++] = s->pts[oldN - 1u];
        g_fx_total_pts -= (oldN - w);
        s->pt_count = w;
    }
    if (g_fx_total_pts >= HEX_REC_FX_MAX_TOTAL_PTS) return false;
    if (s->pt_count == s->pt_cap) {
        uint32_t nextCap = (s->pt_cap == 0u) ? 32u : (s->pt_cap * 2u);
        if (nextCap > HEX_REC_FX_MAX_STROKE_PTS) nextCap = HEX_REC_FX_MAX_STROKE_PTS;
        HexFxStrokePt *np = (HexFxStrokePt *)realloc(s->pts, (size_t)nextCap * sizeof(HexFxStrokePt));
        if (!np) return false;
        s->pts = np;
        s->pt_cap = nextCap;
    }
    s->pts[s->pt_count++] = (HexFxStrokePt){ x, y, dt_ms };
    g_fx_total_pts++;
    return true;
}

static inline HexFxStroke *hex_fx_find_open_stroke_locked(uint64_t stroke_id) {
    for (uint32_t i = g_fx_stroke_count; i > 0u; i--) {
        HexFxStroke *s = &g_fx_strokes[i - 1u];
        if (s->open && s->id == stroke_id) return s;
    }
    return NULL;
}

static inline void hex_fx_stroke_begin_at(uint64_t stroke_id, double qx, double qy,
                                          uint32_t rgb, double width, uint32_t tool, double host_sec) {
    if (stroke_id == 0u || !isfinite(qx) || !isfinite(qy)) return;
    pthread_mutex_lock(&g_fx_mu);
    if (g_fx_session_open && g_fx_stroke_count < HEX_REC_FX_MAX_STROKES &&
        g_fx_total_pts < HEX_REC_FX_MAX_TOTAL_PTS &&
        g_fx_rect.size.width > 0.0 && g_fx_rect.size.height > 0.0) {
        uint64_t tMs = 0u;
        if (hex_fx_tl_map_ms(&g_fx_tl, host_sec, &tMs)) {
            double rx = qx - (double)g_fx_rect.origin.x;
            double ry = qy - (double)g_fx_rect.origin.y;
            if (isfinite(rx) && isfinite(ry) &&
                rx >= -16.0 && ry >= -16.0 &&
                rx <= (double)g_fx_rect.size.width + 16.0 &&
                ry <= (double)g_fx_rect.size.height + 16.0) {
                HexFxStroke *s = &g_fx_strokes[g_fx_stroke_count];
                memset(s, 0, sizeof(*s));
                s->id = stroke_id;
                s->start_ms = tMs;
                s->lift_ms = tMs;
                s->end_ms = tMs;
                s->fade_ms = 0u;
                s->rgb = rgb & 0x00FFFFFFu;
                double w = (isfinite(width) && width > 0.5) ? fmin(64.0, width) : 4.5;
                s->width = (float)w;
                s->tool = (tool == HEX_FX_TOOL_LASER) ? (uint8_t)HEX_FX_TOOL_LASER : (uint8_t)HEX_FX_TOOL_INK;
                s->open = true;
                if (hex_fx_stroke_push_pt_locked(s, (float)rx, (float)ry, 0u)) {
                    g_fx_stroke_count++;
                } else {
                    free(s->pts);
                    memset(s, 0, sizeof(*s));
                }
            }
        }
    }
    pthread_mutex_unlock(&g_fx_mu);
}

static inline void hex_fx_stroke_point_at(uint64_t stroke_id, double qx, double qy, double host_sec) {
    if (stroke_id == 0u || !isfinite(qx) || !isfinite(qy)) return;
    pthread_mutex_lock(&g_fx_mu);
    if (g_fx_session_open) {
        uint64_t tMs = 0u;
        HexFxStroke *s = hex_fx_tl_map_ms(&g_fx_tl, host_sec, &tMs)
            ? hex_fx_find_open_stroke_locked(stroke_id) : NULL;
        if (s) {
            double rx = qx - (double)g_fx_rect.origin.x;
            double ry = qy - (double)g_fx_rect.origin.y;
            if (isfinite(rx) && isfinite(ry)) {
                uint64_t dt = (tMs >= s->start_ms) ? (tMs - s->start_ms) : 0u;
                if (dt > (uint64_t)UINT32_MAX) dt = UINT32_MAX;
                (void)hex_fx_stroke_push_pt_locked(s, (float)rx, (float)ry, (uint32_t)dt);
                if (tMs > s->lift_ms) s->lift_ms = tMs;
            }
        }
    }
    pthread_mutex_unlock(&g_fx_mu);
}

static inline void hex_fx_stroke_end_at(uint64_t stroke_id, uint64_t hold_ms, uint64_t fade_ms, double host_sec) {
    if (stroke_id == 0u) return;
    pthread_mutex_lock(&g_fx_mu);
    if (g_fx_session_open) {
        HexFxStroke *s = hex_fx_find_open_stroke_locked(stroke_id);
        if (s) {
            uint64_t tMs = hex_fx_tl_current_ms(&g_fx_tl, host_sec);
            if (tMs < s->lift_ms) tMs = s->lift_ms;
            uint64_t h = (hold_ms > 60000u) ? 60000u : hold_ms;
            uint64_t f = (fade_ms > 10000u) ? 10000u : fade_ms;
            s->lift_ms = tMs;
            s->fade_ms = f;
            s->end_ms = tMs + h + f;
            if (s->end_ms <= s->start_ms) s->end_ms = s->start_ms + 1u;
            s->open = false;
        }
    }
    pthread_mutex_unlock(&g_fx_mu);
}

static inline void hex_fx_strokes_clear_at(uint64_t fade_ms, double host_sec) {
    pthread_mutex_lock(&g_fx_mu);
    if (g_fx_session_open && g_fx_stroke_count > 0u) {
        uint64_t nowMs = hex_fx_tl_current_ms(&g_fx_tl, host_sec);
        uint64_t f = (fade_ms > 2000u) ? 2000u : fade_ms;
        uint64_t cutoff = nowMs + f;
        for (uint32_t i = 0; i < g_fx_stroke_count; i++) {
            HexFxStroke *s = &g_fx_strokes[i];
            if (s->open || s->end_ms > cutoff) {
                if (s->open) {
                    s->lift_ms = (nowMs >= s->start_ms) ? nowMs : s->start_ms;
                    s->open = false;
                }
                s->end_ms = (cutoff > s->start_ms) ? cutoff : (s->start_ms + 1u);
                uint64_t rem = s->end_ms - s->start_ms;
                s->fade_ms = (f < rem) ? f : rem;
            }
        }
    }
    pthread_mutex_unlock(&g_fx_mu);
}

// Process-local hooks called from annot_overlay_mac.m via dlsym(RTLD_DEFAULT, ...).
// Intentionally omit the `hex_mac_` prefix so the 3-OS host ABI stays unchanged.
__attribute__((visibility("default"), used))
void srfx_stroke_begin(uint64_t stroke_id, double qx, double qy, uint32_t rgb, double width, uint32_t tool);
__attribute__((visibility("default"), used))
void srfx_stroke_begin(uint64_t stroke_id, double qx, double qy, uint32_t rgb, double width, uint32_t tool) {
    hex_fx_stroke_begin_at(stroke_id, qx, qy, rgb, width, tool, hex_fx_tl_host_sec());
}

__attribute__((visibility("default"), used))
void srfx_stroke_point(uint64_t stroke_id, double qx, double qy);
__attribute__((visibility("default"), used))
void srfx_stroke_point(uint64_t stroke_id, double qx, double qy) {
    hex_fx_stroke_point_at(stroke_id, qx, qy, hex_fx_tl_host_sec());
}

__attribute__((visibility("default"), used))
void srfx_stroke_end(uint64_t stroke_id, uint64_t hold_ms, uint64_t fade_ms);
__attribute__((visibility("default"), used))
void srfx_stroke_end(uint64_t stroke_id, uint64_t hold_ms, uint64_t fade_ms) {
    hex_fx_stroke_end_at(stroke_id, hold_ms, fade_ms, hex_fx_tl_host_sec());
}

__attribute__((visibility("default"), used))
void srfx_strokes_clear(uint64_t fade_ms);
__attribute__((visibility("default"), used))
void srfx_strokes_clear(uint64_t fade_ms) {
    hex_fx_strokes_clear_at(fade_ms, hex_fx_tl_host_sec());
}

// ---- JSON sidecar serialization ----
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

static inline void hex_fx_write_sidecar_v2(const char *video_path, CGRect rect,
                                           bool clicks, bool keys,
                                           const HexFxEvent *events, uint32_t count,
                                           const HexFxStroke *strokes, uint32_t stroke_count,
                                           bool camera, bool camera_mirrored,
                                           const HexCamSpan *cam_spans, uint32_t cam_span_count) {
    if (!video_path || video_path[0] == '\0') return;
    @autoreleasepool {
        bool hasDraw = (strokes != NULL && stroke_count > 0u);
        bool hasCam = (camera && cam_spans != NULL && cam_span_count > 0u);
        NSMutableData *buf = [NSMutableData dataWithCapacity:256u + (NSUInteger)count * 64u + (NSUInteger)stroke_count * 128u];
        double rw = isfinite(rect.size.width) && rect.size.width > 0.0 ? (double)rect.size.width : 0.0;
        double rh = isfinite(rect.size.height) && rect.size.height > 0.0 ? (double)rect.size.height : 0.0;
        char hdr[288];
        int hn = snprintf(hdr, sizeof(hdr),
                          "{\"version\":2,\"width\":%.2f,\"height\":%.2f,\"camera\":%s,\"camera_mirrored\":%s,"
                          "\"drawing\":%s,\"clicks\":%s,\"shortcuts\":%s,\"events\":[",
                          rw, rh, hasCam ? "true" : "false", (hasCam && camera_mirrored) ? "true" : "false",
                          hasDraw ? "true" : "false", clicks ? "true" : "false", keys ? "true" : "false");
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
        hex_fx_append_cstr(buf, "],\"strokes\":[");
        uint32_t writtenStrokes = 0u;
        for (uint32_t i = 0; hasDraw && i < stroke_count; i++) {
            const HexFxStroke *s = &strokes[i];
            if (!s->pts || s->pt_count == 0u || s->end_ms <= s->start_ms) continue;
            if (writtenStrokes++ > 0u) [buf appendBytes:"," length:1];
            char sh[224];
            int sn = snprintf(sh, sizeof(sh),
                              "{\"start_ms\":%llu,\"lift_ms\":%llu,\"end_ms\":%llu,\"fade_ms\":%llu,"
                              "\"color\":\"#%06X\",\"width\":%.2f,\"tool\":\"%s\",\"points\":[",
                              (unsigned long long)s->start_ms, (unsigned long long)s->lift_ms,
                              (unsigned long long)s->end_ms, (unsigned long long)s->fade_ms,
                              (unsigned)(s->rgb & 0x00FFFFFFu),
                              isfinite(s->width) ? (double)s->width : 4.5,
                              (s->tool == HEX_FX_TOOL_LASER) ? "laser" : "ink");
            if (sn > 0) [buf appendBytes:sh length:(NSUInteger)sn];
            for (uint32_t p = 0; p < s->pt_count; p++) {
                if (p > 0u) [buf appendBytes:"," length:1];
                char pt[64];
                double px = isfinite(s->pts[p].x) ? (double)s->pts[p].x : 0.0;
                double py = isfinite(s->pts[p].y) ? (double)s->pts[p].y : 0.0;
                int pn = snprintf(pt, sizeof(pt), "[%.1f,%.1f,%u]", px, py, (unsigned)s->pts[p].dt_ms);
                if (pn > 0) [buf appendBytes:pt length:(NSUInteger)pn];
            }
            hex_fx_append_cstr(buf, "]}");
        }
        hex_fx_append_cstr(buf, "],\"camera_spans\":[");
        uint32_t writtenSpans = 0u;
        for (uint32_t i = 0; hasCam && i < cam_span_count; i++) {
            const HexCamSpan *cs = &cam_spans[i];
            if (cs->end_ms <= cs->start_ms) continue;
            if (writtenSpans++ > 0u) [buf appendBytes:"," length:1];
            char row[224];
            int rn = snprintf(row, sizeof(row),
                              "{\"start_ms\":%llu,\"end_ms\":%llu,\"cam_start_ms\":%llu,\"shape\":%u,"
                              "\"rect\":{\"x\":%.4f,\"y\":%.4f,\"w\":%.4f,\"h\":%.4f}}",
                              (unsigned long long)cs->start_ms, (unsigned long long)cs->end_ms,
                              (unsigned long long)cs->cam_start_ms, (unsigned)(cs->shape % 3u),
                              cs->x, cs->y, cs->w, cs->h);
            if (rn > 0) [buf appendBytes:row length:(NSUInteger)rn];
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

static inline void hex_fx_write_sidecar(const char *video_path, CGRect rect, bool clicks, bool keys,
                                        const HexFxEvent *events, uint32_t count) {
    hex_fx_write_sidecar_v2(video_path, rect, clicks, keys, events, count, NULL, 0u, false, false, NULL, 0u);
}

static inline void hex_rec_effects_finish_with_cam(const char *video_path, bool save, double stop_host_sec,
                                                   bool camera, bool camera_mirrored,
                                                   const HexCamSpan *cam_spans, uint32_t cam_span_count) {
    bool clicks = false, keys = false;
    CGRect rect = CGRectZero;
    uint32_t count = 0, strokeCount = 0;
    HexFxEvent *evCopy = NULL;
    HexFxStroke *stCopy = NULL;
    bool shouldWrite = false;
    bool hasCam = (camera && cam_spans != NULL && cam_span_count > 0u);

    pthread_mutex_lock(&g_fx_mu);
    id oldMon = g_fx_monitor;
    g_fx_monitor = nil;
    ++g_fx_gen;
    clicks = g_fx_track_clicks;
    keys = g_fx_track_keys;
    rect = g_fx_rect;
    count = g_fx_count;
    strokeCount = g_fx_stroke_count;
    double endSec = (isfinite(stop_host_sec) && stop_host_sec >= 0.0) ? stop_host_sec : hex_fx_tl_host_sec();
    uint64_t stopMs = hex_fx_tl_current_ms(&g_fx_tl, endSec);
    for (uint32_t i = 0; i < strokeCount; i++) {
        HexFxStroke *s = &g_fx_strokes[i];
        if (s->open) {
            s->lift_ms = (stopMs >= s->lift_ms) ? stopMs : s->lift_ms;
            s->end_ms = (s->lift_ms > s->start_ms) ? s->lift_ms : (s->start_ms + 1u);
            s->fade_ms = 0u;
            s->open = false;
        }
    }
    if (save && video_path && video_path[0] != '\0' &&
        (clicks || keys || count > 0u || strokeCount > 0u || hasCam)) {
        shouldWrite = true;
        if (count > 0u) {
            evCopy = (HexFxEvent *)malloc((size_t)count * sizeof(HexFxEvent));
            if (evCopy) memcpy(evCopy, g_fx_events, (size_t)count * sizeof(HexFxEvent));
            else count = 0u;
        }
        if (strokeCount > 0u) {
            stCopy = (HexFxStroke *)malloc((size_t)strokeCount * sizeof(HexFxStroke));
            if (stCopy) {
                // Transfer ownership of per-stroke point buffers to stCopy.
                memcpy(stCopy, g_fx_strokes, (size_t)strokeCount * sizeof(HexFxStroke));
                memset(g_fx_strokes, 0, (size_t)strokeCount * sizeof(HexFxStroke));
                g_fx_stroke_count = 0u;
                g_fx_total_pts = 0u;
            } else {
                strokeCount = 0u;
            }
        }
    }
    hex_fx_clear_strokes_locked();
    g_fx_active = false;
    g_fx_session_open = false;
    g_fx_track_clicks = false;
    g_fx_track_keys = false;
    g_fx_count = 0u;
    hex_fx_tl_clear(&g_fx_tl);
    pthread_mutex_unlock(&g_fx_mu);

    hex_fx_remove_monitor_async(oldMon);
    if (shouldWrite) {
        hex_fx_write_sidecar_v2(video_path, rect, clicks, keys, evCopy, count,
                                stCopy, strokeCount, hasCam, camera_mirrored, cam_spans, cam_span_count);
    }
    free(evCopy);
    if (stCopy) {
        hex_fx_free_strokes(stCopy, strokeCount);
        free(stCopy);
    }
}

static inline void hex_rec_effects_finish(const char *video_path, bool save) {
    hex_rec_effects_finish_with_cam(video_path, save, -1.0, false, false, NULL, 0u);
}

#endif // HEX_SCREEN_REC_EFFECTS_H
