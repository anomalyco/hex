// Header-only C11 drawing, metering, and hit-testing for the Windows 11 Recording HUD.
// Mirrors mac/rec_hud_views.h, mac/rec_hud_menus.h, and the voice meter in mac/hex_glass_tokens.h.
// Pass g == NULL (with a valid mg for text measurement) to populate hit boxes without painting.
#ifndef HEX_REC_HUD_WIN_DRAW_H
#define HEX_REC_HUD_WIN_DRAW_H

#include "glass_win.h"
#include <stdio.h>

// ---- Public FFI enums & bitmask (matches mac/rec_hud_views.h & src/capture/actions.blood) ----
enum {
    RH_KIND_HIDDEN = 0, RH_KIND_PROMPT = 1, RH_KIND_SETUP = 2,
    RH_KIND_LIVE = 3, RH_KIND_PROCESSING = 4, RH_KIND_SELECTION = 5,
};
enum { RH_MODE_AREA = 0, RH_MODE_WINDOW = 1, RH_MODE_SCREEN = 2 };
enum {
    RH_FLAG_MIC_ON = 1u << 0, RH_FLAG_SYS_ON = 1u << 1, RH_FLAG_CAM_ON = 1u << 2,
    RH_FLAG_CLICKS_ON = 1u << 3, RH_FLAG_KEYS_ON = 1u << 4, RH_FLAG_ANNOT_ON = 1u << 5,
    RH_FLAG_HEVC = 1u << 6, RH_FLAG_RECORD_2X = 1u << 7, RH_FLAG_DISCARD_CONFIRM = 1u << 8,
    RH_FLAG_QUALITY_SHIFT = 9, RH_FLAG_QUALITY_MASK = 3u << 9,
    RH_FLAG_CAM_FRAME_SHIFT = 11, RH_FLAG_CAM_FRAME_MASK = 3u << 11,
    RH_FLAG_SHOW_KEYS_TILE = 1u << 13, RH_FLAG_CAM_UNAVAILABLE = 1u << 14,
    RH_FLAG_MIC_UNAVAIL = 1u << 15, RH_FLAG_SYS_UNAVAIL = 1u << 16,
    RH_FLAG_HIDE_CLICKS_TILE = 1u << 18,
};
enum {
    RH_ACT_NONE = 0, RH_ACT_STOP = 1, RH_ACT_DISCARD = 2, RH_ACT_TOGGLE_MIC = 3,
    RH_ACT_TOGGLE_SYS = 4, RH_ACT_TOGGLE_CAM = 5, RH_ACT_TOGGLE_ANNOT = 6,
    RH_ACT_START_RECORD = 7, RH_ACT_CANCEL = 8, RH_ACT_SET_MODE = 9, RH_ACT_SET_FPS = 10,
    RH_ACT_SET_MAX_H = 11, RH_ACT_TOGGLE_HEVC = 12, RH_ACT_TOGGLE_2X = 13,
    RH_ACT_TOGGLE_CLICKS = 14, RH_ACT_TOGGLE_KEYS = 15, RH_ACT_SET_CAM_FRAME = 16,
    RH_ACT_RESTORE_DEFAULTS = 17, RH_ACT_SET_QUALITY = 18, RH_ACT_SELECT_MIC = 19,
    RH_ACT_SELECT_CAM = 20,
};
enum {
    RH_HIT_NONE = 0, RH_HIT_MODE_0 = 100, RH_HIT_MODE_1 = 101, RH_HIT_MODE_2 = 102,
    RH_HIT_TILE_MIC = 110, RH_HIT_TILE_SYS = 111, RH_HIT_TILE_CAM = 112,
    RH_HIT_TILE_CLICKS = 113, RH_HIT_TILE_KEYS = 114, RH_HIT_TILE_OPTIONS = 115,
    RH_HIT_ARROW_MIC = 120, RH_HIT_ARROW_CAM = 121, RH_HIT_RECORD = 130,
    RH_HIT_LIVE_STOP = 200, RH_HIT_LIVE_MIC = 201, RH_HIT_LIVE_SYS = 202,
    RH_HIT_LIVE_CAM = 203, RH_HIT_LIVE_ANNOT = 204, RH_HIT_LIVE_ASK_DISCARD = 205,
    RH_HIT_LIVE_DISCARD = 206, RH_HIT_LIVE_KEEP = 207, RH_HIT_LIVE_GRIP = 208,
    RH_HIT_MENU_SHELL = 300, RH_HIT_PANEL_SHELL = 400, RH_HIT_MENU_ITEM_BASE = 1000,
};
enum { RH_MENU_NONE = 0, RH_MENU_MIC = 1, RH_MENU_CAM = 2, RH_MENU_OPTIONS = 3 };
enum { RH_PAGE_ROOT = 0, RH_PAGE_SIZE = 1, RH_PAGE_RATE = 2, RH_PAGE_CODEC = 3, RH_PAGE_QUALITY = 4, RH_PAGE_CAM_FRAME = 5 };
enum { RH_CTL_QUIET = 0, RH_CTL_SOFT = 1, RH_CTL_STOP = 2 };
enum { RH_PANE_PILL = 0, RH_PANE_CARD = 1, RH_PANE_MENU = 2, RH_PANE_COUNT = 3 };

// ---- Geometry (DIPs; concentric capsule corners on a 4 DIP grid) ----
static const float RH_GAP = 6.0f, RH_PAD = 12.0f, RH_POP_PAD = 6.0f, RH_ROW_GAP = 16.0f;
static const float RH_CTRL_H = 32.0f, RH_SEG_IN = 2.0f, RH_SETUP_W = 298.0f, RH_SETUP_R = 28.0f;
static const float RH_TOGGLE_D = 40.0f, RH_LABEL_H = 20.0f, RH_TOGGLE_ROW_H = 64.0f;
static const float RH_TILE_Y = 60.0f, RH_FOOT_Y = 140.0f, RH_SETUP_H = 184.0f;
static const float RH_PROMPT_H = 40.0f, RH_HANDLE_HIT = 22.0f, RH_HANDLE_DOT = 10.0f;
static const float RH_TAG_INSET = 10.0f, RH_TAG_H = 26.0f, RH_CHANNEL_W = 38.0f;
static const float RH_SETUP_SHADE = 0.26f, RH_MIN_SEL_SIDE = 32.0f;
static const float RH_LIVE_CELL = 44.0f, RH_LIVE_W = 344.0f, RH_LIVE_CLOCK_X = 48.0f, RH_LIVE_CLOCK_W = 38.0f;
static const float RH_LIVE_METER_X = 94.0f, RH_LIVE_TOOLS = 142.0f, RH_LIVE_STEP = 34.0f;
static const float RH_LIVE_BOTTOM = 28.0f, RH_LIVE_EDGE = 6.0f;
static const float RH_PROC_SPIN_R = 7.5f, RH_PROC_TEXT_X = 38.0f, RH_PROC_TRAIL = 18.0f;
static const float RH_SH_PAD_X = 28.0f, RH_SH_PAD_T = 22.0f, RH_SH_PAD_B = 36.0f;
static const float RH_MENU_GAP = 8.0f, RH_DEV_W = 244.0f, RH_OPT_W = 282.0f, RH_DEV_H = 32.0f, RH_OPT_H = 36.0f;
static const float RH_HEAD_H = 28.0f, RH_RULE_H = 13.0f, RH_INSET = 10.0f, RH_OPT_H_TOTAL = 418.0f;
static const float RH_TRACK_W = 34.0f, RH_TRACK_H = 20.0f;
#define RH_PROMPT_TEXT L"Drag to select an area to record"
#define RH_PROC_TEXT   L"Processing\u2026"

// ---- Adaptive voice meter (exact port of mac/hex_glass_tokens.h) ----
enum { RH_PAST = 128 };
static const double RH_TICK = 1.0 / 240.0, RH_RIPPLE = 0.036, RH_STALE = 0.15;
typedef struct { double room, peak, level; bool on; } RhVoice;
typedef struct { RhVoice voice; double in, age, carry; float past[RH_PAST]; int head, quiet; } RhMeter;

