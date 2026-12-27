// Thin Windows WASAPI PCM output player, endpoint volume/mute/ramp, active-output query,
// WinRT SMTC media play/pause, and muffle-tap stubs (14 hex_mac_* exports).
// Render open/start/stop runs on a lazy MTA worker so the UI thread never blocks.
// Zero business logic; WAV decoding and suppression policy live in Blood.
#include "audio_win_common.h"
#include <endpointvolume.h>
#include <roapi.h>
#include <windows.media.control.h>
#include <winstring.h>
#include <wchar.h>

#ifndef CREATE_WAITABLE_TIMER_HIGH_RESOLUTION
#define CREATE_WAITABLE_TIMER_HIGH_RESOLUTION 0x00000002u
#endif

#define PW_MAX_FRAMES      (16u * 1024u * 1024u)
#define PW_IDLE_GRACE_MS   30000u
#define PW_OPEN_BACKOFF_MS 2000u
#define PW_SMTC_WAIT_MS    500u
#define PW_SMTC_TOTAL_MS   1500u
#define PW_SMTC_MAX_SAVED  16u
#define PW_SMTC_ID_CAP     256u

static const GUID kPwIidSmtcStatics = { 0x2050C4EE, 0x11A0, 0x57DE, { 0xAE, 0xD7, 0xC9, 0x7C, 0x70, 0x33, 0x82, 0x45 } };
static const GUID kPwIidSmtcMgrDone = { 0x10F0074E, 0x923D, 0x5510, { 0x8F, 0x4A, 0xDD, 0xE3, 0x77, 0x54, 0xCA, 0x0E } };
static const GUID kPwIidBoolDone    = { 0xC1D3D1A2, 0xAE17, 0x5A5F, { 0xB5, 0xA2, 0xBD, 0xCC, 0x88, 0x44, 0x88, 0x9A } };

// ---- Pure PCM & ramp helpers ----

static void pw_sanitize_copy(const float *src, float *dst, uint64_t n) {
    for (uint64_t i = 0; i < n; i++) dst[i] = isfinite(src[i]) ? src[i] : 0.0f;
}

static void pw_copy_mono_to_out(const float *src, float *dst, uint32_t frames, uint32_t ch) {
    if (ch == 1u) { memcpy(dst, src, (size_t)frames * sizeof(float)); return; }
    for (uint32_t i = 0; i < frames; i++) { dst[i * 2u] = src[i]; dst[i * 2u + 1u] = src[i]; }
}

static inline float pw_clamp_unit(float v) { return v < 0.0f ? 0.0f : (v > 1.0f ? 1.0f : v); }

static float pw_smoothstep(float start_v, float end_v, uint32_t step, uint32_t total) {
    float t = total > 0 ? ((float)step / (float)total) : 1.0f;
    if (t > 1.0f) t = 1.0f;
    return start_v + (end_v - start_v) * (t * t * (3.0f - 2.0f * t));
}

// ---- Async WASAPI shared-mode PCM render worker ----

typedef struct PwRender {
    IAudioClient       *client;
    IAudioRenderClient *render;
    HANDLE              audio_ev;
    wchar_t            *dev_id;
    uint32_t            sample_rate, channels;
    UINT32              buf_frames;
    bool                event_driven;
    uint64_t            retry_after_ms;
} PwRender;

static SRWLOCK          g_pw_mu = SRWLOCK_INIT;
static float           *g_pw_next_buf = NULL;
static uint64_t         g_pw_next_frames = 0, g_pw_next_gen = 0;
static uint32_t         g_pw_next_sr = 0;
static bool             g_pw_quit = false;
static HANDLE           g_pw_cmd_ev = NULL, g_pw_thread = NULL;
static _Atomic uint64_t g_pw_play_gen = 0, g_pw_pending_gen = 0, g_pw_cursor = 0;
static _Atomic bool     g_pw_active = false;

static void pw_clear_pending(uint64_t gen) {
    uint64_t exp = gen;
    (void)atomic_compare_exchange_strong_explicit(
        &g_pw_pending_gen, &exp, 0u, memory_order_acq_rel, memory_order_acquire);
}

static void pw_render_close(PwRender *r) {
    if (r->client) (void)IAudioClient_Stop(r->client);
    if (r->render) IAudioRenderClient_Release(r->render);
    if (r->client) IAudioClient_Release(r->client);
    if (r->audio_ev) CloseHandle(r->audio_ev);
    free(r->dev_id);
    uint64_t retry = r->retry_after_ms;
    memset(r, 0, sizeof(*r));
    r->retry_after_ms = retry;
}

static IMMDevice *pw_pick_output_device(LPWSTR *out_id) {
    *out_id = NULL;
    IMMDeviceEnumerator *en = hx_wa_create_enumerator();
    if (!en) return NULL;
    IMMDevice *dev = NULL;
    if (FAILED(IMMDeviceEnumerator_GetDefaultAudioEndpoint(en, eRender, eConsole, &dev)) || !dev) {
        IMMDeviceCollection *col = NULL;
        UINT n = 0;
        if (SUCCEEDED(IMMDeviceEnumerator_EnumAudioEndpoints(en, eRender, DEVICE_STATE_ACTIVE, &col)) && col) {
            if (SUCCEEDED(IMMDeviceCollection_GetCount(col, &n)) && n > 0) (void)IMMDeviceCollection_Item(col, 0, &dev);
            IMMDeviceCollection_Release(col);
        }
    }
    IMMDeviceEnumerator_Release(en);
    if (dev) (void)IMMDevice_GetId(dev, out_id);
    return dev;
}

