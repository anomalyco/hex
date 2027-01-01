// Scoped low-level keyboard/mouse hooks (non-blocking, HEX_SYNTHETIC_EVENT_TAG skip),
// drawing-mode transitions, stroke lifecycle, and layered canvas/capsule presentation.
#include "annot_overlay_win.h"

// Lock-free flags read by scoped low-level hooks (never acquire hx_ao_mu inside a hook).
static _Atomic bool      g_ao_hk_rec = false, g_ao_hk_cvs_only = false, g_ao_hk_pen = false;
static _Atomic bool      g_ao_hk_hold = false, g_ao_hk_armed = false, g_ao_hk_active = false;
static _Atomic bool      g_ao_hk_drop = false, g_ao_hk_always = false;
static _Atomic uintptr_t g_ao_hk_hwnd = 0;
static bool              g_ao_cls_reg = false;

// ---- Scoped low-level hooks (never block, always skip HEX_SYNTHETIC_EVENT_TAG) ----
void hx_ao_sync_hook_flags(void) {
    HWND tgt = hx_ao_cap_hwnd ? hx_ao_cap_hwnd : hx_ao_cvs_hwnd;
    atomic_store_explicit(&g_ao_hk_hwnd, (uintptr_t)tgt, memory_order_release);
    atomic_store_explicit(&g_ao_hk_rec, hx_ao_state.rec_active, memory_order_release);
    atomic_store_explicit(&g_ao_hk_cvs_only, hx_ao_state.canvas_only, memory_order_release);
    atomic_store_explicit(&g_ao_hk_pen, hx_ao_state.pen_toggle, memory_order_release);
    atomic_store_explicit(&g_ao_hk_hold, hx_ao_state.hold_draw, memory_order_release);
    atomic_store_explicit(&g_ao_hk_armed, hx_ao_state.ptr_armed, memory_order_release);
    atomic_store_explicit(&g_ao_hk_active, hx_ao_state.active != NULL, memory_order_release);
    atomic_store_explicit(&g_ao_hk_drop, hx_ao_state.has_cap && hx_ao_state.cv.drop_open && !hx_ao_state.dismissing, memory_order_release);
    atomic_store_explicit(&g_ao_hk_always, hx_ao_state.has_cap && hx_ao_state.cv.always_open && !hx_ao_state.dismissing, memory_order_release);
}
void hx_ao_unhook(void) {
    if (hx_ao_kb_hook) { UnhookWindowsHookEx(hx_ao_kb_hook); hx_ao_kb_hook = NULL; }
    if (hx_ao_ms_hook) { UnhookWindowsHookEx(hx_ao_ms_hook); hx_ao_ms_hook = NULL; }
    memset(hx_ao_swallowed, 0, sizeof(hx_ao_swallowed));
    atomic_store_explicit(&hx_ao_hk_move_q, false, memory_order_release);
}
static bool ao_is_mod_vk(UINT vk) {
    return vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT ||
           vk == VK_MENU || vk == VK_LMENU || vk == VK_RMENU ||
           vk == VK_CONTROL || vk == VK_LCONTROL || vk == VK_RCONTROL ||
           vk == VK_LWIN || vk == VK_RWIN;
}
LRESULT CALLBACK hx_ao_kb_proc(int code, WPARAM wp, LPARAM lp) {
    if (code != HC_ACTION || !lp) return CallNextHookEx(NULL, code, wp, lp);
    const KBDLLHOOKSTRUCT *k = (const KBDLLHOOKSTRUCT *)lp;
    if (k->dwExtraInfo == (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG || k->vkCode >= 256u)
        return CallNextHookEx(NULL, code, wp, lp);
    HWND h = (HWND)atomic_load_explicit(&g_ao_hk_hwnd, memory_order_acquire);
    bool drop = atomic_load_explicit(&g_ao_hk_drop, memory_order_acquire);
    bool alw = atomic_load_explicit(&g_ao_hk_always, memory_order_acquire);
    bool rec = atomic_load_explicit(&g_ao_hk_rec, memory_order_acquire);
    if (!h || (!drop && !alw && !rec)) return CallNextHookEx(NULL, code, wp, lp);
    UINT vk = k->vkCode; uint64_t bit = 1ULL << (vk & 63u); size_t wi = vk >> 6;
    bool up = (wp == WM_KEYUP || wp == WM_SYSKEYUP);
    bool dn = (wp == WM_KEYDOWN || wp == WM_SYSKEYDOWN);
    if (up) {
        if (drop && (vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT)) PostMessageW(h, AO_WM_PK_SHIFT, 0, 0);
        if (rec && ao_is_mod_vk(vk)) PostMessageW(h, AO_WM_MODS, 0, 0);
        if (hx_ao_swallowed[wi] & bit) { hx_ao_swallowed[wi] &= ~bit; return 1; }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if (!dn) return CallNextHookEx(NULL, code, wp, lp);
    bool alt = (k->flags & LLKHF_ALTDOWN) || (GetAsyncKeyState(VK_MENU) & 0x8000);
    bool win = ((GetAsyncKeyState(VK_LWIN) | GetAsyncKeyState(VK_RWIN)) & 0x8000) != 0;
    bool ctrl = (GetAsyncKeyState(VK_CONTROL) & 0x8000) != 0;
    bool shift = (GetAsyncKeyState(VK_SHIFT) & 0x8000) != 0;
    if (alw && !drop) {
        if (alt && vk == VK_TAB) { PostMessageW(h, AO_WM_PK_KEY, VK_ESCAPE, 0); return CallNextHookEx(NULL, code, wp, lp); }
        if (!alt && !win && !ctrl && (vk == VK_ESCAPE || vk == VK_UP || vk == VK_DOWN || vk == VK_RETURN)) {
            hx_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_PK_KEY, vk, 0); return 1;
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if (drop) {
        if (vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT) { PostMessageW(h, AO_WM_PK_SHIFT, 1, 0); return CallNextHookEx(NULL, code, wp, lp); }
        if (alt && vk == VK_TAB) { PostMessageW(h, AO_WM_PK_KEY, VK_ESCAPE, 0); return CallNextHookEx(NULL, code, wp, lp); }
        if (alt || win) return CallNextHookEx(NULL, code, wp, lp);
        LPARAM mf = (ctrl ? 1 : 0) | (shift ? 2 : 0);
        if (ctrl) {
            if (vk == VK_BACK || (!shift && vk == 'A')) { hx_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_PK_KEY, vk, mf); return 1; }
            return CallNextHookEx(NULL, code, wp, lp);
        }
        if (vk == VK_ESCAPE || vk == VK_UP || vk == VK_DOWN || vk == VK_RETURN || vk == VK_BACK) {
            hx_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_PK_KEY, vk, mf); return 1;
        }
        BYTE ks[256] = { 0 };
        if (shift) ks[VK_SHIFT] = 0x80;
        if (GetKeyState(VK_CAPITAL) & 1) ks[VK_CAPITAL] = 1;
        HWND fg = GetForegroundWindow(); wchar_t out[4] = { 0 };
        if (ToUnicodeEx(vk, k->scanCode, ks, out, 4, 0x4u, GetKeyboardLayout(fg ? GetWindowThreadProcessId(fg, NULL) : 0)) == 1 &&
            out[0] >= 0x20 && out[0] != 0x7F) {
            hx_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_PK_CHAR, (WPARAM)out[0], 0); return 1;
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if (ao_is_mod_vk(vk)) { PostMessageW(h, AO_WM_MODS, 0, 0); return CallNextHookEx(NULL, code, wp, lp); }
    if (vk == VK_ESCAPE && !alt && !win && !ctrl && !shift) {
        if (atomic_load_explicit(&g_ao_hk_cvs_only, memory_order_acquire) ||
            atomic_load_explicit(&g_ao_hk_pen, memory_order_acquire)) {
            hx_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_ESC, 0, 0); return 1;
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if (shift && !atomic_load_explicit(&g_ao_hk_cvs_only, memory_order_acquire) &&
        !atomic_load_explicit(&g_ao_hk_active, memory_order_acquire)) {
        PostMessageW(h, AO_WM_SHIFT_TYPE, 0, 0);
    }
    return CallNextHookEx(NULL, code, wp, lp);
}
LRESULT CALLBACK hx_ao_ms_proc(int code, WPARAM wp, LPARAM lp) {
    if (code == HC_ACTION && lp) {
        const MSLLHOOKSTRUCT *ms = (const MSLLHOOKSTRUCT *)lp;
        if (ms->dwExtraInfo == (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG) return CallNextHookEx(NULL, code, wp, lp);
        HWND h = (HWND)atomic_load_explicit(&g_ao_hk_hwnd, memory_order_acquire);
        if (h) {
            if ((atomic_load_explicit(&g_ao_hk_drop, memory_order_acquire) ||
                 atomic_load_explicit(&g_ao_hk_always, memory_order_acquire)) &&
                (wp == WM_LBUTTONDOWN || wp == WM_RBUTTONDOWN)) {
                PostMessageW(h, AO_WM_OUTSIDE_CLICK, (WPARAM)(uint32_t)ms->pt.x, (LPARAM)(uint32_t)ms->pt.y);
            } else if (atomic_load_explicit(&g_ao_hk_rec, memory_order_acquire) &&
                       !atomic_load_explicit(&g_ao_hk_cvs_only, memory_order_acquire)) {
                if (wp == WM_MOUSEMOVE && atomic_load_explicit(&g_ao_hk_armed, memory_order_acquire)) {
                    if (!atomic_exchange_explicit(&hx_ao_hk_move_q, true, memory_order_acq_rel) &&
                        !PostMessageW(h, AO_WM_PTR_MOVE, 0, 0))
                        atomic_store_explicit(&hx_ao_hk_move_q, false, memory_order_release);
                } else if (wp == WM_LBUTTONDOWN &&
                           !atomic_load_explicit(&g_ao_hk_pen, memory_order_acquire) &&
                           !atomic_load_explicit(&g_ao_hk_hold, memory_order_acquire) &&
                           !atomic_load_explicit(&g_ao_hk_armed, memory_order_acquire)) {
                    PostMessageW(h, AO_WM_PASS_CLICK, (WPARAM)(uint32_t)ms->pt.x, (LPARAM)(uint32_t)ms->pt.y);
                }
            }
        }
    }
    return CallNextHookEx(NULL, code, wp, lp);
}
void hx_ao_sync_hooks(void) {
    hx_ao_sync_hook_flags();
    bool want = (hx_ao_state.rec_active || (hx_ao_state.has_cap && (hx_ao_state.cv.drop_open || hx_ao_state.cv.always_open) && !hx_ao_state.dismissing)) &&
                (hx_ao_cap_hwnd || hx_ao_cvs_hwnd);
    if (!want) { hx_ao_unhook(); return; }
#ifdef HEX_WIN_OVERLAY_TEST
    if (hx_ao_test_headless) return;
#endif
    HINSTANCE hi = GetModuleHandleW(NULL);
    if (!hx_ao_kb_hook) hx_ao_kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, hx_ao_kb_proc, hi, 0);
    if (!hx_ao_ms_hook) hx_ao_ms_hook = SetWindowsHookExW(WH_MOUSE_LL, hx_ao_ms_proc, hi, 0);
}


void hx_ao_reg_classes(void) {
    if (g_ao_cls_reg) return;
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW c1 = { .cbSize = sizeof(c1), .lpfnWndProc = hx_ao_cvs_proc, .hInstance = hi, .lpszClassName = AO_CVS_CLASS };
    WNDCLASSEXW c2 = { .cbSize = sizeof(c2), .lpfnWndProc = hx_ao_cap_proc, .hInstance = hi, .lpszClassName = AO_CAP_CLASS };
    bool ok1 = RegisterClassExW(&c1) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS;
    bool ok2 = RegisterClassExW(&c2) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS;
    if (ok1 && ok2) g_ao_cls_reg = true;
}
void hx_ao_clear_strokes(void) {
    ao_stroke_free(hx_ao_state.active); hx_ao_state.active = NULL; hx_ao_state.active_from_ptr = false;
    for (size_t i = 0; i < hx_ao_state.stroke_n; i++) ao_stroke_free(hx_ao_state.strokes[i]);
    free(hx_ao_state.strokes); hx_ao_state.strokes = NULL; hx_ao_state.stroke_n = hx_ao_state.stroke_cap = 0;
    hx_ao_state.cvs_dirty = true;
}
bool hx_ao_mouse_drawing(void) {
    return hx_ao_state.rec_active && (hx_ao_state.canvas_only ? !hx_ao_state.passthrough : hx_ao_state.pen_toggle);
}
static HgPt ao_screen_to_canvas(POINT pt) {
    float sc = hx_ao_state.cvs_dpi > 0 ? (hx_ao_state.cvs_dpi / 96.0f) : 1.0f;
    return (HgPt){ (float)(pt.x - hx_ao_state.screen_rc.left) / sc, (float)(pt.y - hx_ao_state.screen_rc.top) / sc };
}
bool hx_ao_pt_over_capsule(POINT pt) {
    if (!hx_ao_state.has_cap || !hx_ao_cap_hwnd || hx_ao_state.dismissing) return false;
    float sc = hx_ao_state.cap_dpi > 0 ? (hx_ao_state.cap_dpi / 96.0f) : 1.0f;
    POINT lp = pt; ScreenToClient(hx_ao_cap_hwnd, &lp);
    return ac_view_hit(&hx_ao_state.cv, hx_ao_state.cap_w_dip, lp.x / sc, lp.y / sc) != AC_HIT_NONE;
}
void hx_ao_sync_pen(void) {
    if (!hx_ao_state.has_cap) return;
    AcPenState s = { 0 };
    if (hx_ao_state.rec_active && !hx_ao_state.canvas_only)
        s = ao_pen_state(hx_ao_read_mods(), hx_ao_state.pen_toggle, hx_ao_state.hold_draw, hx_ao_state.wait_shift_up,
                         hx_ao_state.active != NULL, hx_ao_state.active && hx_ao_state.active->laser);
    AcPen was = hx_ao_state.cv.pen;
    ac_pen_aim(&hx_ao_state.cv.pen, s);
    if (was.on.to != hx_ao_state.cv.pen.on.to || was.depth.to != hx_ao_state.cv.pen.depth.to || was.laser.to != hx_ao_state.cv.pen.laser.to)
        hx_ao_run_frames();
}
void hx_ao_apply_mouse_mode(void) {
    if (!hx_ao_cvs_hwnd) return;
    bool md = hx_ao_mouse_drawing();
    LONG_PTR ex = GetWindowLongPtrW(hx_ao_cvs_hwnd, GWL_EXSTYLE);
    LONG_PTR nx = md ? (ex & ~(LONG_PTR)WS_EX_TRANSPARENT) : (ex | (LONG_PTR)WS_EX_TRANSPARENT);
    if (nx != ex) {
        SetWindowLongPtrW(hx_ao_cvs_hwnd, GWL_EXSTYLE, nx);
        SetWindowPos(hx_ao_cvs_hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        if (hx_ao_cap_hwnd) SetWindowPos(hx_ao_cap_hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    hx_ao_state.cvs_dirty = true;
    hx_ao_present_canvas(hx_ao_now_ms());
}
static void ao_begin_stroke(HgPt p, bool from_ptr, bool laser) {
    uint64_t now = hx_ao_now_ms(), t = now > hx_ao_state.cap_start ? (now - hx_ao_state.cap_start) : 0u;
    AoStroke *s = (AoStroke *)calloc(1, sizeof(*s));
    if (!s) return;
    s->t0 = s->t1 = t; s->laser = laser;
    if (!ao_stroke_push(s, p, t)) { ao_stroke_free(s); return; }
    hx_ao_state.active = s; hx_ao_state.active_from_ptr = from_ptr; hx_ao_state.cvs_dirty = true;
    hx_ao_sync_hook_flags(); hx_ao_sync_pen(); hx_ao_run_frames();
}
static void ao_add_point(HgPt p) {
    AoStroke *s = hx_ao_state.active;
    if (!s || s->n == 0) return;
    uint64_t now = hx_ao_now_ms(), t = now > hx_ao_state.cap_start ? (now - hx_ao_state.cap_start) : 0u;
    s->t1 = t;
    HgPt last = s->pts[s->n - 1];
    if (hypotf(p.x - last.x, p.y - last.y) < AO_MIN_STEP) return;
    if (ao_stroke_push(s, p, t)) hx_ao_state.cvs_dirty = true;
}
void hx_ao_end_stroke(void) {
    AoStroke *s = hx_ao_state.active;
    if (!s) return;
    hx_ao_state.active = NULL; hx_ao_state.active_from_ptr = false;
    uint64_t now = hx_ao_now_ms(), t = now > hx_ao_state.cap_start ? (now - hx_ao_state.cap_start) : 0u;
    if (s->t1 < t) s->t1 = t;
    hx_ao_push_line_for(hx_ao_state.open_seq, ao_serialize_stroke(s, hx_ao_state.target_rc, hx_ao_state.target_fw, hx_ao_state.target_fh));
    s->lift_at = now;
    if (hx_ao_state.stroke_n == hx_ao_state.stroke_cap) {
        size_t nc = hx_ao_state.stroke_cap ? hx_ao_state.stroke_cap * 2u : 16u;
        AoStroke **ns = (AoStroke **)realloc(hx_ao_state.strokes, nc * sizeof(*ns));
        if (ns) { hx_ao_state.strokes = ns; hx_ao_state.stroke_cap = nc; }
    }
    if (hx_ao_state.stroke_n < hx_ao_state.stroke_cap) hx_ao_state.strokes[hx_ao_state.stroke_n++] = s;
    else ao_stroke_free(s);
    hx_ao_state.cvs_dirty = true;
    hx_ao_sync_hook_flags(); hx_ao_sync_pen(); hx_ao_run_frames();
}
void hx_ao_canvas_down(HgPt p, bool laser) {
    if (!hx_ao_mouse_drawing() || !hg_pt_in(hx_ao_state.target_rc, p.x, p.y)) return;
    if (hx_ao_state.active) hx_ao_end_stroke();
    ao_begin_stroke(p, false, laser);
}
void hx_ao_canvas_drag(HgPt p) {
    if (!hx_ao_state.active || hx_ao_state.active_from_ptr) return;
    if (!hg_pt_in(hx_ao_state.target_rc, p.x, p.y)) { hx_ao_end_stroke(); return; }
    ao_add_point(p);
}
void hx_ao_canvas_up(HgPt p) {
    if (!hx_ao_state.active || hx_ao_state.active_from_ptr) return;
    if (hg_pt_in(hx_ao_state.target_rc, p.x, p.y)) ao_add_point(p);
    hx_ao_end_stroke();
}
void hx_ao_ptr_moved(void) {
    if (!hx_ao_state.ptr_armed || !hx_ao_cvs_hwnd) return;
    POINT ms = { 0, 0 }; if (!GetCursorPos(&ms)) return;
    HgPt p = ao_screen_to_canvas(ms);
    if (p.x == hx_ao_state.ptr_pos.x && p.y == hx_ao_state.ptr_pos.y && (hx_ao_state.active || hx_ao_state.ptr_has_anchor)) return;
    hx_ao_state.ptr_pos = p;
    hx_ao_state.ptr_in = hg_pt_in(hx_ao_state.target_rc, p.x, p.y);
    hx_ao_state.cvs_dirty = true;
    if (!hx_ao_state.ptr_in) {
        if (hx_ao_state.active && hx_ao_state.active_from_ptr) hx_ao_end_stroke();
        hx_ao_state.ptr_has_anchor = false; return;
    }
    if (hx_ao_state.active) { if (hx_ao_state.active_from_ptr) ao_add_point(p); return; }
    if (!hx_ao_state.ptr_has_anchor) { hx_ao_state.ptr_anchor = p; hx_ao_state.ptr_has_anchor = true; return; }
    if (hypotf(p.x - hx_ao_state.ptr_anchor.x, p.y - hx_ao_state.ptr_anchor.y) >= AO_START_MOVE) {
        ao_begin_stroke(hx_ao_state.ptr_anchor, true, hx_ao_state.ptr_laser);
        ao_add_point(p);
    }
}
void hx_ao_update_ptr_draw(void) {
    bool want = false, want_laser = false;
    if (hx_ao_state.rec_active && !hx_ao_state.canvas_only) {
        uint32_t m = hx_ao_read_mods();
        if (!(m & AO_MOD_SHIFT)) hx_ao_state.wait_shift_up = false;
        else if (m & (AO_MOD_CTRL | AO_MOD_WIN)) hx_ao_state.wait_shift_up = true;
        AcPenState s = ao_pen_state(m, hx_ao_state.pen_toggle, hx_ao_state.hold_draw, hx_ao_state.wait_shift_up, false, false);
        want = !s.locked && s.held;
        want_laser = want && s.laser;
    }
    if (want && hx_ao_state.ptr_armed && hx_ao_state.ptr_laser != want_laser) {
        if (hx_ao_state.active && hx_ao_state.active_from_ptr) hx_ao_end_stroke();
        hx_ao_state.ptr_laser = want_laser; hx_ao_state.ptr_has_anchor = false;
    } else if (want && !hx_ao_state.ptr_armed) {
        hx_ao_state.ptr_armed = true; hx_ao_state.ptr_laser = want_laser; hx_ao_state.ptr_has_anchor = false;
        hx_ao_sync_hook_flags(); hx_ao_run_frames(); hx_ao_ptr_moved();
    } else if (!want && hx_ao_state.ptr_armed) {
        if (hx_ao_state.active && hx_ao_state.active_from_ptr) hx_ao_end_stroke();
        hx_ao_state.ptr_armed = hx_ao_state.ptr_laser = hx_ao_state.ptr_has_anchor = false;
        hx_ao_state.cvs_dirty = true;
    }
    hx_ao_sync_hook_flags();
    hx_ao_sync_pen();
}
void hx_ao_set_pen(bool on, bool notify) {
    if (hx_ao_state.canvas_only || !hx_ao_state.rec_active || hx_ao_state.pen_toggle == on) return;
    if (hx_ao_state.active && !hx_ao_state.active_from_ptr) hx_ao_end_stroke();
    if (!on && hx_ao_cvs_hwnd && GetCapture() == hx_ao_cvs_hwnd) ReleaseCapture();
    hx_ao_state.pen_toggle = on;
    hx_ao_apply_mouse_mode();
    if (notify) (void)hx_ao_set_action_for(hx_ao_state.open_seq, ANNOT_ACT_PEN);
    hx_ao_update_ptr_draw();
}
void hx_ao_set_hold_draw(bool on) {
    if (!hx_ao_state.rec_active || hx_ao_state.canvas_only) { hx_ao_state.hold_draw = false; hx_ao_sync_hook_flags(); return; }
    if (hx_ao_state.hold_draw == on) return;
    hx_ao_state.hold_draw = on; hx_ao_state.wait_shift_up = true;
    hx_ao_update_ptr_draw();
}
bool hx_ao_handle_esc(void) {
    if (hx_ao_state.canvas_only) return hx_ao_set_action_for(hx_ao_state.open_seq, ANNOT_ACT_CANCEL);
    if (hx_ao_state.pen_toggle) { hx_ao_set_pen(false, true); return true; }
    if (hx_ao_state.has_cap && hx_ao_state.cv.drop_open) { hx_ao_set_drop_open(false, true); return true; }
    if (hx_ao_state.has_cap && hx_ao_state.cv.always_open) { hx_ao_set_always_open(false, true); return true; }
    return false;
}
void hx_ao_emit_passthrough_click(POINT pt) {
    if (hx_ao_state.canvas_only || !hx_ao_state.rec_active || hx_ao_state.pen_toggle || hx_ao_state.hold_draw || hx_ao_state.ptr_armed) return;
    if (hx_ao_pt_over_capsule(pt)) return;
    HgPt p = ao_screen_to_canvas(pt);
    if (!hg_pt_in(hx_ao_state.target_rc, p.x, p.y)) return;
    uint64_t now = hx_ao_now_ms(), t = now > hx_ao_state.cap_start ? (now - hx_ao_state.cap_start) : 0u;
    hx_ao_push_line_for(hx_ao_state.open_seq, ao_serialize_click(t, hx_ao_state.target_rc, hx_ao_state.target_fw, hx_ao_state.target_fh, p));
}

// ---- Canvas & capsule rendering ----
void hx_ao_draw_canvas_scene(HgGfx *g, float w_dip, float h_dip, uint64_t now_ms) {
    // UpdateLayeredWindow passes clicks through alpha==0 pixels; 1/255 catches input in drawing mode.
    if (hx_ao_mouse_drawing()) hg_fill_rect(g, hx_ao_state.target_rc, (HgColor){ 0, 0, 0, 1.0f / 255.0f });
    if (!hx_ao_state.canvas_only) {
        float ga = ao_glow_alpha(now_ms > hx_ao_state.opened_at ? now_ms - hx_ao_state.opened_at : 0u);
        if (ga > 0.002f) ao_draw_glow(g, w_dip, h_dip, ga);
    }
    uint64_t rel = now_ms > hx_ao_state.cap_start ? (now_ms - hx_ao_state.cap_start) : 0u;
    for (size_t i = 0; i < hx_ao_state.stroke_n; i++) {
        const AoStroke *s = hx_ao_state.strokes[i];
        if (s->laser) ao_draw_laser(g, s, rel);
        else ao_draw_ink(g, s, ao_stroke_alpha(s, now_ms, hx_ao_state.canvas_only));
    }
    if (hx_ao_state.active) {
        if (hx_ao_state.active->laser) ao_draw_laser(g, hx_ao_state.active, rel);
        else ao_draw_ink(g, hx_ao_state.active, 1.0f);
    }
    if (hx_ao_state.ptr_armed && hx_ao_state.ptr_in) ao_draw_pointer(g, hx_ao_state.ptr_pos);
}
void hx_ao_present_canvas(uint64_t now_ms) {
    if (!hx_ao_cvs_hwnd || !hx_ao_state.cvs_dirty) return;
    hx_ao_state.cvs_dirty = false;
#ifdef HEX_WIN_OVERLAY_TEST
    if (hx_ao_test_headless) return;
#endif
    int pw = hx_ao_state.screen_rc.right - hx_ao_state.screen_rc.left, ph = hx_ao_state.screen_rc.bottom - hx_ao_state.screen_rc.top;
    float sc = hx_ao_state.cvs_dpi / 96.0f;
    if (hg_surf_ensure(&hx_ao_cvs_surf, pw, ph) && hg_gfx_begin(&hx_ao_gfx, &hx_ao_cvs_surf, hx_ao_state.cvs_dpi)) {
        hx_ao_draw_canvas_scene(&hx_ao_gfx, (float)pw / sc, (float)ph / sc, now_ms);
        if (hg_gfx_end(&hx_ao_gfx))
            hg_surf_present_layered(hx_ao_cvs_hwnd, &hx_ao_cvs_surf, hx_ao_state.screen_rc.left, hx_ao_state.screen_rc.top, 255);
    }
}
void hx_ao_present_capsule(void) {
    if (!hx_ao_cap_hwnd || !hx_ao_state.has_cap) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (hx_ao_test_headless) return;
#endif
    float sc = hx_ao_state.cap_dpi / 96.0f;
    int pw = (int)lroundf(hx_ao_state.cap_w_dip * sc), ph = (int)lroundf(hx_ao_state.cap_h_dip * sc);
    if (hg_surf_ensure(&hx_ao_cap_surf, pw, ph) && hg_gfx_begin(&hx_ao_gfx, &hx_ao_cap_surf, hx_ao_state.cap_dpi)) {
        hx_ac_view_draw(&hx_ao_state.cv, &hx_ao_gfx, hx_ao_state.cap_w_dip, hx_ao_state.cap_h_dip, hx_ao_state.cap_dpi, true);
        if (hg_gfx_end(&hx_ao_gfx))
            hg_surf_present_layered(hx_ao_cap_hwnd, &hx_ao_cap_surf, hx_ao_state.cap_x, hx_ao_state.cap_y, 255);
    }
}
