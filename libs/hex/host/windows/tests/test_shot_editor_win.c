// Standalone headless C11 test + offscreen PNG renderer for the Windows 11 Screenshot Editor.
// Never calls ShowWindow and never modifies the system clipboard by default.
// Pass --out <dir> to write offscreen production-draw PNGs (dark/light, 100%/150% DPI) and exports.
#define HEX_WIN_OVERLAY_TEST 1
#include "../shot_editor_win.c"

#ifndef HEX_TEST_WITH_RUNTIME_WIN
static int  g_stub_wakes = 0, g_stub_reveals = 0;
static bool g_stub_dark = true, g_stub_force_reparse = false;
static char g_stub_dlg_path[SE_PATH_MAX];
static wchar_t g_stub_ico_path[MAX_PATH];

void hx_win_init_once(void) {}
void hex_mac_wake_ui(void) { g_stub_wakes++; }
static uint64_t g_stub_backdrop = 0;
bool hx_win_apps_use_dark_theme(void) { return g_stub_dark; }
uint64_t hex_mac_system_has_backdrop(void) { return g_stub_backdrop; }
bool hx_win_find_resource(const wchar_t *rel, wchar_t *dst, size_t cap) {
    (void)rel; return (g_stub_ico_path[0] && dst && cap) ? wcscpy_s(dst, cap, g_stub_ico_path) == 0 : false;
}
char *hx_dup_cstr(const uint8_t *src, uint64_t len, size_t max_len) {
    if (!src || len > max_len || memchr(src, 0, (size_t)len)) return NULL;
    char *p = (char *)malloc((size_t)len + 1u); if (p) { memcpy(p, src, (size_t)len); p[len] = 0; } return p;
}
wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (!len) return (wchar_t *)calloc(1, sizeof(wchar_t));
    if (!src || len > (uint64_t)INT_MAX || memchr(src, 0, (size_t)len)) return NULL;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    wchar_t *w = n > 0 ? (wchar_t *)malloc(((size_t)n + 1u) * sizeof(wchar_t)) : NULL;
    if (!w || MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, n) != n) { free(w); return NULL; }
    w[n] = 0; return w;
}
char *hx_wide_to_utf8(const wchar_t *src) {
    int n = src ? WideCharToMultiByte(CP_UTF8, 0, src, -1, NULL, 0, NULL, NULL) : 0;
    char *s = n > 0 ? (char *)malloc((size_t)n) : NULL;
    if (s && WideCharToMultiByte(CP_UTF8, 0, src, -1, s, n, NULL, NULL) != n) { free(s); return NULL; }
    return s;
}
uint64_t hex_mac_win_is_reparse(const uint8_t *p, uint64_t l) {
    if (g_stub_force_reparse) return 1u;
    wchar_t *w = hx_utf8_to_wide(p, l); DWORD a = w ? GetFileAttributesW(w) : INVALID_FILE_ATTRIBUTES; free(w);
    return (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_REPARSE_POINT)) ? 1u : 0u;
}
uint64_t hex_mac_win_chmod_private(const uint8_t *p, uint64_t l) { (void)p; (void)l; return 1u; }
uint64_t hex_mac_win_replace_file(const uint8_t *s, uint64_t sl, const uint8_t *d, uint64_t dl, uint64_t busy) {
    (void)busy; wchar_t *ws = hx_utf8_to_wide(s, sl), *wd = hx_utf8_to_wide(d, dl);
    uint64_t ok = (ws && wd && MoveFileExW(ws, wd, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) ? 1u : 0u;
    free(ws); free(wd); return ok;
}
uint64_t hex_mac_win_reveal_path(const uint8_t *p, uint64_t l) { (void)p; (void)l; g_stub_reveals++; return 1u; }
uint64_t hex_mac_win_file_dialog(uint64_t mode, const uint8_t *t, uint64_t tl, const uint8_t *dn, uint64_t dnl,
                                 const uint8_t *ex, uint64_t exl, uint8_t *out, uint64_t cap) {
    (void)mode; (void)t; (void)tl; (void)dn; (void)dnl; (void)ex; (void)exl;
    size_t n = strlen(g_stub_dlg_path);
    if (!n || n + 1u > cap) return 0u;
    memcpy(out, g_stub_dlg_path, n + 1u); return (uint64_t)n;
}
#endif

#ifndef HEX_TEST_WITH_PIN_WIN
static int  g_stub_pin_calls = 0;
static bool g_stub_pin_ok = true;
static char g_stub_pin_last[SE_PATH_MAX];
uint64_t hex_mac_pin_open(const uint8_t *path, uint64_t len) {
    g_stub_pin_calls++;
    if (path && len < sizeof(g_stub_pin_last)) { memcpy(g_stub_pin_last, path, (size_t)len); g_stub_pin_last[len] = 0; }
    return g_stub_pin_ok ? 1u : 0u;
}
#endif

static int g_checks = 0;
#define CHECK(e) do { g_checks++; if (!(e)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #e); exit(1); } } while (0)

static bool write_bytes(const wchar_t *path, const uint8_t *data, size_t len) {
    HANDLE f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (f == INVALID_HANDLE_VALUE) return false;
    DWORD n = 0; bool ok = (len == 0) || (WriteFile(f, data, (DWORD)len, &n, NULL) && n == len);
    CloseHandle(f); return ok;
}
static bool save_bgra_png(const wchar_t *path, const uint8_t *bgra, uint32_t w, uint32_t h) {
    IWICImagingFactory *fac = NULL; uint8_t *enc = NULL; size_t elen = 0; bool ok = false;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac))) {
        if (se_encode_bgra(fac, bgra, w, h, false, 96.0, &enc, &elen)) ok = write_bytes(path, enc, elen);
        free(enc); SE_REL(fac);
    }
    return ok;
}
static void fill_wallpaper(uint8_t *dst, int w, int h, bool dark) {
    for (int y = 0; y < h; y++) {
        float v = (float)y / (float)(h > 1 ? h - 1 : 1);
        for (int x = 0; x < w; x++) {
            float u = (float)x / (float)(w > 1 ? w - 1 : 1);
            float g1 = expf(-((u - 0.25f) * (u - 0.25f) * 5.0f + (v - 0.30f) * (v - 0.30f) * 5.0f));
            float g2 = expf(-((u - 0.80f) * (u - 0.80f) * 6.0f + (v - 0.72f) * (v - 0.72f) * 5.0f));
            float r = dark ? (16 + 14 * u + 26 * g1 + 38 * g2) : (210 + 18 * u - 20 * g1 + 14 * g2);
            float g = dark ? (22 + 16 * v + 60 * g1 + 32 * g2) : (220 + 12 * (1 - v) - 6 * g1 + 4 * g2);
            float b = dark ? (38 + 24 * (1 - v) + 110 * g1 + 84 * g2) : (236 + 10 * v + 12 * g1 - 10 * g2);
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
            for (int c = 0; c < 3; c++) { uint32_t v = s[c] + (d[c] * ia + 127u) / 255u; d[c] = (uint8_t)(v > 255 ? 255 : v); }
            d[3] = 255;
        }
    }
}

