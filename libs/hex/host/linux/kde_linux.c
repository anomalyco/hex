// Optional libwayland-client dlopen bridge for KDE Plasma Wayland focused-window
// detection via org_kde_plasma_window_management (capped at v13, requires v12+
// for get_window_by_uuid).
// Zero hard link dependency and zero compile-time wayland-client.h requirement.
#include "linux_util.h"
#include <dlfcn.h>
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define HX_WL_DISPLAY_SYNC         0u
#define HX_WL_DISPLAY_GET_REGISTRY 1u
#define HX_WL_REGISTRY_BIND        0u
#define HX_WL_MARSHAL_FLAG_DESTROY (1u << 0)

#define HX_KDE_MGR_MIN_VERSION     12u
#define HX_KDE_MGR_MAX_VERSION     13u
#define HX_KDE_MGR_GET_WIN_UUID    2u
#define HX_KDE_WIN_DESTROY         7u
#define HX_KDE_STATE_ACTIVE        0x1u

#define HX_KDE_MAX_WINDOWS         128u
#define HX_KDE_UUID_CAP            64u
#define HX_KDE_APP_CAP             256u
#define HX_KDE_TITLE_CAP           512u

#define HX_KDE_DEADLINE_NS         (200uLL * 1000000uLL)
#define HX_KDE_CACHE_TTL_NS        (200uLL * 1000000uLL)
#define HX_KDE_UNAVAIL_TTL_NS      (60uLL * 1000000000uLL)

// Minimal Wayland wire ABI (wayland-util.h).
struct hx_wl_array {
    size_t size;
    size_t alloc;
    void  *data;
};

struct hx_wl_interface;

struct hx_wl_message {
    const char                    *name;
    const char                    *signature;
    const struct hx_wl_interface **types;
};

struct hx_wl_interface {
    const char                 *name;
    int                         version;
    int                         method_count;
    const struct hx_wl_message *methods;
    int                         event_count;
    const struct hx_wl_message *events;
};

// ---- org_kde_plasma_window_management / org_kde_plasma_window (v13) ----
static const struct hx_wl_interface hx_plasma_window_iface;

static const struct hx_wl_interface *hx_types_null[5] = { NULL, NULL, NULL, NULL, NULL };
static const struct hx_wl_interface *hx_types_win_new[2] = { &hx_plasma_window_iface, NULL };
static const struct hx_wl_interface *hx_types_win_obj[1] = { &hx_plasma_window_iface };

static const struct hx_wl_message hx_plasma_mgr_methods[] = {
    { "show_desktop",       "u",    hx_types_null },
    { "get_window",         "nu",   hx_types_win_new },
    { "get_window_by_uuid", "12ns", hx_types_win_new },
};

static const struct hx_wl_message hx_plasma_mgr_events[] = {
    { "show_desktop_changed",        "u",    hx_types_null },
    { "window",                      "u",    hx_types_null },
    { "stacking_order_changed",      "11a",  hx_types_null },
    { "stacking_order_uuid_changed", "12s",  hx_types_null },
    { "window_with_uuid",            "13us", hx_types_null },
};

static const struct hx_wl_interface hx_plasma_mgr_iface = {
    "org_kde_plasma_window_management",
    (int)HX_KDE_MGR_MAX_VERSION,
    (int)(sizeof(hx_plasma_mgr_methods) / sizeof(hx_plasma_mgr_methods[0])),
    hx_plasma_mgr_methods,
    (int)(sizeof(hx_plasma_mgr_events) / sizeof(hx_plasma_mgr_events[0])),
    hx_plasma_mgr_events,
};

static const struct hx_wl_message hx_plasma_window_methods[] = {
    { "set_state",                         "uu",    hx_types_null },
    { "set_virtual_desktop",               "u",     hx_types_null },
    { "set_minimized_geometry",            "ouuuu", hx_types_null },
    { "unset_minimized_geometry",          "o",     hx_types_null },
    { "close",                             "",      hx_types_null },
    { "request_move",                      "3",     hx_types_null },
    { "request_resize",                    "3",     hx_types_null },
    { "destroy",                           "4",     hx_types_null },
    { "get_icon",                          "7h",    hx_types_null },
    { "request_enter_virtual_desktop",     "8s",    hx_types_null },
    { "request_enter_new_virtual_desktop", "8",     hx_types_null },
    { "request_leave_virtual_desktop",     "8s",    hx_types_null },
};

