// Linux in-app updater C11 host shims (for user-writable tarball prefix installs):
// - HTTPS-only bounded /usr/bin/curl download (hex_mac_updater_fetch)
// - Prefix replaceability check (hex_mac_linux_dir_replaceable; rejects dpkg /opt/blood-hex)
// - Same-filesystem staging, SHA-256 + tar listing audit, extraction,
//   lstat no-symlink + ELF64/arch + VERSION audit (hex_mac_updater_stage)
// - Atomic-with-rollback rename-aside swap (hex_mac_updater_apply)
// - Safe discard/cleanup of .hex-stage-* and .hex-old-* dirs (hex_mac_updater_{discard,cleanup})
// - Detached relaunch waiting for the exiting PID (hex_mac_linux_relaunch_dir)

#include "linux_util.h"
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/random.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

#define HX_LUPD_MAX_ARCHIVE  (200uLL * 1024uLL * 1024uLL)
#define HX_LUPD_MAX_EXPANDED (512uLL * 1024uLL * 1024uLL)
#define HX_LUPD_MAX_ENTRIES  4096u
#define HX_LUPD_MAX_DEPTH    32u
#define HX_LUPD_MAX_PATH     4096u
#define HX_LUPD_STAGE_PFX    ".hex-stage-"
#define HX_LUPD_OLD_PFX      ".hex-old-"

#if defined(__aarch64__)
#define HX_LUPD_TOP_DIR  "Hex-linux-arm64"
#define HX_LUPD_ELF_MACH 0x00B7u
#else
#define HX_LUPD_TOP_DIR  "Hex-linux-x64"
#define HX_LUPD_ELF_MACH 0x003Eu
#endif

static const char *const kManagedRel[4] = {
    "bin/blood-hex", "lib/libhex_dsp.so", "lib/libwgpu_native.so", "share/blood-hex"
};
static const char *const kManagedBak[4] = {
    "blood-hex", "libhex_dsp.so", "libwgpu_native.so", "share-blood-hex"
};

static int64_t l_write_err(const char *msg, uint8_t *out, uint64_t cap) {
    if (!msg || !msg[0]) msg = "Update failed";
    if (!out || cap == 0) return -1;
    uint64_t n = hx_write_utf8(msg, out, cap);
    return n > 0 ? -(int64_t)n : -1;
}

static bool l_rand_hex16(char out[17]) {
    uint8_t raw[8] = { 0 };
    ssize_t r = getrandom(raw, sizeof(raw), 0);
    if (r != (ssize_t)sizeof(raw)) return false;
    static const char kHex[] = "0123456789abcdef";
    for (size_t i = 0; i < 8u; i++) {
        out[i * 2u] = kHex[(raw[i] >> 4) & 0xFu];
        out[i * 2u + 1u] = kHex[raw[i] & 0xFu];
    }
    out[16] = '\0';
    return true;
}

static bool l_join(const char *dir, const char *rel, char *out, size_t cap) {
    size_t dl = strlen(dir);
    while (dl > 1u && dir[dl - 1u] == '/') dl--;
    int n = snprintf(out, cap, "%.*s/%s", (int)dl, dir, rel);
    return n > 0 && (size_t)n < cap;
}

static const char *l_pick_tool(const char *a, const char *b) {
    if (access(a, X_OK) == 0) return a;
    if (b && access(b, X_OK) == 0) return b;
    return NULL;
}

// Strict subprocess capture: requires absolute argv[0], EOF before deadline without
// overflowing out_cap - 1, and WIFEXITED(st) && WEXITSTATUS(st) == 0.
static ssize_t l_spawn_capture_strict(char *const argv[], char *out, size_t out_cap, int timeout_ms) {
    if (!argv || !argv[0] || argv[0][0] != '/' || !out || out_cap < 2u) return -1;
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
    char env_path[] = "PATH=/usr/bin:/bin:/usr/sbin:/sbin";
    char env_lc[] = "LC_ALL=C";
    char *clean_env[] = { env_path, env_lc, NULL };
    pid_t pid = -1;
    int rc = posix_spawn(&pid, argv[0], &fa, NULL, argv, clean_env);
    posix_spawn_file_actions_destroy(&fa);
    close(pfd[1]);
    if (rc != 0 || pid <= 0) { close(pfd[0]); return -1; }

    int fl = fcntl(pfd[0], F_GETFL, 0);
    if (fl >= 0) (void)fcntl(pfd[0], F_SETFL, fl | O_NONBLOCK);
    size_t got = 0;
    bool saw_eof = false;
    uint64_t deadline = hex_mac_now_ns() + (uint64_t)(timeout_ms > 0 ? timeout_ms : 3000) * 1000000uLL;
    while (got + 1u < out_cap) {
        uint64_t now = hex_mac_now_ns();
        if (now >= deadline) break;
        int rem = (int)((deadline - now) / 1000000uLL);
        if (rem < 1) rem = 1;
        struct pollfd pf = { .fd = pfd[0], .events = POLLIN };
        int pr = poll(&pf, 1, rem);
        if (pr < 0) { if (errno == EINTR) continue; break; }
        if (pr == 0) break;
        ssize_t n = read(pfd[0], out + got, out_cap - 1u - got);
        if (n > 0) { got += (size_t)n; continue; }
        if (n == 0) { saw_eof = true; break; }
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) continue;
        break;
    }
    close(pfd[0]);
    out[got] = '\0';

    int st = 0;
    bool exited_ok = false;
    for (;;) {
        pid_t w = waitpid(pid, &st, WNOHANG);
        if (w == pid) { exited_ok = WIFEXITED(st) && WEXITSTATUS(st) == 0; break; }
        if (w < 0) { if (errno == EINTR) continue; break; }
        if (!saw_eof || hex_mac_now_ns() >= deadline) {
            (void)kill(pid, SIGKILL);
            while (waitpid(pid, &st, 0) < 0 && errno == EINTR) {}
            break;
        }
        usleep(5000);
    }
    return (saw_eof && exited_ok) ? (ssize_t)got : -1;
}

