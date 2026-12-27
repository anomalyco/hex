// Standalone C11 unit test for asr_shim.c, runtime_win.c, and runtime_shell_win.c.
// Zero visible windows, zero focus stealing, zero audio playback, zero network.
// Compile with -DHEX_TEST_REAL_TRANSCRIBE to link against real transcribe.lib; otherwise
// lightweight transcribe.h stubs are compiled inline (enabling ASan+UBSan and probe checks).
#include "win_util.h"
#include "transcribe.h"
#include "transcribe/parakeet.h"
#include <aclapi.h>
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include <winioctl.h>

// Internal asr_shim.c declarations (bound by AsrShim in asr_engine.blood).
void     hex_asr_shim_anchor_lock(void);
void     hex_asr_shim_anchor_unlock(void);
uint64_t hex_asr_shim_anchor_get(void);
void     hex_asr_shim_anchor_set(uint64_t id);
void     hex_asr_shim_set_error(const uint8_t *msg, size_t len);
uint64_t hex_asr_shim_last_error(uint8_t *out, size_t out_cap);
void     hex_asr_shim_set_worker_qos(uint32_t qos);
void     hex_asr_shim_buf_geometry(int32_t *out, size_t cap);
uint64_t hex_asr_shim_load(const uint8_t *path, size_t path_len, uint64_t use_gpu, uint64_t n_threads,
                           uint64_t *out_caps, size_t caps_cap, uint8_t *out_err, size_t err_cap);
void     hex_asr_shim_free(uint64_t handle);
void     hex_asr_shim_stream_reset(uint64_t handle);
int64_t  hex_asr_shim_transcribe(uint64_t handle, const float *pcm, size_t n_samples,
    const uint8_t *lang, size_t lang_len, uint32_t timed, uint32_t vocab_mode,
    const uint8_t *vb, size_t n_vb, const int32_t *to, size_t n_to, const int32_t *so, size_t n_so,
    const int32_t *st_idx, size_t n_st, const int32_t *ctx, size_t n_ctx,
    uint64_t *out_meta, size_t meta_cap, uint8_t *out, size_t out_cap);

#ifndef HEX_TEST_REAL_TRANSCRIBE
static int         g_stub_init_ex_calls = 0;
static uint32_t    g_stub_init_ex_mask = 0;
static int         g_stub_load_calls = 0;
static int         g_stub_last_backend = -1;
static int         g_stub_succeed_backend = -1;
static const char *g_stub_reported_backend = "";
static int         g_stub_last_n_threads = -1;
static int         g_stub_run_calls = 0;
static int         g_stub_reset_calls = 0;
static bool        g_stub_was_aborted = false;
static int         g_stub_dummy_model = 1;
static int         g_stub_dummy_session = 2;

