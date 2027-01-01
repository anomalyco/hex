// Standalone C11 test + offscreen PNG renderer for Windows 11 Annotate:
// annot_media_win.c (5 exports) and annot_overlay_win.c (7 exports).
// Strictly headless by default: never calls ShowWindow, never installs global hooks,
// never captures the real desktop. Pass --out <dir> to write offscreen PNGs.
#define HEX_WIN_OVERLAY_TEST 1
#include "../annot_media_win.c"
#include "../annot_overlay_win.c"

#include <codecapi.h>

#ifndef HEX_TEST_WITH_RUNTIME_WIN
static _Atomic int g_stub_wakes = 0;
static bool g_stub_dark = true;
static char g_stub_reparse[512];
void hx_win_init_once(void) {}
void hex_mac_wake_ui(void) { atomic_fetch_add(&g_stub_wakes, 1); }
bool hx_win_apps_use_dark_theme(void) { return g_stub_dark; }
wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) return (wchar_t *)calloc(1, sizeof(wchar_t));
    if (!src || len > (uint64_t)INT_MAX || memchr(src, 0, (size_t)len)) return NULL;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (n <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc(((size_t)n + 1u) * sizeof(wchar_t));
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, n) != n) { free(w); return NULL; }
    w[n] = L'\0';
    return w;
}
char *hx_wide_to_utf8(const wchar_t *src) {
    if (!src) return NULL;
    int n = WideCharToMultiByte(CP_UTF8, 0, src, -1, NULL, 0, NULL, NULL);
    if (n <= 0) return NULL;
    char *s = (char *)malloc((size_t)n);
    if (s) WideCharToMultiByte(CP_UTF8, 0, src, -1, s, n, NULL, NULL);
    return s;
}
uint64_t hex_mac_win_is_reparse(const uint8_t *path, uint64_t len) {
    if (g_stub_reparse[0] && path && len == strlen(g_stub_reparse) && !memcmp(path, g_stub_reparse, (size_t)len)) return 1u;
    wchar_t *w = hx_utf8_to_wide(path, len);
    if (!w) return 0u;
    DWORD a = GetFileAttributesW(w);
    free(w);
    return (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_REPARSE_POINT)) ? 1u : 0u;
}
uint64_t hex_mac_win_replace_file(const uint8_t *src, uint64_t sl, const uint8_t *dst, uint64_t dl, uint64_t aside) {
    (void)aside;
    wchar_t *ws = hx_utf8_to_wide(src, sl), *wd = hx_utf8_to_wide(dst, dl);
    bool ok = ws && wd && MoveFileExW(ws, wd, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH);
    free(ws); free(wd);
    return ok ? 1u : 0u;
}
#endif

static int g_checks = 0;
#define CHECK(expr) do { \
    g_checks++; \
    if (!(expr)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #expr); exit(1); } \
} while (0)

static bool save_png_u8(const char *path, const uint8_t *bgra, uint32_t w, uint32_t h, bool opaque) {
    IWICImagingFactory *fac = aw_make_factory();
    wchar_t *pw = aw_path_wide((const uint8_t *)path, strlen(path));
    AwImg im = { (uint8_t *)bgra, w, h };
    bool ok = fac && pw && aw_write_png(fac, &im, opaque, pw, (const uint8_t *)path, strlen(path), &hx_am_tmp_seq);
    free(pw); AW_REL(fac);
    return ok;
}
static bool has_png_sig(const char *path) {
    static const uint8_t kSig[8] = { 137, 80, 78, 71, 13, 10, 26, 10 };
    FILE *f = fopen(path, "rb"); if (!f) return false;
    uint8_t b[8] = { 0 }; size_t n = fread(b, 1, 8, f); fclose(f);
    return n == 8 && !memcmp(b, kSig, 8);
}
static AwImg load_png_u8(const char *path) {
    AwImg im = { 0 };
    IWICImagingFactory *fac = aw_make_factory();
    wchar_t *pw = aw_path_wide((const uint8_t *)path, strlen(path));
    if (fac && pw) (void)aw_load_image(fac, pw, (const uint8_t *)path, strlen(path), 0u, &im);
    free(pw); AW_REL(fac);
    return im;
}
static size_t count_dark(const AwImg *im, uint32_t x0, uint32_t y0, uint32_t x1, uint32_t y1) {
    size_t n = 0;
    for (uint32_t y = y0; y < y1 && y < im->h; y++)
        for (uint32_t x = x0; x < x1 && x < im->w; x++) {
            const uint8_t *p = im->px + ((size_t)y * im->w + x) * 4u;
            if (p[0] < 45 && p[1] < 45 && p[2] < 45) n++;
        }
    return n;
}
// ---- 1. Canvas math, smoothing, laser, serialization & TSV drain ----
static void test_canvas_math_and_tsv(void) {
    CHECK(AC_INK == 0xFF3B30u && AC_LASER == 0xFF2930u && HEX_ANNOT_LASER_TAIL_MS == 420u);
    CHECK(fabsf(ao_glow_alpha(0)) < 1e-6f && fabsf(ao_glow_alpha(200) - 0.45f) < 1e-5f);
    CHECK(ao_glow_alpha(725) > 0.15f && ao_glow_alpha(725) < 0.30f && fabsf(ao_glow_alpha(1100)) < 1e-6f);

    AoSample out[256]; HgPt one = { 12, 34 };
    CHECK(ao_smooth_ink_points(NULL, 0, out, 256) == 0);
    CHECK(ao_smooth_ink_points(&one, 1, out, 256) == 1 && fabsf(out[0].w - 0.85f) < 1e-5f);
    HgPt raw[6] = { { 0, 0 }, { 4, 2 }, { 9, 4 }, { 50, 12 }, { 90, 20 }, { 110, 25 } };
    size_t sn = ao_smooth_ink_points(raw, 6, out, 256);
    CHECK(sn > 6 && fabsf(out[0].x) < 1e-5f && fabsf(out[sn - 1].x - 110.0f) < 1e-4f);
    float mn = 9, mx = 0;
    for (size_t i = 0; i < sn; i++) { CHECK(out[i].w >= 0.649f && out[i].w <= 1.121f); mn = fminf(mn, out[i].w); mx = fmaxf(mx, out[i].w); }
    CHECK(mx > mn + 0.05f);

    AoTimedPt tp[4] = { { 0, 0, 100 }, { 100, 0, 300 }, { 200, 10, 450 }, { 300, 20, 620 } };
    AoSample win[8], lsm[128];
    size_t wn = ao_slice_laser_window(tp, 4, 620, 420, win, 8);
    CHECK(wn == 4 && fabsf(win[0].x - 50.0f) < 1e-2f && fabsf(win[0].w) < 1e-5f && win[3].w > 0.99f);
    size_t ln = ao_smooth_laser_points(win, wn, lsm, 128);
    CHECK(ln >= 4 && lsm[0].w < 1e-5f && lsm[ln - 1].w > 0.8f);
    CHECK(ao_thin_samples(lsm, ln) <= ln);
    CHECK(ao_slice_laser_window(tp, 4, 1100, 420, win, 8) == 0);
    // Regression: n >= 2 laser points all < 0.4 DIP apart must not read uninitialized filt[1].
    AoSample close_pts[3] = { { 10.0f, 20.0f, 0.5f }, { 10.1f, 20.1f, 0.7f }, { 10.2f, 20.1f, 1.0f } };
    CHECK(ao_smooth_laser_points(close_pts, 2, lsm, 128) == 1 && fabsf(lsm[0].x - 10.1f) < 1e-4f);
    CHECK(ao_smooth_laser_points(close_pts, 3, lsm, 128) == 1 && fabsf(lsm[0].w - 1.0f) < 1e-4f);
    long long nx = -1, ny = -1;
    ao_norm_point(hg_rc(0, 0, 100, 100), (HgPt){ 1e30f, -1e30f }, &nx, &ny);
    CHECK(nx == 10000 && ny == 0);
    ao_norm_point(hg_rc(0, 0, 100, 100), (HgPt){ NAN, INFINITY }, &nx, &ny);
    CHECK(nx == 0 && ny == 0);

    // Modifier rules & countdown hold
    AcPenState ps = ao_pen_state(AO_MOD_SHIFT, false, false, false, false, false);
    CHECK(ps.held && !ps.locked && !ps.laser);
    ps = ao_pen_state(AO_MOD_SHIFT | AO_MOD_ALT, false, false, false, false, false);
    CHECK(ps.held && ps.laser);
    ps = ao_pen_state(AO_MOD_SHIFT | AO_MOD_CTRL, false, false, false, false, false);
    CHECK(!ps.held && !ps.laser);
    ps = ao_pen_state(AO_MOD_SHIFT, false, false, true, false, false);
    CHECK(!ps.held);
    CHECK(!ao_holds(true, false, (HgPt){ 700, 900 }, (HgPt){ 701, 901 }));
    CHECK(ao_holds(true, false, (HgPt){ 700, 900 }, (HgPt){ 704, 900 }));
    CHECK(!ao_holds(false, true, (HgPt){ 700, 900 }, (HgPt){ 704, 900 }));

    // Negative-x target normalization, clamping, 1500-pt decimation, TSV format
    AoStroke *st = (AoStroke *)calloc(1, sizeof(*st));
    st->t0 = 100; st->t1 = 140; st->laser = false;
    CHECK(ao_stroke_push(st, (HgPt){ -200, 50 }, 100));
    CHECK(ao_stroke_push(st, (HgPt){ -50, 150 }, 125));
    CHECK(ao_stroke_push(st, (HgPt){ 500, 300 }, 140));
    char *tsv = ao_serialize_stroke(st, hg_rc(-100, 50, 200, 200), 200, 200);
    CHECK(tsv && !strcmp(tsv, "100\t140\t200\t200\t0\t#FF3B30\t4.5\t0,0,0,2500,5000,25,10000,10000,40\n"));
    free(tsv);
    st->laser = true;
    tsv = ao_serialize_stroke(st, hg_rc(-100, 50, 200, 200), 200, 200);
    CHECK(tsv && strstr(tsv, "\t5\t#FF2930\t4.5\t") != NULL);
    free(tsv);
    for (int i = 0; i < 1600; i++) CHECK(ao_stroke_push(st, (HgPt){ (float)i, 0 }, 140u + (uint64_t)i));
    CHECK(st->n <= AO_MAX_PTS);
    ao_stroke_free(st);
    char *ck = ao_serialize_click(250, hg_rc(0, 0, 1000, 500), 1000, 500, (HgPt){ 500, 250 });
    CHECK(ck && !strcmp(ck, "250\t250\t1000\t500\tclick\t#FF3B30\t0.0\t5000,5000,0\n"));
    free(ck);

    // Custom pen cursor creates cleanly with exact hotspot and destroys cleanly
    HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    HCURSOR cur = ao_make_pen_cursor(&g, 96.0f);
    CHECK(cur != NULL);
    ICONINFO ii = { 0 }; CHECK(GetIconInfo(cur, &ii) && !ii.fIcon && ii.xHotspot == 4 && ii.yHotspot == 29);
    if (ii.hbmColor) DeleteObject(ii.hbmColor);
    if (ii.hbmMask) DeleteObject(ii.hbmMask);
    DestroyCursor(cur);
    HCURSOR hi_cur = ao_make_pen_cursor(&g, 960.0f);
    CHECK(hi_cur != NULL && GetIconInfo(hi_cur, &ii) && ii.xHotspot == 14 && ii.yHotspot == 114);
    if (ii.hbmColor) DeleteObject(ii.hbmColor);
    if (ii.hbmMask) DeleteObject(ii.hbmMask);
    DestroyCursor(hi_cur);
    hg_gfx_free(&g);
}

