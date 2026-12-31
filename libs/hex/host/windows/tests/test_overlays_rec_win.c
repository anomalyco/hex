// Standalone C11 test + offscreen PNG renderer for Windows 11 Recording HUD and Camera PiP.
// Default run is strictly headless: never shows windows, never opens a webcam, never installs hooks.
// Pass --out <dir> to render real production-draw PNGs (dark/light, 100%/150% DPI).
#define HEX_WIN_OVERLAY_TEST 1
#include "../rec_hud_win.c"
#include "../cam_pip_win.c"
#include <wincodec.h>
#include <limits.h>

static const GUID kT_CLSID_WIC = { 0xcacaf262, 0x9370, 0x4615, { 0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a } };
static const GUID kT_IID_WIC   = { 0xec5ec8a9, 0xc395, 0x4314, { 0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70 } };
static const GUID kT_WIC_PNG   = { 0x1b7cfaf4, 0x713f, 0x473c, { 0xbb, 0xcd, 0x61, 0x37, 0x42, 0x5f, 0xae, 0xaf } };
static const GUID kT_WIC_BGRA  = { 0x6fddc324, 0x4e03, 0x4bfe, { 0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x0f } };

#ifndef HEX_TEST_WITH_RUNTIME_WIN
static int g_stub_inits = 0, g_stub_wakes = 0; static bool g_stub_dark = true;
void hx_win_init_once(void) { g_stub_inits++; }
void hex_mac_wake_ui(void) { g_stub_wakes++; }
bool hx_win_apps_use_dark_theme(void) { return g_stub_dark; }
HMONITOR hx_win_monitor_by_id(uint64_t did, RECT *out_rc) {
    if (did != 1u) return NULL;
    HMONITOR m = MonitorFromPoint((POINT){ 0, 0 }, MONITOR_DEFAULTTOPRIMARY); MONITORINFO mi = { .cbSize = sizeof(mi) };
    if (m && out_rc && GetMonitorInfoW(m, &mi)) *out_rc = mi.rcMonitor;
    return m;
}
uint64_t hx_win_monitor_id(HMONITOR mon, RECT *out_rc) {
    if (!mon) return 0;
    MONITORINFO mi = { .cbSize = sizeof(mi) };
    if (out_rc && GetMonitorInfoW(mon, &mi)) *out_rc = mi.rcMonitor;
    return 1u;
}
wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (!len) return (wchar_t *)calloc(1, sizeof(wchar_t));
    if (!src || len > (uint64_t)INT_MAX || memchr(src, 0, (size_t)len)) return NULL;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    wchar_t *w = n > 0 ? (wchar_t *)malloc(((size_t)n + 1u) * sizeof(wchar_t)) : NULL;
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, n) != n) { free(w); return NULL; }
    w[n] = L'\0'; return w;
}
#endif

static int g_checks = 0;
#define CHECK(e) do { g_checks++; if (!(e)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #e); exit(1); } } while (0)
static void drain_rh(void) { uint64_t w[2]; while (hex_mac_rec_hud_poll(w, 2) == 2) {} }
static void expect_act_at(int ln, uint64_t act, uint64_t arg) {
    uint64_t w[2] = { 999, 999 }, n = hex_mac_rec_hud_poll(w, 2); g_checks++;
    if (n != 2 || w[0] != act || w[1] != arg) {
        fprintf(stderr, "FAIL line %d: want (%llu,%llu) got n=%llu (%llu,%llu)\n", ln,
                (unsigned long long)act, (unsigned long long)arg, (unsigned long long)n, (unsigned long long)w[0], (unsigned long long)w[1]);
        exit(1);
    }
}
#define expect_act(a, b) expect_act_at(__LINE__, (a), (b))
static void expect_no_act(void) { uint64_t w[2] = { 0 }; CHECK(hex_mac_rec_hud_poll(w, 2) == 0); }
static LPARAM lp_dip(float x, float y, float dpi) { float sc = dpi / 96.0f; return MAKELPARAM((short)lroundf(x * sc), (short)lroundf(y * sc)); }
static void click_rh_tag(int tag) {
    for (int i = g_rh.hits.count - 1; i >= 0; i--) {
        if (g_rh.hits.items[i].tag == tag) {
            HgRect r = g_rh.hits.items[i].rect; LPARAM lp = lp_dip((r.l + r.r) * 0.5f, (r.t + r.b) * 0.5f, g_rh.dpi);
            (void)SendMessageW(g_rh_hwnd, WM_LBUTTONDOWN, MK_LBUTTON, lp);
            (void)SendMessageW(g_rh_hwnd, WM_LBUTTONUP, 0, lp); return;
        }
    }
    CHECK(!"missing hit tag");
}
static void drag_rh(float x0, float y0, float x1, float y1, bool release) {
    (void)SendMessageW(g_rh_hwnd, WM_LBUTTONDOWN, MK_LBUTTON, lp_dip(x0, y0, g_rh.dpi));
    (void)SendMessageW(g_rh_hwnd, WM_MOUSEMOVE, MK_LBUTTON, lp_dip(x1, y1, g_rh.dpi));
    if (release) (void)SendMessageW(g_rh_hwnd, WM_LBUTTONUP, 0, lp_dip(x1, y1, g_rh.dpi));
}
static void pump_msgs(void) { MSG m; while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&m); DispatchMessageW(&m); } }
static DWORD WINAPI thr_close_rh(LPVOID p) { (void)p; return (DWORD)hex_mac_rec_hud_close(); }
static DWORD WINAPI thr_close_cp(LPVOID p) { (void)p; return (DWORD)hex_mac_cam_pip_set(0, 0, 0, 0, 0); }
static DWORD WINAPI thr_upd_rh(LPVOID p) { (void)p; return (DWORD)hex_mac_rec_hud_update(RH_KIND_LIVE, 0, RH_FLAG_MIC_ON, 5000, 60, 0, 0.2f, 0, NULL, 0); }
static void run_thread_ok(LPTHREAD_START_ROUTINE fn) {
    HANDLE t = CreateThread(NULL, 0, fn, NULL, 0, NULL); DWORD ec = 0;
    CHECK(t && WaitForSingleObject(t, 5000u) == WAIT_OBJECT_0 && GetExitCodeThread(t, &ec) && ec == 1u);
    CloseHandle(t);
}

