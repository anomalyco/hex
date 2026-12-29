// Windows 11 floating Meeting Capsule (non-activating UpdateLayeredWindow smoked-glass pill).
// Reuses mac/meeting_capsule_anim.h springs & throw physics.
// Exports exact 3 ABI symbols: hex_mac_meeting_capsule_{update,poll,close}.
#include "glass_win.h"
#include "../mac/meeting_capsule_anim.h"
#include "../mac/meeting_capsule_wave.h"
#include <windowsx.h>
#include <stdio.h>
#include <wctype.h>

#define MC_CLASS L"BloodHexMeetingCapsuleWnd"
enum { MC_RING_CAP = 32u, MC_MAX_STR = 4096u, MC_TMR = 1u, MC_WM_UPD = WM_APP + 70, MC_WM_CLOSE };
enum {
    MC_TAG_RECORD = 1, MC_TAG_STOP = 2, MC_TAG_DISMISS = 3, MC_TAG_ALWAYS = 4, MC_TAG_NEVER = 5,
    MC_TAG_KEEP = 6, MC_TAG_OPEN = 7, MC_TAG_COPY = 8, MC_TAG_JOIN = 9, MC_TAG_PAUSE = 10,
    MC_TAG_MUTE = 11, MC_TAG_COPY_PROMPT = 13, MC_TAG_OFFER_MORE = 14, MC_TAG_OFFER_CANCEL = 15, };
enum {
    MC_F_PAUSED = 1u << 0, MC_F_MUTED = 1u << 1, MC_F_COPIED_MD = 1u << 2, MC_F_COPIED_PR = 1u << 3,
    MC_F_SWITCHES = 1u << 4, MC_F_MASK = 31u, MC_F_ON_WEB = 1u << 5, MC_F_CAN_ALWAYS = 1u << 6,
    MC_F_OFFER_MASK = (1u << 5) | (1u << 6), };
enum { MC_BTN_NEUTRAL = 0, MC_BTN_CONTRAST, MC_BTN_SUBMIT };

static const float MC_PAD = 6, MC_ROW_PX = 10, MC_ROW_H = 32, MC_ROW_GAP = 2, MC_ROW_R = 10;
static const float MC_HDR_H = 36, MC_BAN_H = 44, MC_CARD_R = 16, MC_PANEL_W = 252, MC_FIELD_REST = 78;
static const float MC_REST_PL = 13, MC_REST_PR = 15, MC_IND_W = 10, MC_GAP = 6, MC_CLOSE = 28;
static const float MC_PAD_L = 24, MC_PAD_R = 24, MC_PAD_T = 18, MC_PAD_B = 30, MC_MARGIN = 12;
static const double MC_AUTO_GRACE = 30.0, MC_READY_STAY = 15.0;

// ---- Direct2D painter for shared HexDotScope (mac/meeting_capsule_wave.h) ----
static void mc_wave_draw(HgGfx *g, const HexDotScope *s, HgRect r, bool dark, bool paused) {
    if (s->columns <= 0) return;
    int cols = s->columns, rows = HEX_WAVE_ROWS, mid = rows / 2;
    float hw = hg_rw(r) * 0.5f, hh = hg_rh(r) * 0.5f, mx = (r.l + r.r) * 0.5f, my = (r.t + r.b) * 0.5f;
    float cxo = (cols - 1) * 0.5f, cyo = (rows - 1) * 0.5f, pres = paused ? 0.0f : hg_clampf(s->presence, 0, 1);
    for (int j = 0; j < rows; j++) for (int i = 0; i < cols; i++) {
        float lx = (i - cxo) * HEX_WAVE_PITCH + s->shift, ly = (j - cyo) * HEX_WAVE_PITCH; float qx = fabsf(lx) - hw + hh, qy = fabsf(ly);
        float d = hypotf(fmaxf(qx, 0), fmaxf(qy, 0)) + fminf(fmaxf(qx, qy), 0) - hh;
        float mask = hex_wf_sstep(1.0f, 4.2f, -d); if (mask <= 0.002f) continue; float pwr = 0, fr = 1;
        if (pres > 1e-4f) {
            float sy = mid + (j - mid) / pres; int lo = (int)floorf(sy); float fc = sy - lo;
            float p0 = (lo >= 0 && lo < rows) ? s->dots_power[lo * cols + i] : 0, p1 = (lo + 1 >= 0 && lo + 1 < rows) ? s->dots_power[(lo + 1) * cols + i] : 0;
            float f0 = (lo >= 0 && lo < rows) ? s->dots_fresh[lo * cols + i] : 0, f1 = (lo + 1 >= 0 && lo + 1 < rows) ? s->dots_fresh[(lo + 1) * cols + i] : 0;
            pwr = (p0 + (p1 - p0) * fc) * pres; fr = f0 + (f1 - f0) * fc;
        }
        float a, dr, ct = 0, fl = (j == mid) ? (paused ? 0.22f : 0.28f) : 0;
        if (pwr <= 1e-4f) { if (j != mid) continue; a = fl * mask; dr = 0.24f * HEX_WAVE_PITCH; }
        else {
            a = (fl + (0.96f - fl) * powf(pwr, 0.9f * (1.4f - 0.4f * fr))) * mask;
            dr = (0.25f + 0.18f * powf(pwr, 0.6f)) * (1.0f + (0.18f * fr - 0.18f) * hex_wf_sstep(0.03f, 0.2f, pwr)) * HEX_WAVE_PITCH;
            ct = hg_clampf(pwr * pwr * 1.1f, 0, 0.9f) * (0.3f + 0.7f * fr);
        }
        if (a <= 0.008f) continue;
        HgColor c = dark ? (HgColor){ 0.86f + 0.12f * ct, 0.83f + 0.13f * ct, 0.77f + 0.15f * ct, a }
                         : (HgColor){ 0.20f - 0.10f * ct, 0.22f - 0.10f * ct, 0.28f - 0.10f * ct, a };
        hg_fill_ellipse(g, mx + lx, my + ly, dr, dr, c);
    }
}

// ---- Capsule state & helpers ----
typedef struct { HgRect r; uint32_t tag; } McHit;
typedef struct { uint32_t tag; wchar_t ic; const wchar_t *l; bool lead; int tone; } McRowSpec;
typedef struct { uint64_t seq, kind, corner, flags, elapsed, countdown; float level; wchar_t *t, *s, *u; } McUpdMsg;
typedef struct {
    int pw, ph;
    uint32_t dpi_bits, l_bits, t_bits, r_bits, b_bits, rad_bits, lift_bits, rt_gen;
    const HgCom *rt;
    bool dark, shadow, with_rim;
} McBgKey;
typedef struct {
    McBgKey key;
    HgCom *bmp;
    uint32_t builds, hits;
} McBgCache;
typedef struct {
    CapStage stage; CapThrow thr; HexDotScope wave; uint64_t kind, corner, flags, el_base, cd_base, el_shown;
    double el_t0, cd_t0, cd_rem, stay_left, stay_t0, stay_past, last_tick, hov_exit_at;
    float level, cw, ch, bw, bh, dpi, offer_a, offer_pw, row_a[CAP_MAX_ROWS];
    bool expanded, pinned, exiting, moving, el_ok, cd_ok, stay_run, dark, offer_rules;
    bool inside, in_target, tracking, dragging, moved, visible; POINT down_ms, down_win; int win_x, win_y, tier, hit_n;
    uint32_t hov_tag, prs_tag; McHit hits[12]; RECT glide_wa; wchar_t *title, *sub, *url;
    McBgCache bg;
} McState;

static SRWLOCK g_mc_ring_lock = SRWLOCK_INIT, g_mc_seq_lock = SRWLOCK_INIT;
static uint32_t g_mc_ring[MC_RING_CAP], g_mc_rw, g_mc_rr;
static uint64_t g_mc_seq, g_mc_cseq, g_mc_applied_cseq;
static HWND g_mc_hwnd; static DWORD g_mc_tid; static bool g_mc_cls_reg;
static McState g_mc; static HgGfx g_mc_gfx; static HgSurface g_mc_surf;
#ifdef HEX_WIN_OVERLAY_TEST
static bool g_mc_test_headless = true;
#endif