// Synthetic 1280x800 sample UI image (zero real desktop pixels, zero personal data).
// Includes a crisp 2x2 black/white checkerboard at [24, 580, 196, 660] for pixelate verification.
static void make_synthetic_shot(const wchar_t *path, uint32_t w, uint32_t h, bool with_checker) {
    HgGfx g = { 0 }; HgSurface s = { 0 };
    CHECK(hg_surf_ensure(&s, (int)w, (int)h) && hg_gfx_begin(&g, &s, 96.0f));
    hg_fill_rect(&g, hg_rc(0, 0, (float)w, (float)h), hg_rgba(0xF6F7FAu, 1));
    hg_fill_rect(&g, hg_rc(0, 0, 220, (float)h), hg_rgba(0xECEFF5u, 1));
    hg_fill_rect(&g, hg_rc(220, 0, 1, (float)h), hg_rgba(0xD5DAE4u, 1));
    hg_fill_rrect(&g, hg_rc(24, 26, 28, 28), 7, hg_rgba(0x2477EDu, 1));
    hg_draw_text(&g, L"Release Metrics", hg_rc(62, 24, 140, 32), 16, 700u, hg_rgba(0x181B22u, 1), 0, 2, 0, 0);
    const wchar_t *nav[5] = { L"Overview", L"Latency", L"Builds", L"API Keys", L"Settings" };
    for (int i = 0; i < 5; i++) {
        HgRect nr = hg_rc(16, 84 + i * 42.0f, 188, 34);
        if (i == 0) hg_fill_rrect(&g, nr, 8, hg_rgba(0xFFFFFFu, 1));
        hg_draw_text(&g, nav[i], hg_rc(30, nr.t, 160, 34), 13.5f, i == 0 ? 600u : 400u,
                     hg_rgba(i == 0 ? 0x181B22u : 0x525866u, 1), 0, 2, 0, 0);
    }
    hg_draw_text(&g, L"Q4 Pipeline Overview", hg_rc(264, 34, 520, 38), 26, 700u, hg_rgba(0x14171Fu, 1), 0, 2, 0, 0);
    hg_draw_text(&g, L"Synthetic benchmark fixture (no personal or desktop data)", hg_rc(264, 74, 620, 22), 13.5f, 400u, hg_rgba(0x636A78u, 1), 0, 2, 0, 0);
    hg_fill_rrect(&g, hg_rc(1090, 38, 144, 38), 9, hg_rgba(0x2477EDu, 1));
    hg_draw_text(&g, L"Publish Build", hg_rc(1090, 38, 144, 38), 13.5f, 600u, hg_rgba(0xFFFFFFu, 1), 2, 2, 0, 0);
    const wchar_t *kl[3] = { L"P50 Latency", L"Pass Rate", L"Active Nodes" };
    const wchar_t *kv[3] = { L"64 ms", L"99.4%", L"128" };
    const wchar_t *kd[3] = { L"-18 ms vs baseline", L"+0.6% this week", L"All regions nominal" };
    for (int i = 0; i < 3; i++) {
        HgRect cr = hg_rc(264 + i * 332.0f, 126, 308, 124);
        hg_fill_rrect(&g, cr, 12, hg_rgba(0xFFFFFFu, 1));
        hg_stroke_rrect(&g, cr, 12, 1, hg_rgba(0xDDE1EAu, 1));
        hg_draw_text(&g, kl[i], hg_rc(cr.l + 22, cr.t + 18, 240, 20), 13, 500u, hg_rgba(0x636A78u, 1), 0, 2, 0, 0);
        hg_draw_text(&g, kv[i], hg_rc(cr.l + 22, cr.t + 44, 240, 40), 32, 700u, hg_rgba(0x14171Fu, 1), 0, 2, HG_TF_TABULAR, 0);
        hg_draw_text(&g, kd[i], hg_rc(cr.l + 22, cr.t + 88, 240, 20), 12.5f, 500u, hg_rgba(0x15803Du, 1), 0, 2, 0, 0);
    }
    HgRect ch = hg_rc(264, 278, 972, 232);
    hg_fill_rrect(&g, ch, 12, hg_rgba(0xFFFFFFu, 1));
    hg_stroke_rrect(&g, ch, 12, 1, hg_rgba(0xDDE1EAu, 1));
    hg_draw_text(&g, L"Throughput by Stage (req/s)", hg_rc(288, 296, 360, 24), 15, 600u, hg_rgba(0x181B22u, 1), 0, 2, 0, 0);
    static const float bars[12] = { 0.45f, 0.62f, 0.54f, 0.78f, 0.71f, 0.88f, 0.64f, 0.92f, 0.81f, 0.96f, 0.73f, 0.85f };
    for (int i = 0; i < 12; i++) {
        float bh = bars[i] * 136.0f;
        hg_fill_rrect(&g, hg_rc(296 + i * 76.0f, 482 - bh, 48, bh), 6, hg_rgba(i == 9 ? 0x2477EDu : 0xB8CCF0u, 1));
    }
    HgRect tk = hg_rc(264, 536, 972, 212);
    hg_fill_rrect(&g, tk, 12, hg_rgba(0xFFFFFFu, 1));
    hg_stroke_rrect(&g, tk, 12, 1, hg_rgba(0xDDE1EAu, 1));
    hg_draw_text(&g, L"Service Credential (example)", hg_rc(288, 558, 360, 24), 15, 600u, hg_rgba(0x181B22u, 1), 0, 2, 0, 0);
    hg_draw_text(&g, L"EXAMPLE-TOKEN-9482-ABCD-7710-EFGH", hg_rc(288, 600, 520, 34), 20, 700u, hg_rgba(0x1B1F2Au, 1), 0, 2, 0, 0);
    hg_draw_text(&g, L"Rotate staging credentials before enabling public webhook delivery.", hg_rc(288, 656, 700, 26), 14.5f, 400u, hg_rgba(0x464C5Au, 1), 0, 2, 0, 0);
    hg_draw_text(&g, L"Last verified: 2026-12-26 09:00 UTC   Status: Ready", hg_rc(288, 694, 600, 22), 12.5f, 400u, hg_rgba(0x6D7482u, 1), 0, 2, HG_TF_TABULAR, 0);
    CHECK(hg_gfx_end(&g));
    // Force opaque alpha and stamp a 2x2 high-contrast checkerboard in [24, 580, 196, 660] for redaction tests.
    for (uint32_t y = 0; y < h; y++) for (uint32_t x = 0; x < w; x++) {
        uint8_t *p = s.bits + ((size_t)y * w + x) * 4u;
        if (with_checker && x >= 24 && x < 196 && y >= 580 && y < 660) {
            uint8_t v = (((x / 2u) + (y / 2u)) & 1u) ? 255u : 0u;
            p[0] = p[1] = p[2] = v;
        }
        p[3] = 255u;
    }
    CHECK(save_bgra_png(path, s.bits, w, h));
    hg_surf_free(&s); hg_gfx_free(&g);
}

static double region_adj_diff(const SeImage *im, int x0, int y0, int x1, int y1) {
    double sum = 0.0; uint64_t cnt = 0;
    for (int y = y0; y < y1; y++) for (int x = x0; x + 2 < x1; x++) {
        const uint8_t *a = im->px + ((size_t)y * im->w + x) * 4u;
        const uint8_t *b = a + 8u; // 2 px step matches 2x2 checkerboard
        sum += fabs((double)a[0] - (double)b[0]); cnt++;
    }
    return cnt ? sum / (double)cnt : 0.0;
}
static void add_mark2(SeState *st, SeTool t, HgPt a, HgPt b, SeStyle s) {
    SeMark m; CHECK(se_mark_init(&m, t, a, s));
    if (m.pt_n >= 2) m.pts[1] = b;
    se_push_undo(st); CHECK(se_add_mark(st, &m));
}
static HgPt shot_to_vp(const SeState *st, float sx, float sy) {
    return (HgPt){ st->layout.image.l + (sx - st->layout.viewport.l) * st->layout.fit,
                   st->layout.image.t + (sy - st->layout.viewport.t) * st->layout.fit };
}
static DWORD WINAPI close_worker(LPVOID arg) { (void)arg; hex_mac_shot_editor_close(); return 0; }
static void pump_msgs(void) {
    MSG m; while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&m); DispatchMessageW(&m); }
}

