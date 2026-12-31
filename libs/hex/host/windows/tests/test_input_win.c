// Standalone C11 unit test for hotkey_win.c and paste_win.c.
// Default run is strictly non-invasive: no SendInput, no clipboard access, no global hooks.
// Pass --live-clipboard to exercise real Win32 clipboard round-trips (saves & restores caller's
// clipboard), and --live-hook to exercise WH_KEYBOARD_LL + WH_MOUSE_LL start/active/stop.
#include "win_util.h"
#include <shlobj.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static int g_checks = 0;
static int g_fails = 0;
static _Atomic uint64_t g_stub_pw_focused = 0;
static _Atomic bool g_stub_elevated = false;
static _Atomic uint64_t g_stub_wakes = 0;

#define CHECK(cond) do { \
    g_checks++; \
    if (!(cond)) { \
        g_fails++; \
        fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond); \
    } \
} while (0)

// ---- Minimal runtime_win.c / uia_win.c link stubs ----
uint64_t hex_mac_now_ns(void) {
    LARGE_INTEGER f, c;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c);
    uint64_t fq = (uint64_t)f.QuadPart, ct = (uint64_t)c.QuadPart;
    return (ct / fq) * 1000000000uLL + ((ct % fq) * 1000000000uLL) / fq;
}
void hex_mac_wake_ui(void) { atomic_fetch_add(&g_stub_wakes, 1u); }
bool hx_win_is_elevated_hwnd(HWND hwnd) { (void)hwnd; return atomic_load(&g_stub_elevated); }
uint64_t hx_win_uia_is_password_focused(void) { return atomic_load(&g_stub_pw_focused); }

wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0u) {
        wchar_t *z = (wchar_t *)malloc(sizeof(wchar_t));
        if (z) z[0] = L'\0';
        return z;
    }
    if (!src || len > (uint64_t)INT_MAX || memchr(src, 0, (size_t)len) != NULL) return NULL;
    int need = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (need <= 0) return NULL;
    wchar_t *out = (wchar_t *)malloc(((size_t)need + 1u) * sizeof(wchar_t));
    if (!out) return NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, out, need) != need) {
        free(out); return NULL;
    }
    out[need] = L'\0';
    return out;
}

uint64_t hx_wide_to_utf8_out(const wchar_t *src, uint8_t *out, uint64_t cap) {
    if (!src || !out || cap == 0u || src[0] == L'\0') return 0u;
    int need = WideCharToMultiByte(CP_UTF8, 0u, src, -1, NULL, 0, NULL, NULL);
    if (need <= 1) return 0u;
    char *tmp = (char *)malloc((size_t)need);
    if (!tmp) return 0u;
    int got = WideCharToMultiByte(CP_UTF8, 0u, src, -1, tmp, need, NULL, NULL);
    uint64_t n = 0u;
    if (got > 1) {
        n = hex_utf8_safe_prefix(tmp, (uint64_t)(got - 1), cap);
        if (n > 0u) memcpy(out, tmp, (size_t)n);
    }
    free(tmp);
    return n;
}

// Valid 2x2 8-bit RGBA PNG:
// top row:    (255,0,0,255)  (0,255,0,255)
// bottom row: (0,0,255,255)  (16,32,64,128)
static const uint8_t kTestPng[86] = {
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d,
    0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02,
    0x08, 0x06, 0x00, 0x00, 0x00, 0x72, 0xb6, 0x0d, 0x24, 0x00, 0x00, 0x00,
    0x1d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x01, 0x01, 0x12, 0x00, 0xed, 0xff,
    0x00, 0xff, 0x00, 0x00, 0xff, 0x00, 0xff, 0x00, 0xff, 0x00, 0x00, 0x00,
    0xff, 0xff, 0x10, 0x20, 0x40, 0x80, 0x41, 0x72, 0x06, 0xeb, 0xa4, 0x2a,
    0xd7, 0x6d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42,
    0x60, 0x82,
};

static const int kFkeyKvks[20] = {
    122, 120, 99, 118, 96, 97, 98, 100, 101, 109,
    103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
};

static uint64_t dummy_intercept(uint64_t kind, uint64_t kc, uint64_t mods, uint64_t active) {
    (void)kind; (void)kc; (void)mods; (void)active;
    return 0u;
}

