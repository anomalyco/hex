// Windows 11 floating quick-access capture thumbnail stack (Direct2D + DirectWrite + WIC + OLE drag).
// Mirrors mac/thumb_stack_mac.m: non-activating layered cards in any CapsuleCorner, blurred cover &
// hover variants, hover action pucks + Copy pill, auto-dismiss paused on hover, and CF_HDROP drag.
// Exports exact 9 ABI symbols: hex_mac_thumb_{push,poll,clear,set_auto_close,set_confirm_delete,resolve_delete,set_stack_order,show_hint,set_display}.
#include "glass_win.h"
#include "drag_drop_win.h"
#include <windowsx.h>
#include <wincodec.h>
#include <limits.h>
#include <stdio.h>

#define TS_CLASS L"BloodHexThumbCardWnd"
enum {
    TS_MAX_CARDS = 6, TS_RING_N = 32, TS_PATH_CAP = 4096u,
    TS_MAX_BYTES = 256u * 1024u * 1024u, TS_MAX_DIM = 16384u, TS_THUMB_MAX = 480u,
};
static const float TS_W = 204.0f, TS_H = 144.0f, TS_R = 16.0f, TS_INSET = 24.0f, TS_GAP = 12.0f;
static const float TS_PAD = 18.0f, TS_TGT = 44.0f, TS_CORNER = 2.0f, TS_CFACE = 28.0f, TS_EFACE = 32.0f;
static const float TS_COPY_W = 96.0f, TS_COPY_H = 36.0f;
static const double TS_AUTO_CLOSE_SEC = 30.0, TS_COPIED_SEC = 1.6;

enum { TS_ACT_OPEN = 1, TS_ACT_COPY = 2, TS_ACT_PIN = 3, TS_ACT_TRASH = 4, TS_ACT_REVEAL = 5 };
enum { TS_HIT_NONE = 0, TS_HIT_DISMISS, TS_HIT_PIN, TS_HIT_COPY, TS_HIT_EDIT, TS_HIT_TRASH, TS_HIT_TRAIL };
enum { TS_TMR_ANIM = 1, TS_TMR_IDLE = 2, TS_TMR_COPY = 3 };
enum { TS_WM_PUSH = WM_APP + 80, TS_WM_CLEAR, TS_WM_SYNC_AUTO, TS_WM_RESOLVE_DEL };
enum { TS_CMD_OPEN = 1, TS_CMD_COPY, TS_CMD_PIN, TS_CMD_REVEAL, TS_CMD_DISMISS, TS_CMD_TRASH };

typedef struct { uint64_t action; uint32_t len; char path[TS_PATH_CAP]; } TsSlot;
typedef struct {
    HWND hwnd; HgSurface surf; char *path_u8; wchar_t *path_w;
    uint64_t kind, token, file_bytes;
    double duration_sec, stay_left, stay_t0, last_anim;
    bool has_audio, has_duration, stay_run, dark, hovered, menu_open, dragging, copied, delete_pending, tracking, down;
    int hov_hit, prs_hit, win_x, win_y; POINT down_pt; float dpi; HgTrack ax, ay, aa;
    uint8_t *src_px, *cov_px, *hov_px; uint32_t sw, sh, cw, ch, hw, hh;
} TsCard;

typedef struct { char *u8; wchar_t *w; uint64_t kind, corner, token; } TsPushMsg;
typedef struct { char *u8; bool deleted; } TsResolveMsg;

static SRWLOCK g_ts_lock = SRWLOCK_INIT;
static TsSlot g_ts_ring[TS_RING_N];
static uint32_t g_ts_head, g_ts_tail, g_ts_cnt;
static uint64_t g_ts_seq, g_ts_clear_seq, g_ts_corner = 3;
static _Atomic bool g_ts_auto_close = false;
static _Atomic bool g_ts_confirm_delete = false;
static bool g_ts_confirming = false;
static TsCard *g_ts_cards[TS_MAX_CARDS];
static int g_ts_n; static HWND g_ts_any_hwnd; static DWORD g_ts_tid; static bool g_ts_cls_reg;
static RECT g_ts_wa = { 0, 0, 1920, 1040 }; static HgGfx g_ts_gfx;
#ifdef HEX_WIN_OVERLAY_TEST
static bool g_ts_test_headless = true;
static bool g_ts_test_confirm_rc = false;
static inline bool ts_headless(void) { return g_ts_test_headless; }
#else
static inline bool ts_headless(void) { return false; }
#endif

static void ts_enqueue(uint64_t action, const char *u8, uint64_t token) {
    if (!token || !u8 || !u8[0]) return;
    uint64_t n = hex_utf8_safe_prefix(u8, (uint64_t)strlen(u8), TS_PATH_CAP);
    if (!n) return;
    AcquireSRWLockExclusive(&g_ts_lock);
    if (token <= g_ts_clear_seq) { ReleaseSRWLockExclusive(&g_ts_lock); return; }
    if (g_ts_cnt >= TS_RING_N) { g_ts_head = (g_ts_head + 1u) % TS_RING_N; g_ts_cnt--; }
    TsSlot *s = &g_ts_ring[g_ts_tail];
    s->action = action; s->len = (uint32_t)n;
    memcpy(s->path, u8, (size_t)n);
    g_ts_tail = (g_ts_tail + 1u) % TS_RING_N; g_ts_cnt++;
    ReleaseSRWLockExclusive(&g_ts_lock);
    hex_mac_wake_ui();
}

// ---- Fast 3-pass separable box blur for cover & hover variants (PBGRA) ----
static void ts_blur_pass(const uint8_t *src, uint8_t *dst, int w, int h, int r, bool horiz) {
    int outer = horiz ? h : w, inner = horiz ? w : h, div = 2 * r + 1;
    for (int o = 0; o < outer; o++) {
        int sum[4] = { 0, 0, 0, 0 };
        for (int k = -r; k <= r; k++) {
            int i = k < 0 ? 0 : (k >= inner ? inner - 1 : k);
            const uint8_t *p = src + ((size_t)(horiz ? o * w + i : i * w + o)) * 4u;
            sum[0] += p[0]; sum[1] += p[1]; sum[2] += p[2]; sum[3] += p[3];
        }
        for (int i = 0; i < inner; i++) {
            uint8_t *d = dst + ((size_t)(horiz ? o * w + i : i * w + o)) * 4u;
            d[0] = (uint8_t)(sum[0] / div); d[1] = (uint8_t)(sum[1] / div);
            d[2] = (uint8_t)(sum[2] / div); d[3] = (uint8_t)(sum[3] / div);
            int i0 = i - r; if (i0 < 0) i0 = 0;
            int i1 = i + r + 1; if (i1 >= inner) i1 = inner - 1;
            const uint8_t *p0 = src + ((size_t)(horiz ? o * w + i0 : i0 * w + o)) * 4u;
            const uint8_t *p1 = src + ((size_t)(horiz ? o * w + i1 : i1 * w + o)) * 4u;
            for (int c = 0; c < 4; c++) sum[c] += (int)p1[c] - (int)p0[c];
        }
    }
}

