// Floating Windows 11 Annotate island (Direct2D/DirectWrite on glass_win.h):
// one morphing smoked-glass pill for recording, processing, saved, sending, sent, and error,
// opening downward into the "Send to" session picker (annot_picker_win.h).
// Mirrors mac/annot_capsule_{draw,shell,view}.h. Dark + light theme, zero sparkle icons.
#ifndef HEX_ANNOT_CAPSULE_WIN_H
#define HEX_ANNOT_CAPSULE_WIN_H

#include "annot_wic_win.h"
#include "annot_canvas_win.h"

enum { AC_REC = 0, AC_PROCESSING = 1, AC_SAVED = 2, AC_SENDING = 3, AC_SENT = 4, AC_ERROR = 5 };
enum { AC_EL_ORB = 60, AC_EL_CLOCK, AC_EL_METER, AC_EL_BADGE, AC_EL_TITLE, AC_EL_DETAIL };
enum { AC_FRAMES_NONE = 0, AC_FRAMES_LOOP = 1, AC_FRAMES_METER = 2, AC_FRAMES_SPRING = 3 };
enum { AC_G_NONE = 0, AC_G_PEN, AC_G_X, AC_G_COPY, AC_G_CHEVRON, AC_G_CHECK, AC_G_DONE, AC_G_WARN, AC_G_SPIN };

#define AC_SAVED_MAX_W 560.0f
#define AC_TOAST_MAX_W 520.0f
#define AC_NAME_MAX_W  190.0f
#define AC_SAID_MAX_W  148.0f
#define AC_THUMB_W     50.0f
#define AC_THUMB_R     8.0f
#define AC_CHIP_PX     14.0f
#define AC_CHEVRON_W   30.0f
#define AC_TEXT_X      40.0f
#define AC_BARS        13
#define AC_BAR_W       2.5f
#define AC_BAR_STEP    4.5f
#define AC_BAR_H       24.0f
#define AC_ARC_R       7.0f
#define AC_ARC_W       2.0f
#define AC_ARC_TURN    0.9
#define AC_MAX_ELEMS   10
#define AC_MAX_GROUPS  8
#define AC_LBL_CAP     256

typedef struct { HgPt center, offset; float rx, ry; } AcRGradProps;
_Static_assert(sizeof(AcRGradProps) == 24, "D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES");

typedef struct {
    int     el, glyph, old_glyph;
    wchar_t label[AC_LBL_CAP];
    HgTrack x, w, swap, hover, press;
    double  value;
    bool    kept;
} AcElem;

typedef struct {
    int     mode;
    AcElem  elems[AC_MAX_ELEMS];
    int     n;
    HgTrack a, span;
    double  wait;
    bool    whole, leaving;
    HgPt    pivot;
} AcGroup;

#define AC_ALWAYS_MIN_W      320.0f
#define AC_ALWAYS_OPT_H      44.0f
#define AC_ALWAYS_ROW_GAP    2.0f
#define AC_ALWAYS_ROW_R      AC_CHIP_R
#define AC_ALWAYS_HDR_H      26.0f
#define AC_ALWAYS_SEC_GAP    6.0f
#define AC_ALWAYS_BTN_H      AC_BTN_H
#define AC_ALWAYS_BTN_R      AC_CHIP_R
#define AC_ALWAYS_FOOT_H     AC_H
#define AC_ALWAYS_ICON_SZ    20.0f

typedef struct {
    AcScopeRow scopes[AC_MAX_ALWAYS_SCOPES];
    int        scope_n;
    AcDestRow  dests[AC_MAX_ALWAYS_DESTS];
    int        dest_n;
    int        sel_scope, sel_dest, saved_scope, saved_dest, always_state;
    HgTrack    open;
    double     wait;
    HgRect     from_hdr_r, to_hdr_r;
    HgRect     scope_r[AC_MAX_ALWAYS_SCOPES];
    HgRect     dest_r[AC_MAX_ALWAYS_DESTS];
    HgRect     left_btn_r, save_btn_r;
    float      foot_line_y, cached_h;
} AcAlwaysPop;

