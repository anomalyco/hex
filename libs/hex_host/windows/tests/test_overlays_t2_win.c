// Standalone C11 test + offscreen PNG renderer for Windows 11 Tier-2 screenshot overlays:
// screen_picker_win.c, thumb_stack_win.c (+ drag_drop_win.h), and shot_pin_win.c.
// Strictly headless and non-invasive: never calls ShowWindow, never installs global hooks,
// never captures the real desktop, and never enumerates real window titles.
// Pass --out <dir> to render production-draw PNGs over synthetic gradient/grid scenes.
#define HEX_WIN_OVERLAY_TEST 1
#include "../screen_picker_win.c"
#include "../thumb_stack_win.c"
#include "../shot_pin_win.c"
#include <shellapi.h>

#ifndef HEX_TEST_WITH_RUNTIME_WIN
static int g_st_inits, g_st_wakes, g_st_pb_calls, g_st_reveal_calls, g_st_dlg_calls;
static bool g_st_dark = true;
static hex_mac_key_intercept_fn g_st_intercept = NULL;
static const char *g_st_wins_tsv =
    "1001\t42\t120\t120\t460\t300\teditor.exe\tLatency Report\n"
    "1002\t43\t-1600\t80\t900\t600\tnotes.exe\t\n"
    "1003\t44\t10\t10\t2\t2\ttiny.exe\tTooSmall\n"
    "1004\t45\t200\t180\t520\t340\tbrowser.exe\tBehind Window\n";

void hx_win_init_once(void) { g_st_inits++; }
void hex_mac_wake_ui(void) { g_st_wakes++; }
bool hx_win_apps_use_dark_theme(void) { return g_st_dark; }
void hex_mac_hotkey_set_picker_intercept(hex_mac_key_intercept_fn fn) { g_st_intercept = fn; }

wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) return (wchar_t *)calloc(1, sizeof(wchar_t));
    if (!src || len > (uint64_t)INT_MAX || memchr(src, 0, (size_t)len)) return NULL;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (n <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc(((size_t)n + 1u) * sizeof(wchar_t));
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, n) != n) { free(w); return NULL; }
    w[n] = L'\0'; return w;
}
typedef struct { HMONITOR want; uint64_t idx, found; RECT rc; } StMonCtx;
static BOOL CALLBACK st_mon_cb(HMONITOR hm, HDC dc, LPRECT r, LPARAM lp) {
    (void)dc; StMonCtx *c = (StMonCtx *)lp; c->idx++;
    if (hm == c->want) {
        MONITORINFO mi = { .cbSize = sizeof(mi) };
        c->rc = GetMonitorInfoW(hm, &mi) ? mi.rcMonitor : (r ? *r : (RECT){ 0, 0, 1280, 720 });
        c->found = c->idx; return FALSE;
    }
    return TRUE;
}
uint64_t hx_win_monitor_id(HMONITOR mon, RECT *out_rc) {
    StMonCtx c = { .want = mon };
    (void)EnumDisplayMonitors(NULL, NULL, st_mon_cb, (LPARAM)&c);
    if (c.found && out_rc) *out_rc = c.rc;
    return c.found;
}
uint64_t hex_mac_screen_list_windows(uint8_t *out, uint64_t cap) {
    if (!out || !cap) return 0u;
    size_t n = strlen(g_st_wins_tsv);
    if (n > cap) n = (size_t)cap;
    memcpy(out, g_st_wins_tsv, n); return (uint64_t)n;
}
uint64_t hex_mac_win_pb_write_file(const uint8_t *p, uint64_t n) { (void)p; (void)n; g_st_pb_calls++; return 1u; }
uint64_t hex_mac_win_reveal_path(const uint8_t *p, uint64_t n) { (void)p; (void)n; g_st_reveal_calls++; return 1u; }
uint64_t hex_mac_win_file_dialog(uint64_t m, const uint8_t *t, uint64_t tl, const uint8_t *d, uint64_t dl,
                                 const uint8_t *e, uint64_t el, uint8_t *o, uint64_t oc) {
    (void)m; (void)t; (void)tl; (void)d; (void)dl; (void)e; (void)el; (void)o; (void)oc;
    g_st_dlg_calls++; return 0u;
}
#endif

static int g_checks = 0;
#define CHECK(expr) do { g_checks++; if (!(expr)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #expr); exit(1); } } while (0)
static uint64_t dummy_intercept(uint64_t a, uint64_t b, uint64_t c, uint64_t d) { (void)a; (void)b; (void)c; (void)d; return 0u; }

// ---- WIC PNG writer & synthetic gradient/grid scene (zero real desktop pixels) ----
static bool save_png(const wchar_t *path, const uint8_t *bgra, UINT w, UINT h) {
    IWICImagingFactory *fac = NULL; IWICStream *stm = NULL; IWICBitmapEncoder *enc = NULL;
    IWICBitmapFrameEncode *frm = NULL; IPropertyBag2 *bag = NULL;
    WICPixelFormatGUID fmt = GUID_WICPixelFormat32bppBGRA; bool ok = false;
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
        SUCCEEDED(IWICBitmapFrameEncode_Commit(frm)) && SUCCEEDED(IWICBitmapEncoder_Commit(enc))) ok = true;
    if (bag) IPropertyBag2_Release(bag); if (frm) IWICBitmapFrameEncode_Release(frm);
    if (enc) IWICBitmapEncoder_Release(enc); if (stm) IWICStream_Release(stm); if (fac) IWICImagingFactory_Release(fac);
    return ok;
}

static void fill_bg(uint8_t *dst, int w, int h, bool dark, bool grid) {
    for (int y = 0; y < h; y++) {
        float v = (float)y / (float)(h > 1 ? h - 1 : 1);
        for (int x = 0; x < w; x++) {
            float u = (float)x / (float)(w > 1 ? w - 1 : 1);
            float g1 = expf(-((u - 0.25f) * (u - 0.25f) * 6.0f + (v - 0.32f) * (v - 0.32f) * 5.0f));
            float g2 = expf(-((u - 0.78f) * (u - 0.78f) * 6.5f + (v - 0.74f) * (v - 0.74f) * 5.5f));
            float r = dark ? (18 + 14 * u + 28 * g1 + 46 * g2) : (214 + 18 * u - 24 * g1 + 16 * g2);
            float g = dark ? (24 + 18 * v + 72 * g1 + 36 * g2) : (224 + 12 * (1 - v) - 6 * g1 + 6 * g2);
            float b = dark ? (42 + 24 * (1 - v) + 122 * g1 + 92 * g2) : (240 + 10 * v + 12 * g1 - 10 * g2);
            if (grid && ((x % 32 == 0) || (y % 32 == 0))) { float d = dark ? 12.0f : -12.0f; r += d; g += d; b += d; }
            uint8_t *p = dst + ((size_t)y * w + x) * 4u;
            p[0] = (uint8_t)hg_clampf(b, 0, 255); p[1] = (uint8_t)hg_clampf(g, 0, 255);
            p[2] = (uint8_t)hg_clampf(r, 0, 255); p[3] = 255;
        }
    }
}

static void blit_pbgra(uint8_t *dst, int dw, int dh, const HgSurface *src, int ox, int oy, float op) {
    uint32_t k = (uint32_t)lroundf(hg_clampf(op, 0.0f, 1.0f) * 255.0f);
    for (int y = 0; y < src->h; y++) {
        int dy = oy + y; if (dy < 0 || dy >= dh) continue;
        for (int x = 0; x < src->w; x++) {
            int dx = ox + x; if (dx < 0 || dx >= dw) continue;
            const uint8_t *s = src->bits + ((size_t)y * src->w + x) * 4u;
            uint8_t *d = dst + ((size_t)dy * dw + dx) * 4u;
            uint32_t sa = (s[3] * k + 127u) / 255u, ia = 255u - sa;
            for (int c = 0; c < 3; c++) { uint32_t v = (s[c] * k + 127u) / 255u + (d[c] * ia + 127u) / 255u; d[c] = (uint8_t)(v > 255u ? 255u : v); }
            d[3] = 255;
        }
    }
}

static void draw_label(HgGfx *g, uint8_t *bg, int bw, int bh, float dpi, float x, float y, bool dark, const wchar_t *s) {
    float sc = dpi / 96.0f; HgSurface ls = { 0 };
    int lw = (int)lroundf(260 * sc), lh = (int)lroundf(18 * sc);
    CHECK(hg_surf_ensure(&ls, lw, lh) && hg_gfx_begin(g, &ls, dpi));
    hg_draw_text(g, s, hg_rc(0, 0, 260, 18), 10.0f, 600u, dark ? hg_rgba(0xFFFFFFu, 0.66f) : hg_rgba(HG_SMOKE, 0.62f), 0, 2, 0, 0);
    CHECK(hg_gfx_end(g)); blit_pbgra(bg, bw, bh, &ls, (int)lroundf(x * sc), (int)lroundf(y * sc), 1.0f); hg_surf_free(&ls);
}