// ---- WIC PNG writer & soft backdrop compositor ----
static bool save_png_bgra(const wchar_t *path, const uint8_t *bgra, UINT w, UINT h) {
    IWICImagingFactory *fac = NULL; IWICStream *stm = NULL; IWICBitmapEncoder *enc = NULL;
    IWICBitmapFrameEncode *frm = NULL; IPropertyBag2 *bag = NULL; WICPixelFormatGUID fmt = kT_WIC_BGRA;
    bool ok = SUCCEEDED(CoCreateInstance(&kT_CLSID_WIC, NULL, CLSCTX_INPROC_SERVER, &kT_IID_WIC, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateStream(fac, &stm)) && SUCCEEDED(IWICStream_InitializeFromFilename(stm, path, GENERIC_WRITE)) &&
        SUCCEEDED(IWICImagingFactory_CreateEncoder(fac, &kT_WIC_PNG, NULL, &enc)) &&
        SUCCEEDED(IWICBitmapEncoder_Initialize(enc, (IStream *)stm, WICBitmapEncoderNoCache)) &&
        SUCCEEDED(IWICBitmapEncoder_CreateNewFrame(enc, &frm, &bag)) && SUCCEEDED(IWICBitmapFrameEncode_Initialize(frm, bag)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetSize(frm, w, h)) && SUCCEEDED(IWICBitmapFrameEncode_SetPixelFormat(frm, &fmt)) &&
        IsEqualGUID(&fmt, &kT_WIC_BGRA) && SUCCEEDED(IWICBitmapFrameEncode_WritePixels(frm, h, w * 4u, w * h * 4u, (BYTE *)bgra)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Commit(frm)) && SUCCEEDED(IWICBitmapEncoder_Commit(enc));
    CP_REL(bag); CP_REL(frm); CP_REL(enc); CP_REL(stm); CP_REL(fac);
    return ok;
}
static uint8_t *make_backdrop(int w, int h, bool dark) {
    uint8_t *dst = (uint8_t *)malloc((size_t)w * h * 4u); CHECK(dst != NULL);
    for (int y = 0; y < h; y++) {
        float v = (float)y / (float)(h > 1 ? h - 1 : 1);
        for (int x = 0; x < w; x++) {
            float u = (float)x / (float)(w > 1 ? w - 1 : 1);
            float g1 = expf(-((u - 0.28f) * (u - 0.28f) * 6.0f + (v - 0.35f) * (v - 0.35f) * 5.0f));
            float g2 = expf(-((u - 0.78f) * (u - 0.78f) * 7.0f + (v - 0.72f) * (v - 0.72f) * 6.0f));
            float r = dark ? (18 + 16 * u + 28 * g1 + 42 * g2) : (212 + 18 * u - 26 * g1 + 16 * g2);
            float g = dark ? (24 + 18 * v + 68 * g1 + 36 * g2) : (222 + 12 * (1 - v) - 8 * g1 + 4 * g2);
            float b = dark ? (42 + 26 * (1 - v) + 120 * g1 + 92 * g2) : (238 + 10 * v + 14 * g1 - 12 * g2);
            uint8_t *p = dst + ((size_t)y * w + x) * 4u;
            p[0] = (uint8_t)hg_clampf(b, 0, 255); p[1] = (uint8_t)hg_clampf(g, 0, 255); p[2] = (uint8_t)hg_clampf(r, 0, 255); p[3] = 255;
        }
    }
    return dst;
}
static void blit_pbgra(uint8_t *dst, int dw, int dh, const HgSurface *src, int ox, int oy) {
    for (int y = 0; y < src->h; y++) {
        int dy = oy + y; if (dy < 0 || dy >= dh) continue;
        for (int x = 0; x < src->w; x++) {
            int dx = ox + x; if (dx < 0 || dx >= dw) continue;
            const uint8_t *s = src->bits + ((size_t)y * src->w + x) * 4u;
            uint8_t *d = dst + ((size_t)dy * dw + dx) * 4u; uint32_t ia = 255u - s[3];
            uint32_t b = s[0] + (d[0] * ia + 127u) / 255u, g = s[1] + (d[1] * ia + 127u) / 255u, r = s[2] + (d[2] * ia + 127u) / 255u;
            d[0] = (uint8_t)(b > 255 ? 255 : b); d[1] = (uint8_t)(g > 255 ? 255 : g); d[2] = (uint8_t)(r > 255 ? 255 : r); d[3] = 255;
        }
    }
}
static void draw_label(HgGfx *g, uint8_t *bg, int bw, int bh, float dpi, float x, float y, float w, bool dark, const wchar_t *s) {
    float sc = dpi / 96.0f; HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, (int)lroundf(w * sc), (int)lroundf(18 * sc)) && hg_gfx_begin(g, &sf, dpi));
    hg_draw_text(g, s, hg_rc(0, 0, w, 18), 10.0f, 600u, dark ? hg_gray(255, 0.64f) : hg_rgba(HG_SMOKE, 0.60f), 0, 2, 0, 0);
    CHECK(hg_gfx_end(g)); blit_pbgra(bg, bw, bh, &sf, (int)lroundf(x * sc), (int)lroundf(y * sc)); hg_surf_free(&sf);
}

// ---- Unit tests ----
static void test_rec_hud_null_and_bounds(void) {
    uint64_t w[2] = { 0 }; double r[4] = { 0 };
    CHECK(hex_mac_rec_hud_poll(NULL, 2) == 0 && hex_mac_rec_hud_poll(w, 0) == 0 && hex_mac_rec_hud_poll(w, 1) == 0);
    CHECK(hex_mac_rec_hud_get_rect(NULL, 4) == 0 && hex_mac_rec_hud_get_rect(r, 3) == 0 && hex_mac_rec_hud_get_rect(r, 4) == 0);
    CHECK(hex_mac_rec_hud_set_rect(NAN, 0, 10, 10) == 0 && hex_mac_rec_hud_set_rect(0, INFINITY, 10, 10) == 0);
    CHECK(hex_mac_rec_hud_set_rect(0, 0, -1, 10) == 0 && hex_mac_rec_hud_set_rect(0, 0, 10, -0.5) == 0);
    CHECK(hex_mac_rec_hud_set_rect(-640, -20, 320, 200) == 1 && hex_mac_rec_hud_get_rect(r, 4) == 1);
    CHECK(r[0] == -640 && r[1] == -20 && r[2] == 320 && r[3] == 200);
    CHECK(hex_mac_rec_hud_set_rect(10, 10, 0, 100) == 1 && hex_mac_rec_hud_get_rect(r, 4) == 0);
    CHECK(hex_mac_rec_hud_close() == 1 && g_rh_hwnd == NULL);
    CHECK(hex_mac_rec_hud_update(RH_KIND_HIDDEN, 0, 0, 0, 0, 0, 0, 0, NULL, 0) == 1 && g_rh_hwnd == NULL);
    CHECK(hex_mac_rec_hud_update(99, 0, 0, 0, 0, 0, 0, 0, NULL, 0) == 1 && g_rh_hwnd == NULL);
    CHECK(hex_mac_rec_hud_set_display(1) == 1 && hex_mac_rec_hud_set_display(0) == 1);

    drain_rh(); rh_push_action(RH_ACT_NONE, 42); expect_no_act();
    for (uint64_t i = 0; i < 80; i++) rh_push_action(RH_ACT_SET_FPS, i);
    for (uint64_t i = 0; i < RH_RING_CAP; i++) expect_act(RH_ACT_SET_FPS, i);
    expect_no_act();

    RhDevList mics = { 0 }, cams = { 0 }; int ms = 0, cs = 0;
    rh_parse_meta_tsv(L"mic\tUSB Mic\t0\r\nmic\tStudio Mic\ttrue\nmic\t\t1\nbad\tX\t1\ncam\tDesk Cam\t1\ncam\tBuilt-in\n", &mics, &ms, &cams, &cs);
    CHECK(mics.count == 2 && ms == 1 && !wcscmp(mics.items[1], L"Studio Mic") && cams.count == 2 && cs == 0 && !wcscmp(cams.items[0], L"Desk Cam"));
    wchar_t many[1024] = { 0 }; size_t pos = 0;
    for (int i = 0; i < 40; i++) pos += (size_t)_snwprintf(many + pos, 1024 - pos, L"mic\tM%d\n", i);
    rh_parse_meta_tsv(many, &mics, &ms, &cams, &cs);
    CHECK(mics.count == RH_MAX_DEVS && ms == -1 && cams.count == 0);
    rh_dev_clear(&mics); rh_dev_clear(&cams);

    RECT neg_wa = { -1920, -100, 0, 940 }, tiny = { -200, 0, -100, 30 }; float bx = -5000, by = 5000;
    rh_clamp_box_px(&bx, &by, 344, 44, neg_wa, 6); CHECK(bx == -1914.0f && by == 890.0f);
    bx = 100; by = -500; rh_clamp_box_px(&bx, &by, 344, 44, neg_wa, 6); CHECK(bx == -350.0f && by == -94.0f);
    bx = 0; by = 0; rh_clamp_box_px(&bx, &by, 344, 44, tiny, 6); CHECK(bx == -194.0f && by == 6.0f);

    g_rh_test_has_mon = true; g_rh_test_mon = (RECT){ -1920, 0, -640, 720 }; g_rh_test_wa = (RECT){ -1920, 0, -640, 672 };
    const uint8_t bad_utf8[4] = { 0xFF, 0xFE, 'a', 0 };
    CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 99, RH_FLAG_MIC_ON, 0, 0, 0, NAN, -5.0f, bad_utf8, 4) == 1);
    CHECK(g_rh_hwnd && !IsWindowVisible(g_rh_hwnd) && g_rh.st.mode == RH_MODE_AREA && g_rh.st.fps == 60u);
    CHECK(g_rh.st.mic.in == 0.0 && g_rh.st.sys.in == 0.0 && g_rh.anim_ms == 0u && g_rh.win_x < -640);
    size_t big_n = RH_META_MAX + 128u; uint8_t *big = (uint8_t *)malloc(big_n); CHECK(big != NULL);
    memset(big, 'x', big_n); memcpy(big, "mic\tBigMic\t1\n", 13); big[RH_META_MAX - 1u] = 0xC3; big[RH_META_MAX] = 0xA9;
    CHECK(hex_mac_rec_hud_update(RH_KIND_SETUP, 0, RH_FLAG_MIC_ON, 0, 60, 0, 0, 0, big, big_n) == 1);
    CHECK(g_rh.mics.count == 1 && !wcscmp(g_rh.mics.items[0], L"BigMic"));
    free(big); CHECK(hex_mac_rec_hud_close() == 1 && g_rh_hwnd == NULL);
}

