// Linux audio capture (PipeWire/PulseAudio via dlopen, ALSA via dlopen, pw-record/parec fallback),
// system-audio .monitor capture for meetings, PCM playback, volume/mute/media, and ffmpeg decode.
#include "linux_util.h"
#include "audio_close_linux.h"
#include <ctype.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <math.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

// ---- Lock-free SPSC float ring (finite-scrubbed) ----

bool hx_ring_init(HxFloatRing *ring, uint64_t cap_pow2) {
    if (!ring || cap_pow2 < 16 || (cap_pow2 & (cap_pow2 - 1u)) != 0) return false;
    ring->buf = (float *)calloc((size_t)cap_pow2, sizeof(float));
    if (!ring->buf) return false;
    ring->cap = cap_pow2;
    atomic_init(&ring->w, 0);
    atomic_init(&ring->r, 0);
    atomic_init(&ring->dropped, 0);
    return true;
}

void hx_ring_free(HxFloatRing *ring) {
    if (!ring) return;
    free(ring->buf);
    ring->buf = NULL;
    ring->cap = 0;
}

void hx_ring_push(HxFloatRing *ring, const float *samples, uint64_t count) {
    if (!ring || !ring->buf || !samples || count == 0) return;
    uint64_t mask = ring->cap - 1u;
    uint64_t w = atomic_load_explicit(&ring->w, memory_order_relaxed);
    uint64_t r = atomic_load_explicit(&ring->r, memory_order_acquire);
    uint64_t free_sp = ring->cap - (w - r);
    uint64_t n = count <= free_sp ? count : free_sp;
    for (uint64_t i = 0; i < n; i++) {
        float v = samples[i];
        ring->buf[(w + i) & mask] = isfinite(v) ? v : 0.0f;
    }
    atomic_store_explicit(&ring->w, w + n, memory_order_release);
    if (count > n) {
        (void)atomic_fetch_add_explicit(&ring->dropped, count - n, memory_order_relaxed);
    }
}

uint64_t hx_ring_drain(HxFloatRing *ring, float *out, uint64_t out_cap) {
    if (!ring || !ring->buf || !out || out_cap == 0) return 0;
    uint64_t mask = ring->cap - 1u;
    uint64_t r = atomic_load_explicit(&ring->r, memory_order_relaxed);
    uint64_t w = atomic_load_explicit(&ring->w, memory_order_acquire);
    uint64_t avail = w - r;
    uint64_t n = avail < out_cap ? avail : out_cap;
    for (uint64_t i = 0; i < n; i++) out[i] = ring->buf[(r + i) & mask];
    atomic_store_explicit(&ring->r, r + n, memory_order_release);
    return n;
}

// ---- Optional libpulse-simple.so.0 via dlopen (covers PipeWire-Pulse & PulseAudio) ----

typedef struct { int format; uint32_t rate; uint8_t channels; } HxPaSampleSpec;
typedef struct { uint32_t maxlength, tlength, prebuf, minreq, fragsize; } HxPaBufAttr;
#define HX_PA_STREAM_PLAYBACK 1
#define HX_PA_STREAM_RECORD   2
#define HX_PA_SAMPLE_FLOAT32LE 5

typedef struct {
    void *lib;
    void *(*pa_new)(const char *, const char *, int, const char *, const char *,
                    const HxPaSampleSpec *, const void *, const HxPaBufAttr *, int *);
    int   (*pa_read)(void *, void *, size_t, int *);
    int   (*pa_write)(void *, const void *, size_t, int *);
    int   (*pa_drain)(void *, int *);
    void  (*pa_free)(void *);
} HxPaApi;

static pthread_once_t g_pa_once = PTHREAD_ONCE_INIT;
static HxPaApi g_pa;

