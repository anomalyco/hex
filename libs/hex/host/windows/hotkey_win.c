// Windows low-level hotkey and pointer listener (WH_KEYBOARD_LL + WH_MOUSE_LL).
// Exports the 13 hex_mac_hotkey_* symbols and 5 pure hx_* helpers in win_util.h.
#include "win_util.h"
#include <wtsapi32.h>
#include <stdlib.h>
#include <string.h>

#define AL(p)    atomic_load_explicit((p), memory_order_acquire)
#define AS(p, v) atomic_store_explicit((p), (v), memory_order_release)
#define HK_CAPS_SUPPRESS_NS 250000000uLL
#define HK_MOD_ALT_OR_WIN   0x0FuLL
#define HK_WND_CLASS        L"BloodHexHotkeyHostWnd"

enum {
    HK_RING_CAP = 256u, HK_RING_MASK = 255u, HK_MAX_INSTANCES = 4u, HK_SWALLOW_MAX = 15u,
    HK_KEY_SPACE = 49, HK_KEY_ESCAPE = 53,
    HK_KEY_PRINT_SCREEN = 108, // Unused macOS kVK slot 0x6C; matches KEY_PRINT_SCREEN in src/hotkey.blood.
    HK_VK_MASK = 0xE8u, // Unassigned VK (never 0x44, which is 'D' on Win32).
    HK_PTR_DRAG_DIST_SQ = 64, HK_TIMER_WATCHDOG = 1u, HK_TIMER_REARM_DELAY = 2u,
    HK_WATCHDOG_TICK_MS = 1000u, HK_REARM_DELAY_MS = 1500u, HK_SESSION_INPUT_MS = 1000u,
    HK_SILENCE_MS = 3000u, HK_BACKOFF_MAX_MS = 60000u,
    HK_LCTRL_ALTGR = 1u, HK_LCTRL_REAL = 2u,
    HK_EV_KEY_DOWN = 1u, HK_EV_KEY_UP = 2u, HK_EV_MODS = 3u, HK_EV_KEY_REPEAT = 4u,
    HK_EV_POINTER_DOWN = 5u, HK_EV_POINTER_DRAG = 6u, HK_EV_POINTER_CLICK = 7u,
    HK_EV_CAPS_LOCK = 8u, HK_EV_MIDDLE_MOUSE = 9u, HK_EV_RESET = 10u,
};

typedef struct { uint64_t kind, key_code, mods, t_ns; } HkEvent;
typedef struct { POINT origin; bool down, dragged, is_aux; } HkMousePress;

typedef struct HexHotkey {
    uint64_t         id;
    HANDLE           thread, ready_ev;
    DWORD            thread_id, last_event_ms, wd_last_rearm_ms;
    HWND             hwnd;
    HHOOK            kb_hook, ms_hook;
    HWINEVENTHOOK    fg_hook;
    bool             wts_registered, mask_release, caps_down, wd_has_rearmed;
    // Hook-thread-only input state (never mutated by caller threads).
    HkMousePress     buttons[5];
    uint32_t         buttons_down_mask, wd_backoff_ms;
    uint8_t          pressed_map[256]; // 0 = up, kvk + 1 = latched canonical kVK.
    uint64_t         picker_swallowed, chord_swallowed[4], last_mods, kb_gen, wd_seen_kb_gen;
    // Shared atomics between caller threads and hook thread.
    _Atomic uint8_t  lctrl_state;
    _Atomic bool     ok, active_tap, stopping, session_active, overflow;
    _Atomic bool     caps_lock_enabled, middle_mouse_enabled, last_alpha_on, wake_all;
    _Atomic uint64_t suppress_caps_off_until_ns, swallow_chords[HK_SWALLOW_MAX];
    _Atomic uint64_t wake_mod_lo, wake_mod_hi, wake_plain_lo, wake_plain_hi;
    _Atomic uint64_t wake_bare_mods, last_bare_mods;
    // Lock-free SPSC ring (producer: hook thread; consumer: poll under poll_lock).
    SRWLOCK          poll_lock;
    HkEvent          ring[HK_RING_CAP];
    _Atomic uint64_t w, r;
} HexHotkey;

static SRWLOCK                  g_hk_tbl_lock = SRWLOCK_INIT;
static HexHotkey               *g_hk_slots[HK_MAX_INSTANCES];
static uint64_t                 g_hk_next_id = 1u;
static _Atomic uintptr_t        g_hk_picker_intercept = 0;
static _Thread_local HexHotkey *t_hk = NULL;

static const uint8_t kFkeyKvk[20] = {
    122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
};

static HexHotkey *hk_lock_find(uint64_t handle) {
    if (!handle) return NULL;
    AcquireSRWLockShared(&g_hk_tbl_lock);
    for (size_t i = 0; i < HK_MAX_INSTANCES; i++)
        if (g_hk_slots[i] && g_hk_slots[i]->id == handle) return g_hk_slots[i];
    ReleaseSRWLockShared(&g_hk_tbl_lock);
    return NULL;
}

static bool hk_is_bare_hotkey_kvk(int kc) {
    for (size_t i = 0; i < 20u; i++) if (kFkeyKvk[i] == kc) return true;
    return kc == HK_KEY_PRINT_SCREEN || kc == 115 || kc == 116 || kc == 119 || kc == 121;
}

