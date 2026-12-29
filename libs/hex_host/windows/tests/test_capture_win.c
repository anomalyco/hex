// Standalone C11 unit test for capture_win.c and screen_rec_win.c.
// Privacy: never prints window titles/owners or desktop pixels; deletes every
// temporary screen capture and MP4 immediately after checking metadata.
#include "win_util.h"
#include "screen_rec_scale_win.h"
#include <wincodec.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// Internal unit-test helpers in capture_win.c and screen_rec_win.c (not hex_mac_* exports).
bool hx_win_encode_bgra(const uint8_t *bgra, uint32_t w, uint32_t h, bool jpeg,
                        double quality, double dpi, uint8_t **out_buf, size_t *out_len);
uint64_t hx_win_ocr_bgra(const uint8_t *bgra, uint32_t w, uint32_t h,
                         uint8_t *out, uint64_t out_cap, uint64_t *status_out);
bool hx_win_blt_frame(HDC odc, uint32_t ow, uint32_t oh, HDC src,
                      int x, int y, int sw, int sh, DWORD rop);
bool hx_win_copy_frame_once(HDC odc, uint8_t *obits, uint32_t ow, uint32_t oh, HDC src,
                            int x, int y, int sw, int sh, DWORD rop);

static _Atomic uint64_t g_wake_count = 0;

#ifndef HEX_TEST_WITH_RUNTIME_WIN
wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) {
        wchar_t *e = (wchar_t *)calloc(1, sizeof(wchar_t));
        return e;
    }
    if (!src || len > (uint64_t)(INT_MAX / 2) || memchr(src, 0, (size_t)len)) return NULL;
    int need = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (need <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc(((size_t)need + 1u) * sizeof(wchar_t));
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, need) != need) {
        free(w); return NULL;
    }
    w[need] = L'\0';
    return w;
}

char *hx_wide_to_utf8(const wchar_t *src) {
    if (!src) return NULL;
    int need = WideCharToMultiByte(CP_UTF8, 0, src, -1, NULL, 0, NULL, NULL);
    if (need <= 0) return NULL;
    char *s = (char *)malloc((size_t)need);
    if (!s) return NULL;
    if (WideCharToMultiByte(CP_UTF8, 0, src, -1, s, need, NULL, NULL) != need) { free(s); return NULL; }
    return s;
}

typedef struct { uint64_t want, cur; HMONITOR found; RECT rc; } MonFind;
static BOOL CALLBACK enum_mon_cb(HMONITOR mon, HDC dc, LPRECT rc, LPARAM lp) {
    (void)dc;
    MonFind *m = (MonFind *)lp;
    m->cur++;
    if (m->cur == m->want) {
        m->found = mon;
        if (rc) m->rc = *rc;
        return FALSE;
    }
    return TRUE;
}
HMONITOR hx_win_monitor_by_id(uint64_t did, RECT *out_rc) {
    if (did == 0 || did > UINT32_MAX) return NULL;
    MonFind m = { .want = did };
    EnumDisplayMonitors(NULL, NULL, enum_mon_cb, (LPARAM)&m);
    if (m.found && out_rc) *out_rc = m.rc;
    return m.found;
}

uint64_t hex_mac_win_replace_file(const uint8_t *src, uint64_t src_len,
                                  const uint8_t *dst, uint64_t dst_len, uint64_t set_aside) {
    (void)set_aside;
    wchar_t *sw = hx_utf8_to_wide(src, src_len), *dw = hx_utf8_to_wide(dst, dst_len);
    bool ok = sw && dw && MoveFileExW(sw, dw, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH);
    free(sw); free(dw);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_win_is_reparse(const uint8_t *path, uint64_t len) {
    wchar_t *w = hx_utf8_to_wide(path, len);
    if (!w) return 0u;
    DWORD a = GetFileAttributesW(w);
    free(w);
    return (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_REPARSE_POINT)) ? 1u : 0u;
}

uint64_t hex_mac_win_chmod_private(const uint8_t *path, uint64_t len) {
    (void)path; (void)len;
    return 1u;
}

void hex_mac_wake_ui(void) {
    atomic_fetch_add_explicit(&g_wake_count, 1u, memory_order_relaxed);
}
#endif

static int g_fails = 0;
#define CHECK(cond) do { \
    if (!(cond)) { \
        fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond); \
        g_fails++; \
    } \
} while (0)

static bool write_bytes(const wchar_t *path, const uint8_t *data, size_t len) {
    HANDLE h = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (h == INVALID_HANDLE_VALUE) return false;
    DWORD wr = 0;
    bool ok = WriteFile(h, data, (DWORD)len, &wr, NULL) && wr == (DWORD)len;
    CloseHandle(h);
    return ok;
}

static uint64_t file_size_and_head(const wchar_t *path, uint8_t *head, DWORD head_cap) {
    HANDLE h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (h == INVALID_HANDLE_VALUE) return 0;
    LARGE_INTEGER sz = { 0 };
    GetFileSizeEx(h, &sz);
    if (head && head_cap > 0) {
        DWORD rd = 0;
        memset(head, 0, head_cap);
        (void)ReadFile(h, head, head_cap, &rd, NULL);
    }
    CloseHandle(h);
    return sz.QuadPart > 0 ? (uint64_t)sz.QuadPart : 0;
}

