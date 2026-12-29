// Standalone Linux C11 host unit & linkage test (run with ASan + UBSan, no audio/display required).
// Pure-Blood Linux host modules (paste, net/SHA-256, runtime/files/autostart, UI/JSC/stubs) are
// covered by libs/hex_host/linux_tests.blood.
#include "linux_util.h"
#include "transcribe.h"
#include "transcribe/parakeet.h"
#include <assert.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <linux/input.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/stat.h>
#include <unistd.h>

// Minimal transcribe.cpp link stubs so asr_shim.c links without libtranscribe.a.
static int g_load_calls = 0;
static int g_load_backends[4] = { 0 };
static int g_succeed_backend = -1;
static const char *g_reported_backend = "";
static int g_dummy_model = 1;
static int g_dummy_session = 2;
void transcribe_log_set(transcribe_log_callback cb, void *ud) { (void)cb; (void)ud; }
const char *transcribe_status_string(int st) { (void)st; return "stub"; }
void transcribe_model_load_params_init(struct transcribe_model_load_params *p) { memset(p, 0, sizeof(*p)); }
transcribe_status transcribe_model_load_file(const char *path, const struct transcribe_model_load_params *p, struct transcribe_model **out) {
    (void)path;
    if (p && g_load_calls < 4) g_load_backends[g_load_calls] = (int)p->backend;
    g_load_calls++;
    if (p && g_succeed_backend == (int)p->backend) {
        if (out) *out = (struct transcribe_model *)(void *)&g_dummy_model;
        return TRANSCRIBE_OK;
    }
    if (out) *out = NULL;
    return (transcribe_status)-1;
}
const char *transcribe_model_backend(const struct transcribe_model *m) {
    return m ? g_reported_backend : "";
}
void transcribe_model_free(struct transcribe_model *m) { (void)m; }
void transcribe_session_params_init(struct transcribe_session_params *p) { memset(p, 0, sizeof(*p)); }
transcribe_status transcribe_session_init(struct transcribe_model *m, const struct transcribe_session_params *p, struct transcribe_session **out) {
    (void)p;
    if (m && g_succeed_backend >= 0) {
        if (out) *out = (struct transcribe_session *)(void *)&g_dummy_session;
        return TRANSCRIBE_OK;
    }
    if (out) *out = NULL;
    return (transcribe_status)-1;
}
void transcribe_session_free(struct transcribe_session *s) { (void)s; }
void transcribe_capabilities_init(struct transcribe_capabilities *c) { memset(c, 0, sizeof(*c)); }
transcribe_status transcribe_model_get_capabilities(const struct transcribe_model *m, struct transcribe_capabilities *c) { (void)m; (void)c; return (transcribe_status)-1; }
bool transcribe_model_accepts_ext_kind(const struct transcribe_model *m, transcribe_ext_slot s, uint32_t k) { (void)m; (void)s; (void)k; return false; }
bool transcribe_model_supports(const struct transcribe_model *m, transcribe_feature f) { (void)m; (void)f; return false; }
void transcribe_set_abort_callback(struct transcribe_session *s, transcribe_abort_callback cb, void *ud) { (void)s; (void)cb; (void)ud; }
bool transcribe_was_aborted(const struct transcribe_session *s) { (void)s; return false; }
void transcribe_run_params_init(struct transcribe_run_params *p) { memset(p, 0, sizeof(*p)); }
transcribe_status transcribe_run(struct transcribe_session *s, const float *pcm, int n, const struct transcribe_run_params *p) { (void)s; (void)pcm; (void)n; (void)p; return (transcribe_status)-1; }
const char *transcribe_full_text(const struct transcribe_session *s) { (void)s; return ""; }
transcribe_timestamp_kind transcribe_returned_timestamp_kind(const struct transcribe_session *s) { (void)s; return TRANSCRIBE_TIMESTAMPS_NONE; }
int transcribe_n_segments(const struct transcribe_session *s) { (void)s; return 0; }
int transcribe_n_words(const struct transcribe_session *s) { (void)s; return 0; }
void transcribe_segment_init(struct transcribe_segment *o) { memset(o, 0, sizeof(*o)); }
void transcribe_word_init(struct transcribe_word *o) { memset(o, 0, sizeof(*o)); }
transcribe_status transcribe_get_segment(const struct transcribe_session *s, int i, struct transcribe_segment *o) { (void)s; (void)i; (void)o; return TRANSCRIBE_OK; }
transcribe_status transcribe_get_word(const struct transcribe_session *s, int i, struct transcribe_word *o) { (void)s; (void)i; (void)o; return TRANSCRIBE_OK; }
void transcribe_stream_params_init(struct transcribe_stream_params *p) { memset(p, 0, sizeof(*p)); }
transcribe_status transcribe_stream_begin(struct transcribe_session *s, const struct transcribe_run_params *rp, const struct transcribe_stream_params *sp) { (void)s; (void)rp; (void)sp; return (transcribe_status)-1; }
enum transcribe_stream_state transcribe_stream_get_state(const struct transcribe_session *s) { (void)s; return TRANSCRIBE_STREAM_IDLE; }
void transcribe_stream_reset(struct transcribe_session *s) { (void)s; }
void transcribe_stream_update_init(struct transcribe_stream_update *u) { memset(u, 0, sizeof(*u)); }
transcribe_status transcribe_stream_feed(struct transcribe_session *s, const float *pcm, int n, struct transcribe_stream_update *u) { (void)s; (void)pcm; (void)n; (void)u; return (transcribe_status)-1; }
transcribe_status transcribe_stream_finalize(struct transcribe_session *s, struct transcribe_stream_update *u) { (void)s; (void)u; return (transcribe_status)-1; }
void transcribe_stream_text_init(struct transcribe_stream_text *t) { memset(t, 0, sizeof(*t)); }
transcribe_status transcribe_stream_get_text(const struct transcribe_session *s, struct transcribe_stream_text *t) { (void)s; (void)t; return (transcribe_status)-1; }
void transcribe_parakeet_vocabulary_ext_init(struct transcribe_parakeet_vocabulary_ext *e) { memset(e, 0, sizeof(*e)); }
void transcribe_parakeet_stream_ext_init(struct transcribe_parakeet_stream_ext *e) { memset(e, 0, sizeof(*e)); }
void transcribe_parakeet_buffered_stream_ext_init(struct transcribe_parakeet_buffered_stream_ext *e) { memset(e, 0, sizeof(*e)); }