static inline void ac_always_free(AcAlwaysPop *ap) {
    for (int i = 0; i < ap->scope_n; i++) ac_scope_row_free(&ap->scopes[i]);
    for (int i = 0; i < ap->dest_n; i++) ac_dest_row_free(&ap->dests[i]);
    memset(ap, 0, sizeof(*ap));
}
static inline int ac_always_def_scope(const AcAlwaysPop *ap) {
    for (int i = 0; i < ap->scope_n; i++) if (ap->scopes[i].is_default) return i;
    return 0;
}
static inline int ac_always_def_dest(const AcAlwaysPop *ap) {
    for (int i = 0; i < ap->dest_n; i++) if (ap->dests[i].is_default) return i;
    return 0;
}
static inline void ac_always_take(AcAlwaysPop *ap, AcParsedSessions *ps) {
    for (int i = 0; i < ap->scope_n; i++) ac_scope_row_free(&ap->scopes[i]);
    for (int i = 0; i < ap->dest_n; i++) ac_dest_row_free(&ap->dests[i]);
    ap->scope_n = ps->scope_n;
    for (int i = 0; i < ps->scope_n; i++) { ap->scopes[i] = ps->scopes[i]; memset(&ps->scopes[i], 0, sizeof(AcScopeRow)); }
    ps->scope_n = 0;
    ap->dest_n = ps->dest_n;
    for (int i = 0; i < ps->dest_n; i++) { ap->dests[i] = ps->dests[i]; memset(&ps->dests[i], 0, sizeof(AcDestRow)); }
    ps->dest_n = 0;
    ap->always_state = ps->always_state;
    ap->saved_scope = (ap->scope_n > 0 && ps->saved_scope >= 0 && ps->saved_scope < ap->scope_n) ? ps->saved_scope : ac_always_def_scope(ap);
    ap->saved_dest = (ap->dest_n > 0 && ps->saved_dest >= 0 && ps->saved_dest < ap->dest_n) ? ps->saved_dest : ac_always_def_dest(ap);
    ap->sel_scope = ap->always_state == 2 ? ap->saved_scope : ac_always_def_scope(ap);
    ap->sel_dest = ap->always_state == 2 ? ap->saved_dest : ac_always_def_dest(ap);
}
static inline void ac_always_reset_open(AcAlwaysPop *ap, int state) {
    ap->always_state = state;
    if (state == 2) {
        ap->sel_scope = (ap->saved_scope >= 0 && ap->saved_scope < ap->scope_n) ? ap->saved_scope : ac_always_def_scope(ap);
        ap->sel_dest = (ap->saved_dest >= 0 && ap->saved_dest < ap->dest_n) ? ap->saved_dest : ac_always_def_dest(ap);
    } else {
        ap->sel_scope = ac_always_def_scope(ap);
        ap->sel_dest = ac_always_def_dest(ap);
    }
    ap->wait = AC_WAIT;
}
static inline bool ac_always_changed(const AcAlwaysPop *ap) {
    return ap->always_state == 2 && (ap->sel_scope != ap->saved_scope || ap->sel_dest != ap->saved_dest);
}
static inline const wchar_t *ac_always_left_label(const AcAlwaysPop *ap) {
    return ap->always_state == 2 ? L"Remove rule" : L"Cancel";
}
static inline const wchar_t *ac_always_save_label(const AcAlwaysPop *ap) {
    if (ap->always_state != 2) return L"Save rule";
    return ac_always_changed(ap) ? L"Update rule" : L"Done";
}
static inline void ac_always_move_scope(AcAlwaysPop *ap, int delta) {
    if (ap->scope_n <= 0) { ap->sel_scope = 0; return; }
    ap->sel_scope = (ap->sel_scope + delta) % ap->scope_n;
    if (ap->sel_scope < 0) ap->sel_scope += ap->scope_n;
}
static inline bool ac_always_step(AcAlwaysPop *ap, double dt, bool reduced) {
    if (reduced) ap->wait = 0.0;
    if (ap->open.to > ap->open.x && ap->wait > 0.0) { ap->wait -= dt; return true; }
    return hg_step_two(&ap->open, reduced ? AC_C_REDUCED : AC_C_IN, reduced ? AC_C_REDUCED : AC_C_OUT, dt, 0.004);
}
static inline float ac_always_btn_w(HgGfx *g, const wchar_t *s, float pad) {
    float tw = g ? ac_text_w(g, s, 13.0f, 500u, 0) : 0.0f;
    if (tw <= 0.0f && s) tw = (float)wcslen(s) * 7.2f;
    return ceilf(tw) + pad;
}
static inline float ac_always_layout(AcAlwaysPop *ap, HgGfx *g, float w) {
    float inner_w = fmaxf(40.0f, w - 2.0f * AC_INSET), y = 3.0f;
    ap->from_hdr_r = hg_rc(AC_INSET, y, inner_w, AC_ALWAYS_HDR_H);
    y += AC_ALWAYS_HDR_H;
    for (int i = 0; i < ap->scope_n && i < AC_MAX_ALWAYS_SCOPES; i++) {
        if (i > 0) y += AC_ALWAYS_ROW_GAP;
        ap->scope_r[i] = hg_rc(AC_INSET, y, inner_w, AC_ALWAYS_OPT_H);
        y += AC_ALWAYS_OPT_H;
    }
    if (ap->dest_n > 0) {
        y += AC_ALWAYS_SEC_GAP;
        ap->to_hdr_r = hg_rc(AC_INSET, y, inner_w, AC_ALWAYS_HDR_H);
        y += AC_ALWAYS_HDR_H;
        for (int j = 0; j < ap->dest_n && j < AC_MAX_ALWAYS_DESTS; j++) {
            if (j > 0) y += AC_ALWAYS_ROW_GAP;
            ap->dest_r[j] = hg_rc(AC_INSET, y, inner_w, AC_ALWAYS_OPT_H);
            y += AC_ALWAYS_OPT_H;
        }
    } else {
        ap->to_hdr_r = hg_rc(0, 0, 0, 0);
    }
    y += AC_INSET + 2.0f;
    ap->foot_line_y = y;
    float by = y + (AC_ALWAYS_FOOT_H - AC_ALWAYS_BTN_H) * 0.5f;
    float lw = ac_always_btn_w(g, ac_always_left_label(ap), 26.0f);
    float rw = ac_always_btn_w(g, ac_always_save_label(ap), 28.0f);
    ap->left_btn_r = hg_rc(AC_INSET, by, lw, AC_ALWAYS_BTN_H);
    ap->save_btn_r = hg_rc(w - AC_INSET - rw, by, rw, AC_ALWAYS_BTN_H);
    ap->cached_h = y + AC_ALWAYS_FOOT_H;
    return ap->cached_h;
}
static inline int ac_always_hit_local(const AcAlwaysPop *ap, float lx, float ly, float h) {
    float slip = h - ap->cached_h, fy = ly - slip;
    if (hg_pt_in(ap->save_btn_r, lx, fy)) return AC_HIT_ALWAYS_SAVE;
    if (hg_pt_in(ap->left_btn_r, lx, fy)) return AC_HIT_ALWAYS_LEFT;
    if (ly >= ap->foot_line_y + slip) return AC_HIT_DROP_BG;
    for (int i = 0; i < ap->scope_n && i < AC_MAX_ALWAYS_SCOPES; i++)
        if (hg_pt_in(ap->scope_r[i], lx, ly)) return AC_HIT_ALWAYS_SCOPE + i;
    for (int j = 0; j < ap->dest_n && j < AC_MAX_ALWAYS_DESTS; j++)
        if (hg_pt_in(ap->dest_r[j], lx, ly)) return AC_HIT_ALWAYS_DEST + j;
    return AC_HIT_DROP_BG;
}
static inline bool ac_always_handle_vk(AcAlwaysPop *ap, UINT vk, bool *out_close, bool *out_commit) {
    *out_close = false; *out_commit = false;
    if (vk == VK_ESCAPE) { *out_close = true; return true; }
    if (vk == VK_UP) { ac_always_move_scope(ap, -1); return true; }
    if (vk == VK_DOWN) { ac_always_move_scope(ap, 1); return true; }
    if (vk == VK_RETURN) { *out_commit = true; return true; }
    return false;
}

