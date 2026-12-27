// Scratch slots, weight packing, reset and confidence for the native Parakeet decoder.
#include "blood_parakeet_internal.h"
#include <Accelerate/Accelerate.h>
#include <math.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

pthread_mutex_t g_blood_dec_mu = PTHREAD_MUTEX_INITIALIZER;
HexBloodDecScratch g_blood_dec[DECODER_SLOTS];
HexBloodDecScratch *scratch_for(const float *embed) {
    HexBloodDecScratch *free_slot = NULL;
    for (size_t i = 0; i < DECODER_SLOTS; i++) {
        HexBloodDecScratch *sc = &g_blood_dec[i];
        if (sc->cached_wxh_embed == embed || sc->cached_embed == embed) return sc;
        if (!sc->cached_wxh_embed && !sc->cached_embed) free_slot = sc;
    }
    return free_slot ? free_slot : &g_blood_dec[0];
}
HexBloodDecMode g_blood_dec_mode = HEX_DEC_MODE_BLOOD_I8; // Matches blood_decoder_configure's default.
bool g_blood_conf_enabled = false;
bool g_blood_dec_profile = false;
int g_blood_i8_threads = 0; // 0: automatic, overridden by BLOOD_HEX_I8_THREADS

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
    free(sc->x_zero);
    free(sc->probs);
    free(sc->xh);
    free(sc->flat_wxh);
    free(sc->flat_wxh_f16);
    free(sc->pred_w_f16);
    free(sc->out_w_f16);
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
    pthread_mutex_lock(&g_blood_dec_mu);
    for (size_t i = 0; i < DECODER_SLOTS; i++) free_scratch(&g_blood_dec[i]);
    pthread_mutex_unlock(&g_blood_dec_mu);
}

// Commit each successful realloc immediately. A later allocation may fail; the old
// address of a moved allocation must never survive in the model cache.
bool resize_decoder_buffer(void *slot, size_t count, size_t size) {
    void *old;
    memcpy(&old, slot, sizeof(old));
    if (count > SIZE_MAX / size) return false;
    void *p = realloc(old, count * size);
    if (!p) return false;
    memcpy(slot, &p, sizeof(p));
    return true;
}

bool ensure_f32_buf(float **ptr, size_t *cap, size_t need) {
    if (need <= *cap) return true;
    if (need > SIZE_MAX / (2 * sizeof(float))) return false;
    size_t next = need + (need >> 2) + 64u;
    float *p = (float *)realloc(*ptr, next * sizeof(float));
    if (!p) return false;
    *ptr = p;
    *cap = next;
    return true;
}

float blood_token_confidence(const float *logits, int n_cls, float *probs) {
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
    // Use probs[n_cls..2*n_cls) as log scratch for vectorized entropy = -dot(p, log(p + 1e-10)).
    float *logp = probs + n_cls;
    float eps = 1e-10f;
    vDSP_vsadd(probs, 1, &eps, logp, 1, (vDSP_Length)n_cls);
    vvlogf(logp, logp, &n);
    float neg_ent = 0.0f;
    vDSP_dotpr(probs, 1, logp, 1, &neg_ent, (vDSP_Length)n_cls);
    float max_ent = logf((float)n_cls);
    return max_ent > 0.0f ? (1.0f + neg_ent / max_ent) : 1.0f;
}

