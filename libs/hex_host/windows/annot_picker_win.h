// Shared Annotate capsule tokens, voice meter (from mac/hex_glass_tokens.h), spring reuse
// (mac/annot_capsule_anim.h), and the "Send to" session picker (mac/annot_send_picker.h).
// Supports both Windows 11 dark and light themes. Zero sparkle icons.
#ifndef HEX_ANNOT_PICKER_WIN_H
#define HEX_ANNOT_PICKER_WIN_H

#include "glass_win.h"
#include <wctype.h>
#include <stdio.h>

// Bridge the 4 spring curves + hg_step_two from mac/hex_glass_tokens.h onto glass_win.h
// so mac/annot_capsule_anim.h compiles directly in C11 on Windows with zero macOS edits.
#ifndef HEX_GLASS_TOKENS_H
#define HEX_GLASS_TOKENS_H
static const HgCurve HG_C_HOVER_IN  = { 0.12, 0.0 };
static const HgCurve HG_C_HOVER_OUT = { 0.24, 0.0 };
static const HgCurve HG_C_DOWN      = { 0.11, 0.0 };
static const HgCurve HG_C_UP        = { 0.34, 0.42 };
static inline bool hg_step_two(HgTrack *t, HgCurve up, HgCurve down, double dt, double rest) {
    return hg_step(t, t->to >= t->x ? up : down, dt, rest);
}
#endif
#include "../mac/annot_capsule_anim.h"

// ---- Voice leveller & rippling meter (exact math from mac/hex_glass_tokens.h) ----
typedef struct { double room, peak, level; bool on; } AcVoice;
enum { AC_PAST = 128 };
typedef struct { AcVoice voice; double in, age, carry; float past[AC_PAST]; int head, quiet; } AcMeter;
#define AC_VOICE_TICK (1.0 / 240.0)
#define AC_RIPPLE     0.036
#define AC_STALE      0.15

static inline double ac_db(double rms) { return 20.0 * log10((rms > 0.0 ? rms : 0.0) + 1e-6); }
static inline double ac_voice_level(double rms) { return hg_unit((ac_db(rms) + 58.0) / 40.0); }
static inline void ac_follow(double *v, double to, double tau) { *v += (to - *v) * (1.0 - exp(-AC_VOICE_TICK / tau)); }
static inline void ac_voice_tick(AcVoice *v, double rms) {
    if (!v->on) *v = (AcVoice){ -55.0, -30.0, 0.0, true };
    double db = fmax(-120.0, ac_db(rms));
    ac_follow(&v->room, db, db < v->room ? 0.3 : 6.0);
    double base = fmax(v->room, -60.0), least = base + 16.0;
    ac_follow(&v->peak, db > v->peak ? db : least, db > v->peak ? 0.04 : 3.0);
    v->peak = fmax(v->peak, least);
    double low = fmax(base + 5.0, v->peak - 24.0);
    double to = hg_unit((db - low) / fmax(1.0, v->peak - low)) * (0.62 + 0.38 * ac_voice_level(rms));
    ac_follow(&v->level, to, to > v->level ? 0.035 : 0.13);
    if (to == 0.0 && v->level < 0.002) v->level = 0.0;
}
static inline void ac_meter_feed(AcMeter *m, double rms) { m->in = isfinite(rms) ? rms : 0.0; m->age = 0.0; }
static inline bool ac_meter_step(AcMeter *m, double dt) {
    m->age += dt;
    if (m->age > AC_STALE) m->in = 0.0;
    m->carry = fmin(m->carry + dt, 0.1);
    for (; m->carry >= AC_VOICE_TICK; m->carry -= AC_VOICE_TICK) {
        ac_voice_tick(&m->voice, m->in);
        m->head = (m->head + 1) % AC_PAST;
        m->past[m->head] = (float)m->voice.level;
        m->quiet = m->voice.level > 0.0 ? 0 : (m->quiet < AC_PAST ? m->quiet + 1 : AC_PAST);
    }
    return m->quiet < AC_PAST;
}
static inline double ac_meter_ago(const AcMeter *m, double sec) {
    double at = fmin(sec / AC_VOICE_TICK, AC_PAST - 2.0);
    int i = (int)at, a = (m->head + AC_PAST - i) % AC_PAST, b = (a + AC_PAST - 1) % AC_PAST;
    return m->past[a] + (m->past[b] - m->past[a]) * (at - i);
}
static inline double ac_meter_bar(const AcMeter *m, int i, int n, double now, bool still) {
    double mid = (n - 1) * 0.5, off = fabs(i - mid), u = off / (mid + 1.0);
    double own = still ? 1.0 : 0.84 + 0.16 * sin(now * 2.0 * HG_PI * (1.9 + 0.37 * ((i * 5) % n) / n * 4.0) + 2.4 * i);
    double swell = still ? 0.04 : 0.045 + 0.04 * sin(now * 2.0 * HG_PI * 0.4 - 0.7 * off);
    return hg_unit(fmax(ac_meter_ago(m, off * AC_RIPPLE) * (1.0 - 0.66 * u * u) * own, swell));
}

// ---- Shared geometry & color constants (mac/annot_capsule_draw.h + annot_send_picker.h) ----
#define AC_H           44.0f
#define AC_R           22.0f
#define AC_INSET       6.0f
#define AC_BTN_H       32.0f
#define AC_CHIP_R      16.0f
#define AC_TOP_GAP     12.0f
#define AC_PAD_X       32.0f
#define AC_PAD_TOP     24.0f
#define AC_PAD_BOT     36.0f
#define AC_SHEET_W     400.0f
#define AC_FIELD_H     32.0f
#define AC_ROW_H       36.0f
#define AC_FIELD_GAP   4.0f
#define AC_HEADER_H    26.0f
#define AC_FOOT_GAP    13.0f
#define AC_SPINE       19.0f
#define AC_SPINE_TEXT  41.0f
#define AC_KEY         20.0f
#define AC_SWITCH_W    34.0f
#define AC_SWITCH_H    20.0f
#define AC_CARET_HALF  0.53
#define AC_CARET_REST  60.0
#define AC_MAX_SESSIONS      500
#define AC_MAX_VISIBLE_ROWS  7
#define AC_MAX_PICKER_SLOTS  (AC_MAX_VISIBLE_ROWS + 3)
#define AC_MAX_QUERY         120
#define AC_MAX_ALWAYS_SCOPES 16
#define AC_MAX_ALWAYS_DESTS  4

