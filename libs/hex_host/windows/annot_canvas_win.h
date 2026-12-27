// Ephemeral Annotate ink canvas helpers for Windows 11 (Direct2D): streamline/pressure
// ink smoothing, 420 ms tapered laser beam (10 nested winding-fill shells), start edge glow,
// 4 DIP pointer dot, custom 32-bit pen cursor, and exact TSV stroke serialization.
// Mirrors mac/annot_overlay_canvas.h and Rust Hex capture_capsule/ink.rs.
#ifndef HEX_ANNOT_CANVAS_WIN_H
#define HEX_ANNOT_CANVAS_WIN_H

#include "annot_picker_win.h"
#include "../mac/annot_style.h"

#define AO_INK_WIDTH   ((float)HEX_ANNOT_INK_WIDTH)
#define AO_START_MOVE  3.0f
#define AO_MIN_STEP    1.2f
#define AO_GLOW_PEAK   0.45f
#define AO_GLOW_MS     1100ULL
#define AO_MAX_PTS     1500u
#define AO_MAX_LINES   16384u
#define AO_BEAM_REACH  12.0f

enum { AO_BEAM_GLOW = 8, AO_BEAM_BODY = AO_BEAM_GLOW, AO_BEAM_CORE, AO_BEAM_PARTS };
enum { AO_MOD_SHIFT = 1u, AO_MOD_ALT = 2u, AO_MOD_CTRL = 4u, AO_MOD_WIN = 8u };

typedef struct { float x, y, w; } AoSample;
typedef struct { float x, y; uint64_t t; } AoTimedPt;
typedef struct { HgPt pt; float sx, sy, rot; UINT32 sweep, size; } AoArcSeg;
_Static_assert(sizeof(AoArcSeg) == 28, "D2D1_ARC_SEGMENT");

typedef struct {
    uint64_t  t0, t1, lift_at;
    bool      laser;
    HgRect    bbox;
    HgPt     *pts;
    uint64_t *dts; // capture-relative ms
    size_t    n, cap;
} AoStroke;

static inline void ao_stroke_free(AoStroke *s) {
    if (!s) return;
    free(s->pts); free(s->dts);
    free(s);
}
static inline void ao_bbox_add(HgRect *b, HgPt p) {
    if (p.x < b->l) b->l = p.x;
    if (p.y < b->t) b->t = p.y;
    if (p.x > b->r) b->r = p.x;
    if (p.y > b->b) b->b = p.y;
}
static inline bool ao_stroke_push(AoStroke *s, HgPt p, uint64_t t) {
    if (s->n >= AO_MAX_PTS) {
        size_t m = 0;
        for (size_t i = 0; i < s->n; i += 2) { s->pts[m] = s->pts[i]; s->dts[m] = s->dts[i]; m++; }
        if (s->n > 1 && (s->n % 2u) == 0u) { s->pts[m] = s->pts[s->n - 1]; s->dts[m] = s->dts[s->n - 1]; m++; }
        s->n = m;
    }
    if (s->n == s->cap) {
        size_t nc = s->cap ? s->cap * 2u : 64u;
        HgPt *np = (HgPt *)realloc(s->pts, nc * sizeof(HgPt));
        if (!np) return false;
        s->pts = np;
        uint64_t *nd = (uint64_t *)realloc(s->dts, nc * sizeof(uint64_t));
        if (!nd) return false;
        s->dts = nd; s->cap = nc;
    }
    if (s->n == 0) s->bbox = (HgRect){ p.x, p.y, p.x, p.y };
    else ao_bbox_add(&s->bbox, p);
    s->pts[s->n] = p;
    s->dts[s->n] = t;
    s->n++;
    return true;
}
static inline float ao_stroke_alpha(const AoStroke *s, uint64_t now_ms, bool canvas_only) {
    if (!s || s->lift_at == 0) return 1.0f;
    uint64_t hold = canvas_only ? 1800u : 650u, fade = canvas_only ? 800u : 650u;
    uint64_t age = now_ms > s->lift_at ? now_ms - s->lift_at : 0u;
    if (age <= hold) return 1.0f;
    if (age >= hold + fade) return 0.0f;
    double t = (double)(age - hold) / (double)fade;
    return (float)((1.0 - t) * (1.0 - t));
}
static inline double ao_smoothstep(double a, double b, double x) {
    double t = hg_unit((x - a) / (b - a));
    return t * t * (3.0 - 2.0 * t);
}
// Matches Rust Hex ink.rs: 0.45 * smooth(0, 120, ms) * (1 - smooth(350, 1100, ms)).
static inline float ao_glow_alpha(uint64_t age_ms) {
    if (age_ms >= AO_GLOW_MS) return 0.0f;
    double ms = (double)age_ms;
    return (float)(AO_GLOW_PEAK * ao_smoothstep(0.0, 120.0, ms) * (1.0 - ao_smoothstep(350.0, (double)AO_GLOW_MS, ms)));
}

