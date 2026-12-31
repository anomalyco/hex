// Windows 11 Screenshot Editor: model, geometry, hit-testing, 4-mode redaction,
// Direct2D mark/crop/frame rendering, and crop/backdrop helpers.
// Header-only static inline C11; mirrors mac/shot_editor_render.h.
#ifndef HEX_SHOT_EDITOR_RENDER_WIN_H
#define HEX_SHOT_EDITOR_RENDER_WIN_H

#include "glass_win.h"
#include <limits.h>
#include <stdio.h>

#define SE_PATH_MAX       4096u
#define SE_MAX_FILE_BYTES (64ull * 1024ull * 1024ull)
#define SE_MAX_ENC_BYTES  (128ull * 1024ull * 1024ull)
#define SE_MAX_DIM        16384u
#define SE_MAX_PIXELS     (64ull * 1024ull * 1024ull)
#define SE_MAX_MARKS      1024
#define SE_MAX_POINTS     1500
#define SE_MAX_UNDO       64
#define SE_MAX_TEXT       512
#define SE_MAX_HITS       192
#define SE_REDACT_CACHE_CAP       32
#define SE_REDACT_CACHE_MAX_BYTES (64ull * 1024ull * 1024ull)
#define SE_REL(p) do { if (p) { (p)->lpVtbl->Release(p); (p) = NULL; } } while (0)

typedef enum {
    SE_TOOL_SELECT = 0, SE_TOOL_ARROW, SE_TOOL_LINE, SE_TOOL_RECT, SE_TOOL_ELLIPSE,
    SE_TOOL_PEN, SE_TOOL_HIGHLIGHT, SE_TOOL_TEXT, SE_TOOL_REDACT, SE_TOOL_STEP, SE_TOOL_CROP,
    SE_TOOL_COUNT
} SeTool;
typedef enum { SE_TS_STANDARD = 0, SE_TS_OUTLINED, SE_TS_LABEL, SE_TS_PILL, SE_TS_MONO, SE_TS_COUNT } SeTextStyle;
typedef enum { SE_REDACT_PIXELATE = 0, SE_REDACT_SECURE, SE_REDACT_SMOOTH, SE_REDACT_BLACK, SE_REDACT_COUNT } SeRedactMode;
typedef enum { SE_ASP_FREE = 0, SE_ASP_16_9, SE_ASP_4_3, SE_ASP_1_1, SE_ASP_9_16, SE_ASP_COUNT } SeAspect;
typedef enum {
    SE_PK_COLOR = 0, SE_PK_WIDTH, SE_PK_FONT, SE_PK_TEXT, SE_PK_MASK, SE_PK_OPACITY, SE_PK_ASPECT, SE_PK_COUNT
} SePickerKind;
typedef enum { SE_POPUP_NONE = 0, SE_POPUP_PICKER, SE_POPUP_MORE, SE_POPUP_FRAME } SePopupKind;
typedef enum {
    SE_DRAG_NONE = 0, SE_DRAG_DRAW, SE_DRAG_MOVE, SE_DRAG_RESIZE, SE_DRAG_CROP, SE_DRAG_SLIDER, SE_DRAG_PAN
} SeDragKind;
enum { SE_PLATE_TOOLS = 0, SE_PLATE_OPTIONS, SE_PLATE_HISTORY, SE_PLATE_ACTIONS, SE_PLATE_COUNT };
enum {
    SE_HIT_NONE = 0, SE_HIT_TOOL_BASE = 100, SE_HIT_PICKER_BASE = 200,
    SE_HIT_TOGGLE_FILL = 220, SE_HIT_TOGGLE_ROUND = 221, SE_HIT_SLIDER = 222,
    SE_HIT_CROP_RESET = 223, SE_HIT_CROP_DONE = 224,
    SE_HIT_UNDO = 230, SE_HIT_REDO = 231, SE_HIT_FRAME = 232, SE_HIT_SAVE = 233,
    SE_HIT_SAVE_AS = 234, SE_HIT_PIN = 235, SE_HIT_MORE = 236, SE_HIT_DONE = 237, SE_HIT_COPY = 238,
    SE_HIT_ZOOM_OUT = 250, SE_HIT_ZOOM_IN = 251, SE_HIT_ZOOM_FIT = 252, SE_HIT_ZOOM_100 = 253,
    SE_HIT_POPUP_SHELL = 400, SE_HIT_CHOICE_BASE = 500, SE_HIT_FRAME_BASE = 560,
    SE_HIT_MORE_UNDO = 700, SE_HIT_MORE_REDO = 701, SE_HIT_MORE_SAVE = 702, SE_HIT_MORE_SAVE_AS = 703,
    SE_HIT_MORE_PIN = 704, SE_HIT_MORE_REVEAL = 705, SE_HIT_MORE_FRAME = 706,
    SE_HIT_MORE_DELETE = 707, SE_HIT_MORE_CLEAR = 708, SE_HIT_MORE_CLOSE = 709,
};

static const float SE_PAD = 12.0f, SE_GAP = 12.0f, SE_MIN_W = 620.0f, SE_MIN_H = 400.0f;
static const float SE_TOOLS_H = 38.0f, SE_PLATE_IN = 5.0f, SE_PLATE_GAP = 8.0f, SE_BTN = 28.0f;
static const float SE_CROP_PAD = 14.0f, SE_INNER_R = 8.0f, SE_OPT_GAP = 2.0f;
static const float SE_SLIDER_W = 92.0f, SE_SLIDER_KNOB = 13.0f, SE_HANDLE_SZ = 9.0f, SE_MORE_W = 232.0f;

static const uint32_t SE_PALETTE[10] = {
    0x171717u, 0xed3838u, 0xff812du, 0xffdc00u, 0x26b653u,
    0x00b9aau, 0x2477edu, 0x9551edu, 0xff54a7u, 0xffffffu,
};
static const uint32_t SE_HIGHLIGHTERS[10] = {
    0xffdc00u, 0xff912fu, 0xff7161u, 0xff72b9u, 0xc491ffu,
    0x58baffu, 0x4cdeefu, 0x50e887u, 0xffffffu, 0x171717u,
};
static const uint16_t SE_WIDTHS[9] = { 1, 2, 3, 4, 6, 8, 12, 16, 24 };
static const uint16_t SE_FONT_SIZES[12] = { 12, 14, 16, 18, 20, 24, 28, 32, 40, 48, 64, 96 };
static const uint8_t  SE_OPACITIES[5] = { 20, 40, 60, 80, 100 };
static const uint32_t SE_FRAME_GRADS[4][2] = {
    { 0x22304Fu, 0x4E4A8Au }, { 0x153B4Cu, 0x2B7A78u },
    { 0x5A2A4Cu, 0xB5535Cu }, { 0xDCE3F0u, 0xBFCBE2u },
};