enum { AC_SK_NONE = 0, AC_SK_SITE = 1, AC_SK_FOLDER = 2, AC_SK_APP = 3 };
enum { AC_DK_SESSION = 0, AC_DK_PROJECT = 1 };
enum { AC_KG_GLOBE = 1, AC_KG_FOLDER = 2, AC_KG_APP = 3, AC_KG_CHAT = 4 };
enum { AC_INK = 0xFF3B30u, AC_LASER = 0xFF2930u, AC_LASER_HOT = 0xFFF7F7u, AC_CORAL = 0xFF7A6Eu };
enum { AC_CTL_QUIET = 0, AC_CTL_SOFT, AC_CTL_SOLID, AC_CTL_STOP };
enum {
    AC_HIT_NONE = 0, AC_HIT_PEN = 1, AC_HIT_STOP = 2, AC_HIT_X = 3, AC_HIT_DISCARD = 4, AC_HIT_KEEP = 5,
    AC_HIT_THUMB = 6, AC_HIT_COPY = 7, AC_HIT_SEND = 8, AC_HIT_CHEVRON = 9, AC_HIT_DISMISS = 10,
    AC_HIT_ALWAYS_POST = 11, AC_HIT_UNDO = 12, AC_HIT_ALWAYS_TOGGLE = 13, AC_HIT_SEARCH = 14,
    AC_HIT_ALWAYS_LEFT = 15, AC_HIT_ALWAYS_SAVE = 16,
    AC_HIT_ALWAYS_SCOPE = 20, // 20..35
    AC_HIT_ALWAYS_DEST = 40,  // 40..43
    AC_HIT_PILL_BG = 50, AC_HIT_DROP_BG = 51, AC_HIT_ROW = 100,
};

static inline HgColor ac_mix(uint32_t h0, float a0, uint32_t h1, float a1, float t) {
    float u = hg_clampf(t, 0.0f, 1.0f), iu = 1.0f - u;
    HgColor c0 = hg_rgba(h0, a0), c1 = hg_rgba(h1, a1);
    return (HgColor){ c0.r * iu + c1.r * u, c0.g * iu + c1.g * u, c0.b * iu + c1.b * u, c0.a * iu + c1.a * u };
}
static inline HgColor ac_ink(bool dark, float a) { return dark ? hg_rgba(0xFFFFFFu, a) : hg_rgba(0x101016u, a); }
static inline void ac_draw_control(HgGfx *g, HgRect r, float rad, int kind, float hov, float prs, float on, bool dark, float alpha) {
    float h = hg_clampf(hov, 0, 1), p = hg_clampf(prs, 0, 1), o = hg_clampf(on, 0, 1);
    HgColor c;
    if (kind == AC_CTL_STOP) c = ac_mix(HG_RED, 1.0f, p > 0.0f ? 0xC4261Eu : 0xFF6A60u, 1.0f, p > 0.0f ? p : 0.55f * h);
    else if (kind == AC_CTL_SOLID) c = ac_ink(dark, dark ? (0.93f + 0.07f * h - 0.16f * p) : (0.89f + 0.10f * h - 0.14f * p));
    else {
        float a = (kind == AC_CTL_SOFT ? 0.12f : 0.0f) + HG_ON * o;
        a += (1.0f - 0.6f * o) * (h * (kind == AC_CTL_SOFT ? 0.06f : HG_HOVER) + p * (HG_PRESS - HG_HOVER));
        if (!dark) a *= 0.62f;
        if (a < 0.004f) return;
        c = ac_ink(dark, a);
    }
    c.a *= alpha;
    hg_fill_rrect(g, r, rad, c);
}
static inline HgColor ac_control_ink(int kind, float hov, float on, bool quiet, bool dark, float alpha) {
    if (kind == AC_CTL_STOP) return hg_rgba(0xFFFFFFu, alpha);
    if (kind == AC_CTL_SOLID) return dark ? hg_rgba(0x101014u, 0.95f * alpha) : hg_rgba(0xFFFFFFu, 0.98f * alpha);
    float up = fmaxf(hg_clampf(hov, 0, 1), hg_clampf(on, 0, 1)), low = quiet ? HG_INK_2 : 0.88f;
    return ac_ink(dark, (low + (HG_INK + 0.03f - low) * up) * alpha);
}
static inline void ac_draw_switch(HgGfx *g, HgRect r, float on, bool dark, float alpha) {
    float t = hg_clampf(on, 0, 1), rh = hg_rh(r), kr = rh * 0.5f - 2.0f;
    float kx = r.l + 2.0f + kr + (hg_rw(r) - 4.0f - 2.0f * kr) * t, cy = (r.t + r.b) * 0.5f;
    HgColor tr = dark ? ac_mix(0xFFFFFFu, 0.20f, HG_GREEN, 1.0f, t) : ac_mix(0x000000u, 0.16f, 0x28B84Du, 1.0f, t);
    tr.a *= alpha;
    hg_fill_rrect(g, r, rh * 0.5f, tr);
    hg_fill_ellipse(g, kx, cy + 0.8f, kr + 1.4f, kr + 1.4f, hg_gray(0, 0.22f * alpha));
    hg_fill_ellipse(g, kx, cy, kr, kr, hg_rgba(0xFFFFFFu, alpha));
}
static inline float ac_text_w(HgGfx *g, const wchar_t *s, float sz, UINT32 wt, int flags) {
    float w = 0.0f;
    if (s && s[0]) hg_measure_text(g, s, sz, wt, 0.0f, flags, 0.0f, &w, NULL);
    return w;
}

// ---- Parsed session row & sessions_tsv parser ----
// Optional header: "#meta\tscope=<label>\tundo_ms=<ms>\talways=<0|1|2>\n"
// Session rows:    "id\ttitle\tdirectory[\tsuggested(0|1)\treason]\n" (2-col compat)
typedef struct {
    wchar_t *sid, *title, *dir, *reason;
    bool     suggested;
    uint64_t orig_index;
} AcSessionRow;

typedef struct {
    int      kind; // AC_SK_*
    wchar_t *label, *detail, *bundle_id;
    bool     is_default;
} AcScopeRow;

typedef struct {
    int      kind; // AC_DK_*
    wchar_t *label, *detail;
    bool     is_default;
} AcDestRow;

typedef struct {
    AcSessionRow *rows; // heap-allocated on demand (up to AC_MAX_SESSIONS) to keep UI stack frames small
    int           count, cap;
    AcScopeRow    scopes[AC_MAX_ALWAYS_SCOPES];
    int           scope_n;
    AcDestRow     dests[AC_MAX_ALWAYS_DESTS];
    int           dest_n;
    wchar_t      *scope;
    int           scope_kind;
    uint64_t      undo_ms;
    int           always_state; // 0 = hidden, 1 = offer "Always…", 2 = saved "Always (check)"
    int           saved_scope, saved_dest;
} AcParsedSessions;

