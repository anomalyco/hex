// Temporary native Parakeet backend. Move the decoder and packed weights into
// libs/hex_dsp when blood-s55 lowers std.simd.i8x16.sdot to ARM64 SDOT.
// The encoder, model ownership and worker queues remain in transcribe.cpp / host.
#include "blood_parakeet_internal.h"
#include "blood_parakeet_dec.h"
#include <Accelerate/Accelerate.h>
#include <math.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static int decode_locked(
    const struct transcribe_parakeet_decoder_weights_view *w,
    const float *enc_out,
    int T_enc,
    float *io_lstm_h,
    float *io_lstm_c,
    int *io_last_token,
    int frame_offset,
    struct transcribe_parakeet_emitted_token *out_tokens,
    int max_tokens,
    int *out_n_tokens,
    struct transcribe_parakeet_decode_capture *capture,
    void *user_data
) {
    const BloodDecoderDsp *dsp = user_data;
    if (!dsp || !w || !enc_out || !out_tokens || !out_n_tokens || T_enc <= 0 || max_tokens <= 0) return -1;
    if (w->head_kind != 0 && w->head_kind != 1) return -1;
    if (w->d_enc <= 0 || w->pred_vocab <= 0 || w->pred_n_layers <= 0 || w->pred_hidden <= 0 || w->joint_h <= 0 || w->joint_n <= 0) return -1;
    const int L = w->pred_n_layers;
    const int H = w->pred_hidden;
    const int d_enc = w->d_enc;
    const int jh = w->joint_h;
    const int jn = w->joint_n;
    const int n_cls = w->pred_vocab;
    const int n_dur = w->n_durations;
    const bool is_tdt = (w->head_kind == 0);
    if (is_tdt && (n_dur <= 0 || !w->tdt_durations || n_cls + n_dur > jn)) return -1;
    if (!is_tdt && n_cls > jn) return -1;

    HexBloodDecScratch *sc = scratch_for(w->embed_w);

    if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_SIMD && capture == NULL) {
        size_t layer_w = (size_t)4 * (size_t)H * (size_t)H;
        size_t layer_b = (size_t)4 * (size_t)H;
        size_t tot_w = (size_t)L * layer_w;
        size_t tot_b = (size_t)L * layer_b;
        if (sc->cached_embed != w->embed_w || sc->flat_w_elems != tot_w || sc->flat_b_elems != tot_b) {
            sc->cached_embed = NULL;
            if (!resize_weights(&sc->flat_wx, tot_w) ||
                !resize_weights(&sc->flat_wh, tot_w) ||
                !resize_weights(&sc->flat_b, tot_b)) {
                return -1;
            }
            sc->flat_w_elems = tot_w;
            sc->flat_b_elems = tot_b;
            for (int l = 0; l < L; ++l) {
                memcpy(sc->flat_wx + (size_t)l * layer_w, w->lstm_Wx[l], layer_w * sizeof(float));
                memcpy(sc->flat_wh + (size_t)l * layer_w, w->lstm_Wh[l], layer_w * sizeof(float));
                memcpy(sc->flat_b  + (size_t)l * layer_b, w->lstm_b[l],  layer_b * sizeof(float));
            }
            sc->cached_embed = w->embed_w;
        }
        hex_dsp_rnnt_config cfg;
        cfg.head_kind = (uint32_t)w->head_kind;
        cfg.d_enc = (uint32_t)d_enc;
        cfg.pred_hidden = (uint32_t)H;
        cfg.pred_n_layers = (uint32_t)L;
        cfg.pred_vocab = (uint32_t)n_cls;
        cfg.joint_h = (uint32_t)jh;
        cfg.joint_n = (uint32_t)jn;
        cfg.blank_id = (uint32_t)w->blank_id;
        cfg.activation = (uint32_t)w->activation;
        cfg.tdt_max_symbols = (uint32_t)w->tdt_max_symbols;
        cfg.tdt_global_budget = (uint32_t)(w->tdt_global_budget ? 1u : 0u);
        cfg.n_durations = (uint32_t)(is_tdt ? n_dur : 0);
        int32_t dummy_tok = -1;
        int32_t *lt_ptr = io_last_token ? (int32_t *)io_last_token : &dummy_tok;
        uint64_t state_len = (io_lstm_h && io_lstm_c) ? (uint64_t)L * (uint64_t)H : 0uLL;
        int64_t emitted = dsp->rnnt_decode_flat(
            &cfg,
            w->embed_w, (uint64_t)n_cls * (uint64_t)H,
            sc->flat_wx, (uint64_t)tot_w,
            sc->flat_wh, (uint64_t)tot_w,
            sc->flat_b,  (uint64_t)tot_b,
            w->joint_enc_w, (uint64_t)jh * (uint64_t)d_enc,
            w->joint_enc_b, (uint64_t)jh,
            w->joint_pred_w, (uint64_t)jh * (uint64_t)H,
            w->joint_pred_b, (uint64_t)jh,
            w->joint_out_w, (uint64_t)jn * (uint64_t)jh,
            w->joint_out_b, (uint64_t)jn,
            is_tdt ? w->tdt_durations : NULL, (uint64_t)(is_tdt ? n_dur : 0),
            enc_out, (uint64_t)T_enc * (uint64_t)d_enc,
            (uint64_t)T_enc,
            (io_lstm_h && io_lstm_c && io_last_token) ? 1u : 0u,
            (int32_t)frame_offset,
            io_lstm_h, state_len,
            io_lstm_c, state_len,
            lt_ptr, 1uLL,
            (hex_dsp_rnnt_token *)out_tokens, (uint64_t)max_tokens);
        if (emitted < 0) return -1;
        *out_n_tokens = (int)emitted;
        return 0;
    }

    // TDT advances by predicted durations. RNN-T can reuse up to four joint
    // projections across blank frames while the predictor is unchanged.
    const size_t state_elems = (size_t)L * (size_t)H;
