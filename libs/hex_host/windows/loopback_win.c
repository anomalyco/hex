// Thin Windows WASAPI system-audio loopback & active-mic-apps host shim (7 hex_mac_* exports).
// Prefers per-process loopback excluding our own process tree (Win10 20348+ / Win11),
// falls back to default eRender AUDCLNT_STREAMFLAGS_LOOPBACK, synthesizes silence when
// WASAPI stalls on an idle render endpoint, and caches active mic apps asynchronously.
#include "audio_win_common.h"
#include "meeting_mac_fmt.h"
#include <audioclientactivationparams.h>
#include <avrt.h>
#include <tlhelp32.h>
#include <wchar.h>

#define LW_RING_CAP         (1u << 19) // ~10.9 s @ 48 kHz mono (matches meeting_mac.m)
#define LW_SCRATCH_FRAMES   4096u
#define LW_OPEN_TIMEOUT_MS  6000u
#define LW_CLOSE_TIMEOUT_MS 5000u
#define LW_PROC_BUF_HNS     200000LL   // 20 ms
#define LW_POLL_BUF_HNS     10000000LL // 1 s
#define LW_WAIT_MS          20u
#define LW_SILENCE_GATE_MS  50u
#define LW_SILENCE_KEEP_MS  30u
#define LW_SILENCE_MAX_MS   200u
#define LW_MIC_APPS_TTL_MS  800u
#define LW_MAX_ACTIVE_PIDS  64u
#define LW_MAX_PARENT_HOPS  8u

// ---- Loopback open: process-exclude first, then default eRender fallback ----

static IAudioClient *lw_activate_process_loopback(void) {
#ifdef VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK
    AUDIOCLIENT_ACTIVATION_PARAMS params;
    memset(&params, 0, sizeof(params));
    params.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
    params.ProcessLoopbackParams.TargetProcessId = GetCurrentProcessId();
    params.ProcessLoopbackParams.ProcessLoopbackMode = PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE;

    // CRITICAL: pBlobData points to stack memory. NEVER call PropVariantClear(&pv),
    // because PropVariantClear calls CoTaskMemFree on pBlobData and corrupts the heap.
    PROPVARIANT pv;
    memset(&pv, 0, sizeof(pv));
    pv.vt = VT_BLOB;
    pv.blob.cbSize = (ULONG)sizeof(params);
    pv.blob.pBlobData = (BYTE *)&params;
    return hx_wa_activate_async(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &pv);
#else
    return NULL;
#endif
}

static bool lw_open_process_loopback(uint32_t fixed_rate, HxWaStream *out) {
    uint32_t rates[2] = { fixed_rate ? fixed_rate : 48000u, 44100u };
    size_t n_rates = fixed_rate ? 1u : 2u;
    const DWORD flags = AUDCLNT_STREAMFLAGS_LOOPBACK |
                        AUDCLNT_STREAMFLAGS_EVENTCALLBACK |
                        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM |
                        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // Process loopback does not support GetMixFormat; request plain 16-bit stereo PCM.
    for (size_t i = 0; i < n_rates; i++) {
        IAudioClient *client = lw_activate_process_loopback();
        if (!client) return false;
        WAVEFORMATEX wfx;
        memset(&wfx, 0, sizeof(wfx));
        wfx.wFormatTag = WAVE_FORMAT_PCM;
        wfx.nChannels = 2;
        wfx.nSamplesPerSec = rates[i];
        wfx.wBitsPerSample = 16;
        wfx.nBlockAlign = 4;
        wfx.nAvgBytesPerSec = rates[i] * 4u;
        HxWaFormat fmt;
        if (hx_wa_parse_format(&wfx, &fmt) &&
            SUCCEEDED(IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, flags, LW_PROC_BUF_HNS, 0, &wfx, NULL)) &&
            hx_wa_start_capture(client, &fmt, true, out)) {
            return true;
        }
        IAudioClient_Release(client);
    }
    return false;
}

