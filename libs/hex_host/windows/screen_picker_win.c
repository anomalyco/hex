// Windows 11 interactive per-monitor screen picker (Direct2D + DirectWrite, Per-Monitor V2 DPI).
// Mirrors mac/screen_picker_{mac.m,reticle.h,toolbar.h} and reuses mac/screen_picker_geom.h.
// Modes: 0=Area, 1=Window, 2=Screen, 3=Record, 4=Text (OCR). Virtual-screen physical px output.
// Exports exact 3 ABI symbols: hex_mac_picker_{open,close,poll}.
#include "glass_win.h"
#include "screen_picker_geom.h"
#include "screen_picker_draw_win.h"
#include <windowsx.h>
#include <limits.h>
#include <stdio.h>

#define SP_CLASS L"BloodHexScreenPickerWnd"
typedef struct { uint64_t seq, mode, mic, sys, freeze; } SpOpenMsg;

static SRWLOCK g_sp_lock = SRWLOCK_INIT;
static uint64_t g_sp_seq = 0, g_sp_open_seq = 0, g_sp_close_seq = 0;
static uint64_t g_sp_status = 0, g_sp_mode = 0, g_sp_target = 0, g_sp_flags = 0;
static double g_sp_rect[4] = { 0, 0, 0, 0 };
static _Atomic uint64_t g_sp_tap_seq = 0;
static _Atomic bool g_sp_intercept_set = false;
static void sp_clear_intercept(void) { if (atomic_exchange_explicit(&g_sp_intercept_set, false, memory_order_acq_rel)) hex_mac_hotkey_set_picker_intercept(NULL); }
static HWND g_sp_host_hwnd = NULL;
static DWORD g_sp_tid = 0;
static HHOOK g_sp_kb_hook = NULL;
static bool g_sp_cls_reg = false, g_sp_active = false;
static SpState g_sp;
static HgGfx g_sp_gfx = { 0 };
#ifdef HEX_WIN_OVERLAY_TEST
static bool g_sp_test_headless = true;
#endif

static bool sp_post_result(uint64_t seq, uint64_t st, uint64_t mode, uint64_t tgt, const double r4[4], uint64_t fl) {
    bool ok = false;
    AcquireSRWLockExclusive(&g_sp_lock);
    if (seq && seq == g_sp_open_seq && seq > g_sp_close_seq) {
        g_sp_close_seq = seq; // retire seq so a late or duplicate result cannot overwrite it
        g_sp_status = st; g_sp_mode = mode; g_sp_target = tgt; g_sp_flags = fl;
        for (int i = 0; i < 4; i++) g_sp_rect[i] = r4 ? r4[i] : 0.0;
        atomic_store_explicit(&g_sp_tap_seq, 0u, memory_order_release);
        ok = true;
    }
    ReleaseSRWLockExclusive(&g_sp_lock);
    if (ok) hex_mac_wake_ui();
    return ok;
}

// ---- Window list (via hex_mac_screen_list_windows) & frozen capture ----
static void sp_parse_windows(SpState *st, const uint8_t *buf, uint64_t n) {
    st->win_n = 0;
    uint64_t pos = 0;
    while (pos < n && st->win_n < SP_MAX_WINS) {
        uint64_t end = pos;
        while (end < n && buf[end] != '\n') end++;
        const char *col[8] = { 0 }; size_t clen[8] = { 0 }; int ci = 0;
        uint64_t cs = pos;
        for (uint64_t i = pos; i <= end && ci < 8; i++) {
            if (i == end || buf[i] == '\t') { col[ci] = (const char *)(buf + cs); clen[ci] = (size_t)(i - cs); ci++; cs = i + 1; }
        }
        if (ci >= 6) {
            char tmp[64];
            #define SP_NUM(idx, fn, dst) do { size_t k = clen[idx] < 63 ? clen[idx] : 63; memcpy(tmp, col[idx], k); tmp[k] = 0; dst = fn(tmp, NULL, 10); } while (0)
            unsigned long long wid = 0; long long x = 0, y = 0, w = 0, h = 0;
            SP_NUM(0, strtoull, wid); SP_NUM(2, strtoll, x); SP_NUM(3, strtoll, y); SP_NUM(4, strtoll, w); SP_NUM(5, strtoll, h);
            #undef SP_NUM
            if (wid && w >= 4 && h >= 4) {
                SpWin *sw = &st->wins[st->win_n++];
                sw->wid = (uint64_t)wid;
                sw->rc = (RECT){ (LONG)x, (LONG)y, (LONG)(x + w), (LONG)(y + h) };
                const char *nm = (ci >= 8 && clen[7] > 0) ? col[7] : ((ci >= 7 && clen[6] > 0) ? col[6] : "Window");
                size_t nl = (ci >= 8 && clen[7] > 0) ? clen[7] : ((ci >= 7 && clen[6] > 0) ? clen[6] : 6u);
                uint64_t safe = hex_utf8_safe_prefix(nm, (uint64_t)nl, 180u);
                wchar_t *wn = safe ? hx_utf8_to_wide((const uint8_t *)nm, safe) : NULL;
                wcsncpy(sw->label, (wn && wn[0]) ? wn : L"Window", 63); sw->label[63] = 0;
                free(wn);
            }
        }
        pos = end + 1;
    }
}