static const struct hx_wl_message hx_plasma_window_events[] = {
    { "title_changed",            "s",     hx_types_null },
    { "app_id_changed",           "s",     hx_types_null },
    { "state_changed",            "u",     hx_types_null },
    { "virtual_desktop_changed",  "i",     hx_types_null },
    { "themed_icon_name_changed", "s",     hx_types_null },
    { "unmapped",                 "",      hx_types_null },
    { "initial_state",            "4",     hx_types_null },
    { "parent_window",            "5?o",   hx_types_win_obj },
    { "geometry",                 "6iiuu", hx_types_null },
    { "icon_changed",             "7",     hx_types_null },
    { "pid_changed",              "8u",    hx_types_null },
    { "virtual_desktop_entered",  "8s",    hx_types_null },
    { "virtual_desktop_left",     "8s",    hx_types_null },
    { "application_menu",         "10ss",  hx_types_null },
};

static const struct hx_wl_interface hx_plasma_window_iface = {
    "org_kde_plasma_window",
    (int)HX_KDE_MGR_MAX_VERSION,
    (int)(sizeof(hx_plasma_window_methods) / sizeof(hx_plasma_window_methods[0])),
    hx_plasma_window_methods,
    (int)(sizeof(hx_plasma_window_events) / sizeof(hx_plasma_window_events[0])),
    hx_plasma_window_events,
};

// ---- libwayland-client dlopen API ----
typedef struct {
    void *(*connect)(const char *name);
    void (*disconnect)(void *display);
    int (*get_fd)(void *display);
    int (*flush)(void *display);
    int (*prepare_read)(void *display);
    void (*cancel_read)(void *display);
    int (*read_events)(void *display);
    int (*dispatch_pending)(void *display);
    void *(*marshal_flags)(void *proxy, uint32_t opcode,
                           const void *interface, uint32_t version,
                           uint32_t flags, ...);
    uint32_t (*get_version)(void *proxy);
    int (*add_listener)(void *proxy, void (**impl)(void), void *data);
    void (*proxy_destroy)(void *proxy);
    const void *registry_iface;
    const void *callback_iface;
} HxKdeWlApi;

static bool hx_kde_wl_load(void *lib, HxKdeWlApi *api) {
    memset(api, 0, sizeof(*api));
    api->connect          = dlsym(lib, "wl_display_connect");
    api->disconnect       = dlsym(lib, "wl_display_disconnect");
    api->get_fd           = dlsym(lib, "wl_display_get_fd");
    api->flush            = dlsym(lib, "wl_display_flush");
    api->prepare_read     = dlsym(lib, "wl_display_prepare_read");
    api->cancel_read      = dlsym(lib, "wl_display_cancel_read");
    api->read_events      = dlsym(lib, "wl_display_read_events");
    api->dispatch_pending = dlsym(lib, "wl_display_dispatch_pending");
    api->marshal_flags    = dlsym(lib, "wl_proxy_marshal_flags");
    api->get_version      = dlsym(lib, "wl_proxy_get_version");
    api->add_listener     = dlsym(lib, "wl_proxy_add_listener");
    api->proxy_destroy    = dlsym(lib, "wl_proxy_destroy");
    api->registry_iface   = dlsym(lib, "wl_registry_interface");
    api->callback_iface   = dlsym(lib, "wl_callback_interface");
    return api->connect && api->disconnect && api->get_fd && api->flush
        && api->prepare_read && api->cancel_read && api->read_events
        && api->dispatch_pending && api->marshal_flags && api->get_version
        && api->add_listener && api->proxy_destroy
        && api->registry_iface && api->callback_iface;
}

static uint64_t hx_kde_mono_ns(void) {
    struct timespec ts = { 0, 0 };
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
    return (uint64_t)ts.tv_sec * 1000000000uLL + (uint64_t)ts.tv_nsec;
}

