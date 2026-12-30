#ifndef HEX_UPDATER_WIN_VERIFY_H
#define HEX_UPDATER_WIN_VERIFY_H

// Windows updater verification helpers: CNG SHA-256 + CSPRNG, pre-extract ZIP32
// central-directory audit, post-extract PE allowlist + reparse-point walk,
// VERSIONINFO check, and WinVerifyTrust Authenticode signer pinning.
// Included only by updater_win.c (and test_updater_win.c under HEX_TEST_WHITEBOX).

#include "win_util.h"
#include <bcrypt.h>
#include <wincrypt.h>
#include <wintrust.h>
#include <softpub.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define HX_UPD_MAX_ARCHIVE_BYTES  (200uLL * 1024uLL * 1024uLL)
#define HX_UPD_MAX_EXPANDED_BYTES (512uLL * 1024uLL * 1024uLL)
#define HX_UPD_MAX_ZIP_ENTRIES    4096u
#define HX_UPD_MAX_DEPTH          32u
#define HX_UPD_TOP_DIR_A          "blood-hex-windows-x86_64/"
#define HX_UPD_TOP_DIR_W          L"blood-hex-windows-x86_64"
#define HX_UPD_STAGE_PREFIX_W     L".hex-stage-"
#define HX_UPD_OLD_PREFIX_W       L".hex-old-"

static const wchar_t *const kHxUpdFirstParty[3] = {
    L"blood-hex.exe", L"blood-hex.com", L"hex_dsp.dll"
};
static const wchar_t *const kHxUpdAllowedCrt[3] = {
    L"vcruntime140.dll", L"vcruntime140_1.dll", L"msvcp140.dll"
};
static const wchar_t *const kHxUpdManaged[7] = {
    L"blood-hex.exe", L"blood-hex.com", L"hex_dsp.dll",
    L"vcruntime140.dll", L"vcruntime140_1.dll", L"msvcp140.dll",
    L"resources"
};
static const wchar_t *const kHxUpdPeExts[] = {
    L".exe", L".com", L".dll", L".sys", L".ocx", L".scr", L".cpl", L".drv", L".efi",
    L".msi", L".msix", L".cab", L".cat", L".ps1", L".bat", L".cmd", L".vbs", L".lnk"
};

static bool hx_upd_rand_hex16(wchar_t out[17]) {
    uint8_t raw[8] = { 0 };
    if (BCryptGenRandom(NULL, raw, (ULONG)sizeof(raw), BCRYPT_USE_SYSTEM_PREFERRED_RNG) != 0) {
        return false;
    }
    static const wchar_t kHex[] = L"0123456789abcdef";
    for (size_t i = 0; i < 8u; i++) {
        out[i * 2u] = kHex[(raw[i] >> 4) & 0xFu];
        out[i * 2u + 1u] = kHex[raw[i] & 0xFu];
    }
    out[16] = L'\0';
    return true;
}

static wchar_t *hx_upd_join(const wchar_t *dir, const wchar_t *leaf) {
    if (!dir || !leaf) return NULL;
    size_t dl = wcslen(dir), ll = wcslen(leaf);
    bool need_sep = (dl > 0 && dir[dl - 1u] != L'\\' && dir[dl - 1u] != L'/');
    wchar_t *p = (wchar_t *)malloc((dl + (need_sep ? 1u : 0u) + ll + 1u) * sizeof(wchar_t));
    if (!p) return NULL;
    memcpy(p, dir, dl * sizeof(wchar_t));
    size_t pos = dl;
    if (need_sep) p[pos++] = L'\\';
    memcpy(p + pos, leaf, ll * sizeof(wchar_t));
    p[pos + ll] = L'\0';
    return p;
}

static bool hx_upd_is_reparse_attr(DWORD attr) {
    return attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
}

static bool hx_upd_in_list_ci(const wchar_t *s, const wchar_t *const *list, size_t n) {
    for (size_t i = 0; i < n; i++) {
        if (_wcsicmp(s, list[i]) == 0) return true;
    }
    return false;
}

static bool hx_upd_in_list_cs(const wchar_t *s, const wchar_t *const *list, size_t n) {
    for (size_t i = 0; i < n; i++) {
        if (wcscmp(s, list[i]) == 0) return true;
    }
    return false;
}

static uint16_t hx_upd_u16(const uint8_t *p) {
    return (uint16_t)((uint16_t)p[0] | ((uint16_t)p[1] << 8));
}