static bool l_valid_abs_dir(const char *p) {
    if (!p || p[0] != '/') return false;
    size_t len = strlen(p);
    if (len < 2u || len >= HX_LUPD_MAX_PATH) return false;
    bool has_seg = false;
    size_t seg = 1u;
    for (size_t i = 1u; i <= len; i++) {
        unsigned char c = (unsigned char)p[i];
        if (i < len && (c < 0x20u || c == 0x7Fu)) return false;
        if (c == '/' || c == '\0') {
            size_t sl = i - seg;
            if (sl > 0) {
                has_seg = true;
                if ((sl == 2u && memcmp(p + seg, "..", 2u) == 0) ||
                    (sl == 6u && memcmp(p + seg, ".build", 6u) == 0)) {
                    return false;
                }
            }
            seg = i + 1u;
        }
    }
    return has_seg;
}

static bool l_is_system_prefix(const char *p) {
    static const char *const kSys[] = {
        "/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/var",
        "/sys", "/proc", "/dev", "/boot", "/nix", "/snap"
    };
    for (size_t i = 0; i < sizeof(kSys) / sizeof(kSys[0]); i++) {
        size_t sl = strlen(kSys[i]);
        if (strncmp(p, kSys[i], sl) == 0 && (p[sl] == '\0' || p[sl] == '/')) return true;
    }
    // Never overwrite a dpkg-managed /opt/blood-hex install in place (even as root).
    if (strcmp(p, "/opt/blood-hex") == 0 || strcmp(p, "/opt/blood-hex/") == 0) {
        struct stat st;
        if (lstat("/var/lib/dpkg/info/blood-hex.list", &st) == 0) return true;
    }
    return false;
}

static bool l_dir_replaceable(const char *prefix) {
    if (!l_valid_abs_dir(prefix) || l_is_system_prefix(prefix)) return false;
    struct stat sp, sb, se, ss, ssb, sv, sl;
    char bin[HX_LUPD_MAX_PATH], exe[HX_LUPD_MAX_PATH], shr[HX_LUPD_MAX_PATH];
    char sbh[HX_LUPD_MAX_PATH], ver[HX_LUPD_MAX_PATH], lib[HX_LUPD_MAX_PATH];
    if (!l_join(prefix, "bin", bin, sizeof(bin)) ||
        !l_join(prefix, "bin/blood-hex", exe, sizeof(exe)) ||
        !l_join(prefix, "share", shr, sizeof(shr)) ||
        !l_join(prefix, "share/blood-hex", sbh, sizeof(sbh)) ||
        !l_join(prefix, "share/blood-hex/VERSION", ver, sizeof(ver)) ||
        !l_join(prefix, "lib", lib, sizeof(lib))) {
        return false;
    }
    if (lstat(prefix, &sp) != 0 || !S_ISDIR(sp.st_mode)) return false;
    if (lstat(bin, &sb) != 0 || !S_ISDIR(sb.st_mode) || sb.st_dev != sp.st_dev) return false;
    if (lstat(exe, &se) != 0 || !S_ISREG(se.st_mode)) return false;
    if (lstat(shr, &ss) != 0 || !S_ISDIR(ss.st_mode) || ss.st_dev != sp.st_dev) return false;
    if (lstat(sbh, &ssb) != 0 || !S_ISDIR(ssb.st_mode) || ssb.st_dev != sp.st_dev) return false;
    if (lstat(ver, &sv) != 0 || !S_ISREG(sv.st_mode)) return false;
    if (access(prefix, W_OK | X_OK) != 0 || access(bin, W_OK | X_OK) != 0 ||
        access(shr, W_OK | X_OK) != 0) {
        return false;
    }
    if (lstat(lib, &sl) == 0) {
        if (!S_ISDIR(sl.st_mode) || sl.st_dev != sp.st_dev || access(lib, W_OK | X_OK) != 0) {
            return false;
        }
    }
    struct statvfs vfs;
    if (statvfs(prefix, &vfs) != 0 || (vfs.f_flag & ST_RDONLY) != 0) return false;
    return true;
}

