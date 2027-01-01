// Thin synchronous C11 shim over anomalyco/transcribe.cpp (macOS, Linux, Windows),
// plus TinyASR for .tzf packs (macOS, asr_tiny.c).
// Zero business logic, threads, queues, or vocab parsing; see libs/hex/asr/.
#include "hex_host.h"
#include "transcribe.h"
#include "transcribe/parakeet.h"
#ifdef __APPLE__
#include "asr_tiny.h"
#include "blood_parakeet_dec.h"
#include "transcribe_parakeet_hooks.h"
#else
typedef struct HexTiny HexTiny;
#endif
#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#else
#include <pthread.h>
#ifndef __APPLE__
#include <unistd.h>
#if defined(__linux__) && defined(_GNU_SOURCE)
#include <sched.h>
#endif
#endif
#endif
#include <stdatomic.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define HEX_VOCAB_MAX_TERMS       512u
#define HEX_VOCAB_MAX_SOUNDS_LIKE 1024u

typedef struct {
    struct transcribe_model   *model;
    struct transcribe_session *session;
    HexTiny                   *tiny;  // set instead of model/session for TinyASR packs
    atomic_bool                abort_flag;
    const char                *last_text;
    uint64_t                   last_text_len;
} HexAsrShim;

typedef void (*hex_asr_exit_fn)(void);

static atomic_bool              g_log_inited = false;
#ifdef _WIN32
static SRWLOCK                  g_err_mu = SRWLOCK_INIT;
static SRWLOCK                  g_anchor_mu = SRWLOCK_INIT;
static INIT_ONCE                g_vk_once = INIT_ONCE_STATIC_INIT;
static bool                     g_vk_ready = false;
#define HEX_ASR_LOCK(m)         AcquireSRWLockExclusive(&(m))
#define HEX_ASR_UNLOCK(m)       ReleaseSRWLockExclusive(&(m))
#else
static pthread_mutex_t          g_err_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t          g_anchor_mu = PTHREAD_MUTEX_INITIALIZER;
#define HEX_ASR_LOCK(m)         pthread_mutex_lock(&(m))
#define HEX_ASR_UNLOCK(m)       pthread_mutex_unlock(&(m))
#endif
static char                     g_last_err[512];
static atomic_uint_fast64_t     g_anchor_box = 0;
static atomic_bool              g_atexit_armed = false;
static _Atomic(hex_asr_exit_fn) g_shutdown_cb = NULL;
static _Thread_local bool       g_in_retire_thread = false;

static bool on_asr_abort(void *user_data) {
    const HexAsrShim *s = (const HexAsrShim *)user_data;
    return s && atomic_load_explicit(&s->abort_flag, memory_order_acquire);
}

static void on_process_exit(void) {
    if (g_in_retire_thread || atomic_load_explicit(&g_anchor_box, memory_order_acquire) == 0) return;
    hex_asr_exit_fn cb = atomic_load_explicit(&g_shutdown_cb, memory_order_acquire);
    if (cb) cb();
}

void hex_asr_shim_anchor_lock(void) { HEX_ASR_LOCK(g_anchor_mu); }
void hex_asr_shim_anchor_unlock(void) { HEX_ASR_UNLOCK(g_anchor_mu); }
uint64_t hex_asr_shim_anchor_get(void) { return atomic_load_explicit(&g_anchor_box, memory_order_acquire); }
void hex_asr_shim_anchor_set(uint64_t id) { atomic_store_explicit(&g_anchor_box, id, memory_order_release); }

// Armed lazily after backend init (or first retire) so LIFO atexit drains before ggml destructors.
void hex_asr_shim_arm_atexit(hex_asr_exit_fn cb) {
    bool expected = false;
    if (cb && atomic_compare_exchange_strong(&g_atexit_armed, &expected, true)) {
        atomic_store_explicit(&g_shutdown_cb, cb, memory_order_release);
        (void)atexit(on_process_exit);
    }
}

static atomic_bool g_log_last_err = false;

// Forward only error-level transcribe.cpp / ggml diagnostics (and their
// continuation lines) when verbose logging is off, so backend failures such as
// TRANSCRIBE_ERR_BACKEND (8) keep their underlying cause in stderr.log.
static void on_transcribe_error_log(transcribe_log_level level, const char *msg, void *user_data) {
    (void)user_data;
    if (!msg || msg[0] == '\0') return;
    if (level == TRANSCRIBE_LOG_LEVEL_ERROR) {
        atomic_store_explicit(&g_log_last_err, true, memory_order_relaxed);
        size_t len = strlen(msg);
        if (msg[len - 1u] == '\n') {
            (void)fprintf(stderr, "[blood-hex] asr_err: %s", msg);
        } else {
            (void)fprintf(stderr, "[blood-hex] asr_err: %s\n", msg);
        }
    } else if (level == TRANSCRIBE_LOG_LEVEL_CONT) {
        if (atomic_load_explicit(&g_log_last_err, memory_order_relaxed)) {
            (void)fputs(msg, stderr);
        }
    } else {
        atomic_store_explicit(&g_log_last_err, false, memory_order_relaxed);
    }
}

