#ifndef HEX_AUDIO_WIN_COMMON_H
#define HEX_AUDIO_WIN_COMMON_H

// Shared header-only WASAPI primitives for audio_win.c, playback_win.c, and loopback_win.c.
// All GUIDs/PROPERTYKEYs are static const (no INITGUID) and all helpers are static inline,
// so linking all three .obj files together produces zero duplicate or extra exported symbols.
#include "win_util.h"
#include <audioclient.h>
#include <audiopolicy.h>
#include <mmdeviceapi.h>
#include <mmreg.h>
#include <propsys.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

#define HX_WA_MAX_CHANNELS     32u
#define HX_WA_ACTIVATE_WAIT_MS 3000u

static const GUID kHxIidIUnknown = {
    0x00000000, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 } };
static const GUID kHxIidIAgileObject = {
    0x94EA2B94, 0xE9CC, 0x49E0, { 0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90 } };
static const GUID kHxClsidMMDeviceEnumerator = {
    0xBCDE0395, 0xE52F, 0x467C, { 0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E } };
static const GUID kHxIidIMMDeviceEnumerator = {
    0xA95664D2, 0x9614, 0x4F35, { 0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6 } };
static const GUID kHxIidIMMEndpoint = {
    0x1BE09788, 0x6894, 0x4089, { 0x85, 0x86, 0x9A, 0x2A, 0x6C, 0x26, 0x5A, 0xC5 } };
static const GUID kHxIidIMMNotificationClient = {
    0x7991EEC9, 0x7E89, 0x4D85, { 0x83, 0x90, 0x6C, 0x70, 0x3C, 0xEC, 0x60, 0xC0 } };
static const GUID kHxIidActivateHandler = {
    0x41D949AB, 0x9862, 0x444A, { 0x80, 0xF6, 0xC2, 0x61, 0x33, 0x4D, 0xA5, 0xEB } };
static const GUID kHxIidIAudioClient = {
    0x1CB9AD4C, 0xDBFA, 0x4C32, { 0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2 } };
static const GUID kHxIidIAudioClient3 = {
    0x7ED4EE07, 0x8E67, 0x4CD4, { 0x8C, 0x1A, 0x2B, 0x7A, 0x59, 0x87, 0xAD, 0x42 } };
static const GUID kHxIidIAudioCaptureClient = {
    0xC8ADBD64, 0xE71E, 0x48A0, { 0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17 } };
static const GUID kHxIidIAudioRenderClient = {
    0xF294ACFC, 0x3146, 0x4483, { 0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2 } };
static const GUID kHxIidIAudioEndpointVolume = {
    0x5CDF2C82, 0x841E, 0x4546, { 0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A } };
static const GUID kHxIidIAudioSessionManager2 = {
    0x77AA99A0, 0x1BD6, 0x484F, { 0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F } };
static const GUID kHxIidIAudioSessionControl2 = {
    0xBFB7FF88, 0x7239, 0x4FC9, { 0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D } };
static const GUID kHxSubtypePcm = {
    0x00000001, 0x0000, 0x0010, { 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71 } };
static const GUID kHxSubtypeFloat = {
    0x00000003, 0x0000, 0x0010, { 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71 } };

static const PROPERTYKEY kHxPkeyFriendlyName = {
    { 0xA45C254E, 0xDF1C, 0x4EFD, { 0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0 } }, 14 };
static const PROPERTYKEY kHxPkeyEnumeratorName = {
    { 0xA45C254E, 0xDF1C, 0x4EFD, { 0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0 } }, 24 };
static const PROPERTYKEY kHxPkeyInstanceId = {
    { 0x78C34FC8, 0x104A, 0x4ACA, { 0x9E, 0xA4, 0x52, 0x4D, 0x52, 0x99, 0x6E, 0x57 } }, 256 };
static const PROPERTYKEY kHxPkeyFormFactor = {
    { 0x1DA5D803, 0xD492, 0x4EDD, { 0x8C, 0x23, 0xE0, 0xC0, 0xFF, 0xEE, 0x7F, 0x0E } }, 0 };

static inline bool hx_wa_guid_eq(const GUID *a, const GUID *b) {
    return memcmp(a, b, sizeof(GUID)) == 0;
}

// Balanced MTA COM init; never changes or uninitializes an existing STA caller.
static inline bool hx_wa_com_enter(bool *need_uninit) {
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (hr == S_OK || hr == S_FALSE) {
        *need_uninit = true;
        return true;
    }
    *need_uninit = false;
    return hr == RPC_E_CHANGED_MODE;
}

