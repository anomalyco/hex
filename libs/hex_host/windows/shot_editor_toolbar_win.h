// Windows 11 Screenshot Editor: icons, responsive floating glass toolbar layout,
// style/frame/more popovers, zoom pill, and full Direct2D scene painter.
// Header-only static inline C11; mirrors mac/shot_editor_{toolbar,popups}.h.
#ifndef HEX_SHOT_EDITOR_TOOLBAR_WIN_H
#define HEX_SHOT_EDITOR_TOOLBAR_WIN_H

#include "shot_editor_render_win.h"

typedef enum {
    SE_IC_SELECT = 0, SE_IC_ARROW, SE_IC_LINE, SE_IC_RECT, SE_IC_ELLIPSE,
    SE_IC_PEN, SE_IC_HIGHLIGHT, SE_IC_TEXT, SE_IC_REDACT, SE_IC_STEP, SE_IC_CROP,
    SE_IC_RECT_F, SE_IC_ROUND, SE_IC_ELLIPSE_F, SE_IC_MK_SECURE, SE_IC_MK_SMOOTH, SE_IC_MK_BLACK,
    SE_IC_UNDO, SE_IC_REDO, SE_IC_FRAME, SE_IC_SAVE, SE_IC_SAVE_AS, SE_IC_PIN,
    SE_IC_MORE, SE_IC_COPY, SE_IC_CHECK, SE_IC_CLOSE, SE_IC_CHEV_D, SE_IC_TRASH,
    SE_IC_FOLDER, SE_IC_RESET, SE_IC_PLUS, SE_IC_MINUS,
} SeIcon;

// Geometric tool icons are drawn as crisp vectors; system actions use Segoe Fluent Icons.
static inline void se_draw_icon(HgGfx *g, SeIcon ic, HgRect box, float sz, HgColor c) {
    float cx = (box.l + box.r) * 0.5f, cy = (box.t + box.b) * 0.5f, h = sz * 0.5f, lw = 1.45f;
    switch (ic) {
    case SE_IC_SELECT: {
        HgPt p[7] = {
            { cx - 4.0f, cy - 6.0f }, { cx - 4.0f, cy + 5.2f }, { cx - 1.2f, cy + 2.6f },
            { cx + 0.8f, cy + 6.2f }, { cx + 2.5f, cy + 5.3f }, { cx + 0.6f, cy + 1.8f },
            { cx + 4.3f, cy + 1.6f },
        };
        hg_draw_path(g, p, 7, true, 0.0f, c); return;
    }
    case SE_IC_ARROW: {
        HgPt a = { cx - 4.8f, cy + 4.8f }, b = { cx + 4.6f, cy - 4.6f };
        hg_draw_line(g, a, b, lw, c, true);
        HgPt w[3] = { { b.x - 5.2f, b.y }, b, { b.x, b.y + 5.2f } };
        hg_draw_path(g, w, 3, false, lw, c); return;
    }
    case SE_IC_LINE:
        hg_draw_line(g, (HgPt){ cx - 4.8f, cy + 4.8f }, (HgPt){ cx + 4.8f, cy - 4.8f }, lw, c, true); return;
    case SE_IC_RECT:
        hg_stroke_rrect(g, hg_rc(cx - 5.8f, cy - 4.5f, 11.6f, 9.0f), 1.2f, lw, c); return;
    case SE_IC_RECT_F:
        hg_fill_rrect(g, hg_rc(cx - 5.8f, cy - 4.5f, 11.6f, 9.0f), 1.4f, c); return;
    case SE_IC_ROUND:
        hg_stroke_rrect(g, hg_rc(cx - 5.8f, cy - 4.5f, 11.6f, 9.0f), 3.6f, lw, c); return;
    case SE_IC_ELLIPSE:
        se_stroke_ellipse(g, cx, cy, 5.8f, 4.5f, lw, c); return;
    case SE_IC_ELLIPSE_F:
        hg_fill_ellipse(g, cx, cy, 5.8f, 4.5f, c); return;
    case SE_IC_REDACT: {
        float s = 3.4f, x0 = cx - s * 1.5f, y0 = cy - s * 1.5f;
        for (int r = 0; r < 3; r++) for (int k = 0; k < 3; k++) {
            float a = ((r + k) & 1) ? 0.30f : 0.96f;
            hg_fill_rect(g, hg_rc(x0 + k * s, y0 + r * s, s - 0.3f, s - 0.3f), (HgColor){ c.r, c.g, c.b, c.a * a });
        }
        return;
    }
    case SE_IC_MK_SMOOTH:
        hg_fill_ellipse(g, cx, cy, 5.5f, 5.5f, (HgColor){ c.r, c.g, c.b, c.a * 0.28f });
        hg_fill_ellipse(g, cx, cy, 3.4f, 3.4f, (HgColor){ c.r, c.g, c.b, c.a * 0.58f });
        hg_fill_ellipse(g, cx, cy, 1.5f, 1.5f, c); return;
    case SE_IC_MK_BLACK:
        hg_fill_rrect(g, hg_rc(cx - 5.6f, cy - 4.2f, 11.2f, 8.4f), 1.6f, c); return;
    case SE_IC_STEP:
        se_stroke_ellipse(g, cx, cy, 6.0f, 6.0f, 1.35f, c);
        hg_draw_text(g, L"1", hg_rc(cx - 6.0f, cy - 6.5f, 12.0f, 12.5f), 8.6f, 700u, c, HG_AL_CENTER, HG_VA_CENTER, HG_TF_TABULAR, 0);
        return;
    case SE_IC_TEXT:
        hg_draw_text(g, L"T", hg_rc(cx - h, cy - h - 0.5f, sz, sz + 1.0f), sz * 0.98f, 600u, c, HG_AL_CENTER, HG_VA_CENTER, 0, 0);
        return;
    case SE_IC_HIGHLIGHT: {
        HgPt body[4] = { { cx - 2.8f, cy + 0.6f }, { cx + 2.8f, cy - 5.0f }, { cx + 5.6f, cy - 2.2f }, { cx, cy + 3.4f } };
        HgPt tip[4]  = { { cx - 3.2f, cy + 1.0f }, { cx - 0.4f, cy + 3.8f }, { cx - 3.0f, cy + 4.8f }, { cx - 4.6f, cy + 3.2f } };
        hg_draw_path(g, body, 4, true, 0.0f, (HgColor){ c.r, c.g, c.b, c.a * 0.90f });
        hg_draw_path(g, tip, 4, true, 0.0f, (HgColor){ c.r, c.g, c.b, c.a * 0.55f });
        hg_fill_rrect(g, hg_rc(cx - 5.6f, cy + 4.8f, 11.2f, 1.7f), 0.85f, (HgColor){ c.r, c.g, c.b, c.a * 0.42f });
        return;
    }
    case SE_IC_FRAME:
        hg_stroke_rrect(g, hg_rc(cx - 6.2f, cy - 5.0f, 12.4f, 10.0f), 2.2f, 1.25f, c);
        hg_fill_rrect(g, hg_rc(cx - 3.6f, cy - 2.6f, 7.2f, 5.2f), 1.2f, (HgColor){ c.r, c.g, c.b, c.a * 0.85f });
        return;
    default: break;
    }
    wchar_t gl = 0;
    switch (ic) {
    case SE_IC_PEN:       gl = 0xE70F; break;
    case SE_IC_CROP:      gl = 0xE7A8; break;
    case SE_IC_MK_SECURE: gl = 0xE72E; break;
    case SE_IC_UNDO:      gl = 0xE7A7; break;
    case SE_IC_REDO:      gl = 0xE7A6; break;
    case SE_IC_SAVE:      gl = 0xE74E; break;
    case SE_IC_SAVE_AS:   gl = 0xE792; break;
    case SE_IC_PIN:       gl = 0xE718; break;
    case SE_IC_MORE:      gl = 0xE712; break;
    case SE_IC_COPY:      gl = 0xE8C8; break;
    case SE_IC_CHECK:     gl = 0xE73E; break;
    case SE_IC_CLOSE:     gl = 0xE711; break;
    case SE_IC_CHEV_D:    gl = 0xE70D; break;
    case SE_IC_TRASH:     gl = 0xE74D; break;
    case SE_IC_FOLDER:    gl = 0xE8B7; break;
    case SE_IC_RESET:     gl = 0xE72C; break;
    case SE_IC_PLUS:      gl = 0xE710; break;
    case SE_IC_MINUS:     gl = 0xE738; break;
    default: return;
    }
    hg_draw_icon(g, gl, box, sz, c);
}

