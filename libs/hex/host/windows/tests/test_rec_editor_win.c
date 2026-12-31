// Standalone C11 test + offscreen PNG renderer for the Windows 11 Recording Editor.
// Strictly headless, non-invasive, and silent by default: no windows shown, no audio played,
// no clipboard modified. Pass --out <dir> to write production-draw PNGs (dark/light, 100%/150%).
#define HEX_WIN_OVERLAY_TEST 1
#include "../rec_editor_win.c"

#include <wincodec.h>
#include <limits.h>

#ifndef HEX_TEST_WITH_RUNTIME_WIN
static int g_stub_wakes = 0, g_stub_reveals = 0, g_stub_copies = 0, g_stub_dialogs = 0, g_stub_dlg_mode = 0;
static bool g_stub_dark = true, g_stub_dlg_saw_disabled = false;
static char g_stub_dlg_ret[MAX_PATH * 3] = "", g_stub_dlg_def[64] = "";
void hx_win_init_once(void) {}
void hex_mac_wake_ui(void) { g_stub_wakes++; }
bool hx_win_apps_use_dark_theme(void) { return g_stub_dark; }
wchar_t *hx_utf8_to_wide(const uint8_t *src, uint64_t len) {
    if (len == 0) return (wchar_t *)calloc(1, sizeof(wchar_t));
    if (!src || len > (uint64_t)INT_MAX || memchr(src, 0, (size_t)len)) return NULL;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, NULL, 0);
    if (n <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc(((size_t)n + 1u) * sizeof(wchar_t));
    if (!w || MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)src, (int)len, w, n) != n) { free(w); return NULL; }
    w[n] = L'\0'; return w;
}
char *hx_wide_to_utf8(const wchar_t *src) {
    if (!src) return NULL;
    if (!src[0]) return (char *)calloc(1, 1);
    int n = WideCharToMultiByte(CP_UTF8, 0, src, -1, NULL, 0, NULL, NULL);
    if (n <= 0) return NULL;
    char *s = (char *)malloc((size_t)n);
    if (!s || WideCharToMultiByte(CP_UTF8, 0, src, -1, s, n, NULL, NULL) != n) { free(s); return NULL; }
    return s;
}
uint64_t hex_mac_win_replace_file(const uint8_t *src, uint64_t sl, const uint8_t *dst, uint64_t dl, uint64_t aside) {
    (void)aside;
    wchar_t *ws = hx_utf8_to_wide(src, sl), *wd = hx_utf8_to_wide(dst, dl);
    uint64_t ok = 0;
    if (ws && wd) for (int i = 0; i < 6; i++) {
        if (MoveFileExW(ws, wd, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) { ok = 1u; break; }
        Sleep(10);
    }
    free(ws); free(wd); return ok;
}
uint64_t hex_mac_win_reveal_path(const uint8_t *p, uint64_t l) { (void)p; (void)l; g_stub_reveals++; return 1u; }
uint64_t hex_mac_win_pb_write_file(const uint8_t *p, uint64_t l) { (void)p; (void)l; g_stub_copies++; return 1u; }
uint64_t hex_mac_win_file_dialog(uint64_t m, const uint8_t *t, uint64_t tl, const uint8_t *d, uint64_t dl,
                                 const uint8_t *e, uint64_t el, uint8_t *o, uint64_t oc) {
    (void)m; (void)t; (void)tl; (void)e; (void)el;
    g_stub_dialogs++;
    g_stub_dlg_saw_disabled = (g_re_hwnd != NULL && !IsWindowEnabled(g_re_hwnd));
    size_t cp = dl < sizeof(g_stub_dlg_def) - 1u ? (size_t)dl : sizeof(g_stub_dlg_def) - 1u;
    if (d && cp) memcpy(g_stub_dlg_def, d, cp);
    g_stub_dlg_def[cp] = '\0';
    if (g_stub_dlg_mode == 1) re_action(RE_HIT_SAVE_AS); // Re-entrant Save As must be ignored.
    else if (g_stub_dlg_mode == 2) hex_mac_rec_editor_close(); // Close while modal dialog is open.
    size_t rl = strlen(g_stub_dlg_ret);
    if (rl > 0 && o && rl < oc) { memcpy(o, g_stub_dlg_ret, rl); return (uint64_t)rl; }
    return 0u;
}
#endif

static int g_checks = 0;
#define CHECK(expr) do { \
    g_checks++; \
    if (!(expr)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #expr); exit(1); } \
} while (0)

static void pump_msgs(void) {
    MSG m;
    while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&m); DispatchMessageW(&m); }
}

static bool save_png_bgra(const wchar_t *path, const uint8_t *bgra, UINT w, UINT h) {
    IWICImagingFactory *fac = NULL; IWICStream *stm = NULL; IWICBitmapEncoder *enc = NULL;
    IWICBitmapFrameEncode *frm = NULL; IPropertyBag2 *bag = NULL;
    WICPixelFormatGUID fmt = GUID_WICPixelFormat32bppBGRA; bool ok = false;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateStream(fac, &stm)) &&
        SUCCEEDED(IWICStream_InitializeFromFilename(stm, path, GENERIC_WRITE)) &&
        SUCCEEDED(IWICImagingFactory_CreateEncoder(fac, &GUID_ContainerFormatPng, NULL, &enc)) &&
        SUCCEEDED(IWICBitmapEncoder_Initialize(enc, (IStream *)stm, WICBitmapEncoderNoCache)) &&
        SUCCEEDED(IWICBitmapEncoder_CreateNewFrame(enc, &frm, &bag)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Initialize(frm, bag)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetSize(frm, w, h)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetPixelFormat(frm, &fmt)) &&
        IsEqualGUID(&fmt, &GUID_WICPixelFormat32bppBGRA) &&
        SUCCEEDED(IWICBitmapFrameEncode_WritePixels(frm, h, w * 4u, w * h * 4u, (BYTE *)bgra)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Commit(frm)) &&
        SUCCEEDED(IWICBitmapEncoder_Commit(enc))) ok = true;
    RE_REL(bag); RE_REL(frm); RE_REL(enc); RE_REL(stm); RE_REL(fac);
    return ok;
}