uint64_t hex_mac_linux_dir_replaceable(const uint8_t *path, uint64_t len) {
    char buf[HX_LUPD_MAX_PATH];
    if (!hx_copy_cstr(path, len, buf, sizeof(buf))) return 0u;
    return l_dir_replaceable(buf) ? 1u : 0u;
}

static bool l_remove_tree_nofollow(const char *path, uint32_t depth) {
    if (!path || depth > HX_LUPD_MAX_DEPTH + 4u) return false;
    struct stat st;
    if (lstat(path, &st) != 0) return errno == ENOENT;
    if (!S_ISDIR(st.st_mode)) return unlink(path) == 0;
    DIR *d = opendir(path);
    if (!d) return false;
    bool ok = true;
    struct dirent *ent;
    while ((ent = readdir(d)) != NULL) {
        if (strcmp(ent->d_name, ".") == 0 || strcmp(ent->d_name, "..") == 0) continue;
        char child[HX_LUPD_MAX_PATH];
        if (!l_join(path, ent->d_name, child, sizeof(child)) ||
            !l_remove_tree_nofollow(child, depth + 1u)) {
            ok = false;
        }
    }
    closedir(d);
    if (rmdir(path) != 0) ok = false;
    return ok;
}

static const char *l_leaf(const char *p) {
    const char *s = strrchr(p, '/');
    return s ? s + 1 : p;
}

static bool l_valid_https_url(const char *u) {
    if (strncmp(u, "https://", 8u) != 0) return false;
    const char *p = u + 8;
    const char *slash = strchr(p, '/');
    size_t hlen = slash ? (size_t)(slash - p) : strlen(p);
    if (hlen == 0 || !slash) return false;
    for (size_t i = 0; i < hlen; i++) {
        if (p[i] == '@' || (unsigned char)p[i] <= 0x20u) return false;
    }
    for (const char *q = u; *q; q++) {
        if ((unsigned char)*q <= 0x20u || (unsigned char)*q == 0x7Fu) return false;
    }
    return true;
}

uint64_t hex_mac_updater_fetch(
    const uint8_t *url, uint64_t url_len,
    const uint8_t *user_agent, uint64_t ua_len,
    const uint8_t *dst_path, uint64_t dst_len,
    uint64_t max_bytes, uint64_t timeout_s
) {
    char u[2048], ua[128], dst[HX_LUPD_MAX_PATH];
    if (!hx_copy_cstr(url, url_len, u, sizeof(u)) ||
        !hx_copy_cstr(user_agent, ua_len, ua, sizeof(ua)) ||
        !hx_copy_cstr(dst_path, dst_len, dst, sizeof(dst))) {
        return 0u;
    }
    if (max_bytes == 0 || max_bytes > HX_LUPD_MAX_ARCHIVE || !l_valid_https_url(u)) return 0u;
    if (timeout_s == 0 || timeout_s > 600u) timeout_s = 60u;
    const char *curl = l_pick_tool("/usr/bin/curl", "/bin/curl");
    if (!curl) return 0u;

    int fd = open(dst, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0600);
    if (fd < 0) return 0u;
    close(fd);

    char tmo[32], maxs[32];
    snprintf(tmo, sizeof(tmo), "%llu", (unsigned long long)timeout_s);
    snprintf(maxs, sizeof(maxs), "%llu", (unsigned long long)max_bytes);
    char *argv[] = {
        (char *)curl, "--disable", "--silent", "--show-error", "--fail",
        "--location", "--max-redirs", "5", "--proto", "=https", "--proto-redir", "=https",
        "--user-agent", ua, "--max-time", tmo, "--max-filesize", maxs,
        "--output", dst, "--write-out", "%{http_code}", "--", u, NULL
    };
    char code[32] = { 0 };
    ssize_t cn = l_spawn_capture_strict(argv, code, sizeof(code), (int)((timeout_s + 5u) * 1000u));
    struct stat st;
    if (cn == 3 && memcmp(code, "200", 3u) == 0 &&
        lstat(dst, &st) == 0 && S_ISREG(st.st_mode) &&
        st.st_size > 0 && (uint64_t)st.st_size <= max_bytes) {
        return 1u;
    }
    (void)unlink(dst);
    return 0u;
}