#if defined(__aarch64__)
    const bool use_sme2_i8 = (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_I8) && blood_has_sme2();
    // SME2's 4-accumulator single-frame GEMV matches or beats 4-frame speculation
    // once ~34% discarded lookahead frames are accounted for; NEON keeps batch 4.
    const int kBatch = (is_tdt || use_sme2_i8) ? 1 : 4;
#else
    const int kBatch = is_tdt ? 1 : 4;
#endif
    const size_t batch_hid_elems = (size_t)kBatch * (size_t)jh;
    const size_t batch_log_elems = (size_t)kBatch * (size_t)jn;
    if (!ensure_f32_buf(&sc->xh, &sc->xh_cap, (size_t)2 * (size_t)H) ||
        !ensure_f32_buf(&sc->enc_proj, &sc->enc_proj_cap, (size_t)T_enc * (size_t)jh) ||
        !ensure_f32_buf(&sc->pred_proj, &sc->pred_proj_cap, (size_t)jh) ||
        !ensure_f32_buf(&sc->lstm_h, &sc->state_cap, state_elems * 4u) ||
        !ensure_f32_buf(&sc->gates, &sc->gates_cap, (size_t)4 * (size_t)H) ||
        !ensure_f32_buf(&sc->joint_hid, &sc->joint_hid_cap, batch_hid_elems) ||
        !ensure_f32_buf(&sc->logits, &sc->logits_cap, batch_log_elems) ||
        !ensure_f32_buf(&sc->x_zero, &sc->x_zero_cap, (size_t)H) ||
        !ensure_f32_buf(&sc->probs, &sc->probs_cap, (size_t)n_cls * 2u)) {
        return -1;
    }
    // Slice all 4 LSTM state buffers (h, c, next_h, next_c) from one contiguous buffer (0 reallocs!).
    const bool streaming = io_lstm_h && io_lstm_c && io_last_token;
#if defined(__aarch64__)
    // SME2 saturates L2 on a single P-core with zero GCD jitter. On M1-M3 NEON SDOT,
    // a second worker pays for itself on long offline runs; keep short/streaming serial.
    int nt = g_blood_i8_threads ? g_blood_i8_threads
                                : (!use_sme2_i8 && !streaming && T_enc >= 256 ? 2 : 1);
