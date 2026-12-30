// Windows 11 system tray, WIC icon loader, dynamic app icon, and HUD hooks (ABI rows 76..88).
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include "win_util.h"
#include <windowsx.h>
#include <shellapi.h>
#include <commctrl.h>
#include <objbase.h>
#include <wincodec.h>
#include <propsys.h>
#include <propkey.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include "status_shortcut_win.h"

#define HX_TRAY_CLASS      L"BloodHexStatusTrayClass"
#define HX_HUD_TITLE       L"Blood Hex HUD"
#define HX_WM_TRAY         (WM_APP + 42)
#define HX_RING_CAP        32u
#define HX_MENU_MAX_DEPTH  8u
#define HX_CMD_MAP_MAX     1024u
#define HX_HUD_SUBCLASS_ID ((UINT_PTR)0x48584455u)

static const wchar_t k_default_menu_tsv[] =
    L"I\t5\t0\t1\tv\tos\tPaste Last\nS\n"
    L"I\t3\t0\t1\t,\tc\tSettings\u2026\n"
    L"I\t4\t0\t1\tq\tc\tQuit Blood Hex\n";

typedef struct { uint64_t tags[HX_CMD_MAP_MAX]; size_t count; } HxCmdMap;
typedef struct { float hx, hy, hw, hh, end_w; uint64_t interactive; } HxHudHit;
typedef struct {
    HWND     hwnd, app_icon_hwnd, titlebar_hwnd;
    UINT     msg_taskbar_created;
    bool     nid_added, menu_open, closing, light_theme;
    uint64_t mode, ring[HX_RING_CAP];
    int      icon_cx, icon_cy;
    uint32_t ring_w, ring_r;
    HICON    tray_icon, app_icon[2]; // [0] = ICON_BIG, [1] = ICON_SMALL
    char     app_icon_slug[33];
    wchar_t  app_ico_path[MAX_PATH], last_title[128], status_hdr[128], last_tip[128], *menu_spec;
    SRWLOCK  menu_lock, ring_lock;
} HxStatus;

static SRWLOCK  g_hud_lock = SRWLOCK_INIT;
static HxHudHit g_hud_hit = { 0 };
static HWND     g_hud_cached = NULL, g_hud_subclassed = NULL;
static INIT_ONCE g_ux_once = INIT_ONCE_STATIC_INIT;
static int  (WINAPI *g_set_app_mode)(int) = NULL;
static void (WINAPI *g_flush_menus)(void) = NULL;
#ifdef HEX_WIN_STATUS_TEST
static int g_test_skip_notify = 0;
static int g_test_menu_mode = -1;
#endif

static BOOL CALLBACK hx_init_uxtheme(PINIT_ONCE o, PVOID p, PVOID *c) {
    (void)o; (void)p; (void)c;
    HMODULE m = LoadLibraryExW(L"uxtheme.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (m) {
        FARPROC p135 = GetProcAddress(m, MAKEINTRESOURCEA(135)); // SetPreferredAppMode
        FARPROC p136 = GetProcAddress(m, MAKEINTRESOURCEA(136)); // FlushMenuThemes
        if (p135) memcpy(&g_set_app_mode, &p135, sizeof(g_set_app_mode));
        if (p136) memcpy(&g_flush_menus, &p136, sizeof(g_flush_menus));
    }
    return TRUE;
}

// 1 = AllowDark, 2 = ForceDark, 3 = ForceLight.
static void hx_set_menu_mode(int mode) {
#ifdef HEX_WIN_STATUS_TEST
    g_test_menu_mode = mode;
#endif
    (void)InitOnceExecuteOnce(&g_ux_once, hx_init_uxtheme, NULL, NULL);
    if (g_set_app_mode) (void)g_set_app_mode(mode);
    if (g_flush_menus) g_flush_menus();
}

static int hx_clamp_i(int v, int lo, int hi) { return v < lo ? lo : (v > hi ? hi : v); }

static size_t hx_wpush(wchar_t *d, size_t cap, size_t pos, const wchar_t *s, size_t n, bool esc) {
    if (!cap) return 0;
    for (size_t i = 0; i < n && pos + 1u < cap; i++) {
        if (esc && s[i] == L'&') { if (pos + 2u >= cap) break; d[pos++] = L'&'; }
        d[pos++] = s[i];
    }
    if (pos && d[pos - 1u] >= 0xD800 && d[pos - 1u] <= 0xDBFF) pos--;
    d[pos] = L'\0';
    return pos;
}

// ---- Strict [a-z]{1,32} slug validation & WIC straight-RGBA8 decoder ----
static bool hx_valid_slug(const uint8_t *name, uint64_t len, wchar_t out[33]) {
    if (!name || !len || len > 32u) return false;
    for (uint64_t i = 0; i < len; i++) {
        if (name[i] < 'a' || name[i] > 'z') return false;
        out[i] = (wchar_t)name[i];
    }
    out[len] = L'\0';
    return true;
}

static bool hx_find_icon(const wchar_t *dir, const wchar_t *slug, const wchar_t *ext, wchar_t out[MAX_PATH]) {
    wchar_t rel[64];
    size_t p = hx_wpush(rel, 64, 0, dir, wcslen(dir), false);
    p = hx_wpush(rel, 64, p, slug, wcslen(slug), false);
    (void)hx_wpush(rel, 64, p, ext, wcslen(ext), false);
    return hx_win_find_resource(rel, out, MAX_PATH);
}

static bool hx_wic_conv(IWICImagingFactory *f, IWICBitmapSource *s, REFWICPixelFormatGUID fmt, IWICFormatConverter **o) {
    return SUCCEEDED(IWICImagingFactory_CreateFormatConverter(f, o)) &&
           SUCCEEDED(IWICFormatConverter_Initialize(*o, s, fmt, WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom));
}