static uint8_t hk_ascii_to_ansi_keycode(WCHAR ch) {
    static const uint8_t kAlpha[26] = {
        0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6,
    };
    static const uint8_t kDigit[10] = { 29, 18, 19, 20, 21, 23, 22, 26, 28, 25 };
    if (ch >= L'A' && ch <= L'Z') return kAlpha[ch - L'A'];
    if (ch >= L'a' && ch <= L'z') return kAlpha[ch - L'a'];
    if (ch >= L'0' && ch <= L'9') return kDigit[ch - L'0'];
    switch (ch) {
        case L'=': return 24; case L'-': return 27; case L']': return 30; case L'[': return 33;
        case L'\'': return 39; case L';': return 41; case L'\\': return 42; case L',': return 43;
        case L'/': return 44; case L'.': return 47; case L'`': return 50;
        default: return 0xFFu;
    }
}

int hx_vk_to_ansi_keycode(uint32_t vk) {
    if ((vk >= 'A' && vk <= 'Z') || (vk >= '0' && vk <= '9')) return (int)hk_ascii_to_ansi_keycode((WCHAR)vk);
    if (vk >= VK_F1 && vk <= VK_F20) return (int)kFkeyKvk[vk - VK_F1];
    switch (vk) {
        case VK_OEM_PLUS: return 24; case VK_OEM_MINUS: return 27; case VK_OEM_6: return 30;
        case VK_OEM_4: return 33;    case VK_OEM_7: return 39;     case VK_OEM_1: return 41;
        case VK_OEM_5: return 42;    case VK_OEM_COMMA: return 43; case VK_OEM_2: return 44;
        case VK_OEM_PERIOD: return 47; case VK_OEM_3: return 50;
        case VK_RETURN: return 36; case VK_TAB: return 48;    case VK_SPACE: return 49;
        case VK_BACK: return 51;   case VK_ESCAPE: return 53; case VK_CAPITAL: return 57;
        case VK_SNAPSHOT: return HK_KEY_PRINT_SCREEN;
        case VK_HOME: return 115;  case VK_PRIOR: return 116; case VK_DELETE: return 117;
        case VK_END: return 119;   case VK_NEXT: return 121;
        case VK_LEFT: return 123;  case VK_RIGHT: return 124; case VK_DOWN: return 125; case VK_UP: return 126;
        default: return -1;
    }
}

uint64_t hx_vk_mod_bit(uint32_t vk) {
    switch (vk) {
        case VK_LWIN: return 1uLL << 0; case VK_RWIN: return 1uLL << 1;
        case VK_LMENU: case VK_MENU: return 1uLL << 2; case VK_RMENU: return 1uLL << 3;
        case VK_LCONTROL: case VK_CONTROL: return 1uLL << 4; case VK_RCONTROL: return 1uLL << 5;
        case VK_LSHIFT: case VK_SHIFT: return 1uLL << 6; case VK_RSHIFT: return 1uLL << 7;
        default: return 0uLL;
    }
}

bool hx_win_is_altgr_fake_lctrl(uint32_t vk, uint32_t scan_code) {
    return vk == VK_LCONTROL && (scan_code & 0x200u) != 0u;
}

bool hx_win_bare_mod_matches(uint64_t spec, uint64_t mods) {
    if ((spec & 0x1FFuLL) == 0uLL) return false;
    uint64_t exact = (spec >> 16) & 0x1FFuLL;
    return (mods & exact) == exact
        && (!(spec & (1uLL << 25)) || (mods & 0x03uLL))
        && (!(spec & (1uLL << 26)) || (mods & 0x0CuLL))
        && (!(spec & (1uLL << 27)) || (mods & 0x30uLL))
        && (!(spec & (1uLL << 28)) || (mods & 0xC0uLL));
}

bool hx_win_swallow_chord_matches(uint64_t slot, int kvk, uint64_t mods) {
    if (kvk < 0 || kvk >= 128 || !(slot & (1uLL << 31)) || ((slot >> 32) & 0xFFuLL) != (uint64_t)kvk) return false;
    uint64_t allowed = slot & 0x1FFuLL, m = mods & 0x1FFuLL;
    if ((m & ~allowed) != 0uLL) return false;
    return allowed == 0uLL ? hk_is_bare_hotkey_kvk(kvk) : hx_win_bare_mod_matches(slot, m);
}

static int hk_translate_vk(uint32_t vk, uint32_t scan_code) {
    bool remap = (vk >= '0' && vk <= '9') || (vk >= 'A' && vk <= 'Z')
        || (vk >= 0xBAu && vk <= 0xC0u) || (vk >= 0xDBu && vk <= 0xE2u);
    if (!remap) return hx_vk_to_ansi_keycode(vk);
    HWND fg = GetForegroundWindow();
    HKL hkl = GetKeyboardLayout(fg ? GetWindowThreadProcessId(fg, NULL) : 0u);
    BYTE state[256] = {0};
    WCHAR buf[4] = {0};
    // Flag 0x4 preserves kernel dead-key state on Windows 10 1607+.
    int n = ToUnicodeEx(vk, scan_code, state, buf, 4, 0x4u, hkl);
    if (vk >= '0' && vk <= '9') {
        if (n != 1 || buf[0] < L'0' || buf[0] > L'9') {
            state[VK_SHIFT] = 0x80u; // AZERTY places digits on the Shift layer.
            n = ToUnicodeEx(vk, scan_code, state, buf, 4, 0x4u, hkl);
        }
        return (n == 1 && buf[0] >= L'0' && buf[0] <= L'9') ? (int)hk_ascii_to_ansi_keycode(buf[0]) : hx_vk_to_ansi_keycode(vk);
    }
    uint8_t mapped = (n == 1) ? hk_ascii_to_ansi_keycode(buf[0]) : 0xFFu;
    return mapped != 0xFFu ? (int)mapped : hx_vk_to_ansi_keycode(vk);
}

