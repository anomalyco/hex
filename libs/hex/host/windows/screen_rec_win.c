// Windows screen recorder: GDI BitBlt / PrintWindow + cursor DrawIconEx,
// optional WASAPI system loopback & mic AAC tracks, and MF IMFSinkWriter MP4.
// Windows marked WDA_EXCLUDEFROMCAPTURE (such as the HUD) are hidden by DWM.
#include "win_util.h"
#include "screen_rec_scale_win.h"
#include "screen_rec_audio_win.h"
#include <dwmapi.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <codecapi.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef PW_RENDERFULLCONTENT
#define PW_RENDERFULLCONTENT 0x00000002u
#endif
#define HX_REL(p) do { if (p) { (p)->lpVtbl->Release(p); (p) = NULL; } } while (0)
#define HX_ARATE 48000u
#define HX_ACH   2u

enum { HEX_REC_IDLE = 0, HEX_REC_STARTING = 1, HEX_REC_RECORDING = 2,
       HEX_REC_PAUSED = 3, HEX_REC_STOPPING = 4, HEX_REC_FAILED = 5 };

// Internal-linkage WASAPI GUIDs (zero duplicate external GUID symbols).
static const GUID kCLSID_MMDevEnum = { 0xbcde0395, 0xe52f, 0x467c, { 0x8e, 0x3d, 0xc4, 0x57, 0x92, 0x91, 0x69, 0x2e } };
static const GUID kIID_MMDevEnum   = { 0xa95664d2, 0x9614, 0x4f35, { 0xa7, 0x46, 0xde, 0x8d, 0xb6, 0x36, 0x17, 0xe6 } };
static const GUID kIID_AudioClient = { 0x1cb9ad4c, 0xdbfa, 0x4c32, { 0xb1, 0x78, 0xc2, 0xf5, 0x68, 0xa7, 0x03, 0xb2 } };
static const GUID kIID_AudioCap    = { 0xc8adbd64, 0xe71e, 0x48a0, { 0xa4, 0xde, 0x18, 0x5c, 0x39, 0x5c, 0xd3, 0x17 } };

typedef struct {
    uint64_t mode, wid, fps, max_h, cap_sys, cap_mic, start_req_ms;
    double ax, ay, aw, ah;
    bool hevc, scale_1x;
    wchar_t *final_w, *temp_w, *temp_dir_w;
    HANDLE wake_ev;
    LONGLONG pause_start_hns, paused_hns;
} HxRecorder;

typedef struct {
    IAudioClient *cli; IAudioCaptureClient *cap; DWORD idx;
    bool has_stream, started, failed, wrote_any; LONGLONG next_pts;
} HxRecAudio;

static SRWLOCK g_mu = SRWLOCK_INIT;
static CONDITION_VARIABLE g_cv = CONDITION_VARIABLE_INIT;
static _Atomic uint64_t g_state_atomic = HEX_REC_IDLE, g_video_offset_ms = 0, g_fx_flags = 0;
static _Atomic uint32_t g_mic_muted = 0, g_sys_muted = 0, g_mic_lvl = 0, g_sys_lvl = 0, g_tmp_seq = 0;
static uint64_t g_state = HEX_REC_IDLE, g_elapsed_ms = 0, g_run_since_ms = 0;
static bool g_cancel = false, g_committing = false;
static char g_last_error[512], g_mic_uid[256];
static HxRecorder *g_rec = NULL;

// Shared internal helpers defined in capture_win.c (not hex_mac_* exports).
double hx_win_monitor_dpi(HMONITOR mon, HWND hwnd);
bool hx_win_mkdirs(const wchar_t *dir);

static LONGLONG hx_now_hns(void) {
    static _Atomic LONGLONG fc = 0;
    LONGLONG f = atomic_load_explicit(&fc, memory_order_relaxed);
    if (f <= 0) { LARGE_INTEGER lf; QueryPerformanceFrequency(&lf); f = lf.QuadPart > 0 ? lf.QuadPart : 10000000LL; atomic_store_explicit(&fc, f, memory_order_relaxed); }
    LARGE_INTEGER lc; QueryPerformanceCounter(&lc);
    return (lc.QuadPart / f) * 10000000LL + ((lc.QuadPart % f) * 10000000LL) / f;
}
static uint64_t hx_now_ms(void) { return (uint64_t)(hx_now_hns() / 10000LL); }
static void hx_set_state(uint64_t st) { g_state = st; atomic_store_explicit(&g_state_atomic, st, memory_order_release); }
static void hx_zero_levels(void) {
    atomic_store_explicit(&g_mic_lvl, 0u, memory_order_relaxed);
    atomic_store_explicit(&g_sys_lvl, 0u, memory_order_relaxed);
}
static void hx_set_err(const char *msg, bool force) {
    if (!msg || !msg[0]) return;
    AcquireSRWLockExclusive(&g_mu);
    if (force || !g_last_error[0]) {
        uint64_t n = hex_utf8_safe_prefix(msg, (uint64_t)strlen(msg), sizeof(g_last_error) - 1u);
        if (n) memcpy(g_last_error, msg, (size_t)n);
        g_last_error[n] = '\0';
    }
    ReleaseSRWLockExclusive(&g_mu);
    fprintf(stderr, "[blood-hex] screen_rec: %s\n", msg);
}
static void hx_set_err_hr(const char *ctx, HRESULT hr) {
    char buf[512];
    const char *hint = (hr == MF_E_TOPO_CODEC_NOT_FOUND || hr == REGDB_E_CLASSNOTREG || hr == MF_E_UNSUPPORTED_FORMAT)
        ? " (check H.264 encoder / Media Feature Pack on Windows N)" : "";
    snprintf(buf, sizeof(buf), "%s (HRESULT 0x%08lX)%s", ctx, (unsigned long)(uint32_t)hr, hint);
    hx_set_err(buf, false);
}

