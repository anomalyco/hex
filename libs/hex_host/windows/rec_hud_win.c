// Native Windows 11 Screen Recording HUD (mirrors mac/rec_hud_mac.m).
// Non-activating, capture-excluded (WDA_EXCLUDEFROMCAPTURE) UpdateLayeredWindow overlay.
// Exact 6 exports: hex_mac_rec_hud_{update,poll,set_rect,get_rect,set_display,close}.
#include "rec_hud_win_draw.h"
#include <windowsx.h>
#include <mfapi.h>
#include <mfidl.h>

#define RH_CLASS L"BloodHexRecHud"
enum {
    RH_RING_CAP = 64u, RH_META_MAX = 65536u, RH_TMR_ANIM = 1u, RH_TMR_CONFIRM = 2u,
    RH_WM_UPD = WM_APP + 100, RH_WM_CLOSE, RH_WM_RECT, RH_WM_DISP, RH_WM_KEY,
};

// Internal-linkage MF GUIDs (never INITGUID; zero duplicate external symbols).
static const GUID kRh_DevSrcType = { 0xc60ac5fe, 0x252a, 0x478f, { 0xa0, 0xef, 0xbc, 0x8f, 0xa5, 0xf7, 0xca, 0xd3 } };
static const GUID kRh_VidCapGuid = { 0x8ac3587a, 0x4ae7, 0x42d8, { 0x99, 0xe0, 0x0a, 0x60, 0x13, 0xee, 0xf9, 0x0f } };
static const GUID kRh_FriendlyNm = { 0x60d0e559, 0x52f8, 0x4fa2, { 0xbb, 0xce, 0xac, 0xdb, 0x34, 0xa8, 0xec, 0x01 } };

typedef enum { RH_DRAG_NONE = 0, RH_DRAG_WINDOW, RH_DRAG_SEL_NEW, RH_DRAG_SEL_MOVE, RH_DRAG_SEL_RESIZE } RhDragKind;
typedef struct { uint64_t act, arg; } RhEvent;
typedef struct { uint64_t seq, kind, mode, flags, elapsed_ms, fps, max_h; float mic, sys; wchar_t *meta; } RhUpdMsg;
typedef struct {
    RhState st; RhHitList hits; HgRect at[RH_PANE_COUNT];
    RhDevList mics, cams, disc_cams; int mic_sel, cam_sel;
    const wchar_t *rows[RH_MAX_DEVS + 2]; int row_n, row_on;
    float dpi, ww, wh, card_ox, last_live_w; int win_x, win_y;
    bool visible, tracking, click_through, disc_cams_done, confirm_armed;
    bool has_saved_live, has_saved_setup, drag_moved;
    POINT saved_live, saved_setup; // visible pill/card top-left in screen px
    uint64_t last_kind, last_did; UINT anim_ms; double last_tick;
    RhDragKind drag_kind; int resize_dx, resize_dy, hov_hdx, hov_hdy;
    HgPt drag_start_pt; POINT drag_start_ms, drag_start_box; HgRect drag_start_sel;
} RhCtrl;

static SRWLOCK g_rh_lock = SRWLOCK_INIT, g_rh_seq_lock = SRWLOCK_INIT;
static RhEvent g_rh_ring[RH_RING_CAP];
static uint32_t g_rh_w = 0, g_rh_r = 0, g_rh_swallowed = 0; // swallowed: 1=Esc, 2=Return, 4=Space
static double g_rh_rx = 0, g_rh_ry = 0, g_rh_rw = 0, g_rh_rh = 0;
static bool g_rh_rect_valid = false, g_rh_cls_reg = false;
static _Atomic uint64_t g_rh_target_did = 0;
static uint64_t g_rh_seq = 0, g_rh_cseq = 0, g_rh_applied_cseq = 0;
static HWND g_rh_hwnd = NULL; static DWORD g_rh_tid = 0; static HHOOK g_rh_kb_hook = NULL;
static RhCtrl g_rh = { .mic_sel = -1, .cam_sel = -1, .dpi = 96.0f };
static HgGfx g_rh_gfx = { 0 }; static HgSurface g_rh_surf = { 0 };

#ifdef HEX_WIN_OVERLAY_TEST
static bool g_rh_test_headless = true, g_rh_test_has_mon = false;
static RECT g_rh_test_mon = { 0, 0, 1280, 720 }, g_rh_test_wa = { 0, 0, 1280, 672 };
#endif

// ---- Thread-safe action queue, rect storage & non-opening camera discovery ----
static void rh_push_action(uint64_t act, uint64_t arg) {
    if (act == RH_ACT_NONE) return;
    AcquireSRWLockExclusive(&g_rh_lock);
    if ((uint32_t)(g_rh_w - g_rh_r) < RH_RING_CAP) g_rh_ring[(g_rh_w++) % RH_RING_CAP] = (RhEvent){ act, arg };
    ReleaseSRWLockExclusive(&g_rh_lock);
    hex_mac_wake_ui();
}
static void rh_store_rect(double x, double y, double w, double h) {
    AcquireSRWLockExclusive(&g_rh_lock);
    g_rh_rx = x; g_rh_ry = y; g_rh_rw = w; g_rh_rh = h; g_rh_rect_valid = (w > 0.0 && h > 0.0);
    ReleaseSRWLockExclusive(&g_rh_lock);
}
static bool rh_load_rect(HgRect *out) {
    AcquireSRWLockShared(&g_rh_lock);
    bool ok = g_rh_rect_valid;
    if (ok && out) *out = hg_rc((float)g_rh_rx, (float)g_rh_ry, (float)g_rh_rw, (float)g_rh_rh);
    ReleaseSRWLockShared(&g_rh_lock);
    return ok;
}
static void rh_discover_cameras_no_open(RhDevList *out) {
    rh_dev_clear(out);
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_rh_test_headless) return;
#endif
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    if (FAILED(chr) && chr != RPC_E_CHANGED_MODE) return;
    if (SUCCEEDED(MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET))) {
        IMFAttributes *attr = NULL; IMFActivate **devs = NULL; UINT32 cnt = 0;
        if (SUCCEEDED(MFCreateAttributes(&attr, 1)) &&
            SUCCEEDED(IMFAttributes_SetGUID(attr, &kRh_DevSrcType, &kRh_VidCapGuid)) &&
            SUCCEEDED(MFEnumDeviceSources(attr, &devs, &cnt)) && devs) {
            for (UINT32 i = 0; i < cnt; i++) {
                WCHAR *nm = NULL; UINT32 len = 0;
                if (devs[i] && SUCCEEDED(IMFActivate_GetAllocatedString(devs[i], &kRh_FriendlyNm, &nm, &len)) && nm) {
                    const wchar_t *a = nm, *b = nm + wcslen(nm);
                    while (a < b && (*a == L' ' || *a == L'\t' || *a == L'\r' || *a == L'\n')) a++;
                    while (b > a && (b[-1] == L' ' || b[-1] == L'\t' || b[-1] == L'\r' || b[-1] == L'\n')) b--;
                    if (b > a) (void)rh_dev_add(out, a, (size_t)(b - a), true);
                    CoTaskMemFree(nm);
                }
                if (devs[i]) IMFActivate_Release(devs[i]);
            }
            CoTaskMemFree(devs);
        }
        if (attr) IMFAttributes_Release(attr);
        (void)MFShutdown();
    }
    if (SUCCEEDED(chr)) CoUninitialize();
}

