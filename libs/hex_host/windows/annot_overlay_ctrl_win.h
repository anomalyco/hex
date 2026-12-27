// Included exclusively by annot_overlay_win.c.
// UI-thread controller: drawing modes, stroke lifecycle, frame clock, one-shot deadlines,
// capsule placement/morphing, async WIC thumbnail load, and result-state transitions.
// Mirrors mac/annot_overlay_capsule.h and the controller half of mac/annot_overlay_mac.m.
#ifndef HEX_ANNOT_OVERLAY_CTRL_WIN_H
#define HEX_ANNOT_OVERLAY_CTRL_WIN_H

// ---- Frame clock & one-shot deadlines (0% CPU when idle/hidden) ----
static void ao_set_pace(int need) {
    HWND want_h = g_ao_cap_hwnd ? g_ao_cap_hwnd : g_ao_cvs_hwnd;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_ao_test_headless) { g_ao.pace = need; return; }
#endif
    if (g_ao.tmr_hwnd && g_ao.tmr_hwnd != want_h) {
        KillTimer(g_ao.tmr_hwnd, AO_TMR_FRAME); KillTimer(g_ao.tmr_hwnd, AO_TMR_DEADLINE);
        g_ao.tmr_hwnd = NULL; g_ao.pace = AC_FRAMES_NONE; g_ao.deadline_at = 0;
    }
    if (!want_h || need == AC_FRAMES_NONE) {
        if (g_ao.tmr_hwnd && g_ao.pace != AC_FRAMES_NONE) KillTimer(g_ao.tmr_hwnd, AO_TMR_FRAME);
        g_ao.pace = AC_FRAMES_NONE; return;
    }
    if (g_ao.tmr_hwnd == want_h && g_ao.pace == need) return;
    UINT ms = need == AC_FRAMES_SPRING ? 8u : (need == AC_FRAMES_METER ? 12u : 24u);
    g_ao.tmr_hwnd = want_h; g_ao.pace = need;
    SetTimer(want_h, AO_TMR_FRAME, ms, NULL);
}
static void ao_run_frames(void) {
    if (g_ao_cap_hwnd || g_ao_cvs_hwnd) ao_set_pace(AC_FRAMES_SPRING);
}
static bool ao_tick_canvas(uint64_t now) {
    bool busy = false;
    if (!g_ao.canvas_only) {
        ao_update_ptr_draw();
        bool gl = (now >= g_ao.opened_at) && (now - g_ao.opened_at < AO_GLOW_MS);
        if (gl || g_ao.glow_live) { g_ao.cvs_dirty = true; g_ao.glow_live = gl; if (gl) busy = true; }
    }
    if (g_ao.ptr_armed) { ao_ptr_moved(); busy = true; }
    if (g_ao.hold_draw || g_ao.active) busy = true;
    uint64_t rel = now > g_ao.cap_start ? (now - g_ao.cap_start) : 0u;
    if (g_ao.active && g_ao.active->laser) g_ao.cvs_dirty = true;
    uint64_t hold = g_ao.canvas_only ? 1800u : 650u;
    for (size_t i = g_ao.stroke_n; i > 0; i--) {
        size_t idx = i - 1; AoStroke *s = g_ao.strokes[idx];
        bool drop = false;
        if (s->laser) {
            g_ao.cvs_dirty = true;
            if (s->t1 + HEX_ANNOT_LASER_TAIL_MS >= rel) busy = true; else drop = true;
        } else if (ao_stroke_alpha(s, now, g_ao.canvas_only) <= 0.0f) {
            g_ao.cvs_dirty = true; drop = true;
        } else {
            busy = true;
            if (now > s->lift_at && now - s->lift_at > hold) g_ao.cvs_dirty = true;
        }
        if (drop) {
            ao_stroke_free(s);
            for (size_t j = idx; j + 1 < g_ao.stroke_n; j++) g_ao.strokes[j] = g_ao.strokes[j + 1];
            g_ao.stroke_n--;
        }
    }
    if (g_ao.cvs_dirty) ao_present_canvas(now);
    return busy;
}
static void ao_show_elapsed(uint64_t ms) {
    bool turned = (ms / 1000u) != (g_ao.cv.elapsed_ms / 1000u);
    g_ao.cv.elapsed_ms = ms;
    if (turned && g_ao.cv.mode == AC_REC) (void)ac_view_layout(&g_ao.cv, &g_ao_gfx, g_ao.cv.drop_max, true);
}
static void ao_frame_at(double now_sec) {
    uint64_t now = (uint64_t)(now_sec * 1000.0);
    int need = (g_ao.rec_active && g_ao_cvs_hwnd && ao_tick_canvas(now)) ? AC_FRAMES_SPRING : AC_FRAMES_NONE;
    if (g_ao.has_cap) {
        if (g_ao.rec_active && !g_ao.have_elapsed && now >= g_ao.opened_at) ao_show_elapsed(now - g_ao.opened_at);
        int cn = ac_view_step(&g_ao.cv, now_sec);
        if (cn > need) need = cn;
        if (ac_stage_gone(&g_ao.cv.stage)) { ao_teardown(); return; }
        if (g_ao.drop_room && !g_ao.cv.drop_open && !g_ao.cv.always_open && g_ao.cv.stage.h.x == AC_H) ao_place_capsule(true);
        ao_present_capsule();
    }
    ao_set_pace(need);
    ao_arm_deadline();
}
static uint64_t ao_min_u64(uint64_t a, uint64_t b) { return a < b ? a : b; }
static uint64_t ao_max_u64(uint64_t a, uint64_t b) { return a > b ? a : b; }
static uint64_t ao_next_deadline(uint64_t now) {
    if (!g_ao.has_cap) return 0;
    if (g_ao.dismissing) return g_ao.turn_at + AO_STALL_MS;
    const AcView *cv = &g_ao.cv;
    uint64_t at = g_ao.copied_until ? g_ao.copied_until : UINT64_MAX;
    uint64_t seen = ao_max_u64(g_ao.res_shown_at, g_ao.hover_left_at);
    if (cv->stage.alpha.x < 1.0) at = ao_min_u64(at, g_ao.turn_at + AO_STALL_MS);
    if (cv->drop_open) {
        double half = AC_CARET_HALF * 1000.0, from = cv->picker.caret_origin_sec * 1000.0;
        double since = fmax(0.0, (double)now - from);
        if (since < AC_CARET_REST * 1000.0) at = ao_min_u64(at, (uint64_t)ceil(from + (floor(since / half) + 1.0) * half));
    }
    if (cv->mode == AC_PROCESSING || cv->mode == AC_SENDING)
        at = ao_min_u64(at, g_ao.res_shown_at + (g_ao.local_proc ? 8000u : 45000u));
    else if (cv->mode == AC_SENT && cv->always_open) { /* paused while configuring Always… */ }
    else if (cv->mode == AC_SENT && cv->undo_window_ms > 0)
        at = ao_min_u64(at, cv->undo_held ? g_ao.undo_limit - ao_min_u64(g_ao.undo_limit, cv->undo_held_left_ms) : cv->undo_until_ms);
    else if (!g_ao.held) {
        if (cv->mode == AC_REC && cv->confirm_discard) at = ao_min_u64(at, ao_max_u64(g_ao.confirm_at, g_ao.hover_left_at) + 4000u);
        else if (cv->mode == AC_SAVED && !cv->drop_open) at = ao_min_u64(at, seen + 25000u);
        else if (cv->mode == AC_SENT) at = ao_min_u64(at, seen + 4000u);
        else if (cv->mode == AC_ERROR) at = ao_min_u64(at, seen + 6500u);
    }
    return at == UINT64_MAX ? 0 : at;
}
static void ao_arm_deadline(void) {
    uint64_t now = ao_now_ms(), at = ao_next_deadline(now);
    if (at == g_ao.deadline_at) return;
    g_ao.deadline_at = at;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_ao_test_headless) return;