static uint32_t hx_even(double v, uint32_t lo, uint32_t hi) {
    if (!isfinite(v) || v <= lo) return lo;
    if (v >= hi) return hi;
    uint32_t e = (uint32_t)(floor(v / 2.0) * 2.0);
    return e < lo ? lo : (e > hi ? hi : e);
}
static void hx_fit_size(uint32_t sw, uint32_t sh, uint32_t max_h, bool hevc, uint32_t *ow, uint32_t *oh) {
    if (!sw || !sh) { *ow = 0; *oh = 0; return; }
    uint32_t ch = (max_h > 0 && max_h < 16384u) ? (max_h >= 2u ? (max_h & ~1u) : 2u) : 16384u;
    uint32_t md = ch < 36u ? ch : 36u;
    double tw = sw, th = sh;
    if (max_h > 0 && th > ch) { tw *= (double)ch / th; th = ch; }
    double ms = fmin(tw, th);
    if (ms > 0.0 && ms < md) {
        double up = fmin((double)md / ms, max_h > 0 ? (double)ch / th : (double)md / ms);
        if (up > 1.0) { tw *= up; th *= up; }
    }
    uint32_t rw = hx_even(tw, md, 16384u), rh = hx_even(th, md, ch);
    uint32_t lw = hevc ? (rw >= rh ? 8192u : 4320u) : (rw >= rh ? 3840u : 2160u);
    uint32_t lh = hevc ? (rw >= rh ? 4320u : 8192u) : (rw >= rh ? 2160u : 3840u);
    if (hevc ? (rw > lw || rh > lh) : (rw > 4096u || rh > 4096u || (uint64_t)rw * rh > 4096ull * 2304ull)) {
        double s = fmin((double)lw / rw, (double)lh / rh);
        rw = hx_even(round(rw * s), 2u, lw); rh = hx_even(round(rh * s), 2u, lh);
    }
    *ow = rw; *oh = rh;
}

static void hx_rec_cleanup(HxRecorder *r, bool rm_temp) {
    if (!r) return;
    if (rm_temp) { if (r->temp_w) DeleteFileW(r->temp_w); if (r->temp_dir_w) RemoveDirectoryW(r->temp_dir_w); }
    if (r->wake_ev) CloseHandle(r->wake_ev);
    free(r->final_w); free(r->temp_w); free(r->temp_dir_w); free(r);
}

static HRESULT hx_write_sample(IMFSinkWriter *wr, DWORD idx, const void *data, DWORD bytes, LONGLONG pts, LONGLONG dur) {
    IMFMediaBuffer *mb = NULL; IMFSample *smp = NULL; BYTE *dst = NULL;
    HRESULT hr = MFCreateMemoryBuffer(bytes, &mb);
    if (SUCCEEDED(hr) && SUCCEEDED(hr = IMFMediaBuffer_Lock(mb, &dst, NULL, NULL))) {
        if (data) memcpy(dst, data, bytes); else memset(dst, 0, bytes);
        IMFMediaBuffer_Unlock(mb);
        hr = IMFMediaBuffer_SetCurrentLength(mb, bytes);
    }
    if (SUCCEEDED(hr)) hr = MFCreateSample(&smp);
    if (SUCCEEDED(hr)) hr = IMFSample_AddBuffer(smp, mb);
    if (SUCCEEDED(hr)) hr = IMFSample_SetSampleTime(smp, pts);
    if (SUCCEEDED(hr)) hr = IMFSample_SetSampleDuration(smp, dur);
    if (SUCCEEDED(hr)) hr = IMFSinkWriter_WriteSample(wr, idx, smp);
    HX_REL(smp); HX_REL(mb);
    return hr;
}

// ---- Optional WASAPI capture -> AAC 48 kHz stereo 128 kbps ----
static const WAVEFORMATEX kPcmWfx = { WAVE_FORMAT_PCM, HX_ACH, HX_ARATE, HX_ARATE * 4u, 4, 16, 0 };

static void hx_audio_close(HxRecAudio *a) {
    if (a->cli && a->started) (void)IAudioClient_Stop(a->cli);
    HX_REL(a->cap); HX_REL(a->cli); a->started = false;
}
static void hx_audio_attach(HxRecAudio *a, IMFSinkWriter *wr, bool loopback, const char *uid) {
    *a = (HxRecAudio){ .next_pts = -1 };
    IMMDeviceEnumerator *en = NULL; IMMDevice *dev = NULL;
    if (FAILED(CoCreateInstance(&kCLSID_MMDevEnum, NULL, CLSCTX_ALL, &kIID_MMDevEnum, (void **)&en)) || !en) return;
    if (!loopback && uid && uid[0]) {
        wchar_t *uw = hx_utf8_to_wide((const uint8_t *)uid, (uint64_t)strlen(uid));
        if (uw) { (void)IMMDeviceEnumerator_GetDevice(en, uw, &dev); free(uw); }
    }
    if (!dev) (void)IMMDeviceEnumerator_GetDefaultAudioEndpoint(en, loopback ? eRender : eCapture, eConsole, &dev);
    DWORD fl = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY |
               (loopback ? AUDCLNT_STREAMFLAGS_LOOPBACK : 0u);
    bool ok = dev && SUCCEEDED(IMMDevice_Activate(dev, &kIID_AudioClient, CLSCTX_ALL, NULL, (void **)&a->cli)) &&
              SUCCEEDED(IAudioClient_Initialize(a->cli, AUDCLNT_SHAREMODE_SHARED, fl, 2000000, 0, &kPcmWfx, NULL)) &&
              SUCCEEDED(IAudioClient_GetService(a->cli, &kIID_AudioCap, (void **)&a->cap));
    HX_REL(dev); HX_REL(en);
    if (ok) {
        IMFMediaType *ot = NULL, *it = NULL;
        ok = SUCCEEDED(MFCreateMediaType(&ot)) &&
             SUCCEEDED(IMFMediaType_SetGUID(ot, &MF_MT_MAJOR_TYPE, &MFMediaType_Audio)) &&
             SUCCEEDED(IMFMediaType_SetGUID(ot, &MF_MT_SUBTYPE, &MFAudioFormat_AAC)) &&
             SUCCEEDED(IMFMediaType_SetUINT32(ot, &MF_MT_AUDIO_BITS_PER_SAMPLE, 16)) &&
             SUCCEEDED(IMFMediaType_SetUINT32(ot, &MF_MT_AUDIO_SAMPLES_PER_SECOND, HX_ARATE)) &&
             SUCCEEDED(IMFMediaType_SetUINT32(ot, &MF_MT_AUDIO_NUM_CHANNELS, HX_ACH)) &&
             SUCCEEDED(IMFMediaType_SetUINT32(ot, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16000)) &&
             SUCCEEDED(IMFMediaType_SetUINT32(ot, &MF_MT_AAC_PAYLOAD_TYPE, 0)) &&
             SUCCEEDED(IMFMediaType_SetUINT32(ot, &MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)) &&
             SUCCEEDED(IMFSinkWriter_AddStream(wr, ot, &a->idx)) &&
             SUCCEEDED(MFCreateMediaType(&it)) &&
             SUCCEEDED(MFInitMediaTypeFromWaveFormatEx(it, &kPcmWfx, sizeof(kPcmWfx))) &&
             SUCCEEDED(IMFSinkWriter_SetInputMediaType(wr, a->idx, it, NULL));
        HX_REL(it); HX_REL(ot);
    }
    if (ok) a->has_stream = true; else hx_audio_close(a);
}
static bool hx_rec_should_stop(const HxRecorder *rec) {
    AcquireSRWLockShared(&g_mu);
    bool stop = g_cancel || g_rec != rec || g_state == HEX_REC_STOPPING;
    ReleaseSRWLockShared(&g_mu);
    return stop;
}
static void hx_audio_pump(const HxRecorder *rec, HxRecAudio *a, IMFSinkWriter *wr, bool paused,
                          bool muted, bool on, LONGLONG cur_pts, _Atomic uint32_t *slot) {
    if (muted) atomic_store_explicit(slot, 0u, memory_order_relaxed);
    uint32_t n = 0u; bool got_pkt = false;
    if (a->cap && a->started) {
        UINT32 pkt = 0;
        for (; n < HX_REC_MAX_PACKETS_PER_PUMP && !hx_rec_should_stop(rec) &&
             SUCCEEDED(IAudioCaptureClient_GetNextPacketSize(a->cap, &pkt)) && pkt > 0u; n++) {
            BYTE *data = NULL; UINT32 fr = 0; DWORD fl = 0;
            if (FAILED(IAudioCaptureClient_GetBuffer(a->cap, &data, &fr, &fl, NULL, NULL))) break;
            if (!paused && fr > 0u) {
                got_pkt = true;
                bool silent = muted || ((fl & AUDCLNT_BUFFERFLAGS_SILENT) != 0u) || !data;
                if (!muted) {
                    uint32_t pb = atomic_load_explicit(slot, memory_order_relaxed);
                    uint32_t nb = hx_rec_audio_level_bits(silent ? NULL : (const int16_t *)data, fr * HX_ACH, pb);
                    atomic_store_explicit(slot, nb, memory_order_relaxed);
                }
                if (on && a->has_stream && !a->failed) {
                    LONGLONG dur = ((LONGLONG)fr * 10000000LL) / (LONGLONG)HX_ARATE;
                    LONGLONG pts = (LONGLONG)hx_rec_audio_packet_pts((int64_t)a->next_pts, (int64_t)cur_pts);
                    if (SUCCEEDED(hx_write_sample(wr, a->idx, silent ? NULL : data, (DWORD)(fr * 4u), pts, dur))) {
                        a->next_pts = pts + dur; a->wrote_any = true;
                    } else { a->failed = true; atomic_store_explicit(slot, 0u, memory_order_relaxed); }
                }
            }
            (void)IAudioCaptureClient_ReleaseBuffer(a->cap, fr);
        }
    }
    if (paused || !on || !a->has_stream || a->failed || n >= HX_REC_MAX_PACKETS_PER_PUMP || hx_rec_should_stop(rec)) return;
    // WASAPI loopback emits no packets while silent; pad gaps so IMFSinkWriter does not throttle.
    HxRecSilencePlan sp = hx_rec_silence_plan((int64_t)a->next_pts, (int64_t)cur_pts);
    if (sp.chunks == 0u) return;
    if (!got_pkt) atomic_store_explicit(slot, 0u, memory_order_relaxed);
    LONGLONG pts = (LONGLONG)sp.start_pts;
    for (uint32_t i = 0u; i < sp.chunks && !hx_rec_should_stop(rec); i++) {
        if (FAILED(hx_write_sample(wr, a->idx, NULL, (DWORD)HX_REC_SILENCE_BYTES,
                                   pts, (LONGLONG)HX_REC_SILENCE_CHUNK_HNS))) {
            a->failed = true; break;
        }
        pts += (LONGLONG)HX_REC_SILENCE_CHUNK_HNS;
        a->next_pts = pts; a->wrote_any = true;
    }
}