static void mc_push_action(uint32_t tag) {
    if (!tag) return;
    AcquireSRWLockExclusive(&g_mc_ring_lock);
    if ((uint32_t)(g_mc_rw - g_mc_rr) < MC_RING_CAP) { g_mc_ring[g_mc_rw % MC_RING_CAP] = tag; g_mc_rw++; }
    ReleaseSRWLockExclusive(&g_mc_ring_lock); hex_mac_wake_ui();
}
static wchar_t *mc_wstr(const uint8_t *b, uint64_t n) {
    if (b && n) {
        if (n > MC_MAX_STR) { n = MC_MAX_STR; while (n && (b[n] & 0xC0u) == 0x80u) n--; } wchar_t *w = hx_utf8_to_wide(b, n); if (w) return w;
    }
    wchar_t *e = (wchar_t *)calloc(1, sizeof(wchar_t)); return e;
}
static void mc_set_str(wchar_t **dst, const wchar_t *s) {
    free(*dst); if (!s) s = L""; size_t n = (wcslen(s) + 1u) * sizeof(wchar_t); *dst = (wchar_t *)malloc(n); if (*dst) memcpy(*dst, s, n);
}
static const wchar_t *mc_s(const wchar_t *s) { return s ? s : L""; }
static void mc_fmt_elapsed(uint64_t sec, wchar_t *buf, size_t cap) {
    unsigned long long h = sec / 3600u, m = (sec % 3600u) / 60u, s = sec % 60u;
    if (h) _snwprintf(buf, cap, L"%llu:%02llu:%02llu", h, m, s); else _snwprintf(buf, cap, L"%02llu:%02llu", m, s);
    buf[cap - 1] = 0;
}
static float mc_timer_w(uint64_t sec) {
    uint64_t h = sec / 3600u; if (!h) return 38.0f; int ex = 0; for (uint64_t t = h; t >= 10u; t /= 10u) ex++; return 52.0f + ex * 8.0f;
}
static int mc_rec_rows(uint64_t f) { return (f & (MC_F_PAUSED | MC_F_MUTED | MC_F_SWITCHES)) ? 6 : 4; }
static float mc_rad_for(uint64_t kind, bool exp) {
    if (kind == 1) return exp ? MC_CARD_R : MC_HDR_H * 0.5f;
    return kind == 5 ? MC_CARD_R : MC_BAN_H * 0.5f;
}
static float mc_btn_w(HgGfx *g, const wchar_t *lbl, float px) {
    float w = 0; hg_measure_text(g, lbl, 12.5f, 500u, 0, 0, 0, &w, NULL); return ceilf(w) + px * 2;
}
static float mc_field_w(uint64_t kind, float pw, uint64_t el) {
    if (kind != 1) return MC_FIELD_REST;
    return fmaxf(40.0f, pw - MC_REST_PL - MC_IND_W - MC_GAP - MC_GAP - mc_timer_w(el) - MC_REST_PR);
}
static void mc_compute_size(HgGfx *g, uint64_t kind, bool exp, uint64_t flags, uint64_t el,
                            const wchar_t *t, const wchar_t *s, float *ow, float *oh) {
    if (kind == 1) {
        if (!exp) { *ow = fminf(MC_PANEL_W, MC_REST_PL + MC_IND_W + MC_GAP + MC_FIELD_REST + MC_GAP + mc_timer_w(el) + MC_REST_PR); *oh = MC_HDR_H; return; }
        int n = mc_rec_rows(flags); *ow = MC_PANEL_W; *oh = MC_HDR_H + 4 + n * MC_ROW_H + (n - 1) * MC_ROW_GAP + MC_PAD; return;
    }
    if (kind == 2) {
        float tw = 0, sw = 0, pl = 8, icon = 28, mg = 8, gg = 16, gap = 6, pr = 8;
        if (!exp) {
            hg_measure_text(g, mc_s(t), 13, 500u, 0, 0, 0, &tw, NULL); tw = fminf(260, tw);
            float aw = (s && s[0] ? 32 + gap : 0) + mc_btn_w(g, L"Not now", 12) + gap + mc_btn_w(g, L"Record", 13);
            *ow = ceilf(pl + icon + mg + tw + gg + aw + pr); *oh = MC_BAN_H; return;
        }
        const wchar_t *pv = (s && s[0]) ? s : mc_s(t); hg_measure_text(g, pv, 13, 500u, 0, 0, 0, &tw, NULL);
        hg_measure_text(g, L"Change anytime in Settings", 11, 400u, 0, 0, 0, &sw, NULL);
        float aw = mc_btn_w(g, L"Cancel", 11) + gap + mc_btn_w(g, L"Don't offer", 11) +
                   ((flags & MC_F_CAN_ALWAYS) ? gap + mc_btn_w(g, L"Always record", 12) : 0);
        *ow = ceilf(pl + icon + mg + fminf(240, fmaxf(tw, sw)) + gg + aw + pr); *oh = MC_BAN_H; return;
    }
    if (kind == 3) { *ow = 468; *oh = MC_BAN_H; return; }
    if (kind == 4) { *ow = 508; *oh = MC_BAN_H; return; }
    if (kind == 5) { *ow = MC_PANEL_W; *oh = 124; return; }
    if (kind == 6) { *ow = 304; *oh = MC_BAN_H; return; } *ow = 160; *oh = MC_HDR_H;
}
static HgRect mc_pill_in(float win_w, float win_h, float pw, float ph, uint64_t corner) {
    bool r = (corner == 1 || corner == 3), b = (corner >= 2);
    return hg_rc(r ? win_w - MC_PAD_R - pw : MC_PAD_L, b ? win_h - MC_PAD_B - ph : MC_PAD_T, pw, ph);
}
static void mc_corner_px(uint64_t c, float pw_px, float ph_px, RECT wa, float m_px, float *ox, float *oy) {
    bool r = (c == 1 || c == 3), b = (c >= 2); *ox = roundf(r ? (float)wa.right - m_px - pw_px : (float)wa.left + m_px);
    *oy = roundf(b ? (float)wa.bottom - m_px - ph_px : (float)wa.top + m_px);
}
static void mc_clamp_pill(float *x, float *y, float pw_px, float ph_px, RECT wa, float m_px) {
    float minx = wa.left + m_px, maxx = fmaxf(minx, wa.right - m_px - pw_px);
    float miny = wa.top + m_px, maxy = fmaxf(miny, wa.bottom - m_px - ph_px); *x = hg_clampf(*x, minx, maxx); *y = hg_clampf(*y, miny, maxy);
}
static void mc_add_hit(McState *st, HgRect r, uint32_t tag) { if (st->hit_n < 12) st->hits[st->hit_n++] = (McHit){ r, tag }; }
static uint32_t mc_hit_at(const McState *st, float x, float y) {
    for (int i = st->hit_n - 1; i >= 0; i--) if (hg_pt_in(st->hits[i].r, x, y)) return st->hits[i].tag;
    return 0;
}

