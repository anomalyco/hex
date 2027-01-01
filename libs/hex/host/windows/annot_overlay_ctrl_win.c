// UI-thread controller: drawing modes, stroke lifecycle, frame clock, one-shot deadlines,
// capsule placement/morphing, async WIC thumbnail load, and result-state transitions.
// Mirrors mac/annot_overlay_capsule.h and the controller half of mac/annot_overlay_mac.m.
#include "annot_overlay_win.h"

static void ao_dismiss_result(bool emit);

// ---- Frame clock & one-shot deadlines (0% CPU when idle/hidden) ----
static void ao_set_pace(int need) {
    HWND want_h = hx_ao_cap_hwnd ? hx_ao_cap_hwnd : hx_ao_cvs_hwnd;
#ifdef HEX_WIN_OVERLAY_TEST
    if (hx_ao_test_headless) { hx_ao_state.pace = need; return; }
#endif
    if (hx_ao_state.tmr_hwnd && hx_ao_state.tmr_hwnd != want_h) {
        KillTimer(hx_ao_state.tmr_hwnd, AO_TMR_FRAME); KillTimer(hx_ao_state.tmr_hwnd, AO_TMR_DEADLINE);
        hx_ao_state.tmr_hwnd = NULL; hx_ao_state.pace = AC_FRAMES_NONE; hx_ao_state.deadline_at = 0;
    }
    if (!want_h || need == AC_FRAMES_NONE) {
        if (hx_ao_state.tmr_hwnd && hx_ao_state.pace != AC_FRAMES_NONE) KillTimer(hx_ao_state.tmr_hwnd, AO_TMR_FRAME);
        hx_ao_state.pace = AC_FRAMES_NONE; return;
    }
    if (hx_ao_state.tmr_hwnd == want_h && hx_ao_state.pace == need) return;
    UINT ms = need == AC_FRAMES_SPRING ? 8u : (need == AC_FRAMES_METER ? 12u : 24u);
    hx_ao_state.tmr_hwnd = want_h; hx_ao_state.pace = need;
    SetTimer(want_h, AO_TMR_FRAME, ms, NULL);
}
void hx_ao_run_frames(void) {
    if (hx_ao_cap_hwnd || hx_ao_cvs_hwnd) ao_set_pace(AC_FRAMES_SPRING);
}
static bool ao_tick_canvas(uint64_t now) {
    bool busy = false;
    if (!hx_ao_state.canvas_only) {
        hx_ao_update_ptr_draw();
        bool gl = (now >= hx_ao_state.opened_at) && (now - hx_ao_state.opened_at < AO_GLOW_MS);
        if (gl || hx_ao_state.glow_live) { hx_ao_state.cvs_dirty = true; hx_ao_state.glow_live = gl; if (gl) busy = true; }
    }
    if (hx_ao_state.ptr_armed) { hx_ao_ptr_moved(); busy = true; }
    if (hx_ao_state.hold_draw || hx_ao_state.active) busy = true;
    uint64_t rel = now > hx_ao_state.cap_start ? (now - hx_ao_state.cap_start) : 0u;
    if (hx_ao_state.active && hx_ao_state.active->laser) hx_ao_state.cvs_dirty = true;
    uint64_t hold = hx_ao_state.canvas_only ? 1800u : 650u;
    for (size_t i = hx_ao_state.stroke_n; i > 0; i--) {
        size_t idx = i - 1; AoStroke *s = hx_ao_state.strokes[idx];
        bool drop = false;
        if (s->laser) {
            hx_ao_state.cvs_dirty = true;
            if (s->t1 + HEX_ANNOT_LASER_TAIL_MS >= rel) busy = true; else drop = true;
        } else if (ao_stroke_alpha(s, now, hx_ao_state.canvas_only) <= 0.0f) {
            hx_ao_state.cvs_dirty = true; drop = true;
        } else {
            busy = true;
            if (now > s->lift_at && now - s->lift_at > hold) hx_ao_state.cvs_dirty = true;
        }
        if (drop) {
            ao_stroke_free(s);
            for (size_t j = idx; j + 1 < hx_ao_state.stroke_n; j++) hx_ao_state.strokes[j] = hx_ao_state.strokes[j + 1];
            hx_ao_state.stroke_n--;
        }
    }
    if (hx_ao_state.cvs_dirty) hx_ao_present_canvas(now);
    return busy;
}
static void ao_show_elapsed(uint64_t ms) {
    bool turned = (ms / 1000u) != (hx_ao_state.cv.elapsed_ms / 1000u);
    hx_ao_state.cv.elapsed_ms = ms;
    if (turned && hx_ao_state.cv.mode == AC_REC) (void)ac_view_layout(&hx_ao_state.cv, &hx_ao_gfx, hx_ao_state.cv.drop_max, true);
}
void hx_ao_frame_at(double now_sec) {
    uint64_t now = (uint64_t)(now_sec * 1000.0);
    int need = (hx_ao_state.rec_active && hx_ao_cvs_hwnd && ao_tick_canvas(now)) ? AC_FRAMES_SPRING : AC_FRAMES_NONE;
    if (hx_ao_state.has_cap) {
        if (hx_ao_state.rec_active && !hx_ao_state.have_elapsed && now >= hx_ao_state.opened_at) ao_show_elapsed(now - hx_ao_state.opened_at);
        int cn = ac_view_step(&hx_ao_state.cv, now_sec);
        if (cn > need) need = cn;
        if (ac_stage_gone(&hx_ao_state.cv.stage)) { hx_ao_teardown(); return; }
        if (hx_ao_state.drop_room && !hx_ao_state.cv.drop_open && !hx_ao_state.cv.always_open && hx_ao_state.cv.stage.h.x == AC_H) hx_ao_place_capsule(true);
        hx_ao_present_capsule();
    }
    ao_set_pace(need);
    hx_ao_arm_deadline();
}
static uint64_t ao_min_u64(uint64_t a, uint64_t b) { return a < b ? a : b; }
static uint64_t ao_max_u64(uint64_t a, uint64_t b) { return a > b ? a : b; }
uint64_t hx_ao_next_deadline(uint64_t now) {
    if (!hx_ao_state.has_cap) return 0;
    if (hx_ao_state.dismissing) return hx_ao_state.turn_at + AO_STALL_MS;
    const AcView *cv = &hx_ao_state.cv;
    uint64_t at = hx_ao_state.copied_until ? hx_ao_state.copied_until : UINT64_MAX;
    uint64_t seen = ao_max_u64(hx_ao_state.res_shown_at, hx_ao_state.hover_left_at);
    if (cv->stage.alpha.x < 1.0) at = ao_min_u64(at, hx_ao_state.turn_at + AO_STALL_MS);
    if (cv->drop_open) {
        double half = AC_CARET_HALF * 1000.0, from = cv->picker.caret_origin_sec * 1000.0;
        double since = fmax(0.0, (double)now - from);
        if (since < AC_CARET_REST * 1000.0) at = ao_min_u64(at, (uint64_t)ceil(from + (floor(since / half) + 1.0) * half));
    }
    if (cv->mode == AC_PROCESSING || cv->mode == AC_SENDING)
        at = ao_min_u64(at, hx_ao_state.res_shown_at + (hx_ao_state.local_proc ? 8000u : 45000u));
    else if (cv->mode == AC_SENT && cv->always_open) { /* paused while configuring Always… */ }
    else if (cv->mode == AC_SENT && cv->undo_window_ms > 0)
        at = ao_min_u64(at, cv->undo_held ? hx_ao_state.undo_limit - ao_min_u64(hx_ao_state.undo_limit, cv->undo_held_left_ms) : cv->undo_until_ms);
    else if (!hx_ao_state.held) {
        if (cv->mode == AC_REC && cv->confirm_discard) at = ao_min_u64(at, ao_max_u64(hx_ao_state.confirm_at, hx_ao_state.hover_left_at) + 4000u);
        else if (cv->mode == AC_SAVED && !cv->drop_open) at = ao_min_u64(at, seen + 25000u);
        else if (cv->mode == AC_SENT) at = ao_min_u64(at, seen + 4000u);
        else if (cv->mode == AC_ERROR) at = ao_min_u64(at, seen + 6500u);
    }
    return at == UINT64_MAX ? 0 : at;
}
void hx_ao_arm_deadline(void) {
    uint64_t now = hx_ao_now_ms(), at = hx_ao_next_deadline(now);
    if (at == hx_ao_state.deadline_at) return;
    hx_ao_state.deadline_at = at;
#ifdef HEX_WIN_OVERLAY_TEST
    if (hx_ao_test_headless) return;
#endif
    HWND h = hx_ao_cap_hwnd ? hx_ao_cap_hwnd : hx_ao_cvs_hwnd;
    if (!h) return;
    if (at == 0) { KillTimer(h, AO_TMR_DEADLINE); return; }
    hx_ao_state.tmr_hwnd = h;
    uint64_t wait = at > now ? (at - now) : 1u;
    SetTimer(h, AO_TMR_DEADLINE, (UINT)(wait > 600000u ? 600000u : wait), NULL);
}
void hx_ao_hold_undo(bool on, uint64_t now) {
    AcView *cv = &hx_ao_state.cv;
    if (cv->undo_held == on) return;
    if (on) {
        uint64_t left = now < cv->undo_until_ms ? (cv->undo_until_ms - now) : 0u;
        if (!cv->always_open && now + left >= hx_ao_state.undo_limit) return;
        cv->undo_held_left_ms = left;
    } else {
        cv->undo_until_ms = ao_min_u64(now + cv->undo_held_left_ms, hx_ao_state.undo_limit);
    }
    cv->undo_held = on;
    hx_ao_run_frames();
}
void hx_ao_capsule_pointer(bool inside, POINT ms) {
    HgPt at = { (float)ms.x, (float)ms.y };
    if (!inside) hx_ao_state.rest_at = at;
    bool on = ao_holds(inside, hx_ao_state.held, hx_ao_state.rest_at, at);
    if (on == hx_ao_state.held) return;
    uint64_t now = hx_ao_now_ms();
    hx_ao_state.held = on;
    if (!on) hx_ao_state.hover_left_at = now;
    if (hx_ao_state.has_cap && hx_ao_state.cv.mode == AC_SENT && hx_ao_state.cv.undo_window_ms > 0) hx_ao_hold_undo(on || hx_ao_state.cv.always_open, now);
    hx_ao_arm_deadline();
}
void hx_ao_run_deadlines(uint64_t now) {
    if (!hx_ao_state.has_cap) return;
    AcView *cv = &hx_ao_state.cv;
    if (hx_ao_state.dismissing) { if (now >= hx_ao_state.turn_at + AO_STALL_MS) hx_ao_teardown(); return; }
    if (cv->stage.alpha.x < 1.0 && now >= hx_ao_state.turn_at + AO_STALL_MS) { ac_stage_settle(&cv->stage); hx_ao_present_capsule(); }
    uint64_t seen = ao_max_u64(hx_ao_state.res_shown_at, hx_ao_state.hover_left_at);
    uint64_t idle = (hx_ao_state.held || now < seen) ? 0u : (now - seen);
    if (cv->drop_open) { cv->clock = (double)now / 1000.0; hx_ao_present_capsule(); }
    if (hx_ao_state.copied_until && now >= hx_ao_state.copied_until) { hx_ao_state.copied_until = 0; cv->copied = false; hx_ao_relayout_capsule(true); }
    if (cv->mode == AC_REC) {
        if (cv->confirm_discard && !hx_ao_state.held && now >= ao_max_u64(hx_ao_state.confirm_at, hx_ao_state.hover_left_at) + 4000u) {
            cv->confirm_discard = false; hx_ao_relayout_capsule(true);
        }
    } else if (cv->mode == AC_PROCESSING || cv->mode == AC_SENDING) {
        if (now >= hx_ao_state.res_shown_at + (hx_ao_state.local_proc ? 8000u : 45000u)) ao_dismiss_result(false);
    } else if (cv->mode == AC_SENT && cv->always_open) {
        // Paused while the inline Always… configurator is open.
    } else if (cv->mode == AC_SENT && cv->undo_window_ms > 0) {
        if (cv->undo_held && now + cv->undo_held_left_ms >= hx_ao_state.undo_limit) hx_ao_hold_undo(false, now);
        else if (!ac_undo_active(cv, now)) {
            cv->undo_window_ms = 0;
            hx_ao_state.res_shown_at = cv->always_state == 1 ? now : (now > 2500u ? now - 2500u : 0u);
            hx_ao_relayout_capsule(true);
        }
    } else if ((cv->mode == AC_SAVED && !cv->drop_open && idle >= 25000u) ||
               (cv->mode == AC_SENT && idle >= 4000u) || (cv->mode == AC_ERROR && idle >= 6500u)) {
        ao_dismiss_result(true);
    }
}

