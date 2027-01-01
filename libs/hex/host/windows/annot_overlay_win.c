// Windows 11 live Annotate overlay: ephemeral ink/laser canvas (UpdateLayeredWindow,
// WS_EX_TRANSPARENT passthrough, hold-Shift / hold-shortcut / pen-toggle drawing, start edge glow,
// real passthrough click events) plus the floating smoked-glass Annotate island (annot_capsule_win.h).
// Mirrors mac/annot_overlay_mac.m and mac/annot_overlay_capsule.h.
// Exports exact 7 ABI symbols: hex_mac_annot_overlay_{open,update,poll_action,drain_strokes_tsv,
// set_hold_draw,close} and hex_mac_annot_capsule_set_result.
#include "annot_overlay_win.h"

#define AO_RING_CAP         32u
#define AO_MAX_STR          65536u
#define AO_MAX_SESSIONS_TSV (1024u * 1024u)

typedef struct AoLine { char *s; size_t len; struct AoLine *next; } AoLine;
typedef struct { uint64_t seq, flags; double x, y, w, h; } AoOpenMsg;
typedef struct { uint64_t open_seq, seq, elapsed_ms; float mic; } AoUpdMsg;
typedef struct { uint64_t kind; wchar_t *t, *d, *p, *s; } AoResMsg;

SRWLOCK      hx_ao_mu = SRWLOCK_INIT;
uint64_t     hx_ao_seq = 0, hx_ao_open_seq = 0, hx_ao_close_seq = 0;
HWND         hx_ao_cvs_hwnd = NULL, hx_ao_cap_hwnd = NULL;
DWORD        hx_ao_tid = 0;
_Atomic bool hx_ao_hk_move_q = false;
HHOOK        hx_ao_kb_hook = NULL, hx_ao_ms_hook = NULL;
uint64_t     hx_ao_swallowed[4];
AoState      hx_ao_state;
HgGfx        hx_ao_gfx;
HgSurface    hx_ao_cvs_surf, hx_ao_cap_surf;
#ifdef HEX_WIN_OVERLAY_TEST
bool         hx_ao_test_headless = true;
#endif

static uint64_t g_ao_ring[AO_RING_CAP];
static uint32_t g_ao_ring_head = 0, g_ao_ring_n = 0;
static bool     g_ao_terminal = false;
static AoLine  *g_ao_lh = NULL, *g_ao_lt = NULL;
static size_t   g_ao_ln = 0;

uint64_t hx_ao_now_ms(void) { return (uint64_t)(hg_now_sec() * 1000.0); }
uint32_t hx_ao_read_mods(void) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (hx_ao_test_headless) return 0u;
#endif
    uint32_t m = 0;
    if (GetAsyncKeyState(VK_SHIFT) & 0x8000) m |= AO_MOD_SHIFT;
    if (GetAsyncKeyState(VK_MENU) & 0x8000) m |= AO_MOD_ALT;
    if (GetAsyncKeyState(VK_CONTROL) & 0x8000) m |= AO_MOD_CTRL;
    if ((GetAsyncKeyState(VK_LWIN) | GetAsyncKeyState(VK_RWIN)) & 0x8000) m |= AO_MOD_WIN;
    return m;
}

