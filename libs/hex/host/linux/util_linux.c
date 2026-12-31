// Shared Linux C11 string, session, and subprocess (posix_spawnp) helpers
// retained solely for audio_linux.c, hotkey_linux.c, and runtime_linux.c.
#include "linux_util.h"
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

extern char **environ;

// ---- Bounded string helpers ----

void hx_strlcpy(char *dst, const char *src, size_t cap) {
    if (!dst || cap == 0) return;
    if (!src) { dst[0] = '\0'; return; }
    size_t n = strnlen(src, cap - 1);
    memcpy(dst, src, n);
    dst[n] = '\0';
}

bool hx_copy_cstr(const uint8_t *src, uint64_t len, char *dst, size_t dst_cap) {
    if (!src || !dst || dst_cap == 0 || len == 0 || len >= dst_cap) return false;
    if (memchr(src, '\0', (size_t)len) != NULL) return false;
    memcpy(dst, src, (size_t)len);
    dst[len] = '\0';
    return true;
}

char *hx_dup_cstr(const uint8_t *src, uint64_t len, size_t max_len) {
    if (!src || len == 0 || len > max_len) return NULL;
    if (memchr(src, '\0', (size_t)len) != NULL) return NULL;
    char *s = (char *)malloc((size_t)len + 1u);
    if (!s) return NULL;
    memcpy(s, src, (size_t)len);
    s[len] = '\0';
    return s;
}

uint64_t hx_write_utf8(const char *s, uint8_t *out, uint64_t cap) {
    if (!s || !out || cap == 0) return 0;
    uint64_t len = (uint64_t)strlen(s);
    uint64_t n = hex_utf8_safe_prefix(s, len, cap);
    if (n > 0) memcpy(out, s, (size_t)n);
    return n;
}

// ---- Session & subprocess helpers ----

bool hx_is_wayland(void) {
    const char *wd = getenv("WAYLAND_DISPLAY");
    if (wd && wd[0] != '\0') return true;
    const char *st = getenv("XDG_SESSION_TYPE");
    return st && strcmp(st, "wayland") == 0;
}

bool hx_is_x11(void) {
    const char *d = getenv("DISPLAY");
    return d && d[0] != '\0';
}

bool hx_has_cmd(const char *name) {
    if (!name || !name[0]) return false;
    if (strchr(name, '/')) return access(name, X_OK) == 0;
    const char *path = getenv("PATH");
    if (!path || !path[0]) path = "/usr/local/bin:/usr/bin:/bin";
    char buf[PATH_MAX];
    const char *p = path;
    while (*p) {
        const char *colon = strchr(p, ':');
        size_t dlen = colon ? (size_t)(colon - p) : strlen(p);
        if (dlen > 0 && dlen + 1 + strlen(name) < sizeof(buf)) {
            memcpy(buf, p, dlen);
            buf[dlen] = '/';
            strcpy(buf + dlen + 1, name);
            if (access(buf, X_OK) == 0) return true;
        }
        if (!colon) break;
        p = colon + 1;
    }
    return false;
}

static int wait_pid_timeout(pid_t pid, int timeout_ms) {
    uint64_t start = hex_mac_now_ns();
    uint64_t limit = timeout_ms > 0 ? (uint64_t)timeout_ms * 1000000uLL : 5000000000uLL;
    for (;;) {
        int st = 0;
        pid_t r = waitpid(pid, &st, WNOHANG);
        if (r == pid) {
            if (WIFEXITED(st)) return WEXITSTATUS(st);
            return -1;
        }
        if (r < 0 && errno != EINTR) return -1;
        if (hex_mac_now_ns() - start >= limit) {
            (void)kill(pid, SIGKILL);
            while (waitpid(pid, &st, 0) < 0 && errno == EINTR) {}
            return -2;
        }
        struct timespec ts = { 0, 5000000L };
        (void)nanosleep(&ts, NULL);
    }
}