static void sp_load_windows(SpState *st) {
    uint8_t *buf = (uint8_t *)malloc(SP_WIN_BUF);
    if (!buf) { st->win_n = 0; return; }
    uint64_t n = hex_mac_screen_list_windows(buf, SP_WIN_BUF);
    sp_parse_windows(st, buf, n);
    free(buf);
}

static uint8_t *sp_capture_rect(RECT rc, uint32_t *ow, uint32_t *oh) {
    int w = rc.right - rc.left, h = rc.bottom - rc.top;
    if (w <= 0 || h <= 0 || w > 8192 || h > 8192) return NULL;
    HDC sdc = GetDC(NULL); if (!sdc) return NULL;
    HDC mdc = CreateCompatibleDC(sdc);
    BITMAPINFO bi = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = w, .biHeight = -h,
                                     .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    void *bits = NULL;
    HBITMAP bmp = mdc ? CreateDIBSection(mdc, &bi, DIB_RGB_COLORS, &bits, NULL, 0) : NULL;
    uint8_t *out = NULL;
    if (bmp && bits) {
        HBITMAP old = (HBITMAP)SelectObject(mdc, bmp);
        if (BitBlt(mdc, 0, 0, w, h, sdc, rc.left, rc.top, SRCCOPY | CAPTUREBLT)) {
            GdiFlush();
            size_t sz = (size_t)w * h * 4u;
            out = (uint8_t *)malloc(sz);
            if (out) { memcpy(out, bits, sz); for (size_t i = 3; i < sz; i += 4) out[i] = 255u; }
        }
        SelectObject(mdc, old);
    }
    if (bmp) DeleteObject(bmp);
    if (mdc) DeleteDC(mdc);
    ReleaseDC(NULL, sdc);
    if (out) { *ow = (uint32_t)w; *oh = (uint32_t)h; }
    return out;
}

static void sp_drop_frozen(SpMon *m) {
    hg_rel(&m->frozen_bmp); m->frozen_rt = NULL;
    free(m->frozen_px); m->frozen_px = NULL; m->fw = m->fh = 0;
}

// ---- Present, input & lifecycle ----
static void sp_present_mon(int idx) {
    if (idx < 0 || idx >= g_sp.mon_n) return;
    SpMon *m = &g_sp.mons[idx];
    if (!m->hwnd) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_sp_test_headless) return;
#endif
    int pw = m->rc.right - m->rc.left, ph = m->rc.bottom - m->rc.top;
    if (!hg_surf_ensure(&m->surf, pw, ph)) return;
    for (int t = 0; t < 2; t++) {
        if (!hg_gfx_begin(&g_sp_gfx, &m->surf, m->dpi)) return;
        sp_draw_mon(&g_sp, m, &g_sp_gfx, idx == g_sp.host_idx);
        if (hg_gfx_end(&g_sp_gfx)) break;
    }
    hg_surf_present_layered(m->hwnd, &m->surf, m->rc.left, m->rc.top, 255);
}

static void sp_present_all(void) { for (int i = 0; i < g_sp.mon_n; i++) sp_present_mon(i); }

static void sp_teardown(void) {
    sp_clear_intercept();
    if (g_sp_kb_hook) { UnhookWindowsHookEx(g_sp_kb_hook); g_sp_kb_hook = NULL; }
    atomic_store_explicit(&g_sp_tap_seq, 0u, memory_order_release);
    AcquireSRWLockExclusive(&g_sp_lock);
    g_sp_host_hwnd = NULL; g_sp_tid = 0;
    ReleaseSRWLockExclusive(&g_sp_lock);
    for (int i = 0; i < g_sp.mon_n; i++) {
        SpMon *m = &g_sp.mons[i];
        if (m->hwnd) {
            SetWindowLongPtrW(m->hwnd, GWLP_USERDATA, 0);
            KillTimer(m->hwnd, SP_TMR_ANIM);
            DestroyWindow(m->hwnd); m->hwnd = NULL;
        }
        sp_drop_frozen(m);
        hg_surf_free(&m->surf);
    }
    g_sp.mon_n = 0; g_sp.win_n = 0; g_sp.completed = true; g_sp_active = false;
    hg_gfx_free(&g_sp_gfx);
}

static void sp_confirm(uint64_t mode, uint64_t tgt, const double r4[4]) {
    if (!g_sp_active || g_sp.completed) return;
    g_sp.completed = true;
    uint64_t seq = g_sp.open_seq;
    uint64_t fl = (mode == SP_M_REC) ? ((g_sp.rec_mic ? 1u : 0u) | (g_sp.rec_sys ? 2u : 0u)) : 0u;
    sp_teardown();
    (void)sp_post_result(seq, 1u, mode, tgt, r4, fl);
}

