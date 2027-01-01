/*
 * hex_dsp.h — Standalone pure-Blood C11 ABI for Blood Hex speech/audio core (`caps: [.Scheduler]`, 0 unsafe).
 *
 * Compiler-proved zero filesystem, network, env, or process access (`.Scheduler` is declared
 * solely for the parallel Mel threadpool). Drop-in usable from Rust Hex,
 * C/C++, Swift, or Bun FFI with no Blood toolchain or runtime required on the user's machine.
 *
 * Build & verify:
 *   ./scripts/build.sh --cdylib   # -> .build/libhex_dsp.dylib (macOS) or libhex_dsp.so (Linux)
 *   ./scripts/verify-dsp.sh       # poison/nocache, 128-seed sim, ASan+UBSan C11 torture test
 *
 * Slice parameters follow Blood's symmetric @export C ABI: every [T] crosses as (ptr, count).
 * NULL is accepted when count == 0; when count > 0, ptr must be non-null and valid for count elements.
 *
 * Opaque uint64_t handles may be safely moved across threads with external serialization
 * (including close), but must not be accessed concurrently from two threads without a lock;
 * each call claims the handle exclusively and rejects stale, wrong-type, or busy handles.
 */
#ifndef HEX_DSP_H
#define HEX_DSP_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define HEX_DSP_ABI_VERSION          1u

/* Pause segmenter modes */
#define HEX_DSP_PAUSE_DEFAULT        0u
#define HEX_DSP_PAUSE_DICTATION      1u
#define HEX_DSP_PAUSE_MEETING        2u

/* Generic negative error codes */
#define HEX_DSP_ERR_HANDLE           (-1)
#define HEX_DSP_ERR_BUFFER           (-2)
#define HEX_DSP_ERR_INPUT            (-3)

/* GGUF inspection status codes (hex_dsp_gguf_inspect) */
#define HEX_DSP_GGUF_OK              0
#define HEX_DSP_GGUF_ERR_BAD_MAGIC   (-10)
#define HEX_DSP_GGUF_ERR_BAD_VERSION (-11)
#define HEX_DSP_GGUF_ERR_LIMIT       (-12)
#define HEX_DSP_GGUF_ERR_BAD_TYPE    (-13)
#define HEX_DSP_GGUF_ERR_BAD_ALIGN   (-14)
#define HEX_DSP_GGUF_ERR_BAD_TENSOR  (-15)
#define HEX_DSP_GGUF_ERR_TRUNCATED   (-16)
#define HEX_DSP_GGUF_NEED_MORE_BYTES (-17)

/* Field indices written by hex_dsp_gguf_inspect into out_fields[0..12] (optional [12] = name_len when out_cap >= 13) */
enum {
    HEX_DSP_GGUF_F_VERSION         = 0,
    HEX_DSP_GGUF_F_FILE_TYPE       = 1,
    HEX_DSP_GGUF_F_TENSORS_CHECKED = 2,
    HEX_DSP_GGUF_F_TENSOR_COUNT    = 3,
    HEX_DSP_GGUF_F_KV_COUNT        = 4,
    HEX_DSP_GGUF_F_KV_PARSED       = 5,
    HEX_DSP_GGUF_F_ALIGNMENT       = 6,
    HEX_DSP_GGUF_F_HEADER_END      = 7,
    HEX_DSP_GGUF_F_DATA_OFFSET     = 8,
    HEX_DSP_GGUF_F_ARCH_OFF        = 9,
    HEX_DSP_GGUF_F_ARCH_LEN        = 10,
    HEX_DSP_GGUF_F_NAME_OFF        = 11,
    HEX_DSP_GGUF_F_NAME_LEN        = 12,
    HEX_DSP_GGUF_FIELD_COUNT       = 13
};

/* Field indices written by hex_dsp_tdt_step into out[0..6] */
enum {
    HEX_DSP_TDT_TOKEN_ID           = 0,
    HEX_DSP_TDT_EMITTED            = 1,
    HEX_DSP_TDT_STEP_DUR           = 2,
    HEX_DSP_TDT_NEXT_T             = 3,
    HEX_DSP_TDT_NEXT_EMITTED_AT_T  = 4,
    HEX_DSP_TDT_VALID              = 5,
    HEX_DSP_TDT_FIELD_COUNT        = 6
};

uint32_t hex_dsp_abi_version(void);
uint32_t hex_dsp_cdylib_init(uint32_t probe);