static inline wchar_t *ac_wdup_trim(const wchar_t *s, size_t n) {
    while (n > 0 && (s[0] == L' ' || s[0] == L'\t' || s[0] == L'\r')) { s++; n--; }
    while (n > 0 && (s[n - 1] == L' ' || s[n - 1] == L'\t' || s[n - 1] == L'\r')) n--;
    wchar_t *out = (wchar_t *)malloc((n + 1u) * sizeof(wchar_t));
    if (!out) return NULL;
    if (n) memcpy(out, s, n * sizeof(wchar_t));
    out[n] = L'\0';
    return out;
}
static inline wchar_t *ac_wdup(const wchar_t *s) {
    if (!s) s = L"";
    size_t n = wcslen(s);
    wchar_t *o = (wchar_t *)malloc((n + 1u) * sizeof(wchar_t));
    if (o) memcpy(o, s, (n + 1u) * sizeof(wchar_t));
    return o;
}
static inline const wchar_t *ac_ws(const wchar_t *s) { return s ? s : L""; }
static inline void ac_row_free(AcSessionRow *r) {
    free(r->sid); free(r->title); free(r->dir); free(r->reason);
    memset(r, 0, sizeof(*r));
}
static inline void ac_scope_row_free(AcScopeRow *r) {
    free(r->label); free(r->detail); free(r->bundle_id);
    memset(r, 0, sizeof(*r));
}
static inline void ac_dest_row_free(AcDestRow *r) {
    free(r->label); free(r->detail);
    memset(r, 0, sizeof(*r));
}
static inline int ac_parse_scope_kind_w(const wchar_t *s, size_t n) {
    while (n > 0 && (s[0] == L' ' || s[0] == L'\t' || s[0] == L'\r')) { s++; n--; }
    while (n > 0 && (s[n - 1] == L' ' || s[n - 1] == L'\t' || s[n - 1] == L'\r')) n--;
    if (n == 4 && !wcsncmp(s, L"site", 4)) return AC_SK_SITE;
    if (n == 6 && !wcsncmp(s, L"folder", 6)) return AC_SK_FOLDER;
    if (n == 3 && !wcsncmp(s, L"app", 3)) return AC_SK_APP;
    return AC_SK_NONE;
}
static inline int ac_scope_glyph_w(int kind, const wchar_t *scope) {
    if (kind == AC_SK_SITE) return AC_KG_GLOBE;
    if (kind == AC_SK_FOLDER) return AC_KG_FOLDER;
    if (kind == AC_SK_APP) return AC_KG_APP;
    if (scope && (wcschr(scope, L'.') || wcschr(scope, L':'))) return AC_KG_GLOBE;
    return AC_KG_APP;
}
static inline int ac_split_tabs_w(const wchar_t *p, const wchar_t *le, const wchar_t **cp, size_t *cn, int max_c) {
    int nc = 0;
    const wchar_t *c = p;
    while (nc < max_c) {
        const wchar_t *tb = c;
        while (tb < le && *tb != L'\t') tb++;
        cp[nc] = c; cn[nc] = (size_t)(tb - c); nc++;
        if (tb == le) break;
        c = tb + 1;
    }
    return nc;
}
static inline void ac_parsed_free(AcParsedSessions *p) {
    for (int i = 0; i < p->count; i++) ac_row_free(&p->rows[i]);
    for (int i = 0; i < p->scope_n; i++) ac_scope_row_free(&p->scopes[i]);
    for (int i = 0; i < p->dest_n; i++) ac_dest_row_free(&p->dests[i]);
    free(p->rows);
    free(p->scope);
    memset(p, 0, sizeof(*p));
}
static inline const wchar_t *ac_path_leaf(const wchar_t *p) {
    if (!p || !p[0]) return L"";
    size_t n = wcslen(p);
    while (n > 1 && (p[n - 1] == L'/' || p[n - 1] == L'\\')) n--;
    const wchar_t *leaf = p;
    for (size_t i = 0; i < n; i++) if (p[i] == L'/' || p[i] == L'\\') leaf = p + i + 1;
    return leaf;
}
static inline wchar_t *ac_wdup_leaf(const wchar_t *p) {
    const wchar_t *leaf = ac_path_leaf(p);
    size_t n = wcslen(leaf);
    while (n > 0 && (leaf[n - 1] == L'/' || leaf[n - 1] == L'\\')) n--;
    return ac_wdup_trim(leaf, n);
}
static inline void ac_parse_sessions_tsv(const wchar_t *tsv, AcParsedSessions *out) {
    memset(out, 0, sizeof(*out));
    out->scope = ac_wdup(L"");
    if (!tsv || !tsv[0]) return;
    size_t total = wcslen(tsv);
    if (total > 0 && tsv[total - 1] == L'\n') total--;
    const wchar_t *p = tsv, *end = tsv + total;
    uint64_t row_idx = 0;
    while (p <= end) {
        const wchar_t *nl = p;
        while (nl < end && *nl != L'\n') nl++;
        size_t ln = (size_t)(nl - p);
        if (ln > 0 && p[ln - 1] == L'\r') ln--;
        if (ln == 0) { row_idx++; if (nl == end) break; p = nl + 1; continue; }
        if (ln >= 6 && !wcsncmp(p, L"#meta\t", 6)) {
            const wchar_t *k = p + 6, *le = p + ln;
            while (k < le) {
                const wchar_t *tb = k; while (tb < le && *tb != L'\t') tb++;
                size_t kn = (size_t)(tb - k);
                if (kn >= 6 && !wcsncmp(k, L"scope=", 6)) {
                    free(out->scope); out->scope = ac_wdup_trim(k + 6, kn - 6);
                } else if (kn >= 8 && !wcsncmp(k, L"undo_ms=", 8)) {
                    wchar_t *tmp = ac_wdup_trim(k + 8, kn - 8);
                    long long v = tmp ? _wcstoi64(tmp, NULL, 10) : 0;
                    free(tmp);
                    out->undo_ms = v > 0 ? (uint64_t)(v > 300000LL ? 300000LL : v) : 0u;
                } else if (kn >= 11 && !wcsncmp(k, L"scope_kind=", 11)) {
                    out->scope_kind = ac_parse_scope_kind_w(k + 11, kn - 11);
                } else if (kn >= 7 && !wcsncmp(k, L"always=", 7)) {
                    wchar_t *tmp = ac_wdup_trim(k + 7, kn - 7);
                    long a = tmp ? wcstol(tmp, NULL, 10) : 0;
                    free(tmp);
                    out->always_state = (a >= 0 && a <= 2) ? (int)a : 0;
                } else if (kn >= 12 && !wcsncmp(k, L"saved_scope=", 12)) {
                    wchar_t *tmp = ac_wdup_trim(k + 12, kn - 12);
                    long v = tmp ? wcstol(tmp, NULL, 10) : 0;
                    free(tmp);
                    out->saved_scope = (v >= 0 && v < AC_MAX_ALWAYS_SCOPES) ? (int)v : 0;
                } else if (kn >= 11 && !wcsncmp(k, L"saved_dest=", 11)) {
                    wchar_t *tmp = ac_wdup_trim(k + 11, kn - 11);
                    long v = tmp ? wcstol(tmp, NULL, 10) : 0;
                    free(tmp);
                    out->saved_dest = (v >= 0 && v < AC_MAX_ALWAYS_DESTS) ? (int)v : 0;
                }
                k = tb < le ? tb + 1 : le;
            }
            if (nl == end) break;
            p = nl + 1;
            continue;
        }
        if (ln >= 7 && !wcsncmp(p, L"#scope\t", 7)) {
            if (out->scope_n < AC_MAX_ALWAYS_SCOPES) {
                const wchar_t *cp[6] = { 0 }; size_t cn[6] = { 0 };
                int nc = ac_split_tabs_w(p, p + ln, cp, cn, 6);
                if (nc >= 3) {
                    wchar_t *lbl = ac_wdup_trim(cp[2], cn[2]);
                    if (lbl && lbl[0]) {
                        AcScopeRow *sr = &out->scopes[out->scope_n++];
                        int sk = ac_parse_scope_kind_w(cp[1], cn[1]);
                        sr->kind = sk == AC_SK_NONE ? AC_SK_APP : sk;
                        sr->label = lbl;
                        sr->detail = nc >= 4 ? ac_wdup_trim(cp[3], cn[3]) : ac_wdup(L"");
                        sr->bundle_id = nc >= 5 ? ac_wdup_trim(cp[4], cn[4]) : ac_wdup(L"");
                        wchar_t *df = nc >= 6 ? ac_wdup_trim(cp[5], cn[5]) : NULL;
                        sr->is_default = df && !wcscmp(df, L"1");
                        free(df);
                    } else { free(lbl); }
                }
            }
            if (nl == end) break;
            p = nl + 1;
            continue;
        }
        if (ln >= 6 && !wcsncmp(p, L"#dest\t", 6)) {
            if (out->dest_n < AC_MAX_ALWAYS_DESTS) {
                const wchar_t *cp[5] = { 0 }; size_t cn[5] = { 0 };
                int nc = ac_split_tabs_w(p, p + ln, cp, cn, 5);
                if (nc >= 3) {
                    wchar_t *lbl = ac_wdup_trim(cp[2], cn[2]);
                    if (lbl && lbl[0]) {
                        AcDestRow *dr = &out->dests[out->dest_n++];
                        wchar_t *kd = ac_wdup_trim(cp[1], cn[1]);
                        dr->kind = (kd && !wcscmp(kd, L"project")) ? AC_DK_PROJECT : AC_DK_SESSION;
                        free(kd);
                        dr->label = lbl;
                        dr->detail = nc >= 4 ? ac_wdup_trim(cp[3], cn[3]) : ac_wdup(L"");
                        wchar_t *df = nc >= 5 ? ac_wdup_trim(cp[4], cn[4]) : NULL;
                        dr->is_default = df && !wcscmp(df, L"1");
                        free(df);
                    } else { free(lbl); }
                }
            }
            if (nl == end) break;
            p = nl + 1;
            continue;
        }
        uint64_t cur_idx = row_idx++;
        if (out->count < AC_MAX_SESSIONS) {
            const wchar_t *cp[5] = { 0 }; size_t cn[5] = { 0 };
            int nc = ac_split_tabs_w(p, p + ln, cp, cn, 5);
            AcSessionRow r = { 0 };
            if (nc >= 3) {
                r.sid = ac_wdup_trim(cp[0], cn[0]);
                r.title = ac_wdup_trim(cp[1], cn[1]);
                r.dir = ac_wdup_trim(cp[2], cn[2]);
                if (!r.title || !r.title[0]) {
                    free(r.title);
                    r.title = (r.sid && r.sid[0]) ? ac_wdup(r.sid) : ac_wdup_leaf(r.dir);
                }
                if (nc >= 4) {
                    wchar_t *sg = ac_wdup_trim(cp[3], cn[3]);
                    r.suggested = sg && !wcscmp(sg, L"1");
                    free(sg);
                }
                r.reason = nc >= 5 ? ac_wdup_trim(cp[4], cn[4]) : ac_wdup(L"");
            } else {
                r.sid = ac_wdup(L"");
                r.title = ac_wdup_trim(cp[0], cn[0]);
                r.dir = nc > 1 ? ac_wdup_trim(cp[1], cn[1]) : ac_wdup(L"");
                r.reason = ac_wdup(L"");
            }
            if (r.title && r.title[0]) {
                if (out->count == out->cap) {
                    int ncap = out->cap ? out->cap * 2 : 16;
                    if (ncap > AC_MAX_SESSIONS) ncap = AC_MAX_SESSIONS;
                    AcSessionRow *nr = (AcSessionRow *)realloc(out->rows, (size_t)ncap * sizeof(*nr));
                    if (nr) { out->rows = nr; out->cap = ncap; }
                }
                if (out->count < out->cap) { r.orig_index = cur_idx; out->rows[out->count++] = r; }
                else ac_row_free(&r);
            } else ac_row_free(&r);
        }
        if (nl == end) break;
        p = nl + 1;
    }
}