static void test_rec_hud_contract(void) {
    g_rh_test_has_mon = true; g_rh_test_mon = (RECT){ 0, 0, 1280, 720 }; g_rh_test_wa = (RECT){ 0, 0, 1280, 672 };
    drain_rh();
    uint64_t fl = RH_FLAG_MIC_ON | RH_FLAG_SYS_ON | RH_FLAG_RECORD_2X | (1u << RH_FLAG_QUALITY_SHIFT) | RH_FLAG_SHOW_KEYS_TILE;
    CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 0, fl, 83000, 60, 0, 0, 0, NULL, 0) == 1);
    CHECK(g_rh_hwnd && !IsWindowVisible(g_rh_hwnd) && !g_rh_kb_hook);
    LONG_PTR want_ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    CHECK((GetWindowLongPtrW(g_rh_hwnd, GWL_EXSTYLE) & want_ex) == want_ex);
    CHECK(SendMessageW(g_rh_hwnd, WM_MOUSEACTIVATE, 0, 0) == MA_NOACTIVATE && GetPropW(g_rh_hwnd, L"NonRudeHWND") == (HANDLE)1);
    DWORD aff = 0; CHECK(GetWindowDisplayAffinity(g_rh_hwnd, &aff) && aff == (DWORD)HG_WDA_EXCLUDE);

    POINT po = { 2, 2 }, pi = { (LONG)lroundf((RH_SH_PAD_X + 20) * g_rh.dpi / 96.0f), (LONG)lroundf((RH_SH_PAD_T + 20) * g_rh.dpi / 96.0f) };
    ClientToScreen(g_rh_hwnd, &po); ClientToScreen(g_rh_hwnd, &pi);
    CHECK(SendMessageW(g_rh_hwnd, WM_NCHITTEST, 0, MAKELPARAM(po.x, po.y)) == HTTRANSPARENT);
    CHECK(SendMessageW(g_rh_hwnd, WM_NCHITTEST, 0, MAKELPARAM(pi.x, pi.y)) == HTCLIENT);

    // 0% CPU when silent; runs while speaking; decays back to 0.
    CHECK(g_rh.anim_ms == 0u);
    CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 0, fl, 83000, 60, 0, 0.5f, 0, NULL, 0) == 1 && g_rh.anim_ms > 0u);
    for (int i = 0; i < 160; i++) rh_tick(0.02);
    CHECK(g_rh.anim_ms == 0u);
    float w0 = g_rh.ww;
    CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 0, fl, 7448000ull, 60, 0, 0, 0, NULL, 0) == 1 && g_rh.ww >= w0);

    // Live bar actions, discard confirm + auto-disarm, and unavailable guards.
    click_rh_tag(RH_HIT_LIVE_STOP);  expect_act(RH_ACT_STOP, 0);
    click_rh_tag(RH_HIT_LIVE_MIC);   expect_act(RH_ACT_TOGGLE_MIC, 0);
    click_rh_tag(RH_HIT_LIVE_SYS);   expect_act(RH_ACT_TOGGLE_SYS, 0);
    click_rh_tag(RH_HIT_LIVE_CAM);   expect_act(RH_ACT_TOGGLE_CAM, 0);
    click_rh_tag(RH_HIT_LIVE_ANNOT); expect_act(RH_ACT_TOGGLE_ANNOT, 0);
    click_rh_tag(RH_HIT_LIVE_ASK_DISCARD); expect_no_act(); CHECK(g_rh.st.discard_confirm_local && g_rh.confirm_armed);
    click_rh_tag(RH_HIT_LIVE_KEEP); expect_no_act(); CHECK(!g_rh.st.discard_confirm_local && !g_rh.confirm_armed);
    click_rh_tag(RH_HIT_LIVE_ASK_DISCARD); g_rh.st.hover_tag = RH_HIT_LIVE_DISCARD;
    (void)SendMessageW(g_rh_hwnd, WM_TIMER, RH_TMR_CONFIRM, 0); CHECK(g_rh.st.discard_confirm_local);
    g_rh.st.hover_tag = RH_HIT_NONE;
    (void)SendMessageW(g_rh_hwnd, WM_TIMER, RH_TMR_CONFIRM, 0); CHECK(!g_rh.st.discard_confirm_local);
    click_rh_tag(RH_HIT_LIVE_ASK_DISCARD); click_rh_tag(RH_HIT_LIVE_DISCARD); expect_act(RH_ACT_DISCARD, 0);

    CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 0, RH_FLAG_MIC_UNAVAIL | RH_FLAG_SYS_UNAVAIL | RH_FLAG_CAM_UNAVAILABLE, 1000, 60, 0, 0, 0, NULL, 0) == 1);
    click_rh_tag(RH_HIT_LIVE_MIC); click_rh_tag(RH_HIT_LIVE_SYS); click_rh_tag(RH_HIT_LIVE_CAM); expect_no_act();

    // Processing pill is click-through and animates spinner.
    CHECK(hex_mac_rec_hud_update(RH_KIND_PROCESSING, 0, 0, 0, 60, 0, 0, 0, NULL, 0) == 1);
    CHECK((GetWindowLongPtrW(g_rh_hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT) && g_rh.anim_ms > 0u);
    CHECK(SendMessageW(g_rh_hwnd, WM_NCHITTEST, 0, MAKELPARAM(pi.x, pi.y)) == HTTRANSPARENT);

    // Setup card, device menus, all 5 Options subpages, and keyboard shortcuts.
    const char *meta = "mic\tStudio Mic\t1\ncam\tDesk Cam\t0\n";
    CHECK(hex_mac_rec_hud_update(RH_KIND_SETUP, 0, fl, 0, 60, 0, 0, 0, (const uint8_t *)meta, strlen(meta)) == 1);
    CHECK(!(GetWindowLongPtrW(g_rh_hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT) && g_rh.anim_ms == 0u);
    click_rh_tag(RH_HIT_MODE_1); expect_act(RH_ACT_SET_MODE, RH_MODE_WINDOW);
    click_rh_tag(RH_HIT_MODE_2); expect_act(RH_ACT_SET_MODE, RH_MODE_SCREEN);
    click_rh_tag(RH_HIT_TILE_CLICKS); expect_act(RH_ACT_TOGGLE_CLICKS, 0);
    click_rh_tag(RH_HIT_TILE_KEYS); expect_act(RH_ACT_TOGGLE_KEYS, 0);
    click_rh_tag(RH_HIT_RECORD); expect_act(RH_ACT_START_RECORD, 0);

    click_rh_tag(RH_HIT_ARROW_MIC); CHECK(g_rh.st.open_menu == RH_MENU_MIC && g_rh.row_n == 3 && g_rh.row_on == 2);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 0); expect_act(RH_ACT_TOGGLE_MIC, 0); CHECK(g_rh.st.open_menu == RH_MENU_NONE);
    click_rh_tag(RH_HIT_ARROW_MIC); click_rh_tag(RH_HIT_MENU_ITEM_BASE + 2);
    expect_act(RH_ACT_SELECT_MIC, 1); expect_act(RH_ACT_TOGGLE_MIC, 0);
    click_rh_tag(RH_HIT_ARROW_CAM); CHECK(g_rh.st.open_menu == RH_MENU_CAM && g_rh.row_n == 3);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 2); expect_act(RH_ACT_SELECT_CAM, 1); expect_act(RH_ACT_TOGGLE_CAM, 0);
    click_rh_tag(RH_HIT_ARROW_CAM); float open_w = g_rh.ww;
    CHECK(hex_mac_rec_hud_update(RH_KIND_SETUP, 0, fl | RH_FLAG_CAM_UNAVAILABLE, 0, 60, 0, 0, 0, NULL, 0) == 1);
    CHECK(g_rh.st.open_menu == RH_MENU_NONE && g_rh.ww < open_w);

    click_rh_tag(RH_HIT_TILE_OPTIONS); CHECK(g_rh.st.open_menu == RH_MENU_OPTIONS);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 0); expect_act(RH_ACT_TOGGLE_2X, 0);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 1); click_rh_tag(RH_HIT_MENU_ITEM_BASE + 3); expect_act(RH_ACT_SET_MAX_H, 1080);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 2); click_rh_tag(RH_HIT_MENU_ITEM_BASE + 2); expect_act(RH_ACT_SET_FPS, 30);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 3); click_rh_tag(RH_HIT_MENU_ITEM_BASE + 2); expect_act(RH_ACT_TOGGLE_HEVC, 0);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 4); click_rh_tag(RH_HIT_MENU_ITEM_BASE + 3); expect_act(RH_ACT_SET_QUALITY, 2);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 5); click_rh_tag(RH_HIT_MENU_ITEM_BASE + 2); expect_act(RH_ACT_SET_CAM_FRAME, 1);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 6); expect_act(RH_ACT_TOGGLE_CLICKS, 0);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 7); expect_act(RH_ACT_TOGGLE_KEYS, 0);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 8); expect_act(RH_ACT_RESTORE_DEFAULTS, 0);
    click_rh_tag(RH_HIT_MENU_ITEM_BASE + 1); CHECK(g_rh.st.options_page == RH_PAGE_SIZE);
    (void)SendMessageW(g_rh_hwnd, WM_KEYDOWN, VK_ESCAPE, 0); CHECK(g_rh.st.options_page == RH_PAGE_ROOT && g_rh.st.open_menu == RH_MENU_OPTIONS);
    (void)SendMessageW(g_rh_hwnd, WM_KEYDOWN, VK_ESCAPE, 0); CHECK(g_rh.st.open_menu == RH_MENU_NONE);
    (void)SendMessageW(g_rh_hwnd, WM_KEYDOWN, VK_ESCAPE, 0); expect_act(RH_ACT_CANCEL, 0);
    (void)SendMessageW(g_rh_hwnd, WM_KEYDOWN, VK_RETURN, 0); expect_act(RH_ACT_START_RECORD, 0);

    // Prompt -> Space + drag-select -> Selection -> resize + WM_CAPTURECHANGED restore.
    // Keep the fake monitor at 1280x720 DIPs at any display DPI so the setup card
    // does not cover the (250, 220) resize handle (e.g. at 200% / 192 DPI).
    float mon_sc = g_rh.dpi > 0.0f ? g_rh.dpi / 96.0f : 1.0f;
    g_rh_test_mon = (RECT){ 0, 0, (LONG)lroundf(1280.0f * mon_sc), (LONG)lroundf(720.0f * mon_sc) };
    g_rh_test_wa = (RECT){ 0, 0, (LONG)lroundf(1280.0f * mon_sc), (LONG)lroundf(672.0f * mon_sc) };
    CHECK(hex_mac_rec_hud_update(RH_KIND_PROMPT, 0, fl, 0, 60, 0, 0, 0, NULL, 0) == 1);
    (void)SendMessageW(g_rh_hwnd, WM_KEYDOWN, VK_SPACE, 0); expect_act(RH_ACT_SET_MODE, RH_MODE_SCREEN);
    g_rh.st.mode = RH_MODE_AREA;
    drag_rh(50, 60, 60, 70, true); CHECK(g_rh.st.kind == RH_KIND_PROMPT);
    drag_rh(50, 60, 250, 220, true); double gr[4] = { 0 };
    CHECK(g_rh.st.kind == RH_KIND_SELECTION && hex_mac_rec_hud_get_rect(gr, 4) == 1);
    CHECK(fabs(gr[0] - 50) <= 1 && fabs(gr[1] - 60) <= 1 && fabs(gr[2] - 200) <= 1 && fabs(gr[3] - 160) <= 1);
    drag_rh(250, 220, 300, 260, true);
    CHECK(fabsf(hg_rw(g_rh.st.sel_rect) - 250) <= 2 && fabsf(hg_rh(g_rh.st.sel_rect) - 200) <= 2);
    HgRect before = g_rh.st.sel_rect; drag_rh(120, 120, 180, 180, false);
    (void)SendMessageW(g_rh_hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(g_rh.drag_kind == RH_DRAG_NONE && g_rh.st.pressed_tag == RH_HIT_NONE && g_rh.st.sel_rect.l == before.l);

    // DPI, theme, stale close, cross-thread update/close, WM_CLOSE, and DestroyWindow.
    CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 0, fl, 1000, 60, 0, 0, 0, NULL, 0) == 1);
    (void)SendMessageW(g_rh_hwnd, WM_DPICHANGED, MAKEWPARAM(144, 144), 0);
    CHECK(g_rh.dpi == 144.0f && g_rh_surf.w == (int)lroundf(g_rh.ww * 1.5f));
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    g_stub_dark = false; (void)SendMessageW(g_rh_hwnd, WM_SETTINGCHANGE, 0, (LPARAM)L"ImmersiveColorSet");
    CHECK(!g_rh.st.dark); g_stub_dark = true;
