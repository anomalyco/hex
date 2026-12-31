#import "audio_processes.h"
#include <stdlib.h>
#include "blood_parakeet_dec.h"
#include <dlfcn.h>
#include "hex_host.h"
#include "meeting_mac_fmt.h"
#include "svf_dsp.h"
#include <assert.h>
#include <float.h>
#include <stdio.h>
#include <pthread.h>
#include <string.h>
#include <unistd.h>

// No AppKit run loop, input devices, audio graphs, models or permission checks.
static uint64_t fake_ns = 42;
uint64_t hex_mac_now_ns(void) { return fake_ns; }
void hex_mac_wake_ui(void) {}

static void recorder_bundles(void) {
    assert(hex_recorder_bundle(@"anomaly.hex"));
    assert(hex_recorder_bundle(@"anomaly.blood-hex"));
    assert(hex_recorder_bundle(@"anomaly.blood-hex.beta"));
    assert(!hex_recorder_bundle(@"anomaly.blood-hex-other"));
    assert(hex_recorder_bundle(@"com.kitlangton.blood-hex"));
    assert(hex_recorder_bundle(@"com.kitlangton.blood-hex.dev"));
    assert(!hex_recorder_bundle(@""));
    assert(!hex_recorder_bundle(@"com.apple.Music"));
    assert(!hex_recorder_bundle(nil));
}

// Declarations for the shared synchronous C11 shim (libs/hex/host/asr_shim.c).
void     hex_asr_shim_init_logging(uint64_t verbose);
void     hex_asr_shim_set_worker_qos(uint32_t qos);
void     hex_asr_shim_buf_geometry(int32_t *out, size_t cap);
void     hex_asr_shim_set_error(const uint8_t *msg, size_t len);
uint64_t hex_asr_shim_last_error(uint8_t *out, size_t out_cap);
void     hex_asr_shim_anchor_lock(void);
void     hex_asr_shim_anchor_unlock(void);
uint64_t hex_asr_shim_anchor_get(void);
void     hex_asr_shim_anchor_set(uint64_t id);
uint64_t hex_asr_shim_load(const uint8_t *path, size_t path_len, uint64_t use_gpu, uint64_t n_threads,
                           uint64_t *out_caps, size_t caps_cap, uint8_t *out_err, size_t err_cap);
void     hex_asr_shim_free(uint64_t handle);
void     hex_asr_shim_set_abort(uint64_t handle, uint64_t aborted);
int64_t  hex_asr_shim_transcribe(
    uint64_t handle, const float *pcm, size_t n_samples,
    const uint8_t *lang, size_t lang_len, uint32_t timed, uint32_t vocab_mode,
    const uint8_t *vb, size_t n_vb, const int32_t *to, size_t n_to,
    const int32_t *so, size_t n_so, const int32_t *st_idx, size_t n_st,
    const int32_t *ctx, size_t n_ctx,
    uint64_t *out_meta, size_t meta_cap, uint8_t *out, size_t out_cap);
void     hex_asr_shim_timing_counts(uint64_t handle, int32_t *out, size_t cap);
int64_t  hex_asr_shim_timing_row(uint64_t handle, uint32_t is_word, int32_t idx,
                                 int64_t *out_ms, size_t ms_cap, uint8_t *out, size_t out_cap);
void     hex_asr_shim_stream_reset(uint64_t handle);
uint64_t hex_asr_shim_stream_is_active(uint64_t handle);

