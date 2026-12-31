// Included exclusively by annot_overlay_win.c.
// Scoped low-level keyboard/mouse hooks (non-blocking, HEX_SYNTHETIC_EVENT_TAG skip),
// drawing-mode transitions, stroke lifecycle, and layered canvas/capsule presentation.
#ifndef HEX_ANNOT_OVERLAY_INPUT_WIN_H
#define HEX_ANNOT_OVERLAY_INPUT_WIN_H

// ---- Scoped low-level hooks (never block, always skip HEX_SYNTHETIC_EVENT_TAG) ----
static void ao_sync_hook_flags(void) {
    HWND tgt = g_ao_cap_hwnd ? g_ao_cap_hwnd : g_ao_cvs_hwnd;
    atomic_store_explicit(&g_ao_hk_hwnd, (uintptr_t)tgt, memory_order_release);
    atomic_store_explicit(&g_ao_hk_rec, g_ao.rec_active, memory_order_release);
    atomic_store_explicit(&g_ao_hk_cvs_only, g_ao.canvas_only, memory_order_release);
    atomic_store_explicit(&g_ao_hk_pen, g_ao.pen_toggle, memory_order_release);
    atomic_store_explicit(&g_ao_hk_hold, g_ao.hold_draw, memory_order_release);
    atomic_store_explicit(&g_ao_hk_armed, g_ao.ptr_armed, memory_order_release);
    atomic_store_explicit(&g_ao_hk_active, g_ao.active != NULL, memory_order_release);
    atomic_store_explicit(&g_ao_hk_drop, g_ao.has_cap && g_ao.cv.drop_open && !g_ao.dismissing, memory_order_release);
    atomic_store_explicit(&g_ao_hk_always, g_ao.has_cap && g_ao.cv.always_open && !g_ao.dismissing, memory_order_release);
}
static void ao_unhook(void) {
    if (g_ao_kb_hook) { UnhookWindowsHookEx(g_ao_kb_hook); g_ao_kb_hook = NULL; }
    if (g_ao_ms_hook) { UnhookWindowsHookEx(g_ao_ms_hook); g_ao_ms_hook = NULL; }
    memset(g_ao_swallowed, 0, sizeof(g_ao_swallowed));
    atomic_store_explicit(&g_ao_hk_move_q, false, memory_order_release);
}
static bool ao_is_mod_vk(UINT vk) {
    return vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT ||
           vk == VK_MENU || vk == VK_LMENU || vk == VK_RMENU ||
           vk == VK_CONTROL || vk == VK_LCONTROL || vk == VK_RCONTROL ||
           vk == VK_LWIN || vk == VK_RWIN;
}
static LRESULT CALLBACK ao_kb_proc(int code, WPARAM wp, LPARAM lp) {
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
        if (g_ao_swallowed[wi] & bit) { g_ao_swallowed[wi] &= ~bit; return 1; }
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
            g_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_PK_KEY, vk, 0); return 1;
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if (drop) {
        if (vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT) { PostMessageW(h, AO_WM_PK_SHIFT, 1, 0); return CallNextHookEx(NULL, code, wp, lp); }
        if (alt && vk == VK_TAB) { PostMessageW(h, AO_WM_PK_KEY, VK_ESCAPE, 0); return CallNextHookEx(NULL, code, wp, lp); }
        if (alt || win) return CallNextHookEx(NULL, code, wp, lp);
        LPARAM mf = (ctrl ? 1 : 0) | (shift ? 2 : 0);
        if (ctrl) {
            if (vk == VK_BACK || (!shift && vk == 'A')) { g_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_PK_KEY, vk, mf); return 1; }
            return CallNextHookEx(NULL, code, wp, lp);
        }
        if (vk == VK_ESCAPE || vk == VK_UP || vk == VK_DOWN || vk == VK_RETURN || vk == VK_BACK) {
            g_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_PK_KEY, vk, mf); return 1;
        }
        BYTE ks[256] = { 0 };
        if (shift) ks[VK_SHIFT] = 0x80;
        if (GetKeyState(VK_CAPITAL) & 1) ks[VK_CAPITAL] = 1;
        HWND fg = GetForegroundWindow(); wchar_t out[4] = { 0 };
        if (ToUnicodeEx(vk, k->scanCode, ks, out, 4, 0x4u, GetKeyboardLayout(fg ? GetWindowThreadProcessId(fg, NULL) : 0)) == 1 &&
            out[0] >= 0x20 && out[0] != 0x7F) {
            g_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_PK_CHAR, (WPARAM)out[0], 0); return 1;
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if (ao_is_mod_vk(vk)) { PostMessageW(h, AO_WM_MODS, 0, 0); return CallNextHookEx(NULL, code, wp, lp); }
    if (vk == VK_ESCAPE && !alt && !win && !ctrl && !shift) {
        if (atomic_load_explicit(&g_ao_hk_cvs_only, memory_order_acquire) ||
            atomic_load_explicit(&g_ao_hk_pen, memory_order_acquire)) {
            g_ao_swallowed[wi] |= bit; PostMessageW(h, AO_WM_ESC, 0, 0); return 1;
        }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if (shift && !atomic_load_explicit(&g_ao_hk_cvs_only, memory_order_acquire) &&
        !atomic_load_explicit(&g_ao_hk_active, memory_order_acquire)) {
        PostMessageW(h, AO_WM_SHIFT_TYPE, 0, 0);
    }
    return CallNextHookEx(NULL, code, wp, lp);
}
static LRESULT CALLBACK ao_ms_proc(int code, WPARAM wp, LPARAM lp) {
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
                    if (!atomic_exchange_explicit(&g_ao_hk_move_q, true, memory_order_acq_rel) &&
                        !PostMessageW(h, AO_WM_PTR_MOVE, 0, 0))
                        atomic_store_explicit(&g_ao_hk_move_q, false, memory_order_release);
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
static void ao_sync_hooks(void) {
    ao_sync_hook_flags();
    bool want = (g_ao.rec_active || (g_ao.has_cap && (g_ao.cv.drop_open || g_ao.cv.always_open) && !g_ao.dismissing)) &&
                (g_ao_cap_hwnd || g_ao_cvs_hwnd);
    if (!want) { ao_unhook(); return; }
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_ao_test_headless) return;
#endif
    HINSTANCE hi = GetModuleHandleW(NULL);
    if (!g_ao_kb_hook) g_ao_kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, ao_kb_proc, hi, 0);
    if (!g_ao_ms_hook) g_ao_ms_hook = SetWindowsHookExW(WH_MOUSE_LL, ao_ms_proc, hi, 0);
}