static inline IMMDeviceEnumerator *hx_wa_create_enumerator(void) {
    IMMDeviceEnumerator *en = NULL;
    if (FAILED(CoCreateInstance(&kHxClsidMMDeviceEnumerator, NULL, CLSCTX_ALL,
                                &kHxIidIMMDeviceEnumerator, (void **)&en))) {
        return NULL;
    }
    return en;
}

static inline void hx_wa_join_worker(HANDLE ev, HANDLE th, DWORD timeout_ms) {
    if (ev) SetEvent(ev);
    if (th) {
        DWORD wr = WaitForSingleObject(th, timeout_ms);
        CloseHandle(th);
        if (wr == WAIT_OBJECT_0 && ev) CloseHandle(ev);
    } else if (ev) {
        CloseHandle(ev);
    }
}

// ---- Agile refcounted completion handler for ActivateAudioInterfaceAsync ----

typedef struct HxWaActHandler {
    IActivateAudioInterfaceCompletionHandler iface;
    _Atomic LONG                             refs;
    HANDLE                                   done_ev;
    HRESULT                                  hr;
    IUnknown                                *unk;
} HxWaActHandler;

static inline HRESULT STDMETHODCALLTYPE hx_wa_act_qi(
    IActivateAudioInterfaceCompletionHandler *self, REFIID riid, void **ppv
) {
    if (!ppv) return E_POINTER;
    if (hx_wa_guid_eq(riid, &kHxIidIUnknown) ||
        hx_wa_guid_eq(riid, &kHxIidActivateHandler) ||
        hx_wa_guid_eq(riid, &kHxIidIAgileObject)) {
        *ppv = self;
        self->lpVtbl->AddRef(self);
        return S_OK;
    }
    *ppv = NULL;
    return E_NOINTERFACE;
}

static inline ULONG STDMETHODCALLTYPE hx_wa_act_addref(IActivateAudioInterfaceCompletionHandler *self) {
    HxWaActHandler *h = (HxWaActHandler *)self;
    return (ULONG)(atomic_fetch_add_explicit(&h->refs, 1, memory_order_relaxed) + 1);
}

static inline ULONG STDMETHODCALLTYPE hx_wa_act_release(IActivateAudioInterfaceCompletionHandler *self) {
    HxWaActHandler *h = (HxWaActHandler *)self;
    LONG prev = atomic_fetch_sub_explicit(&h->refs, 1, memory_order_acq_rel);
    if (prev == 1) {
        if (h->unk) IUnknown_Release(h->unk);
        if (h->done_ev) CloseHandle(h->done_ev);
        free(h);
        return 0u;
    }
    return (ULONG)(prev - 1);
}

static inline HRESULT STDMETHODCALLTYPE hx_wa_act_done(
    IActivateAudioInterfaceCompletionHandler *self, IActivateAudioInterfaceAsyncOperation *op
) {
    HxWaActHandler *h = (HxWaActHandler *)self;
    HRESULT hr = E_FAIL;
    IUnknown *unk = NULL;
    if (op) {
        HRESULT ghr = IActivateAudioInterfaceAsyncOperation_GetActivateResult(op, &hr, &unk);
        if (FAILED(ghr)) { hr = ghr; unk = NULL; }
    }
    h->hr = hr;
    h->unk = unk;
    SetEvent(h->done_ev);
    return S_OK;
}

// Note: caller retains ownership of `params` (never calls PropVariantClear here).
static inline IAudioClient *hx_wa_activate_async(const wchar_t *path, PROPVARIANT *params) {
    static IActivateAudioInterfaceCompletionHandlerVtbl vtbl = {
        hx_wa_act_qi, hx_wa_act_addref, hx_wa_act_release, hx_wa_act_done,
    };
    HxWaActHandler *h = (HxWaActHandler *)calloc(1, sizeof(*h));
    if (!h) return NULL;
    h->iface.lpVtbl = &vtbl;
    atomic_init(&h->refs, 1);
    h->hr = E_PENDING;
    h->done_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!h->done_ev) { free(h); return NULL; }

    IActivateAudioInterfaceAsyncOperation *op = NULL;
    HRESULT hr = ActivateAudioInterfaceAsync(path, &kHxIidIAudioClient, params, &h->iface, &op);
    IAudioClient *client = NULL;
    if (SUCCEEDED(hr) &&
        WaitForSingleObject(h->done_ev, HX_WA_ACTIVATE_WAIT_MS) == WAIT_OBJECT_0 &&
        SUCCEEDED(h->hr) && h->unk) {
        IUnknown *unk = h->unk;
        h->unk = NULL;
        (void)IUnknown_QueryInterface(unk, &kHxIidIAudioClient, (void **)&client);
        IUnknown_Release(unk);
    }
    if (op) IActivateAudioInterfaceAsyncOperation_Release(op);
    hx_wa_act_release(&h->iface);
    return client;
}

