// Windows in-app updater C11 host shims:
// - HTTPS-only bounded WinHTTP download (hex_mac_updater_fetch)
// - Install-directory replaceability check (hex_mac_win_dir_replaceable)
// - Same-volume staging, SHA-256 + ZIP32 audit, System32\tar.exe extraction,
//   PE allowlist + VERSIONINFO + Authenticode verification (hex_mac_updater_stage)
// - Atomic-with-rollback rename-aside swap for running PEs (hex_mac_updater_apply)
// - Safe discard/cleanup of .hex-stage-* and .hex-old-* dirs (hex_mac_updater_{discard,cleanup})
// - Detached relaunch waiting for the exiting PID (hex_mac_win_relaunch_dir)

#include "updater_win_verify.h"
#include <winhttp.h>

#define HX_UPD_MAX_PATH_BYTES 4096u
#define HX_UPD_MAX_URL_BYTES  2048u
#define HX_UPD_MAX_UA_BYTES   128u
#define HX_UPD_MAX_VER_BYTES  64u

static int64_t write_err(const char *msg, uint8_t *out, uint64_t cap) {
    if (!msg || !msg[0]) msg = "Update failed";
    if (!out || cap == 0) return -1;
    uint64_t n = hx_write_utf8(msg, out, cap);
    return n > 0 ? -(int64_t)n : -1;
}

static bool is_valid_win_abs_dir(const wchar_t *p) {
    if (!p) return false;
    size_t len = wcslen(p);
    if (len < 4u || len >= 32000u) return false;
    wchar_t d = p[0];
    if (!((d >= L'A' && d <= L'Z') || (d >= L'a' && d <= L'z'))) return false;
    if (p[1] != L':' || (p[2] != L'\\' && p[2] != L'/')) return false;
    if (wcschr(p, L'"') != NULL) return false;
    // Reject drive roots (e.g. "C:\") and ".." or ".build" segments.
    bool has_non_sep = false;
    size_t seg = 3u;
    for (size_t i = 3u; i <= len; i++) {
        wchar_t c = p[i];
        if (c == L'\\' || c == L'/' || c == L'\0') {
            size_t sl = i - seg;
            if (sl > 0) {
                has_non_sep = true;
                if ((sl == 2u && p[seg] == L'.' && p[seg + 1u] == L'.') ||
                    (sl == 6u && _wcsnicmp(p + seg, L".build", 6u) == 0)) {
                    return false;
                }
            }
            seg = i + 1u;
        } else if (c < 0x20u) {
            return false;
        }
    }
    return has_non_sep;
}

static bool is_under_windows_dir(const wchar_t *p) {
    wchar_t windir[MAX_PATH];
    UINT n = GetWindowsDirectoryW(windir, MAX_PATH);
    if (n == 0 || n >= MAX_PATH) return true;
    size_t wl = wcslen(windir);
    while (wl > 0 && (windir[wl - 1u] == L'\\' || windir[wl - 1u] == L'/')) wl--;
    if (_wcsnicmp(p, windir, wl) != 0) return false;
    return p[wl] == L'\0' || p[wl] == L'\\' || p[wl] == L'/';
}

static bool dir_replaceable_w(const wchar_t *dir) {
    if (!is_valid_win_abs_dir(dir) || is_under_windows_dir(dir)) return false;
    DWORD attr = GetFileAttributesW(dir);
    if (attr == INVALID_FILE_ATTRIBUTES || (attr & FILE_ATTRIBUTE_DIRECTORY) == 0 ||
        hx_upd_is_reparse_attr(attr)) {
        return false;
    }
    wchar_t *exe = hx_upd_join(dir, L"blood-hex.exe");
    wchar_t *res = hx_upd_join(dir, L"resources");
    if (!exe || !res) { free(exe); free(res); return false; }
    DWORD ea = GetFileAttributesW(exe);
    DWORD ra = GetFileAttributesW(res);
    free(exe);
    free(res);
    if (ea == INVALID_FILE_ATTRIBUTES || (ea & FILE_ATTRIBUTE_DIRECTORY) != 0 || hx_upd_is_reparse_attr(ea)) return false;
    if (ra == INVALID_FILE_ATTRIBUTES || (ra & FILE_ATTRIBUTE_DIRECTORY) == 0 || hx_upd_is_reparse_attr(ra)) return false;

    wchar_t root[4] = { dir[0], L':', L'\\', L'\0' };
    DWORD fs_flags = 0;
    if (!GetVolumeInformationW(root, NULL, 0, NULL, NULL, &fs_flags, NULL, 0) ||
        (fs_flags & FILE_READ_ONLY_VOLUME) != 0) {
        return false;
    }
    wchar_t rnd[17];
    if (!hx_upd_rand_hex16(rnd)) return false;
    wchar_t probe_name[48];
    _snwprintf(probe_name, 48u, L".hex-upd-probe-%ls", rnd);
    wchar_t *probe = hx_upd_join(dir, probe_name);
    if (!probe) return false;
    HANDLE h = CreateFileW(probe, GENERIC_WRITE, 0, NULL, CREATE_NEW,
                           FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, NULL);
    free(probe);
    if (h == INVALID_HANDLE_VALUE) return false;
    CloseHandle(h);
    return true;
}