uint64_t hex_asr_shim_load(const uint8_t *path, size_t path_len, uint64_t use_gpu, uint64_t n_threads,
                           uint64_t *out_caps, size_t caps_cap, uint8_t *out_err, size_t err_cap);
void     hex_asr_shim_free(uint64_t handle);
uint64_t hex_asr_shim_last_error(uint8_t *out, size_t out_cap);
void     hex_asr_shim_buf_geometry(int32_t *out, size_t cap);

uint64_t    hx_evdev_mods_or(const uint32_t *dev_mods, size_t n);
bool        hx_evdev_has_rdev(const int *fds, const dev_t *rdevs, size_t n, dev_t rdev);
int         hx_evdev_watch_open(const char *dir);
uint64_t    hx_hotkey_start_with_fds(const int *fds, size_t n);
const char *hx_sni_mode_icon(uint64_t mode);
const char *hx_sni_mode_title(uint64_t mode);

static void test_clocks_and_anchor(void) {
    uint64_t t0 = hex_mac_now_ns();
    hex_mac_sleep_ms(10);
    uint64_t t1 = hex_mac_now_ns();
    assert(t1 > t0 && (t1 - t0) >= 5000000uLL);
    assert(hex_mac_epoch_ms() > 1700000000000uLL);
    int64_t tz = hex_mac_local_tz_offset_secs(1700000000LL);
    assert(tz >= -86400 && tz <= 86400);
    hex_mac_wake_ui();

    hex_mac_linux_anchor_lock();
    assert(hex_mac_linux_anchor_get() == 0);
    hex_mac_linux_anchor_set(42u);
    assert(hex_mac_linux_anchor_get() == 42u);
    hex_mac_linux_anchor_set(0u);
    hex_mac_linux_anchor_unlock();
}

static void test_keycodes(void) {
    assert(hx_evdev_to_ansi_keycode(KEY_A) == 0);
    assert(hx_evdev_to_ansi_keycode(KEY_V) == 9);
    assert(hx_evdev_to_ansi_keycode(KEY_ENTER) == 36);
    assert(hx_evdev_to_ansi_keycode(KEY_SPACE) == 49);
    assert(hx_evdev_to_ansi_keycode(KEY_BACKSPACE) == 51);
    assert(hx_evdev_to_ansi_keycode(KEY_ESC) == 53);
    assert(hx_evdev_to_ansi_keycode(KEY_INSERT) == 114);
    assert(hx_evdev_to_ansi_keycode(KEY_HOME) == 115);
    assert(hx_evdev_to_ansi_keycode(KEY_PAGEUP) == 116);
    assert(hx_evdev_to_ansi_keycode(KEY_DELETE) == 117);
    assert(hx_evdev_to_ansi_keycode(KEY_END) == 119);
    assert(hx_evdev_to_ansi_keycode(KEY_PAGEDOWN) == 121);
    assert(hx_evdev_to_ansi_keycode(KEY_F1) == 122);
    assert(hx_evdev_to_ansi_keycode(KEY_UP) == 126);
    assert(hx_evdev_to_ansi_keycode(9999) == -1);

    assert(hx_evdev_mod_bit(KEY_LEFTMETA) == (1uLL << 0));
    assert(hx_evdev_mod_bit(KEY_RIGHTALT) == (1uLL << 3));
    assert(hx_evdev_mod_bit(KEY_LEFTCTRL) == (1uLL << 4));
    assert(hx_evdev_mod_bit(KEY_RIGHTSHIFT) == (1uLL << 7));
    assert(hx_evdev_mod_bit(KEY_FN) == (1uLL << 8));
    assert(hx_evdev_mod_bit(KEY_A) == 0);

    // HK_EV_MIDDLE_MOUSE (9): 0 = MiddleDown, 1 = MiddleDrag, 2 = MiddleUp (evdev: 1 = down, 0 = up, 2 = repeat).
    assert(hx_evdev_middle_mouse_phase(1) == 0);
    assert(hx_evdev_middle_mouse_phase(0) == 2);
    assert(hx_evdev_middle_mouse_phase(2) == -1);
    assert(hx_evdev_middle_mouse_phase(-1) == -1);
}

static void test_middle_mouse_drag(void) {
    HxMiddlePress st = { 0 };

    // Motion while not held, stray release, and presses while disabled are ignored.
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_X, 20) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 0) == -1);
    assert(hx_evdev_middle_mouse_event(&st, false, EV_KEY, BTN_MIDDLE, 1) == -1);
    assert(hx_evdev_middle_mouse_event(&st, false, EV_REL, REL_X, 20) == -1);

    // Sub-threshold motion (2^2 + 3^2 = 13 < 16), repeat, wheel, and return-to-origin emit no drag.
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 1) == 0);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 2) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_X, 2) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_Y, 3) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_WHEEL, 10) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_X, -2) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_Y, -3) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 0) == 2);
    assert(!st.down && !st.dragged && st.dx == 0 && st.dy == 0);

    // Down (0) -> diagonal motion crossing threshold (3^2 + 3^2 = 18 >= 16 -> 1 once) -> up (2).
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 1) == 0);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_X, 3) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_Y, 3) == 1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_X, 20) == -1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 0) == 2);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_X, 20) == -1);

    // Exact threshold (-4 -> 16 >= 16) and disabling mid-hold still delivers drag and release.
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 1) == 0);
    assert(hx_evdev_middle_mouse_event(&st, false, EV_REL, REL_X, -4) == 1);
    assert(hx_evdev_middle_mouse_event(&st, false, EV_KEY, BTN_MIDDLE, 0) == 2);

    // Extreme int32_t deltas trigger drag without signed overflow under UBSan.
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 1) == 0);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_REL, REL_Y, INT32_MIN) == 1);
    assert(hx_evdev_middle_mouse_event(&st, true, EV_KEY, BTN_MIDDLE, 0) == 2);
}

