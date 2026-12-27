// Windows UI Automation context, window title, browser URL, and call-page bridge.
// Mirrors libs/hex_host/mac/ax_mac.m and hex_mac_browser_call_pages (meeting_mac.m).
// One persistent MTA worker starts lazily on first request; CUIAutomation8 is created
// only for UIA jobs so Chromium's accessibility tree stays off at idle and title reads.
#include "win_util.h"
#include <objbase.h>
#include <oleauto.h>
// Suppress <uiautomation*.h> C external-linkage const tables (avoids duplicate symbols across TUs).
#define __UIA_OtherConstants_MODULE_DEFINED__
#define __UIA_PatternIds_MODULE_DEFINED__
#define __UIA_EventIds_MODULE_DEFINED__
#define __UIA_PropertyIds_MODULE_DEFINED__
#define __UIA_TextAttributeIds_MODULE_DEFINED__
#define __UIA_ControlTypeIds_MODULE_DEFINED__
#define __UIA_AnnotationTypes_MODULE_DEFINED__
#define __UIA_StyleIds_MODULE_DEFINED__
#define __UIA_LandmarkTypeIds_MODULE_DEFINED__
#define __UIA_HeadingLevelIds_MODULE_DEFINED__
#define __UIA_ChangeIds_MODULE_DEFINED__
#define __UIA_MetadataIds_MODULE_DEFINED__
#include <uiautomationclient.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

// Local GUIDs (never INITGUID) to prevent duplicate-symbol collisions.
static const GUID kUia_CLSID_UIA8 = {0xe22ad333, 0xb25f, 0x460c, {0x83, 0xd0, 0x05, 0x81, 0x10, 0x73, 0x95, 0xc9}};
static const GUID kUia_CLSID_UIA  = {0xff48dba4, 0x60ef, 0x4201, {0xaa, 0x87, 0x54, 0x10, 0x3e, 0xef, 0x59, 0x4e}};
static const GUID kUia_IID_UIA    = {0x30cbe57d, 0xd9d0, 0x452a, {0xab, 0x13, 0x7a, 0xc5, 0xac, 0x48, 0x25, 0xee}};
static const GUID kUia_IID_UIA2   = {0x34723aff, 0x0c9d, 0x49d0, {0x98, 0x96, 0x7a, 0xb5, 0x2d, 0xf8, 0xcd, 0x8a}};
static const GUID kUia_IID_Text   = {0x32eba289, 0x3583, 0x42c9, {0x9c, 0x59, 0x3b, 0x6d, 0x9a, 0x1e, 0x9b, 0x6a}};
static const GUID kUia_IID_Value  = {0xa94cd8b1, 0x0844, 0x4cd6, {0x9d, 0x2d, 0x64, 0x05, 0x37, 0xab, 0x39, 0xe9}};

enum {
    HX_UIA_TIMEOUT_MS = 1500, HX_UIA_TITLE_MS = 100, HX_UIA_URL_MS = 300, HX_UIA_BP_MS = 2000,
    HX_UIA_SLOTS = 8, HX_UIA_SLOT_CAP = 1024, HX_UIA_BP_CAP = 4096,
    HX_UIA_BP_WINS = 6, HX_UIA_BP_ITEMS = 16, HX_UIA_BP_ITEM_CAP = 516,
    UIA_ValuePatternId = 10002, UIA_TextPatternId = 10014,
    UIA_ControlTypePropertyId = 30003, UIA_IsPasswordPropertyId = 30019,
    UIA_IsTextPatternAvailablePropertyId = 30040, UIA_ValueValuePropertyId = 30045,
    UIA_ValueIsReadOnlyPropertyId = 30046, UIA_ButtonControlTypeId = 50000,
    UIA_ComboBoxControlTypeId = 50003, UIA_EditControlTypeId = 50004,
    UIA_TextControlTypeId = 50020, UIA_DocumentControlTypeId = 50030,
};
#define HX_UIA_BP_TTL_MS 60000ULL

typedef struct { uint64_t token, len; bool ready; uint8_t buf[HX_UIA_SLOT_CAP]; } HxUiaSlot;
typedef struct { uint64_t token, sec_gen, deadline_ms; HWND hwnd; bool is_title, pending; } HxUiaSlotJob;

static _Atomic uint64_t  g_uia_is_password = 0, g_uia_ax_gen = 0, g_uia_sec_gen = 0, g_uia_corr_gen = 0;
static _Atomic uint64_t  g_uia_slot_seq = 0, g_uia_click_ticket = 0, g_uia_click_answer = 0;
static _Atomic uintptr_t g_uia_pw_hwnd = 0;
static _Atomic bool      g_uia_stop = false;

// Single SRWLOCK for short in-memory caches and worker queue (never held across IPC).
static SRWLOCK            g_uia_mu = SRWLOCK_INIT;
static CONDITION_VARIABLE g_uia_cv = CONDITION_VARIABLE_INIT;
static bool               g_uia_started = false, g_uia_corr_ready = false, g_uia_bp_in_flight = false, g_uia_bp_pending = false;
static uint8_t            g_uia_pre_buf[192], g_uia_ctx_buf[1024], g_uia_corr_buf[1024];
static uint64_t           g_uia_pre_len = 0, g_uia_ctx_len = 0, g_uia_corr_len = 0, g_uia_bp_fetched_ms = 0;
static uint64_t           g_uia_q_click = 0, g_uia_q_caret_gen = 0, g_uia_q_corr_gen = 0;
static uint32_t           g_uia_q_caret_mask = 0;
static HWND               g_uia_q_caret_hwnd = NULL, g_uia_q_corr_hwnd = NULL;
static HxUiaSlot          g_uia_slots[HX_UIA_SLOTS];
static HxUiaSlotJob       g_uia_slot_jobs[HX_UIA_SLOTS];
static char               g_uia_bp_req[96], g_uia_bp_bundle[96], g_uia_bp_payload[HX_UIA_BP_CAP];
static size_t             g_uia_bp_len = 0;

// ---- String, zero-width, URL, and browser helpers ----
#define uia_rel(p) do { if (p) (p)->lpVtbl->Release(p); } while (0)
static char uia_lower(char c) { return (c >= 'A' && c <= 'Z') ? (char)(c + 32) : c; }

