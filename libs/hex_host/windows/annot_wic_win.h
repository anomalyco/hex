// Shared header-only C11 WIC image load, Fant scale, reparse-checked atomic PNG write,
// and bounded UTF-8 path/text helpers for annot_media_win.c and annot_overlay_win.c.
#ifndef HEX_ANNOT_WIC_WIN_H
#define HEX_ANNOT_WIC_WIN_H

#include "glass_win.h"
#include <wincodec.h>
#include <limits.h>
#include <stdio.h>

// Internal-linkage WIC GUIDs (never INITGUID) to avoid duplicate-symbol collisions.
static const GUID kAw_CLSID_WIC   = { 0xcacaf262, 0x9370, 0x4615, { 0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a } };
static const GUID kAw_IID_WIC     = { 0xec5ec8a9, 0xc395, 0x4314, { 0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70 } };
static const GUID kAw_WIC_PNG     = { 0x1b7cfaf4, 0x713f, 0x473c, { 0xbb, 0xcd, 0x61, 0x37, 0x42, 0x5f, 0xae, 0xaf } };
static const GUID kAw_WIC_32BGR   = { 0x6fddc324, 0x4e03, 0x4bfe, { 0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x0e } };
static const GUID kAw_WIC_32BGRA  = { 0x6fddc324, 0x4e03, 0x4bfe, { 0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x0f } };
static const GUID kAw_WIC_32PBGRA = { 0x6fddc324, 0x4e03, 0x4bfe, { 0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x10 } };

#define AW_MAX_PATH      4096u
#define AW_MAX_IN_DIM    16384u
#define AW_MAX_OUT_DIM   8192u
#define AW_MAX_PIXELS    (64ULL * 1024ULL * 1024ULL)
#define AW_MAX_PNG_BYTES (128ULL * 1024ULL * 1024ULL)
#define AW_BAD_ATTRS     (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE)
#define AW_REL(p)        do { if (p) { (p)->lpVtbl->Release(p); (p) = NULL; } } while (0)

typedef struct { uint8_t *px; uint32_t w, h; } AwImg; // top-down 32bpp PBGRA (or opaque BGRA)

