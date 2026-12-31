// Thin macOS host bridge for the Parakeet TDT/RNN-T decoder.
//
// - Encoder projection uses Accelerate `cblas_sgemm` (AMX).
// - Single-thread non-SME2 `blood-i8` (without `capture` checkpoints) delegates the
//   entire stateful greedy decode, weight cache, Wx[0] cache, SOS cache, and `sdot`
//   kernels to pure Blood (`hex_dsp_rnnt_i8_*` in `libs/hex/dsp`).
// - SME2 (Apple M4/M5), multi-thread offline large-vocab (`nt > 1` via GCD over
//   `hex_dsp_matvec_i8`), and `capture != NULL` (Obj-C `@try` checkpoint callback)
//   run the compact host loop below, still calling pure-Blood `hex.dsp` for every
//   quantization, m64xk4 pack, non-SME2 GEMV/GEMM, LSTM gate, joint, and argmax op.
#define ACCELERATE_NEW_LAPACK
#include "blood_parakeet_dec.h"
#include <Accelerate/Accelerate.h>
#include <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef enum {
    HEX_DEC_MODE_BLOOD_I8   = 0,
    HEX_DEC_MODE_BLOOD_SIMD = 1,
    HEX_DEC_MODE_CPP        = 2,
} HexBloodDecMode;

enum {
    WX0_CACHE_SETS  = 128,
    WX0_CACHE_WAYS  = 2,
    WX0_CACHE_SLOTS = WX0_CACHE_SETS * WX0_CACHE_WAYS,
    DECODER_SLOTS   = 3,
};

typedef struct {
    float *enc_proj;
    size_t enc_proj_cap;
    float *pred_proj;
    size_t pred_proj_cap;
    float *lstm_h;
    size_t state_cap;
    bool predictor_ready;
    bool current_second;
    int predictor_token;
    float *gates;
    size_t gates_cap;
    float *joint_hid;
    size_t joint_hid_cap;
    float *logits;
    size_t logits_cap;
    float *probs;
    size_t probs_cap;
    float *xh;
    size_t xh_cap;
    // Cached INT8 weights (used only on SME2 / nt > 1 / capture path).
    const float *cached_wxh_embed;
    size_t flat_wxh_elems;
    bool sme2_packed_lstm;
    bool sme2_packed_out;
    int8_t *flat_wxh_i8;
    float  *flat_wxh_i8_s;
    float  *wh0_i8_s;
    int8_t *pred_w_i8;
    float  *pred_w_i8_s;
    int8_t *out_w_i8;
    float  *out_w_i8_s;
    int8_t *xh_i8;
    size_t  xh_i8_cap;
    int8_t *hid_i8;
    size_t  hid_i8_cap;
    float   *wx0_cache;
    size_t   wx0_cache_cap;
    int32_t  wx0_cache_tag[WX0_CACHE_SLOTS];
    uint8_t  wx0_cache_lru[WX0_CACHE_SETS];
    float   *wx0_tmp;
    size_t   wx0_tmp_cap;
    float   *sos_state;
    size_t   sos_state_cap;
    bool     sos_ready;
    // Cached flat FP32 LSTM weights for `blood-simd` mode.
    const float *cached_embed;
    float *flat_wx;
    float *flat_wh;
    float *flat_b;
    size_t flat_w_elems;
    size_t flat_b_elems;
} HexBloodDecScratch;

static pthread_mutex_t g_mu = PTHREAD_MUTEX_INITIALIZER;
static HexBloodDecScratch g_slots[DECODER_SLOTS];
static HexBloodDecMode g_mode = HEX_DEC_MODE_BLOOD_I8;
static bool g_conf_enabled = false;
static bool g_dec_profile = false;
static int g_i8_threads = 0; // 0: automatic, overridden by BLOOD_HEX_I8_THREADS
static uint64_t g_i8_handle = 0;
static __typeof__(&hex_dsp_rnnt_i8_reset) g_i8_reset_fn = NULL;
static __typeof__(&hex_dsp_rnnt_i8_close) g_i8_close_fn = NULL;

static HexBloodDecScratch *scratch_for(const float *embed) {
    HexBloodDecScratch *free_slot = NULL;
    for (size_t i = 0; i < DECODER_SLOTS; ++i) {
        HexBloodDecScratch *sc = &g_slots[i];
        if (sc->cached_wxh_embed == embed || sc->cached_embed == embed) return sc;
        if (!sc->cached_wxh_embed && !sc->cached_embed) free_slot = sc;
    }
    return free_slot ? free_slot : &g_slots[0];
}

static void reset_wx0_cache(HexBloodDecScratch *sc) {
    for (int i = 0; i < WX0_CACHE_SLOTS; ++i) sc->wx0_cache_tag[i] = -1;
    memset(sc->wx0_cache_lru, 0, sizeof(sc->wx0_cache_lru));
    sc->sos_ready = false;
}

static void free_scratch(HexBloodDecScratch *sc) {
    free(sc->enc_proj);
    free(sc->pred_proj);
    free(sc->lstm_h);
    free(sc->gates);
    free(sc->joint_hid);
    free(sc->logits);
    free(sc->probs);
    free(sc->xh);
    free(sc->flat_wxh_i8);
    free(sc->flat_wxh_i8_s);
    free(sc->wh0_i8_s);
    free(sc->pred_w_i8);
    free(sc->pred_w_i8_s);
    free(sc->out_w_i8);
    free(sc->out_w_i8_s);
    free(sc->xh_i8);
    free(sc->hid_i8);
    free(sc->wx0_cache);
    free(sc->wx0_tmp);
    free(sc->sos_state);
    free(sc->flat_wx);
    free(sc->flat_wh);
    free(sc->flat_b);
    *sc = (HexBloodDecScratch){0};
}