// ---- WAVEFORMATEX parsing & mono f32 downmix (zero-alloc, UBSan-safe) ----

typedef enum HxWaSampleKind {
    HX_WA_FMT_NONE = 0,
    HX_WA_FMT_F32,
    HX_WA_FMT_F64,
    HX_WA_FMT_I16,
    HX_WA_FMT_I24,
    HX_WA_FMT_I32,
} HxWaSampleKind;

typedef struct HxWaFormat {
    HxWaSampleKind kind;
    uint32_t       sample_rate;
    uint32_t       channels;
    uint32_t       block_align;
    uint32_t       bps;
} HxWaFormat;

static inline bool hx_wa_parse_format(const WAVEFORMATEX *wfx, HxWaFormat *out) {
    if (!wfx || !out) return false;
    WAVEFORMATEX hdr;
    memcpy(&hdr, wfx, sizeof(hdr));
    if (hdr.nChannels == 0 || hdr.nChannels > HX_WA_MAX_CHANNELS) return false;
    if (hdr.nSamplesPerSec < 8000u || hdr.nSamplesPerSec > 384000u) return false;

    uint16_t tag = hdr.wFormatTag;
    if (tag == WAVE_FORMAT_EXTENSIBLE) {
        if (hdr.cbSize < 22u) return false;
        GUID sub;
        memcpy(&sub, (const uint8_t *)wfx + offsetof(WAVEFORMATEXTENSIBLE, SubFormat), sizeof(sub));
        if (hx_wa_guid_eq(&sub, &kHxSubtypeFloat)) tag = WAVE_FORMAT_IEEE_FLOAT;
        else if (hx_wa_guid_eq(&sub, &kHxSubtypePcm)) tag = WAVE_FORMAT_PCM;
        else return false;
    }

    HxWaSampleKind kind = HX_WA_FMT_NONE;
    uint32_t bps = 0;
    if (tag == WAVE_FORMAT_IEEE_FLOAT) {
        if (hdr.wBitsPerSample == 32u) { kind = HX_WA_FMT_F32; bps = 4u; }
        else if (hdr.wBitsPerSample == 64u) { kind = HX_WA_FMT_F64; bps = 8u; }
    } else if (tag == WAVE_FORMAT_PCM) {
        if (hdr.wBitsPerSample == 16u) { kind = HX_WA_FMT_I16; bps = 2u; }
        else if (hdr.wBitsPerSample == 24u) { kind = HX_WA_FMT_I24; bps = 3u; }
        else if (hdr.wBitsPerSample == 32u) { kind = HX_WA_FMT_I32; bps = 4u; }
    }
    if (kind == HX_WA_FMT_NONE || hdr.nBlockAlign < (uint32_t)hdr.nChannels * bps) return false;
    out->kind = kind;
    out->sample_rate = hdr.nSamplesPerSec;
    out->channels = hdr.nChannels;
    out->block_align = hdr.nBlockAlign;
    out->bps = bps;
    return true;
}

static inline float hx_wa_decode_one(const uint8_t *p, HxWaSampleKind kind) {
    switch (kind) {
        case HX_WA_FMT_F32: {
            float v;
            memcpy(&v, p, sizeof(v));
            return isfinite(v) ? v : 0.0f;
        }
        case HX_WA_FMT_F64: {
            double v;
            memcpy(&v, p, sizeof(v));
            if (!isfinite(v)) return 0.0f;
            float fv = (float)v;
            return isfinite(fv) ? fv : 0.0f;
        }
        case HX_WA_FMT_I16: {
            int16_t v;
            memcpy(&v, p, sizeof(v));
            return (float)v * (1.0f / 32768.0f);
        }
        case HX_WA_FMT_I24: {
            uint32_t u = ((uint32_t)p[0] << 8) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 24);
            int32_t s;
            memcpy(&s, &u, sizeof(s));
            return (float)((double)s * (1.0 / 2147483648.0));
        }
        case HX_WA_FMT_I32: {
            int32_t v;
            memcpy(&v, p, sizeof(v));
            return (float)((double)v * (1.0 / 2147483648.0));
        }
        default:
            return 0.0f;
    }
}

