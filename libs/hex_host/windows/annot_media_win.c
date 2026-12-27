// Headless Windows annotation media renderer: Direct2D/DirectWrite stroke and badge
// compositing with normalized autocrop, dark contact sheet, and async Media Foundation
// batch export (annot_media_batch_win.h). Mirrors mac/annot_media_mac.m.
// Exports exact 5 ABI symbols: hex_mac_annot_render_frame, hex_mac_annot_render_contact_sheet,
// hex_mac_annot_batch_{submit,poll,cancel}. (extract_frame lives in media_win.c.)
#include "annot_wic_win.h"
#include "../mac/annot_style.h"
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <ctype.h>
#include <errno.h>
#include <float.h>

#define AM_MAX_STROKE_PT 65536u

typedef struct { const char *p; size_t n; } AmSlice;
typedef struct { HgPt p1, p2; } AmQuadBez;
typedef struct { float x, y, r; } AmPlacedBadge;
_Static_assert(sizeof(AmQuadBez) == 16, "D2D1_QUADRATIC_BEZIER_SEGMENT");

static _Atomic uint64_t g_am_tmp_seq = 0;

// ---- TSV slicing helpers ----
static bool am_is_ws(char c) { return c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\v' || c == '\f'; }
static AmSlice am_trim(AmSlice s) {
    while (s.n > 0 && am_is_ws(s.p[0])) { s.p++; s.n--; }
    while (s.n > 0 && am_is_ws(s.p[s.n - 1])) s.n--;
    return s;
}
static bool am_next_line(const char **cur, const char *end, AmSlice *out) {
    if (*cur >= end) return false;
    const char *s = *cur, *nl = (const char *)memchr(s, '\n', (size_t)(end - s));
    size_t n = nl ? (size_t)(nl - s) : (size_t)(end - s);
    *cur = nl ? nl + 1 : end;
    if (n > 0 && s[n - 1] == '\r') n--;
    *out = (AmSlice){ s, n };
    return true;
}
static size_t am_split_tabs(AmSlice line, AmSlice *cols, size_t max_cols, bool join_tail, bool *overflow) {
    if (overflow) *overflow = false;
    const char *p = line.p, *end = line.p + line.n;
    size_t c = 0;
    while (c < max_cols) {
        if (join_tail && c + 1 == max_cols) { cols[c++] = (AmSlice){ p, (size_t)(end - p) }; return c; }
        const char *tab = (const char *)memchr(p, '\t', (size_t)(end - p));
        if (!tab) { cols[c++] = (AmSlice){ p, (size_t)(end - p) }; return c; }
        cols[c++] = (AmSlice){ p, (size_t)(tab - p) };
        p = tab + 1;
    }
    if (overflow) *overflow = true;
    return c;
}
static double am_parse_f64(AmSlice s) {
    s = am_trim(s);
    if (s.n == 0) return 0.0;
    char buf[96];
    size_t n = s.n < sizeof(buf) - 1 ? s.n : sizeof(buf) - 1;
    memcpy(buf, s.p, n);
    buf[n] = '\0';
    return strtod(buf, NULL);
}

// ---- Color, stroke, and non-occluding badge drawing (Direct2D / DirectWrite) ----
static HgColor am_parse_color(AmSlice raw) {
    static const struct { const char *name; HgColor c; } kNames[] = {
        { "red", { 1.0f, 0.27f, 0.23f, 1.0f } },    { "orange", { 1.0f, 0.58f, 0.0f, 1.0f } },
        { "yellow", { 1.0f, 0.84f, 0.04f, 1.0f } }, { "green", { 0.19f, 0.82f, 0.35f, 1.0f } },
        { "blue", { 0.25f, 0.61f, 1.0f, 1.0f } },   { "cyan", { 0.35f, 0.78f, 0.98f, 1.0f } },
        { "purple", { 0.75f, 0.45f, 1.0f, 1.0f } }, { "magenta", { 1.0f, 0.20f, 0.70f, 1.0f } },
        { "pink", { 1.0f, 0.42f, 0.65f, 1.0f } },   { "black", { 0.06f, 0.07f, 0.09f, 1.0f } },
        { "white", { 0.98f, 0.99f, 1.0f, 1.0f } },  { "light", { 0.98f, 0.99f, 1.0f, 1.0f } },
        { "gray", { 0.62f, 0.65f, 0.70f, 1.0f } },  { "grey", { 0.62f, 0.65f, 0.70f, 1.0f } },
    };
    const HgColor def = { 1.0f, 0.27f, 0.23f, 1.0f };
    raw = am_trim(raw);
    if (raw.n == 0 || raw.n >= 32) return def;
    char s[32];
    for (size_t i = 0; i < raw.n; i++) s[i] = (char)tolower((unsigned char)raw.p[i]);
    s[raw.n] = '\0';
    for (size_t i = 0; i < sizeof(kNames) / sizeof(kNames[0]); i++)
        if (!strcmp(s, kNames[i].name)) return kNames[i].c;
    if (s[0] != '#') return def;
    size_t hl = raw.n - 1;
    if (hl != 3 && hl != 6 && hl != 8) return def;
    uint32_t v = 0;
    for (size_t i = 1; i <= hl; i++) {
        char ch = s[i];
        uint32_t d = (ch >= '0' && ch <= '9') ? (uint32_t)(ch - '0')
                   : (ch >= 'a' && ch <= 'f') ? (uint32_t)(ch - 'a' + 10) : 16u;
        if (d > 15u) return def;
        v = (v << 4) | d;
    }
    if (hl == 3) return (HgColor){ ((v >> 8) & 15u) / 15.0f, ((v >> 4) & 15u) / 15.0f, (v & 15u) / 15.0f, 1.0f };
    if (hl == 6) return hg_rgba(v, 1.0f);
    return (HgColor){ ((v >> 24) & 255u) / 255.0f, ((v >> 16) & 255u) / 255.0f,
                      ((v >> 8) & 255u) / 255.0f, (v & 255u) / 255.0f };
}
static void am_draw_smooth(HgGfx *g, const HgPt *pts, size_t n, float lw, HgColor c) {
    if (n < 2 || c.a <= 0.0f) return;
    if (n == 2) { hg_draw_line(g, pts[0], pts[1], lw, c, true); return; }
    HgCom *pg = NULL, *sk = NULL;
    if (FAILED(HG_CALL(g->d2d, 10, HRESULT, (HgCom *, HgCom **))(g->d2d, &pg))) return;
    if (SUCCEEDED(HG_CALL(pg, 17, HRESULT, (HgCom *, HgCom **))(pg, &sk))) {
        HG_CALL(sk, 5, void, (HgCom *, HgPt, UINT32))(sk, pts[0], 1u); // HOLLOW
        for (size_t i = 1; i + 1 < n; i++) {
            AmQuadBez qb = { pts[i], { (pts[i].x + pts[i + 1].x) * 0.5f, (pts[i].y + pts[i + 1].y) * 0.5f } };
            HG_CALL(sk, 12, void, (HgCom *, const AmQuadBez *))(sk, &qb);
        }
        HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, pts[n - 1]);
        HG_CALL(sk, 8, void, (HgCom *, UINT32))(sk, 0u); // OPEN
        (void)HG_CALL(sk, 9, HRESULT, (HgCom *))(sk);
        HG_CALL(g->rt, 22, void, (HgCom *, HgCom *, HgCom *, float, HgCom *))(g->rt, pg, hg_col(g, c), lw, g->round_stroke);
        hg_rel(&sk);
    }
    hg_rel(&pg);
}
static void am_draw_stroke(HgGfx *g, AmSlice line, float out_w, float out_h,
                           double cx0, double cy0, double cw, double ch) {
    AmSlice f[8];
    if (am_split_tabs(line, f, 8, true, NULL) < 8) return;
    double fw = am_parse_f64(f[2]), fh = am_parse_f64(f[3]), width = am_parse_f64(f[6]);
    if (!isfinite(fw) || fw < 0.0) fw = 0.0;
    if (!isfinite(fh) || fh < 0.0) fh = 0.0;
    if (!isfinite(width) || width <= 0.0) width = 4.0;
    AmSlice ts = am_trim(f[4]);
    char tool[32];
    size_t tn = ts.n < sizeof(tool) - 1 ? ts.n : sizeof(tool) - 1;
    for (size_t i = 0; i < tn; i++) tool[i] = (char)tolower((unsigned char)ts.p[i]);
    tool[tn] = '\0';
    HgColor col = am_parse_color(f[5]);

    size_t cap = 64, n = 0;
    HgPt *pts = (HgPt *)malloc(cap * sizeof(HgPt));
    if (!pts) return;
    const char *p = f[7].p, *end = f[7].p + f[7].n;
    double xv = 0.0, yv = 0.0;
    int phase = 0;
    bool more = true;
    while (more && n < AM_MAX_STROKE_PT) {
        const char *cm = (p < end) ? (const char *)memchr(p, ',', (size_t)(end - p)) : NULL;
        AmSlice tok = am_trim((AmSlice){ p, cm ? (size_t)(cm - p) : (size_t)(end - p) });
        if (cm) p = cm + 1; else { p = end; more = false; }
        if (tok.n == 0) continue;
        if (phase == 0) { xv = am_parse_f64(tok); phase = 1; continue; }
        if (phase == 1) { yv = am_parse_f64(tok); phase = 2; continue; }
        phase = 0;
        if (!isfinite(xv) || !isfinite(yv)) continue;
        if (n == cap) {
            size_t ncap = cap * 2u;
            HgPt *np = (HgPt *)realloc(pts, ncap * sizeof(HgPt));
            if (!np) { free(pts); return; }
            pts = np; cap = ncap;
        }
        pts[n++] = (HgPt){ (float)(((xv / 10000.0 - cx0) / cw) * out_w),
                           (float)(((yv / 10000.0 - cy0) / ch) * out_h) };
    }
    if (n == 0) { free(pts); return; }

    double scale = fw > 0.0 ? (double)out_w / (fw * cw) : (fh > 0.0 ? (double)out_h / (fh * ch) : 1.0);
    if (!isfinite(scale) || scale <= 0.0) scale = 1.0;
    float lw = hg_clampf((float)(width * scale), 1.0f, 4096.0f);
    bool highlight = strstr(tool, "highlight") != NULL || !strcmp(tool, "marker") || !strcmp(tool, "hi") || !strcmp(tool, "4");
    bool arrow = !strcmp(tool, "arrow") || !strcmp(tool, "1");
    bool rect_t = strstr(tool, "rect") != NULL || !strcmp(tool, "2");
    bool ell_t = strstr(tool, "ellipse") != NULL || !strcmp(tool, "oval") || !strcmp(tool, "circle") || !strcmp(tool, "3");
    if (highlight && col.a > (float)HEX_ANNOT_HIGHLIGHT_ALPHA) col.a = (float)HEX_ANNOT_HIGHLIGHT_ALPHA;

    if (rect_t || ell_t) {
        float x0 = FLT_MAX, y0 = FLT_MAX, x1 = -FLT_MAX, y1 = -FLT_MAX;
        for (size_t i = 0; i < n; i++) {
            x0 = fminf(x0, pts[i].x); y0 = fminf(y0, pts[i].y);
            x1 = fmaxf(x1, pts[i].x); y1 = fmaxf(y1, pts[i].y);
        }
        if (x1 - x0 > 0.5f && y1 - y0 > 0.5f) {
            if (ell_t) {
                HgEllipse e = { { (x0 + x1) * 0.5f, (y0 + y1) * 0.5f }, (x1 - x0) * 0.5f, (y1 - y0) * 0.5f };
                HG_CALL(g->rt, 20, void, (HgCom *, const HgEllipse *, HgCom *, float, HgCom *))(g->rt, &e, hg_col(g, col), lw, g->round_stroke);
            } else {
                HgRect r = { x0, y0, x1, y1 };
                HG_CALL(g->rt, 16, void, (HgCom *, const HgRect *, HgCom *, float, HgCom *))(g->rt, &r, hg_col(g, col), lw, g->round_stroke);
            }
        }
    } else if (n == 1) {
        float rad = fmaxf(lw * 0.5f, 1.5f);
        hg_fill_ellipse(g, pts[0].x, pts[0].y, rad, rad, col);
    } else {
        am_draw_smooth(g, pts, n, lw, col);
        if (arrow) {
            HgPt tip = pts[n - 1], prev = tip;
            bool found = false;
            for (size_t i = n - 1; i > 0; i--) {
                if (hypotf(pts[i - 1].x - tip.x, pts[i - 1].y - tip.y) > 0.5f) { prev = pts[i - 1]; found = true; break; }
            }
            if (found) {
                double ang = atan2((double)(tip.y - prev.y), (double)(tip.x - prev.x));
                double hlen = hex_annot_arrow_head_len((double)lw, scale);
                double sp = HEX_ANNOT_ARROW_HEAD_ANGLE_RAD;
                HgPt lp = { (float)(tip.x - hlen * cos(ang - sp)), (float)(tip.y - hlen * sin(ang - sp)) };
                HgPt rp = { (float)(tip.x - hlen * cos(ang + sp)), (float)(tip.y - hlen * sin(ang + sp)) };
                hg_draw_line(g, tip, lp, lw, col, true);
                hg_draw_line(g, tip, rp, lw, col, true);
            }
        }
    }
    free(pts);
}
static float am_clamp_badge(float v, float lim, float r) {
    return lim <= 2.0f * r + 4.0f ? lim * 0.5f : fminf(fmaxf(v, r + 2.0f), lim - r - 2.0f);
}
static bool am_badge_fits(HgPt p, float r, float ow, float oh) {
    return p.x >= r + 2.0f && p.x <= ow - r - 2.0f && p.y >= r + 2.0f && p.y <= oh - r - 2.0f;
}
static bool am_badge_clear(HgPt p, float r, const AmPlacedBadge *pl, size_t cnt) {
    for (size_t i = 0; i < cnt; i++)
        if (hypotf(p.x - pl[i].x, p.y - pl[i].y) < r + pl[i].r + 4.0f) return false;
    return true;
}
static HgPt am_place_badge(HgRect box, float r, float ow, float oh, const AmPlacedBadge *pl, size_t cnt) {
    const float gap = 2.0f;
    float cxc = am_clamp_badge(box.l + r, ow, r), cyc = am_clamp_badge(box.t + r, oh, r);
    // Prefer outside top-left of box_norm; flip corners (then edges) when clipped or occupied.
    HgPt cands[8] = {
        { box.l - r - gap, box.t - r - gap }, { box.r + r + gap, box.t - r - gap },
        { box.l - r - gap, box.b + r + gap }, { box.r + r + gap, box.b + r + gap },
        { cxc,             box.t - r - gap }, { cxc,             box.b + r + gap },
        { box.l - r - gap, cyc             }, { box.r + r + gap, cyc             },
    };
    bool have = false; HgPt first = { 0, 0 };
    for (int i = 0; i < 8; i++) {
        if (!am_badge_fits(cands[i], r, ow, oh)) continue;
        if (!have) { first = cands[i]; have = true; }
        if (am_badge_clear(cands[i], r, pl, cnt)) return cands[i];
    }
    HgPt pt = have ? first : (HgPt){ am_clamp_badge(cands[0].x, ow, r), am_clamp_badge(cands[0].y, oh, r) };
    float minx = r + 2.0f, maxx = ow - r - 2.0f, miny = r + 2.0f, maxy = oh - r - 2.0f;
    if (maxx <= minx && maxy <= miny) return pt;
    float step = r * 2.0f + 4.0f;
    size_t tries = cnt * 4u + 8u; if (tries > 64u) tries = 64u;
    for (size_t t = 0; t < tries; t++) {
        if (am_badge_clear(pt, r, pl, cnt)) break;
        pt.x += step;
        if (maxx > minx && pt.x > maxx) {
            pt.x = minx;
            if (maxy > miny) { pt.y += step; if (pt.y > maxy) pt.y = miny; }
        }
        pt.x = am_clamp_badge(pt.x, ow, r);
        pt.y = am_clamp_badge(pt.y, oh, r);
    }
    return pt;
}
static void am_draw_badges(HgGfx *g, const char *tsv, size_t len, float ow, float oh,
                           double cx0, double cy0, double cw, double ch) {
    float base_r = fmaxf(11.0f, fminf(ow, oh) * 0.023f);
    AmPlacedBadge *pl = NULL; size_t np = 0, cap = 0;
    const char *cur = tsv, *end = tsv + len;
    AmSlice line;
    while (am_next_line(&cur, end, &line)) {
        if (line.n == 0) continue;
        AmSlice f[5];
        size_t nf = am_split_tabs(line, f, 5, false, NULL);
        if (nf < 3) continue;
        AmSlice lbl = am_trim(f[0]);
        wchar_t *wl = aw_text_wide((const uint8_t *)lbl.p, lbl.n, 12u);
        size_t wlen = wl ? wcslen(wl) : 0;
        if (!wlen) { free(wl); continue; }
        double bx0 = am_parse_f64(f[1]), by0 = am_parse_f64(f[2]);
        double bx1 = nf >= 5 ? am_parse_f64(f[3]) : bx0, by1 = nf >= 5 ? am_parse_f64(f[4]) : by0;
        if (!isfinite(bx0) || !isfinite(by0) || !isfinite(bx1) || !isfinite(by1)) { free(wl); continue; }
        if (bx1 < bx0) { double t = bx0; bx0 = bx1; bx1 = t; }
        if (by1 < by0) { double t = by0; by0 = by1; by1 = t; }
        if (bx1 < cx0 || bx0 > cx0 + cw || by1 < cy0 || by0 > cy0 + ch) { free(wl); continue; }
        HgRect box = { (float)(((bx0 - cx0) / cw) * ow), (float)(((by0 - cy0) / ch) * oh),
                       (float)(((bx1 - cx0) / cw) * ow), (float)(((by1 - cy0) / ch) * oh) };
        float r = base_r * (wlen > 1 ? fminf(1.6f, 1.0f + 0.22f * (float)(wlen - 1)) : 1.0f);
        HgPt pt = am_place_badge(box, r, ow, oh, pl, np);
        if (np == cap) {
            size_t nc = cap ? cap * 2u : 16u;
            AmPlacedBadge *nb = (AmPlacedBadge *)realloc(pl, nc * sizeof(*pl));
            if (nb) { pl = nb; cap = nc; }
        }
        if (np < cap) pl[np++] = (AmPlacedBadge){ pt.x, pt.y, r };
        hg_fill_ellipse(g, pt.x, pt.y, r, r, (HgColor){ 0.055f, 0.063f, 0.078f, 0.93f });
        HgEllipse el = { pt, r, r };
        HG_CALL(g->rt, 20, void, (HgCom *, const HgEllipse *, HgCom *, float, HgCom *))(
            g->rt, &el, hg_col(g, (HgColor){ 1, 1, 1, 0.96f }), fmaxf(1.5f, r * 0.14f), NULL);
        float fs = r * (wlen > 1 ? 0.92f : 1.18f);
        hg_draw_text(g, wl, hg_rc(pt.x - r, pt.y - r, r * 2.0f, r * 2.0f), fs, 700u,
                     (HgColor){ 1, 1, 1, 1 }, HG_AL_CENTER, HG_VA_CENTER, 0, 0.0f);
        free(wl);
    }
    free(pl);
}

