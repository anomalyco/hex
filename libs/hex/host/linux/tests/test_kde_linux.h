// Included exclusively by test_linux_host.c.
// Unit tests for KDE Plasma desktop gating and headless org_kde_plasma_window_management probes.
#ifndef HEX_TEST_KDE_LINUX_H
#define HEX_TEST_KDE_LINUX_H

static char *hx_test_save_env(const char *name) {
    const char *v = getenv(name);
    return v ? strdup(v) : NULL;
}

static void hx_test_restore_env(const char *name, char *saved) {
    if (saved) {
        assert(setenv(name, saved, 1) == 0);
        free(saved);
    } else {
        assert(unsetenv(name) == 0);
    }
}

static void test_kde_active_window_headless(void) {
    // Pure desktop-token matcher.
    assert(hx_linux_is_kde_desktop("KDE", NULL));
    assert(hx_linux_is_kde_desktop("plasma:KDE", NULL));
    assert(hx_linux_is_kde_desktop("KDE:plasma", NULL));
    assert(hx_linux_is_kde_desktop("kde", NULL));
    assert(hx_linux_is_kde_desktop("Kde", ""));
    assert(!hx_linux_is_kde_desktop("GNOME", NULL));
    assert(!hx_linux_is_kde_desktop("Hyprland", NULL));
    assert(!hx_linux_is_kde_desktop("KDE2", NULL));
    assert(!hx_linux_is_kde_desktop("X-KDE", NULL));
    assert(!hx_linux_is_kde_desktop(NULL, NULL));
    assert(!hx_linux_is_kde_desktop("", NULL));
    assert(!hx_linux_is_kde_desktop("::", ""));
    assert(hx_linux_is_kde_desktop(NULL, "true"));
    assert(hx_linux_is_kde_desktop("GNOME", "1"));
    assert(!hx_linux_is_kde_desktop("GNOME", ""));

    char *saved_wd = hx_test_save_env("WAYLAND_DISPLAY");
    char *saved_st = hx_test_save_env("XDG_SESSION_TYPE");
    char *saved_rt = hx_test_save_env("XDG_RUNTIME_DIR");
    char *saved_desk = hx_test_save_env("XDG_CURRENT_DESKTOP");
    char *saved_full = hx_test_save_env("KDE_FULL_SESSION");

    uint8_t app[256] = { 0 };
    uint8_t title[512] = { 0 };
    int64_t meta[3] = { 7, 8, 9 };

    // NULL / zero-cap buffers always return 0 and clear meta_out when meta_cap >= 3.
    assert(hex_mac_linux_kde_active_window(NULL, sizeof(app), title, sizeof(title), meta, 3) == 0);
    assert(meta[0] == 0 && meta[1] == 0 && meta[2] == 0);
    meta[0] = 1; meta[1] = 2; meta[2] = 3;
    assert(hex_mac_linux_kde_active_window(app, 0, title, sizeof(title), meta, 3) == 0);
    assert(meta[0] == 0 && meta[1] == 0 && meta[2] == 0);
    assert(hex_mac_linux_kde_active_window(NULL, 0, NULL, 0, NULL, 0) == 0);

    // Non-KDE desktop returns 0 without attempting a Wayland connection.
    assert(setenv("XDG_RUNTIME_DIR", "/tmp", 1) == 0);
    assert(setenv("WAYLAND_DISPLAY", "blood-hex-missing-wayland-99999", 1) == 0);
    assert(setenv("XDG_SESSION_TYPE", "wayland", 1) == 0);
    assert(setenv("XDG_CURRENT_DESKTOP", "GNOME", 1) == 0);
    assert(unsetenv("KDE_FULL_SESSION") == 0);
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);

    // Unset WAYLAND_DISPLAY returns 0 even when KDE and XDG_SESSION_TYPE=wayland are set.
    assert(setenv("XDG_CURRENT_DESKTOP", "KDE", 1) == 0);
    assert(unsetenv("WAYLAND_DISPLAY") == 0);
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);
    assert(unsetenv("XDG_SESSION_TYPE") == 0);
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);

    // Invalid WAYLAND_DISPLAY on KDE returns 0 cleanly (and repeated call hits TTL cache).
    assert(setenv("WAYLAND_DISPLAY", "blood-hex-missing-wayland-99999", 1) == 0);
    assert(setenv("XDG_SESSION_TYPE", "wayland", 1) == 0);
    meta[0] = 4; meta[1] = 5; meta[2] = 6;
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);
    assert(meta[0] == 0 && meta[1] == 0 && meta[2] == 0);
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), NULL, 0, NULL, 0) == 0);

    hx_test_restore_env("WAYLAND_DISPLAY", saved_wd);
    hx_test_restore_env("XDG_SESSION_TYPE", saved_st);
    hx_test_restore_env("XDG_RUNTIME_DIR", saved_rt);
    hx_test_restore_env("XDG_CURRENT_DESKTOP", saved_desk);
    hx_test_restore_env("KDE_FULL_SESSION", saved_full);
}