static void test_bounds_and_lifecycle(const wchar_t *dir_w, const char *png_u8, const char *jpg_u8) {
    CHECK(!se_dims_valid(0, 100) && !se_dims_valid(100, 0) && !se_dims_valid(16385, 16) && !se_dims_valid(16, 16385));
    CHECK(!se_dims_valid(16384, 16384) && se_dims_valid(8192, 8192) && se_dims_valid(16384, 4096));
    CHECK(hex_mac_shot_editor_is_open() == 0);
    hex_mac_shot_editor_close(); // early return on !h
    CHECK(hex_mac_shot_editor_open(NULL, 0) == 0 && hex_mac_shot_editor_open(NULL, 5) == 0 && hex_mac_shot_editor_open((const uint8_t *)"", 0) == 0);
    CHECK(hex_mac_shot_editor_open((const uint8_t *)"a\0b", 3) == 0);
    const uint8_t bad_u8[2] = { 0xFF, 0xFE };
    CHECK(hex_mac_shot_editor_open(bad_u8, 2) == 0);
    uint8_t *huge = (uint8_t *)malloc(SE_PATH_MAX + 8u); memset(huge, 'a', SE_PATH_MAX + 8u);
    CHECK(hex_mac_shot_editor_open(huge, SE_PATH_MAX) == 0); free(huge);

    wchar_t bad_w[MAX_PATH], emp_w[MAX_PATH], miss_w[MAX_PATH];
    _snwprintf(bad_w, MAX_PATH, L"%ls\\corrupt.png", dir_w); _snwprintf(emp_w, MAX_PATH, L"%ls\\empty.png", dir_w);
    _snwprintf(miss_w, MAX_PATH, L"%ls\\missing.png", dir_w);
    CHECK(write_bytes(bad_w, (const uint8_t *)"not-an-image", 12) && write_bytes(emp_w, NULL, 0));
    char *bad_s = hx_wide_to_utf8(bad_w), *emp_s = hx_wide_to_utf8(emp_w), *miss_s = hx_wide_to_utf8(miss_w), *dir_s = hx_wide_to_utf8(dir_w);
    CHECK(hex_mac_shot_editor_open((const uint8_t *)bad_s, strlen(bad_s)) == 0 && hex_mac_shot_editor_open((const uint8_t *)emp_s, strlen(emp_s)) == 0);
    CHECK(hex_mac_shot_editor_open((const uint8_t *)miss_s, strlen(miss_s)) == 0 && hex_mac_shot_editor_open((const uint8_t *)dir_s, strlen(dir_s)) == 0);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    g_stub_force_reparse = true;
    CHECK(hex_mac_shot_editor_open((const uint8_t *)png_u8, strlen(png_u8)) == 0);
    g_stub_force_reparse = false;
#endif
    CHECK(hex_mac_shot_editor_is_open() == 0);

    // Open PNG, reject bad reopen without losing open state, then reopen JPEG.
    CHECK(hex_mac_shot_editor_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
    CHECK(hex_mac_shot_editor_is_open() == 1 && g_se_hwnd != NULL && !IsWindowVisible(g_se_hwnd));
    CHECK(hex_mac_shot_editor_open((const uint8_t *)bad_s, strlen(bad_s)) == 0);
    CHECK(hex_mac_shot_editor_is_open() == 1 && g_se.img.w == 1280 && g_se.img.h == 800);
    CHECK(hex_mac_shot_editor_open((const uint8_t *)jpg_u8, strlen(jpg_u8)) == 1);
    CHECK(hex_mac_shot_editor_is_open() == 1 && g_se.mark_n == 0);

    // WM_CAPTURECHANGED cancels in-progress draw draft cleanly.
    g_se.layout = se_compute_layout(&g_se, 1080, 700);
    se_pick_tool(&g_se, SE_TOOL_ARROW);
    HgPt p0 = shot_to_vp(&g_se, 100, 100);
    CHECK(se_mouse_down(&g_se, &g_se_gfx, p0.x, p0.y, false) && g_se.has_draft);
    SendMessageW(g_se_hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(!g_se.has_draft && g_se.drag_kind == SE_DRAG_NONE && g_se.mark_n == 0);

    // WM_CLOSE cleanup.
    SendMessageW(g_se_hwnd, WM_CLOSE, 0, 0);
    CHECK(hex_mac_shot_editor_is_open() == 0 && g_se_hwnd == NULL && g_se.img.px == NULL);

    // Direct DestroyWindow -> WM_NCDESTROY cleanup.
    CHECK(hex_mac_shot_editor_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
    DestroyWindow(g_se_hwnd);
    CHECK(hex_mac_shot_editor_is_open() == 0 && g_se_hwnd == NULL && g_se.img.px == NULL);

    // Cross-thread close posts SE_WM_CLOSE and clears is_open immediately.
    CHECK(hex_mac_shot_editor_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
    HANDLE th = CreateThread(NULL, 0, close_worker, NULL, 0, NULL);
    CHECK(th != NULL); WaitForSingleObject(th, 5000); CloseHandle(th);
    CHECK(hex_mac_shot_editor_is_open() == 0);
    pump_msgs();
    CHECK(g_se_hwnd == NULL);

    // Stale se_open_on_ui after close must not publish hwnd.
    SeImage dummy = { (uint8_t *)calloc(4, 4), 2, 2, 96.0 };
    CHECK(se_open_on_ui(dummy, se_wdup(L"x.png"), _strdup("x.png"), g_se_seq, g_se_gen) == 0);
    CHECK(g_se_hwnd == NULL);

    DeleteFileW(bad_w); DeleteFileW(emp_w);
    free(bad_s); free(emp_s); free(miss_s); free(dir_s);
}

static void test_tools_crop_and_export(const wchar_t *dir_w, const wchar_t *png_w, const char *png_u8) {
    DWORD clip_before = GetClipboardSequenceNumber();
    CHECK(hex_mac_shot_editor_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
    g_se.layout = se_compute_layout(&g_se, 640, 420); // intentionally smaller than 1280x800!

    // Exercise every drawing tool via pointer helpers.
    SeTool draw_tools[6] = { SE_TOOL_ARROW, SE_TOOL_LINE, SE_TOOL_RECT, SE_TOOL_ELLIPSE, SE_TOOL_PEN, SE_TOOL_HIGHLIGHT };
    for (int i = 0; i < 6; i++) {
        se_pick_tool(&g_se, draw_tools[i]);
        HgPt a = shot_to_vp(&g_se, 300 + i * 40.0f, 160), b = shot_to_vp(&g_se, 380 + i * 40.0f, 240);
        (void)se_mouse_down(&g_se, &g_se_gfx, a.x, a.y, false);
        se_mouse_move(&g_se, (a.x + b.x) * 0.5f, a.y + 10.0f);
        se_mouse_move(&g_se, b.x, b.y);
        se_mouse_up(&g_se, NULL, b.x, b.y);
    }
    CHECK(g_se.mark_n == 6);

    // Step badges auto-increment 1, 2.
    se_pick_tool(&g_se, SE_TOOL_STEP);
    HgPt s1 = shot_to_vp(&g_se, 280, 140), s2 = shot_to_vp(&g_se, 610, 140);
    (void)se_mouse_down(&g_se, &g_se_gfx, s1.x, s1.y, false); (void)se_mouse_down(&g_se, &g_se_gfx, s2.x, s2.y, false);
    CHECK(g_se.mark_n == 8 && g_se.marks[6].step_num == 1 && g_se.marks[7].step_num == 2);

    // Inline text: cancel with Esc, then commit with Enter and edit caret.
    se_pick_tool(&g_se, SE_TOOL_TEXT);
    HgPt tp = shot_to_vp(&g_se, 420, 320);
    (void)se_mouse_down(&g_se, &g_se_gfx, tp.x, tp.y, false);
    se_handle_char(&g_se, L'X');
    CHECK(se_handle_key(&g_se, VK_ESCAPE, false, false, false) && !g_se.is_typing && g_se.mark_n == 8);
    (void)se_mouse_down(&g_se, &g_se_gfx, tp.x, tp.y, false);
    for (const wchar_t *p = L"Hllo!"; *p; p++) se_handle_char(&g_se, *p);
    CHECK(se_handle_key(&g_se, VK_HOME, false, false, false) && se_handle_key(&g_se, VK_RIGHT, false, false, false));
    se_handle_char(&g_se, L'e');
    CHECK(se_handle_key(&g_se, VK_END, false, false, false) && se_handle_key(&g_se, VK_BACK, false, false, false));
    CHECK(se_handle_key(&g_se, VK_RETURN, false, false, false));
    CHECK(g_se.mark_n == 9 && wcscmp(g_se.marks[8].text, L"Hello") == 0);

    // Undo / Redo (Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z) + Select/Move/Delete.
    CHECK(se_handle_key(&g_se, 'Z', true, false, false) && g_se.mark_n == 8 && se_handle_key(&g_se, 'Y', true, false, false) && g_se.mark_n == 9);
    CHECK(se_handle_key(&g_se, 'Z', true, false, false) && g_se.mark_n == 8 && se_handle_key(&g_se, 'Z', true, true, false) && g_se.mark_n == 9);
    se_pick_tool(&g_se, SE_TOOL_SELECT);
    g_se.sel = 7; float ox = g_se.marks[7].pts[0].x;
    HgPt mv0 = shot_to_vp(&g_se, ox, 140), mv1 = shot_to_vp(&g_se, ox + 40, 140);
    (void)se_mouse_down(&g_se, &g_se_gfx, mv0.x, mv0.y, false);
    se_mouse_move(&g_se, mv1.x, mv1.y); se_mouse_up(&g_se, NULL, mv1.x, mv1.y);
    CHECK(fabsf(g_se.marks[7].pts[0].x - (ox + 40.0f)) < 2.0f);
    CHECK(se_handle_key(&g_se, VK_DELETE, false, false, false) && g_se.mark_n == 8);
    CHECK(se_next_step_num(&g_se) == 2);

    // Zoom shortcuts.
    CHECK(se_handle_key(&g_se, VK_OEM_PLUS, true, false, false) && g_se.zoom > 1.1f && se_handle_key(&g_se, '1', true, false, false) && g_se.zoom_is_100);
    CHECK(se_handle_key(&g_se, '0', true, false, false) && !g_se.zoom_is_100 && g_se.zoom == 1.0f);

    // Verify pixelate obscures the 2x2 checkerboard at full 1280x800 resolution (not 640x420 viewport!).
    double diff_before = region_adj_diff(&g_se.img, 30, 586, 190, 654);
    CHECK(diff_before > 200.0);
    SeStyle rs = se_style_def(); rs.redaction = SE_REDACT_PIXELATE; rs.strength = 60;
    add_mark2(&g_se, SE_TOOL_REDACT, (HgPt){ 24, 580 }, (HgPt){ 196, 660 }, rs);
    // Also place a red rect and black-out over it, plus smooth blur and secure blur checks.
    SeStyle rr = se_style_def(); rr.filled = true; rr.color = 0xFF0000u;
    add_mark2(&g_se, SE_TOOL_RECT, (HgPt){ 900, 600 }, (HgPt){ 960, 640 }, rr);
    SeStyle rb = rs; rb.redaction = SE_REDACT_BLACK;
    add_mark2(&g_se, SE_TOOL_REDACT, (HgPt){ 900, 600 }, (HgPt){ 960, 640 }, rb);

    uint8_t *enc = NULL; size_t elen = 0; uint32_t ew = 0, eh = 0;
    CHECK(se_export_flattened(&g_se, false, &enc, &elen, NULL, &ew, &eh));
    CHECK(ew == 1280 && eh == 800 && elen > 8 && enc[0] == 0x89 && enc[1] == 'P' && enc[2] == 'N' && enc[3] == 'G');
    wchar_t out_w[MAX_PATH]; _snwprintf(out_w, MAX_PATH, L"%ls\\exp_full.png", dir_w);
    CHECK(write_bytes(out_w, enc, elen)); free(enc);
    char *out_s = hx_wide_to_utf8(out_w);
    SeImage dec = { 0 };
    CHECK(se_load_image(out_w, (const uint8_t *)out_s, strlen(out_s), &dec));
    CHECK(dec.w == 1280 && dec.h == 800);
    double diff_after = region_adj_diff(&dec, 30, 586, 190, 654);
    CHECK(diff_after < 15.0); // 2x2 checkerboard flattened from ~255 to near-0!
    const uint8_t *bp = dec.px + (620u * dec.w + 930u) * 4u;
    CHECK(bp[0] == 0 && bp[1] == 0 && bp[2] == 0);
    free(dec.px); free(out_s); DeleteFileW(out_w);

    // Secure blur never reads source pixels (identical output for all-black vs all-white).
    uint8_t *blk = (uint8_t *)calloc(64 * 32 * 4, 1), *wht = (uint8_t *)malloc(64 * 32 * 4);
    memset(wht, 255, 64 * 32 * 4);
    SeStyle rsec = rs; rsec.redaction = SE_REDACT_SECURE;
    int x0, y0, pw, ph;
    uint8_t *p1 = se_make_redact_patch(blk, 0, 0, 64, 32, hg_rc(0, 0, 64, 32), rsec, 1.0f, &x0, &y0, &pw, &ph);
    uint8_t *p2 = se_make_redact_patch(wht, 0, 0, 64, 32, hg_rc(0, 0, 64, 32), rsec, 1.0f, &x0, &y0, &pw, &ph);
    CHECK(p1 && p2 && memcmp(p1, p2, (size_t)pw * ph * 4u) == 0);
    free(p1); free(p2); free(blk); free(wht);

    // Smooth blur also collapses checkerboard contrast.
    SeStyle rsm = rs; rsm.redaction = SE_REDACT_SMOOTH; rsm.strength = 60;
    uint8_t *ps = se_make_redact_patch(g_se.img.px, 0, 0, 1280, 800, hg_rc(24, 580, 172, 80), rsm, 1.0f, &x0, &y0, &pw, &ph);
    CHECK(ps != NULL); SeImage smi = { ps, (uint32_t)pw, (uint32_t)ph, 96.0 };
    CHECK(region_adj_diff(&smi, 4, 4, pw - 4, ph - 4) < 5.0); free(ps);

    // Crop: Esc reverts, aspect 16:9 fits, Enter commits, exported PNG/JPEG match exact crop dims.
    se_pick_tool(&g_se, SE_TOOL_CROP);
    g_se.has_crop = true; g_se.crop = hg_rc(10, 10, 200, 100);
    CHECK(se_handle_key(&g_se, VK_ESCAPE, false, false, false) && !g_se.has_crop && g_se.tool == SE_TOOL_SELECT);
    se_pick_tool(&g_se, SE_TOOL_CROP);
    g_se.open_picker = SE_PK_ASPECT; se_handle_hit(&g_se, SE_HIT_CHOICE_BASE + SE_ASP_16_9);
    CHECK(g_se.has_crop && fabsf(hg_rw(g_se.crop) / hg_rh(g_se.crop) - (16.0f / 9.0f)) < 0.02f);
    g_se.crop_aspect = SE_ASP_FREE; g_se.crop = hg_rc(100, 80, 640, 440);
    CHECK(se_handle_key(&g_se, VK_RETURN, false, false, false) && g_se.tool == SE_TOOL_SELECT);
    CHECK(se_export_flattened(&g_se, true, &enc, &elen, NULL, &ew, &eh));
    CHECK(ew == 640 && eh == 440 && elen > 4 && enc[0] == 0xFF && enc[1] == 0xD8 && enc[2] == 0xFF);
    free(enc);

    // Framed export adds exact 2*pad on each axis.
    g_se.frame_on = true; g_se.frame_preset = 0;
    int fpad = 0; float frad = 0; se_frame_metrics(640, 440, true, &fpad, &frad);
    CHECK(se_export_flattened(&g_se, false, &enc, &elen, NULL, &ew, &eh));
    CHECK(ew == 640u + 2u * (uint32_t)fpad && eh == 440u + 2u * (uint32_t)fpad); free(enc);
    g_se.frame_on = false;

    // Copy (no-clipboard test mode), Pin (fail deletes temp, ok keeps), Save As (JPEG), Done (saves + closes).
    CHECK(se_do_copy(&g_se) && g_se_test_copy_count == 1 && g_se_test_copy_w == 640 && g_se_test_copy_h == 440 && g_se_test_copy_png_len > 0 && !g_se_test_copy_hdrop);
    CHECK(GetClipboardSequenceNumber() == clip_before);
#ifndef HEX_TEST_WITH_PIN_WIN
    g_stub_pin_ok = false; CHECK(!se_do_pin(&g_se));
    wchar_t *pw_fail = hx_utf8_to_wide((const uint8_t *)g_stub_pin_last, strlen(g_stub_pin_last));
    CHECK(pw_fail && GetFileAttributesW(pw_fail) == INVALID_FILE_ATTRIBUTES); free(pw_fail);
    g_stub_pin_ok = true; CHECK(se_do_pin(&g_se));
    wchar_t *pw_ok = hx_utf8_to_wide((const uint8_t *)g_stub_pin_last, strlen(g_stub_pin_last));
    CHECK(pw_ok && GetFileAttributesW(pw_ok) != INVALID_FILE_ATTRIBUTES); DeleteFileW(pw_ok); free(pw_ok);
#endif
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    wchar_t sa_w[MAX_PATH]; _snwprintf(sa_w, MAX_PATH, L"%ls\\saved_as.jpg", dir_w);
    char *sa_s = hx_wide_to_utf8(sa_w); strcpy_s(g_stub_dlg_path, sizeof(g_stub_dlg_path), sa_s);
    CHECK(se_do_save_as(&g_se) && !g_se.dirty && GetFileAttributesW(sa_w) != INVALID_FILE_ATTRIBUTES);
    g_se.dirty = true; se_do_done(&g_se);
    CHECK(hex_mac_shot_editor_is_open() == 0);
    DeleteFileW(sa_w); free(sa_s); g_stub_dlg_path[0] = 0;
#else
    hex_mac_shot_editor_close();
#endif
    (void)png_w;
}

static void test_regressions(const char *png_u8) {
    CHECK(hex_mac_shot_editor_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
    g_se.layout = se_compute_layout(&g_se, 1080, 700);
    // Clean copy allows CF_HDROP; no-op crop Esc stays clean.
    CHECK(se_do_copy(&g_se) && g_se_test_copy_hdrop);
    se_pick_tool(&g_se, SE_TOOL_CROP);
    CHECK(se_handle_key(&g_se, VK_ESCAPE, false, false, false) && !g_se.dirty);
    CHECK(se_do_copy(&g_se) && g_se_test_copy_hdrop);
    // Crop Esc after saving a changed crop marks dirty and omits CF_HDROP.
    se_pick_tool(&g_se, SE_TOOL_CROP);
    g_se.has_crop = true; g_se.crop = hg_rc(100, 80, 640, 440); g_se.dirty = false;
    CHECK(se_handle_key(&g_se, VK_ESCAPE, false, false, false) && !g_se.has_crop && g_se.dirty);
    CHECK(se_do_copy(&g_se) && !g_se_test_copy_hdrop);
    // Clicking outside a saved crop and releasing without drag clears 0x0, marks dirty, omits CF_HDROP.
    g_se.has_crop = true; g_se.crop = hg_rc(200, 200, 400, 300); g_se.dirty = false;
    se_pick_tool(&g_se, SE_TOOL_CROP);
    g_se.layout = se_compute_layout(&g_se, 1080, 700);
    HgPt out_pt = shot_to_vp(&g_se, 20, 20);
    CHECK(se_mouse_down(&g_se, &g_se_gfx, out_pt.x, out_pt.y, false) && g_se.dirty);
    se_mouse_up(&g_se, NULL, out_pt.x, out_pt.y);
    CHECK(!g_se.has_crop && g_se.dirty && se_do_copy(&g_se) && !g_se_test_copy_hdrop);
    // Same via WM_CAPTURECHANGED.
    g_se.has_crop = true; g_se.crop = hg_rc(200, 200, 400, 300); g_se.dirty = false;
    CHECK(se_mouse_down(&g_se, &g_se_gfx, out_pt.x, out_pt.y, false));
    SendMessageW(g_se_hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(!g_se.has_crop && g_se.dirty);
    // Pixelate and smooth blur both obscure an earlier sharp red stripe mark on export.
    se_clear_all(&g_se);
    SeStyle red = se_style_def(); red.filled = true; red.color = 0xFF0000u;
    add_mark2(&g_se, SE_TOOL_RECT, (HgPt){ 800, 600 }, (HgPt){ 808, 632 }, red);
    SeStyle rp = se_style_def(); rp.redaction = SE_REDACT_PIXELATE; rp.strength = 80;
    add_mark2(&g_se, SE_TOOL_REDACT, (HgPt){ 790, 600 }, (HgPt){ 830, 632 }, rp);
    add_mark2(&g_se, SE_TOOL_RECT, (HgPt){ 900, 600 }, (HgPt){ 908, 632 }, red);
    SeStyle rsm = rp; rsm.redaction = SE_REDACT_SMOOTH; rsm.strength = 80;
    add_mark2(&g_se, SE_TOOL_REDACT, (HgPt){ 890, 600 }, (HgPt){ 930, 632 }, rsm);
    uint8_t *bgra = NULL; uint32_t ew = 0, eh = 0;
    CHECK(se_export_flattened(&g_se, false, NULL, NULL, &bgra, &ew, &eh));
    const uint8_t *pp = bgra + (616u * ew + 804u) * 4u, *sp = bgra + (616u * ew + 904u) * 4u;
    CHECK(pp[0] > 80 && pp[0] < 245 && pp[1] > 80 && sp[0] > 80 && sp[0] < 245 && sp[1] > 80);
    free(bgra);
    // Fractional redaction bounds expand outward via floorf/ceilf.
    int rx0 = 0, ry0 = 0, rw = 0, rh = 0;
    uint8_t *fp = se_make_redact_patch(g_se.img.px, 0, 0, 1280, 800, (HgRect){ 10.2f, 12.7f, 20.1f, 25.3f }, rp, 1.0f, &rx0, &ry0, &rw, &rh);
    CHECK(fp && rx0 == 10 && ry0 == 12 && rw == 11 && rh == 14); free(fp);
    // CreateBitmap failure: redaction fails closed to solid black; framed export returns false.
    g_se_test_fail_bmp = true;
    CHECK(se_export_flattened(&g_se, false, NULL, NULL, &bgra, &ew, &eh));
    const uint8_t *fbp = bgra + (616u * ew + 804u) * 4u;
    CHECK(fbp[0] == 0 && fbp[1] == 0 && fbp[2] == 0); free(bgra);
    g_se.frame_on = true;
    CHECK(!se_export_flattened(&g_se, false, NULL, NULL, &bgra, &ew, &eh) && bgra == NULL);
    g_se.frame_on = false; g_se_test_fail_bmp = false;
    // 64+ undo/redo ring cap.
    se_clear_all(&g_se); se_clear_history(&g_se);
    for (int i = 0; i < 70; i++) add_mark2(&g_se, SE_TOOL_LINE, (HgPt){ 10, 10 }, (HgPt){ 50, 50 }, se_style_def());
    CHECK(g_se.mark_n == 70 && g_se.undo_n == SE_MAX_UNDO);
    for (int i = 0; i < SE_MAX_UNDO + 5; i++) se_undo(&g_se);
    CHECK(g_se.mark_n == 70 - SE_MAX_UNDO && g_se.undo_n == 0 && g_se.redo_n == SE_MAX_UNDO);
    for (int i = 0; i < SE_MAX_UNDO + 5; i++) se_redo(&g_se);
    CHECK(g_se.mark_n == 70 && g_se.undo_n == SE_MAX_UNDO && g_se.redo_n == 0);
    // WM_KILLFOCUS, dialog re-entrancy guard, delete-while-typing, slider undo, and popup scroll clamp.
    g_se.space_down = true; SendMessageW(g_se_hwnd, WM_KILLFOCUS, 0, 0); CHECK(!g_se.space_down);
    g_se_in_dialog = true; CHECK(!se_do_save_as(&g_se)); g_se_in_dialog = false;
    g_se.sel = 0; se_begin_text(&g_se, (HgPt){ 20, 20 }, -1); se_delete_sel(&g_se);
    CHECK(!g_se.is_typing && g_se.mark_n == 69);
    g_se.sel = -1; g_se.tool = SE_TOOL_REDACT; g_se.hits.n = 0; g_se.slider_track = hg_rc(10, 10, 100, 20);
    se_hit_add(&g_se.hits, g_se.slider_track, SE_HIT_SLIDER, true, true);
    se_clear_history(&g_se);
    CHECK(se_mouse_down(&g_se, &g_se_gfx, 60, 20, false) && g_se.undo_n == 0);
    se_mouse_up(&g_se, NULL, 60, 20);
    g_se.tool = SE_TOOL_TEXT; g_se.popup = SE_POPUP_PICKER; g_se.open_picker = SE_PK_FONT; g_se.popup_scroll = 9999.0f;
    CHECK(hg_surf_ensure(&g_se_surf, 960, 600) && hg_gfx_begin(&g_se_gfx, &g_se_surf, 96.0f));
    g_se.has_backdrop = false;
    se_draw(&g_se, &g_se_gfx, 960, 600, 96.0f, false); CHECK(hg_gfx_end(&g_se_gfx));
    CHECK(g_se_surf.bits && g_se_surf.bits[3] == 255u);
    CHECK(g_se.popup_scroll < 500.0f && hg_rh(g_se.scroll_r) > 1.0f);
    for (int i = 0; i < g_se.hits.n; i++)
        if (g_se.hits.items[i].tag >= SE_HIT_CHOICE_BASE && g_se.hits.items[i].tag < SE_HIT_FRAME_BASE)
            CHECK(g_se.hits.items[i].r.t >= g_se.scroll_r.t && g_se.hits.items[i].r.b <= g_se.scroll_r.b);
    hex_mac_shot_editor_close();
}

static void draw_redact_once(HgGfx *g, HgSurface *sf, const SeMark *m, const uint8_t *src,
                             uint64_t gen, float scale, SeRedactCache *cache, uint8_t *out, size_t nbytes) {
    CHECK(hg_gfx_begin(g, sf, 96.0f));
    se_draw_mark_cached(g, m, src, gen, 0, 0, 128, 64, 1.0f, scale, cache);
    CHECK(hg_gfx_end(g));
    memcpy(out, sf->bits, nbytes);
}

static void test_redact_cache(void) {
    const int w = 128, h = 64;
    const size_t nbytes = (size_t)w * (size_t)h * 4u;
    uint8_t *img_a = (uint8_t *)malloc(nbytes);
    uint8_t *img_b = (uint8_t *)malloc(nbytes);
    uint8_t *ref = (uint8_t *)malloc(nbytes);
    uint8_t *cur = (uint8_t *)malloc(nbytes);
    uint8_t *prev = (uint8_t *)malloc(nbytes);
    CHECK(img_a && img_b && ref && cur && prev);
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            size_t o = ((size_t)y * (size_t)w + (size_t)x) * 4u;
            bool left = x < 48;
            img_a[o + 0] = 0u;
            img_a[o + 1] = left ? 0u : 240u;
            img_a[o + 2] = left ? 240u : 0u;
            img_a[o + 3] = 255u;
            img_b[o + 0] = left ? 240u : 0u;
            img_b[o + 1] = left ? 0u : 240u;
            img_b[o + 2] = left ? 0u : 240u;
            img_b[o + 3] = 255u;
        }
    }
    HgGfx g = { 0 };
    HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, w, h));
    SeRedactCache cache;
    memset(&cache, 0, sizeof(cache));
    SeStyle st = se_style_def();
    st.redaction = SE_REDACT_SMOOTH;
    st.strength = 20;
    SeMark m;
    CHECK(se_mark_init(&m, SE_TOOL_REDACT, (HgPt){ 8.0f, 8.0f }, st));
    m.pts[1] = (HgPt){ 88.0f, 48.0f };

    // Repeated redraws hit the cache and match uncached output byte-for-byte.
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, NULL, ref, nbytes);
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, prev, nbytes);
    CHECK(cache.builds == 1u && cache.hits == 0u && memcmp(prev, ref, nbytes) == 0);
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == 1u && cache.hits == 1u && memcmp(cur, prev, nbytes) == 0);

    // Changing rect, mode, strength, scale, source pointer, or source generation rebuilds.
    m.pts[0] = (HgPt){ 16.0f, 8.0f };
    m.pts[1] = (HgPt){ 96.0f, 48.0f };
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == 2u && memcmp(cur, prev, nbytes) != 0);
    m.pts[0] = (HgPt){ 8.0f, 8.0f };
    m.pts[1] = (HgPt){ 88.0f, 48.0f };

    m.style.redaction = SE_REDACT_PIXELATE;
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == 3u && memcmp(cur, prev, nbytes) != 0);
    memcpy(ref, cur, nbytes);
    m.style.redaction = SE_REDACT_SECURE;
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == 4u && memcmp(cur, ref, nbytes) != 0);

    m.style.redaction = SE_REDACT_SMOOTH;
    m.style.strength = 90;
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == 5u && memcmp(cur, prev, nbytes) != 0);

    m.style.strength = 20;
    draw_redact_once(&g, &sf, &m, img_a, 1u, 2.0f, &cache, cur, nbytes);
    CHECK(cache.builds == 6u && memcmp(cur, prev, nbytes) != 0);

    draw_redact_once(&g, &sf, &m, img_b, 1u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == 7u && memcmp(cur, prev, nbytes) != 0);
    memcpy(ref, cur, nbytes);
    memset(img_b, 255, nbytes);
    draw_redact_once(&g, &sf, &m, img_b, 2u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == 8u && memcmp(cur, ref, nbytes) != 0);

    // LRU eviction past capacity keeps slot count and byte accounting exact.
    se_redact_cache_clear(&cache);
    CHECK(cache.bytes == 0u && cache.rt == NULL);
    uint64_t b0 = cache.builds;
    for (int i = 0; i < SE_REDACT_CACHE_CAP + 4; i++) {
        m.pts[0] = (HgPt){ (float)i, 0.0f };
        m.pts[1] = (HgPt){ (float)(i + 16), 16.0f };
        draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, cur, nbytes);
    }
    CHECK(cache.builds == b0 + (uint64_t)(SE_REDACT_CACHE_CAP + 4));
    int live = 0;
    for (int i = 0; i < SE_REDACT_CACHE_CAP; i++) {
        if (cache.slots[i].bmp) live++;
    }
    CHECK(live == SE_REDACT_CACHE_CAP);
    CHECK(cache.bytes == (size_t)SE_REDACT_CACHE_CAP * 16u * 16u * 4u);
    uint64_t b1 = cache.builds, h1 = cache.hits;
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == b1 && cache.hits == h1 + 1u);
    m.pts[0] = (HgPt){ 0.0f, 0.0f };
    m.pts[1] = (HgPt){ 16.0f, 16.0f };
    draw_redact_once(&g, &sf, &m, img_a, 1u, 1.0f, &cache, cur, nbytes);
    CHECK(cache.builds == b1 + 1u);

    // Clearing releases every slot and is safe to call repeatedly or with NULL.
    se_redact_cache_clear(&cache);
    se_redact_cache_clear(&cache);
    se_redact_cache_clear(NULL);
    for (int i = 0; i < SE_REDACT_CACHE_CAP; i++) {
        CHECK(cache.slots[i].bmp == NULL && cache.slots[i].bytes == 0u);
    }
    CHECK(cache.bytes == 0u && cache.rt == NULL);

    // End-to-end se_draw reuses SeState's cache and se_state_reset clears it.
    SeState *es = (SeState *)calloc(1, sizeof(*es));
    CHECK(es != NULL);
    se_init_defaults(es);
    es->img = (SeImage){ .px = img_a, .w = (uint32_t)w, .h = (uint32_t)h, .dpi = 96.0 };
    img_a = NULL;
    es->active_gen = 9u;
    add_mark2(es, SE_TOOL_REDACT, (HgPt){ 8.0f, 8.0f }, (HgPt){ 88.0f, 48.0f }, st);
    CHECK(hg_surf_ensure(&sf, 640, 400));
    CHECK(hg_gfx_begin(&g, &sf, 96.0f));
    se_draw(es, &g, 640.0f, 400.0f, 96.0f, false);
    CHECK(hg_gfx_end(&g));
    CHECK(hg_gfx_begin(&g, &sf, 96.0f));
    se_draw(es, &g, 640.0f, 400.0f, 96.0f, false);
    CHECK(hg_gfx_end(&g));
    CHECK(es->redact_cache.builds == 1u && es->redact_cache.hits == 1u);
    se_state_reset(es);
    CHECK(es->redact_cache.bytes == 0u && es->redact_cache.rt == NULL);
    free(es);

    se_mark_free(&m);
    hg_surf_free(&sf);
    hg_gfx_free(&g);
    free(img_a);
    free(img_b);
    free(ref);
    free(cur);
    free(prev);
}