static void asr_shim_smoke(void) {
    hex_asr_shim_init_logging(0);
    hex_asr_shim_init_logging(1);
    hex_asr_shim_set_worker_qos(0);
    // Keep g_blood_buf_*_ms defaults (1600/80/80) unless explicitly overridden in env.
    if (!getenv("BLOOD_HEX_BUF_LEFT_MS") && !getenv("BLOOD_HEX_BUF_CHUNK_MS") && !getenv("BLOOD_HEX_BUF_RIGHT_MS")) {
        int32_t geom[3] = {0, 0, 0};
        hex_asr_shim_buf_geometry(geom, 3);
        assert(geom[0] == 1600 && geom[1] == 80 && geom[2] == 80);
    }
    // UTF-8 safe truncation on global last_error.
    const uint8_t u8[] = "a\xC3\xA9z";
    hex_asr_shim_set_error(u8, sizeof(u8) - 1);
    uint8_t err[128] = {0};
    assert(hex_asr_shim_last_error(err, 2) == 1 && err[0] == 'a');
    assert(hex_asr_shim_last_error(err, sizeof(err)) == 4 && !memcmp(err, u8, 4));
    // Invalid and nonexistent model paths fail closed and populate error text.
    uint64_t caps[6] = {0};
    assert(hex_asr_shim_load(NULL, 0, 0, 2, caps, 6, err, sizeof(err)) == 0);
    assert(caps[0] > 0 && !memcmp(err, "invalid model path", 18));
    assert(hex_asr_shim_load((const uint8_t *)"/a\0b", 4, 0, 2, caps, 6, err, sizeof(err)) == 0);
    const char *missing = "/nonexistent/blood-hex-missing.gguf";
    memset(err, 0, sizeof(err));
    assert(hex_asr_shim_load((const uint8_t *)missing, strlen(missing), 0, 2, caps, 6, err, sizeof(err) - 1) == 0);
    assert(caps[0] > 0 && strstr((const char *)err, "transcribe_model_load_file:") != NULL);
    // Null handle guards + anchor slot round-trip.
    hex_asr_shim_free(0);
    hex_asr_shim_set_abort(0, 1);
    hex_asr_shim_stream_reset(0);
    assert(hex_asr_shim_stream_is_active(0) == 0);
    uint64_t meta[1] = {0};
    float pcm[4] = {0};
    assert(hex_asr_shim_transcribe(0, pcm, 4, NULL, 0, 0, 0, NULL, 0, NULL, 0, NULL, 0, NULL, 0, NULL, 0, meta, 1, err, sizeof(err)) == -1);
    assert(meta[0] > 0);
    int32_t counts[3] = {9, 9, 9};
    hex_asr_shim_timing_counts(0, counts, 3);
    assert(counts[0] == 0 && counts[1] == 0 && counts[2] == 0);
    int64_t ms[2] = {0};
    assert(hex_asr_shim_timing_row(0, 0, 0, ms, 2, err, sizeof(err)) == -1);
    hex_asr_shim_anchor_lock();
    assert(hex_asr_shim_anchor_get() == 0);
    hex_asr_shim_anchor_set(12345u);
    assert(hex_asr_shim_anchor_get() == 12345u);
    hex_asr_shim_anchor_set(0);
    hex_asr_shim_anchor_unlock();
}

static BloodDecoderDsp g_test_dsp;
static void *g_test_dl = NULL;

static bool test_save_checkpoint(struct transcribe_parakeet_decode_capture *cap,
                                 int idx, int tok, const float *h, const float *c, int L, int H) {
    cap->on_checkpoint(cap->ctx, idx, tok, h, c, L, H);
    return true;
}

static void load_test_dsp(void) {
    const char *path = getenv("BLOOD_HEX_DSP_DYLIB");
    if (!path || !path[0]) path = ".build/libhex_dsp.dylib";
    g_test_dl = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (!g_test_dl) {
        fprintf(stderr, "host_mac_tests: dlopen(%s) failed: %s\n", path, dlerror());
        abort();
    }
    g_test_dsp = (BloodDecoderDsp){
        .argmax_f32 = dlsym(g_test_dl, "hex_dsp_argmax_f32"),
        .lstm_gates_step = dlsym(g_test_dl, "hex_dsp_lstm_gates_step"),
        .joint_activate_add = dlsym(g_test_dl, "hex_dsp_joint_activate_add"),
        .rnnt_decode_flat = dlsym(g_test_dl, "hex_dsp_rnnt_decode_flat"),
        .quantize_vec_i8 = dlsym(g_test_dl, "hex_dsp_quantize_vec_i8"),
        .quantize_matrix_i8 = dlsym(g_test_dl, "hex_dsp_quantize_matrix_i8"),
        .matvec_i8 = dlsym(g_test_dl, "hex_dsp_matvec_i8"),
        .gemm_i8_batch4 = dlsym(g_test_dl, "hex_dsp_gemm_i8_batch4"),
        .rnnt_i8_open = dlsym(g_test_dl, "hex_dsp_rnnt_i8_open"),
        .rnnt_i8_close = dlsym(g_test_dl, "hex_dsp_rnnt_i8_close"),
        .rnnt_i8_reset = dlsym(g_test_dl, "hex_dsp_rnnt_i8_reset"),
        .rnnt_i8_prepare = dlsym(g_test_dl, "hex_dsp_rnnt_i8_prepare"),
        .rnnt_i8_set_layer = dlsym(g_test_dl, "hex_dsp_rnnt_i8_set_layer"),
        .rnnt_i8_set_joint = dlsym(g_test_dl, "hex_dsp_rnnt_i8_set_joint"),
        .rnnt_i8_decode_proj = dlsym(g_test_dl, "hex_dsp_rnnt_i8_decode_proj"),
        .checkpoint = test_save_checkpoint,
    };
    assert(g_test_dsp.argmax_f32 && g_test_dsp.lstm_gates_step && g_test_dsp.joint_activate_add &&
           g_test_dsp.rnnt_decode_flat && g_test_dsp.quantize_vec_i8 && g_test_dsp.quantize_matrix_i8 &&
           g_test_dsp.matvec_i8 && g_test_dsp.gemm_i8_batch4 && g_test_dsp.rnnt_i8_open &&
           g_test_dsp.rnnt_i8_close && g_test_dsp.rnnt_i8_reset && g_test_dsp.rnnt_i8_prepare &&
           g_test_dsp.rnnt_i8_set_layer && g_test_dsp.rnnt_i8_set_joint && g_test_dsp.rnnt_i8_decode_proj);
}