static size_t uia_strip_zw_wide(wchar_t *s, size_t len) {
    if (!s) return 0;
    size_t w = 0;
    for (size_t i = 0; i < len && s[i]; i++)
        if (!((s[i] >= 0x200Bu && s[i] <= 0x200Fu) || s[i] == 0x2060u || s[i] == 0xFEFFu)) s[w++] = s[i];
    s[w] = L'\0'; return w;
}

static uint64_t uia_copy_tail_wide(const wchar_t *ws, size_t wlen, uint8_t *out, uint64_t cap) {
    if (!ws || !wlen || !out || !cap || wlen > 4096u) return 0;
    int need = WideCharToMultiByte(CP_UTF8, 0, ws, (int)wlen, NULL, 0, NULL, NULL);
    char *u8 = need > 0 ? (char *)malloc((size_t)need) : NULL;
    if (!u8) return 0;
    int got = WideCharToMultiByte(CP_UTF8, 0, ws, (int)wlen, u8, need, NULL, NULL);
    size_t len = got > 0 ? (size_t)got : 0, st = ((uint64_t)len > cap) ? (len - (size_t)cap) : 0;
    while (st < len && ((uint8_t)u8[st] & 0xC0u) == 0x80u) st++;
    if (len > st) memcpy(out, u8 + st, len - st);
    SecureZeroMemory(u8, (size_t)need); free(u8);
    return (uint64_t)(len - st);
}

// Lowercases scheme/host, strips userinfo/query/fragment, rejects control chars,
// spaces, and non-HTTP(S), and drops the path if the full URL exceeds max_bytes.
static size_t uia_sanitize_http_url(const wchar_t *raw, size_t max_bytes, char *out, size_t out_cap) {
    if (!raw || !out || out_cap < 2 || !max_bytes) return 0;
    size_t wlen = wcslen(raw);
    if (!wlen || wlen > 4096u) return 0;
    for (size_t i = 0; i < wlen; i++) if (raw[i] <= 0x20u || raw[i] == 0x7Fu) return 0;
    char *u8 = hx_wide_to_utf8(raw);
    if (!u8) return 0;
    size_t ulen = strlen(u8), res = 0, after = 0;
    const char *scheme = (ulen > 7 && !_strnicmp(u8, "http://", 7)) ? (after = 7, "http")
                       : (ulen > 8 && !_strnicmp(u8, "https://", 8)) ? (after = 8, "https") : NULL;
    if (!scheme) goto done;
    size_t ae = after, hs = after;
    while (ae < ulen && u8[ae] != '/' && u8[ae] != '?' && u8[ae] != '#') {
        if (u8[ae] == '\\') goto done;
        if (u8[ae++] == '@') hs = ae;
    }
    if (hs >= ae) goto done;
    size_t he = ae, ps = ae;
    if (u8[hs] == '[') {
        const char *rb = (const char *)memchr(u8 + hs, ']', ae - hs);
        if (!rb || rb == u8 + hs + 1) goto done;
        he = (size_t)(rb - u8) + 1;
        if (he < ae) { if (u8[he] != ':') goto done; ps = he + 1; }
    } else {
        const char *col = (const char *)memchr(u8 + hs, ':', ae - hs);
        if (col) { he = (size_t)(col - u8); ps = he + 1; }
    }
    if (he == hs || (he < ae && ps == ae)) goto done;
    for (size_t i = ps; i < ae; i++) if (u8[i] < '0' || u8[i] > '9') goto done;
    for (size_t i = hs; i < he; i++) u8[i] = uia_lower(u8[i]);
    size_t pe = ae;
    if (pe < ulen && u8[pe] == '/') while (pe < ulen && u8[pe] != '?' && u8[pe] != '#') pe++;
    size_t sl = strlen(scheme), hp = ae - hs, pl = pe - ae, base = sl + 3u + hp;
    size_t lim = max_bytes < (out_cap - 1u) ? max_bytes : (out_cap - 1u);
    if (base + pl > lim) pl = 0;
    if (base + pl > lim) goto done;
    memcpy(out, scheme, sl); memcpy(out + sl, "://", 3); memcpy(out + sl + 3u, u8 + hs, hp);
    if (pl) memcpy(out + base, u8 + ae, pl);
    out[res = base + pl] = '\0';
done:
    free(u8); return res;
}
static const char *uia_find_browser_stem(const char *stem) {
    static const char *const kS[] = { "arc", "brave", "chrome", "chromium", "firefox", "helium",
        "librewolf", "msedge", "opera", "opera_gx", "thorium", "vivaldi", "zen" };
    for (size_t i = 0; i < sizeof(kS) / sizeof(kS[0]); i++) if (!_stricmp(stem, kS[i])) return kS[i];
    return NULL;
}

// Accepts canonical bundle keys (src/meeting/detect.blood) and Windows .exe names/stems.
static bool uia_match_browser_bundle(const char *id, const char **s1, const char **s2) {
    static const struct { const char *bid, *a, *b; } kB[] = {
        {"com.google.Chrome", "chrome", "chromium"}, {"com.microsoft.edgemac", "msedge", NULL},
        {"com.brave.Browser", "brave", NULL}, {"org.mozilla.firefox", "firefox", NULL},
        {"company.thebrowser.Browser", "arc", NULL}, {"com.vivaldi.Vivaldi", "vivaldi", NULL},
        {"com.operasoftware.Opera", "opera", "opera_gx"}, {"com.operasoftware.OperaGX", "opera_gx", NULL},
        {"app.zen-browser.zen", "zen", NULL}, {"net.imput.helium", "chrome", "helium"},
        {"org.chromium.Chromium", "chromium", NULL},
    };
    if (!id || !id[0]) return false;
    const char *a = NULL, *b = NULL;
    for (size_t i = 0; i < sizeof(kB) / sizeof(kB[0]); i++)
        if (!_stricmp(id, kB[i].bid)) { a = kB[i].a; b = kB[i].b; break; }
    if (!a) {
        char tmp[64]; size_t n = strlen(id);
        if (n >= sizeof(tmp)) return false;
        memcpy(tmp, id, n + 1);
        if (n > 4 && !_stricmp(tmp + n - 4, ".exe")) tmp[n - 4] = '\0';
        const char *st = uia_find_browser_stem(tmp);
        if (!st) return false;
        a = !strcmp(st, "helium") ? "chrome" : st;
        b = !strcmp(st, "helium") ? "helium" : NULL;
    }
    if (s1) *s1 = a; if (s2) *s2 = b; return true;
}