static bool hx_wic_decode_rgba(const wchar_t *path, UINT side, uint8_t *out) {
    HRESULT co = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    bool uninit = (co == S_OK || co == S_FALSE), ok = false;
    if (FAILED(co) && co != RPC_E_CHANGED_MODE) return false;
    IWICImagingFactory *fac = NULL; IWICBitmapDecoder *dec = NULL; IWICBitmapFrameDecode *fr = NULL;
    IWICFormatConverter *pre = NULL, *conv = NULL; IWICBitmapScaler *sc = NULL;
    UINT sw = 0, sh = 0, stride = side * 4u;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateDecoderFromFilename(fac, path, NULL, GENERIC_READ, WICDecodeMetadataCacheOnDemand, &dec)) &&
        SUCCEEDED(IWICBitmapDecoder_GetFrame(dec, 0, &fr)) &&
        SUCCEEDED(IWICBitmapFrameDecode_GetSize(fr, &sw, &sh)) && sw && sh) {
        IWICBitmapSource *src = (IWICBitmapSource *)fr;
        if (sw != side || sh != side) { // Premultiply before scaling to prevent alpha=0 RGB fringes.
            WICBitmapInterpolationMode im = (side < sw || side < sh)
                ? WICBitmapInterpolationModeFant : WICBitmapInterpolationModeHighQualityCubic;
            src = (hx_wic_conv(fac, src, &GUID_WICPixelFormat32bppPBGRA, &pre) &&
                   SUCCEEDED(IWICImagingFactory_CreateBitmapScaler(fac, &sc)) &&
                   SUCCEEDED(IWICBitmapScaler_Initialize(sc, (IWICBitmapSource *)pre, side, side, im)))
                ? (IWICBitmapSource *)sc : NULL;
        }
        ok = src && hx_wic_conv(fac, src, &GUID_WICPixelFormat32bppRGBA, &conv) &&
             SUCCEEDED(IWICFormatConverter_CopyPixels(conv, NULL, stride, stride * side, out));
    }
    IUnknown *rel[6] = { (IUnknown *)conv, (IUnknown *)sc, (IUnknown *)pre, (IUnknown *)fr, (IUnknown *)dec, (IUnknown *)fac };
    for (int i = 0; i < 6; i++) if (rel[i]) IUnknown_Release(rel[i]);
    if (uninit) CoUninitialize();
    return ok;
}

static HICON hx_icon_from_pbgra(const uint8_t *pbgra, int cx, int cy) {
    BITMAPINFO bmi = { .bmiHeader = { sizeof(BITMAPINFOHEADER), cx, -cy, 1, 32, BI_RGB, 0, 0, 0, 0, 0 } };
    void *bits = NULL;
    HDC hdc = GetDC(NULL);
    HBITMAP color = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &bits, NULL, 0);
    if (hdc) ReleaseDC(NULL, hdc);
    if (!color || !bits) { if (color) DeleteObject(color); return NULL; }
    memcpy(bits, pbgra, (size_t)cx * (size_t)cy * 4u);
    uint8_t *mb = (uint8_t *)calloc((size_t)(((cx + 15) / 16) * 2) * (size_t)cy, 1);
    HBITMAP mask = mb ? CreateBitmap(cx, cy, 1, 1, mb) : NULL;
    free(mb);
    ICONINFO ii = { .fIcon = TRUE, .hbmMask = mask, .hbmColor = color };
    HICON icon = mask ? CreateIconIndirect(&ii) : NULL;
    if (mask) DeleteObject(mask);
    DeleteObject(color);
    return icon;
}

static HICON hx_icon_from_png(const wchar_t *path, int side) {
    size_t n = (size_t)side * (size_t)side * 4u;
    uint8_t *buf = (uint8_t *)malloc(n);
    HICON icon = NULL;
    if (buf && hx_wic_decode_rgba(path, (UINT)side, buf)) {
        for (size_t i = 0; i < n; i += 4u) {
            unsigned r = buf[i], g = buf[i + 1], b = buf[i + 2], a = buf[i + 3];
            buf[i] = (uint8_t)((b * a + 127u) / 255u);
            buf[i + 1] = (uint8_t)((g * a + 127u) / 255u);
            buf[i + 2] = (uint8_t)((r * a + 127u) / 255u);
        }
        icon = hx_icon_from_pbgra(buf, side, side);
    }
    free(buf);
    return icon;
}

// ---- Procedural 4x4-supersampled Hex tray icon rasterizer (modes 0..6) ----
static float hx_sd_hex(float x, float y, float r, float cr) {
    const float kx = -0.866025404f, ky = 0.5f, kz = 0.577350269f, ri = r - cr;
    float px = fabsf(y), py = fabsf(x), d = 2.0f * fminf(kx * px + ky * py, 0.0f);
    px -= d * kx; py -= d * ky;
    px -= fmaxf(-kz * ri, fminf(kz * ri, px)); py -= ri;
    return sqrtf(px * px + py * py) * (py < 0.0f ? -1.0f : 1.0f) - cr;
}

static bool hx_hex_ring(float u, float v, float ro, float co, float ri, float ci) {
    return hx_sd_hex(u, v, ro, co) <= 0.0f && hx_sd_hex(u, v, ri, ci) >= 0.0f;
}

static void hx_render_tray_pbgra(uint64_t mode, bool light, int cx, int cy, uint8_t *out) {
    const float iv = light ? 26.0f : 255.0f, ink[3] = { iv, iv, iv };
    const float red[3] = { light ? 209.0f : 255.0f, light ? 42.0f : 69.0f, light ? 36.0f : 58.0f };
    const float acc[3] = { light ? 0.0f : 76.0f, light ? 103.0f : 194.0f, light ? 192.0f : 255.0f };
    const float half = 0.5f * (float)(cx < cy ? cx : cy), mx = 0.5f * (float)cx, my = 0.5f * (float)cy;
    const bool compact = (cx < 22 || cy < 22), rec = (mode == 1u || mode == 4u), call = (mode == 5u);
    for (int y = 0; y < cy; y++) {
        for (int x = 0; x < cx; x++) {
            float sr = 0, sg = 0, sb = 0, sa = 0;
            for (int s = 0; s < 16; s++) {
                float u = ((float)x + ((float)(s & 3) + 0.5f) * 0.25f - mx) / half;
                float v = ((float)y + ((float)(s >> 2) + 0.5f) * 0.25f - my) / half;
                const float *c = NULL;
                if (mode == 3u) {
                    float dv = v - 0.36f;
                    if (hx_hex_ring(u, v, 0.79f, 0.09f, 0.60f, 0.05f) ||
                        (v >= -0.44f && v <= 0.14f && fabsf(u) <= 0.105f) || u * u + dv * dv <= 0.013225f) c = red;
                } else {
                    float du = u - 0.49f, dv = v - 0.49f, d2 = du * du + dv * dv;
                    if ((rec || call) && d2 <= 0.1849f) { // 0.43^2 cutout, 0.29^2 badge, 0.11^2 ring hole
                        if (d2 <= 0.0841f && (rec || d2 >= 0.0121f)) c = rec ? red : acc;
                    } else if (compact
                        ? (hx_hex_ring(u, v, 0.78f, 0.09f, 0.56f, 0.05f) || hx_sd_hex(u, v, 0.31f, 0.04f) <= 0.0f)
                        : (hx_hex_ring(u, v, 0.79f, 0.08f, 0.65f, 0.05f) ||
                           hx_hex_ring(u, v, 0.51f, 0.05f, 0.37f, 0.03f) || hx_sd_hex(u, v, 0.23f, 0.03f) <= 0.0f)) {
                        c = (mode == 6u) ? red : ink;
                    }
                }
                if (c) { sr += c[0]; sg += c[1]; sb += c[2]; sa += 255.0f; }
            }
            uint8_t *p = out + ((size_t)y * (size_t)cx + (size_t)x) * 4u;
            p[0] = (uint8_t)(sb * 0.0625f + 0.5f); p[1] = (uint8_t)(sg * 0.0625f + 0.5f);
            p[2] = (uint8_t)(sr * 0.0625f + 0.5f); p[3] = (uint8_t)(sa * 0.0625f + 0.5f);
        }
    }
}

