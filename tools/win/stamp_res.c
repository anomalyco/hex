/*
 * stamp_res.c - Post-link Win32 PE resource stamper for Blood Hex.
 *
 * Blood 0.0.23 rejects .rc/.res in package.blood and auto-embeds default
 * RT_VERSION and RT_MANIFEST resources with no icon. This tool parses a
 * 32-bit .res file (rc.exe or llvm-rc.exe), removes prior entries of each
 * replaced managed type (RT_ICON, RT_GROUP_ICON, RT_VERSION, RT_MANIFEST)
 * across all languages while keeping unrelated resources intact, writes all
 * records, flushes dirty pages, and verifies the resulting image.
 *
 * Usage:
 *   stamp_res.exe [--verify] <target.exe> <compiled.res>
 *   stamp_res.exe --verify <target.exe>
 */

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif

#include <windows.h>

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define MAX_RES_BYTES (256u * 1024u * 1024u)
enum { RT_ICON_ID = 3, RT_GROUP_ICON_ID = 14, RT_VERSION_ID = 16, RT_MANIFEST_ID = 24 };
static const uint16_t k_managed[4] = { RT_ICON_ID, RT_GROUP_ICON_ID, RT_VERSION_ID, RT_MANIFEST_ID };
static const DWORD k_retry_ms[] = { 25, 50, 100, 150, 200, 300, 400 };
#define RETRY_COUNT (sizeof(k_retry_ms) / sizeof(k_retry_ms[0]))

typedef struct { bool is_ord; uint16_t ord; wchar_t *str; } ResId;
typedef struct { ResId type, name; uint16_t lang; uint32_t size; const uint8_t *data; } ResEntry;
typedef struct {
    ResEntry *items;
    size_t len, cap;
    uint16_t cur_type;
    bool failed;
    DWORD err;
} ResList;

