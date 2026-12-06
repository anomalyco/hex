#ifndef HEX_TYPING_H
#define HEX_TYPING_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Opaque handle owning a zero-copy HXNM v1 model view + 16-word StateRing (~50 KB). */
typedef struct HxHxnmHandle HxHxnmHandle;

/* Opaque handle owning a zero-copy HEXTM v3/v4 decoder + optional HXKG/HXNM views (~67 KB). */
typedef struct HxDecoderHandle HxDecoderHandle;

/* Status codes returned by hx_hxnm_* and hx_hextm_* functions. */
enum {
    HX_TYPING_OK = 0,
    HX_TYPING_ERR_NULL = -1,
    HX_TYPING_ERR_INVALID_MODEL = -2,
    HX_TYPING_ERR_INVALID_ARG = -3,
    HX_TYPING_ERR_OOM = -4
};

/* Decoder margin/protection policy modes for `hx_hextm_set_policy`. */
enum {
    HX_POLICY_LEGACY = 0,
    HX_POLICY_H1 = 1
};

/* Packed crate ABI version: (major << 16) | (minor << 8) | patch. */
uint32_t hx_typing_version(void);

/*
 * Validate a read-only memory-mapped HXNM v1 buffer and allocate an HxHxnmHandle
 * with an initialized 16-word rollback StateRing (slot 0 initialized to zero state).
 *
 * SAFETY: `bytes[0..len]` must remain valid and immutable until `hx_hxnm_close(handle)`.
 * Returns NULL if `bytes` is NULL or `bytes[0..len]` is not a valid HXNM v1 image.
 */
HxHxnmHandle *hx_hxnm_open_bytes(const uint8_t *bytes, size_t len);

/* Release an HxHxnmHandle allocated by `hx_hxnm_open_bytes` (safe on NULL). */
void hx_hxnm_close(HxHxnmHandle *handle);

/*
 * Reset the StateRing and advance once on `bos_word_id` (typically `<s>` = 0),
 * writing the resulting ring slot index (`0..15`) to `*out_slot`.
 */
int32_t hx_hxnm_reset(HxHxnmHandle *handle, uint32_t bos_word_id, uint32_t *out_slot);

/*
 * Score `count` (1..=32) candidate word IDs against the cached pre-word query `q_{t-1}`
 * stored at `slot` (0 recurrent steps). Higher quantized Q8 log-scores are more likely.
 */
int32_t hx_hxnm_score_candidates(
    const HxHxnmHandle *handle,
    uint32_t slot,
    const uint32_t *candidate_ids,
    size_t count,
    int32_t *out_scores
);

/*
 * Advance the 2-layer CIFG-LSTM by one word (`word_id`) from `prev_slot`, store the new
 * state + pre-word query `q_t` into the next ring slot, and write that slot to `*out_next_slot`.
 */
int32_t hx_hxnm_step(
    HxHxnmHandle *handle,
    uint32_t prev_slot,
    uint32_t word_id,
    uint32_t *out_next_slot
);

/*
 * Scan all V=20,000 vocabulary words against `slot`'s pre-word query `q_{t-1}` and write
 * up to `k` (1..=16) highest-scoring next-word IDs and Q8 scores (excluding `<s>` = 0).
 */
int32_t hx_hxnm_next_words(
    const HxHxnmHandle *handle,
    uint32_t slot,
    size_t k,
    uint32_t *out_word_ids,
    int32_t *out_scores,
    size_t *out_count
);

/*
 * Score up to 6 snapshotted `t-1` candidate word IDs (`prev_candidates[0..count]`) followed
 * causally by `curr_word_id` starting from `slot_t_minus_2`:
 *   out_joint_scores[i] = score(c_i | h_{t-2}) + score(curr_word_id | step(h_{t-2}, c_i))
 */
int32_t hx_hxnm_retro_score(
    const HxHxnmHandle *handle,
    uint32_t slot_t_minus_2,
    const uint32_t *prev_candidates,
    size_t count,
    uint32_t curr_word_id,
    int32_t *out_joint_scores
);

/*
 * Validate a read-only HEXTM v3 or v4 byte buffer and allocate an HxDecoderHandle
 * initialized with the language's default QWERTY layout and `HX_POLICY_H1`.
 *
 * SAFETY: `bytes[0..len]` must remain valid and immutable until `hx_hextm_close(handle)`.
 */
HxDecoderHandle *hx_hextm_open_bytes(const uint8_t *bytes, size_t len);

/* Release an HxDecoderHandle allocated by `hx_hextm_open_bytes` (safe on NULL). */
void hx_hextm_close(HxDecoderHandle *handle);

/* Return the opened HEXTM format version (3 or 4), or 0 if `handle` is NULL. */
uint32_t hx_hextm_version(const HxDecoderHandle *handle);

/* Return the total vocabulary count of `handle`, or 0 if `handle` is NULL. */
size_t hx_hextm_word_count(const HxDecoderHandle *handle);

/* Switch decoder policy (`HX_POLICY_LEGACY` = 0, `HX_POLICY_H1` = 1). */
int32_t hx_hextm_set_policy(HxDecoderHandle *handle, uint32_t policy_mode);

/* Attach (or detach when `bytes == NULL && len == 0`) a read-only HXKG v1 buffer. */
int32_t hx_hextm_attach_hxkg_bytes(HxDecoderHandle *handle, const uint8_t *bytes, size_t len);

/* Attach (or detach when `bytes == NULL && len == 0`) a read-only HXNM v1 buffer with `lambda` in [0, 1]. */
int32_t hx_hextm_attach_hxnm_bytes(
    HxDecoderHandle *handle,
    const uint8_t *bytes,
    size_t len,
    float lambda
);

/* Write UTF-8 bytes of `word_id` into `out_utf8[0..out_cap]` and store length in `*out_len`. */
int32_t hx_hextm_word_bytes(
    const HxDecoderHandle *handle,
    uint32_t word_id,
    uint8_t *out_utf8,
    size_t out_cap,
    size_t *out_len
);

/* Write up to `k` (1..=16) predicted next-word IDs (`prev2_id`/`prev1_id` < 0 means absent). */
int32_t hx_hextm_next_words(
    const HxDecoderHandle *handle,
    int64_t prev2_id,
    int64_t prev1_id,
    size_t k,
    uint32_t *out_word_ids,
    size_t *out_count
);

/*
 * Decode a single UTF-8 word (`typed_utf8[0..typed_len]`) with optional `tap_count` (x, y)
 * pairs (`tap_xy` = `[x0, y0, ...]`, or NULL with `tap_count == 0` for center taps), writing
 * the decoded UTF-8 text into `out_utf8[0..*out_len]` and setting `*out_replaced` to 0 or 1.
 */
int32_t hx_hextm_decode_word(
    HxDecoderHandle *handle,
    const uint8_t *typed_utf8,
    size_t typed_len,
    const float *tap_xy,
    size_t tap_count,
    int64_t prev2_id,
    int64_t prev1_id,
    int32_t literal_is_valid,
    uint8_t *out_utf8,
    size_t out_cap,
    size_t *out_len,
    int32_t *out_replaced
);

#ifdef __cplusplus
}
#endif

#endif /* HEX_TYPING_H */