static HICON hx_build_tray_icon(uint64_t mode, bool light, int cx, int cy) {
    uint8_t *buf = (uint8_t *)malloc((size_t)cx * (size_t)cy * 4u);
    if (!buf) return NULL;
    hx_render_tray_pbgra(mode, light, cx, cy, buf);
    HICON icon = hx_icon_from_pbgra(buf, cx, cy);
    free(buf);
    return icon;
}

// ---- 16-bit cmd_id <-> uint64_t tag map & TSV popup menu builder ----
static UINT hx_cmd_add(HxCmdMap *m, uint64_t tag) {
    if (!m || !tag || m->count >= HX_CMD_MAP_MAX) return 0;
    m->tags[m->count++] = tag;
    return (UINT)m->count;
}

static uint64_t hx_parse_u64(const wchar_t *s, size_t len) {
    uint64_t v = 0;
    for (size_t i = 0; i < len; i++) {
        if (s[i] < L'0' || s[i] > L'9') return 0;
        uint64_t d = (uint64_t)(s[i] - L'0');
        if (v > (UINT64_MAX - d) / 10u) return 0;
        v = v * 10u + d;
    }
    return len ? v : 0;
}

static void hx_fmt_label(wchar_t *d, size_t cap, const wchar_t *t, size_t tl,
                         const wchar_t *k, size_t kl, const wchar_t *m, size_t ml) {
    size_t p = hx_wpush(d, cap, 0, t, tl, true);
    if (!kl) return;
    p = hx_wpush(d, cap, p, L"\t", 1, false);
    if (wmemchr(m, L'c', ml)) p = hx_wpush(d, cap, p, L"Ctrl+", 5, false);
    if (wmemchr(m, L'o', ml)) p = hx_wpush(d, cap, p, L"Alt+", 4, false);
    if (wmemchr(m, L's', ml)) p = hx_wpush(d, cap, p, L"Shift+", 6, false);
    wchar_t up = (kl == 1 && k[0] >= L'a' && k[0] <= L'z') ? (wchar_t)(k[0] - 32) : 0;
    (void)hx_wpush(d, cap, p, up ? &up : k, up ? 1u : kl, !up);
}

static void hx_add_recent(HMENU cur, HxCmdMap *map, const wchar_t *col[], const size_t cl[]) {
    bool is_rec = (cl[4] == 1 && col[4][0] == L'1');
    const wchar_t *t = cl[6] ? col[6] : (is_rec ? L"Recording" : L"Screenshot");
    wchar_t lbl[512];
    size_t p = hx_wpush(lbl, 512, 0, t, cl[6] ? cl[6] : wcslen(t), true);
    if (cl[7]) {
        p = hx_wpush(lbl, 512, p, L"  (", 3, false);
        p = hx_wpush(lbl, 512, p, col[7], cl[7], true);
        (void)hx_wpush(lbl, 512, p, L")", 1, false);
    }
    HMENU sub = CreatePopupMenu();
    if (!sub) return;
    static const wchar_t *const names[3] = { L"Open", L"Copy", L"Pin" };
    UINT ids[3] = { hx_cmd_add(map, hx_parse_u64(col[3], cl[3])),
                    hx_cmd_add(map, hx_parse_u64(col[1], cl[1])),
                    is_rec ? 0u : hx_cmd_add(map, hx_parse_u64(col[2], cl[2])) };
    int added = 0;
    for (int i = 0; i < 3; i++) if (ids[i] && AppendMenuW(sub, MF_STRING, ids[i], names[i])) added++;
    if (added && AppendMenuW(cur, MF_POPUP | MF_STRING, (UINT_PTR)sub, lbl)) return;
    DestroyMenu(sub);
    if (!added) (void)AppendMenuW(cur, MF_STRING | MF_DISABLED | MF_GRAYED, 0, lbl);
}