typedef struct {
    int         mode, laid_mode, always_state, hover, pressed;
    wchar_t    *title, *detail;
    AwImg       thumb;
    AcPicker    picker;
    AcAlwaysPop always_pop;
    uint64_t    undo_window_ms, undo_until_ms, undo_held_left_ms, elapsed_ms;
    bool        undo_held, rec_live, confirm_discard, drop_open, always_open, sheet_is_always, copied, thumb_slot, dark;
    AcStage  stage;
    AcMeter  meter;
    AcPen    pen;
    HgTrack  thumb_in;
    AcGroup  groups[AC_MAX_GROUPS];
    int      group_n;
    float    sheet_w, drop_max, scroll_by;
    double   last_step, clock;
} AcView;

static inline float ac_even(float w) { return 2.0f * ceilf(w * 0.5f - 0.001f); }
static inline float ac_meter_w(void) { return AC_BAR_STEP * (AC_BARS - 1) + AC_BAR_W; }
static inline void ac_fmt_clock(uint64_t ms, wchar_t *buf, size_t cap) {
    unsigned long long s = (unsigned long long)(ms / 1000u);
    if (s >= 3600u) _snwprintf(buf, cap, L"%llu:%02llu:%02llu", s / 3600u, (s / 60u) % 60u, s % 60u);
    else _snwprintf(buf, cap, L"%llu:%02llu", s / 60u, s % 60u);
    buf[cap - 1] = L'\0';
}
static inline size_t ac_lead_len(const wchar_t *s) {
    if (!s) return 0;
    size_t n = wcslen(s);
    if (n > 8 && !wcsncmp(s, L"Sent to ", 8)) return 8;
    if (n > 11 && !wcsncmp(s, L"Sending to ", 11)) return 11;
    return 0;
}
static inline bool ac_in_round(float px, float py, HgRect r, float rad) {
    if (!hg_pt_in(r, px, py)) return false;
    float dx = fmaxf(fmaxf(r.l + rad - px, px - r.r + rad), 0.0f);
    float dy = fmaxf(fmaxf(r.t + rad - py, py - r.b + rad), 0.0f);
    return dx * dx + dy * dy <= rad * rad;
}
static inline void ac_set_wstr(wchar_t **dst, const wchar_t *s) {
    free(*dst); *dst = ac_wdup(s);
}
static inline void ac_view_init(AcView *cv, bool dark) {
    memset(cv, 0, sizeof(*cv));
    cv->laid_mode = -1;
    cv->dark = dark;
    cv->drop_max = cv->sheet_w = AC_SHEET_W;
    cv->title = ac_wdup(L"");
    cv->detail = ac_wdup(L"");
    ac_stage_init(&cv->stage, AC_H);
}
static inline void ac_view_free(AcView *cv) {
    free(cv->title); free(cv->detail);
    aw_img_free(&cv->thumb);
    ac_picker_free(&cv->picker);
    ac_always_free(&cv->always_pop);
    memset(cv, 0, sizeof(*cv));
    cv->laid_mode = -1;
}
static inline bool ac_undo_active(const AcView *cv, uint64_t now_ms) {
    if (cv->mode != AC_SENT || cv->undo_window_ms == 0) return false;
    return cv->undo_held ? cv->undo_held_left_ms > 0 : now_ms < cv->undo_until_ms;
}
static inline bool ac_group_settled(const AcGroup *g) { return !g->leaving && g->a.x == 1.0 && g->a.v == 0.0; }
static inline HgRect ac_shell_rect(const AcView *cv, float win_w) {
    float k = (float)cv->stage.scale.x, w = (float)cv->stage.w.x * k, h = (float)cv->stage.h.x * k;
    return hg_rc(win_w * 0.5f + (float)cv->stage.dx.x - w * 0.5f,
                 AC_PAD_TOP + (float)cv->stage.dy.x + (float)cv->stage.rise.x + (1.0f - k) * AC_H * 0.5f, w, h);
}
static inline HgMat ac_mat_mul(HgMat a, HgMat b) {
    return (HgMat){ a.m11 * b.m11 + a.m12 * b.m21, a.m11 * b.m12 + a.m12 * b.m22,
                    a.m21 * b.m11 + a.m22 * b.m21, a.m21 * b.m12 + a.m22 * b.m22,
                    a.dx * b.m11 + a.dy * b.m21 + b.dx, a.dx * b.m12 + a.dy * b.m22 + b.dy };
}
static inline HgMat ac_pose_of(const AcView *cv, HgRect sr, HgPt pivot, double a, double fit) {
    float k = (float)cv->stage.scale.x;
    float own = cv->stage.reduced ? 1.0f : (float)fmax(0.05, fmin(ac_look_scale(a), fit));
    float s = k * own, midx = (sr.l + sr.r) * 0.5f;
    return (HgMat){ s, 0, 0, s, midx + k * pivot.x * (1.0f - own), sr.t + k * pivot.y * (1.0f - own) };
}
static inline HgPt ac_inv_pose(HgMat m, float x, float y) {
    float inv = fabsf(m.m11) > 1e-5f ? (1.0f / m.m11) : 1.0f;
    return (HgPt){ (x - m.dx) * inv, (y - m.dy) * inv };
}

