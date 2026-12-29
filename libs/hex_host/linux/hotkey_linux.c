// Linux global hotkey listener: X11 XRecord via dlopen (with XQueryKeymap fallback) and
// Linux evdev (/dev/input/event*) fallback for Wayland sessions with input-group access.
// Emits canonical macOS ANSI keycodes and side-aware modifier bits matching src/hotkey.blood.
#include "linux_util.h"
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/input.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#define HK_RING_CAP     256u
#define HK_RING_MASK    (HK_RING_CAP - 1u)
#define HK_MAX_EVDEV    32u

// Matches src/hotkey.blood MOD_* bits.
#define HX_MOD_L_CMD   (1uLL << 0)
#define HX_MOD_R_CMD   (1uLL << 1)
#define HX_MOD_L_OPT   (1uLL << 2)
#define HX_MOD_R_OPT   (1uLL << 3)
#define HX_MOD_L_CTRL  (1uLL << 4)
#define HX_MOD_R_CTRL  (1uLL << 5)
#define HX_MOD_L_SHIFT (1uLL << 6)
#define HX_MOD_R_SHIFT (1uLL << 7)
#define HX_MOD_FN      (1uLL << 8)

// Maps evdev BTN_MIDDLE value (1=down, 0=up, 2=repeat) to HK_EV_MIDDLE_MOUSE phase
// (0=MiddleDown, 1=MiddleDrag, 2=MiddleUp); returns -1 for ignored values such as repeat.
int hx_evdev_middle_mouse_phase(int value) {
    if (value == 1) return 0;
    if (value == 0) return 2;
    return -1;
}

static int hx_middle_check_drag(HxMiddlePress *st) {
    // Guard |dx|/|dy| >= 4 before squaring so extreme deltas cannot overflow int64_t.
    if (st->dx >= 4 || st->dx <= -4 || st->dy >= 4 || st->dy <= -4 ||
        st->dx * st->dx + st->dy * st->dy >= HX_MIDDLE_DRAG_DIST_SQ) {
        st->dragged = true;
        return 1;
    }
    return -1;
}

// Tracks BTN_MIDDLE down/drag/up across evdev EV_KEY and EV_REL (REL_X/REL_Y) events, matching
// mac/hotkey_mac.m: emits 0 on down (when enabled), 1 once when dx^2 + dy^2 >= 16 while held,
// and 2 on release (resetting state, even if disabled mid-hold). Returns -1 when nothing emits.
int hx_evdev_middle_mouse_event(HxMiddlePress *st, bool enabled, uint16_t type, uint16_t code, int32_t value) {
    if (!st) return -1;
    if (type == EV_KEY && code == BTN_MIDDLE) {
        int phase = hx_evdev_middle_mouse_phase(value);
        if (phase == 0) {
            if (!enabled) return -1;
            *st = (HxMiddlePress){ .dx = 0, .dy = 0, .down = true, .dragged = false };
            return 0;
        }
        if (phase == 2) {
            if (!st->down) return -1;
            *st = (HxMiddlePress){ 0 };
            return 2;
        }
        return -1;
    }
    if (type == EV_REL && (code == REL_X || code == REL_Y)) {
        if (!st->down || st->dragged) return -1;
        if (code == REL_X) st->dx += (int64_t)value;
        else st->dy += (int64_t)value;
        return hx_middle_check_drag(st);
    }
    return -1;
}

// Tracks X11 wire xEvent middle-button (button 2) ButtonPress (4), ButtonRelease (5), and
// MotionNotify (6) using rootX/rootY (INT16 at bytes 20..23). Reuses hx_evdev_middle_mouse_event
// for press/release state and hx_middle_check_drag for the shared HX_MIDDLE_DRAG_DIST_SQ threshold.
// data_bytes is in bytes (XRecordInterceptData.data_len is in 4-byte units).
int hx_x11_middle_mouse_event(HxMiddlePress *st, bool enabled, const uint8_t *data, size_t data_bytes) {
    if (!st || !data || data_bytes < 2u) return -1;
    uint8_t type = data[0] & 0x7Fu;
    if (type == 6u) {
        if (!st->down || st->dragged || !st->x11_has_pos || data_bytes < 24u) return -1;
        int16_t rx = 0, ry = 0;
        memcpy(&rx, data + 20, sizeof(rx));
        memcpy(&ry, data + 22, sizeof(ry));
        st->dx = (int64_t)rx - (int64_t)st->x11_x;
        st->dy = (int64_t)ry - (int64_t)st->x11_y;
        return hx_middle_check_drag(st);
    }
    if (data[1] != 2u) return -1;
    if (type == 4u) {
        if (data_bytes < 24u) return -1;
        int phase = hx_evdev_middle_mouse_event(st, enabled, EV_KEY, BTN_MIDDLE, 1);
        if (phase == 0) {
            memcpy(&st->x11_x, data + 20, sizeof(st->x11_x));
            memcpy(&st->x11_y, data + 22, sizeof(st->x11_y));
            st->x11_has_pos = true;
        }
        return phase;
    }
    if (type == 5u) return hx_evdev_middle_mouse_event(st, enabled, EV_KEY, BTN_MIDDLE, 0);
    return -1;
}

uint64_t hx_evdev_mod_bit(uint32_t code) {
    switch (code) {
        case KEY_LEFTMETA:   return HX_MOD_L_CMD;
        case KEY_RIGHTMETA:  return HX_MOD_R_CMD;
        case KEY_LEFTALT:    return HX_MOD_L_OPT;
        case KEY_RIGHTALT:   return HX_MOD_R_OPT;
        case KEY_LEFTCTRL:   return HX_MOD_L_CTRL;
        case KEY_RIGHTCTRL:  return HX_MOD_R_CTRL;
        case KEY_LEFTSHIFT:  return HX_MOD_L_SHIFT;
        case KEY_RIGHTSHIFT: return HX_MOD_R_SHIFT;
        case KEY_FN:         return HX_MOD_FN;
        default:             return 0;
    }
}