void hex_asr_shim_init_logging(uint64_t verbose) {
    bool expected = false;
    if (!atomic_compare_exchange_strong(&g_log_inited, &expected, true) || verbose) return;
    const char *env = getenv("BLOOD_HEX_VERBOSE");
    if (!env || env[0] == '\0' || env[0] == '0') transcribe_log_set(on_transcribe_error_log, NULL);
}

void hex_asr_shim_log(const uint8_t *bytes, size_t len) {
    if (bytes && len > 0) (void)fwrite(bytes, 1, len, stderr);
}

void hex_asr_shim_set_error(const uint8_t *msg, size_t len) {
    HEX_ASR_LOCK(g_err_mu);
    uint64_t n = (msg && len > 0) ? hex_utf8_safe_prefix((const char *)msg, len, sizeof(g_last_err) - 1u) : 0u;
    if (n > 0) memcpy(g_last_err, msg, (size_t)n);
    g_last_err[n] = '\0';
    HEX_ASR_UNLOCK(g_err_mu);
}

uint64_t hex_asr_shim_last_error(uint8_t *out, size_t out_cap) {
    HEX_ASR_LOCK(g_err_mu);
    uint64_t n = hex_utf8_safe_prefix(g_last_err, strlen(g_last_err), out_cap);
    if (out && n > 0) memcpy(out, g_last_err, (size_t)n);
    HEX_ASR_UNLOCK(g_err_mu);
    return n;
}

static uint64_t fmt_err(uint8_t *out, size_t cap, const char *where, int st, const char *lit, bool record) {
    char buf[512];
    if (lit) {
        snprintf(buf, sizeof(buf), "%s", lit);
    } else {
        const char *s = transcribe_status_string(st);
        const char *txt = s ? s : "unknown";
        if (where) snprintf(buf, sizeof(buf), "%s: %s (%d)", where, txt, st);
        else snprintf(buf, sizeof(buf), "%s (%d)", txt, st);
    }
    size_t len = strlen(buf);
    if (record) hex_asr_shim_set_error((const uint8_t *)buf, len);
    uint64_t n = hex_utf8_safe_prefix(buf, len, cap);
    if (out && n > 0) memcpy(out, buf, (size_t)n);
    return n;
}

static int64_t fail_meta(uint64_t *meta, size_t mcap, uint8_t *out, size_t ocap, int st, const char *lit) {
    uint64_t n = fmt_err(out, ocap, NULL, st, lit, false);
    if (meta && mcap >= 1u) meta[0] = n;
    if (meta && mcap >= 2u) meta[1] = (st > 0) ? (uint64_t)st : 0u;
    return -1;
}

void hex_asr_shim_set_worker_qos(uint32_t qos) {
    if (qos == 1u) g_in_retire_thread = true;
#ifdef __APPLE__
    (void)pthread_set_qos_class_self_np(qos == 0u ? QOS_CLASS_USER_INTERACTIVE : QOS_CLASS_UTILITY, 0);
#elif defined(_WIN32)
    (void)SetThreadPriority(GetCurrentThread(),
                            qos == 0u ? THREAD_PRIORITY_ABOVE_NORMAL : THREAD_PRIORITY_BELOW_NORMAL);
#endif
}

#ifdef _WIN32
typedef int32_t (WINAPI *hex_vk_enum_ver_fn)(uint32_t *api_version);

// Probes System32 vulkan-1.dll for Vulkan 1.2+ before ggml registers backends so a
// missing or legacy loader never triggers the delay-loaded vulkan-1.dll import.
static BOOL CALLBACK win_probe_vulkan_cb(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once; (void)param; (void)ctx;
    const char *obs = getenv("DISABLE_VULKAN_OBS_CAPTURE");
    if (!obs || obs[0] == '\0') {
        (void)_putenv_s("DISABLE_VULKAN_OBS_CAPTURE", "1");
    }
    bool ok = false;
    const char *disabled = getenv("GGML_DISABLE_VULKAN");
    if (!disabled || disabled[0] == '\0') {
        HMODULE vk = LoadLibraryExW(L"vulkan-1.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (vk) {
            FARPROC gipa = GetProcAddress(vk, "vkGetInstanceProcAddr");
            FARPROC feat2 = GetProcAddress(vk, "vkGetPhysicalDeviceFeatures2");
            FARPROC enum_ver_raw = GetProcAddress(vk, "vkEnumerateInstanceVersion");
            if (gipa && feat2 && enum_ver_raw) {
                hex_vk_enum_ver_fn enum_ver = (hex_vk_enum_ver_fn)(uintptr_t)enum_ver_raw;
                uint32_t ver = 0;
                if (enum_ver(&ver) == 0) {
                    uint32_t major = (ver >> 22) & 0x7Fu;
                    uint32_t minor = (ver >> 12) & 0x3FFu;
                    ok = (major > 1u) || (major == 1u && minor >= 2u);
                }
            }
            if (!ok) {
                (void)FreeLibrary(vk);
            }
        }
    }
    if (!ok) {
        (void)_putenv_s("GGML_DISABLE_VULKAN", "1");
        struct transcribe_backend_init_params bp;
        transcribe_backend_init_params_init(&bp);
        bp.allowed_backends = TRANSCRIBE_BACKEND_MASK_CPU;
        (void)transcribe_init_backends_ex(&bp);
    }
    g_vk_ready = ok;
    return TRUE;
}

