#ifndef HEX_WIN_UTIL_H
#define HEX_WIN_UTIL_H

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif
#ifndef COBJMACROS
#define COBJMACROS
#endif

#include <windows.h>
#include "hex_host.h"
#include <stdatomic.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Message posted to the registered UI-thread wake window (and matching pkg/ui/win).
#define HX_WM_WAKE (WM_APP + 1)

// Window class registered by upstream pkg/ui/win/shell_win.c.
#define HX_BLOOD_UI_CLASS L"BloodUiWindowClass"

// ---- One-shot process hardening (runtime_win.c) ----
// Calls SetDefaultDllDirectories(SYSTEM32 | APPLICATION_DIR) once (idempotent).
void hx_win_init_once(void);

// ---- Bounded UTF-8 / UTF-16 helpers (runtime_win.c; reject embedded NULs) ----
bool     hx_copy_cstr(const uint8_t *src, uint64_t len, char *dst, size_t dst_cap);
char    *hx_dup_cstr(const uint8_t *src, uint64_t len, size_t max_len);
uint64_t hx_write_utf8(const char *s, uint8_t *out, uint64_t cap);
uint64_t hx_write_utf8_n(const char *s, size_t n, uint8_t *out, uint64_t cap);
void     hx_strlcpy(char *dst, const char *src, size_t cap);

// Allocates a NUL-terminated UTF-16 string via malloc (caller frees with free()).
// Rejects embedded NULs and invalid UTF-8 (MB_ERR_INVALID_CHARS). Returns NULL on error.
// When len == 0, returns an allocated L"" (1 wchar_t).
wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len);
// Converts UTF-8 into a caller-supplied wchar_t buffer (always NUL-terminated on true).
bool     hx_utf8_to_wide_buf(const uint8_t *src, uint64_t len, wchar_t *dst, size_t dst_cap);
// Allocates a NUL-terminated UTF-8 string from a NUL-terminated UTF-16 string (caller frees).
char    *hx_wide_to_utf8(const wchar_t *src);
// Converts a NUL-terminated UTF-16 string into out (UTF-8 safe prefix <= cap, no NUL required).
// Returns bytes written.
uint64_t hx_wide_to_utf8_out(const wchar_t *src, uint8_t *out, uint64_t cap);

// Resolves a file inside the app's resources directory (checks <exe_dir>\resources\<rel>,
// <exe_dir>\<rel>, and <cwd>\resources\<rel> for dev runs). Writes NUL-terminated path to dst.
bool hx_win_find_resource(const wchar_t *rel_path, wchar_t *dst, size_t dst_cap);

// ---- UI-thread wake & own-process window lookup (runtime_win.c) ----
// Called from the UI thread (e.g. status_open / status_close with NULL) to register the wake target.
void hx_win_note_ui_thread(HWND wake_hwnd);
void hx_win_clear_wake_hwnd(HWND wake_hwnd);
void hx_win_clear_wake(void);
// Finds a top-level window owned by the current process matching class_name (or NULL for any)
// and exact title (or NULL for any). If exclude_title is non-NULL, skips windows with that title.
HWND hx_win_find_own_hwnd(const wchar_t *class_name, const wchar_t *title, const wchar_t *exclude_title);
// Returns true if the foreground (or given) window belongs to a higher-integrity / elevated process
// than the current process (UIPI barrier).
bool hx_win_is_elevated_hwnd(HWND hwnd);
// Returns true when Windows system (taskbar) uses light theme (SystemUsesLightTheme != 0).
bool hx_win_system_uses_light_theme(void);
// Returns true when Windows apps use dark theme (AppsUseLightTheme == 0).
bool hx_win_apps_use_dark_theme(void);
// Pure predicate: true iff DWM Mica (DWMWA_SYSTEMBACKDROP_TYPE, Windows 11 22H2 / build 22621+)
// is supported and active (composition on, transparency effects on, high contrast off).
bool hx_win_supports_mica(uint32_t major, uint32_t build, bool dwm_enabled,
                          bool transparency_enabled, bool high_contrast);
