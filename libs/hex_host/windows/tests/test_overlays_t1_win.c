// Standalone C11 test + offscreen PNG renderer for Windows 11 Tier-1 overlays:
// glass_win.h, paste_picker_win.c, and meeting_capsule_win.c.
// Default run is strictly headless (never calls ShowWindow, never installs global hooks).
// Pass --out <dir> to render real production-draw PNGs (dark/light, 100%/150% DPI).
// Pass --live-show <ms> ONLY on a dedicated test machine (never on an active desktop).
#define HEX_WIN_OVERLAY_TEST 1
#include "../paste_picker_win.c"
#include "../meeting_capsule_win.c"
static inline void mc_draw(McState *st, HgGfx *g, float win_w, float win_h, float dpi, bool shadow) {
    mc_draw_ex(st, g, win_w, win_h, dpi, shadow, false, false);
}

#include <assert.h>
#include <limits.h>

#ifndef HEX_TEST_WITH_RUNTIME_WIN
static int  g_stub_inits = 0, g_stub_wakes = 0;
static bool g_stub_dark = true;
static hex_mac_key_intercept_fn g_stub_intercept = NULL;

void hx_win_init_once(void) { g_stub_inits++; }
void hex_mac_wake_ui(void) { g_stub_wakes++; }
bool hx_win_apps_use_dark_theme(void) { return g_stub_dark; }
void hex_mac_hotkey_set_picker_intercept(hex_mac_key_intercept_fn fn) { g_stub_intercept = fn; }

wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) return (wchar_t *)calloc(1, sizeof(wchar_t));
    if (!src || len > (uint64_t)INT_MAX || memchr(src, 0, (size_t)len)) return NULL;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (n <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc(((size_t)n + 1u) * sizeof(wchar_t));
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, n) != n) { free(w); return NULL; }
    w[n] = L'\0';
    return w;
}
#endif

static int g_checks = 0;
#define CHECK(expr) do { \
    g_checks++; \
    if (!(expr)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #expr); exit(1); } \
} while (0)

// ---- WIC PNG writer & wallpaper compositor (premultiplied BGRA -> opaque BGRA) ----
static bool save_png_bgra(const wchar_t *path, const uint8_t *bgra, UINT w, UINT h) {
    IWICImagingFactory *fac = NULL; IWICStream *stm = NULL; IWICBitmapEncoder *enc = NULL;
    IWICBitmapFrameEncode *frm = NULL; IPropertyBag2 *bag = NULL;
    WICPixelFormatGUID fmt = GUID_WICPixelFormat32bppBGRA;
    bool ok = false;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateStream(fac, &stm)) &&
        SUCCEEDED(IWICStream_InitializeFromFilename(stm, path, GENERIC_WRITE)) &&
        SUCCEEDED(IWICImagingFactory_CreateEncoder(fac, &GUID_ContainerFormatPng, NULL, &enc)) &&
        SUCCEEDED(IWICBitmapEncoder_Initialize(enc, (IStream *)stm, WICBitmapEncoderNoCache)) &&
        SUCCEEDED(IWICBitmapEncoder_CreateNewFrame(enc, &frm, &bag)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Initialize(frm, bag)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetSize(frm, w, h)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetPixelFormat(frm, &fmt)) &&
        IsEqualGUID(&fmt, &GUID_WICPixelFormat32bppBGRA) &&
        SUCCEEDED(IWICBitmapFrameEncode_WritePixels(frm, h, w * 4u, w * h * 4u, (BYTE *)bgra)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Commit(frm)) &&
        SUCCEEDED(IWICBitmapEncoder_Commit(enc))) ok = true;
    if (bag) IPropertyBag2_Release(bag);
    if (frm) IWICBitmapFrameEncode_Release(frm);
    if (enc) IWICBitmapEncoder_Release(enc);
    if (stm) IWICStream_Release(stm);
    if (fac) IWICImagingFactory_Release(fac);
    return ok;
}

// Soft Windows 11 Bloom-inspired gradient backdrop so translucency, shadows, and rims read honestly.
static void fill_backdrop(uint8_t *dst, int w, int h, bool dark) {
    for (int y = 0; y < h; y++) {
        float v = (float)y / (float)(h > 1 ? h - 1 : 1);
        for (int x = 0; x < w; x++) {
            float u = (float)x / (float)(w > 1 ? w - 1 : 1);
            float g1 = expf(-((u - 0.28f) * (u - 0.28f) * 6.0f + (v - 0.35f) * (v - 0.35f) * 5.0f));
            float g2 = expf(-((u - 0.78f) * (u - 0.78f) * 7.0f + (v - 0.72f) * (v - 0.72f) * 6.0f));
            float r, g, b;
            if (dark) {
                r = 18.0f + 16.0f * u + 28.0f * g1 + 42.0f * g2;
                g = 24.0f + 18.0f * v + 68.0f * g1 + 36.0f * g2;
                b = 42.0f + 26.0f * (1.0f - v) + 120.0f * g1 + 92.0f * g2;
            } else {
                r = 212.0f + 18.0f * u - 26.0f * g1 + 16.0f * g2;
                g = 222.0f + 12.0f * (1.0f - v) - 8.0f * g1 + 4.0f * g2;
                b = 238.0f + 10.0f * v + 14.0f * g1 - 12.0f * g2;
            }
            uint8_t *p = dst + ((size_t)y * w + x) * 4u;
            p[0] = (uint8_t)hg_clampf(b, 0, 255); p[1] = (uint8_t)hg_clampf(g, 0, 255);
            p[2] = (uint8_t)hg_clampf(r, 0, 255); p[3] = 255;
        }
    }
}
static void blit_pbgra(uint8_t *dst, int dw, int dh, const HgSurface *src, int ox, int oy) {
    for (int y = 0; y < src->h; y++) {
        int dy = oy + y; if (dy < 0 || dy >= dh) continue;
        for (int x = 0; x < src->w; x++) {
            int dx = ox + x; if (dx < 0 || dx >= dw) continue;
            const uint8_t *s = src->bits + ((size_t)y * src->w + x) * 4u;
            uint8_t *d = dst + ((size_t)dy * dw + dx) * 4u;
            uint32_t ia = 255u - s[3];
            uint32_t b = s[0] + (d[0] * ia + 127u) / 255u;
            uint32_t g = s[1] + (d[1] * ia + 127u) / 255u;
            uint32_t r = s[2] + (d[2] * ia + 127u) / 255u;
            d[0] = (uint8_t)(b > 255 ? 255 : b); d[1] = (uint8_t)(g > 255 ? 255 : g);
            d[2] = (uint8_t)(r > 255 ? 255 : r); d[3] = 255;
        }
    }
}

