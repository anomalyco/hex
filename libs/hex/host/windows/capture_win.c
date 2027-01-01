// Windows screen capture (GDI BitBlt / PrintWindow + WIC PNG/JPEG + clipboard)
// and native WinRT OCR (Windows.Media.Ocr.OcrEngine).
#include "win_util.h"
#include <dwmapi.h>
#include <shlobj_core.h>
#include <wincodec.h>
#include <roapi.h>
#include <winstring.h>
#include <windows.media.ocr.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef PW_RENDERFULLCONTENT
#define PW_RENDERFULLCONTENT 0x00000002u
#endif
#define HX_CAP_MAX_DIM       32768u
#define HX_CAP_MAX_PIXELS    (64ull * 1024ull * 1024ull)
#define HX_CAP_MAX_ENC_BYTES (128ull * 1024ull * 1024ull)
#define HX_OCR_WAIT_MS       8000u
#define HX_OCR_JOB_WAIT_MS   10000u
#define HX_REL(p) do { if (p) { (p)->lpVtbl->Release(p); (p) = NULL; } } while (0)

// MemoryBuffer.h exposes IMemoryBufferByteAccess only to C++.
typedef struct HxMemByteAccess HxMemByteAccess;
struct HxMemByteAccess {
    const struct {
        HRESULT (STDMETHODCALLTYPE *QueryInterface)(HxMemByteAccess *, REFIID, void **);
        ULONG   (STDMETHODCALLTYPE *AddRef)(HxMemByteAccess *);
        ULONG   (STDMETHODCALLTYPE *Release)(HxMemByteAccess *);
        HRESULT (STDMETHODCALLTYPE *GetBuffer)(HxMemByteAccess *, BYTE **, UINT32 *);
    } *lpVtbl;
};

// Internal-linkage WinRT IIDs (avoids windowsapp.lib and duplicate external GUIDs).
static const GUID kIID_OcrStatics = { 0x5bffa85a, 0x3384, 0x3540, { 0x99, 0x40, 0x69, 0x91, 0x20, 0xd4, 0x28, 0xa8 } };
static const GUID kIID_OcrHandler = { 0x989c1371, 0x444a, 0x5e7e, { 0xb1, 0x97, 0x9e, 0xaa, 0xf9, 0xd2, 0x82, 0x9a } };
static const GUID kIID_SbmpFac    = { 0xc99feb69, 0x2d62, 0x4d47, { 0xa6, 0xb3, 0x4f, 0xdb, 0x6a, 0x07, 0xfd, 0xf8 } };
static const GUID kIID_MemBuf     = { 0xfbc4dd2a, 0x245b, 0x11e4, { 0xaf, 0x98, 0x68, 0x94, 0x23, 0x26, 0x0c, 0xf8 } };
static const GUID kIID_MemAccess  = { 0x5b0d3235, 0x4dba, 0x4d44, { 0x86, 0x5e, 0x8f, 0x1d, 0x0e, 0x4f, 0xd0, 0x4d } };
static const GUID kIID_Closable   = { 0x30d5a829, 0x7fa4, 0x4026, { 0x83, 0xbb, 0xd7, 0x5b, 0xae, 0x4e, 0xa9, 0x9e } };
static const GUID kIID_AsyncInfo  = { 0x00000036, 0x0000, 0x0000, { 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 } };
static const GUID kIID_Agile      = { 0x94ea2b94, 0xe9cc, 0x49e0, { 0xc0, 0xff, 0xee, 0x64, 0xca, 0x8f, 0x5b, 0x90 } };

typedef __x_ABI_CWindows_CMedia_COcr_CIOcrEngineStatics HxIOcrStatics;
typedef __x_ABI_CWindows_CMedia_COcr_CIOcrEngine HxIOcrEngine;
typedef __x_ABI_CWindows_CMedia_COcr_CIOcrResult HxIOcrResult;
typedef __x_ABI_CWindows_CMedia_COcr_CIOcrLine HxIOcrLine;
typedef __FIVectorView_1_Windows__CMedia__COcr__COcrLine HxIOcrLineVec;
typedef __FIVectorView_1_Windows__CGlobalization__CLanguage HxILangVec;
typedef __x_ABI_CWindows_CGlobalization_CILanguage HxILanguage;
typedef __FIAsyncOperation_1_Windows__CMedia__COcr__COcrResult HxIOcrOp;
typedef __FIAsyncOperationCompletedHandler_1_Windows__CMedia__COcr__COcrResult HxIOcrHandler;
typedef __FIAsyncOperationCompletedHandler_1_Windows__CMedia__COcr__COcrResultVtbl HxIOcrHandlerVtbl;
typedef __x_ABI_CWindows_CGraphics_CImaging_CISoftwareBitmapFactory HxISbmpFac;
typedef __x_ABI_CWindows_CGraphics_CImaging_CISoftwareBitmap HxISbmp;
typedef __x_ABI_CWindows_CGraphics_CImaging_CIBitmapBuffer HxIBmpBuf;
typedef __x_ABI_CWindows_CGraphics_CImaging_CBitmapPlaneDescription HxPlaneDesc;
typedef __x_ABI_CWindows_CFoundation_CIMemoryBuffer HxIMemBuf;
typedef __x_ABI_CWindows_CFoundation_CIMemoryBufferReference HxIMemRef;
typedef __x_ABI_CWindows_CFoundation_CIClosable HxIClosable;

typedef HRESULT (WINAPI *HxGetDpiFn)(HMONITOR, int, UINT *, UINT *);
static INIT_ONCE g_shcore_once = INIT_ONCE_STATIC_INIT;
static HxGetDpiFn g_get_dpi = NULL;
static _Atomic uint32_t g_tmp_seq = 0;