static void matvec(int cols) {
    // Four-row SDOT blocks plus scalar rows. Allocate exact sizes for ASan red zones.
    int rows = cols == 64 ? 1027 : 7;
    float w[rows * cols], x[cols], ws[rows], bias[rows], out[rows];
    int8_t wq[rows * cols], xq[cols];
    for (int i = 0; i < cols; ++i) x[i] = sinf(0.7f * i + 1);
    for (int r = 0; r < rows; ++r) {
        bias[r] = 0.25f * (r % 7);
        for (int i = 0; i < cols; ++i) w[r * cols + i] = (r % 5) * cosf(i + 0.2f * r);
    }
    uint64_t nr = (uint64_t)rows, nc = (uint64_t)cols;
    assert(g_test_dsp.quantize_matrix_i8(w, nr * nc, NULL, 0, wq, nr * nc, ws, nr, nr, nc, 0) == 0);
    float xs = g_test_dsp.quantize_vec_i8(x, nc, xq, nc, nc);
    assert(g_test_dsp.matvec_i8(wq, nr * nc, ws, nr, xq, nc, xs, bias, nr, out, nr, nr, nc) == 0);
    for (int r = 0; r < rows; ++r) {
        float ref = bias[r];
        int dot = 0;
        for (int i = 0; i < cols; ++i) {
            int k = r * cols + i;
            ref += w[k] * x[i];
            dot += wq[k] * xq[i];
            assert(fabsf(w[k] - ws[r] * wq[k]) <= 0.501f * ws[r]);
            assert(fabsf(x[i] - xs * xq[i]) <= 0.501f * xs);
        }
        assert(fabsf(out[r] - ref) <= 127.5f * cols * ws[r] * xs + 1e-5f);
        assert(fabsf(out[r] - (bias[r] + dot * (ws[r] * xs))) < 1e-5f);
    }
}

static void quantizer_safety(void) {
    float values[3][17] = {{0}, {1, NAN, [16] = NAN}, {INFINITY, [16] = -INFINITY}};
    int8_t q[3][17];
    float scales[3], out[3];
    assert(g_test_dsp.quantize_matrix_i8(&values[0][0], 51, NULL, 0, &q[0][0], 51, scales, 3, 3, 17, 0) == 0);
    assert(scales[0] == 0 && q[1][1] == 0 && q[1][16] == 0);
    assert(g_test_dsp.matvec_i8(&q[0][0], 51, scales, 3, q[0], 17, scales[0], NULL, 0, out, 3, 3, 17) == 0);
    for (int r = 0; r < 3; ++r) assert(isfinite(scales[r]) && out[r] == 0);
}

