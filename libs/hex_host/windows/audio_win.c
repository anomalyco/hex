// Thin Windows WASAPI microphone capture host shim (12 hex_mac_* exports).
// Dedicated MTA capture thread with MMCSS "Pro Audio", zero-work IMMNotificationClient,
// 6-path shared-mode fallback ladder (including Intel SST polling and AutoConvert),
// and lock-free SPSC mono f32 output via HxFloatRing. Zero business logic.
#include "audio_win_common.h"
#include <avrt.h>
#include <stdio.h>
#include <wchar.h>
#include <wctype.h>

#define AW_SCRATCH_FRAMES    4096u
#define AW_OPEN_TIMEOUT_MS   15000u
#define AW_CLOSE_TIMEOUT_MS  5000u
#define AW_EVENT_WAIT_MS     100u
#define AW_POLL_INTERVAL_MS  10u
#define AW_POLL_BUFFER_HNS   10000000LL // 1 s (100 ns units)
#define AW_NO_MIC_BACKOFF_MS 1000u
#define AW_SPEAKER_FRONT_CTR 0x4u

static const wchar_t kAwDevIfaceCaptureStr[] = L"{2eef81be-33fa-4800-9670-1cd474972c3f}";

// ---- Global route generation & zero-work IMMNotificationClient ----

static _Atomic uint64_t g_aw_route_gen = 1u;
static _Atomic uint64_t g_aw_default_in_gen = 1u;
static _Atomic uint64_t g_aw_state_gen = 1u;
static _Atomic uint64_t g_aw_no_mic_until_ms = 0u;
static _Atomic uint64_t g_aw_no_mic_gen = 0u;

typedef struct AwNotifClient {
    IMMNotificationClient iface;
    _Atomic LONG          refs;
} AwNotifClient;

