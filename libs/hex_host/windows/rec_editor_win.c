// Native Windows 11 Recording Editor (resizable DWM window, Direct2D + DirectWrite + Media Foundation).
// Exports exact 3 ABI symbols: hex_mac_rec_editor_{open,is_open,close}.
#include "rec_editor_views_win.h"
#include <windowsx.h>

#define RE_CLASS   L"BloodHexRecEditorWnd"
#define RE_IDI_APP 1 // Matches resources/windows/resource.h IDI_APP.

static SRWLOCK g_re_lock = SRWLOCK_INIT;
static uint64_t g_re_seq, g_re_cseq, g_re_gen, g_re_open;
static HWND g_re_hwnd; static DWORD g_re_tid; static bool g_re_cls_reg;
static wchar_t *g_re_pend_path; static uint64_t g_re_pend_bytes, g_re_pend_seq, g_re_pend_gen;
static ReState g_re; static HgGfx g_re_gfx; static HgSurface g_re_surf;
#ifdef HEX_WIN_OVERLAY_TEST
static bool g_re_test_headless = true;
#endif

static wchar_t *re_wdup(const wchar_t *s) {
    if (!s) return NULL;
    size_t n = (wcslen(s) + 1u) * sizeof(wchar_t); wchar_t *p = (wchar_t *)malloc(n);
    if (p) memcpy(p, s, n);
    return p;
}
static void re_post_sync(HWND h, _Atomic bool *skip) {
    if (h && (!skip || !atomic_load_explicit(skip, memory_order_acquire))) (void)PostMessageW(h, RE_WM_SYNC, 0, 0);
}

static DWORD WINAPI re_dec_thread(LPVOID param) {
    ReDecWorker *w = (ReDecWorker *)param;
    bool co_un = false, mf_on = false; IMFSourceReader *rd = NULL;
    if (atomic_load_explicit(&w->stop, memory_order_acquire)) return 0;
    HRESULT hr = re_mf_enter(&co_un, &mf_on);
    ReMediaMeta meta; memset(&meta, 0, sizeof(meta));
    if (SUCCEEDED(hr)) hr = re_open_reader(w->path, &rd, &meta);
    if (FAILED(hr) || !meta.width || !meta.height) {
        AcquireSRWLockExclusive(&w->mu);
        w->failed = true; w->meta_dirty = true;
        re_set_err_w(w->err, 256, L"Could not open recording", FAILED(hr) ? hr : MF_E_UNSUPPORTED_FORMAT);
        ReleaseSRWLockExclusive(&w->mu);
        re_post_sync(w->hwnd, &w->stop); RE_REL(rd); re_mf_leave(co_un, mf_on); return 0;
    }
    meta.file_bytes = w->bytes;
    AcquireSRWLockExclusive(&w->mu);
    w->meta = meta; w->meta_ready = true; w->meta_dirty = true;
    ReleaseSRWLockExclusive(&w->mu);
    re_post_sync(w->hwnd, &w->stop);

    LONGLONG last_ts = -1; int t_next = 0; bool peaks_done = !meta.has_audio || meta.duration_sec > 600.0;
    ReFrame f0 = { 0 };
    if (!atomic_load_explicit(&w->stop, memory_order_acquire) &&
        re_read_frame_at(rd, 0.0, true, 1920u, 1080u, &last_ts, &w->stop, &f0)) {
        AcquireSRWLockExclusive(&w->mu); re_frame_free(&w->prev); w->prev = f0; w->prev_dirty = true; ReleaseSRWLockExclusive(&w->mu);
        re_post_sync(w->hwnd, &w->stop);
    }
    while (!atomic_load_explicit(&w->stop, memory_order_acquire)) {
        bool do_req = false, prec = false; double rsec = 0.0;
        AcquireSRWLockExclusive(&w->mu);
        if (w->has_req) { do_req = true; rsec = w->req_sec; prec = w->req_precise; w->has_req = false; }
        else if ((t_next >= RE_MAX_THUMBS || meta.duration_sec <= 0.0) && peaks_done) {
            while (!w->has_req && !atomic_load_explicit(&w->stop, memory_order_acquire))
                SleepConditionVariableSRW(&w->cv, &w->mu, INFINITE, 0);
            if (w->has_req) { do_req = true; rsec = w->req_sec; prec = w->req_precise; w->has_req = false; }
        }
        ReleaseSRWLockExclusive(&w->mu);
        if (atomic_load_explicit(&w->stop, memory_order_acquire)) break;
        if (do_req) {
            ReFrame fr = { 0 };
            if (re_read_frame_at(rd, rsec, prec, 1920u, 1080u, &last_ts, &w->stop, &fr)) {
                AcquireSRWLockExclusive(&w->mu); re_frame_free(&w->prev); w->prev = fr; w->prev_dirty = true; ReleaseSRWLockExclusive(&w->mu);
                re_post_sync(w->hwnd, &w->stop);
            }
        } else if (t_next < RE_MAX_THUMBS && meta.duration_sec > 0.0) {
            double ts = meta.duration_sec * ((double)t_next + 0.5) / (double)RE_MAX_THUMBS;
            ReFrame th = { 0 };
            if (re_read_frame_at(rd, ts, meta.duration_sec <= 5.0, 220u, 124u, &last_ts, &w->stop, &th)) {
                AcquireSRWLockExclusive(&w->mu);
                re_frame_free(&w->thumbs[t_next]); w->thumbs[t_next] = th; w->thumb_dirty[t_next] = true;
                ReleaseSRWLockExclusive(&w->mu);
                re_post_sync(w->hwnd, &w->stop);
            }
            t_next++;
        } else if (!peaks_done) {
            float pk[RE_PEAK_N];
            if (re_extract_audio_peaks(w->path, meta.duration_sec, pk, &w->stop)) {
                AcquireSRWLockExclusive(&w->mu);
                memcpy(w->peaks, pk, sizeof(pk)); w->peaks_ready = w->peaks_dirty = true;
                ReleaseSRWLockExclusive(&w->mu);
                re_post_sync(w->hwnd, &w->stop);
            }
            peaks_done = true;
        }
    }
    RE_REL(rd); re_mf_leave(co_un, mf_on); return 0;
}