#endif
    (void)SendMessageW(g_rh_hwnd, RH_WM_CLOSE, 0, 0); CHECK(g_rh_hwnd != NULL);
    run_thread_ok(thr_upd_rh); pump_msgs(); CHECK(g_rh.st.elapsed_ms == 5000u);
    run_thread_ok(thr_close_rh); pump_msgs(); CHECK(!g_rh_hwnd && !g_rh_tid);
    run_thread_ok(thr_close_rh);
    CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 0, fl, 0, 60, 0, 0, 0, (const uint8_t *)meta, strlen(meta)) == 1);
    (void)SendMessageW(g_rh_hwnd, WM_CLOSE, 0, 0);
    CHECK(!g_rh_hwnd && !g_rh.mics.count && !g_rh_surf.dc && !g_rh_gfx.d2d);
    CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 0, fl, 0, 60, 0, 0, 0, (const uint8_t *)meta, strlen(meta)) == 1);
    CHECK(DestroyWindow(g_rh_hwnd) && !g_rh_hwnd && !g_rh_tid && g_rh.st.kind == RH_KIND_HIDDEN && !g_rh.mics.count && !g_rh_surf.dc && !g_rh_gfx.d2d);
    CHECK(hex_mac_rec_hud_set_rect(0, 0, 0, 0) == 1);
}