// Maps Linux evdev KEY_* (and X11 evdev keycode - 8) to canonical ANSI keycode in src/hotkey.blood.
int hx_evdev_to_ansi_keycode(uint32_t code) {
    switch (code) {
        case KEY_A: return 0;   case KEY_S: return 1;   case KEY_D: return 2;   case KEY_F: return 3;
        case KEY_H: return 4;   case KEY_G: return 5;   case KEY_Z: return 6;   case KEY_X: return 7;
        case KEY_C: return 8;   case KEY_V: return 9;   case KEY_B: return 11;  case KEY_Q: return 12;
        case KEY_W: return 13;  case KEY_E: return 14;  case KEY_R: return 15;  case KEY_Y: return 16;
        case KEY_T: return 17;  case KEY_1: return 18;  case KEY_2: return 19;  case KEY_3: return 20;
        case KEY_4: return 21;  case KEY_6: return 22;  case KEY_5: return 23;  case KEY_EQUAL: return 24;
        case KEY_9: return 25;  case KEY_7: return 26;  case KEY_MINUS: return 27; case KEY_8: return 28;
        case KEY_0: return 29;  case KEY_RIGHTBRACE: return 30; case KEY_O: return 31;
        case KEY_U: return 32;  case KEY_LEFTBRACE: return 33;  case KEY_I: return 34;
        case KEY_P: return 35;  case KEY_ENTER: return 36;      case KEY_L: return 37;
        case KEY_J: return 38;  case KEY_APOSTROPHE: return 39; case KEY_K: return 40;
        case KEY_SEMICOLON: return 41; case KEY_BACKSLASH: return 42; case KEY_COMMA: return 43;
        case KEY_SLASH: return 44;     case KEY_N: return 45;   case KEY_M: return 46;
        case KEY_DOT: return 47;       case KEY_TAB: return 48; case KEY_SPACE: return 49;
        case KEY_GRAVE: return 50;     case KEY_BACKSPACE: return 51; case KEY_ESC: return 53;
        case KEY_CAPSLOCK: return 57;
        case KEY_F5: return 96;  case KEY_F6: return 97;  case KEY_F7: return 98;  case KEY_F3: return 99;
        case KEY_F8: return 100; case KEY_F9: return 101; case KEY_F11: return 103; case KEY_F13: return 105;
        case KEY_F14: return 107; case KEY_F10: return 109; case KEY_F12: return 111; case KEY_F15: return 113;
        case KEY_INSERT: return 114; case KEY_HOME: return 115; case KEY_PAGEUP: return 116;
        case KEY_DELETE: return 117; case KEY_END: return 119;  case KEY_PAGEDOWN: return 121;
        case KEY_F4: return 118; case KEY_F2: return 120; case KEY_F1: return 122;
        case KEY_LEFT: return 123; case KEY_RIGHT: return 124; case KEY_DOWN: return 125; case KEY_UP: return 126;
        default: return -1;
    }
}

typedef struct { uint64_t kind, key_code, mods, t_ns; } HkEvent;

typedef struct HexHotkey {
    pthread_t            thread;
    bool                 started, init_done, caps_on;
    int                  stop_pipe[2];
    int                  injected_fds[HK_MAX_EVDEV];
    size_t               injected_n;
    pthread_mutex_t      init_mu;
    pthread_cond_t       init_cv;
    atomic_bool          stop, active_tap, session_active, overflow;
    atomic_bool          caps_lock_enabled, middle_mouse_enabled, wake_all;
    atomic_uint_fast64_t wake_mod_keys_lo, wake_mod_keys_hi;
    atomic_uint_fast64_t wake_plain_keys_lo, wake_plain_keys_hi, wake_bare_mods;
    atomic_uint_fast64_t live_mods, w, r;
    HxMiddlePress        middle;
    HkEvent              ring[HK_RING_CAP];
} HexHotkey;

static atomic_uintptr_t g_picker_intercept = 0;
static atomic_bool      g_evdev_perm_warned = false;

bool hx_evdev_should_warn_perm(size_t opened, size_t seen, size_t perm_denied) {
    return opened == 0 && seen > 0 && perm_denied > 0;
}

static void hk_signal_ready(HexHotkey *h, bool active) {
    atomic_store_explicit(&h->active_tap, active, memory_order_release);
    pthread_mutex_lock(&h->init_mu);
    if (!h->init_done) {
        h->init_done = true;
        pthread_cond_broadcast(&h->init_cv);
    }
    pthread_mutex_unlock(&h->init_mu);
}

void hex_mac_hotkey_set_picker_intercept(hex_mac_key_intercept_fn fn) {
    atomic_store_explicit(&g_picker_intercept, (uintptr_t)fn, memory_order_release);
}

static bool hk_bare_mod_matches(uint64_t mods, uint64_t spec) {
    if ((spec & 0x1FFuLL) == 0uLL) return false;
    uint64_t exact = (spec >> 16) & 0x1FFuLL;
    if ((mods & exact) != exact) return false;
    if ((spec & (1uLL << 25)) && !(mods & 0x03uLL)) return false;
    if ((spec & (1uLL << 26)) && !(mods & 0x0CuLL)) return false;
    if ((spec & (1uLL << 27)) && !(mods & 0x30uLL)) return false;
    if ((spec & (1uLL << 28)) && !(mods & 0xC0uLL)) return false;
    return true;
}

