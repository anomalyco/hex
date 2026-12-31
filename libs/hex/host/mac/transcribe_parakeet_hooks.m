// Dynamic hex.dsp mel/decode hooks and stream buffer geometry for asr_shim.c.
#include "transcribe_parakeet_hooks.h"
#include "blood_parakeet_dec.h"
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <math.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    __typeof__(&hex_dsp_mel_open_options) mel_open_options;
    __typeof__(&hex_dsp_mel_compute_par) mel_compute_par;
    __typeof__(&hex_dsp_mel_close) mel_close;
    BloodDecoderDsp decoder;
} HexDspTable;

typedef struct {
    void *(*open)(const char *path, int mode);
    void *(*sym)(void *handle, const char *name);
    int (*close)(void *handle);
} HexDspDlOps;

static HexDspTable g_dsp;

static bool save_checkpoint(struct transcribe_parakeet_decode_capture *capture,
                            int index, int token, const float *h, const float *c, int layers, int hidden) {
    @try {
        capture->on_checkpoint(capture->ctx, index, token, h, c, layers, hidden);
        return true;
    } @catch (...) {
        return false;
    }
}

typedef uint32_t (*hex_dsp_abi_version_fn)(void);

static bool hex_dsp_check_abi(hex_dsp_abi_version_fn abi_fn, const char *path) {
    if (!abi_fn) {
        fprintf(stderr, "[blood-hex] hex_dsp missing required symbol hex_dsp_abi_version — rejecting dylib (%s)\n",
                path ? path : "unknown");
        return false;
    }
    uint32_t got = abi_fn();
    if (got != HEX_DSP_ABI_VERSION) {
        fprintf(stderr, "[blood-hex] hex_dsp ABI mismatch (got %u, expected %u) — rejecting dylib (%s)\n",
                got, (unsigned)HEX_DSP_ABI_VERSION, path ? path : "unknown");
        return false;
    }
    return true;
}

static void *hex_dsp_sym_with(void *dl, const char *name, const char *path,
                              void *(*sym_fn)(void *, const char *)) {
    void *sym = (sym_fn ? sym_fn : dlsym)(dl, name);
    if (!sym) {
        fprintf(stderr, "[blood-hex] hex_dsp missing required symbol %s — rejecting dylib (%s)\n",
                name, path ? path : "unknown");
    }
    return sym;
}

