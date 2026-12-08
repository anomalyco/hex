/* tstt: tiny speech-to-text inference engine (C99, no dependencies).
 * Runs NeMo Conformer-CTC and FastConformer hybrid TDT/CTC models converted with tools/convert.py. Offline
 * (whole-utterance) mode. Files with a TDT head decode with greedy TDT by default (TSTT_FLAG_CTC: CTC head). */
#ifndef TSTT_H
#define TSTT_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

typedef struct tstt_model tstt_model;
typedef struct tstt_state tstt_state;

/* Load-time options (bitmask for tstt_load_ex / tstt_load_from_memory_ex). The defaults (0) are the fastest
 * measured configuration; the flags exist for A/B measurement and for special targets. */
#define TSTT_FLAG_Q4_GROUPED 1       /* keep int4 weights grouped (one scale per 16/32 weights, slower kernel)
                                        instead of requantizing them to per-channel int8 at load */
#define TSTT_FLAG_F32_ATTENTION 2    /* quantized models: keep QK^T, QP^T and AV in fp32 instead of int8 */
#define TSTT_FLAG_BASELINE_KERNELS 4 /* ignore optional CPU features (arm64 dotprod, x86 AVX2) */
#define TSTT_FLAG_DEQUANT 8          /* dequantize int8/int4/f16 weights to fp32 at load (useful with the Accelerate
                                        build, where fp32 GEMM is the fastest path) */
#define TSTT_FLAG_NO_VNNI 16         /* x86: use the AVX2 table even if the CPU has AVX-VNNI (A/B measurement) */
#define TSTT_FLAG_CTC 32             /* decode with the CTC head even if the file also has a TDT head (TDT is the
                                        default for such files: more accurate, slightly slower) */
#define TSTT_FLAG_NO_FP16 64         /* arm64: no f16 GEMM even if the CPU has FP16 arithmetic (f16 weights are then
                                        widened to f32 at load; A/B measurement) */
#define TSTT_FLAG_NO_POS_CACHE 128  /* int8 attention: recompute the position rows every utterance instead of
                                        caching them per model (A/B measurement; results are the same) */
#define TSTT_FLAG_FAST_LSTM 256      /* TDT: LSTM sigmoid / tanh on the vectorized exp of the kernel table instead of
                                        libm expf / tanhf (faster decoding; the LSTM state differs in the last bits) */
#define TSTT_FLAG_NO_FILE_ROWSUMS 512 /* x86 AVX-VNNI: compute the int8 weight row sums at load even when the file stores
                                        them (tools/add_rowsums.py; A/B measurement; results are the same) */

/* Load a .tstt file. Weights are memory-mapped (int4 weights are unpacked onto the heap). The file is fully
 * validated (sizes, offsets, shapes against the hyper-parameters); a malformed file returns NULL, never crashes.
 * Returns NULL on any error (a message goes to stderr). */
tstt_model *tstt_load(const char *path);
tstt_model *tstt_load_ex(const char *path, int flags);
/* Use a model image already in memory (e.g. flash on a microcontroller, or a WASM heap buffer).
 * The buffer must stay alive and be 64-byte aligned (checked). */
tstt_model *tstt_load_from_memory(const void *buf, size_t size);
tstt_model *tstt_load_from_memory_ex(const void *buf, size_t size, int flags);
void tstt_free(tstt_model *m);

/* Maximum input length accepted by tstt_transcribe (1 hour). Attention is O(T^2), so for long recordings prefer
 * tstt_transcribe_chunked() which keeps memory and compute linear in audio length. */
#define TSTT_MAX_SAMPLES (16000 * 3600)

/* Transcribe 16 kHz mono float samples in [-1, 1]. Writes a NUL-terminated lowercase transcript.
 * Returns the transcript length (0 = nothing recognized, including audio too short to produce a frame), or -1 on
 * error: NULL model, n_samples < 0 or > TSTT_MAX_SAMPLES, NaN/Inf samples, or out of memory.
 * tstt_transcribe uses the model's default state (not thread-safe); for concurrent sessions on one shared immutable
 * model (or a caller-provided static arena on embedded targets), use tstt_state below. */
int tstt_transcribe(tstt_model *m, const float *audio, int n_samples, char *out, size_t out_cap);

/* Long-audio chunked transcription: splits audio at low-energy pauses into windows of up to max_chunk_s seconds
 * (default 20.0f if <= 0), transcribes windows concurrently across the model's thread pool on one shared immutable
 * model, and joins transcripts in exact chronological order (deterministic across any thread count). */
int tstt_transcribe_chunked(tstt_model *m, const float *audio, int n_samples, float max_chunk_s, char *out, size_t out_cap);

/* Per-session mutable state (work arena, quantization scratch, optional position cache, thread pool).
 * An immutable tstt_model loaded once (e.g. from XIP flash or mmap) can be shared concurrently by multiple states. */
tstt_state *tstt_state_new(const tstt_model *m);
void tstt_state_free(tstt_state *st);
/* Attach a caller-provided 64-byte-aligned arena buffer (never freed or reallocated by tstt; pass NULL to return to
 * heap allocation). Returns 0 on success, -1 on bad arguments or alignment. */