// ---- Layout (left group from left wall, right group from right wall) ----
static inline float ac_put(AcElem *want, int *wn, int el, float x, float w, const wchar_t *lbl, int glyph) {
    if (*wn < AC_MAX_ELEMS) {
        AcElem *e = &want[(*wn)++];
        memset(e, 0, sizeof(*e));
        e->el = el; e->glyph = glyph;
        if (lbl && lbl[0]) { wcsncpy(e->label, lbl, AC_LBL_CAP - 1); e->label[AC_LBL_CAP - 1] = L'\0'; }
        e->x = hg_at(x); e->w = hg_at(w); e->swap = hg_at(1.0); e->value = 1.0;
    }
    return x + w + AC_INSET;
}
static inline float ac_lay_rec(AcView *cv, HgGfx *g, AcElem *want, int *wn) {
    wchar_t tb[24]; ac_fmt_clock(cv->elapsed_ms, tb, 24);
    float digits = ceilf(fmaxf(ac_text_w(g, L"0:00", 13.0f, 500u, HG_TF_TABULAR),
                               ac_text_w(g, tb, 13.0f, 500u, HG_TF_TABULAR)));
    float bars = ac_meter_w();
    float dis = ceilf(ac_text_w(g, L"Discard", 13.0f, 500u, 0)) + 2.0f * AC_CHIP_PX;
    float keep = ceilf(ac_text_w(g, L"Keep", 13.0f, 500u, 0)) + 2.0f * AC_CHIP_PX;
    float right = (cv->confirm_discard ? dis + AC_INSET + keep : 3.0f * AC_BTN_H + 2.0f * AC_INSET) + AC_INSET;
    float W = ac_even(AC_TEXT_X + digits + 11.0f + bars + 14.0f + right), x = W - right;
    ac_put(want, wn, AC_EL_ORB, AC_R - 8.0f, 16.0f, L"", 0);
    ac_put(want, wn, AC_EL_CLOCK, AC_TEXT_X, digits, tb, 0);
    ac_put(want, wn, AC_EL_METER, AC_TEXT_X + digits + 11.0f, bars, L"", 0);
    if (cv->confirm_discard) {
        x = ac_put(want, wn, AC_HIT_DISCARD, x, dis, L"Discard", 0);
        ac_put(want, wn, AC_HIT_KEEP, x, keep, L"Keep", 0);
    } else {
        x = ac_put(want, wn, AC_HIT_PEN, x, AC_BTN_H, L"", AC_G_PEN);
        x = ac_put(want, wn, AC_HIT_STOP, x, AC_BTN_H, L"", 0);
        ac_put(want, wn, AC_HIT_X, x, AC_BTN_H, L"", AC_G_X);
    }
    return W;
}
static inline float ac_lay_toast(AcView *cv, HgGfx *g, float cap, AcElem *want, int *wn) {
    bool always = cv->mode == AC_SENT && cv->always_state > 0;
    bool undo = cv->mode == AC_SENT && cv->undo_window_ms > 0;
    bool close = always || undo || cv->mode == AC_ERROR;
    const wchar_t *albl = cv->always_state == 2 ? L"Always" : L"Always\u2026";
    float aw = ceilf(ac_text_w(g, albl, 13.0f, 500u, 0)) + 2.0f * AC_CHIP_PX + (cv->always_state == 2 ? 15.0f : 0.0f);
    float uw = 31.0f + ceilf(ac_text_w(g, L"Undo", 13.0f, 500u, 0)) + AC_CHIP_PX;
    float right = close ? (always ? aw + AC_INSET : 0.0f) + (undo ? uw + AC_INSET : 0.0f) + AC_BTN_H + AC_INSET : 0.0f;
    float gap = !close ? 18.0f : ((always || undo) ? 14.0f : 8.0f);
    const wchar_t *t = ac_ws(cv->title);
    size_t ll = ac_lead_len(t);
    wchar_t lead[16] = { 0 }; if (ll) { memcpy(lead, t, ll * sizeof(wchar_t)); lead[ll] = 0; }
    float raw_w = (ll ? ac_text_w(g, lead, 13.0f, 400u, 0) : 0.0f) + ac_text_w(g, t + ll, 13.0f, 500u, 0);
    float tw = fmaxf(0.0f, fminf(ceilf(raw_w), cap - AC_TEXT_X - gap - right));
    float want_w = AC_TEXT_X + tw + gap + right;
    if (cv->mode == AC_SENT && cv->always_open) want_w = fmaxf(want_w, fminf(AC_ALWAYS_MIN_W, cap));
    float W = ac_even(want_w), x = W - right;
    int bg = cv->mode == AC_SENT ? AC_G_DONE : (cv->mode == AC_ERROR ? AC_G_WARN : AC_G_SPIN);
    ac_put(want, wn, AC_EL_BADGE, AC_R - 10.0f, 20.0f, L"", bg);
    ac_put(want, wn, AC_EL_TITLE, AC_TEXT_X, tw, t, 0);
    if (always) x = ac_put(want, wn, AC_HIT_ALWAYS_POST, x, aw, albl, cv->always_state == 2 ? AC_G_CHECK : 0);
    if (undo)   x = ac_put(want, wn, AC_HIT_UNDO, x, uw, L"Undo", 0);
    if (close)  ac_put(want, wn, AC_HIT_DISMISS, x, AC_BTN_H, L"", AC_G_X);
    return W;
}
static inline float ac_lay_saved(AcView *cv, HgGfx *g, float cap, AcElem *want, int *wn) {
    const wchar_t *t = ac_ws(cv->title);
    const wchar_t *said = (cv->thumb_slot && !wcscmp(t, L"Saved")) ? L"" : t;
    const wchar_t *name = cv->picker.all_n > 0 ? ac_ws(cv->picker.all[0].title) : NULL;
    const wchar_t *det = ac_ws(cv->detail);
    float lead = cv->thumb_slot ? AC_INSET + AC_THUMB_W + 11.0f : 18.0f;
    float cw = name ? AC_BTN_H : 32.0f + ceilf(ac_text_w(g, L"Copy", 13.0f, 500u, 0)) + AC_CHIP_PX;
    float sw = name ? AC_CHIP_PX + ceilf(ac_text_w(g, L"Send to ", 13.0f, 400u, 0)) +
                      fminf(ceilf(ac_text_w(g, name, 13.0f, 600u, 0)), AC_NAME_MAX_W) + 11.0f : 0.0f;
    float dw = (!name && det[0]) ? fminf(ceilf(ac_text_w(g, det, 11.5f, 400u, 0)), 180.0f) : 0.0f;
    float right = (dw > 0 ? dw + 12.0f : 0.0f) + cw + AC_INSET + (name ? sw + AC_CHEVRON_W + AC_INSET : 0.0f) + AC_BTN_H + AC_INSET;
    float gap = said[0] ? 12.0f : 1.0f;
    float said_w = said[0] ? ceilf(ac_text_w(g, said, 13.0f, 400u, 0)) : 0.0f;
    float tw = said[0] ? fmaxf(24.0f, fminf(said_w, fminf(AC_SAID_MAX_W, cap - lead - gap - right))) : 0.0f;
    float W = lead + tw + gap + right;
    if (cv->drop_open) W = fmaxf(W, fminf(AC_SHEET_W, cap));
    W = ac_even(W);
    float x = W - right;
    if (cv->thumb_slot) ac_put(want, wn, AC_HIT_THUMB, AC_INSET, AC_THUMB_W, L"", 0);
    if (said[0]) ac_put(want, wn, AC_EL_TITLE, lead, fmaxf(tw, fminf(said_w, x - gap - lead)), said, 0);
    if (dw > 0) x = ac_put(want, wn, AC_EL_DETAIL, x, dw, det, 0) + 6.0f;
    x = ac_put(want, wn, AC_HIT_COPY, x, cw, name ? L"" : L"Copy", cv->copied ? AC_G_CHECK : AC_G_COPY);
    if (name) {
        x = ac_put(want, wn, AC_HIT_SEND, x, sw, name, 0) - AC_INSET;
        x = ac_put(want, wn, AC_HIT_CHEVRON, x, AC_CHEVRON_W, L"", AC_G_CHEVRON);
    }
    ac_put(want, wn, AC_HIT_DISMISS, x, AC_BTN_H, L"", AC_G_X);
    return W;
}