// Returns 1-based monitor handle matching hex_mac_display_rect / hex_mac_cursor_display_rect.
HMONITOR hx_win_monitor_by_id(uint64_t did, RECT *out_rc);
uint64_t hx_win_monitor_id(HMONITOR mon, RECT *out_rc);

// ---- Lock-free SPSC float ring (runtime_win.c; used by audio_win.c & loopback_win.c) ----
#define HX_AUDIO_RING_CAP  (1u << 18)
#define HX_AUDIO_RING_MASK (HX_AUDIO_RING_CAP - 1u)

typedef struct {
    float           *buf;
    uint64_t         cap;
    _Atomic uint64_t w;
    _Atomic uint64_t r;
    _Atomic uint64_t dropped;
} HxFloatRing;

bool     hx_ring_init(HxFloatRing *ring, uint64_t cap_pow2);
void     hx_ring_free(HxFloatRing *ring);
void     hx_ring_reset(HxFloatRing *ring);
void     hx_ring_push(HxFloatRing *ring, const float *samples, uint64_t count);
uint64_t hx_ring_drain(HxFloatRing *ring, float *out, uint64_t out_cap);
uint64_t hx_ring_avail(const HxFloatRing *ring);

// ---- Internal C11 leaf shims called from win_*.blood (covered by "hex_mac_*") ----
// Primary WinState anchor (win_util.blood)
void     hex_mac_win_anchor_lock(void);
void     hex_mac_win_anchor_unlock(void);
uint64_t hex_mac_win_anchor_get(void);
void     hex_mac_win_anchor_set(uint64_t id);

// Dedicated WinDlState anchor (win_net.blood, independent of WinState)
void     hex_mac_win_dl_anchor_lock(void);
void     hex_mac_win_dl_anchor_unlock(void);
uint64_t hex_mac_win_dl_anchor_get(void);
void     hex_mac_win_dl_anchor_set(uint64_t id);

// Runtime / shell / file helpers (runtime_win.c)
uint64_t hex_mac_win_self_exe(uint8_t *out, uint64_t cap);
uint64_t hex_mac_win_exe_version(uint8_t *out, uint64_t cap);
// Writes "<exe_name_or_id>\t<display_name>" or separate buffers; meta_out[0]=pid, meta_out[1]=hwnd,
// meta_out[2]=is_elevated(0|1), meta_out[3]=is_shell_desktop(0|1). Returns 1 on success, 0 if none.
uint64_t hex_mac_win_frontmost(uint8_t *id_out, uint64_t id_cap,
                               uint8_t *name_out, uint64_t name_cap,
                               uint8_t *title_out, uint64_t title_cap,
                               int64_t *meta_out, uint64_t meta_cap);