static uint32_t hx_upd_u32(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static bool hx_upd_valid_zip_name(const uint8_t *name, uint16_t len) {
    const size_t plen = sizeof(HX_UPD_TOP_DIR_A) - 1u;
    if (len < plen || len > 512u) return false;
    if (memcmp(name, HX_UPD_TOP_DIR_A, plen) != 0) return false;
    size_t seg_start = 0;
    for (size_t i = 0; i < (size_t)len; i++) {
        uint8_t b = name[i];
        if (b < 0x20u || b == 0x7Fu || b == '\\' || b == ':' || b == '"' ||
            b == '<' || b == '>' || b == '|' || b == '?' || b == '*') {
            return false;
        }
        if (b == '/') {
            size_t slen = i - seg_start;
            if (slen == 0) return false;
            if ((slen == 1u && name[seg_start] == '.') ||
                (slen == 2u && name[seg_start] == '.' && name[seg_start + 1u] == '.')) {
                return false;
            }
            seg_start = i + 1u;
        }
    }
    size_t tail = (size_t)len - seg_start;
    if ((tail == 1u && name[seg_start] == '.') ||
        (tail == 2u && name[seg_start] == '.' && name[seg_start + 1u] == '.')) {
        return false;
    }
    return true;
}

// Allow only benign timestamp/UID extra fields (never 0x0001 ZIP64 or 0x7075 Unicode Path).
static bool hx_upd_valid_zip_extra(const uint8_t *extra, uint16_t elen) {
    size_t p = 0;
    while (p < (size_t)elen) {
        if (p + 4u > (size_t)elen) return false;
        uint16_t id = hx_upd_u16(extra + p);
        uint16_t sz = hx_upd_u16(extra + p + 2u);
        if (id != 0x5455u && id != 0x5855u && id != 0x7855u && id != 0x7875u && id != 0x000Au) {
            return false;
        }
        if (p + 4u + (size_t)sz > (size_t)elen) return false;
        p += 4u + (size_t)sz;
    }
    return true;
}

static uint8_t hx_upd_ascii_lower(uint8_t b) {
    return (b >= 'A' && b <= 'Z') ? (uint8_t)(b + ('a' - 'A')) : b;
}

static bool hx_upd_name_eq_ci(const uint8_t *a, size_t al, const uint8_t *b, size_t bl) {
    if (al != bl) return false;
    for (size_t i = 0; i < al; i++) {
        if (hx_upd_ascii_lower(a[i]) != hx_upd_ascii_lower(b[i])) return false;
    }
    return true;
}

typedef struct {
    const uint8_t *name;
    uint16_t       len; // trailing '/' stripped
    bool           is_dir;
    uint64_t       hash;
} HxZipSeen;

// Audits a single-disk ZIP32 archive before invoking System32\tar.exe (mirrors vendor/release/src/zip.blood):
// requires PK\x03\x04 at offset 0 and contiguous LFH coverage of [0, cd_off) (blocks polyglots),
// allowlists extra fields, matches LFH/CD metadata (incl. data descriptors), and rejects
// duplicate/case-colliding names and file-as-parent collisions.
static bool hx_upd_audit_zip_bytes(const uint8_t *data, size_t len, const char **err_out) {
    if (!data || len < 22u || (uint64_t)len > HX_UPD_MAX_ARCHIVE_BYTES) {
        *err_out = "Invalid update archive size";
        return false;
    }
    if (hx_upd_u32(data) != 0x04034b50u) {
        *err_out = "Update archive must start with ZIP header";
        return false;
    }
    size_t min_eocd = len > 65557u ? len - 65557u : 0u;
    size_t eocd = len - 22u;
    bool found = false;
    for (;;) {
        if (hx_upd_u32(data + eocd) == 0x06054b50u &&
            eocd + 22u + (size_t)hx_upd_u16(data + eocd + 20u) == len) {
            found = true;
            break;
        }
        if (eocd == min_eocd) break;
        eocd--;
    }
    if (!found) { *err_out = "Malformed update archive"; return false; }
    uint16_t disk = hx_upd_u16(data + eocd + 4u);
    uint16_t cd_disk = hx_upd_u16(data + eocd + 6u);
    uint16_t cnt_disk = hx_upd_u16(data + eocd + 8u);
    uint16_t cnt = hx_upd_u16(data + eocd + 10u);
    uint32_t cd_size = hx_upd_u32(data + eocd + 12u);
    uint32_t cd_off = hx_upd_u32(data + eocd + 16u);
    if (disk != 0 || cd_disk != 0 || cnt_disk != cnt || cnt == 0 ||
        cnt > HX_UPD_MAX_ZIP_ENTRIES || cnt == 0xFFFFu ||
        cd_size == 0xFFFFFFFFu || cd_off == 0xFFFFFFFFu ||
        (uint64_t)cd_off + (uint64_t)cd_size != (uint64_t)eocd) {
        *err_out = "Unsupported update archive directory";
        return false;
    }
    HxZipSeen *seen = (HxZipSeen *)calloc((size_t)cnt, sizeof(HxZipSeen));
    if (!seen) { *err_out = "Out of memory"; return false; }
    size_t pos = (size_t)cd_off;
    size_t expect_off = 0u;
    uint64_t total_uncomp = 0;
    bool ok = false;
    for (uint16_t i = 0; i < cnt; i++) {
        if (pos + 46u > eocd || hx_upd_u32(data + pos) != 0x02014b50u ||
            hx_upd_u16(data + pos + 34u) != 0u) {
            *err_out = "Corrupt update archive entry"; goto done;
        }
        uint16_t ver_made = hx_upd_u16(data + pos + 4u);
        uint16_t flags = hx_upd_u16(data + pos + 8u);
        uint16_t method = hx_upd_u16(data + pos + 10u);
        uint32_t crc = hx_upd_u32(data + pos + 16u);
        uint32_t comp_sz = hx_upd_u32(data + pos + 20u);
        uint32_t uncomp_sz = hx_upd_u32(data + pos + 24u);
        uint16_t nlen = hx_upd_u16(data + pos + 28u);
        uint16_t elen = hx_upd_u16(data + pos + 30u);
        uint16_t clen = hx_upd_u16(data + pos + 32u);
        uint32_t ext_attr = hx_upd_u32(data + pos + 38u);
        uint32_t lfh_off = hx_upd_u32(data + pos + 42u);
        if ((flags & 0xF7F1u) != 0u) {
            *err_out = "Unsupported or encrypted archive flags"; goto done;
        }
        if (method != 0u && method != 8u) {
            *err_out = "Unsupported archive compression"; goto done;
        }
        if (comp_sz == 0xFFFFFFFFu || uncomp_sz == 0xFFFFFFFFu || lfh_off == 0xFFFFFFFFu) {
            *err_out = "ZIP64 update archive rejected"; goto done;
        }
        if ((size_t)lfh_off != expect_off) {
            *err_out = "Non-contiguous update archive"; goto done;
        }
        if ((ext_attr & FILE_ATTRIBUTE_REPARSE_POINT) != 0) {
            *err_out = "Archive symlink rejected"; goto done;
        }
        if (pos + 46u + (size_t)nlen + (size_t)elen + (size_t)clen > eocd) {
            *err_out = "Truncated archive entry"; goto done;
        }
        const uint8_t *name = data + pos + 46u;
        if (!hx_upd_valid_zip_name(name, nlen)) {
            *err_out = "Unsafe path in update archive"; goto done;
        }
        if (!hx_upd_valid_zip_extra(name + nlen, elen)) {
            *err_out = "Disallowed archive extra field"; goto done;
        }
        bool is_dir = (name[nlen - 1u] == '/');
        if ((is_dir && uncomp_sz != 0u) || (method == 0u && comp_sz != uncomp_sz)) {
            *err_out = "Inconsistent archive entry size"; goto done;
        }
        uint8_t host_os = (uint8_t)(ver_made >> 8);
        if (host_os == 3u || host_os == 19u) {
            uint32_t mode = (ext_attr >> 16) & 0xF000u;
            if (mode != 0u && mode != 0x8000u && mode != 0x4000u) {
                *err_out = "Archive special file rejected"; goto done;
            }
            if (mode != 0u && ((mode == 0x4000u) != is_dir)) {
                *err_out = "Mismatched archive entry type"; goto done;
            }
        }
        // Reject duplicate / case-colliding names and file-as-parent collisions.
        uint16_t norm_len = is_dir ? (uint16_t)(nlen - 1u) : nlen;
        uint64_t h = 0xCBF29CE484222325uLL;
        for (uint16_t k = 0; k < norm_len; k++) {
            h ^= (uint64_t)hx_upd_ascii_lower(name[k]);
            h *= 0x100000001B3uLL;
        }
        for (uint16_t j = 0; j < i; j++) {
            if (seen[j].hash == h && hx_upd_name_eq_ci(seen[j].name, seen[j].len, name, norm_len)) {
                *err_out = "Duplicate path in update archive"; goto done;
            }
            if (!seen[j].is_dir && seen[j].len < norm_len && name[seen[j].len] == '/' &&
                hx_upd_name_eq_ci(seen[j].name, seen[j].len, name, seen[j].len)) {
                *err_out = "Conflicting path in update archive"; goto done;
            }
            if (!is_dir && norm_len < seen[j].len && seen[j].name[norm_len] == '/' &&
                hx_upd_name_eq_ci(name, norm_len, seen[j].name, norm_len)) {
                *err_out = "Conflicting path in update archive"; goto done;
            }
        }
        seen[i] = (HxZipSeen){ .name = name, .len = norm_len, .is_dir = is_dir, .hash = h };

        // Validate matching LFH and advance contiguous offset (including data descriptor).
        if (expect_off + 30u > (size_t)cd_off || hx_upd_u32(data + expect_off) != 0x04034b50u ||
            hx_upd_u16(data + expect_off + 6u) != flags ||
            hx_upd_u16(data + expect_off + 8u) != method) {
            *err_out = "Corrupt archive local header"; goto done;
        }
        uint16_t lnlen = hx_upd_u16(data + expect_off + 26u);
        uint16_t lelen = hx_upd_u16(data + expect_off + 28u);
        uint64_t body = (uint64_t)expect_off + 30u + (uint64_t)lnlen + (uint64_t)lelen;
        uint64_t next_off = body + (uint64_t)comp_sz;
        if (lnlen != nlen || next_off > (uint64_t)cd_off ||
            memcmp(data + expect_off + 30u, name, nlen) != 0 ||
            !hx_upd_valid_zip_extra(data + expect_off + 30u + lnlen, lelen)) {
            *err_out = "Mismatched archive local header"; goto done;
        }
        uint32_t lcrc = hx_upd_u32(data + expect_off + 14u);
        uint32_t lcomp = hx_upd_u32(data + expect_off + 18u);
        uint32_t luncomp = hx_upd_u32(data + expect_off + 22u);
        if ((flags & 0x0008u) == 0u) {
            if (lcrc != crc || lcomp != comp_sz || luncomp != uncomp_sz) {
                *err_out = "Mismatched archive entry sizes"; goto done;
            }
        } else {
            if ((lcrc != 0u && lcrc != crc) || (lcomp != 0u && lcomp != comp_sz) ||
                (luncomp != 0u && luncomp != uncomp_sz)) {
                *err_out = "Mismatched archive entry sizes"; goto done;
            }
            if (next_off + 4u <= (uint64_t)cd_off && hx_upd_u32(data + next_off) == 0x08074b50u) {
                next_off += 4u;
            }
            if (next_off + 12u > (uint64_t)cd_off ||
                hx_upd_u32(data + next_off) != crc ||
                hx_upd_u32(data + next_off + 4u) != comp_sz ||
                hx_upd_u32(data + next_off + 8u) != uncomp_sz) {
                *err_out = "Mismatched archive data descriptor"; goto done;
            }
            next_off += 12u;
        }
        if ((uint64_t)uncomp_sz > HX_UPD_MAX_EXPANDED_BYTES - total_uncomp) {
            *err_out = "Update archive expands too large"; goto done;
        }
        total_uncomp += (uint64_t)uncomp_sz;
        expect_off = (size_t)next_off;
        pos += 46u + (size_t)nlen + (size_t)elen + (size_t)clen;
    }
    if (pos != eocd || expect_off != (size_t)cd_off) {
        *err_out = "Trailing archive bytes"; goto done;
    }
    ok = true;
done:
    free(seen);
    return ok;
}

static bool hx_upd_parse_hex64(const char *hex, size_t len, uint8_t out[32]) {
    if (!hex || len != 64u) return false;
    for (size_t i = 0; i < 32u; i++) {
        uint8_t hi = 0, lo = 0;
        for (int k = 0; k < 2; k++) {
            char c = hex[i * 2u + (size_t)k];
            uint8_t v = 0;
            if (c >= '0' && c <= '9') v = (uint8_t)(c - '0');
            else if (c >= 'a' && c <= 'f') v = (uint8_t)(10 + c - 'a');
            else return false;
            if (k == 0) hi = v; else lo = v;
        }
        out[i] = (uint8_t)((hi << 4) | lo);
    }
    return true;
}

// Reads zip_path (rejecting reparse points), checks exact size + SHA-256 (constant-time),
// and audits its ZIP32 central directory.
static inline bool hx_upd_verify_and_audit_zip(
    const wchar_t *zip_path, const char *sha_hex, size_t sha_len,
    uint64_t expected_size, const char **err_out
) {
    uint8_t want[32];
    if (!hx_upd_parse_hex64(sha_hex, sha_len, want)) {
        *err_out = "Invalid expected SHA-256";
        return false;
    }
    if (expected_size < 22u || expected_size > HX_UPD_MAX_ARCHIVE_BYTES) {
        *err_out = "Invalid expected archive size";
        return false;
    }
    HANDLE h = CreateFileW(zip_path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING,
                           FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN, NULL);
    if (h == INVALID_HANDLE_VALUE) { *err_out = "Could not open downloaded update"; return false; }
    BY_HANDLE_FILE_INFORMATION fi;
    if (!GetFileInformationByHandle(h, &fi) || hx_upd_is_reparse_attr(fi.dwFileAttributes)) {
        CloseHandle(h);
        *err_out = "Refused non-regular update file";
        return false;
    }
    uint64_t fsz = ((uint64_t)fi.nFileSizeHigh << 32) | (uint64_t)fi.nFileSizeLow;
    if (fsz != expected_size) {
        CloseHandle(h);
        *err_out = "Downloaded update size mismatch";
        return false;
    }
    uint8_t *buf = (uint8_t *)malloc((size_t)fsz);
    if (!buf) { CloseHandle(h); *err_out = "Out of memory verifying update"; return false; }
    size_t got = 0;
    while (got < (size_t)fsz) {
        DWORD chunk = (DWORD)(((size_t)fsz - got) > (1u << 20) ? (1u << 20) : ((size_t)fsz - got));
        DWORD rd = 0;
        if (!ReadFile(h, buf + got, chunk, &rd, NULL) || rd == 0) {
            free(buf); CloseHandle(h);
            *err_out = "Failed reading downloaded update";
            return false;
        }
        got += (size_t)rd;
    }
    CloseHandle(h);

    BCRYPT_ALG_HANDLE alg = NULL;
    uint8_t digest[32] = { 0 };
    bool hash_ok = false;
    if (BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, NULL, 0) == 0) {
        if (BCryptHash(alg, NULL, 0, buf, (ULONG)fsz, digest, (ULONG)sizeof(digest)) == 0) {
            hash_ok = true;
        }
        (void)BCryptCloseAlgorithmProvider(alg, 0);
    }
    if (!hash_ok) { free(buf); *err_out = "SHA-256 computation failed"; return false; }
    uint8_t diff = 0;
    for (size_t i = 0; i < 32u; i++) diff |= (uint8_t)(digest[i] ^ want[i]);
    if (diff != 0) { free(buf); *err_out = "Update SHA-256 mismatch"; return false; }

    bool zip_ok = hx_upd_audit_zip_bytes(buf, (size_t)fsz, err_out);
    free(buf);
    return zip_ok;
}