static bool win_vulkan_ready(void) {
    (void)InitOnceExecuteOnce(&g_vk_once, win_probe_vulkan_cb, NULL, NULL);
    return g_vk_ready;
}
#endif

void hex_asr_shim_buf_geometry(int32_t *out, size_t cap) {
    if (!out || cap < 3u) return;
#ifdef __APPLE__
    hex_asr_shim_init_logging(0);
    blood_parakeet_install_hooks();
    out[0] = (int32_t)g_blood_buf_left_ms;
    out[1] = (int32_t)g_blood_buf_chunk_ms;
    out[2] = (int32_t)g_blood_buf_right_ms;
#else
    const char *names[3] = { "BLOOD_HEX_BUF_LEFT_MS", "BLOOD_HEX_BUF_CHUNK_MS", "BLOOD_HEX_BUF_RIGHT_MS" };
    // Default chunk_ms to 640 ms on non-Apple/CPU (macOS keeps 1600/80/80 via hooks above).
    const int32_t defaults[3] = { -1, 640, -1 };
    for (int i = 0; i < 3; i++) {
        const char *e = getenv(names[i]);
        out[i] = (e && e[0] != '\0') ? (int32_t)atoi(e) : defaults[i];
    }
#endif
}

static bool asr_starts_ci(const char *s, const char *prefix_lower) {
    while (*prefix_lower) {
        unsigned char c = (unsigned char)*s++;
        if (c >= 'A' && c <= 'Z') c = (unsigned char)(c + ('a' - 'A'));
        if (c != (unsigned char)*prefix_lower++) return false;
    }
    return true;
}

// Matches hex.asr.Backend: 0 = cpu, 1 = metal, 2 = vulkan.
static uint64_t asr_backend_code(const struct transcribe_model *model, transcribe_backend_request req) {
    const char *name = transcribe_model_backend(model);
    if (name && name[0] != '\0') {
        if (asr_starts_ci(name, "metal")) return 1u;
        if (asr_starts_ci(name, "vulkan")) return 2u;
        if (asr_starts_ci(name, "cpu")) return 0u;
    }
    if (req == TRANSCRIBE_BACKEND_METAL) return 1u;
    if (req == TRANSCRIBE_BACKEND_VULKAN) return 2u;
    return 0u;
}

#ifndef __APPLE__
static int asr_usable_logical_cpus(void) {
#ifdef _WIN32
    DWORD_PTR proc_mask = 0, sys_mask = 0;
    if (GetProcessAffinityMask(GetCurrentProcess(), &proc_mask, &sys_mask) && proc_mask != 0) {
        int n = 0;
        for (DWORD_PTR m = proc_mask; m != 0; m &= (m - 1u)) n++;
        if (n > 0) return n;
    }
    SYSTEM_INFO si;
    GetSystemInfo(&si);
    return si.dwNumberOfProcessors > 0 ? (int)si.dwNumberOfProcessors : 1;
#else
#if defined(__linux__) && defined(_GNU_SOURCE)
    cpu_set_t set;
    CPU_ZERO(&set);
    if (sched_getaffinity(0, sizeof(set), &set) == 0) {
        int n = CPU_COUNT(&set);
        if (n > 0) return n;
    }
#endif
    long n = sysconf(_SC_NPROCESSORS_ONLN);
    return n > 0 ? (int)n : 1;
#endif
}

#ifdef _WIN32
static int asr_physical_cores(int fallback) {
    DWORD len = 0;
    if (GetLogicalProcessorInformationEx(RelationProcessorCore, NULL, &len) ||
        GetLastError() != ERROR_INSUFFICIENT_BUFFER || len == 0) {
        return fallback;
    }
    uint8_t *buf = (uint8_t *)malloc((size_t)len);
    if (!buf) return fallback;
    int cores = 0;
    if (GetLogicalProcessorInformationEx(RelationProcessorCore,
                                         (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)(void *)buf, &len)) {
        // RelationProcessorCore entries are smaller than sizeof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX).
        const DWORD hdr = (DWORD)offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Processor);
        DWORD off = 0;
        while (off <= len && hdr <= len - off) {
            const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *info =
                (const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *)(const void *)(buf + off);
            if (info->Size < hdr || info->Size > len - off) break;
            if (info->Relationship == RelationProcessorCore) cores++;
            off += info->Size;
        }
    }
    free(buf);
    return cores > 0 ? cores : fallback;
}
#endif
#endif