// ---- Unit tests ----
static void test_glass_helpers(void) {
    CHECK(fabs(hg_unit(-1.0)) < 1e-9 && fabs(hg_unit(2.0) - 1.0) < 1e-9);
    CHECK(fabs(hg_ease(0.5) - 0.5) < 1e-9);
    CHECK(hg_inner_r(22.0f, 6.0f) == 16.0f && hg_inner_r(4.0f, 8.0f) == 0.0f);
    HgTrack tr = hg_from(0.0, 1.0);
    for (int i = 0; i < 240; i++) (void)hg_step(&tr, HG_C_ENTER, 1.0 / 120.0, 0.001);
    CHECK(tr.x == 1.0 && tr.v == 0.0 && !hg_step(&tr, HG_C_ENTER, 0.008, 0.001));
    HgTrack crit = hg_from(10.0, 0.0);
    for (int i = 0; i < 240; i++) (void)hg_step(&crit, (HgCurve){ 0.20, 0.0 }, 1.0 / 120.0, 0.001);
    CHECK(crit.x == 0.0 && crit.v == 0.0);

    HgGfx g = { 0 }; HgSurface s = { 0 };
    CHECK(hg_gfx_ensure(&g));
    CHECK(g.ui_font && g.icon_font);
    CHECK(!hg_surf_ensure(&s, 0, 10) && !hg_surf_ensure(&s, 9000, 10));
    CHECK(hg_surf_ensure(&s, 120, 60));
    CHECK(hg_gfx_begin(&g, &s, 96.0f));
    hg_draw_glass_pill(&g, hg_rc(10, 10, 100, 40), 20, true, true, 0.2f);
    hg_draw_glass_rim(&g, hg_rc(10, 10, 100, 40), 20, true, 1.0f);
    CHECK(hg_gfx_end(&g));
    // Verify center pixel is non-transparent and corner pixel stays transparent.
    CHECK(s.bits[(30 * 120 + 60) * 4 + 3] > 200);
    CHECK(s.bits[3] == 0);
    hg_surf_free(&s);
    hg_gfx_free(&g);
}

static void test_paste_picker_contract(void) {
    uint64_t out[2] = { 99, 99 };
    CHECK(hex_mac_paste_picker_open(NULL, 10, 0) == 0);
    CHECK(hex_mac_paste_picker_open((const uint8_t *)"", 0, 0) == 0);
    CHECK(hex_mac_paste_picker_open((const uint8_t *)"x", PP_MAX_TSV + 1u, 0) == 0);
    CHECK(hex_mac_paste_picker_open((const uint8_t *)"0\t1\tbad\n", 8, 0) == 0);
    CHECK(hex_mac_paste_picker_is_open() == 0);
    CHECK(hex_mac_paste_picker_poll(NULL, 2) == 0);
    CHECK(hex_mac_paste_picker_poll(out, 1) == 0);
    CHECK(hex_mac_paste_picker_poll(out, 2) == 0 && out[0] == 0 && out[1] == 0);

    // Escapes, embedded NUL in previewPath, 6-col day inference, kind clamping, has_raw.
    const char esc_tsv[] =
        "0\t1\tLine1\\nLine2\\tTab\\\\Slash\tjust now\t\tHello there\tToday\thello um there\tVS Code\t2.1 s\t1000\n"
        "1\t2\tshot.png\t1m ago\tC:\\bad\0path.png\t\tToday\t\t\t12 KB\t900\n"
        "2\t3\tclip.mp4\t2m ago\tC:\\x\\clip.mp4\t\tToday\t\t\t1.2 MB\t800\n"
        "3\t4\tFix glass rim\t3m ago\t\tFix glass rim\tToday\t\tEdge\t4.0 s\t700\n"
        "9\t5\tPlain six col\t1d ago\t\tPlain six col\n";
    PpState st; memset(&st, 0, sizeof(st));
    CHECK(pp_parse_tsv(&st, (const uint8_t *)esc_tsv, sizeof(esc_tsv) - 1u, true) == 5);
    CHECK(wcscmp(st.rows[0].title, L"Line1\nLine2\tTab\\Slash") == 0);
    CHECK(wcscmp(st.rows[0].disp_title, L"Line1 Line2 Tab\\Slash") == 0);
    CHECK(st.rows[0].has_raw == true);
    CHECK(st.rows[1].preview_path[0] == L'\0');
    CHECK(st.rows[4].kind == 0 && wcscmp(st.rows[4].day_label, L"Yesterday") == 0 && !st.rows[4].has_raw);
    pp_clear_rows(&st);

    // PP_MAX_ROWS cap (140 -> 128).
    char *big = (char *)calloc(1, 140 * 32);
    CHECK(big != NULL);
    for (int i = 0; i < 140; i++) strcat(big, "0\t1\tHi\tjust now\t\tHi\n");
    CHECK(pp_parse_tsv(&st, (const uint8_t *)big, strlen(big), true) == PP_MAX_ROWS);
    free(big); pp_clear_rows(&st);

    // Open, scope/query filter preserving orig_idx, raw toggle, keyboard nav, empty guard, hotkey intercept.
    const char *tsv =
        "0\t1\tFirst dictation\tjust now\t\tHello there\tToday\thello um there\tNotes\t\t0\n"
        "1\t2\tshot.png\t1m ago\t\t\tToday\t\t\t12 KB\t0\n"
        "2\t3\tclip.mp4\t2m ago\t\t\tToday\t\t\t1.2 MB\t0\n"
        "3\t4\tFix glass rim\t3m ago\t\tFix glass rim\tToday\t\tEdge\t4.0 s\t0\n";
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    g_stub_wakes = 0;
#endif
    CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0) == 1);
    CHECK(hex_mac_paste_picker_is_open() == 1 && g_pp_hwnd != NULL && !IsWindowVisible(g_pp_hwnd));
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    CHECK(g_stub_intercept != NULL);
#endif
    CHECK(SendMessageW(g_pp_hwnd, WM_MOUSEACTIVATE, 0, 0) == MA_NOACTIVATE);
    CHECK(g_pp.scope_n == 5);

    // Theme + DPI messages.
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    g_stub_dark = false;
    (void)SendMessageW(g_pp_hwnd, WM_SETTINGCHANGE, 0, (LPARAM)L"ImmersiveColorSet");
    CHECK(g_pp.dark == false);
    g_stub_dark = true;
#endif
    (void)SendMessageW(g_pp_hwnd, WM_DPICHANGED, MAKEWPARAM(144, 144), 0);
    CHECK(fabsf(g_pp.dpi - 144.0f) < 0.1f);

    // Tab toggles Cleaned -> Raw; Ctrl+C emits 6 (copy raw) and stays open.
    CHECK(pp_handle_vk(&g_pp, VK_TAB, false, false) && g_pp.show_raw);
    CHECK(pp_handle_vk(&g_pp, 'C', true, false));
    CHECK(hex_mac_paste_picker_poll(out, 2) == 6u && out[0] == 6u && out[1] == 0u);
    CHECK(hex_mac_paste_picker_is_open() == 1 && g_pp.copied);

    // Enter while Raw emits 5 (paste raw) and closes.
    CHECK(pp_handle_vk(&g_pp, VK_RETURN, false, false));
    CHECK(hex_mac_paste_picker_poll(out, 2) == 5u && out[1] == 0u);
    CHECK(hex_mac_paste_picker_is_open() == 0);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    CHECK(g_stub_intercept == NULL);