static bool hk_should_wake(const HexHotkey *h, uint64_t kind, uint64_t kc, uint64_t mods, uint64_t used, bool ovf) {
    if (ovf || used >= (HK_RING_CAP / 2u)) return true;
    if (atomic_load_explicit(&h->wake_all, memory_order_acquire)) return true;
    if (kind == 8u || kind == 9u || kind == 10u) return true;
    if (kind == 3u) return hk_bare_mod_matches(mods, atomic_load_explicit(&h->wake_bare_mods, memory_order_acquire));
    if (kind == 1u) {
        if (kc >= 128u) return true;
        uint64_t bit = 1uLL << (kc & 63u);
        uint64_t pm = kc < 64u ? atomic_load_explicit(&h->wake_plain_keys_lo, memory_order_acquire)
                               : atomic_load_explicit(&h->wake_plain_keys_hi, memory_order_acquire);
        if (pm & bit) return true;
        if (mods != 0uLL) {
            uint64_t mm = kc < 64u ? atomic_load_explicit(&h->wake_mod_keys_lo, memory_order_acquire)
                                   : atomic_load_explicit(&h->wake_mod_keys_hi, memory_order_acquire);
            if (mm & bit) return true;
        }
    }
    return false;
}

static void push_event(HexHotkey *h, uint64_t kind, uint64_t kc, uint64_t mods) {
    uintptr_t fn = atomic_load_explicit(&g_picker_intercept, memory_order_acquire);
    if (fn && ((hex_mac_key_intercept_fn)fn)(kind, kc, mods, 0u)) return;
    uint64_t w = atomic_load_explicit(&h->w, memory_order_relaxed);
    uint64_t r = atomic_load_explicit(&h->r, memory_order_acquire);
    uint64_t used = w - r;
    bool ovf = false;
    if (used < HK_RING_CAP) {
        h->ring[w & HK_RING_MASK] = (HkEvent){ kind, kc, mods, hex_mac_now_ns() };
        atomic_store_explicit(&h->w, w + 1u, memory_order_release);
        used++;
    } else {
        atomic_store_explicit(&h->overflow, true, memory_order_release);
        ovf = true;
    }
    if (hk_should_wake(h, kind, kc, mods, used, ovf)) hex_mac_wake_ui();
}

static void handle_evdev_key(HexHotkey *h, uint32_t code, int value) {
    // value: 0=up, 1=down, 2=repeat
    uint64_t mods = atomic_load_explicit(&h->live_mods, memory_order_relaxed);
    uint64_t mbit = hx_evdev_mod_bit(code);
    if (mbit != 0) {
        uint64_t next = (value != 0) ? (mods | mbit) : (mods & ~mbit);
        if (next != mods) {
            atomic_store_explicit(&h->live_mods, next, memory_order_release);
            push_event(h, 3u, 0u, next);
        }
        return;
    }
    if (code == KEY_CAPSLOCK &&
        atomic_load_explicit(&h->caps_lock_enabled, memory_order_acquire)) {
        if (value == 1) {
            h->caps_on = !h->caps_on;
            push_event(h, 8u, h->caps_on ? 1u : 0u, mods);
        }
        return;
    }
    if (code == BTN_MIDDLE) {
        bool mid_on = atomic_load_explicit(&h->middle_mouse_enabled, memory_order_acquire);
        int phase = hx_evdev_middle_mouse_event(&h->middle, mid_on, EV_KEY, BTN_MIDDLE, (int32_t)value);
        if (phase >= 0) push_event(h, 9u, (uint64_t)phase, mods);
        return;
    }
    if ((code == BTN_LEFT || code == BTN_RIGHT) && value == 1) {
        push_event(h, 5u, code == BTN_LEFT ? 0u : 1u, mods);
        return;
    }
    int ansi = hx_evdev_to_ansi_keycode(code);
    if (ansi < 0) return;
    uint64_t kind = (value == 1) ? 1u : (value == 0 ? 2u : 4u);
    push_event(h, kind, (uint64_t)ansi, mods);
}

static void handle_evdev_rel(HexHotkey *h, uint16_t code, int32_t value) {
    bool mid_on = atomic_load_explicit(&h->middle_mouse_enabled, memory_order_acquire);
    int phase = hx_evdev_middle_mouse_event(&h->middle, mid_on, EV_REL, code, value);
    if (phase >= 0) {
        uint64_t mods = atomic_load_explicit(&h->live_mods, memory_order_relaxed);
        push_event(h, 9u, (uint64_t)phase, mods);
    }
}

// ---- X11 XRecord (dlopen) with XQueryKeymap fallback ----

typedef struct { unsigned char first, last; } HxXRecRange8;
typedef struct { unsigned short first, last; } HxXRecRange16;
typedef struct { HxXRecRange8 ext_major; HxXRecRange16 ext_minor; } HxXRecExtRange;
typedef struct {
    HxXRecRange8 core_requests, core_replies;
    HxXRecExtRange ext_requests, ext_replies;
    HxXRecRange8 delivered_events, device_events, errors;
    int client_started, client_died;
} HxXRecRange;
typedef struct {
    unsigned long id_base, server_time, client_seq;
    int category, client_swapped;
    unsigned char *data;
    unsigned long data_len;
} HxXRecData;
typedef void (*HxXRecCb)(char *, HxXRecData *);

static void (*g_xrec_free_data)(HxXRecData *) = NULL;