// ---- Monitor lookup, pane planning & drawing ----
static uint64_t rh_target_monitor(RECT *out_mon, RECT *out_wa) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_rh_test_has_mon) { *out_mon = g_rh_test_mon; *out_wa = g_rh_test_wa; return 1u; }
#endif
    uint64_t tdid = atomic_load_explicit(&g_rh_target_did, memory_order_acquire);
    HMONITOR mon = tdid ? hx_win_monitor_by_id(tdid, NULL) : NULL;
    if (!mon) { POINT pt = { 0, 0 }; (void)GetCursorPos(&pt); mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST); }
    if (!mon) mon = MonitorFromPoint((POINT){ 0, 0 }, MONITOR_DEFAULTTOPRIMARY);
    MONITORINFO mi = { .cbSize = sizeof(mi) };
    if (mon && GetMonitorInfoW(mon, &mi)) { *out_mon = mi.rcMonitor; *out_wa = mi.rcWork; return hx_win_monitor_id(mon, NULL); }
    *out_mon = (RECT){ 0, 0, 1920, 1080 }; *out_wa = (RECT){ 0, 0, 1920, 1032 }; return 0u;
}
static bool rh_choosing(const RhCtrl *c) {
    return c->drag_kind == RH_DRAG_SEL_NEW && hg_rw(c->st.sel_rect) > 1.0f && hg_rh(c->st.sel_rect) > 1.0f;
}
static void rh_build_menu_rows(RhCtrl *c) {
    c->row_n = 0; c->row_on = -1;
    if (c->st.open_menu == RH_MENU_MIC) {
        bool on = (c->st.flags & RH_FLAG_MIC_ON) != 0;
        c->rows[c->row_n++] = L"None"; c->rows[c->row_n++] = L"Same as dictation";
        for (int i = 0; i < c->mics.count; i++) c->rows[c->row_n++] = c->mics.items[i];
        c->row_on = !on ? 0 : (c->mic_sel >= 0 && c->mic_sel < c->mics.count ? 2 + c->mic_sel : 1);
    } else if (c->st.open_menu == RH_MENU_CAM) {
        bool unavail = (c->st.flags & RH_FLAG_CAM_UNAVAILABLE) != 0, on = !unavail && (c->st.flags & RH_FLAG_CAM_ON);
        c->rows[c->row_n++] = L"Camera off"; c->row_on = 0;
        if (!unavail) {
            c->rows[c->row_n++] = L"Default camera";
            const RhDevList *src = &c->cams;
            if (!src->count) {
                if (!c->disc_cams_done) { rh_discover_cameras_no_open(&c->disc_cams); c->disc_cams_done = true; }
                src = &c->disc_cams;
            }
            for (int i = 0; i < src->count; i++) c->rows[c->row_n++] = src->items[i];
            c->row_on = !on ? 0 : (c->cam_sel >= 0 && c->cam_sel < src->count ? 2 + c->cam_sel : 1);
        }
    }
}
static void rh_paint_pane(RhCtrl *c, HgGfx *g, HgGfx *mg, int p, RhHitList *hl) {
    HgRect r = c->at[p];
    if (p == RH_PANE_CARD) rh_draw_setup_panel(g, mg, r, &c->st, hl);
    else if (p == RH_PANE_MENU) rh_draw_menu(g, mg, r, &c->st, c->rows, c->row_n, c->row_on, hl);
    else if (c->st.kind == RH_KIND_PROMPT) rh_draw_prompt(g, r, &c->st);
    else if (c->st.kind == RH_KIND_LIVE) rh_draw_live_bar(g, mg, r, &c->st, hl);
    else if (c->st.kind == RH_KIND_PROCESSING) rh_draw_processing_pill(g, r, &c->st);
}
static void rh_plan(RhCtrl *c, HgGfx *mg, float ww, float wh) {
    c->hits.count = 0; memset(c->at, 0, sizeof(c->at));
    HgRect stage = hg_rc(0, 0, ww, wh), card = { 0, 0, 0, 0 };
    if (c->st.kind == RH_KIND_PROMPT && !rh_choosing(c)) c->at[RH_PANE_PILL] = rh_prompt_rect(mg, stage);
    else if (c->st.kind == RH_KIND_SETUP) card = hg_rc(c->card_ox > 0 ? c->card_ox : RH_SH_PAD_X, RH_SH_PAD_T, RH_SETUP_W, RH_SETUP_H);
    else if (c->st.kind == RH_KIND_SELECTION && !c->st.hide_setup_in_sel && c->drag_kind == RH_DRAG_NONE) card = rh_setup_placement(stage);
    else if (c->st.kind == RH_KIND_LIVE) c->at[RH_PANE_PILL] = hg_rc(RH_SH_PAD_X, RH_SH_PAD_T, rh_live_width(mg, c->st.elapsed_ms), RH_LIVE_CELL);
    else if (c->st.kind == RH_KIND_PROCESSING) c->at[RH_PANE_PILL] = hg_rc(RH_SH_PAD_X, RH_SH_PAD_T, rh_processing_width(mg), RH_LIVE_CELL);
    c->at[RH_PANE_CARD] = card;
    if (!rh_rc_empty(card) && c->st.open_menu != RH_MENU_NONE) {
        rh_build_menu_rows(c); c->at[RH_PANE_MENU] = rh_menu_rect(mg, &c->st, stage, card, c->row_n);
    }
    for (int i = 0; i < RH_PANE_COUNT; i++) if (!rh_rc_empty(c->at[i])) rh_paint_pane(c, NULL, mg, i, &c->hits);
}
static void rh_draw(RhCtrl *c, HgGfx *g, float ww, float wh, float dpi) {
    rh_plan(c, g, ww, wh);
    HgRect stage = hg_rc(0, 0, ww, wh);
    if (c->st.kind == RH_KIND_SELECTION || (c->st.kind == RH_KIND_PROMPT && rh_choosing(c))) rh_draw_selection(g, stage, &c->st, dpi);
    else if (c->st.kind == RH_KIND_PROMPT) rh_draw_shade(g, stage, (HgRect){ 0, 0, 0, 0 });
    float hair = fmaxf(0.5f, 96.0f / (dpi > 48.0f ? dpi : 96.0f));
    for (int i = 0; i < RH_PANE_COUNT; i++) {
        if (rh_rc_empty(c->at[i])) continue;
        float rad = i == RH_PANE_CARD ? RH_SETUP_R : (i == RH_PANE_MENU ? HG_POP_R : hg_rh(c->at[i]) * 0.5f);
        hg_draw_glass_pill(g, c->at[i], rad, c->st.dark, true, i == RH_PANE_MENU ? 0.55f : 0.25f);
        rh_paint_pane(c, g, g, i, NULL);
        hg_draw_glass_rim(g, c->at[i], rad, c->st.dark, hair);
    }
}

// ---- Timers, scoped keyboard hook, layout & present ----
static UINT rh_want_anim_ms(const RhState *st) {
    UINT fast = st->reduced_motion ? 125u : 16u;
    if (st->kind == RH_KIND_PROCESSING) return st->reduced_motion ? 125u : 33u;
    if (st->kind == RH_KIND_LIVE && !rh_live_confirming(st)) {
        bool mo = (st->flags & RH_FLAG_MIC_ON) && !(st->flags & RH_FLAG_MIC_UNAVAIL);
        bool so = (st->flags & RH_FLAG_SYS_ON) && !(st->flags & RH_FLAG_SYS_UNAVAIL);
        if ((mo && rh_meter_active(&st->mic)) || (so && rh_meter_active(&st->sys))) return fast;
    } else if (st->kind == RH_KIND_SELECTION &&
               (((st->flags & RH_FLAG_MIC_ON) && rh_meter_active(&st->mic)) ||
                ((st->flags & RH_FLAG_SYS_ON) && rh_meter_active(&st->sys)))) return fast;
    return 0u; // 0% CPU when hidden, static, or silent
}
static void rh_sync_timer(void) {
    if (!g_rh_hwnd) return;
    UINT want = rh_want_anim_ms(&g_rh.st);
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_rh_test_headless) { g_rh.anim_ms = want; return; }
#endif
    if (want == g_rh.anim_ms) return;
    g_rh.anim_ms = want;
    if (!want) { KillTimer(g_rh_hwnd, RH_TMR_ANIM); g_rh.last_tick = 0.0; }
    else { g_rh.last_tick = hg_now_sec(); SetTimer(g_rh_hwnd, RH_TMR_ANIM, want, NULL); }
}
static void rh_arm_confirm(bool arm, UINT ms) {
    g_rh.confirm_armed = arm;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_rh_test_headless) return;