// ---- Exact modifier & countdown-hold rules (mac/annot_overlay_canvas.h) ----
static inline AcPenState ao_pen_state(uint32_t mods, bool pen_toggle, bool hold_draw,
                                      bool wait_shift_up, bool stroking, bool stroke_laser) {
    bool chord = (mods & (AO_MOD_CTRL | AO_MOD_WIN)) != 0;
    bool alt = (mods & AO_MOD_ALT) != 0;
    AcPenState s = { .locked = pen_toggle, .stroking = stroking };
    s.held = hold_draw || ((mods & AO_MOD_SHIFT) != 0 && !chord && !wait_shift_up);
    s.laser = stroking ? stroke_laser : (alt && !hold_draw && (s.locked || s.held));
    return s;
}
static inline bool ao_holds(bool inside, bool held, HgPt rest, HgPt at) {
    return inside && (held || hypotf(at.x - rest.x, at.y - rest.y) > 2.0f);
}

// ---- Normalization & TSV serialization (exact schema for src/annotate/pipeline.blood) ----
static inline void ao_norm_point(HgRect target, HgPt p, long long *ox, long long *oy) {
    double tw = (double)hg_rw(target), th = (double)hg_rh(target);
    double nx = tw > 0.0 ? ((double)p.x - (double)target.l) / tw * 10000.0 : 0.0;
    double ny = th > 0.0 ? ((double)p.y - (double)target.t) / th * 10000.0 : 0.0;
    nx = !isfinite(nx) ? 0.0 : fmin(fmax(nx, 0.0), 10000.0);
    ny = !isfinite(ny) ? 0.0 : fmin(fmax(ny, 0.0), 10000.0);
    *ox = llround(nx);
    *oy = llround(ny);
}
static inline char *ao_serialize_stroke(const AoStroke *s, HgRect target, long long fw, long long fh) {
    if (!s || s->n == 0) return NULL;
    size_t cap = 128u + s->n * 38u;
    char *buf = (char *)malloc(cap);
    if (!buf) return NULL;
    const char *tool = s->laser ? "5" : "0";
    const char *col = s->laser ? "#FF2930" : "#FF3B30";
    int n = snprintf(buf, cap, "%llu\t%llu\t%lld\t%lld\t%s\t%s\t4.5\t",
                     (unsigned long long)s->t0, (unsigned long long)s->t1, fw, fh, tool, col);
    if (n <= 0 || (size_t)n >= cap) { free(buf); return NULL; }
    size_t off = (size_t)n;
    for (size_t i = 0; i < s->n; i++) {
        long long nx = 0, ny = 0;
        ao_norm_point(target, s->pts[i], &nx, &ny);
        uint64_t dt = s->dts[i] >= s->t0 ? (s->dts[i] - s->t0) : 0u;
        int w = snprintf(buf + off, cap - off, "%s%lld,%lld,%llu",
                         i > 0 ? "," : "", nx, ny, (unsigned long long)dt);
        if (w <= 0 || off + (size_t)w + 2u >= cap) { free(buf); return NULL; }
        off += (size_t)w;
    }
    buf[off++] = '\n';
    buf[off] = '\0';
    return buf;
}
static inline char *ao_serialize_click(uint64_t t_ms, HgRect target, long long fw, long long fh, HgPt p) {
    long long nx = 0, ny = 0;
    ao_norm_point(target, p, &nx, &ny);
    char *buf = (char *)malloc(160u);
    if (!buf) return NULL;
    int n = snprintf(buf, 160u, "%llu\t%llu\t%lld\t%lld\tclick\t#FF3B30\t0.0\t%lld,%lld,0\n",
                     (unsigned long long)t_ms, (unsigned long long)t_ms, fw, fh, nx, ny);
    if (n <= 0 || n >= 160) { free(buf); return NULL; }
    return buf;
}

