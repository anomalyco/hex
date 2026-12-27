// Windows 11 screen picker drawing, toolbar layout, reticle, pixel loupe, and resize-handle math.
// Mirrors mac/screen_picker_{reticle,toolbar}.h; included solely by screen_picker_win.c.
#ifndef HEX_SCREEN_PICKER_DRAW_WIN_H
#define HEX_SCREEN_PICKER_DRAW_WIN_H
#include "glass_win.h"
#include "screen_picker_geom.h"
#include <stdio.h>

enum { SP_MAX_MONS = 8, SP_MAX_WINS = 128, SP_WIN_BUF = 65536u, SP_MAX_BTNS = 10 };
enum { SP_M_AREA = 0, SP_M_WIN = 1, SP_M_SCR = 2, SP_M_REC = 3, SP_M_TEXT = 4 };
enum { SP_H_NONE = 0, SP_H_NW, SP_H_N, SP_H_NE, SP_H_E, SP_H_SE, SP_H_S, SP_H_SW, SP_H_W, SP_H_MOVE };
enum { SP_B_NONE = 0, SP_B_M0 = 1, SP_B_M1, SP_B_M2, SP_B_M3, SP_B_M4, SP_B_MIC, SP_B_SYS, SP_B_GO, SP_B_CANCEL, SP_B_CONFIRM };
enum { SP_WM_OPEN = WM_APP + 140, SP_WM_CLOSE, SP_WM_KEY, SP_WM_LOUPE };
enum { SP_TMR_ANIM = 1 };

static const float SP_LOUPE = 104.0f, SP_LOUPE_PX = 4.0f, SP_BADGE_M = 8.0f, SP_BADGE_H = 26.0f;
static const float SP_READ_H = 22.0f, SP_READ_GAP = 14.0f, SP_BAR_TOP = 36.0f, SP_VEIL = 0.36f;
static const float SP_ICON_X = 16.0f, SP_TEXT_X = 31.0f, SP_TRAIL = 14.0f;

typedef struct { uint64_t wid; RECT rc; wchar_t label[64]; } SpWin;
typedef struct { int id; HgRect r; } SpBtn;
typedef struct {
    uint64_t did;
    RECT rc; // virtual-screen physical pixels (may be negative on secondary monitors)
    float dpi;
    wchar_t label[32];
    HWND hwnd;
    HgSurface surf;
    uint8_t *frozen_px;
    uint32_t fw, fh;
    HgCom *frozen_bmp, *frozen_rt;
    bool tracking, has_cur, over_bar, dragging, has_sel, sel_staged;
    int drag_h, hov_h;
    HgPt cur, drag0;
    HgRect sel, sel0, confirm_r;
} SpMon;

typedef struct {
    uint64_t mode, open_seq;
    bool rec_mic, rec_sys, freeze_req, completed, dark, has_hov, show_loupe;
    uint64_t hov_target;
    RECT hov_rc;
    wchar_t hov_title[96];
    SpMon mons[SP_MAX_MONS];
    int mon_n, host_idx;
    SpWin wins[SP_MAX_WINS];
    int win_n;
    HgRect bar_r;
    SpBtn btns[SP_MAX_BTNS];
    int btn_n, hov_btn, prs_btn;
    float seam_x[2];
    bool seam_on[2];
    HgTrack bar_w, pill_x, pill_w;
    double last_anim;
    bool bar_init;
} SpState;

static bool sp_is_area(uint64_t m) { return m == SP_M_AREA || m == SP_M_REC || m == SP_M_TEXT; }
static bool sp_show_frozen(uint64_t m) { return m == SP_M_AREA || m == SP_M_SCR || m == SP_M_TEXT; }
// Show the 104 DIP pixel loupe only while Control is held so it never crowds the crosshair
// and does not collide with Alt (dictation), Shift (stage), or Space (mode toggle).
static inline bool sp_loupe_from_mk(WPARAM mk) { return (mk & MK_CONTROL) != 0; }
static inline const SpMon *sp_loupe_mon(uint64_t mode, float sw, bool frozen, const SpMon *m, bool show_loupe) {
    return (show_loupe && mode == SP_M_AREA && frozen && sw > SP_LOUPE * 4.0f) ? m : NULL;
}
static float sp_sc(const SpMon *m) { return fmaxf(0.5f, m->dpi / 96.0f); }
static void sp_dip_sz(const SpMon *m, float *bw, float *bh) {
    float s = sp_sc(m);
    *bw = (float)(m->rc.right - m->rc.left) / s;
    *bh = (float)(m->rc.bottom - m->rc.top) / s;
}
static float sp_snap(float v, float s) { return roundf(v * s) / s; }