uint64_t hex_mac_win_activate_app(const uint8_t *id, uint64_t id_len);
uint64_t hex_mac_win_trash_path(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_win_reveal_path(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_win_chmod_private(const uint8_t *path, uint64_t path_len);
// mode: 0=open file, 1=open dir, 2=save file. exts_csv: comma-separated extensions (e.g. "wav,mp3").
// Returns UTF-8 byte length written to out (0 if cancelled/error).
uint64_t hex_mac_win_file_dialog(uint64_t mode,
                                 const uint8_t *title, uint64_t title_len,
                                 const uint8_t *def_name, uint64_t def_name_len,
                                 const uint8_t *exts_csv, uint64_t exts_len,
                                 uint8_t *out, uint64_t out_cap);
// Displays a modal error MessageBoxW on interactive window stations (returns 0 if suppressed/headless).
uint64_t hex_mac_win_show_error_dialog(const uint8_t *title, uint64_t title_len,
                                       const uint8_t *body, uint64_t body_len);
// Spawns a detached relaunch (CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW, never DETACHED_PROCESS).
uint64_t hex_mac_win_relaunch(const uint8_t *exe_path, uint64_t exe_len,
                              const uint8_t *args, uint64_t args_len);
// Exclusive non-blocking byte-0 LockFileEx compatible with Rust Hex (fs2/fs4).
// Returns opaque handle (>0) when locked, 0 when contended (ERROR_LOCK_VIOLATION), UINT64_MAX on error.
uint64_t hex_mac_win_lock_try(const uint8_t *path, uint64_t path_len);
void     hex_mac_win_lock_release(uint64_t handle);
// Atomic replace with bounded retry on ERROR_ACCESS_DENIED (5) / ERROR_SHARING_VIOLATION (32).
// If set_aside_on_busy != 0, renames a locked/mmap'd dst to "<dst>.<ns>.set-aside" before moving src.
uint64_t hex_mac_win_replace_file(const uint8_t *src, uint64_t src_len,
                                  const uint8_t *dst, uint64_t dst_len,
                                  uint64_t set_aside_on_busy);
// Returns 1 if path is a reparse point (symlink/junction), 0 otherwise.
uint64_t hex_mac_win_is_reparse(const uint8_t *path, uint64_t path_len);
// Returns 1 if client-area animations are disabled (reduce motion), 0 otherwise.
uint64_t hex_mac_win_reduce_motion(void);
uint64_t hex_mac_win_dir_replaceable(const uint8_t *path, uint64_t len);
uint64_t hex_mac_win_relaunch_dir(const uint8_t *install_dir, uint64_t dir_len);

// ---- Clipboard & SendInput leaf shims (paste_win.c, called from win_paste.blood) ----
uint64_t hex_mac_win_pb_is_secret(void);
uint64_t hex_mac_win_pb_read_text(uint8_t *out, uint64_t out_cap);
// transient != 0 adds ExcludeClipboardContentFromMonitorProcessing,
// CanIncludeInClipboardHistory=0, and CanUploadToCloudClipboard=0.
// On success writes new GetClipboardSequenceNumber() to out_seq[0] (if seq_cap >= 1) and returns 1.
uint64_t hex_mac_win_pb_write_text(const uint8_t *utf8, uint64_t len, uint64_t transient,
                                   uint64_t *out_seq, uint64_t seq_cap);
uint64_t hex_mac_win_pb_write_file(const uint8_t *path, uint64_t len);
// Snapshots all safe clipboard formats (<=16 MiB). Returns handle (>0) even for an empty clipboard
// (so restore clears transient text back to empty); returns 0 on secret/delayed-render/oversized/error.
uint64_t hex_mac_win_pb_snap_capture(void);
// Consumes handle. If expected_seq != 0 and GetClipboardSequenceNumber() != expected_seq, drops
// without modifying clipboard and returns 0. Marks restored payload excluded from Win+V history
// duplication. Returns 1 if restored, 0 otherwise.
uint64_t hex_mac_win_pb_snap_restore(uint64_t handle, uint64_t expected_seq);
uint64_t hex_mac_win_pb_snap_drop(uint64_t handle);
// Injects layout-aware key chord via SendInput (dwExtraInfo = HEX_SYNTHETIC_EVENT_TAG, wScan filled
// via MapVirtualKeyExW on foreground HKL).
// kind: 0 = paste (Ctrl+V, or Ctrl+Shift+V when shift != 0), 1 = undo (Ctrl+Z), 2 = Return (VK_RETURN).
// Returns 1 on success, 0 on failure (including UIPI-elevated foreground or shell desktop target).
uint64_t hex_mac_win_send_chord(uint64_t kind, uint64_t shift);

// ---- Pure hotkey helpers exposed for unit tests (hotkey_win.c) ----
#define HX_MIDDLE_DRAG_DIST_SQ 16
int      hx_vk_to_ansi_keycode(uint32_t vk);
uint64_t hx_vk_mod_bit(uint32_t vk);
bool     hx_win_is_altgr_fake_lctrl(uint32_t vk, uint32_t scan_code);
bool     hx_win_bare_mod_matches(uint64_t spec, uint64_t mods);
bool     hx_win_swallow_chord_matches(uint64_t slot, int kvk, uint64_t mods);

// ---- Shared secure-input query (uia_win.c / hotkey_win.c) ----
// Returns 1 when UIA last observed a focused password/protected field, 0 otherwise.
uint64_t hx_win_uia_is_password_focused(void);

#endif