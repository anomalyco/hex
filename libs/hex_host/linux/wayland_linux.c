// Optional libwayland-client dlopen bridge for mapping a compositor connector name
// (e.g. "DP-1") to its 0-based wl_registry wl_output index (matching pkg/ui's
// wayland_linux.c global order for wl_output version >= 2).
// Zero hard link dependency and zero compile-time wayland-client.h requirement.
#include "linux_util.h"
#include <dlfcn.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define HX_WL_MAX_OUTPUTS          32u
#define HX_WL_NAME_CAP             128u
#define HX_WL_DISPLAY_GET_REGISTRY 1u
#define HX_WL_REGISTRY_BIND        0u
#define HX_WL_OUTPUT_RELEASE       0u
#define HX_WL_MARSHAL_FLAG_DESTROY (1u << 0)

typedef void *(*HxWlConnectFn)(const char *name);
typedef void (*HxWlDisconnectFn)(void *display);
typedef int (*HxWlRoundtripFn)(void *display);
typedef void *(*HxWlMarshalFlagsFn)(void *proxy, uint32_t opcode,
                                    const void *interface, uint32_t version,
                                    uint32_t flags, ...);
typedef uint32_t (*HxWlGetVersionFn)(void *proxy);
typedef int (*HxWlAddListenerFn)(void *proxy, void (**impl)(void), void *data);
typedef void (*HxWlProxyDestroyFn)(void *proxy);

typedef struct {
    HxWlConnectFn      connect;
    HxWlDisconnectFn   disconnect;
    HxWlRoundtripFn    roundtrip;
    HxWlMarshalFlagsFn marshal_flags;
    HxWlGetVersionFn   get_version;
    HxWlAddListenerFn  add_listener;
    HxWlProxyDestroyFn proxy_destroy;
    const void        *registry_iface;
    const void        *output_iface;
} HxWlApi;

typedef struct {
    void (*global)(void *data, void *registry, uint32_t name,
                   const char *interface, uint32_t version);
    void (*global_remove)(void *data, void *registry, uint32_t name);
} HxWlRegistryListener;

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

static bool hx_wl_load_api(void *lib, HxWlApi *api) {
    api->connect        = dlsym(lib, "wl_display_connect");
    api->disconnect     = dlsym(lib, "wl_display_disconnect");
    api->roundtrip      = dlsym(lib, "wl_display_roundtrip");
    api->marshal_flags  = dlsym(lib, "wl_proxy_marshal_flags");
    api->get_version    = dlsym(lib, "wl_proxy_get_version");
    api->add_listener   = dlsym(lib, "wl_proxy_add_listener");
    api->proxy_destroy  = dlsym(lib, "wl_proxy_destroy");
    api->registry_iface = dlsym(lib, "wl_registry_interface");
    api->output_iface   = dlsym(lib, "wl_output_interface");
    return api->connect && api->disconnect && api->roundtrip && api->marshal_flags
        && api->get_version && api->add_listener && api->proxy_destroy
        && api->registry_iface && api->output_iface;
}

uint64_t hex_mac_linux_wayland_output_index(const uint8_t *name, uint64_t name_len) {
    if (!name || name_len == 0) return (uint64_t)UINT32_MAX;
    char want[HX_WL_NAME_CAP];
    if (!hx_copy_cstr(name, name_len, want, sizeof(want)) || want[0] == '\0') {
        return (uint64_t)UINT32_MAX;
    }
    const char *wd = getenv("WAYLAND_DISPLAY");
    if (!wd || wd[0] == '\0') return (uint64_t)UINT32_MAX;

    void *lib = dlopen("libwayland-client.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return (uint64_t)UINT32_MAX;

    HxWlScan st;
    memset(&st, 0, sizeof(st));
    uint32_t found = UINT32_MAX;
    if (!hx_wl_load_api(lib, &st.api)) {
        dlclose(lib);
        return (uint64_t)UINT32_MAX;
    }

    void *dpy = st.api.connect(NULL);
    if (!dpy) {
        dlclose(lib);
        return (uint64_t)UINT32_MAX;
    }

    void *reg = st.api.marshal_flags(dpy, HX_WL_DISPLAY_GET_REGISTRY, st.api.registry_iface,
                                     st.api.get_version(dpy), 0u, NULL);
    bool ok = false;
    if (reg && st.api.add_listener(reg, (void (**)(void))(uintptr_t)&k_hx_wl_reg_listener, &st) == 0) {
        if (st.api.roundtrip(dpy) >= 0) {
            ok = true;
            if (st.count > 0u) {
                ok = st.api.roundtrip(dpy) >= 0;
            }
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