#endif
    if (g_rh_hwnd) { if (arm) SetTimer(g_rh_hwnd, RH_TMR_CONFIRM, ms, NULL); else KillTimer(g_rh_hwnd, RH_TMR_CONFIRM); }
}
static LRESULT CALLBACK rh_kb_proc(int code, WPARAM wp, LPARAM lp) {
    if (code != HC_ACTION || !lp || !g_rh_hwnd || !g_rh.visible) return CallNextHookEx(NULL, code, wp, lp);
    const KBDLLHOOKSTRUCT *k = (const KBDLLHOOKSTRUCT *)lp;
    uint32_t bit = k->vkCode == VK_ESCAPE ? 1u : (k->vkCode == VK_RETURN ? 2u : (k->vkCode == VK_SPACE ? 4u : 0u));
    if (!bit || k->dwExtraInfo == (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG) return CallNextHookEx(NULL, code, wp, lp);
    if (wp == WM_KEYUP || wp == WM_SYSKEYUP) {
        if (g_rh_swallowed & bit) { g_rh_swallowed &= ~bit; return 1; }
        return CallNextHookEx(NULL, code, wp, lp);
    }
    if ((wp != WM_KEYDOWN && wp != WM_SYSKEYDOWN) || (k->flags & LLKHF_ALTDOWN) ||
        ((GetAsyncKeyState(VK_MENU) | GetAsyncKeyState(VK_CONTROL) | GetAsyncKeyState(VK_SHIFT) |
          GetAsyncKeyState(VK_LWIN) | GetAsyncKeyState(VK_RWIN)) & 0x8000)) return CallNextHookEx(NULL, code, wp, lp);
    uint64_t kd = g_rh.st.kind;
    bool take = (bit == 1u && (kd == RH_KIND_PROMPT || kd == RH_KIND_SETUP || kd == RH_KIND_SELECTION)) ||
                (bit == 2u && (kd == RH_KIND_SETUP || kd == RH_KIND_SELECTION) && g_rh.st.open_menu == RH_MENU_NONE) ||
                (bit == 4u && kd == RH_KIND_PROMPT);
    if (!take) return CallNextHookEx(NULL, code, wp, lp);
    g_rh_swallowed |= bit; (void)PostMessageW(g_rh_hwnd, RH_WM_KEY, k->vkCode, 0); return 1;
}
static void rh_sync_kb_hook(void) {
    uint64_t kd = g_rh.st.kind;
    bool want = g_rh_hwnd && (kd == RH_KIND_PROMPT || kd == RH_KIND_SETUP || kd == RH_KIND_SELECTION);
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_rh_test_headless) want = false;
#endif
    if (want && !g_rh_kb_hook) g_rh_kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, rh_kb_proc, GetModuleHandleW(NULL), 0);
    else if (!want && g_rh_kb_hook) { UnhookWindowsHookEx(g_rh_kb_hook); g_rh_kb_hook = NULL; g_rh_swallowed = 0; }
}
static void rh_set_click_through(bool ct) {
    if (!g_rh_hwnd || g_rh.click_through == ct) return;
    g_rh.click_through = ct;
    LONG_PTR ex = GetWindowLongPtrW(g_rh_hwnd, GWL_EXSTYLE);
    (void)SetWindowLongPtrW(g_rh_hwnd, GWL_EXSTYLE, ct ? (ex | WS_EX_TRANSPARENT) : (ex & ~(LONG_PTR)WS_EX_TRANSPARENT));
}
static void rh_layout_window(void) {
    if (!g_rh_hwnd || g_rh.st.kind == RH_KIND_HIDDEN) return;
    (void)hg_gfx_ensure(&g_rh_gfx);
    RECT mr, wa; uint64_t did = rh_target_monitor(&mr, &wa);
    if (did && g_rh.last_did && did != g_rh.last_did) g_rh.has_saved_live = g_rh.has_saved_setup = false;
    g_rh.last_did = did; g_rh.card_ox = RH_SH_PAD_X;
    float sc = g_rh.dpi / 96.0f, edge = RH_LIVE_EDGE * sc; uint64_t kd = g_rh.st.kind;
    if (kd == RH_KIND_LIVE || kd == RH_KIND_PROCESSING) {
        bool proc = (kd == RH_KIND_PROCESSING);
        float pw = proc ? rh_processing_width(&g_rh_gfx) : rh_live_width(&g_rh_gfx, g_rh.st.elapsed_ms);
        if (!proc) g_rh.last_live_w = pw;
        float ref_w = g_rh.last_live_w > 0 ? g_rh.last_live_w : RH_LIVE_W;
        g_rh.ww = pw + 2.0f * RH_SH_PAD_X; g_rh.wh = RH_LIVE_CELL + RH_SH_PAD_T + RH_SH_PAD_B;
        float mid_x = g_rh.has_saved_live ? ((float)g_rh.saved_live.x + ref_w * sc * 0.5f) : ((float)(wa.left + wa.right) * 0.5f);
        float bx = (!proc && g_rh.has_saved_live) ? (float)g_rh.saved_live.x : (mid_x - pw * sc * 0.5f);
        float by = g_rh.has_saved_live ? (float)g_rh.saved_live.y : ((float)wa.bottom - (RH_LIVE_CELL + RH_LIVE_BOTTOM) * sc);
        rh_clamp_box_px(&bx, &by, pw * sc, RH_LIVE_CELL * sc, wa, edge);
        g_rh.win_x = (int)lroundf(bx - RH_SH_PAD_X * sc); g_rh.win_y = (int)lroundf(by - RH_SH_PAD_T * sc);
        rh_set_click_through(proc);
    } else if (kd == RH_KIND_SETUP) {
        HgRect wd = hg_rc(0, 0, (float)(wa.right - wa.left) / sc, (float)(wa.bottom - wa.top) / sc), pl = rh_setup_placement(wd);
        float cx = g_rh.has_saved_setup ? (float)g_rh.saved_setup.x : ((float)wa.left + pl.l * sc);
        float cy = g_rh.has_saved_setup ? (float)g_rh.saved_setup.y : ((float)wa.top + pl.t * sc);
        rh_clamp_box_px(&cx, &cy, RH_SETUP_W * sc, RH_SETUP_H * sc, wa, edge);
        float cw = RH_SETUP_W, ch = RH_SETUP_H;
        if (g_rh.st.open_menu != RH_MENU_NONE) {
            rh_build_menu_rows(&g_rh);
            float mw = g_rh.st.open_menu == RH_MENU_OPTIONS ? RH_OPT_W : RH_DEV_W;
            float mh = g_rh.st.open_menu == RH_MENU_OPTIONS ? RH_OPT_H_TOTAL : (2.0f * RH_POP_PAD + RH_HEAD_H + RH_DEV_H * (float)g_rh.row_n);
            mh = fminf(mh, fmaxf(RH_SETUP_H, hg_rh(wd) - 2.0f * RH_MENU_GAP));
            bool fit_r = (cx + (RH_SETUP_W + RH_MENU_GAP + mw) * sc + edge <= (float)wa.right);
            bool fit_l = (cx - (RH_MENU_GAP + mw) * sc - edge >= (float)wa.left);
            cw = fminf(RH_SETUP_W + RH_MENU_GAP + mw, fmaxf(RH_SETUP_W, hg_rw(wd) - 2.0f * RH_LIVE_EDGE));
            ch = fmaxf(RH_SETUP_H, mh);
            if (!fit_r && fit_l) { g_rh.card_ox = RH_SH_PAD_X + mw + RH_MENU_GAP; cx -= (mw + RH_MENU_GAP) * sc; }
            rh_clamp_box_px(&cx, &cy, cw * sc, ch * sc, wa, edge);
        }
        g_rh.ww = cw + 2.0f * RH_SH_PAD_X; g_rh.wh = ch + RH_SH_PAD_T + RH_SH_PAD_B;
        g_rh.win_x = (int)lroundf(cx - RH_SH_PAD_X * sc); g_rh.win_y = (int)lroundf(cy - RH_SH_PAD_T * sc);
        rh_set_click_through(false);
    } else {
        int mw = mr.right - mr.left, mh = mr.bottom - mr.top;
        g_rh.win_x = mr.left; g_rh.win_y = mr.top;
        g_rh.ww = (float)(mw > 8192 ? 8192 : mw) / sc; g_rh.wh = (float)(mh > 8192 ? 8192 : mh) / sc;
        rh_set_click_through(false);
    }
}
static void rh_present(void) {
    if (!g_rh_hwnd || g_rh.st.kind == RH_KIND_HIDDEN) return;
    float sc = g_rh.dpi / 96.0f; int pw = (int)lroundf(g_rh.ww * sc), ph = (int)lroundf(g_rh.wh * sc);
    if (!hg_surf_ensure(&g_rh_surf, pw, ph) || !hg_gfx_begin(&g_rh_gfx, &g_rh_surf, g_rh.dpi)) return;
    rh_draw(&g_rh, &g_rh_gfx, g_rh.ww, g_rh.wh, g_rh.dpi);
    if (!hg_gfx_end(&g_rh_gfx)) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_rh_test_headless) { SetWindowPos(g_rh_hwnd, HWND_TOPMOST, g_rh.win_x, g_rh.win_y, pw, ph, SWP_NOACTIVATE); return; }
