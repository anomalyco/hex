// Windows 11 floating Paste Last Picker (non-activating DWM Acrylic card, Direct2D + DirectWrite).
// Exports exact 4 ABI symbols: hex_mac_paste_picker_{open,close,is_open,poll}.
#include "glass_win.h"
#include <windowsx.h>
#include <objbase.h>
#include <wincodec.h>
#include <stdio.h>
#include <wctype.h>

#define PP_CLASS L"BloodHexPastePickerWnd"
enum { PP_MAX_ROWS = 128u, PP_MAX_TSV = (4u << 20), PP_MAX_QUERY = 256u };
static const float PP_W = 700, PP_H = 514, PP_RAD = 8, PP_IN = 8, PP_SH = 52, PP_FH = 32, PP_BH = 430;
static const float PP_RW = 304, PP_RPX = 10, PP_RH = 68, PP_RGAP = 2, PP_LH = 18, PP_DH = 26, PP_DIG = 18;
static const float PP_TW = 44, PP_TH = 32, PP_PAD = 16, PP_BIN = 10, PP_PMAX = 224, PP_AH = 30;
static const float PP_CH = 26, PP_CHIN = 5, PP_SEGIN = 2, PP_TX = 44, PP_R1 = 6, PP_R2 = 6, PP_RS = 4;

enum { PP_SCOPE_ALL = 0, PP_SCOPE_DICT, PP_SCOPE_SHOT, PP_SCOPE_VID, PP_SCOPE_ANNOT };
enum { PP_BTN_N = 0, PP_BTN_PRI, PP_BTN_GHOST, PP_BTN_SEG };
enum { PP_WM_OPEN = WM_APP + 60, PP_WM_CLOSE, PP_WM_KEY, PP_WM_CHAR, PP_WM_DISMISS };
enum { PP_TMR_ANIM = 1, PP_TMR_COPY = 2 };
enum { PP_HIT_NONE = 0, PP_HIT_PASTE = 1, PP_HIT_COPY = 2, PP_HIT_OPEN = 3,
       PP_HIT_CLEAN = 10, PP_HIT_RAW = 11, PP_HIT_CLEAR = 12, PP_HIT_PIC = 13, PP_HIT_CHIP0 = 20 };
enum { PPC_WASH, PPC_FIELD, PPC_FIELDB, PPC_PANE, PPC_PANEB, PPC_WELL, PPC_SEL, PPC_SELB, PPC_HOV, PPC_PRESS,
       PPC_HAIR, PPC_TEXT, PPC_MUTED, PPC_FAINT, PPC_ACC, PPC_OK, PPC_BTN, PPC_BTNH, PPC_BTNC, PPC_BTNCFG,
       PPC_SEG, PPC_IBG, PPC_IFG, PPC_WBG, PPC_WFG, PPC_BORDER, PPC_SHEEN, PPC_N };

static HgColor pp_c(bool dark, int i) {
    static const struct { uint32_t h; float a; } t[2][PPC_N] = {
        { {0xF2F3F7,0.86f},{0xFFFFFF,0.78f},{HG_SMOKE,0.10f},{0xFFFFFF,0.68f},{HG_SMOKE,0.085f},{HG_SMOKE,0.055f},
          {0xFFFFFF,0.90f},{HG_SMOKE,0.09f},{HG_SMOKE,0.045f},{HG_SMOKE,0.095f},{HG_SMOKE,0.09f},{0x14151A,1},
          {0x464A54,1},{0x636875,1},{0x2F5BEA,1},{0x15803D,1},{HG_SMOKE,0.065f},{HG_SMOKE,0.11f},{0x1B1C22,1},
          {0xFFFFFF,1},{0xFFFFFF,0.95f},{0x2F5BEA,0.12f},{0x2346BA,1},{0xD97706,0.14f},{0x92400E,1},{0xC6C9D2,0.95f},{0xFFFFFF,0.85f} },
        { {0x131418,0.82f},{0xF2F7FF,0.075f},{0xF2F7FF,0.10f},{0xF2F7FF,0.048f},{0xF2F7FF,0.085f},{0xF2F7FF,0.065f},
          {0xF2F7FF,0.13f},{0xF2F7FF,0.10f},{0xF2F7FF,0.065f},{0xF2F7FF,0.17f},{0xF2F7FF,0.11f},{0xFAFAFC,1},
          {0xC6C9D2,1},{0x9EA3B0,1},{0x6E8BFF,1},{0x4ADE80,1},{0xF2F7FF,0.095f},{0xF2F7FF,0.155f},{0xF2F3F5,1},
          {0x141519,1},{0xF2F7FF,0.16f},{0x5B7CFF,0.22f},{0xB8C7FF,1},{0xF2B93C,0.20f},{0xF7D88C,1},{0x3A3C44,0.95f},{0xFFFFFF,0.12f} },
    }; return hg_rgba(t[dark ? 1 : 0][i].h, t[dark ? 1 : 0][i].a);
}

typedef struct {
    uint32_t orig_idx, img_w, img_h; uint64_t kind; bool has_raw, tried_img;
    wchar_t *title, *disp_title, *subtitle, *preview_path, *full_text, *day_label, *raw_text, *app_name, *stats, *haystack;
    wchar_t media_meta[32]; uint8_t *img_px;
} PpRow;
typedef struct { bool is_day; uint32_t idx; float y, h; } PpSlot;
typedef struct { HgRect r; int id; } PpHit;
typedef struct { uint8_t *data; uint64_t len, sel, seq, gen; } PpOpenMsg;
typedef struct {
    PpRow rows[PP_MAX_ROWS]; uint32_t row_n, filt[PP_MAX_ROWS], filt_n, sel; int scopes[5], scope_n, scope, hov_row, hov_hit, press_hit, hit_n;
    PpSlot slots[PP_MAX_ROWS * 2]; uint32_t slot_n, day_n; const wchar_t *days[PP_MAX_ROWS]; float rail_h, rail_scroll, insp_scroll, insp_text_h, dpi;
    wchar_t query[PP_MAX_QUERY]; bool search_focused, show_raw, copied, dark, ui_open, tracking;
    PpHit hits[16]; HgRect search_r, rail_r, insp_r, insp_body_r; HgTrack enter; double last_tick; uint64_t active_gen, copy_gen;
} PpState;

static SRWLOCK g_pp_lock = SRWLOCK_INIT;
static uint64_t g_pp_gen, g_pp_open, g_pp_act, g_pp_act_idx, g_pp_seq, g_pp_cseq, g_pp_swallowed[4];
static HWND g_pp_hwnd; static DWORD g_pp_tid; static _Atomic bool g_pp_search_foc;
static HHOOK g_pp_kb_hook, g_pp_ms_hook; static bool g_pp_cls_reg;
static PpState g_pp; static HgGfx g_pp_gfx; static HgSurface g_pp_surf;
#ifdef HEX_WIN_OVERLAY_TEST
static bool g_pp_test_headless = true;
#endif

static const wchar_t *pp_kind_name(uint64_t k) {
    static const wchar_t *const n[4] = { L"Dictation", L"Screenshot", L"Video", L"Annotation" };
    return n[k <= 3 ? k : 0];
}
static const wchar_t *pp_scope_name(int s) {
    static const wchar_t *const n[5] = { L"All", L"Dictations", L"Shots", L"Videos", L"Annotations" };
    return n[(s >= 0 && s <= 4) ? s : 0];
}
static wchar_t *pp_wdup(const wchar_t *s) {
    if (!s) s = L"";
    size_t n = (wcslen(s) + 1u) * sizeof(wchar_t); wchar_t *p = (wchar_t *)malloc(n);
    if (p) memcpy(p, s, n);
    return p;
}
static void pp_set_foc(PpState *st, bool f) { st->search_focused = f; if (st == &g_pp) atomic_store(&g_pp_search_foc, f); }
static void pp_clear_rows(PpState *st) {
    for (uint32_t i = 0; i < st->row_n; i++) {
        PpRow *r = &st->rows[i]; free(r->title); free(r->disp_title); free(r->subtitle); free(r->preview_path); free(r->full_text);
        free(r->day_label); free(r->raw_text); free(r->app_name); free(r->stats); free(r->haystack); free(r->img_px); memset(r, 0, sizeof(*r)); }
    st->row_n = st->filt_n = st->slot_n = st->day_n = st->sel = 0; st->rail_h = st->rail_scroll = st->insp_scroll = st->insp_text_h = 0;
    st->hov_row = -1; st->hov_hit = st->press_hit = PP_HIT_NONE; st->hit_n = 0;
}