// Resolves n_threads after model load (and any Vulkan-to-CPU fallback).
// Explicit values clamp to 1..64; 0 selects a backend-aware default.
static int asr_resolve_threads(uint64_t requested, uint64_t backend) {
    if (requested > 0u) return requested > 64u ? 64 : (int)requested;
#ifdef __APPLE__
    (void)backend;
    return 4;
#else
    int usable = asr_usable_logical_cpus();
    if (backend == 2u) {
        // Keep Vulkan's CPU-side decoder pool at <= 4 threads to avoid ggml
        // barrier spin-wait spikes under heavy host CPU load.
        return usable > 4 ? 4 : usable;
    }
    int cpu = usable;
#ifdef _WIN32
    int phys = asr_physical_cores(usable);
    if (phys < cpu) cpu = phys;
#endif
    // Match transcribe.cpp's default_n_threads(8) cap and leave UI headroom.
    return cpu > 8 ? 8 : cpu;
#endif
}

#ifdef __APPLE__
static uint64_t load_tiny(const char *path, uint64_t n_threads, uint64_t *out_caps, size_t caps_cap,
                          char *err, size_t err_cap) {
    HexTiny *tiny = hex_tiny_load(path, asr_resolve_threads(n_threads, 0u), err, err_cap);
    if (!tiny) return 0;
    HexAsrShim *h = (HexAsrShim *)calloc(1, sizeof(*h));
    if (!h) { hex_tiny_free(tiny); snprintf(err, err_cap, "out of memory"); return 0; }
    h->tiny = tiny;
    atomic_init(&h->abort_flag, false);
    if (out_caps && caps_cap >= 6u) {
        memset(out_caps, 0, caps_cap * sizeof(*out_caps));
        out_caps[0] = 1u;                          // streaming
        out_caps[3] = hex_tiny_n_languages(tiny);
        out_caps[4] = 1u;                          // vocabulary terms
    }
    hex_asr_shim_set_error(NULL, 0);
    return (uint64_t)(uintptr_t)h;
}

static int64_t tiny_fail(const HexAsrShim *s, uint64_t *meta, size_t mcap, uint8_t *out, size_t ocap) {
    return fail_meta(meta, mcap, out, ocap, 0, hex_tiny_error(s->tiny));
}
#endif

