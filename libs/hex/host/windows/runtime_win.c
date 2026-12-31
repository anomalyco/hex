// Windows C11 runtime foundation for libs/hex/host:
// - One-shot DLL search hardening (SetDefaultDllDirectories)
// - Bounded UTF-8 / UTF-16 helpers and resource-path lookup
// - Process-lifetime std.hot anchor locks/slots (WinState and WinDlState)
// - UI-thread wake (matching pkg/ui/win/shell_win.c), own-window lookup, UIPI & theme checks
// - 1-based monitor lookup and hex_mac_{cursor_,}display_rect
// - Lock-free SPSC float ring (HxFloatRing)
// - Clocks, local timezone offset, and high-resolution sleep
//
// Shell, foreground-app, ACL, file-dialog, lock, replace, and relaunch leaf shims live in
// runtime_shell_win.c so both files stay well under the 800-line CI budget.
#include "win_util.h"
#include <dwmapi.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#ifndef CREATE_WAITABLE_TIMER_HIGH_RESOLUTION
#define CREATE_WAITABLE_TIMER_HIGH_RESOLUTION 0x00000002u
#endif

#define HX_WIN_EPOCH_DIFF_100NS 116444736000000000uLL
#define HX_WIN_EPOCH_DIFF_SECS  11644473600LL
#define HX_WIN_MAX_EPOCH_SECS   910692730085LL
#define HX_WIN_MAX_PATH_W       32768u

// ---- One-shot process hardening ----

static INIT_ONCE g_init_once = INIT_ONCE_STATIC_INIT;

static BOOL CALLBACK init_once_cb(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once; (void)param; (void)ctx;
    (void)SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_APPLICATION_DIR);
    // When relaunched after an in-app update, wait briefly for the exiting instance
    // to release its DB, control socket, hotkeys, and renamed-aside .hex-old-* binaries.
    wchar_t pid_buf[32] = { 0 };
    DWORD pn = GetEnvironmentVariableW(L"HEX_RELAUNCH_WAIT_PID", pid_buf, 32u);
    if (pn > 0 && pn < 32u) {
        (void)SetEnvironmentVariableW(L"HEX_RELAUNCH_WAIT_PID", NULL);
        wchar_t *end = NULL;
        unsigned long pid = wcstoul(pid_buf, &end, 10);
        if (end && *end == L'\0' && pid > 0 && pid != (unsigned long)GetCurrentProcessId()) {
            HANDLE hp = OpenProcess(SYNCHRONIZE, FALSE, (DWORD)pid);
            if (hp) {
                (void)WaitForSingleObject(hp, 15000u);
                CloseHandle(hp);
            }
        }
    }
    return TRUE;
}

void hx_win_init_once(void) {
    (void)InitOnceExecuteOnce(&g_init_once, init_once_cb, NULL, NULL);
}

// ---- Bounded UTF-8 / UTF-16 helpers ----

void hx_strlcpy(char *dst, const char *src, size_t cap) {
    if (!dst || cap == 0) return;
    if (!src) { dst[0] = '\0'; return; }
    size_t n = strnlen(src, cap - 1u);
    if (n > 0) memcpy(dst, src, n);
    dst[n] = '\0';
}

bool hx_copy_cstr(const uint8_t *src, uint64_t len, char *dst, size_t dst_cap) {
    if (!src || !dst || dst_cap == 0 || len == 0 || len >= (uint64_t)dst_cap) return false;
    if (memchr(src, '\0', (size_t)len) != NULL) return false;
    memcpy(dst, src, (size_t)len);
    dst[len] = '\0';
    return true;
}

char *hx_dup_cstr(const uint8_t *src, uint64_t len, size_t max_len) {
    if (!src || len == 0 || len > (uint64_t)max_len || len >= (uint64_t)SIZE_MAX) return NULL;
    if (memchr(src, '\0', (size_t)len) != NULL) return NULL;
    char *s = (char *)malloc((size_t)len + 1u);
    if (!s) return NULL;
    memcpy(s, src, (size_t)len);
    s[len] = '\0';
    return s;
}

uint64_t hx_write_utf8_n(const char *s, size_t n, uint8_t *out, uint64_t cap) {
    if (!s || n == 0 || !out || cap == 0) return 0;
    uint64_t take = hex_utf8_safe_prefix(s, (uint64_t)n, cap);
    if (take > 0) memcpy(out, s, (size_t)take);
    return take;
}

