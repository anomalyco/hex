// Internal contract between hotkey_linux.c and the X11 backend in hotkey_x11_linux.c.
#ifndef HEX_LINUX_HOTKEY_H
#define HEX_LINUX_HOTKEY_H

#include "linux_util.h"
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>

typedef struct {
    void                 *ctx;
    int                   stop_fd;
    atomic_bool          *stop;
    atomic_bool          *active_tap;
    atomic_bool          *middle_mouse_enabled;
    atomic_uint_fast64_t *live_mods;
    HxMiddlePress        *middle;
    void (*signal_ready)(void *ctx, bool active);
    void (*on_key)(void *ctx, uint32_t evdev_code, int value);
    void (*push_event)(void *ctx, uint64_t kind, uint64_t kc, uint64_t mods);
} HxHotkeyX11Sink;

// Runs X11 XRecord (or 10 ms XQueryKeymap fallback) until *sink->stop or stop_fd fires.
// Returns true if an X11 backend attached and ran, false if unavailable.
int  hx_middle_check_drag(HxMiddlePress *st);
bool hx_hotkey_run_x11(const HxHotkeyX11Sink *sink);

#endif