void blood_decoder_reset(void) {
    // A future model can reuse an unloaded model's embedding address.
    pthread_mutex_lock(&g_mu);
    for (size_t i = 0; i < DECODER_SLOTS; ++i) free_scratch(&g_slots[i]);
    if (g_i8_handle != 0 && g_i8_reset_fn) g_i8_reset_fn(g_i8_handle);
    pthread_mutex_unlock(&g_mu);
}

static bool resize_buf(void *slot, size_t count, size_t size) {
    void *old;
    memcpy(&old, slot, sizeof(old));
    if (count > SIZE_MAX / size) return false;
    void *p = realloc(old, count * size);
    if (!p) return false;
    memcpy(slot, &p, sizeof(p));
    return true;
}
#define resize_arr(slot, count) resize_buf((slot), (count), sizeof(**(slot)))

static bool ensure_f32(float **ptr, size_t *cap, size_t need) {
    if (need <= *cap) return true;
    if (need > SIZE_MAX / (2 * sizeof(float))) return false;
    size_t next = need + (need >> 2) + 64u;
    float *p = (float *)realloc(*ptr, next * sizeof(float));
    if (!p) return false;
    *ptr = p;
    *cap = next;
    return true;
}

static hex_dsp_rnnt_config make_cfg(const struct transcribe_parakeet_decoder_weights_view *w) {
    const bool is_tdt = (w->head_kind == 0);
    return (hex_dsp_rnnt_config){
        .head_kind = (uint32_t)w->head_kind,
        .d_enc = (uint32_t)w->d_enc,
        .pred_hidden = (uint32_t)w->pred_hidden,
        .pred_n_layers = (uint32_t)w->pred_n_layers,
        .pred_vocab = (uint32_t)w->pred_vocab,
        .joint_h = (uint32_t)w->joint_h,
        .joint_n = (uint32_t)w->joint_n,
        .blank_id = (uint32_t)w->blank_id,
        .activation = (uint32_t)w->activation,
        .tdt_max_symbols = (uint32_t)w->tdt_max_symbols,
        .tdt_global_budget = (uint32_t)(w->tdt_global_budget ? 1u : 0u),
        .n_durations = (uint32_t)(is_tdt ? w->n_durations : 0),
    };
}

static void project_encoder(const struct transcribe_parakeet_decoder_weights_view *w,
                            const float *enc_out, int T_enc, float *enc_proj) {
    const int jh = w->joint_h, d_enc = w->d_enc;
    cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans,
                T_enc, jh, d_enc,
                1.0f, enc_out, d_enc,
                w->joint_enc_w, d_enc,
                0.0f, enc_proj, jh);
    if (w->joint_enc_b) {
        for (int t = 0; t < T_enc; ++t) {
            float *row = enc_proj + (size_t)t * (size_t)jh;
            vDSP_vadd(row, 1, w->joint_enc_b, 1, row, 1, (vDSP_Length)jh);
        }
    }
}

static float token_confidence_vdsp(const float *logits, int n_cls, float *probs) {
    if (n_cls <= 1) return 1.0f;
    float mx = logits[0];
    vDSP_maxv(logits, 1, &mx, (vDSP_Length)n_cls);
    float neg_mx = -mx;
    vDSP_vsadd(logits, 1, &neg_mx, probs, 1, (vDSP_Length)n_cls);
    int n = n_cls;
    vvexpf(probs, probs, &n);
    float sum_f = 0.0f;
    vDSP_sve(probs, 1, &sum_f, (vDSP_Length)n_cls);
    float inv = sum_f > 0.0f ? (1.0f / sum_f) : 1.0f;
    vDSP_vsmul(probs, 1, &inv, probs, 1, (vDSP_Length)n_cls);
    float *logp = probs + n_cls;
    float eps = 1e-10f;
    vDSP_vsadd(probs, 1, &eps, logp, 1, (vDSP_Length)n_cls);
    vvlogf(logp, logp, &n);
    float neg_ent = 0.0f;
    vDSP_dotpr(probs, 1, logp, 1, &neg_ent, (vDSP_Length)n_cls);
    float max_ent = logf((float)n_cls);
    return max_ent > 0.0f ? (1.0f + neg_ent / max_ent) : 1.0f;
}