static void test_vk_mapping(void) {
    static const struct { uint32_t vk; int kvk; } kCases[] = {
        {'A', 0}, {'S', 1}, {'D', 2}, {'F', 3}, {'H', 4}, {'G', 5}, {'Z', 6}, {'X', 7},
        {'C', 8}, {'V', 9}, {'B', 11}, {'Q', 12}, {'W', 13}, {'E', 14}, {'R', 15}, {'Y', 16},
        {'T', 17}, {'O', 31}, {'U', 32}, {'I', 34}, {'P', 35}, {'L', 37}, {'J', 38}, {'K', 40},
        {'N', 45}, {'M', 46},
        {'1', 18}, {'2', 19}, {'3', 20}, {'4', 21}, {'6', 22}, {'5', 23},
        {'9', 25}, {'7', 26}, {'8', 28}, {'0', 29},
        {VK_OEM_PLUS, 24}, {VK_OEM_MINUS, 27}, {VK_OEM_6, 30}, {VK_OEM_4, 33},
        {VK_OEM_7, 39}, {VK_OEM_1, 41}, {VK_OEM_5, 42}, {VK_OEM_COMMA, 43},
        {VK_OEM_2, 44}, {VK_OEM_PERIOD, 47}, {VK_OEM_3, 50},
        {VK_RETURN, 36}, {VK_TAB, 48}, {VK_SPACE, 49}, {VK_BACK, 51},
        {VK_ESCAPE, 53}, {VK_CAPITAL, 57}, {VK_SNAPSHOT, 108},
        {VK_HOME, 115}, {VK_PRIOR, 116}, {VK_DELETE, 117}, {VK_END, 119}, {VK_NEXT, 121},
        {VK_LEFT, 123}, {VK_RIGHT, 124}, {VK_DOWN, 125}, {VK_UP, 126},
    };
    for (size_t i = 0; i < sizeof(kCases) / sizeof(kCases[0]); i++) {
        CHECK(hx_vk_to_ansi_keycode(kCases[i].vk) == kCases[i].kvk);
    }
    for (uint32_t i = 0; i < 20u; i++) {
        CHECK(hx_vk_to_ansi_keycode(VK_F1 + i) == kFkeyKvks[i]);
    }
    CHECK(hx_vk_to_ansi_keycode(VK_F16) == 106);
    CHECK(hx_vk_to_ansi_keycode(VK_F17) == 64);
    CHECK(hx_vk_to_ansi_keycode(VK_F18) == 79);
    CHECK(hx_vk_to_ansi_keycode(VK_F19) == 80);
    CHECK(hx_vk_to_ansi_keycode(VK_F20) == 90);

    // Unmapped, mask key 0xE8, modifiers, F21..F24, and out-of-range VKs.
    CHECK(hx_vk_to_ansi_keycode(0u) == -1);
    CHECK(hx_vk_to_ansi_keycode(0xE8u) == -1);
    CHECK(hx_vk_to_ansi_keycode(VK_F21) == -1);
    CHECK(hx_vk_to_ansi_keycode(VK_F24) == -1);
    CHECK(hx_vk_to_ansi_keycode(VK_LMENU) == -1);
    CHECK(hx_vk_to_ansi_keycode(VK_LWIN) == -1);
    CHECK(hx_vk_to_ansi_keycode(VK_LCONTROL) == -1);
    CHECK(hx_vk_to_ansi_keycode(256u) == -1);
    CHECK(hx_vk_to_ansi_keycode(UINT32_MAX) == -1);
}

static void test_mods_and_altgr(void) {
    CHECK(hx_vk_mod_bit(VK_LWIN)     == (1uLL << 0));
    CHECK(hx_vk_mod_bit(VK_RWIN)     == (1uLL << 1));
    CHECK(hx_vk_mod_bit(VK_LMENU)    == (1uLL << 2));
    CHECK(hx_vk_mod_bit(VK_RMENU)    == (1uLL << 3));
    CHECK(hx_vk_mod_bit(VK_LCONTROL) == (1uLL << 4));
    CHECK(hx_vk_mod_bit(VK_RCONTROL) == (1uLL << 5));
    CHECK(hx_vk_mod_bit(VK_LSHIFT)   == (1uLL << 6));
    CHECK(hx_vk_mod_bit(VK_RSHIFT)   == (1uLL << 7));
    CHECK(hx_vk_mod_bit(VK_MENU)     == (1uLL << 2));
    CHECK(hx_vk_mod_bit(VK_CONTROL)  == (1uLL << 4));
    CHECK(hx_vk_mod_bit(VK_SHIFT)    == (1uLL << 6));
    CHECK(hx_vk_mod_bit('A')         == 0u);
    CHECK(hx_vk_mod_bit(VK_CAPITAL)  == 0u);
    CHECK(hx_vk_mod_bit(0xE8u)       == 0u);

    CHECK(hx_win_is_altgr_fake_lctrl(VK_LCONTROL, 0x21Du) == true);
    CHECK(hx_win_is_altgr_fake_lctrl(VK_LCONTROL, 0x200u) == true);
    CHECK(hx_win_is_altgr_fake_lctrl(VK_LCONTROL, 0x1Du)  == false);
    CHECK(hx_win_is_altgr_fake_lctrl(VK_LCONTROL, 0x00u)  == false);
    CHECK(hx_win_is_altgr_fake_lctrl(VK_RCONTROL, 0x21Du) == false);
    CHECK(hx_win_is_altgr_fake_lctrl(VK_RMENU,    0x238u) == false);
    CHECK(hx_win_is_altgr_fake_lctrl('A',         0x21Eu) == false);
}