// ---- 2. Send-to picker, capsule morphs, deadlines & undo hold ----
static void test_picker_and_capsule(void) {
    const wchar_t *tsv =
        L"#meta\tscope=github.com\tundo_ms=12000\talways=1\n"
        L"s1\tAlpha PR\tD:\\work\\blood-hex\t1\tSite rule\n"
        L"s2\tBeta Docs\tD:\\work\\docs\t0\t\n"
        L"s3\tGamma UI\t/repo/gamma\n";
    AcParsedSessions ps; ac_parse_sessions_tsv(tsv, &ps);
    CHECK(!wcscmp(ps.scope, L"github.com") && ps.undo_ms == 12000 && ps.always_state == 1 && ps.count == 3);
    CHECK(ps.rows[0].orig_index == 0 && ps.rows[0].suggested && !wcscmp(ps.rows[0].reason, L"Site rule"));
    CHECK(ps.rows[1].orig_index == 1 && !ps.rows[1].suggested && !wcscmp(ac_path_leaf(ps.rows[1].dir), L"docs"));
    CHECK(ps.rows[2].orig_index == 2 && !wcscmp(ac_path_leaf(ps.rows[2].dir), L"gamma"));

    AcPicker pk = { 0 }; ac_picker_take(&pk, &ps); ac_parsed_free(&ps);
    ac_picker_reset_open(&pk, 1.0);
    float h = ac_picker_layout(&pk, 360.0f);
    CHECK(pk.filt_n == 3 && pk.slot_n == 5 && pk.slots[0].kind == 0 && pk.slots[0].is_sug_hdr && !pk.slots[2].is_sug_hdr);
    CHECK(ac_picker_hit_local(&pk, 100, (pk.always_r.t + pk.always_r.b) * 0.5f, h) == AC_HIT_ALWAYS_TOGGLE);
    CHECK(ac_picker_hit_local(&pk, 100, (pk.always_r.t + pk.always_r.b) * 0.5f, h - 60.0f) != AC_HIT_ALWAYS_TOGGLE);

    bool cl = false, sd = false, rm = false;
    CHECK(ac_picker_handle_char(&pk, L'g', 1.1) && ac_picker_handle_char(&pk, L'a', 1.1) && ac_picker_handle_char(&pk, L'm', 1.1));
    CHECK(pk.filt_n == 1 && ac_picker_selected(&pk)->orig_index == 2);
    CHECK(ac_picker_handle_vk(&pk, VK_RETURN, false, true, 1.2, &cl, &sd, &rm) && sd && rm && !cl);
    pk.always_checked = true;
    CHECK(ac_picker_handle_vk(&pk, VK_RETURN, false, false, 1.2, &cl, &sd, &rm) && sd && rm);
    pk.always_checked = false;
    CHECK(ac_picker_handle_vk(&pk, VK_RETURN, false, false, 1.2, &cl, &sd, &rm) && sd && !rm);
    CHECK(ac_picker_handle_vk(&pk, VK_BACK, true, false, 1.3, &cl, &sd, &rm) && pk.filt_n == 3);
    CHECK(ac_picker_handle_vk(&pk, VK_DOWN, false, false, 1.3, &cl, &sd, &rm) && pk.selected == 1);
    CHECK(ac_picker_handle_vk(&pk, VK_UP, false, false, 1.3, &cl, &sd, &rm) && pk.selected == 0);
    CHECK(ac_picker_handle_vk(&pk, VK_ESCAPE, false, false, 1.3, &cl, &sd, &rm) && cl);
    pk.open.to = 1.0;
    CHECK(ac_picker_step(&pk, 1.0 / 120.0, false) && pk.open.x > 0.0 && pk.open.x < 1.0);
    int n = 0; while (ac_picker_step(&pk, 1.0 / 120.0, false) && ++n < 240) {}
    CHECK(n < 120 && pk.open.x == 1.0);
    wcscpy(pk.query, L"nope-xyz"); ac_picker_refilter(&pk);
    CHECK(ac_picker_layout(&pk, 360.0f) < h && pk.slot_n == 1 && pk.slots[0].kind == 2);
    ac_picker_free(&pk);

    // Deadlines & undo hold stretch cap
    CHECK(hx_ao_next_deadline(5000) == 0);
    ac_view_init(&hx_ao_state.cv, true); hx_ao_state.has_cap = true;
    hx_ao_state.cv.stage.alpha = hg_at(1.0); hx_ao_state.cv.mode = AC_SAVED;
    hx_ao_state.res_shown_at = hx_ao_state.hover_left_at = 5000;
    CHECK(hx_ao_next_deadline(6000) == 30000);
    hx_ao_state.copied_until = 7000; CHECK(hx_ao_next_deadline(6000) == 7000); hx_ao_state.copied_until = 0;
    hx_ao_state.held = true; CHECK(hx_ao_next_deadline(6000) == 0); hx_ao_state.held = false;
    hx_ao_state.cv.drop_open = true; hx_ao_state.cv.picker.caret_origin_sec = 6.0;
    CHECK(hx_ao_next_deadline(6100) == 6530 && hx_ao_next_deadline(66000) == 0);
    hx_ao_state.cv.drop_open = false; hx_ao_state.cv.mode = AC_SENT;
    hx_ao_state.cv.undo_window_ms = 12000; hx_ao_state.cv.undo_until_ms = 100000; hx_ao_state.undo_limit = 100000 + AO_UNDO_STRETCH_MS;
    hx_ao_hold_undo(true, 91000);
    CHECK(hx_ao_state.cv.undo_held && hx_ao_state.cv.undo_held_left_ms == 9000 && ac_undo_active(&hx_ao_state.cv, 110000));
    hx_ao_hold_undo(false, 97000);
    CHECK(!hx_ao_state.cv.undo_held && hx_ao_state.cv.undo_until_ms == 106000);
    hx_ao_hold_undo(true, 104000);
    CHECK(hx_ao_next_deadline(104000) == 123000);
    hx_ao_run_deadlines(123000);
    CHECK(!hx_ao_state.cv.undo_held && hx_ao_state.cv.undo_until_ms == 125000 && !ac_undo_active(&hx_ao_state.cv, 125000));
    ac_view_free(&hx_ao_state.cv); memset(&hx_ao_state, 0, sizeof(hx_ao_state)); hx_ao_state.cv.laid_mode = -1;
}