static uint8_t *ts_make_blurred(const uint8_t *src, uint32_t sw, uint32_t sh,
                                uint32_t dw, uint32_t dh, float zoom, int rad) {
    size_t sz = (size_t)dw * dh * 4u;
    uint8_t *a = (uint8_t *)malloc(sz), *b = (uint8_t *)malloc(sz);
    if (!a || !b) { free(a); free(b); return NULL; }
    float sc = zoom > 1.0f ? fmaxf((float)dw * zoom / (float)sw, (float)dh * zoom / (float)sh)
                           : fminf((float)dw / (float)sw, (float)dh / (float)sh);
    float ox = ((float)sw - (float)dw / sc) * 0.5f, oy = ((float)sh - (float)dh / sc) * 0.5f;
    for (uint32_t y = 0; y < dh; y++) {
        int sy = (int)hg_clampf(oy + ((float)y + 0.5f) / sc, 0.0f, (float)(sh - 1u));
        for (uint32_t x = 0; x < dw; x++) {
            int sx = (int)hg_clampf(ox + ((float)x + 0.5f) / sc, 0.0f, (float)(sw - 1u));
            memcpy(a + ((size_t)y * dw + x) * 4u, src + ((size_t)sy * sw + sx) * 4u, 4u);
        }
    }
    for (int p = 0; p < 3; p++) { ts_blur_pass(a, b, (int)dw, (int)dh, rad, true); ts_blur_pass(b, a, (int)dw, (int)dh, rad, false); }
    free(b); return a;
}

static HgRect ts_fit_rect(uint32_t sw, uint32_t sh, HgRect box) {
    float bw = hg_rw(box), bh = hg_rh(box);
    if (!sw || !sh || bw <= 0 || bh <= 0) return hg_rc(0, 0, 0, 0);
    float sc = fminf(bw / (float)sw, bh / (float)sh);
    float fw = (float)sw * sc, fh = (float)sh * sc;
    return hg_rc(box.l + (bw - fw) * 0.5f, box.t + (bh - fh) * 0.5f, fw, fh);
}

static void ts_build_variants(TsCard *c) {
    free(c->cov_px); free(c->hov_px); c->cov_px = c->hov_px = NULL;
    c->cw = c->ch = c->hw = c->hh = 0;
    if (!c->src_px || !c->sw || !c->sh) return;
    HgRect fit = ts_fit_rect(c->sw, c->sh, hg_rc(0, 0, TS_W, TS_H));
    if (hg_rw(fit) < TS_W - 0.5f || hg_rh(fit) < TS_H - 0.5f) {
        c->cw = 102u; c->ch = 72u;
        c->cov_px = ts_make_blurred(c->src_px, c->sw, c->sh, c->cw, c->ch, 1.3f, 5);
    }
    uint32_t hw = (uint32_t)fmaxf(1.0f, roundf(hg_rw(fit)));
    uint32_t hh = (uint32_t)fmaxf(1.0f, roundf(hg_rh(fit)));
    c->hw = hw; c->hh = hh;
    c->hov_px = ts_make_blurred(c->src_px, c->sw, c->sh, hw, hh, 1.0f, 2);
}

static void ts_load_media(TsCard *c) {
    if (!c || !c->path_w || !c->path_w[0]) return;
    HANDLE hf = CreateFileW(c->path_w, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, NULL,
                            OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (hf == INVALID_HANDLE_VALUE) return;
    BY_HANDLE_FILE_INFORMATION fi;
    if (GetFileType(hf) != FILE_TYPE_DISK || !GetFileInformationByHandle(hf, &fi) ||
        (fi.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))) { CloseHandle(hf); return; }
    uint64_t fsz = ((uint64_t)fi.nFileSizeHigh << 32) | fi.nFileSizeLow;
    c->file_bytes = fsz;
    if (c->kind == 1u || fsz == 0 || fsz > TS_MAX_BYTES) { CloseHandle(hf); return; }

    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    bool uninit = (chr == S_OK || chr == S_FALSE);
    if (FAILED(chr) && chr != RPC_E_CHANGED_MODE) { CloseHandle(hf); return; }
    IWICImagingFactory *fac = NULL; IWICBitmapDecoder *dec = NULL; IWICBitmapFrameDecode *frm = NULL;
    IWICFormatConverter *cvt = NULL; IWICBitmapScaler *scl = NULL; UINT ow = 0, oh = 0;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateDecoderFromFileHandle(fac, (ULONG_PTR)hf, NULL, WICDecodeMetadataCacheOnDemand, &dec)) &&
        SUCCEEDED(IWICBitmapDecoder_GetFrame(dec, 0, &frm)) &&
        SUCCEEDED(IWICBitmapFrameDecode_GetSize(frm, &ow, &oh)) && ow && oh && ow <= TS_MAX_DIM && oh <= TS_MAX_DIM &&
        SUCCEEDED(IWICImagingFactory_CreateFormatConverter(fac, &cvt)) &&
        SUCCEEDED(IWICFormatConverter_Initialize(cvt, (IWICBitmapSource *)frm, &GUID_WICPixelFormat32bppPBGRA,
                                                 WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom))) {
        IWICBitmapSource *src = (IWICBitmapSource *)cvt; UINT tw = ow, th = oh; bool scale_ok = true;
        if (ow > TS_THUMB_MAX || oh > TS_THUMB_MAX) {
            double sc = (double)TS_THUMB_MAX / (double)(ow > oh ? ow : oh);
            UINT sw = (UINT)fmax(1.0, floor((double)ow * sc)), sh = (UINT)fmax(1.0, floor((double)oh * sc));
            if (SUCCEEDED(IWICImagingFactory_CreateBitmapScaler(fac, &scl)) &&
                SUCCEEDED(IWICBitmapScaler_Initialize(scl, src, sw, sh, WICBitmapInterpolationModeFant))) { src = (IWICBitmapSource *)scl; tw = sw; th = sh; }
            else scale_ok = false;
        }
        size_t bytes = (size_t)tw * th * 4u;
        uint8_t *px = (scale_ok && bytes <= (size_t)UINT_MAX) ? (uint8_t *)malloc(bytes) : NULL;
        if (px && SUCCEEDED(IWICBitmapSource_CopyPixels(src, NULL, tw * 4u, (UINT)bytes, px))) {
            c->src_px = px; c->sw = tw; c->sh = th; ts_build_variants(c);
        } else free(px);
    }
    if (scl) IWICBitmapScaler_Release(scl); if (cvt) IWICFormatConverter_Release(cvt);
    if (frm) IWICBitmapFrameDecode_Release(frm); if (dec) IWICBitmapDecoder_Release(dec);
    if (fac) IWICImagingFactory_Release(fac); if (uninit) CoUninitialize(); CloseHandle(hf);
}

// ---- Geometry, hit-testing & drawing ----
static bool ts_is_active(const TsCard *c) { return (c->hovered || c->menu_open) && !c->dragging; }