// ---- Media Foundation sink writer & GDI frame capture ----
static HRESULT hx_video_type(const GUID *sub, uint32_t w, uint32_t h, uint32_t fps, IMFMediaType **out) {
    IMFMediaType *t = NULL;
    HRESULT hr = MFCreateMediaType(&t);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(t, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(t, &MF_MT_SUBTYPE, sub);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT32(t, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT64(t, &MF_MT_FRAME_SIZE, ((uint64_t)w << 32) | h);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT64(t, &MF_MT_FRAME_RATE, ((uint64_t)fps << 32) | 1u);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT64(t, &MF_MT_PIXEL_ASPECT_RATIO, (1ull << 32) | 1u);
    if (SUCCEEDED(hr)) *out = t; else HX_REL(t);
    return hr;
}
static HRESULT hx_open_writer(const wchar_t *path, uint32_t w, uint32_t h, uint32_t fps,
                              bool hevc, bool hw, IMFSinkWriter **out_wr, DWORD *out_vidx) {
    IMFAttributes *at = NULL; IMFSinkWriter *wr = NULL; IMFMediaType *ot = NULL, *it = NULL; DWORD vi = 0;
    int64_t br = (int64_t)llround((double)w * h * fps * (hevc ? 0.10 : 0.16));
    br = br < 2000000 ? 2000000 : (br > 40000000 ? 40000000 : br);
    HRESULT hr = MFCreateAttributes(&at, 4);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUINT32(at, &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hw ? 1u : 0u);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetGUID(at, &MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4);
    if (SUCCEEDED(hr)) hr = MFCreateSinkWriterFromURL(path, NULL, at, &wr);
    if (SUCCEEDED(hr)) hr = hx_video_type(hevc ? &MFVideoFormat_HEVC : &MFVideoFormat_H264, w, h, fps, &ot);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT32(ot, &MF_MT_AVG_BITRATE, (UINT32)br);
    if (SUCCEEDED(hr) && !hevc) (void)IMFMediaType_SetUINT32(ot, &MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High);
    if (SUCCEEDED(hr)) hr = IMFSinkWriter_AddStream(wr, ot, &vi);
    if (SUCCEEDED(hr)) hr = hx_video_type(&MFVideoFormat_RGB32, w, h, fps, &it);
    // Negative stride matches our bottom-up GDI DIB section (biHeight > 0).
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT32(it, &MF_MT_DEFAULT_STRIDE, (UINT32)(-(INT32)(w * 4u)));
    if (SUCCEEDED(hr)) hr = IMFSinkWriter_SetInputMediaType(wr, vi, it, NULL);
    HX_REL(it); HX_REL(ot); HX_REL(at);
    if (SUCCEEDED(hr)) { *out_wr = wr; *out_vidx = vi; } else { HX_REL(wr); DeleteFileW(path); }
    return hr;
}

static void hx_draw_cursor(HDC dc, const RECT *src, uint32_t ow, uint32_t oh) {
    CURSORINFO ci = { .cbSize = sizeof(ci) }; ICONINFO ii = { 0 };
    if (!GetCursorInfo(&ci) || !(ci.flags & CURSOR_SHOWING) || !ci.hCursor || !PtInRect(src, ci.ptScreenPos)) return;
    if (!GetIconInfo(ci.hCursor, &ii)) return;
    double sx = (double)ow / (src->right - src->left), sy = (double)oh / (src->bottom - src->top);
    int cx = (int)llround(((ci.ptScreenPos.x - src->left) - (double)ii.xHotspot) * sx);
    int cy = (int)llround(((ci.ptScreenPos.y - src->top) - (double)ii.yHotspot) * sy);
    int cw = (int)llround(GetSystemMetrics(SM_CXCURSOR) * sx), ch = (int)llround(GetSystemMetrics(SM_CYCURSOR) * sy);
    DrawIconEx(dc, cx, cy, ci.hCursor, cw > 0 ? cw : 0, ch > 0 ? ch : 0, 0, NULL, DI_NORMAL);
    if (ii.hbmMask) DeleteObject(ii.hbmMask);
    if (ii.hbmColor) DeleteObject(ii.hbmColor);
}

// Internal hx_win_ helper exposed for standalone unit tests (not a hex_mac_* export).
// Set the stretch mode per copy: leaving HALFTONE active on odc forces Windows GDI
// onto the slow halftone path even for unscaled BitBlt calls.
bool hx_win_blt_frame(HDC odc, uint32_t ow, uint32_t oh, HDC src,
                      int x, int y, int sw, int sh, DWORD rop) {
    if (!odc || !src || sw <= 0 || sh <= 0 || ow == 0 || oh == 0) return false;
    bool same = (uint32_t)sw == ow && (uint32_t)sh == oh;
    SetStretchBltMode(odc, same ? COLORONCOLOR : HALFTONE);
    if (same) return BitBlt(odc, 0, 0, sw, sh, src, x, y, rop) != 0;
    SetBrushOrgEx(odc, 0, 0, NULL);
    return StretchBlt(odc, 0, 0, (int)ow, (int)oh, src, x, y, sw, sh, rop) != 0;
}

typedef struct {
    HDC dc;
    HBITMAP bmp;
    HGDIOBJ old;
    uint8_t *bits;
    uint32_t w;
    uint32_t h;
    HxScaleScratch scale;
} HxGrabScratch;

static void hx_grab_scratch_free(HxGrabScratch *gs) {
    if (!gs) return;
    if (gs->dc && gs->old) SelectObject(gs->dc, gs->old);
    if (gs->bmp) DeleteObject(gs->bmp);
    if (gs->dc) DeleteDC(gs->dc);
    hx_scale_scratch_free(&gs->scale);
    memset(gs, 0, sizeof(*gs));
}

static bool hx_grab_scratch_ensure(HxGrabScratch *gs, HDC ref_dc, uint32_t sw, uint32_t sh) {
    if (sw == 0u || sh == 0u || sw > HX_SCALE_MAX_DIM || sh > HX_SCALE_MAX_DIM) return false;
    if (gs->dc && gs->bmp && gs->bits && gs->w == sw && gs->h == sh) return true;
    if (gs->dc && gs->old) {
        SelectObject(gs->dc, gs->old);
        gs->old = NULL;
    }
    if (gs->bmp) {
        DeleteObject(gs->bmp);
        gs->bmp = NULL;
    }
    gs->bits = NULL;
    gs->w = 0u;
    gs->h = 0u;
    if (!gs->dc) gs->dc = CreateCompatibleDC(ref_dc);
    if (!gs->dc) return false;
    // Positive biHeight matches the bottom-up output DIB section (obmp).
    BITMAPINFO bmi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = (LONG)sw,
        .biHeight = (LONG)sh, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    void *bits = NULL;
    HBITMAP bmp = CreateDIBSection(ref_dc, &bmi, DIB_RGB_COLORS, &bits, NULL, 0);
    if (!bmp || !bits) {
        if (bmp) DeleteObject(bmp);
        return false;
    }
    HGDIOBJ old = SelectObject(gs->dc, bmp);
    if (!old || old == HGDI_ERROR) {
        DeleteObject(bmp);
        return false;
    }
    gs->old = old;
    gs->bmp = bmp;
    gs->bits = (uint8_t *)bits;
    gs->w = sw;
    gs->h = sh;
    return true;
}

// Unscaled copies go straight through COLORONCOLOR BitBlt. Scaled copies BitBlt
// into a reusable bottom-up DIB and downscale on the CPU (avoiding GDI HALFTONE),
// falling back to hx_win_blt_frame if scratch allocation or scaling fails.
static bool hx_win_copy_frame(HDC odc, uint8_t *obits, uint32_t ow, uint32_t oh, HDC src,
                              int x, int y, int sw, int sh, DWORD rop, HxGrabScratch *gs) {
    if (!odc || !src || sw <= 0 || sh <= 0 || ow == 0u || oh == 0u) return false;
    if (((uint32_t)sw == ow && (uint32_t)sh == oh) || !gs || !obits) {
        return hx_win_blt_frame(odc, ow, oh, src, x, y, sw, sh, rop);
    }
    if (hx_grab_scratch_ensure(gs, odc, (uint32_t)sw, (uint32_t)sh) &&
        hx_win_blt_frame(gs->dc, (uint32_t)sw, (uint32_t)sh, src, x, y, sw, sh, rop)) {
        GdiFlush();
        if (hx_win_scale_bgra(gs->bits, (uint32_t)sw, (uint32_t)sh, obits, ow, oh, &gs->scale)) {
            return true;
        }
    }
    return hx_win_blt_frame(odc, ow, oh, src, x, y, sw, sh, rop);
}

// Internal hx_win_ wrapper exposed for standalone unit tests (not a hex_mac_* export).
bool hx_win_copy_frame_once(HDC odc, uint8_t *obits, uint32_t ow, uint32_t oh, HDC src,
                            int x, int y, int sw, int sh, DWORD rop) {
    HxGrabScratch gs = { 0 };
    bool ok = hx_win_copy_frame(odc, obits, ow, oh, src, x, y, sw, sh, rop, &gs);
    hx_grab_scratch_free(&gs);
    return ok;
}

static bool hx_grab_frame(const HxRecorder *rec, HWND hwnd, RECT *rc, HDC sdc, HDC odc,
                          uint8_t *obits, uint32_t ow, uint32_t oh, HxGrabScratch *gs) {
    bool ok = false;
    if (rec->mode == 1u) {
        if (!IsWindow(hwnd)) return false;
        if (IsIconic(hwnd)) return true; // hold previous frame while minimized
        RECT wr = { 0 }, er = { 0 };
        if (!GetWindowRect(hwnd, &wr)) return false;
        if (FAILED(DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &er, sizeof(er)))) er = wr;
        int ww = wr.right - wr.left, wh = wr.bottom - wr.top, ew = er.right - er.left, eh = er.bottom - er.top;
        if (ew <= 0 || eh <= 0) return false;
        *rc = er;
        if (ww > 0 && wh > 0 && ww <= 16384 && wh <= 16384) {
            HDC wdc = CreateCompatibleDC(sdc);
            HBITMAP wb = wdc ? CreateCompatibleBitmap(sdc, ww, wh) : NULL;
            if (wb) {
                HGDIOBJ old = SelectObject(wdc, wb);
                if (PrintWindow(hwnd, wdc, PW_RENDERFULLCONTENT)) {
                    int x0 = er.left > wr.left ? er.left - wr.left : 0, y0 = er.top > wr.top ? er.top - wr.top : 0;
                    int x1 = er.right - wr.left, y1 = er.bottom - wr.top;
                    if (x1 > ww) x1 = ww;
                    if (y1 > wh) y1 = wh;
                    if (x1 > x0 && y1 > y0) {
                        ok = hx_win_copy_frame(odc, obits, ow, oh, wdc, x0, y0, x1 - x0, y1 - y0, SRCCOPY, gs);
                    }
                }
                SelectObject(wdc, old); DeleteObject(wb);
            }
            if (wdc) DeleteDC(wdc);
        }
        if (!ok) ok = hx_win_copy_frame(odc, obits, ow, oh, sdc, er.left, er.top, ew, eh, SRCCOPY | CAPTUREBLT, gs);
    } else {
        int sw = rc->right - rc->left, sh = rc->bottom - rc->top;
        ok = hx_win_copy_frame(odc, obits, ow, oh, sdc, rc->left, rc->top, sw, sh, SRCCOPY | CAPTUREBLT, gs);
    }
    if (ok) hx_draw_cursor(odc, rc, ow, oh);
    return ok;
}

static bool hx_resolve_target(const HxRecorder *r, HWND *oh, HMONITOR *om, RECT *orc) {
    *oh = NULL; *om = NULL;
    if (r->mode == 1u) {
        HWND h = (HWND)(uintptr_t)r->wid; DWORD pid = 0;
        if (!r->wid || !IsWindow(h) || IsIconic(h)) { hx_set_err("Target window not found", false); return false; }
        GetWindowThreadProcessId(h, &pid);
        if (!pid || pid == GetCurrentProcessId()) { hx_set_err("Target window not found", false); return false; }
        if (FAILED(DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, orc, sizeof(*orc))) && !GetWindowRect(h, orc)) {
            hx_set_err("Failed to read window bounds", false); return false;
        }
        *oh = h; *om = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
    } else if (r->mode == 0u) {
        if (r->wid) *om = hx_win_monitor_by_id(r->wid, orc);
        else {
            MONITORINFO mi = { .cbSize = sizeof(mi) };
            *om = MonitorFromPoint((POINT){ 0, 0 }, MONITOR_DEFAULTTOPRIMARY);
            if (*om && GetMonitorInfoW(*om, &mi)) *orc = mi.rcMonitor; else *om = NULL;
        }
        if (!*om) { hx_set_err("Target display not found", false); return false; }
    } else {
        if (!isfinite(r->ax) || !isfinite(r->ay) || !isfinite(r->aw) || !isfinite(r->ah) ||
            r->aw <= 0.0 || r->ah <= 0.0 || fabs(r->ax) > 1e7 || fabs(r->ay) > 1e7 || r->aw > 1e7 || r->ah > 1e7) {
            hx_set_err("Invalid recording area dimensions", false); return false;
        }
        RECT req = { (LONG)llround(r->ax), (LONG)llround(r->ay), (LONG)llround(r->ax + r->aw), (LONG)llround(r->ay + r->ah) }, b = { 0 };
        if (r->wid) {
            if (!(*om = hx_win_monitor_by_id(r->wid, &b))) { hx_set_err("Target display not found for recording area", false); return false; }
            if (!IntersectRect(orc, &req, &b)) {
                if (req.left >= 0 && req.top >= 0 && req.right <= b.right - b.left && req.bottom <= b.bottom - b.top)
                    *orc = (RECT){ b.left + req.left, b.top + req.top, b.left + req.right, b.top + req.bottom };
                else { hx_set_err("Recording area is outside the target display", false); return false; }
            }
        } else {
            int vx = GetSystemMetrics(SM_XVIRTUALSCREEN), vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            b = (RECT){ vx, vy, vx + GetSystemMetrics(SM_CXVIRTUALSCREEN), vy + GetSystemMetrics(SM_CYVIRTUALSCREEN) };
            if (!IntersectRect(orc, &req, &b)) { hx_set_err("Recording area is outside the target display", false); return false; }
            *om = MonitorFromRect(orc, MONITOR_DEFAULTTONEAREST);
        }
    }
    if (orc->right <= orc->left || orc->bottom <= orc->top) { hx_set_err("Invalid capture source dimensions", false); return false; }
    return true;
}