static void sp_cancel(void) {
    if (!g_sp_active || g_sp.completed) return;
    g_sp.completed = true;
    uint64_t seq = g_sp.open_seq;
    sp_teardown();
    (void)sp_post_result(seq, 2u, 0u, 0u, NULL, 0u);
}

static void sp_update_hover(SpState *st, POINT scr) {
    if (st->mode == SP_M_WIN) {
        for (int i = 0; i < st->win_n; i++) {
            if (PtInRect(&st->wins[i].rc, scr)) {
                st->has_hov = true; st->hov_target = st->wins[i].wid; st->hov_rc = st->wins[i].rc;
                wcsncpy(st->hov_title, st->wins[i].label, 95); st->hov_title[95] = 0;
                return;
            }
        }
    } else if (st->mode == SP_M_SCR) {
        for (int i = 0; i < st->mon_n; i++) {
            if (PtInRect(&st->mons[i].rc, scr)) {
                st->has_hov = true; st->hov_target = st->mons[i].did; st->hov_rc = st->mons[i].rc;
                wcsncpy(st->hov_title, st->mons[i].label, 95); st->hov_title[95] = 0;
                return;
            }
        }
    }
    st->has_hov = false; st->hov_target = 0;
}

static void sp_set_mode(uint64_t m) {
    if (m > SP_M_TEXT) m = SP_M_AREA;
    if (g_sp.mode == m) return;
    g_sp.mode = m;
    if (m == SP_M_WIN) sp_load_windows(&g_sp);
    if (m == SP_M_WIN || m == SP_M_REC) for (int i = 0; i < g_sp.mon_n; i++) sp_drop_frozen(&g_sp.mons[i]);
    for (int i = 0; i < g_sp.mon_n; i++) {
        SpMon *mn = &g_sp.mons[i];
        mn->has_sel = mn->sel_staged = mn->dragging = false; mn->drag_h = mn->hov_h = SP_H_NONE;
    }
    POINT cur = { 0, 0 }; (void)GetCursorPos(&cur);
    sp_update_hover(&g_sp, cur);
    if (g_sp.host_idx >= 0 && g_sp.host_idx < g_sp.mon_n) {
        SpMon *hm = &g_sp.mons[g_sp.host_idx]; float sw, sh; sp_dip_sz(hm, &sw, &sh);
        sp_layout_bar(&g_sp, &g_sp_gfx, sw, sh, false);
#ifdef HEX_WIN_OVERLAY_TEST
        if (!g_sp_test_headless)
#endif
        if (hm->hwnd && !hg_reduce_motion()) { g_sp.last_anim = 0; SetTimer(hm->hwnd, SP_TMR_ANIM, 16, NULL); }
    }
    sp_present_all();
}

static void sp_confirm_full_rec(void) {
    if (g_sp.completed || g_sp.mode != SP_M_REC || g_sp.mon_n == 0) return;
    for (int i = 0; i < g_sp.mon_n; i++) if (g_sp.mons[i].dragging) return;
    POINT cur = { 0, 0 }; (void)GetCursorPos(&cur);
    uint64_t did = g_sp.mons[g_sp.host_idx < g_sp.mon_n ? g_sp.host_idx : 0].did;
    for (int i = 0; i < g_sp.mon_n; i++) if (PtInRect(&g_sp.mons[i].rc, cur)) { did = g_sp.mons[i].did; break; }
    double z[4] = { 0, 0, 0, 0 };
    sp_confirm(SP_M_REC, did, z);
}

static void sp_handle_key(WPARAM vk) {
    if (!g_sp_active || g_sp.completed) return;
    if (vk == VK_ESCAPE) { sp_cancel(); return; }
    if (vk == VK_SPACE) {
        for (int i = 0; i < g_sp.mon_n; i++) if (g_sp.mons[i].dragging) return;
        if (g_sp.mode <= SP_M_WIN) sp_set_mode(1u - g_sp.mode);
        else if (g_sp.mode == SP_M_REC) sp_confirm_full_rec();
        return;
    }
    if (vk == VK_RETURN) {
        if (sp_is_area(g_sp.mode)) {
            for (int i = 0; i < g_sp.mon_n; i++) {
                SpMon *m = &g_sp.mons[i];
                if (m->has_sel && hg_rw(m->sel) > 0.5f && hg_rh(m->sel) > 0.5f) {
                    double r4[4]; sp_sel_to_px(m, m->sel, r4); sp_confirm(g_sp.mode, m->did, r4); return;
                }
            }
            if (g_sp.mode == SP_M_REC) sp_confirm_full_rec();
        } else if (g_sp.has_hov) {
            double r4[4] = { (double)g_sp.hov_rc.left, (double)g_sp.hov_rc.top,
                             (double)(g_sp.hov_rc.right - g_sp.hov_rc.left),
                             (double)(g_sp.hov_rc.bottom - g_sp.hov_rc.top) };
            sp_confirm(g_sp.mode, g_sp.hov_target, r4);
        }
    }
}