#endif

    // Scope filter to Annotations via Right arrows -> visual row 0 emits orig_idx 3.
    CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0) == 1);
    for (int i = 0; i < 4; i++) CHECK(pp_handle_vk(&g_pp, VK_RIGHT, false, false));
    CHECK(g_pp.scope == PP_SCOPE_ANNOT && g_pp.filt_n == 1);
    CHECK(pp_handle_vk(&g_pp, VK_RETURN, false, false));
    CHECK(hex_mac_paste_picker_poll(out, 2) == 1u && out[1] == 3u);

    // Type-to-filter "clip" -> Ctrl+C emits (2, 2); then "zzzz" -> empty guard; Esc clears; Esc closes (4, UINT64_MAX).
    CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0) == 1);
    for (const wchar_t *p = L"clip"; *p; p++) CHECK(pp_handle_char(&g_pp, *p, false));
    CHECK(g_pp.filt_n == 1 && g_pp.search_focused);
    CHECK(pp_handle_vk(&g_pp, 'C', true, false));
    CHECK(hex_mac_paste_picker_poll(out, 2) == 2u && out[1] == 2u);
    // Space intercept works when search is focused; Ctrl+O emits 3 (open) on video row.
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    CHECK(g_stub_intercept(1, 49, 0, 1) == 1u);
    CHECK(g_stub_intercept(1, 49, 1, 1) == 0u);
#endif
    for (const wchar_t *p = L"zzz"; *p; p++) CHECK(pp_handle_char(&g_pp, *p, false));
    CHECK(g_pp.filt_n == 0);
    pp_emit(&g_pp, 1u, true);
    CHECK(hex_mac_paste_picker_poll(out, 2) == 0u && hex_mac_paste_picker_is_open() == 1);
    pp_emit(&g_pp, 4u, true);
    CHECK(hex_mac_paste_picker_poll(out, 2) == 4u && out[1] == UINT64_MAX);

    // Quick-pick digit '2' pastes orig_idx 1; j/k and Ctrl+O on media row.
    CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0) == 1);
    CHECK(pp_handle_char(&g_pp, L'j', false) && g_pp.sel == 1);
    CHECK(pp_handle_char(&g_pp, L'k', false) && g_pp.sel == 0);
    CHECK(pp_handle_char(&g_pp, L'2', false));
    CHECK(hex_mac_paste_picker_poll(out, 2) == 1u && out[1] == 1u);
    CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 2) == 1);
    CHECK(pp_handle_vk(&g_pp, 'O', true, false));
    CHECK(hex_mac_paste_picker_poll(out, 2) == 3u && out[1] == 2u);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    CHECK(g_stub_wakes >= 6);
#endif
    CHECK(hex_mac_paste_picker_close() == 1);

    // External WM_CLOSE emits dismiss (4) and cleans up without leaking intercept/state.
    CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0) == 1);
    CHECK(!IsWindowVisible(g_pp_hwnd));
    g_pp.press_hit = PP_HIT_PASTE;
    (void)SendMessageW(g_pp_hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(g_pp.press_hit == 0);
    // Hook callback guards: NULL lp, vkCode >= 256, non-keydown wp, synthetic mouse event.
    KBDLLHOOKSTRUCT bad_kb = { .vkCode = 300u };
    MSLLHOOKSTRUCT syn_ms = { .pt = { -9999, -9999 }, .dwExtraInfo = (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG };
    CHECK(pp_kb_proc(HC_ACTION, WM_KEYDOWN, 0) == 0);
    CHECK(pp_kb_proc(HC_ACTION, WM_KEYDOWN, (LPARAM)&bad_kb) == 0);
    bad_kb.vkCode = VK_ESCAPE;
    CHECK(pp_kb_proc(HC_ACTION, WM_CHAR, (LPARAM)&bad_kb) == 0);
    CHECK(pp_ms_proc(HC_ACTION, WM_LBUTTONDOWN, 0) == 0);
    CHECK(pp_ms_proc(HC_ACTION, WM_LBUTTONDOWN, (LPARAM)&syn_ms) == 0);
    MSG pm; CHECK(!PeekMessageW(&pm, g_pp_hwnd, PP_WM_DISMISS, PP_WM_DISMISS, PM_REMOVE));
    (void)SendMessageW(g_pp_hwnd, WM_CLOSE, 0, 0);
    CHECK(hex_mac_paste_picker_poll(out, 2) == 4u && hex_mac_paste_picker_is_open() == 0 && g_pp_hwnd == NULL);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    CHECK(g_stub_intercept == NULL);
#endif

    // Direct external DestroyWindow triggers WM_NCDESTROY cleanup and wakes UI.
    CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0) == 1);
    pp_set_foc(&g_pp, true);
    uint64_t gen_before = g_pp_gen;
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    int wakes_before = g_stub_wakes;
#endif
    CHECK(DestroyWindow(g_pp_hwnd));
    CHECK(g_pp_hwnd == NULL && g_pp_tid == 0 && hex_mac_paste_picker_is_open() == 0);
    CHECK(g_pp_gen == gen_before + 1u && !g_pp.ui_open && !atomic_load(&g_pp_search_foc) && g_pp.row_n == 0);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    CHECK(g_stub_intercept == NULL && g_stub_wakes == wakes_before + 1);
#endif
    // Stale close when !g_pp_hwnd returns 1 without freeing/touching UI; stale open is rejected.
    CHECK(hex_mac_paste_picker_close() == 1);
    CHECK(pp_open_on_ui((const uint8_t *)tsv, strlen(tsv), 0, g_pp_seq - 1u, g_pp_gen) == 0);
}