static int hx_kde_rem_ms(uint64_t deadline_ns) {
    uint64_t now = hx_kde_mono_ns();
    if (now >= deadline_ns) return 0;
    uint64_t diff_ns = deadline_ns - now;
    uint64_t ms = (diff_ns + 999999uLL) / 1000000uLL;
    return ms > 1000uLL ? 1000 : (int)ms;
}

static void hx_kde_copy_utf8(char *dst, size_t cap, const char *src) {
    if (!dst || cap == 0) return;
    if (!src) { dst[0] = '\0'; return; }
    uint64_t n = hex_utf8_safe_prefix(src, (uint64_t)strlen(src), (uint64_t)(cap - 1u));
    if (n > 0) memcpy(dst, src, (size_t)n);
    dst[n] = '\0';
}

// ---- Bounded poll()-based wl_display_sync roundtrip ----
typedef struct {
    void (*done)(void *data, void *callback, uint32_t callback_data);
} HxKdeCbListener;

static void hx_kde_cb_done(void *data, void *cb, uint32_t serial) {
    (void)cb; (void)serial;
    if (data) *(bool *)data = true;
}

static const HxKdeCbListener k_hx_kde_cb_listener = {
    .done = hx_kde_cb_done,
};

static bool hx_kde_roundtrip_until(const HxKdeWlApi *api, void *dpy, uint64_t deadline_ns) {
    int fd = api->get_fd(dpy);
    if (fd < 0) return false;
    void *cb = api->marshal_flags(dpy, HX_WL_DISPLAY_SYNC, api->callback_iface, 1u, 0u, NULL);
    if (!cb) return false;
    bool done = false;
    if (api->add_listener(cb, (void (**)(void))(uintptr_t)&k_hx_kde_cb_listener, &done) != 0) {
        api->proxy_destroy(cb);
        return false;
    }

    while (!done) {
        while (api->prepare_read(dpy) != 0) {
            if (api->dispatch_pending(dpy) < 0) {
                api->proxy_destroy(cb);
                return false;
            }
            if (done) {
                api->proxy_destroy(cb);
                return true;
            }
        }

        while (api->flush(dpy) < 0) {
            if (errno != EAGAIN) {
                api->cancel_read(dpy);
                api->proxy_destroy(cb);
                return false;
            }
            int rem_ms = hx_kde_rem_ms(deadline_ns);
            if (rem_ms <= 0) {
                api->cancel_read(dpy);
                api->proxy_destroy(cb);
                return false;
            }
            struct pollfd wpfd = { .fd = fd, .events = POLLOUT, .revents = 0 };
            int pr = poll(&wpfd, 1, rem_ms);
            if (pr < 0 && errno == EINTR) continue;
            if (pr <= 0 || (wpfd.revents & (POLLERR | POLLHUP | POLLNVAL))) {
                api->cancel_read(dpy);
                api->proxy_destroy(cb);
                return false;
            }
        }

        for (;;) {
            int rem_ms = hx_kde_rem_ms(deadline_ns);
            if (rem_ms <= 0) {
                api->cancel_read(dpy);
                api->proxy_destroy(cb);
                return false;
            }
            struct pollfd rpfd = { .fd = fd, .events = POLLIN, .revents = 0 };
            int pr = poll(&rpfd, 1, rem_ms);
            if (pr < 0 && errno == EINTR) continue;
            if (pr <= 0 || (rpfd.revents & (POLLERR | POLLNVAL))) {
                api->cancel_read(dpy);
                api->proxy_destroy(cb);
                return false;
            }
            break;
        }

        if (api->read_events(dpy) < 0 || api->dispatch_pending(dpy) < 0) {
            api->proxy_destroy(cb);
            return false;
        }
    }

    api->proxy_destroy(cb);
    return true;
}

// ---- Heap-allocated per-query scan state ----
typedef struct HxKdeScan HxKdeScan;

typedef struct {
    HxKdeScan *owner;
    void      *obj;
    char       uuid[HX_KDE_UUID_CAP];
    char       app[HX_KDE_APP_CAP];
    char       title[HX_KDE_TITLE_CAP];
    uint32_t   pid;
    uint32_t   state;
    bool       initial_done;
    bool       gone;
} HxKdeWin;