void transcribe_log_set(transcribe_log_callback cb, void *ud) { (void)cb; (void)ud; }
const char *transcribe_status_string(transcribe_status st) { (void)st; return "stub error"; }
void transcribe_backend_init_params_init(struct transcribe_backend_init_params *p) {
    memset(p, 0, sizeof(*p));
    p->struct_size = sizeof(*p);
    p->allowed_backends = TRANSCRIBE_BACKEND_MASK_ALL;
}
transcribe_status transcribe_init_backends_ex(const struct transcribe_backend_init_params *p) {
    g_stub_init_ex_calls++;
    g_stub_init_ex_mask = p ? p->allowed_backends : TRANSCRIBE_BACKEND_MASK_ALL;
    return TRANSCRIBE_OK;
}
void transcribe_model_load_params_init(struct transcribe_model_load_params *p) { memset(p, 0, sizeof(*p)); }
transcribe_status transcribe_model_load_file(const char *path, const struct transcribe_model_load_params *p,
                                             struct transcribe_model **out) {
    (void)path;
    g_stub_load_calls++;
    g_stub_last_backend = p ? (int)p->backend : -1;
    if (p && g_stub_succeed_backend == (int)p->backend) {
        if (out) *out = (struct transcribe_model *)(void *)&g_stub_dummy_model;
        return TRANSCRIBE_OK;
    }
    if (out) *out = NULL;
    return TRANSCRIBE_ERR_FILE_NOT_FOUND;
}
const char *transcribe_model_backend(const struct transcribe_model *m) {
    return m ? g_stub_reported_backend : "";
}
void transcribe_model_free(struct transcribe_model *m) { (void)m; }
void transcribe_session_params_init(struct transcribe_session_params *p) { memset(p, 0, sizeof(*p)); }
transcribe_status transcribe_session_init(struct transcribe_model *m, const struct transcribe_session_params *p,
                                          struct transcribe_session **out) {
    g_stub_last_n_threads = p ? p->n_threads : -1;
    if (m && g_stub_succeed_backend >= 0) {
        if (out) *out = (struct transcribe_session *)(void *)&g_stub_dummy_session;
        return TRANSCRIBE_OK;
    }
    if (out) *out = NULL;
    return TRANSCRIBE_ERR_INVALID_ARG;
}
void transcribe_session_free(struct transcribe_session *s) { (void)s; }
void transcribe_set_abort_callback(struct transcribe_session *s, transcribe_abort_callback cb, void *ud) {
    (void)s; (void)cb; (void)ud;
}
void transcribe_capabilities_init(struct transcribe_capabilities *c) { memset(c, 0, sizeof(*c)); }
transcribe_status transcribe_model_get_capabilities(const struct transcribe_model *m, struct transcribe_capabilities *c) {
    (void)m; (void)c; return TRANSCRIBE_ERR_INVALID_ARG;
}
bool transcribe_model_accepts_ext_kind(const struct transcribe_model *m, transcribe_ext_slot sl, uint32_t k) {
    (void)m; (void)sl; (void)k; return false;
}
bool transcribe_model_supports(const struct transcribe_model *m, transcribe_feature f) {
    (void)m; (void)f; return false;
}
void transcribe_run_params_init(struct transcribe_run_params *p) { memset(p, 0, sizeof(*p)); }
void transcribe_parakeet_vocabulary_ext_init(struct transcribe_parakeet_vocabulary_ext *p) { memset(p, 0, sizeof(*p)); }
transcribe_status transcribe_run(struct transcribe_session *s, const float *pcm, int n,
                                 const struct transcribe_run_params *p) {
    (void)s; (void)pcm; (void)n; (void)p; g_stub_run_calls++; return TRANSCRIBE_ERR_INVALID_ARG;
}
bool transcribe_was_aborted(const struct transcribe_session *s) { (void)s; return g_stub_was_aborted; }
const char *transcribe_full_text(const struct transcribe_session *s) { (void)s; return ""; }
transcribe_timestamp_kind transcribe_returned_timestamp_kind(const struct transcribe_session *s) {
    (void)s; return TRANSCRIBE_TIMESTAMPS_NONE;
}
int transcribe_n_segments(const struct transcribe_session *s) { (void)s; return 0; }
int transcribe_n_words(const struct transcribe_session *s) { (void)s; return 0; }
void transcribe_word_init(struct transcribe_word *w) { memset(w, 0, sizeof(*w)); }
transcribe_status transcribe_get_word(const struct transcribe_session *s, int i, struct transcribe_word *w) {
    (void)s; (void)i; (void)w; return TRANSCRIBE_ERR_INVALID_ARG;
}
void transcribe_segment_init(struct transcribe_segment *sg) { memset(sg, 0, sizeof(*sg)); }
transcribe_status transcribe_get_segment(const struct transcribe_session *s, int i, struct transcribe_segment *sg) {
    (void)s; (void)i; (void)sg; return TRANSCRIBE_ERR_INVALID_ARG;
}
void transcribe_stream_params_init(struct transcribe_stream_params *p) { memset(p, 0, sizeof(*p)); }
void transcribe_parakeet_buffered_stream_ext_init(struct transcribe_parakeet_buffered_stream_ext *p) {
    memset(p, 0, sizeof(*p));
}
void transcribe_parakeet_stream_ext_init(struct transcribe_parakeet_stream_ext *p) { memset(p, 0, sizeof(*p)); }
transcribe_status transcribe_stream_begin(struct transcribe_session *s, const struct transcribe_run_params *rp,
                                          const struct transcribe_stream_params *sp) {
    (void)s; (void)rp; (void)sp; return TRANSCRIBE_ERR_INVALID_ARG;
}
void transcribe_stream_update_init(struct transcribe_stream_update *u) { memset(u, 0, sizeof(*u)); }
transcribe_status transcribe_stream_feed(struct transcribe_session *s, const float *pcm, int n,
                                         struct transcribe_stream_update *u) {
    (void)s; (void)pcm; (void)n; (void)u; return TRANSCRIBE_ERR_INVALID_ARG;
}
void transcribe_stream_text_init(struct transcribe_stream_text *t) { memset(t, 0, sizeof(*t)); }
transcribe_status transcribe_stream_get_text(const struct transcribe_session *s, struct transcribe_stream_text *t) {
    (void)s; (void)t; return TRANSCRIBE_ERR_INVALID_ARG;
}
transcribe_status transcribe_stream_finalize(struct transcribe_session *s, struct transcribe_stream_update *u) {
    (void)s; (void)u; return TRANSCRIBE_ERR_INVALID_ARG;
}
enum transcribe_stream_state transcribe_stream_get_state(const struct transcribe_session *s) {
    (void)s; return TRANSCRIBE_STREAM_IDLE;
}
void transcribe_stream_reset(struct transcribe_session *s) { (void)s; g_stub_reset_calls++; g_stub_was_aborted = false; }
#endif

static uint64_t g_shared_counter = 0;

static DWORD WINAPI anchor_worker(LPVOID param) {
    int kind = (int)(intptr_t)param;
    for (int i = 0; i < 2000; i++) {
        if (kind == 0) { hex_asr_shim_anchor_lock(); g_shared_counter++; hex_asr_shim_anchor_unlock(); }
        else if (kind == 1) { hex_mac_win_anchor_lock(); g_shared_counter++; hex_mac_win_anchor_unlock(); }
        else { hex_mac_win_dl_anchor_lock(); g_shared_counter++; hex_mac_win_dl_anchor_unlock(); }
    }
    return 0;
}

static void check_lock_contention(int kind) {
    g_shared_counter = 0;
    HANDLE th[4];
    for (int i = 0; i < 4; i++) {
        th[i] = CreateThread(NULL, 0, anchor_worker, (LPVOID)(intptr_t)kind, 0, NULL);
        assert(th[i] != NULL);
    }
    assert(WaitForMultipleObjects(4, th, TRUE, 10000) == WAIT_OBJECT_0);
    for (int i = 0; i < 4; i++) CloseHandle(th[i]);
    assert(g_shared_counter == 8000u);
}

static DWORD WINAPI qos_worker(LPVOID param) {
    int *res = (int *)param;
    hex_asr_shim_set_worker_qos(0u);
    res[0] = GetThreadPriority(GetCurrentThread());
    hex_asr_shim_set_worker_qos(1u);
    res[1] = GetThreadPriority(GetCurrentThread());
    return 0;
}

