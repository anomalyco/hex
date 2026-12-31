// Shared Windows 11 floating-overlay helper (header-only C11, Direct2D + DirectWrite + DWM).
// Mirrors mac/hex_glass_tokens.h; supports DWM Acrylic cards and UpdateLayeredWindow pills.
// COM vtable slots verified against Windows SDK 10.0.26100.0 (x86_64-pc-windows-msvc).
#ifndef HEX_GLASS_WIN_H
#define HEX_GLASS_WIN_H
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include "win_util.h"
#include <unknwn.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

// ---- Tokens mirrored from mac/hex_glass_tokens.h ----
#define HG_PI 3.14159265358979323846
#define HG_PILL_H 44.0f
#define HG_PILL_R 22.0f
#define HG_BTN    32.0f
#define HG_INSET  6.0f
#define HG_POP_R  16.0f
#define HG_ROW_R  10.0f
#define HG_INK    0.96f
#define HG_INK_2  0.76f
#define HG_INK_3  0.38f
#define HG_HAIR   0.12f
#define HG_HOVER  0.10f
#define HG_PRESS  0.16f
#define HG_ON     0.18f
enum {
    HG_SMOKE = 0x0A0A10u, HG_PAPER = 0xF7F7FAu, HG_RED = 0xFF453Au,
    HG_GREEN = 0x30D158u, HG_AMBER = 0xFFD60Au, HG_BLUE = 0x0A84FFu,
    HG_DWMWA_NO_TRANS = 3, HG_DWMWA_DARK = 20, HG_DWMWA_CORNER = 33, HG_DWMWA_BORDER = 34, HG_DWMWA_BACKDROP = 38,
    HG_WDA_EXCLUDE = 0x11,
};

static inline double hg_unit(double v) { return v < 0.0 ? 0.0 : (v > 1.0 ? 1.0 : v); }
static inline double hg_ease(double v) { double t = hg_unit(v); return t * t * (3.0 - 2.0 * t); }
static inline float  hg_clampf(float v, float lo, float hi) { return v < lo ? lo : (v > hi ? hi : v); }
static inline float  hg_inner_r(float outer_r, float inset) { return outer_r > inset ? outer_r - inset : 0.0f; }

typedef struct { double dur, bounce; } HgCurve;
typedef struct { double x, v, to; } HgTrack;
#define HG_C_ENTER ((HgCurve){ 0.26, 0.16 })
#define HG_C_MOVE  ((HgCurve){ 0.34, 0.16 })
static inline HgTrack hg_at(double x) { return (HgTrack){ x, 0.0, x }; }
static inline HgTrack hg_from(double x, double to) { return (HgTrack){ x, 0.0, to }; }
static inline void hg_spring(HgTrack *t, HgCurve c, double dt) {
    double w = 2.0 * HG_PI / (c.dur > 1e-4 ? c.dur : 1e-4), z = 1.0 - c.bounce;
    double d = t->x - t->to, e = exp(-z * w * dt);
    if (z > 0.9999) {
        double k = t->v + w * d;
        t->x = t->to + (d + k * dt) * e; t->v = (t->v - w * k * dt) * e;
        return;
    }
    double wd = w * sqrt(1.0 - z * z), s = sin(wd * dt), o = cos(wd * dt), k = (t->v + z * w * d) / wd;
    t->x = t->to + (d * o + k * s) * e;
    t->v = ((k * wd - z * w * d) * o - (d * wd + z * w * k) * s) * e;
}
static inline bool hg_step(HgTrack *t, HgCurve c, double dt, double rest) {
    if (t->x == t->to && t->v == 0.0) return false;
    hg_spring(t, c, dt < 0.0 ? 0.0 : (dt > 0.1 ? 0.1 : dt));
    if (fabs(t->x - t->to) < rest && fabs(t->v) < rest * 24.0) { t->x = t->to; t->v = 0.0; }
    return true;
}
static inline double hg_now_sec(void) {
    LARGE_INTEGER f, c; QueryPerformanceFrequency(&f); QueryPerformanceCounter(&c);
    return f.QuadPart > 0 ? (double)c.QuadPart / (double)f.QuadPart : 0.0;
}
static inline bool hg_reduce_motion(void) {
    BOOL on = TRUE;
    return SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &on, 0) ? !on : false;
}

// ---- Minimal C11 Direct2D 1.0 + DirectWrite ABI types ----
typedef struct { void *const *vt; } HgCom;
typedef struct { float r, g, b, a; } HgColor;
typedef struct { float x, y; } HgPt;
typedef struct { UINT32 w, h; } HgSizeU;
typedef struct { float l, t, r, b; } HgRect;
typedef struct { HgRect rect; float rx, ry; } HgRRect;
typedef struct { HgPt pt; float rx, ry; } HgEllipse;
typedef struct { float m11, m12, m21, m22, dx, dy; } HgMat;
typedef struct { UINT32 format, alphaMode; } HgPixFmt;
typedef struct { UINT32 type; HgPixFmt fmt; float dpiX, dpiY; UINT32 usage, minLevel; } HgRtProps;
typedef struct { float pos; HgColor col; } HgStop;
typedef struct { HgPt start, end; } HgLGradProps;
typedef struct { HgPixFmt fmt; float dpiX, dpiY; } HgBmpProps;
typedef struct { UINT32 sc, ec, dc, lj; float ml; UINT32 ds; float off; } HgStrokeProps;
typedef struct { HgRect bounds; HgCom *mask; UINT32 maskAA; HgMat maskX; float opacity; HgCom *opBrush; UINT32 opts; } HgLayerParams;
typedef struct { UINT32 gran, delim, delimCount; } HgTrim;
typedef struct { float left, top, w, wws, h, lw, lh; UINT32 maxBidi, lines; } HgTextMetrics;
typedef struct { UINT32 start, len; } HgTextRange;
typedef struct { UINT32 tag, param; } HgFontFeat;