struct HxKdeScan {
    const HxKdeWlApi *api;
    void             *mgr;
    size_t            n;
    HxKdeWin          wins[HX_KDE_MAX_WINDOWS];
};

typedef struct {
    void (*title_changed)(void *, void *, const char *);
    void (*app_id_changed)(void *, void *, const char *);
    void (*state_changed)(void *, void *, uint32_t);
    void (*virtual_desktop_changed)(void *, void *, int32_t);
    void (*themed_icon_name_changed)(void *, void *, const char *);
    void (*unmapped)(void *, void *);
    void (*initial_state)(void *, void *);
    void (*parent_window)(void *, void *, void *);
    void (*geometry)(void *, void *, int32_t, int32_t, uint32_t, uint32_t);
    void (*icon_changed)(void *, void *);
    void (*pid_changed)(void *, void *, uint32_t);
    void (*virtual_desktop_entered)(void *, void *, const char *);
    void (*virtual_desktop_left)(void *, void *, const char *);
    void (*application_menu)(void *, void *, const char *, const char *);
} HxKdeWinListener;

static void hx_kde_win_title(void *d, void *o, const char *v) {
    (void)o;
    HxKdeWin *w = (HxKdeWin *)d;
    if (w) hx_kde_copy_utf8(w->title, sizeof(w->title), v);
}
static void hx_kde_win_app(void *d, void *o, const char *v) {
    (void)o;
    HxKdeWin *w = (HxKdeWin *)d;
    if (w) hx_kde_copy_utf8(w->app, sizeof(w->app), v);
}
static void hx_kde_win_state(void *d, void *o, uint32_t v) {
    (void)o;
    HxKdeWin *w = (HxKdeWin *)d;
    if (w) w->state = v;
}
static void hx_kde_win_pid(void *d, void *o, uint32_t v) {
    (void)o;
    HxKdeWin *w = (HxKdeWin *)d;
    if (w) w->pid = v;
}
static void hx_kde_win_unmapped(void *d, void *o) {
    (void)o;
    HxKdeWin *w = (HxKdeWin *)d;
    if (w) w->gone = true;
}
static void hx_kde_win_initial(void *d, void *o) {
    (void)o;
    HxKdeWin *w = (HxKdeWin *)d;
    if (w) w->initial_done = true;
}
static void hx_kde_noop_obj(void *d, void *o) { (void)d; (void)o; }
static void hx_kde_noop_str(void *d, void *o, const char *v) { (void)d; (void)o; (void)v; }
static void hx_kde_noop_i32(void *d, void *o, int32_t v) { (void)d; (void)o; (void)v; }
static void hx_kde_noop_parent(void *d, void *o, void *p) { (void)d; (void)o; (void)p; }
static void hx_kde_noop_geom(void *d, void *o, int32_t x, int32_t y, uint32_t w, uint32_t h) {
    (void)d; (void)o; (void)x; (void)y; (void)w; (void)h;
}
static void hx_kde_noop_appmenu(void *d, void *o, const char *a, const char *b) {
    (void)d; (void)o; (void)a; (void)b;
}

static const HxKdeWinListener k_hx_kde_win_listener = {
    .title_changed            = hx_kde_win_title,
    .app_id_changed           = hx_kde_win_app,
    .state_changed            = hx_kde_win_state,
    .virtual_desktop_changed  = hx_kde_noop_i32,
    .themed_icon_name_changed = hx_kde_noop_str,
    .unmapped                 = hx_kde_win_unmapped,
    .initial_state            = hx_kde_win_initial,
    .parent_window            = hx_kde_noop_parent,
    .geometry                 = hx_kde_noop_geom,
    .icon_changed             = hx_kde_noop_obj,
    .pid_changed              = hx_kde_win_pid,
    .virtual_desktop_entered  = hx_kde_noop_str,
    .virtual_desktop_left     = hx_kde_noop_str,
    .application_menu         = hx_kde_noop_appmenu,
};