static bool uia_hwnd_exe_stem(HWND hwnd, char *out, size_t cap) {
    DWORD pid = 0, plen = 1024; wchar_t path[1024];
    if (!hwnd || !out || cap < 2) return false;
    GetWindowThreadProcessId(hwnd, &pid);
    HANDLE proc = pid ? OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) : NULL;
    BOOL ok = proc && QueryFullProcessImageNameW(proc, 0, path, &plen);
    if (proc) CloseHandle(proc);
    if (!ok || !plen) return false;
    const wchar_t *base = path;
    for (DWORD i = 0; i < plen; i++) if (path[i] == L'\\' || path[i] == L'/') base = path + i + 1;
    size_t bl = wcslen(base);
    if (bl > 4 && !_wcsicmp(base + bl - 4, L".exe")) bl -= 4;
    if (!bl || bl >= cap) return false;
    for (size_t i = 0; i < bl; i++) { if (base[i] > 0x7Fu) return false; out[i] = uia_lower((char)base[i]); }
    out[bl] = '\0'; return true;
}

static size_t uia_read_hwnd_title_wide(HWND hwnd, wchar_t *buf, size_t cap) {
    DWORD_PTR copied = 0;
    if (!hwnd || !buf || cap < 2 || !IsWindow(hwnd)) return 0;
    buf[0] = L'\0';
    if (!SendMessageTimeoutW(hwnd, WM_GETTEXT, (WPARAM)cap, (LPARAM)buf,
            SMTO_ABORTIFHUNG | SMTO_BLOCK, HX_UIA_TITLE_MS, &copied) || !copied) return 0;
    buf[(size_t)copied < cap ? copied : cap - 1] = L'\0';
    return uia_strip_zw_wide(buf, (size_t)copied < cap ? (size_t)copied : cap - 1);
}

static size_t uia_clean_bp_title(const wchar_t *raw, size_t rlen, char *out, size_t out_cap) {
    if (!raw || !rlen || !out || out_cap < 2) return 0;
    wchar_t tmp[512]; size_t n = rlen < 511 ? rlen : 511;
    memcpy(tmp, raw, n * sizeof(wchar_t)); tmp[n] = L'\0';
    n = uia_strip_zw_wide(tmp, n);
    for (size_t i = 0; i < n; i++) if (tmp[i] == L'\t' || tmp[i] == L'\r' || tmp[i] == L'\n') tmp[i] = L' ';
    size_t a = 0, b = n;
    while (a < b && tmp[a] <= L' ') a++;
    while (b > a && tmp[b - 1] <= L' ') b--;
    if (b <= a) return 0;
    if (b - a > 256u) { b = a + 256u; if (tmp[b - 1] >= 0xD800u && tmp[b - 1] <= 0xDBFFu) b--; }
    tmp[b] = L'\0';
    uint64_t w = hx_wide_to_utf8_out(tmp + a, (uint8_t *)out, (uint64_t)(out_cap - 1u));
    out[w] = '\0'; return (size_t)w;
}

// ---- Secure desktop & password-field guards ----
static bool uia_is_secure_desktop(void) {
    HDESK d = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    if (d) CloseDesktop(d); return d == NULL;
}

static void uia_wipe_caches(bool include_slots) {
    AcquireSRWLockExclusive(&g_uia_mu);
    atomic_fetch_add_explicit(&g_uia_ax_gen, 1u, memory_order_acq_rel);
    atomic_fetch_add_explicit(&g_uia_corr_gen, 1u, memory_order_acq_rel);
    g_uia_pre_len = g_uia_ctx_len = g_uia_corr_len = 0; g_uia_corr_ready = true;
    SecureZeroMemory(g_uia_pre_buf, sizeof(g_uia_pre_buf));
    SecureZeroMemory(g_uia_ctx_buf, sizeof(g_uia_ctx_buf));
    SecureZeroMemory(g_uia_corr_buf, sizeof(g_uia_corr_buf));
    if (include_slots) {
        atomic_fetch_add_explicit(&g_uia_sec_gen, 1u, memory_order_acq_rel);
        for (uint32_t i = 0; i < HX_UIA_SLOTS; i++) {
            g_uia_slots[i].len = 0; g_uia_slots[i].ready = true;
            SecureZeroMemory(g_uia_slots[i].buf, sizeof(g_uia_slots[i].buf));
        }
    }
    ReleaseSRWLockExclusive(&g_uia_mu);
}
static bool uia_secure_guard(void) {
    if (!uia_is_secure_desktop()) return false;
    uia_wipe_caches(true); return true;
}
static void uia_set_password(bool is_pw, HWND hwnd) {
    atomic_store_explicit(&g_uia_pw_hwnd, is_pw ? (uintptr_t)hwnd : 0u, memory_order_release);
    atomic_store_explicit(&g_uia_is_password, is_pw ? 1u : 0u, memory_order_release);
    if (is_pw) uia_wipe_caches(false);
}
uint64_t hx_win_uia_is_password_focused(void) {
    return atomic_load_explicit(&g_uia_is_password, memory_order_acquire) ? 1u : 0u;
}

// ---- UIA COM helpers (MTA worker only) ----
static IUIAutomation *uia_ensure_client(IUIAutomation **slot) {
    if (*slot) return *slot;
    IUIAutomation *u = NULL; IUIAutomation2 *u2 = NULL;
    if ((FAILED(CoCreateInstance(&kUia_CLSID_UIA8, NULL, CLSCTX_INPROC_SERVER, &kUia_IID_UIA, (void **)&u)) || !u) &&
        (FAILED(CoCreateInstance(&kUia_CLSID_UIA, NULL, CLSCTX_INPROC_SERVER, &kUia_IID_UIA, (void **)&u)) || !u))
        return NULL;
    if (SUCCEEDED(IUIAutomation_QueryInterface(u, &kUia_IID_UIA2, (void **)&u2)) && u2) {
        (void)IUIAutomation2_put_ConnectionTimeout(u2, HX_UIA_TIMEOUT_MS);
        (void)IUIAutomation2_put_TransactionTimeout(u2, HX_UIA_TIMEOUT_MS);
        uia_rel(u2);
    }
    return (*slot = u);
}
static IUIAutomationCacheRequest *uia_make_cache(IUIAutomation *u, const PROPERTYID *props, size_t n) {
    IUIAutomationCacheRequest *cr = NULL;
    if (!u || FAILED(IUIAutomation_CreateCacheRequest(u, &cr)) || !cr) return NULL;
    for (size_t i = 0; i < n; i++) (void)IUIAutomationCacheRequest_AddProperty(cr, props[i]);
    (void)IUIAutomationCacheRequest_put_AutomationElementMode(cr, AutomationElementMode_None);
    return cr;
}
static bool uia_cached_bool(IUIAutomationElement *el, PROPERTYID pid) {
    VARIANT v; VariantInit(&v);
    bool r = SUCCEEDED(IUIAutomationElement_GetCachedPropertyValue(el, pid, &v)) && v.vt == VT_BOOL && v.boolVal != VARIANT_FALSE;
    VariantClear(&v); return r;
}
static size_t uia_cached_doc_url(IUIAutomationElement *doc, size_t max_b, char *out, size_t cap) {
    VARIANT v; VariantInit(&v);
    size_t n = (doc && SUCCEEDED(IUIAutomationElement_GetCachedPropertyValue(doc, UIA_ValueValuePropertyId, &v)) &&
                v.vt == VT_BSTR && v.bstrVal) ? uia_sanitize_http_url(v.bstrVal, max_b, out, cap) : 0;
    VariantClear(&v); return n;
}

