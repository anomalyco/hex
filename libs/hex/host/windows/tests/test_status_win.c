// Standalone C11 unit test for libs/hex/host/windows/status_win.c.
// Runs completely headless (skips Shell_NotifyIconW; never shows a window or moves the cursor).
// Optional: pass --sheet <out.png> to write a visual contact sheet of real rasterizer + DrawIconEx output.
#define HEX_WIN_STATUS_TEST 1
#include "../status_win.c"

#include <assert.h>
#include <stdio.h>

// ---- Minimal win_util.h / runtime_win.c stubs for standalone linking ----
static int  g_init_calls = 0;
static int  g_wake_calls = 0;
static int  g_clear_wake_calls = 0;
static HWND g_noted_hwnd = NULL;
static HWND g_cleared_hwnd = NULL;
static bool g_light_theme = false;
static wchar_t g_extra_res_dir[MAX_PATH] = { 0 };

void hx_win_init_once(void) { g_init_calls++; }
void hex_mac_wake_ui(void) { g_wake_calls++; }
void hx_win_note_ui_thread(HWND h) { g_noted_hwnd = h; }
void hx_win_clear_wake_hwnd(HWND h) { g_cleared_hwnd = h; }
void hx_win_clear_wake(void) { g_clear_wake_calls++; }
bool hx_win_system_uses_light_theme(void) { return g_light_theme; }

wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) {
        wchar_t *e = (wchar_t *)malloc(sizeof(wchar_t));
        if (e) e[0] = L'\0';
        return e;
    }
    if (!src || len > (uint64_t)INT_MAX || memchr(src, 0, (size_t)len)) return NULL;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (n <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc(((size_t)n + 1u) * sizeof(wchar_t));
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, n) != n) {
        free(w);
        return NULL;
    }
    w[n] = L'\0';
    return w;
}

static bool file_exists_w(const wchar_t *p) {
    DWORD a = GetFileAttributesW(p);
    return a != INVALID_FILE_ATTRIBUTES && !(a & FILE_ATTRIBUTE_DIRECTORY);
}

bool hx_win_find_resource(const wchar_t *rel, wchar_t *dst, size_t cap) {
    if (!rel || !dst || cap == 0) return false;
    wchar_t cwd[MAX_PATH];
    if (g_extra_res_dir[0]) {
        _snwprintf(dst, cap - 1, L"%ls\\%ls", g_extra_res_dir, rel);
        dst[cap - 1] = L'\0';
        if (file_exists_w(dst)) return true;
    }
    if (GetCurrentDirectoryW(MAX_PATH, cwd) > 0) {
        _snwprintf(dst, cap - 1, L"%ls\\resources\\%ls", cwd, rel);
        dst[cap - 1] = L'\0';
        if (file_exists_w(dst)) return true;
    }
    return false;
}

typedef struct { const wchar_t *cls, *title, *excl; DWORD pid; HWND found; } FindCtx;
static BOOL CALLBACK find_own_cb(HWND h, LPARAM lp) {
    FindCtx *c = (FindCtx *)lp;
    DWORD pid = 0;
    (void)GetWindowThreadProcessId(h, &pid);
    if (pid != c->pid) return TRUE;
    wchar_t cls[128] = { 0 }, ttl[256] = { 0 };
    if (c->cls && (!GetClassNameW(h, cls, 128) || wcscmp(cls, c->cls) != 0)) return TRUE;
    (void)GetWindowTextW(h, ttl, 256);
    if (c->excl && wcscmp(ttl, c->excl) == 0) return TRUE;
    if (c->title && wcscmp(ttl, c->title) != 0) return TRUE;
    c->found = h;
    return FALSE;
}

HWND hx_win_find_own_hwnd(const wchar_t *cls, const wchar_t *title, const wchar_t *excl) {
    FindCtx c = { cls, title, excl, GetCurrentProcessId(), NULL };
    (void)EnumWindows(find_own_cb, (LPARAM)&c);
    return c.found;
}

// ---- Assertions ----
static int g_checks = 0;
#define CHECK(expr) do { \
    g_checks++; \
    if (!(expr)) { \
        fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #expr); \
        exit(1); \
    } \
} while (0)

static void test_null_and_glass_safety(void) {
    uint8_t buf[16] = { 0 };
    CHECK(hex_mac_status_set_icon(0, (const uint8_t *)"ruby", 4) == 0);
    CHECK(hex_mac_status_set_mode(0, 1) == 0);
    CHECK(hex_mac_status_set_visible(0, 1) == 0);
    CHECK(hex_mac_status_set_title(0, (const uint8_t *)"hi", 2) == 0);
    CHECK(hex_mac_status_set_menu(0, (const uint8_t *)"S\n", 2) == 0);
    CHECK(hex_mac_status_poll(0) == 0);
    CHECK(hex_mac_status_close(0) == 0);
    CHECK(hex_mac_icon_rgba(NULL, 4, 2, buf, sizeof(buf)) == 0);
    CHECK(hex_mac_icon_rgba((const uint8_t *)"ruby", 4, 2, NULL, sizeof(buf)) == 0);

    CHECK(hex_mac_hud_set_glass_pills(0, 0, 100, 40, 20, 1, 0, 0, 0, 0, 0, 0) == 0);
    CHECK(hex_mac_hud_set_glass_style(0) == 0);
    CHECK(hex_mac_hud_set_glass_style(4) == 0);
    CHECK(hex_mac_hud_set_glass_slot(0, 0, 0, 100, 40, 20, 1, 0, 0.2f, 1, 1, 1, 1, 0) == 0);

    // No HUD window exists yet.
    CHECK(hex_mac_hud_set_alpha(0.5f) == 0);
    float xy[3] = { 9.0f, 9.0f, 9.0f };
    CHECK(hex_mac_hud_poll_hover(10, 10, 200, 40, 34, 1, NULL, 3) == 0);
    CHECK(hex_mac_hud_poll_hover(10, 10, 200, 40, 34, 1, xy, 1) == 0);
    CHECK(xy[0] == 9.0f);
    CHECK(hex_mac_hud_poll_hover(10, 10, 200, 40, 34, 1, xy, 2) == 0);
    CHECK(xy[0] == -1.0f && xy[1] == -1.0f && xy[2] == 9.0f);
    CHECK(hex_mac_hud_poll_hover(10, 10, 200, 40, 34, 1, xy, 3) == 0);
    CHECK(xy[0] == -1.0f && xy[1] == -1.0f && xy[2] == 0.0f);
}