static void test_bare_mod_and_swallow(void) {
    CHECK(!hx_win_bare_mod_matches(0u, 0u));
    CHECK(!hx_win_bare_mod_matches(0u, 0x1FFu));

    // Left Alt exact: allowed=1<<2, exact=1<<2.
    uint64_t lopt = (1uLL << 2) | (1uLL << 18);
    CHECK(hx_win_bare_mod_matches(lopt, 1uLL << 2));
    CHECK(!hx_win_bare_mod_matches(lopt, 1uLL << 3));
    CHECK(!hx_win_bare_mod_matches(lopt, 0u));
    // Matches hotkey_mac.m: bare_mod_matches allows extra bits (wake filter).
    CHECK(hx_win_bare_mod_matches(lopt, (1uLL << 2) | (1uLL << 6)));

    // Both Opt: allowed=0x0C, exact=0x0C.
    uint64_t bopt = 0x0CuLL | (0x0CuLL << 16);
    CHECK(!hx_win_bare_mod_matches(bopt, 1uLL << 2));
    CHECK(!hx_win_bare_mod_matches(bopt, 1uLL << 3));
    CHECK(hx_win_bare_mod_matches(bopt, 0x0CuLL));

    // Any-side groups: Cmd=25, Opt=26, Ctrl=27, Shift=28.
    uint64_t any_cmd   = 0x03uLL | (1uLL << 25);
    uint64_t any_opt   = 0x0CuLL | (1uLL << 26);
    uint64_t any_ctrl  = 0x30uLL | (1uLL << 27);
    uint64_t any_shift = 0xC0uLL | (1uLL << 28);
    CHECK(hx_win_bare_mod_matches(any_cmd, 1uLL << 0) && hx_win_bare_mod_matches(any_cmd, 1uLL << 1));
    CHECK(!hx_win_bare_mod_matches(any_cmd, 1uLL << 2));
    CHECK(hx_win_bare_mod_matches(any_opt, 1uLL << 2) && hx_win_bare_mod_matches(any_opt, 1uLL << 3));
    CHECK(hx_win_bare_mod_matches(any_ctrl, 1uLL << 4) && hx_win_bare_mod_matches(any_ctrl, 1uLL << 5));
    CHECK(hx_win_bare_mod_matches(any_shift, 1uLL << 6) && hx_win_bare_mod_matches(any_shift, 1uLL << 7));
    CHECK(!hx_win_bare_mod_matches(any_shift, 0u));

    // Swallow chord: Ctrl+Alt+V (kVK 9), any-side Ctrl + any-side Opt.
    uint64_t ctrl_alt_v = (9uLL << 32) | (1uLL << 31) | any_ctrl | any_opt;
    CHECK(hx_win_swallow_chord_matches(ctrl_alt_v, 9, (1uLL << 4) | (1uLL << 2)));
    CHECK(hx_win_swallow_chord_matches(ctrl_alt_v, 9, (1uLL << 5) | (1uLL << 3)));
    CHECK(!hx_win_swallow_chord_matches(ctrl_alt_v, 9, 1uLL << 3)); // AltGr (RAlt only, fake LCtrl stripped)
    CHECK(!hx_win_swallow_chord_matches(ctrl_alt_v, 9, (1uLL << 4) | (1uLL << 2) | (1uLL << 6))); // extra Shift
    CHECK(!hx_win_swallow_chord_matches(ctrl_alt_v, 8, (1uLL << 4) | (1uLL << 2))); // wrong key
    CHECK(!hx_win_swallow_chord_matches(ctrl_alt_v & ~(1uLL << 31), 9, (1uLL << 4) | (1uLL << 2))); // invalid bit
    CHECK(!hx_win_swallow_chord_matches(ctrl_alt_v, -1, (1uLL << 4) | (1uLL << 2)));
    CHECK(!hx_win_swallow_chord_matches(ctrl_alt_v, 128, (1uLL << 4) | (1uLL << 2)));
    CHECK(!hx_win_swallow_chord_matches((176uLL << 32) | (1uLL << 31), 48, 0u)); // 8-bit keycode 176 must not alias Tab (48)

    // Win+Backtick (kVK 50, VK_OEM_3): any-side Win and left-only Win.
    CHECK(hx_vk_to_ansi_keycode(VK_OEM_3) == 50);
    uint64_t win_grave = (50uLL << 32) | (1uLL << 31) | any_cmd;
    CHECK(hx_win_swallow_chord_matches(win_grave, 50, 1uLL << 0));
    CHECK(hx_win_swallow_chord_matches(win_grave, 50, 1uLL << 1));
    CHECK(!hx_win_swallow_chord_matches(win_grave, 50, 0u));
    CHECK(!hx_win_swallow_chord_matches(win_grave, 50, (1uLL << 0) | (1uLL << 4)));
    uint64_t lwin_grave = (50uLL << 32) | (1uLL << 31) | (1uLL << 0) | (1uLL << 16);
    CHECK(hx_win_swallow_chord_matches(lwin_grave, 50, 1uLL << 0));
    CHECK(!hx_win_swallow_chord_matches(lwin_grave, 50, 1uLL << 1));
    CHECK(!hx_win_swallow_chord_matches(lwin_grave, 50, (1uLL << 0) | (1uLL << 1)));
    CHECK(!hx_win_swallow_chord_matches(lwin_grave, 50, 0u));

    // Shift+Win+Q (kVK 12): any-side Shift + any-side Win; reject missing Shift/Win or extra Ctrl.
    CHECK(hx_vk_to_ansi_keycode('Q') == 12);
    uint64_t shift_win_q = (12uLL << 32) | (1uLL << 31) | any_shift | any_cmd;
    CHECK(hx_win_swallow_chord_matches(shift_win_q, 12, (1uLL << 6) | (1uLL << 0)));
    CHECK(hx_win_swallow_chord_matches(shift_win_q, 12, (1uLL << 7) | (1uLL << 1)));
    CHECK(!hx_win_swallow_chord_matches(shift_win_q, 12, 1uLL << 0));
    CHECK(!hx_win_swallow_chord_matches(shift_win_q, 12, 1uLL << 6));
    CHECK(!hx_win_swallow_chord_matches(shift_win_q, 12, (1uLL << 6) | (1uLL << 0) | (1uLL << 4)));

    // PrintScreen (kVK 108, VK_SNAPSHOT): bare and with Win/Alt/Ctrl/Shift (distinct from F13 = 105).
    CHECK(hx_vk_to_ansi_keycode(VK_SNAPSHOT) == 108);
    CHECK(hx_vk_to_ansi_keycode(VK_SNAPSHOT) != hx_vk_to_ansi_keycode(VK_F13));
    uint64_t prtsc_bare = (108uLL << 32) | (1uLL << 31);
    CHECK(hx_win_swallow_chord_matches(prtsc_bare, 108, 0u));
    CHECK(!hx_win_swallow_chord_matches(prtsc_bare, 108, 1uLL << 0));
    CHECK(!hx_win_swallow_chord_matches(prtsc_bare, 108, 1uLL << 2));
    CHECK(!hx_win_swallow_chord_matches(prtsc_bare, 105, 0u));
    uint64_t prtsc_win = prtsc_bare | any_cmd;
    uint64_t prtsc_alt = prtsc_bare | any_opt;
    uint64_t prtsc_ctrl = prtsc_bare | any_ctrl;
    uint64_t prtsc_shift = prtsc_bare | any_shift;
    uint64_t prtsc_ctrl_shift = prtsc_bare | any_ctrl | any_shift;
    CHECK(hx_win_swallow_chord_matches(prtsc_win, 108, 1uLL << 0));
    CHECK(hx_win_swallow_chord_matches(prtsc_win, 108, 1uLL << 1));
    CHECK(!hx_win_swallow_chord_matches(prtsc_win, 108, 0u));
    CHECK(hx_win_swallow_chord_matches(prtsc_alt, 108, 1uLL << 2));
    CHECK(hx_win_swallow_chord_matches(prtsc_alt, 108, 1uLL << 3));
    CHECK(!hx_win_swallow_chord_matches(prtsc_alt, 108, (1uLL << 2) | (1uLL << 4)));
    CHECK(hx_win_swallow_chord_matches(prtsc_ctrl, 108, 1uLL << 4));
    CHECK(hx_win_swallow_chord_matches(prtsc_shift, 108, 1uLL << 6));
    CHECK(hx_win_swallow_chord_matches(prtsc_ctrl_shift, 108, (1uLL << 4) | (1uLL << 6)));
    CHECK(!hx_win_swallow_chord_matches(prtsc_ctrl_shift, 108, 1uLL << 4));

    // allowed == 0: F1..F20, PrintScreen (108), and Home/PageUp/End/PageDown (rejects 102/104/110/112, letters, arrows, FwdDel, and modified keys).
    for (int kc = 0; kc < 128; kc++) {
        bool is_bare = (kc == 108 || kc == 115 || kc == 116 || kc == 119 || kc == 121);
        for (int j = 0; j < 20; j++) { if (kFkeyKvks[j] == kc) { is_bare = true; break; } }
        uint64_t slot = ((uint64_t)kc << 32) | (1uLL << 31);
        CHECK(hx_win_swallow_chord_matches(slot, kc, 0u) == is_bare);
        CHECK(!hx_win_swallow_chord_matches(slot, kc, 1uLL << 6));
    }
}