static void test_picker_500_and_pen_pixels(void) {
    // 520-row TSV (> 64 KiB) passes AO_MAX_SESSIONS_TSV untruncated, caps at AC_MAX_SESSIONS (500),
    // supports empty-title fallback (sid, then folder basename), multi-word search, and high-index sends.
    const size_t cap = 128u * 1024u;
    char *big = (char *)malloc(cap);
    CHECK(big != NULL);
    int nw = snprintf(big, cap, "#meta\tscope=example.com\n");
    CHECK(nw > 0);
    size_t pos = (size_t)nw;
    for (int i = 0; i < 520; i++) {
        char sid[32], title[96], dir[128];
        if (i == 498) sid[0] = '\0';
        else snprintf(sid, sizeof sid, "ses_syn_%03d", i);
        if (i == 250) snprintf(title, sizeof title, "Polish annotation capsule picker");
        else if (i == 498 || i == 499) title[0] = '\0';
        else snprintf(title, sizeof title, "Synthetic task number %03d with extra padding words for size cap", i);
        if (i == 250) snprintf(dir, sizeof dir, "D:\\workspace\\alpha-hex-repo");
        else if (i == 498) snprintf(dir, sizeof dir, "D:\\workspace\\fallback-leaf\\");
        else snprintf(dir, sizeof dir, "D:\\workspace\\projects\\synthetic-folder-%03d\\subdirectory-padding-extra", i);
        nw = snprintf(big + pos, cap - pos, "%s\t%s\t%s\t%d\t%s\n",
                      sid, title, dir, i == 0 ? 1 : 0, i == 0 ? "Site rule" : "");
        CHECK(nw > 0 && pos + (size_t)nw < cap);
        pos += (size_t)nw;
    }
    CHECK(pos > AO_MAX_STR);
    wchar_t *full_w = aw_text_wide((const uint8_t *)big, (uint64_t)pos, AO_MAX_SESSIONS_TSV);
    wchar_t *trunc_w = aw_text_wide((const uint8_t *)big, (uint64_t)pos, AO_MAX_STR);
    CHECK(full_w && trunc_w && wcslen(full_w) == pos && wcslen(trunc_w) < pos);
    free(trunc_w);

    AcParsedSessions bps;
    ac_parse_sessions_tsv(full_w, &bps);
    free(full_w);
    CHECK(bps.count == AC_MAX_SESSIONS && bps.count == 500);
    CHECK(bps.rows[250].orig_index == 250u);
    CHECK(bps.rows[498].orig_index == 498u && !wcscmp(bps.rows[498].title, L"fallback-leaf"));
    CHECK(bps.rows[499].orig_index == 499u && !wcscmp(bps.rows[499].title, L"ses_syn_499"));

    AcPicker bpk = { 0 };
    ac_picker_take(&bpk, &bps);
    CHECK(bps.rows == NULL && bps.count == 0 && bps.cap == 0);
    ac_parsed_free(&bps);
    ac_picker_reset_open(&bpk, 1.0);
    CHECK(bpk.filt_n == 500);
    ac_picker_move(&bpk, 20);
    CHECK(bpk.selected == 20 && bpk.scroll_top > 0);

    // Multi-word whitespace-split case-insensitive query across title/dir and reason/sid resets selection & scroll.
    wcscpy(bpk.query, L"  alpha-hex \t CAPSULE ");
    ac_picker_refilter(&bpk);
    CHECK(bpk.filt_n == 1 && bpk.selected == 0 && bpk.scroll_top == 0);
    CHECK(ac_picker_selected(&bpk) && ac_picker_selected(&bpk)->orig_index == 250u);
    wcscpy(bpk.query, L"SITE ses_syn_000");
    ac_picker_refilter(&bpk);
    CHECK(bpk.filt_n == 1 && ac_picker_selected(&bpk)->orig_index == 0u);

    // Typing after navigating resets selection & scroll; unchanged query clamps stale scroll_top.
    bpk.query[0] = L'\0';
    ac_picker_refilter(&bpk);
    bpk.selected = 499; bpk.scroll_top = 999;
    ac_picker_refilter(&bpk);
    CHECK(bpk.scroll_top == 500 - AC_MAX_VISIBLE_ROWS);
    bpk.selected = 0; bpk.scroll_top = -5;
    ac_picker_refilter(&bpk);
    CHECK(bpk.scroll_top == 0);
    ac_picker_move(&bpk, 15);
    CHECK(bpk.selected == 15 && bpk.scroll_top > 0);
    CHECK(ac_picker_handle_char(&bpk, L'4', 2.0));
    CHECK(bpk.selected == 0 && bpk.scroll_top == 0 && bpk.filt_n > 10);

    // Scrollbar thumb draws in the right margin only when filt_n > AC_MAX_VISIBLE_ROWS.
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    bpk.query[0] = L'\0'; ac_picker_refilter(&bpk);
    float ph = ac_picker_layout(&bpk, 360.0f);
    int sh = (int)ceilf(ph) + 4;
    CHECK(hg_surf_ensure(&sf, 360, sh) && hg_gfx_begin(&g, &sf, 96.0f));
    ac_draw_picker(&g, &bpk, 0.0f, 0.0f, 360.0f, ph, 0, 0, 1.0, true, 1.0f, 1.0f);
    CHECK(hg_gfx_end(&g)); GdiFlush();
    int sb_px = 0;
    for (int y = 40; y < sh - 40; y++) if (sf.bits[((size_t)y * 360u + 357u) * 4u + 3u] > 20u) sb_px++;
    CHECK(sb_px >= 12);
    wcscpy(bpk.query, L"alpha-hex capsule"); ac_picker_refilter(&bpk);
    ph = ac_picker_layout(&bpk, 360.0f);
    CHECK(hg_gfx_begin(&g, &sf, 96.0f));
    ac_draw_picker(&g, &bpk, 0.0f, 0.0f, 360.0f, ph, 0, 0, 1.0, true, 1.0f, 1.0f);
    CHECK(hg_gfx_end(&g)); GdiFlush();
    sb_px = 0;
    for (int y = 0; y < sh; y++) if (sf.bits[((size_t)y * 360u + 357u) * 4u + 3u] > 0u) sb_px++;
    CHECK(sb_px == 0);
    ac_picker_free(&bpk);

    // End-to-end set_result with > 64 KiB TSV, wheel boundary remainder reset, and widened send action IDs.
    CHECK(hex_mac_annot_capsule_set_result(AC_SAVED, (const uint8_t *)"Saved", 5, NULL, 0, NULL, 0,
                                           (const uint8_t *)big, (uint64_t)pos) == 1);
    free(big);
    CHECK(hx_ao_state.cv.picker.all_n == 500);
    hx_ao_capsule_hit(AC_HIT_CHEVRON, false);
    CHECK(hx_ao_state.cv.drop_open);
    hx_ao_state.cv.scroll_by = 0.5f;
    (void)SendMessageW(hx_ao_cap_hwnd, WM_MOUSEWHEEL, MAKEWPARAM(0, 120), 0);
    CHECK(hx_ao_state.cv.picker.scroll_top == 0 && hx_ao_state.cv.scroll_by == 0.0f);
    (void)SendMessageW(hx_ao_cap_hwnd, WM_MOUSEWHEEL, MAKEWPARAM(0, (WORD)(short)-240), 0);
    CHECK(hx_ao_state.cv.picker.scroll_top == 2);
    while (hex_mac_annot_overlay_poll_action() != 0u) {}
    hx_ao_send_session(250u, false);
    hx_ao_send_session(250u, true);
    hx_ao_send_session(499u, false);
    hx_ao_send_session(499u, true);
    hx_ao_send_session(ANNOT_ACT_SEND_SPAN, false);
    hx_ao_send_session(ANNOT_ACT_SEND_SPAN, true);
    CHECK(hex_mac_annot_overlay_poll_action() == 350u);
    CHECK(hex_mac_annot_overlay_poll_action() == 10250u);
    CHECK(hex_mac_annot_overlay_poll_action() == 599u);
    CHECK(hex_mac_annot_overlay_poll_action() == 10499u);
    CHECK(hex_mac_annot_overlay_poll_action() == 0u);
    CHECK(hex_mac_annot_capsule_set_result(0, NULL, 0, NULL, 0, NULL, 0, NULL, 0) == 1);
    CHECK(hx_ao_cap_hwnd == NULL && hx_ao_tid == 0);

    // Standalone countdown pill (kind=1) without an active recording is capture-excluded and dismisses cleanly.
    CHECK(hex_mac_annot_capsule_set_result(AC_PROCESSING, (const uint8_t *)"Capturing in 3s", 15, NULL, 0, NULL, 0, NULL, 0) == 1);
    DWORD aff = 0;
    CHECK(hx_ao_cvs_hwnd == NULL && hx_ao_cap_hwnd != NULL && !hx_ao_state.rec_active && hx_ao_state.cv.mode == AC_PROCESSING);
    CHECK(GetWindowDisplayAffinity(hx_ao_cap_hwnd, &aff) && aff == HG_WDA_EXCLUDE);
    CHECK(hx_ao_kb_hook == NULL && hx_ao_ms_hook == NULL && !wcscmp(hx_ao_state.cv.title, L"Capturing in 3s"));
    CHECK(hex_mac_annot_capsule_set_result(AC_PROCESSING, (const uint8_t *)"Capturing in 2s", 15, NULL, 0, NULL, 0, NULL, 0) == 1);
    CHECK(!wcscmp(hx_ao_state.cv.title, L"Capturing in 2s"));
    CHECK(hex_mac_annot_capsule_set_result(0, NULL, 0, NULL, 0, NULL, 0, NULL, 0) == 1);
    CHECK(hx_ao_cap_hwnd == NULL && hx_ao_tid == 0 && hx_ao_gfx.d2d == NULL);

    // Quiet pen button: neutral frosted well on Shift/held (darker under top lip), subtle clipped crimson on laser, zero outer spill.
    CHECK(hg_surf_ensure(&sf, 80, 80));
    HgRect pr = hg_rc(24.0f, 24.0f, 32.0f, 32.0f);
    uint8_t px_low[3][4], px_top[3][4], px_out[3][4];
    for (int st = 0; st < 3; st++) {
        AcPen pen = { 0 };
        if (st >= 1) { pen.on = hg_at(1.0); pen.depth = hg_at(1.0); }
        if (st == 2) pen.laser = hg_at(1.0);
        CHECK(hg_gfx_begin(&g, &sf, 96.0f));
        hg_fill_rect(&g, hg_rc(0.0f, 0.0f, 80.0f, 80.0f), hg_rgba(0x141414u, 1.0f));
        hx_ac_draw_pen_btn(&g, pr, &pen, 0.0f, 0.0f, true, 1.0f);
        CHECK(hg_gfx_end(&g)); GdiFlush();
        memcpy(px_low[st], sf.bits + (51u * 80u + 40u) * 4u, 4u);
        memcpy(px_top[st], sf.bits + (26u * 80u + 40u) * 4u, 4u);
        memcpy(px_out[st], sf.bits + (20u * 80u + 40u) * 4u, 4u);
    }
    // BGRA: [0]=B, [1]=G, [2]=R, [3]=A.
    CHECK(px_low[1][2] > px_low[0][2] + 20 && px_low[1][1] > px_low[0][1] + 20);
    CHECK(abs((int)px_low[1][2] - (int)px_low[1][1]) < 6 && abs((int)px_low[1][2] - (int)px_low[1][0]) < 6);
    CHECK(px_low[1][2] > px_top[1][2] + 4 && px_low[1][1] > px_top[1][1] + 4);
    CHECK(abs((int)px_out[1][2] - (int)px_out[0][2]) <= 1 && abs((int)px_out[1][1] - (int)px_out[0][1]) <= 1);
    CHECK(px_low[2][2] > px_low[2][1] + 15 && px_low[2][2] > px_low[1][2] + 15 && px_low[2][2] < 170);
    CHECK(abs((int)px_out[2][2] - (int)px_out[0][2]) <= 1 && abs((int)px_out[2][1] - (int)px_out[0][1]) <= 1);
    hg_surf_free(&sf); hg_gfx_free(&g);
}

