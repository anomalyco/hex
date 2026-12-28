// Pure validation, path, chord-building, and atomic 0600 restore-token storage
// helpers for libs/hex_host/linux/portal_linux.c. Never logs token contents.
#include "linux_util.h"
#include "portal_linux.h"
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdatomic.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

static bool hx_portal_is_ident_char(unsigned char c) {
    return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
           (c >= '0' && c <= '9') || c == '_';
}

static bool hx_portal_is_ident(const char *s) {
    if (!s || !s[0]) return false;
    for (const char *p = s; *p; p++) {
        if (!hx_portal_is_ident_char((unsigned char)*p)) return false;
    }
    return true;
}

bool hx_portal_objpath_valid(const char *path) {
    if (!path || path[0] != '/') return false;
    size_t n = strlen(path);
    if (n < 2u || n >= HX_PORTAL_OBJPATH_CAP || path[n - 1u] == '/') return false;
    for (size_t i = 1u; i < n; i++) {
        unsigned char c = (unsigned char)path[i];
        if (c == '/') {
            if (path[i - 1u] == '/') return false;
        } else if (!hx_portal_is_ident_char(c)) {
            return false;
        }
    }
    return true;
}

bool hx_portal_sanitize_sender(const char *unique_name, char *out, size_t out_cap) {
    if (out && out_cap > 0) out[0] = '\0';
    if (!unique_name || !out || out_cap < 2u || unique_name[0] != ':') return false;
    const char *s = unique_name + 1;
    if (!s[0]) return false;
    size_t i = 0;
    bool saw_dot = false;
    bool seg_nonempty = false;
    for (; s[i] != '\0'; i++) {
        if (i + 1u >= out_cap) { out[0] = '\0'; return false; }
        unsigned char c = (unsigned char)s[i];
        if (c == '.') {
            if (!seg_nonempty) { out[0] = '\0'; return false; }
            out[i] = '_';
            saw_dot = true;
            seg_nonempty = false;
        } else if (hx_portal_is_ident_char(c)) {
            out[i] = (char)c;
            seg_nonempty = true;
        } else {
            out[0] = '\0';
            return false;
        }
    }
    if (!saw_dot || !seg_nonempty) { out[0] = '\0'; return false; }
    out[i] = '\0';
    return true;
}

bool hx_portal_request_path(const char *sender, const char *token, char *out, size_t out_cap) {
    if (out && out_cap > 0) out[0] = '\0';
    if (!out || out_cap == 0 || !hx_portal_is_ident(sender) || !hx_portal_is_ident(token)) {
        return false;
    }
    int n = snprintf(out, out_cap, "%s/request/%s/%s", HX_PORTAL_OBJ_PATH, sender, token);
    if (n < 0 || (size_t)n >= out_cap) {
        out[0] = '\0';
        return false;
    }
    return true;
}

bool hx_portal_token_valid(const char *token, size_t len) {
    if (!token || len == 0 || len > HX_PORTAL_TOKEN_MAX) return false;
    for (size_t i = 0; i < len; i++) {
        unsigned char c = (unsigned char)token[i];
        if (c < 0x21u || c > 0x7eu) return false;
    }
    return true;
}

bool hx_portal_keep_session_open(const char *xdg_desktop, const char *kde_full) {
    return hx_linux_is_kde_desktop(xdg_desktop, kde_full);
}

bool hx_portal_use_keycode(bool is_kde, uint64_t evdev_code, uint64_t keysym) {
    if (is_kde && evdev_code != 0) return true;
    if (keysym != 0) return false;
    return evdev_code != 0;
}

