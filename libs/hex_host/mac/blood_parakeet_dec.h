#pragma once
#include <stdbool.h>
#include <stdint.h>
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
    __typeof__(&hex_dsp_quantize_vec_i8) quantize_vec_i8;
    __typeof__(&hex_dsp_quantize_matrix_i8) quantize_matrix_i8;
    __typeof__(&hex_dsp_matvec_i8) matvec_i8;
    __typeof__(&hex_dsp_gemm_i8_batch4) gemm_i8_batch4;
    __typeof__(&hex_dsp_rnnt_i8_open) rnnt_i8_open;
    __typeof__(&hex_dsp_rnnt_i8_close) rnnt_i8_close;
    __typeof__(&hex_dsp_rnnt_i8_reset) rnnt_i8_reset;
    __typeof__(&hex_dsp_rnnt_i8_prepare) rnnt_i8_prepare;
    __typeof__(&hex_dsp_rnnt_i8_set_layer) rnnt_i8_set_layer;
    __typeof__(&hex_dsp_rnnt_i8_set_joint) rnnt_i8_set_joint;
    __typeof__(&hex_dsp_rnnt_i8_decode_proj) rnnt_i8_decode_proj;
    // The Obj-C bridge catches exceptions from transcribe.cpp's vector growth.
    bool (*checkpoint)(struct transcribe_parakeet_decode_capture *, int, int,
                       const float *, const float *, int, int);
} BloodDecoderDsp;

// Configure once before opening any model. Pass the DSP table as hook user data.
transcribe_parakeet_decode_hook_fn blood_decoder_configure(const char **name);
void blood_decoder_reset(void);

#if defined(__aarch64__)
// Minimal runtime-dispatched ARM64 SME2 (Apple M4/M5, SVL=64B) INT8 GEMV shim.
// All NEON SDOT, quantization, m64xk4 packing, batch-4 GEMM, LSTM gates, and the
// 1-thread greedy decoder live in pure Blood (libs/hex_dsp/rnnt_i8_*.blood).
bool blood_has_sme2(void);
void blood_sme2_gemv_i8_m64(const int8_t * __restrict Wp, const float * __restrict Ws,
                            const int8_t * __restrict xq, float xs,
                            const float * __restrict bias, float * __restrict out,
                            int rows, int cols);
#endif