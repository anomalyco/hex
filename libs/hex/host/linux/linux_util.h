#ifndef HEX_LINUX_UTIL_H
#define HEX_LINUX_UTIL_H

#include "hex_host.h"
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

// Bounded C-string helpers (reject embedded NULs).
bool     hx_copy_cstr(const uint8_t *src, uint64_t len, char *dst, size_t dst_cap);
char    *hx_dup_cstr(const uint8_t *src, uint64_t len, size_t max_len);
uint64_t hx_write_utf8(const char *s, uint8_t *out, uint64_t cap);
void     hx_strlcpy(char *dst, const char *src, size_t cap);

// Session & PATH helpers (used by audio_linux.c, hotkey_linux.c, and runtime_linux.c).
bool hx_is_wayland(void);
bool  hx_is_x11(void);
bool  hx_has_cmd(const char *name);
// Opens libX11.so.6 with RTLD_NODELETE and calls XInitThreads() once via pthread_once.
void *hx_x11_open_lib(void);

// Safe subprocess helpers (posix_spawnp, never /bin/sh -c; used by audio_linux.c).
int     hx_spawn_wait(char *const argv[], int timeout_ms);
ssize_t hx_spawn_capture(char *const argv[], char *out, size_t out_cap, int timeout_ms);
bool    hx_spawn_write_stdin(char *const argv[], const uint8_t *data, size_t len, int timeout_ms);

// Process-lifetime state anchor & optional X11/XTest dlopen helpers called by linux_*.blood.
void     hex_mac_linux_anchor_lock(void);
void     hex_mac_linux_anchor_unlock(void);
uint64_t hex_mac_linux_anchor_get(void);
void     hex_mac_linux_anchor_set(uint64_t id);
bool     hx_linux_is_kde_desktop(const char *xdg_desktop, const char *kde_full);
uint64_t hex_mac_linux_kde_active_window(uint8_t *app_out, uint64_t app_cap,
                                         uint8_t *title_out, uint64_t title_cap,
                                         int64_t *meta_out, uint64_t meta_cap);
uint64_t hex_mac_linux_x11_active_window(uint8_t *app_out, uint64_t app_cap,
                                         uint8_t *title_out, uint64_t title_cap,
                                         int64_t *meta_out, uint64_t meta_cap);
uint64_t hex_mac_linux_xtest_chord(uint64_t ctrl, uint64_t shift, uint64_t keysym);
uint64_t hex_mac_linux_portal_paste_available(void);
// Returns 0 = not sent (safe to fall back), 1 = sent, 2 = ambiguous (may have been sent).
uint64_t hex_mac_linux_portal_chord(uint64_t ctrl, uint64_t shift, uint64_t evdev_code, uint64_t keysym);
uint64_t hex_mac_linux_wayland_output_index(const uint8_t *name, uint64_t name_len);
uint64_t hex_mac_linux_dir_replaceable(const uint8_t *path, uint64_t len);
uint64_t hex_mac_linux_relaunch_dir(const uint8_t *install_dir, uint64_t dir_len);

// Pure hotkey helpers exposed for unit tests.
// Matches mac/hotkey_mac.m: emit MiddleDrag (1) once when dx^2 + dy^2 >= 16 while held.
#define HX_MIDDLE_DRAG_DIST_SQ 16

typedef struct {
    int64_t dx;
    int64_t dy;
    int16_t x11_x;
    int16_t x11_y;
    bool    down;
    bool    dragged;
    bool    x11_has_pos;
} HxMiddlePress;

int      hx_evdev_to_ansi_keycode(uint32_t evdev_code);
uint64_t hx_evdev_mod_bit(uint32_t evdev_code);
int      hx_evdev_middle_mouse_phase(int evdev_value);
int      hx_evdev_middle_mouse_event(HxMiddlePress *st, bool enabled, uint16_t type, uint16_t code, int32_t value);
int      hx_x11_middle_mouse_event(HxMiddlePress *st, bool enabled, const uint8_t *data, size_t data_bytes);
bool     hx_evdev_should_warn_perm(size_t opened, size_t seen, size_t perm_denied);
uint64_t hx_hotkey_start_with_fd(int fd);

// Compile-time evdev directory override; pass -DHX_EVDEV_DIR='""' in headless
// unit tests so hotkey probes never open or watch /dev/input/event*.
#ifndef HX_EVDEV_DIR
#define HX_EVDEV_DIR "/dev/input"
#endif

// Lock-free SPSC float ring (used by audio_linux.c and exercised by unit tests).
#define HX_AUDIO_RING_CAP  (1u << 18)
#define HX_AUDIO_RING_MASK (HX_AUDIO_RING_CAP - 1u)

typedef struct {
    float   *buf;
    uint64_t cap;
    _Atomic uint64_t w;
    _Atomic uint64_t r;
    _Atomic uint64_t dropped;
} HxFloatRing;

bool     hx_ring_init(HxFloatRing *ring, uint64_t cap_pow2);
void     hx_ring_free(HxFloatRing *ring);
void     hx_ring_push(HxFloatRing *ring, const float *samples, uint64_t count);
uint64_t hx_ring_drain(HxFloatRing *ring, float *out, uint64_t out_cap);

#endif