int hx_spawn_wait(char *const argv[], int timeout_ms) {
    if (!argv || !argv[0]) return -1;
    posix_spawn_file_actions_t fa;
    if (posix_spawn_file_actions_init(&fa) != 0) return -1;
    (void)posix_spawn_file_actions_addopen(&fa, 0, "/dev/null", O_RDONLY, 0);
    (void)posix_spawn_file_actions_addopen(&fa, 1, "/dev/null", O_WRONLY, 0);
    (void)posix_spawn_file_actions_addopen(&fa, 2, "/dev/null", O_WRONLY, 0);
    pid_t pid = -1;
    int rc = posix_spawnp(&pid, argv[0], &fa, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    if (rc != 0 || pid <= 0) return -1;
    return wait_pid_timeout(pid, timeout_ms);
}

ssize_t hx_spawn_capture(char *const argv[], char *out, size_t out_cap, int timeout_ms) {
    if (!argv || !argv[0] || !out || out_cap < 2) return -1;
    out[0] = '\0';
    int pfd[2];
    if (pipe2(pfd, O_CLOEXEC) != 0) return -1;
    posix_spawn_file_actions_t fa;
    if (posix_spawn_file_actions_init(&fa) != 0) { close(pfd[0]); close(pfd[1]); return -1; }
    (void)posix_spawn_file_actions_addopen(&fa, 0, "/dev/null", O_RDONLY, 0);
    (void)posix_spawn_file_actions_adddup2(&fa, pfd[1], 1);
    (void)posix_spawn_file_actions_addopen(&fa, 2, "/dev/null", O_WRONLY, 0);
    (void)posix_spawn_file_actions_addclose(&fa, pfd[0]);
    (void)posix_spawn_file_actions_addclose(&fa, pfd[1]);
    pid_t pid = -1;
    int rc = posix_spawnp(&pid, argv[0], &fa, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    close(pfd[1]);
    if (rc != 0 || pid <= 0) { close(pfd[0]); return -1; }

    int fl = fcntl(pfd[0], F_GETFL, 0);
    if (fl >= 0) (void)fcntl(pfd[0], F_SETFL, fl | O_NONBLOCK);
    size_t got = 0;
    uint64_t deadline = hex_mac_now_ns() + (uint64_t)(timeout_ms > 0 ? timeout_ms : 3000) * 1000000uLL;
    while (got + 1 < out_cap) {
        uint64_t now = hex_mac_now_ns();
        if (now >= deadline) break;
        int rem = (int)((deadline - now) / 1000000uLL);
        if (rem < 1) rem = 1;
        struct pollfd pf = { .fd = pfd[0], .events = POLLIN };
        int pr = poll(&pf, 1, rem);
        if (pr < 0) { if (errno == EINTR) continue; break; }
        if (pr == 0) break;
        ssize_t n = read(pfd[0], out + got, out_cap - 1 - got);
        if (n > 0) { got += (size_t)n; continue; }
        if (n == 0) break;
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) continue;
        break;
    }
    close(pfd[0]);
    out[got] = '\0';
    int code = wait_pid_timeout(pid, 200);
    return (code == 0 || got > 0) ? (ssize_t)got : -1;
}

bool hx_spawn_write_stdin(char *const argv[], const uint8_t *data, size_t len, int timeout_ms) {
    if (!argv || !argv[0] || (len > 0 && !data)) return false;
    int pfd[2];
    if (pipe2(pfd, O_CLOEXEC) != 0) return false;
    posix_spawn_file_actions_t fa;
    if (posix_spawn_file_actions_init(&fa) != 0) { close(pfd[0]); close(pfd[1]); return false; }
    (void)posix_spawn_file_actions_adddup2(&fa, pfd[0], 0);
    (void)posix_spawn_file_actions_addopen(&fa, 1, "/dev/null", O_WRONLY, 0);
    (void)posix_spawn_file_actions_addopen(&fa, 2, "/dev/null", O_WRONLY, 0);
    (void)posix_spawn_file_actions_addclose(&fa, pfd[0]);
    (void)posix_spawn_file_actions_addclose(&fa, pfd[1]);
    pid_t pid = -1;
    int rc = posix_spawnp(&pid, argv[0], &fa, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    close(pfd[0]);
    if (rc != 0 || pid <= 0) { close(pfd[1]); return false; }

    int budget_ms = timeout_ms > 0 ? timeout_ms : 3000;
    uint64_t start_ns = hex_mac_now_ns();
    uint64_t limit_ns = (uint64_t)budget_ms * 1000000uLL;
    int fl = fcntl(pfd[1], F_GETFL, 0);
    if (fl >= 0) (void)fcntl(pfd[1], F_SETFL, fl | O_NONBLOCK);

    // Block SIGPIPE on this thread during pipe writes so an early-exiting child yields EPIPE
    // instead of terminating the host process; clear only a SIGPIPE raised by our own write.
    sigset_t pipe_set, old_set, pending;
    sigemptyset(&pipe_set);
    sigaddset(&pipe_set, SIGPIPE);
    sigemptyset(&pending);
    bool had_pending = (sigpending(&pending) == 0 && sigismember(&pending, SIGPIPE) == 1);
    bool masked = (pthread_sigmask(SIG_BLOCK, &pipe_set, &old_set) == 0);
    bool saw_epipe = false;

    size_t off = 0;
    bool ok = true;
    while (off < len) {
        ssize_t n = write(pfd[1], data + off, len - off);
        if (n > 0) { off += (size_t)n; continue; }
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            uint64_t elapsed = hex_mac_now_ns() - start_ns;
            if (elapsed >= limit_ns) { ok = false; break; }
            uint64_t rem_ms = (limit_ns - elapsed + 999999uLL) / 1000000uLL;
            struct pollfd pf = { .fd = pfd[1], .events = POLLOUT, .revents = 0 };
            int pr = poll(&pf, 1, rem_ms > (uint64_t)INT_MAX ? INT_MAX : (int)rem_ms);
            if (pr < 0 && errno == EINTR) continue;
            if (pr <= 0 || (pf.revents & (POLLERR | POLLHUP | POLLNVAL))) { ok = false; break; }
            continue;
        }
        if (n < 0 && errno == EPIPE) saw_epipe = true;
        ok = false;
        break;
    }
    close(pfd[1]);
    if (masked) {
        if (saw_epipe && !had_pending) {
            struct timespec zero = { 0, 0 };
            while (sigtimedwait(&pipe_set, NULL, &zero) < 0 && errno == EINTR) {}
        }
        (void)pthread_sigmask(SIG_SETMASK, &old_set, NULL);
    }
    uint64_t elapsed = hex_mac_now_ns() - start_ns;
    int rem_wait_ms = elapsed >= limit_ns ? 1 : (int)((limit_ns - elapsed + 999999uLL) / 1000000uLL);
    int code = wait_pid_timeout(pid, rem_wait_ms);
    return ok && code == 0;
}

uint64_t hex_mac_redirect_stderr_if_null(const uint8_t *path, uint64_t path_len) {
    struct stat err_st;
    bool is_null = false;
    if (fstat(STDERR_FILENO, &err_st) != 0) {
        if (errno == EBADF) is_null = true;
    } else {
        struct stat null_st;
        if (stat("/dev/null", &null_st) == 0 &&
            err_st.st_dev == null_st.st_dev &&
            err_st.st_ino == null_st.st_ino) {
            is_null = true;
        }
    }
    if (!is_null) return 0u;
    char *p = hx_dup_cstr(path, path_len, 4096u);
    if (!p) return 0u;
    struct stat cur_st;
    if (lstat(p, &cur_st) == 0) {
        if (S_ISLNK(cur_st.st_mode) || !S_ISREG(cur_st.st_mode)) { free(p); return 0u; }
        if (cur_st.st_size > (off_t)(2 * 1024 * 1024)) {
            size_t plen = strlen(p);
            char *bak = (char *)malloc(plen + 3u);
            if (bak) {
                memcpy(bak, p, plen);
                bak[plen] = '.';
                bak[plen + 1u] = '1';
                bak[plen + 2u] = '\0';
                (void)rename(p, bak);
                free(bak);
            }
        }
    }
    int fd = open(p, O_WRONLY | O_CREAT | O_APPEND | O_NOFOLLOW, 0600);
    free(p);
    if (fd < 0) return 0u;
    struct stat fd_st;
    if (fstat(fd, &fd_st) != 0 || !S_ISREG(fd_st.st_mode)) {
        close(fd);
        return 0u;
    }
    (void)fflush(stderr);
    if (fd != STDERR_FILENO) {
        if (dup2(fd, STDERR_FILENO) < 0) {
            close(fd);
            return 0u;
        }
        close(fd);
    }
    (void)setvbuf(stderr, NULL, _IONBF, 0);
    return (uint64_t)getpid();
}