static bool hx_upd_has_mz_magic(const wchar_t *path) {
    HANDLE h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING,
                           FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (h == INVALID_HANDLE_VALUE) return true; // fail closed
    uint8_t hdr[2] = { 0, 0 };
    DWORD rd = 0;
    BOOL ok = ReadFile(h, hdr, 2u, &rd, NULL);
    CloseHandle(h);
    if (!ok) return true;
    return rd == 2u && hdr[0] == 'M' && hdr[1] == 'Z';
}

static bool hx_upd_walk_pkg(const wchar_t *dir, uint32_t depth, uint64_t *total_bytes, const char **err_out) {
    if (depth > HX_UPD_MAX_DEPTH) { *err_out = "Update directory too deep"; return false; }
    wchar_t *pat = hx_upd_join(dir, L"*");
    if (!pat) { *err_out = "Out of memory"; return false; }
    WIN32_FIND_DATAW fd;
    HANDLE hf = FindFirstFileW(pat, &fd);
    free(pat);
    if (hf == INVALID_HANDLE_VALUE) { *err_out = "Could not scan staged update"; return false; }
    bool ok = true;
    do {
        if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
        if (hx_upd_is_reparse_attr(fd.dwFileAttributes)) {
            *err_out = "Disallowed symlink in update";
            ok = false;
            break;
        }
        wchar_t *full = hx_upd_join(dir, fd.cFileName);
        if (!full) { *err_out = "Out of memory"; ok = false; break; }
        bool is_dir = (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
        if (depth == 0u && !hx_upd_in_list_cs(fd.cFileName, kHxUpdManaged, 7u)) {
            *err_out = "Unexpected top-level file in update";
            free(full); ok = false; break;
        }
        if (is_dir) {
            if (depth == 0u && wcscmp(fd.cFileName, L"resources") != 0) {
                *err_out = "Unexpected directory in update";
                free(full); ok = false; break;
            }
            ok = hx_upd_walk_pkg(full, depth + 1u, total_bytes, err_out);
            free(full);
            if (!ok) break;
        } else {
            uint64_t sz = ((uint64_t)fd.nFileSizeHigh << 32) | (uint64_t)fd.nFileSizeLow;
            if (sz > HX_UPD_MAX_EXPANDED_BYTES - *total_bytes) {
                *err_out = "Staged update exceeds size limit";
                free(full); ok = false; break;
            }
            *total_bytes += sz;
            const wchar_t *ext = wcsrchr(fd.cFileName, L'.');
            bool pe_ext = ext && hx_upd_in_list_ci(ext, kHxUpdPeExts, sizeof(kHxUpdPeExts) / sizeof(kHxUpdPeExts[0]));
            bool allowed_pe = (depth == 0u) &&
                (hx_upd_in_list_cs(fd.cFileName, kHxUpdFirstParty, 3u) ||
                 hx_upd_in_list_cs(fd.cFileName, kHxUpdAllowedCrt, 3u));
            if ((pe_ext || hx_upd_has_mz_magic(full)) && !allowed_pe) {
                *err_out = "Disallowed executable in update";
                free(full); ok = false; break;
            }
            free(full);
        }
    } while (FindNextFileW(hf, &fd));
    FindClose(hf);
    return ok;
}

static bool hx_upd_cert_attr(PCCERT_CONTEXT cert, DWORD flags, LPCSTR oid, wchar_t *buf, DWORD cap) {
    if (!cert || !buf || cap == 0) return false;
    buf[0] = L'\0';
    DWORD n = CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, flags, (void *)oid, buf, cap);
    return n > 1u && n <= cap;
}