// Draws a crisp synthetic "app chart" image (for thumbnail & pin fixtures).
static void make_synth_shot(const wchar_t *path, int w, int h, bool light_card) {
    HgGfx g = { 0 }; HgSurface s = { 0 };
    CHECK(hg_surf_ensure(&s, w, h) && hg_gfx_begin(&g, &s, 96.0f));
    float fw = (float)w, fh = (float)h;
    hg_fill_rrect_vgrad(&g, hg_rc(0, 0, fw, fh), 0,
                        hg_rgba(light_card ? 0xF5F7FCu : 0x161B28u, 1), hg_rgba(light_card ? 0xE2E8F4u : 0x0D1018u, 1));
    for (float gx = 32; gx < fw; gx += 32) hg_fill_rect(&g, hg_rc(gx, 0, 1, fh), hg_gray(light_card ? 0 : 255, 0.05f));
    for (float gy = 32; gy < fh; gy += 32) hg_fill_rect(&g, hg_rc(0, gy, fw, 1), hg_gray(light_card ? 0 : 255, 0.05f));
    HgRect c = hg_rc(22, 20, fw - 44, fh - 40);
    hg_fill_rrect(&g, c, 12, hg_rgba(light_card ? 0xFFFFFFu : 0x1E2536u, 0.96f));
    hg_stroke_rrect(&g, hg_inset(c, 0.5f, 0.5f), 12, 1, hg_gray(light_card ? 0 : 255, 0.12f));
    hg_draw_text(&g, L"Synthetic Fixture: Capture Latency", hg_rc(c.l + 18, c.t + 14, hg_rw(c) - 36, 22),
                 14.0f, 600u, hg_rgba(light_card ? 0x141720u : 0xF4F6FCu, 1), 0, 2, 0, 0);
    hg_draw_text(&g, L"p50 42 ms   p95 68 ms   16 kHz mono", hg_rc(c.l + 18, c.t + 36, hg_rw(c) - 36, 18),
                 11.0f, 500u, hg_rgba(light_card ? 0x525A6Bu : 0x9AA6BEu, 1), 0, 2, HG_TF_TABULAR, 0);
    static const float bars[8] = { 0.42f, 0.68f, 0.54f, 0.86f, 0.62f, 0.92f, 0.48f, 0.74f };
    static const uint32_t cols[2] = { 0x3B82F6u, 0x10B981u };
    float bx0 = c.l + 20, bw_all = hg_rw(c) - 40, step = bw_all / 8.0f, base = c.b - 20, mh = fmaxf(24.0f, hg_rh(c) - 86.0f);
    for (int i = 0; i < 8; i++) { float bh = mh * bars[i]; hg_fill_rrect(&g, hg_rc(bx0 + i * step + 4, base - bh, fmaxf(6.0f, step - 10), bh), 5, hg_rgba(cols[i == 5 ? 1 : 0], 0.92f)); }
    CHECK(hg_gfx_end(&g));
    for (size_t i = 3; i < (size_t)w * h * 4u; i += 4) s.bits[i] = 255;
    CHECK(save_png(path, s.bits, (UINT)w, (UINT)h));
    hg_surf_free(&s); hg_gfx_free(&g);
}

// Builds a synthetic desktop canvas (PBGRA, opaque) with two fake geometric cards for picker renders.
static uint8_t *make_synth_desktop(int pw, int ph, float dpi, bool dark) {
    uint8_t *bg = (uint8_t *)malloc((size_t)pw * ph * 4u); CHECK(bg != NULL);
    fill_bg(bg, pw, ph, dark, true);
    HgGfx g = { 0 }; HgSurface s = { 0 };
    CHECK(hg_surf_ensure(&s, pw, ph) && hg_gfx_begin(&g, &s, dpi));
    // Left synthetic window card (matches window-snap highlight rect: 96,120,460,300 DIP)
    HgRect w1 = hg_rc(96, 120, 460, 300);
    hg_draw_shadow_rrect(&g, w1, 10, 14, 5, dark ? 0.36f : 0.16f);
    hg_fill_rrect(&g, w1, 10, hg_rgba(dark ? 0x1A202Eu : 0xFFFFFFu, 0.98f));
    hg_stroke_rrect(&g, hg_inset(w1, 0.5f, 0.5f), 10, 1, hg_gray(dark ? 255 : 0, 0.14f));
    hg_fill_rect(&g, hg_rc(w1.l + 1, w1.t + 34, hg_rw(w1) - 2, 1), hg_gray(dark ? 255 : 0, 0.08f));
    hg_draw_text(&g, L"Latency Report (Synthetic Sample)", hg_rc(w1.l + 16, w1.t, 360, 34), 12, 600u,
                 hg_rgba(dark ? 0xEEF2FAu : 0x181C24u, 1), 0, 2, 0, 0);
    static const float bh[7] = { 70, 118, 92, 156, 130, 178, 104 };
    for (int i = 0; i < 7; i++)
        hg_fill_rrect(&g, hg_rc(w1.l + 32 + i * 56, w1.b - 36 - bh[i], 38, bh[i]), 6,
                      hg_rgba(i == 5 ? 0x30D158u : (i == 3 ? 0x0A84FFu : 0x5B7CFFu), 0.90f));
    // Crisp high-contrast target marker at (430, 310) DIP so the pixel loupe shows sharp pixels.
    hg_fill_rect(&g, hg_rc(420, 300, 20, 20), hg_rgba(0xFF9F0Au, 1));
    hg_fill_rect(&g, hg_rc(430, 300, 10, 10), hg_rgba(0x0A84FFu, 1));
    hg_fill_rect(&g, hg_rc(420, 310, 10, 10), hg_rgba(0x30D158u, 1));
    // Right synthetic notes card
    HgRect w2 = hg_rc(590, 150, 240, 240);
    hg_draw_shadow_rrect(&g, w2, 10, 12, 4, dark ? 0.30f : 0.14f);
    hg_fill_rrect(&g, w2, 10, hg_rgba(dark ? 0x202636u : 0xF9FAFDu, 0.96f));
    hg_stroke_rrect(&g, hg_inset(w2, 0.5f, 0.5f), 10, 1, hg_gray(dark ? 255 : 0, 0.12f));
    hg_draw_text(&g, L"Sample OCR Paragraph", hg_rc(w2.l + 16, w2.t + 14, 208, 22), 12.5f, 600u,
                 hg_rgba(dark ? 0xF2F5FCu : 0x181C24u, 1), 0, 2, 0, 0);
    hg_draw_text(&g, L"Synthetic grid and gradient test canvas.\nZero real desktop pixels captured.\n\nPress Space to snap windows.",
                 hg_rc(w2.l + 16, w2.t + 44, 208, 160), 11.5f, 400u,
                 hg_rgba(dark ? 0xB8C2D6u : 0x454D5Eu, 1), 0, 0, HG_TF_WRAP, 18.0f);
    CHECK(hg_gfx_end(&g));
    blit_pbgra(bg, pw, ph, &s, 0, 0, 1.0f);
    hg_surf_free(&s); hg_gfx_free(&g);
    return bg;
}