static bool hx_commit_file(const wchar_t *tmp_w, const wchar_t *dst_w) {
    char *tu = hx_wide_to_utf8(tmp_w);
    if (tu) { (void)hex_mac_win_chmod_private((const uint8_t *)tu, (uint64_t)strlen(tu)); free(tu); }
    for (int i = 0; i < 8; i++) {
        if (MoveFileExW(tmp_w, dst_w, MOVEFILE_WRITE_THROUGH)) return true;
        DWORD e = GetLastError();
        if (e == ERROR_ALREADY_EXISTS || e == ERROR_FILE_EXISTS) { hx_set_err("Destination file already exists", false); return false; }
        if (e != ERROR_SHARING_VIOLATION && e != ERROR_ACCESS_DENIED) {
            char m[96]; snprintf(m, sizeof(m), "Failed to save recording (Win32 %lu)", (unsigned long)e);
            hx_set_err(m, false); return false;
        }
        Sleep(25);
    }
    hx_set_err("Failed to save recording (destination busy)", false);
    return false;
}

static DWORD WINAPI hx_rec_thread(LPVOID param) {
    HxRecorder *rec = (HxRecorder *)param;
    HRESULT co = CoInitializeEx(NULL, COINIT_MULTITHREADED), hr = S_OK;
    bool mf_ok = false, failed = false, on = false;
    IMFSinkWriter *wr = NULL; DWORD vidx = 0;
    HxRecAudio sys_a = { 0 }, mic_a = { 0 };
    HDC sdc = NULL, odc = NULL; HBITMAP obmp = NULL; HGDIOBJ oold = NULL; void *obits = NULL;
    HxGrabScratch grab_sc = { 0 };
    uint64_t final_st = HEX_REC_FAILED;

    if (FAILED(co) && co != RPC_E_CHANGED_MODE) { hx_set_err_hr("Failed to initialize COM", co); failed = true; goto done; }
    HWND hwnd = NULL; HMONITOR mon = NULL; RECT cap_rc = { 0 };
    if (!hx_resolve_target(rec, &hwnd, &mon, &cap_rc)) { failed = true; goto done; }
    double sc = rec->scale_1x ? fmax(1.0, hx_win_monitor_dpi(mon, hwnd) / 96.0) : 1.0;
    uint32_t sw = (uint32_t)fmax(1.0, round((cap_rc.right - cap_rc.left) / sc));
    uint32_t sh = (uint32_t)fmax(1.0, round((cap_rc.bottom - cap_rc.top) / sc));
    uint32_t mh = rec->max_h > UINT32_MAX ? UINT32_MAX : (uint32_t)rec->max_h;
    uint32_t ow = 0, oh = 0, fps = (rec->fps == 24u) ? 24u : ((rec->fps == 60u) ? 60u : 30u);
    hx_fit_size(sw, sh, mh, rec->hevc, &ow, &oh);
    if (!ow || !oh) { hx_set_err("Computed output dimensions are empty", false); failed = true; goto done; }
    if (FAILED(hr = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET))) { hx_set_err_hr("Media Foundation startup failed", hr); failed = true; goto done; }
    mf_ok = true;

    // Try HW transforms, then SW fallback; if HEVC is unavailable, fall back to H.264.
    hr = hx_open_writer(rec->temp_w, ow, oh, fps, rec->hevc, true, &wr, &vidx);
    if (FAILED(hr)) hr = hx_open_writer(rec->temp_w, ow, oh, fps, rec->hevc, false, &wr, &vidx);
    if (FAILED(hr) && rec->hevc) {
        hx_fit_size(sw, sh, mh, false, &ow, &oh);
        hr = hx_open_writer(rec->temp_w, ow, oh, fps, false, true, &wr, &vidx);
        if (FAILED(hr)) hr = hx_open_writer(rec->temp_w, ow, oh, fps, false, false, &wr, &vidx);
    }
    if (FAILED(hr)) { hx_set_err_hr("Failed to configure MP4 video encoder", hr); failed = true; goto done; }
    if (rec->cap_sys) hx_audio_attach(&sys_a, wr, true, NULL);
    if (rec->cap_mic) {
        char uid[256];
        AcquireSRWLockShared(&g_mu); memcpy(uid, g_mic_uid, sizeof(uid)); ReleaseSRWLockShared(&g_mu);
        hx_audio_attach(&mic_a, wr, false, uid);
    }
    if (FAILED(hr = IMFSinkWriter_BeginWriting(wr))) { hx_set_err_hr("Failed to start MP4 writer", hr); failed = true; goto done; }

    BITMAPINFO bmi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = (LONG)ow,
        .biHeight = (LONG)oh, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    sdc = GetDC(NULL); odc = sdc ? CreateCompatibleDC(sdc) : NULL;
    obmp = odc ? CreateDIBSection(sdc, &bmi, DIB_RGB_COLORS, &obits, NULL, 0) : NULL;
    if (!obmp || !obits) { hx_set_err("Failed to allocate capture bitmap", false); failed = true; goto done; }
    oold = SelectObject(odc, obmp);

    bool go = false;
    AcquireSRWLockExclusive(&g_mu);
    if (g_rec == rec && g_state == HEX_REC_STARTING && !g_cancel) {
        hx_set_state(HEX_REC_RECORDING); g_run_since_ms = hx_now_ms(); g_elapsed_ms = 0; go = true;
    }
    ReleaseSRWLockExclusive(&g_mu);
    if (!go) goto done;
    if (sys_a.cli) sys_a.started = SUCCEEDED(IAudioClient_Start(sys_a.cli));
    if (mic_a.cli) mic_a.started = SUCCEEDED(IAudioClient_Start(mic_a.cli));
    hex_mac_wake_ui();

    LONGLONG dur = 10000000LL / fps, start_hns = -1, start_paused = 0, last_pts = -1, next_tick = hx_now_hns();
    for (DWORD fbytes = ow * oh * 4u; ; ) {
        AcquireSRWLockShared(&g_mu);
        uint64_t st = (g_rec == rec) ? g_state : HEX_REC_STOPPING;
        bool cancel = g_cancel; LONGLONG ph = rec->paused_hns;
        ReleaseSRWLockShared(&g_mu);
        if (cancel || st == HEX_REC_STOPPING) break;
        bool sm = atomic_load_explicit(&g_sys_muted, memory_order_acquire) != 0u;
        bool mm = atomic_load_explicit(&g_mic_muted, memory_order_acquire) != 0u;
        if (st == HEX_REC_PAUSED) {
            hx_audio_pump(rec, &sys_a, wr, true, sm, on, 0, &g_sys_lvl);
            hx_audio_pump(rec, &mic_a, wr, true, mm, on, 0, &g_mic_lvl);
            WaitForSingleObject(rec->wake_ev, 40); next_tick = hx_now_hns(); continue;
        }
        LONGLONG now = hx_now_hns();
        if (!hx_grab_frame(rec, hwnd, &cap_rc, sdc, odc, (uint8_t *)obits, ow, oh, &grab_sc)) {
            hx_set_err(rec->mode == 1u ? "Target window was closed" : "Screen capture failed", false);
            failed = true; break;
        }
        GdiFlush();
        LONGLONG pts = 0;
        if (!on) {
            start_hns = now; start_paused = ph;
            uint64_t nm = hx_now_ms();
            atomic_store_explicit(&g_video_offset_ms, nm > rec->start_req_ms ? nm - rec->start_req_ms : 0u, memory_order_release);
        } else {
            pts = (now - start_hns) - (ph - start_paused);
            if (pts <= last_pts) pts = last_pts + 1;
        }
        if (FAILED(hr = hx_write_sample(wr, vidx, obits, fbytes, pts, dur))) {
            hx_set_err_hr("Failed to encode video frame", hr); failed = true; break;
        }
        on = true; last_pts = pts;
        hx_audio_pump(rec, &sys_a, wr, false, sm, true, pts, &g_sys_lvl);
        hx_audio_pump(rec, &mic_a, wr, false, mm, true, pts, &g_mic_lvl);
        next_tick += dur;
        LONGLONG after = hx_now_hns();
        if (next_tick <= after) next_tick = after;
        else { DWORD wm = (DWORD)((next_tick - after + 9999LL) / 10000LL); WaitForSingleObject(rec->wake_ev, wm > 100u ? 100u : wm); }
    }

