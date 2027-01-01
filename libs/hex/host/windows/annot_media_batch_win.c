// Async native-resolution batch exporter: single IMFSourceReader per job, duplicate-time dedup,
// crop-before-downscale, D2D1 stroke/badge compositing, atomic PNG writes, and in-memory sheet.
// Mirrors mac/annot_media_batch.h.
#include "annot_media_win.h"
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <ctype.h>
#include <errno.h>

// Internal-linkage Media Foundation GUIDs (never INITGUID).
static const GUID kAm_GUID_NULL = { 0x00000000, 0x0000, 0x0000, { 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00 } };
static const GUID kAm_MT_Video  = { 0x73646976, 0x0000, 0x0010, { 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71 } };
static const GUID kAm_Fmt_RGB32 = { 0x00000016, 0x0000, 0x0010, { 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71 } };
static const GUID kAm_K_Major   = { 0x48eba18e, 0xf8c9, 0x4687, { 0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f } };
static const GUID kAm_K_Sub     = { 0xf7e34c9a, 0x42e8, 0x4714, { 0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5 } };
static const GUID kAm_K_FrameSz = { 0x1652c33d, 0xd6b2, 0x4012, { 0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d } };
static const GUID kAm_K_Stride  = { 0x644b4e48, 0x1e02, 0x4516, { 0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6 } };
static const GUID kAm_K_VidProc = { 0xfb394f3d, 0xccf1, 0x42ee, { 0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d } };

#define AM_BATCH_SLOTS      4u
#define AM_BATCH_MAX_FRAMES 256u
#define AM_BATCH_TIMEOUT_MS 20000ULL

typedef struct { char *buf; size_t len, cap; } AmBuf;
static bool am_buf_push_line(AmBuf *b, AmSlice s) {
    if (s.n > (1u << 23) || b->len + s.n + 2u > (1u << 23)) return false;
    if (b->len + s.n + 2u > b->cap) {
        size_t nc = b->cap ? b->cap * 2u : 256u;
        while (nc < b->len + s.n + 2u) nc *= 2u;
        char *nb = (char *)realloc(b->buf, nc);
        if (!nb) return false;
        b->buf = nb; b->cap = nc;
    }
    if (s.n) memcpy(b->buf + b->len, s.p, s.n);
    b->len += s.n;
    b->buf[b->len++] = '\n';
    b->buf[b->len] = '\0';
    return true;
}

typedef struct {
    wchar_t *label;
    wchar_t *out_w;
    char    *out_u8;
    uint64_t out_u8_len;
    uint64_t seek_ms;
    double   cx0, cy0, cx1, cy1;
    AmBuf    strokes, badges;
} AmFrameSpec;

typedef struct {
    uint64_t     token, max_edge, cell_w, cell_h, pad, header_h;
    wchar_t     *video_w, *sheet_w, *title_w;
    char        *video_u8, *sheet_u8;
    uint64_t     video_u8_len, sheet_u8_len;
    AmFrameSpec *frames;
    uint8_t     *ok;
    AwImg       *thumbs;
    size_t       count;
    _Atomic bool cancelled;
    // Guarded by g_am_batch_mu:
    bool         done, detached;
    uint8_t      sheet_ok;
    uint32_t     refs;
} AmBatchJob;

static SRWLOCK            g_am_batch_mu = SRWLOCK_INIT;
static CONDITION_VARIABLE g_am_batch_cv = CONDITION_VARIABLE_INIT;
static AmBatchJob        *g_am_slots[AM_BATCH_SLOTS];
static uint64_t           g_am_next_tok = 1u;
static bool               g_am_running  = false;