static void test_meeting_capsule_contract(void) {
    // Drain & test 32-slot ring capacity + wrap + 0 ignored.
    while (hex_mac_meeting_capsule_poll()) {}
    mc_push_action(0);
    CHECK(hex_mac_meeting_capsule_poll() == 0);
    for (uint32_t i = 1; i <= 32; i++) mc_push_action(i);
    mc_push_action(999);
    for (uint32_t i = 1; i <= 32; i++) CHECK(hex_mac_meeting_capsule_poll() == i);
    CHECK(hex_mac_meeting_capsule_poll() == 0);

    // Null/invalid-UTF8/NaN level/out-of-range kind safety.
    const uint8_t bad_utf8[3] = { 0xFF, 0xFE, 0x00 };
    CHECK(hex_mac_meeting_capsule_update(99, 7, 0xFFFF, 0, 0, NAN, bad_utf8, 3, NULL, 0, NULL, 0) == 1);
    CHECK(g_mc.kind == 0);

    // Recording (kind 1), flag masking, WM_MOUSEACTIVATE, WM_NCHITTEST shadow passthrough.
    CHECK(hex_mac_meeting_capsule_update(1, 1, MC_F_SWITCHES | 0xFF00u, 125, 0, 0.25f,
          (const uint8_t *)"Design sync", 11, NULL, 0, NULL, 0) == 1);
    CHECK(g_mc.kind == 1 && g_mc.corner == 1 && g_mc.flags == MC_F_SWITCHES && g_mc_hwnd != NULL);
    CHECK(!IsWindowVisible(g_mc_hwnd));
    CHECK(SendMessageW(g_mc_hwnd, WM_MOUSEACTIVATE, 0, 0) == MA_NOACTIVATE);
    DWORD aff = 0;
    CHECK(GetWindowDisplayAffinity(g_mc_hwnd, &aff) && aff == HG_WDA_EXCLUDE);
    // Shadow corner (2,2) must be HTTRANSPARENT; pill center must be HTCLIENT.
    POINT p_out = { g_mc.win_x + 2, g_mc.win_y + 2 };
    CHECK(SendMessageW(g_mc_hwnd, WM_NCHITTEST, 0, MAKELPARAM(p_out.x, p_out.y)) == HTTRANSPARENT);
    float sc = g_mc.dpi / 96.0f;
    POINT p_in = { g_mc.win_x + (LONG)((MC_PAD_L + g_mc.stage.w.x * 0.5f) * sc),
                   g_mc.win_y + (LONG)((MC_PAD_T + g_mc.stage.h.x * 0.5f) * sc) };
    CHECK(SendMessageW(g_mc_hwnd, WM_NCHITTEST, 0, MAKELPARAM(p_in.x, p_in.y)) == HTCLIENT);

    // Step animation with voice -> active tier 2; then silence -> settles to tier 0 (0% CPU).
    double t0 = hg_now_sec();
    for (int i = 0; i < 60; i++) mc_tick(t0 + i * (1.0 / 60.0), 1.0f / 60.0f);
    CHECK(g_mc.wave.presence > 0.5f && !g_mc.moving && g_mc.tier == 2);
    g_mc.level = 0.0f;
    for (int i = 0; i < 180; i++) mc_tick(t0 + 1.0 + i * (1.0 / 60.0), 1.0f / 60.0f);
    CHECK(g_mc.wave.presence == 0.0f && g_mc.tier == 0);

    // Hover expand -> 6 rows, collapse -> compact pill.
    mc_hover_changed(true);
    CHECK(g_mc.expanded && g_mc.cw == MC_PANEL_W && mc_rec_rows(g_mc.flags) == 6);
    mc_hover_changed(false);
    CHECK(!g_mc.expanded && g_mc.ch == MC_HDR_H);

    // Offer (kind 2) -> More (14) -> Cancel (15), flag masking, title change emits Cancel.
    CHECK(hex_mac_meeting_capsule_update(2, 1, MC_F_ON_WEB | MC_F_CAN_ALWAYS | MC_F_PAUSED, 0, 0, 0,
          (const uint8_t *)"Design sync", 11, (const uint8_t *)"Google Meet", 11, (const uint8_t *)"meet.google.com", 15) == 1);
    CHECK(g_mc.flags == (MC_F_ON_WEB | MC_F_CAN_ALWAYS));
    mc_on_action(MC_TAG_OFFER_MORE);
    CHECK(g_mc.expanded && hex_mac_meeting_capsule_poll() == MC_TAG_OFFER_MORE);
    mc_on_action(MC_TAG_OFFER_CANCEL);
    CHECK(!g_mc.expanded && hex_mac_meeting_capsule_poll() == MC_TAG_OFFER_CANCEL);

    // Kinds 3, 4, 5, 6 and clamp + corner math.
    CHECK(hex_mac_meeting_capsule_update(3, 0, 0, 300, 22, 0, (const uint8_t *)"Microsoft Teams", 15, NULL, 0, NULL, 0) == 1);
    CHECK(hex_mac_meeting_capsule_update(4, 2, 0, 0, 0, 0, (const uint8_t *)"Standup", 7, (const uint8_t *)"Starts in 2m", 12, (const uint8_t *)"https://example.com", 19) == 1);
    CHECK(hex_mac_meeting_capsule_update(5, 3, MC_F_COPIED_PR, 942, 0, 0, (const uint8_t *)"Weekly review", 13, NULL, 0, NULL, 0) == 1);
    CHECK(hex_mac_meeting_capsule_update(6, 1, 0, 0, 0, 0, (const uint8_t *)"Slack", 5, (const uint8_t *)"Slack huddle", 12, NULL, 0) == 1);
    RECT wa = { 100, 50, 1100, 850 }; float px = -50, py = 2000;
    mc_clamp_pill(&px, &py, 200, 44, wa, 8);
    CHECK(px == 108.0f && py == 798.0f);
    // Throw glide settles and emits 100 + corner.
    g_mc.corner = 0; g_mc.glide_wa = wa;
    float tx, ty; mc_corner_px(3, g_mc.stage.w.x * sc, g_mc.stage.h.x * sc, wa, MC_MARGIN * sc, &tx, &ty);
    cap_throw_start_glide(&g_mc.thr, 112, 62, 800, 600, tx, ty, 3);
    for (int i = 0; i < 120; i++) mc_tick(t0 + 10.0 + i * 0.016, 0.016f);
    CHECK(!g_mc.thr.gliding && g_mc.corner == 3 && hex_mac_meeting_capsule_poll() == 103u);
    CHECK(hex_mac_meeting_capsule_update(0, 3, 0, 0, 0, 0, NULL, 0, NULL, 0, NULL, 0) == 1);
    CHECK(hex_mac_meeting_capsule_close() == 1 && g_mc_hwnd == NULL);

    // Tier-1 timer stops once countdown / stay ring completes.
    CHECK(hex_mac_meeting_capsule_update(3, 0, 0, 10, 5, 0, (const uint8_t *)"Zoom", 4, NULL, 0, NULL, 0) == 1);
    g_mc.moving = false; g_mc.cd_rem = 2.0; CHECK(mc_want_tier(&g_mc) == 1);
    g_mc.cd_rem = 0.0; CHECK(mc_want_tier(&g_mc) == 0);
    CHECK(hex_mac_meeting_capsule_update(5, 0, 0, 10, 0, 0, (const uint8_t *)"Sync", 4, NULL, 0, NULL, 0) == 1);
    g_mc.moving = false; g_mc.stay_run = true; g_mc.stay_past = 0.5; CHECK(mc_want_tier(&g_mc) == 1);
    g_mc.stay_past = 1.0; CHECK(mc_want_tier(&g_mc) == 0);

    // WM_CAPTURECHANGED clears prs_tag and dragging; external WM_CLOSE and DestroyWindow clean up.
    g_mc.prs_tag = MC_TAG_OPEN; g_mc.dragging = true;
    (void)SendMessageW(g_mc_hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(g_mc.prs_tag == 0 && !g_mc.dragging);
    (void)SendMessageW(g_mc_hwnd, WM_CLOSE, 0, 0);
    CHECK(g_mc_hwnd == NULL && g_mc_tid == 0 && g_mc.kind == 0 && g_mc.title == NULL);

    CHECK(hex_mac_meeting_capsule_update(1, 1, MC_F_SWITCHES, 5, 0, 0.0f, (const uint8_t *)"Sync", 4, NULL, 0, NULL, 0) == 1);
    CHECK(g_mc_hwnd != NULL && !IsWindowVisible(g_mc_hwnd));
    CHECK(DestroyWindow(g_mc_hwnd));
    CHECK(g_mc_hwnd == NULL && g_mc_tid == 0 && g_mc.kind == 0 && g_mc.tier == 0 && !g_mc.visible);
    CHECK(!g_mc.stage.initialized && g_mc.title == NULL && g_mc.bg.bmp == NULL && g_mc_surf.dc == NULL && g_mc_gfx.d2d == NULL);
    CHECK(hex_mac_meeting_capsule_close() == 1);
}

static int max_surf_diff(const HgSurface *a, const HgSurface *b) {
    CHECK(a->w == b->w && a->h == b->h && a->bits && b->bits);
    size_t n = (size_t)a->w * (size_t)a->h * 4u;
    int md = 0;
    for (size_t i = 0; i < n; i++) {
        int d = abs((int)a->bits[i] - (int)b->bits[i]);
        if (d > md) md = d;
    }
    return md;
}

static void test_glass_fmt_cache(void) {
    HgGfx g = { 0 };
    CHECK(hg_get_fmt(NULL, L"Segoe UI", 12.0f, 400u, 0, 0, 0, 0.0f) == NULL);
    CHECK(hg_gfx_ensure(&g));
    CHECK(hg_get_fmt(&g, NULL, 12.0f, 400u, 0, 0, 0, 0.0f) == NULL);
    CHECK(hg_get_fmt(&g, g.ui_font, 0.0f, 400u, 0, 0, 0, 0.0f) == NULL);
    CHECK(hg_get_fmt(&g, g.ui_font, NAN, 400u, 0, 0, 0, 0.0f) == NULL);

    HgCom *a = hg_get_fmt(&g, g.ui_font, 12.5f, 500u, HG_AL_RIGHT, HG_VA_CENTER, 0, 0.0f);
    HgCom *b = hg_get_fmt(&g, g.ui_font, 12.5f, 500u, HG_AL_RIGHT, HG_VA_CENTER, HG_TF_TABULAR | HG_TF_CLIP, -1.0f);
    HgCom *c = hg_get_fmt(&g, g.ui_font, 12.5f, 500u, HG_AL_LEFT, HG_VA_CENTER, 0, 0.0f);
    HgCom *d = hg_get_fmt(&g, g.ui_font, 12.5f, 500u, HG_AL_RIGHT, HG_VA_CENTER, HG_TF_ELLIPSIS, 0.0f);
    HgCom *e = hg_get_fmt(&g, g.icon_font, 12.5f, 500u, HG_AL_RIGHT, HG_VA_CENTER, HG_TF_ICON, 0.0f);
    CHECK(a && b == a && c && c != a && d && d != a && e && e != a);
    hg_rel(&a);
    hg_rel(&b);
    hg_rel(&c);
    hg_rel(&d);
    hg_rel(&e);

    // Fill past HG_FMT_CACHE_CAP to exercise FIFO eviction cleanly.
    for (uint32_t i = 0; i < HG_FMT_CACHE_CAP + 4u; i++) {
        HgCom *tf = hg_get_fmt(&g, g.ui_font, 20.0f + (float)i, 400u, 0, 0, HG_TF_WRAP, 24.0f);
        CHECK(tf != NULL);
        hg_rel(&tf);
    }
    uint32_t live = 0;
    for (uint32_t i = 0; i < HG_FMT_CACHE_CAP; i++) {
        if (g.fmts[i].tf) live++;
    }
    CHECK(live == HG_FMT_CACHE_CAP);

    uint32_t gen0 = g.rt_gen;
    hg_gfx_drop_rt(&g);
    CHECK(g.rt_gen == gen0 + 1u);
    hg_gfx_free(&g);
    CHECK(g.fmt_next == 0);
    for (uint32_t i = 0; i < HG_FMT_CACHE_CAP; i++) CHECK(g.fmts[i].tf == NULL);
}

static void test_meeting_capsule_bg_cache(void) {
    mc_bg_clear(NULL);
    HgGfx g = { 0 };
    HgSurface cached = { 0 }, ref = { 0 };
    McState *st = (McState *)calloc(1, sizeof(*st));
    CHECK(st != NULL && hg_gfx_ensure(&g));
    mc_bg_clear(&st->bg);
    mc_bg_clear(&st->bg);

    st->kind = 1;
    st->corner = 0;
    st->flags = MC_F_SWITCHES;
    st->dark = true;
    st->dpi = 192.0f;
    st->el_base = 125;
    st->el_shown = 125;
    mc_set_str(&st->title, L"Sync");
    mc_compute_size(&g, 1, false, st->flags, st->el_shown, st->title, NULL, &st->cw, &st->ch);
    st->bw = st->cw;
    st->bh = st->ch;
    float fw = mc_field_w(1, st->cw, st->el_shown);
    cap_stage_snap(&st->stage, st->cw, st->ch, mc_rad_for(1, false), fw, 1.0f, 0, false);
    mc_sync_stage_props(st, &g);
    hex_wave_seed_fixture(&st->wave, fw, false, 0.7f, 0.8);

    float ww = st->bw + MC_PAD_L + MC_PAD_R, wh = st->bh + MC_PAD_T + MC_PAD_B;
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.bmp != NULL && st->bg.builds == 1u && st->bg.hits == 0u && st->bg.key.with_rim);
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.builds == 1u && st->bg.hits == 1u);

    // Cached compact frame matches uncached mc_draw within 1 LSB.
    CHECK(hg_surf_ensure(&ref, cached.w, cached.h) && hg_gfx_begin(&g, &ref, st->dpi));
    mc_draw(st, &g, ww, wh, st->dpi, true);
    CHECK(hg_gfx_end(&g));
    CHECK(cached.bits[((cached.h / 2) * cached.w + (cached.w / 2)) * 4 + 3] > 200);
    CHECK(max_surf_diff(&cached, &ref) <= 1);

    // Elapsed second change (same pill width) still hits the backdrop cache.
    st->el_shown = 126;
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.builds == 1u && st->bg.hits == 2u);

    // Theme, DPI, and pill-rect changes each rebuild.
    st->dark = false;
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.builds == 2u && st->bg.hits == 2u);
    CHECK(hg_gfx_begin(&g, &ref, st->dpi));
    mc_draw(st, &g, ww, wh, st->dpi, true);
    CHECK(hg_gfx_end(&g));
    CHECK(max_surf_diff(&cached, &ref) <= 1);

    st->dpi = 144.0f;
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.builds == 3u);

    // Shift pill rect inside a wider surface by flipping corner.
    CHECK(mc_render(st, &g, &cached, ww + 40.0f, wh, st->dpi, true));
    CHECK(st->bg.builds == 4u);
    st->corner = 1;
    CHECK(mc_render(st, &g, &cached, ww + 40.0f, wh, st->dpi, true));
    CHECK(st->bg.builds == 5u);

    // Expanded settled bar at 200% DPI rebuilds once, hits on repeat, and matches uncached.
    st->corner = 0;
    st->dark = true;
    st->dpi = 192.0f;
    st->expanded = true;
    mc_compute_size(&g, 1, true, st->flags, st->el_shown, st->title, NULL, &st->cw, &st->ch);
    st->bw = st->cw;
    st->bh = st->ch;
    fw = mc_field_w(1, st->cw, st->el_shown);
    cap_stage_snap(&st->stage, st->cw, st->ch, mc_rad_for(1, true), fw, 1.0f, mc_rec_rows(st->flags), false);
    mc_sync_stage_props(st, &g);
    ww = st->bw + MC_PAD_L + MC_PAD_R;
    wh = st->bh + MC_PAD_T + MC_PAD_B;
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.builds == 6u && st->bg.hits == 2u && st->bg.key.with_rim);
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.builds == 6u && st->bg.hits == 3u);
    CHECK(hg_surf_ensure(&ref, cached.w, cached.h) && hg_gfx_begin(&g, &ref, st->dpi));
    mc_draw(st, &g, ww, wh, st->dpi, true);
    CHECK(hg_gfx_end(&g));
    CHECK(max_surf_diff(&cached, &ref) <= 1);

    // Transient spring frames skip caching; render-target recreation invalidates and rebuilds.
    st->moving = true;
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.builds == 6u && st->bg.hits == 3u);
    st->moving = false;
    hg_gfx_drop_rt(&g);
    CHECK(mc_render(st, &g, &cached, ww, wh, st->dpi, true));
    CHECK(st->bg.builds == 7u && st->bg.hits == 3u);

    mc_bg_clear(&st->bg);
    CHECK(st->bg.bmp == NULL);
    mc_bg_clear(&st->bg);
    free(st->title);
    free(st);
    hg_surf_free(&ref);
    hg_surf_free(&cached);
    hg_gfx_free(&g);
}