done:
    hx_audio_close(&sys_a); hx_audio_close(&mic_a);
    hx_grab_scratch_free(&grab_sc);
    if (odc && oold) SelectObject(odc, oold);
    if (obmp) DeleteObject(obmp);
    if (odc) DeleteDC(odc);
    if (sdc) ReleaseDC(NULL, sdc);
    AcquireSRWLockShared(&g_mu); bool cancelled = g_cancel; ReleaseSRWLockShared(&g_mu);
    if (!cancelled && !failed && on && wr) {
        if (sys_a.has_stream && !sys_a.wrote_any) (void)hx_write_sample(wr, sys_a.idx, NULL, 4096u, 0, 213333LL);
        if (mic_a.has_stream && !mic_a.wrote_any) (void)hx_write_sample(wr, mic_a.idx, NULL, 4096u, 0, 213333LL);
        HRESULT fhr = IMFSinkWriter_Finalize(wr);
        HX_REL(wr);
        if (FAILED(fhr)) hx_set_err_hr("Failed to finalize recording", fhr);
        else {
            bool commit = false;
            AcquireSRWLockExclusive(&g_mu);
            if (g_rec == rec && !g_cancel) { g_committing = true; commit = true; }
            ReleaseSRWLockExclusive(&g_mu);
            if (commit && hx_commit_file(rec->temp_w, rec->final_w)) final_st = HEX_REC_IDLE;
        }
    } else {
        HX_REL(wr);
        if (!cancelled && !failed && !on) hx_set_err("No video frames were captured", false);
        if (cancelled) final_st = HEX_REC_IDLE;
    }
    if (rec->temp_w) DeleteFileW(rec->temp_w);
    if (rec->temp_dir_w) RemoveDirectoryW(rec->temp_dir_w);
    if (mf_ok) (void)MFShutdown();
    if (co == S_OK || co == S_FALSE) CoUninitialize();
    AcquireSRWLockExclusive(&g_mu);
    if (g_rec == rec) {
        uint64_t res = (g_cancel && !g_committing) ? HEX_REC_IDLE : final_st;
        hx_set_state(res); g_elapsed_ms = 0; g_run_since_ms = 0; hx_zero_levels();
        if (res == HEX_REC_IDLE) g_last_error[0] = '\0';
        g_cancel = false; g_committing = false; g_rec = NULL;
        WakeAllConditionVariable(&g_cv);
    }
    ReleaseSRWLockExclusive(&g_mu);
    hex_mac_wake_ui();
    hx_rec_cleanup(rec, false);
    return 0;
}