// ---- Action ring & TSV stroke queue (guarded by hx_ao_mu) ----
static void ao_lines_clear_locked(void) {
    AoLine *p = g_ao_lh;
    while (p) { AoLine *nx = p->next; free(p->s); free(p); p = nx; }
    g_ao_lh = g_ao_lt = NULL; g_ao_ln = 0;
}
void hx_ao_push_line_for(uint64_t seq, char *owned) {
    if (!owned) return;
    size_t len = strlen(owned);
    if (seq == 0 || len == 0) { free(owned); return; }
    AoLine *nd = (AoLine *)malloc(sizeof(*nd));
    if (!nd) { free(owned); return; }
    *nd = (AoLine){ owned, len, NULL };
    AcquireSRWLockExclusive(&hx_ao_mu);
    bool keep = (seq == hx_ao_open_seq && seq > hx_ao_close_seq && !g_ao_terminal && g_ao_ln < AO_MAX_LINES);
    if (keep) { if (g_ao_lt) g_ao_lt->next = nd; else g_ao_lh = nd; g_ao_lt = nd; g_ao_ln++; }
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (!keep) { free(owned); free(nd); }
}
static void ao_ring_push_locked(uint64_t a) {
    if (g_ao_ring_n == AO_RING_CAP) { g_ao_ring_head = (g_ao_ring_head + 1u) % AO_RING_CAP; g_ao_ring_n--; }
    g_ao_ring[(g_ao_ring_head + g_ao_ring_n) % AO_RING_CAP] = a;
    g_ao_ring_n++;
}
void hx_ao_ring_filter_locked(int mode) { // 0=drop rec(<10), 1=drop dismiss(10), 2=drop result(>=10)
    uint64_t keep[AO_RING_CAP]; uint32_t n = 0;
    for (uint32_t i = 0; i < g_ao_ring_n; i++) {
        uint64_t a = g_ao_ring[(g_ao_ring_head + i) % AO_RING_CAP];
        bool ok = mode == 0 ? (a >= ANNOT_ACT_DISMISS) : (mode == 1 ? (a != ANNOT_ACT_DISMISS) : (a < ANNOT_ACT_DISMISS));
        if (ok) keep[n++] = a;
    }
    for (uint32_t i = 0; i < n; i++) g_ao_ring[i] = keep[i];
    g_ao_ring_head = 0; g_ao_ring_n = n;
}
bool hx_ao_set_action_for(uint64_t seq, uint64_t a) {
    bool ok = false;
    AcquireSRWLockExclusive(&hx_ao_mu);
    if (seq != 0 && seq == hx_ao_open_seq && seq > hx_ao_close_seq && !g_ao_terminal) {
        if (a == ANNOT_ACT_DONE || a == ANNOT_ACT_CANCEL) {
            g_ao_terminal = true;
            if (a == ANNOT_ACT_CANCEL) ao_lines_clear_locked();
        }
        ao_ring_push_locked(a);
        ok = true;
    }
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (ok) hex_mac_wake_ui();
    return ok;
}
void hx_ao_push_result_action(uint64_t a) {
    AcquireSRWLockExclusive(&hx_ao_mu);
    ao_ring_push_locked(a);
    ReleaseSRWLockExclusive(&hx_ao_mu);
    hex_mac_wake_ui();
}
static wchar_t *ao_one_line(const uint8_t *p, uint64_t n) {
    wchar_t *w = aw_text_wide(p, n, AO_MAX_STR);
    if (!w) return ac_wdup(L"");
    for (size_t i = 0; w[i]; i++) if (w[i] < 0x20 || w[i] == 0x7F) w[i] = L' ';
    wchar_t *t = ac_wdup_trim(w, wcslen(w));
    free(w);
    return t ? t : ac_wdup(L"");
}