static void test_handle_leaks(void) {
    const char *tsv = "0\t1\tHello world\tjust now\t\tHello world from Blood Hex\tToday\thello um world\tSlack\t1.8 s\t0\n";
    // Warm up once so one-time D2D/DWrite/WNDCLASS caches settle.
    for (int w = 0; w < 2; w++) {
        CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0) == 1);
        CHECK(hg_surf_ensure(&g_pp_surf, 700, 514) && hg_gfx_begin(&g_pp_gfx, &g_pp_surf, 96));
        pp_draw(&g_pp, &g_pp_gfx, 96, false); CHECK(hg_gfx_end(&g_pp_gfx));
        CHECK(hex_mac_paste_picker_close() == 1);
        CHECK(hex_mac_meeting_capsule_update(1, 1, MC_F_SWITCHES, 42, 0, 0.2f, (const uint8_t *)"Sync", 4, NULL, 0, NULL, 0) == 1);
        CHECK(hex_mac_meeting_capsule_close() == 1);
    }
    HANDLE proc = GetCurrentProcess();
    DWORD gdi0 = GetGuiResources(proc, GR_GDIOBJECTS), usr0 = GetGuiResources(proc, GR_USEROBJECTS);
    for (int i = 0; i < 20; i++) {
        CHECK(hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0) == 1);
        CHECK(hg_surf_ensure(&g_pp_surf, 700, 514) && hg_gfx_begin(&g_pp_gfx, &g_pp_surf, 96));
        pp_draw(&g_pp, &g_pp_gfx, 96, false); CHECK(hg_gfx_end(&g_pp_gfx));
        CHECK(hex_mac_paste_picker_close() == 1);
        CHECK(hex_mac_meeting_capsule_update(1, 1, MC_F_SWITCHES, (uint64_t)i, 0, 0.3f, (const uint8_t *)"Sync", 4, NULL, 0, NULL, 0) == 1);
        CHECK(hex_mac_meeting_capsule_update(2, 1, MC_F_CAN_ALWAYS, 0, 0, 0, (const uint8_t *)"Zoom call detected", 18, (const uint8_t *)"Zoom", 4, NULL, 0) == 1);
        CHECK(hex_mac_meeting_capsule_close() == 1);
    }
    DWORD gdi1 = GetGuiResources(proc, GR_GDIOBJECTS), usr1 = GetGuiResources(proc, GR_USEROBJECTS);
    printf("handles: GDI %lu -> %lu (delta %ld), USER %lu -> %lu (delta %ld)\n",
           (unsigned long)gdi0, (unsigned long)gdi1, (long)gdi1 - (long)gdi0,
           (unsigned long)usr0, (unsigned long)usr1, (long)usr1 - (long)usr0);
    CHECK(gdi1 == gdi0 && usr1 == usr0);
}

