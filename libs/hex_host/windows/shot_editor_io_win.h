// Windows 11 Screenshot Editor: state/undo management, reparse-safe WIC load,
// full-resolution WIC PNG/JPEG export, atomic file replace, and clipboard output.
// Header-only static inline C11.
#ifndef HEX_SHOT_EDITOR_IO_WIN_H
#define HEX_SHOT_EDITOR_IO_WIN_H

#include "shot_editor_render_win.h"
#include <objbase.h>
#include <wincodec.h>
#include <wctype.h>

// ---- Mark ownership, state defaults, and undo/redo snapshots ----
static inline wchar_t *se_wdup(const wchar_t *s) {
    if (!s) return NULL;
    size_t n = (wcslen(s) + 1u) * sizeof(wchar_t);
    wchar_t *p = (wchar_t *)malloc(n);
    if (p) memcpy(p, s, n);
    return p;
}
static inline void se_mark_free(SeMark *m) {
    if (!m) return;
    free(m->pts); free(m->text); memset(m, 0, sizeof(*m));
}
static inline bool se_mark_push_pt(SeMark *m, HgPt p) {
    if (m->pt_n >= SE_MAX_POINTS) return false;
    if (m->pt_n >= m->pt_cap) {
        int nc = m->pt_cap ? m->pt_cap * 2 : 8;
        if (nc > SE_MAX_POINTS) nc = SE_MAX_POINTS;
        HgPt *np = (HgPt *)realloc(m->pts, (size_t)nc * sizeof(HgPt));
        if (!np) return false;
        m->pts = np; m->pt_cap = nc;
    }
    m->pts[m->pt_n++] = p;
    return true;
}
static inline bool se_mark_init(SeMark *m, SeTool t, HgPt a, SeStyle s) {
    memset(m, 0, sizeof(*m)); m->tool = t; m->style = s;
    if (!se_mark_push_pt(m, a)) return false;
    if (t != SE_TOOL_PEN && t != SE_TOOL_TEXT && t != SE_TOOL_STEP) {
        if (!se_mark_push_pt(m, a)) { se_mark_free(m); return false; }
    }
    return true;
}
static inline bool se_mark_clone(SeMark *dst, const SeMark *src) {
    memset(dst, 0, sizeof(*dst));
    dst->tool = src->tool; dst->style = src->style; dst->step_num = src->step_num;
    if (src->pt_n > 0) {
        dst->pts = (HgPt *)malloc((size_t)src->pt_n * sizeof(HgPt));
        if (!dst->pts) return false;
        memcpy(dst->pts, src->pts, (size_t)src->pt_n * sizeof(HgPt));
        dst->pt_n = dst->pt_cap = src->pt_n;
    }
    if (src->text) {
        dst->text = se_wdup(src->text);
        if (!dst->text) { se_mark_free(dst); return false; }
    }
    return true;
}
static inline void se_undo_free(SeUndo *u) {
    for (int i = 0; i < u->mark_n; i++) se_mark_free(&u->marks[i]);
    free(u->marks); memset(u, 0, sizeof(*u));
}
static inline void se_init_defaults(SeState *st) {
    st->tool = SE_TOOL_ARROW; st->tool_pill = hg_at((double)SE_TOOL_ARROW);
    st->sel = -1; st->edit_text_idx = -1; st->zoom = 1.0f; st->zoom_is_100 = false;
    st->pan = (HgPt){ 0, 0 }; st->shot_scale = 1.0f; st->caret_on = true;
    for (int i = 0; i < SE_TOOL_COUNT; i++) st->styles[i] = se_style_def();
    st->styles[SE_TOOL_HIGHLIGHT].color = SE_HIGHLIGHTERS[0];
    st->styles[SE_TOOL_TEXT].size = 24;
    st->styles[SE_TOOL_TEXT].text = SE_TS_PILL;
    st->styles[SE_TOOL_STEP].size = 4;
}
static inline void se_clear_history(SeState *st) {
    for (int i = 0; i < st->undo_n; i++) se_undo_free(&st->undo[i]);
    for (int i = 0; i < st->redo_n; i++) se_undo_free(&st->redo[i]);
    st->undo_n = st->redo_n = 0;
}
static inline void se_state_reset(SeState *st) {
    hg_rel(&st->cached_bmp); st->cached_rt = NULL;
    se_redact_cache_clear(&st->redact_cache);
    for (int i = 0; i < st->mark_n; i++) se_mark_free(&st->marks[i]);
    free(st->marks); st->marks = NULL; st->mark_n = st->mark_cap = 0;
    if (st->has_draft) { se_mark_free(&st->draft); st->has_draft = false; }
    free(st->drag_pts); st->drag_pts = NULL; st->drag_pt_n = 0;
    se_clear_history(st);
    free(st->img.px); memset(&st->img, 0, sizeof(st->img));
    free(st->file_w); st->file_w = NULL;
    free(st->file_u8); st->file_u8 = NULL;
    memset(st, 0, sizeof(*st));
    se_init_defaults(st);
}
static inline bool se_add_mark(SeState *st, SeMark *m) {
    if (st->mark_n >= SE_MAX_MARKS) return false;
    if (st->mark_n >= st->mark_cap) {
        int nc = st->mark_cap ? st->mark_cap * 2 : 16;
        if (nc > SE_MAX_MARKS) nc = SE_MAX_MARKS;
        SeMark *nm = (SeMark *)realloc(st->marks, (size_t)nc * sizeof(SeMark));
        if (!nm) return false;
        st->marks = nm; st->mark_cap = nc;
    }
    st->marks[st->mark_n++] = *m;
    memset(m, 0, sizeof(*m));
    st->dirty = true;
    return true;
}
static inline int se_next_step_num(const SeState *st) {
    int mx = 0;
    for (int i = 0; i < st->mark_n; i++)
        if (st->marks[i].tool == SE_TOOL_STEP && st->marks[i].step_num > mx) mx = st->marks[i].step_num;
    return mx + 1;
}
static inline bool se_capture_undo(const SeState *st, SeUndo *out) {
    memset(out, 0, sizeof(*out));
    if (st->mark_n > 0) {
        out->marks = (SeMark *)calloc((size_t)st->mark_n, sizeof(SeMark));
        if (!out->marks) return false;
        for (int i = 0; i < st->mark_n; i++) {
            if (!se_mark_clone(&out->marks[i], &st->marks[i])) { out->mark_n = i; se_undo_free(out); return false; }
        }
        out->mark_n = st->mark_n;
    }
    out->has_crop = st->has_crop; out->crop = st->crop; out->sel = st->sel;
    out->frame_on = st->frame_on; out->frame_preset = st->frame_preset;
    return true;
}
static inline void se_push_undo(SeState *st) {
    SeUndo u;
    if (!se_capture_undo(st, &u)) return;
    if (st->undo_n >= SE_MAX_UNDO) {
        se_undo_free(&st->undo[0]);
        memmove(&st->undo[0], &st->undo[1], (size_t)(SE_MAX_UNDO - 1) * sizeof(SeUndo));
        st->undo_n = SE_MAX_UNDO - 1;
    }
    st->undo[st->undo_n++] = u;
    for (int i = 0; i < st->redo_n; i++) se_undo_free(&st->redo[i]);
    st->redo_n = 0;
}
static inline void se_restore_undo(SeState *st, SeUndo *u) {
    for (int i = 0; i < st->mark_n; i++) se_mark_free(&st->marks[i]);
    free(st->marks);
    st->marks = u->marks; st->mark_n = st->mark_cap = u->mark_n;
    st->has_crop = u->has_crop; st->crop = u->crop;
    st->frame_on = u->frame_on; st->frame_preset = u->frame_preset;
    st->sel = (u->sel >= 0 && u->sel < st->mark_n) ? u->sel : -1;
    st->popup = SE_POPUP_NONE; st->is_typing = false; st->edit_text_idx = -1; st->dirty = true;
    memset(u, 0, sizeof(*u));
}