// ---- Group morphing (dissolve outgoing, keep unchanged, spring incoming) ----
static inline void ac_drop_group(AcView *cv, int idx) {
    if (idx < 0 || idx >= cv->group_n) return;
    for (int i = idx; i + 1 < cv->group_n; i++) cv->groups[i] = cv->groups[i + 1];
    cv->group_n--;
}
static inline AcGroup *ac_add_group(AcView *cv, const AcElem *es, int n) {
    if (n <= 0) return NULL;
    if (cv->group_n >= AC_MAX_GROUPS) {
        int drop = 0;
        for (int i = 0; i < cv->group_n; i++) if (cv->groups[i].leaving) { drop = i; break; }
        ac_drop_group(cv, drop);
    }
    AcGroup *gr = &cv->groups[cv->group_n++];
    memset(gr, 0, sizeof(*gr));
    gr->mode = cv->mode; gr->a = hg_at(1.0);
    gr->n = n > AC_MAX_ELEMS ? AC_MAX_ELEMS : n;
    memcpy(gr->elems, es, (size_t)gr->n * sizeof(AcElem));
    double x0 = es[0].x.to, x1 = x0;
    for (int i = 0; i < gr->n; i++) { x0 = fmin(x0, es[i].x.to); x1 = fmax(x1, es[i].x.to + es[i].w.to); }
    gr->pivot = (HgPt){ (float)((x0 + x1) * 0.5), AC_H * 0.5f };
    return gr;
}
static inline void ac_dissolve_idx(AcView *cv, int idx) {
    if (cv->stage.reduced) { ac_drop_group(cv, idx); return; }
    AcGroup *gr = &cv->groups[idx];
    if (gr->leaving) return;
    if (ac_group_settled(gr)) gr->span = hg_at(cv->stage.w.x);
    gr->leaving = true; gr->wait = 0.0; gr->a.to = 0.0;
    for (int i = 0; i < gr->n; i++) {
        gr->elems[i].x = hg_at(gr->elems[i].x.x); gr->elems[i].w = hg_at(gr->elems[i].w.x);
        gr->elems[i].hover.to = gr->elems[i].press.to = 0.0;
    }
}
static inline AcElem *ac_find_live(AcView *cv, int el) {
    for (int i = 0; i < cv->group_n; i++)
        if (!cv->groups[i].leaving)
            for (int j = 0; j < cv->groups[i].n; j++)
                if (cv->groups[i].elems[j].el == el) return &cv->groups[i].elems[j];
    return NULL;
}
static inline bool ac_turn_elem(AcElem *e, const AcElem *n) {
    if (e->el != AC_EL_CLOCK && e->el != AC_HIT_ALWAYS_POST && wcscmp(e->label, n->label) != 0) return false;
    if (e->glyph != n->glyph) {
        if (e->el != AC_HIT_COPY && e->el != AC_HIT_ALWAYS_POST) return false;
        e->old_glyph = e->glyph;
        e->swap = hg_from(e->swap.x < 1.0 ? 1.0 - hg_unit(e->swap.x) : 0.0, 1.0);
    }
    e->glyph = n->glyph;
    wcscpy(e->label, n->label);
    e->x.to = n->x.x; e->w.to = n->w.x; e->kept = true;
    return true;
}
static inline void ac_fit_sheet_gfx(AcView *cv, HgGfx *g) {
    if (cv->drop_open) {
        cv->sheet_is_always = false;
        cv->sheet_w = (float)cv->stage.w.to;
        (void)ac_picker_layout(&cv->picker, cv->sheet_w);
    } else if (cv->always_open) {
        cv->sheet_is_always = true;
        cv->sheet_w = (float)cv->stage.w.to;
        cv->always_pop.always_state = cv->always_state;
        (void)ac_always_layout(&cv->always_pop, g, cv->sheet_w);
    }
    cv->stage.h.to = cv->drop_open ? (AC_H + cv->picker.cached_h)
                   : (cv->always_open ? (AC_H + cv->always_pop.cached_h) : AC_H);
}
static inline void ac_fit_sheet(AcView *cv) { ac_fit_sheet_gfx(cv, NULL); }
static inline float ac_view_layout(AcView *cv, HgGfx *g, float max_w, bool anim) {
    AcElem want[AC_MAX_ELEMS]; int wn = 0;
    float W = cv->mode == AC_REC   ? ac_lay_rec(cv, g, want, &wn)
            : cv->mode == AC_SAVED ? ac_lay_saved(cv, g, fminf(AC_SAVED_MAX_W, max_w), want, &wn)
                                   : ac_lay_toast(cv, g, fminf(AC_TOAST_MAX_W, max_w), want, &wn);
    bool entering = !anim && cv->stage.alpha.x <= 0.0;
    for (int i = 0; i < wn; i++) want[i].x = hg_at(want[i].x.x - W * 0.5f);
    if (!anim) cv->group_n = 0;
    if (!anim || cv->laid_mode != cv->mode) {
        for (int i = cv->group_n - 1; i >= 0; i--) ac_dissolve_idx(cv, i);
        AcGroup *gr = ac_add_group(cv, want, wn);
        if (gr) {
            gr->whole = true; gr->span = hg_at(W); gr->pivot = (HgPt){ 0, AC_H * 0.5f };
            if (anim || (entering && !cv->stage.reduced)) {
                gr->a = hg_from(0.0, 1.0);
                gr->wait = cv->stage.reduced ? 0.0 : AC_WAIT;
                for (int i = 0; i < gr->n; i++) if (gr->elems[i].glyph == AC_G_DONE) gr->elems[i].swap = hg_from(0.0, 1.0);
            }
        }
    } else {
        for (int i = 0; i < cv->group_n; i++) for (int j = 0; j < cv->groups[i].n; j++) cv->groups[i].elems[j].kept = false;
        AcElem fresh[AC_MAX_ELEMS]; int fn = 0;
        for (int i = 0; i < wn; i++) {
            AcElem *e = ac_find_live(cv, want[i].el);
            if (!e || !ac_turn_elem(e, &want[i])) fresh[fn++] = want[i];
        }
        bool gone = false;
        for (int i = cv->group_n - 1; i >= 0; i--) {
            if (cv->groups[i].leaving) continue;
            cv->groups[i].span.to = W;
            AcElem out[AC_MAX_ELEMS]; int on = 0, kn = 0;
            for (int j = 0; j < cv->groups[i].n; j++) {
                if (cv->groups[i].elems[j].kept) cv->groups[i].elems[kn++] = cv->groups[i].elems[j];
                else out[on++] = cv->groups[i].elems[j];
            }
            if (on == 0) continue;
            gone = true;
            if (kn == 0) { ac_dissolve_idx(cv, i); continue; }
            HgTrack ga = cv->groups[i].a;
            cv->groups[i].n = kn;
            if (!cv->stage.reduced) {
                AcGroup *og = ac_add_group(cv, out, on);
                if (og) { og->a = ga; ac_dissolve_idx(cv, (int)(og - cv->groups)); }
            }
        }
        if (fn > 0) {
            for (int i = 0; i < fn; i++) {
                double side = (fresh[i].el == AC_HIT_THUMB || (fresh[i].el >= AC_EL_ORB && fresh[i].el <= AC_EL_TITLE)) ? -0.5 : 0.5;
                fresh[i].x.x += side * (cv->stage.w.x - W);
                fresh[i].x.v = side * cv->stage.w.v;
            }
            AcGroup *fg = ac_add_group(cv, fresh, fn);
            if (fg) { fg->a = hg_from(0.0, 1.0); fg->wait = (gone && !cv->stage.reduced) ? AC_WAIT : 0.0; }
        }
    }
    cv->laid_mode = cv->mode; cv->drop_max = max_w;
    if (anim) cv->stage.w.to = W;
    else cv->stage.w = (entering && !cv->stage.reduced) ? hg_from(ac_seed(W), W) : hg_at(W);
    ac_fit_sheet_gfx(cv, g);
    if (!anim) cv->stage.h = hg_at(cv->stage.h.to);
    return W;
}
static inline void ac_view_clear(AcView *cv) {
    if (!cv->stage.reduced) for (int i = cv->group_n - 1; i >= 0; i--) ac_dissolve_idx(cv, i);
    cv->laid_mode = -1;
}
static inline int ac_view_step(AcView *cv, double now_sec) {
    double dt = cv->last_step > 0.0 ? fmin(fmax(now_sec - cv->last_step, 0.0), 0.05) : (1.0 / 120.0);
    cv->last_step = cv->clock = now_sec;
    bool still = cv->stage.reduced;
    bool mv = ac_stage_step(&cv->stage, dt);
    mv |= ac_picker_step(&cv->picker, dt, still);
    mv |= ac_always_step(&cv->always_pop, dt, still);
    mv |= ac_pen_step(&cv->pen, dt, still);
    mv |= hg_step(&cv->thumb_in, AC_C_SWAP, dt, 0.004);
    for (int i = cv->group_n - 1; i >= 0; i--) {
        AcGroup *gr = &cv->groups[i];
        (void)hg_step(&gr->span, AC_C_SHELL, dt, 0.04);
        for (int j = 0; j < gr->n; j++) {
            AcElem *e = &gr->elems[j];
            if (still) { mv |= (e->x.x != e->x.to || e->w.x != e->w.to); e->x = hg_at(e->x.to); e->w = hg_at(e->w.to); }
            mv |= hg_step(&e->x, AC_C_SHELL, dt, 0.04);
            mv |= hg_step(&e->w, AC_C_SHELL, dt, 0.04);
            mv |= hg_step_two(&e->hover, HG_C_HOVER_IN, HG_C_HOVER_OUT, dt, 0.004);
            mv |= hg_step_two(&e->press, HG_C_DOWN, HG_C_UP, dt, 0.004);
            if (gr->wait <= 0.0) mv |= hg_step(&e->swap, (e->glyph == AC_G_DONE && !still) ? AC_C_POP : AC_C_SWAP, dt, 0.004);
            if (e->swap.x == 1.0 && e->swap.v == 0.0) e->old_glyph = 0;
            if (e->el == AC_HIT_UNDO && !gr->leaving && cv->undo_window_ms > 0)
                e->value = hg_unit((cv->undo_held ? (double)cv->undo_held_left_ms : (double)cv->undo_until_ms - now_sec * 1000.0) / (double)cv->undo_window_ms);
        }
        if (gr->wait > 0.0) { gr->wait -= dt; mv = true; }
        else mv |= hg_step_two(&gr->a, still ? AC_C_REDUCED : AC_C_IN, still ? AC_C_REDUCED : AC_C_OUT, dt, 0.004);
        if (gr->leaving && gr->a.x == 0.0) ac_drop_group(cv, i);
    }
    int home = -1;
    for (int i = 0; i < cv->group_n; i++) if (cv->groups[i].whole && ac_group_settled(&cv->groups[i])) { home = i; break; }
    if (home >= 0) {
        for (int i = cv->group_n - 1; i >= 0; i--) {
            if (i == home || cv->groups[i].whole || !ac_group_settled(&cv->groups[i])) continue;
            AcGroup *hg = &cv->groups[home], *sg = &cv->groups[i];
            if (hg->n + sg->n <= AC_MAX_ELEMS) {
                memcpy(hg->elems + hg->n, sg->elems, (size_t)sg->n * sizeof(AcElem));
                hg->n += sg->n;
                ac_drop_group(cv, i);
                if (i < home) home--;
            }
        }
    }
    int need = AC_FRAMES_NONE;
    if (cv->mode == AC_REC && cv->rec_live) {
        bool bars = ac_meter_step(&cv->meter, dt);
        need = bars ? AC_FRAMES_METER : (still ? AC_FRAMES_NONE : AC_FRAMES_LOOP);
    } else if (cv->mode == AC_PROCESSING || cv->mode == AC_SENDING) {
        need = AC_FRAMES_LOOP;
    } else if (!cv->undo_held && ac_undo_active(cv, (uint64_t)(now_sec * 1000.0))) {
        need = AC_FRAMES_LOOP;
    }
    if (mv) need = AC_FRAMES_SPRING;
    if (need == AC_FRAMES_NONE) cv->last_step = 0.0;
    return need;
}