static size_t uia_read_doc_url(IUIAutomation *u, HWND hwnd, bool find_all, uint64_t dl, size_t max_b, char *out, size_t cap) {
    IUIAutomationElement *root = NULL, *first = NULL;
    if (!u || !hwnd || !IsWindow(hwnd) || GetTickCount64() >= dl ||
        FAILED(IUIAutomation_ElementFromHandle(u, hwnd, &root)) || !root) return 0;
    const PROPERTYID prop = UIA_ValueValuePropertyId;
    IUIAutomationCacheRequest *cr = uia_make_cache(u, &prop, 1);
    IUIAutomationCondition *cond = NULL;
    VARIANT cv; VariantInit(&cv); cv.vt = VT_I4; cv.lVal = UIA_DocumentControlTypeId;
    size_t found = 0;
    if (cr && SUCCEEDED(IUIAutomation_CreatePropertyCondition(u, UIA_ControlTypePropertyId, cv, &cond)) && cond && GetTickCount64() < dl) {
        if (SUCCEEDED(IUIAutomationElement_FindFirstBuildCache(root, TreeScope_Descendants, cond, cr, &first)) && first) {
            found = uia_cached_doc_url(first, max_b, out, cap); uia_rel(first);
        }
        IUIAutomationElementArray *arr = NULL; int cnt = 0;
        if (!found && find_all && GetTickCount64() < dl &&
            SUCCEEDED(IUIAutomationElement_FindAllBuildCache(root, TreeScope_Descendants, cond, cr, &arr)) && arr &&
            SUCCEEDED(IUIAutomationElementArray_get_Length(arr, &cnt))) {
            for (int i = 0; i < cnt && i < 16 && !found; i++) {
                IUIAutomationElement *el = NULL;
                if (SUCCEEDED(IUIAutomationElementArray_GetElement(arr, i, &el)) && el) {
                    found = uia_cached_doc_url(el, max_b, out, cap); uia_rel(el);
                }
            }
        }
        uia_rel(arr);
    }
    uia_rel(cond); uia_rel(cr); uia_rel(root); return found;
}

static bool uia_probe_focused_meta(IUIAutomation *u, bool *out_pw, bool *out_text) {
    static const PROPERTYID kP[] = { UIA_ControlTypePropertyId, UIA_IsPasswordPropertyId,
        UIA_IsTextPatternAvailablePropertyId, UIA_ValueIsReadOnlyPropertyId };
    *out_pw = false; if (out_text) *out_text = false;
    IUIAutomationCacheRequest *cr = uia_make_cache(u, kP, out_text ? 4u : 2u);
    IUIAutomationElement *el = NULL;
    bool got = cr && SUCCEEDED(IUIAutomation_GetFocusedElementBuildCache(u, cr, &el)) && el;
    if (got) {
        BOOL pw = FALSE;
        if (SUCCEEDED(IUIAutomationElement_get_CachedIsPassword(el, &pw))) {
            *out_pw = (pw != FALSE); uia_set_password(*out_pw, GetForegroundWindow());
        }
        if (out_text) {
            CONTROLTYPEID ct = 0;
            (void)IUIAutomationElement_get_CachedControlType(el, &ct);
            bool ro = uia_cached_bool(el, UIA_ValueIsReadOnlyPropertyId);
            bool tp = uia_cached_bool(el, UIA_IsTextPatternAvailablePropertyId);
            *out_text = ct == UIA_EditControlTypeId || ct == UIA_ComboBoxControlTypeId ||
                (!ro && (ct == UIA_DocumentControlTypeId || (tp && ct != UIA_TextControlTypeId && ct != UIA_ButtonControlTypeId)));
        }
    }
    uia_rel(el); uia_rel(cr); return got;
}

static BSTR uia_range_slice(IUIAutomationTextRange *sel, int back, int fwd, int max_len) {
    IUIAutomationTextRange *r = NULL; BSTR text = NULL; int mb = 0, mf = 0;
    if (FAILED(IUIAutomationTextRange_Clone(sel, &r)) || !r) return NULL;
    if (SUCCEEDED(IUIAutomationTextRange_MoveEndpointByRange(r, TextPatternRangeEndpoint_End, sel, TextPatternRangeEndpoint_Start))) {
        if (back) (void)IUIAutomationTextRange_MoveEndpointByUnit(r, TextPatternRangeEndpoint_Start, TextUnit_Character, -back, &mb);
        if (fwd) (void)IUIAutomationTextRange_MoveEndpointByUnit(r, TextPatternRangeEndpoint_End, TextUnit_Character, fwd, &mf);
        if (mb < 0 || mf > 0) (void)IUIAutomationTextRange_GetText(r, max_len, &text);
    }
    uia_rel(r); return text;
}
static const wchar_t *uia_pick_text(BSTR pri, BSTR fb, size_t max_u16, size_t *out_len) {
    BSTR src = pri ? pri : fb;
    size_t n = src ? SysStringLen(src) : 0;
    const wchar_t *s = src;
    if (!pri && n > max_u16) { s += n - max_u16; n = max_u16; if (s[0] >= 0xDC00u && s[0] <= 0xDFFFu) { s++; n--; } }
    *out_len = n; return s;
}