// ---- TSV parser (6 required + 5 optional columns) ----
static wchar_t *pp_unesc(const uint8_t *p, uint64_t n, uint64_t cap) {
    uint64_t mx = cap + 8u, o = 0; uint8_t *buf = (uint8_t *)malloc((size_t)((n < mx ? n : mx) + 1u));
    if (!buf) return pp_wdup(L"");
    for (uint64_t i = 0; i < n && o < mx; i++) {
        uint8_t c = p[i];
        if (c == '\\' && i + 1 < n) {
            uint8_t x = p[i + 1], r = x == 'n' ? '\n' : (x == 'r' ? '\r' : (x == 't' ? '\t' : (x == '\\' ? '\\' : 0)));
            if (r) { buf[o++] = r; i++; continue; }
        }
        buf[o++] = c; }
    uint64_t k = o <= cap ? o : cap;
    if (o > cap) while (k > 0 && (buf[k] & 0xC0u) == 0x80u) k--;
    wchar_t *w = k ? hx_utf8_to_wide(buf, k) : NULL; free(buf); return w ? w : pp_wdup(L"");
}
static uint64_t pp_u64(const uint8_t *p, uint64_t n) {
    uint64_t v = 0;
    for (uint64_t i = 0; i < n && i < 20 && p[i] >= '0' && p[i] <= '9'; i++) {
        uint64_t d = (uint64_t)(p[i] - '0'); if (v > (UINT64_MAX - d) / 10u) return UINT64_MAX; v = v * 10u + d; }
    return v;
}
static bool pp_ends_i(const wchar_t *s, const wchar_t *f) { size_t a = wcslen(s), b = wcslen(f); return a >= b && !_wcsicmp(s + a - b, f); }
static const wchar_t *pp_infer_day(const wchar_t *s) {
    if (!s || !s[0]) return L"";
    if (!_wcsicmp(s, L"just now") || !_wcsicmp(s, L"today") || pp_ends_i(s, L"s ago") || pp_ends_i(s, L"m ago") || pp_ends_i(s, L"h ago")) return L"Today";
    if (!_wcsicmp(s, L"1d ago") || !_wcsicmp(s, L"yesterday")) return L"Yesterday";
    return (pp_ends_i(s, L"d ago") || pp_ends_i(s, L"w ago")) ? L"Earlier" : L"";
}
static const wchar_t *pp_local_day(uint64_t ms) {
    const uint64_t ep = 11644473600000uLL; if (ms > (UINT64_MAX / 10000uLL) - ep) return L"Earlier";
    uint64_t t = (ms + ep) * 10000uLL; FILETIME ft = { (DWORD)t, (DWORD)(t >> 32) }, lft, nft, lnft; SYSTEMTIME d, nw, y; GetSystemTimeAsFileTime(&nft);
    if (!FileTimeToLocalFileTime(&ft, &lft) || !FileTimeToSystemTime(&lft, &d) ||
        !FileTimeToLocalFileTime(&nft, &lnft) || !FileTimeToSystemTime(&lnft, &nw)) return L"Earlier";
    if (d.wYear == nw.wYear && d.wMonth == nw.wMonth && d.wDay == nw.wDay) return L"Today";
    uint64_t yn = ((uint64_t)lnft.dwHighDateTime << 32) | lnft.dwLowDateTime;
    if (yn > 864000000000uLL) {
        yn -= 864000000000uLL; FILETIME yft = { (DWORD)yn, (DWORD)(yn >> 32) };
        if (FileTimeToSystemTime(&yft, &y) && d.wYear == y.wYear && d.wMonth == y.wMonth && d.wDay == y.wDay) return L"Yesterday"; }
    return L"Earlier";
}
static wchar_t *pp_collapse_ws(const wchar_t *s) {
    size_t n = s ? wcslen(s) : 0, k = 0; bool sp = false; wchar_t *o = (wchar_t *)malloc((n + 1u) * sizeof(wchar_t));
    if (!o) return pp_wdup(L"");
    for (size_t i = 0; i < n; i++) { if (iswspace(s[i])) { if (k) sp = true; } else { if (sp) { o[k++] = L' '; sp = false; } o[k++] = s[i]; } }
    o[k] = 0; return o;
}
static bool pp_trimmed_differs(const wchar_t *a, const wchar_t *b) {
    while (*a && iswspace(*a)) a++;
    while (*b && iswspace(*b)) b++;
    size_t al = wcslen(a), bl = wcslen(b);
    while (al && iswspace(a[al - 1])) al--;
    while (bl && iswspace(b[bl - 1])) bl--;
    return al > 0 && (al != bl || wcsncmp(a, b, al) != 0);
}
static uint32_t pp_word_count(const wchar_t *s) {
    uint32_t c = 0; bool in = false;
    for (; s && *s; s++) { if (iswspace(*s)) in = false; else if (!in) { in = true; c++; } } return c;
}
static uint32_t pp_parse_tsv(PpState *st, const uint8_t *b, uint64_t n, bool snap) {
    pp_clear_rows(st); if (!b || !n || n > PP_MAX_TSV) return 0;
    for (uint64_t pos = 0; pos < n && st->row_n < PP_MAX_ROWS; ) {
        uint64_t end = pos; while (end < n && b[end] != '\n') end++; uint64_t len = ((end > pos && b[end - 1] == '\r') ? end - 1 : end) - pos;
        if (!len) { if (end >= n) break; pos = end + 1; continue; } const uint8_t *ln = b + pos; uint64_t fs[11], fl[11], cur = 0; int c = 0;
        for (uint64_t i = 0; i <= len && c < 11; i++) if (i == len || ln[i] == '\t') { fs[c] = cur; fl[c] = i - cur; c++; cur = i + 1; }
        if (c < 6) { pp_clear_rows(st); return 0; } PpRow *r = &st->rows[st->row_n]; memset(r, 0, sizeof(*r));
        r->orig_idx = st->row_n++; uint64_t k = pp_u64(ln + fs[0], fl[0]); r->kind = k <= 3 ? k : 0;
        r->title = pp_unesc(ln + fs[2], fl[2], 1024); r->subtitle = pp_unesc(ln + fs[3], fl[3], 512);
        r->preview_path = (fl[4] && memchr(ln + fs[4], 0, (size_t)fl[4])) ? pp_wdup(L"") : pp_unesc(ln + fs[4], fl[4], 2048);
        r->full_text = pp_unesc(ln + fs[5], fl[5], 1u << 20); r->day_label = c >= 7 ? pp_unesc(ln + fs[6], fl[6], 64) : pp_wdup(L"");
        r->raw_text  = c >= 8 ? pp_unesc(ln + fs[7], fl[7], 1u << 20) : pp_wdup(L"");
        r->app_name  = c >= 9 ? pp_unesc(ln + fs[8], fl[8], 128) : pp_wdup(L"");
        r->stats     = c >= 10 ? pp_unesc(ln + fs[9], fl[9], 128) : pp_wdup(L""); uint64_t at_ms = c >= 11 ? pp_u64(ln + fs[10], fl[10]) : 0;
        if (!r->title || !r->subtitle || !r->preview_path || !r->full_text || !r->day_label || !r->raw_text || !r->app_name || !r->stats) { pp_clear_rows(st); return 0; }
        DWORD attr = r->preview_path[0] ? GetFileAttributesW(r->preview_path) : INVALID_FILE_ATTRIBUTES;
        if (attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_DIRECTORY)) {
            size_t pl = wcslen(r->preview_path) + 24u; wchar_t *np = (wchar_t *)malloc(pl * sizeof(wchar_t));
            if (np) { _snwprintf(np, pl, L"%ls\\contact-sheet.png", r->preview_path); np[pl - 1] = 0; free(r->preview_path); r->preview_path = np; }
        }
        if (!snap && at_ms > 0) { free(r->day_label); r->day_label = pp_wdup(pp_local_day(at_ms)); }
        else if (!r->day_label[0] && c < 7) { free(r->day_label); r->day_label = pp_wdup(pp_infer_day(r->subtitle)); }
        r->disp_title = pp_collapse_ws(r->title[0] ? r->title : r->full_text);
        if (r->disp_title && !r->disp_title[0]) { free(r->disp_title); r->disp_title = pp_wdup(pp_kind_name(r->kind)); }
        if (!r->day_label || !r->disp_title) { pp_clear_rows(st); return 0; }
        r->has_raw = (r->kind == 0 && r->raw_text[0] && pp_trimmed_differs(r->raw_text, r->full_text));
        size_t hl = wcslen(r->title) + wcslen(r->full_text) + wcslen(r->raw_text) + wcslen(r->app_name) + wcslen(r->subtitle) + 6u;
        r->haystack = (wchar_t *)malloc(hl * sizeof(wchar_t));
        if (!r->haystack) { pp_clear_rows(st); return 0; }
        _snwprintf(r->haystack, hl, L"%ls\n%ls\n%ls\n%ls\n%ls", r->title, r->full_text, r->raw_text, r->app_name, r->subtitle);
        r->haystack[hl - 1] = 0; CharLowerBuffW(r->haystack, (DWORD)wcslen(r->haystack));
        pos = end < n ? end + 1 : n; }
    return st->row_n;
}

// ---- WIC image preview loader (PBGRA, scaled <= 800 px) ----
static void pp_load_img(PpRow *r) {
    if (!r || !r->kind || r->kind == 2 || r->tried_img) return;
    r->tried_img = true; if (!r->preview_path || !r->preview_path[0]) return;
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    if (FAILED(chr) && chr != RPC_E_CHANGED_MODE) return;
    bool uninit = (chr == S_OK || chr == S_FALSE);
    IWICImagingFactory *fac = NULL; IWICBitmapDecoder *dec = NULL; IWICBitmapFrameDecode *frm = NULL;
    IWICFormatConverter *cvt = NULL; IWICBitmapScaler *scl = NULL; UINT ow = 0, oh = 0;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateDecoderFromFilename(fac, r->preview_path, NULL, GENERIC_READ, WICDecodeMetadataCacheOnDemand, &dec)) &&
        SUCCEEDED(IWICBitmapDecoder_GetFrame(dec, 0, &frm)) &&
        SUCCEEDED(IWICBitmapFrameDecode_GetSize(frm, &ow, &oh)) && ow && oh && ow <= 16384u && oh <= 16384u &&
        SUCCEEDED(IWICImagingFactory_CreateFormatConverter(fac, &cvt)) &&
        SUCCEEDED(IWICFormatConverter_Initialize(cvt, (IWICBitmapSource *)frm, &GUID_WICPixelFormat32bppPBGRA,
                                                 WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom))) {
        IWICBitmapSource *src = (IWICBitmapSource *)cvt; UINT tw = ow, th = oh; bool scale_ok = true;
        if (ow > 800u || oh > 800u) {
            double sc = 800.0 / (double)(ow > oh ? ow : oh); UINT sw = (UINT)(ow * sc), sh = (UINT)(oh * sc); sw = sw ? sw : 1u; sh = sh ? sh : 1u;
            if (SUCCEEDED(IWICImagingFactory_CreateBitmapScaler(fac, &scl)) &&
                SUCCEEDED(IWICBitmapScaler_Initialize(scl, src, sw, sh, WICBitmapInterpolationModeFant))) { src = (IWICBitmapSource *)scl; tw = sw; th = sh; }
            else scale_ok = false;
        }
        uint8_t *px = scale_ok ? (uint8_t *)malloc((size_t)tw * th * 4u) : NULL;
        if (px && SUCCEEDED(IWICBitmapSource_CopyPixels(src, NULL, tw * 4u, tw * th * 4u, px))) {
            r->img_px = px; r->img_w = tw; r->img_h = th; _snwprintf(r->media_meta, 32, L"%u\u00D7%u", ow, oh); r->media_meta[31] = 0;
        } else free(px); }
    if (scl) IWICBitmapScaler_Release(scl); if (cvt) IWICFormatConverter_Release(cvt);
    if (frm) IWICBitmapFrameDecode_Release(frm); if (dec) IWICBitmapDecoder_Release(dec);
    if (fac) IWICImagingFactory_Release(fac); if (uninit) CoUninitialize();
}

