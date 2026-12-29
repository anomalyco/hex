// Verifies hex_mac_wake_ui() resolves a statically linked blood_linux_wake_ui()
// via a weak symbol without -rdynamic, and wakes cleanly across threads and
// hotkey events. (test_linux_host.c covers the unlinked NULL no-op fallback.)
#include "linux_util.h"
#include <assert.h>
#include <fcntl.h>
#include <linux/input.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static atomic_uint_fast64_t g_wake_calls = 0;

void blood_linux_wake_ui(void) {
    (void)atomic_fetch_add_explicit(&g_wake_calls, 1u, memory_order_acq_rel);
}

static void *wake_worker(void *arg) {
    size_t iters = *(const size_t *)arg;
    for (size_t i = 0; i < iters; i++) {
        hex_mac_wake_ui();
    }
    return NULL;
}

static void test_direct_and_concurrent_wake(void) {
    atomic_store_explicit(&g_wake_calls, 0u, memory_order_release);
    hex_mac_wake_ui();
    assert(atomic_load_explicit(&g_wake_calls, memory_order_acquire) == 1u);

    enum { kThreads = 4 };
    const size_t iters = 250;
    pthread_t th[kThreads];
    for (int i = 0; i < kThreads; i++) {
        assert(pthread_create(&th[i], NULL, wake_worker, (void *)&iters) == 0);
    }
    for (int i = 0; i < kThreads; i++) {
        assert(pthread_join(th[i], NULL) == 0);
    }
    assert(atomic_load_explicit(&g_wake_calls, memory_order_acquire) == 1u + (uint64_t)kThreads * iters);
}

static void write_ev_key(int fd, uint16_t code, int32_t value) {
    struct input_event ev;
    memset(&ev, 0, sizeof(ev));
    ev.type = EV_KEY;
    ev.code = code;
    ev.value = value;
    assert(write(fd, &ev, sizeof(ev)) == (ssize_t)sizeof(ev));
}

static void test_hotkey_producer_wakes(void) {
    int pfd[2] = { -1, -1 };
    assert(pipe2(pfd, O_NONBLOCK | O_CLOEXEC) == 0);
    uint64_t hk = hx_hotkey_start_with_fd(pfd[0]);
    assert(hk != 0);

    // Allow only ANSI keycode 0 (KEY_A) as a plain-key wake; KEY_B (ANSI 11) must not wake.
    assert(hex_mac_hotkey_set_wake_filter(hk, 0u, 0u, 0u, 1uLL << 0, 0u, 0u) == 1u);
    uint64_t before = atomic_load_explicit(&g_wake_calls, memory_order_acquire);

    write_ev_key(pfd[1], KEY_B, 1);
    uint64_t buf[16];
    uint64_t got = 0;
    for (int i = 0; i < 100 && got == 0; i++) {
        got = hex_mac_hotkey_poll(hk, buf, 16);
        if (got == 0) hex_mac_sleep_ms(2);
    }
    assert(got == 1u);
    assert(atomic_load_explicit(&g_wake_calls, memory_order_acquire) == before);

    write_ev_key(pfd[1], KEY_A, 1);
    for (int i = 0; i < 100; i++) {
        if (atomic_load_explicit(&g_wake_calls, memory_order_acquire) > before) break;
        hex_mac_sleep_ms(2);
    }
    assert(atomic_load_explicit(&g_wake_calls, memory_order_acquire) == before + 1u);

    close(pfd[1]);
    assert(hex_mac_hotkey_stop(hk) == 1u);
}

int main(void) {
    test_direct_and_concurrent_wake();
    test_hotkey_producer_wakes();
    printf("ok: all Linux UI wake unit tests passed\n");
    return 0;
}
