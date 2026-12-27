// Header-only C11 Media Foundation helpers for the Windows 11 Recording Editor.
// Path validation, trim/format math, RGB32 decode/resize, audio peaks, and
// cancelable H.264 + AAC MP4 trim/export with atomic file replacement.
#ifndef HEX_REC_EDITOR_MEDIA_WIN_H
#define HEX_REC_EDITOR_MEDIA_WIN_H

#include "win_util.h"
#include <objbase.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <codecapi.h>
#include <icodecapi.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define RE_PATH_MAX        4096u
#define RE_STAGE_CAP       4160u
#define RE_MAX_VIDEO_BYTES (4ULL * 1024ULL * 1024ULL * 1024ULL)
#define RE_MIN_TRIM        0.1
#define RE_MAX_ZOOM        8.0
#define RE_MAX_THUMBS      10
#define RE_PEAK_N          160
#define RE_BAD_ATTRS       (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE)
#define RE_REL(p)          do { if (p) { (p)->lpVtbl->Release(p); (p) = NULL; } } while (0)

static const GUID kRe_GuidNull     = { 0 };
static const GUID kRe_IID_CodecAPI = { 0x901db4c7, 0x31ce, 0x41a2, { 0x85, 0xdc, 0x8f, 0xa0, 0xbf, 0x41, 0xb8, 0xda } };
static const GUID kRe_CA_BPics     = { 0x8d390aac, 0xdc5c, 0x4200, { 0xb5, 0x7f, 0x81, 0x4d, 0x04, 0xba, 0xba, 0xb2 } };

typedef struct { uint8_t *px; uint32_t w, h; double time_sec; } ReFrame; // Top-down opaque PBGRA.
typedef struct {
    uint32_t width, height, fps_num, fps_den, audio_ch, audio_rate, audio_bits;
    double fps, duration_sec; uint64_t file_bytes; bool has_audio;
} ReMediaMeta;
typedef void (*re_progress_fn)(float frac, void *ctx);