uint64_t hx_write_utf8(const char *s, uint8_t *out, uint64_t cap) {
    if (!s || !out || cap == 0) return 0;
    return hx_write_utf8_n(s, strlen(s), out, cap);
}

wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) {
        wchar_t *empty = (wchar_t *)malloc(sizeof(wchar_t));
        if (empty) empty[0] = L'\0';
        return empty;
    }
    if (!src || len > (uint64_t)INT_MAX) return NULL;
    if (memchr(src, '\0', (size_t)len) != NULL) return NULL;
    int need = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (need <= 0) return NULL;
    wchar_t *out = (wchar_t *)malloc(((size_t)need + 1u) * sizeof(wchar_t));
    if (!out) return NULL;
    int got = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, out, need);
    if (got != need) { free(out); return NULL; }
    out[got] = L'\0';
    return out;
}

bool hx_utf8_to_wide_buf(const uint8_t *src, uint64_t len, wchar_t *dst, size_t dst_cap) {
    if (!dst || dst_cap == 0) return false;
    dst[0] = L'\0';
    if (len == 0) return true;
    if (!src || len > (uint64_t)INT_MAX || dst_cap < 2u) return false;
    if (memchr(src, '\0', (size_t)len) != NULL) return false;
    int max_w = (dst_cap - 1u) > (size_t)INT_MAX ? INT_MAX : (int)(dst_cap - 1u);
    int got = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, dst, max_w);
    if (got <= 0) { dst[0] = L'\0'; return false; }
    dst[got] = L'\0';
    return true;
}

char *hx_wide_to_utf8(const wchar_t *src) {
    if (!src) return NULL;
    if (src[0] == L'\0') {
        char *empty = (char *)malloc(1u);
        if (empty) empty[0] = '\0';
        return empty;
    }
    int need = WideCharToMultiByte(CP_UTF8, 0, src, -1, NULL, 0, NULL, NULL);
    if (need <= 0) return NULL;
    char *out = (char *)malloc((size_t)need);
    if (!out) return NULL;
    int got = WideCharToMultiByte(CP_UTF8, 0, src, -1, out, need, NULL, NULL);
    if (got <= 0) { free(out); return NULL; }
    out[got - 1] = '\0';
    return out;
}

uint64_t hx_wide_to_utf8_out(const wchar_t *src, uint8_t *out, uint64_t cap) {
    if (!src || src[0] == L'\0' || !out || cap == 0) return 0;
    char stack[1024];
    int got = WideCharToMultiByte(CP_UTF8, 0, src, -1, stack, (int)sizeof(stack), NULL, NULL);
    if (got > 0) return hx_write_utf8_n(stack, (size_t)(got - 1), out, cap);
    char *heap = hx_wide_to_utf8(src);
    if (!heap) return 0;
    uint64_t n = hx_write_utf8(heap, out, cap);
    free(heap);
    return n;
}

// ---- Resource lookup ----

static bool try_join_existing(const wchar_t *dir, size_t dir_len, const wchar_t *mid,
                              const wchar_t *rel, wchar_t *dst, size_t dst_cap) {
    while (dir_len > 0 && (dir[dir_len - 1u] == L'\\' || dir[dir_len - 1u] == L'/')) dir_len--;
    if (dir_len == 0) return false;
    size_t mid_len = mid ? wcslen(mid) : 0u;
    size_t rel_len = wcslen(rel);
    size_t total = dir_len + 1u + (mid_len > 0 ? mid_len + 1u : 0u) + rel_len;
    if (total + 1u > dst_cap) return false;
    size_t pos = 0;
    memcpy(dst + pos, dir, dir_len * sizeof(wchar_t));
    pos += dir_len;
    dst[pos++] = L'\\';
    if (mid_len > 0) {
        memcpy(dst + pos, mid, mid_len * sizeof(wchar_t));
        pos += mid_len;
        dst[pos++] = L'\\';
    }
    memcpy(dst + pos, rel, rel_len * sizeof(wchar_t));
    pos += rel_len;
    dst[pos] = L'\0';
    return GetFileAttributesW(dst) != INVALID_FILE_ATTRIBUTES;
}

static wchar_t *get_self_exe_wide(void) {
    DWORD cap = 512u;
    while (cap <= HX_WIN_MAX_PATH_W) {
        wchar_t *buf = (wchar_t *)malloc((size_t)cap * sizeof(wchar_t));
        if (!buf) return NULL;
        DWORD n = GetModuleFileNameW(NULL, buf, cap);
        if (n == 0) { free(buf); return NULL; }
        if (n < cap) { buf[n] = L'\0'; return buf; }
        free(buf);
        cap *= 2u;
    }
    return NULL;
}

