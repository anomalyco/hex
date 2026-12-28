// Bounded POSIX join-or-detach and child-reap helpers for audio_linux.c.
// Uses CLOCK_MONOTONIC polling so it works on both glibc and musl and is
// immune to wall-clock jumps.
#ifndef HEX_LINUX_AUDIO_CLOSE_H
#define HEX_LINUX_AUDIO_CLOSE_H

#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define HX_AUDIO_CLOSE_TIMEOUT_MS 500u

static inline uint64_t hx_audio_mono_ns(void) {
    struct timespec ts = { 0, 0 };
    (void)clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000uLL + (uint64_t)ts.tv_nsec;
}

// Acquires the worker's ref before pthread_create and rolls it back on failure.
static inline bool hx_audio_spawn_owned(pthread_t *th, atomic_uint *refs,
                                        void *(*fn)(void *), void *arg) {
    (void)atomic_fetch_add_explicit(refs, 1u, memory_order_relaxed);
    if (pthread_create(th, NULL, fn, arg) == 0) return true;
    (void)atomic_fetch_sub_explicit(refs, 1u, memory_order_relaxed);
    return false;
}

// Waits up to timeout_ms for *exited to become true. The caller must hold a
// reference keeping `exited` alive for the duration of this call.
// Returns true if the thread was joined, or false if it timed out and was detached.
static inline bool hx_audio_join_or_detach(pthread_t th, atomic_bool *exited,
                                           uint64_t timeout_ms) {
    uint64_t start_ns = hx_audio_mono_ns();
    uint64_t limit_ns = timeout_ms * 1000000uLL;
    for (;;) {
        if (atomic_load_explicit(exited, memory_order_acquire)) {
            (void)pthread_join(th, NULL);
            return true;
        }
        uint64_t elapsed = hx_audio_mono_ns() - start_ns;
        if (elapsed >= limit_ns) {
            (void)pthread_detach(th);
            return false;
        }
        uint64_t rem_ns = limit_ns - elapsed;
        long sleep_ns = rem_ns < 5000000uLL ? (long)rem_ns : 5000000L;
        struct timespec ts = { 0, sleep_ns };
        (void)nanosleep(&ts, NULL);
    }
}

static inline void hx_audio_stop_thread(pthread_t th, atomic_bool *exited) {
    if (!hx_audio_join_or_detach(th, exited, HX_AUDIO_CLOSE_TIMEOUT_MS)) {
        fprintf(stderr, "blood-hex: warning: audio capture thread did not stop within 500 ms; detaching\n");
    }
}

static inline void hx_audio_reap_child(pid_t pid) {
    if (pid <= 0) return;
    int st = 0;
    pid_t wr;
    while ((wr = waitpid(pid, &st, WNOHANG)) < 0 && errno == EINTR) {}
    if (wr == 0) {
        (void)kill(pid, SIGKILL);
        while (waitpid(pid, &st, 0) < 0 && errno == EINTR) {}
    }
}

static inline void hx_audio_close_pipe(int pipe_fd, pid_t child_pid) {
    if (pipe_fd >= 0) close(pipe_fd);
    hx_audio_reap_child(child_pid);
}

#endif