static void decoder_cache(void) {
    const char *name;
    transcribe_parakeet_decode_hook_fn decode = blood_decoder_configure(&name);
    assert(decode && !strcmp(name, "blood-i8"));
    const float zeros[4] = {0}, one = 1, *layer[] = {zeros};
    float weights[] = {1, 0, 0};
    const int duration = 1;
    struct transcribe_parakeet_decoder_weights_view model = {
        .d_enc = 1, .pred_hidden = 1, .pred_n_layers = 1, .pred_vocab = 2,
        .joint_h = 1, .joint_n = 3, .blank_id = 1, .n_durations = 1, .tdt_durations = &duration,
        .embed_w = zeros, .lstm_Wx = layer, .lstm_Wh = layer, .lstm_b = layer,
        .joint_enc_w = &one, .joint_pred_w = &one, .joint_out_w = weights,
    };
    for (int run = 0; run < 4; ++run) {
        struct transcribe_parakeet_emitted_token token;
        int n = -1;
        if (run == 2) {
            blood_decoder_reset();
            weights[0] = -1; // New model allocated at the very same embedding address.
        }
        assert(decode(&model, &one, 1, NULL, NULL, NULL, 0, &token, 1, &n, NULL, &g_test_dsp) == 0);
        assert(run < 2 ? (n == 1 && token.id == 0) : n == 0);
    }
    blood_decoder_reset();
    blood_decoder_reset();
}

#if defined(__aarch64__)
static void packed_matvec_and_batch_parity(void) {
    const int cases[][3] = {{65, 64, 0}, {129, 16, 1}, {1025, 64, 0}, {256, 640, 1}};
    const bool has_sme2 = blood_has_sme2();
    for (size_t ci = 0; ci < sizeof(cases) / sizeof(cases[0]); ++ci) {
        const int rows = cases[ci][0], ca = cases[ci][1], cat = cases[ci][2];
        const int cols = cat ? (2 * ca) : ca;
        uint64_t nr = (uint64_t)rows, nca = (uint64_t)ca, nc = (uint64_t)cols;
        float *a = malloc((size_t)(nr * nca) * sizeof(float));
        float *b = cat ? malloc((size_t)(nr * nca) * sizeof(float)) : NULL;
        float *bias = malloc((size_t)nr * sizeof(float));
        float *x = malloc((size_t)(4 * nc) * sizeof(float));
        int8_t *wq_ref = malloc((size_t)(nr * nc));
        int8_t *wq_pk  = malloc((size_t)(nr * nc));
        float *ws_ref = malloc((size_t)nr * sizeof(float));
        float *ws_pk  = malloc((size_t)nr * sizeof(float));
        int8_t *xq = malloc((size_t)(4 * nc));
        float *o_ref = malloc((size_t)(4 * nr) * sizeof(float));
        float *o_pk  = malloc((size_t)(4 * nr) * sizeof(float));
        float xs[4];
        assert(a && bias && x && wq_ref && wq_pk && ws_ref && ws_pk && xq && o_ref && o_pk);
        for (int r = 0; r < rows; ++r) {
            bias[r] = 0.1f * (float)((r % 11) - 5);
            for (int c = 0; c < ca; ++c) {
                a[(size_t)r * (size_t)ca + (size_t)c] = sinf(0.13f * (float)r + 0.31f * (float)c) * 0.5f;
                if (b) b[(size_t)r * (size_t)ca + (size_t)c] = cosf(0.19f * (float)r - 0.23f * (float)c) * 0.7f;
            }
        }
        for (int c = 0; c < ca; ++c) { a[c] = 0.0f; if (b) b[c] = 0.0f; }
        a[(size_t)ca + 3] = NAN;
        a[(size_t)2 * (size_t)ca + 5] = INFINITY;
        for (int n = 0; n < 4; ++n) {
            for (int c = 0; c < cols; ++c) x[(size_t)n * (size_t)cols + (size_t)c] = cosf(0.29f * (float)(c + 7 * n));
            xs[n] = g_test_dsp.quantize_vec_i8(x + (size_t)n * (size_t)cols, nc, xq + (size_t)n * (size_t)cols, nc, nc);
        }
        assert(g_test_dsp.quantize_matrix_i8(a, nr * nca, b, b ? nr * nca : 0, wq_ref, nr * nc, ws_ref, nr, nr, nca, 0) == 0);
        assert(g_test_dsp.quantize_matrix_i8(a, nr * nca, b, b ? nr * nca : 0, wq_pk,  nr * nc, ws_pk,  nr, nr, nca, has_sme2 ? 1u : 0u) == 0);
        for (int r = 0; r < rows; ++r) assert(ws_ref[r] == ws_pk[r]);
        if (has_sme2) {
            int aligned = rows & ~63;
            for (int ub = 0; ub < 2; ++ub) {
                const float *bp = ub ? bias : NULL;
                assert(g_test_dsp.matvec_i8(wq_ref, nr * nc, ws_ref, nr, xq, nc, xs[0], bp, bp ? nr : 0, o_ref, nr, nr, nc) == 0);
                blood_sme2_gemv_i8_m64(wq_pk, ws_pk, xq, xs[0], bp, o_pk, aligned, cols);
                for (int r = 0; r < aligned; ++r) {
                    assert(isfinite(o_pk[r]) && fabsf(o_ref[r] - o_pk[r]) < 1e-5f);
                }
            }
        }
        if (rows == 1025 && ca == 64) {
            for (uint64_t nb = 1; nb <= 4; ++nb) {
                assert(g_test_dsp.gemm_i8_batch4(wq_ref, nr * nc, ws_ref, nr, xq, nb * nc, xs, nb, bias, nr, o_pk, nb * nr, nb, nr, nc) == 0);
                for (uint64_t k = 0; k < nb; ++k) {
                    assert(g_test_dsp.matvec_i8(wq_ref, nr * nc, ws_ref, nr, xq + k * nc, nc, xs[k], bias, nr, o_ref + k * nr, nr, nr, nc) == 0);
                }
                for (uint64_t i = 0; i < nb * nr; ++i) assert(o_ref[i] == o_pk[i]);
            }
        }
        free(a); free(b); free(bias); free(x);
        free(wq_ref); free(wq_pk); free(ws_ref); free(ws_pk);
        free(xq); free(o_ref); free(o_pk);
    }
}