static HgRect ts_hit_rect(int id) {
    float x0 = TS_PAD, y0 = TS_PAD;
    float right = TS_W - TS_CORNER - TS_TGT, bot = TS_H - TS_CORNER - TS_TGT;
    float cy = (TS_H - 2.0f * TS_TGT) * 0.5f;
    switch (id) {
    case TS_HIT_DISMISS: return hg_rc(x0 + TS_CORNER, y0 + TS_CORNER, TS_TGT, TS_TGT);
    case TS_HIT_PIN:     return hg_rc(x0 + right, y0 + TS_CORNER, TS_TGT, TS_TGT);
    case TS_HIT_COPY:    return hg_rc(x0 + (TS_W - TS_COPY_W) * 0.5f, y0 + cy, TS_COPY_W, TS_TGT);
    case TS_HIT_EDIT:    return hg_rc(x0 + (TS_W - TS_TGT) * 0.5f, y0 + cy + TS_TGT, TS_TGT, TS_TGT);
    case TS_HIT_TRASH:   return hg_rc(x0 + TS_CORNER, y0 + bot, TS_TGT, TS_TGT);
    case TS_HIT_TRAIL:   return hg_rc(x0 + right, y0 + bot, TS_TGT, TS_TGT);
    default:             return hg_rc(0, 0, 0, 0);
    }
}

static int ts_hit_test(const TsCard *c, float dx, float dy) {
    if (!ts_is_active(c)) return TS_HIT_NONE;
    for (int id = TS_HIT_DISMISS; id <= TS_HIT_TRAIL; id++) {
        if (id == TS_HIT_PIN && c->kind == 1u) continue;
        if (hg_pt_in(ts_hit_rect(id), dx, dy)) return id;
    }
    return TS_HIT_NONE;
}

static void ts_fmt_dur(double sec, wchar_t *out, size_t cap) {
    uint64_t ms = sec > 0.0 ? (uint64_t)llround(sec * 1000.0) : 0u;
    uint64_t s = (ms + 999u) / 1000u;
    _snwprintf(out, cap, L"%llu:%02llu", (unsigned long long)(s / 60u), (unsigned long long)(s % 60u));
    out[cap - 1] = 0;
}

static void ts_fmt_size(uint64_t bytes, wchar_t *out, size_t cap) {
    double mb = (double)bytes / 1000000.0;
    if (mb < 1.0) _snwprintf(out, cap, L"%.0f KB", fmax(1.0, ceil((double)bytes / 1000.0)));
    else if (mb < 1000.0) _snwprintf(out, cap, L"%.0f MB", round(mb));
    else _snwprintf(out, cap, L"%.1f GB", mb / 1000.0);
    out[cap - 1] = 0;
}

static void ts_draw_badge(const TsCard *c, HgGfx *g, HgRect card) {
    bool note = (c->kind == 2u);
    if (!note && (c->kind != 1u || (!c->has_duration && c->file_bytes == 0))) return;
    wchar_t lead[24] = L"", sz[24] = L"";
    if (note) wcscpy(lead, L"Annotation");
    else if (c->has_duration) ts_fmt_dur(c->duration_sec, lead, 24);
    else if (c->file_bytes > 0) ts_fmt_size(c->file_bytes, lead, 24);
    if (!note && c->has_duration && c->file_bytes > 0) ts_fmt_size(c->file_bytes, sz, 24);
    bool sound = !note && c->has_audio;
    float lw = 0, sw = 0, th = 0, px = 8.0f, gap = 6.0f, spk = 12.0f, h = 20.0f;
    hg_measure_text(g, lead, 10.5f, 600u, 140.0f, HG_TF_TABULAR, 0, &lw, &th);
    if (sz[0]) hg_measure_text(g, sz, 10.5f, 500u, 80.0f, HG_TF_TABULAR, 0, &sw, &th);
    float pw = fminf(TS_W - 24.0f, 2.0f * px + ceilf(lw) + (sound ? spk + 4.0f : 0.0f) + (sz[0] ? gap + ceilf(sw) : 0.0f));
    HgRect pr = hg_rc(card.r - 8.0f - pw, card.t + 8.0f, pw, h);
    hg_fill_rrect(g, pr, h * 0.5f, hg_rgba(HG_SMOKE, 0.64f));
    hg_stroke_rrect(g, hg_inset(pr, 0.25f, 0.25f), h * 0.5f, 0.5f, hg_gray(255, 0.16f));
    float x = pr.l + px;
    if (sound) { hg_draw_icon(g, 0xE767, hg_rc(x, pr.t, spk, h), 9.5f, hg_gray(255, HG_INK)); x += spk + 4.0f; }
    hg_draw_text(g, lead, hg_rc(x, pr.t, ceilf(lw) + 2.0f, h), 10.5f, 600u, hg_gray(255, HG_INK), HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR, 0);
    if (sz[0]) {
        float sx = x + ceilf(lw) + gap;
        hg_draw_text(g, sz, hg_rc(sx, pr.t, fmaxf(1.0f, pr.r - px - sx + 1.0f), h), 10.5f, 500u,
                     hg_gray(255, HG_INK_2), HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR | HG_TF_ELLIPSIS, 0);
    }
}

static void ts_draw_copy_pill(const TsCard *c, HgGfx *g, HgRect card) {
    bool hov = c->hov_hit == TS_HIT_COPY, prs = c->prs_hit == TS_HIT_COPY;
    float k = prs ? 0.94f : 1.0f;
    float mid_y = card.t + (TS_H - 2.0f * TS_TGT) * 0.5f + TS_TGT * 0.5f;
    float w = TS_COPY_W * k, h = TS_COPY_H * k;
    HgRect r = hg_rc(card.l + (TS_W - w) * 0.5f, mid_y - h * 0.5f, w, h);
    hg_draw_shadow_rrect(g, r, h * 0.5f, 6.0f, 2.0f, 0.28f);
    HgColor bg = prs ? hg_gray(224, 0.98f) : (hov ? hg_gray(255, 1.0f) : hg_gray(244, 0.96f));
    hg_fill_rrect(g, r, h * 0.5f, bg);
    const wchar_t *lbl = c->copied ? L"Copied" : L"Copy";
    float lw = 0, th = 0;
    hg_measure_text(g, lbl, 12.5f, 600u, w, 0, 0, &lw, &th);
    float x = roundf(r.l + (w - (13.0f + 6.0f + lw)) * 0.5f);
    HgColor ink = hg_rgba(0x101014u, 0.95f);
    hg_draw_icon(g, c->copied ? 0xE73E : 0xE8C8, hg_rc(x, r.t, 13.0f, h), 12.0f, c->copied ? hg_rgba(0x1B8F45u, 1.0f) : ink);
    hg_draw_text(g, lbl, hg_rc(x + 19.0f, r.t, lw + 2.0f, h), 12.5f, 600u, ink, HG_AL_LEFT, HG_VA_CENTER, 0, 0);
}