static void test_cam_pip_contract(void) {
    float w = 0, h = 0, r = 0;
    cp_geometry(0, 180, &w, &h, &r); CHECK(w == 180 && h == 180 && r == 90);
    cp_geometry(1, 200, &w, &h, &r); CHECK(w == 200 && h == 200 && r == 24);
    cp_geometry(2, 200, &w, &h, &r); CHECK(w == 156 && h == 224 && r == 24);
    cp_geometry(3, 10, &w, &h, &r);  CHECK(w == 64 && h == 64 && r == 32);
    cp_geometry(0, 999, &w, &h, &r); CHECK(w == 600 && h == 600 && r == 300);
    cp_geometry(0, NAN, &w, &h, &r); CHECK(w == 180 && h == 180 && r == 90);
    CHECK(cp_pt_in_rrect(hg_rc(0, 0, 100, 100), 50, 50, 50) && !cp_pt_in_rrect(hg_rc(0, 0, 100, 100), 50, 4, 4));
    CHECK(!cp_pt_in_rrect(hg_rc(0, 0, 100, 100), 24, 2, 2) && cp_pt_in_rrect(hg_rc(0, 0, 100, 100), 24, 20, 20));

    uint8_t src[24] = { 10,20,30,0, 40,50,60,7, 0,0,0,0,  70,80,90,0, 1,2,3,9, 0,0,0,0 }, dst[16] = { 0 };
    CHECK(!cp_mirror_rgb32_to_pbgra(NULL, 24, 12, false, 2, 2, dst) && !cp_mirror_rgb32_to_pbgra(src, 12, 12, false, 2, 2, dst));
    CHECK(!cp_mirror_rgb32_to_pbgra(src, 24, 4, false, 2, 2, dst));
    CHECK(cp_mirror_rgb32_to_pbgra(src, 24, 12, false, 2, 2, dst));
    CHECK(dst[0] == 40 && dst[1] == 50 && dst[2] == 60 && dst[3] == 255 && dst[4] == 10 && dst[8] == 1 && dst[12] == 70 && dst[15] == 255);
    CHECK(cp_mirror_rgb32_to_pbgra(src, 24, -12, false, 2, 2, dst) && dst[0] == 1 && dst[4] == 70 && dst[8] == 40 && dst[12] == 10);
    CHECK(cp_mirror_rgb32_to_pbgra(src + 12, 0, -12, true, 2, 2, dst) && dst[0] == 1 && dst[8] == 40);

    CpReaderCb *cb = cp_cb_create(); void *qi = NULL; CHECK(cb != NULL);
    CHECK(cb->iface.lpVtbl->QueryInterface(&cb->iface, &kCp_IID_IUnknown, NULL) == E_POINTER);
    CHECK(cb->iface.lpVtbl->QueryInterface(&cb->iface, &kCp_IID_MediaSource, &qi) == E_NOINTERFACE && !qi);
    CHECK(cb->iface.lpVtbl->QueryInterface(&cb->iface, &kCp_IID_ReaderCb, &qi) == S_OK && qi == cb && cb->iface.lpVtbl->Release(&cb->iface) == 1u);
    CHECK(cb->iface.lpVtbl->OnReadSample(&cb->iface, S_OK, 0, 0, 0, NULL) == S_OK && cb->has_result && WaitForSingleObject(cb->ready_ev, 0) == WAIT_OBJECT_0);
    cb->stopped = true; cb->has_result = false;
    CHECK(cb->iface.lpVtbl->OnReadSample(&cb->iface, E_FAIL, 0, 0, 0, NULL) == S_OK && !cb->has_result);
    CHECK(cb->iface.lpVtbl->OnFlush(&cb->iface, 0) == S_OK && WaitForSingleObject(cb->flush_ev, 0) == WAIT_OBJECT_0);
    CHECK(cb->iface.lpVtbl->OnEvent(&cb->iface, 0, NULL) == S_OK && cb->iface.lpVtbl->Release(&cb->iface) == 0u);

    g_cp_test_has_wa = true; g_cp_test_wa = (RECT){ -1920, 0, 0, 1032 };
    CHECK(hex_mac_cam_pip_set(0, 0, 0, 0, 0) == 1 && !g_cp_hwnd);
    g_cp_test_deny_privacy = true; CHECK(hex_mac_cam_pip_set(1, 0, 48, 48, 180) == 0 && !g_cp_hwnd); g_cp_test_deny_privacy = false;
    CHECK(hex_mac_cam_pip_set(1, 0, 48, 48, 180) == 1 && g_cp_hwnd && !IsWindowVisible(g_cp_hwnd) && !g_cp_worker_running && !g_cp_wake_ev);
    DWORD aff = 99; CHECK(GetWindowDisplayAffinity(g_cp_hwnd, &aff) && aff == 0u); // intentionally captured
    CHECK(SendMessageW(g_cp_hwnd, WM_MOUSEACTIVATE, 0, 0) == MA_NOACTIVATE && GetPropW(g_cp_hwnd, L"NonRudeHWND") == (HANDLE)1);
    float sc = g_cp.dpi / 96.0f;
    CHECK(abs(g_cp.win_x - (int)lroundf(-1920 + (48 - CP_PAD_X) * sc)) <= 1 && abs(g_cp.win_y - (int)lroundf(1032 - (48 + 180 + CP_PAD_T) * sc)) <= 1);

    uint64_t gen = g_cp_gen; g_cp.has_user_origin = true; g_cp.user_origin = (POINT){ -500, 200 };
    CHECK(hex_mac_cam_pip_set(1, 2, 48, 48, 180) == 1 && g_cp_gen == gen && g_cp.shape == 2 && g_cp.user_origin.x == -500 && g_cp.user_origin.y == 200);
    uint8_t px[16 * 16 * 4]; memset(px, 0x80, sizeof(px));
    cp_publish_frame(gen, px, sizeof(px), 64, false, 16, 16); pump_msgs();
    CHECK(g_cp_fw == 16 && g_cp_fh == 16 && !IsWindowVisible(g_cp_hwnd));
    g_cp.dragging = true; (void)SendMessageW(g_cp_hwnd, WM_CAPTURECHANGED, 0, 0); CHECK(!g_cp.dragging);
    (void)SendMessageW(g_cp_hwnd, CP_WM_FAIL, (WPARAM)(gen - 1u), 0); CHECK(g_cp_hwnd != NULL);
    AcquireSRWLockExclusive(&g_cp_lock); g_cp_want = false; ReleaseSRWLockExclusive(&g_cp_lock);
    (void)SendMessageW(g_cp_hwnd, CP_WM_FAIL, (WPARAM)gen, 0); CHECK(!g_cp_hwnd && !g_cp_frame && !g_cp_surf.dc);

    CHECK(hex_mac_cam_pip_set(1, 0, 48, 48, 180) == 1);
    uint64_t gd = g_cp_gen; g_cp_test_deny_privacy = true;
    CHECK(hex_mac_cam_pip_set(1, 0, 48, 48, 180) == 0 && !g_cp_hwnd && !g_cp_want && g_cp_gen > gd);
    g_cp_test_deny_privacy = false;
    CHECK(hex_mac_cam_pip_set(1, 0, 48, 48, 180) == 1);
    run_thread_ok(thr_close_cp); pump_msgs(); CHECK(!g_cp_hwnd && !g_cp_want);
    CHECK(hex_mac_cam_pip_set(1, 1, 48, 48, 180) == 1);
    uint64_t g2 = g_cp_gen; (void)SendMessageW(g_cp_hwnd, WM_CLOSE, 0, 0); CHECK(!g_cp_hwnd && !g_cp_want && g_cp_gen > g2);
    CHECK(hex_mac_cam_pip_set(1, 0, 48, 48, 180) == 1);
    cp_publish_frame(g_cp_gen, px, sizeof(px), 64, false, 16, 16);
    uint64_t g3 = g_cp_gen; CHECK(DestroyWindow(g_cp_hwnd) && !g_cp_hwnd && !g_cp_tid && !g_cp_want && g_cp_gen > g3 && !g_cp_frame && !g_cp_gfx.d2d);
}