static void re_stop_dec(ReState *st) {
    ReDecWorker *w = st->dec; if (!w) return;
    st->dec = NULL;
    atomic_store_explicit(&w->stop, true, memory_order_release);
    AcquireSRWLockExclusive(&w->mu); WakeAllConditionVariable(&w->cv); ReleaseSRWLockExclusive(&w->mu);
    if (w->th) { (void)WaitForSingleObject(w->th, INFINITE); CloseHandle(w->th); }
    re_frame_free(&w->prev);
    for (int i = 0; i < RE_MAX_THUMBS; i++) re_frame_free(&w->thumbs[i]);
    free(w->path); free(w);
}
static void re_start_dec(ReState *st, HWND hwnd, bool keep_trim) {
    re_stop_dec(st);
    if (!st->file_path || !st->file_path[0]) return;
    ReDecWorker *w = (ReDecWorker *)calloc(1, sizeof(*w));
    if (!w || !(w->path = re_wdup(st->file_path))) { free(w); return; }
    InitializeSRWLock(&w->mu); InitializeConditionVariable(&w->cv);
    w->hwnd = hwnd; w->bytes = st->meta.file_bytes; w->keep_trim = keep_trim;
    if (keep_trim && st->playhead > 0.0) { w->has_req = true; w->req_sec = st->playhead; w->req_precise = true; }
    w->th = CreateThread(NULL, 0, re_dec_thread, w, 0, NULL);
    if (!w->th) { free(w->path); free(w); re_set_err_w(st->err_msg, 256, L"Could not start decoder thread", S_OK); return; }
    st->dec = w;
}
static void re_req_frame(ReState *st, double sec, bool precise) {
    ReDecWorker *w = st->dec; if (!w) return;
    st->last_req_sec = sec;
    AcquireSRWLockExclusive(&w->mu);
    w->req_sec = sec; w->req_precise = precise; w->has_req = true;
    ReleaseSRWLockExclusive(&w->mu);
    WakeConditionVariable(&w->cv);
}

static void re_exp_prog_cb(float frac, void *ctx) {
    ReExpWorker *e = (ReExpWorker *)ctx; bool notify = false;
    if (atomic_load_explicit(&e->cancel, memory_order_acquire) || atomic_load_explicit(&e->stop, memory_order_acquire)) return;
    AcquireSRWLockExclusive(&e->mu);
    if (frac - e->progress >= 0.01f || frac >= 1.0f || frac <= 0.0f) { e->progress = frac; notify = true; }
    ReleaseSRWLockExclusive(&e->mu);
    if (notify) re_post_sync(e->hwnd, &e->cancel);
}
static DWORD WINAPI re_exp_thread(LPVOID param) {
    ReExpWorker *e = (ReExpWorker *)param; bool canc = false; wchar_t err[256] = L"";
    bool ok = re_export_mp4(e->src, e->dst, e->t0, e->t1, e->mute, 0u, &e->cancel, re_exp_prog_cb, e, &canc, err, 256);
    AcquireSRWLockExclusive(&e->mu);
    e->ok = ok; e->cancelled = canc; if (ok) e->progress = 1.0f;
    wcsncpy(e->err, err, 255); e->err[255] = 0; e->done = true;
    ReleaseSRWLockExclusive(&e->mu);
    // Still notify on user Cancel so the UI dismisses the progress card; skip only during teardown (e->stop).
    re_post_sync(e->hwnd, &e->stop); return 0;
}
static void re_stop_exp(ReState *st) {
    ReExpWorker *e = st->exp; if (!e) return;
    st->exp = NULL;
    atomic_store_explicit(&e->stop, true, memory_order_release);
    atomic_store_explicit(&e->cancel, true, memory_order_release);
    if (e->th) { (void)WaitForSingleObject(e->th, INFINITE); CloseHandle(e->th); }
    free(e->src); free(e->dst); free(e);
    st->exporting = false; st->exp_kind = RE_EXP_NONE; st->exp_prog = 0.0f;
}
static void re_clear_media(ReState *st) {
    re_stop_exp(st); re_stop_dec(st);
    re_frame_free(&st->preview);
    for (int i = 0; i < RE_MAX_THUMBS; i++) re_frame_free(&st->thumbs[i]);
    free(st->file_path); st->file_path = NULL;
    st->name[0] = st->err_msg[0] = st->note[0] = st->exp_name[0] = 0;
    memset(&st->meta, 0, sizeof(st->meta)); memset(st->peaks, 0, sizeof(st->peaks));
    st->loaded = st->load_failed = st->playing = st->looping = st->muted = st->has_peaks = false;
    st->copied = st->note_ok = st->exporting = st->was_playing = st->hov_tl = st->tracking = false;
    st->playhead = st->trim_in = st->trim_out = st->pan = st->hover_sec = st->last_tick = 0.0;
    st->last_req_sec = -1.0; st->rate = 1.0; st->zoom = 1.0;
    st->drag = RE_DRAG_NONE; st->hov_hit = st->press_hit = st->hit_n = st->thumb_n = 0;
}

