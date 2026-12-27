// Standalone SILENT C11 unit & linkage test for Windows WASAPI host audio shims.
// NEVER plays audible audio, modifies system volume/mute, or sends media keys.
// Build 1 (linkage + public ABI + common helpers):
//   clang ... test_audio_win.c audio_win.obj playback_win.obj loopback_win.obj <libs>
// Build 2 (adds white-box tests for static helpers & sticky route_dirty):
//   clang ... -DHEX_TEST_WHITEBOX test_audio_win.c <libs>
#include "audio_win_common.h"
#include "meeting_mac_fmt.h"
#include <assert.h>
#include <stdio.h>

#ifndef HEX_TEST_WITH_RUNTIME_WIN
static _Atomic uint64_t g_test_wakes = 0;
// Minimal win_util.h / runtime_win.c stubs for standalone compilation.
void hex_mac_wake_ui(void) {
    atomic_fetch_add_explicit(&g_test_wakes, 1u, memory_order_relaxed);
}

wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) {
        wchar_t *z = (wchar_t *)calloc(1, sizeof(wchar_t));
        return z;
    }
    if (!src || len > 0x7FFFFFFFu || memchr(src, 0, (size_t)len) != NULL) return NULL;
    int need = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (need <= 0) return NULL;
    wchar_t *out = (wchar_t *)malloc(((size_t)need + 1u) * sizeof(wchar_t));
    if (!out) return NULL;
    int got = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, out, need);
    if (got != need) { free(out); return NULL; }
    out[need] = L'\0';
    return out;
}

char *hx_wide_to_utf8(const wchar_t *src) {
    if (!src) return NULL;
    if (!src[0]) return (char *)calloc(1, 1);
    int need = WideCharToMultiByte(CP_UTF8, 0, src, -1, NULL, 0, NULL, NULL);
    if (need <= 0) return NULL;
    char *out = (char *)malloc((size_t)need);
    if (!out) return NULL;
    if (WideCharToMultiByte(CP_UTF8, 0, src, -1, out, need, NULL, NULL) != need) {
        free(out);
        return NULL;
    }
    return out;
}

bool hx_ring_init(HxFloatRing *ring, uint64_t cap_pow2) {
    if (!ring || cap_pow2 == 0 || (cap_pow2 & (cap_pow2 - 1u)) != 0) return false;
    memset(ring, 0, sizeof(*ring));
    ring->buf = (float *)calloc((size_t)cap_pow2, sizeof(float));
    if (!ring->buf) return false;
    ring->cap = cap_pow2;
    return true;
}

void hx_ring_free(HxFloatRing *ring) {
    if (!ring) return;
    free(ring->buf);
    ring->buf = NULL;
    ring->cap = 0;
}

void hx_ring_reset(HxFloatRing *ring) {
    if (!ring) return;
    atomic_store_explicit(&ring->w, 0u, memory_order_release);
    atomic_store_explicit(&ring->r, 0u, memory_order_release);
    atomic_store_explicit(&ring->dropped, 0u, memory_order_release);
}

void hx_ring_push(HxFloatRing *ring, const float *samples, uint64_t count) {
    if (!ring || !ring->buf || !samples || count == 0) return;
    uint64_t w = atomic_load_explicit(&ring->w, memory_order_relaxed);
    uint64_t r = atomic_load_explicit(&ring->r, memory_order_acquire);
    uint64_t used = w - r;
    uint64_t space = used < ring->cap ? (ring->cap - used) : 0u;
    uint64_t n = count < space ? count : space;
    if (count > n) atomic_fetch_add_explicit(&ring->dropped, count - n, memory_order_relaxed);
    if (n == 0) return;
    uint64_t mask = ring->cap - 1u;
    uint64_t idx = w & mask;
    uint64_t first = ring->cap - idx;
    if (first > n) first = n;
    memcpy(ring->buf + idx, samples, (size_t)first * sizeof(float));
    if (n > first) memcpy(ring->buf, samples + first, (size_t)(n - first) * sizeof(float));
    atomic_store_explicit(&ring->w, w + n, memory_order_release);
}

uint64_t hx_ring_drain(HxFloatRing *ring, float *out, uint64_t out_cap) {
    if (!ring || !ring->buf || !out || out_cap == 0) return 0u;
    uint64_t r = atomic_load_explicit(&ring->r, memory_order_relaxed);
    uint64_t w = atomic_load_explicit(&ring->w, memory_order_acquire);
    uint64_t avail = w - r;
    uint64_t n = avail < out_cap ? avail : out_cap;
    if (n == 0) return 0u;
    uint64_t mask = ring->cap - 1u;
    uint64_t idx = r & mask;
    uint64_t first = ring->cap - idx;
    if (first > n) first = n;
    memcpy(out, ring->buf + idx, (size_t)first * sizeof(float));
    if (n > first) memcpy(out + first, ring->buf, (size_t)(n - first) * sizeof(float));
    atomic_store_explicit(&ring->r, r + n, memory_order_release);
    return n;
}

uint64_t hx_ring_avail(const HxFloatRing *ring) {
    if (!ring || !ring->buf) return 0u;
    uint64_t r = atomic_load_explicit(&ring->r, memory_order_acquire);
    uint64_t w = atomic_load_explicit(&ring->w, memory_order_acquire);
    return w - r;
}
#endif

#ifdef HEX_TEST_WHITEBOX
#include "../audio_win.c"
#include "../playback_win.c"
#include "../loopback_win.c"
#endif

static bool near_f(float a, float b, float eps) {
    return isfinite(a) && fabsf(a - b) <= eps;
}