static void make_x11_ptr_event(uint8_t ev[32], uint8_t type, uint8_t detail, int16_t root_x, int16_t root_y) {
    memset(ev, 0, 32);
    ev[0] = type;
    ev[1] = detail;
    memcpy(ev + 20, &root_x, sizeof(root_x));
    memcpy(ev + 22, &root_y, sizeof(root_y));
}

static void test_x11_middle_mouse_drag(void) {
    HxMiddlePress st = { 0 };
    uint8_t ev[32];
    uint8_t short_press[23] = { 4, 2 };
    uint8_t short_motion[23] = { 6, 0 };
    uint8_t tiny[1] = { 4 };

    // Short-packet and NULL guards (exact 23-byte buffers so ASan catches any OOB read of rootX/rootY).
    assert(hx_x11_middle_mouse_event(&st, true, NULL, 32) == -1);
    assert(hx_x11_middle_mouse_event(&st, true, tiny, 0) == -1);
    assert(hx_x11_middle_mouse_event(&st, true, tiny, sizeof(tiny)) == -1);
    assert(hx_x11_middle_mouse_event(&st, true, short_press, sizeof(short_press)) == -1);
    assert(!st.down && !st.x11_has_pos);

    // Motion while not held, stray release, disabled press, and non-middle buttons are ignored.
    make_x11_ptr_event(ev, 6, 0, 500, 500);
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == -1);
    make_x11_ptr_event(ev, 5, 2, 100, 200);
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == -1);
    make_x11_ptr_event(ev, 4, 2, 100, 200);
    assert(hx_x11_middle_mouse_event(&st, false, ev, sizeof(ev)) == -1);
    make_x11_ptr_event(ev, 4, 1, 100, 200);
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == -1);
    make_x11_ptr_event(ev, 4, 3, 100, 200);
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == -1);

    // ButtonPress (button 2) -> short motion ignored -> sub-threshold motion -> past-threshold (1 once) -> ButtonRelease (2) + reset.
    make_x11_ptr_event(ev, 4, 2, 100, 200);
    assert(hx_x11_middle_mouse_event(&st, true, ev, 24) == 0);
    assert(hx_x11_middle_mouse_event(&st, true, short_motion, sizeof(short_motion)) == -1);
    make_x11_ptr_event(ev, 6, 0, 102, 203); // 2^2 + 3^2 = 13 < 16
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == -1);
    make_x11_ptr_event(ev, 6, 0, 103, 200); // 3^2 + 0^2 = 9 < 16 (no transient (3,3) false drag)
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == -1);
    make_x11_ptr_event(ev, 6 | 0x80u, 0, 103, 203); // 3^2 + 3^2 = 18 >= 16, SendEvent bit masked
    assert(hx_x11_middle_mouse_event(&st, true, ev, 24) == 1);
    make_x11_ptr_event(ev, 6, 0, 180, 280); // already dragged: emit only once per press
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == -1);
    make_x11_ptr_event(ev, 5, 2, 180, 280);
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == 2);
    assert(!st.down && !st.dragged && !st.x11_has_pos && st.dx == 0 && st.dy == 0 && st.x11_x == 0 && st.x11_y == 0);
    make_x11_ptr_event(ev, 6, 0, 300, 300);
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == -1);

    // Extreme int16_t root coordinates trigger drag without signed overflow; disabling mid-hold still releases.
    make_x11_ptr_event(ev, 4, 2, INT16_MIN, INT16_MIN);
    assert(hx_x11_middle_mouse_event(&st, true, ev, sizeof(ev)) == 0);
    make_x11_ptr_event(ev, 6, 0, INT16_MAX, INT16_MAX);
    assert(hx_x11_middle_mouse_event(&st, false, ev, sizeof(ev)) == 1);
    make_x11_ptr_event(ev, 5, 2, INT16_MAX, INT16_MAX);
    assert(hx_x11_middle_mouse_event(&st, false, ev, sizeof(ev)) == 2);
    assert(!st.down && !st.dragged && !st.x11_has_pos);
}

static void test_ring_buffer(void) {
    HxFloatRing r;
    assert(hx_ring_init(&r, 16));
    float in[6] = { 0.5f, -0.25f, NAN, INFINITY, 1.0f, -1.0f };
    hx_ring_push(&r, in, 6);
    float out[16] = { 0 };
    assert(hx_ring_drain(&r, out, 16) == 6);
    assert(out[0] == 0.5f && out[1] == -0.25f && out[2] == 0.0f && out[3] == 0.0f);
    assert(out[4] == 1.0f && out[5] == -1.0f);

    float big[20];
    for (int i = 0; i < 20; i++) big[i] = (float)i;
    hx_ring_push(&r, big, 20);
    assert(r.dropped == 4);
    assert(hx_ring_drain(&r, out, 16) == 16);
    assert(out[0] == 0.0f && out[15] == 15.0f);
    hx_ring_free(&r);
}