static void test_icon_rgba(void) {
    uint8_t *buf = (uint8_t *)malloc(64u * 64u * 4u);
    CHECK(buf != NULL);

    // Strict [a-z]{1,32} path-traversal and character rejection.
    const char *bad[] = {
        "", "../ruby", "..\\ruby", "icons/ruby", "Ruby", "RUBY", "ruby1",
        "ruby.png", "ruby-1", "ruby_1", "ruby ", " ruby", "a:b",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", // 33 chars
    };
    for (size_t i = 0; i < sizeof(bad) / sizeof(bad[0]); i++) {
        CHECK(hex_mac_icon_rgba((const uint8_t *)bad[i], strlen(bad[i]), 64, buf, 64 * 64 * 4) == 0);
    }
    const uint8_t nul_name[5] = { 'r', 'u', 0, 'b', 'y' };
    CHECK(hex_mac_icon_rgba(nul_name, 5, 64, buf, 64 * 64 * 4) == 0);
    CHECK(hex_mac_icon_rgba((const uint8_t *)"nonexistenticon", 15, 64, buf, 64 * 64 * 4) == 0);

    // Dimension & capacity bounds (including overflow-sized side).
    CHECK(hex_mac_icon_rgba((const uint8_t *)"ruby", 4, 0, buf, 64 * 64 * 4) == 0);
    CHECK(hex_mac_icon_rgba((const uint8_t *)"ruby", 4, 1025, buf, UINT64_MAX) == 0);
    CHECK(hex_mac_icon_rgba((const uint8_t *)"ruby", 4, UINT64_MAX, buf, UINT64_MAX) == 0);
    CHECK(hex_mac_icon_rgba((const uint8_t *)"ruby", 4, 64, buf, 64 * 64 * 4 - 1) == 0);

    // Real decode of resources/icons/ruby.png -> 64x64 straight RGBA8.
    memset(buf, 0xCC, 64 * 64 * 4);
    CHECK(hex_mac_icon_rgba((const uint8_t *)"ruby", 4, 64, buf, 64 * 64 * 4) == 1);
    CHECK(buf[3] == 0); // top-left corner is transparent
    CHECK(buf[(63 * 64 + 63) * 4 + 3] == 0); // bottom-right corner is transparent
    uint64_t sum_r = 0, sum_g = 0, sum_b = 0, opaque = 0, semi = 0;
    for (size_t i = 0; i < 64 * 64 * 4; i += 4) {
        if (buf[i + 3] == 255) {
            opaque++;
            sum_r += buf[i];
            sum_g += buf[i + 1];
            sum_b += buf[i + 2];
        } else if (buf[i + 3] > 0) {
            semi++;
        }
    }
    CHECK(opaque > 1000 && semi > 50);
    CHECK(sum_r > sum_g && sum_r > sum_b); // ruby icon is red-dominant (confirms R/B order!)

    // Also verify unscaled 512x512 decode and straight (non-premultiplied) alpha on synthetic PNG.
    uint8_t *big = (uint8_t *)malloc(512u * 512u * 4u);
    CHECK(big != NULL);
    CHECK(hex_mac_icon_rgba((const uint8_t *)"ruby", 4, 512, big, 512 * 512 * 4) == 1);
    CHECK(big[3] == 0 && big[(256 * 512 + 256) * 4 + 3] == 255);
    free(big);

    // Check straight alpha across bundled icons (any semi-transparent pixel with channel > alpha).
    int straight_proof = 0;
    const char *slugs[] = { "ruby", "garnet", "capillary", "eclipse", "classic" };
    for (size_t s = 0; s < 5; s++) {
        CHECK(hex_mac_icon_rgba((const uint8_t *)slugs[s], strlen(slugs[s]), 64, buf, 64 * 64 * 4) == 1);
        for (size_t i = 0; i < 64 * 64 * 4; i += 4) {
            uint8_t a = buf[i + 3];
            if (a > 0 && a < 255 && (buf[i] > a || buf[i + 1] > a || buf[i + 2] > a))
                straight_proof++;
        }
    }
    printf("  icon_rgba: 5/5 icons decoded (ruby opaque=%llu semi=%llu, straight_edge_px=%d)\n",
           (unsigned long long)opaque, (unsigned long long)semi, straight_proof);
    free(buf);
}

static bool write_png_bgra(const wchar_t *path, const uint8_t *bgra, UINT w, UINT h) {
    HRESULT co = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    bool uninit = (co == S_OK || co == S_FALSE);
    IWICImagingFactory *fac = NULL;
    IWICStream *stream = NULL;
    IWICBitmapEncoder *enc = NULL;
    IWICBitmapFrameEncode *frame = NULL;
    IPropertyBag2 *props = NULL;
    WICPixelFormatGUID fmt = GUID_WICPixelFormat32bppBGRA;
    bool ok = false;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
                                   &IID_IWICImagingFactory, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateStream(fac, &stream)) &&
        SUCCEEDED(IWICStream_InitializeFromFilename(stream, path, GENERIC_WRITE)) &&
        SUCCEEDED(IWICImagingFactory_CreateEncoder(fac, &GUID_ContainerFormatPng, NULL, &enc)) &&
        SUCCEEDED(IWICBitmapEncoder_Initialize(enc, (IStream *)stream, WICBitmapEncoderNoCache)) &&
        SUCCEEDED(IWICBitmapEncoder_CreateNewFrame(enc, &frame, &props)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Initialize(frame, props)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetSize(frame, w, h)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetPixelFormat(frame, &fmt)) &&
        IsEqualGUID(&fmt, &GUID_WICPixelFormat32bppBGRA) &&
        SUCCEEDED(IWICBitmapFrameEncode_WritePixels(frame, h, w * 4u, w * h * 4u, (BYTE *)bgra)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Commit(frame)) &&
        SUCCEEDED(IWICBitmapEncoder_Commit(enc)))
        ok = true;
    if (props) IPropertyBag2_Release(props);
    if (frame) IWICBitmapFrameEncode_Release(frame);
    if (enc) IWICBitmapEncoder_Release(enc);
    if (stream) IWICStream_Release(stream);
    if (fac) IWICImagingFactory_Release(fac);
    if (uninit) CoUninitialize();
    return ok;
}

