// Native Windows 11 floating Camera PiP overlay for screen recording (mirrors mac/cam_pip_mac.m).
// Non-activating, draggable, intentionally NOT excluded from capture so screen recordings include it.
// Captures via Media Foundation async IMFSourceReader (MFVideoFormat_RGB32, mirrored horizontally)
// on a single serial background MTA thread that releases the camera immediately on close.
// Exact 1 export: hex_mac_cam_pip_set.
#include "glass_win.h"
#include <windowsx.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>

#define CP_CLASS      L"BloodHexCamPip"
#define CP_TITLE      L"HexCameraPiP"
#define CP_TMR_ENTER  1u
#define CP_WM_LAYOUT  (WM_APP + 51)
#define CP_WM_CLOSE   (WM_APP + 52)
#define CP_WM_FRAME   (WM_APP + 53)
#define CP_WM_FAIL    (WM_APP + 54)
#define CP_FIRST_VID  ((DWORD)0xfffffffcu) // MF_SOURCE_READER_FIRST_VIDEO_STREAM
#define CP_REL(p)     do { if (p) { (p)->lpVtbl->Release(p); (p) = NULL; } } while (0)

static const double CP_MIN_SZ = 64.0, CP_MAX_SZ = 600.0, CP_DEF_SZ = 180.0, CP_DEF_INSET = 48.0;
static const float  CP_PAD_X = 24.0f, CP_PAD_T = 18.0f, CP_PAD_B = 30.0f;

// Internal-linkage GUIDs (never INITGUID; zero duplicate external symbols).
static const GUID kCp_IID_IUnknown    = { 0x00000000, 0x0000, 0x0000, { 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 } };
static const GUID kCp_IID_MediaSource = { 0x279a808d, 0xaec7, 0x40c8, { 0x9c, 0x6b, 0xa6, 0xb4, 0x92, 0xc7, 0x8a, 0x66 } };
static const GUID kCp_IID_2DBuffer    = { 0x7dc9d5f9, 0x9ed9, 0x44ec, { 0x9b, 0xbf, 0x06, 0x00, 0xbb, 0x58, 0x9f, 0xbb } };
static const GUID kCp_IID_ReaderCb    = { 0xdeec8d99, 0xfa1d, 0x4d82, { 0x84, 0xc2, 0x2c, 0x89, 0x69, 0x94, 0x48, 0x67 } };
static const GUID kCp_DevSrcType      = { 0xc60ac5fe, 0x252a, 0x478f, { 0xa0, 0xef, 0xbc, 0x8f, 0xa5, 0xf7, 0xca, 0xd3 } };
static const GUID kCp_VidCapGuid      = { 0x8ac3587a, 0x4ae7, 0x42d8, { 0x99, 0xe0, 0x0a, 0x60, 0x13, 0xee, 0xf9, 0x0f } };
static const GUID kCp_AsyncCb         = { 0x1e3dbeac, 0xbb43, 0x4c35, { 0xb5, 0x07, 0xcd, 0x64, 0x44, 0x64, 0xc9, 0x65 } };
static const GUID kCp_EnableVidProc   = { 0xfb394f3d, 0xccf1, 0x42ee, { 0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d } };
static const GUID kCp_DisconnOnShut   = { 0x56b67165, 0x219e, 0x456d, { 0xa2, 0x2e, 0x2d, 0x30, 0x04, 0xc7, 0xfe, 0x56 } };
static const GUID kCp_MT_Major        = { 0x48eba18e, 0xf8c9, 0x4687, { 0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f } };
static const GUID kCp_MT_Sub          = { 0xf7e34c9a, 0x42e8, 0x4714, { 0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5 } };
static const GUID kCp_MT_Video        = { 0x73646976, 0x0000, 0x0010, { 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71 } };
static const GUID kCp_Fmt_RGB32       = { 0x00000016, 0x0000, 0x0010, { 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71 } };
static const GUID kCp_MT_FrameSize    = { 0x1652c33d, 0xd6b2, 0x4012, { 0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d } };
static const GUID kCp_MT_Stride       = { 0x644b4e48, 0x1e02, 0x4516, { 0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6 } };

typedef struct { uint64_t seq, gen, shape; double ax, ay, size_pt; } CpLayoutMsg;

typedef struct {
    uint64_t shape;
    float w, h, r, dpi;
    double ax, ay, size_pt;
    int win_x, win_y;
    bool visible, has_user_origin, dragging, dark, enter_running;
    POINT user_origin; // visible frame top-left in screen px
    POINT drag_ms, drag_box;
    HgTrack scale;
    double last_tick;
} CpUi;

// Shared lock ordering: g_cp_lock (seq/gen/hwnd/worker) and g_cp_frame_lock are never nested.
static SRWLOCK g_cp_lock = SRWLOCK_INIT;
static uint64_t g_cp_seq = 0, g_cp_cseq = 0, g_cp_applied_cseq = 0, g_cp_gen = 0;
static bool g_cp_want = false, g_cp_worker_running = false;
static HANDLE g_cp_wake_ev = NULL;
static HWND g_cp_hwnd = NULL;
static DWORD g_cp_tid = 0;
static bool g_cp_cls_reg = false;

static SRWLOCK g_cp_frame_lock = SRWLOCK_INIT;
static uint8_t *g_cp_frame = NULL;
static size_t g_cp_frame_cap = 0;
static uint32_t g_cp_fw = 0, g_cp_fh = 0;
static uint64_t g_cp_frame_gen = 0;
static _Atomic bool g_cp_frame_posted = false;