static void hx_kde_add_uuid(HxKdeScan *s, const char *uuid) {
    if (!s || !s->mgr || !uuid || uuid[0] == '\0') return;
    if (strlen(uuid) >= HX_KDE_UUID_CAP) return;
    for (size_t i = 0; i < s->n; i++) {
        if (strcmp(s->wins[i].uuid, uuid) == 0) return;
    }
    if (s->n >= HX_KDE_MAX_WINDOWS) return;
    uint32_t ver = s->api->get_version(s->mgr);
    if (ver < HX_KDE_MGR_MIN_VERSION) return;
    void *win = s->api->marshal_flags(s->mgr, HX_KDE_MGR_GET_WIN_UUID,
                                      &hx_plasma_window_iface, ver, 0u, NULL, uuid);
    if (!win) return;
    HxKdeWin *w = &s->wins[s->n];
    memset(w, 0, sizeof(*w));
    w->owner = s;
    w->obj = win;
    hx_strlcpy(w->uuid, uuid, sizeof(w->uuid));
    if (s->api->add_listener(win, (void (**)(void))(uintptr_t)&k_hx_kde_win_listener, w) != 0) {
        s->api->proxy_destroy(win);
        w->obj = NULL;
        return;
    }
    s->n++;
}

static void hx_kde_mgr_show(void *d, void *m, uint32_t v) { (void)d; (void)m; (void)v; }
static void hx_kde_mgr_window(void *d, void *m, uint32_t v) { (void)d; (void)m; (void)v; }
static void hx_kde_mgr_stack(void *d, void *m, struct hx_wl_array *a) { (void)d; (void)m; (void)a; }
static void hx_kde_mgr_stack_uuid(void *d, void *m, const char *uuids) {
    (void)m;
    HxKdeScan *s = (HxKdeScan *)d;
    if (!s || !uuids) return;
    char token[HX_KDE_UUID_CAP];
    const char *p = uuids;
    while (*p != '\0') {
        const char *semi = strchr(p, ';');
        size_t len = semi ? (size_t)(semi - p) : strlen(p);
        if (len > 0 && len < sizeof(token)) {
            memcpy(token, p, len);
            token[len] = '\0';
            hx_kde_add_uuid(s, token);
        }
        if (!semi) break;
        p = semi + 1;
    }
}
static void hx_kde_mgr_window_uuid(void *d, void *m, uint32_t id, const char *uuid) {
    (void)m; (void)id;
    hx_kde_add_uuid((HxKdeScan *)d, uuid);
}

typedef struct {
    void (*show_desktop_changed)(void *, void *, uint32_t);
    void (*window)(void *, void *, uint32_t);
    void (*stacking_order_changed)(void *, void *, struct hx_wl_array *);
    void (*stacking_order_uuid_changed)(void *, void *, const char *);
    void (*window_with_uuid)(void *, void *, uint32_t, const char *);
} HxKdeMgrListener;

static const HxKdeMgrListener k_hx_kde_mgr_listener = {
    .show_desktop_changed        = hx_kde_mgr_show,
    .window                      = hx_kde_mgr_window,
    .stacking_order_changed      = hx_kde_mgr_stack,
    .stacking_order_uuid_changed = hx_kde_mgr_stack_uuid,
    .window_with_uuid            = hx_kde_mgr_window_uuid,
};

static void hx_kde_reg_global(void *d, void *reg, uint32_t name,
                              const char *iface, uint32_t version) {
    HxKdeScan *s = (HxKdeScan *)d;
    if (!s || s->mgr || !iface) return;
    if (strcmp(iface, hx_plasma_mgr_iface.name) != 0) return;
    if (version < HX_KDE_MGR_MIN_VERSION) return;
    uint32_t v = version < HX_KDE_MGR_MAX_VERSION ? version : HX_KDE_MGR_MAX_VERSION;
    void *mgr = s->api->marshal_flags(reg, HX_WL_REGISTRY_BIND, &hx_plasma_mgr_iface,
                                      v, 0u, name, hx_plasma_mgr_iface.name, v, NULL);
    if (!mgr) return;
    if (s->api->add_listener(mgr, (void (**)(void))(uintptr_t)&k_hx_kde_mgr_listener, s) != 0) {
        s->api->proxy_destroy(mgr);
        return;
    }
    s->mgr = mgr;
}