uint64_t hx_portal_probe_ttl_ns(bool got_prop, const char *dbus_err_name) {
    if (got_prop) return HX_PORTAL_PROBE_TTL_NS;
    if (dbus_err_name &&
        (strcmp(dbus_err_name, "org.freedesktop.DBus.Error.ServiceUnknown") == 0 ||
         strcmp(dbus_err_name, "org.freedesktop.DBus.Error.UnknownInterface") == 0 ||
         strcmp(dbus_err_name, "org.freedesktop.DBus.Error.UnknownProperty") == 0 ||
         strcmp(dbus_err_name, "org.freedesktop.DBus.Error.UnknownObject") == 0)) {
        return HX_PORTAL_PROBE_TTL_NS;
    }
    return HX_PORTAL_PROBE_RETRY_NS;
}

size_t hx_portal_build_chord(bool ctrl, bool shift, bool use_keycode,
                             uint32_t evdev_code, uint32_t keysym,
                             HxPortalKeyEvent out[HX_PORTAL_MAX_KEY_EVENTS]) {
    uint32_t raw = use_keycode ? evdev_code : keysym;
    if (!out || raw == 0 || raw > (uint32_t)INT32_MAX) return 0;
    int32_t ck = use_keycode ? HX_PORTAL_EVDEV_LEFTCTRL : HX_PORTAL_XK_CONTROL_L;
    int32_t sk = use_keycode ? HX_PORTAL_EVDEV_LEFTSHIFT : HX_PORTAL_XK_SHIFT_L;
    int32_t mk = (int32_t)raw;
    size_t n = 0;
    if (ctrl)  out[n++] = (HxPortalKeyEvent){ ck, HX_PORTAL_KEY_PRESSED, false };
    if (shift) out[n++] = (HxPortalKeyEvent){ sk, HX_PORTAL_KEY_PRESSED, false };
    out[n++] = (HxPortalKeyEvent){ mk, HX_PORTAL_KEY_PRESSED, true };
    out[n++] = (HxPortalKeyEvent){ mk, HX_PORTAL_KEY_RELEASED, true };
    if (shift) out[n++] = (HxPortalKeyEvent){ sk, HX_PORTAL_KEY_RELEASED, false };
    if (ctrl)  out[n++] = (HxPortalKeyEvent){ ck, HX_PORTAL_KEY_RELEASED, false };
    return n;
}

uint64_t hx_portal_run_keys(const HxPortalKeyEvent *events, size_t count,
                            HxPortalNotifyFn notify, void *ud) {
    if (!events || count == 0 || !notify) return HX_PORTAL_CHORD_NOT_SENT;
    int32_t pressed[HX_PORTAL_MAX_KEY_EVENTS];
    size_t npressed = 0;
    bool main_accepted = false;
    for (size_t i = 0; i < count; i++) {
        int32_t key = events[i].key;
        uint32_t st = events[i].state;
        // Record before calling: a timed-out press may still have reached the compositor.
        if (st == HX_PORTAL_KEY_PRESSED && npressed < HX_PORTAL_MAX_KEY_EVENTS) {
            pressed[npressed++] = key;
        }
        if (!notify(ud, key, st, false)) {
            for (size_t j = npressed; j > 0; j--) {
                (void)notify(ud, pressed[j - 1u], HX_PORTAL_KEY_RELEASED, true);
            }
            return main_accepted ? HX_PORTAL_CHORD_AMBIGUOUS : HX_PORTAL_CHORD_NOT_SENT;
        }
        if (events[i].is_main && st == HX_PORTAL_KEY_PRESSED) {
            main_accepted = true;
        }
        if (st == HX_PORTAL_KEY_RELEASED) {
            for (size_t j = npressed; j > 0; j--) {
                if (pressed[j - 1u] == key) {
                    memmove(&pressed[j - 1u], &pressed[j], (npressed - j) * sizeof(pressed[0]));
                    npressed--;
                    break;
                }
            }
        }
    }
    return HX_PORTAL_CHORD_SENT;
}

// ---- Restore token path & atomic 0600 storage ----