static bool quantize_matrix_host(const BloodDecoderDsp *dsp,
                                 const float *src_a, const float *src_b,
                                 int8_t *dst_q, float *dst_s,
                                 int rows, int cols_a, bool pack_sme2) {
    const int total_cols = src_b ? (2 * cols_a) : cols_a;
    const uint32_t pk = (pack_sme2 && (cols_a % 16 == 0) && rows >= 64) ? 1u : 0u;
    const size_t elems = (size_t)rows * (size_t)total_cols;
    if (elems < 262144u || rows < 256) {
        size_t na = (size_t)rows * (size_t)cols_a;
        return dsp->quantize_matrix_i8(src_a, na, src_b, src_b ? na : 0u,
                                       dst_q, elems, dst_s, (uint64_t)rows,
                                       (uint64_t)rows, (uint64_t)cols_a, pk) == 0;
    }
    const int n_panels = (rows + 63) / 64;
    const int workers = n_panels < 6 ? n_panels : 6;
    const int panels_per = (n_panels + workers - 1) / workers;
    __block int32_t bad = 0;
    dispatch_apply((size_t)workers, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^(size_t tid) {
        int r0 = (int)tid * panels_per * 64;
        int r1 = r0 + panels_per * 64;
        if (r1 > rows) r1 = rows;
        if (r0 >= r1) return;
        uint64_t nr = (uint64_t)(r1 - r0);
        uint64_t na = nr * (uint64_t)cols_a;
        uint64_t nq = nr * (uint64_t)total_cols;
        size_t ao = (size_t)r0 * (size_t)cols_a;
        size_t qo = (size_t)r0 * (size_t)total_cols;
        if (dsp->quantize_matrix_i8(src_a + ao, na, src_b ? (src_b + ao) : NULL, src_b ? na : 0u,
                                    dst_q + qo, nq, dst_s + r0, nr,
                                    nr, (uint64_t)cols_a, pk) != 0) {
            __atomic_store_n(&bad, 1, __ATOMIC_RELAXED);
        }
    });
    return bad == 0;
}

static void matvec_i8_host(const BloodDecoderDsp *dsp,
                           const int8_t *Wq, const float *Ws,
                           const int8_t *xq, float xs,
                           const float *bias, float *out,
                           int rows, int cols, int nt, bool sme2_packed) {
    if (xs == 0.0f) {
        if (bias) memcpy(out, bias, (size_t)rows * sizeof(float));
        else memset(out, 0, (size_t)rows * sizeof(float));
        return;
    }
#if defined(__aarch64__)
    if (sme2_packed) {
        int aligned = rows & ~63;
        if (aligned > 0) blood_sme2_gemv_i8_m64(Wq, Ws, xq, xs, bias, out, aligned, cols);
        if (aligned < rows) {
            uint64_t tail = (uint64_t)(rows - aligned);
            size_t wo = (size_t)aligned * (size_t)cols;
            (void)dsp->matvec_i8(Wq + wo, tail * (uint64_t)cols, Ws + aligned, tail,
                                 xq, (uint64_t)cols, xs,
                                 bias ? (bias + aligned) : NULL, bias ? tail : 0u,
                                 out + aligned, tail, tail, (uint64_t)cols);
        }
        return;
    }
#else
    (void)sme2_packed;
#endif
    if (nt <= 1 || rows < 1024) {
        uint64_t nr = (uint64_t)rows, nc = (uint64_t)cols;
        (void)dsp->matvec_i8(Wq, nr * nc, Ws, nr, xq, nc, xs,
                             bias, bias ? nr : 0u, out, nr, nr, nc);
        return;
    }
    int chunk = ((rows / nt) + 3) & ~3;
    dispatch_apply((size_t)nt, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^(size_t tid) {
        int r0 = (int)tid * chunk;
        int r1 = ((int)tid == nt - 1) ? rows : (r0 + chunk);
        if (r1 > rows) r1 = rows;
        if (r0 >= r1) return;
        uint64_t nr = (uint64_t)(r1 - r0), nc = (uint64_t)cols;
        size_t wo = (size_t)r0 * (size_t)cols;
        (void)dsp->matvec_i8(Wq + wo, nr * nc, Ws + r0, nr, xq, nc, xs,
                             bias ? (bias + r0) : NULL, bias ? nr : 0u,
                             out + r0, nr, nr, nc);
    });
}