// ---- Actions, playback, worker sync, and window lifecycle ----
static void re_inv(void) { if (g_re_hwnd) InvalidateRect(g_re_hwnd, NULL, FALSE); }
static void re_flash(const wchar_t *msg, bool ok, bool copied) {
    wcsncpy(g_re.note, msg ? msg : L"", 127); g_re.note[127] = 0;
    g_re.note_ok = ok; g_re.copied = copied;
    if (g_re_hwnd) SetTimer(g_re_hwnd, RE_TMR_FLASH, 1600u, NULL);
    re_inv();
}
static void re_set_playing(bool on) {
    if (on && (!g_re.loaded || g_re.meta.duration_sec <= 0.0 || g_re.exporting)) on = false;
    g_re.playing = on;
    if (on) { g_re.last_tick = hg_now_sec(); if (g_re_hwnd) SetTimer(g_re_hwnd, RE_TMR_PLAY, 16u, NULL); }
    else { g_re.last_tick = 0.0; if (g_re_hwnd) KillTimer(g_re_hwnd, RE_TMR_PLAY); }
}
static void re_seek(double sec, bool precise) {
    if (g_re.meta.duration_sec <= 0.0) return;
    g_re.playhead = re_clampd(sec, g_re.trim_in, g_re.trim_out);
    re_req_frame(&g_re, g_re.playhead, precise);
}
static void re_set_zoom(double z) {
    g_re.zoom = re_clampd(z, 1.0, RE_MAX_ZOOM);
    double sp = re_vis_span(&g_re);
    g_re.pan = re_clampd(g_re.playhead - sp * 0.5, 0.0, fmax(0.0, g_re.meta.duration_sec - sp));
    re_inv();
}
static void re_load_file(const wchar_t *wpath, uint64_t bytes) {
    re_set_playing(false); re_clear_media(&g_re);
    g_re.file_path = re_wdup(wpath); g_re.meta.file_bytes = bytes;
    const wchar_t *b = re_basename_w(wpath);
    wcsncpy(g_re.name, b, 259); g_re.name[259] = 0;
    if (g_re_hwnd) {
        wchar_t ttl[300]; _snwprintf(ttl, 300, L"%ls - Blood Hex", g_re.name[0] ? g_re.name : L"Recording Editor");
        ttl[299] = 0; SetWindowTextW(g_re_hwnd, ttl);
    }
    re_start_dec(&g_re, g_re_hwnd, false);
    re_inv();
}
static void re_begin_export(int kind, const wchar_t *dst_w) {
    if (!g_re.ui_open || !g_re_hwnd || g_re.exporting || !g_re.file_path || !g_re.loaded || !dst_w || !dst_w[0]) return;
    re_set_playing(false); g_re.err_msg[0] = 0;
    bool in_place = re_same_file_w(g_re.file_path, dst_w);
    if (in_place) re_stop_dec(&g_re); // Release source reader lock before atomic replace.
    ReExpWorker *e = (ReExpWorker *)calloc(1, sizeof(*e));
    if (!e || !(e->src = re_wdup(g_re.file_path)) || !(e->dst = re_wdup(dst_w))) {
        if (e) { free(e->src); free(e->dst); free(e); }
        if (in_place) re_start_dec(&g_re, g_re_hwnd, true);
        re_set_err_w(g_re.err_msg, 256, L"Out of memory starting export", S_OK); re_inv(); return;
    }
    InitializeSRWLock(&e->mu); e->hwnd = g_re_hwnd; e->t0 = g_re.trim_in; e->t1 = g_re.trim_out;
    e->mute = g_re.muted; e->in_place = in_place; e->kind = kind;
    e->th = CreateThread(NULL, 0, re_exp_thread, e, 0, NULL);
    if (!e->th) {
        free(e->src); free(e->dst); free(e);
        if (in_place) re_start_dec(&g_re, g_re_hwnd, true);
        re_set_err_w(g_re.err_msg, 256, L"Could not start export thread", S_OK); re_inv(); return;
    }
    g_re.exp = e; g_re.exporting = true; g_re.exp_kind = kind; g_re.exp_prog = 0.0f;
    wcsncpy(g_re.exp_name, re_basename_w(dst_w), 259); g_re.exp_name[259] = 0;
    re_inv();
}
static void re_sync_workers(void) {
    bool dirty = false; ReDecWorker *w = g_re.dec;
    if (w) {
        AcquireSRWLockExclusive(&w->mu);
        if (w->meta_dirty) {
            w->meta_dirty = false; dirty = true;
            if (w->failed) { g_re.load_failed = true; wcsncpy(g_re.err_msg, w->err, 255); g_re.err_msg[255] = 0; }
            else {
                g_re.meta = w->meta; g_re.loaded = true; g_re.load_failed = false;
                if (!w->keep_trim) { g_re.trim_in = 0.0; g_re.trim_out = w->meta.duration_sec; g_re.playhead = 0.0; }
            }
        }
        if (w->prev_dirty) { re_frame_free(&g_re.preview); g_re.preview = w->prev; memset(&w->prev, 0, sizeof(w->prev)); w->prev_dirty = false; dirty = true; }
        for (int i = 0; i < RE_MAX_THUMBS; i++) if (w->thumb_dirty[i]) {
            if (!g_re.thumbs[i].px) g_re.thumb_n++;
            re_frame_free(&g_re.thumbs[i]); g_re.thumbs[i] = w->thumbs[i]; memset(&w->thumbs[i], 0, sizeof(ReFrame));
            w->thumb_dirty[i] = false; dirty = true;
        }
        if (w->peaks_dirty) { memcpy(g_re.peaks, w->peaks, sizeof(g_re.peaks)); g_re.has_peaks = true; w->peaks_dirty = false; dirty = true; }
        ReleaseSRWLockExclusive(&w->mu);
    }
    ReExpWorker *e = g_re.exp;
    if (e) {
        AcquireSRWLockExclusive(&e->mu);
        if (e->progress != g_re.exp_prog) { g_re.exp_prog = e->progress; dirty = true; }
        bool done = e->done, ok = e->ok, canc = e->cancelled, inp = e->in_place; int kind = e->kind;
        wchar_t err[256]; wcsncpy(err, e->err, 255); err[255] = 0;
        wchar_t *dst = done ? re_wdup(e->dst) : NULL;
        ReleaseSRWLockExclusive(&e->mu);
        if (done) {
            re_stop_exp(&g_re); dirty = true;
            if (ok) {
                if (inp && dst) {
                    WIN32_FILE_ATTRIBUTE_DATA fad = { 0 };
                    uint64_t nb = GetFileAttributesExW(dst, GetFileExInfoStandard, &fad)
                                ? (((uint64_t)fad.nFileSizeHigh << 32) | fad.nFileSizeLow) : g_re.meta.file_bytes;
                    re_load_file(dst, nb);
                } else if (inp) re_start_dec(&g_re, g_re_hwnd, false);
                if (kind == RE_EXP_COPY && dst) {
                    char *u = hx_wide_to_utf8(dst);
                    bool cp = u && hex_mac_win_pb_write_file((const uint8_t *)u, (uint64_t)strlen(u)) != 0u;
                    free(u);
                    if (cp) re_flash(L"Copied trimmed clip", true, true);
                    else re_set_err_w(g_re.err_msg, 256, L"Could not copy exported file to clipboard", S_OK);
                } else if (inp && dst) re_flash(L"Saved", true, false);
                else re_flash(L"Exported MP4", true, false);
            } else {
                if (inp) re_start_dec(&g_re, g_re_hwnd, true);
                if (canc) re_flash(L"Export cancelled", false, false);
                else { wcsncpy(g_re.err_msg, err[0] ? err : L"Export failed", 255); g_re.err_msg[255] = 0; }
            }
            free(dst);
        }
    }
    if (dirty) re_inv();
}
static void re_destroy_ui(void) {
    g_re.ui_open = false; bool wake = false;
    AcquireSRWLockExclusive(&g_re_lock);
    HWND h = g_re_hwnd; g_re_hwnd = NULL; g_re_tid = 0;
    if (g_re_pend_path) {
        if (g_re_pend_gen == g_re_gen && g_re_open) { g_re_open = 0; g_re_gen++; wake = true; }
        free(g_re_pend_path); g_re_pend_path = NULL;
    }
    ReleaseSRWLockExclusive(&g_re_lock);
    // Join workers before DestroyWindow so neither can PostMessageW to a destroyed/recycled HWND.
    re_stop_exp(&g_re); re_stop_dec(&g_re);
    if (h) { KillTimer(h, RE_TMR_PLAY); KillTimer(h, RE_TMR_FLASH); DestroyWindow(h); }
    re_clear_media(&g_re); hg_surf_free(&g_re_surf); hg_gfx_free(&g_re_gfx);
    if (wake) hex_mac_wake_ui();
}
static void re_close_and_notify(void) {
    uint64_t agen = g_re.active_gen; re_destroy_ui();
    bool wake = false; AcquireSRWLockExclusive(&g_re_lock);
    if (g_re_open && agen == g_re_gen) { g_re_open = 0; g_re_gen++; wake = true; }
    ReleaseSRWLockExclusive(&g_re_lock);
    if (wake) hex_mac_wake_ui();
}
static void re_do_save_as(void) {
    if (!g_re.ui_open || !g_re_hwnd || g_re.in_dialog || !g_re.file_path || !g_re.loaded || g_re.exporting) return;
    HWND h = g_re_hwnd; uint64_t gen = g_re.active_gen;
    wchar_t stem[240]; wcsncpy(stem, g_re.name[0] ? g_re.name : L"recording.mp4", 239); stem[239] = 0;
    wchar_t *dot = wcsrchr(stem, L'.'); if (dot && dot > stem) *dot = 0;
    wchar_t defw[260]; _snwprintf(defw, 260, re_is_modified(&g_re) ? L"%ls-trimmed.mp4" : L"%ls.mp4", stem); defw[259] = 0;
    char *defu = hx_wide_to_utf8(defw); uint8_t out[RE_PATH_MAX];
    size_t dl = defu ? strlen(defu) : 0u;
    const char *def = (defu && dl > 0u && dl <= 512u) ? defu : "recording.mp4";
    const char *ttl = "Export recording", *ext = "mp4";
    g_re.in_dialog = true; (void)EnableWindow(h, FALSE);
    uint64_t n = hex_mac_win_file_dialog(2u, (const uint8_t *)ttl, strlen(ttl),
                                         (const uint8_t *)def, strlen(def), (const uint8_t *)ext, 3u, out, sizeof(out));
    g_re.in_dialog = false;
    if (g_re_hwnd == h && IsWindow(h)) (void)EnableWindow(h, TRUE);
    free(defu);
    if (!n || n >= sizeof(out)) return;
    if (!g_re.ui_open || g_re_hwnd != h || g_re.active_gen != gen || g_re.exporting) return;
    wchar_t *dw = hx_utf8_to_wide(out, n);
    if (dw && dw[0]) re_begin_export(RE_EXP_SAVE_AS, dw);
    free(dw);
}
static void re_do_copy(void) {
    if (!g_re.file_path || g_re.exporting) return;
    if (!re_is_modified(&g_re)) {
        char *u = hx_wide_to_utf8(g_re.file_path);
        bool ok = u && hex_mac_win_pb_write_file((const uint8_t *)u, (uint64_t)strlen(u)) != 0u;
        free(u);
        if (ok) re_flash(L"Copied", true, true);
        else { re_set_err_w(g_re.err_msg, 256, L"Could not copy file to clipboard", S_OK); re_inv(); }
        return;
    }
    wchar_t td[MAX_PATH], dst[MAX_PATH + 80]; DWORD tl = GetTempPathW(MAX_PATH, td);
    if (!tl || tl >= MAX_PATH) return;
    _snwprintf(dst, MAX_PATH + 80, L"%lsblood-hex-clip-%lu.mp4", td, (unsigned long)GetCurrentProcessId());
    dst[MAX_PATH + 79] = 0;
    re_begin_export(RE_EXP_COPY, dst);
}
static void re_action(int id) {
    static const double kR[4] = { 0.5, 1.0, 1.5, 2.0 };
    double step = 1.0 / fmax(1.0, g_re.meta.fps);
    switch (id) {
    case RE_HIT_DONE:      re_close_and_notify(); return;
    case RE_HIT_CANCEL:    if (g_re.exp) atomic_store_explicit(&g_re.exp->cancel, true, memory_order_release); return;
    case RE_HIT_ERR_CLOSE: g_re.err_msg[0] = 0; re_inv(); return;
    case RE_HIT_RESET:     g_re.trim_in = 0.0; g_re.trim_out = g_re.meta.duration_sec; g_re.muted = false; re_inv(); return;
    case RE_HIT_MUTE:      if (g_re.meta.has_audio) { g_re.muted = !g_re.muted; re_inv(); } return;
    case RE_HIT_LOOP:      g_re.looping = !g_re.looping; re_inv(); return;
    case RE_HIT_PREV:      re_set_playing(false); re_seek(g_re.playhead - step, true); re_inv(); return;
    case RE_HIT_NEXT:      re_set_playing(false); re_seek(g_re.playhead + step, true); re_inv(); return;
    case RE_HIT_ZIN:       re_set_zoom(g_re.zoom + 1.0); return;
    case RE_HIT_ZOUT:      re_set_zoom(g_re.zoom - 1.0); return;
    case RE_HIT_SAVE:      if (re_is_modified(&g_re) && g_re.file_path) re_begin_export(RE_EXP_SAVE, g_re.file_path); return;
    case RE_HIT_SAVE_AS:   re_do_save_as(); return;
    case RE_HIT_COPY:      re_do_copy(); return;
    case RE_HIT_REVEAL:
        if (g_re.file_path) { char *u = hx_wide_to_utf8(g_re.file_path); if (u) { (void)hex_mac_win_reveal_path((const uint8_t *)u, (uint64_t)strlen(u)); free(u); } }
        return;
    case RE_HIT_PLAY: case RE_HIT_PREVIEW:
        if (g_re.playing) re_set_playing(false);
        else { if (g_re.playhead >= g_re.trim_out - 0.01) re_seek(g_re.trim_in, true); re_set_playing(true); }
        re_inv(); return;
    case RE_HIT_SPEED: {
        int ix = 1; for (int i = 0; i < 4; i++) if (fabs(g_re.rate - kR[i]) < 0.05) { ix = i; break; }
        g_re.rate = kR[(ix + 1) % 4]; re_inv(); return;
    }
    default: return;
    }
}
static int re_hit_at(const ReState *st, float x, float y, bool *out_en) {
    for (int i = st->hit_n - 1; i >= 0; i--) if (hg_pt_in(st->hits[i].r, x, y)) {
        if (out_en) *out_en = st->hits[i].en;
        return st->hits[i].id;
    }
    if (out_en) *out_en = false;
    return RE_HIT_NONE;
}
static bool re_near_handle(const ReState *st, float x, float y) {
    if (st->meta.duration_sec <= 0.0 || y < st->ly.tracks.t - 4.0f || y > st->ly.tracks.b + 4.0f) return false;
    return fminf(fabsf(x - re_t2x(&st->ly, st, st->trim_in)), fabsf(x - re_t2x(&st->ly, st, st->trim_out))) <= RE_HND_REACH;
}
static void re_handle_key(UINT vk, bool ctrl, bool shift) {
    if (!g_re.ui_open) return;
    if (vk == VK_ESCAPE) { re_action(g_re.exporting ? RE_HIT_CANCEL : RE_HIT_DONE); return; }
    if (ctrl) {
        if (vk == 'W') re_action(RE_HIT_DONE);
        else if (vk == 'C' && !shift) re_action(RE_HIT_COPY);
        else if (vk == 'S') re_action((shift || !re_is_modified(&g_re)) ? RE_HIT_SAVE_AS : RE_HIT_SAVE);
        else if (vk == 'E') re_action(RE_HIT_SAVE_AS);
        return;
    }
    if (g_re.exporting || !g_re.loaded) return;
    double step = shift ? 1.0 : (1.0 / fmax(1.0, g_re.meta.fps));
    if (vk == VK_SPACE) re_action(RE_HIT_PLAY);
    else if (vk == VK_LEFT || vk == VK_OEM_COMMA) { re_set_playing(false); re_seek(g_re.playhead - step, true); re_inv(); }
    else if (vk == VK_RIGHT || vk == VK_OEM_PERIOD) { re_set_playing(false); re_seek(g_re.playhead + step, true); re_inv(); }
    else if (vk == 'I') { g_re.trim_in = re_clamp_trim_start(g_re.playhead, g_re.trim_out, g_re.meta.duration_sec); re_inv(); }
    else if (vk == 'O') { g_re.trim_out = re_clamp_trim_end(g_re.playhead, g_re.trim_in, g_re.meta.duration_sec); re_inv(); }
    else if (vk == 'L') re_action(RE_HIT_LOOP);
    else if (vk == 'M') re_action(RE_HIT_MUTE);
    else if (vk == 'R') re_action(RE_HIT_RESET);
}
static void re_apply_dwm(HWND hwnd, bool dark) {
    BOOL dm = dark ? TRUE : FALSE; int wcp = 2; // DWMWCP_ROUND
    COLORREF bc = dark ? RGB(0x36, 0x36, 0x3C) : RGB(0xC6, 0xC9, 0xD2);
    COLORREF cc = dark ? RGB(0x18, 0x18, 0x1B) : RGB(0xF3, 0xF3, 0xF6);
    COLORREF tc = dark ? RGB(0xF5, 0xF5, 0xF7) : RGB(0x14, 0x15, 0x1A);
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_DARK, &dm, sizeof(dm));
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_CORNER, &wcp, sizeof(wcp));
    (void)DwmSetWindowAttribute(hwnd, HG_DWMWA_BORDER, &bc, sizeof(bc));
    (void)DwmSetWindowAttribute(hwnd, 35, &cc, sizeof(cc)); // DWMWA_CAPTION_COLOR
    (void)DwmSetWindowAttribute(hwnd, 36, &tc, sizeof(tc)); // DWMWA_TEXT_COLOR
}
static void re_drop(uint64_t gen) {
    bool w = false; AcquireSRWLockExclusive(&g_re_lock);
    if (g_re_gen == gen && g_re_open) { g_re_open = 0; w = true; }
    ReleaseSRWLockExclusive(&g_re_lock); if (w) hex_mac_wake_ui();
}
static uint64_t re_open_on_ui(wchar_t *wpath, uint64_t bytes, uint64_t seq, uint64_t gen);