uint64_t hex_mac_win_dir_replaceable(const uint8_t *path, uint64_t len) {
    if (!path || len == 0 || len > HX_UPD_MAX_PATH_BYTES) return 0u;
    wchar_t *w = hx_utf8_to_wide(path, len);
    if (!w) return 0u;
    bool ok = dir_replaceable_w(w);
    free(w);
    return ok ? 1u : 0u;
}

// Removes a directory tree without ever traversing reparse points.
static bool remove_tree_nofollow(const wchar_t *path, uint32_t depth) {
    if (!path || depth > HX_UPD_MAX_DEPTH + 4u) return false;
    DWORD attr = GetFileAttributesW(path);
    if (attr == INVALID_FILE_ATTRIBUTES) return true;
    if (hx_upd_is_reparse_attr(attr)) {
        return (attr & FILE_ATTRIBUTE_DIRECTORY) ? (RemoveDirectoryW(path) != FALSE) : (DeleteFileW(path) != FALSE);
    }
    if ((attr & FILE_ATTRIBUTE_DIRECTORY) == 0) {
        if (attr & FILE_ATTRIBUTE_READONLY) (void)SetFileAttributesW(path, attr & ~FILE_ATTRIBUTE_READONLY);
        return DeleteFileW(path) != FALSE;
    }
    wchar_t *pat = hx_upd_join(path, L"*");
    if (!pat) return false;
    WIN32_FIND_DATAW fd;
    HANDLE hf = FindFirstFileW(pat, &fd);
    free(pat);
    bool all_ok = true;
    if (hf != INVALID_HANDLE_VALUE) {
        do {
            if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
            wchar_t *child = hx_upd_join(path, fd.cFileName);
            if (!child) { all_ok = false; continue; }
            if (!remove_tree_nofollow(child, depth + 1u)) all_ok = false;
            free(child);
        } while (FindNextFileW(hf, &fd));
        FindClose(hf);
    }
    if (!RemoveDirectoryW(path)) all_ok = false;
    return all_ok;
}

static const wchar_t *path_leaf_w(const wchar_t *p) {
    const wchar_t *last = p;
    for (const wchar_t *q = p; *q; q++) {
        if (*q == L'\\' || *q == L'/') last = q + 1;
    }
    return last;
}

static bool move_retry(const wchar_t *src, const wchar_t *dst) {
    static const DWORD kBackoff[6] = { 10u, 20u, 40u, 80u, 120u, 200u };
    for (size_t i = 0; i <= 6u; i++) {
        if (MoveFileExW(src, dst, MOVEFILE_WRITE_THROUGH)) return true;
        DWORD err = GetLastError();
        if (err != ERROR_ACCESS_DENIED && err != ERROR_SHARING_VIOLATION) return false;
        if (i < 6u) Sleep(kBackoff[i]);
    }
    return false;
}

// ---- HTTPS-only bounded WinHTTP download ----