static void on_xrecord(char *priv, HxXRecData *d) {
    if (!d) return;
    HexHotkey *h = (HexHotkey *)(void *)priv;
    if (d->category == 0 && d->data && d->data_len >= 1) {
        // XRecordInterceptData.data_len is in 4-byte units (a 32-byte xEvent is 8).
        size_t data_bytes = d->data_len <= (SIZE_MAX / 4u) ? (size_t)d->data_len * 4u : SIZE_MAX;
        unsigned char type = d->data[0] & 0x7Fu;
        unsigned char detail = d->data[1];
        // Ignore pointer motion (6) in O(1) unless the middle button is held and not yet dragged.
        if ((type == 6 && h->middle.down && !h->middle.dragged) ||
            ((type == 4 || type == 5) && detail == 2)) {
            bool mid_on = atomic_load_explicit(&h->middle_mouse_enabled, memory_order_acquire);
            int phase = hx_x11_middle_mouse_event(&h->middle, mid_on, d->data, data_bytes);
            if (phase >= 0) push_event(h, 9u, (uint64_t)phase, atomic_load_explicit(&h->live_mods, memory_order_relaxed));
        } else if ((type == 2 || type == 3) && detail >= 8) {
            handle_evdev_key(h, (uint32_t)(detail - 8), type == 2 ? 1 : 0);
        } else if ((type == 4 || type == 5) && (detail == 1 || detail == 3)) {
            handle_evdev_key(h, detail == 1 ? BTN_LEFT : BTN_RIGHT, type == 4 ? 1 : 0);
        }
    }
    if (g_xrec_free_data) g_xrec_free_data(d);
}

static bool run_x11_loop(HexHotkey *h) {
    if (!hx_is_x11()) return false;
    void *x11 = dlopen("libX11.so.6", RTLD_LAZY | RTLD_LOCAL);
    if (!x11) return false;
    void *(*xopen)(const char *) = dlsym(x11, "XOpenDisplay");
    int (*xclose)(void *) = dlsym(x11, "XCloseDisplay");
    int (*xconn)(void *) = dlsym(x11, "XConnectionNumber");
    int (*xsync)(void *, int) = dlsym(x11, "XSync");
    int (*xqkm)(void *, char[32]) = dlsym(x11, "XQueryKeymap");
    if (!xopen || !xclose || !xconn) { dlclose(x11); return false; }

    void *ctrl = xopen(NULL);
    if (!ctrl) { dlclose(x11); return false; }

    void *xtst = dlopen("libXtst.so.6", RTLD_LAZY | RTLD_LOCAL);
    if (xtst) {
        int (*qver)(void *, int *, int *) = dlsym(xtst, "XRecordQueryVersion");
        HxXRecRange *(*alloc_r)(void) = dlsym(xtst, "XRecordAllocRange");
        unsigned long (*create_ctx)(void *, int, unsigned long *, int, HxXRecRange **, int) = dlsym(xtst, "XRecordCreateContext");
        int (*enable_async)(void *, unsigned long, HxXRecCb, char *) = dlsym(xtst, "XRecordEnableContextAsync");
        void (*proc_rep)(void *) = dlsym(xtst, "XRecordProcessReplies");
        int (*disable_ctx)(void *, unsigned long) = dlsym(xtst, "XRecordDisableContext");
        int (*free_ctx)(void *, unsigned long) = dlsym(xtst, "XRecordFreeContext");
        int (*xfree)(void *) = dlsym(x11, "XFree");
        g_xrec_free_data = dlsym(xtst, "XRecordFreeData");

        int maj = 0, min = 0;
        if (qver && alloc_r && create_ctx && enable_async && proc_rep && disable_ctx && free_ctx &&
            qver(ctrl, &maj, &min)) {
            void *data = xopen(NULL);
            HxXRecRange *rng = data ? alloc_r() : NULL;
            if (data && rng) {
                rng->device_events.first = 2; // KeyPress
                rng->device_events.last  = 6; // MotionNotify
                unsigned long spec = 3;       // XRecordAllClients
                unsigned long ctx = create_ctx(ctrl, 0, &spec, 1, &rng, 1);
                if (xfree) xfree(rng);
                if (xsync) xsync(ctrl, 0);
                if (ctx && enable_async(data, ctx, on_xrecord, (char *)(void *)h)) {
                    int dfd = xconn(data);
                    hk_signal_ready(h, true);
                    while (!atomic_load_explicit(&h->stop, memory_order_acquire)) {
                        struct pollfd fds[2] = {
                            { .fd = h->stop_pipe[0], .events = POLLIN },
                            { .fd = dfd, .events = POLLIN },
                        };
                        int pr = poll(fds, 2, -1);
                        if (pr < 0) { if (errno == EINTR) continue; break; }
                        if (fds[0].revents & POLLIN) break;
                        if (fds[1].revents & POLLIN) proc_rep(data);
                        else if (fds[1].revents & (POLLERR | POLLHUP | POLLNVAL)) break;
                    }
                    atomic_store_explicit(&h->active_tap, false, memory_order_release);
                    disable_ctx(ctrl, ctx);
                    if (xsync) xsync(ctrl, 0);
                    free_ctx(ctrl, ctx);
                    xclose(data);
                    xclose(ctrl);
                    dlclose(xtst);
                    dlclose(x11);
                    return true;
                }
                if (ctx) free_ctx(ctrl, ctx);
            }
            if (data) xclose(data);
        }
        dlclose(xtst);
    }

    // Fallback: 10 ms XQueryKeymap diff when XRecord extension is unavailable.
    if (xqkm) {
        char prev[32] = { 0 }, cur[32] = { 0 };
        xqkm(ctrl, prev);
        hk_signal_ready(h, true);
        while (!atomic_load_explicit(&h->stop, memory_order_acquire)) {
            struct pollfd pf = { .fd = h->stop_pipe[0], .events = POLLIN };
            int pr = poll(&pf, 1, 10);
            if (pr > 0) break;
            xqkm(ctrl, cur);
            for (int kc = 8; kc < 256; kc++) {
                int was = (prev[kc >> 3] >> (kc & 7)) & 1;
                int now = (cur[kc >> 3] >> (kc & 7)) & 1;
                if (was != now) handle_evdev_key(h, (uint32_t)(kc - 8), now);
            }
            memcpy(prev, cur, sizeof(prev));
        }
        atomic_store_explicit(&h->active_tap, false, memory_order_release);
        xclose(ctrl);
        dlclose(x11);
        return true;
    }
    xclose(ctrl);
    dlclose(x11);
    return false;
}