#endif
    HWND h = g_ao_cap_hwnd ? g_ao_cap_hwnd : g_ao_cvs_hwnd;
    if (!h) return;
    if (at == 0) { KillTimer(h, AO_TMR_DEADLINE); return; }
    g_ao.tmr_hwnd = h;
    uint64_t wait = at > now ? (at - now) : 1u;
    SetTimer(h, AO_TMR_DEADLINE, (UINT)(wait > 600000u ? 600000u : wait), NULL);
}
static void ao_hold_undo(bool on, uint64_t now) {
    AcView *cv = &g_ao.cv;
    if (cv->undo_held == on) return;
    if (on) {
        uint64_t left = now < cv->undo_until_ms ? (cv->undo_until_ms - now) : 0u;
        if (!cv->always_open && now + left >= g_ao.undo_limit) return;
        cv->undo_held_left_ms = left;
    } else {
        cv->undo_until_ms = ao_min_u64(now + cv->undo_held_left_ms, g_ao.undo_limit);
    }
    cv->undo_held = on;
    ao_run_frames();
}
static void ao_capsule_pointer(bool inside, POINT ms) {
    HgPt at = { (float)ms.x, (float)ms.y };
    if (!inside) g_ao.rest_at = at;
    bool on = ao_holds(inside, g_ao.held, g_ao.rest_at, at);
    if (on == g_ao.held) return;
    uint64_t now = ao_now_ms();
    g_ao.held = on;
    if (!on) g_ao.hover_left_at = now;
    if (g_ao.has_cap && g_ao.cv.mode == AC_SENT && g_ao.cv.undo_window_ms > 0) ao_hold_undo(on || g_ao.cv.always_open, now);
    ao_arm_deadline();
}
static void ao_run_deadlines(uint64_t now) {
    if (!g_ao.has_cap) return;
    AcView *cv = &g_ao.cv;
    if (g_ao.dismissing) { if (now >= g_ao.turn_at + AO_STALL_MS) ao_teardown(); return; }
    if (cv->stage.alpha.x < 1.0 && now >= g_ao.turn_at + AO_STALL_MS) { ac_stage_settle(&cv->stage); ao_present_capsule(); }
    uint64_t seen = ao_max_u64(g_ao.res_shown_at, g_ao.hover_left_at);
    uint64_t idle = (g_ao.held || now < seen) ? 0u : (now - seen);
    if (cv->drop_open) { cv->clock = (double)now / 1000.0; ao_present_capsule(); }
    if (g_ao.copied_until && now >= g_ao.copied_until) { g_ao.copied_until = 0; cv->copied = false; ao_relayout_capsule(true); }
    if (cv->mode == AC_REC) {
        if (cv->confirm_discard && !g_ao.held && now >= ao_max_u64(g_ao.confirm_at, g_ao.hover_left_at) + 4000u) {
            cv->confirm_discard = false; ao_relayout_capsule(true);
        }
    } else if (cv->mode == AC_PROCESSING || cv->mode == AC_SENDING) {
        if (now >= g_ao.res_shown_at + (g_ao.local_proc ? 8000u : 45000u)) ao_dismiss_result(false);
    } else if (cv->mode == AC_SENT && cv->always_open) {
        // Paused while the inline Always… configurator is open.
    } else if (cv->mode == AC_SENT && cv->undo_window_ms > 0) {
        if (cv->undo_held && now + cv->undo_held_left_ms >= g_ao.undo_limit) ao_hold_undo(false, now);
        else if (!ac_undo_active(cv, now)) {
            cv->undo_window_ms = 0;
            g_ao.res_shown_at = cv->always_state == 1 ? now : (now > 2500u ? now - 2500u : 0u);
            ao_relayout_capsule(true);
        }
    } else if ((cv->mode == AC_SAVED && !cv->drop_open && idle >= 25000u) ||
               (cv->mode == AC_SENT && idle >= 4000u) || (cv->mode == AC_ERROR && idle >= 6500u)) {
        ao_dismiss_result(true);
    }
}

