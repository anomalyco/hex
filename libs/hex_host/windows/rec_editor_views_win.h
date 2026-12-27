// Header-only C11 layout, palette, and Direct2D/DirectWrite views for the Windows 11 Recording Editor.
// Mirrors mac/rec_editor_views.h using shared glass_win.h primitives. Zero sparkles.
#ifndef HEX_REC_EDITOR_VIEWS_WIN_H
#define HEX_REC_EDITOR_VIEWS_WIN_H

#include "glass_win.h"
#include "rec_editor_media_win.h"

static const float RE_DEF_W = 920.0f, RE_DEF_H = 620.0f, RE_MIN_W = 560.0f, RE_MIN_H = 440.0f;
static const float RE_PAD = 12.0f, RE_HDR_H = 32.0f, RE_ERR_H = 34.0f, RE_TR_H = 36.0f, RE_FTR_H = 32.0f;
static const float RE_WELL_IN = 14.0f, RE_WELL_PV = 10.0f, RE_RULER_H = 30.0f, RE_FILM_H = 56.0f;
static const float RE_WAVE_H = 24.0f, RE_LANE_GAP = 5.0f, RE_HND_W = 10.0f, RE_HND_REACH = 12.0f;
static const float RE_RAD = 8.0f, RE_WELL_R = 10.0f, RE_LANE_R = 6.0f, RE_BTN_R = 6.0f;

enum { RE_WM_OPEN = WM_APP + 130, RE_WM_CLOSE, RE_WM_SYNC };
enum { RE_TMR_PLAY = 1, RE_TMR_FLASH = 2 };
enum { RE_DRAG_NONE = 0, RE_DRAG_HEAD, RE_DRAG_IN, RE_DRAG_OUT, RE_DRAG_ZOOM };
enum { RE_EXP_NONE = 0, RE_EXP_SAVE, RE_EXP_SAVE_AS, RE_EXP_COPY };
enum { RE_BTN_N = 0, RE_BTN_PRI, RE_BTN_GHOST, RE_BTN_WARN };
enum {
    RE_HIT_NONE = 0, RE_HIT_RESET, RE_HIT_MUTE, RE_HIT_ERR_CLOSE, RE_HIT_PREVIEW,
    RE_HIT_SPEED, RE_HIT_LOOP, RE_HIT_PREV, RE_HIT_PLAY, RE_HIT_NEXT,
    RE_HIT_ZOUT, RE_HIT_ZSLIDER, RE_HIT_ZIN, RE_HIT_TIMELINE,
    RE_HIT_REVEAL, RE_HIT_COPY, RE_HIT_SAVE_AS, RE_HIT_SAVE, RE_HIT_DONE, RE_HIT_CANCEL,
};
enum {
    REC_BG, REC_STAGE, REC_WELL, REC_LANE, REC_CARD, REC_BTN, REC_BTNH, REC_BTNP, REC_PRI, REC_PRIFG,
    REC_ACC, REC_TEXT, REC_MUTED, REC_FAINT, REC_HAIR, REC_DIM, REC_HND, REC_HALO, REC_WBG, REC_WFG,
    REC_OK, REC_EBG, REC_EBD, REC_EFG, REC_WNBG, REC_WNFG, REC_SCRIM, REC_BORDER, REC_N
};

static inline HgColor re_c(bool dark, int i) {
    static const struct { uint32_t h; float a; } t[2][REC_N] = {
        { {0xF3F3F6,1},{0x111216,1},{0xFFFFFF,1},{0xE3E4EA,1},{0xFFFFFF,0.98f},{HG_SMOKE,0.055f},{HG_SMOKE,0.10f},{HG_SMOKE,0.15f},
          {0x18191E,1},{0xFFFFFF,1},{0x0067C0,1},{0x14151A,1},{0x4E525E,1},{0x767B88,1},{HG_SMOKE,0.10f},{0xF3F3F6,0.72f},
          {0x18191E,1},{0xFFFFFF,0.78f},{0xE5EFF8,1},{0x2F5E96,1},{0x15803D,1},{0xDC2626,0.10f},{0xDC2626,0.32f},{0x991B1B,1},
          {0xD97706,0.13f},{0x92400E,1},{0x0F1118,0.26f},{0xC6C9D2,1} },
        { {0x18181B,1},{0x09090B,1},{0x101013,1},{0x242429,1},{0x222227,0.98f},{0xF2F7FF,0.08f},{0xF2F7FF,0.14f},{0xF2F7FF,0.20f},
          {0xF2F3F5,1},{0x121316,1},{0x0A84FF,1},{0xF5F5F7,1},{0xA8ABB4,1},{0x787C87,1},{0xFFFFFF,0.10f},{0x0A0A0D,0.72f},
          {0xF5F5F7,1},{0x000000,0.55f},{0x1E2C3F,1},{0x7FB0F0,1},{0x4ADE80,1},{0xFF453A,0.16f},{0xFF453A,0.42f},{0xFFA6A1,1},
          {0xFF9F0A,0.18f},{0xFFD08A,1},{0x000000,0.48f},{0x36363C,1} },
    };
    return hg_rgba(t[dark ? 1 : 0][i].h, t[dark ? 1 : 0][i].a);
}