#include "audio_close_linux.h"

typedef struct {
    atomic_uint     refs;
    atomic_bool     exited;
    atomic_int     *freed_count;
    pthread_mutex_t *gate_mu;
    pthread_cond_t  *gate_cv;
    bool            *gate_open;
} HxTestCloseCtx;

static void hx_test_close_release(HxTestCloseCtx *c) {
    if (atomic_fetch_sub_explicit(&c->refs, 1u, memory_order_acq_rel) != 1u) return;
    atomic_int *fc = c->freed_count;
    free(c);
    (void)atomic_fetch_add_explicit(fc, 1, memory_order_release);
}

static void *hx_test_close_worker(void *arg) {
    HxTestCloseCtx *c = (HxTestCloseCtx *)arg;
    if (c->gate_mu) {
        pthread_mutex_lock(c->gate_mu);
        while (!*c->gate_open) (void)pthread_cond_wait(c->gate_cv, c->gate_mu);
        pthread_mutex_unlock(c->gate_mu);
    }
    atomic_store_explicit(&c->exited, true, memory_order_release);
    hx_test_close_release(c);
    return NULL;
}

static void test_audio_join_or_detach(void) {
    // 1. Fast-exiting worker: joined synchronously and freed on caller release.
    static atomic_int freed_fast = 0;
    atomic_store(&freed_fast, 0);
    HxTestCloseCtx *fast = (HxTestCloseCtx *)calloc(1, sizeof(*fast));
    assert(fast != NULL);
    atomic_init(&fast->refs, 1u);
    atomic_init(&fast->exited, false);
    fast->freed_count = &freed_fast;
    pthread_t th;
    assert(hx_audio_spawn_owned(&th, &fast->refs, hx_test_close_worker, fast));
    assert(hx_audio_join_or_detach(th, &fast->exited, 500u));
    assert(atomic_load_explicit(&freed_fast, memory_order_acquire) == 0);
    hx_test_close_release(fast);
    assert(atomic_load_explicit(&freed_fast, memory_order_acquire) == 1);

    // 2. Blocked worker: detaches on timeout without freeing until worker exits.
    static atomic_int freed_slow = 0;
    static pthread_mutex_t gate_mu = PTHREAD_MUTEX_INITIALIZER;
    static pthread_cond_t gate_cv = PTHREAD_COND_INITIALIZER;
    static bool gate_open = false;
    atomic_store(&freed_slow, 0);
    pthread_mutex_lock(&gate_mu);
    gate_open = false;
    pthread_mutex_unlock(&gate_mu);

    HxTestCloseCtx *slow = (HxTestCloseCtx *)calloc(1, sizeof(*slow));
    assert(slow != NULL);
    atomic_init(&slow->refs, 1u);
    atomic_init(&slow->exited, false);
    slow->freed_count = &freed_slow;
    slow->gate_mu = &gate_mu;
    slow->gate_cv = &gate_cv;
    slow->gate_open = &gate_open;
    assert(hx_audio_spawn_owned(&th, &slow->refs, hx_test_close_worker, slow));

    uint64_t t0 = hx_audio_mono_ns();
    assert(!hx_audio_join_or_detach(th, &slow->exited, 40u));
    uint64_t dt_ms = (hx_audio_mono_ns() - t0) / 1000000uLL;
    assert(dt_ms >= 35u && dt_ms < 2000u);
    hx_test_close_release(slow);
    assert(atomic_load_explicit(&freed_slow, memory_order_acquire) == 0);

    // Unblock the detached worker and confirm it drops the final ref cleanly.
    pthread_mutex_lock(&gate_mu);
    gate_open = true;
    (void)pthread_cond_signal(&gate_cv);
    pthread_mutex_unlock(&gate_mu);
    uint64_t wait_start = hx_audio_mono_ns();
    while (atomic_load_explicit(&freed_slow, memory_order_acquire) == 0) {
        assert((hx_audio_mono_ns() - wait_start) < 2000000000uLL);
        struct timespec ts = { 0, 2000000L };
        (void)nanosleep(&ts, NULL);
    }
    assert(atomic_load_explicit(&freed_slow, memory_order_acquire) == 1);

    // 3. Child reaper terminates and reaps a still-running child without hanging.
    pid_t pid = fork();
    assert(pid >= 0);
    if (pid == 0) { for (;;) pause(); }
    hx_audio_reap_child(pid);
    int st = 0;
    assert(waitpid(pid, &st, WNOHANG) < 0 && errno == ECHILD);
    hx_audio_reap_child(-1);
}