static void uia_query_snapshot(IUIAutomation *u, HWND fg, bool req_sel, uint8_t *pre_out, uint64_t pre_cap,
                               uint64_t *pre_n, uint8_t *ctx_out, uint64_t ctx_cap, uint64_t *ctx_n) {
    if (pre_n) *pre_n = 0; if (ctx_n) *ctx_n = 0;
    IUIAutomationElement *el = NULL; BOOL is_pw = FALSE;
    if (!u || uia_secure_guard() || FAILED(IUIAutomation_GetFocusedElement(u, &el)) || !el) return;
    if (FAILED(IUIAutomationElement_get_CurrentIsPassword(el, &is_pw)) || is_pw) {
        if (is_pw) uia_set_password(true, GetForegroundWindow());
        uia_rel(el); return; // Fail closed on password fields or unreadable IsPassword.
    }
    uia_set_password(false, NULL);
    CONTROLTYPEID ct = 0; (void)IUIAutomationElement_get_CurrentControlType(el, &ct);
    BSTR pre_b = NULL, ctx_b = NULL, val_b = NULL; bool got_sel = false;
    IUIAutomationTextPattern *tp = NULL;
    if (SUCCEEDED(IUIAutomationElement_GetCurrentPatternAs(el, UIA_TextPatternId, &kUia_IID_Text, (void **)&tp)) && tp) {
        IUIAutomationTextRangeArray *sels = NULL; IUIAutomationTextRange *sel = NULL; int sc = 0;
        if (SUCCEEDED(IUIAutomationTextPattern_GetSelection(tp, &sels)) && sels &&
            SUCCEEDED(IUIAutomationTextRangeArray_get_Length(sels, &sc)) && sc > 0 &&
            SUCCEEDED(IUIAutomationTextRangeArray_GetElement(sels, 0, &sel)) && sel) {
            got_sel = true;
            if (pre_out) pre_b = uia_range_slice(sel, 64, 0, 128);
            if (ctx_out) ctx_b = uia_range_slice(sel, 384, 128, 640);
        }
        uia_rel(sel); uia_rel(sels); uia_rel(tp);
    }
    // Fall back to ValuePattern only when no TextPattern caret exists (never when caret is at 0).
    if (!req_sel && !got_sel && (ct == UIA_EditControlTypeId || ct == UIA_DocumentControlTypeId || ct == UIA_ComboBoxControlTypeId)) {
        IUIAutomationValuePattern *vp = NULL;
        if (SUCCEEDED(IUIAutomationElement_GetCurrentPatternAs(el, UIA_ValuePatternId, &kUia_IID_Value, (void **)&vp)) && vp) {
            (void)IUIAutomationValuePattern_get_CurrentValue(vp, &val_b); uia_rel(vp);
        }
    }
    uia_rel(el);
    if ((!req_sel || got_sel) && !uia_secure_guard()) {
        size_t pl = 0, cl = 0;
        const wchar_t *pw = (pre_out && pre_n) ? uia_pick_text(pre_b, val_b, 64u, &pl) : NULL;
        if (pw && pl) *pre_n = uia_copy_tail_wide(pw, pl, pre_out, pre_cap);
        if (ctx_out && ctx_n) {
            wchar_t j[1200]; size_t p = (!req_sel && fg) ? uia_read_hwnd_title_wide(fg, j, 512) : 0;
            if (p) j[p++] = L'\n';
            const wchar_t *cw = uia_pick_text(ctx_b, val_b, 384u, &cl);
            if (cl > 640u) { cl = 640u; if (cw[cl - 1] >= 0xD800u && cw[cl - 1] <= 0xDBFFu) cl--; }
            if (cw && cl) { memcpy(j + p, cw, cl * sizeof(wchar_t)); p += cl; }
            if (p) *ctx_n = uia_copy_tail_wide(j, p, ctx_out, ctx_cap);
            SecureZeroMemory(j, sizeof(j));
        }
    }
    SysFreeString(pre_b); SysFreeString(ctx_b); SysFreeString(val_b);
}

// ---- Browser call-pages scan ----
typedef struct { const char *s1, *s2; HWND norm[HX_UIA_BP_WINS], icon[HX_UIA_BP_WINS]; size_t nn, ni; } HxBpEnum;

static BOOL CALLBACK uia_bp_enum_cb(HWND hwnd, LPARAM lp) {
    HxBpEnum *e = (HxBpEnum *)lp; char stem[64];
    if (!IsWindowVisible(hwnd) || GetWindow(hwnd, GW_OWNER) || (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW) ||
        !uia_hwnd_exe_stem(hwnd, stem, sizeof(stem)) || (_stricmp(stem, e->s1) && !(e->s2 && !_stricmp(stem, e->s2))))
        return TRUE;
    if (IsIconic(hwnd)) { if (e->ni < HX_UIA_BP_WINS) e->icon[e->ni++] = hwnd; }
    else if (e->nn < HX_UIA_BP_WINS) e->norm[e->nn++] = hwnd;
    return e->nn < HX_UIA_BP_WINS;
}
static void uia_bp_add_unique(char items[][HX_UIA_BP_ITEM_CAP], size_t *cnt, const char *s) {
    if (!s || !s[0] || *cnt >= HX_UIA_BP_ITEMS) return;
    for (size_t i = 0; i < *cnt; i++) if (!strcmp(items[i], s)) return;
    hx_strlcpy(items[(*cnt)++], s, HX_UIA_BP_ITEM_CAP);
}
static size_t uia_bp_format_tsv(char urls[][HX_UIA_BP_ITEM_CAP], size_t nu,
                                char titles[][HX_UIA_BP_ITEM_CAP], size_t nt, char *out, size_t cap) {
    size_t pos = 0, lim = cap ? cap - 1u : 0;
    for (int pass = 0; pass < 2; pass++) {
        char (*list)[HX_UIA_BP_ITEM_CAP] = pass ? titles : urls;
        for (size_t i = 0, n = pass ? nt : nu; i < n; i++) {
            size_t sl = strlen(list[i]);
            if (!sl || pos + 3u + sl > lim) continue;
            out[pos++] = pass ? 'T' : 'U'; out[pos++] = '\t';
            memcpy(out + pos, list[i], sl); pos += sl; out[pos++] = '\n';
        }
    }
    if (cap) out[pos] = '\0'; return pos;
}