static CpUi g_cp = { .dpi = 96.0f };
static HgGfx g_cp_gfx = { 0 };
static HgSurface g_cp_surf = { 0 };

#ifdef HEX_WIN_OVERLAY_TEST
static bool g_cp_test_headless = true;
static bool g_cp_test_no_cam = true;
static bool g_cp_test_deny_privacy = false;
static bool g_cp_test_has_wa = false;
static RECT g_cp_test_wa = { 0, 0, 1280, 672 };
#endif

// ---- Pure geometry, clamping, hit-testing & RGB32 mirror helpers ----
static void cp_geometry(uint64_t shape, double size_pt, float *w, float *h, float *r) {
    double s = (isfinite(size_pt) && size_pt > 0.0) ? size_pt : CP_DEF_SZ;
    s = fmin(fmax(s, CP_MIN_SZ), CP_MAX_SZ);
    uint64_t kind = shape % 3u;
    if (kind == 1u) { *w = (float)round(s); *h = (float)round(s); *r = 24.0f; }
    else if (kind == 2u) { *w = (float)round(s * 0.78); *h = (float)round(s * 1.12); *r = 24.0f; }
    else { *w = (float)round(s); *h = (float)round(s); *r = *w * 0.5f; }
}
static void cp_clamp_px(float *x, float *y, float bw, float bh, RECT wa) {
    float min_x = (float)wa.left, max_x = fmaxf(min_x, (float)wa.right - bw);
    float min_y = (float)wa.top,  max_y = fmaxf(min_y, (float)wa.bottom - bh);
    *x = roundf(fminf(fmaxf(*x, min_x), max_x));
    *y = roundf(fminf(fmaxf(*y, min_y), max_y));
}
static bool cp_pt_in_rrect(HgRect box, float rad, float x, float y) {
    if (!hg_pt_in(box, x, y)) return false;
    float r = fminf(rad, fminf(hg_rw(box), hg_rh(box)) * 0.5f);
    if (r <= 0.5f) return true;
    float cx = hg_clampf(x, box.l + r, box.r - r), cy = hg_clampf(y, box.t + r, box.b - r);
    float dx = x - cx, dy = y - cy;
    return dx * dx + dy * dy <= r * r;
}
// Copies an RGB32 (BGRX) frame into opaque top-down PBGRA, mirrored horizontally for selfie preview.
// When from_scanline0 is true (IMF2DBuffer::Lock2D), src points to row 0 even if stride < 0.
// When from_scanline0 is false (IMFMediaBuffer::Lock), src points to buffer start and buf_len is checked.
static bool cp_mirror_rgb32_to_pbgra(const uint8_t *src, size_t buf_len, LONG stride, bool from_scanline0,
                                     uint32_t w, uint32_t h, uint8_t *dst) {
    if (!src || !dst || w == 0 || h == 0 || w > 4096u || h > 4096u) return false;
    size_t row_bytes = (size_t)w * 4u;
    int64_t st = (stride == 0) ? (int64_t)row_bytes : (int64_t)stride;
    uint64_t abs_st = (uint64_t)(st < 0 ? -st : st);
    if (abs_st < row_bytes) return false;
    const uint8_t *row0 = src;
    if (!from_scanline0) {
        uint64_t need = (uint64_t)(h - 1u) * abs_st + row_bytes;
        if (need > (uint64_t)buf_len) return false;
        if (st < 0) row0 = src + (size_t)(h - 1u) * (size_t)abs_st;
    }
    for (uint32_t y = 0; y < h; y++) {
        const uint8_t *sr = row0 + (ptrdiff_t)((int64_t)y * st);
        uint8_t *dr = dst + (size_t)y * row_bytes;
        for (uint32_t x = 0; x < w; x++) {
            const uint8_t *sp = sr + (size_t)(w - 1u - x) * 4u;
            uint8_t *dp = dr + (size_t)x * 4u;
            dp[0] = sp[0]; dp[1] = sp[1]; dp[2] = sp[2]; dp[3] = 255u;
        }
    }
    return true;
}

// ---- Windows camera privacy consent check (fast, read-only, never prompts) ----
static bool cp_reg_is_deny(HKEY root, const wchar_t *sub) {
    wchar_t val[32] = { 0 }; DWORD cb = sizeof(val);
    if (RegGetValueW(root, sub, L"Value", RRF_RT_REG_SZ, NULL, val, &cb) != ERROR_SUCCESS) return false;
    return _wcsicmp(val, L"Deny") == 0;
}
static bool cp_privacy_denied(void) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_cp_test_no_cam) return g_cp_test_deny_privacy;
#endif
    static const wchar_t *kBase = L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam";
    static const wchar_t *kDesk = L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam\\NonPackaged";
    return cp_reg_is_deny(HKEY_LOCAL_MACHINE, kBase) || cp_reg_is_deny(HKEY_CURRENT_USER, kBase) || cp_reg_is_deny(HKEY_CURRENT_USER, kDesk);
}

