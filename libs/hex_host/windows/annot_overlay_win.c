// Windows 11 live Annotate overlay: ephemeral ink/laser canvas (UpdateLayeredWindow,
// WS_EX_TRANSPARENT passthrough, hold-Shift / hold-shortcut / pen-toggle drawing, start edge glow,
// real passthrough click events) plus the floating smoked-glass Annotate island (annot_capsule_win.h).
// Mirrors mac/annot_overlay_mac.m and mac/annot_overlay_capsule.h.
// Exports exact 7 ABI symbols: hex_mac_annot_overlay_{open,update,poll_action,drain_strokes_tsv,
// set_hold_draw,close} and hex_mac_annot_capsule_set_result.
#include "annot_capsule_win.h"
#include <windowsx.h>

#define AO_CVS_CLASS L"BloodHexAnnotCanvasWnd"
#define AO_CAP_CLASS L"BloodHexAnnotCapsuleWnd"
#define AO_RING_CAP  32u
#define AO_STALL_MS  800ULL
#define AO_UNDO_STRETCH_MS 25000ULL
#define AO_MAX_STR   65536u
#define AO_MAX_SESSIONS_TSV (1024u * 1024u)

enum { ANNOT_F_PASSTHROUGH = 1u, ANNOT_F_HIDE_FROM_REC = 2u, ANNOT_F_CANVAS_ONLY = 4u };
enum {
    ANNOT_ACT_DONE = 1u, ANNOT_ACT_CANCEL = 2u, ANNOT_ACT_PEN = 3u,
    ANNOT_ACT_DISMISS = 10u, ANNOT_ACT_COPY = 11u, ANNOT_ACT_INSPECT = 12u,
    ANNOT_ACT_ALWAYS = 13u, ANNOT_ACT_UNDO = 14u, ANNOT_ACT_ALWAYS_REMOVE = 15u,
    ANNOT_ACT_SEND = 100u, ANNOT_ACT_SEND_ALWAYS = 10000u, ANNOT_ACT_SEND_SPAN = 1000u,
    ANNOT_ACT_ALWAYS_SAVE_BASE = 20000u,
};
enum { AO_TMR_FRAME = 1u, AO_TMR_DEADLINE = 2u };
enum {
    AO_WM_OPEN = WM_APP + 110, AO_WM_UPD, AO_WM_HOLD, AO_WM_RESULT, AO_WM_CLOSE,
    AO_WM_ESC, AO_WM_MODS, AO_WM_SHIFT_TYPE, AO_WM_PTR_MOVE, AO_WM_PASS_CLICK,
    AO_WM_OUTSIDE_CLICK, AO_WM_PK_KEY, AO_WM_PK_CHAR, AO_WM_PK_SHIFT, AO_WM_THUMB,
};

typedef struct AoLine { char *s; size_t len; struct AoLine *next; } AoLine;
typedef struct { uint64_t seq, flags; double x, y, w, h; } AoOpenMsg;
typedef struct { uint64_t open_seq, seq, elapsed_ms; float mic; } AoUpdMsg;
typedef struct { uint64_t kind; wchar_t *t, *d, *p, *s; } AoResMsg;
typedef struct { uint64_t gen; wchar_t *path; AwImg img; } AoThumbMsg;

typedef struct {
    uint64_t  open_seq, cap_start, opened_at;
    bool      rec_active, canvas_only, passthrough, hide_from_rec, pen_toggle, hold_draw;
    bool      wait_shift_up, stop_requested, ptr_armed, ptr_laser, ptr_in, ptr_has_anchor;
    bool      active_from_ptr, have_elapsed, held, local_proc, dismissing, drop_room;
    bool      has_cap, cap_visible, cvs_visible, cvs_dirty, glow_live, cap_tracking, cap_dragging;
    bool      placed_ok;
    HgPt      ptr_anchor, ptr_pos, rest_at;
    POINT     drag_ms, drag_win;
    RECT      screen_rc, placed_rc;
    HgRect    target_rc; // canvas DIPs
    long long target_fw, target_fh;
    float     cvs_dpi, cap_dpi, cap_w_dip, cap_h_dip, anchor_x, anchor_top; // anchor in screen px
    int       cap_x, cap_y, pace;
    HWND      tmr_hwnd;
    uint64_t  res_shown_at, hover_left_at, confirm_at, copied_until, turn_at, deadline_at, undo_limit;
    uint64_t  thumb_gen;
    wchar_t  *thumb_path;
    AoStroke **strokes;
    size_t    stroke_n, stroke_cap;
    AoStroke *active;
    HCURSOR   pen_cur;
    float     pen_cur_dpi;
    AcView    cv;
} AoState;