// ---- 3. Overlay ABI, affinity, hooks, WM_CLOSE / DestroyWindow, cross-thread close ----
static DWORD WINAPI close_worker(LPVOID p) { (void)p; return (DWORD)hex_mac_annot_overlay_close(); }
static void test_overlay_lifecycle(void) {
    CHECK(hex_mac_annot_overlay_open(NAN, 0, 100, 100, 0) == 0);
    CHECK(hex_mac_annot_overlay_open(1e8, 0, 100, 100, 0) == 0);
    CHECK(hx_ao_close_seq == hx_ao_open_seq);
    CHECK(hex_mac_annot_overlay_update(100, 0.2f) == 0);
    CHECK(hex_mac_annot_capsule_set_result(0, NULL, 0, NULL, 0, NULL, 0, NULL, 0) == 1);
    CHECK(!hx_ao_build_capsule(999999u) && hx_ao_cap_hwnd == NULL);
    CHECK(hex_mac_annot_overlay_poll_action() == 0);
    CHECK(hex_mac_annot_overlay_drain_strokes_tsv(NULL, 64) == 0);
    CHECK(hex_mac_annot_capsule_set_result(99, NULL, 0, NULL, 0, NULL, 0, NULL, 0) == 0);

    // Flags 3: passthrough + hide_from_rec
    CHECK(hex_mac_annot_overlay_open(0, 0, 0, 0, 3u) == 1);
    CHECK(hx_ao_cvs_hwnd && hx_ao_cap_hwnd && !IsWindowVisible(hx_ao_cvs_hwnd) && !IsWindowVisible(hx_ao_cap_hwnd));
    CHECK(hx_ao_kb_hook == NULL && hx_ao_ms_hook == NULL);
    CHECK((GetWindowLongPtrW(hx_ao_cvs_hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT) != 0);
    DWORD aff_c = 0, aff_p = 0;
    CHECK(GetWindowDisplayAffinity(hx_ao_cvs_hwnd, &aff_c) && aff_c == HG_WDA_EXCLUDE);
    CHECK(GetWindowDisplayAffinity(hx_ao_cap_hwnd, &aff_p) && aff_p == HG_WDA_EXCLUDE);
    CHECK(hex_mac_annot_overlay_update(4200, 0.08f) == 1 && hx_ao_state.cv.elapsed_ms == 4200);

    // Toggle pen mode -> removes WS_EX_TRANSPARENT, emits action 3, draws stroke, drains TSV
    hx_ao_capsule_hit(AC_HIT_PEN, false);
    CHECK(hx_ao_state.pen_toggle && (GetWindowLongPtrW(hx_ao_cvs_hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT) == 0);
    CHECK(hex_mac_annot_overlay_poll_action() == ANNOT_ACT_PEN);
    // Synthetic hook skip check (Esc in pen mode would otherwise be swallowed)
    KBDLLHOOKSTRUCT ks = { .vkCode = VK_ESCAPE, .dwExtraInfo = (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG };
    (void)hx_ao_kb_proc(HC_ACTION, WM_KEYDOWN, (LPARAM)&ks);
    CHECK(hx_ao_swallowed[0] == 0);
    MSLLHOOKSTRUCT ms = { .pt = { 50, 50 }, .dwExtraInfo = (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG };
    (void)hx_ao_ms_proc(HC_ACTION, WM_LBUTTONDOWN, (LPARAM)&ms);

    // Draw a stroke and verify WM_CAPTURECHANGED ends it cleanly + whole-line drain
    HgPt p0 = { hx_ao_state.target_rc.l + 10, hx_ao_state.target_rc.t + 10 }, p1 = { p0.x + 40, p0.y + 20 };
    hx_ao_canvas_down(p0, false); hx_ao_canvas_drag(p1);
    CHECK(hx_ao_state.active != NULL);
    (void)SendMessageW(hx_ao_cvs_hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(hx_ao_state.active == NULL && hx_ao_state.stroke_n == 1);
    hx_ao_canvas_down(p0, true); hx_ao_canvas_up(p1);
    uint8_t buf[512] = { 0 };
    uint64_t dn = hex_mac_annot_overlay_drain_strokes_tsv(buf, sizeof(buf) - 1);
    CHECK(dn > 20 && strstr((char *)buf, "\t0\t#FF3B30\t4.5\t") && strstr((char *)buf, "\t5\t#FF2930\t4.5\t"));
    CHECK(hex_mac_annot_overlay_drain_strokes_tsv(buf, sizeof(buf)) == 0);
    // Tiny buffer drops an oversized leading line when total == 0 (matches macOS).
    hx_ao_canvas_down(p0, false); hx_ao_canvas_up(p1);
    CHECK(hex_mac_annot_overlay_drain_strokes_tsv(buf, 4) == 0);
    CHECK(hex_mac_annot_overlay_drain_strokes_tsv(buf, sizeof(buf)) == 0);

    // Canvas paints alpha>=1 inside target_rc when drawing (UpdateLayeredWindow hit-test) and 0 in passthrough.
    {
        HgSurface cs = { 0 };
        uint64_t saved_open = hx_ao_state.opened_at; hx_ao_state.opened_at = 0; // past start glow
        CHECK(hg_surf_ensure(&cs, 128, 128) && hg_gfx_begin(&hx_ao_gfx, &cs, 96.0f));
        hx_ao_draw_canvas_scene(&hx_ao_gfx, 128, 128, saved_open + 5000u);
        CHECK(hg_gfx_end(&hx_ao_gfx)); GdiFlush();
        CHECK(cs.bits[(100 * 128 + 100) * 4 + 3] >= 1 && cs.bits[(100 * 128 + 100) * 4 + 3] <= 2);
        hx_ao_state.pen_toggle = false;
        CHECK(hg_gfx_begin(&hx_ao_gfx, &cs, 96.0f));
        hx_ao_draw_canvas_scene(&hx_ao_gfx, 128, 128, saved_open + 5000u);
        CHECK(hg_gfx_end(&hx_ao_gfx)); GdiFlush();
        CHECK(cs.bits[(100 * 128 + 100) * 4 + 3] == 0);
        hx_ao_state.pen_toggle = true; hx_ao_state.opened_at = saved_open;
        hg_surf_free(&cs);
    }

    // Esc exits pen mode without cancelling recording; hold_draw arms pointer
    CHECK(hx_ao_handle_esc() && !hx_ao_state.pen_toggle && hex_mac_annot_overlay_poll_action() == ANNOT_ACT_PEN);
    CHECK(hex_mac_annot_overlay_set_hold_draw(1) == 1 && hx_ao_state.ptr_armed);
    CHECK(hex_mac_annot_overlay_set_hold_draw(0) == 1 && !hx_ao_state.ptr_armed);

    // Stop latches terminal action; close() purges rec actions (<10), keeps result capsule & >=10 actions
    hx_ao_capsule_hit(AC_HIT_STOP, false);
    hx_ao_push_result_action(ANNOT_ACT_COPY);
    CHECK(hex_mac_annot_overlay_close() == 1);
    CHECK(hx_ao_cvs_hwnd == NULL && hx_ao_cap_hwnd != NULL && hx_ao_state.cv.mode == AC_PROCESSING);
    CHECK(hex_mac_annot_overlay_poll_action() == ANNOT_ACT_COPY && hex_mac_annot_overlay_poll_action() == 0);

    // Saved result + send picker + send/send-always actions + dismiss via set_result(0)
    const char *sess = "#meta\tscope=github.com\ns1\tHex\tD:\\hex\t1\tActive\ns2\tDocs\tD:\\docs\t0\t\n";
    CHECK(hex_mac_annot_capsule_set_result(AC_SAVED, (const uint8_t *)"Fix rim", 7, NULL, 0, NULL, 0,
                                           (const uint8_t *)sess, strlen(sess)) == 1);
    hx_ao_capsule_hit(AC_HIT_CHEVRON, false); CHECK(hx_ao_state.cv.drop_open);
    hx_ao_capsule_hit(AC_HIT_ROW + 1, true);
    CHECK(!hx_ao_state.cv.drop_open && hex_mac_annot_overlay_poll_action() == ANNOT_ACT_SEND_ALWAYS + 1u);
    hx_ao_capsule_hit(AC_HIT_SEND, false);
    CHECK(hex_mac_annot_overlay_poll_action() == ANNOT_ACT_SEND + 0u);
    // Idle saved capsule settles to AC_FRAMES_NONE (0% CPU)
    double t = 10.0; int need = AC_FRAMES_SPRING;
    for (int i = 0; i < 300 && need != AC_FRAMES_NONE; i++) { t += 1.0 / 120.0; need = ac_view_step(&hx_ao_state.cv, t); }
    CHECK(need == AC_FRAMES_NONE);
    // WM_CAPTURECHANGED clears capsule press/drag
    hx_ao_state.cap_dragging = true; ac_view_set_press(&hx_ao_state.cv, AC_HIT_COPY);
    (void)SendMessageW(hx_ao_cap_hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(!hx_ao_state.cap_dragging && hx_ao_state.cv.pressed == AC_HIT_NONE);
    CHECK(hex_mac_annot_capsule_set_result(0, NULL, 0, NULL, 0, NULL, 0, NULL, 0) == 1);
    CHECK(hx_ao_cap_hwnd == NULL && hx_ao_tid == 0);

    // Flags 4: canvas_only, visible to screen recording (affinity == 0), Esc cancels & clears strokes
    CHECK(hex_mac_annot_overlay_open(0, 0, 0, 0, 4u) == 1);
    CHECK(hx_ao_cvs_hwnd && !hx_ao_cap_hwnd);
    CHECK(GetWindowDisplayAffinity(hx_ao_cvs_hwnd, &aff_c) && aff_c == 0u);
    CHECK((GetWindowLongPtrW(hx_ao_cvs_hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT) == 0);
    hx_ao_canvas_down(p0, false); hx_ao_canvas_up(p1);
    CHECK(hx_ao_handle_esc() && hex_mac_annot_overlay_poll_action() == ANNOT_ACT_CANCEL);
    CHECK(hex_mac_annot_overlay_drain_strokes_tsv(buf, sizeof(buf)) == 0);
    (void)SendMessageW(hx_ao_cvs_hwnd, WM_CLOSE, 0, 0);
    CHECK(hx_ao_cvs_hwnd == NULL && hx_ao_tid == 0 && hx_ao_gfx.d2d == NULL);

    // External DestroyWindow cleans up both windows without leaking
    CHECK(hex_mac_annot_overlay_open(0, 0, 0, 0, 3u) == 1);
    CHECK(DestroyWindow(hx_ao_cvs_hwnd) && hx_ao_cvs_hwnd == NULL && hx_ao_cap_hwnd != NULL);
    CHECK(DestroyWindow(hx_ao_cap_hwnd) && hx_ao_cap_hwnd == NULL && hx_ao_tid == 0 && hx_ao_gfx.d2d == NULL);

    // Cross-thread close posts AO_WM_CLOSE and tears down cleanly when pumped
    CHECK(hex_mac_annot_overlay_open(0, 0, 0, 0, 3u) == 1);
    HANDLE th = CreateThread(NULL, 0, close_worker, NULL, 0, NULL);
    CHECK(th != NULL); WaitForSingleObject(th, 5000); CloseHandle(th);
    MSG m; while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&m); DispatchMessageW(&m); }
    CHECK(hx_ao_cvs_hwnd == NULL && hx_ao_cap_hwnd == NULL && hx_ao_tid == 0);
}

// ---- 4. Synthetic H.264 MP4 + annot_media (render_frame, badges, sheet, batch) ----
static bool write_quad_mp4(const char *path, UINT32 w, UINT32 h, int frames) {
    wchar_t *pw = aw_path_wide((const uint8_t *)path, strlen(path));
    if (!pw) return false;
    if (FAILED(MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET))) { free(pw); return false; }
    DeleteFileW(pw);
    IMFSinkWriter *wr = NULL; IMFMediaType *ot = NULL, *it = NULL; DWORD idx = 0; bool ok = false;
    UINT64 fsz = ((UINT64)w << 32) | h, fps = (2ULL << 32) | 1ULL, par = (1ULL << 32) | 1ULL;
    if (FAILED(MFCreateSinkWriterFromURL(pw, NULL, NULL, &wr)) ||
        FAILED(MFCreateMediaType(&ot)) ||
        FAILED(IMFMediaType_SetGUID(ot, &MF_MT_MAJOR_TYPE, &MFMediaType_Video)) ||
        FAILED(IMFMediaType_SetGUID(ot, &MF_MT_SUBTYPE, &MFVideoFormat_H264)) ||
        FAILED(IMFMediaType_SetUINT32(ot, &MF_MT_AVG_BITRATE, 4000000u)) ||
        FAILED(IMFMediaType_SetUINT32(ot, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive)) ||
        FAILED(IMFMediaType_SetUINT64(ot, &MF_MT_FRAME_SIZE, fsz)) ||
        FAILED(IMFMediaType_SetUINT64(ot, &MF_MT_FRAME_RATE, fps)) ||
        FAILED(IMFMediaType_SetUINT64(ot, &MF_MT_PIXEL_ASPECT_RATIO, par)) ||
        FAILED(IMFSinkWriter_AddStream(wr, ot, &idx)) ||
        FAILED(MFCreateMediaType(&it)) ||
        FAILED(IMFMediaType_SetGUID(it, &MF_MT_MAJOR_TYPE, &MFMediaType_Video)) ||
        FAILED(IMFMediaType_SetGUID(it, &MF_MT_SUBTYPE, &MFVideoFormat_RGB32)) ||
        FAILED(IMFMediaType_SetUINT32(it, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive)) ||
        FAILED(IMFMediaType_SetUINT64(it, &MF_MT_FRAME_SIZE, fsz)) ||
        FAILED(IMFMediaType_SetUINT64(it, &MF_MT_FRAME_RATE, fps)) ||
        FAILED(IMFMediaType_SetUINT64(it, &MF_MT_PIXEL_ASPECT_RATIO, par)) ||
        FAILED(IMFMediaType_SetUINT32(it, &MF_MT_DEFAULT_STRIDE, w * 4u)) ||
        FAILED(IMFSinkWriter_SetInputMediaType(wr, idx, it, NULL)) ||
        FAILED(IMFSinkWriter_BeginWriting(wr))) goto done;
    DWORD bytes = w * h * 4u;
    for (int f = 0; f < frames; f++) {
        IMFMediaBuffer *mb = NULL; IMFSample *sp = NULL; BYTE *dst = NULL;
        if (FAILED(MFCreateMemoryBuffer(bytes, &mb)) || FAILED(IMFMediaBuffer_Lock(mb, &dst, NULL, NULL))) { AW_REL(mb); goto done; }
        // Top-left red, top-right green, bottom-left blue, bottom-right yellow (top-down BGRA).
        for (UINT32 y = 0; y < h; y++) {
            BYTE *row = dst + (size_t)y * w * 4u;
            for (UINT32 x = 0; x < w; x++) {
                bool rgt = x >= w / 2, bot = y >= h / 2;
                row[x * 4 + 2] = ((!rgt && !bot) || (rgt && bot)) ? 230 : 10;
                row[x * 4 + 1] = ((rgt && !bot) || (rgt && bot)) ? 230 : 10;
                row[x * 4 + 0] = (!rgt && bot) ? 230 : 10;
                row[x * 4 + 3] = 255;
            }
        }
        IMFMediaBuffer_Unlock(mb); IMFMediaBuffer_SetCurrentLength(mb, bytes);
        HRESULT hr = MFCreateSample(&sp);
        if (SUCCEEDED(hr)) hr = IMFSample_AddBuffer(sp, mb);
        if (SUCCEEDED(hr)) hr = IMFSample_SetSampleTime(sp, (LONGLONG)f * 5000000LL);
        if (SUCCEEDED(hr)) hr = IMFSample_SetSampleDuration(sp, 5000000LL);
        if (SUCCEEDED(hr)) hr = IMFSinkWriter_WriteSample(wr, idx, sp);
        AW_REL(sp); AW_REL(mb);
        if (FAILED(hr)) goto done;
    }
    ok = SUCCEEDED(IMFSinkWriter_Finalize(wr));
done:
    AW_REL(it); AW_REL(ot); AW_REL(wr); (void)MFShutdown(); free(pw);
    return ok;
}
static int64_t wait_batch(uint64_t tok, uint8_t *out, uint64_t cap) {
    for (int i = 0; i < 2000; i++) {
        int64_t rc = hex_mac_annot_batch_poll(tok, out, cap);
        if (rc != 0) return rc;
        Sleep(5);
    }
    return 0;
}
static void test_annot_media(const char *dir) {
    char bg[512], o1[512], o2[512], o5[512], sh[512], sym[512], mp4[512], f1[512], f2[512], f3[512], bsh[512], miss[512];
    snprintf(bg, sizeof bg, "%s\\green.png", dir); snprintf(o1, sizeof o1, "%s\\sub\\b1.png", dir);
    snprintf(o2, sizeof o2, "%s\\b2.png", dir);   snprintf(o5, sizeof o5, "%s\\b5.png", dir);
    snprintf(sh, sizeof sh, "%s\\sheet.png", dir); snprintf(sym, sizeof sym, "%s\\sym.png", dir);
    snprintf(mp4, sizeof mp4, "%s\\quad.mp4", dir); snprintf(f1, sizeof f1, "%s\\bf1.png", dir);
    snprintf(f2, sizeof f2, "%s\\bf2.png", dir); snprintf(f3, sizeof f3, "%s\\bf3.png", dir);
    snprintf(bsh, sizeof bsh, "%s\\bsheet.png", dir); snprintf(miss, sizeof miss, "%s\\nope.mp4", dir);

    const uint32_t W = 300, H = 200;
    uint8_t *gpx = (uint8_t *)malloc(W * H * 4u); CHECK(gpx != NULL);
    for (size_t i = 0; i < W * H; i++) { gpx[i*4] = 0; gpx[i*4+1] = 204; gpx[i*4+2] = 0; gpx[i*4+3] = 255; }
    CHECK(save_png_u8(bg, gpx, W, H, true)); free(gpx);

    // Null/bounds/NUL/dir/reparse rejection
    CHECK(hex_mac_annot_render_frame(NULL, 0, (const uint8_t *)o1, strlen(o1), 0, 0, 1, 1, NULL, 0, NULL, 0) == 0);
    CHECK(hex_mac_annot_render_frame((const uint8_t *)"a\0b", 3, (const uint8_t *)o1, strlen(o1), 0, 0, 1, 1, NULL, 0, NULL, 0) == 0);
    CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)dir, strlen(dir), 0, 0, 1, 1, NULL, 0, NULL, 0) == 0);
    CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)o1, strlen(o1), 0, 0, 1, 1, NULL, 5, NULL, 0) == 0);
    CHECK(hex_mac_annot_render_contact_sheet(0, 100, NULL, 0, NULL, 0, (const uint8_t *)sh, strlen(sh)) == 0);
    CHECK(hex_mac_annot_render_contact_sheet(4097, 100, NULL, 0, NULL, 0, (const uint8_t *)sh, strlen(sh)) == 0);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    snprintf(g_stub_reparse, sizeof g_stub_reparse, "%s", o2);
    CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)o2, strlen(o2), 0, 0, 1, 1, NULL, 0, NULL, 0) == 0);
    g_stub_reparse[0] = '\0';