// ---- Reparse-safe file read, WIC decode (with EXIF orientation), and full-res WIC export ----
static inline uint8_t *se_read_regular_file(const wchar_t *wpath, const uint8_t *u8, uint64_t u8_len, size_t *out_len) {
    if (!wpath || !wpath[0] || !out_len || hex_mac_win_is_reparse(u8, u8_len)) return NULL;
    size_t wl = wcslen(wpath);
    if (wpath[wl - 1u] == L'\\' || wpath[wl - 1u] == L'/') return NULL;
    HANDLE hf = CreateFileW(wpath, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                            NULL, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN, NULL);
    if (hf == INVALID_HANDLE_VALUE) return NULL;
    BY_HANDLE_FILE_INFORMATION fi;
    const DWORD bad = FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_DEVICE;
    if (GetFileType(hf) != FILE_TYPE_DISK || !GetFileInformationByHandle(hf, &fi) || (fi.dwFileAttributes & bad)) {
        CloseHandle(hf); return NULL;
    }
    uint64_t fsz = ((uint64_t)fi.nFileSizeHigh << 32) | (uint64_t)fi.nFileSizeLow;
    if (fsz == 0u || fsz > SE_MAX_FILE_BYTES) { CloseHandle(hf); return NULL; }
    uint8_t *buf = (uint8_t *)malloc((size_t)fsz);
    if (!buf) { CloseHandle(hf); return NULL; }
    size_t off = 0;
    while (off < (size_t)fsz) {
        DWORD n = 0, want = (DWORD)((size_t)fsz - off);
        if (!ReadFile(hf, buf + off, want, &n, NULL)) { free(buf); CloseHandle(hf); return NULL; }
        if (n == 0) break;
        off += n;
    }
    uint8_t extra = 0; DWORD en = 0;
    bool grew = ReadFile(hf, &extra, 1u, &en, NULL) && en > 0;
    CloseHandle(hf);
    if (grew || off == 0) { free(buf); return NULL; }
    *out_len = off;
    return buf;
}
static inline WICBitmapTransformOptions se_exif_xform(IWICBitmapFrameDecode *frm) {
    IWICMetadataQueryReader *qr = NULL;
    if (FAILED(IWICBitmapFrameDecode_GetMetadataQueryReader(frm, &qr)) || !qr) return WICBitmapTransformRotate0;
    PROPVARIANT pv; PropVariantInit(&pv);
    static const wchar_t *const q[2] = { L"/app1/ifd/{ushort=274}", L"/ifd/{ushort=274}" };
    USHORT o = 1;
    for (int i = 0; i < 2; i++) {
        if (SUCCEEDED(IWICMetadataQueryReader_GetMetadataByName(qr, q[i], &pv)) && pv.vt == VT_UI2) { o = pv.uiVal; PropVariantClear(&pv); break; }
        PropVariantClear(&pv);
    }
    SE_REL(qr);
    switch (o) {
        case 2: return WICBitmapTransformFlipHorizontal;
        case 3: return WICBitmapTransformRotate180;
        case 4: return WICBitmapTransformFlipVertical;
        case 5: return (WICBitmapTransformOptions)(WICBitmapTransformRotate90 | WICBitmapTransformFlipHorizontal);
        case 6: return WICBitmapTransformRotate90;
        case 7: return (WICBitmapTransformOptions)(WICBitmapTransformRotate270 | WICBitmapTransformFlipHorizontal);
        case 8: return WICBitmapTransformRotate270;
        default: return WICBitmapTransformRotate0;
    }
}
static inline bool se_load_image(const wchar_t *wpath, const uint8_t *u8, uint64_t u8_len, SeImage *out) {
    memset(out, 0, sizeof(*out));
    size_t flen = 0;
    uint8_t *raw = se_read_regular_file(wpath, u8, u8_len, &flen);
    if (!raw) return false;
    HRESULT co = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(co) && co != RPC_E_CHANGED_MODE) { free(raw); return false; }
    IWICImagingFactory *fac = NULL; IWICStream *stm = NULL; IWICBitmapDecoder *dec = NULL;
    IWICBitmapFrameDecode *frm = NULL; IWICFormatConverter *cv = NULL; IWICBitmapFlipRotator *rot = NULL;
    UINT w = 0, h = 0; double dx = 96.0, dy = 96.0; bool ok = false;
    if (FAILED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac)) ||
        FAILED(IWICImagingFactory_CreateStream(fac, &stm)) ||
        FAILED(IWICStream_InitializeFromMemory(stm, raw, (DWORD)flen)) ||
        FAILED(IWICImagingFactory_CreateDecoderFromStream(fac, (IStream *)stm, NULL, WICDecodeMetadataCacheOnDemand, &dec)) ||
        FAILED(IWICBitmapDecoder_GetFrame(dec, 0, &frm)) ||
        FAILED(IWICBitmapFrameDecode_GetSize(frm, &w, &h)) || !se_dims_valid(w, h)) goto done;
    (void)IWICBitmapFrameDecode_GetResolution(frm, &dx, &dy);
    if (FAILED(IWICImagingFactory_CreateFormatConverter(fac, &cv)) ||
        FAILED(IWICFormatConverter_Initialize(cv, (IWICBitmapSource *)frm, &GUID_WICPixelFormat32bppPBGRA,
                                              WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom))) goto done;
    IWICBitmapSource *src = (IWICBitmapSource *)cv;
    WICBitmapTransformOptions xf = se_exif_xform(frm);
    if (xf != WICBitmapTransformRotate0 && SUCCEEDED(IWICImagingFactory_CreateBitmapFlipRotator(fac, &rot)) &&
        SUCCEEDED(IWICBitmapFlipRotator_Initialize(rot, src, xf))) {
        src = (IWICBitmapSource *)rot;
        if (FAILED(IWICBitmapSource_GetSize(src, &w, &h)) || !se_dims_valid(w, h)) goto done;
    }
    size_t bytes = (size_t)w * (size_t)h * 4u;
    uint8_t *px = (bytes <= (size_t)UINT_MAX) ? (uint8_t *)malloc(bytes) : NULL;
    if (px && SUCCEEDED(IWICBitmapSource_CopyPixels(src, NULL, w * 4u, (UINT)bytes, px))) {
        *out = (SeImage){ px, w, h, (isfinite(dx) && dx >= 48.0 && dx <= 600.0) ? dx : 96.0 };
        ok = true;
    } else free(px);