// ---- Drawing helpers (buttons, ring, provider glyphs, rows) ----
static void mc_draw_btn(McState *st, HgGfx *g, HgRect r, float rad, const wchar_t *lbl, int var, bool dark, uint32_t tag, float hair, bool hit) {
    if (hit) mc_add_hit(st, r, tag);
    bool hov = (st->hov_tag == tag), prs = (st->prs_tag == tag); HgColor t, b, rt, rb, ink;
    if (var == MC_BTN_SUBMIT) {
        int d = dark ? (prs ? -26 : (hov ? -12 : 0)) : (prs ? -14 : (hov ? 14 : 0));
        t = hg_gray(dark ? 246 + d : 56 + d, 1); b = hg_gray(dark ? 222 + d : 26 + d, 1);
        rt = dark ? hg_gray(255, 0.9f) : hg_gray(72, 1); rb = dark ? hg_gray(190, 0.65f) : hg_gray(20, 1); ink = hg_gray(dark ? 20 : 255, 1);
    } else if (var == MC_BTN_CONTRAST) {
        int d = prs ? -14 : (hov ? 12 : 0); t = hg_gray(dark ? 96 + d : 76 + d, 1); b = hg_gray(dark ? 72 + d : 36 + d, 1);
        rt = hg_gray(dark ? 156 : 90, 1); rb = hg_gray(dark ? 104 : 30, 1); ink = hg_gray(255, 1);
    } else {
        int v = dark ? (prs ? 62 : (hov ? 50 : 38)) : (prs ? 228 : (hov ? 238 : 250)); t = b = hg_gray(v, dark ? 0.95f : 0.96f);
        rt = hg_gray(dark ? 88 : 210, 1); rb = hg_gray(dark ? 64 : 192, 1); ink = hg_gray(dark ? 248 : 22, 1);
    }
    hg_fill_rrect_vgrad(g, r, rad, t, b); hg_stroke_rrect_vgrad(g, hg_inset(r, hair * 0.5f, hair * 0.5f), hg_inner_r(rad, hair * 0.5f), hair, rt, rb);
    if (lbl) hg_draw_text(g, lbl, r, 12.5f, 500u, ink, 2, 2, 0, 0);
}
static void mc_draw_ring(HgGfx *g, HgRect box, float lw, float past, HgColor track, HgColor fg) {
    float cx = (box.l + box.r) * 0.5f, cy = (box.t + box.b) * 0.5f, rad = fminf(hg_rw(box), hg_rh(box)) * 0.5f - lw * 0.5f;
    if (rad <= 1) return;
    hg_stroke_rrect(g, hg_rc(cx - rad, cy - rad, rad * 2, rad * 2), rad, lw, track);
    float rem = hg_clampf(1.0f - past, 0, 1); if (rem <= 0.01f) return; HgPt pts[65]; int n = (int)ceilf(rem * 64.0f); if (n < 2) n = 2;
    for (int i = 0; i <= n; i++) {
        float a = -((float)HG_PI * 0.5f) + (float)(2.0 * HG_PI) * (past + rem * ((float)i / n)); pts[i] = (HgPt){ cx + cosf(a) * rad, cy + sinf(a) * rad };
    }
    hg_draw_path(g, pts, n + 1, false, lw, fg);
}
static bool mc_has_i(const wchar_t *a, const wchar_t *b, const wchar_t *needle) {
    wchar_t buf[256]; _snwprintf(buf, 256, L"%ls %ls", mc_s(a), mc_s(b)); buf[255] = 0;
    CharLowerBuffW(buf, (DWORD)wcslen(buf)); return wcsstr(buf, needle) != NULL;
}
static void mc_draw_provider(HgGfx *g, HgRect slot, const wchar_t *h1, const wchar_t *h2, bool on_web, bool dark, float hair) {
    hg_fill_rrect(g, slot, hg_rw(slot) * 0.5f, dark ? hg_rgba(0xF2F7FFu, 0.09f) : hg_rgba(HG_SMOKE, 0.06f));
    hg_stroke_rrect(g, hg_inset(slot, hair * 0.5f, hair * 0.5f), hg_rw(slot) * 0.5f, hair, dark ? hg_rgba(0xF2F7FFu, 0.10f) : hg_rgba(HG_SMOKE, 0.08f));
    float cx = (slot.l + slot.r) * 0.5f, cy = (slot.t + slot.b) * 0.5f, s = 14.0f / 16.0f, x0 = cx - 7, y0 = cy - 7;
    HgColor ink = hg_gray(dark ? 210 : 62, 1);
    if (mc_has_i(h1, h2, L"slack")) {
        hg_fill_rrect(g, hg_rc(x0 + 4.2f * s, y0 + 1 * s, 2.4f * s, 9 * s), 1.1f, hg_rgba(0x36C5F0u, 0.95f));
        hg_fill_rrect(g, hg_rc(x0 + 9.4f * s, y0 + 6 * s, 2.4f * s, 9 * s), 1.1f, hg_rgba(0x2EB67Du, 0.95f));
        hg_fill_rrect(g, hg_rc(x0 + 6 * s, y0 + 4.2f * s, 9 * s, 2.4f * s), 1.1f, hg_rgba(0xECB22Eu, 0.95f));
        hg_fill_rrect(g, hg_rc(x0 + 1 * s, y0 + 9.4f * s, 9 * s, 2.4f * s), 1.1f, hg_rgba(0xE01E5Au, 0.95f));
    } else if (mc_has_i(h1, h2, L"teams")) {
        hg_fill_rrect(g, hg_rc(x0 + 0.6f, y0 + 2.4f, 9.2f, 9.2f), 2.2f, hg_rgba(0x5B5FC7u, 1));
        hg_draw_text(g, L"T", hg_rc(x0 + 0.6f, y0 + 2.0f, 9.2f, 9.8f), 7.8f, 700u, hg_gray(255, 1), 2, 2, 0, 0);
        hg_fill_ellipse(g, x0 + 12.1f, y0 + 4.2f, 1.45f, 1.45f, hg_rgba(0x7B83EBu, 1));
        hg_fill_rrect(g, hg_rc(x0 + 10.6f, y0 + 6.4f, 3.0f, 4.6f), 1.2f, hg_rgba(0x7B83EBu, 1));
    } else if (mc_has_i(h1, h2, L"zoom") || mc_has_i(h1, h2, L"meet")) {
        HgColor vc = mc_has_i(h1, h2, L"zoom") ? hg_rgba(0x2D8CFFu, 1) : hg_rgba(0x34A853u, 1);
        hg_fill_rrect(g, hg_rc(x0 + 1, y0 + 3.2f, 8.6f, 7.6f), 1.8f, vc);
        HgPt p[4] = { { x0 + 10.2f, y0 + 5.8f }, { x0 + 13.2f, y0 + 3.8f }, { x0 + 13.2f, y0 + 10.2f }, { x0 + 10.2f, y0 + 8.2f } };
        hg_draw_path(g, p, 4, true, 0, vc);
    } else { hg_draw_icon(g, on_web ? 0xE774 : 0xE714, slot, 13.5f, ink); }
}
static void mc_draw_dismiss(McState *st, HgGfx *g, HgRect r, float rad, bool dark, bool fill_rest) {
    mc_add_hit(st, r, MC_TAG_DISMISS); bool hov = (st->hov_tag == MC_TAG_DISMISS), prs = (st->prs_tag == MC_TAG_DISMISS);
    if (prs || hov || fill_rest)
        hg_fill_rrect(g, r, rad, dark ? hg_rgba(0xF2F7FFu, prs ? 0.18f : (hov ? 0.13f : 0.08f))
                                      : hg_rgba(HG_SMOKE, prs ? 0.12f : (hov ? 0.08f : 0.05f)));
    hg_draw_icon(g, 0xE711, r, 10.5f, hg_gray(dark ? 190 : 80, 1));
}
static void mc_draw_row(McState *st, HgGfx *g, HgRect r, uint32_t tag, wchar_t icon, const wchar_t *lbl,
                        bool dark, bool lead, bool hi, int tone, float alpha) {
    if (alpha <= 0.01f) return; if (alpha > 0.25f) mc_add_hit(st, r, tag);
    bool hov = (st->hov_tag == tag), prs = (st->prs_tag == tag);
    if (prs || hov || hi) {
        HgColor bg = (tone == 3 && (hov || prs)) ? hg_rgba(HG_RED, dark ? 0.18f : 0.11f)
                   : (dark ? hg_rgba(0xF2F7FFu, prs || (hov && hi) ? 0.16f : 0.095f)
                           : hg_rgba(HG_SMOKE, prs || (hov && hi) ? 0.10f : 0.055f));
        bg.a *= alpha; hg_fill_rrect(g, r, MC_ROW_R, bg);
    }
    HgColor ink = tone == 1 ? hg_rgba(dark ? 0x6BD586u : 0x15803Du, alpha)
                : tone == 2 ? hg_rgba(dark ? 0xF5B942u : 0xB45309u, alpha)
                : (tone == 3 && (hov || prs)) ? hg_rgba(dark ? 0xFF6961u : 0xC92A2Au, alpha)
                : hg_gray(dark ? (lead ? 248 : 184) : (lead ? 20 : 76), alpha);
    hg_draw_icon(g, icon, hg_rc(r.l + MC_ROW_PX, r.t, 16, hg_rh(r)), 12.5f, ink);
    hg_draw_text(g, lbl, hg_rc(r.l + MC_ROW_PX + 24, r.t, hg_rw(r) - MC_ROW_PX * 2 - 24, hg_rh(r)),
                 13, (lead || hi) ? 500u : 400u, ink, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
}
static void mc_ended_title(const wchar_t *raw, wchar_t *out, size_t cap) {
    const wchar_t *t = mc_s(raw); while (*t && iswspace(*t)) t++;
    if (!*t) { wcsncpy(out, L"Call ended", cap - 1); out[cap - 1] = 0; return; }
    if (!wcsncmp(t, L"Microsoft Teams", 15)) _snwprintf(out, cap, L"Teams%ls", t + 15);
    else if (!wcsncmp(t, L"Slack Huddle", 12)) _snwprintf(out, cap, L"Slack%ls", t + 12);
    else _snwprintf(out, cap, L"%ls", t);
    out[cap - 1] = 0; size_t n = wcslen(out); while (n && iswspace(out[n - 1])) out[--n] = 0;
    if (n < 5 || _wcsicmp(out + n - 5, L"ended") != 0) wcsncat(out, L" call ended", cap - 1 - n);
}

// ---- Production draw function (shared by live UpdateLayeredWindow and offscreen PNG tests) ----
static void mc_draw_ex(McState *st, HgGfx *g, float win_w, float win_h, float dpi, bool shadow, bool skip_pill, bool settled_rec) {
    st->hit_n = 0; if (!st->kind) return; float hair = dpi >= 144 ? (96.0f / dpi) : 1.0f;
    float aw = cap_grid(st->stage.w.x), ah = cap_grid(st->stage.h.x), rad = st->stage.radius.x;
    if (aw < 4 || ah < 4) return;
    bool dark = st->dark, right = (st->corner == 1 || st->corner == 3), bot = (st->corner >= 2);
    HgRect pr = mc_pill_in(win_w, win_h, aw, ah, st->corner); float sc = cap_stage_scale(&st->stage);
    if (fabsf(sc - 1.0f) > 0.0003f) {
        float ax = right ? pr.r : pr.l, ay = bot ? pr.b : pr.t; HgMat m = { sc, 0, 0, sc, ax * (1 - sc), ay * (1 - sc) }; hg_set_transform(g, &m);
    }
    if (!skip_pill) hg_draw_glass_pill(g, pr, rad, dark, shadow, cap_anim_smooth((ah - 44.0f) / 40.0f));
    bool layer = !settled_rec && hg_push_rrect_layer(g, pr, rad, 1.0f);
    HgColor c_txt = hg_gray(dark ? 248 : 20, 1), c_mut = hg_gray(dark ? 182 : 78, 1), c_fnt = hg_gray(dark ? 146 : 104, 1);
    float px = pr.l, py = pr.t, step = MC_ROW_H + MC_ROW_GAP;
    if (st->kind == 1) {
        bool paused = (st->flags & MC_F_PAUSED) != 0, muted = (st->flags & MC_F_MUTED) != 0;
        float hy = bot ? (py + ah - MC_HDR_H) : py, hcy = hy + MC_HDR_H * 0.5f, tw = mc_timer_w(st->el_shown);
        float ix = px + MC_REST_PL + MC_IND_W * 0.5f;
        if (paused) {
            HgColor ac = hg_rgba(dark ? 0xF5B942u : 0xD97706u, 1); hg_fill_rrect(g, hg_rc(ix - 3.2f, hcy - 4.0f, 2.2f, 8.0f), 1.0f, ac);
            hg_fill_rrect(g, hg_rc(ix + 1.0f, hcy - 4.0f, 2.2f, 8.0f), 1.0f, ac);
        } else if (muted) {
            hg_draw_icon(g, 0xEC54, hg_rc(ix - 6, hcy - 6, 12, 12), 11, hg_rgba(dark ? 0xF5B942u : 0xD97706u, 1));
        } else {
            HgColor rc = hg_rgba(dark ? HG_RED : 0xDC2626u, 1); hg_fill_ellipse(g, ix, hcy, 5.5f, 5.5f, (HgColor){ rc.r, rc.g, rc.b, 0.22f });
            hg_fill_ellipse(g, ix, hcy, 3.2f, 3.2f, rc);
        }
        float max_fw = mc_field_w(1, aw, st->el_shown), fw = hg_clampf(st->stage.field_w.x, 40, max_fw);
        if (fabsf(st->wave.width - fw) > 0.25f || st->wave.hold_right != right) { hex_wave_update_span(&st->wave, fw, right); if (st->wave.steps) hex_wave_beam(&st->wave, 0); }
        mc_wave_draw(g, &st->wave, hg_rc(px + MC_REST_PL + MC_IND_W + MC_GAP, hy + (MC_HDR_H - HEX_WAVE_PLATE_H) * 0.5f, fw, HEX_WAVE_PLATE_H), dark, paused);
        wchar_t tb[24]; mc_fmt_elapsed(st->el_shown, tb, 24); HgColor tc = paused ? hg_rgba(dark ? 0xF5B942u : 0xB45309u, 0.95f) : c_mut;
        hg_draw_text(g, tb, hg_rc(px + aw - MC_REST_PR - tw, hy, tw, MC_HDR_H), 12.5f, 500u, tc, 1, 2, HG_TF_TABULAR, 0);
        if (ah > MC_HDR_H + 2) {
            float dy = bot ? hy : (py + MC_HDR_H - 1);
            hg_draw_line(g, (HgPt){ px + 10, dy }, (HgPt){ px + aw - 10, dy }, hair, dark ? hg_rgba(0xF2F7FFu, 0.08f) : hg_rgba(HG_SMOKE, 0.08f), false);
            bool c_md = (st->flags & MC_F_COPIED_MD) != 0, c_pr = (st->flags & MC_F_COPIED_PR) != 0;
            bool sw = paused || muted || (st->flags & MC_F_SWITCHES) != 0; int n = sw ? 6 : 4;
            float fh = MC_HDR_H + 4 + n * MC_ROW_H + (n - 1) * MC_ROW_GAP + MC_PAD;
            float rx0 = right ? (px + aw - MC_PANEL_W + MC_PAD) : (px + MC_PAD), rw = MC_PANEL_W - 2 * MC_PAD;
            float y = bot ? (py + ah - fh + MC_PAD) : (py + MC_HDR_H + 4); McRowSpec sp[6]; int k = 0;
            sp[k++] = (McRowSpec){ MC_TAG_STOP, 0xE71A, L"Stop", true, 3 };
            if (sw) {
                sp[k++] = (McRowSpec){ MC_TAG_PAUSE, paused ? 0xE768 : 0xE769, paused ? L"Resume" : L"Pause", true, paused ? 2 : 0 };
                sp[k++] = (McRowSpec){ MC_TAG_MUTE, muted ? 0xE720 : 0xEC54, muted ? L"Unmute mic" : L"Mute mic", true, muted ? 2 : 0 };
            }
            sp[k++] = (McRowSpec){ MC_TAG_COPY_PROMPT, c_pr ? 0xE73E : 0xE756, c_pr ? L"Copied agent prompt" : L"Copy agent prompt", false, c_pr ? 1 : 0 };
            sp[k++] = (McRowSpec){ MC_TAG_COPY, c_md ? 0xE73E : 0xE8C8, c_md ? L"Copied transcript" : L"Copy transcript", false, c_md ? 1 : 0 };
            sp[k++] = (McRowSpec){ MC_TAG_OPEN, 0xE8A7, L"Open in Hex", false, 0 };
            for (int i = 0; i < k; i++) {
                int ord = bot ? (k - 1 - i) : i;
                mc_draw_row(st, g, hg_rc(rx0, y + i * step, rw, MC_ROW_H), sp[i].tag, sp[i].ic, sp[i].l, dark, sp[i].lead, false, sp[i].tone, st->row_a[ord]);
            }
        }
    } else if (st->kind == 2) {
        bool on_web = (st->flags & MC_F_ON_WEB) != 0, can_alw = (st->flags & MC_F_CAN_ALWAYS) != 0;
        float pw = st->offer_pw > 1 ? st->offer_pw : aw, oa = st->offer_a, cx0 = right ? (px + aw - pw) : px;
        if (oa > 0.01f) {
            bool hit = oa > 0.35f; bool ol = hg_push_rrect_layer(g, hg_rc(px + 38, py, fmaxf(1, aw - 38), ah), 0, oa);
            float lx = cx0 + 44, rx = cx0 + pw - 8, by = py + 8, bh = 28, br = 14;
            if (!st->offer_rules) {
                float w1 = mc_btn_w(g, L"Record", 13); rx -= w1; mc_draw_btn(st, g, hg_rc(rx, by, w1, bh), br, L"Record", MC_BTN_SUBMIT, dark, MC_TAG_RECORD, hair, hit); rx -= 6;
                float w2 = mc_btn_w(g, L"Not now", 12); rx -= w2; mc_draw_btn(st, g, hg_rc(rx, by, w2, bh), br, L"Not now", MC_BTN_NEUTRAL, dark, MC_TAG_DISMISS, hair, hit); rx -= 6;
                if (st->sub && st->sub[0]) {
                    rx -= 32; HgRect mr = hg_rc(rx, by, 32, bh); mc_draw_btn(st, g, mr, br, NULL, MC_BTN_NEUTRAL, dark, MC_TAG_OFFER_MORE, hair, hit);
                    hg_draw_icon(g, 0xE712, mr, 13, hg_gray(dark ? 220 : 56, 1)); rx -= 6;
                }
                hg_draw_text(g, mc_s(st->title), hg_rc(lx, py, fmaxf(20, rx + 6 - 14 - lx), MC_BAN_H), 13, 500u, c_txt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
            } else {
                if (can_alw) { float wa = mc_btn_w(g, L"Always record", 12); rx -= wa; mc_draw_btn(st, g, hg_rc(rx, by, wa, bh), br, L"Always record", MC_BTN_CONTRAST, dark, MC_TAG_ALWAYS, hair, hit); rx -= 6; }
                float wn = mc_btn_w(g, L"Don't offer", 11); rx -= wn; mc_draw_btn(st, g, hg_rc(rx, by, wn, bh), br, L"Don't offer", MC_BTN_NEUTRAL, dark, MC_TAG_NEVER, hair, hit); rx -= 6;
                float wc = mc_btn_w(g, L"Cancel", 11); rx -= wc; mc_draw_btn(st, g, hg_rc(rx, by, wc, bh), br, L"Cancel", MC_BTN_NEUTRAL, dark, MC_TAG_OFFER_CANCEL, hair, hit);
                float lw = fmaxf(20, rx - 14 - lx);
                hg_draw_text(g, (st->sub && st->sub[0]) ? st->sub : mc_s(st->title), hg_rc(lx, py + 5, lw, 19), 13, 500u, c_txt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
                hg_draw_text(g, L"Change anytime in Settings", hg_rc(lx, py + 23, lw, 15), 11, 400u, c_fnt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
            }
            if (ol) hg_pop_layer(g);
        }
        mc_draw_provider(g, hg_rc(px + 8, py + 8, 28, 28), st->url, (st->sub && st->sub[0]) ? st->sub : st->title, on_web, dark, hair);
    } else if (st->kind == 3) {
        float cx0 = right ? (px + aw - st->cw) : px; bool cd = st->cd_rem > 0;
        if (cd) mc_draw_ring(g, hg_rc(cx0 + 4, py + 4, 36, 36), 2.0f, (float)(1.0 - fmin(st->cd_rem, MC_AUTO_GRACE) / MC_AUTO_GRACE),
                             hg_gray(dark ? 54 : 220, 1), hg_rgba(dark ? 0xF5B942u : 0xD97706u, 0.95f));
        mc_draw_provider(g, hg_rc(cx0 + 8, py + 8, 28, 28), st->title, st->sub, false, dark, hair); float rx = cx0 + st->cw - 6, by = py + 6;
        const wchar_t *sl = cd ? L"Stop now" : L"Stop & transcribe";
        float ws = mc_btn_w(g, sl, 13); rx -= ws; mc_draw_btn(st, g, hg_rc(rx, by, ws, 32), 16, sl, MC_BTN_SUBMIT, dark, MC_TAG_STOP, hair, true); rx -= 6;
        float wk = mc_btn_w(g, L"Keep recording", 12); rx -= wk; mc_draw_btn(st, g, hg_rc(rx, by, wk, 32), 16, L"Keep recording", MC_BTN_NEUTRAL, dark, MC_TAG_KEEP, hair, true);
        float lx = cx0 + 46, lw = fmaxf(20, rx - 10 - lx); wchar_t et[128], sb[64]; mc_ended_title(st->title, et, 128);
        if (cd) _snwprintf(sb, 64, L"Recording stops in %llu s", (unsigned long long)fmax(1.0, ceil(st->cd_rem)));
        else wcscpy(sb, L"Hex is still recording.");
        sb[63] = 0; hg_draw_text(g, et, hg_rc(lx, py + 5, lw, 19), 13, 500u, c_txt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        hg_draw_text(g, sb, hg_rc(lx, py + 23, lw, 15), 11, 400u, c_fnt, 0, 2, HG_TF_ELLIPSIS | HG_TF_TABULAR | HG_TF_CLIP, 0);
    } else if (st->kind == 4) {
        float cx0 = right ? (px + aw - st->cw) : px, rx = cx0 + st->cw - 6 - 32, by = py + 6;
        hg_fill_ellipse(g, cx0 + 18, py + MC_BAN_H * 0.5f, 3.5f, 3.5f, hg_rgba(dark ? 0x8FB2FFu : HG_BLUE, 1));
        mc_draw_dismiss(st, g, hg_rc(rx, by, 32, 32), 16, dark, false); rx -= 6;
        float wr = mc_btn_w(g, L"Record", 13); rx -= wr; mc_draw_btn(st, g, hg_rc(rx, by, wr, 32), 16, L"Record", MC_BTN_SUBMIT, dark, MC_TAG_RECORD, hair, true); rx -= 6;
        if (st->url && st->url[0]) { float wj = mc_btn_w(g, L"Join", 12); rx -= wj; mc_draw_btn(st, g, hg_rc(rx, by, wj, 32), 16, L"Join", MC_BTN_NEUTRAL, dark, MC_TAG_JOIN, hair, true); rx -= 6; }
        float lx = cx0 + 30, lw = fmaxf(20, rx - 6 - lx); bool hs = st->sub && st->sub[0];
        hg_draw_text(g, mc_s(st->title), hg_rc(lx, py + (hs ? 5 : 12), lw, 19), 13, 500u, c_txt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        if (hs) hg_draw_text(g, st->sub, hg_rc(lx, py + 23, lw, 15), 11, 400u, c_fnt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    } else if (st->kind == 5) {
        float cx0 = right ? (px + aw - st->cw) : px, cy0 = bot ? (py + ah - st->ch) : py;
        float hy = bot ? (cy0 + st->ch - MC_PAD - 44) : (cy0 + MC_PAD), ry = bot ? (cy0 + MC_PAD) : (cy0 + MC_PAD + 46);
        HgRect lr = hg_rc(cx0 + MC_PAD, hy, st->cw - 2 * MC_PAD - MC_CLOSE - 4, 42); mc_add_hit(st, lr, MC_TAG_OPEN);
        if (st->hov_tag == MC_TAG_OPEN || st->prs_tag == MC_TAG_OPEN)
            hg_fill_rrect(g, lr, MC_ROW_R, dark ? hg_rgba(0xF2F7FFu, 0.09f) : hg_rgba(HG_SMOKE, 0.055f));
        const wchar_t *ts = (st->title && st->title[0]) ? st->title : L"Meeting";
        float mtw = hg_rw(lr) - MC_ROW_PX * 2 - 18, tw = 0; hg_measure_text(g, ts, 13, 500u, 0, 0, 0, &tw, NULL);
        hg_draw_text(g, ts, hg_rc(lr.l + MC_ROW_PX, hy + 4, mtw, 19), 13, 500u, c_txt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        hg_draw_icon(g, 0xE8A7, hg_rc(lr.l + MC_ROW_PX + fminf(tw, mtw) + 5, hy + 7, 12, 12), 10.5f, c_mut);
        wchar_t tb[24]; mc_fmt_elapsed(st->el_shown, tb, 24);
        hg_draw_text(g, tb, hg_rc(lr.l + MC_ROW_PX, hy + 23, hg_rw(lr) - MC_ROW_PX * 2, 15), 11, 400u, c_fnt, 0, 2, HG_TF_TABULAR, 0);
        HgRect cr = hg_rc(cx0 + st->cw - 8 - MC_CLOSE, hy + 2, MC_CLOSE, MC_CLOSE); mc_draw_dismiss(st, g, cr, MC_CLOSE * 0.5f, dark, true);
        mc_draw_ring(g, cr, 1.6f, (float)st->stay_past, hg_gray(dark ? 54 : 216, 1), hg_gray(dark ? 182 : 90, 1));
        bool c_pr = (st->flags & MC_F_COPIED_PR) != 0, c_md = (st->flags & MC_F_COPIED_MD) != 0; float rw = st->cw - 2 * MC_PAD;
        mc_draw_row(st, g, hg_rc(cx0 + MC_PAD, ry, rw, MC_ROW_H), MC_TAG_COPY_PROMPT, c_pr ? 0xE73E : 0xE756, c_pr ? L"Copied" : L"Copy agent prompt", dark, true, true, c_pr ? 1 : 0, 1);
        mc_draw_row(st, g, hg_rc(cx0 + MC_PAD, ry + step, rw, MC_ROW_H), MC_TAG_COPY, c_md ? 0xE73E : 0xE8C8, c_md ? L"Copied" : L"Copy transcript", dark, false, false, c_md ? 1 : 0, 1);
    } else if (st->kind == 6) {
        float cx0 = right ? (px + aw - st->cw) : px, rx = cx0 + st->cw - 6 - 32, by = py + 6;
        mc_draw_provider(g, hg_rc(cx0 + 8, py + 8, 28, 28), st->title, st->sub, false, dark, hair);
        mc_draw_dismiss(st, g, hg_rc(rx, by, 32, 32), 16, dark, false); rx -= 6;
        float ws = mc_btn_w(g, L"Stop", 12); rx -= ws; mc_draw_btn(st, g, hg_rc(rx, by, ws, 32), 16, L"Stop", MC_BTN_NEUTRAL, dark, MC_TAG_STOP, hair, true);
        wchar_t sb[160]; const wchar_t *raw = (st->sub && st->sub[0]) ? st->sub : mc_s(st->title);
        size_t o = 0; for (size_t i = 0; raw[i] && o < 158; i++) sb[o++] = (raw[i] == 0x2014) ? 0x00B7 : raw[i];
        sb[o] = 0; float lx = cx0 + 44, lw = fmaxf(20, rx - 8 - lx), y0 = py + (o ? 5 : 12);
        hg_fill_ellipse(g, lx + 3, y0 + 9.5f, 3.2f, 3.2f, hg_rgba(dark ? HG_RED : 0xDC2626u, 1));
        hg_draw_text(g, L"Recording", hg_rc(lx + 11, y0, lw - 11, 19), 13, 500u, c_txt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        if (o) hg_draw_text(g, sb, hg_rc(lx, y0 + 18, lw, 15), 11, 400u, c_fnt, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    }
    if (layer) hg_pop_layer(g);
    if (!(skip_pill && settled_rec)) hg_draw_glass_rim(g, pr, rad, dark, hair);
    hg_set_transform(g, &k_hg_ident);
}
static inline void mc_draw(McState *st, HgGfx *g, float win_w, float win_h, float dpi, bool shadow) {
    mc_draw_ex(st, g, win_w, win_h, dpi, shadow, false, false);
}

// ---- Stage sync, rendering, timer & interaction ----
static uint64_t mc_cur_el(const McState *st, double now) {
    if (st->kind == 5) return st->el_base;
    double dt = (st->el_ok && !(st->flags & MC_F_PAUSED)) ? fmax(0.0, now - st->el_t0) : 0.0;
    uint64_t ex = (uint64_t)floor(dt); return ex > UINT64_MAX - st->el_base ? UINT64_MAX : st->el_base + ex;
}
static double mc_cur_cd(const McState *st, double now) { return (!st->cd_ok || !st->cd_base) ? 0 : fmax(0.0, (double)st->cd_base - fmax(0.0, now - st->cd_t0)); }
static double mc_cur_stay(const McState *st, double now) {
    double l = st->stay_left - (st->stay_run ? fmax(0.0, now - st->stay_t0) : 0.0); return 1.0 - fmax(0.0, fmin(MC_READY_STAY, l)) / MC_READY_STAY;
}
static void mc_sync_stage_props(McState *st, HgGfx *g) {
    if (st->kind == 1) {
        int n = mc_rec_rows(st->flags); float step = MC_ROW_H + MC_ROW_GAP;
        for (int i = 0; i < n; i++) st->row_a[i] = cap_stage_row_alpha(&st->stage, i, MC_PANEL_W, MC_HDR_H + i * step, MC_ROW_H);
    } else if (st->kind == 2) {
        bool rules = false; st->offer_a = cap_stage_offer_page(&st->stage, &rules); st->offer_rules = rules;
        float dh = 0; mc_compute_size(g, 2, rules, st->flags, st->el_base, st->title, st->sub, &st->offer_pw, &dh);
    }
}
static int mc_want_tier(const McState *st) {
    if (!st->kind) return 0; if (st->moving || st->thr.gliding || st->exiting || st->hov_exit_at > 0) return 3;
    if (st->kind == 1 && (((st->flags & MC_F_PAUSED) ? 0.0f : st->level) >= HEX_WAVE_FLOOR || st->wave.presence > 0.001f)) return 2;
    if ((st->kind == 3 && st->cd_base > 0 && st->cd_rem > 0.0) || (st->kind == 5 && st->stay_run && st->stay_past < 1.0)) return 1;
    return 0;
}
static void mc_sync_timer(void) {
    if (!g_mc_hwnd) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_mc_test_headless) { g_mc.tier = mc_want_tier(&g_mc); return; }
#endif
    int t = mc_want_tier(&g_mc);
    if (t == g_mc.tier) return;
    g_mc.tier = t;
    if (!t) { KillTimer(g_mc_hwnd, MC_TMR); g_mc.last_tick = 0; return; } SetTimer(g_mc_hwnd, MC_TMR, t == 3 ? 8u : (t == 2 ? 16u : 33u), NULL);
}
static void mc_sync_frame(bool shrink, const RECT *forced_wa) {
    if (g_mc.dragging || g_mc.thr.gliding) return;
    float sc = g_mc.dpi / 96.0f; RECT wa;
    if (forced_wa) wa = *forced_wa;
    else {
        POINT pt = g_mc.visible ? (POINT){ g_mc.win_x + (int)((g_mc.bw + MC_PAD_L + MC_PAD_R) * sc * 0.5f),
                                           g_mc.win_y + (int)((g_mc.bh + MC_PAD_T + MC_PAD_B) * sc * 0.5f) } : (POINT){ 0, 0 };
        hg_win_work_area(pt, &wa);
    }
    float max_w = fmaxf(160, (wa.right - wa.left) / sc - 24);
    float cw = fminf(g_mc.cw, max_w), ch = g_mc.ch, aw = fminf(ceilf(g_mc.stage.w.x), max_w), ah = ceilf(g_mc.stage.h.x);
    g_mc.bw = (!g_mc.visible || shrink) ? cw : fminf(max_w, fmaxf(g_mc.bw, fmaxf(cw, aw)));
    g_mc.bh = (!g_mc.visible || shrink) ? ch : fmaxf(g_mc.bh, fmaxf(ch, ah)); float ww = g_mc.bw + MC_PAD_L + MC_PAD_R, wh = g_mc.bh + MC_PAD_T + MC_PAD_B;
    float pw = g_mc.stage.w.x > 1 ? g_mc.stage.w.x : cw, ph = g_mc.stage.h.x > 1 ? g_mc.stage.h.x : ch;
    float px = 0, py = 0; mc_corner_px(g_mc.corner & 3u, pw * sc, ph * sc, wa, MC_MARGIN * sc, &px, &py);
    HgRect pr = mc_pill_in(ww, wh, pw, ph, g_mc.corner & 3u); g_mc.win_x = (int)lroundf(px - pr.l * sc); g_mc.win_y = (int)lroundf(py - pr.t * sc);
}
static bool mc_bg_key_eq(const McBgKey *a, const McBgKey *b) {
    return a->pw == b->pw && a->ph == b->ph && a->dpi_bits == b->dpi_bits && a->l_bits == b->l_bits &&
           a->t_bits == b->t_bits && a->r_bits == b->r_bits && a->b_bits == b->b_bits &&
           a->rad_bits == b->rad_bits && a->lift_bits == b->lift_bits && a->rt_gen == b->rt_gen &&
           a->rt == b->rt && a->dark == b->dark && a->shadow == b->shadow && a->with_rim == b->with_rim;
}
static void mc_bg_clear(McBgCache *c) {
    if (!c) return;
    hg_rel(&c->bmp);
    memset(&c->key, 0, sizeof(c->key));
}
static bool mc_rec_settled(const McState *st, float aw, float ah, float rad) {
    if (st->kind != 1 || st->moving) return false;
    if (ah <= MC_HDR_H + 2.0f) {
        float mw = MC_REST_PL + MC_IND_W + MC_GAP * 2.0f + 40.0f + mc_timer_w(st->el_shown) + MC_REST_PR;
        return ah >= MC_HDR_H - 0.01f && aw >= mw - 0.01f && rad <= MC_HDR_H * 0.5f + 0.01f;
    }
    int n = mc_rec_rows(st->flags);
    float fh = MC_HDR_H + 4.0f + n * MC_ROW_H + (n - 1) * MC_ROW_GAP + MC_PAD;
    return aw >= MC_PANEL_W - 0.01f && ah >= fh - 0.01f && rad <= MC_CARD_R + 0.01f;
}
static bool mc_render(McState *st, HgGfx *g, HgSurface *s, float ww, float wh, float dpi, bool shadow) {
    if (!st || !g || !s || !(dpi > 0.0f)) return false;
    int pw = (int)lroundf(ww * (dpi / 96.0f)), ph = (int)lroundf(wh * (dpi / 96.0f));
    if (!hg_surf_ensure(s, pw, ph) || !hg_gfx_ensure(g)) return false;
    float aw = cap_grid(st->stage.w.x), ah = cap_grid(st->stage.h.x), rad = st->stage.radius.x;
    bool can_cache = st->kind && !st->moving && aw >= 4.0f && ah >= 4.0f && fabsf(cap_stage_scale(&st->stage) - 1.0f) <= 0.0003f;
    bool settled = can_cache && mc_rec_settled(st, aw, ah, rad), built = false;
    McBgKey key = { 0 };
    if (can_cache) {
        HgRect pr = mc_pill_in(ww, wh, aw, ah, st->corner);
        float lift = cap_anim_smooth((ah - 44.0f) / 40.0f);
        key = (McBgKey){ pw, ph, hg_f32_bits(dpi), hg_f32_bits(pr.l), hg_f32_bits(pr.t), hg_f32_bits(pr.r),
                         hg_f32_bits(pr.b), hg_f32_bits(rad), hg_f32_bits(lift), g->rt_gen, g->rt,
                         st->dark, shadow, settled };
        if (!st->bg.bmp || !mc_bg_key_eq(&st->bg.key, &key)) {
            mc_bg_clear(&st->bg);
            if (!hg_gfx_begin(g, s, dpi)) return false;
            key.rt = g->rt;
            key.rt_gen = g->rt_gen;
            hg_draw_glass_pill(g, pr, rad, st->dark, shadow, lift);
            if (settled) hg_draw_glass_rim(g, pr, rad, st->dark, dpi >= 144.0f ? (96.0f / dpi) : 1.0f);
            if (!hg_gfx_end(g)) return false;
            st->bg.bmp = hg_bmp_create(g, s->bits, (UINT32)pw, (UINT32)ph);
            if (st->bg.bmp) {
                st->bg.key = key;
                st->bg.builds++;
                built = true;
            }
        }
    }
    if (!hg_gfx_begin(g, s, dpi)) {
        mc_bg_clear(&st->bg);
        return false;
    }
    key.rt = g->rt;
    key.rt_gen = g->rt_gen;
    bool hit = can_cache && st->bg.bmp && mc_bg_key_eq(&st->bg.key, &key);
    if (hit) {
        hg_bmp_draw(g, st->bg.bmp, hg_rc(0.0f, 0.0f, (float)pw * (96.0f / dpi), (float)ph * (96.0f / dpi)), 1.0f, 0u, NULL);
        if (!built) st->bg.hits++;
    } else if (st->bg.bmp && (st->bg.key.rt != g->rt || st->bg.key.rt_gen != g->rt_gen)) {
        mc_bg_clear(&st->bg);
    }
    mc_draw_ex(st, g, ww, wh, dpi, shadow, hit, settled);
    if (hg_gfx_end(g)) return true;
    mc_bg_clear(&st->bg);
    return false;
}
static void mc_present(void) {
    if (!g_mc_hwnd || !g_mc.kind) return;
    float ww = g_mc.bw + MC_PAD_L + MC_PAD_R, wh = g_mc.bh + MC_PAD_T + MC_PAD_B;
    if (!mc_render(&g_mc, &g_mc_gfx, &g_mc_surf, ww, wh, g_mc.dpi, true)) return;
    BYTE a = (BYTE)lroundf(hg_clampf(g_mc.stage.presence.x, 0, 1) * 255.0f);
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_mc_test_headless) {
        SetWindowPos(g_mc_hwnd, HWND_TOPMOST, g_mc.win_x, g_mc.win_y, g_mc_surf.w, g_mc_surf.h, SWP_NOACTIVATE);
        return;
    }
#endif
    hg_surf_present_layered(g_mc_hwnd, &g_mc_surf, g_mc.win_x, g_mc.win_y, a);
    if (!g_mc.visible) { ShowWindow(g_mc_hwnd, SW_SHOWNOACTIVATE); g_mc.visible = true; }
}
static void mc_finish_exit(void) {
    mc_bg_clear(&g_mc.bg);
    g_mc.exiting = g_mc.moving = g_mc.expanded = g_mc.pinned = g_mc.el_ok = g_mc.cd_ok = g_mc.stay_run = g_mc.visible = false;
    g_mc.kind = g_mc.flags = 0; g_mc.hov_exit_at = 0; g_mc.dragging = g_mc.moved = false; g_mc.hov_tag = g_mc.prs_tag = 0;
    cap_stage_reset(&g_mc.stage); cap_throw_reset(&g_mc.thr);
    if (g_mc_hwnd) ShowWindow(g_mc_hwnd, SW_HIDE);
    mc_sync_timer();
}
static void mc_destroy_ui(void) {
    mc_finish_exit(); AcquireSRWLockExclusive(&g_mc_seq_lock); HWND h = g_mc_hwnd; g_mc_hwnd = NULL; g_mc_tid = 0; ReleaseSRWLockExclusive(&g_mc_seq_lock);
    if (h) { KillTimer(h, MC_TMR); DestroyWindow(h); }
    g_mc.tier = 0; free(g_mc.title); free(g_mc.sub); free(g_mc.url); g_mc.title = g_mc.sub = g_mc.url = NULL;
    hg_surf_free(&g_mc_surf); hg_gfx_free(&g_mc_gfx);
}
static void mc_set_expanded(bool exp) {
    if (g_mc.exiting || g_mc.expanded == exp) return;
    g_mc.expanded = exp; g_mc.hov_exit_at = 0;
    mc_compute_size(&g_mc_gfx, g_mc.kind, exp, g_mc.flags, g_mc.el_shown, g_mc.title, g_mc.sub, &g_mc.cw, &g_mc.ch);
    g_mc.moving = true; mc_sync_frame(false, NULL); mc_sync_timer(); mc_present();
}
static void mc_tick(double now, float dt) {
    if (!g_mc.kind) { mc_sync_timer(); return; }
    if (g_mc.hov_exit_at > 0 && now >= g_mc.hov_exit_at) {
        g_mc.hov_exit_at = 0;
        if (!g_mc.inside && !g_mc.pinned && g_mc.kind == 1 && g_mc.expanded) mc_set_expanded(false);
    }
    bool was = g_mc.moving, rm = hg_reduce_motion(); float tw = g_mc.exiting ? g_mc.stage.w.to : g_mc.cw, th = g_mc.exiting ? g_mc.stage.h.to : g_mc.ch;
    float tr = g_mc.exiting ? g_mc.stage.radius.to : mc_rad_for(g_mc.kind, g_mc.expanded);
    float tfw = g_mc.exiting ? g_mc.stage.field_w.to : mc_field_w(g_mc.kind, g_mc.cw, mc_cur_el(&g_mc, now));
    int vr = g_mc.exiting ? g_mc.stage.prev_rows : ((g_mc.kind == 1 && g_mc.expanded) ? mc_rec_rows(g_mc.flags) : 0);
    bool orl = g_mc.exiting ? (g_mc.stage.offer_t.to > 0.5f) : (g_mc.kind == 2 && g_mc.expanded);
    g_mc.moving = cap_stage_step(&g_mc.stage, dt, tw, th, tr, tfw, g_mc.exiting ? 0 : 1, vr, orl, rm); mc_sync_stage_props(&g_mc, &g_mc_gfx);
    if (g_mc.exiting && !g_mc.moving && g_mc.stage.presence.x <= 0.005f) { mc_finish_exit(); return; } bool dirty = g_mc.moving || was;
    if (g_mc.kind == 1) {
        uint64_t el = mc_cur_el(&g_mc, now);
        if (el != g_mc.el_shown) {
            g_mc.el_shown = el; dirty = true; float nw, nh; mc_compute_size(&g_mc_gfx, 1, g_mc.expanded, g_mc.flags, el, g_mc.title, g_mc.sub, &nw, &nh);
            if (fabsf(nw - g_mc.cw) > 0.1f) { g_mc.cw = nw; g_mc.ch = nh; g_mc.moving = true; mc_sync_frame(false, NULL); }
        }
        if (hex_wave_step(&g_mc.wave, (g_mc.flags & MC_F_PAUSED) ? 0 : g_mc.level, dt, g_mc.stage.field_w.x, (g_mc.corner & 1u) != 0)) dirty = true;
    } else if (g_mc.kind == 3) { g_mc.cd_rem = mc_cur_cd(&g_mc, now); dirty = true; }
    else if (g_mc.kind == 5) { g_mc.stay_past = mc_cur_stay(&g_mc, now); dirty = true; }
    if (g_mc.thr.gliding) {
        float sc = g_mc.dpi / 96.0f;
        mc_corner_px(g_mc.thr.target_corner, g_mc.stage.w.x * sc, g_mc.stage.h.x * sc, g_mc.glide_wa, MC_MARGIN * sc, &g_mc.thr.tx, &g_mc.thr.ty);
        bool still = cap_throw_step_glide(&g_mc.thr, dt);
        HgRect pr = mc_pill_in(g_mc.bw + MC_PAD_L + MC_PAD_R, g_mc.bh + MC_PAD_T + MC_PAD_B, g_mc.stage.w.x, g_mc.stage.h.x, g_mc.corner);
        g_mc.win_x = (int)lroundf(g_mc.thr.x - pr.l * sc); g_mc.win_y = (int)lroundf(g_mc.thr.y - pr.t * sc); dirty = true;
        if (!still) {
            uint64_t nc = g_mc.thr.target_corner & 3u; bool ch = (nc != g_mc.corner); g_mc.corner = nc;
            mc_sync_frame(!g_mc.moving, &g_mc.glide_wa); if (ch) mc_push_action((uint32_t)(100u + nc));
        }
    } else if (!g_mc.moving && was) mc_sync_frame(true, NULL);
    if (dirty) mc_present();
    mc_sync_timer();
}
static void mc_on_action(uint32_t tag) {
    if (g_mc.exiting || !tag) return;
    if (g_mc.kind == 2 && tag == MC_TAG_OFFER_MORE) { mc_set_expanded(true); mc_push_action(tag); return; }
    if (g_mc.kind == 2 && tag == MC_TAG_OFFER_CANCEL) { mc_set_expanded(false); mc_push_action(tag); return; } mc_push_action(tag);
}
static void mc_hover_changed(bool in) {
    if (g_mc.exiting) return;
    if (g_mc.kind == 1 && !g_mc.dragging) {
        if (in) mc_set_expanded(true);
        else if (!g_mc.pinned && g_mc.expanded) {
            if (g_mc.in_target && fabsf(g_mc.stage.h.x - g_mc.ch) > 2) { g_mc.hov_exit_at = hg_now_sec() + 0.08; mc_sync_timer(); }
            else mc_set_expanded(false);
        }
    } else if (g_mc.kind == 5) {
        double now = hg_now_sec();
        if (in && g_mc.stay_run) { g_mc.stay_left = fmax(0.0, g_mc.stay_left - fmax(0.0, now - g_mc.stay_t0)); g_mc.stay_run = false; }
        else if (!in && !g_mc.stay_run) { g_mc.stay_t0 = now; g_mc.stay_run = true; }
        g_mc.stay_past = mc_cur_stay(&g_mc, now); mc_present(); mc_sync_timer();
    }
}
static void mc_apply_on_ui(uint64_t seq, uint64_t kind, uint64_t corner, uint64_t flags, uint64_t el,
                           uint64_t cd, float level, const wchar_t *t, const wchar_t *s, const wchar_t *u);
static LRESULT CALLBACK mc_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    float sc = g_mc.dpi > 0 ? (g_mc.dpi / 96.0f) : 1.0f, ww = g_mc.bw + MC_PAD_L + MC_PAD_R, wh = g_mc.bh + MC_PAD_T + MC_PAD_B;
    switch (msg) {
    case WM_MOUSEACTIVATE: return MA_NOACTIVATE;
    case WM_NCHITTEST: {
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        HgRect pr = mc_pill_in(ww, wh, g_mc.stage.w.x, g_mc.stage.h.x, g_mc.corner);
        return hg_pt_in(pr, pt.x / sc, pt.y / sc) ? HTCLIENT : HTTRANSPARENT;
    }
    case WM_TIMER:
        if (wp == MC_TMR) {
            double now = hg_now_sec(), dt = g_mc.last_tick > 0 ? fmin(0.1, fmax(1.0 / 240.0, now - g_mc.last_tick)) : 0.008;
            g_mc.last_tick = now; mc_tick(now, (float)dt);
        }
        return 0;
    case WM_MOUSEMOVE: {
        if (!g_mc.tracking) { TRACKMOUSEEVENT tm = { sizeof(tm), TME_LEAVE, hwnd, 0 }; TrackMouseEvent(&tm); g_mc.tracking = true; }
        POINT ms; GetCursorPos(&ms);
        if (g_mc.dragging) {
            int dx = ms.x - g_mc.down_ms.x, dy = ms.y - g_mc.down_ms.y;
            if (!g_mc.moved && abs(dx) + abs(dy) > 3) g_mc.moved = true;
            if (g_mc.moved) {
                HgRect pr = mc_pill_in(ww, wh, g_mc.stage.w.x, g_mc.stage.h.x, g_mc.corner);
                float px = g_mc.down_win.x + dx + pr.l * sc, py = g_mc.down_win.y + dy + pr.t * sc; RECT wa; hg_win_work_area(ms, &wa);
                mc_clamp_pill(&px, &py, g_mc.stage.w.x * sc, g_mc.stage.h.x * sc, wa, 4 * sc);
                g_mc.win_x = (int)lroundf(px - pr.l * sc); g_mc.win_y = (int)lroundf(py - pr.t * sc);
                SetWindowPos(hwnd, HWND_TOPMOST, g_mc.win_x, g_mc.win_y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                cap_throw_sample(&g_mc.thr, hg_now_sec(), px, py);
            }
            return 0;
        }
        float x = GET_X_LPARAM(lp) / sc, y = GET_Y_LPARAM(lp) / sc;
        if (g_mc.prs_tag && hypotf((float)(ms.x - g_mc.down_ms.x), (float)(ms.y - g_mc.down_ms.y)) > 4) g_mc.moved = true;
        bool in = hg_pt_in(mc_pill_in(ww, wh, g_mc.stage.w.x, g_mc.stage.h.x, g_mc.corner), x, y);
        g_mc.in_target = hg_pt_in(mc_pill_in(ww, wh, g_mc.cw, g_mc.ch, g_mc.corner), x, y); uint32_t ht = in ? mc_hit_at(&g_mc, x, y) : 0;
        if (ht != g_mc.hov_tag) { g_mc.hov_tag = ht; mc_present(); }
        if (in != g_mc.inside) { g_mc.inside = in; mc_hover_changed(in); } return 0;
    }
    case WM_MOUSELEAVE:
        g_mc.tracking = g_mc.in_target = false;
        if (g_mc.hov_tag) { g_mc.hov_tag = 0; mc_present(); }
        if (g_mc.inside) { g_mc.inside = false; mc_hover_changed(false); } return 0;
    case WM_LBUTTONDOWN: {
        float x = GET_X_LPARAM(lp) / sc, y = GET_Y_LPARAM(lp) / sc; HgRect pr = mc_pill_in(ww, wh, g_mc.stage.w.x, g_mc.stage.h.x, g_mc.corner);
        if (!hg_pt_in(pr, x, y)) return 0;
        GetCursorPos(&g_mc.down_ms); g_mc.moved = false; SetCapture(hwnd); uint32_t ht = mc_hit_at(&g_mc, x, y);
        if (ht) { g_mc.prs_tag = ht; g_mc.dragging = false; mc_present(); return 0; }
        g_mc.down_win = (POINT){ g_mc.win_x, g_mc.win_y }; g_mc.dragging = true; g_mc.hov_exit_at = 0;
        cap_throw_press(&g_mc.thr, hg_now_sec(), g_mc.win_x + pr.l * sc, g_mc.win_y + pr.t * sc); return 0;
    }
    case WM_LBUTTONUP: {
        uint32_t tag = g_mc.prs_tag; bool was_drag = g_mc.dragging, sw = g_mc.moved;
        g_mc.prs_tag = 0; g_mc.dragging = g_mc.moved = false;
        if (GetCapture() == hwnd) ReleaseCapture();
        float x = GET_X_LPARAM(lp) / sc, y = GET_Y_LPARAM(lp) / sc;
        if (tag) {
            mc_present();
            if (!sw && mc_hit_at(&g_mc, x, y) == tag) mc_on_action(tag);
            return 0;
        }
        if (!was_drag) return 0;
        if (!sw) { if (g_mc.kind == 1) { g_mc.pinned = !g_mc.expanded; mc_set_expanded(g_mc.pinned); } return 0; }
        float vx = 0, vy = 0, cdx = 0, cdy = 0; cap_throw_velocity(&g_mc.thr, &vx, &vy); cap_throw_coast(vx, vy, &cdx, &cdy);
        HgRect pr = mc_pill_in(ww, wh, g_mc.stage.w.x, g_mc.stage.h.x, g_mc.corner);
        float px = g_mc.win_x + pr.l * sc, py = g_mc.win_y + pr.t * sc, pw = g_mc.stage.w.x * sc, ph = g_mc.stage.h.x * sc;
        POINT pred = { (LONG)(px + pw * 0.5f + cdx), (LONG)(py + ph * 0.5f + cdy) }; RECT wa; hg_win_work_area(pred, &wa);
        uint64_t bc = 0; float bd = 1e30f, bx = px, by = py;
        for (uint64_t i = 0; i < 4; i++) {
            float ox, oy; mc_corner_px(i, pw, ph, wa, MC_MARGIN * sc, &ox, &oy);
            float dx = ox + pw * 0.5f - pred.x, dy = oy + ph * 0.5f - pred.y, d = dx * dx + dy * dy;
            if (d < bd) { bd = d; bc = i; bx = ox; by = oy; }
        }
        if (hg_reduce_motion()) { bool ch = (bc != g_mc.corner); g_mc.corner = bc; mc_sync_frame(!g_mc.moving, &wa); mc_present(); if (ch) mc_push_action((uint32_t)(100u + bc)); }
        else { g_mc.glide_wa = wa; cap_throw_start_glide(&g_mc.thr, px, py, vx, vy, bx, by, bc); mc_sync_timer(); } return 0;
    }
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (g_mc.prs_tag || g_mc.dragging)) { g_mc.prs_tag = 0; g_mc.dragging = g_mc.moved = false; mc_present(); }
        return 0;
    case WM_SETCURSOR: if (LOWORD(lp) == HTCLIENT) { SetCursor(LoadCursorW(NULL, g_mc.dragging ? IDC_SIZEALL : (g_mc.hov_tag ? IDC_HAND : IDC_ARROW))); return TRUE; } break;
    case WM_DPICHANGED: g_mc.dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96); mc_sync_frame(!g_mc.moving, NULL); mc_present(); return 0;
    case WM_SETTINGCHANGE: if (lp && !wcscmp((const wchar_t *)lp, L"ImmersiveColorSet")) { g_mc.dark = hx_win_apps_use_dark_theme(); mc_present(); } return 0;
    case MC_WM_UPD: {
        McUpdMsg *m = (McUpdMsg *)lp;
        if (m) { mc_apply_on_ui(m->seq, m->kind, m->corner, m->flags, m->elapsed, m->countdown, m->level, m->t, m->s, m->u); free(m->t); free(m->s); free(m->u); free(m); }
        return 0;
    }
    case MC_WM_CLOSE: {
        AcquireSRWLockShared(&g_mc_seq_lock); bool cur = ((uint64_t)wp >= g_mc_seq); ReleaseSRWLockShared(&g_mc_seq_lock);
        if (cur) { mc_destroy_ui(); if ((uint64_t)wp > g_mc_applied_cseq) g_mc_applied_cseq = (uint64_t)wp; } return 0;
    }
    case WM_CLOSE: mc_destroy_ui(); return 0;
    case WM_NCDESTROY: {
        RemovePropW(hwnd, L"NonRudeHWND");
        bool owned = false; AcquireSRWLockExclusive(&g_mc_seq_lock);
        if (g_mc_hwnd == hwnd) { g_mc_hwnd = NULL; g_mc_tid = 0; owned = true; }
        ReleaseSRWLockExclusive(&g_mc_seq_lock);
        if (owned) {
            mc_finish_exit(); g_mc.inside = g_mc.in_target = g_mc.tracking = false; g_mc.tier = 0;
            free(g_mc.title); free(g_mc.sub); free(g_mc.url); g_mc.title = g_mc.sub = g_mc.url = NULL;
            hg_surf_free(&g_mc_surf); hg_gfx_free(&g_mc_gfx);
        }
        break;
    }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}
static void mc_apply_on_ui(uint64_t seq, uint64_t kind, uint64_t corner, uint64_t flags, uint64_t el,
                           uint64_t cd, float level, const wchar_t *t, const wchar_t *s, const wchar_t *u) {
    AcquireSRWLockShared(&g_mc_seq_lock); uint64_t latest = g_mc_seq, cs = g_mc_cseq; ReleaseSRWLockShared(&g_mc_seq_lock);
    if (seq < latest) return;
    if (cs > g_mc_applied_cseq) { mc_destroy_ui(); g_mc_applied_cseq = cs; if (cs > seq) return; } if (kind > 6) kind = 0;
    if (!kind) {
        g_mc.dragging = g_mc.inside = g_mc.in_target = false; g_mc.hov_exit_at = 0; cap_throw_reset(&g_mc.thr);
        if (!g_mc.kind) return;
        if (!g_mc.visible) { mc_finish_exit(); return; } g_mc.exiting = g_mc.moving = true; mc_sync_timer(); return;
    }
    hx_win_init_once();
    if (!g_mc_cls_reg) {
        WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = mc_wnd_proc, .hInstance = GetModuleHandleW(NULL), .lpszClassName = MC_CLASS };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_mc_cls_reg = true;
    }
    if (!g_mc_hwnd) {
        HWND h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, MC_CLASS,
                                 L"Blood Hex Meeting Capsule", WS_POPUP, 0, 0, 160, 44, NULL, NULL, GetModuleHandleW(NULL), NULL);
        if (!h) return;
        hg_win_apply_layered(h, true); // WDA_EXCLUDEFROMCAPTURE keeps capsule out of screen shares.
        AcquireSRWLockExclusive(&g_mc_seq_lock);
        bool cur = (seq == g_mc_seq && g_mc_cseq <= seq);
        if (cur) { g_mc_hwnd = h; g_mc_tid = GetCurrentThreadId(); }
        ReleaseSRWLockExclusive(&g_mc_seq_lock);
        if (!cur) { DestroyWindow(h); return; }
        g_mc.dpi = hg_win_dpi(h); cap_stage_reset(&g_mc.stage); cap_throw_reset(&g_mc.thr);
    }
    uint64_t nc = corner & 3u, nf = (kind == 1 || kind == 5) ? (flags & MC_F_MASK) : (kind == 2 ? (flags & MC_F_OFFER_MASK) : 0u);
    float lv = !(level >= 0.0f) ? 0.0f : (level > 1.0f ? 1.0f : level); double now = hg_now_sec();
    if (!g_mc.exiting && g_mc.kind == 1 && kind == 1 && g_mc.corner == nc && g_mc.flags == nf && g_mc.el_ok &&
        !wcscmp(mc_s(t), mc_s(g_mc.title)) && !wcscmp(mc_s(s), mc_s(g_mc.sub)) && !wcscmp(mc_s(u), mc_s(g_mc.url))) {
        g_mc.level = lv;
        if (el != g_mc.el_base) {
            bool wch = mc_timer_w(g_mc.el_base) != mc_timer_w(el); g_mc.el_base = g_mc.el_shown = el; g_mc.el_t0 = now;
            if (wch) { mc_compute_size(&g_mc_gfx, 1, g_mc.expanded, nf, el, t, s, &g_mc.cw, &g_mc.ch); g_mc.moving = true; mc_sync_frame(false, NULL); }
            mc_present();
        }
        mc_sync_timer(); return;
    }
    bool was_hidden = (!g_mc.kind || !g_mc.stage.initialized), kch = (g_mc.kind != kind) || g_mc.exiting;
    g_mc.exiting = false; g_mc.hov_exit_at = 0; g_mc.dark = hx_win_apps_use_dark_theme();
    if (kch || (kind == 2 && wcscmp(mc_s(t), mc_s(g_mc.title)) != 0)) {
        if (!kch && kind == 2 && g_mc.expanded) mc_push_action(MC_TAG_OFFER_CANCEL);
        g_mc.expanded = g_mc.pinned = g_mc.dragging = g_mc.moved = false; g_mc.hov_tag = g_mc.prs_tag = 0; cap_throw_reset(&g_mc.thr);
        if (kind == 1) hex_wave_reset(&g_mc.wave, MC_FIELD_REST, (nc & 1u) != 0);
        if (kind == 5) { g_mc.stay_left = MC_READY_STAY; g_mc.stay_t0 = now; g_mc.stay_run = true; }
    }
    g_mc.kind = kind; g_mc.corner = nc; g_mc.flags = nf; g_mc.level = lv;
    if (kch || !g_mc.el_ok || el != g_mc.el_base) { g_mc.el_base = el; g_mc.el_t0 = now; g_mc.el_ok = true; }
    if (kch || !g_mc.cd_ok || cd != g_mc.cd_base) { g_mc.cd_base = cd; g_mc.cd_t0 = now; g_mc.cd_ok = true; }
    g_mc.el_shown = mc_cur_el(&g_mc, now); g_mc.cd_rem = mc_cur_cd(&g_mc, now); g_mc.stay_past = kind == 5 ? mc_cur_stay(&g_mc, now) : 0;
    mc_set_str(&g_mc.title, t); mc_set_str(&g_mc.sub, s); mc_set_str(&g_mc.url, u);
    mc_compute_size(&g_mc_gfx, kind, g_mc.expanded, nf, g_mc.el_shown, t, s, &g_mc.cw, &g_mc.ch);
    if (was_hidden) {
        cap_stage_begin_enter(&g_mc.stage, g_mc.cw, g_mc.ch, mc_rad_for(kind, g_mc.expanded), mc_field_w(kind, g_mc.cw, g_mc.el_shown),
                              (kind == 1 && g_mc.expanded) ? mc_rec_rows(nf) : 0, kind == 2 && g_mc.expanded, hg_reduce_motion());
    }
    g_mc.moving = true; mc_sync_stage_props(&g_mc, &g_mc_gfx); mc_sync_frame(was_hidden, NULL); mc_present(); mc_sync_timer();
}

// ---- Exported C ABI (exact 3 symbols) ----
uint64_t hex_mac_meeting_capsule_update(uint64_t kind, uint64_t corner, uint64_t flags, uint64_t elapsed_sec,
                                        uint64_t countdown_sec, float level, const uint8_t *title, uint64_t title_len,
                                        const uint8_t *subtitle, uint64_t subtitle_len, const uint8_t *url, uint64_t url_len) {
    wchar_t *t = mc_wstr(title, title_len), *s = mc_wstr(subtitle, subtitle_len), *u = mc_wstr(url, url_len);
    AcquireSRWLockExclusive(&g_mc_seq_lock); uint64_t seq = ++g_mc_seq; HWND h = g_mc_hwnd; DWORD tid = g_mc_tid; ReleaseSRWLockExclusive(&g_mc_seq_lock);
    if (h && tid && tid != GetCurrentThreadId()) {
        McUpdMsg *m = (McUpdMsg *)calloc(1, sizeof(*m));
        if (!m) { free(t); free(s); free(u); return 0; } *m = (McUpdMsg){ seq, kind, corner, flags, elapsed_sec, countdown_sec, level, t, s, u };
        if (!PostMessageW(h, MC_WM_UPD, 0, (LPARAM)m)) { free(t); free(s); free(u); free(m); return 0; } return 1;
    }
    mc_apply_on_ui(seq, kind, corner, flags, elapsed_sec, countdown_sec, level, t, s, u); free(t); free(s); free(u); return 1;
}
uint64_t hex_mac_meeting_capsule_poll(void) {
    uint64_t out = 0; AcquireSRWLockExclusive(&g_mc_ring_lock);
    if (g_mc_rw != g_mc_rr) { out = g_mc_ring[g_mc_rr % MC_RING_CAP]; g_mc_rr++; } ReleaseSRWLockExclusive(&g_mc_ring_lock); return out;
}
uint64_t hex_mac_meeting_capsule_close(void) {
    AcquireSRWLockExclusive(&g_mc_seq_lock); uint64_t seq = ++g_mc_seq; g_mc_cseq = seq; HWND h = g_mc_hwnd; DWORD tid = g_mc_tid; ReleaseSRWLockExclusive(&g_mc_seq_lock);
    if (!h) return 1;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(h, MC_WM_CLOSE, (WPARAM)seq, 0); return 1; }
    mc_destroy_ui(); if (seq > g_mc_applied_cseq) g_mc_applied_cseq = seq; return 1;
}