static bool lw_open_endpoint_loopback(uint32_t fixed_rate, HxWaStream *out) {
    IMMDeviceEnumerator *en = hx_wa_create_enumerator();
    if (!en) return false;
    IMMDevice *dev = NULL;
    HRESULT hr = IMMDeviceEnumerator_GetDefaultAudioEndpoint(en, eRender, eConsole, &dev);
    IMMDeviceEnumerator_Release(en);
    if (FAILED(hr) || !dev) return false;

    bool ok = false;
    for (int mode = 0; mode < 2 && !ok; mode++) {
        bool ev_driven = (mode == 0);
        IAudioClient *client = NULL;
        if (FAILED(IMMDevice_Activate(dev, &kHxIidIAudioClient, CLSCTX_ALL, NULL, (void **)&client)) || !client) break;
        WAVEFORMATEX *mix = NULL;
        WAVEFORMATEX fixed;
        const WAVEFORMATEX *use_fmt = NULL;
        DWORD flags = AUDCLNT_STREAMFLAGS_LOOPBACK | (ev_driven ? AUDCLNT_STREAMFLAGS_EVENTCALLBACK : 0u);
        if (fixed_rate != 0u) {
            memset(&fixed, 0, sizeof(fixed));
            fixed.wFormatTag = WAVE_FORMAT_IEEE_FLOAT;
            fixed.nChannels = 2;
            fixed.nSamplesPerSec = fixed_rate;
            fixed.wBitsPerSample = 32;
            fixed.nBlockAlign = 8;
            fixed.nAvgBytesPerSec = fixed_rate * 8u;
            flags |= AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            use_fmt = &fixed;
        } else if (SUCCEEDED(IAudioClient_GetMixFormat(client, &mix)) && mix) {
            use_fmt = mix;
        }
        HxWaFormat fmt;
        REFERENCE_TIME dur = ev_driven ? 0 : LW_POLL_BUF_HNS;
        if (use_fmt && hx_wa_parse_format(use_fmt, &fmt) &&
            SUCCEEDED(IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, flags, dur, 0, use_fmt, NULL)) &&
            hx_wa_start_capture(client, &fmt, ev_driven, out)) {
            ok = true;
        } else {
            IAudioClient_Release(client);
        }
        if (mix) CoTaskMemFree(mix);
    }
    IMMDevice_Release(dev);
    return ok;
}

static bool lw_open_stream(uint32_t fixed_rate, HxWaStream *out) {
    memset(out, 0, sizeof(*out));
    return lw_open_process_loopback(fixed_rate, out) || lw_open_endpoint_loopback(fixed_rate, out);
}

// ---- Loopback handle & dedicated MTA thread ----

typedef struct LwTap {
    _Atomic LONG refs;
    _Atomic bool stop;
    _Atomic bool open_ok;
    uint32_t     sample_rate;
    HANDLE       ready_ev;
    HANDLE       stop_ev;
    HANDLE       thread;
    HxFloatRing  ring;
    float        mono_tmp[LW_SCRATCH_FRAMES];
} LwTap;

static void lw_tap_release(LwTap *t) {
    if (!t || atomic_fetch_sub_explicit(&t->refs, 1, memory_order_acq_rel) != 1) return;
    hx_ring_free(&t->ring);
    if (t->ready_ev) CloseHandle(t->ready_ev);
    if (t->stop_ev) CloseHandle(t->stop_ev);
    free(t);
}

static uint64_t lw_qpc_now(void) {
    LARGE_INTEGER v;
    QueryPerformanceCounter(&v);
    return (uint64_t)v.QuadPart;
}