done:
    SE_REL(rot); SE_REL(cv); SE_REL(frm); SE_REL(dec); SE_REL(stm); SE_REL(fac);
    if (co == S_OK || co == S_FALSE) CoUninitialize();
    free(raw);
    return ok;
}
static inline bool se_wic_rt_open(HgGfx *eg, IWICBitmap *wb) {
    memset(eg, 0, sizeof(*eg));
    if (FAILED(D2D1CreateFactory(0u, &k_hg_iid_d2d1, NULL, (void **)&eg->d2d)) ||
        FAILED(DWriteCreateFactory(0u, &k_hg_iid_dwrite, (IUnknown **)&eg->dw))) { hg_gfx_free(eg); return false; }
    HgCom *fc = NULL;
    (void)HG_CALL(eg->dw, 3, HRESULT, (HgCom *, HgCom **, BOOL))(eg->dw, &fc, FALSE);
    eg->ui_font = hg_has_font(fc, L"Segoe UI Variable Text") ? L"Segoe UI Variable Text" : L"Segoe UI";
    eg->icon_font = hg_has_font(fc, L"Segoe Fluent Icons") ? L"Segoe Fluent Icons" : L"Segoe MDL2 Assets";
    hg_rel(&fc);
    if (SUCCEEDED(HG_CALL(eg->dw, 16, HRESULT, (HgCom *, HgCom **))(eg->dw, &eg->tnum)) && eg->tnum)
        (void)HG_CALL(eg->tnum, 3, HRESULT, (HgCom *, HgFontFeat))(eg->tnum, (HgFontFeat){ 0x6d756e74u, 1u });
    HgStrokeProps sp = { 2u, 2u, 2u, 2u, 10.0f, 0u, 0.0f };
    (void)HG_CALL(eg->d2d, 11, HRESULT, (HgCom *, const HgStrokeProps *, const float *, UINT32, HgCom **))(eg->d2d, &sp, NULL, 0u, &eg->round_stroke);
    HgRtProps rp = { 1u, { 87u, 1u }, 96.0f, 96.0f, 0u, 0u }; // SOFTWARE, B8G8R8A8_UNORM, PREMUL
    if (FAILED(HG_CALL(eg->d2d, 13, HRESULT, (HgCom *, IWICBitmap *, const HgRtProps *, HgCom **))(eg->d2d, wb, &rp, &eg->rt))) {
        rp.type = 0u;
        if (FAILED(HG_CALL(eg->d2d, 13, HRESULT, (HgCom *, IWICBitmap *, const HgRtProps *, HgCom **))(eg->d2d, wb, &rp, &eg->rt))) {
            hg_gfx_free(eg); return false;
        }
    }
    HgColor w = { 1, 1, 1, 1 };
    if (FAILED(HG_CALL(eg->rt, 8, HRESULT, (HgCom *, const HgColor *, const void *, HgCom **))(eg->rt, &w, NULL, &eg->brush))) {
        hg_gfx_free(eg); return false;
    }
    return true;
}
static inline void se_wic_rt_begin(HgGfx *eg, const HgMat *m, bool clear) {
    HG_CALL(eg->rt, 48, void, (HgCom *))(eg->rt);
    hg_set_transform(eg, m);
    HG_CALL(eg->rt, 32, void, (HgCom *, UINT32))(eg->rt, 0u);
    HG_CALL(eg->rt, 34, void, (HgCom *, UINT32))(eg->rt, 2u);
    if (clear) { HgColor z = { 0, 0, 0, 0 }; HG_CALL(eg->rt, 47, void, (HgCom *, const HgColor *))(eg->rt, &z); }
    eg->in_draw = true;
}
static inline bool se_encode_bgra(IWICImagingFactory *fac, const uint8_t *bgra, uint32_t w, uint32_t h,
                                  bool jpeg, double dpi, uint8_t **out_buf, size_t *out_len) {
    IStream *stm = NULL; IWICBitmapEncoder *enc = NULL; IWICBitmapFrameEncode *frm = NULL;
    IPropertyBag2 *bag = NULL; IWICBitmap *wb = NULL; bool ok = false;
    size_t bytes = (size_t)w * (size_t)h * 4u;
    const GUID *ct = jpeg ? &GUID_ContainerFormatJpeg : &GUID_ContainerFormatPng;
    if (bytes > (size_t)UINT_MAX ||
        FAILED(CreateStreamOnHGlobal(NULL, TRUE, &stm)) ||
        FAILED(IWICImagingFactory_CreateEncoder(fac, ct, NULL, &enc)) ||
        FAILED(IWICBitmapEncoder_Initialize(enc, stm, WICBitmapEncoderNoCache)) ||
        FAILED(IWICBitmapEncoder_CreateNewFrame(enc, &frm, &bag))) goto done;
    if (jpeg && bag) {
        wchar_t nm[] = L"ImageQuality"; PROPBAG2 opt = { .pstrName = nm };
        VARIANT v; memset(&v, 0, sizeof(v)); v.vt = VT_R4; v.fltVal = 0.92f;
        (void)IPropertyBag2_Write(bag, 1, &opt, &v);
    }
    WICPixelFormatGUID fmt = jpeg ? GUID_WICPixelFormat24bppBGR : GUID_WICPixelFormat32bppBGRA;
    STATSTG stg = { 0 }; HGLOBAL hg = NULL;
    double rdpi = (isfinite(dpi) && dpi >= 48.0) ? dpi : 96.0;
    if (FAILED(IWICBitmapFrameEncode_Initialize(frm, bag)) ||
        FAILED(IWICBitmapFrameEncode_SetSize(frm, w, h)) ||
        FAILED(IWICBitmapFrameEncode_SetResolution(frm, rdpi, rdpi)) ||
        FAILED(IWICBitmapFrameEncode_SetPixelFormat(frm, &fmt)) ||
        FAILED(IWICImagingFactory_CreateBitmapFromMemory(fac, w, h, &GUID_WICPixelFormat32bppBGRA, w * 4u, (UINT)bytes, (BYTE *)bgra, &wb)) ||
        FAILED(IWICBitmapFrameEncode_WriteSource(frm, (IWICBitmapSource *)wb, NULL)) ||
        FAILED(IWICBitmapFrameEncode_Commit(frm)) || FAILED(IWICBitmapEncoder_Commit(enc)) ||
        FAILED(IStream_Stat(stm, &stg, STATFLAG_NONAME)) ||
        stg.cbSize.QuadPart == 0 || stg.cbSize.QuadPart > SE_MAX_ENC_BYTES ||
        FAILED(GetHGlobalFromStream(stm, &hg)) || !hg) goto done;
    size_t sz = (size_t)stg.cbSize.QuadPart;
    const void *p = GlobalLock(hg);
    if (p) { if ((*out_buf = (uint8_t *)malloc(sz))) { memcpy(*out_buf, p, sz); *out_len = sz; ok = true; } GlobalUnlock(hg); }
done:
    SE_REL(wb); SE_REL(bag); SE_REL(frm); SE_REL(enc); SE_REL(stm);
    return ok;
}
static inline bool se_export_flattened(const SeState *st, bool jpeg, uint8_t **out_enc, size_t *out_enc_len,
                                       uint8_t **out_bgra, uint32_t *out_w, uint32_t *out_h) {
    if (!st || !st->img.px || !se_dims_valid(st->img.w, st->img.h)) return false;
    if (out_enc) *out_enc = NULL;
    if (out_enc_len) *out_enc_len = 0;
    if (out_bgra) *out_bgra = NULL;
    uint32_t vx = 0, vy = 0, vw = 0, vh = 0;
    se_crop_rect_px(st, &vx, &vy, &vw, &vh);
    int pad = 0; float rad = 0.0f;
    se_frame_metrics((float)vw, (float)vh, st->frame_on, &pad, &rad);
    uint64_t ow64 = (uint64_t)vw + 2ull * (uint64_t)pad, oh64 = (uint64_t)vh + 2ull * (uint64_t)pad;
    if (ow64 > SE_MAX_DIM || oh64 > SE_MAX_DIM || !se_dims_valid((uint32_t)ow64, (uint32_t)oh64)) return false;
    uint32_t ow = (uint32_t)ow64, oh = (uint32_t)oh64;
    HRESULT co = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(co) && co != RPC_E_CHANGED_MODE) return false;
    IWICImagingFactory *fac = NULL; IWICBitmap *sb = NULL, *fb = NULL;
    uint8_t *shot_px = NULL, *bgra = NULL; HgGfx eg = { 0 }; bool ok = false;
    size_t vbytes = (size_t)vw * (size_t)vh * 4u, obytes = (size_t)ow * (size_t)oh * 4u;
    if (vbytes > (size_t)UINT_MAX || obytes > (size_t)UINT_MAX) goto done;
    shot_px = (uint8_t *)malloc(vbytes);
    if (!shot_px) goto done;
    for (uint32_t y = 0; y < vh; y++)
        memcpy(shot_px + (size_t)y * vw * 4u, st->img.px + ((size_t)(vy + y) * st->img.w + vx) * 4u, (size_t)vw * 4u);
    if (FAILED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac)) ||
        FAILED(IWICImagingFactory_CreateBitmapFromMemory(fac, vw, vh, &GUID_WICPixelFormat32bppPBGRA, vw * 4u, (UINT)vbytes, shot_px, &sb))) goto done;
    if (st->mark_n > 0) {
        if (!se_wic_rt_open(&eg, sb)) goto done;
        HgMat xm = { 1, 0, 0, 1, -(float)vx, -(float)vy };
        float sc = st->shot_scale > 0.0f ? st->shot_scale : 1.0f;
        se_wic_rt_begin(&eg, &xm, false);
        for (int i = 0; i < st->mark_n; i++) {
            const SeMark *m = &st->marks[i];
            if (m->tool == SE_TOOL_REDACT && (m->style.redaction == SE_REDACT_PIXELATE || m->style.redaction == SE_REDACT_SMOOTH) && i > 0) {
                if (!hg_gfx_end(&eg)) goto done;
                if (FAILED(IWICBitmap_CopyPixels(sb, NULL, vw * 4u, (UINT)vbytes, shot_px))) goto done;
                se_wic_rt_begin(&eg, &xm, false);
            }
            se_draw_mark(&eg, m, shot_px, (int)vx, (int)vy, (int)vw, (int)vh, 1.0f, sc);
        }
        if (!hg_gfx_end(&eg)) goto done;
        hg_gfx_free(&eg);
        if (FAILED(IWICBitmap_CopyPixels(sb, NULL, vw * 4u, (UINT)vbytes, shot_px))) goto done;
    }
    if (st->frame_on && pad > 0) {
        bgra = (uint8_t *)malloc(obytes);
        if (!bgra || FAILED(IWICImagingFactory_CreateBitmap(fac, ow, oh, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &fb)) ||
            !se_wic_rt_open(&eg, fb)) goto done;
        se_wic_rt_begin(&eg, &k_hg_ident, true);
        HgRect outer = hg_rc(0, 0, (float)ow, (float)oh), inner = hg_rc((float)pad, (float)pad, (float)vw, (float)vh);
        float fsc = fmaxf((float)pad / 48.0f, 0.7f);
        se_draw_backdrop(&eg, outer, inner, 0.0f, rad, fsc, st->frame_preset);
        HgCom *sbmp = se_bmp_create(&eg, shot_px, vw, vh);
        if (!sbmp) { (void)hg_gfx_end(&eg); goto done; }
        bool pushed = rad > 0.1f && hg_push_rrect_layer(&eg, inner, rad, 1.0f);
        if (!pushed) hg_push_clip(&eg, inner);
        hg_bmp_draw(&eg, sbmp, inner, 1.0f, 1u, NULL);
        if (pushed) hg_pop_layer(&eg); else hg_pop_clip(&eg);
        hg_rel(&sbmp);
        hg_stroke_rrect(&eg, hg_inset(inner, 0.5f, 0.5f), rad, 1.0f, hg_rgba(0xFFFFFFu, st->frame_preset == 3 ? 0.45f : 0.16f));
        if (!hg_gfx_end(&eg)) goto done;
        hg_gfx_free(&eg);
        if (FAILED(IWICBitmap_CopyPixels(fb, NULL, ow * 4u, (UINT)obytes, bgra))) goto done;
        free(shot_px); shot_px = NULL;
    } else {
        bgra = shot_px; shot_px = NULL;
    }
    // Convert premultiplied BGRA to straight BGRA (or composite over white for JPEG).
    size_t npx = (size_t)ow * (size_t)oh;
    for (size_t i = 0; i < npx; i++) {
        uint8_t *p = bgra + i * 4u; uint32_t a = p[3];
        if (a == 255u) continue;
        if (jpeg) {
            uint32_t ia = 255u - a;
            p[0] = (uint8_t)(p[0] + ia > 255u ? 255u : p[0] + ia);
            p[1] = (uint8_t)(p[1] + ia > 255u ? 255u : p[1] + ia);
            p[2] = (uint8_t)(p[2] + ia > 255u ? 255u : p[2] + ia);
            p[3] = 255u;
        } else if (a == 0u) {
            p[0] = p[1] = p[2] = 0u;
        } else {
            for (int c = 0; c < 3; c++) { uint32_t v = ((uint32_t)p[c] * 255u + a / 2u) / a; p[c] = (uint8_t)(v > 255u ? 255u : v); }
        }
    }
    ok = out_enc ? se_encode_bgra(fac, bgra, ow, oh, jpeg, st->img.dpi, out_enc, out_enc_len) : true;
    if (ok) {
        if (out_w) *out_w = ow;
        if (out_h) *out_h = oh;
        if (out_bgra) { *out_bgra = bgra; bgra = NULL; }
    }
