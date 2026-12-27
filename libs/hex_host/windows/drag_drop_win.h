// Minimal header-only C11 OLE DoDragDrop helper for dragging a single file (CF_HDROP).
// Uses local static GUIDs (never INITGUID) and avoids <shlobj.h> to keep builds fast and clean.
#ifndef HEX_DRAG_DROP_WIN_H
#define HEX_DRAG_DROP_WIN_H

#include "win_util.h"
#include <ole2.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

typedef struct { DWORD pFiles; POINT pt; BOOL fNC; BOOL fWide; } HxDdDropFiles;
_Static_assert(sizeof(HxDdDropFiles) == 20, "DROPFILES ABI");

static const GUID k_hx_dd_iunk  = { 0x00000000, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 } };
static const GUID k_hx_dd_idata = { 0x0000010E, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 } };
static const GUID k_hx_dd_isrc  = { 0x00000121, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 } };
static const GUID k_hx_dd_ienum = { 0x00000103, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 } };

static inline HGLOBAL hx_dd_make_hdrop(const wchar_t *path) {
    if (!path || !path[0]) return NULL;
    size_t n = wcslen(path);
    if (n > 32760u) return NULL;
    size_t bytes = sizeof(HxDdDropFiles) + (n + 2u) * sizeof(wchar_t);
    HGLOBAL hg = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes);
    if (!hg) return NULL;
    uint8_t *p = (uint8_t *)GlobalLock(hg);
    if (!p) { GlobalFree(hg); return NULL; }
    HxDdDropFiles df = { (DWORD)sizeof(HxDdDropFiles), { 0, 0 }, FALSE, TRUE };
    memcpy(p, &df, sizeof(df));
    memcpy(p + sizeof(df), path, n * sizeof(wchar_t));
    GlobalUnlock(hg);
    return hg;
}

// ---- Single-entry IEnumFORMATETC (CF_HDROP) ----
typedef struct { IEnumFORMATETC iface; LONG refs; ULONG idx; } HxDdEnum;
static inline IEnumFORMATETC *hx_dd_enum_new(ULONG idx);