static void lstm_gates_accuracy(void) {
    const int hs[] = {19, 640};
    for (size_t hi = 0; hi < 2; ++hi) {
        const int H = hs[hi];
        float g[4 * 640], cp[640], ho[640], co[640];
        for (int i = 0; i < 4 * H; ++i) g[i] = sinf(0.17f * (float)i) * 12.0f;
        for (int i = 0; i < H; ++i) cp[i] = cosf(0.11f * (float)i) * 3.0f;
        g[0] = 100.0f; g[1] = -100.0f; g[2] = INFINITY; g[3] = -INFINITY;
        g[2 * H + 0] = 1e-6f; g[2 * H + 1] = -1e-6f; g[2 * H + 2] = -0.0f; g[2 * H + 3] = 50.0f;
        g[2 * H + 4] = -50.0f; g[2 * H + 5] = INFINITY; g[2 * H + 6] = -INFINITY;
        assert(g_test_dsp.lstm_gates_step(g, (uint64_t)(4 * H), cp, (uint64_t)H, (uint64_t)H, ho, (uint64_t)H, co, (uint64_t)H) == 0);
        for (int i = 0; i < H; ++i) {
            double di = g[i], df = g[H + i], dg = g[2 * H + i], do_ = g[3 * H + i];
            double vi = di >= 0.0 ? 1.0 / (1.0 + exp(-di)) : exp(di) / (1.0 + exp(di));
            double vf = df >= 0.0 ? 1.0 / (1.0 + exp(-df)) : exp(df) / (1.0 + exp(df));
            double vg = tanh(dg);
            double vo = do_ >= 0.0 ? 1.0 / (1.0 + exp(-do_)) : exp(do_) / (1.0 + exp(do_));
            double rc = vf * (double)cp[i] + vi * vg;
            double rh = vo * tanh(rc);
            assert(fabsf(co[i] - (float)rc) < 1e-6f);
            assert(fabsf(ho[i] - (float)rh) < 1e-6f);
        }
        g[0] = NAN;
        assert(g_test_dsp.lstm_gates_step(g, (uint64_t)(4 * H), cp, (uint64_t)H, (uint64_t)H, ho, (uint64_t)H, co, (uint64_t)H) == 0);
        assert(isnan(co[0]) && isnan(ho[0]));
    }
}

static void on_ckpt_count(void *ctx, int idx, int tok, const float *h, const float *c, int L, int H) {
    (void)idx; (void)tok; (void)h; (void)c; (void)L; (void)H;
    (*(int *)ctx)++;
}