// ---- Capsule window, placement, actions & lifecycle ----
static RECT ao_cap_work_area(void) {
    POINT pt = hx_ao_state.placed_ok ? (POINT){ (LONG)lroundf(hx_ao_state.anchor_x), (LONG)lroundf(hx_ao_state.anchor_top) }
                              : (POINT){ (hx_ao_state.screen_rc.left + hx_ao_state.screen_rc.right) / 2,
                                         (hx_ao_state.screen_rc.top + hx_ao_state.screen_rc.bottom) / 2 };
    RECT wa; hg_win_work_area(pt, &wa); return wa;
}
bool hx_ao_build_capsule(uint64_t req_seq) {
    if (hx_ao_cap_hwnd) return true;
    hx_win_init_once(); hx_ao_reg_classes();
    float W = AC_SAVED_MAX_W + 2.0f * AC_PAD_X, H = AC_H + AC_PAD_TOP + AC_PAD_BOT;
    HWND h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                             AO_CAP_CLASS, L"Blood Hex Annotate Capsule", WS_POPUP,
                             hx_ao_state.screen_rc.left, hx_ao_state.screen_rc.top, (int)W, (int)H,
                             NULL, NULL, GetModuleHandleW(NULL), NULL);
    if (!h) return false;
    hg_win_apply_layered(h, true); // Capsule is always excluded from capture (NSWindowSharingNone).
    AcquireSRWLockExclusive(&hx_ao_mu);
    bool cur = (req_seq == 0 || (req_seq == hx_ao_open_seq && req_seq > hx_ao_close_seq));
    if (cur) { hx_ao_cap_hwnd = h; hx_ao_tid = GetCurrentThreadId(); }
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (!cur) { DestroyWindow(h); return false; }
    hx_ao_state.cap_dpi = hg_win_dpi(h); hx_ao_state.cap_w_dip = W; hx_ao_state.cap_h_dip = H;
    hx_ao_state.placed_ok = hx_ao_state.drop_room = hx_ao_state.cap_visible = false;
    ac_view_init(&hx_ao_state.cv, hx_win_apps_use_dark_theme());
    hx_ao_state.has_cap = true;
    hx_ao_sync_hook_flags();
    return true;
}
void hx_ao_place_capsule(bool anim) {
    if (!hx_ao_cap_hwnd || !hx_ao_state.has_cap || hx_ao_state.cap_dragging) return;
    RECT wa = ao_cap_work_area();
    float sc = hx_ao_state.cap_dpi > 0 ? (hx_ao_state.cap_dpi / 96.0f) : 1.0f;
    bool first = !hx_ao_state.placed_ok;
    if (first) { hx_ao_state.anchor_x = (float)(wa.left + wa.right) * 0.5f; hx_ao_state.anchor_top = (float)wa.top + AC_TOP_GAP * sc; }
    bool sheet_open = hx_ao_state.cv.drop_open || hx_ao_state.cv.always_open;
    hx_ao_state.drop_room = sheet_open || hx_ao_state.cv.stage.h.x > AC_H;
    float below = hx_ao_state.drop_room ? ceilf((float)fmax(hx_ao_state.cv.stage.h.x, hx_ao_state.cv.stage.h.to) - AC_H) + 8.0f : 0.0f;
    float half = ((float)hx_ao_state.cv.stage.w.to * 0.5f + 12.0f) * sc;
    float minx = (float)wa.left + half, maxx = fmaxf(minx, (float)wa.right - half);
    float x = hg_clampf(hx_ao_state.anchor_x, minx, maxx);
    float maxt = fmaxf((float)wa.top + 4.0f * sc, (float)wa.bottom - (8.0f + AC_H + (sheet_open ? below : 0.0f)) * sc);
    float top = hg_clampf(hx_ao_state.anchor_top, (float)wa.top + 4.0f * sc, maxt);
    float W = AC_SAVED_MAX_W + 2.0f * AC_PAD_X, H = AC_PAD_TOP + AC_H + below + AC_PAD_BOT;
    int pw = (int)lroundf(W * sc), ph = (int)lroundf(H * sc);
    int nx = (int)lroundf(x - (float)pw * 0.5f), ny = (int)lroundf(top - AC_PAD_TOP * sc);
    if (first || !anim) hx_ao_state.cv.stage.dx = hx_ao_state.cv.stage.dy = hg_at(0.0);
    else {
        hx_ao_state.cv.stage.dx.x += (double)(hx_ao_state.cap_x - nx) / sc;
        hx_ao_state.cv.stage.dy.x += (double)(hx_ao_state.cap_y - ny) / sc;
    }
    hx_ao_state.cap_w_dip = W; hx_ao_state.cap_h_dip = H; hx_ao_state.cap_x = nx; hx_ao_state.cap_y = ny; hx_ao_state.placed_ok = true;
    SetWindowPos(hx_ao_cap_hwnd, HWND_TOPMOST, nx, ny, pw, ph, SWP_NOACTIVATE);
    hx_ao_state.placed_rc = (RECT){ nx, ny, nx + pw, ny + ph };
}
void hx_ao_relayout_capsule(bool anim) {
    if (!hx_ao_cap_hwnd || !hx_ao_state.has_cap || hx_ao_state.dismissing) return;
    RECT wa = ao_cap_work_area();
    float sc = hx_ao_state.cap_dpi > 0 ? (hx_ao_state.cap_dpi / 96.0f) : 1.0f;
    float room = (float)(wa.right - wa.left) / sc - 24.0f;
    hx_ao_state.cv.stage.reduced = hg_reduce_motion();
    (void)ac_view_layout(&hx_ao_state.cv, &hx_ao_gfx, fminf(AC_SAVED_MAX_W, fmaxf(160.0f, room)), anim);
    hx_ao_place_capsule(anim);
    hx_ao_present_capsule();
    hx_ao_run_frames();
    hx_ao_arm_deadline();
}
void hx_ao_send_session(uint64_t orig_idx, bool remember) {
    if (orig_idx >= ANNOT_ACT_SEND_SPAN) return;
    hx_ao_push_result_action((remember ? ANNOT_ACT_SEND_ALWAYS : ANNOT_ACT_SEND) + orig_idx);
    hx_ao_set_drop_open(false, true);
}
void hx_ao_set_always_open(bool open, bool anim) {
    if (!hx_ao_state.has_cap || hx_ao_state.cv.always_open == open) return;
    AcView *cv = &hx_ao_state.cv;
    if (open && (cv->mode != AC_SENT || cv->always_state <= 0 || cv->always_pop.scope_n == 0)) return;
    uint64_t now = hx_ao_now_ms();
    cv->always_open = open;
    if (open) {
        cv->sheet_is_always = true;
        ac_always_reset_open(&cv->always_pop, cv->always_state);
        if (cv->undo_window_ms > 0) hx_ao_hold_undo(true, now);
    } else {
        hx_ao_state.res_shown_at = hx_ao_state.hover_left_at = now;
        if (cv->mode == AC_SENT && cv->undo_window_ms > 0 && !hx_ao_state.held) {
            hx_ao_hold_undo(false, now);
            if (!ac_undo_active(cv, now)) cv->undo_window_ms = 0u;
        }
    }
    cv->always_pop.open.to = open ? 1.0 : 0.0;
    if (!anim) { cv->always_pop.open = hg_at(open ? 1.0 : 0.0); cv->always_pop.wait = 0.0; }
    hx_ao_sync_hooks();
    hx_ao_relayout_capsule(anim);
}
static void ao_commit_always(void) {
    if (!hx_ao_state.has_cap || !hx_ao_state.cv.always_open || hx_ao_state.cv.mode != AC_SENT) return;
    AcAlwaysPop *ap = &hx_ao_state.cv.always_pop;
    if (hx_ao_state.cv.always_state == 1 || ac_always_changed(ap)) {
        int s = ap->sel_scope, d = ap->sel_dest;
        if (s >= 0 && s < AC_MAX_ALWAYS_SCOPES && d >= 0 && d < AC_MAX_ALWAYS_DESTS &&
            s < ap->scope_n && (ap->dest_n == 0 ? d == 0 : d < ap->dest_n)) {
            hx_ao_push_result_action((uint64_t)ANNOT_ACT_ALWAYS_SAVE_BASE + (uint64_t)s * 4u + (uint64_t)d);
        }
    }
    hx_ao_set_always_open(false, true);
}
void hx_ao_set_drop_open(bool open, bool anim) {
    if (!hx_ao_state.has_cap || hx_ao_state.cv.drop_open == open) return;
    if (open && (hx_ao_state.cv.mode != AC_SAVED || hx_ao_state.cv.picker.all_n == 0)) return;
    hx_ao_state.cv.drop_open = open; hx_ao_state.cv.scroll_by = 0.0f;
    if (open) { hx_ao_state.cv.sheet_is_always = false; ac_picker_reset_open(&hx_ao_state.cv.picker, hg_now_sec()); }
    hx_ao_state.cv.picker.open.to = hx_ao_state.cv.picker.turn.to = open ? 1.0 : 0.0;
    if (!anim) hx_ao_state.cv.picker.open = hx_ao_state.cv.picker.turn = hg_at(open ? 1.0 : 0.0);
    hx_ao_sync_hooks();
    hx_ao_relayout_capsule(anim);
}
void hx_ao_handle_picker_vk(UINT vk, bool ctrl, bool shift) {
    if (!hx_ao_state.has_cap || hx_ao_state.dismissing) return;
    if (hx_ao_state.cv.always_open) {
        bool cl = false, cm = false;
        if (!ac_always_handle_vk(&hx_ao_state.cv.always_pop, vk, &cl, &cm)) return;
        if (cl) hx_ao_set_always_open(false, true);
        else if (cm) ao_commit_always();
        else { ac_fit_sheet_gfx(&hx_ao_state.cv, &hx_ao_gfx); hx_ao_present_capsule(); hx_ao_run_frames(); }
        return;
    }
    if (!hx_ao_state.cv.drop_open) return;
    bool cl = false, sd = false, rm = false;
    if (!ac_picker_handle_vk(&hx_ao_state.cv.picker, vk, ctrl, shift, hg_now_sec(), &cl, &sd, &rm)) return;
    if (cl) hx_ao_set_drop_open(false, true);
    else if (sd) { const AcSessionRow *r = ac_picker_selected(&hx_ao_state.cv.picker); if (r) hx_ao_send_session(r->orig_index, rm); }
    else { ac_fit_sheet(&hx_ao_state.cv); hx_ao_place_capsule(true); hx_ao_run_frames(); hx_ao_arm_deadline(); }
}
void hx_ao_handle_picker_char(wchar_t ch) {
    if (!hx_ao_state.has_cap || !hx_ao_state.cv.drop_open || hx_ao_state.dismissing) return;
    if (ac_picker_handle_char(&hx_ao_state.cv.picker, ch, hg_now_sec())) {
        ac_fit_sheet(&hx_ao_state.cv); hx_ao_place_capsule(true); hx_ao_run_frames(); hx_ao_arm_deadline();
    }
}
void hx_ao_capsule_hit(int hit, bool shift) {
    if (!hx_ao_state.has_cap || hx_ao_state.dismissing) return;
    AcView *cv = &hx_ao_state.cv;
    if (hit >= AC_HIT_ROW) {
        int fi = hit - AC_HIT_ROW;
        if (cv->mode == AC_SAVED && fi < cv->picker.filt_n)
            hx_ao_send_session(cv->picker.all[cv->picker.filt[fi]].orig_index, shift || cv->picker.always_checked);
        return;
    }
    switch (hit) {
    case AC_HIT_PEN: hx_ao_set_pen(!hx_ao_state.pen_toggle, true); break;
    case AC_HIT_STOP: if (hx_ao_set_action_for(hx_ao_state.open_seq, ANNOT_ACT_DONE)) hx_ao_state.stop_requested = true; break;
    case AC_HIT_X: case AC_HIT_KEEP:
        cv->confirm_discard = (hit == AC_HIT_X); hx_ao_state.confirm_at = hx_ao_now_ms(); hx_ao_relayout_capsule(true); break;
    case AC_HIT_DISCARD:
        if (hx_ao_set_action_for(hx_ao_state.open_seq, ANNOT_ACT_CANCEL)) { hx_ao_clear_strokes(); hx_ao_present_canvas(hx_ao_now_ms()); } break;
    case AC_HIT_THUMB: hx_ao_push_result_action(ANNOT_ACT_INSPECT); break;
    case AC_HIT_COPY:
        hx_ao_push_result_action(ANNOT_ACT_COPY); cv->copied = true; hx_ao_state.copied_until = hx_ao_now_ms() + 1400u; hx_ao_relayout_capsule(true); break;
    case AC_HIT_SEND:
        if (cv->picker.all_n > 0) hx_ao_send_session(cv->picker.all[0].orig_index, shift || (cv->drop_open && cv->picker.always_checked));
        break;
    case AC_HIT_CHEVRON: hx_ao_set_drop_open(!cv->drop_open, true); break;
    case AC_HIT_ALWAYS_TOGGLE: cv->picker.always_checked = !cv->picker.always_checked; hx_ao_run_frames(); break;
    case AC_HIT_ALWAYS_POST:
        if (cv->mode != AC_SENT || cv->always_state <= 0) break;
        if (cv->always_pop.scope_n > 0) hx_ao_set_always_open(!cv->always_open, true);
        else if (cv->always_state == 1) hx_ao_push_result_action(ANNOT_ACT_ALWAYS);
        break;
    case AC_HIT_ALWAYS_LEFT:
        if (!cv->always_open) break;
        if (cv->always_state == 2) hx_ao_push_result_action(ANNOT_ACT_ALWAYS_REMOVE);
        hx_ao_set_always_open(false, true);
        break;
    case AC_HIT_ALWAYS_SAVE: ao_commit_always(); break;
    case AC_HIT_UNDO: if (cv->mode == AC_SENT && cv->undo_window_ms > 0) hx_ao_push_result_action(ANNOT_ACT_UNDO); break;
    case AC_HIT_DISMISS: ao_dismiss_result(true); break;
    default:
        if (cv->always_open && hit >= AC_HIT_ALWAYS_SCOPE && hit < AC_HIT_ALWAYS_SCOPE + AC_MAX_ALWAYS_SCOPES) {
            int si = hit - AC_HIT_ALWAYS_SCOPE;
            if (si < cv->always_pop.scope_n) {
                cv->always_pop.sel_scope = si;
                ac_fit_sheet_gfx(cv, &hx_ao_gfx); hx_ao_present_capsule(); hx_ao_run_frames();
            }
        } else if (cv->always_open && hit >= AC_HIT_ALWAYS_DEST && hit < AC_HIT_ALWAYS_DEST + AC_MAX_ALWAYS_DESTS) {
            int di = hit - AC_HIT_ALWAYS_DEST;
            if (di < cv->always_pop.dest_n) {
                cv->always_pop.sel_dest = di;
                ac_fit_sheet_gfx(cv, &hx_ao_gfx); hx_ao_present_capsule(); hx_ao_run_frames();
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
    AcquireSRWLockShared(&hx_ao_mu); HWND h = hx_ao_cap_hwnd; ReleaseSRWLockShared(&hx_ao_mu);
    if (!h || !PostMessageW(h, AO_WM_THUMB, 0, (LPARAM)m)) { aw_img_free(&m->img); free(m->path); free(m); }
    return 0;
}
static void ao_load_thumb(const wchar_t *path) {
    const wchar_t *p = ac_ws(path);
    if (hx_ao_state.thumb_path && !wcscmp(hx_ao_state.thumb_path, p)) return;
    ac_set_wstr(&hx_ao_state.thumb_path, p);
    uint64_t gen = ++hx_ao_state.thumb_gen;
    aw_img_free(&hx_ao_state.cv.thumb); hx_ao_state.cv.thumb_in = hg_at(0.0); hx_ao_state.cv.thumb_slot = p[0] != 0;
    if (!p[0]) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (hx_ao_test_headless) {
        IWICImagingFactory *fac = aw_make_factory();
        if (fac) { (void)aw_load_image(fac, p, NULL, 0, 240u, &hx_ao_state.cv.thumb); AW_REL(fac); }
        hx_ao_state.cv.thumb_slot = hx_ao_state.cv.thumb.px != NULL;
        hx_ao_state.cv.thumb_in = hg_at(hx_ao_state.cv.thumb_slot ? 1.0 : 0.0);
        return;
    }
#endif
    AoThumbMsg *m = (AoThumbMsg *)calloc(1, sizeof(*m));
    if (!m || !(m->path = ac_wdup(p))) { free(m); hx_ao_state.cv.thumb_slot = false; return; }
    m->gen = gen;
    HANDLE th = CreateThread(NULL, 0, ao_thumb_thread, m, 0, NULL);
    if (th) CloseHandle(th); else { free(m->path); free(m); hx_ao_state.cv.thumb_slot = false; }
}
static void ao_stop_rec_parts(void) {
    if (hx_ao_state.active) hx_ao_end_stroke();
    hx_ao_state.rec_active = hx_ao_state.ptr_armed = hx_ao_state.ptr_laser = hx_ao_state.pen_toggle = hx_ao_state.hold_draw = hx_ao_state.cvs_visible = false;
    hx_ao_clear_strokes();
    AcquireSRWLockExclusive(&hx_ao_mu);
    HWND h = hx_ao_cvs_hwnd; hx_ao_cvs_hwnd = NULL;
    if (!hx_ao_cap_hwnd) hx_ao_tid = 0;
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (h) {
        if (hx_ao_state.tmr_hwnd == h) { KillTimer(h, AO_TMR_FRAME); KillTimer(h, AO_TMR_DEADLINE); hx_ao_state.tmr_hwnd = NULL; hx_ao_state.pace = AC_FRAMES_NONE; hx_ao_state.deadline_at = 0; }
        DestroyWindow(h);
    }
    if (hx_ao_state.pen_cur) { DestroyCursor(hx_ao_state.pen_cur); hx_ao_state.pen_cur = NULL; hx_ao_state.pen_cur_dpi = 0; }
    hg_surf_free(&hx_ao_cvs_surf);
    if (hx_ao_state.has_cap) hx_ao_state.cv.rec_live = false;
    hx_ao_sync_hooks(); hx_ao_sync_pen();
}
void hx_ao_teardown(void) {
    hx_ao_unhook();
    if (hx_ao_state.active) hx_ao_end_stroke();
    hx_ao_clear_strokes();
    AcquireSRWLockExclusive(&hx_ao_mu);
    HWND ch = hx_ao_cvs_hwnd, ph = hx_ao_cap_hwnd;
    hx_ao_cvs_hwnd = hx_ao_cap_hwnd = NULL; hx_ao_tid = 0;
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (ch) { KillTimer(ch, AO_TMR_FRAME); KillTimer(ch, AO_TMR_DEADLINE); DestroyWindow(ch); }
    if (ph) { KillTimer(ph, AO_TMR_FRAME); KillTimer(ph, AO_TMR_DEADLINE); DestroyWindow(ph); }
    if (hx_ao_state.pen_cur) { DestroyCursor(hx_ao_state.pen_cur); hx_ao_state.pen_cur = NULL; }
    free(hx_ao_state.thumb_path);
    uint64_t tgen = hx_ao_state.thumb_gen + 1u;
    ac_view_free(&hx_ao_state.cv);
    memset(&hx_ao_state, 0, sizeof(hx_ao_state));
    hx_ao_state.thumb_gen = tgen; hx_ao_state.cv.laid_mode = -1;
    hg_surf_free(&hx_ao_cvs_surf); hg_surf_free(&hx_ao_cap_surf); hg_gfx_free(&hx_ao_gfx);
    hx_ao_sync_hook_flags();
}
static void ao_dismiss_result(bool emit) {
    if (emit) hx_ao_push_result_action(ANNOT_ACT_DISMISS);
    if (hx_ao_state.dismissing || !hx_ao_cap_hwnd) return;
    if (!hx_ao_state.cap_visible) { hx_ao_teardown(); return; }
    hx_ao_set_drop_open(false, true);
    hx_ao_set_always_open(false, true);
    hx_ao_state.dismissing = true; hx_ao_state.turn_at = hx_ao_now_ms();
    ac_view_clear(&hx_ao_state.cv); ac_stage_leave(&hx_ao_state.cv.stage);
    hx_ao_sync_hooks(); hx_ao_run_frames(); hx_ao_arm_deadline();
}
static void ao_show_result(int kind, const wchar_t *t, const wchar_t *d, const wchar_t *p, const wchar_t *s) {
    if (hx_ao_state.rec_active) ao_stop_rec_parts();
    bool fresh = (hx_ao_cap_hwnd == NULL);
    if (!hx_ao_build_capsule(0u)) return;
    AcView *cv = &hx_ao_state.cv; uint64_t now = hx_ao_now_ms();
    bool news = !hx_ao_state.dismissing && cv->mode == kind && !fresh;
    bool counting = news && kind == AC_SENT && !wcscmp(ac_ws(cv->title), ac_ws(t)) && ac_undo_active(cv, now);
    if (!news) { hx_ao_state.copied_until = 0; cv->copied = false; cv->pressed = AC_HIT_NONE; }
    hx_ao_state.dismissing = hx_ao_state.local_proc = false; hx_ao_state.res_shown_at = hx_ao_state.hover_left_at = now;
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
        hx_ao_state.undo_limit = cv->undo_until_ms + AO_UNDO_STRETCH_MS;
        cv->undo_held = hx_ao_state.held = false;
        POINT ms = { 0, 0 }; (void)GetCursorPos(&ms); hx_ao_state.rest_at = (HgPt){ (float)ms.x, (float)ms.y };
    }
    ac_parsed_free(&ps);
    if (cv->drop_open && (kind != AC_SAVED || cv->picker.all_n == 0)) hx_ao_set_drop_open(false, true);
    if (cv->always_open && (kind != AC_SENT || cv->always_state <= 0 || cv->always_pop.scope_n == 0)) hx_ao_set_always_open(false, true);
    ac_stage_enter(&cv->stage); hx_ao_state.turn_at = now;
    hx_ao_relayout_capsule(!fresh);
#ifdef HEX_WIN_OVERLAY_TEST
    if (!hx_ao_test_headless)
#endif
    { ShowWindow(hx_ao_cap_hwnd, SW_SHOWNOACTIVATE); hx_ao_state.cap_visible = true; hx_ao_present_capsule(); }
    hx_ao_sync_hooks(); hx_ao_run_frames();
}
void hx_ao_set_result_on_ui(uint64_t kind, const wchar_t *t, const wchar_t *d, const wchar_t *p, const wchar_t *s) {
    if (kind == 0) { hx_ao_state.stop_requested = false; if (!hx_ao_state.rec_active && hx_ao_cap_hwnd) ao_dismiss_result(false); return; }
    int old_m = hx_ao_state.has_cap ? hx_ao_state.cv.mode : AC_REC;
    AcquireSRWLockExclusive(&hx_ao_mu);
    hx_ao_ring_filter_locked(((kind == AC_SAVED && old_m == AC_SAVED) || (kind == AC_SENT && old_m == AC_SENT)) ? 1 : 2);
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (!hx_ao_cap_hwnd && !hx_ao_cvs_hwnd) {
        POINT mp = { 0, 0 }; (void)GetCursorPos(&mp);
        MONITORINFO mi = { .cbSize = sizeof(mi) };
        HMONITOR mon = MonitorFromPoint(mp, MONITOR_DEFAULTTOPRIMARY);
        hx_ao_state.screen_rc = (mon && GetMonitorInfoW(mon, &mi)) ? mi.rcMonitor : (RECT){ 0, 0, 1920, 1080 };
    }
    ao_show_result((int)kind, t, d, p, s);
}
void hx_ao_close_on_ui(uint64_t close_seq) {
    if (hx_ao_state.open_seq > close_seq) return;
    if (hx_ao_state.has_cap && !hx_ao_state.dismissing && (hx_ao_state.cv.mode != AC_REC || hx_ao_state.stop_requested)) {
        if (hx_ao_state.rec_active) ao_stop_rec_parts();
        hx_ao_state.open_seq = 0;
        if (hx_ao_state.cv.mode == AC_REC) { ao_show_result(AC_PROCESSING, L"Processing\u2026", L"", L"", L""); hx_ao_state.local_proc = true; hx_ao_arm_deadline(); }
        return;
    }
    ao_stop_rec_parts(); hx_ao_state.open_seq = 0;
    if (!hx_ao_cap_hwnd || !hx_ao_state.cap_visible) hx_ao_teardown();
    else ao_dismiss_result(false);
}
void hx_ao_apply_update_on_ui(uint64_t open_seq, uint64_t seq, uint64_t elapsed_ms, float mic) {
    AcquireSRWLockShared(&hx_ao_mu);
    bool ok = (open_seq != 0 && open_seq == hx_ao_open_seq && seq == hx_ao_seq && open_seq > hx_ao_close_seq);
    uint64_t cseq = hx_ao_close_seq;
    ReleaseSRWLockShared(&hx_ao_mu);
    if (cseq > open_seq) { hx_ao_close_on_ui(cseq); return; }
    if (!ok || hx_ao_state.open_seq != open_seq) return;
    hx_ao_state.have_elapsed = true;
    if (!hx_ao_state.has_cap || hx_ao_state.cv.mode != AC_REC || !hx_ao_state.rec_active) return;
    ac_meter_feed(&hx_ao_state.cv.meter, (double)mic);
    ao_show_elapsed(elapsed_ms);
    if (hx_ao_state.pace == AC_FRAMES_NONE) hx_ao_run_frames();
}
static bool ao_fail_open_seq(uint64_t seq) {
    AcquireSRWLockExclusive(&hx_ao_mu);
    if (seq == hx_ao_open_seq && seq > hx_ao_close_seq) hx_ao_close_seq = seq;
    bool newer = (hx_ao_open_seq > seq && hx_ao_open_seq > hx_ao_close_seq);
    ReleaseSRWLockExclusive(&hx_ao_mu);
    return newer;
}
bool hx_ao_open_on_ui(uint64_t seq, double x, double y, double w, double h, uint64_t flags) {
    AcquireSRWLockShared(&hx_ao_mu);
    bool cur = (seq == hx_ao_open_seq && seq > hx_ao_close_seq);
    ReleaseSRWLockShared(&hx_ao_mu);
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
    bool same_mon = hx_ao_cap_hwnd && MonitorFromWindow(hx_ao_cap_hwnd, MONITOR_DEFAULTTONULL) == mon;
    bool cvs_only = (flags & ANNOT_F_CANVAS_ONLY) != 0;
    if (hx_ao_state.rec_active) ao_stop_rec_parts();
    if (hx_ao_cap_hwnd && (cvs_only || !same_mon)) hx_ao_teardown();

    hx_win_init_once(); hx_ao_reg_classes();
    bool pt_mode = (flags & ANNOT_F_PASSTHROUGH) != 0, hide = (flags & ANNOT_F_HIDE_FROM_REC) != 0;
    DWORD ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE |
               (pt_mode ? WS_EX_TRANSPARENT : 0u);
    HWND ch = CreateWindowExW(ex, AO_CVS_CLASS, L"Blood Hex Annotate Canvas", WS_POPUP,
                              sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top,
                              NULL, NULL, GetModuleHandleW(NULL), NULL);
    if (!ch) { (void)ao_fail_open_seq(seq); return false; }
    hg_win_apply_layered(ch, hide); // Visible to capture unless ANNOT_F_HIDE_FROM_REC is set.
    AcquireSRWLockExclusive(&hx_ao_mu);
    cur = (seq == hx_ao_open_seq && seq > hx_ao_close_seq);
    if (cur) { hx_ao_cvs_hwnd = ch; hx_ao_tid = GetCurrentThreadId(); }
    ReleaseSRWLockExclusive(&hx_ao_mu);
    if (!cur) { DestroyWindow(ch); return false; }

    float dpi = hg_win_dpi(ch), sc = dpi / 96.0f;
    double fw = full ? (double)(sr.right - sr.left) : w, fh = full ? (double)(sr.bottom - sr.top) : h;
    double rx = full ? 0.0 : (x - (double)sr.left), ry = full ? 0.0 : (y - (double)sr.top);
    uint64_t now = hx_ao_now_ms();
    hx_ao_state.open_seq = seq; hx_ao_state.cap_start = hx_ao_state.opened_at = now;
    hx_ao_state.screen_rc = sr; hx_ao_state.cvs_dpi = dpi;
    hx_ao_state.target_rc = hg_rc((float)(rx / sc), (float)(ry / sc), (float)(fw / sc), (float)(fh / sc));
    hx_ao_state.target_fw = (long long)llround(fmax(1.0, fw / sc));
    hx_ao_state.target_fh = (long long)llround(fmax(1.0, fh / sc));
    hx_ao_state.passthrough = pt_mode; hx_ao_state.hide_from_rec = hide; hx_ao_state.canvas_only = cvs_only;
    hx_ao_state.rec_active = true; hx_ao_state.pen_toggle = (!pt_mode && !cvs_only);
    hx_ao_state.hold_draw = hx_ao_state.stop_requested = hx_ao_state.have_elapsed = hx_ao_state.dismissing = false;
    hx_ao_state.ptr_armed = hx_ao_state.ptr_laser = hx_ao_state.ptr_in = hx_ao_state.ptr_has_anchor = false;
    hx_ao_state.wait_shift_up = (hx_ao_read_mods() & AO_MOD_SHIFT) != 0;
    hx_ao_state.glow_live = !cvs_only; hx_ao_state.cvs_dirty = true;

    if (!cvs_only) {
        bool morph = (hx_ao_cap_hwnd != NULL);
        if (morph) {
            hx_ao_set_drop_open(false, true);
            hx_ao_set_always_open(false, true);
            hx_ao_state.cv.confirm_discard = hx_ao_state.cv.copied = hx_ao_state.cv.undo_held = false;
            hx_ao_state.cv.undo_window_ms = hx_ao_state.cv.elapsed_ms = 0; hx_ao_state.cv.always_state = 0; hx_ao_state.cv.pressed = AC_HIT_NONE;
        } else if (!hx_ao_build_capsule(seq)) {
            if (!ao_fail_open_seq(seq)) hx_ao_teardown();
            return false;
        }
        AcquireSRWLockShared(&hx_ao_mu);
        bool still_cur = (seq == hx_ao_open_seq && seq > hx_ao_close_seq);
        bool newer = (hx_ao_open_seq > seq && hx_ao_open_seq > hx_ao_close_seq);
        ReleaseSRWLockShared(&hx_ao_mu);
        if (!still_cur) { if (!newer) hx_ao_teardown(); return false; }
        hx_ao_state.cv.dark = hx_win_apps_use_dark_theme();
        hx_ao_state.cv.mode = AC_REC; hx_ao_state.cv.rec_live = true;
        memset(&hx_ao_state.cv.meter, 0, sizeof(hx_ao_state.cv.meter));
        ac_stage_enter(&hx_ao_state.cv.stage); hx_ao_state.turn_at = now;
        hx_ao_relayout_capsule(morph); hx_ao_sync_pen();
    }
    hx_ao_apply_mouse_mode();
#ifdef HEX_WIN_OVERLAY_TEST
    if (!hx_ao_test_headless)
#endif
    {
        ShowWindow(ch, SW_SHOWNOACTIVATE); hx_ao_state.cvs_visible = true;
        hx_ao_state.cvs_dirty = true; hx_ao_present_canvas(now);
        if (hx_ao_cap_hwnd) {
            SetWindowPos(hx_ao_cap_hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            ShowWindow(hx_ao_cap_hwnd, SW_SHOWNOACTIVATE); hx_ao_state.cap_visible = true; hx_ao_present_capsule();
        }
    }
    hx_ao_sync_hooks(); hx_ao_run_frames();
    return true;
}