static BOOL CALLBACK hx_init_shcore(PINIT_ONCE o, PVOID p, PVOID *c) {
    (void)o; (void)p; (void)c;
    HMODULE m = LoadLibraryExW(L"shcore.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (m) { FARPROC fn = GetProcAddress(m, "GetDpiForMonitor"); memcpy(&g_get_dpi, &fn, sizeof(fn)); }
    return TRUE;
}

double hx_win_monitor_dpi(HMONITOR mon, HWND hwnd) {
    InitOnceExecuteOnce(&g_shcore_once, hx_init_shcore, NULL, NULL);
    UINT dx = 0, dy = 0;
    if (mon && g_get_dpi && SUCCEEDED(g_get_dpi(mon, 0, &dx, &dy)) && dx >= 48u && dx <= 960u) return (double)dx;
    UINT d = hwnd ? GetDpiForWindow(hwnd) : 0u;
    if (d < 48u || d > 960u) d = GetDpiForSystem();
    return (d >= 48u && d <= 960u) ? (double)d : 96.0;
}

static void hx_clean_tsv(char *s) {
    if (!s) return;
    size_t w = 0;
    for (size_t r = 0; s[r]; r++) if (s[r] != '\t' && s[r] != '\r' && s[r] != '\n') s[w++] = s[r];
    s[w] = '\0';
}

static bool hx_dims_valid(int64_t w, int64_t h) {
    return w > 0 && h > 0 && w <= HX_CAP_MAX_DIM && h <= HX_CAP_MAX_DIM && (uint64_t)w * (uint64_t)h <= HX_CAP_MAX_PIXELS;
}

static BITMAPINFO hx_bmi(uint32_t w, uint32_t h) {
    return (BITMAPINFO){ .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = (LONG)w,
        .biHeight = -(LONG)h, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
}

typedef struct { HDC sdc, mdc; HBITMAP bmp; HGDIOBJ old; void *bits; } HxDib;
static void hx_dib_close(HxDib *d) {
    if (d->mdc && d->old) SelectObject(d->mdc, d->old);
    if (d->bmp) DeleteObject(d->bmp);
    if (d->mdc) DeleteDC(d->mdc);
    if (d->sdc) ReleaseDC(NULL, d->sdc);
}
static bool hx_dib_open(HxDib *d, uint32_t w, uint32_t h) {
    *d = (HxDib){ 0 };
    BITMAPINFO bmi = hx_bmi(w, h);
    d->sdc = GetDC(NULL);
    d->mdc = d->sdc ? CreateCompatibleDC(d->sdc) : NULL;
    d->bmp = d->mdc ? CreateDIBSection(d->sdc, &bmi, DIB_RGB_COLORS, &d->bits, NULL, 0) : NULL;
    if (!d->bmp || !d->bits) { hx_dib_close(d); return false; }
    d->old = SelectObject(d->mdc, d->bmp);
    return true;
}

// Copies a sub-rect of a top-down 32bpp BGRA buffer and forces opaque alpha (0xFF).
static uint8_t *hx_copy_opaque(const uint8_t *src, uint32_t sw, uint32_t x0, uint32_t y0, uint32_t cw, uint32_t ch) {
    size_t px = (size_t)cw * ch;
    uint8_t *out = (uint8_t *)malloc(px * 4u);
    if (!out) return NULL;
    for (uint32_t r = 0; r < ch; r++)
        memcpy(out + (size_t)r * cw * 4u, src + ((size_t)(y0 + r) * sw + x0) * 4u, (size_t)cw * 4u);
    for (size_t i = 0; i < px; i++) out[i * 4u + 3u] = 0xFFu;
    return out;
}

static uint8_t *hx_capture_rect(const RECT *rc, uint32_t *ow, uint32_t *oh) {
    int64_t iw = (int64_t)rc->right - rc->left, ih = (int64_t)rc->bottom - rc->top;
    HxDib d;
    if (!hx_dims_valid(iw, ih) || !hx_dib_open(&d, (uint32_t)iw, (uint32_t)ih)) return NULL;
    uint8_t *out = NULL;
    if (BitBlt(d.mdc, 0, 0, (int)iw, (int)ih, d.sdc, rc->left, rc->top, SRCCOPY | CAPTUREBLT)) {
        GdiFlush();
        if ((out = hx_copy_opaque((const uint8_t *)d.bits, (uint32_t)iw, 0, 0, (uint32_t)iw, (uint32_t)ih))) {
            *ow = (uint32_t)iw; *oh = (uint32_t)ih;
        }
    }
    hx_dib_close(&d);
    return out;
}

static uint8_t *hx_capture_window(HWND hwnd, uint32_t *ow, uint32_t *oh) {
    DWORD pid = 0;
    if (!hwnd || !IsWindow(hwnd) || IsIconic(hwnd)) return NULL;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid == 0 || pid == GetCurrentProcessId()) return NULL;
    RECT wr = { 0 }, er = { 0 };
    if (!GetWindowRect(hwnd, &wr)) return NULL;
    if (FAILED(DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &er, sizeof(er)))) er = wr;
    int64_t ww = (int64_t)wr.right - wr.left, wh = (int64_t)wr.bottom - wr.top;
    int64_t ew = (int64_t)er.right - er.left, eh = (int64_t)er.bottom - er.top;
    if (!hx_dims_valid(ew, eh)) return NULL;
    HxDib d;
    if (hx_dims_valid(ww, wh) && hx_dib_open(&d, (uint32_t)ww, (uint32_t)wh)) {
        uint8_t *out = NULL;
        if (PrintWindow(hwnd, d.mdc, PW_RENDERFULLCONTENT)) {
            GdiFlush();
            int64_t x0 = er.left > wr.left ? (int64_t)er.left - wr.left : 0;
            int64_t y0 = er.top > wr.top ? (int64_t)er.top - wr.top : 0;
            int64_t x1 = (int64_t)er.right - wr.left, y1 = (int64_t)er.bottom - wr.top;
            if (x1 > ww) x1 = ww;
            if (y1 > wh) y1 = wh;
            if (x1 > x0 && y1 > y0 &&
                (out = hx_copy_opaque((const uint8_t *)d.bits, (uint32_t)ww, (uint32_t)x0, (uint32_t)y0,
                                      (uint32_t)(x1 - x0), (uint32_t)(y1 - y0)))) {
                *ow = (uint32_t)(x1 - x0); *oh = (uint32_t)(y1 - y0);
            }
        }
        hx_dib_close(&d);
        if (out) return out;
    }
    return hx_capture_rect(&er, ow, oh);
}

