// Internal interface shared by annot_overlay_win.c, annot_overlay_input_win.c,
// and annot_overlay_ctrl_win.c.
#ifndef HEX_ANNOT_OVERLAY_WIN_H
#define HEX_ANNOT_OVERLAY_WIN_H

#include "annot_capsule_win.h"
#include <windowsx.h>

#define AO_CVS_CLASS       L"BloodHexAnnotCanvasWnd"
#define AO_CAP_CLASS       L"BloodHexAnnotCapsuleWnd"
#define AO_STALL_MS        800ULL
#define AO_UNDO_STRETCH_MS 25000ULL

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

// Shared state (defined once in annot_overlay_win.c).
extern SRWLOCK      hx_ao_mu;
extern uint64_t     hx_ao_seq, hx_ao_open_seq, hx_ao_close_seq;
extern HWND         hx_ao_cvs_hwnd, hx_ao_cap_hwnd;
extern DWORD        hx_ao_tid;
extern _Atomic bool hx_ao_hk_move_q;
extern HHOOK        hx_ao_kb_hook, hx_ao_ms_hook;
extern uint64_t     hx_ao_swallowed[4];
extern AoState      hx_ao_state;
extern HgGfx        hx_ao_gfx;
extern HgSurface    hx_ao_cvs_surf, hx_ao_cap_surf;
#ifdef HEX_WIN_OVERLAY_TEST
extern bool         hx_ao_test_headless;
#endif

// annot_overlay_win.c
uint64_t         hx_ao_now_ms(void);
uint32_t         hx_ao_read_mods(void);
void             hx_ao_push_line_for(uint64_t seq, char *owned);
void             hx_ao_ring_filter_locked(int mode);
bool             hx_ao_set_action_for(uint64_t seq, uint64_t a);
void             hx_ao_push_result_action(uint64_t a);
LRESULT CALLBACK hx_ao_cvs_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);
LRESULT CALLBACK hx_ao_cap_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);

// annot_overlay_input_win.c
void             hx_ao_sync_hook_flags(void);
void             hx_ao_unhook(void);
LRESULT CALLBACK hx_ao_kb_proc(int code, WPARAM wp, LPARAM lp);
LRESULT CALLBACK hx_ao_ms_proc(int code, WPARAM wp, LPARAM lp);
void             hx_ao_sync_hooks(void);
void             hx_ao_reg_classes(void);
void             hx_ao_clear_strokes(void);
bool             hx_ao_mouse_drawing(void);
bool             hx_ao_pt_over_capsule(POINT pt);
void             hx_ao_sync_pen(void);
void             hx_ao_apply_mouse_mode(void);
void             hx_ao_end_stroke(void);
void             hx_ao_canvas_down(HgPt p, bool laser);
void             hx_ao_canvas_drag(HgPt p);
void             hx_ao_canvas_up(HgPt p);
void             hx_ao_ptr_moved(void);
void             hx_ao_update_ptr_draw(void);
void             hx_ao_set_pen(bool on, bool notify);
void             hx_ao_set_hold_draw(bool on);
bool             hx_ao_handle_esc(void);
void             hx_ao_emit_passthrough_click(POINT pt);
void             hx_ao_draw_canvas_scene(HgGfx *g, float w_dip, float h_dip, uint64_t now_ms);
void             hx_ao_present_canvas(uint64_t now_ms);
void             hx_ao_present_capsule(void);

// annot_overlay_ctrl_win.c
void     hx_ao_run_frames(void);
void     hx_ao_frame_at(double now_sec);
uint64_t hx_ao_next_deadline(uint64_t now);
void     hx_ao_arm_deadline(void);
void     hx_ao_hold_undo(bool on, uint64_t now);
void     hx_ao_capsule_pointer(bool inside, POINT ms);
void     hx_ao_run_deadlines(uint64_t now);
bool     hx_ao_build_capsule(uint64_t req_seq);
void     hx_ao_place_capsule(bool anim);
void     hx_ao_relayout_capsule(bool anim);
void     hx_ao_send_session(uint64_t orig_idx, bool remember);
void     hx_ao_set_always_open(bool open, bool anim);
void     hx_ao_set_drop_open(bool open, bool anim);
void     hx_ao_handle_picker_vk(UINT vk, bool ctrl, bool shift);
void     hx_ao_handle_picker_char(wchar_t ch);
void     hx_ao_capsule_hit(int hit, bool shift);
void     hx_ao_teardown(void);
void     hx_ao_set_result_on_ui(uint64_t kind, const wchar_t *t, const wchar_t *d, const wchar_t *p, const wchar_t *s);
void     hx_ao_close_on_ui(uint64_t close_seq);
void     hx_ao_apply_update_on_ui(uint64_t open_seq, uint64_t seq, uint64_t elapsed_ms, float mic);
bool     hx_ao_open_on_ui(uint64_t seq, double x, double y, double w, double h, uint64_t flags);

#endif