// ---- Capsule window, placement, actions & lifecycle ----
static RECT ao_cap_work_area(void) {
    POINT pt = g_ao.placed_ok ? (POINT){ (LONG)lroundf(g_ao.anchor_x), (LONG)lroundf(g_ao.anchor_top) }
                              : (POINT){ (g_ao.screen_rc.left + g_ao.screen_rc.right) / 2,
                                         (g_ao.screen_rc.top + g_ao.screen_rc.bottom) / 2 };
    RECT wa; hg_win_work_area(pt, &wa); return wa;
}
static bool ao_build_capsule(uint64_t req_seq) {
    if (g_ao_cap_hwnd) return true;
    hx_win_init_once(); ao_reg_classes();
    float W = AC_SAVED_MAX_W + 2.0f * AC_PAD_X, H = AC_H + AC_PAD_TOP + AC_PAD_BOT;
    HWND h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                             AO_CAP_CLASS, L"Blood Hex Annotate Capsule", WS_POPUP,
                             g_ao.screen_rc.left, g_ao.screen_rc.top, (int)W, (int)H,
                             NULL, NULL, GetModuleHandleW(NULL), NULL);
    if (!h) return false;
    hg_win_apply_layered(h, true); // Capsule is always excluded from capture (NSWindowSharingNone).
    AcquireSRWLockExclusive(&g_ao_mu);
    bool cur = (req_seq == 0 || (req_seq == g_ao_open_seq && req_seq > g_ao_close_seq));
    if (cur) { g_ao_cap_hwnd = h; g_ao_tid = GetCurrentThreadId(); }
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (!cur) { DestroyWindow(h); return false; }
    g_ao.cap_dpi = hg_win_dpi(h); g_ao.cap_w_dip = W; g_ao.cap_h_dip = H;
    g_ao.placed_ok = g_ao.drop_room = g_ao.cap_visible = false;
    ac_view_init(&g_ao.cv, hx_win_apps_use_dark_theme());
    g_ao.has_cap = true;
    ao_sync_hook_flags();
    return true;
}
static void ao_place_capsule(bool anim) {
    if (!g_ao_cap_hwnd || !g_ao.has_cap || g_ao.cap_dragging) return;
    RECT wa = ao_cap_work_area();
    float sc = g_ao.cap_dpi > 0 ? (g_ao.cap_dpi / 96.0f) : 1.0f;
    bool first = !g_ao.placed_ok;
    if (first) { g_ao.anchor_x = (float)(wa.left + wa.right) * 0.5f; g_ao.anchor_top = (float)wa.top + AC_TOP_GAP * sc; }
    bool sheet_open = g_ao.cv.drop_open || g_ao.cv.always_open;
    g_ao.drop_room = sheet_open || g_ao.cv.stage.h.x > AC_H;
    float below = g_ao.drop_room ? ceilf((float)fmax(g_ao.cv.stage.h.x, g_ao.cv.stage.h.to) - AC_H) + 8.0f : 0.0f;
    float half = ((float)g_ao.cv.stage.w.to * 0.5f + 12.0f) * sc;
    float minx = (float)wa.left + half, maxx = fmaxf(minx, (float)wa.right - half);
    float x = hg_clampf(g_ao.anchor_x, minx, maxx);
    float maxt = fmaxf((float)wa.top + 4.0f * sc, (float)wa.bottom - (8.0f + AC_H + (sheet_open ? below : 0.0f)) * sc);
    float top = hg_clampf(g_ao.anchor_top, (float)wa.top + 4.0f * sc, maxt);
    float W = AC_SAVED_MAX_W + 2.0f * AC_PAD_X, H = AC_PAD_TOP + AC_H + below + AC_PAD_BOT;
    int pw = (int)lroundf(W * sc), ph = (int)lroundf(H * sc);
    int nx = (int)lroundf(x - (float)pw * 0.5f), ny = (int)lroundf(top - AC_PAD_TOP * sc);
    if (first || !anim) g_ao.cv.stage.dx = g_ao.cv.stage.dy = hg_at(0.0);
    else {
        g_ao.cv.stage.dx.x += (double)(g_ao.cap_x - nx) / sc;
        g_ao.cv.stage.dy.x += (double)(g_ao.cap_y - ny) / sc;
    }
    g_ao.cap_w_dip = W; g_ao.cap_h_dip = H; g_ao.cap_x = nx; g_ao.cap_y = ny; g_ao.placed_ok = true;
    SetWindowPos(g_ao_cap_hwnd, HWND_TOPMOST, nx, ny, pw, ph, SWP_NOACTIVATE);
    g_ao.placed_rc = (RECT){ nx, ny, nx + pw, ny + ph };
}
static void ao_relayout_capsule(bool anim) {
    if (!g_ao_cap_hwnd || !g_ao.has_cap || g_ao.dismissing) return;
    RECT wa = ao_cap_work_area();
    float sc = g_ao.cap_dpi > 0 ? (g_ao.cap_dpi / 96.0f) : 1.0f;
    float room = (float)(wa.right - wa.left) / sc - 24.0f;
    g_ao.cv.stage.reduced = hg_reduce_motion();
    (void)ac_view_layout(&g_ao.cv, &g_ao_gfx, fminf(AC_SAVED_MAX_W, fmaxf(160.0f, room)), anim);
    ao_place_capsule(anim);
    ao_present_capsule();
    ao_run_frames();
    ao_arm_deadline();
}
static void ao_send_session(uint64_t orig_idx, bool remember) {
    if (orig_idx >= ANNOT_ACT_SEND_SPAN) return;
    ao_push_result_action((remember ? ANNOT_ACT_SEND_ALWAYS : ANNOT_ACT_SEND) + orig_idx);
    ao_set_drop_open(false, true);
}
static void ao_set_always_open(bool open, bool anim) {
    if (!g_ao.has_cap || g_ao.cv.always_open == open) return;
    AcView *cv = &g_ao.cv;
    if (open && (cv->mode != AC_SENT || cv->always_state <= 0 || cv->always_pop.scope_n == 0)) return;
    uint64_t now = ao_now_ms();
    cv->always_open = open;
    if (open) {
        cv->sheet_is_always = true;
        ac_always_reset_open(&cv->always_pop, cv->always_state);
        if (cv->undo_window_ms > 0) ao_hold_undo(true, now);
    } else {
        g_ao.res_shown_at = g_ao.hover_left_at = now;
        if (cv->mode == AC_SENT && cv->undo_window_ms > 0 && !g_ao.held) {
            ao_hold_undo(false, now);
            if (!ac_undo_active(cv, now)) cv->undo_window_ms = 0u;
        }
    }
    cv->always_pop.open.to = open ? 1.0 : 0.0;
    if (!anim) { cv->always_pop.open = hg_at(open ? 1.0 : 0.0); cv->always_pop.wait = 0.0; }
    ao_sync_hooks();
    ao_relayout_capsule(anim);
}
static void ao_commit_always(void) {
    if (!g_ao.has_cap || !g_ao.cv.always_open || g_ao.cv.mode != AC_SENT) return;
    AcAlwaysPop *ap = &g_ao.cv.always_pop;
    if (g_ao.cv.always_state == 1 || ac_always_changed(ap)) {
        int s = ap->sel_scope, d = ap->sel_dest;
        if (s >= 0 && s < AC_MAX_ALWAYS_SCOPES && d >= 0 && d < AC_MAX_ALWAYS_DESTS &&
            s < ap->scope_n && (ap->dest_n == 0 ? d == 0 : d < ap->dest_n)) {
            ao_push_result_action((uint64_t)ANNOT_ACT_ALWAYS_SAVE_BASE + (uint64_t)s * 4u + (uint64_t)d);
        }
    }
    ao_set_always_open(false, true);
}
static void ao_set_drop_open(bool open, bool anim) {
    if (!g_ao.has_cap || g_ao.cv.drop_open == open) return;
    if (open && (g_ao.cv.mode != AC_SAVED || g_ao.cv.picker.all_n == 0)) return;
    g_ao.cv.drop_open = open; g_ao.cv.scroll_by = 0.0f;
    if (open) { g_ao.cv.sheet_is_always = false; ac_picker_reset_open(&g_ao.cv.picker, hg_now_sec()); }
    g_ao.cv.picker.open.to = g_ao.cv.picker.turn.to = open ? 1.0 : 0.0;
    if (!anim) g_ao.cv.picker.open = g_ao.cv.picker.turn = hg_at(open ? 1.0 : 0.0);
    ao_sync_hooks();
    ao_relayout_capsule(anim);
}
static void ao_handle_picker_vk(UINT vk, bool ctrl, bool shift) {
    if (!g_ao.has_cap || g_ao.dismissing) return;
    if (g_ao.cv.always_open) {
        bool cl = false, cm = false;
        if (!ac_always_handle_vk(&g_ao.cv.always_pop, vk, &cl, &cm)) return;
        if (cl) ao_set_always_open(false, true);
        else if (cm) ao_commit_always();
        else { ac_fit_sheet_gfx(&g_ao.cv, &g_ao_gfx); ao_present_capsule(); ao_run_frames(); }
        return;
    }
    if (!g_ao.cv.drop_open) return;
    bool cl = false, sd = false, rm = false;
    if (!ac_picker_handle_vk(&g_ao.cv.picker, vk, ctrl, shift, hg_now_sec(), &cl, &sd, &rm)) return;
    if (cl) ao_set_drop_open(false, true);
    else if (sd) { const AcSessionRow *r = ac_picker_selected(&g_ao.cv.picker); if (r) ao_send_session(r->orig_index, rm); }
    else { ac_fit_sheet(&g_ao.cv); ao_place_capsule(true); ao_run_frames(); ao_arm_deadline(); }
}
static void ao_handle_picker_char(wchar_t ch) {
    if (!g_ao.has_cap || !g_ao.cv.drop_open || g_ao.dismissing) return;
    if (ac_picker_handle_char(&g_ao.cv.picker, ch, hg_now_sec())) {
        ac_fit_sheet(&g_ao.cv); ao_place_capsule(true); ao_run_frames(); ao_arm_deadline();
    }
}
static void ao_capsule_hit(int hit, bool shift) {
    if (!g_ao.has_cap || g_ao.dismissing) return;
    AcView *cv = &g_ao.cv;
    if (hit >= AC_HIT_ROW) {
        int fi = hit - AC_HIT_ROW;
        if (cv->mode == AC_SAVED && fi < cv->picker.filt_n)
            ao_send_session(cv->picker.all[cv->picker.filt[fi]].orig_index, shift || cv->picker.always_checked);
        return;
    }
    switch (hit) {
    case AC_HIT_PEN: ao_set_pen(!g_ao.pen_toggle, true); break;
    case AC_HIT_STOP: if (ao_set_action_for(g_ao.open_seq, ANNOT_ACT_DONE)) g_ao.stop_requested = true; break;
    case AC_HIT_X: case AC_HIT_KEEP:
        cv->confirm_discard = (hit == AC_HIT_X); g_ao.confirm_at = ao_now_ms(); ao_relayout_capsule(true); break;
    case AC_HIT_DISCARD:
        if (ao_set_action_for(g_ao.open_seq, ANNOT_ACT_CANCEL)) { ao_clear_strokes(); ao_present_canvas(ao_now_ms()); } break;
    case AC_HIT_THUMB: ao_push_result_action(ANNOT_ACT_INSPECT); break;
    case AC_HIT_COPY:
        ao_push_result_action(ANNOT_ACT_COPY); cv->copied = true; g_ao.copied_until = ao_now_ms() + 1400u; ao_relayout_capsule(true); break;
    case AC_HIT_SEND:
        if (cv->picker.all_n > 0) ao_send_session(cv->picker.all[0].orig_index, shift || (cv->drop_open && cv->picker.always_checked));
        break;
    case AC_HIT_CHEVRON: ao_set_drop_open(!cv->drop_open, true); break;
    case AC_HIT_ALWAYS_TOGGLE: cv->picker.always_checked = !cv->picker.always_checked; ao_run_frames(); break;
    case AC_HIT_ALWAYS_POST:
        if (cv->mode != AC_SENT || cv->always_state <= 0) break;
        if (cv->always_pop.scope_n > 0) ao_set_always_open(!cv->always_open, true);
        else if (cv->always_state == 1) ao_push_result_action(ANNOT_ACT_ALWAYS);
        break;
    case AC_HIT_ALWAYS_LEFT:
        if (!cv->always_open) break;
        if (cv->always_state == 2) ao_push_result_action(ANNOT_ACT_ALWAYS_REMOVE);
        ao_set_always_open(false, true);
        break;
    case AC_HIT_ALWAYS_SAVE: ao_commit_always(); break;
    case AC_HIT_UNDO: if (cv->mode == AC_SENT && cv->undo_window_ms > 0) ao_push_result_action(ANNOT_ACT_UNDO); break;
    case AC_HIT_DISMISS: ao_dismiss_result(true); break;
    default:
        if (cv->always_open && hit >= AC_HIT_ALWAYS_SCOPE && hit < AC_HIT_ALWAYS_SCOPE + AC_MAX_ALWAYS_SCOPES) {
            int si = hit - AC_HIT_ALWAYS_SCOPE;
            if (si < cv->always_pop.scope_n) {
                cv->always_pop.sel_scope = si;
                ac_fit_sheet_gfx(cv, &g_ao_gfx); ao_present_capsule(); ao_run_frames();
            }
        } else if (cv->always_open && hit >= AC_HIT_ALWAYS_DEST && hit < AC_HIT_ALWAYS_DEST + AC_MAX_ALWAYS_DESTS) {
            int di = hit - AC_HIT_ALWAYS_DEST;
            if (di < cv->always_pop.dest_n) {
                cv->always_pop.sel_dest = di;
                ac_fit_sheet_gfx(cv, &g_ao_gfx); ao_present_capsule(); ao_run_frames();
            }
        }
        break;
    }
}
static DWORD WINAPI ao_thumb_thread(LPVOID param) {
    AoThumbMsg *m = (AoThumbMsg *)param;
    bool uninit = false;
    if (aw_enter_com(&uninit)) {
        IWICImagingFactory *fac = aw_make_factory();
        if (fac) { (void)aw_load_image(fac, m->path, NULL, 0, 240u, &m->img); AW_REL(fac); }
        if (uninit) CoUninitialize();
    }
    AcquireSRWLockShared(&g_ao_mu); HWND h = g_ao_cap_hwnd; ReleaseSRWLockShared(&g_ao_mu);
    if (!h || !PostMessageW(h, AO_WM_THUMB, 0, (LPARAM)m)) { aw_img_free(&m->img); free(m->path); free(m); }
    return 0;
}
static void ao_load_thumb(const wchar_t *path) {
    const wchar_t *p = ac_ws(path);
    if (g_ao.thumb_path && !wcscmp(g_ao.thumb_path, p)) return;
    ac_set_wstr(&g_ao.thumb_path, p);
    uint64_t gen = ++g_ao.thumb_gen;
    aw_img_free(&g_ao.cv.thumb); g_ao.cv.thumb_in = hg_at(0.0); g_ao.cv.thumb_slot = p[0] != 0;
    if (!p[0]) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_ao_test_headless) {
        IWICImagingFactory *fac = aw_make_factory();
        if (fac) { (void)aw_load_image(fac, p, NULL, 0, 240u, &g_ao.cv.thumb); AW_REL(fac); }
        g_ao.cv.thumb_slot = g_ao.cv.thumb.px != NULL;
        g_ao.cv.thumb_in = hg_at(g_ao.cv.thumb_slot ? 1.0 : 0.0);
        return;
    }