// ---- Background MTA workers (zero-payload PostMessageW notifications; joined on teardown) ----
typedef struct {
    SRWLOCK mu; CONDITION_VARIABLE cv; HANDLE th; HWND hwnd; _Atomic bool stop;
    wchar_t *path; uint64_t bytes; bool keep_trim;
    bool has_req, req_precise; double req_sec;
    bool meta_ready, meta_dirty, failed, prev_dirty, peaks_ready, peaks_dirty;
    ReMediaMeta meta; wchar_t err[256];
    ReFrame prev, thumbs[RE_MAX_THUMBS]; bool thumb_dirty[RE_MAX_THUMBS];
    float peaks[RE_PEAK_N];
} ReDecWorker;

typedef struct {
    SRWLOCK mu; HANDLE th; HWND hwnd; _Atomic bool cancel, stop;
    wchar_t *src, *dst; double t0, t1; bool mute, in_place; int kind;
    float progress; bool done, ok, cancelled; wchar_t err[256];
} ReExpWorker;

typedef struct { HgRect r; int id; bool en; } ReHit;
typedef struct {
    HgRect panel, hdr, err, preview, transport, timeline, tracks, film, wave, footer, zslider;
    float track_w; bool compact, has_err, has_wave;
} ReLayout;

typedef struct {
    wchar_t *file_path, name[260], err_msg[256], note[128], exp_name[260];
    ReMediaMeta meta; bool loaded, load_failed, dark, ui_open, tracking, in_dialog;
    double playhead, trim_in, trim_out, rate, zoom, pan, hover_sec, last_tick, last_req_sec;
    bool playing, looping, muted, hov_tl, copied, note_ok, exporting, was_playing;
    int exp_kind, drag, hov_hit, press_hit, hit_n, thumb_n;
    float exp_prog, dpi, drag_off_x, last_mx, last_my, peaks[RE_PEAK_N];
    bool has_peaks; ReFrame preview, thumbs[RE_MAX_THUMBS];
    ReHit hits[28]; ReLayout ly; uint64_t active_gen;
    ReDecWorker *dec; ReExpWorker *exp;
} ReState;

static inline bool re_is_trimmed(const ReState *st) {
    return st->meta.duration_sec > 0.0 && (st->trim_in > 0.005 || st->trim_out < st->meta.duration_sec - 0.005);
}
static inline bool re_is_modified(const ReState *st) { return re_is_trimmed(st) || (st->meta.has_audio && st->muted); }
static inline double re_vis_span(const ReState *st) {
    return st->meta.duration_sec > 0.0 ? st->meta.duration_sec / re_clampd(st->zoom, 1.0, RE_MAX_ZOOM) : 0.0;
}
static inline float re_t2x(const ReLayout *ly, const ReState *st, double t) {
    double sp = re_vis_span(st);
    return sp > 0.0 ? ly->tracks.l + (float)((t - st->pan) / sp) * ly->track_w : ly->tracks.l;
}
static inline double re_x2t(const ReLayout *ly, const ReState *st, float x) {
    double sp = re_vis_span(st);
    if (sp <= 0.0 || ly->track_w <= 0.0f) return 0.0;
    return re_clampd(st->pan + re_clampd((double)(x - ly->tracks.l) / ly->track_w, 0.0, 1.0) * sp, 0.0, st->meta.duration_sec);
}