static void sp_sel_to_px(const SpMon *m, HgRect sel, double out[4]) {
    float s = sp_sc(m);
    long long pw = (long long)m->rc.right - m->rc.left, ph = (long long)m->rc.bottom - m->rc.top;
    long long x0 = llround(hex_pg_clamp((double)sel.l * s, 0.0, (double)pw));
    long long y0 = llround(hex_pg_clamp((double)sel.t * s, 0.0, (double)ph));
    long long x1 = llround(hex_pg_clamp((double)sel.r * s, 0.0, (double)pw));
    long long y1 = llround(hex_pg_clamp((double)sel.b * s, 0.0, (double)ph));
    if (pw > 0 && x1 <= x0) { if (x0 >= pw) x0 = pw - 1; x1 = x0 + 1; }
    if (ph > 0 && y1 <= y0) { if (y0 >= ph) y0 = ph - 1; y1 = y0 + 1; }
    out[0] = (double)(m->rc.left + x0); out[1] = (double)(m->rc.top + y0);
    out[2] = (double)(x1 - x0);         out[3] = (double)(y1 - y0);
}

// ---- 8 resize handles + interior move ----
static void sp_handle_pts(HgRect r, HgPt p[8]) {
    float mx = (r.l + r.r) * 0.5f, my = (r.t + r.b) * 0.5f;
    p[0] = (HgPt){ r.l, r.t }; p[1] = (HgPt){ mx, r.t };  p[2] = (HgPt){ r.r, r.t }; p[3] = (HgPt){ r.r, my };
    p[4] = (HgPt){ r.r, r.b }; p[5] = (HgPt){ mx, r.b };  p[6] = (HgPt){ r.l, r.b }; p[7] = (HgPt){ r.l, my };
}

static int sp_hit_handle(HgRect r, float x, float y) {
    HgPt p[8]; sp_handle_pts(r, p);
    for (int i = 0; i < 8; i++) {
        if (fabsf(x - p[i].x) <= 9.0f && fabsf(y - p[i].y) <= 9.0f) return i + 1;
    }
    return hg_pt_in(r, x, y) ? SP_H_MOVE : SP_H_NONE;
}

static HgRect sp_apply_handle(HgRect o, int h, float dx, float dy, float bw, float bh, bool is_rec) {
    float ms = fminf(is_rec ? (float)HEX_PICKER_MIN_RECORD_SIDE : 4.0f, fminf(bw, bh));
    if (h == SP_H_MOVE) {
        float w = hg_rw(o), ht = hg_rh(o);
        float nl = hg_clampf(o.l + dx, 0.0f, fmaxf(0.0f, bw - w));
        float nt = hg_clampf(o.t + dy, 0.0f, fmaxf(0.0f, bh - ht));
        return hg_rc(nl, nt, w, ht);
    }
    HgRect r = o;
    if (h == SP_H_NW || h == SP_H_W || h == SP_H_SW) r.l = hg_clampf(o.l + dx, 0.0f, o.r - ms);
    if (h == SP_H_NE || h == SP_H_E || h == SP_H_SE) r.r = hg_clampf(o.r + dx, o.l + ms, bw);
    if (h == SP_H_NW || h == SP_H_N || h == SP_H_NE) r.t = hg_clampf(o.t + dy, 0.0f, o.b - ms);
    if (h == SP_H_SW || h == SP_H_S || h == SP_H_SE) r.b = hg_clampf(o.b + dy, o.t + ms, bh);
    return r;
}

// ---- Toolbar layout & drawing ----
static float sp_btn_fit(HgGfx *g, const wchar_t *lbl) {
    float tw = 0, th = 0;
    hg_measure_text(g, lbl, 12.5f, 600u, 200.0f, 0, 0, &tw, &th);
    return ceilf(SP_TEXT_X + tw + SP_TRAIL);
}