// ---- Offscreen production-draw PNG rendering ----
static void make_sample_shot(const wchar_t *path) {
    HgGfx g = { 0 }; HgSurface s = { 0 };
    CHECK(hg_surf_ensure(&s, 640, 360) && hg_gfx_begin(&g, &s, 96));
    hg_fill_rrect_vgrad(&g, hg_rc(0, 0, 640, 360), 0, hg_rgba(0x1B2338u, 1), hg_rgba(0x0F1320u, 1));
    hg_fill_rrect(&g, hg_rc(28, 28, 584, 304), 10, hg_rgba(0x23293Du, 0.92f));
    hg_stroke_rrect(&g, hg_rc(28.5f, 28.5f, 583, 303), 10, 1, hg_rgba(0xFFFFFFu, 0.12f));
    hg_draw_text(&g, L"Latency benchmark (ms)", hg_rc(52, 48, 400, 26), 16, 600u, hg_gray(244, 1), 0, 2, 0, 0);
    float vals[6] = { 190, 145, 220, 110, 82, 64 };
    for (int i = 0; i < 6; i++) {
        float bx = 56.0f + i * 90.0f, bh = vals[i];
        hg_fill_rrect_vgrad(&g, hg_rc(bx, 290 - bh, 56, bh), 6,
                            i == 5 ? hg_rgba(0x4ADE80u, 1) : hg_rgba(0x6E8BFFu, 1),
                            i == 5 ? hg_rgba(0x16A34Au, 0.85f) : hg_rgba(0x3B5BDBu, 0.85f));
    }
    CHECK(hg_gfx_end(&g));
    CHECK(save_png_bgra(path, s.bits, 640, 360));
    hg_surf_free(&s); hg_gfx_free(&g);
}

static void render_picker_png(const wchar_t *out_path, const char *tsv, bool dark, float dpi,
                              uint32_t sel, int hov_row, const wchar_t *query, bool show_raw, bool copied) {
    PpState st; memset(&st, 0, sizeof(st));
    CHECK(pp_parse_tsv(&st, (const uint8_t *)tsv, strlen(tsv), true) > 0);
    st.dark = dark; st.dpi = dpi; st.enter = hg_at(1.0);
    pp_populate(&st, sel);
    if (query && query[0]) { wcsncpy(st.query, query, PP_MAX_QUERY - 1); st.search_focused = true; pp_refilter(&st, -1, true); }
    st.hov_row = hov_row; st.show_raw = show_raw; st.copied = copied;
    float sc = dpi / 96.0f, pad = 28.0f;
    int cw = (int)lroundf((PP_W + pad * 2) * sc), ch = (int)lroundf((PP_H + pad * 2) * sc);
    int pw = (int)lroundf(PP_W * sc), ph = (int)lroundf(PP_H * sc), po = (int)lroundf(pad * sc);
    HgGfx g = { 0 }; HgSurface sh = { 0 }, card = { 0 };
    CHECK(hg_surf_ensure(&sh, cw, ch) && hg_gfx_begin(&g, &sh, dpi));
    hg_draw_shadow_rrect(&g, hg_rc(pad, pad, PP_W, PP_H), PP_RAD, 22, 8, dark ? 0.52f : 0.24f);
    hg_draw_shadow_rrect(&g, hg_rc(pad, pad, PP_W, PP_H), PP_RAD, 4, 1.5f, dark ? 0.38f : 0.16f);
    CHECK(hg_gfx_end(&g));
    CHECK(hg_surf_ensure(&card, pw, ph) && hg_gfx_begin(&g, &card, dpi));
    pp_draw(&st, &g, dpi, true);
    CHECK(hg_gfx_end(&g));
    uint8_t *bg = (uint8_t *)malloc((size_t)cw * ch * 4u);
    CHECK(bg != NULL);
    // Clear shadow strictly inside the rounded card so the translucent Acrylic wash shows the backdrop (like DWM).
    float rpx = PP_RAD * sc;
    for (int y = po; y < po + ph; y++) for (int x = po; x < po + pw; x++) {
        float lx = (float)(x - po) + 0.5f, ly = (float)(y - po) + 0.5f;
        float dx = fmaxf(0, fmaxf(rpx - lx, lx - ((float)pw - rpx)));
        float dy = fmaxf(0, fmaxf(rpx - ly, ly - ((float)ph - rpx)));
        if (dx * dx + dy * dy < (rpx - 0.5f) * (rpx - 0.5f)) memset(sh.bits + ((size_t)y * cw + x) * 4u, 0, 4);
    }
    fill_backdrop(bg, cw, ch, dark);
    blit_pbgra(bg, cw, ch, &sh, 0, 0);
    blit_pbgra(bg, cw, ch, &card, po, po);
    CHECK(save_png_bgra(out_path, bg, (UINT)cw, (UINT)ch));
    free(bg); hg_surf_free(&sh); hg_surf_free(&card); hg_gfx_free(&g); pp_clear_rows(&st);
}