static void ts_draw_card(const TsCard *c, HgGfx *g, float dpi, float auto_frac) {
    float hair = 96.0f / fmaxf(48.0f, dpi);
    HgRect card = hg_rc(TS_PAD, TS_PAD, TS_W, TS_H);
    bool active = ts_is_active(c);
    hg_draw_shadow_rrect(g, card, TS_R, c->dark ? 14.0f : 13.0f, c->dark ? 5.0f : 4.0f, c->dark ? 0.44f : 0.22f);
    hg_draw_shadow_rrect(g, card, TS_R, 3.0f, 1.2f, c->dark ? 0.34f : 0.14f);
    hg_stroke_rrect(g, hg_inset(card, -0.5f, -0.5f), TS_R + 0.5f, 1.0f,
                    c->dark ? hg_gray(0, 0.50f) : hg_rgba(HG_SMOKE, 0.10f));

    bool pushed = hg_push_rrect_layer(g, card, TS_R, 1.0f);
    if (!pushed) hg_push_clip(g, card);
    hg_fill_rect(g, card, c->dark ? hg_rgba(0x1A1A1Du, 1.0f) : hg_rgba(0xF2F2F5u, 1.0f));
    if (c->src_px && c->sw && c->sh) {
        HgRect fit = ts_fit_rect(c->sw, c->sh, card);
        if (c->cov_px) {
            hg_draw_pbgra(g, c->cov_px, c->cw, c->ch, card, 0.0f, true, 1.0f);
            hg_fill_rect(g, card, hg_gray(0, 0.26f));
        }
        hg_draw_pbgra(g, c->src_px, c->sw, c->sh, fit, 0.0f, false, 1.0f);
        if (active && c->hov_px) hg_draw_pbgra(g, c->hov_px, c->hw, c->hh, fit, 0.0f, true, 1.0f);
    } else if (c->kind == 1u) {
        hg_fill_rrect_vgrad(g, card, 0.0f, hg_rgba(0x232634u, 1.0f), hg_rgba(0x12141Cu, 1.0f));
        hg_fill_ellipse(g, card.l + TS_W * 0.5f, card.t + TS_H * 0.5f, 22.0f, 22.0f, hg_gray(255, 0.10f));
        hg_draw_icon(g, 0xE714, card, 20.0f, hg_gray(255, 0.78f));
    } else {
        hg_draw_icon(g, 0xEB9F, card, 24.0f, hg_gray(c->dark ? 160 : 120, 0.65f));
    }
    if (active) hg_fill_rect(g, card, hg_gray(0, 0.36f));
    if (!active && auto_frac > 0.001f && auto_frac < 0.999f) {
        float bw = (TS_W - 28.0f) * hg_clampf(auto_frac, 0.0f, 1.0f);
        hg_fill_rrect(g, hg_rc(card.l + 14.0f, card.b - 5.0f, TS_W - 28.0f, 2.0f), 1.0f, hg_gray(0, 0.32f));
        hg_fill_rrect(g, hg_rc(card.l + 14.0f, card.b - 5.0f, bw, 2.0f), 1.0f, hg_gray(255, 0.72f));
    }
    if (!active) ts_draw_badge(c, g, card);
    if (active) {
        bool rec = (c->kind == 1u);
        float lc = card.l + TS_CORNER + TS_TGT * 0.5f, rc = card.r - TS_CORNER - TS_TGT * 0.5f;
        float tc = card.t + TS_CORNER + TS_TGT * 0.5f, bc = card.b - TS_CORNER - TS_TGT * 0.5f;
        float cy = card.t + (TS_H - 2.0f * TS_TGT) * 0.5f;
        hg_draw_puck(g, lc, tc, TS_CFACE, 0xE711, 10.5f, c->hov_hit == TS_HIT_DISMISS, c->prs_hit == TS_HIT_DISMISS, false, hair);
        if (!rec) hg_draw_puck(g, rc, tc, TS_CFACE, 0xE718, 12.0f, c->hov_hit == TS_HIT_PIN, c->prs_hit == TS_HIT_PIN, false, hair);
        ts_draw_copy_pill(c, g, card);
        hg_draw_puck(g, card.l + TS_W * 0.5f, cy + TS_TGT * 1.5f, TS_EFACE, rec ? 0xE8C6 : 0xE70F, 12.5f,
                     c->hov_hit == TS_HIT_EDIT, c->prs_hit == TS_HIT_EDIT, false, hair);
        hg_draw_puck(g, lc, bc, TS_CFACE, 0xE74D, 12.0f, c->hov_hit == TS_HIT_TRASH, c->prs_hit == TS_HIT_TRASH, true, hair);
        hg_draw_puck(g, rc, bc, TS_CFACE, rec ? 0xE8B7 : 0xE712, rec ? 12.0f : 13.0f,
                     c->hov_hit == TS_HIT_TRAIL, c->prs_hit == TS_HIT_TRAIL, false, hair);
    }
    if (pushed) hg_pop_layer(g); else hg_pop_clip(g);
    HgRect ir = hg_inset(card, hair * 0.5f, hair * 0.5f);
    bool light_rim = c->dark || active || c->src_px || c->kind == 1u;
    hg_stroke_rrect(g, ir, hg_inner_r(TS_R, hair * 0.5f), hair, light_rim ? hg_gray(255, 0.26f) : hg_gray(0, 0.12f));
}

// ---- Stack layout, timers & lifecycle ----
// CapsuleCorner.code(): 0=TopLeft, 1=TopRight, 2=BottomLeft, 3=BottomRight (top-left virtual screen).
static void ts_slot_origin(RECT wa, uint64_t corner, int idx, float dpi, int *ox, int *oy) {
    float sc = fmaxf(0.5f, dpi / 96.0f);
    int cw = (int)lroundf(TS_W * sc), ch = (int)lroundf(TS_H * sc);
    int ins = (int)lroundf(TS_INSET * sc), gap = (int)lroundf(TS_GAP * sc), pad = (int)lroundf(TS_PAD * sc);
    bool left = (corner == 0u || corner == 2u), top = (corner == 0u || corner == 1u);
    int x = left ? wa.left + ins : wa.right - ins - cw;
    int y = top ? wa.top + ins + idx * (ch + gap) : wa.bottom - ins - ch - idx * (ch + gap);
    x = x > wa.right - cw ? wa.right - cw : x; x = x < wa.left ? wa.left : x;
    y = y > wa.bottom - ch ? wa.bottom - ch : y; y = y < wa.top ? wa.top : y;
    *ox = x - pad; *oy = y - pad;
}

static int ts_max_fit(RECT wa, float dpi) {
    float sc = fmaxf(0.5f, dpi / 96.0f);
    float room = (float)(wa.bottom - wa.top) / sc - 2.0f * TS_INSET;
    int n = room >= TS_H ? (int)floorf((room + TS_GAP) / (TS_H + TS_GAP)) : 1;
    return n < 1 ? 1 : (n > TS_MAX_CARDS ? TS_MAX_CARDS : n);
}