static void am_job_free(AmBatchJob *j) {
    if (!j) return;
    if (j->frames) {
        for (size_t i = 0; i < j->count; i++) {
            free(j->frames[i].label);
            free(j->frames[i].out_w);
            free(j->frames[i].out_u8);
            free(j->frames[i].strokes.buf);
            free(j->frames[i].badges.buf);
        }
        free(j->frames);
    }
    if (j->thumbs) {
        for (size_t i = 0; i < j->count; i++) aw_img_free(&j->thumbs[i]);
        free(j->thumbs);
    }
    free(j->ok);
    free(j->video_w); free(j->video_u8);
    free(j->sheet_w); free(j->sheet_u8);
    free(j->title_w);
    free(j);
}
static char *am_dup_u8(const uint8_t *p, uint64_t n) {
    char *s = (char *)malloc((size_t)n + 1u);
    if (!s) return NULL;
    if (n) memcpy(s, p, (size_t)n);
    s[n] = '\0';
    return s;
}
static bool am_parse_u64(AmSlice s, uint64_t *out) {
    if (s.n == 0 || s.n >= 32 || s.p[0] == '-' || s.p[0] == '+' || !isdigit((unsigned char)s.p[0])) return false;
    char buf[32];
    memcpy(buf, s.p, s.n);
    buf[s.n] = '\0';
    errno = 0; char *end = NULL;
    unsigned long long v = strtoull(buf, &end, 10);
    if (errno != 0 || end == buf || *end != '\0') return false;
    *out = (uint64_t)v;
    return true;
}
static bool am_make_thumb(IWICImagingFactory *fac, const AwImg *im, uint64_t max_w, uint64_t max_h, AwImg *out) {
    *out = (AwImg){ 0 };
    if (!im || !im->px || !max_w || !max_h) return false;
    if (im->w <= max_w && im->h <= max_h) {
        size_t bytes = (size_t)im->w * im->h * 4u;
        uint8_t *cp = (uint8_t *)malloc(bytes);
        if (!cp) return false;
        memcpy(cp, im->px, bytes);
        *out = (AwImg){ cp, im->w, im->h };
        return true;
    }
    double s = fmin((double)max_w / (double)im->w, (double)max_h / (double)im->h);
    uint32_t tw = (uint32_t)fmax(1.0, (double)llround((double)im->w * s));
    uint32_t th = (uint32_t)fmax(1.0, (double)llround((double)im->h * s));
    return aw_scale_pbgra(fac, im->px, im->w, im->h, tw, th, true, out);
}
static bool am_write_batch_sheet(IWICImagingFactory *fac, HgGfx *g, HgSurface *sf, AmBatchJob *job) {
    if (!job->sheet_w || !job->sheet_w[0] || atomic_load_explicit(&job->cancelled, memory_order_acquire)) return false;
    size_t kept = 0;
    for (size_t i = 0; i < job->count; i++) if (job->ok[i]) kept++;
    if (kept == 0) return false;
    size_t cols = kept <= 1 ? 1 : kept <= 4 ? 2 : kept <= 9 ? 3 : 4;
    size_t rows = (kept + cols - 1u) / cols;
    double cw = (double)job->cell_w, ch = (double)job->cell_h, pad = (double)job->pad, hh = (double)job->header_h;
    double sw = cols * cw + (cols + 1u) * pad, sh = hh + rows * ch + (rows + 1u) * pad;
    if (sw > 4096.0 || sh > 4096.0) {
        double aw = 4096.0 - (cols + 1u) * pad, ah = 4096.0 - hh - (rows + 1u) * pad;
        if (aw < cols * 16.0 || ah < rows * 16.0) {
            pad = 2.0; hh = fmin(hh, 24.0);
            aw = 4096.0 - (cols + 1u) * pad; ah = 4096.0 - hh - (rows + 1u) * pad;
        }
        double s = fmin(aw / (cols * cw), ah / (rows * ch));
        if (!(s > 0.0)) return false;
        if (s < 1.0) { cw = fmax(8.0, floor(cw * s)); ch = fmax(8.0, floor(ch * s)); }
        sw = cols * cw + (cols + 1u) * pad; sh = hh + rows * ch + (rows + 1u) * pad;
        if (sw > 4096.0 || sh > 4096.0) return false;
    }
    uint32_t swi = (uint32_t)llround(sw), shi = (uint32_t)llround(sh);
    if (!swi || !shi || !hg_surf_ensure(sf, (int)swi, (int)shi) || !hg_gfx_begin(g, sf, 96.0f)) return false;
    hx_am_begin_sheet(g, swi, shi, hh >= 36.0 ? job->title_w : NULL);
    size_t pos = 0;
    for (size_t i = 0; i < job->count; i++) {
        if (!job->ok[i]) continue;
        size_t col = pos % cols, row = pos / cols;
        float x = (float)(pad + col * (cw + pad)), y = (float)(hh + pad + row * (ch + pad));
        hx_am_draw_sheet_cell(fac, g, job->frames[i].label, hg_rc(x, y, (float)cw, (float)ch),
                           job->thumbs[i].px ? &job->thumbs[i] : NULL);
        pos++;
    }
    if (!hg_gfx_end(g)) return false;
    GdiFlush();
    if (atomic_load_explicit(&job->cancelled, memory_order_acquire)) return false;
    AwImg out = { sf->bits, swi, shi };
    return aw_write_png(fac, &out, true, job->sheet_w, (const uint8_t *)job->sheet_u8, job->sheet_u8_len, &hx_am_tmp_seq);
}
static bool am_read_video_frame(IMFSourceReader *rd, uint64_t seek_ms, bool need_seek,
                                _Atomic bool *cancelled, uint64_t deadline_ms, AwImg *out) {
    *out = (AwImg){ 0 };
    if (seek_ms > (uint64_t)(INT64_MAX / 10000)) return false;
    const DWORD stream = (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    LONGLONG target = (LONGLONG)(seek_ms * 10000ULL);
    if (need_seek || seek_ms > 0) {
        PROPVARIANT pv; PropVariantInit(&pv); pv.vt = VT_I8; pv.hVal.QuadPart = target;
        HRESULT shr = IMFSourceReader_SetCurrentPosition(rd, &kAm_GUID_NULL, &pv);
        PropVariantClear(&pv);
        if (FAILED(shr)) return false;
    }
    IMFSample *best = NULL; IMFMediaType *cur = NULL; IMFMediaBuffer *buf = NULL;
    for (int i = 0; i < 300; i++) {
        if (atomic_load_explicit(cancelled, memory_order_acquire) || GetTickCount64() > deadline_ms) break;
        DWORD flags = 0; LONGLONG ts = 0; IMFSample *s = NULL;
        if (FAILED(IMFSourceReader_ReadSample(rd, stream, 0, NULL, &flags, &ts, &s)) ||
            (flags & MF_SOURCE_READERF_ERROR)) { AW_REL(s); break; }
        if (s) {
            AW_REL(best); best = s;
            if (!seek_ms || ts >= target - 500000LL) break;
        }
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM) break;
    }
    UINT64 fs = 0;
    if (!best || atomic_load_explicit(cancelled, memory_order_acquire) ||
        FAILED(IMFSourceReader_GetCurrentMediaType(rd, stream, &cur)) || !cur ||
        FAILED(IMFMediaType_GetUINT64(cur, &kAm_K_FrameSz, &fs))) goto done;
    UINT32 w = (UINT32)(fs >> 32), h = (UINT32)(fs & 0xFFFFFFFFu), raw_st = 0;
    if (!aw_dims_ok(w, h, AW_MAX_IN_DIM)) goto done;
    LONG stride = 0;
    if (SUCCEEDED(IMFMediaType_GetUINT32(cur, &kAm_K_Stride, &raw_st))) stride = (LONG)(INT32)raw_st;
    else if (FAILED(MFGetStrideForBitmapInfoHeader(22u, w, &stride))) stride = (LONG)(w * 4u);
    size_t row = (size_t)w * 4u, abs_st = stride < 0 ? (size_t)(-(int64_t)stride) : (size_t)stride;
    if (abs_st < row || (uint64_t)row * h > 512ULL * 1024ULL * 1024ULL) goto done;
    BYTE *ptr = NULL; DWORD blen = 0;
    if (FAILED(IMFSample_ConvertToContiguousBuffer(best, &buf)) || !buf ||
        FAILED(IMFMediaBuffer_Lock(buf, &ptr, NULL, &blen))) goto done;
    if (ptr && (uint64_t)blen >= (uint64_t)abs_st * (h - 1u) + row) {
        uint8_t *td = (uint8_t *)malloc(row * h);
        if (td) {
            for (UINT32 y = 0; y < h; y++) {
                uint8_t *dr = td + (size_t)y * row;
                memcpy(dr, ptr + (size_t)(stride < 0 ? h - 1u - y : y) * abs_st, row);
                for (UINT32 x = 0; x < w; x++) dr[x * 4u + 3u] = 0xFFu;
            }
            *out = (AwImg){ td, w, h };
        }
    }
    (void)IMFMediaBuffer_Unlock(buf);
done:
    AW_REL(buf); AW_REL(cur); AW_REL(best);
    return out->px != NULL;
}
static int am_cmp_u64(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}
static void am_batch_exec(AmBatchJob *job) {
    if (atomic_load_explicit(&job->cancelled, memory_order_acquire)) return;
    if (!aw_valid_in_w(job->video_w, (const uint8_t *)job->video_u8, job->video_u8_len)) return;
    bool uninit = false;
    if (!aw_enter_com(&uninit)) return;
    if (FAILED(MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET))) { if (uninit) CoUninitialize(); return; }

    const DWORD stream = (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    IMFAttributes *attrs = NULL; IMFSourceReader *rd = NULL; IMFMediaType *req = NULL;
    IWICImagingFactory *fac = NULL;
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    uint64_t *times = (uint64_t *)malloc(job->count * sizeof(uint64_t));
    if (!times) goto done;
    if (!(fac = aw_make_factory()) ||
        FAILED(MFCreateAttributes(&attrs, 1)) || !attrs) goto done;
    (void)IMFAttributes_SetUINT32(attrs, &kAm_K_VidProc, TRUE);
    if (FAILED(MFCreateSourceReaderFromURL(job->video_w, attrs, &rd)) || !rd ||
        FAILED(IMFSourceReader_SetStreamSelection(rd, (DWORD)MF_SOURCE_READER_ALL_STREAMS, FALSE)) ||
        FAILED(IMFSourceReader_SetStreamSelection(rd, stream, TRUE)) ||
        FAILED(MFCreateMediaType(&req)) || !req) goto done;
    (void)IMFMediaType_SetGUID(req, &kAm_K_Major, &kAm_MT_Video);
    (void)IMFMediaType_SetGUID(req, &kAm_K_Sub, &kAm_Fmt_RGB32);
    if (FAILED(IMFSourceReader_SetCurrentMediaType(rd, stream, NULL, req))) goto done;

    for (size_t i = 0; i < job->count; i++) times[i] = job->frames[i].seek_ms;
    qsort(times, job->count, sizeof(uint64_t), am_cmp_u64);
    size_t nuniq = 0;
    for (size_t i = 0; i < job->count; i++)
        if (i == 0 || times[i] != times[i - 1]) times[nuniq++] = times[i];

    bool want_sheet = job->sheet_w && job->sheet_w[0];
    uint64_t deadline = GetTickCount64() + AM_BATCH_TIMEOUT_MS;
    for (size_t ti = 0; ti < nuniq; ti++) {
        if (atomic_load_explicit(&job->cancelled, memory_order_acquire) || GetTickCount64() > deadline) break;
        AwImg raw = { 0 };
        if (!am_read_video_frame(rd, times[ti], ti > 0, &job->cancelled, deadline, &raw)) continue;
        for (size_t fi = 0; fi < job->count; fi++) {
            if (job->frames[fi].seek_ms != times[ti]) continue;
            if (atomic_load_explicit(&job->cancelled, memory_order_acquire)) break;
            AmFrameSpec *fs = &job->frames[fi];
            AwImg rendered = { 0 };
            if (hx_am_render_img(fac, &g, &sf, &raw, job->max_edge, true,
                              fs->cx0, fs->cy0, fs->cx1, fs->cy1,
                              fs->strokes.buf, fs->strokes.len, fs->badges.buf, fs->badges.len, &rendered) &&
                !atomic_load_explicit(&job->cancelled, memory_order_acquire) &&
                aw_write_png(fac, &rendered, true, fs->out_w, (const uint8_t *)fs->out_u8, fs->out_u8_len, &hx_am_tmp_seq) &&
                !atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
                job->ok[fi] = 1u;
                if (want_sheet) (void)am_make_thumb(fac, &rendered, job->cell_w, job->cell_h, &job->thumbs[fi]);
            }
            aw_img_free(&rendered);
        }
        aw_img_free(&raw);
    }
    if (want_sheet && am_write_batch_sheet(fac, &g, &sf, job)) {
        AcquireSRWLockExclusive(&g_am_batch_mu);
        job->sheet_ok = 1u;
        ReleaseSRWLockExclusive(&g_am_batch_mu);
    }
    for (size_t i = 0; i < job->count; i++) aw_img_free(&job->thumbs[i]);
done:
    free(times);
    hg_surf_free(&sf); hg_gfx_free(&g);
    AW_REL(req); AW_REL(rd); AW_REL(attrs); AW_REL(fac);
    (void)MFShutdown();
    if (uninit) CoUninitialize();
}
static DWORD WINAPI am_batch_thread(LPVOID param) {
    AmBatchJob *job = (AmBatchJob *)param;
    AcquireSRWLockExclusive(&g_am_batch_mu);
    while (g_am_running && !atomic_load_explicit(&job->cancelled, memory_order_acquire))
        SleepConditionVariableSRW(&g_am_batch_cv, &g_am_batch_mu, INFINITE, 0);
    bool run = !atomic_load_explicit(&job->cancelled, memory_order_acquire);
    if (run) g_am_running = true;
    ReleaseSRWLockExclusive(&g_am_batch_mu);

    if (run) am_batch_exec(job);

    bool drop = false;
    AcquireSRWLockExclusive(&g_am_batch_mu);
    if (run) g_am_running = false;
    job->done = true;
    if (job->detached) {
        for (uint32_t i = 0; i < AM_BATCH_SLOTS; i++) {
            if (g_am_slots[i] == job) { g_am_slots[i] = NULL; job->refs--; break; }
        }
    }
    if (--job->refs == 0) drop = true;
    WakeAllConditionVariable(&g_am_batch_cv);
    ReleaseSRWLockExclusive(&g_am_batch_mu);
    if (drop) am_job_free(job);
    hex_mac_wake_ui();
    return 0;
}