static void test_icon_rgba_straight_alpha_exact(void) {
    // Write a 4x4 straight-alpha PNG with R=240, G=40, B=20, A=64 (R >> A) and decode at 4x4 and 2x2.
    wchar_t tmp[MAX_PATH], dir[MAX_PATH], icons[MAX_PATH], file[MAX_PATH];
    CHECK(GetTempPathW(MAX_PATH, tmp) > 0);
    _snwprintf(dir, MAX_PATH - 1, L"%lshx_status_test_%lu", tmp, GetCurrentProcessId());
    _snwprintf(icons, MAX_PATH - 1, L"%ls\\icons", dir);
    _snwprintf(file, MAX_PATH - 1, L"%ls\\alpha.png", icons);
    (void)CreateDirectoryW(dir, NULL);
    (void)CreateDirectoryW(icons, NULL);
    uint8_t src[4 * 4 * 4];
    for (int i = 0; i < 16; i++) {
        src[i * 4 + 0] = 20;  // B
        src[i * 4 + 1] = 40;  // G
        src[i * 4 + 2] = 240; // R
        src[i * 4 + 3] = 64;  // A (straight: R=240 > A=64)
    }
    CHECK(write_png_bgra(file, src, 4, 4));
    wcscpy_s(g_extra_res_dir, MAX_PATH, dir);

    uint8_t out4[4 * 4 * 4] = { 0 }, out2[2 * 2 * 4] = { 0 };
    CHECK(hex_mac_icon_rgba((const uint8_t *)"alpha", 5, 4, out4, sizeof(out4)) == 1);
    CHECK(out4[0] >= 236 && out4[1] >= 36 && out4[1] <= 44 && out4[2] >= 16 && out4[2] <= 24 && out4[3] == 64);
    CHECK(hex_mac_icon_rgba((const uint8_t *)"alpha", 5, 2, out2, sizeof(out2)) == 1);
    CHECK(out2[0] >= 230 && out2[1] >= 34 && out2[1] <= 46 && out2[2] >= 14 && out2[2] <= 26 && out2[3] == 64);

    g_extra_res_dir[0] = L'\0';
    (void)DeleteFileW(file);
    (void)RemoveDirectoryW(icons);
    (void)RemoveDirectoryW(dir);
}

static void test_tsv_menu_parser(void) {
    const wchar_t *spec =
        L"H\tReady & Waiting\r\n"
        L"S\n"
        L"\n"
        L"I\t1\t0\t1\t\t\tStart & Talk\twaveform\n"
        L"I\t5\t1\t1\tV\tos\tPaste Last\n"
        L"I\t3\t0\t0\t,\tc\tSettings\n"
        L"I\t4\t0\t1\tq\tc\tQuit\n"
        L"I\t99\t0\t1\tk\tcos\tAll Mods\n"
        L"I\t0\t0\t1\t\t\tZero Tag\n"
        L"I\t70000\t0\t1\t\t\tBig Tag\n"
        L"I\t4294967295\t0\t1\t\t\tMax U32\n"
        L"I\t21\t0\t1\t\t\tDup A\n"
        L"B\tMic & Audio\tmic\n"
        L"I\t2999\t1\t1\t\t\tDefault\n"
        L"I\t21\t0\t1\t\t\tDup B\n"
        L"E\n"
        L"R\t5000\t5100\t5200\t0\tC:\\shot.png\tA & B.png\t42 KB & PNG\n"
        L"R\t5001\t0\t5201\t1\tC:\\rec.mp4\tClip.mp4\t\n"
        L"I\tbad\n" // malformed: ignored
        L"E\n";     // stray E at root: safe no-op

    HxCmdMap map = { 0 };
    HMENU m = hx_build_menu_tsv(spec, &map);
    CHECK(m != NULL);
    CHECK(GetMenuItemCount(m) == 14);

    wchar_t txt[256];
    // 0: Header
    CHECK(GetMenuStringW(m, 0, txt, 256, MF_BYPOSITION) > 0);
    CHECK(wcscmp(txt, L"Ready && Waiting") == 0);
    CHECK((GetMenuState(m, 0, MF_BYPOSITION) & (MF_DISABLED | MF_GRAYED)) != 0);
    // 1: Separator
    CHECK((GetMenuState(m, 1, MF_BYPOSITION) & MF_SEPARATOR) != 0);
    // 2: & escaping, no shortcut
    (void)GetMenuStringW(m, 2, txt, 256, MF_BYPOSITION);
    CHECK(wcscmp(txt, L"Start && Talk") == 0);
    CHECK(map.tags[GetMenuItemID(m, 2) - 1] == 1);
    // 3: checked + Alt+Shift+V
    (void)GetMenuStringW(m, 3, txt, 256, MF_BYPOSITION);
    CHECK(wcscmp(txt, L"Paste Last\tAlt+Shift+V") == 0);
    CHECK((GetMenuState(m, 3, MF_BYPOSITION) & MF_CHECKED) != 0);
    // 4: disabled + Ctrl+,
    (void)GetMenuStringW(m, 4, txt, 256, MF_BYPOSITION);
    CHECK(wcscmp(txt, L"Settings\tCtrl+,") == 0);
    CHECK((GetMenuState(m, 4, MF_BYPOSITION) & MF_GRAYED) != 0);
    // 5: lowercase q -> Ctrl+Q
    (void)GetMenuStringW(m, 5, txt, 256, MF_BYPOSITION);
    CHECK(wcscmp(txt, L"Quit\tCtrl+Q") == 0);
    // 6: Ctrl+Alt+Shift+K
    (void)GetMenuStringW(m, 6, txt, 256, MF_BYPOSITION);
    CHECK(wcscmp(txt, L"All Mods\tCtrl+Alt+Shift+K") == 0);
    // 7: tag == 0 forced disabled
    CHECK(GetMenuItemID(m, 7) == 0);
    CHECK((GetMenuState(m, 7, MF_BYPOSITION) & MF_GRAYED) != 0);
    // 8 & 9: tags > 0xFFFF mapped through 16-bit cmd_id
    UINT id_big = GetMenuItemID(m, 8), id_u32 = GetMenuItemID(m, 9);
    CHECK(id_big > 0 && id_big <= 0xFFFF && map.tags[id_big - 1] == 70000ULL);
    CHECK(id_u32 > 0 && id_u32 <= 0xFFFF && map.tags[id_u32 - 1] == 4294967295ULL);
    // 10 & 11: duplicate tag 21 and submenu
    UINT id_dupa = GetMenuItemID(m, 10);
    CHECK(map.tags[id_dupa - 1] == 21);
    (void)GetMenuStringW(m, 11, txt, 256, MF_BYPOSITION);
    CHECK(wcscmp(txt, L"Mic && Audio") == 0);
    HMENU sub = GetSubMenu(m, 11);
    CHECK(sub && GetMenuItemCount(sub) == 2);
    CHECK(map.tags[GetMenuItemID(sub, 0) - 1] == 2999);
    CHECK(map.tags[GetMenuItemID(sub, 1) - 1] == 21);
    // 12: R screenshot (Open, Copy, Pin)
    (void)GetMenuStringW(m, 12, txt, 256, MF_BYPOSITION);
    CHECK(wcscmp(txt, L"A && B.png  (42 KB && PNG)") == 0);
    HMENU rs = GetSubMenu(m, 12);
    CHECK(rs && GetMenuItemCount(rs) == 3);
    CHECK(map.tags[GetMenuItemID(rs, 0) - 1] == 5200);
    CHECK(map.tags[GetMenuItemID(rs, 1) - 1] == 5000);
    CHECK(map.tags[GetMenuItemID(rs, 2) - 1] == 5100);
    // 13: R recording (Open, Copy; no Pin; empty meta)
    (void)GetMenuStringW(m, 13, txt, 256, MF_BYPOSITION);
    CHECK(wcscmp(txt, L"Clip.mp4") == 0);
    HMENU rr = GetSubMenu(m, 13);
    CHECK(rr && GetMenuItemCount(rr) == 2);
    CHECK(map.tags[GetMenuItemID(rr, 0) - 1] == 5201);
    CHECK(map.tags[GetMenuItemID(rr, 1) - 1] == 5001);
    DestroyMenu(m);

    // Deep nesting: 12 B's, item inside overflow, 12 E's, then root item.
    wchar_t deep[1024] = { 0 };
    for (int i = 0; i < 12; i++) wcscat_s(deep, 1024, L"B\tLvl\n");
    wcscat_s(deep, 1024, L"I\t77\t0\t1\t\t\tTooDeep\n");
    for (int i = 0; i < 12; i++) wcscat_s(deep, 1024, L"E\n");
    wcscat_s(deep, 1024, L"I\t88\t0\t1\t\t\tBackOnRoot\n");
    HxCmdMap dmap = { 0 };
    HMENU dm = hx_build_menu_tsv(deep, &dmap);
    CHECK(dm && GetMenuItemCount(dm) == 2);
    CHECK(dmap.tags[GetMenuItemID(dm, 1) - 1] == 88);
    int levels = 1;
    for (HMENU cur = GetSubMenu(dm, 0); cur; cur = GetSubMenu(cur, 0)) levels++;
    CHECK(levels == (int)HX_MENU_MAX_DEPTH);
    DestroyMenu(dm);
}