// ---- Layout & production Direct2D/DirectWrite draw (shared by WM_PAINT and offscreen tests) ----
static inline ReLayout re_compute_layout(float w, float h, const ReState *st) {
    ReLayout ly; memset(&ly, 0, sizeof(ly));
    ly.panel = hg_rc(0, 0, w, h); ly.compact = (w < 680.0f);
    ly.has_err = (st->err_msg[0] != 0); ly.has_wave = st->meta.has_audio;
    float in_w = fmaxf(40.0f, w - RE_PAD * 2.0f), y = 10.0f;
    ly.hdr = hg_rc(RE_PAD, y, in_w, RE_HDR_H); y += RE_HDR_H + 8.0f;
    if (ly.has_err) { ly.err = hg_rc(RE_PAD, y, in_w, RE_ERR_H); y += RE_ERR_H + 8.0f; }
    float trk_h = RE_FILM_H + (ly.has_wave ? (RE_LANE_GAP + RE_WAVE_H) : 0.0f);
    float tl_h = RE_WELL_PV * 2.0f + RE_RULER_H + trk_h;
    float below = 8.0f + RE_TR_H + 8.0f + tl_h + 10.0f + RE_FTR_H + 12.0f;
    float prev_h = fmaxf(64.0f, h - y - below);
    ly.preview = hg_rc(RE_PAD, y, in_w, prev_h); y += prev_h + 8.0f;
    ly.transport = hg_rc(RE_PAD, y, in_w, RE_TR_H); y += RE_TR_H + 8.0f;
    ly.timeline = hg_rc(RE_PAD, y, in_w, tl_h); y += tl_h + 10.0f;
    ly.footer = hg_rc(RE_PAD, y, in_w, RE_FTR_H);
    ly.track_w = fmaxf(1.0f, in_w - RE_WELL_IN * 2.0f);
    ly.tracks = hg_rc(RE_PAD + RE_WELL_IN, ly.timeline.t + RE_WELL_PV + RE_RULER_H, ly.track_w, trk_h);
    ly.film = hg_rc(ly.tracks.l, ly.tracks.t, ly.track_w, RE_FILM_H);
    if (ly.has_wave) ly.wave = hg_rc(ly.tracks.l, ly.film.b + RE_LANE_GAP, ly.track_w, RE_WAVE_H);
    return ly;
}
static inline void re_add_hit(ReState *st, HgRect r, int id, bool en) {
    if (st->hit_n < 28) st->hits[st->hit_n++] = (ReHit){ r, id, en };
}
static inline float re_btn_w(HgGfx *g, wchar_t ic, const wchar_t *lbl, float fs, float px) {
    float tw = 0.0f;
    if (lbl && lbl[0]) hg_measure_text(g, lbl, fs, 500u, 0, 0, 0, &tw, NULL);
    if (ic && lbl && lbl[0]) return px * 2.0f + 14.0f + 6.0f + ceilf(tw);
    return ic ? (px * 2.0f + 14.0f) : (px * 2.0f + ceilf(tw));
}
static inline void re_draw_btn(ReState *st, HgGfx *g, HgRect r, int id, int kind, wchar_t ic,
                        const wchar_t *lbl, float fs, bool en, bool active, bool ok_fg, float hair) {
    re_add_hit(st, r, id, en);
    bool d = st->dark, hov = en && st->hov_hit == id, dn = en && st->press_hit == id;
    HgColor bg = { 0, 0, 0, 0 }, fg = re_c(d, ok_fg ? REC_OK : REC_TEXT);
    if (kind == RE_BTN_PRI) { bg = re_c(d, REC_PRI); bg.a = !en ? 0.35f : (dn ? 0.80f : (hov ? 0.90f : 1.0f)); fg = re_c(d, REC_PRIFG); }
    else if (kind == RE_BTN_WARN) { bg = re_c(d, REC_WNBG); if (hov || dn) bg.a += 0.08f; fg = re_c(d, REC_WNFG); }
    else if (kind == RE_BTN_N) bg = re_c(d, dn ? REC_BTNP : (hov || active ? REC_BTNH : REC_BTN));
    else if (dn || hov || active) bg = re_c(d, dn ? REC_BTNP : (active ? REC_BTNH : REC_BTN));
    if (!en && kind != RE_BTN_PRI) fg.a *= 0.38f;
    if (bg.a > 0.0f) hg_fill_rrect(g, r, RE_BTN_R, bg);
    if (kind == RE_BTN_N || (active && kind == RE_BTN_GHOST))
        hg_stroke_rrect(g, hg_inset(r, hair * 0.5f, hair * 0.5f), RE_BTN_R, hair, re_c(d, REC_HAIR));
    if (ic && (!lbl || !lbl[0])) { hg_draw_icon(g, ic, r, fs + 1.0f, fg); return; }
    if (!ic) { hg_draw_text(g, lbl, r, fs, 500u, fg, HG_AL_CENTER, HG_VA_CENTER, HG_TF_TABULAR, 0); return; }
    float tw = 0.0f; hg_measure_text(g, lbl, fs, 500u, 0, 0, 0, &tw, NULL);
    float x = r.l + roundf((hg_rw(r) - (14.0f + 6.0f + ceilf(tw))) * 0.5f);
    hg_draw_icon(g, ic, hg_rc(x, r.t, 14.0f, hg_rh(r)), fs + 0.5f, fg);
    hg_draw_text(g, lbl, hg_rc(x + 20.0f, r.t, ceilf(tw) + 2.0f, hg_rh(r)), fs, 500u, fg, HG_AL_LEFT, HG_VA_CENTER, 0, 0);
}
static inline const ReFrame *re_nearest_thumb(const ReState *st, double t) {
    const ReFrame *best = NULL; double bd = 1e30;
    for (int i = 0; i < RE_MAX_THUMBS; i++) if (st->thumbs[i].px) {
        double d = fabs(st->thumbs[i].time_sec - t);
        if (d < bd) { bd = d; best = &st->thumbs[i]; }
    }
    return best;
}
static inline double re_tick_step(double span, float track_w) {
    static const double kB[6] = { 0.1, 0.2, 0.5, 1.0, 2.0, 5.0 };
    double min_s = span * 74.0 / fmax(1.0, (double)track_w);
    for (double sc = 1.0; sc < 1e6; sc *= 10.0)
        for (int i = 0; i < 6; i++) if (kB[i] * sc >= min_s) return kB[i] * sc;
    return 10.0;
}
static inline void re_draw_needle(HgGfx *g, bool d, float x, float top, float bot, bool ghost) {
    HgColor ink = re_c(d, REC_HND), halo = re_c(d, REC_HALO);
    if (ghost) { ink.a *= 0.40f; halo.a *= 0.35f; }
    hg_fill_rect(g, hg_rc(x - 1.5f, top, 3.0f, bot - top), halo);
    hg_fill_rect(g, hg_rc(x - 0.75f, top, 1.5f, bot - top), ink);
    if (!ghost) {
        hg_fill_rrect(g, hg_rc(x - 5.0f, top - 7.0f, 10.0f, 6.5f), 2.0f, ink);
        HgPt tri[3] = { { x - 4.5f, top - 1.0f }, { x + 4.5f, top - 1.0f }, { x, top + 3.5f } };
        hg_draw_path(g, tri, 3, true, 0, ink);
    }
}
static inline void re_draw_timeline(ReState *st, HgGfx *g, const ReLayout *ly, float hair, bool locked) {
    bool d = st->dark; HgRect wb = ly->timeline, tr = ly->tracks, fr = ly->film;
    hg_fill_rrect(g, wb, RE_WELL_R, re_c(d, REC_WELL));
    hg_stroke_rrect(g, hg_inset(wb, hair * 0.5f, hair * 0.5f), RE_WELL_R, hair, re_c(d, REC_HAIR));
    double dur = st->meta.duration_sec, span = re_vis_span(st);
    if (dur > 0.0 && span > 0.0) {
        double step = re_tick_step(span, ly->track_w), at = ceil(st->pan / step - 1e-9) * step;
        float ry = wb.t + RE_WELL_PV - 1.0f;
        for (int k = 0; k < 64 && at <= st->pan + span + 1e-6 && at <= dur + 1e-6; k++, at += step) {
            float x = re_t2x(ly, st, at); wchar_t lb[24];
            if (step < 0.999) re_fmt_clock(at, lb, 24);
            else { int sc = (int)llround(at); _snwprintf(lb, 24, L"%02d:%02d", sc / 60, sc % 60); lb[23] = 0; }
            float lw = 0; hg_measure_text(g, lb, 10.5f, 400u, 0, HG_TF_TABULAR, 0, &lw, NULL);
            float lx = (at < 1e-6) ? x : (x + lw * 0.5f > tr.r ? x - lw : x - lw * 0.5f);
            if (lx >= tr.l - 1.0f && lx + lw <= tr.r + 1.0f)
                hg_draw_text(g, lb, hg_rc(lx, ry, ceilf(lw) + 2.0f, 14.0f), 10.5f, 400u, re_c(d, REC_FAINT), 0, 2, HG_TF_TABULAR, 0);
            hg_fill_rect(g, hg_rc(x - 0.5f, ry + 16.0f, 1.0f, 5.0f), re_c(d, REC_HAIR));
        }
    }
    // Filmstrip lane
    bool fl = hg_push_rrect_layer(g, fr, RE_LANE_R, 1.0f);
    if (!fl) hg_push_clip(g, fr);
    hg_fill_rect(g, fr, re_c(d, REC_LANE));
    if (dur > 0.0 && span > 0.0) {
        float full = re_t2x(ly, st, dur) - re_t2x(ly, st, 0.0);
        int cnt = (int)fmaxf(4.0f, fminf(120.0f, roundf(full / 96.0f)));
        float cell = full / (float)cnt, orig = re_t2x(ly, st, 0.0);
        int i0 = (int)fmaxf(0.0f, floorf((fr.l - orig) / cell));
        for (int i = i0; i < cnt; i++) {
            float cx = orig + (float)i * cell; if (cx >= fr.r) break;
            float x0 = floorf(cx), x1 = ceilf(cx + cell);
            const ReFrame *th = re_nearest_thumb(st, dur * ((double)i + 0.5) / (double)cnt);
            if (th) hg_draw_pbgra(g, th->px, th->w, th->h, hg_rc(x0, fr.t, x1 - x0, RE_FILM_H), 0, true, 1.0f);
            if (i > i0) hg_fill_rect(g, hg_rc(x0, fr.t, hair, RE_FILM_H), hg_gray(0, d ? 0.35f : 0.16f));
        }
    }
    if (fl) hg_pop_layer(g); else hg_pop_clip(g);
    hg_stroke_rrect(g, hg_inset(fr, hair * 0.5f, hair * 0.5f), RE_LANE_R, hair, re_c(d, REC_HAIR));
    // Optional audio waveform lane
    if (ly->has_wave) {
        HgRect wr = ly->wave; float op = st->muted ? 0.32f : 1.0f;
        bool wl = hg_push_rrect_layer(g, wr, 5.0f, op);
        if (!wl) hg_push_clip(g, wr);
        hg_fill_rect(g, wr, re_c(d, REC_WBG));
        float mid = (wr.t + wr.b) * 0.5f; HgColor wf = re_c(d, REC_WFG);
        if (st->has_peaks && dur > 0.0) {
            int nb = (int)ceilf(hg_rw(wr) / 3.0f);
            for (int i = 0; i < nb; i++) {
                float bx = wr.l + (float)i * 3.0f;
                int b0 = (int)floor(re_x2t(ly, st, bx) / dur * RE_PEAK_N);
                int b1 = (int)ceil(re_x2t(ly, st, bx + 3.0f) / dur * RE_PEAK_N);
                if (b0 < 0) b0 = 0; if (b0 >= RE_PEAK_N) b0 = RE_PEAK_N - 1; if (b1 <= b0) b1 = b0 + 1; if (b1 > RE_PEAK_N) b1 = RE_PEAK_N;
                float pk = 0.0f; for (int k = b0; k < b1; k++) if (st->peaks[k] > pk) pk = st->peaks[k];
                float hh = fmaxf(1.0f, hg_clampf(pk, 0, 1) * (RE_WAVE_H * 0.5f - 2.5f));
                hg_fill_rect(g, hg_rc(bx, mid - hh, 1.5f, hh * 2.0f), wf);
            }
        } else {
            wf.a = 0.35f; hg_fill_rect(g, hg_rc(wr.l + 6.0f, mid - 0.75f, hg_rw(wr) - 12.0f, 1.5f), wf);
        }
        if (wl) hg_pop_layer(g); else hg_pop_clip(g);
        if (st->muted) {
            float mw = 0; hg_measure_text(g, L"Muted on export", 10.5f, 500u, 0, 0, 0, &mw, NULL);
            HgRect mr = hg_rc(wr.l + 6.0f, wr.t + 3.0f, ceilf(mw) + 12.0f, hg_rh(wr) - 6.0f);
            HgColor mb = re_c(d, REC_WELL); mb.a = 0.84f;
            hg_fill_rrect(g, mr, 4.0f, mb);
            hg_draw_text(g, L"Muted on export", mr, 10.5f, 500u, re_c(d, REC_MUTED), 2, 2, 0, 0);
        }
    }
    if (dur > 0.0 && span > 0.0) {
        float ax = hg_clampf(re_t2x(ly, st, st->trim_in), tr.l, tr.r);
        float bx = hg_clampf(re_t2x(ly, st, st->trim_out), tr.l, tr.r);
        if (ax > tr.l + 0.5f) hg_fill_rect(g, hg_rc(tr.l, tr.t, ax - tr.l, hg_rh(tr)), re_c(d, REC_DIM));
        if (bx < tr.r - 0.5f) hg_fill_rect(g, hg_rc(bx, tr.t, tr.r - bx, hg_rh(tr)), re_c(d, REC_DIM));
        bool trimmed = re_is_trimmed(st), hi = trimmed || st->hov_tl || st->drag == RE_DRAG_IN || st->drag == RE_DRAG_OUT;
        if (bx > ax + 1.0f && hi) {
            HgColor rail = re_c(d, REC_HND); rail.a = trimmed ? 0.92f : 0.45f;
            hg_fill_rect(g, hg_rc(ax, tr.t, bx - ax, 2.0f), rail);
            hg_fill_rect(g, hg_rc(ax, tr.b - 2.0f, bx - ax, 2.0f), rail);
        }
        // Trim in/out handles (always discoverable; crisp full contrast when trimmed/hovered/dragged)
        double ends[2] = { st->trim_in, st->trim_out };
        for (int i = 0; i < 2; i++) {
            if (ends[i] < st->pan - 1e-6 || ends[i] > st->pan + span + 1e-6) continue;
            float gx = roundf(re_t2x(ly, st, ends[i])), gh = hg_rh(tr);
            HgRect gr = hg_rc(gx - RE_HND_W * 0.5f, tr.t, RE_HND_W, gh);
            HgColor hc = re_c(d, REC_HND); if (!hi) hc.a = 0.68f;
            hg_stroke_rrect(g, hg_inset(gr, -0.5f, -0.5f), 4.5f, 1.0f, re_c(d, REC_HALO));
            hg_fill_rrect(g, gr, 4.0f, hc);
            hg_fill_rrect(g, hg_rc(gx - 1.0f, roundf(tr.t + (gh - 14.0f) * 0.5f), 2.0f, 14.0f), 1.0f, re_c(d, REC_BG));
        }
        float nt = tr.t - 5.0f;
        if (st->hov_tl && !locked && st->drag == RE_DRAG_NONE && st->hover_sec >= st->pan && st->hover_sec <= st->pan + span) {
            float hx = re_t2x(ly, st, st->hover_sec), px = re_t2x(ly, st, st->playhead);
            if (fabsf(hx - ax) >= 8 && fabsf(hx - bx) >= 8 && fabsf(hx - px) >= 8) re_draw_needle(g, d, hx, nt, tr.b, true);
        }
        if (st->playhead >= st->pan - 1e-6 && st->playhead <= st->pan + span + 1e-6)
            re_draw_needle(g, d, re_t2x(ly, st, st->playhead), nt, tr.b, false);
    }
    re_add_hit(st, wb, RE_HIT_TIMELINE, !locked && dur > 0.0);
}
static inline void re_draw(ReState *st, HgGfx *g, float w, float h, float dpi, bool standalone_frame) {
    bool d = st->dark, locked = st->exporting, ready = st->loaded && st->meta.duration_sec > 0.0 && !locked;
    float hair = dpi >= 144.0f ? (96.0f / dpi) : 1.0f;
    st->hit_n = 0; st->ly = re_compute_layout(w, h, st); ReLayout *ly = &st->ly;
    bool clip_card = false;
    if (standalone_frame) { hg_fill_rrect(g, ly->panel, RE_RAD, re_c(d, REC_BG)); clip_card = hg_push_rrect_layer(g, ly->panel, RE_RAD, 1.0f); }
    else hg_fill_rect(g, ly->panel, re_c(d, REC_BG));

    // Header: filename + modified dot (left), Reset + metadata + Audio toggle (right)
    float rx = ly->hdr.r, hy = ly->hdr.t;
    if (st->meta.has_audio) {
        const wchar_t *ml = ly->compact ? NULL : (st->muted ? L"Muted" : L"Audio");
        wchar_t mic = st->muted ? 0xE74F : 0xE767;
        float mw = re_btn_w(g, mic, ml, 12.0f, ly->compact ? 8.0f : 10.0f); rx -= mw;
        re_draw_btn(st, g, hg_rc(rx, hy + 2, mw, 28), RE_HIT_MUTE, st->muted ? RE_BTN_WARN : RE_BTN_N, mic, ml, 12.0f, !locked, false, false, hair);
        rx -= 8.0f;
    }
    if (st->meta.width && st->meta.height) {
        wchar_t meta[80], sz[24]; re_fmt_bytes(st->meta.file_bytes, sz, 24);
        if (ly->compact) _snwprintf(meta, 80, L"%u\u00D7%u", st->meta.width, st->meta.height);
        else _snwprintf(meta, 80, L"%u\u00D7%u \u00B7 %.0f fps \u00B7 %ls", st->meta.width, st->meta.height, st->meta.fps, sz);
        meta[79] = 0; float mw = 0; hg_measure_text(g, meta, 11.5f, 400u, 0, HG_TF_TABULAR, 0, &mw, NULL);
        rx -= ceilf(mw);
        hg_draw_text(g, meta, hg_rc(rx, hy, ceilf(mw) + 2, RE_HDR_H), 11.5f, 400u, re_c(d, REC_MUTED), 1, 2, HG_TF_TABULAR, 0);
        rx -= 10.0f;
    }
    if (re_is_modified(st)) {
        const wchar_t *rl = ly->compact ? NULL : L"Reset";
        float rw = re_btn_w(g, 0xE7A7, rl, 12.0f, 9.0f); rx -= rw;
        re_draw_btn(st, g, hg_rc(rx, hy + 2, rw, 28), RE_HIT_RESET, RE_BTN_GHOST, 0xE7A7, rl, 12.0f, !locked, false, false, hair);
        rx -= 8.0f;
    }
    hg_draw_icon(g, 0xE714, hg_rc(ly->hdr.l, hy, 20, RE_HDR_H), 14.0f, re_c(d, REC_MUTED));
    const wchar_t *nm = st->name[0] ? st->name : L"Recording";
    float nx = ly->hdr.l + 24.0f, nw = fmaxf(20.0f, rx - nx - (re_is_modified(st) ? 14.0f : 0.0f));
    hg_draw_text(g, nm, hg_rc(nx, hy, nw, RE_HDR_H), 13.0f, 600u, re_c(d, REC_TEXT), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    if (re_is_modified(st)) {
        float tw = 0; hg_measure_text(g, nm, 13.0f, 600u, nw, HG_TF_ELLIPSIS, 0, &tw, NULL);
        hg_fill_ellipse(g, nx + fminf(nw, tw) + 8.0f, hy + RE_HDR_H * 0.5f, 3.0f, 3.0f, re_c(d, REC_ACC));
    }

    // Optional error banner (Windows N / missing codec / decode or export error)
    if (ly->has_err) {
        hg_fill_rrect(g, ly->err, RE_BTN_R, re_c(d, REC_EBG));
        hg_stroke_rrect(g, hg_inset(ly->err, hair * 0.5f, hair * 0.5f), RE_BTN_R, hair, re_c(d, REC_EBD));
        hg_draw_icon(g, 0xE7BA, hg_rc(ly->err.l + 10, ly->err.t, 16, RE_ERR_H), 13.5f, re_c(d, REC_EFG));
        hg_draw_text(g, st->err_msg, hg_rc(ly->err.l + 32, ly->err.t, hg_rw(ly->err) - 64, RE_ERR_H),
                     12.0f, 500u, re_c(d, REC_EFG), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        re_draw_btn(st, g, hg_rc(ly->err.r - 28, ly->err.t + 5, 24, 24), RE_HIT_ERR_CLOSE, RE_BTN_GHOST, 0xE711, NULL, 9.5f, !locked, false, false, hair);
    }

    // Aspect-fit rounded video preview stage
    hg_fill_rrect(g, ly->preview, RE_WELL_R, re_c(d, REC_STAGE));
    if (st->preview.px) {
        float pw = hg_rw(ly->preview), ph = hg_rh(ly->preview);
        float sc = fminf(pw / (float)st->preview.w, ph / (float)st->preview.h);
        float dw = roundf((float)st->preview.w * sc), dh = roundf((float)st->preview.h * sc);
        HgRect dst = hg_rc(ly->preview.l + roundf((pw - dw) * 0.5f), ly->preview.t + roundf((ph - dh) * 0.5f), dw, dh);
        bool pl = hg_push_rrect_layer(g, ly->preview, RE_WELL_R, 1.0f);
        hg_draw_pbgra(g, st->preview.px, st->preview.w, st->preview.h, dst, 0.0f, false, 1.0f);
        if (pl) hg_pop_layer(g);
    } else {
        float cy = (ly->preview.t + ly->preview.b) * 0.5f;
        hg_draw_icon(g, st->load_failed ? 0xE7BA : 0xE714, hg_rc(ly->preview.l, cy - 26, hg_rw(ly->preview), 28), 22.0f, hg_rgba(0xFFFFFF, 0.42f));
        hg_draw_text(g, st->load_failed ? L"Unable to decode video" : L"Loading recording...",
                     hg_rc(ly->preview.l, cy + 6, hg_rw(ly->preview), 20), 12.5f, 400u, hg_rgba(0xFFFFFF, 0.58f), 2, 2, 0, 0);
    }
    hg_stroke_rrect(g, hg_inset(ly->preview, hair * 0.5f, hair * 0.5f), RE_WELL_R, hair, re_c(d, REC_HAIR));
    re_add_hit(st, ly->preview, RE_HIT_PREVIEW, ready);

    // Transport bar: clock + speed + loop (left), prev/play/next (center), zoom (right)
    HgRect tb = ly->transport; float ty = tb.t, lx = tb.l + 4.0f;
    wchar_t c_cur[24], c_tot[28], spd[16];
    re_fmt_clock(st->playhead, c_cur, 24); re_fmt_clock(st->meta.duration_sec, c_tot + 3, 24);
    c_tot[0] = L' '; c_tot[1] = L'/'; c_tot[2] = L' '; re_fmt_rate(st->rate, spd, 16);
    float cw = 0, tw = 0;
    hg_measure_text(g, c_cur, 12.5f, 500u, 0, HG_TF_TABULAR, 0, &cw, NULL);
    hg_draw_text(g, c_cur, hg_rc(lx, ty, ceilf(cw) + 2, RE_TR_H), 12.5f, 500u, re_c(d, REC_TEXT), 0, 2, HG_TF_TABULAR, 0);
    lx += ceilf(cw);
    hg_measure_text(g, c_tot, 12.5f, 400u, 0, HG_TF_TABULAR, 0, &tw, NULL);
    hg_draw_text(g, c_tot, hg_rc(lx, ty, ceilf(tw) + 2, RE_TR_H), 12.5f, 400u, re_c(d, REC_MUTED), 0, 2, HG_TF_TABULAR, 0);
    lx += ceilf(tw) + 8.0f;
    re_draw_btn(st, g, hg_rc(lx, ty + 4, 44, 28), RE_HIT_SPEED, RE_BTN_GHOST, 0, spd, 12.0f, ready, fabs(st->rate - 1.0) > 0.05, false, hair);
    lx += 48.0f;
    re_draw_btn(st, g, hg_rc(lx, ty + 4, 30, 28), RE_HIT_LOOP, RE_BTN_GHOST, 0xE8EE, NULL, 12.5f, ready, st->looping, false, hair);

    float gx = tb.l + roundf((hg_rw(tb) - 108.0f) * 0.5f);
    re_draw_btn(st, g, hg_rc(gx, ty + 2, 32, 32), RE_HIT_PREV, RE_BTN_GHOST, 0xE892, NULL, 13.0f, ready, false, false, hair);
    re_draw_btn(st, g, hg_rc(gx + 36, ty, 36, 36), RE_HIT_PLAY, RE_BTN_N, st->playing ? 0xE769 : 0xE768, NULL, 14.5f, ready, st->playing, false, hair);
    re_draw_btn(st, g, hg_rc(gx + 76, ty + 2, 32, 32), RE_HIT_NEXT, RE_BTN_GHOST, 0xE893, NULL, 13.0f, ready, false, false, hair);

    float zx = tb.r - 4.0f, sl_w = ly->compact ? 64.0f : 96.0f;
    re_draw_btn(st, g, hg_rc(zx - 26, ty + 5, 26, 26), RE_HIT_ZIN, RE_BTN_GHOST, 0xE710, NULL, 10.5f, ready && st->zoom < RE_MAX_ZOOM - 0.01, false, false, hair);
    zx -= 30.0f;
    HgRect sl = hg_rc(zx - sl_w, ty + 8, sl_w, 20); ly->zslider = sl;
    float zf = (float)re_clampd((st->zoom - 1.0) / (RE_MAX_ZOOM - 1.0), 0.0, 1.0), smy = (sl.t + sl.b) * 0.5f;
    hg_fill_rrect(g, hg_rc(sl.l, smy - 2, sl_w, 4), 2, re_c(d, REC_BTN));
    if (zf > 0.001f) hg_fill_rrect(g, hg_rc(sl.l, smy - 2, sl_w * zf, 4), 2, re_c(d, REC_ACC));
    float kx = sl.l + 6.0f + (sl_w - 12.0f) * zf;
    hg_fill_ellipse(g, kx, smy, 6.0f, 6.0f, re_c(d, ready ? REC_HND : REC_FAINT));
    re_add_hit(st, hg_inset(sl, -2, -4), RE_HIT_ZSLIDER, ready);
    zx -= sl_w + 4.0f;
    re_draw_btn(st, g, hg_rc(zx - 26, ty + 5, 26, 26), RE_HIT_ZOUT, RE_BTN_GHOST, 0xE738, NULL, 10.5f, ready && st->zoom > 1.01, false, false, hair);

    // Timeline well
    re_draw_timeline(st, g, ly, hair, locked);

    // Footer: selection/status (left), Reveal / Copy / Save As / Save / Done (right)
    HgRect fb = ly->footer; float fx = fb.r; bool mod = re_is_modified(st);
    float dw = re_btn_w(g, 0, L"Done", 12.5f, 14.0f); fx -= dw;
    re_draw_btn(st, g, hg_rc(fx, fb.t, dw, RE_FTR_H), RE_HIT_DONE, mod ? RE_BTN_N : RE_BTN_PRI, 0, L"Done", 12.5f, !locked, false, false, hair);
    if (mod) {
        float sw = re_btn_w(g, 0xE74E, L"Save", 12.5f, 14.0f); fx -= 8.0f + sw;
        re_draw_btn(st, g, hg_rc(fx, fb.t, sw, RE_FTR_H), RE_HIT_SAVE, RE_BTN_PRI, 0xE74E, L"Save", 12.5f, ready, false, false, hair);
    }
    float saw = re_btn_w(g, 0xE792, L"Save As", 12.5f, 11.0f); fx -= 8.0f + saw;
    re_draw_btn(st, g, hg_rc(fx, fb.t, saw, RE_FTR_H), RE_HIT_SAVE_AS, RE_BTN_N, 0xE792, L"Save As", 12.5f, ready, false, false, hair);
    const wchar_t *cpl = ly->compact ? NULL : (st->copied ? L"Copied" : L"Copy");
    wchar_t cpi = st->copied ? 0xE73E : 0xE8C8;
    float cpw = re_btn_w(g, cpi, cpl, 12.5f, ly->compact ? 9.0f : 11.0f); fx -= 8.0f + cpw;
    re_draw_btn(st, g, hg_rc(fx, fb.t, cpw, RE_FTR_H), RE_HIT_COPY, RE_BTN_N, cpi, cpl, 12.5f, !locked && st->file_path != NULL, false, st->copied, hair);
    const wchar_t *rvl = ly->compact ? NULL : L"Reveal";
    float rvw = re_btn_w(g, 0xE838, rvl, 12.5f, ly->compact ? 9.0f : 10.0f); fx -= 6.0f + rvw;
    re_draw_btn(st, g, hg_rc(fx, fb.t, rvw, RE_FTR_H), RE_HIT_REVEAL, RE_BTN_GHOST, 0xE838, rvl, 12.5f, !locked && st->file_path != NULL, false, false, hair);

    wchar_t stat[160] = L""; HgColor sc = re_c(d, REC_MUTED);
    if (st->note[0]) { _snwprintf(stat, 160, L"%ls", st->note); sc = re_c(d, st->note_ok ? REC_OK : REC_TEXT); }
    else if (st->meta.duration_sec > 0.0) {
        double kept = fmax(0.0, st->trim_out - st->trim_in);
        if (re_is_trimmed(st)) {
            wchar_t a[20], b[20]; re_fmt_clock(st->trim_in, a, 20); re_fmt_clock(st->trim_out, b, 20);
            _snwprintf(stat, 160, ly->compact ? L"%.1fs selected" : L"%.1fs selected (%ls - %ls)", kept, a, b);
        } else _snwprintf(stat, 160, ly->compact ? L"%.1fs total" : L"%.1fs total \u00B7 Space play \u00B7 I/O trim", kept);
    }
    stat[159] = 0;
    if (fx - fb.l > 24.0f)
        hg_draw_text(g, stat, hg_rc(fb.l + 2, fb.t, fx - fb.l - 10, RE_FTR_H), 12.0f, st->note[0] ? 500u : 400u, sc, 0, 2, HG_TF_TABULAR | HG_TF_ELLIPSIS | HG_TF_CLIP, 0);

    // Export progress card (centered over preview so the trimmed timeline stays visible)
    if (st->exporting) {
        hg_fill_rect(g, ly->panel, re_c(d, REC_SCRIM));
        float cw2 = fminf(392.0f, w - 32.0f), ch2 = 140.0f;
        float cx = roundf((w - cw2) * 0.5f), cy = roundf(fmaxf(20.0f, (ly->preview.t + ly->preview.b - ch2) * 0.5f));
        HgRect cr = hg_rc(cx, cy, cw2, ch2);
        hg_draw_shadow_rrect(g, cr, 12.0f, 18.0f, 6.0f, d ? 0.50f : 0.22f);
        hg_fill_rrect(g, cr, 12.0f, re_c(d, REC_CARD));
        hg_stroke_rrect(g, hg_inset(cr, hair * 0.5f, hair * 0.5f), 12.0f, hair, re_c(d, REC_BORDER));
        const wchar_t *ttl = st->exp_kind == RE_EXP_SAVE ? L"Saving trimmed recording"
                           : (st->exp_kind == RE_EXP_COPY ? L"Preparing trimmed copy" : L"Exporting MP4");
        hg_draw_text(g, ttl, hg_rc(cx + 18, cy + 16, cw2 - 36, 22), 14.5f, 600u, re_c(d, REC_TEXT), 0, 2, 0, 0);
        wchar_t sub[180]; uint32_t ow = 0, oh = 0; re_fit_export_dims(st->meta.width, st->meta.height, 0, &ow, &oh);
        const wchar_t *aud = (st->meta.has_audio && !st->muted) ? L"H.264 + AAC" : L"H.264";
        _snwprintf(sub, 180, L"%ls \u00B7 %.1fs \u00B7 %u\u00D7%u \u00B7 %ls",
                   st->exp_name[0] ? st->exp_name : nm, fmax(0.0, st->trim_out - st->trim_in), ow, oh, aud);
        sub[179] = 0;
        hg_draw_text(g, sub, hg_rc(cx + 18, cy + 40, cw2 - 36, 18), 11.5f, 400u, re_c(d, REC_MUTED), 0, 2, HG_TF_ELLIPSIS | HG_TF_TABULAR | HG_TF_CLIP, 0);
        float p = hg_clampf(st->exp_prog, 0.0f, 1.0f), bw = cw2 - 36.0f - 44.0f;
        HgRect pr = hg_rc(cx + 18, cy + 72, bw, 6.0f);
        hg_fill_rrect(g, pr, 3.0f, re_c(d, REC_BTN));
        if (p > 0.005f) hg_fill_rrect(g, hg_rc(pr.l, pr.t, fmaxf(6.0f, bw * p), 6.0f), 3.0f, re_c(d, REC_ACC));
        wchar_t pct[16]; _snwprintf(pct, 16, L"%d%%", (int)lroundf(p * 100.0f)); pct[15] = 0;
        hg_draw_text(g, pct, hg_rc(pr.r + 6, cy + 65, 38, 20), 12.0f, 500u, re_c(d, REC_TEXT), 1, 2, HG_TF_TABULAR, 0);
        float cnw = re_btn_w(g, 0, L"Cancel", 12.0f, 14.0f);
        re_draw_btn(st, g, hg_rc(cr.r - 18 - cnw, cr.b - 14 - 28, cnw, 28), RE_HIT_CANCEL, RE_BTN_N, 0, L"Cancel", 12.0f, true, false, false, hair);
    }
    if (clip_card) hg_pop_layer(g);
    if (standalone_frame) hg_stroke_rrect(g, hg_inset(ly->panel, hair * 0.5f, hair * 0.5f), RE_RAD, hair, re_c(d, REC_BORDER));
}

#endif // HEX_REC_EDITOR_VIEWS_WIN_H