#endif
    bool reuse = streaming && sc->predictor_ready && sc->cached_wxh_embed == w->embed_w &&
                 sc->predictor_token == *io_last_token;
    sc->predictor_ready = false;
    float *cur_h  = sc->lstm_h;
    float *cur_c  = sc->lstm_h + state_elems;
    float *next_h = sc->lstm_h + state_elems * 2u;
    float *next_c = sc->lstm_h + state_elems * 3u;
    memset(sc->x_zero, 0, (size_t)H * sizeof(float));

    if (reuse && sc->current_second) {
        float *tmp = cur_h; cur_h = next_h; next_h = tmp;
        tmp = cur_c; cur_c = next_c; next_c = tmp;
    }
    // Sessions can interleave on the shared scratch. Never infer identity from a frame offset.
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

    const size_t wxh_layer_elems = (size_t)4 * H * (2 * H);
    uint64_t tprep0 = g_blood_dec_profile ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : 0;
    if (!prepare_weights(sc, w, wxh_layer_elems, batch_hid_elems)) return -1;
    uint64_t tp0 = g_blood_dec_profile ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : 0;
    uint64_t t_prep_ns = tp0 - tprep0;
    uint64_t t_lstm_ns = 0, t_joint_ns = 0, t_arg_ns = 0;
    int n_batches = 0;

    // 1. Batched encoder projection: enc_proj[T_enc, jh] = enc_out[T_enc, d_enc] @ enc_w[jh, d_enc]^T + enc_b
    cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans,
                T_enc, jh, d_enc,
                1.0f, enc_out, d_enc,
                w->joint_enc_w, d_enc,
                0.0f, sc->enc_proj, jh);
    if (w->joint_enc_b) {
        for (int t = 0; t < T_enc; ++t) {
            float *row = sc->enc_proj + (size_t)t * (size_t)jh;
            vDSP_vadd(row, 1, w->joint_enc_b, 1, row, 1, (vDSP_Length)jh);
        }
    }
    if (capture && capture->out_enc_proj) {
        memcpy(capture->out_enc_proj, sc->enc_proj, (size_t)T_enc * (size_t)jh * sizeof(float));
    }

    uint64_t t_enc_proj_ns = g_blood_dec_profile ? (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - tp0) : 0;
    int last_token = streaming ? *io_last_token : -1;
    int step = 0;
    int new_symbols = 0;
    int emitted = 0;
    const int max_iters = 16 * T_enc + 1024;
    int iter = 0;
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
    // Batched joint lookahead cache: valid for frames [batch_base, batch_base + batch_len) while predictor is unchanged!
    int batch_base = -1;
    int batch_len = 0;

    while (step < T_enc && iter < max_iters && (!global_budget || steps_remaining > 0)) {
        ++iter;
        if (predictor_dirty) {
            uint64_t tl0 = g_blood_dec_profile ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : 0;
            const float *x_in = (last_token >= 0 && last_token < n_cls)
                ? (w->embed_w + (size_t)last_token * (size_t)H)
                : sc->x_zero;
            const bool is_offline_sos = (!streaming && emitted == 0 && last_token < 0);
            for (int l = 0; l < L; ++l) {
                const float *h_prev = cur_h + (size_t)l * (size_t)H;
                const float *c_prev = cur_c + (size_t)l * (size_t)H;
                float *h_out = next_h + (size_t)l * (size_t)H;
                float *c_out = next_c + (size_t)l * (size_t)H;
#if defined(__aarch64__)
                if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_I8 && sc->flat_wxh_i8 && sc->xh_i8) {
                    if (l == 0) {
                        const float *bias0 = w->lstm_b[0];
                        if (last_token >= 0 && last_token < n_cls) {
                            const size_t g_elems = (size_t)(4 * H);
                            float *dst = sc->wx0_tmp;
                            bool hit = false;
                            if (sc->wx0_cache && sc->wx0_cache_cap >= (size_t)WX0_CACHE_SLOTS * g_elems) {
                                uint32_t set = (uint32_t)last_token & (WX0_CACHE_SETS - 1u);
                                int s0 = (int)(set * WX0_CACHE_WAYS);
                                if (sc->wx0_cache_tag[s0] == last_token) {
                                    dst = sc->wx0_cache + (size_t)s0 * g_elems;
                                    sc->wx0_cache_lru[set] = 1;
                                    hit = true;
                                } else if (sc->wx0_cache_tag[s0 + 1] == last_token) {
                                    dst = sc->wx0_cache + (size_t)(s0 + 1) * g_elems;
                                    sc->wx0_cache_lru[set] = 0;
                                    hit = true;
                                } else {
                                    int way = (sc->wx0_cache_tag[s0] < 0) ? 0
                                            : (sc->wx0_cache_tag[s0 + 1] < 0) ? 1
                                            : (int)sc->wx0_cache_lru[set];
                                    sc->wx0_cache_tag[s0 + way] = last_token;
                                    sc->wx0_cache_lru[set] = (uint8_t)(way ^ 1);
                                    dst = sc->wx0_cache + (size_t)(s0 + way) * g_elems;
                                }
                            }
                            if (!hit) {
                                float es = quantize_vec_i8(x_in, sc->xh_i8, H);
                                blood_matvec_i8_dispatch(
                                    sc->flat_wxh_i8, sc->flat_wxh_i8_s,
                                    sc->xh_i8, es, w->lstm_b[0], dst,
                                    4 * H, H, nt, sc->sme2_packed_lstm);
                            }
                            bias0 = dst;
                        }
                        const size_t half_layer = (size_t)(4 * H) * (size_t)H;
                        float hs = is_offline_sos ? 0.0f : quantize_vec_i8(h_prev, sc->xh_i8, H);
                        blood_matvec_i8_dispatch(
                            sc->flat_wxh_i8 + half_layer, sc->wh0_i8_s,
                            sc->xh_i8, hs, bias0, sc->gates,
                            4 * H, H, nt, sc->sme2_packed_lstm);
                    } else {
                        memcpy(sc->xh, x_in, (size_t)H * sizeof(float));
                        memcpy(sc->xh + H, h_prev, (size_t)H * sizeof(float));
                        float xs = quantize_vec_i8(sc->xh, sc->xh_i8, 2 * H);
                        blood_matvec_i8_dispatch(
                            sc->flat_wxh_i8 + (size_t)l * wxh_layer_elems,
                            sc->flat_wxh_i8_s + (size_t)l * (size_t)(4 * H),
                            sc->xh_i8, xs, w->lstm_b[l], sc->gates,
                            4 * H, 2 * H, nt, sc->sme2_packed_lstm);
                    }
                } else if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_FP16 && sc->flat_wxh_f16) {
                    memcpy(sc->xh, x_in, (size_t)H * sizeof(float));
                    memcpy(sc->xh + H, h_prev, (size_t)H * sizeof(float));
                    neon_gemv_f16_add_bias(
                        sc->flat_wxh_f16 + (size_t)l * wxh_layer_elems,
                        sc->xh, w->lstm_b[l], sc->gates, 4 * H, 2 * H);
                } else
#endif
                {
                    memcpy(sc->xh, x_in, (size_t)H * sizeof(float));
                    memcpy(sc->xh + H, h_prev, (size_t)H * sizeof(float));
                    memcpy(sc->gates, w->lstm_b[l], (size_t)4 * (size_t)H * sizeof(float));
                    if (x_in == sc->x_zero) {
                        cblas_sgemv(CblasRowMajor, CblasNoTrans, 4 * H, H, 1.0f, w->lstm_Wh[l], H, h_prev, 1, 1.0f, sc->gates, 1);
                    } else if (sc->flat_wxh && sc->cached_wxh_embed == w->embed_w) {
                        const float *wxh = sc->flat_wxh + (size_t)l * wxh_layer_elems;
                        cblas_sgemv(CblasRowMajor, CblasNoTrans, 4 * H, 2 * H, 1.0f, wxh, 2 * H, sc->xh, 1, 1.0f, sc->gates, 1);
                    } else {
                        cblas_sgemv(CblasRowMajor, CblasNoTrans, 4 * H, H, 1.0f, w->lstm_Wx[l], H, x_in, 1, 1.0f, sc->gates, 1);
                        cblas_sgemv(CblasRowMajor, CblasNoTrans, 4 * H, H, 1.0f, w->lstm_Wh[l], H, h_prev, 1, 1.0f, sc->gates, 1);
                    }
                }
#if defined(__aarch64__)
                if (H >= 4 && (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_I8 ||
                               g_blood_dec_mode == HEX_DEC_MODE_BLOOD_FP16)) {
                    neon_lstm_gates_step(sc->gates, c_prev, H, h_out, c_out);
                } else
#endif
                if (dsp->lstm_gates_step(sc->gates, (uint64_t)(4 * H), c_prev, (uint64_t)H, (uint64_t)H,
                                          h_out, (uint64_t)H, c_out, (uint64_t)H) != 0) {
                    return -1;
                }
                x_in = h_out;
            }