static DWORD WINAPI lw_tap_proc(LPVOID arg) {
    LwTap *t = (LwTap *)arg;
    bool uninit = false;
    HxWaStream s;
    memset(&s, 0, sizeof(s));
    if (!hx_wa_com_enter(&uninit) || !lw_open_stream(0u, &s)) {
        atomic_store_explicit(&t->open_ok, false, memory_order_release);
        SetEvent(t->ready_ev);
        if (uninit) CoUninitialize();
        lw_tap_release(t);
        return 0;
    }

    DWORD task_idx = 0;
    HANDLE mmcss = AvSetMmThreadCharacteristicsW(L"Pro Audio", &task_idx);
    LARGE_INTEGER freq_li;
    QueryPerformanceFrequency(&freq_li);
    const uint64_t qpc_freq = freq_li.QuadPart > 0 ? (uint64_t)freq_li.QuadPart : 10000000ULL;

    t->sample_rate = s.fmt.sample_rate;
    atomic_store_explicit(&t->open_ok, true, memory_order_release);
    SetEvent(t->ready_ev);

    uint64_t last_qpc = lw_qpc_now();
    DWORD backoff_ms = 250u;
    while (!atomic_load_explicit(&t->stop, memory_order_acquire)) {
        if (!s.client) {
            if (WaitForSingleObject(t->stop_ev, backoff_ms) == WAIT_OBJECT_0) break;
            if (lw_open_stream(t->sample_rate, &s)) {
                backoff_ms = 250u;
                last_qpc = lw_qpc_now();
            } else if (backoff_ms < 2000u) {
                backoff_ms *= 2u;
            }
            continue;
        }
        HANDLE waits[2] = { t->stop_ev, s.audio_ev };
        DWORD wr = WaitForMultipleObjects(s.event_driven ? 2u : 1u, waits, FALSE, LW_WAIT_MS);
        if (wr == WAIT_OBJECT_0 || wr == WAIT_FAILED) break;

        bool got_any = false;
        if (!hx_wa_drain_capture(&s, &t->ring, t->mono_tmp, LW_SCRATCH_FRAMES, NULL, &got_any)) {
            hx_wa_close_stream(&s);
            continue;
        }
        uint64_t now = lw_qpc_now();
        if (got_any) {
            last_qpc = now;
        } else if (now > last_qpc) {
            // WASAPI loopback emits zero packets while idle; pad silence past a jitter gate.
            uint64_t elapsed_ms = ((now - last_qpc) * 1000ULL) / qpc_freq;
            if (elapsed_ms >= LW_SILENCE_GATE_MS) {
                uint64_t emit_ms = elapsed_ms - LW_SILENCE_KEEP_MS;
                if (emit_ms > LW_SILENCE_MAX_MS) emit_ms = LW_SILENCE_MAX_MS;
                uint32_t frames = (uint32_t)((emit_ms * (uint64_t)t->sample_rate) / 1000ULL);
                if (frames > 0) {
                    hx_wa_push_zeros(&t->ring, t->mono_tmp, LW_SCRATCH_FRAMES, frames);
                    last_qpc += ((uint64_t)frames * qpc_freq) / (uint64_t)t->sample_rate;
                    if (elapsed_ms > LW_SILENCE_MAX_MS + LW_SILENCE_KEEP_MS) {
                        last_qpc = now - (LW_SILENCE_KEEP_MS * qpc_freq) / 1000ULL;
                    }
                }
            }
        }
    }

    hx_wa_close_stream(&s);
    if (mmcss) (void)AvRevertMmThreadCharacteristics(mmcss);
    if (uninit) CoUninitialize();
    lw_tap_release(t);
    return 0;
}

// ---- Active microphone apps (async 800 ms cache, WebView2 parent attribution) ----

typedef struct LwProcEntry {
    DWORD   pid;
    DWORD   ppid;
    wchar_t exe[MAX_PATH];
} LwProcEntry;

static bool lw_is_parent_stop_exe(const wchar_t *exe) {
    static const wchar_t *const kStops[] = {
        L"explorer.exe", L"svchost.exe", L"services.exe", L"wininit.exe",
        L"winlogon.exe", L"csrss.exe", L"smss.exe", L"lsass.exe",
        L"sihost.exe", L"runtimebroker.exe", L"System",
    };
    for (size_t i = 0; i < sizeof(kStops) / sizeof(kStops[0]); i++) {
        if (_wcsicmp(exe, kStops[i]) == 0) return true;
    }
    return false;
}

static bool lw_is_own_recorder_stem(const char *stem) {
    return !strcmp(stem, "hex") || !strcmp(stem, "blood-hex") || !strcmp(stem, "blood_hex") ||
           !strncmp(stem, "blood-hex-", 10) || !strncmp(stem, "blood_hex_", 10);
}