static void hx_kde_reg_remove(void *d, void *reg, uint32_t name) {
    (void)d; (void)reg; (void)name;
}

typedef struct {
    void (*global)(void *, void *, uint32_t, const char *, uint32_t);
    void (*global_remove)(void *, void *, uint32_t);
} HxKdeRegListener;

static const HxKdeRegListener k_hx_kde_reg_listener = {
    .global        = hx_kde_reg_global,
    .global_remove = hx_kde_reg_remove,
};

// ---- Desktop gate & TTL cache ----
typedef struct {
    bool     valid;
    bool     has_active;
    uint64_t expires_ns;
    char     app[HX_KDE_APP_CAP];
    char     title[HX_KDE_TITLE_CAP];
    int64_t  pid;
} HxKdeCache;

static pthread_mutex_t  g_kde_mu = PTHREAD_MUTEX_INITIALIZER;
static HxKdeCache       g_kde_cache;
static _Atomic uint64_t g_kde_unavail_until_ns = 0;

bool hx_linux_is_kde_desktop(const char *xdg_desktop, const char *kde_full) {
    if (kde_full && kde_full[0] != '\0') return true;
    if (!xdg_desktop || xdg_desktop[0] == '\0') return false;
    const char *p = xdg_desktop;
    while (*p != '\0') {
        const char *colon = strchr(p, ':');
        size_t len = colon ? (size_t)(colon - p) : strlen(p);
        if (len == 3u
            && (p[0] == 'K' || p[0] == 'k')
            && (p[1] == 'D' || p[1] == 'd')
            && (p[2] == 'E' || p[2] == 'e')) {
            return true;
        }
        if (!colon) break;
        p = colon + 1;
    }
    return false;
}

static uint64_t hx_kde_emit_cache(const HxKdeCache *c,
                                  uint8_t *app_out, uint64_t app_cap,
                                  uint8_t *title_out, uint64_t title_cap,
                                  int64_t *meta_out, uint64_t meta_cap) {
    if (!c->has_active || c->app[0] == '\0') return 0;
    uint64_t acopy = hx_write_utf8(c->app, app_out, app_cap);
    uint64_t tcopy = (title_out && title_cap > 0) ? hx_write_utf8(c->title, title_out, title_cap) : 0;
    if (meta_out && meta_cap >= 3) {
        meta_out[0] = (int64_t)acopy;
        meta_out[1] = (int64_t)tcopy;
        meta_out[2] = c->pid;
    }
    return acopy > 0 ? 1u : 0u;
}