static void test_handle_leaks(const char *png_u8) {
    HANDLE proc = GetCurrentProcess();
    for (int i = 0; i < 2; i++) { // warmup one-time D2D/DWrite/class caches
        CHECK(hex_mac_shot_editor_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
        CHECK(hg_surf_ensure(&g_se_surf, 960, 600) && hg_gfx_begin(&g_se_gfx, &g_se_surf, 96.0f));
        se_draw(&g_se, &g_se_gfx, 960, 600, 96.0f, false); CHECK(hg_gfx_end(&g_se_gfx));
        hex_mac_shot_editor_close();
    }
    DWORD gdi0 = GetGuiResources(proc, GR_GDIOBJECTS), usr0 = GetGuiResources(proc, GR_USEROBJECTS);
    for (int i = 0; i < 20; i++) {
        CHECK(hex_mac_shot_editor_open((const uint8_t *)png_u8, strlen(png_u8)) == 1);
        add_mark2(&g_se, SE_TOOL_ARROW, (HgPt){ 100, 100 }, (HgPt){ 300, 220 }, se_style_def());
        CHECK(hg_surf_ensure(&g_se_surf, 960, 600) && hg_gfx_begin(&g_se_gfx, &g_se_surf, 96.0f));
        se_draw(&g_se, &g_se_gfx, 960, 600, 96.0f, false); CHECK(hg_gfx_end(&g_se_gfx));
        if (i % 3 == 0) SendMessageW(g_se_hwnd, WM_CLOSE, 0, 0);
        else if (i % 3 == 1) DestroyWindow(g_se_hwnd);
        else hex_mac_shot_editor_close();
    }
    DWORD gdi1 = GetGuiResources(proc, GR_GDIOBJECTS), usr1 = GetGuiResources(proc, GR_USEROBJECTS);
    printf("handles after 20 cycles: GDI %lu -> %lu, USER %lu -> %lu\n", (unsigned long)gdi0, (unsigned long)gdi1, (unsigned long)usr0, (unsigned long)usr1);
    CHECK(gdi1 <= gdi0 && usr1 <= usr0);
}

static void populate_demo_marks(SeState *st) {
    SeStyle s = se_style_def();
    s.color = 0xED3838u; s.size = 4; s.rounded = true;
    add_mark2(st, SE_TOOL_RECT, (HgPt){ 258, 120 }, (HgPt){ 578, 256 }, s);
    s.color = 0x2477EDu; s.size = 4;
    add_mark2(st, SE_TOOL_ELLIPSE, (HgPt){ 968, 336 }, (HgPt){ 1044, 492 }, s);
    s.color = 0xED3838u; s.size = 5;
    add_mark2(st, SE_TOOL_ARROW, (HgPt){ 842, 316 }, (HgPt){ 964, 368 }, s);
    s.color = 0xFFDC00u; s.opacity = 42;
    add_mark2(st, SE_TOOL_HIGHLIGHT, (HgPt){ 282, 654 }, (HgPt){ 748, 684 }, s);
    s.color = 0x26B653u; s.size = 4;
    SeMark pen; CHECK(se_mark_init(&pen, SE_TOOL_PEN, (HgPt){ 1086, 86 }, s));
    for (int i = 1; i <= 18; i++) { float t = (float)i / 18.0f; (void)se_mark_push_pt(&pen, (HgPt){ 1086 + t * 150.0f, 86 + sinf(t * 9.0f) * 3.5f }); }
    se_push_undo(st); CHECK(se_add_mark(st, &pen));
    s = se_style_def(); s.redaction = SE_REDACT_PIXELATE; s.strength = 48;
    add_mark2(st, SE_TOOL_REDACT, (HgPt){ 282, 594 }, (HgPt){ 712, 638 }, s);
    s = se_style_def(); s.color = 0xED3838u; s.size = 20; s.text = SE_TS_PILL;
    SeMark tx; CHECK(se_mark_init(&tx, SE_TOOL_TEXT, (HgPt){ 696, 298 }, s)); tx.text = se_wdup(L"Peak stage");
    se_push_undo(st); CHECK(se_add_mark(st, &tx));
    s = se_style_def(); s.color = 0xED3838u; s.size = 5; SeMark b1, b2;
    CHECK(se_mark_init(&b1, SE_TOOL_STEP, (HgPt){ 262, 124 }, s)); b1.step_num = 1; se_push_undo(st); CHECK(se_add_mark(st, &b1));
    CHECK(se_mark_init(&b2, SE_TOOL_STEP, (HgPt){ 1088, 38 }, s)); b2.step_num = 2; se_push_undo(st); CHECK(se_add_mark(st, &b2));
    st->dirty = true;
}
static void render_scene(const wchar_t *out, SeState *st, float w, float h, float dpi, bool dark) {
    st->dark = dark; st->has_backdrop = true; st->dpi = dpi;
    float sc = dpi / 96.0f; int pad = (int)lroundf(20.0f * sc);
    int cw = (int)lroundf(w * sc), ch = (int)lroundf(h * sc), bw = cw + pad * 2, bh = ch + pad * 2;
    uint8_t *bg = (uint8_t *)malloc((size_t)bw * bh * 4u); CHECK(bg != NULL);
    fill_wallpaper(bg, bw, bh, dark);
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, cw, ch) && hg_gfx_begin(&g, &sf, dpi));
    se_draw(st, &g, w, h, dpi, true);
    CHECK(hg_gfx_end(&g));
    hg_rel(&st->cached_bmp); st->cached_rt = NULL;
    se_redact_cache_clear(&st->redact_cache);
    blit_pbgra(bg, bw, bh, &sf, pad, pad);
    CHECK(save_bgra_png(out, bg, (uint32_t)bw, (uint32_t)bh));
    free(bg); hg_surf_free(&sf); hg_gfx_free(&g);
}
static void render_all(const char *dir_u8, const wchar_t *shot_w, const char *shot_u8) {
    wchar_t dir[MAX_PATH], p[MAX_PATH];
    MultiByteToWideChar(CP_UTF8, 0, dir_u8, -1, dir, MAX_PATH); CreateDirectoryW(dir, NULL);
    SeState *st = (SeState *)calloc(1, sizeof(*st)); CHECK(st != NULL);
    se_init_defaults(st);
    CHECK(se_load_image(shot_w, (const uint8_t *)shot_u8, strlen(shot_u8), &st->img));
    st->file_w = se_wdup(shot_w); st->file_u8 = _strdup(shot_u8); st->ui_open = true;
    populate_demo_marks(st);

    _snwprintf(p, MAX_PATH, L"%ls\\shot_editor_dark_100.png", dir); render_scene(p, st, 1120, 720, 96.0f, true);
    st->popup = SE_POPUP_PICKER; st->open_picker = SE_PK_COLOR;
    _snwprintf(p, MAX_PATH, L"%ls\\shot_editor_dark_150.png", dir); render_scene(p, st, 1120, 720, 144.0f, true);
    st->popup = SE_POPUP_NONE; st->tool = SE_TOOL_SELECT; st->tool_pill = hg_at(SE_TOOL_SELECT); st->sel = 1;
    _snwprintf(p, MAX_PATH, L"%ls\\shot_editor_light_100.png", dir); render_scene(p, st, 1120, 720, 96.0f, false);
    st->sel = -1; st->tool = SE_TOOL_REDACT; st->tool_pill = hg_at(SE_TOOL_REDACT);
    st->frame_on = true; st->frame_preset = 0; st->popup = SE_POPUP_FRAME;
    _snwprintf(p, MAX_PATH, L"%ls\\shot_editor_light_150.png", dir); render_scene(p, st, 1120, 720, 144.0f, false);
    st->popup = SE_POPUP_NONE; st->frame_on = false;
    st->tool = SE_TOOL_CROP; st->tool_pill = hg_at(SE_TOOL_CROP);
    st->has_crop = true; st->crop_aspect = SE_ASP_16_9; st->crop = hg_rc(236, 20, 1024, 576);
    _snwprintf(p, MAX_PATH, L"%ls\\shot_editor_crop_dark_150.png", dir); render_scene(p, st, 1120, 720, 144.0f, true);
    st->has_crop = false; st->tool = SE_TOOL_ARROW; st->tool_pill = hg_at(SE_TOOL_ARROW);
    st->popup = SE_POPUP_MORE; st->copied_flash = true;
    _snwprintf(p, MAX_PATH, L"%ls\\shot_editor_more_dark_100.png", dir); render_scene(p, st, 1120, 720, 96.0f, true);
    // Real full-resolution WIC export (framed PNG + cropped PNG).
    st->popup = SE_POPUP_NONE; st->frame_on = true; st->frame_preset = 0;
    uint8_t *enc = NULL; size_t elen = 0;
    CHECK(se_export_flattened(st, false, &enc, &elen, NULL, NULL, NULL));
    _snwprintf(p, MAX_PATH, L"%ls\\shot_editor_exported_framed.png", dir); CHECK(write_bytes(p, enc, elen)); free(enc);
    st->frame_on = false; st->has_crop = true; st->crop = hg_rc(236, 20, 1024, 680);
    CHECK(se_export_flattened(st, false, &enc, &elen, NULL, NULL, NULL));
    _snwprintf(p, MAX_PATH, L"%ls\\shot_editor_exported_cropped.png", dir); CHECK(write_bytes(p, enc, elen)); free(enc);
    se_state_reset(st); free(st);
    printf("rendered 8 PNGs into %s\n", dir_u8);
}