/* ---- Audio metering & resampling ---- */
int32_t  hex_dsp_measure_chunk(const float *samples, uint64_t len, float *out, uint64_t out_cap);
float    hex_dsp_level_db(const float *samples, uint64_t len);
uint64_t hex_dsp_downmix_mono(const float *interleaved, uint64_t len, uint64_t channels, float *out, uint64_t out_cap);

/* Streaming 48 -> 16 kHz Kaiser-sinc decimator. Causal, with a fixed group delay of 16 output
 * samples (1 ms). Emits ceil(total_in / 3) samples; output is chunk-invariant and unclamped. */
uint64_t hex_dsp_decim48_open(void);
void     hex_dsp_decim48_reset(uint64_t handle);
int64_t  hex_dsp_decim48_process(uint64_t handle, const float *input, uint64_t len, float *out, uint64_t out_cap);
void     hex_dsp_decim48_close(uint64_t handle);

/* ---- Adaptive noise-floor pause segmentation ---- */
uint64_t hex_dsp_pause_open(uint32_t mode);
int64_t  hex_dsp_pause_push_cuts(uint64_t handle, const float *samples, uint64_t len, uint64_t *out_cuts, uint64_t out_cap);
void     hex_dsp_pause_close(uint64_t handle);

/* ---- Zero-alloc log-Mel spectrograms (Parakeet ~6,500x realtime 1T) ---- */
uint64_t hex_dsp_mel_open_parakeet(void);
/* Exact native Whisper / Qwen3-ASR log-Mel frontend (n_fft=400 Stockham mixed-radix RFFT). */
uint64_t hex_dsp_mel_open_whisper(uint32_t num_mels);
/* Auto-configure & open MelFrontend directly from a .gguf header prefix's stt.frontend.* keys. */
uint64_t hex_dsp_mel_open_from_gguf(const uint8_t *buf, uint64_t buf_len);
/* Full-options Mel constructor (Global=3, SentenceMean=4, log_clamp_min, top_db, checkpoint tables).
 * This handle can move between threads. Serialize all calls, including close. */
uint64_t hex_dsp_mel_open_options(
    uint32_t sample_rate, uint32_t num_mels, uint32_t n_fft, uint32_t win_length, uint32_t hop_length,
    uint32_t pad_mode, uint32_t window_type, uint32_t normalize,
    float pre_emphasis, float f_min, float f_max,
    float global_log_mel_max, float log_clamp_min, float top_db,
    const float *custom_window, uint64_t custom_window_len,
    const float *custom_filterbank, uint64_t custom_filterbank_len);
/* Whisper PerUtterance normalization using power-of-two n_fft=512 (zero-padded 400-sample periodic Hann). */
uint64_t hex_dsp_mel_open_whisper_pow2(uint32_t num_mels);
uint64_t hex_dsp_mel_open_custom(
    uint32_t sample_rate, uint32_t num_mels, uint32_t n_fft, uint32_t win_length, uint32_t hop_length,
    uint32_t pad_mode, uint32_t window_type, uint32_t normalize,
    float pre_emphasis, float f_min, float f_max);
uint32_t hex_dsp_mel_n_mels(uint64_t handle);
int64_t  hex_dsp_mel_out_frames(uint64_t handle, uint64_t n_samples);
int64_t  hex_dsp_mel_compute(uint64_t handle, const float *pcm, uint64_t pcm_len, float *out, uint64_t out_cap);
int64_t  hex_dsp_mel_compute_parallel(uint64_t handle, const float *pcm, uint64_t pcm_len, float *out, uint64_t out_cap);
/* Compatibility alias for hex_dsp_mel_compute_parallel (kept exported for C-ABI stability). */
int64_t  hex_dsp_mel_compute_par(uint64_t handle, const float *pcm, uint64_t pcm_len, float *out, uint64_t out_cap);
void     hex_dsp_mel_close(uint64_t handle);

/* ---- Safe zero-copy GGUF v2/v3 header & tensor-table validator (0 heap allocs) ---- */
int32_t  hex_dsp_gguf_inspect(const uint8_t *buf, uint64_t buf_len, uint64_t file_size,
                              uint64_t *out_fields, uint64_t out_cap);
int32_t  hex_dsp_gguf_get_u32(const uint8_t *buf, uint64_t buf_len,
                              const uint8_t *key, uint64_t key_len,
                              uint32_t *out, uint64_t out_cap);