// kind == 0: first-party Anomaly Innovations PE (Azure Artifact Signing + RFC 3161 timestamp).
// kind == 1: bundled Microsoft MSVC CRT DLL (matches .github/workflows/release.yml).
static bool hx_upd_verify_pe_sig(const wchar_t *path, int kind, const char **err_out) {
    WINTRUST_FILE_INFO fi = {
        .cbStruct = (DWORD)sizeof(WINTRUST_FILE_INFO),
        .pcwszFilePath = path,
    };
    WINTRUST_DATA wtd = {
        .cbStruct = (DWORD)sizeof(WINTRUST_DATA),
        .dwUIChoice = WTD_UI_NONE,
        .fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN,
        .dwUnionChoice = WTD_CHOICE_FILE,
        .pFile = &fi,
        .dwStateAction = WTD_STATEACTION_VERIFY,
        .dwProvFlags = WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT | WTD_DISABLE_MD2_MD4,
    };
    GUID action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    LONG status = WinVerifyTrust((HWND)INVALID_HANDLE_VALUE, &action, &wtd);
    bool ok = false;
    if (status == ERROR_SUCCESS && wtd.hWVTStateData != NULL) {
        CRYPT_PROVIDER_DATA *prov = WTHelperProvDataFromStateData(wtd.hWVTStateData);
        CRYPT_PROVIDER_SGNR *sgnr = prov ? WTHelperGetProvSignerFromChain(prov, 0, FALSE, 0) : NULL;
        CRYPT_PROVIDER_CERT *pcert = sgnr ? WTHelperGetProvCertFromChain(sgnr, 0) : NULL;
        PCCERT_CONTEXT cert = pcert ? pcert->pCert : NULL;
        wchar_t s_cn[256], s_o[256], s_c[32], i_cn[256], i_o[256];
        if (cert &&
            hx_upd_cert_attr(cert, 0, szOID_COMMON_NAME, s_cn, 256u) &&
            hx_upd_cert_attr(cert, 0, szOID_ORGANIZATION_NAME, s_o, 256u) &&
            hx_upd_cert_attr(cert, CERT_NAME_ISSUER_FLAG, szOID_COMMON_NAME, i_cn, 256u) &&
            hx_upd_cert_attr(cert, CERT_NAME_ISSUER_FLAG, szOID_ORGANIZATION_NAME, i_o, 256u)) {
            if (kind == 0) {
                bool has_c = hx_upd_cert_attr(cert, 0, szOID_COUNTRY_NAME, s_c, 32u);
                bool subj_ok = wcscmp(s_cn, L"Anomaly Innovations, Inc https://anoma.ly/") == 0 &&
                               wcscmp(s_o, L"Anomaly Innovations, Inc https://anoma.ly/") == 0 &&
                               has_c && wcscmp(s_c, L"US") == 0;
                bool iss_ok = wcscmp(i_o, L"Microsoft Corporation") == 0;
                bool ts_ok = sgnr->csCounterSigners > 0u;
                ok = subj_ok && iss_ok && ts_ok;
                if (!ok) *err_out = ts_ok ? "Untrusted update signer" : "Update signature missing timestamp";
            } else {
                bool ms_cs = wcscmp(s_cn, L"Microsoft Corporation") == 0 &&
                             wcsncmp(i_cn, L"Microsoft Code Signing PCA", 26u) == 0;
                bool ms_cp = wcscmp(s_cn, L"Microsoft Windows Software Compatibility Publisher") == 0 &&
                             wcsncmp(i_cn, L"Microsoft Windows Third Party Component CA", 42u) == 0;
                ok = wcscmp(s_o, L"Microsoft Corporation") == 0 &&
                     wcscmp(i_o, L"Microsoft Corporation") == 0 &&
                     (ms_cs || ms_cp);
                if (!ok) *err_out = "Untrusted CRT DLL signer";
            }
        } else {
            *err_out = "Could not read update certificate";
        }
    } else {
        *err_out = "Invalid Authenticode signature";
    }
    wtd.dwStateAction = WTD_STATEACTION_CLOSE;
    (void)WinVerifyTrust((HWND)INVALID_HANDLE_VALUE, &action, &wtd);
    return ok;
}

