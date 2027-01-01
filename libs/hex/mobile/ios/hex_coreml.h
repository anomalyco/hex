#ifndef HEX_COREML_H
#define HEX_COREML_H

#include "hex_mobile.h"

#ifdef __cplusplus
extern "C" {
#endif

// Public Core ML APIs, iOS 18+. Supply a trusted directory with these siblings:
//   Encoder.mlmodelc         mel [1,128,1501], mel_length -> encoder [1,1024,188], encoder_length
//   Decoder.mlmodelc         targets, target_length, h_in, c_in -> decoder [1,640,1], h_out, c_out
//   JointDecision.mlmodelc   encoder_step, decoder_step -> token_id, duration (0..4), token_prob
//   parakeet_vocab.json      object mapping contiguous decimal IDs to UTF-8 pieces
// Lengths, targets, token_id and duration are int32. Other tensors are float32;
// recurrent states are [2,1,640]. Choose matching graphs and vocab from the same
// release. The blank is a graph parameter, never inferred from the JSON length.
// HX_MEL_COREML also requires Preprocessor.mlmodelc: audio_signal [1,240000],
// audio_length [1] -> mel [1,128,1501], mel_length [1]. No weights are included.
typedef enum {
    HX_PARAKEET_V2 = 1024,
    HX_PARAKEET_V3 = 8192
} hx_variant;

typedef enum { HX_MEL_BLOOD = 0, HX_MEL_COREML = 1 } hx_mel_mode;
typedef struct hx_model hx_model;

// Serialize calls per model on one inference worker. Only hx_cancel may run
// concurrently. Wait for it and all work to finish before reuse or destruction.
hx_model *hx_load_with_mel(const char *directory, hx_variant variant, hx_mel_mode mel_mode);
// Equivalent to hx_load_with_mel(directory, variant, HX_MEL_BLOOD).
hx_model *hx_load(const char *directory, hx_variant variant); // NULL on failure
void hx_free(hx_model *model);
void hx_cancel(hx_model *model);

// Use hex_core_step with these event and effect codes. Tags are eight uint64_t
// values. Keep input and output tags separate. See the package README for a loop.
enum hx_event {
    HX_PUMP, HX_PCM, HX_TOUCH_STOP, HX_DRAG_AWAY, HX_STOP, HX_FLUSHED,
    HX_PAUSE, HX_RECONFIGURE, HX_COMPLETED, HX_FAILED, HX_CANCEL, HX_TIMEOUT
};
enum hx_effect {
    HX_NONE, HX_PREPARE, HX_FLUSH, HX_RUN, HX_MERGE, HX_COMMIT, HX_COMMIT_TAIL,
    HX_CANCELLED, HX_ERROR, HX_RESET, HX_GAP
};

// All four operations return a negative value on failure.
// Begin each utterance and handle HX_RESET here, even without audio.
int hx_begin(hx_model *model);
// HX_RUN: pass the tagged slice of mono float32 PCM at 16 kHz. Returns token count.
int64_t hx_window(hx_model *model, const float *pcm, size_t count, const uint64_t tag[8]);
// HX_MERGE or HX_COMMIT_TAIL: accept only the last successful job. Returns total tokens.
int64_t hx_merge(hx_model *model, const uint64_t tag[8]);
// HX_COMMIT or after HX_COMMIT_TAIL: pass the sealed sample count. Returns
// UTF-8 bytes written, without a terminator. Retry with more space on -5.
int64_t hx_commit(hx_model *model, uint64_t samples, uint8_t *out, size_t capacity);

#ifdef __cplusplus
}
#endif
#endif