static inline void rh_meter_reset(RhMeter *m) { memset(m, 0, sizeof(*m)); m->quiet = RH_PAST; }
static inline double rh_db(double rms) { return 20.0 * log10((rms > 0.0 ? rms : 0.0) + 1e-6); }
static inline double rh_voice_level(double rms) { return hg_unit((rh_db(rms) + 58.0) / 40.0); }
static inline void rh_follow(double *v, double to, double tau) { *v += (to - *v) * (1.0 - exp(-RH_TICK / tau)); }
static inline void rh_voice_tick(RhVoice *v, double rms) {
    if (!v->on) *v = (RhVoice){ -55.0, -30.0, 0.0, true };
    double db = fmax(-120.0, rh_db(rms));
    rh_follow(&v->room, db, db < v->room ? 0.3 : 6.0);
    double base = fmax(v->room, -60.0), least = base + 16.0;
    rh_follow(&v->peak, db > v->peak ? db : least, db > v->peak ? 0.04 : 3.0);
    v->peak = fmax(v->peak, least);
    double low = fmax(base + 5.0, v->peak - 24.0);
    double to = hg_unit((db - low) / fmax(1.0, v->peak - low)) * (0.62 + 0.38 * rh_voice_level(rms));
    rh_follow(&v->level, to, to > v->level ? 0.035 : 0.13);
    if (to == 0.0 && v->level < 0.002) v->level = 0.0;
}
static inline void rh_meter_feed(RhMeter *m, double rms) { m->in = (isfinite(rms) && rms > 0.0) ? rms : 0.0; m->age = 0.0; }
static inline bool rh_meter_active(const RhMeter *m) { return m->in > 0.0005 || m->quiet < RH_PAST; }
static inline bool rh_meter_step(RhMeter *m, double dt) {
    m->age += dt;
    if (m->age > RH_STALE) m->in = 0.0;
    m->carry = fmin(m->carry + fmax(0.0, dt), 0.1);
    for (; m->carry >= RH_TICK; m->carry -= RH_TICK) {
        rh_voice_tick(&m->voice, m->in);
        m->head = (m->head + 1) % RH_PAST;
        m->past[m->head] = (float)m->voice.level;
        m->quiet = m->voice.level > 0.0 ? 0 : (m->quiet < RH_PAST ? m->quiet + 1 : RH_PAST);
    }
    return m->quiet < RH_PAST;
}
static inline double rh_meter_ago(const RhMeter *m, double sec) {
    double at = fmin(sec / RH_TICK, (double)(RH_PAST - 2));
    int i = (int)at, a = (m->head + RH_PAST - i) % RH_PAST, b = (a + RH_PAST - 1) % RH_PAST;
    return m->past[a] + (m->past[b] - m->past[a]) * (at - i);
}
static inline double rh_meter_bar(const RhMeter *m, int i, int n, double now, bool still) {
    double mid = (n - 1) * 0.5, off = fabs(i - mid), u = off / (mid + 1.0);
    double own = still ? 1.0 : 0.84 + 0.16 * sin(now * 2.0 * HG_PI * (1.9 + 0.37 * ((i * 5) % n) / n * 4.0) + 2.4 * i);
    double swell = still ? 0.04 : 0.045 + 0.04 * sin(now * 2.0 * HG_PI * 0.4 - 0.7 * off);
    return hg_unit(fmax(rh_meter_ago(m, off * RH_RIPPLE) * (1.0 - 0.66 * u * u) * own, swell));
}

// ---- Hit regions & view state ----
#define RH_MAX_HITS 64
#define RH_MAX_DEVS 32
typedef struct { HgRect rect; int tag; bool enabled, ptr; } RhHit;
typedef struct { RhHit items[RH_MAX_HITS]; int count; } RhHitList;
typedef struct {
    uint64_t kind, mode, flags, elapsed_ms, fps, max_height;
    RhMeter mic, sys;
    double now;
    HgRect sel_rect;
    bool dark, has_sel_rect, discard_confirm_local, reduced_motion, hide_setup_in_sel, crop_mode;
    int open_menu, options_page, hover_tag, pressed_tag, focus_tag;
} RhState;

static inline bool rh_rc_empty(HgRect r) { return r.r <= r.l || r.b <= r.t; }
static inline void rh_hits_add(RhHitList *hl, HgRect r, int tag, bool en, bool ptr) {
    if (hl && hl->count < RH_MAX_HITS) hl->items[hl->count++] = (RhHit){ r, tag, en, ptr };
}
static inline int rh_hits_test(const RhHitList *hl, float x, float y) {
    if (!hl) return RH_HIT_NONE;
    for (int i = hl->count - 1; i >= 0; i--) if (hg_pt_in(hl->items[i].rect, x, y)) return hl->items[i].tag;
    return RH_HIT_NONE;
}
static inline bool rh_hits_is_ptr(const RhHitList *hl, int tag) {
    if (!hl || tag == RH_HIT_NONE) return false;
    for (int i = hl->count - 1; i >= 0; i--) if (hl->items[i].tag == tag) return hl->items[i].enabled && hl->items[i].ptr;
    return false;
}

// ---- Colors, typography & control primitives ----
static inline HgColor rh_ink(bool dark, float a) { return dark ? hg_gray(255, a) : hg_rgba(HG_SMOKE, a); }
static inline HgColor rh_mix(uint32_t h0, float a0, uint32_t h1, float a1, float t) { return hg_mix_col(h0, a0, h1, a1, t); }
static inline float rh_tw(HgGfx *g, const wchar_t *s, float sz, UINT32 wt, int flags) {
    float w = 0.0f; hg_measure_text(g, s, sz, wt, 0.0f, flags, 0.0f, &w, NULL); return ceilf(w);
}
static inline void rh_draw_ctl(HgGfx *g, HgRect r, float rad, int kind, bool hov, bool prs, bool on, bool dark) {
    if (!g) return;
    HgColor c;
    if (kind == RH_CTL_STOP) {
        c = prs ? hg_rgba(0xC4261Eu, 1.0f) : (hov ? rh_mix(HG_RED, 1.0f, 0xFF6A60u, 1.0f, 0.55f) : hg_rgba(HG_RED, 1.0f));
    } else {
        float a = (kind == RH_CTL_SOFT ? 0.12f : 0.0f) + (on ? HG_ON : 0.0f) + (prs ? HG_PRESS : (hov ? HG_HOVER : 0.0f));
        if (a < 0.004f) return;
        c = rh_ink(dark, dark ? fminf(a, 0.42f) : fminf(a * 0.62f, 0.28f));
    }
    hg_fill_rrect(g, r, rad, c);
}
static inline void rh_control(HgGfx *g, const RhState *st, RhHitList *hl, HgRect r, float rad, int kind, int tag, bool on, bool en) {
    rh_hits_add(hl, r, tag, en, en);
    if (!g) return;
    rh_draw_ctl(g, r, rad, kind, en && st->hover_tag == tag, en && st->pressed_tag == tag, en && on, st->dark);
    if (st->focus_tag == tag) hg_stroke_rrect(g, hg_inset(r, -2.0f, -2.0f), rad + 2.0f, 2.0f, hg_rgba(HG_BLUE, 1.0f));
}
static inline void rh_draw_switch(HgGfx *g, HgRect r, bool on, bool dark) {
    float h = hg_rh(r), kr = h * 0.5f - 2.0f, cy = (r.t + r.b) * 0.5f, kx = on ? (r.r - 2.0f - kr) : (r.l + 2.0f + kr);
    hg_fill_rrect(g, r, h * 0.5f, on ? hg_rgba(dark ? HG_GREEN : 0x34C759u, 1.0f) : (dark ? hg_gray(255, 0.22f) : hg_gray(0, 0.16f)));
    HgRect knob = hg_rc(kx - kr, cy - kr, kr * 2.0f, kr * 2.0f);
    hg_draw_shadow_rrect(g, knob, kr, 2.5f, 0.8f, 0.30f);
    hg_fill_rrect(g, knob, kr, hg_gray(255, 1.0f));
}
static inline void rh_draw_meter(HgGfx *g, float x, float mid_y, float tall, int n, float wide, float step,
                                 const RhMeter *m, double now, bool still, bool dark, bool muted) {
    for (int i = 0; i < n; i++) {
        double v = muted ? 0.0 : rh_meter_bar(m, i, n, now, still);
        float h = wide + (tall - wide) * (float)v;
        float a = muted ? 0.24f : (0.42f + 0.55f * (float)hg_unit(v * 3.2 - 0.25));
        hg_fill_rrect(g, hg_rc(x + step * (float)i, mid_y - h * 0.5f, wide, h), wide * 0.5f, rh_ink(dark, a));
    }
}
static inline void rh_draw_plate(HgGfx *g, HgRect r, float rad, float hair) { hg_draw_plate(g, r, rad, hair); }
static inline void rh_draw_handle(HgGfx *g, float cx, float cy, float side) {
    HgRect r = hg_rc(cx - side * 0.5f, cy - side * 0.5f, side, side);
    hg_draw_shadow_rrect(g, r, side * 0.5f, 3.0f, 0.8f, 0.42f);
    hg_fill_rrect(g, r, side * 0.5f, hg_gray(255, 1.0f));
    hg_stroke_rrect(g, hg_inset(r, 0.25f, 0.25f), side * 0.5f, 0.75f, hg_gray(0, 0.38f));
}