static SRWLOCK  g_ao_mu = SRWLOCK_INIT;
static uint64_t g_ao_ring[AO_RING_CAP];
static uint32_t g_ao_ring_head = 0, g_ao_ring_n = 0;
static bool     g_ao_terminal = false;
static AoLine  *g_ao_lh = NULL, *g_ao_lt = NULL;
static size_t   g_ao_ln = 0;
static uint64_t g_ao_seq = 0, g_ao_open_seq = 0, g_ao_close_seq = 0;
static HWND     g_ao_cvs_hwnd = NULL, g_ao_cap_hwnd = NULL;
static DWORD    g_ao_tid = 0;

// Lock-free flags read by scoped low-level hooks (never acquire g_ao_mu inside a hook).
static _Atomic bool      g_ao_hk_rec = false, g_ao_hk_cvs_only = false, g_ao_hk_pen = false;
static _Atomic bool      g_ao_hk_hold = false, g_ao_hk_armed = false, g_ao_hk_active = false;
static _Atomic bool      g_ao_hk_drop = false, g_ao_hk_always = false, g_ao_hk_move_q = false;
static _Atomic uintptr_t g_ao_hk_hwnd = 0;

static HHOOK     g_ao_kb_hook = NULL, g_ao_ms_hook = NULL;
static uint64_t  g_ao_swallowed[4];
static bool      g_ao_cls_reg = false;
static AoState   g_ao;
static HgGfx     g_ao_gfx;
static HgSurface g_ao_cvs_surf, g_ao_cap_surf;
#ifdef HEX_WIN_OVERLAY_TEST
static bool g_ao_test_headless = true;
#endif

static uint64_t ao_now_ms(void) { return (uint64_t)(hg_now_sec() * 1000.0); }
static uint32_t ao_read_mods(void) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_ao_test_headless) return 0u;
#endif
    uint32_t m = 0;
    if (GetAsyncKeyState(VK_SHIFT) & 0x8000) m |= AO_MOD_SHIFT;
    if (GetAsyncKeyState(VK_MENU) & 0x8000) m |= AO_MOD_ALT;
    if (GetAsyncKeyState(VK_CONTROL) & 0x8000) m |= AO_MOD_CTRL;
    if ((GetAsyncKeyState(VK_LWIN) | GetAsyncKeyState(VK_RWIN)) & 0x8000) m |= AO_MOD_WIN;
    return m;
}