bool hx_win_find_resource(const wchar_t *rel_path, wchar_t *dst, size_t dst_cap) {
    if (!dst || dst_cap == 0) return false;
    dst[0] = L'\0';
    if (!rel_path || rel_path[0] == L'\0') return false;
    while (rel_path[0] == L'\\' || rel_path[0] == L'/') rel_path++;
    if (rel_path[0] == L'\0') return false;

    wchar_t *exe = get_self_exe_wide();
    if (exe) {
        size_t elen = wcslen(exe);
        while (elen > 0 && exe[elen - 1u] != L'\\' && exe[elen - 1u] != L'/') elen--;
        if (elen > 0) {
            if (try_join_existing(exe, elen, L"resources", rel_path, dst, dst_cap) ||
                try_join_existing(exe, elen, NULL, rel_path, dst, dst_cap)) {
                free(exe);
                return true;
            }
        }
        free(exe);
    }

    DWORD cwd_need = GetCurrentDirectoryW(0, NULL);
    if (cwd_need > 0 && cwd_need <= HX_WIN_MAX_PATH_W) {
        wchar_t *cwd = (wchar_t *)malloc((size_t)cwd_need * sizeof(wchar_t));
        if (cwd) {
            DWORD cwd_len = GetCurrentDirectoryW(cwd_need, cwd);
            bool ok = cwd_len > 0 && cwd_len < cwd_need &&
                      try_join_existing(cwd, (size_t)cwd_len, L"resources", rel_path, dst, dst_cap);
            free(cwd);
            if (ok) return true;
        }
    }
    dst[0] = L'\0';
    return false;
}

uint64_t hex_mac_win_self_exe(uint8_t *out, uint64_t cap) {
    hx_win_init_once();
    if (!out || cap == 0) return 0;
    wchar_t *wexe = get_self_exe_wide();
    if (!wexe) return 0;
    char *u8 = hx_wide_to_utf8(wexe);
    free(wexe);
    if (!u8) return 0;
    size_t len = strlen(u8);
    if (len == 0 || (uint64_t)len > cap) { free(u8); return 0; }
    memcpy(out, u8, len);
    free(u8);
    return (uint64_t)len;
}

uint64_t hex_mac_win_reduce_motion(void) {
    BOOL anim = TRUE;
    if (!SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &anim, 0)) return 0u;
    return anim ? 0u : 1u;
}

// ---- Process-lifetime std.hot anchor slots ----

static SRWLOCK          g_anchor_mu = SRWLOCK_INIT;
static _Atomic uint64_t g_anchor_id = 0;
static SRWLOCK          g_dl_anchor_mu = SRWLOCK_INIT;
static _Atomic uint64_t g_dl_anchor_id = 0;

void hex_mac_win_anchor_lock(void) { AcquireSRWLockExclusive(&g_anchor_mu); }
void hex_mac_win_anchor_unlock(void) { ReleaseSRWLockExclusive(&g_anchor_mu); }
uint64_t hex_mac_win_anchor_get(void) { return atomic_load_explicit(&g_anchor_id, memory_order_acquire); }
void hex_mac_win_anchor_set(uint64_t id) { atomic_store_explicit(&g_anchor_id, id, memory_order_release); }

void hex_mac_win_dl_anchor_lock(void) { AcquireSRWLockExclusive(&g_dl_anchor_mu); }
void hex_mac_win_dl_anchor_unlock(void) { ReleaseSRWLockExclusive(&g_dl_anchor_mu); }
uint64_t hex_mac_win_dl_anchor_get(void) { return atomic_load_explicit(&g_dl_anchor_id, memory_order_acquire); }
void hex_mac_win_dl_anchor_set(uint64_t id) { atomic_store_explicit(&g_dl_anchor_id, id, memory_order_release); }

// ---- UI-thread wake & own-process window lookup ----

static _Atomic uintptr_t g_wake_hwnd = 0;
static _Atomic uint32_t  g_ui_tid = 0;
static _Atomic bool      g_wake_pending = false;

void hx_win_note_ui_thread(HWND wake_hwnd) {
    hx_win_init_once();
    atomic_store_explicit(&g_ui_tid, (uint32_t)GetCurrentThreadId(), memory_order_release);
    atomic_store_explicit(&g_wake_hwnd, (uintptr_t)wake_hwnd, memory_order_release);
    atomic_store_explicit(&g_wake_pending, false, memory_order_release);
}