static uint8_t *hx_scale_bgra(const uint8_t *src, uint32_t sw, uint32_t sh, uint32_t dw, uint32_t dh) {
    HxDib d;
    if (!src || !hx_dims_valid(dw, dh) || !hx_dib_open(&d, dw, dh)) return NULL;
    BITMAPINFO sbmi = hx_bmi(sw, sh);
    SetStretchBltMode(d.mdc, HALFTONE);
    SetBrushOrgEx(d.mdc, 0, 0, NULL);
    int r = StretchDIBits(d.mdc, 0, 0, (int)dw, (int)dh, 0, 0, (int)sw, (int)sh, src, &sbmi, DIB_RGB_COLORS, SRCCOPY);
    uint8_t *out = NULL;
    if (r != (int)GDI_ERROR && r > 0) { GdiFlush(); out = hx_copy_opaque((const uint8_t *)d.bits, dw, 0, 0, dw, dh); }
    hx_dib_close(&d);
    return out;
}

static uint8_t *hx_capture_image(uint64_t mode, uint64_t id, double x, double y, double w, double h,
                                 uint64_t scale_1x, uint32_t *ow, uint32_t *oh, double *odpi) {
    if (mode > 2u || !hex_mac_screen_cap_auth()) return NULL;
    uint8_t *bgra = NULL; uint32_t pw = 0, ph = 0; HMONITOR mon = NULL; HWND hwnd = NULL;
    if (mode == 1u) {
        if (!id) return NULL;
        hwnd = (HWND)(uintptr_t)id;
        if (!(bgra = hx_capture_window(hwnd, &pw, &ph))) return NULL;
        mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    } else if (mode == 0u) {
        RECT rc = { 0 };
        if (id) { if (!(mon = hx_win_monitor_by_id(id, &rc))) return NULL; }
        else {
            MONITORINFO mi = { .cbSize = sizeof(mi) };
            mon = MonitorFromPoint((POINT){ 0, 0 }, MONITOR_DEFAULTTOPRIMARY);
            if (!mon || !GetMonitorInfoW(mon, &mi)) return NULL;
            rc = mi.rcMonitor;
        }
        bgra = hx_capture_rect(&rc, &pw, &ph);
    } else {
        if (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h) || w <= 0.0 || h <= 0.0 ||
            fabs(x) > 1e7 || fabs(y) > 1e7 || w > 1e7 || h > 1e7) return NULL;
        RECT req = { (LONG)llround(x), (LONG)llround(y), (LONG)llround(x + w), (LONG)llround(y + h) };
        RECT b = { 0 }, clip = { 0 };
        if (id) { if (!(mon = hx_win_monitor_by_id(id, &b))) return NULL; }
        else {
            int vx = GetSystemMetrics(SM_XVIRTUALSCREEN), vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            b = (RECT){ vx, vy, vx + GetSystemMetrics(SM_CXVIRTUALSCREEN), vy + GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        }
        if (!IntersectRect(&clip, &req, &b)) return NULL;
        if (!mon) mon = MonitorFromRect(&clip, MONITOR_DEFAULTTONEAREST);
        bgra = hx_capture_rect(&clip, &pw, &ph);
    }
    if (!bgra) return NULL;
    double dpi = hx_win_monitor_dpi(mon, hwnd);
    if (scale_1x && dpi > 96.5) {
        uint32_t dw = (uint32_t)fmax(1.0, (double)llround((double)pw * 96.0 / dpi));
        uint32_t dh = (uint32_t)fmax(1.0, (double)llround((double)ph * 96.0 / dpi));
        if (dw != pw || dh != ph) {
            uint8_t *sc = hx_scale_bgra(bgra, pw, ph, dw, dh);
            free(bgra);
            if (!sc) return NULL;
            bgra = sc; pw = dw; ph = dh;
        }
    }
    *ow = pw; *oh = ph;
    if (odpi) *odpi = scale_1x ? 96.0 : dpi;
    return bgra;
}

