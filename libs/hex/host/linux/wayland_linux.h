// Shared libwayland-client.so.0 dlopen ABI and bounded poll()-based roundtrip
// used by wayland_linux.c and kde_linux.c.
// Zero compile-time wayland-client.h requirement and zero hard link dependency.
#ifndef HEX_LINUX_WAYLAND_H
#define HEX_LINUX_WAYLAND_H

#include <stdbool.h>
#include <stdint.h>

#define HX_WL_DISPLAY_SYNC         0u
#define HX_WL_DISPLAY_GET_REGISTRY 1u
#define HX_WL_REGISTRY_BIND        0u
#define HX_WL_MARSHAL_FLAG_DESTROY (1u << 0)

typedef struct {
    void       *(*connect)(const char *name);
    void        (*disconnect)(void *display);
    int         (*get_fd)(void *display);
    int         (*flush)(void *display);
    int         (*prepare_read)(void *display);
    void        (*cancel_read)(void *display);
    int         (*read_events)(void *display);
    int         (*dispatch_pending)(void *display);
    void       *(*marshal_flags)(void *proxy, uint32_t opcode,
                                 const void *interface, uint32_t version,
                                 uint32_t flags, ...);
    uint32_t    (*get_version)(void *proxy);
    int         (*add_listener)(void *proxy, void (**impl)(void), void *data);
    void        (*proxy_destroy)(void *proxy);
    const void *registry_iface;
    const void *callback_iface;
    const void *output_iface;
} HxWlApi;

typedef struct {
    void (*global)(void *data, void *registry, uint32_t name,
                   const char *interface, uint32_t version);
    void (*global_remove)(void *data, void *registry, uint32_t name);
} HxWlRegistryListener;

// Opens libwayland-client.so.0 (RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE) and binds
// all HxWlApi symbols. Returns the dlopen handle (caller must dlclose), or NULL.
void    *hx_wl_open(HxWlApi *api);
uint64_t hx_wl_mono_ns(void);
// Bounded poll()-based wl_display_sync roundtrip; returns false on timeout or I/O error.
bool     hx_wl_roundtrip_until(const HxWlApi *api, void *dpy, uint64_t deadline_ns);

#endif