// ---- Drawing ----
static void cp_draw(HgGfx *g, float w, float h, float r, float scale, bool dark, float dpi,
                    const uint8_t *px, uint32_t fw, uint32_t fh) {
    float cx = CP_PAD_X + w * 0.5f, cy = CP_PAD_T + h * 0.5f;
    float s = hg_clampf(scale, 0.5f, 1.15f);
    if (fabsf(s - 1.0f) > 0.001f) {
        HgMat m = { s, 0, 0, s, cx * (1.0f - s), cy * (1.0f - s) };
        hg_set_transform(g, &m);
    }
    HgRect box = hg_rc(CP_PAD_X, CP_PAD_T, w, h);
    float hair = fmaxf(0.75f, 96.0f / (dpi > 48.0f ? dpi : 96.0f));
    hg_draw_shadow_rrect(g, box, r, dark ? 18.0f : 16.0f, 6.0f, dark ? 0.44f : 0.24f);
    hg_draw_shadow_rrect(g, box, r, 4.0f, 1.5f, dark ? 0.36f : 0.16f);
    hg_stroke_rrect(g, hg_inset(box, -0.5f, -0.5f), r + 0.5f, 1.0f, hg_gray(0, dark ? 0.48f : 0.14f));
    hg_fill_rrect(g, box, r, hg_rgba(HG_SMOKE, 1.0f));
    if (px && fw > 0 && fh > 0) {
        hg_draw_pbgra(g, px, fw, fh, box, r, true, 1.0f);
    } else {
        hg_draw_icon(g, 0xE714, box, fminf(w, h) * 0.22f, hg_gray(255, 0.38f));
    }
    HgRect ir = hg_inset(box, hair * 0.5f, hair * 0.5f);
    hg_stroke_rrect_vgrad(g, ir, hg_inner_r(r, hair * 0.5f), hair,
                          hg_rgba(0xFFFFFFu, dark ? 0.40f : 0.55f),
                          hg_rgba(0xFFFFFFu, dark ? 0.14f : 0.20f));
    hg_set_transform(g, &k_hg_ident);
}

// ---- Async IMFSourceReaderCallback (COM-refcounted, zero UAF during teardown) ----
typedef struct {
    IMFSourceReaderCallback iface;
    LONG refs;
    SRWLOCK mu;
    HANDLE ready_ev, flush_ev;
    IMFSample *sample;
    HRESULT status;
    DWORD flags;
    bool has_result, stopped;
} CpReaderCb;