static void sp_layout_bar(SpState *st, HgGfx *g, float sw, float sh, bool snap) {
    static const wchar_t *const k_lbl[5] = { L"Area", L"Window", L"Screen", L"Record", L"Text" };
    float mw[5], x = HG_INSET;
    for (int i = 0; i < 5; i++) { mw[i] = sp_btn_fit(g, k_lbl[i]); x += mw[i] + 2.0f; }
    float modes_end = x - 2.0f;
    float still_w = modes_end + 13.0f + HG_BTN + HG_INSET;
    bool rec = (st->mode == SP_M_REC);
    float ew[3] = { sp_btn_fit(g, L"Mic"), sp_btn_fit(g, L"Audio"), sp_btn_fit(g, L"Full Screen") };
    float rec_end = modes_end + 13.0f + ew[0] + 2.0f + ew[1] + 2.0f + ew[2];
    float want_w = (rec ? rec_end : modes_end) + 13.0f + HG_BTN + HG_INSET;
    float px = HG_INSET;
    for (uint64_t i = 0; i < st->mode && i < 5; i++) px += mw[i] + 2.0f;
    float pw = mw[st->mode < 5 ? st->mode : 0];
    if (!st->bar_init || snap || hg_reduce_motion()) {
        st->bar_w = hg_at(want_w); st->pill_x = hg_at(px); st->pill_w = hg_at(pw); st->bar_init = true;
    } else {
        st->bar_w.to = want_w; st->pill_x.to = px; st->pill_w.to = pw;
    }
    float cw = (float)st->bar_w.x;
    float bx = floorf((sw - (rec ? want_w : still_w)) * 0.5f);
    bx = hg_clampf(bx, 8.0f, fmaxf(8.0f, sw - cw - 8.0f));
    float by = fminf(SP_BAR_TOP, fmaxf(12.0f, sh * 0.06f));
    st->bar_r = hg_rc(bx, by, cw, HG_PILL_H);
    st->btn_n = 0;
    float cx = bx + HG_INSET, cy = by + HG_INSET;
    for (int i = 0; i < 5; i++) { st->btns[st->btn_n++] = (SpBtn){ SP_B_M0 + i, hg_rc(cx, cy, mw[i], HG_BTN) }; cx += mw[i] + 2.0f; }
    st->seam_on[0] = rec; st->seam_x[0] = bx + modes_end + 6.5f;
    if (rec) {
        float ex = bx + modes_end + 13.0f;
        int ids[3] = { SP_B_MIC, SP_B_SYS, SP_B_GO };
        for (int i = 0; i < 3; i++) { st->btns[st->btn_n++] = (SpBtn){ ids[i], hg_rc(ex, cy, ew[i], HG_BTN) }; ex += ew[i] + 2.0f; }
    }
    float ccx = st->bar_r.r - HG_INSET - HG_BTN;
    st->seam_on[1] = true; st->seam_x[1] = ccx - 6.5f;
    st->btns[st->btn_n++] = (SpBtn){ SP_B_CANCEL, hg_rc(ccx, cy, HG_BTN, HG_BTN) };
}