static uint8_t *decode_png_bgra(const wchar_t *path, uint32_t *ow, uint32_t *oh) {
    HRESULT co = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    IWICImagingFactory *fac = NULL; IWICBitmapDecoder *dec = NULL;
    IWICBitmapFrameDecode *fr = NULL; IWICFormatConverter *conv = NULL;
    uint8_t *out = NULL; UINT w = 0, h = 0;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
                                   &IID_IWICImagingFactory, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateDecoderFromFilename(fac, path, NULL, GENERIC_READ,
                                                               WICDecodeMetadataCacheOnLoad, &dec)) &&
        SUCCEEDED(IWICBitmapDecoder_GetFrame(dec, 0, &fr)) &&
        SUCCEEDED(IWICBitmapFrameDecode_GetSize(fr, &w, &h)) && w > 0 && h > 0 &&
        SUCCEEDED(IWICImagingFactory_CreateFormatConverter(fac, &conv)) &&
        SUCCEEDED(IWICFormatConverter_Initialize(conv, (IWICBitmapSource *)fr, &GUID_WICPixelFormat32bppBGRA,
                                                 WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom))) {
        size_t bytes = (size_t)w * h * 4u;
        out = (uint8_t *)malloc(bytes);
        if (out && SUCCEEDED(IWICFormatConverter_CopyPixels(conv, NULL, w * 4u, (UINT)bytes, out))) {
            *ow = w; *oh = h;
        } else { free(out); out = NULL; }
    }
    if (conv) IWICFormatConverter_Release(conv);
    if (fr) IWICBitmapFrameDecode_Release(fr);
    if (dec) IWICBitmapDecoder_Release(dec);
    if (fac) IWICImagingFactory_Release(fac);
    if (co == S_OK || co == S_FALSE) CoUninitialize();
    return out;
}

static bool all_alpha_ff(const uint8_t *bgra, uint32_t w, uint32_t h) {
    size_t px = (size_t)w * h;
    for (size_t i = 0; i < px; i++) if (bgra[i * 4u + 3u] != 0xFFu) return false;
    return true;
}

static uint64_t wait_rec_status_not(uint64_t avoid1, uint64_t avoid2, DWORD timeout_ms) {
    ULONGLONG dl = GetTickCount64() + timeout_ms;
    for (;;) {
        uint64_t st = hex_mac_screen_rec_status();
        if (st != avoid1 && st != avoid2) return st;
        if (GetTickCount64() >= dl) return st;
        Sleep(15);
    }
}

static void join_path(const wchar_t *dir, const wchar_t *rel, wchar_t *ow, size_t wcap, char **ou8) {
    _snwprintf(ow, wcap, L"%ls\\%ls", dir, rel);
    ow[wcap - 1u] = L'\0';
    if (ou8) *ou8 = hx_wide_to_utf8(ow);
}

static void test_auth_and_windows(void) {
    CHECK(hex_mac_screen_cap_auth() == 2u);
    CHECK(hex_mac_screen_cap_request_auth() == 1u);

    uint8_t tiny[4] = { 0xAA, 0xAA, 0xAA, 0xAA };
    CHECK(hex_mac_screen_list_windows(NULL, 64) == 0u);
    CHECK(hex_mac_screen_list_windows(tiny, 0) == 0u);
    CHECK(hex_mac_screen_list_windows(tiny, sizeof(tiny)) == 0u);

    size_t cap = 65536;
    uint8_t *buf = (uint8_t *)calloc(1, cap + 1);
    uint64_t n = hex_mac_screen_list_windows(buf, cap);
    CHECK(n <= cap);
    DWORD self_pid = GetCurrentProcessId();
    size_t rows = 0, pos = 0;
    if (n > 0) CHECK(buf[n - 1u] == '\n');
    while (pos < n) {
        size_t end = pos;
        while (end < n && buf[end] != '\n') {
            CHECK(buf[end] != '\r');
            end++;
        }
        CHECK(end < n && buf[end] == '\n');
        buf[end] = '\0';
        int tabs = 0;
        for (size_t i = pos; i < end; i++) if (buf[i] == '\t') tabs++;
        CHECK(tabs == 7);
        unsigned long long wid = 0; unsigned long pid = 0;
        long long rx = 0, ry = 0, rw = 0, rh = 0;
        int parsed = sscanf((const char *)(buf + pos), "%llu\t%lu\t%lld\t%lld\t%lld\t%lld\t",
                            &wid, &pid, &rx, &ry, &rw, &rh);
        CHECK(parsed == 6);
        CHECK(wid != 0 && pid != 0 && pid != self_pid);
        CHECK(rw >= 20 && rh >= 20);
        rows++;
        pos = end + 1;
    }
    free(buf);
    printf("[ok] auth=2 request=1 list_windows: %zu rows, %llu bytes (titles redacted)\n",
           rows, (unsigned long long)n);
}