static bool prepare_host_i8_weights(const BloodDecoderDsp *dsp, HexBloodDecScratch *sc,
                                    const struct transcribe_parakeet_decoder_weights_view *w,
                                    size_t wxh_layer_elems, size_t batch_hid_elems, bool has_sme2) {
    const int L = w->pred_n_layers, H = w->pred_hidden, jh = w->joint_h, jn = w->joint_n;
    const size_t wxh_total = (size_t)L * wxh_layer_elems;
    const size_t half = (size_t)(4 * H) * (size_t)H;
    const bool pack_lstm = has_sme2 && (H % 16 == 0) && (4 * H >= 64) && (jh >= 64);
    const bool pack_out  = has_sme2 && (jh % 16 == 0) && (jn >= 64);
    if (sc->cached_wxh_embed != w->embed_w || sc->flat_wxh_elems != wxh_total ||
        sc->sme2_packed_lstm != pack_lstm || sc->sme2_packed_out != pack_out) {
        sc->cached_wxh_embed = NULL;
        reset_wx0_cache(sc);
        if (!resize_arr(&sc->flat_wxh_i8, wxh_total) ||
            !resize_arr(&sc->flat_wxh_i8_s, (size_t)L * (size_t)(4 * H)) ||
            !resize_arr(&sc->wh0_i8_s, (size_t)(4 * H)) ||
            !resize_arr(&sc->pred_w_i8, (size_t)jh * (size_t)H) ||
            !resize_arr(&sc->pred_w_i8_s, (size_t)jh) ||
            !resize_arr(&sc->out_w_i8, (size_t)jn * (size_t)jh) ||
            !resize_arr(&sc->out_w_i8_s, (size_t)jn)) {
            return false;
        }
        if (!quantize_matrix_host(dsp, w->lstm_Wx[0], NULL, sc->flat_wxh_i8, sc->flat_wxh_i8_s, 4 * H, H, pack_lstm) ||
            !quantize_matrix_host(dsp, w->lstm_Wh[0], NULL, sc->flat_wxh_i8 + half, sc->wh0_i8_s, 4 * H, H, pack_lstm)) {
            return false;
        }
        for (int l = 1; l < L; ++l) {
            if (!quantize_matrix_host(dsp, w->lstm_Wx[l], w->lstm_Wh[l],
                                      sc->flat_wxh_i8 + (size_t)l * wxh_layer_elems,
                                      sc->flat_wxh_i8_s + (size_t)l * (size_t)(4 * H),
                                      4 * H, H, pack_lstm)) {
                return false;
            }
        }
        if (!quantize_matrix_host(dsp, w->joint_pred_w, NULL, sc->pred_w_i8, sc->pred_w_i8_s, jh, H, pack_lstm) ||
            !quantize_matrix_host(dsp, w->joint_out_w, NULL, sc->out_w_i8, sc->out_w_i8_s, jn, jh, pack_out)) {
            return false;
        }
        sc->sme2_packed_lstm = pack_lstm;
        sc->sme2_packed_out = pack_out;
        sc->flat_wxh_elems = wxh_total;
        sc->cached_wxh_embed = w->embed_w;
    }
    if ((size_t)(2 * H) > sc->xh_i8_cap) {
        if (!resize_arr(&sc->xh_i8, (size_t)(2 * H) + 64u)) return false;
        sc->xh_i8_cap = (size_t)(2 * H) + 64u;
    }
    if (batch_hid_elems > sc->hid_i8_cap) {
        if (!resize_arr(&sc->hid_i8, batch_hid_elems + 64u)) return false;
        sc->hid_i8_cap = batch_hid_elems + 64u;
    }
    if (H >= 16 && H <= 4096 && w->pred_vocab > 1) {
        size_t need = (size_t)WX0_CACHE_SLOTS * (size_t)(4 * H);
        if (need > sc->wx0_cache_cap) {
            if (!resize_arr(&sc->wx0_cache, need)) return false;
            sc->wx0_cache_cap = need;
            reset_wx0_cache(sc);
        }
    } else if (!ensure_f32(&sc->wx0_tmp, &sc->wx0_tmp_cap, (size_t)(4 * H))) {
        return false;
    }
    return true;
}

static int decode_blood_i8_direct(
    const BloodDecoderDsp *dsp, HexBloodDecScratch *sc,
    const struct transcribe_parakeet_decoder_weights_view *w,
    const float *enc_out, int T_enc,
    float *io_h, float *io_c, int *io_lt, int frame_offset,
    struct transcribe_parakeet_emitted_token *out_tokens, int max_tokens, int *out_n_tokens
) {
    if (g_i8_handle == 0 || g_i8_reset_fn != dsp->rnnt_i8_reset) {
        if (g_i8_handle != 0 && g_i8_close_fn) g_i8_close_fn(g_i8_handle);
        g_i8_handle = dsp->rnnt_i8_open();
        g_i8_reset_fn = dsp->rnnt_i8_reset;
        g_i8_close_fn = dsp->rnnt_i8_close;
        if (g_i8_handle == 0) return -1;
    }
    const int L = w->pred_n_layers, H = w->pred_hidden, jh = w->joint_h, jn = w->joint_n;
    const bool is_tdt = (w->head_kind == 0);
    const hex_dsp_rnnt_config cfg = make_cfg(w);
    const uint64_t key = (uint64_t)(uintptr_t)w->embed_w;
    uint64_t t0 = g_dec_profile ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : 0;
    int32_t pr = dsp->rnnt_i8_prepare(g_i8_handle, key, &cfg);
    if (pr < 0) return -1;
    if (pr == 0) {
        uint64_t half = (uint64_t)(4 * H) * (uint64_t)H;
        for (int l = 0; l < L; ++l) {
            if (dsp->rnnt_i8_set_layer(g_i8_handle, key, (uint64_t)l,
                                       w->lstm_Wx[l], half, w->lstm_Wh[l], half,
                                       w->lstm_b[l], (uint64_t)(4 * H)) != 0) return -1;
        }
        if (dsp->rnnt_i8_set_joint(g_i8_handle, key,
                                   w->joint_pred_w, (uint64_t)jh * (uint64_t)H,
                                   w->joint_pred_b, w->joint_pred_b ? (uint64_t)jh : 0u,
                                   w->joint_out_w, (uint64_t)jn * (uint64_t)jh,
                                   w->joint_out_b, w->joint_out_b ? (uint64_t)jn : 0u) != 0) return -1;
    }
    if (!ensure_f32(&sc->enc_proj, &sc->enc_proj_cap, (size_t)T_enc * (size_t)jh)) return -1;
    uint64_t t1 = g_dec_profile ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : 0;
    project_encoder(w, enc_out, T_enc, sc->enc_proj);
    uint64_t t2 = g_dec_profile ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : 0;
    const bool streaming = io_h && io_c && io_lt;
    int32_t dummy = -1;
    uint64_t slen = streaming ? (uint64_t)L * (uint64_t)H : 0u;
    int64_t emitted = dsp->rnnt_i8_decode_proj(
        g_i8_handle, key, &cfg,
        w->embed_w, (uint64_t)w->pred_vocab * (uint64_t)H,
        is_tdt ? w->tdt_durations : NULL, (uint64_t)(is_tdt ? w->n_durations : 0),
        sc->enc_proj, (uint64_t)T_enc * (uint64_t)jh, (uint64_t)T_enc,
        streaming ? 1u : 0u, g_conf_enabled ? 1u : 0u, (int32_t)frame_offset,
        io_h, slen, io_c, slen, streaming ? (int32_t *)io_lt : &dummy, 1u,
        (hex_dsp_rnnt_token *)out_tokens, (uint64_t)max_tokens);
    if (emitted < 0) return -1;
    if (g_dec_profile) {
        uint64_t t3 = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
        fprintf(stderr, "[blood-dec] T=%d emit=%lld path=blood-i8 prep_us=%llu enc_proj_us=%llu decode_us=%llu\n",
                T_enc, (long long)emitted,
                (unsigned long long)((t1 - t0) / 1000uLL),
                (unsigned long long)((t2 - t1) / 1000uLL),
                (unsigned long long)((t3 - t2) / 1000uLL));
    }
    *out_n_tokens = (int)emitted;
    return 0;
}