uint64_t hex_asr_shim_load(const uint8_t *path, size_t path_len, uint64_t use_gpu, uint64_t n_threads,
                           uint64_t *out_caps, size_t caps_cap, uint8_t *out_err, size_t err_cap) {
    const char *where = NULL, *lit = NULL;
    int st = 0;
    if (!path || path_len == 0 || path_len > 4095u || memchr(path, '\0', path_len) != NULL) {
        st = TRANSCRIBE_ERR_INVALID_ARG;
        lit = "invalid model path";
        goto fail;
    }
    char cpath[4096];
    memcpy(cpath, path, path_len);
    cpath[path_len] = '\0';

#ifdef __APPLE__
    char tiny_err[256] = {0};
    if (hex_tiny_handles(cpath)) {
        uint64_t th = load_tiny(cpath, n_threads, out_caps, caps_cap, tiny_err, sizeof(tiny_err));
        if (th) return th;
        lit = tiny_err;
        goto fail;
    }
#endif
    hex_asr_shim_init_logging(0);
    struct transcribe_model_load_params mp;
    transcribe_model_load_params_init(&mp);
#ifdef __APPLE__
    blood_parakeet_install_hooks();
    mp.backend = use_gpu ? TRANSCRIBE_BACKEND_METAL : TRANSCRIBE_BACKEND_CPU;
#elif defined(_WIN32)
    // Always run the probe before the first model load because static ggml builds
    // register backends lazily on the first load, even when requesting CPU.
    bool vk_ok = win_vulkan_ready();
    mp.backend = (use_gpu && vk_ok) ? TRANSCRIBE_BACKEND_VULKAN : TRANSCRIBE_BACKEND_CPU;
#else
    mp.backend = use_gpu ? TRANSCRIBE_BACKEND_VULKAN : TRANSCRIBE_BACKEND_CPU;
#endif
    struct transcribe_model *model = NULL;
    st = transcribe_model_load_file(cpath, &mp, &model);
#ifndef __APPLE__
#ifdef _WIN32
    if ((st != TRANSCRIBE_OK || !model) && use_gpu && mp.backend != TRANSCRIBE_BACKEND_CPU) {
#else
    if ((st != TRANSCRIBE_OK || !model) && use_gpu) {
#endif
        // Retry on CPU when transcribe.cpp was built without Vulkan or no Vulkan ICD is present.
        transcribe_model_load_params_init(&mp);
        mp.backend = TRANSCRIBE_BACKEND_CPU;
        model = NULL;
        st = transcribe_model_load_file(cpath, &mp, &model);
    }
#endif
    if (st != TRANSCRIBE_OK || !model) { where = "transcribe_model_load_file"; goto fail; }

    uint64_t backend = asr_backend_code(model, mp.backend);
    struct transcribe_session_params sp;
    transcribe_session_params_init(&sp);
    sp.n_threads = asr_resolve_threads(n_threads, backend);
    struct transcribe_session *session = NULL;
    st = transcribe_session_init(model, &sp, &session);
    if (st != TRANSCRIBE_OK || !session) {
        transcribe_model_free(model);
        where = "transcribe_session_init";
        goto fail;
    }
    HexAsrShim *h = (HexAsrShim *)calloc(1, sizeof(*h));
    if (!h) {
        transcribe_session_free(session);
#ifdef __APPLE__
        blood_decoder_reset();
#endif
        transcribe_model_free(model);
        lit = "out of memory";
        goto fail;
    }
    h->model = model;
    h->session = session;
    atomic_init(&h->abort_flag, false);
    transcribe_set_abort_callback(session, on_asr_abort, h);

    if (out_caps && caps_cap >= 6u) {
        struct transcribe_capabilities caps;
        transcribe_capabilities_init(&caps);
        bool ok = transcribe_model_get_capabilities(model, &caps) == TRANSCRIBE_OK;
        bool pkv = transcribe_model_accepts_ext_kind(model, TRANSCRIBE_EXT_SLOT_RUN, TRANSCRIBE_EXT_KIND_PARAKEET_VOCABULARY);
        bool pkb = transcribe_model_accepts_ext_kind(model, TRANSCRIBE_EXT_SLOT_STREAM, TRANSCRIBE_EXT_KIND_PARAKEET_BUFFERED_STREAM);
        out_caps[0] = (ok && caps.supports_streaming) ? 1u : 0u;
        out_caps[1] = (ok && caps.supports_language_detect) ? 1u : 0u;
        out_caps[2] = (ok && caps.max_audio_ms > 0) ? (uint64_t)caps.max_audio_ms : 0u;
        out_caps[3] = (ok && caps.n_languages > 0) ? (uint64_t)caps.n_languages : 0u;
        out_caps[4] = pkv ? 2u : (transcribe_model_supports(model, TRANSCRIBE_FEATURE_VOCABULARY) ? 1u : 0u);
        out_caps[5] = pkb ? 1u : 0u;
        if (caps_cap >= 7u) out_caps[6] = backend;
    }
    hex_asr_shim_set_error(NULL, 0);
    return (uint64_t)(uintptr_t)h;
fail: {
    uint64_t n = fmt_err(out_err, err_cap, where, st, lit, true);
    if (out_caps && caps_cap >= 1u) out_caps[0] = n;
    if (out_caps && caps_cap >= 2u) out_caps[1] = (st > 0) ? (uint64_t)st : 0u;
    return 0;
}
}

void hex_asr_shim_free(uint64_t handle) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (!s) return;
#ifdef __APPLE__
    hex_tiny_free(s->tiny);
#endif
    if (s->session) transcribe_session_free(s->session);
    if (s->model) {
#ifdef __APPLE__
        blood_decoder_reset();
#endif
        transcribe_model_free(s->model);
    }
    free(s);
}

void hex_asr_shim_set_abort(uint64_t handle, uint64_t aborted) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (s) atomic_store_explicit(&s->abort_flag, aborted != 0, memory_order_release);
}