// ---- Window procedures ----
static bool ao_handle_shared_msg(UINT msg, WPARAM wp, LPARAM lp) {
    switch (msg) {
    case AO_WM_OPEN: {
        AoOpenMsg *m = (AoOpenMsg *)lp;
        if (m) {
            if (!hx_ao_open_on_ui(m->seq, m->x, m->y, m->w, m->h, m->flags)) {
                bool wake = false;
                AcquireSRWLockExclusive(&hx_ao_mu);
                if (m->seq == hx_ao_open_seq && hx_ao_close_seq == m->seq && !g_ao_terminal) {
                    g_ao_terminal = true; ao_ring_push_locked(ANNOT_ACT_CANCEL); wake = true;
                }
                ReleaseSRWLockExclusive(&hx_ao_mu);
                if (wake) hex_mac_wake_ui();
            }
            free(m);
        }
        return true;
    }
    case AO_WM_UPD: {
        AoUpdMsg *m = (AoUpdMsg *)lp;
        if (m) { hx_ao_apply_update_on_ui(m->open_seq, m->seq, m->elapsed_ms, m->mic); free(m); }
        return true;
    }
    case AO_WM_HOLD: hx_ao_set_hold_draw(wp != 0); return true;
    case AO_WM_RESULT: {
        AoResMsg *m = (AoResMsg *)lp;
        if (m) { hx_ao_set_result_on_ui(m->kind, m->t, m->d, m->p, m->s); free(m->t); free(m->d); free(m->p); free(m->s); free(m); }
        return true;
    }
    case AO_WM_CLOSE: hx_ao_close_on_ui((uint64_t)wp); return true;
    case AO_WM_ESC: (void)hx_ao_handle_esc(); return true;
    case AO_WM_MODS: hx_ao_update_ptr_draw(); return true;
    case AO_WM_SHIFT_TYPE:
        if (hx_ao_state.rec_active && !hx_ao_state.canvas_only && !hx_ao_state.active) { hx_ao_state.wait_shift_up = true; hx_ao_update_ptr_draw(); }
        return true;
    case AO_WM_PTR_MOVE:
        atomic_store_explicit(&hx_ao_hk_move_q, false, memory_order_release);
        hx_ao_ptr_moved();
        return true;
    case AO_WM_PASS_CLICK: {
        POINT pt = { (LONG)(int32_t)(uint32_t)wp, (LONG)(int32_t)(uint32_t)lp };
        hx_ao_emit_passthrough_click(pt);
        return true;
    }
    case AO_WM_OUTSIDE_CLICK: {
        POINT pt = { (LONG)(int32_t)(uint32_t)wp, (LONG)(int32_t)(uint32_t)lp };
        if (hx_ao_state.has_cap && (hx_ao_state.cv.drop_open || hx_ao_state.cv.always_open) && !hx_ao_pt_over_capsule(pt)) {
            hx_ao_set_drop_open(false, true); hx_ao_set_always_open(false, true);
        }
        return true;
    }
    case AO_WM_PK_SHIFT:
        if (hx_ao_state.has_cap && hx_ao_state.cv.drop_open && hx_ao_state.cv.picker.shift_held != (wp != 0)) {
            hx_ao_state.cv.picker.shift_held = (wp != 0); hx_ao_run_frames();
        }
        return true;
    case AO_WM_PK_KEY: hx_ao_handle_picker_vk((UINT)wp, (lp & 1) != 0, (lp & 2) != 0); return true;
    case AO_WM_PK_CHAR: hx_ao_handle_picker_char((wchar_t)wp); return true;
    case AO_WM_THUMB: {
        AoThumbMsg *m = (AoThumbMsg *)lp;
        if (m) {
            if (hx_ao_state.has_cap && m->gen == hx_ao_state.thumb_gen) {
                aw_img_free(&hx_ao_state.cv.thumb);
                hx_ao_state.cv.thumb = m->img; m->img = (AwImg){ 0 };
                hx_ao_state.cv.thumb_slot = hx_ao_state.cv.thumb.px != NULL;
                hx_ao_state.cv.thumb_in.to = hx_ao_state.cv.thumb_slot ? 1.0 : 0.0;
                if (hx_ao_state.cv.thumb_slot) hx_ao_run_frames(); else hx_ao_relayout_capsule(true);
            }
            aw_img_free(&m->img); free(m->path); free(m);
        }
        return true;
    }
    case WM_TIMER:
        if (wp == AO_TMR_FRAME) { hx_ao_frame_at(hg_now_sec()); return true; }
        if (wp == AO_TMR_DEADLINE) {
            hx_ao_state.deadline_at = 0;
            if (hx_ao_state.tmr_hwnd) KillTimer(hx_ao_state.tmr_hwnd, AO_TMR_DEADLINE);
            hx_ao_run_deadlines(hx_ao_now_ms());
            hx_ao_arm_deadline();
            return true;
        }
        return false;
    default: return false;
    }
}
static void ao_on_ncdestroy(HWND hwnd, bool is_cap) {
    RemovePropW(hwnd, L"NonRudeHWND");
    bool owned = false, empty = false;
    AcquireSRWLockExclusive(&hx_ao_mu);
    if (is_cap && hx_ao_cap_hwnd == hwnd) { hx_ao_cap_hwnd = NULL; owned = true; }
    if (!is_cap && hx_ao_cvs_hwnd == hwnd) { hx_ao_cvs_hwnd = NULL; owned = true; }
    if (owned && !hx_ao_cap_hwnd && !hx_ao_cvs_hwnd) { hx_ao_tid = 0; empty = true; }
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (!owned) return;
    if (hx_ao_state.tmr_hwnd == hwnd) { hx_ao_state.tmr_hwnd = NULL; hx_ao_state.pace = AC_FRAMES_NONE; hx_ao_state.deadline_at = 0; }
    if (is_cap) {
        hx_ao_state.has_cap = hx_ao_state.cap_visible = hx_ao_state.cap_tracking = hx_ao_state.cap_dragging = hx_ao_state.dismissing = hx_ao_state.placed_ok = false;
        hx_ao_state.thumb_gen++; free(hx_ao_state.thumb_path); hx_ao_state.thumb_path = NULL;
        ac_view_free(&hx_ao_state.cv); hg_surf_free(&hx_ao_cap_surf);
    } else {
        hx_ao_clear_strokes();
        hx_ao_state.rec_active = hx_ao_state.cvs_visible = hx_ao_state.ptr_armed = hx_ao_state.ptr_laser = hx_ao_state.pen_toggle = hx_ao_state.hold_draw = false;
        if (hx_ao_state.pen_cur) { DestroyCursor(hx_ao_state.pen_cur); hx_ao_state.pen_cur = NULL; hx_ao_state.pen_cur_dpi = 0; }
        hg_surf_free(&hx_ao_cvs_surf);
    }
    if (empty) { hx_ao_unhook(); hx_ao_sync_hook_flags(); hg_gfx_free(&hx_ao_gfx); hx_ao_state.open_seq = 0; }
    else { hx_ao_sync_hooks(); hx_ao_run_frames(); }
}
LRESULT CALLBACK hx_ao_cvs_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (ao_handle_shared_msg(msg, wp, lp)) return 0;
    float sc = hx_ao_state.cvs_dpi > 0 ? (hx_ao_state.cvs_dpi / 96.0f) : 1.0f;
    switch (msg) {
    case WM_MOUSEACTIVATE: return MA_NOACTIVATE;
    case WM_NCHITTEST: {
        if (!hx_ao_mouse_drawing()) return HTTRANSPARENT;
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        return hg_pt_in(hx_ao_state.target_rc, pt.x / sc, pt.y / sc) ? HTCLIENT : HTTRANSPARENT;
    }
    case WM_LBUTTONDOWN: {
        HgPt p = { GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc };
        if (hx_ao_mouse_drawing() && hg_pt_in(hx_ao_state.target_rc, p.x, p.y)) {
            SetCapture(hwnd);
            hx_ao_canvas_down(p, (GetKeyState(VK_MENU) & 0x8000) != 0);
        }
        return 0;
    }
    case WM_MOUSEMOVE:
        if (hx_ao_state.active && !hx_ao_state.active_from_ptr) hx_ao_canvas_drag((HgPt){ GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc });
        return 0;
    case WM_LBUTTONUP:
        if (hx_ao_state.active && !hx_ao_state.active_from_ptr) hx_ao_canvas_up((HgPt){ GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc });
        if (GetCapture() == hwnd) ReleaseCapture();
        return 0;
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && hx_ao_state.active && !hx_ao_state.active_from_ptr) hx_ao_end_stroke();
        return 0;
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT && hx_ao_mouse_drawing()) {
            if (!hx_ao_state.pen_cur || fabsf(hx_ao_state.pen_cur_dpi - hx_ao_state.cvs_dpi) > 0.5f) {
                if (hx_ao_state.pen_cur) DestroyCursor(hx_ao_state.pen_cur);
                hx_ao_state.pen_cur = ao_make_pen_cursor(&hx_ao_gfx, hx_ao_state.cvs_dpi);
                hx_ao_state.pen_cur_dpi = hx_ao_state.cvs_dpi;
            }
            SetCursor(hx_ao_state.pen_cur ? hx_ao_state.pen_cur : LoadCursorW(NULL, IDC_CROSS));
            return TRUE;
        }
        break;
    case WM_DPICHANGED:
        hx_ao_state.cvs_dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96);
        hx_ao_state.cvs_dirty = true; hx_ao_present_canvas(hx_ao_now_ms());
        return 0;
    case WM_CLOSE: hx_ao_teardown(); return 0;
    case WM_NCDESTROY: ao_on_ncdestroy(hwnd, false); break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}