static bool hex_dsp_load_from_candidates(const char *const *paths, size_t n, bool fail_closed,
                                         const HexDspDlOps *ops, HexDspTable *out, void **out_dl) {
    if (out) memset(out, 0, sizeof(*out));
    if (out_dl) *out_dl = NULL;
    if (!paths || !out) return false;
    void *(*open_fn)(const char *, int) = (ops && ops->open) ? ops->open : dlopen;
    void *(*sym_fn)(void *, const char *) = (ops && ops->sym) ? ops->sym : dlsym;
    int (*close_fn)(void *) = (ops && ops->close) ? ops->close : dlclose;

    for (size_t i = 0; i < n; ++i) {
        const char *path = paths[i];
        if (!path || path[0] == '\0') {
            if (fail_closed) return false;
            continue;
        }
        void *dl = open_fn(path, RTLD_NOW | RTLD_LOCAL);
        if (!dl) {
            if (fail_closed) {
                const char *err = (open_fn == dlopen) ? dlerror() : "open failed";
                fprintf(stderr, "[blood-hex] hex_dsp failed to open explicit dylib (%s): %s\n",
                        path, err ? err : "unknown error");
                return false;
            }
            continue;
        }
        hex_dsp_abi_version_fn abi_fn = sym_fn(dl, "hex_dsp_abi_version");
        if (!hex_dsp_check_abi(abi_fn, path)) {
            close_fn(dl);
            if (fail_closed) {
                fprintf(stderr, "[blood-hex] hex_dsp explicit dylib failed ABI check — not trying fallbacks (%s)\n", path);
                return false;
            }
            fprintf(stderr, "[blood-hex] hex_dsp warning: skipping incompatible candidate (%s)\n", path);
            continue;
        }
        HexDspTable tbl = {
            .mel_open_options = hex_dsp_sym_with(dl, "hex_dsp_mel_open_options", path, sym_fn),
            .mel_compute_par = hex_dsp_sym_with(dl, "hex_dsp_mel_compute_par", path, sym_fn),
            .mel_close = hex_dsp_sym_with(dl, "hex_dsp_mel_close", path, sym_fn),
            .decoder = {
                .argmax_f32 = hex_dsp_sym_with(dl, "hex_dsp_argmax_f32", path, sym_fn),
                .lstm_gates_step = hex_dsp_sym_with(dl, "hex_dsp_lstm_gates_step", path, sym_fn),
                .joint_activate_add = hex_dsp_sym_with(dl, "hex_dsp_joint_activate_add", path, sym_fn),
                .rnnt_decode_flat = hex_dsp_sym_with(dl, "hex_dsp_rnnt_decode_flat", path, sym_fn),
                .quantize_vec_i8 = hex_dsp_sym_with(dl, "hex_dsp_quantize_vec_i8", path, sym_fn),
                .quantize_matrix_i8 = hex_dsp_sym_with(dl, "hex_dsp_quantize_matrix_i8", path, sym_fn),
                .matvec_i8 = hex_dsp_sym_with(dl, "hex_dsp_matvec_i8", path, sym_fn),
                .gemm_i8_batch4 = hex_dsp_sym_with(dl, "hex_dsp_gemm_i8_batch4", path, sym_fn),
                .rnnt_i8_open = hex_dsp_sym_with(dl, "hex_dsp_rnnt_i8_open", path, sym_fn),
                .rnnt_i8_close = hex_dsp_sym_with(dl, "hex_dsp_rnnt_i8_close", path, sym_fn),
                .rnnt_i8_reset = hex_dsp_sym_with(dl, "hex_dsp_rnnt_i8_reset", path, sym_fn),
                .rnnt_i8_prepare = hex_dsp_sym_with(dl, "hex_dsp_rnnt_i8_prepare", path, sym_fn),
                .rnnt_i8_set_layer = hex_dsp_sym_with(dl, "hex_dsp_rnnt_i8_set_layer", path, sym_fn),
                .rnnt_i8_set_joint = hex_dsp_sym_with(dl, "hex_dsp_rnnt_i8_set_joint", path, sym_fn),
                .rnnt_i8_decode_proj = hex_dsp_sym_with(dl, "hex_dsp_rnnt_i8_decode_proj", path, sym_fn),
                .checkpoint = save_checkpoint,
            },
        };
        if (tbl.mel_open_options && tbl.mel_compute_par && tbl.mel_close &&
            tbl.decoder.argmax_f32 && tbl.decoder.lstm_gates_step &&
            tbl.decoder.joint_activate_add && tbl.decoder.rnnt_decode_flat &&
            tbl.decoder.quantize_vec_i8 && tbl.decoder.quantize_matrix_i8 &&
            tbl.decoder.matvec_i8 && tbl.decoder.gemm_i8_batch4 &&
            tbl.decoder.rnnt_i8_open && tbl.decoder.rnnt_i8_close &&
            tbl.decoder.rnnt_i8_reset && tbl.decoder.rnnt_i8_prepare &&
            tbl.decoder.rnnt_i8_set_layer && tbl.decoder.rnnt_i8_set_joint &&
            tbl.decoder.rnnt_i8_decode_proj) {
            *out = tbl;
            if (out_dl) *out_dl = dl;
            return true;
        }
        close_fn(dl);
        if (fail_closed) {
            fprintf(stderr, "[blood-hex] hex_dsp explicit dylib missing required symbols — not trying fallbacks (%s)\n", path);
            return false;
        }
        fprintf(stderr, "[blood-hex] hex_dsp warning: skipping incomplete candidate (%s)\n", path);
    }
    return false;
}

static bool load_hex_dsp_dylib(void) {
    const char *envp = getenv("BLOOD_HEX_DSP_DYLIB");
    if (envp && envp[0] != '\0') {
        const char *only[1] = { envp };
        return hex_dsp_load_from_candidates(only, 1u, true, NULL, &g_dsp, NULL);
    }
    char cand[3][1024];
    const char *ptrs[3];
    size_t n_cand = 0;
    char exe[1024];
    uint32_t esz = (uint32_t)sizeof(exe);
    if (_NSGetExecutablePath(exe, &esz) == 0) {
        char real[1024];
        const char *base = realpath(exe, real) ? real : exe;
        const char *slash = strrchr(base, '/');
        if (slash) {
            size_t dir_len = (size_t)(slash - base);
            if (dir_len < 900) {
                snprintf(cand[n_cand], sizeof(cand[0]), "%.*s/../Frameworks/libhex_dsp.dylib", (int)dir_len, base);
                ptrs[n_cand] = cand[n_cand];
                n_cand++;
                snprintf(cand[n_cand], sizeof(cand[0]), "%.*s/libhex_dsp.dylib", (int)dir_len, base);
                ptrs[n_cand] = cand[n_cand];
                n_cand++;
            }
        }
    }
    snprintf(cand[n_cand], sizeof(cand[0]), "libhex_dsp.dylib");
    ptrs[n_cand] = cand[n_cand];
    n_cand++;
    return hex_dsp_load_from_candidates(ptrs, n_cand, false, NULL, &g_dsp, NULL);
}

typedef struct {
    uint64_t handle;
    int      n_mels;
    int      n_fft;
    int      win_length;
    int      hop_length;
    int      pad_mode;
    int      normalize;
    float    pre_emphasis;
} HexBloodMelCache;