_Static_assert(sizeof(HgColor) == 16 && sizeof(HgRect) == 16 && sizeof(HgRRect) == 24, "D2D geom");
_Static_assert(sizeof(HgRtProps) == 28 && sizeof(HgStop) == 20 && sizeof(HgStrokeProps) == 28, "D2D props");
_Static_assert(sizeof(HgLayerParams) == 72 && sizeof(HgTextMetrics) == 36 && sizeof(HgBmpProps) == 16, "D2D/DW");

static const GUID k_hg_iid_d2d1   = { 0x06152247, 0x6f50, 0x465a, { 0x92, 0x45, 0x11, 0x8b, 0xfd, 0x3b, 0x60, 0x07 } };
static const GUID k_hg_iid_dwrite = { 0xb859ee5a, 0xd838, 0x4b5b, { 0xa2, 0xe8, 0x1a, 0xdc, 0x7d, 0x93, 0xdb, 0x48 } };
static const HgMat k_hg_ident = { 1, 0, 0, 1, 0, 0 };

HRESULT WINAPI D2D1CreateFactory(UINT32 type, REFIID riid, const void *opts, void **out);
HRESULT WINAPI DWriteCreateFactory(UINT32 type, REFIID iid, IUnknown **out);
#ifndef _DWMAPI_H_
typedef struct { int l, r, t, b; } HgMargins;
HRESULT WINAPI DwmSetWindowAttribute(HWND hwnd, DWORD attr, LPCVOID pv, DWORD cb);
HRESULT WINAPI DwmExtendFrameIntoClientArea(HWND hwnd, const HgMargins *m);
#else
typedef MARGINS HgMargins;
#endif

#define HG_CALL(obj, slot, ret, args) ((ret (STDMETHODCALLTYPE *) args)((obj)->vt[(slot)]))
#define HG_D2DERR_RECREATE ((HRESULT)0x8899000CL)
static inline void hg_rel(HgCom **p) { if (p && *p) { HG_CALL(*p, 2, ULONG, (HgCom *))(*p); *p = NULL; } }

static inline HgColor hg_rgba(uint32_t h, float a) { return (HgColor){ ((h >> 16) & 255u) / 255.0f, ((h >> 8) & 255u) / 255.0f, (h & 255u) / 255.0f, a }; }
static inline HgColor hg_rgb(int r, int g, int b, float a) { return (HgColor){ r / 255.0f, g / 255.0f, b / 255.0f, a }; }
static inline HgColor hg_gray(int v, float a) { return hg_rgb(v, v, v, a); }
static inline HgRect  hg_rc(float x, float y, float w, float h) { return (HgRect){ x, y, x + w, y + h }; }
static inline HgRect  hg_inset(HgRect r, float dx, float dy) { return (HgRect){ r.l + dx, r.t + dy, r.r - dx, r.b - dy }; }
static inline float   hg_rw(HgRect r) { return r.r - r.l; }
static inline float   hg_rh(HgRect r) { return r.b - r.t; }
static inline bool    hg_pt_in(HgRect r, float x, float y) { return x >= r.l && x < r.r && y >= r.t && y < r.b; }
static inline HgRRect hg_rr(HgRect r, float rad) {
    float mr = fminf(hg_rw(r), hg_rh(r)) * 0.5f;
    float cr = mr > 0.0f ? hg_clampf(rad, 0.0f, mr) : 0.0f;
    return (HgRRect){ r, cr, cr };
}

enum { HG_AL_LEFT = 0, HG_AL_RIGHT = 1, HG_AL_CENTER = 2 };
enum { HG_VA_TOP = 0, HG_VA_BOTTOM = 1, HG_VA_CENTER = 2 };
enum { HG_TF_WRAP = 1, HG_TF_ELLIPSIS = 2, HG_TF_TABULAR = 4, HG_TF_ICON = 8, HG_TF_CLIP = 16 };

// ---- Shared D2D1/DWrite context & 32bpp premultiplied DIBSection surface ----
enum { HG_FMT_CACHE_CAP = 16u };
typedef struct {
    const wchar_t *fam;
    uint32_t size_bits, line_h_bits;
    UINT32 weight, align, valign, flags;
    HgCom *tf;
} HgFmtSlot;
typedef struct {
    HgCom *d2d, *dw, *rt, *brush, *round_stroke, *tnum;
    const wchar_t *ui_font, *icon_font;
    bool in_draw;
    uint32_t rt_gen, fmt_next, bound_rt_gen, bind_count;
    HDC bound_dc; HBITMAP bound_bmp; int bound_w, bound_h;
    uint64_t bound_id; uintptr_t bound_tag;
    HgFmtSlot fmts[HG_FMT_CACHE_CAP];
} HgGfx;
typedef struct { HDC dc; HBITMAP bmp, old_bmp; uint8_t *bits; int w, h; uint64_t id; uintptr_t id_tag; } HgSurface;