static void test_handle_leaks(void) {
    const char *meta = "mic\tStudio Mic\t1\ncam\tDesk Cam\t1\n";
    uint8_t px[32 * 32 * 4]; memset(px, 0x60, sizeof(px));
    g_rh_test_has_mon = true; g_rh_test_mon = (RECT){ 0, 0, 1280, 720 }; g_rh_test_wa = (RECT){ 0, 0, 1280, 672 };
    g_cp_test_has_wa = true; g_cp_test_wa = (RECT){ 0, 0, 1280, 672 };
    HANDLE proc = GetCurrentProcess(); DWORD gdi0 = 0, usr0 = 0;
    for (int i = -2; i < 20; i++) {
        if (i == 0) { gdi0 = GetGuiResources(proc, GR_GDIOBJECTS); usr0 = GetGuiResources(proc, GR_USEROBJECTS); }
        uint64_t m = (uint64_t)((i + 3) % 3);
        CHECK(hex_mac_rec_hud_update(RH_KIND_SETUP, m, RH_FLAG_MIC_ON | RH_FLAG_SHOW_KEYS_TILE, 0, 60, 0, 0, 0, (const uint8_t *)meta, strlen(meta)) == 1);
        CHECK(hex_mac_rec_hud_update(RH_KIND_LIVE, 0, RH_FLAG_MIC_ON | RH_FLAG_CAM_ON, (uint64_t)(i + 2) * 1000u, 60, 0, 0.4f, 0.1f, NULL, 0) == 1);
        CHECK(hex_mac_rec_hud_update(RH_KIND_PROCESSING, 0, 0, 0, 60, 0, 0, 0, NULL, 0) == 1);
        CHECK(hex_mac_rec_hud_close() == 1);
        CHECK(hex_mac_cam_pip_set(1, m, 48, 48, 180) == 1);
        cp_publish_frame(g_cp_gen, px, sizeof(px), 128, false, 32, 32); pump_msgs();
        CHECK(hex_mac_cam_pip_set(0, 0, 0, 0, 0) == 1);
    }
    DWORD gdi1 = GetGuiResources(proc, GR_GDIOBJECTS), usr1 = GetGuiResources(proc, GR_USEROBJECTS);
    printf("handles: GDI %lu -> %lu (delta %ld), USER %lu -> %lu (delta %ld)\n",
           (unsigned long)gdi0, (unsigned long)gdi1, (long)gdi1 - (long)gdi0, (unsigned long)usr0, (unsigned long)usr1, (long)usr1 - (long)usr0);
    CHECK(gdi1 == gdi0 && usr1 == usr0);
}