static int sp_hit_bar(const SpState *st, float x, float y) {
    for (int i = 0; i < st->btn_n; i++) if (hg_pt_in(st->btns[i].r, x, y)) return st->btns[i].id;
    return SP_B_NONE;
}

static uint64_t sp_hotkey_intercept(uint64_t kind, uint64_t kvk, uint64_t mods, uint64_t active) {
    uint64_t seq = atomic_load_explicit(&g_sp_tap_seq, memory_order_acquire);
    if (!seq || !active || kind != 1u || mods != 0u) return 0u;
    if (kvk != 53u && kvk != 49u) return 0u;
    AcquireSRWLockShared(&g_sp_lock); HWND h = g_sp_host_hwnd; ReleaseSRWLockShared(&g_sp_lock);
    if (!h) return 0u;
    (void)PostMessageW(h, SP_WM_KEY, kvk == 53u ? VK_ESCAPE : VK_SPACE, (LPARAM)seq);
    return 1u;
}

static bool sp_is_ctrl_vk(WPARAM vk) { return vk == VK_CONTROL || vk == VK_LCONTROL || vk == VK_RCONTROL; }
static bool sp_ctrl_held(void) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_sp_test_headless) return false;
#endif
    return (GetAsyncKeyState(VK_CONTROL) & 0x8000) != 0;
}
static void sp_set_loupe(bool want) {
    if (g_sp.show_loupe == want) return;
    g_sp.show_loupe = want;
    if (g_sp_active && !g_sp.completed && g_sp.mode == SP_M_AREA) sp_present_all();
}