static bool hk_async_down(int vk) { return ((uint16_t)GetAsyncKeyState(vk) & 0x8000u) != 0u; }
static bool hk_caps_on(void) { return ((uint16_t)GetKeyState(VK_CAPITAL) & 1u) != 0u; }

static uint64_t hk_read_live_mods(HexHotkey *h, bool clear_stale_lctrl) {
    static const uint8_t kVks[8] = {
        VK_LWIN, VK_RWIN, VK_LMENU, VK_RMENU, VK_LCONTROL, VK_RCONTROL, VK_LSHIFT, VK_RSHIFT,
    };
    uint64_t m = 0u;
    for (unsigned i = 0; i < 8u; i++) {
        if (i != 4u) { if (hk_async_down(kVks[i])) m |= 1uLL << i; continue; }
        if (hk_async_down(VK_LCONTROL)) {
            uint8_t lc = AL(&h->lctrl_state);
            if (!((lc & HK_LCTRL_ALTGR) && !(lc & HK_LCTRL_REAL))) m |= 1uLL << 4;
        } else if (clear_stale_lctrl) {
            AS(&h->lctrl_state, 0u);
        }
    }
    return m;
}

static bool hk_should_wake(const HexHotkey *h, uint64_t kind, uint64_t kc,
                           uint64_t mods, uint64_t used, bool overflowed) {
    if (overflowed || used >= HK_RING_CAP / 2u || AL(&h->wake_all)) return true;
    if (kind == HK_EV_CAPS_LOCK || kind == HK_EV_MIDDLE_MOUSE || kind == HK_EV_RESET) return true;
    if (kind == HK_EV_MODS) return hx_win_bare_mod_matches(AL(&h->wake_bare_mods), mods);
    if (kind != HK_EV_KEY_DOWN) return false;
    if (kc >= 128u) return true;
    uint64_t bit = 1uLL << (kc & 63u);
    if (AL(kc < 64u ? &h->wake_plain_lo : &h->wake_plain_hi) & bit) return true;
    return mods != 0u && (AL(kc < 64u ? &h->wake_mod_lo : &h->wake_mod_hi) & bit) != 0u;
}

static void hk_push(HexHotkey *h, uint64_t kind, uint64_t kc, uint64_t mods) {
    uint64_t w = atomic_load_explicit(&h->w, memory_order_relaxed);
    uint64_t used = w - AL(&h->r);
    bool ovf = (used >= HK_RING_CAP);
    if (!ovf) { h->ring[w & HK_RING_MASK] = (HkEvent){ kind, kc, mods, hex_mac_now_ns() }; AS(&h->w, w + 1u); used++; }
    else AS(&h->overflow, true);
    if (hk_should_wake(h, kind, kc, mods, used, ovf)) hex_mac_wake_ui();
}

static bool hk_check_picker(HexHotkey *h, uint64_t kind, int kvk, uint64_t mods) {
    if (kvk != HK_KEY_ESCAPE && kvk != HK_KEY_SPACE) return false;
    uint64_t bit = 1uLL << (uint64_t)kvk;
    if (kind == HK_EV_KEY_UP) { bool hit = (h->picker_swallowed & bit) != 0u; h->picker_swallowed &= ~bit; return hit; }
    if (kind == HK_EV_KEY_REPEAT) return (h->picker_swallowed & bit) != 0u;
    hex_mac_key_intercept_fn fn = (hex_mac_key_intercept_fn)AL(&g_hk_picker_intercept);
    if (fn && fn(kind, (uint64_t)kvk, mods, 1u) != 0u) { h->picker_swallowed |= bit; return true; }
    h->picker_swallowed &= ~bit;
    return false;
}

static bool hk_check_swallow(HexHotkey *h, uint64_t kind, uint32_t vk, int kvk, uint64_t mods) {
    size_t wi = (size_t)(vk >> 6);
    uint64_t bit = 1uLL << (vk & 63u);
    if (kind == HK_EV_KEY_UP) { bool hit = (h->chord_swallowed[wi] & bit) != 0u; h->chord_swallowed[wi] &= ~bit; return hit; }
    if (kind == HK_EV_KEY_REPEAT && (h->chord_swallowed[wi] & bit) != 0u) return true;
    for (size_t i = 0; i < HK_SWALLOW_MAX; i++) {
        if (hx_win_swallow_chord_matches(AL(&h->swallow_chords[i]), kvk, mods)) { h->chord_swallowed[wi] |= bit; return true; }
    }
    if (kind == HK_EV_KEY_DOWN) h->chord_swallowed[wi] &= ~bit;
    return false;
}