// ---- Picker state, filtering, springs, layout & keyboard ----
typedef struct { int kind; int filt_idx; bool is_sug_hdr; HgRect rect; } AcPickerSlot; // 0=hdr,1=row,2=empty
typedef struct {
    AcSessionRow *all; // owned heap array moved from AcParsedSessions (up to AC_MAX_SESSIONS)
    int           all_n;
    int           filt[AC_MAX_SESSIONS]; // indices into `all`
    int           filt_n;
    wchar_t       query[AC_MAX_QUERY + 1];
    wchar_t       last_query[AC_MAX_QUERY + 1];
    wchar_t      *scope;
    int           scope_kind;
    int           selected, scroll_top;
    bool          always_checked, shift_held;
    HgTrack       open, turn, tick;
    double        wait, caret_origin_sec;
    AcPickerSlot  slots[AC_MAX_PICKER_SLOTS];
    int           slot_n;
    HgRect        search_r, always_r;
    float         cached_h;
} AcPicker;

static inline void ac_picker_free(AcPicker *pk) {
    for (int i = 0; i < pk->all_n; i++) ac_row_free(&pk->all[i]);
    free(pk->all);
    free(pk->scope);
    memset(pk, 0, sizeof(*pk));
}
static inline bool ac_wcontains_i_n(const wchar_t *hay, const wchar_t *needle_low, size_t nn) {
    if (nn == 0) return true;
    if (!hay || !hay[0]) return false;
    size_t hn = wcslen(hay);
    if (hn < nn) return false;
    for (size_t i = 0; i + nn <= hn; i++) {
        size_t j = 0;
        while (j < nn && towlower((wint_t)hay[i + j]) == (wint_t)needle_low[j]) j++;
        if (j == nn) return true;
    }
    return false;
}
static inline void ac_picker_refilter(AcPicker *pk) {
    size_t qn = 0;
    while (qn < AC_MAX_QUERY && pk->query[qn]) qn++;
    pk->query[qn] = L'\0';
    if (wcscmp(pk->query, pk->last_query) != 0) {
        memcpy(pk->last_query, pk->query, (qn + 1u) * sizeof(wchar_t));
        pk->selected = pk->scroll_top = 0;
    }
    wchar_t qlow[AC_MAX_QUERY + 1];
    for (size_t i = 0; i < qn; i++) qlow[i] = (wchar_t)towlower((wint_t)pk->query[i]);
    qlow[qn] = L'\0';
    enum { AC_MAX_TOKS = AC_MAX_QUERY / 2 + 1 };
    const wchar_t *tok[AC_MAX_TOKS];
    size_t tlen[AC_MAX_TOKS];
    int tn = 0;
    for (size_t i = 0; i < qn && tn < AC_MAX_TOKS; ) {
        while (i < qn && iswspace((wint_t)qlow[i])) i++;
        size_t start = i;
        while (i < qn && !iswspace((wint_t)qlow[i])) i++;
        if (i > start) { tok[tn] = qlow + start; tlen[tn] = i - start; tn++; }
    }
    int rec[AC_MAX_SESSIONS], rn = 0;
    pk->filt_n = 0;
    for (int i = 0; i < pk->all_n && i < AC_MAX_SESSIONS; i++) {
        const AcSessionRow *r = &pk->all[i];
        bool hit = true;
        for (int t = 0; t < tn; t++) {
            if (!ac_wcontains_i_n(r->title, tok[t], tlen[t]) &&
                !ac_wcontains_i_n(r->dir, tok[t], tlen[t]) &&
                !ac_wcontains_i_n(r->reason, tok[t], tlen[t]) &&
                !ac_wcontains_i_n(r->sid, tok[t], tlen[t])) {
                hit = false;
                break;
            }
        }
        if (!hit) continue;
        if (r->suggested) pk->filt[pk->filt_n++] = i; else rec[rn++] = i;
    }
    for (int i = 0; i < rn; i++) pk->filt[pk->filt_n++] = rec[i];
    if (pk->filt_n == 0) { pk->selected = pk->scroll_top = 0; return; }
    if (pk->selected >= pk->filt_n) pk->selected = pk->filt_n - 1;
    if (pk->selected < 0) pk->selected = 0;
    int max_top = pk->filt_n > AC_MAX_VISIBLE_ROWS ? (pk->filt_n - AC_MAX_VISIBLE_ROWS) : 0;
    if (pk->scroll_top > max_top) pk->scroll_top = max_top;
    if (pk->scroll_top < 0) pk->scroll_top = 0;
    if (pk->selected < pk->scroll_top) pk->scroll_top = pk->selected;
    if (pk->selected >= pk->scroll_top + AC_MAX_VISIBLE_ROWS) pk->scroll_top = pk->selected - AC_MAX_VISIBLE_ROWS + 1;
}
static inline void ac_picker_take(AcPicker *pk, AcParsedSessions *ps) {
    for (int i = 0; i < pk->all_n; i++) ac_row_free(&pk->all[i]);
    free(pk->all);
    pk->all = ps->rows;
    pk->all_n = ps->count;
    ps->rows = NULL;
    ps->count = ps->cap = 0;
    free(pk->scope);
    pk->scope = ps->scope ? ps->scope : ac_wdup(L"");
    ps->scope = NULL;
    pk->scope_kind = ps->scope_kind;
    ac_picker_refilter(pk);
}
static inline void ac_picker_reset_open(AcPicker *pk, double now_sec) {
    pk->query[0] = pk->last_query[0] = L'\0'; pk->selected = pk->scroll_top = 0;
    pk->always_checked = pk->shift_held = false;
    pk->tick = hg_at(0.0); pk->wait = AC_WAIT; pk->caret_origin_sec = now_sec;
    ac_picker_refilter(pk);
}
static inline void ac_picker_move(AcPicker *pk, int delta) {
    if (pk->filt_n <= 0) { pk->selected = pk->scroll_top = 0; return; }
    pk->selected = (pk->selected + delta) % pk->filt_n;
    if (pk->selected < 0) pk->selected += pk->filt_n;
    if (pk->selected < pk->scroll_top) pk->scroll_top = pk->selected;
    if (pk->selected >= pk->scroll_top + AC_MAX_VISIBLE_ROWS) pk->scroll_top = pk->selected - AC_MAX_VISIBLE_ROWS + 1;
}
static inline const AcSessionRow *ac_picker_selected(const AcPicker *pk) {
    return (pk->selected >= 0 && pk->selected < pk->filt_n) ? &pk->all[pk->filt[pk->selected]] : NULL;
}
static inline bool ac_picker_step(AcPicker *pk, double dt, bool reduced) {
    if (reduced) { pk->turn = hg_at(pk->turn.to); pk->wait = 0.0; }
    bool mv = hg_step(&pk->turn, AC_C_SHELL, dt, 0.004);
    pk->tick.to = (pk->always_checked || pk->shift_held) ? 1.0 : 0.0;
    mv |= hg_step(&pk->tick, AC_C_SWAP, dt, 0.004);
    if (pk->open.to > pk->open.x && pk->wait > 0.0) { pk->wait -= dt; return true; }
    return hg_step_two(&pk->open, reduced ? AC_C_REDUCED : AC_C_IN, reduced ? AC_C_REDUCED : AC_C_OUT, dt, 0.004) || mv;
}
static inline bool ac_picker_caret_on(const AcPicker *pk, double now_sec) {
    double since = fmax(0.0, now_sec - pk->caret_origin_sec);
    return since >= AC_CARET_REST || fmod(since, 2.0 * AC_CARET_HALF) < AC_CARET_HALF;
}
static inline float ac_picker_layout(AcPicker *pk, float w) {
    pk->slot_n = 0;
    float iw = fmaxf(1.0f, w - 2.0f * AC_INSET), y = AC_FIELD_H + AC_FIELD_GAP;
    pk->search_r = hg_rc(AC_INSET, 0.0f, iw, AC_FIELD_H);
    if (pk->filt_n == 0) {
        pk->slots[pk->slot_n++] = (AcPickerSlot){ 2, -1, false, hg_rc(AC_INSET, y, iw, AC_ROW_H) };
        y += AC_ROW_H;
    } else {
        int end = pk->scroll_top + AC_MAX_VISIBLE_ROWS;
        if (end > pk->filt_n) end = pk->filt_n;
        int last_sec = -1;
        for (int i = pk->scroll_top; i < end && pk->slot_n < AC_MAX_PICKER_SLOTS; i++) {
            int sec = pk->all[pk->filt[i]].suggested ? 1 : 0;
            if (sec != last_sec) {
                pk->slots[pk->slot_n++] = (AcPickerSlot){ 0, -1, sec == 1, hg_rc(AC_INSET, y, iw, AC_HEADER_H) };
                y += AC_HEADER_H; last_sec = sec;
            }
            if (pk->slot_n < AC_MAX_PICKER_SLOTS) {
                pk->slots[pk->slot_n++] = (AcPickerSlot){ 1, i, false, hg_rc(AC_INSET, y, iw, AC_ROW_H) };
                y += AC_ROW_H;
            }
        }
    }
    pk->always_r = (HgRect){ 0, 0, 0, 0 };
    if (pk->scope && pk->scope[0]) {
        pk->always_r = hg_rc(AC_INSET, y + AC_FOOT_GAP, iw, AC_ROW_H);
        y = pk->always_r.b;
    }
    pk->cached_h = y + AC_INSET;
    return pk->cached_h;
}
static inline int ac_picker_hit_local(const AcPicker *pk, float lx, float ly, float h) {
    if (hg_pt_in(pk->search_r, lx, ly)) return AC_HIT_SEARCH;
    if (hg_rh(pk->always_r) > 0.0f && hg_pt_in(pk->always_r, lx, ly - (h - pk->cached_h))) return AC_HIT_ALWAYS_TOGGLE;
    for (int i = 0; i < pk->slot_n; i++)
        if (pk->slots[i].kind == 1 && hg_pt_in(pk->slots[i].rect, lx, ly)) return AC_HIT_ROW + pk->slots[i].filt_idx;
    return AC_HIT_DROP_BG;
}
static inline bool ac_picker_handle_vk(AcPicker *pk, UINT vk, bool ctrl, bool shift, double now_sec,
                                       bool *out_close, bool *out_send, bool *out_rem) {
    *out_close = *out_send = *out_rem = false;
    pk->shift_held = shift;
    if (vk == VK_ESCAPE) { *out_close = true; return true; }
    if (vk == VK_UP)   { ac_picker_move(pk, -1); return true; }
    if (vk == VK_DOWN) { ac_picker_move(pk, 1);  return true; }
    if (vk == VK_RETURN) {
        if (ac_picker_selected(pk)) { *out_send = true; *out_rem = shift || pk->always_checked; }
        return true;
    }
    if (vk == VK_BACK) {
        size_t n = wcslen(pk->query);
        if (n > 0) {
            if (ctrl && shift) n = 0;
            else if (ctrl) {
                while (n > 0 && iswspace(pk->query[n - 1])) n--;
                while (n > 0 && !iswspace(pk->query[n - 1])) n--;
            } else {
                n--;
                if (n > 0 && pk->query[n] >= 0xDC00 && pk->query[n] <= 0xDFFF &&
                    pk->query[n - 1] >= 0xD800 && pk->query[n - 1] <= 0xDBFF) n--;
            }
            pk->query[n] = L'\0';
            pk->selected = pk->scroll_top = 0; pk->caret_origin_sec = now_sec;
            ac_picker_refilter(pk);
        }
        return true;
    }
    if (ctrl && !shift && vk == 'A') {
        pk->query[0] = L'\0';
        pk->selected = pk->scroll_top = 0; pk->caret_origin_sec = now_sec;
        ac_picker_refilter(pk);
        return true;
    }
    return false;
}
static inline bool ac_picker_handle_char(AcPicker *pk, wchar_t ch, double now_sec) {
    if (ch < 0x20 || ch == 0x7F || (ch >= 0xF700 && ch <= 0xF8FF)) return false;
    size_t n = wcslen(pk->query);
    if (n < AC_MAX_QUERY) {
        pk->query[n] = ch; pk->query[n + 1] = L'\0';
        pk->selected = pk->scroll_top = 0; pk->caret_origin_sec = now_sec;
        ac_picker_refilter(pk);
    }
    return true;
}