#include "wayland_linux.h"

typedef struct {
    int   fd;
    int   cancels;
    int   destroys;
    bool  fire_done;
    void (*done_fn)(void *, void *, uint32_t);
    void *done_ud;
} HxMockWlDpy;

static int hx_mock_wl_get_fd(void *d) { return ((HxMockWlDpy *)d)->fd; }
static int hx_mock_wl_flush(void *d) { (void)d; return 0; }
static int hx_mock_wl_prepare_read(void *d) { (void)d; return 0; }
static void hx_mock_wl_cancel_read(void *d) { ((HxMockWlDpy *)d)->cancels++; }
static int hx_mock_wl_read_events(void *d) {
    HxMockWlDpy *m = (HxMockWlDpy *)d;
    uint8_t b = 0;
    (void)read(m->fd, &b, 1);
    return 0;
}
static int hx_mock_wl_dispatch_pending(void *d) {
    HxMockWlDpy *m = (HxMockWlDpy *)d;
    if (m->fire_done && m->done_fn) m->done_fn(m->done_ud, m, 1u);
    return 0;
}
static void *hx_mock_wl_marshal(void *p, uint32_t op, const void *iface,
                                uint32_t ver, uint32_t flags, ...) {
    (void)op; (void)iface; (void)ver; (void)flags;
    return p; // reuse HxMockWlDpy* as the dummy callback proxy
}
static int hx_mock_wl_add_listener(void *p, void (**impl)(void), void *data) {
    HxMockWlDpy *m = (HxMockWlDpy *)p;
    memcpy(&m->done_fn, impl, sizeof(m->done_fn));
    m->done_ud = data;
    return 0;
}
static void hx_mock_wl_proxy_destroy(void *p) { ((HxMockWlDpy *)p)->destroys++; }

static void test_wayland_roundtrip_bounded(void) {
    int pfd[2] = { -1, -1 };
    assert(pipe2(pfd, O_NONBLOCK | O_CLOEXEC) == 0);
    int dummy_iface = 0;
    HxWlApi api = {
        .get_fd           = hx_mock_wl_get_fd,
        .flush            = hx_mock_wl_flush,
        .prepare_read     = hx_mock_wl_prepare_read,
        .cancel_read      = hx_mock_wl_cancel_read,
        .read_events      = hx_mock_wl_read_events,
        .dispatch_pending = hx_mock_wl_dispatch_pending,
        .marshal_flags    = hx_mock_wl_marshal,
        .add_listener     = hx_mock_wl_add_listener,
        .proxy_destroy    = hx_mock_wl_proxy_destroy,
        .callback_iface   = &dummy_iface,
    };

    // 1. Stalled compositor times out promptly and cancels the pending read.
    HxMockWlDpy stalled = { .fd = pfd[0] };
    uint64_t t0 = hx_wl_mono_ns();
    assert(!hx_wl_roundtrip_until(&api, &stalled, t0 + 35uLL * 1000000uLL));
    uint64_t dt_ms = (hx_wl_mono_ns() - t0) / 1000000uLL;
    assert(dt_ms >= 30u && dt_ms < 2000u);
    assert(stalled.cancels == 1 && stalled.destroys == 1);

    // 2. Responsive compositor completes and destroys the sync callback proxy.
    HxMockWlDpy ready = { .fd = pfd[0], .fire_done = true };
    uint8_t b = 1;
    assert(write(pfd[1], &b, 1) == 1);
    assert(hx_wl_roundtrip_until(&api, &ready, hx_wl_mono_ns() + 500uLL * 1000000uLL));
    assert(ready.cancels == 0 && ready.destroys == 1);

    close(pfd[0]);
    close(pfd[1]);
}