uint64_t hex_mac_annot_batch_submit(const uint8_t *video_path, uint64_t vp_len,
                                    const uint8_t *spec_tsv, uint64_t spec_len,
                                    const uint8_t *sheet_png, uint64_t sp_len,
                                    const uint8_t *title, uint64_t title_len) {
    if (!spec_tsv || spec_len == 0 || spec_len > (1u << 23) ||
        memchr(spec_tsv, '\0', (size_t)spec_len) || !aw_valid_utf8(spec_tsv, spec_len)) return 0;
    wchar_t *vw = aw_path_wide(video_path, vp_len);
    wchar_t *sw = sp_len > 0 ? aw_path_wide(sheet_png, sp_len) : (wchar_t *)calloc(1, sizeof(wchar_t));
    if (!vw || !sw) { free(vw); free(sw); return 0; }

    AmBatchJob *job = (AmBatchJob *)calloc(1, sizeof(*job));
    if (!job) { free(vw); free(sw); return 0; }
    job->video_w = vw; job->sheet_w = sw;
    job->video_u8 = am_dup_u8(video_path, vp_len); job->video_u8_len = vp_len;
    job->sheet_u8 = sp_len > 0 ? am_dup_u8(sheet_png, sp_len) : am_dup_u8(NULL, 0); job->sheet_u8_len = sp_len;
    job->title_w = aw_text_wide(title, title_len, 240u);
    job->max_edge = 1920u; job->cell_w = 560u; job->cell_h = 315u; job->pad = 12u; job->header_h = 48u;
    atomic_init(&job->cancelled, false);
    if (!job->video_u8 || !job->sheet_u8 || !job->title_w) { am_job_free(job); return 0; }

    size_t fcap = 0;
    const char *cur = (const char *)spec_tsv, *end = cur + spec_len;
    AmSlice line;
    while (hx_am_next_line(&cur, end, &line)) {
        if (line.n < 2 || line.p[1] != '\t') continue;
        char tag = line.p[0];
        AmSlice rest = { line.p + 2, line.n - 2 };
        if (tag == 'H') {
            AmSlice f[5];
            if (hx_am_split_tabs(rest, f, 5, false, NULL) < 5 ||
                !am_parse_u64(f[0], &job->max_edge) || !am_parse_u64(f[1], &job->cell_w) ||
                !am_parse_u64(f[2], &job->cell_h) || !am_parse_u64(f[3], &job->pad) ||
                !am_parse_u64(f[4], &job->header_h) ||
                !job->cell_w || !job->cell_h || job->cell_w > 4096u || job->cell_h > 4096u ||
                job->pad > 256u || job->header_h > 512u || job->max_edge > 8192u) {
                am_job_free(job); return 0;
            }
        } else if (tag == 'F') {
            AmSlice f[7]; bool ov = false; uint64_t seek_ms = 0;
            if (job->count >= AM_BATCH_MAX_FRAMES ||
                hx_am_split_tabs(rest, f, 7, false, &ov) != 7 || ov ||
                !am_parse_u64(f[1], &seek_ms) || seek_ms > (uint64_t)INT64_MAX ||
                !f[6].n || f[6].n > AW_MAX_PATH ||
                f[6].p[f[6].n - 1] == '/' || f[6].p[f[6].n - 1] == '\\') {
                am_job_free(job); return 0;
            }
            if (job->count == fcap) {
                size_t nc = fcap ? fcap * 2u : 8u;
                AmFrameSpec *nf = (AmFrameSpec *)realloc(job->frames, nc * sizeof(*nf));
                if (!nf) { am_job_free(job); return 0; }
                job->frames = nf; fcap = nc;
            }
            AmFrameSpec *fs = &job->frames[job->count];
            memset(fs, 0, sizeof(*fs));
            job->count++;
            AmSlice ls = hx_am_trim(f[0]);
            fs->label = aw_text_wide((const uint8_t *)ls.p, ls.n, 8u);
            if (!fs->label || !fs->label[0]) {
                free(fs->label);
                fs->label = (wchar_t *)calloc(24, sizeof(wchar_t));
                if (fs->label) _snwprintf(fs->label, 23, L"%llu", (unsigned long long)job->count);
            }
            fs->out_w = aw_path_wide((const uint8_t *)f[6].p, f[6].n);
            fs->out_u8 = am_dup_u8((const uint8_t *)f[6].p, f[6].n);
            fs->out_u8_len = f[6].n;
            if (!fs->label || !fs->out_w || !fs->out_u8) { am_job_free(job); return 0; }
            fs->seek_ms = seek_ms;
            fs->cx0 = hx_am_parse_f64(f[2]); fs->cy0 = hx_am_parse_f64(f[3]);
            fs->cx1 = hx_am_parse_f64(f[4]); fs->cy1 = hx_am_parse_f64(f[5]);
        } else if (tag == 'S' && job->count > 0) {
            if (!am_buf_push_line(&job->frames[job->count - 1].strokes, rest)) { am_job_free(job); return 0; }
        } else if (tag == 'B' && job->count > 0) {
            if (!am_buf_push_line(&job->frames[job->count - 1].badges, rest)) { am_job_free(job); return 0; }
        }
    }
    if (job->count == 0) { am_job_free(job); return 0; }
    job->ok = (uint8_t *)calloc(job->count, sizeof(uint8_t));
    job->thumbs = (AwImg *)calloc(job->count, sizeof(AwImg));
    if (!job->ok || !job->thumbs) { am_job_free(job); return 0; }

    AcquireSRWLockExclusive(&g_am_batch_mu);
    int slot = -1;
    for (uint32_t i = 0; i < AM_BATCH_SLOTS; i++) if (!g_am_slots[i]) { slot = (int)i; break; }
    if (slot < 0) { ReleaseSRWLockExclusive(&g_am_batch_mu); am_job_free(job); return 0; }
    uint64_t tok = g_am_next_tok++;
    if (tok == 0) tok = g_am_next_tok++;
    job->token = tok;
    job->refs = 2u; // slot + worker thread
    g_am_slots[slot] = job;
    ReleaseSRWLockExclusive(&g_am_batch_mu);

    HANDLE th = CreateThread(NULL, 0, am_batch_thread, job, 0, NULL);
    if (!th) {
        bool drop = false;
        AcquireSRWLockExclusive(&g_am_batch_mu);
        if (g_am_slots[slot] == job) { g_am_slots[slot] = NULL; job->refs--; }
        job->done = true;
        if (--job->refs == 0) drop = true;
        WakeAllConditionVariable(&g_am_batch_cv);
        ReleaseSRWLockExclusive(&g_am_batch_mu);
        if (drop) am_job_free(job);
        return 0;
    }
    CloseHandle(th);
    return tok;
}