static inline uint32_t hg_f32_bits(float v) {
    uint32_t b = 0;
    memcpy(&b, &v, sizeof(b));
    return b;
}
static inline bool hg_has_font(HgCom *fc, const wchar_t *name) {
    UINT32 idx = 0; BOOL ex = FALSE;
    return fc && SUCCEEDED(HG_CALL(fc, 5, HRESULT, (HgCom *, const WCHAR *, UINT32 *, BOOL *))(fc, name, &idx, &ex)) && ex;
}
static inline void hg_gfx_drop_rt(HgGfx *g) {
    hg_rel(&g->brush);
    hg_rel(&g->rt);
    g->bound_id = 0u; g->bound_dc = NULL; g->bound_bmp = NULL;
    g->rt_gen++;
}
static inline bool hg_gfx_ensure(HgGfx *g) {
    if (!g->d2d && FAILED(D2D1CreateFactory(0u, &k_hg_iid_d2d1, NULL, (void **)&g->d2d))) return false;
    if (!g->dw) {
        if (FAILED(DWriteCreateFactory(0u, &k_hg_iid_dwrite, (IUnknown **)&g->dw))) return false;
        HgCom *fc = NULL;
        (void)HG_CALL(g->dw, 3, HRESULT, (HgCom *, HgCom **, BOOL))(g->dw, &fc, FALSE);
        g->ui_font = hg_has_font(fc, L"Segoe UI Variable Text") ? L"Segoe UI Variable Text" : L"Segoe UI";
        g->icon_font = hg_has_font(fc, L"Segoe Fluent Icons") ? L"Segoe Fluent Icons" : L"Segoe MDL2 Assets";
        hg_rel(&fc);
        if (SUCCEEDED(HG_CALL(g->dw, 16, HRESULT, (HgCom *, HgCom **))(g->dw, &g->tnum)) && g->tnum)
            (void)HG_CALL(g->tnum, 3, HRESULT, (HgCom *, HgFontFeat))(g->tnum, (HgFontFeat){ 0x6d756e74u, 1u });
    }
    if (!g->round_stroke) {
        HgStrokeProps sp = { 2u, 2u, 2u, 2u, 10.0f, 0u, 0.0f };
        (void)HG_CALL(g->d2d, 11, HRESULT, (HgCom *, const HgStrokeProps *, const float *, UINT32, HgCom **))(g->d2d, &sp, NULL, 0u, &g->round_stroke);
    }
    if (!g->rt) {
        HgRtProps rp = { 0u, { 87u, 1u }, 96.0f, 96.0f, 0u, 0u }; // B8G8R8A8_UNORM, PREMULTIPLIED
        if (FAILED(HG_CALL(g->d2d, 16, HRESULT, (HgCom *, const HgRtProps *, HgCom **))(g->d2d, &rp, &g->rt))) {
            rp.type = 1u;
            if (FAILED(HG_CALL(g->d2d, 16, HRESULT, (HgCom *, const HgRtProps *, HgCom **))(g->d2d, &rp, &g->rt))) return false;
        }
        HgColor w = { 1, 1, 1, 1 };
        if (FAILED(HG_CALL(g->rt, 8, HRESULT, (HgCom *, const HgColor *, const void *, HgCom **))(g->rt, &w, NULL, &g->brush))) {
            hg_gfx_drop_rt(g); return false;
        }
    }
    return true;
}
static inline void hg_gfx_free(HgGfx *g) {
    hg_gfx_drop_rt(g);
    for (uint32_t i = 0; i < HG_FMT_CACHE_CAP; i++) hg_rel(&g->fmts[i].tf);
    memset(g->fmts, 0, sizeof(g->fmts));
    g->fmt_next = 0;
    hg_rel(&g->round_stroke);
    hg_rel(&g->tnum);
    hg_rel(&g->dw);
    hg_rel(&g->d2d);
    g->in_draw = false;
}
static inline void hg_surf_free(HgSurface *s) {
    if (s->dc) { if (s->old_bmp) SelectObject(s->dc, s->old_bmp); if (s->bmp) DeleteObject(s->bmp); DeleteDC(s->dc); }
    memset(s, 0, sizeof(*s));
}
static inline bool hg_surf_ensure(HgSurface *s, int w, int h) {
    if (w <= 0 || h <= 0 || w > 8192 || h > 8192) return false;
    if (s->dc && s->bmp && s->w == w && s->h == h) return true;
    hg_surf_free(s);
    HDC dc = CreateCompatibleDC(NULL);
    if (!dc) return false;
    BITMAPINFO bi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = w, .biHeight = -h,
                                     .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    void *bits = NULL;
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    if (!bmp || !bits) { if (bmp) DeleteObject(bmp); DeleteDC(dc); return false; }
    static volatile LONG64 s_seq = 0;
    uint64_t id = (uint64_t)InterlockedIncrement64(&s_seq);
    *s = (HgSurface){ dc, bmp, (HBITMAP)SelectObject(dc, bmp), (uint8_t *)bits, w, h, id, (uintptr_t)&s_seq };
    return true;
}
static inline void hg_set_transform(HgGfx *g, const HgMat *m) { HG_CALL(g->rt, 30, void, (HgCom *, const HgMat *))(g->rt, m); }
static inline bool hg_gfx_begin(HgGfx *g, HgSurface *s, float dpi) {
    if (!s || !s->dc || !hg_gfx_ensure(g)) return false;
    bool same = s->id != 0u && g->bound_id == s->id && g->bound_tag == s->id_tag &&
                g->bound_dc == s->dc && g->bound_bmp == s->bmp &&
                g->bound_w == s->w && g->bound_h == s->h && g->bound_rt_gen == g->rt_gen;
    if (!same) {
        RECT rc = { 0, 0, s->w, s->h };
        if (FAILED(HG_CALL(g->rt, 57, HRESULT, (HgCom *, HDC, const RECT *))(g->rt, s->dc, &rc))) {
            hg_gfx_drop_rt(g);
            if (!hg_gfx_ensure(g) || FAILED(HG_CALL(g->rt, 57, HRESULT, (HgCom *, HDC, const RECT *))(g->rt, s->dc, &rc))) return false;
        }
        g->bound_dc = s->dc; g->bound_bmp = s->bmp; g->bound_w = s->w; g->bound_h = s->h;
        g->bound_id = s->id; g->bound_tag = s->id_tag; g->bound_rt_gen = g->rt_gen;
        g->bind_count++;
    }
    HG_CALL(g->rt, 51, void, (HgCom *, float, float))(g->rt, dpi, dpi);
    HG_CALL(g->rt, 48, void, (HgCom *))(g->rt);
    hg_set_transform(g, &k_hg_ident);
    HG_CALL(g->rt, 32, void, (HgCom *, UINT32))(g->rt, 0u); // PER_PRIMITIVE
    HG_CALL(g->rt, 34, void, (HgCom *, UINT32))(g->rt, 2u); // GRAYSCALE (clean alpha on premul)
    HgColor clr = { 0, 0, 0, 0 };
    HG_CALL(g->rt, 47, void, (HgCom *, const HgColor *))(g->rt, &clr);
    g->in_draw = true;
    return true;
}
static inline bool hg_gfx_end(HgGfx *g) {
    if (!g->in_draw || !g->rt) return false;
    g->in_draw = false;
    HRESULT hr = HG_CALL(g->rt, 49, HRESULT, (HgCom *, UINT64 *, UINT64 *))(g->rt, NULL, NULL);
    if (FAILED(hr)) { g->bound_id = 0u; if (hr == HG_D2DERR_RECREATE) hg_gfx_drop_rt(g); return false; }
    return true;
}