static bool ts_alive(const TsCard *c, uint64_t tok) {
    for (int i = 0; i < g_ts_n; i++) if (g_ts_cards[i] == c && c->token == tok) return true;
    return false;
}
static void ts_sync_anchor(void) {
    AcquireSRWLockExclusive(&g_ts_lock);
    g_ts_any_hwnd = g_ts_n > 0 ? g_ts_cards[0]->hwnd : NULL;
    if (g_ts_n == 0) g_ts_tid = 0;
    ReleaseSRWLockExclusive(&g_ts_lock);
}
static double ts_remaining(const TsCard *c, double now) {
    double r = c->stay_run ? c->stay_left - (now - c->stay_t0) : c->stay_left;
    return r > 0.0 ? r : 0.0;
}

static void ts_present(TsCard *c, bool redraw) {
    if (!c || !c->hwnd) return;
    if (ts_headless()) return;
    float sc = c->dpi / 96.0f;
    int sw = (int)lroundf((TS_W + 2.0f * TS_PAD) * sc), sh = (int)lroundf((TS_H + 2.0f * TS_PAD) * sc);
    if (redraw || c->surf.w != sw || c->surf.h != sh) {
        if (!hg_surf_ensure(&c->surf, sw, sh)) return;
        bool ac = atomic_load_explicit(&g_ts_auto_close, memory_order_acquire);
        float frac = ac ? (float)(ts_remaining(c, hg_now_sec()) / TS_AUTO_CLOSE_SEC) : 1.0f;
        for (int tries = 0; tries < 2; tries++) {
            if (!hg_gfx_begin(&g_ts_gfx, &c->surf, c->dpi)) return;
            ts_draw_card(c, &g_ts_gfx, c->dpi, frac);
            if (hg_gfx_end(&g_ts_gfx)) break;
        }
    }
    BYTE al = (BYTE)lround(hg_unit(c->aa.x) * 255.0);
    hg_surf_present_layered(c->hwnd, &c->surf, c->win_x, c->win_y, al);
}

static void ts_sync_idle(TsCard *c, double now) {
    bool on = atomic_load_explicit(&g_ts_auto_close, memory_order_acquire);
    bool want = on && !c->hovered && !c->menu_open && !c->dragging && !c->copied && !c->delete_pending;
    if (!want) {
        if (c->stay_run) { c->stay_left = ts_remaining(c, now); c->stay_run = false; }
        if (!on) c->stay_left = TS_AUTO_CLOSE_SEC;
        if (c->hwnd) KillTimer(c->hwnd, TS_TMR_IDLE);
        return;
    }
    if (!c->stay_run) {
        c->stay_t0 = now; c->stay_run = true;
        if (!ts_headless() && c->hwnd) SetTimer(c->hwnd, TS_TMR_IDLE, 200, NULL);
    }
}

static void ts_reflow(bool animate) {
    bool rm = !animate || hg_reduce_motion();
    if (ts_headless()) rm = true;
    for (int i = 0; i < g_ts_n; i++) {
        TsCard *c = g_ts_cards[i];
        int tx = 0, ty = 0;
        ts_slot_origin(g_ts_wa, g_ts_corner, i, c->dpi, &tx, &ty);
        c->ax.to = (double)tx; c->ay.to = (double)ty; c->aa.to = 1.0;
        if (rm) { c->ax = hg_at(tx); c->ay = hg_at(ty); c->aa = hg_at(1.0); c->win_x = tx; c->win_y = ty; ts_present(c, false); }
        else { c->last_anim = 0.0; if (c->hwnd) SetTimer(c->hwnd, TS_TMR_ANIM, 16, NULL); }
    }
}

static void ts_destroy_card(TsCard *c, bool reflow) {
    if (!c) return;
    int idx = -1;
    for (int i = 0; i < g_ts_n; i++) if (g_ts_cards[i] == c) { idx = i; break; }
    if (idx >= 0) { for (int i = idx; i + 1 < g_ts_n; i++) g_ts_cards[i] = g_ts_cards[i + 1]; g_ts_cards[--g_ts_n] = NULL; }
    ts_sync_anchor();
    HWND h = c->hwnd; c->hwnd = NULL;
    if (h) { SetWindowLongPtrW(h, GWLP_USERDATA, 0); KillTimer(h, TS_TMR_ANIM); KillTimer(h, TS_TMR_IDLE); KillTimer(h, TS_TMR_COPY); DestroyWindow(h); }
    hg_surf_free(&c->surf); free(c->src_px); free(c->cov_px); free(c->hov_px); free(c->path_u8); free(c->path_w); free(c);
    if (g_ts_n == 0) hg_gfx_free(&g_ts_gfx);
    else if (reflow) ts_reflow(true);
}

static bool ts_confirm_delete(const TsCard *c) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (ts_headless()) return g_ts_test_confirm_rc;
#endif
    wchar_t no_dlg[8];
    DWORD env_len = GetEnvironmentVariableW(L"BLOOD_HEX_NO_DIALOG", no_dlg, 8u);
    if (env_len == 1u && no_dlg[0] == L'1') return false;
    HWINSTA winsta = GetProcessWindowStation();
    USEROBJECTFLAGS uoi;
    memset(&uoi, 0, sizeof(uoi));
    if (!winsta || !GetUserObjectInformationW(winsta, UOI_FLAGS, &uoi, (DWORD)sizeof(uoi), NULL)) return false;
    if ((uoi.dwFlags & WSF_VISIBLE) == 0) return false;
    const wchar_t *name = (c && c->path_w) ? c->path_w : L"";
    for (const wchar_t *p = name; *p; p++) {
        if (*p == L'\\' || *p == L'/') name = p + 1;
    }
    wchar_t body[512];
    if (name[0]) _snwprintf(body, 512, L"Move this file to the Recycle Bin?\n\n%ls", name);
    else _snwprintf(body, 512, L"Move this file to the Recycle Bin?");
    body[511] = 0;
    int rc = MessageBoxW(NULL, body, L"Move to Recycle Bin",
                         MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST);
    return rc == IDOK;
}

static void ts_resolve_delete_ui(const char *u8, bool deleted) {
    if (!u8 || !u8[0]) return;
    for (int i = 0; i < g_ts_n; i++) {
        TsCard *c = g_ts_cards[i];
        if (c && c->delete_pending && c->path_u8 && strcmp(c->path_u8, u8) == 0) {
            if (deleted) { ts_destroy_card(c, true); }
            else { c->delete_pending = false; ts_sync_idle(c, hg_now_sec()); ts_present(c, true); }
            return;
        }
    }
}