// ---- Vector icons (paired with Segoe Fluent Icons) ----
static inline void rh_ico_chevron(HgGfx *g, float cx, float cy, float sz, int dir, float lw, HgColor c) {
    HgPt p[3];
    if (dir == 0) { p[0] = (HgPt){ cx - sz, cy - sz * 0.45f }; p[1] = (HgPt){ cx, cy + sz * 0.55f }; p[2] = (HgPt){ cx + sz, cy - sz * 0.45f }; }
    else if (dir == 1) { p[0] = (HgPt){ cx + sz * 0.45f, cy - sz }; p[1] = (HgPt){ cx - sz * 0.55f, cy }; p[2] = (HgPt){ cx + sz * 0.45f, cy + sz }; }
    else { p[0] = (HgPt){ cx - sz * 0.45f, cy - sz }; p[1] = (HgPt){ cx + sz * 0.55f, cy }; p[2] = (HgPt){ cx - sz * 0.45f, cy + sz }; }
    hg_draw_path(g, p, 3, false, lw, c);
}
static inline void rh_ico_check(HgGfx *g, float cx, float cy, float sz, HgColor c) {
    HgPt p[3] = { { cx - sz, cy + sz * 0.05f }, { cx - sz * 0.25f, cy + sz * 0.78f }, { cx + sz, cy - sz * 0.65f } };
    hg_draw_path(g, p, 3, false, 1.5f, c);
}
static inline void rh_ico_dashed_rect(HgGfx *g, float cx, float cy, float w, float h, float lw, HgColor c) {
    float l = cx - w * 0.5f, r = cx + w * 0.5f, t = cy - h * 0.5f, b = cy + h * 0.5f, k = 2.8f;
    HgPt c0[3] = { { l, t + k }, { l, t }, { l + k, t } }, c1[3] = { { r - k, t }, { r, t }, { r, t + k } };
    HgPt c2[3] = { { r, b - k }, { r, b }, { r - k, b } }, c3[3] = { { l + k, b }, { l, b }, { l, b - k } };
    hg_draw_path(g, c0, 3, false, lw, c); hg_draw_path(g, c1, 3, false, lw, c);
    hg_draw_path(g, c2, 3, false, lw, c); hg_draw_path(g, c3, 3, false, lw, c);
    hg_draw_line(g, (HgPt){ cx - 1.2f, t }, (HgPt){ cx + 1.2f, t }, lw, c, true);
    hg_draw_line(g, (HgPt){ cx - 1.2f, b }, (HgPt){ cx + 1.2f, b }, lw, c, true);
}
static inline void rh_ico_mode(HgGfx *g, int mode, float cx, float cy, HgColor c) {
    if (mode == RH_MODE_AREA) { rh_ico_dashed_rect(g, cx, cy, 12.0f, 9.2f, 1.25f, c); return; }
    if (mode == RH_MODE_WINDOW) {
        HgRect r = hg_rc(cx - 6.2f, cy - 4.8f, 12.4f, 9.6f);
        hg_stroke_rrect(g, r, 1.6f, 1.2f, c);
        hg_draw_line(g, (HgPt){ r.l + 0.6f, r.t + 2.8f }, (HgPt){ r.r - 0.6f, r.t + 2.8f }, 1.0f, c, false);
        return;
    }
    HgRect r = hg_rc(cx - 6.4f, cy - 5.2f, 12.8f, 8.2f);
    hg_stroke_rrect(g, r, 1.4f, 1.2f, c);
    hg_draw_line(g, (HgPt){ cx, r.b }, (HgPt){ cx, r.b + 2.0f }, 1.2f, c, true);
    hg_draw_line(g, (HgPt){ cx - 3.2f, r.b + 2.1f }, (HgPt){ cx + 3.2f, r.b + 2.1f }, 1.2f, c, true);
}
static inline void rh_ico_cursor(HgGfx *g, float cx, float cy, bool rays, HgColor c) {
    float ox = cx - (rays ? 1.2f : 2.6f), oy = cy - (rays ? 2.6f : 5.4f);
    HgPt p[7] = { { ox, oy }, { ox, oy + 10.2f }, { ox + 2.5f, oy + 8.0f }, { ox + 4.2f, oy + 11.4f },
                  { ox + 5.7f, oy + 10.6f }, { ox + 4.0f, oy + 7.3f }, { ox + 7.1f, oy + 7.1f } };
    hg_draw_path(g, p, 7, true, 0.0f, c);
    if (!rays) return;
    hg_draw_line(g, (HgPt){ ox - 0.2f, oy - 2.4f }, (HgPt){ ox - 0.2f, oy - 4.6f }, 1.25f, c, true);
    hg_draw_line(g, (HgPt){ ox - 2.3f, oy - 1.5f }, (HgPt){ ox - 4.0f, oy - 3.1f }, 1.25f, c, true);
    hg_draw_line(g, (HgPt){ ox - 2.7f, oy + 0.8f }, (HgPt){ ox - 4.9f, oy + 0.8f }, 1.25f, c, true);
    hg_draw_line(g, (HgPt){ ox + 2.0f, oy - 1.6f }, (HgPt){ ox + 3.6f, oy - 3.2f }, 1.25f, c, true);
}
static inline void rh_ico_cam(HgGfx *g, float cx, float cy, float sz, bool on, HgColor c) {
    float s = sz / 14.0f;
    HgRect body = hg_rc(cx - 6.6f * s, cy - 4.2f * s, 9.4f * s, 8.4f * s);
    HgPt lens[4] = { { cx + 3.0f * s, cy - 1.4f * s }, { cx + 6.5f * s, cy - 3.2f * s },
                     { cx + 6.5f * s, cy + 3.2f * s }, { cx + 3.0f * s, cy + 1.4f * s } };
    HgColor bc = on ? c : (HgColor){ c.r, c.g, c.b, c.a * 0.74f };
    hg_stroke_rrect(g, body, 1.8f * s, 1.0f * s, bc);
    hg_draw_path(g, lens, 4, false, 1.0f * s, bc);
    if (!on) hg_draw_line(g, (HgPt){ cx - 6.0f * s, cy - 5.4f * s }, (HgPt){ cx + 5.8f * s, cy + 5.4f * s }, 1.15f * s, c, true);
}

// ---- Placement & sizing helpers ----
static inline HgRect rh_setup_placement(HgRect b) {
    float w = hg_rw(b), h = hg_rh(b);
    float left = (w <= 760.0f) ? (w - RH_SETUP_W) * 0.5f : w - RH_SETUP_W - ((w >= 1050.0f) ? 306.0f : w * 0.05f);
    float top = (w <= 760.0f) ? h - RH_SETUP_H - 50.0f : (h - RH_SETUP_H) * 0.5f;
    return hg_rc(b.l + roundf(fmaxf(left, 0.0f)), b.t + roundf(fmaxf(top, 0.0f)), RH_SETUP_W, RH_SETUP_H);
}
static inline HgRect rh_handle_hit_rect(HgRect sel, int dx, int dy) {
    return hg_rc(sel.l + (hg_rw(sel) * (float)(dx + 1) - RH_HANDLE_HIT) * 0.5f,
                 sel.t + (hg_rh(sel) * (float)(dy + 1) - RH_HANDLE_HIT) * 0.5f, RH_HANDLE_HIT, RH_HANDLE_HIT);
}
static inline void rh_fmt_clock(uint64_t ms, wchar_t *buf, size_t cap) {
    _snwprintf(buf, cap, L"%llu:%02llu", (unsigned long long)(ms / 60000ull), (unsigned long long)((ms / 1000ull) % 60ull));
    buf[cap - 1u] = L'\0';
}
static inline float rh_live_width(HgGfx *mg, uint64_t ms) {
    if (ms < 6000000ull || !mg) return RH_LIVE_W;
    wchar_t cb[32]; rh_fmt_clock(ms, cb, 32);
    float cw = rh_tw(mg, cb, 13.0f, 500u, HG_TF_TABULAR);
    return RH_LIVE_W + (cw > RH_LIVE_CLOCK_W ? (cw - RH_LIVE_CLOCK_W + 5.0f) : 0.0f);
}
static inline bool rh_live_confirming(const RhState *st) { return st->discard_confirm_local || (st->flags & RH_FLAG_DISCARD_CONFIRM) != 0; }
static inline float rh_processing_width(HgGfx *mg) { return RH_PROC_TEXT_X + rh_tw(mg, RH_PROC_TEXT, 13.0f, 500u, 0) + RH_PROC_TRAIL; }
static inline HgRect rh_prompt_rect(HgGfx *mg, HgRect stage) {
    float sw = hg_rw(stage), sh = hg_rh(stage);
    float w = fminf(RH_PROMPT_H * 0.5f + 16.0f + rh_tw(mg, RH_PROMPT_TEXT, 13.0f, 500u, 0) + 18.0f, sw);
    return hg_rc(stage.l + roundf((sw - w) * 0.5f), stage.t + roundf((sh - RH_PROMPT_H) * 0.5f), w, RH_PROMPT_H);
}