// ---- Filtering & selection ----
static void pp_reveal_sel(PpState *st) {
    if (!st->filt_n || st->sel >= st->filt_n) return;
    float ry = 0, rh = PP_RH, tp = st->day_n ? (PP_DH + 4) : 4, mx = fmaxf(0, st->rail_h - PP_BH);
    for (uint32_t i = 0; i < st->slot_n; i++) if (!st->slots[i].is_day && st->slots[i].idx == st->sel) { ry = st->slots[i].y; rh = st->slots[i].h; break; }
    if (ry < st->rail_scroll + tp) st->rail_scroll = ry - tp;
    else if (ry + rh > st->rail_scroll + PP_BH - 6) st->rail_scroll = ry + rh - PP_BH + 6;
    st->rail_scroll = hg_clampf(st->rail_scroll, 0, mx);
}
static void pp_refilter(PpState *st, int keep_orig, bool to_top) {
    wchar_t ql[PP_MAX_QUERY], *toks[32]; int tn = 0;
    wcsncpy(ql, st->query, PP_MAX_QUERY - 1); ql[PP_MAX_QUERY - 1] = 0; CharLowerBuffW(ql, (DWORD)wcslen(ql));
    for (wchar_t *p = ql; *p && tn < 32; ) {
        while (*p && iswspace(*p)) p++;
        if (!*p) break;
        toks[tn++] = p; while (*p && !iswspace(*p)) p++;
        if (*p) *p++ = 0; }
    st->filt_n = 0;
    for (uint32_t i = 0; i < st->row_n; i++) {
        const PpRow *r = &st->rows[i]; if (st->scope != PP_SCOPE_ALL && (int)(r->kind + 1u) != st->scope) continue;
        bool ok = true; for (int t = 0; t < tn; t++) if (!wcsstr(r->haystack, toks[t])) { ok = false; break; }
        if (ok) st->filt[st->filt_n++] = i; }
    st->sel = 0;
    if (keep_orig >= 0) for (uint32_t i = 0; i < st->filt_n; i++) if ((int)st->rows[st->filt[i]].orig_idx == keep_orig) { st->sel = i; break; }
    st->slot_n = st->day_n = 0; const wchar_t *last = NULL; float y = 0;
    for (uint32_t i = 0; i < st->filt_n; i++) {
        const wchar_t *dl = st->rows[st->filt[i]].day_label;
        if (dl && dl[0] && (!last || wcscmp(dl, last) != 0) && st->day_n < PP_MAX_ROWS) {
            st->slots[st->slot_n++] = (PpSlot){ true, st->day_n, y, PP_DH }; st->days[st->day_n++] = dl; last = dl; y += PP_DH; }
        st->slots[st->slot_n++] = (PpSlot){ false, i, y, PP_RH }; y += PP_RH + PP_RGAP; }
    st->rail_h = y + 6; st->hov_row = -1; st->insp_scroll = 0;
    if (to_top && st->sel < 5) st->rail_scroll = 0; else pp_reveal_sel(st);
}
static void pp_populate(PpState *st, uint64_t sel) {
    bool has[4] = { 0 }; for (uint32_t i = 0; i < st->row_n; i++) if (st->rows[i].kind <= 3) has[st->rows[i].kind] = true;
    st->scope_n = 0; st->scopes[st->scope_n++] = PP_SCOPE_ALL; st->scopes[st->scope_n++] = PP_SCOPE_DICT;
    for (int k = 1; k <= 3; k++) if (has[k]) st->scopes[st->scope_n++] = k + 1;
    st->scope = PP_SCOPE_ALL; st->query[0] = 0; st->show_raw = st->copied = false; pp_set_foc(st, false);
    pp_refilter(st, st->row_n ? (int)st->rows[sel < st->row_n ? sel : st->row_n - 1u].orig_idx : -1, true);
}
static PpRow *pp_cur_row(PpState *st) { return st->sel < st->filt_n ? &st->rows[st->filt[st->sel]] : NULL; }
static const wchar_t *pp_shown_text(const PpState *st, const PpRow *r) {
    return !r ? L"" : ((st->show_raw && r->has_raw) ? r->raw_text : (r->full_text[0] ? r->full_text : r->title));
}
static void pp_add_hit(PpState *st, HgRect r, int id) { if (st->hit_n < 16) st->hits[st->hit_n++] = (PpHit){ r, id }; }
static float pp_btn_w(HgGfx *g, const wchar_t *t, const wchar_t *hint, float fs, float px) {
    float tw = 0, hw = 0; hg_measure_text(g, t, fs, 500u, 0, 0, 0, &tw, NULL);
    if (hint && hint[0]) { hg_measure_text(g, hint, fs - 1, 400u, 0, 0, 0, &hw, NULL); return ceilf(tw) + 6 + ceilf(hw) + px * 2; }
    return ceilf(tw) + px * 2;
}
static void pp_draw_btn(PpState *st, HgGfx *g, HgRect r, float rad, int id, int kind,
                        const wchar_t *t, const wchar_t *hint, float fs, bool ok_fg, float hair) {
    pp_add_hit(st, r, id); bool d = st->dark, hov = (st->hov_hit == id), dn = (st->press_hit == id);
    HgColor bg = { 0, 0, 0, 0 }, fg = pp_c(d, ok_fg ? PPC_OK : PPC_TEXT);
    if (kind == PP_BTN_PRI) { bg = pp_c(d, PPC_BTNC); bg.a = dn ? 0.78f : (hov ? 0.90f : 1.0f); fg = pp_c(d, PPC_BTNCFG); }
    else if (kind == PP_BTN_N) bg = pp_c(d, dn ? PPC_PRESS : (hov ? PPC_BTNH : PPC_BTN));
    else if (kind == PP_BTN_SEG) bg = pp_c(d, PPC_SEG);
    else { if (dn || hov) bg = pp_c(d, dn ? PPC_PRESS : PPC_HOV); if (!ok_fg) fg = pp_c(d, hov ? PPC_TEXT : PPC_MUTED); }
    if (bg.a > 0) hg_fill_rrect(g, r, rad, bg);
    if ((kind == PP_BTN_SEG && !d) || kind == PP_BTN_N) hg_stroke_rrect(g, hg_inset(r, hair * 0.5f, hair * 0.5f), rad, hair, pp_c(d, PPC_HAIR));
    if (!hint || !hint[0]) { hg_draw_text(g, t, r, fs, 500u, fg, 2, 2, 0, 0); return; }
    float tw = 0, hw = 0; hg_measure_text(g, t, fs, 500u, 0, 0, 0, &tw, NULL); hg_measure_text(g, hint, fs - 1, 400u, 0, 0, 0, &hw, NULL);
    float x = r.l + roundf((hg_rw(r) - (tw + 6 + hw)) * 0.5f); hg_draw_text(g, t, hg_rc(x, r.t, tw + 2, hg_rh(r)), fs, 500u, fg, 0, 2, 0, 0);
    HgColor hc = fg; hc.a = kind == PP_BTN_PRI ? 0.62f : 0.55f;
    hg_draw_text(g, hint, hg_rc(x + tw + 6, r.t + 0.5f, hw + 2, hg_rh(r)), fs - 1, 400u, hc, 0, 2, 0, 0);
}
static void pp_draw_sb(HgGfx *g, bool d, HgRect v, float ch, float sc) {
    float vh = hg_rh(v); if (ch <= vh + 1) return; float th = fmaxf(24, vh * (vh / ch)), ty = v.t + (sc / (ch - vh)) * (vh - th);
    hg_fill_rrect(g, hg_rc(v.r - 5, ty + 2, 3, th - 4), 1.5f, d ? hg_rgba(0xF2F7FFu, 0.28f) : hg_rgba(HG_SMOKE, 0.24f));
}