static HRESULT STDMETHODCALLTYPE cp_cb_qi(IMFSourceReaderCallback *self, REFIID riid, void **out) {
    if (!out) return E_POINTER;
    if (IsEqualGUID(riid, &kCp_IID_IUnknown) || IsEqualGUID(riid, &kCp_IID_ReaderCb)) {
        *out = self; self->lpVtbl->AddRef(self); return S_OK;
    }
    *out = NULL; return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE cp_cb_addref(IMFSourceReaderCallback *self) {
    return (ULONG)InterlockedIncrement(&((CpReaderCb *)self)->refs);
}
static ULONG STDMETHODCALLTYPE cp_cb_release(IMFSourceReaderCallback *self) {
    CpReaderCb *cb = (CpReaderCb *)self;
    LONG n = InterlockedDecrement(&cb->refs);
    if (n == 0) {
        CP_REL(cb->sample);
        if (cb->ready_ev) CloseHandle(cb->ready_ev);
        if (cb->flush_ev) CloseHandle(cb->flush_ev);
        free(cb);
    }
    return (ULONG)n;
}
static HRESULT STDMETHODCALLTYPE cp_cb_on_read(IMFSourceReaderCallback *self, HRESULT hr, DWORD idx,
                                               DWORD flags, LONGLONG ts, IMFSample *samp) {
    (void)idx; (void)ts;
    CpReaderCb *cb = (CpReaderCb *)self;
    AcquireSRWLockExclusive(&cb->mu);
    if (!cb->stopped) {
        CP_REL(cb->sample);
        if (samp) { IMFSample_AddRef(samp); cb->sample = samp; }
        cb->status = hr; cb->flags = flags; cb->has_result = true;
        SetEvent(cb->ready_ev);
    }
    ReleaseSRWLockExclusive(&cb->mu);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE cp_cb_on_flush(IMFSourceReaderCallback *self, DWORD idx) {
    (void)idx;
    SetEvent(((CpReaderCb *)self)->flush_ev);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE cp_cb_on_event(IMFSourceReaderCallback *self, DWORD idx, IMFMediaEvent *ev) {
    (void)self; (void)idx; (void)ev; return S_OK;
}
static IMFSourceReaderCallbackVtbl kCpCbVtbl = {
    cp_cb_qi, cp_cb_addref, cp_cb_release, cp_cb_on_read, cp_cb_on_flush, cp_cb_on_event
};
static CpReaderCb *cp_cb_create(void) {
    CpReaderCb *cb = (CpReaderCb *)calloc(1, sizeof(*cb));
    if (!cb) return NULL;
    cb->iface.lpVtbl = &kCpCbVtbl; cb->refs = 1; InitializeSRWLock(&cb->mu);
    cb->ready_ev = CreateEventW(NULL, FALSE, FALSE, NULL);
    cb->flush_ev = CreateEventW(NULL, FALSE, FALSE, NULL);
    if (!cb->ready_ev || !cb->flush_ev) { cp_cb_release(&cb->iface); return NULL; }
    return cb;
}

// ---- Background MTA Media Foundation capture worker ----
static bool cp_gen_active(uint64_t gen) {
    AcquireSRWLockShared(&g_cp_lock); bool ok = g_cp_want && g_cp_gen == gen; ReleaseSRWLockShared(&g_cp_lock);
    return ok;
}
static void cp_publish_frame(uint64_t gen, const uint8_t *src, size_t len, LONG stride, bool s0, uint32_t w, uint32_t h) {
    if (!src || !w || !h || w > 4096u || h > 4096u) return;
    size_t need = (size_t)w * (size_t)h * 4u;
    AcquireSRWLockExclusive(&g_cp_frame_lock);
    if (g_cp_frame_cap < need) {
        uint8_t *nb = (uint8_t *)realloc(g_cp_frame, need);
        if (!nb) { ReleaseSRWLockExclusive(&g_cp_frame_lock); return; }
        g_cp_frame = nb; g_cp_frame_cap = need;
    }
    bool ok = cp_mirror_rgb32_to_pbgra(src, len, stride, s0, w, h, g_cp_frame);
    if (ok) { g_cp_fw = w; g_cp_fh = h; g_cp_frame_gen = gen; }
    ReleaseSRWLockExclusive(&g_cp_frame_lock);
    if (!ok) return;
    bool prev = atomic_exchange_explicit(&g_cp_frame_posted, true, memory_order_acq_rel);
    if (!prev) {
        AcquireSRWLockShared(&g_cp_lock); HWND hw = (g_cp_want && g_cp_gen == gen) ? g_cp_hwnd : NULL; ReleaseSRWLockShared(&g_cp_lock);
        if (!hw || !PostMessageW(hw, CP_WM_FRAME, (WPARAM)gen, 0))
            atomic_store_explicit(&g_cp_frame_posted, false, memory_order_release);
    }
}
static void cp_clear_frame(void) {
    AcquireSRWLockExclusive(&g_cp_frame_lock);
    free(g_cp_frame); g_cp_frame = NULL; g_cp_frame_cap = 0; g_cp_fw = g_cp_fh = 0; g_cp_frame_gen = 0;
    ReleaseSRWLockExclusive(&g_cp_frame_lock);
    atomic_store_explicit(&g_cp_frame_posted, false, memory_order_release);
}
static bool cp_read_format(IMFSourceReader *rd, uint32_t *ow, uint32_t *oh, LONG *ostride) {
    IMFMediaType *mt = NULL;
    if (FAILED(IMFSourceReader_GetCurrentMediaType(rd, CP_FIRST_VID, &mt)) || !mt) return false;
    UINT64 sz = 0; UINT32 st_u = 0;
    HRESULT hr = IMFMediaType_GetUINT64(mt, &kCp_MT_FrameSize, &sz);
    uint32_t w = (uint32_t)(sz >> 32), h = (uint32_t)(sz & 0xffffffffu);
    if (FAILED(hr) || w < 16u || h < 16u || w > 4096u || h > 4096u) { CP_REL(mt); return false; }
    LONG st = (LONG)(w * 4u);
    if (SUCCEEDED(IMFMediaType_GetUINT32(mt, &kCp_MT_Stride, &st_u))) st = (LONG)(INT32)st_u;
    else { LONG ds = 0; if (SUCCEEDED(MFGetStrideForBitmapInfoHeader(22u, w, &ds)) && ds != 0) st = ds; }
    CP_REL(mt);
    *ow = w; *oh = h; *ostride = st;
    return true;
}
static bool cp_configure_rgb32(IMFSourceReader *rd, uint32_t *ow, uint32_t *oh, LONG *ostride) {
    // Prefer a native mode near 640x480 (mirrors AVCaptureSessionPreset640x480) to avoid 4K decode cost.
    IMFMediaType *best = NULL; int64_t best_score = INT64_MAX;
    for (DWORD i = 0; i < 64u; i++) {
        IMFMediaType *nt = NULL;
        if (FAILED(IMFSourceReader_GetNativeMediaType(rd, CP_FIRST_VID, i, &nt)) || !nt) break;
        UINT64 sz = 0;
        if (SUCCEEDED(IMFMediaType_GetUINT64(nt, &kCp_MT_FrameSize, &sz))) {
            int64_t w = (int64_t)(sz >> 32), h = (int64_t)(sz & 0xffffffffu);
            if (w >= 320 && h >= 240 && w <= 1920 && h <= 1080) {
                int64_t sc = llabs(w - 640) + llabs(h - 480) * 2 + (h < 480 ? 2000 : 0);
                if (sc < best_score) { best_score = sc; CP_REL(best); best = nt; nt = NULL; }
            }
        }
        CP_REL(nt);
    }
    if (best) { (void)IMFSourceReader_SetCurrentMediaType(rd, CP_FIRST_VID, NULL, best); CP_REL(best); }
    IMFMediaType *out = NULL;
    if (FAILED(MFCreateMediaType(&out))) return false;
    HRESULT hr = IMFMediaType_SetGUID(out, &kCp_MT_Major, &kCp_MT_Video);
    if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(out, &kCp_MT_Sub, &kCp_Fmt_RGB32);
    if (SUCCEEDED(hr)) hr = IMFSourceReader_SetCurrentMediaType(rd, CP_FIRST_VID, NULL, out);
    CP_REL(out);
    return SUCCEEDED(hr) && cp_read_format(rd, ow, oh, ostride);
}
static void cp_consume_sample(uint64_t gen, IMFSample *samp, uint32_t w, uint32_t h, LONG def_stride) {
    IMFMediaBuffer *buf = NULL;
    if (FAILED(IMFSample_ConvertToContiguousBuffer(samp, &buf)) || !buf) return;
    IMF2DBuffer *b2 = NULL;
    if (SUCCEEDED(IMFMediaBuffer_QueryInterface(buf, &kCp_IID_2DBuffer, (void **)&b2)) && b2) {
        BYTE *s0 = NULL; LONG pitch = 0;
        if (SUCCEEDED(IMF2DBuffer_Lock2D(b2, &s0, &pitch)) && s0) {
            cp_publish_frame(gen, s0, 0, pitch, true, w, h);
            (void)IMF2DBuffer_Unlock2D(b2);
        }
        CP_REL(b2);
    } else {
        BYTE *ptr = NULL; DWORD cur = 0;
        if (SUCCEEDED(IMFMediaBuffer_Lock(buf, &ptr, NULL, &cur)) && ptr) {
            cp_publish_frame(gen, ptr, (size_t)cur, def_stride, false, w, h);
            (void)IMFMediaBuffer_Unlock(buf);
        }
    }
    CP_REL(buf);
}
static bool cp_run_session(uint64_t gen, HANDLE wake_ev) {
    IMFAttributes *da = NULL, *ra = NULL; IMFActivate **devs = NULL; UINT32 cnt = 0;
    IMFMediaSource *src = NULL; IMFSourceReader *rd = NULL; CpReaderCb *cb = NULL;
    bool ok = false;
    if (FAILED(MFCreateAttributes(&da, 1)) ||
        FAILED(IMFAttributes_SetGUID(da, &kCp_DevSrcType, &kCp_VidCapGuid)) ||
        FAILED(MFEnumDeviceSources(da, &devs, &cnt)) || !devs || cnt == 0) goto done;
    if (cp_gen_active(gen) && devs[0])
        (void)IMFActivate_ActivateObject(devs[0], &kCp_IID_MediaSource, (void **)&src);
    for (UINT32 i = 0; i < cnt; i++) CP_REL(devs[i]);
    CoTaskMemFree(devs); devs = NULL;
    if (!src || !cp_gen_active(gen)) goto done;

    cb = cp_cb_create();
    if (!cb || FAILED(MFCreateAttributes(&ra, 3)) ||
        FAILED(IMFAttributes_SetUINT32(ra, &kCp_EnableVidProc, TRUE)) ||
        FAILED(IMFAttributes_SetUINT32(ra, &kCp_DisconnOnShut, FALSE)) ||
        FAILED(IMFAttributes_SetUnknown(ra, &kCp_AsyncCb, (IUnknown *)&cb->iface)) ||
        FAILED(MFCreateSourceReaderFromMediaSource(src, ra, &rd)) || !rd) goto done;

    uint32_t w = 0, h = 0; LONG stride = 0;
    if (!cp_gen_active(gen) || !cp_configure_rgb32(rd, &w, &h, &stride)) goto done;

    HANDLE evs[2] = { wake_ev, cb->ready_ev };
    ok = true;
    while (cp_gen_active(gen)) {
        if (FAILED(IMFSourceReader_ReadSample(rd, CP_FIRST_VID, 0, NULL, NULL, NULL, NULL))) { ok = false; break; }
        DWORD wr = WaitForMultipleObjects(2, evs, FALSE, INFINITE);
        if (wr != WAIT_OBJECT_0 + 1) break; // wake_ev signaled (close/new gen) or wait error
        AcquireSRWLockExclusive(&cb->mu);
        IMFSample *samp = cb->sample; cb->sample = NULL;
        HRESULT hr = cb->status; DWORD fl = cb->flags; bool got = cb->has_result; cb->has_result = false;
        ReleaseSRWLockExclusive(&cb->mu);
        if (!got) { CP_REL(samp); continue; }
        if (FAILED(hr) || (fl & (MF_SOURCE_READERF_ERROR | MF_SOURCE_READERF_ENDOFSTREAM))) { CP_REL(samp); ok = false; break; }
        if ((fl & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) && !cp_read_format(rd, &w, &h, &stride)) { CP_REL(samp); ok = false; break; }
        if (samp && cp_gen_active(gen)) cp_consume_sample(gen, samp, w, h, stride);
        CP_REL(samp);
    }
done:
    if (cb) { AcquireSRWLockExclusive(&cb->mu); cb->stopped = true; CP_REL(cb->sample); ReleaseSRWLockExclusive(&cb->mu); }
    if (rd) {
        if (cb && SUCCEEDED(IMFSourceReader_Flush(rd, CP_FIRST_VID))) (void)WaitForSingleObject(cb->flush_ev, 250u);
        CP_REL(rd);
    }
    if (src) { (void)IMFMediaSource_Shutdown(src); CP_REL(src); } // turns off webcam LED immediately
    if (cb) cp_cb_release(&cb->iface);
    if (devs) { for (UINT32 i = 0; i < cnt; i++) CP_REL(devs[i]); CoTaskMemFree(devs); }
    CP_REL(ra); CP_REL(da);
    return ok;
}
static DWORD WINAPI cp_worker_main(LPVOID param) {
    HANDLE wake_ev = (HANDLE)param;
    HRESULT chr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    bool mf_ok = (SUCCEEDED(chr) || chr == RPC_E_CHANGED_MODE) && SUCCEEDED(MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET));
    for (;;) {
        AcquireSRWLockExclusive(&g_cp_lock);
        if (!g_cp_want) {
            g_cp_worker_running = false; g_cp_wake_ev = NULL;
            ReleaseSRWLockExclusive(&g_cp_lock);
            break;
        }
        uint64_t gen = g_cp_gen;
        ResetEvent(wake_ev); // discard stale wake from an earlier stop/start toggle
        ReleaseSRWLockExclusive(&g_cp_lock);

        bool ok = mf_ok && cp_run_session(gen, wake_ev);
        if (!ok) {
            AcquireSRWLockExclusive(&g_cp_lock);
            HWND hw = NULL;
            if (g_cp_want && g_cp_gen == gen) { g_cp_want = false; hw = g_cp_hwnd; }
            ReleaseSRWLockExclusive(&g_cp_lock);
            if (hw) (void)PostMessageW(hw, CP_WM_FAIL, (WPARAM)gen, 0);
        }
    }
    if (mf_ok) (void)MFShutdown();
    if (SUCCEEDED(chr)) CoUninitialize();
    CloseHandle(wake_ev);
    return 0;
}
static void cp_ensure_worker_locked(void) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_cp_test_no_cam) return;
#endif
    if (g_cp_worker_running) { if (g_cp_wake_ev) SetEvent(g_cp_wake_ev); return; }
    HANDLE ev = CreateEventW(NULL, FALSE, FALSE, NULL);
    if (!ev) return;
    g_cp_wake_ev = ev; g_cp_worker_running = true;
    HANDLE th = CreateThread(NULL, 0, cp_worker_main, ev, 0, NULL);
    if (th) CloseHandle(th);
    else { g_cp_worker_running = false; g_cp_wake_ev = NULL; CloseHandle(ev); }
}