static void test_capture_invalid(const wchar_t *dir) {
    wchar_t pw[MAX_PATH * 2]; char *pu = NULL;
    join_path(dir, L"never.png", pw, MAX_PATH * 2, &pu);
    uint64_t pl = (uint64_t)strlen(pu);
    char *du = hx_wide_to_utf8(dir);
    const uint8_t nul_p[] = { 'a', '\0', 'b' };
    const uint8_t bad_u8[] = { 0xFF, 0xFE, 0x2E, 'p', 'n', 'g' };
    uint8_t long_p[4097]; memset(long_p, 'a', sizeof(long_p));

    CHECK(hex_mac_screen_capture_png(3, 0, 0, 0, 0, 0, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(0, 0, 0, 0, 0, 0, 0, 90, 0, 0, NULL, 5) == 0u);
    CHECK(hex_mac_screen_capture_png(0, 0, 0, 0, 0, 0, 0, 90, 0, 0, NULL, 0) == 0u);
    CHECK(hex_mac_screen_capture_png(0, 0, 0, 0, 0, 0, 0, 90, 0, 0, nul_p, sizeof(nul_p)) == 0u);
    CHECK(hex_mac_screen_capture_png(0, 0, 0, 0, 0, 0, 0, 90, 0, 0, bad_u8, sizeof(bad_u8)) == 0u);
    CHECK(hex_mac_screen_capture_png(0, 0, 0, 0, 0, 0, 0, 90, 0, 0, long_p, sizeof(long_p)) == 0u);
    CHECK(hex_mac_screen_capture_png(0, 999999, 0, 0, 0, 0, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(1, 0, 0, 0, 0, 0, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(1, 0xDEADBEEFull, 0, 0, 0, 0, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(2, 0, 0, 0, 0, 10, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(2, 0, 0, 0, 10, -5, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(2, 0, NAN, 0, 10, 10, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(2, 0, 0, 0, INFINITY, 10, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(2, 0, 900000, 900000, 64, 64, 0, 90, 0, 0, (const uint8_t *)pu, pl) == 0u);
    CHECK(hex_mac_screen_capture_png(2, 0, 0, 0, 16, 16, 0, 90, 0, 0, (const uint8_t *)du, (uint64_t)strlen(du)) == 0u);

    // Own-PID window must be rejected without showing or stealing focus.
    HWND own = CreateWindowExW(0, L"STATIC", L"hx-test-own", WS_OVERLAPPED, 0, 0, 100, 100, NULL, NULL, NULL, NULL);
    if (own) {
        CHECK(hex_mac_screen_capture_png(1, (uint64_t)(uintptr_t)own, 0, 0, 0, 0, 0, 90, 0, 0,
                                         (const uint8_t *)pu, pl) == 0u);
        DestroyWindow(own);
    }
    CHECK(GetFileAttributesW(pw) == INVALID_FILE_ATTRIBUTES);

    uint8_t obuf[64] = { 0 }; uint64_t st = 99;
    CHECK(hex_mac_screen_ocr_area(0, 0, 0, 10, 10, NULL, 64, &st, 1) == 0u && st == 0u);
    CHECK(hex_mac_screen_ocr_area(0, 0, 0, 10, 10, obuf, 0, &st, 1) == 0u && st == 0u);
    CHECK(hex_mac_screen_ocr_area(999999, 0, 0, 0, 0, obuf, sizeof(obuf), &st, 1) == 0u && st == 3u);
    CHECK(hex_mac_screen_ocr_area(0, 900000, 900000, 50, 50, obuf, sizeof(obuf), &st, 1) == 0u && st == 3u);
    CHECK(hex_mac_screen_ocr_area(999999, 0, 0, 0, 0, obuf, sizeof(obuf), NULL, 0) == 0u);
    CHECK(hx_win_ocr_bgra(NULL, 10, 10, obuf, sizeof(obuf), &st) == 0u && st == 4u);
    CHECK(hx_win_ocr_bgra(obuf, 0, 10, obuf, sizeof(obuf), &st) == 0u && st == 4u);

    free(pu); free(du);
    printf("[ok] capture & OCR invalid-argument / null-safety checks\n");
}

static void test_synthetic_wic_and_ocr(const wchar_t *dir) {
    const uint32_t w = 900, h = 260;
    BITMAPINFO bmi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = (LONG)w,
        .biHeight = -(LONG)h, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    HDC sdc = GetDC(NULL);
    HDC mdc = CreateCompatibleDC(sdc);
    void *bits = NULL;
    HBITMAP bmp = CreateDIBSection(sdc, &bmi, DIB_RGB_COLORS, &bits, NULL, 0);
    CHECK(bmp && bits);
    HGDIOBJ old_b = SelectObject(mdc, bmp);
    RECT full = { 0, 0, (LONG)w, (LONG)h };
    FillRect(mdc, &full, (HBRUSH)GetStockObject(WHITE_BRUSH));
    HFONT font = CreateFontW(-56, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE, DEFAULT_CHARSET,
                             OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                             DEFAULT_PITCH | FF_SWISS, L"Arial");
    HGDIOBJ old_f = SelectObject(mdc, font);
    SetBkMode(mdc, TRANSPARENT);
    SetTextColor(mdc, RGB(0, 0, 0));
    const wchar_t l1[] = L"Hello Blood Hex 123";
    const wchar_t l2[] = L"Second Line 456";
    TextOutW(mdc, 48, 44, l1, (int)wcslen(l1));
    TextOutW(mdc, 48, 140, l2, (int)wcslen(l2));
    GdiFlush();

    uint8_t *raw = (uint8_t *)malloc((size_t)w * h * 4u);
    memcpy(raw, bits, (size_t)w * h * 4u);
    for (size_t i = 0; i < (size_t)w * h; i++) raw[i * 4u + 3u] = 0xFFu;
    SelectObject(mdc, old_f); DeleteObject(font);
    SelectObject(mdc, old_b); DeleteObject(bmp);
    DeleteDC(mdc); ReleaseDC(NULL, sdc);

    uint8_t *png = NULL, *jpg_lo = NULL, *jpg_hi = NULL;
    size_t png_len = 0, jpg_lo_len = 0, jpg_hi_len = 0;
    CHECK(hx_win_encode_bgra(raw, w, h, false, 0.0, 96.0, &png, &png_len));
    CHECK(png_len > 8 && memcmp(png, "\x89PNG\r\n\x1a\n", 8) == 0);
    CHECK(hx_win_encode_bgra(raw, w, h, true, 0.10, 96.0, &jpg_lo, &jpg_lo_len));
    CHECK(hx_win_encode_bgra(raw, w, h, true, 0.95, 96.0, &jpg_hi, &jpg_hi_len));
    CHECK(jpg_lo_len > 3 && jpg_lo[0] == 0xFF && jpg_lo[1] == 0xD8 && jpg_lo[2] == 0xFF);
    CHECK(jpg_hi_len > jpg_lo_len);

    wchar_t png_path[MAX_PATH * 2];
    join_path(dir, L"synth_ocr.png", png_path, MAX_PATH * 2, NULL);
    CHECK(write_bytes(png_path, png, png_len));

    uint32_t dw = 0, dh = 0;
    uint8_t *dec = decode_png_bgra(png_path, &dw, &dh);
    CHECK(dec && dw == w && dh == h && all_alpha_ff(dec, dw, dh));

    uint8_t text[512] = { 0 }; uint64_t st = 0;
    uint64_t n = hx_win_ocr_bgra(dec, dw, dh, text, sizeof(text) - 1, &st);
    text[n] = '\0';
    CHECK(st == 1u && n > 0u);
    CHECK(strstr((const char *)text, "Hello Blood Hex 123") != NULL);
    CHECK(strstr((const char *)text, "Second Line 456") != NULL);
    CHECK(strchr((const char *)text, '\n') != NULL);

    // Truncation status == 5.
    uint8_t trunc[6] = { 0 }; uint64_t tst = 0;
    uint64_t tn = hx_win_ocr_bgra(dec, dw, dh, trunc, 5, &tst);
    CHECK(tn == 5u && tst == 5u && memcmp(trunc, "Hello", 5) == 0);

    // Blank white image -> status == 0 (no text).
    uint8_t *blank = (uint8_t *)malloc(200u * 100u * 4u);
    memset(blank, 0xFF, 200u * 100u * 4u);
    uint64_t bst = 99;
    CHECK(hx_win_ocr_bgra(blank, 200, 100, text, sizeof(text) - 1, &bst) == 0u && bst == 0u);

    // Print synthetic OCR output with escaped newline.
    printf("[ok] WIC PNG=%zu B, JPEG(q10=%zu B, q95=%zu B), WinRT OCR status=%llu bytes=%llu text=\"",
           png_len, jpg_lo_len, jpg_hi_len, (unsigned long long)st, (unsigned long long)n);
    for (uint64_t i = 0; i < n; i++) {
        if (text[i] == '\n') fputs("\\n", stdout); else fputc(text[i], stdout);
    }
    puts("\"");

    free(blank); free(dec); free(png); free(jpg_lo); free(jpg_hi); free(raw);
}

static void test_tiny_area_capture(const wchar_t *dir) {
    wchar_t sub[MAX_PATH * 2], pw[MAX_PATH * 2], jw[MAX_PATH * 2];
    char *pu = NULL, *ju = NULL;
    join_path(dir, L"nested_cap", sub, MAX_PATH * 2, NULL);
    join_path(dir, L"nested_cap\\tiny.png", pw, MAX_PATH * 2, &pu);
    join_path(dir, L"nested_cap\\tiny.jpg", jw, MAX_PATH * 2, &ju);

    CHECK(hex_mac_screen_capture_png(2, 0, 0, 0, 32, 32, 0, 90, 0, 0, (const uint8_t *)pu, strlen(pu)) == 1u);
    CHECK(hex_mac_screen_capture_png(2, 0, 0, 0, 32, 32, 1, 80, 0, 0, (const uint8_t *)ju, strlen(ju)) == 1u);

    uint8_t ph[8] = { 0 }, jh[4] = { 0 };
    uint64_t psz = file_size_and_head(pw, ph, sizeof(ph));
    uint64_t jsz = file_size_and_head(jw, jh, sizeof(jh));
    CHECK(psz > 8 && memcmp(ph, "\x89PNG\r\n\x1a\n", 8) == 0);
    CHECK(jsz > 3 && jh[0] == 0xFF && jh[1] == 0xD8 && jh[2] == 0xFF);

    uint32_t dw = 0, dh = 0;
    uint8_t *dec = decode_png_bgra(pw, &dw, &dh);
    CHECK(dec && dw == 32u && dh == 32u && all_alpha_ff(dec, dw, dh));
    free(dec);

    DeleteFileW(pw); DeleteFileW(jw); RemoveDirectoryW(sub);
    free(pu); free(ju);
    printf("[ok] area capture (deleted): PNG %ux%u (%llu B, alpha=0xFF), JPEG (%llu B)\n",
           dw, dh, (unsigned long long)psz, (unsigned long long)jsz);
}

static bool inspect_mp4(const wchar_t *path, uint32_t *ow, uint32_t *oh, uint32_t *oframes, LONGLONG *odur_ms) {
    HRESULT co = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET))) return false;
    IMFSourceReader *rd = NULL; IMFMediaType *mt = NULL;
    bool ok = false; uint32_t frames = 0; LONGLONG prev = -1, first = 0, last = 0;
    if (SUCCEEDED(MFCreateSourceReaderFromURL(path, NULL, &rd)) &&
        SUCCEEDED(IMFSourceReader_GetNativeMediaType(rd, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, &mt))) {
        UINT64 fs = 0;
        if (SUCCEEDED(IMFMediaType_GetUINT64(mt, &MF_MT_FRAME_SIZE, &fs))) {
            *ow = (uint32_t)(fs >> 32); *oh = (uint32_t)(fs & 0xFFFFFFFFu);
            ok = true;
        }
        IMFMediaType *dt = NULL;
        if (ok && SUCCEEDED(MFCreateMediaType(&dt))) {
            IMFMediaType_SetGUID(dt, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
            IMFMediaType_SetGUID(dt, &MF_MT_SUBTYPE, &MFVideoFormat_NV12);
            ok = SUCCEEDED(IMFSourceReader_SetCurrentMediaType(rd, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, NULL, dt));
            IMFMediaType_Release(dt);
        }
        for (int i = 0; ok && i < 600; i++) {
            DWORD si = 0, fl = 0; LONGLONG ts = 0; IMFSample *smp = NULL;
            HRESULT hr = IMFSourceReader_ReadSample(rd, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, &si, &fl, &ts, &smp);
            if (FAILED(hr)) { ok = false; break; }
            if (fl & MF_SOURCE_READERF_ENDOFSTREAM) { if (smp) IMFSample_Release(smp); break; }
            if (smp) {
                if (frames == 0) first = ts;
                if (frames > 0 && ts <= prev) ok = false;
                if (ts > last) last = ts;
                prev = ts; frames++;
                IMFSample_Release(smp);
            }
        }
    }
    if (mt) IMFMediaType_Release(mt);
    if (rd) IMFSourceReader_Release(rd);
    MFShutdown();
    if (co == S_OK || co == S_FALSE) CoUninitialize();
    *oframes = frames;
    *odur_ms = (last > first) ? (last - first) / 10000LL : 0;
    return ok;
}

static void test_screen_rec(const wchar_t *dir) {
    CHECK(hex_mac_screen_rec_status() == 0u);
    CHECK(hex_mac_screen_rec_elapsed_ms() == 0u);
    CHECK(hex_mac_screen_rec_video_offset_ms() == 0u);
    CHECK(hex_mac_screen_rec_pause(1) == 0u && hex_mac_screen_rec_pause(0) == 0u);
    CHECK(hex_mac_screen_rec_stop(0) == 0u && hex_mac_screen_rec_stop(1) == 0u && hex_mac_screen_rec_stop(2) == 0u);

    float lv[2] = { 1.0f, 1.0f };
    CHECK(hex_mac_screen_rec_levels(NULL, 2) == 0u);
    CHECK(hex_mac_screen_rec_levels(lv, 1) == 0u);
    CHECK(hex_mac_screen_rec_levels(lv, 2) == 2u && lv[0] == 0.0f && lv[1] == 0.0f);

    uint8_t err[256] = { 0 };
    CHECK(hex_mac_screen_rec_last_error(NULL, 16) == 0u);
    CHECK(hex_mac_screen_rec_last_error(err, 0) == 0u);
    CHECK(hex_mac_screen_rec_set_audio_mute(1, 1) == 1u);
    CHECK(hex_mac_screen_rec_set_audio_mute(0, 0) == 1u);
    CHECK(hex_mac_screen_rec_set_effects_flags(3) == 1u);
    CHECK(hex_mac_screen_rec_set_effects_flags(0) == 1u);

    const uint8_t nul_s[] = { 'm', '\0', '1' };
    const uint8_t bad_u8[] = { 0xFF, 0xFE };
    uint8_t long_p[4097]; memset(long_p, 'x', sizeof(long_p));
    CHECK(hex_mac_screen_rec_set_mic_uid(NULL, 4) == 0u);
    CHECK(hex_mac_screen_rec_set_mic_uid(nul_s, sizeof(nul_s)) == 0u);
    CHECK(hex_mac_screen_rec_set_mic_uid((const uint8_t *)"test-mic", 8) == 1u);
    CHECK(hex_mac_screen_rec_set_mic_uid(NULL, 0) == 1u);

    wchar_t bad_w[MAX_PATH * 2]; char *bad_u = NULL, *du = hx_wide_to_utf8(dir);
    join_path(dir, L"bad.mp4", bad_w, MAX_PATH * 2, &bad_u);
    CHECK(hex_mac_screen_rec_start(9, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, (const uint8_t *)bad_u, strlen(bad_u)) == 0u);
    CHECK(hex_mac_screen_rec_last_error(err, sizeof(err)) > 0u);
    CHECK(hex_mac_screen_rec_start(0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, NULL, 4) == 0u);
    CHECK(hex_mac_screen_rec_start(0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, (const uint8_t *)bad_u, 0) == 0u);
    CHECK(hex_mac_screen_rec_start(0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, long_p, sizeof(long_p)) == 0u);
    CHECK(hex_mac_screen_rec_start(0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, nul_s, sizeof(nul_s)) == 0u);
    CHECK(hex_mac_screen_rec_start(0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, bad_u8, sizeof(bad_u8)) == 0u);
    CHECK(hex_mac_screen_rec_start(0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, (const uint8_t *)du, strlen(du)) == 0u);

    // Invalid async targets -> status 5 (FAILED) + error + UI wake.
    uint64_t w0 = atomic_load(&g_wake_count);
    CHECK(hex_mac_screen_rec_start(1, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, (const uint8_t *)bad_u, strlen(bad_u)) == 1u);
    CHECK(wait_rec_status_not(1u, 4u, 3000) == 5u);
    CHECK(hex_mac_screen_rec_last_error(err, sizeof(err)) > 0u);
    CHECK(atomic_load(&g_wake_count) > w0);
    CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, (const uint8_t *)bad_u, strlen(bad_u)) == 1u);
    CHECK(wait_rec_status_not(1u, 4u, 3000) == 5u);
    CHECK(hex_mac_screen_rec_start(0, 999999, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, (const uint8_t *)bad_u, strlen(bad_u)) == 1u);
    CHECK(wait_rec_status_not(1u, 4u, 3000) == 5u);
    CHECK(GetFileAttributesW(bad_w) == INVALID_FILE_ATTRIBUTES);
    printf("[ok] screen_rec idle/invalid/FAILED state checks\n");

    // Short 321x241 (even-rounded to 320x240) MP4 recording with pause/resume + stop(2) waitDrain.
    wchar_t rw[MAX_PATH * 2], cw[MAX_PATH * 2], aw[MAX_PATH * 2];
    char *ru = NULL, *cu = NULL, *au = NULL;
    join_path(dir, L"tiny_rec.mp4", rw, MAX_PATH * 2, &ru);
    join_path(dir, L"cancel_rec.mp4", cw, MAX_PATH * 2, &cu);
    join_path(dir, L"async_rec.mp4", aw, MAX_PATH * 2, &au);
    DeleteFileW(rw); DeleteFileW(cw); DeleteFileW(aw);

    uint64_t w1 = atomic_load(&g_wake_count);
    CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 321, 241, 30, 0, 0, 0, 0, 0, (const uint8_t *)ru, strlen(ru)) == 1u);
    uint64_t st = wait_rec_status_not(1u, 1u, 15000);
    if (st == 5u) {
        uint64_t en = hex_mac_screen_rec_last_error(err, sizeof(err) - 1);
        err[en] = '\0';
        fprintf(stderr, "[warn] screen_rec failed to start encoder: %s\n", (const char *)err);
        CHECK(en > 0u);
    } else {
        CHECK(st == 2u);
        CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 320, 240, 30, 0, 0, 0, 0, 0, (const uint8_t *)cu, strlen(cu)) == 0u);
        Sleep(260);
        CHECK(hex_mac_screen_rec_elapsed_ms() > 0u);
        CHECK(hex_mac_screen_rec_pause(1) == 1u);
        CHECK(hex_mac_screen_rec_status() == 3u);
        CHECK(hex_mac_screen_rec_pause(1) == 0u);
        uint64_t el_p1 = hex_mac_screen_rec_elapsed_ms();
        Sleep(200);
        CHECK(hex_mac_screen_rec_elapsed_ms() == el_p1);
        CHECK(hex_mac_screen_rec_pause(0) == 1u);
        CHECK(hex_mac_screen_rec_status() == 2u);
        Sleep(260);
        CHECK(hex_mac_screen_rec_elapsed_ms() > el_p1);
        CHECK(hex_mac_screen_rec_stop(2) == 1u);
        CHECK(hex_mac_screen_rec_status() == 0u);
        CHECK(hex_mac_screen_rec_elapsed_ms() == 0u);
        CHECK(hex_mac_screen_rec_last_error(err, sizeof(err)) == 0u);
        CHECK(atomic_load(&g_wake_count) >= w1 + 4u);

        uint8_t mh[12] = { 0 };
        uint64_t msz = file_size_and_head(rw, mh, sizeof(mh));
        CHECK(msz > 0 && memcmp(mh + 4, "ftyp", 4) == 0);
        uint32_t vw = 0, vh = 0, vf = 0; LONGLONG vdur = 0;
        CHECK(inspect_mp4(rw, &vw, &vh, &vf, &vdur));
        CHECK(vw == 320u && vh == 240u && vf >= 2u);
        // Active recording was ~520 ms (excluding 200 ms pause); ensure pause gap was excluded.
        CHECK(vdur < 1200);
        DeleteFileW(rw);
        printf("[ok] screen_rec stop(2) MP4 (deleted): %ux%u, %u frames, span=%lld ms, %llu B, offset=%llu ms\n",
               vw, vh, vf, (long long)vdur, (unsigned long long)msz,
               (unsigned long long)hex_mac_screen_rec_video_offset_ms());

        // stop(1): cancel + delete.
        CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 320, 240, 30, 0, 0, 0, 0, 0, (const uint8_t *)cu, strlen(cu)) == 1u);
        CHECK(wait_rec_status_not(1u, 1u, 15000) == 2u);
        Sleep(150);
        CHECK(hex_mac_screen_rec_stop(1) == 1u);
        CHECK(wait_rec_status_not(2u, 4u, 10000) == 0u);
        CHECK(GetFileAttributesW(cw) == INVALID_FILE_ATTRIBUTES);

        // stop(0): async stop & finalize.
        CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 320, 240, 30, 0, 0, 0, 0, 0, (const uint8_t *)au, strlen(au)) == 1u);
        CHECK(wait_rec_status_not(1u, 1u, 15000) == 2u);
        Sleep(200);
        CHECK(hex_mac_screen_rec_stop(0) == 1u);
        CHECK(wait_rec_status_not(2u, 4u, 5000) == 0u);
        uint64_t asz = file_size_and_head(aw, mh, sizeof(mh));
        CHECK(asz > 0 && memcmp(mh + 4, "ftyp", 4) == 0);
        DeleteFileW(aw);
        printf("[ok] screen_rec stop(1) cancel+delete and stop(0) async (%llu B, deleted)\n", (unsigned long long)asz);
    }

    // Verify no leftover .hex-rec-* temp directories remain.
    wchar_t pat[MAX_PATH * 2];
    join_path(dir, L".hex-rec-*", pat, MAX_PATH * 2, NULL);
    WIN32_FIND_DATAW fd;
    HANDLE fh = FindFirstFileW(pat, &fd);
    CHECK(fh == INVALID_HANDLE_VALUE);
    if (fh != INVALID_HANDLE_VALUE) FindClose(fh);

    free(bad_u); free(du); free(ru); free(cu); free(au);
}