static void test_asr_shim(bool expect_vk_disabled) {
    check_lock_contention(0);
    assert(hex_asr_shim_anchor_get() == 0);
    hex_asr_shim_anchor_set(42u);
    assert(hex_asr_shim_anchor_get() == 42u);
    hex_asr_shim_anchor_set(0u);

    // UTF-8 safe truncation on error buffer ("ab" + 3-byte U+20AC euro sign).
    const uint8_t msg[] = { 'a', 'b', 0xE2, 0x82, 0xAC, 'z' };
    hex_asr_shim_set_error(msg, sizeof(msg));
    uint8_t out[64] = { 0 };
    assert(hex_asr_shim_last_error(out, 4) == 2);
    assert(memcmp(out, "ab", 2) == 0);
    assert(hex_asr_shim_last_error(out, sizeof(out)) == 6);
    assert(memcmp(out, msg, 6) == 0);
    hex_asr_shim_set_error(NULL, 0);
    assert(hex_asr_shim_last_error(out, sizeof(out)) == 0);

    int prio[2] = { 0, 0 };
    HANDLE th = CreateThread(NULL, 0, qos_worker, prio, 0, NULL);
    assert(th != NULL);
    assert(WaitForSingleObject(th, 5000) == WAIT_OBJECT_0);
    CloseHandle(th);
    assert(prio[0] == THREAD_PRIORITY_ABOVE_NORMAL);
    assert(prio[1] == THREAD_PRIORITY_BELOW_NORMAL);

    int32_t geom[3] = { 9, 9, 9 };
    hex_asr_shim_buf_geometry(geom, 3);
    assert(geom[0] == -1 || geom[0] >= 0);

    // Invalid paths fail before touching transcribe.cpp.
    uint64_t caps[6] = { 0 };
    uint8_t err[128] = { 0 };
    assert(hex_asr_shim_load(NULL, 0, 1, 2, caps, 6, err, sizeof(err)) == 0);
    assert(caps[0] > 0);
    const uint8_t bad_nul[] = { 'a', '\0', 'b' };
    assert(hex_asr_shim_load(bad_nul, 3, 1, 2, caps, 6, err, sizeof(err)) == 0);

    // First load triggers OBS-layer suppression and the Vulkan 1.2+ probe.
    (void)_putenv_s("DISABLE_VULKAN_OBS_CAPTURE", "");
    const char *missing = "Z:\\definitely-missing-blood-hex-model.gguf";
    assert(hex_asr_shim_load((const uint8_t *)missing, strlen(missing), 1, 2, caps, 6, err, sizeof(err)) == 0);
    const char *obs = getenv("DISABLE_VULKAN_OBS_CAPTURE");
    assert(obs && strcmp(obs, "1") == 0);
#ifndef HEX_TEST_REAL_TRANSCRIBE
    bool vk_probed_ok = (g_stub_load_calls == 2);
    if (expect_vk_disabled) {
        assert(g_stub_init_ex_calls == 1);
        assert(g_stub_init_ex_mask == TRANSCRIBE_BACKEND_MASK_CPU);
        assert(g_stub_load_calls == 1);
        assert(g_stub_last_backend == TRANSCRIBE_BACKEND_CPU);
        assert(GetModuleHandleW(L"vulkan-1.dll") == NULL);
    }
    // Backend-aware auto n_threads (0) and explicit clamping (1..64); load itself never runs ASR.
    uint64_t caps7[7] = { 0 };
    const uint8_t *stub = (const uint8_t *)"stub.gguf";
    g_stub_run_calls = 0;
    g_stub_succeed_backend = TRANSCRIBE_BACKEND_CPU;
    g_stub_reported_backend = "cpu";
    uint64_t ah = hex_asr_shim_load(stub, 9, 0, 0, caps7, 7, err, sizeof(err));
    assert(ah != 0 && caps7[6] == 0u && g_stub_last_n_threads >= 1 && g_stub_last_n_threads <= 8);
    int cpu_nt = g_stub_last_n_threads;
    hex_asr_shim_free(ah);
    g_stub_reported_backend = "Vulkan0";
    ah = hex_asr_shim_load(stub, 9, 0, 0, caps7, 7, err, sizeof(err));
    assert(ah != 0 && caps7[6] == 2u && g_stub_last_n_threads >= 1 && g_stub_last_n_threads <= 4);
    int vk_nt = g_stub_last_n_threads;
    hex_asr_shim_free(ah);
    // Explicit counts are honored and clamped to 1..64.
    const uint64_t reqs[3] = { 2u, 8u, 100u };
    const int wants[3] = { 2, 8, 64 };
    for (int i = 0; i < 3; i++) {
        ah = hex_asr_shim_load(stub, 9, 0, reqs[i], caps7, 7, err, sizeof(err));
        assert(ah != 0 && g_stub_last_n_threads == wants[i]);
        hex_asr_shim_free(ah);
    }
    if (!expect_vk_disabled && vk_probed_ok) {
        // Silent Vulkan-to-CPU fallback resolves CPU threads, not Vulkan's 4-thread cap.
        g_stub_succeed_backend = TRANSCRIBE_BACKEND_VULKAN;
        g_stub_reported_backend = "cpu";
        ah = hex_asr_shim_load(stub, 9, 1, 0, caps7, 7, err, sizeof(err));
        assert(ah != 0 && caps7[6] == 0u && g_stub_last_n_threads == cpu_nt);
        hex_asr_shim_free(ah);
    }
    assert(g_stub_run_calls == 0);
    // stream_reset must call transcribe_stream_reset even when IDLE so a stale was_aborted
    // from an aborted run/prewarm cannot mask a subsequent pre-clear validation error as -2.
    g_stub_succeed_backend = TRANSCRIBE_BACKEND_CPU;
    ah = hex_asr_shim_load(stub, 9, 0, 1, caps7, 7, err, sizeof(err));
    assert(ah != 0);
    const float one_pcm = 0.0f;
    uint64_t meta = 0;
    g_stub_was_aborted = true;
    g_stub_reset_calls = 0;
    assert(hex_asr_shim_transcribe(ah, &one_pcm, 1, NULL, 0, 0, 0, NULL, 0, NULL, 0, NULL, 0, NULL, 0, NULL, 0, &meta, 1, err, sizeof(err)) == -2);
    hex_asr_shim_stream_reset(ah);
    assert(g_stub_reset_calls == 1 && !g_stub_was_aborted);
    assert(hex_asr_shim_transcribe(ah, &one_pcm, 1, NULL, 0, 0, 0, NULL, 0, NULL, 0, NULL, 0, NULL, 0, NULL, 0, &meta, 1, err, sizeof(err)) == -1);
    hex_asr_shim_free(ah);
    g_stub_succeed_backend = -1;
    g_stub_reported_backend = "";
    printf("  asr_threads: auto_cpu=%d auto_vk=%d\n", cpu_nt, vk_nt);
#else
    if (expect_vk_disabled) {
        assert(GetModuleHandleW(L"vulkan-1.dll") == NULL);
    }
#endif
}