// ---- Frame crop -> scale -> composite, and contact sheet ----
static bool am_render_img(IWICImagingFactory *fac, HgGfx *g, HgSurface *sf,
                          const AwImg *src, uint64_t max_edge, bool opaque,
                          double crop_x0, double crop_y0, double crop_x1, double crop_y1,
                          const char *strokes, size_t st_len, const char *badges, size_t bg_len,
                          AwImg *out) {
    *out = (AwImg){ 0 };
    if (!src || !src->px || !aw_dims_ok(src->w, src->h, AW_MAX_IN_DIM)) return false;
    uint32_t w0 = src->w, h0 = src->h;
    double cx0 = crop_x0, cy0 = crop_y0, cx1 = crop_x1, cy1 = crop_y1;
    if (!(isfinite(cx0) && isfinite(cy0) && isfinite(cx1) && isfinite(cy1)) || !(cx1 > cx0 && cy1 > cy0)) {
        cx0 = 0.0; cy0 = 0.0; cx1 = 1.0; cy1 = 1.0;
    }
    cx0 = fmin(fmax(cx0, 0.0), 1.0); cy0 = fmin(fmax(cy0, 0.0), 1.0);
    cx1 = fmin(fmax(cx1, 0.0), 1.0); cy1 = fmin(fmax(cy1, 0.0), 1.0);
    if (cx1 - cx0 < 0.5 / (double)w0 || cy1 - cy0 < 0.5 / (double)h0) {
        cx0 = 0.0; cy0 = 0.0; cx1 = 1.0; cy1 = 1.0;
    }
    uint32_t rx0 = (uint32_t)floor(cx0 * (double)w0), ry0 = (uint32_t)floor(cy0 * (double)h0);
    uint32_t rx1 = (uint32_t)ceil(cx1 * (double)w0),  ry1 = (uint32_t)ceil(cy1 * (double)h0);
    if (rx0 >= w0) rx0 = w0 - 1u;
    if (ry0 >= h0) ry0 = h0 - 1u;
    if (rx1 > w0) rx1 = w0;
    if (ry1 > h0) ry1 = h0;
    uint32_t rw = rx1 > rx0 ? rx1 - rx0 : 1u, rh = ry1 > ry0 ? ry1 - ry0 : 1u;
    uint32_t ow = rw, oh = rh;
    if (max_edge > 0 && (rw > max_edge || rh > max_edge)) {
        double s = fmin((double)max_edge / (double)rw, (double)max_edge / (double)rh);
        ow = (uint32_t)fmax(1.0, (double)llround((double)rw * s));
        oh = (uint32_t)fmax(1.0, (double)llround((double)rh * s));
    }
    if (!aw_dims_ok(ow, oh, AW_MAX_OUT_DIM)) return false;

    AwImg cropped = { 0 }, scaled = { 0 };
    const uint8_t *base_px = src->px;
    if (rx0 != 0 || ry0 != 0 || rw != w0 || rh != h0) {
        cropped.px = (uint8_t *)malloc((size_t)rw * rh * 4u);
        if (!cropped.px) return false;
        cropped.w = rw; cropped.h = rh;
        for (uint32_t y = 0; y < rh; y++)
            memcpy(cropped.px + (size_t)y * rw * 4u, src->px + ((size_t)(ry0 + y) * w0 + rx0) * 4u, (size_t)rw * 4u);
        base_px = cropped.px;
    }
    if (ow != rw || oh != rh) {
        if (!aw_scale_pbgra(fac, base_px, rw, rh, ow, oh, opaque, &scaled)) { aw_img_free(&cropped); return false; }
        aw_img_free(&cropped);
        base_px = scaled.px;
    }
    bool ok = false;
    if (hg_surf_ensure(sf, (int)ow, (int)oh) && hg_gfx_begin(g, sf, 96.0f)) {
        if (opaque) hg_fill_rect(g, hg_rc(0, 0, (float)ow, (float)oh), (HgColor){ 0, 0, 0, 1 });
        HgBmpProps bp = { { 87u, 1u }, 96.0f, 96.0f };
        HgCom *bmp = NULL;
        if (SUCCEEDED(HG_CALL(g->rt, 4, HRESULT, (HgCom *, HgSizeU, const void *, UINT32, const HgBmpProps *, HgCom **))(
                g->rt, (HgSizeU){ ow, oh }, base_px, ow * 4u, &bp, &bmp)) && bmp) {
            HgRect dst = hg_rc(0, 0, (float)ow, (float)oh);
            HG_CALL(g->rt, 26, void, (HgCom *, HgCom *, const HgRect *, float, UINT32, const HgRect *))(g->rt, bmp, &dst, 1.0f, 0u, NULL);
            hg_rel(&bmp);
            double ecx0 = (double)rx0 / (double)w0, ecy0 = (double)ry0 / (double)h0;
            double ecw = (double)rw / (double)w0, ech = (double)rh / (double)h0;
            if (strokes && st_len) {
                const char *cur = strokes, *end = strokes + st_len; AmSlice ln;
                while (am_next_line(&cur, end, &ln))
                    if (ln.n) am_draw_stroke(g, ln, (float)ow, (float)oh, ecx0, ecy0, ecw, ech);
            }
            if (badges && bg_len) am_draw_badges(g, badges, bg_len, (float)ow, (float)oh, ecx0, ecy0, ecw, ech);
            ok = hg_gfx_end(g);
        } else {
            (void)hg_gfx_end(g);
        }
    }
    aw_img_free(&scaled);
    aw_img_free(&cropped);
    if (!ok) return false;
    GdiFlush();
    size_t npx = (size_t)ow * oh, bytes = npx * 4u;
    uint8_t *px = (uint8_t *)malloc(bytes);
    if (!px) return false;
    memcpy(px, sf->bits, bytes);
    if (opaque) for (size_t i = 0; i < npx; i++) px[i * 4u + 3u] = 0xFFu;
    *out = (AwImg){ px, ow, oh };
    return true;
}
static void am_begin_sheet(HgGfx *g, uint32_t sw, uint32_t sh, const wchar_t *title) {
    hg_fill_rect(g, hg_rc(0, 0, (float)sw, (float)sh), hg_rgba(0x121316u, 1.0f));
    if (title && title[0] && sh >= 36u && sw > 28u) {
        hg_draw_text(g, title, hg_rc(24.0f, 12.0f, fmaxf(1.0f, (float)sw - 48.0f), 26.0f), 19.0f, 700u,
                     (HgColor){ 0.76f, 0.79f, 0.84f, 0.94f }, HG_AL_LEFT, HG_VA_CENTER, HG_TF_ELLIPSIS | HG_TF_CLIP, 0.0f);
    }
}
static void am_draw_sheet_cell(IWICImagingFactory *fac, HgGfx *g, const wchar_t *idx, HgRect cell, const AwImg *img) {
    HgRect fit = cell;
    float cw = hg_rw(cell), ch = hg_rh(cell);
    if (img && img->px && img->w > 0 && img->h > 0) {
        float s = fminf(cw / (float)img->w, ch / (float)img->h);
        float fw = (float)img->w * s, fh = (float)img->h * s;
        HgRect cand = hg_rc(cell.l + (cw - fw) * 0.5f, cell.t + (ch - fh) * 0.5f, fw, fh);
        if (isfinite(cand.l) && isfinite(cand.t) && isfinite(fw) && isfinite(fh) && fw > 0 && fh > 0) fit = cand;
    }
    float rad = fminf(10.0f, fminf(hg_rw(fit), hg_rh(fit)) * 0.06f);
    if (img && img->px && img->w > 0 && img->h > 0) {
        AwImg thumb = { 0 };
        const AwImg *use = img;
        uint32_t tw = (uint32_t)fminf(fmaxf(1.0f, roundf(hg_rw(fit))), (float)AW_MAX_OUT_DIM);
        uint32_t th = (uint32_t)fminf(fmaxf(1.0f, roundf(hg_rh(fit))), (float)AW_MAX_OUT_DIM);
        if (fac && (img->w > tw * 2u || img->h > th * 2u) && aw_scale_pbgra(fac, img->px, img->w, img->h, tw, th, false, &thumb))
            use = &thumb;
        hg_draw_pbgra(g, use->px, use->w, use->h, fit, rad, false, 1.0f);
        aw_img_free(&thumb);
    } else {
        hg_fill_rrect(g, fit, rad, (HgColor){ 0.11f, 0.12f, 0.14f, 1.0f });
    }
    hg_stroke_rrect(g, hg_inset(fit, 0.5f, 0.5f), hg_inner_r(rad, 0.5f), 1.0f, (HgColor){ 1, 1, 1, 0.13f });
    if (idx && idx[0]) {
        float tw = 0.0f;
        hg_measure_text(g, idx, 12.5f, 700u, 0.0f, 0, 0.0f, &tw, NULL);
        float ph = 22.0f, pad_h = 8.0f, ins = 8.0f, pw = fmaxf(ph, ceilf(tw) + pad_h * 2.0f);
        HgRect pill = hg_rc(fit.l + ins, fit.t + ins, pw, ph);
        hg_fill_rrect(g, pill, ph * 0.5f, (HgColor){ 0.055f, 0.063f, 0.078f, 0.86f });
        hg_stroke_rrect(g, hg_inset(pill, 0.5f, 0.5f), ph * 0.5f - 0.5f, 1.0f, (HgColor){ 1, 1, 1, 0.22f });
        hg_draw_text(g, idx, pill, 12.5f, 700u, (HgColor){ 1, 1, 1, 0.96f }, HG_AL_CENTER, HG_VA_CENTER, 0, 0.0f);
    }
}