static void fill_backdrop(uint8_t *dst, int w, int h, bool dark) {
    for (int y = 0; y < h; y++) {
        float v = (float)y / (float)(h > 1 ? h - 1 : 1);
        for (int x = 0; x < w; x++) {
            float u = (float)x / (float)(w > 1 ? w - 1 : 1);
            float g1 = expf(-((u - 0.25f) * (u - 0.25f) * 5.5f + (v - 0.30f) * (v - 0.30f) * 5.0f));
            float r = dark ? (16 + 12 * u + 24 * g1) : (214 + 14 * u - 18 * g1);
            float g = dark ? (20 + 14 * v + 48 * g1) : (222 + 10 * (1 - v) - 6 * g1);
            float b = dark ? (34 + 20 * (1 - v) + 88 * g1) : (236 + 8 * v + 12 * g1);
            uint8_t *p = dst + ((size_t)y * w + x) * 4u;
            p[0] = (uint8_t)hg_clampf(b, 0, 255); p[1] = (uint8_t)hg_clampf(g, 0, 255);
            p[2] = (uint8_t)hg_clampf(r, 0, 255); p[3] = 255;
        }
    }
}
static void blit_pbgra(uint8_t *dst, int dw, int dh, const HgSurface *src, int ox, int oy) {
    for (int y = 0; y < src->h; y++) {
        int dy = oy + y; if (dy < 0 || dy >= dh) continue;
        for (int x = 0; x < src->w; x++) {
            int dx = ox + x; if (dx < 0 || dx >= dw) continue;
            const uint8_t *s = src->bits + ((size_t)y * src->w + x) * 4u;
            uint8_t *d = dst + ((size_t)dy * dw + dx) * 4u;
            uint32_t ia = 255u - s[3];
            uint32_t b = s[0] + (d[0] * ia + 127u) / 255u, g = s[1] + (d[1] * ia + 127u) / 255u, r = s[2] + (d[2] * ia + 127u) / 255u;
            d[0] = (uint8_t)(b > 255 ? 255 : b); d[1] = (uint8_t)(g > 255 ? 255 : g);
            d[2] = (uint8_t)(r > 255 ? 255 : r); d[3] = 255;
        }
    }
}

// Writes a synthetic 1.0 s 160x120 30 fps H.264 MP4 (+ optional 48 kHz mono/stereo AAC tone, never played).
// Logical top half: RED [0..0.2s), GREEN [0.2..0.7s), YELLOW [0.7..1.0s). Bottom half: BLUE.
static bool make_synth_mp4(const wchar_t *path, uint32_t ach) {
    bool co_un = false, mf_on = false;
    if (FAILED(re_mf_enter(&co_un, &mf_on))) return false;
    const uint32_t w = 160u, h = 120u, fps = 30u;
    IMFSinkWriter *wr = NULL; DWORD vi = 0, ai = 0;
    HRESULT hr = re_open_writer_best(path, w, h, fps, 1u, ach, ach ? 48000u : 0u, &wr, &vi, &ai);
    if (FAILED(hr)) { fprintf(stderr, "  make_synth_mp4(ach=%u) hr=0x%08lX\n", ach, (unsigned long)(uint32_t)hr); re_mf_leave(co_un, mf_on); return false; }
    uint8_t *buf = (uint8_t *)malloc(w * h * 4u);
    int16_t *pcm = ach ? (int16_t *)malloc(1600u * ach * sizeof(int16_t)) : NULL;
    bool ok = (buf != NULL) && (!ach || pcm != NULL);
    for (uint32_t f = 0; ok && f < 30u; f++) {
        uint8_t tr = (f < 6u || f >= 21u) ? 230u : 28u;
        uint8_t tg = (f >= 6u) ? 220u : 28u;
        uint8_t tb = 30u;
        for (uint32_t y = 0; y < h; y++) { // logical top-down y -> bottom-up row (h - 1 - y)
            uint8_t *row = buf + (size_t)(h - 1u - y) * w * 4u;
            bool top = (y < h / 2u);
            for (uint32_t x = 0; x < w; x++) {
                row[x * 4u + 0] = top ? tb : 230u;
                row[x * 4u + 1] = top ? tg : 36u;
                row[x * 4u + 2] = top ? tr : 28u;
                row[x * 4u + 3] = 255u;
            }
        }
        LONGLONG pts = ((LONGLONG)f * 10000000LL) / fps;
        LONGLONG dur = (((LONGLONG)(f + 1u) * 10000000LL) / fps) - pts;
        ok = SUCCEEDED(re_write_buf(wr, vi, buf, w * h * 4u, pts, dur));
        if (ok && ach) {
            for (uint32_t i = 0; i < 1600u; i++) {
                double t = (double)(f * 1600u + i) / 48000.0;
                double env = 0.25 + 0.65 * fabs(sin(t * 9.0));
                int16_t s = (int16_t)lrint(sin(2.0 * HG_PI * 440.0 * t) * env * 14000.0);
                for (uint32_t c = 0; c < ach; c++) pcm[i * ach + c] = s;
            }
            ok = SUCCEEDED(re_write_buf(wr, ai, pcm, 1600u * ach * 2u, pts, dur));
        }
    }
    if (ok) ok = SUCCEEDED(IMFSinkWriter_Finalize(wr));
    RE_REL(wr); free(pcm); free(buf);
    re_mf_leave(co_un, mf_on);
    return ok;
}