typedef struct {
    uint32_t color; uint16_t size; SeTextStyle text; SeRedactMode redaction;
    uint8_t opacity, strength; bool filled, rounded;
} SeStyle;
typedef struct {
    SeTool tool; SeStyle style; HgPt *pts; int pt_n, pt_cap;
    wchar_t *text; int step_num;
} SeMark;
typedef struct {
    SeMark *marks; int mark_n; bool has_crop, frame_on; int frame_preset;
    HgRect crop; int sel;
} SeUndo;
typedef struct { uint8_t *px; uint32_t w, h; double dpi; } SeImage;
typedef struct { HgRect r; int tag; bool enabled, pointer; } SeHit;
typedef struct { SeHit items[SE_MAX_HITS]; int n; } SeHitList;
typedef struct {
    HgRect panel, stage, frame_r, image, viewport, plate[SE_PLATE_COUNT], done_r, copy_r, zoom_r;
    float fit, base_fit, scale, frame_rad;
    int frame_pad;
    bool show_history, show_save_as, show_pin, show_done, compact_copy;
} SeLayout;
typedef struct {
    const uint8_t *src_px;
    uint64_t src_gen;
    int ox, oy, sw, sh;
    int fl, ft, fr, fb;
    uint32_t scale_bits;
    SeRedactMode mode;
    uint8_t strength;
} SeRedactKey;
typedef struct {
    SeRedactKey key;
    HgCom *bmp;
    int rx0, ry0, rw, rh;
    size_t bytes;
    uint64_t last_use;
} SeRedactSlot;
typedef struct {
    HgCom *rt;
    SeRedactSlot slots[SE_REDACT_CACHE_CAP];
    size_t bytes;
    uint64_t tick, builds, hits;
} SeRedactCache;
typedef struct {
    SeImage img; wchar_t *file_w; char *file_u8;
    SeMark *marks; int mark_n, mark_cap;
    SeUndo undo[SE_MAX_UNDO], redo[SE_MAX_UNDO]; int undo_n, redo_n;
    SeMark draft; bool has_draft;
    SeTool tool; SeStyle styles[SE_TOOL_COUNT], typing_style;
    bool has_crop, crop_prev_has, frame_on, dark, has_backdrop, ui_open, dirty, tracking, caret_on, space_down;
    bool is_typing, copied_flash, saved_flash, pinned_flash, zoom_is_100;
    int frame_preset, sel, edit_text_idx, hov_tag, press_tag, drag_handle, caret_pos;
    SeAspect crop_aspect; HgRect crop, crop_prev;
    SePopupKind popup; SePickerKind open_picker;
    SeDragKind drag_kind; bool drag_pushed_undo;
    HgPt drag_start_shot, drag_start_vp, pan, pan_start, typing_at;
    HgRect drag_start_rect, triggers[SE_PK_COUNT], slider_track, more_r, frame_btn_r, scroll_r;
    HgPt *drag_pts; int drag_pt_n;
    wchar_t typing_buf[SE_MAX_TEXT], toast[64];
    float zoom, shot_scale, dpi, popup_scroll;
    HgTrack tool_pill; double last_tick;
    SeLayout layout; SeHitList hits;
    uint64_t active_gen;
    HgCom *cached_bmp, *cached_rt;
    SeRedactCache redact_cache;
} SeState;

static inline bool se_dims_valid(uint32_t w, uint32_t h) {
    return w > 0u && h > 0u && w <= SE_MAX_DIM && h <= SE_MAX_DIM && (uint64_t)w * (uint64_t)h <= SE_MAX_PIXELS;
}
static inline uint32_t se_contrast_ink(uint32_t hex) {
    return (30u * ((hex >> 16) & 255u) + 59u * ((hex >> 8) & 255u) + 11u * (hex & 255u) > 15000u) ? 0x171717u : 0xffffffu;
}
static inline HgColor se_ink(bool dark, float a) { return dark ? hg_rgba(0xF5F7FAu, a) : hg_rgba(HG_SMOKE, a); }
static inline bool se_text_backed(SeTextStyle t) { return t == SE_TS_LABEL || t == SE_TS_PILL; }
static inline SeStyle se_style_def(void) {
    return (SeStyle){ SE_PALETTE[1], 4, SE_TS_STANDARD, SE_REDACT_PIXELATE, 40, 50, false, false };
}
static inline float se_aspect_ratio(SeAspect a) {
    static const float r[SE_ASP_COUNT] = { 0.0f, 16.0f / 9.0f, 4.0f / 3.0f, 1.0f, 9.0f / 16.0f };
    return (a >= 0 && a < SE_ASP_COUNT) ? r[a] : 0.0f;
}
static inline SeTool se_active_tool(const SeState *st) {
    if (st->is_typing) return SE_TOOL_TEXT;
    if (st->tool == SE_TOOL_SELECT && st->sel >= 0 && st->sel < st->mark_n) return st->marks[st->sel].tool;
    return st->tool;
}
static inline SeStyle se_active_style(const SeState *st) {
    if (st->is_typing) return st->typing_style;
    if (st->sel >= 0 && st->sel < st->mark_n) return st->marks[st->sel].style;
    return st->styles[st->tool];
}
static inline void se_hit_add(SeHitList *h, HgRect r, int tag, bool en, bool ptr) {
    if (h && h->n < SE_MAX_HITS && r.r > r.l && r.b > r.t) h->items[h->n++] = (SeHit){ r, tag, en, ptr };
}
static inline int se_hit_test(const SeHitList *h, float x, float y, bool *out_ptr) {
    if (out_ptr) *out_ptr = false;
    for (int i = h ? h->n - 1 : -1; i >= 0; i--) {
        if (hg_pt_in(h->items[i].r, x, y)) {
            if (out_ptr) *out_ptr = h->items[i].enabled && h->items[i].pointer;
            return h->items[i].enabled ? h->items[i].tag : SE_HIT_NONE;
        }
    }
    return SE_HIT_NONE;
}
static inline bool se_hit_in_popup(const SeHitList *h, float x, float y) {
    for (int i = h ? h->n - 1 : -1; i >= 0; i--)
        if (h->items[i].tag == SE_HIT_POPUP_SHELL && hg_pt_in(h->items[i].r, x, y)) return true;
    return false;
}
static inline void se_frame_metrics(float vw, float vh, bool on, int *out_pad, float *out_rad) {
    if (!on) { *out_pad = 0; *out_rad = 0.0f; return; }
    float mn = fminf(vw, vh);
    *out_pad = (int)lroundf(hg_clampf(mn * 0.085f, 24.0f, 128.0f));
    *out_rad = hg_clampf(mn * 0.022f, 10.0f, 26.0f);
}
static inline float se_step_radius(SeStyle s, float sf) {
    return (11.0f + hg_clampf((float)s.size, 1.0f, 24.0f) * 0.9f) * sf;
}