// Stack-allocated view over hex.asr.PackedVocab + language (zero malloc).
static void init_run_params(
    const uint8_t *lang, size_t lang_len, char lbuf[16], uint32_t timed, uint32_t mode,
    const uint8_t *bytes, size_t n_bytes, const int32_t *to, size_t n_terms,
    const int32_t *so, size_t n_sl, const int32_t *st_idx, size_t n_st,
    const int32_t *ctx, size_t n_ctx,
    const char *terms[HEX_VOCAB_MAX_TERMS], const char *sl[HEX_VOCAB_MAX_SOUNDS_LIKE],
    struct transcribe_run_params *rp, struct transcribe_parakeet_vocabulary_ext *pkvb
) {
    transcribe_run_params_init(rp);
    // transcribe_run_params_init defaults timestamps to AUTO (which enables
    // Cohere 2.0's CTC + word-boundary heads and forced alignment); request
    // NONE for untimed runs so only submit_offline_timed pays for alignment.
    rp->timestamps = timed ? TRANSCRIBE_TIMESTAMPS_AUTO : TRANSCRIBE_TIMESTAMPS_NONE;
    uint64_t ln = (lang && lang_len > 0) ? hex_utf8_safe_prefix((const char *)lang, lang_len, 15u) : 0u;
    if (ln > 0) { memcpy(lbuf, lang, (size_t)ln); lbuf[ln] = '\0'; rp->language = lbuf; }
    if (mode == 0u || !bytes || n_bytes == 0 || bytes[n_bytes - 1u] != '\0' || !to || n_terms == 0) return;
    if (n_terms > HEX_VOCAB_MAX_TERMS) n_terms = HEX_VOCAB_MAX_TERMS;
    for (size_t i = 0; i < n_terms; i++) {
        if (to[i] < 0 || (size_t)to[i] >= n_bytes) return;
        terms[i] = (const char *)(bytes + to[i]);
    }
    rp->vocabulary = (const char * const *)terms;
    rp->n_vocabulary = (int32_t)n_terms;
    if (mode != 2u) return;
    transcribe_parakeet_vocabulary_ext_init(pkvb);
    pkvb->boost = -1.0f;
    size_t sl_n = n_sl < n_st ? n_sl : n_st;
    if (sl_n > HEX_VOCAB_MAX_SOUNDS_LIKE) sl_n = HEX_VOCAB_MAX_SOUNDS_LIKE;
    if (sl_n > 0 && so && st_idx) {
        size_t i = 0;
        for (; i < sl_n && so[i] >= 0 && (size_t)so[i] < n_bytes && st_idx[i] >= 0 && (size_t)st_idx[i] < n_terms; i++)
            sl[i] = (const char *)(bytes + so[i]);
        if (i == sl_n) { pkvb->sounds_like = (const char * const *)sl; pkvb->sounds_like_term = st_idx; pkvb->n_sounds_like = (int32_t)sl_n; }
    }
    if (n_ctx > 0 && ctx) {
        if (n_ctx > HEX_VOCAB_MAX_TERMS) n_ctx = HEX_VOCAB_MAX_TERMS;
        size_t i = 0;
        while (i < n_ctx && ctx[i] >= 0 && (size_t)ctx[i] < n_terms) i++;
        if (i == n_ctx) { pkvb->contextual_terms = ctx; pkvb->n_contextual_terms = (int32_t)n_ctx; }
    }
    rp->family = &pkvb->ext;
}

static int64_t stash_text(HexAsrShim *s, const char *txt, uint64_t len, uint8_t *out, size_t out_cap) {
    s->last_text = (txt && len > 0) ? txt : NULL;
    s->last_text_len = (txt && len > 0) ? len : 0u;
    if (s->last_text_len > 0 && s->last_text_len <= out_cap && out) memcpy(out, txt, (size_t)s->last_text_len);
    return (int64_t)s->last_text_len;
}

uint64_t hex_asr_shim_copy_text(uint64_t handle, uint8_t *out, size_t out_cap) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (!s || !s->last_text || !out || out_cap == 0) return 0;
    uint64_t n = s->last_text_len < out_cap ? s->last_text_len : out_cap;
    memcpy(out, s->last_text, (size_t)n);
    return n;
}

// Returns text_len (>= 0), -2 if aborted (checked before status), or -1 on error (out_meta = [err_len, status]).
int64_t hex_asr_shim_transcribe(
    uint64_t handle, const float *pcm, size_t n_samples,
    const uint8_t *lang, size_t lang_len, uint32_t timed, uint32_t vocab_mode,
    const uint8_t *vb, size_t n_vb, const int32_t *to, size_t n_to,
    const int32_t *so, size_t n_so, const int32_t *st_idx, size_t n_st,
    const int32_t *ctx, size_t n_ctx,
    uint64_t *out_meta, size_t meta_cap, uint8_t *out, size_t out_cap
) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (!s || (!s->session && !s->tiny) || !pcm || n_samples == 0 || n_samples > (size_t)INT32_MAX)
        return fail_meta(out_meta, meta_cap, out, out_cap, TRANSCRIBE_ERR_INVALID_ARG, "invalid transcribe arguments");
    s->last_text = NULL;
    s->last_text_len = 0;
    struct transcribe_run_params rp;
    struct transcribe_parakeet_vocabulary_ext pkvb;
    const char *terms[HEX_VOCAB_MAX_TERMS], *sl[HEX_VOCAB_MAX_SOUNDS_LIKE];
    char lbuf[16];
    init_run_params(lang, lang_len, lbuf, timed, vocab_mode, vb, n_vb, to, n_to, so, n_so, st_idx, n_st, ctx, n_ctx, terms, sl, &rp, &pkvb);
#ifdef __APPLE__
    if (s->tiny) {
        hex_tiny_set_terms(s->tiny, rp.vocabulary, (size_t)rp.n_vocabulary);
        int rc = hex_tiny_run(s->tiny, pcm, n_samples, rp.language, &s->abort_flag);
        if (rc == -2) return -2;
        if (rc != 0) return tiny_fail(s, out_meta, meta_cap, out, out_cap);
        size_t len = 0;
        const char *tt = hex_tiny_text(s->tiny, &len);
        return stash_text(s, tt, len, out, out_cap);
    }