static void decoder_wx0_and_sos_cache(void) {
    enum { H = 16, L = 2, D = 16, JH = 64, V = 300, T = 6 };
    const int blank = V - 1;
    float *embed = calloc((size_t)V * H, sizeof(float));
    float *wx0 = calloc((size_t)(4 * H) * H, sizeof(float));
    float *wh0 = calloc((size_t)(4 * H) * H, sizeof(float));
    float *b0  = calloc((size_t)(4 * H), sizeof(float));
    float *wx1 = calloc((size_t)(4 * H) * H, sizeof(float));
    float *wh1 = calloc((size_t)(4 * H) * H, sizeof(float));
    float *b1  = calloc((size_t)(4 * H), sizeof(float));
    float *enc_w = calloc((size_t)JH * D, sizeof(float));
    float *pred_w = calloc((size_t)JH * H, sizeof(float));
    float *out_w = calloc((size_t)V * JH, sizeof(float));
    float *enc = calloc((size_t)T * D, sizeof(float));
    assert(embed && wx0 && wh0 && b0 && wx1 && wh1 && b1 && enc_w && pred_w && out_w && enc);
    for (int i = 0; i < V * H; ++i) embed[i] = 0.2f * sinf(0.07f * (float)i);
    for (int i = 0; i < 4 * H * H; ++i) {
        wx0[i] = 0.1f * cosf(0.11f * (float)i);
        wh0[i] = 0.1f * sinf(0.13f * (float)i);
        wx1[i] = 0.1f * sinf(0.17f * (float)i);
        wh1[i] = 0.1f * cosf(0.19f * (float)i);
    }
    for (int i = 0; i < 4 * H; ++i) { b0[i] = 0.05f * (float)((i % 5) - 2); b1[i] = -0.03f * (float)(i % 3); }
    for (int i = 0; i < JH * H; ++i) pred_w[i] = 0.02f * sinf(0.05f * (float)i);
    const int seq[T] = {0, 128, 256, 0, 128, 256};
    for (int t = 0; t < T; ++t) { enc_w[t * D + t] = 5.0f; enc[t * D + t] = 1.0f; out_w[seq[t] * JH + t] = 5.0f; }
    const float *wxs[2] = {wx0, wx1}, *whs[2] = {wh0, wh1}, *bs[2] = {b0, b1};
    struct transcribe_parakeet_decoder_weights_view model = {
        .head_kind = 1, .d_enc = D, .pred_hidden = H, .pred_n_layers = L, .pred_vocab = V,
        .joint_h = JH, .joint_n = V, .blank_id = blank, .tdt_max_symbols = 1,
        .embed_w = embed, .lstm_Wx = wxs, .lstm_Wh = whs, .lstm_b = bs,
        .joint_enc_w = enc_w, .joint_pred_w = pred_w, .joint_out_w = out_w,
    };
    const char *name = NULL;
    transcribe_parakeet_decode_hook_fn decode = blood_decoder_configure(&name);
    struct transcribe_parakeet_emitted_token toks1[16], toks2[16];
    int n1 = 0, n2 = 0;
    assert(decode(&model, enc, T, NULL, NULL, NULL, 0, toks1, 16, &n1, NULL, &g_test_dsp) == 0);
    assert(decode(&model, enc, T, NULL, NULL, NULL, 0, toks2, 16, &n2, NULL, &g_test_dsp) == 0);
    assert(n1 == T && n2 == T);
    for (int t = 0; t < T; ++t) assert(toks1[t].id == seq[t] && toks2[t].id == seq[t]);
    // Streaming state matches a fresh run after reset, and matches the capture/host path.
    float sh1[L * H] = {0}, sc1[L * H] = {0}, sh2[L * H] = {0}, sc2[L * H] = {0};
    int lt1 = -1, lt2 = -1;
    assert(decode(&model, enc, T, sh1, sc1, &lt1, 0, toks1, 16, &n1, NULL, &g_test_dsp) == 0);
    blood_decoder_reset();
    int ckpts = 0;
    float cap_ep[T * JH] = {0};
    struct transcribe_parakeet_decode_capture cap = {
        .out_enc_proj = cap_ep, .token_base = 0, .checkpoint_every = 2,
        .on_checkpoint = on_ckpt_count, .ctx = &ckpts,
    };
    assert(decode(&model, enc, T, sh2, sc2, &lt2, 0, toks2, 16, &n2, &cap, &g_test_dsp) == 0);
    assert(ckpts == 3 && lt1 == lt2 && !memcmp(sh1, sh2, sizeof(sh1)) && !memcmp(sc1, sc2, sizeof(sc1)));
    // Mutating b[0] at the same embed_w pointer must take effect after reset.
    blood_decoder_reset();
    for (int i = 0; i < 4 * H; ++i) b0[i] = 2.0f;
    float sh3[L * H] = {0}, sc3[L * H] = {0};
    int lt3 = -1;
    assert(decode(&model, enc, T, sh3, sc3, &lt3, 0, toks1, 16, &n1, NULL, &g_test_dsp) == 0);
    assert(memcmp(sh1, sh3, sizeof(sh1)) != 0);
    blood_decoder_reset();
    free(embed); free(wx0); free(wh0); free(b0); free(wx1); free(wh1); free(b1);
    free(enc_w); free(pred_w); free(out_w); free(enc);
}
#endif
static void svf_sweep(void) {
    SvfCh s = {0};
    float peak = 0;
    for (int i = 0; i < 48000; ++i) {
        float fc = 20000 - 19660 * (i % 64) / 63.0f;
        svf_set_lp(&s, 48000, fc, 0.707f);
        float y = svf_tick_lp(&s, sinf(i * 0.15f));
        assert(isfinite(y) && fabsf(y) < 3);
        peak = fmaxf(peak, fabsf(y));
    }
    assert(peak > 0.5f);
}