// The embedding address identifies a live model. Model teardown invalidates
// this cache before the allocator can recycle that address.
bool prepare_weights(HexBloodDecScratch *sc,
                     const struct transcribe_parakeet_decoder_weights_view *w,
                     size_t wxh_layer_elems, size_t batch_hid_elems) {
    const int L = w->pred_n_layers, H = w->pred_hidden;
    const size_t wxh_total_elems = (size_t)L * wxh_layer_elems;
#if defined(__aarch64__)
    const int jh = w->joint_h, jn = w->joint_n;
    const size_t pred_w_elems = (size_t)jh * (size_t)H;
    const size_t out_w_elems  = (size_t)jn * (size_t)jh;
    const size_t half_layer   = (size_t)(4 * H) * (size_t)H;
#endif
    if (sc->cached_wxh_embed != w->embed_w ||
        sc->flat_wxh_elems != wxh_total_elems ||
        sc->cached_wxh_mode != g_blood_dec_mode) {
        sc->cached_wxh_embed = NULL;
        sc->sme2_packed_lstm = false;
        sc->sme2_packed_out = false;
        reset_wx0_cache(sc);
#if defined(__aarch64__)
        if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_I8) {
            if (!resize_weights(&sc->flat_wxh_i8, wxh_total_elems) ||
                !resize_weights(&sc->flat_wxh_i8_s, (size_t)L * (size_t)(4 * H)) ||
                !resize_weights(&sc->wh0_i8_s, (size_t)(4 * H)) ||
                !resize_weights(&sc->pred_w_i8, pred_w_elems) ||
                !resize_weights(&sc->pred_w_i8_s, (size_t)jh) ||
                !resize_weights(&sc->out_w_i8, out_w_elems) ||
                !resize_weights(&sc->out_w_i8_s, (size_t)jn)) {
                return false;
            }
            const bool has_sme2 = blood_has_sme2();
            const bool pack_lstm = has_sme2 && (H % 16 == 0) && (4 * H >= 64) && (jh >= 64);
            const bool pack_out  = has_sme2 && (jh % 16 == 0) && (jn >= 64);
            // Split layer 0 into Wx[0] and Wh[0] so `Wx[0] @ embed[tok] + b[0]` can be
            // cached per emitted token (and skipped on SOS) while keeping the same RAM footprint.
            blood_quantize_matrix_i8(w->lstm_Wx[0], NULL,
                                     sc->flat_wxh_i8, sc->flat_wxh_i8_s,
                                     4 * H, H, pack_lstm, true);
            blood_quantize_matrix_i8(w->lstm_Wh[0], NULL,
                                     sc->flat_wxh_i8 + half_layer, sc->wh0_i8_s,
                                     4 * H, H, pack_lstm, true);
            // Layers 1..L-1 keep concatenated [Wx | Wh] with one shared row scale, quantized
            // directly from both source matrices without an intermediate memcpy.
            for (int l = 1; l < L; ++l) {
                blood_quantize_matrix_i8(
                    w->lstm_Wx[l], w->lstm_Wh[l],
                    sc->flat_wxh_i8 + (size_t)l * wxh_layer_elems,
                    sc->flat_wxh_i8_s + (size_t)l * (size_t)(4 * H),
                    4 * H, H, pack_lstm, true);
            }
            blood_quantize_matrix_i8(w->joint_pred_w, NULL,
                                     sc->pred_w_i8, sc->pred_w_i8_s,
                                     jh, H, pack_lstm, true);
            blood_quantize_matrix_i8(w->joint_out_w, NULL,
                                     sc->out_w_i8, sc->out_w_i8_s,
                                     jn, jh, pack_out, true);
            sc->sme2_packed_lstm = pack_lstm;
            sc->sme2_packed_out = pack_out;
        } else
#endif
        {
            if (!resize_weights(&sc->flat_wxh, wxh_total_elems)) return false;
            for (int l = 0; l < L; ++l) {
                float *dst = sc->flat_wxh + (size_t)l * wxh_layer_elems;
                for (int r = 0; r < 4 * H; ++r) {
                    memcpy(dst + (size_t)r * (size_t)(2 * H), w->lstm_Wx[l] + (size_t)r * (size_t)H, (size_t)H * sizeof(float));
                    memcpy(dst + (size_t)r * (size_t)(2 * H) + (size_t)H, w->lstm_Wh[l] + (size_t)r * (size_t)H, (size_t)H * sizeof(float));
                }
            }
#if defined(__aarch64__)
            if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_FP16) {
                if (!resize_weights(&sc->flat_wxh_f16, wxh_total_elems) ||
                    !resize_weights(&sc->pred_w_f16, pred_w_elems) ||
                    !resize_weights(&sc->out_w_f16, out_w_elems)) {
                    return false;
                }
                for (size_t i = 0; i < wxh_total_elems; ++i) sc->flat_wxh_f16[i] = (__fp16)sc->flat_wxh[i];
                for (size_t i = 0; i < pred_w_elems; ++i)    sc->pred_w_f16[i]   = (__fp16)w->joint_pred_w[i];
                for (size_t i = 0; i < out_w_elems; ++i)     sc->out_w_f16[i]    = (__fp16)w->joint_out_w[i];
            }
#endif
        }
        sc->flat_wxh_elems = wxh_total_elems;
        sc->cached_wxh_mode = g_blood_dec_mode;
        sc->cached_wxh_embed = w->embed_w;
    }
    if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_I8) {
        if ((size_t)(2 * H) > sc->xh_i8_cap) {
            if (!resize_weights(&sc->xh_i8, (size_t)(2 * H) + 64)) return false;
            sc->xh_i8_cap = (size_t)(2 * H) + 64;
        }
        if (batch_hid_elems > sc->hid_i8_cap) {
            if (!resize_weights(&sc->hid_i8, batch_hid_elems + 64)) return false;
            sc->hid_i8_cap = batch_hid_elems + 64;
        }
#if defined(__aarch64__)
        if (H >= 16 && H <= 4096 && w->pred_vocab > 1) {
            size_t need = (size_t)WX0_CACHE_SLOTS * (size_t)(4 * H);
            if (need > sc->wx0_cache_cap) {
                if (!resize_weights(&sc->wx0_cache, need)) return false;
                sc->wx0_cache_cap = need;
                reset_wx0_cache(sc);
            }
        } else if (!ensure_f32_buf(&sc->wx0_tmp, &sc->wx0_tmp_cap, (size_t)(4 * H))) {
            return false;
        }
#endif
    }
    return true;
}