#endif
    int st = transcribe_run(s->session, pcm, (int)n_samples, &rp);
    if (transcribe_was_aborted(s->session)) return -2;
    if (st != TRANSCRIBE_OK) return fail_meta(out_meta, meta_cap, out, out_cap, st, NULL);
    const char *txt = transcribe_full_text(s->session);
    return stash_text(s, txt, txt ? strlen(txt) : 0u, out, out_cap);
}

void hex_asr_shim_timing_counts(uint64_t handle, int32_t *out, size_t cap) {
    if (!out || cap < 3u) return;
    out[0] = out[1] = out[2] = 0;
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
#ifdef __APPLE__
    if (s && s->tiny) {
        out[1] = hex_tiny_n_rows(s->tiny, false);
        out[2] = hex_tiny_n_rows(s->tiny, true);
        out[0] = out[2] > 0 ? (int32_t)TRANSCRIBE_TIMESTAMPS_WORD : (int32_t)TRANSCRIBE_TIMESTAMPS_NONE;
        return;
    }
#endif
    if (!s || !s->session) return;
    transcribe_timestamp_kind kind = transcribe_returned_timestamp_kind(s->session);
    out[0] = (int32_t)kind;
    if (kind >= TRANSCRIBE_TIMESTAMPS_SEGMENT) out[1] = transcribe_n_segments(s->session);
    if (kind == TRANSCRIBE_TIMESTAMPS_WORD || kind == TRANSCRIBE_TIMESTAMPS_TOKEN) out[2] = transcribe_n_words(s->session);
}

int64_t hex_asr_shim_timing_row(uint64_t handle, uint32_t is_word, int32_t idx,
                                int64_t *out_ms, size_t ms_cap, uint8_t *out, size_t out_cap) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (!s || (!s->session && !s->tiny) || !out_ms || ms_cap < 2u || idx < 0) return -1;
    const char *txt = NULL;
#ifdef __APPLE__
    if (s->tiny) {
        size_t n = 0;
        if (!hex_tiny_row(s->tiny, is_word != 0u, idx, &out_ms[0], &out_ms[1], &txt, &n)) return -1;
        if (n > 0 && n <= out_cap && out) memcpy(out, txt, n);
        return (int64_t)n;
    }
#endif
    if (is_word) {
        struct transcribe_word w;
        transcribe_word_init(&w);
        if (transcribe_get_word(s->session, idx, &w) != TRANSCRIBE_OK || !w.text) return -1;
        out_ms[0] = w.t0_ms; out_ms[1] = w.t1_ms; txt = w.text;
    } else {
        struct transcribe_segment seg;
        transcribe_segment_init(&seg);
        if (transcribe_get_segment(s->session, idx, &seg) != TRANSCRIBE_OK || !seg.text) return -1;
        out_ms[0] = seg.t0_ms; out_ms[1] = seg.t1_ms; txt = seg.text;
    }
    size_t len = strlen(txt);
    if (len > 0 && len <= out_cap && out) memcpy(out, txt, len);
    return (int64_t)len;
}

// Returns 0 on OK, or -1 on error (out_meta = [err_len, status]).
int64_t hex_asr_shim_stream_begin(
    uint64_t handle, const uint8_t *lang, size_t lang_len, uint32_t vocab_mode,
    const uint8_t *vb, size_t n_vb, const int32_t *to, size_t n_to,
    const int32_t *so, size_t n_so, const int32_t *st_idx, size_t n_st,
    const int32_t *ctx, size_t n_ctx,
    uint32_t policy, int32_t p0, int32_t p1, int32_t p2,
    uint64_t *out_meta, size_t meta_cap, uint8_t *out_err, size_t err_cap
) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (!s || (!s->session && !s->tiny)) return fail_meta(out_meta, meta_cap, out_err, err_cap, 0, "model not ready");
    s->last_text = NULL;
    s->last_text_len = 0;
    struct transcribe_run_params rp;
    struct transcribe_parakeet_vocabulary_ext pkvb;
    const char *terms[HEX_VOCAB_MAX_TERMS], *sl[HEX_VOCAB_MAX_SOUNDS_LIKE];
    char lbuf[16];
    init_run_params(lang, lang_len, lbuf, 0u, vocab_mode, vb, n_vb, to, n_to, so, n_so, st_idx, n_st, ctx, n_ctx, terms, sl, &rp, &pkvb);
#ifdef __APPLE__
    if (s->tiny) {
        hex_tiny_set_terms(s->tiny, rp.vocabulary, (size_t)rp.n_vocabulary);
        if (hex_tiny_stream_begin(s->tiny, rp.language) == 0) return 0;
        return tiny_fail(s, out_meta, meta_cap, out_err, err_cap);
    }