static void test_asr_hotkey_tray_and_headless_x11(void) {
    uint64_t caps[6] = { 0 };
    uint8_t err[128] = { 0 };
    g_load_calls = 0;
    assert(hex_asr_shim_load((const uint8_t *)"/nonexistent.gguf", 17, 1, 2, caps, 6, err, sizeof(err) - 1) == 0);
    // Linux GPU load must try Vulkan first, then fall back to CPU.
    assert(g_load_calls == 2 && g_load_backends[0] == TRANSCRIBE_BACKEND_VULKAN && g_load_backends[1] == TRANSCRIBE_BACKEND_CPU);
    assert(caps[0] > 0 && hex_asr_shim_last_error(err, sizeof(err)) > 0);
    // Actual backend reporting in out_caps[6] (0=cpu, 1=metal, 2=vulkan), plus 6-word caller safety.
    uint64_t caps7[7] = { 0, 0, 0, 0, 0, 0, 99 };
    g_load_calls = 0;
    g_succeed_backend = TRANSCRIBE_BACKEND_CPU;
    g_reported_backend = "cpu";
    uint64_t ah = hex_asr_shim_load((const uint8_t *)"/stub.gguf", 10, 1, 4, caps7, 7, err, sizeof(err) - 1);
    assert(ah != 0 && g_load_calls == 2 && caps7[6] == 0u);
    hex_asr_shim_free(ah);

    g_load_calls = 0;
    g_succeed_backend = TRANSCRIBE_BACKEND_VULKAN;
    g_reported_backend = "vulkan";
    ah = hex_asr_shim_load((const uint8_t *)"/stub.gguf", 10, 1, 4, caps7, 7, err, sizeof(err) - 1);
    assert(ah != 0 && g_load_calls == 1 && caps7[6] == 2u);
    hex_asr_shim_free(ah);

    // Internal GPU->CPU fallback reported by transcribe_model_backend() overrides requested backend.
    g_reported_backend = "cpu";
    ah = hex_asr_shim_load((const uint8_t *)"/stub.gguf", 10, 1, 4, caps7, 7, err, sizeof(err) - 1);
    assert(ah != 0 && caps7[6] == 0u);
    hex_asr_shim_free(ah);

    // Legacy 6-word out_caps buffer must not write out of bounds under ASan.
    ah = hex_asr_shim_load((const uint8_t *)"/stub.gguf", 10, 1, 4, caps, 6, err, sizeof(err) - 1);
    assert(ah != 0);
    hex_asr_shim_free(ah);
    g_succeed_backend = -1;
    g_reported_backend = "";

    unsetenv("BLOOD_HEX_BUF_LEFT_MS");
    unsetenv("BLOOD_HEX_BUF_CHUNK_MS");
    unsetenv("BLOOD_HEX_BUF_RIGHT_MS");
    int32_t geom[3] = { 0 };
    hex_asr_shim_buf_geometry(geom, 3);
    assert(geom[0] == -1 && geom[1] == 640 && geom[2] == -1);
    setenv("BLOOD_HEX_BUF_LEFT_MS", "2400", 1);
    hex_asr_shim_buf_geometry(geom, 3);
    assert(geom[0] == 2400 && geom[1] == 640 && geom[2] == -1);
    setenv("BLOOD_HEX_BUF_CHUNK_MS", "160", 1);
    setenv("BLOOD_HEX_BUF_RIGHT_MS", "240", 1);
    hex_asr_shim_buf_geometry(geom, 3);
    assert(geom[0] == 2400 && geom[1] == 160 && geom[2] == 240);
    unsetenv("BLOOD_HEX_BUF_LEFT_MS");
    unsetenv("BLOOD_HEX_BUF_CHUNK_MS");
    unsetenv("BLOOD_HEX_BUF_RIGHT_MS");

    // evdev permission warning predicate: only when 0 devices opened and >=1 hit EACCES/EPERM.
    assert(!hx_evdev_should_warn_perm(0, 0, 0));
    assert(!hx_evdev_should_warn_perm(0, 3, 0));
    assert(!hx_evdev_should_warn_perm(1, 3, 2));
    assert(hx_evdev_should_warn_perm(0, 3, 3));
    assert(hx_evdev_should_warn_perm(0, 4, 2));

    unsetenv("DISPLAY");
    unsetenv("WAYLAND_DISPLAY");
    unsetenv("XDG_SESSION_TYPE");
    uint8_t app[64] = { 0 }, title[64] = { 0 };
    int64_t meta[3] = { 7, 8, 9 };
    assert(hex_mac_linux_x11_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);
    assert(meta[0] == 0 && meta[1] == 0 && meta[2] == 0);
    assert(hex_mac_linux_xtest_chord(1, 0, 0x0076u) == 0);
    double rect[4] = { 0 };
    assert(hex_mac_display_rect(1, rect, 4) == 0);

    assert(hex_mac_hotkey_is_active(0) == 0);
    uint64_t hk = hex_mac_hotkey_start();
    assert(hk != 0);
    assert(hex_mac_hotkey_is_active(hk) == hex_mac_hotkey_trusted() && (HX_EVDEV_DIR[0] != '\0' || hex_mac_hotkey_trusted() == 0));
    assert(hex_mac_hotkey_set_wake_filter(hk, 0, 0, 0, 0, 0, 0) == 1);
    assert(hex_mac_hotkey_set_swallow_chords(hk, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 1);
    assert(hex_mac_hotkey_stop(hk) == 1);

    // Deterministic active_tap lifecycle (0 -> 1 on open with no startup race -> 0 on HUP/exit).
    int pfd[2] = { -1, -1 };
    assert(pipe2(pfd, O_NONBLOCK | O_CLOEXEC) == 0);
    uint64_t fhk = hx_hotkey_start_with_fd(pfd[0]);
    assert(fhk != 0);
    assert(hex_mac_hotkey_is_active(fhk) == 1);
    struct input_event iev;
    memset(&iev, 0, sizeof(iev));
    iev.type = EV_KEY;
    iev.code = KEY_A;
    iev.value = 1;
    assert(write(pfd[1], &iev, sizeof(iev)) == (ssize_t)sizeof(iev));
    uint64_t words[8] = { 0 };
    uint64_t got = 0;
    for (int i = 0; i < 100 && got == 0; i++) {
        got = hex_mac_hotkey_poll(fhk, words, 8);
        if (got == 0) hex_mac_sleep_ms(2);
    }
    assert(got == 1 && words[0] == 1u && words[1] == 0u);

    // Caps Lock trigger emits 1/0 toggle edges on press and swallows repeat/release (no stray KeyUp).
    assert(hex_mac_hotkey_set_aux_triggers(fhk, 1, 0) == 1);
    const int caps_vals[5] = { 1, 2, 0, 1, 0 };
    for (int i = 0; i < 5; i++) {
        memset(&iev, 0, sizeof(iev));
        iev.type = EV_KEY;
        iev.code = KEY_CAPSLOCK;
        iev.value = caps_vals[i];
        assert(write(pfd[1], &iev, sizeof(iev)) == (ssize_t)sizeof(iev));
    }
    // Sentinel KEY_B down proves all preceding Caps Lock events were processed.
    memset(&iev, 0, sizeof(iev));
    iev.type = EV_KEY;
    iev.code = KEY_B;
    iev.value = 1;
    assert(write(pfd[1], &iev, sizeof(iev)) == (ssize_t)sizeof(iev));
    uint64_t cwords[32] = { 0 };
    uint64_t cgot = 0;
    for (int i = 0; i < 100 && cgot < 3; i++) {
        uint64_t n = hex_mac_hotkey_poll(fhk, cwords + cgot * 4, 32 - cgot * 4);
        cgot += n;
        if (cgot < 3) hex_mac_sleep_ms(2);
    }
    assert(cgot == 3);
    assert(cwords[0] == 8u && cwords[1] == 1u);
    assert(cwords[4] == 8u && cwords[5] == 0u);
    assert(cwords[8] == 1u && cwords[9] == 11u);
    close(pfd[1]);
    for (int i = 0; i < 100 && hex_mac_hotkey_is_active(fhk) != 0; i++) {
        hex_mac_sleep_ms(2);
    }
    assert(hex_mac_hotkey_is_active(fhk) == 0);
    assert(hex_mac_hotkey_poll(fhk, words, 8) == 0);
    assert(hex_mac_hotkey_stop(fhk) == 1);

    // Disconnecting an evdev fd while a modifier is held clears live_mods and emits Reset (10) + Mods (3, 0).
    int mpfd[2] = { -1, -1 };
    assert(pipe2(mpfd, O_NONBLOCK | O_CLOEXEC) == 0);
    uint64_t mhk = hx_hotkey_start_with_fd(mpfd[0]);
    assert(mhk != 0 && hex_mac_hotkey_is_active(mhk) == 1);
    memset(&iev, 0, sizeof(iev));
    iev.type = EV_KEY;
    iev.code = KEY_LEFTALT;
    iev.value = 1;
    assert(write(mpfd[1], &iev, sizeof(iev)) == (ssize_t)sizeof(iev));
    uint64_t mwords[16] = { 0 };
    uint64_t mgot = 0;
    for (int i = 0; i < 100 && mgot == 0; i++) {
        mgot = hex_mac_hotkey_poll(mhk, mwords, 16);
        if (mgot == 0) hex_mac_sleep_ms(2);
    }
    assert(mgot == 1 && mwords[0] == 3u && mwords[2] == (1uLL << 2));
    close(mpfd[1]);
    for (int i = 0; i < 100 && hex_mac_hotkey_is_active(mhk) != 0; i++) {
        hex_mac_sleep_ms(2);
    }
    assert(hex_mac_hotkey_is_active(mhk) == 0);
    uint64_t rgot = hex_mac_hotkey_poll(mhk, mwords, 16);
    assert(rgot == 2);
    assert(mwords[0] == 10u && mwords[1] == 0u && mwords[2] == 0u);
    assert(mwords[4] == 3u && mwords[5] == 0u && mwords[6] == 0u);
    assert(hex_mac_hotkey_stop(mhk) == 1);
    assert(hx_hotkey_start_with_fd(-1) == 0);

    uint64_t tray = hex_mac_status_open();
    assert(tray != 0);
    assert(hex_mac_status_set_visible(0, 0) == 0);
    assert(hex_mac_status_set_visible(tray, 0) == 0);
    assert(hex_mac_status_poll(tray) == 0);
    assert(hex_mac_status_close(tray) == 1);
}

static void test_spawn_write_stdin_and_mic_apps(void) {
    // 1. Normal write to cat succeeds.
    const uint8_t msg[] = "hello-pipe";
    char *cat_argv[] = { "cat", NULL };
    assert(hx_spawn_write_stdin(cat_argv, msg, sizeof(msg) - 1, 2000));

    // 2. Large write (> pipe buffer) to an immediately-exiting child must not die to SIGPIPE.
    size_t big_len = 256u * 1024u;
    uint8_t *big = (uint8_t *)calloc(1, big_len);
    assert(big != NULL);
    char *true_argv[] = { "true", NULL };
    assert(!hx_spawn_write_stdin(true_argv, big, big_len, 2000));

    // 3. Large write to a stalled child that never reads stdin must honor timeout_ms.
    char *sleep_argv[] = { "sleep", "10", NULL };
    uint64_t t0 = hex_mac_now_ns();
    assert(!hx_spawn_write_stdin(sleep_argv, big, big_len, 150));
    uint64_t dt_ms = (hex_mac_now_ns() - t0) / 1000000uLL;
    assert(dt_ms < 2000uLL);
    free(big);

    // 4. hex_mac_active_mic_apps must not leak bin/name from a pid-less Source Output block.
    char tmpl[] = "/tmp/bh-pactl-XXXXXX";
    char *dir = mkdtemp(tmpl);
    assert(dir != NULL);
    char script[256];
    snprintf(script, sizeof(script), "%s/pactl", dir);
    FILE *fp = fopen(script, "w");
    assert(fp != NULL);
    fputs("#!/bin/sh\n"
          "cat <<'EOF'\n"
          "Source Output #1\n"
          "\tProperties:\n"
          "\t\tapplication.process.binary = \"stale-bin\"\n"
          "\t\tapplication.name = \"Stale App\"\n"
          "Source Output #2\n"
          "\tProperties:\n"
          "\t\tapplication.process.id = \"999999\"\n"
          "\t\tapplication.name = \"Fresh App\"\n"
          "EOF\n", fp);
    fclose(fp);
    assert(chmod(script, 0700) == 0);

    const char *old_path = getenv("PATH");
    char *saved_path = old_path ? strdup(old_path) : NULL;
    char new_path[4096];
    snprintf(new_path, sizeof(new_path), "%s:%s", dir, saved_path ? saved_path : "/usr/bin:/bin");
    assert(setenv("PATH", new_path, 1) == 0);

    uint8_t out[512] = { 0 };
    uint64_t n = hex_mac_active_mic_apps(out, sizeof(out) - 1);
    out[n] = '\0';
    assert(strcmp((const char *)out, "999999\tFresh App\tFresh App\n") == 0);

    if (saved_path) { assert(setenv("PATH", saved_path, 1) == 0); free(saved_path); }
    else { assert(unsetenv("PATH") == 0); }
    assert(unlink(script) == 0);
    assert(rmdir(dir) == 0);
}

static void write_ev_key(int fd, uint16_t code, int32_t value) {
    struct input_event ev;
    memset(&ev, 0, sizeof(ev));
    ev.type = EV_KEY;
    ev.code = code;
    ev.value = value;
    assert(write(fd, &ev, sizeof(ev)) == (ssize_t)sizeof(ev));
}

static uint64_t poll_ev_count(uint64_t hk, uint64_t *words, uint64_t word_cap, uint64_t want) {
    uint64_t got = 0;
    for (int i = 0; i < 150 && got < want; i++) {
        got += hex_mac_hotkey_poll(hk, words + got * 4u, word_cap - got * 4u);
        if (got < want) hex_mac_sleep_ms(2);
    }
    return got;
}

static void test_evdev_per_device_mods_and_hotplug(void) {
    const uint64_t l_opt = 1uLL << 2;
    const uint64_t l_ctrl = 1uLL << 4;

    uint32_t mods[3] = { (uint32_t)l_opt, 0u, (uint32_t)(l_opt | l_ctrl) };
    assert(hx_evdev_mods_or(mods, 0) == 0u);
    assert(hx_evdev_mods_or(mods, 2) == l_opt);
    assert(hx_evdev_mods_or(mods, 3) == (l_opt | l_ctrl));

    int sfds[3] = { 3, -1, 7 };
    dev_t srdevs[3] = { 0x0d40, 0x0d41, 0 };
    assert(hx_evdev_has_rdev(sfds, srdevs, 3, 0x0d40));
    assert(!hx_evdev_has_rdev(sfds, srdevs, 3, 0x0d41)); // closed slot ignored
    assert(!hx_evdev_has_rdev(sfds, srdevs, 3, 0));      // zero rdev ignored
    assert(!hx_evdev_has_rdev(NULL, srdevs, 3, 0x0d40));
    assert(!hx_evdev_has_rdev(sfds, NULL, 3, 0x0d40));

    int bad_fds[2] = { 0, -1 };
    assert(hx_hotkey_start_with_fds(NULL, 1) == 0);
    assert(hx_hotkey_start_with_fds(bad_fds, 0) == 0);
    assert(hx_hotkey_start_with_fds(bad_fds, 33) == 0);
    assert(hx_hotkey_start_with_fds(bad_fds, 2) == 0);

    // 1. Three devices: kbd_a (Alt), mouse (no mods), kbd_b (Alt + Ctrl).
    int ka[2], ms[2], kb[2];
    assert(pipe2(ka, O_NONBLOCK | O_CLOEXEC) == 0);
    assert(pipe2(ms, O_NONBLOCK | O_CLOEXEC) == 0);
    assert(pipe2(kb, O_NONBLOCK | O_CLOEXEC) == 0);
    int rfds[3] = { ka[0], ms[0], kb[0] };
    uint64_t hk = hx_hotkey_start_with_fds(rfds, 3);
    assert(hk != 0 && hex_mac_hotkey_is_active(hk) == 1);

    uint64_t w[32] = { 0 };
    write_ev_key(ka[1], KEY_LEFTALT, 1);
    assert(poll_ev_count(hk, w, 32, 1) == 1 && w[0] == 3u && w[2] == l_opt);

    // Unplugging mouse (dev_mods == 0) must not clear Alt or emit Reset (10) / Mods (3).
    close(ms[1]);
    hex_mac_sleep_ms(20);
    assert(hex_mac_hotkey_is_active(hk) == 1);
    write_ev_key(ka[1], KEY_A, 1);
    assert(poll_ev_count(hk, w, 32, 1) == 1 && w[0] == 1u && w[1] == 0u && w[2] == l_opt);
    assert(hex_mac_hotkey_poll(hk, w, 32) == 0);

    // Pressing and releasing overlapping Alt on kbd_b keeps live_mods == l_opt silently.
    write_ev_key(kb[1], KEY_LEFTALT, 1);
    write_ev_key(kb[1], KEY_LEFTALT, 0);
    write_ev_key(kb[1], KEY_LEFTALT, 1);
    write_ev_key(kb[1], KEY_LEFTCTRL, 1);
    assert(poll_ev_count(hk, w, 32, 1) == 1 && w[0] == 3u && w[2] == (l_opt | l_ctrl));
    assert(hex_mac_hotkey_poll(hk, w, 32) == 0);

    // Unplugging kbd_b drops only Ctrl and preserves kbd_a's Alt.
    close(kb[1]);
    assert(poll_ev_count(hk, w, 32, 2) == 2);
    assert(w[0] == 10u && w[1] == 0u && w[2] == l_opt);
    assert(w[4] == 3u && w[5] == 0u && w[6] == l_opt);
    assert(hex_mac_hotkey_is_active(hk) == 1);

    // Unplugging kbd_a drops the remaining Alt and deactivates the tap.
    close(ka[1]);
    for (int i = 0; i < 100 && hex_mac_hotkey_is_active(hk) != 0; i++) hex_mac_sleep_ms(2);
    assert(hex_mac_hotkey_is_active(hk) == 0);
    assert(hex_mac_hotkey_poll(hk, w, 32) == 2);
    assert(w[0] == 10u && w[2] == 0u && w[4] == 3u && w[6] == 0u);
    assert(hex_mac_hotkey_stop(hk) == 1);

    // 2. Unplugging a second keyboard holding only an already-held Alt emits nothing.
    int pa[2], pb[2];
    assert(pipe2(pa, O_NONBLOCK | O_CLOEXEC) == 0);
    assert(pipe2(pb, O_NONBLOCK | O_CLOEXEC) == 0);
    int pfds2[2] = { pa[0], pb[0] };
    uint64_t hk2 = hx_hotkey_start_with_fds(pfds2, 2);
    assert(hk2 != 0);
    write_ev_key(pa[1], KEY_LEFTALT, 1);
    assert(poll_ev_count(hk2, w, 32, 1) == 1 && w[0] == 3u && w[2] == l_opt);
    write_ev_key(pb[1], KEY_LEFTALT, 1);
    hex_mac_sleep_ms(10);
    close(pb[1]);
    hex_mac_sleep_ms(20);
    write_ev_key(pa[1], KEY_S, 1);
    assert(poll_ev_count(hk2, w, 32, 1) == 1 && w[0] == 1u && w[1] == 1u && w[2] == l_opt);
    assert(hex_mac_hotkey_poll(hk2, w, 32) == 0);
    close(pa[1]);
    assert(hex_mac_hotkey_stop(hk2) == 1);

    // 3. inotify watch opens with IN_NONBLOCK | IN_CLOEXEC and sees IN_CREATE + IN_ATTRIB.
    assert(hx_evdev_watch_open("/nonexistent/blood-hex-evdev-dir") == -1);
    char tmpl[] = "/tmp/bh-ino-XXXXXX";
    char *dir = mkdtemp(tmpl);
    assert(dir != NULL);
    int ifd = hx_evdev_watch_open(dir);
    assert(ifd >= 0);
    assert((fcntl(ifd, F_GETFL) & O_NONBLOCK) != 0);
    assert((fcntl(ifd, F_GETFD) & FD_CLOEXEC) != 0);
    char evp[256];
    snprintf(evp, sizeof(evp), "%s/event0", dir);
    int cfd = open(evp, O_CREAT | O_WRONLY | O_CLOEXEC, 0600);
    assert(cfd >= 0);
    close(cfd);
    assert(chmod(evp, 0660) == 0);
    _Alignas(struct inotify_event) char ibuf[512];
    uint32_t seen_mask = 0;
    ssize_t rd = read(ifd, ibuf, sizeof(ibuf));
    assert(rd > 0);
    for (ssize_t off = 0; off + (ssize_t)sizeof(struct inotify_event) <= rd; ) {
        const struct inotify_event *ie = (const struct inotify_event *)(ibuf + off);
        if (ie->len > 0 && strcmp(ie->name, "event0") == 0) seen_mask |= ie->mask;
        off += (ssize_t)(sizeof(*ie) + ie->len);
    }
    assert((seen_mask & IN_CREATE) != 0 && (seen_mask & IN_ATTRIB) != 0);
    close(ifd);
    assert(unlink(evp) == 0 && rmdir(dir) == 0);
}

static bool sni_dbus_call(const char *dest, const char *method, const char *a1, const char *a2,
                          char *out, size_t cap) {
    char dest_arg[128];
    snprintf(dest_arg, sizeof(dest_arg), "--dest=%s", dest);
    char *argv[10] = {
        "dbus-send", "--session", "--print-reply", dest_arg,
        "/StatusNotifierItem", (char *)method, (char *)a1, (char *)a2, NULL, NULL
    };
    ssize_t n = hx_spawn_capture(argv, out, cap, 2000);
    return n > 0;
}

static void test_sni_mode_mapping_and_dbus(void) {
    assert(strcmp(hx_sni_mode_icon(0), "audio-input-microphone") == 0);
    assert(strcmp(hx_sni_mode_icon(1), "media-record") == 0);
    assert(strcmp(hx_sni_mode_icon(2), "emblem-synchronizing") == 0);
    assert(strcmp(hx_sni_mode_icon(3), "dialog-error") == 0);
    assert(strcmp(hx_sni_mode_icon(4), "media-record") == 0);
    assert(strcmp(hx_sni_mode_icon(5), "call-start") == 0);
    assert(strcmp(hx_sni_mode_icon(6), "media-record") == 0);
    assert(strcmp(hx_sni_mode_icon(99), "audio-input-microphone") == 0);

    assert(strcmp(hx_sni_mode_title(0), "Blood Hex") == 0);
    assert(strcmp(hx_sni_mode_title(1), "Blood Hex (Listening)") == 0);
    assert(strcmp(hx_sni_mode_title(2), "Blood Hex (Processing)") == 0);
    assert(strcmp(hx_sni_mode_title(3), "Blood Hex (Error)") == 0);
    assert(strcmp(hx_sni_mode_title(4), "Blood Hex (Recording)") == 0);
    assert(strcmp(hx_sni_mode_title(5), "Blood Hex (Call Detected)") == 0);
    assert(strcmp(hx_sni_mode_title(6), "Blood Hex (Recording Screen)") == 0);
    assert(strcmp(hx_sni_mode_title(99), "Blood Hex") == 0);

    // Optional live smoke test against a caller-supplied private dbus-daemon --session.
    const char *run_dbus = getenv("BLOOD_HEX_TEST_SNI_DBUS");
    if (!run_dbus || strcmp(run_dbus, "1") != 0) return;
    assert(getenv("DBUS_SESSION_BUS_ADDRESS") != NULL);

    typedef struct { const char *name; const char *message; unsigned flags; void *pad[5]; } DbErr;
    void *lib = dlopen("libdbus-1.so.3", RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE);
    assert(lib != NULL);
    void (*err_init)(DbErr *) = dlsym(lib, "dbus_error_init");
    uint32_t (*err_is_set)(const DbErr *) = dlsym(lib, "dbus_error_is_set");
    void (*err_free)(DbErr *) = dlsym(lib, "dbus_error_free");
    void *(*bus_get)(int, DbErr *) = dlsym(lib, "dbus_bus_get_private");
    void (*set_exit)(void *, uint32_t) = dlsym(lib, "dbus_connection_set_exit_on_disconnect");
    void (*add_match)(void *, const char *, DbErr *) = dlsym(lib, "dbus_bus_add_match");
    void (*conn_flush)(void *) = dlsym(lib, "dbus_connection_flush");
    uint32_t (*conn_rw)(void *, int) = dlsym(lib, "dbus_connection_read_write");
    void *(*conn_pop)(void *) = dlsym(lib, "dbus_connection_pop_message");
    uint32_t (*is_sig)(void *, const char *, const char *) = dlsym(lib, "dbus_message_is_signal");
    void (*msg_unref)(void *) = dlsym(lib, "dbus_message_unref");
    void (*conn_close)(void *) = dlsym(lib, "dbus_connection_close");
    void (*conn_unref)(void *) = dlsym(lib, "dbus_connection_unref");
    assert(err_init && err_is_set && err_free && bus_get && add_match && conn_flush &&
           conn_rw && conn_pop && is_sig && msg_unref && conn_close && conn_unref);

    DbErr err;
    err_init(&err);
    void *obs = bus_get(0, &err);
    assert(obs != NULL && !err_is_set(&err));
    if (set_exit) set_exit(obs, 0u);
    add_match(obs, "type='signal',interface='org.kde.StatusNotifierItem',path='/StatusNotifierItem'", &err);
    assert(!err_is_set(&err));
    conn_flush(obs);

    uint64_t tray = hex_mac_status_open();
    assert(tray != 0);
    char dest[96], buf[4096];
    snprintf(dest, sizeof(dest), "org.kde.StatusNotifierItem-%d-1", (int)getpid());
    bool ready = false;
    for (int i = 0; i < 40 && !ready; i++) {
        if (sni_dbus_call(dest, "org.freedesktop.DBus.Introspectable.Introspect", NULL, NULL, buf, sizeof(buf)) &&
            strstr(buf, "NewIcon") && strstr(buf, "NewTitle")) {
            ready = true;
        } else {
            hex_mac_sleep_ms(25);
        }
    }
    assert(ready);
    assert(sni_dbus_call(dest, "org.freedesktop.DBus.Properties.Get",
                         "string:org.kde.StatusNotifierItem", "string:IconName", buf, sizeof(buf)));
    assert(strstr(buf, "audio-input-microphone") != NULL);

    int new_icon = 0, new_title = 0;
    // 0 -> 1 (Listening): both IconName and Title change.
    assert(hex_mac_status_set_mode(tray, 1u) == 1u);
    for (int i = 0; i < 40 && (new_icon < 1 || new_title < 1); i++) {
        assert(conn_rw(obs, 50));
        void *m;
        while ((m = conn_pop(obs)) != NULL) {
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewIcon")) new_icon++;
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewTitle")) new_title++;
            msg_unref(m);
        }
    }
    assert(new_icon == 1 && new_title == 1);
    assert(sni_dbus_call(dest, "org.freedesktop.DBus.Properties.GetAll",
                         "string:org.kde.StatusNotifierItem", NULL, buf, sizeof(buf)));
    assert(strstr(buf, "media-record") != NULL && strstr(buf, "Blood Hex (Listening)") != NULL);

    // 1 -> 4 (Recording): same IconName (media-record), new Title -> only NewTitle fires.
    assert(hex_mac_status_set_mode(tray, 4u) == 1u);
    for (int i = 0; i < 40 && new_title < 2; i++) {
        assert(conn_rw(obs, 50));
        void *m;
        while ((m = conn_pop(obs)) != NULL) {
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewIcon")) new_icon++;
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewTitle")) new_title++;
            msg_unref(m);
        }
    }
    assert(new_icon == 1 && new_title == 2);
    assert(sni_dbus_call(dest, "org.freedesktop.DBus.Properties.Get",
                         "string:org.kde.StatusNotifierItem", "string:Title", buf, sizeof(buf)));
    assert(strstr(buf, "Blood Hex (Recording)") != NULL);

    // 4 -> 0 (Idle): both IconName and Title change back.
    assert(hex_mac_status_set_mode(tray, 0u) == 1u);
    for (int i = 0; i < 40 && (new_icon < 2 || new_title < 3); i++) {
        assert(conn_rw(obs, 50));
        void *m;
        while ((m = conn_pop(obs)) != NULL) {
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewIcon")) new_icon++;
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewTitle")) new_title++;
            msg_unref(m);
        }
    }
    assert(new_icon == 2 && new_title == 3);

    assert(hex_mac_status_close(tray) == 1u);
    conn_close(obs);
    conn_unref(obs);
    err_free(&err);
    dlclose(lib);
    printf("ok: SNI live D-Bus signals verified (NewIcon=%d, NewTitle=%d)\n", new_icon, new_title);
}

static void test_wayland_output_index_headless(void) {
    const uint8_t *dp1 = (const uint8_t *)"DP-1";
    assert(unsetenv("WAYLAND_DISPLAY") == 0);
    assert(hex_mac_linux_wayland_output_index(dp1, 4) == UINT32_MAX);
    const char *raw_xdg = getenv("XDG_RUNTIME_DIR");
    char *saved_xdg = raw_xdg ? strdup(raw_xdg) : NULL;
    assert(setenv("XDG_RUNTIME_DIR", "/tmp", 1) == 0);
    assert(setenv("WAYLAND_DISPLAY", "blood-hex-missing-wayland-99999", 1) == 0);
    assert(hex_mac_linux_wayland_output_index(dp1, 4) == UINT32_MAX);
    assert(hex_mac_linux_wayland_output_index(NULL, 4) == UINT32_MAX);
    assert(hex_mac_linux_wayland_output_index(dp1, 0) == UINT32_MAX);
    assert(hex_mac_linux_wayland_output_index((const uint8_t *)"DP\0-1", 5) == UINT32_MAX);
    assert(unsetenv("WAYLAND_DISPLAY") == 0);
    if (saved_xdg) { assert(setenv("XDG_RUNTIME_DIR", saved_xdg, 1) == 0); free(saved_xdg); }
    else { assert(unsetenv("XDG_RUNTIME_DIR") == 0); }
}

#include "test_kde_linux.h"
int main(void) {
    test_clocks_and_anchor();
    test_wayland_output_index_headless();
    test_kde_active_window_headless();
    test_audio_join_or_detach();
    test_keycodes();
    test_middle_mouse_drag();
    test_x11_middle_mouse_drag();
    test_ring_buffer();
    test_asr_hotkey_tray_and_headless_x11();
    test_evdev_per_device_mods_and_hotplug();
    test_sni_mode_mapping_and_dbus();
    test_spawn_write_stdin_and_mic_apps();
    printf("ok: all Linux C host unit tests passed\n");
    return 0;
}