static HMENU hx_build_menu_tsv(const wchar_t *spec, HxCmdMap *map) {
    HMENU root = CreatePopupMenu(), stack[HX_MENU_MAX_DEPTH] = { root };
    if (!root || !spec) return root;
    size_t depth = 0, overflow = 0;
    for (const wchar_t *p = spec; *p; ) {
        const wchar_t *nl = wcschr(p, L'\n'), *col[10];
        size_t llen = nl ? (size_t)(nl - p) : wcslen(p), cl[10], nc = 0, i = 0;
        const wchar_t *next = nl ? nl + 1 : p + llen;
        if (llen && p[llen - 1u] == L'\r') llen--;
        while (llen && nc < 10) {
            const wchar_t *tab = wmemchr(p + i, L'\t', llen - i);
            size_t end = tab ? (size_t)(tab - p) : llen;
            col[nc] = p + i; cl[nc++] = end - i;
            if (!tab) break;
            if ((i = end + 1u) == llen && nc < 10) { col[nc] = p + i; cl[nc++] = 0; break; }
        }
        p = next;
        if (!nc || cl[0] != 1) continue;
        wchar_t kind = col[0][0], lbl[512];
        if (kind == L'E') { if (overflow) overflow--; else if (depth) depth--; }
        else if (kind == L'B' && nc >= 2) {
            HMENU sub = (!overflow && depth + 1u < HX_MENU_MAX_DEPTH) ? CreatePopupMenu() : NULL;
            if (sub) (void)hx_wpush(lbl, 512, 0, col[1], cl[1], true);
            if (sub && AppendMenuW(stack[depth], MF_POPUP | MF_STRING, (UINT_PTR)sub, lbl)) stack[++depth] = sub;
            else { if (sub) DestroyMenu(sub); overflow++; }
        } else if (overflow) { continue; }
        else if (kind == L'S') { (void)AppendMenuW(stack[depth], MF_SEPARATOR, 0, NULL); }
        else if (kind == L'H' && nc >= 2) {
            (void)hx_wpush(lbl, 512, 0, col[1], cl[1], true);
            (void)AppendMenuW(stack[depth], MF_STRING | MF_DISABLED | MF_GRAYED, 0, lbl);
        } else if (kind == L'I' && nc >= 7) {
            bool chk = (cl[2] == 1 && col[2][0] == L'1'), en = (cl[3] == 1 && col[3][0] == L'1');
            UINT id = en ? hx_cmd_add(map, hx_parse_u64(col[1], cl[1])) : 0u;
            UINT fl = MF_STRING | (chk ? MF_CHECKED : 0u) | (id ? MF_ENABLED : (MF_DISABLED | MF_GRAYED));
            hx_fmt_label(lbl, 512, col[6], cl[6], col[4], cl[4], col[5], cl[5]);
            (void)AppendMenuW(stack[depth], fl, id, lbl);
        } else if (kind == L'R' && nc >= 8) { hx_add_recent(stack[depth], map, col, cl); }
    }
    return root;
}

// ---- Tray tooltip, DPI, Shell_NotifyIconW, and WndProc ----
static void hx_extract_header(const wchar_t *spec, wchar_t dst[128]) {
    dst[0] = L'\0';
    for (const wchar_t *p = spec; p && *p; ) {
        const wchar_t *nl = wcschr(p, L'\n');
        size_t len = nl ? (size_t)(nl - p) : wcslen(p), raw = len;
        if (len && p[len - 1u] == L'\r') len--;
        if (len >= 2 && p[0] == L'H' && p[1] == L'\t') {
            const wchar_t *tab = wmemchr(p + 2, L'\t', len - 2u);
            (void)hx_wpush(dst, 128, 0, p + 2, tab ? (size_t)(tab - p - 2) : len - 2u, false);
            return;
        }
        p = nl ? nl + 1 : p + raw;
    }
}

static void hx_format_tip(const HxStatus *st, wchar_t out[128]) {
    const wchar_t *t = st->last_title;
    while (*t == L' ' || *t == L'\t') t++;
    size_t tl = wcslen(t);
    while (tl && (t[tl - 1u] == L' ' || t[tl - 1u] == L'\t')) tl--;
    size_t p = hx_wpush(out, 128, 0, L"Blood Hex", 9, false);
    if (tl) p = hx_wpush(out, 128, hx_wpush(out, 128, p, L" - ", 3, false), t, tl, false);
    if (st->status_hdr[0])
        (void)hx_wpush(out, 128, hx_wpush(out, 128, p, L"\n", 1, false), st->status_hdr, wcslen(st->status_hdr), false);
}

static BOOL hx_tray_notify(HxStatus *st, DWORD op, UINT flags, UINT ver) {
    NOTIFYICONDATAW nid = { .cbSize = sizeof(nid), .hWnd = st->hwnd, .uID = 1u, .uFlags = flags,
                            .uCallbackMessage = HX_WM_TRAY, .hIcon = st->tray_icon };
    nid.uVersion = ver;
    if (flags & NIF_TIP) wcscpy_s(nid.szTip, 128, st->last_tip);
#ifdef HEX_WIN_STATUS_TEST
    if (g_test_skip_notify) return TRUE;
#endif
    return Shell_NotifyIconW(op, &nid);
}

static UINT hx_tray_dpi(HWND hwnd) {
    HWND tb = FindWindowW(L"Shell_TrayWnd", NULL);
    UINT dpi = tb ? GetDpiForWindow(tb) : 0u;
    if (dpi < 48u && hwnd) dpi = GetDpiForWindow(hwnd);
    if (dpi < 48u) dpi = GetDpiForSystem();
    return dpi >= 48u ? dpi : 96u;
}

static void hx_tray_register(HxStatus *st) {
    hx_format_tip(st, st->last_tip);
    st->nid_added = hx_tray_notify(st, NIM_ADD, NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP, 0) != FALSE;
    if (st->nid_added) (void)hx_tray_notify(st, NIM_SETVERSION, 0, NOTIFYICON_VERSION_4);
}

static void hx_tray_sync_tip(HxStatus *st) {
    wchar_t tip[128];
    hx_format_tip(st, tip);
    if (st->nid_added && wcscmp(tip, st->last_tip) == 0) return;
    wcscpy_s(st->last_tip, 128, tip);
    if (st->nid_added) (void)hx_tray_notify(st, NIM_MODIFY, NIF_TIP | NIF_SHOWTIP, 0);
    else hx_tray_register(st);
}

static void hx_tray_refresh_icon(HxStatus *st, UINT dpi, bool force) {
    int cx = hx_clamp_i(GetSystemMetricsForDpi(SM_CXSMICON, dpi), 16, 128);
    int cy = hx_clamp_i(GetSystemMetricsForDpi(SM_CYSMICON, dpi), 16, 128);
    bool light = hx_win_system_uses_light_theme();
    if (!force && st->tray_icon && cx == st->icon_cx && cy == st->icon_cy && light == st->light_theme) return;
    HICON next = hx_build_tray_icon(st->mode, light, cx, cy), prev = st->tray_icon;
    if (!next) return;
    st->tray_icon = next; st->icon_cx = cx; st->icon_cy = cy; st->light_theme = light;
    if (st->nid_added) (void)hx_tray_notify(st, NIM_MODIFY, NIF_ICON | NIF_SHOWTIP, 0);
    else if (st->hwnd) hx_tray_register(st);
    if (prev) DestroyIcon(prev);
}