static bool l_verify_sha256(const char *path, const char *want_hex, uint64_t expected_size, const char **err) {
    if (expected_size < 22u || expected_size > HX_LUPD_MAX_ARCHIVE) {
        *err = "Invalid expected archive size";
        return false;
    }
    for (size_t i = 0; i < 64u; i++) {
        char c = want_hex[i];
        if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'))) {
            *err = "Invalid expected SHA-256";
            return false;
        }
    }
    struct stat st;
    if (lstat(path, &st) != 0 || !S_ISREG(st.st_mode)) {
        *err = "Could not open downloaded update";
        return false;
    }
    if ((uint64_t)st.st_size != expected_size) {
        *err = "Downloaded update size mismatch";
        return false;
    }
    const char *sha = l_pick_tool("/usr/bin/sha256sum", "/bin/sha256sum");
    if (!sha) { *err = "sha256sum not found"; return false; }
    char *argv[] = { (char *)sha, "-b", "--", (char *)path, NULL };
    char out[HX_LUPD_MAX_PATH + 128];
    ssize_t n = l_spawn_capture_strict(argv, out, sizeof(out), 30000);
    if (n < 64) { *err = "SHA-256 computation failed"; return false; }
    uint8_t diff = 0;
    for (size_t i = 0; i < 64u; i++) diff |= (uint8_t)((uint8_t)out[i] ^ (uint8_t)want_hex[i]);
    if (diff != 0) { *err = "Update SHA-256 mismatch"; return false; }
    return true;
}

// Pre-extract audit via `tar --numeric-owner -tvzf` (LC_ALL=C): rejects symlinks, hardlinks,
// FIFOs/devices, unsafe paths, and gzip bombs (> 512 MiB total) before writing files to disk.
static bool l_audit_tar_listing(const char *tar_bin, const char *tar_path, const char **err) {
    size_t cap = 1024u * 1024u;
    char *buf = (char *)malloc(cap);
    if (!buf) { *err = "Out of memory"; return false; }
    char *argv[] = { (char *)tar_bin, "--numeric-owner", "--quoting-style=literal", "-tvzf", (char *)tar_path, NULL };
    ssize_t n = l_spawn_capture_strict(argv, buf, cap, 30000);
    if (n <= 0) {
        free(buf);
        *err = "Could not list update archive";
        return false;
    }
    const size_t tlen = strlen(HX_LUPD_TOP_DIR);
    uint32_t count = 0;
    uint64_t total = 0;
    char *line = buf;
    while (*line) {
        char *nl = strchr(line, '\n');
        if (nl) *nl = '\0';
        if (*line != '\0') {
            if (++count > HX_LUPD_MAX_ENTRIES) {
                free(buf); *err = "Update archive has too many entries"; return false;
            }
            if (line[0] != '-' && line[0] != 'd') {
                free(buf); *err = "Disallowed symlink or special file"; return false;
            }
            // GNU tar -tv format: <mode> <uid/gid> <size> <YYYY-MM-DD> <HH:MM> <name>
            char *p = line;
            for (int f = 0; f < 2; f++) {
                while (*p && *p != ' ') p++;
                while (*p == ' ') p++;
            }
            errno = 0;
            char *endp = NULL;
            unsigned long long sz = strtoull(p, &endp, 10);
            if (endp == p || errno != 0 || *endp != ' ' ||
                (uint64_t)sz > HX_LUPD_MAX_EXPANDED - total) {
                free(buf); *err = "Update archive expands too large"; return false;
            }
            total += (uint64_t)sz;
            p = endp;
            for (int f = 0; f < 2; f++) {
                while (*p == ' ') p++;
                while (*p && *p != ' ') p++;
            }
            while (*p == ' ') p++;
            size_t ll = strlen(p);
            if (ll == 0 || ll > 512u || strncmp(p, HX_LUPD_TOP_DIR, tlen) != 0 ||
                (p[tlen] != '\0' && p[tlen] != '/')) {
                free(buf); *err = "Unexpected update archive layout"; return false;
            }
            if (strstr(p, "/../") || (ll >= 3u && strcmp(p + ll - 3u, "/..") == 0) ||
                strchr(p, '\\') != NULL) {
                free(buf); *err = "Unsafe path in update archive"; return false;
            }
            for (size_t i = 0; i < ll; i++) {
                unsigned char c = (unsigned char)p[i];
                if (c < 0x20u || c == 0x7Fu) {
                    free(buf); *err = "Unsafe path in update archive"; return false;
                }
            }
        }
        if (!nl) break;
        line = nl + 1;
    }
    free(buf);
    if (count == 0) { *err = "Empty update archive"; return false; }
    return true;
}

static int l_check_elf(const char *path) {
    int fd = open(path, O_RDONLY | O_NOFOLLOW);
    if (fd < 0) return -1;
    uint8_t h[20] = { 0 };
    ssize_t r = read(fd, h, sizeof(h));
    close(fd);
    if (r < 4 || h[0] != 0x7Fu || h[1] != 'E' || h[2] != 'L' || h[3] != 'F') return 0;
    if (r < 20 || h[4] != 2u || h[5] != 1u) return -1; // ELF64 little-endian
    uint16_t mach = (uint16_t)h[18] | ((uint16_t)h[19] << 8);
    return mach == HX_LUPD_ELF_MACH ? 1 : -1;
}