int32_t  hex_dsp_gguf_get_f32(const uint8_t *buf, uint64_t buf_len,
                              const uint8_t *key, uint64_t key_len,
                              float *out, uint64_t out_cap);
int32_t  hex_dsp_gguf_get_str_span(const uint8_t *buf, uint64_t buf_len,
                                   const uint8_t *key, uint64_t key_len,
                                   uint64_t *out_span, uint64_t out_cap);

/* ---- ASR decoding primitives (RNN-T, TDT, CTC, hallucination suppression, LocalAgreement-2) ---- */
#define HEX_DSP_RNNT_HEAD_TDT        0u
#define HEX_DSP_RNNT_HEAD_RNNT       1u

#define HEX_DSP_RNNT_ACT_RELU        0u
#define HEX_DSP_RNNT_ACT_TANH        1u
#define HEX_DSP_RNNT_ACT_SIGMOID     2u

typedef struct hex_dsp_rnnt_config {
    uint32_t head_kind;
    uint32_t d_enc;
    uint32_t pred_hidden;
    uint32_t pred_n_layers;
    uint32_t pred_vocab;
    uint32_t joint_h;
    uint32_t joint_n;
    uint32_t blank_id;
    uint32_t activation;
    uint32_t tdt_max_symbols;
    uint32_t tdt_global_budget;
    uint32_t n_durations;
} hex_dsp_rnnt_config;

/* Binary-identical to struct transcribe_parakeet_emitted_token (16 bytes, nopad). */
typedef struct hex_dsp_rnnt_token {
    int32_t id;
    int32_t step_at_emit;
    int32_t duration_frames;
    float   p;
} hex_dsp_rnnt_token;

#if defined(__cplusplus)
static_assert(sizeof(hex_dsp_rnnt_config) == 48, "hex_dsp_rnnt_config: size");
static_assert(sizeof(hex_dsp_rnnt_token) == 16, "hex_dsp_rnnt_token: size");
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
_Static_assert(sizeof(hex_dsp_rnnt_config) == 48, "hex_dsp_rnnt_config: size");
_Static_assert(sizeof(hex_dsp_rnnt_token) == 16, "hex_dsp_rnnt_token: size");
#endif

int64_t  hex_dsp_argmax_f32(const float *logits, uint64_t len);
int32_t  hex_dsp_lstm_gates_step(const float *gates, uint64_t gates_len,
                                 const float *prev_c, uint64_t prev_c_len,
                                 uint64_t hidden,
                                 float *out_h, uint64_t out_h_cap,
                                 float *out_c, uint64_t out_c_cap);
int32_t  hex_dsp_joint_activate_add(const float *enc_proj, uint64_t enc_proj_len,
                                    const float *pred_proj, uint64_t pred_proj_len,
                                    uint64_t dim, uint32_t activation,
                                    float *out, uint64_t out_cap);
int64_t  hex_dsp_rnnt_decode_flat(const hex_dsp_rnnt_config *cfg,
                                  const float *embed_w, uint64_t embed_w_len,
                                  const float *lstm_wx, uint64_t lstm_wx_len,
                                  const float *lstm_wh, uint64_t lstm_wh_len,
                                  const float *lstm_b, uint64_t lstm_b_len,
                                  const float *enc_w, uint64_t enc_w_len,
                                  const float *enc_b, uint64_t enc_b_len,
                                  const float *pred_w, uint64_t pred_w_len,
                                  const float *pred_b, uint64_t pred_b_len,
                                  const float *out_w, uint64_t out_w_len,
                                  const float *out_b, uint64_t out_b_len,
                                  const int32_t *tdt_durations, uint64_t tdt_durations_len,
                                  const float *enc_out, uint64_t enc_out_len,
                                  uint64_t t_enc,
                                  uint32_t streaming, int32_t frame_offset,
                                  float *io_h, uint64_t io_h_len,
                                  float *io_c, uint64_t io_c_len,
                                  int32_t *io_last_token, uint64_t io_last_token_len,
                                  hex_dsp_rnnt_token *out_tokens, uint64_t out_tokens_cap);