static void svf_safety(void) {
    SvfCh s = {0};
    svf_set_lp(&s, 48000, 340, 0.707f);
    assert(svf_tick_lp(&s, NAN) == 0 && svf_tick_lp(&s, INFINITY) == 0);
    assert(svf_tick_lp(&s, -INFINITY) == 0);
    s.ic1eq = FLT_MIN / 2;
    s.ic2eq = -FLT_MIN / 2;
    svf_tick_lp(&s, 0);
    assert(s.ic1eq == 0 && s.ic2eq == 0);
}

static void meeting_tap_and_mic_tsv(void) {
    uint8_t buf[64];
    uint64_t p = hex_format_mic_app_row(buf, 0, sizeof(buf), 4242, "us.zoom.xos", 11, "zoom.us\tCall\n", 13);
    assert(p == 31);
    assert(!memcmp(buf, "4242\tus.zoom.xos\tzoom.us Call \n", 31));
    // Partial row that doesn't fit leaves offset untouched.
    uint64_t p2 = hex_format_mic_app_row(buf, p, p + 8, 99, "com.tinyspeck.slackmacgap", 25, "Slack", 5);
    assert(p2 == p);
    // Planar stereo + interleaved NaN scrubbing downmix.
    const float l[4] = {0.4f, NAN, -0.6f, INFINITY};
    const float r[4] = {0.2f, 0.5f, 0.2f, -0.4f};
    float mono[4] = {0};
    assert(hex_downmix_tap_float_mono(l, 1, sizeof(l), r, 1, sizeof(r), mono, 4) == 4);
    assert(fabsf(mono[0] - 0.3f) < 1e-6f && fabsf(mono[1] - 0.25f) < 1e-6f);
    assert(fabsf(mono[2] + 0.2f) < 1e-6f && fabsf(mono[3] + 0.2f) < 1e-6f);
    const float il[6] = {1.0f, -1.0f, 0.5f, 0.5f, NAN, 0.4f};
    assert(hex_downmix_tap_float_mono(il, 2, sizeof(il), NULL, 0, 0, mono, 3) == 3);
    assert(fabsf(mono[0]) < 1e-6f && fabsf(mono[1] - 0.5f) < 1e-6f && fabsf(mono[2] - 0.2f) < 1e-6f);
}

int main(void) {
    @autoreleasepool {
        recorder_bundles();
        meeting_tap_and_mic_tsv();
        asr_shim_smoke();
        load_test_dsp();
        quantizer_safety();
        decoder_cache();
#if defined(__aarch64__)
        packed_matvec_and_batch_parity();
        lstm_gates_accuracy();
        decoder_wx0_and_sos_cache();
#endif
        svf_sweep();
        svf_safety();
        const int widths[] = {1, 7, 15, 17, 63, 64, 79, 640};
        size_t count = sizeof(widths) / sizeof(widths[0]);
        for (size_t i = 0; i < count; ++i) matvec(widths[i]);
#if defined(__aarch64__)
        printf("ok: %zu native host cases (ASan + UBSan)\n", count + 10);
#else
        printf("ok: %zu native host cases (ASan + UBSan)\n", count + 7);
#endif
    }
    return 0;
}