uint64_t hex_mac_annot_render_frame(const uint8_t *clean_png, uint64_t cp_len,
                                    const uint8_t *out_png, uint64_t op_len,
                                    double crop_x0, double crop_y0, double crop_x1, double crop_y1,
                                    const uint8_t *strokes_tsv, uint64_t st_len,
                                    const uint8_t *badges_tsv, uint64_t bg_len) {
    if ((st_len > 0 && !strokes_tsv) || (bg_len > 0 && !badges_tsv) ||
        st_len > (1u << 22) || bg_len > (1u << 20)) return 0;
    wchar_t *in_w = aw_path_wide(clean_png, cp_len), *out_w = aw_path_wide(out_png, op_len);
    if (!in_w || !out_w || aw_bad_out_w(out_w) || hex_mac_win_is_reparse(out_png, op_len)) {
        free(in_w); free(out_w); return 0;
    }
    bool uninit = false;
    if (!aw_enter_com(&uninit)) { free(in_w); free(out_w); return 0; }
    IWICImagingFactory *fac = NULL;
    AwImg src = { 0 }, dst = { 0 };
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    uint64_t ok = 0;
    if ((fac = aw_make_factory()) != NULL &&
        aw_load_image(fac, in_w, clean_png, cp_len, 0u, &src) &&
        am_render_img(fac, &g, &sf, &src, 0, false, crop_x0, crop_y0, crop_x1, crop_y1,
                      (const char *)strokes_tsv, (size_t)st_len, (const char *)badges_tsv, (size_t)bg_len, &dst) &&
        aw_write_png(fac, &dst, false, out_w, out_png, op_len, &g_am_tmp_seq)) {
        ok = 1u;
    }
    aw_img_free(&dst); aw_img_free(&src);
    hg_surf_free(&sf); hg_gfx_free(&g);
    AW_REL(fac);
    if (uninit) CoUninitialize();
    free(in_w); free(out_w);
    return ok;
}