// ---- DirectWrite font helper (supports Mono style alongside UI font) ----
static inline HgCom *se_make_text_layout(HgGfx *g, const wchar_t *s, float sz, SeTextStyle ts) {
    if (!s || !g || !g->dw) return NULL;
    const wchar_t *fam = (ts == SE_TS_MONO) ? L"Consolas" : g->ui_font;
    UINT32 wt = (ts == SE_TS_MONO) ? 600u : 700u;
    HgCom *tf = NULL, *tl = NULL;
    if (FAILED(HG_CALL(g->dw, 15, HRESULT, (HgCom *, const WCHAR *, HgCom *, UINT32, UINT32, UINT32, float, const WCHAR *, HgCom **))(
            g->dw, fam, NULL, wt, 0u, 5u, fmaxf(sz, 4.0f), L"en-us", &tf))) return NULL;
    (void)HG_CALL(tf, 5, HRESULT, (HgCom *, UINT32))(tf, 1u); // NO_WRAP
    (void)HG_CALL(g->dw, 18, HRESULT, (HgCom *, const WCHAR *, UINT32, HgCom *, float, float, HgCom **))(
        g->dw, s, (UINT32)wcslen(s), tf, 16384.0f, 4096.0f, &tl);
    hg_rel(&tf);
    return tl;
}
static inline void se_measure_mark_text(HgGfx *g, const wchar_t *s, float sz, SeTextStyle ts, float *ow, float *oh) {
    float lh = sz * 1.25f;
    *ow = sz * 0.6f; *oh = lh;
    if (!s || !s[0]) { *ow = 0.0f; return; }
    if (!g || !hg_gfx_ensure(g)) { *ow = (float)wcslen(s) * sz * 0.58f; return; }
    HgCom *tl = se_make_text_layout(g, s, sz, ts);
    HgTextMetrics m;
    if (tl && SUCCEEDED(HG_CALL(tl, 60, HRESULT, (HgCom *, HgTextMetrics *))(tl, &m))) {
        *ow = m.wws; *oh = fmaxf(m.h, lh * 0.85f);
    }
    hg_rel(&tl);
}
static inline HgRect se_mark_bounds(HgGfx *g, const SeMark *m, float scale) {
    if (!m || m->pt_n <= 0) return (HgRect){ 0, 0, 0, 0 };
    if (m->tool == SE_TOOL_STEP) {
        float r = se_step_radius(m->style, scale);
        return (HgRect){ m->pts[0].x - r, m->pts[0].y - r, m->pts[0].x + r, m->pts[0].y + r };
    }
    if (m->tool == SE_TOOL_TEXT) {
        float fsz = (float)m->style.size * scale, tw = 0, th = 0;
        se_measure_mark_text(g, m->text, fsz, m->style.text, &tw, &th);
        if (tw < fsz * 0.5f) tw = fsz * 0.5f;
        float px = se_text_backed(m->style.text) ? fsz * (m->style.text == SE_TS_PILL ? 0.56f : 0.32f) : 0.0f;
        float py = se_text_backed(m->style.text) ? fsz * 0.14f : 0.0f;
        return (HgRect){ m->pts[0].x - px, m->pts[0].y - py, m->pts[0].x + tw + px, m->pts[0].y + th + py };
    }
    float x0 = m->pts[0].x, y0 = m->pts[0].y, x1 = x0, y1 = y0;
    for (int i = 1; i < m->pt_n; i++) {
        x0 = fminf(x0, m->pts[i].x); y0 = fminf(y0, m->pts[i].y);
        x1 = fmaxf(x1, m->pts[i].x); y1 = fmaxf(y1, m->pts[i].y);
    }
    return (HgRect){ x0, y0, x1, y1 };
}
static inline float se_dist_seg(HgPt p, HgPt a, HgPt b) {
    float vx = b.x - a.x, vy = b.y - a.y, l2 = vx * vx + vy * vy;
    if (l2 <= 1e-6f) return hypotf(p.x - a.x, p.y - a.y);
    float t = hg_clampf(((p.x - a.x) * vx + (p.y - a.y) * vy) / l2, 0.0f, 1.0f);
    return hypotf(p.x - (a.x + vx * t), p.y - (a.y + vy * t));
}
static inline int se_hit_marks(HgGfx *g, const SeState *st, HgPt pt) {
    float sc = st->shot_scale > 0 ? st->shot_scale : 1.0f, pad = 7.0f * sc;
    for (int i = st->mark_n - 1; i >= 0; i--) {
        const SeMark *m = &st->marks[i];
        if (m->pt_n <= 0) continue;
        float hw = (float)m->style.size * sc * 0.5f;
        if (m->tool == SE_TOOL_LINE || m->tool == SE_TOOL_ARROW) {
            if (se_dist_seg(pt, m->pts[0], m->pts[m->pt_n - 1]) <= pad + hw) return i;
        } else if (m->tool == SE_TOOL_PEN) {
            if (m->pt_n == 1 && hypotf(pt.x - m->pts[0].x, pt.y - m->pts[0].y) <= pad + hw) return i;
            for (int k = 1; k < m->pt_n; k++)
                if (se_dist_seg(pt, m->pts[k - 1], m->pts[k]) <= pad + hw) return i;
        } else if (hg_pt_in(hg_inset(se_mark_bounds(g, m, sc), -pad, -pad), pt.x, pt.y)) {
            return i;
        }
    }
    return -1;
}
static inline int se_hit_mark_handle(HgGfx *g, const SeMark *m, HgPt pt, float fit, float sc) {
    if (!m || m->pt_n <= 0) return -1;
    float reach = 8.5f / fmaxf(fit, 0.05f);
    if (m->tool == SE_TOOL_RECT || m->tool == SE_TOOL_ELLIPSE || m->tool == SE_TOOL_REDACT || m->tool == SE_TOOL_HIGHLIGHT) {
        HgRect r = se_mark_bounds(g, m, sc);
        HgPt cs[4] = { { r.l, r.t }, { r.r, r.t }, { r.r, r.b }, { r.l, r.b } };
        for (int i = 0; i < 4; i++) if (fabsf(pt.x - cs[i].x) <= reach && fabsf(pt.y - cs[i].y) <= reach) return i;
    } else if (m->tool == SE_TOOL_LINE || m->tool == SE_TOOL_ARROW) {
        if (hypotf(pt.x - m->pts[0].x, pt.y - m->pts[0].y) <= reach) return 0;
        if (hypotf(pt.x - m->pts[m->pt_n - 1].x, pt.y - m->pts[m->pt_n - 1].y) <= reach) return 1;
    }
    return -1;
}
static inline int se_hit_crop_handle(HgRect c, HgPt pt, float fit) {
    float r = 10.5f / fmaxf(fit, 0.05f), xm = (c.l + c.r) * 0.5f, ym = (c.t + c.b) * 0.5f;
    HgPt pts[8] = { {c.l,c.t},{xm,c.t},{c.r,c.t},{c.r,ym},{c.r,c.b},{xm,c.b},{c.l,c.b},{c.l,ym} };
    for (int i = 0; i < 8; i++) if (fabsf(pt.x - pts[i].x) <= r && fabsf(pt.y - pts[i].y) <= r) return i;
    return hg_pt_in(c, pt.x, pt.y) ? 8 : -1;
}
static inline HgRect se_fit_aspect(HgRect c, float ar, float iw, float ih) {
    if (ar <= 0.0f) return c;
    float cx = (c.l + c.r) * 0.5f, cy = (c.t + c.b) * 0.5f;
    float w = fmaxf(hg_rw(c), 16.0f), h = fmaxf(hg_rh(c), 16.0f);
    if (w / h > ar) w = h * ar; else h = w / ar;
    if (w > iw) { w = iw; h = w / ar; }
    if (h > ih) { h = ih; w = h * ar; }
    float x0 = hg_clampf(cx - w * 0.5f, 0.0f, fmaxf(iw - w, 0.0f));
    float y0 = hg_clampf(cy - h * 0.5f, 0.0f, fmaxf(ih - h, 0.0f));
    return (HgRect){ x0, y0, x0 + w, y0 + h };
}
static inline HgRect se_drag_crop(HgRect sr, HgPt sp, HgPt cp, int h, float iw, float ih, float ar) {
    float x0 = sr.l, y0 = sr.t, x1 = sr.r, y1 = sr.b, mn = fminf(16.0f, fminf(iw, ih));
    if (h == 8) {
        float cw = x1 - x0, ch = y1 - y0;
        x0 = hg_clampf(x0 + (cp.x - sp.x), 0.0f, fmaxf(iw - cw, 0.0f));
        y0 = hg_clampf(y0 + (cp.y - sp.y), 0.0f, fmaxf(ih - ch, 0.0f));
        return (HgRect){ x0, y0, x0 + cw, y0 + ch };
    }
    if (h == 9) {
        x0 = fminf(sp.x, cp.x); x1 = fmaxf(sp.x, cp.x);
        y0 = fminf(sp.y, cp.y); y1 = fmaxf(sp.y, cp.y);
        if (x1 - x0 < mn) x1 = fminf(iw, x0 + mn);
        if (y1 - y0 < mn) y1 = fminf(ih, y0 + mn);
        if (ar > 0.0f) return se_fit_aspect((HgRect){ x0, y0, x1, y1 }, ar, iw, ih);
        return (HgRect){ fmaxf(0, x0), fmaxf(0, y0), fminf(iw, x1), fminf(ih, y1) };
    }
    if (h == 0 || h == 6 || h == 7) x0 = hg_clampf(cp.x, 0.0f, x1 - mn);
    if (h == 2 || h == 3 || h == 4) x1 = hg_clampf(cp.x, x0 + mn, iw);
    if (h == 0 || h == 1 || h == 2) y0 = hg_clampf(cp.y, 0.0f, y1 - mn);
    if (h == 4 || h == 5 || h == 6) y1 = hg_clampf(cp.y, y0 + mn, ih);
    if (ar > 0.0f) {
        float w = x1 - x0, hh = y1 - y0;
        if (h == 1 || h == 5) {
            w = fminf(hh * ar, iw); hh = w / ar;
            float cx = (sr.l + sr.r) * 0.5f;
            x0 = hg_clampf(cx - w * 0.5f, 0.0f, iw - w); x1 = x0 + w;
            if (h == 1) y0 = y1 - hh; else y1 = y0 + hh;
        } else {
            hh = w / ar;
            if (h == 0 || h == 2) { if (y1 - hh < 0) { hh = y1; w = hh * ar; } y0 = y1 - hh; }
            else { if (y0 + hh > ih) { hh = ih - y0; w = hh * ar; } y1 = y0 + hh; }
            if (h == 0 || h == 6 || h == 7) x0 = x1 - w; else x1 = x0 + w;
        }
    }
    return (HgRect){ fmaxf(0, x0), fmaxf(0, y0), fminf(iw, x1), fminf(ih, y1) };
}