#endif
    hg_surf_present_layered(g_rh_hwnd, &g_rh_surf, g_rh.win_x, g_rh.win_y, 255);
    if (!g_rh.visible) { ShowWindow(g_rh_hwnd, SW_SHOWNOACTIVATE); g_rh.visible = true; }
}
static void rh_dismiss(void) {
    if (g_rh_hwnd) { KillTimer(g_rh_hwnd, RH_TMR_ANIM); KillTimer(g_rh_hwnd, RH_TMR_CONFIRM); if (g_rh.visible) ShowWindow(g_rh_hwnd, SW_HIDE); }
    g_rh.anim_ms = 0; g_rh.last_tick = 0.0; g_rh.last_kind = RH_KIND_HIDDEN; g_rh.last_did = 0; g_rh.last_live_w = 0;
    g_rh.confirm_armed = g_rh.visible = g_rh.tracking = g_rh.drag_moved = g_rh.has_saved_live = g_rh.has_saved_setup = false;
    g_rh.drag_kind = RH_DRAG_NONE; g_rh.hits.count = 0; g_rh.hov_hdx = g_rh.hov_hdy = 0;
    g_rh.st.kind = RH_KIND_HIDDEN; g_rh.st.open_menu = RH_MENU_NONE; g_rh.st.options_page = RH_PAGE_ROOT;
    g_rh.st.discard_confirm_local = false; g_rh.st.hover_tag = g_rh.st.pressed_tag = g_rh.st.focus_tag = RH_HIT_NONE;
    rh_meter_reset(&g_rh.st.mic); rh_meter_reset(&g_rh.st.sys); rh_sync_kb_hook();
}
static void rh_free_ui_res(void) {
    rh_dev_clear(&g_rh.mics); rh_dev_clear(&g_rh.cams); rh_dev_clear(&g_rh.disc_cams);
    g_rh.mic_sel = g_rh.cam_sel = -1; g_rh.disc_cams_done = g_rh.click_through = false; g_rh.row_n = 0; g_rh.row_on = -1;
    hg_surf_free(&g_rh_surf); hg_gfx_free(&g_rh_gfx);
}
static void rh_destroy_ui(void) {
    rh_dismiss();
    AcquireSRWLockExclusive(&g_rh_seq_lock); HWND h = g_rh_hwnd; g_rh_hwnd = NULL; g_rh_tid = 0; ReleaseSRWLockExclusive(&g_rh_seq_lock);
    if (h) DestroyWindow(h);
    rh_free_ui_res();
}