static void test_bounds_and_math(const wchar_t *tmp_dir) {
    CHECK(hex_mac_rec_editor_is_open() == 0);
    hex_mac_rec_editor_close(); // Safe no-op when closed.
    CHECK(hex_mac_rec_editor_open(NULL, 0) == 0);
    CHECK(hex_mac_rec_editor_open(NULL, 12) == 0);
    CHECK(hex_mac_rec_editor_open((const uint8_t *)"", 0) == 0);
    uint8_t *big = (uint8_t *)malloc(RE_PATH_MAX + 4u); CHECK(big != NULL);
    memset(big, 'a', RE_PATH_MAX + 4u);
    CHECK(hex_mac_rec_editor_open(big, RE_PATH_MAX) == 0);
    free(big);
    const uint8_t nul_p[5] = { 'a', 0, 'b', '.', 'm' }, bad_u8[2] = { 0xFF, 0xFE };
    CHECK(hex_mac_rec_editor_open(nul_p, 5) == 0);
    CHECK(hex_mac_rec_editor_open(bad_u8, 2) == 0);
    CHECK(hex_mac_rec_editor_open((const uint8_t *)"NUL", 3) == 0);
    CHECK(hex_mac_rec_editor_open((const uint8_t *)"C:\\Windows", 10) == 0);
    CHECK(hex_mac_rec_editor_open((const uint8_t *)"C:\\Windows\\", 11) == 0);
    CHECK(hex_mac_rec_editor_open((const uint8_t *)"C:\\__blood_hex_missing_99999.mp4", 32) == 0);

    // 0-byte file rejected.
    wchar_t empty_w[MAX_PATH]; _snwprintf(empty_w, MAX_PATH, L"%ls\\empty.mp4", tmp_dir);
    HANDLE eh = CreateFileW(empty_w, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    CHECK(eh != INVALID_HANDLE_VALUE); CloseHandle(eh);
    char *eu = hx_wide_to_utf8(empty_w);
    CHECK(eu && hex_mac_rec_editor_open((const uint8_t *)eu, strlen(eu)) == 0);
    free(eu); DeleteFileW(empty_w);
    CHECK(hex_mac_rec_editor_is_open() == 0);

    // Trim clamping & NaN/Inf/short-clip safety.
    CHECK(fabs(re_clamp_trim_start(-2.0, 4.0, 10.0) - 0.0) < 1e-9);
    CHECK(fabs(re_clamp_trim_start(3.98, 4.0, 10.0) - 3.9) < 1e-9);
    CHECK(fabs(re_clamp_trim_start(NAN, 4.0, 10.0) - 0.0) < 1e-9);
    CHECK(fabs(re_clamp_trim_end(20.0, 2.0, 10.0) - 10.0) < 1e-9);
    CHECK(fabs(re_clamp_trim_end(2.01, 2.0, 10.0) - 2.1) < 1e-9);
    CHECK(fabs(re_clamp_trim_end(INFINITY, 2.0, 10.0) - 2.1) < 1e-9);
    CHECK(fabs(re_clamp_trim_start(0.02, 0.05, 0.05) - 0.0) < 1e-9);
    CHECK(fabs(re_clamp_trim_end(0.02, 0.0, 0.05) - 0.05) < 1e-9);
    CHECK(re_clamp_trim_start(1.0, 2.0, 0.0) == 0.0 && re_clamp_trim_end(1.0, 0.0, 0.0) == 0.0);

    // Even-dimension rounding & H.264 cap.
    uint32_t ow = 0, oh = 0;
    re_fit_export_dims(161, 121, 0, &ow, &oh); CHECK(ow == 160 && oh == 120);
    re_fit_export_dims(1920, 1080, 720, &ow, &oh); CHECK(ow == 720 && oh == 404 && !(ow & 1) && !(oh & 1));
    re_fit_export_dims(7680, 4320, 0, &ow, &oh); CHECK(ow == 3840 && oh == 2160);
    re_fit_export_dims(0, 100, 0, &ow, &oh); CHECK(ow == 0 && oh == 0);

    // Formatting & Windows N error message.
    wchar_t b[256];
    re_fmt_clock(62.34, b, 256); CHECK(wcscmp(b, L"01:02.3") == 0);
    re_fmt_clock(-5.0, b, 256); CHECK(wcscmp(b, L"00:00.0") == 0);
    re_fmt_rate(1.0, b, 256); CHECK(wcscmp(b, L"1\u00D7") == 0);
    re_fmt_rate(1.5, b, 256); CHECK(wcscmp(b, L"1.5\u00D7") == 0);
    re_fmt_bytes(1536, b, 256); CHECK(wcscmp(b, L"2 KB") == 0);
    re_set_err_w(b, 256, L"Export", MF_E_TOPO_CODEC_NOT_FOUND);
    CHECK(wcsstr(b, L"Media Feature Pack") != NULL);

    // Timeline coordinate round-trip under zoom/pan.
    ReState st; memset(&st, 0, sizeof(st));
    st.meta.duration_sec = 10.0; st.zoom = 2.0; st.pan = 2.5;
    ReLayout ly = re_compute_layout(920, 620, &st);
    CHECK(fabs(re_x2t(&ly, &st, re_t2x(&ly, &st, 5.0)) - 5.0) < 1e-3);
    CHECK(fabs(re_x2t(&ly, &st, ly.tracks.l - 50.0f) - 2.5) < 1e-6);
    CHECK(fabs(re_x2t(&ly, &st, ly.tracks.r + 50.0f) - 7.5) < 1e-6);
}

typedef struct { float last; int calls; bool mono; } ProgRec;
static void on_test_prog(float f, void *ctx) {
    ProgRec *r = (ProgRec *)ctx;
    if (f + 1e-5f < r->last) r->mono = false;
    r->last = f; r->calls++;
}

static void verify_trimmed_mp4(const wchar_t *path, uint32_t expect_ch) {
    bool co_un = false, mf_on = false; CHECK(SUCCEEDED(re_mf_enter(&co_un, &mf_on)));
    IMFSourceReader *rd = NULL; ReMediaMeta m;
    CHECK(SUCCEEDED(re_open_reader(path, &rd, &m)));
    CHECK(m.width == 160u && m.height == 120u);
    CHECK(m.has_audio == (expect_ch > 0u));
    if (expect_ch > 0u) CHECK(m.audio_ch == expect_ch);
    CHECK(m.duration_sec >= 0.42 && m.duration_sec <= 0.60);
    const DWORD vs = (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    int frames = 0; LONGLONG prev_ts = -1, first_ts = -1;
    uint8_t *px = (uint8_t *)malloc(160u * 120u * 4u); CHECK(px != NULL);
    for (;;) {
        DWORD fl = 0; LONGLONG ts = 0; IMFSample *s = NULL;
        HRESULT hr = IMFSourceReader_ReadSample(rd, vs, 0, NULL, &fl, &ts, &s);
        CHECK(SUCCEEDED(hr) && !(fl & MF_SOURCE_READERF_ERROR));
        if (s) {
            if (frames == 0) first_ts = ts;
            else CHECK(ts > prev_ts);
            prev_ts = ts;
            IMFMediaType *cur = NULL; ReRgbGeom g;
            CHECK(SUCCEEDED(IMFSourceReader_GetCurrentMediaType(rd, vs, &cur)));
            CHECK(re_get_rgb32_geom(cur, &g)); RE_REL(cur);
            CHECK(g.cw == 160u && g.ch == 120u); // Aperture crops H.264 128px macroblock padding.
            CHECK(re_copy_rgb32(s, &g, px, 160u, 120u, false));
            const uint8_t *top = px + (24u * 160u + 80u) * 4u; // BGRA
            const uint8_t *bot = px + (96u * 160u + 80u) * 4u;
            // Right-side-up: top is GREEN (trimmed 0.2..0.7s window), bottom is BLUE, alpha opaque.
            if (!(top[1] > 150 && top[2] < 95 && top[0] < 95 && bot[0] > 150 && bot[1] < 95 && bot[2] < 95))
                fprintf(stderr, "  frame %d ts=%lld cw=%u ch=%u bh=%u st=%ld top=%u,%u,%u bot=%u,%u,%u\n",
                        frames, (long long)ts, g.cw, g.ch, g.bh, g.stride, top[0], top[1], top[2], bot[0], bot[1], bot[2]);
            CHECK(top[1] > 150 && top[2] < 95 && top[0] < 95 && top[3] == 255);
            CHECK(bot[0] > 150 && bot[1] < 95 && bot[2] < 95 && bot[3] == 255);
            frames++; RE_REL(s);
        }
        if (fl & MF_SOURCE_READERF_ENDOFSTREAM) break;
    }
    printf("trimmed (ch=%u): dur=%.3fs frames=%d first_ts=%lld last_ts=%lld\n",
           expect_ch, m.duration_sec, frames, (long long)first_ts, (long long)prev_ts);
    CHECK(first_ts == 0);
    CHECK(frames >= 14 && frames <= 16);
    free(px); RE_REL(rd); re_mf_leave(co_un, mf_on);
}

static void test_mf_trim_export(const wchar_t *tmp_dir, const wchar_t *src_w) {
    wchar_t out_w[MAX_PATH], mut_w[MAX_PATH], can_w[MAX_PATH], inp_w[MAX_PATH], bad_w[MAX_PATH], err[256];
    _snwprintf(out_w, MAX_PATH, L"%ls\\trimmed.mp4", tmp_dir);
    _snwprintf(mut_w, MAX_PATH, L"%ls\\muted.mp4", tmp_dir);
    _snwprintf(can_w, MAX_PATH, L"%ls\\cancelled.mp4", tmp_dir);
    _snwprintf(inp_w, MAX_PATH, L"%ls\\inplace.mp4", tmp_dir);
    _snwprintf(bad_w, MAX_PATH, L"%ls\\corrupt.mp4", tmp_dir);

    ProgRec pr = { 0.0f, 0, true }; _Atomic bool cancel = false; bool canc = false;
    CHECK(re_export_mp4(src_w, out_w, 0.2, 0.7, false, 0, &cancel, on_test_prog, &pr, &canc, err, 256));
    CHECK(!canc && pr.mono && pr.calls >= 2 && pr.last == 1.0f);
    verify_trimmed_mp4(out_w, 2u);

    CHECK(re_export_mp4(src_w, mut_w, 0.2, 0.7, true, 0, &cancel, NULL, NULL, &canc, err, 256));
    verify_trimmed_mp4(mut_w, 0u);

    // Mono 48 kHz AAC (128 kbps) round-trip trim and export.
    wchar_t ms_w[MAX_PATH], mo_w[MAX_PATH];
    _snwprintf(ms_w, MAX_PATH, L"%ls\\mono_1s.mp4", tmp_dir);
    _snwprintf(mo_w, MAX_PATH, L"%ls\\mono_out.mp4", tmp_dir);
    CHECK(make_synth_mp4(ms_w, 1u));
    CHECK(re_export_mp4(ms_w, mo_w, 0.2, 0.7, false, 0, &cancel, NULL, NULL, &canc, err, 256));
    verify_trimmed_mp4(mo_w, 1u);
    DeleteFileW(ms_w); DeleteFileW(mo_w);

    // In-place atomic replace (source == destination) + re_same_file_w normalization.
    CHECK(CopyFileW(src_w, inp_w, FALSE));
    wchar_t fwd_w[MAX_PATH], ext_w[MAX_PATH + 8];
    wcscpy(fwd_w, inp_w); for (wchar_t *q = fwd_w; *q; q++) if (*q == L'\\') *q = L'/';
    _snwprintf(ext_w, MAX_PATH + 8, L"\\\\?\\%ls", inp_w);
    CHECK(re_same_file_w(inp_w, fwd_w) && re_same_file_w(inp_w, ext_w) && !re_same_file_w(inp_w, src_w));
    CHECK(re_export_mp4(inp_w, inp_w, 0.2, 0.7, false, 0, &cancel, NULL, NULL, &canc, err, 256));
    verify_trimmed_mp4(inp_w, 2u);

    // Cancel path leaves no output file and no .hx-re-* staging file.
    atomic_store(&cancel, true);
    CHECK(!re_export_mp4(src_w, can_w, 0.2, 0.7, false, 0, &cancel, NULL, NULL, &canc, err, 256));
    CHECK(canc && GetFileAttributesW(can_w) == INVALID_FILE_ATTRIBUTES);

    // Invalid ranges / directory destination / corrupt file fail cleanly with error text.
    atomic_store(&cancel, false);
    CHECK(!re_export_mp4(src_w, can_w, 0.7, 0.2, false, 0, &cancel, NULL, NULL, NULL, err, 256) && err[0]);
    CHECK(!re_export_mp4(src_w, can_w, 5.0, 6.0, false, 0, &cancel, NULL, NULL, NULL, err, 256) && err[0]);
    CHECK(!re_export_mp4(src_w, can_w, 1e20, 2e20, false, 0, &cancel, NULL, NULL, NULL, err, 256) && err[0]);
    CHECK(!re_export_mp4(src_w, tmp_dir, 0.1, 0.5, false, 0, &cancel, NULL, NULL, NULL, err, 256) && err[0]);
    HANDLE bh = CreateFileW(bad_w, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    DWORD wrn = 0; CHECK(bh != INVALID_HANDLE_VALUE && WriteFile(bh, "not an mp4", 10, &wrn, NULL)); CloseHandle(bh);
    CHECK(!re_export_mp4(bad_w, can_w, 0.0, 0.5, false, 0, &cancel, NULL, NULL, NULL, err, 256) && err[0]);

    wchar_t pat[MAX_PATH]; _snwprintf(pat, MAX_PATH, L"%ls\\.hx-re-*.mp4", tmp_dir);
    WIN32_FIND_DATAW fd; HANDLE fh = FindFirstFileW(pat, &fd);
    CHECK(fh == INVALID_HANDLE_VALUE);
    DeleteFileW(out_w); DeleteFileW(mut_w); DeleteFileW(inp_w); DeleteFileW(bad_w);
}

static void render_state_png(const wchar_t *path, ReState *st, float w_dip, float h_dip, float dpi) {
    float sc = dpi / 96.0f, pad = 24.0f;
    int pw = (int)lroundf(w_dip * sc), ph = (int)lroundf(h_dip * sc), po = (int)lroundf(pad * sc);
    int cw = pw + po * 2, ch = ph + po * 2;
    HgGfx g = { 0 }; HgSurface card = { 0 }, sh = { 0 };
    CHECK(hg_surf_ensure(&card, pw, ph) && hg_gfx_begin(&g, &card, dpi));
    re_draw(st, &g, w_dip, h_dip, dpi, true);
    CHECK(hg_gfx_end(&g));
    CHECK(hg_surf_ensure(&sh, cw, ch) && hg_gfx_begin(&g, &sh, dpi));
    hg_draw_shadow_rrect(&g, hg_rc(pad, pad, w_dip, h_dip), RE_RAD, 18.0f, 7.0f, st->dark ? 0.52f : 0.22f);
    CHECK(hg_gfx_end(&g));
    uint8_t *bg = (uint8_t *)malloc((size_t)cw * ch * 4u); CHECK(bg != NULL);
    fill_backdrop(bg, cw, ch, st->dark);
    blit_pbgra(bg, cw, ch, &sh, 0, 0);
    blit_pbgra(bg, cw, ch, &card, po, po);
    CHECK(save_png_bgra(path, bg, (UINT)cw, (UINT)ch));
    free(bg); hg_surf_free(&sh); hg_surf_free(&card); hg_gfx_free(&g);
}

static DWORD WINAPI close_from_bg(LPVOID p) { (void)p; hex_mac_rec_editor_close(); return 0; }

static void test_lifecycle_and_leaks(const wchar_t *tmp_dir, const wchar_t *src_w, const wchar_t *mf_png) {
    char *su = hx_wide_to_utf8(src_w); CHECK(su != NULL); size_t sl = strlen(su);
    CHECK(hex_mac_rec_editor_open((const uint8_t *)su, sl) == 1);
    CHECK(hex_mac_rec_editor_is_open() == 1 && g_re_hwnd != NULL && !IsWindowVisible(g_re_hwnd));
    DWORD t_end = GetTickCount() + 10000u;
    while ((LONG)(t_end - GetTickCount()) > 0) {
        pump_msgs();
        if (g_re.loaded && g_re.preview.px && g_re.thumb_n == RE_MAX_THUMBS && g_re.has_peaks) break;
        Sleep(10);
    }
    CHECK(g_re.loaded && g_re.preview.px && g_re.thumb_n == RE_MAX_THUMBS && g_re.has_peaks);
    CHECK(g_re.meta.width == 160u && g_re.meta.height == 120u && g_re.meta.has_audio);

    // Keys & actions (silent, no real clipboard/dialog/shell when linked with runtime_win.c).
    re_handle_key(VK_RIGHT, false, false); CHECK(g_re.playhead > 0.0);
    re_handle_key(VK_LEFT, false, false); CHECK(g_re.playhead < 1e-3);
    re_seek(0.2, true); re_handle_key('I', false, false); CHECK(fabs(g_re.trim_in - 0.2) < 1e-3);
    re_seek(0.7, true); re_handle_key('O', false, false); CHECK(fabs(g_re.trim_out - 0.7) < 1e-3);
    re_seek(0.45, true);
    if (mf_png) {
        DWORD w2 = GetTickCount() + 3000u;
        while ((LONG)(w2 - GetTickCount()) > 0) { pump_msgs(); if (fabs(g_re.preview.time_sec - 0.45) < 0.08) break; Sleep(10); }
        bool saved_d = g_re.dark; g_re.dark = true;
        render_state_png(mf_png, &g_re, RE_DEF_W, RE_DEF_H, 96.0f);
        g_re.dark = saved_d;
    }
    re_handle_key('M', false, false); CHECK(g_re.muted);
    re_handle_key('L', false, false); CHECK(g_re.looping);
    re_action(RE_HIT_SPEED); CHECK(fabs(g_re.rate - 1.5) < 0.01);
    re_handle_key('R', false, false); CHECK(!re_is_modified(&g_re) && !g_re.muted);
#ifndef HEX_TEST_WITH_RUNTIME_WIN
    g_stub_dlg_mode = 1; g_stub_dlg_ret[0] = '\0'; g_stub_dlg_saw_disabled = false;
    re_action(RE_HIT_REVEAL); re_action(RE_HIT_COPY); re_action(RE_HIT_SAVE_AS);
    CHECK(g_stub_reveals == 1 && g_stub_copies == 1 && g_stub_dialogs == 1 && g_re.copied);
    CHECK(g_stub_dlg_saw_disabled && IsWindowEnabled(g_re_hwnd) && !g_re.in_dialog);
    // Default filename > 512 UTF-8 bytes falls back to "recording.mp4".
    wchar_t saved_nm[260]; wcscpy(saved_nm, g_re.name);
    for (int i = 0; i < 200; i++) g_re.name[i] = 0x4E2D;
    g_re.name[200] = L'\0'; g_stub_dlg_mode = 0;
    re_action(RE_HIT_SAVE_AS);
    CHECK(strcmp(g_stub_dlg_def, "recording.mp4") == 0);
    wcscpy(g_re.name, saved_nm);
#endif

    // WM_CAPTURECHANGED clears press/drag; WM_CLOSE tears down cleanly.
    g_re.press_hit = RE_HIT_PLAY; g_re.drag = RE_DRAG_IN; g_re.was_playing = true;
    (void)SendMessageW(g_re_hwnd, WM_CAPTURECHANGED, 0, 0);
    CHECK(g_re.press_hit == 0 && g_re.drag == RE_DRAG_NONE && !g_re.was_playing);
    (void)SendMessageW(g_re_hwnd, WM_CLOSE, 0, 0);
    CHECK(g_re_hwnd == NULL && g_re_tid == 0 && hex_mac_rec_editor_is_open() == 0);
    CHECK(g_re.dec == NULL && g_re.exp == NULL && g_re.preview.px == NULL && g_re.file_path == NULL);
    CHECK(g_re_surf.dc == NULL && g_re_gfx.d2d == NULL);

    // External DestroyWindow triggers WM_NCDESTROY cleanup.
    CHECK(hex_mac_rec_editor_open((const uint8_t *)su, sl) == 1 && g_re_hwnd != NULL);
    CHECK(DestroyWindow(g_re_hwnd));
    CHECK(g_re_hwnd == NULL && g_re_tid == 0 && hex_mac_rec_editor_is_open() == 0 && g_re.dec == NULL && g_re.file_path == NULL);

    // Cross-thread close returns immediately, marks closed, and destroys on UI pump.
    CHECK(hex_mac_rec_editor_open((const uint8_t *)su, sl) == 1 && g_re_hwnd != NULL);
    HANDLE ct = CreateThread(NULL, 0, close_from_bg, NULL, 0, NULL); CHECK(ct != NULL);
    WaitForSingleObject(ct, INFINITE); CloseHandle(ct);
    CHECK(hex_mac_rec_editor_is_open() == 0);
    pump_msgs();
    CHECK(g_re_hwnd == NULL && g_re.dec == NULL);

#ifndef HEX_TEST_WITH_RUNTIME_WIN
    // Re-entrant close during Save As dialog must not start export or create destination.
    wchar_t ghost_w[MAX_PATH]; _snwprintf(ghost_w, MAX_PATH, L"%ls\\ghost.mp4", tmp_dir);
    char *gu = hx_wide_to_utf8(ghost_w); CHECK(gu != NULL);
    CHECK(hex_mac_rec_editor_open((const uint8_t *)su, sl) == 1);
    t_end = GetTickCount() + 10000u;
    while ((LONG)(t_end - GetTickCount()) > 0) { pump_msgs(); if (g_re.loaded) break; Sleep(10); }
    CHECK(g_re.loaded);
    g_stub_dlg_mode = 2; strncpy(g_stub_dlg_ret, gu, sizeof(g_stub_dlg_ret) - 1u);
    re_action(RE_HIT_SAVE_AS);
    CHECK(!g_re.ui_open && !g_re_hwnd && !g_re.exporting && !g_re.in_dialog && GetFileAttributesW(ghost_w) == INVALID_FILE_ATTRIBUTES);
    free(gu);

    // Forward-slash open + backslash Save As to same file stops ReDecWorker, replaces in place, and reloads.
    wchar_t fs_w[MAX_PATH]; _snwprintf(fs_w, MAX_PATH, L"%ls\\fs_inp.mp4", tmp_dir);
    CHECK(CopyFileW(src_w, fs_w, FALSE));
    char *fsu = hx_wide_to_utf8(fs_w), *fsf = hx_wide_to_utf8(fs_w); CHECK(fsu && fsf);
    for (char *q = fsf; *q; q++) if (*q == '\\') *q = '/';
    CHECK(hex_mac_rec_editor_open((const uint8_t *)fsf, strlen(fsf)) == 1);
    t_end = GetTickCount() + 10000u;
    while ((LONG)(t_end - GetTickCount()) > 0) { pump_msgs(); if (g_re.loaded && g_re.dec) break; Sleep(10); }
    CHECK(g_re.loaded && g_re.dec != NULL);
    g_re.trim_in = 0.2; g_re.trim_out = 0.7;
    g_stub_dlg_mode = 0; strncpy(g_stub_dlg_ret, fsu, sizeof(g_stub_dlg_ret) - 1u);
    re_action(RE_HIT_SAVE_AS);
    CHECK(g_re.exporting && g_re.dec == NULL); // Decoder released before atomic replace.
    t_end = GetTickCount() + 10000u;
    while ((LONG)(t_end - GetTickCount()) > 0) { pump_msgs(); if (!g_re.exporting && g_re.loaded && g_re.dec) break; Sleep(10); }
    CHECK(!g_re.exporting && g_re.loaded && g_re.dec != NULL && g_re.err_msg[0] == 0);
    CHECK(g_re.meta.duration_sec >= 0.42 && g_re.meta.duration_sec <= 0.60);
    g_stub_dlg_ret[0] = '\0';
    // Dropping a matching pending open inside re_destroy_ui clears g_re_open and wakes UI.
    int wk0 = g_stub_wakes;
    AcquireSRWLockExclusive(&g_re_lock);
    g_re_pend_path = re_wdup(src_w); g_re_pend_gen = ++g_re_gen; g_re_open = 1;
    ReleaseSRWLockExclusive(&g_re_lock);
    g_re.tracking = true;
    re_destroy_ui();
    CHECK(hex_mac_rec_editor_is_open() == 0 && g_re_pend_path == NULL && !g_re.tracking && g_stub_wakes > wk0);
    verify_trimmed_mp4(fs_w, 2u);
    free(fsu); free(fsf); DeleteFileW(fs_w);
#endif

    // Corrupt file surfaces error banner without crashing.
    wchar_t bad_w[MAX_PATH]; _snwprintf(bad_w, MAX_PATH, L"%ls\\bad_open.mp4", tmp_dir);
    HANDLE bh = CreateFileW(bad_w, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    DWORD wrn = 0; CHECK(bh != INVALID_HANDLE_VALUE && WriteFile(bh, "garbage", 7, &wrn, NULL)); CloseHandle(bh);
    char *bu = hx_wide_to_utf8(bad_w);
    CHECK(bu && hex_mac_rec_editor_open((const uint8_t *)bu, strlen(bu)) == 1);
    t_end = GetTickCount() + 5000u;
    while ((LONG)(t_end - GetTickCount()) > 0) { pump_msgs(); if (g_re.load_failed) break; Sleep(10); }
    CHECK(g_re.load_failed && g_re.err_msg[0] != 0);
    hex_mac_rec_editor_close(); free(bu); DeleteFileW(bad_w);

    // 20-cycle GDI/USER handle leak check (after 6 warmup cycles so MF/D2D/IME caches settle).
    for (int i = 0; i < 6; i++) {
        CHECK(hex_mac_rec_editor_open((const uint8_t *)su, sl) == 1);
        CHECK(hg_surf_ensure(&g_re_surf, 920, 620) && hg_gfx_begin(&g_re_gfx, &g_re_surf, 96.0f));
        re_draw(&g_re, &g_re_gfx, 920, 620, 96.0f, false); CHECK(hg_gfx_end(&g_re_gfx));
        hex_mac_rec_editor_close(); pump_msgs();
    }
    Sleep(100); pump_msgs();
    HANDLE proc = GetCurrentProcess();
    DWORD g0 = GetGuiResources(proc, GR_GDIOBJECTS), u0 = GetGuiResources(proc, GR_USEROBJECTS);
    for (int i = 0; i < 20; i++) {
        CHECK(hex_mac_rec_editor_open((const uint8_t *)su, sl) == 1);
        CHECK(hg_surf_ensure(&g_re_surf, 920, 620) && hg_gfx_begin(&g_re_gfx, &g_re_surf, 96.0f));
        re_draw(&g_re, &g_re_gfx, 920, 620, 96.0f, false); CHECK(hg_gfx_end(&g_re_gfx));
        hex_mac_rec_editor_close(); pump_msgs();
    }
    Sleep(100); pump_msgs();
    DWORD g1 = GetGuiResources(proc, GR_GDIOBJECTS), u1 = GetGuiResources(proc, GR_USEROBJECTS);
    printf("handles: GDI %lu -> %lu (delta %ld), USER %lu -> %lu (delta %ld)\n",
           (unsigned long)g0, (unsigned long)g1, (long)g1 - (long)g0,
           (unsigned long)u0, (unsigned long)u1, (long)u1 - (long)u0);
    CHECK(g1 <= g0 && u1 <= u0);
    free(su);
}

// Synthetic 16:9 demo frame for crisp visual inspection (no real desktop content).
static ReFrame make_demo_frame(HgGfx *g, uint32_t w, uint32_t h, double t, double dur) {
    HgSurface s = { 0 }; float f = (float)(t / dur);
    CHECK(hg_surf_ensure(&s, (int)w, (int)h) && hg_gfx_begin(g, &s, 96.0f));
    float sc = (float)w / 640.0f; HgMat m = { sc, 0, 0, sc, 0, 0 }; hg_set_transform(g, &m);
    hg_fill_rrect_vgrad(g, hg_rc(0, 0, 640, 360), 0,
                        hg_rgb(20 + (int)(26 * f), 30 + (int)(18 * (1 - f)), 54 + (int)(30 * f), 1),
                        hg_rgb(11, 15, 28, 1));
    hg_fill_rrect(g, hg_rc(44, 34, 552, 292), 12, hg_rgba(0x1E2436u, 0.94f));
    hg_stroke_rrect(g, hg_rc(44.5f, 34.5f, 551, 291), 12, 1, hg_rgba(0xFFFFFFu, 0.12f));
    hg_fill_rrect(g, hg_rc(44, 34, 132, 292), 12, hg_rgba(0x171C2Bu, 0.95f));
    for (int i = 0; i < 5; i++)
        hg_fill_rrect(g, hg_rc(62, 68 + i * 28.0f, (i == 1 ? 92.0f : 72.0f), 12), 4,
                      i == 1 ? hg_rgba(0x3B82F6u, 0.65f) : hg_rgba(0xFFFFFFu, 0.14f));
    hg_fill_rrect(g, hg_rc(204, 62, 180, 14), 5, hg_rgba(0xFFFFFFu, 0.78f));
    hg_fill_rrect(g, hg_rc(204, 86, 260, 9), 4, hg_rgba(0xFFFFFFu, 0.24f));
    for (int i = 0; i < 18; i++) {
        float bh = 28.0f + 104.0f * (0.35f + 0.65f * fabsf(sinf(i * 0.45f + f * 5.2f)));
        bool active = ((float)i / 18.0f) <= f;
        hg_fill_rrect(g, hg_rc(204 + i * 20.0f, 272 - bh, 13, bh), 4,
                      active ? hg_rgba(0x38BDF8u, 0.92f) : hg_rgba(0x64748Bu, 0.35f));
    }
    hg_fill_rrect(g, hg_rc(204, 292, 356, 6), 3, hg_rgba(0xFFFFFFu, 0.12f));
    hg_fill_rrect(g, hg_rc(204, 292, fmaxf(8.0f, 356.0f * f), 6), 3, hg_rgba(0x38BDF8u, 1));
    CHECK(hg_gfx_end(g));
    uint8_t *px = (uint8_t *)malloc((size_t)w * h * 4u); CHECK(px != NULL);
    memcpy(px, s.bits, (size_t)w * h * 4u);
    hg_surf_free(&s);
    return (ReFrame){ px, w, h, t };
}

static void render_all(const wchar_t *dir) {
    HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    ReState st; memset(&st, 0, sizeof(st));
    st.file_path = re_wdup(L"C:\\example\\Hex Recording 2026-12-26 at 14.22.08.mp4");
    wcscpy(st.name, L"Hex Recording 2026-12-26 at 14.22.08.mp4");
    st.meta = (ReMediaMeta){ 1920, 1080, 60, 1, 2, 48000, 16, 60.0, 4.5, 3670016ULL, true };
    st.loaded = true; st.rate = 1.0; st.zoom = 1.0;
    st.trim_in = 0.9; st.trim_out = 3.6; st.playhead = 2.2;
    st.preview = make_demo_frame(&g, 960, 540, 2.2, 4.5);
    for (int i = 0; i < RE_MAX_THUMBS; i++)
        st.thumbs[i] = make_demo_frame(&g, 200, 112, 4.5 * (i + 0.5) / RE_MAX_THUMBS, 4.5);
    st.thumb_n = RE_MAX_THUMBS; st.has_peaks = true;
    for (int i = 0; i < RE_PEAK_N; i++) {
        float u = (float)i / RE_PEAK_N;
        float burst = (u > 0.12f && u < 0.42f) || (u > 0.50f && u < 0.86f) ? 1.0f : 0.18f;
        st.peaks[i] = burst * (0.22f + 0.72f * fabsf(sinf(i * 0.37f) * cosf(i * 0.13f)));
    }
    hg_gfx_free(&g);

    wchar_t p[MAX_PATH];
    st.dark = true;  _snwprintf(p, MAX_PATH, L"%ls\\rec_editor_dark_100.png", dir);  render_state_png(p, &st, RE_DEF_W, RE_DEF_H, 96.0f);
    st.dark = true;  _snwprintf(p, MAX_PATH, L"%ls\\rec_editor_dark_150.png", dir);  render_state_png(p, &st, RE_DEF_W, RE_DEF_H, 144.0f);
    st.dark = false; _snwprintf(p, MAX_PATH, L"%ls\\rec_editor_light_100.png", dir); render_state_png(p, &st, RE_DEF_W, RE_DEF_H, 96.0f);
    st.dark = false; _snwprintf(p, MAX_PATH, L"%ls\\rec_editor_light_150.png", dir); render_state_png(p, &st, RE_DEF_W, RE_DEF_H, 144.0f);

    st.exporting = true; st.exp_kind = RE_EXP_SAVE_AS; st.exp_prog = 0.64f;
    wcscpy(st.exp_name, L"Hex Recording-trimmed.mp4");
    st.dark = true;  _snwprintf(p, MAX_PATH, L"%ls\\rec_editor_export_dark_150.png", dir);  render_state_png(p, &st, RE_DEF_W, RE_DEF_H, 144.0f);
    st.dark = false; _snwprintf(p, MAX_PATH, L"%ls\\rec_editor_export_light_100.png", dir); render_state_png(p, &st, RE_DEF_W, RE_DEF_H, 96.0f);

    st.exporting = false; st.muted = true; st.looping = true; st.rate = 1.5; st.zoom = 2.0; st.pan = 0.95;
    re_set_err_w(st.err_msg, 256, L"Could not start H.264 MP4 encoder", MF_E_TOPO_CODEC_NOT_FOUND);
    st.dark = true;  _snwprintf(p, MAX_PATH, L"%ls\\rec_editor_muted_err_dark_100.png", dir); render_state_png(p, &st, RE_DEF_W, RE_DEF_H, 96.0f);
    re_clear_media(&st);
}

int main(int argc, char **argv) {
    (void)SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    wchar_t out_dir[MAX_PATH] = L"", mf_png[MAX_PATH] = L"";
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--out") && i + 1 < argc) {
            MultiByteToWideChar(CP_UTF8, 0, argv[++i], -1, out_dir, MAX_PATH);
            CreateDirectoryW(out_dir, NULL);
            _snwprintf(mf_png, MAX_PATH, L"%ls\\rec_editor_mf_decoded_dark_100.png", out_dir);
        }
    }
    wchar_t base[MAX_PATH], tmp_dir[MAX_PATH], src_w[MAX_PATH];
    CHECK(GetTempPathW(MAX_PATH, base) > 0);
    _snwprintf(tmp_dir, MAX_PATH, L"%lsbh-re-test-%lu-%llu", base, (unsigned long)GetCurrentProcessId(), (unsigned long long)GetTickCount64());
    CHECK(CreateDirectoryW(tmp_dir, NULL));
    _snwprintf(src_w, MAX_PATH, L"%ls\\synth_1s.mp4", tmp_dir);

    test_bounds_and_math(tmp_dir);
    CHECK(make_synth_mp4(src_w, 2u));
    test_mf_trim_export(tmp_dir, src_w);
    test_lifecycle_and_leaks(tmp_dir, src_w, out_dir[0] ? mf_png : NULL);
    if (out_dir[0]) { render_all(out_dir); printf("rendered 8 PNGs\n"); }

    DeleteFileW(src_w);
    CHECK(RemoveDirectoryW(tmp_dir));
    if (SUCCEEDED(chr)) CoUninitialize();
    printf("ok: test_rec_editor_win (%d checks)\n", g_checks);
    return 0;
}