// ---- Prompt & area selection ----
static inline void rh_draw_shade(HgGfx *g, HgRect stg, HgRect hole) { hg_fill_veil_hole(g, stg, hole, 0.0f, hg_gray(0, RH_SETUP_SHADE)); }
static inline void rh_draw_prompt(HgGfx *g, HgRect r, const RhState *st) {
    if (!g) return;
    float cap = RH_PROMPT_H * 0.5f;
    rh_ico_dashed_rect(g, r.l + cap, (r.t + r.b) * 0.5f, 13.5f, 10.5f, 1.3f, rh_ink(st->dark, HG_INK_2));
    hg_draw_text(g, RH_PROMPT_TEXT, hg_rc(r.l + cap + 16.0f, r.t, hg_rw(r) - cap - 20.0f, hg_rh(r)),
                 13.0f, 500u, rh_ink(st->dark, HG_INK), HG_AL_LEFT, HG_VA_CENTER, HG_TF_CLIP, 0.0f);
}
static inline void rh_draw_selection(HgGfx *g, HgRect stage, const RhState *st, float dpi) {
    if (!g) return;
    HgRect sel = st->sel_rect;
    float sw = hg_rw(stage), sh = hg_rh(stage), hair = fmaxf(0.5f, 96.0f / (dpi > 48.0f ? dpi : 96.0f));
    rh_draw_shade(g, stage, sel);
    hg_stroke_rrect(g, hg_inset(sel, -1.0f - hair * 0.5f, -1.0f - hair * 0.5f), 0.0f, hair, hg_gray(0, 0.34f));
    hg_stroke_rrect(g, hg_inset(sel, -0.5f, -0.5f), 0.0f, 1.0f, hg_gray(255, 0.95f));

    const wchar_t *hint = st->crop_mode ? L"Drag a new area \u00B7 Esc to restore" : L"Drag to reposition \u00B7 Enter to record";
    float hw = fminf(rh_tw(g, hint, 11.5f, 400u, 0) + 24.0f, sw - 12.0f);
    HgRect hr = hg_rc(stage.l + roundf((sw - hw) * 0.5f), stage.t + sh - 38.0f, hw, 24.0f);
    rh_draw_plate(g, hr, 12.0f, hair);
    hg_draw_text(g, hint, hr, 11.5f, 400u, hg_gray(255, 0.90f), HG_AL_CENTER, HG_VA_CENTER, HG_TF_CLIP, 0.0f);

    if (st->mode == RH_MODE_AREA) {
        static const int kH[8][2] = { {-1,-1},{0,-1},{1,-1},{1,0},{1,1},{0,1},{-1,1},{-1,0} };
        for (int i = 0; i < 8; i++) {
            HgRect hh = rh_handle_hit_rect(sel, kH[i][0], kH[i][1]);
            rh_draw_handle(g, (hh.l + hh.r) * 0.5f, (hh.t + hh.b) * 0.5f, RH_HANDLE_DOT);
        }
    }
    wchar_t at[40], sz[40];
    _snwprintf(at, 40, L"%.0f, %.0f", sel.l, sel.t); at[39] = 0;
    _snwprintf(sz, 40, L"%.0f \u00D7 %.0f", hg_rw(sel), hg_rh(sel)); sz[39] = 0;
    float aw = rh_tw(g, at, 11.5f, 500u, HG_TF_TABULAR), szw = rh_tw(g, sz, 11.5f, 500u, HG_TF_TABULAR);
    float tag_w = 12.0f + szw + 10.0f + aw + 12.0f;
    bool above = (hg_rw(sel) < tag_w + 2.0f * RH_TAG_INSET && sel.t >= 44.0f);
    HgRect tag = hg_rc(fmaxf(fminf(sel.l + RH_TAG_INSET, stage.r - tag_w - 6.0f), stage.l + 4.0f),
                       fmaxf(above ? (sel.t - RH_TAG_INSET - RH_TAG_H) : (sel.t + RH_TAG_INSET), stage.t + 4.0f), tag_w, RH_TAG_H);
    rh_draw_plate(g, tag, RH_TAG_H * 0.5f, hair);
    hg_draw_text(g, sz, hg_rc(tag.l + 12.0f, tag.t, szw + 2.0f, RH_TAG_H), 11.5f, 500u, hg_gray(255, HG_INK), 0, 2, HG_TF_TABULAR, 0);
    hg_draw_text(g, at, hg_rc(tag.r - 12.0f - aw, tag.t, aw + 2.0f, RH_TAG_H), 11.5f, 500u, hg_gray(255, 0.58f), 0, 2, HG_TF_TABULAR, 0);

    bool on[2] = { (st->flags & RH_FLAG_MIC_ON) != 0, (st->flags & RH_FLAG_SYS_ON) != 0 };
    int n = (on[0] ? 1 : 0) + (on[1] ? 1 : 0);
    if (n == 0 || hg_rw(sel) < 68.0f || hg_rh(sel) < 48.0f) return;
    bool drop = !above && hg_rw(sel) < tag_w + (float)n * RH_CHANNEL_W + 48.0f;
    if (drop && hg_rh(sel) < 80.0f) return;
    float mw = 20.0f + (float)n * RH_CHANNEL_W + (float)(n - 1) * 8.0f;
    HgRect mr = hg_rc(sel.r - mw - RH_TAG_INSET, sel.t + RH_TAG_INSET + (drop ? RH_TAG_H + 8.0f : 0.0f), mw, RH_TAG_H);
    rh_draw_plate(g, mr, RH_TAG_H * 0.5f, hair);
    float x = mr.l + 10.0f, mid = (mr.t + mr.b) * 0.5f;
    for (int i = 0; i < 2; i++) {
        if (!on[i]) continue;
        hg_draw_icon(g, i ? 0xE767 : 0xE720, hg_rc(x, mid - 6.0f, 12.0f, 12.0f), 10.5f, hg_gray(255, 0.82f));
        rh_draw_meter(g, x + 17.0f, mid, 14.0f, 5, 2.0f, 4.0f, i ? &st->sys : &st->mic, st->now, true, true, false);
        x += RH_CHANNEL_W + 8.0f;
    }
}