static void uia_run_bp(IUIAutomation **slot, const char *bid) {
    char (*urls)[HX_UIA_BP_ITEM_CAP] = calloc(HX_UIA_BP_ITEMS, HX_UIA_BP_ITEM_CAP);
    char (*titles)[HX_UIA_BP_ITEM_CAP] = calloc(HX_UIA_BP_ITEMS, HX_UIA_BP_ITEM_CAP);
    size_t nu = 0, nt = 0, nw = 0; HxBpEnum e = {0};
    if (urls && titles && !uia_is_secure_desktop() && uia_match_browser_bundle(bid, &e.s1, &e.s2)) {
        EnumWindows(uia_bp_enum_cb, (LPARAM)&e);
        HWND wins[HX_UIA_BP_WINS];
        for (size_t i = 0; i < e.nn && nw < HX_UIA_BP_WINS; i++) wins[nw++] = e.norm[i];
        for (size_t i = 0; i < e.ni && nw < HX_UIA_BP_WINS; i++) wins[nw++] = e.icon[i];
        uint64_t dl = GetTickCount64() + HX_UIA_BP_MS;
        for (size_t i = 0; i < nw && GetTickCount64() < dl && !uia_is_secure_desktop(); i++) {
            wchar_t tw[512]; char buf[HX_UIA_BP_ITEM_CAP];
            size_t tl = uia_read_hwnd_title_wide(wins[i], tw, 512);
            if (tl && uia_clean_bp_title(tw, tl, buf, sizeof(buf))) uia_bp_add_unique(titles, &nt, buf);
            IUIAutomation *cli = uia_ensure_client(slot);
            if (cli && uia_read_doc_url(cli, wins[i], false, dl, 512u, buf, sizeof(buf)) >= 8u) uia_bp_add_unique(urls, &nu, buf);
        }
    }
    char tsv[HX_UIA_BP_CAP];
    size_t tlen = (urls && titles && !uia_is_secure_desktop()) ? uia_bp_format_tsv(urls, nu, titles, nt, tsv, sizeof(tsv)) : 0;
    free(urls); free(titles);
    AcquireSRWLockExclusive(&g_uia_mu);
    hx_strlcpy(g_uia_bp_bundle, bid, sizeof(g_uia_bp_bundle));
    if (tlen) memcpy(g_uia_bp_payload, tsv, tlen);
    g_uia_bp_len = tlen; g_uia_bp_fetched_ms = GetTickCount64(); g_uia_bp_in_flight = false;
    ReleaseSRWLockExclusive(&g_uia_mu);
}

// ---- Persistent lazy MTA worker ----
static void uia_run_slot(IUIAutomation **slot, const HxUiaSlotJob *j) {
    if (atomic_load_explicit(&g_uia_sec_gen, memory_order_acquire) != j->sec_gen || uia_secure_guard()) return;
    uint32_t idx = (uint32_t)(j->token & (HX_UIA_SLOTS - 1u));
    AcquireSRWLockShared(&g_uia_mu);
    bool active = g_uia_slots[idx].token == j->token && !g_uia_slots[idx].ready;
    ReleaseSRWLockShared(&g_uia_mu);
    if (!active) return;
    uint8_t tmp[HX_UIA_SLOT_CAP]; uint64_t n = 0;
    if (j->is_title) {
        uintptr_t pwh = atomic_load_explicit(&g_uia_pw_hwnd, memory_order_acquire);
        if (pwh && (uintptr_t)j->hwnd != pwh) uia_set_password(false, NULL);
        wchar_t wb[1024];
        if (!hx_win_uia_is_password_focused() && uia_read_hwnd_title_wide(j->hwnd, wb, 1024))
            n = hx_wide_to_utf8_out(wb, tmp, sizeof(tmp));
    } else if (GetTickCount64() < j->deadline_ms) {
        char stem[64], ub[HX_UIA_SLOT_CAP + 1u]; bool is_pw = false;
        if (uia_hwnd_exe_stem(j->hwnd, stem, sizeof(stem)) && uia_find_browser_stem(stem)) {
            IUIAutomation *u = uia_ensure_client(slot);
            if (u && (!uia_probe_focused_meta(u, &is_pw, NULL) || !is_pw)) {
                size_t un = uia_read_doc_url(u, j->hwnd, true, j->deadline_ms, HX_UIA_SLOT_CAP, ub, sizeof(ub));
                if (un && un <= sizeof(tmp)) { memcpy(tmp, ub, un); n = (uint64_t)un; }
            }
        }
    }
    bool sec = false;
    AcquireSRWLockExclusive(&g_uia_mu);
    HxUiaSlot *s = &g_uia_slots[idx];
    if (s->token == j->token && !s->ready) {
        sec = uia_is_secure_desktop() || atomic_load_explicit(&g_uia_sec_gen, memory_order_acquire) != j->sec_gen;
        if ((s->len = (!sec && n <= sizeof(s->buf)) ? n : 0) > 0) memcpy(s->buf, tmp, (size_t)s->len);
        s->ready = true;
    }
    ReleaseSRWLockExclusive(&g_uia_mu); if (sec) uia_wipe_caches(true);
}
static bool uia_pop_slot_locked(bool want_title, HxUiaSlotJob *out) {
    int best = -1;
    for (int i = 0; i < HX_UIA_SLOTS; i++)
        if (g_uia_slot_jobs[i].pending && g_uia_slot_jobs[i].is_title == want_title &&
            (best < 0 || g_uia_slot_jobs[i].token < g_uia_slot_jobs[best].token)) best = i;
    if (best < 0) return false;
    *out = g_uia_slot_jobs[best]; g_uia_slot_jobs[best].pending = false; return true;
}