// ---- Interaction handlers ----
static void rh_relayout_setup_present(void) { if (g_rh.st.kind == RH_KIND_SETUP) rh_layout_window(); rh_present(); }
static void rh_toggle_menu(int kind) {
    g_rh.st.open_menu = (g_rh.st.open_menu == kind) ? RH_MENU_NONE : kind;
    g_rh.st.options_page = RH_PAGE_ROOT; g_rh.st.focus_tag = RH_HIT_NONE;
    rh_relayout_setup_present();
}
static void rh_handle_menu_click(int idx) {
    RhState *st = &g_rh.st; st->pressed_tag = RH_HIT_NONE;
    if (st->open_menu == RH_MENU_MIC || st->open_menu == RH_MENU_CAM) {
        bool cam = (st->open_menu == RH_MENU_CAM);
        uint64_t bit = cam ? RH_FLAG_CAM_ON : RH_FLAG_MIC_ON, tog = cam ? RH_ACT_TOGGLE_CAM : RH_ACT_TOGGLE_MIC;
        if (idx == 0) { if (st->flags & bit) { st->flags &= ~bit; rh_push_action(tog, 0); } }
        else if (!cam || !(st->flags & RH_FLAG_CAM_UNAVAILABLE)) {
            if (cam) g_rh.cam_sel = idx == 1 ? -1 : idx - 2; else g_rh.mic_sel = idx == 1 ? -1 : idx - 2;
            rh_push_action(cam ? RH_ACT_SELECT_CAM : RH_ACT_SELECT_MIC, (uint64_t)(idx - 1));
            if (!(st->flags & bit)) { st->flags |= bit; rh_push_action(tog, 0); }
        }
        st->open_menu = RH_MENU_NONE;
    } else if (st->open_menu == RH_MENU_OPTIONS && st->options_page == RH_PAGE_ROOT) {
        if (idx == 0) { st->flags ^= RH_FLAG_RECORD_2X; rh_push_action(RH_ACT_TOGGLE_2X, 0); }
        else if (idx >= 1 && idx <= 5) st->options_page = RH_PAGE_SIZE + (idx - 1);
        else if (idx == 6) { st->flags ^= RH_FLAG_CLICKS_ON; rh_push_action(RH_ACT_TOGGLE_CLICKS, 0); }
        else if (idx == 7) { st->flags ^= RH_FLAG_KEYS_ON; rh_push_action(RH_ACT_TOGGLE_KEYS, 0); }
        else if (idx == 8) {
            st->fps = 60u; st->max_height = 0u;
            st->flags = (st->flags & ~(uint64_t)(RH_FLAG_HEVC | RH_FLAG_CLICKS_ON | RH_FLAG_KEYS_ON | RH_FLAG_QUALITY_MASK | RH_FLAG_CAM_FRAME_MASK))
                        | RH_FLAG_RECORD_2X | (1ull << RH_FLAG_QUALITY_SHIFT) | RH_FLAG_SHOW_KEYS_TILE;
            rh_push_action(RH_ACT_RESTORE_DEFAULTS, 0);
        } else if (idx == 9) st->open_menu = RH_MENU_NONE;
    } else if (st->open_menu == RH_MENU_OPTIONS) {
        int p = st->options_page, c = idx - 1;
        if (p == RH_PAGE_SIZE && c >= 0 && c < 4) { static const uint64_t kH[4] = { 0, 1440, 1080, 720 }; st->max_height = kH[c]; rh_push_action(RH_ACT_SET_MAX_H, kH[c]); }
        else if (p == RH_PAGE_RATE && c >= 0 && c < 2) { st->fps = c == 0 ? 60u : 30u; rh_push_action(RH_ACT_SET_FPS, st->fps); }
        else if (p == RH_PAGE_CODEC && c >= 0 && c < 2) { if ((c == 1) != ((st->flags & RH_FLAG_HEVC) != 0)) { st->flags ^= RH_FLAG_HEVC; rh_push_action(RH_ACT_TOGGLE_HEVC, 0); } }
        else if (p == RH_PAGE_QUALITY && c >= 0 && c < 3) { st->flags = (st->flags & ~(uint64_t)RH_FLAG_QUALITY_MASK) | ((uint64_t)c << RH_FLAG_QUALITY_SHIFT); rh_push_action(RH_ACT_SET_QUALITY, (uint64_t)c); }
        else if (p == RH_PAGE_CAM_FRAME && c >= 0 && c < 3) { st->flags = (st->flags & ~(uint64_t)RH_FLAG_CAM_FRAME_MASK) | ((uint64_t)c << RH_FLAG_CAM_FRAME_SHIFT); rh_push_action(RH_ACT_SET_CAM_FRAME, (uint64_t)c); }
        st->options_page = RH_PAGE_ROOT;
    }
    rh_relayout_setup_present();
}
static void rh_on_key(UINT vk) {
    RhState *st = &g_rh.st;
    if (vk == VK_ESCAPE) {
        if (st->open_menu != RH_MENU_NONE) {
            if (st->options_page != RH_PAGE_ROOT) st->options_page = RH_PAGE_ROOT; else st->open_menu = RH_MENU_NONE;
            rh_relayout_setup_present(); return;
        }
        if (st->kind == RH_KIND_PROMPT || st->kind == RH_KIND_SETUP || st->kind == RH_KIND_SELECTION) rh_push_action(RH_ACT_CANCEL, 0);
    } else if (vk == VK_RETURN && st->open_menu == RH_MENU_NONE && (st->kind == RH_KIND_SETUP || st->kind == RH_KIND_SELECTION)) {
        rh_push_action(RH_ACT_START_RECORD, 0);
    } else if (vk == VK_SPACE && st->kind == RH_KIND_PROMPT) { st->mode = RH_MODE_SCREEN; rh_push_action(RH_ACT_SET_MODE, RH_MODE_SCREEN); }
}
static void rh_update_hover(float x, float y) {
    int tag = rh_hits_test(&g_rh.hits, x, y);
    if (tag == RH_HIT_PANEL_SHELL || tag == RH_HIT_MENU_SHELL) tag = RH_HIT_NONE;
    g_rh.hov_hdx = g_rh.hov_hdy = 0;
    if (tag == RH_HIT_NONE && g_rh.st.kind == RH_KIND_SELECTION && g_rh.st.mode == RH_MODE_AREA && !g_rh.st.crop_mode)
        (void)rh_hit_handle(g_rh.st.sel_rect, x, y, &g_rh.hov_hdx, &g_rh.hov_hdy);
    if (tag != g_rh.st.hover_tag) { g_rh.st.hover_tag = tag; rh_present(); }
}
static void rh_tick(double dt) {
    g_rh.st.now += dt;
    if (g_rh.st.kind == RH_KIND_PROCESSING) { rh_present(); return; }
    bool mm = rh_meter_step(&g_rh.st.mic, dt), sm = rh_meter_step(&g_rh.st.sys, dt);
    if ((mm || sm) && (g_rh.st.kind == RH_KIND_SELECTION || (g_rh.st.kind == RH_KIND_LIVE && !rh_live_confirming(&g_rh.st)))) rh_present();
    rh_sync_timer();
}
static void rh_on_lbutton_down(HWND hwnd, float x, float y) {
    RhState *st = &g_rh.st; float sc = g_rh.dpi / 96.0f; int tag = rh_hits_test(&g_rh.hits, x, y);
    g_rh.drag_kind = RH_DRAG_NONE; g_rh.drag_moved = false; g_rh.drag_start_pt = (HgPt){ x, y };
    GetCursorPos(&g_rh.drag_start_ms); st->pressed_tag = tag;
    if (tag >= RH_HIT_MENU_ITEM_BASE) { rh_handle_menu_click(tag - RH_HIT_MENU_ITEM_BASE); return; }
    if (st->open_menu != RH_MENU_NONE && tag != RH_HIT_MENU_SHELL && tag != RH_HIT_ARROW_MIC &&
        tag != RH_HIT_ARROW_CAM && tag != RH_HIT_TILE_OPTIONS) {
        st->open_menu = RH_MENU_NONE; st->options_page = RH_PAGE_ROOT; st->pressed_tag = RH_HIT_NONE;
        rh_relayout_setup_present(); return;
    }
    if (st->kind == RH_KIND_LIVE || (st->kind == RH_KIND_SETUP && tag == RH_HIT_PANEL_SHELL)) {
        g_rh.drag_kind = RH_DRAG_WINDOW;
        g_rh.drag_start_box = (POINT){ (LONG)lroundf((float)g_rh.win_x + RH_SH_PAD_X * sc), (LONG)lroundf((float)g_rh.win_y + RH_SH_PAD_T * sc) };
        SetCapture(hwnd); rh_present(); return;
    }
    if (tag == RH_HIT_ARROW_MIC) { rh_toggle_menu(RH_MENU_MIC); return; }
    if (tag == RH_HIT_ARROW_CAM && !(st->flags & RH_FLAG_CAM_UNAVAILABLE)) { rh_toggle_menu(RH_MENU_CAM); return; }
    if (tag == RH_HIT_TILE_OPTIONS) { rh_toggle_menu(RH_MENU_OPTIONS); return; }
    if (tag >= RH_HIT_MODE_0 && tag <= RH_HIT_MODE_2) { st->mode = (uint64_t)(tag - RH_HIT_MODE_0); rh_push_action(RH_ACT_SET_MODE, st->mode); rh_present(); return; }
    if (tag == RH_HIT_TILE_MIC) { st->flags ^= RH_FLAG_MIC_ON; rh_push_action(RH_ACT_TOGGLE_MIC, 0); rh_present(); return; }
    if (tag == RH_HIT_TILE_SYS) { st->flags ^= RH_FLAG_SYS_ON; rh_push_action(RH_ACT_TOGGLE_SYS, 0); rh_present(); return; }
    if (tag == RH_HIT_TILE_CAM && !(st->flags & RH_FLAG_CAM_UNAVAILABLE)) { st->flags ^= RH_FLAG_CAM_ON; rh_push_action(RH_ACT_TOGGLE_CAM, 0); rh_present(); return; }
    if (tag == RH_HIT_TILE_CLICKS) { st->flags ^= RH_FLAG_CLICKS_ON; rh_push_action(RH_ACT_TOGGLE_CLICKS, 0); rh_present(); return; }
    if (tag == RH_HIT_TILE_KEYS) { st->flags ^= RH_FLAG_KEYS_ON; rh_push_action(RH_ACT_TOGGLE_KEYS, 0); rh_present(); return; }
    if (tag == RH_HIT_RECORD) { rh_push_action(RH_ACT_START_RECORD, 0); rh_present(); return; }
    if ((st->kind == RH_KIND_PROMPT || (st->kind == RH_KIND_SELECTION && st->mode == RH_MODE_AREA)) && tag == RH_HIT_NONE) {
        g_rh.drag_start_sel = st->sel_rect; SetCapture(hwnd);
        if (st->kind == RH_KIND_SELECTION && !st->crop_mode) {
            if (rh_hit_handle(st->sel_rect, x, y, &g_rh.resize_dx, &g_rh.resize_dy)) { g_rh.drag_kind = RH_DRAG_SEL_RESIZE; return; }
            if (hg_pt_in(st->sel_rect, x, y)) { g_rh.drag_kind = RH_DRAG_SEL_MOVE; return; }
        }
        g_rh.drag_kind = RH_DRAG_SEL_NEW; st->sel_rect = hg_rc(roundf(x), roundf(y), 0, 0); rh_present();
    }
}
static void rh_on_mouse_drag(HWND hwnd, float x, float y) {
    float sc = g_rh.dpi / 96.0f;
    if (g_rh.drag_kind == RH_DRAG_WINDOW) {
        POINT cur; GetCursorPos(&cur);
        float dx = (float)(cur.x - g_rh.drag_start_ms.x), dy = (float)(cur.y - g_rh.drag_start_ms.y);
        if (!g_rh.drag_moved && hypotf(dx, dy) < 3.0f) return;
        g_rh.drag_moved = true; RECT wa;
#ifdef HEX_WIN_OVERLAY_TEST
        if (g_rh_test_has_mon) wa = g_rh_test_wa; else hg_win_work_area(cur, &wa);
#else
        hg_win_work_area(cur, &wa);
#endif
        float bx = (float)g_rh.drag_start_box.x + dx, by = (float)g_rh.drag_start_box.y + dy;
        rh_clamp_box_px(&bx, &by, (g_rh.ww - 2.0f * RH_SH_PAD_X) * sc, (g_rh.wh - RH_SH_PAD_T - RH_SH_PAD_B) * sc, wa, RH_LIVE_EDGE * sc);
        g_rh.win_x = (int)lroundf(bx - RH_SH_PAD_X * sc); g_rh.win_y = (int)lroundf(by - RH_SH_PAD_T * sc);
        if (g_rh.st.kind == RH_KIND_LIVE) { g_rh.has_saved_live = true; g_rh.saved_live = (POINT){ (LONG)bx, (LONG)by }; }
        else { g_rh.has_saved_setup = true; g_rh.saved_setup = (POINT){ (LONG)bx, (LONG)by }; }
        SetWindowPos(hwnd, HWND_TOPMOST, g_rh.win_x, g_rh.win_y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE); return;
    }
    float bw = g_rh.ww, bh = g_rh.wh, px = roundf(hg_clampf(x, 0, bw)), py = roundf(hg_clampf(y, 0, bh));
    float sx = roundf(hg_clampf(g_rh.drag_start_pt.x, 0, bw)), sy = roundf(hg_clampf(g_rh.drag_start_pt.y, 0, bh));
    HgRect s0 = g_rh.drag_start_sel;
    if (g_rh.drag_kind == RH_DRAG_SEL_NEW) g_rh.st.sel_rect = hg_rc(fminf(sx, px), fminf(sy, py), fabsf(px - sx), fabsf(py - sy));
    else if (g_rh.drag_kind == RH_DRAG_SEL_MOVE) {
        float sw = hg_rw(s0), sh = hg_rh(s0);
        g_rh.st.sel_rect = hg_rc(roundf(hg_clampf(s0.l + px - sx, 0, fmaxf(bw - sw, 0))), roundf(hg_clampf(s0.t + py - sy, 0, fmaxf(bh - sh, 0))), sw, sh);
    } else if (g_rh.drag_kind == RH_DRAG_SEL_RESIZE) {
        float x0 = s0.l, y0 = s0.t, x1 = s0.r, y1 = s0.b;
        if (g_rh.resize_dx < 0) x0 = fminf(fmaxf(s0.l + px - sx, 0), x1 - RH_MIN_SEL_SIDE);
        else if (g_rh.resize_dx > 0) x1 = fmaxf(fminf(s0.r + px - sx, bw), x0 + RH_MIN_SEL_SIDE);
        if (g_rh.resize_dy < 0) y0 = fminf(fmaxf(s0.t + py - sy, 0), y1 - RH_MIN_SEL_SIDE);
        else if (g_rh.resize_dy > 0) y1 = fmaxf(fminf(s0.b + py - sy, bh), y0 + RH_MIN_SEL_SIDE);
        g_rh.st.sel_rect = (HgRect){ roundf(x0), roundf(y0), roundf(x1), roundf(y1) };
    } else return;
    g_rh.drag_moved = true; rh_present();
}
static void rh_on_lbutton_up(HWND hwnd, float x, float y) {
    RhState *st = &g_rh.st; int tag = rh_hits_test(&g_rh.hits, x, y);
    RhDragKind dk = g_rh.drag_kind; bool moved = g_rh.drag_moved;
    g_rh.drag_kind = RH_DRAG_NONE; g_rh.drag_moved = false; st->pressed_tag = RH_HIT_NONE;
    if (GetCapture() == hwnd) ReleaseCapture();
    if (dk == RH_DRAG_WINDOW && !moved && st->kind == RH_KIND_LIVE) {
        if (tag == RH_HIT_LIVE_STOP) rh_push_action(RH_ACT_STOP, 0);
        else if (tag == RH_HIT_LIVE_MIC && !(st->flags & RH_FLAG_MIC_UNAVAIL)) { st->flags ^= RH_FLAG_MIC_ON; rh_push_action(RH_ACT_TOGGLE_MIC, 0); }
        else if (tag == RH_HIT_LIVE_SYS && !(st->flags & RH_FLAG_SYS_UNAVAIL)) { st->flags ^= RH_FLAG_SYS_ON; rh_push_action(RH_ACT_TOGGLE_SYS, 0); }
        else if (tag == RH_HIT_LIVE_CAM && !(st->flags & RH_FLAG_CAM_UNAVAILABLE)) { st->flags ^= RH_FLAG_CAM_ON; rh_push_action(RH_ACT_TOGGLE_CAM, 0); }
        else if (tag == RH_HIT_LIVE_ANNOT) { st->flags ^= RH_FLAG_ANNOT_ON; rh_push_action(RH_ACT_TOGGLE_ANNOT, 0); }
        else if (tag == RH_HIT_LIVE_ASK_DISCARD) { st->discard_confirm_local = true; rh_arm_confirm(true, 4000u); }
        else if (tag == RH_HIT_LIVE_DISCARD) { st->discard_confirm_local = false; rh_arm_confirm(false, 0); rh_push_action(RH_ACT_DISCARD, 0); }
        else if (tag == RH_HIT_LIVE_KEEP) { st->discard_confirm_local = false; rh_arm_confirm(false, 0); }
    } else if (dk >= RH_DRAG_SEL_NEW) {
        if (moved && hg_rw(st->sel_rect) >= RH_MIN_SEL_SIDE && hg_rh(st->sel_rect) >= RH_MIN_SEL_SIDE) {
            st->has_sel_rect = true; st->crop_mode = false;
            rh_store_rect(st->sel_rect.l, st->sel_rect.t, hg_rw(st->sel_rect), hg_rh(st->sel_rect));
            if (st->kind == RH_KIND_PROMPT) { st->kind = RH_KIND_SELECTION; g_rh.last_kind = RH_KIND_SELECTION; }
        } else if (hg_rw(g_rh.drag_start_sel) >= RH_MIN_SEL_SIDE && hg_rh(g_rh.drag_start_sel) >= RH_MIN_SEL_SIDE) st->sel_rect = g_rh.drag_start_sel;
    }
    if (st->discard_confirm_local && tag != RH_HIT_LIVE_ASK_DISCARD) rh_arm_confirm(true, 4000u);
    rh_present(); rh_update_hover(x, y); rh_sync_timer();
}