static LRESULT CALLBACK sp_kb_proc(int code, WPARAM wp, LPARAM lp) {
    if (code == HC_ACTION && lp && (wp == WM_KEYDOWN || wp == WM_SYSKEYDOWN || wp == WM_KEYUP || wp == WM_SYSKEYUP)) {
        const KBDLLHOOKSTRUCT *ks = (const KBDLLHOOKSTRUCT *)lp;
        if (ks->dwExtraInfo != (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG) {
            if (sp_is_ctrl_vk(ks->vkCode) && !(ks->vkCode == VK_LCONTROL && (ks->scanCode & 0x200u) != 0u)) {
                uint64_t seq = atomic_load_explicit(&g_sp_tap_seq, memory_order_acquire);
                if (seq) {
                    bool down = (wp == WM_KEYDOWN || wp == WM_SYSKEYDOWN);
                    if (!down && (ks->vkCode == VK_LCONTROL || ks->vkCode == VK_RCONTROL)) {
                        int other = (ks->vkCode == VK_LCONTROL) ? VK_RCONTROL : VK_LCONTROL;
                        if ((GetAsyncKeyState(other) & 0x8000) != 0) down = true;
                    }
                    AcquireSRWLockShared(&g_sp_lock); HWND h = g_sp_host_hwnd; ReleaseSRWLockShared(&g_sp_lock);
                    if (h) (void)PostMessageW(h, SP_WM_LOUPE, down ? 1u : 0u, (LPARAM)seq);
                }
            } else if (ks->vkCode == VK_ESCAPE || ks->vkCode == VK_SPACE || ks->vkCode == VK_RETURN) {
                bool mod = ((GetAsyncKeyState(VK_CONTROL) | GetAsyncKeyState(VK_MENU) | GetAsyncKeyState(VK_SHIFT) |
                             GetAsyncKeyState(VK_LWIN) | GetAsyncKeyState(VK_RWIN)) & 0x8000) != 0;
                uint64_t seq = atomic_load_explicit(&g_sp_tap_seq, memory_order_acquire);
                if (seq && !mod) {
                    if (wp == WM_KEYDOWN || wp == WM_SYSKEYDOWN) {
                        AcquireSRWLockShared(&g_sp_lock); HWND h = g_sp_host_hwnd; ReleaseSRWLockShared(&g_sp_lock);
                        if (h) (void)PostMessageW(h, SP_WM_KEY, ks->vkCode, (LPARAM)seq);
                    }
                    return 1;
                }
            }
        }
    }
    return CallNextHookEx(g_sp_kb_hook, code, wp, lp);
}

static bool sp_open_ui(uint64_t seq, uint64_t mode, bool mic, bool sys, bool freeze);

static LRESULT CALLBACK sp_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == SP_WM_OPEN) {
        SpOpenMsg *om = (SpOpenMsg *)lp;
        if (om) { if (!sp_open_ui(om->seq, om->mode, om->mic != 0, om->sys != 0, (om->freeze & 1u) != 0)) sp_post_result(om->seq, 2, 0, 0, NULL, 0); free(om); }
        return 0;
    }
    if (msg == SP_WM_CLOSE) { if (g_sp_active && g_sp.open_seq <= (uint64_t)wp) sp_teardown(); return 0; }
    if (msg == SP_WM_KEY) { if (g_sp_active && (uint64_t)lp == g_sp.open_seq) sp_handle_key(wp); return 0; }
    if (msg == SP_WM_LOUPE) { if (g_sp_active && (uint64_t)lp == g_sp.open_seq) sp_set_loupe(wp != 0); return 0; }
    if (msg == WM_MOUSEACTIVATE) return MA_NOACTIVATE;
    if (msg == WM_CLOSE) { sp_cancel(); return 0; }
    if (msg == WM_NCDESTROY) {
        RemovePropW(hwnd, L"NonRudeHWND");
        int di = (int)(GetWindowLongPtrW(hwnd, GWLP_USERDATA) - 1);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if (g_sp_active && di >= 0 && di < g_sp.mon_n && g_sp.mons[di].hwnd == hwnd) {
            g_sp.mons[di].hwnd = NULL;
            sp_cancel();
        }
        return DefWindowProcW(hwnd, msg, wp, lp);
    }

    int idx = (int)(GetWindowLongPtrW(hwnd, GWLP_USERDATA) - 1);
    if (!g_sp_active || idx < 0 || idx >= g_sp.mon_n) return DefWindowProcW(hwnd, msg, wp, lp);
    SpMon *m = &g_sp.mons[idx];
    bool is_host = (idx == g_sp.host_idx);
    float sc = sp_sc(m), sw = 0, sh = 0; sp_dip_sz(m, &sw, &sh);

    switch (msg) {
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) {
            LPCWSTR cur = NULL;
            if (m->over_bar || g_sp.hov_btn == SP_B_CONFIRM) cur = g_sp.hov_btn ? IDC_HAND : IDC_ARROW;
            else if (m->hov_h == SP_H_NW || m->hov_h == SP_H_SE) cur = IDC_SIZENWSE;
            else if (m->hov_h == SP_H_NE || m->hov_h == SP_H_SW) cur = IDC_SIZENESW;
            else if (m->hov_h == SP_H_N || m->hov_h == SP_H_S) cur = IDC_SIZENS;
            else if (m->hov_h == SP_H_E || m->hov_h == SP_H_W) cur = IDC_SIZEWE;
            else if (m->hov_h == SP_H_MOVE) cur = IDC_SIZEALL;
            SetCursor(cur ? LoadCursorW(NULL, cur) : NULL);
            return TRUE;
        }
        break;
    case WM_MOUSEMOVE: {
        g_sp.show_loupe = sp_loupe_from_mk(wp);
        if (!m->tracking) {
            TRACKMOUSEEVENT tme = { sizeof(tme), TME_LEAVE, hwnd, 0 };
            if (TrackMouseEvent(&tme)) m->tracking = true;
        }
        float x = hg_clampf((float)GET_X_LPARAM(lp) / sc, 0.0f, sw);
        float y = hg_clampf((float)GET_Y_LPARAM(lp) / sc, 0.0f, sh);
        m->has_cur = true; m->cur = (HgPt){ x, y };
        if (m->dragging) {
            if (m->drag_h != SP_H_NONE) {
                m->sel = sp_apply_handle(m->sel0, m->drag_h, x - m->drag0.x, y - m->drag0.y, sw, sh, g_sp.mode == SP_M_REC);
                m->has_sel = true;
            } else {
                double rx, ry, rw, rh;
                if (hex_picker_finalize_rect(m->drag0.x, m->drag0.y, x, y, sw, sh, g_sp.mode == SP_M_REC, &rx, &ry, &rw, &rh)) {
                    m->sel = hg_rc((float)rx, (float)ry, (float)rw, (float)rh); m->has_sel = true;
                } else m->has_sel = false;
            }
            sp_present_mon(idx); return 0;
        }
        m->over_bar = is_host && hg_pt_in(g_sp.bar_r, x, y);
        g_sp.hov_btn = m->over_bar ? sp_hit_bar(&g_sp, x, y) : (hg_pt_in(m->confirm_r, x, y) ? SP_B_CONFIRM : SP_B_NONE);
        m->hov_h = (!m->over_bar && !g_sp.hov_btn && m->sel_staged && m->has_sel) ? sp_hit_handle(m->sel, x, y) : SP_H_NONE;
        if (!sp_is_area(g_sp.mode)) {
            POINT sp = { m->rc.left + GET_X_LPARAM(lp), m->rc.top + GET_Y_LPARAM(lp) };
            sp_update_hover(&g_sp, sp); sp_present_all();
        } else sp_present_mon(idx);
        return 0;
    }
    case WM_MOUSELEAVE:
        m->tracking = false;
        if (!m->dragging) { m->has_cur = m->over_bar = false; m->hov_h = SP_H_NONE; if (is_host) g_sp.hov_btn = SP_B_NONE; sp_present_mon(idx); }
        return 0;
    case WM_LBUTTONDOWN: {
        g_sp.show_loupe = sp_loupe_from_mk(wp);
        float x = hg_clampf((float)GET_X_LPARAM(lp) / sc, 0.0f, sw);
        float y = hg_clampf((float)GET_Y_LPARAM(lp) / sc, 0.0f, sh);
        if (is_host && hg_pt_in(g_sp.bar_r, x, y)) {
            g_sp.prs_btn = sp_hit_bar(&g_sp, x, y); SetCapture(hwnd); sp_present_mon(idx); return 0;
        }
        if (m->sel_staged && hg_pt_in(m->confirm_r, x, y)) {
            g_sp.prs_btn = SP_B_CONFIRM; SetCapture(hwnd); sp_present_mon(idx); return 0;
        }
        if (!sp_is_area(g_sp.mode)) {
            POINT sp = { m->rc.left + GET_X_LPARAM(lp), m->rc.top + GET_Y_LPARAM(lp) };
            sp_update_hover(&g_sp, sp);
            if (g_sp.has_hov) {
                double r4[4] = { (double)g_sp.hov_rc.left, (double)g_sp.hov_rc.top,
                                 (double)(g_sp.hov_rc.right - g_sp.hov_rc.left),
                                 (double)(g_sp.hov_rc.bottom - g_sp.hov_rc.top) };
                sp_confirm(g_sp.mode, g_sp.hov_target, r4);
            }
            return 0;
        }
        int hh = (m->sel_staged && m->has_sel) ? sp_hit_handle(m->sel, x, y) : SP_H_NONE;
        m->dragging = true; m->drag_h = hh; m->drag0 = (HgPt){ x, y }; m->cur = m->drag0; m->has_cur = true; m->over_bar = false;
        if (hh != SP_H_NONE) m->sel0 = m->sel;
        else { m->has_sel = m->sel_staged = false; m->sel = hg_rc(x, y, 0, 0); }
        SetCapture(hwnd); sp_present_mon(idx); return 0;
    }
    case WM_LBUTTONUP: {
        g_sp.show_loupe = sp_loupe_from_mk(wp);
        float x = hg_clampf((float)GET_X_LPARAM(lp) / sc, 0.0f, sw);
        float y = hg_clampf((float)GET_Y_LPARAM(lp) / sc, 0.0f, sh);
        int pb = g_sp.prs_btn, dh = m->drag_h; bool was_drag = m->dragging;
        g_sp.prs_btn = SP_B_NONE; m->dragging = false; m->drag_h = SP_H_NONE;
        if (GetCapture() == hwnd) ReleaseCapture();
        if (pb != SP_B_NONE) {
            int hb = (is_host && hg_pt_in(g_sp.bar_r, x, y)) ? sp_hit_bar(&g_sp, x, y)
                   : (hg_pt_in(m->confirm_r, x, y) ? SP_B_CONFIRM : SP_B_NONE);
            if (pb == hb) {
                if (pb >= SP_B_M0 && pb <= SP_B_M4) { sp_set_mode((uint64_t)(pb - SP_B_M0)); return 0; }
                if (pb == SP_B_MIC) { g_sp.rec_mic = !g_sp.rec_mic; sp_present_mon(idx); return 0; }
                if (pb == SP_B_SYS) { g_sp.rec_sys = !g_sp.rec_sys; sp_present_mon(idx); return 0; }
                if (pb == SP_B_GO) { sp_confirm_full_rec(); return 0; }
                if (pb == SP_B_CANCEL) { sp_cancel(); return 0; }
                if (pb == SP_B_CONFIRM && m->has_sel) { double r4[4]; sp_sel_to_px(m, m->sel, r4); sp_confirm(g_sp.mode, m->did, r4); return 0; }
            }
            sp_present_mon(idx); return 0;
        }
        if (!was_drag) return 0;
        if (dh != SP_H_NONE) {
            m->sel = sp_apply_handle(m->sel0, dh, x - m->drag0.x, y - m->drag0.y, sw, sh, g_sp.mode == SP_M_REC);
            m->has_sel = m->sel_staged = true; m->hov_h = sp_hit_handle(m->sel, x, y);
            sp_present_mon(idx); return 0;
        }
        double rx, ry, rw, rh;
        if (hex_picker_finalize_rect(m->drag0.x, m->drag0.y, x, y, sw, sh, g_sp.mode == SP_M_REC, &rx, &ry, &rw, &rh)) {
            m->sel = hg_rc((float)rx, (float)ry, (float)rw, (float)rh); m->has_sel = true;
            if ((wp & MK_SHIFT) != 0) { m->sel_staged = true; sp_present_mon(idx); }
            else { double r4[4]; sp_sel_to_px(m, m->sel, r4); sp_confirm(g_sp.mode, m->did, r4); }
        } else { m->has_sel = false; sp_present_mon(idx); }
        return 0;
    }
    case WM_LBUTTONDBLCLK:
        if (m->sel_staged && m->has_sel && hg_pt_in(m->sel, (float)GET_X_LPARAM(lp) / sc, (float)GET_Y_LPARAM(lp) / sc)) {
            double r4[4]; sp_sel_to_px(m, m->sel, r4); sp_confirm(g_sp.mode, m->did, r4); return 0;
        }
        break;
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (g_sp.prs_btn != SP_B_NONE || m->dragging)) {
            g_sp.prs_btn = SP_B_NONE; m->dragging = false; m->drag_h = SP_H_NONE;
            if (!m->sel_staged) m->has_sel = false;
            sp_present_mon(idx);
        }
        return 0;
    case WM_RBUTTONUP: sp_cancel(); return 0;
    case WM_KEYDOWN:
        if (sp_is_ctrl_vk(wp)) { sp_set_loupe(true); return 0; }
        sp_handle_key(wp); return 0;
    case WM_SYSKEYDOWN:
        if (sp_is_ctrl_vk(wp)) sp_set_loupe(true);
        break;
    case WM_KEYUP:
    case WM_SYSKEYUP:
        if (sp_is_ctrl_vk(wp)) { sp_set_loupe(sp_ctrl_held()); return 0; }
        break;
    case WM_TIMER:
        if (wp == SP_TMR_ANIM) {
            double now = hg_now_sec(), dt = g_sp.last_anim > 0 ? fmin(now - g_sp.last_anim, 0.05) : 0.016;
            g_sp.last_anim = now;
            bool a = hg_step(&g_sp.bar_w, HG_C_MOVE, dt, 0.2);
            bool b = hg_step(&g_sp.pill_x, HG_C_MOVE, dt, 0.2);
            bool c = hg_step(&g_sp.pill_w, HG_C_MOVE, dt, 0.2);
            sp_present_mon(idx);
            if (!a && !b && !c) KillTimer(hwnd, SP_TMR_ANIM);
            return 0;
        }
        break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