#endif
    DeleteFileA(sym);
    bool have_sym = CreateSymbolicLinkA(sym, bg, SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE) != 0;
    if (have_sym) {
        CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)sym, strlen(sym), 0, 0, 1, 1, NULL, 0, NULL, 0) == 0);
        CHECK(hex_mac_annot_render_frame((const uint8_t *)sym, strlen(sym), (const uint8_t *)o2, strlen(o2), 0, 0, 1, 1, NULL, 0, NULL, 0) == 0);
        printf("  [ok] symlink reparse-point rejected\n");
    }

    // Non-occluding badge placement (exact parity with mac/tests/parity_host_tests.m) + mkdirs
    const char *b1 = "1\t0.4\t0.4\t0.6\t0.6\n";
    CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)o1, strlen(o1),
                                     NAN, 0, 1, 1, NULL, 0, (const uint8_t *)b1, strlen(b1)) == 1 && has_png_sig(o1));
    AwImg im1 = load_png_u8(o1);
    CHECK(im1.w == W && im1.h == H && im1.px[3] == 255 && count_dark(&im1, 120, 80, 180, 120) == 0);
    size_t one_dark = count_dark(&im1, 90, 50, 120, 80); CHECK(one_dark > 100); aw_img_free(&im1);

    const char *b2 = "1\t0.01\t0.01\t0.10\t0.10\n";
    CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)o2, strlen(o2),
                                     0, 0, 1, 1, NULL, 0, (const uint8_t *)b2, strlen(b2)) == 1);
    AwImg im2 = load_png_u8(o2);
    CHECK(count_dark(&im2, 0, 0, 30, 20) == 0 && count_dark(&im2, 30, 20, 62, 52) > 100); aw_img_free(&im2);

    const char *b5 = "1\t0.5\t0.5\t0.5\t0.5\n2\t0.5\t0.5\t0.5\t0.5\n3\t0.5\t0.5\t0.5\t0.5\n4\t0.5\t0.5\t0.5\t0.5\n5\t0.5\t0.5\t0.5\t0.5\n";
    CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)o5, strlen(o5),
                                     0, 0, 1, 1, NULL, 0, (const uint8_t *)b5, strlen(b5)) == 1);
    AwImg im5 = load_png_u8(o5);
    CHECK(count_dark(&im5, 0, 0, W, H) > one_dark * 4 && count_dark(&im5, 149, 99, 152, 102) == 0); aw_img_free(&im5);

    // Strokes: freehand, arrow, rect, ellipse, highlight, single dot, #RGB/#RRGGBBAA/named color
    const char *sts =
        "0\t10\t300\t200\tfreehand\t#F00\t6\t1000,2000,0,2500,2000,5,4000,2000,10\n"
        "0\t10\t300\t200\tarrow\tblue\t4\t1000,5000,0,4000,5000,10\n"
        "0\t10\t300\t200\trect\t#FFD60AFF\t4\t5500,1500,0,8500,4500,10\n"
        "0\t10\t300\t200\tcircle\tpurple\t4\t5500,5500,0,8500,8500,10\n"
        "0\t10\t300\t200\thighlight\tyellow\t16\t1000,8000,0,4000,8000,10\n"
        "0\t10\t300\t200\t0\twhite\t6\t5000,5000,0\n";
    CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)o2, strlen(o2),
                                     0, 0, 1, 1, (const uint8_t *)sts, strlen(sts), NULL, 0) == 1);
    AwImg ims = load_png_u8(o2);
    const uint8_t *rp = ims.px + (40 * W + 75) * 4u, *hp = ims.px + (160 * W + 75) * 4u;
    CHECK(rp[2] > 200 && rp[1] < 40 && rp[3] == 255); // red freehand
    CHECK(hp[2] > 50 && hp[2] < 140 && hp[1] > 180 && hp[3] == 255); // translucent yellow highlight over green
    aw_img_free(&ims);

    // Contact sheet
    char cells[1024];
    snprintf(cells, sizeof cells, "1\t8\t44\t140\t96\t%s\n2\t156\t44\t140\t96\t%s\n", o2, miss);
    CHECK(hex_mac_annot_render_contact_sheet(304, 148, (const uint8_t *)cells, strlen(cells),
                                             (const uint8_t *)"Sheet", 5, (const uint8_t *)sh, strlen(sh)) == 1 && has_png_sig(sh));
    AwImg imsh = load_png_u8(sh); CHECK(imsh.w == 304 && imsh.h == 148 && imsh.px[3] == 255); aw_img_free(&imsh);

    // Async batch export (matches mac/tests/annot_media_tests.h)
    CHECK(hex_mac_annot_batch_submit(NULL, 0, (const uint8_t *)"H\t1", 3, NULL, 0, NULL, 0) == 0);
    CHECK(hex_mac_annot_batch_submit((const uint8_t *)mp4, strlen(mp4), (const uint8_t *)"F\0x", 3, NULL, 0, NULL, 0) == 0);
    CHECK(hex_mac_annot_batch_submit((const uint8_t *)mp4, strlen(mp4), (const uint8_t *)"H\t640\t160\t90\t8\t40\n", 19, NULL, 0, NULL, 0) == 0);
    CHECK(hex_mac_annot_batch_poll(0, NULL, 0) == -1 && hex_mac_annot_batch_poll(999999, NULL, 0) == -1);
    CHECK(hex_mac_annot_batch_cancel(999999, 0) == 0);

    CHECK(write_quad_mp4(mp4, 1280, 720, 3));
    const char *bad_out = have_sym ? sym : dir;
    char spec[2048];
    snprintf(spec, sizeof spec,
        "H\t640\t160\t90\t8\t40\n"
        "F\t1\t0\t0.0\t0.0\t0.5\t0.5\t%s\n"
        "S\t0\t10\t1280\t720\tfreehand\t#FFFFFF\t4.0\t1000,1000,0,2000,1000,10\n"
        "B\tm1\t0.2\t0.2\t0.3\t0.3\n"
        "F\t2\t0\t0.0\t0.5\t0.5\t1.0\t%s\n"
        "F\t3\t500\t0.0\t0.0\t1.0\t1.0\t%s\n"
        "F\t4\t500\t0.0\t0.0\t1.0\t1.0\t%s\n", f1, f2, f3, bad_out);
    uint64_t tok = hex_mac_annot_batch_submit((const uint8_t *)mp4, strlen(mp4), (const uint8_t *)spec, strlen(spec),
                                              (const uint8_t *)bsh, strlen(bsh), (const uint8_t *)"Batch", 5);
    CHECK(tok != 0);
    uint8_t tiny[2] = { 0 }, out[16] = { 0 };
    CHECK(wait_batch(tok, tiny, sizeof tiny) == -2);
    CHECK(hex_mac_annot_batch_poll(tok, out, sizeof out) == 5);
    CHECK(out[0] == 1 && out[1] == 1 && out[2] == 1 && out[3] == 1 && out[4] == 0);
    CHECK(hex_mac_annot_batch_poll(tok, out, sizeof out) == -1);
    AwImg p1 = load_png_u8(f1), p2 = load_png_u8(f2), p3 = load_png_u8(f3), ps = load_png_u8(bsh);
    CHECK(p1.w == 640 && p1.h == 360 && p2.w == 640 && p2.h == 360 && p3.w == 640 && p3.h == 360);
    const uint8_t *c1 = p1.px + (280 * p1.w + 500) * 4u, *c2 = p2.px + (180 * p2.w + 320) * 4u;
    CHECK(c1[2] > 170 && c1[1] < 70 && c1[0] < 70); // top-left red
    CHECK(c2[0] > 170 && c2[1] < 70 && c2[2] < 70); // bottom-left blue
    CHECK(ps.w == 344 && ps.h == 244 && ps.px[3] == 255);
    aw_img_free(&p1); aw_img_free(&p2); aw_img_free(&p3); aw_img_free(&ps);

    // Missing video -> all-zero ok flags; cancel modes 0, 1, 2
    char mspec[600]; snprintf(mspec, sizeof mspec, "F\t1\t0\t0\t0\t1\t1\t%s\n", f1);
    uint64_t mt = hex_mac_annot_batch_submit((const uint8_t *)miss, strlen(miss), (const uint8_t *)mspec, strlen(mspec),
                                             (const uint8_t *)bsh, strlen(bsh), NULL, 0);
    CHECK(mt != 0 && wait_batch(mt, out, sizeof out) == 2 && out[0] == 0 && out[1] == 0);
    uint64_t c0 = hex_mac_annot_batch_submit((const uint8_t *)mp4, strlen(mp4), (const uint8_t *)spec, strlen(spec), NULL, 0, NULL, 0);
    CHECK(c0 && hex_mac_annot_batch_cancel(c0, 0) == 1 && wait_batch(c0, out, sizeof out) == -1);
    uint64_t c1t = hex_mac_annot_batch_submit((const uint8_t *)mp4, strlen(mp4), (const uint8_t *)spec, strlen(spec), NULL, 0, NULL, 0);
    CHECK(c1t && hex_mac_annot_batch_cancel(c1t, 1) == 1 && hex_mac_annot_batch_poll(c1t, out, sizeof out) == -1);
    uint64_t c2t = hex_mac_annot_batch_submit((const uint8_t *)mp4, strlen(mp4), (const uint8_t *)spec, strlen(spec), NULL, 0, NULL, 0);
    CHECK(c2t && hex_mac_annot_batch_cancel(c2t, 2) == 1 && wait_batch(c2t, out, sizeof out) == -1);
    if (have_sym) DeleteFileA(sym);
}