// ---- UI-thread window management ----
static void cp_work_area(POINT pt, RECT *wa) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_cp_test_has_wa) { *wa = g_cp_test_wa; return; }
#endif
    hg_win_work_area(pt, wa);
}
static void cp_place_window(void) {
    float sc = g_cp.dpi / 96.0f, bw = g_cp.w * sc, bh = g_cp.h * sc;
    POINT probe = g_cp.has_user_origin ? (POINT){ g_cp.user_origin.x + (LONG)(bw * 0.5f), g_cp.user_origin.y + (LONG)(bh * 0.5f) } : (POINT){ 0, 0 };
    RECT wa; cp_work_area(probe, &wa);
    double ix = isfinite(g_cp.ax) ? g_cp.ax : CP_DEF_INSET;
    double iy = isfinite(g_cp.ay) ? g_cp.ay : CP_DEF_INSET;
    // Matches macOS bottom-left visibleFrame origin (NSMinX + ix, NSMinY + iy) in top-down Win32 coords.
    float bx = g_cp.has_user_origin ? (float)g_cp.user_origin.x : ((float)wa.left + (float)ix * sc);
    float by = g_cp.has_user_origin ? (float)g_cp.user_origin.y : ((float)wa.bottom - (float)iy * sc - bh);
    cp_clamp_px(&bx, &by, bw, bh, wa);
    if (g_cp.has_user_origin) g_cp.user_origin = (POINT){ (LONG)bx, (LONG)by };
    g_cp.win_x = (int)lroundf(bx - CP_PAD_X * sc);
    g_cp.win_y = (int)lroundf(by - CP_PAD_T * sc);
}
static void cp_present(bool allow_show) {
    if (!g_cp_hwnd || g_cp.w <= 0.0f || g_cp.h <= 0.0f) return;
    float sc = g_cp.dpi / 96.0f;
    int pw = (int)lroundf((g_cp.w + 2.0f * CP_PAD_X) * sc), ph = (int)lroundf((g_cp.h + CP_PAD_T + CP_PAD_B) * sc);
    if (!hg_surf_ensure(&g_cp_surf, pw, ph) || !hg_gfx_begin(&g_cp_gfx, &g_cp_surf, g_cp.dpi)) return;
    AcquireSRWLockShared(&g_cp_frame_lock);
    bool has_frame = (g_cp_frame && g_cp_fw > 0 && g_cp_fh > 0);
    cp_draw(&g_cp_gfx, g_cp.w, g_cp.h, g_cp.r, (float)g_cp.scale.x, g_cp.dark, g_cp.dpi,
            has_frame ? g_cp_frame : NULL, g_cp_fw, g_cp_fh);
    ReleaseSRWLockShared(&g_cp_frame_lock);
    if (!hg_gfx_end(&g_cp_gfx)) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_cp_test_headless) { SetWindowPos(g_cp_hwnd, HWND_TOPMOST, g_cp.win_x, g_cp.win_y, pw, ph, SWP_NOACTIVATE); return; }