// ---- Pure math, formatting, and error helpers ----
static inline double re_clampd(double v, double lo, double hi) { return !isfinite(v) ? lo : (v < lo ? lo : (v > hi ? hi : v)); }
static inline LONGLONG re_sec_to_hns(double s) { return (LONGLONG)llround(re_clampd(s, 0.0, 1e11) * 1e7); }
static inline double re_min_trim_for(double dur) { return (!isfinite(dur) || dur <= 0.0) ? 0.0 : (dur < RE_MIN_TRIM ? dur : RE_MIN_TRIM); }
static inline double re_clamp_trim_start(double t, double trim_end, double dur) {
    if (!isfinite(dur) || dur <= 0.0) return 0.0;
    double mt = re_min_trim_for(dur), hi = re_clampd(trim_end, mt, dur) - mt;
    return re_clampd(t, 0.0, hi > 0.0 ? hi : 0.0);
}
static inline double re_clamp_trim_end(double t, double trim_start, double dur) {
    if (!isfinite(dur) || dur <= 0.0) return 0.0;
    double mt = re_min_trim_for(dur), lo = re_clampd(trim_start, 0.0, dur > mt ? dur - mt : 0.0) + mt;
    return re_clampd(t, lo < dur ? lo : dur, dur);
}
static inline uint32_t re_even_dim(double v, uint32_t lo, uint32_t hi) {
    if (!isfinite(v) || v <= (double)lo) return lo;
    if (v >= (double)hi) return hi & ~1u;
    uint32_t e = (uint32_t)(floor(v * 0.5) * 2.0);
    return e < lo ? lo : (e > hi ? (hi & ~1u) : e);
}
static inline void re_fit_export_dims(uint32_t sw, uint32_t sh, uint32_t max_long, uint32_t *ow, uint32_t *oh) {
    if (!sw || !sh) { *ow = 0; *oh = 0; return; }
    double tw = (double)sw, th = (double)sh; uint32_t me = sw > sh ? sw : sh;
    if (max_long >= 2u && me > max_long) { double sc = (double)max_long / (double)me; tw *= sc; th *= sc; }
    uint32_t rw = re_even_dim(tw, 2u, 16384u), rh = re_even_dim(th, 2u, 16384u);
    if (rw > 4096u || rh > 4096u || (uint64_t)rw * rh > 4096ULL * 2304ULL) {
        uint32_t lw = rw >= rh ? 3840u : 2160u, lh = rw >= rh ? 2160u : 3840u;
        double sc = fmin((double)lw / (double)rw, (double)lh / (double)rh);
        rw = re_even_dim(round((double)rw * sc), 2u, lw); rh = re_even_dim(round((double)rh * sc), 2u, lh);
    }
    *ow = rw; *oh = rh;
}
static inline void re_fmt_clock(double sec, wchar_t *buf, size_t cap) {
    if (!buf || !cap) return;
    uint64_t t = (uint64_t)llround(re_clampd(sec, 0.0, 1e11) * 10.0);
    _snwprintf(buf, cap, L"%02llu:%02llu.%llu", (unsigned long long)(t / 600ULL),
               (unsigned long long)((t / 10ULL) % 60ULL), (unsigned long long)(t % 10ULL));
    buf[cap - 1u] = L'\0';
}
static inline void re_fmt_bytes(uint64_t b, wchar_t *buf, size_t cap) {
    if (!buf || !cap) return;
    if (b >= (1ULL << 30))      _snwprintf(buf, cap, L"%.1f GB", (double)b / (double)(1ULL << 30));
    else if (b >= (1ULL << 20)) _snwprintf(buf, cap, L"%.1f MB", (double)b / (double)(1ULL << 20));
    else if (b >= 1024ULL)      _snwprintf(buf, cap, L"%llu KB", (unsigned long long)((b + 512ULL) / 1024ULL));
    else                        _snwprintf(buf, cap, L"%llu B", (unsigned long long)b);
    buf[cap - 1u] = L'\0';
}
static inline void re_fmt_rate(double r, wchar_t *buf, size_t cap) {
    if (!buf || !cap) return;
    if (fabs(r - round(r)) < 0.01) _snwprintf(buf, cap, L"%.0f\u00D7", round(r));
    else _snwprintf(buf, cap, L"%.1f\u00D7", r);
    buf[cap - 1u] = L'\0';
}
static inline void re_set_err_w(wchar_t *out, size_t cap, const wchar_t *ctx, HRESULT hr) {
    if (!out || !cap) return;
    if (hr == S_OK) _snwprintf(out, cap, L"%ls", ctx ? ctx : L"Operation failed");
    else if (hr == MF_E_TOPO_CODEC_NOT_FOUND || hr == REGDB_E_CLASSNOTREG || hr == MF_E_UNSUPPORTED_FORMAT ||
             hr == MF_E_NO_MORE_TYPES || hr == MF_E_INVALIDMEDIATYPE)
        _snwprintf(out, cap, L"%ls: codec unavailable (0x%08lX). Install the Media Feature Pack on Windows N.",
                   ctx, (unsigned long)(uint32_t)hr);
    else _snwprintf(out, cap, L"%ls (0x%08lX).", ctx, (unsigned long)(uint32_t)hr);
    out[cap - 1u] = L'\0';
}
static inline void re_frame_free(ReFrame *f) { if (f) { free(f->px); memset(f, 0, sizeof(*f)); } }
static inline const wchar_t *re_basename_w(const wchar_t *p) {
    const wchar_t *b = p ? p : L"";
    for (const wchar_t *q = b; *q; q++) if (*q == L'\\' || *q == L'/') b = q + 1;
    return b;
}
static inline bool re_bad_out_path(const wchar_t *w) {
    if (!w || !w[0]) return true;
    size_t n = wcslen(w); const wchar_t *b = re_basename_w(w);
    if (n >= RE_PATH_MAX || w[n - 1u] == L'\\' || w[n - 1u] == L'/' || !b[0] || !wcscmp(b, L".") || !wcscmp(b, L"..")) return true;
    DWORD a = GetFileAttributesW(w);
    return a != INVALID_FILE_ATTRIBUTES && (a & RE_BAD_ATTRS) != 0;
}
static inline bool re_file_id(const wchar_t *p, BY_HANDLE_FILE_INFORMATION *out) {
    HANDLE h = CreateFileW(p, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                           NULL, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (h == INVALID_HANDLE_VALUE) return false;
    bool ok = GetFileInformationByHandle(h, out) != 0;
    CloseHandle(h); return ok;
}
// Detects whether two paths refer to the same file (slash style, relative/.., 8.3, \\?\, hardlinks).
static inline bool re_same_file_w(const wchar_t *a, const wchar_t *b) {
    if (!a || !b || !a[0] || !b[0]) return false;
    if (_wcsicmp(a, b) == 0) return true;
    wchar_t *fa = (wchar_t *)malloc(RE_PATH_MAX * sizeof(wchar_t));
    wchar_t *fb = (wchar_t *)malloc(RE_PATH_MAX * sizeof(wchar_t));
    bool same = false;
    if (fa && fb) {
        DWORD na = GetFullPathNameW(a, RE_PATH_MAX, fa, NULL), nb = GetFullPathNameW(b, RE_PATH_MAX, fb, NULL);
        if (na > 0 && na < RE_PATH_MAX && nb > 0 && nb < RE_PATH_MAX && _wcsicmp(fa, fb) == 0) same = true;
    }
    free(fa); free(fb);
    if (same) return true;
    BY_HANDLE_FILE_INFORMATION ia = { 0 }, ib = { 0 };
    return re_file_id(a, &ia) && re_file_id(b, &ib) &&
           ia.dwVolumeSerialNumber == ib.dwVolumeSerialNumber &&
           ia.nFileIndexHigh == ib.nFileIndexHigh && ia.nFileIndexLow == ib.nFileIndexLow;
}
// Validates a UTF-8 video path: regular disk file, no reparse point, 0 < size <= 4 GiB.
static inline wchar_t *re_validate_video_path(const uint8_t *path, uint64_t len, uint64_t *out_bytes) {
    if (out_bytes) *out_bytes = 0;
    if (!path || !len || len >= RE_PATH_MAX || memchr(path, '\0', (size_t)len)) return NULL;
    wchar_t *w = hx_utf8_to_wide(path, len);
    if (!w || !w[0]) { free(w); return NULL; }
    size_t wl = wcslen(w); const wchar_t *b = re_basename_w(w);
    if (w[wl - 1u] == L'\\' || w[wl - 1u] == L'/' || !b[0] || !wcscmp(b, L".") || !wcscmp(b, L"..")) { free(w); return NULL; }
    HANDLE h = CreateFileW(w, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                           NULL, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (h == INVALID_HANDLE_VALUE) { free(w); return NULL; }
    BY_HANDLE_FILE_INFORMATION fi = { 0 };
    bool ok = (GetFileType(h) == FILE_TYPE_DISK) && GetFileInformationByHandle(h, &fi) && !(fi.dwFileAttributes & RE_BAD_ATTRS);
    uint64_t sz = ((uint64_t)fi.nFileSizeHigh << 32) | (uint64_t)fi.nFileSizeLow;
    CloseHandle(h);
    if (!ok || !sz || sz > RE_MAX_VIDEO_BYTES) { free(w); return NULL; }
    if (out_bytes) *out_bytes = sz;
    return w;
}
static inline bool re_make_temp_mp4(const wchar_t *dst_w, wchar_t *tmp_w, size_t cap) {
    static _Atomic uint64_t s_seq = 0;
    if (!dst_w || !tmp_w || cap < 64u) return false;
    const wchar_t *sep = NULL;
    for (const wchar_t *p = dst_w; *p; p++) if (*p == L'\\' || *p == L'/') sep = p;
    const wchar_t *dir = sep ? dst_w : L".";
    size_t dlen = (!sep || sep == dst_w) ? 1u : ((sep == dst_w + 2 && dst_w[1] == L':') ? 3u : (size_t)(sep - dst_w));
    const wchar_t *join = (dir[dlen - 1u] == L'\\' || dir[dlen - 1u] == L'/') ? L"" : L"\\";
    for (int i = 0; i < 16; i++) {
        uint64_t seq = atomic_fetch_add_explicit(&s_seq, 1u, memory_order_relaxed) + 1u;
        int n = _snwprintf(tmp_w, cap, L"%.*ls%ls.hx-re-%lu-%llu-%llu.mp4", (int)dlen, dir, join,
                           (unsigned long)GetCurrentProcessId(), (unsigned long long)GetTickCount64(), (unsigned long long)seq);
        if (n <= 0 || (size_t)n >= cap) break;
        if (GetFileAttributesW(tmp_w) == INVALID_FILE_ATTRIBUTES && GetLastError() == ERROR_FILE_NOT_FOUND) return true;
    }
    tmp_w[0] = L'\0'; return false;
}

// ---- Paired COM (MTA) + Media Foundation lifetime ----
static inline HRESULT re_mf_enter(bool *co_uninit, bool *mf_on) {
    *co_uninit = false; *mf_on = false;
    HRESULT chr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (chr == S_OK || chr == S_FALSE) *co_uninit = true;
    else if (chr != RPC_E_CHANGED_MODE) return chr;
    HRESULT mhr = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
    if (FAILED(mhr)) { if (*co_uninit) { CoUninitialize(); *co_uninit = false; } return mhr; }
    *mf_on = true; return S_OK;
}
static inline void re_mf_leave(bool co_uninit, bool mf_on) {
    if (mf_on) (void)MFShutdown();
    if (co_uninit) CoUninitialize();
}

// ---- RGB32 stride/orientation, display aperture crop (e.g. 1088->1080), & bilinear resize ----
typedef struct { uint32_t bw, bh, cx, cy, cw, ch; LONG stride; } ReRgbGeom;
static inline bool re_get_rgb32_geom(IMFMediaType *mt, ReRgbGeom *g) {
    UINT64 fs = 0; UINT32 raw_st = 0;
    if (!mt || !g || FAILED(IMFMediaType_GetUINT64(mt, &MF_MT_FRAME_SIZE, &fs))) return false;
    uint32_t w = (uint32_t)(fs >> 32), h = (uint32_t)(fs & 0xFFFFFFFFu);
    if (!w || !h || w > 16384u || h > 16384u) return false;
    LONG st = 0;
    if (SUCCEEDED(IMFMediaType_GetUINT32(mt, &MF_MT_DEFAULT_STRIDE, &raw_st))) st = (LONG)(INT32)raw_st;
    else if (FAILED(MFGetStrideForBitmapInfoHeader(22u, w, &st))) st = -(LONG)(w * 4u);
    size_t abs_st = st < 0 ? (size_t)(-(int64_t)st) : (size_t)st;
    if (abs_st < (size_t)w * 4u || (uint64_t)w * h * 4ULL > 512ULL * 1024ULL * 1024ULL) return false;
    *g = (ReRgbGeom){ w, h, 0, 0, w, h, st };
    MFVideoArea va; UINT32 cb = 0;
    if ((SUCCEEDED(IMFMediaType_GetBlob(mt, &MF_MT_MINIMUM_DISPLAY_APERTURE, (UINT8 *)&va, sizeof(va), &cb)) ||
         SUCCEEDED(IMFMediaType_GetBlob(mt, &MF_MT_GEOMETRIC_APERTURE, (UINT8 *)&va, sizeof(va), &cb))) && cb == sizeof(va)) {
        int ox = va.OffsetX.value, oy = va.OffsetY.value;
        if (ox >= 0 && oy >= 0 && va.Area.cx > 0 && va.Area.cy > 0 &&
            (uint64_t)ox + (uint64_t)va.Area.cx <= w && (uint64_t)oy + (uint64_t)va.Area.cy <= h) {
            g->cx = (uint32_t)ox; g->cy = (uint32_t)oy; g->cw = (uint32_t)va.Area.cx; g->ch = (uint32_t)va.Area.cy;
        }
    }
    return true;
}
// dst_bottom_up=false -> top-down opaque PBGRA (D2D); true -> bottom-up BGRX (IMFSinkWriter).
static inline bool re_copy_rgb32(IMFSample *smp, const ReRgbGeom *g, uint8_t *dst, uint32_t dw, uint32_t dh, bool dst_bottom_up) {
    if (!smp || !g || !dst || !g->bw || !g->bh || !g->cw || !g->ch || !dw || !dh) return false;
    if ((uint64_t)g->cx + g->cw > g->bw || (uint64_t)g->cy + g->ch > g->bh) return false;
    size_t abs_st = g->stride < 0 ? (size_t)(-(int64_t)g->stride) : (size_t)g->stride, drow = (size_t)dw * 4u;
    if (abs_st < (size_t)g->bw * 4u) return false;
    IMFMediaBuffer *buf = NULL; BYTE *ptr = NULL; DWORD blen = 0;
    if (FAILED(IMFSample_ConvertToContiguousBuffer(smp, &buf)) || !buf) return false;
    if (FAILED(IMFMediaBuffer_Lock(buf, &ptr, NULL, &blen))) { RE_REL(buf); return false; }
    bool ok = (uint64_t)blen >= (uint64_t)abs_st * (g->bh - 1u) + (size_t)g->bw * 4u;
    if (ok && g->cw == dw && g->ch == dh) {
        for (uint32_t y = 0; y < dh; y++) {
            uint32_t ly = g->cy + y, sy = g->stride < 0 ? (g->bh - 1u - ly) : ly;
            uint8_t *dr = dst + (size_t)(dst_bottom_up ? dh - 1u - y : y) * drow;
            memcpy(dr, ptr + (size_t)sy * abs_st + (size_t)g->cx * 4u, drow);
            if (!dst_bottom_up) for (uint32_t x = 0; x < dw; x++) dr[x * 4u + 3u] = 0xFFu;
        }
    } else if (ok) {
        for (uint32_t y = 0; y < dh; y++) {
            double fy = fmax(0.0, ((double)y + 0.5) * (double)g->ch / (double)dh - 0.5);
            uint32_t y0 = (uint32_t)fy; if (y0 >= g->ch) y0 = g->ch - 1u;
            uint32_t y1 = y0 + 1u < g->ch ? y0 + 1u : y0, wy = (uint32_t)((fy - (double)y0) * 256.0), iwy = 256u - wy;
            uint32_t ly0 = g->cy + y0, ly1 = g->cy + y1;
            const uint8_t *r0 = ptr + (size_t)(g->stride < 0 ? g->bh - 1u - ly0 : ly0) * abs_st + (size_t)g->cx * 4u;
            const uint8_t *r1 = ptr + (size_t)(g->stride < 0 ? g->bh - 1u - ly1 : ly1) * abs_st + (size_t)g->cx * 4u;
            uint8_t *dr = dst + (size_t)(dst_bottom_up ? dh - 1u - y : y) * drow;
            for (uint32_t x = 0; x < dw; x++) {
                double fx = fmax(0.0, ((double)x + 0.5) * (double)g->cw / (double)dw - 0.5);
                uint32_t x0 = (uint32_t)fx; if (x0 >= g->cw) x0 = g->cw - 1u;
                uint32_t x1 = x0 + 1u < g->cw ? x0 + 1u : x0, wx = (uint32_t)((fx - (double)x0) * 256.0), iwx = 256u - wx;
                const uint8_t *p00 = r0 + x0 * 4u, *p10 = r0 + x1 * 4u, *p01 = r1 + x0 * 4u, *p11 = r1 + x1 * 4u;
                for (uint32_t c = 0; c < 3u; c++)
                    dr[x * 4u + c] = (uint8_t)(((p00[c] * iwx + p10[c] * wx) * iwy + (p01[c] * iwx + p11[c] * wx) * wy + 32768u) >> 16);
                dr[x * 4u + 3u] = 0xFFu;
            }
        }
    }
    (void)IMFMediaBuffer_Unlock(buf); RE_REL(buf); return ok;
}
static inline bool re_sample_to_frame(IMFSample *smp, IMFSourceReader *rd, uint32_t max_w, uint32_t max_h, double t_sec, ReFrame *out) {
    IMFMediaType *cur = NULL; ReRgbGeom g;
    if (FAILED(IMFSourceReader_GetCurrentMediaType(rd, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, &cur)) || !cur) return false;
    bool ok = re_get_rgb32_geom(cur, &g); RE_REL(cur);
    if (!ok) return false;
    uint32_t dw = g.cw, dh = g.ch;
    if ((max_w && dw > max_w) || (max_h && dh > max_h)) {
        double sc = fmin(max_w ? (double)max_w / dw : 1.0, max_h ? (double)max_h / dh : 1.0);
        dw = (uint32_t)fmax(1.0, round((double)g.cw * sc)); dh = (uint32_t)fmax(1.0, round((double)g.ch * sc));
    }
    uint8_t *px = (uint8_t *)malloc((size_t)dw * dh * 4u);
    if (!px || !re_copy_rgb32(smp, &g, px, dw, dh, false)) { free(px); return false; }
    *out = (ReFrame){ px, dw, dh, t_sec }; return true;
}

// ---- Source reader open, probe, seek/decode, and audio peaks ----
static inline HRESULT re_open_reader(const wchar_t *path, IMFSourceReader **out_rd, ReMediaMeta *meta) {
    *out_rd = NULL; if (meta) memset(meta, 0, sizeof(*meta));
    IMFAttributes *at = NULL; IMFSourceReader *rd = NULL; IMFMediaType *nat = NULL, *req = NULL, *amt = NULL;
    const DWORD vs = (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, as = (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM;
    HRESULT hr = MFCreateAttributes(&at, 2);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUINT32(at, &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, TRUE);
    if (SUCCEEDED(hr)) hr = MFCreateSourceReaderFromURL(path, at, &rd);
    if (SUCCEEDED(hr)) hr = IMFSourceReader_SetStreamSelection(rd, (DWORD)MF_SOURCE_READER_ALL_STREAMS, FALSE);
    if (SUCCEEDED(hr)) hr = IMFSourceReader_SetStreamSelection(rd, vs, TRUE);
    if (SUCCEEDED(hr) && meta) {
        PROPVARIANT pv; PropVariantInit(&pv);
        if (SUCCEEDED(IMFSourceReader_GetPresentationAttribute(rd, (DWORD)MF_SOURCE_READER_MEDIASOURCE, &MF_PD_DURATION, &pv))) {
            uint64_t d = pv.vt == VT_UI8 ? pv.uhVal.QuadPart : (pv.vt == VT_I8 && pv.hVal.QuadPart > 0 ? (uint64_t)pv.hVal.QuadPart : 0);
            meta->duration_sec = (double)d / 1e7;
        }
        PropVariantClear(&pv);
        if (SUCCEEDED(IMFSourceReader_GetNativeMediaType(rd, vs, 0, &nat)) && nat) {
            UINT64 fs = 0, fr = 0;
            if (SUCCEEDED(IMFMediaType_GetUINT64(nat, &MF_MT_FRAME_SIZE, &fs))) { meta->width = (uint32_t)(fs >> 32); meta->height = (uint32_t)(fs & 0xFFFFFFFFu); }
            if (SUCCEEDED(IMFMediaType_GetUINT64(nat, &MF_MT_FRAME_RATE, &fr))) { meta->fps_num = (uint32_t)(fr >> 32); meta->fps_den = (uint32_t)(fr & 0xFFFFFFFFu); }
        }
        if (!meta->fps_num || !meta->fps_den) { meta->fps_num = 30u; meta->fps_den = 1u; }
        double fps = (double)meta->fps_num / (double)meta->fps_den;
        if (!isfinite(fps) || fps < 1.0 || fps > 120.0) { meta->fps_num = 30u; meta->fps_den = 1u; fps = 30.0; }
        meta->fps = fps;
        if (SUCCEEDED(IMFSourceReader_GetNativeMediaType(rd, as, 0, &amt)) && amt) {
            meta->has_audio = true;
            (void)IMFMediaType_GetUINT32(amt, &MF_MT_AUDIO_NUM_CHANNELS, &meta->audio_ch);
            (void)IMFMediaType_GetUINT32(amt, &MF_MT_AUDIO_SAMPLES_PER_SECOND, &meta->audio_rate);
            (void)IMFMediaType_GetUINT32(amt, &MF_MT_AUDIO_BITS_PER_SAMPLE, &meta->audio_bits);
        }
    }
    if (SUCCEEDED(hr)) hr = MFCreateMediaType(&req);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(req, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(req, &MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
    if (SUCCEEDED(hr)) hr = IMFSourceReader_SetCurrentMediaType(rd, vs, NULL, req);
    if (SUCCEEDED(hr) && meta && (!meta->width || !meta->height)) {
        IMFMediaType *cur = NULL; ReRgbGeom g;
        if (SUCCEEDED(IMFSourceReader_GetCurrentMediaType(rd, vs, &cur)) && re_get_rgb32_geom(cur, &g)) { meta->width = g.cw; meta->height = g.ch; }
        RE_REL(cur);
    }
    RE_REL(amt); RE_REL(req); RE_REL(nat); RE_REL(at);
    if (SUCCEEDED(hr)) *out_rd = rd; else RE_REL(rd);
    return hr;
}
static inline HRESULT re_seek_reader(IMFSourceReader *rd, LONGLONG hns) {
    PROPVARIANT pv; PropVariantInit(&pv); pv.vt = VT_I8; pv.hVal.QuadPart = hns > 0 ? hns : 0;
    HRESULT hr = IMFSourceReader_SetCurrentPosition(rd, &kRe_GuidNull, &pv); PropVariantClear(&pv); return hr;
}
static inline bool re_read_frame_at(IMFSourceReader *rd, double target_sec, bool precise, uint32_t max_w,
                                    uint32_t max_h, LONGLONG *io_last_ts, _Atomic bool *stop, ReFrame *out) {
    const DWORD vs = (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    LONGLONG target = re_sec_to_hns(target_sec), tol = precise ? 150000LL : 600000LL;
    bool seq = io_last_ts && *io_last_ts >= 0 && target > *io_last_ts && (target - *io_last_ts) <= 6000000LL;
    if (!seq) { if (FAILED(re_seek_reader(rd, target))) return false; if (io_last_ts) *io_last_ts = -1; }
    IMFSample *best = NULL; LONGLONG best_ts = 0;
    for (int i = 0; i < 360; i++) {
        if (stop && atomic_load_explicit(stop, memory_order_acquire)) { RE_REL(best); return false; }
        DWORD fl = 0; LONGLONG ts = 0; IMFSample *s = NULL;
        if (FAILED(IMFSourceReader_ReadSample(rd, vs, 0, NULL, &fl, &ts, &s)) || (fl & MF_SOURCE_READERF_ERROR)) { RE_REL(s); break; }
        if (s) { RE_REL(best); best = s; best_ts = ts; if (io_last_ts) *io_last_ts = ts; if (!target || ts + tol >= target) break; }
        if (fl & MF_SOURCE_READERF_ENDOFSTREAM) { if (io_last_ts) *io_last_ts = -1; break; }
    }
    if (!best) return false;
    bool ok = re_sample_to_frame(best, rd, max_w, max_h, (double)best_ts / 1e7, out);
    RE_REL(best); return ok;
}
static inline bool re_extract_audio_peaks(const wchar_t *path, double dur_sec, float peaks[RE_PEAK_N], _Atomic bool *stop) {
    if (!path || dur_sec <= 0.0 || dur_sec > 600.0) return false;
    memset(peaks, 0, sizeof(float) * RE_PEAK_N);
    const DWORD as = (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM;
    IMFSourceReader *rd = NULL; IMFMediaType *req = NULL, *cur = NULL;
    if (FAILED(MFCreateSourceReaderFromURL(path, NULL, &rd)) || !rd) return false;
    bool ok = SUCCEEDED(IMFSourceReader_SetStreamSelection(rd, (DWORD)MF_SOURCE_READER_ALL_STREAMS, FALSE)) &&
              SUCCEEDED(IMFSourceReader_SetStreamSelection(rd, as, TRUE)) && SUCCEEDED(MFCreateMediaType(&req)) &&
              SUCCEEDED(IMFMediaType_SetGUID(req, &MF_MT_MAJOR_TYPE, &MFMediaType_Audio)) &&
              SUCCEEDED(IMFMediaType_SetGUID(req, &MF_MT_SUBTYPE, &MFAudioFormat_PCM)) &&
              SUCCEEDED(IMFSourceReader_SetCurrentMediaType(rd, as, NULL, req)) &&
              SUCCEEDED(IMFSourceReader_GetCurrentMediaType(rd, as, &cur));
    UINT32 bits = 0, ch = 1, sr = 48000;
    if (ok) {
        (void)IMFMediaType_GetUINT32(cur, &MF_MT_AUDIO_BITS_PER_SAMPLE, &bits);
        (void)IMFMediaType_GetUINT32(cur, &MF_MT_AUDIO_NUM_CHANNELS, &ch);
        (void)IMFMediaType_GetUINT32(cur, &MF_MT_AUDIO_SAMPLES_PER_SECOND, &sr);
        ok = (bits == 16u && ch >= 1u && ch <= 8u && sr >= 8000u);
    }
    while (ok) {
        if (stop && atomic_load_explicit(stop, memory_order_acquire)) { ok = false; break; }
        DWORD fl = 0; LONGLONG ts = 0; IMFSample *s = NULL;
        if (FAILED(IMFSourceReader_ReadSample(rd, as, 0, NULL, &fl, &ts, &s)) || (fl & MF_SOURCE_READERF_ERROR)) { RE_REL(s); break; }
        if (s) {
            IMFMediaBuffer *mb = NULL; BYTE *p = NULL; DWORD bl = 0;
            if (SUCCEEDED(IMFSample_ConvertToContiguousBuffer(s, &mb)) && mb && SUCCEEDED(IMFMediaBuffer_Lock(mb, &p, NULL, &bl))) {
                const int16_t *pcm = (const int16_t *)p; size_t nf = (size_t)bl / (2u * ch); double t0 = (double)ts / 1e7;
                for (size_t i = 0; i < nf; i += 8u) {
                    double bf = ((t0 + (double)i / (double)sr) / dur_sec) * (double)RE_PEAK_N;
                    int b = (int)re_clampd(bf, 0.0, (double)(RE_PEAK_N - 1));
                    float v = fabsf((float)pcm[i * ch] / 32768.0f); if (v > peaks[b]) peaks[b] = v;
                }
                (void)IMFMediaBuffer_Unlock(mb);
            }
            RE_REL(mb); RE_REL(s);
        }
        if (fl & MF_SOURCE_READERF_ENDOFSTREAM) break;
    }
    RE_REL(cur); RE_REL(req); RE_REL(rd); return ok;
}

// ---- H.264 + optional AAC MP4 trim & export ----
static inline HRESULT re_make_vtype(const GUID *sub, uint32_t w, uint32_t h, uint32_t fn, uint32_t fd, IMFMediaType **out) {
    IMFMediaType *t = NULL; HRESULT hr = MFCreateMediaType(&t);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(t, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(t, &MF_MT_SUBTYPE, sub);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT32(t, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT64(t, &MF_MT_FRAME_SIZE, ((uint64_t)w << 32) | h);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT64(t, &MF_MT_FRAME_RATE, ((uint64_t)fn << 32) | fd);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT64(t, &MF_MT_PIXEL_ASPECT_RATIO, (1ULL << 32) | 1u);
    if (SUCCEEDED(hr)) *out = t; else RE_REL(t);
    return hr;
}
static inline HRESULT re_write_buf(IMFSinkWriter *wr, DWORD idx, const void *data, DWORD bytes, LONGLONG pts, LONGLONG dur) {
    IMFMediaBuffer *mb = NULL; IMFSample *smp = NULL; BYTE *dst = NULL;
    HRESULT hr = MFCreateMemoryBuffer(bytes, &mb);
    if (SUCCEEDED(hr) && SUCCEEDED(hr = IMFMediaBuffer_Lock(mb, &dst, NULL, NULL))) {
        if (data) memcpy(dst, data, bytes); else memset(dst, 0, bytes);
        (void)IMFMediaBuffer_Unlock(mb); hr = IMFMediaBuffer_SetCurrentLength(mb, bytes);
    }
    if (SUCCEEDED(hr)) hr = MFCreateSample(&smp);
    if (SUCCEEDED(hr)) hr = IMFSample_AddBuffer(smp, mb);
    if (SUCCEEDED(hr)) hr = IMFSample_SetSampleTime(smp, pts);
    if (SUCCEEDED(hr)) hr = IMFSample_SetSampleDuration(smp, dur);
    if (SUCCEEDED(hr)) hr = IMFSinkWriter_WriteSample(wr, idx, smp);
    RE_REL(smp); RE_REL(mb); return hr;
}
static inline HRESULT re_open_writer(const wchar_t *path, uint32_t w, uint32_t h, uint32_t fn, uint32_t fd,
                                     bool hw, bool high_prof, uint32_t a_ch, uint32_t a_sr,
                                     IMFSinkWriter **out_wr, DWORD *out_vi, DWORD *out_ai) {
    IMFAttributes *at = NULL; IMFSinkWriter *wr = NULL;
    IMFMediaType *vot = NULL, *vit = NULL, *aot = NULL, *ait = NULL; DWORD vi = 0, ai = 0;
    int64_t br = (int64_t)llround((double)w * h * ((double)fn / (double)fd) * 0.16);
    br = br < 400000 ? 400000 : (br > 40000000 ? 40000000 : br);
    HRESULT hr = MFCreateAttributes(&at, 4);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUINT32(at, &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hw ? 1u : 0u);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetGUID(at, &MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4);
    if (SUCCEEDED(hr)) hr = MFCreateSinkWriterFromURL(path, NULL, at, &wr);
    if (SUCCEEDED(hr)) hr = re_make_vtype(&MFVideoFormat_H264, w, h, fn, fd, &vot);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT32(vot, &MF_MT_AVG_BITRATE, (UINT32)br);
    if (SUCCEEDED(hr) && high_prof) (void)IMFMediaType_SetUINT32(vot, &MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High);
    if (SUCCEEDED(hr)) hr = IMFSinkWriter_AddStream(wr, vot, &vi);
    if (SUCCEEDED(hr)) hr = re_make_vtype(&MFVideoFormat_RGB32, w, h, fn, fd, &vit);
    // Negative stride matches bottom-up RGB32 (same convention as screen_rec_win.c).
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT32(vit, &MF_MT_DEFAULT_STRIDE, (UINT32)(-(INT32)(w * 4u)));
    if (SUCCEEDED(hr)) {
        IMFAttributes *ep = NULL;
        if (SUCCEEDED(MFCreateAttributes(&ep, 1))) (void)IMFAttributes_SetUINT32(ep, &kRe_CA_BPics, 0u);
        hr = IMFSinkWriter_SetInputMediaType(wr, vi, vit, ep);
        RE_REL(ep);
    }
    if (SUCCEEDED(hr)) {
        // Disable B-frames so exported MP4 PTS starts cleanly at 0 (no ctts reorder offset).
        ICodecAPI *ca = NULL;
        if (SUCCEEDED(IMFSinkWriter_GetServiceForStream(wr, vi, &kRe_GuidNull, &kRe_IID_CodecAPI, (void **)&ca)) && ca) {
            VARIANT v; memset(&v, 0, sizeof(v)); v.vt = VT_UI4; v.ulVal = 0u;
            (void)ICodecAPI_SetValue(ca, &kRe_CA_BPics, &v);
            RE_REL(ca);
        }
    }
    if (SUCCEEDED(hr) && a_ch > 0 && a_sr > 0) {
        WAVEFORMATEX wfx = { WAVE_FORMAT_PCM, (WORD)a_ch, a_sr, a_sr * a_ch * 2u, (WORD)(a_ch * 2u), 16, 0 };
        bool aok = SUCCEEDED(hr = MFCreateMediaType(&aot)) &&
            SUCCEEDED(hr = IMFMediaType_SetGUID(aot, &MF_MT_MAJOR_TYPE, &MFMediaType_Audio)) &&
            SUCCEEDED(hr = IMFMediaType_SetGUID(aot, &MF_MT_SUBTYPE, &MFAudioFormat_AAC)) &&
            SUCCEEDED(hr = IMFMediaType_SetUINT32(aot, &MF_MT_AUDIO_BITS_PER_SAMPLE, 16u)) &&
            SUCCEEDED(hr = IMFMediaType_SetUINT32(aot, &MF_MT_AUDIO_SAMPLES_PER_SECOND, a_sr)) &&
            SUCCEEDED(hr = IMFMediaType_SetUINT32(aot, &MF_MT_AUDIO_NUM_CHANNELS, a_ch)) &&
            SUCCEEDED(hr = IMFMediaType_SetUINT32(aot, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16000u)) &&
            SUCCEEDED(hr = IMFMediaType_SetUINT32(aot, &MF_MT_AAC_PAYLOAD_TYPE, 0u)) &&
            SUCCEEDED(hr = IMFMediaType_SetUINT32(aot, &MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29u)) &&
            SUCCEEDED(hr = IMFSinkWriter_AddStream(wr, aot, &ai)) &&
            SUCCEEDED(hr = MFCreateMediaType(&ait)) &&
            SUCCEEDED(hr = MFInitMediaTypeFromWaveFormatEx(ait, &wfx, sizeof(wfx))) &&
            SUCCEEDED(hr = IMFSinkWriter_SetInputMediaType(wr, ai, ait, NULL));
        (void)aok;
    }
    if (SUCCEEDED(hr)) hr = IMFSinkWriter_BeginWriting(wr);
    RE_REL(ait); RE_REL(aot); RE_REL(vit); RE_REL(vot); RE_REL(at);
    if (SUCCEEDED(hr)) { *out_wr = wr; *out_vi = vi; if (out_ai) *out_ai = ai; }
    else { RE_REL(wr); DeleteFileW(path); }
    return hr;
}
static inline HRESULT re_open_writer_best(const wchar_t *path, uint32_t w, uint32_t h, uint32_t fn, uint32_t fd,
                                          uint32_t a_ch, uint32_t a_sr, IMFSinkWriter **wr, DWORD *vi, DWORD *ai) {
    HRESULT hr = E_FAIL;
    if (w >= 256u && h >= 256u) hr = re_open_writer(path, w, h, fn, fd, true, true, a_ch, a_sr, wr, vi, ai);
    if (FAILED(hr)) hr = re_open_writer(path, w, h, fn, fd, false, true, a_ch, a_sr, wr, vi, ai);
    if (FAILED(hr)) hr = re_open_writer(path, w, h, fn, fd, false, false, a_ch, a_sr, wr, vi, ai);
    return hr;
}
static inline bool re_push_audio_pcm(IMFSinkWriter *wr, DWORD ai, IMFSample *s, LONGLONG ts,
                                     uint32_t in_ch, uint32_t in_sr, bool in_flt, uint32_t out_ch, uint32_t out_sr,
                                     LONGLONG anchor, LONGLONG t1, LONGLONG *a_last, bool *wrote, HRESULT *ohr) {
    IMFMediaBuffer *mb = NULL; BYTE *ptr = NULL; DWORD blen = 0;
    if (FAILED(IMFSample_ConvertToContiguousBuffer(s, &mb)) || !mb) return true;
    if (FAILED(IMFMediaBuffer_Lock(mb, &ptr, NULL, &blen))) { RE_REL(mb); return true; }
    uint32_t fsz = in_ch * (in_flt ? 4u : 2u); size_t nf = fsz ? (size_t)blen / fsz : 0;
    LONGLONG dur = nf ? (LONGLONG)(((uint64_t)nf * 10000000ULL) / in_sr) : 0;
    bool cont = (ts < t1);
    if (nf > 0 && ts + dur > anchor && ts < t1) {
        size_t s0 = ts < anchor ? (size_t)(((uint64_t)(anchor - ts) * in_sr) / 10000000ULL) : 0;
        size_t s1 = ts + dur > t1 ? (size_t)(((uint64_t)(t1 - ts) * in_sr) / 10000000ULL) : nf;
        if (s1 > nf) s1 = nf;
        if (s1 > s0) {
            size_t kn = s1 - s0;
            LONGLONG pts = (ts + (LONGLONG)(((uint64_t)s0 * 10000000ULL) / in_sr)) - anchor;
            if (pts < 0) pts = 0;
            if (pts <= *a_last) pts = *a_last + 1;
            if (!in_flt && in_ch == out_ch && in_sr == out_sr) {
                LONGLONG od = (LONGLONG)(((uint64_t)kn * 10000000ULL) / out_sr);
                *ohr = re_write_buf(wr, ai, ptr + s0 * fsz, (DWORD)(kn * fsz), pts, od > 0 ? od : 1);
            } else {
                double ond = fmax(1.0, round((double)kn * (double)out_sr / (double)in_sr));
                uint64_t max_on = (uint64_t)UINT32_MAX / ((uint64_t)out_ch * 2u);
                size_t on = (isfinite(ond) && ond <= (double)max_on) ? (size_t)ond : 0u;
                int16_t *tmp = on ? (int16_t *)malloc(on * (size_t)out_ch * sizeof(int16_t)) : NULL;
                if (tmp) {
                    for (size_t i = 0; i < on; i++) {
                        size_t k0 = s0 + (size_t)((double)i * (double)in_sr / (double)out_sr);
                        if (k0 >= s1) k0 = s1 - 1u;
                        for (uint32_t c = 0; c < out_ch; c++) {
                            uint32_t sc = c < in_ch ? c : 0u;
                            float v = in_flt ? ((const float *)ptr)[k0 * in_ch + sc] : (float)((const int16_t *)ptr)[k0 * in_ch + sc] / 32768.0f;
                            if (!isfinite(v)) v = 0.0f;
                            tmp[i * out_ch + c] = (int16_t)lrintf((v < -1.0f ? -1.0f : (v > 1.0f ? 1.0f : v)) * 32767.0f);
                        }
                    }
                    LONGLONG od = (LONGLONG)(((uint64_t)on * 10000000ULL) / out_sr);
                    *ohr = re_write_buf(wr, ai, tmp, (DWORD)(on * (size_t)out_ch * 2u), pts, od > 0 ? od : 1);
                    free(tmp);
                } else *ohr = E_OUTOFMEMORY;
            }
            if (SUCCEEDED(*ohr)) { *a_last = pts; *wrote = true; }
        }
    }
    (void)IMFMediaBuffer_Unlock(mb); RE_REL(mb);
    return cont && SUCCEEDED(*ohr);
}
static inline bool re_select_audio_in(IMFSourceReader *rd, uint32_t *in_ch, uint32_t *in_sr,
                                      bool *a_flt, uint32_t *out_ch, uint32_t *out_sr) {
    const DWORD as = (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM;
    if (FAILED(IMFSourceReader_SetStreamSelection(rd, as, TRUE))) return false;
    const GUID *subs[2] = { &MFAudioFormat_PCM, &MFAudioFormat_Float };
    for (int i = 0; i < 2; i++) {
        IMFMediaType *req = NULL, *cur = NULL; UINT32 bits = 0, ch = 0, sr = 0;
        bool ok = SUCCEEDED(MFCreateMediaType(&req)) &&
            SUCCEEDED(IMFMediaType_SetGUID(req, &MF_MT_MAJOR_TYPE, &MFMediaType_Audio)) &&
            SUCCEEDED(IMFMediaType_SetGUID(req, &MF_MT_SUBTYPE, subs[i])) &&
            SUCCEEDED(IMFSourceReader_SetCurrentMediaType(rd, as, NULL, req)) &&
            SUCCEEDED(IMFSourceReader_GetCurrentMediaType(rd, as, &cur)) &&
            SUCCEEDED(IMFMediaType_GetUINT32(cur, &MF_MT_AUDIO_NUM_CHANNELS, &ch)) &&
            SUCCEEDED(IMFMediaType_GetUINT32(cur, &MF_MT_AUDIO_SAMPLES_PER_SECOND, &sr)) &&
            SUCCEEDED(IMFMediaType_GetUINT32(cur, &MF_MT_AUDIO_BITS_PER_SAMPLE, &bits));
        RE_REL(cur); RE_REL(req);
        if (ok && ch >= 1u && ch <= 8u && sr >= 8000u && sr <= 192000u && ((i == 0 && bits == 16u) || (i == 1 && bits == 32u))) {
            *in_ch = ch; *in_sr = sr; *a_flt = (i == 1);
            *out_ch = ch == 1u ? 1u : 2u; *out_sr = (sr == 44100u || sr == 48000u) ? sr : 48000u;
            return true;
        }
    }
    (void)IMFSourceReader_SetStreamSelection(rd, as, FALSE); return false;
}
static inline bool re_export_mp4(const wchar_t *src_w, const wchar_t *dst_w, double start_sec, double end_sec,
                                 bool mute_audio, uint32_t max_long_edge, _Atomic bool *cancel,
                                 re_progress_fn on_prog, void *prog_ctx, bool *out_cancelled,
                                 wchar_t *err_out, size_t err_cap) {
    if (out_cancelled) *out_cancelled = false;
    if (err_out && err_cap) err_out[0] = L'\0';
    if (!src_w || !src_w[0] || re_bad_out_path(dst_w) || !isfinite(start_sec) || !isfinite(end_sec) ||
        start_sec < 0.0 || end_sec <= start_sec) {
        re_set_err_w(err_out, err_cap, L"Invalid export range or destination path", S_OK); return false;
    }
    bool co_un = false, mf_on = false, ok = false, cancelled = false;
    HRESULT hr = re_mf_enter(&co_un, &mf_on);
    if (FAILED(hr)) { re_set_err_w(err_out, err_cap, L"Media Foundation failed to start", hr); return false; }
    const DWORD vs = (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, as = (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM;
    IMFSourceReader *rd = NULL; IMFSinkWriter *wr = NULL; IMFSample *fb_smp = NULL;
    uint8_t *vbuf = NULL; wchar_t *tmp_w = (wchar_t *)calloc(RE_STAGE_CAP, sizeof(wchar_t)); ReMediaMeta meta;
    if (!tmp_w || !re_make_temp_mp4(dst_w, tmp_w, RE_STAGE_CAP)) {
        re_set_err_w(err_out, err_cap, L"Could not create temporary export file", S_OK); goto done;
    }
    if (FAILED(hr = re_open_reader(src_w, &rd, &meta)) || !meta.width || !meta.height) {
        re_set_err_w(err_out, err_cap, L"Could not open source video", FAILED(hr) ? hr : MF_E_UNSUPPORTED_FORMAT); goto done;
    }
    LONGLONG dur_hns = (isfinite(meta.duration_sec) && meta.duration_sec > 0.0) ? re_sec_to_hns(meta.duration_sec) : 0;
    LONGLONG t0 = re_sec_to_hns(start_sec), t1 = re_sec_to_hns(end_sec);
    if (dur_hns > 0 && t1 > dur_hns) t1 = dur_hns;
    if (t1 <= t0 || (dur_hns > 0 && t0 >= dur_hns)) { re_set_err_w(err_out, err_cap, L"Selected trim range is empty", S_OK); goto done; }
    uint32_t ow = 0, oh = 0, in_ch = 0, in_sr = 0, out_ch = 0, out_sr = 0; bool a_flt = false;
    re_fit_export_dims(meta.width, meta.height, max_long_edge, &ow, &oh);
    if (!ow || !oh) { re_set_err_w(err_out, err_cap, L"Invalid output dimensions", S_OK); goto done; }
    bool use_audio = false;
    if (meta.has_audio && !mute_audio) {
        if (!re_select_audio_in(rd, &in_ch, &in_sr, &a_flt, &out_ch, &out_sr)) {
            re_set_err_w(err_out, err_cap, L"Could not decode audio track (mute audio to export video only)", MF_E_UNSUPPORTED_FORMAT);
            goto done;
        }
        use_audio = true;
    }
    DWORD vi = 0, ai = 0;
    // Never silently drop audio when unmuted; fail loudly so in-place Save cannot overwrite with a silent MP4.
    hr = re_open_writer_best(tmp_w, ow, oh, meta.fps_num, meta.fps_den, use_audio ? out_ch : 0u, use_audio ? out_sr : 0u, &wr, &vi, &ai);
    if (FAILED(hr)) {
        re_set_err_w(err_out, err_cap, use_audio ? L"Could not start H.264/AAC MP4 encoder (mute audio for video only)"
                                                 : L"Could not start H.264 MP4 encoder", hr);
        goto done;
    }
    DWORD vbytes = ow * oh * 4u;
    if (!(vbuf = (uint8_t *)malloc(vbytes))) { re_set_err_w(err_out, err_cap, L"Out of memory during export", S_OK); goto done; }
    if (t0 > 0 && FAILED(hr = re_seek_reader(rd, t0))) { re_set_err_w(err_out, err_cap, L"Could not seek to trim start", hr); goto done; }

    ReRgbGeom vg = { 0 }; bool have_geom = false, v_eof = false, a_eof = !use_audio, a_wrote = false;
    LONGLONG def_dur = (LONGLONG)llround(1e7 * (double)meta.fps_den / (double)meta.fps_num);
    if (def_dur < 10000LL) def_dur = 10000LL;
    LONGLONG tol = def_dur / 4 < 10000LL ? def_dur / 4 : 10000LL;
    LONGLONG v_base = 0, v_last = -1, v_cur = t0, a_last = -1, a_cur = t0; bool have_vbase = false; uint64_t v_count = 0;
    while (!v_eof || !a_eof) {
        if (cancel && atomic_load_explicit(cancel, memory_order_acquire)) { cancelled = true; goto done; }
        if (!a_eof && (v_eof || (have_vbase && a_cur <= v_cur))) {
            DWORD fl = 0; LONGLONG ts = 0; IMFSample *s = NULL;
            if (FAILED(IMFSourceReader_ReadSample(rd, as, 0, NULL, &fl, &ts, &s)) || (fl & MF_SOURCE_READERF_ERROR)) { RE_REL(s); a_eof = true; continue; }
            if (s) {
                a_cur = ts; HRESULT ahr = S_OK;
                if (!re_push_audio_pcm(wr, ai, s, ts, in_ch, in_sr, a_flt, out_ch, out_sr, have_vbase ? v_base : t0, t1, &a_last, &a_wrote, &ahr)) {
                    a_eof = true; if (FAILED(ahr)) { RE_REL(s); re_set_err_w(err_out, err_cap, L"Audio encoding failed", ahr); goto done; }
                }
                RE_REL(s);
            }
            if (fl & MF_SOURCE_READERF_ENDOFSTREAM) a_eof = true;
            continue;
        }
        DWORD fl = 0; LONGLONG ts = 0; IMFSample *s = NULL;
        hr = IMFSourceReader_ReadSample(rd, vs, 0, NULL, &fl, &ts, &s);
        if (FAILED(hr) || (fl & MF_SOURCE_READERF_ERROR)) {
            RE_REL(s);
            if (!v_count) { re_set_err_w(err_out, err_cap, L"Video decode failed during export", FAILED(hr) ? hr : E_FAIL); goto done; }
            v_eof = true; continue;
        }
        if ((fl & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) || (s && !have_geom)) {
            IMFMediaType *cur = NULL;
            if (SUCCEEDED(IMFSourceReader_GetCurrentMediaType(rd, vs, &cur))) have_geom = re_get_rgb32_geom(cur, &vg);
            RE_REL(cur);
        }
        if (s && have_geom) {
            v_cur = ts;
            if (ts < t0 - tol) { RE_REL(fb_smp); fb_smp = s; s = NULL; }
            else if (ts >= t1 - tol && (v_count > 0 || fb_smp)) { RE_REL(s); v_eof = true; continue; }
            else {
                LONGLONG sd = 0; if (FAILED(IMFSample_GetSampleDuration(s, &sd)) || sd <= 0) sd = def_dur;
                if (ts + sd > t1 && t1 - ts >= 10000LL) sd = t1 - ts;
                if (!have_vbase) { v_base = ts; have_vbase = true; }
                LONGLONG pts = ts - v_base; if (pts <= v_last) pts = v_last + 1;
                if (!re_copy_rgb32(s, &vg, vbuf, ow, oh, true) || FAILED(hr = re_write_buf(wr, vi, vbuf, vbytes, pts, sd))) {
                    RE_REL(s); re_set_err_w(err_out, err_cap, L"Video encoding failed", FAILED(hr) ? hr : E_FAIL); goto done;
                }
                v_last = pts; v_count++;
                if (on_prog) on_prog((float)re_clampd((double)(ts - t0) / (double)(t1 - t0), 0.0, 0.96), prog_ctx);
                if (ts >= t1 - tol) v_eof = true;
            }
        }
        RE_REL(s);
        if (fl & MF_SOURCE_READERF_ENDOFSTREAM) v_eof = true;
    }
    if (!v_count && fb_smp && have_geom && re_copy_rgb32(fb_smp, &vg, vbuf, ow, oh, true) &&
        SUCCEEDED(re_write_buf(wr, vi, vbuf, vbytes, 0, t1 - t0 > 10000LL ? t1 - t0 : def_dur))) v_count = 1;
    if (!v_count) { re_set_err_w(err_out, err_cap, L"No video frames found in the selected range", S_OK); goto done; }
    if (use_audio && !a_wrote) (void)re_write_buf(wr, ai, NULL, 1024u * out_ch * 2u, 0, (LONGLONG)((1024ULL * 10000000ULL) / out_sr));
    if (cancel && atomic_load_explicit(cancel, memory_order_acquire)) { cancelled = true; goto done; }
    hr = IMFSinkWriter_Finalize(wr);
    RE_REL(wr); RE_REL(fb_smp); RE_REL(rd); // Release all handles before atomic replace.
    if (FAILED(hr)) { re_set_err_w(err_out, err_cap, L"Could not finalize MP4 file", hr); goto done; }
    if (cancel && atomic_load_explicit(cancel, memory_order_acquire)) { cancelled = true; goto done; }
    char *tu = hx_wide_to_utf8(tmp_w), *du = hx_wide_to_utf8(dst_w);
    if (tu && du && hex_mac_win_replace_file((const uint8_t *)tu, (uint64_t)strlen(tu), (const uint8_t *)du, (uint64_t)strlen(du), 0u) != 0u) {
        ok = true; tmp_w[0] = L'\0'; if (on_prog) on_prog(1.0f, prog_ctx);
    } else re_set_err_w(err_out, err_cap, L"Could not save exported MP4 to destination", S_OK);
    free(tu); free(du);
done:
    RE_REL(wr); RE_REL(fb_smp); RE_REL(rd); free(vbuf);
    if (tmp_w) { if (tmp_w[0]) DeleteFileW(tmp_w); free(tmp_w); }
    re_mf_leave(co_un, mf_on);
    if (out_cancelled) *out_cancelled = cancelled;
    return ok;
}
#endif // HEX_REC_EDITOR_MEDIA_WIN_H