static INPUT hk_tagged_key(WORD vk, WORD scan, DWORD flags) {
    INPUT in = { .type = INPUT_KEYBOARD };
    in.ki.wVk = vk; in.ki.wScan = scan; in.ki.dwFlags = flags;
    in.ki.dwExtraInfo = (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG;
    return in;
}

static bool hk_send_tagged_tap(WORD vk, WORD scan) {
    INPUT in[2] = { hk_tagged_key(vk, scan, 0u), hk_tagged_key(vk, scan, KEYEVENTF_KEYUP) };
    return SendInput(2u, in, (int)sizeof(INPUT)) == 2u;
}

static bool hk_replay_masked_release(const KBDLLHOOKSTRUCT *kb) {
    DWORD ext = (kb->flags & LLKHF_EXTENDED) ? KEYEVENTF_EXTENDEDKEY : 0u;
    INPUT in[3] = { hk_tagged_key(HK_VK_MASK, 0u, 0u), hk_tagged_key(HK_VK_MASK, 0u, KEYEVENTF_KEYUP),
                    hk_tagged_key((WORD)kb->vkCode, (WORD)kb->scanCode, KEYEVENTF_KEYUP | ext) };
    return SendInput(3u, in, (int)sizeof(INPUT)) == 3u;
}

static LRESULT CALLBACK hk_kb_proc(int code, WPARAM wp, LPARAM lp) {
    HexHotkey *h = t_hk;
    if (code < 0 || !h || !lp) return CallNextHookEx(NULL, code, wp, lp);
    const KBDLLHOOKSTRUCT *kb = (const KBDLLHOOKSTRUCT *)lp;
    // Keep LLKHF_INJECTED (Stream Deck/AHK); skip only our own tagged synthetic events.
    if (kb->dwExtraInfo == (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG) return CallNextHookEx(NULL, code, wp, lp);
    bool is_down = (wp == WM_KEYDOWN || wp == WM_SYSKEYDOWN);
    if (!is_down && wp != WM_KEYUP && wp != WM_SYSKEYUP) return CallNextHookEx(NULL, code, wp, lp);

    h->last_event_ms = GetTickCount();
    h->kb_gen++;
    uint32_t vk = kb->vkCode;

    // Heal stale Left Ctrl tracking before applying this event (AltGr scanCode 0x21D vs 0x1D).
    uint8_t lc = hk_async_down(VK_LCONTROL) ? atomic_load_explicit(&h->lctrl_state, memory_order_relaxed) : 0u;
    if (hx_win_is_altgr_fake_lctrl(vk, kb->scanCode)) {
        if (is_down) lc |= HK_LCTRL_ALTGR; // Keep on key-up until GetAsyncKeyState clears.
        AS(&h->lctrl_state, lc);
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if (vk == VK_LCONTROL || vk == VK_CONTROL) lc = is_down ? (uint8_t)(lc | HK_LCTRL_REAL) : (uint8_t)(lc & ~HK_LCTRL_REAL);
    AS(&h->lctrl_state, lc);

    uint64_t mbit = hx_vk_mod_bit(vk);
    if (mbit != 0u) {
        uint64_t mods = hk_read_live_mods(h, false);
        mods = is_down ? (mods | mbit) : (mods & ~mbit);
        if (mods != h->last_mods) {
            h->last_mods = mods;
            if (is_down) {
                uint64_t spec = AL(&h->last_bare_mods), allowed = spec & 0x1FFuLL;
                h->mask_release = (mods & HK_MOD_ALT_OR_WIN) && allowed
                    && !(mods & ~allowed) && hx_win_bare_mod_matches(spec, mods);
            }
            hk_push(h, HK_EV_MODS, 0u, mods);
        }
        bool aw = (vk == VK_LMENU || vk == VK_RMENU || vk == VK_MENU || vk == VK_LWIN || vk == VK_RWIN);
        if (!is_down && h->mask_release && aw) {
            h->mask_release = false;
            if (hk_replay_masked_release(kb)) return 1; // Fall through on < 3 so Alt/Win never sticks.
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }

    uint64_t mods = hk_read_live_mods(h, false);
    if (mods != h->last_mods) { h->last_mods = mods; hk_push(h, HK_EV_MODS, 0u, mods); }

    if (vk == VK_CAPITAL) {
        // Heal a missed key-up (for example while an elevated window held focus).
        if (is_down && !hk_async_down(VK_CAPITAL)) h->caps_down = false;
        if (is_down && !h->caps_down) {
            h->caps_down = true; h->mask_release = false;
            bool now_on = !hk_caps_on(); // WH_KEYBOARD_LL runs before the OS flips the toggle bit.
            AS(&h->last_alpha_on, now_on);
            uint64_t until = atomic_exchange_explicit(&h->suppress_caps_off_until_ns, 0u, memory_order_acq_rel);
            if (AL(&h->caps_lock_enabled) && !(!now_on && until != 0u && hex_mac_now_ns() <= until)) {
                hk_push(h, HK_EV_CAPS_LOCK, now_on ? 1u : 0u, mods);
            }
        } else if (!is_down) {
            h->caps_down = false; AS(&h->last_alpha_on, hk_caps_on());
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }

    if (is_down) h->mask_release = false;
    if (vk >= 256u) return CallNextHookEx(NULL, code, wp, lp);

    uint64_t kind = HK_EV_KEY_UP;
    int kvk;
    if (is_down && h->pressed_map[vk] != 0u) {
        kind = HK_EV_KEY_REPEAT; kvk = (int)h->pressed_map[vk] - 1;
    } else if (is_down) {
        kind = HK_EV_KEY_DOWN; kvk = hk_translate_vk(vk, kb->scanCode);
        if (kvk >= 0 && kvk < 128) h->pressed_map[vk] = (uint8_t)(kvk + 1);
    } else {
        uint8_t prev = h->pressed_map[vk]; h->pressed_map[vk] = 0u;
        kvk = prev != 0u ? (int)prev - 1 : hk_translate_vk(vk, kb->scanCode);
    }
    if (kvk < 0 || kvk >= 128) return CallNextHookEx(NULL, code, wp, lp);

    if (hk_check_picker(h, kind, kvk, mods)) { if (is_down && (mods & HK_MOD_ALT_OR_WIN)) h->mask_release = true; return 1; }
    hk_push(h, kind, (uint64_t)kvk, mods);
    if (hk_check_swallow(h, kind, vk, kvk, mods)) { if (is_down && (mods & HK_MOD_ALT_OR_WIN)) h->mask_release = true; return 1; }
    if (kind == HK_EV_KEY_DOWN && kvk == HK_KEY_ESCAPE && mods == 0u && AL(&h->session_active)) return 1;
    return CallNextHookEx(NULL, code, wp, lp);
}

static bool hk_dist_ge(POINT a, POINT b, int64_t thresh_sq) {
    int64_t dx = (int64_t)a.x - (int64_t)b.x, dy = (int64_t)a.y - (int64_t)b.y;
    return dx > 64 || dx < -64 || dy > 64 || dy < -64 || dx * dx + dy * dy >= thresh_sq;
}

static LRESULT CALLBACK hk_ms_proc(int code, WPARAM wp, LPARAM lp) {
    HexHotkey *h = t_hk;
    if (code < 0 || !h || !lp) return CallNextHookEx(NULL, code, wp, lp);
    const MSLLHOOKSTRUCT *ms = (const MSLLHOOKSTRUCT *)lp;
    if (ms->dwExtraInfo == (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG) return CallNextHookEx(NULL, code, wp, lp);
    h->last_event_ms = GetTickCount();

    if (wp == WM_MOUSEMOVE) {
        if (!h->buttons_down_mask) return CallNextHookEx(NULL, code, wp, lp);
        for (int b = 0; b < 5; b++) {
            HkMousePress *p = &h->buttons[b];
            bool aux = (b == 2 && p->is_aux);
            if (p->down && !p->dragged && hk_dist_ge(ms->pt, p->origin, aux ? HX_MIDDLE_DRAG_DIST_SQ : HK_PTR_DRAG_DIST_SQ)) {
                p->dragged = true;
                hk_push(h, aux ? HK_EV_MIDDLE_MOUSE : HK_EV_POINTER_DRAG, aux ? 1u : 0u, hk_read_live_mods(h, true));
            }
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }

    int btn = -1; bool is_down = false;
    switch (wp) {
        case WM_LBUTTONDOWN: is_down = true; /* fall through */ case WM_LBUTTONUP: btn = 0; break;
        case WM_RBUTTONDOWN: is_down = true; /* fall through */ case WM_RBUTTONUP: btn = 1; break;
        case WM_MBUTTONDOWN: is_down = true; /* fall through */ case WM_MBUTTONUP: btn = 2; break;
        case WM_XBUTTONDOWN: is_down = true; /* fall through */
        case WM_XBUTTONUP: btn = HIWORD(ms->mouseData) == XBUTTON1 ? 3 : (HIWORD(ms->mouseData) == XBUTTON2 ? 4 : -1); break;
        default: return CallNextHookEx(NULL, code, wp, lp);
    }
    if (btn < 0) return CallNextHookEx(NULL, code, wp, lp);

    HkMousePress *p = &h->buttons[btn];
    uint64_t mods = hk_read_live_mods(h, true);
    if (is_down) {
        h->mask_release = false;
        bool aux = (btn == 2) && AL(&h->middle_mouse_enabled);
        *p = (HkMousePress){ ms->pt, true, false, aux };
        h->buttons_down_mask |= 1u << (uint32_t)btn;
        hk_push(h, aux ? HK_EV_MIDDLE_MOUSE : HK_EV_POINTER_DOWN, 0u, mods);
    } else if (p->down) {
        HkMousePress prev = *p;
        *p = (HkMousePress){0};
        h->buttons_down_mask &= ~(1u << (uint32_t)btn);
        // Finish an active middle-mouse hold even if disabled mid-hold.
        if (btn == 2 && prev.is_aux) hk_push(h, HK_EV_MIDDLE_MOUSE, 2u, mods);
        else if (!prev.dragged) {
            hk_push(h, hk_dist_ge(ms->pt, prev.origin, HK_PTR_DRAG_DIST_SQ) ? HK_EV_POINTER_DRAG : HK_EV_POINTER_CLICK, 0u, mods);
        }
    }
    return CallNextHookEx(NULL, code, wp, lp);
}

static bool hk_is_own_hwnd(HWND hwnd) {
    DWORD pid = 0u;
    return hwnd && (GetWindowThreadProcessId(hwnd, &pid), pid == GetCurrentProcessId());
}

static bool hk_rearm_hooks(HexHotkey *h) {
    // Install the new pair before unhooking the old pair so no event is dropped.
    HHOOK nkb = SetWindowsHookExW(WH_KEYBOARD_LL, hk_kb_proc, NULL, 0u);
    if (!nkb) return false;
    HHOOK nms = SetWindowsHookExW(WH_MOUSE_LL, hk_ms_proc, NULL, 0u);
    if (!nms) { UnhookWindowsHookEx(nkb); return false; }
    HHOOK okb = h->kb_hook, oms = h->ms_hook;
    h->kb_hook = nkb; h->ms_hook = nms;
    if (okb) UnhookWindowsHookEx(okb);
    if (oms) UnhookWindowsHookEx(oms);
    return true;
}

static void hk_rearm_if_safe(HexHotkey *h, HWND fg) {
    if (!fg || (!hk_is_own_hwnd(fg) && !hx_win_is_elevated_hwnd(fg))) (void)hk_rearm_hooks(h);
}

static void hk_reset_and_resync(HexHotkey *h) {
    memset(h->buttons, 0, sizeof(h->buttons));
    memset(h->pressed_map, 0, sizeof(h->pressed_map));
    memset(h->chord_swallowed, 0, sizeof(h->chord_swallowed));
    h->buttons_down_mask = 0u; h->picker_swallowed = 0u;
    h->mask_release = h->caps_down = false;
    AS(&h->lctrl_state, 0u); AS(&h->last_alpha_on, hk_caps_on()); AS(&h->suppress_caps_off_until_ns, 0u);
    uint64_t live = hk_read_live_mods(h, true);
    h->last_mods = live;
    hk_push(h, HK_EV_RESET, 0u, live);
    hk_push(h, HK_EV_MODS, 0u, live);
}

static void hk_sync_mods(HexHotkey *h) {
    uint64_t live = hk_read_live_mods(h, true);
    if (live != h->last_mods) { h->last_mods = live; h->mask_release = false; hk_push(h, HK_EV_MODS, 0u, live); }
}

static void CALLBACK hk_on_foreground(HWINEVENTHOOK hook, DWORD ev, HWND hwnd,
                                     LONG obj, LONG child, DWORD tid, DWORD ts) {
    (void)hook; (void)ev; (void)obj; (void)child; (void)tid; (void)ts;
    HexHotkey *h = t_hk;
    if (!h || AL(&h->stopping)) return;
    if (h->caps_down && !hk_async_down(VK_CAPITAL)) h->caps_down = false;
    hk_sync_mods(h);
    HWND fg = hwnd ? hwnd : GetForegroundWindow();
    if (!fg || hk_is_own_hwnd(fg) || hx_win_is_elevated_hwnd(fg)) return;
    (void)hk_rearm_hooks(h);
    if (h->hwnd) SetTimer(h->hwnd, HK_TIMER_REARM_DELAY, HK_REARM_DELAY_MS, NULL);
}

static void hk_watchdog_tick(HexHotkey *h) {
    if (h->last_mods != 0u) hk_sync_mods(h);
    if (h->kb_gen != h->wd_seen_kb_gen) {
        h->wd_seen_kb_gen = h->kb_gen; h->wd_backoff_ms = HK_SILENCE_MS; h->wd_has_rearmed = false;
    }
    LASTINPUTINFO lii = { .cbSize = sizeof(lii) };
    if (!GetLastInputInfo(&lii)) return;
    DWORD now = GetTickCount();
    if ((uint32_t)(now - lii.dwTime) > HK_SESSION_INPUT_MS || (uint32_t)(now - h->last_event_ms) < HK_SILENCE_MS) return;
    if (h->wd_has_rearmed && (uint32_t)(now - h->wd_last_rearm_ms) < h->wd_backoff_ms) return;
    HWND fg = GetForegroundWindow();
    if (fg && hx_win_is_elevated_hwnd(fg)) return;
    (void)hk_rearm_hooks(h);
    h->wd_has_rearmed = true; h->wd_last_rearm_ms = now;
    h->wd_backoff_ms = h->wd_backoff_ms * 2u > HK_BACKOFF_MAX_MS ? HK_BACKOFF_MAX_MS : h->wd_backoff_ms * 2u;
}

static LRESULT CALLBACK hk_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    HexHotkey *h = t_hk;
    if (h && msg == WM_WTSSESSION_CHANGE) {
        if (wp == WTS_SESSION_LOCK || wp == WTS_SESSION_UNLOCK || wp == WTS_CONSOLE_CONNECT || wp == WTS_REMOTE_CONNECT) {
            hk_reset_and_resync(h);
            if (wp != WTS_SESSION_LOCK) hk_rearm_if_safe(h, GetForegroundWindow());
        }
        return 0;
    }
    if (h && msg == WM_POWERBROADCAST) {
        if (wp == PBT_APMRESUMEAUTOMATIC || wp == PBT_APMRESUMESUSPEND) {
            hk_reset_and_resync(h); hk_rearm_if_safe(h, GetForegroundWindow());
        }
        return TRUE;
    }
    if (h && msg == WM_TIMER && wp == HK_TIMER_WATCHDOG) { hk_watchdog_tick(h); return 0; }
    if (h && msg == WM_TIMER && wp == HK_TIMER_REARM_DELAY) {
        KillTimer(hwnd, HK_TIMER_REARM_DELAY); hk_rearm_if_safe(h, GetForegroundWindow()); return 0;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

static DWORD WINAPI hk_thread_main(LPVOID arg) {
    HexHotkey *h = (HexHotkey *)arg;
    t_hk = h;
    MSG msg;
    PeekMessageW(&msg, NULL, 0u, 0u, PM_NOREMOVE);
    h->thread_id = GetCurrentThreadId();
    h->last_event_ms = GetTickCount(); h->wd_backoff_ms = HK_SILENCE_MS;

    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = hk_wnd_proc, .hInstance = hi, .lpszClassName = HK_WND_CLASS };
    // Hidden top-level WS_POPUP (not HWND_MESSAGE) so session and power broadcasts arrive.
    if (RegisterClassExW(&wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS)
        h->hwnd = CreateWindowExW(0u, HK_WND_CLASS, L"", WS_POPUP, 0, 0, 0, 0, NULL, NULL, hi, NULL);
    if (!h->hwnd || !hk_rearm_hooks(h)) {
        if (h->hwnd) { DestroyWindow(h->hwnd); h->hwnd = NULL; }
        SetEvent(h->ready_ev); t_hk = NULL; return 0;
    }
    h->wts_registered = WTSRegisterSessionNotification(h->hwnd, NOTIFY_FOR_THIS_SESSION) != FALSE;
    h->fg_hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, NULL,
                                 hk_on_foreground, 0u, 0u, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
    SetTimer(h->hwnd, HK_TIMER_WATCHDOG, HK_WATCHDOG_TICK_MS, NULL);
    AS(&h->last_alpha_on, hk_caps_on());
    h->last_mods = hk_read_live_mods(h, true);
    AS(&h->active_tap, true); AS(&h->ok, true);
    SetEvent(h->ready_ev);

    while (!AL(&h->stopping) && GetMessageW(&msg, NULL, 0u, 0u) > 0) { TranslateMessage(&msg); DispatchMessageW(&msg); }
    AS(&h->active_tap, false);
    if (h->fg_hook) UnhookWinEvent(h->fg_hook);
    if (h->kb_hook) UnhookWindowsHookEx(h->kb_hook);
    if (h->ms_hook) UnhookWindowsHookEx(h->ms_hook);
    KillTimer(h->hwnd, HK_TIMER_WATCHDOG); KillTimer(h->hwnd, HK_TIMER_REARM_DELAY);
    if (h->wts_registered) WTSUnRegisterSessionNotification(h->hwnd);
    DestroyWindow(h->hwnd); h->hwnd = NULL; t_hk = NULL;
    return 0;
}

static void hk_destroy(HexHotkey *h) {
    if (h->thread) { WaitForSingleObject(h->thread, INFINITE); CloseHandle(h->thread); }
    if (h->ready_ev) CloseHandle(h->ready_ev);
    free(h);
}

uint64_t hex_mac_hotkey_trusted(void) { return 1u; }
void hex_mac_hotkey_set_picker_intercept(hex_mac_key_intercept_fn fn) { AS(&g_hk_picker_intercept, (uintptr_t)fn); }

uint64_t hex_mac_hotkey_is_active(uint64_t handle) {
    HexHotkey *h = hk_lock_find(handle);
    if (!h) return 0u;
    bool active = AL(&h->ok) && AL(&h->active_tap) && !AL(&h->stopping);
    ReleaseSRWLockShared(&g_hk_tbl_lock);
    return active ? 1u : 0u;
}

uint64_t hex_mac_hotkey_start(void) {
    HexHotkey *h = (HexHotkey *)calloc(1u, sizeof(*h));
    if (!h) return 0u;
    InitializeSRWLock(&h->poll_lock);
    atomic_init(&h->wake_all, true);
    h->ready_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!h->ready_ev) { free(h); return 0u; }

    AcquireSRWLockExclusive(&g_hk_tbl_lock);
    int slot = -1;
    for (int i = 0; i < (int)HK_MAX_INSTANCES; i++) { if (!g_hk_slots[i]) { slot = i; break; } }
    if (slot >= 0) g_hk_slots[slot] = h; // Keep h->id == 0 until startup succeeds.
    ReleaseSRWLockExclusive(&g_hk_tbl_lock);
    if (slot < 0) { hk_destroy(h); return 0u; }

    h->thread = CreateThread(NULL, 0u, hk_thread_main, h, 0u, NULL);
    if (h->thread) WaitForSingleObject(h->ready_ev, INFINITE);
    bool started = h->thread && AL(&h->ok);
    uint64_t id = 0u;
    AcquireSRWLockExclusive(&g_hk_tbl_lock);
    if (started) {
        id = g_hk_next_id++; if (id == 0u) id = g_hk_next_id++;
        h->id = id;
    } else if (g_hk_slots[slot] == h) {
        g_hk_slots[slot] = NULL;
    }
    ReleaseSRWLockExclusive(&g_hk_tbl_lock);
    if (!started) { hk_destroy(h); return 0u; }
    return id;
}

uint64_t hex_mac_hotkey_stop(uint64_t handle) {
    if (!handle) return 0u;
    HexHotkey *h = NULL;
    AcquireSRWLockExclusive(&g_hk_tbl_lock);
    for (size_t i = 0; i < HK_MAX_INSTANCES; i++) {
        if (g_hk_slots[i] && g_hk_slots[i]->id == handle) { h = g_hk_slots[i]; g_hk_slots[i] = NULL; break; }
    }
    ReleaseSRWLockExclusive(&g_hk_tbl_lock);
    if (!h) return 0u;
    AS(&h->stopping, true);
    if (h->thread_id != 0u) PostThreadMessageW(h->thread_id, WM_QUIT, 0u, 0);
    hk_destroy(h);
    return 1u;
}

uint64_t hex_mac_hotkey_set_active(uint64_t handle, uint64_t active) {
    HexHotkey *h = hk_lock_find(handle);
    if (!h) return 0u;
    AS(&h->session_active, active != 0u); ReleaseSRWLockShared(&g_hk_tbl_lock); return 1u;
}

uint64_t hex_mac_hotkey_set_aux_triggers(uint64_t handle, uint64_t caps_on, uint64_t middle_on) {
    HexHotkey *h = hk_lock_find(handle);
    if (!h) return 0u;
    AS(&h->caps_lock_enabled, caps_on != 0u); AS(&h->middle_mouse_enabled, middle_on != 0u);
    if (caps_on == 0u) AS(&h->suppress_caps_off_until_ns, 0u);
    ReleaseSRWLockShared(&g_hk_tbl_lock);
    return 1u;
}

uint64_t hex_mac_hotkey_set_wake_filter(uint64_t handle, uint64_t wake_all, uint64_t mod_keys_lo,
    uint64_t mod_keys_hi, uint64_t plain_keys_lo, uint64_t plain_keys_hi, uint64_t bare_mod_spec) {
    HexHotkey *h = hk_lock_find(handle);
    if (!h) return 0u;
    atomic_store_explicit(&h->wake_mod_lo, mod_keys_lo, memory_order_relaxed);
    atomic_store_explicit(&h->wake_mod_hi, mod_keys_hi, memory_order_relaxed);
    atomic_store_explicit(&h->wake_plain_lo, plain_keys_lo, memory_order_relaxed);
    atomic_store_explicit(&h->wake_plain_hi, plain_keys_hi, memory_order_relaxed);
    atomic_store_explicit(&h->wake_bare_mods, bare_mod_spec, memory_order_relaxed);
    // Preserve last bare_mod_spec while wake_all is 1 so hands-free stop taps still mask Alt/Win.
    if (wake_all == 0u || bare_mod_spec != 0u) AS(&h->last_bare_mods, bare_mod_spec);
    AS(&h->wake_all, wake_all != 0u);
    ReleaseSRWLockShared(&g_hk_tbl_lock);
    return 1u;
}

uint64_t hex_mac_hotkey_set_swallow_chords(uint64_t handle, uint64_t c0, uint64_t c1, uint64_t c2, uint64_t c3, uint64_t c4,
    uint64_t c5, uint64_t c6, uint64_t c7, uint64_t c8, uint64_t c9, uint64_t c10, uint64_t c11, uint64_t c12, uint64_t c13, uint64_t c14) {
    HexHotkey *h = hk_lock_find(handle);
    if (!h) return 0u;
    uint64_t vals[HK_SWALLOW_MAX] = { c0, c1, c2, c3, c4, c5, c6, c7, c8, c9, c10, c11, c12, c13, c14 };
    for (size_t i = 0; i < HK_SWALLOW_MAX; i++) AS(&h->swallow_chords[i], vals[i]);
    ReleaseSRWLockShared(&g_hk_tbl_lock);
    return 1u;
}

uint64_t hex_mac_hotkey_reset_caps_lock(uint64_t handle) {
    bool is_on = hk_caps_on();
    HexHotkey *h = hk_lock_find(handle);
    if (!h) return 0u;
    if (!is_on) { AS(&h->last_alpha_on, false); ReleaseSRWLockShared(&g_hk_tbl_lock); return 1u; }
    AS(&h->suppress_caps_off_until_ns, hex_mac_now_ns() + HK_CAPS_SUPPRESS_NS);
    ReleaseSRWLockShared(&g_hk_tbl_lock);
    // Never hold g_hk_tbl_lock across SendInput.
    bool ok = hk_send_tagged_tap(VK_CAPITAL, (WORD)MapVirtualKeyW(VK_CAPITAL, MAPVK_VK_TO_VSC));
    if ((h = hk_lock_find(handle)) != NULL) {
        if (ok) AS(&h->last_alpha_on, false); else AS(&h->suppress_caps_off_until_ns, 0u);
        ReleaseSRWLockShared(&g_hk_tbl_lock);
    }
    return ok ? 1u : 0u;
}

uint64_t hex_mac_hotkey_post_chord_breaker(uint64_t mod_bits) {
    (void)mod_bits; return hk_send_tagged_tap(HK_VK_MASK, 0u) ? 1u : 0u;
}

uint64_t hex_mac_hotkey_poll(uint64_t handle, uint64_t *out_words, uint64_t word_cap) {
    if (!out_words || word_cap < 4u) return 0u;
    HexHotkey *h = hk_lock_find(handle);
    if (!h) return 0u;
    AcquireSRWLockExclusive(&h->poll_lock);
    uint64_t n = 0u;
    if (atomic_exchange_explicit(&h->overflow, false, memory_order_acq_rel)) {
        AS(&h->r, AL(&h->w)); AS(&h->last_alpha_on, hk_caps_on()); AS(&h->suppress_caps_off_until_ns, 0u);
        uint64_t live = hk_read_live_mods(h, false), now = hex_mac_now_ns();
        HkEvent evs[2] = { { HK_EV_RESET, 0u, live, now }, { HK_EV_MODS, 0u, live, now } };
        if (word_cap >= 8u) { memcpy(out_words, evs, sizeof(evs)); n = 2u; }
        else { memcpy(out_words, &evs[1], sizeof(HkEvent)); n = 1u; }
    } else {
        uint64_t r = atomic_load_explicit(&h->r, memory_order_relaxed), avail = AL(&h->w) - r;
        n = avail < word_cap / 4u ? avail : word_cap / 4u;
        for (uint64_t i = 0; i < n; i++) memcpy(out_words + i * 4u, &h->ring[(r + i) & HK_RING_MASK], sizeof(HkEvent));
        AS(&h->r, r + n);
    }
    ReleaseSRWLockExclusive(&h->poll_lock);
    ReleaseSRWLockShared(&g_hk_tbl_lock);
    return n;
}

uint64_t hex_mac_hotkey_secure_input_active(void) {
    if (hx_win_uia_is_password_focused() != 0u) return 1u;
    HDESK desk = OpenInputDesktop(0u, FALSE, DESKTOP_READOBJECTS);
    if (!desk) return 1u;
    CloseDesktop(desk);
    return 0u;
}
