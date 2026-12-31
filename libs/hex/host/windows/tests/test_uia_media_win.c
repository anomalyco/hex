// Standalone C11 unit test for libs/hex/host/windows/{uia_win.c,media_win.c}.
// Zero-CUA: never steals focus, shows windows, or plays audio.
// Usage: test_uia_media_win.exe [input_wav] [scratch_dir]
//
// Default build includes ../uia_win.c and ../media_win.c directly (matching
// mac/tests/ax_url_tests.m) to test static helpers and deterministic slot/drop
// states without adding extra exports. Pass -DHX_TEST_EXTERNAL_OBJS when
// linking against separately compiled uia_win.obj and media_win.obj.

#include "win_util.h"
#include <ole2.h>
#include <shellapi.h>
#include <shlobj.h>
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static _Atomic uint64_t g_test_wakes = 0;

#ifndef HX_TEST_WITH_RUNTIME_WIN
// Minimal standalone runtime_win.c stubs (matching win_util.h contracts).
void hex_mac_wake_ui(void) { atomic_fetch_add(&g_test_wakes, 1u); }

void hx_strlcpy(char *dst, const char *src, size_t cap) {
    if (!dst || !cap) return;
    size_t n = src ? strlen(src) : 0;
    if (n >= cap) n = cap - 1;
    if (n) memcpy(dst, src, n);
    dst[n] = '\0';
}

bool hx_copy_cstr(const uint8_t *src, uint64_t len, char *dst, size_t dst_cap) {
    if (!dst || !dst_cap || (!src && len > 0) || len >= dst_cap) return false;
    if (len && memchr(src, '\0', (size_t)len)) return false;
    if (len) memcpy(dst, src, (size_t)len);
    dst[len] = '\0';
    return true;
}

wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) {
        wchar_t *e = (wchar_t *)calloc(1, sizeof(wchar_t));
        return e;
    }
    if (!src || len > (uint64_t)INT_MAX || memchr(src, '\0', (size_t)len)) return NULL;
    int need = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (need <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc(((size_t)need + 1u) * sizeof(wchar_t));
    if (!w) return NULL;
    int got = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, need);
    if (got <= 0) { free(w); return NULL; }
    w[got] = L'\0';
    return w;
}

char *hx_wide_to_utf8(const wchar_t *src) {
    if (!src) return NULL;
    int need = WideCharToMultiByte(CP_UTF8, 0, src, -1, NULL, 0, NULL, NULL);
    if (need <= 0) return NULL;
    char *s = (char *)malloc((size_t)need);
    if (!s) return NULL;
    if (WideCharToMultiByte(CP_UTF8, 0, src, -1, s, need, NULL, NULL) <= 0) { free(s); return NULL; }
    return s;
}

uint64_t hx_wide_to_utf8_out(const wchar_t *src, uint8_t *out, uint64_t cap) {
    if (!src || !out || !cap) return 0;
    char *s = hx_wide_to_utf8(src);
    if (!s) return 0;
    uint64_t n = hex_utf8_safe_prefix(s, (uint64_t)strlen(s), cap);
    if (n) memcpy(out, s, (size_t)n);
    free(s);
    return n;
}

typedef struct { const wchar_t *cls, *title, *excl; DWORD pid; HWND found; } TestFindCtx;
static BOOL CALLBACK test_find_cb(HWND hwnd, LPARAM lp) {
    TestFindCtx *c = (TestFindCtx *)lp;
    DWORD pid = 0;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid != c->pid) return TRUE;
    wchar_t buf[256];
    if (c->cls) {
        if (!GetClassNameW(hwnd, buf, 256) || wcscmp(buf, c->cls) != 0) return TRUE;
    }
    buf[0] = L'\0';
    GetWindowTextW(hwnd, buf, 256);
    if (c->excl && wcscmp(buf, c->excl) == 0) return TRUE;
    if (c->title && wcscmp(buf, c->title) != 0) return TRUE;
    c->found = hwnd;
    return FALSE;
}

HWND hx_win_find_own_hwnd(const wchar_t *class_name, const wchar_t *title, const wchar_t *exclude_title) {
    TestFindCtx c = { class_name, title, exclude_title, GetCurrentProcessId(), NULL };
    EnumWindows(test_find_cb, (LPARAM)&c);
    return c.found;
}
#endif

#ifndef HX_TEST_EXTERNAL_OBJS
#include "../uia_win.c"
#include "../media_win.c"
#endif