static DWORD WINAPI uia_worker_proc(LPVOID param) {
    (void)param;
    HRESULT chr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    IUIAutomation *uia = NULL;
    while (!atomic_load_explicit(&g_uia_stop, memory_order_acquire)) {
        HxUiaSlotJob sj = {0}; char bp_bid[sizeof(g_uia_bp_req)];
        int kind = 0; uint64_t gen = 0; uint32_t mask = 0; HWND hwnd = NULL;
        AcquireSRWLockExclusive(&g_uia_mu);
        while (!atomic_load_explicit(&g_uia_stop, memory_order_acquire)) {
            if (uia_pop_slot_locked(true, &sj)) { kind = 1; break; }
            if (g_uia_q_click) { kind = 2; gen = g_uia_q_click; g_uia_q_click = 0; break; }
            if (g_uia_q_caret_gen) { kind = 3; gen = g_uia_q_caret_gen; mask = g_uia_q_caret_mask; hwnd = g_uia_q_caret_hwnd; g_uia_q_caret_gen = 0; break; }
            if (uia_pop_slot_locked(false, &sj)) { kind = 1; break; }
            if (g_uia_q_corr_gen) { kind = 4; gen = g_uia_q_corr_gen; hwnd = g_uia_q_corr_hwnd; g_uia_q_corr_gen = 0; break; }
            if (g_uia_bp_pending) { kind = 5; hx_strlcpy(bp_bid, g_uia_bp_req, sizeof(bp_bid)); g_uia_bp_pending = false; break; }
            SleepConditionVariableSRW(&g_uia_cv, &g_uia_mu, INFINITE, 0);
        }
        ReleaseSRWLockExclusive(&g_uia_mu);
        if (kind == 1) uia_run_slot(&uia, &sj);
        else if (kind == 2 && gen == atomic_load_explicit(&g_uia_click_ticket, memory_order_acquire)) {
            bool pw = false, txt = false;
            if (!uia_is_secure_desktop()) (void)uia_probe_focused_meta(uia_ensure_client(&uia), &pw, &txt);
            atomic_store_explicit(&g_uia_click_answer, (gen << 1) | (txt ? 1u : 0u), memory_order_release);
            hex_mac_wake_ui();
        } else if (kind == 3 && gen == atomic_load_explicit(&g_uia_ax_gen, memory_order_acquire)) {
            bool wp = (mask & 1u) != 0, wc = (mask & 2u) != 0;
            uint8_t pt[sizeof(g_uia_pre_buf)], ct[sizeof(g_uia_ctx_buf)]; uint64_t pn = 0, cn = 0;
            uia_query_snapshot(uia_ensure_client(&uia), hwnd, false, wp ? pt : NULL, sizeof(pt), &pn, wc ? ct : NULL, sizeof(ct), &cn);
            AcquireSRWLockExclusive(&g_uia_mu);
            if (gen == atomic_load_explicit(&g_uia_ax_gen, memory_order_acquire)) {
                if ((g_uia_pre_len = wp ? pn : 0) > 0) memcpy(g_uia_pre_buf, pt, (size_t)g_uia_pre_len);
                if ((g_uia_ctx_len = wc ? cn : 0) > 0) memcpy(g_uia_ctx_buf, ct, (size_t)g_uia_ctx_len);
            }
            ReleaseSRWLockExclusive(&g_uia_mu);
            SecureZeroMemory(pt, sizeof(pt)); SecureZeroMemory(ct, sizeof(ct));
        } else if (kind == 4 && gen == atomic_load_explicit(&g_uia_corr_gen, memory_order_acquire)) {
            uint8_t tmp[sizeof(g_uia_corr_buf)]; uint64_t n = 0;
            uia_query_snapshot(uia_ensure_client(&uia), hwnd, true, NULL, 0, NULL, tmp, sizeof(tmp), &n);
            AcquireSRWLockExclusive(&g_uia_mu);
            if (gen == atomic_load_explicit(&g_uia_corr_gen, memory_order_acquire)) {
                if (n) memcpy(g_uia_corr_buf, tmp, (size_t)n);
                g_uia_corr_len = n; g_uia_corr_ready = true;
            }
            ReleaseSRWLockExclusive(&g_uia_mu);
            SecureZeroMemory(tmp, sizeof(tmp));
        } else if (kind == 5) uia_run_bp(&uia, bp_bid);
    }
    uia_rel(uia); if (chr == S_OK || chr == S_FALSE) CoUninitialize(); return 0;
}
static bool uia_ensure_worker_locked(void) {
    if (g_uia_started) return true;
    HANDLE th = CreateThread(NULL, 0, uia_worker_proc, NULL, 0, NULL);
    if (!th) return false;
    CloseHandle(th); return (g_uia_started = true);
}

// ---- Public hex_mac_* exports (12 symbols) ----
static uint64_t uia_read_buf(uint8_t *src, size_t src_cap, uint64_t *len, uint8_t *out, uint64_t cap, bool consume) {
    if (!out || !cap || uia_secure_guard() || hx_win_uia_is_password_focused()) return 0;
    AcquireSRWLockExclusive(&g_uia_mu);
    uint64_t n = hex_utf8_safe_prefix((const char *)src, *len, cap);
    if (n) memcpy(out, src, (size_t)n);
    if (consume) { *len = 0; SecureZeroMemory(src, src_cap); }
    ReleaseSRWLockExclusive(&g_uia_mu); return n;
}

uint64_t hex_mac_ax_caret_prefetch(uint32_t mask) {
    bool sec = uia_secure_guard(); HWND fg = GetForegroundWindow();
    AcquireSRWLockExclusive(&g_uia_mu);
    uint64_t gen = atomic_fetch_add_explicit(&g_uia_ax_gen, 1u, memory_order_acq_rel) + 1u;
    g_uia_pre_len = g_uia_ctx_len = 0;
    SecureZeroMemory(g_uia_pre_buf, sizeof(g_uia_pre_buf)); SecureZeroMemory(g_uia_ctx_buf, sizeof(g_uia_ctx_buf));
    bool ok = !sec && (mask & 3u) && uia_ensure_worker_locked();
    if (ok) { g_uia_q_caret_gen = gen; g_uia_q_caret_mask = mask & 3u; g_uia_q_caret_hwnd = fg; }
    ReleaseSRWLockExclusive(&g_uia_mu); if (ok) WakeConditionVariable(&g_uia_cv); return ok ? 1u : 0u;
}
uint64_t hex_mac_ax_caret_prefix(uint8_t *out, uint64_t cap) {
    return uia_read_buf(g_uia_pre_buf, sizeof(g_uia_pre_buf), &g_uia_pre_len, out, cap, true);
}
uint64_t hex_mac_ax_screen_context(uint8_t *out, uint64_t cap) {
    return uia_read_buf(g_uia_ctx_buf, sizeof(g_uia_ctx_buf), &g_uia_ctx_len, out, cap, false);
}

