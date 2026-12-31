// Native Windows 11 Screenshot Editor (resizable DWM Mica window, Direct2D + DirectWrite + WIC).
// Exports exact 3 ABI symbols: hex_mac_shot_editor_{open,is_open,close}.
// Note: hex_mac_system_is_dark lives in win_runtime.blood and is intentionally NOT exported here.
#include "shot_editor_io_win.h"
#include "shot_editor_toolbar_win.h"
#include <windowsx.h>

#define SE_CLASS   L"BloodHexShotEditorWnd"
#define SE_IDI_APP 1 // matches resources/windows/resource.h (IDI_APP)

enum { SE_WM_OPEN = WM_APP + 150, SE_WM_CLOSE };
enum { SE_TMR_ANIM = 1, SE_TMR_COPY = 2, SE_TMR_SAVE = 3, SE_TMR_PIN = 4, SE_TMR_CARET = 5, SE_TMR_TOAST = 6 };

typedef struct { SeImage img; wchar_t *file_w; char *file_u8; uint64_t seq, gen; } SeOpenMsg;

static SRWLOCK  g_se_lock = SRWLOCK_INIT;
static uint64_t g_se_seq, g_se_cseq, g_se_gen, g_se_open;
static HWND     g_se_hwnd;
static DWORD    g_se_tid;
static bool     g_se_cls_reg, g_se_in_dialog;
static HICON    g_se_icons[2];
static _Atomic uint32_t g_se_tmp_seq;
static SeState   g_se;
static HgGfx     g_se_gfx;
static HgSurface g_se_surf;

#ifdef HEX_WIN_OVERLAY_TEST
static bool     g_se_test_headless = true;
static bool     g_se_test_no_clipboard = true;
static uint32_t g_se_test_copy_count, g_se_test_copy_w, g_se_test_copy_h;
static size_t   g_se_test_copy_png_len;
static bool     g_se_test_copy_hdrop;
#endif

static void se_invalidate(void) { if (g_se_hwnd) InvalidateRect(g_se_hwnd, NULL, FALSE); }
static void se_start_timer(UINT_PTR id, UINT ms) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_se_test_headless) return;
#endif
    if (g_se_hwnd) SetTimer(g_se_hwnd, id, ms, NULL);
}
static void se_toast(SeState *st, const wchar_t *msg) {
    if (!msg) { st->toast[0] = 0; return; }
    wcsncpy_s(st->toast, 64, msg, _TRUNCATE);
    se_start_timer(SE_TMR_TOAST, 1800u);
    se_invalidate();
}
static void se_commit_text(SeState *st, bool save) {
    if (!st->is_typing) return;
    se_commit_text_buf(st, save);
    if (g_se_hwnd) KillTimer(g_se_hwnd, SE_TMR_CARET);
    se_invalidate();
}
static void se_begin_text(SeState *st, HgPt pt, int edit_idx) {
    se_commit_text(st, true);
    st->popup = SE_POPUP_NONE; st->is_typing = true; st->edit_text_idx = edit_idx; st->caret_on = true;
    if (edit_idx >= 0 && edit_idx < st->mark_n && st->marks[edit_idx].tool == SE_TOOL_TEXT) {
        st->typing_at = st->marks[edit_idx].pts[0]; st->typing_style = st->marks[edit_idx].style;
        wcsncpy_s(st->typing_buf, SE_MAX_TEXT, st->marks[edit_idx].text ? st->marks[edit_idx].text : L"", _TRUNCATE);
    } else {
        st->typing_at = pt; st->typing_style = st->styles[SE_TOOL_TEXT]; st->typing_buf[0] = 0;
    }
    st->caret_pos = (int)wcslen(st->typing_buf);
    se_start_timer(SE_TMR_CARET, 530u); se_invalidate();
}
static void se_undo(SeState *st) { if (se_undo_step(st)) { if (!st->is_typing && g_se_hwnd) KillTimer(g_se_hwnd, SE_TMR_CARET); se_invalidate(); } }
static void se_redo(SeState *st) { if (se_redo_step(st)) se_invalidate(); }
static void se_delete_sel(SeState *st) { se_delete_sel_core(st); if (!st->is_typing && g_se_hwnd) KillTimer(g_se_hwnd, SE_TMR_CARET); se_invalidate(); }
static void se_clear_all(SeState *st) { se_clear_all_core(st); se_invalidate(); }
static void se_zoom_set(SeState *st, float f, int mode) { se_zoom_apply(st, f, mode); se_invalidate(); }
static void se_apply_style(SeState *st, SeStyle ns, bool push) {
    if (st->is_typing) st->typing_style = ns;
    else if (st->sel >= 0 && st->sel < st->mark_n) { if (push) se_push_undo(st); st->marks[st->sel].style = ns; st->dirty = true; }
    else st->styles[st->tool] = ns;
    se_invalidate();
}
static void se_pick_tool(SeState *st, SeTool t) {
    if (t < 0 || t >= SE_TOOL_COUNT) return;
    se_commit_text(st, true);
    st->popup = SE_POPUP_NONE; st->popup_scroll = 0.0f;
    if (t != SE_TOOL_SELECT) st->sel = -1;
    if (t == SE_TOOL_CROP && st->tool != SE_TOOL_CROP) {
        st->crop_prev_has = st->has_crop; st->crop_prev = st->crop;
        st->pan = (HgPt){ 0, 0 }; st->zoom = 1.0f; st->zoom_is_100 = false;
    }
    st->tool = t;
    bool snap = hg_reduce_motion() || !g_se_hwnd;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_se_test_headless) snap = true;
#endif
    if (snap) st->tool_pill = hg_at((double)t);
    else { st->tool_pill.to = (double)t; st->last_tick = 0.0; se_start_timer(SE_TMR_ANIM, 8u); }
    se_invalidate();
}