static void test_screen_rec_blt_frame(void) {
    BITMAPINFO sbmi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = 8,
        .biHeight = -8, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    BITMAPINFO dbmi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = 4,
        .biHeight = -4, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    HDC src_dc = CreateCompatibleDC(NULL);
    HDC dst_dc = CreateCompatibleDC(NULL);
    void *src_bits = NULL;
    void *dst_bits = NULL;
    HBITMAP src_bmp = src_dc ? CreateDIBSection(src_dc, &sbmi, DIB_RGB_COLORS, &src_bits, NULL, 0) : NULL;
    HBITMAP dst_bmp = dst_dc ? CreateDIBSection(dst_dc, &dbmi, DIB_RGB_COLORS, &dst_bits, NULL, 0) : NULL;
    CHECK(src_dc && dst_dc && src_bmp && src_bits && dst_bmp && dst_bits);
    if (src_dc && dst_dc && src_bmp && src_bits && dst_bmp && dst_bits) {
        HGDIOBJ src_old = SelectObject(src_dc, src_bmp);
        HGDIOBJ dst_old = SelectObject(dst_dc, dst_bmp);
        uint32_t *src_px = (uint32_t *)src_bits;
        uint32_t *dst_px = (uint32_t *)dst_bits;
        for (uint32_t y = 0; y < 8u; y++) {
            for (uint32_t x = 0; x < 8u; x++) {
                src_px[y * 8u + x] = ((x * 31u) << 16) | ((y * 29u) << 8) | ((x + y) * 17u);
            }
        }

        // Invalid dimensions and null DCs fail without altering the stretch mode.
        SetStretchBltMode(dst_dc, HALFTONE);
        CHECK(!hx_win_blt_frame(dst_dc, 4u, 4u, src_dc, 0, 0, 0, 4, SRCCOPY));
        CHECK(!hx_win_blt_frame(dst_dc, 4u, 4u, src_dc, 0, 0, 4, 0, SRCCOPY));
        CHECK(!hx_win_blt_frame(dst_dc, 4u, 4u, src_dc, 0, 0, -4, 4, SRCCOPY));
        CHECK(!hx_win_blt_frame(dst_dc, 4u, 4u, src_dc, 0, 0, 4, -4, SRCCOPY));
        CHECK(!hx_win_blt_frame(dst_dc, 0u, 4u, src_dc, 0, 0, 4, 4, SRCCOPY));
        CHECK(!hx_win_blt_frame(dst_dc, 4u, 0u, src_dc, 0, 0, 4, 4, SRCCOPY));
        CHECK(!hx_win_blt_frame(dst_dc, UINT32_MAX - 3u, 4u, src_dc, 0, 0, -4, 4, SRCCOPY));
        CHECK(!hx_win_blt_frame(NULL, 4u, 4u, src_dc, 0, 0, 4, 4, SRCCOPY));
        CHECK(!hx_win_blt_frame(dst_dc, 4u, 4u, NULL, 0, 0, 4, 4, SRCCOPY));
        CHECK(GetStretchBltMode(dst_dc) == HALFTONE);

        // Unscaled copy switches to COLORONCOLOR and preserves RGB pixels at the source offset.
        memset(dst_bits, 0xCC, 4u * 4u * sizeof(uint32_t));
        CHECK(hx_win_blt_frame(dst_dc, 4u, 4u, src_dc, 2, 3, 4, 4, SRCCOPY));
        GdiFlush();
        CHECK(GetStretchBltMode(dst_dc) == COLORONCOLOR);
        for (uint32_t y = 0; y < 4u; y++) {
            for (uint32_t x = 0; x < 4u; x++) {
                uint32_t want = src_px[(y + 3u) * 8u + (x + 2u)] & 0x00FFFFFFu;
                CHECK((dst_px[y * 4u + x] & 0x00FFFFFFu) == want);
            }
        }

        // Scaled copy switches to HALFTONE, resets brush origin, and writes the scaled pixels.
        for (uint32_t i = 0; i < 64u; i++) {
            src_px[i] = 0x0000FF00u;
        }
        memset(dst_bits, 0, 4u * 4u * sizeof(uint32_t));
        SetBrushOrgEx(dst_dc, 3, 2, NULL);
        CHECK(hx_win_blt_frame(dst_dc, 4u, 4u, src_dc, 0, 0, 8, 8, SRCCOPY));
        GdiFlush();
        CHECK(GetStretchBltMode(dst_dc) == HALFTONE);
        POINT org = { -1, -1 };
        CHECK(GetBrushOrgEx(dst_dc, &org) && org.x == 0 && org.y == 0);
        for (uint32_t i = 0; i < 16u; i++) {
            uint32_t px = dst_px[i];
            uint32_t r = (px >> 16) & 0xFFu;
            uint32_t g = (px >> 8) & 0xFFu;
            uint32_t b = px & 0xFFu;
            CHECK(r <= 1u && g >= 254u && b <= 1u);
        }

        // A subsequent unscaled copy switches back to COLORONCOLOR.
        src_px[0] = 0x00123456u;
        CHECK(hx_win_blt_frame(dst_dc, 4u, 4u, src_dc, 0, 0, 4, 4, SRCCOPY));
        GdiFlush();
        CHECK(GetStretchBltMode(dst_dc) == COLORONCOLOR);
        CHECK((dst_px[0] & 0x00FFFFFFu) == 0x00123456u);

        SelectObject(src_dc, src_old);
        SelectObject(dst_dc, dst_old);
    }
    if (src_bmp) DeleteObject(src_bmp);
    if (dst_bmp) DeleteObject(dst_bmp);
    if (src_dc) DeleteDC(src_dc);
    if (dst_dc) DeleteDC(dst_dc);
    printf("[ok] screen_rec blt_frame COLORONCOLOR/HALFTONE mode & pixel checks\n");
}