static BOOL CALLBACK sp_enum_mon_cb(HMONITOR hmon, HDC hdc, LPRECT lprc, LPARAM lp) {
    (void)hdc; (void)lprc;
    SpState *st = (SpState *)lp;
    if (st->mon_n >= SP_MAX_MONS) return FALSE;
    RECT rc = { 0 };
    uint64_t did = hx_win_monitor_id(hmon, &rc);
    if (!did || rc.right <= rc.left || rc.bottom <= rc.top) return TRUE;
    SpMon *m = &st->mons[st->mon_n++];
    memset(m, 0, sizeof(*m));
    m->did = did; m->rc = rc; m->dpi = 96.0f;
    _snwprintf(m->label, 32, L"Display %llu", (unsigned long long)did); m->label[31] = 0;
    return TRUE;
}

static bool sp_open_ui(uint64_t seq, uint64_t mode, bool mic, bool sys, bool freeze) {
    AcquireSRWLockShared(&g_sp_lock);
    bool cur = (seq && seq == g_sp_open_seq && seq > g_sp_close_seq);
    ReleaseSRWLockShared(&g_sp_lock);
    if (!cur) return false;
    if (g_sp_active) sp_teardown();
    hx_win_init_once();
    if (!g_sp_cls_reg) {
        WNDCLASSEXW wc = { .cbSize = sizeof(wc), .style = CS_DBLCLKS, .lpfnWndProc = sp_wnd_proc,
                           .hInstance = GetModuleHandleW(NULL), .lpszClassName = SP_CLASS };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_sp_cls_reg = true;
        else return false;
    }
    memset(&g_sp, 0, sizeof(g_sp));
    g_sp.mode = mode <= SP_M_TEXT ? mode : SP_M_AREA;
    g_sp.open_seq = seq; g_sp.rec_mic = mic; g_sp.rec_sys = sys; g_sp.freeze_req = freeze;
    g_sp.dark = hx_win_apps_use_dark_theme();
    g_sp.show_loupe = sp_ctrl_held();
    (void)EnumDisplayMonitors(NULL, NULL, sp_enum_mon_cb, (LPARAM)&g_sp);
    if (g_sp.mon_n == 0) return false;

    POINT cpt = { 0, 0 }; (void)GetCursorPos(&cpt);
    g_sp.host_idx = 0;
    for (int i = 0; i < g_sp.mon_n; i++) if (PtInRect(&g_sp.mons[i].rc, cpt)) { g_sp.host_idx = i; break; }

    // Capture frozen frames and visible window list BEFORE creating any overlay window.
#ifdef HEX_WIN_OVERLAY_TEST
    if (!g_sp_test_headless)
#endif
    if (freeze && sp_show_frozen(g_sp.mode)) {
        for (int i = 0; i < g_sp.mon_n; i++)
            g_sp.mons[i].frozen_px = sp_capture_rect(g_sp.mons[i].rc, &g_sp.mons[i].fw, &g_sp.mons[i].fh);
    }
    if (g_sp.mode == SP_M_WIN) sp_load_windows(&g_sp);

    HINSTANCE hi = GetModuleHandleW(NULL);
    for (int i = 0; i < g_sp.mon_n; i++) {
        SpMon *m = &g_sp.mons[i];
        HWND h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                                 SP_CLASS, L"Blood Hex Screen Picker", WS_POPUP,
                                 m->rc.left, m->rc.top, m->rc.right - m->rc.left, m->rc.bottom - m->rc.top,
                                 NULL, NULL, hi, NULL);
        if (!h) { sp_teardown(); return false; }
        hg_win_apply_layered(h, true);
        SetWindowLongPtrW(h, GWLP_USERDATA, (LONG_PTR)(i + 1));
        m->hwnd = h; m->dpi = hg_win_dpi(h);
        if (PtInRect(&m->rc, cpt)) {
            float sc = sp_sc(m);
            m->has_cur = true; m->cur = (HgPt){ (float)(cpt.x - m->rc.left) / sc, (float)(cpt.y - m->rc.top) / sc };
        }
    }
    AcquireSRWLockExclusive(&g_sp_lock);
    bool still_cur = (seq == g_sp_open_seq && seq > g_sp_close_seq);
    if (still_cur) { g_sp_host_hwnd = g_sp.mons[g_sp.host_idx].hwnd; g_sp_tid = GetCurrentThreadId(); }
    ReleaseSRWLockExclusive(&g_sp_lock);
    if (!still_cur) { sp_teardown(); return false; }
    g_sp_active = true;
    atomic_store_explicit(&g_sp_tap_seq, seq, memory_order_release);
    hex_mac_hotkey_set_picker_intercept(sp_hotkey_intercept);
    atomic_store_explicit(&g_sp_intercept_set, true, memory_order_release);
    sp_update_hover(&g_sp, cpt);