static bool pw_try_init_render(IMMDevice *dev, uint32_t sr, uint32_t ch, bool ev_driven, REFERENCE_TIME dur, PwRender *r) {
    IAudioClient *client = NULL;
    if (FAILED(IMMDevice_Activate(dev, &kHxIidIAudioClient, CLSCTX_ALL, NULL, (void **)&client)) || !client) return false;
    WAVEFORMATEX wfx = {
        .wFormatTag = WAVE_FORMAT_IEEE_FLOAT, .nChannels = (WORD)ch, .nSamplesPerSec = sr,
        .nAvgBytesPerSec = sr * ch * 4u, .nBlockAlign = (WORD)(ch * 4u), .wBitsPerSample = 32, .cbSize = 0,
    };
    DWORD flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY |
                  (ev_driven ? AUDCLNT_STREAMFLAGS_EVENTCALLBACK : 0u);
    HANDLE ev = NULL;
    IAudioRenderClient *rc = NULL;
    UINT32 buf_frames = 0;
    if (FAILED(IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, flags, dur, 0, &wfx, NULL))) goto fail;
    if (ev_driven && (!(ev = CreateEventW(NULL, FALSE, FALSE, NULL)) || FAILED(IAudioClient_SetEventHandle(client, ev)))) goto fail;
    if (FAILED(IAudioClient_GetBufferSize(client, &buf_frames)) || buf_frames == 0) goto fail;
    if (FAILED(IAudioClient_GetService(client, &kHxIidIAudioRenderClient, (void **)&rc)) || !rc) goto fail;
    r->client = client; r->render = rc; r->audio_ev = ev;
    r->sample_rate = sr; r->channels = ch; r->buf_frames = buf_frames; r->event_driven = ev_driven;
    return true;
fail:
    if (rc) IAudioRenderClient_Release(rc);
    IAudioClient_Release(client);
    if (ev) CloseHandle(ev);
    return false;
}

static bool pw_ensure_render(PwRender *r, uint32_t sr) {
    uint64_t now = GetTickCount64();
    if (!r->client && r->retry_after_ms != 0 && now < r->retry_after_ms) return false;
    LPWSTR wid = NULL;
    IMMDevice *dev = pw_pick_output_device(&wid);
    if (!dev) { pw_render_close(r); r->retry_after_ms = now + PW_OPEN_BACKOFF_MS; return false; }
    if (r->client && r->sample_rate == sr && wid && r->dev_id && _wcsicmp(wid, r->dev_id) == 0) {
        CoTaskMemFree(wid); IMMDevice_Release(dev); return true;
    }
    pw_render_close(r);
    // Prefer stereo float (duplicating mono to L+R) so cues stay centered on every speaker layout.
    static const struct { uint32_t ch; bool ev; REFERENCE_TIME dur; } kModes[] = {
        { 2u, true, 0 }, { 2u, true, 200000LL }, { 2u, false, 400000LL }, { 1u, true, 0 }, { 1u, false, 400000LL },
    };
    bool ok = false;
    for (size_t i = 0; i < sizeof(kModes) / sizeof(kModes[0]) && !ok; i++) {
        ok = pw_try_init_render(dev, sr, kModes[i].ch, kModes[i].ev, kModes[i].dur, r);
    }
    r->retry_after_ms = ok ? 0u : (GetTickCount64() + PW_OPEN_BACKOFF_MS);
    if (ok && wid) r->dev_id = _wcsdup(wid);
    if (wid) CoTaskMemFree(wid);
    IMMDevice_Release(dev);
    return ok;
}

static bool pw_fill_render(PwRender *r, const float *buf, uint64_t total, uint64_t *pos, uint64_t gen) {
    UINT32 pad = 0;
    if (FAILED(IAudioClient_GetCurrentPadding(r->client, &pad))) return false;
    if (pad >= r->buf_frames || *pos >= total) return true;
    uint64_t avail = (uint64_t)(r->buf_frames - pad), rem = total - *pos;
    UINT32 n = (UINT32)(avail < rem ? avail : rem);
    BYTE *dst = NULL;
    if (FAILED(IAudioRenderClient_GetBuffer(r->render, n, &dst)) || !dst) return false;
    pw_copy_mono_to_out(buf + *pos, (float *)dst, n, r->channels);
    if (FAILED(IAudioRenderClient_ReleaseBuffer(r->render, n, 0))) return false;
    *pos += n;
    if (atomic_load_explicit(&g_pw_play_gen, memory_order_acquire) == gen) {
        atomic_store_explicit(&g_pw_cursor, *pos, memory_order_release);
    }
    return true;
}