/* ---- Pure-Blood INT8 (sdot) quantization, GEMV/GEMM & stateful RNN-T/TDT decoder ----
 * Optional slice arguments (src_b, bias, pred_b, out_b, tdt_durations, io_h, io_c) accept
 * NULL when count == 0. An empty bias (count == 0) means zero bias; a short non-empty bias
 * (0 < count < rows) is rejected with HEX_DSP_ERR_INPUT (-3).
 *
 * Return codes:
 *   - hex_dsp_rnnt_i8_prepare: 1 on cache hit, 0 on miss (populate via set_layer + set_joint).
 *   - hex_dsp_quantize_matrix_i8 / matvec_i8 / gemm_i8_batch4 / set_layer / set_joint: 0 on ok.
 *   - hex_dsp_rnnt_i8_decode_proj: emitted token count (>= 0) on ok.
 *   - Negative errors: HEX_DSP_ERR_HANDLE (-1) invalid/stale/busy handle;
 *     HEX_DSP_ERR_BUFFER (-2) undersized out_tokens buffer;
 *     HEX_DSP_ERR_INPUT (-3) invalid/oversized config, negative frame_offset, unprepared slot
 *     or cfg shape mismatch, undersized slice, short non-empty bias, or iteration-cap overrun.
 */
float    hex_dsp_quantize_vec_i8(const float *x, uint64_t x_len,
                                 int8_t *xq, uint64_t xq_cap, uint64_t cols);
int32_t  hex_dsp_quantize_matrix_i8(const float *src_a, uint64_t src_a_len,
                                    const float *src_b, uint64_t src_b_len,
                                    int8_t *dst_q, uint64_t dst_q_cap,
                                    float *dst_s, uint64_t dst_s_cap,
                                    uint64_t rows, uint64_t cols_a, uint32_t pack_m64);
int32_t  hex_dsp_matvec_i8(const int8_t *wq, uint64_t wq_len,
                           const float *ws, uint64_t ws_len,
                           const int8_t *xq, uint64_t xq_len,
                           float xs,
                           const float *bias, uint64_t bias_len,
                           float *out, uint64_t out_cap,
                           uint64_t rows, uint64_t cols);
int32_t  hex_dsp_gemm_i8_batch4(const int8_t *wq, uint64_t wq_len,
                                const float *ws, uint64_t ws_len,
                                const int8_t *xq, uint64_t xq_len,
                                const float *xs, uint64_t xs_len,
                                const float *bias, uint64_t bias_len,
                                float *out, uint64_t out_cap,
                                uint64_t nb, uint64_t jn, uint64_t jh);
uint64_t hex_dsp_rnnt_i8_open(void);
void     hex_dsp_rnnt_i8_close(uint64_t handle);
void     hex_dsp_rnnt_i8_reset(uint64_t handle);
int32_t  hex_dsp_rnnt_i8_prepare(uint64_t handle, uint64_t model_key,
                                 const hex_dsp_rnnt_config *cfg);
int32_t  hex_dsp_rnnt_i8_set_layer(uint64_t handle, uint64_t model_key, uint64_t layer,
                                   const float *wx, uint64_t wx_len,
                                   const float *wh, uint64_t wh_len,
                                   const float *b, uint64_t b_len);
int32_t  hex_dsp_rnnt_i8_set_joint(uint64_t handle, uint64_t model_key,
                                   const float *pred_w, uint64_t pred_w_len,
                                   const float *pred_b, uint64_t pred_b_len,
                                   const float *out_w, uint64_t out_w_len,
                                   const float *out_b, uint64_t out_b_len);
int64_t  hex_dsp_rnnt_i8_decode_proj(uint64_t handle, uint64_t model_key,
                                     const hex_dsp_rnnt_config *cfg,
                                     const float *embed_w, uint64_t embed_w_len,
                                     const int32_t *tdt_durations, uint64_t tdt_durations_len,
                                     const float *enc_proj, uint64_t enc_proj_len,
                                     uint64_t t_enc, uint32_t streaming,
                                     uint32_t compute_conf, int32_t frame_offset,
                                     float *io_h, uint64_t io_h_len,
                                     float *io_c, uint64_t io_c_len,
                                     int32_t *io_last_token, uint64_t io_last_token_len,
                                     hex_dsp_rnnt_token *out_tokens, uint64_t out_tokens_cap);
int32_t  hex_dsp_tdt_step(const float *vocab_logits, uint64_t vocab_len,
                          const float *dur_logits, uint64_t dur_len,
                          uint32_t blank_id,
                          const uint32_t *durations, uint64_t durations_len,
                          uint32_t t, uint32_t max_symbols_per_step, uint32_t emitted_at_t,
                          uint32_t *out, uint64_t out_cap);