// ---- 5. 20-cycle GDI & USER handle leak test ----
static void test_handle_leaks(const char *dir) {
    char bg[512], out[512]; snprintf(bg, sizeof bg, "%s\\green.png", dir); snprintf(out, sizeof out, "%s\\leak.png", dir);
    uint8_t *gpx = (uint8_t *)malloc(64u * 64u * 4u); CHECK(gpx != NULL);
    for (size_t i = 0; i < 64u * 64u; i++) { gpx[i*4] = 0; gpx[i*4+1] = 204; gpx[i*4+2] = 0; gpx[i*4+3] = 255; }
    CHECK(save_png_u8(bg, gpx, 64u, 64u, true)); free(gpx);
    const char *st = "0\t10\t300\t200\tarrow\tred\t4\t1000,1000,0,8000,8000,10\n";
    HANDLE proc = GetCurrentProcess();
    DWORD g0 = 0, u0 = 0;
    for (int i = 0; i < 24; i++) {
        if (i == 4) { g0 = GetGuiResources(proc, GR_GDIOBJECTS); u0 = GetGuiResources(proc, GR_USEROBJECTS); }
        CHECK(hex_mac_annot_overlay_open(0, 0, 0, 0, 3u) == 1);
        CHECK(hg_surf_ensure(&hx_ao_cap_surf, 624, 104) && hg_gfx_begin(&hx_ao_gfx, &hx_ao_cap_surf, 96));
        hx_ac_view_draw(&hx_ao_state.cv, &hx_ao_gfx, 624, 104, 96, true); CHECK(hg_gfx_end(&hx_ao_gfx));
        hx_ao_state.pen_cur = ao_make_pen_cursor(&hx_ao_gfx, 96); CHECK(hx_ao_state.pen_cur != NULL);
        CHECK(hex_mac_annot_capsule_set_result(AC_SAVED, (const uint8_t *)"Saved", 5, NULL, 0,
                                               (const uint8_t *)bg, strlen(bg), NULL, 0) == 1);
        CHECK(hex_mac_annot_capsule_set_result(0, NULL, 0, NULL, 0, NULL, 0, NULL, 0) == 1);
        CHECK(hex_mac_annot_render_frame((const uint8_t *)bg, strlen(bg), (const uint8_t *)out, strlen(out),
                                         0, 0, 1, 1, (const uint8_t *)st, strlen(st), NULL, 0) == 1);
    }
    DWORD g1 = GetGuiResources(proc, GR_GDIOBJECTS), u1 = GetGuiResources(proc, GR_USEROBJECTS);
    printf("handles: GDI %lu -> %lu (delta %ld), USER %lu -> %lu (delta %ld)\n",
           (unsigned long)g0, (unsigned long)g1, (long)g1 - (long)g0,
           (unsigned long)u0, (unsigned long)u1, (long)u1 - (long)u0);
    CHECK(g1 == g0 && u1 == u0);
}