// ---- Pure-C 3-pass separable box blur & 4 redaction modes (BGRA) ----
static inline int se_box_radius(double sigma) {
    int r = (int)llround(sqrt(sigma * sigma + 0.25) - 0.5);
    return r < 1 ? 1 : (r > 192 ? 192 : r);
}
static inline void se_blur_1d(const uint8_t *src, uint8_t *dst, int len, int stride, int ch, int rad, bool clamp_edge, uint8_t pad) {
    uint32_t cnt = (uint32_t)(rad * 2 + 1), half = cnt / 2u, s[3] = { 0, 0, 0 };
    for (int k = -rad; k <= rad; k++) {
        for (int c = 0; c < ch; c++) {
            uint8_t v = (k < 0) ? (clamp_edge ? src[c] : pad) : (k >= len ? (clamp_edge ? src[(size_t)(len - 1) * stride + c] : pad) : src[(size_t)k * stride + c]);
            s[c] += v;
        }
    }
    for (int i = 0; i < len; i++) {
        int lv = i - rad, en = i + rad + 1;
        for (int c = 0; c < ch; c++) {
            dst[(size_t)i * stride + c] = (uint8_t)((s[c] + half) / cnt);
            uint8_t vl = (lv < 0) ? (clamp_edge ? src[c] : pad) : (lv >= len ? (clamp_edge ? src[(size_t)(len - 1) * stride + c] : pad) : src[(size_t)lv * stride + c]);
            uint8_t ve = (en < 0) ? (clamp_edge ? src[c] : pad) : (en >= len ? (clamp_edge ? src[(size_t)(len - 1) * stride + c] : pad) : src[(size_t)en * stride + c]);
            s[c] = s[c] + ve - vl;
        }
    }
}
static inline bool se_box_blur_3pass(uint8_t *buf, int w, int h, int ch, int rad, bool clamp_edge, uint8_t pad) {
    if (w <= 0 || h <= 0 || (uint64_t)w * (uint64_t)h > SE_MAX_PIXELS) return false;
    uint8_t *tmp = (uint8_t *)malloc((size_t)w * (size_t)h * (size_t)ch);
    if (!tmp) return false;
    int rs = w * ch;
    for (int p = 0; p < 3; p++) {
        for (int y = 0; y < h; y++) se_blur_1d(buf + (size_t)y * rs, tmp + (size_t)y * rs, w, ch, ch, rad, clamp_edge, pad);
        for (int x = 0; x < w; x++) se_blur_1d(tmp + (size_t)x * ch, buf + (size_t)x * ch, h, rs, ch, rad, clamp_edge, pad);
    }
    free(tmp);
    return true;
}
static inline bool se_redact_bounds(HgRect br, int *fl, int *ft, int *fr, int *fb) {
    if (!isfinite(br.l) || !isfinite(br.t) || !isfinite(br.r) || !isfinite(br.b)) return false;
    *fl = (int)floorf(hg_clampf(br.l, -65536.0f, 65536.0f));
    *ft = (int)floorf(hg_clampf(br.t, -65536.0f, 65536.0f));
    *fr = (int)ceilf(hg_clampf(br.r, -65536.0f, 65536.0f));
    *fb = (int)ceilf(hg_clampf(br.b, -65536.0f, 65536.0f));
    return true;
}
static inline uint8_t *se_make_redact_patch(const uint8_t *src_pbgra, int ox, int oy, int sw, int sh,
                                            HgRect br, SeStyle st, float scale, int *rx0, int *ry0, int *rw, int *rh) {
    int fl = 0, ft = 0, fr = 0, fb = 0;
    if (!se_redact_bounds(br, &fl, &ft, &fr, &fb)) return NULL;
    int x0 = fl < ox ? ox : fl, y0 = ft < oy ? oy : ft;
    int x1 = fr > ox + sw ? ox + sw : fr, y1 = fb > oy + sh ? oy + sh : fb;
    int w = x1 - x0, h = y1 - y0;
    if (w <= 0 || h <= 0 || !se_dims_valid((uint32_t)w, (uint32_t)h)) return NULL;
    size_t area = (size_t)w * (size_t)h;
    uint8_t *out = (uint8_t *)malloc(area * 4u);
    if (!out) return NULL;
    double str = (double)(st.strength > 100 ? 100 : (st.strength < 1 ? 1 : st.strength));
    double sc = scale > 0.0f ? (double)scale : 1.0;
    if (st.redaction == SE_REDACT_SECURE) {
        // Synthetic blurred bars: never reads underlying screenshot pixels.
        int rad = se_box_radius((3.0 + str * 0.23) * sc);
        uint8_t *mask = (uint8_t *)calloc(area, 1u);
        if (!mask) { free(out); return NULL; }
        double full_h = fmax((double)(fb - ft), 1.0), step = fmax(12.0 * sc, 2.0);
        long long k = x0 > fl ? (long long)((x0 - fl) / step) - 1 : 0;
        if (k < 0) k = 0;
        for (;; k++) {
            long long idx = k * 12; double bl = fl + idx * sc;
            if (bl >= x1) break;
            double bw = (double)(5 + (idx % 7)) * sc;
            if (bl + bw <= x0) continue;
            double bt = ft + full_h * 0.25, bh = full_h * (0.35 + 0.2 * sin((double)idx));
            int xs = (int)fmax(floor(bl), x0), xe = (int)fmin(ceil(bl + bw), x1);
            int ys = (int)fmax(floor(bt), y0), ye = (int)fmin(ceil(bt + bh), y1);
            for (int y = ys; y < ye; y++)
                for (int x = xs; x < xe; x++) mask[(size_t)(y - y0) * w + (x - x0)] = 255u;
        }
        (void)se_box_blur_3pass(mask, w, h, 1, rad, false, 0u);
        const uint32_t bg[3] = { 0xd1u, 0xcbu, 0xc7u }, ink[3] = { 0x7fu, 0x72u, 0x67u }; // BGR
        for (size_t i = 0; i < area; i++) {
            uint32_t a = mask[i];
            for (int c = 0; c < 3; c++) out[i * 4u + c] = (uint8_t)((bg[c] * (255u - a) + ink[c] * a + 127u) / 255u);
            out[i * 4u + 3u] = 255u;
        }
        free(mask);
    } else if (!src_pbgra) {
        free(out); return NULL;
    } else if (st.redaction == SE_REDACT_PIXELATE) {
        double block = fmax((2.0 + str * 0.24) * sc, 2.0);
        int cols = (int)fmax(ceil((double)w / block), 1.0), rows = (int)fmax(ceil((double)h / block), 1.0);
        uint64_t cn64 = (uint64_t)cols * (uint64_t)rows;
        if (cn64 > SE_MAX_PIXELS) { free(out); return NULL; }
        size_t cn = (size_t)cn64;
        uint64_t *sum = (uint64_t *)calloc(cn * 3u, sizeof(uint64_t));
        uint32_t *cnt = (uint32_t *)calloc(cn, sizeof(uint32_t));
        if (!sum || !cnt) { free(sum); free(cnt); free(out); return NULL; }
        for (int ly = 0; ly < h; ly++) {
            int cr = (int)(((uint64_t)ly * (uint64_t)rows) / (uint64_t)h);
            const uint8_t *sr = src_pbgra + ((size_t)(y0 - oy + ly) * (size_t)sw + (size_t)(x0 - ox)) * 4u;
            for (int lx = 0; lx < w; lx++) {
                int cc = (int)(((uint64_t)lx * (uint64_t)cols) / (uint64_t)w);
                size_t sl = (size_t)cr * (size_t)cols + (size_t)cc;
                const uint8_t *p = sr + (size_t)lx * 4u; uint32_t ia = 255u - p[3];
                sum[sl * 3u + 0] += p[0] + ia; sum[sl * 3u + 1] += p[1] + ia; sum[sl * 3u + 2] += p[2] + ia;
                cnt[sl]++;
            }
        }
        for (int ly = 0; ly < h; ly++) {
            int cr = (int)(((uint64_t)ly * (uint64_t)rows) / (uint64_t)h);
            for (int lx = 0; lx < w; lx++) {
                int cc = (int)(((uint64_t)lx * (uint64_t)cols) / (uint64_t)w);
                size_t sl = (size_t)cr * (size_t)cols + (size_t)cc;
                uint32_t c = cnt[sl]; uint8_t *o = out + ((size_t)ly * w + lx) * 4u;
                for (int k = 0; k < 3; k++) { uint64_t v = c ? (sum[sl * 3u + k] + c / 2u) / c : 0; o[k] = (uint8_t)(v > 255u ? 255u : v); }
                o[3] = 255u;
            }
        }
        free(sum); free(cnt);
    } else {
        int rad = se_box_radius((1.0 + str * 0.24) * sc);
        uint8_t *buf = (uint8_t *)malloc(area * 3u);
        if (!buf) { free(out); return NULL; }
        for (int ly = 0; ly < h; ly++) {
            const uint8_t *sr = src_pbgra + ((size_t)(y0 - oy + ly) * (size_t)sw + (size_t)(x0 - ox)) * 4u;
            for (int lx = 0; lx < w; lx++) {
                const uint8_t *p = sr + (size_t)lx * 4u; uint32_t ia = 255u - p[3];
                size_t d = ((size_t)ly * w + lx) * 3u;
                buf[d] = (uint8_t)(p[0] + ia > 255u ? 255u : p[0] + ia);
                buf[d + 1] = (uint8_t)(p[1] + ia > 255u ? 255u : p[1] + ia);
                buf[d + 2] = (uint8_t)(p[2] + ia > 255u ? 255u : p[2] + ia);
            }
        }
        if (!se_box_blur_3pass(buf, w, h, 3, rad, true, 255u)) { free(buf); free(out); return NULL; }
        for (size_t i = 0; i < area; i++) {
            out[i * 4u] = buf[i * 3u]; out[i * 4u + 1] = buf[i * 3u + 1]; out[i * 4u + 2] = buf[i * 3u + 2]; out[i * 4u + 3] = 255u;
        }
        free(buf);
    }
    *rx0 = x0; *ry0 = y0; *rw = w; *rh = h;
    return out;
}