// Pumps remaining frames and drains padding; ignores stale cmd_ev signals while gen is unchanged.
static bool pw_pump_render(PwRender *r, HANDLE cmd_ev, const float *buf, uint64_t n_frames, uint64_t *pos, uint64_t gen) {
    HANDLE waits[2] = { cmd_ev, r->audio_ev };
    DWORD n_waits = r->event_driven ? 2u : 1u, wait_ms = r->event_driven ? 50u : 5u;
    while (*pos < n_frames && atomic_load_explicit(&g_pw_play_gen, memory_order_acquire) == gen) {
        DWORD wr = WaitForMultipleObjects(n_waits, waits, FALSE, wait_ms);
        if (wr == WAIT_FAILED) return false;
        if (wr == WAIT_OBJECT_0) continue;
        if (!pw_fill_render(r, buf, n_frames, pos, gen)) return false;
    }
    if (*pos == n_frames) {
        uint64_t deadline = GetTickCount64() + ((uint64_t)r->buf_frames * 1000ULL) / r->sample_rate + 200u;
        while (atomic_load_explicit(&g_pw_play_gen, memory_order_acquire) == gen && GetTickCount64() < deadline) {
            UINT32 pad = 0;
            if (FAILED(IAudioClient_GetCurrentPadding(r->client, &pad)) || pad == 0) break;
            DWORD wr = WaitForMultipleObjects(n_waits, waits, FALSE, 10u);
            if (wr == WAIT_FAILED) return false;
            if (wr == WAIT_OBJECT_0) continue;
        }
    }
    return true;
}

static void pw_play_cue(PwRender *r, HANDLE cmd_ev, const float *buf, uint64_t n_frames, uint32_t sr, uint64_t gen) {
    for (int attempt = 0; attempt < 2; attempt++) {
        if (atomic_load_explicit(&g_pw_play_gen, memory_order_acquire) != gen || !pw_ensure_render(r, sr)) break;
        // Serialize active=true against hex_mac_play_stop so a stopped cue never resurrects.
        AcquireSRWLockExclusive(&g_pw_mu);
        bool still = (atomic_load_explicit(&g_pw_play_gen, memory_order_acquire) == gen);
        if (still) {
            atomic_store_explicit(&g_pw_cursor, 0u, memory_order_release);
            atomic_store_explicit(&g_pw_active, true, memory_order_release);
            pw_clear_pending(gen);
        }
        ReleaseSRWLockExclusive(&g_pw_mu);
        if (!still) break;

        uint64_t pos = 0;
        (void)IAudioClient_Reset(r->client);
        if (!pw_fill_render(r, buf, n_frames, &pos, gen) || FAILED(IAudioClient_Start(r->client))) {
            pw_render_close(r);
            if (attempt == 0) continue;
            break;
        }
        if (!pw_pump_render(r, cmd_ev, buf, n_frames, &pos, gen)) pw_render_close(r);
        else { (void)IAudioClient_Stop(r->client); (void)IAudioClient_Reset(r->client); }
        break;
    }
    pw_clear_pending(gen);
    if (atomic_load_explicit(&g_pw_play_gen, memory_order_acquire) == gen) {
        atomic_store_explicit(&g_pw_active, false, memory_order_release);
    }
}

static DWORD WINAPI pw_play_worker(LPVOID arg) {
    HANDLE cmd_ev = (HANDLE)arg;
    bool uninit = false, com_ok = hx_wa_com_enter(&uninit);
    PwRender r;
    memset(&r, 0, sizeof(r));
    for (;;) {
        AcquireSRWLockExclusive(&g_pw_mu);
        bool quit = g_pw_quit;
        float *buf = g_pw_next_buf;
        uint64_t frames = g_pw_next_frames, gen = g_pw_next_gen;
        uint32_t sr = g_pw_next_sr;
        g_pw_next_buf = NULL; g_pw_next_frames = 0;
        if (buf && !quit) ResetEvent(cmd_ev);
        ReleaseSRWLockExclusive(&g_pw_mu);
        if (quit) { free(buf); break; }
        if (buf) {
            if (com_ok) pw_play_cue(&r, cmd_ev, buf, frames, sr, gen);
            else pw_clear_pending(gen);
            free(buf);
            continue;
        }
        DWORD wr = WaitForSingleObject(cmd_ev, r.client ? PW_IDLE_GRACE_MS : INFINITE);
        if (wr == WAIT_TIMEOUT && r.client) pw_render_close(&r);
        else if (wr == WAIT_FAILED) break;
    }
    pw_render_close(&r);
    if (uninit) CoUninitialize();
    return 0;
}

static void pw_play_atexit(void) {
    AcquireSRWLockExclusive(&g_pw_mu);
    g_pw_quit = true;
    atomic_fetch_add_explicit(&g_pw_play_gen, 1u, memory_order_acq_rel);
    free(g_pw_next_buf); g_pw_next_buf = NULL;
    HANDLE ev = g_pw_cmd_ev, th = g_pw_thread;
    g_pw_cmd_ev = NULL; g_pw_thread = NULL;
    ReleaseSRWLockExclusive(&g_pw_mu);
    hx_wa_join_worker(ev, th, 400u);
}

// ---- Endpoint master volume, mute & high-resolution smoothstep ramp ----

static IAudioEndpointVolume *pw_ep_open(bool *uninit) {
    if (!hx_wa_com_enter(uninit)) return NULL;
    IMMDeviceEnumerator *en = hx_wa_create_enumerator();
    IMMDevice *dev = NULL;
    IAudioEndpointVolume *ev = NULL;
    if (en && SUCCEEDED(IMMDeviceEnumerator_GetDefaultAudioEndpoint(en, eRender, eMultimedia, &dev)) && dev) {
        (void)IMMDevice_Activate(dev, &kHxIidIAudioEndpointVolume, CLSCTX_ALL, NULL, (void **)&ev);
        IMMDevice_Release(dev);
    }
    if (en) IMMDeviceEnumerator_Release(en);
    if (!ev && *uninit) { CoUninitialize(); *uninit = false; }
    return ev;
}