void hx_win_clear_wake_hwnd(HWND wake_hwnd) {
    if (!wake_hwnd) {
        atomic_store_explicit(&g_wake_hwnd, 0, memory_order_release);
        atomic_store_explicit(&g_wake_pending, false, memory_order_release);
        return;
    }
    uintptr_t expected = (uintptr_t)wake_hwnd;
    if (atomic_compare_exchange_strong_explicit(&g_wake_hwnd, &expected, 0,
                                                memory_order_acq_rel, memory_order_acquire)) {
        atomic_store_explicit(&g_wake_pending, false, memory_order_release);
    }
}

void hx_win_clear_wake(void) {
    atomic_store_explicit(&g_wake_pending, false, memory_order_release);
}

typedef struct {
    DWORD          self_pid;
    DWORD          self_tid;
    const wchar_t *class_name;
    const wchar_t *title;
    const wchar_t *exclude_title;
    HWND           found;
} FindOwnCtx;

static BOOL CALLBACK find_own_cb(HWND hwnd, LPARAM lp) {
    FindOwnCtx *ctx = (FindOwnCtx *)lp;
    DWORD pid = 0;
    DWORD tid = GetWindowThreadProcessId(hwnd, &pid);
    if (pid != ctx->self_pid) return TRUE;
    if (ctx->class_name) {
        wchar_t cls[256];
        int cn = GetClassNameW(hwnd, cls, (int)(sizeof(cls) / sizeof(cls[0])));
        if (cn <= 0 || wcscmp(cls, ctx->class_name) != 0) return TRUE;
    }
    if (ctx->title || ctx->exclude_title) {
        wchar_t buf[512];
        buf[0] = L'\0';
        if (tid == ctx->self_tid) {
            (void)GetWindowTextW(hwnd, buf, (int)(sizeof(buf) / sizeof(buf[0])));
        } else {
            DWORD_PTR res = 0;
            if (!SendMessageTimeoutW(hwnd, WM_GETTEXT, (WPARAM)(sizeof(buf) / sizeof(buf[0])),
                                     (LPARAM)buf, SMTO_ABORTIFHUNG | SMTO_BLOCK, 50u, &res)) {
                return TRUE;
            }
            buf[(sizeof(buf) / sizeof(buf[0])) - 1u] = L'\0';
        }
        if (ctx->exclude_title && wcscmp(buf, ctx->exclude_title) == 0) return TRUE;
        if (ctx->title && wcscmp(buf, ctx->title) != 0) return TRUE;
    }
    ctx->found = hwnd;
    return FALSE;
}

HWND hx_win_find_own_hwnd(const wchar_t *class_name, const wchar_t *title, const wchar_t *exclude_title) {
    FindOwnCtx ctx = { GetCurrentProcessId(), GetCurrentThreadId(), class_name, title, exclude_title, NULL };
    (void)EnumWindows(find_own_cb, (LPARAM)&ctx);
    return ctx.found;
}

// Weakly linked against pkg/ui/win/shell_win.c so standalone C11 and hex.host-only tests link cleanly.
extern void blood_win_wake_ui(void);
void hx_blood_win_wake_ui_fallback(void) {}
#pragma comment(linker, "/alternatename:blood_win_wake_ui=hx_blood_win_wake_ui_fallback")

void hex_mac_wake_ui(void) {
    // Signal pkg/ui's global wake event first so both headless WaitForMultipleObjects and
    // windowed MsgWaitForMultipleObjectsEx wake race-free, then keep the HWND/thread wake below.
    blood_win_wake_ui();
    // Coalesce only while a registered wake_hwnd (whose WndProc calls hx_win_clear_wake())
    // is alive; fallback paths never touch g_wake_pending so a pending bit cannot go stale.
    HWND hwnd = (HWND)atomic_load_explicit(&g_wake_hwnd, memory_order_acquire);
    if (hwnd) {
        if (!IsWindow(hwnd)) {
            hx_win_clear_wake_hwnd(hwnd);
        } else {
            if (atomic_exchange_explicit(&g_wake_pending, true, memory_order_acq_rel)) return;
            HWND cur = (HWND)atomic_load_explicit(&g_wake_hwnd, memory_order_acquire);
            if (cur && PostMessageW(cur, HX_WM_WAKE, 0, 0)) return;
            atomic_store_explicit(&g_wake_pending, false, memory_order_release);
        }
    }
    HWND ui_hwnd = hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, NULL, NULL);
    if (ui_hwnd && PostMessageW(ui_hwnd, HX_WM_WAKE, 0, 0)) return;
    DWORD tid = (DWORD)atomic_load_explicit(&g_ui_tid, memory_order_acquire);
    if (tid != 0) (void)PostThreadMessageW(tid, WM_NULL, 0, 0);
}