static void test_always_popover(void) {
    while (hex_mac_annot_overlay_poll_action() != 0) {}
    const wchar_t *tsv =
        L"#meta\tscope=github.com/acme/web\tscope_kind=site\tundo_ms=12000\talways=1\tsaved_scope=0\tsaved_dest=0\n"
        L"#scope\tsite\tgithub.com/acme/web\tThis page and pages under it\t\t1\n"
        L"#scope\tsite\tgithub.com\tThe whole site\t\t0\n"
        L"#scope\tapp\tBrave\tAny window of this app\tbrave.exe\t0\n"
        L"#dest\tsession\tFix UI\tThis session, always\t1\n"
        L"#dest\tproject\tweb\tNewest session in ~/code/web\t0\n"
        L"s1\tFix UI\tD:\\web\t0\t\n";
    AcParsedSessions ps; ac_parse_sessions_tsv(tsv, &ps);
    CHECK(ps.scope_kind == AC_SK_SITE && ps.scope_n == 3 && ps.dest_n == 2 && ps.count == 1 && ps.rows[0].orig_index == 0u);
    CHECK(ps.scopes[2].kind == AC_SK_APP && !wcscmp(ps.scopes[2].bundle_id, L"brave.exe") && ps.dests[1].kind == AC_DK_PROJECT);
    ac_view_init(&hx_ao_state.cv, true); hx_ao_state.has_cap = true; hx_ao_state.cv.stage.alpha = hg_at(1.0); hx_ao_state.cv.mode = AC_SENT; hx_ao_state.cv.always_state = 1;
    hx_ao_capsule_hit(AC_HIT_ALWAYS_POST, false); CHECK(!hx_ao_state.cv.always_open && hex_mac_annot_overlay_poll_action() == ANNOT_ACT_ALWAYS);
    ac_always_take(&hx_ao_state.cv.always_pop, &ps); ac_parsed_free(&ps);
    uint64_t now = hx_ao_now_ms();
    hx_ao_state.cv.undo_window_ms = 12000u; hx_ao_state.cv.undo_until_ms = now + 9000u; hx_ao_state.undo_limit = now + 34000u;
    hx_ao_capsule_hit(AC_HIT_ALWAYS_POST, false);
    CHECK(hx_ao_state.cv.always_open && hx_ao_state.cv.undo_held && hx_ao_next_deadline(now + 50000u) == 0u);
    float ah = ac_always_layout(&hx_ao_state.cv.always_pop, NULL, 340.0f);
    HgRect sr1 = hx_ao_state.cv.always_pop.scope_r[1], sv = hx_ao_state.cv.always_pop.save_btn_r;
    CHECK(ac_always_hit_local(&hx_ao_state.cv.always_pop, 40.0f, (sr1.t + sr1.b) * 0.5f, ah) == AC_HIT_ALWAYS_SCOPE + 1);
    CHECK(ac_always_hit_local(&hx_ao_state.cv.always_pop, (sv.l + sv.r) * 0.5f, (sv.t + sv.b) * 0.5f, ah) == AC_HIT_ALWAYS_SAVE);
    hx_ao_handle_picker_vk(VK_DOWN, false, false); hx_ao_capsule_hit(AC_HIT_ALWAYS_DEST + 1, false);
    hx_ao_handle_picker_vk(VK_RETURN, false, false);
    CHECK(!hx_ao_state.cv.always_open && hex_mac_annot_overlay_poll_action() == ANNOT_ACT_ALWAYS_SAVE_BASE + 5u);
    hx_ao_state.cv.always_state = 2; hx_ao_state.cv.always_pop.saved_scope = 1; hx_ao_state.cv.always_pop.saved_dest = 1;
    hx_ao_capsule_hit(AC_HIT_ALWAYS_POST, false);
    CHECK(!wcscmp(ac_always_save_label(&hx_ao_state.cv.always_pop), L"Done") && !wcscmp(ac_always_left_label(&hx_ao_state.cv.always_pop), L"Remove rule"));
    hx_ao_capsule_hit(AC_HIT_ALWAYS_SAVE, false); CHECK(!hx_ao_state.cv.always_open && hex_mac_annot_overlay_poll_action() == 0u);
    hx_ao_capsule_hit(AC_HIT_ALWAYS_POST, false); hx_ao_handle_picker_vk(VK_UP, false, false);
    CHECK(!wcscmp(ac_always_save_label(&hx_ao_state.cv.always_pop), L"Update rule"));
    hx_ao_capsule_hit(AC_HIT_ALWAYS_LEFT, false); CHECK(!hx_ao_state.cv.always_open && hex_mac_annot_overlay_poll_action() == ANNOT_ACT_ALWAYS_REMOVE);
    ac_view_free(&hx_ao_state.cv); hg_gfx_free(&hx_ao_gfx); memset(&hx_ao_state, 0, sizeof(hx_ao_state)); hx_ao_state.cv.laid_mode = -1;
}