done:
    hg_gfx_free(&eg); free(shot_px); free(bgra); SE_REL(fb); SE_REL(sb); SE_REL(fac);
    if (co == S_OK || co == S_FALSE) CoUninitialize();
    return ok;
}

// ---- Pure path, atomic write, and clipboard helpers ----
static inline bool se_ext_kind(const wchar_t *p, bool *out_jpeg) {
    if (!p) return false;
    const wchar_t *dot = wcsrchr(p, L'.'), *s1 = wcsrchr(p, L'\\'), *s2 = wcsrchr(p, L'/');
    const wchar_t *sl = (s1 && s2) ? (s1 > s2 ? s1 : s2) : (s1 ? s1 : s2);
    if (!dot || (sl && dot < sl)) return false;
    if (!_wcsicmp(dot, L".png")) { *out_jpeg = false; return true; }
    if (!_wcsicmp(dot, L".jpg") || !_wcsicmp(dot, L".jpeg")) { *out_jpeg = true; return true; }
    return false;
}
static inline const wchar_t *se_basename_w(const wchar_t *p) {
    if (!p) return L"Screenshot";
    const wchar_t *s1 = wcsrchr(p, L'\\'), *s2 = wcsrchr(p, L'/');
    const wchar_t *sl = (s1 && s2) ? (s1 > s2 ? s1 : s2) : (s1 ? s1 : s2);
    return (sl && sl[1]) ? sl + 1 : p;
}
static inline bool se_write_atomic(_Atomic uint32_t *seq_ctr, const wchar_t *dst_w,
                                   const uint8_t *dst_u8, uint64_t dst_len, const uint8_t *data, size_t len) {
    if (!dst_w || !dst_w[0] || !dst_u8 || !dst_len || !data || !len) return false;
    DWORD a = GetFileAttributesW(dst_w);
    if (a != INVALID_FILE_ATTRIBUTES && (a & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE))) return false;
    if (hex_mac_win_is_reparse(dst_u8, dst_len)) return false;
    size_t cap = wcslen(dst_w) + 64u;
    wchar_t *tw = (wchar_t *)malloc(cap * sizeof(wchar_t));
    if (!tw) return false;
    HANDLE fh = INVALID_HANDLE_VALUE;
    for (int i = 0; i < 16; i++) {
        uint32_t seq = atomic_fetch_add_explicit(seq_ctr, 1u, memory_order_relaxed);
        _snwprintf(tw, cap, L"%ls.%lu.%lu.%u.tmp", dst_w, (unsigned long)GetCurrentProcessId(), (unsigned long)GetCurrentThreadId(), (unsigned)seq);
        tw[cap - 1u] = 0;
        fh = CreateFileW(tw, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
        if (fh != INVALID_HANDLE_VALUE || GetLastError() != ERROR_FILE_EXISTS) break;
    }
    if (fh == INVALID_HANDLE_VALUE) { free(tw); return false; }
    bool wrote = true;
    for (size_t off = 0; off < len && wrote; ) {
        DWORD ch = (len - off > 0x4000000u) ? 0x4000000u : (DWORD)(len - off), n = 0;
        wrote = WriteFile(fh, data + off, ch, &n, NULL) && n > 0;
        off += n;
    }
    if (wrote) wrote = FlushFileBuffers(fh) != 0;
    CloseHandle(fh);
    bool ok = false;
    char *tu = wrote ? hx_wide_to_utf8(tw) : NULL;
    if (tu) {
        uint64_t tl = (uint64_t)strlen(tu);
        (void)hex_mac_win_chmod_private((const uint8_t *)tu, tl);
        ok = hex_mac_win_replace_file((const uint8_t *)tu, tl, dst_u8, dst_len, 0u) != 0u;
        free(tu);
    }
    if (!ok) DeleteFileW(tw);
    free(tw);
    return ok;
}
static inline bool se_clip_put(UINT fmt, const void *data, size_t len) {
    HGLOBAL hg = (fmt && data && len) ? GlobalAlloc(GMEM_MOVEABLE, len) : NULL;
    void *dst = hg ? GlobalLock(hg) : NULL;
    if (!dst) { if (hg) GlobalFree(hg); return false; }
    memcpy(dst, data, len); GlobalUnlock(hg);
    if (!SetClipboardData(fmt, hg)) { GlobalFree(hg); return false; }
    return true;
}
typedef struct { DWORD pFiles; POINT pt; BOOL fNC; BOOL fWide; } SeDropFiles;
_Static_assert(sizeof(SeDropFiles) == 20, "DROPFILES layout");
static inline bool se_put_clipboard_image(HWND owner, const uint8_t *png, size_t plen, const uint8_t *bgra,
                                          uint32_t w, uint32_t h, const wchar_t *clean_w, const char *clean_u8) {
    bool opened = false, ok = false;
    for (int i = 0; i < 20 && !(opened = (OpenClipboard(owner) != 0)); i++) Sleep(10);
    if (!opened) return false;
    if (!EmptyClipboard()) { CloseClipboard(); return false; }
    ok = se_clip_put(RegisterClipboardFormatW(L"PNG"), png, plen);
    if (bgra && se_dims_valid(w, h)) {
        size_t row = (size_t)w * 4u, pix = row * (size_t)h;
        HGLOBAL hg = (pix <= SE_MAX_ENC_BYTES) ? GlobalAlloc(GMEM_MOVEABLE, sizeof(BITMAPV5HEADER) + pix) : NULL;
        uint8_t *dst = hg ? (uint8_t *)GlobalLock(hg) : NULL;
        if (dst) {
            BITMAPV5HEADER hdr = { .bV5Size = sizeof(hdr), .bV5Width = (LONG)w, .bV5Height = (LONG)h,
                .bV5Planes = 1, .bV5BitCount = 32, .bV5Compression = BI_BITFIELDS, .bV5SizeImage = (DWORD)pix,
                .bV5RedMask = 0x00FF0000u, .bV5GreenMask = 0x0000FF00u, .bV5BlueMask = 0x000000FFu,
                .bV5AlphaMask = 0xFF000000u, .bV5CSType = LCS_sRGB, .bV5Intent = LCS_GM_IMAGES };
            memcpy(dst, &hdr, sizeof(hdr));
            for (uint32_t y = 0; y < h; y++) memcpy(dst + sizeof(hdr) + (size_t)(h - 1u - y) * row, bgra + (size_t)y * row, row);
            GlobalUnlock(hg);
            if (SetClipboardData(CF_DIBV5, hg)) ok = true; else GlobalFree(hg);
        } else if (hg) GlobalFree(hg);
    }
    // Attach CF_HDROP only when image data was placed and the file on disk matches the current (clean) image.
    if (ok && clean_w && clean_u8 && !hex_mac_win_is_reparse((const uint8_t *)clean_u8, (uint64_t)strlen(clean_u8))) {
        DWORD need = GetFullPathNameW(clean_w, 0, NULL, NULL);
        if (need > 0 && need < 32768u) {
            uint8_t *drop = (uint8_t *)calloc(1, sizeof(SeDropFiles) + ((size_t)need + 1u) * sizeof(wchar_t));
            if (drop) {
                *(SeDropFiles *)drop = (SeDropFiles){ .pFiles = (DWORD)sizeof(SeDropFiles), .fWide = TRUE };
                DWORD got = GetFullPathNameW(clean_w, need, (wchar_t *)(drop + sizeof(SeDropFiles)), NULL);
                if (got > 0 && got < need) (void)se_clip_put(CF_HDROP, drop, sizeof(SeDropFiles) + ((size_t)got + 2u) * sizeof(wchar_t));
                free(drop);
            }
        }
    }
    CloseClipboard();
    return ok;
}
static inline bool se_save_to(_Atomic uint32_t *seq_ctr, const SeState *st, const wchar_t *wpath, const char *u8) {
    bool jpeg = false;
    if (!wpath || !u8 || !se_ext_kind(wpath, &jpeg)) return false;
    uint8_t *enc = NULL; size_t elen = 0;
    if (!se_export_flattened(st, jpeg, &enc, &elen, NULL, NULL, NULL)) return false;
    bool ok = se_write_atomic(seq_ctr, wpath, (const uint8_t *)u8, (uint64_t)strlen(u8), enc, elen);
    free(enc);
    return ok;
}