#endif
    if (!allow_show && !g_cp.visible) return;
    hg_surf_present_layered(g_cp_hwnd, &g_cp_surf, g_cp.win_x, g_cp.win_y, 255);
    if (!g_cp.visible) { ShowWindow(g_cp_hwnd, SW_SHOWNOACTIVATE); g_cp.visible = true; }
}
static void cp_reset_ui_state(void) {
    g_cp.visible = g_cp.has_user_origin = g_cp.dragging = g_cp.enter_running = false;
    g_cp.w = g_cp.h = g_cp.r = 0.0f; g_cp.scale = hg_at(1.0); g_cp.last_tick = 0.0;
    cp_clear_frame();
    hg_surf_free(&g_cp_surf); hg_gfx_free(&g_cp_gfx);
}
static void cp_destroy_ui(bool stop_cam) {
    AcquireSRWLockExclusive(&g_cp_lock);
    HWND h = g_cp_hwnd; g_cp_hwnd = NULL; g_cp_tid = 0;
    if (stop_cam) { g_cp_want = false; ++g_cp_gen; if (g_cp_wake_ev) SetEvent(g_cp_wake_ev); }
    ReleaseSRWLockExclusive(&g_cp_lock);
    if (h) { KillTimer(h, CP_TMR_ENTER); DestroyWindow(h); }
    cp_reset_ui_state();
}
static void cp_apply_layout_ui(uint64_t seq, uint64_t gen, uint64_t shape, double ax, double ay, double size_pt);