static pthread_mutex_t    g_blood_mel_mu = PTHREAD_MUTEX_INITIALIZER;
static HexBloodMelCache   g_blood_mel = { 0 };
// Unified RNN-T commits even blank frames. One future frame protects
// soft starts; twenty past frames keep the previous phrase in context
// across pauses. A shorter history can swallow several subsequent words.
int g_blood_buf_left_ms = 1600;
int g_blood_buf_chunk_ms = 80;
int g_blood_buf_right_ms = 80;
static pthread_once_t     g_blood_hooks_once = PTHREAD_ONCE_INIT;

static int blood_parakeet_mel_hook(
    const float *pcm,
    size_t n_samples,
    int n_mels,
    int n_fft,
    int win_length,
    int hop_length,
    float pre_emphasis,
    int pad_mode,
    int normalize,
    float *out_mel,
    int max_frames,
    int *out_n_frames,
    void *user_data
) {
    (void)user_data;
    if (!pcm || !out_mel || !out_n_frames || n_samples < 2 || n_mels <= 0 || max_frames <= 0) return -1;
    pthread_mutex_lock(&g_blood_mel_mu);
    if (g_blood_mel.handle == 0 ||
        g_blood_mel.n_mels != n_mels ||
        g_blood_mel.n_fft != n_fft ||
        g_blood_mel.win_length != win_length ||
        g_blood_mel.hop_length != hop_length ||
        g_blood_mel.pad_mode != pad_mode ||
        g_blood_mel.normalize != normalize ||
        fabsf(g_blood_mel.pre_emphasis - pre_emphasis) > 1e-6f) {
        if (g_blood_mel.handle != 0) {
            g_dsp.mel_close(g_blood_mel.handle);
            g_blood_mel.handle = 0;
        }
        g_blood_mel.handle = g_dsp.mel_open_options(
            16000u, (uint32_t)n_mels, (uint32_t)n_fft, (uint32_t)win_length, (uint32_t)hop_length,
            (uint32_t)pad_mode, 0u /* symmetric Hann */, (uint32_t)normalize,
            pre_emphasis, 0.0f, 8000.0f, 0.0f, 0.0f, 0.0f, NULL, 0u, NULL, 0u);
        g_blood_mel.n_mels = n_mels;
        g_blood_mel.n_fft = n_fft;
        g_blood_mel.win_length = win_length;
        g_blood_mel.hop_length = hop_length;
        g_blood_mel.pad_mode = pad_mode;
        g_blood_mel.normalize = normalize;
        g_blood_mel.pre_emphasis = pre_emphasis;
    }
    if (g_blood_mel.handle == 0) {
        pthread_mutex_unlock(&g_blood_mel_mu);
        return -1;
    }
    int64_t nf = g_dsp.mel_compute_par(
        g_blood_mel.handle, pcm, (uint64_t)n_samples,
        out_mel, (uint64_t)n_mels * (uint64_t)max_frames);
    pthread_mutex_unlock(&g_blood_mel_mu);
    if (nf <= 0 || nf > (int64_t)max_frames) return -1;
    *out_n_frames = (int)nf;
    return 0;
}

static void init_blood_parakeet_hooks(void) {
    const char *mel_env = getenv("BLOOD_HEX_MEL");
    const char *left_env = getenv("BLOOD_HEX_BUF_LEFT_MS");
    if (left_env && left_env[0] != '\0') {
        int lv = atoi(left_env);
        if (lv >= 0 && (lv % 80) == 0 && lv <= 16000) g_blood_buf_left_ms = lv;
    }
    const char *chunk_env = getenv("BLOOD_HEX_BUF_CHUNK_MS");
    if (chunk_env && chunk_env[0] != '\0') {
        int cv = atoi(chunk_env);
        if (cv >= 80 && (cv % 80) == 0 && cv <= 4000) g_blood_buf_chunk_ms = cv;
    }
    const char *right_env = getenv("BLOOD_HEX_BUF_RIGHT_MS");
    if (right_env && right_env[0] != '\0') {
        int rv = atoi(right_env);
        if (rv >= 0 && (rv % 80) == 0 && rv <= 4000) g_blood_buf_right_ms = rv;
    }
    bool loaded = load_hex_dsp_dylib();
    bool mel = loaded && (!mel_env || strcmp(mel_env, "0") != 0);
    const char *decoder = "cpp";
    transcribe_parakeet_decode_hook_fn hook = loaded ? blood_decoder_configure(&decoder) : NULL;
    transcribe_parakeet_set_mel_hook(mel ? blood_parakeet_mel_hook : NULL, NULL);
    transcribe_parakeet_set_decode_hook(hook, &g_dsp.decoder);
    fprintf(stderr, "[blood-hex] parakeet_hooks mel=%s decoder=%s\n", mel ? "blood-par" : "cpp", decoder);
}

void blood_parakeet_install_hooks(void) {
    pthread_once(&g_blood_hooks_once, init_blood_parakeet_hooks);
}