// ---- Public hex_mac_* exports (11 symbols) ----
uint64_t hex_mac_screen_rec_start(uint64_t mode, uint64_t display_or_wid, double x, double y, double w, double h,
                                  uint64_t fps, uint64_t codec_hevc, uint64_t max_height, uint64_t scale_1x,
                                  uint64_t cap_system_audio, uint64_t cap_mic, const uint8_t *out_path, uint64_t out_len) {
    uint64_t cur = atomic_load_explicit(&g_state_atomic, memory_order_acquire);
    if (cur != HEX_REC_IDLE && cur != HEX_REC_FAILED) { hx_set_err("A recording is already in progress", false); return 0u; }
    if (mode > 2u || !out_path || !out_len || out_len > 4096u || memchr(out_path, 0, (size_t)out_len)) {
        hx_set_err("Invalid recording start parameters", true); return 0u;
    }
    wchar_t *fw = hx_utf8_to_wide(out_path, out_len);
    if (!fw || !fw[0]) { free(fw); hx_set_err("Recording output path is not valid UTF-8", true); return 0u; }
    DWORD a = GetFileAttributesW(fw);
    if ((a != INVALID_FILE_ATTRIBUTES &&
         (a & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE))) ||
        hex_mac_win_is_reparse(out_path, out_len)) {
        free(fw); hx_set_err("Recording output path is a directory or symlink", true); return 0u;
    }
    size_t cut = wcslen(fw);
    while (cut > 0 && fw[cut - 1u] != L'\\' && fw[cut - 1u] != L'/') cut--;
    while (cut > 0 && (fw[cut - 1u] == L'\\' || fw[cut - 1u] == L'/')) cut--;
    wchar_t *parent = (wchar_t *)calloc(cut + 2u, sizeof(wchar_t));
    if (!parent) { free(fw); hx_set_err("Failed to allocate path buffer", true); return 0u; }
    if (cut > 0) memcpy(parent, fw, cut * sizeof(wchar_t));
    else if (fw[0] != L'\\' && fw[0] != L'/') parent[0] = L'.';
    if (!hx_win_mkdirs(parent)) { free(parent); free(fw); hx_set_err("Failed to create output directory", true); return 0u; }

    size_t dc = wcslen(parent) + 80u;
    wchar_t *td = (wchar_t *)malloc(dc * sizeof(wchar_t)), *tw = (wchar_t *)malloc((dc + 24u) * sizeof(wchar_t));
    bool made = false;
    for (int i = 0; td && tw && i < 16 && !made; i++) {
        uint32_t seq = atomic_fetch_add_explicit(&g_tmp_seq, 1u, memory_order_relaxed);
        _snwprintf(td, dc, L"%ls\\.hex-rec-%lu-%llu-%u", parent, (unsigned long)GetCurrentProcessId(),
                   (unsigned long long)GetTickCount64(), (unsigned)seq);
        td[dc - 1u] = L'\0';
        if (!(made = (CreateDirectoryW(td, NULL) != 0)) && GetLastError() != ERROR_ALREADY_EXISTS) break;
    }
    if (made) { _snwprintf(tw, dc + 24u, L"%ls\\recording.mp4", td); tw[dc + 23u] = L'\0'; }
    free(parent);
    HxRecorder *rec = made ? (HxRecorder *)calloc(1, sizeof(*rec)) : NULL;
    if (!rec || !(rec->wake_ev = CreateEventW(NULL, FALSE, FALSE, NULL))) {
        if (made) RemoveDirectoryW(td);
        free(td); free(tw); free(fw); free(rec);
        hx_set_err("Failed to create temporary recording directory", true); return 0u;
    }
    *rec = (HxRecorder){ .mode = mode, .wid = display_or_wid, .fps = fps, .max_h = max_height,
        .cap_sys = cap_system_audio, .cap_mic = cap_mic, .ax = x, .ay = y, .aw = w, .ah = h,
        .hevc = codec_hevc != 0u, .scale_1x = scale_1x != 0u, .final_w = fw, .temp_w = tw,
        .temp_dir_w = td, .wake_ev = rec->wake_ev, .pause_start_hns = -1 };

    AcquireSRWLockExclusive(&g_mu);
    if (g_rec || (g_state != HEX_REC_IDLE && g_state != HEX_REC_FAILED)) {
        ReleaseSRWLockExclusive(&g_mu); hx_rec_cleanup(rec, true);
        hx_set_err("A recording is already in progress", false); return 0u;
    }
    g_last_error[0] = '\0'; rec->start_req_ms = hx_now_ms();
    g_rec = rec; g_cancel = false; g_committing = false; g_elapsed_ms = 0; g_run_since_ms = 0;
    atomic_store_explicit(&g_mic_muted, 0u, memory_order_release);
    atomic_store_explicit(&g_sys_muted, 0u, memory_order_release);
    atomic_store_explicit(&g_video_offset_ms, 0u, memory_order_release);
    hx_zero_levels(); hx_set_state(HEX_REC_STARTING);
    HANDLE th = CreateThread(NULL, 0, hx_rec_thread, rec, 0, NULL);
    if (!th) {
        g_rec = NULL; hx_set_state(HEX_REC_IDLE); ReleaseSRWLockExclusive(&g_mu);
        hx_rec_cleanup(rec, true); hx_set_err("Failed to start recording thread", true); return 0u;
    }
    ReleaseSRWLockExclusive(&g_mu);
    CloseHandle(th);
    return 1u;
}

