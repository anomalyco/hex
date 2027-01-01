// Linux PCM output playback, output volume/mute/media controls, and ffmpeg WAV16k decode.
#include "audio_linux.h"
#include "linux_util.h"
#include <ctype.h>
#include <limits.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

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
    const HxPaApi *pa_api = hx_audio_pa();
    if (pa_api) {
        HxPaSampleSpec ss = { HX_PA_SAMPLE_FLOAT32LE, j->rate, 1u };
        int err = 0;
        void *pa = pa_api->pa_new(NULL, "Blood Hex", HX_PA_STREAM_PLAYBACK, NULL, "Playback", &ss, NULL, NULL, &err);
        if (pa) {
            played = true;
            uint64_t off = 0;
            while (off < j->frames && !atomic_load_explicit(&g_play_stop, memory_order_acquire)) {
                uint64_t chunk = j->frames - off;
                if (chunk > 1024u) chunk = 1024u;
                if (pa_api->pa_write(pa, j->pcm + off, (size_t)chunk * sizeof(float), &err) < 0) break;
                off += chunk;
                atomic_store_explicit(&g_play_cursor, off, memory_order_release);
            }
            if (!atomic_load_explicit(&g_play_stop, memory_order_acquire) && pa_api->pa_drain) {
                (void)pa_api->pa_drain(pa, &err);
            }
            pa_api->pa_free(pa);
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