int tstt_state_set_arena(tstt_state *st, void *buf, size_t cap);
/* Exact arena bytes needed by tstt_transcribe_state() for n_samples at the given thread count (0 if too short). */
size_t tstt_state_arena_bytes(const tstt_model *m, int n_samples, int threads);
int tstt_state_set_threads(tstt_state *st, int n);
int tstt_state_get_threads(const tstt_state *st);
void tstt_state_bytes(const tstt_state *st, size_t *arena, size_t *pos_cache, int *pos_cache_frames);
int tstt_transcribe_state(const tstt_model *m, tstt_state *st, const float *audio, int n_samples, char *out, size_t out_cap);

/* Threads (default 1). n > 1 starts a pool of n-1 worker threads owned by the model; GEMMs are split along output
 * columns, attention along (head, query block), elementwise work along rows. Transcripts are bit-identical for any
 * thread count. Returns the number of threads now in use (1 if threads are unavailable or compiled out with
 * -DTSTT_NO_THREADS). Idle workers sleep after ~0.1 ms. Not thread-safe with a concurrent tstt_transcribe. */
int tstt_set_threads(tstt_model *m, int n);
int tstt_get_threads(const tstt_model *m);

/* Debug: if set, intermediate activations are written as raw float32 files into this directory
 * (mel.f32 [T][80], sub.f32 [T'][d], l00..lNN.f32 [T'][d], logits.f32 [T'][V+1]). */
void tstt_set_dump_dir(tstt_model *m, const char *dir);
const char *tstt_info(const tstt_model *m); /* human readable summary */
/* Heap the model keeps between utterances: the work arena (grown to the longest utterance so far) and the int8
 * attention position-row cache (TSTT_FLAG_NO_POS_CACHE: none), which serves utterances up to pos_cache_frames
 * encoder frames. Any pointer may be NULL. */
void tstt_session_bytes(const tstt_model *m, size_t *arena, size_t *pos_cache, int *pos_cache_frames);

/* Error code returned by tstt_transcribe* when stopped by tstt_state_cancel / tstt_cancel or a cancel callback. */
#define TSTT_ERR_CANCELLED (-2)

/* One SentencePiece (U+2581 '▁') grouped word and its [start_ms, end_ms) span in the input audio.
 * text_off and text_len index the NUL-terminated UTF-8 transcript written to out (never empty, no spaces). */
typedef struct {
    int32_t start_ms;
    int32_t end_ms;
    size_t text_off;
    size_t text_len;
} tstt_word;

typedef int (*tstt_cancel_fn)(void *user);

/* Cancellation (checked before subsampling, at every Conformer layer, at every TDT/CTC decode step, and between
 * chunks):
 * - tstt_state_cancel / tstt_cancel are safe to call from any thread while a transcription runs; they set an atomic
 *   flag on the state (cleared when the cancelled call returns or via tstt_state_reset_cancel).
 * - tstt_state_set_cancel / tstt_set_cancel configure an optional predicate before/after a transcription (pass NULL
 *   to clear; not concurrent with an active transcription on the same state). */
void tstt_state_cancel(tstt_state *st);
void tstt_state_reset_cancel(tstt_state *st);
void tstt_state_set_cancel(tstt_state *st, tstt_cancel_fn fn, void *user);
void tstt_cancel(tstt_model *m);
void tstt_set_cancel(tstt_model *m, tstt_cancel_fn fn, void *user);

/* Transcribe with '▁'-grouped word timestamps: each token emitted at encoder frame step with TDT duration dur
 * contributes [step * frame_ms, (step + max(dur, 1)) * frame_ms) (frame_ms = 80 ms for x8 FastConformer, 40 ms for
 * x4 Conformer). Writes up to words_cap entries to words (may be NULL if words_cap == 0) and stores the total
 * number of words recognized in *n_words (if non-NULL). Returns transcript byte length, -1 on error, or
 * TSTT_ERR_CANCELLED (-2) if cancelled. */
int tstt_transcribe_state_words(const tstt_model *m, tstt_state *st, const float *audio, int n_samples, char *out,
                                size_t out_cap, tstt_word *words, size_t words_cap, size_t *n_words);
int tstt_transcribe_words(tstt_model *m, const float *audio, int n_samples, char *out, size_t out_cap,
                          tstt_word *words, size_t words_cap, size_t *n_words);
int tstt_transcribe_chunked_words(tstt_model *m, const float *audio, int n_samples, float max_chunk_s, char *out,
                                  size_t out_cap, tstt_word *words, size_t words_cap, size_t *n_words);

/* Group raw SentencePiece token pieces and (step, dur) encoder-frame coordinates into a single-space-separated
 * transcript out and '▁'-grouped words spans (frame_ms ms per encoder frame, shifted by offset_ms). */
size_t tstt_format_words(const char *const *pieces, const int *steps, const int *durs, int n_tokens, int frame_ms,
                         int32_t offset_ms, char *out, size_t out_cap, tstt_word *words, size_t words_cap,
                         size_t *n_words);

#ifdef __cplusplus
}
#endif
#endif