static bool l_walk_share(const char *dir, uint32_t depth, uint64_t *total, const char **err) {
    if (depth > HX_LUPD_MAX_DEPTH) { *err = "Update directory too deep"; return false; }
    (void)chmod(dir, 0755);
    DIR *d = opendir(dir);
    if (!d) { *err = "Could not scan staged update"; return false; }
    bool ok = true;
    struct dirent *ent;
    while ((ent = readdir(d)) != NULL) {
        if (strcmp(ent->d_name, ".") == 0 || strcmp(ent->d_name, "..") == 0) continue;
        char full[HX_LUPD_MAX_PATH];
        struct stat st;
        if (!l_join(dir, ent->d_name, full, sizeof(full)) || lstat(full, &st) != 0) {
            *err = "Could not stat staged file"; ok = false; break;
        }
        if (S_ISDIR(st.st_mode)) {
            if (!l_walk_share(full, depth + 1u, total, err)) { ok = false; break; }
        } else if (S_ISREG(st.st_mode) && st.st_nlink == 1) {
            if ((uint64_t)st.st_size > HX_LUPD_MAX_EXPANDED - *total) {
                *err = "Staged update exceeds size limit"; ok = false; break;
            }
            *total += (uint64_t)st.st_size;
            if (l_check_elf(full) != 0) {
                *err = "Disallowed binary in resources"; ok = false; break;
            }
            (void)chmod(full, 0644);
        } else {
            *err = "Disallowed symlink or special file"; ok = false; break;
        }
    }
    closedir(d);
    return ok;
}

static bool l_check_only_names(const char *dir, const char *const *allowed, size_t n, bool want_dir, const char **err) {
    DIR *d = opendir(dir);
    if (!d) { *err = "Missing staged directory"; return false; }
    bool ok = true;
    struct dirent *ent;
    while ((ent = readdir(d)) != NULL) {
        if (strcmp(ent->d_name, ".") == 0 || strcmp(ent->d_name, "..") == 0) continue;
        bool hit = false;
        for (size_t i = 0; i < n; i++) {
            if (strcmp(ent->d_name, allowed[i]) == 0) { hit = true; break; }
        }
        char full[HX_LUPD_MAX_PATH];
        struct stat st;
        if (!hit || !l_join(dir, ent->d_name, full, sizeof(full)) || lstat(full, &st) != 0 ||
            (want_dir ? !S_ISDIR(st.st_mode) : !S_ISREG(st.st_mode))) {
            *err = "Unexpected entry in update archive"; ok = false; break;
        }
    }
    closedir(d);
    return ok;
}

static bool l_verify_staged(const char *stage, const char *expected_ver, const char **err) {
    static const char *const kTop[1] = { HX_LUPD_TOP_DIR };
    static const char *const kPkg[3] = { "bin", "lib", "share" };
    static const char *const kBin[1] = { "blood-hex" };
    static const char *const kLib[2] = { "libhex_dsp.so", "libwgpu_native.so" };
    static const char *const kShr[1] = { "blood-hex" };
    if (!l_check_only_names(stage, kTop, 1u, true, err)) return false;

    char pkg[HX_LUPD_MAX_PATH], bin[HX_LUPD_MAX_PATH], lib[HX_LUPD_MAX_PATH];
    char shr[HX_LUPD_MAX_PATH], sbh[HX_LUPD_MAX_PATH], exe[HX_LUPD_MAX_PATH], vp[HX_LUPD_MAX_PATH];
    if (!l_join(stage, HX_LUPD_TOP_DIR, pkg, sizeof(pkg)) ||
        !l_join(pkg, "bin", bin, sizeof(bin)) ||
        !l_join(pkg, "lib", lib, sizeof(lib)) ||
        !l_join(pkg, "share", shr, sizeof(shr)) ||
        !l_join(pkg, "share/blood-hex", sbh, sizeof(sbh)) ||
        !l_join(pkg, "bin/blood-hex", exe, sizeof(exe)) ||
        !l_join(pkg, "share/blood-hex/VERSION", vp, sizeof(vp))) {
        *err = "Staging path too long"; return false;
    }
    if (!l_check_only_names(pkg, kPkg, 3u, true, err)) return false;
    if (!l_check_only_names(bin, kBin, 1u, false, err)) return false;
    if (!l_check_only_names(shr, kShr, 1u, true, err)) return false;

    struct stat st;
    uint64_t total = 0;
    if (lstat(exe, &st) != 0 || !S_ISREG(st.st_mode) || st.st_nlink != 1 || l_check_elf(exe) != 1) {
        *err = "Invalid blood-hex binary in update"; return false;
    }
    if ((uint64_t)st.st_size > HX_LUPD_MAX_EXPANDED) {
        *err = "Staged update exceeds size limit"; return false;
    }
    total += (uint64_t)st.st_size;
    (void)chmod(exe, 0755);

    if (lstat(lib, &st) == 0) {
        if (!S_ISDIR(st.st_mode) || !l_check_only_names(lib, kLib, 2u, false, err)) return false;
        for (size_t i = 0; i < 2u; i++) {
            char so[HX_LUPD_MAX_PATH];
            if (!l_join(lib, kLib[i], so, sizeof(so))) return false;
            if (lstat(so, &st) == 0) {
                if (!S_ISREG(st.st_mode) || st.st_nlink != 1 || l_check_elf(so) != 1) {
                    *err = "Invalid shared library in update"; return false;
                }
                if ((uint64_t)st.st_size > HX_LUPD_MAX_EXPANDED - total) {
                    *err = "Staged update exceeds size limit"; return false;
                }
                total += (uint64_t)st.st_size;
                (void)chmod(so, 0755);
            } else if (errno != ENOENT) {
                *err = "Could not stat shared library"; return false;
            }
        }
    } else if (errno != ENOENT) {
        *err = "Could not stat staged lib directory"; return false;
    }
    if (!l_walk_share(sbh, 0u, &total, err)) return false;

    int fd = open(vp, O_RDONLY | O_NOFOLLOW);
    if (fd < 0) { *err = "Missing VERSION in update"; return false; }
    char vbuf[128] = { 0 };
    ssize_t vn = read(fd, vbuf, sizeof(vbuf) - 1u);
    close(fd);
    if (vn <= 0) { *err = "Empty VERSION in update"; return false; }
    while (vn > 0 && (vbuf[vn - 1] == '\n' || vbuf[vn - 1] == '\r' || vbuf[vn - 1] == ' ')) vn--;
    vbuf[vn] = '\0';
    if (strcmp(vbuf, expected_ver) != 0) {
        *err = "Update VERSION mismatch"; return false;
    }
    return true;
}