#if defined(__aarch64__)
            if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_I8 && sc->pred_w_i8 && sc->xh_i8) {
                float xs = quantize_vec_i8(x_in, sc->xh_i8, H);
                blood_matvec_i8_dispatch(sc->pred_w_i8, sc->pred_w_i8_s, sc->xh_i8, xs,
                                         w->joint_pred_b, sc->pred_proj, jh, H, nt, sc->sme2_packed_lstm);
            } else if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_FP16 && sc->pred_w_f16) {
                neon_gemv_f16_add_bias(sc->pred_w_f16, x_in, w->joint_pred_b, sc->pred_proj, jh, H);
            } else
#endif
            {
                if (w->joint_pred_b) memcpy(sc->pred_proj, w->joint_pred_b, (size_t)jh * sizeof(float));
                else memset(sc->pred_proj, 0, (size_t)jh * sizeof(float));
                cblas_sgemv(CblasRowMajor, CblasNoTrans, jh, H, 1.0f, w->joint_pred_w, H, x_in, 1, 1.0f, sc->pred_proj, 1);
            }
            if (is_offline_sos && ensure_f32_buf(&sc->sos_state, &sc->sos_state_cap, sos_elems)) {
                memcpy(sc->sos_state, next_h, state_elems * sizeof(float));
                memcpy(sc->sos_state + state_elems, next_c, state_elems * sizeof(float));
                memcpy(sc->sos_state + state_elems * 2u, sc->pred_proj, (size_t)jh * sizeof(float));
                sc->sos_ready = true;
            }
            predictor_dirty = false;
            batch_len = 0;
            if (g_blood_dec_profile) t_lstm_ns += clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - tl0;
        }

        // Share joint weights across the next batch of frames until the predictor changes.
        if (step < batch_base || step >= batch_base + batch_len) {
            uint64_t tj0 = g_blood_dec_profile ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : 0;
            ++n_batches;
            int rem = T_enc - step;
            int nb = rem < kBatch ? rem : kBatch;
            for (int b = 0; b < nb; ++b) {
                const float *enc_row = sc->enc_proj + (size_t)(step + b) * (size_t)jh;
                float *hid_row = sc->joint_hid + (size_t)b * (size_t)jh;
                if (dsp->joint_activate_add(enc_row, (uint64_t)jh, sc->pred_proj, (uint64_t)jh,
                                             (uint64_t)jh, (uint32_t)w->activation, hid_row, (uint64_t)jh) != 0) {
                    return -1;
                }
            }
#if defined(__aarch64__)
            if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_I8 && sc->out_w_i8 && sc->hid_i8) {
                float hs[8];
                for (int b = 0; b < nb; ++b) {
                    hs[b] = quantize_vec_i8(sc->joint_hid + (size_t)b * (size_t)jh,
                                            sc->hid_i8 + (size_t)b * (size_t)jh, jh);
                }
                neon_gemm_i8_sdot_batch4(sc->out_w_i8, sc->out_w_i8_s, sc->hid_i8, hs,
                                         w->joint_out_b, sc->logits, nb, jn, jh, nt, sc->sme2_packed_out);
            } else if (g_blood_dec_mode == HEX_DEC_MODE_BLOOD_FP16 && sc->out_w_f16 && nb == 1) {
                neon_gemv_f16_add_bias(sc->out_w_f16, sc->joint_hid, w->joint_out_b, sc->logits, jn, jh);
            } else