static inline const wchar_t *se_redact_name(SeRedactMode m) {
    static const wchar_t *const k[SE_REDACT_COUNT] = { L"Pixelate", L"Blur (secure)", L"Blur (smooth)", L"Black out" };
    return (m >= 0 && m < SE_REDACT_COUNT) ? k[m] : L"Pixelate";
}
static inline const wchar_t *se_text_style_name(SeTextStyle t) {
    static const wchar_t *const k[SE_TS_COUNT] = { L"Standard", L"Outlined", L"Label", L"Pill", L"Mono" };
    return (t >= 0 && t < SE_TS_COUNT) ? k[t] : L"Standard";
}
static inline const wchar_t *se_aspect_name(SeAspect a) {
    static const wchar_t *const k[SE_ASP_COUNT] = { L"Free", L"16:9", L"4:3", L"1:1", L"9:16" };
    return (a >= 0 && a < SE_ASP_COUNT) ? k[a] : L"Free";
}
static inline const wchar_t *se_frame_name(int p) {
    static const wchar_t *const k[4] = { L"Indigo", L"Ocean", L"Dusk", L"Mist" };
    return (p >= 0 && p < 4) ? k[p] : L"Indigo";
}
static inline SeIcon se_mask_icon(SeRedactMode m) {
    return m == SE_REDACT_PIXELATE ? SE_IC_REDACT : (m == SE_REDACT_SECURE ? SE_IC_MK_SECURE : (m == SE_REDACT_SMOOTH ? SE_IC_MK_SMOOTH : SE_IC_MK_BLACK));
}
static inline int se_pickers_for(SeTool t, SePickerKind out[3]) {
    switch (t) {
    case SE_TOOL_ARROW: case SE_TOOL_LINE: case SE_TOOL_PEN:
    case SE_TOOL_RECT: case SE_TOOL_ELLIPSE: case SE_TOOL_STEP:
        out[0] = SE_PK_COLOR; out[1] = SE_PK_WIDTH; return 2;
    case SE_TOOL_HIGHLIGHT: out[0] = SE_PK_COLOR; out[1] = SE_PK_OPACITY; return 2;
    case SE_TOOL_TEXT:      out[0] = SE_PK_COLOR; out[1] = SE_PK_FONT; out[2] = SE_PK_TEXT; return 3;
    case SE_TOOL_REDACT:    out[0] = SE_PK_MASK; return 1;
    case SE_TOOL_CROP:      out[0] = SE_PK_ASPECT; return 1;
    default: return 0;
    }
}
static inline float se_picker_w(SePickerKind pk) {
    switch (pk) {
    case SE_PK_COLOR:   return 42.0f;
    case SE_PK_WIDTH:   return 78.0f;
    case SE_PK_FONT:    return 64.0f;
    case SE_PK_TEXT:    return 52.0f;
    case SE_PK_MASK:    return 44.0f;
    case SE_PK_OPACITY: return 62.0f;
    case SE_PK_ASPECT:  return 60.0f;
    default: return 40.0f;
    }
}
static inline float se_options_inner_w(SeTool at, SeStyle as) {
    if (at == SE_TOOL_CROP) return se_picker_w(SE_PK_ASPECT) + SE_OPT_GAP + 54.0f + SE_OPT_GAP + 58.0f;
    SePickerKind pks[3]; int n = se_pickers_for(at, pks);
    if (!n) return 0.0f;
    float w = 0.0f;
    for (int i = 0; i < n; i++) w += se_picker_w(pks[i]) + (i ? SE_OPT_GAP : 0.0f);
    if (at == SE_TOOL_RECT) w += (SE_OPT_GAP + SE_BTN) * 2.0f;
    else if (at == SE_TOOL_ELLIPSE) w += SE_OPT_GAP + SE_BTN;
    else if (at == SE_TOOL_REDACT && as.redaction != SE_REDACT_BLACK) w += SE_OPT_GAP + 6.0f + SE_SLIDER_W + 36.0f;
    return w;
}
static inline int se_picker_count(SePickerKind pk) {
    switch (pk) {
    case SE_PK_COLOR: return 10; case SE_PK_WIDTH: return 9; case SE_PK_FONT: return 12;
    case SE_PK_TEXT: return SE_TS_COUNT; case SE_PK_MASK: return SE_REDACT_COUNT;
    case SE_PK_OPACITY: return 5; case SE_PK_ASPECT: return SE_ASP_COUNT; default: return 0;
    }
}
static inline SeStyle se_apply_choice(SePickerKind pk, SeTool at, SeStyle s, int idx) {
    if (pk == SE_PK_COLOR && idx >= 0 && idx < 10) s.color = (at == SE_TOOL_HIGHLIGHT) ? SE_HIGHLIGHTERS[idx] : SE_PALETTE[idx];
    else if (pk == SE_PK_WIDTH && idx >= 0 && idx < 9) s.size = SE_WIDTHS[idx];
    else if (pk == SE_PK_FONT && idx >= 0 && idx < 12) s.size = SE_FONT_SIZES[idx];
    else if (pk == SE_PK_TEXT && idx >= 0 && idx < SE_TS_COUNT) s.text = (SeTextStyle)idx;
    else if (pk == SE_PK_MASK && idx >= 0 && idx < SE_REDACT_COUNT) s.redaction = (SeRedactMode)idx;
    else if (pk == SE_PK_OPACITY && idx >= 0 && idx < 5) s.opacity = SE_OPACITIES[idx];
    return s;
}