static void sp_draw_bar(SpState *st, HgGfx *g, float hair) {
    static const wchar_t *const k_lbl[5] = { L"Area", L"Window", L"Screen", L"Record", L"Text" };
    static const wchar_t k_ico[5] = { 0xEF20, 0xE737, 0xE7F4, 0xE7C8, 0xE8D2 };
    HgRect br = st->bar_r;
    hg_draw_glass_pill(g, br, HG_PILL_R, true, true, 0.45f);
    bool clip = hg_push_rrect_layer(g, br, HG_PILL_R, 1.0f);
    // Sliding active-mode pill
    HgRect ap = hg_rc(br.l + (float)st->pill_x.x, br.t + HG_INSET, (float)st->pill_w.x, HG_BTN);
    hg_fill_rrect(g, ap, HG_BTN * 0.5f, hg_gray(255, HG_ON));
    hg_stroke_rrect(g, hg_inset(ap, hair * 0.5f, hair * 0.5f), HG_BTN * 0.5f, hair, hg_gray(255, 0.14f));
    for (int i = 0; i < 2; i++) if (st->seam_on[i])
        hg_fill_rect(g, hg_rc(st->seam_x[i], br.t + (HG_PILL_H - 18.0f) * 0.5f, fmaxf(0.5f, hair), 18.0f), hg_gray(255, 0.22f));
    for (int i = 0; i < st->btn_n; i++) {
        int id = st->btns[i].id; HgRect r = st->btns[i].r;
        bool hov = (st->hov_btn == id), prs = (st->prs_btn == id);
        if (id == SP_B_CANCEL) {
            if (hov || prs) hg_fill_rrect(g, r, HG_BTN * 0.5f, hg_gray(255, prs ? HG_PRESS : HG_HOVER));
            hg_draw_icon(g, 0xE711, r, 11.0f, hg_gray(255, (hov || prs) ? 0.98f : HG_INK_2));
            continue;
        }
        const wchar_t *lbl = L""; wchar_t ico = 0; bool on = false, quiet = false, stop = false;
        if (id >= SP_B_M0 && id <= SP_B_M4) {
            int mi = id - SP_B_M0; lbl = k_lbl[mi]; ico = k_ico[mi]; on = (st->mode == (uint64_t)mi);
        } else if (id == SP_B_MIC) {
            lbl = L"Mic"; on = st->rec_mic; ico = on ? 0xE720 : 0xEC54; quiet = !on;
        } else if (id == SP_B_SYS) {
            lbl = L"Audio"; on = st->rec_sys; ico = on ? 0xE767 : 0xE74F; quiet = !on;
        } else if (id == SP_B_GO) {
            lbl = L"Full Screen"; stop = true;
        }
        if (stop) {
            HgColor bg = hg_mix_col(HG_RED, 1.0f, prs ? 0xC4261Eu : 0xFF6A60u, 1.0f, prs ? 0.9f : (hov ? 0.45f : 0.0f));
            hg_fill_rrect(g, r, HG_BTN * 0.5f, bg);
            float ix = r.l + SP_ICON_X, iy = (r.t + r.b) * 0.5f;
            hg_stroke_rrect(g, hg_rc(ix - 6.0f, iy - 6.0f, 12.0f, 12.0f), 6.0f, 1.3f, hg_gray(255, 0.96f));
            hg_fill_ellipse(g, ix, iy, 3.2f, 3.2f, hg_gray(255, 1.0f));
        } else {
            bool is_mode_on = (id >= SP_B_M0 && id <= SP_B_M4 && on);
            if (!is_mode_on && (hov || prs || (on && (id == SP_B_MIC || id == SP_B_SYS)))) {
                float a = prs ? HG_PRESS : (hov ? (on ? 0.16f : HG_HOVER) : 0.11f);
                hg_fill_rrect(g, r, HG_BTN * 0.5f, hg_gray(255, a));
            }
            float ia = (on || hov || prs) ? 0.98f : (quiet ? 0.55f : 0.86f);
            HgRect ib = hg_rc(r.l + SP_ICON_X - 8.0f, r.t, 16.0f, HG_BTN);
            if (id == SP_B_M3) {
                float ix = r.l + SP_ICON_X, iy = (r.t + r.b) * 0.5f;
                hg_stroke_rrect(g, hg_rc(ix - 5.8f, iy - 5.8f, 11.6f, 11.6f), 5.8f, 1.25f, hg_gray(255, ia));
                hg_fill_ellipse(g, ix, iy, 2.8f, 2.8f, on ? hg_rgba(HG_RED, 1.0f) : hg_gray(255, ia));
            } else {
                hg_draw_icon(g, ico, ib, 13.0f, hg_gray(255, ia));
            }
        }
        float ta = stop ? 1.0f : ((on || hov || prs) ? 0.98f : (quiet ? 0.58f : 0.86f));
        hg_draw_text(g, lbl, hg_rc(r.l + SP_TEXT_X, r.t, r.r - (r.l + SP_TEXT_X), HG_BTN),
                     12.5f, (on || stop) ? 600u : 500u, hg_gray(255, ta), HG_AL_LEFT, HG_VA_CENTER, 0, 0);
    }
    if (clip) hg_pop_layer(g);
    hg_draw_glass_rim(g, br, HG_PILL_R, true, hair);
}

// ---- Reticle, pixel loupe, badge & selection chrome ----
static HgRect sp_place_badge(HgRect tgt, float bw, float bh, float sw, float sh, bool use_ptr, HgPt ptr, float gap) {
    float bx, by;
    if (use_ptr) {
        float px = hg_clampf(ptr.x, tgt.l, tgt.r), py = hg_clampf(ptr.y, tgt.t, tgt.b);
        bool rh = px >= (tgt.l + tgt.r) * 0.5f, bhf = py >= (tgt.t + tgt.b) * 0.5f;
        float fx = rh ? px + gap : px - gap - bw, sx = rh ? px - gap - bw : px + gap;
        float fy = bhf ? py + gap : py - gap - bh, sy = bhf ? py - gap - bh : py + gap;
        bx = (fx >= SP_BADGE_M && fx + bw <= sw - SP_BADGE_M) ? fx : sx;
        by = (fy >= SP_BADGE_M && fy + bh <= sh - SP_BADGE_M) ? fy : sy;
    } else {
        bx = tgt.l + (hg_rw(tgt) - bw) * 0.5f;
        by = tgt.t + (hg_rh(tgt) - bh) * 0.5f;
    }
    bx = floorf(hg_clampf(bx, SP_BADGE_M, fmaxf(SP_BADGE_M, sw - SP_BADGE_M - bw)));
    by = floorf(hg_clampf(by, SP_BADGE_M, fmaxf(SP_BADGE_M, sh - SP_BADGE_M - bh)));
    return hg_rc(bx, by, bw, bh);
}