LRESULT CALLBACK hx_ao_cap_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (ao_handle_shared_msg(msg, wp, lp)) return 0;
    float sc = hx_ao_state.cap_dpi > 0 ? (hx_ao_state.cap_dpi / 96.0f) : 1.0f;
    switch (msg) {
    case WM_MOUSEACTIVATE: return MA_NOACTIVATE;
    case WM_NCHITTEST: {
        if (!hx_ao_state.has_cap || hx_ao_state.dismissing) return HTTRANSPARENT;
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        return ac_view_hit(&hx_ao_state.cv, hx_ao_state.cap_w_dip, pt.x / sc, pt.y / sc) != AC_HIT_NONE ? HTCLIENT : HTTRANSPARENT;
    }
    case WM_MOUSEMOVE: {
        if (!hx_ao_state.cap_tracking) { TRACKMOUSEEVENT tm = { sizeof(tm), TME_LEAVE, hwnd, 0 }; TrackMouseEvent(&tm); hx_ao_state.cap_tracking = true; }
        POINT ms; GetCursorPos(&ms);
        if (hx_ao_state.cap_dragging) {
            hx_ao_state.cap_x = hx_ao_state.drag_win.x + (ms.x - hx_ao_state.drag_ms.x);
            hx_ao_state.cap_y = hx_ao_state.drag_win.y + (ms.y - hx_ao_state.drag_ms.y);
            SetWindowPos(hwnd, HWND_TOPMOST, hx_ao_state.cap_x, hx_ao_state.cap_y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            hx_ao_state.anchor_x = (float)hx_ao_state.cap_x + hx_ao_state.cap_w_dip * sc * 0.5f;
            hx_ao_state.anchor_top = (float)hx_ao_state.cap_y + AC_PAD_TOP * sc;
            GetWindowRect(hwnd, &hx_ao_state.placed_rc);
            return 0;
        }
        int h = ac_view_hit(&hx_ao_state.cv, hx_ao_state.cap_w_dip, GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc);
        bool ch = ac_view_set_hover(&hx_ao_state.cv, h);
        hx_ao_capsule_pointer(h != AC_HIT_NONE, ms);
        if (ch) hx_ao_run_frames();
        return 0;
    }
    case WM_MOUSELEAVE: {
        hx_ao_state.cap_tracking = false;
        POINT ms = { 0, 0 }; (void)GetCursorPos(&ms);
        bool ch = ac_view_set_hover(&hx_ao_state.cv, AC_HIT_NONE);
        hx_ao_capsule_pointer(false, ms);
        if (ch) hx_ao_run_frames();
        return 0;
    }
    case WM_LBUTTONDOWN: {
        int h = ac_view_hit(&hx_ao_state.cv, hx_ao_state.cap_w_dip, GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc);
        if (h == AC_HIT_PILL_BG) {
            GetCursorPos(&hx_ao_state.drag_ms); hx_ao_state.drag_win = (POINT){ hx_ao_state.cap_x, hx_ao_state.cap_y };
            hx_ao_state.cap_dragging = true; SetCapture(hwnd); return 0;
        }
        if (h != AC_HIT_NONE && h != AC_HIT_DROP_BG && h != AC_HIT_SEARCH) {
            ac_view_set_press(&hx_ao_state.cv, h); SetCapture(hwnd); hx_ao_run_frames();
        }
        return 0;
    }
    case WM_LBUTTONUP: {
        bool was_drag = hx_ao_state.cap_dragging; int was = hx_ao_state.cv.pressed;
        hx_ao_state.cap_dragging = false; ac_view_set_press(&hx_ao_state.cv, AC_HIT_NONE);
        if (GetCapture() == hwnd) ReleaseCapture();
        if (was_drag) { hx_ao_place_capsule(true); hx_ao_run_frames(); return 0; }
        if (was != AC_HIT_NONE) {
            int h = ac_view_hit(&hx_ao_state.cv, hx_ao_state.cap_w_dip, GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc);
            if (h == was) hx_ao_capsule_hit(was, (GetKeyState(VK_SHIFT) & 0x8000) != 0);
            else hx_ao_run_frames();
        }
        return 0;
    }
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (hx_ao_state.cap_dragging || hx_ao_state.cv.pressed != AC_HIT_NONE)) {
            hx_ao_state.cap_dragging = false; ac_view_set_press(&hx_ao_state.cv, AC_HIT_NONE); hx_ao_run_frames();
        }
        return 0;
    case WM_MOUSEWHEEL: {
        int most = hx_ao_state.cv.picker.filt_n - AC_MAX_VISIBLE_ROWS;
        if (!hx_ao_state.cv.drop_open || most <= 0) return 0;
        hx_ao_state.cv.scroll_by += (float)GET_WHEEL_DELTA_WPARAM(wp) / 120.0f;
        int rows = (int)truncf(hx_ao_state.cv.scroll_by);
        if (rows != 0) {
            hx_ao_state.cv.scroll_by -= (float)rows;
            int nx = hx_ao_state.cv.picker.scroll_top - rows;
            nx = nx < 0 ? 0 : (nx > most ? most : nx);
            if (nx != hx_ao_state.cv.picker.scroll_top) { hx_ao_state.cv.picker.scroll_top = nx; ac_fit_sheet(&hx_ao_state.cv); hx_ao_run_frames(); }
            else hx_ao_state.cv.scroll_by = 0.0f;
        }
        return 0;
    }
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) {
            SetCursor(LoadCursorW(NULL, hx_ao_state.cap_dragging ? IDC_SIZEALL : (hx_ao_state.cv.hover ? IDC_HAND : IDC_ARROW)));
            return TRUE;
        }
        break;
    case WM_DPICHANGED:
        hx_ao_state.cap_dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96);
        hx_ao_place_capsule(false); hx_ao_present_capsule();
        return 0;
    case WM_SETTINGCHANGE:
        if (lp && !wcscmp((const wchar_t *)lp, L"ImmersiveColorSet") && hx_ao_state.has_cap) {
            hx_ao_state.cv.dark = hx_win_apps_use_dark_theme(); hx_ao_present_capsule();
        }
        return 0;
    case WM_CLOSE: hx_ao_teardown(); return 0;
    case WM_NCDESTROY: ao_on_ncdestroy(hwnd, true); break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