static LRESULT CALLBACK re_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    float sc = g_re.dpi > 0.0f ? (96.0f / g_re.dpi) : 1.0f;
    switch (msg) {
    case WM_ERASEBKGND: return 1;
    case WM_SIZE: if (wp != SIZE_MINIMIZED) re_inv(); return 0;
    case WM_GETMINMAXINFO: {
        MINMAXINFO *mm = (MINMAXINFO *)lp; UINT d = (UINT)lroundf(g_re.dpi >= 48 ? g_re.dpi : hg_win_dpi(hwnd));
        RECT rc = { 0, 0, (LONG)lroundf(RE_MIN_W * d / 96.0f), (LONG)lroundf(RE_MIN_H * d / 96.0f) };
        (void)AdjustWindowRectExForDpi(&rc, WS_OVERLAPPEDWINDOW, FALSE, 0, d);
        mm->ptMinTrackSize.x = rc.right - rc.left; mm->ptMinTrackSize.y = rc.bottom - rc.top; return 0;
    }
    case WM_PAINT: {
        PAINTSTRUCT ps; HDC dc = BeginPaint(hwnd, &ps); RECT cr; GetClientRect(hwnd, &cr);
        int pw = cr.right - cr.left, ph = cr.bottom - cr.top;
        if (pw > 0 && ph > 0 && hg_surf_ensure(&g_re_surf, pw, ph) && hg_gfx_begin(&g_re_gfx, &g_re_surf, g_re.dpi)) {
            re_draw(&g_re, &g_re_gfx, (float)pw * sc, (float)ph * sc, g_re.dpi, false);
            if (hg_gfx_end(&g_re_gfx)) hg_surf_blit(dc, &g_re_surf);
        }
        EndPaint(hwnd, &ps); return 0;
    }
    case WM_TIMER:
        if (wp == RE_TMR_PLAY && g_re.playing) {
            double now = hg_now_sec(), dt = g_re.last_tick > 0.0 ? re_clampd(now - g_re.last_tick, 0.0, 0.1) : 0.016;
            g_re.last_tick = now; double nt = g_re.playhead + dt * g_re.rate;
            if (nt >= g_re.trim_out) {
                if (g_re.looping) { g_re.playhead = g_re.trim_in; re_req_frame(&g_re, g_re.playhead, true); }
                else { g_re.playhead = g_re.trim_out; re_set_playing(false); re_req_frame(&g_re, g_re.playhead, true); }
            } else {
                g_re.playhead = nt;
                if (fabs(nt - g_re.last_req_sec) >= 0.5 / fmax(1.0, g_re.meta.fps)) re_req_frame(&g_re, nt, false);
            }
            re_inv();
        } else if (wp == RE_TMR_FLASH) { KillTimer(hwnd, RE_TMR_FLASH); g_re.note[0] = 0; g_re.copied = false; re_inv(); }
        return 0;
    case WM_MOUSEMOVE: {
        if (!g_re.tracking) { TRACKMOUSEEVENT t = { sizeof(t), TME_LEAVE, hwnd, 0 }; TrackMouseEvent(&t); g_re.tracking = true; }
        float x = GET_X_LPARAM(lp) * sc, y = GET_Y_LPARAM(lp) * sc; g_re.last_mx = x; g_re.last_my = y;
        if (g_re.drag == RE_DRAG_HEAD) { re_seek(re_x2t(&g_re.ly, &g_re, x), false); re_inv(); return 0; }
        if (g_re.drag == RE_DRAG_IN) {
            g_re.trim_in = re_clamp_trim_start(re_x2t(&g_re.ly, &g_re, x + g_re.drag_off_x), g_re.trim_out, g_re.meta.duration_sec);
            if (g_re.playhead < g_re.trim_in) re_seek(g_re.trim_in, false);
            re_inv(); return 0;
        }
        if (g_re.drag == RE_DRAG_OUT) {
            g_re.trim_out = re_clamp_trim_end(re_x2t(&g_re.ly, &g_re, x + g_re.drag_off_x), g_re.trim_in, g_re.meta.duration_sec);
            if (g_re.playhead > g_re.trim_out) re_seek(g_re.trim_out, false);
            re_inv(); return 0;
        }
        if (g_re.drag == RE_DRAG_ZOOM && hg_rw(g_re.ly.zslider) > 1.0f) {
            re_set_zoom(1.0 + re_clampd((x - g_re.ly.zslider.l) / hg_rw(g_re.ly.zslider), 0, 1) * (RE_MAX_ZOOM - 1.0)); return 0;
        }
        bool en = false; int hh = re_hit_at(&g_re, x, y, &en); if (!en) hh = RE_HIT_NONE;
        bool on_tl = (!g_re.exporting && g_re.meta.duration_sec > 0.0 && hg_pt_in(g_re.ly.timeline, x, y));
        double hs = on_tl ? re_clampd(re_x2t(&g_re.ly, &g_re, x), g_re.trim_in, g_re.trim_out) : g_re.hover_sec;
        if (hh != g_re.hov_hit || on_tl != g_re.hov_tl || (on_tl && fabs(hs - g_re.hover_sec) > 0.005)) {
            g_re.hov_hit = hh; g_re.hov_tl = on_tl; g_re.hover_sec = hs; re_inv();
        }
        return 0;
    }
    case WM_MOUSELEAVE: g_re.tracking = false; if (g_re.hov_hit || g_re.hov_tl) { g_re.hov_hit = 0; g_re.hov_tl = false; re_inv(); } return 0;
    case WM_LBUTTONDOWN: case WM_LBUTTONDBLCLK: {
        float x = GET_X_LPARAM(lp) * sc, y = GET_Y_LPARAM(lp) * sc; bool en = false; int hh = re_hit_at(&g_re, x, y, &en);
        if (!en || !hh) return 0;
        if (hh == RE_HIT_TIMELINE) {
            g_re.was_playing = g_re.playing; re_set_playing(false);
            float ax = re_t2x(&g_re.ly, &g_re, g_re.trim_in), bx = re_t2x(&g_re.ly, &g_re, g_re.trim_out);
            if (re_near_handle(&g_re, x, y)) {
                bool is_in = fabsf(x - ax) < fabsf(x - bx) || (fabsf(x - ax) == fabsf(x - bx) && x <= ax);
                g_re.drag = is_in ? RE_DRAG_IN : RE_DRAG_OUT; g_re.drag_off_x = (is_in ? ax : bx) - x;
            } else { g_re.drag = RE_DRAG_HEAD; re_seek(re_x2t(&g_re.ly, &g_re, x), false); }
            SetCapture(hwnd); re_inv(); return 0;
        }
        if (hh == RE_HIT_ZSLIDER && hg_rw(g_re.ly.zslider) > 1.0f) {
            g_re.drag = RE_DRAG_ZOOM; SetCapture(hwnd);
            re_set_zoom(1.0 + re_clampd((x - g_re.ly.zslider.l) / hg_rw(g_re.ly.zslider), 0, 1) * (RE_MAX_ZOOM - 1.0)); return 0;
        }
        g_re.press_hit = hh; SetCapture(hwnd); re_inv(); return 0;
    }
    case WM_LBUTTONUP: {
        int dr = g_re.drag, ph = g_re.press_hit; bool wp_prev = g_re.was_playing;
        g_re.drag = RE_DRAG_NONE; g_re.press_hit = 0; g_re.was_playing = false;
        if ((dr || ph) && GetCapture() == hwnd) ReleaseCapture();
        if (dr == RE_DRAG_HEAD || dr == RE_DRAG_IN || dr == RE_DRAG_OUT) {
            re_seek(g_re.playhead, true); if (wp_prev) re_set_playing(true); re_inv();
        } else if (ph) {
            bool en = false; int hh = re_hit_at(&g_re, GET_X_LPARAM(lp) * sc, GET_Y_LPARAM(lp) * sc, &en);
            if (en && hh == ph) re_action(ph); else re_inv();
        }
        return 0;
    }
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (g_re.press_hit || g_re.drag)) { g_re.press_hit = 0; g_re.drag = RE_DRAG_NONE; g_re.was_playing = false; re_inv(); }
        return 0;
    case WM_MOUSEWHEEL: {
        if (g_re.exporting || g_re.meta.duration_sec <= 0.0) return 0;
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) }; ScreenToClient(hwnd, &pt);
        if (!hg_pt_in(g_re.ly.timeline, pt.x * sc, pt.y * sc)) return 0;
        double d = (double)GET_WHEEL_DELTA_WPARAM(wp) / 120.0;
        if (GET_KEYSTATE_WPARAM(wp) & MK_CONTROL) re_set_zoom(g_re.zoom + d * 0.5);
        else if (g_re.zoom > 1.001) { double sp = re_vis_span(&g_re); g_re.pan = re_clampd(g_re.pan - d * sp * 0.12, 0, g_re.meta.duration_sec - sp); re_inv(); }
        return 0;
    }
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) {
            LPCWSTR c = IDC_ARROW;
            if (g_re.drag == RE_DRAG_IN || g_re.drag == RE_DRAG_OUT || (!g_re.exporting && re_near_handle(&g_re, g_re.last_mx, g_re.last_my))) c = IDC_SIZEWE;
            else if (g_re.hov_hit && g_re.hov_hit != RE_HIT_TIMELINE && g_re.hov_hit != RE_HIT_PREVIEW) c = IDC_HAND;
            SetCursor(LoadCursorW(NULL, c)); return TRUE;
        }
        break;
    case WM_KEYDOWN: re_handle_key((UINT)wp, (GetKeyState(VK_CONTROL) & 0x8000) != 0, (GetKeyState(VK_SHIFT) & 0x8000) != 0); return 0;
    case WM_DPICHANGED: {
        g_re.dpi = (float)(HIWORD(wp) >= 48 ? HIWORD(wp) : 96); const RECT *sr = (const RECT *)lp;
        if (sr) SetWindowPos(hwnd, NULL, sr->left, sr->top, sr->right - sr->left, sr->bottom - sr->top, SWP_NOZORDER | SWP_NOACTIVATE);
        re_inv(); return 0;
    }
    case WM_SETTINGCHANGE:
        if (lp && !wcscmp((const wchar_t *)lp, L"ImmersiveColorSet")) { g_re.dark = hx_win_apps_use_dark_theme(); re_apply_dwm(hwnd, g_re.dark); re_inv(); }
        return 0;
    case RE_WM_SYNC: re_sync_workers(); return 0;
    case RE_WM_OPEN: {
        AcquireSRWLockExclusive(&g_re_lock);
        wchar_t *p = g_re_pend_path; uint64_t b = g_re_pend_bytes, s = g_re_pend_seq, g = g_re_pend_gen; g_re_pend_path = NULL;
        ReleaseSRWLockExclusive(&g_re_lock);
        if (p) (void)re_open_on_ui(p, b, s, g);
        return 0;
    }
    case RE_WM_CLOSE: {
        AcquireSRWLockShared(&g_re_lock); bool c = ((uint64_t)wp >= g_re_seq && (uint64_t)lp == g_re_gen); ReleaseSRWLockShared(&g_re_lock);
        if (c) re_destroy_ui();
        return 0;
    }
    case WM_CLOSE: re_close_and_notify(); return 0;
    case WM_NCDESTROY: {
        bool owned = false;
        AcquireSRWLockExclusive(&g_re_lock);
        if (g_re_hwnd == hwnd) { g_re_hwnd = NULL; g_re_tid = 0; g_re_open = 0; g_re_gen++; free(g_re_pend_path); g_re_pend_path = NULL; owned = true; }
        ReleaseSRWLockExclusive(&g_re_lock);
        if (owned) { g_re.ui_open = false; re_clear_media(&g_re); hg_surf_free(&g_re_surf); hg_gfx_free(&g_re_gfx); hex_mac_wake_ui(); }
        break;
    }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