static inline SeLayout se_compute_layout(const SeState *st, float sw, float sh) {
    SeLayout l; memset(&l, 0, sizeof(l));
    sw = fmaxf(sw, 1.0f); sh = fmaxf(sh, 1.0f);
    l.panel = hg_rc(0, 0, sw, sh);
    l.scale = st->shot_scale > 0.0f ? st->shot_scale : 1.0f;
    float iw = st->img.w ? (float)st->img.w : 1.0f, ih = st->img.h ? (float)st->img.h : 1.0f;
    bool use_crop = (st->tool != SE_TOOL_CROP && st->has_crop && hg_rw(st->crop) >= 1.0f && hg_rh(st->crop) >= 1.0f);
    l.viewport = use_crop ? st->crop : hg_rc(0, 0, iw, ih);
    float vw = hg_rw(l.viewport), vh = hg_rh(l.viewport);
    bool show_frame = st->frame_on && st->tool != SE_TOOL_CROP;
    se_frame_metrics(vw, vh, show_frame, &l.frame_pad, &l.frame_rad);

    float tools_w = (float)SE_TOOL_COUNT * SE_BTN + 2.0f * SE_PLATE_IN;
    float opt_in = se_options_inner_w(se_active_tool(st), se_active_style(st));
    float opt_w = opt_in > 0.0f ? opt_in + 2.0f * SE_PLATE_IN : 0.0f;
    float ox = SE_PAD + tools_w + SE_PLATE_GAP;
    float avail_r = (sw - SE_PAD) - ox - (opt_w > 0 ? opt_w + SE_PLATE_GAP : 0.0f);
    float copy_full = 86.0f, done_w = 60.0f, hist_w = 2.0f * SE_BTN + 2.0f * SE_PLATE_IN;
    // Progressive collapse so narrow windows never overlap toolbar plates.
    l.show_history = l.show_save_as = l.show_pin = l.show_done = true; l.compact_copy = false;
    float act_n = 5.0f; // Frame, Save, SaveAs, Pin, More
    #define SE_RW() ((l.compact_copy ? SE_TOOLS_H : copy_full) + (l.show_done ? SE_PLATE_GAP + done_w : 0.0f) + \
                     SE_PLATE_GAP + (act_n * SE_BTN + 2.0f * SE_PLATE_IN) + (l.show_history ? SE_PLATE_GAP + hist_w : 0.0f))
    if (SE_RW() > avail_r) { l.show_save_as = false; act_n -= 1.0f; }
    if (SE_RW() > avail_r) { l.show_done = false; }
    if (SE_RW() > avail_r) { l.show_pin = false; act_n -= 1.0f; }
    if (SE_RW() > avail_r) { l.show_history = false; }
    if (SE_RW() > avail_r) { l.compact_copy = true; }
    #undef SE_RW

    float right = sw - SE_PAD;
    float cw = l.compact_copy ? SE_TOOLS_H : copy_full;
    l.copy_r = hg_rc(right - cw, SE_PAD, cw, SE_TOOLS_H); right -= cw + SE_PLATE_GAP;
    if (l.show_done) { l.done_r = hg_rc(right - done_w, SE_PAD, done_w, SE_TOOLS_H); right -= done_w + SE_PLATE_GAP; }
    float aw = act_n * SE_BTN + 2.0f * SE_PLATE_IN;
    l.plate[SE_PLATE_ACTIONS] = hg_rc(right - aw, SE_PAD, aw, SE_TOOLS_H); right -= aw + SE_PLATE_GAP;
    if (l.show_history) { l.plate[SE_PLATE_HISTORY] = hg_rc(right - hist_w, SE_PAD, hist_w, SE_TOOLS_H); right -= hist_w + SE_PLATE_GAP; }
    l.plate[SE_PLATE_TOOLS] = hg_rc(SE_PAD, SE_PAD, tools_w, SE_TOOLS_H);
    if (opt_w > 0.0f && right - ox >= 48.0f)
        l.plate[SE_PLATE_OPTIONS] = hg_rc(ox, SE_PAD, fminf(opt_w, right - ox), SE_TOOLS_H);

    float cpad = (st->tool == SE_TOOL_CROP) ? SE_CROP_PAD : 0.0f;
    float top = SE_PAD + SE_TOOLS_H + SE_GAP + cpad, bot = 44.0f + cpad;
    l.stage = hg_rc(SE_PAD + cpad, top, fmaxf(sw - 2.0f * (SE_PAD + cpad), 1.0f), fmaxf(sh - top - bot, 1.0f));
    float tw = vw + 2.0f * (float)l.frame_pad, th = vh + 2.0f * (float)l.frame_pad;
    l.base_fit = fminf(hg_rw(l.stage) / tw, hg_rh(l.stage) / th);
    if (l.base_fit > 1.0f) l.base_fit = 1.0f; // avoid blurry upscaling on small screenshots by default
    float dpi_sc = st->dpi >= 48.0f ? (st->dpi / 96.0f) : 1.0f;
    l.fit = st->zoom_is_100 ? (1.0f / dpi_sc) : (l.base_fit * hg_clampf(st->zoom > 0 ? st->zoom : 1.0f, 0.25f, 6.0f));
    float dw = roundf(vw * l.fit), dh = roundf(vh * l.fit), dp = roundf((float)l.frame_pad * l.fit);
    float ix = roundf(l.stage.l + (hg_rw(l.stage) - dw) * 0.5f + st->pan.x);
    float iy = roundf(l.stage.t + (hg_rh(l.stage) - dh) * 0.5f + st->pan.y);
    l.image = hg_rc(ix, iy, dw, dh);
    l.frame_r = hg_rc(ix - dp, iy - dp, dw + 2.0f * dp, dh + 2.0f * dp);
    float zw = 186.0f, zh = 28.0f;
    l.zoom_r = hg_rc(sw - SE_PAD - zw, sh - SE_PAD - zh + 2.0f, zw, zh);
    return l;
}