static const char *lw_map_stem_to_bundle(const char *stem, const char **out_label) {
    static const struct { const char *s; const char *b; const char *l; } kMap[] = {
        { "zoom",            "us.zoom.xos",                       "Zoom" },
        { "ms-teams",        "com.microsoft.teams2",              "Microsoft Teams" },
        { "teams",           "com.microsoft.teams2",              "Microsoft Teams" },
        { "slack",           "com.tinyspeck.slackmacgap",         "Slack" },
        { "discord",         "com.hnc.Discord",                   "Discord" },
        { "discordcanary",   "com.hnc.Discord",                   "Discord" },
        { "discordptb",      "com.hnc.Discord",                   "Discord" },
        { "vesktop",         "com.hnc.Discord",                   "Discord" },
        { "webex",           "com.webex.meetingmanager",          "Webex" },
        { "ciscocollabhost", "com.webex.meetingmanager",          "Webex" },
        { "webexhost",       "com.webex.meetingmanager",          "Webex" },
        { "tuple",           "app.tuple.app",                     "Tuple" },
        { "whatsapp",        "net.whatsapp.WhatsApp",             "WhatsApp" },
        { "gather",          "com.gather.GatherV2",               "Gather" },
        { "signal",          "org.whispersystems.signal-desktop", "Signal" },
        { "telegram",        "ru.keepcoder.Telegram",             "Telegram" },
        { "wemeetapp",       "com.tencent.meeting",               "Tencent Meeting" },
        { "voovmeeting",     "com.tencent.meeting",               "Tencent Meeting" },
        { "lark",            "com.larksuite.larkApp",             "Lark" },
        { "feishu",          "com.larksuite.larkApp",             "Lark" },
        { "roam",            "inc.wonder.roam",                   "Roam" },
        { "chrome",          "com.google.Chrome",                 "Chrome" },
        { "msedge",          "com.microsoft.edgemac",             "Edge" },
        { "brave",           "com.brave.Browser",                 "Brave" },
        { "firefox",         "org.mozilla.firefox",               "Firefox" },
        { "arc",             "company.thebrowser.Browser",        "Arc" },
    };
    for (size_t i = 0; i < sizeof(kMap) / sizeof(kMap[0]); i++) {
        if (strcmp(stem, kMap[i].s) == 0) {
            if (out_label) *out_label = kMap[i].l;
            return kMap[i].b;
        }
    }
    if (out_label) *out_label = NULL;
    return NULL;
}

static bool lw_proc_created_at(DWORD pid, uint64_t *out_ft) {
    HANDLE hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!hp) return false;
    FILETIME cr, ex, kr, us;
    BOOL ok = GetProcessTimes(hp, &cr, &ex, &kr, &us);
    CloseHandle(hp);
    if (!ok) return false;
    *out_ft = ((uint64_t)cr.dwHighDateTime << 32) | (uint64_t)cr.dwLowDateTime;
    return true;
}

static const LwProcEntry *lw_find_proc(const LwProcEntry *list, size_t n, DWORD pid) {
    for (size_t i = 0; i < n; i++) if (list[i].pid == pid) return &list[i];
    return NULL;
}

static const LwProcEntry *lw_attribute_proc(const LwProcEntry *list, size_t n, DWORD pid, bool check_times) {
    const LwProcEntry *cur = lw_find_proc(list, n, pid);
    if (!cur) return NULL;
    for (uint32_t hop = 0; hop < LW_MAX_PARENT_HOPS; hop++) {
        if (cur->ppid == 0 || cur->ppid == 4u || cur->ppid == cur->pid) break;
        const LwProcEntry *par = lw_find_proc(list, n, cur->ppid);
        if (!par || lw_is_parent_stop_exe(par->exe)) break;
        if (_wcsicmp(cur->exe, L"msedgewebview2.exe") != 0 && _wcsicmp(cur->exe, par->exe) != 0) break;
        if (check_times) {
            uint64_t c_ft = 0, p_ft = 0;
            if (lw_proc_created_at(cur->pid, &c_ft) && lw_proc_created_at(par->pid, &p_ft) && p_ft > c_ft) break;
        }
        cur = par;
    }
    return cur;
}

static void lw_exe_to_lower_stem(const char *exe, char *exe_low, char *stem_low, size_t cap) {
    size_t i = 0;
    for (; exe[i] && i + 1u < cap; i++) {
        unsigned char c = (unsigned char)exe[i];
        exe_low[i] = (char)((c >= 'A' && c <= 'Z') ? (c + ('a' - 'A')) : c);
    }
    exe_low[i] = '\0';
    memcpy(stem_low, exe_low, i + 1u);
    if (i > 4u && strcmp(stem_low + i - 4u, ".exe") == 0) stem_low[i - 4u] = '\0';
}