uint64_t hex_mac_annot_render_contact_sheet(uint64_t width, uint64_t height,
                                            const uint8_t *cells_tsv, uint64_t ct_len,
                                            const uint8_t *title, uint64_t title_len,
                                            const uint8_t *out_png, uint64_t op_len) {
    if (!width || !height || width > 4096u || height > 4096u || !out_png || !op_len) return 0;
    if ((ct_len > 0 && !cells_tsv) || ct_len > (1u << 23) ||
        (ct_len > 0 && memchr(cells_tsv, '\0', (size_t)ct_len)) || !aw_valid_utf8(cells_tsv, ct_len)) return 0;
    wchar_t *out_w = aw_path_wide(out_png, op_len);
    if (!out_w || aw_bad_out_w(out_w) || hex_mac_win_is_reparse(out_png, op_len)) { free(out_w); return 0; }
    bool uninit = false;
    if (!aw_enter_com(&uninit)) { free(out_w); return 0; }
    IWICImagingFactory *fac = NULL;
    wchar_t *tw = aw_text_wide(title, title_len, 240u);
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    uint64_t ok = 0;
    uint32_t sw = (uint32_t)width, sh = (uint32_t)height;
    if ((fac = aw_make_factory()) != NULL &&
        hg_surf_ensure(&sf, (int)sw, (int)sh) && hg_gfx_begin(&g, &sf, 96.0f)) {
        am_begin_sheet(&g, sw, sh, tw);
        const char *cur = (const char *)cells_tsv, *end = cur ? cur + ct_len : NULL;
        AmSlice line; size_t line_no = 0;
        while (cur && am_next_line(&cur, end, &line)) {
            if (!line.n) continue;
            AmSlice f[6];
            if (am_split_tabs(line, f, 6, true, NULL) < 6) continue;
            double x = am_parse_f64(f[1]), y = am_parse_f64(f[2]), w = am_parse_f64(f[3]), h = am_parse_f64(f[4]);
            if (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h) || !(w > 0.0 && h > 0.0)) continue;
            HgRect cell = hg_rc((float)x, (float)y, (float)w, (float)h);
            if (!isfinite(cell.l) || !isfinite(cell.t) || !isfinite(cell.r) || !isfinite(cell.b) ||
                !(hg_rw(cell) > 0.0f && hg_rh(cell) > 0.0f)) continue;
            if (!f[5].n || f[5].n > AW_MAX_PATH) continue;
            line_no++;
            AmSlice is = am_trim(f[0]);
            wchar_t *idx = aw_text_wide((const uint8_t *)is.p, is.n, 8u);
            wchar_t num[24];
            if (!idx || !idx[0]) { _snwprintf(num, 24, L"%llu", (unsigned long long)line_no); num[23] = 0; }
            wchar_t *pw = aw_path_wide((const uint8_t *)f[5].p, f[5].n);
            AwImg im = { 0 };
            if (pw) (void)aw_load_image(fac, pw, (const uint8_t *)f[5].p, f[5].n, 0u, &im);
            am_draw_sheet_cell(fac, &g, (idx && idx[0]) ? idx : num, cell, im.px ? &im : NULL);
            aw_img_free(&im); free(pw); free(idx);
        }
        if (hg_gfx_end(&g)) {
            GdiFlush();
            AwImg out = { sf.bits, sw, sh };
            if (aw_write_png(fac, &out, true, out_w, out_png, op_len, &g_am_tmp_seq)) ok = 1u;
        }
    }
    hg_surf_free(&sf); hg_gfx_free(&g);
    free(tw); AW_REL(fac);
    if (uninit) CoUninitialize();
    free(out_w);
    return ok;
}

#include "annot_media_batch_win.h"