// ---- 1. Screen picker contract tests ----
static void test_picker_contract(void) {
    uint64_t words[4] = { 9, 9, 9, 9 }; double rect[4] = { 9, 9, 9, 9 };
    CHECK(hex_mac_picker_poll(NULL, 0, NULL, 0) == 0u);
    CHECK(hex_mac_picker_poll(words, 4, rect, 4) == 0u);

    // Coordinate conversion: negative-x secondary monitor at 150% DPI.
    SpMon neg = { .did = 2, .rc = { -2880, -180, 0, 1440 }, .dpi = 144.0f };
    double r4[4] = { 0 };
    sp_sel_to_px(&neg, hg_rc(100.0f, 40.0f, 200.0f, 100.0f), r4);
    CHECK(r4[0] == -2730.0 && r4[1] == -120.0 && r4[2] == 300.0 && r4[3] == 150.0);
    sp_sel_to_px(&neg, hg_rc(-50.0f, 0.0f, 5000.0f, 0.1f), r4);
    CHECK(r4[0] == -2880.0 && r4[2] == 2880.0 && r4[3] == 1.0);

    // Reuse of mac/screen_picker_geom.h (zero-area rejected, record snaps to 36 DIP).
    double rx, ry, rw, rh;
    CHECK(!hex_picker_finalize_rect(50, 50, 50, 80, 800, 600, 0, &rx, &ry, &rw, &rh));
    CHECK(hex_picker_finalize_rect(50, 50, 60, 58, 800, 600, 1, &rx, &ry, &rw, &rh) && rw == 36.0 && rh == 36.0);

    // 8 resize handles + interior move + clamping.
    HgRect base = hg_rc(100, 100, 200, 120);
    HgPt hp[8]; sp_handle_pts(base, hp);
    for (int i = 0; i < 8; i++) CHECK(sp_hit_handle(base, hp[i].x, hp[i].y) == i + 1);
    CHECK(sp_hit_handle(base, 200, 160) == SP_H_MOVE && sp_hit_handle(base, 10, 10) == SP_H_NONE);
    HgRect mv = sp_apply_handle(base, SP_H_MOVE, -500, 900, 500, 400, false);
    CHECK(mv.l == 0 && mv.t == 280 && hg_rw(mv) == 200 && hg_rh(mv) == 120);
    HgRect rs = sp_apply_handle(base, SP_H_NW, 500, 500, 500, 400, true);
    CHECK(fabsf(hg_rw(rs) - 36.0f) < 0.01f && fabsf(hg_rh(rs) - 36.0f) < 0.01f);
    HgRect se = sp_apply_handle(base, SP_H_SE, 50, 30, 500, 400, false);
    CHECK(se.r == 350 && se.b == 250 && se.l == 100 && se.t == 100);

    // Window TSV parsing (Z-order, owner fallback, negative-x, tiny window dropped).
    SpState tmp = { 0 }; tmp.mode = SP_M_WIN;
    sp_load_windows(&tmp);
    CHECK(tmp.win_n == 3 && tmp.wins[0].wid == 1001u && !wcscmp(tmp.wins[0].label, L"Latency Report"));
    CHECK(tmp.wins[1].wid == 1002u && tmp.wins[1].rc.left == -1600 && !wcscmp(tmp.wins[1].label, L"notes.exe"));
    sp_update_hover(&tmp, (POINT){ 250, 220 });
    CHECK(tmp.has_hov && tmp.hov_target == 1001u); // front-most wins over 1004
    sp_update_hover(&tmp, (POINT){ -1200, 200 });
    CHECK(tmp.has_hov && tmp.hov_target == 1002u);

    // Closing an inactive picker must NOT clobber another overlay's intercept.
    g_st_intercept = dummy_intercept;
    CHECK(hex_mac_picker_close() == 1u && g_st_intercept == dummy_intercept);
    g_st_intercept = NULL;

    // Open (mode 99 clamps to 0), intercept registered, Space toggles 0 <-> 1, Esc cancels.
    CHECK(hex_mac_picker_open(99, 1, 0, 1) == 1u && g_sp_active && g_sp.mode == 0u);
    CHECK(g_st_intercept == sp_hotkey_intercept);
    CHECK(g_sp.mons[0].frozen_px == NULL); // headless never captures real desktop
    CHECK(sp_hotkey_intercept(1, 53, 1, 1) == 0u && sp_hotkey_intercept(1, 12, 0, 1) == 0u);
    CHECK(sp_hotkey_intercept(1, 49, 0, 1) == 1u);
    MSG m; while (PeekMessageW(&m, NULL, SP_WM_KEY, SP_WM_KEY, PM_REMOVE)) DispatchMessageW(&m);
    CHECK(g_sp.mode == SP_M_WIN && g_sp.win_n == 3);
    sp_handle_key(VK_SPACE); CHECK(g_sp.mode == SP_M_AREA);
    g_sp.mons[0].dragging = true; sp_handle_key(VK_SPACE); CHECK(g_sp.mode == SP_M_AREA);
    g_sp.mons[0].dragging = false;
    CHECK(sp_hotkey_intercept(1, 53, 0, 1) == 1u);
    while (PeekMessageW(&m, NULL, SP_WM_KEY, SP_WM_KEY, PM_REMOVE)) DispatchMessageW(&m);
    CHECK(!g_sp_active && g_st_intercept == NULL);
    CHECK(hex_mac_picker_poll(words, 4, rect, 4) == 2u && hex_mac_picker_poll(words, 4, rect, 4) == 0u);

    // Record mode: Space confirms fullscreen with flags = bit0(mic) | bit1(sys).
    CHECK(hex_mac_picker_open(SP_M_REC, 1, 1, 0) == 1u);
    sp_handle_key(VK_SPACE);
    CHECK(hex_mac_picker_poll(words, 4, rect, 4) == 1u && words[0] == 3u && words[1] >= 1u && words[2] == 3u);
    CHECK(rect[2] == 0.0 && rect[3] == 0.0 && g_st_intercept == NULL);

    // Shift+release stages selection (8 handles), then resize + Enter confirms.
    CHECK(hex_mac_picker_open(SP_M_AREA, 0, 0, 0) == 1u);
    HWND hh = g_sp.mons[0].hwnd; RECT mr = g_sp.mons[0].rc;
    SendMessageW(hh, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(40, 120)); SendMessageW(hh, WM_MOUSEMOVE, MK_LBUTTON, MAKELPARAM(160, 220)); SendMessageW(hh, WM_LBUTTONUP, MK_SHIFT, MAKELPARAM(160, 220));
    CHECK(g_sp_active && g_sp.mons[0].sel_staged && g_sp.mons[0].has_sel);
    SendMessageW(hh, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(160, 220)); SendMessageW(hh, WM_MOUSEMOVE, MK_LBUTTON, MAKELPARAM(200, 260)); SendMessageW(hh, WM_LBUTTONUP, 0, MAKELPARAM(200, 260));
    CHECK(g_sp_active && g_sp.mons[0].sel_staged);
    sp_handle_key(VK_RETURN);
    CHECK(!g_sp_active && hex_mac_picker_poll(words, 4, rect, 4) == 1u);
    CHECK(words[0] == 0u && rect[0] == mr.left + 40 && rect[1] == mr.top + 120 && rect[2] == 160 && rect[3] == 140);

    // Normal release confirms immediately; unfrozen cutout keeps alpha >= 1 (no click-through).
    CHECK(hex_mac_picker_open(SP_M_TEXT, 0, 0, 0) == 1u);
    hh = g_sp.mons[0].hwnd;
    SendMessageW(hh, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(20, 100));
    SendMessageW(hh, WM_LBUTTONUP, 0, MAKELPARAM(120, 180));
    CHECK(!g_sp_active && hex_mac_picker_poll(words, 4, rect, 4) == 1u && words[0] == 4u && rect[2] == 100 && rect[3] == 80);

    SpState us = { .mode = SP_M_AREA, .mon_n = 1 };
    us.mons[0] = (SpMon){ .did = 1, .rc = { 0, 0, 320, 200 }, .dpi = 96, .has_sel = true, .sel = hg_rc(80, 60, 120, 80) };
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, 320, 200) && hg_gfx_begin(&g, &sf, 96));
    sp_draw_mon(&us, &us.mons[0], &g, false); CHECK(hg_gfx_end(&g));
    CHECK(sf.bits[(100 * 320 + 140) * 4 + 3] >= 1u);

    // Control-gated 104 DIP pixel loupe (hidden by default; shown only while Control is held in Area mode).
    CHECK(!sp_loupe_from_mk(0) && !sp_loupe_from_mk(MK_SHIFT) && !sp_loupe_from_mk(MK_LBUTTON));
    CHECK(sp_loupe_from_mk(MK_CONTROL) && sp_loupe_from_mk(MK_CONTROL | MK_SHIFT) && sp_loupe_from_mk(MK_CONTROL | MK_LBUTTON));
    CHECK(sp_loupe_mon(SP_M_AREA, 600.0f, true, &us.mons[0], false) == NULL);
    CHECK(sp_loupe_mon(SP_M_AREA, 600.0f, true, &us.mons[0], true) == &us.mons[0]);
    CHECK(sp_loupe_mon(SP_M_AREA, 600.0f, false, &us.mons[0], true) == NULL);
    CHECK(sp_loupe_mon(SP_M_AREA, SP_LOUPE * 4.0f, true, &us.mons[0], true) == NULL);
    for (uint64_t md = 1u; md <= SP_M_TEXT; md++) CHECK(sp_loupe_mon(md, 600.0f, true, &us.mons[0], true) == NULL);

    {
        const int lw = 600, lh = 400;
        const size_t nb = (size_t)lw * (size_t)lh * 4u;
        uint8_t *src = (uint8_t *)malloc(nb), *b_nc = (uint8_t *)malloc(nb);
        uint8_t *b_off = (uint8_t *)malloc(nb), *b_on = (uint8_t *)malloc(nb);
        CHECK(src && b_nc && b_off && b_on && hg_surf_ensure(&sf, lw, lh));
        for (int y = 0; y < lh; y++) for (int x = 0; x < lw; x++) {
            uint8_t *p = src + ((size_t)y * (size_t)lw + (size_t)x) * 4u;
            bool hi = (((x / 4) + (y / 4)) & 1) != 0;
            p[0] = hi ? 240u : 40u; p[1] = hi ? 60u : 210u; p[2] = hi ? 220u : 80u; p[3] = 255u;
        }
        SpState ls = { .mode = SP_M_AREA, .mon_n = 1 };
        ls.mons[0] = (SpMon){ .did = 1, .rc = { 0, 0, lw, lh }, .dpi = 96.0f,
                              .frozen_px = src, .fw = (uint32_t)lw, .fh = (uint32_t)lh, .cur = { 200.0f, 200.0f } };
        for (int drag = 0; drag <= 1; drag++) {
            ls.mons[0].dragging = ls.mons[0].has_sel = (drag != 0);
            ls.mons[0].sel = drag ? hg_rc(80.0f, 120.0f, 120.0f, 80.0f) : hg_rc(0, 0, 0, 0);
            ls.mons[0].has_cur = false; ls.show_loupe = false;
            CHECK(hg_gfx_begin(&g, &sf, 96.0f)); sp_draw_mon(&ls, &ls.mons[0], &g, false); CHECK(hg_gfx_end(&g));
            GdiFlush(); memcpy(b_nc, sf.bits, nb);
            ls.mons[0].has_cur = true; ls.show_loupe = false;
            CHECK(hg_gfx_begin(&g, &sf, 96.0f)); sp_draw_mon(&ls, &ls.mons[0], &g, false); CHECK(hg_gfx_end(&g));
            GdiFlush(); memcpy(b_off, sf.bits, nb);
            ls.show_loupe = true;
            CHECK(hg_gfx_begin(&g, &sf, 96.0f)); sp_draw_mon(&ls, &ls.mons[0], &g, false); CHECK(hg_gfx_end(&g));
            GdiFlush(); memcpy(b_on, sf.bits, nb);
            // Loupe body region (230..300, 260..305) is clear of the 22 DIP readout pill and reticle.
            size_t off_diff = 0, on_diff = 0;
            for (int y = 260; y < 305; y++) for (int x = 230; x < 300; x++) {
                size_t o = ((size_t)y * (size_t)lw + (size_t)x) * 4u;
                if (memcmp(b_nc + o, b_off + o, 4u) != 0) off_diff++;
            }
            for (size_t o = 0; o < nb; o += 4u) if (memcmp(b_off + o, b_on + o, 4u) != 0) on_diff++;
            CHECK(off_diff == 0u && on_diff > 2000u);
        }
        hg_rel(&ls.mons[0].frozen_bmp);
        free(src); free(b_nc); free(b_off); free(b_on);
    }

    // Pointer MK_CONTROL, WM_KEYDOWN/UP, and WH_KEYBOARD_LL Control updates (skipping synthetic & AltGr fake LCtrl),
    // plus frozen-frame discard on close() and seq retirement in sp_post_result().
    CHECK(hex_mac_picker_open(SP_M_AREA, 0, 0, 1) == 1u && !g_sp.show_loupe);
    hh = g_sp.mons[0].hwnd;
    SendMessageW(hh, WM_MOUSEMOVE, MK_CONTROL, MAKELPARAM(100, 100)); CHECK(g_sp.show_loupe);
    SendMessageW(hh, WM_MOUSEMOVE, 0, MAKELPARAM(101, 100)); CHECK(!g_sp.show_loupe);
    SendMessageW(hh, WM_KEYDOWN, VK_CONTROL, 0); CHECK(g_sp.show_loupe);
    SendMessageW(hh, WM_KEYUP, VK_CONTROL, 0); CHECK(!g_sp.show_loupe);
    KBDLLHOOKSTRUCT ks_syn = { .vkCode = VK_LCONTROL, .scanCode = 0x1Du, .dwExtraInfo = (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG };
    KBDLLHOOKSTRUCT ks_agr = { .vkCode = VK_LCONTROL, .scanCode = 0x21Du };
    KBDLLHOOKSTRUCT ks_ctl = { .vkCode = VK_LCONTROL, .scanCode = 0x1Du };
    (void)sp_kb_proc(HC_ACTION, WM_KEYDOWN, (LPARAM)&ks_syn);
    (void)sp_kb_proc(HC_ACTION, WM_KEYDOWN, (LPARAM)&ks_agr);
    while (PeekMessageW(&m, NULL, SP_WM_LOUPE, SP_WM_LOUPE, PM_REMOVE)) DispatchMessageW(&m);
    CHECK(!g_sp.show_loupe);
    (void)sp_kb_proc(HC_ACTION, WM_KEYDOWN, (LPARAM)&ks_ctl);
    while (PeekMessageW(&m, NULL, SP_WM_LOUPE, SP_WM_LOUPE, PM_REMOVE)) DispatchMessageW(&m);
    CHECK(g_sp.show_loupe);
    (void)sp_kb_proc(HC_ACTION, WM_KEYUP, (LPARAM)&ks_ctl);
    while (PeekMessageW(&m, NULL, SP_WM_LOUPE, SP_WM_LOUPE, PM_REMOVE)) DispatchMessageW(&m);
    CHECK(!g_sp.show_loupe);
    g_sp.mons[0].frozen_px = (uint8_t *)calloc(16u, 4u); g_sp.mons[0].fw = 4u; g_sp.mons[0].fh = 4u;
    CHECK(g_sp.mons[0].frozen_px != NULL && hex_mac_picker_close() == 1u);
    CHECK(!g_sp_active && g_sp.mon_n == 0 && g_sp.mons[0].frozen_px == NULL && g_sp.mons[0].fw == 0u);

    CHECK(hex_mac_picker_open(SP_M_AREA, 0, 0, 0) == 1u);
    uint64_t rseq = g_sp.open_seq;
    sp_cancel();
    CHECK(!sp_post_result(rseq, 1u, SP_M_AREA, 99u, NULL, 0u));
    CHECK(hex_mac_picker_poll(words, 4, rect, 4) == 2u);
    hg_surf_free(&sf); hg_gfx_free(&g);
}