static void ts_do_action(TsCard *c, uint64_t act) {
    if (!c) return;
    if (act == TS_ACT_TRASH) {
        if (c->delete_pending || g_ts_confirming || !c->path_u8 || !c->path_u8[0]) return;
        uint64_t tok = c->token;
        c->delete_pending = true;
        ts_sync_idle(c, hg_now_sec());
        ts_present(c, true);
        if (atomic_load_explicit(&g_ts_confirm_delete, memory_order_acquire)) {
            g_ts_confirming = true;
            bool ok = ts_confirm_delete(c);
            g_ts_confirming = false;
            if (!ts_alive(c, tok)) return;
            if (!ok) {
                c->delete_pending = false;
                ts_sync_idle(c, hg_now_sec());
                ts_present(c, true);
                return;
            }
        }
        ts_enqueue(TS_ACT_TRASH, c->path_u8, tok);
        return;
    }
    if (act == TS_ACT_COPY) {
        c->copied = true;
        ts_sync_idle(c, hg_now_sec());
        if (!ts_headless() && c->hwnd) SetTimer(c->hwnd, TS_TMR_COPY, (UINT)(TS_COPIED_SEC * 1000.0), NULL);
        ts_present(c, true);
    }
    ts_enqueue(act, c->path_u8, c->token);
}

static void ts_open_menu(TsCard *c, POINT scr, bool full) {
    HMENU m = CreatePopupMenu();
    if (!m) return;
    bool rec = (c->kind == 1u);
    if (!full) AppendMenuW(m, MF_STRING, TS_CMD_COPY, L"Copy Image");
    AppendMenuW(m, MF_STRING, TS_CMD_OPEN, (full && rec) ? L"Open Video Editor" : L"Open in Editor");
    if (!full || !rec) AppendMenuW(m, MF_STRING, TS_CMD_PIN, L"Pin to Screen");
    if (full) AppendMenuW(m, MF_STRING, TS_CMD_COPY, rec ? L"Copy" : L"Copy Image");
    AppendMenuW(m, MF_STRING, TS_CMD_REVEAL, L"Show in Explorer");
    AppendMenuW(m, MF_SEPARATOR, 0, NULL);
    UINT del_flags = MF_STRING | (c->delete_pending ? MF_GRAYED : 0u);
    if (full) AppendMenuW(m, del_flags, TS_CMD_DISMISS, L"Dismiss");
    bool confirm = atomic_load_explicit(&g_ts_confirm_delete, memory_order_acquire);
    AppendMenuW(m, del_flags, TS_CMD_TRASH, confirm ? L"Move to Recycle Bin\u2026" : L"Move to Recycle Bin");
    uint64_t tok = c->token;
    c->menu_open = true; ts_sync_idle(c, hg_now_sec()); ts_present(c, true);
    SetForegroundWindow(c->hwnd);
    UINT cmd = (UINT)TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, scr.x, scr.y, 0, c->hwnd, NULL);
    DestroyMenu(m);
    if (!ts_alive(c, tok)) return;
    c->menu_open = false; ts_sync_idle(c, hg_now_sec());
    switch (cmd) {
    case TS_CMD_OPEN:    ts_do_action(c, TS_ACT_OPEN); ts_present(c, true); break;
    case TS_CMD_COPY:    ts_do_action(c, TS_ACT_COPY); break;
    case TS_CMD_PIN:     ts_do_action(c, TS_ACT_PIN); ts_present(c, true); break;
    case TS_CMD_REVEAL:  ts_do_action(c, TS_ACT_REVEAL); ts_present(c, true); break;
    case TS_CMD_DISMISS: if (!c->delete_pending) ts_destroy_card(c, true); else ts_present(c, true); break;
    case TS_CMD_TRASH:   ts_do_action(c, TS_ACT_TRASH); break;
    default:             ts_present(c, true); break;
    }
}

static void ts_clear_ui(uint64_t cseq) {
    for (int i = g_ts_n - 1; i >= 0; i--) {
        if (g_ts_cards[i] && g_ts_cards[i]->token <= cseq) ts_destroy_card(g_ts_cards[i], false);
    }
    if (g_ts_n > 0) ts_reflow(false);
}

static void ts_push_ui(TsPushMsg *m);