static uint64_t re_open_on_ui(wchar_t *wpath, uint64_t bytes, uint64_t seq, uint64_t gen) {
    AcquireSRWLockShared(&g_re_lock); bool ok = (seq == g_re_seq && seq > g_re_cseq && gen == g_re_gen); ReleaseSRWLockShared(&g_re_lock);
    if (!ok) { free(wpath); return 0; }
    hx_win_init_once(); HINSTANCE hi = GetModuleHandleW(NULL);
    if (!g_re_cls_reg) {
        HICON ic = (HICON)LoadImageW(hi, MAKEINTRESOURCEW(RE_IDI_APP), IMAGE_ICON, GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON), LR_SHARED);
        HICON ics = (HICON)LoadImageW(hi, MAKEINTRESOURCEW(RE_IDI_APP), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_SHARED);
        WNDCLASSEXW wc = { .cbSize = sizeof(wc), .style = CS_DBLCLKS, .lpfnWndProc = re_wnd_proc, .hInstance = hi,
                           .hIcon = ic, .hIconSm = ics, .lpszClassName = RE_CLASS };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_re_cls_reg = true;
    }
    POINT mp = { 0, 0 }; (void)GetCursorPos(&mp); RECT wa; hg_win_work_area(mp, &wa);
    g_re.dark = hx_win_apps_use_dark_theme(); bool created = false;
    if (!g_re_hwnd) {
        HWND h = CreateWindowExW(0, RE_CLASS, L"Recording Editor - Blood Hex", WS_OVERLAPPEDWINDOW,
                                 wa.left, wa.top, (int)RE_DEF_W, (int)RE_DEF_H, NULL, NULL, hi, NULL);
        if (!h) { free(wpath); re_drop(gen); return 0; }
        AcquireSRWLockExclusive(&g_re_lock);
        bool cur = (seq == g_re_seq && seq > g_re_cseq && gen == g_re_gen);
        if (cur) { g_re_hwnd = h; g_re_tid = GetCurrentThreadId(); }
        ReleaseSRWLockExclusive(&g_re_lock);
        if (!cur) { DestroyWindow(h); free(wpath); return 0; }
        created = true;
    }
    g_re.dpi = hg_win_dpi(g_re_hwnd); re_apply_dwm(g_re_hwnd, g_re.dark);
    if (created) {
        UINT d = (UINT)lroundf(g_re.dpi);
        RECT rc = { 0, 0, (LONG)lroundf(RE_DEF_W * d / 96.0f), (LONG)lroundf(RE_DEF_H * d / 96.0f) };
        (void)AdjustWindowRectExForDpi(&rc, WS_OVERLAPPEDWINDOW, FALSE, 0, d);
        int ww = rc.right - rc.left, wh = rc.bottom - rc.top, aw = wa.right - wa.left, ah = wa.bottom - wa.top;
        if (ww > aw) ww = aw; if (wh > ah) wh = ah;
        SetWindowPos(g_re_hwnd, NULL, wa.left + (aw - ww) / 2, wa.top + (ah - wh) / 2, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    g_re.active_gen = gen; g_re.ui_open = true;
    re_load_file(wpath, bytes); free(wpath);
#ifdef HEX_WIN_OVERLAY_TEST
    if (!g_re_test_headless)
#endif
    { ShowWindow(g_re_hwnd, IsIconic(g_re_hwnd) ? SW_RESTORE : SW_SHOWNORMAL); (void)SetForegroundWindow(g_re_hwnd); re_inv(); }
    return 1;
}

// ---- Exported C ABI (exact 3 symbols) ----
uint64_t hex_mac_rec_editor_open(const uint8_t *path, uint64_t path_len) {
    uint64_t bytes = 0; wchar_t *wpath = re_validate_video_path(path, path_len, &bytes);
    if (!wpath) return 0;
    AcquireSRWLockExclusive(&g_re_lock);
    g_re_open = 1; uint64_t s = ++g_re_seq, g = ++g_re_gen; HWND h = g_re_hwnd; DWORD tid = g_re_tid;
    if (h && tid && tid != GetCurrentThreadId()) {
        free(g_re_pend_path); g_re_pend_path = wpath; g_re_pend_bytes = bytes; g_re_pend_seq = s; g_re_pend_gen = g;
        ReleaseSRWLockExclusive(&g_re_lock);
        if (!PostMessageW(h, RE_WM_OPEN, 0, 0)) {
            AcquireSRWLockExclusive(&g_re_lock);
            if (g_re_pend_seq == s) { free(g_re_pend_path); g_re_pend_path = NULL; }
            ReleaseSRWLockExclusive(&g_re_lock);
            re_drop(g); return 0;
        }
        return 1;
    }
    ReleaseSRWLockExclusive(&g_re_lock);
    return re_open_on_ui(wpath, bytes, s, g);
}
uint64_t hex_mac_rec_editor_is_open(void) {
    AcquireSRWLockShared(&g_re_lock); uint64_t v = g_re_open; ReleaseSRWLockShared(&g_re_lock); return v;
}
void hex_mac_rec_editor_close(void) {
    AcquireSRWLockExclusive(&g_re_lock);
    g_re_open = 0; uint64_t s = ++g_re_seq, g = ++g_re_gen; g_re_cseq = s;
    free(g_re_pend_path); g_re_pend_path = NULL;
    HWND h = g_re_hwnd; DWORD tid = g_re_tid;
    ReleaseSRWLockExclusive(&g_re_lock);
    if (!h) return;
    if (tid && tid != GetCurrentThreadId()) { (void)PostMessageW(h, RE_WM_CLOSE, (WPARAM)s, (LPARAM)g); return; }
    re_destroy_ui();
}