static inline void hx_wa_decode_mono(
    const uint8_t *src, uint32_t frames, const HxWaFormat *fmt, float *dst
) {
    if (fmt->channels == 1u) {
        for (uint32_t i = 0; i < frames; i++) {
            dst[i] = hx_wa_decode_one(src + (size_t)i * fmt->block_align, fmt->kind);
        }
        return;
    }
    const float inv = 1.0f / (float)fmt->channels;
    for (uint32_t i = 0; i < frames; i++) {
        const uint8_t *fp = src + (size_t)i * fmt->block_align;
        float acc = 0.0f;
        for (uint32_t c = 0; c < fmt->channels; c++) {
            acc += hx_wa_decode_one(fp + (size_t)c * fmt->bps, fmt->kind);
        }
        float v = acc * inv;
        dst[i] = isfinite(v) ? v : 0.0f;
    }
}

// ---- Shared capture stream start/stop & zero-alloc packet drain ----

typedef struct HxWaStream {
    IAudioClient        *client;
    IAudioCaptureClient *capture;
    HANDLE               audio_ev;
    HxWaFormat           fmt;
    bool                 event_driven;
} HxWaStream;

static inline bool hx_wa_start_capture(
    IAudioClient *client, const HxWaFormat *fmt, bool event_driven, HxWaStream *out
) {
    HANDLE ev = NULL;
    if (event_driven) {
        ev = CreateEventW(NULL, FALSE, FALSE, NULL);
        if (!ev || FAILED(IAudioClient_SetEventHandle(client, ev))) {
            if (ev) CloseHandle(ev);
            return false;
        }
    }
    IAudioCaptureClient *cap = NULL;
    if (FAILED(IAudioClient_GetService(client, &kHxIidIAudioCaptureClient, (void **)&cap)) || !cap) {
        if (ev) CloseHandle(ev);
        return false;
    }
    if (FAILED(IAudioClient_Start(client))) {
        IAudioCaptureClient_Release(cap);
        if (ev) CloseHandle(ev);
        return false;
    }
    out->client = client;
    out->capture = cap;
    out->audio_ev = ev;
    out->fmt = *fmt;
    out->event_driven = event_driven;
    return true;
}

static inline void hx_wa_close_stream(HxWaStream *s) {
    if (s->client) (void)IAudioClient_Stop(s->client);
    if (s->capture) IAudioCaptureClient_Release(s->capture);
    if (s->client) IAudioClient_Release(s->client);
    if (s->audio_ev) CloseHandle(s->audio_ev);
    memset(s, 0, sizeof(*s));
}

static inline void hx_wa_push_zeros(HxFloatRing *ring, float *scratch, uint32_t cap, uint32_t frames) {
    uint32_t chunk = frames < cap ? frames : cap;
    memset(scratch, 0, (size_t)chunk * sizeof(float));
    while (frames > 0) {
        uint32_t n = frames < chunk ? frames : chunk;
        hx_ring_push(ring, scratch, n);
        frames -= n;
    }
}

static inline bool hx_wa_drain_capture(
    HxWaStream *s, HxFloatRing *ring, float *scratch, uint32_t scratch_cap,
    _Atomic uint64_t *discont, bool *got_any
) {
    if (got_any) *got_any = false;
    for (;;) {
        UINT32 pkt = 0;
        if (FAILED(IAudioCaptureClient_GetNextPacketSize(s->capture, &pkt))) return false;
        if (pkt == 0) return true;
        BYTE *data = NULL;
        UINT32 frames = 0;
        DWORD flags = 0;
        UINT64 qpc = 0;
        HRESULT hr = IAudioCaptureClient_GetBuffer(s->capture, &data, &frames, &flags, NULL, &qpc);
        if (hr == AUDCLNT_S_BUFFER_EMPTY) return true;
        if (FAILED(hr)) return false;
        if (discont && (flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY)) {
            atomic_fetch_add_explicit(discont, 1u, memory_order_relaxed);
        }
        if (frames > 0) {
            if (got_any) *got_any = true;
            if ((flags & AUDCLNT_BUFFERFLAGS_SILENT) || !data) {
                hx_wa_push_zeros(ring, scratch, scratch_cap, frames);
            } else {
                for (uint32_t off = 0; off < frames; ) {
                    uint32_t n = frames - off;
                    if (n > scratch_cap) n = scratch_cap;
                    hx_wa_decode_mono(data + (size_t)off * s->fmt.block_align, n, &s->fmt, scratch);
                    hx_ring_push(ring, scratch, n);
                    off += n;
                }
            }
        }
        if (FAILED(IAudioCaptureClient_ReleaseBuffer(s->capture, frames))) return false;
    }
}