static uint64_t lw_scan_active_mic_apps(uint8_t *out, uint64_t cap) {
    DWORD self_pid = GetCurrentProcessId();
    DWORD pids[LW_MAX_ACTIVE_PIDS];
    size_t n_pids = hx_wa_collect_active_pids(eCapture, false, pids, LW_MAX_ACTIVE_PIDS, self_pid);
    if (n_pids == 0) return 0u;

    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snap == INVALID_HANDLE_VALUE) return 0u;
    size_t p_cap = 256u, p_len = 0u;
    LwProcEntry *procs = (LwProcEntry *)malloc(p_cap * sizeof(*procs));
    PROCESSENTRY32W pe;
    pe.dwSize = sizeof(pe);
    if (procs && Process32FirstW(snap, &pe)) {
        do {
            if (p_len == p_cap) {
                if (p_cap >= 16384u) break;
                LwProcEntry *np = (LwProcEntry *)realloc(procs, p_cap * 2u * sizeof(*procs));
                if (!np) break;
                procs = np;
                p_cap *= 2u;
            }
            procs[p_len].pid = pe.th32ProcessID;
            procs[p_len].ppid = pe.th32ParentProcessID;
            wcsncpy(procs[p_len].exe, pe.szExeFile, MAX_PATH - 1u);
            procs[p_len].exe[MAX_PATH - 1u] = L'\0';
            p_len++;
        } while (Process32NextW(snap, &pe));
    }
    CloseHandle(snap);
    if (!procs) return 0u;

    DWORD emitted[LW_MAX_ACTIVE_PIDS];
    size_t n_emitted = 0;
    uint64_t pos = 0;
    for (size_t i = 0; i < n_pids; i++) {
        const LwProcEntry *e = lw_attribute_proc(procs, p_len, pids[i], true);
        if (!e || e->pid == 0 || e->pid == 4u || e->pid == self_pid || e->pid > 0x7FFFFFFFu) continue;
        if (hx_wa_has_pid(emitted, n_emitted, e->pid)) continue;
        char *exe8 = hx_wide_to_utf8(e->exe);
        if (!exe8) continue;
        char exe_low[256], stem_low[256];
        lw_exe_to_lower_stem(exe8, exe_low, stem_low, sizeof(exe_low));
        free(exe8);
        if (!stem_low[0] || lw_is_own_recorder_stem(stem_low)) continue;
        const char *label = NULL;
        const char *bundle = lw_map_stem_to_bundle(stem_low, &label);
        if (!bundle) bundle = exe_low;
        if (!label) label = stem_low;
        pos = hex_format_mic_app_row(
            out, pos, cap, (int32_t)e->pid, bundle, (uint64_t)strlen(bundle), label, (uint64_t)strlen(label));
        emitted[n_emitted++] = e->pid;
    }
    free(procs);
    return pos;
}

static SRWLOCK  g_lw_apps_mu = SRWLOCK_INIT;
static uint8_t  g_lw_apps_buf[4096];
static uint64_t g_lw_apps_len = 0, g_lw_apps_req_ms = 0;
static bool     g_lw_apps_busy = false, g_lw_apps_quit = false;
static HANDLE   g_lw_apps_ev = NULL, g_lw_apps_thread = NULL;

static DWORD WINAPI lw_apps_worker(LPVOID arg) {
    HANDLE ev = (HANDLE)arg;
    bool uninit = false;
    bool com_ok = hx_wa_com_enter(&uninit);
    while (WaitForSingleObject(ev, INFINITE) == WAIT_OBJECT_0) {
        AcquireSRWLockExclusive(&g_lw_apps_mu);
        bool quit = g_lw_apps_quit, busy = g_lw_apps_busy;
        ReleaseSRWLockExclusive(&g_lw_apps_mu);
        if (quit) break;
        if (!busy) continue;
        uint8_t tmp[sizeof(g_lw_apps_buf)];
        uint64_t len = com_ok ? lw_scan_active_mic_apps(tmp, sizeof(tmp)) : 0u;
        AcquireSRWLockExclusive(&g_lw_apps_mu);
        if (len > sizeof(g_lw_apps_buf)) len = sizeof(g_lw_apps_buf);
        if (len > 0) memcpy(g_lw_apps_buf, tmp, (size_t)len);
        g_lw_apps_len = len;
        g_lw_apps_req_ms = GetTickCount64();
        g_lw_apps_busy = false;
        ReleaseSRWLockExclusive(&g_lw_apps_mu);
    }
    if (uninit) CoUninitialize();
    return 0;
}