// ---- Linux evdev fallback (/dev/input/event*) ----

static bool bit_is_set(const unsigned long *bits, unsigned bit) {
    return (bits[bit / (8u * sizeof(unsigned long))] >> (bit % (8u * sizeof(unsigned long)))) & 1uL;
}

typedef struct { size_t seen, perm_denied; } HxEvdevScan;

uint64_t hx_evdev_mods_or(const uint32_t *dev_mods, size_t n) {
    uint32_t acc = 0;
    for (size_t i = 0; i < n; i++) acc |= dev_mods[i];
    return (uint64_t)acc;
}

bool hx_evdev_has_rdev(const int *fds, const dev_t *rdevs, size_t n, dev_t rdev) {
    if (rdev == 0 || !fds || !rdevs) return false;
    for (size_t i = 0; i < n; i++) if (fds[i] >= 0 && rdevs[i] == rdev) return true;
    return false;
}

int hx_evdev_watch_open(const char *dir) {
    int fd = inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    // Watch IN_ATTRIB as well: udev applies input-group permissions right after IN_CREATE.
    if (fd >= 0 && inotify_add_watch(fd, dir, IN_CREATE | IN_ATTRIB) < 0) { close(fd); return -1; }
    return fd;
}

static bool evdev_try_add(const char *name, int *fds, dev_t *rdevs, uint32_t *dev_mods,
                          struct pollfd *pfds, HxEvdevScan *scan) {
    if (strncmp(name, "event", 5) != 0 || strchr(name, '/')) return false;
    size_t slot = 0;
    while (slot < HK_MAX_EVDEV && fds[slot] >= 0) slot++;
    if (slot == HK_MAX_EVDEV) return false;
    char path[64];
    if (HX_EVDEV_DIR[0] == '\0' || snprintf(path, sizeof(path), "%s/%s", HX_EVDEV_DIR, name) >= (int)sizeof(path)) return false;
    if (scan) scan->seen++;
    int fd = open(path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
    if (fd < 0) {
        if (scan && (errno == EACCES || errno == EPERM)) scan->perm_denied++;
        return false;
    }
    struct stat st;
    unsigned long keybits[(KEY_MAX + 1) / (8 * sizeof(unsigned long)) + 1] = { 0 };
    if (fstat(fd, &st) != 0 || !S_ISCHR(st.st_mode) ||
        hx_evdev_has_rdev(fds, rdevs, HK_MAX_EVDEV, st.st_rdev) ||
        ioctl(fd, EVIOCGBIT(EV_KEY, sizeof(keybits)), keybits) < 0 ||
        !(bit_is_set(keybits, KEY_A) || bit_is_set(keybits, KEY_SPACE) || bit_is_set(keybits, BTN_MIDDLE))) {
        close(fd);
        return false;
    }
    fds[slot] = fd;
    rdevs[slot] = st.st_rdev;
    if (dev_mods) dev_mods[slot] = 0;
    if (pfds) pfds[slot + 2] = (struct pollfd){ fd, POLLIN, 0 };
    return true;
}

static size_t scan_evdev_dir(int *fds, dev_t *rdevs, uint32_t *dev_mods,
                             struct pollfd *pfds, HxEvdevScan *scan) {
    if (scan) { scan->seen = 0; scan->perm_denied = 0; }
    DIR *d = HX_EVDEV_DIR[0] != '\0' ? opendir(HX_EVDEV_DIR) : NULL;
    if (!d) {
        if (HX_EVDEV_DIR[0] != '\0' && scan && (errno == EACCES || errno == EPERM)) { scan->seen = 1; scan->perm_denied = 1; }
        return 0;
    }
    size_t added = 0;
    struct dirent *ent;
    while ((ent = readdir(d)) != NULL) added += evdev_try_add(ent->d_name, fds, rdevs, dev_mods, pfds, scan);
    closedir(d);
    return added;
}

static bool evdev_drain_inotify(int ino_fd, int *fds, dev_t *rdevs, uint32_t *dev_mods,
                                struct pollfd *pfds, size_t *alive) {
    _Alignas(struct inotify_event) char buf[1024];
    for (;;) {
        ssize_t rd = read(ino_fd, buf, sizeof(buf));
        if (rd < 0 && errno == EINTR) continue;
        if (rd <= 0) return rd < 0 && (errno == EAGAIN || errno == EWOULDBLOCK);
        for (ssize_t off = 0; off + (ssize_t)sizeof(struct inotify_event) <= rd; ) {
            const struct inotify_event *ie = (const struct inotify_event *)(buf + off);
            size_t step = sizeof(*ie) + (size_t)ie->len;
            if (step > (size_t)(rd - off)) break;
            off += (ssize_t)step;
            if (ie->mask & IN_IGNORED) return false;
            if (ie->mask & IN_Q_OVERFLOW) *alive += scan_evdev_dir(fds, rdevs, dev_mods, pfds, NULL);
            else if ((ie->mask & (IN_CREATE | IN_ATTRIB)) && !(ie->mask & IN_ISDIR) &&
                     ie->len > 0 && ie->name[ie->len - 1] == '\0')
                *alive += evdev_try_add(ie->name, fds, rdevs, dev_mods, pfds, NULL);
        }
    }
}

static void evdev_dispatch(HexHotkey *h, int fd, const struct input_event *ev, uint32_t *dev_mods, size_t idx) {
    bool resync = (ev->type == EV_SYN && ev->code == SYN_DROPPED);
    if (resync) {
        static const uint16_t mk[] = { KEY_LEFTMETA, KEY_RIGHTMETA, KEY_LEFTALT, KEY_RIGHTALT,
            KEY_LEFTCTRL, KEY_RIGHTCTRL, KEY_LEFTSHIFT, KEY_RIGHTSHIFT, KEY_FN };
        unsigned long keys[(KEY_MAX + 1) / (8 * sizeof(unsigned long)) + 1] = { 0 };
        if (ioctl(fd, EVIOCGKEY(sizeof(keys)), keys) < 0) return;
        dev_mods[idx] = 0;
        for (size_t k = 0; k < sizeof(mk) / sizeof(mk[0]); k++)
            if (bit_is_set(keys, mk[k])) dev_mods[idx] |= (uint32_t)hx_evdev_mod_bit(mk[k]);
    } else {
        if (ev->type == EV_REL) { handle_evdev_rel(h, ev->code, ev->value); return; }
        if (ev->type != EV_KEY) return;
        uint64_t mbit = hx_evdev_mod_bit(ev->code);
        if (mbit == 0) { handle_evdev_key(h, ev->code, ev->value); return; }
        if (ev->value != 0) dev_mods[idx] |= (uint32_t)mbit;
        else dev_mods[idx] &= ~(uint32_t)mbit;
    }
    uint64_t next = hx_evdev_mods_or(dev_mods, HK_MAX_EVDEV);
    if (atomic_exchange_explicit(&h->live_mods, next, memory_order_acq_rel) == next) return;
    if (resync) push_event(h, 10u, 0u, next);
    push_event(h, 3u, 0u, next);
}

static void run_evdev_fds(HexHotkey *h, int fds[HK_MAX_EVDEV], dev_t rdevs[HK_MAX_EVDEV], int ino_fd) {
    uint32_t dev_mods[HK_MAX_EVDEV] = { 0 };
    struct pollfd pfds[HK_MAX_EVDEV + 2];
    pfds[0] = (struct pollfd){ h->stop_pipe[0], POLLIN, 0 };
    pfds[1] = (struct pollfd){ ino_fd, POLLIN, 0 };
    size_t alive = 0;
    for (size_t i = 0; i < HK_MAX_EVDEV; i++) {
        pfds[i + 2] = (struct pollfd){ fds[i], POLLIN, 0 };
        if (fds[i] >= 0) alive++;
    }
    if (alive == 0) { if (ino_fd >= 0) close(ino_fd); return; }
    hk_signal_ready(h, true);
    while ((alive > 0 || ino_fd >= 0) && !atomic_load_explicit(&h->stop, memory_order_acquire)) {
        int pr = poll(pfds, (nfds_t)(HK_MAX_EVDEV + 2), -1);
        if (pr < 0) { if (errno == EINTR) continue; break; }
        if (pfds[0].revents & POLLIN) break;
        for (size_t i = 0; i < HK_MAX_EVDEV; i++) {
            short rev = pfds[i + 2].revents;
            if (pfds[i + 2].fd < 0 || rev == 0) continue;
            bool retire = false;
            if (rev & POLLIN) {
                struct input_event ev[16];
                ssize_t rd = read(fds[i], ev, sizeof(ev));
                if (rd > 0) {
                    size_t cnt = (size_t)rd / sizeof(ev[0]);
                    for (size_t k = 0; k < cnt; k++) evdev_dispatch(h, fds[i], &ev[k], dev_mods, i);
                } else if (rd == 0 || (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) {
                    retire = true;
                }
            }
            if (rev & (POLLHUP | POLLERR | POLLNVAL)) retire = true;
            if (!retire) continue;
            close(fds[i]);
            fds[i] = -1; rdevs[i] = 0; pfds[i + 2].fd = -1;
            alive--;
            // Drop only this device's modifiers so unplugging a mouse cannot cancel hold-to-talk.
            if (dev_mods[i] != 0u) {
                dev_mods[i] = 0u;
                uint64_t next = hx_evdev_mods_or(dev_mods, HK_MAX_EVDEV);
                if (atomic_exchange_explicit(&h->live_mods, next, memory_order_acq_rel) != next) {
                    push_event(h, 10u, 0u, next);
                    push_event(h, 3u, 0u, next);
                }
            }
            if (alive == 0) atomic_store_explicit(&h->active_tap, false, memory_order_release);
        }
        if (ino_fd >= 0 && pfds[1].revents != 0) {
            bool ok = !(pfds[1].revents & (POLLERR | POLLHUP | POLLNVAL)) &&
                      evdev_drain_inotify(ino_fd, fds, rdevs, dev_mods, pfds, &alive);
            if (!ok) { close(ino_fd); ino_fd = -1; pfds[1].fd = -1; }
            else if (alive > 0) atomic_store_explicit(&h->active_tap, true, memory_order_release);
        }
    }
    atomic_store_explicit(&h->active_tap, false, memory_order_release);
    if (ino_fd >= 0) close(ino_fd);
    for (size_t i = 0; i < HK_MAX_EVDEV; i++) { if (fds[i] >= 0) close(fds[i]); }
}

static void run_evdev_loop(HexHotkey *h) {
    int fds[HK_MAX_EVDEV];
    dev_t rdevs[HK_MAX_EVDEV] = { 0 };
    for (size_t i = 0; i < HK_MAX_EVDEV; i++) fds[i] = -1;
    int ino_fd = HX_EVDEV_DIR[0] != '\0' ? hx_evdev_watch_open(HX_EVDEV_DIR) : -1;
    HxEvdevScan scan = { 0, 0 };
    size_t n = scan_evdev_dir(fds, rdevs, NULL, NULL, &scan);
    if (n == 0) {
        if (ino_fd >= 0) close(ino_fd);
        if (hx_evdev_should_warn_perm(n, scan.seen, scan.perm_denied) &&
            !atomic_exchange_explicit(&g_evdev_perm_warned, true, memory_order_acq_rel)) {
            fprintf(stderr,
                    "blood-hex: warning: cannot open /dev/input/event* (permission denied); "
                    "global hotkeys are disabled on Wayland unless your user is in the 'input' group\n");
        }
        return;
    }
    run_evdev_fds(h, fds, rdevs, ino_fd);
}

static void *hotkey_main(void *arg) {
    HexHotkey *h = (HexHotkey *)arg;
    if (h->injected_n > 0) {
        int fds[HK_MAX_EVDEV];
        dev_t rdevs[HK_MAX_EVDEV] = { 0 };
        for (size_t i = 0; i < HK_MAX_EVDEV; i++) fds[i] = i < h->injected_n ? h->injected_fds[i] : -1;
        h->injected_n = 0;
        run_evdev_fds(h, fds, rdevs, -1);
    } else if (!(!hx_is_wayland() && run_x11_loop(h))) {
        // Prefer evdev on pure Wayland; on X11 prefer XRecord (no input-group requirement).
        run_evdev_loop(h);
    }
    hk_signal_ready(h, false);
    return NULL;
}

// ---- Public ABI ----

uint64_t hex_mac_hotkey_trusted(void) {
    if (!hx_is_wayland() && hx_is_x11()) return 1u;
    int fds[HK_MAX_EVDEV];
    dev_t rdevs[HK_MAX_EVDEV] = { 0 };
    for (size_t i = 0; i < HK_MAX_EVDEV; i++) fds[i] = -1;
    size_t n = scan_evdev_dir(fds, rdevs, NULL, NULL, NULL);
    for (size_t i = 0; i < HK_MAX_EVDEV; i++) { if (fds[i] >= 0) close(fds[i]); }
    return n > 0 ? 1u : 0u;
}

uint64_t hex_mac_hotkey_is_active(uint64_t handle) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    return (h && atomic_load_explicit(&h->active_tap, memory_order_acquire)) ? 1u : 0u;
}

static uint64_t hotkey_start_impl(const int *inj, size_t inj_n) {
    HexHotkey *h = (HexHotkey *)calloc(1, sizeof(*h));
    if (!h) goto fail_fds;
    for (size_t i = 0; i < inj_n; i++) h->injected_fds[i] = inj[i];
    h->injected_n = inj_n;
    if (pipe2(h->stop_pipe, O_NONBLOCK | O_CLOEXEC) != 0) goto fail_h;
    if (pthread_mutex_init(&h->init_mu, NULL) != 0) goto fail_pipe;
    pthread_condattr_t cattr;
    bool have_mono = (pthread_condattr_init(&cattr) == 0);
    if (have_mono && pthread_condattr_setclock(&cattr, CLOCK_MONOTONIC) != 0) {
        pthread_condattr_destroy(&cattr);
        have_mono = false;
    }
    int cv_rc = pthread_cond_init(&h->init_cv, have_mono ? &cattr : NULL);
    if (have_mono) pthread_condattr_destroy(&cattr);
    if (cv_rc != 0) goto fail_mu;
    atomic_init(&h->stop, false); atomic_init(&h->active_tap, false);
    atomic_init(&h->session_active, false); atomic_init(&h->overflow, false);
    atomic_init(&h->caps_lock_enabled, false); atomic_init(&h->middle_mouse_enabled, false);
    atomic_init(&h->wake_all, true); atomic_init(&h->live_mods, 0);
    atomic_init(&h->w, 0); atomic_init(&h->r, 0);
    if (pthread_create(&h->thread, NULL, hotkey_main, h) != 0) goto fail_cv;
    h->started = true;
    // Wait briefly (up to 250 ms) for the initial backend probe so callers checking
    // hex_mac_hotkey_is_active() right after start (e.g. ensure_hotkey_running) do not race.
    struct timespec dl;
    if (clock_gettime(have_mono ? CLOCK_MONOTONIC : CLOCK_REALTIME, &dl) == 0) {
        dl.tv_nsec += 250000000L;
        if (dl.tv_nsec >= 1000000000L) { dl.tv_sec += 1; dl.tv_nsec -= 1000000000L; }
        pthread_mutex_lock(&h->init_mu);
        while (!h->init_done) {
            if (pthread_cond_timedwait(&h->init_cv, &h->init_mu, &dl) == ETIMEDOUT) break;
        }
        pthread_mutex_unlock(&h->init_mu);
    }
    return (uint64_t)(uintptr_t)h;
fail_cv:   pthread_cond_destroy(&h->init_cv);
fail_mu:   pthread_mutex_destroy(&h->init_mu);
fail_pipe: close(h->stop_pipe[0]); close(h->stop_pipe[1]);
fail_h:    free(h);
fail_fds:  for (size_t i = 0; i < inj_n; i++) { if (inj[i] >= 0) close(inj[i]); }
    return 0;
}

uint64_t hex_mac_hotkey_start(void) { return hotkey_start_impl(NULL, 0); }

uint64_t hx_hotkey_start_with_fds(const int *fds, size_t n) {
    if (!fds || n == 0 || n > HK_MAX_EVDEV) return 0;
    for (size_t i = 0; i < n; i++) { if (fds[i] < 0) return 0; }
    return hotkey_start_impl(fds, n);
}

uint64_t hx_hotkey_start_with_fd(int fd) { return hx_hotkey_start_with_fds(&fd, 1u); }

uint64_t hex_mac_hotkey_stop(uint64_t handle) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    atomic_store_explicit(&h->stop, true, memory_order_release);
    atomic_store_explicit(&h->active_tap, false, memory_order_release);
    uint8_t b = 1;
    ssize_t wr = write(h->stop_pipe[1], &b, 1);
    (void)wr;
    if (h->started) pthread_join(h->thread, NULL);
    pthread_cond_destroy(&h->init_cv);
    pthread_mutex_destroy(&h->init_mu);
    close(h->stop_pipe[0]);
    close(h->stop_pipe[1]);
    free(h);
    return 1u;
}