// ---- Clipboard copy, Save, Save As, Pin ----
static bool se_do_copy(SeState *st) {
    se_commit_text(st, true);
    uint8_t *png = NULL, *bgra = NULL; size_t plen = 0; uint32_t w = 0, h = 0;
    if (!se_export_flattened(st, false, &png, &plen, &bgra, &w, &h)) return false;
    const wchar_t *cw = st->dirty ? NULL : st->file_w;
    const char *cu = st->dirty ? NULL : st->file_u8;
    bool ok = false;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_se_test_no_clipboard) {
        g_se_test_copy_count++; g_se_test_copy_w = w; g_se_test_copy_h = h; g_se_test_copy_png_len = plen;
        g_se_test_copy_hdrop = (cw && cu && !hex_mac_win_is_reparse((const uint8_t *)cu, (uint64_t)strlen(cu)));
        ok = true;
    } else
#endif
    ok = se_put_clipboard_image(g_se_hwnd, png, plen, bgra, w, h, cw, cu);
    free(png); free(bgra);
    if (ok) { st->copied_flash = true; se_start_timer(SE_TMR_COPY, 1400u); se_toast(st, L"Copied image to clipboard"); }
    return ok;
}
static bool se_do_save_as(SeState *st) {
    if (g_se_in_dialog) return false;
    se_commit_text(st, true);
    char *def = hx_wide_to_utf8(st->file_w ? se_basename_w(st->file_w) : L"screenshot.png");
    const char *dn = (def && def[0] && strlen(def) <= 512u) ? def : "screenshot.png";
    uint8_t out[SE_PATH_MAX]; memset(out, 0, sizeof(out));
    uint64_t gen = st->active_gen;
    HWND h = g_se_hwnd;
    g_se_in_dialog = true;
    if (h) EnableWindow(h, FALSE);
    const char *title = "Save Screenshot", *exts = "png,jpg,jpeg";
    uint64_t n = hex_mac_win_file_dialog(2u, (const uint8_t *)title, strlen(title),
                                         (const uint8_t *)dn, strlen(dn),
                                         (const uint8_t *)exts, strlen(exts), out, sizeof(out));
    g_se_in_dialog = false;
    free(def);
    AcquireSRWLockShared(&g_se_lock);
    bool same_h = (h && g_se_hwnd == h), cur = (g_se_gen == gen && g_se_open != 0);
    ReleaseSRWLockShared(&g_se_lock);
    if (same_h) EnableWindow(h, TRUE);
    if (!cur || !st->ui_open || n == 0 || n >= sizeof(out)) return false;
    out[n] = 0;
    wchar_t *nw = hx_utf8_to_wide(out, n);
    char *nu = nw ? hx_dup_cstr(out, n, SE_PATH_MAX - 1u) : NULL;
    if (!nw || !nu || !se_save_to(&g_se_tmp_seq, st, nw, nu)) { free(nw); free(nu); se_toast(st, L"Could not save image"); return false; }
    free(st->file_w); free(st->file_u8); st->file_w = nw; st->file_u8 = nu;
    st->dirty = false; st->saved_flash = true;
    if (g_se_hwnd) SetWindowTextW(g_se_hwnd, se_basename_w(nw));
    se_start_timer(SE_TMR_SAVE, 1400u); se_toast(st, L"Saved");
    return true;
}
static bool se_do_save(SeState *st) {
    se_commit_text(st, true);
    bool jpeg = false;
    if (st->file_w && st->file_u8 && se_ext_kind(st->file_w, &jpeg) && se_save_to(&g_se_tmp_seq, st, st->file_w, st->file_u8)) {
        st->dirty = false; st->saved_flash = true; se_start_timer(SE_TMR_SAVE, 1400u); se_toast(st, L"Saved");
        return true;
    }
    return se_do_save_as(st);
}
static bool se_do_pin(SeState *st) {
    se_commit_text(st, true);
    bool ok = se_export_and_pin(&g_se_tmp_seq, st);
    if (ok) { st->pinned_flash = true; se_start_timer(SE_TMR_PIN, 1400u); se_toast(st, L"Pinned to screen"); }
    else se_toast(st, L"Pin unavailable");
    return ok;
}

// ---- Teardown & UI lifecycle (mirrors paste_picker_win.c #321 safety contract) ----
static void se_free_icons(void) {
    for (int i = 0; i < 2; i++) if (g_se_icons[i]) { DestroyIcon(g_se_icons[i]); g_se_icons[i] = NULL; }
}
static void se_destroy_ui(void) {
    g_se.ui_open = false;
    AcquireSRWLockExclusive(&g_se_lock);
    HWND h = g_se_hwnd; g_se_hwnd = NULL; g_se_tid = 0;
    ReleaseSRWLockExclusive(&g_se_lock);
    if (h) {
        for (UINT_PTR t = SE_TMR_ANIM; t <= SE_TMR_TOAST; t++) KillTimer(h, t);
        DestroyWindow(h);
    }
    se_state_reset(&g_se);
    hg_surf_free(&g_se_surf);
    hg_gfx_free(&g_se_gfx);
    se_free_icons();
}
static void se_close_from_ui(void) {
    uint64_t agen = g_se.active_gen;
    se_destroy_ui();
    bool wake = false;
    AcquireSRWLockExclusive(&g_se_lock);
    if (g_se_open && g_se_gen == agen) { g_se_open = 0; g_se_gen++; wake = true; }
    ReleaseSRWLockExclusive(&g_se_lock);
    if (wake) hex_mac_wake_ui();
}
static void se_drop(uint64_t gen) {
    bool wake = false;
    AcquireSRWLockExclusive(&g_se_lock);
    if (g_se_gen == gen && g_se_open) { g_se_open = 0; wake = true; }
    ReleaseSRWLockExclusive(&g_se_lock);
    if (wake) hex_mac_wake_ui();
}
static void se_do_done(SeState *st) {
    se_commit_text(st, true);
    if (st->tool == SE_TOOL_CROP) se_pick_tool(st, SE_TOOL_SELECT);
    if (st->dirty && !se_do_save(st)) return;
    se_close_from_ui();
}

