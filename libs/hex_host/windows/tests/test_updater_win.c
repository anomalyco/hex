// Silent, non-invasive C11 unit tests for libs/hex_host/windows/updater_win.c.
#include "updater_win_verify.h"
#include <assert.h>

uint64_t hex_mac_win_dir_replaceable(const uint8_t *path, uint64_t len);
uint64_t hex_mac_win_relaunch_dir(const uint8_t *install_dir, uint64_t dir_len);

static void write_file_w(const wchar_t *path, const void *data, size_t len) {
    HANDLE h = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    assert(h != INVALID_HANDLE_VALUE);
    DWORD wr = 0;
    if (len > 0) assert(WriteFile(h, data, (DWORD)len, &wr, NULL) && wr == (DWORD)len);
    CloseHandle(h);
}

static bool file_eq_w(const wchar_t *path, const char *want) {
    HANDLE h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    if (h == INVALID_HANDLE_VALUE) return false;
    char buf[128] = { 0 };
    DWORD rd = 0;
    BOOL ok = ReadFile(h, buf, sizeof(buf) - 1u, &rd, NULL);
    CloseHandle(h);
    return ok && rd == strlen(want) && memcmp(buf, want, rd) == 0;
}

static void put_u16(uint8_t *p, uint16_t v) { p[0] = (uint8_t)v; p[1] = (uint8_t)(v >> 8); }
static void put_u32(uint8_t *p, uint32_t v) {
    p[0] = (uint8_t)v; p[1] = (uint8_t)(v >> 8); p[2] = (uint8_t)(v >> 16); p[3] = (uint8_t)(v >> 24);
}

// Builds a minimal 1-entry stored ZIP32 for auditing tests.
static size_t make_zip1(uint8_t *out, const char *name, uint16_t flags, uint16_t method,
                        uint16_t ver_made, uint32_t ext_attr, uint32_t uncomp_sz, const char *lfh_name) {
    uint16_t nl = (uint16_t)strlen(name);
    uint16_t lnl = (uint16_t)strlen(lfh_name);
    size_t p = 0;
    put_u32(out + p, 0x04034b50u); put_u16(out + p + 4, 20); put_u16(out + p + 6, flags);
    put_u16(out + p + 8, method); put_u32(out + p + 18, 0); put_u32(out + p + 22, uncomp_sz);
    put_u16(out + p + 26, lnl); put_u16(out + p + 28, 0);
    memcpy(out + p + 30, lfh_name, lnl);
    p += 30u + lnl;
    size_t cd_off = p;
    put_u32(out + p, 0x02014b50u); put_u16(out + p + 4, ver_made); put_u16(out + p + 6, 20);
    put_u16(out + p + 8, flags); put_u16(out + p + 10, method);
    put_u32(out + p + 20, 0); put_u32(out + p + 24, uncomp_sz);
    put_u16(out + p + 28, nl); put_u16(out + p + 30, 0); put_u16(out + p + 32, 0);
    put_u16(out + p + 34, 0); put_u16(out + p + 36, 0); put_u32(out + p + 38, ext_attr);
    put_u32(out + p + 42, 0);
    memcpy(out + p + 46, name, nl);
    p += 46u + nl;
    size_t cd_sz = p - cd_off;
    put_u32(out + p, 0x06054b50u); put_u16(out + p + 4, 0); put_u16(out + p + 6, 0);
    put_u16(out + p + 8, 1); put_u16(out + p + 10, 1);
    put_u32(out + p + 12, (uint32_t)cd_sz); put_u32(out + p + 16, (uint32_t)cd_off);
    put_u16(out + p + 20, 0);
    return p + 22u;
}