static int decode_locked(
    const struct transcribe_parakeet_decoder_weights_view *w,
    const float *enc_out, int T_enc,
    float *io_lstm_h, float *io_lstm_c, int *io_last_token, int frame_offset,
    struct transcribe_parakeet_emitted_token *out_tokens, int max_tokens, int *out_n_tokens,
    struct transcribe_parakeet_decode_capture *capture, void *user_data
) {
    const BloodDecoderDsp *dsp = user_data;
    if (!dsp || !w || !enc_out || !out_tokens || !out_n_tokens || T_enc <= 0 || max_tokens <= 0) return -1;
    if (w->head_kind != 0 && w->head_kind != 1) return -1;
    if (w->d_enc <= 0 || w->pred_vocab <= 0 || w->pred_n_layers <= 0 ||
        w->pred_hidden <= 0 || w->joint_h <= 0 || w->joint_n <= 0) return -1;
    const int L = w->pred_n_layers, H = w->pred_hidden, d_enc = w->d_enc;
    const int jh = w->joint_h, jn = w->joint_n, n_cls = w->pred_vocab, n_dur = w->n_durations;
    const bool is_tdt = (w->head_kind == 0);
    if (is_tdt && (n_dur <= 0 || !w->tdt_durations || n_cls + n_dur > jn)) return -1;
    if (!is_tdt && n_cls > jn) return -1;

    HexBloodDecScratch *sc = scratch_for(w->embed_w);
    if (g_mode == HEX_DEC_MODE_BLOOD_SIMD && capture == NULL) {
        size_t lw = (size_t)4 * (size_t)H * (size_t)H, lb = (size_t)4 * (size_t)H;
        size_t tw = (size_t)L * lw, tb = (size_t)L * lb;
        if (sc->cached_embed != w->embed_w || sc->flat_w_elems != tw || sc->flat_b_elems != tb) {
            sc->cached_embed = NULL;
            if (!resize_arr(&sc->flat_wx, tw) || !resize_arr(&sc->flat_wh, tw) || !resize_arr(&sc->flat_b, tb)) return -1;
            for (int l = 0; l < L; ++l) {
                memcpy(sc->flat_wx + (size_t)l * lw, w->lstm_Wx[l], lw * sizeof(float));
                memcpy(sc->flat_wh + (size_t)l * lw, w->lstm_Wh[l], lw * sizeof(float));
                memcpy(sc->flat_b  + (size_t)l * lb, w->lstm_b[l],  lb * sizeof(float));
            }
            sc->flat_w_elems = tw;
            sc->flat_b_elems = tb;
            sc->cached_embed = w->embed_w;
        }
        hex_dsp_rnnt_config cfg = make_cfg(w);
        int32_t dummy = -1;
        bool streaming = io_lstm_h && io_lstm_c && io_last_token;
        uint64_t slen = (io_lstm_h && io_lstm_c) ? (uint64_t)L * (uint64_t)H : 0u;
        int64_t emitted = dsp->rnnt_decode_flat(
            &cfg, w->embed_w, (uint64_t)n_cls * (uint64_t)H,
            sc->flat_wx, tw, sc->flat_wh, tw, sc->flat_b, tb,
            w->joint_enc_w, (uint64_t)jh * (uint64_t)d_enc, w->joint_enc_b, w->joint_enc_b ? (uint64_t)jh : 0u,
            w->joint_pred_w, (uint64_t)jh * (uint64_t)H, w->joint_pred_b, w->joint_pred_b ? (uint64_t)jh : 0u,
            w->joint_out_w, (uint64_t)jn * (uint64_t)jh, w->joint_out_b, w->joint_out_b ? (uint64_t)jn : 0u,
            is_tdt ? w->tdt_durations : NULL, (uint64_t)(is_tdt ? n_dur : 0),
            enc_out, (uint64_t)T_enc * (uint64_t)d_enc, (uint64_t)T_enc,
            streaming ? 1u : 0u, (int32_t)frame_offset,
            io_lstm_h, slen, io_lstm_c, slen, io_last_token ? (int32_t *)io_last_token : &dummy, 1u,
            (hex_dsp_rnnt_token *)out_tokens, (uint64_t)max_tokens);
        if (emitted < 0) return -1;
        *out_n_tokens = (int)emitted;
        return 0;
    }

    const bool streaming = io_lstm_h && io_lstm_c && io_last_token;
#if defined(__aarch64__)
    const bool use_sme2 = blood_has_sme2();
#else
    const bool use_sme2 = false;
#endif
    // SME2 saturates L2 on one P-core. On M1-M3 NEON SDOT, 2 GCD workers pay off on
    // long offline large-vocab runs (jn >= 4096); 1T pure-Blood wins on smaller vocabs.
    const int nt = g_i8_threads ? g_i8_threads
                                : (!use_sme2 && !streaming && T_enc >= 256 && jn >= 4096 ? 2 : 1);
    if (!use_sme2 && capture == NULL && nt == 1) {
        return decode_blood_i8_direct(dsp, sc, w, enc_out, T_enc,
                                      io_lstm_h, io_lstm_c, io_last_token, frame_offset,
                                      out_tokens, max_tokens, out_n_tokens);
    }

    const size_t state_elems = (size_t)L * (size_t)H;
    const int kBatch = (is_tdt || use_sme2) ? 1 : 4;
    const size_t batch_hid = (size_t)kBatch * (size_t)jh;
    const size_t batch_log = (size_t)kBatch * (size_t)jn;
    if (!ensure_f32(&sc->xh, &sc->xh_cap, (size_t)2 * (size_t)H) ||
        !ensure_f32(&sc->enc_proj, &sc->enc_proj_cap, (size_t)T_enc * (size_t)jh) ||
        !ensure_f32(&sc->pred_proj, &sc->pred_proj_cap, (size_t)jh) ||
        !ensure_f32(&sc->lstm_h, &sc->state_cap, state_elems * 4u) ||
        !ensure_f32(&sc->gates, &sc->gates_cap, (size_t)4 * (size_t)H) ||
        !ensure_f32(&sc->joint_hid, &sc->joint_hid_cap, batch_hid) ||
        !ensure_f32(&sc->logits, &sc->logits_cap, batch_log) ||
        !ensure_f32(&sc->probs, &sc->probs_cap, (size_t)n_cls * 2u)) {
        return -1;
    }

    bool reuse = streaming && sc->predictor_ready && sc->cached_wxh_embed == w->embed_w &&
                 sc->predictor_token == *io_last_token;
    sc->predictor_ready = false;
    float *cur_h = sc->lstm_h, *cur_c = sc->lstm_h + state_elems;
    float *next_h = sc->lstm_h + state_elems * 2u, *next_c = sc->lstm_h + state_elems * 3u;
    if (reuse && sc->current_second) {
        float *t = cur_h; cur_h = next_h; next_h = t;
        t = cur_c; cur_c = next_c; next_c = t;
    }
    if (reuse) {
        reuse = !memcmp(cur_h, io_lstm_h, state_elems * sizeof(float)) &&
                !memcmp(cur_c, io_lstm_c, state_elems * sizeof(float));
    }
    if (streaming && !reuse) {
        memcpy(cur_h, io_lstm_h, state_elems * sizeof(float));
        memcpy(cur_c, io_lstm_c, state_elems * sizeof(float));
    } else if (!streaming) {
        memset(cur_h, 0, state_elems * sizeof(float));
        memset(cur_c, 0, state_elems * sizeof(float));
    }

    const size_t wxh_layer_elems = (size_t)4 * (size_t)H * (size_t)(2 * H);
    const size_t half_layer = (size_t)(4 * H) * (size_t)H;
    if (!prepare_host_i8_weights(dsp, sc, w, wxh_layer_elems, batch_hid, use_sme2)) return -1;

    project_encoder(w, enc_out, T_enc, sc->enc_proj);
    if (capture && capture->out_enc_proj) {
        memcpy(capture->out_enc_proj, sc->enc_proj, (size_t)T_enc * (size_t)jh * sizeof(float));
    }

    int last_token = streaming ? *io_last_token : -1;
    int step = 0, new_symbols = 0, emitted = 0, iter = 0;
    const int max_iters = 16 * T_enc + 1024;
    bool predictor_dirty = !reuse;
    const size_t sos_elems = state_elems * 2u + (size_t)jh;
    if (!streaming && sc->sos_ready && sc->sos_state_cap >= sos_elems) {
        memcpy(next_h, sc->sos_state, state_elems * sizeof(float));
        memcpy(next_c, sc->sos_state + state_elems, state_elems * sizeof(float));
        memcpy(sc->pred_proj, sc->sos_state + state_elems * 2u, (size_t)jh * sizeof(float));
        predictor_dirty = false;
    }
    const int max_sym = w->tdt_max_symbols > 0 ? w->tdt_max_symbols : 10;
    const bool global_budget = is_tdt && (w->tdt_global_budget != 0);
    int64_t steps_remaining = (int64_t)max_sym * (int64_t)T_enc;
    int batch_base = -1, batch_len = 0;

    while (step < T_enc && iter < max_iters && (!global_budget || steps_remaining > 0)) {
        ++iter;
        if (predictor_dirty) {
            const float *x_in = (last_token >= 0 && last_token < n_cls)
                ? (w->embed_w + (size_t)last_token * (size_t)H) : NULL;
            const bool is_offline_sos = (!streaming && emitted == 0 && last_token < 0);
            for (int l = 0; l < L; ++l) {
                const float *h_prev = cur_h + (size_t)l * (size_t)H;
                const float *c_prev = cur_c + (size_t)l * (size_t)H;
                float *h_out = next_h + (size_t)l * (size_t)H;
                float *c_out = next_c + (size_t)l * (size_t)H;
                if (l == 0) {
                    const float *bias0 = w->lstm_b[0];
                    if (x_in) {
                        const size_t ge = (size_t)(4 * H);
                        float *dst = sc->wx0_tmp;
                        bool hit = false;
                        if (sc->wx0_cache && sc->wx0_cache_cap >= (size_t)WX0_CACHE_SLOTS * ge) {
                            uint32_t set = (uint32_t)last_token & (WX0_CACHE_SETS - 1u);
                            int s0 = (int)(set * WX0_CACHE_WAYS);
                            if (sc->wx0_cache_tag[s0] == last_token) {
                                dst = sc->wx0_cache + (size_t)s0 * ge;
                                sc->wx0_cache_lru[set] = 1;
                                hit = true;
                            } else if (sc->wx0_cache_tag[s0 + 1] == last_token) {
                                dst = sc->wx0_cache + (size_t)(s0 + 1) * ge;
                                sc->wx0_cache_lru[set] = 0;
                                hit = true;
                            } else {
                                int way = (sc->wx0_cache_tag[s0] < 0) ? 0
                                        : (sc->wx0_cache_tag[s0 + 1] < 0) ? 1
                                        : (int)sc->wx0_cache_lru[set];
                                sc->wx0_cache_tag[s0 + way] = last_token;
                                sc->wx0_cache_lru[set] = (uint8_t)(way ^ 1);
                                dst = sc->wx0_cache + (size_t)(s0 + way) * ge;
                            }
                        }
                        if (!hit) {
                            float es = dsp->quantize_vec_i8(x_in, (uint64_t)H, sc->xh_i8, (uint64_t)H, (uint64_t)H);
                            matvec_i8_host(dsp, sc->flat_wxh_i8, sc->flat_wxh_i8_s,
                                           sc->xh_i8, es, w->lstm_b[0], dst, 4 * H, H, nt, sc->sme2_packed_lstm);
                        }
                        bias0 = dst;
                    }
                    float hs = is_offline_sos ? 0.0f
                             : dsp->quantize_vec_i8(h_prev, (uint64_t)H, sc->xh_i8, (uint64_t)H, (uint64_t)H);
                    matvec_i8_host(dsp, sc->flat_wxh_i8 + half_layer, sc->wh0_i8_s,
                                   sc->xh_i8, hs, bias0, sc->gates, 4 * H, H, nt, sc->sme2_packed_lstm);
                } else {
                    memcpy(sc->xh, x_in, (size_t)H * sizeof(float));
                    memcpy(sc->xh + H, h_prev, (size_t)H * sizeof(float));
                    float xs = dsp->quantize_vec_i8(sc->xh, (uint64_t)(2 * H), sc->xh_i8, (uint64_t)(2 * H), (uint64_t)(2 * H));
                    matvec_i8_host(dsp, sc->flat_wxh_i8 + (size_t)l * wxh_layer_elems,
                                   sc->flat_wxh_i8_s + (size_t)l * (size_t)(4 * H),
                                   sc->xh_i8, xs, w->lstm_b[l], sc->gates, 4 * H, 2 * H, nt, sc->sme2_packed_lstm);
                }
                if (dsp->lstm_gates_step(sc->gates, (uint64_t)(4 * H), c_prev, (uint64_t)H, (uint64_t)H,
                                         h_out, (uint64_t)H, c_out, (uint64_t)H) != 0) return -1;
                x_in = h_out;
            }
            float xs = dsp->quantize_vec_i8(x_in, (uint64_t)H, sc->xh_i8, (uint64_t)H, (uint64_t)H);
            matvec_i8_host(dsp, sc->pred_w_i8, sc->pred_w_i8_s, sc->xh_i8, xs,
                           w->joint_pred_b, sc->pred_proj, jh, H, nt, sc->sme2_packed_lstm);
            if (is_offline_sos && ensure_f32(&sc->sos_state, &sc->sos_state_cap, sos_elems)) {
                memcpy(sc->sos_state, next_h, state_elems * sizeof(float));
                memcpy(sc->sos_state + state_elems, next_c, state_elems * sizeof(float));
                memcpy(sc->sos_state + state_elems * 2u, sc->pred_proj, (size_t)jh * sizeof(float));
                sc->sos_ready = true;
            }
            predictor_dirty = false;
            batch_len = 0;
        }

        if (step < batch_base || step >= batch_base + batch_len) {
            int rem = T_enc - step;
            int nb = rem < kBatch ? rem : kBatch;
            float hs[4];
            for (int b = 0; b < nb; ++b) {
                const float *er = sc->enc_proj + (size_t)(step + b) * (size_t)jh;
                float *hr = sc->joint_hid + (size_t)b * (size_t)jh;
                if (dsp->joint_activate_add(er, (uint64_t)jh, sc->pred_proj, (uint64_t)jh,
                                            (uint64_t)jh, (uint32_t)w->activation, hr, (uint64_t)jh) != 0) return -1;
                hs[b] = dsp->quantize_vec_i8(hr, (uint64_t)jh, sc->hid_i8 + (size_t)b * (size_t)jh, (uint64_t)jh, (uint64_t)jh);
            }
            if (nb == 1 || sc->sme2_packed_out) {
                for (int b = 0; b < nb; ++b) {
                    matvec_i8_host(dsp, sc->out_w_i8, sc->out_w_i8_s,
                                   sc->hid_i8 + (size_t)b * (size_t)jh, hs[b],
                                   w->joint_out_b, sc->logits + (size_t)b * (size_t)jn,
                                   jn, jh, nt, sc->sme2_packed_out);
                }
            } else {
                if (dsp->gemm_i8_batch4(sc->out_w_i8, (uint64_t)jn * (uint64_t)jh,
                                        sc->out_w_i8_s, (uint64_t)jn,
                                        sc->hid_i8, (uint64_t)nb * (uint64_t)jh,
                                        hs, (uint64_t)nb,
                                        w->joint_out_b, w->joint_out_b ? (uint64_t)jn : 0u,
                                        sc->logits, (uint64_t)nb * (uint64_t)jn,
                                        (uint64_t)nb, (uint64_t)jn, (uint64_t)jh) != 0) return -1;
            }
            batch_base = step;
            batch_len = nb;
        }

        const float *cur_logits = sc->logits + (size_t)(step - batch_base) * (size_t)jn;
        int64_t pt64 = dsp->argmax_f32(cur_logits, (uint64_t)n_cls);
        if (pt64 < 0) return -1;
        int pred_token = (int)pt64;
        bool is_blank = (pred_token == w->blank_id);
        int duration = 1;
        if (is_tdt) {
            int64_t di = dsp->argmax_f32(cur_logits + n_cls, (uint64_t)n_dur);
            if (di < 0 || di >= n_dur) return -1;
            duration = w->tdt_durations[di];
        }
        if (!is_blank) {
            if (emitted >= max_tokens) return -1;
            if (capture && capture->on_checkpoint && capture->checkpoint_every > 0 &&
                ((capture->token_base + emitted) % capture->checkpoint_every) == 0) {
                if (!dsp->checkpoint || !dsp->checkpoint(capture, capture->token_base + emitted,
                                                         last_token, cur_h, cur_c, L, H)) return -1;
            }
            out_tokens[emitted].id = pred_token;
            out_tokens[emitted].step_at_emit = step + frame_offset;
            out_tokens[emitted].duration_frames = is_tdt ? duration : 1;
            out_tokens[emitted].p = (capture || g_conf_enabled)
                ? token_confidence_vdsp(cur_logits, n_cls, sc->probs) : 1.0f;
            ++emitted;
            last_token = pred_token;
            float *th = cur_h; cur_h = next_h; next_h = th;
            float *tc = cur_c; cur_c = next_c; next_c = tc;
            predictor_dirty = true;
        }
        if (!is_tdt) {
            if (is_blank) { step += 1; new_symbols = 0; }
            else if (++new_symbols >= max_sym && w->tdt_max_symbols > 0) { step += 1; new_symbols = 0; }
        } else if (global_budget) {
            step += (is_blank && duration == 0) ? 1 : duration;
            --steps_remaining;
        } else {
            step += duration;
            new_symbols += 1;
            if (duration != 0) new_symbols = 0;
            else if (w->tdt_max_symbols > 0 && new_symbols >= w->tdt_max_symbols) { step += 1; new_symbols = 0; }
            else if (is_blank && w->tdt_max_symbols > 0) {
                int skip = w->tdt_max_symbols - new_symbols;
                if (skip > 0 && iter + skip < max_iters) { iter += skip; step += 1; new_symbols = 0; }
            }
        }
    }

    if (step < T_enc && iter >= max_iters) return -1;
    if (streaming) {
        memcpy(io_lstm_h, cur_h, state_elems * sizeof(float));
        memcpy(io_lstm_c, cur_c, state_elems * sizeof(float));
        *io_last_token = last_token;
        sc->predictor_token = last_token;
        sc->current_second = cur_h != sc->lstm_h;
        sc->predictor_ready = !predictor_dirty;
    }
    *out_n_tokens = emitted;
    return 0;
}

