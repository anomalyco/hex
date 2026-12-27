#pragma once
#include <stdbool.h>
#include "transcribe.h"
#include "transcribe/parakeet.h"
#include "../../hex_dsp/hex_dsp.h"

// Borrowed for the lifetime of the hook. Use the dylib's actual ABI, including
// pointer qualifiers, rather than hand-maintaining parallel typedefs here.
typedef struct {
    __typeof__(&hex_dsp_argmax_f32) argmax_f32;
    __typeof__(&hex_dsp_lstm_gates_step) lstm_gates_step;
    __typeof__(&hex_dsp_joint_activate_add) joint_activate_add;
    __typeof__(&hex_dsp_rnnt_decode_flat) rnnt_decode_flat;
    // The Obj-C bridge catches exceptions from transcribe.cpp's vector growth.
    bool (*checkpoint)(struct transcribe_parakeet_decode_capture *, int, int,
                       const float *, const float *, int, int);
} BloodDecoderDsp;

// Configure once before opening any model. Pass the DSP table as hook user data.
transcribe_parakeet_decode_hook_fn blood_decoder_configure(const char **name);
void blood_decoder_reset(void);

#if defined(__aarch64__)
// Row-major weights [rows, cols], one scale per row. Bias may be NULL.
void blood_quantize_rows_i8(const float *src, int8_t *dst, float *scales, int rows, int cols);
void blood_matvec_i8(const int8_t *weights, const float *scales, const int8_t *x, float x_scale,
                     const float *bias, float *out, int rows, int cols, int threads);
#endif