static HRESULT STDMETHODCALLTYPE hx_dd_en_qi(IEnumFORMATETC *tp, REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    if (IsEqualGUID(riid, &k_hx_dd_iunk) || IsEqualGUID(riid, &k_hx_dd_ienum)) {
        *ppv = tp; InterlockedIncrement(&((HxDdEnum *)tp)->refs); return S_OK;
    }
    *ppv = NULL; return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE hx_dd_en_add(IEnumFORMATETC *tp) { return (ULONG)InterlockedIncrement(&((HxDdEnum *)tp)->refs); }
static ULONG STDMETHODCALLTYPE hx_dd_en_rel(IEnumFORMATETC *tp) {
    LONG r = InterlockedDecrement(&((HxDdEnum *)tp)->refs);
    if (r == 0) free(tp);
    return (ULONG)r;
}
static HRESULT STDMETHODCALLTYPE hx_dd_en_next(IEnumFORMATETC *tp, ULONG celt, FORMATETC *rgelt, ULONG *fetched) {
    HxDdEnum *e = (HxDdEnum *)tp;
    if (fetched) *fetched = 0;
    if (celt == 0) return S_OK;
    if (!rgelt || (celt > 1 && !fetched)) return E_INVALIDARG;
    if (e->idx >= 1u) return S_FALSE;
    rgelt[0] = (FORMATETC){ CF_HDROP, NULL, DVASPECT_CONTENT, -1, TYMED_HGLOBAL };
    e->idx = 1u;
    if (fetched) *fetched = 1u;
    return celt == 1u ? S_OK : S_FALSE;
}
static HRESULT STDMETHODCALLTYPE hx_dd_en_skip(IEnumFORMATETC *tp, ULONG celt) {
    HxDdEnum *e = (HxDdEnum *)tp;
    if (celt == 0) return S_OK;
    if (e->idx >= 1u || celt > 1u - e->idx) { e->idx = 1u; return S_FALSE; }
    e->idx += celt; return S_OK;
}
static HRESULT STDMETHODCALLTYPE hx_dd_en_reset(IEnumFORMATETC *tp) { ((HxDdEnum *)tp)->idx = 0; return S_OK; }
static HRESULT STDMETHODCALLTYPE hx_dd_en_clone(IEnumFORMATETC *tp, IEnumFORMATETC **out) {
    if (!out) return E_POINTER;
    *out = hx_dd_enum_new(((HxDdEnum *)tp)->idx);
    return *out ? S_OK : E_OUTOFMEMORY;
}
static CONST_VTBL IEnumFORMATETCVtbl k_hx_dd_en_vt = {
    hx_dd_en_qi, hx_dd_en_add, hx_dd_en_rel, hx_dd_en_next, hx_dd_en_skip, hx_dd_en_reset, hx_dd_en_clone
};
static inline IEnumFORMATETC *hx_dd_enum_new(ULONG idx) {
    HxDdEnum *e = (HxDdEnum *)calloc(1, sizeof(*e));
    if (!e) return NULL;
    e->iface.lpVtbl = &k_hx_dd_en_vt; e->refs = 1; e->idx = idx;
    return &e->iface;
}

// ---- Single-file IDataObject (CF_HDROP) ----
typedef struct { IDataObject iface; LONG refs; wchar_t *path; } HxDdData;

static HRESULT hx_dd_check_fmt(const FORMATETC *f) {
    if (!f) return E_INVALIDARG;
    if (f->cfFormat != CF_HDROP) return DV_E_FORMATETC;
    if (f->dwAspect != DVASPECT_CONTENT) return DV_E_DVASPECT;
    if (f->lindex != -1) return DV_E_LINDEX;
    if (!(f->tymed & TYMED_HGLOBAL)) return DV_E_TYMED;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE hx_dd_do_qi(IDataObject *tp, REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    if (IsEqualGUID(riid, &k_hx_dd_iunk) || IsEqualGUID(riid, &k_hx_dd_idata)) {
        *ppv = tp; InterlockedIncrement(&((HxDdData *)tp)->refs); return S_OK;
    }
    *ppv = NULL; return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE hx_dd_do_add(IDataObject *tp) { return (ULONG)InterlockedIncrement(&((HxDdData *)tp)->refs); }
static ULONG STDMETHODCALLTYPE hx_dd_do_rel(IDataObject *tp) {
    HxDdData *d = (HxDdData *)tp;
    LONG r = InterlockedDecrement(&d->refs);
    if (r == 0) { free(d->path); free(d); }
    return (ULONG)r;
}
static HRESULT STDMETHODCALLTYPE hx_dd_do_get(IDataObject *tp, FORMATETC *fe, STGMEDIUM *med) {
    if (!med) return E_POINTER;
    memset(med, 0, sizeof(*med));
    HRESULT hr = hx_dd_check_fmt(fe);
    if (FAILED(hr)) return hr;
    HGLOBAL hg = hx_dd_make_hdrop(((HxDdData *)tp)->path);
    if (!hg) return STG_E_MEDIUMFULL;
    med->tymed = TYMED_HGLOBAL; med->hGlobal = hg; med->pUnkForRelease = NULL;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE hx_dd_do_get_here(IDataObject *tp, FORMATETC *fe, STGMEDIUM *med) {
    (void)tp; (void)fe; (void)med; return DATA_E_FORMATETC;
}
static HRESULT STDMETHODCALLTYPE hx_dd_do_query(IDataObject *tp, FORMATETC *fe) { (void)tp; return hx_dd_check_fmt(fe); }
static HRESULT STDMETHODCALLTYPE hx_dd_do_canon(IDataObject *tp, FORMATETC *in, FORMATETC *out) {
    (void)tp; (void)in; if (out) out->ptd = NULL; return E_NOTIMPL;
}
static HRESULT STDMETHODCALLTYPE hx_dd_do_set(IDataObject *tp, FORMATETC *fe, STGMEDIUM *med, BOOL rel) {
    (void)tp; (void)fe; (void)med; (void)rel; return E_NOTIMPL;
}
static HRESULT STDMETHODCALLTYPE hx_dd_do_enum(IDataObject *tp, DWORD dir, IEnumFORMATETC **out) {
    (void)tp;
    if (!out) return E_POINTER;
    *out = NULL;
    if (dir != DATADIR_GET) return E_NOTIMPL;
    *out = hx_dd_enum_new(0);
    return *out ? S_OK : E_OUTOFMEMORY;
}
static HRESULT STDMETHODCALLTYPE hx_dd_do_adv(IDataObject *tp, FORMATETC *f, DWORD a, IAdviseSink *s, DWORD *c) {
    (void)tp; (void)f; (void)a; (void)s; (void)c; return OLE_E_ADVISENOTSUPPORTED;
}
static HRESULT STDMETHODCALLTYPE hx_dd_do_unadv(IDataObject *tp, DWORD c) { (void)tp; (void)c; return OLE_E_ADVISENOTSUPPORTED; }
static HRESULT STDMETHODCALLTYPE hx_dd_do_eadv(IDataObject *tp, IEnumSTATDATA **e) { (void)tp; (void)e; return OLE_E_ADVISENOTSUPPORTED; }
static CONST_VTBL IDataObjectVtbl k_hx_dd_do_vt = {
    hx_dd_do_qi, hx_dd_do_add, hx_dd_do_rel, hx_dd_do_get, hx_dd_do_get_here, hx_dd_do_query,
    hx_dd_do_canon, hx_dd_do_set, hx_dd_do_enum, hx_dd_do_adv, hx_dd_do_unadv, hx_dd_do_eadv
};
static inline IDataObject *hx_dd_create_data_object(const wchar_t *path) {
    if (!path || !path[0]) return NULL;
    size_t n = wcslen(path);
    if (n > 32760u) return NULL;
    HxDdData *d = (HxDdData *)calloc(1, sizeof(*d));
    if (!d) return NULL;
    d->path = (wchar_t *)malloc((n + 1u) * sizeof(wchar_t));
    if (!d->path) { free(d); return NULL; }
    memcpy(d->path, path, (n + 1u) * sizeof(wchar_t));
    d->iface.lpVtbl = &k_hx_dd_do_vt; d->refs = 1;
    return &d->iface;
}

// ---- Minimal IDropSource ----
typedef struct { IDropSource iface; LONG refs; } HxDdSrc;
static HRESULT STDMETHODCALLTYPE hx_dd_ds_qi(IDropSource *tp, REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    if (IsEqualGUID(riid, &k_hx_dd_iunk) || IsEqualGUID(riid, &k_hx_dd_isrc)) {
        *ppv = tp; InterlockedIncrement(&((HxDdSrc *)tp)->refs); return S_OK;
    }
    *ppv = NULL; return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE hx_dd_ds_add(IDropSource *tp) { return (ULONG)InterlockedIncrement(&((HxDdSrc *)tp)->refs); }
static ULONG STDMETHODCALLTYPE hx_dd_ds_rel(IDropSource *tp) {
    LONG r = InterlockedDecrement(&((HxDdSrc *)tp)->refs);
    if (r == 0) free(tp);
    return (ULONG)r;
}
static HRESULT STDMETHODCALLTYPE hx_dd_ds_cont(IDropSource *tp, BOOL esc, DWORD ks) {
    (void)tp;
    if (esc) return DRAGDROP_S_CANCEL;
    if (!(ks & MK_LBUTTON)) return DRAGDROP_S_DROP;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE hx_dd_ds_fb(IDropSource *tp, DWORD eff) { (void)tp; (void)eff; return DRAGDROP_S_USEDEFAULTCURSORS; }
static CONST_VTBL IDropSourceVtbl k_hx_dd_ds_vt = {
    hx_dd_ds_qi, hx_dd_ds_add, hx_dd_ds_rel, hx_dd_ds_cont, hx_dd_ds_fb
};
static inline IDropSource *hx_dd_create_drop_source(void) {
    HxDdSrc *s = (HxDdSrc *)calloc(1, sizeof(*s));
    if (!s) return NULL;
    s->iface.lpVtbl = &k_hx_dd_ds_vt; s->refs = 1;
    return &s->iface;
}

// Runs a synchronous OLE CF_HDROP drag on an STA thread. Safe when OLE is already initialized;
// returns false cleanly on MTA threads (RPC_E_CHANGED_MODE) or missing/directory paths.
static inline bool hx_dd_drag_file(const wchar_t *path, DWORD *out_effect) {
    if (out_effect) *out_effect = DROPEFFECT_NONE;
    if (!path || !path[0]) return false;
    DWORD attr = GetFileAttributesW(path);
    if (attr == INVALID_FILE_ATTRIBUTES || (attr & FILE_ATTRIBUTE_DIRECTORY)) return false;
    HRESULT ohr = OleInitialize(NULL);
    if (ohr != S_OK && ohr != S_FALSE) return false;
    IDataObject *obj = hx_dd_create_data_object(path);
    IDropSource *src = hx_dd_create_drop_source();
    DWORD eff = DROPEFFECT_NONE;
    HRESULT hr = E_OUTOFMEMORY;
    if (obj && src) hr = DoDragDrop(obj, src, DROPEFFECT_COPY | DROPEFFECT_MOVE, &eff);
    if (src) IDropSource_Release(src);
    if (obj) IDataObject_Release(obj);
    OleUninitialize();
    if (out_effect) *out_effect = eff;
    return hr == DRAGDROP_S_DROP;
}

#endif