static void test_ring(void) {
    HxFloatRing r;
    assert(!hx_ring_init(&r, 3u));
    assert(hx_ring_init(&r, 8u));
    float in1[6] = { 1, 2, 3, 4, 5, 6 };
    float out[8] = { 0 };
    hx_ring_push(&r, in1, 6u);
    assert(hx_ring_avail(&r) == 6u);
    assert(hx_ring_drain(&r, out, 4u) == 4u);
    assert(out[0] == 1 && out[3] == 4);
    // Wrap around and overflow by 2.
    float in2[8] = { 7, 8, 9, 10, 11, 12, 13, 14 };
    hx_ring_push(&r, in2, 8u);
    assert(atomic_load(&r.dropped) == 2u);
    assert(hx_ring_drain(&r, out, 8u) == 8u);
    for (int i = 0; i < 8; i++) assert(out[i] == (float)(5 + i));
    assert(hx_ring_drain(&r, out, 8u) == 0u);
    hx_ring_reset(&r);
    assert(atomic_load(&r.dropped) == 0u);
    hx_ring_free(&r);
}

static void test_format_and_decode(void) {
    HxWaFormat fmt;
    assert(!hx_wa_parse_format(NULL, &fmt));

    WAVEFORMATEX wfx = {
        .wFormatTag = WAVE_FORMAT_IEEE_FLOAT, .nChannels = 2, .nSamplesPerSec = 48000,
        .nAvgBytesPerSec = 384000, .nBlockAlign = 8, .wBitsPerSample = 32, .cbSize = 0,
    };
    assert(hx_wa_parse_format(&wfx, &fmt));
    assert(fmt.kind == HX_WA_FMT_F32 && fmt.sample_rate == 48000u && fmt.channels == 2u);

    // Reject bad bounds.
    WAVEFORMATEX bad = wfx;
    bad.nChannels = 0; assert(!hx_wa_parse_format(&bad, &fmt));
    bad = wfx; bad.nChannels = 33; assert(!hx_wa_parse_format(&bad, &fmt));
    bad = wfx; bad.nSamplesPerSec = 4000; assert(!hx_wa_parse_format(&bad, &fmt));
    bad = wfx; bad.nBlockAlign = 4; assert(!hx_wa_parse_format(&bad, &fmt));
    bad = wfx; bad.wBitsPerSample = 24; assert(!hx_wa_parse_format(&bad, &fmt));

    // WAVE_FORMAT_EXTENSIBLE (float, PCM, short cbSize, unknown SubFormat).
    WAVEFORMATEXTENSIBLE ext;
    memset(&ext, 0, sizeof(ext));
    ext.Format = wfx;
    ext.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE;
    ext.Format.cbSize = 21;
    ext.SubFormat = kHxSubtypeFloat;
    assert(!hx_wa_parse_format(&ext.Format, &fmt));
    ext.Format.cbSize = 22;
    assert(hx_wa_parse_format(&ext.Format, &fmt) && fmt.kind == HX_WA_FMT_F32);
    ext.SubFormat = kHxIidIUnknown;
    assert(!hx_wa_parse_format(&ext.Format, &fmt));
    ext.SubFormat = kHxSubtypePcm;
    ext.Format.wBitsPerSample = 24;
    ext.Format.nBlockAlign = 6;
    assert(hx_wa_parse_format(&ext.Format, &fmt) && fmt.kind == HX_WA_FMT_I24);

    // f32 stereo downmix + NaN/Inf scrubbing + unaligned read.
    float f32_in[6] = { 0.5f, -0.25f, NAN, 0.8f, INFINITY, -INFINITY };
    uint8_t unaligned[sizeof(f32_in) + 1];
    memcpy(unaligned + 1, f32_in, sizeof(f32_in));
    HxWaFormat ff32 = { HX_WA_FMT_F32, 48000u, 2u, 8u, 4u };
    float out[4] = { 0 };
    hx_wa_decode_mono(unaligned + 1, 3u, &ff32, out);
    assert(near_f(out[0], 0.125f, 1e-6f));
    assert(near_f(out[1], 0.4f, 1e-6f));
    assert(out[2] == 0.0f);

    // f64 mono including float-overflow double.
    double f64_in[3] = { -0.5, 1e300, (double)NAN };
    HxWaFormat ff64 = { HX_WA_FMT_F64, 48000u, 1u, 8u, 8u };
    hx_wa_decode_mono((const uint8_t *)f64_in, 3u, &ff64, out);
    assert(near_f(out[0], -0.5f, 1e-6f) && out[1] == 0.0f && out[2] == 0.0f);

    // i16 stereo (including 44.1 kHz).
    int16_t i16_in[4] = { -32768, 0, 16384, 16384 };
    HxWaFormat fi16 = { HX_WA_FMT_I16, 44100u, 2u, 4u, 2u };
    hx_wa_decode_mono((const uint8_t *)i16_in, 2u, &fi16, out);
    assert(near_f(out[0], -0.5f, 1e-6f) && near_f(out[1], 0.5f, 1e-6f));

    // Packed i24 mono: -1.0 (0x800000), 0.0, +0.5 (0x400000).
    uint8_t i24_in[9] = { 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40 };
    HxWaFormat fi24 = { HX_WA_FMT_I24, 48000u, 1u, 3u, 3u };
    hx_wa_decode_mono(i24_in, 3u, &fi24, out);
    assert(near_f(out[0], -1.0f, 1e-6f) && out[1] == 0.0f && near_f(out[2], 0.5f, 1e-6f));

    // i32 4-channel (also covers 24-in-32 MSB-aligned).
    int32_t i32_in[4] = { (int32_t)0x80000000u, 0x40000000, 0x40000000, 0 };
    HxWaFormat fi32 = { HX_WA_FMT_I32, 96000u, 4u, 16u, 4u };
    hx_wa_decode_mono((const uint8_t *)i32_in, 1u, &fi32, out);
    assert(near_f(out[0], 0.0f, 1e-6f));
}