static void pw_ep_close(IAudioEndpointVolume *ev, bool uninit) {
    if (ev) IAudioEndpointVolume_Release(ev);
    if (uninit) CoUninitialize();
}

static _Atomic uint64_t g_pw_vol_gen = 0;
static SRWLOCK          g_pw_vol_write_mu = SRWLOCK_INIT, g_pw_ramp_mu = SRWLOCK_INIT;
static uint64_t         g_pw_ramp_gen = 0, g_pw_ramp_step_100ns = 0;
static float            g_pw_ramp_start = 0.0f, g_pw_ramp_end = 0.0f;
static uint32_t         g_pw_ramp_steps = 0;
static bool             g_pw_ramp_quit = false;
static HANDLE           g_pw_ramp_ev = NULL, g_pw_ramp_thread = NULL;

static uint64_t pw_write_vol_gen(float scalar, uint64_t gen) {
    uint64_t ok = 0u;
    AcquireSRWLockExclusive(&g_pw_vol_write_mu);
    if (atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) == gen) {
        bool uninit = false;
        IAudioEndpointVolume *ev = pw_ep_open(&uninit);
        if (ev && SUCCEEDED(IAudioEndpointVolume_SetMasterVolumeLevelScalar(ev, pw_clamp_unit(scalar), NULL))) ok = 1u;
        pw_ep_close(ev, uninit);
    }
    ReleaseSRWLockExclusive(&g_pw_vol_write_mu);
    return ok;
}

// Waits one ramp interval, ignoring stale cmd_ev signals while g_pw_vol_gen == gen.
static bool pw_ramp_wait_step(HANDLE cmd_ev, HANDLE timer, uint64_t step_100ns, uint64_t gen) {
    LARGE_INTEGER due = { .QuadPart = -(LONGLONG)(step_100ns > 0 ? step_100ns : 100000ULL) };
    if (timer && SetWaitableTimer(timer, &due, 0, NULL, NULL, FALSE)) {
        HANDLE ws[2] = { cmd_ev, timer };
        for (;;) {
            DWORD wr = WaitForMultipleObjects(2u, ws, FALSE, INFINITE);
            if (wr == WAIT_OBJECT_0 + 1u) return atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) == gen;
            if (wr != WAIT_OBJECT_0 || atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) != gen) return false;
        }
    }
    uint64_t ms = step_100ns / 10000ULL;
    uint64_t deadline = GetTickCount64() + (ms > 0 ? ms : 1u);
    for (;;) {
        if (atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) != gen) return false;
        uint64_t now = GetTickCount64();
        if (now >= deadline) return true;
        DWORD wr = WaitForSingleObject(cmd_ev, (DWORD)(deadline - now));
        if (wr == WAIT_TIMEOUT) return atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) == gen;
        if (wr != WAIT_OBJECT_0) return false;
    }
}

static void pw_run_ramp(
    HANDLE cmd_ev, HANDLE timer, uint64_t gen, float sv, float ev_v,
    uint32_t steps, uint64_t step_100ns, uint64_t (*write_fn)(float, uint64_t)
) {
    for (uint32_t s = 1u; s <= steps; s++) {
        if (atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) != gen) break;
        (void)write_fn(pw_smoothstep(sv, ev_v, s, steps), gen);
        if (s == steps || atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) != gen) break;
        if (!pw_ramp_wait_step(cmd_ev, timer, step_100ns, gen)) break;
    }
}

static void pw_cancel_ramp_for_gen(uint64_t gen) {
    AcquireSRWLockExclusive(&g_pw_ramp_mu);
    if (atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) == gen) g_pw_ramp_steps = 0;
    if (g_pw_ramp_ev) SetEvent(g_pw_ramp_ev);
    ReleaseSRWLockExclusive(&g_pw_ramp_mu);
}