static void test_clocks_and_sleep(void) {
    hx_win_init_once();
    hx_win_init_once();
    // Verify 64-bit sign-extended HKEY_CURRENT_USER matches win_util.blood.
    assert((uint64_t)(uintptr_t)HKEY_CURRENT_USER == 0xFFFFFFFF80000001uLL);

    uint64_t t0 = hex_mac_now_ns();
    assert(t0 > 0);
    hex_mac_sleep_ms(0);
    uint64_t t1 = hex_mac_now_ns();
    assert(t1 >= t0);

    // Sub-15 ms high-resolution waitable timer sleep.
    uint64_t s0 = hex_mac_now_ns();
    hex_mac_sleep_ms(3);
    uint64_t s1 = hex_mac_now_ns();
    assert(s1 - s0 >= 1500000uLL);

    uint64_t l0 = hex_mac_now_ns();
    hex_mac_sleep_ms(20);
    uint64_t l1 = hex_mac_now_ns();
    assert(l1 - l0 >= 15000000uLL);

    uint64_t epoch = hex_mac_epoch_ms();
    assert(epoch > 1735689600000uLL); // > 2025-01-01T00:00:00Z

    int64_t tz = hex_mac_local_tz_offset_secs((int64_t)(epoch / 1000uLL));
    assert(tz >= -12 * 3600 && tz <= 14 * 3600);
    assert(hex_mac_local_tz_offset_secs(INT64_MIN) == 0);
    assert(hex_mac_local_tz_offset_secs(INT64_MAX) == 0);
    printf("  clocks: sleep(3ms)=%.2fms tz=%llds\n", (double)(s1 - s0) / 1e6, (long long)tz);
}

static void test_utf8_utf16(void) {
    char dst[8];
    hx_strlcpy(dst, "hello world", sizeof(dst));
    assert(strcmp(dst, "hello w") == 0);
    hx_strlcpy(dst, NULL, sizeof(dst));
    assert(dst[0] == '\0');

    assert(hx_copy_cstr((const uint8_t *)"abc", 3, dst, sizeof(dst)) && strcmp(dst, "abc") == 0);
    assert(!hx_copy_cstr((const uint8_t *)"", 0, dst, sizeof(dst)));
    assert(!hx_copy_cstr((const uint8_t *)"a\0b", 3, dst, sizeof(dst)));
    assert(!hx_copy_cstr((const uint8_t *)"12345678", 8, dst, sizeof(dst)));

    char *dup = hx_dup_cstr((const uint8_t *)"xyz", 3, 10);
    assert(dup && strcmp(dup, "xyz") == 0);
    free(dup);
    assert(hx_dup_cstr((const uint8_t *)"xyz", 3, 2) == NULL);
    assert(hx_dup_cstr((const uint8_t *)"x\0z", 3, 10) == NULL);

    // "A" + U+00E9 (2B) + U+1F3A4 microphone (4B, surrogate pair D83C DFA4).
    const uint8_t sample[] = { 'A', 0xC3, 0xA9, 0xF0, 0x9F, 0x8E, 0xA4 };
    wchar_t *w = hx_utf8_to_wide(sample, sizeof(sample));
    assert(w && wcslen(w) == 4);
    assert(w[0] == L'A' && w[1] == 0x00E9 && w[2] == 0xD83C && w[3] == 0xDFA4);
    char *back = hx_wide_to_utf8(w);
    assert(back && strlen(back) == sizeof(sample) && memcmp(back, sample, sizeof(sample)) == 0);
    free(back);

    uint8_t out[16] = { 0 };
    assert(hx_wide_to_utf8_out(w, out, 5) == 3); // must not split 4-byte codepoint
    assert(memcmp(out, sample, 3) == 0);
    assert(hx_wide_to_utf8_out(w, out, sizeof(out)) == 7);
    free(w);

    wchar_t *empty_w = hx_utf8_to_wide(NULL, 0);
    assert(empty_w && empty_w[0] == L'\0');
    free(empty_w);
    char *empty_u = hx_wide_to_utf8(L"");
    assert(empty_u && empty_u[0] == '\0');
    free(empty_u);

    const uint8_t bad_u8[] = { 0xFF, 0xFE };
    assert(hx_utf8_to_wide(bad_u8, 2) == NULL);
    assert(hx_utf8_to_wide((const uint8_t *)"a\0b", 3) == NULL);

    wchar_t wbuf[5];
    assert(hx_utf8_to_wide_buf(sample, sizeof(sample), wbuf, 5) && wcslen(wbuf) == 4);
    assert(!hx_utf8_to_wide_buf(sample, sizeof(sample), wbuf, 4));
    assert(hx_utf8_to_wide_buf(NULL, 0, wbuf, 5) && wbuf[0] == L'\0');

    // Large >1024-byte hx_wide_to_utf8_out heap fallback.
    wchar_t big_w[1201];
    for (int i = 0; i < 1200; i++) big_w[i] = L'q';
    big_w[1200] = L'\0';
    uint8_t big_u[1300];
    assert(hx_wide_to_utf8_out(big_w, big_u, sizeof(big_u)) == 1200);
    assert(big_u[0] == 'q' && big_u[1199] == 'q');
}

