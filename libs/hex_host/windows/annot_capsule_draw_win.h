// Included exclusively by annot_capsule_win.h.
// Direct2D/DirectWrite drawing for the Windows 11 Annotate island (all 6 modes, dark + light).
// Mirrors mac/annot_capsule_draw.h and the paint half of mac/annot_capsule_view.h.
#ifndef HEX_ANNOT_CAPSULE_DRAW_WIN_H
#define HEX_ANNOT_CAPSULE_DRAW_WIN_H

// ---- Drawing primitives ----
static inline void ac_draw_glow_disc(HgGfx *g, float cx, float cy, float rad, uint32_t hex, float a) {
    if (a <= 0.003f || rad <= 0.5f) return;
    HgStop st[3] = { { 0.0f, hg_rgba(hex, a) }, { 0.45f, hg_rgba(hex, a * 0.38f) }, { 1.0f, hg_rgba(hex, 0.0f) } };
    HgCom *sc = NULL, *br = NULL;
    if (SUCCEEDED(HG_CALL(g->rt, 9, HRESULT, (HgCom *, const HgStop *, UINT32, UINT32, UINT32, HgCom **))(g->rt, st, 3u, 0u, 0u, &sc)) && sc) {
        AcRGradProps rp = { { cx, cy }, { 0, 0 }, rad, rad };
        if (SUCCEEDED(HG_CALL(g->rt, 11, HRESULT, (HgCom *, const AcRGradProps *, const void *, HgCom *, HgCom **))(g->rt, &rp, NULL, sc, &br)) && br) {
            HgEllipse el = { { cx, cy }, rad, rad };
            HG_CALL(g->rt, 21, void, (HgCom *, const HgEllipse *, HgCom *))(g->rt, &el, br);
            hg_rel(&br);
        }
        hg_rel(&sc);
    }
}
static inline void ac_draw_check(HgGfx *g, float cx, float cy, float pt, float t, HgColor c) {
    t = hg_clampf(t, 0.0f, 1.0f);
    if (t <= 0.01f || c.a <= 0.003f) return;
    HgPt p0 = { cx - 0.38f * pt, cy + 0.02f * pt };
    HgPt p1 = { cx - 0.09f * pt, cy + 0.30f * pt };
    HgPt p2 = { cx + 0.40f * pt, cy - 0.28f * pt };
    float lw = fmaxf(1.45f, pt * 0.165f);
    if (t <= 0.38f) {
        float u = t / 0.38f;
        hg_draw_line(g, p0, (HgPt){ p0.x + (p1.x - p0.x) * u, p0.y + (p1.y - p0.y) * u }, lw, c, true);
    } else {
        float u = (t - 0.38f) / 0.62f;
        HgPt pts[3] = { p0, p1, { p1.x + (p2.x - p1.x) * u, p1.y + (p2.y - p1.y) * u } };
        hg_draw_path(g, pts, 3, false, lw, c);
    }
}
static inline void ac_draw_arc(HgGfx *g, float cx, float cy, double turns, bool dark, float alpha) {
    HgEllipse el = { { cx, cy }, AC_ARC_R, AC_ARC_R };
    HG_CALL(g->rt, 20, void, (HgCom *, const HgEllipse *, HgCom *, float, HgCom *))(
        g->rt, &el, hg_col(g, ac_ink(dark, 0.14f * alpha)), AC_ARC_W, NULL);
    float base = (float)((turns - floor(turns)) * 2.0 * HG_PI), span = (float)(0.78 * 2.0 * HG_PI);
    const int segs = 24;
    for (int i = 0; i < segs; i++) {
        float u0 = (float)i / segs, u1 = (float)(i + 1) / segs, a0 = base + u0 * span, a1 = base + u1 * span;
        float op = u1 * u1 * alpha;
        if (op <= 0.01f) continue;
        hg_draw_line(g, (HgPt){ cx + cosf(a0) * AC_ARC_R, cy + sinf(a0) * AC_ARC_R },
                     (HgPt){ cx + cosf(a1) * AC_ARC_R, cy + sinf(a1) * AC_ARC_R },
                     AC_ARC_W, ac_ink(dark, op), i + 1 == segs);
    }
}
static inline void ac_draw_warn(HgGfx *g, float cx, float cy, bool dark, float alpha) {
    HgColor tri = hg_rgba(dark ? HG_AMBER : 0xE59A00u, alpha);
    HgPt p[3] = { { cx, cy - 6.8f }, { cx + 7.2f, cy + 5.8f }, { cx - 7.2f, cy + 5.8f } };
    hg_draw_path(g, p, 3, true, 0, tri);
    HgPt po[4] = { p[0], p[1], p[2], p[0] };
    hg_draw_path(g, po, 4, false, 2.0f, tri);
    HgColor bang = hg_rgba(0x161618u, 0.92f * alpha);
    hg_draw_line(g, (HgPt){ cx, cy - 2.6f }, (HgPt){ cx, cy + 1.4f }, 1.6f, bang, true);
    hg_fill_ellipse(g, cx, cy + 4.1f, 0.95f, 0.95f, bang);
}
static inline void ac_draw_undo_ring(HgGfx *g, float cx, float cy, double left, bool dark, float alpha) {
    const float r = 8.0f;
    HgEllipse el = { { cx, cy }, r, r };
    HG_CALL(g->rt, 20, void, (HgCom *, const HgEllipse *, HgCom *, float, HgCom *))(
        g->rt, &el, hg_col(g, ac_ink(dark, 0.18f * alpha)), 1.5f, NULL);
    float on = (float)hg_unit(left);
    if (on > 0.004f) {
        HgPt pts[41]; int n = (int)ceilf(on * 40.0f); if (n < 2) n = 2;
        for (int i = 0; i <= n; i++) {
            float a = -(float)(HG_PI * 0.5) + (float)(2.0 * HG_PI) * ((1.0f - on) + on * ((float)i / n));
            pts[i] = (HgPt){ cx + cosf(a) * r, cy + sinf(a) * r };
        }
        hg_draw_path(g, pts, n + 1, false, 1.5f, ac_ink(dark, 0.92f * alpha));
    }
    hg_draw_icon(g, 0xE7A7, hg_rc(cx - 6.0f, cy - 6.0f, 12.0f, 12.0f), 8.0f, ac_ink(dark, 0.92f * alpha));
}
static inline void ac_draw_text_tail(HgGfx *g, const wchar_t *s, HgRect r, HgColor c) {
    float mw = hg_rw(r);
    if (!s || !s[0] || mw < 4.0f || c.a <= 0.003f) return;
    if (ac_text_w(g, s, 13.0f, 400u, 0) <= mw + 0.5f) {
        hg_draw_text(g, s, r, 13.0f, 400u, c, 0, 2, 0, 0);
        return;
    }
    HgStop st[2] = { { 0.0f, { 1, 1, 1, 1 } }, { 1.0f, { 1, 1, 1, 0 } } };
    HgCom *sc = NULL, *br = NULL;
    if (SUCCEEDED(HG_CALL(g->rt, 9, HRESULT, (HgCom *, const HgStop *, UINT32, UINT32, UINT32, HgCom **))(g->rt, st, 2u, 0u, 0u, &sc)) && sc) {
        HgLGradProps lp = { { r.l + fmaxf(0.0f, mw - 30.0f), r.t }, { r.r, r.t } };
        (void)HG_CALL(g->rt, 10, HRESULT, (HgCom *, const HgLGradProps *, const void *, HgCom *, HgCom **))(g->rt, &lp, NULL, sc, &br);
        hg_rel(&sc);
    }
    if (br) {
        HgLayerParams lp = { r, NULL, 0u, k_hg_ident, 1.0f, br, 0u };
        HG_CALL(g->rt, 40, void, (HgCom *, const HgLayerParams *, HgCom *))(g->rt, &lp, NULL);
        hg_draw_text(g, s, hg_rc(r.l, r.t, mw + 64.0f, hg_rh(r)), 13.0f, 400u, c, 0, 2, 0, 0);
        hg_pop_layer(g);
        hg_rel(&br);
    } else {
        hg_draw_text(g, s, r, 13.0f, 400u, c, 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    }
}
static inline HgCom *ac_nested_geom(HgGfx *g, HgRect r, float tl, float tr, float br, float bl) {
    HgCom *pg = NULL, *sk = NULL;
    if (FAILED(HG_CALL(g->d2d, 10, HRESULT, (HgCom *, HgCom **))(g->d2d, &pg))) return NULL;
    if (SUCCEEDED(HG_CALL(pg, 17, HRESULT, (HgCom *, HgCom **))(pg, &sk))) {
        AoArcSeg a_tr = { { r.r, r.t + tr }, tr, tr, 0, 1u, 0u };
        AoArcSeg a_br = { { r.r - br, r.b }, br, br, 0, 1u, 0u };
        AoArcSeg a_bl = { { r.l, r.b - bl }, bl, bl, 0, 1u, 0u };
        AoArcSeg a_tl = { { r.l + tl, r.t }, tl, tl, 0, 1u, 0u };
        HG_CALL(sk, 5, void, (HgCom *, HgPt, UINT32))(sk, (HgPt){ r.l + tl, r.t }, 0u);
        HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, (HgPt){ r.r - tr, r.t });
        HG_CALL(sk, 14, void, (HgCom *, const AoArcSeg *))(sk, &a_tr);
        HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, (HgPt){ r.r, r.b - br });
        HG_CALL(sk, 14, void, (HgCom *, const AoArcSeg *))(sk, &a_br);
        HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, (HgPt){ r.l + bl, r.b });
        HG_CALL(sk, 14, void, (HgCom *, const AoArcSeg *))(sk, &a_bl);
        HG_CALL(sk, 10, void, (HgCom *, HgPt))(sk, (HgPt){ r.l, r.t + tl });
        HG_CALL(sk, 14, void, (HgCom *, const AoArcSeg *))(sk, &a_tl);
        HG_CALL(sk, 8, void, (HgCom *, UINT32))(sk, 1u);
        (void)HG_CALL(sk, 9, HRESULT, (HgCom *))(sk);
        hg_rel(&sk);
    }
    return pg;
}
static inline void ac_draw_thumb(const AcView *cv, HgGfx *g, HgRect r, float hov, float hair, float alpha) {
    float foot = AC_THUMB_R + (AC_CHIP_R - AC_THUMB_R) * (float)hg_unit(1.0 - (cv->stage.h.x - AC_H) / 60.0);
    HgCom *gm = ac_nested_geom(g, r, AC_CHIP_R, AC_THUMB_R, AC_THUMB_R, foot);
    if (!gm) return;
    HgLayerParams lp = { r, gm, 0u, k_hg_ident, alpha, NULL, 0u };
    HG_CALL(g->rt, 40, void, (HgCom *, const HgLayerParams *, HgCom *))(g->rt, &lp, NULL);
    hg_fill_rect(g, r, ac_ink(cv->dark, HG_HAIR));
    if (cv->thumb.px && cv->thumb.w && cv->thumb.h) {
        hg_draw_pbgra(g, cv->thumb.px, cv->thumb.w, cv->thumb.h, r, 0.0f, true, (float)hg_unit(cv->thumb_in.x));
        if (hov > 0.002f) hg_fill_rect(g, r, hg_rgba(0xFFFFFFu, 0.12f * hov));
    }
    hg_pop_layer(g);
    hg_rel(&gm);
    HgCom *bm = ac_nested_geom(g, hg_inset(r, hair * 0.5f, hair * 0.5f),
                               AC_CHIP_R - hair * 0.5f, AC_THUMB_R - hair * 0.5f, AC_THUMB_R - hair * 0.5f, foot - hair * 0.5f);
    if (bm) {
        HG_CALL(g->rt, 22, void, (HgCom *, HgCom *, HgCom *, float, HgCom *))(
            g->rt, bm, hg_col(g, ac_ink(cv->dark, (0.22f + 0.28f * hov) * alpha)), hair, NULL);
        hg_rel(&bm);
    }
}
// A key in the glass. At rest it is as quiet as its neighbours. Shift sinks it into a quiet frosted well,
// pen mode leaves it latched partway down, and the laser adds a soft crimson wash inside the chip.
static inline void ac_draw_pen_btn(HgGfx *g, HgRect r, const AcPen *pen, float hov, float prs, bool dark, float alpha) {
    float on = (float)hg_unit(pen->on.x), deep = (float)hg_unit(pen->depth.x), hot = (float)hg_unit(pen->laser.x);
    float cx = (r.l + r.r) * 0.5f, cy = (r.t + r.b) * 0.5f;
    ac_draw_control(g, r, AC_CHIP_R, AC_CTL_QUIET, hov, prs, on, dark, alpha);
    if (on > 0.002f) {
        if (hg_push_rrect_layer(g, r, AC_CHIP_R, 1.0f)) {
            if (hot > 0.002f) {
                hg_fill_rrect(g, r, AC_CHIP_R, hg_rgba(HG_RED, 0.22f * on * hot * alpha));
                ac_draw_glow_disc(g, cx, cy, 16.0f, HG_RED, 0.16f * on * hot * alpha);
            }
            hg_fill_rrect_vgrad(g, hg_rc(r.l, r.t, hg_rw(r), 9.0f), 0.0f,
                                hg_gray(0, (0.08f + 0.16f * deep) * on * alpha), hg_gray(0, 0.0f));
            hg_pop_layer(g);
        }
        HgColor rim = ac_mix(dark ? 0xFFFFFFu : 0x101016u, (dark ? 0.20f : 0.16f) * on, HG_RED, 0.34f * on, hot);
        rim.a *= alpha;
        hg_stroke_rrect(g, hg_inset(r, 0.25f, 0.25f), hg_inner_r(AC_CHIP_R, 0.25f), 0.5f, rim);
    }
    HgColor ic = ac_ink(dark, (0.88f + 0.12f * fmaxf(on, hov)) * alpha);
    hg_draw_icon(g, 0xE70F, hg_rc(r.l, r.t + 0.5f * deep, hg_rw(r), hg_rh(r)), 13.5f, ic);
}
static inline void ac_draw_send(const AcView *cv, HgGfx *g, HgMat base, const AcElem *e, const AcElem *c,
                                HgRect r, float hair, float alpha) {
    bool dark = cv->dark;
    float cy = (r.t + r.b) * 0.5f, seam = r.r, open = 0.6f * (float)hg_unit(cv->picker.turn.x);
    HgRect all = hg_rc(r.l, r.t, hg_rw(r) + (float)c->w.x, hg_rh(r));
    float sk = cv->stage.reduced ? 1.0f : (1.0f - 0.03f * (float)fmax(e->press.x, c->press.x));
    float acx = (all.l + all.r) * 0.5f;
    HgMat sm = ac_mat_mul((HgMat){ sk, 0, 0, sk, acx * (1 - sk), cy * (1 - sk) }, base);
    hg_set_transform(g, &sm);
    float bh = (float)hg_unit(e->hover.x), bp = (float)hg_unit(e->press.x);
    float mh = fmaxf((float)hg_unit(c->hover.x), open), mp = (float)hg_unit(c->press.x);
    if (fabsf(bh - mh) < 0.002f && fabsf(bp - mp) < 0.002f) {
        ac_draw_control(g, all, AC_CHIP_R, AC_CTL_SOLID, bh, bp, 0, dark, alpha);
    } else {
        HgRect lc = hg_rc(r.l - 1, r.t - 1, seam - r.l + 1, hg_rh(r) + 2);
        HgRect rc = hg_rc(seam, r.t - 1, (float)c->w.x + 2, hg_rh(r) + 2);
        HG_CALL(g->rt, 45, void, (HgCom *, const HgRect *, UINT32))(g->rt, &lc, 1u); // ALIASED seam
        ac_draw_control(g, all, AC_CHIP_R, AC_CTL_SOLID, bh, bp, 0, dark, alpha);
        hg_pop_clip(g);
        HG_CALL(g->rt, 45, void, (HgCom *, const HgRect *, UINT32))(g->rt, &rc, 1u);
        ac_draw_control(g, all, AC_CHIP_R, AC_CTL_SOLID, mh, mp, 0, dark, alpha);
        hg_pop_clip(g);
    }
    hg_fill_rect(g, hg_rc(seam - hair * 0.5f, cy - 8.0f, hair, 16.0f),
                 dark ? hg_gray(0, 0.18f * alpha) : hg_rgba(0xFFFFFFu, 0.22f * alpha));
    float x = r.l + AC_CHIP_PX, lw = ac_text_w(g, L"Send to ", 13.0f, 400u, 0);
    HgColor lcol = dark ? hg_rgba(0x101014u, 0.62f * alpha) : hg_rgba(0xFFFFFFu, 0.72f * alpha);
    hg_draw_text(g, L"Send to ", hg_rc(x, r.t, lw + 2, hg_rh(r)), 13.0f, 400u, lcol, 0, 2, 0, 0);
    hg_draw_text(g, e->label, hg_rc(x + lw, r.t, fmaxf(1.0f, seam - 10.0f - x - lw), hg_rh(r)),
                 13.0f, 600u, ac_control_ink(AC_CTL_SOLID, bh, 0, false, dark, alpha), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    float chx = seam + (float)c->w.x * 0.5f - 1.0f, ang = (float)(HG_PI * cv->picker.turn.x);
    float ca = cosf(ang), sa = sinf(ang);
    HgPt cp[3] = { { chx + (-3.4f * ca - (-1.4f) * sa), cy + (-3.4f * sa + (-1.4f) * ca) },
                   { chx + (0.0f * ca - 2.0f * sa),     cy + (0.0f * sa + 2.0f * ca) },
                   { chx + (3.4f * ca - (-1.4f) * sa),  cy + (3.4f * sa + (-1.4f) * ca) } };
    HgColor cc = dark ? hg_rgba(0x101014u, (0.72f + 0.24f * mh) * alpha) : hg_rgba(0xFFFFFFu, (0.78f + 0.20f * mh) * alpha);
    hg_draw_path(g, cp, 3, false, 1.5f, cc);
    hg_set_transform(g, &base);
}
static inline void ac_draw_elem(const AcView *cv, HgGfx *g, const AcGroup *gr, const AcElem *e,
                                HgMat base, float hair, float alpha) {
    HgRect r = hg_rc((float)e->x.x, AC_INSET, (float)e->w.x, AC_BTN_H);
    if (e->el == AC_HIT_CHEVRON) return;
    if (e->el == AC_HIT_SEND) {
        const AcElem *chv = NULL;
        for (int j = 0; j < gr->n; j++) if (gr->elems[j].el == AC_HIT_CHEVRON) { chv = &gr->elems[j]; break; }
        if (!chv) for (int gi = 0; gi < cv->group_n && !chv; gi++) if (!cv->groups[gi].leaving)
            for (int j = 0; j < cv->groups[gi].n; j++) if (cv->groups[gi].elems[j].el == AC_HIT_CHEVRON) { chv = &cv->groups[gi].elems[j]; break; }
        if (chv) ac_draw_send(cv, g, base, e, chv, r, hair, alpha);
        return;
    }
    bool dark = cv->dark, still = cv->stage.reduced;
    float cx = (r.l + r.r) * 0.5f, cy = (r.t + r.b) * 0.5f;
    float sk = still ? 1.0f : (float)(e->el == AC_HIT_PEN ? ac_pen_scale(&cv->pen) - 0.05 * e->press.x : 1.0 - 0.06 * e->press.x);
    if (fabsf(sk - 1.0f) > 1e-4f) {
        HgMat sm = ac_mat_mul((HgMat){ sk, 0, 0, sk, cx * (1 - sk), cy * (1 - sk) }, base);
        hg_set_transform(g, &sm);
    }
    float hov = (float)hg_unit(e->hover.x), prs = (float)hg_unit(e->press.x), sw = (float)e->swap.x;
    switch (e->el) {
    case AC_EL_ORB: {
        double lv = hg_unit(cv->meter.voice.level);
        double beat = (still || !cv->rec_live) ? 1.0 : 0.5 + 0.5 * cos(cv->clock * 2.0 * HG_PI / 1.9);
        hg_fill_ellipse(g, cx, cy, (float)(7.0 + 4.0 * lv), (float)(7.0 + 4.0 * lv), hg_rgba(HG_RED, (float)(0.16 + 0.18 * lv) * alpha));
        hg_fill_ellipse(g, cx, cy, 4.5f, 4.5f, hg_rgba(HG_RED, (float)(0.70 + 0.30 * fmax(beat, lv)) * alpha));
        break;
    }
    case AC_EL_CLOCK:
        hg_draw_text(g, e->label, hg_rc(r.l, r.t, (float)e->w.to + 2, AC_BTN_H), 13.0f, 500u, ac_ink(dark, HG_INK * alpha), 0, 2, HG_TF_TABULAR, 0);
        break;
    case AC_EL_METER:
        for (int i = 0; i < AC_BARS; i++) {
            double v = ac_meter_bar(&cv->meter, i, AC_BARS, cv->clock, still);
            float bh = AC_BAR_W + (AC_BAR_H - AC_BAR_W) * (float)v;
            hg_fill_rrect(g, hg_rc(r.l + AC_BAR_STEP * i, cy - bh * 0.5f, AC_BAR_W, bh), AC_BAR_W * 0.5f,
                          ac_ink(dark, (float)(0.40 + 0.56 * hg_unit(v * 3.2 - 0.25)) * alpha));
        }
        break;
    case AC_EL_BADGE:
        if (e->glyph == AC_G_DONE) {
            float k = still ? 1.0f : (0.62f + 0.38f * sw);
            hg_fill_ellipse(g, cx, cy, 9.5f * k, 9.5f * k, hg_rgba(dark ? HG_GREEN : 0x24B24Bu, alpha));
            ac_draw_check(g, cx, cy, 10.0f, (sw - 0.30f) / 0.70f, hg_rgba(0xFFFFFFu, alpha));
        } else if (e->glyph == AC_G_WARN) ac_draw_warn(g, cx, cy - 0.5f, dark, alpha);
        else ac_draw_arc(g, cx, cy, cv->clock / AC_ARC_TURN, dark, alpha);
        break;
    case AC_EL_TITLE:
        if (gr->mode == AC_SAVED) ac_draw_text_tail(g, e->label, r, ac_ink(dark, 0.84f * alpha));
        else {
            size_t ll = ac_lead_len(e->label);
            wchar_t lead[16] = { 0 }; if (ll) { memcpy(lead, e->label, ll * sizeof(wchar_t)); lead[ll] = 0; }
            float lw = ll ? ac_text_w(g, lead, 13.0f, 400u, 0) : 0.0f;
            if (ll) hg_draw_text(g, lead, hg_rc(r.l, r.t, lw + 1, AC_BTN_H), 13.0f, 400u, ac_ink(dark, (HG_INK_2 + 0.04f) * alpha), 0, 2, 0, 0);
            hg_draw_text(g, e->label + ll, hg_rc(r.l + lw, r.t, fmaxf(1.0f, (float)e->w.to - lw + 1), AC_BTN_H),
                         13.0f, 500u, ac_ink(dark, HG_INK * alpha), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        }
        break;
    case AC_EL_DETAIL:
        hg_draw_text(g, e->label, hg_rc(r.l, r.t, (float)e->w.to + 1, AC_BTN_H), 11.5f, 400u, ac_ink(dark, HG_INK_2 * alpha), 0, 2, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        break;
    case AC_HIT_PEN: ac_draw_pen_btn(g, r, &cv->pen, hov, prs, dark, alpha); break;
    case AC_HIT_STOP:
        ac_draw_control(g, r, AC_CHIP_R, AC_CTL_STOP, hov, prs, 0, dark, alpha);
        hg_fill_rrect(g, hg_rc(cx - 5.0f, cy - 5.0f, 10.0f, 10.0f), 2.2f, hg_rgba(0xFFFFFFu, alpha));
        break;
    case AC_HIT_X: case AC_HIT_DISMISS:
        ac_draw_control(g, r, AC_CHIP_R, AC_CTL_QUIET, hov, prs, 0, dark, alpha);
        hg_draw_icon(g, 0xE711, r, 10.5f, ac_control_ink(AC_CTL_QUIET, hov, 0, true, dark, alpha));
        break;
    case AC_HIT_DISCARD: case AC_HIT_KEEP: {
        int kd = e->el == AC_HIT_DISCARD ? AC_CTL_STOP : AC_CTL_SOFT;
        ac_draw_control(g, r, AC_CHIP_R, kd, hov, prs, 0, dark, alpha);
        hg_draw_text(g, e->label, r, 13.0f, 500u, ac_control_ink(kd, hov, 0, false, dark, alpha), 2, 2, 0, 0);
        break;
    }
    case AC_HIT_THUMB: ac_draw_thumb(cv, g, r, hov, hair, alpha); break;
    case AC_HIT_COPY: {
        bool named = e->label[0] != 0, done = e->glyph == AC_G_CHECK;
        float tick = done ? sw : (e->old_glyph == AC_G_CHECK ? 1.0f - (float)hg_unit(sw) : 0.0f);
        float ix = named ? r.l + 20.0f : cx;
        int kd = named ? AC_CTL_SOLID : AC_CTL_QUIET;
        HgColor ink = ac_control_ink(kd, hov, 0, false, dark, alpha);
        ac_draw_control(g, r, AC_CHIP_R, kd, hov, prs, 0, dark, alpha);
        float ca = (float)hg_unit(1.0 - 2.2 * tick);
        if (ca > 0.01f) hg_draw_icon(g, 0xE8C8, hg_rc(ix - 8, cy - 8, 16, 16), 12.0f, (HgColor){ ink.r, ink.g, ink.b, ink.a * ca });
        float ta = done ? 1.0f : (float)hg_unit(tick * 1.6);
        if (ta > 0.01f) {
            HgColor tc = named ? (HgColor){ ink.r, ink.g, ink.b, ink.a * ta } : hg_rgba(dark ? HG_GREEN : 0x1E9E44u, alpha * ta);
            ac_draw_check(g, ix, cy, 11.5f, done ? (sw - 0.2f) / 0.8f : 1.0f, tc);
        }
        if (named) hg_draw_text(g, e->label, hg_rc(r.l + 32.0f, r.t, hg_rw(r) - 32.0f, AC_BTN_H), 13.0f, 500u, ink, 0, 2, 0, 0);
        break;
    }
    case AC_HIT_ALWAYS_POST: {
        float on = e->glyph == AC_G_CHECK ? (float)hg_unit(sw) : (e->old_glyph ? 1.0f - (float)hg_unit(sw) : 0.0f);
        float lit = fmaxf(cv->always_open ? 0.72f : 0.0f, 0.72f * (float)hg_unit(cv->always_pop.open.x));
        ac_draw_control(g, r, AC_CHIP_R, AC_CTL_SOFT, hov, prs, lit * (1.0f - 0.35f * on), dark, alpha);
        uint32_t grc = dark ? (lit > 0.01f ? 0x5CE07Eu : HG_GREEN) : 0x1E9E44u;
        if (lit > 0.01f) {
            HgColor rm = ac_mix(dark ? 0xFFFFFFu : 0x101016u, 0.20f * lit, grc, 0.42f * lit, on);
            rm.a *= alpha;
            hg_stroke_rrect(g, hg_inset(r, 0.25f, 0.25f), hg_inner_r(AC_CHIP_R, 0.25f), 0.5f, rm);
        }
        HgColor ink = dark ? ac_mix(0xFFFFFFu, 0.90f + 0.08f * lit, grc, 1.0f, on) : ac_mix(0x101016u, 0.88f + 0.08f * lit, grc, 1.0f, on);
        ink.a *= alpha;
        float base_w = ac_text_w(g, L"Always", 13.0f, 500u, 0);
        if (on <= 0.001f || on >= 0.999f) {
            hg_draw_text(g, e->label, hg_rc(r.l + AC_CHIP_PX, r.t, 96.0f, AC_BTN_H), 13.0f, 500u, ink, 0, 2, 0, 0);
        } else {
            hg_draw_text(g, L"Always", hg_rc(r.l + AC_CHIP_PX, r.t, 96.0f, AC_BTN_H), 13.0f, 500u, ink, 0, 2, 0, 0);
            float ea = (float)hg_unit(1.0 - 1.8 * (double)on);
            if (ea > 0.01f) {
                HgColor ec = { ink.r, ink.g, ink.b, ink.a * ea };
                hg_draw_text(g, L"\u2026", hg_rc(r.l + AC_CHIP_PX + base_w, r.t, 24.0f, AC_BTN_H), 13.0f, 500u, ec, 0, 2, 0, 0);
            }
        }
        ac_draw_check(g, r.l + AC_CHIP_PX + base_w + 9.5f, cy, 10.0f, (on - 0.2f) / 0.8f, ink);
        break;
    }
    case AC_HIT_UNDO:
        ac_draw_control(g, r, AC_CHIP_R, AC_CTL_SOFT, hov, prs, 0, dark, alpha);
        ac_draw_undo_ring(g, r.l + 16.0f, cy, e->value, dark, alpha);
        hg_draw_text(g, e->label, hg_rc(r.l + 31.0f, r.t, 90.0f, AC_BTN_H), 13.0f, 500u,
                     ac_control_ink(AC_CTL_SOFT, hov, 0, false, dark, alpha), 0, 2, 0, 0);
        break;
    default: break;
    }
    if (fabsf(sk - 1.0f) > 1e-4f) hg_set_transform(g, &base);
}

static inline void ac_draw_always_row(HgGfx *g, HgRect r, float ox, int glyph, const wchar_t *label,
                                      const wchar_t *detail, bool on, bool hov, bool prs, bool dark, float a) {
    ac_draw_control(g, r, AC_ALWAYS_ROW_R, AC_CTL_QUIET, (hov && !on) ? 1.0f : 0.0f, prs ? 1.0f : 0.0f, on ? 0.82f : 0.0f, dark, a);
    if (on) hg_stroke_rrect(g, hg_inset(r, 0.25f, 0.25f), hg_inner_r(AC_ALWAYS_ROW_R, 0.25f), 0.5f, ac_ink(dark, 0.09f * a));
    float mid = (r.t + r.b) * 0.5f, ix = ox + AC_SPINE + AC_ALWAYS_ICON_SZ * 0.5f;
    ac_draw_kind_glyph(g, glyph, ix, mid, 15.0f, ac_ink(dark, (on ? 0.94f : 0.64f) * a));
    float tx = ox + AC_SPINE + AC_ALWAYS_ICON_SZ + 10.0f;
    float right = r.r - (on ? 32.0f : 13.0f), mw = fmaxf(24.0f, right - tx);
    if (detail && detail[0]) {
        hg_draw_text(g, ac_ws(label), hg_rc(tx, mid - 16.0f, mw, 17.0f), 13.0f, 500u,
                     ac_ink(dark, (on ? 1.0f : 0.90f) * a), HG_AL_LEFT, HG_VA_CENTER, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
        hg_draw_text(g, detail, hg_rc(tx, mid + 0.5f, mw, 15.0f), 11.5f, 400u,
                     ac_ink(dark, (on ? 0.68f : 0.54f) * a), HG_AL_LEFT, HG_VA_CENTER, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    } else {
        hg_draw_text(g, ac_ws(label), hg_rc(tx, r.t, mw, hg_rh(r)), 13.0f, 500u,
                     ac_ink(dark, (on ? 1.0f : 0.90f) * a), HG_AL_LEFT, HG_VA_CENTER, HG_TF_ELLIPSIS | HG_TF_CLIP, 0);
    }
    if (on) ac_draw_check(g, r.r - 18.0f, mid, 11.0f, 1.0f, ac_ink(dark, HG_INK * a));
}
static inline void ac_draw_always_popover(HgGfx *g, const AcAlwaysPop *ap, float ox, float oy, float w, float h,
                                          int hover, int pressed, bool dark, float hair, float alpha) {
    if (alpha <= 0.004f) return;
    float slip = h - ap->cached_h, foot = ap->foot_line_y + slip, span = fmaxf(20.0f, w - 2.0f * AC_SPINE);
    hg_fill_rect(g, hg_rc(ox, oy, w, hair), ac_ink(dark, HG_HAIR * alpha));
    float ha = (float)hg_unit(1.0 + (foot - ap->from_hdr_r.b) / 16.0) * alpha;
    if (ha > 0.004f) {
        hg_draw_text(g, L"When I annotate", hg_rc(ox + AC_SPINE, oy + ap->from_hdr_r.t + 3.0f, span, AC_ALWAYS_HDR_H - 3.0f),
                     11.0f, 600u, ac_ink(dark, 0.60f * ha), HG_AL_LEFT, HG_VA_CENTER, 0, 0);
    }
    for (int i = 0; i < ap->scope_n && i < AC_MAX_ALWAYS_SCOPES; i++) {
        HgRect sr = ap->scope_r[i];
        float a = (float)hg_unit(1.0 + (foot - sr.b) / 16.0) * alpha;
        if (a <= 0.004f) continue;
        int hid = AC_HIT_ALWAYS_SCOPE + i;
        HgRect r = hg_rc(ox + sr.l, oy + sr.t, hg_rw(sr), hg_rh(sr));
        ac_draw_always_row(g, r, ox, ac_scope_glyph_w(ap->scopes[i].kind, ap->scopes[i].label),
                           ap->scopes[i].label, ap->scopes[i].detail, i == ap->sel_scope, hover == hid, pressed == hid, dark, a);
    }
    if (ap->dest_n > 0) {
        float ta = (float)hg_unit(1.0 + (foot - ap->to_hdr_r.b) / 16.0) * alpha;
        if (ta > 0.004f) {
            hg_draw_text(g, L"Send to", hg_rc(ox + AC_SPINE, oy + ap->to_hdr_r.t + 3.0f, span, AC_ALWAYS_HDR_H - 3.0f),
                         11.0f, 600u, ac_ink(dark, 0.60f * ta), HG_AL_LEFT, HG_VA_CENTER, 0, 0);
        }
        for (int j = 0; j < ap->dest_n && j < AC_MAX_ALWAYS_DESTS; j++) {
            HgRect dr = ap->dest_r[j];
            float a = (float)hg_unit(1.0 + (foot - dr.b) / 16.0) * alpha;
            if (a <= 0.004f) continue;
            int hid = AC_HIT_ALWAYS_DEST + j;
            HgRect r = hg_rc(ox + dr.l, oy + dr.t, hg_rw(dr), hg_rh(dr));
            int kg = ap->dests[j].kind == AC_DK_PROJECT ? AC_KG_FOLDER : AC_KG_CHAT;
            ac_draw_always_row(g, r, ox, kg, ap->dests[j].label, ap->dests[j].detail,
                               j == ap->sel_dest, hover == hid, pressed == hid, dark, a);
        }
    }
    hg_fill_rect(g, hg_rc(ox, oy + roundf(foot), w, hair), ac_ink(dark, HG_HAIR * alpha));
    HgRect lr = hg_rc(ox + ap->left_btn_r.l, oy + ap->left_btn_r.t + slip, hg_rw(ap->left_btn_r), hg_rh(ap->left_btn_r));
    HgRect rr = hg_rc(ox + ap->save_btn_r.l, oy + ap->save_btn_r.t + slip, hg_rw(ap->save_btn_r), hg_rh(ap->save_btn_r));
    bool is_rm = ap->always_state == 2;
    float lh = hover == AC_HIT_ALWAYS_LEFT ? 1.0f : 0.0f, lp = pressed == AC_HIT_ALWAYS_LEFT ? 1.0f : 0.0f;
    if (is_rm && (lh > 0.0f || lp > 0.0f)) {
        hg_fill_rrect(g, lr, AC_ALWAYS_BTN_R, hg_rgba(HG_RED, (lp > 0.0f ? 0.24f : 0.14f) * alpha));
    } else {
        ac_draw_control(g, lr, AC_ALWAYS_BTN_R, AC_CTL_QUIET, lh, lp, 0.0f, dark, alpha);
    }
    HgColor l_ink = is_rm ? hg_rgba(dark ? AC_CORAL : 0xC9342Bu, (0.90f + 0.10f * fmaxf(lh, lp)) * alpha)
                          : ac_control_ink(AC_CTL_QUIET, lh, 0.0f, true, dark, alpha);
    hg_draw_text(g, ac_always_left_label(ap), lr, 13.0f, 500u, l_ink, HG_AL_CENTER, HG_VA_CENTER, 0, 0);
    float rh = hover == AC_HIT_ALWAYS_SAVE ? 1.0f : 0.0f, rp = pressed == AC_HIT_ALWAYS_SAVE ? 1.0f : 0.0f;
    ac_draw_control(g, rr, AC_ALWAYS_BTN_R, AC_CTL_SOLID, rh, rp, 0.0f, dark, alpha);
    hg_draw_text(g, ac_always_save_label(ap), rr, 13.0f, 500u,
                 ac_control_ink(AC_CTL_SOLID, rh, 0.0f, false, dark, alpha), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
}

// Production draw shared by live UpdateLayeredWindow and headless PNG tests.
static inline void ac_view_draw(const AcView *cv, HgGfx *g, float win_w, float win_h, float dpi, bool shadow) {
    float sa = (float)hg_unit(cv->stage.alpha.x);
    HgRect sr = ac_shell_rect(cv, win_w);
    if (sa <= 0.004f || hg_rw(sr) < 2.0f || hg_rh(sr) < 2.0f) return;
    float hair = dpi >= 144.0f ? (96.0f / dpi) : 1.0f;
    float rad = fminf(AC_R * (float)cv->stage.scale.x, hg_rh(sr) * 0.5f);
    bool outer = sa < 0.999f;
    if (outer) {
        HgLayerParams lp = { hg_rc(0, 0, win_w, win_h), NULL, 0u, k_hg_ident, sa, NULL, 0u };
        HG_CALL(g->rt, 40, void, (HgCom *, const HgLayerParams *, HgCom *))(g->rt, &lp, NULL);
    }
    float lift = (float)hg_ease((cv->stage.h.x - AC_H) / 140.0);
    hg_draw_glass_pill(g, sr, rad, cv->dark, shadow, lift);
    bool clipped = hg_push_rrect_layer(g, sr, rad, 1.0f);
    if (cv->sheet_is_always && cv->always_pop.open.x > 0.002) {
        bool settled = cv->always_pop.open.x == 1.0 && cv->always_pop.open.v == 0.0;
        double fit = settled ? 1.0 : hg_unit(fmin((cv->stage.h.x - AC_H) / fmax(1.0, cv->always_pop.cached_h), cv->stage.w.x / fmax(1.0, cv->sheet_w)));
        HgMat pm = ac_pose_of(cv, sr, (HgPt){ 0, AC_H }, cv->always_pop.open.x, fit);
        hg_set_transform(g, &pm);
        float pa = (float)(cv->stage.reduced ? hg_unit(cv->always_pop.open.x) : ac_look_alpha(cv->always_pop.open.x));
        ac_draw_always_popover(g, &cv->always_pop, -cv->sheet_w * 0.5f, AC_H, cv->sheet_w,
                               settled ? (float)(cv->stage.h.x - AC_H) : cv->always_pop.cached_h,
                               cv->hover, cv->pressed, cv->dark, hair, pa);
        hg_set_transform(g, &k_hg_ident);
    } else if (!cv->sheet_is_always && cv->picker.open.x > 0.002) {
        bool settled = cv->picker.open.x == 1.0 && cv->picker.open.v == 0.0;
        double fit = settled ? 1.0 : hg_unit(fmin((cv->stage.h.x - AC_H) / fmax(1.0, cv->picker.cached_h), cv->stage.w.x / fmax(1.0, cv->sheet_w)));
        HgMat pm = ac_pose_of(cv, sr, (HgPt){ 0, AC_H }, cv->picker.open.x, fit);
        hg_set_transform(g, &pm);
        float pa = (float)(cv->stage.reduced ? hg_unit(cv->picker.open.x) : ac_look_alpha(cv->picker.open.x));
        ac_draw_picker(g, &cv->picker, -cv->sheet_w * 0.5f, AC_H, cv->sheet_w,
                       settled ? (float)(cv->stage.h.x - AC_H) : cv->picker.cached_h,
                       cv->hover, cv->pressed, cv->clock, cv->dark, hair, pa);
        hg_set_transform(g, &k_hg_ident);
    }
    for (int i = 0; i < cv->group_n; i++) {
        const AcGroup *gr = &cv->groups[i];
        float ga = (float)(cv->stage.reduced ? hg_unit(gr->a.x) : ac_look_alpha(gr->a.x));
        if (ga <= 0.004f) continue;
        double fit = (gr->whole && gr->span.x > 1.0 && !ac_group_settled(gr)) ? hg_unit(cv->stage.w.x / gr->span.x) : 1.0;
        HgMat gm = ac_pose_of(cv, sr, gr->pivot, gr->a.x, fit);
        hg_set_transform(g, &gm);
        for (int j = 0; j < gr->n; j++) ac_draw_elem(cv, g, gr, &gr->elems[j], gm, hair, ga);
        hg_set_transform(g, &k_hg_ident);
    }
    if (clipped) hg_pop_layer(g);
    hg_draw_glass_rim(g, sr, rad, cv->dark, hair);
    if (outer) hg_pop_layer(g);
}
#endif