// ---- Setup card ----
typedef struct { int tag; wchar_t g_on, g_off; const wchar_t *name; uint64_t bit; int arrow, menu; } RhTile;
static const RhTile kRhTiles[5] = {
    { RH_HIT_TILE_MIC,    0xE720, 0xEC54, L"Mic",    RH_FLAG_MIC_ON,    RH_HIT_ARROW_MIC, RH_MENU_MIC },
    { RH_HIT_TILE_SYS,    0xE767, 0xE74F, L"Audio",  RH_FLAG_SYS_ON,    0,                RH_MENU_NONE },
    { RH_HIT_TILE_CAM,    0,      0,      L"Camera", RH_FLAG_CAM_ON,    RH_HIT_ARROW_CAM, RH_MENU_CAM },
    { RH_HIT_TILE_CLICKS, 0,      0,      L"Clicks", RH_FLAG_CLICKS_ON, 0,                RH_MENU_NONE },
    { RH_HIT_TILE_KEYS,   0xE765, 0xE765, L"Keys",   RH_FLAG_KEYS_ON,   0,                RH_MENU_NONE },
};
static inline void rh_draw_toggle(HgGfx *g, HgGfx *mg, HgRect col, const RhTile *t, const RhState *st, RhHitList *hl) {
    bool gone = (t->tag == RH_HIT_TILE_CAM) && ((st->flags & RH_FLAG_CAM_UNAVAILABLE) != 0);
    bool on = !gone && ((st->flags & t->bit) != 0), arrow = (t->arrow != 0) && !gone;
    float cx = roundf((col.l + col.r) * 0.5f), top = col.t, cw = hg_rw(col), ly = top + RH_TOGGLE_D + 4.0f;
    HgRect disc = hg_rc(cx - RH_TOGGLE_D * 0.5f, top, RH_TOGGLE_D, RH_TOGGLE_D);
    rh_hits_add(hl, hg_rc(col.l, top, cw, RH_TOGGLE_D + 2.0f), t->tag, !gone, !gone);
    if (arrow) rh_hits_add(hl, hg_rc(col.l, ly - 2.0f, cw, RH_LABEL_H + 4.0f), t->arrow, true, true);
    if (!g) return;
    float hot = gone ? 0.0f : (st->pressed_tag == t->tag ? 1.0f : (st->hover_tag == t->tag ? 0.5f : 0.0f));
    HgColor fill = gone ? rh_ink(st->dark, st->dark ? 0.06f : 0.04f)
                 : on ? rh_mix(HG_BLUE, 1.0f, 0xFFFFFFu, 1.0f, 0.14f * hot)
                      : rh_ink(st->dark, (st->dark ? 0.12f : 0.075f) + 0.07f * hot);
    hg_fill_rrect(g, disc, RH_TOGGLE_D * 0.5f, fill);
    if (st->focus_tag == t->tag) hg_stroke_rrect(g, hg_inset(disc, -3.0f, -3.0f), RH_TOGGLE_D * 0.5f + 3.0f, 2.0f, hg_rgba(HG_BLUE, 1.0f));
    HgColor gc = gone ? rh_ink(st->dark, 0.30f) : (on ? hg_gray(255, 1.0f) : rh_ink(st->dark, HG_INK_2));
    if (t->tag == RH_HIT_TILE_CAM) rh_ico_cam(g, cx, (disc.t + disc.b) * 0.5f, 15.0f, on, gc);
    else if (t->tag == RH_HIT_TILE_CLICKS) rh_ico_cursor(g, cx, (disc.t + disc.b) * 0.5f, on, gc);
    else hg_draw_icon(g, on ? t->g_on : t->g_off, disc, 15.5f, gc);

    float nw = rh_tw(mg, t->name, 11.0f, 400u, 0), total = nw + (arrow ? 8.5f : 0.0f);
    float nx = roundf(cx - total * 0.5f);
    HgRect lbl = hg_rc(nx - 6.0f, ly, total + 12.0f, RH_LABEL_H);
    bool open = arrow && st->open_menu == t->menu;
    if (arrow) rh_draw_ctl(g, lbl, RH_LABEL_H * 0.5f, RH_CTL_QUIET, st->hover_tag == t->arrow, st->pressed_tag == t->arrow, open, st->dark);
    HgColor ink = rh_ink(st->dark, gone ? 0.30f : (on || open || st->hover_tag == t->arrow) ? HG_INK : HG_INK_2);
    hg_draw_text(g, t->name, hg_rc(nx, ly, nw + 2.0f, RH_LABEL_H), 11.0f, 400u, ink, 0, 2, 0, 0);
    if (arrow) rh_ico_chevron(g, nx + nw + 5.0f, ly + RH_LABEL_H * 0.5f + 0.5f, 2.6f, 0, 1.2f, rh_ink(st->dark, open ? HG_INK : HG_INK_2));
}
static inline void rh_draw_setup_panel(HgGfx *g, HgGfx *mg, HgRect pr, const RhState *st, RhHitList *hl) {
    rh_hits_add(hl, pr, RH_HIT_PANEL_SHELL, true, false);
    float x = pr.l + RH_PAD, w = hg_rw(pr) - 2.0f * RH_PAD;
    HgRect track = hg_rc(x, pr.t + RH_PAD, w, RH_CTRL_H);
    if (g) hg_fill_rrect(g, track, RH_CTRL_H * 0.5f, rh_ink(st->dark, st->dark ? 0.08f : 0.06f));
    static const wchar_t *const kModes[3] = { L"Area", L"Window", L"Screen" };
    float seg = (w - 2.0f * RH_SEG_IN) / 3.0f;
    for (int i = 0; i < 3; i++) {
        int tag = RH_HIT_MODE_0 + i;
        HgRect hit = hg_rc(track.l + RH_SEG_IN + (float)i * seg, track.t, seg, RH_CTRL_H), th = hg_inset(hit, 0.0f, RH_SEG_IN);
        bool on = (st->mode == (uint64_t)i);
        rh_hits_add(hl, hit, tag, true, true);
        if (!g) continue;
        float tr = hg_rh(th) * 0.5f;
        if (on && !st->dark) {
            hg_draw_shadow_rrect(g, th, tr, 3.0f, 0.8f, 0.10f);
            hg_fill_rrect(g, th, tr, hg_gray(255, 0.96f));
            hg_stroke_rrect(g, hg_inset(th, 0.5f, 0.5f), tr, 0.75f, rh_ink(false, 0.08f));
        } else {
            rh_draw_ctl(g, th, tr, RH_CTL_QUIET, st->hover_tag == tag, st->pressed_tag == tag, on, st->dark);
            if (on) hg_stroke_rrect(g, hg_inset(th, 0.5f, 0.5f), tr, 0.75f, rh_ink(st->dark, 0.12f));
        }
        if (st->focus_tag == tag) hg_stroke_rrect(g, hg_inset(th, -2.0f, -2.0f), tr + 2.0f, 2.0f, hg_rgba(HG_BLUE, 1.0f));
        HgColor ink = rh_ink(st->dark, (on || st->hover_tag == tag) ? HG_INK : HG_INK_2);
        float tw = rh_tw(mg, kModes[i], 12.5f, 500u, 0), left = roundf((hit.l + hit.r) * 0.5f - (19.0f + tw) * 0.5f);
        rh_ico_mode(g, i, left + 7.0f, (hit.t + hit.b) * 0.5f, ink);
        hg_draw_text(g, kModes[i], hg_rc(left + 19.0f, hit.t, tw + 2.0f, RH_CTRL_H), 12.5f, 500u, ink, 0, 2, 0, 0);
    }
    bool show_clicks = (st->flags & RH_FLAG_HIDE_CLICKS_TILE) == 0;
    bool show_keys = (st->flags & RH_FLAG_SHOW_KEYS_TILE) != 0;
    const RhTile *tiles[5];
    int n = 0;
    for (int i = 0; i < 5; i++) {
        if (kRhTiles[i].tag == RH_HIT_TILE_CLICKS && !show_clicks) continue;
        if (kRhTiles[i].tag == RH_HIT_TILE_KEYS && !show_keys) continue;
        tiles[n++] = &kRhTiles[i];
    }
    float col = w / (float)n;
    for (int i = 0; i < n; i++) rh_draw_toggle(g, mg, hg_rc(x + (float)i * col, pr.t + RH_TILE_Y, col, RH_TOGGLE_ROW_H), tiles[i], st, hl);

    float fy = pr.t + RH_FOOT_Y, otw = rh_tw(mg, L"Options", 12.5f, 500u, 0), ow = 14.0f + otw + 26.0f;
    HgRect opt = hg_rc(x, fy, ow, RH_CTRL_H), rec = hg_rc(x + ow + 8.0f, fy, w - ow - 8.0f, RH_CTRL_H);
    rh_control(g, st, hl, opt, RH_CTRL_H * 0.5f, RH_CTL_SOFT, RH_HIT_TILE_OPTIONS, st->open_menu == RH_MENU_OPTIONS, true);
    rh_control(g, st, hl, rec, RH_CTRL_H * 0.5f, RH_CTL_STOP, RH_HIT_RECORD, false, true);
    if (!g) return;
    float mid = (opt.t + opt.b) * 0.5f;
    hg_draw_text(g, L"Options", hg_rc(opt.l + 14.0f, opt.t, otw + 2.0f, RH_CTRL_H), 12.5f, 500u, rh_ink(st->dark, HG_INK), 0, 2, 0, 0);
    rh_ico_chevron(g, opt.l + 14.0f + otw + 9.0f, mid + 0.5f, 3.0f, 0, 1.35f, rh_ink(st->dark, HG_INK_2));
    const wchar_t *rl = st->mode == RH_MODE_WINDOW ? L"Record Window" : (st->mode == RH_MODE_SCREEN ? L"Record Screen" : L"Record Area");
    float rtw = rh_tw(mg, rl, 12.5f, 600u, 0), left = roundf((rec.l + rec.r) * 0.5f - (19.0f + rtw) * 0.5f);
    hg_stroke_rrect(g, hg_rc(left + 0.5f, mid - 6.0f, 12.0f, 12.0f), 6.0f, 1.35f, hg_gray(255, 1.0f));
    hg_fill_ellipse(g, left + 6.5f, mid, 2.9f, 2.9f, hg_gray(255, 1.0f));
    hg_draw_text(g, rl, hg_rc(left + 19.0f, rec.t, rtw + 2.0f, RH_CTRL_H), 12.5f, 600u, hg_gray(255, 1.0f), 0, 2, 0, 0);
}