// ---- Pointer, hit actions, and keyboard ----
static HgPt se_vp_to_shot(const SeState *st, float x, float y) {
    const SeLayout *l = &st->layout;
    float fit = fmaxf(l->fit, 1e-4f);
    return (HgPt){ hg_clampf(l->viewport.l + (x - l->image.l) / fit, 0.0f, (float)st->img.w),
                   hg_clampf(l->viewport.t + (y - l->image.t) / fit, 0.0f, (float)st->img.h) };
}
static void se_update_slider(SeState *st, float x) {
    float sw = hg_rw(st->slider_track);
    if (sw <= 1.0f) return;
    float f = hg_clampf((x - st->slider_track.l - SE_SLIDER_KNOB * 0.5f) / fmaxf(sw - SE_SLIDER_KNOB, 1.0f), 0.0f, 1.0f);
    SeStyle s = se_active_style(st); s.strength = (uint8_t)lroundf(1.0f + f * 99.0f);
    se_apply_style(st, s, false);
}
static void se_handle_hit(SeState *st, int tag) {
    if (tag >= SE_HIT_TOOL_BASE && tag < SE_HIT_TOOL_BASE + SE_TOOL_COUNT) { se_pick_tool(st, (SeTool)(tag - SE_HIT_TOOL_BASE)); return; }
    if (tag >= SE_HIT_PICKER_BASE && tag < SE_HIT_PICKER_BASE + SE_PK_COUNT) {
        SePickerKind pk = (SePickerKind)(tag - SE_HIT_PICKER_BASE);
        if (st->popup == SE_POPUP_PICKER && st->open_picker == pk) st->popup = SE_POPUP_NONE;
        else { st->popup = SE_POPUP_PICKER; st->open_picker = pk; st->popup_scroll = 0.0f; }
        se_invalidate(); return;
    }
    if (tag >= SE_HIT_CHOICE_BASE && tag < SE_HIT_FRAME_BASE) {
        int idx = tag - SE_HIT_CHOICE_BASE;
        if (st->open_picker == SE_PK_ASPECT && idx >= 0 && idx < SE_ASP_COUNT) {
            st->crop_aspect = (SeAspect)idx; st->popup = SE_POPUP_NONE;
            float ar = se_aspect_ratio(st->crop_aspect);
            if (ar > 0.0f && st->img.w && st->img.h) {
                se_push_undo(st);
                HgRect base = st->has_crop ? st->crop : hg_rc(0, 0, (float)st->img.w, (float)st->img.h);
                st->crop = se_fit_aspect(base, ar, (float)st->img.w, (float)st->img.h);
                st->has_crop = true; st->dirty = true;
            }
            se_invalidate(); return;
        }
        SeStyle ns = se_apply_choice(st->open_picker, se_active_tool(st), se_active_style(st), idx);
        st->popup = SE_POPUP_NONE; se_apply_style(st, ns, true); return;
    }
    if (tag >= SE_HIT_FRAME_BASE && tag <= SE_HIT_FRAME_BASE + 4) {
        bool on = tag > SE_HIT_FRAME_BASE; int pr = on ? (tag - SE_HIT_FRAME_BASE - 1) : st->frame_preset;
        if (on != st->frame_on || pr != st->frame_preset) { se_push_undo(st); st->frame_on = on; st->frame_preset = pr; st->dirty = true; }
        st->popup = SE_POPUP_NONE; se_invalidate(); return;
    }
    switch (tag) {
    case SE_HIT_TOGGLE_FILL:  { SeStyle s = se_active_style(st); s.filled = !s.filled; se_apply_style(st, s, true); break; }
    case SE_HIT_TOGGLE_ROUND: { SeStyle s = se_active_style(st); s.rounded = !s.rounded; se_apply_style(st, s, true); break; }
    case SE_HIT_CROP_RESET:   if (st->has_crop) { se_push_undo(st); st->has_crop = false; st->crop = (HgRect){0,0,0,0}; st->crop_aspect = SE_ASP_FREE; st->dirty = true; se_invalidate(); } break;
    case SE_HIT_CROP_DONE:    se_pick_tool(st, SE_TOOL_SELECT); break;
    case SE_HIT_UNDO: case SE_HIT_MORE_UNDO: st->popup = SE_POPUP_NONE; se_undo(st); break;
    case SE_HIT_REDO: case SE_HIT_MORE_REDO: st->popup = SE_POPUP_NONE; se_redo(st); break;
    case SE_HIT_FRAME:        st->popup = (st->popup == SE_POPUP_FRAME) ? SE_POPUP_NONE : SE_POPUP_FRAME; se_invalidate(); break;
    case SE_HIT_MORE_FRAME:   st->popup = SE_POPUP_NONE; se_push_undo(st); st->frame_on = !st->frame_on; st->dirty = true; se_invalidate(); break;
    case SE_HIT_MORE:         st->popup = (st->popup == SE_POPUP_MORE) ? SE_POPUP_NONE : SE_POPUP_MORE; se_invalidate(); break;
    case SE_HIT_COPY:         st->popup = SE_POPUP_NONE; (void)se_do_copy(st); break;
    case SE_HIT_SAVE: case SE_HIT_MORE_SAVE:       st->popup = SE_POPUP_NONE; (void)se_do_save(st); break;
    case SE_HIT_SAVE_AS: case SE_HIT_MORE_SAVE_AS: st->popup = SE_POPUP_NONE; (void)se_do_save_as(st); break;
    case SE_HIT_PIN: case SE_HIT_MORE_PIN:         st->popup = SE_POPUP_NONE; (void)se_do_pin(st); break;
    case SE_HIT_MORE_REVEAL:  st->popup = SE_POPUP_NONE; if (st->file_u8) (void)hex_mac_win_reveal_path((const uint8_t *)st->file_u8, (uint64_t)strlen(st->file_u8)); se_invalidate(); break;
    case SE_HIT_MORE_DELETE:  st->popup = SE_POPUP_NONE; se_delete_sel(st); break;
    case SE_HIT_MORE_CLEAR:   se_clear_all(st); break;
    case SE_HIT_DONE:         st->popup = SE_POPUP_NONE; se_do_done(st); break;
    case SE_HIT_MORE_CLOSE:   se_close_from_ui(); break;
    case SE_HIT_ZOOM_OUT:     se_zoom_set(st, 0.8f, 0); break;
    case SE_HIT_ZOOM_IN:      se_zoom_set(st, 1.25f, 0); break;
    case SE_HIT_ZOOM_FIT:     se_zoom_set(st, 1.0f, 1); break;
    case SE_HIT_ZOOM_100:     se_zoom_set(st, 1.0f, 2); break;
    default: break;
    }
}
static void se_clear_degen_crop(SeState *st) {
    if (st->has_crop && (hg_rw(st->crop) < 1.0f || hg_rh(st->crop) < 1.0f)) {
        st->has_crop = false; st->crop = (HgRect){ 0, 0, 0, 0 }; st->dirty = true;
    }
}
static void se_cancel_drag(SeState *st) {
    if (st->drag_kind == SE_DRAG_CROP) se_clear_degen_crop(st);
    if (st->has_draft) { se_mark_free(&st->draft); st->has_draft = false; }
    free(st->drag_pts); st->drag_pts = NULL; st->drag_pt_n = 0;
    st->drag_kind = SE_DRAG_NONE; st->drag_pushed_undo = false; st->press_tag = 0;
}
static bool se_mouse_down(SeState *st, HgGfx *g, float x, float y, bool dbl) {
    se_cancel_drag(st);
    int tag = se_hit_test(&st->hits, x, y, NULL);
    if (tag == SE_HIT_SLIDER) {
        if (st->sel >= 0 && st->sel < st->mark_n) se_push_undo(st);
        st->drag_kind = SE_DRAG_SLIDER; se_update_slider(st, x); return true;
    }
    if (tag != SE_HIT_NONE && tag != SE_HIT_POPUP_SHELL) { st->press_tag = tag; se_invalidate(); return true; }
    if (st->popup != SE_POPUP_NONE) { if (se_hit_in_popup(&st->hits, x, y)) return false; st->popup = SE_POPUP_NONE; se_invalidate(); return false; }
    if (st->is_typing) { se_commit_text(st, true); return false; }
    if (st->space_down) { st->drag_kind = SE_DRAG_PAN; st->drag_start_vp = (HgPt){ x, y }; st->pan_start = st->pan; return true; }
    if (!st->img.px) return false;
    float pad = (st->tool == SE_TOOL_CROP) ? 14.0f : 4.0f;
    if (!hg_pt_in(hg_inset(st->layout.image, -pad, -pad), x, y)) {
        if (st->sel >= 0) { st->sel = -1; se_invalidate(); }
        return false;
    }
    HgPt sp = se_vp_to_shot(st, x, y);
    st->drag_start_shot = sp;
    if (st->tool == SE_TOOL_CROP) {
        HgRect cr = st->has_crop ? st->crop : hg_rc(0, 0, (float)st->img.w, (float)st->img.h);
        int h = se_hit_crop_handle(cr, sp, st->layout.fit);
        st->drag_kind = SE_DRAG_CROP; st->drag_handle = h >= 0 ? h : 9;
        st->drag_start_rect = h >= 0 ? cr : (HgRect){ sp.x, sp.y, sp.x, sp.y };
        if (h < 0) { se_push_undo(st); st->drag_pushed_undo = true; st->has_crop = true; st->crop = st->drag_start_rect; st->dirty = true; }
        return true;
    }
    if (st->tool == SE_TOOL_TEXT) { se_begin_text(st, sp, -1); return false; }
    if (st->tool == SE_TOOL_STEP) {
        SeMark m;
        if (st->mark_n < SE_MAX_MARKS && se_mark_init(&m, SE_TOOL_STEP, sp, st->styles[SE_TOOL_STEP])) {
            m.step_num = se_next_step_num(st);
            se_push_undo(st);
            if (!se_add_mark(st, &m)) se_mark_free(&m);
            se_invalidate();
        }
        return false;
    }
    if (st->tool == SE_TOOL_SELECT) {
        if (st->sel >= 0 && st->sel < st->mark_n) {
            int h = se_hit_mark_handle(g, &st->marks[st->sel], sp, st->layout.fit, st->layout.scale);
            if (h >= 0) {
                st->drag_kind = SE_DRAG_RESIZE; st->drag_handle = h;
                st->drag_start_rect = se_mark_bounds(g, &st->marks[st->sel], st->layout.scale);
                return true;
            }
        }
        int hit = se_hit_marks(g, st, sp);
        st->sel = hit; se_invalidate();
        if (hit >= 0) {
            SeMark *m = &st->marks[hit];
            if (dbl && m->tool == SE_TOOL_TEXT) { se_begin_text(st, m->pts[0], hit); return false; }
            st->drag_pts = (HgPt *)malloc((size_t)m->pt_n * sizeof(HgPt));
            if (st->drag_pts) { memcpy(st->drag_pts, m->pts, (size_t)m->pt_n * sizeof(HgPt)); st->drag_pt_n = m->pt_n; st->drag_kind = SE_DRAG_MOVE; return true; }
        }
        return false;
    }
    if (st->mark_n < SE_MAX_MARKS && se_mark_init(&st->draft, st->tool, sp, st->styles[st->tool])) {
        st->has_draft = true; st->drag_kind = SE_DRAG_DRAW; se_invalidate(); return true;
    }
    return false;
}
static void se_mouse_move(SeState *st, float x, float y) {
    if (st->drag_kind == SE_DRAG_SLIDER) { se_update_slider(st, x); return; }
    if (st->drag_kind == SE_DRAG_PAN) { st->pan.x = st->pan_start.x + (x - st->drag_start_vp.x); st->pan.y = st->pan_start.y + (y - st->drag_start_vp.y); se_invalidate(); return; }
    if (st->drag_kind != SE_DRAG_NONE && st->img.px) {
        HgPt sp = se_vp_to_shot(st, x, y);
        if (st->drag_kind == SE_DRAG_DRAW && st->has_draft) {
            if (st->draft.tool == SE_TOOL_PEN) {
                HgPt lp = st->draft.pts[st->draft.pt_n - 1];
                if (hypotf(sp.x - lp.x, sp.y - lp.y) >= 1.5f) (void)se_mark_push_pt(&st->draft, sp);
            } else if (st->draft.pt_n >= 2) st->draft.pts[1] = sp;
        } else if (st->drag_kind == SE_DRAG_MOVE && st->sel >= 0 && st->sel < st->mark_n) {
            float dx = sp.x - st->drag_start_shot.x, dy = sp.y - st->drag_start_shot.y;
            if (!st->drag_pushed_undo && hypotf(dx, dy) > 1.0f) { se_push_undo(st); st->drag_pushed_undo = true; }
            SeMark *m = &st->marks[st->sel];
            for (int i = 0; i < st->drag_pt_n && i < m->pt_n; i++) m->pts[i] = (HgPt){ st->drag_pts[i].x + dx, st->drag_pts[i].y + dy };
            st->dirty = true;
        } else if (st->drag_kind == SE_DRAG_RESIZE && st->sel >= 0 && st->sel < st->mark_n) {
            if (!st->drag_pushed_undo) { se_push_undo(st); st->drag_pushed_undo = true; }
            SeMark *m = &st->marks[st->sel];
            if (m->tool == SE_TOOL_LINE || m->tool == SE_TOOL_ARROW) m->pts[st->drag_handle == 0 ? 0 : m->pt_n - 1] = sp;
            else if (m->pt_n >= 2) {
                float x0 = st->drag_start_rect.l, y0 = st->drag_start_rect.t, x1 = st->drag_start_rect.r, y1 = st->drag_start_rect.b;
                if (st->drag_handle == 0 || st->drag_handle == 3) x0 = sp.x; else x1 = sp.x;
                if (st->drag_handle == 0 || st->drag_handle == 1) y0 = sp.y; else y1 = sp.y;
                m->pts[0] = (HgPt){ fminf(x0, x1), fminf(y0, y1) }; m->pts[1] = (HgPt){ fmaxf(x0, x1), fmaxf(y0, y1) };
            }
            st->dirty = true;
        } else if (st->drag_kind == SE_DRAG_CROP) {
            if (!st->drag_pushed_undo) { se_push_undo(st); st->drag_pushed_undo = true; }
            st->has_crop = true; st->dirty = true;
            st->crop = se_drag_crop(st->drag_start_rect, st->drag_start_shot, sp, st->drag_handle,
                                    (float)st->img.w, (float)st->img.h, se_aspect_ratio(st->crop_aspect));
        }
        se_invalidate(); return;
    }
    int ht = se_hit_test(&st->hits, x, y, NULL);
    if (ht != st->hov_tag) { st->hov_tag = ht; se_invalidate(); }
}
static void se_mouse_up(SeState *st, HWND hwnd, float x, float y) {
    int ptag = st->press_tag; st->press_tag = 0;
    SeDragKind dk = st->drag_kind; st->drag_kind = SE_DRAG_NONE;
    SeMark draft = st->draft; bool had_draft = st->has_draft;
    st->has_draft = false; memset(&st->draft, 0, sizeof(st->draft));
    free(st->drag_pts); st->drag_pts = NULL; st->drag_pt_n = 0; st->drag_pushed_undo = false;
    if (hwnd && GetCapture() == hwnd) ReleaseCapture(); // after clearing state (sends WM_CAPTURECHANGED)
    if (ptag) {
        if (se_hit_test(&st->hits, x, y, NULL) == ptag) se_handle_hit(st, ptag);
        else se_invalidate();
        if (had_draft) se_mark_free(&draft);
        return;
    }
    if (dk == SE_DRAG_DRAW && had_draft) {
        float sc = st->shot_scale > 0 ? st->shot_scale : 1.0f;
        bool keep = (draft.tool == SE_TOOL_PEN) ||
                    (draft.pt_n >= 2 && hypotf(draft.pts[draft.pt_n - 1].x - draft.pts[0].x, draft.pts[draft.pt_n - 1].y - draft.pts[0].y) >= 4.0f * sc);
        if (keep) { se_push_undo(st); if (!se_add_mark(st, &draft)) se_mark_free(&draft); }
        else se_mark_free(&draft);
        se_invalidate();
    } else {
        if (had_draft) se_mark_free(&draft);
        if (dk == SE_DRAG_CROP) { se_clear_degen_crop(st); se_invalidate(); }
    }
}
static bool se_handle_key(SeState *st, UINT vk, bool ctrl, bool shift, bool alt) {
    if (!st->ui_open || alt) return false;
    if (st->is_typing) {
        if (vk == VK_ESCAPE) { se_commit_text(st, false); return true; }
        if (vk == VK_RETURN) { se_commit_text(st, true); return true; }
        if (se_text_nav_key(st, vk)) { se_invalidate(); return true; }
        return false;
    }
    if (ctrl) {
        if (vk == 'Z') { if (shift) se_redo(st); else se_undo(st); return true; }
        if (vk == 'Y' && !shift) { se_redo(st); return true; }
        if (vk == 'S') { if (shift) (void)se_do_save_as(st); else (void)se_do_save(st); return true; }
        if (vk == 'C' && !shift) { (void)se_do_copy(st); return true; }
        if (vk == 'W' && !shift) { se_close_from_ui(); return true; }
        if (vk == '0' && !shift) { se_zoom_set(st, 1.0f, 1); return true; }
        if (vk == '1' && !shift) { se_zoom_set(st, 1.0f, 2); return true; }
        if (vk == VK_OEM_PLUS || vk == VK_ADD) { se_zoom_set(st, 1.25f, 0); return true; }
        if (vk == VK_OEM_MINUS || vk == VK_SUBTRACT) { se_zoom_set(st, 0.8f, 0); return true; }
        return false;
    }
    if (vk == VK_SPACE) { st->space_down = true; return true; }
    if (vk == VK_ESCAPE) {
        if (st->popup != SE_POPUP_NONE) { st->popup = SE_POPUP_NONE; se_invalidate(); return true; }
        if (st->sel >= 0) { st->sel = -1; se_invalidate(); return true; }
        if (st->tool == SE_TOOL_CROP) {
            bool changed = (st->has_crop != st->crop_prev_has) ||
                           (st->has_crop && (st->crop.l != st->crop_prev.l || st->crop.t != st->crop_prev.t ||
                                             st->crop.r != st->crop_prev.r || st->crop.b != st->crop_prev.b));
            st->has_crop = st->crop_prev_has; st->crop = st->crop_prev;
            if (changed) st->dirty = true;
            se_pick_tool(st, SE_TOOL_SELECT); return true;
        }
        se_close_from_ui(); return true;
    }
    if (vk == VK_RETURN && st->tool == SE_TOOL_CROP) { se_pick_tool(st, SE_TOOL_SELECT); return true; }
    if (vk == VK_DELETE || vk == VK_BACK) { se_delete_sel(st); return true; }
    if (!shift && vk >= 'A' && vk <= 'Z') {
        static const char k_keys[SE_TOOL_COUNT + 1] = "VALROPHTBNC";
        const char *p = strchr(k_keys, (int)vk);
        if (p) { se_pick_tool(st, (SeTool)(p - k_keys)); return true; }
    }
    return false;
}
static void se_handle_char(SeState *st, wchar_t ch) { if (se_text_insert_char(st, ch)) se_invalidate(); }