static void test_zip_audit(void) {
    uint8_t z[1024];
    const char *err = NULL;
    const char *ok_name = "blood-hex-windows-x86_64/blood-hex.exe";
    memset(z, 0, sizeof(z));
    assert(hx_upd_audit_zip_bytes(z, make_zip1(z, ok_name, 0, 8, 20, 0, 100, ok_name), &err));
    // Wrong root, traversal, backslash, drive colon, encrypted, bad method, symlink, bomb, LFH mismatch.
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, "other/a.txt", 0, 0, 20, 0, 0, "other/a.txt"), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, "blood-hex-windows-x86_64/../evil.exe", 0, 0, 20, 0, 0, "blood-hex-windows-x86_64/../evil.exe"), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, "blood-hex-windows-x86_64/a\\b", 0, 0, 20, 0, 0, "blood-hex-windows-x86_64/a\\b"), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, "blood-hex-windows-x86_64/a:b", 0, 0, 20, 0, 0, "blood-hex-windows-x86_64/a:b"), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, ok_name, 1, 0, 20, 0, 0, ok_name), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, ok_name, 0, 99, 20, 0, 0, ok_name), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, ok_name, 0, 0, (3u << 8) | 20u, 0xA0000000u, 0, ok_name), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, ok_name, 0, 0, 20, FILE_ATTRIBUTE_REPARSE_POINT, 0, ok_name), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, ok_name, 0, 8, 20, 0, 600u * 1024u * 1024u, ok_name), &err));
    assert(!hx_upd_audit_zip_bytes(z, make_zip1(z, ok_name, 0, 0, 20, 0, 0, "blood-hex-windows-x86_64/other.exe"), &err));
    assert(!hx_upd_audit_zip_bytes(z, 10, &err));
    // Polyglot: leading non-ZIP bytes before a valid ZIP must be rejected.
    uint8_t poly[1040];
    memcpy(poly, "NOTAZIP!", 8);
    size_t zl = make_zip1(poly + 8, ok_name, 0, 8, 20, 0, 100, ok_name);
    assert(!hx_upd_audit_zip_bytes(poly, zl + 8u, &err));
    // Disallowed extra field (0x7075 Unicode Path) and ZIP64 (0x0001) rejected.
    uint8_t ex_bad[4] = { 0x75, 0x70, 0x00, 0x00 };
    uint8_t ex_z64[4] = { 0x01, 0x00, 0x00, 0x00 };
    uint8_t ex_ok[4]  = { 0x55, 0x54, 0x00, 0x00 };
    assert(!hx_upd_valid_zip_extra(ex_bad, 4));
    assert(!hx_upd_valid_zip_extra(ex_z64, 4));
    assert(hx_upd_valid_zip_extra(ex_ok, 4));
    printf("  zip_audit: ok\n");
}