static void render_cap_one(HgGfx *g, uint8_t *bg, int bw, int bh, float dpi, float ox_dip, float oy_dip,
                           bool dark, uint64_t kind, bool exp, uint64_t flags, uint64_t el, uint64_t cd,
                           float lvl, double stay_past, uint32_t hov_tag,
                           const wchar_t *t, const wchar_t *s, const wchar_t *u, const wchar_t *caption) {
    McState *st = (McState *)calloc(1, sizeof(*st));
    CHECK(st != NULL);
    st->kind = kind; st->corner = 0; st->flags = flags; st->expanded = exp; st->dark = dark; st->dpi = dpi;
    st->el_base = st->el_shown = el; st->cd_base = cd; st->cd_rem = (double)cd; st->stay_past = stay_past;
    st->hov_tag = hov_tag; mc_set_str(&st->title, t); mc_set_str(&st->sub, s); mc_set_str(&st->url, u);
    mc_compute_size(g, kind, exp, flags, el, t, s, &st->cw, &st->ch);
    st->bw = st->cw; st->bh = st->ch;
    float fw = mc_field_w(kind, st->cw, el);
    cap_stage_snap(&st->stage, st->cw, st->ch, mc_rad_for(kind, exp), fw, 1.0f,
                   (kind == 1 && exp) ? mc_rec_rows(flags) : 0, kind == 2 && exp);
    mc_sync_stage_props(st, g);
    if (kind == 1) hex_wave_seed_fixture(&st->wave, fw, false, (flags & MC_F_PAUSED) ? 0.0f : lvl, 0.92);
    float sc = dpi / 96.0f, ww = st->bw + MC_PAD_L + MC_PAD_R, wh = st->bh + MC_PAD_T + MC_PAD_B;
    HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, (int)lroundf(ww * sc), (int)lroundf(wh * sc)) && hg_gfx_begin(g, &sf, dpi));
    mc_draw(st, g, ww, wh, dpi, true);
    if (caption) hg_draw_text(g, caption, hg_rc(MC_PAD_L, 1, ww - MC_PAD_L, 14), 10.0f, 600u,
                              dark ? hg_rgba(0xFFFFFFu, 0.62f) : hg_rgba(0x0A0A10u, 0.58f), 0, 2, 0, 0);
    CHECK(hg_gfx_end(g));
    blit_pbgra(bg, bw, bh, &sf, (int)lroundf(ox_dip * sc), (int)lroundf(oy_dip * sc));
    hg_surf_free(&sf); free(st->title); free(st->sub); free(st->url); free(st);
}

static void render_capsule_sheet(const wchar_t *out_path, bool dark, float dpi) {
    float sc = dpi / 96.0f, W = 948.0f, H = 548.0f;
    int bw = (int)lroundf(W * sc), bh = (int)lroundf(H * sc);
    uint8_t *bg = (uint8_t *)malloc((size_t)bw * bh * 4u); CHECK(bg != NULL);
    fill_backdrop(bg, bw, bh, dark);
    HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    // Left column: compact recording, paused, muted, and expanded hovered + saved toast.
    render_cap_one(&g, bg, bw, bh, dpi, 12, 16, dark, 1, false, MC_F_SWITCHES, 267, 0, 0.85f, 0, 0, L"Design sync", L"", L"", L"RECORDING (LIVE WAVEFORM)");
    render_cap_one(&g, bg, bw, bh, dpi, 12, 92, dark, 1, false, MC_F_SWITCHES | MC_F_PAUSED, 267, 0, 0, 0, 0, L"Design sync", L"", L"", L"PAUSED");
    render_cap_one(&g, bg, bw, bh, dpi, 12, 168, dark, 1, false, MC_F_SWITCHES | MC_F_MUTED, 3725, 0, 0.65f, 0, 0, L"Design sync", L"", L"", L"MIC MUTED (1H+)");
    render_cap_one(&g, bg, bw, bh, dpi, 12, 246, dark, 1, true, MC_F_SWITCHES | MC_F_COPIED_MD, 267, 0, 0.80f, 0, MC_TAG_STOP, L"Design sync", L"", L"", L"RECORDING (HOVER EXPANDED)");
    // Right column: offer, offer rules, call ended, calendar reminder, auto-record, saved toast.
    render_cap_one(&g, bg, bw, bh, dpi, 300, 16, dark, 2, false, MC_F_ON_WEB | MC_F_CAN_ALWAYS, 0, 0, 0, 0, 0, L"Design sync", L"Google Meet", L"meet.google.com", L"OFFER TO RECORD");
    render_cap_one(&g, bg, bw, bh, dpi, 300, 96, dark, 2, true, MC_F_ON_WEB | MC_F_CAN_ALWAYS, 0, 0, 0, 0, 0, L"Design sync", L"Google Meet", L"meet.google.com", L"OFFER RULES (MORE)");
    render_cap_one(&g, bg, bw, bh, dpi, 300, 176, dark, 3, false, 0, 1840, 22, 0, 0, 0, L"Microsoft Teams", L"", L"", L"CALL ENDED (COUNTDOWN RING)");
    render_cap_one(&g, bg, bw, bh, dpi, 300, 256, dark, 4, false, 0, 0, 0, 0, 0, 0, L"Architecture review", L"Starts in 2 min", L"https://example.com/meet", L"CALENDAR REMINDER");
    render_cap_one(&g, bg, bw, bh, dpi, 300, 336, dark, 6, false, 0, 0, 0, 0, 0, 0, L"Slack", L"Slack huddle", L"", L"AUTO-RECORDING");
    render_cap_one(&g, bg, bw, bh, dpi, 636, 336, dark, 5, false, 0, 1452, 0, 0, 0.35, 0, L"Architecture review", L"", L"", L"SAVED TOAST (STAY RING)");
    CHECK(save_png_bgra(out_path, bg, (UINT)bw, (UINT)bh));
    free(bg); hg_gfx_free(&g);
}