static uint16_t rd_u16(const uint8_t *p) { return (uint16_t)(p[0] | ((uint16_t)p[1] << 8)); }
static uint32_t rd_u32(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
#ifndef HX_TEST_EXTERNAL_OBJS
static uint32_t rd_u32_be(const uint8_t *p) {
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | (uint32_t)p[3];
}
#endif

static bool test_desktop_locked(void) {
    HDESK d = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    if (d) { CloseDesktop(d); return false; }
    return true;
}

static void test_uia_public_safety(void) {
    uint8_t buf[1024];
    assert(hx_win_uia_is_password_focused() == 0);

    // Null, zero-cap, and unknown-token safety for URL and title reads.
    assert(hex_mac_ax_url_read(0, buf, sizeof(buf)) == 0);
    assert(hex_mac_ax_url_read(12345, buf, sizeof(buf)) == 0);
    assert(hex_mac_ax_url_read(1, NULL, sizeof(buf)) == 0);
    assert(hex_mac_ax_url_read(1, buf, 0) == 0);
    assert(hex_mac_ax_title_read(0, buf, sizeof(buf)) == 0);
    assert(hex_mac_ax_title_read(99999, buf, sizeof(buf)) == 0);
    assert(hex_mac_ax_title_read(1, NULL, sizeof(buf)) == 0);
    assert(hex_mac_ax_title_read(1, buf, 0) == 0);

    // Caret, screen context, correction, and click null/zero safety.
    assert(hex_mac_ax_caret_prefetch(0) == 0);
    assert(hex_mac_ax_caret_prefix(NULL, 64) == 0);
    assert(hex_mac_ax_caret_prefix(buf, 0) == 0);
    assert(hex_mac_ax_caret_prefix(buf, sizeof(buf)) == 0);
    assert(hex_mac_ax_screen_context(NULL, 64) == 0);
    assert(hex_mac_ax_screen_context(buf, 0) == 0);
    assert(hex_mac_ax_screen_context(buf, sizeof(buf)) == 0);
    assert(hex_mac_ax_correction_poll(NULL, 64) == -1);
    assert(hex_mac_ax_correction_poll(buf, 0) == -1);
    assert(hex_mac_ax_click_poll(0) == -1);
    assert(hex_mac_ax_click_poll(777777) == -1);

    // browser_call_pages invalid/unsupported inputs.
    assert(hex_mac_browser_call_pages(NULL, 5, buf, sizeof(buf)) == 0);
    assert(hex_mac_browser_call_pages((const uint8_t *)"chrome.exe", 0, buf, sizeof(buf)) == 0);
    assert(hex_mac_browser_call_pages((const uint8_t *)"chrome.exe", 10, NULL, sizeof(buf)) == 0);
    assert(hex_mac_browser_call_pages((const uint8_t *)"chrome.exe", 10, buf, 0) == 0);
    assert(hex_mac_browser_call_pages((const uint8_t *)"chr\0me", 6, buf, sizeof(buf)) == 0);
    assert(hex_mac_browser_call_pages((const uint8_t *)"notepad.exe", 11, buf, sizeof(buf)) == 0);
    assert(hex_mac_browser_call_pages((const uint8_t *)"com.apple.Safari", 16, buf, sizeof(buf)) == 0);
    char huge[128];
    memset(huge, 'a', sizeof(huge));
    assert(hex_mac_browser_call_pages((const uint8_t *)huge, sizeof(huge), buf, sizeof(buf)) == 0);

    // Live async title prefetch settles without hanging (does not instantiate UIA).
    uint64_t tok = hex_mac_ax_title_prefetch();
    if (!test_desktop_locked()) {
        assert(tok != 0 && tok != UINT64_MAX);
        uint64_t r = UINT64_MAX;
        for (int i = 0; i < 200; i++) {
            r = hex_mac_ax_title_read(tok, buf, sizeof(buf));
            if (r != UINT64_MAX) break;
            Sleep(5);
        }
        assert(r != UINT64_MAX && r <= sizeof(buf));
        if (r > 1) assert(hex_mac_ax_title_read(tok, buf, 1) == 0); // Oversized returns 0.
    } else {
        assert(tok == 0);
    }
    printf("  [ok] uia public safety & async title prefetch\n");
}

#ifndef HX_TEST_EXTERNAL_OBJS
static void test_uia_internals(void) {
    // Zero-width stripping (including Microsoft\u200B Edge and all 7 stripped codepoints).
    wchar_t edge[] = L"Meet - Sync - Microsoft\x200B Edge";
    assert(uia_strip_zw_wide(edge, wcslen(edge)) == wcslen(L"Meet - Sync - Microsoft Edge"));
    assert(wcscmp(edge, L"Meet - Sync - Microsoft Edge") == 0);

    wchar_t all_zw[] = L"\xFEFF" L"A\x200B" L"B\x200C" L"C\x200D" L"D\x200E" L"E\x200F" L"F\x2060" L"G";
    assert(uia_strip_zw_wide(all_zw, wcslen(all_zw)) == 7);
    assert(wcscmp(all_zw, L"ABCDEFG") == 0);

    // Hidden own window WM_GETTEXT + zero-width strip (never shown, never steals focus).
    HWND hw = CreateWindowExW(0, L"STATIC", L"Doc\x200B - Microsoft\x200B Edge\xFEFF",
        WS_OVERLAPPED, 0, 0, 10, 10, NULL, NULL, GetModuleHandleW(NULL), NULL);
    assert(hw != NULL);
    wchar_t tw[128];
    assert(uia_read_hwnd_title_wide(hw, tw, 128) == wcslen(L"Doc - Microsoft Edge"));
    assert(wcscmp(tw, L"Doc - Microsoft Edge") == 0);
    DestroyWindow(hw);

    // URL sanitization (matches mac/tests/ax_url_tests.m).
    char u[1025];
    assert(uia_sanitize_http_url(L"HTTPS://user:pass@Docs.Example.COM:8443/a/b?token=secret#frag", 1024, u, sizeof(u)) > 0);
    assert(strcmp(u, "https://docs.example.com:8443/a/b") == 0);
    assert(uia_sanitize_http_url(L"http://localhost:3000/page?x=1", 1024, u, sizeof(u)) > 0);
    assert(strcmp(u, "http://localhost:3000/page") == 0);
    assert(uia_sanitize_http_url(L"http://[::1]:8080/hi?a=1", 1024, u, sizeof(u)) > 0);
    assert(strcmp(u, "http://[::1]:8080/hi") == 0);
    assert(uia_sanitize_http_url(L"file:///etc/passwd", 1024, u, sizeof(u)) == 0);
    assert(uia_sanitize_http_url(L"javascript:alert(1)", 1024, u, sizeof(u)) == 0);
    assert(uia_sanitize_http_url(L"data:text/html,hi", 1024, u, sizeof(u)) == 0);
    assert(uia_sanitize_http_url(L"https://example.com/\r\n", 1024, u, sizeof(u)) == 0);
    assert(uia_sanitize_http_url(L"https://example.com/a b", 1024, u, sizeof(u)) == 0);
    assert(uia_sanitize_http_url(L"https://", 1024, u, sizeof(u)) == 0);
    assert(uia_sanitize_http_url(L"https://example.com:/x", 1024, u, sizeof(u)) == 0);
    assert(uia_sanitize_http_url(L"https://example.com:abc/x", 1024, u, sizeof(u)) == 0);
    assert(uia_sanitize_http_url(L"https://example.com/ok", 8, u, sizeof(u)) == 0);

    wchar_t *long_u = (wchar_t *)calloc(4200, sizeof(wchar_t));
    assert(long_u);
    wcscpy(long_u, L"https://example.com/");
    size_t pfx = wcslen(long_u);
    for (size_t i = 0; i < 1200; i++) long_u[pfx + i] = L'x';
    long_u[pfx + 1200] = L'\0';
    assert(uia_sanitize_http_url(long_u, 1024, u, sizeof(u)) == strlen("https://example.com"));
    assert(strcmp(u, "https://example.com") == 0);
    for (size_t i = 0; i < 4100; i++) long_u[pfx + i] = L'x';
    long_u[pfx + 4100] = L'\0';
    assert(uia_sanitize_http_url(long_u, 1024, u, sizeof(u)) == 0);
    free(long_u);

    // Canonical bundle keys (PR #308) and Windows .exe names / stems (including helium -> chrome).
    const char *s1 = NULL, *s2 = NULL;
    assert(uia_match_browser_bundle("com.google.Chrome", &s1, &s2) && !strcmp(s1, "chrome") && s2 && !strcmp(s2, "chromium"));
    assert(uia_match_browser_bundle("com.microsoft.edgemac", &s1, &s2) && !strcmp(s1, "msedge") && !s2);
    assert(uia_match_browser_bundle("com.brave.Browser", &s1, &s2) && !strcmp(s1, "brave"));
    assert(uia_match_browser_bundle("org.mozilla.firefox", &s1, &s2) && !strcmp(s1, "firefox"));
    assert(uia_match_browser_bundle("company.thebrowser.Browser", &s1, &s2) && !strcmp(s1, "arc"));
    assert(uia_match_browser_bundle("com.vivaldi.Vivaldi", &s1, &s2) && !strcmp(s1, "vivaldi"));
    assert(uia_match_browser_bundle("com.operasoftware.Opera", &s1, &s2) && !strcmp(s1, "opera") && s2 && !strcmp(s2, "opera_gx"));
    assert(uia_match_browser_bundle("app.zen-browser.zen", &s1, &s2) && !strcmp(s1, "zen"));
    assert(uia_match_browser_bundle("msedge.exe", &s1, &s2) && !strcmp(s1, "msedge"));
    assert(uia_match_browser_bundle("Chrome.EXE", &s1, &s2) && !strcmp(s1, "chrome"));
    assert(uia_match_browser_bundle("opera_gx.exe", &s1, &s2) && !strcmp(s1, "opera_gx"));
    assert(uia_match_browser_bundle("helium", &s1, &s2) && !strcmp(s1, "chrome") && s2 && !strcmp(s2, "helium"));
    assert(uia_match_browser_bundle("net.imput.helium", &s1, &s2) && !strcmp(s1, "chrome") && s2 && !strcmp(s2, "helium"));
    assert(!uia_match_browser_bundle("hex.exe", &s1, &s2));

    // Deterministic slot ring: pending (UINT64_MAX), ready, oversized (0), evicted (0).
    uint8_t out[1024];
    bool locked = test_desktop_locked();
    const uint64_t t = 1003;
    AcquireSRWLockExclusive(&g_uia_mu);
    HxUiaSlot *sl = &g_uia_slots[t & (HX_UIA_SLOTS - 1u)];
    sl->token = t; sl->len = 0; sl->ready = false;
    ReleaseSRWLockExclusive(&g_uia_mu);
    assert(hex_mac_ax_url_read(t, out, sizeof(out)) == (locked ? 0 : UINT64_MAX));
    assert(hex_mac_ax_title_read(t, out, sizeof(out)) == (locked ? 0 : UINT64_MAX));

    const char *sample = "https://meet.google.com/abc-defg-hij";
    AcquireSRWLockExclusive(&g_uia_mu);
    sl->token = t; sl->len = strlen(sample); memcpy(sl->buf, sample, sl->len); sl->ready = true;
    ReleaseSRWLockExclusive(&g_uia_mu);
    assert(hex_mac_ax_url_read(t, out, 8) == 0);
    if (!locked) {
        assert(hex_mac_ax_url_read(t, out, sizeof(out)) == strlen(sample));
        assert(memcmp(out, sample, strlen(sample)) == 0);
    }
    AcquireSRWLockExclusive(&g_uia_mu);
    sl->token = t + HX_UIA_SLOTS; sl->len = 0; sl->ready = true;
    ReleaseSRWLockExclusive(&g_uia_mu);
    assert(hex_mac_ax_url_read(t, out, sizeof(out)) == 0);

    // Caret consume vs screen context retain, plus password-field wipe & fail-closed.
    AcquireSRWLockExclusive(&g_uia_mu);
    memcpy(g_uia_pre_buf, "hello ", 6); g_uia_pre_len = 6;
    memcpy(g_uia_ctx_buf, "ctx", 3); g_uia_ctx_len = 3;
    ReleaseSRWLockExclusive(&g_uia_mu);
    if (!locked) {
        assert(hex_mac_ax_caret_prefix(out, sizeof(out)) == 6 && memcmp(out, "hello ", 6) == 0);
        assert(hex_mac_ax_caret_prefix(out, sizeof(out)) == 0);
        assert(hex_mac_ax_screen_context(out, sizeof(out)) == 3);
        assert(hex_mac_ax_screen_context(out, sizeof(out)) == 3);
    }
    uia_set_password(true, (HWND)(uintptr_t)0x1234);
    assert(hx_win_uia_is_password_focused() == 1);
    assert(hex_mac_ax_screen_context(out, sizeof(out)) == 0);
    assert(hex_mac_ax_correction_poll(out, sizeof(out)) == 0);
    uia_set_password(false, NULL);
    assert(hx_win_uia_is_password_focused() == 0);

    // browser_call_pages TSV format, dedup, zero-width title cleanup, and line-bounded read.
    char urls[HX_UIA_BP_ITEMS][HX_UIA_BP_ITEM_CAP] = {0};
    char titles[HX_UIA_BP_ITEMS][HX_UIA_BP_ITEM_CAP] = {0};
    size_t nu = 0, nt = 0;
    uia_bp_add_unique(urls, &nu, "https://meet.google.com/abc-defg-hij");
    uia_bp_add_unique(urls, &nu, "https://meet.google.com/abc-defg-hij");
    char ct[HX_UIA_BP_ITEM_CAP];
    const wchar_t *rt = L"  Meet - Design\tsync\r\n - Microsoft\x200B Edge  ";
    assert(uia_clean_bp_title(rt, wcslen(rt), ct, sizeof(ct)) > 0);
    assert(strcmp(ct, "Meet - Design sync   - Microsoft Edge") == 0);
    uia_bp_add_unique(titles, &nt, ct);
    char tsv[512];
    size_t tl = uia_bp_format_tsv(urls, nu, titles, nt, tsv, sizeof(tsv));
    const char *exp = "U\thttps://meet.google.com/abc-defg-hij\nT\tMeet - Design sync   - Microsoft Edge\n";
    assert(tl == strlen(exp) && strcmp(tsv, exp) == 0);

    AcquireSRWLockExclusive(&g_uia_mu);
    hx_strlcpy(g_uia_bp_bundle, "com.microsoft.edgemac", sizeof(g_uia_bp_bundle));
    memcpy(g_uia_bp_payload, tsv, tl);
    g_uia_bp_len = tl;
    g_uia_bp_fetched_ms = GetTickCount64();
    g_uia_bp_in_flight = true; // Prevent background probe of real user browser during cache test.
    ReleaseSRWLockExclusive(&g_uia_mu);
    if (!locked) {
        uint64_t got = hex_mac_browser_call_pages((const uint8_t *)"com.microsoft.edgemac", 21, out, sizeof(out));
        assert(got == tl && memcmp(out, exp, tl) == 0);
        // Short buffer trims cleanly to the last complete newline.
        uint64_t first_line = strlen("U\thttps://meet.google.com/abc-defg-hij\n");
        assert(hex_mac_browser_call_pages((const uint8_t *)"com.microsoft.edgemac", 21, out, first_line + 5) == first_line);
        assert(hex_mac_browser_call_pages((const uint8_t *)"com.microsoft.edgemac", 21, out, 5) == 0);
    }
    AcquireSRWLockExclusive(&g_uia_mu);
    g_uia_bp_in_flight = false; g_uia_bp_len = 0; g_uia_bp_bundle[0] = '\0';
    ReleaseSRWLockExclusive(&g_uia_mu);

    // Click answer packing.
    atomic_store(&g_uia_click_answer, (42ULL << 1) | 1ULL);
    assert(hex_mac_ax_click_poll(42) == 1);
    assert(hex_mac_ax_click_poll(41) == -1);
    atomic_store(&g_uia_click_answer, (43ULL << 1) | 0ULL);
    assert(hex_mac_ax_click_poll(43) == 0);

    printf("  [ok] uia internals (zw-strip, url sanitize, bundle map, slots, password, TSV)\n");
}

// Minimal IDataObject carrying CF_HDROP for testing IDropTarget without mouse input.
typedef struct { IDataObject iface; LONG refs; bool has_hdrop; const wchar_t *p1, *p2; } FakeDataObj;
static HRESULT STDMETHODCALLTYPE fdo_qi(IDataObject *o, REFIID r, void **p) {
    (void)o; (void)r; if (p) *p = NULL; return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE fdo_ar(IDataObject *o) { return (ULONG)++((FakeDataObj *)o)->refs; }
static ULONG STDMETHODCALLTYPE fdo_rel(IDataObject *o) { return (ULONG)--((FakeDataObj *)o)->refs; }
static HRESULT STDMETHODCALLTYPE fdo_qgd(IDataObject *o, FORMATETC *fe) {
    FakeDataObj *f = (FakeDataObj *)o;
    return (f->has_hdrop && fe && fe->cfFormat == CF_HDROP && (fe->tymed & TYMED_HGLOBAL)) ? S_OK : DV_E_FORMATETC;
}
static HRESULT STDMETHODCALLTYPE fdo_gd(IDataObject *o, FORMATETC *fe, STGMEDIUM *sm) {
    if (fdo_qgd(o, fe) != S_OK || !sm) return DV_E_FORMATETC;
    FakeDataObj *f = (FakeDataObj *)o;
    size_t l1 = wcslen(f->p1), l2 = f->p2 ? wcslen(f->p2) : 0;
    size_t chars = l1 + 1 + (f->p2 ? l2 + 1 : 0) + 1;
    HGLOBAL hg = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, sizeof(DROPFILES) + chars * sizeof(wchar_t));
    if (!hg) return E_OUTOFMEMORY;
    DROPFILES *df = (DROPFILES *)GlobalLock(hg);
    df->pFiles = sizeof(DROPFILES);
    df->fWide = TRUE;
    wchar_t *dst = (wchar_t *)((uint8_t *)df + sizeof(DROPFILES));
    memcpy(dst, f->p1, (l1 + 1) * sizeof(wchar_t));
    if (f->p2) memcpy(dst + l1 + 1, f->p2, (l2 + 1) * sizeof(wchar_t));
    GlobalUnlock(hg);
    sm->tymed = TYMED_HGLOBAL; sm->hGlobal = hg; sm->pUnkForRelease = NULL;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE fdo_ni_gdh(IDataObject *o, FORMATETC *f, STGMEDIUM *s) { (void)o;(void)f;(void)s; return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE fdo_ni_can(IDataObject *o, FORMATETC *a, FORMATETC *b) { (void)o;(void)a;(void)b; return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE fdo_ni_sd(IDataObject *o, FORMATETC *f, STGMEDIUM *s, BOOL r) { (void)o;(void)f;(void)s;(void)r; return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE fdo_ni_ef(IDataObject *o, DWORD d, IEnumFORMATETC **e) { (void)o;(void)d;(void)e; return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE fdo_ni_da(IDataObject *o, FORMATETC *f, DWORD a, IAdviseSink *s, DWORD *c) { (void)o;(void)f;(void)a;(void)s;(void)c; return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE fdo_ni_du(IDataObject *o, DWORD c) { (void)o;(void)c; return E_NOTIMPL; }
static HRESULT STDMETHODCALLTYPE fdo_ni_ed(IDataObject *o, IEnumSTATDATA **e) { (void)o;(void)e; return E_NOTIMPL; }
static CONST_VTBL IDataObjectVtbl kFdoVtbl = {
    fdo_qi, fdo_ar, fdo_rel, fdo_gd, fdo_ni_gdh, fdo_qgd, fdo_ni_can, fdo_ni_sd, fdo_ni_ef, fdo_ni_da, fdo_ni_du, fdo_ni_ed
};

static void test_wic_png_encode(const char *scratch) {
    char png_path[512];
    snprintf(png_path, sizeof(png_path), "%s\\test_frame.png", scratch);
    wchar_t *pw = hx_utf8_to_wide((const uint8_t *)png_path, strlen(png_path));
    assert(pw);
    uint8_t px[16 * 8 * 4];
    for (int i = 0; i < 16 * 8; i++) {
        px[i * 4 + 0] = 0x20; px[i * 4 + 1] = 0x80; px[i * 4 + 2] = 0xE0; px[i * 4 + 3] = 0x00;
    }
    assert(med_encode_png(px, 16, 8, 8, 4, pw));
    free(pw);
    FILE *f = fopen(png_path, "rb");
    assert(f);
    uint8_t hdr[24] = {0};
    assert(fread(hdr, 1, sizeof(hdr), f) == sizeof(hdr));
    fclose(f);
    static const uint8_t kSig[8] = { 0x89, 'P', 'N', 'G', 0x0D, 0x0A, 0x1A, 0x0A };
    assert(memcmp(hdr, kSig, 8) == 0);
    assert(memcmp(hdr + 12, "IHDR", 4) == 0);
    assert(rd_u32_be(hdr + 16) == 8u && rd_u32_be(hdr + 20) == 4u);
    printf("  [ok] WIC PNG encode + Fant downscale (16x8 -> 8x4)\n");
}
#endif

static uint32_t verify_wav16k(const char *path) {
    FILE *f = fopen(path, "rb");
    assert(f != NULL);
    assert(fseek(f, 0, SEEK_END) == 0);
    long fsz = ftell(f);
    assert(fsz > 44);
    assert(fseek(f, 0, SEEK_SET) == 0);
    uint8_t h[44];
    assert(fread(h, 1, 44, f) == 44);
    int16_t peak = 0;
    int16_t samp[512];
    size_t nr = 0;
    while ((nr = fread(samp, sizeof(int16_t), 512, f)) > 0) {
        for (size_t i = 0; i < nr; i++) {
            int16_t v = samp[i] < 0 ? (samp[i] == INT16_MIN ? INT16_MAX : (int16_t)-samp[i]) : samp[i];
            if (v > peak) peak = v;
        }
    }
    fclose(f);
    assert(peak > 100); // Ensure decoded audio is not silent.
    assert(memcmp(h + 0, "RIFF", 4) == 0);
    assert(memcmp(h + 8, "WAVE", 4) == 0);
    assert(memcmp(h + 12, "fmt ", 4) == 0);
    assert(rd_u32(h + 16) == 16u);
    assert(rd_u16(h + 20) == 1u);     // PCM
    assert(rd_u16(h + 22) == 1u);     // mono
    assert(rd_u32(h + 24) == 16000u); // 16 kHz
    assert(rd_u32(h + 28) == 32000u); // byte rate
    assert(rd_u16(h + 32) == 2u);     // block align
    assert(rd_u16(h + 34) == 16u);    // 16-bit
    assert(memcmp(h + 36, "data", 4) == 0);
    uint32_t data_bytes = rd_u32(h + 40);
    assert(data_bytes > 0 && (data_bytes % 2u) == 0);
    assert(rd_u32(h + 4) == 36u + data_bytes);
    assert((long)(44u + data_bytes) == fsz);
    return data_bytes / 2u;
}

static void test_media_decode_and_frame(const char *in_wav, const char *scratch) {
    char out_sync[512], out_async[512], out_2[512], out_cancel[512], miss[512], out_png[512], dir_slash[512];
    snprintf(out_sync, sizeof(out_sync), "%s\\sync_16k.wav", scratch);
    snprintf(out_async, sizeof(out_async), "%s\\async_16k.wav", scratch);
    snprintf(out_2, sizeof(out_2), "%s\\async2_16k.wav", scratch);
    snprintf(out_cancel, sizeof(out_cancel), "%s\\cancel_16k.wav", scratch);
    snprintf(miss, sizeof(miss), "%s\\does_not_exist.wav", scratch);
    snprintf(out_png, sizeof(out_png), "%s\\nope.png", scratch);
    snprintf(dir_slash, sizeof(dir_slash), "%s\\", scratch);
    DeleteFileA(out_sync); DeleteFileA(out_async); DeleteFileA(out_2); DeleteFileA(out_cancel);

    const uint8_t *in_b = (const uint8_t *)in_wav;
    uint64_t in_l = strlen(in_wav);

    // Invalid input return codes == 0.
    assert(hex_mac_audio_decode_to_wav16k(NULL, 0, (const uint8_t *)out_sync, strlen(out_sync)) == 0);
    assert(hex_mac_audio_decode_to_wav16k(in_b, in_l, (const uint8_t *)scratch, strlen(scratch)) == 0);
    assert(hex_mac_audio_decode_to_wav16k((const uint8_t *)"a\0b", 3, (const uint8_t *)out_sync, strlen(out_sync)) == 0);
    assert(hex_mac_audio_decode_to_wav16k((const uint8_t *)miss, strlen(miss), (const uint8_t *)out_sync, strlen(out_sync)) == 0);

    assert(hex_mac_audio_decode_start(0, in_b, in_l, (const uint8_t *)out_async, strlen(out_async)) == 0);
    assert(hex_mac_audio_decode_start(1, NULL, 0, (const uint8_t *)out_async, strlen(out_async)) == 0);
    assert(hex_mac_audio_decode_start(1, in_b, in_l, NULL, 0) == 0);
    assert(hex_mac_audio_decode_start(1, (const uint8_t *)"a\0b", 3, (const uint8_t *)out_async, strlen(out_async)) == 0);
    assert(hex_mac_audio_decode_start(1, in_b, in_l, (const uint8_t *)scratch, strlen(scratch)) == 0);
    assert(hex_mac_audio_decode_start(1, in_b, in_l, (const uint8_t *)dir_slash, strlen(dir_slash)) == 0);
    assert(hex_mac_audio_decode_start(1, (const uint8_t *)scratch, strlen(scratch), (const uint8_t *)out_async, strlen(out_async)) == 0);
    assert(hex_mac_audio_decode_poll(NULL, 1) == 0);
    uint64_t jid = 99;
    assert(hex_mac_audio_decode_poll(&jid, 0) == 0);
    assert(hex_mac_audio_decode_poll(&jid, 1) == 0 && jid == 0);

    // Sync MF decode of real 44.1 kHz stereo WAV -> 16 kHz mono PCM16 WAV.
    assert(hex_mac_audio_decode_to_wav16k(in_b, in_l, (const uint8_t *)out_sync, strlen(out_sync)) == 1);
    uint32_t sync_frames = verify_wav16k(out_sync);
    // start.wav is 48020 bytes (~11994 frames @ 44.1 kHz ~= 0.272 s ~= 4351 frames @ 16 kHz).
    assert(sync_frames > 3500u && sync_frames < 5500u);

    // Async MF decode: 1=started, 2=busy or done-pending until poll consumes it!
    uint64_t wakes_before = atomic_load(&g_test_wakes);
    assert(hex_mac_audio_decode_start(101, in_b, in_l, (const uint8_t *)out_async, strlen(out_async)) == 1);
    // Immediately starting a second job MUST return 2 (whether still busy or already done-pending).
    assert(hex_mac_audio_decode_start(102, in_b, in_l, (const uint8_t *)out_2, strlen(out_2)) == 2);
    // Wait until worker finishes (wake fired), then confirm done-pending ALSO returns 2 before poll.
    for (int i = 0; i < 400 && atomic_load(&g_test_wakes) == wakes_before; i++) Sleep(5);
    assert(hex_mac_audio_decode_start(103, in_b, in_l, (const uint8_t *)out_2, strlen(out_2)) == 2);

    uint64_t st = 1;
    for (int i = 0; i < 400; i++) {
        st = hex_mac_audio_decode_poll(&jid, 1);
        if (st != 1) break;
        Sleep(5);
    }
    assert(st == 2 && jid == 101);
    assert(hex_mac_audio_decode_poll(&jid, 1) == 0 && jid == 0);
    uint32_t async_frames = verify_wav16k(out_async);
    assert(async_frames == sync_frames);

    // Missing input file in async start finishes with state 3 (error).
    assert(hex_mac_audio_decode_start(104, (const uint8_t *)miss, strlen(miss), (const uint8_t *)out_2, strlen(out_2)) == 1);
    for (int i = 0; i < 400; i++) {
        st = hex_mac_audio_decode_poll(&jid, 1);
        if (st != 1) break;
        Sleep(5);
    }
    assert(st == 3 && jid == 104);

    // Cancel clears pending/done state and returns to idle without publishing.
    assert(hex_mac_audio_decode_start(105, in_b, in_l, (const uint8_t *)out_cancel, strlen(out_cancel)) == 1);
    hex_mac_audio_decode_cancel();
    for (int i = 0; i < 400; i++) {
        st = hex_mac_audio_decode_poll(&jid, 1);
        if (st == 0) break;
        Sleep(5);
    }
    assert(st == 0 && jid == 0);

    // Reparse-point rejection (symlink when Developer Mode / privilege permits).
    char sym_path[512];
    snprintf(sym_path, sizeof(sym_path), "%s\\sym_link.wav", scratch);
    DeleteFileA(sym_path);
    if (CreateSymbolicLinkA(sym_path, out_sync, SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE)) {
        assert(hex_mac_audio_decode_start(106, (const uint8_t *)sym_path, strlen(sym_path), (const uint8_t *)out_2, strlen(out_2)) == 0);
        assert(hex_mac_audio_decode_start(107, in_b, in_l, (const uint8_t *)sym_path, strlen(sym_path)) == 0);
        assert(hex_mac_audio_decode_to_wav16k((const uint8_t *)sym_path, strlen(sym_path), (const uint8_t *)out_2, strlen(out_2)) == 0);
        assert(hex_mac_audio_decode_to_wav16k(in_b, in_l, (const uint8_t *)sym_path, strlen(sym_path)) == 0);
        assert(hex_mac_annot_extract_frame((const uint8_t *)sym_path, strlen(sym_path), 0, 640, (const uint8_t *)out_png, strlen(out_png)) == 0);
        DeleteFileA(sym_path);
        printf("  [ok] reparse-point (symlink) input/output rejected\n");
    }

    // Video frame extract rejects missing, audio-only, embedded NUL, overflow seek_ms, and dir output.
    assert(hex_mac_annot_extract_frame((const uint8_t *)miss, strlen(miss), 0, 640, (const uint8_t *)out_png, strlen(out_png)) == 0);
    assert(hex_mac_annot_extract_frame(in_b, in_l, 0, 640, (const uint8_t *)out_png, strlen(out_png)) == 0);
    assert(hex_mac_annot_extract_frame((const uint8_t *)"a\0b", 3, 0, 640, (const uint8_t *)out_png, strlen(out_png)) == 0);
    assert(hex_mac_annot_extract_frame(in_b, in_l, UINT64_MAX, 640, (const uint8_t *)out_png, strlen(out_png)) == 0);
    assert(hex_mac_annot_extract_frame(in_b, in_l, 0, 640, (const uint8_t *)scratch, strlen(scratch)) == 0);

    printf("  [ok] MF audio decode sync+async (%u frames @ 16 kHz mono PCM16), busy=2, invalid=0, cancel\n", sync_frames);
}

static void test_file_drop_ole(void) {
    // Register hidden BloodUiWindowClass windows (HUD + Companion) on this STA thread.
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = DefWindowProcW;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = HX_BLOOD_UI_CLASS;
    assert(RegisterClassW(&wc) != 0);

    uint8_t out[512];
    assert(hex_mac_file_drop_is_hovering() == 0);
    assert(hex_mac_file_drop_poll(NULL, 64) == 0);
    assert(hex_mac_file_drop_poll(out, 0) == 0);
    assert(hex_mac_file_drop_poll(out, sizeof(out)) == 0);
    assert(hex_mac_file_drop_attach(NULL, 0) == 0);
    assert(hex_mac_file_drop_attach((const uint8_t *)"Blood Hex", 9) == 0);

    HWND hud = CreateWindowExW(0, HX_BLOOD_UI_CLASS, L"Blood Hex HUD", WS_OVERLAPPED,
        0, 0, 10, 10, NULL, NULL, wc.hInstance, NULL);
    assert(hud != NULL);
    // Must never attach to the HUD window.
    assert(hex_mac_file_drop_attach((const uint8_t *)"Blood Hex HUD", 13) == 0);
    assert(hex_mac_file_drop_attach((const uint8_t *)"Blood Hex", 9) == 0);

    HWND comp = CreateWindowExW(0, HX_BLOOD_UI_CLASS, L"Blood Hex", WS_OVERLAPPED,
        0, 0, 10, 10, NULL, NULL, wc.hInstance, NULL);
    assert(comp != NULL);
    assert(hex_mac_file_drop_attach((const uint8_t *)"Blood Hex", 9) == 1);
    assert(hex_mac_file_drop_attach((const uint8_t *)"Blood Hex", 9) == 1); // Idempotent.

#ifndef HX_TEST_EXTERNAL_OBJS
    assert(g_med_drop_hwnd == comp && g_med_drop_target != NULL);
    IDropTarget *dt = &g_med_drop_target->iface;
    POINTL pt = { 5, 5 };
    DWORD eff = DROPEFFECT_COPY | DROPEFFECT_MOVE;
    FakeDataObj bad = { { &kFdoVtbl }, 1, false, L"", NULL };
    assert(IDropTarget_DragEnter(dt, &bad.iface, 0, pt, &eff) == S_OK && eff == DROPEFFECT_NONE);
    assert(hex_mac_file_drop_is_hovering() == 0);

    FakeDataObj good = { { &kFdoVtbl }, 1, true, L"C:\\audio\\first.wav", L"C:\\audio\\second.mp3" };
    eff = DROPEFFECT_COPY | DROPEFFECT_MOVE;
    assert(IDropTarget_DragEnter(dt, &good.iface, 0, pt, &eff) == S_OK && eff == DROPEFFECT_COPY);
    assert(hex_mac_file_drop_is_hovering() == 1);
    eff = DROPEFFECT_COPY;
    assert(IDropTarget_DragOver(dt, 0, pt, &eff) == S_OK && eff == DROPEFFECT_COPY);
    assert(IDropTarget_DragLeave(dt) == S_OK && hex_mac_file_drop_is_hovering() == 0);

    eff = DROPEFFECT_COPY;
    assert(IDropTarget_DragEnter(dt, &good.iface, 0, pt, &eff) == S_OK);
    assert(IDropTarget_Drop(dt, &good.iface, 0, pt, &eff) == S_OK && eff == DROPEFFECT_COPY);
    assert(hex_mac_file_drop_is_hovering() == 0);
    uint64_t n1 = hex_mac_file_drop_poll(out, sizeof(out));
    assert(n1 == strlen("C:\\audio\\first.wav") && memcmp(out, "C:\\audio\\first.wav", n1) == 0);
    // Oversized buffer drops the entry and returns 0 (matches file_drop_mac.m).
    assert(hex_mac_file_drop_poll(out, 4) == 0);
    assert(hex_mac_file_drop_poll(out, sizeof(out)) == 0);
#endif

    hex_mac_file_drop_detach();
    assert(hex_mac_file_drop_is_hovering() == 0);
    DestroyWindow(comp);
    DestroyWindow(hud);
    UnregisterClassW(HX_BLOOD_UI_CLASS, wc.hInstance);
    printf("  [ok] OLE IDropTarget attach/HUD-exclude/hover/CF_HDROP/detach\n");
}

int main(int argc, char **argv) {
    // Mirror pkg/ui/win/shell_win.c: UI thread starts with COINIT_APARTMENTTHREADED.
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    assert(chr == S_OK || chr == S_FALSE);

    const char *in_wav = argc > 1 ? argv[1] : "resources/sounds/classic/start.wav";
    char tmp_dir[MAX_PATH];
    const char *scratch = argc > 2 ? argv[2] : NULL;
    if (!scratch) {
        DWORD tl = GetTempPathA(MAX_PATH, tmp_dir);
        assert(tl > 0 && tl < MAX_PATH - 32);
        strcat(tmp_dir, "blood-hex-test-uia-media");
        scratch = tmp_dir;
    }
    CreateDirectoryA(scratch, NULL);

    printf("test_uia_media_win (%s):\n",
#ifdef HX_TEST_EXTERNAL_OBJS
        "linked-objs"
#else
        "standalone-whitebox"
#endif
    );
    test_uia_public_safety();
#ifndef HX_TEST_EXTERNAL_OBJS
    test_uia_internals();
    test_wic_png_encode(scratch);
#endif
    test_media_decode_and_frame(in_wav, scratch);
    test_file_drop_ole();

    CoUninitialize();
    printf("ok: test_uia_media_win passed\n");
    return 0;
}