static LRESULT CALLBACK ts_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == TS_WM_PUSH) { TsPushMsg *m = (TsPushMsg *)lp; if (m) ts_push_ui(m); return 0; }
    if (msg == TS_WM_CLEAR) { ts_clear_ui((uint64_t)wp); return 0; }
    if (msg == TS_WM_SYNC_AUTO) { double now = hg_now_sec(); for (int i = 0; i < g_ts_n; i++) { ts_sync_idle(g_ts_cards[i], now); ts_present(g_ts_cards[i], true); } return 0; }
    if (msg == TS_WM_RESOLVE_DEL) { TsResolveMsg *m = (TsResolveMsg *)lp; if (m) { ts_resolve_delete_ui(m->u8, m->deleted); free(m->u8); free(m); } return 0; }
    if (msg == WM_MOUSEACTIVATE) return MA_NOACTIVATE;
    if (msg == WM_NCDESTROY) {
        RemovePropW(hwnd, L"NonRudeHWND");
        TsCard *dc = (TsCard *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        if (dc) { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0); dc->hwnd = NULL; ts_destroy_card(dc, true); }
        return DefWindowProcW(hwnd, msg, wp, lp);
    }

    TsCard *c = (TsCard *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (!c) return DefWindowProcW(hwnd, msg, wp, lp);
    float sc = fmaxf(0.5f, c->dpi / 96.0f);

    switch (msg) {
    case WM_NCHITTEST: {
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) };
        ScreenToClient(hwnd, &pt);
        return hg_pt_in(hg_rc(TS_PAD, TS_PAD, TS_W, TS_H), (float)pt.x / sc, (float)pt.y / sc) ? HTCLIENT : HTTRANSPARENT;
    }
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) { SetCursor(LoadCursorW(NULL, c->hov_hit ? IDC_HAND : IDC_ARROW)); return TRUE; }
        break;
    case WM_MOUSEMOVE: {
        if (!c->tracking) { TRACKMOUSEEVENT tme = { sizeof(tme), TME_LEAVE, hwnd, 0 }; if (TrackMouseEvent(&tme)) c->tracking = true; }
        int px = GET_X_LPARAM(lp), py = GET_Y_LPARAM(lp);
        if (c->down && !c->dragging && !c->delete_pending) {
            int tx = GetSystemMetrics(SM_CXDRAG); if (tx < 6) tx = 6;
            int dx = px - c->down_pt.x, dy = py - c->down_pt.y;
            if (dx * dx + dy * dy >= tx * tx) {
                uint64_t tok = c->token;
                c->down = false; c->prs_hit = TS_HIT_NONE; c->dragging = true;
                if (GetCapture() == hwnd) ReleaseCapture();
                ts_sync_idle(c, hg_now_sec()); ts_present(c, true);
                size_t wl = wcslen(c->path_w) + 1u;
                wchar_t *wp_copy = (wchar_t *)malloc(wl * sizeof(wchar_t));
                if (wp_copy) {
                    memcpy(wp_copy, c->path_w, wl * sizeof(wchar_t));
                    if (!ts_headless()) { DWORD eff = 0; (void)hx_dd_drag_file(wp_copy, &eff); }
                    free(wp_copy);
                }
                if (!ts_alive(c, tok)) return 0;
                c->dragging = false; ts_sync_idle(c, hg_now_sec()); ts_present(c, true);
                return 0;
            }
        }
        bool was_h = c->hovered; c->hovered = true;
        int nh = ts_hit_test(c, (float)px / sc, (float)py / sc);
        if (!was_h) ts_sync_idle(c, hg_now_sec());
        if (!was_h || nh != c->hov_hit) { c->hov_hit = nh; ts_present(c, true); }
        return 0;
    }
    case WM_MOUSELEAVE:
        c->tracking = false;
        if (c->hovered || c->hov_hit) { c->hovered = false; c->hov_hit = TS_HIT_NONE; ts_sync_idle(c, hg_now_sec()); ts_present(c, true); }
        return 0;
    case WM_LBUTTONDOWN: {
        int px = GET_X_LPARAM(lp), py = GET_Y_LPARAM(lp);
        c->hovered = true; c->down = true; c->down_pt = (POINT){ px, py };
        c->prs_hit = ts_hit_test(c, (float)px / sc, (float)py / sc);
        SetCapture(hwnd); ts_sync_idle(c, hg_now_sec()); ts_present(c, true);
        return 0;
    }
    case WM_LBUTTONUP: {
        bool was_down = c->down; int prs = c->prs_hit;
        c->down = false; c->prs_hit = TS_HIT_NONE;
        if (GetCapture() == hwnd) ReleaseCapture();
        if (!was_down) return 0;
        float dx = (float)GET_X_LPARAM(lp) / sc, dy = (float)GET_Y_LPARAM(lp) / sc;
        int hit = ts_hit_test(c, dx, dy);
        if (prs != TS_HIT_NONE && prs == hit) {
            if (prs == TS_HIT_DISMISS) { if (!c->delete_pending) ts_destroy_card(c, true); else ts_present(c, true); return 0; }
            if (prs == TS_HIT_PIN)     { ts_do_action(c, TS_ACT_PIN); ts_present(c, true); return 0; }
            if (prs == TS_HIT_COPY)    { ts_do_action(c, TS_ACT_COPY); return 0; }
            if (prs == TS_HIT_EDIT)    { ts_do_action(c, TS_ACT_OPEN); ts_present(c, true); return 0; }
            if (prs == TS_HIT_TRASH)   { ts_do_action(c, TS_ACT_TRASH); return 0; }
            if (prs == TS_HIT_TRAIL) {
                if (c->kind == 1u) { ts_do_action(c, TS_ACT_REVEAL); ts_present(c, true); }
                else { POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ClientToScreen(hwnd, &pt); ts_open_menu(c, pt, false); }
                return 0;
            }
        } else if (prs == TS_HIT_NONE && hg_pt_in(hg_rc(TS_PAD, TS_PAD, TS_W, TS_H), dx, dy)) {
            ts_do_action(c, TS_ACT_OPEN);
        }
        ts_present(c, true);
        return 0;
    }
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (c->down || c->prs_hit)) { c->down = false; c->prs_hit = TS_HIT_NONE; ts_present(c, true); }
        return 0;
    case WM_CLOSE: if (!c->delete_pending) ts_destroy_card(c, true); return 0;
    case WM_RBUTTONUP: { POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ClientToScreen(hwnd, &pt); ts_open_menu(c, pt, true); return 0; }
    case WM_TIMER:
        if (wp == TS_TMR_ANIM) {
            double now = hg_now_sec(), dt = c->last_anim > 0 ? fmin(now - c->last_anim, 0.05) : 0.016;
            c->last_anim = now;
            bool m1 = hg_step(&c->ax, HG_C_MOVE, dt, 0.5);
            bool m2 = hg_step(&c->ay, HG_C_MOVE, dt, 0.5);
            bool m3 = hg_step(&c->aa, HG_C_ENTER, dt, 0.005);
            c->win_x = (int)lround(c->ax.x); c->win_y = (int)lround(c->ay.x);
            ts_present(c, false);
            if (!m1 && !m2 && !m3) KillTimer(hwnd, TS_TMR_ANIM);
            return 0;
        }
        if (wp == TS_TMR_IDLE) {
            double now = hg_now_sec();
            if (!atomic_load_explicit(&g_ts_auto_close, memory_order_acquire)) { ts_sync_idle(c, now); return 0; }
            if (ts_remaining(c, now) <= 0.0) { ts_destroy_card(c, true); return 0; }
            ts_present(c, true);
            return 0;
        }
        if (wp == TS_TMR_COPY) { KillTimer(hwnd, TS_TMR_COPY); c->copied = false; ts_sync_idle(c, hg_now_sec()); ts_present(c, true); return 0; }
        break;
    case WM_DPICHANGED: {
        UINT nd = HIWORD(wp);
        if (nd >= 48u) { c->dpi = (float)nd; ts_reflow(false); ts_present(c, true); }
        return 0;
    }
    case WM_SETTINGCHANGE: { bool nd = hx_win_apps_use_dark_theme(); if (nd != c->dark) { c->dark = nd; ts_present(c, true); } return 0; }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

static void ts_push_ui(TsPushMsg *m) {
    AcquireSRWLockShared(&g_ts_lock); uint64_t cs = g_ts_clear_seq; ReleaseSRWLockShared(&g_ts_lock);
    if (m->token <= cs) { free(m->u8); free(m->w); free(m); return; }
    hx_win_init_once();
    if (!g_ts_cls_reg) {
        WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = ts_wnd_proc,
                           .hInstance = GetModuleHandleW(NULL), .lpszClassName = TS_CLASS };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_ts_cls_reg = true;
        else { free(m->u8); free(m->w); free(m); return; }
    }
    POINT cur = { 0, 0 }; (void)GetCursorPos(&cur);
    hg_win_work_area(cur, &g_ts_wa);
    g_ts_corner = m->corner & 3u;

    HWND h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                             TS_CLASS, L"Blood Hex Capture Preview", WS_POPUP,
                             g_ts_wa.left, g_ts_wa.top, 240, 180, NULL, NULL, GetModuleHandleW(NULL), NULL);
    TsCard *c = h ? (TsCard *)calloc(1, sizeof(*c)) : NULL;
    if (!h || !c) { if (h) DestroyWindow(h); free(c); free(m->u8); free(m->w); free(m); return; }
    hg_win_apply_layered(h, true);
    c->hwnd = h; c->path_u8 = m->u8; c->path_w = m->w; c->kind = m->kind; c->token = m->token;
    c->dpi = hg_win_dpi(h); c->dark = hx_win_apps_use_dark_theme(); c->stay_left = TS_AUTO_CLOSE_SEC;
    free(m); ts_load_media(c);
    SetWindowLongPtrW(h, GWLP_USERDATA, (LONG_PTR)c);

    int max_fit = ts_max_fit(g_ts_wa, c->dpi);
    while (g_ts_n >= max_fit) ts_destroy_card(g_ts_cards[g_ts_n - 1], false);
    for (int i = g_ts_n; i > 0; i--) g_ts_cards[i] = g_ts_cards[i - 1];
    g_ts_cards[0] = c; g_ts_n++;
    AcquireSRWLockExclusive(&g_ts_lock);
    bool keep = (c->token > g_ts_clear_seq);
    if (keep) { g_ts_any_hwnd = g_ts_cards[0]->hwnd; g_ts_tid = GetCurrentThreadId(); }
    ReleaseSRWLockExclusive(&g_ts_lock);
    if (!keep) { ts_destroy_card(c, false); return; }

    int tx = 0, ty = 0;
    ts_slot_origin(g_ts_wa, g_ts_corner, 0, c->dpi, &tx, &ty);
    float sc = c->dpi / 96.0f;
    bool left = (g_ts_corner == 0u || g_ts_corner == 2u), top = (g_ts_corner == 0u || g_ts_corner == 1u);
    int ox = (int)lroundf((left ? -14.0f : 14.0f) * sc), oy = (int)lroundf((top ? -14.0f : 14.0f) * sc);
    c->ax = hg_from(tx + ox, tx); c->ay = hg_from(ty + oy, ty); c->aa = hg_from(0.0, 1.0);
    c->win_x = tx + ox; c->win_y = ty + oy;
    ts_present(c, true);
    if (!ts_headless()) ShowWindow(h, SW_SHOWNOACTIVATE);
    ts_reflow(true);
    ts_sync_idle(c, hg_now_sec());
}