static DWORD WINAPI pw_ramp_worker(LPVOID arg) {
    HANDLE cmd_ev = (HANDLE)arg;
    bool uninit = false;
    (void)hx_wa_com_enter(&uninit);
    HANDLE timer = CreateWaitableTimerExW(NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    if (!timer) timer = CreateWaitableTimerW(NULL, FALSE, NULL);
    for (;;) {
        AcquireSRWLockExclusive(&g_pw_ramp_mu);
        bool quit = g_pw_ramp_quit;
        uint64_t gen = g_pw_ramp_gen, step_100ns = g_pw_ramp_step_100ns;
        float sv = g_pw_ramp_start, ev_v = g_pw_ramp_end;
        uint32_t steps = g_pw_ramp_steps;
        g_pw_ramp_steps = 0;
        if (steps > 0 && !quit) ResetEvent(cmd_ev);
        ReleaseSRWLockExclusive(&g_pw_ramp_mu);
        if (quit) break;
        if (steps == 0) {
            if (WaitForSingleObject(cmd_ev, INFINITE) != WAIT_OBJECT_0) break;
            continue;
        }
        pw_run_ramp(cmd_ev, timer, gen, sv, ev_v, steps, step_100ns, pw_write_vol_gen);
    }
    if (timer) CloseHandle(timer);
    if (uninit) CoUninitialize();
    return 0;
}

static void pw_ramp_atexit(void) {
    AcquireSRWLockExclusive(&g_pw_ramp_mu);
    g_pw_ramp_quit = true;
    atomic_fetch_add_explicit(&g_pw_vol_gen, 1u, memory_order_acq_rel);
    HANDLE ev = g_pw_ramp_ev, th = g_pw_ramp_thread;
    g_pw_ramp_ev = NULL; g_pw_ramp_thread = NULL;
    ReleaseSRWLockExclusive(&g_pw_ramp_mu);
    hx_wa_join_worker(ev, th, 300u);
}

// ---- WinRT SMTC media play/pause (pauses only Playing, resumes only what we paused) ----

typedef __x_ABI_CWindows_CMedia_CControl_CIGlobalSystemMediaTransportControlsSessionManagerStatics PwSmtcStatics;
typedef __x_ABI_CWindows_CMedia_CControl_CIGlobalSystemMediaTransportControlsSessionManager        PwSmtcMgr;
typedef __x_ABI_CWindows_CMedia_CControl_CIGlobalSystemMediaTransportControlsSession               PwSmtcSess;
typedef __x_ABI_CWindows_CMedia_CControl_CIGlobalSystemMediaTransportControlsSessionPlaybackInfo   PwSmtcInfo;
typedef __FIVectorView_1_Windows__CMedia__CControl__CGlobalSystemMediaTransportControlsSession     PwSmtcVec;
typedef __FIAsyncOperation_1_Windows__CMedia__CControl__CGlobalSystemMediaTransportControlsSessionManager PwOpMgr;
typedef __FIAsyncOperationCompletedHandler_1_Windows__CMedia__CControl__CGlobalSystemMediaTransportControlsSessionManager PwHdlMgr;
typedef __FIAsyncOperationCompletedHandler_1_Windows__CMedia__CControl__CGlobalSystemMediaTransportControlsSessionManagerVtbl PwHdlMgrVtbl;
typedef __FIAsyncOperation_1_boolean PwOpBool;
typedef __FIAsyncOperationCompletedHandler_1_boolean PwHdlBool;
typedef __FIAsyncOperationCompletedHandler_1_booleanVtbl PwHdlBoolVtbl;

typedef struct PwAsyncWait {
    const void  *lpVtbl;
    const GUID  *iid;
    _Atomic LONG refs;
    HANDLE       done_ev;
    _Atomic int  status;
} PwAsyncWait;

static HRESULT pw_w_qi(PwAsyncWait *w, REFIID r, void **p) {
    if (!p) return E_POINTER;
    if (hx_wa_guid_eq(r, &kHxIidIUnknown) || hx_wa_guid_eq(r, &kHxIidIAgileObject) || hx_wa_guid_eq(r, w->iid)) {
        *p = w; atomic_fetch_add_explicit(&w->refs, 1, memory_order_relaxed); return S_OK;
    }
    *p = NULL; return E_NOINTERFACE;
}
static ULONG pw_w_add(PwAsyncWait *w) { return (ULONG)(atomic_fetch_add_explicit(&w->refs, 1, memory_order_relaxed) + 1); }
static ULONG pw_w_rel(PwAsyncWait *w) {
    LONG prev = atomic_fetch_sub_explicit(&w->refs, 1, memory_order_acq_rel);
    if (prev == 1) { if (w->done_ev) CloseHandle(w->done_ev); free(w); return 0u; }
    return (ULONG)(prev - 1);
}
static HRESULT pw_w_done(PwAsyncWait *w, AsyncStatus st) {
    atomic_store_explicit(&w->status, (int)st, memory_order_release); SetEvent(w->done_ev); return S_OK;
}

#define PW_DEF_WAIT_VTBL(pfx, Hdl, Op, Vtbl) \
    static HRESULT STDMETHODCALLTYPE pfx##_qi(Hdl *s, REFIID r, void **p) { return pw_w_qi((PwAsyncWait *)s, r, p); } \
    static ULONG   STDMETHODCALLTYPE pfx##_add(Hdl *s) { return pw_w_add((PwAsyncWait *)s); } \
    static ULONG   STDMETHODCALLTYPE pfx##_rel(Hdl *s) { return pw_w_rel((PwAsyncWait *)s); } \
    static HRESULT STDMETHODCALLTYPE pfx##_inv(Hdl *s, Op *o, AsyncStatus st) { (void)o; return pw_w_done((PwAsyncWait *)s, st); } \
    static Vtbl g_##pfx##_vtbl = { pfx##_qi, pfx##_add, pfx##_rel, pfx##_inv }

PW_DEF_WAIT_VTBL(pw_mh, PwHdlMgr, PwOpMgr, PwHdlMgrVtbl);
PW_DEF_WAIT_VTBL(pw_bh, PwHdlBool, PwOpBool, PwHdlBoolVtbl);

static PwAsyncWait *pw_wait_new(const void *vtbl, const GUID *iid) {
    PwAsyncWait *w = (PwAsyncWait *)calloc(1, sizeof(*w));
    if (!w) return NULL;
    w->lpVtbl = vtbl; w->iid = iid; atomic_init(&w->refs, 1);
    if (!(w->done_ev = CreateEventW(NULL, TRUE, FALSE, NULL))) { free(w); return NULL; }
    return w;
}

static bool pw_wait_ok(PwAsyncWait *w, uint64_t deadline) {
    uint64_t now = GetTickCount64();
    if (now >= deadline) return false;
    uint64_t rem = deadline - now;
    DWORD ms = (DWORD)(rem < PW_SMTC_WAIT_MS ? rem : PW_SMTC_WAIT_MS);
    return WaitForSingleObject(w->done_ev, ms) == WAIT_OBJECT_0 &&
           atomic_load_explicit(&w->status, memory_order_acquire) == (int)Completed;
}

static bool pw_await_bool(PwOpBool *op, uint64_t deadline) {
    if (!op) return false;
    PwAsyncWait *w = pw_wait_new(&g_pw_bh_vtbl, &kPwIidBoolDone);
    boolean res = 0;
    if (w && SUCCEEDED(op->lpVtbl->put_Completed(op, (PwHdlBool *)w)) && pw_wait_ok(w, deadline))
        (void)op->lpVtbl->GetResults(op, &res);
    if (w) pw_w_rel(w);
    op->lpVtbl->Release(op);
    return res != 0;
}

static SRWLOCK g_pw_smtc_mu = SRWLOCK_INIT;
static wchar_t g_pw_paused_ids[PW_SMTC_MAX_SAVED][PW_SMTC_ID_CAP];
static size_t  g_pw_paused_n = 0;

static bool pw_sess_id(PwSmtcSess *s, wchar_t *dst, size_t cap) {
    HSTRING hs = NULL;
    if (FAILED(s->lpVtbl->get_SourceAppUserModelId(s, &hs)) || !hs) return false;
    UINT32 len = 0;
    const wchar_t *raw = WindowsGetStringRawBuffer(hs, &len);
    bool ok = (raw && len > 0 && len < cap);
    if (ok) { memcpy(dst, raw, (size_t)len * sizeof(wchar_t)); dst[len] = L'\0'; }
    WindowsDeleteString(hs);
    return ok;
}

static PwSmtcMgr *pw_smtc_request_mgr(uint64_t deadline, bool *unavailable) {
    *unavailable = false;
    static const wchar_t kCls[] = L"Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager";
    HSTRING_HEADER hdr; HSTRING hcls = NULL;
    if (FAILED(WindowsCreateStringReference(kCls, (UINT32)(sizeof(kCls) / sizeof(kCls[0]) - 1u), &hdr, &hcls))) return NULL;
    PwSmtcStatics *st = NULL;
    if (FAILED(RoGetActivationFactory(hcls, &kPwIidSmtcStatics, (void **)&st)) || !st) {
        *unavailable = true;
        return NULL;
    }
    PwOpMgr *op = NULL; PwSmtcMgr *mgr = NULL;
    if (SUCCEEDED(st->lpVtbl->RequestAsync(st, &op)) && op) {
        PwAsyncWait *w = pw_wait_new(&g_pw_mh_vtbl, &kPwIidSmtcMgrDone);
        if (w && SUCCEEDED(op->lpVtbl->put_Completed(op, (PwHdlMgr *)w)) && pw_wait_ok(w, deadline))
            (void)op->lpVtbl->GetResults(op, &mgr);
        if (w) pw_w_rel(w);
        op->lpVtbl->Release(op);
    }
    st->lpVtbl->Release(st);
    return mgr;
}

// Returns 1 = toggled, 0 = nothing/timeout/error, 2 = RoGetActivationFactory failed (VK fallback).
static DWORD pw_smtc_toggle_mta(void) {
    uint64_t deadline = GetTickCount64() + PW_SMTC_TOTAL_MS;
    bool unavailable = false;
    PwSmtcMgr *mgr = pw_smtc_request_mgr(deadline, &unavailable);
    if (!mgr) return unavailable ? 2u : 0u;
    PwSmtcVec *vec = NULL; UINT32 count = 0;
    if (FAILED(mgr->lpVtbl->GetSessions(mgr, &vec)) || !vec) { mgr->lpVtbl->Release(mgr); return 0u; }
    (void)vec->lpVtbl->get_Size(vec, &count);

    AcquireSRWLockExclusive(&g_pw_smtc_mu);
    bool any_playing = false, any_paused = false;
    size_t saved = 0;
    wchar_t newly[PW_SMTC_MAX_SAVED][PW_SMTC_ID_CAP];
    for (UINT32 i = 0; i < count && GetTickCount64() < deadline; i++) {
        PwSmtcSess *s = NULL; PwSmtcInfo *info = NULL;
        if (FAILED(vec->lpVtbl->GetAt(vec, i, &s)) || !s) continue;
        enum __x_ABI_CWindows_CMedia_CControl_CGlobalSystemMediaTransportControlsSessionPlaybackStatus ps = 0;
        if (SUCCEEDED(s->lpVtbl->GetPlaybackInfo(s, &info)) && info) {
            (void)info->lpVtbl->get_PlaybackStatus(info, &ps);
            info->lpVtbl->Release(info);
        }
        if (ps == GlobalSystemMediaTransportControlsSessionPlaybackStatus_Playing) {
            any_playing = true;
            PwOpBool *bop = NULL;
            if (SUCCEEDED(s->lpVtbl->TryPauseAsync(s, &bop)) && pw_await_bool(bop, deadline)) {
                any_paused = true;
                if (saved < PW_SMTC_MAX_SAVED && pw_sess_id(s, newly[saved], PW_SMTC_ID_CAP)) saved++;
            }
        }
        s->lpVtbl->Release(s);
    }

    DWORD rc = 0u;
    if (any_playing) {
        g_pw_paused_n = saved;
        if (saved > 0) memcpy(g_pw_paused_ids, newly, saved * sizeof(newly[0]));
        rc = any_paused ? 1u : 0u;
    } else if (g_pw_paused_n > 0 && !hex_mac_output_is_running_somewhere()) {
        for (UINT32 i = 0; i < count && GetTickCount64() < deadline; i++) {
            PwSmtcSess *s = NULL; wchar_t id[PW_SMTC_ID_CAP];
            if (FAILED(vec->lpVtbl->GetAt(vec, i, &s)) || !s) continue;
            if (pw_sess_id(s, id, PW_SMTC_ID_CAP)) {
                for (size_t k = 0; k < g_pw_paused_n; k++) {
                    if (wcscmp(id, g_pw_paused_ids[k]) == 0) {
                        PwOpBool *bop = NULL;
                        if (SUCCEEDED(s->lpVtbl->TryPlayAsync(s, &bop)) && pw_await_bool(bop, deadline)) rc = 1u;
                        break;
                    }
                }
            }
            s->lpVtbl->Release(s);
        }
        g_pw_paused_n = 0;
    } else {
        g_pw_paused_n = 0;
    }
    ReleaseSRWLockExclusive(&g_pw_smtc_mu);
    vec->lpVtbl->Release(vec);
    mgr->lpVtbl->Release(mgr);
    return rc;
}

static DWORD WINAPI pw_smtc_thread(LPVOID arg) {
    (void)arg;
    bool uninit = false;
    if (!hx_wa_com_enter(&uninit)) return 0u;
    DWORD rc = pw_smtc_toggle_mta();
    if (uninit) CoUninitialize();
    return rc;
}

// ---- Public hex_mac_* exports (14) ----

uint64_t hex_mac_play_pcm_f32(const float *pcm, uint64_t n_frames, uint64_t sample_rate) {
    if (!pcm || n_frames == 0 || n_frames > PW_MAX_FRAMES || sample_rate < 8000u || sample_rate > 192000u) return 0u;
    float *buf = (float *)malloc((size_t)n_frames * sizeof(float));
    if (!buf) return 0u;
    pw_sanitize_copy(pcm, buf, n_frames);

    AcquireSRWLockExclusive(&g_pw_mu);
    if (g_pw_quit || (!g_pw_thread && !hx_wa_spawn_worker(pw_play_worker, false, pw_play_atexit, &g_pw_cmd_ev, &g_pw_thread))) {
        ReleaseSRWLockExclusive(&g_pw_mu); free(buf); return 0u;
    }
    uint64_t gen = atomic_fetch_add_explicit(&g_pw_play_gen, 1u, memory_order_acq_rel) + 1u;
    atomic_store_explicit(&g_pw_pending_gen, gen, memory_order_release);
    float *old = g_pw_next_buf;
    g_pw_next_buf = buf; g_pw_next_frames = n_frames; g_pw_next_sr = (uint32_t)sample_rate; g_pw_next_gen = gen;
    SetEvent(g_pw_cmd_ev);
    ReleaseSRWLockExclusive(&g_pw_mu);
    free(old);
    return 1u;
}

uint64_t hex_mac_play_stop(void) {
    AcquireSRWLockExclusive(&g_pw_mu);
    atomic_fetch_add_explicit(&g_pw_play_gen, 1u, memory_order_acq_rel);
    atomic_store_explicit(&g_pw_active, false, memory_order_release);
    atomic_store_explicit(&g_pw_pending_gen, 0u, memory_order_release);
    atomic_store_explicit(&g_pw_cursor, 0u, memory_order_release);
    float *old = g_pw_next_buf;
    g_pw_next_buf = NULL; g_pw_next_frames = 0;
    if (g_pw_cmd_ev) SetEvent(g_pw_cmd_ev);
    ReleaseSRWLockExclusive(&g_pw_mu);
    free(old);
    return 1u;
}

uint64_t hex_mac_play_is_active(void) {
    return (atomic_load_explicit(&g_pw_pending_gen, memory_order_acquire) != 0u ||
            atomic_load_explicit(&g_pw_active, memory_order_acquire)) ? 1u : 0u;
}

uint64_t hex_mac_play_cursor_frames(void) {
    return atomic_load_explicit(&g_pw_cursor, memory_order_acquire);
}

float hex_mac_output_get_volume(void) {
    bool uninit = false;
    IAudioEndpointVolume *ev = pw_ep_open(&uninit);
    float v = -1.0f, out = -1.0f;
    if (ev && SUCCEEDED(IAudioEndpointVolume_GetMasterVolumeLevelScalar(ev, &v)) && isfinite(v)) out = pw_clamp_unit(v);
    pw_ep_close(ev, uninit);
    return out;
}

uint64_t hex_mac_output_set_volume(float scalar) {
    if (!isfinite(scalar)) return 0u;
    uint64_t gen = atomic_fetch_add_explicit(&g_pw_vol_gen, 1u, memory_order_acq_rel) + 1u;
    pw_cancel_ramp_for_gen(gen);
    return pw_write_vol_gen(scalar, gen);
}

uint64_t hex_mac_output_ramp_volume(float target, uint64_t duration_ms) {
    if (!isfinite(target)) return 0u;
    target = pw_clamp_unit(target);
    uint64_t gen = atomic_fetch_add_explicit(&g_pw_vol_gen, 1u, memory_order_acq_rel) + 1u;
    float start_v = hex_mac_output_get_volume();
    if (start_v < 0.0f) return 0u;
    if (duration_ms < 20u || fabsf(target - start_v) < 0.008f) {
        pw_cancel_ramp_for_gen(gen);
        return pw_write_vol_gen(target, gen);
    }
    uint64_t raw = duration_ms / 12u;
    uint32_t steps = raw < 4u ? 4u : (raw > 24u ? 24u : (uint32_t)raw);
    uint64_t clamped_ms = duration_ms > 60000u ? 60000u : duration_ms;

    AcquireSRWLockExclusive(&g_pw_ramp_mu);
    if (g_pw_ramp_quit || atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) != gen) {
        ReleaseSRWLockExclusive(&g_pw_ramp_mu);
        return 0u;
    }
    if (!g_pw_ramp_thread && !hx_wa_spawn_worker(pw_ramp_worker, false, pw_ramp_atexit, &g_pw_ramp_ev, &g_pw_ramp_thread)) {
        ReleaseSRWLockExclusive(&g_pw_ramp_mu);
        return pw_write_vol_gen(target, gen);
    }
    if (atomic_load_explicit(&g_pw_vol_gen, memory_order_acquire) != gen) {
        ReleaseSRWLockExclusive(&g_pw_ramp_mu);
        return 0u;
    }
    g_pw_ramp_gen = gen; g_pw_ramp_start = start_v; g_pw_ramp_end = target;
    g_pw_ramp_steps = steps; g_pw_ramp_step_100ns = (clamped_ms * 10000ULL) / steps;
    SetEvent(g_pw_ramp_ev);
    ReleaseSRWLockExclusive(&g_pw_ramp_mu);
    return 1u;
}

