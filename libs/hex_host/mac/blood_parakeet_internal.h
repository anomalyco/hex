#pragma once
// Shared internal declarations for the split native Parakeet decoder.
#define ACCELERATE_NEW_LAPACK
#include "blood_parakeet_dec.h"
#include <Accelerate/Accelerate.h>
#include <pthread.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#if defined(__aarch64__) && defined(__APPLE__) && defined(__clang_major__) && __clang_major__ >= 17 && defined(__has_include)
#  if __has_include(<arm_sme.h>)
#    define HEX_HAVE_SME2 1
#  endif
#endif

typedef enum {
    HEX_DEC_MODE_BLOOD_AMX  = 0,
    HEX_DEC_MODE_BLOOD_SIMD = 1,
    HEX_DEC_MODE_CPP        = 2,
    HEX_DEC_MODE_BLOOD_FP16 = 3,
    HEX_DEC_MODE_BLOOD_I8   = 4,
} HexBloodDecMode;

// 2-way set-associative cache for layer-0 `Wx[0] @ embed[tok] + b[0]` (256 slots;
// 2.5 MiB max at H=640, only touched slots fault physical pages).
enum {
    WX0_CACHE_SETS  = 128,
    WX0_CACHE_WAYS  = 2,
    WX0_CACHE_SLOTS = WX0_CACHE_SETS * WX0_CACHE_WAYS,
};

typedef struct {
    float *enc_proj;
    size_t enc_proj_cap;
    float *pred_proj;
    size_t pred_proj_cap;
    float *lstm_h;
    // A trailing blank leaves the predictor projection and speculative next state valid.
    bool predictor_ready;
    bool current_second;
    int predictor_token;
    size_t state_cap;
    float *gates;
    size_t gates_cap;
    float *joint_hid;
    size_t joint_hid_cap;
    float *logits;
    size_t logits_cap;
    float *x_zero;
    size_t x_zero_cap;
    float *probs;
    size_t probs_cap;
    float *xh;
    size_t xh_cap;
    // Cached stacked [Wx | Wh] row-major [L][4*H, 2*H] (in I8 mode, layer 0 is
    // split into Wx[0] [4*H, H] followed by Wh[0] [4*H, H] for token-embedding caching).
    const float *cached_wxh_embed;
    HexBloodDecMode cached_wxh_mode;
    bool sme2_packed_lstm;
    bool sme2_packed_out;
    float *flat_wxh;
    size_t flat_wxh_elems;
    // L2-resident FP16 and INT8 (NEON SDOT or SME2 m64xk4) mirrors built once per model load.
    __fp16 *flat_wxh_f16;
    __fp16 *pred_w_f16;
    __fp16 *out_w_f16;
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
    // Lazy layer-0 `Wx[0] @ embed[tok] + b[0]` cache (I8 mode) and scratch slot for small H.
    float   *wx0_cache;
    size_t   wx0_cache_cap;
    int32_t  wx0_cache_tag[WX0_CACHE_SLOTS];
    uint8_t  wx0_cache_lru[WX0_CACHE_SETS];
    float   *wx0_tmp;
    size_t   wx0_tmp_cap;
    // Cached offline start-of-sequence (last_token == -1, h == 0, c == 0) predictor output:
    // [next_h (L*H) | next_c (L*H) | pred_proj (jh)].
    float   *sos_state;
    size_t   sos_state_cap;
    bool     sos_ready;
    // Cached flat LSTM weights for pure-Blood SIMD mode (rebuilt only when model pointer changes).
    const float *cached_embed;
    float *flat_wx;
    float *flat_wh;
    float *flat_b;
    size_t flat_w_elems;
    size_t flat_b_elems;
} HexBloodDecScratch;

// The global hook can alternate between several streaming models every
// 80 ms. Packing weights again on every switch would dominate decoding.
// Slots are populated lazily, under the decoder lock, and bounded even
// during a production model swap.
enum { DECODER_SLOTS = 3 };

extern pthread_mutex_t g_blood_dec_mu;
extern HexBloodDecScratch g_blood_dec[DECODER_SLOTS];
extern HexBloodDecMode g_blood_dec_mode;
extern bool g_blood_conf_enabled;
extern bool g_blood_dec_profile;
extern int g_blood_i8_threads;

HexBloodDecScratch *scratch_for(const float *embed);
bool resize_decoder_buffer(void *slot, size_t count, size_t size);
#define resize_weights(slot, count) resize_decoder_buffer((slot), (count), sizeof(**(slot)))
bool ensure_f32_buf(float **ptr, size_t *cap, size_t need);
float blood_token_confidence(const float *logits, int n_cls, float *probs);
bool prepare_weights(HexBloodDecScratch *sc,
                     const struct transcribe_parakeet_decoder_weights_view *w,
                     size_t wxh_layer_elems, size_t batch_hid_elems);

#if defined(__aarch64__)
// NEON and runtime-dispatched SME2 kernels live in blood_parakeet_neon.c.
bool blood_has_sme2(void);
void neon_gemv_f16_add_bias(const __fp16 * __restrict W, const float * __restrict x,
                            const float * __restrict bias, float * __restrict out,
                            int rows, int cols);
float quantize_vec_i8(const float * __restrict x, int8_t * __restrict xq, int cols);
// Quantize [rows, cols] (or concatenated [src_a | src_b] each [rows, half_cols] when src_b != NULL).
// When pack_sme2 is true (requires cols % 16 == 0), rows [0, rows & ~63) are stored in
// [rows/64, cols/4, 64, 4] m64xk4 layout and trailing rows [rows & ~63, rows) stay row-major.
void blood_quantize_matrix_i8(const float *src_a, const float *src_b,
                              int8_t *dst_q, float *dst_s,
                              int rows, int cols_a, bool pack_sme2, bool parallel);
void blood_matvec_i8_dispatch(const int8_t * __restrict Wq, const float * __restrict Ws,
                              const int8_t * __restrict xq, float xs,
                              const float * __restrict bias, float * __restrict out,
                              int rows, int cols, int nt, bool sme2_packed);
void neon_gemm_i8_sdot_batch4(const int8_t * __restrict Wq, const float * __restrict Ws,
                              const int8_t * __restrict Xq, const float * __restrict Xs,
                              const float * __restrict bias, float * __restrict out,
                              int nb, int jn, int jh, int nt, bool sme2_packed);
// Vectorized PyTorch-order [i, f, g, o] LSTM gate step (max abs err < 3e-7 vs f64, NaN-safe).
void neon_lstm_gates_step(const float * __restrict gates, const float * __restrict prev_c,
                          int hidden, float * __restrict out_h, float * __restrict out_c);
#endif