uint64_t hex_mac_updater_fetch(
    const uint8_t *url, uint64_t url_len,
    const uint8_t *user_agent, uint64_t ua_len,
    const uint8_t *dst_path, uint64_t dst_len,
    uint64_t max_bytes, uint64_t timeout_s
) {
    if (!url || url_len == 0 || url_len > HX_UPD_MAX_URL_BYTES) return 0u;
    if (!user_agent || ua_len == 0 || ua_len > HX_UPD_MAX_UA_BYTES) return 0u;
    if (!dst_path || dst_len == 0 || dst_len > HX_UPD_MAX_PATH_BYTES) return 0u;
    if (max_bytes == 0 || max_bytes > HX_UPD_MAX_ARCHIVE_BYTES) return 0u;
    if (timeout_s == 0 || timeout_s > 600u) timeout_s = 60u;

    wchar_t *wurl = hx_utf8_to_wide(url, url_len);
    wchar_t *wua = hx_utf8_to_wide(user_agent, ua_len);
    wchar_t *wdst = hx_utf8_to_wide(dst_path, dst_len);
    if (!wurl || !wua || !wdst) { free(wurl); free(wua); free(wdst); return 0u; }

    wchar_t host[256] = { 0 };
    wchar_t path[2048] = { 0 };
    URL_COMPONENTS uc = { .dwStructSize = (DWORD)sizeof(URL_COMPONENTS) };
    uc.lpszHostName = host; uc.dwHostNameLength = 256u;
    uc.lpszUrlPath = path; uc.dwUrlPathLength = 2048u;
    uc.dwUserNameLength = (DWORD)-1;
    uc.dwPasswordLength = (DWORD)-1;
    if (!WinHttpCrackUrl(wurl, 0, 0, &uc) || uc.nScheme != INTERNET_SCHEME_HTTPS ||
        uc.dwUserNameLength != 0 || uc.dwPasswordLength != 0 ||
        uc.dwHostNameLength == 0 || uc.dwUrlPathLength == 0) {
        free(wurl); free(wua); free(wdst);
        return 0u;
    }
    free(wurl);

    HINTERNET sess = WinHttpOpen(wua, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                                 WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    if (!sess) {
        sess = WinHttpOpen(wua, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                           WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    }
    free(wua);
    if (!sess) { free(wdst); return 0u; }

    int tmo_ms = (int)(timeout_s * 1000u);
    (void)WinHttpSetTimeouts(sess, 15000, 15000, tmo_ms, tmo_ms);
    DWORD redir_policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
    (void)WinHttpSetOption(sess, WINHTTP_OPTION_REDIRECT_POLICY, &redir_policy, sizeof(redir_policy));
    DWORD max_redir = 5u;
    (void)WinHttpSetOption(sess, WINHTTP_OPTION_MAX_HTTP_AUTOMATIC_REDIRECTS, &max_redir, sizeof(max_redir));

    HINTERNET conn = WinHttpConnect(sess, host, uc.nPort ? uc.nPort : INTERNET_DEFAULT_HTTPS_PORT, 0);
    HINTERNET req = conn ? WinHttpOpenRequest(conn, L"GET", path, NULL, WINHTTP_NO_REFERER,
                                              WINHTTP_DEFAULT_ACCEPT_TYPES, WINHTTP_FLAG_SECURE) : NULL;
    uint64_t ok = 0u;
    HANDLE hf = INVALID_HANDLE_VALUE;
    if (req) {
        DWORD dis = WINHTTP_DISABLE_COOKIES;
        (void)WinHttpSetOption(req, WINHTTP_OPTION_DISABLE_FEATURE, &dis, sizeof(dis));
        if (WinHttpSendRequest(req, WINHTTP_NO_ADDITIONAL_HEADERS, 0, WINHTTP_NO_REQUEST_DATA, 0, 0, 0) &&
            WinHttpReceiveResponse(req, NULL)) {
            DWORD code = 0, csz = sizeof(code);
            if (WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                                    WINHTTP_HEADER_NAME_BY_INDEX, &code, &csz, WINHTTP_NO_HEADER_INDEX) &&
                code == 200u) {
                hf = CreateFileW(wdst, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
            }
        }
    }
    if (hf != INVALID_HANDLE_VALUE) {
        uint8_t *buf = (uint8_t *)malloc(65536u);
        uint64_t total = 0;
        bool stream_ok = (buf != NULL);
        while (stream_ok) {
            DWORD rd = 0;
            if (!WinHttpReadData(req, buf, 65536u, &rd)) { stream_ok = false; break; }
            if (rd == 0) break;
            if ((uint64_t)rd > max_bytes - total) { stream_ok = false; break; }
            DWORD wr = 0;
            if (!WriteFile(hf, buf, rd, &wr, NULL) || wr != rd) { stream_ok = false; break; }
            total += (uint64_t)rd;
        }
        free(buf);
        CloseHandle(hf);
        if (stream_ok && total > 0) ok = 1u;
        else (void)DeleteFileW(wdst);
    }
    if (req) WinHttpCloseHandle(req);
    if (conn) WinHttpCloseHandle(conn);
    WinHttpCloseHandle(sess);
    free(wdst);
    return ok;
}

// ---- Extraction via %SystemRoot%\System32\tar.exe ----

static bool run_system_tar_extract(const wchar_t *zip_path, const wchar_t *stage_dir, const char **err_out) {
    if (wcschr(zip_path, L'"') || wcschr(stage_dir, L'"')) {
        *err_out = "Invalid characters in update path";
        return false;
    }
    wchar_t sysdir[MAX_PATH];
    UINT sn = GetSystemDirectoryW(sysdir, MAX_PATH);
    if (sn == 0 || sn >= MAX_PATH) { *err_out = "Could not locate System32"; return false; }
    wchar_t *tar = hx_upd_join(sysdir, L"tar.exe");
    if (!tar) { *err_out = "Out of memory"; return false; }
    size_t cap = wcslen(tar) + wcslen(zip_path) + wcslen(stage_dir) + 64u;
    wchar_t *cmd = (wchar_t *)malloc(cap * sizeof(wchar_t));
    if (!cmd) { free(tar); *err_out = "Out of memory"; return false; }
    _snwprintf(cmd, cap, L"\"%ls\" -xf \"%ls\" -C \"%ls\"", tar, zip_path, stage_dir);

    STARTUPINFOW si = { .cb = (DWORD)sizeof(STARTUPINFOW) };
    PROCESS_INFORMATION pi = { 0 };
    BOOL spawned = CreateProcessW(tar, cmd, NULL, NULL, FALSE, CREATE_NO_WINDOW, NULL, stage_dir, &si, &pi);
    free(cmd);
    free(tar);
    if (!spawned) { *err_out = "Could not start archive extractor"; return false; }
    DWORD w = WaitForSingleObject(pi.hProcess, 60000u);
    DWORD exit_code = 1u;
    if (w == WAIT_OBJECT_0) {
        (void)GetExitCodeProcess(pi.hProcess, &exit_code);
    } else {
        (void)TerminateProcess(pi.hProcess, 1u);
    }
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    if (w != WAIT_OBJECT_0 || exit_code != 0u) {
        *err_out = "Failed extracting update archive";
        return false;
    }
    return true;
}

static bool verify_staged_tree(const wchar_t *stage_dir, const wchar_t *expected_ver, const char **err_out) {
    // Require exact single top-level directory blood-hex-windows-x86_64.
    wchar_t *pat = hx_upd_join(stage_dir, L"*");
    if (!pat) { *err_out = "Out of memory"; return false; }
    WIN32_FIND_DATAW fd;
    HANDLE hf = FindFirstFileW(pat, &fd);
    free(pat);
    if (hf == INVALID_HANDLE_VALUE) { *err_out = "Empty staged update"; return false; }
    uint32_t top_n = 0;
    bool top_ok = true;
    do {
        if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
        top_n++;
        if (wcscmp(fd.cFileName, HX_UPD_TOP_DIR_W) != 0 ||
            (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) == 0 ||
            hx_upd_is_reparse_attr(fd.dwFileAttributes)) {
            top_ok = false;
        }
    } while (FindNextFileW(hf, &fd));
    FindClose(hf);
    if (!top_ok || top_n != 1u) { *err_out = "Unexpected update archive layout"; return false; }

    wchar_t *pkg = hx_upd_join(stage_dir, HX_UPD_TOP_DIR_W);
    if (!pkg) { *err_out = "Out of memory"; return false; }
    uint64_t total = 0;
    bool ok = hx_upd_walk_pkg(pkg, 0u, &total, err_out);

    static const wchar_t *const kReq[] = {
        L"blood-hex.exe", L"blood-hex.com", L"hex_dsp.dll",
        L"resources\\icons\\ruby.png", L"resources\\shaders\\hex_hud.hlsl"
    };
    for (size_t i = 0; ok && i < sizeof(kReq) / sizeof(kReq[0]); i++) {
        wchar_t *p = hx_upd_join(pkg, kReq[i]);
        DWORD a = p ? GetFileAttributesW(p) : INVALID_FILE_ATTRIBUTES;
        free(p);
        if (a == INVALID_FILE_ATTRIBUTES || (a & FILE_ATTRIBUTE_DIRECTORY) != 0 || hx_upd_is_reparse_attr(a)) {
            *err_out = "Update archive missing required file";
            ok = false;
        }
    }
    // Verify Authenticode signatures before parsing VERSIONINFO on blood-hex.exe.
    for (size_t i = 0; ok && i < 3u; i++) {
        wchar_t *p = hx_upd_join(pkg, kHxUpdFirstParty[i]);
        if (!p) { *err_out = "Out of memory"; ok = false; break; }
        ok = hx_upd_verify_pe_sig(p, 0, err_out);
        free(p);
    }
    for (size_t i = 0; ok && i < 3u; i++) {
        wchar_t *p = hx_upd_join(pkg, kHxUpdAllowedCrt[i]);
        if (!p) { *err_out = "Out of memory"; ok = false; break; }
        DWORD a = GetFileAttributesW(p);
        if (a == INVALID_FILE_ATTRIBUTES) {
            if (GetLastError() != ERROR_FILE_NOT_FOUND) {
                *err_out = "Could not inspect bundled CRT DLL";
                ok = false;
            }
        } else if ((a & FILE_ATTRIBUTE_DIRECTORY) != 0 || hx_upd_is_reparse_attr(a)) {
            *err_out = "Invalid bundled CRT DLL";
            ok = false;
        } else {
            ok = hx_upd_verify_pe_sig(p, 1, err_out);
        }
        free(p);
    }
    if (ok) {
        wchar_t *exe = hx_upd_join(pkg, L"blood-hex.exe");
        if (!exe) { *err_out = "Out of memory"; ok = false; }
        else ok = hx_upd_check_exe_version(exe, expected_ver, err_out);
        free(exe);
    }
    free(pkg);
    return ok;
}

// Returns > 0 (bytes written to out = stage_dir) on success, < 0 (-err_len in out) on failure.
int64_t hex_mac_updater_stage(
    const uint8_t *zip_path, uint64_t zip_len,
    const uint8_t *install_dir, uint64_t dir_len,
    const uint8_t *sha256_hex, uint64_t sha_len,
    uint64_t expected_size,
    const uint8_t *expected_ver, uint64_t ver_len,
    uint8_t *out, uint64_t out_cap
) {
    if (!zip_path || zip_len == 0 || zip_len > HX_UPD_MAX_PATH_BYTES ||
        !install_dir || dir_len == 0 || dir_len > HX_UPD_MAX_PATH_BYTES ||
        !sha256_hex || sha_len != 64u ||
        !expected_ver || ver_len == 0 || ver_len > HX_UPD_MAX_VER_BYTES ||
        !out || out_cap == 0) {
        return write_err("Invalid staging arguments", out, out_cap);
    }
    wchar_t *wzip = hx_utf8_to_wide(zip_path, zip_len);
    wchar_t *wdir = hx_utf8_to_wide(install_dir, dir_len);
    wchar_t *wver = hx_utf8_to_wide(expected_ver, ver_len);
    if (!wzip || !wdir || !wver) {
        free(wzip); free(wdir); free(wver);
        return write_err("Invalid UTF-8 in staging arguments", out, out_cap);
    }
    if (!dir_replaceable_w(wdir)) {
        free(wzip); free(wdir); free(wver);
        return write_err("Install folder is not writable", out, out_cap);
    }
    const char *err = "Update verification failed";
    if (!hx_upd_verify_and_audit_zip(wzip, (const char *)sha256_hex, (size_t)sha_len, expected_size, &err)) {
        free(wzip); free(wdir); free(wver);
        return write_err(err, out, out_cap);
    }
    wchar_t rnd[17];
    if (!hx_upd_rand_hex16(rnd)) {
        free(wzip); free(wdir); free(wver);
        return write_err("Could not generate staging name", out, out_cap);
    }
    wchar_t sname[40];
    _snwprintf(sname, 40u, L"%ls%ls", HX_UPD_STAGE_PREFIX_W, rnd);
    wchar_t *stage = hx_upd_join(wdir, sname);
    if (!stage || !CreateDirectoryW(stage, NULL)) {
        free(stage); free(wzip); free(wdir); free(wver);
        return write_err("Could not create staging folder", out, out_cap);
    }
    bool ok = run_system_tar_extract(wzip, stage, &err) && verify_staged_tree(stage, wver, &err);
    free(wzip); free(wdir); free(wver);
    if (!ok) {
        (void)remove_tree_nofollow(stage, 0u);
        free(stage);
        return write_err(err, out, out_cap);
    }
    char *u8 = hx_wide_to_utf8(stage);
    size_t ulen = u8 ? strlen(u8) : 0u;
    if (!u8 || ulen == 0 || ulen > (size_t)out_cap) {
        free(u8);
        (void)remove_tree_nofollow(stage, 0u);
        free(stage);
        return write_err("Staging path too long", out, out_cap);
    }
    memcpy(out, u8, ulen);
    free(u8);
    free(stage);
    return (int64_t)ulen;
}

static bool is_direct_stage_child(const wchar_t *stage_dir, const wchar_t *install_dir) {
    const wchar_t *leaf = path_leaf_w(stage_dir);
    if (wcsncmp(leaf, HX_UPD_STAGE_PREFIX_W, wcslen(HX_UPD_STAGE_PREFIX_W)) != 0) return false;
    wchar_t *expect = hx_upd_join(install_dir, leaf);
    if (!expect) return false;
    bool eq = (_wcsicmp(expect, stage_dir) == 0);
    free(expect);
    return eq;
}

// Returns 0 on success, > 0 (backup dir len in out) if rollback failed, < 0 (-err_len in out) on error.
int64_t hex_mac_updater_apply(
    const uint8_t *stage_dir, uint64_t stage_len,
    const uint8_t *install_dir, uint64_t dir_len,
    uint8_t *out, uint64_t out_cap
) {
    if (!stage_dir || stage_len == 0 || stage_len > HX_UPD_MAX_PATH_BYTES ||
        !install_dir || dir_len == 0 || dir_len > HX_UPD_MAX_PATH_BYTES) {
        return write_err("Invalid apply arguments", out, out_cap);
    }
    wchar_t *wstage = hx_utf8_to_wide(stage_dir, stage_len);
    wchar_t *wdir = hx_utf8_to_wide(install_dir, dir_len);
    if (!wstage || !wdir || !dir_replaceable_w(wdir) || !is_direct_stage_child(wstage, wdir)) {
        free(wstage); free(wdir);
        return write_err("Invalid staging directory", out, out_cap);
    }
    DWORD sa = GetFileAttributesW(wstage);
    wchar_t *pkg = hx_upd_join(wstage, HX_UPD_TOP_DIR_W);
    DWORD pa = pkg ? GetFileAttributesW(pkg) : INVALID_FILE_ATTRIBUTES;
    if (sa == INVALID_FILE_ATTRIBUTES || hx_upd_is_reparse_attr(sa) ||
        pa == INVALID_FILE_ATTRIBUTES || (pa & FILE_ATTRIBUTE_DIRECTORY) == 0 || hx_upd_is_reparse_attr(pa)) {
        free(pkg); free(wstage); free(wdir);
        return write_err("Staged update missing", out, out_cap);
    }
    wchar_t rnd[17];
    if (!hx_upd_rand_hex16(rnd)) {
        free(pkg); free(wstage); free(wdir);
        return write_err("Could not create backup name", out, out_cap);
    }
    wchar_t oname[40];
    _snwprintf(oname, 40u, L"%ls%ls", HX_UPD_OLD_PREFIX_W, rnd);
    wchar_t *old_dir = hx_upd_join(wdir, oname);
    if (!old_dir || !CreateDirectoryW(old_dir, NULL)) {
        free(old_dir); free(pkg); free(wstage); free(wdir);
        return write_err("Could not create backup folder", out, out_cap);
    }

    // Re-check required staged entries before touching live files (e.g. AV quarantine after STAGED).
    static const struct { const wchar_t *name; bool is_dir; } kReqApply[4] = {
        { L"blood-hex.exe", false }, { L"blood-hex.com", false },
        { L"hex_dsp.dll", false },   { L"resources", true },
    };
    for (size_t i = 0; i < 4u; i++) {
        wchar_t *rp = hx_upd_join(pkg, kReqApply[i].name);
        DWORD a = rp ? GetFileAttributesW(rp) : INVALID_FILE_ATTRIBUTES;
        free(rp);
        bool dir_bit = (a != INVALID_FILE_ATTRIBUTES) && ((a & FILE_ATTRIBUTE_DIRECTORY) != 0);
        if (a == INVALID_FILE_ATTRIBUTES || hx_upd_is_reparse_attr(a) || dir_bit != kReqApply[i].is_dir) {
            (void)remove_tree_nofollow(old_dir, 0u);
            free(old_dir); free(pkg); free(wstage); free(wdir);
            return write_err("Staged update is incomplete", out, out_cap);
        }
    }

    bool moved_old[7] = { false };
    bool moved_new[7] = { false };
    bool ok = true;
    // Phase 1: rename existing managed entries aside (NTFS allows renaming running EXEs/DLLs).
    for (size_t i = 0; i < 7u; i++) {
        wchar_t *cur = hx_upd_join(wdir, kHxUpdManaged[i]);
        wchar_t *bak = hx_upd_join(old_dir, kHxUpdManaged[i]);
        if (!cur || !bak) { free(cur); free(bak); ok = false; break; }
        DWORD a = GetFileAttributesW(cur);
        if (a == INVALID_FILE_ATTRIBUTES) {
            if (GetLastError() != ERROR_FILE_NOT_FOUND) { free(cur); free(bak); ok = false; break; }
        } else {
            if (hx_upd_is_reparse_attr(a) || !move_retry(cur, bak)) {
                free(cur); free(bak); ok = false; break;
            }
            moved_old[i] = true;
        }
        free(cur); free(bak);
    }
    // Phase 2: move staged entries into place (same volume -> atomic rename).
    for (size_t i = 0; ok && i < 7u; i++) {
        wchar_t *src = hx_upd_join(pkg, kHxUpdManaged[i]);
        wchar_t *dst = hx_upd_join(wdir, kHxUpdManaged[i]);
        if (!src || !dst) { free(src); free(dst); ok = false; break; }
        DWORD a = GetFileAttributesW(src);
        if (a == INVALID_FILE_ATTRIBUTES) {
            bool required = (i < 3u || i == 6u);
            if (required || GetLastError() != ERROR_FILE_NOT_FOUND) {
                free(src); free(dst); ok = false; break;
            }
        } else {
            if (hx_upd_is_reparse_attr(a) || !move_retry(src, dst)) {
                free(src); free(dst); ok = false; break;
            }
            moved_new[i] = true;
        }
        free(src); free(dst);
    }

    if (!ok) {
        bool rb_ok = true;
        for (size_t i = 0; i < 7u; i++) {
            if (!moved_new[i]) continue;
            wchar_t *dst = hx_upd_join(wdir, kHxUpdManaged[i]);
            wchar_t *src = hx_upd_join(pkg, kHxUpdManaged[i]);
            if (!dst || !src || !move_retry(dst, src)) rb_ok = false;
            free(dst); free(src);
        }
        for (size_t i = 0; i < 7u; i++) {
            if (!moved_old[i]) continue;
            wchar_t *bak = hx_upd_join(old_dir, kHxUpdManaged[i]);
            wchar_t *cur = hx_upd_join(wdir, kHxUpdManaged[i]);
            if (!bak || !cur || !move_retry(bak, cur)) rb_ok = false;
            free(bak); free(cur);
        }
        int64_t rc;
        if (!rb_ok) {
            uint64_t n = (out && out_cap > 0) ? hx_wide_to_utf8_out(old_dir, out, out_cap) : 0u;
            rc = n > 0 ? (int64_t)n : 1;
        } else {
            (void)remove_tree_nofollow(old_dir, 0u);
            rc = write_err("Could not replace app files", out, out_cap);
        }
        free(old_dir); free(pkg); free(wstage); free(wdir);
        return rc;
    }

    (void)remove_tree_nofollow(wstage, 0u);
    // Best-effort cleanup; locked running PEs are removed on the next launch.
    (void)remove_tree_nofollow(old_dir, 0u);
    free(old_dir); free(pkg); free(wstage); free(wdir);
    return 0;
}

uint64_t hex_mac_updater_discard(const uint8_t *stage_dir, uint64_t stage_len) {
    if (!stage_dir || stage_len == 0 || stage_len > HX_UPD_MAX_PATH_BYTES) return 0u;
    wchar_t *w = hx_utf8_to_wide(stage_dir, stage_len);
    if (!w || !is_valid_win_abs_dir(w)) { free(w); return 0u; }
    const wchar_t *leaf = path_leaf_w(w);
    if (wcsncmp(leaf, HX_UPD_STAGE_PREFIX_W, wcslen(HX_UPD_STAGE_PREFIX_W)) != 0) {
        free(w);
        return 0u;
    }
    DWORD a = GetFileAttributesW(w);
    if (a == INVALID_FILE_ATTRIBUTES) { free(w); return 1u; }
    if (hx_upd_is_reparse_attr(a) || (a & FILE_ATTRIBUTE_DIRECTORY) == 0) { free(w); return 0u; }
    bool ok = remove_tree_nofollow(w, 0u);
    free(w);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_updater_cleanup(const uint8_t *install_dir, uint64_t dir_len) {
    if (!install_dir || dir_len == 0 || dir_len > HX_UPD_MAX_PATH_BYTES) return 0u;
    wchar_t *wdir = hx_utf8_to_wide(install_dir, dir_len);
    if (!wdir || !is_valid_win_abs_dir(wdir) || is_under_windows_dir(wdir)) { free(wdir); return 0u; }
    DWORD da = GetFileAttributesW(wdir);
    if (da == INVALID_FILE_ATTRIBUTES || (da & FILE_ATTRIBUTE_DIRECTORY) == 0 || hx_upd_is_reparse_attr(da)) {
        free(wdir);
        return 0u;
    }
    wchar_t *pat = hx_upd_join(wdir, L".hex-*");
    if (!pat) { free(wdir); return 0u; }
    WIN32_FIND_DATAW fd;
    HANDLE hf = FindFirstFileW(pat, &fd);
    free(pat);
    uint64_t removed = 0u;
    if (hf != INVALID_HANDLE_VALUE) {
        size_t sl = wcslen(HX_UPD_STAGE_PREFIX_W);
        size_t ol = wcslen(HX_UPD_OLD_PREFIX_W);
        do {
            if ((fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) == 0) continue;
            if (hx_upd_is_reparse_attr(fd.dwFileAttributes)) continue;
            if (wcsncmp(fd.cFileName, HX_UPD_STAGE_PREFIX_W, sl) != 0 &&
                wcsncmp(fd.cFileName, HX_UPD_OLD_PREFIX_W, ol) != 0) {
                continue;
            }
            wchar_t *child = hx_upd_join(wdir, fd.cFileName);
            if (child) {
                if (remove_tree_nofollow(child, 0u)) removed++;
                free(child);
            }
        } while (FindNextFileW(hf, &fd));
        FindClose(hf);
    }
    free(wdir);
    return removed;
}

uint64_t hex_mac_win_relaunch_dir(const uint8_t *install_dir, uint64_t dir_len) {
    if (!install_dir || dir_len == 0 || dir_len > HX_UPD_MAX_PATH_BYTES) return 0u;
    wchar_t *wdir = hx_utf8_to_wide(install_dir, dir_len);
    if (!wdir || !is_valid_win_abs_dir(wdir) || is_under_windows_dir(wdir)) { free(wdir); return 0u; }
    wchar_t *wexe = hx_upd_join(wdir, L"blood-hex.exe");
    free(wdir);
    if (!wexe) return 0u;
    DWORD ea = GetFileAttributesW(wexe);
    if (ea == INVALID_FILE_ATTRIBUTES || (ea & FILE_ATTRIBUTE_DIRECTORY) != 0 || hx_upd_is_reparse_attr(ea)) {
        free(wexe);
        return 0u;
    }
    char *u8 = hx_wide_to_utf8(wexe);
    free(wexe);
    if (!u8) return 0u;
    wchar_t pid_buf[32];
    _snwprintf(pid_buf, 32u, L"%lu", (unsigned long)GetCurrentProcessId());
    (void)SetEnvironmentVariableW(L"HEX_RELAUNCH_WAIT_PID", pid_buf);
    uint64_t ok = hex_mac_win_relaunch((const uint8_t *)u8, (uint64_t)strlen(u8), NULL, 0u);
    (void)SetEnvironmentVariableW(L"HEX_RELAUNCH_WAIT_PID", NULL);
    free(u8);
    return ok;
}