static void sp_draw_loupe(HgGfx *g, const SpMon *m, HgPt ptr, float sw, float sh, HgRect at, float hair) {
    enum { N = 27, HALF = 13 };
    uint8_t patch[N * N * 4];
    int cx = (int)floor(hex_pg_clamp(ptr.x * (double)m->fw / fmax(1.0, sw), 0.0, (double)(m->fw - 1u)));
    int cy = (int)floor(hex_pg_clamp(ptr.y * (double)m->fh / fmax(1.0, sh), 0.0, (double)(m->fh - 1u)));
    for (int y = 0; y < N; y++) {
        int sy = cy + y - HALF;
        for (int x = 0; x < N; x++) {
            int sx = cx + x - HALF;
            uint8_t *d = patch + (y * N + x) * 4;
            if (sx >= 0 && sy >= 0 && (uint32_t)sx < m->fw && (uint32_t)sy < m->fh)
                memcpy(d, m->frozen_px + ((size_t)sy * m->fw + (size_t)sx) * 4u, 4u);
            else { d[0] = 0x1B; d[1] = 0x17; d[2] = 0x17; d[3] = 255; }
        }
    }
    float rad = SP_LOUPE * 0.5f, mx = (at.l + at.r) * 0.5f, my = (at.t + at.b) * 0.5f;
    float span = (float)N * SP_LOUPE_PX, x0 = mx - span * 0.5f, y0 = my - span * 0.5f;
    hg_draw_shadow_rrect(g, at, rad, 14.0f, 4.0f, 0.44f);
    hg_fill_rrect(g, at, rad, hg_rgba(0x17171Bu, 1.0f));
    bool clip = hg_push_rrect_layer(g, at, rad, 1.0f);
    HgCom *bmp = hg_bmp_create(g, patch, N, N);
    if (bmp) { hg_bmp_draw(g, bmp, hg_rc(x0, y0, span, span), 1.0f, 0u, NULL); hg_rel(&bmp); }
    for (int i = 1; i < N; i++) {
        hg_fill_rect(g, hg_rc(x0 + i * SP_LOUPE_PX, at.t, hair, SP_LOUPE), hg_gray(255, 0.08f));
        hg_fill_rect(g, hg_rc(at.l, y0 + i * SP_LOUPE_PX, SP_LOUPE, hair), hg_gray(255, 0.08f));
    }
    if (clip) hg_pop_layer(g);
    HgRect dot = hg_rc(mx - SP_LOUPE_PX * 0.5f, my - SP_LOUPE_PX * 0.5f, SP_LOUPE_PX, SP_LOUPE_PX);
    hg_stroke_rrect(g, hg_inset(dot, -1.5f, -1.5f), 1.5f, 1.5f, hg_gray(0, 0.60f));
    hg_stroke_rrect(g, hg_inset(dot, -0.75f, -0.75f), 1.0f, 1.1f, hg_gray(255, 1.0f));
    hg_stroke_rrect(g, hg_inset(at, 1.0f, 1.0f), rad - 1.0f, 2.0f, hg_gray(255, 0.92f));
    hg_stroke_rrect(g, hg_inset(at, 2.2f, 2.2f), rad - 2.2f, hair, hg_gray(0, 0.34f));
}

static void sp_draw_badge(HgGfx *g, const wchar_t *name, const wchar_t *nums, HgRect tgt,
                          float sw, float sh, bool use_ptr, HgPt ptr, bool readout,
                          float hair, const SpMon *loupe_mon) {
    if (!nums || !nums[0]) return;
    bool has_n = (name && name[0]);
    float bh = readout ? SP_READ_H : SP_BADGE_H, px = readout ? 9.0f : 12.0f;
    float fsz = readout ? 11.0f : 12.0f, nw = 0, dw = 0, th = 0, gap = has_n ? 8.0f : 0.0f;
    float room = fminf(fmaxf(20.0f, sw - 2.0f * (SP_BADGE_M + px)), 460.0f);
    hg_measure_text(g, nums, fsz, 600u, room, HG_TF_TABULAR, 0, &dw, &th);
    if (has_n) { hg_measure_text(g, name, 12.0f, 600u, room, 0, 0, &nw, &th); nw = fminf(nw, fmaxf(0.0f, room - gap - dw)); }
    float bw = ceilf(nw + gap + dw) + 2.0f * px;
    float aw = loupe_mon ? fmaxf(bw, SP_LOUPE) : bw, ah = loupe_mon ? (SP_LOUPE + 8.0f + bh) : bh;
    HgRect at = sp_place_badge(tgt, aw, ah, sw, sh, use_ptr, ptr, SP_READ_GAP);
    if (loupe_mon) sp_draw_loupe(g, loupe_mon, ptr, sw, sh, hg_rc(at.l + floorf((aw - SP_LOUPE) * 0.5f), at.t, SP_LOUPE, SP_LOUPE), hair);
    HgRect pill = hg_rc(at.l + floorf((aw - bw) * 0.5f), at.b - bh, bw, bh);
    hg_draw_plate(g, pill, bh * 0.5f, hair);
    float x = pill.l + px;
    if (has_n && nw > 1.0f) {
        hg_draw_text(g, name, hg_rc(x, pill.t, nw + 1.0f, bh), 12.0f, 600u, hg_gray(255, HG_INK),
                     HG_AL_LEFT, HG_VA_CENTER, HG_TF_ELLIPSIS, 0);
        x += nw + gap;
    }
    hg_draw_text(g, nums, hg_rc(x, pill.t, dw + 2.0f, bh), fsz, has_n ? 500u : 600u,
                 hg_gray(255, has_n ? HG_INK_2 : HG_INK), HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR, 0);
}