// ---- Vector kind glyphs (globe, folder, app window, chat bubble) ----
static inline void ac_draw_kind_glyph(HgGfx *g, int glyph, float cx, float cy, float sz, HgColor c) {
    if (c.a <= 0.004f || !g || !g->rt) return;
    float r = sz * 0.44f, lw = fmaxf(1.15f, sz * 0.085f);
    if (glyph == AC_KG_GLOBE) {
        HgEllipse eo = { { cx, cy }, r, r }, ei = { { cx, cy }, r * 0.48f, r };
        HgCom *br = hg_col(g, c);
        HG_CALL(g->rt, 20, void, (HgCom *, const HgEllipse *, HgCom *, float, HgCom *))(g->rt, &eo, br, lw, NULL);
        HG_CALL(g->rt, 20, void, (HgCom *, const HgEllipse *, HgCom *, float, HgCom *))(g->rt, &ei, br, lw * 0.85f, NULL);
        hg_draw_line(g, (HgPt){ cx - r, cy }, (HgPt){ cx + r, cy }, lw * 0.85f, c, false);
    } else if (glyph == AC_KG_FOLDER) {
        float l = cx - r, rt = cx + r, t = cy - r * 0.72f, b = cy + r * 0.76f, sh = t + r * 0.34f;
        HgPt pts[7] = { { l, t }, { l + r * 0.72f, t }, { l + r * 1.02f, sh }, { rt, sh }, { rt, b }, { l, b }, { l, t } };
        hg_draw_path(g, pts, 7, false, lw, c);
    } else if (glyph == AC_KG_CHAT) {
        float l = cx - r, rt = cx + r, t = cy - r * 0.72f, b = cy + r * 0.46f;
        HgPt pts[8] = { { l, t }, { rt, t }, { rt, b }, { cx - r * 0.12f, b },
                        { cx - r * 0.56f, cy + r * 0.86f }, { cx - r * 0.52f, b }, { l, b }, { l, t } };
        hg_draw_path(g, pts, 8, false, lw, c);
    } else {
        float h = r * 1.54f;
        hg_stroke_rrect(g, hg_rc(cx - r, cy - h * 0.5f, r * 2.0f, h), 2.0f, lw, c);
        hg_draw_line(g, (HgPt){ cx - r, cy - h * 0.18f }, (HgPt){ cx + r, cy - h * 0.18f }, lw * 0.85f, c, false);
    }
}