// ---- Action ring & TSV stroke queue (guarded by g_ao_mu) ----
static void ao_lines_clear_locked(void) {
    AoLine *p = g_ao_lh;
    while (p) { AoLine *nx = p->next; free(p->s); free(p); p = nx; }
    g_ao_lh = g_ao_lt = NULL; g_ao_ln = 0;
}
static void ao_push_line_for(uint64_t seq, char *owned) {
    if (!owned) return;
    size_t len = strlen(owned);
    if (seq == 0 || len == 0) { free(owned); return; }
    AoLine *nd = (AoLine *)malloc(sizeof(*nd));
    if (!nd) { free(owned); return; }
    *nd = (AoLine){ owned, len, NULL };
    AcquireSRWLockExclusive(&g_ao_mu);
    bool keep = (seq == g_ao_open_seq && seq > g_ao_close_seq && !g_ao_terminal && g_ao_ln < AO_MAX_LINES);
    if (keep) { if (g_ao_lt) g_ao_lt->next = nd; else g_ao_lh = nd; g_ao_lt = nd; g_ao_ln++; }
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (!keep) { free(owned); free(nd); }
}
static void ao_ring_push_locked(uint64_t a) {
    if (g_ao_ring_n == AO_RING_CAP) { g_ao_ring_head = (g_ao_ring_head + 1u) % AO_RING_CAP; g_ao_ring_n--; }
    g_ao_ring[(g_ao_ring_head + g_ao_ring_n) % AO_RING_CAP] = a;
    g_ao_ring_n++;
}
static void ao_ring_filter_locked(int mode) { // 0=drop rec(<10), 1=drop dismiss(10), 2=drop result(>=10)
    uint64_t keep[AO_RING_CAP]; uint32_t n = 0;
    for (uint32_t i = 0; i < g_ao_ring_n; i++) {
        uint64_t a = g_ao_ring[(g_ao_ring_head + i) % AO_RING_CAP];
        bool ok = mode == 0 ? (a >= ANNOT_ACT_DISMISS) : (mode == 1 ? (a != ANNOT_ACT_DISMISS) : (a < ANNOT_ACT_DISMISS));
        if (ok) keep[n++] = a;
    }
    for (uint32_t i = 0; i < n; i++) g_ao_ring[i] = keep[i];
    g_ao_ring_head = 0; g_ao_ring_n = n;
}
static bool ao_set_action_for(uint64_t seq, uint64_t a) {
    bool ok = false;
    AcquireSRWLockExclusive(&g_ao_mu);
    if (seq != 0 && seq == g_ao_open_seq && seq > g_ao_close_seq && !g_ao_terminal) {
        if (a == ANNOT_ACT_DONE || a == ANNOT_ACT_CANCEL) {
            g_ao_terminal = true;
            if (a == ANNOT_ACT_CANCEL) ao_lines_clear_locked();
        }
        ao_ring_push_locked(a);
        ok = true;
    }
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (ok) hex_mac_wake_ui();
    return ok;
}
static void ao_push_result_action(uint64_t a) {
    AcquireSRWLockExclusive(&g_ao_mu);
    ao_ring_push_locked(a);
    ReleaseSRWLockExclusive(&g_ao_mu);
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

// ---- Forward declarations & controller helpers ----
static void ao_run_frames(void);
static void ao_arm_deadline(void);
static void ao_present_canvas(uint64_t now_ms);
static void ao_present_capsule(void);
static void ao_relayout_capsule(bool anim);
static void ao_place_capsule(bool anim);
static void ao_set_drop_open(bool open, bool anim);
static void ao_set_always_open(bool open, bool anim);
static void ao_teardown(void);
static void ao_dismiss_result(bool emit);
static void ao_show_result(int kind, const wchar_t *t, const wchar_t *d, const wchar_t *p, const wchar_t *s);

#include "annot_overlay_input_win.h"
#include "annot_overlay_ctrl_win.h"

// ---- Window procedures ----
static bool ao_handle_shared_msg(UINT msg, WPARAM wp, LPARAM lp) {
    switch (msg) {
    case AO_WM_OPEN: {
        AoOpenMsg *m = (AoOpenMsg *)lp;
        if (m) {
            if (!ao_open_on_ui(m->seq, m->x, m->y, m->w, m->h, m->flags)) {
                bool wake = false;
                AcquireSRWLockExclusive(&g_ao_mu);
                if (m->seq == g_ao_open_seq && g_ao_close_seq == m->seq && !g_ao_terminal) {
                    g_ao_terminal = true; ao_ring_push_locked(ANNOT_ACT_CANCEL); wake = true;
                }
                ReleaseSRWLockExclusive(&g_ao_mu);
                if (wake) hex_mac_wake_ui();
            }
            free(m);
        }
        return true;
    }
    case AO_WM_UPD: {
        AoUpdMsg *m = (AoUpdMsg *)lp;
        if (m) { ao_apply_update_on_ui(m->open_seq, m->seq, m->elapsed_ms, m->mic); free(m); }
        return true;
    }
    case AO_WM_HOLD: ao_set_hold_draw(wp != 0); return true;
    case AO_WM_RESULT: {
        AoResMsg *m = (AoResMsg *)lp;
        if (m) { ao_set_result_on_ui(m->kind, m->t, m->d, m->p, m->s); free(m->t); free(m->d); free(m->p); free(m->s); free(m); }
        return true;
    }
    case AO_WM_CLOSE: ao_close_on_ui((uint64_t)wp); return true;
    case AO_WM_ESC: (void)ao_handle_esc(); return true;
    case AO_WM_MODS: ao_update_ptr_draw(); return true;
    case AO_WM_SHIFT_TYPE:
        if (g_ao.rec_active && !g_ao.canvas_only && !g_ao.active) { g_ao.wait_shift_up = true; ao_update_ptr_draw(); }
        return true;
    case AO_WM_PTR_MOVE:
        atomic_store_explicit(&g_ao_hk_move_q, false, memory_order_release);
        ao_ptr_moved();
        return true;
    case AO_WM_PASS_CLICK: {
        POINT pt = { (LONG)(int32_t)(uint32_t)wp, (LONG)(int32_t)(uint32_t)lp };
        ao_emit_passthrough_click(pt);
        return true;
    }
    case AO_WM_OUTSIDE_CLICK: {
        POINT pt = { (LONG)(int32_t)(uint32_t)wp, (LONG)(int32_t)(uint32_t)lp };
        if (g_ao.has_cap && (g_ao.cv.drop_open || g_ao.cv.always_open) && !ao_pt_over_capsule(pt)) {
            ao_set_drop_open(false, true); ao_set_always_open(false, true);
        }
        return true;
    }
    case AO_WM_PK_SHIFT:
        if (g_ao.has_cap && g_ao.cv.drop_open && g_ao.cv.picker.shift_held != (wp != 0)) {
            g_ao.cv.picker.shift_held = (wp != 0); ao_run_frames();
        }
        return true;
    case AO_WM_PK_KEY: ao_handle_picker_vk((UINT)wp, (lp & 1) != 0, (lp & 2) != 0); return true;
    case AO_WM_PK_CHAR: ao_handle_picker_char((wchar_t)wp); return true;
    case AO_WM_THUMB: {
        AoThumbMsg *m = (AoThumbMsg *)lp;
        if (m) {
            if (g_ao.has_cap && m->gen == g_ao.thumb_gen) {
                aw_img_free(&g_ao.cv.thumb);
                g_ao.cv.thumb = m->img; m->img = (AwImg){ 0 };
                g_ao.cv.thumb_slot = g_ao.cv.thumb.px != NULL;
                g_ao.cv.thumb_in.to = g_ao.cv.thumb_slot ? 1.0 : 0.0;
                if (g_ao.cv.thumb_slot) ao_run_frames(); else ao_relayout_capsule(true);
            }
            aw_img_free(&m->img); free(m->path); free(m);
        }
        return true;
    }
    case WM_TIMER:
        if (wp == AO_TMR_FRAME) { ao_frame_at(hg_now_sec()); return true; }
        if (wp == AO_TMR_DEADLINE) {
            g_ao.deadline_at = 0;
            if (g_ao.tmr_hwnd) KillTimer(g_ao.tmr_hwnd, AO_TMR_DEADLINE);
            ao_run_deadlines(ao_now_ms());
            ao_arm_deadline();
            return true;
        }
        return false;
    default: return false;
    }
}
static void ao_on_ncdestroy(HWND hwnd, bool is_cap) {
    RemovePropW(hwnd, L"NonRudeHWND");
    bool owned = false, empty = false;
    AcquireSRWLockExclusive(&g_ao_mu);
    if (is_cap && g_ao_cap_hwnd == hwnd) { g_ao_cap_hwnd = NULL; owned = true; }
    if (!is_cap && g_ao_cvs_hwnd == hwnd) { g_ao_cvs_hwnd = NULL; owned = true; }
    if (owned && !g_ao_cap_hwnd && !g_ao_cvs_hwnd) { g_ao_tid = 0; empty = true; }
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (!owned) return;
    if (g_ao.tmr_hwnd == hwnd) { g_ao.tmr_hwnd = NULL; g_ao.pace = AC_FRAMES_NONE; g_ao.deadline_at = 0; }
    if (is_cap) {
        g_ao.has_cap = g_ao.cap_visible = g_ao.cap_tracking = g_ao.cap_dragging = g_ao.dismissing = g_ao.placed_ok = false;
        g_ao.thumb_gen++; free(g_ao.thumb_path); g_ao.thumb_path = NULL;
        ac_view_free(&g_ao.cv); hg_surf_free(&g_ao_cap_surf);
    } else {
        ao_clear_strokes();
        g_ao.rec_active = g_ao.cvs_visible = g_ao.ptr_armed = g_ao.ptr_laser = g_ao.pen_toggle = g_ao.hold_draw = false;
        if (g_ao.pen_cur) { DestroyCursor(g_ao.pen_cur); g_ao.pen_cur = NULL; g_ao.pen_cur_dpi = 0; }
        hg_surf_free(&g_ao_cvs_surf);
    }
    if (empty) { ao_unhook(); ao_sync_hook_flags(); hg_gfx_free(&g_ao_gfx); g_ao.open_seq = 0; }
    else { ao_sync_hooks(); ao_run_frames(); }
}
static LRESULT CALLBACK ao_cvs_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (ao_handle_shared_msg(msg, wp, lp)) return 0;
    float sc = g_ao.cvs_dpi > 0 ? (g_ao.cvs_dpi / 96.0f) : 1.0f;
    switch (msg) {
    case WM_MOUSEACTIVATE: return MA_NOACTIVATE;
    case WM_NCHITTEST: {
        if (!ao_mouse_drawing()) return HTTRANSPARENT;
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        return hg_pt_in(g_ao.target_rc, pt.x / sc, pt.y / sc) ? HTCLIENT : HTTRANSPARENT;
    }
    case WM_LBUTTONDOWN: {
        HgPt p = { GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc };
        if (ao_mouse_drawing() && hg_pt_in(g_ao.target_rc, p.x, p.y)) {
            SetCapture(hwnd);
            ao_canvas_down(p, (GetKeyState(VK_MENU) & 0x8000) != 0);
        }
        return 0;
    }
    case WM_MOUSEMOVE:
        if (g_ao.active && !g_ao.active_from_ptr) ao_canvas_drag((HgPt){ GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc });
        return 0;
    case WM_LBUTTONUP:
        if (g_ao.active && !g_ao.active_from_ptr) ao_canvas_up((HgPt){ GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc });
        if (GetCapture() == hwnd) ReleaseCapture();
        return 0;
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && g_ao.active && !g_ao.active_from_ptr) ao_end_stroke();
        return 0;
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT && ao_mouse_drawing()) {
            if (!g_ao.pen_cur || fabsf(g_ao.pen_cur_dpi - g_ao.cvs_dpi) > 0.5f) {
                if (g_ao.pen_cur) DestroyCursor(g_ao.pen_cur);
                g_ao.pen_cur = ao_make_pen_cursor(&g_ao_gfx, g_ao.cvs_dpi);
                g_ao.pen_cur_dpi = g_ao.cvs_dpi;
            }
            SetCursor(g_ao.pen_cur ? g_ao.pen_cur : LoadCursorW(NULL, IDC_CROSS));
            return TRUE;
        }
        break;
    case WM_DPICHANGED:
        g_ao.cvs_dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96);
        g_ao.cvs_dirty = true; ao_present_canvas(ao_now_ms());
        return 0;
    case WM_CLOSE: ao_teardown(); return 0;
    case WM_NCDESTROY: ao_on_ncdestroy(hwnd, false); break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}