static void sp_draw_reticle(HgGfx *g, uint64_t mode, HgPt ptr, float sw, float sh, float sc, float hair) {
    float cx = sp_snap(ptr.x, sc) + 0.5f * hair, cy = sp_snap(ptr.y, sc) + 0.5f * hair;
    float arm = (mode == SP_M_AREA) ? 10.0f : 9.0f, ha = (mode == SP_M_TEXT) ? 0.78f : 0.60f;
    hg_fill_ellipse(g, cx, cy, 3.5f + hair, 3.5f + hair, hg_gray(255, ha));
    hg_fill_ellipse(g, cx, cy, 3.5f, 3.5f, hg_gray(0, 0.30f));
    // White halo arms + crisp black crossing arms
    hg_fill_rect(g, hg_rc(cx - arm - hair, cy - 0.5f - hair, 2.0f * (arm + hair), 1.0f + 2.0f * hair), hg_gray(255, ha));
    hg_fill_rect(g, hg_rc(cx - 0.5f - hair, cy - arm - hair, 1.0f + 2.0f * hair, 2.0f * (arm + hair)), hg_gray(255, ha));
    hg_fill_rect(g, hg_rc(cx - arm, cy - 0.5f, 2.0f * arm, 1.0f), hg_gray(0, 0.96f));
    hg_fill_rect(g, hg_rc(cx - 0.5f, cy - arm, 1.0f, 2.0f * arm), hg_gray(0, 0.96f));
    if (mode == SP_M_REC) {
        bool fx = (ptr.x + 10.5f > sw), fy = (ptr.y + 10.5f > sh);
        float dx = fx ? cx - 7.0f : cx + 7.0f, dy = fy ? cy - 7.0f : cy + 7.0f;
        hg_fill_ellipse(g, dx, dy, 2.4f + hair, 2.4f + hair, hg_gray(255, 0.85f));
        hg_fill_ellipse(g, dx, dy, 2.4f, 2.4f, hg_rgba(HG_RED, 1.0f));
    } else if (mode == SP_M_TEXT) {
        bool fx = (ptr.x + 27.0f > sw - SP_BADGE_M), fy = (ptr.y + 21.0f > sh - SP_BADGE_M);
        HgRect tag = hg_rc(fx ? cx - 27.0f : cx + 5.0f, fy ? cy - 21.0f : cy + 5.0f, 22.0f, 16.0f);
        hg_draw_plate(g, tag, 5.0f, hair);
        hg_draw_text(g, L"Aa", tag, 9.5f, 600u, hg_gray(255, HG_INK), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
    }
}

static void sp_draw_mon(SpState *st, SpMon *m, HgGfx *g, bool is_host) {
    float sc = sp_sc(m), hair = 1.0f / sc, sw = 0, sh = 0;
    sp_dip_sz(m, &sw, &sh);
    HgRect b = hg_rc(0, 0, sw, sh);
    bool frozen = sp_show_frozen(st->mode) && m->frozen_px && m->fw && m->fh;
    if (frozen) {
        if (!m->frozen_bmp || m->frozen_rt != g->rt) {
            hg_rel(&m->frozen_bmp);
            m->frozen_bmp = hg_bmp_create(g, m->frozen_px, m->fw, m->fh);
            m->frozen_rt = m->frozen_bmp ? g->rt : NULL;
        }
        if (m->frozen_bmp) hg_bmp_draw(g, m->frozen_bmp, b, 1.0f, 0u, NULL);
    } else {
        // Keep alpha >= 1/255 everywhere so UpdateLayeredWindow never passes clicks through the cutout.
        hg_fill_rect(g, b, hg_gray(0, 0.008f));
    }

    bool has_cut = false, is_area = sp_is_area(st->mode);
    HgRect cut = hg_rc(0, 0, 0, 0), stroke = cut;
    wchar_t bname[64] = L"", bnums[40] = L"";
    if (is_area && m->has_sel && hg_rw(m->sel) > 0.5f && hg_rh(m->sel) > 0.5f) {
        cut = stroke = m->sel; has_cut = true;
        double r4[4]; sp_sel_to_px(m, m->sel, r4);
        _snwprintf(bnums, 40, L"%.0f \u00D7 %.0f", r4[2], r4[3]); bnums[39] = 0;
    } else if (st->mode == SP_M_WIN && st->has_hov) {
        HgRect loc = { (float)(st->hov_rc.left - m->rc.left) / sc, (float)(st->hov_rc.top - m->rc.top) / sc,
                       (float)(st->hov_rc.right - m->rc.left) / sc, (float)(st->hov_rc.bottom - m->rc.top) / sc };
        HgRect vis = { fmaxf(0, loc.l), fmaxf(0, loc.t), fminf(sw, loc.r), fminf(sh, loc.b) };
        if (hg_rw(vis) > 0.5f && hg_rh(vis) > 0.5f) {
            cut = vis; stroke = loc; has_cut = true;
            wcsncpy(bname, st->hov_title, 63);
            _snwprintf(bnums, 40, L"%ld \u00D7 %ld", (long)(st->hov_rc.right - st->hov_rc.left), (long)(st->hov_rc.bottom - st->hov_rc.top));
        }
    } else if (st->mode == SP_M_SCR && st->has_hov && st->hov_target == m->did) {
        cut = stroke = hg_inset(b, 2.0f, 2.0f); has_cut = true;
        wcsncpy(bname, m->label, 63);
        _snwprintf(bnums, 40, L"%ld \u00D7 %ld", (long)(m->rc.right - m->rc.left), (long)(m->rc.bottom - m->rc.top));
    }

    float rad = st->mode == SP_M_WIN ? 10.0f : (st->mode == SP_M_SCR ? 8.0f : 0.0f);
    hg_fill_veil_hole(g, b, has_cut ? cut : hg_rc(0, 0, 0, 0), rad, hg_gray(0, SP_VEIL));
    if (has_cut) {
        if (rad > 0.0f) {
            if (st->mode == SP_M_WIN) hg_fill_rrect(g, cut, rad, hg_rgba(HG_BLUE, 0.08f));
            hg_stroke_rrect(g, hg_inset(stroke, -2.0f - hair, -2.0f - hair), rad + 2.0f + hair, hair, hg_gray(0, 0.34f));
            hg_stroke_rrect(g, hg_inset(stroke, -1.5f, -1.5f), rad + 1.5f, 2.5f, hg_gray(255, 0.96f));
        } else {
            HgRect e = { sp_snap(stroke.l, sc), sp_snap(stroke.t, sc), sp_snap(stroke.r, sc), sp_snap(stroke.b, sc) };
            hg_stroke_rrect(g, hg_inset(e, -1.0f - hair, -1.0f - hair), 0, hair, hg_gray(0, 0.38f));
            hg_stroke_rrect(g, hg_inset(e, -0.5f, -0.5f), 0, 1.0f, hg_gray(255, 0.96f));
            if (m->sel_staged) {
                HgPt hp[8]; sp_handle_pts(e, hp);
                for (int i = 0; i < 8; i++) {
                    bool hot = (m->hov_h == i + 1 || m->drag_h == i + 1);
                    float s = hot ? 9.5f : 8.0f;
                    HgRect hr = hg_rc(hp[i].x - s * 0.5f, hp[i].y - s * 0.5f, s, s);
                    hg_draw_shadow_rrect(g, hr, s * 0.5f, 3.5f, 1.0f, 0.48f);
                    hg_fill_rrect(g, hr, s * 0.5f, hg_gray(255, 1.0f));
                    hg_stroke_rrect(g, hg_inset(hr, 0.25f, 0.25f), s * 0.5f, 0.75f, hg_gray(0, 0.42f));
                }
            } else {
                float arm = fminf(12.0f, fminf(hg_rw(e), hg_rh(e)) * 0.4f), w = 2.5f;
                if (arm >= 4.0f) {
                    for (int i = 0; i < 4; i++) {
                        bool rt = (i & 1) != 0, bt = (i & 2) != 0;
                        hg_fill_rect(g, hg_rc(rt ? e.r - arm : e.l - w, bt ? e.b : e.t - w, arm + w, w), hg_gray(255, 1.0f));
                        hg_fill_rect(g, hg_rc(rt ? e.r : e.l - w, bt ? e.b - arm : e.t - w, w, arm + w), hg_gray(255, 1.0f));
                    }
                }
            }
        }
    }

    m->confirm_r = hg_rc(0, 0, 0, 0);
    if (is_area && has_cut && m->sel_staged && !m->dragging) {
        const wchar_t *cl = st->mode == SP_M_REC ? L"Record" : (st->mode == SP_M_TEXT ? L"Copy Text" : L"Capture");
        float tw = 0, th = 0; hg_measure_text(g, cl, 12.0f, 600u, 160.0f, 0, 0, &tw, &th);
        float cw = ceilf(tw) + 38.0f, ch = 30.0f;
        float cx = hg_clampf(cut.r - cw, SP_BADGE_M, fmaxf(SP_BADGE_M, sw - cw - SP_BADGE_M));
        float cy = (cut.b + 10.0f + ch <= sh - SP_BADGE_M) ? cut.b + 10.0f : fmaxf(SP_BADGE_M, cut.t - 10.0f - ch);
        m->confirm_r = hg_rc(cx, cy, cw, ch);
        bool hov = (st->hov_btn == SP_B_CONFIRM);
        hg_draw_shadow_rrect(g, m->confirm_r, ch * 0.5f, 8.0f, 2.0f, 0.36f);
        HgColor bg = st->mode == SP_M_REC ? hg_rgba(HG_RED, 1.0f) : hg_gray(hov ? 255 : 244, 0.96f);
        HgColor fg = st->mode == SP_M_REC ? hg_gray(255, 1.0f) : hg_rgba(0x101014u, 0.96f);
        hg_fill_rrect(g, m->confirm_r, ch * 0.5f, bg);
        hg_draw_icon(g, 0xE73E, hg_rc(cx + 10.0f, cy, 14.0f, ch), 11.0f, fg);
        hg_draw_text(g, cl, hg_rc(cx + 26.0f, cy, tw + 2.0f, ch), 12.0f, 600u, fg, HG_AL_LEFT, HG_VA_CENTER, 0, 0);
    }

    const SpMon *lmon = sp_loupe_mon(st->mode, sw, frozen, m, st->show_loupe);
    if (m->has_cur && !m->over_bar && st->hov_btn != SP_B_CONFIRM) {
        if (!is_area) {
            HgRect d = hg_rc(sp_snap(m->cur.x - 12.0f, sc), sp_snap(m->cur.y - 12.0f, sc), 24.0f, 24.0f);
            hg_draw_plate(g, d, 12.0f, hair);
            hg_draw_icon(g, 0xE722, d, 11.0f, hg_gray(255, HG_INK));
        } else if (!m->dragging && m->hov_h == SP_H_NONE) {
            sp_draw_reticle(g, st->mode, m->cur, sw, sh, sc, hair);
        }
    }

    if (has_cut && bnums[0]) {
        if (is_area && m->sel_staged && !m->dragging) {
            float by = (cut.t - SP_READ_H - 10.0f >= SP_BADGE_M) ? (cut.t - SP_READ_H - 10.0f) : (cut.t + 10.0f);
            HgRect anc = hg_rc(cut.l, by, hg_rw(cut), SP_READ_H);
            sp_draw_badge(g, NULL, bnums, anc, sw, sh, false, m->cur, true, hair, NULL);
        } else {
            bool up = is_area && m->has_cur;
            sp_draw_badge(g, bname, bnums, cut, sw, sh, up, m->cur, is_area, hair, (up && m->dragging) ? lmon : NULL);
        }
    } else if (is_area && !m->dragging && m->has_cur && !m->over_bar && (st->mode == SP_M_AREA || st->mode == SP_M_REC)) {
        long px = lround(hex_pg_clamp(m->cur.x * sc, 0.0, (double)(m->rc.right - m->rc.left)));
        long py = lround(hex_pg_clamp(m->cur.y * sc, 0.0, (double)(m->rc.bottom - m->rc.top)));
        _snwprintf(bnums, 40, L"%ld, %ld", px, py);
        sp_draw_badge(g, NULL, bnums, hg_rc(m->cur.x, m->cur.y, 0, 0), sw, sh, true, m->cur, true, hair, lmon);
    }

    if (st->mode == SP_M_REC && !m->dragging && !has_cut && is_host && sh > 140.0f) {
        const wchar_t *hint = L"Drag to record an area   \u00B7   Space for full screen   \u00B7   Esc to cancel";
        float tw = 0, th = 0; hg_measure_text(g, hint, 12.0f, 500u, sw - 48.0f, 0, 0, &tw, &th);
        float pw = fminf(sw - 24.0f, ceilf(tw) + 32.0f), ph = 32.0f;
        HgRect hp = hg_rc(floorf((sw - pw) * 0.5f), sh - 56.0f, pw, ph);
        hg_draw_plate(g, hp, ph * 0.5f, hair);
        hg_draw_text(g, hint, hp, 12.0f, 500u, hg_gray(255, 0.88f), HG_AL_CENTER, HG_VA_CENTER, HG_TF_ELLIPSIS, 0);
    }
    if (is_host) {
        sp_layout_bar(st, g, sw, sh, false);
        sp_draw_bar(st, g, hair);
    }
}

#endif