// Encodes top-down 32bpp BGRA into PNG or JPEG via WIC (caller frees *out_buf).
// Internal hx_win_ helper exposed for standalone unit tests (not a hex_mac_* export).
bool hx_win_encode_bgra(const uint8_t *bgra, uint32_t w, uint32_t h, bool jpeg,
                        double quality, double dpi, uint8_t **out_buf, size_t *out_len) {
    if (!bgra || !out_buf || !out_len || !hx_dims_valid(w, h)) return false;
    *out_buf = NULL; *out_len = 0;
    HRESULT co = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(co) && co != RPC_E_CHANGED_MODE) return false;
    IWICImagingFactory *fac = NULL; IStream *stream = NULL; IWICBitmapEncoder *enc = NULL;
    IWICBitmapFrameEncode *frame = NULL; IPropertyBag2 *props = NULL; IWICBitmap *wbmp = NULL;
    bool ok = false;
    const GUID *ct = jpeg ? &GUID_ContainerFormatJpeg : &GUID_ContainerFormatPng;
    size_t bytes = (size_t)w * h * 4u;
    if (bytes > (size_t)UINT_MAX ||
        FAILED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
                                &IID_IWICImagingFactory, (void **)&fac)) ||
        FAILED(CreateStreamOnHGlobal(NULL, TRUE, &stream)) ||
        FAILED(IWICImagingFactory_CreateEncoder(fac, ct, NULL, &enc)) ||
        FAILED(IWICBitmapEncoder_Initialize(enc, stream, WICBitmapEncoderNoCache)) ||
        FAILED(IWICBitmapEncoder_CreateNewFrame(enc, &frame, &props))) goto done;
    if (jpeg && props) {
        wchar_t name[] = L"ImageQuality";
        PROPBAG2 opt = { .pstrName = name };
        VARIANT var; memset(&var, 0, sizeof(var));
        var.vt = VT_R4; var.fltVal = (float)(isfinite(quality) ? fmin(1.0, fmax(0.1, quality)) : 0.1);
        (void)IPropertyBag2_Write(props, 1, &opt, &var);
    }
    double rdpi = (isfinite(dpi) && dpi >= 1.0) ? dpi : 96.0;
    WICPixelFormatGUID fmt = jpeg ? GUID_WICPixelFormat24bppBGR : GUID_WICPixelFormat32bppBGRA;
    STATSTG st = { 0 }; HGLOBAL hg = NULL;
    if (FAILED(IWICBitmapFrameEncode_Initialize(frame, props)) ||
        FAILED(IWICBitmapFrameEncode_SetSize(frame, w, h)) ||
        FAILED(IWICBitmapFrameEncode_SetResolution(frame, rdpi, rdpi)) ||
        FAILED(IWICBitmapFrameEncode_SetPixelFormat(frame, &fmt)) ||
        FAILED(IWICImagingFactory_CreateBitmapFromMemory(fac, w, h, &GUID_WICPixelFormat32bppBGRA,
                                                         w * 4u, (UINT)bytes, (BYTE *)bgra, &wbmp)) ||
        FAILED(IWICBitmapFrameEncode_WriteSource(frame, (IWICBitmapSource *)wbmp, NULL)) ||
        FAILED(IWICBitmapFrameEncode_Commit(frame)) || FAILED(IWICBitmapEncoder_Commit(enc)) ||
        FAILED(IStream_Stat(stream, &st, STATFLAG_NONAME)) ||
        st.cbSize.QuadPart == 0 || st.cbSize.QuadPart > HX_CAP_MAX_ENC_BYTES ||
        FAILED(GetHGlobalFromStream(stream, &hg)) || !hg) goto done;
    size_t sz = (size_t)st.cbSize.QuadPart;
    const void *ptr = GlobalLock(hg);
    if (ptr) {
        if ((*out_buf = (uint8_t *)malloc(sz))) { memcpy(*out_buf, ptr, sz); *out_len = sz; ok = true; }
        GlobalUnlock(hg);
    }
done:
    HX_REL(wbmp); HX_REL(props); HX_REL(frame); HX_REL(enc); HX_REL(stream); HX_REL(fac);
    if (co == S_OK || co == S_FALSE) CoUninitialize();
    return ok;
}

bool hx_win_mkdirs(const wchar_t *dir) {
    size_t cut = wcslen(dir);
    while (cut > 0 && (dir[cut - 1u] == L'\\' || dir[cut - 1u] == L'/')) cut--;
    if (!cut || (cut == 1 && dir[0] == L'.') || (cut == 2 && dir[1] == L':')) return true;
    wchar_t *buf = (wchar_t *)malloc((cut + 1u) * sizeof(wchar_t));
    if (!buf) return false;
    memcpy(buf, dir, cut * sizeof(wchar_t)); buf[cut] = L'\0';
    size_t i = (cut >= 2 && buf[1] == L':') ? 3u : 0u;
    if (cut >= 2 && buf[0] == L'\\' && buf[1] == L'\\') {
        i = 2u; for (int sl = 0; i < cut && sl < 2; ) if (buf[i++] == L'\\') sl++;
    }
    bool ok = true;
    for (; i <= cut && ok; i++) {
        if (i != cut && buf[i] != L'\\' && buf[i] != L'/') continue;
        wchar_t sv = buf[i]; buf[i] = L'\0';
        if (buf[0] && !CreateDirectoryW(buf, NULL) && GetLastError() != ERROR_ALREADY_EXISTS) {
            DWORD a = GetFileAttributesW(buf);
            ok = (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0);
        }
        buf[i] = sv;
    }
    free(buf);
    return ok;
}
static bool hx_mkdirs_parent(const wchar_t *path) {
    size_t cut = wcslen(path);
    while (cut > 0 && path[cut - 1u] != L'\\' && path[cut - 1u] != L'/') cut--;
    if (!cut) return true;
    wchar_t *p = (wchar_t *)malloc((cut + 1u) * sizeof(wchar_t));
    if (!p) return false;
    memcpy(p, path, cut * sizeof(wchar_t)); p[cut] = L'\0';
    bool ok = hx_win_mkdirs(p);
    free(p);
    return ok;
}

static bool hx_write_atomic(const wchar_t *dst_w, const uint8_t *dst_u8, uint64_t dst_len,
                            const uint8_t *data, size_t len) {
    DWORD a = GetFileAttributesW(dst_w);
    if (a != INVALID_FILE_ATTRIBUTES &&
        (a & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE))) return false;
    if (hex_mac_win_is_reparse(dst_u8, dst_len) || !hx_mkdirs_parent(dst_w)) return false;
    size_t cap = wcslen(dst_w) + 64u;
    wchar_t *tw = (wchar_t *)malloc(cap * sizeof(wchar_t));
    if (!tw) return false;
    HANDLE fh = INVALID_HANDLE_VALUE;
    for (int i = 0; i < 16; i++) {
        uint32_t seq = atomic_fetch_add_explicit(&g_tmp_seq, 1u, memory_order_relaxed);
        _snwprintf(tw, cap, L"%ls.%lu.%lu.%u.tmp", dst_w, (unsigned long)GetCurrentProcessId(),
                   (unsigned long)GetCurrentThreadId(), (unsigned)seq);
        tw[cap - 1u] = L'\0';
        fh = CreateFileW(tw, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
        if (fh != INVALID_HANDLE_VALUE || GetLastError() != ERROR_FILE_EXISTS) break;
    }
    if (fh == INVALID_HANDLE_VALUE) { free(tw); return false; }
    bool wrote = true;
    for (size_t off = 0; off < len && wrote; ) {
        DWORD ch = (len - off > 0x4000000u) ? 0x4000000u : (DWORD)(len - off), n = 0;
        wrote = WriteFile(fh, data + off, ch, &n, NULL) && n > 0;
        off += n;
    }
    if (wrote) wrote = (FlushFileBuffers(fh) != 0);
    CloseHandle(fh);
    bool ok = false;
    char *tu = wrote ? hx_wide_to_utf8(tw) : NULL;
    if (tu) {
        uint64_t tl = (uint64_t)strlen(tu);
        (void)hex_mac_win_chmod_private((const uint8_t *)tu, tl);
        ok = hex_mac_win_replace_file((const uint8_t *)tu, tl, dst_u8, dst_len, 0u) != 0u;
        free(tu);
    }
    if (!ok) DeleteFileW(tw);
    free(tw);
    return ok;
}