// ---- Exported C ABI (exact 9 symbols) ----
uint64_t hex_mac_thumb_push(const uint8_t *path, uint64_t path_len, uint64_t kind, uint64_t corner) {
    if (!path || path_len == 0 || path_len > TS_PATH_CAP || memchr(path, 0, (size_t)path_len)) return 0u;
    wchar_t *wp = hx_utf8_to_wide(path, path_len);
    if (!wp || !wp[0]) { free(wp); return 0u; }
    char *u8 = (char *)malloc((size_t)path_len + 1u);
    TsPushMsg *m = (TsPushMsg *)calloc(1, sizeof(*m));
    if (!u8 || !m) { free(u8); free(m); free(wp); return 0u; }
    memcpy(u8, path, (size_t)path_len); u8[path_len] = '\0';
    AcquireSRWLockExclusive(&g_ts_lock); uint64_t tok = ++g_ts_seq; HWND anchor = g_ts_any_hwnd; DWORD tid = g_ts_tid; ReleaseSRWLockExclusive(&g_ts_lock);
    *m = (TsPushMsg){ u8, wp, kind, corner, tok };
    if (anchor && tid && tid != GetCurrentThreadId()) {
        if (!PostMessageW(anchor, TS_WM_PUSH, 0, (LPARAM)m)) { free(u8); free(wp); free(m); return 0u; }
        return tok;
    }
    ts_push_ui(m);
    return tok;
}

uint64_t hex_mac_thumb_poll(uint64_t *out_action, uint64_t action_cap, uint8_t *out_path, uint64_t out_cap) {
    if (out_action && action_cap >= 1u) out_action[0] = 0u;
    AcquireSRWLockExclusive(&g_ts_lock);
    if (g_ts_cnt == 0u) { ReleaseSRWLockExclusive(&g_ts_lock); return 0u; }
    TsSlot slot = g_ts_ring[g_ts_head];
    g_ts_head = (g_ts_head + 1u) % TS_RING_N; g_ts_cnt--;
    ReleaseSRWLockExclusive(&g_ts_lock);
    if (out_action && action_cap >= 1u) out_action[0] = slot.action;
    if (!out_path || out_cap == 0u || slot.len == 0u) return 0u;
    uint64_t n = hex_utf8_safe_prefix(slot.path, slot.len, out_cap);
    if (n > 0u) memcpy(out_path, slot.path, (size_t)n);
    return n;
}

uint64_t hex_mac_thumb_set_auto_close(uint64_t enabled) {
    atomic_store_explicit(&g_ts_auto_close, enabled != 0u, memory_order_release);
    AcquireSRWLockShared(&g_ts_lock); HWND anchor = g_ts_any_hwnd; DWORD tid = g_ts_tid; ReleaseSRWLockShared(&g_ts_lock);
    if (!anchor) return 1u;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(anchor, TS_WM_SYNC_AUTO, 0, 0); return 1u; }
    double now = hg_now_sec();
    for (int i = 0; i < g_ts_n; i++) { ts_sync_idle(g_ts_cards[i], now); ts_present(g_ts_cards[i], true); }
    return 1u;
}

uint64_t hex_mac_thumb_set_confirm_delete(uint64_t enabled) {
    atomic_store_explicit(&g_ts_confirm_delete, enabled != 0u, memory_order_release);
    return 1u;
}

uint64_t hex_mac_thumb_resolve_delete(const uint8_t *path, uint64_t path_len, uint64_t deleted) {
    if (!path || path_len == 0u || path_len > TS_PATH_CAP || memchr(path, 0, (size_t)path_len)) return 0u;
    wchar_t *wp = hx_utf8_to_wide(path, path_len);
    if (!wp || !wp[0]) { free(wp); return 0u; }
    free(wp);
    char *u8 = (char *)malloc((size_t)path_len + 1u);
    if (!u8) return 0u;
    memcpy(u8, path, (size_t)path_len); u8[path_len] = '\0';
    bool ok = (deleted != 0u);
    AcquireSRWLockShared(&g_ts_lock); HWND anchor = g_ts_any_hwnd; DWORD tid = g_ts_tid; ReleaseSRWLockShared(&g_ts_lock);
    if (!anchor) { free(u8); return 1u; }
    if (tid && tid != GetCurrentThreadId()) {
        TsResolveMsg *m = (TsResolveMsg *)calloc(1, sizeof(*m));
        if (!m) { free(u8); return 0u; }
        m->u8 = u8; m->deleted = ok;
        if (!PostMessageW(anchor, TS_WM_RESOLVE_DEL, 0, (LPARAM)m)) { free(u8); free(m); return 0u; }
        return 1u;
    }
    ts_resolve_delete_ui(u8, ok);
    free(u8);
    return 1u;
}

uint64_t hex_mac_thumb_set_stack_order(uint64_t order) {
    (void)order;
    return 1u;
}

uint64_t hex_mac_thumb_show_hint(const uint8_t *text, uint64_t text_len) {
    (void)text;
    (void)text_len;
    return 0u;
}

uint64_t hex_mac_thumb_set_display(uint64_t did) {
    (void)did;
    return 1u;
}

uint64_t hex_mac_thumb_clear(void) {
    AcquireSRWLockExclusive(&g_ts_lock);
    g_ts_head = g_ts_tail = g_ts_cnt = 0u; uint64_t cseq = ++g_ts_seq; g_ts_clear_seq = cseq;
    HWND anchor = g_ts_any_hwnd; DWORD tid = g_ts_tid; ReleaseSRWLockExclusive(&g_ts_lock);
    if (!anchor) return 1u;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(anchor, TS_WM_CLEAR, (WPARAM)cseq, 0); return 1u; }
    ts_clear_ui(cseq);
    return 1u;
}