// ---- Pure smoothing helpers (ported from Rust Hex crates/capture/src/sketch.rs) ----
static inline size_t ao_smooth_ink_points(const HgPt *pts, size_t n, AoSample *out, size_t out_cap) {
    if (!pts || n == 0 || !out || out_cap == 0) return 0;
    if (n == 1) { out[0] = (AoSample){ pts[0].x, pts[0].y, 0.85f }; return 1; }
    AoSample *filt = (AoSample *)malloc((n + 1u) * sizeof(AoSample));
    if (!filt) return 0;
    size_t fn = 0;
    float pressure = 0.85f;
    filt[fn++] = (AoSample){ pts[0].x, pts[0].y, 0.85f };
    for (size_t i = 1; i < n; i++) {
        AoSample prev = filt[fn - 1];
        float nx = prev.x + (pts[i].x - prev.x) * 0.45f, ny = prev.y + (pts[i].y - prev.y) * 0.45f;
        float d = hypotf(nx - prev.x, ny - prev.y);
        if (d >= 0.5f) {
            float target_w = 1.08f - 0.36f * hg_clampf(d / 14.0f, 0.0f, 1.0f);
            pressure += (target_w - pressure) * 0.32f;
            filt[fn++] = (AoSample){ nx, ny, hg_clampf(pressure, 0.65f, 1.12f) };
        }
    }
    HgPt last = pts[n - 1]; AoSample prev = filt[fn - 1];
    if (hypotf(last.x - prev.x, last.y - prev.y) >= 0.5f)
        filt[fn++] = (AoSample){ last.x, last.y, hg_clampf(pressure, 0.65f, 1.12f) };
    else { filt[fn - 1].x = last.x; filt[fn - 1].y = last.y; }
    size_t on = 0;
    if (fn <= 2) {
        for (size_t i = 0; i < fn && on < out_cap; i++) out[on++] = filt[i];
        free(filt); return on;
    }
    out[on++] = filt[0];
    for (size_t i = 1; i + 1 < fn && on < out_cap; i++) {
        AoSample p0 = filt[i - 1], c = filt[i], p2 = filt[i + 1];
        AoSample a = { (p0.x + c.x) * 0.5f, (p0.y + c.y) * 0.5f, (p0.w + c.w) * 0.5f };
        AoSample b = (i + 2 == fn) ? p2 : (AoSample){ (c.x + p2.x) * 0.5f, (c.y + p2.y) * 0.5f, (c.w + p2.w) * 0.5f };
        float span = hypotf(c.x - a.x, c.y - a.y) + hypotf(b.x - c.x, b.y - c.y);
        int steps = (int)hg_clampf(ceilf(span / 3.0f), 2.0f, 8.0f);
        for (int s = 0; s < steps && on < out_cap; s++) {
            float u = (float)s / (float)steps, iv = 1.0f - u;
            out[on++] = (AoSample){ iv * iv * a.x + 2 * iv * u * c.x + u * u * b.x,
                                    iv * iv * a.y + 2 * iv * u * c.y + u * u * b.y,
                                    iv * iv * a.w + 2 * iv * u * c.w + u * u * b.w };
        }
    }
    if (on < out_cap) out[on++] = filt[fn - 1];
    free(filt);
    return on;
}
static inline size_t ao_slice_laser_window(const AoTimedPt *pts, size_t n, uint64_t now_ms,
                                           uint64_t tail_ms, AoSample *out, size_t out_cap) {
    if (!pts || n == 0 || tail_ms == 0 || !out || out_cap == 0) return 0;
    uint64_t cutoff = now_ms > tail_ms ? (now_ms - tail_ms) : 0u;
    size_t on = 0;
    for (size_t i = 0; i < n && on < out_cap; i++) {
        uint64_t t = pts[i].t;
        if (t > now_ms + 50u) break;
        if (t < cutoff) {
            if (i + 1 < n && pts[i + 1].t >= cutoff && pts[i + 1].t > t) {
                float fr = hg_clampf((float)(cutoff - t) / (float)(pts[i + 1].t - t), 0.0f, 1.0f);
                out[on++] = (AoSample){ pts[i].x + (pts[i + 1].x - pts[i].x) * fr,
                                        pts[i].y + (pts[i + 1].y - pts[i].y) * fr, 0.0f };
            }
            continue;
        }
        uint64_t age = now_ms > t ? (now_ms - t) : 0u;
        out[on++] = (AoSample){ pts[i].x, pts[i].y, hg_clampf(1.0f - (float)age / (float)tail_ms, 0.0f, 1.0f) };
    }
    return on;
}
static inline size_t ao_smooth_laser_points(const AoSample *pts, size_t n, AoSample *out, size_t out_cap) {
    if (!pts || n == 0 || !out || out_cap == 0) return 0;
    if (n == 1) { out[0] = pts[0]; return 1; }
    AoSample *filt = (AoSample *)malloc((n + 2u) * sizeof(AoSample));
    if (!filt) return 0;
    size_t fn = 0;
    filt[fn++] = pts[0];
    for (size_t i = 1; i < n; i++) {
        AoSample prev = filt[fn - 1];
        float nx = prev.x + (pts[i].x - prev.x) * 0.47f, ny = prev.y + (pts[i].y - prev.y) * 0.47f;
        if (hypotf(nx - prev.x, ny - prev.y) >= 0.4f) filt[fn++] = (AoSample){ nx, ny, pts[i].w };
    }
    AoSample last = pts[n - 1], prev = filt[fn - 1];
    if (hypotf(last.x - prev.x, last.y - prev.y) >= 0.4f) {
        filt[fn++] = (AoSample){ prev.x + (last.x - prev.x) * 0.65f, prev.y + (last.y - prev.y) * 0.65f, last.w };
        filt[fn++] = last;
    } else filt[fn - 1] = last;
    if (fn < 2) { out[0] = filt[0]; free(filt); return 1; }
    size_t on = 0;
    if (fn == 2) {
        int steps = (int)hg_clampf(ceilf(hypotf(filt[1].x - filt[0].x, filt[1].y - filt[0].y) / 2.5f), 2.0f, 16.0f);
        for (int s = 0; s <= steps && on < out_cap; s++) {
            float t = (float)s / (float)steps;
            out[on++] = (AoSample){ filt[0].x + (filt[1].x - filt[0].x) * t,
                                    filt[0].y + (filt[1].y - filt[0].y) * t,
                                    filt[0].w + (filt[1].w - filt[0].w) * t };
        }
    } else {
        AoSample m0 = { (filt[0].x + filt[1].x) * 0.5f, (filt[0].y + filt[1].y) * 0.5f, (filt[0].w + filt[1].w) * 0.5f };
        int s0 = (int)hg_clampf(ceilf(hypotf(m0.x - filt[0].x, m0.y - filt[0].y) / 2.5f), 2.0f, 8.0f);
        for (int s = 0; s < s0 && on < out_cap; s++) {
            float t = (float)s / (float)s0;
            out[on++] = (AoSample){ filt[0].x + (m0.x - filt[0].x) * t,
                                    filt[0].y + (m0.y - filt[0].y) * t,
                                    filt[0].w + (m0.w - filt[0].w) * t };
        }
        for (size_t i = 1; i + 1 < fn && on < out_cap; i++) {
            AoSample p0 = filt[i - 1], c = filt[i], p2 = filt[i + 1];
            AoSample a = { (p0.x + c.x) * 0.5f, (p0.y + c.y) * 0.5f, (p0.w + c.w) * 0.5f };
            AoSample b = (i + 2 == fn) ? p2 : (AoSample){ (c.x + p2.x) * 0.5f, (c.y + p2.y) * 0.5f, (c.w + p2.w) * 0.5f };
            float span = hypotf(c.x - a.x, c.y - a.y) + hypotf(b.x - c.x, b.y - c.y);
            int steps = (int)hg_clampf(ceilf(span / 2.2f), 3.0f, 14.0f);
            for (int s = 0; s < steps && on < out_cap; s++) {
                float u = (float)s / (float)steps, iv = 1.0f - u;
                out[on++] = (AoSample){ iv * iv * a.x + 2 * iv * u * c.x + u * u * b.x,
                                        iv * iv * a.y + 2 * iv * u * c.y + u * u * b.y,
                                        iv * iv * a.w + 2 * iv * u * c.w + u * u * b.w };
            }
        }
        if (on < out_cap) out[on++] = filt[fn - 1];
    }
    free(filt);
    if (on < 2) return on;
    float total = 0.0f;
    for (size_t i = 1; i < on; i++) total += hypotf(out[i].x - out[i - 1].x, out[i].y - out[i - 1].y);
    float taper = hg_clampf(total, 16.0f, 140.0f), acc = 0.0f;
    for (size_t i = 0; i < on; i++) {
        if (i > 0) acc += hypotf(out[i].x - out[i - 1].x, out[i].y - out[i - 1].y);
        float u = hg_clampf(acc / taper, 0.0f, 1.0f), arc = u * (2.0f - u);
        float life = hg_clampf(out[i].w, 0.0f, 1.0f), tt = life * life * (3.0f - 2.0f * life);
        out[i].w = hg_clampf(arc * tt, 0.0f, 1.0f);
    }
    return on;
}
static inline size_t ao_thin_samples(AoSample *sm, size_t n) {
    if (n < 3) return n;
    size_t m = 1;
    for (size_t i = 1; i + 1 < n; i++) {
        AoSample a = sm[m - 1], b = sm[i], c = sm[i + 1];
        float ax = b.x - a.x, ay = b.y - a.y, bx = c.x - b.x, by = c.y - b.y, run = hypotf(ax, ay);
        bool bends = ax * bx + ay * by < 0.9994f * run * hypotf(bx, by);
        if (bends || run > 24.0f || fabsf(b.w - a.w) > 0.04f) sm[m++] = b;
    }
    sm[m++] = sm[n - 1];
    return m;
}
static inline float ao_beam_radius(int part, float w) {
    if (part == AO_BEAM_CORE) return 0.9f * powf(w, 0.82f);
    if (part == AO_BEAM_BODY) return 2.45f * powf(w, 0.68f);
    return (AO_BEAM_REACH - 1.2f * (float)part) * (0.28f + 0.72f * w) * fminf(1.0f, w * 12.0f);
}