// ---- DWM Mica, app icon, WndProc, and exact 3 C ABI exports ----
static bool se_apply_dwm(HWND hwnd, bool dark) {
    if (!hwnd) return false;
    BOOL dm = dark ? TRUE : FALSE;
    int wcp = 2; // DWMWCP_ROUND
    COLORREF bc = dark ? RGB(0x36, 0x38, 0x40) : RGB(0xC8, 0xCB, 0xD4);
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_DARK, &dm, sizeof(dm));
    bool mica = false;
    if (hex_mac_system_has_backdrop() != 0u) {
        int sbt = 2; // DWMSBT_MAINWINDOW (Mica)
        mica = SUCCEEDED(DwmSetWindowAttribute(hwnd, HG_DWMWA_BACKDROP, &sbt, sizeof(sbt)));
    } else {
        int sbt = 1; // DWMSBT_NONE
        (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_BACKDROP, &sbt, sizeof(sbt));
    }
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_CORNER, &wcp, sizeof(wcp));
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_BORDER, &bc, sizeof(bc));
    HgMargins m = { 0, 0, 0, 0 };
    if (mica) m = (HgMargins){ -1, -1, -1, -1 };
    (void)DwmExtendFrameIntoClientArea(hwnd, &m);
    return mica;
}
static void se_apply_icons(HWND hwnd, float dpi) {
    UINT ud = dpi >= 48.0f ? (UINT)lroundf(dpi) : 96u;
    int px[2] = { GetSystemMetricsForDpi(SM_CXICON, ud), GetSystemMetricsForDpi(SM_CXSMICON, ud) };
    HINSTANCE hi = GetModuleHandleW(NULL);
    HICON ic[2] = { NULL, NULL }; wchar_t rpath[MAX_PATH]; bool have_res = false, tried_res = false;
    for (int i = 0; i < 2; i++) {
        int s = px[i] > 0 ? px[i] : (i ? 16 : 32);
        ic[i] = (HICON)LoadImageW(hi, MAKEINTRESOURCEW(SE_IDI_APP), IMAGE_ICON, s, s, 0);
        if (!ic[i]) {
            if (!tried_res) { have_res = hx_win_find_resource(L"windows\\BloodHex.ico", rpath, MAX_PATH); tried_res = true; }
            if (have_res) ic[i] = (HICON)LoadImageW(NULL, rpath, IMAGE_ICON, s, s, LR_LOADFROMFILE);
        }
    }
    for (int i = 0; i < 2; i++) {
        if (!ic[i]) continue;
        SendMessageW(hwnd, WM_SETICON, i == 0 ? ICON_BIG : ICON_SMALL, (LPARAM)ic[i]);
        if (g_se_icons[i]) DestroyIcon(g_se_icons[i]);
        g_se_icons[i] = ic[i];
    }
}
static uint64_t se_open_on_ui(SeImage img, wchar_t *fw, char *fu, uint64_t seq, uint64_t gen);
static LRESULT CALLBACK se_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    float sc = g_se.dpi > 0.0f ? (96.0f / g_se.dpi) : 1.0f;
    switch (msg) {
    case WM_ERASEBKGND: return 1;
    case WM_GETMINMAXINFO: {
        MINMAXINFO *mm = (MINMAXINFO *)lp; float ds = g_se.dpi > 0 ? g_se.dpi / 96.0f : 1.0f;
        mm->ptMinTrackSize.x = (LONG)lroundf(SE_MIN_W * ds); mm->ptMinTrackSize.y = (LONG)lroundf(SE_MIN_H * ds);
        return 0;
    }
    case WM_SIZE: se_invalidate(); return 0;
    case WM_PAINT: {
        PAINTSTRUCT ps; HDC dc = BeginPaint(hwnd, &ps); RECT cr; GetClientRect(hwnd, &cr);
        int cw = cr.right - cr.left, ch = cr.bottom - cr.top;
        if (cw > 0 && ch > 0 && hg_surf_ensure(&g_se_surf, cw, ch) && hg_gfx_begin(&g_se_gfx, &g_se_surf, g_se.dpi)) {
            se_draw(&g_se, &g_se_gfx, (float)cw * sc, (float)ch * sc, g_se.dpi, false);
            if (hg_gfx_end(&g_se_gfx)) {
                hg_surf_blit(dc, &g_se_surf);
            } else {
                hg_rel(&g_se.cached_bmp);
                g_se.cached_rt = NULL;
                se_redact_cache_clear(&g_se.redact_cache);
            }
        }
        EndPaint(hwnd, &ps); return 0;
    }
    case WM_TIMER:
        if (wp == SE_TMR_ANIM) {
            double now = hg_now_sec(), dt = g_se.last_tick > 0 ? now - g_se.last_tick : 0.008; g_se.last_tick = now;
            if (!hg_step(&g_se.tool_pill, HG_C_MOVE, dt, 0.004)) { KillTimer(hwnd, SE_TMR_ANIM); g_se.last_tick = 0; }
        } else if (wp == SE_TMR_COPY) { KillTimer(hwnd, wp); g_se.copied_flash = false; }
        else if (wp == SE_TMR_SAVE) { KillTimer(hwnd, wp); g_se.saved_flash = false; }
        else if (wp == SE_TMR_PIN) { KillTimer(hwnd, wp); g_se.pinned_flash = false; }
        else if (wp == SE_TMR_TOAST) { KillTimer(hwnd, wp); g_se.toast[0] = 0; }
        else if (wp == SE_TMR_CARET) { if (g_se.is_typing) g_se.caret_on = !g_se.caret_on; else KillTimer(hwnd, wp); }
        se_invalidate(); return 0;
    case WM_MOUSEMOVE:
        if (!g_se.tracking) { TRACKMOUSEEVENT t = { sizeof(t), TME_LEAVE, hwnd, 0 }; TrackMouseEvent(&t); g_se.tracking = true; }
        se_mouse_move(&g_se, GET_X_LPARAM(lp) * sc, GET_Y_LPARAM(lp) * sc); return 0;
    case WM_MOUSELEAVE: g_se.tracking = false; if (g_se.hov_tag) { g_se.hov_tag = 0; se_invalidate(); } return 0;
    case WM_LBUTTONDOWN: case WM_LBUTTONDBLCLK:
        if (se_mouse_down(&g_se, &g_se_gfx, GET_X_LPARAM(lp) * sc, GET_Y_LPARAM(lp) * sc, msg == WM_LBUTTONDBLCLK)) SetCapture(hwnd);
        return 0;
    case WM_LBUTTONUP: se_mouse_up(&g_se, hwnd, GET_X_LPARAM(lp) * sc, GET_Y_LPARAM(lp) * sc); return 0;
    case WM_MBUTTONDOWN:
        se_cancel_drag(&g_se); g_se.drag_kind = SE_DRAG_PAN;
        g_se.drag_start_vp = (HgPt){ GET_X_LPARAM(lp) * sc, GET_Y_LPARAM(lp) * sc }; g_se.pan_start = g_se.pan;
        SetCapture(hwnd); return 0;
    case WM_MBUTTONUP:
        if (g_se.drag_kind == SE_DRAG_PAN) { g_se.drag_kind = SE_DRAG_NONE; if (GetCapture() == hwnd) ReleaseCapture(); }
        return 0;
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (g_se.press_tag || g_se.drag_kind != SE_DRAG_NONE)) { se_cancel_drag(&g_se); se_invalidate(); }
        return 0;
    case WM_MOUSEWHEEL: {
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        float delta = (float)GET_WHEEL_DELTA_WPARAM(wp) / 120.0f;
        if (hg_rw(g_se.scroll_r) > 1.0f && hg_pt_in(g_se.scroll_r, pt.x * sc, pt.y * sc)) {
            g_se.popup_scroll = fmaxf(0.0f, g_se.popup_scroll - delta * 36.0f); se_invalidate();
        } else if (delta != 0.0f) se_zoom_set(&g_se, delta > 0 ? 1.15f : (1.0f / 1.15f), 0);
        return 0;
    }
    case WM_KEYDOWN:
        if (se_handle_key(&g_se, (UINT)wp, (GetKeyState(VK_CONTROL) & 0x8000) != 0,
                          (GetKeyState(VK_SHIFT) & 0x8000) != 0, (GetKeyState(VK_MENU) & 0x8000) != 0)) return 0;
        break;
    case WM_KEYUP: if (wp == VK_SPACE) { g_se.space_down = false; return 0; } break;
    case WM_KILLFOCUS: g_se.space_down = false; break;
    case WM_CHAR: se_handle_char(&g_se, (wchar_t)wp); return 0;
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) {
            POINT pt; GetCursorPos(&pt); ScreenToClient(hwnd, &pt);
            float x = pt.x * sc, y = pt.y * sc; bool ptr = false;
            (void)se_hit_test(&g_se.hits, x, y, &ptr);
            LPCWSTR cur = IDC_ARROW;
            if (g_se.drag_kind == SE_DRAG_PAN || g_se.space_down) cur = IDC_SIZEALL;
            else if (ptr) cur = IDC_HAND;
            else if (g_se.popup == SE_POPUP_NONE && hg_pt_in(g_se.layout.image, x, y))
                cur = (g_se.tool == SE_TOOL_TEXT) ? IDC_IBEAM : (g_se.tool == SE_TOOL_SELECT ? IDC_ARROW : IDC_CROSS);
            SetCursor(LoadCursorW(NULL, cur)); return TRUE;
        }
        break;
    case WM_DPICHANGED: {
        g_se.dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96);
        const RECT *sr = (const RECT *)lp;
        if (sr) SetWindowPos(hwnd, NULL, sr->left, sr->top, sr->right - sr->left, sr->bottom - sr->top, SWP_NOZORDER | SWP_NOACTIVATE);
        se_apply_icons(hwnd, g_se.dpi); se_invalidate(); return 0;
    }
    case WM_SETTINGCHANGE:
        if (wp == (WPARAM)SPI_SETHIGHCONTRAST || (lp && !wcscmp((const wchar_t *)lp, L"ImmersiveColorSet"))) {
            g_se.dark = hx_win_apps_use_dark_theme(); g_se.has_backdrop = se_apply_dwm(hwnd, g_se.dark); se_invalidate();
        }
        return 0;
    case SE_WM_OPEN: {
        SeOpenMsg *m = (SeOpenMsg *)lp;
        if (m) { (void)se_open_on_ui(m->img, m->file_w, m->file_u8, m->seq, m->gen); free(m); }
        return 0;
    }
    case SE_WM_CLOSE: {
        AcquireSRWLockShared(&g_se_lock);
        bool c = (g_se_hwnd == hwnd && (uint64_t)wp >= g_se_seq && (uint64_t)lp == g_se_gen);
        ReleaseSRWLockShared(&g_se_lock);
        if (c) se_destroy_ui();
        return 0;
    }
    case WM_CLOSE: se_close_from_ui(); return 0;
    case WM_NCDESTROY: {
        bool owned = false;
        AcquireSRWLockExclusive(&g_se_lock);
        if (g_se_hwnd == hwnd) { g_se_hwnd = NULL; g_se_tid = 0; g_se_open = 0; g_se_gen++; owned = true; }
        ReleaseSRWLockExclusive(&g_se_lock);
        if (owned) { se_state_reset(&g_se); hg_surf_free(&g_se_surf); hg_gfx_free(&g_se_gfx); se_free_icons(); hex_mac_wake_ui(); }
        break;
    }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}