static void render_all(const char *dir_utf8) {
    wchar_t dir[MAX_PATH], shot[MAX_PATH], p[MAX_PATH];
    MultiByteToWideChar(CP_UTF8, 0, dir_utf8, -1, dir, MAX_PATH);
    CreateDirectoryW(dir, NULL);
    _snwprintf(shot, MAX_PATH, L"%ls\\sample_shot.png", dir);
    make_sample_shot(shot);
    char shot_esc[MAX_PATH * 2] = { 0 }; size_t o = 0;
    for (const char *c = dir_utf8; *c && o + 22 < sizeof(shot_esc); c++) {
        if (*c == '\\') { shot_esc[o++] = '\\'; shot_esc[o++] = '\\'; } else shot_esc[o++] = *c;
    }
    CHECK(o + 20 < sizeof(shot_esc));
    strcat(shot_esc, "\\\\sample_shot.png");
    char tsv[4096];
    snprintf(tsv, sizeof(tsv),
        "0\t1\tShip the Windows 11 Paste Picker with Acrylic and non-activating keyboard navigation.\tjust now\t\t"
        "Ship the Windows 11 Paste Picker with Acrylic and non-activating keyboard navigation.\\n\\n"
        "Keep focus in the target editor so pressing Enter or 1-9 pastes straight at the caret without flickering the titlebar. "
        "Also verify both dark and light themes at 100%% and 150%% DPI.\tToday\t"
        "uh ship the windows 11 paste picker with acrylic and like non activating keyboard navigation\tVS Code\t6.4 s\t0\n"
        "1\t2\tlatency-bench.png\t3m ago\t%s\tHotkey-to-paste latency dropped to 64 ms on the warm path.\tToday\t\t\t48 KB\t0\n"
        "0\t3\tSounds good, I will send the updated notes after the design sync wraps up.\t18m ago\t\t"
        "Sounds good, I will send the updated notes after the design sync wraps up.\tToday\t\tSlack\t3.1 s\t0\n"
        "2\t4\tcapsule-spring-demo.mp4\t1h ago\t\t\tToday\t\t\t2.4 MB\t0\n"
        "3\t5\tTighten specular rim on compact pill\tYesterday\t%s\tMatch the 1 px top-to-bottom inner highlight and keep shadow padding click-through.\tYesterday\t\tEdge\t5.0 s\t0\n"
        "0\t6\tRemember to check GDI and USER handle counts across repeated open and close cycles.\tYesterday\t\t"
        "Remember to check GDI and USER handle counts across repeated open and close cycles.\tYesterday\t\tTerminal\t4.2 s\t0\n",
        shot_esc, shot_esc);

    _snwprintf(p, MAX_PATH, L"%ls\\paste_picker_dark_100.png", dir);  render_picker_png(p, tsv, true,  96,  0, 2, NULL, false, false);
    _snwprintf(p, MAX_PATH, L"%ls\\paste_picker_dark_150.png", dir);  render_picker_png(p, tsv, true,  144, 0, 2, NULL, false, false);
    _snwprintf(p, MAX_PATH, L"%ls\\paste_picker_light_100.png", dir); render_picker_png(p, tsv, false, 96,  0, 2, NULL, false, false);
    _snwprintf(p, MAX_PATH, L"%ls\\paste_picker_light_150.png", dir); render_picker_png(p, tsv, false, 144, 0, 2, NULL, false, false);
    _snwprintf(p, MAX_PATH, L"%ls\\paste_picker_shot_dark_150.png", dir); render_picker_png(p, tsv, true, 144, 1, -1, NULL, false, true);
    _snwprintf(p, MAX_PATH, L"%ls\\paste_picker_empty_dark_100.png", dir); render_picker_png(p, tsv, true, 96, 0, -1, L"nonexistent", false, false);
    _snwprintf(p, MAX_PATH, L"%ls\\capsule_sheet_dark_100.png", dir);  render_capsule_sheet(p, true,  96);
    _snwprintf(p, MAX_PATH, L"%ls\\capsule_sheet_dark_150.png", dir);  render_capsule_sheet(p, true,  144);
    _snwprintf(p, MAX_PATH, L"%ls\\capsule_sheet_light_100.png", dir); render_capsule_sheet(p, false, 96);
    _snwprintf(p, MAX_PATH, L"%ls\\capsule_sheet_light_150.png", dir); render_capsule_sheet(p, false, 144);
    DeleteFileW(shot);
    printf("rendered 10 PNGs into %s\n", dir_utf8);
}

static void run_live_show(int ms) {
    g_pp_test_headless = false; g_mc_test_headless = false;
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    g_stub_dark = true;
#endif
    const char *tsv =
        "0\t1\tLive Windows 11 Acrylic Paste Picker verification.\tjust now\t\t"
        "Live Windows 11 Acrylic Paste Picker verification.\\nFocus stays in the foreground app.\tToday\t"
        "um live windows 11 acrylic paste picker verification\tVS Code\t3.2 s\t0\n"
        "0\t2\tSecond recent dictation entry for visual check.\t4m ago\t\tSecond recent dictation entry.\tToday\t\tSlack\t1.9 s\t0\n";
    (void)hex_mac_paste_picker_open((const uint8_t *)tsv, strlen(tsv), 0);
    (void)hex_mac_meeting_capsule_update(1, 1, MC_F_SWITCHES, 142, 0, 0.35f, (const uint8_t *)"Design sync", 11, NULL, 0, NULL, 0);
    DWORD end = GetTickCount() + (DWORD)(ms > 0 ? ms : 2000);
    while ((LONG)(end - GetTickCount()) > 0) {
        MSG m;
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&m); DispatchMessageW(&m); }
        Sleep(8);
    }
    (void)hex_mac_paste_picker_close();
    (void)hex_mac_meeting_capsule_close();
}

static void test_glass_binddc_cache(void) {
    HgGfx g = { 0 }; HgSurface s = { 0 };
    CHECK(hg_surf_ensure(&s, 64, 32) && s.id != 0u);
    CHECK(hg_gfx_begin(&g, &s, 96.0f) && hg_gfx_end(&g) && g.bind_count == 1u);
    CHECK(hg_gfx_begin(&g, &s, 96.0f) && hg_gfx_end(&g) && g.bind_count == 1u);
    // Free + recreate at the same size must re-bind even if GDI reuses HDC/HBITMAP handles.
    hg_surf_free(&s);
    CHECK(hg_surf_ensure(&s, 64, 32));
    CHECK(hg_gfx_begin(&g, &s, 96.0f) && hg_gfx_end(&g) && g.bind_count == 2u);
    // Resize and render-target drop must each re-bind.
    CHECK(hg_surf_ensure(&s, 80, 32));
    CHECK(hg_gfx_begin(&g, &s, 96.0f) && hg_gfx_end(&g) && g.bind_count == 3u);
    hg_gfx_drop_rt(&g);
    CHECK(hg_gfx_begin(&g, &s, 96.0f) && hg_gfx_end(&g) && g.bind_count == 4u);
    hg_surf_free(&s); hg_gfx_free(&g);
}
int main(int argc, char **argv) {
    (void)SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    const char *out_dir = NULL; int live_ms = 0;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--out") && i + 1 < argc) out_dir = argv[++i];
        else if (!strcmp(argv[i], "--live-show") && i + 1 < argc) live_ms = atoi(argv[++i]);
    }
    if (live_ms > 0) { run_live_show(live_ms); if (SUCCEEDED(chr)) CoUninitialize(); return 0; }
    test_glass_helpers();
    test_glass_fmt_cache();
    test_glass_binddc_cache();
    test_paste_picker_contract();
    test_meeting_capsule_contract();
    test_meeting_capsule_bg_cache();
    test_handle_leaks();
    if (out_dir) render_all(out_dir);
    if (SUCCEEDED(chr)) CoUninitialize();
    printf("ok: test_overlays_t1_win (%d checks)\n", g_checks);
    return 0;
}