static void test_replaceable_and_swap(void) {
    assert(hex_mac_win_dir_replaceable(NULL, 0) == 0);
    assert(hex_mac_win_dir_replaceable((const uint8_t *)"C:\\", 3) == 0);
    assert(hex_mac_win_dir_replaceable((const uint8_t *)"\\\\srv\\share", 11) == 0);
    assert(hex_mac_win_dir_replaceable((const uint8_t *)"rel\\dir", 7) == 0);
    assert(hex_mac_win_dir_replaceable((const uint8_t *)"C:\\Windows", 10) == 0);
    assert(hex_mac_win_dir_replaceable((const uint8_t *)"C:\\repo\\.build\\stage", 20) == 0);
    assert(hex_mac_win_dir_replaceable((const uint8_t *)"C:\\a\\..\\b", 9) == 0);
    assert(hex_mac_win_relaunch_dir((const uint8_t *)"C:\\Windows", 10) == 0);

    wchar_t tmp[MAX_PATH];
    assert(GetTempPathW(MAX_PATH, tmp) > 0);
    wchar_t rnd[17];
    assert(hx_upd_rand_hex16(rnd));
    wchar_t base_name[64];
    _snwprintf(base_name, 64u, L"hx-upd-test-%ls", rnd);
    wchar_t *dir = hx_upd_join(tmp, base_name);
    assert(dir && CreateDirectoryW(dir, NULL));
    char *dir_u8 = hx_wide_to_utf8(dir);
    assert(dir_u8);
    // Missing blood-hex.exe and resources -> not replaceable.
    assert(hex_mac_win_dir_replaceable((const uint8_t *)dir_u8, strlen(dir_u8)) == 0);

    wchar_t *exe = hx_upd_join(dir, L"blood-hex.exe");
    wchar_t *com = hx_upd_join(dir, L"blood-hex.com");
    wchar_t *dsp = hx_upd_join(dir, L"hex_dsp.dll");
    wchar_t *res = hx_upd_join(dir, L"resources");
    wchar_t *res_f = hx_upd_join(res, L"note.txt");
    wchar_t *keep = hx_upd_join(dir, L"user-keep.txt");
    write_file_w(exe, "old-exe", 7);
    write_file_w(com, "old-com", 7);
    write_file_w(dsp, "old-dsp", 7);
    assert(CreateDirectoryW(res, NULL));
    write_file_w(res_f, "old-res", 7);
    write_file_w(keep, "keep-me", 7);
    assert(hex_mac_win_dir_replaceable((const uint8_t *)dir_u8, strlen(dir_u8)) == 1);

    // Discard refuses arbitrary non-.hex-stage-* directory.
    assert(hex_mac_updater_discard((const uint8_t *)dir_u8, strlen(dir_u8)) == 0);

    // Stage a fake replacement and hold old blood-hex.exe open with FILE_SHARE_READ|FILE_SHARE_DELETE
    // (simulating a running Windows executable that can be renamed aside, not deleted).
    wchar_t *stg = hx_upd_join(dir, L".hex-stage-0123456789abcdef");
    wchar_t *pkg = hx_upd_join(stg, HX_UPD_TOP_DIR_W);
    wchar_t *sres = hx_upd_join(pkg, L"resources");
    assert(CreateDirectoryW(stg, NULL) && CreateDirectoryW(pkg, NULL) && CreateDirectoryW(sres, NULL));
    wchar_t *sexe = hx_upd_join(pkg, L"blood-hex.exe");
    wchar_t *scom = hx_upd_join(pkg, L"blood-hex.com");
    wchar_t *sdsp = hx_upd_join(pkg, L"hex_dsp.dll");
    wchar_t *sres_f = hx_upd_join(sres, L"note.txt");
    write_file_w(sexe, "new-exe", 7);
    write_file_w(scom, "new-com", 7);
    write_file_w(sdsp, "new-dsp", 7);
    write_file_w(sres_f, "new-res", 7);

    // Rollback test: hold hex_dsp.dll WITHOUT FILE_SHARE_DELETE so rename fails and rolls back.
    HANDLE lock_hard = CreateFileW(dsp, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    assert(lock_hard != INVALID_HANDLE_VALUE);
    char *stg_u8 = hx_wide_to_utf8(stg);
    uint8_t out[512] = { 0 };
    int64_t rc_fail = hex_mac_updater_apply((const uint8_t *)stg_u8, strlen(stg_u8),
                                            (const uint8_t *)dir_u8, strlen(dir_u8), out, sizeof(out));
    CloseHandle(lock_hard);
    assert(rc_fail < 0);
    assert(file_eq_w(exe, "old-exe") && file_eq_w(com, "old-com") && file_eq_w(dsp, "old-dsp"));
    assert(file_eq_w(res_f, "old-res") && file_eq_w(keep, "keep-me"));

    // Success test: hold blood-hex.exe open with FILE_SHARE_READ | FILE_SHARE_DELETE (renameable).
    HANDLE lock_run = CreateFileW(exe, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    assert(lock_run != INVALID_HANDLE_VALUE);
    int64_t rc_ok = hex_mac_updater_apply((const uint8_t *)stg_u8, strlen(stg_u8),
                                          (const uint8_t *)dir_u8, strlen(dir_u8), out, sizeof(out));
    assert(rc_ok == 0);
    assert(file_eq_w(exe, "new-exe") && file_eq_w(com, "new-com") && file_eq_w(dsp, "new-dsp"));
    assert(file_eq_w(res_f, "new-res") && file_eq_w(keep, "keep-me"));
    assert(GetFileAttributesW(stg) == INVALID_FILE_ATTRIBUTES);

    // Release handle and verify startup cleanup removes leftover .hex-old-* (if still present).
    CloseHandle(lock_run);
    (void)hex_mac_updater_cleanup((const uint8_t *)dir_u8, strlen(dir_u8));
    assert(file_eq_w(exe, "new-exe") && file_eq_w(keep, "keep-me"));

    // Missing required staged file at apply time must fail without touching live files.
    assert(CreateDirectoryW(stg, NULL) && CreateDirectoryW(pkg, NULL) && CreateDirectoryW(sres, NULL));
    write_file_w(sexe, "partial", 7);
    assert(hex_mac_updater_apply((const uint8_t *)stg_u8, strlen(stg_u8),
                                 (const uint8_t *)dir_u8, strlen(dir_u8), out, sizeof(out)) < 0);
    assert(file_eq_w(exe, "new-exe") && file_eq_w(com, "new-com") && file_eq_w(dsp, "new-dsp"));
    assert(hex_mac_updater_discard((const uint8_t *)stg_u8, strlen(stg_u8)) == 1);

    // Remove user-keep.txt first so hx_upd_walk_pkg exercises the MZ check specifically.
    assert(DeleteFileW(keep));
    wchar_t *bad_mz = hx_upd_join(res, L"sneaky.png");
    write_file_w(bad_mz, "MZ\x90\x00", 4);
    uint64_t total = 0;
    const char *err = NULL;
    assert(!hx_upd_walk_pkg(dir, 0u, &total, &err));
    assert(err && strcmp(err, "Disallowed executable in update") == 0);
    DeleteFileW(bad_mz);
    free(bad_mz);

    // Verify unsigned file fails Authenticode check.
    assert(!hx_upd_verify_pe_sig(exe, 0, &err));
    assert(!hx_upd_verify_pe_sig(exe, 1, &err));

    // Clean up test directory.
    DeleteFileW(exe); DeleteFileW(com); DeleteFileW(dsp); DeleteFileW(res_f); DeleteFileW(keep);
    RemoveDirectoryW(res);
    (void)hex_mac_updater_cleanup((const uint8_t *)dir_u8, strlen(dir_u8));
    assert(RemoveDirectoryW(dir));
    free(stg_u8); free(sexe); free(scom); free(sdsp); free(sres_f); free(sres); free(pkg); free(stg);
    free(exe); free(com); free(dsp); free(res_f); free(res); free(keep); free(dir_u8); free(dir);
    printf("  replaceable_and_swap: ok\n");
}

static void test_fetch_guards(void) {
    const uint8_t *ua = (const uint8_t *)"hex/beta/4.0.0-beta.1";
    const uint8_t *dst = (const uint8_t *)"C:\\nonexistent\\out.bin";
    assert(hex_mac_updater_fetch((const uint8_t *)"http://anoma.ly/x", 17, ua, 21, dst, 22, 1024, 5) == 0);
    assert(hex_mac_updater_fetch((const uint8_t *)"https://u:p@anoma.ly/x", 22, ua, 21, dst, 22, 1024, 5) == 0);
    assert(hex_mac_updater_fetch((const uint8_t *)"not-a-url", 9, ua, 21, dst, 22, 1024, 5) == 0);
    assert(hex_mac_updater_fetch((const uint8_t *)"https://anoma.ly/x", 18, ua, 21, dst, 22, 0, 5) == 0);
    printf("  fetch_guards: ok\n");
}

static void test_real_sig_if_arg(int argc, char **argv) {
    if (argc >= 3 && strcmp(argv[1], "--verify-first-party") == 0) {
        wchar_t *w = hx_utf8_to_wide((const uint8_t *)argv[2], strlen(argv[2]));
        const char *err = "none";
        bool ok0 = hx_upd_verify_pe_sig(w, 0, &err);
        printf("  real_first_party(%s): ok=%d err=%s\n", argv[2], ok0 ? 1 : 0, err);
        assert(ok0);
        // Must NOT pass as a Microsoft CRT DLL.
        assert(!hx_upd_verify_pe_sig(w, 1, &err));
        free(w);
    }
    if (argc >= 5 && strcmp(argv[3], "--verify-crt") == 0) {
        wchar_t *w = hx_utf8_to_wide((const uint8_t *)argv[4], strlen(argv[4]));
        const char *err = "none";
        bool ok1 = hx_upd_verify_pe_sig(w, 1, &err);
        printf("  real_crt(%s): ok=%d err=%s\n", argv[4], ok1 ? 1 : 0, err);
        assert(ok1);
        // Must NOT pass as a first-party Anomaly PE.
        assert(!hx_upd_verify_pe_sig(w, 0, &err));
        free(w);
    }
}

int main(int argc, char **argv) {
    test_zip_audit();
    test_replaceable_and_swap();
    test_fetch_guards();
    test_real_sig_if_arg(argc, argv);
    printf("test_updater_win: ok\n");
    return 0;
}