// ---- Drawing primitives ----
static inline HgCom *hg_col(HgGfx *g, HgColor c) { HG_CALL(g->brush, 8, void, (HgCom *, const HgColor *))(g->brush, &c); return g->brush; }
static inline void hg_fill_rect(HgGfx *g, HgRect r, HgColor c) {
    if (c.a > 0.0f && r.r > r.l && r.b > r.t) HG_CALL(g->rt, 17, void, (HgCom *, const HgRect *, HgCom *))(g->rt, &r, hg_col(g, c));
}
static inline void hg_fill_rrect(HgGfx *g, HgRect r, float rad, HgColor c) {
    if (c.a <= 0.0f || r.r <= r.l || r.b <= r.t) return;
    HgRRect rr = hg_rr(r, rad);
    HG_CALL(g->rt, 19, void, (HgCom *, const HgRRect *, HgCom *))(g->rt, &rr, hg_col(g, c));
}
static inline void hg_stroke_rrect(HgGfx *g, HgRect r, float rad, float lw, HgColor c) {
    if (c.a <= 0.0f || lw <= 0.0f || r.r <= r.l || r.b <= r.t) return;
    HgRRect rr = hg_rr(r, rad);
    HG_CALL(g->rt, 18, void, (HgCom *, const HgRRect *, HgCom *, float, HgCom *))(g->rt, &rr, hg_col(g, c), lw, NULL);
}
static inline void hg_rrect_vgrad(HgGfx *g, HgRect r, float rad, float lw, HgColor top, HgColor bot) {
    if (r.r <= r.l || r.b <= r.t) return;
    HgStop st[2] = { { 0.0f, top }, { 1.0f, bot } };
    HgCom *sc = NULL, *br = NULL;
    if (SUCCEEDED(HG_CALL(g->rt, 9, HRESULT, (HgCom *, const HgStop *, UINT32, UINT32, UINT32, HgCom **))(g->rt, st, 2u, 0u, 0u, &sc))) {
        HgLGradProps lp = { { r.l, r.t }, { r.l, r.b } };
        (void)HG_CALL(g->rt, 10, HRESULT, (HgCom *, const HgLGradProps *, const void *, HgCom *, HgCom **))(g->rt, &lp, NULL, sc, &br);
        hg_rel(&sc);
    }
    HgCom *use = br ? br : hg_col(g, top);
    HgRRect rr = hg_rr(r, rad);
    if (lw > 0.0f) HG_CALL(g->rt, 18, void, (HgCom *, const HgRRect *, HgCom *, float, HgCom *))(g->rt, &rr, use, lw, NULL);
    else           HG_CALL(g->rt, 19, void, (HgCom *, const HgRRect *, HgCom *))(g->rt, &rr, use);
    hg_rel(&br);
}
static inline void hg_fill_rrect_vgrad(HgGfx *g, HgRect r, float rad, HgColor t, HgColor b) { hg_rrect_vgrad(g, r, rad, 0.0f, t, b); }
static inline void hg_stroke_rrect_vgrad(HgGfx *g, HgRect r, float rad, float lw, HgColor t, HgColor b) { if (lw > 0.0f) hg_rrect_vgrad(g, r, rad, lw, t, b); }
static inline void hg_fill_ellipse(HgGfx *g, float cx, float cy, float rx, float ry, HgColor c) {
    if (c.a <= 0.0f || rx <= 0.0f || ry <= 0.0f) return;
    HgEllipse e = { { cx, cy }, rx, ry };
    HG_CALL(g->rt, 21, void, (HgCom *, const HgEllipse *, HgCom *))(g->rt, &e, hg_col(g, c));
}
static inline void hg_draw_line(HgGfx *g, HgPt a, HgPt b, float lw, HgColor c, bool round_cap) {
    if (c.a > 0.0f && lw > 0.0f)
        HG_CALL(g->rt, 15, void, (HgCom *, HgPt, HgPt, HgCom *, float, HgCom *))(g->rt, a, b, hg_col(g, c), lw, round_cap ? g->round_stroke : NULL);
}
static inline void hg_push_clip(HgGfx *g, HgRect r) { HG_CALL(g->rt, 45, void, (HgCom *, const HgRect *, UINT32))(g->rt, &r, 0u); }
static inline void hg_pop_clip(HgGfx *g) { HG_CALL(g->rt, 46, void, (HgCom *))(g->rt); }
static inline bool hg_push_rrect_layer(HgGfx *g, HgRect r, float rad, float opacity) {
    HgCom *geom = NULL; HgRRect rr = hg_rr(r, rad);
    if (FAILED(HG_CALL(g->d2d, 6, HRESULT, (HgCom *, const HgRRect *, HgCom **))(g->d2d, &rr, &geom))) return false;
    HgLayerParams lp = { r, geom, 0u, k_hg_ident, hg_clampf(opacity, 0.0f, 1.0f), NULL, 0u };
    HG_CALL(g->rt, 40, void, (HgCom *, const HgLayerParams *, HgCom *))(g->rt, &lp, NULL);
    hg_rel(&geom);
    return true;
}
static inline void hg_pop_layer(HgGfx *g) { HG_CALL(g->rt, 41, void, (HgCom *))(g->rt); }
static inline void hg_draw_path(HgGfx *g, const HgPt *pts, int n, bool fill, float lw, HgColor c) {
    if (n < (fill ? 3 : 2) || c.a <= 0.0f) return;
    HgCom *pg = NULL, *sk = NULL;
    if (FAILED(HG_CALL(g->d2d, 10, HRESULT, (HgCom *, HgCom **))(g->d2d, &pg))) return;
    if (SUCCEEDED(HG_CALL(pg, 17, HRESULT, (HgCom *, HgCom **))(pg, &sk))) {
        HG_CALL(sk, 5, void, (HgCom *, HgPt, UINT32))(sk, pts[0], fill ? 0u : 1u);
        for (int i = 1; i < n; i++) HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, pts[i]);
        HG_CALL(sk, 8, void, (HgCom *, UINT32))(sk, fill ? 1u : 0u);
        (void)HG_CALL(sk, 9, HRESULT, (HgCom *))(sk);
        if (fill) HG_CALL(g->rt, 23, void, (HgCom *, HgCom *, HgCom *, HgCom *))(g->rt, pg, hg_col(g, c), NULL);
        else      HG_CALL(g->rt, 22, void, (HgCom *, HgCom *, HgCom *, float, HgCom *))(g->rt, pg, hg_col(g, c), lw, g->round_stroke);
        hg_rel(&sk);
    }
    hg_rel(&pg);
}
static inline HgCom *hg_bmp_create(HgGfx *g, const uint8_t *px, UINT32 pw, UINT32 ph) {
    if (!g || !g->rt || !px || !pw || !ph) return NULL;
    HgBmpProps bp = { { 87u, 1u }, 96.0f, 96.0f }; HgCom *bmp = NULL;
    if (FAILED(HG_CALL(g->rt, 4, HRESULT, (HgCom *, HgSizeU, const void *, UINT32, const HgBmpProps *, HgCom **))(
            g->rt, (HgSizeU){ pw, ph }, px, pw * 4u, &bp, &bmp))) return NULL;
    return bmp;
}
static inline void hg_bmp_draw(HgGfx *g, HgCom *bmp, HgRect dst, float op, UINT32 interp, const HgRect *src) {
    if (g && g->rt && bmp && dst.r > dst.l && dst.b > dst.t && op > 0.0f)
        HG_CALL(g->rt, 26, void, (HgCom *, HgCom *, const HgRect *, float, UINT32, const HgRect *))(g->rt, bmp, &dst, op, interp, src);
}
static inline void hg_draw_pbgra(HgGfx *g, const uint8_t *px, UINT32 pw, UINT32 ph, HgRect box, float rad, bool cover, float op) {
    if (box.r <= box.l || box.b <= box.t) return;
    HgCom *bmp = hg_bmp_create(g, px, pw, ph);
    if (!bmp) return;
    float bw = hg_rw(box), bh = hg_rh(box);
    float sc = cover ? fmaxf(bw / (float)pw, bh / (float)ph) : fminf(bw / (float)pw, bh / (float)ph);
    float dw = (float)pw * sc, dh = (float)ph * sc;
    HgRect dst = hg_rc(box.l + (bw - dw) * 0.5f, box.t + (bh - dh) * 0.5f, dw, dh);
    bool pushed = rad > 0.1f && hg_push_rrect_layer(g, box, rad, 1.0f);
    if (!pushed) hg_push_clip(g, box);
    hg_bmp_draw(g, bmp, dst, op, 1u, NULL);
    if (pushed) hg_pop_layer(g); else hg_pop_clip(g);
    hg_rel(&bmp);
}
static inline void hg_fill_veil_hole(HgGfx *g, HgRect outer, HgRect hole, float rad, HgColor c) {
    if (c.a <= 0.0f || outer.r <= outer.l || outer.b <= outer.t) return;
    if (hole.r <= hole.l || hole.b <= hole.t) { hg_fill_rect(g, outer, c); return; }
    if (rad > 0.1f) {
        HgCom *rg = NULL, *rrg = NULL, *grp = NULL; HgRRect rr = hg_rr(hole, rad);
        if (SUCCEEDED(HG_CALL(g->d2d, 5, HRESULT, (HgCom *, const HgRect *, HgCom **))(g->d2d, &outer, &rg)) &&
            SUCCEEDED(HG_CALL(g->d2d, 6, HRESULT, (HgCom *, const HgRRect *, HgCom **))(g->d2d, &rr, &rrg))) {
            HgCom *arr[2] = { rg, rrg };
            if (SUCCEEDED(HG_CALL(g->d2d, 8, HRESULT, (HgCom *, UINT32, HgCom **, UINT32, HgCom **))(g->d2d, 0u, arr, 2u, &grp))) {
                HG_CALL(g->rt, 23, void, (HgCom *, HgCom *, HgCom *, HgCom *))(g->rt, grp, hg_col(g, c), NULL);
                hg_rel(&grp); hg_rel(&rrg); hg_rel(&rg); return;
            }
        }
        hg_rel(&grp); hg_rel(&rrg); hg_rel(&rg);
    }
    float hl = hg_clampf(hole.l, outer.l, outer.r), hr = hg_clampf(hole.r, outer.l, outer.r);
    float ht = hg_clampf(hole.t, outer.t, outer.b), hb = hg_clampf(hole.b, outer.t, outer.b);
    hg_fill_rect(g, (HgRect){ outer.l, outer.t, outer.r, ht }, c);
    hg_fill_rect(g, (HgRect){ outer.l, hb, outer.r, outer.b }, c);
    hg_fill_rect(g, (HgRect){ outer.l, ht, hl, hb }, c);
    hg_fill_rect(g, (HgRect){ hr, ht, outer.r, hb }, c);
}