// ---- Offscreen production-draw PNG rendering ----
static void seed_meters(RhState *st, double ma, double sa) {
    rh_meter_reset(&st->mic); rh_meter_reset(&st->sys);
    for (int i = 0; i < 90; i++) {
        rh_meter_feed(&st->mic, ma * (0.55 + 0.45 * sin(i * 0.31))); rh_meter_feed(&st->sys, sa * (0.60 + 0.40 * sin(i * 0.23)));
        (void)rh_meter_step(&st->mic, 1.0 / 60.0); (void)rh_meter_step(&st->sys, 1.0 / 60.0);
    }
}
static void blit_rh(HgGfx *g, uint8_t *bg, int bw, int bh, float dpi, float ox, float oy, float ww, float wh, RhCtrl *c) {
    float sc = dpi / 96.0f; HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, (int)lroundf(ww * sc), (int)lroundf(wh * sc)) && hg_gfx_begin(g, &sf, dpi));
    rh_draw(c, g, ww, wh, dpi); CHECK(hg_gfx_end(g));
    blit_pbgra(bg, bw, bh, &sf, (int)lroundf(ox * sc), (int)lroundf(oy * sc)); hg_surf_free(&sf);
}
static void render_bars_sheet(const wchar_t *path, bool dark, float dpi) {
    float sc = dpi / 96.0f; int bw = (int)lroundf(456 * sc), bh = (int)lroundf(520 * sc);
    uint8_t *bg = make_backdrop(bw, bh, dark); HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    const struct { const wchar_t *lbl; uint64_t kind, fl, ms; double ma, sa; int hov; } rows[6] = {
        { L"LIVE RECORDING (MIC + SYS + CAM ON)", RH_KIND_LIVE, RH_FLAG_MIC_ON | RH_FLAG_SYS_ON | RH_FLAG_CAM_ON, 83000, 0.055, 0.008, 0 },
        { L"LIVE MUTED (MIC + SYS OFF, ANNOTATE ON)", RH_KIND_LIVE, RH_FLAG_ANNOT_ON, 245000, 0, 0, 0 },
        { L"LIVE 100M+ (MIC UNAVAIL, SYS AUDIO METER)", RH_KIND_LIVE, RH_FLAG_SYS_ON | RH_FLAG_MIC_UNAVAIL | RH_FLAG_CAM_UNAVAILABLE, 7448000ull, 0, 0.04, RH_HIT_LIVE_STOP },
        { L"LIVE DISCARD CONFIRMATION", RH_KIND_LIVE, RH_FLAG_MIC_ON | RH_FLAG_DISCARD_CONFIRM, 83000, 0, 0, RH_HIT_LIVE_DISCARD },
        { L"PROCESSING PILL (CLICK-THROUGH)", RH_KIND_PROCESSING, 0, 0, 0, 0, 0 },
        { L"PROMPT PILL (AREA SELECT)", RH_KIND_PROMPT, 0, 0, 0, 0, 0 },
    };
    for (int i = 0; i < 6; i++) {
        float y = 14.0f + (float)i * 82.0f; draw_label(&g, bg, bw, bh, dpi, 32, y, 390, dark, rows[i].lbl);
        RhCtrl c = { .mic_sel = -1, .cam_sel = -1, .dpi = dpi };
        c.st.kind = rows[i].kind; c.st.flags = rows[i].fl; c.st.elapsed_ms = rows[i].ms;
        c.st.dark = dark; c.st.reduced_motion = true; c.st.fps = 60; c.st.now = 0.35; c.st.hover_tag = rows[i].hov;
        seed_meters(&c.st, rows[i].ma, rows[i].sa);
        if (rows[i].kind == RH_KIND_PROMPT) {
            HgSurface sf = { 0 };
            CHECK(hg_surf_ensure(&sf, (int)lroundf(340 * sc), (int)lroundf(84 * sc)) && hg_gfx_begin(&g, &sf, dpi));
            HgRect pr = hg_rc(RH_SH_PAD_X, 18, hg_rw(rh_prompt_rect(&g, hg_rc(0, 0, 340, 84))), RH_PROMPT_H);
            hg_draw_glass_pill(&g, pr, RH_PROMPT_H * 0.5f, dark, true, 0.25f);
            rh_draw_prompt(&g, pr, &c.st); hg_draw_glass_rim(&g, pr, RH_PROMPT_H * 0.5f, dark, fmaxf(0.5f, 96.0f / dpi));
            CHECK(hg_gfx_end(&g)); blit_pbgra(bg, bw, bh, &sf, (int)lroundf(4 * sc), (int)lroundf((y + 4) * sc)); hg_surf_free(&sf);
        } else {
            float ww = (rows[i].kind == RH_KIND_LIVE ? rh_live_width(&g, rows[i].ms) : rh_processing_width(&g)) + 2 * RH_SH_PAD_X;
            blit_rh(&g, bg, bw, bh, dpi, 4, y + 2, ww, RH_LIVE_CELL + RH_SH_PAD_T + RH_SH_PAD_B, &c);
        }
    }
    CHECK(save_png_bgra(path, bg, (UINT)bw, (UINT)bh)); free(bg); hg_gfx_free(&g);
}
static void render_setup_sheet(const wchar_t *path, bool dark, float dpi) {
    float sc = dpi / 96.0f; int bw = (int)lroundf(660 * sc), bh = (int)lroundf(740 * sc);
    uint8_t *bg = make_backdrop(bw, bh, dark); HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    draw_label(&g, bg, bw, bh, dpi, 34, 10, 560, dark, L"SETUP CARD (5 TOGGLES) + OPTIONS POPOVER");
    RhCtrl c = { .mic_sel = 0, .cam_sel = -1, .dpi = dpi, .card_ox = RH_SH_PAD_X };
    c.st.kind = RH_KIND_SETUP; c.st.mode = RH_MODE_AREA; c.st.dark = dark; c.st.fps = 60; c.st.max_height = 1080;
    c.st.flags = RH_FLAG_MIC_ON | RH_FLAG_CLICKS_ON | RH_FLAG_RECORD_2X | (1u << RH_FLAG_QUALITY_SHIFT) | RH_FLAG_SHOW_KEYS_TILE;
    c.st.open_menu = RH_MENU_OPTIONS; c.st.hover_tag = RH_HIT_MENU_ITEM_BASE + 2;
    blit_rh(&g, bg, bw, bh, dpi, 6, 14, RH_SETUP_W + RH_MENU_GAP + RH_OPT_W + 2 * RH_SH_PAD_X, RH_OPT_H_TOTAL + RH_SH_PAD_T + RH_SH_PAD_B, &c);

    draw_label(&g, bg, bw, bh, dpi, 34, 240, 290, dark, L"OPTIONS SUBPAGE (CAMERA FRAME)");
    HgSurface sf = { 0 }; float sw = RH_OPT_W + 2 * RH_SH_PAD_X;
    c.st.options_page = RH_PAGE_CAM_FRAME; c.st.hover_tag = RH_HIT_MENU_ITEM_BASE + 2;
    CHECK(hg_surf_ensure(&sf, (int)lroundf(sw * sc), (int)lroundf(264 * sc)) && hg_gfx_begin(&g, &sf, dpi));
    HgRect mr = hg_rc(RH_SH_PAD_X, 18, RH_OPT_W, hg_rh(rh_menu_rect(&g, &c.st, hg_rc(0, 0, sw, 264), hg_rc(RH_SH_PAD_X, 18, 0, 0), 0)));
    hg_draw_glass_pill(&g, mr, HG_POP_R, dark, true, 0.5f); rh_draw_menu(&g, &g, mr, &c.st, NULL, 0, -1, NULL);
    hg_draw_glass_rim(&g, mr, HG_POP_R, dark, fmaxf(0.5f, 96.0f / dpi));
    CHECK(hg_gfx_end(&g)); blit_pbgra(bg, bw, bh, &sf, (int)lroundf(6 * sc), (int)lroundf(246 * sc)); hg_surf_free(&sf);

    draw_label(&g, bg, bw, bh, dpi, 34, 496, 560, dark, L"SETUP CARD (4 TOGGLES, CAM UNAVAILABLE) + MICROPHONE MENU");
    RhCtrl c2 = { .mic_sel = 1, .cam_sel = -1, .dpi = dpi, .card_ox = RH_SH_PAD_X };
    c2.st.kind = RH_KIND_SETUP; c2.st.mode = RH_MODE_WINDOW; c2.st.dark = dark; c2.st.fps = 60;
    c2.st.flags = RH_FLAG_MIC_ON | RH_FLAG_SYS_ON | RH_FLAG_CAM_UNAVAILABLE; c2.st.open_menu = RH_MENU_MIC;
    (void)rh_dev_add(&c2.mics, L"USB Condenser", 13, false); (void)rh_dev_add(&c2.mics, L"Studio Microphone", 17, false);
    blit_rh(&g, bg, bw, bh, dpi, 6, 502, RH_SETUP_W + RH_MENU_GAP + RH_DEV_W + 2 * RH_SH_PAD_X, RH_SETUP_H + RH_SH_PAD_T + RH_SH_PAD_B, &c2);
    rh_dev_clear(&c2.mics); CHECK(save_png_bgra(path, bg, (UINT)bw, (UINT)bh)); free(bg); hg_gfx_free(&g);
}
static void render_selection_png(const wchar_t *path, bool dark, float dpi) {
    float sc = dpi / 96.0f; int bw = (int)lroundf(560 * sc), bh = (int)lroundf(380 * sc);
    uint8_t *bg = make_backdrop(bw, bh, dark); HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    RhCtrl c = { .mic_sel = -1, .cam_sel = -1, .dpi = dpi };
    c.st.kind = RH_KIND_SELECTION; c.st.mode = RH_MODE_AREA; c.st.dark = dark; c.st.flags = RH_FLAG_MIC_ON | RH_FLAG_SYS_ON;
    c.st.hide_setup_in_sel = c.st.has_sel_rect = c.st.reduced_motion = true; c.st.sel_rect = hg_rc(48, 36, 464, 276);
    seed_meters(&c.st, 0.055, 0.018); blit_rh(&g, bg, bw, bh, dpi, 0, 0, 560, 380, &c);
    CHECK(save_png_bgra(path, bg, (UINT)bw, (UINT)bh)); free(bg); hg_gfx_free(&g);
}
static void render_cam_pip_sheet(const wchar_t *path, bool dark, float dpi) {
    const uint32_t fw = 320, fh = 240;
    uint8_t *raw = (uint8_t *)malloc(fw * fh * 4u), *mir = (uint8_t *)malloc(fw * fh * 4u); CHECK(raw && mir);
    for (uint32_t y = 0; y < fh; y++) {
        float v = (float)y / (float)(fh - 1);
        for (uint32_t x = 0; x < fw; x++) {
            float u = (float)x / (float)(fw - 1), dx = (u - 0.5f) * 1.333f, dy = v - 0.48f, dist = sqrtf(dx * dx + dy * dy);
            float orb = expf(-dist * dist * 8.5f), ring = expf(-powf(dist - 0.28f, 2.0f) * 260.0f);
            float key = expf(-((u - 0.34f) * (u - 0.34f) * 28.0f + (v - 0.34f) * (v - 0.34f) * 28.0f));
            uint8_t *p = raw + ((size_t)y * fw + x) * 4u;
            p[0] = (uint8_t)hg_clampf(68 + 76 * (1 - u) + 120 * orb + 45 * key + 155 * ring, 0, 255);
            p[1] = (uint8_t)hg_clampf(32 + 54 * (1 - v) + 92 * orb + 110 * key + 120 * ring, 0, 255);
            p[2] = (uint8_t)hg_clampf(24 + 42 * u + 165 * orb + 70 * key + 40 * ring, 0, 255); p[3] = 0;
        }
    }
    CHECK(cp_mirror_rgb32_to_pbgra(raw, fw * fh * 4u, (LONG)(fw * 4u), false, fw, fh, mir));
    float sc = dpi / 96.0f; int bw = (int)lroundf(820 * sc), bh = (int)lroundf(286 * sc);
    uint8_t *bg = make_backdrop(bw, bh, dark); HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    const struct { const wchar_t *lbl; uint64_t sh; double sz; float x; bool f; } it[4] = {
        { L"CIRCLE (SHAPE 0, 180 DIP)", 0, 180, 12, true }, { L"SQUARE (SHAPE 1, 180 DIP)", 1, 180, 232, true },
        { L"PORTRAIT (SHAPE 2, 180 DIP)", 2, 180, 452, true }, { L"NO FRAME (120 DIP)", 0, 120, 634, false },
    };
    for (int i = 0; i < 4; i++) {
        float cw, ch, cr; cp_geometry(it[i].sh, it[i].sz, &cw, &ch, &cr);
        draw_label(&g, bg, bw, bh, dpi, it[i].x + CP_PAD_X, 16, 190, dark, it[i].lbl);
        HgSurface sf = { 0 };
        CHECK(hg_surf_ensure(&sf, (int)lroundf((cw + 2 * CP_PAD_X) * sc), (int)lroundf((ch + CP_PAD_T + CP_PAD_B) * sc)) && hg_gfx_begin(&g, &sf, dpi));
        cp_draw(&g, cw, ch, cr, 1.0f, dark, dpi, it[i].f ? mir : NULL, fw, fh); CHECK(hg_gfx_end(&g));
        blit_pbgra(bg, bw, bh, &sf, (int)lroundf(it[i].x * sc), (int)lroundf((32 + (202 - ch) * 0.5f) * sc)); hg_surf_free(&sf);
    }
    CHECK(save_png_bgra(path, bg, (UINT)bw, (UINT)bh)); free(raw); free(mir); free(bg); hg_gfx_free(&g);
}
static void render_all(const char *dir_utf8) {
    wchar_t dir[MAX_PATH], p[MAX_PATH];
    MultiByteToWideChar(CP_UTF8, 0, dir_utf8, -1, dir, MAX_PATH); CreateDirectoryW(dir, NULL);
    const struct { const wchar_t *n; int k; bool d; float dpi; } jobs[12] = {
        { L"rec_hud_bars_dark_100.png", 0, true, 96 },   { L"rec_hud_bars_dark_150.png", 0, true, 144 },
        { L"rec_hud_bars_light_100.png", 0, false, 96 }, { L"rec_hud_bars_light_150.png", 0, false, 144 },
        { L"rec_hud_setup_dark_100.png", 1, true, 96 },  { L"rec_hud_setup_dark_150.png", 1, true, 144 },
        { L"rec_hud_setup_light_100.png", 1, false, 96 },{ L"rec_hud_setup_light_150.png", 1, false, 144 },
        { L"rec_hud_sel_dark_150.png", 2, true, 144 },   { L"cam_pip_dark_100.png", 3, true, 96 },
        { L"cam_pip_dark_150.png", 3, true, 144 },       { L"cam_pip_light_150.png", 3, false, 144 },
    };
    for (int i = 0; i < 12; i++) {
        _snwprintf(p, MAX_PATH, L"%ls\\%ls", dir, jobs[i].n);
        if (jobs[i].k == 0) render_bars_sheet(p, jobs[i].d, jobs[i].dpi);
        else if (jobs[i].k == 1) render_setup_sheet(p, jobs[i].d, jobs[i].dpi);
        else if (jobs[i].k == 2) render_selection_png(p, jobs[i].d, jobs[i].dpi);
        else render_cam_pip_sheet(p, jobs[i].d, jobs[i].dpi);
    }
    printf("rendered 12 PNGs into %s\n", dir_utf8);
}

int main(int argc, char **argv) {
    (void)SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    const char *out_dir = NULL;
    for (int i = 1; i < argc; i++) if (!strcmp(argv[i], "--out") && i + 1 < argc) out_dir = argv[++i];
    test_rec_hud_null_and_bounds(); test_rec_hud_contract(); test_cam_pip_contract(); test_handle_leaks();
    if (out_dir) render_all(out_dir);
    if (SUCCEEDED(chr)) CoUninitialize();
    printf("ok: test_overlays_rec_win (%d checks)\n", g_checks);
    return 0;
}