#ifdef HEX_WIN_OVERLAY_TEST
    if (!g_sp_test_headless)
#endif
    {
        g_sp_kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, sp_kb_proc, hi, 0);
        sp_present_all();
        for (int i = 0; i < g_sp.mon_n; i++) ShowWindow(g_sp.mons[i].hwnd, SW_SHOWNOACTIVATE);
    }
    return true;
}

// ---- Exported C ABI (exact 3 symbols) ----
uint64_t hex_mac_picker_open(uint64_t initial_mode, uint64_t rec_mic, uint64_t rec_sys, uint64_t freeze_screen) {
    uint64_t cm = initial_mode <= SP_M_TEXT ? initial_mode : SP_M_AREA;
    AcquireSRWLockExclusive(&g_sp_lock);
    uint64_t seq = ++g_sp_seq; g_sp_open_seq = seq;
    g_sp_status = g_sp_mode = g_sp_target = g_sp_flags = 0u;
    memset(g_sp_rect, 0, sizeof(g_sp_rect));
    HWND host = g_sp_host_hwnd; DWORD tid = g_sp_tid;
    ReleaseSRWLockExclusive(&g_sp_lock);
    if (host && tid && tid != GetCurrentThreadId()) {
        SpOpenMsg *om = (SpOpenMsg *)calloc(1, sizeof(*om));
        if (!om) return 0u;
        *om = (SpOpenMsg){ seq, cm, rec_mic, rec_sys, freeze_screen };
        if (!PostMessageW(host, SP_WM_OPEN, 0, (LPARAM)om)) { free(om); return 0u; }
        return 1u;
    }
    return sp_open_ui(seq, cm, rec_mic != 0u, rec_sys != 0u, (freeze_screen & 1u) != 0u) ? 1u : 0u;
}