// ---- Exported C ABI (exact 7 symbols) ----
static HWND ao_remote_target(DWORD *out_tid) {
    HWND h = hx_ao_cap_hwnd ? hx_ao_cap_hwnd : hx_ao_cvs_hwnd;
    *out_tid = hx_ao_tid;
    return h;
}
uint64_t hex_mac_annot_overlay_open(double x, double y, double w, double h, uint64_t start_passthrough) {
    if (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h)) return 0;
    AcquireSRWLockExclusive(&hx_ao_mu);
    uint64_t seq = ++hx_ao_seq;
    hx_ao_open_seq = seq; g_ao_terminal = false; g_ao_ring_head = g_ao_ring_n = 0;
    ao_lines_clear_locked();
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (tgt && tid && tid != GetCurrentThreadId()) {
        AoOpenMsg *m = (AoOpenMsg *)calloc(1, sizeof(*m));
        if (!m) return 0;
        *m = (AoOpenMsg){ seq, start_passthrough, x, y, w, h };
        if (!PostMessageW(tgt, AO_WM_OPEN, 0, (LPARAM)m)) { free(m); return 0; }
        return 1u;
    }
    return hx_ao_open_on_ui(seq, x, y, w, h, start_passthrough) ? 1u : 0u;
}
uint64_t hex_mac_annot_overlay_update(uint64_t elapsed_ms, float mic_level) {
    AcquireSRWLockExclusive(&hx_ao_mu);
    uint64_t oseq = hx_ao_open_seq;
    if (oseq == 0 || oseq <= hx_ao_close_seq) { ReleaseSRWLockExclusive(&hx_ao_mu); return 0; }
    uint64_t seq = ++hx_ao_seq;
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (!tgt) return 0;
    if (tid && tid != GetCurrentThreadId()) {
        AoUpdMsg *m = (AoUpdMsg *)calloc(1, sizeof(*m));
        if (!m) return 0;
        *m = (AoUpdMsg){ oseq, seq, elapsed_ms, mic_level };
        if (!PostMessageW(tgt, AO_WM_UPD, 0, (LPARAM)m)) { free(m); return 0; }
        return 1u;
    }
    hx_ao_apply_update_on_ui(oseq, seq, elapsed_ms, mic_level);
    return (hx_ao_cvs_hwnd || hx_ao_cap_hwnd) ? 1u : 0u;
}
uint64_t hex_mac_annot_overlay_poll_action(void) {
    uint64_t a = 0;
    AcquireSRWLockExclusive(&hx_ao_mu);
    if (g_ao_ring_n > 0) {
        a = g_ao_ring[g_ao_ring_head];
        g_ao_ring_head = (g_ao_ring_head + 1u) % AO_RING_CAP;
        g_ao_ring_n--;
    }
    ReleaseSRWLockExclusive(&hx_ao_mu);
    return a;
}
uint64_t hex_mac_annot_overlay_drain_strokes_tsv(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0;
    uint64_t total = 0;
    AcquireSRWLockExclusive(&hx_ao_mu);
    while (g_ao_lh) {
        AoLine *ln = g_ao_lh;
        if (ln->len == 0) { g_ao_lh = ln->next; if (!g_ao_lh) g_ao_lt = NULL; g_ao_ln--; free(ln->s); free(ln); continue; }
        if (hex_utf8_safe_prefix(ln->s, ln->len, out_cap - total) < ln->len) {
            if (total == 0) { g_ao_lh = ln->next; if (!g_ao_lh) g_ao_lt = NULL; g_ao_ln--; free(ln->s); free(ln); continue; }
            break;
        }
        memcpy(out + total, ln->s, ln->len);
        total += ln->len;
        g_ao_lh = ln->next; if (!g_ao_lh) g_ao_lt = NULL; g_ao_ln--;
        free(ln->s); free(ln);
    }
    ReleaseSRWLockExclusive(&hx_ao_mu);
    return total;
}
uint64_t hex_mac_annot_overlay_set_hold_draw(uint64_t active) {
    AcquireSRWLockShared(&hx_ao_mu);
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockShared(&hx_ao_mu);
    if (!tgt) return 1u;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(tgt, AO_WM_HOLD, active != 0 ? 1 : 0, 0); return 1u; }
    hx_ao_set_hold_draw(active != 0);
    return 1u;
}
uint64_t hex_mac_annot_capsule_set_result(uint64_t kind, const uint8_t *title, uint64_t title_len,
                                          const uint8_t *detail, uint64_t detail_len,
                                          const uint8_t *thumb_path, uint64_t thumb_len,
                                          const uint8_t *sessions_tsv, uint64_t sessions_len) {
    if (kind > AC_ERROR) return 0;
    wchar_t *t = ao_one_line(title, title_len), *d = ao_one_line(detail, detail_len);
    wchar_t *p = (thumb_path && thumb_len && thumb_len <= AW_MAX_PATH && !memchr(thumb_path, 0, (size_t)thumb_len))
                 ? aw_text_wide(thumb_path, thumb_len, AW_MAX_PATH) : ac_wdup(L"");
    wchar_t *s = aw_text_wide(sessions_tsv, sessions_len, AO_MAX_SESSIONS_TSV);
    AcquireSRWLockShared(&hx_ao_mu);
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockShared(&hx_ao_mu);
    if (kind == 0 && !tgt) { free(t); free(d); free(p); free(s); return 1u; }
    if (tgt && tid && tid != GetCurrentThreadId()) {
        AoResMsg *m = (AoResMsg *)calloc(1, sizeof(*m));
        if (!m) { free(t); free(d); free(p); free(s); return 0; }
        *m = (AoResMsg){ kind, t, d, p, s };
        if (!PostMessageW(tgt, AO_WM_RESULT, 0, (LPARAM)m)) { free(t); free(d); free(p); free(s); free(m); return 0; }
        return 1u;
    }
    hx_ao_set_result_on_ui(kind, t, d, p, s);
    free(t); free(d); free(p); free(s);
    return 1u;
}
uint64_t hex_mac_annot_overlay_close(void) {
    AcquireSRWLockExclusive(&hx_ao_mu);
    uint64_t seq = ++hx_ao_seq;
    hx_ao_close_seq = seq; g_ao_terminal = false;
    hx_ao_ring_filter_locked(0); // purge recording actions (<10), keep result actions (>=10)
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (!tgt) return 1u;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(tgt, AO_WM_CLOSE, (WPARAM)seq, 0); return 1u; }
    hx_ao_close_on_ui(seq);
    return 1u;
}