// ---- DirectWrite text & Segoe Fluent Icons ----
// Returns an AddRef'd IDWriteTextFormat cached on g; caller must hg_rel it and must not mutate it.
static inline HgCom *hg_get_fmt(HgGfx *g, const wchar_t *fam, float size, UINT32 weight,
                                int align, int valign, int flags, float line_h) {
    if (!g || !g->dw || !fam || !(size > 0.0f)) return NULL;
    uint32_t sb = hg_f32_bits(size);
    float lh = line_h > 0.0f ? line_h : 0.0f;
    uint32_t lhb = hg_f32_bits(lh);
    UINT32 ff = (UINT32)(flags & (HG_TF_WRAP | HG_TF_ELLIPSIS | HG_TF_ICON));
    for (uint32_t i = 0; i < HG_FMT_CACHE_CAP; i++) {
        HgFmtSlot *sl = &g->fmts[i];
        if (sl->tf && sl->fam == fam && sl->size_bits == sb && sl->line_h_bits == lhb &&
            sl->weight == weight && sl->align == (UINT32)align &&
            sl->valign == (UINT32)valign && sl->flags == ff) {
            (void)HG_CALL(sl->tf, 1, ULONG, (HgCom *))(sl->tf);
            return sl->tf;
        }
    }
    HgCom *tf = NULL;
    if (FAILED(HG_CALL(g->dw, 15, HRESULT, (HgCom *, const WCHAR *, HgCom *, UINT32, UINT32, UINT32, float, const WCHAR *, HgCom **))(
            g->dw, fam, NULL, weight, 0u, 5u, size, L"en-us", &tf)) || !tf) return NULL;
    (void)HG_CALL(tf, 3, HRESULT, (HgCom *, UINT32))(tf, (UINT32)align);
    (void)HG_CALL(tf, 4, HRESULT, (HgCom *, UINT32))(tf, (UINT32)valign);
    (void)HG_CALL(tf, 5, HRESULT, (HgCom *, UINT32))(tf, (ff & HG_TF_WRAP) ? 0u : 1u);
    if (lh > 0.0f) (void)HG_CALL(tf, 10, HRESULT, (HgCom *, UINT32, float, float))(tf, 1u, lh, lh * 0.78f);
    if (ff & HG_TF_ELLIPSIS) {
        HgCom *sign = NULL;
        (void)HG_CALL(g->dw, 20, HRESULT, (HgCom *, HgCom *, HgCom **))(g->dw, tf, &sign);
        HgTrim tr = { 1u, 0u, 0u };
        (void)HG_CALL(tf, 9, HRESULT, (HgCom *, const HgTrim *, HgCom *))(tf, &tr, sign);
        hg_rel(&sign);
    }
    uint32_t idx = g->fmt_next % HG_FMT_CACHE_CAP;
    g->fmt_next = (idx + 1u) % HG_FMT_CACHE_CAP;
    hg_rel(&g->fmts[idx].tf);
    g->fmts[idx] = (HgFmtSlot){ fam, sb, lhb, weight, (UINT32)align, (UINT32)valign, ff, tf };
    (void)HG_CALL(tf, 1, ULONG, (HgCom *))(tf);
    return tf;
}
static inline HgCom *hg_make_layout(HgGfx *g, const wchar_t *s, float size, UINT32 weight,
                                    float mw, float mh, int align, int valign, int flags, float line_h) {
    if (!s || !g->dw) return NULL;
    UINT32 len = (UINT32)wcslen(s);
    const wchar_t *fam = (flags & HG_TF_ICON) ? g->icon_font : g->ui_font;
    HgCom *tf = hg_get_fmt(g, fam, size, weight, align, valign, flags, line_h);
    if (!tf) return NULL;
    HgCom *tl = NULL;
    if (SUCCEEDED(HG_CALL(g->dw, 18, HRESULT, (HgCom *, const WCHAR *, UINT32, HgCom *, float, float, HgCom **))(
            g->dw, s, len, tf, fmaxf(1.0f, mw), fmaxf(1.0f, mh), &tl)) && tl && (flags & HG_TF_TABULAR) && g->tnum && len > 0)
        (void)HG_CALL(tl, 40, HRESULT, (HgCom *, HgCom *, HgTextRange))(tl, g->tnum, (HgTextRange){ 0u, len });
    hg_rel(&tf);
    return tl;
}
static inline void hg_measure_text(HgGfx *g, const wchar_t *s, float size, UINT32 weight,
                                   float max_w, int flags, float line_h, float *out_w, float *out_h) {
    if (out_w) *out_w = 0.0f;
    if (out_h) *out_h = 0.0f;
    if (!s || !s[0] || !hg_gfx_ensure(g)) return;
    HgCom *tl = hg_make_layout(g, s, size, weight, max_w > 0 ? max_w : 4096.0f, 16384.0f, 0, 0, flags, line_h);
    HgTextMetrics m;
    if (tl && SUCCEEDED(HG_CALL(tl, 60, HRESULT, (HgCom *, HgTextMetrics *))(tl, &m))) {
        if (out_w) *out_w = m.wws;
        if (out_h) *out_h = m.h;
    }
    hg_rel(&tl);
}
static inline void hg_draw_text(HgGfx *g, const wchar_t *s, HgRect r, float size, UINT32 weight,
                                HgColor c, int align, int valign, int flags, float line_h) {
    if (!s || !s[0] || c.a <= 0.0f || r.r <= r.l || r.b <= r.t) return;
    HgCom *tl = hg_make_layout(g, s, size, weight, hg_rw(r), hg_rh(r), align, valign, flags, line_h);
    if (!tl) return;
    HG_CALL(g->rt, 28, void, (HgCom *, HgPt, HgCom *, HgCom *, UINT32))(g->rt, (HgPt){ r.l, r.t }, tl, hg_col(g, c), (flags & HG_TF_CLIP) ? 2u : 0u);
    hg_rel(&tl);
}
static inline void hg_draw_icon(HgGfx *g, wchar_t glyph, HgRect box, float size, HgColor c) {
    wchar_t buf[2] = { glyph, L'\0' };
    hg_draw_text(g, buf, box, size, 400u, c, HG_AL_CENTER, HG_VA_CENTER, HG_TF_ICON, 0.0f);
}