// ---- Hit testing ----
static inline int ac_view_hit(const AcView *cv, float win_w, float px, float py) {
    HgRect s = ac_shell_rect(cv, win_w);
    float rad = fminf(AC_R * (float)cv->stage.scale.x, hg_rh(s) * 0.5f);
    if (cv->stage.alpha.x < 0.5 || !ac_in_round(px, py, s, rad)) return AC_HIT_NONE;
    if (py < s.t + AC_H * (float)cv->stage.scale.x) {
        for (int i = 0; i < cv->group_n; i++) {
            const AcGroup *gr = &cv->groups[i];
            if (gr->leaving || gr->a.x < 0.5) continue;
            double fit = (gr->whole && gr->span.x > 1.0 && !ac_group_settled(gr)) ? hg_unit(cv->stage.w.x / gr->span.x) : 1.0;
            HgPt q = ac_inv_pose(ac_pose_of(cv, s, gr->pivot, gr->a.x, fit), px, py);
            double end = 1e9;
            for (int j = 0; j < gr->n; j++) end = fmin(end, cv->stage.w.x * 0.5 - gr->elems[j].x.x - gr->elems[j].w.x);
            for (int j = 0; j < gr->n; j++) {
                const AcElem *e = &gr->elems[j];
                if (e->el >= AC_HIT_PILL_BG) continue;
                double x0 = e->x.x - (e->el == AC_HIT_CHEVRON ? 0.0 : AC_INSET * 0.5);
                double x1 = e->x.x + e->w.x + (e->el == AC_HIT_SEND ? 0.0 : AC_INSET * 0.5);
                if (cv->stage.w.x * 0.5 - e->x.x - e->w.x <= end + 0.5) x1 = 1e9;
                if (q.x >= x0 && q.x < x1) return e->el;
            }
        }
        return AC_HIT_PILL_BG;
    }
    if (cv->sheet_is_always) {
        if (!cv->always_open || cv->always_pop.open.x < 0.5) return AC_HIT_DROP_BG;
        bool settled = cv->always_pop.open.x == 1.0 && cv->always_pop.open.v == 0.0;
        double fit = settled ? 1.0 : hg_unit(fmin((cv->stage.h.x - AC_H) / fmax(1.0, cv->always_pop.cached_h), cv->stage.w.x / fmax(1.0, cv->sheet_w)));
        HgPt q = ac_inv_pose(ac_pose_of(cv, s, (HgPt){ 0, AC_H }, cv->always_pop.open.x, fit), px, py);
        return ac_always_hit_local(&cv->always_pop, q.x + cv->sheet_w * 0.5f, q.y - AC_H,
                                   settled ? (float)(cv->stage.h.x - AC_H) : cv->always_pop.cached_h);
    }
    if (!cv->drop_open || cv->picker.open.x < 0.5) return AC_HIT_DROP_BG;
    bool settled = cv->picker.open.x == 1.0 && cv->picker.open.v == 0.0;
    double fit = settled ? 1.0 : hg_unit(fmin((cv->stage.h.x - AC_H) / fmax(1.0, cv->picker.cached_h), cv->stage.w.x / fmax(1.0, cv->sheet_w)));
    HgPt q = ac_inv_pose(ac_pose_of(cv, s, (HgPt){ 0, AC_H }, cv->picker.open.x, fit), px, py);
    return ac_picker_hit_local(&cv->picker, q.x + cv->sheet_w * 0.5f, q.y - AC_H,
                               settled ? (float)(cv->stage.h.x - AC_H) : cv->picker.cached_h);
}
static inline bool ac_view_set_hover(AcView *cv, int h) {
    int vis = (h == AC_HIT_PILL_BG || h == AC_HIT_DROP_BG || h == AC_HIT_SEARCH) ? AC_HIT_NONE : h;
    bool ch = vis != cv->hover;
    int row = vis - AC_HIT_ROW;
    if (ch && row >= 0 && row < cv->picker.filt_n) cv->picker.selected = row;
    cv->hover = vis;
    for (int i = 0; i < cv->group_n; i++)
        for (int j = 0; j < cv->groups[i].n; j++)
            cv->groups[i].elems[j].hover.to = (!cv->groups[i].leaving && cv->groups[i].elems[j].el == vis) ? 1.0 : 0.0;
    return ch;
}
static inline void ac_view_set_press(AcView *cv, int h) {
    cv->pressed = h;
    for (int i = 0; i < cv->group_n; i++)
        for (int j = 0; j < cv->groups[i].n; j++)
            cv->groups[i].elems[j].press.to = (!cv->groups[i].leaving && h != AC_HIT_NONE && cv->groups[i].elems[j].el == h) ? 1.0 : 0.0;
}

// Defined in annot_capsule_draw_win.c.
void hx_ac_draw_pen_btn(HgGfx *g, HgRect r, const AcPen *pen, float hov, float prs, bool dark, float alpha);
void hx_ac_view_draw(const AcView *cv, HgGfx *g, float win_w, float win_h, float dpi, bool shadow);
#endif