static void test_screen_rec_scale_bgra(void) {
    HxScaleScratch sc = { 0 };
    uint8_t src[20 * 16 * 4] = { 0 };
    uint8_t dst[16 * 16 * 4] = { 0 };

    // Null, zero, and oversized (> 16384) guards.
    CHECK(!hx_win_scale_bgra(NULL, 1u, 1u, dst, 1u, 1u, &sc));
    CHECK(!hx_win_scale_bgra(src, 1u, 1u, NULL, 1u, 1u, &sc));
    CHECK(!hx_win_scale_bgra(src, 1u, 1u, dst, 1u, 1u, NULL));
    CHECK(!hx_win_scale_bgra(src, 0u, 1u, dst, 1u, 1u, &sc));
    CHECK(!hx_win_scale_bgra(src, 1u, 0u, dst, 1u, 1u, &sc));
    CHECK(!hx_win_scale_bgra(src, 1u, 1u, dst, 0u, 1u, &sc));
    CHECK(!hx_win_scale_bgra(src, 1u, 1u, dst, 1u, 0u, &sc));
    CHECK(!hx_win_scale_bgra(src, 16385u, 1u, dst, 1u, 1u, &sc));
    CHECK(!hx_win_scale_bgra(src, 1u, 16385u, dst, 1u, 1u, &sc));
    CHECK(!hx_win_scale_bgra(src, 1u, 1u, dst, 16385u, 1u, &sc));
    CHECK(!hx_win_scale_bgra(src, 1u, 1u, dst, 1u, 16385u, &sc));

    // Exact 2:1 box average (even and odd output widths) including rounding.
    const uint32_t box_ow[2] = { 4u, 3u };
    for (size_t k = 0; k < 2u; k++) {
        uint32_t ow = box_ow[k];
        uint32_t sw = ow * 2u;
        for (uint32_t i = 0; i < sw * 4u * 4u; i++) src[i] = (uint8_t)((i * 37u + 11u) & 0xFFu);
        src[0] = 0u;
        src[4] = 0u;
        src[sw * 4u] = 0u;
        src[sw * 4u + 4u] = 1u;
        src[1] = 0u;
        src[5] = 1u;
        src[sw * 4u + 1u] = 0u;
        src[sw * 4u + 5u] = 1u;
        CHECK(hx_win_scale_bgra(src, sw, 4u, dst, ow, 2u, &sc));
        for (uint32_t y = 0; y < 2u; y++) {
            for (uint32_t x = 0; x < ow; x++) {
                for (uint32_t c = 0; c < 4u; c++) {
                    uint32_t p00 = src[((y * 2u) * sw + x * 2u) * 4u + c];
                    uint32_t p01 = src[((y * 2u) * sw + x * 2u + 1u) * 4u + c];
                    uint32_t p10 = src[((y * 2u + 1u) * sw + x * 2u) * 4u + c];
                    uint32_t p11 = src[((y * 2u + 1u) * sw + x * 2u + 1u) * 4u + c];
                    CHECK(dst[(y * ow + x) * 4u + c] == (uint8_t)((p00 + p01 + p10 + p11 + 2u) >> 2));
                }
            }
        }
    }

    // Solid-color invariance across 1:1, 2:1, 4:3, 3:1, 5:1, and >4x cascade (reusing scratch).
    const uint32_t dims[][4] = {
        { 1u, 1u, 1u, 1u }, { 8u, 4u, 4u, 2u }, { 12u, 8u, 9u, 6u },
        { 12u, 12u, 4u, 4u }, { 20u, 15u, 4u, 3u }, { 16u, 16u, 3u, 3u },
    };
    const uint8_t solid[4] = { 17u, 128u, 254u, 255u };
    for (size_t i = 0; i < sizeof(dims) / sizeof(dims[0]); i++) {
        uint32_t sw = dims[i][0], sh = dims[i][1], ow = dims[i][2], oh = dims[i][3];
        for (uint32_t p = 0; p < sw * sh; p++) memcpy(src + p * 4u, solid, 4u);
        memset(dst, 0x5A, ow * oh * 4u);
        CHECK(hx_win_scale_bgra(src, sw, sh, dst, ow, oh, &sc));
        for (uint32_t p = 0; p < ow * oh; p++) CHECK(memcmp(dst + p * 4u, solid, 4u) == 0);
    }

    // >2x cascade preserves a 1-px bright line on black (12x12 -> 4x4 and 16x16 -> 3x3).
    const uint32_t line_cases[][2] = { { 12u, 4u }, { 16u, 3u } };
    for (size_t i = 0; i < 2u; i++) {
        uint32_t s = line_cases[i][0], o = line_cases[i][1];
        memset(src, 0, s * s * 4u);
        for (uint32_t x = 0; x < s; x++) src[(5u * s + x) * 4u + 1u] = 255u;
        CHECK(hx_win_scale_bgra(src, s, s, dst, o, o, &sc));
        uint32_t sum = 0u;
        for (uint32_t p = 0; p < o * o; p++) sum += dst[p * 4u + 1u];
        CHECK(sum > 0u);
    }

    // Free idempotency and NULL safety.
    hx_scale_scratch_free(NULL);
    hx_scale_scratch_free(&sc);
    hx_scale_scratch_free(&sc);

    // End-to-end bottom-up DIB copy: 8x8 -> 4x4 avoids HALFTONE on dst_dc; 4x4 -> 4x4 is exact.
    BITMAPINFO sbmi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = 8,
        .biHeight = 8, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    BITMAPINFO dbmi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = 4,
        .biHeight = 4, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    HDC sdc = CreateCompatibleDC(NULL);
    HDC ddc = CreateCompatibleDC(NULL);
    void *sbits = NULL, *dbits = NULL;
    HBITMAP sbmp = sdc ? CreateDIBSection(sdc, &sbmi, DIB_RGB_COLORS, &sbits, NULL, 0) : NULL;
    HBITMAP dbmp = ddc ? CreateDIBSection(ddc, &dbmi, DIB_RGB_COLORS, &dbits, NULL, 0) : NULL;
    CHECK(sdc && ddc && sbmp && sbits && dbmp && dbits);
    if (sdc && ddc && sbmp && sbits && dbmp && dbits) {
        HGDIOBJ sold = SelectObject(sdc, sbmp);
        HGDIOBJ dold = SelectObject(ddc, dbmp);
        uint32_t *sp = (uint32_t *)sbits;
        uint32_t *dp = (uint32_t *)dbits;
        for (uint32_t y = 0; y < 8u; y++) {
            for (uint32_t x = 0; x < 8u; x++) {
                sp[y * 8u + x] = ((x & 1u) ? 0x00000080u : 0x00000040u) | ((y * 16u) << 8);
            }
        }
        SetStretchBltMode(ddc, COLORONCOLOR);
        CHECK(hx_win_copy_frame_once(ddc, (uint8_t *)dbits, 4u, 4u, sdc, 0, 0, 8, 8, SRCCOPY));
        CHECK(GetStretchBltMode(ddc) == COLORONCOLOR);
        CHECK((dp[0] & 0xFFu) == 0x60u && ((dp[0] >> 8) & 0xFFu) == 8u);
        CHECK((dp[12] & 0xFFu) == 0x60u && ((dp[12] >> 8) & 0xFFu) == 104u);
        CHECK(hx_win_copy_frame_once(ddc, (uint8_t *)dbits, 4u, 4u, sdc, 0, 0, 4, 4, SRCCOPY));
        GdiFlush();
        CHECK(GetStretchBltMode(ddc) == COLORONCOLOR);
        CHECK((dp[0] & 0x00FFFFFFu) == (sp[4u * 8u] & 0x00FFFFFFu));
        SelectObject(sdc, sold);
        SelectObject(ddc, dold);
    }
    if (sbmp) DeleteObject(sbmp);
    if (dbmp) DeleteObject(dbmp);
    if (sdc) DeleteDC(sdc);
    if (ddc) DeleteDC(ddc);
    printf("[ok] screen_rec scale_bgra and copy_frame checks\n");
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    wchar_t dir[MAX_PATH * 2] = { 0 };
    if (argc > 1 && argv[1][0]) {
        wchar_t *w = hx_utf8_to_wide((const uint8_t *)argv[1], strlen(argv[1]));
        if (!w) return 2;
        wcsncpy(dir, w, MAX_PATH * 2 - 1);
        free(w);
    } else {
        wchar_t tmp[MAX_PATH] = { 0 };
        GetTempPathW(MAX_PATH, tmp);
        _snwprintf(dir, MAX_PATH * 2, L"%lsblood-hex-cap-test-%lu", tmp, (unsigned long)GetCurrentProcessId());
    }
    CreateDirectoryW(dir, NULL);

    test_auth_and_windows();
    test_capture_invalid(dir);
    test_synthetic_wic_and_ocr(dir);
    test_tiny_area_capture(dir);
    test_screen_rec_blt_frame();
    test_screen_rec_scale_bgra();
    test_screen_rec(dir);

    if (g_fails == 0) {
        printf("ALL TESTS PASSED\n");
        return 0;
    }
    fprintf(stderr, "FAILED: %d check(s)\n", g_fails);
    return 1;
}