static void rh_apply_on_ui(uint64_t seq, uint64_t kind, uint64_t mode, uint64_t flags, uint64_t elapsed_ms,
                           uint64_t fps, uint64_t max_h, float mic, float sys, const wchar_t *meta);
static LRESULT CALLBACK rh_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    float sc = g_rh.dpi > 0.0f ? (g_rh.dpi / 96.0f) : 1.0f;
    switch (msg) {
    case WM_MOUSEACTIVATE: return MA_NOACTIVATE;
    case WM_NCHITTEST: {
        if (g_rh.st.kind == RH_KIND_PROCESSING || g_rh.st.kind == RH_KIND_HIDDEN) return HTTRANSPARENT;
        if (g_rh.st.kind == RH_KIND_PROMPT || g_rh.st.kind == RH_KIND_SELECTION) return HTCLIENT;
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        for (int i = 0; i < RH_PANE_COUNT; i++) if (!rh_rc_empty(g_rh.at[i]) && hg_pt_in(g_rh.at[i], pt.x / sc, pt.y / sc)) return HTCLIENT;
        return HTTRANSPARENT;
    }
    case WM_TIMER:
        if (wp == RH_TMR_ANIM) {
            double now = hg_now_sec(), dt = g_rh.last_tick > 0 ? fmin(0.1, fmax(1.0 / 240.0, now - g_rh.last_tick)) : 0.016;
            g_rh.last_tick = now; rh_tick(dt);
        } else if (wp == RH_TMR_CONFIRM) {
            if (!g_rh.st.discard_confirm_local) rh_arm_confirm(false, 0);
            else if (g_rh.st.hover_tag != RH_HIT_NONE || g_rh.drag_kind != RH_DRAG_NONE) rh_arm_confirm(true, 500u);
            else { g_rh.st.discard_confirm_local = false; rh_arm_confirm(false, 0); rh_present(); rh_sync_timer(); }
        }
        return 0;
    case WM_MOUSEMOVE: {
        if (!g_rh.tracking) { TRACKMOUSEEVENT tm = { sizeof(tm), TME_LEAVE, hwnd, 0 }; TrackMouseEvent(&tm); g_rh.tracking = true; }
        float x = GET_X_LPARAM(lp) / sc, y = GET_Y_LPARAM(lp) / sc;
        if (g_rh.drag_kind != RH_DRAG_NONE) rh_on_mouse_drag(hwnd, x, y); else rh_update_hover(x, y);
        return 0;
    }
    case WM_MOUSELEAVE:
        g_rh.tracking = false; g_rh.hov_hdx = g_rh.hov_hdy = 0;
        if (g_rh.st.hover_tag != RH_HIT_NONE || (g_rh.drag_kind == RH_DRAG_NONE && g_rh.st.pressed_tag != RH_HIT_NONE)) {
            g_rh.st.hover_tag = RH_HIT_NONE;
            if (g_rh.drag_kind == RH_DRAG_NONE) g_rh.st.pressed_tag = RH_HIT_NONE;
            rh_present();
        }
        if (g_rh.st.discard_confirm_local && g_rh.drag_kind == RH_DRAG_NONE) rh_arm_confirm(true, 4000u);
        return 0;
    case WM_LBUTTONDOWN: rh_on_lbutton_down(hwnd, GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc); return 0;
    case WM_LBUTTONUP:   rh_on_lbutton_up(hwnd, GET_X_LPARAM(lp) / sc, GET_Y_LPARAM(lp) / sc); return 0;
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (g_rh.drag_kind != RH_DRAG_NONE || g_rh.st.pressed_tag != RH_HIT_NONE)) {
            if (g_rh.drag_kind >= RH_DRAG_SEL_NEW) g_rh.st.sel_rect = g_rh.drag_start_sel;
            g_rh.drag_kind = RH_DRAG_NONE; g_rh.drag_moved = false; g_rh.st.pressed_tag = RH_HIT_NONE; rh_present();
        }
        return 0;
    case WM_KEYDOWN: case RH_WM_KEY: rh_on_key((UINT)wp); return 0;
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) {
            int dx = g_rh.hov_hdx, dy = g_rh.hov_hdy;
            LPCWSTR cur = (g_rh.drag_kind == RH_DRAG_WINDOW || g_rh.drag_kind == RH_DRAG_SEL_MOVE || g_rh.st.hover_tag == RH_HIT_LIVE_GRIP) ? IDC_SIZEALL
                : rh_hits_is_ptr(&g_rh.hits, g_rh.st.hover_tag) ? IDC_HAND
                : (dx && dy) ? (dx == dy ? IDC_SIZENWSE : IDC_SIZENESW) : dx ? IDC_SIZEWE : dy ? IDC_SIZENS
                : (g_rh.st.kind == RH_KIND_PROMPT || (g_rh.st.kind == RH_KIND_SELECTION && g_rh.st.mode == RH_MODE_AREA)) ? IDC_CROSS : IDC_ARROW;
            SetCursor(LoadCursorW(NULL, cur)); return TRUE;
        }
        break;
    case WM_DPICHANGED: g_rh.dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96); rh_layout_window(); rh_present(); return 0;
    case WM_SETTINGCHANGE: if (lp && !wcscmp((const wchar_t *)lp, L"ImmersiveColorSet")) { g_rh.st.dark = hx_win_apps_use_dark_theme(); rh_present(); } return 0;
    case RH_WM_UPD: {
        RhUpdMsg *m = (RhUpdMsg *)lp;
        if (m) { rh_apply_on_ui(m->seq, m->kind, m->mode, m->flags, m->elapsed_ms, m->fps, m->max_h, m->mic, m->sys, m->meta); free(m->meta); free(m); }
        return 0;
    }
    case RH_WM_RECT: {
        HgRect sr;
        if (g_rh.st.kind == RH_KIND_SELECTION) { g_rh.st.has_sel_rect = rh_load_rect(&sr); if (g_rh.st.has_sel_rect) g_rh.st.sel_rect = sr; rh_present(); }
        return 0;
    }
    case RH_WM_DISP: if (g_rh.st.kind != RH_KIND_HIDDEN) { rh_layout_window(); rh_present(); } return 0;
    case RH_WM_CLOSE: {
        AcquireSRWLockShared(&g_rh_seq_lock); bool cur = ((uint64_t)wp >= g_rh_seq); ReleaseSRWLockShared(&g_rh_seq_lock);
        if (cur) { rh_destroy_ui(); if ((uint64_t)wp > g_rh_applied_cseq) g_rh_applied_cseq = (uint64_t)wp; }
        return 0;
    }
    case WM_CLOSE: rh_destroy_ui(); return 0;
    case WM_NCDESTROY: {
        RemovePropW(hwnd, L"NonRudeHWND"); bool owned = false;
        AcquireSRWLockExclusive(&g_rh_seq_lock);
        if (g_rh_hwnd == hwnd) { g_rh_hwnd = NULL; g_rh_tid = 0; owned = true; }
        ReleaseSRWLockExclusive(&g_rh_seq_lock);
        if (owned) { rh_dismiss(); rh_free_ui_res(); }
        break;
    }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}