static void register_fake_blood_ui_class(void) {
    WNDCLASSEXW wc = {
        .cbSize = sizeof(wc), .lpfnWndProc = DefWindowProcW,
        .hInstance = GetModuleHandleW(NULL), .lpszClassName = HX_BLOOD_UI_CLASS,
    };
    (void)RegisterClassExW(&wc);
}

static void test_lifecycle_ring_and_app_icon(void) {
    g_test_skip_notify = 1;
    g_light_theme = false;
    g_init_calls = g_wake_calls = g_clear_wake_calls = 0;
    g_noted_hwnd = g_cleared_hwnd = NULL;

    g_test_menu_mode = -1;
    uint64_t h = hex_mac_status_open();
    CHECK(h != 0 && g_init_calls == 1 && g_noted_hwnd != NULL);
    CHECK(g_test_menu_mode == 1);
    HxStatus *st = (HxStatus *)(uintptr_t)h;
    // Must be a top-level window (NOT HWND_MESSAGE) so broadcasts arrive.
    CHECK(GetAncestor(st->hwnd, GA_PARENT) == GetDesktopWindow());
    CHECK(!IsWindowVisible(st->hwnd));

    // HX_WM_WAKE clears wake flag.
    (void)SendMessageW(st->hwnd, HX_WM_WAKE, 0, 0);
    CHECK(g_clear_wake_calls == 1);

    // Theme change + DPI change + TaskbarCreated.
    g_light_theme = true;
    (void)SendMessageW(st->hwnd, WM_SETTINGCHANGE, 0, (LPARAM)L"ImmersiveColorSet");
    CHECK(st->light_theme == true && g_test_menu_mode == 1);
    st->menu_open = true;
    (void)SendMessageW(st->hwnd, WM_SETTINGCHANGE, 0, (LPARAM)L"ImmersiveColorSet");
    CHECK(g_test_menu_mode == 3);
    g_light_theme = false;
    (void)SendMessageW(st->hwnd, WM_SETTINGCHANGE, 0, (LPARAM)L"ImmersiveColorSet");
    CHECK(g_test_menu_mode == 2);
    st->menu_open = false;
    g_light_theme = true;
    (void)SendMessageW(st->hwnd, WM_SETTINGCHANGE, 0, (LPARAM)L"ImmersiveColorSet");
    CHECK(st->light_theme == true && g_test_menu_mode == 1);
    (void)SendMessageW(st->hwnd, WM_DPICHANGED, MAKEWPARAM(192, 192), 0);
    CHECK(st->icon_cx == GetSystemMetricsForDpi(SM_CXSMICON, 192));
    if (st->msg_taskbar_created) (void)SendMessageW(st->hwnd, st->msg_taskbar_created, 0, 0);
    CHECK(st->nid_added == true);

    // Modes 0..6 + title + menu validation.
    for (uint64_t mode = 0; mode <= 6; mode++) CHECK(hex_mac_status_set_mode(h, mode) == 1);
    CHECK(hex_mac_status_set_visible(h, 0) == 0);
    CHECK(hex_mac_status_set_title(h, (const uint8_t *)" 01:23 ", 7) == 1);
    CHECK(wcscmp(st->last_tip, L"Blood Hex - 01:23") == 0);
    const char *menu = "H\tReady\nI\t1\t0\t1\t\t\tGo\n";
    CHECK(hex_mac_status_set_menu(h, (const uint8_t *)menu, strlen(menu)) == 1);
    CHECK(wcscmp(st->last_tip, L"Blood Hex - 01:23\nReady") == 0);
    CHECK(hex_mac_status_set_title(h, NULL, 0) == 1);
    CHECK(wcscmp(st->last_tip, L"Blood Hex\nReady") == 0);
    const uint8_t bad_nul[4] = { 'S', 0, '\n', 0 };
    const uint8_t bad_utf8[3] = { 'H', '\t', 0xFF };
    CHECK(hex_mac_status_set_menu(h, bad_nul, 3) == 0);
    CHECK(hex_mac_status_set_menu(h, bad_utf8, 3) == 0);
    CHECK(hex_mac_status_set_menu(h, (const uint8_t *)"", 0) == 0);

    // 32-slot command ring: capacity, drop-on-full, ignore 0, wrap-around.
    hx_ring_push_cmd(st, 0);
    CHECK(g_wake_calls == 0 && hex_mac_status_poll(h) == 0);
    for (uint64_t i = 1; i <= 32; i++) hx_ring_push_cmd(st, i);
    hx_ring_push_cmd(st, 999); // dropped
    CHECK(g_wake_calls == 32);
    for (uint64_t i = 1; i <= 32; i++) CHECK(hex_mac_status_poll(h) == i);
    CHECK(hex_mac_status_poll(h) == 0);
    for (uint64_t i = 100000; i < 100100; i++) {
        hx_ring_push_cmd(st, i);
        CHECK(hex_mac_status_poll(h) == i);
    }

    // Dynamic app icon on hidden Companion window (PNG fallback via WIC).
    register_fake_blood_ui_class();
    HWND comp = CreateWindowExW(0, HX_BLOOD_UI_CLASS, L"Blood Hex", WS_OVERLAPPEDWINDOW,
                                0, 0, 200, 200, NULL, NULL, GetModuleHandleW(NULL), NULL);
    CHECK(comp != NULL);
    CHECK(hex_mac_status_set_icon(h, (const uint8_t *)"../ruby", 7) == 0);
    CHECK(hex_mac_status_set_icon(h, (const uint8_t *)"ruby", 4) == 1);
    CHECK(SendMessageW(comp, WM_GETICON, ICON_BIG, 0) != 0);
    CHECK(SendMessageW(comp, WM_GETICON, ICON_SMALL, 0) != 0);
    CHECK(hex_mac_status_set_icon(h, (const uint8_t *)"garnet", 6) == 1);
    CHECK(hex_mac_status_set_icon(h, (const uint8_t *)"jay", 3) == 1); // PNG-only WIC fallback

    // Also test windows\<name>.ico path + PKEY_AppUserModel_RelaunchIconResource via PNG-in-ICO.
    wchar_t tmp[MAX_PATH], dir[MAX_PATH], wdir[MAX_PATH], pngp[MAX_PATH], icop[MAX_PATH];
    CHECK(GetTempPathW(MAX_PATH, tmp) > 0);
    _snwprintf(dir, MAX_PATH - 1, L"%lshx_ico_test_%lu", tmp, GetCurrentProcessId());
    _snwprintf(wdir, MAX_PATH - 1, L"%ls\\windows", dir);
    _snwprintf(pngp, MAX_PATH - 1, L"%ls\\t.png", wdir);
    _snwprintf(icop, MAX_PATH - 1, L"%ls\\custom.ico", wdir);
    (void)CreateDirectoryW(dir, NULL); (void)CreateDirectoryW(wdir, NULL);
    uint8_t px16[16 * 16 * 4]; memset(px16, 0x80, sizeof(px16));
    CHECK(write_png_bgra(pngp, px16, 16, 16));
    FILE *fp = _wfopen(pngp, L"rb"), *fi = _wfopen(icop, L"wb");
    CHECK(fp && fi);
    uint8_t pbuf[4096]; size_t pn = fread(pbuf, 1, sizeof(pbuf), fp); fclose(fp);
    uint8_t ihdr[22] = { 0,0, 1,0, 1,0, 16,16, 0,0, 1,0, 32,0,
        (uint8_t)pn, (uint8_t)(pn >> 8), (uint8_t)(pn >> 16), (uint8_t)(pn >> 24), 22,0,0,0 };
    fwrite(ihdr, 1, 22, fi); fwrite(pbuf, 1, pn, fi); fclose(fi);
    wcscpy_s(g_extra_res_dir, MAX_PATH, dir);
    CHECK(hex_mac_status_set_icon(h, (const uint8_t *)"custom", 6) == 1);
    IPropertyStore *ps = NULL;
    CHECK(SUCCEEDED(SHGetPropertyStoreForWindow(comp, &IID_IPropertyStore, (void **)&ps)) && ps);
    PROPVARIANT pv; PropVariantInit(&pv);
    CHECK(SUCCEEDED(IPropertyStore_GetValue(ps, &PKEY_AppUserModel_RelaunchIconResource, &pv)));
    CHECK(pv.vt == VT_LPWSTR && pv.pwszVal && wcscmp(pv.pwszVal, icop) == 0);
    (void)PropVariantClear(&pv); IPropertyStore_Release(ps);
    g_extra_res_dir[0] = L'\0';
    (void)DeleteFileW(icop); (void)DeleteFileW(pngp);
    (void)RemoveDirectoryW(wdir); (void)RemoveDirectoryW(dir);

    HWND saved_hwnd = st->hwnd;
    CHECK(hex_mac_status_close(h) == 1);
    CHECK(g_cleared_hwnd == saved_hwnd);
    CHECK(SendMessageW(comp, WM_GETICON, ICON_BIG, 0) == 0); // detached cleanly before DestroyIcon
    DestroyWindow(comp);

    // Re-entrant close while a tray menu is open defers free(st) until the menu unwinds.
    uint64_t h2 = hex_mac_status_open();
    CHECK(h2 != 0);
    HxStatus *st2 = (HxStatus *)(uintptr_t)h2;
    st2->menu_open = true;
    CHECK(hex_mac_status_close(h2) == 1);
    CHECK(st2->closing && st2->hwnd == NULL && st2->menu_spec == NULL);
    CHECK(hex_mac_status_close(h2) == 0);
    st2->menu_open = false;
    free(st2);
}