// ---- Direct2D helpers & mark rendering (ID2D1RenderTarget slot 20 = DrawEllipse) ----
static inline void se_stroke_ellipse(HgGfx *g, float cx, float cy, float rx, float ry, float lw, HgColor c) {
    if (c.a <= 0.0f || lw <= 0.0f || rx <= 0.0f || ry <= 0.0f) return;
    HgEllipse e = { { cx, cy }, rx, ry };
    HG_CALL(g->rt, 20, void, (HgCom *, const HgEllipse *, HgCom *, float, HgCom *))(g->rt, &e, hg_col(g, c), lw, g->round_stroke);
}
static inline void se_fill_dgrad(HgGfx *g, HgRect r, float rad, HgColor c0, HgColor c1) {
    HgStop st[2] = { { 0.0f, c0 }, { 1.0f, c1 } };
    HgCom *sc = NULL, *br = NULL;
    if (SUCCEEDED(HG_CALL(g->rt, 9, HRESULT, (HgCom *, const HgStop *, UINT32, UINT32, UINT32, HgCom **))(g->rt, st, 2u, 0u, 0u, &sc))) {
        HgLGradProps lp = { { r.l, r.t }, { r.r, r.b } };
        (void)HG_CALL(g->rt, 10, HRESULT, (HgCom *, const HgLGradProps *, const void *, HgCom *, HgCom **))(g->rt, &lp, NULL, sc, &br);
        hg_rel(&sc);
    }
    HgRRect rr = hg_rr(r, rad);
    HG_CALL(g->rt, 19, void, (HgCom *, const HgRRect *, HgCom *))(g->rt, &rr, br ? br : hg_col(g, c0));
    hg_rel(&br);
}
#ifdef HEX_WIN_OVERLAY_TEST
static bool g_se_test_fail_bmp = false;
#endif
static inline HgCom *se_bmp_create(HgGfx *g, const uint8_t *px, UINT32 pw, UINT32 ph) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_se_test_fail_bmp) return NULL;
#endif
    return hg_bmp_create(g, px, pw, ph);
}
static inline bool se_draw_raw_pbgra(HgGfx *g, const uint8_t *px, UINT32 pw, UINT32 ph, HgRect dst, bool nearest) {
    if (!px || !pw || !ph || dst.r <= dst.l || dst.b <= dst.t) return false;
    HgCom *bmp = se_bmp_create(g, px, pw, ph);
    if (!bmp) return false;
    hg_bmp_draw(g, bmp, dst, 1.0f, nearest ? 0u : 1u, NULL);
    hg_rel(&bmp);
    return true;
}
static inline bool se_redact_key_eq(const SeRedactKey *a, const SeRedactKey *b) {
    return a->src_px == b->src_px && a->src_gen == b->src_gen &&
           a->ox == b->ox && a->oy == b->oy && a->sw == b->sw && a->sh == b->sh &&
           a->fl == b->fl && a->ft == b->ft && a->fr == b->fr && a->fb == b->fb &&
           a->scale_bits == b->scale_bits && a->mode == b->mode && a->strength == b->strength;
}
static inline void se_redact_cache_clear(SeRedactCache *c) {
    if (!c) return;
    for (int i = 0; i < SE_REDACT_CACHE_CAP; i++) {
        hg_rel(&c->slots[i].bmp);
        memset(&c->slots[i], 0, sizeof(c->slots[i]));
    }
    c->rt = NULL;
    c->bytes = 0;
    c->tick = 0;
}
static inline int se_redact_cache_evict_lru(SeRedactCache *c) {
    int victim = -1;
    for (int i = 0; i < SE_REDACT_CACHE_CAP; i++) {
        if (!c->slots[i].bmp) continue;
        if (victim < 0 || c->slots[i].last_use < c->slots[victim].last_use) victim = i;
    }
    if (victim >= 0) {
        c->bytes -= c->slots[victim].bytes;
        hg_rel(&c->slots[victim].bmp);
        memset(&c->slots[victim], 0, sizeof(c->slots[victim]));
    }
    return victim;
}
static inline bool se_redact_cache_put(SeRedactCache *c, const SeRedactKey *key, HgCom *bmp,
                                       int rx0, int ry0, int rw, int rh) {
    uint64_t bytes64 = (uint64_t)rw * (uint64_t)rh * 4ull;
    if (!c || !bmp || bytes64 > SE_REDACT_CACHE_MAX_BYTES) return false;
    size_t bytes = (size_t)bytes64;
    while (c->bytes > (size_t)SE_REDACT_CACHE_MAX_BYTES - bytes) {
        if (se_redact_cache_evict_lru(c) < 0) break;
    }
    int slot = -1;
    for (int i = 0; i < SE_REDACT_CACHE_CAP; i++) {
        if (!c->slots[i].bmp) {
            slot = i;
            break;
        }
    }
    if (slot < 0) slot = se_redact_cache_evict_lru(c);
    if (slot < 0) return false;
    c->slots[slot] = (SeRedactSlot){
        .key = *key, .bmp = bmp, .rx0 = rx0, .ry0 = ry0, .rw = rw, .rh = rh,
        .bytes = bytes, .last_use = ++c->tick,
    };
    c->bytes += bytes;
    return true;
}
static inline bool se_draw_redact(HgGfx *g, const uint8_t *src_px, uint64_t src_gen,
                                  int ox, int oy, int sw, int sh, HgRect br, SeStyle st,
                                  float fit, float scale, SeRedactCache *cache) {
    int fl = 0, ft = 0, fr = 0, fb = 0;
    if (!g || !g->rt || !se_redact_bounds(br, &fl, &ft, &fr, &fb)) return false;
    UINT32 interp = st.redaction == SE_REDACT_PIXELATE ? 0u : 1u;
    SeRedactKey key = {
        .src_px = src_px, .src_gen = src_gen,
        .ox = ox, .oy = oy, .sw = sw, .sh = sh,
        .fl = fl, .ft = ft, .fr = fr, .fb = fb,
        .scale_bits = 0u, .mode = st.redaction,
        .strength = (uint8_t)(st.strength > 100 ? 100 : (st.strength < 1 ? 1 : st.strength)),
    };
    if (cache) {
        if (cache->rt != g->rt) {
            se_redact_cache_clear(cache);
            cache->rt = g->rt;
        }
        float sc = scale > 0.0f ? scale : 1.0f;
        memcpy(&key.scale_bits, &sc, sizeof(key.scale_bits));
        for (int i = 0; i < SE_REDACT_CACHE_CAP; i++) {
            SeRedactSlot *sl = &cache->slots[i];
            if (sl->bmp && se_redact_key_eq(&sl->key, &key)) {
                HgRect dst = hg_rc((float)sl->rx0 * fit, (float)sl->ry0 * fit, (float)sl->rw * fit, (float)sl->rh * fit);
                if (dst.r <= dst.l || dst.b <= dst.t) return false;
                sl->last_use = ++cache->tick;
                cache->hits++;
                hg_bmp_draw(g, sl->bmp, dst, 1.0f, interp, NULL);
                return true;
            }
        }
    }
    int rx0 = 0, ry0 = 0, rw = 0, rh = 0;
    uint8_t *patch = se_make_redact_patch(src_px, ox, oy, sw, sh, br, st, scale, &rx0, &ry0, &rw, &rh);
    if (!patch) return false;
    HgRect dst = hg_rc((float)rx0 * fit, (float)ry0 * fit, (float)rw * fit, (float)rh * fit);
    if (!cache) {
        bool ok = se_draw_raw_pbgra(g, patch, (UINT32)rw, (UINT32)rh, dst, interp == 0u);
        free(patch);
        return ok;
    }
    HgCom *bmp = (dst.r > dst.l && dst.b > dst.t) ? se_bmp_create(g, patch, (UINT32)rw, (UINT32)rh) : NULL;
    free(patch);
    if (!bmp) return false;
    cache->builds++;
    hg_bmp_draw(g, bmp, dst, 1.0f, interp, NULL);
    if (!se_redact_cache_put(cache, &key, bmp, rx0, ry0, rw, rh)) hg_rel(&bmp);
    return true;
}
static inline void se_draw_backdrop(HgGfx *g, HgRect outer, HgRect inner, float outer_r, float inner_r, float sc, int preset) {
    int p = (preset >= 0 && preset < 4) ? preset : 0;
    se_fill_dgrad(g, outer, outer_r, hg_rgba(SE_FRAME_GRADS[p][0], 1.0f), hg_rgba(SE_FRAME_GRADS[p][1], 1.0f));
    hg_draw_shadow_rrect(g, inner, inner_r, 24.0f * sc, 10.0f * sc, p == 3 ? 0.28f : 0.48f);
    hg_draw_shadow_rrect(g, inner, inner_r, 4.5f * sc, 2.0f * sc, p == 3 ? 0.16f : 0.28f);
}
static inline void se_draw_text_label(HgGfx *g, HgPt orig, const wchar_t *txt, SeStyle st, float sf) {
    if (!txt || !txt[0]) return;
    float fsz = (float)st.size * sf;
    HgCom *tl = se_make_text_layout(g, txt, fsz, st.text);
    if (!tl) return;
    HgTextMetrics m = { 0 };
    (void)HG_CALL(tl, 60, HRESULT, (HgCom *, HgTextMetrics *))(tl, &m);
    uint32_t fg = st.color, ci = se_contrast_ink(st.color);
    if (se_text_backed(st.text)) {
        bool pill = (st.text == SE_TS_PILL);
        float px = fsz * (pill ? 0.56f : 0.32f), py = fsz * 0.14f;
        float th = fmaxf(m.h, fsz * 1.1f), rad = pill ? (th + 2.0f * py) * 0.5f : fsz * 0.24f;
        HgRect bg = { orig.x - px, orig.y - py, orig.x + m.wws + px, orig.y + th + py };
        hg_draw_shadow_rrect(g, bg, rad, 4.0f * sf, 1.5f * sf, 0.22f);
        hg_fill_rrect(g, bg, rad, hg_rgba(st.color, 0.96f));
        fg = ci;
    } else if (st.text == SE_TS_OUTLINED) {
        float d = fmaxf(fsz * 0.065f, 1.0f);
        HgCom *ob = hg_col(g, hg_rgba(ci, 0.92f));
        for (int i = 0; i < 8; i++) {
            float a = (float)i * (float)(HG_PI * 0.25);
            HG_CALL(g->rt, 28, void, (HgCom *, HgPt, HgCom *, HgCom *, UINT32))(
                g->rt, (HgPt){ orig.x + cosf(a) * d, orig.y + sinf(a) * d }, tl, ob, 0u);
        }
    }
    HG_CALL(g->rt, 28, void, (HgCom *, HgPt, HgCom *, HgCom *, UINT32))(g->rt, orig, tl, hg_col(g, hg_rgba(fg, 1.0f)), 0u);
    hg_rel(&tl);
}
static inline void se_draw_mark_cached(HgGfx *g, const SeMark *m, const uint8_t *src_px, uint64_t src_gen,
                                       int ox, int oy, int sw, int sh, float fit, float scale, SeRedactCache *cache) {
    if (!m || m->pt_n <= 0) return;
    SeStyle st = m->style;
    float sf = scale * fit, lw = fmaxf((float)(st.size ? st.size : 4) * sf, 1.0f);
    HgColor col = hg_rgba(st.color, 1.0f);
    if (m->tool == SE_TOOL_TEXT) {
        se_draw_text_label(g, (HgPt){ m->pts[0].x * fit, m->pts[0].y * fit }, m->text, st, sf);
        return;
    }
    if (m->tool == SE_TOOL_STEP) {
        float cx = m->pts[0].x * fit, cy = m->pts[0].y * fit, r = se_step_radius(st, sf);
        uint32_t ci = se_contrast_ink(st.color);
        hg_draw_shadow_rrect(g, hg_rc(cx - r, cy - r, r * 2.0f, r * 2.0f), r, 4.5f * sf, 1.5f * sf, 0.34f);
        hg_fill_ellipse(g, cx, cy, r, r, col);
        se_stroke_ellipse(g, cx, cy, r - 0.9f * sf, r - 0.9f * sf, fmaxf(1.6f * sf, 1.0f),
                          st.color == 0xffffffu ? hg_rgba(0x171717u, 0.85f) : hg_rgba(0xffffffu, 0.95f));
        wchar_t nb[16]; _snwprintf(nb, 16, L"%d", m->step_num > 0 ? m->step_num : 1); nb[15] = 0;
        hg_draw_text(g, nb, hg_rc(cx - r, cy - r, r * 2.0f, r * 2.0f), r * (m->step_num >= 10 ? 0.88f : 1.05f),
                     700u, hg_rgba(ci, 1.0f), HG_AL_CENTER, HG_VA_CENTER, HG_TF_TABULAR, 0.0f);
        return;
    }
    if (m->tool == SE_TOOL_PEN) {
        if (m->pt_n == 1) { hg_fill_ellipse(g, m->pts[0].x * fit, m->pts[0].y * fit, lw * 0.5f, lw * 0.5f, col); return; }
        HgPt *vp = (HgPt *)malloc((size_t)m->pt_n * sizeof(HgPt));
        if (!vp) return;
        for (int i = 0; i < m->pt_n; i++) vp[i] = (HgPt){ m->pts[i].x * fit, m->pts[i].y * fit };
        hg_draw_path(g, vp, m->pt_n, false, lw, col);
        free(vp);
        return;
    }
    HgPt a = m->pts[0], b = m->pts[m->pt_n - 1];
    HgPt pa = { a.x * fit, a.y * fit }, pb = { b.x * fit, b.y * fit };
    HgRect br = { fminf(a.x, b.x), fminf(a.y, b.y), fmaxf(a.x, b.x), fmaxf(a.y, b.y) };
    HgRect vr = { br.l * fit, br.t * fit, br.r * fit, br.b * fit };
    if (m->tool == SE_TOOL_LINE || m->tool == SE_TOOL_ARROW) {
        hg_draw_line(g, pa, pb, lw, col, true);
        if (m->tool == SE_TOOL_ARROW) {
            float dx = pb.x - pa.x, dy = pb.y - pa.y, len = hypotf(dx, dy);
            if (len > 0.5f) {
                float head = fminf(len * 0.6f, (9.0f + (float)st.size * 2.5f) * sf), ux = dx / len, uy = dy / len;
                float ca = cosf(0.52f), sa = sinf(0.52f);
                HgPt w[3] = {
                    { pb.x + (-ux * ca - uy * sa) * head, pb.y + (ux * sa - uy * ca) * head },
                    pb,
                    { pb.x + (-ux * ca + uy * sa) * head, pb.y + (-ux * sa - uy * ca) * head },
                };
                hg_draw_path(g, w, 3, false, lw, col);
            }
        }
    } else if (m->tool == SE_TOOL_RECT) {
        float rad = st.rounded ? fminf(14.0f * sf, fminf(hg_rw(vr), hg_rh(vr)) * 0.25f) : 0.0f;
        if (st.filled) hg_fill_rrect(g, vr, rad, col);
        else hg_stroke_rrect(g, vr, rad, lw, col);
    } else if (m->tool == SE_TOOL_ELLIPSE) {
        float rx = hg_rw(vr) * 0.5f, ry = hg_rh(vr) * 0.5f, cx = vr.l + rx, cy = vr.t + ry;
        if (st.filled) hg_fill_ellipse(g, cx, cy, rx, ry, col);
        else se_stroke_ellipse(g, cx, cy, rx, ry, lw, col);
    } else if (m->tool == SE_TOOL_HIGHLIGHT) {
        float op = (float)(st.opacity > 100 ? 100 : st.opacity) / 100.0f;
        if (op > 0.0f && hg_rw(vr) > 0.2f && hg_rh(vr) > 0.2f)
            hg_fill_rrect(g, vr, 2.5f * sf, hg_rgba(st.color, op));
    } else if (m->tool == SE_TOOL_REDACT && hg_rw(br) > 0.0f && hg_rh(br) > 0.0f) {
        HgRect fr = { floorf(br.l) * fit, floorf(br.t) * fit, ceilf(br.r) * fit, ceilf(br.b) * fit };
        if (st.redaction == SE_REDACT_BLACK) { hg_fill_rect(g, fr, hg_rgba(0x000000u, 1.0f)); return; }
        if (!se_draw_redact(g, src_px, src_gen, ox, oy, sw, sh, br, st, fit, scale, cache)) {
            hg_fill_rect(g, fr, hg_rgba(0x000000u, 1.0f)); // fail closed
        }
    }
}
static inline void se_draw_mark(HgGfx *g, const SeMark *m, const uint8_t *src_px, int ox, int oy, int sw, int sh, float fit, float scale) {
    se_draw_mark_cached(g, m, src_px, 0u, ox, oy, sw, sh, fit, scale, NULL);
}
static inline void se_draw_handle(HgGfx *g, float x, float y, float sz) {
    float r = sz * 0.5f;
    hg_fill_ellipse(g, x, y + 0.8f, r + 1.0f, r + 1.0f, hg_gray(0, 0.35f));
    hg_fill_ellipse(g, x, y, r, r, hg_rgba(0xFFFFFFu, 1.0f));
    se_stroke_ellipse(g, x, y, r - 0.6f, r - 0.6f, 1.5f, hg_rgba(HG_BLUE, 1.0f));
}
static inline void se_draw_selection(HgGfx *g, const SeState *st, float fit, float scale) {
    if (st->is_typing || st->sel < 0 || st->sel >= st->mark_n) return;
    const SeMark *m = &st->marks[st->sel];
    HgRect br = se_mark_bounds(g, m, scale), vr = { br.l * fit, br.t * fit, br.r * fit, br.b * fit };
    HgColor line = hg_rgba(HG_BLUE, 0.95f);
    if (m->tool == SE_TOOL_RECT || m->tool == SE_TOOL_ELLIPSE || m->tool == SE_TOOL_REDACT || m->tool == SE_TOOL_HIGHLIGHT) {
        hg_stroke_rrect(g, hg_inset(vr, -1.5f, -1.5f), 2.0f, 1.25f, line);
        HgPt cs[4] = { { vr.l, vr.t }, { vr.r, vr.t }, { vr.r, vr.b }, { vr.l, vr.b } };
        for (int i = 0; i < 4; i++) se_draw_handle(g, cs[i].x, cs[i].y, SE_HANDLE_SZ);
    } else if (m->tool == SE_TOOL_LINE || m->tool == SE_TOOL_ARROW) {
        se_draw_handle(g, m->pts[0].x * fit, m->pts[0].y * fit, SE_HANDLE_SZ);
        se_draw_handle(g, m->pts[m->pt_n - 1].x * fit, m->pts[m->pt_n - 1].y * fit, SE_HANDLE_SZ);
    } else {
        hg_stroke_rrect(g, hg_inset(vr, -5.0f, -5.0f), 6.0f, 1.5f, line);
    }
}
static inline void se_draw_crop_overlay(HgGfx *g, const SeState *st, const SeLayout *l) {
    if (st->tool != SE_TOOL_CROP || !st->img.px) return;
    HgRect fr = st->has_crop ? st->crop : hg_rc(0, 0, (float)st->img.w, (float)st->img.h);
    HgRect ir = l->image;
    HgRect cr = hg_rc(ir.l + fr.l * l->fit, ir.t + fr.t * l->fit, hg_rw(fr) * l->fit, hg_rh(fr) * l->fit);
    HgColor dim = hg_gray(0, 0.56f);
    hg_push_clip(g, ir);
    hg_fill_rect(g, (HgRect){ ir.l, ir.t, ir.r, cr.t }, dim);
    hg_fill_rect(g, (HgRect){ ir.l, cr.b, ir.r, ir.b }, dim);
    hg_fill_rect(g, (HgRect){ ir.l, cr.t, cr.l, cr.b }, dim);
    hg_fill_rect(g, (HgRect){ cr.r, cr.t, ir.r, cr.b }, dim);
    hg_pop_clip(g);
    float w = hg_rw(cr), h = hg_rh(cr);
    for (int i = 1; i < 3; i++) {
        float gx = roundf(cr.l + w * i / 3.0f), gy = roundf(cr.t + h * i / 3.0f);
        hg_fill_rect(g, hg_rc(gx + 1.0f, cr.t, 1.0f, h), hg_gray(0, 0.18f));
        hg_fill_rect(g, hg_rc(gx, cr.t, 1.0f, h), hg_rgba(0xFFFFFFu, 0.45f));
        hg_fill_rect(g, hg_rc(cr.l, gy + 1.0f, w, 1.0f), hg_gray(0, 0.18f));
        hg_fill_rect(g, hg_rc(cr.l, gy, w, 1.0f), hg_rgba(0xFFFFFFu, 0.45f));
    }
    hg_stroke_rrect(g, hg_inset(cr, -1.5f, -1.5f), 0.0f, 2.0f, hg_gray(0, 0.48f));
    hg_stroke_rrect(g, hg_inset(cr, -0.5f, -0.5f), 0.0f, 1.2f, hg_rgba(0xFFFFFFu, 0.96f));
    float t = 3.0f, arm = fminf(18.0f, fminf(w, h) * 0.3f), bar = fminf(22.0f, fminf(w, h) * 0.3f);
    HgRect grips[12] = {
        hg_rc(cr.l - t, cr.t - t, arm + t, t), hg_rc(cr.l - t, cr.t - t, t, arm + t),
        hg_rc(cr.r - arm, cr.t - t, arm + t, t), hg_rc(cr.r, cr.t - t, t, arm + t),
        hg_rc(cr.l - t, cr.b, arm + t, t), hg_rc(cr.l - t, cr.b - arm, t, arm + t),
        hg_rc(cr.r - arm, cr.b, arm + t, t), hg_rc(cr.r, cr.b - arm, t, arm + t),
        hg_rc(cr.l + (w - bar) * 0.5f, cr.t - t, bar, t), hg_rc(cr.l + (w - bar) * 0.5f, cr.b, bar, t),
        hg_rc(cr.l - t, cr.t + (h - bar) * 0.5f, t, bar), hg_rc(cr.r, cr.t + (h - bar) * 0.5f, t, bar),
    };
    for (int i = 0; i < 12; i++) hg_fill_rect(g, hg_inset(grips[i], -1.0f, -1.0f), hg_gray(0, 0.42f));
    for (int i = 0; i < 12; i++) hg_fill_rect(g, grips[i], hg_rgba(0xFFFFFFu, 1.0f));
}

static inline void se_crop_rect_px(const SeState *st, uint32_t *ox, uint32_t *oy, uint32_t *ow, uint32_t *oh) {
    uint32_t bw = st->img.w, bh = st->img.h;
    if (!st->has_crop || hg_rw(st->crop) < 1.0f || hg_rh(st->crop) < 1.0f) { *ox = 0; *oy = 0; *ow = bw; *oh = bh; return; }
    int x0 = (int)floorf(hg_clampf(st->crop.l, 0.0f, (float)(bw - 1u)));
    int y0 = (int)floorf(hg_clampf(st->crop.t, 0.0f, (float)(bh - 1u)));
    int x1 = (int)lroundf(hg_clampf(st->crop.r, (float)(x0 + 1), (float)bw));
    int y1 = (int)lroundf(hg_clampf(st->crop.b, (float)(y0 + 1), (float)bh));
    *ox = (uint32_t)x0; *oy = (uint32_t)y0; *ow = (uint32_t)(x1 - x0); *oh = (uint32_t)(y1 - y0);
}
#endif // HEX_SHOT_EDITOR_RENDER_WIN_H
