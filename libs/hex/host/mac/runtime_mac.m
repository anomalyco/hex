#import "hex_host.h"
#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>
#include <mach/mach_time.h>
#include <pthread.h>
#include <stdatomic.h>
#include <string.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

// Zero-initialized process-lifetime [dispatch_once_t, void *] anchors for the pure-Blood
// `pkg/objc` bridges (Blood has no mutable module-level statics).
uint64_t hex_mac_login_slot[2] = { 0, 0 };
uint64_t hex_mac_calendar_slot[2] = { 0, 0 };

// Shared by the microphone, hotkey, menu, ASR, AX and control-socket bridges.
static atomic_bool g_wake_pending = false;
static pthread_once_t g_tb_once = PTHREAD_ONCE_INIT;
static mach_timebase_info_data_t g_tb = { 1, 1 };

static void init_timebase(void) {
    mach_timebase_info(&g_tb);
    if (g_tb.denom == 0) {
        g_tb.numer = 1;
        g_tb.denom = 1;
    }
}

uint64_t hex_mac_now_ns(void) {
    pthread_once(&g_tb_once, init_timebase);
    return (uint64_t)((__uint128_t)mach_absolute_time() * g_tb.numer / g_tb.denom);
}

void hex_mac_wake_ui(void) {
    if (atomic_exchange_explicit(&g_wake_pending, true, memory_order_acq_rel)) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        atomic_store_explicit(&g_wake_pending, false, memory_order_release);
        if (!NSApp) return;
        @autoreleasepool {
            NSEvent *wake = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
                                               location:NSZeroPoint
                                          modifierFlags:0
                                              timestamp:0
                                           windowNumber:0
                                                context:nil
                                                subtype:0
                                                  data1:0
                                                  data2:0];
            if (wake) [NSApp postEvent:wake atStart:YES];
        }
    });
}

uint64_t hex_mac_epoch_ms(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_REALTIME, &ts) != 0) return 0;
    return (uint64_t)ts.tv_sec * 1000uLL + (uint64_t)(ts.tv_nsec / 1000000L);
}

int64_t hex_mac_local_tz_offset_secs(int64_t epoch_secs) {
    time_t t = (time_t)epoch_secs;
    struct tm local_tm;
    if (!localtime_r(&t, &local_tm)) return 0;
    return (int64_t)local_tm.tm_gmtoff;
}

void hex_mac_sleep_ms(uint64_t ms) {
    struct timespec ts = { .tv_sec = (time_t)(ms / 1000uLL), .tv_nsec = (long)((ms % 1000uLL) * 1000000uLL) };
    nanosleep(&ts, NULL);
}

static bool valid_abs_app_path(const uint8_t *path, uint64_t len, char out[PATH_MAX]) {
    if (!path || len < 6 || len >= PATH_MAX) return false;
    if (memchr(path, 0, (size_t)len) != NULL) return false;
    if (path[0] != '/') return false;
    if (memcmp(path + len - 4, ".app", 4) != 0) return false;
    memcpy(out, path, (size_t)len);
    out[len] = '\0';
    return true;
}

uint64_t hex_mac_bundle_replaceable(const uint8_t *path, uint64_t len) {
    char buf[PATH_MAX];
    if (!valid_abs_app_path(path, len, buf)) return 0u;
    struct stat st;
    if (lstat(buf, &st) != 0 || !S_ISDIR(st.st_mode)) return 0u;
    char parent[PATH_MAX];
    memcpy(parent, buf, (size_t)len + 1);
    char *slash = strrchr(parent, '/');
    if (!slash) return 0u;
    if (slash == parent) {
        parent[1] = '\0';
    } else {
        *slash = '\0';
    }
    if (access(buf, W_OK) != 0 || access(parent, W_OK) != 0) return 0u;
    struct statfs sfs;
    if (statfs(parent, &sfs) != 0 || (sfs.f_flags & MNT_RDONLY) != 0) return 0u;
    return 1u;
}