// ---- 2. OLE CF_HDROP IDataObject / IDropSource tests (no blocking DoDragDrop) ----
static void test_drag_drop_com(void) {
    CHECK(hx_dd_make_hdrop(NULL) == NULL && hx_dd_make_hdrop(L"") == NULL);
    const wchar_t *sample = L"D:\\scratch\\shot_\u00E9_01.png";
    IDataObject *obj = hx_dd_create_data_object(sample); CHECK(obj != NULL);
    void *pv = NULL;
    CHECK(IDataObject_QueryInterface(obj, &k_hx_dd_iunk, &pv) == S_OK && pv == obj);
    IUnknown_Release((IUnknown *)pv);
    CHECK(IDataObject_QueryInterface(obj, &k_hx_dd_isrc, &pv) == E_NOINTERFACE && pv == NULL);
    FORMATETC okf = { CF_HDROP, NULL, DVASPECT_CONTENT, -1, TYMED_HGLOBAL };
    FORMATETC badf = { CF_TEXT, NULL, DVASPECT_CONTENT, -1, TYMED_HGLOBAL };
    CHECK(IDataObject_QueryGetData(obj, &okf) == S_OK && IDataObject_QueryGetData(obj, &badf) == DV_E_FORMATETC);
    STGMEDIUM med = { 0 };
    CHECK(IDataObject_GetData(obj, &okf, &med) == S_OK && med.tymed == TYMED_HGLOBAL && med.hGlobal);
    CHECK(DragQueryFileW((HDROP)med.hGlobal, 0xFFFFFFFFu, NULL, 0) == 1u);
    wchar_t got[MAX_PATH] = { 0 };
    CHECK(DragQueryFileW((HDROP)med.hGlobal, 0, got, MAX_PATH) > 0 && !wcscmp(got, sample));
    ReleaseStgMedium(&med);
    IEnumFORMATETC *en = NULL, *cl = NULL; FORMATETC fe = { 0 }; ULONG n = 0;
    CHECK(IDataObject_EnumFormatEtc(obj, DATADIR_GET, &en) == S_OK && en);
    CHECK(IEnumFORMATETC_Next(en, 1, &fe, &n) == S_OK && n == 1 && fe.cfFormat == CF_HDROP);
    CHECK(IEnumFORMATETC_Next(en, 1, &fe, &n) == S_FALSE && n == 0);
    CHECK(IEnumFORMATETC_Reset(en) == S_OK && IEnumFORMATETC_Clone(en, &cl) == S_OK);
    CHECK(IEnumFORMATETC_Skip(cl, 1) == S_OK && IEnumFORMATETC_Skip(cl, 1) == S_FALSE && IEnumFORMATETC_Skip(cl, (ULONG)0xFFFFFFFFu) == S_FALSE && IEnumFORMATETC_Next(cl, 1, &fe, &n) == S_FALSE);
    CHECK(IEnumFORMATETC_Release(cl) == 0 && IEnumFORMATETC_Release(en) == 0);
    CHECK(IDataObject_Release(obj) == 0);
    IDropSource *src = hx_dd_create_drop_source(); CHECK(src != NULL);
    CHECK(IDropSource_QueryContinueDrag(src, TRUE, MK_LBUTTON) == DRAGDROP_S_CANCEL);
    CHECK(IDropSource_QueryContinueDrag(src, FALSE, 0) == DRAGDROP_S_DROP);
    CHECK(IDropSource_QueryContinueDrag(src, FALSE, MK_LBUTTON) == S_OK);
    CHECK(IDropSource_GiveFeedback(src, DROPEFFECT_COPY) == DRAGDROP_S_USEDEFAULTCURSORS);
    CHECK(IDropSource_Release(src) == 0);
}