static bool is_retryable(DWORD err) {
    return err == ERROR_SHARING_VIOLATION || err == ERROR_ACCESS_DENIED || err == ERROR_LOCK_VIOLATION;
}
static uint16_t rd16(const uint8_t *p) { return (uint16_t)(p[0] | ((uint16_t)p[1] << 8)); }
static uint32_t rd32(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
static LPCWSTR id_ptr(const ResId *id) { return id->is_ord ? MAKEINTRESOURCEW(id->ord) : id->str; }

static bool id_eq(const ResId *a, const ResId *b) {
    if (a->is_ord != b->is_ord) return false;
    return a->is_ord ? (a->ord == b->ord) : (_wcsicmp(a->str, b->str) == 0);
}

static void entry_free(ResEntry *e) {
    if (!e->type.is_ord) free(e->type.str);
    if (!e->name.is_ord) free(e->name.str);
    memset(e, 0, sizeof(*e));
}

static void list_free(ResList *l) {
    for (size_t i = 0; i < l->len; i++) entry_free(&l->items[i]);
    free(l->items);
    memset(l, 0, sizeof(*l));
}

static bool list_push(ResList *l, const ResEntry *e) {
    if (l->len == l->cap) {
        size_t ncap = l->cap ? l->cap * 2 : 16;
        ResEntry *ni = (ResEntry *)realloc(l->items, ncap * sizeof(*ni));
        if (!ni) return false;
        l->items = ni;
        l->cap = ncap;
    }
    l->items[l->len++] = *e;
    return true;
}

static bool list_has_key(const ResList *l, const ResEntry *k) {
    for (size_t i = 0; i < l->len; i++) {
        const ResEntry *r = &l->items[i];
        if (r->lang == k->lang && id_eq(&r->type, &k->type) && id_eq(&r->name, &k->name)) {
            return true;
        }
    }
    return false;
}

static bool read_file_all(const wchar_t *path, uint8_t **out_buf, size_t *out_len) {
    HANDLE hf = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL,
                            OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    if (hf == INVALID_HANDLE_VALUE) {
        fwprintf(stderr, L"stamp_res: cannot open '%ls' (err=%lu)\n", path, GetLastError());
        return false;
    }
    LARGE_INTEGER sz;
    if (!GetFileSizeEx(hf, &sz) || sz.QuadPart < 0 || (uint64_t)sz.QuadPart > MAX_RES_BYTES) {
        fwprintf(stderr, L"stamp_res: invalid or oversized .res '%ls'\n", path);
        CloseHandle(hf);
        return false;
    }
    size_t total = (size_t)sz.QuadPart;
    uint8_t *buf = (uint8_t *)malloc(total ? total : 1);
    if (!buf) { CloseHandle(hf); fwprintf(stderr, L"stamp_res: out of memory\n"); return false; }
    for (size_t got = 0; got < total; ) {
        DWORD want = (total - got > 0x1000000u) ? 0x1000000u : (DWORD)(total - got);
        DWORD n = 0;
        if (!ReadFile(hf, buf + got, want, &n, NULL) || n == 0) {
            fwprintf(stderr, L"stamp_res: read failed on '%ls' (err=%lu)\n", path, GetLastError());
            free(buf);
            CloseHandle(hf);
            return false;
        }
        got += n;
    }
    CloseHandle(hf);
    *out_buf = buf;
    *out_len = total;
    return true;
}

static bool parse_id(const uint8_t *buf, size_t *cur, size_t limit, ResId *out) {
    if (limit - *cur < 2) return false;
    uint16_t first = rd16(buf + *cur);
    if (first == 0xFFFFu) {
        if (limit - *cur < 4) return false;
        out->is_ord = true;
        out->ord = rd16(buf + *cur + 2);
        *cur += 4;
        return true;
    }
    if (first == 0) return false;
    for (size_t n = 0; limit - (*cur + n * 2) >= 2; n++) {
        if (rd16(buf + *cur + n * 2) != 0) continue;
        wchar_t *s = (wchar_t *)malloc((n + 1) * sizeof(wchar_t));
        if (!s) return false;
        for (size_t i = 0; i <= n; i++) s[i] = (wchar_t)rd16(buf + *cur + i * 2);
        out->is_ord = false;
        out->str = s;
        *cur += (n + 1) * 2;
        return true;
    }
    return false;
}

static bool parse_res(const uint8_t *buf, size_t len, ResList *out) {
    memset(out, 0, sizeof(*out));
    ResEntry rec;
    memset(&rec, 0, sizeof(rec));
    const wchar_t *why = NULL;
    size_t pos = 0;
    if (len < 32) { why = L"file shorter than 32-byte null header"; goto fail; }

    for (size_t idx = 0; pos < len; idx++) {
        if (len - pos < 8) { why = L"truncated record header"; goto fail; }
        uint32_t data_sz = rd32(buf + pos);
        uint32_t hdr_sz = rd32(buf + pos + 4);
        if (hdr_sz < 32 || (hdr_sz & 3u) != 0 || (size_t)hdr_sz > len - pos) {
            why = L"invalid HeaderSize";
            goto fail;
        }
        size_t hdr_end = pos + (size_t)hdr_sz;
        if ((size_t)data_sz > len - hdr_end) { why = L"truncated resource payload"; goto fail; }

        size_t cur = pos + 8;
        if (!parse_id(buf, &cur, hdr_end, &rec.type) ||
            !parse_id(buf, &cur, hdr_end, &rec.name)) {
            why = L"malformed TYPE or NAME";
            goto fail;
        }
        size_t pad = (4u - (cur & 3u)) & 3u;
        if (hdr_end - cur < pad || hdr_end - (cur + pad) != 16) {
            why = L"malformed fixed RESOURCEHEADER fields";
            goto fail;
        }
        cur += pad;
        uint32_t data_ver = rd32(buf + cur);
        uint16_t mem_flags = rd16(buf + cur + 4);
        uint16_t lang = rd16(buf + cur + 6);
        uint32_t ver = rd32(buf + cur + 8);
        uint32_t chars = rd32(buf + cur + 12);

        if (idx == 0) {
            bool ok = data_sz == 0 && hdr_sz == 32 && rec.type.is_ord && rec.type.ord == 0 &&
                      rec.name.is_ord && rec.name.ord == 0 && data_ver == 0 &&
                      mem_flags == 0 && lang == 0 && ver == 0 && chars == 0;
            entry_free(&rec);
            if (!ok) { why = L"missing 32-bit null RESOURCEHEADER"; goto fail; }
        } else {
            if ((rec.type.is_ord && rec.type.ord == 0) ||
                (rec.name.is_ord && rec.name.ord == 0)) {
                why = L"zero ordinal TYPE or NAME";
                goto fail;
            }
            if (data_sz == 0) { why = L"zero-byte resource payload"; goto fail; }
            rec.lang = lang;
            rec.size = data_sz;
            rec.data = buf + hdr_end;
            if (list_has_key(out, &rec)) { why = L"duplicate (type, name, lang)"; goto fail; }
            if (!list_push(out, &rec)) { why = L"out of memory"; goto fail; }
            memset(&rec, 0, sizeof(rec)); /* ownership moved to out */
        }
        size_t next = hdr_end + (size_t)data_sz;
        if (next < len) {
            size_t dpad = (4u - (next & 3u)) & 3u;
            if (len - next < dpad) { why = L"truncated trailing alignment padding"; goto fail; }
            next += dpad;
        }
        pos = next;
    }
    if (out->len == 0) { why = L"no resource records after null header"; goto fail; }
    return true;
fail:
    fwprintf(stderr, L"stamp_res: invalid .res at offset %zu: %ls\n", pos, why);
    entry_free(&rec);
    list_free(out);
    return false;
}

/* Resolve to a full path so LoadLibraryExW bypasses the DLL search path
 * (CWD is excluded by SetDefaultDllDirectories) and normalizes '/' to '\'. */
static wchar_t *resolve_full_path(const wchar_t *path) {
    if (!path || !path[0]) {
        fwprintf(stderr, L"stamp_res: empty target path\n");
        return NULL;
    }
    DWORD cap = GetFullPathNameW(path, 0, NULL, NULL);
    wchar_t *buf = cap ? (wchar_t *)malloc((size_t)cap * sizeof(wchar_t)) : NULL;
    DWORD n = buf ? GetFullPathNameW(path, cap, buf, NULL) : 0;
    if (n == 0 || n >= cap) {
        DWORD err = (cap && !buf) ? ERROR_OUTOFMEMORY : GetLastError();
        free(buf);
        fwprintf(stderr, L"stamp_res: cannot resolve '%ls' (err=%lu)\n", path, err);
        return NULL;
    }
    return buf;
}

static HMODULE load_pe_retry(const wchar_t *path, DWORD flags) {
    for (size_t a = 0; ; a++) {
        HMODULE mod = LoadLibraryExW(path, NULL, flags);
        if (mod) return mod;
        DWORD err = GetLastError();
        if (a >= RETRY_COUNT || !is_retryable(err)) {
            fwprintf(stderr, L"stamp_res: LoadLibraryExW('%ls') failed (err=%lu)\n", path, err);
            return NULL;
        }
        Sleep(k_retry_ms[a]);
    }
}

static BOOL CALLBACK enum_lang_cb(HMODULE m, LPCWSTR t, LPCWSTR name, WORD lang, LONG_PTR p) {
    (void)m;
    (void)t;
    ResList *l = (ResList *)p;
    ResEntry e;
    memset(&e, 0, sizeof(e));
    e.type.is_ord = true;
    e.type.ord = l->cur_type;
    e.lang = lang;
    if (IS_INTRESOURCE(name)) {
        e.name.is_ord = true;
        e.name.ord = (uint16_t)(uintptr_t)name;
    } else {
        size_t n = wcslen(name) + 1;
        e.name.str = (wchar_t *)malloc(n * sizeof(wchar_t));
        if (!e.name.str) { l->failed = true; l->err = ERROR_OUTOFMEMORY; return FALSE; }
        memcpy(e.name.str, name, n * sizeof(wchar_t));
    }
    if (!list_push(l, &e)) {
        entry_free(&e);
        l->failed = true;
        l->err = ERROR_OUTOFMEMORY;
        return FALSE;
    }
    return TRUE;
}

static BOOL CALLBACK enum_name_cb(HMODULE m, LPCWSTR t, LPWSTR name, LONG_PTR p) {
    ResList *l = (ResList *)p;
    SetLastError(0);
    if (!EnumResourceLanguagesW(m, t, name, enum_lang_cb, p) && !l->failed) {
        DWORD err = GetLastError();
        if (err != ERROR_SUCCESS && err != ERROR_RESOURCE_LANG_NOT_FOUND) {
            l->failed = true;
            l->err = err;
        }
    }
    return l->failed ? FALSE : TRUE;
}

static bool enum_managed(HMODULE mod, const bool replace[4], ResList *out) {
    memset(out, 0, sizeof(*out));
    for (size_t i = 0; i < 4; i++) {
        if (!replace[i]) continue;
        out->cur_type = k_managed[i];
        SetLastError(0);
        if (!EnumResourceNamesW(mod, MAKEINTRESOURCEW(out->cur_type),
                                enum_name_cb, (LONG_PTR)out)) {
            DWORD err = out->failed ? out->err : GetLastError();
            if (out->failed || (err != ERROR_SUCCESS && err != ERROR_RESOURCE_DATA_NOT_FOUND &&
                                err != ERROR_RESOURCE_TYPE_NOT_FOUND &&
                                err != ERROR_RESOURCE_NAME_NOT_FOUND)) {
                fwprintf(stderr, L"stamp_res: enum type %u failed (err=%lu)\n",
                         (unsigned)out->cur_type, err);
                list_free(out);
                return false;
            }
        }
    }
    return true;
}

static bool apply_updates(const wchar_t *target, const ResList *old, const ResList *recs) {
    for (size_t a = 0; ; a++) {
        HANDLE hu = BeginUpdateResourceW(target, FALSE);
        if (!hu) {
            DWORD err = GetLastError();
            if (a < RETRY_COUNT && is_retryable(err)) { Sleep(k_retry_ms[a]); continue; }
            fwprintf(stderr, L"stamp_res: BeginUpdateResourceW failed (err=%lu)\n", err);
            return false;
        }
        /* Delete stale entries; exact (type, name, lang) matches overwrite in place. */
        for (size_t i = 0; i < old->len; i++) {
            const ResEntry *e = &old->items[i];
            if (list_has_key(recs, e)) continue;
            if (!UpdateResourceW(hu, id_ptr(&e->type), id_ptr(&e->name), e->lang, NULL, 0)) {
                DWORD err = GetLastError();
                EndUpdateResourceW(hu, TRUE);
                fwprintf(stderr, L"stamp_res: delete type %u lang 0x%04x failed (err=%lu)\n",
                         (unsigned)e->type.ord, (unsigned)e->lang, err);
                return false;
            }
        }
        for (size_t i = 0; i < recs->len; i++) {
            const ResEntry *r = &recs->items[i];
            if (!UpdateResourceW(hu, id_ptr(&r->type), id_ptr(&r->name), r->lang,
                                 (LPVOID)(uintptr_t)r->data, r->size)) {
                DWORD err = GetLastError();
                EndUpdateResourceW(hu, TRUE);
                fwprintf(stderr, L"stamp_res: UpdateResourceW #%zu failed (err=%lu)\n", i, err);
                return false;
            }
        }
        if (EndUpdateResourceW(hu, FALSE)) return true;
        DWORD err = GetLastError();
        /* EndUpdateResourceW consumes hu on failure; retry with a fresh transaction. */
        if (a >= RETRY_COUNT || !is_retryable(err)) {
            fwprintf(stderr, L"stamp_res: EndUpdateResourceW failed (err=%lu)\n", err);
            return false;
        }
        Sleep(k_retry_ms[a]);
    }
}

static bool flush_file(const wchar_t *target) {
    for (size_t a = 0; ; a++) {
        HANDLE hf = CreateFileW(target, GENERIC_WRITE, FILE_SHARE_READ, NULL,
                                OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
        if (hf == INVALID_HANDLE_VALUE) {
            DWORD err = GetLastError();
            if (a < RETRY_COUNT && is_retryable(err)) { Sleep(k_retry_ms[a]); continue; }
            fwprintf(stderr, L"stamp_res: open for flush failed (err=%lu)\n", err);
            return false;
        }
        BOOL ok = FlushFileBuffers(hf);
        DWORD err = ok ? 0 : GetLastError();
        CloseHandle(hf);
        if (!ok) fwprintf(stderr, L"stamp_res: FlushFileBuffers failed (err=%lu)\n", err);
        return ok != FALSE;
    }
}

static bool verify_required(HMODULE mod) {
    static const struct { uint16_t id; const wchar_t *name; } req[3] = {
        { RT_GROUP_ICON_ID, L"RT_GROUP_ICON" },
        { RT_VERSION_ID,    L"RT_VERSION" },
        { RT_MANIFEST_ID,   L"RT_MANIFEST" },
    };
    for (size_t i = 0; i < 3; i++) {
        HRSRC hr = FindResourceW(mod, MAKEINTRESOURCEW(1), MAKEINTRESOURCEW(req[i].id));
        DWORD sz = hr ? SizeofResource(mod, hr) : 0;
        HGLOBAL hg = (hr && sz > 0) ? LoadResource(mod, hr) : NULL;
        if (!hg || !LockResource(hg)) {
            fwprintf(stderr, L"stamp_res: verify failed: %ls #1 missing\n", req[i].name);
            return false;
        }
    }
    return true;
}

static bool verify_written(const wchar_t *target, const bool replace[4],
                           const ResList *recs, size_t managed_count, bool check_req) {
    HMODULE mod = load_pe_retry(target, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
    if (!mod) return false;
    bool ok = true;
    for (size_t i = 0; ok && i < recs->len; i++) {
        const ResEntry *r = &recs->items[i];
        HRSRC hr = FindResourceExW(mod, id_ptr(&r->type), id_ptr(&r->name), r->lang);
        DWORD sz = hr ? SizeofResource(mod, hr) : 0;
        HGLOBAL hg = (hr && sz == r->size && sz > 0) ? LoadResource(mod, hr) : NULL;
        const void *ptr = hg ? LockResource(hg) : NULL;
        if (!hr || sz != r->size || (sz > 0 && (!ptr || memcmp(ptr, r->data, sz) != 0))) {
            fwprintf(stderr, L"stamp_res: verify mismatch on record #%zu\n", i);
            ok = false;
        }
    }
    if (ok) {
        /* Enumerate so lang 0x0000 is checked without FindResourceExW fallback. */
        ResList after;
        ok = enum_managed(mod, replace, &after);
        if (ok) {
            if (after.len != managed_count) ok = false;
            for (size_t i = 0; ok && i < after.len; i++) {
                if (!list_has_key(recs, &after.items[i])) ok = false;
            }
            if (!ok) fwprintf(stderr, L"stamp_res: managed resource set mismatch after write\n");
            list_free(&after);
        }
    }
    if (ok && check_req) ok = verify_required(mod);
    FreeLibrary(mod);
    return ok;
}

int wmain(int argc, wchar_t **argv) {
    SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_APPLICATION_DIR);
    bool verify = false;
    const wchar_t *pos[2] = { NULL, NULL };
    int npos = 0;
    for (int i = 1; i < argc; i++) {
        if (wcscmp(argv[i], L"--verify") == 0) verify = true;
        else if (npos < 2 && argv[i][0] != L'-') pos[npos++] = argv[i];
        else { npos = -1; break; }
    }
    if (!((verify && npos == 1) || npos == 2)) {
        fwprintf(stderr, L"usage: stamp_res.exe [--verify] <target.exe> <compiled.res>\n"
                         L"       stamp_res.exe --verify <target.exe>\n");
        return 2;
    }
    wchar_t *target = resolve_full_path(pos[0]);
    if (!target) return 1;
    if (npos == 1) {
        HMODULE m = load_pe_retry(target, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
        bool ok = m != NULL && verify_required(m);
        if (m) FreeLibrary(m);
        free(target);
        return ok ? 0 : 1;
    }

    uint8_t *buf = NULL;
    size_t len = 0;
    ResList recs;
    if (!read_file_all(pos[1], &buf, &len)) { free(target); return 1; }
    if (!parse_res(buf, len, &recs)) { free(buf); free(target); return 1; }

    bool replace[4] = { false, false, false, false };
    size_t managed_count = 0;
    for (size_t i = 0; i < recs.len; i++) {
        if (!recs.items[i].type.is_ord) continue;
        uint16_t t = recs.items[i].type.ord;
        if (t == RT_ICON_ID || t == RT_GROUP_ICON_ID) { replace[0] = replace[1] = true; managed_count++; }
        else if (t == RT_VERSION_ID) { replace[2] = true; managed_count++; }
        else if (t == RT_MANIFEST_ID) { replace[3] = true; managed_count++; }
    }

    HMODULE mod = load_pe_retry(target, LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE |
                                        LOAD_LIBRARY_AS_IMAGE_RESOURCE);
    ResList old;
    bool ok = mod != NULL && enum_managed(mod, replace, &old);
    if (mod) FreeLibrary(mod);
    if (ok) { ok = apply_updates(target, &old, &recs); list_free(&old); }
    if (ok) ok = flush_file(target);
    if (ok) ok = verify_written(target, replace, &recs, managed_count, verify);

    list_free(&recs);
    free(buf);
    free(target);
    return ok ? 0 : 1;
}