static inline bool aw_enter_com(bool *uninit) {
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    *uninit = (hr == S_OK || hr == S_FALSE);
    return *uninit || hr == RPC_E_CHANGED_MODE;
}
static inline void aw_img_free(AwImg *im) {
    if (im) { free(im->px); im->px = NULL; im->w = im->h = 0; }
}
static inline bool aw_dims_ok(uint64_t w, uint64_t h, uint32_t max_dim) {
    return w > 0 && h > 0 && w <= max_dim && h <= max_dim && w * h <= AW_MAX_PIXELS;
}
static inline bool aw_valid_utf8(const uint8_t *b, uint64_t len) {
    if (len == 0) return true;
    if (!b || len > (uint64_t)INT_MAX) return false;
    return MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)b, (int)len, NULL, 0) > 0;
}
static inline wchar_t *aw_path_wide(const uint8_t *b, uint64_t len) {
    if (!b || len == 0 || len > AW_MAX_PATH || memchr(b, '\0', (size_t)len)) return NULL;
    wchar_t *w = hx_utf8_to_wide(b, len);
    if (w && !w[0]) { free(w); return NULL; }
    return w;
}
static inline wchar_t *aw_text_wide(const uint8_t *b, uint64_t len, uint64_t cap) {
    if (!b || len == 0) return (wchar_t *)calloc(1, sizeof(wchar_t));
    uint64_t n = hex_utf8_safe_prefix((const char *)b, len, cap);
    if (n == 0 || n > (uint64_t)INT_MAX) return (wchar_t *)calloc(1, sizeof(wchar_t));
    DWORD fl = MB_ERR_INVALID_CHARS;
    int wn = MultiByteToWideChar(CP_UTF8, fl, (const char *)b, (int)n, NULL, 0);
    if (wn <= 0) {
        fl = 0;
        wn = MultiByteToWideChar(CP_UTF8, 0, (const char *)b, (int)n, NULL, 0);
    }
    if (wn <= 0) return (wchar_t *)calloc(1, sizeof(wchar_t));
    wchar_t *w = (wchar_t *)malloc(((size_t)wn + 1u) * sizeof(wchar_t));
    if (!w) return NULL;
    (void)MultiByteToWideChar(CP_UTF8, fl, (const char *)b, (int)n, w, wn);
    w[wn] = L'\0';
    return w;
}
static inline bool aw_bad_out_w(const wchar_t *w) {
    if (!w || !w[0]) return true;
    size_t len = wcslen(w);
    if (w[len - 1] == L'\\' || w[len - 1] == L'/') return true;
    const wchar_t *base = w;
    for (size_t i = 0; i < len; i++) if (w[i] == L'\\' || w[i] == L'/') base = w + i + 1;
    if (!base[0] || !wcscmp(base, L".") || !wcscmp(base, L"..")) return true;
    DWORD a = GetFileAttributesW(w);
    return a != INVALID_FILE_ATTRIBUTES && (a & AW_BAD_ATTRS) != 0;
}
static inline bool aw_valid_in_w(const wchar_t *w, const uint8_t *u8, uint64_t u8_len) {
    if (!w || !w[0]) return false;
    DWORD a = GetFileAttributesW(w);
    if (a == INVALID_FILE_ATTRIBUTES || (a & AW_BAD_ATTRS) != 0) return false;
    return !(u8 && u8_len && hex_mac_win_is_reparse(u8, u8_len));
}
static inline bool aw_mkdirs_parent(const wchar_t *path) {
    size_t cut = wcslen(path);
    while (cut > 0 && path[cut - 1] != L'\\' && path[cut - 1] != L'/') cut--;
    while (cut > 0 && (path[cut - 1] == L'\\' || path[cut - 1] == L'/')) cut--;
    if (!cut || (cut == 1 && path[0] == L'.') || (cut == 2 && path[1] == L':')) return true;
    wchar_t *buf = (wchar_t *)malloc((cut + 1u) * sizeof(wchar_t));
    if (!buf) return false;
    memcpy(buf, path, cut * sizeof(wchar_t));
    buf[cut] = L'\0';
    size_t i = (cut >= 2 && buf[1] == L':') ? 3u : 0u;
    if (cut >= 2 && buf[0] == L'\\' && buf[1] == L'\\') {
        i = 2u;
        for (int sl = 0; i < cut && sl < 2; ) if (buf[i++] == L'\\') sl++;
    }
    bool ok = true;
    for (; i <= cut && ok; i++) {
        if (i != cut && buf[i] != L'\\' && buf[i] != L'/') continue;
        wchar_t sv = buf[i];
        buf[i] = L'\0';
        if (buf[0] && !CreateDirectoryW(buf, NULL) && GetLastError() != ERROR_ALREADY_EXISTS) {
            DWORD a = GetFileAttributesW(buf);
            ok = (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0);
        }
        buf[i] = sv;
    }
    free(buf);
    return ok;
}
static inline IWICImagingFactory *aw_make_factory(void) {
    IWICImagingFactory *fac = NULL;
    if (FAILED(CoCreateInstance(&kAw_CLSID_WIC, NULL, CLSCTX_INPROC_SERVER, &kAw_IID_WIC, (void **)&fac))) return NULL;
    return fac;
}
static inline bool aw_load_image(IWICImagingFactory *fac, const wchar_t *path_w,
                                 const uint8_t *u8, uint64_t u8_len, uint32_t max_edge, AwImg *out) {
    *out = (AwImg){ 0 };
    if (!fac || !aw_valid_in_w(path_w, u8, u8_len)) return false;
    IWICBitmapDecoder *dec = NULL;
    IWICBitmapFrameDecode *frm = NULL;
    IWICFormatConverter *conv = NULL;
    IWICBitmapScaler *sc = NULL;
    UINT w = 0, h = 0;
    bool ok = false;
    if (FAILED(IWICImagingFactory_CreateDecoderFromFilename(fac, path_w, NULL, GENERIC_READ,
            WICDecodeMetadataCacheOnLoad, &dec)) || !dec ||
        FAILED(IWICBitmapDecoder_GetFrame(dec, 0, &frm)) || !frm ||
        FAILED(IWICBitmapFrameDecode_GetSize(frm, &w, &h)) ||
        !aw_dims_ok(w, h, AW_MAX_IN_DIM) ||
        FAILED(IWICImagingFactory_CreateFormatConverter(fac, &conv)) || !conv ||
        FAILED(IWICFormatConverter_Initialize(conv, (IWICBitmapSource *)frm, &kAw_WIC_32PBGRA,
            WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom))) goto done;
    IWICBitmapSource *src = (IWICBitmapSource *)conv;
    UINT dw = w, dh = h;
    if (max_edge > 0 && (w > max_edge || h > max_edge)) {
        double s = fmin((double)max_edge / (double)w, (double)max_edge / (double)h);
        dw = (UINT)fmax(1.0, (double)llround((double)w * s));
        dh = (UINT)fmax(1.0, (double)llround((double)h * s));
        if (FAILED(IWICImagingFactory_CreateBitmapScaler(fac, &sc)) || !sc ||
            FAILED(IWICBitmapScaler_Initialize(sc, src, dw, dh, WICBitmapInterpolationModeFant))) goto done;
        src = (IWICBitmapSource *)sc;
    }
    uint64_t bytes = (uint64_t)dw * (uint64_t)dh * 4u;
    if (bytes > UINT32_MAX) goto done;
    uint8_t *px = (uint8_t *)malloc((size_t)bytes);
    if (!px) goto done;
    if (SUCCEEDED(IWICBitmapSource_CopyPixels(src, NULL, dw * 4u, (UINT)bytes, px))) {
        *out = (AwImg){ px, dw, dh };
        ok = true;
    } else {
        free(px);
    }
done:
    AW_REL(sc); AW_REL(conv); AW_REL(frm); AW_REL(dec);
    return ok;
}
static inline bool aw_scale_pbgra(IWICImagingFactory *fac, const uint8_t *src_px, uint32_t sw, uint32_t sh,
                                  uint32_t dw, uint32_t dh, bool opaque, AwImg *out) {
    *out = (AwImg){ 0 };
    if (!fac || !src_px || !aw_dims_ok(sw, sh, AW_MAX_IN_DIM) || !aw_dims_ok(dw, dh, AW_MAX_OUT_DIM)) return false;
    uint64_t sbytes = (uint64_t)sw * sh * 4u, dbytes = (uint64_t)dw * dh * 4u;
    if (sbytes > UINT32_MAX || dbytes > UINT32_MAX) return false;
    IWICBitmap *bmp = NULL; IWICBitmapScaler *sc = NULL;
    const GUID *fmt = opaque ? &kAw_WIC_32BGR : &kAw_WIC_32PBGRA;
    bool ok = false;
    if (FAILED(IWICImagingFactory_CreateBitmapFromMemory(fac, sw, sh, fmt, sw * 4u, (UINT)sbytes,
            (BYTE *)src_px, &bmp)) || !bmp ||
        FAILED(IWICImagingFactory_CreateBitmapScaler(fac, &sc)) || !sc ||
        FAILED(IWICBitmapScaler_Initialize(sc, (IWICBitmapSource *)bmp, dw, dh,
            WICBitmapInterpolationModeFant))) goto done;
    uint8_t *px = (uint8_t *)malloc((size_t)dbytes);
    if (!px) goto done;
    if (SUCCEEDED(IWICBitmapScaler_CopyPixels(sc, NULL, dw * 4u, (UINT)dbytes, px))) {
        if (opaque) {
            size_t n = (size_t)dw * dh;
            for (size_t i = 0; i < n; i++) px[i * 4u + 3u] = 0xFFu;
        }
        *out = (AwImg){ px, dw, dh };
        ok = true;
    } else {
        free(px);
    }
done:
    AW_REL(sc); AW_REL(bmp);
    return ok;
}
static inline bool aw_write_atomic(const wchar_t *dst_w, const uint8_t *dst_u8, uint64_t dst_len,
                                   const uint8_t *data, size_t len, _Atomic uint64_t *seq_ctr) {
    if (!data || !len || aw_bad_out_w(dst_w) || hex_mac_win_is_reparse(dst_u8, dst_len)) return false;
    if (!aw_mkdirs_parent(dst_w)) return false;
    const wchar_t *sep = NULL;
    for (const wchar_t *p = dst_w; *p; p++) if (*p == L'\\' || *p == L'/') sep = p;
    const wchar_t *dir = sep ? dst_w : L".";
    size_t dlen = (!sep || sep == dst_w) ? 1u : ((sep == dst_w + 2 && dst_w[1] == L':') ? 3u : (size_t)(sep - dst_w));
    const wchar_t *join = (dir[dlen - 1] == L'\\' || dir[dlen - 1] == L'/') ? L"" : L"\\";
    size_t tcap = dlen + 96u;
    wchar_t *tw = (wchar_t *)malloc(tcap * sizeof(wchar_t));
    if (!tw) return false;
    HANDLE fh = INVALID_HANDLE_VALUE;
    for (int i = 0; i < 16; i++) {
        uint64_t seq = atomic_fetch_add_explicit(seq_ctr, 1u, memory_order_relaxed) + 1u;
        int n = _snwprintf(tw, tcap, L"%.*ls%ls.hx-ann-%lu-%lu-%llu.tmp", (int)dlen, dir, join,
                           (unsigned long)GetCurrentProcessId(), (unsigned long)GetCurrentThreadId(),
                           (unsigned long long)seq);
        if (n <= 0 || (size_t)n >= tcap) break;
        fh = CreateFileW(tw, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
        if (fh != INVALID_HANDLE_VALUE || GetLastError() != ERROR_FILE_EXISTS) break;
    }
    if (fh == INVALID_HANDLE_VALUE) { free(tw); return false; }
    bool wrote = true;
    for (size_t off = 0; off < len && wrote; ) {
        DWORD ch = (len - off) > (1u << 20) ? (1u << 20) : (DWORD)(len - off), got = 0;
        wrote = WriteFile(fh, data + off, ch, &got, NULL) && got > 0;
        off += got;
    }
    if (wrote) wrote = (FlushFileBuffers(fh) != 0);
    CloseHandle(fh);
    bool ok = false;
    if (wrote && !aw_bad_out_w(dst_w) && !hex_mac_win_is_reparse(dst_u8, dst_len)) {
        char *tu = hx_wide_to_utf8(tw);
        if (tu) {
            ok = hex_mac_win_replace_file((const uint8_t *)tu, (uint64_t)strlen(tu), dst_u8, dst_len, 0u) != 0;
            free(tu);
        }
    }
    if (!ok) (void)DeleteFileW(tw);
    free(tw);
    return ok;
}
static inline bool aw_write_png(IWICImagingFactory *fac, const AwImg *im, bool opaque,
                                const wchar_t *dst_w, const uint8_t *dst_u8, uint64_t dst_len,
                                _Atomic uint64_t *seq_ctr) {
    if (!fac || !im || !im->px || !aw_dims_ok(im->w, im->h, AW_MAX_OUT_DIM)) return false;
    if (aw_bad_out_w(dst_w) || hex_mac_win_is_reparse(dst_u8, dst_len)) return false;
    size_t npx = (size_t)im->w * im->h, bytes = npx * 4u;
    if (bytes > UINT32_MAX) return false;
    uint8_t *straight = NULL;
    const uint8_t *src_px = im->px;
    if (!opaque) {
        straight = (uint8_t *)malloc(bytes);
        if (!straight) return false;
        for (size_t i = 0; i < npx; i++) {
            const uint8_t *s = im->px + i * 4u;
            uint8_t *d = straight + i * 4u;
            uint32_t a = s[3];
            if (a == 255u) { d[0] = s[0]; d[1] = s[1]; d[2] = s[2]; d[3] = 255u; }
            else if (a == 0u) { d[0] = d[1] = d[2] = d[3] = 0u; }
            else {
                uint32_t b = (s[0] * 255u + a / 2u) / a, g = (s[1] * 255u + a / 2u) / a, r = (s[2] * 255u + a / 2u) / a;
                d[0] = (uint8_t)(b > 255u ? 255u : b); d[1] = (uint8_t)(g > 255u ? 255u : g);
                d[2] = (uint8_t)(r > 255u ? 255u : r); d[3] = (uint8_t)a;
            }
        }
        src_px = straight;
    }
    const GUID *fmt = opaque ? &kAw_WIC_32BGR : &kAw_WIC_32BGRA;
    WICPixelFormatGUID pf = *fmt;
    IWICBitmap *bmp = NULL; IStream *mem = NULL; IWICBitmapEncoder *enc = NULL; IWICBitmapFrameEncode *fr = NULL;
    STATSTG st = { 0 }; HGLOBAL hg = NULL;
    bool ok = false;
    if (SUCCEEDED(IWICImagingFactory_CreateBitmapFromMemory(fac, im->w, im->h, fmt, im->w * 4u,
            (UINT)bytes, (BYTE *)src_px, &bmp)) && bmp &&
        SUCCEEDED(CreateStreamOnHGlobal(NULL, TRUE, &mem)) && mem &&
        SUCCEEDED(IWICImagingFactory_CreateEncoder(fac, &kAw_WIC_PNG, NULL, &enc)) && enc &&
        SUCCEEDED(IWICBitmapEncoder_Initialize(enc, mem, WICBitmapEncoderNoCache)) &&
        SUCCEEDED(IWICBitmapEncoder_CreateNewFrame(enc, &fr, NULL)) && fr &&
        SUCCEEDED(IWICBitmapFrameEncode_Initialize(fr, NULL)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetSize(fr, im->w, im->h)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetPixelFormat(fr, &pf)) &&
        SUCCEEDED(IWICBitmapFrameEncode_WriteSource(fr, (IWICBitmapSource *)bmp, NULL)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Commit(fr)) &&
        SUCCEEDED(IWICBitmapEncoder_Commit(enc)) &&
        SUCCEEDED(IStream_Stat(mem, &st, STATFLAG_NONAME)) &&
        st.cbSize.QuadPart > 0 && st.cbSize.QuadPart <= AW_MAX_PNG_BYTES &&
        SUCCEEDED(GetHGlobalFromStream(mem, &hg)) && hg) {
        const uint8_t *raw = (const uint8_t *)GlobalLock(hg);
        if (raw) {
            ok = aw_write_atomic(dst_w, dst_u8, dst_len, raw, (size_t)st.cbSize.QuadPart, seq_ctr);
            GlobalUnlock(hg);
        }
    }
    AW_REL(fr); AW_REL(enc); AW_REL(mem); AW_REL(bmp);
    free(straight);
    return ok;
}
#endif