static void test_bounds_and_guards(void) {
    uint64_t words[16] = {0};
    uint8_t buf[32] = {0};
    uint64_t seq = 123u;

    CHECK(hex_mac_hotkey_trusted() == 1u);
    CHECK(hex_mac_hotkey_is_active(0u) == 0u);
    CHECK(hex_mac_hotkey_is_active(0xdeadbeefuLL) == 0u);
    CHECK(hex_mac_hotkey_stop(0u) == 0u);
    CHECK(hex_mac_hotkey_stop(0xdeadbeefuLL) == 0u);
    CHECK(hex_mac_hotkey_set_active(0u, 1u) == 0u);
    CHECK(hex_mac_hotkey_set_aux_triggers(0u, 1u, 1u) == 0u);
    CHECK(hex_mac_hotkey_set_wake_filter(0u, 1u, 0u, 0u, 0u, 0u, 0u) == 0u);
    CHECK(hex_mac_hotkey_set_swallow_chords(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u) == 0u);
    CHECK(hex_mac_hotkey_reset_caps_lock(0u) == 0u);
    CHECK(hex_mac_hotkey_poll(0u, words, 16u) == 0u);
    CHECK(hex_mac_hotkey_poll(0xdeadbeefuLL, words, 16u) == 0u);
    CHECK(hex_mac_hotkey_poll(0u, NULL, 16u) == 0u);
    CHECK(hex_mac_hotkey_poll(0u, words, 0u) == 0u);
    CHECK(hex_mac_hotkey_poll(0u, words, 3u) == 0u);
    hex_mac_hotkey_set_picker_intercept(dummy_intercept);
    hex_mac_hotkey_set_picker_intercept(NULL);

    // Secure input: UIA password focus forces 1; otherwise tracks OpenInputDesktop.
    atomic_store(&g_stub_pw_focused, 1u);
    CHECK(hex_mac_hotkey_secure_input_active() == 1u);
    atomic_store(&g_stub_pw_focused, 0u);
    HDESK d = OpenInputDesktop(0u, FALSE, DESKTOP_READOBJECTS);
    uint64_t want_sec = d ? 0u : 1u;
    if (d) CloseDesktop(d);
    CHECK(hex_mac_hotkey_secure_input_active() == want_sec);

    // Pasteboard invalid-input guards (all return 0 BEFORE touching OpenClipboard).
    CHECK(hex_mac_win_pb_read_text(NULL, 0u) == 0u);
    CHECK(hex_mac_win_pb_read_text(NULL, 16u) == 0u);
    CHECK(hex_mac_win_pb_read_text(buf, 0u) == 0u);
    CHECK(hex_mac_win_pb_write_text(NULL, 4u, 0u, &seq, 1u) == 0u);
    const uint8_t nul_str[] = { 'a', 0, 'b' };
    const uint8_t bad_utf8[] = { 0xFFu, 0xFEu };
    CHECK(hex_mac_win_pb_write_text(nul_str, 3u, 0u, &seq, 1u) == 0u);
    CHECK(hex_mac_win_pb_write_text(bad_utf8, 2u, 0u, &seq, 1u) == 0u);
    CHECK(hex_mac_win_pb_write_text((const uint8_t *)"x", (64u * 1024u * 1024u) + 1u, 0u, &seq, 1u) == 0u);
    CHECK(seq == 123u);

    CHECK(hex_mac_win_pb_write_file(NULL, 0u) == 0u);
    CHECK(hex_mac_win_pb_write_file(NULL, 5u) == 0u);
    CHECK(hex_mac_win_pb_write_file((const uint8_t *)"", 0u) == 0u);
    CHECK(hex_mac_win_pb_write_file(nul_str, 3u) == 0u);
    CHECK(hex_mac_win_pb_write_file(bad_utf8, 2u) == 0u);
    CHECK(hex_mac_win_pb_write_file((const uint8_t *)"x", 32768u) == 0u);
    CHECK(hex_mac_win_pb_write_file((const uint8_t *)"NUL", 3u) == 0u);
    CHECK(hex_mac_win_pb_write_file((const uint8_t *)"C:\\Windows", 10u) == 0u);
    CHECK(hex_mac_win_pb_write_file((const uint8_t *)"C:\\__blood_hex_no_such_file_99999.png", 37u) == 0u);

    CHECK(hex_mac_win_pb_snap_drop(0u) == 0u);
    CHECK(hex_mac_win_pb_snap_drop(0xdeadbeefuLL) == 0u);
    CHECK(hex_mac_win_pb_snap_restore(0u, 0u) == 0u);
    CHECK(hex_mac_win_pb_snap_restore(0xdeadbeefuLL, 0u) == 0u);

    // SendInput guards (never reach SendInput).
    CHECK(hex_mac_win_send_chord(3u, 0u) == 0u);
    CHECK(hex_mac_win_send_chord(99u, 1u) == 0u);
    atomic_store(&g_stub_elevated, true);
    CHECK(hex_mac_win_send_chord(0u, 0u) == 0u);
    CHECK(hex_mac_win_send_chord(0u, 1u) == 0u);
    CHECK(hex_mac_win_send_chord(1u, 0u) == 0u);
    CHECK(hex_mac_win_send_chord(2u, 0u) == 0u);
    atomic_store(&g_stub_elevated, false);
}