// ---- UIPI elevation check & Windows theme ----

typedef struct {
    bool  has_il;
    DWORD il;
    bool  has_elev;
    bool  elev;
} TokenLevel;

static TokenLevel query_token_level(HANDLE proc) {
    TokenLevel out = { false, SECURITY_MANDATORY_MEDIUM_RID, false, false };
    HANDLE tok = NULL;
    if (!OpenProcessToken(proc, TOKEN_QUERY, &tok)) return out;
    _Alignas(TOKEN_MANDATORY_LABEL) BYTE buf[SECURITY_MAX_SID_SIZE + sizeof(TOKEN_MANDATORY_LABEL) + 16];
    DWORD need = 0;
    if (GetTokenInformation(tok, TokenIntegrityLevel, buf, (DWORD)sizeof(buf), &need)) {
        const TOKEN_MANDATORY_LABEL *tml = (const TOKEN_MANDATORY_LABEL *)buf;
        if (tml->Label.Sid && IsValidSid(tml->Label.Sid)) {
            UCHAR cnt = *GetSidSubAuthorityCount(tml->Label.Sid);
            if (cnt > 0) {
                out.il = *GetSidSubAuthority(tml->Label.Sid, (DWORD)(cnt - 1u));
                out.has_il = true;
            }
        }
    }
    TOKEN_ELEVATION elev = { 0 };
    if (GetTokenInformation(tok, TokenElevation, &elev, (DWORD)sizeof(elev), &need)) {
        out.elev = elev.TokenIsElevated != 0;
        out.has_elev = true;
    }
    CloseHandle(tok);
    return out;
}

// Returns true only when both tokens are readable and the target is confirmed higher
// integrity (or elevated while we are not). Refused/unreadable handles (including
// ERROR_ACCESS_DENIED) return false so anti-cheat handle stripping on non-elevated
// raw-input games never suppresses hotkey hook re-arming; SendInput's return count
// remains the fallback UIPI check for paste.
bool hx_win_is_elevated_hwnd(HWND hwnd) {
    if (!hwnd) return false;
    DWORD pid = 0;
    (void)GetWindowThreadProcessId(hwnd, &pid);
    if (pid == 0 || pid == GetCurrentProcessId()) return false;
    HANDLE proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!proc) return false;
    TokenLevel target = query_token_level(proc);
    CloseHandle(proc);
    if (!target.has_il && !target.has_elev) return false;
    TokenLevel self = query_token_level(GetCurrentProcess());
    if (target.has_il && self.has_il) {
        if (target.il > self.il) return true;
        if (target.il < self.il) return false;
    }
    return target.has_elev && self.has_elev && target.elev && !self.elev;
}

static bool read_personalize_dword(const wchar_t *name, DWORD *out_val) {
    DWORD val = 0;
    DWORD sz = (DWORD)sizeof(val);
    const wchar_t *key = L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    LSTATUS st = RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, NULL, &val, &sz);
    if (st != ERROR_SUCCESS) return false;
    *out_val = val;
    return true;
}

bool hx_win_system_uses_light_theme(void) {
    DWORD val = 0;
    if (!read_personalize_dword(L"SystemUsesLightTheme", &val)) return false;
    return val != 0;
}

bool hx_win_apps_use_dark_theme(void) {
    DWORD val = 0;
    if (!read_personalize_dword(L"AppsUseLightTheme", &val)) return true;
    return val == 0;
}

bool hx_win_supports_mica(uint32_t major, uint32_t build, bool dwm_enabled,
                          bool transparency_enabled, bool high_contrast) {
    bool os_ok = (major > 10u) || (major == 10u && build >= 22621u);
    return os_ok && dwm_enabled && transparency_enabled && !high_contrast;
}

uint64_t hex_mac_system_reduce_motion(void) {
    return hex_mac_win_reduce_motion();
}