static LRESULT CALLBACK ao_cap_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (ao_handle_shared_msg(msg, wp, lp)) return 0;
    float sc = g_ao.cap_dpi > 0 ? (g_ao.cap_dpi / 96.0f) : 1.0f;
    switch (msg) {
    case WM_MOUSEACTIVATE: return MA_NOACTIVATE;
    case WM_NCHITTEST: {
        if (!g_ao.has_cap || g_ao.dismissing) return HTTRANSPARENT;
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        return ac_view_hit(&g_ao.cv, g_ao.cap_w_dip, pt.x / sc, pt.y / sc) != AC_HIT_NONE ? HTCLIENT : HTTRANSPARENT;
    }
    case WM_MOUSEMOVE: {
        if (!g_ao.cap_tracking) { TRACKMOUSEEVENT tm = { sizeof(tm), TME_LEAVE, hwnd, 0 }; TrackMouseEvent(&tm); g_ao.cap_tracking = true; }
        POINT ms; GetCursorPos(&ms);
        if (g_ao.cap_dragging) {
            g_ao.cap_x = g_ao.drag_win.x + (ms.x - g_ao.drag_ms.x);
            g_ao.cap_y = g_ao.drag_win.y + (ms.y - g_ao.drag_ms.y);
            SetWindowPos(hwnd, HWND_TOPMOST, g_ao.cap_x, g_ao.cap_y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            g_ao.anchor_x = (float)g_ao.cap_x + g_ao.cap_w_dip * sc * 0.5f;
            g_ao.anchor_top = (float)g_ao.cap_y + AC_PAD_TOP * sc;
            GetWindowRect(hwnd, &g_ao.placed_rc);
            return 0;
        }
        int h = ac_view_hit(&g_ao.cv, g_ao.cap_w_dip, GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc);
        bool ch = ac_view_set_hover(&g_ao.cv, h);
        ao_capsule_pointer(h != AC_HIT_NONE, ms);
        if (ch) ao_run_frames();
        return 0;
    }
    case WM_MOUSELEAVE: {
        g_ao.cap_tracking = false;
        POINT ms = { 0, 0 }; (void)GetCursorPos(&ms);
        bool ch = ac_view_set_hover(&g_ao.cv, AC_HIT_NONE);
        ao_capsule_pointer(false, ms);
        if (ch) ao_run_frames();
        return 0;
    }
    case WM_LBUTTONDOWN: {
        int h = ac_view_hit(&g_ao.cv, g_ao.cap_w_dip, GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc);
        if (h == AC_HIT_PILL_BG) {
            GetCursorPos(&g_ao.drag_ms); g_ao.drag_win = (POINT){ g_ao.cap_x, g_ao.cap_y };
            g_ao.cap_dragging = true; SetCapture(hwnd); return 0;
        }
        if (h != AC_HIT_NONE && h != AC_HIT_DROP_BG && h != AC_HIT_SEARCH) {
            ac_view_set_press(&g_ao.cv, h); SetCapture(hwnd); ao_run_frames();
        }
        return 0;
    }
    case WM_LBUTTONUP: {
        bool was_drag = g_ao.cap_dragging; int was = g_ao.cv.pressed;
        g_ao.cap_dragging = false; ac_view_set_press(&g_ao.cv, AC_HIT_NONE);
        if (GetCapture() == hwnd) ReleaseCapture();
        if (was_drag) { ao_place_capsule(true); ao_run_frames(); return 0; }
        if (was != AC_HIT_NONE) {
            int h = ac_view_hit(&g_ao.cv, g_ao.cap_w_dip, GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc);
            if (h == was) ao_capsule_hit(was, (GetKeyState(VK_SHIFT) & 0x8000) != 0);
            else ao_run_frames();
        }
        return 0;
    }
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (g_ao.cap_dragging || g_ao.cv.pressed != AC_HIT_NONE)) {
            g_ao.cap_dragging = false; ac_view_set_press(&g_ao.cv, AC_HIT_NONE); ao_run_frames();
        }
        return 0;
    case WM_MOUSEWHEEL: {
        int most = g_ao.cv.picker.filt_n - AC_MAX_VISIBLE_ROWS;
        if (!g_ao.cv.drop_open || most <= 0) return 0;
        g_ao.cv.scroll_by += (float)GET_WHEEL_DELTA_WPARAM(wp) / 120.0f;
        int rows = (int)truncf(g_ao.cv.scroll_by);
        if (rows != 0) {
            g_ao.cv.scroll_by -= (float)rows;
            int nx = g_ao.cv.picker.scroll_top - rows;
            nx = nx < 0 ? 0 : (nx > most ? most : nx);
            if (nx != g_ao.cv.picker.scroll_top) { g_ao.cv.picker.scroll_top = nx; ac_fit_sheet(&g_ao.cv); ao_run_frames(); }
            else g_ao.cv.scroll_by = 0.0f;
        }
        return 0;
    }
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) {
            SetCursor(LoadCursorW(NULL, g_ao.cap_dragging ? IDC_SIZEALL : (g_ao.cv.hover ? IDC_HAND : IDC_ARROW)));
            return TRUE;
        }
        break;
    case WM_DPICHANGED:
        g_ao.cap_dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96);
        ao_place_capsule(false); ao_present_capsule();
        return 0;
    case WM_SETTINGCHANGE:
        if (lp && !wcscmp((const wchar_t *)lp, L"ImmersiveColorSet") && g_ao.has_cap) {
            g_ao.cv.dark = hx_win_apps_use_dark_theme(); ao_present_capsule();
        }
        return 0;
    case WM_CLOSE: ao_teardown(); return 0;
    case WM_NCDESTROY: ao_on_ncdestroy(hwnd, true); break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