// Mock IAudioCaptureClient to exercise SILENT, DATA_DISCONTINUITY, chunking, and INVALIDATED.
typedef struct MockCap {
    IAudioCaptureClient iface;
    int                 step;
    float               pkt[10];
    bool                fail_invalidated;
    uint32_t            released_total;
} MockCap;

static HRESULT STDMETHODCALLTYPE mc_qi(IAudioCaptureClient *s, REFIID r, void **p) { (void)s; (void)r; (void)p; return E_NOINTERFACE; }
static ULONG   STDMETHODCALLTYPE mc_ar(IAudioCaptureClient *s) { (void)s; return 1; }
static ULONG   STDMETHODCALLTYPE mc_rl(IAudioCaptureClient *s) { (void)s; return 1; }
static HRESULT STDMETHODCALLTYPE mc_next(IAudioCaptureClient *s, UINT32 *n) {
    MockCap *m = (MockCap *)s;
    if (m->fail_invalidated) return AUDCLNT_E_DEVICE_INVALIDATED;
    if (m->step == 0) { *n = 10u; return S_OK; }
    if (m->step == 1) { *n = 6u; return S_OK; }
    *n = 0u;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE mc_get(IAudioCaptureClient *s, BYTE **d, UINT32 *f, DWORD *fl, UINT64 *dp, UINT64 *qp) {
    (void)dp;
    MockCap *m = (MockCap *)s;
    if (qp) *qp = 1234u;
    if (m->step == 0) {
        *d = (BYTE *)m->pkt; *f = 10u; *fl = AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY;
        return S_OK;
    }
    *d = (BYTE *)m->pkt; *f = 6u; *fl = AUDCLNT_BUFFERFLAGS_SILENT;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE mc_rel(IAudioCaptureClient *s, UINT32 f) {
    MockCap *m = (MockCap *)s;
    m->released_total += f;
    m->step++;
    return S_OK;
}

static void test_mock_capture_drain_and_agile(void) {
    static IAudioCaptureClientVtbl vtbl = { mc_qi, mc_ar, mc_rl, mc_get, mc_rel, mc_next };
    MockCap mc;
    memset(&mc, 0, sizeof(mc));
    mc.iface.lpVtbl = &vtbl;
    for (int i = 0; i < 10; i++) mc.pkt[i] = 0.25f;
    mc.pkt[5] = NAN;

    HxWaStream st;
    memset(&st, 0, sizeof(st));
    st.capture = &mc.iface;
    st.fmt = (HxWaFormat){ HX_WA_FMT_F32, 16000u, 1u, 4u, 4u };

    HxFloatRing ring;
    assert(hx_ring_init(&ring, 32u));
    float scratch[4]; // Smaller than packet size (10) to exercise chunking.
    _Atomic uint64_t discont = 0;
    bool got = false;
    assert(hx_wa_drain_capture(&st, &ring, scratch, 4u, &discont, &got));
    assert(got && atomic_load(&discont) == 1u && mc.released_total == 16u);
    float out[16] = { 0 };
    assert(hx_ring_drain(&ring, out, 16u) == 16u);
    for (int i = 0; i < 10; i++) assert(out[i] == (i == 5 ? 0.0f : 0.25f));
    for (int i = 10; i < 16; i++) assert(out[i] == 0.0f);

    mc.fail_invalidated = true;
    assert(!hx_wa_drain_capture(&st, &ring, scratch, 4u, &discont, &got));
    hx_ring_free(&ring);

    // Agile completion handler QI & refcount.
    static IActivateAudioInterfaceCompletionHandlerVtbl av = {
        hx_wa_act_qi, hx_wa_act_addref, hx_wa_act_release, hx_wa_act_done,
    };
    HxWaActHandler *h = (HxWaActHandler *)calloc(1, sizeof(*h));
    assert(h);
    h->iface.lpVtbl = &av;
    atomic_init(&h->refs, 1);
    h->done_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    assert(h->done_ev);
    void *p = NULL;
    assert(hx_wa_act_qi(&h->iface, &kHxIidIAgileObject, NULL) == E_POINTER);
    assert(hx_wa_act_qi(&h->iface, &kHxIidIAgileObject, &p) == S_OK && p == h);
    assert(hx_wa_act_release(&h->iface) == 1u);
    assert(hx_wa_act_qi(&h->iface, &kHxIidIAudioClient, &p) == E_NOINTERFACE && p == NULL);
    assert(hx_wa_act_done(&h->iface, NULL) == S_OK);
    assert(WaitForSingleObject(h->done_ev, 0) == WAIT_OBJECT_0);
    assert(hx_wa_act_release(&h->iface) == 0u);
}

static void test_public_abi_and_bounds(void) {
    // Force linkage of all 33 exports without calling side-effecting ones.
    const void *syms[33] = {
        (const void *)hex_mac_mic_auth_status, (const void *)hex_mac_mic_request_auth,
        (const void *)hex_mac_audio_open, (const void *)hex_mac_audio_open_device,
        (const void *)hex_mac_audio_list_inputs, (const void *)hex_mac_audio_close,
        (const void *)hex_mac_audio_sample_rate, (const void *)hex_mac_audio_channels,
        (const void *)hex_mac_audio_drain, (const void *)hex_mac_audio_dropped,
        (const void *)hex_mac_audio_route_dirty, (const void *)hex_mac_audio_route_gen,
        (const void *)hex_mac_play_pcm_f32, (const void *)hex_mac_play_stop,
        (const void *)hex_mac_play_is_active, (const void *)hex_mac_play_cursor_frames,
        (const void *)hex_mac_output_get_volume, (const void *)hex_mac_output_set_volume,
        (const void *)hex_mac_output_ramp_volume, (const void *)hex_mac_output_get_muted,
        (const void *)hex_mac_muffle_start, (const void *)hex_mac_muffle_stop,
        (const void *)hex_mac_muffle_teardown, (const void *)hex_mac_output_set_muted,
        (const void *)hex_mac_output_is_running_somewhere, (const void *)hex_mac_media_send_play_pause,
        (const void *)hex_mac_sys_audio_auth, (const void *)hex_mac_sys_audio_open,
        (const void *)hex_mac_sys_audio_sample_rate, (const void *)hex_mac_sys_audio_drain,
        (const void *)hex_mac_sys_audio_dropped, (const void *)hex_mac_sys_audio_close,
        (const void *)hex_mac_active_mic_apps,
    };
    for (size_t i = 0; i < 33u; i++) assert(syms[i] != NULL);

    uint64_t auth = hex_mac_mic_auth_status();
    assert(auth == 2u || auth == 3u);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    uint64_t w0 = atomic_load(&g_test_wakes);
#endif
    assert(hex_mac_mic_request_auth() == 1u);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    assert(atomic_load(&g_test_wakes) >= w0 + 1u);
#endif

    // Null / zero / invalid audio capture bounds.
    float tmp[16] = { 0 };
    assert(hex_mac_audio_close(0u) == 0u);
    assert(hex_mac_audio_sample_rate(0u) == 0u);
    assert(hex_mac_audio_channels(0u) == 0u);
    assert(hex_mac_audio_drain(0u, tmp, 16u) == 0u);
    assert(hex_mac_audio_drain(0u, NULL, 0u) == 0u);
    assert(hex_mac_audio_dropped(0u) == 0u);
    assert(hex_mac_audio_route_dirty(0u) == 0u);
    assert(hex_mac_audio_route_gen() >= 1u);
    assert(hex_mac_audio_open_device(NULL, 4u) == 0u);
    const uint8_t nul_uid[4] = { 'a', 0, 'b', 'c' };
    const uint8_t bad_utf8[2] = { 0xFF, 0xFE };
    const uint8_t missing_uid[] = "{0.0.1.00000000}.{00000000-0000-0000-0000-000000000000}";
    assert(hex_mac_audio_open_device(nul_uid, sizeof(nul_uid)) == 0u);
    assert(hex_mac_audio_open_device(bad_utf8, sizeof(bad_utf8)) == 0u);
    assert(hex_mac_audio_open_device(missing_uid, 2048u) == 0u);
    assert(hex_mac_audio_open_device(missing_uid, sizeof(missing_uid) - 1u) == 0u);

    // Device enumeration TSV schema: uid\tname\tis_def\tis_bt\tis_bi\n
    uint8_t tsv[8192];
    assert(hex_mac_audio_list_inputs(NULL, sizeof(tsv)) == 0u);
    assert(hex_mac_audio_list_inputs(tsv, 0u) == 0u);
    assert(hex_mac_audio_list_inputs(tsv, 3u) == 0u);
    uint64_t tn = hex_mac_audio_list_inputs(tsv, sizeof(tsv));
    assert(tn <= sizeof(tsv));
    unsigned rows = 0, defs = 0;
    if (tn > 0) {
        assert(tsv[tn - 1u] == '\n');
        uint64_t start = 0;
        for (uint64_t i = 0; i < tn; i++) {
            if (tsv[i] != '\n') continue;
            uint64_t tabs[5];
            unsigned nt = 0;
            for (uint64_t k = start; k < i; k++) {
                assert(tsv[k] == '\t' || (tsv[k] >= 0x20u && tsv[k] != 0x7Fu));
                if (tsv[k] == '\t' && nt < 5u) tabs[nt++] = k;
            }
            assert(nt == 4u);
            assert(tabs[0] > start && tabs[1] > tabs[0] + 1u);
            assert(tabs[2] == tabs[1] + 2u && tabs[3] == tabs[2] + 2u && i == tabs[3] + 2u);
            for (int f = 1; f <= 3; f++) {
                uint8_t c = tsv[tabs[f] + 1u];
                assert(c == '0' || c == '1');
            }
            if (tsv[tabs[1] + 1u] == '1') defs++;
            rows++;
            start = i + 1u;
        }
        assert(defs <= 1u);
    }

    // Playback invalid-arg bounds (never emits audio).
    assert(hex_mac_play_pcm_f32(NULL, 16u, 48000u) == 0u);
    assert(hex_mac_play_pcm_f32(tmp, 0u, 48000u) == 0u);
    assert(hex_mac_play_pcm_f32(tmp, 16u * 1024u * 1024u + 1u, 48000u) == 0u);
    assert(hex_mac_play_pcm_f32(tmp, 16u, 7999u) == 0u);
    assert(hex_mac_play_pcm_f32(tmp, 16u, 192001u) == 0u);
    assert(hex_mac_play_is_active() == 0u);
    assert(hex_mac_play_cursor_frames() == 0u);
    assert(hex_mac_play_stop() == 1u);

    // Read-only volume/mute/running + NaN/Inf rejection (never alters system volume).
    float vol = hex_mac_output_get_volume();
    assert(vol == -1.0f || (vol >= 0.0f && vol <= 1.0f));
    int64_t muted = hex_mac_output_get_muted();
    assert(muted == -1 || muted == 0 || muted == 1);
    uint64_t running = hex_mac_output_is_running_somewhere();
    assert(running == 0u || running == 1u);
    assert(hex_mac_output_set_volume(NAN) == 0u);
    assert(hex_mac_output_set_volume(INFINITY) == 0u);
    assert(hex_mac_output_set_volume(-INFINITY) == 0u);
    assert(hex_mac_output_ramp_volume(NAN, 120u) == 0u);
    assert(hex_mac_output_ramp_volume(INFINITY, 120u) == 0u);
    assert(hex_mac_output_ramp_volume(-INFINITY, 120u) == 0u);

    // Muffle stubs return 0 so src/media_guard.blood falls back to .DuckOutput.
    assert(hex_mac_muffle_start() == 0u);
    assert(hex_mac_muffle_stop() == 0u);
    assert(hex_mac_muffle_teardown() == 0u);

    // Loopback auth, bounds, and passive silent open/drain/close.
    assert(hex_mac_sys_audio_auth() == 2u);
    assert((hex_mac_sys_audio_auth() & 3u) == 2u);
    assert(hex_mac_sys_audio_sample_rate(0u) == 0u);
    assert(hex_mac_sys_audio_drain(0u, tmp, 16u) == 0u);
    assert(hex_mac_sys_audio_dropped(0u) == 0u);
    assert(hex_mac_sys_audio_close(0u) == 0u);

    uint64_t lb_sr = 0, lb_drained = 0;
    uint64_t lb = hex_mac_sys_audio_open();
    if (lb != 0u) {
        lb_sr = hex_mac_sys_audio_sample_rate(lb);
        assert(lb_sr >= 8000u && lb_sr <= 384000u);
        assert(hex_mac_sys_audio_drain(lb, NULL, 16u) == 0u);
        assert(hex_mac_sys_audio_drain(lb, tmp, 0u) == 0u);
        float lbuf[4096];
        for (int attempt = 0; attempt < 40 && lb_drained == 0u; attempt++) {
            Sleep(50);
            for (int pass = 0; pass < 8; pass++) {
                uint64_t got = hex_mac_sys_audio_drain(lb, lbuf, 4096u);
                if (got == 0u) break;
                for (uint64_t i = 0; i < got; i++) assert(isfinite(lbuf[i]));
                lb_drained += got;
            }
        }
        assert(lb_drained > 0u); // Real audio or idle silence synthesis.
        assert(hex_mac_sys_audio_close(lb) == 1u);
    }

    // Active mic apps async cache & TSV schema.
    uint8_t apps[4096];
    assert(hex_mac_active_mic_apps(NULL, sizeof(apps)) == 0u);
    assert(hex_mac_active_mic_apps(apps, 0u) == 0u);
    (void)hex_mac_active_mic_apps(apps, sizeof(apps));
    Sleep(150);
    uint64_t an = hex_mac_active_mic_apps(apps, sizeof(apps));
    unsigned app_rows = 0;
    if (an > 0) {
        assert(apps[an - 1u] == '\n');
        DWORD self_pid = GetCurrentProcessId();
        uint64_t start = 0;
        for (uint64_t i = 0; i < an; i++) {
            if (apps[i] != '\n') continue;
            unsigned nt = 0;
            for (uint64_t k = start; k < i; k++) if (apps[k] == '\t') nt++;
            assert(nt == 2u);
            long pid = strtol((const char *)(apps + start), NULL, 10);
            assert(pid > 0 && (DWORD)pid != self_pid);
            app_rows++;
            start = i + 1u;
        }
    }

    // Shared row formatter sanity.
    uint8_t rb[64];
    uint64_t rp = hex_format_mic_app_row(rb, 0, sizeof(rb), 42, "us.zoom.xos", 11, "Zoom\tApp\n", 9);
    assert(rp == strlen("42\tus.zoom.xos\tZoom App \n"));
    assert(memcmp(rb, "42\tus.zoom.xos\tZoom App \n", (size_t)rp) == 0);
    assert(hex_format_mic_app_row(rb, 0, rp - 1u, 42, "us.zoom.xos", 11, "Zoom\tApp\n", 9) == 0u);

    printf("public_abi: ok (auth=%llu inputs=%u defaults=%u vol_ok=%d muted=%lld running=%llu lb_sr=%llu lb_frames=%llu mic_apps=%u)\n",
           (unsigned long long)auth, rows, defs, vol >= 0.0f ? 1 : 0, (long long)muted,
           (unsigned long long)running, (unsigned long long)lb_sr, (unsigned long long)lb_drained, app_rows);
}

#ifdef HEX_TEST_WHITEBOX
// Mock IAudioClient / IAudioRenderClient for silent pw_pump_render stale-cmd_ev tests.
typedef struct MockRen {
    IAudioClient       ac;
    IAudioRenderClient rc;
    UINT32             drain_polls;
    UINT32             written;
    UINT32             total;
    bool               bump_after_first;
    HANDLE             cmd_ev;
    float              scratch[16];
} MockRen;

static HRESULT STDMETHODCALLTYPE mr_pad(IAudioClient *s, UINT32 *pad) {
    MockRen *m = (MockRen *)s;
    if (m->written < m->total) { *pad = 0u; return S_OK; }
    *pad = (m->drain_polls++ < 2u) ? 4u : 0u;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE mr_get(IAudioRenderClient *s, UINT32 n, BYTE **d) {
    MockRen *m = (MockRen *)((uint8_t *)s - offsetof(MockRen, rc));
    assert(n <= 8u);
    *d = (BYTE *)m->scratch;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE mr_rel(IAudioRenderClient *s, UINT32 n, DWORD fl) {
    (void)fl;
    MockRen *m = (MockRen *)((uint8_t *)s - offsetof(MockRen, rc));
    m->written += n;
    if (m->bump_after_first && m->written == n) {
        atomic_fetch_add_explicit(&g_pw_play_gen, 1u, memory_order_acq_rel);
        SetEvent(m->cmd_ev);
    }
    return S_OK;
}

static uint32_t g_mock_ramp_n = 0;
static float    g_mock_ramp_vals[8];
static uint32_t g_mock_ramp_abort_at = 0;
static HANDLE   g_mock_ramp_ev = NULL;

static uint64_t mock_write_vol(float v, uint64_t gen) {
    (void)gen;
    if (g_mock_ramp_n < 8u) g_mock_ramp_vals[g_mock_ramp_n] = v;
    g_mock_ramp_n++;
    if (g_mock_ramp_abort_at != 0u && g_mock_ramp_n == g_mock_ramp_abort_at) {
        atomic_fetch_add_explicit(&g_pw_vol_gen, 1u, memory_order_acq_rel);
        if (g_mock_ramp_ev) SetEvent(g_mock_ramp_ev);
    }
    return 1u;
}

static void test_stale_cmd_ev_regressions(void) {
    static IAudioClientVtbl ac_v = { .GetCurrentPadding = mr_pad };
    static IAudioRenderClientVtbl rc_v = { .GetBuffer = mr_get, .ReleaseBuffer = mr_rel };
    HANDLE cmd_ev = CreateEventW(NULL, FALSE, TRUE, NULL); // Pre-signaled auto-reset!
    assert(cmd_ev);

    // 1. Playback: pre-signaled cmd_ev must NOT abort while g_pw_play_gen == gen.
    float pcm[12] = { 0 };
    MockRen mr = { .ac = { &ac_v }, .rc = { &rc_v }, .total = 12u, .cmd_ev = cmd_ev };
    PwRender r = { .client = &mr.ac, .render = &mr.rc, .sample_rate = 48000u, .channels = 1u, .buf_frames = 4u };
    uint64_t gen = atomic_fetch_add(&g_pw_play_gen, 1u) + 1u, pos = 0;
    assert(pw_pump_render(&r, cmd_ev, pcm, 12u, &pos, gen));
    assert(pos == 12u && mr.written == 12u && mr.drain_polls == 3u);

    // 2. Playback drain: pre-signaled cmd_ev during padding drain also does not abort.
    mr.drain_polls = 0;
    SetEvent(cmd_ev);
    assert(pw_pump_render(&r, cmd_ev, pcm, 12u, &pos, gen));
    assert(mr.drain_polls == 3u);

    // 3. Playback: cmd_ev WITH gen bump aborts before writing remaining frames.
    mr.written = 0; mr.drain_polls = 0; mr.bump_after_first = true; pos = 0;
    gen = atomic_fetch_add(&g_pw_play_gen, 1u) + 1u;
    assert(pw_pump_render(&r, cmd_ev, pcm, 12u, &pos, gen));
    assert(pos == 4u && mr.written == 4u);

    // 4. Ramp (high-res timer AND timer==NULL fallback): pre-signaled cmd_ev does not abort.
    HANDLE timer = CreateWaitableTimerExW(NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    if (!timer) timer = CreateWaitableTimerW(NULL, FALSE, NULL);
    HANDLE timers[2] = { timer, NULL };
    for (int i = 0; i < 2; i++) {
        g_mock_ramp_n = 0; g_mock_ramp_abort_at = 0; g_mock_ramp_ev = cmd_ev;
        uint64_t vg = atomic_fetch_add(&g_pw_vol_gen, 1u) + 1u;
        SetEvent(cmd_ev);
        pw_run_ramp(cmd_ev, timers[i], vg, 1.0f, 0.2f, 4u, 20000ULL, mock_write_vol); // 2 ms/step
        assert(g_mock_ramp_n == 4u && near_f(g_mock_ramp_vals[3], 0.2f, 1e-6f));

        // 5. Ramp: gen bump + cmd_ev aborts immediately after step 1.
        g_mock_ramp_n = 0; g_mock_ramp_abort_at = 1u;
        vg = atomic_fetch_add(&g_pw_vol_gen, 1u) + 1u;
        pw_run_ramp(cmd_ev, timers[i], vg, 1.0f, 0.2f, 4u, 5000000ULL, mock_write_vol);
        assert(g_mock_ramp_n == 1u);

        // 6. pw_ramp_wait_step aborts immediately on pre-signaled cmd_ev when gen already changed.
        vg = atomic_fetch_add(&g_pw_vol_gen, 1u) + 1u;
        atomic_fetch_add(&g_pw_vol_gen, 1u);
        SetEvent(cmd_ev);
        assert(!pw_ramp_wait_step(cmd_ev, timers[i], 5000000ULL, vg));
    }
    if (timer) CloseHandle(timer);
    CloseHandle(cmd_ev);

    // 7. Stale pw_cancel_ramp_for_gen does not clear a newer queued ramp.
    uint64_t old_g = atomic_fetch_add(&g_pw_vol_gen, 1u) + 1u;
    uint64_t new_g = atomic_fetch_add(&g_pw_vol_gen, 1u) + 1u;
    g_pw_ramp_steps = 8u;
    pw_cancel_ramp_for_gen(old_g);
    assert(g_pw_ramp_steps == 8u);
    pw_cancel_ramp_for_gen(new_g);
    assert(g_pw_ramp_steps == 0u);

    // 8. Expired SMTC deadline returns false without waiting.
    PwAsyncWait *sw = pw_wait_new(&g_pw_bh_vtbl, &kPwIidBoolDone);
    assert(sw && !pw_wait_ok(sw, 0u));
    pw_w_rel(sw);
    printf("stale_cmd_ev: ok\n");
}

static void test_whitebox_internals(void) {
    // Bluetooth / HFP / built-in classification.
    int bt = -1, bi = -1;
    aw_classify_input(L"BTHENUM", NULL, Microphone, &bt, &bi); assert(bt == 1 && bi == 0);
    aw_classify_input(L"BTHHFENUM", NULL, Headset, &bt, &bi); assert(bt == 1 && bi == 0);
    aw_classify_input(L"bthleenum", NULL, Microphone, &bt, &bi); assert(bt == 1 && bi == 0);
    aw_classify_input(L"SWD", L"BTHHFENUM\\{guid}\\1", Microphone, &bt, &bi); assert(bt == 1 && bi == 0);
    aw_classify_input(NULL, NULL, Headset, &bt, &bi); assert(bt == 1 && bi == 0);
    aw_classify_input(L"", NULL, Handset, &bt, &bi); assert(bt == 1 && bi == 0);
    aw_classify_input(L"USB", NULL, Headset, &bt, &bi); assert(bt == 0 && bi == 0);
    aw_classify_input(L"HDAUDIO", NULL, Microphone, &bt, &bi); assert(bt == 0 && bi == 1);
    aw_classify_input(L"INTELAUDIO", NULL, Microphone, &bt, &bi); assert(bt == 0 && bi == 1);
    aw_classify_input(L"ROOT", NULL, Microphone, &bt, &bi); assert(bt == 0 && bi == 0);

    // Input TSV formatting & whole-row truncation.
    uint8_t row[64];
    uint64_t rn = aw_append_input_row(row, 0, sizeof(row), "id\t1", "Mic\r\nPro", 1, 0, 1);
    const char *exp = "id 1\tMic  Pro\t1\t0\t1\n";
    assert(rn == strlen(exp) && memcmp(row, exp, (size_t)rn) == 0);
    assert(aw_append_input_row(row, 0, rn - 1u, "id\t1", "Mic\r\nPro", 1, 0, 1) == 0u);

    // IMMNotificationClient + sticky route_dirty semantics.
    void *qi = NULL;
    assert(g_aw_notif.iface.lpVtbl->QueryInterface(&g_aw_notif.iface, &kHxIidIMMNotificationClient, &qi) == S_OK);
    g_aw_notif.iface.lpVtbl->Release(&g_aw_notif.iface);
    assert(g_aw_notif.iface.lpVtbl->QueryInterface(&g_aw_notif.iface, &kHxIidIAudioClient, &qi) == E_NOINTERFACE);

    AwCapture def_cap, pin_cap;
    memset(&def_cap, 0, sizeof(def_cap));
    memset(&pin_cap, 0, sizeof(pin_cap));
    def_cap.is_default = true;
    def_cap.open_default_in_gen = atomic_load(&g_aw_default_in_gen);
    def_cap.sample_rate = 48000u;
    def_cap.channels = 2u;
    assert(hx_ring_init(&def_cap.ring, 16u));
    pin_cap.is_default = false;
    pin_cap.open_default_in_gen = def_cap.open_default_in_gen;

    uint64_t dh = (uint64_t)(uintptr_t)&def_cap;
    uint64_t ph = (uint64_t)(uintptr_t)&pin_cap;
    assert(hex_mac_audio_sample_rate(dh) == 48000u && hex_mac_audio_channels(dh) == 2u);
    float s[2] = { 0.5f, -0.5f }, d[2] = { 0 };
    hx_ring_push(&def_cap.ring, s, 2u);
    assert(hex_mac_audio_drain(dh, NULL, 2u) == 0u);
    assert(hex_mac_audio_drain(dh, d, 0u) == 0u);
    assert(hex_mac_audio_drain(dh, d, 2u) == 2u && d[0] == 0.5f && d[1] == -0.5f);

    uint64_t g0 = atomic_load(&g_aw_route_gen);
    assert(hex_mac_audio_route_dirty(dh) == 0u && hex_mac_audio_route_dirty(ph) == 0u);
    g_aw_notif.iface.lpVtbl->OnPropertyValueChanged(&g_aw_notif.iface, L"x", kHxPkeyFriendlyName);
    g_aw_notif.iface.lpVtbl->OnDefaultDeviceChanged(&g_aw_notif.iface, eRender, eConsole, L"x");
    g_aw_notif.iface.lpVtbl->OnDefaultDeviceChanged(&g_aw_notif.iface, eCapture, eCommunications, L"x");
    assert(atomic_load(&g_aw_route_gen) == g0);
    assert(hex_mac_audio_route_dirty(dh) == 0u);

    g_aw_notif.iface.lpVtbl->OnDeviceAdded(&g_aw_notif.iface, L"y");
    assert(atomic_load(&g_aw_route_gen) == g0 + 1u);
    assert(hex_mac_audio_route_dirty(dh) == 0u);

    g_aw_notif.iface.lpVtbl->OnDefaultDeviceChanged(&g_aw_notif.iface, eCapture, eConsole, L"z");
    assert(atomic_load(&g_aw_route_gen) == g0 + 2u);
    // Sticky: stays 1 across repeated reads (not cleared like atomic_exchange).
    assert(hex_mac_audio_route_dirty(dh) == 1u);
    assert(hex_mac_audio_route_dirty(dh) == 1u);
    assert(hex_mac_audio_route_dirty(dh) == 1u);
    assert(hex_mac_audio_route_dirty(ph) == 0u);
    aw_mark_dirty(&pin_cap, true);
    assert(hex_mac_audio_route_dirty(ph) == 1u);
    assert(hex_mac_audio_route_dirty(ph) == 1u);

    // Simulated reopen starts clean.
    AwCapture fresh;
    memset(&fresh, 0, sizeof(fresh));
    fresh.is_default = true;
    fresh.open_default_in_gen = atomic_load(&g_aw_default_in_gen);
    assert(hex_mac_audio_route_dirty((uint64_t)(uintptr_t)&fresh) == 0u);
    hx_ring_free(&def_cap.ring);

    // Quiet no-mic backoff short-circuits hex_mac_audio_open without opening hardware.
    atomic_store(&g_aw_no_mic_gen, atomic_load(&g_aw_route_gen));
    atomic_store(&g_aw_no_mic_until_ms, GetTickCount64() + 60000u);
    assert(hex_mac_audio_open() == 0u);
    atomic_store(&g_aw_no_mic_until_ms, 0u);

    // Playback pure helpers.
    float pin[4] = { 0.2f, NAN, INFINITY, -0.7f }, pout[4] = { 0 }, st_out[8] = { 0 };
    pw_sanitize_copy(pin, pout, 4u);
    assert(pout[0] == 0.2f && pout[1] == 0.0f && pout[2] == 0.0f && pout[3] == -0.7f);
    pw_copy_mono_to_out(pout, st_out, 4u, 2u);
    assert(st_out[0] == 0.2f && st_out[1] == 0.2f && st_out[6] == -0.7f && st_out[7] == -0.7f);
    assert(pw_clamp_unit(-1.0f) == 0.0f && pw_clamp_unit(2.0f) == 1.0f && pw_clamp_unit(0.4f) == 0.4f);
    assert(near_f(pw_smoothstep(1.0f, 0.2f, 0u, 10u), 1.0f, 1e-6f));
    assert(near_f(pw_smoothstep(1.0f, 0.2f, 5u, 10u), 0.6f, 1e-6f));
    assert(near_f(pw_smoothstep(1.0f, 0.2f, 10u, 10u), 0.2f, 1e-6f));
    assert(near_f(pw_smoothstep(1.0f, 0.2f, 99u, 10u), 0.2f, 1e-6f));
    assert(near_f(pw_smoothstep(1.0f, 0.2f, 1u, 0u), 0.2f, 1e-6f));

    // Loopback exe mapping, own-recorder filter, and WebView2 parent attribution.
    char el[64], sl[64];
    lw_exe_to_lower_stem("MS-Teams.EXE", el, sl, sizeof(el));
    assert(strcmp(el, "ms-teams.exe") == 0 && strcmp(sl, "ms-teams") == 0);
    lw_exe_to_lower_stem("Caf\xC3\xA9.EXE", el, sl, sizeof(el));
    assert(strcmp(el, "caf\xC3\xA9.exe") == 0 && strcmp(sl, "caf\xC3\xA9") == 0);
    const char *lbl = NULL;
    assert(strcmp(lw_map_stem_to_bundle("ms-teams", &lbl), "com.microsoft.teams2") == 0);
    assert(strcmp(lw_map_stem_to_bundle("zoom", &lbl), "us.zoom.xos") == 0);
    assert(strcmp(lw_map_stem_to_bundle("vesktop", &lbl), "com.hnc.Discord") == 0);
    assert(strcmp(lw_map_stem_to_bundle("msedge", &lbl), "com.microsoft.edgemac") == 0);
    assert(lw_map_stem_to_bundle("customapp", &lbl) == NULL && lbl == NULL);
    assert(lw_is_own_recorder_stem("hex") && lw_is_own_recorder_stem("blood-hex-dev"));
    assert(!lw_is_own_recorder_stem("hexchat"));

    LwProcEntry tree[] = {
        { 10, 0,  L"explorer.exe" },
        { 20, 10, L"ms-teams.exe" },
        { 30, 20, L"msedgewebview2.exe" },
        { 40, 30, L"msedgewebview2.exe" },
        { 50, 10, L"msedgewebview2.exe" },
        { 60, 10, L"chrome.exe" },
        { 70, 60, L"chrome.exe" },
        { 80, 90, L"msedgewebview2.exe" },
        { 90, 80, L"msedgewebview2.exe" },
        { 4,  0,  L"System" },
        { 95, 4,  L"msedgewebview2.exe" },
        { 96, 0,  L"System" },
        { 97, 96, L"msedgewebview2.exe" },
    };
    size_t tn = sizeof(tree) / sizeof(tree[0]);
    assert(lw_attribute_proc(tree, tn, 40, false)->pid == 20);
    assert(lw_attribute_proc(tree, tn, 50, false)->pid == 50); // Stops before explorer.exe.
    assert(lw_attribute_proc(tree, tn, 70, false)->pid == 60);
    assert(lw_attribute_proc(tree, tn, 80, false) != NULL);    // Cycle terminates.
    assert(lw_attribute_proc(tree, tn, 95, false)->pid == 95); // Stops before PID 4.
    assert(lw_attribute_proc(tree, tn, 97, false)->pid == 97); // Stops before System.

    // Whole-line truncation on cached active mic apps.
    const char *seed = "100\tus.zoom.xos\tZoom\n200\tcom.hnc.Discord\tDiscord\n";
    AcquireSRWLockExclusive(&g_lw_apps_mu);
    memcpy(g_lw_apps_buf, seed, strlen(seed));
    g_lw_apps_len = (uint64_t)strlen(seed);
    g_lw_apps_req_ms = GetTickCount64();
    ReleaseSRWLockExclusive(&g_lw_apps_mu);
    uint8_t cut[30];
    uint64_t cn = hex_mac_active_mic_apps(cut, sizeof(cut));
    assert(cn == strlen("100\tus.zoom.xos\tZoom\n"));
    assert(memcmp(cut, "100\tus.zoom.xos\tZoom\n", (size_t)cn) == 0);

    printf("whitebox: ok\n");
}
#endif

int main(void) {
    test_ring();
    test_format_and_decode();
    test_mock_capture_drain_and_agile();
    test_public_abi_and_bounds();
#ifdef HEX_TEST_WHITEBOX
    test_stale_cmd_ev_regressions();
    test_whitebox_internals();
#endif
    printf("ALL TESTS PASSED\n");
    return 0;
}