int main(int argc, char **argv) {
    (void)SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    const char *out_dir = NULL;
    for (int i = 1; i < argc; i++) if (!strcmp(argv[i], "--out") && i + 1 < argc) out_dir = argv[++i];
    wchar_t tbase[MAX_PATH], tdir[MAX_PATH], png_w[MAX_PATH], jpg_w[MAX_PATH];
    CHECK(GetTempPathW(MAX_PATH, tbase) > 0);
    _snwprintf(tdir, MAX_PATH, L"%lshex_se_test_%lu", tbase, (unsigned long)GetCurrentProcessId());
    CreateDirectoryW(tdir, NULL);
    _snwprintf(png_w, MAX_PATH, L"%ls\\sample.png", tdir); _snwprintf(jpg_w, MAX_PATH, L"%ls\\sample.jpg", tdir);
    make_synthetic_shot(png_w, 1280, 800, true);
    char *png_u8 = hx_wide_to_utf8(png_w), *jpg_u8 = hx_wide_to_utf8(jpg_w);
    SeState tmp; memset(&tmp, 0, sizeof(tmp)); se_init_defaults(&tmp);
    CHECK(se_load_image(png_w, (const uint8_t *)png_u8, strlen(png_u8), &tmp.img));
    uint8_t *je = NULL; size_t jl = 0;
    CHECK(se_export_flattened(&tmp, true, &je, &jl, NULL, NULL, NULL) && write_bytes(jpg_w, je, jl));
    free(je); se_state_reset(&tmp);

    test_bounds_and_lifecycle(tdir, png_u8, jpg_u8);
    test_tools_crop_and_export(tdir, png_w, png_u8);
    test_regressions(png_u8);
    test_redact_cache();
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    if (GetFileAttributesW(L"resources\\windows\\BloodHex.ico") != INVALID_FILE_ATTRIBUTES) wcscpy_s(g_stub_ico_path, MAX_PATH, L"resources\\windows\\BloodHex.ico");
#endif
    test_handle_leaks(png_u8);
    if (out_dir) { make_synthetic_shot(png_w, 1280, 800, false); render_all(out_dir, png_w, png_u8); }

    DeleteFileW(png_w); DeleteFileW(jpg_w); RemoveDirectoryW(tdir); free(png_u8); free(jpg_u8);
    if (SUCCEEDED(chr)) CoUninitialize();
    printf("ok: test_shot_editor_win (%d checks)\n", g_checks);
    return 0;
}