static uint64_t se_open_on_ui(SeImage img, wchar_t *fw, char *fu, uint64_t seq, uint64_t gen) {
    AcquireSRWLockShared(&g_se_lock);
    bool ok = (seq == g_se_seq && seq > g_se_cseq && gen == g_se_gen);
    ReleaseSRWLockShared(&g_se_lock);
    if (!ok) { free(img.px); free(fw); free(fu); return 0; }
    hx_win_init_once();
    if (!g_se_cls_reg) {
        WNDCLASSEXW wc = { .cbSize = sizeof(wc), .style = CS_DBLCLKS, .lpfnWndProc = se_wnd_proc,
                           .hInstance = GetModuleHandleW(NULL), .lpszClassName = SE_CLASS };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_se_cls_reg = true;
    }
    POINT mp = { 0, 0 }; (void)GetCursorPos(&mp); RECT wa; hg_win_work_area(mp, &wa);
    bool created = false;
    if (!g_se_hwnd) {
        HWND h = CreateWindowExW(0, SE_CLASS, se_basename_w(fw), WS_OVERLAPPEDWINDOW,
                                 wa.left, wa.top, 1080, 720, NULL, NULL, GetModuleHandleW(NULL), NULL);
        if (!h) { free(img.px); free(fw); free(fu); se_drop(gen); return 0; }
        AcquireSRWLockExclusive(&g_se_lock);
        bool cur = (seq == g_se_seq && seq > g_se_cseq && gen == g_se_gen);
        if (cur) { g_se_hwnd = h; g_se_tid = GetCurrentThreadId(); }
        ReleaseSRWLockExclusive(&g_se_lock);
        if (!cur) { DestroyWindow(h); free(img.px); free(fw); free(fu); return 0; }
        created = true;
    }
    if (!created) for (UINT_PTR t = SE_TMR_ANIM; t <= SE_TMR_TOAST; t++) KillTimer(g_se_hwnd, t);
    se_state_reset(&g_se);
    g_se.img = img; g_se.file_w = fw; g_se.file_u8 = fu;
    g_se.dpi = hg_win_dpi(g_se_hwnd);
    g_se.shot_scale = (img.dpi >= 120.0) ? (float)(img.dpi / 96.0) : 1.0f;
    g_se.dark = hx_win_apps_use_dark_theme();
    g_se.active_gen = gen; g_se.ui_open = true;
    SetWindowTextW(g_se_hwnd, se_basename_w(fw));
    g_se.has_backdrop = se_apply_dwm(g_se_hwnd, g_se.dark);
    if (created) {
        se_apply_icons(g_se_hwnd, g_se.dpi);
        float ds = g_se.dpi / 96.0f;
        int ww = (int)lroundf(fminf(1120.0f * ds, (float)(wa.right - wa.left) * 0.90f));
        int wh = (int)lroundf(fminf(740.0f * ds, (float)(wa.bottom - wa.top) * 0.88f));
        int mnw = (int)lroundf(SE_MIN_W * ds), mnh = (int)lroundf(SE_MIN_H * ds);
        if (ww < mnw) ww = mnw;
        if (wh < mnh) wh = mnh;
        SetWindowPos(g_se_hwnd, NULL, wa.left + ((wa.right - wa.left) - ww) / 2,
                     wa.top + ((wa.bottom - wa.top) - wh) / 2, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
#ifdef HEX_WIN_OVERLAY_TEST
    if (!g_se_test_headless)
#endif
    {
        ShowWindow(g_se_hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(g_se_hwnd);
        se_invalidate();
    }
    return 1;
}

uint64_t hex_mac_shot_editor_open(const uint8_t *path, uint64_t path_len) {
    if (!path || path_len == 0u || path_len >= SE_PATH_MAX || memchr(path, '\0', (size_t)path_len) != NULL) return 0;
    wchar_t *fw = hx_utf8_to_wide(path, path_len);
    char *fu = fw ? hx_dup_cstr(path, path_len, SE_PATH_MAX - 1u) : NULL;
    SeImage img = { 0 };
    if (!fw || !fu || !se_load_image(fw, path, path_len, &img)) { free(fw); free(fu); return 0; }
    AcquireSRWLockExclusive(&g_se_lock);
    g_se_open = 1; uint64_t s = ++g_se_seq, g = ++g_se_gen;
    HWND h = g_se_hwnd; DWORD tid = g_se_tid;
    ReleaseSRWLockExclusive(&g_se_lock);
    if (h && tid && tid != GetCurrentThreadId()) {
        SeOpenMsg *m = (SeOpenMsg *)calloc(1, sizeof(*m));
        if (!m) { free(img.px); free(fw); free(fu); se_drop(g); return 0; }
        *m = (SeOpenMsg){ img, fw, fu, s, g };
        if (!PostMessageW(h, SE_WM_OPEN, 0, (LPARAM)m)) { free(img.px); free(fw); free(fu); free(m); se_drop(g); return 0; }
        return 1;
    }
    return se_open_on_ui(img, fw, fu, s, g);
}
uint64_t hex_mac_shot_editor_is_open(void) {
    AcquireSRWLockShared(&g_se_lock); uint64_t v = g_se_open; ReleaseSRWLockShared(&g_se_lock);
    return v;
}
void hex_mac_shot_editor_close(void) {
    AcquireSRWLockExclusive(&g_se_lock);
    g_se_open = 0; uint64_t s = ++g_se_seq, g = ++g_se_gen; g_se_cseq = s;
    HWND h = g_se_hwnd; DWORD tid = g_se_tid;
    ReleaseSRWLockExclusive(&g_se_lock);
    if (!h) return;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(h, SE_WM_CLOSE, (WPARAM)s, (LPARAM)g); return; }
    se_destroy_ui();
}