static bool raw_open_cb(void) {
    for (int i = 0; i < 20; i++) { if (OpenClipboard(NULL)) return true; Sleep(15); }
    return false;
}

static bool raw_put_cb(UINT fmt, const void *data, size_t len) {
    HGLOBAL h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, len ? len : 1u);
    if (!h) return false;
    if (len && data) { void *p = GlobalLock(h); if (!p) { GlobalFree(h); return false; } memcpy(p, data, len); GlobalUnlock(h); }
    if (!SetClipboardData(fmt, h)) { GlobalFree(h); return false; }
    return true;
}

static bool raw_read_cb(UINT fmt, uint8_t **out, size_t *out_len) {
    if (!raw_open_cb()) return false;
    HANDLE h = GetClipboardData(fmt);
    SIZE_T sz = h ? GlobalSize(h) : 0u;
    const void *p = (h && sz > 0u) ? GlobalLock(h) : NULL;
    bool ok = false;
    if (p) {
        *out = (uint8_t *)malloc((size_t)sz);
        if (*out) { memcpy(*out, p, (size_t)sz); *out_len = (size_t)sz; ok = true; }
        GlobalUnlock(h);
    }
    CloseClipboard();
    return ok;
}

static void test_live_clipboard(void) {
    UINT cf_excl = RegisterClipboardFormatW(L"ExcludeClipboardContentFromMonitorProcessing");
    UINT cf_hist = RegisterClipboardFormatW(L"CanIncludeInClipboardHistory");
    UINT cf_cloud = RegisterClipboardFormatW(L"CanUploadToCloudClipboard");
    UINT cf_ign = RegisterClipboardFormatW(L"Clipboard Viewer Ignore");
    UINT cf_1p = RegisterClipboardFormatW(L"com.agilebits.onepassword.secret");
    UINT cf_fgd = RegisterClipboardFormatW(L"FileGroupDescriptorW");
    UINT cf_png = RegisterClipboardFormatW(L"PNG");
    UINT cf_big = RegisterClipboardFormatW(L"BloodHexTestBlob");
    UINT cf_tok = RegisterClipboardFormatW(L"BloodHex.RestoreToken");

    uint64_t saved_orig = hex_mac_win_pb_snap_capture();
    uint8_t buf[256];
    uint64_t seq = 0u;

    // 1. Empty clipboard -> valid handle > 0; restore clears transient text back to empty.
    CHECK(raw_open_cb()); EmptyClipboard(); CloseClipboard();
    uint64_t empty_snap = hex_mac_win_pb_snap_capture();
    CHECK(empty_snap > 0u);
    CHECK(hex_mac_win_pb_write_text((const uint8_t *)"transient", 9u, 1u, &seq, 1u) == 1u);
    CHECK(seq == (uint64_t)GetClipboardSequenceNumber());
    CHECK(IsClipboardFormatAvailable(cf_excl));
    CHECK(IsClipboardFormatAvailable(cf_hist));
    CHECK(IsClipboardFormatAvailable(cf_cloud));
    CHECK(!IsClipboardFormatAvailable(cf_tok)); // transient writes never carry a restore token
    CHECK(hex_mac_win_pb_is_secret() == 1u);
    CHECK(hex_mac_win_pb_read_text(buf, sizeof(buf)) == 0u);
    CHECK(hex_mac_win_pb_snap_capture() == 0u);
    CHECK(hex_mac_win_pb_snap_restore(empty_snap, seq) == 1u);
    CHECK(hex_mac_win_pb_snap_drop(empty_snap) == 0u); // consumed
    CHECK(CountClipboardFormats() == 0);

    // 2. UTF-8 text + safe-prefix truncation + round-trip + Win+V markers + back-to-back restore.
    const char *msg = "hello caf\xC3\xA9 \xF0\x9F\x8E\xA4";
    size_t mlen = strlen(msg);
    CHECK(hex_mac_win_pb_write_text((const uint8_t *)msg, mlen, 0u, &seq, 1u) == 1u);
    CHECK(seq == (uint64_t)GetClipboardSequenceNumber());
    CHECK(!IsClipboardFormatAvailable(cf_excl));
    CHECK(!IsClipboardFormatAvailable(cf_tok));
    CHECK(hex_mac_win_pb_is_secret() == 0u);
    CHECK(hex_mac_win_pb_read_text(buf, sizeof(buf)) == mlen && memcmp(buf, msg, mlen) == 0);
    // Truncate inside 2-byte e-acute (index 9..10) -> must stop at 9.
    CHECK(hex_mac_win_pb_read_text(buf, 10u) == 9u && memcmp(buf, "hello caf", 9u) == 0);

    uint64_t tsnap = hex_mac_win_pb_snap_capture();
    CHECK(tsnap > 0u);
    CHECK(hex_mac_win_pb_write_text((const uint8_t *)"dict1", 5u, 1u, &seq, 1u) == 1u);
    CHECK(hex_mac_win_pb_snap_restore(tsnap, seq) == 1u);
    CHECK(IsClipboardFormatAvailable(cf_excl) && IsClipboardFormatAvailable(cf_hist) && IsClipboardFormatAvailable(cf_cloud));
    uint8_t *hv = NULL, *cv = NULL; size_t hvl = 0u, cvl = 0u;
    CHECK(raw_read_cb(cf_hist, &hv, &hvl) && hvl >= 4u && *(const DWORD *)hv == 0u); free(hv);
    CHECK(raw_read_cb(cf_cloud, &cv, &cvl) && cvl >= 4u && *(const DWORD *)cv == 0u); free(cv);
    uint8_t *tok1 = NULL, *tok2 = NULL; size_t tok1_l = 0u, tok2_l = 0u;
    CHECK(raw_read_cb(cf_tok, &tok1, &tok1_l) && tok1_l == 16u);
    // Own restore stays readable and snapshot-safe for a second back-to-back dictation.
    CHECK(hex_mac_win_pb_is_secret() == 0u);
    CHECK(hex_mac_win_pb_read_text(buf, sizeof(buf)) == mlen && memcmp(buf, msg, mlen) == 0);
    uint64_t tsnap2 = hex_mac_win_pb_snap_capture();
    CHECK(tsnap2 > 0u);
    CHECK(hex_mac_win_pb_write_text((const uint8_t *)"dict2", 5u, 1u, &seq, 1u) == 1u);
    CHECK(hex_mac_win_pb_snap_restore(tsnap2, seq) == 1u);
    CHECK(raw_read_cb(cf_tok, &tok2, &tok2_l) && tok2_l == 16u);
    CHECK(tok1 && tok2 && memcmp(tok1, tok2, 16u) != 0); // fresh GUID per restore
    CHECK(hex_mac_win_pb_is_secret() == 0u);
    uint64_t tsnap3 = hex_mac_win_pb_snap_capture();
    CHECK(tsnap3 > 0u && hex_mac_win_pb_snap_drop(tsnap3) == 1u);

    // Missing, wrong-size, mismatched, and replayed restore tokens all fail closed.
    uint8_t fake_tok[16] = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16 };
    uint8_t one_b = 0u;
    CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"pw", 6u); raw_put_cb(cf_excl, &one_b, 1u); CloseClipboard();
    CHECK(hex_mac_win_pb_is_secret() == 1u && hex_mac_win_pb_snap_capture() == 0u);
    CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"pw", 6u); raw_put_cb(cf_excl, &one_b, 1u); raw_put_cb(cf_tok, fake_tok, 16u); CloseClipboard();
    CHECK(hex_mac_win_pb_is_secret() == 1u && hex_mac_win_pb_snap_capture() == 0u);
    CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"pw", 6u); raw_put_cb(cf_excl, &one_b, 1u); raw_put_cb(cf_tok, fake_tok, 8u); CloseClipboard();
    CHECK(hex_mac_win_pb_is_secret() == 1u && hex_mac_win_pb_snap_capture() == 0u);
    if (tok2) {
        CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"pw", 6u); raw_put_cb(cf_excl, &one_b, 1u); raw_put_cb(cf_tok, tok2, 16u); CloseClipboard();
        CHECK(hex_mac_win_pb_is_secret() == 1u && hex_mac_win_pb_snap_capture() == 0u);
    }
    free(tok1); free(tok2);

    // 3. Sequence-mismatch fail-closed (user copied something else before restore).
    CHECK(hex_mac_win_pb_write_text((const uint8_t *)"before", 6u, 0u, NULL, 0u) == 1u);
    uint64_t msnap = hex_mac_win_pb_snap_capture();
    CHECK(msnap > 0u);
    CHECK(hex_mac_win_pb_write_text((const uint8_t *)"dict", 4u, 1u, &seq, 1u) == 1u);
    CHECK(hex_mac_win_pb_write_text((const uint8_t *)"user-new", 8u, 0u, NULL, 0u) == 1u);
    CHECK(hex_mac_win_pb_snap_restore(msnap, seq) == 0u);
    CHECK(hex_mac_win_pb_snap_drop(msnap) == 0u); // still consumed
    CHECK(hex_mac_win_pb_read_text(buf, sizeof(buf)) == 8u && memcmp(buf, "user-new", 8u) == 0);

    // 4. Secret & promise & >16 MiB fail-closed.
    DWORD zero = 0u, one = 1u;
    CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"pw", 6u); raw_put_cb(cf_ign, &zero, 1u); CloseClipboard();
    CHECK(hex_mac_win_pb_is_secret() == 1u && hex_mac_win_pb_snap_capture() == 0u);
    CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"pw", 6u); raw_put_cb(cf_1p, &zero, 1u); CloseClipboard();
    CHECK(hex_mac_win_pb_is_secret() == 1u && hex_mac_win_pb_snap_capture() == 0u);
    CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"pw", 6u); raw_put_cb(cf_hist, &zero, 4u); CloseClipboard();
    CHECK(hex_mac_win_pb_is_secret() == 1u && hex_mac_win_pb_snap_capture() == 0u);
    CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"ok", 6u); raw_put_cb(cf_hist, &one, 4u); CloseClipboard();
    CHECK(hex_mac_win_pb_is_secret() == 0u);
    // Promise format placed AFTER CF_UNICODETEXT is still rejected by pre-scan.
    CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_UNICODETEXT, L"ok", 6u); raw_put_cb(cf_fgd, &zero, 4u); CloseClipboard();
    CHECK(hex_mac_win_pb_snap_capture() == 0u);
    // 10 MiB CF_DIBV5 (2048x1280 BGRA) must fit under 16 MiB (synthesized CF_DIB skipped).
    size_t d10_px = 2048u * 1280u * 4u, d10_sz = sizeof(BITMAPV5HEADER) + d10_px;
    uint8_t *d10 = (uint8_t *)calloc(1u, d10_sz);
    if (d10) {
        *(BITMAPV5HEADER *)d10 = (BITMAPV5HEADER){
            .bV5Size = (DWORD)sizeof(BITMAPV5HEADER), .bV5Width = 2048, .bV5Height = 1280,
            .bV5Planes = 1u, .bV5BitCount = 32u, .bV5Compression = BI_BITFIELDS, .bV5SizeImage = (DWORD)d10_px,
            .bV5RedMask = 0x00FF0000u, .bV5GreenMask = 0x0000FF00u, .bV5BlueMask = 0x000000FFu,
            .bV5AlphaMask = 0xFF000000u, .bV5CSType = 0x73524742u, .bV5Intent = 4u,
        };
        CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(CF_DIBV5, d10, d10_sz); CloseClipboard();
        CHECK(IsClipboardFormatAvailable(CF_DIB)); // synthesized by Windows
        uint64_t dsnap = hex_mac_win_pb_snap_capture();
        CHECK(dsnap > 0u);
        CHECK(hex_mac_win_pb_write_text((const uint8_t *)"tmp", 3u, 1u, &seq, 1u) == 1u);
        CHECK(hex_mac_win_pb_snap_restore(dsnap, seq) == 1u);
        CHECK(IsClipboardFormatAvailable(CF_DIBV5) && IsClipboardFormatAvailable(CF_DIB));
        free(d10);
    }
    size_t big_sz = (16u * 1024u * 1024u) + 64u;
    uint8_t *big = (uint8_t *)calloc(1u, big_sz);
    if (big) {
        CHECK(raw_open_cb()); EmptyClipboard(); raw_put_cb(cf_big, big, big_sz); CloseClipboard();
        CHECK(hex_mac_win_pb_snap_capture() == 0u);
        free(big);
    }

    // 5. PNG write_file (CF_HDROP + PNG + bottom-up CF_DIBV5) and exact image round-trip.
    wchar_t tdir[MAX_PATH], tpng[MAX_PATH];
    DWORD tlen = GetTempPathW(MAX_PATH, tdir);
    CHECK(tlen > 0u && tlen < MAX_PATH - 40u);
    swprintf(tpng, MAX_PATH, L"%sblood_hex_test_%lu.png", tdir, (unsigned long)GetCurrentProcessId());
    HANDLE hf = CreateFileW(tpng, GENERIC_WRITE, 0u, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    CHECK(hf != INVALID_HANDLE_VALUE);
    if (hf != INVALID_HANDLE_VALUE) {
        DWORD wr = 0u;
        CHECK(WriteFile(hf, kTestPng, (DWORD)sizeof(kTestPng), &wr, NULL) && wr == sizeof(kTestPng));
        CloseHandle(hf);
        uint8_t p8[MAX_PATH * 3];
        uint64_t p8len = hx_wide_to_utf8_out(tpng, p8, sizeof(p8));
        CHECK(hex_mac_win_pb_write_file(p8, p8len) == 1u);
        CHECK(IsClipboardFormatAvailable(CF_HDROP));
        CHECK(IsClipboardFormatAvailable(cf_png));
        CHECK(IsClipboardFormatAvailable(CF_DIBV5));
        CHECK(!IsClipboardFormatAvailable(CF_UNICODETEXT));

        uint64_t isnap = hex_mac_win_pb_snap_capture();
        CHECK(isnap > 0u);
        CHECK(hex_mac_win_pb_write_text((const uint8_t *)"over-image", 10u, 1u, &seq, 1u) == 1u);
        CHECK(hex_mac_win_pb_snap_restore(isnap, seq) == 1u);
        CHECK(!IsClipboardFormatAvailable(CF_UNICODETEXT)); // never turned image into text
        CHECK(IsClipboardFormatAvailable(CF_HDROP) && IsClipboardFormatAvailable(cf_png) && IsClipboardFormatAvailable(CF_DIBV5));

        uint8_t *png_out = NULL, *dib_out = NULL, *hd_out = NULL;
        size_t png_l = 0u, dib_l = 0u, hd_l = 0u;
        CHECK(raw_read_cb(cf_png, &png_out, &png_l) && png_l >= sizeof(kTestPng)
              && memcmp(png_out, kTestPng, sizeof(kTestPng)) == 0);
        CHECK(raw_read_cb(CF_DIBV5, &dib_out, &dib_l) && dib_l >= sizeof(BITMAPV5HEADER) + 16u);
        if (dib_out && dib_l >= sizeof(BITMAPV5HEADER) + 16u) {
            const BITMAPV5HEADER *hdr = (const BITMAPV5HEADER *)dib_out;
            const uint8_t *px = dib_out + sizeof(BITMAPV5HEADER);
            CHECK(hdr->bV5Width == 2 && hdr->bV5Height == 2 && hdr->bV5BitCount == 32);
            CHECK(hdr->bV5Compression == BI_BITFIELDS && hdr->bV5CSType == 0x73524742u && hdr->bV5Intent == 4u);
            // Bottom-up row 0 is PNG bottom row in BGRA: blue (255,0,0,255), (64,32,16,128).
            static const uint8_t kWant[16] = {
                255, 0, 0, 255,   64, 32, 16, 128,
                0, 0, 255, 255,   0, 255, 0, 255,
            };
            CHECK(memcmp(px, kWant, 16u) == 0);
        }
        CHECK(raw_read_cb(CF_HDROP, &hd_out, &hd_l) && hd_l >= sizeof(DROPFILES) + 4u);
        if (hd_out && hd_l >= sizeof(DROPFILES) + 4u) {
            const DROPFILES *df = (const DROPFILES *)hd_out;
            CHECK(df->fWide == TRUE && df->pFiles == sizeof(DROPFILES));
            const wchar_t *wp = (const wchar_t *)(hd_out + df->pFiles);
            size_t wl = wcslen(wp);
            CHECK(_wcsicmp(wp, tpng) == 0 && wp[wl + 1u] == L'\0');
        }
        free(png_out); free(dib_out); free(hd_out);
        // Reject file symlinks (reparse points) when the OS allows creating one.
        wchar_t tlnk[MAX_PATH];
        swprintf(tlnk, MAX_PATH, L"%sblood_hex_link_%lu.png", tdir, (unsigned long)GetCurrentProcessId());
        if (CreateSymbolicLinkW(tlnk, tpng, 0x2u /* ALLOW_UNPRIVILEGED_CREATE */)) {
            uint8_t l8[MAX_PATH * 3];
            uint64_t l8len = hx_wide_to_utf8_out(tlnk, l8, sizeof(l8));
            CHECK(hex_mac_win_pb_write_file(l8, l8len) == 0u);
            DeleteFileW(tlnk);
        }
        DeleteFileW(tpng);
    }

    if (saved_orig > 0u) (void)hex_mac_win_pb_snap_restore(saved_orig, 0u);
    else if (raw_open_cb()) { EmptyClipboard(); CloseClipboard(); }
}