static void rh_apply_on_ui(uint64_t seq, uint64_t kind, uint64_t mode, uint64_t flags, uint64_t elapsed_ms,
                           uint64_t fps, uint64_t max_h, float mic, float sys, const wchar_t *meta) {
    AcquireSRWLockShared(&g_rh_seq_lock); uint64_t latest = g_rh_seq, cs = g_rh_cseq; ReleaseSRWLockShared(&g_rh_seq_lock);
    if (seq < latest) return;
    if (cs > g_rh_applied_cseq) { rh_destroy_ui(); g_rh_applied_cseq = cs; if (cs > seq) return; }
    if (kind > RH_KIND_SELECTION) kind = RH_KIND_HIDDEN;
    if (kind == RH_KIND_HIDDEN) { if (g_rh_hwnd) rh_dismiss(); return; }
    hx_win_init_once();
    if (!g_rh_cls_reg) {
        WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = rh_wnd_proc, .hInstance = GetModuleHandleW(NULL), .lpszClassName = RH_CLASS };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_rh_cls_reg = true;
    }
    if (!g_rh_hwnd) {
        HWND h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, RH_CLASS,
                                 L"Blood Hex Recording HUD", WS_POPUP, 0, 0, 160, 44, NULL, NULL, GetModuleHandleW(NULL), NULL);
        if (!h) return;
        hg_win_apply_layered(h, true); // WDA_EXCLUDEFROMCAPTURE + NonRudeHWND + no DWM transitions
        AcquireSRWLockExclusive(&g_rh_seq_lock);
        bool cur = (seq == g_rh_seq && g_rh_cseq <= seq);
        if (cur) { g_rh_hwnd = h; g_rh_tid = GetCurrentThreadId(); }
        ReleaseSRWLockExclusive(&g_rh_seq_lock);
        if (!cur) { DestroyWindow(h); return; }
        g_rh.dpi = hg_win_dpi(h); g_rh.click_through = false;
        rh_meter_reset(&g_rh.st.mic); rh_meter_reset(&g_rh.st.sys);
    }
    RhState *st = &g_rh.st; bool kind_ch = (g_rh.last_kind != kind), menu_closed = false;
    float prev_lw = (kind == RH_KIND_LIVE && !kind_ch) ? rh_live_width(&g_rh_gfx, st->elapsed_ms) : 0.0f;
    st->kind = kind; st->mode = mode <= RH_MODE_SCREEN ? mode : RH_MODE_AREA;
    st->flags = flags; st->elapsed_ms = elapsed_ms; st->fps = fps ? fps : 60u; st->max_height = max_h;
    st->dark = hx_win_apps_use_dark_theme(); st->reduced_motion = hg_reduce_motion();
    // screen_rec_win.c reports smoothed peaks at 2.5x (same as macOS); divide by 8 for RMS-scale metering.
    rh_meter_feed(&st->mic, (isfinite(mic) && mic > 0.0f) ? (double)fminf(mic, 1.0f) / 8.0 : 0.0);
    rh_meter_feed(&st->sys, (isfinite(sys) && sys > 0.0f) ? (double)fminf(sys, 1.0f) / 8.0 : 0.0);
    if (meta && meta[0]) rh_parse_meta_tsv(meta, &g_rh.mics, &g_rh.mic_sel, &g_rh.cams, &g_rh.cam_sel);
    HgRect sr; if (g_rh.drag_kind == RH_DRAG_NONE && rh_load_rect(&sr)) { st->sel_rect = sr; st->has_sel_rect = true; }
    if (kind != RH_KIND_LIVE) { st->discard_confirm_local = false; rh_arm_confirm(false, 0); }
    if (kind != RH_KIND_SETUP && kind != RH_KIND_SELECTION) { st->open_menu = RH_MENU_NONE; st->options_page = RH_PAGE_ROOT; }
    if ((flags & RH_FLAG_CAM_UNAVAILABLE) && st->open_menu == RH_MENU_CAM) { st->open_menu = RH_MENU_NONE; menu_closed = true; }
    if (kind == RH_KIND_LIVE && g_rh.last_kind != RH_KIND_LIVE && g_rh.last_kind != RH_KIND_PROCESSING) g_rh.has_saved_live = false;
    if (kind_ch) { st->now = 0.0; st->hover_tag = st->pressed_tag = RH_HIT_NONE; g_rh.disc_cams_done = false; }
    g_rh.last_kind = kind;
    bool w_ch = (kind == RH_KIND_LIVE && !kind_ch && fabsf(rh_live_width(&g_rh_gfx, elapsed_ms) - prev_lw) > 0.1f);
    if (kind_ch || w_ch || (menu_closed && kind == RH_KIND_SETUP)) rh_layout_window();
    rh_sync_kb_hook(); rh_present(); rh_sync_timer();
}