static void test_hud_hooks_with_hidden_window(void) {
    register_fake_blood_ui_class();
    HINSTANCE hi = GetModuleHandleW(NULL);

    // 1. Standard (non-DComp) hidden HUD window: LWA_ALPHA + hover subclass.
    HWND hud = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                               HX_BLOOD_UI_CLASS, HX_HUD_TITLE, WS_POPUP,
                               100, 100, 588, 120, NULL, NULL, hi, NULL);
    CHECK(hud != NULL);
    BYTE a = 0;
    CHECK(hex_mac_hud_set_alpha(0.5f) == 1);
    CHECK(GetLayeredWindowAttributes(hud, NULL, &a, NULL) && a == 128);
    CHECK(hex_mac_hud_set_alpha(-1.0f) == 1 && GetLayeredWindowAttributes(hud, NULL, &a, NULL) && a == 0);
    CHECK(hex_mac_hud_set_alpha(5.0f) == 1 && GetLayeredWindowAttributes(hud, NULL, &a, NULL) && a == 255);
    CHECK(hex_mac_hud_set_alpha(NAN) == 1 && GetLayeredWindowAttributes(hud, NULL, &a, NULL) && a == 255);

    float xy[3] = { 0 };
    float sc = hx_hwnd_scale(hud);
    // interactive = 1 (Hover): pill [100, 40, 300, 40], end_width = 34.
    (void)hex_mac_hud_poll_hover(100.0f, 40.0f, 300.0f, 40.0f, 34.0f, 1, xy, 3);
    POINT left = { (LONG)(115.0f * sc), (LONG)(60.0f * sc) };
    POINT mid  = { (LONG)(250.0f * sc), (LONG)(60.0f * sc) };
    POINT right = { (LONG)(385.0f * sc), (LONG)(60.0f * sc) };
    POINT outp = { (LONG)(10.0f * sc), (LONG)(10.0f * sc) };
    ClientToScreen(hud, &left); ClientToScreen(hud, &mid);
    ClientToScreen(hud, &right); ClientToScreen(hud, &outp);
    CHECK(SendMessageW(hud, WM_NCHITTEST, 0, MAKELPARAM(left.x, left.y)) == HTCLIENT);
    CHECK(SendMessageW(hud, WM_NCHITTEST, 0, MAKELPARAM(right.x, right.y)) == HTCLIENT);
    CHECK(SendMessageW(hud, WM_NCHITTEST, 0, MAKELPARAM(mid.x, mid.y)) == HTTRANSPARENT);
    CHECK(SendMessageW(hud, WM_NCHITTEST, 0, MAKELPARAM(outp.x, outp.y)) == HTTRANSPARENT);
    CHECK(SendMessageW(hud, WM_MOUSEACTIVATE, (WPARAM)hud, MAKELPARAM(HTCLIENT, WM_LBUTTONDOWN)) == MA_NOACTIVATE);

    // interactive = 2 (Capture): clears WS_EX_TRANSPARENT and accepts everywhere.
    (void)hex_mac_hud_poll_hover(100.0f, 40.0f, 300.0f, 40.0f, 34.0f, 2, xy, 3);
    CHECK((GetWindowLongPtrW(hud, GWL_EXSTYLE) & WS_EX_TRANSPARENT) == 0);
    CHECK(SendMessageW(hud, WM_NCHITTEST, 0, MAKELPARAM(mid.x, mid.y)) == HTCLIENT);

    // interactive = 0 (Disabled): restores WS_EX_TRANSPARENT and resets out_xy.
    CHECK(hex_mac_hud_poll_hover(100.0f, 40.0f, 300.0f, 40.0f, 34.0f, 0, xy, 3) == 0);
    CHECK((GetWindowLongPtrW(hud, GWL_EXSTYLE) & WS_EX_TRANSPARENT) != 0);
    CHECK(xy[0] == -1.0f && xy[1] == -1.0f && xy[2] == 0.0f);
    CHECK(SendMessageW(hud, WM_NCHITTEST, 0, MAKELPARAM(left.x, left.y)) == HTTRANSPARENT);
    DestroyWindow(hud);
    CHECK(g_hud_subclassed == NULL && g_hud_cached == NULL);

    // 2. DComp-style WS_EX_NOREDIRECTIONBITMAP window: set_alpha returns 0 cleanly.
    HWND dcomp = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                                 HX_BLOOD_UI_CLASS, HX_HUD_TITLE, WS_POPUP,
                                 100, 100, 100, 100, NULL, NULL, hi, NULL);
    CHECK(dcomp != NULL);
    CHECK(hex_mac_hud_set_alpha(0.5f) == 0);
    DestroyWindow(dcomp);
}