#endif
            if (nb == 1) {
                if (w->joint_out_b) memcpy(sc->logits, w->joint_out_b, (size_t)jn * sizeof(float));
                else memset(sc->logits, 0, (size_t)jn * sizeof(float));
                cblas_sgemv(CblasRowMajor, CblasNoTrans, jn, jh, 1.0f, w->joint_out_w, jh, sc->joint_hid, 1, 1.0f, sc->logits, 1);
            } else {
                cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans,
                            nb, jn, jh,
                            1.0f, sc->joint_hid, jh,
                            w->joint_out_w, jh,
                            0.0f, sc->logits, jn);
                if (w->joint_out_b) {
                    for (int b = 0; b < nb; ++b) {
                        float *lrow = sc->logits + (size_t)b * (size_t)jn;
                        vDSP_vadd(lrow, 1, w->joint_out_b, 1, lrow, 1, (vDSP_Length)jn);
                    }
                }
            }
            batch_base = step;
            batch_len = nb;
            if (g_blood_dec_profile) t_joint_ns += clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - tj0;
        }

        const float *cur_logits = sc->logits + (size_t)(step - batch_base) * (size_t)jn;
        uint64_t ta0 = g_blood_dec_profile ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : 0;
        int64_t pred_tok64 = dsp->argmax_f32(cur_logits, (uint64_t)n_cls);
        if (pred_tok64 < 0) {
            return -1;
        }
        int pred_token = (int)pred_tok64;
        bool is_blank = (pred_token == w->blank_id);

        int duration = 1;
        if (is_tdt) {
            int64_t d_idx = dsp->argmax_f32(cur_logits + n_cls, (uint64_t)n_dur);
            if (d_idx < 0 || d_idx >= n_dur) {
                return -1;
            }
            duration = w->tdt_durations[d_idx];
        }

        if (g_blood_dec_profile) t_arg_ns += clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - ta0;
        if (!is_blank) {
            if (emitted >= max_tokens) {
                return -1;
            }
            if (capture && capture->on_checkpoint && capture->checkpoint_every > 0 &&
                ((capture->token_base + emitted) % capture->checkpoint_every) == 0) {
                if (!dsp->checkpoint || !dsp->checkpoint(capture, capture->token_base + emitted, last_token, cur_h, cur_c, L, H)) return -1;
            }
            out_tokens[emitted].id = pred_token;
            out_tokens[emitted].step_at_emit = step + frame_offset;
            out_tokens[emitted].duration_frames = is_tdt ? duration : 1;
            out_tokens[emitted].p = (capture || g_blood_conf_enabled)
                ? blood_token_confidence(cur_logits, n_cls, sc->probs) : 1.0f;
            ++emitted;

            last_token = pred_token;
            float *th = cur_h; cur_h = next_h; next_h = th;
            float *tc = cur_c; cur_c = next_c; next_c = tc;
            predictor_dirty = true;
        }

        if (!is_tdt) {
            if (is_blank) {
                step += 1;
                new_symbols = 0;
            } else {
                new_symbols += 1;
                if (w->tdt_max_symbols > 0 && new_symbols >= max_sym) {
                    step += 1;
                    new_symbols = 0;
                }
            }
        } else if (global_budget) {
            step += (is_blank && duration == 0) ? 1 : duration;
            --steps_remaining;
        } else {
            step += duration;
            new_symbols += 1;
            if (duration != 0) {
                new_symbols = 0;
            } else if (w->tdt_max_symbols > 0 && new_symbols >= w->tdt_max_symbols) {
                step += 1;
                new_symbols = 0;
            } else if (is_blank && w->tdt_max_symbols > 0) {
                int skip = w->tdt_max_symbols - new_symbols;
                if (skip > 0 && iter + skip < max_iters) {
                    iter += skip;
                    step += 1;
                    new_symbols = 0;
                }
            }
        }
    }

    if (step < T_enc && iter >= max_iters) {
        return -1;
    }
    if (streaming) {
        memcpy(io_lstm_h, cur_h, state_elems * sizeof(float));
        memcpy(io_lstm_c, cur_c, state_elems * sizeof(float));
        *io_last_token = last_token;
        sc->predictor_token = last_token;
        sc->current_second = cur_h != sc->lstm_h;
        sc->predictor_ready = !predictor_dirty;
    }
    if (g_blood_dec_profile) {
        fprintf(stderr, "[blood-dec] T=%d emit=%d batches=%d sme2=%d prep_us=%llu enc_proj_us=%llu lstm_us=%llu joint_us=%llu arg_us=%llu\n",
                T_enc, emitted, n_batches, (int)sc->sme2_packed_lstm,
                (unsigned long long)(t_prep_ns / 1000uLL),
                (unsigned long long)(t_enc_proj_ns / 1000uLL),
                (unsigned long long)(t_lstm_ns / 1000uLL),
                (unsigned long long)(t_joint_ns / 1000uLL),
                (unsigned long long)(t_arg_ns / 1000uLL));
    }
    *out_n_tokens = emitted;
    return 0;
}