#endif
    struct transcribe_stream_params sp;
    struct transcribe_parakeet_buffered_stream_ext pkbs;
    struct transcribe_parakeet_stream_ext cache;
    transcribe_stream_params_init(&sp);
    if (policy == 1u) {
        transcribe_parakeet_buffered_stream_ext_init(&pkbs);
        pkbs.left_ms = p0; pkbs.chunk_ms = p1; pkbs.right_ms = p2;
        sp.family = &pkbs.ext;
    } else if (policy == 2u) {
        transcribe_parakeet_stream_ext_init(&cache);
        cache.att_context_right = p0;
        sp.family = &cache.ext;
    }
    int st = transcribe_stream_begin(s->session, &rp, &sp);
    return st == TRANSCRIBE_OK ? 0 : fail_meta(out_meta, meta_cap, out_err, err_cap, st, NULL);
}

// out_meta: [result_changed, has_text] on OK; [err_len, status] on error (-1).
int64_t hex_asr_shim_stream_feed(uint64_t handle, const float *pcm, size_t n_samples,
                                 uint64_t *out_meta, size_t meta_cap, uint8_t *out, size_t out_cap) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (!s || (!s->session && !s->tiny) || !pcm || n_samples == 0 || n_samples > (size_t)INT32_MAX)
        return fail_meta(out_meta, meta_cap, out, out_cap, TRANSCRIBE_ERR_INVALID_ARG, "invalid stream feed arguments");
    s->last_text = NULL;
    s->last_text_len = 0;
#ifdef __APPLE__
    if (s->tiny) {
        bool changed = false;
        if (hex_tiny_stream_feed(s->tiny, pcm, n_samples, &changed) != 0) return tiny_fail(s, out_meta, meta_cap, out, out_cap);
        size_t len = 0;
        const char *tt = hex_tiny_text(s->tiny, &len);
        if (out_meta && meta_cap >= 2u) { out_meta[0] = changed ? 1u : 0u; out_meta[1] = 1u; }
        return stash_text(s, tt, len, out, out_cap);
    }
#endif
    struct transcribe_stream_update upd;
    transcribe_stream_update_init(&upd);
    int st = transcribe_stream_feed(s->session, pcm, (int)n_samples, &upd);
    if (st != TRANSCRIBE_OK) return fail_meta(out_meta, meta_cap, out, out_cap, st, NULL);
    struct transcribe_stream_text stx;
    transcribe_stream_text_init(&stx);
    bool has_txt = transcribe_stream_get_text(s->session, &stx) == TRANSCRIBE_OK && stx.full_text != NULL;
    if (out_meta && meta_cap >= 2u) { out_meta[0] = upd.result_changed ? 1u : 0u; out_meta[1] = has_txt ? 1u : 0u; }
    return has_txt ? stash_text(s, stx.full_text, stx.full_text_bytes, out, out_cap) : 0;
}

int64_t hex_asr_shim_stream_finish(uint64_t handle, uint64_t *out_meta, size_t meta_cap,
                                   uint8_t *out, size_t out_cap) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (!s || (!s->session && !s->tiny)) return fail_meta(out_meta, meta_cap, out, out_cap, 0, "model not ready");
    s->last_text = NULL;
    s->last_text_len = 0;
#ifdef __APPLE__
    if (s->tiny) {
        if (hex_tiny_stream_finish(s->tiny) != 0) return tiny_fail(s, out_meta, meta_cap, out, out_cap);
        size_t len = 0;
        const char *tt = hex_tiny_text(s->tiny, &len);
        return stash_text(s, tt, len, out, out_cap);
    }
#endif
    struct transcribe_stream_update upd;
    transcribe_stream_update_init(&upd);
    int st = transcribe_stream_finalize(s->session, &upd);
    if (st != TRANSCRIBE_OK) return fail_meta(out_meta, meta_cap, out, out_cap, st, NULL);
    struct transcribe_stream_text stx;
    transcribe_stream_text_init(&stx);
    if (transcribe_stream_get_text(s->session, &stx) == TRANSCRIBE_OK && stx.full_text)
        return stash_text(s, stx.full_text, stx.full_text_bytes, out, out_cap);
    const char *txt = transcribe_full_text(s->session);
    return stash_text(s, txt, txt ? strlen(txt) : 0u, out, out_cap);
}

void hex_asr_shim_stream_reset(uint64_t handle) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
    if (!s) return;
    s->last_text = NULL;
    s->last_text_len = 0;
#ifdef __APPLE__
    if (s->tiny) hex_tiny_stream_reset(s->tiny);
#endif
    if (s->session) transcribe_stream_reset(s->session);
}

uint64_t hex_asr_shim_stream_is_active(uint64_t handle) {
    HexAsrShim *s = (HexAsrShim *)(uintptr_t)handle;
#ifdef __APPLE__
    if (s && s->tiny) return hex_tiny_stream_active(s->tiny) ? 1u : 0u;
#endif
    return (s && s->session && transcribe_stream_get_state(s->session) == TRANSCRIBE_STREAM_ACTIVE) ? 1u : 0u;
}