typedef struct {
    HxFloatRing *ring;
    uint64_t     total;
} RingCtx;

static DWORD WINAPI ring_producer(LPVOID param) {
    RingCtx *ctx = (RingCtx *)param;
    float chunk[17];
    uint64_t sent = 0;
    while (sent < ctx->total) {
        uint64_t n = ctx->total - sent;
        if (n > 17u) n = 17u;
        if (ctx->ring->cap - hx_ring_avail(ctx->ring) < n) { SwitchToThread(); continue; }
        for (uint64_t i = 0; i < n; i++) chunk[i] = (float)(sent + i);
        hx_ring_push(ctx->ring, chunk, n);
        sent += n;
    }
    return 0;
}

static void test_ring(void) {
    HxFloatRing r = { 0 };
    assert(!hx_ring_init(&r, 0));
    assert(!hx_ring_init(&r, 1));
    assert(!hx_ring_init(&r, 6));
    assert(hx_ring_init(&r, 8));
    assert(hx_ring_avail(&r) == 0);

    float in[6] = { 1, 2, 3, 4, 5, 6 };
    float out[8] = { 0 };
    hx_ring_push(&r, in, 6);
    assert(hx_ring_avail(&r) == 6);
    assert(hx_ring_drain(&r, out, 4) == 4);
    assert(out[0] == 1 && out[3] == 4);
    // Wrap around and overflow by 2.
    float in2[8] = { 7, 8, 9, 10, 11, 12, 13, 14 };
    hx_ring_push(&r, in2, 8);
    assert(hx_ring_avail(&r) == 8);
    assert(atomic_load(&r.dropped) == 2u);
    assert(hx_ring_drain(&r, out, 8) == 8);
    for (int i = 0; i < 8; i++) assert(out[i] == (float)(5 + i));
    hx_ring_reset(&r);
    assert(hx_ring_avail(&r) == 0 && atomic_load(&r.dropped) == 0u);
    hx_ring_free(&r);

    // Concurrent SPSC stream check (20,000 ordered samples, zero drops).
    assert(hx_ring_init(&r, 256));
    RingCtx ctx = { &r, 20000u };
    HANDLE th = CreateThread(NULL, 0, ring_producer, &ctx, 0, NULL);
    assert(th != NULL);
    uint64_t got = 0;
    float buf[31];
    while (got < ctx.total) {
        uint64_t n = hx_ring_drain(&r, buf, 31);
        if (n == 0) { SwitchToThread(); continue; }
        for (uint64_t i = 0; i < n; i++) assert(buf[i] == (float)(got + i));
        got += n;
    }
    assert(WaitForSingleObject(th, 5000) == WAIT_OBJECT_0);
    CloseHandle(th);
    assert(atomic_load(&r.dropped) == 0u);
    hx_ring_free(&r);
}

static void test_anchors(void) {
    check_lock_contention(1);
    check_lock_contention(2);
    hex_mac_win_anchor_set(111u);
    hex_mac_win_dl_anchor_set(222u);
    assert(hex_mac_win_anchor_get() == 111u);
    assert(hex_mac_win_dl_anchor_get() == 222u);
    hex_mac_win_anchor_set(0u);
    hex_mac_win_dl_anchor_set(0u);
}

static int g_wake_msgs = 0;
static LRESULT CALLBACK test_wake_proc(HWND h, UINT m, WPARAM wp, LPARAM lp) {
    if (m == HX_WM_WAKE) { g_wake_msgs++; hx_win_clear_wake(); return 0; }
    return DefWindowProcW(h, m, wp, lp);
}

static void test_wake_and_windows(void) {
    const wchar_t *cls = L"BloodHexTestHiddenWake";
    WNDCLASSW wc = { .lpfnWndProc = test_wake_proc, .hInstance = GetModuleHandleW(NULL), .lpszClassName = cls };
    assert(RegisterClassW(&wc) != 0);
    // Invisible top-level windows (no WS_VISIBLE) so nothing flashes or steals focus.
    HWND h1 = CreateWindowExW(0, cls, L"Blood Hex HUD", WS_OVERLAPPED, 0, 0, 10, 10, NULL, NULL, wc.hInstance, NULL);
    HWND h2 = CreateWindowExW(0, cls, L"Blood Hex", WS_OVERLAPPED, 0, 0, 10, 10, NULL, NULL, wc.hInstance, NULL);
    assert(h1 && h2);

    assert(hx_win_find_own_hwnd(cls, L"Blood Hex HUD", NULL) == h1);
    assert(hx_win_find_own_hwnd(cls, NULL, L"Blood Hex HUD") == h2);
    assert(hx_win_find_own_hwnd(cls, L"Missing", NULL) == NULL);
    assert(!hx_win_is_elevated_hwnd(NULL));
    assert(!hx_win_is_elevated_hwnd(h1));

    // Coalesced wake when wake_hwnd is registered.
    g_wake_msgs = 0;
    hx_win_note_ui_thread(h1);
    hex_mac_wake_ui();
    hex_mac_wake_ui();
    hex_mac_wake_ui();
    MSG msg;
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) DispatchMessageW(&msg);
    assert(g_wake_msgs == 1);

    // After hx_win_clear_wake(), a subsequent wake delivers again.
    hex_mac_wake_ui();
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) DispatchMessageW(&msg);
    assert(g_wake_msgs == 2);

    // Clearing wake_hwnd while a wake is pending must not leave a stale pending bit;
    // fallback posts WM_NULL to the registered UI thread.
    hex_mac_wake_ui();
    hx_win_clear_wake_hwnd(h2); // mismatch: must not clear h1
    hx_win_clear_wake_hwnd(h1);
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) DispatchMessageW(&msg);
    hex_mac_wake_ui();
    bool saw_null = false;
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
        if (msg.hwnd == NULL && msg.message == WM_NULL) saw_null = true;
        DispatchMessageW(&msg);
    }
    assert(saw_null);

    DestroyWindow(h1);
    DestroyWindow(h2);
    UnregisterClassW(cls, wc.hInstance);
    hx_win_note_ui_thread(NULL);
}