static int blood_parakeet_decode_hook(
    const struct transcribe_parakeet_decoder_weights_view *w,
    const float *enc_out,
    int T_enc,
    float *io_lstm_h,
    float *io_lstm_c,
    int *io_last_token,
    int frame_offset,
    struct transcribe_parakeet_emitted_token *out_tokens,
    int max_tokens,
    int *out_n_tokens,
    struct transcribe_parakeet_decode_capture *capture,
    void *user_data
) {
    pthread_mutex_lock(&g_blood_dec_mu);
    int result = decode_locked(w, enc_out, T_enc, io_lstm_h, io_lstm_c, io_last_token,
                               frame_offset, out_tokens, max_tokens, out_n_tokens, capture, user_data);
    pthread_mutex_unlock(&g_blood_dec_mu);
    return result;
}

transcribe_parakeet_decode_hook_fn blood_decoder_configure(const char **name) {
    const char *conf_env = getenv("BLOOD_HEX_CONFIDENCE");
    g_blood_conf_enabled = (conf_env && strcmp(conf_env, "1") == 0);
    const char *it_env = getenv("BLOOD_HEX_I8_THREADS");
    if (it_env && it_env[0] != '\0') { int v = atoi(it_env); if (v >= 1 && v <= 8) g_blood_i8_threads = v; }
    const char *prof_env = getenv("BLOOD_HEX_DEC_PROFILE");
    g_blood_dec_profile = (prof_env && strcmp(prof_env, "1") == 0);
    const char *dec_env = getenv("BLOOD_HEX_DECODER");
    if (dec_env && strcmp(dec_env, "cpp") == 0) g_blood_dec_mode = HEX_DEC_MODE_CPP;
    else if (dec_env && strcmp(dec_env, "blood-simd") == 0) g_blood_dec_mode = HEX_DEC_MODE_BLOOD_SIMD;
    else if (dec_env && strcmp(dec_env, "blood-amx") == 0) g_blood_dec_mode = HEX_DEC_MODE_BLOOD_AMX;
    else if (dec_env && strcmp(dec_env, "blood-fp16") == 0) g_blood_dec_mode = HEX_DEC_MODE_BLOOD_FP16;
    else g_blood_dec_mode = HEX_DEC_MODE_BLOOD_I8;
    *name = g_blood_dec_mode == HEX_DEC_MODE_CPP ? "cpp"
                      : g_blood_dec_mode == HEX_DEC_MODE_BLOOD_SIMD ? "blood-simd"
                      : g_blood_dec_mode == HEX_DEC_MODE_BLOOD_FP16 ? "blood-fp16"
                      : g_blood_dec_mode == HEX_DEC_MODE_BLOOD_I8 ? "blood-i8" : "blood-amx";
    return g_blood_dec_mode == HEX_DEC_MODE_CPP ? NULL : blood_parakeet_decode_hook;
}
