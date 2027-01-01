// X11 global hotkey backend: XRecord via dlopen with 10 ms XQueryKeymap fallback.
// Opens libX11 via hx_x11_open_lib() so RTLD_NODELETE and XInitThreads() are shared
// with runtime_linux.c before any XOpenDisplay call.
#include "hotkey_linux.h"
#include <dlfcn.h>
#include <errno.h>
#include <linux/input.h>
#include <poll.h>
#include <string.h>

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

typedef struct {
    const HxHotkeyX11Sink *sink;
    void (*free_data)(HxXRecData *);
} HxXRecCtx;

static void on_xrecord(char *priv, HxXRecData *d) {
    if (!d) return;
    const HxXRecCtx *rc = (const HxXRecCtx *)(const void *)priv;
    const HxHotkeyX11Sink *s = rc->sink;
    if (d->category == 0 && d->data && d->data_len >= 1) {
        // XRecordInterceptData.data_len is in 4-byte units (a 32-byte xEvent is 8).
        size_t data_bytes = d->data_len <= (SIZE_MAX / 4u) ? (size_t)d->data_len * 4u : SIZE_MAX;
        unsigned char type = d->data[0] & 0x7Fu;
        unsigned char detail = d->data[1];
        // Ignore pointer motion (6) in O(1) unless the middle button is held and not yet dragged.
        if ((type == 6 && s->middle->down && !s->middle->dragged) ||
            ((type == 4 || type == 5) && detail == 2)) {
            bool mid_on = atomic_load_explicit(s->middle_mouse_enabled, memory_order_acquire);
            int phase = hx_x11_middle_mouse_event(s->middle, mid_on, d->data, data_bytes);
            if (phase >= 0) {
                uint64_t mods = atomic_load_explicit(s->live_mods, memory_order_relaxed);
                s->push_event(s->ctx, 9u, (uint64_t)phase, mods);
            }
        } else if ((type == 2 || type == 3) && detail >= 8) {
            s->on_key(s->ctx, (uint32_t)(detail - 8), type == 2 ? 1 : 0);
        } else if ((type == 4 || type == 5) && (detail == 1 || detail == 3)) {
            s->on_key(s->ctx, detail == 1 ? BTN_LEFT : BTN_RIGHT, type == 4 ? 1 : 0);
        }
    }
    if (rc->free_data) rc->free_data(d);
}

bool hx_hotkey_run_x11(const HxHotkeyX11Sink *sink) {
    if (!sink || !hx_is_x11()) return false;
    void *x11 = hx_x11_open_lib();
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
        HxXRecCtx rctx = { .sink = sink, .free_data = dlsym(xtst, "XRecordFreeData") };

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
                if (ctx && enable_async(data, ctx, on_xrecord, (char *)(void *)&rctx)) {
                    int dfd = xconn(data);
                    sink->signal_ready(sink->ctx, true);
                    while (!atomic_load_explicit(sink->stop, memory_order_acquire)) {
                        struct pollfd fds[2] = {
                            { .fd = sink->stop_fd, .events = POLLIN },
                            { .fd = dfd, .events = POLLIN },
                        };
                        int pr = poll(fds, 2, -1);
                        if (pr < 0) { if (errno == EINTR) continue; break; }
                        if (fds[0].revents & (POLLIN | POLLHUP | POLLERR | POLLNVAL)) break;
                        if (fds[1].revents & POLLIN) proc_rep(data);
                        else if (fds[1].revents & (POLLERR | POLLHUP | POLLNVAL)) break;
                    }
                    atomic_store_explicit(sink->active_tap, false, memory_order_release);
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
        sink->signal_ready(sink->ctx, true);
        while (!atomic_load_explicit(sink->stop, memory_order_acquire)) {
            struct pollfd pf = { .fd = sink->stop_fd, .events = POLLIN };
            int pr = poll(&pf, 1, 10);
            if (pr > 0) break;
            xqkm(ctrl, cur);
            for (int kc = 8; kc < 256; kc++) {
                int was = (prev[kc >> 3] >> (kc & 7)) & 1;
                int now = (cur[kc >> 3] >> (kc & 7)) & 1;
                if (was != now) sink->on_key(sink->ctx, (uint32_t)(kc - 8), now);
            }
            memcpy(prev, cur, sizeof(prev));
        }
        atomic_store_explicit(sink->active_tap, false, memory_order_release);
        xclose(ctrl);
        dlclose(x11);
        return true;
    }
    xclose(ctrl);
    dlclose(x11);
    return false;
}