static void test_live_hook(void) {
    uint64_t words[16] = {0};
    uint64_t h1 = hex_mac_hotkey_start();
    CHECK(h1 > 0u);
    CHECK(hex_mac_hotkey_is_active(h1) == 1u);
    CHECK(hex_mac_hotkey_set_active(h1, 1u) == 1u);
    CHECK(hex_mac_hotkey_set_active(h1, 0u) == 1u);
    CHECK(hex_mac_hotkey_set_aux_triggers(h1, 1u, 1u) == 1u);
    CHECK(hex_mac_hotkey_set_aux_triggers(h1, 0u, 0u) == 1u);
    CHECK(hex_mac_hotkey_set_wake_filter(h1, 0u, 0u, 0u, 0u, 0u, (1uLL << 2) | (1uLL << 18)) == 1u);
    CHECK(hex_mac_hotkey_set_swallow_chords(h1, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u) == 1u);
    CHECK(hex_mac_hotkey_poll(h1, NULL, 16u) == 0u);
    CHECK(hex_mac_hotkey_poll(h1, words, 3u) == 0u);
    // Overlapping start/stop (matches src/live/hotkeys.blood tap-upgrade path).
    uint64_t h2 = hex_mac_hotkey_start();
    CHECK(h2 > 0u && h2 != h1);
    CHECK(hex_mac_hotkey_is_active(h1) == 1u && hex_mac_hotkey_is_active(h2) == 1u);
    CHECK(hex_mac_hotkey_stop(h1) == 1u);
    CHECK(hex_mac_hotkey_is_active(h1) == 0u && hex_mac_hotkey_is_active(h2) == 1u);
    CHECK(hex_mac_hotkey_stop(h1) == 0u);
    CHECK(hex_mac_hotkey_stop(h2) == 1u);
    CHECK(hex_mac_hotkey_is_active(h2) == 0u);
}

int main(int argc, char **argv) {
    bool live_cb = false, live_hk = false;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--live-clipboard") == 0) live_cb = true;
        else if (strcmp(argv[i], "--live-hook") == 0) live_hk = true;
        else { fprintf(stderr, "unknown arg: %s\n", argv[i]); return 2; }
    }
    test_vk_mapping();
    test_mods_and_altgr();
    test_bare_mod_and_swallow();
    test_bounds_and_guards();
    if (live_cb) test_live_clipboard();
    if (live_hk) test_live_hook();
    printf("test_input_win: %d checks, %d failed (live_clipboard=%d, live_hook=%d)\n",
           g_checks, g_fails, live_cb ? 1 : 0, live_hk ? 1 : 0);
    return g_fails == 0 ? 0 : 1;
}