static HRESULT STDMETHODCALLTYPE aw_notif_qi(IMMNotificationClient *self, REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    if (hx_wa_guid_eq(riid, &kHxIidIUnknown) || hx_wa_guid_eq(riid, &kHxIidIMMNotificationClient)) {
        *ppv = self;
        self->lpVtbl->AddRef(self);
        return S_OK;
    }
    *ppv = NULL;
    return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE aw_notif_addref(IMMNotificationClient *self) {
    return (ULONG)(atomic_fetch_add_explicit(&((AwNotifClient *)self)->refs, 1, memory_order_relaxed) + 1);
}

static ULONG STDMETHODCALLTYPE aw_notif_release(IMMNotificationClient *self) {
    LONG prev = atomic_fetch_sub_explicit(&((AwNotifClient *)self)->refs, 1, memory_order_acq_rel);
    return prev > 1 ? (ULONG)(prev - 1) : 0u;
}

// Callbacks strictly bump atomics only: no COM calls, locks, allocations, or logging.
static HRESULT STDMETHODCALLTYPE aw_notif_state(IMMNotificationClient *s, LPCWSTR id, DWORD st) {
    (void)s; (void)id; (void)st;
    atomic_fetch_add_explicit(&g_aw_state_gen, 1u, memory_order_acq_rel);
    atomic_fetch_add_explicit(&g_aw_route_gen, 1u, memory_order_acq_rel);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE aw_notif_added(IMMNotificationClient *s, LPCWSTR id) {
    (void)s; (void)id;
    atomic_fetch_add_explicit(&g_aw_route_gen, 1u, memory_order_acq_rel);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE aw_notif_removed(IMMNotificationClient *s, LPCWSTR id) {
    (void)s; (void)id;
    atomic_fetch_add_explicit(&g_aw_state_gen, 1u, memory_order_acq_rel);
    atomic_fetch_add_explicit(&g_aw_route_gen, 1u, memory_order_acq_rel);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE aw_notif_default(IMMNotificationClient *s, EDataFlow f, ERole r, LPCWSTR id) {
    (void)s; (void)id;
    if (f == eCapture && r == eConsole) {
        atomic_fetch_add_explicit(&g_aw_default_in_gen, 1u, memory_order_acq_rel);
        atomic_fetch_add_explicit(&g_aw_route_gen, 1u, memory_order_acq_rel);
    }
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE aw_notif_prop(IMMNotificationClient *s, LPCWSTR id, const PROPERTYKEY k) {
    (void)s; (void)id; (void)k;
    return S_OK;
}

static IMMNotificationClientVtbl g_aw_notif_vtbl = {
    aw_notif_qi, aw_notif_addref, aw_notif_release,
    aw_notif_state, aw_notif_added, aw_notif_removed, aw_notif_default, aw_notif_prop,
};
static AwNotifClient g_aw_notif = { { &g_aw_notif_vtbl }, 1 };
static SRWLOCK       g_aw_watch_mu = SRWLOCK_INIT;
static _Atomic bool  g_aw_watch_started = false;
static bool          g_aw_watch_shutdown = false;
static HANDLE        g_aw_watch_stop_ev = NULL;
static HANDLE        g_aw_watch_thread = NULL;

static DWORD WINAPI aw_watcher_proc(LPVOID arg) {
    HANDLE stop_ev = (HANDLE)arg;
    bool uninit = false, registered = false;
    IMMDeviceEnumerator *en = hx_wa_com_enter(&uninit) ? hx_wa_create_enumerator() : NULL;
    if (en) {
        registered = SUCCEEDED(IMMDeviceEnumerator_RegisterEndpointNotificationCallback(en, &g_aw_notif.iface));
    }
    uint64_t seen = atomic_load_explicit(&g_aw_route_gen, memory_order_acquire);
    while (WaitForSingleObject(stop_ev, 250u) == WAIT_TIMEOUT) {
        uint64_t cur = atomic_load_explicit(&g_aw_route_gen, memory_order_acquire);
        if (cur != seen) { seen = cur; hex_mac_wake_ui(); }
    }
    if (registered && en) {
        (void)IMMDeviceEnumerator_UnregisterEndpointNotificationCallback(en, &g_aw_notif.iface);
    }
    if (en) IMMDeviceEnumerator_Release(en);
    if (uninit) CoUninitialize();
    return 0;
}

static void aw_watcher_atexit(void) {
    AcquireSRWLockExclusive(&g_aw_watch_mu);
    g_aw_watch_shutdown = true;
    HANDLE ev = g_aw_watch_stop_ev, th = g_aw_watch_thread;
    g_aw_watch_stop_ev = NULL;
    g_aw_watch_thread = NULL;
    ReleaseSRWLockExclusive(&g_aw_watch_mu);
    hx_wa_join_worker(ev, th, 500u);
}

static void aw_ensure_watcher(void) {
    if (atomic_load_explicit(&g_aw_watch_started, memory_order_acquire)) return;
    AcquireSRWLockExclusive(&g_aw_watch_mu);
    if (!atomic_load_explicit(&g_aw_watch_started, memory_order_relaxed) && !g_aw_watch_shutdown) {
        if (hx_wa_spawn_worker(aw_watcher_proc, true, aw_watcher_atexit, &g_aw_watch_stop_ev, &g_aw_watch_thread)) {
            atomic_store_explicit(&g_aw_watch_started, true, memory_order_release);
        }
    }
    ReleaseSRWLockExclusive(&g_aw_watch_mu);
}

// ---- 6-path WASAPI shared-mode capture ladder (fresh IAudioClient per try) ----
// 0: Event, 1: Polling (Intel SST E_INVALIDARG), 2: IAudioClient3 shared stream,
// 3: ActivateAudioInterfaceAsync(swd path), 4: ActivateAudioInterfaceAsync(default),
// 5: AutoConvert 16 kHz mono f32 WAVEFORMATEXTENSIBLE.

static bool aw_try_open_path(int path, IMMDevice *dev, const wchar_t *dev_id, bool is_default, HxWaStream *out) {
    memset(out, 0, sizeof(*out));
    IAudioClient *client = NULL;
    IAudioClient3 *client3 = NULL;
    WAVEFORMATEX *mix = NULL;
    WAVEFORMATEXTENSIBLE wfx16;
    const WAVEFORMATEX *use_fmt = NULL;
    bool ev_driven = (path != 1);
    HRESULT hr = E_FAIL;

    if (path == 2) {
        if (FAILED(IMMDevice_Activate(dev, &kHxIidIAudioClient3, CLSCTX_ALL, NULL, (void **)&client3)) || !client3)
            return false;
        client = (IAudioClient *)client3;
    } else if (path == 3) {
        if (!dev_id || !dev_id[0]) return false;
        size_t cap = wcslen(dev_id) + 96u;
        wchar_t *ip = (wchar_t *)malloc(cap * sizeof(wchar_t));
        if (!ip) return false;
        _snwprintf(ip, cap, L"\\\\?\\swd#mmdevapi#%ls#%ls", dev_id, kAwDevIfaceCaptureStr);
        ip[cap - 1u] = L'\0';
        for (size_t i = 0; ip[i]; i++) ip[i] = (wchar_t)towlower(ip[i]);
        client = hx_wa_activate_async(ip, NULL);
        free(ip);
        if (!client) return false;
    } else if (path == 4) {
        if (!is_default) return false;
        client = hx_wa_activate_async(kAwDevIfaceCaptureStr, NULL);
        if (!client) return false;
    } else {
        if (FAILED(IMMDevice_Activate(dev, &kHxIidIAudioClient, CLSCTX_ALL, NULL, (void **)&client)) || !client)
            return false;
    }

    if (path == 5) {
        memset(&wfx16, 0, sizeof(wfx16));
        wfx16.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE;
        wfx16.Format.nChannels = 1;
        wfx16.Format.nSamplesPerSec = 16000;
        wfx16.Format.wBitsPerSample = 32;
        wfx16.Format.nBlockAlign = 4;
        wfx16.Format.nAvgBytesPerSec = 64000;
        wfx16.Format.cbSize = 22;
        wfx16.Samples.wValidBitsPerSample = 32;
        wfx16.dwChannelMask = AW_SPEAKER_FRONT_CTR;
        wfx16.SubFormat = kHxSubtypeFloat;
        use_fmt = &wfx16.Format;
    } else {
        if (FAILED(IAudioClient_GetMixFormat(client, &mix)) || !mix) goto fail;
        use_fmt = mix;
    }

    HxWaFormat fmt;
    if (!hx_wa_parse_format(use_fmt, &fmt)) goto fail;

    if (path == 0 || path == 3 || path == 4) {
        hr = IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, use_fmt, NULL);
    } else if (path == 1) {
        hr = IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, 0, AW_POLL_BUFFER_HNS, 0, use_fmt, NULL);
    } else if (path == 2) {
        UINT32 def_p = 0, fund_p = 0, min_p = 0, max_p = 0;
        hr = IAudioClient3_GetSharedModeEnginePeriod(client3, use_fmt, &def_p, &fund_p, &min_p, &max_p);
        hr = (SUCCEEDED(hr) && def_p > 0)
            ? IAudioClient3_InitializeSharedAudioStream(client3, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, def_p, use_fmt, NULL)
            : (FAILED(hr) ? hr : E_FAIL);
    } else {
        DWORD flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK |
                      AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM |
                      AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        hr = IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, use_fmt, NULL);
    }
    if (FAILED(hr) || !hx_wa_start_capture(client, &fmt, ev_driven, out)) goto fail;
    if (mix) CoTaskMemFree(mix);
    return true;

fail:
    if (mix) CoTaskMemFree(mix);
    IAudioClient_Release(client);
    return false;
}

// ---- Capture handle & dedicated MTA thread ----

typedef struct AwCapture {
    _Atomic LONG     refs;
    _Atomic bool     stop;
    _Atomic bool     open_ok;
    _Atomic bool     route_dirty;
    _Atomic uint64_t discontinuities;
    bool             is_default;
    uint64_t         open_default_in_gen;
    uint32_t         sample_rate;
    uint32_t         channels;
    wchar_t         *want_uid;
    HANDLE           ready_ev;
    HANDLE           stop_ev;
    HANDLE           thread;
    HxFloatRing      ring;
    float            mono_tmp[AW_SCRATCH_FRAMES];
} AwCapture;

static void aw_capture_release(AwCapture *a) {
    if (!a || atomic_fetch_sub_explicit(&a->refs, 1, memory_order_acq_rel) != 1) return;
    hx_ring_free(&a->ring);
    if (a->ready_ev) CloseHandle(a->ready_ev);
    if (a->stop_ev) CloseHandle(a->stop_ev);
    free(a->want_uid);
    free(a);
}

static bool aw_is_active_capture(IMMDevice *dev) {
    IMMEndpoint *ep = NULL;
    if (FAILED(IMMDevice_QueryInterface(dev, &kHxIidIMMEndpoint, (void **)&ep)) || !ep) return false;
    EDataFlow flow = eRender;
    HRESULT hr = IMMEndpoint_GetDataFlow(ep, &flow);
    IMMEndpoint_Release(ep);
    DWORD state = 0;
    return SUCCEEDED(hr) && flow == eCapture &&
           SUCCEEDED(IMMDevice_GetState(dev, &state)) && state == DEVICE_STATE_ACTIVE;
}

static void aw_mark_dirty(AwCapture *a, bool bump_gen) {
    if (!atomic_exchange_explicit(&a->route_dirty, true, memory_order_acq_rel)) {
        if (bump_gen) atomic_fetch_add_explicit(&g_aw_route_gen, 1u, memory_order_acq_rel);
        hex_mac_wake_ui();
    }
}

static DWORD WINAPI aw_capture_proc(LPVOID arg) {
    AwCapture *a = (AwCapture *)arg;
    bool uninit = false, opened = false;
    IMMDeviceEnumerator *en = NULL;
    IMMDevice *dev = NULL;
    LPWSTR dev_id = NULL;
    HANDLE mmcss = NULL;
    DWORD task_idx = 0;
    HxWaStream st;
    memset(&st, 0, sizeof(st));

    if (!hx_wa_com_enter(&uninit)) goto open_fail;
    en = hx_wa_create_enumerator();
    if (!en) goto open_fail;

    HRESULT hr;
    if (a->is_default) {
        hr = IMMDeviceEnumerator_GetDefaultAudioEndpoint(en, eCapture, eConsole, &dev);
        if (hr == E_NOTFOUND || hr == HRESULT_FROM_WIN32(ERROR_NOT_FOUND)) {
            atomic_store_explicit(&g_aw_no_mic_gen,
                atomic_load_explicit(&g_aw_route_gen, memory_order_acquire), memory_order_release);
            atomic_store_explicit(&g_aw_no_mic_until_ms,
                GetTickCount64() + AW_NO_MIC_BACKOFF_MS, memory_order_release);
            goto open_fail;
        }
    } else {
        hr = IMMDeviceEnumerator_GetDevice(en, a->want_uid, &dev);
    }
    if (FAILED(hr) || !dev || !aw_is_active_capture(dev)) goto open_fail;
    (void)IMMDevice_GetId(dev, &dev_id);

    for (int path = 0; path < 6; path++) {
        if (atomic_load_explicit(&a->stop, memory_order_acquire)) goto open_fail;
        if (aw_try_open_path(path, dev, dev_id, a->is_default, &st)) { opened = true; break; }
    }
    if (!opened) goto open_fail;

    mmcss = AvSetMmThreadCharacteristicsW(L"Pro Audio", &task_idx);
    a->sample_rate = st.fmt.sample_rate;
    a->channels = st.fmt.channels;
    uint64_t seen_state = atomic_load_explicit(&g_aw_state_gen, memory_order_acquire);
    atomic_store_explicit(&a->open_ok, true, memory_order_release);
    SetEvent(a->ready_ev);

    HANDLE waits[2] = { a->stop_ev, st.audio_ev };
    DWORD n_waits = st.event_driven ? 2u : 1u;
    DWORD wait_ms = st.event_driven ? AW_EVENT_WAIT_MS : AW_POLL_INTERVAL_MS;
    while (!atomic_load_explicit(&a->stop, memory_order_acquire)) {
        DWORD wr = WaitForMultipleObjects(n_waits, waits, FALSE, wait_ms);
        if (wr == WAIT_OBJECT_0 || wr == WAIT_FAILED) break;
        if (!hx_wa_drain_capture(&st, &a->ring, a->mono_tmp, AW_SCRATCH_FRAMES, &a->discontinuities, NULL)) {
            aw_mark_dirty(a, true);
            break;
        }
        if (a->is_default &&
            atomic_load_explicit(&g_aw_default_in_gen, memory_order_acquire) != a->open_default_in_gen) {
            aw_mark_dirty(a, false);
        }
        uint64_t sg = atomic_load_explicit(&g_aw_state_gen, memory_order_acquire);
        if (sg != seen_state) {
            seen_state = sg;
            DWORD ds = 0;
            if (FAILED(IMMDevice_GetState(dev, &ds)) || ds != DEVICE_STATE_ACTIVE) {
                aw_mark_dirty(a, true);
                break;
            }
        }
    }
    goto cleanup;

open_fail:
    atomic_store_explicit(&a->open_ok, false, memory_order_release);
    SetEvent(a->ready_ev);

cleanup:
    hx_wa_close_stream(&st);
    if (mmcss) (void)AvRevertMmThreadCharacteristics(mmcss);
    if (dev_id) CoTaskMemFree(dev_id);
    if (dev) IMMDevice_Release(dev);
    if (en) IMMDeviceEnumerator_Release(en);
    if (uninit) CoUninitialize();
    aw_capture_release(a);
    return 0;
}

// ---- Device classification, TSV formatting & mic privacy ----

static bool aw_wcs_contains_ci(const wchar_t *hay, const wchar_t *needle) {
    if (!hay || !needle || !needle[0]) return false;
    size_t nlen = wcslen(needle);
    for (const wchar_t *p = hay; *p; p++) {
        if (_wcsnicmp(p, needle, nlen) == 0) return true;
    }
    return false;
}

static void aw_classify_input(
    const wchar_t *en, const wchar_t *inst, uint32_t ff, int *out_bt, int *out_builtin
) {
    bool bt = false, known_wired = false, internal_bus = false;
    if (en && en[0]) {
        if (!_wcsicmp(en, L"BTHENUM") || !_wcsicmp(en, L"BTHHFENUM") ||
            !_wcsicmp(en, L"BTHLEENUM") || !_wcsicmp(en, L"BTHLE") || !_wcsicmp(en, L"BTHLEDEVICE")) {
            bt = true;
        } else if (!_wcsicmp(en, L"HDAUDIO") || !_wcsicmp(en, L"INTELAUDIO") ||
                   !_wcsicmp(en, L"ACPI") || !_wcsicmp(en, L"PCI")) {
            known_wired = true;
            internal_bus = true;
        } else if (!_wcsicmp(en, L"USB") || !_wcsicmp(en, L"USB4") ||
                   !_wcsicmp(en, L"ROOT") || !_wcsicmp(en, L"SWD")) {
            known_wired = true;
        }
    }
    if (!bt && inst && (aw_wcs_contains_ci(inst, L"BTHENUM") ||
                        aw_wcs_contains_ci(inst, L"BTHHFENUM") ||
                        aw_wcs_contains_ci(inst, L"BTHLE"))) {
        bt = true;
    }
    // Unknown bus with Headset/Handset form factor matches Bluetooth HFP endpoints.
    if (!bt && !known_wired && (ff == (uint32_t)Headset || ff == (uint32_t)Handset)) bt = true;
    *out_bt = bt ? 1 : 0;
    *out_builtin = (!bt && internal_bus) ? 1 : 0;
}

static uint64_t aw_append_clean(uint8_t *out, uint64_t pos, const char *s, uint64_t len) {
    for (uint64_t i = 0; i < len; i++) {
        uint8_t c = (uint8_t)s[i];
        out[pos++] = (c < 0x20u || c == 0x7Fu) ? (uint8_t)' ' : c;
    }
    return pos;
}

static uint64_t aw_append_input_row(
    uint8_t *out, uint64_t pos, uint64_t cap,
    const char *uid, const char *name, int is_def, int is_bt, int is_bi
) {
    if (!out || pos >= cap || !uid || !uid[0] || !name || !name[0]) return pos;
    uint64_t ulen = hex_utf8_safe_prefix(uid, (uint64_t)strlen(uid), 512u);
    uint64_t nlen = hex_utf8_safe_prefix(name, (uint64_t)strlen(name), 256u);
    if (ulen == 0 || nlen == 0 || ulen + 1u + nlen + 7u > cap - pos) return pos;
    pos = aw_append_clean(out, pos, uid, ulen);
    out[pos++] = (uint8_t)'\t';
    pos = aw_append_clean(out, pos, name, nlen);
    out[pos++] = (uint8_t)'\t';
    out[pos++] = is_def ? (uint8_t)'1' : (uint8_t)'0';
    out[pos++] = (uint8_t)'\t';
    out[pos++] = is_bt ? (uint8_t)'1' : (uint8_t)'0';
    out[pos++] = (uint8_t)'\t';
    out[pos++] = is_bi ? (uint8_t)'1' : (uint8_t)'0';
    out[pos++] = (uint8_t)'\n';
    return pos;
}

static bool aw_reg_consent_denied(HKEY root, const wchar_t *subkey) {
    wchar_t buf[64];
    DWORD sz = (DWORD)sizeof(buf);
    if (RegGetValueW(root, subkey, L"Value", RRF_RT_REG_SZ, NULL, buf, &sz) != ERROR_SUCCESS) return false;
    buf[63] = L'\0';
    return _wcsicmp(buf, L"Deny") == 0;
}

// ---- Public hex_mac_* exports (12) ----

uint64_t hex_mac_mic_auth_status(void) {
    static const wchar_t kMic[] =
        L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";
    static const wchar_t kNonPkg[] =
        L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged";
    if (aw_reg_consent_denied(HKEY_LOCAL_MACHINE, kMic) ||
        aw_reg_consent_denied(HKEY_CURRENT_USER, kMic) ||
        aw_reg_consent_denied(HKEY_CURRENT_USER, kNonPkg)) {
        return 2u; // Denied
    }
    return 3u; // Authorized
}

uint64_t hex_mac_mic_request_auth(void) {
    hex_mac_wake_ui();
    return 1u;
}

uint64_t hex_mac_audio_list_inputs(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0u;
    aw_ensure_watcher();
    bool uninit = false;
    if (!hx_wa_com_enter(&uninit)) return 0u;

    uint64_t pos = 0;
    IMMDeviceEnumerator *en = hx_wa_create_enumerator();
    IMMDeviceCollection *col = NULL;
    IMMDevice *def_dev = NULL;
    LPWSTR def_id = NULL;
    if (!en) goto done;

    if (SUCCEEDED(IMMDeviceEnumerator_GetDefaultAudioEndpoint(en, eCapture, eConsole, &def_dev)) && def_dev) {
        (void)IMMDevice_GetId(def_dev, &def_id);
        IMMDevice_Release(def_dev);
    }
    if (FAILED(IMMDeviceEnumerator_EnumAudioEndpoints(en, eCapture, DEVICE_STATE_ACTIVE, &col)) || !col) goto done;
    UINT count = 0;
    if (FAILED(IMMDeviceCollection_GetCount(col, &count))) goto done;

    for (UINT i = 0; i < count; i++) {
        IMMDevice *dev = NULL;
        LPWSTR wid = NULL;
        IPropertyStore *ps = NULL;
        if (FAILED(IMMDeviceCollection_Item(col, i, &dev)) || !dev) continue;
        if (SUCCEEDED(IMMDevice_GetId(dev, &wid)) && wid &&
            SUCCEEDED(IMMDevice_OpenPropertyStore(dev, STGM_READ, &ps)) && ps) {
            PROPVARIANT pn, pe, pi, pf;
            PropVariantInit(&pn); PropVariantInit(&pe); PropVariantInit(&pi); PropVariantInit(&pf);
            (void)IPropertyStore_GetValue(ps, &kHxPkeyFriendlyName, &pn);
            (void)IPropertyStore_GetValue(ps, &kHxPkeyEnumeratorName, &pe);
            (void)IPropertyStore_GetValue(ps, &kHxPkeyInstanceId, &pi);
            (void)IPropertyStore_GetValue(ps, &kHxPkeyFormFactor, &pf);
            const wchar_t *wn = (pn.vt == VT_LPWSTR && pn.pwszVal) ? pn.pwszVal : NULL;
            const wchar_t *we = (pe.vt == VT_LPWSTR && pe.pwszVal) ? pe.pwszVal : NULL;
            const wchar_t *wi = (pi.vt == VT_LPWSTR && pi.pwszVal) ? pi.pwszVal : NULL;
            uint32_t ff = (pf.vt == VT_UI4) ? pf.ulVal : (uint32_t)UnknownFormFactor;
            if (wn && wn[0]) {
                char *u8 = hx_wide_to_utf8(wid);
                char *n8 = hx_wide_to_utf8(wn);
                if (u8 && n8) {
                    int is_bt = 0, is_bi = 0;
                    aw_classify_input(we, wi, ff, &is_bt, &is_bi);
                    int is_def = (def_id && _wcsicmp(wid, def_id) == 0) ? 1 : 0;
                    pos = aw_append_input_row(out, pos, out_cap, u8, n8, is_def, is_bt, is_bi);
                }
                free(u8);
                free(n8);
            }
            PropVariantClear(&pn); PropVariantClear(&pe); PropVariantClear(&pi); PropVariantClear(&pf);
        }
        if (ps) IPropertyStore_Release(ps);
        if (wid) CoTaskMemFree(wid);
        IMMDevice_Release(dev);
    }

done:
    if (def_id) CoTaskMemFree(def_id);
    if (col) IMMDeviceCollection_Release(col);
    if (en) IMMDeviceEnumerator_Release(en);
    if (uninit) CoUninitialize();
    return pos;
}

uint64_t hex_mac_audio_open(void) {
    return hex_mac_audio_open_device(NULL, 0u);
}

uint64_t hex_mac_audio_open_device(const uint8_t *uid, uint64_t uid_len) {
    if (uid_len > 0 && (!uid || uid_len > 1024u)) return 0u;
    aw_ensure_watcher();

    bool is_default = (uid_len == 0);
    if (is_default) {
        uint64_t until = atomic_load_explicit(&g_aw_no_mic_until_ms, memory_order_acquire);
        uint64_t gen = atomic_load_explicit(&g_aw_route_gen, memory_order_acquire);
        if (until != 0 && gen == atomic_load_explicit(&g_aw_no_mic_gen, memory_order_acquire) &&
            GetTickCount64() < until) return 0u;
    }

    wchar_t *wuid = NULL;
    if (!is_default) {
        wuid = hx_utf8_to_wide(uid, uid_len);
        if (!wuid || !wuid[0]) { free(wuid); return 0u; }
    }

    AwCapture *a = (AwCapture *)calloc(1, sizeof(*a));
    if (!a) { free(wuid); return 0u; }
    atomic_init(&a->refs, 2);
    a->is_default = is_default;
    a->open_default_in_gen = atomic_load_explicit(&g_aw_default_in_gen, memory_order_acquire);
    a->want_uid = wuid;
    a->ready_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    a->stop_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!a->ready_ev || !a->stop_ev || !hx_ring_init(&a->ring, HX_AUDIO_RING_CAP) ||
        !(a->thread = CreateThread(NULL, 0, aw_capture_proc, a, 0, NULL))) {
        atomic_store_explicit(&a->refs, 1, memory_order_relaxed);
        aw_capture_release(a);
        return 0u;
    }

    DWORD wr = WaitForSingleObject(a->ready_ev, AW_OPEN_TIMEOUT_MS);
    if (wr == WAIT_OBJECT_0 && atomic_load_explicit(&a->open_ok, memory_order_acquire)) {
        return (uint64_t)(uintptr_t)a;
    }
    atomic_store_explicit(&a->stop, true, memory_order_release);
    SetEvent(a->stop_ev);
    if (wr == WAIT_OBJECT_0) (void)WaitForSingleObject(a->thread, AW_CLOSE_TIMEOUT_MS);
    CloseHandle(a->thread);
    a->thread = NULL;
    aw_capture_release(a);
    return 0u;
}

uint64_t hex_mac_audio_close(uint64_t handle) {
    AwCapture *a = (AwCapture *)(uintptr_t)handle;
    if (!a) return 0u;
    atomic_store_explicit(&a->stop, true, memory_order_release);
    if (a->stop_ev) SetEvent(a->stop_ev);
    if (a->thread) {
        (void)WaitForSingleObject(a->thread, AW_CLOSE_TIMEOUT_MS);
        CloseHandle(a->thread);
        a->thread = NULL;
    }
    aw_capture_release(a);
    return 1u;
}

uint64_t hex_mac_audio_sample_rate(uint64_t handle) {
    AwCapture *a = (AwCapture *)(uintptr_t)handle;
    return a ? (uint64_t)a->sample_rate : 0u;
}

uint64_t hex_mac_audio_channels(uint64_t handle) {
    AwCapture *a = (AwCapture *)(uintptr_t)handle;
    return a ? (uint64_t)a->channels : 0u;
}

uint64_t hex_mac_audio_drain(uint64_t handle, float *out, uint64_t out_cap) {
    AwCapture *a = (AwCapture *)(uintptr_t)handle;
    return (a && out && out_cap > 0) ? hx_ring_drain(&a->ring, out, out_cap) : 0u;
}

uint64_t hex_mac_audio_dropped(uint64_t handle) {
    AwCapture *a = (AwCapture *)(uintptr_t)handle;
    return a ? atomic_load_explicit(&a->ring.dropped, memory_order_relaxed) : 0u;
}

uint64_t hex_mac_audio_route_dirty(uint64_t handle) {
    AwCapture *a = (AwCapture *)(uintptr_t)handle;
    if (!a) return 0u;
    // Sticky atomic_load matching audio_mac.m (cleared only on close + reopen).
    if (atomic_load_explicit(&a->route_dirty, memory_order_acquire)) return 1u;
    if (a->is_default &&
        atomic_load_explicit(&g_aw_default_in_gen, memory_order_acquire) != a->open_default_in_gen) {
        atomic_store_explicit(&a->route_dirty, true, memory_order_release);
        return 1u;
    }
    return 0u;
}

uint64_t hex_mac_audio_route_gen(void) {
    aw_ensure_watcher();
    return atomic_load_explicit(&g_aw_route_gen, memory_order_acquire);
}