static void hx_ring_push_cmd(HxStatus *st, uint64_t tag) {
    if (!st || !tag) return;
    AcquireSRWLockExclusive(&st->ring_lock);
    bool pushed = (st->ring_w - st->ring_r) < HX_RING_CAP;
    if (pushed) st->ring[st->ring_w++ & (HX_RING_CAP - 1u)] = tag;
    ReleaseSRWLockExclusive(&st->ring_lock);
    if (pushed) hex_mac_wake_ui();
}

static void hx_show_tray_menu(HxStatus *st, int x, int y) {
    if (st->menu_open || st->closing) return;
    AcquireSRWLockShared(&st->menu_lock);
    wchar_t *copy = _wcsdup(st->menu_spec ? st->menu_spec : k_default_menu_tsv);
    ReleaseSRWLockShared(&st->menu_lock);
    if (!copy) return;
    HxCmdMap map; map.count = 0;
    HMENU menu = hx_build_menu_tsv(copy, &map);
    free(copy);
    if (!menu) return;
    POINT pt = { x, y };
    if (!x && !y) (void)GetCursorPos(&pt);
    st->menu_open = true;
    hx_set_menu_mode(hx_win_system_uses_light_theme() ? 3 : 2);
    (void)SetForegroundWindow(st->hwnd);
    UINT cmd = (UINT)TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, st->hwnd, NULL);
    if (!st->closing && st->hwnd) (void)PostMessageW(st->hwnd, WM_NULL, 0, 0);
    hx_set_menu_mode(1); // restore AllowDark for app windows
    st->menu_open = false;
    DestroyMenu(menu);
    if (st->closing) { free(st); return; }
    if (cmd && (size_t)cmd <= map.count) hx_ring_push_cmd(st, map.tags[cmd - 1u]);
}

static LRESULT CALLBACK hx_tray_wndproc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == WM_NCCREATE) {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)((CREATESTRUCTW *)lp)->lpCreateParams);
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    HxStatus *st = (HxStatus *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (!st) return DefWindowProcW(hwnd, msg, wp, lp);
    if (st->msg_taskbar_created && msg == st->msg_taskbar_created) { hx_tray_register(st); return 0; }
    switch (msg) {
    case HX_WM_WAKE: hx_win_clear_wake(); return 0;
    case HX_WM_TRAY:
        if (LOWORD(lp) == WM_CONTEXTMENU || LOWORD(lp) == NIN_SELECT || LOWORD(lp) == NIN_KEYSELECT)
            hx_show_tray_menu(st, GET_X_LPARAM(wp), GET_Y_LPARAM(wp));
        return 0;
    case WM_SETTINGCHANGE:
        if (lp && wcscmp((const wchar_t *)lp, L"ImmersiveColorSet") == 0) {
            bool light = hx_win_system_uses_light_theme();
            hx_set_menu_mode(st->menu_open ? (light ? 3 : 2) : 1);
            hx_tray_refresh_icon(st, hx_tray_dpi(hwnd), false);
        }
        return 0;
    case WM_DPICHANGED: hx_tray_refresh_icon(st, HIWORD(wp) >= 48u ? HIWORD(wp) : hx_tray_dpi(hwnd), false); return 0;
    case WM_DISPLAYCHANGE: hx_tray_refresh_icon(st, hx_tray_dpi(hwnd), false); return 0;
    case WM_NCDESTROY: SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0); break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

// ---- Dynamic Companion app icon & unified titlebar (weakly linked to pkg/ui/win/shell_win.c) ----
#define BLOOD_WIN_TITLEBAR_SYSMENU 0x2u
#define BLOOD_WIN_TITLEBAR_NO_F11  0x4u
extern uint32_t blood_win_set_titlebar(void *hwnd, float height_pt, uint32_t flags,
                                       const float *client_rects_xywh, uint32_t rect_count);
extern uint32_t blood_win_set_window_icon(void *hwnd, const uint8_t *rgba, uint32_t w, uint32_t h);
uint32_t hx_blood_win_set_titlebar_fallback(void *h, float hp, uint32_t f, const float *r, uint32_t n) {
    (void)h; (void)hp; (void)f; (void)r; (void)n; return 0u;
}
uint32_t hx_blood_win_set_window_icon_fallback(void *h, const uint8_t *px, uint32_t w, uint32_t ht) {
    (void)h; (void)px; (void)w; (void)ht; return 0u;
}
#pragma comment(linker, "/alternatename:blood_win_set_titlebar=hx_blood_win_set_titlebar_fallback")
#pragma comment(linker, "/alternatename:blood_win_set_window_icon=hx_blood_win_set_window_icon_fallback")
uint64_t hex_mac_icon_rgba(const uint8_t *name, uint64_t len, uint64_t side, uint8_t *out, uint64_t cap);

static void hx_sync_companion_titlebar(HxStatus *st, HWND comp) {
    if (!comp || GetWindowThreadProcessId(comp, NULL) != GetCurrentThreadId()) return;
    if (blood_win_set_titlebar((void *)comp, 36.0f, BLOOD_WIN_TITLEBAR_NO_F11 | BLOOD_WIN_TITLEBAR_SYSMENU, NULL, 0u) == 1u)
        st->titlebar_hwnd = comp;
}

static bool hx_push_host_window_icon(const HxStatus *st, HWND comp, const HICON prev[2]) {
    if (!comp || !st->app_icon_slug[0] || GetWindowThreadProcessId(comp, NULL) != GetCurrentThreadId()) return false;
    if (strcmp(st->app_icon_slug, "ruby") == 0) {
        if (blood_win_set_window_icon((void *)comp, NULL, 0u, 0u) != 1u) return false;
        // Unstamped EXEs return 1 without calling WM_SETICON; reject NULL or stale fallback handles.
        HICON cb = (HICON)SendMessageW(comp, WM_GETICON, ICON_BIG, 0);
        HICON cs = (HICON)SendMessageW(comp, WM_GETICON, ICON_SMALL, 0);
        return cb && cs && (!prev || (cb != prev[0] && cs != prev[1]));
    }
    const uint32_t side = 256u;
    const size_t cap = (size_t)side * side * 4u;
    uint8_t *rgba = (uint8_t *)malloc(cap);
    if (!rgba) return false;
    bool ok = hex_mac_icon_rgba((const uint8_t *)st->app_icon_slug, (uint64_t)strlen(st->app_icon_slug), side, rgba, cap) == 1u
           && blood_win_set_window_icon((void *)comp, rgba, side, side) == 1u;
    free(rgba);
    return ok;
}

static void hx_apply_companion_icon(HxStatus *st, HWND comp, const HICON prev[2]) {
    static const WPARAM wk[2] = { ICON_BIG, ICON_SMALL };
    static const int ck[2] = { GCLP_HICON, GCLP_HICONSM };
    HWND cls = comp ? comp : hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, HX_HUD_TITLE, NULL);
    hx_sync_companion_titlebar(st, comp);
    bool host_icon = hx_push_host_window_icon(st, comp, prev);
    for (int i = 0; i < 2; i++) {
        if (cls) (void)SetClassLongPtrW(cls, ck[i], (LONG_PTR)st->app_icon[i]);
        if (comp && !host_icon) (void)SendMessageW(comp, WM_SETICON, wk[i], (LPARAM)st->app_icon[i]);
    }
    if (!comp) return;
    IPropertyStore *ps = NULL;
    if (st->app_ico_path[0] && SUCCEEDED(SHGetPropertyStoreForWindow(comp, &IID_IPropertyStore, (void **)&ps)) && ps) {
        PROPVARIANT pv; PropVariantInit(&pv); pv.vt = VT_LPWSTR; pv.pwszVal = st->app_ico_path;
        if (SUCCEEDED(IPropertyStore_SetValue(ps, &PKEY_AppUserModel_RelaunchIconResource, &pv)))
            (void)IPropertyStore_Commit(ps);
        IPropertyStore_Release(ps);
    }
    st->app_icon_hwnd = comp;
}