uint64_t hex_mac_screen_rec_pause(uint64_t paused) {
    bool ok = false;
    AcquireSRWLockExclusive(&g_mu);
    if (g_rec) {
        LONGLONG nh = hx_now_hns(); uint64_t nm = (uint64_t)(nh / 10000LL);
        if (paused && g_state == HEX_REC_RECORDING) {
            if (nm > g_run_since_ms) g_elapsed_ms += nm - g_run_since_ms;
            g_rec->pause_start_hns = nh; hx_zero_levels(); hx_set_state(HEX_REC_PAUSED);
            SetEvent(g_rec->wake_ev); ok = true;
        } else if (!paused && g_state == HEX_REC_PAUSED) {
            if (g_rec->pause_start_hns >= 0 && nh > g_rec->pause_start_hns) g_rec->paused_hns += nh - g_rec->pause_start_hns;
            g_rec->pause_start_hns = -1; g_run_since_ms = nm; hx_set_state(HEX_REC_RECORDING);
            SetEvent(g_rec->wake_ev); ok = true;
        }
    }
    ReleaseSRWLockExclusive(&g_mu);
    if (ok) hex_mac_wake_ui();
    return ok ? 1u : 0u;
}

uint64_t hex_mac_screen_rec_set_audio_mute(uint64_t mic_muted, uint64_t sys_muted) {
    atomic_store_explicit(&g_mic_muted, mic_muted ? 1u : 0u, memory_order_release);
    atomic_store_explicit(&g_sys_muted, sys_muted ? 1u : 0u, memory_order_release);
    if (mic_muted) atomic_store_explicit(&g_mic_lvl, 0u, memory_order_relaxed);
    if (sys_muted) atomic_store_explicit(&g_sys_lvl, 0u, memory_order_relaxed);
    return 1u;
}