uint64_t hex_mac_system_has_backdrop(void) {
    typedef LONG (WINAPI *HxRtlGetVersionFn)(OSVERSIONINFOW *);
    HMODULE nt = GetModuleHandleW(L"ntdll.dll");
    if (!nt) return 0u;
    FARPROC proc = GetProcAddress(nt, "RtlGetVersion");
    if (!proc) return 0u;
    HxRtlGetVersionFn rtl_get_version = NULL;
    memcpy(&rtl_get_version, &proc, sizeof(rtl_get_version));
    OSVERSIONINFOW vi;
    memset(&vi, 0, sizeof(vi));
    vi.dwOSVersionInfoSize = (DWORD)sizeof(vi);
    if (rtl_get_version(&vi) != 0) return 0u;

    BOOL dwm_on = FALSE;
    bool dwm_enabled = SUCCEEDED(DwmIsCompositionEnabled(&dwm_on)) && dwm_on != FALSE;

    DWORD trans_val = 1;
    bool transparency_enabled =
        !read_personalize_dword(L"EnableTransparency", &trans_val) || trans_val != 0;

    HIGHCONTRASTW hc;
    memset(&hc, 0, sizeof(hc));
    hc.cbSize = (UINT)sizeof(hc);
    bool high_contrast =
        !SystemParametersInfoW(SPI_GETHIGHCONTRAST, (UINT)sizeof(hc), &hc, 0) ||
        (hc.dwFlags & HCF_HIGHCONTRASTON) != 0u;

    return hx_win_supports_mica((uint32_t)vi.dwMajorVersion, (uint32_t)vi.dwBuildNumber,
                                dwm_enabled, transparency_enabled, high_contrast) ? 1u : 0u;
}

// ---- 1-based monitor enumeration & display rects ----

typedef struct {
    uint64_t want_id;
    HMONITOR want_mon;
    uint64_t idx;
    uint64_t found_id;
    HMONITOR found_mon;
    RECT     found_rc;
} MonEnumCtx;

static BOOL CALLBACK mon_enum_cb(HMONITOR mon, HDC hdc, LPRECT lprc, LPARAM lp) {
    (void)hdc;
    MonEnumCtx *ctx = (MonEnumCtx *)lp;
    ctx->idx++;
    bool hit = (ctx->want_id != 0 && ctx->idx == ctx->want_id) ||
               (ctx->want_mon != NULL && mon == ctx->want_mon);
    if (!hit) return TRUE;
    MONITORINFO mi;
    memset(&mi, 0, sizeof(mi));
    mi.cbSize = (DWORD)sizeof(mi);
    if (GetMonitorInfoW(mon, &mi)) {
        ctx->found_rc = mi.rcMonitor;
    } else if (lprc) {
        ctx->found_rc = *lprc;
    }
    ctx->found_id = ctx->idx;
    ctx->found_mon = mon;
    return FALSE;
}

HMONITOR hx_win_monitor_by_id(uint64_t did, RECT *out_rc) {
    if (did == 0 || did > (uint64_t)UINT32_MAX) return NULL;
    MonEnumCtx ctx = { .want_id = did };
    (void)EnumDisplayMonitors(NULL, NULL, mon_enum_cb, (LPARAM)&ctx);
    if (ctx.found_mon && out_rc) *out_rc = ctx.found_rc;
    return ctx.found_mon;
}

uint64_t hx_win_monitor_id(HMONITOR mon, RECT *out_rc) {
    if (!mon) return 0;
    MonEnumCtx ctx = { .want_mon = mon };
    (void)EnumDisplayMonitors(NULL, NULL, mon_enum_cb, (LPARAM)&ctx);
    if (ctx.found_id != 0 && out_rc) *out_rc = ctx.found_rc;
    return ctx.found_id;
}

uint64_t hex_mac_cursor_display_rect(uint64_t *out_did, uint64_t did_cap, double *out_xywh, uint64_t rect_cap) {
    if (!out_did || did_cap < 1u || !out_xywh || rect_cap < 4u) return 0u;
    POINT pt = { 0, 0 };
    if (!GetCursorPos(&pt)) { pt.x = 0; pt.y = 0; }
    HMONITOR mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
    if (!mon) return 0u;
    RECT rc = { 0, 0, 0, 0 };
    uint64_t did = hx_win_monitor_id(mon, &rc);
    if (did == 0 || did > (uint64_t)UINT32_MAX || rc.right <= rc.left || rc.bottom <= rc.top) return 0u;
    out_did[0] = did;
    out_xywh[0] = (double)rc.left;
    out_xywh[1] = (double)rc.top;
    out_xywh[2] = (double)(rc.right - rc.left);
    out_xywh[3] = (double)(rc.bottom - rc.top);
    return 1u;
}