static bool hx_clip_put(UINT fmt, const void *data, size_t len) {
    HGLOBAL hg = (fmt && data && len) ? GlobalAlloc(GMEM_MOVEABLE, len) : NULL;
    void *dst = hg ? GlobalLock(hg) : NULL;
    if (!dst) { if (hg) GlobalFree(hg); return false; }
    memcpy(dst, data, len); GlobalUnlock(hg);
    if (!SetClipboardData(fmt, hg)) { GlobalFree(hg); return false; }
    return true;
}

static bool hx_copy_clip(const uint8_t *bgra, uint32_t w, uint32_t h, const uint8_t *enc,
                         size_t enc_len, bool jpeg, const wchar_t *saved) {
    bool opened = false;
    for (int i = 0; i < 20 && !(opened = (OpenClipboard(NULL) != 0)); i++) Sleep(15);
    if (!opened) return false;
    EmptyClipboard();
    bool any = hx_clip_put(RegisterClipboardFormatW(jpeg ? L"image/jpeg" : L"PNG"), enc, enc_len);
    size_t row = (size_t)w * 4u, pix = row * h;
    HGLOBAL hg = (pix <= HX_CAP_MAX_ENC_BYTES) ? GlobalAlloc(GMEM_MOVEABLE, sizeof(BITMAPV5HEADER) + pix) : NULL;
    uint8_t *dst = hg ? (uint8_t *)GlobalLock(hg) : NULL;
    if (dst) {
        BITMAPV5HEADER hdr = { .bV5Size = sizeof(hdr), .bV5Width = (LONG)w, .bV5Height = (LONG)h,
            .bV5Planes = 1, .bV5BitCount = 32, .bV5Compression = BI_BITFIELDS, .bV5SizeImage = (DWORD)pix,
            .bV5RedMask = 0x00FF0000u, .bV5GreenMask = 0x0000FF00u, .bV5BlueMask = 0x000000FFu,
            .bV5AlphaMask = 0xFF000000u, .bV5CSType = LCS_sRGB, .bV5Intent = LCS_GM_IMAGES };
        memcpy(dst, &hdr, sizeof(hdr));
        for (uint32_t y = 0; y < h; y++) memcpy(dst + sizeof(hdr) + (size_t)(h - 1u - y) * row, bgra + y * row, row);
        GlobalUnlock(hg);
        if (SetClipboardData(CF_DIBV5, hg)) any = true; else GlobalFree(hg);
    } else if (hg) GlobalFree(hg);
    DWORD need = (saved && saved[0]) ? GetFullPathNameW(saved, 0, NULL, NULL) : 0;
    if (need > 0 && need < 32768u) {
        uint8_t *drop = (uint8_t *)calloc(1, sizeof(DROPFILES) + ((size_t)need + 1u) * sizeof(wchar_t));
        if (drop) {
            *(DROPFILES *)drop = (DROPFILES){ .pFiles = (DWORD)sizeof(DROPFILES), .fWide = TRUE };
            DWORD got = GetFullPathNameW(saved, need, (wchar_t *)(drop + sizeof(DROPFILES)), NULL);
            if (got > 0 && got < need)
                (void)hx_clip_put(CF_HDROP, drop, sizeof(DROPFILES) + ((size_t)got + 2u) * sizeof(wchar_t));
            free(drop);
        }
    }
    CloseClipboard();
    return any;
}