static void test_displays_theme_and_self(void) {
    uint8_t exe[4096];
    uint64_t elen = hex_mac_win_self_exe(exe, sizeof(exe));
    assert(elen > 4 && elen < sizeof(exe));
    assert(hex_mac_win_self_exe(exe, 2) == 0 && hex_mac_win_self_exe(NULL, 10) == 0);

    uint8_t ver[128];
    (void)hex_mac_win_exe_version(ver, sizeof(ver));
    assert(hex_mac_win_exe_version(NULL, 10) == 0);

    bool sys_light = hx_win_system_uses_light_theme(), app_dark = hx_win_apps_use_dark_theme();
    uint64_t rm = hex_mac_win_reduce_motion(), bd = hex_mac_system_has_backdrop();
    assert((rm == 0 || rm == 1) && (bd == 0 || bd == 1));
    assert(!hx_win_supports_mica(6, 9600, true, true, false) && !hx_win_supports_mica(10, 19044, true, true, false));
    assert(!hx_win_supports_mica(10, 19045, true, true, false) && !hx_win_supports_mica(10, 22000, true, true, false));
    assert(!hx_win_supports_mica(10, 22620, true, true, false) && hx_win_supports_mica(10, 22621, true, true, false));
    assert(hx_win_supports_mica(10, 26100, true, true, false) && hx_win_supports_mica(11, 1000, true, true, false));
    assert(!hx_win_supports_mica(10, 22621, false, true, false) && !hx_win_supports_mica(10, 22621, true, false, false));
    assert(!hx_win_supports_mica(10, 22621, true, true, true));
    printf("  theme: sys_light=%d app_dark=%d reduce_motion=%llu backdrop=%llu\n", (int)sys_light, (int)app_dark, (unsigned long long)rm, (unsigned long long)bd);

    uint64_t did = 0;
    double rc[4] = { 0 };
    assert(hex_mac_display_rect(0, rc, 4) == 0 && hex_mac_display_rect(1, rc, 3) == 0);
    assert(hex_mac_display_rect((uint64_t)UINT32_MAX + 1u, rc, 4) == 0);
    assert(hex_mac_cursor_display_rect(&did, 0, rc, 4) == 0);
    if (hex_mac_cursor_display_rect(&did, 1, rc, 4) == 1) {
        assert(did >= 1 && rc[2] > 0.0 && rc[3] > 0.0);
        double rc2[4] = { 0 };
        assert(hex_mac_display_rect(did, rc2, 4) == 1);
        assert(rc[0] == rc2[0] && rc[1] == rc2[1] && rc[2] == rc2[2] && rc[3] == rc2[3]);
        RECT mrc = { 0 };
        HMONITOR mon = hx_win_monitor_by_id(did, &mrc);
        assert(mon && hx_win_monitor_id(mon, NULL) == did);
        printf("  display: did=%llu rect=%.0f,%.0f %.0fx%.0f\n", (unsigned long long)did, rc[0], rc[1], rc[2], rc[3]);
    }

    uint8_t id[64], name[64], title[64];
    int64_t meta[4] = { -1, -1, -1, -1 };
    uint64_t fm = hex_mac_win_frontmost(id, sizeof(id), name, sizeof(name), title, sizeof(title), meta, 4);
    assert(memchr(id, '\0', sizeof(id)) && memchr(name, '\0', sizeof(name)) && memchr(title, '\0', sizeof(title)));
    if (fm == 1) {
        assert(meta[0] > 0 && meta[1] != 0);
        assert((meta[2] == 0 || meta[2] == 1) && (meta[3] == 0 || meta[3] == 1));
    }

    // Invalid dialog / relaunch / activate inputs fail closed without spawning UI or processes.
    uint8_t tiny[1] = { 0 };
    assert(hex_mac_win_file_dialog(0, NULL, 0, NULL, 0, NULL, 0, tiny, 1) == 0);
    assert(hex_mac_win_file_dialog(9, NULL, 0, NULL, 0, NULL, 0, id, sizeof(id)) == 0);
    assert(hex_mac_win_relaunch(NULL, 0, NULL, 0) == 0 && hex_mac_win_relaunch((const uint8_t *)"a\"b.exe", 7, NULL, 0) == 0);
    assert(hex_mac_win_activate_app(NULL, 0) == 0);
}

static void write_file_w(const wchar_t *path, const char *data) {
    HANDLE h = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    assert(h != INVALID_HANDLE_VALUE);
    DWORD wrote = 0;
    assert(WriteFile(h, data, (DWORD)strlen(data), &wrote, NULL) && wrote == strlen(data));
    CloseHandle(h);
}

static void assert_file_eq_w(const wchar_t *path, const char *want) {
    HANDLE h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                           NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    assert(h != INVALID_HANDLE_VALUE);
    char buf[128] = { 0 };
    DWORD got = 0;
    assert(ReadFile(h, buf, sizeof(buf) - 1, &got, NULL));
    CloseHandle(h);
    assert(got == strlen(want) && memcmp(buf, want, got) == 0);
}