static void load_pa(void) {
    void *lib = dlopen("libpulse-simple.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return;
    g_pa.pa_new   = dlsym(lib, "pa_simple_new");
    g_pa.pa_read  = dlsym(lib, "pa_simple_read");
    g_pa.pa_write = dlsym(lib, "pa_simple_write");
    g_pa.pa_drain = dlsym(lib, "pa_simple_drain");
    g_pa.pa_free  = dlsym(lib, "pa_simple_free");
    if (g_pa.pa_new && g_pa.pa_read && g_pa.pa_write && g_pa.pa_free) {
        g_pa.lib = lib;
    } else {
        dlclose(lib);
        memset(&g_pa, 0, sizeof(g_pa));
    }
}

static bool have_pa(void) { pthread_once(&g_pa_once, load_pa); return g_pa.lib != NULL; }

// ---- Optional libasound.so.2 via dlopen (direct ALSA fallback) ----

#define HX_SND_PCM_STREAM_CAPTURE 1
#define HX_SND_PCM_FORMAT_FLOAT_LE 14
#define HX_SND_PCM_ACCESS_RW_INTERLEAVED 3

typedef void (*HxAlsaErrFn)(const char *, int, const char *, int, const char *, ...);
static void hx_alsa_quiet_err(const char *f, int l, const char *fn, int e, const char *fmt, ...) {
    (void)f; (void)l; (void)fn; (void)e; (void)fmt;
}

typedef struct {
    void *lib;
    int  (*open)(void **, const char *, int, int);
    int  (*set_params)(void *, int, int, unsigned, unsigned, int, unsigned);
    long (*readi)(void *, void *, unsigned long);
    int  (*recover)(void *, int, int);
    int  (*close)(void *);
    int  (*set_err_handler)(HxAlsaErrFn);
    const char *(*strerror_fn)(int);
} HxAlsaApi;

static pthread_once_t g_alsa_once = PTHREAD_ONCE_INIT;
static HxAlsaApi g_alsa;
#define HX_AUDIO_BACKOFF_MIN_NS (500uLL * 1000000uLL)
#define HX_AUDIO_BACKOFF_MAX_NS (8000uLL * 1000000uLL)
static atomic_bool          g_alsa_warned = false;
static atomic_uint_fast64_t g_alsa_retry_ns = 0, g_alsa_backoff_ns = 0, g_alsa_fail_key = 0;
static atomic_uint_fast64_t g_pipe_retry_ns = 0, g_pipe_backoff_ns = 0;

static void hx_bump_backoff(atomic_uint_fast64_t *retry_ns, atomic_uint_fast64_t *backoff_ns) {
    uint64_t cur = atomic_load_explicit(backoff_ns, memory_order_relaxed);
    uint64_t next = cur < HX_AUDIO_BACKOFF_MIN_NS ? HX_AUDIO_BACKOFF_MIN_NS : cur * 2u;
    if (next > HX_AUDIO_BACKOFF_MAX_NS) next = HX_AUDIO_BACKOFF_MAX_NS;
    atomic_store_explicit(backoff_ns, next, memory_order_relaxed);
    atomic_store_explicit(retry_ns, hex_mac_now_ns() + next, memory_order_release);
}

static void load_alsa(void) {
    void *lib = dlopen("libasound.so.2", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return;
    g_alsa.open            = dlsym(lib, "snd_pcm_open");
    g_alsa.set_params      = dlsym(lib, "snd_pcm_set_params");
    g_alsa.readi           = dlsym(lib, "snd_pcm_readi");
    g_alsa.recover         = dlsym(lib, "snd_pcm_recover");
    g_alsa.close           = dlsym(lib, "snd_pcm_close");
    g_alsa.set_err_handler = dlsym(lib, "snd_lib_error_set_handler");
    g_alsa.strerror_fn     = dlsym(lib, "snd_strerror");
    if (g_alsa.open && g_alsa.set_params && g_alsa.readi && g_alsa.close) {
        if (g_alsa.set_err_handler) (void)g_alsa.set_err_handler(hx_alsa_quiet_err);
        g_alsa.lib = lib;
    } else {
        dlclose(lib);
        memset(&g_alsa, 0, sizeof(g_alsa));
    }
}

static bool have_alsa(void) { pthread_once(&g_alsa_once, load_alsa); return g_alsa.lib != NULL; }

// ---- Capture stream (shared by mic and system-audio .monitor) ----

typedef enum { CAP_PA = 1, CAP_ALSA = 2, CAP_PIPE = 3 } CapKind;

typedef struct {
    CapKind     kind;
    void       *pa;
    void       *alsa;
    pid_t       child_pid;
    int         pipe_fd;
    uint32_t    sample_rate;
    uint32_t    channels;
    HxFloatRing ring;
    atomic_bool stop, exited, route_dirty;
    atomic_uint refs;
    pthread_t   thread;
    bool        started;
} HexLinuxAudio;

static atomic_uint_fast64_t g_route_gen = 1u;

static void audio_release(HexLinuxAudio *a) {
    if (atomic_fetch_sub_explicit(&a->refs, 1u, memory_order_acq_rel) != 1u) return;
    if (a->kind == CAP_PA && a->pa) g_pa.pa_free(a->pa);
    if (a->kind == CAP_ALSA && a->alsa) g_alsa.close(a->alsa);
    hx_audio_close_pipe(a->pipe_fd, a->child_pid);
    hx_ring_free(&a->ring);
    free(a);
}

static void *capture_thread(void *arg) {
    HexLinuxAudio *a = (HexLinuxAudio *)arg;
    float buf[960]; // 20 ms @ 48 kHz
    bool got_pipe_frames = false;
    while (!atomic_load_explicit(&a->stop, memory_order_acquire)) {
        if (a->kind == CAP_PA) {
            int err = 0;
            if (g_pa.pa_read(a->pa, buf, sizeof(buf), &err) < 0) {
                atomic_store_explicit(&a->route_dirty, true, memory_order_release);
                (void)atomic_fetch_add_explicit(&g_route_gen, 1u, memory_order_relaxed);
                break;
            }
            hx_ring_push(&a->ring, buf, 960u);
        } else if (a->kind == CAP_ALSA) {
            long n = g_alsa.readi(a->alsa, buf, 960uL);
            if (n < 0) {
                if (g_alsa.recover && g_alsa.recover(a->alsa, (int)n, 1) == 0) continue;
                atomic_store_explicit(&a->route_dirty, true, memory_order_release);
                (void)atomic_fetch_add_explicit(&g_route_gen, 1u, memory_order_relaxed);
                break;
            }
            if (n > 0) hx_ring_push(&a->ring, buf, (uint64_t)n);
        } else {
            struct pollfd pf = { .fd = a->pipe_fd, .events = POLLIN };
            int pr = poll(&pf, 1, 50);
            if (pr < 0) { if (errno == EINTR) continue; break; }
            if (pr == 0) continue;
            ssize_t n = read(a->pipe_fd, buf, sizeof(buf));
            if (n > 0) {
                got_pipe_frames = true;
                atomic_store_explicit(&g_pipe_backoff_ns, 0, memory_order_relaxed);
                hx_ring_push(&a->ring, buf, (uint64_t)n / sizeof(float));
            } else if (n == 0 || (errno != EINTR && errno != EAGAIN)) {
                if (!got_pipe_frames) hx_bump_backoff(&g_pipe_retry_ns, &g_pipe_backoff_ns);
                atomic_store_explicit(&a->route_dirty, true, memory_order_release);
                break;
            }
        }
    }
    if (atomic_load_explicit(&a->route_dirty, memory_order_relaxed)) hex_mac_wake_ui();
    atomic_store_explicit(&a->exited, true, memory_order_release);
    audio_release(a);
    return NULL;
}

static bool spawn_capture_pipe(const char *dev, bool is_monitor, pid_t *out_pid, int *out_fd) {
    char *argv[16];
    int k = 0;
    if (hx_has_cmd("pw-record")) {
        argv[k++] = "pw-record";
        argv[k++] = "--raw";
        argv[k++] = "--format=f32";
        argv[k++] = "--rate=48000";
        argv[k++] = "--channels=1";
        if (dev && dev[0]) { argv[k++] = "--target"; argv[k++] = (char *)dev; }
        argv[k++] = "-";
        argv[k] = NULL;
    } else if (hx_has_cmd("parec")) {
        argv[k++] = "parec";
        argv[k++] = "--raw";
        argv[k++] = "--format=float32le";
        argv[k++] = "--rate=48000";
        argv[k++] = "--channels=1";
        argv[k++] = "--latency-msec=20";
        if (dev && dev[0]) { argv[k++] = "-d"; argv[k++] = (char *)dev; }
        else if (is_monitor) { argv[k++] = "-d"; argv[k++] = "@DEFAULT_MONITOR@"; }
        argv[k] = NULL;
    } else {
        return false;
    }
    int pfd[2];
    if (pipe2(pfd, O_CLOEXEC) != 0) return false;
    posix_spawn_file_actions_t fa;
    if (posix_spawn_file_actions_init(&fa) != 0) { close(pfd[0]); close(pfd[1]); return false; }
    (void)posix_spawn_file_actions_addopen(&fa, 0, "/dev/null", O_RDONLY, 0);
    (void)posix_spawn_file_actions_adddup2(&fa, pfd[1], 1);
    (void)posix_spawn_file_actions_addopen(&fa, 2, "/dev/null", O_WRONLY, 0);
    (void)posix_spawn_file_actions_addclose(&fa, pfd[0]);
    (void)posix_spawn_file_actions_addclose(&fa, pfd[1]);
    pid_t pid = -1;
    int rc = posix_spawnp(&pid, argv[0], &fa, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    close(pfd[1]);
    if (rc != 0 || pid <= 0) { close(pfd[0]); return false; }
    *out_pid = pid;
    *out_fd = pfd[0];
    return true;
}

static uint64_t open_capture(const char *dev, const char *stream_name, bool is_monitor) {
    HexLinuxAudio *a = (HexLinuxAudio *)calloc(1, sizeof(*a));
    if (!a) return 0;
    a->pipe_fd = -1;
    a->child_pid = -1;
    a->sample_rate = 48000u;
    a->channels = 1u;
    atomic_init(&a->stop, false); atomic_init(&a->exited, false);
    atomic_init(&a->route_dirty, false); atomic_init(&a->refs, 1u);
    if (!hx_ring_init(&a->ring, HX_AUDIO_RING_CAP)) { free(a); return 0; }

    bool opened = false;
    if (have_pa()) {
        HxPaSampleSpec ss = { HX_PA_SAMPLE_FLOAT32LE, 48000u, 1u };
        HxPaBufAttr ba = { UINT32_MAX, UINT32_MAX, UINT32_MAX, UINT32_MAX, 960u * sizeof(float) };
        int err = 0;
        const char *target = (dev && dev[0]) ? dev : (is_monitor ? "@DEFAULT_MONITOR@" : NULL);
        a->pa = g_pa.pa_new(NULL, "Blood Hex", HX_PA_STREAM_RECORD, target, stream_name, &ss, NULL, &ba, &err);
        if (a->pa) { a->kind = CAP_PA; opened = true; }
    }
    if (!opened && !is_monitor && have_alsa()) {
        const char *target = (dev && dev[0]) ? dev : "default";
        uint64_t key = 14695981039346656037uLL;
        for (const char *p = target; *p; p++) key = (key ^ (uint8_t)*p) * 1099511628211uLL;
        bool cooled = key != atomic_load_explicit(&g_alsa_fail_key, memory_order_acquire) ||
                      hex_mac_now_ns() >= atomic_load_explicit(&g_alsa_retry_ns, memory_order_acquire);
        if (cooled) {
            int rc = g_alsa.open(&a->alsa, target, HX_SND_PCM_STREAM_CAPTURE, 0);
            if (rc == 0) {
                rc = g_alsa.set_params(a->alsa, HX_SND_PCM_FORMAT_FLOAT_LE,
                                       HX_SND_PCM_ACCESS_RW_INTERLEAVED, 1u, 48000u, 1, 20000u);
                if (rc == 0) {
                    a->kind = CAP_ALSA;
                    opened = true;
                    atomic_store_explicit(&g_alsa_backoff_ns, 0, memory_order_relaxed);
                    atomic_store_explicit(&g_alsa_warned, false, memory_order_release);
                } else {
                    g_alsa.close(a->alsa);
                    a->alsa = NULL;
                }
            }
            if (!opened) {
                atomic_store_explicit(&g_alsa_fail_key, key, memory_order_release);
                hx_bump_backoff(&g_alsa_retry_ns, &g_alsa_backoff_ns);
                if (!atomic_exchange_explicit(&g_alsa_warned, true, memory_order_acq_rel)) {
                    const char *msg = g_alsa.strerror_fn ? g_alsa.strerror_fn(rc) : strerror(rc < 0 ? -rc : rc);
                    fprintf(stderr, "blood-hex: warning: ALSA capture unavailable on '%s': %s\n",
                            target, msg ? msg : "unknown error");
                }
            }
        }
    }
    if (!opened && (is_monitor || hex_mac_now_ns() >= atomic_load_explicit(&g_pipe_retry_ns, memory_order_acquire)) &&
        spawn_capture_pipe(dev, is_monitor, &a->child_pid, &a->pipe_fd)) {
        a->kind = CAP_PIPE;
        opened = true;
    }
    if (!opened) { hx_ring_free(&a->ring); free(a); return 0; }

    if (!hx_audio_spawn_owned(&a->thread, &a->refs, capture_thread, a)) {
        hex_mac_audio_close((uint64_t)(uintptr_t)a);
        return 0;
    }
    a->started = true;
    return (uint64_t)(uintptr_t)a;
}

uint64_t hex_mac_mic_auth_status(void) {
    // Linux has no TCC mic prompt; report Authorized (3) if any audio backend exists, else 0.
    if (have_pa() || hx_has_cmd("pw-record") || hx_has_cmd("parec") || access("/dev/snd", R_OK) == 0) return 3u;
    return 0u;
}
uint64_t hex_mac_mic_request_auth(void) { return 1u; }
uint64_t hex_mac_audio_open(void) { return open_capture(NULL, "Dictation", false); }

uint64_t hex_mac_audio_open_device(const uint8_t *uid, uint64_t uid_len) {
    if (!uid || uid_len == 0) return open_capture(NULL, "Dictation", false);
    char dev[256];
    if (!hx_copy_cstr(uid, uid_len, dev, sizeof(dev))) return 0;
    return open_capture(dev, "Dictation", false);
}

uint64_t hex_mac_audio_close(uint64_t handle) {
    HexLinuxAudio *a = (HexLinuxAudio *)(uintptr_t)handle;
    if (!a) return 0;
    atomic_store_explicit(&a->stop, true, memory_order_release);
    if (a->kind == CAP_PIPE && a->child_pid > 0) (void)kill(a->child_pid, SIGTERM);
    if (a->started) hx_audio_stop_thread(a->thread, &a->exited);
    audio_release(a);
    return 1u;
}

uint64_t hex_mac_audio_sample_rate(uint64_t handle) {
    HexLinuxAudio *a = (HexLinuxAudio *)(uintptr_t)handle;
    return a ? a->sample_rate : 0;
}
uint64_t hex_mac_audio_channels(uint64_t handle) {
    HexLinuxAudio *a = (HexLinuxAudio *)(uintptr_t)handle;
    return a ? a->channels : 0;
}
uint64_t hex_mac_audio_drain(uint64_t handle, float *out, uint64_t out_cap) {
    HexLinuxAudio *a = (HexLinuxAudio *)(uintptr_t)handle;
    return a ? hx_ring_drain(&a->ring, out, out_cap) : 0;
}
uint64_t hex_mac_audio_dropped(uint64_t handle) {
    HexLinuxAudio *a = (HexLinuxAudio *)(uintptr_t)handle;
    return a ? atomic_load_explicit(&a->ring.dropped, memory_order_relaxed) : 0;
}
uint64_t hex_mac_audio_route_dirty(uint64_t handle) {
    HexLinuxAudio *a = (HexLinuxAudio *)(uintptr_t)handle;
    return (a && atomic_exchange_explicit(&a->route_dirty, false, memory_order_acq_rel)) ? 1u : 0u;
}
uint64_t hex_mac_audio_route_gen(void) {
    return atomic_load_explicit(&g_route_gen, memory_order_acquire);
}

static void sanitize_tsv(char *s) {
    for (; *s; s++) if (*s == '\t' || *s == '\n' || *s == '\r') *s = ' ';
}

uint64_t hex_mac_audio_list_inputs(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0;
    char def_src[256] = { 0 };
    if (hx_has_cmd("pactl")) {
        char *dargv[] = { "pactl", "get-default-source", NULL };
        ssize_t dn = hx_spawn_capture(dargv, def_src, sizeof(def_src), 1000);
        while (dn > 0 && (def_src[dn - 1] == '\n' || def_src[dn - 1] == '\r')) def_src[--dn] = '\0';

        char *raw = (char *)malloc(65536);
        if (raw) {
            char *argv[] = { "pactl", "list", "sources", NULL };
            ssize_t rn = hx_spawn_capture(argv, raw, 65536, 1500);
            if (rn > 0) {
                char res[16384];
                size_t pos = 0;
                char name[256] = { 0 }, desc[256] = { 0 };
                char *save = NULL;
                for (char *line = strtok_r(raw, "\n", &save); ; line = strtok_r(NULL, "\n", &save)) {
                    bool flush = (!line || strncmp(line, "Source #", 8) == 0);
                    if (flush && name[0]) {
                        size_t nl = strlen(name);
                        bool is_mon = (nl > 8 && strcmp(name + nl - 8, ".monitor") == 0);
                        if (!is_mon) {
                            sanitize_tsv(name);
                            if (!desc[0]) hx_strlcpy(desc, name, sizeof(desc));
                            sanitize_tsv(desc);
                            int is_def = (def_src[0] && strcmp(name, def_src) == 0) ? 1 : 0;
                            int is_bt = (strstr(name, "bluez") != NULL) ? 1 : 0;
                            int is_bi = (strstr(name, "pci-") != NULL || strstr(name, "platform-") != NULL) ? 1 : 0;
                            int w = snprintf(res + pos, sizeof(res) - pos, "%s\t%s\t%d\t%d\t%d\n",
                                             name, desc, is_def, is_bt, is_bi);
                            if (w > 0 && pos + (size_t)w < sizeof(res)) pos += (size_t)w;
                        }
                        name[0] = desc[0] = '\0';
                    }
                    if (!line) break;
                    while (*line == ' ' || *line == '\t') line++;
                    if (strncmp(line, "Name: ", 6) == 0) hx_strlcpy(name, line + 6, sizeof(name));
                    else if (strncmp(line, "Description: ", 13) == 0) hx_strlcpy(desc, line + 13, sizeof(desc));
                }
                free(raw);
                res[pos] = '\0';
                if (pos > 0) return hx_write_utf8(res, out, out_cap);
            } else {
                free(raw);
            }
        }
    }
    if (access("/proc/asound/cards", R_OK) == 0) {
        return hx_write_utf8("default\tDefault Audio Input\t1\t0\t1\n", out, out_cap);
    }
    return 0;
}

// ---- System-audio monitor capture (meetings) & active mic apps ----

uint64_t hex_mac_sys_audio_auth(void) {
    // Matches meeting_mac.m: 2 = granted, 1 = denied, 0 = unavailable/not-determined.
    if (have_pa() || hx_has_cmd("pw-record") || hx_has_cmd("parec")) return 2u;
    return 0u;
}

uint64_t hex_mac_sys_audio_open(void) {
    char mon[300] = "@DEFAULT_MONITOR@";
    if (hx_has_cmd("pactl")) {
        char sink[256] = { 0 };
        char *argv[] = { "pactl", "get-default-sink", NULL };
        ssize_t n = hx_spawn_capture(argv, sink, sizeof(sink), 1000);
        while (n > 0 && (sink[n - 1] == '\n' || sink[n - 1] == '\r')) sink[--n] = '\0';
        if (n > 0) snprintf(mon, sizeof(mon), "%s.monitor", sink);
    }
    return open_capture(mon, "Meeting Monitor", true);
}

uint64_t hex_mac_sys_audio_sample_rate(uint64_t h) { return hex_mac_audio_sample_rate(h); }
uint64_t hex_mac_sys_audio_drain(uint64_t h, float *out, uint64_t cap) { return hex_mac_audio_drain(h, out, cap); }
uint64_t hex_mac_sys_audio_dropped(uint64_t h) { return hex_mac_audio_dropped(h); }
uint64_t hex_mac_sys_audio_close(uint64_t h) { return hex_mac_audio_close(h); }

static void extract_quoted_prop(const char *line, char *out, size_t cap) {
    const char *q1 = strchr(line, '"');
    if (!q1) return;
    q1++;
    const char *q2 = strrchr(q1, '"');
    if (!q2 || q2 <= q1) return;
    size_t n = (size_t)(q2 - q1);
    if (n >= cap) n = cap - 1;
    memcpy(out, q1, n);
    out[n] = '\0';
    sanitize_tsv(out);
}

uint64_t hex_mac_active_mic_apps(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0 || !hx_has_cmd("pactl")) return 0;
    char *raw = (char *)malloc(32768);
    if (!raw) return 0;
    char *argv[] = { "pactl", "list", "source-outputs", NULL };
    ssize_t rn = hx_spawn_capture(argv, raw, 32768, 800);
    if (rn <= 0) { free(raw); return 0; }
    char res[8192];
    size_t pos = 0;
    char pid[32] = { 0 }, bin[128] = { 0 }, name[128] = { 0 };
    pid_t self = getpid();
    char *save = NULL;
    for (char *line = strtok_r(raw, "\n", &save); ; line = strtok_r(NULL, "\n", &save)) {
        if (!line || strncmp(line, "Source Output #", 15) == 0) {
            long p = pid[0] ? strtol(pid, NULL, 10) : 0;
            if (p > 0 && (pid_t)p != self) {
                int w = snprintf(res + pos, sizeof(res) - pos, "%ld\t%s\t%s\n",
                                 p, bin[0] ? bin : name, name[0] ? name : bin);
                if (w > 0 && pos + (size_t)w < sizeof(res)) pos += (size_t)w;
            }
            pid[0] = bin[0] = name[0] = '\0';
        }
        if (!line) break;
        while (*line == ' ' || *line == '\t') line++;
        if (strncmp(line, "application.process.id = ", 25) == 0) extract_quoted_prop(line, pid, sizeof(pid));
        else if (strncmp(line, "application.process.binary = ", 29) == 0) extract_quoted_prop(line, bin, sizeof(bin));
        else if (strncmp(line, "application.name = ", 19) == 0) extract_quoted_prop(line, name, sizeof(name));
    }
    free(raw);
    res[pos] = '\0';
    return hx_write_utf8(res, out, out_cap);
}

// ---- PCM output playback ----

static pthread_mutex_t g_play_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_t g_play_th;
static bool g_play_started = false;
static atomic_bool g_play_active = false;
static atomic_bool g_play_stop = false;
static atomic_uint_fast64_t g_play_cursor = 0;

typedef struct { float *pcm; uint64_t frames; uint32_t rate; } PlayJob;

static void *play_main(void *arg) {
    PlayJob *j = (PlayJob *)arg;
    bool played = false;
    if (have_pa()) {
        HxPaSampleSpec ss = { HX_PA_SAMPLE_FLOAT32LE, j->rate, 1u };
        int err = 0;
        void *pa = g_pa.pa_new(NULL, "Blood Hex", HX_PA_STREAM_PLAYBACK, NULL, "Playback", &ss, NULL, NULL, &err);
        if (pa) {
            played = true;
            uint64_t off = 0;
            while (off < j->frames && !atomic_load_explicit(&g_play_stop, memory_order_acquire)) {
                uint64_t chunk = j->frames - off;
                if (chunk > 1024u) chunk = 1024u;
                if (g_pa.pa_write(pa, j->pcm + off, (size_t)chunk * sizeof(float), &err) < 0) break;
                off += chunk;
                atomic_store_explicit(&g_play_cursor, off, memory_order_release);
            }
            if (!atomic_load_explicit(&g_play_stop, memory_order_acquire) && g_pa.pa_drain) {
                (void)g_pa.pa_drain(pa, &err);
            }
            g_pa.pa_free(pa);
        }
    }
    if (!played && (hx_has_cmd("pw-play") || hx_has_cmd("paplay") || hx_has_cmd("aplay"))) {
        char rate_s[32];
        snprintf(rate_s, sizeof(rate_s), "%u", j->rate);
        if (hx_has_cmd("pw-play")) {
            char *argv[] = { "pw-play", "--raw", "--format=f32", "--channels=1", "--rate", rate_s, "-", NULL };
            (void)hx_spawn_write_stdin(argv, (const uint8_t *)j->pcm, (size_t)j->frames * sizeof(float), 30000);
        } else if (hx_has_cmd("paplay")) {
            char *argv[] = { "paplay", "--raw", "--format=float32le", "--channels=1", "--rate", rate_s, NULL };
            (void)hx_spawn_write_stdin(argv, (const uint8_t *)j->pcm, (size_t)j->frames * sizeof(float), 30000);
        } else {
            char *argv[] = { "aplay", "-q", "-t", "raw", "-f", "FLOAT_LE", "-c", "1", "-r", rate_s, "-", NULL };
            (void)hx_spawn_write_stdin(argv, (const uint8_t *)j->pcm, (size_t)j->frames * sizeof(float), 30000);
        }
        atomic_store_explicit(&g_play_cursor, j->frames, memory_order_release);
    }
    free(j->pcm);
    free(j);
    atomic_store_explicit(&g_play_active, false, memory_order_release);
    return NULL;
}

uint64_t hex_mac_play_stop(void) {
    pthread_mutex_lock(&g_play_mu);
    atomic_store_explicit(&g_play_stop, true, memory_order_release);
    if (g_play_started) { pthread_join(g_play_th, NULL); g_play_started = false; }
    atomic_store_explicit(&g_play_active, false, memory_order_release);
    pthread_mutex_unlock(&g_play_mu);
    return 1u;
}

uint64_t hex_mac_play_pcm_f32(const float *pcm, uint64_t n_frames, uint64_t sample_rate) {
    if (!pcm || n_frames == 0 || sample_rate < 8000u || sample_rate > 192000u) return 0;
    if (n_frames > 48000uLL * 3600uLL) return 0;
    (void)hex_mac_play_stop();
    PlayJob *j = (PlayJob *)calloc(1, sizeof(*j));
    if (!j) return 0;
    j->pcm = (float *)malloc((size_t)n_frames * sizeof(float));
    if (!j->pcm) { free(j); return 0; }
    memcpy(j->pcm, pcm, (size_t)n_frames * sizeof(float));
    j->frames = n_frames;
    j->rate = (uint32_t)sample_rate;

    pthread_mutex_lock(&g_play_mu);
    atomic_store_explicit(&g_play_stop, false, memory_order_release);
    atomic_store_explicit(&g_play_cursor, 0, memory_order_release);
    atomic_store_explicit(&g_play_active, true, memory_order_release);
    if (pthread_create(&g_play_th, NULL, play_main, j) != 0) {
        atomic_store_explicit(&g_play_active, false, memory_order_release);
        pthread_mutex_unlock(&g_play_mu);
        free(j->pcm); free(j);
        return 0;
    }
    g_play_started = true;
    pthread_mutex_unlock(&g_play_mu);
    return 1u;
}

uint64_t hex_mac_play_is_active(void) { return atomic_load_explicit(&g_play_active, memory_order_acquire) ? 1u : 0u; }
uint64_t hex_mac_play_cursor_frames(void) { return atomic_load_explicit(&g_play_cursor, memory_order_acquire); }

// ---- Output volume, mute, running & media key ----

float hex_mac_output_get_volume(void) {
    char buf[256];
    if (hx_has_cmd("wpctl")) {
        char *argv[] = { "wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@", NULL };
        if (hx_spawn_capture(argv, buf, sizeof(buf), 800) > 0) {
            const char *p = strstr(buf, "Volume:");
            if (p) return strtof(p + 7, NULL);
        }
    }
    if (hx_has_cmd("pactl")) {
        char *argv[] = { "pactl", "get-sink-volume", "@DEFAULT_SINK@", NULL };
        if (hx_spawn_capture(argv, buf, sizeof(buf), 800) > 0) {
            char *pct = strchr(buf, '%');
            if (pct) {
                while (pct > buf && isdigit((unsigned char)pct[-1])) pct--;
                return (float)strtol(pct, NULL, 10) / 100.0f;
            }
        }
    }
    return -1.0f;
}

uint64_t hex_mac_output_set_volume(float scalar) {
    if (!isfinite(scalar)) return 0;
    if (scalar < 0.0f) scalar = 0.0f;
    if (scalar > 1.0f) scalar = 1.0f;
    char arg[32];
    if (hx_has_cmd("wpctl")) {
        snprintf(arg, sizeof(arg), "%.3f", (double)scalar);
        char *argv[] = { "wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", arg, NULL };
        return hx_spawn_wait(argv, 800) == 0 ? 1u : 0u;
    }
    if (hx_has_cmd("pactl")) {
        snprintf(arg, sizeof(arg), "%d%%", (int)lroundf(scalar * 100.0f));
        char *argv[] = { "pactl", "set-sink-volume", "@DEFAULT_SINK@", arg, NULL };
        return hx_spawn_wait(argv, 800) == 0 ? 1u : 0u;
    }
    return 0u;
}

uint64_t hex_mac_output_ramp_volume(float target, uint64_t duration_ms) {
    (void)duration_ms;
    return hex_mac_output_set_volume(target);
}

int64_t hex_mac_output_get_muted(void) {
    char buf[128];
    if (hx_has_cmd("wpctl")) {
        char *argv[] = { "wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@", NULL };
        if (hx_spawn_capture(argv, buf, sizeof(buf), 800) > 0) return strstr(buf, "MUTED") ? 1 : 0;
    }
    if (hx_has_cmd("pactl")) {
        char *argv[] = { "pactl", "get-sink-mute", "@DEFAULT_SINK@", NULL };
        if (hx_spawn_capture(argv, buf, sizeof(buf), 800) > 0) return strstr(buf, "yes") ? 1 : 0;
    }
    return -1;
}

uint64_t hex_mac_output_set_muted(uint64_t muted) {
    char *val = muted ? "1" : "0";
    if (hx_has_cmd("wpctl")) {
        char *argv[] = { "wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", val, NULL };
        return hx_spawn_wait(argv, 800) == 0 ? 1u : 0u;
    }
    if (hx_has_cmd("pactl")) {
        char *argv[] = { "pactl", "set-sink-mute", "@DEFAULT_SINK@", val, NULL };
        return hx_spawn_wait(argv, 800) == 0 ? 1u : 0u;
    }
    return 0u;
}

uint64_t hex_mac_output_is_running_somewhere(void) {
    if (!hx_has_cmd("pactl")) return 0;
    char buf[4096];
    char *argv[] = { "pactl", "list", "short", "sinks", NULL };
    if (hx_spawn_capture(argv, buf, sizeof(buf), 800) > 0) return strstr(buf, "RUNNING") ? 1u : 0u;
    return 0u;
}

uint64_t hex_mac_media_send_play_pause(void) {
    if (!hx_has_cmd("playerctl")) return 0;
    char *argv[] = { "playerctl", "play-pause", NULL };
    return hx_spawn_wait(argv, 1000) == 0 ? 1u : 0u;
}
uint64_t hex_mac_media_pause(void)  { return hex_mac_media_send_play_pause(); }
uint64_t hex_mac_media_resume(void) { return hex_mac_output_is_running_somewhere() ? 0u : hex_mac_media_send_play_pause(); }

uint64_t hex_mac_muffle_start(void)    { return 0u; }
uint64_t hex_mac_muffle_stop(void)     { return 0u; }
uint64_t hex_mac_muffle_teardown(void) { return 0u; }

// ---- Audio decode to 16 kHz mono WAV via ffmpeg ----

uint64_t hex_mac_audio_decode_to_wav16k(const uint8_t *in_path, uint64_t in_len,
                                        const uint8_t *out_path, uint64_t out_len) {
    if (!hx_has_cmd("ffmpeg")) return 0;
    char inp[PATH_MAX], outp[PATH_MAX];
    if (!hx_copy_cstr(in_path, in_len, inp, sizeof(inp))) return 0;
    if (!hx_copy_cstr(out_path, out_len, outp, sizeof(outp))) return 0;
    char *argv[] = { "ffmpeg", "-nostdin", "-loglevel", "error", "-y", "-i", inp,
                     "-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", outp, NULL };
    return hx_spawn_wait(argv, 300000) == 0 ? 1u : 0u;
}

static pthread_mutex_t g_dec_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_dec_job = 0, g_dec_done_job = 0, g_dec_done_state = 0;
static bool g_dec_busy = false, g_dec_cancel = false;

typedef struct { uint64_t job_id; char *in_p; char *out_p; } DecJob;

static void *decode_main(void *arg) {
    DecJob *j = (DecJob *)arg;
    uint64_t ok = hex_mac_audio_decode_to_wav16k((const uint8_t *)j->in_p, strlen(j->in_p), (const uint8_t *)j->out_p, strlen(j->out_p));
    struct stat st;
    uint64_t res = (ok && lstat(j->out_p, &st) == 0 && S_ISREG(st.st_mode) && st.st_size > 0) ? (st.st_size > 14400LL * 32000LL + 65536LL ? 4u : 2u) : 3u;
    pthread_mutex_lock(&g_dec_mu);
    bool keep = (!g_dec_cancel && g_dec_job == j->job_id);
    if (keep) { g_dec_done_job = j->job_id; g_dec_done_state = res; }
    if (!keep || (ok && res != 2u)) unlink(j->out_p);
    g_dec_busy = false;
    pthread_mutex_unlock(&g_dec_mu);
    if (keep) hex_mac_wake_ui();
    free(j->in_p); free(j->out_p); free(j);
    return NULL;
}

uint64_t hex_mac_audio_decode_start(uint64_t job_id, const uint8_t *in_path, uint64_t in_len,
                                    const uint8_t *out_path, uint64_t out_len) {
    if (job_id == 0) return 0;
    char *ip = hx_dup_cstr(in_path, in_len, PATH_MAX - 1);
    char *op = hx_dup_cstr(out_path, out_len, PATH_MAX - 1);
    if (!ip || !op) { free(ip); free(op); return 0; }
    DecJob *j = (DecJob *)calloc(1, sizeof(*j));
    if (!j) { free(ip); free(op); return 0; }
    j->job_id = job_id; j->in_p = ip; j->out_p = op;
    pthread_mutex_lock(&g_dec_mu);
    if (g_dec_busy || g_dec_done_state) { pthread_mutex_unlock(&g_dec_mu); free(ip); free(op); free(j); return 2u; }
    g_dec_busy = true; g_dec_cancel = false; g_dec_job = job_id;
    pthread_t th;
    if (pthread_create(&th, NULL, decode_main, j) != 0) {
        g_dec_busy = false;
        pthread_mutex_unlock(&g_dec_mu);
        free(ip); free(op); free(j);
        return 0;
    }
    pthread_detach(th);
    pthread_mutex_unlock(&g_dec_mu);
    return 1u;
}

void hex_mac_audio_decode_cancel(void) {
    pthread_mutex_lock(&g_dec_mu);
    g_dec_cancel = true;
    g_dec_done_state = 0;
    g_dec_done_job = 0;
    pthread_mutex_unlock(&g_dec_mu);
}

uint64_t hex_mac_audio_decode_poll(uint64_t *out_job_id, uint64_t cap) {
    if (!out_job_id || cap < 1) return 0;
    pthread_mutex_lock(&g_dec_mu);
    uint64_t st = g_dec_done_state, jid = g_dec_done_job;
    if (st != 0) { g_dec_done_state = 0; g_dec_done_job = 0; }
    else if (g_dec_busy) { st = 1u; jid = g_dec_job; }
    else { jid = 0; }
    pthread_mutex_unlock(&g_dec_mu);
    out_job_id[0] = jid;
    return st;
}