static int blood_parakeet_decode_hook(
    const struct transcribe_parakeet_decoder_weights_view *w,
    const float *enc_out, int T_enc,
    float *io_lstm_h, float *io_lstm_c, int *io_last_token, int frame_offset,
    struct transcribe_parakeet_emitted_token *out_tokens, int max_tokens, int *out_n_tokens,
    struct transcribe_parakeet_decode_capture *capture, void *user_data
) {
    pthread_mutex_lock(&g_mu);
    int r = decode_locked(w, enc_out, T_enc, io_lstm_h, io_lstm_c, io_last_token,
                          frame_offset, out_tokens, max_tokens, out_n_tokens, capture, user_data);
    pthread_mutex_unlock(&g_mu);
    return r;
}

transcribe_parakeet_decode_hook_fn blood_decoder_configure(const char **name) {
    const char *conf_env = getenv("BLOOD_HEX_CONFIDENCE");
    g_conf_enabled = (conf_env && strcmp(conf_env, "1") == 0);
    const char *it_env = getenv("BLOOD_HEX_I8_THREADS");
    g_i8_threads = 0;
    if (it_env && it_env[0] != '\0') {
        int v = atoi(it_env);
        if (v >= 1 && v <= 8) g_i8_threads = v;
    }
    const char *prof_env = getenv("BLOOD_HEX_DEC_PROFILE");
    g_dec_profile = (prof_env && strcmp(prof_env, "1") == 0);
    const char *dec_env = getenv("BLOOD_HEX_DECODER");
    if (dec_env && strcmp(dec_env, "cpp") == 0) g_mode = HEX_DEC_MODE_CPP;
    else if (dec_env && strcmp(dec_env, "blood-simd") == 0) g_mode = HEX_DEC_MODE_BLOOD_SIMD;
    else g_mode = HEX_DEC_MODE_BLOOD_I8;
    *name = g_mode == HEX_DEC_MODE_CPP ? "cpp"
          : g_mode == HEX_DEC_MODE_BLOOD_SIMD ? "blood-simd" : "blood-i8";
    return g_mode == HEX_DEC_MODE_CPP ? NULL : blood_parakeet_decode_hook;
}