static void assert_private_dacl_w(const wchar_t *path) {
    PACL dacl = NULL;
    PSECURITY_DESCRIPTOR sd = NULL;
    DWORD err = GetNamedSecurityInfoW(path, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, NULL, NULL, &dacl, NULL, &sd);
    assert(err == ERROR_SUCCESS && sd && dacl);
    SECURITY_DESCRIPTOR_CONTROL ctrl = 0;
    DWORD rev = 0;
    assert(GetSecurityDescriptorControl(sd, &ctrl, &rev));
    assert((ctrl & SE_DACL_PROTECTED) != 0);

    HANDLE tok = NULL;
    assert(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok));
    DWORD tu_len = 0;
    (void)GetTokenInformation(tok, TokenUser, NULL, 0, &tu_len);
    TOKEN_USER *tu = (TOKEN_USER *)malloc((size_t)tu_len);
    assert(tu && GetTokenInformation(tok, TokenUser, tu, tu_len, &tu_len));
    CloseHandle(tok);
    _Alignas(SID) BYTE sys_sid[SECURITY_MAX_SID_SIZE];
    DWORD sys_sz = (DWORD)sizeof(sys_sid);
    assert(CreateWellKnownSid(WinLocalSystemSid, NULL, sys_sid, &sys_sz));

    bool saw_user = false, saw_sys = false;
    assert(dacl->AceCount >= 1 && dacl->AceCount <= 4);
    for (WORD i = 0; i < dacl->AceCount; i++) {
        void *raw = NULL;
        assert(GetAce(dacl, i, &raw) && raw);
        const ACCESS_ALLOWED_ACE *ace = (const ACCESS_ALLOWED_ACE *)raw;
        assert(ace->Header.AceType == ACCESS_ALLOWED_ACE_TYPE);
        PSID sid = (PSID)(uintptr_t)&ace->SidStart;
        bool is_user = EqualSid(sid, tu->User.Sid) != FALSE;
        bool is_sys = EqualSid(sid, (PSID)sys_sid) != FALSE;
        assert(is_user || is_sys);
        if (is_user) saw_user = true;
        if (is_sys) saw_sys = true;
    }
    assert(saw_user && saw_sys);
    free(tu);
    LocalFree(sd);
}

typedef struct {
    ULONG  ReparseTag;
    USHORT ReparseDataLength;
    USHORT Reserved;
    USHORT SubstituteNameOffset;
    USHORT SubstituteNameLength;
    USHORT PrintNameOffset;
    USHORT PrintNameLength;
    WCHAR  PathBuffer[1];
} TestMountPoint;