uint64_t hex_mac_relaunch_bundle(const uint8_t *path, uint64_t len) {
    char buf[PATH_MAX];
    if (!valid_abs_app_path(path, len, buf)) return 0u;
    char pid_env[48];
    int pn = snprintf(pid_env, sizeof(pid_env), "HEX_PID=%ld", (long)getpid());
    if (pn <= 0 || (size_t)pn >= sizeof(pid_env)) return 0u;
    char bundle_env[PATH_MAX + 16];
    int bn = snprintf(bundle_env, sizeof(bundle_env), "HEX_BUNDLE=%s", buf);
    if (bn <= 0 || (size_t)bn >= sizeof(bundle_env)) return 0u;

    char sh[] = "/bin/sh";
    char flag[] = "-c";
    char script[] = "n=0; while [ \"$n\" -lt 150 ] && kill -0 \"$HEX_PID\" 2>/dev/null; do sleep 0.2; n=$((n+1)); done; exec /usr/bin/open \"$HEX_BUNDLE\"";
    char *argv[] = { sh, flag, script, NULL };
    char path_env[] = "PATH=/usr/bin:/bin:/usr/sbin:/sbin";
    char *envp[] = { path_env, pid_env, bundle_env, NULL };

    posix_spawnattr_t attr;
    if (posix_spawnattr_init(&attr) != 0) return 0u;
    short flags = POSIX_SPAWN_SETSID;
#ifdef POSIX_SPAWN_CLOEXEC_DEFAULT
    flags |= POSIX_SPAWN_CLOEXEC_DEFAULT;
#endif
    (void)posix_spawnattr_setflags(&attr, flags);

    posix_spawn_file_actions_t fa;
    if (posix_spawn_file_actions_init(&fa) != 0) {
        posix_spawnattr_destroy(&attr);
        return 0u;
    }
    (void)posix_spawn_file_actions_addopen(&fa, 0, "/dev/null", O_RDONLY, 0);
    (void)posix_spawn_file_actions_addopen(&fa, 1, "/dev/null", O_WRONLY, 0);
    (void)posix_spawn_file_actions_addopen(&fa, 2, "/dev/null", O_WRONLY, 0);

    pid_t child = 0;
    int rc = posix_spawn(&child, sh, &fa, &attr, argv, envp);
    posix_spawn_file_actions_destroy(&fa);
    posix_spawnattr_destroy(&attr);
    return rc == 0 ? 1u : 0u;
}

// ---- POSIX file & randomness helpers ----

static char *c_path(const uint8_t *path, uint64_t len) {
    if (!path || !len || len > 4096 || memchr(path, 0, (size_t)len)) return NULL;
    char *p = malloc((size_t)len + 1); if (!p) return NULL; memcpy(p, path, (size_t)len); p[len] = '\0'; return p;
}