static bool hx_portal_join_token_path(const char *dir, const char *suffix,
                                      char *out, size_t out_cap) {
    if (!dir || dir[0] != '/' || !out || out_cap == 0) return false;
    size_t dlen = strlen(dir);
    if (dlen > (size_t)INT_MAX) return false;
    while (dlen > 1u && dir[dlen - 1u] == '/') dlen--;
    const char *sep = (dlen == 1u) ? "" : "/";
    int n = snprintf(out, out_cap, "%.*s%s%s", (int)dlen, dir, sep, suffix);
    if (n < 0 || (size_t)n >= out_cap) {
        out[0] = '\0';
        return false;
    }
    return true;
}

bool hx_portal_has_session_bus(const char *addr, const char *xdg_runtime_dir) {
    if (addr && addr[0] != '\0') return true;
    char path[PATH_MAX];
    if (!hx_portal_join_token_path(xdg_runtime_dir, "bus", path, sizeof(path))) return false;
    struct stat st;
    return stat(path, &st) == 0 && S_ISSOCK(st.st_mode);
}

bool hx_portal_token_path_from_env(const char *bh_home, const char *xdg_state,
                                   const char *home, char *out, size_t out_cap) {
    if (out && out_cap > 0) out[0] = '\0';
    if (bh_home && bh_home[0] == '/') {
        return hx_portal_join_token_path(bh_home, "remote-desktop-token", out, out_cap);
    }
    if (xdg_state && xdg_state[0] == '/') {
        return hx_portal_join_token_path(xdg_state, "blood-hex/remote-desktop-token", out, out_cap);
    }
    if (home && home[0] == '/') {
        return hx_portal_join_token_path(home, ".local/state/blood-hex/remote-desktop-token",
                                         out, out_cap);
    }
    return false;
}

static bool hx_portal_split_path(const char *path, char *dir, size_t dir_cap,
                                 const char **base_out) {
    if (!path || path[0] != '/') return false;
    const char *slash = strrchr(path, '/');
    if (!slash) return false;
    const char *base = slash + 1;
    size_t blen = strlen(base);
    if (blen == 0 || blen > 128u || strcmp(base, ".") == 0 || strcmp(base, "..") == 0) {
        return false;
    }
    size_t dlen = (size_t)(slash - path);
    if (dlen == 0) dlen = 1u;
    if (dlen >= dir_cap) return false;
    memcpy(dir, path, dlen);
    dir[dlen] = '\0';
    *base_out = base;
    return true;
}

static bool hx_portal_mkdir_p(const char *dir) {
    char tmp[PATH_MAX];
    size_t n = strlen(dir);
    if (n == 0 || n >= sizeof(tmp) || dir[0] != '/') return false;
    if (n == 1u) return true;
    memcpy(tmp, dir, n + 1u);
    for (size_t i = 1u; i <= n; i++) {
        if (tmp[i] == '/' || tmp[i] == '\0') {
            char saved = tmp[i];
            tmp[i] = '\0';
            if (mkdir(tmp, 0700) != 0 && errno != EEXIST) {
                int e = errno;
                struct stat st;
                if (stat(tmp, &st) != 0 || !S_ISDIR(st.st_mode)) { errno = e; return false; }
            }
            tmp[i] = saved;
        }
    }
    return true;
}

static atomic_uint g_tmp_seq = 0;