static bool create_junction_w(const wchar_t *link_dir, const wchar_t *target_dir) {
    if (!CreateDirectoryW(link_dir, NULL)) return false;
    wchar_t nt[MAX_PATH + 16];
    int n = _snwprintf(nt, MAX_PATH + 16, L"\\??\\%ls", target_dir);
    if (n <= 0 || n >= MAX_PATH + 16) return false;
    USHORT sub_bytes = (USHORT)((size_t)n * sizeof(WCHAR));
    USHORT data_len = (USHORT)(8u + sub_bytes + 2u + 2u);
    size_t total = 8u + (size_t)data_len;
    TestMountPoint *mp = (TestMountPoint *)calloc(1, total);
    if (!mp) return false;
    mp->ReparseTag = IO_REPARSE_TAG_MOUNT_POINT;
    mp->ReparseDataLength = data_len;
    mp->SubstituteNameOffset = 0;
    mp->SubstituteNameLength = sub_bytes;
    mp->PrintNameOffset = (USHORT)(sub_bytes + 2u);
    mp->PrintNameLength = 0;
    memcpy(mp->PathBuffer, nt, sub_bytes);
    HANDLE h = CreateFileW(link_dir, GENERIC_WRITE, 0, NULL, OPEN_EXISTING,
                           FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    DWORD ret = 0;
    BOOL ok = h != INVALID_HANDLE_VALUE &&
              DeviceIoControl(h, FSCTL_SET_REPARSE_POINT, mp, (DWORD)total, NULL, 0, &ret, NULL);
    if (h != INVALID_HANDLE_VALUE) CloseHandle(h);
    free(mp);
    return ok != FALSE;
}

static void test_files_locks_acl_and_reparse(void) {
    wchar_t tmp[MAX_PATH];
    DWORD tn = GetTempPathW(MAX_PATH, tmp);
    assert(tn > 0 && tn < MAX_PATH - 64);
    wchar_t dir[MAX_PATH];
    _snwprintf(dir, MAX_PATH, L"%lsbh-rt-%lu-%llu", tmp, (unsigned long)GetCurrentProcessId(),
               (unsigned long long)GetTickCount64());
    assert(CreateDirectoryW(dir, NULL));

    // hx_win_find_resource via <cwd>\resources\<rel>.
    wchar_t old_cwd[MAX_PATH], res_dir[MAX_PATH], res_file[MAX_PATH], found[MAX_PATH];
    assert(GetCurrentDirectoryW(MAX_PATH, old_cwd) > 0);
    _snwprintf(res_dir, MAX_PATH, L"%ls\\resources", dir);
    _snwprintf(res_file, MAX_PATH, L"%ls\\probe.txt", res_dir);
    assert(CreateDirectoryW(res_dir, NULL));
    write_file_w(res_file, "ok");
    assert(SetCurrentDirectoryW(dir));
    assert(hx_win_find_resource(L"probe.txt", found, MAX_PATH));
    assert(!hx_win_find_resource(L"nope.txt", found, MAX_PATH));
    assert(SetCurrentDirectoryW(old_cwd));
    DeleteFileW(res_file);
    RemoveDirectoryW(res_dir);

    // Byte-0 LockFileEx contention.
    wchar_t lock_w[MAX_PATH];
    _snwprintf(lock_w, MAX_PATH, L"%ls\\.download.lock", dir);
    char *lock_u = hx_wide_to_utf8(lock_w);
    uint64_t lk1 = hex_mac_win_lock_try((const uint8_t *)lock_u, strlen(lock_u));
    assert(lk1 != 0 && lk1 != UINT64_MAX);
    assert(hex_mac_win_lock_try((const uint8_t *)lock_u, strlen(lock_u)) == 0);
    hex_mac_win_lock_release(lk1);
    uint64_t lk2 = hex_mac_win_lock_try((const uint8_t *)lock_u, strlen(lock_u));
    assert(lk2 != 0 && lk2 != UINT64_MAX);
    hex_mac_win_lock_release(lk2);
    hex_mac_win_lock_release(0);
    hex_mac_win_lock_release(UINT64_MAX);
    assert(hex_mac_win_lock_try(NULL, 0) == UINT64_MAX);
    free(lock_u);
    DeleteFileW(lock_w);

    // Atomic replace + set-aside on a memory-mapped destination (matches transcribe.cpp mmap).
    wchar_t src_w[MAX_PATH], dst_w[MAX_PATH];
    _snwprintf(src_w, MAX_PATH, L"%ls\\src.tmp", dir);
    _snwprintf(dst_w, MAX_PATH, L"%ls\\model.gguf", dir);
    char *src_u = hx_wide_to_utf8(src_w);
    char *dst_u = hx_wide_to_utf8(dst_w);
    write_file_w(dst_w, "old-v1");
    write_file_w(src_w, "new-v2");
    assert(hex_mac_win_replace_file((const uint8_t *)src_u, strlen(src_u),
                                    (const uint8_t *)dst_u, strlen(dst_u), 0) == 1);
    assert_file_eq_w(dst_w, "new-v2");
    assert(GetFileAttributesW(src_w) == INVALID_FILE_ATTRIBUTES);

    HANDLE held = CreateFileW(dst_w, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE,
                              NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    assert(held != INVALID_HANDLE_VALUE);
    HANDLE map = CreateFileMappingW(held, NULL, PAGE_READONLY, 0, 0, NULL);
    assert(map != NULL);
    void *view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
    assert(view != NULL);
    write_file_w(src_w, "new-v3");
    assert(hex_mac_win_replace_file((const uint8_t *)src_u, strlen(src_u),
                                    (const uint8_t *)dst_u, strlen(dst_u), 0) == 0);
    assert(hex_mac_win_replace_file((const uint8_t *)src_u, strlen(src_u),
                                    (const uint8_t *)dst_u, strlen(dst_u), 1) == 1);
    assert_file_eq_w(dst_w, "new-v3");
    UnmapViewOfFile(view);
    CloseHandle(map);
    CloseHandle(held);

    // Verify a .set-aside file was created and sweep it.
    wchar_t pat[MAX_PATH];
    _snwprintf(pat, MAX_PATH, L"%ls\\*.set-aside", dir);
    WIN32_FIND_DATAW fd;
    HANDLE fh = FindFirstFileW(pat, &fd);
    assert(fh != INVALID_HANDLE_VALUE);
    do {
        wchar_t ap[MAX_PATH];
        _snwprintf(ap, MAX_PATH, L"%ls\\%ls", dir, fd.cFileName);
        DeleteFileW(ap);
    } while (FindNextFileW(fh, &fd));
    FindClose(fh);

    // chmod_private on file and directory + is_reparse + junction refusal.
    assert(hex_mac_win_is_reparse((const uint8_t *)dst_u, strlen(dst_u)) == 0);
    assert(hex_mac_win_chmod_private((const uint8_t *)dst_u, strlen(dst_u)) == 1);
    assert_private_dacl_w(dst_w);
    assert(hex_mac_win_chmod_private((const uint8_t *)src_u, strlen(src_u)) == 0); // missing

    wchar_t sub_w[MAX_PATH], junc_w[MAX_PATH];
    _snwprintf(sub_w, MAX_PATH, L"%ls\\sub", dir);
    _snwprintf(junc_w, MAX_PATH, L"%ls\\junc", dir);
    assert(CreateDirectoryW(sub_w, NULL));
    char *sub_u = hx_wide_to_utf8(sub_w);
    assert(hex_mac_win_is_reparse((const uint8_t *)sub_u, strlen(sub_u)) == 0);
    assert(hex_mac_win_chmod_private((const uint8_t *)sub_u, strlen(sub_u)) == 1);
    assert_private_dacl_w(sub_w);

    if (create_junction_w(junc_w, sub_w)) {
        char *junc_u = hx_wide_to_utf8(junc_w);
        assert(hex_mac_win_is_reparse((const uint8_t *)junc_u, strlen(junc_u)) == 1);
        assert(hex_mac_win_chmod_private((const uint8_t *)junc_u, strlen(junc_u)) == 0);
        free(junc_u);
        RemoveDirectoryW(junc_w);
    } else {
        RemoveDirectoryW(junc_w);
        fprintf(stderr, "  note: junction creation skipped (non-NTFS temp?)\n");
    }

    free(sub_u); free(src_u); free(dst_u);
    DeleteFileW(dst_w);
    RemoveDirectoryW(sub_w);
    RemoveDirectoryW(dir);
}

int main(int argc, char **argv) {
    bool vk_disabled = (argc > 1 && strcmp(argv[1], "--vk-disabled") == 0);
    if (vk_disabled) {
        (void)_putenv_s("GGML_DISABLE_VULKAN", "1");
        test_asr_shim(true);
        printf("ok: asr_shim Vulkan-disabled probe test passed\n");
        return 0;
    }
    test_asr_shim(false);
    test_clocks_and_sleep();
    test_utf8_utf16();
    test_ring();
    test_anchors();
    test_wake_and_windows();
    test_displays_theme_and_self();
    test_files_locks_acl_and_reparse();
    printf("ok: all Windows runtime C11 unit tests passed\n");
    return 0;
}