uint64_t hx_hotkey_start_with_watch(int ino_fd, int (*open_fn)(const char *name, void *ud), void *ud);

typedef struct {
    int        read_fd;
    atomic_int calls;
} HxFakeHotplug;

static int hx_fake_evdev_open(const char *name, void *ud) {
    HxFakeHotplug *hp = (HxFakeHotplug *)ud;
    if (strcmp(name, "event0") != 0) return -1;
    if (atomic_fetch_add_explicit(&hp->calls, 1, memory_order_acq_rel) != 0) return -1;
    int fd = hp->read_fd;
    hp->read_fd = -1;
    return fd;
}

static void test_evdev_empty_startup_hotplug(void) {
    assert(hx_hotkey_start_with_watch(-1, NULL, NULL) == 0);

    char tmpl[] = "/tmp/bh-hp-XXXXXX";
    char *dir = mkdtemp(tmpl);
    assert(dir != NULL);

    // 1. Empty startup stays alive watching inotify, then activates on hotplug.
    int pfd[2] = { -1, -1 };
    assert(pipe2(pfd, O_NONBLOCK | O_CLOEXEC) == 0);
    HxFakeHotplug hp = { .read_fd = pfd[0], .calls = 0 };
    int ifd = hx_evdev_watch_open(dir);
    assert(ifd >= 0);

    uint64_t t0 = hex_mac_now_ns();
    uint64_t hk = hx_hotkey_start_with_watch(ifd, hx_fake_evdev_open, &hp);
    uint64_t start_ms = (hex_mac_now_ns() - t0) / 1000000uLL;
    assert(hk != 0 && start_ms < 200u);
    assert(hex_mac_hotkey_is_active(hk) == 0u);

    char evp[256];
    snprintf(evp, sizeof(evp), "%s/event0", dir);
    int cfd = open(evp, O_CREAT | O_WRONLY | O_CLOEXEC, 0600);
    assert(cfd >= 0);
    close(cfd);

    for (int i = 0; i < 150 && hex_mac_hotkey_is_active(hk) == 0u; i++) hex_mac_sleep_ms(2);
    assert(hex_mac_hotkey_is_active(hk) == 1u);

    write_ev_key(pfd[1], KEY_A, 1);
    uint64_t w[8] = { 0 };
    assert(poll_ev_count(hk, w, 8, 1) == 1u && w[0] == 1u && w[1] == 0u);

    close(pfd[1]);
    assert(hex_mac_hotkey_stop(hk) == 1u);
    if (hp.read_fd >= 0) close(hp.read_fd);
    assert(unlink(evp) == 0);

    // 2. Empty startup with no subsequent hotplug exits promptly on stop.
    int ifd2 = hx_evdev_watch_open(dir);
    assert(ifd2 >= 0);
    uint64_t hk2 = hx_hotkey_start_with_watch(ifd2, NULL, NULL);
    assert(hk2 != 0 && hex_mac_hotkey_is_active(hk2) == 0u);
    t0 = hex_mac_now_ns();
    assert(hex_mac_hotkey_stop(hk2) == 1u);
    assert((hex_mac_now_ns() - t0) / 1000000uLL < 1000u);

    assert(rmdir(dir) == 0);
}
#endif
