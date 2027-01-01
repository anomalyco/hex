// Shared libwayland-client.so.0 dlopen loader + bounded poll()-based roundtrip,
// plus connector-name (e.g. "DP-1") to 0-based wl_registry wl_output index mapping
// (matching pkg/ui's wayland_linux.c global order for wl_output version >= 2).
// Zero hard link dependency and zero compile-time wayland-client.h requirement.
#include "linux_util.h"
#include "wayland_linux.h"
#include <dlfcn.h>
#include <errno.h>
#include <poll.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define HX_WL_MAX_OUTPUTS        32u
#define HX_WL_NAME_CAP           128u
#define HX_WL_OUTPUT_RELEASE     0u
#define HX_WL_OUTPUT_DEADLINE_NS (200uLL * 1000000uLL)

static bool hx_wl_load_sym(void *lib, const char *name, void *out, size_t sz) {
    _Static_assert(sizeof(void *) == sizeof(void (*)(void)), "POSIX dlsym pointer width");
    void *p = dlsym(lib, name);
    if (!p || sz != sizeof(p)) return false;
    memcpy(out, &p, sizeof(p));
    return true;
}

void *hx_wl_open(HxWlApi *api) {
    if (!api) return NULL;
    memset(api, 0, sizeof(*api));
    void *lib = dlopen("libwayland-client.so.0", RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE);
    if (!lib) return NULL;
#define HX_WL_BIND(f, n) hx_wl_load_sym(lib, (n), &api->f, sizeof(api->f))
    bool ok =
        HX_WL_BIND(connect,          "wl_display_connect") &&
        HX_WL_BIND(disconnect,       "wl_display_disconnect") &&
        HX_WL_BIND(get_fd,           "wl_display_get_fd") &&
        HX_WL_BIND(flush,            "wl_display_flush") &&
        HX_WL_BIND(prepare_read,     "wl_display_prepare_read") &&
        HX_WL_BIND(cancel_read,      "wl_display_cancel_read") &&
        HX_WL_BIND(read_events,      "wl_display_read_events") &&
        HX_WL_BIND(dispatch_pending, "wl_display_dispatch_pending") &&
        HX_WL_BIND(marshal_flags,    "wl_proxy_marshal_flags") &&
        HX_WL_BIND(get_version,      "wl_proxy_get_version") &&
        HX_WL_BIND(add_listener,     "wl_proxy_add_listener") &&
        HX_WL_BIND(proxy_destroy,    "wl_proxy_destroy") &&
        HX_WL_BIND(registry_iface,   "wl_registry_interface") &&
        HX_WL_BIND(callback_iface,   "wl_callback_interface") &&
        HX_WL_BIND(output_iface,     "wl_output_interface");
#undef HX_WL_BIND
    if (!ok) {
        dlclose(lib);
        memset(api, 0, sizeof(*api));
        return NULL;
    }
    return lib;
}

uint64_t hx_wl_mono_ns(void) {
    struct timespec ts = { 0, 0 };
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
    return (uint64_t)ts.tv_sec * 1000000000uLL + (uint64_t)ts.tv_nsec;
}

static int hx_wl_rem_ms(uint64_t deadline_ns) {
    uint64_t now = hx_wl_mono_ns();
    if (now >= deadline_ns) return 0;
    uint64_t ms = (deadline_ns - now + 999999uLL) / 1000000uLL;
    return ms > 1000uLL ? 1000 : (int)ms;
}

typedef struct {
    void (*done)(void *data, void *callback, uint32_t callback_data);
} HxWlCbListener;

static void hx_wl_cb_done(void *data, void *cb, uint32_t serial) {
    (void)cb; (void)serial;
    if (data) *(bool *)data = true;
}

static const HxWlCbListener k_hx_wl_cb_listener = {
    .done = hx_wl_cb_done,
};