static void test_tray_rasterizer(void) {
    const int sizes[4] = { 16, 20, 24, 32 };
    uint8_t dark[7][32 * 32 * 4], light[7][32 * 32 * 4];
    for (int si = 0; si < 4; si++) {
        int s = sizes[si];
        size_t n = (size_t)s * (size_t)s * 4u;
        for (uint64_t m = 0; m <= 6; m++) {
            hx_render_tray_pbgra(m, false, s, s, dark[m]);
            hx_render_tray_pbgra(m, true, s, s, light[m]);
            int nz_d = 0, nz_l = 0;
            for (size_t i = 0; i < n; i += 4) {
                // Valid premultiplied BGRA: every channel <= alpha.
                CHECK(dark[m][i] <= dark[m][i + 3] && dark[m][i + 1] <= dark[m][i + 3] && dark[m][i + 2] <= dark[m][i + 3]);
                CHECK(light[m][i] <= light[m][i + 3] && light[m][i + 1] <= light[m][i + 3] && light[m][i + 2] <= light[m][i + 3]);
                if (dark[m][i + 3] > 0) nz_d++;
                if (light[m][i + 3] > 0) nz_l++;
            }
            CHECK(nz_d > s * 2 && nz_l > s * 2);
            CHECK(dark[m][3] == 0 && light[m][3] == 0); // transparent top-left corner
            CHECK(memcmp(dark[m], light[m], n) != 0);
        }
        CHECK(memcmp(dark[0], dark[2], n) == 0); // 0 and 2 = idle
        CHECK(memcmp(dark[1], dark[4], n) == 0); // 1 and 4 = recording
        CHECK(memcmp(dark[0], dark[1], n) != 0);
        CHECK(memcmp(dark[0], dark[3], n) != 0);
        CHECK(memcmp(dark[0], dark[5], n) != 0);
        CHECK(memcmp(dark[0], dark[6], n) != 0);
        CHECK(memcmp(dark[1], dark[5], n) != 0);
        CHECK(memcmp(dark[3], dark[6], n) != 0);
    }
}

static void blit_zoom_pbgra(uint8_t *dst, int dw, int dx, int dy,
                            const uint8_t *src, int s, int z, uint8_t bg_r, uint8_t bg_g, uint8_t bg_b) {
    for (int y = 0; y < s; y++) {
        for (int x = 0; x < s; x++) {
            const uint8_t *p = src + (y * s + x) * 4;
            unsigned ia = 255u - p[3];
            uint8_t b = (uint8_t)(p[0] + (bg_b * ia + 127u) / 255u);
            uint8_t g = (uint8_t)(p[1] + (bg_g * ia + 127u) / 255u);
            uint8_t r = (uint8_t)(p[2] + (bg_r * ia + 127u) / 255u);
            for (int zy = 0; zy < z; zy++) {
                for (int zx = 0; zx < z; zx++) {
                    uint8_t *q = dst + ((dy + y * z + zy) * dw + (dx + x * z + zx)) * 4;
                    q[0] = b; q[1] = g; q[2] = r; q[3] = 255;
                }
            }
        }
    }
}