// ---- Direct2D canvas drawing ----
static inline void ao_draw_glow_strip(HgGfx *g, HgCom *sc, HgRect r, HgPt p0, HgPt p1) {
    HgLGradProps lp = { p0, p1 }; HgCom *br = NULL;
    if (SUCCEEDED(HG_CALL(g->rt, 10, HRESULT, (HgCom *, const HgLGradProps *, const void *, HgCom *, HgCom **))(
            g->rt, &lp, NULL, sc, &br)) && br) {
        HG_CALL(g->rt, 17, void, (HgCom *, const HgRect *, HgCom *))(g->rt, &r, br);
        hg_rel(&br);
    }
}
static inline void ao_draw_glow(HgGfx *g, float w, float h, float a) {
    if (a <= 0.002f || w <= 0.0f || h <= 0.0f) return;
    float pk = fminf(1.0f, a * 0.85f), reach = 28.0f;
    HgStop st[5] = {
        { 0.00f, hg_rgba(AC_INK, pk) },         { 0.25f, hg_rgba(AC_INK, pk * 0.52f) },
        { 0.52f, hg_rgba(AC_INK, pk * 0.20f) }, { 0.78f, hg_rgba(AC_INK, pk * 0.05f) },
        { 1.00f, hg_rgba(AC_INK, 0.0f) },
    };
    HgCom *sc = NULL;
    if (FAILED(HG_CALL(g->rt, 9, HRESULT, (HgCom *, const HgStop *, UINT32, UINT32, UINT32, HgCom **))(
            g->rt, st, 5u, 0u, 0u, &sc)) || !sc) return;
    ao_draw_glow_strip(g, sc, hg_rc(0, 0, w, reach),         (HgPt){ 0, 0 }, (HgPt){ 0, reach });
    ao_draw_glow_strip(g, sc, hg_rc(0, h - reach, w, reach), (HgPt){ 0, h }, (HgPt){ 0, h - reach });
    ao_draw_glow_strip(g, sc, hg_rc(0, 0, reach, h),         (HgPt){ 0, 0 }, (HgPt){ reach, 0 });
    ao_draw_glow_strip(g, sc, hg_rc(w - reach, 0, reach, h), (HgPt){ w, 0 }, (HgPt){ w - reach, 0 });
    hg_rel(&sc);
}
static inline void ao_draw_ink(HgGfx *g, const AoStroke *s, float alpha) {
    if (!s || s->n == 0 || alpha <= 0.003f) return;
    size_t cap = s->n * 8u + 4u;
    AoSample *sm = (AoSample *)malloc(cap * sizeof(AoSample));
    if (!sm) return;
    size_t sn = ao_smooth_ink_points(s->pts, s->n, sm, cap);
    if (sn == 0) { free(sm); return; }
    bool layered = false;
    if (alpha < 0.999f) {
        float pad = AO_INK_WIDTH * 2.5f;
        HgRect b = { s->bbox.l - pad, s->bbox.t - pad, s->bbox.r + pad, s->bbox.b + pad };
        HgLayerParams lp = { b, NULL, 0u, k_hg_ident, hg_clampf(alpha, 0.0f, 1.0f), NULL, 0u };
        HG_CALL(g->rt, 40, void, (HgCom *, const HgLayerParams *, HgCom *))(g->rt, &lp, NULL);
        layered = true;
    }
    HgColor ink = hg_rgba(AC_INK, 1.0f);
    if (sn == 1) {
        float r = AO_INK_WIDTH * hg_clampf(sm[0].w, 0.55f, 1.15f) * 0.5f;
        hg_fill_ellipse(g, sm[0].x, sm[0].y, r, r, ink);
    } else {
        for (size_t i = 0; i + 1 < sn; i++) {
            float w0 = AO_INK_WIDTH * hg_clampf(sm[i].w, 0.55f, 1.15f);
            float w1 = AO_INK_WIDTH * hg_clampf(sm[i + 1].w, 0.55f, 1.15f);
            hg_draw_line(g, (HgPt){ sm[i].x, sm[i].y }, (HgPt){ sm[i + 1].x, sm[i + 1].y }, (w0 + w1) * 0.5f, ink, true);
        }
    }
    if (layered) hg_pop_layer(g);
    free(sm);
}
static inline void ao_fill_beam_part(HgGfx *g, const AoSample *sm, size_t sn, int part, HgColor col) {
    if (sn < 2 || col.a <= 0.001f) return;
    HgCom *pg = NULL, *sk = NULL;
    if (FAILED(HG_CALL(g->d2d, 10, HRESULT, (HgCom *, HgCom **))(g->d2d, &pg))) return;
    if (SUCCEEDED(HG_CALL(pg, 17, HRESULT, (HgCom *, HgCom **))(pg, &sk))) {
        HG_CALL(sk, 3, void, (HgCom *, UINT32))(sk, 1u); // D2D1_FILL_MODE_WINDING
        float px = 0.0f, py = 0.0f;
        HgPt a = { 0, 0 }, b = { 0, 0 };
        for (size_t i = 0; i < sn; i++) {
            bool last = (i + 1 == sn);
            float x = sm[i].x, y = sm[i].y, r = ao_beam_radius(part, hg_clampf(sm[i].w, 0.0f, 1.0f));
            float dx = last ? px : sm[i + 1].x - x, dy = last ? py : sm[i + 1].y - y, d = hypotf(dx, dy);
            dx = d > 1e-6f ? dx / d : px; dy = d > 1e-6f ? dy / d : py;
            float nx = -(dy + py), ny = dx + px, nl = hypotf(nx, ny), k = nl > 1e-6f ? r / nl : 0.0f;
            HgPt a1 = { x + nx * k, y + ny * k }, b1 = { x - nx * k, y - ny * k };
            if (i > 0) {
                bool back = (b1.x - a.x) * (b.y - a1.y) - (b1.y - a.y) * (b.x - a1.x) < 0.0f;
                HG_CALL(sk, 5, void, (HgCom *, HgPt, UINT32))(sk, a, 0u);
                HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, back ? b : a1);
                HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, b1);
                HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, back ? a1 : b);
                HG_CALL(sk, 8, void, (HgCom *, UINT32))(sk, 1u);
            }
            if (r > 0.02f && (i == 0 || last || dx * px + dy * py < 0.9f)) {
                AoArcSeg s1 = { { x - r, y }, r, r, 0.0f, 1u, 0u };
                AoArcSeg s2 = { { x + r, y }, r, r, 0.0f, 1u, 0u };
                HG_CALL(sk, 5, void, (HgCom *, HgPt, UINT32))(sk, (HgPt){ x + r, y }, 0u);
                HG_CALL(sk, 14, void, (HgCom *, const AoArcSeg *))(sk, &s1);
                HG_CALL(sk, 14, void, (HgCom *, const AoArcSeg *))(sk, &s2);
                HG_CALL(sk, 8, void, (HgCom *, UINT32))(sk, 1u);
            }
            a = a1; b = b1; px = dx; py = dy;
        }
        (void)HG_CALL(sk, 9, HRESULT, (HgCom *))(sk);
        HG_CALL(g->rt, 23, void, (HgCom *, HgCom *, HgCom *, HgCom *))(g->rt, pg, hg_col(g, col), NULL);
        hg_rel(&sk);
    }
    hg_rel(&pg);
}
static inline void ao_draw_laser(HgGfx *g, const AoStroke *s, uint64_t rel_now_ms) {
    if (!s || s->n == 0) return;
    AoTimedPt *tp = (AoTimedPt *)malloc((s->n + 1u) * sizeof(AoTimedPt));
    AoSample *win = (AoSample *)malloc((s->n + 2u) * sizeof(AoSample)), *sm = NULL;
    size_t sn = 0;
    if (tp && win) {
        for (size_t i = 0; i < s->n; i++) tp[i] = (AoTimedPt){ s->pts[i].x, s->pts[i].y, s->dts[i] };
        size_t wn = ao_slice_laser_window(tp, s->n, rel_now_ms, HEX_ANNOT_LASER_TAIL_MS, win, s->n + 2u);
        size_t cap = wn * 14u + 24u;
        sm = wn > 1 ? (AoSample *)malloc(cap * sizeof(AoSample)) : NULL;
        if (sm) sn = ao_thin_samples(sm, ao_smooth_laser_points(win, wn, sm, cap));
    }
    if (sn > 1) {
        float lit = 0.0f;
        for (int k = 0; k < AO_BEAM_PARTS; k++) {
            float u = (float)(k + 1) / (float)AO_BEAM_GLOW, to = 0.50f * u * u * (3.0f - 2.0f * u);
            HgColor c = (k == AO_BEAM_CORE) ? hg_rgba(AC_LASER_HOT, 0.95f)
                      : (k == AO_BEAM_BODY) ? hg_rgba(AC_LASER, 0.88f)
                                            : hg_rgba(AC_LASER, (to - lit) / fmaxf(0.001f, 1.0f - lit));
            if (k < AO_BEAM_GLOW) lit = to;
            ao_fill_beam_part(g, sm, sn, k, c);
        }
    }
    free(sm); free(win); free(tp);
}
static inline void ao_draw_pointer(HgGfx *g, HgPt p) {
    float r = (float)HEX_ANNOT_POINTER_DOT_D * 0.5f;
    hg_fill_ellipse(g, p.x, p.y, r, r, hg_rgba(AC_INK, 1.0f));
}
// Custom 32x32 DIP pen cursor (hotspot 3.5, 28.5), matching mac/annot_overlay_canvas.h.
static inline void ao_draw_pen_cursor_art(HgGfx *g, float ox, float oy) {
    const float nx = 0.70710678f, ny = 0.70710678f, hw = 3.1f;
    HgPt tip = { ox + 3.5f, oy + 28.5f }, col = { ox + 7.2f, oy + 24.8f }, tail = { ox + 26.2f, oy + 5.8f };
    HgPt cL = { col.x + nx * hw, col.y + ny * hw }, cR = { col.x - nx * hw, col.y - ny * hw };
    HgPt tL = { tail.x + nx * hw, tail.y + ny * hw }, tR = { tail.x - nx * hw, tail.y - ny * hw };
    // White halo outline (tapered cleanly around the conical nib)
    HgColor wh = hg_rgba(0xFFFFFFu, 0.95f);
    HgPt body_out[6] = { tip, cL, tL, tR, cR, tip };
    hg_draw_path(g, body_out, 6, false, 2.4f, wh);
    hg_fill_ellipse(g, tail.x, tail.y, hw + 1.2f, hw + 1.2f, wh);
    // Dark charcoal barrel + rounded tail cap
    HgPt bar[4] = { cL, tL, tR, cR };
    hg_draw_path(g, bar, 4, true, 0.0f, hg_rgba(0x161618u, 1.0f));
    hg_fill_ellipse(g, tail.x, tail.y, hw, hw, hg_rgba(0x161618u, 1.0f));
    // Red conical nib (#FF3B30)
    HgPt nib[3] = { tip, cL, cR };
    hg_draw_path(g, nib, 3, true, 0.0f, hg_rgba(AC_INK, 1.0f));
}
static inline HCURSOR ao_make_pen_cursor(HgGfx *g, float dpi) {
    float cdpi = isfinite(dpi) ? hg_clampf(dpi, 48.0f, 384.0f) : 96.0f;
    float sc = cdpi / 96.0f;
    int sz = (int)lroundf(32.0f * sc);
    if (sz < 16) sz = 16;
    if (sz > 128) sz = 128;
    HgSurface sf = { 0 };
    if (!hg_surf_ensure(&sf, sz, sz) || !hg_gfx_begin(g, &sf, cdpi)) { hg_surf_free(&sf); return NULL; }
    ao_draw_pen_cursor_art(g, 0.0f, 0.0f);
    bool ok = hg_gfx_end(g);
    GdiFlush();
    HCURSOR cur = NULL;
    if (ok) {
        HBITMAP mask = CreateBitmap(sz, sz, 1, 1, NULL);
        if (mask) {
            SelectObject(sf.dc, sf.old_bmp);
            ICONINFO ii = { .fIcon = FALSE, .xHotspot = (DWORD)lroundf(3.5f * sc),
                            .yHotspot = (DWORD)lroundf(28.5f * sc), .hbmMask = mask, .hbmColor = sf.bmp };
            cur = (HCURSOR)CreateIconIndirect(&ii);
            SelectObject(sf.dc, sf.bmp);
            DeleteObject(mask);
        }
    }
    hg_surf_free(&sf);
    return cur;
}
#endif