bool hx_portal_token_save(const char *path, const char *token) {
    if (!token) { errno = EINVAL; return false; }
    size_t tlen = strlen(token);
    if (!hx_portal_token_valid(token, tlen)) { errno = EINVAL; return false; }
    char dir[PATH_MAX];
    const char *base = NULL;
    if (!hx_portal_split_path(path, dir, sizeof(dir), &base)) { errno = EINVAL; return false; }
    if (!hx_portal_mkdir_p(dir)) return false;

    int dirfd = open(dir, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (dirfd < 0) return false;

    struct stat st;
    if (fstatat(dirfd, base, &st, AT_SYMLINK_NOFOLLOW) == 0 && !S_ISREG(st.st_mode)) {
        close(dirfd);
        errno = EEXIST;
        return false;
    }

    char tmp_name[256];
    int fd = -1;
    int saved_err = EEXIST;
    for (unsigned attempt = 0; attempt < 8u && fd < 0; attempt++) {
        unsigned seq = atomic_fetch_add_explicit(&g_tmp_seq, 1u, memory_order_relaxed) + 1u;
        int n = snprintf(tmp_name, sizeof(tmp_name), ".%s.tmp.%ld.%u", base, (long)getpid(), seq);
        if (n < 0 || (size_t)n >= sizeof(tmp_name)) { saved_err = ENAMETOOLONG; break; }
        fd = openat(dirfd, tmp_name, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
        if (fd < 0) {
            saved_err = errno;
            if (errno != EEXIST) break;
        }
    }
    if (fd < 0) { close(dirfd); errno = saved_err; return false; }

    saved_err = 0;
    bool ok = (fchmod(fd, 0600) == 0);
    if (!ok) saved_err = errno;
    size_t off = 0;
    while (ok && off < tlen) {
        ssize_t w = write(fd, token + off, tlen - off);
        if (w < 0) {
            if (errno == EINTR) continue;
            saved_err = errno;
            ok = false;
        } else {
            off += (size_t)w;
        }
    }
    if (ok && fsync(fd) != 0) { saved_err = errno; ok = false; }
    if (close(fd) != 0 && ok) { saved_err = errno; ok = false; }
    if (ok && fstatat(dirfd, base, &st, AT_SYMLINK_NOFOLLOW) == 0 && !S_ISREG(st.st_mode)) {
        saved_err = EEXIST;
        ok = false;
    }
    if (ok && renameat(dirfd, tmp_name, dirfd, base) != 0) { saved_err = errno; ok = false; }
    if (!ok) (void)unlinkat(dirfd, tmp_name, 0);
    close(dirfd);
    if (!ok) errno = saved_err;
    return ok;
}

bool hx_portal_token_load(const char *path, char *out, size_t out_cap) {
    if (!out || out_cap < 2u) return false;
    out[0] = '\0';
    char dir[PATH_MAX];
    const char *base = NULL;
    if (!hx_portal_split_path(path, dir, sizeof(dir), &base)) return false;

    int dirfd = open(dir, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (dirfd < 0) return false;
    int fd = openat(dirfd, base, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC);
    close(dirfd);
    if (fd < 0) return false;

    struct stat st;
    if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_uid != geteuid() ||
        (st.st_mode & 0077) != 0 || st.st_size <= 0 ||
        (uint64_t)st.st_size > HX_PORTAL_TOKEN_FILE_MAX) {
        close(fd);
        return false;
    }

    char buf[HX_PORTAL_TOKEN_FILE_MAX + 1u];
    size_t total = 0;
    while (total < sizeof(buf)) {
        ssize_t r = read(fd, buf + total, sizeof(buf) - total);
        if (r < 0) {
            if (errno == EINTR) continue;
            total = 0;
            break;
        }
        if (r == 0) break;
        total += (size_t)r;
    }
    close(fd);

    bool ok = false;
    if (total > 0 && total <= HX_PORTAL_TOKEN_FILE_MAX) {
        while (total > 0 && (buf[total - 1u] == '\n' || buf[total - 1u] == '\r')) total--;
        if (hx_portal_token_valid(buf, total) && total < out_cap) {
            memcpy(out, buf, total);
            out[total] = '\0';
            ok = true;
        }
    }
    explicit_bzero(buf, sizeof(buf));
    return ok;
}

bool hx_portal_token_clear(const char *path) {
    char dir[PATH_MAX];
    const char *base = NULL;
    if (!hx_portal_split_path(path, dir, sizeof(dir), &base)) return false;
    int dirfd = open(dir, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (dirfd < 0) return false;
    struct stat st;
    bool ok = (fstatat(dirfd, base, &st, AT_SYMLINK_NOFOLLOW) == 0 &&
               S_ISREG(st.st_mode) && unlinkat(dirfd, base, 0) == 0);
    close(dirfd);
    return ok;
}