int64_t hex_mac_updater_stage(
    const uint8_t *zip_path, uint64_t zip_len,
    const uint8_t *install_dir, uint64_t dir_len,
    const uint8_t *sha256_hex, uint64_t sha_len,
    uint64_t expected_size,
    const uint8_t *expected_ver, uint64_t ver_len,
    uint8_t *out, uint64_t out_cap
) {
    char tpath[HX_LUPD_MAX_PATH], prefix[HX_LUPD_MAX_PATH], sha[65], ver[65];
    if (sha_len != 64u || !out || out_cap == 0 ||
        !hx_copy_cstr(zip_path, zip_len, tpath, sizeof(tpath)) ||
        !hx_copy_cstr(install_dir, dir_len, prefix, sizeof(prefix)) ||
        !hx_copy_cstr(sha256_hex, sha_len, sha, sizeof(sha)) ||
        !hx_copy_cstr(expected_ver, ver_len, ver, sizeof(ver))) {
        return l_write_err("Invalid staging arguments", out, out_cap);
    }
    if (!l_dir_replaceable(prefix)) return l_write_err("Install prefix is not writable", out, out_cap);
    const char *err = "Update verification failed";
    if (!l_verify_sha256(tpath, sha, expected_size, &err)) return l_write_err(err, out, out_cap);
    const char *tar = l_pick_tool("/usr/bin/tar", "/bin/tar");
    if (!tar) return l_write_err("tar not found", out, out_cap);
    if (!l_audit_tar_listing(tar, tpath, &err)) return l_write_err(err, out, out_cap);

    char rnd[17], sname[40], stage[HX_LUPD_MAX_PATH];
    if (!l_rand_hex16(rnd)) return l_write_err("Could not generate staging name", out, out_cap);
    snprintf(sname, sizeof(sname), "%s%s", HX_LUPD_STAGE_PFX, rnd);
    if (!l_join(prefix, sname, stage, sizeof(stage)) || mkdir(stage, 0700) != 0) {
        return l_write_err("Could not create staging folder", out, out_cap);
    }
    char *argv[] = {
        (char *)tar, "--no-same-owner", "--no-same-permissions", "-xzf", tpath, "-C", stage, NULL
    };
    if (hx_spawn_wait(argv, 60000) != 0 || !l_verify_staged(stage, ver, &err)) {
        (void)l_remove_tree_nofollow(stage, 0u);
        return l_write_err(err, out, out_cap);
    }
    size_t sl = strlen(stage);
    if (sl > (size_t)out_cap) {
        (void)l_remove_tree_nofollow(stage, 0u);
        return l_write_err("Staging path too long", out, out_cap);
    }
    memcpy(out, stage, sl);
    return (int64_t)sl;
}