// ---- Production draw function (shared by live WM_PAINT and offscreen PNG tests) ----
static void pp_draw_rail(PpState *st, HgGfx *g, bool has_q, float hair) {
    bool d = st->dark; int cur_d = -1, nxt_d = -1; float push = 0, sy = st->rail_scroll;
    for (uint32_t i = 0; i < st->slot_n; i++) {
        if (!st->slots[i].is_day) continue;
        if (st->slots[i].y <= sy + 0.5f) cur_d = (int)i; else { nxt_d = (int)i; break; }
    }
    if (cur_d >= 0 && nxt_d >= 0) push = fminf(0, st->slots[nxt_d].y - sy - PP_DH);
    float clip_t = PP_SH + ((cur_d >= 0 && sy > 0.5f) ? fmaxf(0, PP_DH + push) : 0); hg_push_clip(g, (HgRect){ 0, clip_t, PP_RW, PP_SH + PP_BH });
    for (uint32_t i = 0; i < st->slot_n; i++) {
        PpSlot sl = st->slots[i]; float y = PP_SH + sl.y - sy;
        if (y + sl.h < clip_t - 2 || y > PP_SH + PP_BH + 2) continue;
        if (sl.is_day) {
            if ((int)i != cur_d) hg_draw_text(g, st->days[sl.idx], hg_rc(PP_PAD, y, PP_RW - PP_PAD * 2, sl.h), 11, 600u, pp_c(d, PPC_FAINT), 0, 2, HG_TF_ELLIPSIS, 0);
            continue; }
        uint32_t fi = sl.idx; PpRow *r = &st->rows[st->filt[fi]];
        bool sel = (fi == st->sel), hov = (!sel && (int)fi == st->hov_row), thumb = (r->kind != 0); HgRect rr = hg_rc(PP_IN, y, PP_RW - PP_IN * 2, sl.h);
        if (sel || hov) hg_fill_rrect(g, rr, PP_R1, pp_c(d, sel ? PPC_SEL : PPC_HOV));
        if (sel) {
            hg_stroke_rrect(g, hg_inset(rr, hair * 0.5f, hair * 0.5f), PP_R1, hair, pp_c(d, PPC_SELB));
            hg_fill_rrect(g, hg_rc(rr.l + 1, y + (sl.h - 18) * 0.5f, 3, 18), 1.5f, pp_c(d, PPC_ACC)); }
        float tw = rr.r - (thumb ? 8 + PP_TW + 10 : PP_RPX) - PP_TX, mh = 0; hg_measure_text(g, r->disp_title, 13, 400u, tw, HG_TF_WRAP, PP_LH, NULL, &mh);
        bool one = (mh <= PP_LH + 3); float th = one ? PP_LH : PP_LH * 2, ty = one ? roundf(y + (PP_RH - PP_LH - 17) * 0.5f) : (y + 8);
        if (!has_q && fi < 9u) {
            HgRect kr = hg_rc(rr.l + PP_RPX, ty, PP_DIG, PP_DIG); wchar_t ds[2] = { (wchar_t)(L'1' + fi), 0 };
            if (sel) hg_fill_rrect(g, kr, PP_RS, pp_c(d, PPC_HAIR));
            hg_draw_text(g, ds, kr, 11, 500u, pp_c(d, sel ? PPC_TEXT : PPC_FAINT), 2, 2, HG_TF_TABULAR, 0); }
        if (thumb) {
            HgRect tr = hg_rc(rr.r - 8 - PP_TW, roundf(y + (PP_RH - PP_TH) * 0.5f), PP_TW, PP_TH);
            hg_fill_rrect(g, tr, PP_R2, pp_c(d, PPC_WELL)); pp_load_img(r);
            if (r->img_px) hg_draw_pbgra(g, r->img_px, r->img_w, r->img_h, tr, PP_R2, true, 1);
            else hg_draw_icon(g, r->kind == 2 ? 0xE714 : 0xEB9F, tr, 13, pp_c(d, PPC_FAINT));
            hg_stroke_rrect(g, hg_inset(tr, hair * 0.5f, hair * 0.5f), PP_R2, hair, pp_c(d, PPC_HAIR)); }
        hg_draw_text(g, r->disp_title, hg_rc(PP_TX, ty, tw, th), 13, sel ? 500u : 400u, pp_c(d, PPC_TEXT), 0, 0, HG_TF_WRAP | HG_TF_ELLIPSIS | HG_TF_CLIP, PP_LH);
        const wchar_t *lead = r->app_name[0] ? r->app_name : (r->kind ? pp_kind_name(r->kind) : L""); wchar_t meta[256];
        if (lead[0] && r->subtitle[0]) _snwprintf(meta, 256, L"%ls \u00B7 %ls", lead, r->subtitle);
        else _snwprintf(meta, 256, L"%ls", lead[0] ? lead : (r->subtitle[0] ? r->subtitle : pp_kind_name(r->kind)));
        meta[255] = 0;
        hg_draw_text(g, meta, hg_rc(PP_TX, ty + th + 2, tw, 15), 11, 400u, pp_c(d, sel ? PPC_MUTED : PPC_FAINT), 0, 2, HG_TF_ELLIPSIS | HG_TF_TABULAR | HG_TF_CLIP, 0);
    }
    hg_pop_clip(g);
    if (cur_d >= 0) {
        hg_push_clip(g, hg_rc(0, PP_SH, PP_RW, fmaxf(0, PP_DH + push)));
        hg_draw_text(g, st->days[st->slots[cur_d].idx], hg_rc(PP_PAD, PP_SH + push, PP_RW - PP_PAD * 2, PP_DH), 11, 600u, pp_c(d, PPC_FAINT), 0, 2, HG_TF_ELLIPSIS, 0);
        hg_pop_clip(g); }
    pp_draw_sb(g, d, st->rail_r, st->rail_h, st->rail_scroll);
    hg_draw_line(g, (HgPt){ PP_IN, PP_SH + PP_BH }, (HgPt){ PP_RW - PP_IN, PP_SH + PP_BH }, hair, pp_c(d, PPC_HAIR), false);
}
static void pp_draw_insp(PpState *st, HgGfx *g, float hair) {
    bool d = st->dark; HgRect ip = st->insp_r; hg_fill_rrect(g, ip, PP_R1, pp_c(d, PPC_PANE));
    hg_stroke_rrect(g, hg_inset(ip, hair * 0.5f, hair * 0.5f), PP_R1, hair, pp_c(d, PPC_PANEB)); PpRow *r = pp_cur_row(st); if (!r) return;
    const wchar_t *tag = pp_kind_name(r->kind); float tgw = 0; hg_measure_text(g, tag, 11, 500u, 0, 0, 0, &tgw, NULL); tgw = ceilf(tgw) + 16;
    HgRect tr = hg_rc(ip.r - PP_BIN - tgw, ip.t + PP_BIN, tgw, 22); bool info = (r->kind == 1 || r->kind == 3), warn = (r->kind == 2);
    hg_fill_rrect(g, tr, PP_R2, pp_c(d, info ? PPC_IBG : (warn ? PPC_WBG : PPC_WELL)));
    hg_draw_text(g, tag, tr, 11, 500u, pp_c(d, info ? PPC_IFG : (warn ? PPC_WFG : PPC_MUTED)), 2, 2, 0, 0);
    const wchar_t *hdr = r->app_name[0] ? r->app_name : ((r->kind && r->title[0]) ? r->title : tag);
    hg_draw_text(g, hdr, hg_rc(ip.l + PP_PAD, ip.t + PP_BIN, tr.l - 8 - (ip.l + PP_PAD), 22), 14, 600u, pp_c(d, PPC_TEXT), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    if (r->kind) pp_load_img(r);
    const wchar_t *shown = pp_shown_text(st, r); uint32_t wc = pp_word_count(r->kind ? r->full_text : shown);
    wchar_t meta[320] = L"", wbuf[32] = L""; if (wc) _snwprintf(wbuf, 32, wc == 1 ? L"1 word" : L"%u words", wc);
    const wchar_t *pts[5] = { r->day_label, r->subtitle, wbuf, r->media_meta, r->stats };
    for (int k = 0; k < 5; k++) if (pts[k] && pts[k][0]) { if (meta[0]) wcsncat(meta, L" \u00B7 ", 319 - wcslen(meta)); wcsncat(meta, pts[k], 319 - wcslen(meta)); }
    hg_draw_text(g, meta, hg_rc(ip.l + PP_PAD, ip.t + 34, hg_rw(ip) - PP_PAD * 2, 16), 11.5f, 400u, pp_c(d, PPC_FAINT), 0, 2, HG_TF_ELLIPSIS | HG_TF_TABULAR | HG_TF_CLIP, 0);
    hg_draw_line(g, (HgPt){ ip.l + PP_BIN, ip.t + 56 }, (HgPt){ ip.r - PP_BIN, ip.t + 56 }, hair, pp_c(d, PPC_HAIR), false);
    float ay = ip.b - PP_BIN - PP_AH, bt = ip.t + 64, bb = ay - PP_BIN;
    if (!r->kind) {
        HgRect br = { ip.l + PP_PAD, bt, ip.r - PP_PAD, bb }; st->insp_body_r = br; float th = 0;
        hg_measure_text(g, shown, 13.5f, 400u, hg_rw(br) - 6, HG_TF_WRAP, 21, NULL, &th);
        st->insp_text_h = th + 8; st->insp_scroll = hg_clampf(st->insp_scroll, 0, fmaxf(0, st->insp_text_h - hg_rh(br))); hg_push_clip(g, br);
        hg_draw_text(g, shown, hg_rc(br.l, br.t - st->insp_scroll, hg_rw(br) - 6, st->insp_text_h), 13.5f, 400u, pp_c(d, PPC_TEXT), 0, 0, HG_TF_WRAP, 21);
        hg_pop_clip(g); pp_draw_sb(g, d, (HgRect){ ip.l, bt, ip.r - 2, bb }, st->insp_text_h, st->insp_scroll);
    } else {
        HgRect pic = hg_rc(ip.l + PP_BIN, bt, hg_rw(ip) - PP_BIN * 2, fminf(PP_PMAX, bb - bt - 40));
        pp_add_hit(st, pic, PP_HIT_PIC); float ih = hg_rh(pic);
        if (!r->img_px) {
            hg_fill_rrect(g, pic, PP_R2, pp_c(d, PPC_WELL)); hg_stroke_rrect(g, hg_inset(pic, hair * 0.5f, hair * 0.5f), PP_R2, hair, pp_c(d, PPC_HAIR));
            float my = (pic.t + pic.b) * 0.5f; hg_draw_icon(g, warn ? 0xE714 : 0xEB9F, hg_rc(pic.l, my - 22, hg_rw(pic), 26), 22, pp_c(d, PPC_FAINT));
            hg_draw_text(g, warn ? L"Open to view video" : L"Preview unavailable", hg_rc(pic.l, my + 6, hg_rw(pic), 18), 11.5f, 400u, pp_c(d, PPC_FAINT), 2, 2, 0, 0);
        } else {
            ih = roundf((float)r->img_h * fminf(hg_rw(pic) / (float)r->img_w, hg_rh(pic) / (float)r->img_h));
            HgRect well = hg_rc(pic.l, pic.t, hg_rw(pic), ih);
            hg_fill_rrect(g, well, PP_R2, pp_c(d, PPC_WELL)); hg_draw_pbgra(g, r->img_px, r->img_w, r->img_h, well, PP_R2, false, 1);
            hg_stroke_rrect(g, hg_inset(well, hair * 0.5f, hair * 0.5f), PP_R2, hair, pp_c(d, PPC_HAIR)); }
        const wchar_t *cap = r->full_text[0] ? r->full_text : (r->app_name[0] ? r->title : L""); float cy = pic.t + ih + 12, mh = bb - cy;
        if (cap[0] && mh >= 18) hg_draw_text(g, cap, hg_rc(ip.l + PP_PAD, cy, hg_rw(ip) - PP_PAD * 2, fminf(mh, 80)),
            r->full_text[0] ? 13 : 12, 400u, pp_c(d, r->full_text[0] ? PPC_TEXT : PPC_MUTED), 0, 0, HG_TF_WRAP | HG_TF_ELLIPSIS | HG_TF_CLIP, 20);
    }
    if (r->has_raw) {
        float w0 = pp_btn_w(g, L"Cleaned", NULL, 11.5f, 9), w1 = pp_btn_w(g, L"Raw", NULL, 11.5f, 9);
        HgRect seg = hg_rc(ip.l + PP_BIN, ay, w0 + w1 + PP_SEGIN * 3, PP_AH); hg_fill_rrect(g, seg, PP_R2, pp_c(d, PPC_WELL));
        pp_draw_btn(st, g, hg_rc(seg.l + PP_SEGIN, ay + PP_SEGIN, w0, PP_AH - PP_SEGIN * 2), PP_RS, PP_HIT_CLEAN, st->show_raw ? PP_BTN_GHOST : PP_BTN_SEG, L"Cleaned", NULL, 11.5f, false, hair);
        pp_draw_btn(st, g, hg_rc(seg.l + PP_SEGIN * 2 + w0, ay + PP_SEGIN, w1, PP_AH - PP_SEGIN * 2), PP_RS, PP_HIT_RAW, st->show_raw ? PP_BTN_SEG : PP_BTN_GHOST, L"Raw", NULL, 11.5f, false, hair);
    }
    float bx = ip.r - PP_BIN, pw = pp_btn_w(g, L"Paste", L"Enter", 12, 11); bx -= pw;
    pp_draw_btn(st, g, hg_rc(bx, ay, pw, PP_AH), PP_R2, PP_HIT_PASTE, PP_BTN_PRI, L"Paste", L"Enter", 12, false, hair);
    const wchar_t *ct = st->copied ? L"Copied" : L"Copy", *ch = st->copied ? NULL : L"Ctrl+C"; float cpw = pp_btn_w(g, ct, ch, 12, 10); bx -= 6 + cpw;
    pp_draw_btn(st, g, hg_rc(bx, ay, cpw, PP_AH), PP_R2, PP_HIT_COPY, PP_BTN_N, ct, ch, 12, st->copied, hair);
    if (r->kind) { float ow = pp_btn_w(g, L"Open", NULL, 12, 10); bx -= 6 + ow; pp_draw_btn(st, g, hg_rc(bx, ay, ow, PP_AH), PP_R2, PP_HIT_OPEN, PP_BTN_N, L"Open", NULL, 12, false, hair); }
}
static void pp_draw(PpState *st, HgGfx *g, float dpi, bool standalone_frame) {
    bool d = st->dark, layer = false; float hair = dpi >= 144 ? (96.0f / dpi) : 1.0f, t = (float)hg_unit(st->enter.x);
    st->hit_n = 0; HgRect card = hg_rc(0, 0, PP_W, PP_H);
    if (standalone_frame) { hg_fill_rrect(g, card, PP_RAD, pp_c(d, PPC_WASH)); layer = hg_push_rrect_layer(g, card, PP_RAD, t); }
    else {
        hg_fill_rect(g, card, pp_c(d, PPC_WASH));
        if (t < 0.999f) {
            float sc = 0.975f + 0.025f * t; HgMat m = { sc, 0, 0, sc, PP_W * 0.5f * (1 - sc), PP_H * 0.5f * (1 - sc) + (1 - t) * 5 };
            hg_set_transform(g, &m); layer = hg_push_rrect_layer(g, card, 0, t); }
    }
    hg_draw_line(g, (HgPt){ PP_RAD, hair * 0.5f }, (HgPt){ PP_W - PP_RAD, hair * 0.5f }, hair, pp_c(d, PPC_SHEEN), false);
    HgRect f = hg_rc(PP_IN, PP_IN, PP_W - PP_IN * 2, PP_SH - PP_IN * 2); st->search_r = f; hg_fill_rrect(g, f, PP_R1, pp_c(d, PPC_FIELD));
    hg_stroke_rrect(g, hg_inset(f, hair * 0.5f, hair * 0.5f), PP_R1, hair, pp_c(d, st->search_focused ? PPC_ACC : PPC_FIELDB));
    hg_draw_icon(g, 0xE721, hg_rc(f.l + PP_RPX, f.t, PP_DIG, hg_rh(f)), 13.5f, pp_c(d, PPC_MUTED)); float rx = f.r - PP_CHIN;
    for (int i = st->scope_n - 1; i >= 0; i--) {
        int sc = st->scopes[i]; const wchar_t *lbl = pp_scope_name(sc); float bw = pp_btn_w(g, lbl, NULL, 11.5f, 9); rx -= bw;
        pp_draw_btn(st, g, hg_rc(rx, f.t + PP_CHIN, bw, PP_CH), PP_RS, PP_HIT_CHIP0 + sc, sc == st->scope ? PP_BTN_SEG : PP_BTN_GHOST, lbl, NULL, 11.5f, false, hair);
        rx -= 2; }
    bool has_q = st->query[0] != 0; wchar_t cnt[40];
    if (has_q || st->scope != PP_SCOPE_ALL) _snwprintf(cnt, 40, L"%u of %u", st->filt_n, st->row_n);
    else _snwprintf(cnt, 40, st->row_n == 1 ? L"1 item" : L"%u items", st->row_n);
    cnt[39] = 0; float cw = 0; hg_measure_text(g, cnt, 11.5f, 400u, 0, HG_TF_TABULAR, 0, &cw, NULL); rx -= ceilf(cw) + 10;
    hg_draw_text(g, cnt, hg_rc(rx, f.t, ceilf(cw) + 2, hg_rh(f)), 11.5f, 400u, pp_c(d, PPC_FAINT), 0, 2, HG_TF_TABULAR, 0); float qr = rx - 8;
    if (has_q) {
        HgRect cr = hg_rc(qr - 20, f.t + (hg_rh(f) - 20) * 0.5f, 20, 20); pp_add_hit(st, cr, PP_HIT_CLEAR);
        hg_fill_ellipse(g, (cr.l + cr.r) * 0.5f, (cr.t + cr.b) * 0.5f, 8.5f, 8.5f, pp_c(d, st->hov_hit == PP_HIT_CLEAR ? PPC_BTNH : PPC_WELL));
        hg_draw_icon(g, 0xE711, cr, 8.5f, pp_c(d, PPC_MUTED)); qr -= 24; }
    if (qr > PP_TX + 8) {
        hg_draw_text(g, has_q ? st->query : L"Type to filter", hg_rc(PP_TX, f.t, qr - PP_TX, hg_rh(f)), 13.5f, 400u, pp_c(d, has_q ? PPC_TEXT : PPC_FAINT), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        if (st->search_focused) {
            float qw = 0; if (has_q) hg_measure_text(g, st->query, 13.5f, 400u, 0, 0, 0, &qw, NULL);
            float cx = fminf(qr - 1, PP_TX + qw + 1), cy = (f.t + f.b) * 0.5f;
            hg_draw_line(g, (HgPt){ cx, cy - 8 }, (HgPt){ cx, cy + 8 }, 1.5f, pp_c(d, PPC_ACC), false);
        }
    }
    st->rail_r = hg_rc(0, PP_SH, PP_RW, PP_BH); st->insp_r = hg_rc(PP_RW, PP_SH, PP_W - PP_RW - PP_IN, PP_H - PP_SH - PP_IN); st->insp_body_r = hg_rc(0, 0, 0, 0);
    if (!st->filt_n) {
        float cy = roundf(PP_SH + PP_BH * 0.5f); hg_draw_icon(g, 0xE721, hg_rc(0, cy - 46, PP_W, 32), 26, pp_c(d, PPC_FAINT));
        hg_draw_text(g, st->row_n ? L"No matches" : L"Nothing here yet", hg_rc(0, cy - 6, PP_W, 22), 15, 500u, pp_c(d, PPC_TEXT), 2, 2, 0, 0);
        if (st->row_n) hg_draw_text(g, L"Press Esc to clear filter", hg_rc(0, cy + 18, PP_W, 18), 12, 400u, pp_c(d, PPC_FAINT), 2, 2, 0, 0);
    } else { pp_draw_rail(st, g, has_q, hair); pp_draw_insp(st, g, hair); }
    float fy = PP_H - PP_FH, hx = PP_PAD; wchar_t dk[8] = L""; PpRow *cr = pp_cur_row(st);
    if (!has_q && st->filt_n) { uint32_t l = st->filt_n < 9u ? st->filt_n : 9u; _snwprintf(dk, 8, l == 1 ? L"1" : L"1-%u", l); }
    const wchar_t *hk[4] = { dk[0] ? dk : NULL, (cr && cr->has_raw) ? L"Tab" : NULL, (st->scope_n > 1 && !st->search_focused) ? L"\u2190\u2192" : NULL, L"Esc" };
    const wchar_t *hl[4] = { L"Paste", st->show_raw ? L"Cleaned" : L"Raw", L"Filter", has_q ? L"Clear" : L"Close" };
    for (int i = 0; i < 4; i++) if (hk[i]) {
        float kw = 0, lw = 0; hg_measure_text(g, hk[i], 10.5f, 600u, 0, HG_TF_TABULAR, 0, &kw, NULL); hg_measure_text(g, hl[i], 10.5f, 400u, 0, 0, 0, &lw, NULL);
        if (hx + kw + 4 + lw > PP_RW - 6) break;
        hg_draw_text(g, hk[i], hg_rc(hx, fy, kw + 2, PP_FH), 10.5f, 600u, pp_c(d, PPC_MUTED), 0, 2, HG_TF_TABULAR, 0);
        hg_draw_text(g, hl[i], hg_rc(hx + kw + 4, fy, lw + 2, PP_FH), 10.5f, 400u, pp_c(d, PPC_FAINT), 0, 2, 0, 0); hx += kw + 4 + lw + 12;
    }
    if (layer) hg_pop_layer(g);
    hg_set_transform(g, &k_hg_ident);
    if (standalone_frame) hg_stroke_rrect(g, hg_inset(card, hair * 0.5f, hair * 0.5f), PP_RAD, hair, pp_c(d, PPC_BORDER));
}

// ---- Actions, keyboard, mouse & non-activating hooks ----
static void pp_invalidate(void) { if (g_pp_hwnd) InvalidateRect(g_pp_hwnd, NULL, FALSE); }
static void pp_unhook(void) {
    hex_mac_hotkey_set_picker_intercept(NULL);
    if (g_pp_kb_hook) { UnhookWindowsHookEx(g_pp_kb_hook); g_pp_kb_hook = NULL; }
    if (g_pp_ms_hook) { UnhookWindowsHookEx(g_pp_ms_hook); g_pp_ms_hook = NULL; } memset(g_pp_swallowed, 0, sizeof(g_pp_swallowed));
}
static void pp_destroy_ui(void) {
    pp_unhook(); g_pp.ui_open = false; g_pp.copy_gen++; atomic_store(&g_pp_search_foc, false);
    AcquireSRWLockExclusive(&g_pp_lock); HWND h = g_pp_hwnd; g_pp_hwnd = NULL; g_pp_tid = 0; ReleaseSRWLockExclusive(&g_pp_lock);
    if (h) { KillTimer(h, PP_TMR_ANIM); KillTimer(h, PP_TMR_COPY); DestroyWindow(h); }
    pp_clear_rows(&g_pp); hg_surf_free(&g_pp_surf); hg_gfx_free(&g_pp_gfx);
}
static void pp_emit(PpState *st, uint64_t act, bool close) {
    if (!st->ui_open || (act != 4u && st->sel >= st->filt_n)) return;
    uint64_t orig = st->sel < st->filt_n ? (uint64_t)st->rows[st->filt[st->sel]].orig_idx : UINT64_MAX, agen = st->active_gen;
    if (close) pp_destroy_ui();
    bool wake = false; AcquireSRWLockExclusive(&g_pp_lock);
    if (g_pp_open && agen == g_pp_gen) { g_pp_act = act; g_pp_act_idx = orig; if (close) { g_pp_open = 0; g_pp_gen++; } wake = true; }
    ReleaseSRWLockExclusive(&g_pp_lock); if (wake) hex_mac_wake_ui();
}
static void pp_do_action(PpState *st, int id) {
    if (id == PP_HIT_CLEAR) { st->query[0] = 0; pp_set_foc(st, false); pp_refilter(st, -1, true); pp_invalidate(); return; }
    if (id >= PP_HIT_CHIP0 && id <= PP_HIT_CHIP0 + 4) { int sc = id - PP_HIT_CHIP0; if (sc != st->scope) { st->scope = sc; pp_refilter(st, -1, true); pp_invalidate(); } return; }
    if (id == PP_HIT_CLEAN || id == PP_HIT_RAW) { st->show_raw = (id == PP_HIT_RAW); st->insp_scroll = 0; pp_invalidate(); return; }
    PpRow *r = pp_cur_row(st); if (!r) return; bool raw = r->has_raw && st->show_raw;
    if (id == PP_HIT_PASTE) pp_emit(st, raw ? 5u : 1u, true);
    else if ((id == PP_HIT_OPEN || id == PP_HIT_PIC) && r->kind) pp_emit(st, 3u, true);
    else if (id == PP_HIT_COPY) { pp_emit(st, raw ? 6u : 2u, false); st->copied = true; st->copy_gen++; if (g_pp_hwnd) SetTimer(g_pp_hwnd, PP_TMR_COPY, 1100u, NULL); pp_invalidate(); }
}
static void pp_select(PpState *st, int idx) {
    if (!st->filt_n) return;
    idx = idx < 0 ? 0 : ((uint32_t)idx >= st->filt_n ? (int)st->filt_n - 1 : idx);
    if ((uint32_t)idx != st->sel) { st->sel = (uint32_t)idx; st->insp_scroll = 0; st->copied = false; pp_reveal_sel(st); pp_invalidate(); }
}
static void pp_step_scope(PpState *st, int d) {
    if (st->scope_n <= 1) return;
    int cur = 0; for (int i = 0; i < st->scope_n; i++) if (st->scopes[i] == st->scope) { cur = i; break; }
    int nxt = cur + d < 0 ? 0 : (cur + d >= st->scope_n ? st->scope_n - 1 : cur + d);
    if (st->scopes[nxt] != st->scope) { st->scope = st->scopes[nxt]; pp_refilter(st, -1, true); pp_invalidate(); }
}
static bool pp_handle_vk(PpState *st, UINT vk, bool ctrl, bool shift) {
    if (!st->ui_open) return false;
    if (ctrl) {
        if (shift) return false;
        if (vk == 'C' || vk == 'O' || vk == VK_RETURN) { pp_do_action(st, vk == 'C' ? PP_HIT_COPY : (vk == 'O' ? PP_HIT_OPEN : PP_HIT_PASTE)); return true; }
        if (vk == VK_BACK && st->query[0]) {
            size_t n = wcslen(st->query); while (n && iswspace(st->query[n - 1])) n--;
            while (n && !iswspace(st->query[n - 1])) n--;
            st->query[n] = 0; if (!n) pp_set_foc(st, false); pp_refilter(st, -1, true); pp_invalidate(); return true;
        }
        return false;
    }
    if (vk == VK_ESCAPE) { if (st->query[0]) pp_do_action(st, PP_HIT_CLEAR); else pp_emit(st, 4u, true); return true; }
    if (vk == VK_UP || vk == VK_DOWN) { pp_select(st, (int)st->sel + (vk == VK_DOWN ? 1 : -1)); return true; }
    if (vk == VK_PRIOR || vk == VK_NEXT) { pp_select(st, (int)st->sel + (vk == VK_NEXT ? 5 : -5)); return true; }
    if (vk == VK_RETURN) { pp_do_action(st, PP_HIT_PASTE); return true; } PpRow *r = pp_cur_row(st);
    if (vk == VK_TAB && !shift && r && r->has_raw) { pp_do_action(st, st->show_raw ? PP_HIT_CLEAN : PP_HIT_RAW); return true; }
    if (vk == VK_BACK) {
        size_t n = wcslen(st->query);
        if (n) { st->query[n - 1] = 0; if (n == 1) pp_set_foc(st, false); pp_refilter(st, -1, true); pp_invalidate(); return true; }
        return st->search_focused;
    }
    if (!st->search_focused && (vk == VK_LEFT || vk == VK_RIGHT)) { pp_step_scope(st, vk == VK_LEFT ? -1 : 1); return true; }
    if (!st->search_focused && (vk == VK_HOME || vk == VK_END)) { pp_select(st, vk == VK_HOME ? 0 : (int)st->filt_n - 1); return true; }
    return false;
}
static bool pp_handle_char(PpState *st, wchar_t ch, bool shift) {
    if (!st->ui_open || ch < 0x20 || ch == 0x7F) return false;
    if (!st->search_focused) {
        if (!shift && (ch == L'j' || ch == L'k')) { pp_select(st, (int)st->sel + (ch == L'j' ? 1 : -1)); return true; }
        if (!shift && !st->query[0] && ch >= L'1' && ch <= L'9') {
            uint32_t i = (uint32_t)(ch - L'1'); if (i < st->filt_n) { pp_select(st, (int)i); pp_do_action(st, PP_HIT_PASTE); } return true;
        }
        if (ch == L'/') { pp_set_foc(st, true); pp_invalidate(); return true; }
    }
    size_t n = wcslen(st->query);
    if (n + 1u < PP_MAX_QUERY) {
        st->query[n] = ch; st->query[n + 1] = 0; pp_set_foc(st, true);
        PpRow *r = pp_cur_row(st); pp_refilter(st, r ? (int)r->orig_idx : -1, true); pp_invalidate();
    }
    return true;
}
static int pp_hit_at(const PpState *st, float x, float y) {
    for (int i = st->hit_n - 1; i >= 0; i--) if (hg_pt_in(st->hits[i].r, x, y)) return st->hits[i].id;
    return PP_HIT_NONE;
}
static int pp_row_at(const PpState *st, float x, float y) {
    if (!st->filt_n || !hg_pt_in(st->rail_r, x, y) || x < PP_IN || x > PP_RW - PP_IN) return -1;
    if (st->day_n && st->rail_scroll > 0.5f && y < PP_SH + PP_DH) return -1;
    float ry = y - PP_SH + st->rail_scroll;
    for (uint32_t i = 0; i < st->slot_n; i++) if (ry >= st->slots[i].y && ry < st->slots[i].y + st->slots[i].h) return st->slots[i].is_day ? -1 : (int)st->slots[i].idx;
    return -1;
}
static uint64_t pp_hotkey_intercept(uint64_t kind, uint64_t kvk, uint64_t mods, uint64_t active) {
    if (!active || kind != 1u || mods != 0u) return 0u;
    AcquireSRWLockShared(&g_pp_lock); HWND h = g_pp_hwnd; ReleaseSRWLockShared(&g_pp_lock);
    if (!h) return 0u;
    if (kvk == 53u) { PostMessageW(h, PP_WM_KEY, VK_ESCAPE, 0); return 1u; }
    if (kvk == 49u && atomic_load(&g_pp_search_foc)) { PostMessageW(h, PP_WM_CHAR, L' ', 0); return 1u; } return 0u;
}
static LRESULT CALLBACK pp_kb_proc(int code, WPARAM wp, LPARAM lp) {
    if (code != HC_ACTION || !lp || !g_pp.ui_open || !g_pp_hwnd) return CallNextHookEx(NULL, code, wp, lp);
    const KBDLLHOOKSTRUCT *k = (const KBDLLHOOKSTRUCT *)lp;
    if (k->dwExtraInfo == (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG || k->vkCode >= 256u) return CallNextHookEx(NULL, code, wp, lp);
    UINT vk = k->vkCode; uint64_t bit = 1uLL << (vk & 63u); size_t wi = vk >> 6;
    if (wp == WM_KEYUP || wp == WM_SYSKEYUP) {
        if (g_pp_swallowed[wi] & bit) { g_pp_swallowed[wi] &= ~bit; return 1; } return CallNextHookEx(NULL, code, wp, lp);
    }
    if (wp != WM_KEYDOWN && wp != WM_SYSKEYDOWN) return CallNextHookEx(NULL, code, wp, lp);
    bool alt = (k->flags & LLKHF_ALTDOWN) || (GetAsyncKeyState(VK_MENU) & 0x8000);
    bool win = ((GetAsyncKeyState(VK_LWIN) | GetAsyncKeyState(VK_RWIN)) & 0x8000) != 0;
    bool ctrl = (GetAsyncKeyState(VK_CONTROL) & 0x8000) != 0, shift = (GetAsyncKeyState(VK_SHIFT) & 0x8000) != 0;
    if (alt && vk == VK_TAB) { PostMessageW(g_pp_hwnd, PP_WM_DISMISS, 0, 0); return CallNextHookEx(NULL, code, wp, lp); }
    if (alt || win) return CallNextHookEx(NULL, code, wp, lp);
    if (ctrl) {
        if (!shift && (vk == 'C' || vk == 'O' || vk == VK_RETURN || (vk == VK_BACK && g_pp.query[0]))) { g_pp_swallowed[wi] |= bit; PostMessageW(g_pp_hwnd, PP_WM_KEY, vk, 1); return 1; }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    PpRow *cr = pp_cur_row(&g_pp);
    if (vk == VK_ESCAPE || vk == VK_UP || vk == VK_DOWN || vk == VK_RETURN || vk == VK_PRIOR || vk == VK_NEXT || vk == VK_BACK ||
        (vk == VK_TAB && !shift && cr && cr->has_raw) || (!g_pp.search_focused && (vk == VK_LEFT || vk == VK_RIGHT || vk == VK_HOME || vk == VK_END))) {
        g_pp_swallowed[wi] |= bit; PostMessageW(g_pp_hwnd, PP_WM_KEY, vk, shift ? 2 : 0); return 1;
    }
    BYTE ks[256] = { 0 }; if (shift) ks[VK_SHIFT] = 0x80; if (GetKeyState(VK_CAPITAL) & 1) ks[VK_CAPITAL] = 1;
    HWND fg = GetForegroundWindow(); wchar_t out[4] = { 0 };
    if (ToUnicodeEx(vk, k->scanCode, ks, out, 4, 0x4u, GetKeyboardLayout(fg ? GetWindowThreadProcessId(fg, NULL) : 0)) == 1 && out[0] >= 0x20 && out[0] != 0x7F) {
        g_pp_swallowed[wi] |= bit; PostMessageW(g_pp_hwnd, PP_WM_CHAR, (WPARAM)out[0], shift ? 1 : 0); return 1;
    }
    return CallNextHookEx(NULL, code, wp, lp);
}
static LRESULT CALLBACK pp_ms_proc(int code, WPARAM wp, LPARAM lp) {
    if (code == HC_ACTION && lp && g_pp.ui_open && g_pp_hwnd && (wp == WM_LBUTTONDOWN || wp == WM_RBUTTONDOWN || wp == WM_MBUTTONDOWN)) {
        const MSLLHOOKSTRUCT *ms = (const MSLLHOOKSTRUCT *)lp; RECT wr;
        if (ms->dwExtraInfo != (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG && GetWindowRect(g_pp_hwnd, &wr) && !PtInRect(&wr, ms->pt))
            PostMessageW(g_pp_hwnd, PP_WM_DISMISS, 0, 0);
    }
    return CallNextHookEx(NULL, code, wp, lp);
}

// ---- Window procedure & exported C ABI ----
static void pp_drop(uint64_t gen) {
    bool w = false; AcquireSRWLockExclusive(&g_pp_lock);
    if (g_pp_gen == gen && g_pp_open) { g_pp_open = 0; w = true; } ReleaseSRWLockExclusive(&g_pp_lock); if (w) hex_mac_wake_ui();
}
static uint64_t pp_open_on_ui(const uint8_t *data, uint64_t len, uint64_t sel, uint64_t seq, uint64_t gen);
static LRESULT CALLBACK pp_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    float sc = g_pp.dpi > 0 ? (96.0f / g_pp.dpi) : 1.0f;
    switch (msg) {
    case WM_MOUSEACTIVATE: return MA_NOACTIVATE;
    case WM_ERASEBKGND:    return 1;
    case WM_PAINT: {
        PAINTSTRUCT ps; HDC dc = BeginPaint(hwnd, &ps); RECT cr; GetClientRect(hwnd, &cr);
        if (hg_surf_ensure(&g_pp_surf, cr.right - cr.left, cr.bottom - cr.top) && hg_gfx_begin(&g_pp_gfx, &g_pp_surf, g_pp.dpi)) {
            pp_draw(&g_pp, &g_pp_gfx, g_pp.dpi, false); if (hg_gfx_end(&g_pp_gfx)) hg_surf_blit(dc, &g_pp_surf);
        }
        EndPaint(hwnd, &ps); return 0;
    }
    case WM_TIMER:
        if (wp == PP_TMR_ANIM) {
            double now = hg_now_sec(), dt = g_pp.last_tick > 0 ? now - g_pp.last_tick : 0.008; g_pp.last_tick = now;
            if (!hg_step(&g_pp.enter, HG_C_ENTER, dt, 0.003)) { KillTimer(hwnd, PP_TMR_ANIM); g_pp.last_tick = 0; }
        } else if (wp == PP_TMR_COPY) { KillTimer(hwnd, PP_TMR_COPY); g_pp.copied = false; }
        pp_invalidate(); return 0;
    case WM_MOUSEMOVE: {
        if (!g_pp.tracking) { TRACKMOUSEEVENT t = { sizeof(t), TME_LEAVE, hwnd, 0 }; TrackMouseEvent(&t); g_pp.tracking = true; }
        float x = GET_X_LPARAM(lp) * sc, y = GET_Y_LPARAM(lp) * sc; int hh = pp_hit_at(&g_pp, x, y), hr = hh ? -1 : pp_row_at(&g_pp, x, y);
        if (hh != g_pp.hov_hit || hr != g_pp.hov_row) { g_pp.hov_hit = hh; g_pp.hov_row = hr; pp_invalidate(); } return 0;
    }
    case WM_MOUSELEAVE: g_pp.tracking = false; if (g_pp.hov_hit || g_pp.hov_row != -1) { g_pp.hov_hit = 0; g_pp.hov_row = -1; pp_invalidate(); } return 0;
    case WM_LBUTTONDOWN: case WM_LBUTTONDBLCLK: {
        float x = GET_X_LPARAM(lp) * sc, y = GET_Y_LPARAM(lp) * sc; int hh = pp_hit_at(&g_pp, x, y);
        if (hh) { g_pp.press_hit = hh; SetCapture(hwnd); pp_invalidate(); return 0; }
        if (hg_pt_in(g_pp.search_r, x, y)) { pp_set_foc(&g_pp, true); pp_invalidate(); return 0; } int hr = pp_row_at(&g_pp, x, y);
        if (hr >= 0) { pp_set_foc(&g_pp, false); pp_select(&g_pp, hr); if (msg == WM_LBUTTONDBLCLK) pp_do_action(&g_pp, PP_HIT_PASTE); else pp_invalidate(); }
        return 0;
    }
    case WM_LBUTTONUP:
        if (g_pp.press_hit) {
            int id = g_pp.press_hit; g_pp.press_hit = 0; if (GetCapture() == hwnd) ReleaseCapture();
            if (pp_hit_at(&g_pp, GET_X_LPARAM(lp) * sc, GET_Y_LPARAM(lp) * sc) == id) pp_do_action(&g_pp, id); else pp_invalidate();
        }
        return 0;
    case WM_CAPTURECHANGED: if ((HWND)lp != hwnd && g_pp.press_hit) { g_pp.press_hit = 0; pp_invalidate(); } return 0;
    case WM_MOUSEWHEEL: {
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt); float dy = -(float)GET_WHEEL_DELTA_WPARAM(wp) / 120.0f * 48.0f;
        if (hg_pt_in(g_pp.insp_r, pt.x * sc, pt.y * sc) && hg_rh(g_pp.insp_body_r) > 1)
            g_pp.insp_scroll = hg_clampf(g_pp.insp_scroll + dy, 0, fmaxf(0, g_pp.insp_text_h - hg_rh(g_pp.insp_body_r)));
        else g_pp.rail_scroll = hg_clampf(g_pp.rail_scroll + dy, 0, fmaxf(0, g_pp.rail_h - PP_BH));
        pp_invalidate(); return 0;
    }
    case WM_SETCURSOR: if (LOWORD(lp) == HTCLIENT) { SetCursor(LoadCursorW(NULL, g_pp.hov_hit ? IDC_HAND : IDC_ARROW)); return TRUE; } break;
    case WM_DPICHANGED: {
        g_pp.dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96); const RECT *sr = (const RECT *)lp;
        SetWindowPos(hwnd, HWND_TOPMOST, sr ? sr->left : 0, sr ? sr->top : 0, (int)lroundf(PP_W * g_pp.dpi / 96), (int)lroundf(PP_H * g_pp.dpi / 96), SWP_NOACTIVATE | (sr ? 0u : SWP_NOMOVE));
        pp_invalidate(); return 0;
    }
    case WM_SETTINGCHANGE:
        if (lp && !wcscmp((const wchar_t *)lp, L"ImmersiveColorSet")) { g_pp.dark = hx_win_apps_use_dark_theme(); hg_win_apply_acrylic(hwnd, g_pp.dark); pp_invalidate(); }
        return 0;
    case PP_WM_KEY:     (void)pp_handle_vk(&g_pp, (UINT)wp, (lp & 1) != 0, (lp & 2) != 0); return 0;
    case PP_WM_CHAR:    (void)pp_handle_char(&g_pp, (wchar_t)wp, lp != 0); return 0;
    case PP_WM_DISMISS: pp_emit(&g_pp, 4u, true); return 0;
    case PP_WM_OPEN: { PpOpenMsg *m = (PpOpenMsg *)lp; if (m) { (void)pp_open_on_ui(m->data, m->len, m->sel, m->seq, m->gen); free(m->data); free(m); } return 0; }
    case PP_WM_CLOSE: { AcquireSRWLockShared(&g_pp_lock); bool c = ((uint64_t)wp >= g_pp_seq && (uint64_t)lp == g_pp_gen); ReleaseSRWLockShared(&g_pp_lock); if (c) pp_destroy_ui(); return 0; }
    case WM_CLOSE: pp_emit(&g_pp, 4u, true); return 0;
    case WM_NCDESTROY: {
        RemovePropW(hwnd, L"NonRudeHWND");
        pp_unhook(); g_pp.ui_open = false; atomic_store(&g_pp_search_foc, false);
        bool owned = false; AcquireSRWLockExclusive(&g_pp_lock);
        if (g_pp_hwnd == hwnd) { g_pp_hwnd = NULL; g_pp_tid = 0; g_pp_open = 0; g_pp_gen++; owned = true; }
        ReleaseSRWLockExclusive(&g_pp_lock);
        if (owned) { pp_clear_rows(&g_pp); hg_surf_free(&g_pp_surf); hg_gfx_free(&g_pp_gfx); hex_mac_wake_ui(); }
        break;
    }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}
static uint64_t pp_open_on_ui(const uint8_t *data, uint64_t len, uint64_t sel, uint64_t seq, uint64_t gen) {
    AcquireSRWLockShared(&g_pp_lock); bool ok = (seq == g_pp_seq && seq > g_pp_cseq && gen == g_pp_gen); ReleaseSRWLockShared(&g_pp_lock);
    if (!ok) return 0; if (!pp_parse_tsv(&g_pp, data, len, false)) { pp_destroy_ui(); pp_drop(gen); return 0; } hx_win_init_once();
    if (!g_pp_cls_reg) {
        WNDCLASSEXW wc = { .cbSize = sizeof(wc), .style = CS_DBLCLKS, .lpfnWndProc = pp_wnd_proc, .hInstance = GetModuleHandleW(NULL), .lpszClassName = PP_CLASS };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_pp_cls_reg = true;
    }
    POINT mp = { 0, 0 }; (void)GetCursorPos(&mp); RECT wa; hg_win_work_area(mp, &wa); g_pp.dark = hx_win_apps_use_dark_theme();
    if (!g_pp_hwnd) {
        HWND h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, PP_CLASS, L"Blood Hex Paste Picker",
                                 WS_POPUP, wa.left, wa.top, (int)PP_W, (int)PP_H, NULL, NULL, GetModuleHandleW(NULL), NULL);
        if (!h) { pp_clear_rows(&g_pp); pp_drop(gen); return 0; }
        AcquireSRWLockExclusive(&g_pp_lock);
        bool cur = (seq == g_pp_seq && seq > g_pp_cseq && gen == g_pp_gen);
        if (cur) { g_pp_hwnd = h; g_pp_tid = GetCurrentThreadId(); }
        ReleaseSRWLockExclusive(&g_pp_lock);
        if (!cur) { DestroyWindow(h); pp_clear_rows(&g_pp); return 0; }
    }
    g_pp.dpi = hg_win_dpi(g_pp_hwnd); int pw = (int)lroundf(PP_W * g_pp.dpi / 96), ph = (int)lroundf(PP_H * g_pp.dpi / 96);
    SetWindowPos(g_pp_hwnd, HWND_TOPMOST, wa.left + ((wa.right - wa.left) - pw) / 2, wa.top + ((wa.bottom - wa.top) - ph) / 2, pw, ph, SWP_NOACTIVATE);
    hg_win_apply_acrylic(g_pp_hwnd, g_pp.dark); g_pp.active_gen = gen; g_pp.ui_open = true; g_pp.copy_gen++; pp_populate(&g_pp, sel);
    bool rm = hg_reduce_motion(); g_pp.enter = rm ? hg_at(1.0) : hg_from(0.0, 1.0); g_pp.last_tick = 0;
    pp_unhook(); hex_mac_hotkey_set_picker_intercept(pp_hotkey_intercept);
#ifdef HEX_WIN_OVERLAY_TEST
    if (!g_pp_test_headless)
#endif
    {
        HINSTANCE hi = GetModuleHandleW(NULL); g_pp_kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, pp_kb_proc, hi, 0);
        g_pp_ms_hook = SetWindowsHookExW(WH_MOUSE_LL, pp_ms_proc, hi, 0); ShowWindow(g_pp_hwnd, SW_SHOWNOACTIVATE);
        if (!rm) SetTimer(g_pp_hwnd, PP_TMR_ANIM, 8u, NULL);
        pp_invalidate();
    }
    return 1;
}
uint64_t hex_mac_paste_picker_open(const uint8_t *rows_tsv, uint64_t len, uint64_t selected_idx) {
    if (!rows_tsv || !len || len > PP_MAX_TSV) return 0;
    AcquireSRWLockExclusive(&g_pp_lock); g_pp_act = g_pp_act_idx = 0; g_pp_open = 1;
    uint64_t s = ++g_pp_seq, g = ++g_pp_gen; HWND h = g_pp_hwnd; DWORD tid = g_pp_tid; ReleaseSRWLockExclusive(&g_pp_lock);
    if (h && tid && tid != GetCurrentThreadId()) {
        PpOpenMsg *m = (PpOpenMsg *)calloc(1, sizeof(*m)); uint8_t *cp = m ? (uint8_t *)malloc((size_t)len) : NULL;
        if (!m || !cp) { free(cp); free(m); pp_drop(g); return 0; }
        memcpy(cp, rows_tsv, (size_t)len); *m = (PpOpenMsg){ cp, len, selected_idx, s, g };
        if (!PostMessageW(h, PP_WM_OPEN, 0, (LPARAM)m)) { free(cp); free(m); pp_drop(g); return 0; } return 1;
    }
    return pp_open_on_ui(rows_tsv, len, selected_idx, s, g);
}
uint64_t hex_mac_paste_picker_close(void) {
    AcquireSRWLockExclusive(&g_pp_lock); g_pp_open = g_pp_act = g_pp_act_idx = 0;
    uint64_t s = ++g_pp_seq, g = ++g_pp_gen; g_pp_cseq = s; HWND h = g_pp_hwnd; DWORD tid = g_pp_tid; ReleaseSRWLockExclusive(&g_pp_lock);
    if (!h) return 1;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(h, PP_WM_CLOSE, (WPARAM)s, (LPARAM)g); return 1; }
    pp_destroy_ui(); return 1;
}
uint64_t hex_mac_paste_picker_is_open(void) { AcquireSRWLockShared(&g_pp_lock); uint64_t v = g_pp_open; ReleaseSRWLockShared(&g_pp_lock); return v; }
uint64_t hex_mac_paste_picker_poll(uint64_t *out_words, uint64_t cap) {
    if (!out_words || cap < 2u) return 0;
    AcquireSRWLockExclusive(&g_pp_lock); uint64_t a = g_pp_act, i = g_pp_act_idx; g_pp_act = g_pp_act_idx = 0; ReleaseSRWLockExclusive(&g_pp_lock);
    out_words[0] = a; out_words[1] = i; return a;
}
