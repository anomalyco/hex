// Silent, non-invasive C11 unit tests for libs/hex/host/linux/updater_linux.c.
#include "linux_util.h"
#include <assert.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

uint64_t hex_mac_linux_dir_replaceable(const uint8_t *path, uint64_t len);
uint64_t hex_mac_linux_relaunch_dir(const uint8_t *install_dir, uint64_t dir_len);

#if defined(__aarch64__)
#define TOP_DIR "Hex-linux-arm64"
#else
#define TOP_DIR "Hex-linux-x64"
#endif

static void write_f(const char *p, const char *s, mode_t m) {
    int fd = open(p, O_WRONLY | O_CREAT | O_TRUNC, m);
    assert(fd >= 0);
    assert(write(fd, s, strlen(s)) == (ssize_t)strlen(s));
    close(fd);
}

static bool eq_f(const char *p, const char *want) {
    int fd = open(p, O_RDONLY);
    if (fd < 0) return false;
    char buf[128] = { 0 };
    ssize_t n = read(fd, buf, sizeof(buf) - 1u);
    close(fd);
    return n == (ssize_t)strlen(want) && memcmp(buf, want, (size_t)n) == 0;
}

int main(void) {
    // Reject invalid/system/dev prefixes.
    assert(hex_mac_linux_dir_replaceable(NULL, 0) == 0);
    assert(hex_mac_linux_dir_replaceable((const uint8_t *)"/", 1) == 0);
    assert(hex_mac_linux_dir_replaceable((const uint8_t *)"rel/dir", 7) == 0);
    assert(hex_mac_linux_dir_replaceable((const uint8_t *)"/usr", 4) == 0);
    assert(hex_mac_linux_dir_replaceable((const uint8_t *)"/usr/local", 10) == 0);
    assert(hex_mac_linux_dir_replaceable((const uint8_t *)"/tmp/a/../b", 11) == 0);
    assert(hex_mac_linux_dir_replaceable((const uint8_t *)"/tmp/repo/.build", 16) == 0);
    assert(hex_mac_linux_relaunch_dir((const uint8_t *)"/usr", 4) == 0);

    // Fetch guards (no network).
    const uint8_t *ua = (const uint8_t *)"hex/beta/4.0.0-beta.1";
    const uint8_t *dst = (const uint8_t *)"/tmp/hx-no-such-dir/out";
    assert(hex_mac_updater_fetch((const uint8_t *)"http://anoma.ly/x", 17, ua, 21, dst, 23, 1024, 5) == 0);
    assert(hex_mac_updater_fetch((const uint8_t *)"https://u:p@anoma.ly/x", 22, ua, 21, dst, 23, 1024, 5) == 0);
    assert(hex_mac_updater_fetch((const uint8_t *)"https://anoma.ly/x", 18, ua, 21, dst, 23, 0, 5) == 0);

    // Prefix replaceability + apply + rollback + cleanup.
    char dir[] = "/tmp/hx-lupd-XXXXXX";
    assert(mkdtemp(dir) != NULL);
    assert(hex_mac_linux_dir_replaceable((const uint8_t *)dir, strlen(dir)) == 0);

    char p[1024];
    snprintf(p, sizeof(p), "%s/bin", dir); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/lib", dir); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/share", dir); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/share/blood-hex", dir); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/bin/blood-hex", dir); write_f(p, "old-bin", 0755);
    snprintf(p, sizeof(p), "%s/lib/libhex_dsp.so", dir); write_f(p, "old-so", 0755);
    snprintf(p, sizeof(p), "%s/share/blood-hex/VERSION", dir); write_f(p, "4.0.0-beta.10\n", 0644);
    snprintf(p, sizeof(p), "%s/bin/other-tool", dir); write_f(p, "keep", 0755);
    assert(hex_mac_linux_dir_replaceable((const uint8_t *)dir, strlen(dir)) == 1);
    assert(hex_mac_updater_discard((const uint8_t *)dir, strlen(dir)) == 0);

    char stg[512];
    snprintf(stg, sizeof(stg), "%s/.hex-stage-0123456789abcdef", dir);
    assert(mkdir(stg, 0700) == 0);
    snprintf(p, sizeof(p), "%s/%s", stg, TOP_DIR); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/%s/bin", stg, TOP_DIR); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/%s/lib", stg, TOP_DIR); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/%s/share", stg, TOP_DIR); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/%s/share/blood-hex", stg, TOP_DIR); assert(mkdir(p, 0755) == 0);
    snprintf(p, sizeof(p), "%s/%s/bin/blood-hex", stg, TOP_DIR); write_f(p, "new-bin", 0755);
    snprintf(p, sizeof(p), "%s/%s/lib/libhex_dsp.so", stg, TOP_DIR); write_f(p, "new-so", 0755);
    snprintf(p, sizeof(p), "%s/%s/share/blood-hex/VERSION", stg, TOP_DIR); write_f(p, "4.0.0-beta.28\n", 0644);

    // Rollback test: symlink at staged lib/libwgpu_native.so forces rollback.
    char sym[1024];
    snprintf(sym, sizeof(sym), "%s/%s/lib/libwgpu_native.so", stg, TOP_DIR);
    assert(symlink("/etc/hosts", sym) == 0);
    uint8_t out[512] = { 0 };
    assert(hex_mac_updater_apply((const uint8_t *)stg, strlen(stg), (const uint8_t *)dir, strlen(dir), out, sizeof(out)) < 0);
    snprintf(p, sizeof(p), "%s/bin/blood-hex", dir); assert(eq_f(p, "old-bin"));
    snprintf(p, sizeof(p), "%s/lib/libhex_dsp.so", dir); assert(eq_f(p, "old-so"));
    snprintf(p, sizeof(p), "%s/share/blood-hex/VERSION", dir); assert(eq_f(p, "4.0.0-beta.10\n"));
    assert(unlink(sym) == 0);

    // Success test: swaps managed entries, preserves unrelated bin/other-tool, removes stage & old.
    assert(hex_mac_updater_apply((const uint8_t *)stg, strlen(stg), (const uint8_t *)dir, strlen(dir), out, sizeof(out)) == 0);
    snprintf(p, sizeof(p), "%s/bin/blood-hex", dir); assert(eq_f(p, "new-bin"));
    snprintf(p, sizeof(p), "%s/lib/libhex_dsp.so", dir); assert(eq_f(p, "new-so"));
    snprintf(p, sizeof(p), "%s/share/blood-hex/VERSION", dir); assert(eq_f(p, "4.0.0-beta.28\n"));
    snprintf(p, sizeof(p), "%s/bin/other-tool", dir); assert(eq_f(p, "keep"));
    struct stat st;
    assert(lstat(stg, &st) != 0);

    // Cleanup removes leftover .hex-old-* and .hex-stage-* only.
    snprintf(p, sizeof(p), "%s/.hex-old-deadbeef", dir); assert(mkdir(p, 0700) == 0);
    assert(hex_mac_updater_cleanup((const uint8_t *)dir, strlen(dir)) == 1);
    assert(lstat(p, &st) != 0);

    // Remove scratch dir.
    snprintf(p, sizeof(p), "%s/bin/blood-hex", dir); unlink(p);
    snprintf(p, sizeof(p), "%s/bin/other-tool", dir); unlink(p);
    snprintf(p, sizeof(p), "%s/bin", dir); rmdir(p);
    snprintf(p, sizeof(p), "%s/lib/libhex_dsp.so", dir); unlink(p);
    snprintf(p, sizeof(p), "%s/lib", dir); rmdir(p);
    snprintf(p, sizeof(p), "%s/share/blood-hex/VERSION", dir); unlink(p);
    snprintf(p, sizeof(p), "%s/share/blood-hex", dir); rmdir(p);
    snprintf(p, sizeof(p), "%s/share", dir); rmdir(p);
    assert(rmdir(dir) == 0);
    printf("test_updater_linux: ok\n");
    return 0;
}