static uint64_t uia_slot_prefetch(bool is_title) {
    if (uia_secure_guard()) return 0;
    HWND fg = GetForegroundWindow();
    AcquireSRWLockExclusive(&g_uia_mu);
    if (!uia_ensure_worker_locked()) { ReleaseSRWLockExclusive(&g_uia_mu); return 0; }
    uint64_t tok = 0;
    while (!tok || tok == UINT64_MAX) tok = atomic_fetch_add_explicit(&g_uia_slot_seq, 1u, memory_order_acq_rel) + 1u;
    uint32_t idx = (uint32_t)(tok & (HX_UIA_SLOTS - 1u));
    g_uia_slots[idx].token = tok; g_uia_slots[idx].len = 0; g_uia_slots[idx].ready = false;
    memset(g_uia_slots[idx].buf, 0, sizeof(g_uia_slots[idx].buf));
    g_uia_slot_jobs[idx] = (HxUiaSlotJob){ tok, atomic_load_explicit(&g_uia_sec_gen, memory_order_acquire),
        GetTickCount64() + HX_UIA_URL_MS, fg, is_title, true };
    ReleaseSRWLockExclusive(&g_uia_mu); WakeConditionVariable(&g_uia_cv); return tok;
}
uint64_t hex_mac_ax_url_prefetch(void) { return uia_slot_prefetch(false); }
uint64_t hex_mac_ax_title_prefetch(void) { return uia_slot_prefetch(true); }

uint64_t hex_mac_ax_url_read(uint64_t token, uint8_t *out, uint64_t cap) {
    if (!token || !out || !cap || uia_secure_guard()) return 0;
    uint64_t res = 0;
    AcquireSRWLockShared(&g_uia_mu);
    const HxUiaSlot *s = &g_uia_slots[token & (HX_UIA_SLOTS - 1u)];
    if (s->token == token) {
        if (!s->ready) res = UINT64_MAX;
        else if (s->len && s->len <= cap) { memcpy(out, s->buf, (size_t)s->len); res = s->len; }
    }
    ReleaseSRWLockShared(&g_uia_mu); return res;
}
uint64_t hex_mac_ax_title_read(uint64_t token, uint8_t *out, uint64_t cap) { return hex_mac_ax_url_read(token, out, cap); }

uint64_t hex_mac_ax_correction_prefetch(void) {
    bool avail = !uia_secure_guard(); HWND fg = GetForegroundWindow();
    AcquireSRWLockExclusive(&g_uia_mu);
    uint64_t gen = atomic_fetch_add_explicit(&g_uia_corr_gen, 1u, memory_order_acq_rel) + 1u;
    bool ok = avail && uia_ensure_worker_locked();
    g_uia_corr_len = 0; g_uia_corr_ready = !ok;
    if (ok) { g_uia_q_corr_gen = gen; g_uia_q_corr_hwnd = fg; }
    ReleaseSRWLockExclusive(&g_uia_mu); if (ok) WakeConditionVariable(&g_uia_cv); return ok ? 1u : 0u;
}
int64_t hex_mac_ax_correction_poll(uint8_t *out, uint64_t cap) {
    if (!out || !cap) return -1;
    (void)uia_secure_guard();
    int64_t res = -1;
    AcquireSRWLockExclusive(&g_uia_mu);
    if (g_uia_corr_ready) {
        uint64_t n = hx_win_uia_is_password_focused() ? 0 : hex_utf8_safe_prefix((const char *)g_uia_corr_buf, g_uia_corr_len, cap);
        if (n) memcpy(out, g_uia_corr_buf, (size_t)n);
        g_uia_corr_len = 0; g_uia_corr_ready = false; SecureZeroMemory(g_uia_corr_buf, sizeof(g_uia_corr_buf));
        res = (int64_t)n;
    }
    ReleaseSRWLockExclusive(&g_uia_mu); return res;
}

uint64_t hex_mac_ax_click_begin(void) {
    uint64_t t = (atomic_fetch_add_explicit(&g_uia_click_ticket, 1u, memory_order_acq_rel) + 1u) & ((1ULL << 63) - 1u);
    if (!t) { t = 1u; atomic_store_explicit(&g_uia_click_ticket, 1u, memory_order_release); }
    AcquireSRWLockExclusive(&g_uia_mu);
    bool ok = uia_ensure_worker_locked();
    if (ok) g_uia_q_click = t;
    ReleaseSRWLockExclusive(&g_uia_mu); if (ok) WakeConditionVariable(&g_uia_cv); return ok ? t : 0;
}
int64_t hex_mac_ax_click_poll(uint64_t ticket) {
    if (!ticket) return -1;
    uint64_t ans = atomic_load_explicit(&g_uia_click_answer, memory_order_acquire);
    return (ans >> 1) == ticket ? (int64_t)(ans & 1u) : -1;
}

uint64_t hex_mac_browser_call_pages(const uint8_t *bundle, uint64_t bundle_len, uint8_t *out, uint64_t out_cap) {
    char bid[sizeof(g_uia_bp_bundle)];
    if (!out || !out_cap || !bundle || !bundle_len || bundle_len >= sizeof(bid) ||
        !hx_copy_cstr(bundle, bundle_len, bid, sizeof(bid)) ||
        !uia_match_browser_bundle(bid, NULL, NULL) || uia_is_secure_desktop()) return 0;
    uint64_t now = GetTickCount64(), copied = 0; bool wake = false;
    AcquireSRWLockExclusive(&g_uia_mu);
    bool same = !_stricmp(g_uia_bp_bundle, bid);
    if (same && g_uia_bp_len && now >= g_uia_bp_fetched_ms && (now - g_uia_bp_fetched_ms) < HX_UIA_BP_TTL_MS) {
        size_t n = (size_t)hex_utf8_safe_prefix(g_uia_bp_payload, g_uia_bp_len, out_cap);
        while (n && g_uia_bp_payload[n - 1] != '\n') n--;
        if (n) memcpy(out, g_uia_bp_payload, n);
        copied = (uint64_t)n;
    }
    uint64_t iv = (same && g_uia_bp_len) ? 2000ULL : 1000ULL;
    if (!g_uia_bp_in_flight && (!same || !g_uia_bp_fetched_ms || now >= g_uia_bp_fetched_ms + iv) && uia_ensure_worker_locked()) {
        hx_strlcpy(g_uia_bp_req, bid, sizeof(g_uia_bp_req));
        g_uia_bp_in_flight = g_uia_bp_pending = wake = true;
    }
    ReleaseSRWLockExclusive(&g_uia_mu); if (wake) WakeConditionVariable(&g_uia_cv); return copied;
}