int64_t hex_mac_annot_batch_poll(uint64_t token, uint8_t *out, uint64_t out_cap) {
    if (token == 0) return -1;
    AcquireSRWLockExclusive(&g_am_batch_mu);
    int slot = -1;
    for (uint32_t i = 0; i < AM_BATCH_SLOTS; i++)
        if (g_am_slots[i] && g_am_slots[i]->token == token) { slot = (int)i; break; }
    if (slot < 0) { ReleaseSRWLockExclusive(&g_am_batch_mu); return -1; }
    AmBatchJob *job = g_am_slots[slot];
    if (!job->done) { ReleaseSRWLockExclusive(&g_am_batch_mu); return 0; }
    if (atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
        g_am_slots[slot] = NULL;
        bool drop = (--job->refs == 0);
        ReleaseSRWLockExclusive(&g_am_batch_mu);
        if (drop) am_job_free(job);
        return -1;
    }
    uint64_t need = 1u + (uint64_t)job->count;
    if (!out || out_cap < need) { ReleaseSRWLockExclusive(&g_am_batch_mu); return -2; }
    out[0] = job->sheet_ok;
    memcpy(out + 1, job->ok, job->count);
    g_am_slots[slot] = NULL;
    bool drop = (--job->refs == 0);
    ReleaseSRWLockExclusive(&g_am_batch_mu);
    if (drop) am_job_free(job);
    return (int64_t)need;
}