// ---- Smoked-glass pill shell (soft drop shadow + translucent gradient + specular rim) ----
static inline void hg_draw_shadow_rrect(HgGfx *g, HgRect r, float rad, float blur, float dy, float alpha) {
    if (alpha <= 0.001f || blur <= 0.2f) return;
    float total = 0.0f, wt[10];
    for (int i = 0; i < 10; i++) { float u = (float)(i + 1) * 0.1f; wt[i] = expf(-3.2f * u * u); total += wt[i]; }
    for (int i = 9; i >= 0; i--) {
        float u = (float)(i + 1) * 0.1f, pad = u * blur, oy = dy * (0.45f + 0.55f * u);
        hg_fill_rrect(g, (HgRect){ r.l - pad, r.t - pad + oy, r.r + pad, r.b + pad + oy }, rad + pad, hg_gray(0, alpha * (wt[i] / total) * 1.35f));
    }
}
static inline void hg_draw_glass_pill(HgGfx *g, HgRect r, float rad, bool dark, bool shadow, float lift) {
    if (shadow) {
        float l = hg_clampf(lift, 0.0f, 1.0f);
        hg_draw_shadow_rrect(g, r, rad, dark ? (12.0f + 10.0f * l) : (12.0f + 8.0f * l),
                             dark ? (4.0f + 4.0f * l) : (3.5f + 3.0f * l), dark ? (0.34f + 0.14f * l) : (0.16f + 0.08f * l));
        hg_draw_shadow_rrect(g, r, rad, 3.2f, 1.2f, dark ? 0.36f : 0.14f);
    }
    hg_stroke_rrect(g, hg_inset(r, -0.5f, -0.5f), rad + 0.5f, 1.0f, dark ? hg_gray(0, 0.52f) : hg_rgba(HG_SMOKE, 0.09f));
    if (dark) hg_fill_rrect_vgrad(g, r, rad, hg_rgba(0x202026u, 0.92f), hg_rgba(0x131317u, 0.95f));
    else      hg_fill_rrect_vgrad(g, r, rad, hg_rgba(0xFFFFFFu, 0.94f), hg_rgba(0xF1F2F6u, 0.96f));
}
static inline void hg_draw_glass_rim(HgGfx *g, HgRect r, float rad, bool dark, float hair) {
    HgRect ir = hg_inset(r, hair * 0.5f, hair * 0.5f); float rr = hg_inner_r(rad, hair * 0.5f);
    if (dark) hg_stroke_rrect_vgrad(g, ir, rr, hair, hg_rgba(0xF2F7FFu, 0.32f), hg_rgba(0xF2F7FFu, 0.06f));
    else      hg_stroke_rrect_vgrad(g, ir, rr, hair, hg_rgba(0xFFFFFFu, 0.90f), hg_rgba(HG_SMOKE, 0.10f));
}
static inline HgColor hg_mix_col(uint32_t h0, float a0, uint32_t h1, float a1, float t) {
    float k = hg_clampf(t, 0.0f, 1.0f); HgColor c0 = hg_rgba(h0, a0), c1 = hg_rgba(h1, a1);
    return (HgColor){ c0.r + (c1.r - c0.r) * k, c0.g + (c1.g - c0.g) * k, c0.b + (c1.b - c0.b) * k, c0.a + (c1.a - c0.a) * k };
}
static inline void hg_draw_plate(HgGfx *g, HgRect r, float rad, float hair) {
    hg_draw_shadow_rrect(g, r, rad, 8.0f, 2.0f, 0.38f);
    hg_fill_rrect(g, r, rad, hg_rgba(0x17171Bu, 0.88f));
    float lw = fmaxf(0.5f, hair);
    hg_stroke_rrect(g, hg_inset(r, lw * 0.5f, lw * 0.5f), hg_inner_r(rad, lw * 0.5f), lw, hg_gray(255, 0.18f));
}
static inline void hg_draw_puck(HgGfx *g, float cx, float cy, float side, wchar_t glyph, float pt,
                                bool hov, bool prs, bool danger, float hair) {
    float s = side * (prs ? 0.93f : 1.0f), hot = prs ? 1.0f : (hov ? 0.72f : 0.0f);
    HgRect r = hg_rc(cx - s * 0.5f, cy - s * 0.5f, s, s);
    // Keep hovered pucks rich smoked charcoal so white glyphs stay legible on both dark and white images.
    HgColor bg = (danger && hot > 0.0f) ? hg_mix_col(HG_RED, 1.0f, prs ? 0xC4261Eu : 0xFF6A60u, 1.0f, prs ? 0.85f : 0.25f)
                                        : (prs ? hg_rgba(0x4A4D5Au, 0.94f) : (hov ? hg_rgba(0x3B3E4Au, 0.90f) : hg_rgba(HG_SMOKE, 0.62f)));
    hg_fill_rrect(g, r, s * 0.5f, bg);
    float lw = fmaxf(0.5f, hair);
    hg_stroke_rrect(g, hg_inset(r, lw * 0.5f, lw * 0.5f), s * 0.5f, lw, hg_gray(255, hot > 0.0f ? 0.42f : 0.22f));
    hg_draw_icon(g, glyph, r, pt, hg_gray(255, 1.0f));
}