static LRESULT CALLBACK cp_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    float sc = g_cp.dpi > 0.0f ? (g_cp.dpi / 96.0f) : 1.0f;
    switch (msg) {
    case WM_MOUSEACTIVATE: return MA_NOACTIVATE;
    case WM_NCHITTEST: {
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        return cp_pt_in_rrect(hg_rc(CP_PAD_X, CP_PAD_T, g_cp.w, g_cp.h), g_cp.r, (float)pt.x / sc, (float)pt.y / sc)
               ? HTCLIENT : HTTRANSPARENT;
    }
    case WM_LBUTTONDOWN:
        g_cp.dragging = true; GetCursorPos(&g_cp.drag_ms);
        g_cp.drag_box = (POINT){ (LONG)lroundf((float)g_cp.win_x + CP_PAD_X * sc),
                                 (LONG)lroundf((float)g_cp.win_y + CP_PAD_T * sc) };
        SetCapture(hwnd); return 0;
    case WM_MOUSEMOVE:
        if (g_cp.dragging) {
            POINT cur; GetCursorPos(&cur); RECT wa; cp_work_area(cur, &wa);
            float bx = (float)(g_cp.drag_box.x + cur.x - g_cp.drag_ms.x);
            float by = (float)(g_cp.drag_box.y + cur.y - g_cp.drag_ms.y);
            cp_clamp_px(&bx, &by, g_cp.w * sc, g_cp.h * sc, wa);
            g_cp.has_user_origin = true; g_cp.user_origin = (POINT){ (LONG)bx, (LONG)by };
            g_cp.win_x = (int)lroundf(bx - CP_PAD_X * sc); g_cp.win_y = (int)lroundf(by - CP_PAD_T * sc);
            SetWindowPos(hwnd, HWND_TOPMOST, g_cp.win_x, g_cp.win_y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
        return 0;
    case WM_LBUTTONUP:
        g_cp.dragging = false;
        if (GetCapture() == hwnd) ReleaseCapture();
        return 0;
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd) g_cp.dragging = false;
        return 0;
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) { SetCursor(LoadCursorW(NULL, g_cp.dragging ? IDC_SIZEALL : IDC_ARROW)); return TRUE; }
        break;
    case WM_TIMER:
        if (wp == CP_TMR_ENTER) {
            double now = hg_now_sec(), dt = g_cp.last_tick > 0.0 ? fmin(0.1, fmax(1.0 / 240.0, now - g_cp.last_tick)) : 0.008;
            g_cp.last_tick = now;
            bool mv = hg_step(&g_cp.scale, HG_C_ENTER, dt, 0.002);
            cp_present(false);
            if (!mv || (g_cp.scale.x == 1.0 && g_cp.scale.v == 0.0)) { KillTimer(hwnd, CP_TMR_ENTER); g_cp.enter_running = false; }
        }
        return 0;
    case WM_DPICHANGED:
        g_cp.dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96);
        cp_place_window(); cp_present(false); return 0;
    case WM_SETTINGCHANGE:
        if (lp && !wcscmp((const wchar_t *)lp, L"ImmersiveColorSet")) { g_cp.dark = hx_win_apps_use_dark_theme(); cp_present(false); }
        return 0;
    case CP_WM_FRAME:
        atomic_store_explicit(&g_cp_frame_posted, false, memory_order_release);
        if (!cp_gen_active((uint64_t)wp)) return 0;
        if (!g_cp.visible && !g_cp.enter_running) {
            if (hg_reduce_motion()) g_cp.scale = hg_at(1.0);
            else {
                g_cp.scale = hg_from(0.86, 1.0); g_cp.last_tick = hg_now_sec(); g_cp.enter_running = true;
#ifdef HEX_WIN_OVERLAY_TEST
                if (!g_cp_test_headless) SetTimer(hwnd, CP_TMR_ENTER, 8u, NULL);
#else
                SetTimer(hwnd, CP_TMR_ENTER, 8u, NULL);
#endif
            }
        }
        cp_present(true);
        return 0;
    case CP_WM_LAYOUT: {
        CpLayoutMsg *m = (CpLayoutMsg *)lp;
        if (m) { cp_apply_layout_ui(m->seq, m->gen, m->shape, m->ax, m->ay, m->size_pt); free(m); }
        return 0;
    }
    case CP_WM_FAIL: {
        AcquireSRWLockShared(&g_cp_lock); bool cur = (!g_cp_want && g_cp_gen == (uint64_t)wp); ReleaseSRWLockShared(&g_cp_lock);
        if (cur) cp_destroy_ui(false);
        return 0;
    }
    case CP_WM_CLOSE: {
        AcquireSRWLockShared(&g_cp_lock); bool cur = ((uint64_t)wp >= g_cp_seq); ReleaseSRWLockShared(&g_cp_lock);
        if (cur) { cp_destroy_ui(false); if ((uint64_t)wp > g_cp_applied_cseq) g_cp_applied_cseq = (uint64_t)wp; }
        return 0;
    }
    case WM_CLOSE: cp_destroy_ui(true); return 0;
    case WM_NCDESTROY: {
        RemovePropW(hwnd, L"NonRudeHWND");
        bool owned = false;
        AcquireSRWLockExclusive(&g_cp_lock);
        if (g_cp_hwnd == hwnd) {
            g_cp_hwnd = NULL; g_cp_tid = 0; owned = true;
            g_cp_want = false; ++g_cp_gen;
            if (g_cp_wake_ev) SetEvent(g_cp_wake_ev);
        }
        ReleaseSRWLockExclusive(&g_cp_lock);
        if (owned) cp_reset_ui_state();
        break;
    }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