static void lw_apps_atexit(void) {
    AcquireSRWLockExclusive(&g_lw_apps_mu);
    g_lw_apps_quit = true;
    HANDLE ev = g_lw_apps_ev, th = g_lw_apps_thread;
    g_lw_apps_ev = NULL;
    g_lw_apps_thread = NULL;
    ReleaseSRWLockExclusive(&g_lw_apps_mu);
    hx_wa_join_worker(ev, th, 500u);
}

// ---- Public hex_mac_* exports (7) ----

uint64_t hex_mac_sys_audio_auth(void) {
    return 2u; // Granted: Windows requires no OS permission for WASAPI loopback.
}

uint64_t hex_mac_sys_audio_open(void) {
    LwTap *t = (LwTap *)calloc(1, sizeof(*t));
    if (!t) return 0u;
    atomic_init(&t->refs, 2);
    t->ready_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    t->stop_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!t->ready_ev || !t->stop_ev || !hx_ring_init(&t->ring, LW_RING_CAP) ||
        !(t->thread = CreateThread(NULL, 0, lw_tap_proc, t, 0, NULL))) {
        atomic_store_explicit(&t->refs, 1, memory_order_relaxed);
        lw_tap_release(t);
        return 0u;
    }
    DWORD wr = WaitForSingleObject(t->ready_ev, LW_OPEN_TIMEOUT_MS);
    if (wr == WAIT_OBJECT_0 && atomic_load_explicit(&t->open_ok, memory_order_acquire)) {
        return (uint64_t)(uintptr_t)t;
    }
    atomic_store_explicit(&t->stop, true, memory_order_release);
    SetEvent(t->stop_ev);
    if (wr == WAIT_OBJECT_0) (void)WaitForSingleObject(t->thread, LW_CLOSE_TIMEOUT_MS);
    CloseHandle(t->thread);
    t->thread = NULL;
    lw_tap_release(t);
    return 0u;
}

uint64_t hex_mac_sys_audio_sample_rate(uint64_t handle) {
    LwTap *t = (LwTap *)(uintptr_t)handle;
    return t ? (uint64_t)t->sample_rate : 0u;
}

uint64_t hex_mac_sys_audio_drain(uint64_t handle, float *out, uint64_t out_cap) {
    LwTap *t = (LwTap *)(uintptr_t)handle;
    return (t && out && out_cap > 0) ? hx_ring_drain(&t->ring, out, out_cap) : 0u;
}

uint64_t hex_mac_sys_audio_dropped(uint64_t handle) {
    LwTap *t = (LwTap *)(uintptr_t)handle;
    return t ? atomic_load_explicit(&t->ring.dropped, memory_order_relaxed) : 0u;
}

uint64_t hex_mac_sys_audio_close(uint64_t handle) {
    LwTap *t = (LwTap *)(uintptr_t)handle;
    if (!t) return 0u;
    atomic_store_explicit(&t->stop, true, memory_order_release);
    if (t->stop_ev) SetEvent(t->stop_ev);
    if (t->thread) {
        (void)WaitForSingleObject(t->thread, LW_CLOSE_TIMEOUT_MS);
        CloseHandle(t->thread);
        t->thread = NULL;
    }
    lw_tap_release(t);
    return 1u;
}

uint64_t hex_mac_active_mic_apps(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0u;
    uint64_t now = GetTickCount64();
    AcquireSRWLockExclusive(&g_lw_apps_mu);
    uint64_t n = g_lw_apps_len;
    if (n > out_cap) {
        n = out_cap;
        while (n > 0 && g_lw_apps_buf[n - 1u] != (uint8_t)'\n') n--;
    }
    if (n > 0) memcpy(out, g_lw_apps_buf, (size_t)n);
    if (!g_lw_apps_quit && !g_lw_apps_busy &&
        (g_lw_apps_req_ms == 0 || (now >= g_lw_apps_req_ms && now - g_lw_apps_req_ms >= LW_MIC_APPS_TTL_MS))) {
        if (!g_lw_apps_thread) {
            (void)hx_wa_spawn_worker(lw_apps_worker, false, lw_apps_atexit, &g_lw_apps_ev, &g_lw_apps_thread);
        }
        if (g_lw_apps_ev) {
            g_lw_apps_busy = true;
            g_lw_apps_req_ms = now;
            SetEvent(g_lw_apps_ev);
        }
    }
    ReleaseSRWLockExclusive(&g_lw_apps_mu);
    return n;
}