// ---- Win32 / DWM overlay window helpers ----
static inline float hg_win_dpi(HWND hwnd) { UINT d = hwnd ? GetDpiForWindow(hwnd) : GetDpiForSystem(); return d >= 48u ? (float)d : 96.0f; }
static inline void hg_win_work_area(POINT pt, RECT *out_work) {
    HMONITOR mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    MONITORINFO mi = { .cbSize = sizeof(mi) };
    if (mon && GetMonitorInfoW(mon, &mi)) *out_work = mi.rcWork;
    else *out_work = (RECT){ 0, 0, 1920, 1040 };
}
static inline void hg_win_apply_acrylic(HWND hwnd, bool dark) {
    if (!hwnd) return;
    BOOL dm = dark ? TRUE : FALSE, no_tr = TRUE;
    int sbt = 3, wcp = 2; // DWMSBT_TRANSIENTWINDOW (Acrylic), DWMWCP_ROUND (8 DIP)
    COLORREF bc = dark ? RGB(0x3A, 0x3C, 0x44) : RGB(0xCC, 0xCE, 0xD6);
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_DARK, &dm, sizeof(dm));
    bool has_backdrop = SUCCEEDED(DwmSetWindowAttribute(hwnd, HG_DWMWA_BACKDROP, &sbt, sizeof(sbt)));
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_CORNER, &wcp, sizeof(wcp));
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_BORDER, &bc, sizeof(bc));
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_NO_TRANS, &no_tr, sizeof(no_tr));
    if (has_backdrop) {
        HgMargins m = { -1, -1, -1, -1 };
        (void)DwmExtendFrameIntoClientArea(hwnd, &m);
    }
    (void)SetPropW(hwnd, L"NonRudeHWND", (HANDLE)1);
}
static inline void hg_win_apply_layered(HWND hwnd, bool exclude_capture) {
    if (!hwnd) return;
    BOOL no_tr = TRUE;
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_NO_TRANS, &no_tr, sizeof(no_tr));
    (void)SetPropW(hwnd, L"NonRudeHWND", (HANDLE)1);
    if (exclude_capture) (void)SetWindowDisplayAffinity(hwnd, HG_WDA_EXCLUDE);
}
static inline void hg_surf_present_layered(HWND hwnd, const HgSurface *s, int x, int y, BYTE alpha) {
    if (!hwnd || !s || !s->dc) return;
    POINT dst = { x, y }, src = { 0, 0 }; SIZE sz = { s->w, s->h };
    BLENDFUNCTION bf = { AC_SRC_OVER, 0, alpha, AC_SRC_ALPHA };
    (void)UpdateLayeredWindow(hwnd, NULL, &dst, &sz, s->dc, &src, 0, &bf, ULW_ALPHA);
}
static inline void hg_surf_blit(HDC dst, const HgSurface *s) {
    if (dst && s && s->dc) (void)BitBlt(dst, 0, 0, s->w, s->h, s->dc, 0, 0, SRCCOPY);
}
#endif