static void hx_detach_companion_icons(HxStatus *st) {
    if (!st->app_icon[0] && !st->app_icon[1]) return;
    static const WPARAM wk[2] = { ICON_BIG, ICON_SMALL };
    static const int ck[2] = { GCLP_HICON, GCLP_HICONSM };
    HWND comp = hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, NULL, HX_HUD_TITLE);
    HWND cls = comp ? comp : hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, HX_HUD_TITLE, NULL);
    for (int i = 0; i < 2; i++) {
        if (!st->app_icon[i]) continue;
        if (comp && (HICON)SendMessageW(comp, WM_GETICON, wk[i], 0) == st->app_icon[i])
            (void)SendMessageW(comp, WM_SETICON, wk[i], 0);
        if (cls && (HICON)GetClassLongPtrW(cls, ck[i]) == st->app_icon[i])
            (void)SetClassLongPtrW(cls, ck[i], 0);
        DestroyIcon(st->app_icon[i]);
    }
}

// ---- Exported StatusHost API (8 symbols) ----
uint64_t hex_mac_status_open(void) {
    hx_win_init_once();
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = hx_tray_wndproc, .hInstance = hi, .lpszClassName = HX_TRAY_CLASS };
    if (!RegisterClassExW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) return 0;
    HxStatus *st = (HxStatus *)calloc(1, sizeof(*st));
    if (!st) return 0;
    InitializeSRWLock(&st->menu_lock); InitializeSRWLock(&st->ring_lock);
    st->msg_taskbar_created = RegisterWindowMessageW(L"TaskbarCreated");
    st->menu_spec = _wcsdup(k_default_menu_tsv);
    // Hidden top-level WS_POPUP (not HWND_MESSAGE) so TaskbarCreated and WM_SETTINGCHANGE arrive.
    st->hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, HX_TRAY_CLASS,
                               L"Blood Hex Tray", WS_POPUP, 0, 0, 0, 0, NULL, NULL, hi, st);
    if (!st->hwnd) { free(st->menu_spec); free(st); return 0; }
    hx_win_note_ui_thread(st->hwnd);
    hx_set_menu_mode(1); // AllowDark so native dialogs follow the app theme
    hx_tray_refresh_icon(st, hx_tray_dpi(st->hwnd), true);
    hx_sync_companion_titlebar(st, hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, NULL, HX_HUD_TITLE));
    return (uint64_t)(uintptr_t)st;
}

uint64_t hex_mac_icon_rgba(const uint8_t *name, uint64_t len, uint64_t side, uint8_t *out, uint64_t cap) {
    wchar_t slug[33], path[MAX_PATH];
    if (!out || !side || side > 1024u || cap < side * side * 4u) return 0;
    if (!hx_valid_slug(name, len, slug) || !hx_find_icon(L"icons\\", slug, L".png", path)) return 0;
    return hx_wic_decode_rgba(path, (UINT)side, out) ? 1u : 0u;
}

uint64_t hex_mac_status_set_icon(uint64_t handle, const uint8_t *name, uint64_t len) {
    wchar_t slug[33], path[MAX_PATH], ico_path[MAX_PATH] = { 0 };
    if (!handle || !hx_valid_slug(name, len, slug)) return 0;
    HxStatus *st = (HxStatus *)(uintptr_t)handle;
    HWND comp = hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, NULL, HX_HUD_TITLE);
    hx_sync_companion_titlebar(st, comp);
    UINT dpi = comp ? GetDpiForWindow(comp) : GetDpiForSystem();
    if (dpi < 48u) dpi = 96u;
    int px[2] = { hx_clamp_i(GetSystemMetricsForDpi(SM_CXICON, dpi), 16, 256),
                  hx_clamp_i(GetSystemMetricsForDpi(SM_CXSMICON, dpi), 16, 256) };
    HICON ic[2] = { NULL, NULL };
    if (hx_find_icon(L"windows\\", slug, L".ico", path)) {
        for (int i = 0; i < 2; i++) ic[i] = (HICON)LoadImageW(NULL, path, IMAGE_ICON, px[i], px[i], LR_LOADFROMFILE);
        if (ic[0] || ic[1]) wcscpy_s(ico_path, MAX_PATH, path);
    }
    if ((!ic[0] || !ic[1]) && hx_find_icon(L"icons\\", slug, L".png", path))
        for (int i = 0; i < 2; i++) if (!ic[i]) ic[i] = hx_icon_from_png(path, px[i]);
    if (!ic[0] && !ic[1]) return 0;
    HICON old[2] = { st->app_icon[0], st->app_icon[1] };
    st->app_icon[0] = ic[0]; st->app_icon[1] = ic[1];
    bool slug_changed = strlen(st->app_icon_slug) != (size_t)len || memcmp(st->app_icon_slug, name, (size_t)len) != 0;
    memcpy(st->app_icon_slug, name, (size_t)len); st->app_icon_slug[len] = '\0';
    wcscpy_s(st->app_ico_path, MAX_PATH, ico_path);
    hx_apply_companion_icon(st, comp, old);
    if (slug_changed) hx_sync_pinned_shortcut_icons(st->app_ico_path, strcmp(st->app_icon_slug, "ruby") == 0);
    static const WPARAM wk[2] = { ICON_BIG, ICON_SMALL };
    for (int i = 0; i < 2; i++) {
        if (!old[i]) continue;
        if (comp && (HICON)SendMessageW(comp, WM_GETICON, wk[i], 0) == old[i])
            (void)SendMessageW(comp, WM_SETICON, wk[i], (LPARAM)st->app_icon[i]);
        DestroyIcon(old[i]);
    }
    return 1u;
}