int64_t hex_mac_updater_apply(
    const uint8_t *stage_dir, uint64_t stage_len,
    const uint8_t *install_dir, uint64_t dir_len,
    uint8_t *out, uint64_t out_cap
) {
    char stage[HX_LUPD_MAX_PATH], prefix[HX_LUPD_MAX_PATH], expect[HX_LUPD_MAX_PATH];
    if (!hx_copy_cstr(stage_dir, stage_len, stage, sizeof(stage)) ||
        !hx_copy_cstr(install_dir, dir_len, prefix, sizeof(prefix)) ||
        !l_dir_replaceable(prefix)) {
        return l_write_err("Invalid apply arguments", out, out_cap);
    }
    const char *leaf = l_leaf(stage);
    if (strncmp(leaf, HX_LUPD_STAGE_PFX, strlen(HX_LUPD_STAGE_PFX)) != 0 ||
        !l_join(prefix, leaf, expect, sizeof(expect)) || strcmp(expect, stage) != 0) {
        return l_write_err("Invalid staging directory", out, out_cap);
    }
    char pkg[HX_LUPD_MAX_PATH], lib[HX_LUPD_MAX_PATH];
    struct stat st;
    if (!l_join(stage, HX_LUPD_TOP_DIR, pkg, sizeof(pkg)) ||
        lstat(stage, &st) != 0 || !S_ISDIR(st.st_mode) ||
        lstat(pkg, &st) != 0 || !S_ISDIR(st.st_mode)) {
        return l_write_err("Staged update missing", out, out_cap);
    }
    if (l_join(prefix, "lib", lib, sizeof(lib)) && lstat(lib, &st) != 0) {
        char plib[HX_LUPD_MAX_PATH];
        if (l_join(pkg, "lib", plib, sizeof(plib)) && lstat(plib, &st) == 0 && S_ISDIR(st.st_mode)) {
            if (mkdir(lib, 0755) != 0) return l_write_err("Could not create lib folder", out, out_cap);
        }
    }
    char rnd[17], oname[40], old_dir[HX_LUPD_MAX_PATH];
    if (!l_rand_hex16(rnd)) return l_write_err("Could not create backup name", out, out_cap);
    snprintf(oname, sizeof(oname), "%s%s", HX_LUPD_OLD_PFX, rnd);
    if (!l_join(prefix, oname, old_dir, sizeof(old_dir)) || mkdir(old_dir, 0700) != 0) {
        return l_write_err("Could not create backup folder", out, out_cap);
    }

    // Re-check required staged entries before touching live files.
    char req_exe[HX_LUPD_MAX_PATH], req_sbh[HX_LUPD_MAX_PATH], req_ver[HX_LUPD_MAX_PATH];
    if (!l_join(pkg, "bin/blood-hex", req_exe, sizeof(req_exe)) ||
        !l_join(pkg, "share/blood-hex", req_sbh, sizeof(req_sbh)) ||
        !l_join(pkg, "share/blood-hex/VERSION", req_ver, sizeof(req_ver)) ||
        lstat(req_exe, &st) != 0 || !S_ISREG(st.st_mode) ||
        lstat(req_sbh, &st) != 0 || !S_ISDIR(st.st_mode) ||
        lstat(req_ver, &st) != 0 || !S_ISREG(st.st_mode)) {
        (void)l_remove_tree_nofollow(old_dir, 0u);
        return l_write_err("Staged update is incomplete", out, out_cap);
    }

    bool moved_old[4] = { false }, moved_new[4] = { false }, ok = true;
    for (size_t i = 0; i < 4u; i++) {
        char cur[HX_LUPD_MAX_PATH], bak[HX_LUPD_MAX_PATH];
        if (!l_join(prefix, kManagedRel[i], cur, sizeof(cur)) ||
            !l_join(old_dir, kManagedBak[i], bak, sizeof(bak))) { ok = false; break; }
        if (lstat(cur, &st) == 0) {
            if (S_ISLNK(st.st_mode) || rename(cur, bak) != 0) { ok = false; break; }
            moved_old[i] = true;
        } else if (errno != ENOENT) {
            ok = false; break;
        }
    }
    for (size_t i = 0; ok && i < 4u; i++) {
        char src[HX_LUPD_MAX_PATH], dst[HX_LUPD_MAX_PATH];
        if (!l_join(pkg, kManagedRel[i], src, sizeof(src)) ||
            !l_join(prefix, kManagedRel[i], dst, sizeof(dst))) { ok = false; break; }
        if (lstat(src, &st) == 0) {
            if (S_ISLNK(st.st_mode) || rename(src, dst) != 0) { ok = false; break; }
            moved_new[i] = true;
        } else if (i == 0u || i == 3u || errno != ENOENT) {
            ok = false; break;
        }
    }
    if (!ok) {
        bool rb_ok = true;
        for (size_t i = 0; i < 4u; i++) {
            if (!moved_new[i]) continue;
            char dst[HX_LUPD_MAX_PATH], src[HX_LUPD_MAX_PATH];
            if (!l_join(prefix, kManagedRel[i], dst, sizeof(dst)) ||
                !l_join(pkg, kManagedRel[i], src, sizeof(src)) || rename(dst, src) != 0) rb_ok = false;
        }
        for (size_t i = 0; i < 4u; i++) {
            if (!moved_old[i]) continue;
            char bak[HX_LUPD_MAX_PATH], cur[HX_LUPD_MAX_PATH];
            if (!l_join(old_dir, kManagedBak[i], bak, sizeof(bak)) ||
                !l_join(prefix, kManagedRel[i], cur, sizeof(cur)) || rename(bak, cur) != 0) rb_ok = false;
        }
        if (!rb_ok) {
            uint64_t n = (out && out_cap > 0) ? hx_write_utf8(old_dir, out, out_cap) : 0u;
            return n > 0 ? (int64_t)n : 1;
        }
        (void)l_remove_tree_nofollow(old_dir, 0u);
        return l_write_err("Could not replace app files", out, out_cap);
    }
    (void)l_remove_tree_nofollow(stage, 0u);
    (void)l_remove_tree_nofollow(old_dir, 0u);
    return 0;
}