static void hx_kde_probe_locked(uint64_t now_ns) {
    g_kde_cache.valid = true;
    g_kde_cache.has_active = false;
    g_kde_cache.expires_ns = now_ns + HX_KDE_CACHE_TTL_NS;
    g_kde_cache.app[0] = '\0';
    g_kde_cache.title[0] = '\0';
    g_kde_cache.pid = 0;

    void *lib = dlopen("libwayland-client.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) {
        atomic_store_explicit(&g_kde_unavail_until_ns, now_ns + HX_KDE_UNAVAIL_TTL_NS,
                              memory_order_relaxed);
        return;
    }
    HxKdeWlApi api;
    if (!hx_kde_wl_load(lib, &api)) {
        dlclose(lib);
        atomic_store_explicit(&g_kde_unavail_until_ns, now_ns + HX_KDE_UNAVAIL_TTL_NS,
                              memory_order_relaxed);
        return;
    }
    void *dpy = api.connect(NULL);
    if (!dpy) {
        dlclose(lib);
        return;
    }
    HxKdeScan *scan = (HxKdeScan *)calloc(1u, sizeof(*scan));
    if (!scan) {
        api.disconnect(dpy);
        dlclose(lib);
        return;
    }
    scan->api = &api;

    uint64_t deadline_ns = now_ns + HX_KDE_DEADLINE_NS;
    void *reg = api.marshal_flags(dpy, HX_WL_DISPLAY_GET_REGISTRY, api.registry_iface,
                                  api.get_version(dpy), 0u, NULL);
    bool healthy = false;
    if (reg && api.add_listener(reg, (void (**)(void))(uintptr_t)&k_hx_kde_reg_listener, scan) == 0) {
        if (hx_kde_roundtrip_until(&api, dpy, deadline_ns)) {
            if (!scan->mgr) {
                healthy = true;
                atomic_store_explicit(&g_kde_unavail_until_ns,
                                      hx_kde_mono_ns() + HX_KDE_UNAVAIL_TTL_NS,
                                      memory_order_relaxed);
            } else if (hx_kde_roundtrip_until(&api, dpy, deadline_ns)) {
                healthy = scan->n == 0 || hx_kde_roundtrip_until(&api, dpy, deadline_ns);
                if (healthy && scan->n > 0) {
                    bool all_init = true;
                    for (size_t i = 0; i < scan->n; i++) {
                        if (!scan->wins[i].gone && !scan->wins[i].initial_done) {
                            all_init = false;
                            break;
                        }
                    }
                    if (!all_init) {
                        healthy = hx_kde_roundtrip_until(&api, dpy, deadline_ns);
                    }
                }
            }
        }
    }

    if (healthy) {
        for (size_t i = 0; i < scan->n; i++) {
            const HxKdeWin *w = &scan->wins[i];
            if (!w->gone && (w->state & HX_KDE_STATE_ACTIVE) != 0u) {
                hx_kde_copy_utf8(g_kde_cache.app, sizeof(g_kde_cache.app), w->app);
                hx_kde_copy_utf8(g_kde_cache.title, sizeof(g_kde_cache.title), w->title);
                g_kde_cache.pid = (int64_t)w->pid;
                g_kde_cache.has_active = true;
                break;
            }
        }
    }
    g_kde_cache.expires_ns = hx_kde_mono_ns() + HX_KDE_CACHE_TTL_NS;

    for (size_t i = 0; i < scan->n; i++) {
        void *win = scan->wins[i].obj;
        if (!win) continue;
        uint32_t ver = api.get_version(win);
        if (healthy && ver >= 4u) {
            (void)api.marshal_flags(win, HX_KDE_WIN_DESTROY, NULL, ver, HX_WL_MARSHAL_FLAG_DESTROY);
        } else {
            api.proxy_destroy(win);
        }
    }
    if (scan->mgr) api.proxy_destroy(scan->mgr);
    if (reg) api.proxy_destroy(reg);
    api.disconnect(dpy);
    free(scan);
    dlclose(lib);
}

uint64_t hex_mac_linux_kde_active_window(uint8_t *app_out, uint64_t app_cap,
                                         uint8_t *title_out, uint64_t title_cap,
                                         int64_t *meta_out, uint64_t meta_cap) {
    if (meta_out && meta_cap >= 3) {
        meta_out[0] = 0;
        meta_out[1] = 0;
        meta_out[2] = 0;
    }
    if (!app_out || app_cap == 0) return 0;
    if (!hx_is_wayland()) return 0;
    const char *wd = getenv("WAYLAND_DISPLAY");
    if (!wd || wd[0] == '\0') return 0;
    if (!hx_linux_is_kde_desktop(getenv("XDG_CURRENT_DESKTOP"), getenv("KDE_FULL_SESSION"))) {
        return 0;
    }

    uint64_t now_ns = hx_kde_mono_ns();
    uint64_t unavail_until = atomic_load_explicit(&g_kde_unavail_until_ns, memory_order_relaxed);
    if (unavail_until != 0 && now_ns < unavail_until) return 0;

    pthread_mutex_lock(&g_kde_mu);
    now_ns = hx_kde_mono_ns();
    unavail_until = atomic_load_explicit(&g_kde_unavail_until_ns, memory_order_relaxed);
    uint64_t ok = 0;
    if (unavail_until == 0 || now_ns >= unavail_until) {
        if (!g_kde_cache.valid || now_ns >= g_kde_cache.expires_ns) {
            hx_kde_probe_locked(now_ns);
        }
        ok = hx_kde_emit_cache(&g_kde_cache, app_out, app_cap, title_out, title_cap,
                               meta_out, meta_cap);
    }
    pthread_mutex_unlock(&g_kde_mu);
    return ok;
}