uint64_t hex_mac_display_rect(uint64_t did, double *out_xywh, uint64_t rect_cap) {
    if (did == 0 || did > (uint64_t)UINT32_MAX || !out_xywh || rect_cap < 4u) return 0u;
    RECT rc = { 0, 0, 0, 0 };
    HMONITOR mon = hx_win_monitor_by_id(did, &rc);
    if (!mon || rc.right <= rc.left || rc.bottom <= rc.top) return 0u;
    out_xywh[0] = (double)rc.left;
    out_xywh[1] = (double)rc.top;
    out_xywh[2] = (double)(rc.right - rc.left);
    out_xywh[3] = (double)(rc.bottom - rc.top);
    return 1u;
}

// ---- Lock-free SPSC float ring ----

bool hx_ring_init(HxFloatRing *ring, uint64_t cap_pow2) {
    if (!ring || cap_pow2 < 2u || (cap_pow2 & (cap_pow2 - 1u)) != 0) return false;
    if (cap_pow2 > (uint64_t)(SIZE_MAX / sizeof(float))) return false;
    float *buf = (float *)calloc((size_t)cap_pow2, sizeof(float));
    if (!buf) return false;
    ring->buf = buf;
    ring->cap = cap_pow2;
    atomic_init(&ring->w, 0);
    atomic_init(&ring->r, 0);
    atomic_init(&ring->dropped, 0);
    return true;
}

void hx_ring_free(HxFloatRing *ring) {
    if (!ring) return;
    free(ring->buf);
    ring->buf = NULL;
    ring->cap = 0;
    atomic_store_explicit(&ring->w, 0, memory_order_relaxed);
    atomic_store_explicit(&ring->r, 0, memory_order_relaxed);
    atomic_store_explicit(&ring->dropped, 0, memory_order_relaxed);
}

void hx_ring_reset(HxFloatRing *ring) {
    if (!ring) return;
    atomic_store_explicit(&ring->r, 0, memory_order_release);
    atomic_store_explicit(&ring->w, 0, memory_order_release);
    atomic_store_explicit(&ring->dropped, 0, memory_order_release);
}

void hx_ring_push(HxFloatRing *ring, const float *samples, uint64_t count) {
    if (!ring || !ring->buf || ring->cap == 0 || !samples || count == 0) return;
    uint64_t cap = ring->cap;
    uint64_t mask = cap - 1u;
    uint64_t w = atomic_load_explicit(&ring->w, memory_order_relaxed);
    uint64_t r = atomic_load_explicit(&ring->r, memory_order_acquire);
    uint64_t used = w - r;
    uint64_t space = used < cap ? (cap - used) : 0u;
    uint64_t take = count < space ? count : space;
    if (take > 0) {
        uint64_t off = w & mask;
        uint64_t first = cap - off;
        if (first > take) first = take;
        memcpy(ring->buf + off, samples, (size_t)first * sizeof(float));
        if (take > first) {
            memcpy(ring->buf, samples + first, (size_t)(take - first) * sizeof(float));
        }
        atomic_store_explicit(&ring->w, w + take, memory_order_release);
    }
    if (take < count) {
        (void)atomic_fetch_add_explicit(&ring->dropped, count - take, memory_order_relaxed);
    }
}

uint64_t hx_ring_drain(HxFloatRing *ring, float *out, uint64_t out_cap) {
    if (!ring || !ring->buf || ring->cap == 0 || !out || out_cap == 0) return 0;
    uint64_t cap = ring->cap;
    uint64_t mask = cap - 1u;
    uint64_t r = atomic_load_explicit(&ring->r, memory_order_relaxed);
    uint64_t w = atomic_load_explicit(&ring->w, memory_order_acquire);
    uint64_t avail = w - r;
    if (avail > cap) avail = cap;
    uint64_t take = avail < out_cap ? avail : out_cap;
    if (take == 0) return 0;
    uint64_t off = r & mask;
    uint64_t first = cap - off;
    if (first > take) first = take;
    memcpy(out, ring->buf + off, (size_t)first * sizeof(float));
    if (take > first) {
        memcpy(out + first, ring->buf, (size_t)(take - first) * sizeof(float));
    }
    atomic_store_explicit(&ring->r, r + take, memory_order_release);
    return take;
}