// ---- Exported C ABI (exact 6 symbols) ----
uint64_t hex_mac_rec_hud_update(uint64_t kind, uint64_t mode, uint64_t flags, uint64_t elapsed_ms,
                                uint64_t fps, uint64_t max_height, float mic_level, float sys_level,
                                const uint8_t *meta_tsv, uint64_t meta_len) {
    wchar_t *meta = NULL;
    if (meta_tsv && meta_len > 0) {
        uint64_t n = meta_len > RH_META_MAX ? hex_utf8_safe_prefix((const char *)meta_tsv, meta_len, RH_META_MAX) : meta_len;
        if (n > 0) meta = hx_utf8_to_wide(meta_tsv, n);
    }
    AcquireSRWLockExclusive(&g_rh_seq_lock); uint64_t seq = ++g_rh_seq; HWND h = g_rh_hwnd; DWORD tid = g_rh_tid; ReleaseSRWLockExclusive(&g_rh_seq_lock);
    if (h && tid && tid != GetCurrentThreadId()) {
        RhUpdMsg *m = (RhUpdMsg *)calloc(1, sizeof(*m));
        if (!m) { free(meta); return 0; }
        *m = (RhUpdMsg){ seq, kind, mode, flags, elapsed_ms, fps, max_height, mic_level, sys_level, meta };
        if (!PostMessageW(h, RH_WM_UPD, 0, (LPARAM)m)) { free(meta); free(m); return 0; }
        return 1;
    }
    rh_apply_on_ui(seq, kind, mode, flags, elapsed_ms, fps, max_height, mic_level, sys_level, meta);
    free(meta); return 1;
}
uint64_t hex_mac_rec_hud_poll(uint64_t *out_words, uint64_t cap) {
    if (!out_words || cap < 2u) return 0;
    AcquireSRWLockExclusive(&g_rh_lock);
    if (g_rh_w == g_rh_r) { ReleaseSRWLockExclusive(&g_rh_lock); return 0; }
    RhEvent ev = g_rh_ring[(g_rh_r++) % RH_RING_CAP]; ReleaseSRWLockExclusive(&g_rh_lock);
    out_words[0] = ev.act; out_words[1] = ev.arg; return 2;
}
uint64_t hex_mac_rec_hud_set_rect(double x, double y, double w, double h) {
    if (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h) || w < 0.0 || h < 0.0) return 0;
    rh_store_rect(x, y, w, h);
    AcquireSRWLockShared(&g_rh_seq_lock); HWND hw = g_rh_hwnd; DWORD tid = g_rh_tid; ReleaseSRWLockShared(&g_rh_seq_lock);
    if (hw && tid && tid != GetCurrentThreadId()) (void)PostMessageW(hw, RH_WM_RECT, 0, 0);
    else if (hw && g_rh.st.kind == RH_KIND_SELECTION) {
        g_rh.st.sel_rect = hg_rc((float)x, (float)y, (float)w, (float)h); g_rh.st.has_sel_rect = (w > 0 && h > 0); rh_present();
    }
    return 1;
}
uint64_t hex_mac_rec_hud_get_rect(double *out_xywh, uint64_t cap) {
    if (!out_xywh || cap < 4u) return 0;
    AcquireSRWLockShared(&g_rh_lock);
    if (!g_rh_rect_valid) { ReleaseSRWLockShared(&g_rh_lock); return 0; }
    out_xywh[0] = g_rh_rx; out_xywh[1] = g_rh_ry; out_xywh[2] = g_rh_rw; out_xywh[3] = g_rh_rh;
    ReleaseSRWLockShared(&g_rh_lock); return 1;
}
uint64_t hex_mac_rec_hud_set_display(uint64_t did) {
    atomic_store_explicit(&g_rh_target_did, did, memory_order_release);
    AcquireSRWLockShared(&g_rh_seq_lock); HWND hw = g_rh_hwnd; DWORD tid = g_rh_tid; ReleaseSRWLockShared(&g_rh_seq_lock);
    if (hw && tid && tid != GetCurrentThreadId()) (void)PostMessageW(hw, RH_WM_DISP, 0, 0);
    else if (hw && g_rh.st.kind != RH_KIND_HIDDEN) { rh_layout_window(); rh_present(); }
    return 1;
}
uint64_t hex_mac_rec_hud_close(void) {
    AcquireSRWLockExclusive(&g_rh_seq_lock);
    uint64_t seq = ++g_rh_seq; g_rh_cseq = seq; HWND h = g_rh_hwnd; DWORD tid = g_rh_tid;
    ReleaseSRWLockExclusive(&g_rh_seq_lock);
    if (!h) return 1;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(h, RH_WM_CLOSE, (WPARAM)seq, 0); return 1; }
    rh_destroy_ui(); if (seq > g_rh_applied_cseq) g_rh_applied_cseq = seq; return 1;
}