static inline void se_commit_text_buf(SeState *st, bool save) {
    if (!st->is_typing) return;
    st->styles[SE_TOOL_TEXT] = st->typing_style;
    if (save) {
        const wchar_t *s = st->typing_buf;
        while (*s && iswspace(*s)) s++;
        size_t n = wcslen(s);
        while (n > 0 && iswspace(s[n - 1u])) n--;
        wchar_t *cp = n > 0 ? (wchar_t *)malloc((n + 1u) * sizeof(wchar_t)) : NULL;
        if (cp) {
            memcpy(cp, s, n * sizeof(wchar_t)); cp[n] = 0;
            se_push_undo(st);
            if (st->edit_text_idx >= 0 && st->edit_text_idx < st->mark_n && st->marks[st->edit_text_idx].tool == SE_TOOL_TEXT) {
                free(st->marks[st->edit_text_idx].text);
                st->marks[st->edit_text_idx].text = cp;
                st->marks[st->edit_text_idx].style = st->typing_style;
                st->dirty = true;
            } else {
                SeMark m;
                if (se_mark_init(&m, SE_TOOL_TEXT, st->typing_at, st->typing_style)) {
                    m.text = cp;
                    if (!se_add_mark(st, &m)) se_mark_free(&m);
                } else free(cp);
            }
        }
    }
    st->is_typing = false; st->edit_text_idx = -1; st->typing_buf[0] = 0; st->caret_pos = 0;
}
static inline void se_undo_push_stack(SeUndo *stk, int *n, SeUndo u) {
    if (*n >= SE_MAX_UNDO) {
        se_undo_free(&stk[0]);
        memmove(&stk[0], &stk[1], (size_t)(SE_MAX_UNDO - 1) * sizeof(SeUndo));
        (*n)--;
    }
    stk[(*n)++] = u;
}
static inline bool se_undo_step(SeState *st) {
    if (st->is_typing) { se_commit_text_buf(st, false); return true; }
    if (st->undo_n <= 0) return false;
    SeUndo cur;
    if (se_capture_undo(st, &cur)) se_undo_push_stack(st->redo, &st->redo_n, cur);
    SeUndo u = st->undo[--st->undo_n];
    se_restore_undo(st, &u);
    return true;
}
static inline bool se_redo_step(SeState *st) {
    if (st->redo_n <= 0) return false;
    SeUndo cur;
    if (se_capture_undo(st, &cur)) se_undo_push_stack(st->undo, &st->undo_n, cur);
    SeUndo u = st->redo[--st->redo_n];
    se_restore_undo(st, &u);
    return true;
}
static inline void se_delete_sel_core(SeState *st) {
    if (st->sel < 0 || st->sel >= st->mark_n) return;
    se_commit_text_buf(st, false);
    se_push_undo(st);
    se_mark_free(&st->marks[st->sel]);
    if (st->sel + 1 < st->mark_n)
        memmove(&st->marks[st->sel], &st->marks[st->sel + 1], (size_t)(st->mark_n - st->sel - 1) * sizeof(SeMark));
    st->mark_n--; st->sel = -1; st->dirty = true;
}
static inline void se_clear_all_core(SeState *st) {
    if (!st->mark_n && !st->has_crop) return;
    se_commit_text_buf(st, false); se_push_undo(st);
    for (int i = 0; i < st->mark_n; i++) se_mark_free(&st->marks[i]);
    st->mark_n = 0; st->has_crop = false; st->crop = (HgRect){ 0, 0, 0, 0 };
    st->sel = -1; st->popup = SE_POPUP_NONE; st->dirty = true;
}
static inline void se_zoom_apply(SeState *st, float factor, int mode) { // 0=mul, 1=fit, 2=100%
    if (mode == 1) { st->zoom = 1.0f; st->zoom_is_100 = false; st->pan = (HgPt){ 0, 0 }; return; }
    if (mode == 2) { st->zoom_is_100 = true; st->pan = (HgPt){ 0, 0 }; return; }
    if (st->zoom_is_100 && st->layout.base_fit > 1e-4f) {
        float dpi_sc = st->dpi >= 48.0f ? (st->dpi / 96.0f) : 1.0f;
        st->zoom = (1.0f / dpi_sc) / st->layout.base_fit;
        st->zoom_is_100 = false;
    }
    st->zoom = hg_clampf(st->zoom * factor, 0.25f, 6.0f);
    if (fabsf(st->zoom - 1.0f) < 0.03f) { st->zoom = 1.0f; st->pan = (HgPt){ 0, 0 }; }
}
static inline bool se_text_insert_char(SeState *st, wchar_t ch) {
    if (!st->is_typing || ch < 0x20 || ch == 0x7F) return false;
    int len = (int)wcslen(st->typing_buf);
    if (len + 1 >= SE_MAX_TEXT) return false;
    int cp = st->caret_pos < 0 ? 0 : (st->caret_pos > len ? len : st->caret_pos);
    memmove(&st->typing_buf[cp + 1], &st->typing_buf[cp], (size_t)(len - cp + 1) * sizeof(wchar_t));
    st->typing_buf[cp] = ch; st->caret_pos = cp + 1; st->caret_on = true;
    return true;
}
static inline bool se_text_nav_key(SeState *st, UINT vk) {
    int len = (int)wcslen(st->typing_buf);
    if (vk == VK_LEFT && st->caret_pos > 0) { st->caret_pos--; }
    else if (vk == VK_RIGHT && st->caret_pos < len) { st->caret_pos++; }
    else if (vk == VK_HOME) { st->caret_pos = 0; }
    else if (vk == VK_END) { st->caret_pos = len; }
    else if (vk == VK_BACK && st->caret_pos > 0) {
        memmove(&st->typing_buf[st->caret_pos - 1], &st->typing_buf[st->caret_pos], (size_t)(len - st->caret_pos + 1) * sizeof(wchar_t));
        st->caret_pos--;
    } else if (vk == VK_DELETE && st->caret_pos < len) {
        memmove(&st->typing_buf[st->caret_pos], &st->typing_buf[st->caret_pos + 1], (size_t)(len - st->caret_pos) * sizeof(wchar_t));
    } else return false;
    st->caret_on = true;
    return true;
}
static inline bool se_export_and_pin(_Atomic uint32_t *seq_ctr, const SeState *st) {
    wchar_t tdir[MAX_PATH], tp[MAX_PATH + 64];
    DWORD tl = GetTempPathW(MAX_PATH, tdir);
    GUID id;
    if (tl == 0 || tl >= MAX_PATH || FAILED(CoCreateGuid(&id))) return false;
    _snwprintf(tp, MAX_PATH + 64, L"%lshex-pin-%08lx%04x%04x%02x%02x%02x%02x%02x%02x%02x%02x.png", tdir,
               (unsigned long)id.Data1, id.Data2, id.Data3, id.Data4[0], id.Data4[1], id.Data4[2], id.Data4[3],
               id.Data4[4], id.Data4[5], id.Data4[6], id.Data4[7]);
    tp[MAX_PATH + 63] = 0;
    char *u8 = hx_wide_to_utf8(tp);
    uint8_t *png = NULL; size_t plen = 0;
    bool ok = u8 && se_export_flattened(st, false, &png, &plen, NULL, NULL, NULL) &&
              se_write_atomic(seq_ctr, tp, (const uint8_t *)u8, (uint64_t)strlen(u8), png, plen);
    free(png);
    if (ok && hex_mac_pin_open((const uint8_t *)u8, (uint64_t)strlen(u8)) == 0u) { DeleteFileW(tp); ok = false; }
    free(u8);
    return ok;
}
#endif // HEX_SHOT_EDITOR_IO_WIN_H