int64_t hex_mac_output_get_muted(void) {
    bool uninit = false;
    IAudioEndpointVolume *ev = pw_ep_open(&uninit);
    BOOL m = FALSE; int64_t res = -1;
    if (ev && SUCCEEDED(IAudioEndpointVolume_GetMute(ev, &m))) res = m ? 1 : 0;
    pw_ep_close(ev, uninit);
    return res;
}

uint64_t hex_mac_output_set_muted(uint64_t muted) {
    bool uninit = false;
    IAudioEndpointVolume *ev = pw_ep_open(&uninit);
    uint64_t ok = (ev && SUCCEEDED(IAudioEndpointVolume_SetMute(ev, muted != 0 ? TRUE : FALSE, NULL))) ? 1u : 0u;
    pw_ep_close(ev, uninit);
    return ok;
}

uint64_t hex_mac_output_is_running_somewhere(void) {
    bool uninit = false;
    if (!hx_wa_com_enter(&uninit)) return 0u;
    DWORD pid = 0;
    size_t n = hx_wa_collect_active_pids(eRender, true, &pid, 1u, GetCurrentProcessId());
    if (uninit) CoUninitialize();
    return n > 0 ? 1u : 0u;
}

uint64_t hex_mac_media_send_play_pause(void) {
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    DWORD rc = 0u;
    if (hr == S_OK || hr == S_FALSE) {
        rc = pw_smtc_toggle_mta();
        CoUninitialize();
    } else if (hr == RPC_E_CHANGED_MODE) {
        // Caller is STA: run SMTC on an MTA thread to avoid blocking the STA pump.
        HANDLE th = CreateThread(NULL, 0, pw_smtc_thread, NULL, 0, NULL);
        if (th) {
            if (WaitForSingleObject(th, PW_SMTC_TOTAL_MS) == WAIT_OBJECT_0) (void)GetExitCodeThread(th, &rc);
            else rc = 0u;
            CloseHandle(th);
        }
    }
    if (rc != 2u) return rc == 1u ? 1u : 0u;
    // Fallback only when WinRT SMTC itself is unavailable (e.g. Server SKU).
    INPUT in[2];
    memset(in, 0, sizeof(in));
    in[0].type = INPUT_KEYBOARD; in[0].ki.wVk = VK_MEDIA_PLAY_PAUSE;
    in[0].ki.dwExtraInfo = (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG;
    in[1] = in[0]; in[1].ki.dwFlags = KEYEVENTF_KEYUP;
    return SendInput(2u, in, (int)sizeof(INPUT)) == 2u ? 1u : 0u;
}

uint64_t hex_mac_media_pause(void) {
    return hex_mac_media_send_play_pause();
}

uint64_t hex_mac_media_resume(void) {
    if (hex_mac_output_is_running_somewhere()) return 0u;
    return hex_mac_media_send_play_pause();
}

// macOS-only CoreAudio Process Tap muffle; returning 0 triggers .DuckOutput fallback in src/media_guard.blood.
uint64_t hex_mac_muffle_start(void)    { return 0u; }
uint64_t hex_mac_muffle_stop(void)     { return 0u; }
uint64_t hex_mac_muffle_teardown(void) { return 0u; }
