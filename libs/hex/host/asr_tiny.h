// TinyASR (.tzf / .tzf.gz) backend used by asr_shim.c for models transcribe.cpp cannot load.
#ifndef HEX_ASR_TINY_H
#define HEX_ASR_TINY_H
#include <stdatomic.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct HexTiny HexTiny;

// True when `path` ends in .tzf or .tzf.gz (ASCII case-insensitive).
bool hex_tiny_handles(const char *path);
// Returns NULL with a NUL-terminated reason in `err`.
HexTiny *hex_tiny_load(const char *path, int n_threads, char *err, size_t err_cap);
void hex_tiny_free(HexTiny *t);
uint32_t hex_tiny_n_languages(const HexTiny *t);

// Vocabulary hints for the next run or stream (NULL or 0 terms clears them).
void hex_tiny_set_terms(HexTiny *t, const char *const *terms, size_t n_terms);
// `lang` NULL or "" selects the pack's first language. Returns 0, -1 (see hex_tiny_error) or -2 (aborted).
int hex_tiny_run(HexTiny *t, const float *pcm, size_t n, const char *lang, const atomic_bool *abort_flag);
int hex_tiny_stream_begin(HexTiny *t, const char *lang);
int hex_tiny_stream_feed(HexTiny *t, const float *pcm, size_t n, bool *changed);
int hex_tiny_stream_finish(HexTiny *t);
void hex_tiny_stream_reset(HexTiny *t);
bool hex_tiny_stream_active(const HexTiny *t);

// Results of the last call, owned by `t` and valid until its next run, feed, finish or reset.
const char *hex_tiny_text(const HexTiny *t, size_t *len);
const char *hex_tiny_error(const HexTiny *t);
int32_t hex_tiny_n_rows(const HexTiny *t, bool words);
bool hex_tiny_row(const HexTiny *t, bool words, int32_t idx, int64_t *t0_ms, int64_t *t1_ms,
                  const char **text, size_t *len);
#endif