static inline bool hx_upd_check_exe_version(const wchar_t *exe_path, const wchar_t *expected_ver, const char **err_out) {
    DWORD handle = 0;
    DWORD sz = GetFileVersionInfoSizeW(exe_path, &handle);
    if (sz == 0 || sz > (16u * 1024u * 1024u)) { *err_out = "Missing update version info"; return false; }
    void *blob = malloc((size_t)sz);
    if (!blob) { *err_out = "Out of memory"; return false; }
    bool ok = false;
    if (GetFileVersionInfoW(exe_path, 0, sz, blob)) {
        struct { WORD lang; WORD cp; } *tr = NULL;
        UINT tlen = 0;
        if (VerQueryValueW(blob, L"\\VarFileInfo\\Translation", (LPVOID *)&tr, &tlen) &&
            tr && tlen >= sizeof(*tr)) {
            wchar_t sub[96];
            const wchar_t *val = NULL;
            UINT vlen = 0;
            _snwprintf(sub, 96u, L"\\StringFileInfo\\%04x%04x\\ProductVersion", tr[0].lang, tr[0].cp);
            if (!VerQueryValueW(blob, sub, (LPVOID *)&val, &vlen) || !val || vlen == 0) {
                val = NULL;
                vlen = 0;
                _snwprintf(sub, 96u, L"\\StringFileInfo\\%04x%04x\\FileVersion", tr[0].lang, tr[0].cp);
                if (!VerQueryValueW(blob, sub, (LPVOID *)&val, &vlen)) {
                    val = NULL;
                    vlen = 0;
                }
            }
            if (val && vlen > 0 && wcsnlen(val, vlen) < vlen && wcscmp(val, expected_ver) == 0) {
                ok = true;
            }
        }
    }
    free(blob);
    if (!ok) *err_out = "Update binary version mismatch";
    return ok;
}

#endif // HEX_UPDATER_WIN_VERIFY_H