// ---- 3. Thumbnail stack contract tests ----
static void test_thumb_contract(const char *png_u8, const char *wide_u8) {
    const uint8_t nul[3] = { 'a', 0, 'b' }, bad[2] = { 0xFF, 0xFE };
    CHECK(hex_mac_thumb_push(NULL, 0, 0, 3) == 0 && hex_mac_thumb_push((const uint8_t *)"", 0, 0, 3) == 0);
    CHECK(hex_mac_thumb_push(nul, 3, 0, 3) == 0 && hex_mac_thumb_push(bad, 2, 0, 3) == 0);
    CHECK(hex_mac_thumb_push((const uint8_t *)"x", 5000, 0, 3) == 0);
    uint64_t act = 99; uint8_t buf[512];
    CHECK(hex_mac_thumb_poll(NULL, 0, NULL, 0) == 0 && hex_mac_thumb_poll(&act, 1, buf, sizeof(buf)) == 0 && act == 0);

    // 4 corners on negative-x work area at 150% DPI + tiny clamp.
    RECT wa = { -1920, 0, 0, 1040 }; int x0, y0, x1, y1;
    ts_slot_origin(wa, 0, 0, 96, &x0, &y0); CHECK(x0 == -1920 + 24 - 18 && y0 == 24 - 18);
    ts_slot_origin(wa, 3, 0, 96, &x0, &y0); ts_slot_origin(wa, 3, 1, 96, &x1, &y1);
    CHECK(x0 == -24 - 204 - 18 && y0 == 1040 - 24 - 144 - 18 && y1 == y0 - 156);
    ts_slot_origin(wa, 1, 0, 144, &x0, &y0); CHECK(x0 == -36 - 306 - 27 && y0 == 36 - 27);
    CHECK(ts_max_fit((RECT){ 0, 0, 400, 100 }, 96) == 1 && ts_max_fit((RECT){ 0, 0, 1920, 2400 }, 96) == TS_MAX_CARDS);

    // Push normal + wide (blurred cover) + cap check.
    uint64_t t1 = hex_mac_thumb_push((const uint8_t *)png_u8, strlen(png_u8), 0, 3);
    CHECK(t1 > 0 && g_ts_n == 1 && g_ts_cards[0]->src_px && g_ts_cards[0]->hov_px);
    uint64_t t2 = hex_mac_thumb_push((const uint8_t *)wide_u8, strlen(wide_u8), 0, 3);
    CHECK(t2 > t1 && g_ts_n == 2 && g_ts_cards[0]->cov_px != NULL);
    CHECK(SendMessageW(g_ts_cards[0]->hwnd, WM_MOUSEACTIVATE, 0, 0) == MA_NOACTIVATE);
    POINT p_pad = { 2, 2 }, p_in = { (int)(40 * g_ts_cards[0]->dpi / 96), (int)(40 * g_ts_cards[0]->dpi / 96) };
    ClientToScreen(g_ts_cards[0]->hwnd, &p_pad); ClientToScreen(g_ts_cards[0]->hwnd, &p_in);
    CHECK(SendMessageW(g_ts_cards[0]->hwnd, WM_NCHITTEST, 0, MAKELPARAM(p_pad.x, p_pad.y)) == HTTRANSPARENT);
    CHECK(SendMessageW(g_ts_cards[0]->hwnd, WM_NCHITTEST, 0, MAKELPARAM(p_in.x, p_in.y)) == HTCLIENT);

    // Auto-close pauses on hover with a full 30 s reset, then restarts at 30 s on leave.
    TsCard *c = g_ts_cards[0];
    CHECK(hex_mac_thumb_set_auto_close(1) == 1 && c->stay_run);
    c->stay_left = 30.0; c->stay_t0 = 100.0;
    c->hovered = true; ts_sync_idle(c, 110.0);
    CHECK(!c->stay_run && c->stay_left == TS_AUTO_CLOSE_SEC);
    CHECK(fabs(ts_remaining(c, 150.0) - TS_AUTO_CLOSE_SEC) < 0.01); // stayed paused at full 30 s
    c->hovered = false; ts_sync_idle(c, 150.0);
    CHECK(c->stay_run && fabs(ts_remaining(c, 150.0) - TS_AUTO_CLOSE_SEC) < 0.01);
    CHECK(fabs(ts_remaining(c, 162.0) - 18.0) < 0.01);
    CHECK(hex_mac_thumb_set_auto_close(0) == 1 && !c->stay_run && c->stay_left == TS_AUTO_CLOSE_SEC);

    // Action codes 1..5; trash waits for resolve_delete; ring overflow keeps newest 32; clear rejects stale token.
    ts_do_action(c, TS_ACT_OPEN); ts_do_action(c, TS_ACT_COPY); CHECK(c->copied);
    ts_do_action(c, TS_ACT_PIN); ts_do_action(c, TS_ACT_REVEAL); ts_do_action(c, TS_ACT_TRASH);
    CHECK(g_ts_n == 2 && c->delete_pending);
    ts_do_action(c, TS_ACT_TRASH); // duplicate ignored while pending
    uint64_t exp_a[5] = { 1, 2, 3, 5, 4 };
    for (int i = 0; i < 5; i++) { uint64_t n = hex_mac_thumb_poll(&act, 1, buf, sizeof(buf)); CHECK(act == exp_a[i] && n == strlen(wide_u8) && !memcmp(buf, wide_u8, n)); }
    CHECK(hex_mac_thumb_poll(&act, 1, buf, sizeof(buf)) == 0 && act == 0);
    // Failed delete keeps the card in place and clears delete_pending.
    CHECK(hex_mac_thumb_resolve_delete((const uint8_t *)wide_u8, strlen(wide_u8), 0) == 1);
    CHECK(g_ts_n == 2 && !c->delete_pending);
    // Confirm-delete on: cancel keeps card without enqueueing; confirm enqueues and resolve(1) removes it.
    CHECK(hex_mac_thumb_set_confirm_delete(1) == 1);
    g_ts_test_confirm_rc = false;
    ts_do_action(c, TS_ACT_TRASH);
    CHECK(g_ts_n == 2 && !c->delete_pending && hex_mac_thumb_poll(&act, 1, buf, sizeof(buf)) == 0);
    g_ts_test_confirm_rc = true;
    ts_do_action(c, TS_ACT_TRASH);
    CHECK(g_ts_n == 2 && c->delete_pending && hex_mac_thumb_poll(&act, 1, buf, sizeof(buf)) == strlen(wide_u8) && act == 4);
    CHECK(hex_mac_thumb_resolve_delete((const uint8_t *)wide_u8, strlen(wide_u8), 1) == 1);
    CHECK(g_ts_n == 1);
    CHECK(hex_mac_thumb_set_confirm_delete(0) == 1);
    g_ts_test_confirm_rc = false;
    for (int i = 0; i < 40; i++) ts_enqueue((uint64_t)(i + 1), "p.png", t1);
    CHECK(g_ts_cnt == TS_RING_N && hex_mac_thumb_poll(&act, 1, buf, sizeof(buf)) == 5 && act == 9u);
    for (int i = 0; i < 8; i++) CHECK(hex_mac_thumb_push((const uint8_t *)png_u8, strlen(png_u8), 0, 2) > 0);
    CHECK(g_ts_n <= TS_MAX_CARDS);
    CHECK(hex_mac_thumb_clear() == 1 && g_ts_n == 0 && g_ts_cnt == 0);
    ts_enqueue(TS_ACT_COPY, "stale.png", t1);
    CHECK(hex_mac_thumb_poll(&act, 1, buf, sizeof(buf)) == 0 && act == 0);

    // Temp-lease cards skip auto-close and keep kind masked; focus/editor-open pause and reset the timer.
    CHECK(hex_mac_thumb_set_auto_close(1) == 1);
    uint64_t t_lease = hex_mac_thumb_push((const uint8_t *)png_u8, strlen(png_u8), 0ull | (1ull << 8), 3);
    CHECK(t_lease > 0 && g_ts_n == 1 && g_ts_cards[0]->kind == 0u && g_ts_cards[0]->temp_lease);
    CHECK(!g_ts_cards[0]->stay_run && g_ts_cards[0]->stay_left == TS_AUTO_CLOSE_SEC);
    CHECK(fabs(ts_remaining(g_ts_cards[0], 999.0) - TS_AUTO_CLOSE_SEC) < 0.01);
    uint64_t t_reclease = hex_mac_thumb_push((const uint8_t *)wide_u8, strlen(wide_u8), 1ull | (1ull << 8), 3);
    CHECK(t_reclease > t_lease && g_ts_n == 2 && g_ts_cards[0]->kind == 1u && g_ts_cards[0]->temp_lease);
    CHECK(!g_ts_cards[0]->stay_run && g_ts_cards[1]->kind == 0u && g_ts_cards[1]->temp_lease);
    CHECK(hex_mac_thumb_clear() == 1 && g_ts_n == 0);

    CHECK(hex_mac_thumb_push((const uint8_t *)png_u8, strlen(png_u8), 0, 3) > 0 && g_ts_n == 1);
    TsCard *fc = g_ts_cards[0];
    CHECK(fc->kind == 0u && !fc->temp_lease && fc->stay_run);
    fc->stay_left = 30.0; fc->stay_t0 = 200.0;
    SendMessageW(fc->hwnd, WM_SETFOCUS, 0, 0);
    CHECK(fc->focused && !fc->stay_run && fc->stay_left == TS_AUTO_CLOSE_SEC);
    CHECK(fabs(ts_remaining(fc, 260.0) - TS_AUTO_CLOSE_SEC) < 0.01);
    SendMessageW(fc->hwnd, WM_KILLFOCUS, 0, 0);
    CHECK(!fc->focused && fc->stay_run && fabs(ts_remaining(fc, fc->stay_t0) - TS_AUTO_CLOSE_SEC) < 0.01);

    CHECK(hex_mac_thumb_set_editor_open((const uint8_t *)wide_u8, strlen(wide_u8), 1) == 1);
    CHECK(fc->stay_run && !fc->editor_open);
    CHECK(hex_mac_thumb_set_editor_open((const uint8_t *)png_u8, strlen(png_u8), 1) == 1);
    CHECK(fc->editor_open && !fc->stay_run && fc->stay_left == TS_AUTO_CLOSE_SEC);
    CHECK(hex_mac_thumb_set_editor_open((const uint8_t *)png_u8, strlen(png_u8), 0) == 1);
    CHECK(!fc->editor_open && fc->stay_run && fabs(ts_remaining(fc, fc->stay_t0) - TS_AUTO_CLOSE_SEC) < 0.01);
    CHECK(hex_mac_thumb_set_editor_open((const uint8_t *)png_u8, strlen(png_u8), 1) == 1 && fc->editor_open && !fc->stay_run);
    CHECK(hex_mac_thumb_set_editor_open((const uint8_t *)"", 0, 0) == 1 && !fc->editor_open && fc->stay_run);
    CHECK(hex_mac_thumb_set_editor_open(NULL, 0, 0) == 1);
    CHECK(hex_mac_thumb_set_editor_open(NULL, 0, 1) == 0);
    CHECK(hex_mac_thumb_set_editor_open(NULL, 1, 0) == 0);
    CHECK(hex_mac_thumb_set_editor_open(nul, 3, 0) == 0);
    CHECK(hex_mac_thumb_set_editor_open(bad, 2, 0) == 0);
    CHECK(hex_mac_thumb_set_editor_open((const uint8_t *)"x", 5000, 0) == 0);
    CHECK(hex_mac_thumb_set_auto_close(0) == 1);
    CHECK(hex_mac_thumb_clear() == 1 && g_ts_n == 0);
}