// ---- Exported C ABI (exact 7 symbols) ----
static HWND ao_remote_target(DWORD *out_tid) {
    HWND h = g_ao_cap_hwnd ? g_ao_cap_hwnd : g_ao_cvs_hwnd;
    *out_tid = g_ao_tid;
    return h;
}
uint64_t hex_mac_annot_overlay_open(double x, double y, double w, double h, uint64_t start_passthrough) {
    if (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h)) return 0;
    AcquireSRWLockExclusive(&g_ao_mu);
    uint64_t seq = ++g_ao_seq;
    g_ao_open_seq = seq; g_ao_terminal = false; g_ao_ring_head = g_ao_ring_n = 0;
    ao_lines_clear_locked();
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (tgt && tid && tid != GetCurrentThreadId()) {
        AoOpenMsg *m = (AoOpenMsg *)calloc(1, sizeof(*m));
        if (!m) return 0;
        *m = (AoOpenMsg){ seq, start_passthrough, x, y, w, h };
        if (!PostMessageW(tgt, AO_WM_OPEN, 0, (LPARAM)m)) { free(m); return 0; }
        return 1u;
    }
    return ao_open_on_ui(seq, x, y, w, h, start_passthrough) ? 1u : 0u;
}
uint64_t hex_mac_annot_overlay_update(uint64_t elapsed_ms, float mic_level) {
    AcquireSRWLockExclusive(&g_ao_mu);
    uint64_t oseq = g_ao_open_seq;
    if (oseq == 0 || oseq <= g_ao_close_seq) { ReleaseSRWLockExclusive(&g_ao_mu); return 0; }
    uint64_t seq = ++g_ao_seq;
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (!tgt) return 0;
    if (tid && tid != GetCurrentThreadId()) {
        AoUpdMsg *m = (AoUpdMsg *)calloc(1, sizeof(*m));
        if (!m) return 0;
        *m = (AoUpdMsg){ oseq, seq, elapsed_ms, mic_level };
        if (!PostMessageW(tgt, AO_WM_UPD, 0, (LPARAM)m)) { free(m); return 0; }
        return 1u;
    }
    ao_apply_update_on_ui(oseq, seq, elapsed_ms, mic_level);
    return (g_ao_cvs_hwnd || g_ao_cap_hwnd) ? 1u : 0u;
}
uint64_t hex_mac_annot_overlay_poll_action(void) {
    uint64_t a = 0;
    AcquireSRWLockExclusive(&g_ao_mu);
    if (g_ao_ring_n > 0) {
        a = g_ao_ring[g_ao_ring_head];
        g_ao_ring_head = (g_ao_ring_head + 1u) % AO_RING_CAP;
        g_ao_ring_n--;
    }
    ReleaseSRWLockExclusive(&g_ao_mu);
    return a;
}
uint64_t hex_mac_annot_overlay_drain_strokes_tsv(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0;
    uint64_t total = 0;
    AcquireSRWLockExclusive(&g_ao_mu);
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
    ReleaseSRWLockExclusive(&g_ao_mu);
    return total;
}
uint64_t hex_mac_annot_overlay_set_hold_draw(uint64_t active) {
    AcquireSRWLockShared(&g_ao_mu);
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockShared(&g_ao_mu);
    if (!tgt) return 1u;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(tgt, AO_WM_HOLD, active != 0 ? 1 : 0, 0); return 1u; }
    ao_set_hold_draw(active != 0);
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
    AcquireSRWLockShared(&g_ao_mu);
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockShared(&g_ao_mu);
    if (kind == 0 && !tgt) { free(t); free(d); free(p); free(s); return 1u; }
    if (tgt && tid && tid != GetCurrentThreadId()) {
        AoResMsg *m = (AoResMsg *)calloc(1, sizeof(*m));
        if (!m) { free(t); free(d); free(p); free(s); return 0; }
        *m = (AoResMsg){ kind, t, d, p, s };
        if (!PostMessageW(tgt, AO_WM_RESULT, 0, (LPARAM)m)) { free(t); free(d); free(p); free(s); free(m); return 0; }
        return 1u;
    }
    ao_set_result_on_ui(kind, t, d, p, s);
    free(t); free(d); free(p); free(s);
    return 1u;
}
uint64_t hex_mac_annot_overlay_close(void) {
    AcquireSRWLockExclusive(&g_ao_mu);
    uint64_t seq = ++g_ao_seq;
    g_ao_close_seq = seq; g_ao_terminal = false;
    ao_ring_filter_locked(0); // purge recording actions (<10), keep result actions (>=10)
    DWORD tid = 0; HWND tgt = ao_remote_target(&tid);
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (!tgt) return 1u;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(tgt, AO_WM_CLOSE, (WPARAM)seq, 0); return 1u; }
    ao_close_on_ui(seq);
    return 1u;
}