static void cp_apply_layout_ui(uint64_t seq, uint64_t gen, uint64_t shape, double ax, double ay, double size_pt) {
    AcquireSRWLockShared(&g_cp_lock);
    uint64_t latest = g_cp_seq, cs = g_cp_cseq; bool want = g_cp_want && g_cp_gen == gen;
    ReleaseSRWLockShared(&g_cp_lock);
    if (seq < latest) return;
    if (cs > g_cp_applied_cseq) { cp_destroy_ui(false); g_cp_applied_cseq = cs; if (cs > seq) return; }
    if (!want) return;

    hx_win_init_once();
    if (!g_cp_cls_reg) {
        WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = cp_wnd_proc, .hInstance = GetModuleHandleW(NULL), .lpszClassName = CP_CLASS };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_cp_cls_reg = true;
    }
    if (!g_cp_hwnd) {
        HWND h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CP_CLASS,
                                 CP_TITLE, WS_POPUP, 0, 0, 180, 180, NULL, NULL, GetModuleHandleW(NULL), NULL);
        if (!h) {
            AcquireSRWLockExclusive(&g_cp_lock);
            if (g_cp_gen == gen) { g_cp_want = false; ++g_cp_gen; if (g_cp_wake_ev) SetEvent(g_cp_wake_ev); }
            ReleaseSRWLockExclusive(&g_cp_lock);
            return;
        }
        // Intentionally exclude_capture = false so screen recordings capture the webcam PiP.
        hg_win_apply_layered(h, false);
        AcquireSRWLockExclusive(&g_cp_lock);
        bool cur = (seq == g_cp_seq && g_cp_cseq <= seq && g_cp_want && g_cp_gen == gen);
        if (cur) { g_cp_hwnd = h; g_cp_tid = GetCurrentThreadId(); }
        ReleaseSRWLockExclusive(&g_cp_lock);
        if (!cur) { DestroyWindow(h); return; }
        g_cp.dpi = hg_win_dpi(h); g_cp.scale = hg_at(1.0); g_cp.has_user_origin = false;
    }
    g_cp.shape = shape % 3u; g_cp.ax = ax; g_cp.ay = ay; g_cp.size_pt = size_pt;
    g_cp.dark = hx_win_apps_use_dark_theme();
    cp_geometry(shape, size_pt, &g_cp.w, &g_cp.h, &g_cp.r);
    cp_place_window();
    AcquireSRWLockShared(&g_cp_frame_lock); bool has_f = (g_cp_frame && g_cp_frame_gen == gen && g_cp_fw > 0); ReleaseSRWLockShared(&g_cp_frame_lock);
    if (has_f || g_cp.visible) cp_present(has_f);
}

// ---- Exported C ABI (exact 1 symbol) ----
uint64_t hex_mac_cam_pip_set(uint64_t visible, uint64_t frame_shape, double anchor_x, double anchor_y, double size_pt) {
    if (visible == 0u) {
        AcquireSRWLockExclusive(&g_cp_lock);
        uint64_t seq = ++g_cp_seq; g_cp_cseq = seq;
        g_cp_want = false; ++g_cp_gen;
        if (g_cp_wake_ev) SetEvent(g_cp_wake_ev);
        HWND h = g_cp_hwnd; DWORD tid = g_cp_tid;
        ReleaseSRWLockExclusive(&g_cp_lock);
        if (!h) return 1u;
        if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(h, CP_WM_CLOSE, (WPARAM)seq, 0); return 1u; }
        cp_destroy_ui(false);
        if (seq > g_cp_applied_cseq) g_cp_applied_cseq = seq;
        return 1u;
    }
    if (cp_privacy_denied()) { (void)hex_mac_cam_pip_set(0u, 0u, 0.0, 0.0, 0.0); return 0u; }
    AcquireSRWLockExclusive(&g_cp_lock);
    uint64_t seq = ++g_cp_seq;
    bool started = !g_cp_want;
    if (started) { g_cp_want = true; ++g_cp_gen; }
    uint64_t gen = g_cp_gen;
    HWND h = g_cp_hwnd; DWORD tid = g_cp_tid;
    if (started || !g_cp_worker_running) cp_ensure_worker_locked();
    ReleaseSRWLockExclusive(&g_cp_lock);
    if (h && tid && tid != GetCurrentThreadId()) {
        CpLayoutMsg *m = (CpLayoutMsg *)calloc(1, sizeof(*m));
        if (!m) return 0u;
        *m = (CpLayoutMsg){ seq, gen, frame_shape, anchor_x, anchor_y, size_pt };
        if (!PostMessageW(h, CP_WM_LAYOUT, 0, (LPARAM)m)) { free(m); return 0u; }
        return 1u;
    }
    cp_apply_layout_ui(seq, gen, frame_shape, anchor_x, anchor_y, size_pt);
    return 1u;
}