// ---- 4. Shot pin contract tests ----
static void test_pin_contract(const char *png_u8, const char *txt_u8) {
    CHECK(pin_looks_like_image((const uint8_t *)"\x89PNG\r\n\x1a\n", 8) && pin_looks_like_image((const uint8_t *)"\xFF\xD8\xFF\xE0", 4));
    CHECK(pin_looks_like_image((const uint8_t *)"RIFF\0\0\0\0WEBP", 12) && !pin_looks_like_image((const uint8_t *)"not an image", 12));
    CHECK(hex_mac_pin_open(NULL, 0) == 0 && hex_mac_pin_open((const uint8_t *)"", 0) == 0 && hex_mac_pin_open((const uint8_t *)"C:\\Windows", 10) == 0 && hex_mac_pin_open((const uint8_t *)txt_u8, strlen(txt_u8)) == 0);

    float bw, bh;
    pin_compute_base(20, 10, (RECT){ 0, 0, 1920, 1040 }, 96, &bw, &bh);
    CHECK(bw >= PIN_MIN_W && bh >= PIN_MIN_H);
    pin_compute_base(6000, 4000, (RECT){ 0, 0, 1920, 1080 }, 144, &bw, &bh);
    CHECK(bw <= ceilf(1280 * PIN_MAX_FRAC) && bh <= ceilf(720 * PIN_MAX_FRAC));

    for (int i = 0; i < 14; i++) CHECK(hex_mac_pin_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
    CHECK(g_pin_n == PIN_MAX_OPEN);
    PinItem *it = g_pins[0]; float s0 = it->scale;
    SendMessageW(it->hwnd, WM_MOUSEWHEEL, MAKEWPARAM(0, WHEEL_DELTA * 2), 0);
    CHECK(it->scale > s0 && wcschr(it->toast, L'%') != NULL);
    pin_apply_scale(it, 99.0f, false); CHECK(it->scale <= PIN_MAX_SCALE);
    pin_apply_scale(it, 0.01f, false); CHECK(it->scale >= PIN_MIN_SCALE);
    SendMessageW(it->hwnd, WM_MOUSEWHEEL, MAKEWPARAM(MK_CONTROL, -WHEEL_DELTA * 3), 0);
    CHECK(it->opacity < 0.80f && it->opacity >= PIN_MIN_OP);
    pin_apply_opacity(it, 0.0f, false); CHECK(fabsf(it->opacity - PIN_MIN_OP) < 1e-4f);
    int pb0 = g_st_pb_calls; pin_copy(it); CHECK(g_st_pb_calls == pb0 + 1 && it->copied);
    SendMessageW(it->hwnd, WM_KEYDOWN, VK_ESCAPE, 0);
    CHECK(g_pin_n == PIN_MAX_OPEN - 1);
    int mid = (int)(100 * g_pins[0]->dpi / 96); SendMessageW(g_pins[0]->hwnd, WM_LBUTTONDBLCLK, 0, MAKELPARAM(mid, mid));
    CHECK(g_pin_n == PIN_MAX_OPEN - 2);
    // External WM_CAPTURECHANGED, WM_CLOSE, and DestroyWindow (WM_NCDESTROY) cleanup across all 3 overlays.
    g_pins[0]->dragging = true; g_pins[0]->prs_hit = PIN_HIT_COPY;
    SendMessageW(g_pins[0]->hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(!g_pins[0]->dragging && g_pins[0]->prs_hit == PIN_HIT_NONE);
    SendMessageW(g_pins[0]->hwnd, WM_CLOSE, 0, 0); CHECK(g_pin_n == PIN_MAX_OPEN - 3);
    DestroyWindow(g_pins[0]->hwnd); CHECK(g_pin_n == PIN_MAX_OPEN - 4);
    CHECK(hex_mac_pin_close_all() == 1 && g_pin_n == 0 && g_pin_any_hwnd == NULL);
    CHECK(hex_mac_thumb_push((const uint8_t *)png_u8, strlen(png_u8), 0, 3) > 0);
    g_ts_cards[0]->down = true; g_ts_cards[0]->prs_hit = TS_HIT_COPY;
    SendMessageW(g_ts_cards[0]->hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(!g_ts_cards[0]->down && g_ts_cards[0]->prs_hit == TS_HIT_NONE);
    DestroyWindow(g_ts_cards[0]->hwnd); CHECK(g_ts_n == 0 && g_ts_any_hwnd == NULL);
    CHECK(hex_mac_picker_open(0, 0, 0, 0) == 1 && g_st_intercept == sp_hotkey_intercept);
    g_sp.mons[0].dragging = true; g_sp.mons[0].has_sel = true;
    SendMessageW(g_sp.mons[0].hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(!g_sp.mons[0].dragging && !g_sp.mons[0].has_sel);
    DestroyWindow(g_sp.mons[0].hwnd);
    CHECK(!g_sp_active && g_sp_host_hwnd == NULL && g_st_intercept == NULL);
    CHECK(hex_mac_picker_poll(NULL, 0, NULL, 0) == 2u);
}

// ---- 5. GDI / USER handle leak test (20 cycles across all 3 overlays) ----
static void run_one_cycle(const char *png_u8) {
    HgSurface sf = { 0 };
    CHECK(hex_mac_picker_open(0, 0, 0, 0) == 1);
    SpMon dm = { .did = 1, .rc = { 0, 0, 640, 360 }, .dpi = 96, .has_cur = true, .cur = { 300, 200 },
                 .has_sel = true, .sel = hg_rc(120, 100, 180, 100) };
    CHECK(hg_surf_ensure(&sf, 640, 360) && hg_gfx_begin(&g_sp_gfx, &sf, 96));
    sp_draw_mon(&g_sp, &dm, &g_sp_gfx, true); CHECK(hg_gfx_end(&g_sp_gfx));
    CHECK(hex_mac_picker_close() == 1);

    CHECK(hex_mac_thumb_push((const uint8_t *)png_u8, strlen(png_u8), 0, 3) > 0);
    g_ts_cards[0]->hovered = true;
    CHECK(hg_surf_ensure(&sf, 240, 180) && hg_gfx_begin(&g_ts_gfx, &sf, 96));
    ts_draw_card(g_ts_cards[0], &g_ts_gfx, 96, 0.5f); CHECK(hg_gfx_end(&g_ts_gfx));
    CHECK(hex_mac_thumb_clear() == 1);

    CHECK(hex_mac_pin_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
    g_pins[0]->hovered = true;
    CHECK(hg_surf_ensure(&sf, (int)(g_pins[0]->card_w + 40), (int)(g_pins[0]->card_h + 40)) && hg_gfx_begin(&g_pin_gfx, &sf, 96));
    pin_draw(g_pins[0], &g_pin_gfx, 96); CHECK(hg_gfx_end(&g_pin_gfx));
    CHECK(hex_mac_pin_close_all() == 1);
    hg_surf_free(&sf);
}

static void test_handle_leaks(const char *png_u8) {
    for (int i = 0; i < 2; i++) run_one_cycle(png_u8);
    HANDLE pr = GetCurrentProcess();
    DWORD g0 = GetGuiResources(pr, GR_GDIOBJECTS), u0 = GetGuiResources(pr, GR_USEROBJECTS);
    for (int i = 0; i < 20; i++) run_one_cycle(png_u8);
    DWORD g1 = GetGuiResources(pr, GR_GDIOBJECTS), u1 = GetGuiResources(pr, GR_USEROBJECTS);
    printf("handles: GDI %lu -> %lu (delta %ld), USER %lu -> %lu (delta %ld)\n",
           (unsigned long)g0, (unsigned long)g1, (long)g1 - (long)g0,
           (unsigned long)u0, (unsigned long)u1, (long)u1 - (long)u0);
    CHECK(g1 == g0 && u1 == u0);
}

// ---- 6. Offscreen production-draw PNG rendering ----
static void render_picker(const wchar_t *out, uint64_t mode, float dpi, bool dark, int variant) {
    float sc = dpi / 96.0f; int pw = (int)lroundf(900 * sc), ph = (int)lroundf(520 * sc);
    uint8_t *desk = make_synth_desktop(pw, ph, dpi, dark);
    SpState st = { .mode = mode, .rec_mic = true, .rec_sys = false, .dark = dark, .mon_n = 1 };
    SpMon *m = &st.mons[0];
    m->did = 1; m->rc = (RECT){ 0, 0, pw, ph }; m->dpi = dpi; wcscpy(m->label, L"Display 1");
    if (sp_show_frozen(mode)) { m->frozen_px = desk; m->fw = (uint32_t)pw; m->fh = (uint32_t)ph; }
    if (variant == 0) { m->has_sel = m->dragging = m->has_cur = true; m->sel = hg_rc(120, 148, 310, 162); m->cur = (HgPt){ 430, 310 }; }
    else if (variant == 1) { m->has_sel = m->sel_staged = m->has_cur = true; m->sel = hg_rc(120, 148, 410, 240); m->cur = (HgPt){ 530, 388 }; m->hov_h = SP_H_SE; }
    else if (variant == 2) {
        st.has_hov = true; st.hov_target = 1001; wcscpy(st.hov_title, L"Latency Report");
        st.hov_rc = (RECT){ (LONG)lroundf(96 * sc), (LONG)lroundf(120 * sc), (LONG)lroundf(556 * sc), (LONG)lroundf(420 * sc) };
        m->has_cur = true; m->cur = (HgPt){ 326, 220 };
    } else if (variant == 3) { m->has_cur = true; m->cur = (HgPt){ 440, 280 }; }
    else { m->has_cur = true; m->cur = (HgPt){ 650, 220 }; }
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, pw, ph) && hg_gfx_begin(&g, &sf, dpi));
    sp_layout_bar(&st, &g, 900, 520, true); sp_draw_mon(&st, m, &g, true); CHECK(hg_gfx_end(&g)); hg_rel(&m->frozen_bmp);
    uint8_t *comp = (uint8_t *)malloc((size_t)pw * ph * 4u); CHECK(comp != NULL);
    memcpy(comp, desk, (size_t)pw * ph * 4u); blit_pbgra(comp, pw, ph, &sf, 0, 0, 1.0f);
    CHECK(save_png(out, comp, (UINT)pw, (UINT)ph)); free(comp); free(desk); hg_surf_free(&sf); hg_gfx_free(&g);
}

static void render_thumb_one(HgGfx *g, uint8_t *bg, int bw, int bh, float dpi, float x, float y,
                             const wchar_t *img_w, uint64_t kind, bool dark, bool hov, bool copied,
                             int hov_hit, float frac, const wchar_t *lbl) {
    TsCard c = { .kind = kind, .dark = dark, .hovered = hov, .copied = copied, .hov_hit = hov_hit, .dpi = dpi };
    c.path_w = (wchar_t *)img_w;
    if (img_w && kind != 1u) ts_load_media(&c);
    if (kind == 1u) { c.has_duration = true; c.duration_sec = 42.0; c.has_audio = true; c.file_bytes = 2400000u; }
    float sc = dpi / 96.0f; HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, (int)lroundf((TS_W + 2 * TS_PAD) * sc), (int)lroundf((TS_H + 2 * TS_PAD) * sc)));
    CHECK(hg_gfx_begin(g, &sf, dpi)); ts_draw_card(&c, g, dpi, frac); CHECK(hg_gfx_end(g));
    blit_pbgra(bg, bw, bh, &sf, (int)lroundf((x - TS_PAD) * sc), (int)lroundf((y - TS_PAD) * sc), 1.0f);
    if (lbl) draw_label(g, bg, bw, bh, dpi, x, y - 20.0f, dark, lbl);
    hg_surf_free(&sf); free(c.src_px); free(c.cov_px); free(c.hov_px);
}

static void render_thumb_sheet(const wchar_t *out, const wchar_t *shot_w, const wchar_t *wide_w, bool dark, float dpi) {
    float sc = dpi / 96.0f; int bw = (int)lroundf(740 * sc), bh = (int)lroundf(516 * sc);
    uint8_t *bg = (uint8_t *)malloc((size_t)bw * bh * 4u); CHECK(bg != NULL);
    fill_bg(bg, bw, bh, dark, false);
    HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    render_thumb_one(&g, bg, bw, bh, dpi, 32, 42, shot_w, 0, dark, false, false, 0, 0.62f, L"SINGLE (AUTO-DISMISS 62%)");
    render_thumb_one(&g, bg, bw, bh, dpi, 268, 42, shot_w, 0, dark, true, false, TS_HIT_COPY, 1.0f, L"HOVERED (COPY + ACTIONS)");
    render_thumb_one(&g, bg, bw, bh, dpi, 32, 232, wide_w, 0, dark, false, false, 0, 1.0f, L"WIDE SHOT (BLURRED COVER)");
    render_thumb_one(&g, bg, bw, bh, dpi, 268, 232, shot_w, 0, dark, true, true, TS_HIT_TRASH, 1.0f, L"COPIED + DELETE HOVER");
    // Right column: 3-card vertical stack (12 DIP gap, matching bottom-right corner stack)
    draw_label(&g, bg, bw, bh, dpi, 504, 22, dark, L"STACKED (3 CARDS, 12 DIP GAP)");
    render_thumb_one(&g, bg, bw, bh, dpi, 504, 42, NULL, 1, dark, false, false, 0, 1.0f, NULL);
    render_thumb_one(&g, bg, bw, bh, dpi, 504, 42 + 156, wide_w, 2, dark, false, false, 0, 1.0f, NULL);
    render_thumb_one(&g, bg, bw, bh, dpi, 504, 42 + 312, shot_w, 0, dark, true, false, TS_HIT_PIN, 1.0f, NULL);
    CHECK(save_png(out, bg, (UINT)bw, (UINT)bh));
    free(bg); hg_gfx_free(&g);
}

static void render_pin_sheet(const wchar_t *out, const wchar_t *shot_w, bool dark, float dpi) {
    float sc = dpi / 96.0f; int bw = (int)lroundf(760 * sc), bh = (int)lroundf(340 * sc);
    uint8_t *bg = (uint8_t *)malloc((size_t)bw * bh * 4u); CHECK(bg != NULL);
    fill_bg(bg, bw, bh, dark, true);
    uint32_t ow, oh, pw, ph; uint8_t *px = pin_decode_file(shot_w, &ow, &oh, &pw, &ph); CHECK(px != NULL);
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    PinItem a = { .px = px, .pw = pw, .ph = ph, .card_w = 340, .card_h = 220, .dark = dark, .hovered = true, .hov_hit = PIN_HIT_COPY, .opacity = 1.0f, .fade = 1.0f };
    wcscpy(a.toast, L"125%");
    CHECK(hg_surf_ensure(&sf, (int)lroundf(380 * sc), (int)lroundf(260 * sc)) && hg_gfx_begin(&g, &sf, dpi));
    pin_draw(&a, &g, dpi); CHECK(hg_gfx_end(&g));
    blit_pbgra(bg, bw, bh, &sf, (int)lroundf(16 * sc), (int)lroundf(44 * sc), 1.0f);
    draw_label(&g, bg, bw, bh, dpi, 36, 36, dark, L"PINNED (HOVERED + ZOOM TOAST)");

    PinItem b = { .px = px, .pw = pw, .ph = ph, .card_w = 300, .card_h = 194, .dark = dark, .hovered = false, .opacity = 0.72f, .fade = 1.0f };
    wcscpy(b.toast, L"Opacity 72%");
    CHECK(hg_surf_ensure(&sf, (int)lroundf(340 * sc), (int)lroundf(234 * sc)) && hg_gfx_begin(&g, &sf, dpi));
    pin_draw(&b, &g, dpi); CHECK(hg_gfx_end(&g));
    blit_pbgra(bg, bw, bh, &sf, (int)lroundf(404 * sc), (int)lroundf(60 * sc), b.opacity);
    draw_label(&g, bg, bw, bh, dpi, 424, 52, dark, L"SECOND PIN (72% OPACITY, RESTING)");

    CHECK(save_png(out, bg, (UINT)bw, (UINT)bh));
    free(px); free(bg); hg_surf_free(&sf); hg_gfx_free(&g);
}

static void render_all(const char *dir_u8, const wchar_t *shot_d, const wchar_t *shot_l, const wchar_t *wide_w) {
    wchar_t dir[MAX_PATH], p[MAX_PATH];
    MultiByteToWideChar(CP_UTF8, 0, dir_u8, -1, dir, MAX_PATH);
    CreateDirectoryW(dir, NULL);
    _snwprintf(p, MAX_PATH, L"%ls\\picker_area_drag_dark_150.png", dir); render_picker(p, SP_M_AREA, 144, true, 0);
    _snwprintf(p, MAX_PATH, L"%ls\\picker_area_staged_100.png", dir);    render_picker(p, SP_M_AREA, 96,  true, 1);
    _snwprintf(p, MAX_PATH, L"%ls\\picker_window_snap_150.png", dir);    render_picker(p, SP_M_WIN,  144, true, 2);
    _snwprintf(p, MAX_PATH, L"%ls\\picker_record_bar_150.png", dir);     render_picker(p, SP_M_REC,  144, true, 3);
    _snwprintf(p, MAX_PATH, L"%ls\\picker_text_light_100.png", dir);     render_picker(p, SP_M_TEXT, 96,  false, 4);
    _snwprintf(p, MAX_PATH, L"%ls\\thumb_stack_dark_150.png", dir);      render_thumb_sheet(p, shot_d, wide_w, true, 144);
    _snwprintf(p, MAX_PATH, L"%ls\\thumb_stack_light_100.png", dir);     render_thumb_sheet(p, shot_l, wide_w, false, 96);
    _snwprintf(p, MAX_PATH, L"%ls\\shot_pin_dark_100.png", dir);         render_pin_sheet(p, shot_d, true, 96);
    _snwprintf(p, MAX_PATH, L"%ls\\shot_pin_dark_150.png", dir);         render_pin_sheet(p, shot_d, true, 144);
    _snwprintf(p, MAX_PATH, L"%ls\\shot_pin_light_100.png", dir);        render_pin_sheet(p, shot_l, false, 96);
    _snwprintf(p, MAX_PATH, L"%ls\\shot_pin_light_150.png", dir);        render_pin_sheet(p, shot_l, false, 144);
    printf("rendered 11 PNGs into %s\n", dir_u8);
}

static void w_to_u8(const wchar_t *w, char *out, int cap) { CHECK(WideCharToMultiByte(CP_UTF8, 0, w, -1, out, cap, NULL, NULL) > 0); }

int main(int argc, char **argv) {
    (void)SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    const char *out_dir = NULL;
    for (int i = 1; i < argc; i++) if (!strcmp(argv[i], "--out") && i + 1 < argc) out_dir = argv[++i];

    wchar_t tmp[MAX_PATH], sd[MAX_PATH], sl[MAX_PATH], sw[MAX_PATH], stxt[MAX_PATH];
    CHECK(GetTempPathW(MAX_PATH, tmp) > 0);
    DWORD pid = GetCurrentProcessId();
    _snwprintf(sd, MAX_PATH, L"%lsbh_ov2_d_%lu.png", tmp, (unsigned long)pid);
    _snwprintf(sl, MAX_PATH, L"%lsbh_ov2_l_%lu.png", tmp, (unsigned long)pid);
    _snwprintf(sw, MAX_PATH, L"%lsbh_ov2_w_%lu.png", tmp, (unsigned long)pid);
    _snwprintf(stxt, MAX_PATH, L"%lsbh_ov2_t_%lu.txt", tmp, (unsigned long)pid);
    make_synth_shot(sd, 680, 440, false); make_synth_shot(sl, 680, 440, true); make_synth_shot(sw, 640, 220, false);
    HANDLE hf = CreateFileW(stxt, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    CHECK(hf != INVALID_HANDLE_VALUE);
    DWORD wr = 0; (void)WriteFile(hf, "plain text, not an image", 24, &wr, NULL); CloseHandle(hf);

    char sd8[MAX_PATH * 3], sw8[MAX_PATH * 3], st8[MAX_PATH * 3];
    w_to_u8(sd, sd8, sizeof(sd8)); w_to_u8(sw, sw8, sizeof(sw8)); w_to_u8(stxt, st8, sizeof(st8));

    test_picker_contract(); test_drag_drop_com(); test_thumb_contract(sd8, sw8); test_pin_contract(sd8, st8); test_handle_leaks(sd8);
    if (out_dir) render_all(out_dir, sd, sl, sw);

    DeleteFileW(sd); DeleteFileW(sl); DeleteFileW(sw); DeleteFileW(stxt);
    if (SUCCEEDED(chr)) CoUninitialize();
    printf("ok: test_overlays_t2_win (%d checks)\n", g_checks);
    return 0;
}