uint64_t hex_mac_status_set_mode(uint64_t handle, uint64_t mode) {
    if (!handle) return 0;
    HxStatus *st = (HxStatus *)(uintptr_t)handle;
    if (st->mode != mode || !st->tray_icon) { st->mode = mode; hx_tray_refresh_icon(st, hx_tray_dpi(st->hwnd), true); }
    return 1u;
}

uint64_t hex_mac_status_set_visible(uint64_t handle, uint64_t visible) {
    (void)handle; (void)visible;
    return 0;
}

uint64_t hex_mac_status_set_title(uint64_t handle, const uint8_t *title, uint64_t len) {
    if (!handle || (len && !title) || len > 4096u) return 0;
    HxStatus *st = (HxStatus *)(uintptr_t)handle;
    if (!len) { st->last_title[0] = L'\0'; }
    else {
        wchar_t *w = hx_utf8_to_wide(title, len);
        if (!w) return 0;
        (void)hx_wpush(st->last_title, 128, 0, w, wcslen(w), false);
        free(w);
    }
    hx_tray_sync_tip(st);
    return 1u;
}

uint64_t hex_mac_status_set_menu(uint64_t handle, const uint8_t *spec, uint64_t len) {
    if (!handle || !spec || !len || len > (1u << 20) || memchr(spec, 0, (size_t)len)) return 0;
    wchar_t *w = hx_utf8_to_wide(spec, len);
    if (!w) return 0;
    HxStatus *st = (HxStatus *)(uintptr_t)handle;
    hx_extract_header(w, st->status_hdr);
    AcquireSRWLockExclusive(&st->menu_lock);
    wchar_t *old = st->menu_spec; st->menu_spec = w;
    ReleaseSRWLockExclusive(&st->menu_lock);
    free(old);
    hx_tray_sync_tip(st);
    bool need_icon = (st->app_icon[0] || st->app_icon[1]) && (!st->app_icon_hwnd || !IsWindow(st->app_icon_hwnd));
    bool need_tb = !st->titlebar_hwnd || !IsWindow(st->titlebar_hwnd);
    if (need_icon || need_tb) {
        HWND comp = hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, NULL, HX_HUD_TITLE);
        if (comp && need_icon) hx_apply_companion_icon(st, comp, NULL);
        else if (comp) hx_sync_companion_titlebar(st, comp);
    }
    return 1u;
}

uint64_t hex_mac_status_poll(uint64_t handle) {
    if (!handle) return 0;
    HxStatus *st = (HxStatus *)(uintptr_t)handle;
    AcquireSRWLockExclusive(&st->ring_lock);
    uint64_t tag = (st->ring_r != st->ring_w) ? st->ring[st->ring_r++ & (HX_RING_CAP - 1u)] : 0;
    ReleaseSRWLockExclusive(&st->ring_lock);
    return tag;
}

uint64_t hex_mac_status_close(uint64_t handle) {
    if (!handle) return 0;
    HxStatus *st = (HxStatus *)(uintptr_t)handle;
    if (st->closing) return 0;
    st->closing = true;
    if (st->menu_open) (void)EndMenu();
    if (st->hwnd) hx_win_clear_wake_hwnd(st->hwnd);
    if (st->nid_added) { (void)hx_tray_notify(st, NIM_DELETE, 0, 0); st->nid_added = false; }
    if (st->hwnd) { SetWindowLongPtrW(st->hwnd, GWLP_USERDATA, 0); DestroyWindow(st->hwnd); st->hwnd = NULL; }
    if (st->tray_icon) { DestroyIcon(st->tray_icon); st->tray_icon = NULL; }
    hx_detach_companion_icons(st);
    free(st->menu_spec); st->menu_spec = NULL;
    if (!st->menu_open) free(st);
    return 1u;
}

// ---- Exported HUD hooks (5 symbols) ----
static bool hx_hud_in_ends(float mx, float my, const HxHudHit *h) {
    return h->end_w > 0.0f && mx >= h->hx && mx <= h->hx + h->hw && my >= h->hy &&
           my <= h->hy + h->hh && (mx <= h->hx + h->end_w || mx >= h->hx + h->hw - h->end_w);
}

static float hx_hwnd_scale(HWND h) { UINT d = GetDpiForWindow(h); return d >= 48u ? (float)d / 96.0f : 1.0f; }

static HWND hx_find_hud_hwnd(void) {
    AcquireSRWLockShared(&g_hud_lock); HWND h = g_hud_cached; ReleaseSRWLockShared(&g_hud_lock);
    DWORD pid = 0; wchar_t t[32] = { 0 };
    if (h && IsWindow(h) && (GetWindowThreadProcessId(h, &pid), pid == GetCurrentProcessId()) &&
        GetWindowTextW(h, t, 32) > 0 && wcscmp(t, HX_HUD_TITLE) == 0) return h;
    h = hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, HX_HUD_TITLE, NULL);
    AcquireSRWLockExclusive(&g_hud_lock); g_hud_cached = h; ReleaseSRWLockExclusive(&g_hud_lock);
    return h;
}