uint64_t hex_dsp_ctc_collapse(const float *logits, uint64_t logits_len,
                              uint64_t n_frames, uint64_t vocab_size, uint32_t blank_id,
                              uint32_t *out_tokens, uint64_t out_tokens_cap,
                              uint32_t *out_frames, uint64_t out_frames_cap);
uint64_t hex_dsp_suppress_loops(const uint32_t *tokens, uint64_t len,
                                uint64_t max_ngram, uint64_t max_repeats,
                                uint32_t *out, uint64_t out_cap);

uint64_t hex_dsp_agree_open(void);
void     hex_dsp_agree_reset(uint64_t handle);
int64_t  hex_dsp_agree_update(uint64_t handle, const uint32_t *hyp, uint64_t hyp_len,
                              uint32_t *out, uint64_t out_cap);
int64_t  hex_dsp_agree_flush(uint64_t handle, uint32_t *out, uint64_t out_cap);
void     hex_dsp_agree_close(uint64_t handle);

/* ---- Zero-alloc SentencePiece / BPE detokenizer ---- */
uint64_t hex_dsp_vocab_open(const uint8_t *data, uint64_t data_len,
                            const uint32_t *lengths, uint64_t count);
uint64_t hex_dsp_vocab_open_from_gguf(const uint8_t *buf, uint64_t buf_len);
uint64_t hex_dsp_vocab_len(uint64_t handle);
int64_t  hex_dsp_vocab_decode(uint64_t handle, const uint32_t *tokens, uint64_t tokens_len,
                              uint32_t preserve_leading_space,
                              uint8_t *out, uint64_t out_cap);
int64_t  hex_dsp_vocab_decode_gpt2(uint64_t handle, const uint32_t *tokens, uint64_t tokens_len,
                                   uint8_t *out, uint64_t out_cap);
void     hex_dsp_vocab_close(uint64_t handle);

/* ---- Kaldi HTK Mel Fbank + LFR + optional CMVN (SenseVoice / FunASR Nano) ---- */
uint64_t hex_dsp_kaldi_open(uint32_t sample_rate, uint32_t n_mels, uint32_t win_length, uint32_t hop_length,
                            uint32_t lfr_m, uint32_t lfr_n, uint32_t upscale_samples, uint32_t apply_cmvn,
                            const float *cmvn_shift, uint64_t shift_len,
                            const float *cmvn_scale, uint64_t scale_len);
int64_t  hex_dsp_kaldi_out_frames(uint64_t handle, uint64_t n_samples);
int64_t  hex_dsp_kaldi_compute(uint64_t handle, const float *pcm, uint64_t pcm_len,
                               float *out, uint64_t out_cap);
void     hex_dsp_kaldi_close(uint64_t handle);

/* ---- Exact Silero VAD v6.2.3 probability-to-segment hysteresis (transcribe-vad.cpp) ---- */
int64_t  hex_dsp_vad_segments(const float *probs, uint64_t probs_len,
                              int64_t n_samples, int64_t frame_samples,
                              float threshold, float neg_threshold,
                              uint32_t min_speech_ms, uint32_t min_silence_ms,
                              uint32_t speech_pad_ms, uint32_t max_speech_ms,
                              uint32_t min_silence_at_max_speech_ms, uint32_t use_max_possible_silence,
                              int64_t *out_starts, uint64_t starts_cap,
                              int64_t *out_ends, uint64_t ends_cap);

/* ---- Zero-alloc shared UTF-8 transcript text pipeline ---- */
uint64_t hex_dsp_text_normalize_ws(const uint8_t *src, uint64_t src_len,
                                   uint8_t *out, uint64_t out_cap);
uint64_t hex_dsp_text_flatten_line(const uint8_t *src, uint64_t src_len,
                                   uint8_t *out, uint64_t out_cap);
uint64_t hex_dsp_text_truncate_ellipsis(const uint8_t *src, uint64_t src_len,
                                        uint64_t max_bytes,
                                        uint8_t *out, uint64_t out_cap);
int64_t  hex_dsp_text_continuation_join(const uint8_t *prev, uint64_t prev_len,
                                        const uint8_t *next, uint64_t next_len,
                                        uint8_t *out, uint64_t out_cap);
int64_t  hex_dsp_text_replace_literal(const uint8_t *src, uint64_t src_len,
                                      const uint8_t *find, uint64_t find_len,
                                      const uint8_t *replace, uint64_t replace_len,
                                      uint32_t whole_word,
                                      uint8_t *out, uint64_t out_cap);

#ifdef __cplusplus
}
#endif

#endif /* HEX_DSP_H */