// ---- Picker drawing (origin at sheet's top-left = (ox, oy)) ----
static inline void ac_draw_keycap(HgGfx *g, HgRect r, bool shift, float lit, bool dark, float alpha) {
    uint32_t gr = dark ? HG_GREEN : 0x1E9E44u;
    HgColor bg = dark ? ac_mix(0xFFFFFFu, 0.14f, gr, 0.24f, lit) : ac_mix(0x101016u, 0.09f, gr, 0.18f, lit);
    HgColor ink = dark ? ac_mix(0xFFFFFFu, 0.82f, gr, 1.0f, lit) : ac_mix(0x101016u, 0.72f, gr, 1.0f, lit);
    bg.a *= alpha; ink.a *= alpha;
    hg_fill_rrect(g, r, 8.0f, bg);
    float cx = (r.l + r.r) * 0.5f, cy = (r.t + r.b) * 0.5f;
    if (shift) {
        float sx = cx - 6.5f;
        HgPt up[3] = { { sx - 3.0f, cy + 0.6f }, { sx, cy - 2.8f }, { sx + 3.0f, cy + 0.6f } };
        hg_draw_path(g, up, 3, false, 1.25f, ink);
        hg_draw_line(g, (HgPt){ sx, cy - 2.4f }, (HgPt){ sx, cy + 3.0f }, 1.25f, ink, true);
    }
    float rx = shift ? cx + 6.0f : cx;
    HgPt ret[3] = { { rx + 3.2f, cy - 2.6f }, { rx + 3.2f, cy + 1.0f }, { rx - 3.2f, cy + 1.0f } };
    HgPt ah[3]  = { { rx - 0.9f, cy - 1.3f }, { rx - 3.2f, cy + 1.0f }, { rx - 0.9f, cy + 3.2f } };
    hg_draw_path(g, ret, 3, false, 1.25f, ink);
    hg_draw_path(g, ah, 3, false, 1.25f, ink);
}
static inline void ac_draw_picker(HgGfx *g, const AcPicker *pk, float ox, float oy, float w, float h,
                                  int hover, int pressed, double now_sec, bool dark, float hair, float alpha) {
    if (alpha <= 0.004f) return;
    float slip = h - pk->cached_h;
    float foot = hg_rh(pk->always_r) > 0.0f ? (pk->always_r.t - AC_FOOT_GAP + slip) : (h - AC_INSET);
    // Search field
    HgRect sr = hg_rc(ox + pk->search_r.l, oy + pk->search_r.t, hg_rw(pk->search_r), hg_rh(pk->search_r));
    float smid = (sr.t + sr.b) * 0.5f, room = sr.r - AC_CHIP_R - (ox + AC_SPINE_TEXT);
    hg_fill_rrect(g, sr, AC_CHIP_R, dark ? hg_gray(0, 0.28f * alpha) : hg_rgba(HG_SMOKE, 0.06f * alpha));
    hg_draw_icon(g, 0xE721, hg_rc(ox + AC_SPINE - 2.0f, sr.t, 16.0f, AC_FIELD_H), 12.0f, ac_ink(dark, HG_INK_2 * alpha));
    float caret = ox + AC_SPINE_TEXT;
    if (pk->query[0]) {
        hg_draw_text(g, pk->query, hg_rc(ox + AC_SPINE_TEXT, sr.t, fmaxf(1.0f, room), AC_FIELD_H),
                     13.0f, 500u, ac_ink(dark, HG_INK * alpha), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        caret = roundf(ox + AC_SPINE_TEXT + fminf(ac_text_w(g, pk->query, 13.0f, 500u, 0), fmaxf(0.0f, room)) + 1.0f);
    } else {
        hg_draw_text(g, L"Search sessions\u2026", hg_rc(ox + AC_SPINE_TEXT + 3.5f, sr.t, fmaxf(1.0f, room - 3.5f), AC_FIELD_H),
                     13.0f, 400u, ac_ink(dark, 0.52f * alpha), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    }
    if (ac_picker_caret_on(pk, now_sec))
        hg_fill_rrect(g, hg_rc(caret, smid - 8.0f, 1.5f, 16.0f), 0.75f, ac_ink(dark, 0.90f * alpha));

    // Slots (headers, rows, empty state)
    float lit = (float)hg_unit(pk->tick.x);
    bool always = pk->always_checked || pk->shift_held;
    for (int i = 0; i < pk->slot_n; i++) {
        AcPickerSlot sl = pk->slots[i];
        float a = (float)hg_unit(1.0 + (foot - sl.rect.b) / 16.0) * alpha;
        if (a <= 0.004f) continue;
        HgRect r = hg_rc(ox + sl.rect.l, oy + sl.rect.t, hg_rw(sl.rect), hg_rh(sl.rect));
        float span = w - 2.0f * AC_SPINE;
        if (sl.kind == 0) {
            hg_draw_text(g, sl.is_sug_hdr ? L"Suggested" : L"Recent",
                         hg_rc(ox + AC_SPINE, r.t + 3.0f, span, AC_HEADER_H - 3.0f),
                         11.0f, 600u, ac_ink(dark, 0.58f * a), 0, 2, 0, 0);
        } else if (sl.kind == 2) {
            hg_draw_text(g, L"No sessions match", hg_rc(ox + AC_SPINE, r.t, span, AC_ROW_H),
                         13.0f, 400u, ac_ink(dark, 0.54f * a), 0, 2, 0, 0);
        } else {
            if (sl.filt_idx < 0 || sl.filt_idx >= pk->filt_n) continue;
            const AcSessionRow *row = &pk->all[pk->filt[sl.filt_idx]];
            int hid = AC_HIT_ROW + sl.filt_idx;
            bool on = sl.filt_idx == pk->selected;
            ac_draw_control(g, r, AC_CHIP_R, AC_CTL_QUIET, (hover == hid && !on) ? 1.0f : 0.0f,
                            pressed == hid ? 1.0f : 0.0f, on ? 1.0f : 0.0f, dark, a);
            const wchar_t *why = (row->reason && row->reason[0]) ? row->reason : ac_path_leaf(row->dir);
            float right = r.r - (AC_SPINE - AC_INSET), mid = (r.t + r.b) * 0.5f;
            if (on) {
                float side = (AC_ROW_H - AC_KEY) * 0.5f, kw = always ? 33.0f : AC_KEY;
                ac_draw_keycap(g, hg_rc(r.r - side - kw, mid - AC_KEY * 0.5f, kw, AC_KEY), always, lit, dark, a);
                right = r.r - side - kw - 9.0f;
                if (always) why = L"Always";
            }
            float rspan = fmaxf(1.0f, right - (ox + AC_SPINE)), trail = 0.0f;
            if (why && why[0]) {
                float tw = ac_text_w(g, row->title, 13.0f, 500u, 0);
                float most = fmaxf(rspan * 0.32f, rspan - tw - 14.0f);
                trail = fminf(ceilf(ac_text_w(g, why, 11.5f, 400u, 0)), fminf(most, rspan * 0.45f));
                uint32_t gr = dark ? HG_GREEN : 0x1E9E44u;
                HgColor wc = (on && always) ? (dark ? ac_mix(0xFFFFFFu, HG_INK_2, gr, 1.0f, lit)
                                                    : ac_mix(0x101016u, HG_INK_2, gr, 1.0f, lit))
                                            : ac_ink(dark, on ? 0.64f : 0.50f);
                wc.a *= a;
                hg_draw_text(g, why, hg_rc(right - trail, r.t, trail + 1.0f, AC_ROW_H),
                             11.5f, 400u, wc, HG_AL_RIGHT, HG_VA_CENTER, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
            }
            float troom = fmaxf(1.0f, rspan - (trail > 0.0f ? trail + 14.0f : 0.0f));
            hg_draw_text(g, ac_ws(row->title), hg_rc(ox + AC_SPINE, r.t, troom, AC_ROW_H),
                         13.0f, on ? 500u : 400u, ac_ink(dark, (on ? 1.0f : 0.88f) * a),
                         0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        }
    }
    if (pk->filt_n > AC_MAX_VISIBLE_ROWS && pk->slot_n > 0) {
        float top = pk->slots[0].rect.t + 4.0f;
        for (int i = 0; i < pk->slot_n; i++) {
            if (pk->slots[i].kind == 1) { top = pk->slots[i].rect.t + 2.0f; break; }
        }
        float bot_inset = hg_rh(pk->always_r) > 0.0f ? 2.0f : (AC_CHIP_R - 2.0f);
        float bot = fminf(foot, pk->slots[pk->slot_n - 1].rect.b) - bot_inset;
        float track_h = bot - top;
        if (track_h > 24.0f) {
            float thumb_h = fminf(track_h, fmaxf(20.0f, track_h * ((float)AC_MAX_VISIBLE_ROWS / (float)pk->filt_n)));
            float frac = (float)hg_unit((double)pk->scroll_top / (double)(pk->filt_n - AC_MAX_VISIBLE_ROWS));
            hg_fill_rrect(g, hg_rc(ox + roundf(w - 4.5f), oy + top + (track_h - thumb_h) * frac, 2.5f, thumb_h),
                          1.25f, ac_ink(dark, 0.24f * alpha));
        }
    }
    if (hg_rh(pk->always_r) <= 0.0f) return;
    float dy = oy + roundf(foot + AC_FOOT_GAP * 0.5f);
    hg_fill_rect(g, hg_rc(ox + AC_SPINE, dy, fmaxf(1.0f, w - 2.0f * AC_SPINE), hair), ac_ink(dark, HG_HAIR * alpha));
    HgRect ar = hg_rc(ox + pk->always_r.l, oy + pk->always_r.t + slip, hg_rw(pk->always_r), hg_rh(pk->always_r));
    ac_draw_control(g, ar, AC_CHIP_R, AC_CTL_QUIET, hover == AC_HIT_ALWAYS_TOGGLE ? 1.0f : 0.0f,
                    pressed == AC_HIT_ALWAYS_TOGGLE ? 1.0f : 0.0f, 0.0f, dark, alpha);
    float side = (AC_ROW_H - AC_SWITCH_H) * 0.5f;
    HgRect tr = hg_rc(ar.r - side - AC_SWITCH_W, (ar.t + ar.b - AC_SWITCH_H) * 0.5f, AC_SWITCH_W, AC_SWITCH_H);
    ac_draw_switch(g, tr, lit, dark, alpha);
    uint32_t grc = dark ? HG_GREEN : 0x1E9E44u;
    HgColor ic = dark ? ac_mix(0xFFFFFFu, 0.62f, grc, 0.96f, lit) : ac_mix(0x101016u, 0.58f, grc, 0.96f, lit);
    ic.a *= alpha;
    ac_draw_kind_glyph(g, ac_scope_glyph_w(pk->scope_kind, pk->scope), ox + AC_SPINE + 6.0f, (ar.t + ar.b) * 0.5f, 13.0f, ic);
    float tx = ox + AC_SPINE + 19.0f, froom = fmaxf(1.0f, tr.l - 12.0f - tx);
    wchar_t lbl[320];
    _snwprintf(lbl, 320, L"Always send from %ls", ac_ws(pk->scope));
    lbl[319] = L'\0';
    float fsz = 13.0f;
    const AcSessionRow *sel = always ? ac_picker_selected(pk) : NULL;
    if (sel && sel->title && sel->title[0]) {
        wchar_t pfx[256], hint[320];
        _snwprintf(pfx, 256, L"Always send %ls \u2192 ", ac_ws(pk->scope)); pfx[255] = L'\0';
        _snwprintf(hint, 320, L"Always send %ls \u2192 %ls", ac_ws(pk->scope), sel->title); hint[319] = L'\0';
        if (ac_text_w(g, hint, 13.0f, 400u, 0) <= froom) {
            memcpy(lbl, hint, sizeof(lbl));
        } else if (ac_text_w(g, hint, 11.5f, 400u, 0) <= froom || ac_text_w(g, pfx, 11.5f, 400u, 0) + 40.0f <= froom) {
            memcpy(lbl, hint, sizeof(lbl)); fsz = 11.5f;
        }
    }
    hg_draw_text(g, lbl, hg_rc(tx, ar.t, froom, AC_ROW_H),
                 fsz, 400u, ac_ink(dark, (0.74f + 0.22f * lit) * alpha), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
}
#endif