// ---- Live recording bar & processing pill ----
static inline void rh_draw_live_bar(HgGfx *g, HgGfx *mg, HgRect br, const RhState *st, RhHitList *hl) {
    float ex = fmaxf(0.0f, hg_rw(br) - RH_LIVE_W), mid = (br.t + br.b) * 0.5f, y = br.t + HG_INSET, x = br.l;
    float clk_w = RH_LIVE_CLOCK_W + ex, meter_x = RH_LIVE_METER_X + ex, tools_x = RH_LIVE_TOOLS + ex;
    float end = x + tools_x + 4.0f * RH_LIVE_STEP + HG_BTN;
    rh_hits_add(hl, hg_rc(x, br.t, RH_LIVE_CLOCK_X + clk_w, RH_LIVE_CELL), RH_HIT_LIVE_STOP, true, true);
    if (g) {
        HgRect stop = hg_rc(x + HG_INSET, y, HG_BTN, HG_BTN);
        rh_draw_ctl(g, stop, HG_BTN * 0.5f, RH_CTL_STOP, st->hover_tag == RH_HIT_LIVE_STOP, st->pressed_tag == RH_HIT_LIVE_STOP, false, st->dark);
        hg_fill_rrect(g, hg_rc((stop.l + stop.r) * 0.5f - 5.2f, mid - 5.2f, 10.4f, 10.4f), 2.4f, hg_gray(255, 1.0f));
        wchar_t cb[32]; rh_fmt_clock(st->elapsed_ms, cb, 32);
        hg_draw_text(g, cb, hg_rc(x + RH_LIVE_CLOCK_X, br.t, clk_w + 4.0f, RH_LIVE_CELL), 13.0f, 500u, rh_ink(st->dark, HG_INK), 0, 2, HG_TF_TABULAR, 0);
    }
    if (rh_live_confirming(st)) {
        float keep_w = rh_tw(mg, L"Keep Recording", 12.5f, 500u, 0) + 28.0f, left = x + meter_x - 2.0f;
        HgRect kr = hg_rc(end - keep_w, y, keep_w, HG_BTN), dr = hg_rc(left, y, fmaxf(56.0f, end - keep_w - RH_GAP - left), HG_BTN);
        rh_control(g, st, hl, dr, HG_BTN * 0.5f, RH_CTL_SOFT, RH_HIT_LIVE_DISCARD, false, true);
        rh_control(g, st, hl, kr, HG_BTN * 0.5f, RH_CTL_SOFT, RH_HIT_LIVE_KEEP, false, true);
        if (g) {
            hg_draw_text(g, L"Discard", dr, 12.5f, 500u, hg_rgba(st->dark ? 0xFF6961u : 0xB00011u, 1.0f), 2, 2, 0, 0);
            hg_draw_text(g, L"Keep Recording", kr, 12.5f, 500u, rh_ink(st->dark, HG_INK), 2, 2, 0, 0);
        }
    } else {
        static const struct { int tag; wchar_t on_g, off_g; uint64_t bit, gone; } kTools[5] = {
            { RH_HIT_LIVE_MIC, 0xE720, 0xEC54, RH_FLAG_MIC_ON, RH_FLAG_MIC_UNAVAIL },
            { RH_HIT_LIVE_SYS, 0xE767, 0xE74F, RH_FLAG_SYS_ON, RH_FLAG_SYS_UNAVAIL },
            { RH_HIT_LIVE_CAM, 0, 0, RH_FLAG_CAM_ON, RH_FLAG_CAM_UNAVAILABLE },
            { RH_HIT_LIVE_ANNOT, 0xE70F, 0xE70F, RH_FLAG_ANNOT_ON, 0 },
            { RH_HIT_LIVE_ASK_DISCARD, 0xE74D, 0xE74D, 0, 0 },
        };
        if (g) {
            bool mic_on = (st->flags & RH_FLAG_MIC_ON) && !(st->flags & RH_FLAG_MIC_UNAVAIL);
            bool sys_on = (st->flags & RH_FLAG_SYS_ON) && !(st->flags & RH_FLAG_SYS_UNAVAIL);
            rh_draw_meter(g, x + meter_x, mid, 22.0f, 7, 2.5f, 4.5f, mic_on ? &st->mic : &st->sys, st->now, st->reduced_motion, st->dark, !mic_on && !sys_on);
            float sx = roundf(x + (meter_x + 7.0f * 4.5f - 2.0f + tools_x) * 0.5f) + 0.5f;
            hg_draw_line(g, (HgPt){ sx, mid - 9.0f }, (HgPt){ sx, mid + 9.0f }, 1.0f, rh_ink(st->dark, HG_HAIR + 0.04f), false);
        }
        for (int i = 0; i < 5; i++) {
            HgRect r = hg_rc(x + tools_x + (float)i * RH_LIVE_STEP, y, HG_BTN, HG_BTN);
            bool gone = (st->flags & kTools[i].gone) != 0, on = !gone && (st->flags & kTools[i].bit) != 0;
            rh_control(g, st, hl, r, HG_BTN * 0.5f, RH_CTL_QUIET, kTools[i].tag, on && kTools[i].tag == RH_HIT_LIVE_ANNOT, !gone);
            if (!g) continue;
            HgColor ink = gone ? rh_ink(st->dark, 0.28f) : rh_ink(st->dark, (on || st->hover_tag == kTools[i].tag) ? HG_INK : HG_INK_2);
            if (kTools[i].tag == RH_HIT_LIVE_CAM) rh_ico_cam(g, (r.l + r.r) * 0.5f, mid, 14.0f, on, ink);
            else hg_draw_icon(g, on ? kTools[i].on_g : kTools[i].off_g, r, 14.0f, ink);
        }
    }
    rh_hits_add(hl, hg_rc(end, br.t, fmaxf(0.0f, br.r - end), RH_LIVE_CELL), RH_HIT_LIVE_GRIP, true, false);
    if (!g) return;
    HgColor dot = rh_ink(st->dark, st->hover_tag == RH_HIT_LIVE_GRIP ? HG_INK_2 : HG_INK_3);
    float gx = br.r - RH_LIVE_CELL * 0.5f - 2.5f;
    for (int i = 0; i < 6; i++) hg_fill_ellipse(g, gx + (float)(i % 2) * 5.0f, mid - 5.0f + (float)(i / 2) * 5.0f, 1.1f, 1.1f, dot);
}
static inline void rh_draw_processing_pill(HgGfx *g, HgRect pr, const RhState *st) {
    if (!g) return;
    float mid = (pr.t + pr.b) * 0.5f, cx = pr.l + RH_LIVE_CELL * 0.5f;
    double head = fmod(st->now * 8.0, 8.0);
    for (int k = 0; k < 8; k++) {
        double ang = (double)k * (HG_PI * 0.25) - HG_PI * 0.5;
        float ca = (float)cos(ang), sa = (float)sin(ang), a = (float)fmax(0.20, 0.95 - fmod(head - (double)k + 8.0, 8.0) / 7.5);
        hg_draw_line(g, (HgPt){ cx + ca * 4.0f, mid + sa * 4.0f }, (HgPt){ cx + ca * RH_PROC_SPIN_R, mid + sa * RH_PROC_SPIN_R }, 1.9f, rh_ink(st->dark, a), true);
    }
    hg_draw_text(g, RH_PROC_TEXT, hg_rc(pr.l + RH_PROC_TEXT_X, pr.t, hg_rw(pr) - RH_PROC_TEXT_X, hg_rh(pr)), 13.0f, 500u, rh_ink(st->dark, HG_INK), 0, 2, 0, 0);
}