// ---- Reusable toolbar control painters ----
static inline void se_draw_plate_bg(HgGfx *g, HgRect r, float rad, bool dark, float hair, bool strong_shadow) {
    if (r.r <= r.l || r.b <= r.t) return;
    hg_draw_glass_pill(g, r, rad, dark, true, strong_shadow ? 0.55f : 0.05f);
    hg_draw_glass_rim(g, r, rad, dark, hair);
}
static inline void se_draw_ctrl_bg(HgGfx *g, HgRect r, float rad, bool dark, bool hov, bool prs, bool on) {
    float a = on ? (dark ? 0.19f : 0.11f) : (prs ? (dark ? 0.15f : 0.10f) : (hov ? (dark ? 0.095f : 0.06f) : 0.0f));
    if (a > 0.0f) hg_fill_rrect(g, r, rad, se_ink(dark, a));
    if (on) hg_stroke_rrect(g, hg_inset(r, 0.5f, 0.5f), hg_inner_r(rad, 0.5f), 0.75f, se_ink(dark, dark ? 0.14f : 0.09f));
}
static inline void se_draw_btn(HgGfx *g, SeState *st, HgRect r, int tag, SeIcon ic, bool on, bool en, bool skip_on_bg, HgColor *tint) {
    se_hit_add(&st->hits, r, tag, en, true);
    bool hov = en && st->hov_tag == tag, prs = en && st->press_tag == tag;
    se_draw_ctrl_bg(g, r, hg_rh(r) * 0.5f, st->dark, hov, prs, on && !skip_on_bg);
    HgColor c = tint ? *tint : se_ink(st->dark, !en ? 0.30f : (on || hov ? HG_INK : 0.80f));
    se_draw_icon(g, ic, r, 13.0f, c);
}
static inline void se_draw_swatch(HgGfx *g, float cx, float cy, uint32_t hex, float side, bool sel, bool dark) {
    if (sel) se_stroke_ellipse(g, cx, cy, side * 0.5f + 2.8f, side * 0.5f + 2.8f, 1.6f, se_ink(dark, HG_INK));
    hg_fill_ellipse(g, cx, cy, side * 0.5f, side * 0.5f, hg_rgba(hex, 1.0f));
    se_stroke_ellipse(g, cx, cy, side * 0.5f - 0.3f, side * 0.5f - 0.3f, 0.8f, se_ink(dark, 0.24f));
}
static inline void se_draw_options(HgGfx *g, SeState *st, HgRect plate) {
    SeTool at = se_active_tool(st); SeStyle as = se_active_style(st);
    bool d = st->dark;
    float x = plate.l + SE_PLATE_IN, mid = (plate.t + plate.b) * 0.5f, y = mid - SE_BTN * 0.5f, right = plate.r - SE_PLATE_IN;
    hg_push_clip(g, hg_inset(plate, 2.0f, 1.0f));
    SePickerKind pks[3]; int n = se_pickers_for(at, pks);
    for (int i = 0; i < n; i++) {
        SePickerKind pk = pks[i]; float pw = se_picker_w(pk);
        if (x + pw > right + 1.0f) break;
        HgRect tr = hg_rc(x, y, pw, SE_BTN);
        st->triggers[pk] = tr;
        int tag = SE_HIT_PICKER_BASE + (int)pk;
        bool off = (at == SE_TOOL_RECT || at == SE_TOOL_ELLIPSE) && as.filled && pk == SE_PK_WIDTH;
        bool open = st->popup == SE_POPUP_PICKER && st->open_picker == pk;
        se_hit_add(&st->hits, tr, tag, !off, true);
        se_draw_ctrl_bg(g, tr, SE_BTN * 0.5f, d, !off && st->hov_tag == tag, !off && st->press_tag == tag, open);
        float ia = off ? 0.30f : HG_INK;
        HgColor ink = se_ink(d, ia);
        wchar_t buf[24] = L"";
        if (pk == SE_PK_COLOR) {
            se_draw_swatch(g, tr.l + 14.0f, mid, as.color, 16.0f, false, d);
        } else if (pk == SE_PK_WIDTH) {
            float bh = hg_clampf((float)as.size * 0.65f, 1.5f, 11.0f);
            hg_fill_rrect(g, hg_rc(tr.l + 9.0f, mid - bh * 0.5f, 16.0f, bh), bh * 0.5f, ink);
            _snwprintf(buf, 24, L"%u px", (unsigned)as.size);
            hg_draw_text(g, buf, hg_rc(tr.l + 29.0f, y, 32.0f, SE_BTN), 11.0f, 500u, ink, HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR, 0);
        } else if (pk == SE_PK_FONT) {
            _snwprintf(buf, 24, L"%u px", (unsigned)as.size);
            hg_draw_text(g, buf, hg_rc(tr.l + 10.0f, y, 38.0f, SE_BTN), 11.0f, 500u, ink, HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR, 0);
        } else if (pk == SE_PK_TEXT) {
            HgRect tile = hg_rc(tr.l + 7.0f, mid - 9.0f, 26.0f, 18.0f);
            if (se_text_backed(as.text)) {
                hg_fill_rrect(g, tile, as.text == SE_TS_PILL ? 9.0f : 4.0f, hg_rgba(as.color, 0.95f));
                hg_draw_text(g, L"Aa", tile, 10.5f, 700u, hg_rgba(se_contrast_ink(as.color), 1.0f), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
            } else {
                hg_fill_rrect(g, tile, 4.0f, se_ink(d, 0.08f));
                hg_draw_text(g, L"Aa", tile, 10.5f, 700u, ink, HG_AL_CENTER, HG_VA_CENTER, 0, 0);
            }
        } else if (pk == SE_PK_MASK) {
            se_draw_icon(g, se_mask_icon(as.redaction), hg_rc(tr.l + 6.0f, y, 22.0f, SE_BTN), 12.5f, ink);
        } else if (pk == SE_PK_OPACITY) {
            _snwprintf(buf, 24, L"%u%%", (unsigned)as.opacity);
            hg_draw_text(g, buf, hg_rc(tr.l + 10.0f, y, 36.0f, SE_BTN), 11.0f, 500u, ink, HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR, 0);
        } else if (pk == SE_PK_ASPECT) {
            hg_draw_text(g, se_aspect_name(st->crop_aspect), hg_rc(tr.l + 10.0f, y, 34.0f, SE_BTN), 11.0f, 600u, ink, HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR, 0);
        }
        se_draw_icon(g, SE_IC_CHEV_D, hg_rc(tr.r - 16.0f, y, 12.0f, SE_BTN), 7.5f, se_ink(d, off ? 0.20f : 0.55f));
        x = tr.r + SE_OPT_GAP;
    }
    if (at == SE_TOOL_RECT || at == SE_TOOL_ELLIPSE) {
        if (x + SE_BTN <= right + 1.0f) {
            se_draw_btn(g, st, hg_rc(x, y, SE_BTN, SE_BTN), SE_HIT_TOGGLE_FILL,
                        at == SE_TOOL_RECT ? SE_IC_RECT_F : SE_IC_ELLIPSE_F, as.filled, true, false, NULL);
            x += SE_BTN + SE_OPT_GAP;
        }
        if (at == SE_TOOL_RECT && x + SE_BTN <= right + 1.0f)
            se_draw_btn(g, st, hg_rc(x, y, SE_BTN, SE_BTN), SE_HIT_TOGGLE_ROUND, SE_IC_ROUND, as.rounded, true, false, NULL);
    } else if (at == SE_TOOL_REDACT && as.redaction != SE_REDACT_BLACK && right - x >= 84.0f) {
        float sw = fminf(SE_SLIDER_W, right - x - 38.0f);
        HgRect tk = hg_rc(x + 4.0f, y, sw, SE_BTN);
        st->slider_track = tk;
        se_hit_add(&st->hits, tk, SE_HIT_SLIDER, true, true);
        float frac = hg_clampf(((float)as.strength - 1.0f) / 99.0f, 0.0f, 1.0f);
        float kx = tk.l + SE_SLIDER_KNOB * 0.5f + frac * fmaxf(sw - SE_SLIDER_KNOB, 1.0f);
        hg_fill_rrect(g, hg_rc(tk.l + 4.0f, mid - 2.0f, sw - 8.0f, 4.0f), 2.0f, se_ink(d, 0.18f));
        hg_fill_rrect(g, hg_rc(tk.l + 4.0f, mid - 2.0f, fmaxf(kx - (tk.l + 4.0f), 2.0f), 4.0f), 2.0f, hg_rgba(HG_BLUE, 0.95f));
        hg_fill_ellipse(g, kx, mid + 0.6f, SE_SLIDER_KNOB * 0.5f + 0.8f, SE_SLIDER_KNOB * 0.5f + 0.8f, hg_gray(0, 0.30f));
        hg_fill_ellipse(g, kx, mid, SE_SLIDER_KNOB * 0.5f, SE_SLIDER_KNOB * 0.5f, hg_rgba(0xFFFFFFu, 1.0f));
        wchar_t vb[12]; _snwprintf(vb, 12, L"%u", (unsigned)as.strength);
        hg_draw_text(g, vb, hg_rc(tk.r + 4.0f, y, 28.0f, SE_BTN), 11.0f, 500u, se_ink(d, 0.85f), HG_AL_CENTER, HG_VA_CENTER, HG_TF_TABULAR, 0);
    } else if (at == SE_TOOL_CROP) {
        HgRect rr = hg_rc(x, y, 54.0f, SE_BTN), dr = hg_rc(x + 54.0f + SE_OPT_GAP, y, 58.0f, SE_BTN);
        if (rr.r <= right + 1.0f) {
            se_hit_add(&st->hits, rr, SE_HIT_CROP_RESET, st->has_crop, true);
            se_draw_ctrl_bg(g, rr, SE_BTN * 0.5f, d, st->has_crop && st->hov_tag == SE_HIT_CROP_RESET, false, false);
            hg_draw_text(g, L"Reset", rr, 11.5f, 500u, se_ink(d, st->has_crop ? 0.90f : 0.32f), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
        }
        if (dr.r <= right + 1.0f) {
            se_hit_add(&st->hits, dr, SE_HIT_CROP_DONE, true, true);
            hg_fill_rrect(g, dr, SE_BTN * 0.5f, d ? hg_rgba(0xF2F3F7u, st->hov_tag == SE_HIT_CROP_DONE ? 1.0f : 0.92f)
                                                  : hg_rgba(0x18191Fu, st->hov_tag == SE_HIT_CROP_DONE ? 1.0f : 0.92f));
            hg_draw_text(g, L"Apply", dr, 11.5f, 600u, d ? hg_rgba(0x141519u, 1) : hg_rgba(0xFFFFFFu, 1), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
        }
    }
    hg_pop_clip(g);
}

static inline HgRect se_pop_rect(float sw, float sh, float x, float w, float h) {
    float y = SE_PAD + SE_TOOLS_H + 6.0f;
    float lx = roundf(hg_clampf(x, 8.0f, fmaxf(sw - w - 8.0f, 8.0f)));
    float ty = roundf(hg_clampf(y, 8.0f, fmaxf(sh - h - 8.0f, 8.0f)));
    return hg_rc(lx, ty, w, h);
}
static inline void se_draw_popups(HgGfx *g, SeState *st, float sw, float sh, float hair) {
    st->scroll_r = (HgRect){ 0, 0, 0, 0 };
    if (st->popup == SE_POPUP_NONE) return;
    bool d = st->dark;
    if (st->popup == SE_POPUP_FRAME) {
        float w = 216.0f, h = 92.0f;
        HgRect pr = se_pop_rect(sw, sh, st->frame_btn_r.l - 12.0f, w, h);
        se_hit_add(&st->hits, pr, SE_HIT_POPUP_SHELL, true, false);
        se_draw_plate_bg(g, pr, 14.0f, d, hair, true);
        hg_draw_text(g, L"Backdrop frame", hg_rc(pr.l + 14.0f, pr.t + 10.0f, 120.0f, 18.0f), 11.5f, 600u, se_ink(d, 0.90f), HG_AL_LEFT, HG_VA_CENTER, 0, 0);
        HgRect off_r = hg_rc(pr.r - 54.0f, pr.t + 8.0f, 42.0f, 22.0f);
        se_hit_add(&st->hits, off_r, SE_HIT_FRAME_BASE, true, true);
        se_draw_ctrl_bg(g, off_r, 11.0f, d, st->hov_tag == SE_HIT_FRAME_BASE, false, !st->frame_on);
        hg_draw_text(g, L"Off", off_r, 11.0f, 500u, se_ink(d, !st->frame_on ? HG_INK : 0.72f), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
        for (int i = 0; i < 4; i++) {
            HgRect cr = hg_rc(pr.l + 12.0f + i * 49.0f, pr.t + 38.0f, 43.0f, 40.0f);
            int tag = SE_HIT_FRAME_BASE + 1 + i;
            se_hit_add(&st->hits, cr, tag, true, true);
            bool sel = st->frame_on && st->frame_preset == i;
            HgRect swr = hg_rc(cr.l + 2.0f, cr.t, 39.0f, 25.0f);
            se_fill_dgrad(g, swr, 6.0f, hg_rgba(SE_FRAME_GRADS[i][0], 1), hg_rgba(SE_FRAME_GRADS[i][1], 1));
            hg_stroke_rrect(g, hg_inset(swr, sel ? -1.5f : 0.5f, sel ? -1.5f : 0.5f), sel ? 7.5f : 5.5f,
                            sel ? 1.8f : 0.75f, sel ? hg_rgba(HG_BLUE, 1) : se_ink(d, 0.22f));
            hg_draw_text(g, se_frame_name(i), hg_rc(cr.l - 2, cr.t + 26.0f, 47.0f, 14.0f), 9.5f, sel ? 600u : 400u,
                         se_ink(d, sel ? HG_INK : 0.65f), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
        }
        return;
    }
    if (st->popup == SE_POPUP_PICKER) {
        SePickerKind pk = st->open_picker;
        SeTool at = se_active_tool(st); SeStyle as = se_active_style(st);
        if (pk == SE_PK_COLOR) {
            const uint32_t *arr = (at == SE_TOOL_HIGHLIGHT) ? SE_HIGHLIGHTERS : SE_PALETTE;
            float cell = 30.0f, pad = 10.0f, w = 5.0f * cell + 2.0f * pad, h = 2.0f * cell + 2.0f * pad + 18.0f;
            HgRect pr = se_pop_rect(sw, sh, st->triggers[pk].l - SE_PLATE_IN, w, h);
            se_hit_add(&st->hits, pr, SE_HIT_POPUP_SHELL, true, false);
            se_draw_plate_bg(g, pr, 14.0f, d, hair, true);
            for (int i = 0; i < 10; i++) {
                HgRect cr = hg_rc(pr.l + pad + (i % 5) * cell, pr.t + pad + (i / 5) * cell, cell, cell);
                int tag = SE_HIT_CHOICE_BASE + i;
                se_hit_add(&st->hits, cr, tag, true, true);
                se_draw_swatch(g, (cr.l + cr.r) * 0.5f, (cr.t + cr.b) * 0.5f, arr[i], st->hov_tag == tag ? 21.0f : 19.0f, arr[i] == as.color, d);
            }
            wchar_t hx[12]; _snwprintf(hx, 12, L"#%06X", (unsigned)as.color);
            hg_draw_text(g, hx, hg_rc(pr.l, pr.b - pad - 14.0f, w, 14.0f), 10.5f, 500u, se_ink(d, 0.62f), HG_AL_CENTER, HG_VA_CENTER, HG_TF_TABULAR, 0);
            return;
        }
        int cnt = se_picker_count(pk);
        float rh = 28.0f, pad = 6.0f, w = (pk == SE_PK_MASK || pk == SE_PK_TEXT) ? 168.0f : 136.0f;
        float ch = cnt * rh, vh = fminf(ch, fminf(rh * 9.5f, fmaxf(rh, sh - SE_TOOLS_H - 40.0f)));
        HgRect pr = se_pop_rect(sw, sh, st->triggers[pk].l - SE_PLATE_IN, w, vh + 2.0f * pad);
        HgRect clip = hg_inset(pr, pad, pad);
        se_hit_add(&st->hits, pr, SE_HIT_POPUP_SHELL, true, false);
        se_draw_plate_bg(g, pr, 14.0f, d, hair, true);
        if (ch > vh) st->scroll_r = clip;
        float scr = hg_clampf(st->popup_scroll, 0.0f, fmaxf(ch - vh, 0.0f));
        st->popup_scroll = scr;
        hg_push_clip(g, clip);
        for (int i = 0; i < cnt; i++) {
            HgRect r = hg_rc(clip.l, clip.t + i * rh - scr, hg_rw(clip), rh);
            if (r.b <= clip.t || r.t >= clip.b) continue;
            int tag = SE_HIT_CHOICE_BASE + i;
            se_hit_add(&st->hits, (HgRect){ r.l, fmaxf(r.t, clip.t), r.r, fminf(r.b, clip.b) }, tag, true, true);
            bool sel = false; wchar_t lbl[32] = L""; float tx = r.l + 10.0f, mid = (r.t + r.b) * 0.5f;
            if (pk == SE_PK_WIDTH) {
                sel = as.size == SE_WIDTHS[i]; _snwprintf(lbl, 32, L"%u px", (unsigned)SE_WIDTHS[i]);
                float bh = hg_clampf((float)SE_WIDTHS[i] * 0.6f, 1.2f, 12.0f);
                hg_fill_rrect(g, hg_rc(r.l + 10.0f, mid - bh * 0.5f, 22.0f, bh), bh * 0.5f, se_ink(d, 0.90f));
                tx = r.l + 40.0f;
            } else if (pk == SE_PK_FONT) {
                sel = as.size == SE_FONT_SIZES[i]; _snwprintf(lbl, 32, L"%u px", (unsigned)SE_FONT_SIZES[i]);
            } else if (pk == SE_PK_TEXT) {
                sel = as.text == (SeTextStyle)i; wcscpy_s(lbl, 32, se_text_style_name((SeTextStyle)i));
            } else if (pk == SE_PK_MASK) {
                sel = as.redaction == (SeRedactMode)i; wcscpy_s(lbl, 32, se_redact_name((SeRedactMode)i));
                se_draw_icon(g, se_mask_icon((SeRedactMode)i), hg_rc(r.l + 6.0f, r.t, 22.0f, rh), 12.0f, se_ink(d, 0.88f));
                tx = r.l + 32.0f;
            } else if (pk == SE_PK_OPACITY) {
                sel = as.opacity == SE_OPACITIES[i]; _snwprintf(lbl, 32, L"%u%%", (unsigned)SE_OPACITIES[i]);
            } else if (pk == SE_PK_ASPECT) {
                sel = st->crop_aspect == (SeAspect)i; wcscpy_s(lbl, 32, se_aspect_name((SeAspect)i));
            }
            se_draw_ctrl_bg(g, r, 8.0f, d, st->hov_tag == tag, false, sel);
            hg_draw_text(g, lbl, hg_rc(tx, r.t, r.r - tx - 22.0f, rh), 12.0f, sel ? 600u : 400u, se_ink(d, HG_INK), HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR, 0);
            if (sel) se_draw_icon(g, SE_IC_CHECK, hg_rc(r.r - 22.0f, r.t, 16.0f, rh), 10.5f, hg_rgba(HG_BLUE, 1.0f));
        }
        hg_pop_clip(g);
        return;
    }
    if (st->popup == SE_POPUP_MORE) {
        typedef struct { int tag; SeIcon ic; const wchar_t *lbl, *hint; bool en, sep; } Row;
        Row rows[] = {
            { SE_HIT_MORE_UNDO,    SE_IC_UNDO,    L"Undo",             L"Ctrl+Z",       st->undo_n > 0, false },
            { SE_HIT_MORE_REDO,    SE_IC_REDO,    L"Redo",             L"Ctrl+Y",       st->redo_n > 0, false },
            { 0, 0, NULL, NULL, false, true },
            { SE_HIT_MORE_SAVE,    SE_IC_SAVE,    L"Save",             L"Ctrl+S",       true, false },
            { SE_HIT_MORE_SAVE_AS, SE_IC_SAVE_AS, L"Save As...",       L"Ctrl+Shift+S", true, false },
            { SE_HIT_MORE_PIN,     SE_IC_PIN,     L"Pin to screen",    L"",             true, false },
            { SE_HIT_MORE_REVEAL,  SE_IC_FOLDER,  L"Show in Explorer", L"",             st->file_u8 != NULL, false },
            { SE_HIT_MORE_FRAME,   SE_IC_FRAME,   st->frame_on ? L"Remove frame" : L"Add backdrop frame", L"", true, false },
            { 0, 0, NULL, NULL, false, true },
            { SE_HIT_MORE_DELETE,  SE_IC_TRASH,   L"Delete selected",  L"Del",          st->sel >= 0 && st->sel < st->mark_n, false },
            { SE_HIT_MORE_CLEAR,   SE_IC_RESET,   L"Clear all",        L"",             st->mark_n > 0 || st->has_crop, false },
            { 0, 0, NULL, NULL, false, true },
            { SE_HIT_MORE_CLOSE,   SE_IC_CLOSE,   L"Cancel and close", L"Esc",          true, false },
        };
        int nr = (int)(sizeof(rows) / sizeof(rows[0]));
        float pad = 6.0f, rh = 29.0f, h = 2.0f * pad;
        for (int i = 0; i < nr; i++) h += rows[i].sep ? 9.0f : rh;
        HgRect pr = se_pop_rect(sw, sh, st->more_r.r + SE_PLATE_IN - SE_MORE_W, SE_MORE_W, h);
        se_hit_add(&st->hits, pr, SE_HIT_POPUP_SHELL, true, false);
        se_draw_plate_bg(g, pr, 14.0f, d, hair, true);
        float y = pr.t + pad;
        for (int i = 0; i < nr; i++) {
            if (rows[i].sep) {
                hg_fill_rect(g, hg_rc(pr.l + 12.0f, y + 4.0f, SE_MORE_W - 24.0f, hair), se_ink(d, 0.10f));
                y += 9.0f; continue;
            }
            HgRect r = hg_rc(pr.l + pad, y, SE_MORE_W - 2.0f * pad, rh);
            se_hit_add(&st->hits, r, rows[i].tag, rows[i].en, true);
            se_draw_ctrl_bg(g, r, 8.0f, d, rows[i].en && st->hov_tag == rows[i].tag, false, false);
            float a = rows[i].en ? 1.0f : 0.34f;
            se_draw_icon(g, rows[i].ic, hg_rc(r.l + 6.0f, r.t, 22.0f, rh), 12.0f, se_ink(d, 0.86f * a));
            hg_draw_text(g, rows[i].lbl, hg_rc(r.l + 32.0f, r.t, hg_rw(r) - 40.0f, rh), 12.0f, 400u, se_ink(d, HG_INK * a), HG_AL_LEFT, HG_VA_CENTER, 0, 0);
            if (rows[i].hint[0])
                hg_draw_text(g, rows[i].hint, hg_rc(r.r - 82.0f, r.t, 72.0f, rh), 10.5f, 400u, se_ink(d, 0.48f * a), HG_AL_RIGHT, HG_VA_CENTER, 0, 0);
            y += rh;
        }
    }
}

static inline void se_draw_inline_text(HgGfx *g, const SeState *st, float fit, float scale) {
    if (!st->is_typing) return;
    float sf = scale * fit, fsz = (float)st->typing_style.size * sf;
    HgPt o = { st->typing_at.x * fit, st->typing_at.y * fit };
    float tw = 0, th = 0, cw = 0, ch = 0;
    se_measure_mark_text(g, st->typing_buf, fsz, st->typing_style.text, &tw, &th);
    if (st->typing_buf[0]) {
        se_draw_text_label(g, o, st->typing_buf, st->typing_style, sf);
        wchar_t pre[SE_MAX_TEXT];
        int cp = st->caret_pos < 0 ? 0 : (st->caret_pos > (int)wcslen(st->typing_buf) ? (int)wcslen(st->typing_buf) : st->caret_pos);
        if (cp > 0) { memcpy(pre, st->typing_buf, (size_t)cp * sizeof(wchar_t)); pre[cp] = 0; se_measure_mark_text(g, pre, fsz, st->typing_style.text, &cw, &ch); }
    } else {
        hg_draw_text(g, L"Type...", hg_rc(o.x, o.y, fmaxf(fsz * 4.5f, 80.0f), th), fsz, 600u, hg_rgba(st->typing_style.color, 0.48f), HG_AL_LEFT, HG_VA_TOP, 0, 0);
        tw = fmaxf(fsz * 2.8f, 48.0f);
    }
    float px = se_text_backed(st->typing_style.text) ? fsz * 0.42f : 5.0f;
    HgRect box = { o.x - px, o.y - 4.0f, o.x + fmaxf(tw, 12.0f) + px, o.y + th + 4.0f };
    hg_stroke_rrect(g, box, 5.0f, 1.4f, hg_rgba(HG_BLUE, 0.92f));
    if (st->caret_on) {
        uint32_t cc = se_text_backed(st->typing_style.text) ? se_contrast_ink(st->typing_style.color) : HG_BLUE;
        hg_fill_rrect(g, hg_rc(o.x + cw, o.y + 1.0f, 1.8f, fmaxf(th - 2.0f, 10.0f)), 0.9f, hg_rgba(cc, 0.98f));
    }
}

static inline void se_draw(SeState *st, HgGfx *g, float sw, float sh, float dpi, bool standalone_frame) {
    bool d = st->dark;
    float hair = fmaxf(0.5f, 96.0f / (dpi >= 48.0f ? dpi : 96.0f));
    st->hits.n = 0; st->slider_track = (HgRect){ 0, 0, 0, 0 };
    st->layout = se_compute_layout(st, sw, sh);
    const SeLayout *l = &st->layout;

    // Translucent Mica-friendly canvas wash when DWM Mica is active; opaque fallback on
    // Windows 10 / pre-22621, with transparency disabled, or in high contrast.
    HgRect full = hg_rc(0, 0, sw, sh);
    float wash_a = st->has_backdrop ? (standalone_frame ? 0.90f : 0.88f) : 1.0f;
    if (standalone_frame) {
        hg_fill_rrect(g, full, 8.0f, d ? hg_rgba(0x16171Bu, wash_a) : hg_rgba(0xECEEF3u, wash_a));
    } else {
        hg_fill_rect(g, full, d ? hg_rgba(0x16171Bu, wash_a) : hg_rgba(0xECEEF3u, wash_a));
    }
    bool outer_layer = standalone_frame && hg_push_rrect_layer(g, full, 8.0f, 1.0f);

    // Screenshot stage (zoomed image flows cleanly behind floating glass toolbar).
    if (st->img.px && st->img.w && st->img.h) {
        bool framed = st->frame_on && st->tool != SE_TOOL_CROP && l->frame_pad > 0;
        float irad = framed ? fmaxf(l->frame_rad * l->fit, 4.0f) : (st->tool == SE_TOOL_CROP ? 2.0f : SE_INNER_R);
        if (framed) {
            hg_draw_shadow_rrect(g, l->frame_r, 10.0f, 20.0f, 8.0f, d ? 0.48f : 0.22f);
            se_draw_backdrop(g, l->frame_r, l->image, 10.0f, irad, fmaxf(l->fit * ((float)l->frame_pad / 48.0f), 0.45f), st->frame_preset);
            hg_stroke_rrect(g, hg_inset(l->frame_r, hair * 0.5f, hair * 0.5f), 10.0f, hair, se_ink(d, 0.14f));
        } else {
            hg_draw_shadow_rrect(g, l->image, irad, 18.0f, 7.0f, d ? 0.46f : 0.18f);
            hg_draw_shadow_rrect(g, l->image, irad, 3.5f, 1.5f, d ? 0.30f : 0.10f);
        }
        bool clipped = hg_push_rrect_layer(g, l->image, irad, 1.0f);
        if (!clipped) hg_push_clip(g, l->image);
        hg_fill_rect(g, l->image, d ? hg_rgba(0x22232Au, 1) : hg_rgba(0xFFFFFFu, 1));

        HgMat xm = { 1, 0, 0, 1, l->image.l - l->viewport.l * l->fit, l->image.t - l->viewport.t * l->fit };
        hg_set_transform(g, &xm);
        if (st->cached_bmp && st->cached_rt != g->rt) { hg_rel(&st->cached_bmp); st->cached_rt = NULL; }
        if (st->redact_cache.rt && st->redact_cache.rt != g->rt) {
            se_redact_cache_clear(&st->redact_cache);
        }
        if (!st->cached_bmp) {
            HgBmpProps bp = { { 87u, 1u }, 96.0f, 96.0f };
            if (SUCCEEDED(HG_CALL(g->rt, 4, HRESULT, (HgCom *, HgSizeU, const void *, UINT32, const HgBmpProps *, HgCom **))(
                    g->rt, (HgSizeU){ st->img.w, st->img.h }, st->img.px, st->img.w * 4u, &bp, &st->cached_bmp)))
                st->cached_rt = g->rt;
        }
        HgRect dst = hg_rc(0, 0, (float)st->img.w * l->fit, (float)st->img.h * l->fit);
        if (st->cached_bmp)
            HG_CALL(g->rt, 26, void, (HgCom *, HgCom *, const HgRect *, float, UINT32, const HgRect *))(g->rt, st->cached_bmp, &dst, 1.0f, 1u, NULL);
        for (int i = 0; i < st->mark_n; i++) {
            if (st->is_typing && st->edit_text_idx == i) continue;
            se_draw_mark_cached(g, &st->marks[i], st->img.px, st->active_gen, 0, 0,
                                (int)st->img.w, (int)st->img.h, l->fit, l->scale, &st->redact_cache);
        }
        if (st->has_draft) se_draw_mark(g, &st->draft, st->img.px, 0, 0, (int)st->img.w, (int)st->img.h, l->fit, l->scale);
        se_draw_inline_text(g, st, l->fit, l->scale);
        se_draw_selection(g, st, l->fit, l->scale);
        hg_set_transform(g, &k_hg_ident);
        if (clipped) hg_pop_layer(g); else hg_pop_clip(g);
        hg_stroke_rrect(g, hg_inset(l->image, hair * 0.5f, hair * 0.5f), irad, hair,
                        framed ? hg_rgba(0xFFFFFFu, st->frame_preset == 3 ? 0.5f : 0.18f) : se_ink(d, 0.15f));
        se_draw_crop_overlay(g, st, l);
    }

    // Floating glass toolbar plates.
    HgRect tp = l->plate[SE_PLATE_TOOLS];
    se_draw_plate_bg(g, tp, SE_TOOLS_H * 0.5f, d, hair, false);
    float pill_x = tp.l + SE_PLATE_IN + (float)st->tool_pill.x * SE_BTN;
    se_draw_ctrl_bg(g, hg_rc(pill_x, tp.t + SE_PLATE_IN, SE_BTN, SE_BTN), SE_BTN * 0.5f, d, false, false, true);
    for (int i = 0; i < SE_TOOL_COUNT; i++)
        se_draw_btn(g, st, hg_rc(tp.l + SE_PLATE_IN + i * SE_BTN, tp.t + SE_PLATE_IN, SE_BTN, SE_BTN),
                    SE_HIT_TOOL_BASE + i, (SeIcon)i, st->tool == (SeTool)i, true, true, NULL);

    if (hg_rw(l->plate[SE_PLATE_OPTIONS]) > 1.0f) {
        se_draw_plate_bg(g, l->plate[SE_PLATE_OPTIONS], SE_TOOLS_H * 0.5f, d, hair, false);
        se_draw_options(g, st, l->plate[SE_PLATE_OPTIONS]);
    }
    if (l->show_history) {
        HgRect hp = l->plate[SE_PLATE_HISTORY];
        se_draw_plate_bg(g, hp, SE_TOOLS_H * 0.5f, d, hair, false);
        se_draw_btn(g, st, hg_rc(hp.l + SE_PLATE_IN, hp.t + SE_PLATE_IN, SE_BTN, SE_BTN), SE_HIT_UNDO, SE_IC_UNDO, false, st->undo_n > 0, false, NULL);
        se_draw_btn(g, st, hg_rc(hp.l + SE_PLATE_IN + SE_BTN, hp.t + SE_PLATE_IN, SE_BTN, SE_BTN), SE_HIT_REDO, SE_IC_REDO, false, st->redo_n > 0, false, NULL);
    }
    HgRect ap = l->plate[SE_PLATE_ACTIONS];
    se_draw_plate_bg(g, ap, SE_TOOLS_H * 0.5f, d, hair, false);
    float ax = ap.l + SE_PLATE_IN, ay = ap.t + SE_PLATE_IN;
    HgColor ok_c = hg_rgba(d ? 0x4ADE80u : 0x15803Du, 1.0f);
    st->frame_btn_r = hg_rc(ax, ay, SE_BTN, SE_BTN);
    se_draw_btn(g, st, st->frame_btn_r, SE_HIT_FRAME, SE_IC_FRAME, st->frame_on || st->popup == SE_POPUP_FRAME, true, false, NULL); ax += SE_BTN;
    se_draw_btn(g, st, hg_rc(ax, ay, SE_BTN, SE_BTN), SE_HIT_SAVE, st->saved_flash ? SE_IC_CHECK : SE_IC_SAVE, false, true, false, st->saved_flash ? &ok_c : NULL); ax += SE_BTN;
    if (l->show_save_as) { se_draw_btn(g, st, hg_rc(ax, ay, SE_BTN, SE_BTN), SE_HIT_SAVE_AS, SE_IC_SAVE_AS, false, true, false, NULL); ax += SE_BTN; }
    if (l->show_pin) { se_draw_btn(g, st, hg_rc(ax, ay, SE_BTN, SE_BTN), SE_HIT_PIN, st->pinned_flash ? SE_IC_CHECK : SE_IC_PIN, false, true, false, st->pinned_flash ? &ok_c : NULL); ax += SE_BTN; }
    st->more_r = hg_rc(ax, ay, SE_BTN, SE_BTN);
    se_draw_btn(g, st, st->more_r, SE_HIT_MORE, SE_IC_MORE, st->popup == SE_POPUP_MORE, true, false, NULL);

    if (l->show_done) {
        HgRect dr = l->done_r;
        se_hit_add(&st->hits, dr, SE_HIT_DONE, true, true);
        se_draw_plate_bg(g, dr, SE_TOOLS_H * 0.5f, d, hair, false);
        se_draw_ctrl_bg(g, hg_inset(dr, 2, 2), (SE_TOOLS_H - 4) * 0.5f, d, st->hov_tag == SE_HIT_DONE, st->press_tag == SE_HIT_DONE, false);
        hg_draw_text(g, L"Done", dr, 12.0f, 600u, se_ink(d, HG_INK), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
    }
    // Primary solid Copy pill (steps back slightly while cropping).
    HgRect cr = l->copy_r;
    se_hit_add(&st->hits, cr, SE_HIT_COPY, true, true);
    bool chov = st->hov_tag == SE_HIT_COPY, csoft = st->tool == SE_TOOL_CROP;
    hg_draw_shadow_rrect(g, cr, SE_TOOLS_H * 0.5f, 10.0f, 3.0f, d ? 0.36f : 0.16f);
    HgColor cbg = csoft ? (d ? hg_rgba(0x2B2C34u, 0.92f) : hg_rgba(0xFFFFFFu, 0.92f))
                        : (d ? hg_rgba(chov ? 0xFFFFFFu : 0xF0F1F5u, 1.0f) : hg_rgba(chov ? 0x0E0F14u : 0x1C1D24u, 1.0f));
    HgColor cfg = csoft ? se_ink(d, HG_INK) : (d ? hg_rgba(0x141519u, 1.0f) : hg_rgba(0xFFFFFFu, 1.0f));
    HgColor cic = st->copied_flash ? hg_rgba((!csoft && d) ? 0x15803Du : HG_GREEN, 1.0f) : cfg;
    hg_fill_rrect(g, cr, SE_TOOLS_H * 0.5f, cbg);
    if (csoft) hg_draw_glass_rim(g, cr, SE_TOOLS_H * 0.5f, d, hair);
    if (l->compact_copy) {
        se_draw_icon(g, st->copied_flash ? SE_IC_CHECK : SE_IC_COPY, cr, 13.0f, cic);
    } else {
        const wchar_t *cl = st->copied_flash ? L"Copied" : L"Copy";
        float lw = 0; hg_measure_text(g, cl, 12.0f, 600u, 0, 0, 0, &lw, NULL);
        float sx = cr.l + roundf((hg_rw(cr) - (18.0f + lw)) * 0.5f);
        se_draw_icon(g, st->copied_flash ? SE_IC_CHECK : SE_IC_COPY, hg_rc(sx, cr.t, 14.0f, SE_TOOLS_H), 12.0f, cic);
        hg_draw_text(g, cl, hg_rc(sx + 18.0f, cr.t, lw + 4.0f, SE_TOOLS_H), 12.0f, 600u, cfg, HG_AL_LEFT, HG_VA_CENTER, 0, 0);
    }

    // Bottom status readout (left) and compact floating zoom pill (right).
    if (st->img.w && st->img.h) {
        uint32_t vx = 0, vy = 0, vw = 0, vh = 0; se_crop_rect_px(st, &vx, &vy, &vw, &vh);
        int fp = 0; float fr = 0; se_frame_metrics((float)vw, (float)vh, st->frame_on, &fp, &fr);
        wchar_t meta[128];
        if (st->toast[0]) _snwprintf(meta, 128, L"%ls", st->toast);
        else if (st->tool == SE_TOOL_CROP) _snwprintf(meta, 128, L"Crop %u x %u   Enter to apply, Esc to cancel", vw, vh);
        else _snwprintf(meta, 128, L"%u x %u%ls%ls%ls", vw + 2u * (uint32_t)fp, vh + 2u * (uint32_t)fp,
                        st->has_crop ? L"  (cropped)" : L"", st->frame_on ? L"  (framed)" : L"", st->dirty ? L"  *" : L"");
        meta[127] = 0;
        hg_draw_text(g, meta, hg_rc(SE_PAD + 4.0f, l->zoom_r.t, fmaxf(l->zoom_r.l - SE_PAD - 16.0f, 40.0f), hg_rh(l->zoom_r)),
                     11.0f, 400u, se_ink(d, st->toast[0] ? 0.90f : 0.56f), HG_AL_LEFT, HG_VA_CENTER, HG_TF_TABULAR | HG_TF_ELLIPSIS, 0);
    }
    HgRect zr = l->zoom_r;
    se_draw_plate_bg(g, zr, hg_rh(zr) * 0.5f, d, hair, false);
    float zx = zr.l + 3.0f, zy = zr.t + 3.0f, zh = hg_rh(zr) - 6.0f;
    se_draw_btn(g, st, hg_rc(zx, zy, 24.0f, zh), SE_HIT_ZOOM_OUT, SE_IC_MINUS, false, true, false, NULL); zx += 24.0f;
    float dpi_sc = dpi >= 48.0f ? (dpi / 96.0f) : 1.0f;
    int pct = (int)lroundf(l->fit * dpi_sc * 100.0f);
    wchar_t zb[16]; _snwprintf(zb, 16, L"%d%%", pct < 1 ? 1 : pct);
    hg_draw_text(g, zb, hg_rc(zx, zy, 44.0f, zh), 11.0f, 500u, se_ink(d, 0.86f), HG_AL_CENTER, HG_VA_CENTER, HG_TF_TABULAR, 0); zx += 44.0f;
    se_draw_btn(g, st, hg_rc(zx, zy, 24.0f, zh), SE_HIT_ZOOM_IN, SE_IC_PLUS, false, true, false, NULL); zx += 26.0f;
    hg_fill_rect(g, hg_rc(zx, zy + 4.0f, hair, zh - 8.0f), se_ink(d, 0.14f)); zx += 4.0f;
    HgRect fit_r = hg_rc(zx, zy, 34.0f, zh), r100 = hg_rc(zx + 36.0f, zy, 44.0f, zh);
    bool is_fit = !st->zoom_is_100 && fabsf(st->zoom - 1.0f) < 0.01f;
    se_hit_add(&st->hits, fit_r, SE_HIT_ZOOM_FIT, true, true);
    se_draw_ctrl_bg(g, fit_r, zh * 0.5f, d, st->hov_tag == SE_HIT_ZOOM_FIT, false, is_fit);
    hg_draw_text(g, L"Fit", fit_r, 10.5f, is_fit ? 600u : 400u, se_ink(d, is_fit ? HG_INK : 0.72f), HG_AL_CENTER, HG_VA_CENTER, 0, 0);
    se_hit_add(&st->hits, r100, SE_HIT_ZOOM_100, true, true);
    se_draw_ctrl_bg(g, r100, zh * 0.5f, d, st->hov_tag == SE_HIT_ZOOM_100, false, st->zoom_is_100);
    hg_draw_text(g, L"100%", r100, 10.5f, st->zoom_is_100 ? 600u : 400u, se_ink(d, st->zoom_is_100 ? HG_INK : 0.72f), HG_AL_CENTER, HG_VA_CENTER, HG_TF_TABULAR, 0);

    se_draw_popups(g, st, sw, sh, hair);
    if (outer_layer) hg_pop_layer(g);
    if (standalone_frame) hg_stroke_rrect(g, hg_inset(full, hair * 0.5f, hair * 0.5f), 8.0f, hair, d ? hg_rgba(0x3A3C46u, 0.95f) : hg_rgba(0xC4C7D2u, 0.95f));
}
#endif // HEX_SHOT_EDITOR_TOOLBAR_WIN_H