bool hx_wl_roundtrip_until(const HxWlApi *api, void *dpy, uint64_t deadline_ns) {
    if (!api || !dpy) return false;
    int fd = api->get_fd(dpy);
    if (fd < 0) return false;
    void *cb = api->marshal_flags(dpy, HX_WL_DISPLAY_SYNC, api->callback_iface, 1u, 0u, NULL);
    if (!cb) return false;
    bool done = false;
    if (api->add_listener(cb, (void (**)(void))(uintptr_t)&k_hx_wl_cb_listener, &done) != 0) {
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
            int rem_ms = hx_wl_rem_ms(deadline_ns);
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
            int rem_ms = hx_wl_rem_ms(deadline_ns);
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

// ---- wl_output connector-name lookup ----

typedef struct {
    void (*geometry)(void *data, void *output, int32_t x, int32_t y,
                     int32_t phys_w, int32_t phys_h, int32_t subpixel,
                     const char *make, const char *model, int32_t transform);
    void (*mode)(void *data, void *output, uint32_t flags,
                 int32_t width, int32_t height, int32_t refresh);
    void (*done)(void *data, void *output);
    void (*scale)(void *data, void *output, int32_t factor);
    void (*name)(void *data, void *output, const char *name);
    void (*description)(void *data, void *output, const char *description);
} HxWlOutputListener;

typedef struct {
    void *proxy;
    char  name[HX_WL_NAME_CAP];
} HxWlOutSlot;

typedef struct {
    HxWlApi     api;
    uint32_t    count;
    HxWlOutSlot slots[HX_WL_MAX_OUTPUTS];
} HxWlScan;

static void hx_wl_out_geometry(void *d, void *o, int32_t x, int32_t y,
                               int32_t pw, int32_t ph, int32_t sp,
                               const char *mk, const char *md, int32_t tr) {
    (void)d; (void)o; (void)x; (void)y; (void)pw;
    (void)ph; (void)sp; (void)mk; (void)md; (void)tr;
}

static void hx_wl_out_mode(void *d, void *o, uint32_t f, int32_t w, int32_t h, int32_t r) {
    (void)d; (void)o; (void)f; (void)w; (void)h; (void)r;
}

static void hx_wl_out_done(void *d, void *o) { (void)d; (void)o; }

static void hx_wl_out_scale(void *d, void *o, int32_t factor) {
    (void)d; (void)o; (void)factor;
}

static void hx_wl_out_name(void *d, void *o, const char *name) {
    (void)o;
    HxWlOutSlot *slot = (HxWlOutSlot *)d;
    if (slot && name) hx_strlcpy(slot->name, name, sizeof(slot->name));
}

static void hx_wl_out_desc(void *d, void *o, const char *desc) {
    (void)d; (void)o; (void)desc;
}

static const HxWlOutputListener k_hx_wl_out_listener = {
    .geometry    = hx_wl_out_geometry,
    .mode        = hx_wl_out_mode,
    .done        = hx_wl_out_done,
    .scale       = hx_wl_out_scale,
    .name        = hx_wl_out_name,
    .description = hx_wl_out_desc,
};

static void hx_wl_reg_global(void *d, void *reg, uint32_t name,
                             const char *iface, uint32_t ver) {
    HxWlScan *st = (HxWlScan *)d;
    if (!st || !iface || strcmp(iface, "wl_output") != 0 || ver < 2u) return;
    if (st->count >= HX_WL_MAX_OUTPUTS) return;
    uint32_t idx = st->count++;
    HxWlOutSlot *slot = &st->slots[idx];
    slot->proxy = NULL;
    slot->name[0] = '\0';
    if (ver >= 4u) {
        void *out = st->api.marshal_flags(reg, HX_WL_REGISTRY_BIND, st->api.output_iface,
                                          4u, 0u, name, "wl_output", 4u, NULL);
        if (out) {
            slot->proxy = out;
            (void)st->api.add_listener(out, (void (**)(void))(uintptr_t)&k_hx_wl_out_listener, slot);
        }
    }
}

static void hx_wl_reg_remove(void *d, void *reg, uint32_t name) {
    (void)d; (void)reg; (void)name;
}

static const HxWlRegistryListener k_hx_wl_reg_listener = {
    .global        = hx_wl_reg_global,
    .global_remove = hx_wl_reg_remove,
};

uint64_t hex_mac_linux_wayland_output_index(const uint8_t *name, uint64_t name_len) {
    if (!name || name_len == 0) return (uint64_t)UINT32_MAX;
    char want[HX_WL_NAME_CAP];
    if (!hx_copy_cstr(name, name_len, want, sizeof(want)) || want[0] == '\0') {
        return (uint64_t)UINT32_MAX;
    }
    const char *wd = getenv("WAYLAND_DISPLAY");
    if (!wd || wd[0] == '\0') return (uint64_t)UINT32_MAX;

    HxWlScan st;
    memset(&st, 0, sizeof(st));
    void *lib = hx_wl_open(&st.api);
    if (!lib) return (uint64_t)UINT32_MAX;

    void *dpy = st.api.connect(NULL);
    if (!dpy) {
        dlclose(lib);
        return (uint64_t)UINT32_MAX;
    }

    uint32_t found = UINT32_MAX;
    uint64_t deadline_ns = hx_wl_mono_ns() + HX_WL_OUTPUT_DEADLINE_NS;
    void *reg = st.api.marshal_flags(dpy, HX_WL_DISPLAY_GET_REGISTRY, st.api.registry_iface,
                                     st.api.get_version(dpy), 0u, NULL);
    bool ok = false;
    if (reg && st.api.add_listener(reg, (void (**)(void))(uintptr_t)&k_hx_wl_reg_listener, &st) == 0) {
        if (hx_wl_roundtrip_until(&st.api, dpy, deadline_ns)) {
            ok = st.count == 0u || hx_wl_roundtrip_until(&st.api, dpy, deadline_ns);
        }
    }
    if (ok) {
        for (uint32_t i = 0u; i < st.count; i++) {
            if (st.slots[i].name[0] != '\0' && strcmp(st.slots[i].name, want) == 0) {
                found = i;
                break;
            }
        }
    }
    for (uint32_t i = 0u; i < st.count; i++) {
        void *out = st.slots[i].proxy;
        if (!out) continue;
        if (ok) {
            (void)st.api.marshal_flags(out, HX_WL_OUTPUT_RELEASE, NULL,
                                       st.api.get_version(out), HX_WL_MARSHAL_FLAG_DESTROY);
        } else {
            st.api.proxy_destroy(out);
        }
    }
    if (reg) st.api.proxy_destroy(reg);
    st.api.disconnect(dpy);
    dlclose(lib);
    return (uint64_t)found;
}