static void write_contact_sheet(const char *out_utf8) {
    const int W = 1080, H = 620, col_x0 = 156, col_w = 118;
    BITMAPINFO bmi = { .bmiHeader = {
        .biSize = sizeof(BITMAPINFOHEADER), .biWidth = W, .biHeight = -H,
        .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB,
    } };
    uint8_t *bits = NULL;
    HDC sdc = GetDC(NULL), dc = CreateCompatibleDC(sdc);
    HBITMAP bmp = CreateDIBSection(sdc, &bmi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    ReleaseDC(NULL, sdc);
    CHECK(dc && bmp && bits);
    HGDIOBJ old_bmp = SelectObject(dc, bmp);

    // Top half: dark Windows 11 taskbar (#1C1C1C). Bottom half: light taskbar (#F3F3F3).
    RECT rd = { 0, 0, W, H / 2 }, rl = { 0, H / 2, W, H };
    HBRUSH bd = CreateSolidBrush(RGB(0x1C, 0x1C, 0x1C)), bl = CreateSolidBrush(RGB(0xF3, 0xF3, 0xF3));
    FillRect(dc, &rd, bd); FillRect(dc, &rl, bl);
    DeleteObject(bd); DeleteObject(bl);

    HFONT font = CreateFontW(-13, 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, DEFAULT_CHARSET,
                             0, 0, CLEARTYPE_QUALITY, 0, L"Segoe UI");
    HGDIOBJ old_font = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT);

    static const wchar_t *const mlabels[7] = {
        L"0: idle", L"1: listen", L"2: proc", L"3: error", L"4: meeting", L"5: call", L"6: scr-rec"
    };
    static const int row_sizes[4] = { 16, 20, 24, 32 };
    uint8_t icon_buf[32 * 32 * 4];

    for (int th = 0; th < 2; th++) {
        bool light = (th == 1);
        int y0 = th * (H / 2);
        uint8_t bg = light ? 0xF3 : 0x1C;
        SetTextColor(dc, light ? RGB(0x22, 0x22, 0x22) : RGB(0xE8, 0xE8, 0xE8));
        const wchar_t *hdr = light ? L"Light taskbar (#F3F3F3)" : L"Dark taskbar (#1C1C1C)";
        TextOutW(dc, 16, y0 + 12, hdr, (int)wcslen(hdr));
        TextOutW(dc, 16, y0 + 54, L"1:1 DrawIconEx", 14);
        TextOutW(dc, 16, y0 + 72, L"16 / 20 / 24 / 32", 17);
        TextOutW(dc, 16, y0 + 132, L"16px @ 4x zoom", 14);
        TextOutW(dc, 16, y0 + 228, L"32px @ 2x zoom", 14);

        for (int m = 0; m < 7; m++) {
            int cx = col_x0 + m * col_w;
            TextOutW(dc, cx, y0 + 30, mlabels[m], (int)wcslen(mlabels[m]));
            // 1:1 native HICON rendered via real USER32 DrawIconEx.
            int ox = cx;
            for (int si = 0; si < 4; si++) {
                int s = row_sizes[si];
                HICON ic = hx_build_tray_icon((uint64_t)m, light, s, s);
                CHECK(ic != NULL);
                (void)DrawIconEx(dc, ox, y0 + 56 + (32 - s) / 2, ic, s, s, 0, NULL, DI_NORMAL);
                DestroyIcon(ic);
                ox += s + 3;
            }
            GdiFlush();
            hx_render_tray_pbgra((uint64_t)m, light, 16, 16, icon_buf);
            blit_zoom_pbgra(bits, W, cx + 10, y0 + 110, icon_buf, 16, 4, bg, bg, bg);
            hx_render_tray_pbgra((uint64_t)m, light, 32, 32, icon_buf);
            blit_zoom_pbgra(bits, W, cx + 10, y0 + 204, icon_buf, 32, 2, bg, bg, bg);
        }
    }
    // Also show real WIC-decoded 64x64 ruby.png (hex_mac_icon_rgba) in the rightmost column.
    uint8_t ruby[64 * 64 * 4] = { 0 };
    if (hex_mac_icon_rgba((const uint8_t *)"ruby", 4, 64, ruby, sizeof(ruby)) == 1) {
        uint8_t rp[64 * 64 * 4];
        for (int i = 0; i < 64 * 64 * 4; i += 4) {
            unsigned a = ruby[i + 3];
            rp[i] = (uint8_t)((ruby[i + 2] * a + 127u) / 255u);
            rp[i + 1] = (uint8_t)((ruby[i + 1] * a + 127u) / 255u);
            rp[i + 2] = (uint8_t)((ruby[i] * a + 127u) / 255u);
            rp[i + 3] = (uint8_t)a;
        }
        int rx = col_x0 + 7 * col_w + 6;
        for (int th = 0; th < 2; th++) {
            uint8_t bg = th ? 0xF3 : 0x1C;
            SetTextColor(dc, th ? RGB(0x22, 0x22, 0x22) : RGB(0xE8, 0xE8, 0xE8));
            TextOutW(dc, rx, th * (H / 2) + 30, L"WIC 64px", 8);
            GdiFlush();
            blit_zoom_pbgra(bits, W, rx, th * (H / 2) + 110, rp, 64, 1, bg, bg, bg);
        }
    }
    GdiFlush();
    SelectObject(dc, old_font); DeleteObject(font);
    SelectObject(dc, old_bmp);
    // GDI text/fill leaves alpha=0; force opaque alpha before 32bppBGRA PNG encode.
    for (int i = 3; i < W * H * 4; i += 4) bits[i] = 255;

    wchar_t *wpath = hx_utf8_to_wide((const uint8_t *)out_utf8, strlen(out_utf8));
    CHECK(wpath && write_png_bgra(wpath, bits, (UINT)W, (UINT)H));
    printf("  wrote contact sheet: %s\n", out_utf8);
    free(wpath);
    DeleteObject(bmp);
    DeleteDC(dc);
}

static bool make_test_lnk(const wchar_t *lnk, const wchar_t *target, const wchar_t *ico, int idx) {
    IShellLinkW *sl = NULL; IPersistFile *pf = NULL; bool ok = false;
    if (SUCCEEDED(CoCreateInstance(&kHxSc_CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER,
                                   &kHxSc_IID_IShellLinkW, (void **)&sl)) && sl) {
        if (SUCCEEDED(sl->lpVtbl->SetPath(sl, target)) &&
            (!ico || SUCCEEDED(sl->lpVtbl->SetIconLocation(sl, ico, idx))) &&
            SUCCEEDED(sl->lpVtbl->QueryInterface(sl, &kHxSc_IID_IPersistFile, (void **)&pf)) && pf) {
            ok = SUCCEEDED(pf->lpVtbl->Save(pf, lnk, TRUE));
            pf->lpVtbl->Release(pf);
        }
        sl->lpVtbl->Release(sl);
    }
    return ok;
}

static bool read_test_lnk_icon(const wchar_t *lnk, wchar_t out[MAX_PATH], int *idx) {
    IShellLinkW *sl = NULL; IPersistFile *pf = NULL; bool ok = false;
    out[0] = L'\0'; *idx = -1;
    if (SUCCEEDED(CoCreateInstance(&kHxSc_CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER,
                                   &kHxSc_IID_IShellLinkW, (void **)&sl)) && sl) {
        if (SUCCEEDED(sl->lpVtbl->QueryInterface(sl, &kHxSc_IID_IPersistFile, (void **)&pf)) && pf) {
            ok = SUCCEEDED(pf->lpVtbl->Load(pf, lnk, STGM_READ)) &&
                 SUCCEEDED(sl->lpVtbl->GetIconLocation(sl, out, MAX_PATH, idx));
            pf->lpVtbl->Release(pf);
        }
        sl->lpVtbl->Release(sl);
    }
    return ok;
}