#endif
    AoThumbMsg *m = (AoThumbMsg *)calloc(1, sizeof(*m));
    if (!m || !(m->path = ac_wdup(p))) { free(m); g_ao.cv.thumb_slot = false; return; }
    m->gen = gen;
    HANDLE th = CreateThread(NULL, 0, ao_thumb_thread, m, 0, NULL);
    if (th) CloseHandle(th); else { free(m->path); free(m); g_ao.cv.thumb_slot = false; }
}
static void ao_stop_rec_parts(void) {
    if (g_ao.active) ao_end_stroke();
    g_ao.rec_active = g_ao.ptr_armed = g_ao.ptr_laser = g_ao.pen_toggle = g_ao.hold_draw = g_ao.cvs_visible = false;
    ao_clear_strokes();
    AcquireSRWLockExclusive(&g_ao_mu);
    HWND h = g_ao_cvs_hwnd; g_ao_cvs_hwnd = NULL;
    if (!g_ao_cap_hwnd) g_ao_tid = 0;
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (h) {
        if (g_ao.tmr_hwnd == h) { KillTimer(h, AO_TMR_FRAME); KillTimer(h, AO_TMR_DEADLINE); g_ao.tmr_hwnd = NULL; g_ao.pace = AC_FRAMES_NONE; g_ao.deadline_at = 0; }
        DestroyWindow(h);
    }
    if (g_ao.pen_cur) { DestroyCursor(g_ao.pen_cur); g_ao.pen_cur = NULL; g_ao.pen_cur_dpi = 0; }
    hg_surf_free(&g_ao_cvs_surf);
    if (g_ao.has_cap) g_ao.cv.rec_live = false;
    ao_sync_hooks(); ao_sync_pen();
}
static void ao_teardown(void) {
    ao_unhook();
    if (g_ao.active) ao_end_stroke();
    ao_clear_strokes();
    AcquireSRWLockExclusive(&g_ao_mu);
    HWND ch = g_ao_cvs_hwnd, ph = g_ao_cap_hwnd;
    g_ao_cvs_hwnd = g_ao_cap_hwnd = NULL; g_ao_tid = 0;
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (ch) { KillTimer(ch, AO_TMR_FRAME); KillTimer(ch, AO_TMR_DEADLINE); DestroyWindow(ch); }
    if (ph) { KillTimer(ph, AO_TMR_FRAME); KillTimer(ph, AO_TMR_DEADLINE); DestroyWindow(ph); }
    if (g_ao.pen_cur) { DestroyCursor(g_ao.pen_cur); g_ao.pen_cur = NULL; }
    free(g_ao.thumb_path);
    uint64_t tgen = g_ao.thumb_gen + 1u;
    ac_view_free(&g_ao.cv);
    memset(&g_ao, 0, sizeof(g_ao));
    g_ao.thumb_gen = tgen; g_ao.cv.laid_mode = -1;
    hg_surf_free(&g_ao_cvs_surf); hg_surf_free(&g_ao_cap_surf); hg_gfx_free(&g_ao_gfx);
    ao_sync_hook_flags();
}
static void ao_dismiss_result(bool emit) {
    if (emit) ao_push_result_action(ANNOT_ACT_DISMISS);
    if (g_ao.dismissing || !g_ao_cap_hwnd) return;
    if (!g_ao.cap_visible) { ao_teardown(); return; }
    ao_set_drop_open(false, true);
    ao_set_always_open(false, true);
    g_ao.dismissing = true; g_ao.turn_at = ao_now_ms();
    ac_view_clear(&g_ao.cv); ac_stage_leave(&g_ao.cv.stage);
    ao_sync_hooks(); ao_run_frames(); ao_arm_deadline();
}
static void ao_show_result(int kind, const wchar_t *t, const wchar_t *d, const wchar_t *p, const wchar_t *s) {
    if (g_ao.rec_active) ao_stop_rec_parts();
    bool fresh = (g_ao_cap_hwnd == NULL);
    if (!ao_build_capsule(0u)) return;
    AcView *cv = &g_ao.cv; uint64_t now = ao_now_ms();
    bool news = !g_ao.dismissing && cv->mode == kind && !fresh;
    bool counting = news && kind == AC_SENT && !wcscmp(ac_ws(cv->title), ac_ws(t)) && ac_undo_active(cv, now);
    if (!news) { g_ao.copied_until = 0; cv->copied = false; cv->pressed = AC_HIT_NONE; }
    g_ao.dismissing = g_ao.local_proc = false; g_ao.res_shown_at = g_ao.hover_left_at = now;
    cv->dark = hx_win_apps_use_dark_theme(); cv->mode = kind; cv->confirm_discard = false;
    ac_set_wstr(&cv->title, t); ac_set_wstr(&cv->detail, d);
    ao_load_thumb(p);
    AcParsedSessions ps; ac_parse_sessions_tsv(s, &ps);
    if (kind == AC_SAVED) ac_picker_take(&cv->picker, &ps);
    else if (kind == AC_SENT) ac_always_take(&cv->always_pop, &ps);
    cv->always_state = kind == AC_SENT ? ps.always_state : 0;
    if (!counting) {
        cv->undo_window_ms = kind == AC_SENT ? ps.undo_ms : 0u;
        cv->undo_until_ms = now + cv->undo_window_ms;
        g_ao.undo_limit = cv->undo_until_ms + AO_UNDO_STRETCH_MS;
        cv->undo_held = g_ao.held = false;
        POINT ms = { 0, 0 }; (void)GetCursorPos(&ms); g_ao.rest_at = (HgPt){ (float)ms.x, (float)ms.y };
    }
    ac_parsed_free(&ps);
    if (cv->drop_open && (kind != AC_SAVED || cv->picker.all_n == 0)) ao_set_drop_open(false, true);
    if (cv->always_open && (kind != AC_SENT || cv->always_state <= 0 || cv->always_pop.scope_n == 0)) ao_set_always_open(false, true);
    ac_stage_enter(&cv->stage); g_ao.turn_at = now;
    ao_relayout_capsule(!fresh);
#ifdef HEX_WIN_OVERLAY_TEST
    if (!g_ao_test_headless)
#endif
    { ShowWindow(g_ao_cap_hwnd, SW_SHOWNOACTIVATE); g_ao.cap_visible = true; ao_present_capsule(); }
    ao_sync_hooks(); ao_run_frames();
}
static void ao_set_result_on_ui(uint64_t kind, const wchar_t *t, const wchar_t *d, const wchar_t *p, const wchar_t *s) {
    if (kind == 0) { g_ao.stop_requested = false; if (!g_ao.rec_active && g_ao_cap_hwnd) ao_dismiss_result(false); return; }
    int old_m = g_ao.has_cap ? g_ao.cv.mode : AC_REC;
    AcquireSRWLockExclusive(&g_ao_mu);
    ao_ring_filter_locked(((kind == AC_SAVED && old_m == AC_SAVED) || (kind == AC_SENT && old_m == AC_SENT)) ? 1 : 2);
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (!g_ao_cap_hwnd && !g_ao_cvs_hwnd) {
        POINT mp = { 0, 0 }; (void)GetCursorPos(&mp);
        MONITORINFO mi = { .cbSize = sizeof(mi) };
        HMONITOR mon = MonitorFromPoint(mp, MONITOR_DEFAULTTOPRIMARY);
        g_ao.screen_rc = (mon && GetMonitorInfoW(mon, &mi)) ? mi.rcMonitor : (RECT){ 0, 0, 1920, 1080 };
    }
    ao_show_result((int)kind, t, d, p, s);
}
static void ao_close_on_ui(uint64_t close_seq) {
    if (g_ao.open_seq > close_seq) return;
    if (g_ao.has_cap && !g_ao.dismissing && (g_ao.cv.mode != AC_REC || g_ao.stop_requested)) {
        if (g_ao.rec_active) ao_stop_rec_parts();
        g_ao.open_seq = 0;
        if (g_ao.cv.mode == AC_REC) { ao_show_result(AC_PROCESSING, L"Processing\u2026", L"", L"", L""); g_ao.local_proc = true; ao_arm_deadline(); }
        return;
    }
    ao_stop_rec_parts(); g_ao.open_seq = 0;
    if (!g_ao_cap_hwnd || !g_ao.cap_visible) ao_teardown();
    else ao_dismiss_result(false);
}
static void ao_apply_update_on_ui(uint64_t open_seq, uint64_t seq, uint64_t elapsed_ms, float mic) {
    AcquireSRWLockShared(&g_ao_mu);
    bool ok = (open_seq != 0 && open_seq == g_ao_open_seq && seq == g_ao_seq && open_seq > g_ao_close_seq);
    uint64_t cseq = g_ao_close_seq;
    ReleaseSRWLockShared(&g_ao_mu);
    if (cseq > open_seq) { ao_close_on_ui(cseq); return; }
    if (!ok || g_ao.open_seq != open_seq) return;
    g_ao.have_elapsed = true;
    if (!g_ao.has_cap || g_ao.cv.mode != AC_REC || !g_ao.rec_active) return;
    ac_meter_feed(&g_ao.cv.meter, (double)mic);
    ao_show_elapsed(elapsed_ms);
    if (g_ao.pace == AC_FRAMES_NONE) ao_run_frames();
}
static bool ao_fail_open_seq(uint64_t seq) {
    AcquireSRWLockExclusive(&g_ao_mu);
    if (seq == g_ao_open_seq && seq > g_ao_close_seq) g_ao_close_seq = seq;
    bool newer = (g_ao_open_seq > seq && g_ao_open_seq > g_ao_close_seq);
    ReleaseSRWLockExclusive(&g_ao_mu);
    return newer;
}
static bool ao_open_on_ui(uint64_t seq, double x, double y, double w, double h, uint64_t flags) {
    AcquireSRWLockShared(&g_ao_mu);
    bool cur = (seq == g_ao_open_seq && seq > g_ao_close_seq);
    ReleaseSRWLockShared(&g_ao_mu);
    if (!cur) return false;
    bool full = (w <= 0.0 || h <= 0.0);
    POINT mp = { 0, 0 };
    if (!full) {
        double mx = x + w * 0.5, my = y + h * 0.5;
        if (mx < -1e7 || mx > 1e7 || my < -1e7 || my > 1e7 || w > 1e6 || h > 1e6) {
            (void)ao_fail_open_seq(seq);
            return false;
        }
        mp.x = (LONG)llround(mx); mp.y = (LONG)llround(my);
    }
    else (void)GetCursorPos(&mp);
    HMONITOR mon = MonitorFromPoint(mp, MONITOR_DEFAULTTONEAREST);
    MONITORINFO mi = { .cbSize = sizeof(mi) };
    if (!mon || !GetMonitorInfoW(mon, &mi)) { (void)ao_fail_open_seq(seq); return false; }
    RECT sr = mi.rcMonitor;
    bool same_mon = g_ao_cap_hwnd && MonitorFromWindow(g_ao_cap_hwnd, MONITOR_DEFAULTTONULL) == mon;
    bool cvs_only = (flags & ANNOT_F_CANVAS_ONLY) != 0;
    if (g_ao.rec_active) ao_stop_rec_parts();
    if (g_ao_cap_hwnd && (cvs_only || !same_mon)) ao_teardown();

    hx_win_init_once(); ao_reg_classes();
    bool pt_mode = (flags & ANNOT_F_PASSTHROUGH) != 0, hide = (flags & ANNOT_F_HIDE_FROM_REC) != 0;
    DWORD ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE |
               (pt_mode ? WS_EX_TRANSPARENT : 0u);
    HWND ch = CreateWindowExW(ex, AO_CVS_CLASS, L"Blood Hex Annotate Canvas", WS_POPUP,
                              sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top,
                              NULL, NULL, GetModuleHandleW(NULL), NULL);
    if (!ch) { (void)ao_fail_open_seq(seq); return false; }
    hg_win_apply_layered(ch, hide); // Visible to capture unless ANNOT_F_HIDE_FROM_REC is set.
    AcquireSRWLockExclusive(&g_ao_mu);
    cur = (seq == g_ao_open_seq && seq > g_ao_close_seq);
    if (cur) { g_ao_cvs_hwnd = ch; g_ao_tid = GetCurrentThreadId(); }
    ReleaseSRWLockExclusive(&g_ao_mu);
    if (!cur) { DestroyWindow(ch); return false; }

    float dpi = hg_win_dpi(ch), sc = dpi / 96.0f;
    double fw = full ? (double)(sr.right - sr.left) : w, fh = full ? (double)(sr.bottom - sr.top) : h;
    double rx = full ? 0.0 : (x - (double)sr.left), ry = full ? 0.0 : (y - (double)sr.top);
    uint64_t now = ao_now_ms();
    g_ao.open_seq = seq; g_ao.cap_start = g_ao.opened_at = now;
    g_ao.screen_rc = sr; g_ao.cvs_dpi = dpi;
    g_ao.target_rc = hg_rc((float)(rx / sc), (float)(ry / sc), (float)(fw / sc), (float)(fh / sc));
    g_ao.target_fw = (long long)llround(fmax(1.0, fw / sc));
    g_ao.target_fh = (long long)llround(fmax(1.0, fh / sc));
    g_ao.passthrough = pt_mode; g_ao.hide_from_rec = hide; g_ao.canvas_only = cvs_only;
    g_ao.rec_active = true; g_ao.pen_toggle = (!pt_mode && !cvs_only);
    g_ao.hold_draw = g_ao.stop_requested = g_ao.have_elapsed = g_ao.dismissing = false;
    g_ao.ptr_armed = g_ao.ptr_laser = g_ao.ptr_in = g_ao.ptr_has_anchor = false;
    g_ao.wait_shift_up = (ao_read_mods() & AO_MOD_SHIFT) != 0;
    g_ao.glow_live = !cvs_only; g_ao.cvs_dirty = true;

    if (!cvs_only) {
        bool morph = (g_ao_cap_hwnd != NULL);
        if (morph) {
            ao_set_drop_open(false, true);
            ao_set_always_open(false, true);
            g_ao.cv.confirm_discard = g_ao.cv.copied = g_ao.cv.undo_held = false;
            g_ao.cv.undo_window_ms = g_ao.cv.elapsed_ms = 0; g_ao.cv.always_state = 0; g_ao.cv.pressed = AC_HIT_NONE;
        } else if (!ao_build_capsule(seq)) {
            if (!ao_fail_open_seq(seq)) ao_teardown();
            return false;
        }
        AcquireSRWLockShared(&g_ao_mu);
        bool still_cur = (seq == g_ao_open_seq && seq > g_ao_close_seq);
        bool newer = (g_ao_open_seq > seq && g_ao_open_seq > g_ao_close_seq);
        ReleaseSRWLockShared(&g_ao_mu);
        if (!still_cur) { if (!newer) ao_teardown(); return false; }
        g_ao.cv.dark = hx_win_apps_use_dark_theme();
        g_ao.cv.mode = AC_REC; g_ao.cv.rec_live = true;
        memset(&g_ao.cv.meter, 0, sizeof(g_ao.cv.meter));
        ac_stage_enter(&g_ao.cv.stage); g_ao.turn_at = now;
        ao_relayout_capsule(morph); ao_sync_pen();
    }
    ao_apply_mouse_mode();
#ifdef HEX_WIN_OVERLAY_TEST
    if (!g_ao_test_headless)
#endif
    {
        ShowWindow(ch, SW_SHOWNOACTIVATE); g_ao.cvs_visible = true;
        g_ao.cvs_dirty = true; ao_present_canvas(now);
        if (g_ao_cap_hwnd) {
            SetWindowPos(g_ao_cap_hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            ShowWindow(g_ao_cap_hwnd, SW_SHOWNOACTIVATE); g_ao.cap_visible = true; ao_present_capsule();
        }
    }
    ao_sync_hooks(); ao_run_frames();
    return true;
}
#endif