uint64_t hx_ring_avail(const HxFloatRing *ring) {
    if (!ring || !ring->buf || ring->cap == 0) return 0;
    uint64_t r = atomic_load_explicit(&ring->r, memory_order_acquire);
    uint64_t w = atomic_load_explicit(&ring->w, memory_order_acquire);
    uint64_t avail = w - r;
    return avail <= ring->cap ? avail : ring->cap;
}

// ---- Clocks, local timezone offset, and high-resolution sleep ----

static INIT_ONCE g_qpc_once = INIT_ONCE_STATIC_INIT;
static uint64_t  g_qpc_freq = 1;

static BOOL CALLBACK qpc_init_cb(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once; (void)param; (void)ctx;
    LARGE_INTEGER f;
    if (QueryPerformanceFrequency(&f) && f.QuadPart > 0) {
        g_qpc_freq = (uint64_t)f.QuadPart;
    }
    return TRUE;
}

uint64_t hex_mac_now_ns(void) {
    (void)InitOnceExecuteOnce(&g_qpc_once, qpc_init_cb, NULL, NULL);
    LARGE_INTEGER c;
    if (!QueryPerformanceCounter(&c) || c.QuadPart <= 0) return 0;
    uint64_t ticks = (uint64_t)c.QuadPart;
    uint64_t freq = g_qpc_freq;
    // Avoid __uint128_t division: MSVC CRT lacks compiler-rt's __udivti3.
    if (freq == 10000000uLL) return ticks * 100uLL;
    uint64_t q = ticks / freq;
    uint64_t r = ticks % freq;
    if (r <= UINT64_MAX / 1000000000uLL) {
        return q * 1000000000uLL + (r * 1000000000uLL) / freq;
    }
    return q * 1000000000uLL + (uint64_t)((double)r * (1000000000.0 / (double)freq));
}

uint64_t hex_mac_epoch_ms(void) {
    FILETIME ft;
    GetSystemTimePreciseAsFileTime(&ft);
    uint64_t ticks = ((uint64_t)ft.dwHighDateTime << 32) | (uint64_t)ft.dwLowDateTime;
    if (ticks <= HX_WIN_EPOCH_DIFF_100NS) return 0;
    return (ticks - HX_WIN_EPOCH_DIFF_100NS) / 10000uLL;
}

int64_t hex_mac_local_tz_offset_secs(int64_t epoch_secs) {
    if (epoch_secs < -HX_WIN_EPOCH_DIFF_SECS || epoch_secs > HX_WIN_MAX_EPOCH_SECS) return 0;
    uint64_t secs_since_1601 = (uint64_t)(epoch_secs + HX_WIN_EPOCH_DIFF_SECS);
    uint64_t utc_ticks = secs_since_1601 * 10000000uLL;
    FILETIME utc_ft = {
        .dwLowDateTime = (DWORD)(utc_ticks & 0xFFFFFFFFuLL),
        .dwHighDateTime = (DWORD)(utc_ticks >> 32),
    };
    SYSTEMTIME utc_st, loc_st;
    if (!FileTimeToSystemTime(&utc_ft, &utc_st)) return 0;
    if (!SystemTimeToTzSpecificLocalTime(NULL, &utc_st, &loc_st)) return 0;
    FILETIME loc_ft;
    if (!SystemTimeToFileTime(&loc_st, &loc_ft)) return 0;
    uint64_t loc_ticks = ((uint64_t)loc_ft.dwHighDateTime << 32) | (uint64_t)loc_ft.dwLowDateTime;
    if (loc_ticks >= utc_ticks) return (int64_t)((loc_ticks - utc_ticks) / 10000000uLL);
    return -(int64_t)((utc_ticks - loc_ticks) / 10000000uLL);
}

void hex_mac_sleep_ms(uint64_t ms) {
    if (ms == 0) return;
    if (ms < 15u) {
        HANDLE timer = CreateWaitableTimerExW(
            NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS
        );
        if (timer) {
            LARGE_INTEGER due;
            due.QuadPart = -(LONGLONG)(ms * 10000uLL);
            if (SetWaitableTimer(timer, &due, 0, NULL, NULL, FALSE)) {
                (void)WaitForSingleObject(timer, INFINITE);
                CloseHandle(timer);
                return;
            }
            CloseHandle(timer);
        }
        Sleep((DWORD)ms);
        return;
    }
    while (ms > 0) {
        DWORD chunk = ms > 0x7FFFFFFFuLL ? 0x7FFFFFFFu : (DWORD)ms;
        Sleep(chunk);
        ms -= (uint64_t)chunk;
    }
}