static inline bool hx_wa_spawn_worker(
    LPTHREAD_START_ROUTINE proc, bool manual_reset, void (*on_exit)(void),
    HANDLE *out_ev, HANDLE *out_th
) {
    HANDLE ev = CreateEventW(NULL, manual_reset ? TRUE : FALSE, FALSE, NULL);
    if (!ev) return false;
    HANDLE th = CreateThread(NULL, 0, proc, ev, 0, NULL);
    if (!th) { CloseHandle(ev); return false; }
    *out_ev = ev;
    *out_th = th;
    if (on_exit) (void)atexit(on_exit);
    return true;
}

static inline bool hx_wa_has_pid(const DWORD *pids, size_t n, DWORD pid) {
    for (size_t i = 0; i < n; i++) if (pids[i] == pid) return true;
    return false;
}

// Collects distinct PIDs with AudioSessionStateActive on active endpoints for `flow`,
// excluding PID 0, `self_pid`, and (when `skip_sys_sounds`) the system-sounds session.
static inline size_t hx_wa_collect_active_pids(
    EDataFlow flow, bool skip_sys_sounds, DWORD *pids, size_t max_pids, DWORD self_pid
) {
    if (!pids || max_pids == 0) return 0;
    IMMDeviceEnumerator *en = hx_wa_create_enumerator();
    IMMDeviceCollection *col = NULL;
    if (!en) return 0;
    if (FAILED(IMMDeviceEnumerator_EnumAudioEndpoints(en, flow, DEVICE_STATE_ACTIVE, &col)) || !col) {
        IMMDeviceEnumerator_Release(en);
        return 0;
    }
    size_t count = 0;
    UINT n_dev = 0;
    (void)IMMDeviceCollection_GetCount(col, &n_dev);
    for (UINT d = 0; d < n_dev && count < max_pids; d++) {
        IMMDevice *dev = NULL;
        IAudioSessionManager2 *mgr = NULL;
        IAudioSessionEnumerator *se = NULL;
        if (SUCCEEDED(IMMDeviceCollection_Item(col, d, &dev)) && dev &&
            SUCCEEDED(IMMDevice_Activate(dev, &kHxIidIAudioSessionManager2, CLSCTX_ALL, NULL, (void **)&mgr)) && mgr &&
            SUCCEEDED(IAudioSessionManager2_GetSessionEnumerator(mgr, &se)) && se) {
            int n_sess = 0;
            (void)IAudioSessionEnumerator_GetCount(se, &n_sess);
            for (int s = 0; s < n_sess && count < max_pids; s++) {
                IAudioSessionControl *ctrl = NULL;
                if (FAILED(IAudioSessionEnumerator_GetSession(se, s, &ctrl)) || !ctrl) continue;
                AudioSessionState st = AudioSessionStateInactive;
                IAudioSessionControl2 *c2 = NULL;
                if (SUCCEEDED(IAudioSessionControl_GetState(ctrl, &st)) && st == AudioSessionStateActive &&
                    SUCCEEDED(IAudioSessionControl_QueryInterface(ctrl, &kHxIidIAudioSessionControl2, (void **)&c2)) && c2) {
                    DWORD pid = 0;
                    bool is_sys = skip_sys_sounds && (IAudioSessionControl2_IsSystemSoundsSession(c2) == S_OK);
                    if (!is_sys && SUCCEEDED(IAudioSessionControl2_GetProcessId(c2, &pid)) &&
                        pid != 0 && pid != self_pid && !hx_wa_has_pid(pids, count, pid)) {
                        pids[count++] = pid;
                    }
                    IAudioSessionControl2_Release(c2);
                }
                IAudioSessionControl_Release(ctrl);
            }
        }
        if (se) IAudioSessionEnumerator_Release(se);
        if (mgr) IAudioSessionManager2_Release(mgr);
        if (dev) IMMDevice_Release(dev);
    }
    IMMDeviceCollection_Release(col);
    IMMDeviceEnumerator_Release(en);
    return count;
}

#endif