uint64_t hex_mac_hotkey_set_active(uint64_t handle, uint64_t active) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    atomic_store_explicit(&h->session_active, active != 0, memory_order_release);
    return 1u;
}

uint64_t hex_mac_hotkey_set_aux_triggers(uint64_t handle, uint64_t caps_on, uint64_t middle_on) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    atomic_store_explicit(&h->caps_lock_enabled, caps_on != 0, memory_order_release);
    atomic_store_explicit(&h->middle_mouse_enabled, middle_on != 0, memory_order_release);
    return 1u;
}

uint64_t hex_mac_hotkey_set_wake_filter(uint64_t handle, uint64_t wake_all, uint64_t mod_keys_lo,
    uint64_t mod_keys_hi, uint64_t plain_keys_lo, uint64_t plain_keys_hi, uint64_t bare_mod_spec) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    atomic_store_explicit(&h->wake_mod_keys_lo, mod_keys_lo, memory_order_release);
    atomic_store_explicit(&h->wake_mod_keys_hi, mod_keys_hi, memory_order_release);
    atomic_store_explicit(&h->wake_plain_keys_lo, plain_keys_lo, memory_order_release);
    atomic_store_explicit(&h->wake_plain_keys_hi, plain_keys_hi, memory_order_release);
    atomic_store_explicit(&h->wake_bare_mods, bare_mod_spec, memory_order_release);
    atomic_store_explicit(&h->wake_all, wake_all != 0, memory_order_release);
    return 1u;
}