uint64_t hex_mac_file_stat_dev_ino(const uint8_t *path, uint64_t path_len, uint64_t *out_words, uint64_t cap) {
    if (!out_words || cap < 2) return 0;
    char *p = c_path(path, path_len); if (!p) return 0;
    struct stat st; int ok = lstat(p, &st) == 0; free(p);
    if (!ok) return 0;
    out_words[0] = (uint64_t)st.st_dev; out_words[1] = (uint64_t)st.st_ino; return 1;
}
uint64_t hex_mac_chmod_private(const uint8_t *path, uint64_t path_len, uint64_t is_dir) {
    char *p = c_path(path, path_len); if (!p) return 0;
    int fd = open(p, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
    free(p);
    if (fd < 0) return 0;
    struct stat st;
    int ok = 0;
    if (fstat(fd, &st) == 0 && (is_dir ? S_ISDIR(st.st_mode) : S_ISREG(st.st_mode))) {
        ok = (fchmod(fd, is_dir ? 0700 : 0600) == 0);
    }
    close(fd);
    return ok ? 1 : 0;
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
    char *p = c_path(path, path_len);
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

uint64_t hex_mac_hotkey_listen_access(void) {
    return CGPreflightListenEventAccess() ? 1u : 0u;
}

// Pure filter over CGGetEventTapList entries (also called by updater_host_tests.m).
// Returns 0 only when at least one enabled session hotkey tap owned by self_pid is
// visible and none includes both keyDown and keyUp in its effective event mask.
// Returns 1 when healthy, or conservatively when no matching tap is visible yet.
uint64_t hx_tap_list_has_key_events(const CGEventTapInformation *taps, uint32_t count, pid_t self_pid);
uint64_t hx_tap_list_has_key_events(const CGEventTapInformation *taps, uint32_t count, pid_t self_pid) {
    if (!taps || count == 0u) return 1u;
    const CGEventMask want = CGEventMaskBit(kCGEventKeyDown) | CGEventMaskBit(kCGEventKeyUp);
    const CGEventMask ident = CGEventMaskBit(kCGEventFlagsChanged) | CGEventMaskBit(kCGEventLeftMouseDown);
    bool saw_self = false;
    for (uint32_t i = 0u; i < count; i++) {
        if (taps[i].tappingProcess != self_pid) continue;
        if (taps[i].tapPoint != kCGSessionEventTap) continue;
        if (!taps[i].enabled) continue;
        if ((taps[i].eventsOfInterest & ident) == 0u) continue;
        saw_self = true;
        if ((taps[i].eventsOfInterest & want) == want) return 1u;
    }
    return saw_self ? 0u : 1u;
}

// Strictly non-prompting probe of whether our running hotkey CGEventTap actually
// receives keyDown and keyUp (macOS 27.3+ can strip them when Input Monitoring is
// denied even though Accessibility is granted and CGEventTapCreate succeeds).
uint64_t hex_mac_hotkey_has_key_events(uint64_t handle) {
    if (handle == 0u) return 0u;
    uint32_t count = 0u;
    if (CGGetEventTapList(0u, NULL, &count) != kCGErrorSuccess || count == 0u) return 1u;
    uint32_t cap = count > 1024u ? 1024u : count;
    if (cap <= 1016u) cap += 8u;
    CGEventTapInformation stack_buf[64];
    CGEventTapInformation *buf = stack_buf;
    if (cap > 64u) {
        buf = (CGEventTapInformation *)calloc(cap, sizeof(*buf));
        if (!buf) return 1u;
    }
    uint32_t got = 0u;
    CGError err = CGGetEventTapList(cap, buf, &got);
    uint64_t ok = 1u;
    if (err == kCGErrorSuccess) {
        if (got > cap) got = cap;
        ok = hx_tap_list_has_key_events(buf, got, getpid());
    }
    if (buf != stack_buf) free(buf);
    return ok;
}
uint64_t hex_mac_realpath(const uint8_t *path, uint64_t path_len, uint8_t *out, uint64_t out_cap) {
    if (!out || !out_cap) return 0;
    char *p = c_path(path, path_len); if (!p) return 0;
    char *resolved = realpath(p, NULL); free(p); if (!resolved) return 0;
    size_t len = strlen(resolved);
    if (len >= (size_t)out_cap) { free(resolved); return 0; }
    memcpy(out, resolved, len + 1); free(resolved); return (uint64_t)len;
}
uint64_t hex_mac_random_u64(void) { return ((uint64_t)arc4random() << 32) | (uint64_t)arc4random(); }
uint64_t hex_mac_write_file_atomic(const uint8_t *path, uint64_t path_len, const uint8_t *data, uint64_t data_len, uint64_t max_bytes, uint64_t follow_parent) {
    if ((data_len > 0 && !data) || data_len > max_bytes) return 0;
    char *p = c_path(path, path_len); if (!p) return 0;
    size_t plen = strlen(p);
    if (plen == 0 || p[plen - 1] == '/') { free(p); return 0; }
    char *sl = strrchr(p, '/');
    const char *dir = sl ? (sl == p ? "/" : p) : ".";
    const char *base = sl ? sl + 1 : p;
    if (!base[0] || !strcmp(base, ".") || !strcmp(base, "..")) { free(p); return 0; }
    if (sl && sl != p) *sl = '\0';
    int pflags = O_RDONLY | O_DIRECTORY | O_CLOEXEC | (follow_parent ? 0 : O_NOFOLLOW);
    int pfd = open(dir, pflags);
    if (pfd < 0) { free(p); return 0; }
    char tmp[64];
    int fd = -1;
    for (int attempt = 0; attempt < 8 && fd < 0; attempt++) {
        snprintf(tmp, sizeof(tmp), ".hx-%u-%016llx.tmp", (unsigned)getpid(), (unsigned long long)hex_mac_random_u64());
        fd = openat(pfd, tmp, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
        if (fd < 0 && errno != EEXIST) break;
    }
    if (fd < 0) { close(pfd); free(p); return 0; }
    int ok = 1;
    for (size_t off = 0; off < (size_t)data_len; ) {
        ssize_t n = write(fd, data + off, (size_t)data_len - off);
        if (n > 0) { off += (size_t)n; continue; }
        if (n < 0 && errno == EINTR) continue;
        ok = 0; break;
    }
    if (ok && fchmod(fd, 0600) != 0) ok = 0;
    if (ok) { while (fsync(fd) != 0) { if (errno == EINTR) continue; ok = 0; break; } }
    if (close(fd) != 0) ok = 0;
    struct stat dst;
    if (ok && fstatat(pfd, base, &dst, AT_SYMLINK_NOFOLLOW) == 0 && (S_ISLNK(dst.st_mode) || S_ISDIR(dst.st_mode))) ok = 0;
    if (ok && renameat(pfd, tmp, pfd, base) != 0) ok = 0;
    if (!ok) (void)unlinkat(pfd, tmp, 0);
    close(pfd); free(p);
    return ok ? 1 : 0;
}
uint64_t hex_mac_write_file_private(const uint8_t *path, uint64_t path_len, const uint8_t *data, uint64_t data_len) {
    return hex_mac_write_file_atomic(path, path_len, data, data_len, 16u * 1024u * 1024u, 0);
}

uint64_t hex_mac_show_error_dialog(const uint8_t *title, uint64_t title_len,
                                   const uint8_t *body, uint64_t body_len) {
    if (!title || !body || title_len == 0 || body_len == 0) return 0;
    if (title_len > 4096u || body_len > 4096u) return 0;
    if (memchr(title, 0, (size_t)title_len) || memchr(body, 0, (size_t)body_len)) return 0;
    const char *no_dlg = getenv("BLOOD_HEX_NO_DIALOG");
    if (no_dlg && strcmp(no_dlg, "1") == 0) return 0;
    CFStringRef cf_title = CFStringCreateWithBytes(kCFAllocatorDefault, title, (CFIndex)title_len,
                                                   kCFStringEncodingUTF8, false);
    if (!cf_title) return 0;
    CFStringRef cf_body = CFStringCreateWithBytes(kCFAllocatorDefault, body, (CFIndex)body_len,
                                                  kCFStringEncodingUTF8, false);
    if (!cf_body) {
        CFRelease(cf_title);
        return 0;
    }
    CFOptionFlags flags = 0;
    SInt32 err = CFUserNotificationDisplayAlert(
        0,
        kCFUserNotificationStopAlertLevel,
        NULL,
        NULL,
        NULL,
        cf_title,
        cf_body,
        CFSTR("OK"),
        NULL,
        NULL,
        &flags
    );
    CFRelease(cf_body);
    CFRelease(cf_title);
    return err == 0 ? 1u : 0u;
}

// Windows-only updater shims (macOS uses vendor/release directly).
uint64_t hex_mac_updater_fetch(const uint8_t *url, uint64_t url_len, const uint8_t *user_agent, uint64_t ua_len, const uint8_t *dst_path, uint64_t dst_len, uint64_t max_bytes, uint64_t timeout_s) {
    (void)url; (void)url_len; (void)user_agent; (void)ua_len; (void)dst_path; (void)dst_len; (void)max_bytes; (void)timeout_s;
    return 0u;
}
int64_t hex_mac_updater_stage(const uint8_t *zip_path, uint64_t zip_len, const uint8_t *install_dir, uint64_t dir_len, const uint8_t *sha256_hex, uint64_t sha_len, uint64_t expected_size, const uint8_t *expected_ver, uint64_t ver_len, uint8_t *out, uint64_t out_cap) {
    (void)zip_path; (void)zip_len; (void)install_dir; (void)dir_len; (void)sha256_hex; (void)sha_len; (void)expected_size; (void)expected_ver; (void)ver_len; (void)out; (void)out_cap;
    return -1;
}
int64_t hex_mac_updater_apply(const uint8_t *stage_dir, uint64_t stage_len, const uint8_t *install_dir, uint64_t dir_len, uint8_t *out, uint64_t out_cap) {
    (void)stage_dir; (void)stage_len; (void)install_dir; (void)dir_len; (void)out; (void)out_cap;
    return -1;
}
uint64_t hex_mac_updater_discard(const uint8_t *stage_dir, uint64_t stage_len) {
    (void)stage_dir; (void)stage_len;
    return 0u;
}
uint64_t hex_mac_updater_cleanup(const uint8_t *install_dir, uint64_t dir_len) {
    (void)install_dir; (void)dir_len;
    return 0u;
}