// ---- WinRT OCR (Windows.Media.Ocr.OcrEngine) ----
typedef struct { const HxIOcrHandlerVtbl *lpVtbl; volatile LONG refs; HANDLE ev; _Atomic int status; } HxOcrWaiter;
static HRESULT STDMETHODCALLTYPE hx_ow_qi(HxIOcrHandler *s, REFIID r, void **ppv) {
    if (!ppv) return E_POINTER;
    if (IsEqualIID(r, &IID_IUnknown) || IsEqualIID(r, &kIID_Agile) || IsEqualIID(r, &kIID_OcrHandler)) {
        *ppv = s; InterlockedIncrement(&((HxOcrWaiter *)s)->refs); return S_OK;
    }
    *ppv = NULL; return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE hx_ow_add(HxIOcrHandler *s) { return (ULONG)InterlockedIncrement(&((HxOcrWaiter *)s)->refs); }
static ULONG STDMETHODCALLTYPE hx_ow_rel(HxIOcrHandler *s) {
    HxOcrWaiter *w = (HxOcrWaiter *)s; LONG n = InterlockedDecrement(&w->refs);
    if (n == 0) { if (w->ev) CloseHandle(w->ev); free(w); }
    return (ULONG)n;
}
static HRESULT STDMETHODCALLTYPE hx_ow_inv(HxIOcrHandler *s, HxIOcrOp *op, AsyncStatus st) {
    (void)op; HxOcrWaiter *w = (HxOcrWaiter *)s;
    atomic_store_explicit(&w->status, (int)st, memory_order_release); SetEvent(w->ev); return S_OK;
}
static const HxIOcrHandlerVtbl kOcrWaiterVtbl = { hx_ow_qi, hx_ow_add, hx_ow_rel, hx_ow_inv };

static bool hx_ro_factory(const wchar_t *cls, UINT32 len, REFIID iid, void **out) {
    HSTRING_HEADER hdr; HSTRING hs = NULL;
    return SUCCEEDED(WindowsCreateStringReference(cls, len, &hdr, &hs)) &&
           SUCCEEDED(RoGetActivationFactory(hs, iid, out)) && *out != NULL;
}
static void hx_winrt_close(IUnknown *obj) {
    HxIClosable *cl = NULL;
    if (obj && SUCCEEDED(IUnknown_QueryInterface(obj, &kIID_Closable, (void **)&cl)) && cl) {
        (void)cl->lpVtbl->Close(cl); cl->lpVtbl->Release(cl);
    }
}

static bool hx_ocr_make_sbmp(const uint8_t *bgra, uint32_t w, uint32_t h, HxISbmp **out) {
    static const wchar_t kCls[] = L"Windows.Graphics.Imaging.SoftwareBitmap";
    HxISbmpFac *fac = NULL; HxISbmp *sbmp = NULL; HxIBmpBuf *bbuf = NULL;
    HxIMemBuf *mbuf = NULL; HxIMemRef *mref = NULL; HxMemByteAccess *acc = NULL;
    HxPlaneDesc pl = { 0 }; BYTE *dst = NULL; UINT32 cap = 0; bool ok = false;
    if (!hx_ro_factory(kCls, (UINT32)(sizeof(kCls) / sizeof(kCls[0]) - 1u), &kIID_SbmpFac, (void **)&fac) ||
        FAILED(fac->lpVtbl->CreateWithAlpha(fac, BitmapPixelFormat_Bgra8, (INT32)w, (INT32)h,
                                            BitmapAlphaMode_Ignore, &sbmp)) || !sbmp ||
        FAILED(sbmp->lpVtbl->LockBuffer(sbmp, BitmapBufferAccessMode_Write, &bbuf)) || !bbuf ||
        FAILED(bbuf->lpVtbl->GetPlaneDescription(bbuf, 0, &pl)) || pl.StartIndex < 0 || pl.Stride < (INT32)(w * 4u) ||
        FAILED(bbuf->lpVtbl->QueryInterface(bbuf, &kIID_MemBuf, (void **)&mbuf)) || !mbuf ||
        FAILED(mbuf->lpVtbl->CreateReference(mbuf, &mref)) || !mref ||
        FAILED(mref->lpVtbl->QueryInterface(mref, &kIID_MemAccess, (void **)&acc)) || !acc ||
        FAILED(acc->lpVtbl->GetBuffer(acc, &dst, &cap)) || !dst) goto done;
    if ((uint64_t)pl.StartIndex + (uint64_t)(h - 1u) * (uint64_t)pl.Stride + (uint64_t)w * 4u > cap) goto done;
    for (uint32_t r = 0; r < h; r++)
        memcpy(dst + (size_t)pl.StartIndex + (size_t)r * (size_t)pl.Stride, bgra + (size_t)r * w * 4u, (size_t)w * 4u);
    ok = true;
done:
    HX_REL(acc);
    if (mref) { hx_winrt_close((IUnknown *)mref); HX_REL(mref); }
    HX_REL(mbuf);
    if (bbuf) { hx_winrt_close((IUnknown *)bbuf); HX_REL(bbuf); }
    HX_REL(fac);
    if (ok) *out = sbmp; else if (sbmp) { hx_winrt_close((IUnknown *)sbmp); HX_REL(sbmp); }
    return ok;
}

static bool hx_ocr_collect(HxIOcrResult *res, char **out_text, size_t *out_len) {
    HxIOcrLineVec *lines = NULL; UINT32 count = 0;
    if (FAILED(res->lpVtbl->get_Lines(res, &lines)) || !lines) return false;
    if (FAILED(lines->lpVtbl->get_Size(lines, &count))) { HX_REL(lines); return false; }
    char *buf = NULL; size_t len = 0, cap = 0; bool ok = true;
    for (UINT32 i = 0; i < count && ok; i++) {
        HxIOcrLine *ln = NULL; HSTRING hs = NULL;
        if (FAILED(lines->lpVtbl->GetAt(lines, i, &ln)) || !ln) continue;
        if (SUCCEEDED(ln->lpVtbl->get_Text(ln, &hs)) && hs) {
            UINT32 wl = 0; const wchar_t *ws = WindowsGetStringRawBuffer(hs, &wl);
            char *u8 = (ws && wl > 0) ? hx_wide_to_utf8(ws) : NULL;
            size_t ul = u8 ? strlen(u8) : 0;
            if (ul > 0) {
                size_t want = len + (len ? 1u : 0u) + ul + 1u;
                if (want > cap) {
                    size_t nc = cap ? cap * 2u : 256u;
                    while (nc < want) nc *= 2u;
                    char *nb = (char *)realloc(buf, nc);
                    if (!nb) ok = false; else { buf = nb; cap = nc; }
                }
                if (ok) { if (len) buf[len++] = '\n'; memcpy(buf + len, u8, ul); len += ul; buf[len] = '\0'; }
            }
            free(u8); WindowsDeleteString(hs);
        }
        HX_REL(ln);
    }
    HX_REL(lines);
    if (!ok) { free(buf); return false; }
    *out_text = buf; *out_len = len;
    return true;
}

typedef struct { volatile LONG refs; uint8_t *bgra; uint32_t w, h; HANDLE ev; char *text; size_t len; uint64_t st; } HxOcrJob;
static void hx_ocr_job_rel(HxOcrJob *j) {
    if (InterlockedDecrement(&j->refs) == 0) { free(j->bgra); free(j->text); if (j->ev) CloseHandle(j->ev); free(j); }
}

static DWORD WINAPI hx_ocr_worker(LPVOID param) {
    HxOcrJob *j = (HxOcrJob *)param; j->st = 4u;
    HRESULT ro = RoInitialize(RO_INIT_MULTITHREADED);
    if (FAILED(ro) && ro != RPC_E_CHANGED_MODE) goto finish;
    static const wchar_t kCls[] = L"Windows.Media.Ocr.OcrEngine";
    HxIOcrStatics *st = NULL; HxIOcrEngine *eng = NULL; HxISbmp *sbmp = NULL;
    HxIOcrOp *op = NULL; HxIOcrResult *res = NULL; HxOcrWaiter *wt = NULL; uint8_t *sc = NULL;
    if (!hx_ro_factory(kCls, (UINT32)(sizeof(kCls) / sizeof(kCls[0]) - 1u), &kIID_OcrStatics, (void **)&st)) goto cleanup;
    if (FAILED(st->lpVtbl->TryCreateFromUserProfileLanguages(st, &eng)) || !eng) {
        HxILangVec *ls = NULL; HxILanguage *lg = NULL; UINT32 n = 0;
        if (SUCCEEDED(st->lpVtbl->get_AvailableRecognizerLanguages(st, &ls)) && ls) {
            if (SUCCEEDED(ls->lpVtbl->get_Size(ls, &n)) && n > 0 && SUCCEEDED(ls->lpVtbl->GetAt(ls, 0, &lg)) && lg) {
                (void)st->lpVtbl->TryCreateFromLanguage(st, lg, &eng); HX_REL(lg);
            }
            HX_REL(ls);
        }
        if (!eng) goto cleanup;
    }
    const uint8_t *px = j->bgra; uint32_t pw = j->w, ph = j->h; UINT32 md = 0;
    if (SUCCEEDED(st->lpVtbl->get_MaxImageDimension(st, &md)) && md > 0 && (pw > md || ph > md)) {
        double s = fmin((double)md / pw, (double)md / ph);
        uint32_t dw = (uint32_t)fmax(1.0, floor(pw * s)), dh = (uint32_t)fmax(1.0, floor(ph * s));
        if (!(sc = hx_scale_bgra(px, pw, ph, dw, dh))) goto cleanup;
        px = sc; pw = dw; ph = dh;
    }
    if (!hx_ocr_make_sbmp(px, pw, ph, &sbmp) || FAILED(eng->lpVtbl->RecognizeAsync(eng, sbmp, &op)) || !op) goto cleanup;
    if (!(wt = (HxOcrWaiter *)calloc(1, sizeof(*wt)))) goto cleanup;
    wt->lpVtbl = &kOcrWaiterVtbl; wt->refs = 1; wt->ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    atomic_init(&wt->status, (int)Started);
    if (!wt->ev || FAILED(op->lpVtbl->put_Completed(op, (HxIOcrHandler *)wt))) goto cleanup;
    if (WaitForSingleObject(wt->ev, HX_OCR_WAIT_MS) != WAIT_OBJECT_0) {
        IAsyncInfo *info = NULL;
        if (SUCCEEDED(op->lpVtbl->QueryInterface(op, &kIID_AsyncInfo, (void **)&info)) && info) {
            (void)info->lpVtbl->Cancel(info); HX_REL(info);
        }
        goto cleanup;
    }
    if (atomic_load_explicit(&wt->status, memory_order_acquire) == (int)Completed &&
        SUCCEEDED(op->lpVtbl->GetResults(op, &res)) && res && hx_ocr_collect(res, &j->text, &j->len))
        j->st = j->len ? 1u : 0u;
cleanup:
    free(sc); HX_REL(res); HX_REL(op);
    if (wt) hx_ow_rel((HxIOcrHandler *)wt);
    if (sbmp) { hx_winrt_close((IUnknown *)sbmp); HX_REL(sbmp); }
    HX_REL(eng); HX_REL(st);
    if (ro == S_OK || ro == S_FALSE) RoUninitialize();
finish:
    SetEvent(j->ev); hx_ocr_job_rel(j); return 0;
}

// Runs WinRT OCR on top-down 32bpp BGRA on a bounded MTA worker thread.
// Internal hx_win_ helper exposed for standalone unit tests (not a hex_mac_* export).
uint64_t hx_win_ocr_bgra(const uint8_t *bgra, uint32_t w, uint32_t h,
                         uint8_t *out, uint64_t out_cap, uint64_t *status_out) {
    if (status_out) *status_out = 0u;
    if (!out || !out_cap) return 0u;
    if (!bgra || !hx_dims_valid(w, h)) { if (status_out) *status_out = 4u; return 0u; }
    size_t bytes = (size_t)w * h * 4u;
    HxOcrJob *j = (HxOcrJob *)calloc(1, sizeof(*j));
    if (!j) { if (status_out) *status_out = 4u; return 0u; }
    j->refs = 2; j->w = w; j->h = h; j->st = 4u;
    j->bgra = (uint8_t *)malloc(bytes); j->ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    HANDLE th = NULL;
    if (j->bgra && j->ev) { memcpy(j->bgra, bgra, bytes); th = CreateThread(NULL, 0, hx_ocr_worker, j, 0, NULL); }
    if (!th) { hx_ocr_job_rel(j); hx_ocr_job_rel(j); if (status_out) *status_out = 4u; return 0u; }
    CloseHandle(th);
    uint64_t wr = 0u, st = 4u;
    if (WaitForSingleObject(j->ev, HX_OCR_JOB_WAIT_MS) == WAIT_OBJECT_0) {
        st = j->st;
        if (st == 1u && j->text && j->len > 0) {
            uint64_t n = hex_utf8_safe_prefix(j->text, (uint64_t)j->len, out_cap);
            if (n > 0u) { memcpy(out, j->text, (size_t)n); wr = n; st = (n < j->len) ? 5u : 1u; }
            else st = 0u;
        }
    }
    hx_ocr_job_rel(j);
    if (status_out) *status_out = st;
    return wr;
}

// ---- Window enumeration & public hex_mac_* exports (5 symbols) ----
typedef struct { uint8_t *out; uint64_t cap, written; DWORD self_pid; HWND shell, desktop; } HxWinListCtx;

static BOOL CALLBACK hx_enum_win_cb(HWND hwnd, LPARAM lp) {
    HxWinListCtx *c = (HxWinListCtx *)lp;
    if (hwnd == c->shell || hwnd == c->desktop || !IsWindowVisible(hwnd) || IsIconic(hwnd)) return TRUE;
    DWORD pid = 0, cloaked = 0;
    GetWindowThreadProcessId(hwnd, &pid);
    if (!pid || pid == c->self_pid || (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW)) return TRUE;
    if (SUCCEEDED(DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &cloaked, sizeof(cloaked))) && cloaked) return TRUE;
    wchar_t cls[64] = { 0 };
    if (GetClassNameW(hwnd, cls, 64) > 0 && (!wcscmp(cls, L"Progman") || !wcscmp(cls, L"WorkerW") ||
        !wcscmp(cls, L"Shell_TrayWnd") || !wcscmp(cls, L"Shell_SecondaryTrayWnd"))) return TRUE;
    RECT rc = { 0 };
    if (FAILED(DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &rc, sizeof(rc))) && !GetWindowRect(hwnd, &rc))
        return TRUE;
    long long rw = (long long)rc.right - rc.left, rh = (long long)rc.bottom - rc.top;
    if (rw < 20 || rh < 20) return TRUE;
    char *owner = NULL;
    HANDLE proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (proc) {
        wchar_t exe[MAX_PATH * 2]; DWORD el = MAX_PATH * 2;
        if (QueryFullProcessImageNameW(proc, 0, exe, &el) && el > 0) {
            const wchar_t *base = exe;
            for (DWORD i = 0; i < el; i++) if (exe[i] == L'\\' || exe[i] == L'/') base = exe + i + 1;
            owner = hx_wide_to_utf8(base); hx_clean_tsv(owner);
        }
        CloseHandle(proc);
    }
    wchar_t tw[512] = { 0 }; (void)GetWindowTextW(hwnd, tw, 512);
    char *title = tw[0] ? hx_wide_to_utf8(tw) : NULL; hx_clean_tsv(title);
    char line[4096];
    int n = snprintf(line, sizeof(line), "%llu\t%lu\t%lld\t%lld\t%lld\t%lld\t%s\t%s\n",
                     (unsigned long long)(uintptr_t)hwnd, (unsigned long)pid,
                     (long long)rc.left, (long long)rc.top, rw, rh, owner ? owner : "", title ? title : "");
    free(owner); free(title);
    if (n <= 0 || (size_t)n >= sizeof(line)) return TRUE;
    if ((uint64_t)n > c->cap - c->written) return FALSE;
    memcpy(c->out + c->written, line, (size_t)n);
    c->written += (uint64_t)n;
    return TRUE;
}