#include "test_annot_render_win.h"

int main(int argc, char **argv) {
    (void)SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    const char *out_dir = NULL;
    for (int i = 1; i < argc; i++) if (!strcmp(argv[i], "--out") && i + 1 < argc) out_dir = argv[++i];
    char tmp[MAX_PATH], tdir[MAX_PATH];
    DWORD tn = GetTempPathA(MAX_PATH, tmp);
    CHECK(tn > 0 && tn < MAX_PATH - 40);
    snprintf(tdir, sizeof tdir, "%shx-annot-test-%lu", tmp, (unsigned long)GetCurrentProcessId());
    CreateDirectoryA(tdir, NULL);
    test_canvas_math_and_tsv();
    test_picker_and_capsule();
    test_always_popover();
    test_picker_500_and_pen_pixels();
    test_overlay_lifecycle();
    test_handle_leaks(tdir);
    test_annot_media(tdir);
    if (out_dir) render_all(out_dir);
    static const char *const kTmp[] = { "green.png", "sub\\b1.png", "b2.png", "b5.png", "sheet.png",
                                        "quad.mp4", "bf1.png", "bf2.png", "bf3.png", "bsheet.png", "leak.png" };
    char fp[512];
    for (size_t i = 0; i < sizeof(kTmp) / sizeof(kTmp[0]); i++) { snprintf(fp, sizeof fp, "%s\\%s", tdir, kTmp[i]); DeleteFileA(fp); }
    snprintf(fp, sizeof fp, "%s\\sub", tdir); RemoveDirectoryA(fp); RemoveDirectoryA(tdir);
    if (SUCCEEDED(chr)) CoUninitialize();
    printf("ok: test_annot_win (%d checks)\n", g_checks);
    return 0;
}