uint64_t hex_mac_picker_close(void) {
    AcquireSRWLockExclusive(&g_sp_lock);
    uint64_t seq = ++g_sp_seq; g_sp_close_seq = seq;
    g_sp_status = g_sp_mode = g_sp_target = g_sp_flags = 0u;
    memset(g_sp_rect, 0, sizeof(g_sp_rect));
    HWND host = g_sp_host_hwnd; DWORD tid = g_sp_tid;
    ReleaseSRWLockExclusive(&g_sp_lock);
    atomic_store_explicit(&g_sp_tap_seq, 0u, memory_order_release);
    if (!host) { sp_clear_intercept(); return 1u; }
    if (tid && tid != GetCurrentThreadId()) {
        sp_clear_intercept();
        (void)PostMessageW(host, SP_WM_CLOSE, (WPARAM)seq, 0);
        return 1u;
    }
    if (g_sp_active && g_sp.open_seq <= seq) sp_teardown();
    else sp_clear_intercept();
    return 1u;
}

uint64_t hex_mac_picker_poll(uint64_t *out_words, uint64_t words_cap, double *out_rect, uint64_t rect_cap) {
    AcquireSRWLockExclusive(&g_sp_lock);
    uint64_t st = g_sp_status;
    if (st == 0u) { ReleaseSRWLockExclusive(&g_sp_lock); return 0u; }
    if (out_words && words_cap >= 1u) out_words[0] = g_sp_mode;
    if (out_words && words_cap >= 2u) out_words[1] = g_sp_target;
    if (out_words && words_cap >= 3u) out_words[2] = g_sp_flags;
    if (out_rect && rect_cap >= 4u) for (int i = 0; i < 4; i++) out_rect[i] = g_sp_rect[i];
    g_sp_status = 0u;
    ReleaseSRWLockExclusive(&g_sp_lock);
    return st;
}