uint64_t hex_mac_updater_discard(const uint8_t *stage_dir, uint64_t stage_len) {
    char stage[HX_LUPD_MAX_PATH];
    if (!hx_copy_cstr(stage_dir, stage_len, stage, sizeof(stage)) || !l_valid_abs_dir(stage)) return 0u;
    if (strncmp(l_leaf(stage), HX_LUPD_STAGE_PFX, strlen(HX_LUPD_STAGE_PFX)) != 0) return 0u;
    struct stat st;
    if (lstat(stage, &st) != 0) return errno == ENOENT ? 1u : 0u;
    if (!S_ISDIR(st.st_mode)) return 0u;
    return l_remove_tree_nofollow(stage, 0u) ? 1u : 0u;
}

uint64_t hex_mac_updater_cleanup(const uint8_t *install_dir, uint64_t dir_len) {
    char prefix[HX_LUPD_MAX_PATH];
    if (!hx_copy_cstr(install_dir, dir_len, prefix, sizeof(prefix)) ||
        !l_valid_abs_dir(prefix) || l_is_system_prefix(prefix)) return 0u;
    DIR *d = opendir(prefix);
    if (!d) return 0u;
    uint64_t removed = 0u;
    size_t sl = strlen(HX_LUPD_STAGE_PFX), ol = strlen(HX_LUPD_OLD_PFX);
    struct dirent *ent;
    while ((ent = readdir(d)) != NULL) {
        if (strncmp(ent->d_name, HX_LUPD_STAGE_PFX, sl) != 0 &&
            strncmp(ent->d_name, HX_LUPD_OLD_PFX, ol) != 0) continue;
        char child[HX_LUPD_MAX_PATH];
        struct stat st;
        if (l_join(prefix, ent->d_name, child, sizeof(child)) &&
            lstat(child, &st) == 0 && S_ISDIR(st.st_mode)) {
            if (l_remove_tree_nofollow(child, 0u)) removed++;
        }
    }
    closedir(d);
    return removed;
}

uint64_t hex_mac_linux_relaunch_dir(const uint8_t *install_dir, uint64_t dir_len) {
    char prefix[HX_LUPD_MAX_PATH], exe[HX_LUPD_MAX_PATH];
    if (!hx_copy_cstr(install_dir, dir_len, prefix, sizeof(prefix)) ||
        !l_valid_abs_dir(prefix) || l_is_system_prefix(prefix) ||
        !l_join(prefix, "bin/blood-hex", exe, sizeof(exe))) return 0u;
    struct stat st;
    if (lstat(exe, &st) != 0 || !S_ISREG(st.st_mode) || access(exe, X_OK) != 0) return 0u;

    char pid_s[32];
    snprintf(pid_s, sizeof(pid_s), "%ld", (long)getpid());
    // Pass PID and exe path via argv (never interpolated into the shell script) while
    // inheriting environ so DISPLAY/WAYLAND_DISPLAY/XDG_RUNTIME_DIR/DBUS stay intact.
    char sh[] = "/bin/sh";
    char flag[] = "-c";
    char script[] = "n=0; while [ \"$n\" -lt 150 ] && kill -0 \"$1\" 2>/dev/null; do sleep 0.2; n=$((n+1)); done; exec \"$2\"";
    char arg0[] = "hex-relaunch";
    char *argv[] = { sh, flag, script, arg0, pid_s, exe, NULL };
    posix_spawnattr_t attr;
    if (posix_spawnattr_init(&attr) != 0) return 0u;
    (void)posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETSID);
    posix_spawn_file_actions_t fa;
    if (posix_spawn_file_actions_init(&fa) != 0) {
        (void)posix_spawnattr_destroy(&attr);
        return 0u;
    }
    (void)posix_spawn_file_actions_addopen(&fa, 0, "/dev/null", O_RDONLY, 0);
    (void)posix_spawn_file_actions_addopen(&fa, 1, "/dev/null", O_WRONLY, 0);
    (void)posix_spawn_file_actions_addopen(&fa, 2, "/dev/null", O_WRONLY, 0);
    pid_t child = 0;
    int rc = posix_spawn(&child, sh, &fa, &attr, argv, environ);
    (void)posix_spawn_file_actions_destroy(&fa);
    (void)posix_spawnattr_destroy(&attr);
    return rc == 0 ? 1u : 0u;
}