uint64_t hex_mac_annot_batch_cancel(uint64_t token, uint64_t mode) {
    if (token == 0) return 0;
    AcquireSRWLockExclusive(&g_am_batch_mu);
    int slot = -1;
    for (uint32_t i = 0; i < AM_BATCH_SLOTS; i++)
        if (g_am_slots[i] && g_am_slots[i]->token == token) { slot = (int)i; break; }
    if (slot < 0) { ReleaseSRWLockExclusive(&g_am_batch_mu); return 0; }
    AmBatchJob *job = g_am_slots[slot];
    atomic_store_explicit(&job->cancelled, true, memory_order_release);
    WakeAllConditionVariable(&g_am_batch_cv);
    bool drop = false;
    if (mode == 2u) {
        job->detached = true;
        if (job->done) { g_am_slots[slot] = NULL; drop = (--job->refs == 0); }
    } else if (mode == 1u) {
        job->refs++;
        while (!job->done) SleepConditionVariableSRW(&g_am_batch_cv, &g_am_batch_mu, INFINITE, 0);
        for (uint32_t i = 0; i < AM_BATCH_SLOTS; i++)
            if (g_am_slots[i] == job) { g_am_slots[i] = NULL; job->refs--; break; }
        drop = (--job->refs == 0);
    }
    ReleaseSRWLockExclusive(&g_am_batch_mu);
    if (drop) am_job_free(job);
    return 1u;
}