static LRESULT CALLBACK ao_cvs_proc(HWND, UINT, WPARAM, LPARAM);
static LRESULT CALLBACK ao_cap_proc(HWND, UINT, WPARAM, LPARAM);

static void ao_reg_classes(void) {
    if (g_ao_cls_reg) return;
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW c1 = { .cbSize = sizeof(c1), .lpfnWndProc = ao_cvs_proc, .hInstance = hi, .lpszClassName = AO_CVS_CLASS };
    WNDCLASSEXW c2 = { .cbSize = sizeof(c2), .lpfnWndProc = ao_cap_proc, .hInstance = hi, .lpszClassName = AO_CAP_CLASS };
    bool ok1 = RegisterClassExW(&c1) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS;
    bool ok2 = RegisterClassExW(&c2) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS;
    if (ok1 && ok2) g_ao_cls_reg = true;
}
static void ao_clear_strokes(void) {
    ao_stroke_free(g_ao.active); g_ao.active = NULL; g_ao.active_from_ptr = false;
    for (size_t i = 0; i < g_ao.stroke_n; i++) ao_stroke_free(g_ao.strokes[i]);
    free(g_ao.strokes); g_ao.strokes = NULL; g_ao.stroke_n = g_ao.stroke_cap = 0;
    g_ao.cvs_dirty = true;
}
static bool ao_mouse_drawing(void) {
    return g_ao.rec_active && (g_ao.canvas_only ? !g_ao.passthrough : g_ao.pen_toggle);
}
static HgPt ao_screen_to_canvas(POINT pt) {
    float sc = g_ao.cvs_dpi > 0 ? (g_ao.cvs_dpi / 96.0f) : 1.0f;
    return (HgPt){ (float)(pt.x - g_ao.screen_rc.left) / sc, (float)(pt.y - g_ao.screen_rc.top) / sc };
}
static bool ao_pt_over_capsule(POINT pt) {
    if (!g_ao.has_cap || !g_ao_cap_hwnd || g_ao.dismissing) return false;
    float sc = g_ao.cap_dpi > 0 ? (g_ao.cap_dpi / 96.0f) : 1.0f;
    POINT lp = pt; ScreenToClient(g_ao_cap_hwnd, &lp);
    return ac_view_hit(&g_ao.cv, g_ao.cap_w_dip, lp.x / sc, lp.y / sc) != AC_HIT_NONE;
}
static void ao_sync_pen(void) {
    if (!g_ao.has_cap) return;
    AcPenState s = { 0 };
    if (g_ao.rec_active && !g_ao.canvas_only)
        s = ao_pen_state(ao_read_mods(), g_ao.pen_toggle, g_ao.hold_draw, g_ao.wait_shift_up,
                         g_ao.active != NULL, g_ao.active && g_ao.active->laser);
    AcPen was = g_ao.cv.pen;
    ac_pen_aim(&g_ao.cv.pen, s);
    if (was.on.to != g_ao.cv.pen.on.to || was.depth.to != g_ao.cv.pen.depth.to || was.laser.to != g_ao.cv.pen.laser.to)
        ao_run_frames();
}
static void ao_apply_mouse_mode(void) {
    if (!g_ao_cvs_hwnd) return;
    bool md = ao_mouse_drawing();
    LONG_PTR ex = GetWindowLongPtrW(g_ao_cvs_hwnd, GWL_EXSTYLE);
    LONG_PTR nx = md ? (ex & ~(LONG_PTR)WS_EX_TRANSPARENT) : (ex | (LONG_PTR)WS_EX_TRANSPARENT);
    if (nx != ex) {
        SetWindowLongPtrW(g_ao_cvs_hwnd, GWL_EXSTYLE, nx);
        SetWindowPos(g_ao_cvs_hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        if (g_ao_cap_hwnd) SetWindowPos(g_ao_cap_hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    g_ao.cvs_dirty = true;
    ao_present_canvas(ao_now_ms());
}
static void ao_begin_stroke(HgPt p, bool from_ptr, bool laser) {
    uint64_t now = ao_now_ms(), t = now > g_ao.cap_start ? (now - g_ao.cap_start) : 0u;
    AoStroke *s = (AoStroke *)calloc(1, sizeof(*s));
    if (!s) return;
    s->t0 = s->t1 = t; s->laser = laser;
    if (!ao_stroke_push(s, p, t)) { ao_stroke_free(s); return; }
    g_ao.active = s; g_ao.active_from_ptr = from_ptr; g_ao.cvs_dirty = true;
    ao_sync_hook_flags(); ao_sync_pen(); ao_run_frames();
}
static void ao_add_point(HgPt p) {
    AoStroke *s = g_ao.active;
    if (!s || s->n == 0) return;
    uint64_t now = ao_now_ms(), t = now > g_ao.cap_start ? (now - g_ao.cap_start) : 0u;
    s->t1 = t;
    HgPt last = s->pts[s->n - 1];
    if (hypotf(p.x - last.x, p.y - last.y) < AO_MIN_STEP) return;
    if (ao_stroke_push(s, p, t)) g_ao.cvs_dirty = true;
}
static void ao_end_stroke(void) {
    AoStroke *s = g_ao.active;
    if (!s) return;
    g_ao.active = NULL; g_ao.active_from_ptr = false;
    uint64_t now = ao_now_ms(), t = now > g_ao.cap_start ? (now - g_ao.cap_start) : 0u;
    if (s->t1 < t) s->t1 = t;
    ao_push_line_for(g_ao.open_seq, ao_serialize_stroke(s, g_ao.target_rc, g_ao.target_fw, g_ao.target_fh));
    s->lift_at = now;
    if (g_ao.stroke_n == g_ao.stroke_cap) {
        size_t nc = g_ao.stroke_cap ? g_ao.stroke_cap * 2u : 16u;
        AoStroke **ns = (AoStroke **)realloc(g_ao.strokes, nc * sizeof(*ns));
        if (ns) { g_ao.strokes = ns; g_ao.stroke_cap = nc; }
    }
    if (g_ao.stroke_n < g_ao.stroke_cap) g_ao.strokes[g_ao.stroke_n++] = s;
    else ao_stroke_free(s);
    g_ao.cvs_dirty = true;
    ao_sync_hook_flags(); ao_sync_pen(); ao_run_frames();
}
static void ao_canvas_down(HgPt p, bool laser) {
    if (!ao_mouse_drawing() || !hg_pt_in(g_ao.target_rc, p.x, p.y)) return;
    if (g_ao.active) ao_end_stroke();
    ao_begin_stroke(p, false, laser);
}
static void ao_canvas_drag(HgPt p) {
    if (!g_ao.active || g_ao.active_from_ptr) return;
    if (!hg_pt_in(g_ao.target_rc, p.x, p.y)) { ao_end_stroke(); return; }
    ao_add_point(p);
}
static void ao_canvas_up(HgPt p) {
    if (!g_ao.active || g_ao.active_from_ptr) return;
    if (hg_pt_in(g_ao.target_rc, p.x, p.y)) ao_add_point(p);
    ao_end_stroke();
}
static void ao_ptr_moved(void) {
    if (!g_ao.ptr_armed || !g_ao_cvs_hwnd) return;
    POINT ms = { 0, 0 }; if (!GetCursorPos(&ms)) return;
    HgPt p = ao_screen_to_canvas(ms);
    if (p.x == g_ao.ptr_pos.x && p.y == g_ao.ptr_pos.y && (g_ao.active || g_ao.ptr_has_anchor)) return;
    g_ao.ptr_pos = p;
    g_ao.ptr_in = hg_pt_in(g_ao.target_rc, p.x, p.y);
    g_ao.cvs_dirty = true;
    if (!g_ao.ptr_in) {
        if (g_ao.active && g_ao.active_from_ptr) ao_end_stroke();
        g_ao.ptr_has_anchor = false; return;
    }
    if (g_ao.active) { if (g_ao.active_from_ptr) ao_add_point(p); return; }
    if (!g_ao.ptr_has_anchor) { g_ao.ptr_anchor = p; g_ao.ptr_has_anchor = true; return; }
    if (hypotf(p.x - g_ao.ptr_anchor.x, p.y - g_ao.ptr_anchor.y) >= AO_START_MOVE) {
        ao_begin_stroke(g_ao.ptr_anchor, true, g_ao.ptr_laser);
        ao_add_point(p);
    }
}
static void ao_update_ptr_draw(void) {
    bool want = false, want_laser = false;
    if (g_ao.rec_active && !g_ao.canvas_only) {
        uint32_t m = ao_read_mods();
        if (!(m & AO_MOD_SHIFT)) g_ao.wait_shift_up = false;
        else if (m & (AO_MOD_CTRL | AO_MOD_WIN)) g_ao.wait_shift_up = true;
        AcPenState s = ao_pen_state(m, g_ao.pen_toggle, g_ao.hold_draw, g_ao.wait_shift_up, false, false);
        want = !s.locked && s.held;
        want_laser = want && s.laser;
    }
    if (want && g_ao.ptr_armed && g_ao.ptr_laser != want_laser) {
        if (g_ao.active && g_ao.active_from_ptr) ao_end_stroke();
        g_ao.ptr_laser = want_laser; g_ao.ptr_has_anchor = false;
    } else if (want && !g_ao.ptr_armed) {
        g_ao.ptr_armed = true; g_ao.ptr_laser = want_laser; g_ao.ptr_has_anchor = false;
        ao_sync_hook_flags(); ao_run_frames(); ao_ptr_moved();
    } else if (!want && g_ao.ptr_armed) {
        if (g_ao.active && g_ao.active_from_ptr) ao_end_stroke();
        g_ao.ptr_armed = g_ao.ptr_laser = g_ao.ptr_has_anchor = false;
        g_ao.cvs_dirty = true;
    }
    ao_sync_hook_flags();
    ao_sync_pen();
}
static void ao_set_pen(bool on, bool notify) {
    if (g_ao.canvas_only || !g_ao.rec_active || g_ao.pen_toggle == on) return;
    if (g_ao.active && !g_ao.active_from_ptr) ao_end_stroke();
    if (!on && g_ao_cvs_hwnd && GetCapture() == g_ao_cvs_hwnd) ReleaseCapture();
    g_ao.pen_toggle = on;
    ao_apply_mouse_mode();
    if (notify) (void)ao_set_action_for(g_ao.open_seq, ANNOT_ACT_PEN);
    ao_update_ptr_draw();
}
static void ao_set_hold_draw(bool on) {
    if (!g_ao.rec_active || g_ao.canvas_only) { g_ao.hold_draw = false; ao_sync_hook_flags(); return; }
    if (g_ao.hold_draw == on) return;
    g_ao.hold_draw = on; g_ao.wait_shift_up = true;
    ao_update_ptr_draw();
}
static bool ao_handle_esc(void) {
    if (g_ao.canvas_only) return ao_set_action_for(g_ao.open_seq, ANNOT_ACT_CANCEL);
    if (g_ao.pen_toggle) { ao_set_pen(false, true); return true; }
    if (g_ao.has_cap && g_ao.cv.drop_open) { ao_set_drop_open(false, true); return true; }
    if (g_ao.has_cap && g_ao.cv.always_open) { ao_set_always_open(false, true); return true; }
    return false;
}
static void ao_emit_passthrough_click(POINT pt) {
    if (g_ao.canvas_only || !g_ao.rec_active || g_ao.pen_toggle || g_ao.hold_draw || g_ao.ptr_armed) return;
    if (ao_pt_over_capsule(pt)) return;
    HgPt p = ao_screen_to_canvas(pt);
    if (!hg_pt_in(g_ao.target_rc, p.x, p.y)) return;
    uint64_t now = ao_now_ms(), t = now > g_ao.cap_start ? (now - g_ao.cap_start) : 0u;
    ao_push_line_for(g_ao.open_seq, ao_serialize_click(t, g_ao.target_rc, g_ao.target_fw, g_ao.target_fh, p));
}

// ---- Canvas & capsule rendering ----
static void ao_draw_canvas_scene(HgGfx *g, float w_dip, float h_dip, uint64_t now_ms) {
    // UpdateLayeredWindow passes clicks through alpha==0 pixels; 1/255 catches input in drawing mode.
    if (ao_mouse_drawing()) hg_fill_rect(g, g_ao.target_rc, (HgColor){ 0, 0, 0, 1.0f / 255.0f });
    if (!g_ao.canvas_only) {
        float ga = ao_glow_alpha(now_ms > g_ao.opened_at ? now_ms - g_ao.opened_at : 0u);
        if (ga > 0.002f) ao_draw_glow(g, w_dip, h_dip, ga);
    }
    uint64_t rel = now_ms > g_ao.cap_start ? (now_ms - g_ao.cap_start) : 0u;
    for (size_t i = 0; i < g_ao.stroke_n; i++) {
        const AoStroke *s = g_ao.strokes[i];
        if (s->laser) ao_draw_laser(g, s, rel);
        else ao_draw_ink(g, s, ao_stroke_alpha(s, now_ms, g_ao.canvas_only));
    }
    if (g_ao.active) {
        if (g_ao.active->laser) ao_draw_laser(g, g_ao.active, rel);
        else ao_draw_ink(g, g_ao.active, 1.0f);
    }
    if (g_ao.ptr_armed && g_ao.ptr_in) ao_draw_pointer(g, g_ao.ptr_pos);
}
static void ao_present_canvas(uint64_t now_ms) {
    if (!g_ao_cvs_hwnd || !g_ao.cvs_dirty) return;
    g_ao.cvs_dirty = false;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_ao_test_headless) return;
#endif
    int pw = g_ao.screen_rc.right - g_ao.screen_rc.left, ph = g_ao.screen_rc.bottom - g_ao.screen_rc.top;
    float sc = g_ao.cvs_dpi / 96.0f;
    if (hg_surf_ensure(&g_ao_cvs_surf, pw, ph) && hg_gfx_begin(&g_ao_gfx, &g_ao_cvs_surf, g_ao.cvs_dpi)) {
        ao_draw_canvas_scene(&g_ao_gfx, (float)pw / sc, (float)ph / sc, now_ms);
        if (hg_gfx_end(&g_ao_gfx))
            hg_surf_present_layered(g_ao_cvs_hwnd, &g_ao_cvs_surf, g_ao.screen_rc.left, g_ao.screen_rc.top, 255);
    }
}
static void ao_present_capsule(void) {
    if (!g_ao_cap_hwnd || !g_ao.has_cap) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_ao_test_headless) return;
#endif
    float sc = g_ao.cap_dpi / 96.0f;
    int pw = (int)lroundf(g_ao.cap_w_dip * sc), ph = (int)lroundf(g_ao.cap_h_dip * sc);
    if (hg_surf_ensure(&g_ao_cap_surf, pw, ph) && hg_gfx_begin(&g_ao_gfx, &g_ao_cap_surf, g_ao.cap_dpi)) {
        ac_view_draw(&g_ao.cv, &g_ao_gfx, g_ao.cap_w_dip, g_ao.cap_h_dip, g_ao.cap_dpi, true);
        if (hg_gfx_end(&g_ao_gfx))
            hg_surf_present_layered(g_ao_cap_hwnd, &g_ao_cap_surf, g_ao.cap_x, g_ao.cap_y, 255);
    }
}

#endif