static LRESULT CALLBACK hx_hud_subclass(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp, UINT_PTR uid, DWORD_PTR ref) {
    (void)ref;
    if (msg == WM_MOUSEACTIVATE) return MA_NOACTIVATE;
    if (msg == WM_NCHITTEST) {
        AcquireSRWLockShared(&g_hud_lock); HxHudHit hit = g_hud_hit; ReleaseSRWLockShared(&g_hud_lock);
        if (!hit.interactive) return HTTRANSPARENT;
        if (hit.interactive == 2u) return HTCLIENT;
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) };
        float sc = hx_hwnd_scale(hwnd);
        return (ScreenToClient(hwnd, &pt) && hx_hud_in_ends((float)pt.x / sc, (float)pt.y / sc, &hit))
            ? HTCLIENT : HTTRANSPARENT;
    }
    if (msg == WM_NCDESTROY) {
        (void)RemoveWindowSubclass(hwnd, hx_hud_subclass, uid);
        AcquireSRWLockExclusive(&g_hud_lock);
        if (g_hud_subclassed == hwnd) g_hud_subclassed = NULL;
        if (g_hud_cached == hwnd) g_hud_cached = NULL;
        ReleaseSRWLockExclusive(&g_hud_lock);
    }
    return DefSubclassProc(hwnd, msg, wp, lp);
}

static void hx_hud_set_passthrough(HWND hud, bool pass) {
    LONG_PTR ex = GetWindowLongPtrW(hud, GWL_EXSTYLE);
    LONG_PTR want = pass ? (ex | (LONG_PTR)WS_EX_TRANSPARENT) : (ex & ~(LONG_PTR)WS_EX_TRANSPARENT);
    if (want != ex) (void)SetWindowLongPtrW(hud, GWL_EXSTYLE, want);
}

// Weakly linked against pkg/ui/win/shell_win.c so standalone C11 and hex_host-only tests link cleanly.
extern uint32_t blood_win_set_window_opacity(void *hwnd, float alpha);
uint32_t hx_blood_win_set_window_opacity_fallback(void *hwnd, float alpha) {
    (void)hwnd; (void)alpha;
    return 0u;
}
#pragma comment(linker, "/alternatename:blood_win_set_window_opacity=hx_blood_win_set_window_opacity_fallback")

uint64_t hex_mac_hud_set_alpha(float alpha) {
    HWND hud = hx_find_hud_hwnd();
    if (!hud) return 0;
    float c = (alpha != alpha || alpha > 1.0f) ? 1.0f : (alpha < 0.0f ? 0.0f : alpha);
    if (blood_win_set_window_opacity((void *)hud, c) == 1u) return 1u;
    LONG_PTR ex = GetWindowLongPtrW(hud, GWL_EXSTYLE);
    if (ex & WS_EX_NOREDIRECTIONBITMAP) return 0; // DComp fallback: src/live/loop.blood calls set_visible().
    if (!(ex & WS_EX_LAYERED)) (void)SetWindowLongPtrW(hud, GWL_EXSTYLE, ex | WS_EX_LAYERED);
    return SetLayeredWindowAttributes(hud, 0, (BYTE)(c * 255.0f + 0.5f), LWA_ALPHA) ? 1u : 0u;
}

uint64_t hex_mac_hud_poll_hover(float hx, float hy, float hw, float hh, float end_width,
                                uint64_t interactive, float *out_xy, uint64_t cap) {
    if (!out_xy || cap < 2u) return 0;
    out_xy[0] = -1.0f; out_xy[1] = -1.0f;
    if (cap >= 3u) out_xy[2] = 0.0f;
    HWND hud = hx_find_hud_hwnd();
    if (!hud) return 0;
    HxHudHit hit = { hx, hy, hw, hh, end_width, interactive };
    AcquireSRWLockExclusive(&g_hud_lock);
    g_hud_hit = hit; bool need_sub = (g_hud_subclassed != hud);
    ReleaseSRWLockExclusive(&g_hud_lock);
    if (need_sub && GetWindowThreadProcessId(hud, NULL) == GetCurrentThreadId() &&
        SetWindowSubclass(hud, hx_hud_subclass, HX_HUD_SUBCLASS_ID, 0)) {
        AcquireSRWLockExclusive(&g_hud_lock); g_hud_subclassed = hud; ReleaseSRWLockExclusive(&g_hud_lock);
    }
    if (!interactive) { hx_hud_set_passthrough(hud, true); return 0; }
    POINT pt = { 0, 0 };
    if (!GetCursorPos(&pt) || !ScreenToClient(hud, &pt)) {
        hx_hud_set_passthrough(hud, interactive != 2u);
        return 0;
    }
    float sc = hx_hwnd_scale(hud), mx = (float)pt.x / sc, my = (float)pt.y / sc;
    bool inside = hx_hud_in_ends(mx, my, &hit);
    hx_hud_set_passthrough(hud, !(inside || interactive == 2u));
    if (cap >= 3u)
        out_xy[2] = (GetAsyncKeyState(GetSystemMetrics(SM_SWAPBUTTON) ? VK_RBUTTON : VK_LBUTTON) & 0x8000) ? 1.0f : 0.0f;
    out_xy[0] = mx; out_xy[1] = my;
    return inside ? 1u : 0u;
}

uint64_t hex_mac_hud_set_glass_pills(float px, float py, float pw, float ph, float pr, float pa,
                                     float cx, float cy, float cw, float ch, float cr, float ca) {
    (void)px; (void)py; (void)pw; (void)ph; (void)pr; (void)pa;
    (void)cx; (void)cy; (void)cw; (void)ch; (void)cr; (void)ca;
    return 0;
}

uint64_t hex_mac_hud_set_glass_style(uint64_t preset) { (void)preset; return 0; }

uint64_t hex_mac_hud_set_glass_slot(uint64_t slot, float x, float y, float w, float h, float r, float a,
    uint64_t sv, float ta, float bw, float ba, float ip, float ia, uint64_t rgb) {
    (void)slot; (void)x; (void)y; (void)w; (void)h; (void)r; (void)a;
    (void)sv; (void)ta; (void)bw; (void)ba; (void)ip; (void)ia; (void)rgb;
    return 0;
}