uint64_t hex_mac_screen_rec_set_effects_flags(uint64_t flags) {
    atomic_store_explicit(&g_fx_flags, flags & 3ull, memory_order_release);
    return 1u;
}

uint64_t hex_mac_screen_rec_stop(uint64_t mode) {
    bool cancel = (mode == 1u), wait = (mode == 2u), changed = false, drained = true;
    AcquireSRWLockExclusive(&g_mu);
    if (!g_rec || g_state == HEX_REC_IDLE || g_state == HEX_REC_FAILED || (cancel && g_committing)) {
        ReleaseSRWLockExclusive(&g_mu); return 0u;
    }
    if (cancel) g_cancel = true;
    HxRecorder *rec = g_rec;
    hx_zero_levels();
    if (g_state == HEX_REC_STARTING || g_state == HEX_REC_RECORDING || g_state == HEX_REC_PAUSED) {
        if (g_state == HEX_REC_RECORDING) { uint64_t nm = hx_now_ms(); if (nm > g_run_since_ms) g_elapsed_ms += nm - g_run_since_ms; }
        hx_set_state(HEX_REC_STOPPING); changed = true;
    }
    SetEvent(rec->wake_ev);
    if (wait) {
        for (uint64_t dl = hx_now_ms() + 5000ull; g_rec == rec; ) {
            uint64_t nm = hx_now_ms();
            if (nm >= dl || !SleepConditionVariableSRW(&g_cv, &g_mu, (DWORD)(dl - nm), 0)) break;
        }
        drained = (g_rec != rec);
    }
    ReleaseSRWLockExclusive(&g_mu);
    if (changed && !wait) hex_mac_wake_ui();
    return wait ? (drained ? 1u : 0u) : 1u;
}

uint64_t hex_mac_screen_rec_status(void) { return atomic_load_explicit(&g_state_atomic, memory_order_acquire); }

uint64_t hex_mac_screen_rec_elapsed_ms(void) {
    AcquireSRWLockShared(&g_mu);
    uint64_t el = (g_state == HEX_REC_IDLE || g_state == HEX_REC_FAILED) ? 0u : g_elapsed_ms;
    if (g_state == HEX_REC_RECORDING) { uint64_t nm = hx_now_ms(); if (nm > g_run_since_ms) el += nm - g_run_since_ms; }
    ReleaseSRWLockShared(&g_mu);
    return el;
}

uint64_t hex_mac_screen_rec_last_error(uint8_t *out, uint64_t cap) {
    if (!out || !cap) return 0u;
    AcquireSRWLockShared(&g_mu);
    uint64_t n = hex_utf8_safe_prefix(g_last_error, (uint64_t)strlen(g_last_error), cap);
    if (n) memcpy(out, g_last_error, (size_t)n);
    ReleaseSRWLockShared(&g_mu);
    return n;
}

uint64_t hex_mac_screen_rec_levels(float *out, uint64_t cap) {
    if (!out || cap < 2u) return 0u;
    uint32_t mb = atomic_load_explicit(&g_mic_lvl, memory_order_relaxed);
    uint32_t sb = atomic_load_explicit(&g_sys_lvl, memory_order_relaxed);
    memcpy(&out[0], &mb, sizeof(float)); memcpy(&out[1], &sb, sizeof(float));
    return 2u;
}

uint64_t hex_mac_screen_rec_set_mic_uid(const uint8_t *uid, uint64_t len) {
    if (!uid && len > 0u) return 0u;
    if (len > 0u && memchr(uid, 0, (size_t)len)) return 0u;
    AcquireSRWLockExclusive(&g_mu);
    uint64_t n = len ? hex_utf8_safe_prefix((const char *)uid, len, sizeof(g_mic_uid) - 1u) : 0u;
    if (n) memcpy(g_mic_uid, uid, (size_t)n);
    g_mic_uid[n] = '\0';
    ReleaseSRWLockExclusive(&g_mu);
    return 1u;
}

uint64_t hex_mac_screen_rec_video_offset_ms(void) { return atomic_load_explicit(&g_video_offset_ms, memory_order_acquire); }