static void test_pinned_shortcut_icon_sync(void) {
    HRESULT co = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    bool uninit = (co == S_OK || co == S_FALSE);
    CHECK(SUCCEEDED(co) || co == RPC_E_CHANGED_MODE);
    wchar_t tmp[MAX_PATH], root[MAX_PATH], sub[MAX_PATH], idir[MAX_PATH], odir[MAX_PATH];
    wchar_t self_raw[MAX_PATH], self_exe[MAX_PATH], other_exe[MAX_PATH];
    wchar_t ico_a[MAX_PATH], ico_b[MAX_PATH], ico_user[MAX_PATH];
    wchar_t l_pin[MAX_PATH], l_sub[MAX_PATH], l_user[MAX_PATH], l_other[MAX_PATH], got[MAX_PATH];
    CHECK(GetTempPathW(MAX_PATH, tmp) > 0 && GetModuleFileNameW(NULL, self_raw, MAX_PATH) > 0);
    CHECK(hx_sc_norm_path(self_raw, self_exe));
    _snwprintf(root, MAX_PATH - 1, L"%lshx_lnk_test_%lu", tmp, GetCurrentProcessId());
    CHECK(hx_sc_join(root, L"sub", sub) && hx_sc_join(root, L"windows", idir) && hx_sc_join(root, L"ext", odir));
    CHECK(hx_sc_join(idir, L"eclipse.ico", ico_a) && hx_sc_join(idir, L"garnet.ico", ico_b));
    CHECK(hx_sc_join(odir, L"mine.ico", ico_user) && hx_sc_join(odir, L"other.exe", other_exe));
    CHECK(hx_sc_join(root, L"pin.lnk", l_pin) && hx_sc_join(sub, L"menu.lnk", l_sub));
    CHECK(hx_sc_join(root, L"custom.lnk", l_user) && hx_sc_join(root, L"other.lnk", l_other));
    (void)CreateDirectoryW(root, NULL); (void)CreateDirectoryW(sub, NULL);
    (void)CreateDirectoryW(idir, NULL); (void)CreateDirectoryW(odir, NULL);
    FILE *fo = _wfopen(other_exe, L"wb"); CHECK(fo != NULL); fclose(fo);
    CHECK(make_test_lnk(l_pin, self_exe, NULL, 0));
    CHECK(make_test_lnk(l_sub, self_exe, self_exe, 0));
    CHECK(make_test_lnk(l_user, self_exe, ico_user, 0));
    CHECK(make_test_lnk(l_other, other_exe, NULL, 0));

    wchar_t idir_full[MAX_PATH], ico_a_full[MAX_PATH], ico_b_full[MAX_PATH];
    CHECK(hx_sc_norm_path(idir, idir_full) && hx_sc_norm_path(ico_a, ico_a_full) && hx_sc_norm_path(ico_b, ico_b_full));
    g_test_shortcut_notifies = 0;
    unsigned sc = 0u; int idx = -1;
    // depth 0 updates only the top-level managed shortcut, leaving sub/custom/other alone.
    CHECK(hx_sc_sync_dir(root, self_exe, ico_a_full, idir_full, false, 0u, &sc) == 1u);
    CHECK(g_test_shortcut_notifies == 1);
    CHECK(read_test_lnk_icon(l_pin, got, &idx) && _wcsicmp(got, ico_a_full) == 0 && idx == 0);
    CHECK(read_test_lnk_icon(l_user, got, &idx) && _wcsicmp(got, ico_user) == 0 && idx == 0);
    CHECK(read_test_lnk_icon(l_other, got, &idx) && got[0] == L'\0');
    // Re-running with the same icon is a no-op; depth 1 picks up the nested shortcut.
    sc = 0u; CHECK(hx_sc_sync_dir(root, self_exe, ico_a_full, idir_full, false, 0u, &sc) == 0u);
    sc = 0u; CHECK(hx_sc_sync_dir(root, self_exe, ico_a_full, idir_full, false, 1u, &sc) == 1u);
    CHECK(read_test_lnk_icon(l_sub, got, &idx) && _wcsicmp(got, ico_a_full) == 0 && idx == 0);
    // Switching between bundled icons updates both; switching back to default clears them.
    sc = 0u; CHECK(hx_sc_sync_dir(root, self_exe, ico_b_full, idir_full, false, 1u, &sc) == 2u);
    CHECK(read_test_lnk_icon(l_pin, got, &idx) && _wcsicmp(got, ico_b_full) == 0 && idx == 0);
    wcscpy_s(g_test_shortcut_dir, MAX_PATH, root);
    g_test_shortcut_assoc_notifies = 0;
    hx_sync_pinned_shortcut_icons(ico_a_full, true);
    CHECK(g_test_shortcut_assoc_notifies == 1);
    CHECK(read_test_lnk_icon(l_pin, got, &idx) && got[0] == L'\0' && idx == 0);
    CHECK(read_test_lnk_icon(l_sub, got, &idx) && got[0] == L'\0' && idx == 0);
    int prev_n = g_test_shortcut_notifies;
    hx_sync_pinned_shortcut_icons(ico_a_full, true);
    CHECK(g_test_shortcut_notifies == prev_n && g_test_shortcut_assoc_notifies == 1);
    g_test_shortcut_dir[0] = L'\0';
    (void)DeleteFileW(l_pin); (void)DeleteFileW(l_sub); (void)DeleteFileW(l_user);
    (void)DeleteFileW(l_other); (void)DeleteFileW(other_exe);
    (void)RemoveDirectoryW(sub); (void)RemoveDirectoryW(idir);
    (void)RemoveDirectoryW(odir); (void)RemoveDirectoryW(root);
    if (uninit) CoUninitialize();
}
int main(int argc, char **argv) {
    test_null_and_glass_safety();
    test_icon_rgba();
    test_icon_rgba_straight_alpha_exact();
    test_tsv_menu_parser();
    test_lifecycle_ring_and_app_icon();
    test_pinned_shortcut_icon_sync();
    test_hud_hooks_with_hidden_window();
    test_tray_rasterizer();
    if (argc == 3 && strcmp(argv[1], "--sheet") == 0) write_contact_sheet(argv[2]);
    printf("test_status_win: PASS (%d checks)\n", g_checks);
    return 0;
}