uint64_t hex_mac_hotkey_set_swallow_chords(uint64_t handle, uint64_t c0, uint64_t c1, uint64_t c2, uint64_t c3, uint64_t c4,
    uint64_t c5, uint64_t c6, uint64_t c7, uint64_t c8, uint64_t c9, uint64_t c10, uint64_t c11, uint64_t c12, uint64_t c13, uint64_t c14) {
    // Passive XRecord/evdev listeners cannot swallow key events; keep ABI parity without dead state.
    (void)c0; (void)c1; (void)c2; (void)c3; (void)c4; (void)c5; (void)c6; (void)c7; (void)c8; (void)c9; (void)c10; (void)c11; (void)c12; (void)c13; (void)c14;
    return handle != 0 ? 1u : 0u;
}

uint64_t hex_mac_hotkey_reset_caps_lock(uint64_t handle) { (void)handle; return 0u; }
uint64_t hex_mac_hotkey_post_chord_breaker(uint64_t mod_bits) { (void)mod_bits; return 0u; }
uint64_t hex_mac_hotkey_secure_input_active(void) { return 0u; }

uint64_t hex_mac_hotkey_poll(uint64_t handle, uint64_t *out_words, uint64_t word_cap) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h || !out_words || word_cap < 4u) return 0;
    if (atomic_exchange_explicit(&h->overflow, false, memory_order_acq_rel)) {
        uint64_t head = atomic_load_explicit(&h->w, memory_order_acquire);
        atomic_store_explicit(&h->r, head, memory_order_release);
        uint64_t mods = atomic_load_explicit(&h->live_mods, memory_order_acquire);
        uint64_t now = hex_mac_now_ns();
        if (word_cap >= 8u) {
            out_words[0] = 10u; out_words[1] = 0u; out_words[2] = mods; out_words[3] = now;
            out_words[4] = 3u;  out_words[5] = 0u; out_words[6] = mods; out_words[7] = now;
            return 2u;
        }
        out_words[0] = 3u; out_words[1] = 0u; out_words[2] = mods; out_words[3] = now;
        return 1u;
    }
    uint64_t max_ev = word_cap / 4u;
    uint64_t r = atomic_load_explicit(&h->r, memory_order_relaxed);
    uint64_t w = atomic_load_explicit(&h->w, memory_order_acquire);
    uint64_t n = (w - r) < max_ev ? (w - r) : max_ev;
    for (uint64_t i = 0; i < n; i++) {
        HkEvent ev = h->ring[(r + i) & HK_RING_MASK];
        out_words[i * 4u + 0u] = ev.kind;
        out_words[i * 4u + 1u] = ev.key_code;
        out_words[i * 4u + 2u] = ev.mods;
        out_words[i * 4u + 3u] = ev.t_ns;
    }
    atomic_store_explicit(&h->r, r + n, memory_order_release);
    return n;
}