// ---- Popover menus (Microphone, Camera, Options + 5 subpages) ----
static inline const wchar_t *rh_size_label(uint64_t h) { return h == 1440 ? L"1440p" : (h == 1080 ? L"1080p" : (h == 720 ? L"720p" : L"Original")); }
static inline const wchar_t *rh_quality_label(uint64_t q) { return q == 0 ? L"Standard" : (q == 2 ? L"Max" : L"High"); }
static inline const wchar_t *rh_cam_frame_label(uint64_t cf) { return cf == 1 ? L"Square" : (cf == 2 ? L"Portrait" : L"Circle"); }
static inline const wchar_t *rh_page_title(int p) {
    static const wchar_t *const kT[6] = { L"Recording options", L"Maximum size", L"Frame rate", L"Video codec", L"Quality", L"Camera frame" };
    return (p >= 0 && p < 6) ? kT[p] : kT[0];
}
static inline const wchar_t *rh_page_hint(int p) {
    static const wchar_t *const kH[6] = {
        L"",
        L"The recording keeps its aspect ratio. Original applies no size limit.",
        L"60 fps keeps motion smooth. 30 fps produces smaller files.",
        L"H.264 works with more players. HEVC saves space and supports up to 5K.",
        L"Higher quality keeps small text sharper and increases file size.",
        L"Applies to the camera overlay. Its size adapts to the selected area.",
    };
    return (p >= 0 && p < 6) ? kH[p] : L"";
}
static inline int rh_page_choice_count(int p) { return p == RH_PAGE_SIZE ? 4 : ((p == RH_PAGE_RATE || p == RH_PAGE_CODEC) ? 2 : 3); }
static inline const wchar_t *rh_page_choice_label(int p, int idx, const RhState *st, bool *chk) {
    if (p == RH_PAGE_SIZE) { static const uint64_t kH[4] = { 0, 1440, 1080, 720 }; if (chk) *chk = (st->max_height == kH[idx]); return rh_size_label(kH[idx]); }
    if (p == RH_PAGE_RATE) { uint64_t v = idx == 0 ? 60u : 30u; if (chk) *chk = ((st->fps == 30u ? 30u : 60u) == v); return idx == 0 ? L"60 fps" : L"30 fps"; }
    if (p == RH_PAGE_CODEC) { bool hevc = (st->flags & RH_FLAG_HEVC) != 0; if (chk) *chk = ((idx == 1) == hevc); return idx == 0 ? L"H.264" : L"HEVC"; }
    if (p == RH_PAGE_QUALITY) { uint64_t q = (st->flags & RH_FLAG_QUALITY_MASK) >> RH_FLAG_QUALITY_SHIFT; if (chk) *chk = (q == (uint64_t)idx); return rh_quality_label((uint64_t)idx); }
    uint64_t cf = (st->flags & RH_FLAG_CAM_FRAME_MASK) >> RH_FLAG_CAM_FRAME_SHIFT;
    if (chk) *chk = (cf == (uint64_t)idx);
    return rh_cam_frame_label((uint64_t)idx);
}
static inline HgRect rh_menu_rect(HgGfx *mg, const RhState *st, HgRect bounds, HgRect panel, int dev_rows) {
    bool is_opt = (st->open_menu == RH_MENU_OPTIONS);
    float bw = hg_rw(bounds), bh = hg_rh(bounds);
    float w = fminf(is_opt ? fminf(RH_OPT_W, 0.96f * bw) : RH_DEV_W, fmaxf(bw - RH_MENU_GAP, 0.0f));
    float h = is_opt ? RH_OPT_H_TOTAL : (2.0f * RH_POP_PAD + RH_HEAD_H + RH_DEV_H * (float)dev_rows);
    if (is_opt && st->options_page != RH_PAGE_ROOT) {
        float hh = 0.0f;
        hg_measure_text(mg, rh_page_hint(st->options_page), 11.5f, 400u, fmaxf(40.0f, w - 2.0f * (RH_POP_PAD + RH_INSET)), HG_TF_WRAP, 16.0f, NULL, &hh);
        h = 2.0f * RH_POP_PAD + RH_OPT_H + RH_RULE_H + (float)rh_page_choice_count(st->options_page) * RH_OPT_H + 2.0f * RH_MENU_GAP + ceilf(hh);
    }
    h = fminf(h, fmaxf(bh - 2.0f * RH_MENU_GAP, 0.0f));
    float right = panel.r + RH_MENU_GAP, left = panel.l - w - RH_MENU_GAP, x; bool overlap = false;
    if (right + w + RH_MENU_GAP <= bounds.r) x = right;
    else if (left >= bounds.l + RH_MENU_GAP) x = left;
    else { x = bounds.l + roundf((bw - w) * 0.5f); overlap = true; }
    float top = bounds.t + RH_MENU_GAP, bot = bounds.b - RH_MENU_GAP;
    float pref = (overlap && panel.t - RH_MENU_GAP - h >= top) ? (panel.t - RH_MENU_GAP - h)
               : ((overlap && panel.b + RH_MENU_GAP + h <= bot) ? (panel.b + RH_MENU_GAP) : panel.t);
    return hg_rc(roundf(x), roundf(fminf(fmaxf(pref, top), fmaxf(bot - h, top))), roundf(w), roundf(h));
}
static inline float rh_menu_head(HgGfx *g, const RhState *st, float x, float y, float w, const wchar_t *s) {
    if (g) hg_draw_text(g, s, hg_rc(x + RH_INSET, y, w - 2.0f * RH_INSET, RH_HEAD_H), 11.0f, 600u, rh_ink(st->dark, HG_INK_2), 0, 2, 0, 0);
    return y + RH_HEAD_H;
}
static inline float rh_menu_rule(HgGfx *g, const RhState *st, float x, float y, float w) {
    if (g) hg_fill_rect(g, hg_rc(x + RH_INSET, y + 6.0f, w - 2.0f * RH_INSET, 1.0f), rh_ink(st->dark, HG_HAIR));
    return y + RH_RULE_H;
}
static inline void rh_choice_row(HgGfx *g, const RhState *st, RhHitList *hl, HgRect r, const wchar_t *lbl, bool chk, int item) {
    rh_control(g, st, hl, r, HG_ROW_R, RH_CTL_QUIET, RH_HIT_MENU_ITEM_BASE + item, false, true);
    if (!g) return;
    if (chk) rh_ico_check(g, r.l + RH_INSET + 5.5f, (r.t + r.b) * 0.5f, 4.0f, rh_ink(st->dark, HG_INK));
    hg_draw_text(g, lbl, hg_rc(r.l + RH_INSET + 21.0f, r.t, hg_rw(r) - 2.0f * RH_INSET - 21.0f, hg_rh(r)),
                 13.0f, 400u, rh_ink(st->dark, HG_INK), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
}
static inline void rh_switch_row(HgGfx *g, const RhState *st, RhHitList *hl, HgRect r, const wchar_t *lbl, bool on, int item) {
    rh_control(g, st, hl, r, HG_ROW_R, RH_CTL_QUIET, RH_HIT_MENU_ITEM_BASE + item, false, true);
    if (!g) return;
    hg_draw_text(g, lbl, hg_rc(r.l + RH_INSET, r.t, hg_rw(r) - 2.0f * RH_INSET - RH_TRACK_W - 8.0f, hg_rh(r)),
                 13.0f, 400u, rh_ink(st->dark, HG_INK), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    rh_draw_switch(g, hg_rc(r.r - RH_INSET - RH_TRACK_W, (r.t + r.b - RH_TRACK_H) * 0.5f, RH_TRACK_W, RH_TRACK_H), on, st->dark);
}
static inline void rh_draw_menu(HgGfx *g, HgGfx *mg, HgRect mr, const RhState *st,
                                const wchar_t *const *rows, int row_n, int row_on, RhHitList *hl) {
    rh_hits_add(hl, mr, RH_HIT_MENU_SHELL, true, false);
    float x = mr.l + RH_POP_PAD, y = mr.t + RH_POP_PAD, w = hg_rw(mr) - 2.0f * RH_POP_PAD;
    if (st->open_menu != RH_MENU_OPTIONS) {
        y = rh_menu_head(g, st, x, y, w, st->open_menu == RH_MENU_CAM ? L"Camera" : L"Microphone");
        for (int i = 0; i < row_n && y + RH_DEV_H <= mr.b; i++, y += RH_DEV_H)
            rh_choice_row(g, st, hl, hg_rc(x, y, w, RH_DEV_H), rows[i], i == row_on, i);
        return;
    }
    if (st->options_page != RH_PAGE_ROOT) {
        HgRect back = hg_rc(x, y, w, RH_OPT_H);
        rh_control(g, st, hl, back, HG_ROW_R, RH_CTL_QUIET, RH_HIT_MENU_ITEM_BASE, false, true);
        if (g) {
            rh_ico_chevron(g, x + RH_INSET + 4.5f, (back.t + back.b) * 0.5f, 3.8f, 1, 1.45f, rh_ink(st->dark, HG_INK_2));
            hg_draw_text(g, rh_page_title(st->options_page), hg_rc(x + RH_INSET + 20.0f, y, w - 36.0f, RH_OPT_H), 13.0f, 600u, rh_ink(st->dark, HG_INK), 0, 2, 0, 0);
        }
        y = rh_menu_rule(g, st, x, y + RH_OPT_H, w);
        for (int i = 0, cnt = rh_page_choice_count(st->options_page); i < cnt; i++, y += RH_OPT_H) {
            bool chk = false; const wchar_t *lbl = rh_page_choice_label(st->options_page, i, st, &chk);
            rh_choice_row(g, st, hl, hg_rc(x, y, w, RH_OPT_H), lbl, chk, 1 + i);
        }
        if (g) hg_draw_text(g, rh_page_hint(st->options_page), hg_rc(x + RH_INSET, y + RH_MENU_GAP, w - 2.0f * RH_INSET, 120.0f),
                            11.5f, 400u, rh_ink(st->dark, HG_INK_2), 0, 0, HG_TF_WRAP, 16.0f);
        return;
    }
    y = rh_menu_head(g, st, x, y, w, L"Video");
    rh_switch_row(g, st, hl, hg_rc(x, y, w, RH_OPT_H), L"Record at 2\u00D7", (st->flags & RH_FLAG_RECORD_2X) != 0, 0);
    y += RH_OPT_H;
    const wchar_t *vals[5] = {
        rh_size_label(st->max_height), st->fps == 30u ? L"30 fps" : L"60 fps", (st->flags & RH_FLAG_HEVC) ? L"HEVC" : L"H.264",
        rh_quality_label((st->flags & RH_FLAG_QUALITY_MASK) >> RH_FLAG_QUALITY_SHIFT),
        rh_cam_frame_label((st->flags & RH_FLAG_CAM_FRAME_MASK) >> RH_FLAG_CAM_FRAME_SHIFT),
    };
    for (int i = 0; i < 5; i++, y += RH_OPT_H) {
        HgRect r = hg_rc(x, y, w, RH_OPT_H);
        rh_control(g, st, hl, r, HG_ROW_R, RH_CTL_QUIET, RH_HIT_MENU_ITEM_BASE + 1 + i, false, true);
        if (!g) continue;
        hg_draw_text(g, rh_page_title(RH_PAGE_SIZE + i), hg_rc(x + RH_INSET, y, w - 90.0f, RH_OPT_H), 13.0f, 400u, rh_ink(st->dark, HG_INK), 0, 2, 0, 0);
        hg_draw_text(g, vals[i], hg_rc(x + RH_INSET, y, w - 2.0f * RH_INSET - 12.0f, RH_OPT_H), 13.0f, 400u, rh_ink(st->dark, HG_INK_2), 1, 2, 0, 0);
        rh_ico_chevron(g, r.r - RH_INSET - 3.0f, (r.t + r.b) * 0.5f, 3.2f, 2, 1.3f, rh_ink(st->dark, HG_INK_3));
    }
    y = rh_menu_head(g, st, x, rh_menu_rule(g, st, x, y, w), w, L"Recording effects");
    rh_switch_row(g, st, hl, hg_rc(x, y, w, RH_OPT_H), L"Click highlights",
                  (st->flags & RH_FLAG_CLICKS_ON) && !(st->flags & RH_FLAG_HIDE_CLICKS_TILE), 6);
    rh_switch_row(g, st, hl, hg_rc(x, y + RH_OPT_H, w, RH_OPT_H), L"Keyboard shortcuts",
                  (st->flags & RH_FLAG_KEYS_ON) && (st->flags & RH_FLAG_SHOW_KEYS_TILE), 7);
    y = rh_menu_rule(g, st, x, y + 2.0f * RH_OPT_H, w);

    float fr = hg_inner_r(HG_POP_R, RH_POP_PAD + 2.0f);
    float rw = rh_tw(mg, L"Restore Defaults", 12.5f, 400u, 0) + 16.0f, dw = rh_tw(mg, L"Done", 12.5f, 600u, 0) + 32.0f;
    HgRect rst = hg_rc(x + 2.0f, y + 2.0f, rw, RH_OPT_H - 4.0f), dn = hg_rc(x + w - 2.0f - dw, y + 2.0f, dw, RH_OPT_H - 4.0f);
    rh_control(g, st, hl, rst, fr, RH_CTL_QUIET, RH_HIT_MENU_ITEM_BASE + 8, false, true);
    rh_control(g, st, hl, dn, fr, RH_CTL_SOFT, RH_HIT_MENU_ITEM_BASE + 9, false, true);
    if (g) {
        hg_draw_text(g, L"Restore Defaults", rst, 12.5f, 400u, rh_ink(st->dark, HG_INK_2), 2, 2, 0, 0);
        hg_draw_text(g, L"Done", dn, 12.5f, 600u, rh_ink(st->dark, HG_INK), 2, 2, 0, 0);
    }
}
// ---- Pure device list, meta TSV parser, clamp & handle helpers ----
typedef struct { wchar_t *items[RH_MAX_DEVS]; int count; } RhDevList;
static inline void rh_dev_clear(RhDevList *dl) {
    for (int i = 0; i < dl->count; i++) { free(dl->items[i]); dl->items[i] = NULL; }
    dl->count = 0;
}
static inline bool rh_dev_add(RhDevList *dl, const wchar_t *s, size_t n, bool dedup) {
    if (!s || !n || dl->count >= RH_MAX_DEVS) return false;
    if (dedup) for (int i = 0; i < dl->count; i++) if (wcslen(dl->items[i]) == n && !wcsncmp(dl->items[i], s, n)) return false;
    wchar_t *cp = (wchar_t *)malloc((n + 1u) * sizeof(wchar_t));
    if (!cp) return false;
    memcpy(cp, s, n * sizeof(wchar_t)); cp[n] = L'\0'; dl->items[dl->count++] = cp;
    return true;
}
static inline void rh_parse_meta_tsv(const wchar_t *tsv, RhDevList *mics, int *ms, RhDevList *cams, int *cs) {
    rh_dev_clear(mics); rh_dev_clear(cams); *ms = -1; *cs = -1;
    for (const wchar_t *p = tsv ? tsv : L""; *p; ) {
        const wchar_t *eol = p; while (*eol && *eol != L'\n' && *eol != L'\r') eol++;
        const wchar_t *t1 = p;  while (t1 < eol && *t1 != L'\t') t1++;
        const wchar_t *n0 = t1 < eol ? t1 + 1 : eol, *t2 = n0; while (t2 < eol && *t2 != L'\t') t2++;
        if (t2 > n0 && (size_t)(t1 - p) == 3) {
            const wchar_t *s0 = t2 < eol ? t2 + 1 : eol, *t3 = s0; while (t3 < eol && *t3 != L'\t') t3++;
            bool sel = (t3 - s0 == 1 && s0[0] == L'1') || (t3 - s0 == 4 && !wcsncmp(s0, L"true", 4));
            if (!wcsncmp(p, L"mic", 3)) { if (rh_dev_add(mics, n0, (size_t)(t2 - n0), false) && sel) *ms = mics->count - 1; }
            else if (!wcsncmp(p, L"cam", 3)) { if (rh_dev_add(cams, n0, (size_t)(t2 - n0), false) && sel) *cs = cams->count - 1; }
        }
        p = eol; while (*p == L'\r' || *p == L'\n') p++;
    }
}
static inline void rh_clamp_box_px(float *x, float *y, float bw, float bh, RECT wa, float edge) {
    float min_x = (float)wa.left + edge, max_x = fmaxf(min_x, (float)wa.right - edge - bw);
    float min_y = (float)wa.top + edge,  max_y = fmaxf(min_y, (float)wa.bottom - edge - bh);
    *x = roundf(fminf(fmaxf(*x, min_x), max_x)); *y = roundf(fminf(fmaxf(*y, min_y), max_y));
}
static inline bool rh_hit_handle(HgRect sel, float x, float y, int *odx, int *ody) {
    static const int kH[8][2] = { {-1,-1},{0,-1},{1,-1},{1,0},{1,1},{0,1},{-1,1},{-1,0} };
    for (int i = 0; i < 8; i++) if (hg_pt_in(rh_handle_hit_rect(sel, kH[i][0], kH[i][1]), x, y)) { *odx = kH[i][0]; *ody = kH[i][1]; return true; }
    return false;
}
#endif