uint64_t hex_mac_screen_cap_auth(void) {
    return (GetThreadDesktop(GetCurrentThreadId()) && GetDesktopWindow()) ? 2u : 0u;
}
uint64_t hex_mac_screen_cap_request_auth(void) { return hex_mac_screen_cap_auth() ? 1u : 0u; }

uint64_t hex_mac_screen_list_windows(uint8_t *out, uint64_t out_cap) {
    if (!out || !out_cap) return 0u;
    HxWinListCtx c = { out, out_cap, 0u, GetCurrentProcessId(), GetShellWindow(), GetDesktopWindow() };
    EnumWindows(hx_enum_win_cb, (LPARAM)&c);
    return c.written;
}

uint64_t hex_mac_screen_capture_png(uint64_t mode, uint64_t display_or_wid, double x, double y, double w, double h,
                                    uint64_t format_jpeg, uint64_t jpeg_quality, uint64_t scale_1x,
                                    uint64_t copy_clip, const uint8_t *out_path, uint64_t out_len) {
    if (mode > 2u || (out_len > 0u && !out_path)) return 0u;
    wchar_t *pw_str = NULL;
    if (out_path && out_len > 0u) {
        if (out_len > 4096u || memchr(out_path, 0, (size_t)out_len)) return 0u;
        if (!(pw_str = hx_utf8_to_wide(out_path, out_len)) || !pw_str[0]) { free(pw_str); return 0u; }
    }
    if (!pw_str && !copy_clip) return 0u;
    uint32_t pw = 0, ph = 0; double dpi = 96.0;
    uint8_t *bgra = hx_capture_image(mode, display_or_wid, x, y, w, h, scale_1x, &pw, &ph, &dpi);
    if (!bgra) { free(pw_str); return 0u; }
    bool jpeg = (format_jpeg != 0u); uint8_t *enc = NULL; size_t elen = 0;
    bool ok = hx_win_encode_bgra(bgra, pw, ph, jpeg, (double)jpeg_quality / 100.0, dpi, &enc, &elen);
    if (ok && pw_str) ok = hx_write_atomic(pw_str, out_path, out_len, enc, elen);
    if (ok && copy_clip) ok = hx_copy_clip(bgra, pw, ph, enc, elen, jpeg, pw_str);
    free(enc); free(bgra); free(pw_str);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_screen_ocr_area(uint64_t display_or_wid, double x, double y, double w, double h,
                                 uint8_t *out, uint64_t out_cap, uint64_t *status_out, uint64_t status_cap) {
    if (status_out && status_cap > 0u) status_out[0] = 0u;
    if (!out || !out_cap) return 0u;
    if (!hex_mac_screen_cap_auth()) { if (status_out && status_cap > 0u) status_out[0] = 2u; return 0u; }
    uint32_t pw = 0, ph = 0;
    uint8_t *bgra = hx_capture_image((w > 0.0 && h > 0.0) ? 2u : 0u, display_or_wid, x, y, w, h, 0u, &pw, &ph, NULL);
    if (!bgra) { if (status_out && status_cap > 0u) status_out[0] = hex_mac_screen_cap_auth() ? 3u : 2u; return 0u; }
    uint64_t st = 0u, n = hx_win_ocr_bgra(bgra, pw, ph, out, out_cap, &st);
    free(bgra);
    if (status_out && status_cap > 0u) status_out[0] = st;
    return n;
}
