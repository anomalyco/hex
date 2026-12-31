// Windows multi-format clipboard snapshot/restore, file/image write, and SendInput chords.
// Exports ONLY the 8 internal hex_mac_win_* leaf shims declared in win_util.h (win_paste.blood
// owns the 12 public hex_mac_* pasteboard symbols).
#include "win_util.h"
#include <objbase.h>
#include <wincodec.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define PB_OPEN_RETRIES     20u
#define PB_OPEN_SLEEP_MS    15u
#define PB_MAX_SNAP_BYTES   (16u * 1024u * 1024u)
#define PB_MAX_SNAP_HANDLES 64u
#define PB_MAX_TEXT_BYTES   (64u * 1024u * 1024u)
#define PB_MAX_IMAGE_BYTES  (64u * 1024u * 1024u)
#define PB_MAX_DIB_BYTES    (128u * 1024u * 1024u)
#define PB_MAX_IMAGE_DIM    16384u
#define PB_MAX_PATH_BYTES   32767u
#define PB_MOD_WAIT_MS      250u
#define PB_MOD_POLL_MS      5u
#define PB_RDP_SETTLE_MS    400u
#define PB_LCS_SRGB         0x73524742u
#define PB_LCS_GM_IMAGES    4u

typedef struct {
    UINT exclude_monitor, can_history, can_cloud, viewer_ignore;
    UINT png, fgd_w, fgd_a, file_contents, restore_token;
} PbFormats;

// Exact Win32 DROPFILES header (avoids <shlobj.h> emitting selectany CLSID_CUrlHistory GUIDs).
typedef struct { DWORD pFiles; POINT pt; BOOL fNC; BOOL fWide; } PbDropFiles;
_Static_assert(sizeof(PbDropFiles) == 20u, "DROPFILES must be 20 bytes");
_Static_assert(sizeof(GUID) == 16u, "GUID must be 16 bytes");

typedef struct { UINT fmt; size_t len; uint8_t *data; } PbEntry;
typedef struct PbSnap { uint64_t id; size_t count; PbEntry *entries; struct PbSnap *next; } PbSnap;
typedef struct { DWORD seq; GUID token; uint64_t gen; bool valid; } PbRestoreMark;

static INIT_ONCE     g_fmt_once = INIT_ONCE_STATIC_INIT;
static PbFormats     g_fmt;
static SRWLOCK       g_snap_lock = SRWLOCK_INIT;
static PbSnap       *g_snap_head = NULL;
static size_t        g_snap_count = 0u;
static uint64_t      g_snap_next_id = 1u;
// Sequence number + per-restore 128-bit GUID token for our most recent non-empty restore.
// Prevents a writer racing between CloseClipboard() and GetClipboardSequenceNumber() from
// inheriting our Win+V exclusion-marker exemption on back-to-back dictations.
static SRWLOCK       g_restore_lock = SRWLOCK_INIT;
static PbRestoreMark g_restore;

static uint64_t pb_restore_invalidate(void) {
    AcquireSRWLockExclusive(&g_restore_lock);
    g_restore.valid = false;
    g_restore.seq = 0u;
    memset(&g_restore.token, 0, sizeof(g_restore.token));
    uint64_t gen = ++g_restore.gen;
    ReleaseSRWLockExclusive(&g_restore_lock);
    return gen;
}

static BOOL CALLBACK pb_init_formats_cb(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once; (void)param; (void)ctx;
    g_fmt.exclude_monitor = RegisterClipboardFormatW(L"ExcludeClipboardContentFromMonitorProcessing");
    g_fmt.can_history     = RegisterClipboardFormatW(L"CanIncludeInClipboardHistory");
    g_fmt.can_cloud       = RegisterClipboardFormatW(L"CanUploadToCloudClipboard");
    g_fmt.viewer_ignore   = RegisterClipboardFormatW(L"Clipboard Viewer Ignore");
    g_fmt.png             = RegisterClipboardFormatW(L"PNG");
    g_fmt.fgd_w           = RegisterClipboardFormatW(L"FileGroupDescriptorW");
    g_fmt.fgd_a           = RegisterClipboardFormatW(L"FileGroupDescriptor");
    g_fmt.file_contents   = RegisterClipboardFormatW(L"FileContents");
    g_fmt.restore_token   = RegisterClipboardFormatW(L"BloodHex.RestoreToken");
    return TRUE;
}

static void pb_ensure_formats(void) { InitOnceExecuteOnce(&g_fmt_once, pb_init_formats_cb, NULL, NULL); }

static bool pb_open(void) {
    for (unsigned i = 0; i < PB_OPEN_RETRIES; i++) {
        if (OpenClipboard(NULL)) return true;
        if (i + 1u < PB_OPEN_RETRIES) Sleep(PB_OPEN_SLEEP_MS);
    }
    return false;
}

static bool pb_set_hglobal(UINT fmt, const void *data, size_t len) {
    if (fmt == 0u) return false;
    HGLOBAL h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, len > 0u ? len : 1u);
    if (!h) return false;
    if (len > 0u && data) {
        void *dst = GlobalLock(h);
        if (!dst) { GlobalFree(h); return false; }
        memcpy(dst, data, len);
        GlobalUnlock(h);
    }
    if (!SetClipboardData(fmt, h)) { GlobalFree(h); return false; }
    return true;
}

static bool pb_set_exclusion_markers(void) {
    pb_ensure_formats();
    DWORD zero = 0u;
    uint8_t marker = 0u;
    return pb_set_hglobal(g_fmt.exclude_monitor, &marker, sizeof(marker))
        && pb_set_hglobal(g_fmt.can_history, &zero, sizeof(zero))
        && pb_set_hglobal(g_fmt.can_cloud, &zero, sizeof(zero));
}

static bool pb_is_concealed_name(const wchar_t *name) {
    return _wcsicmp(name, L"Clipboard Viewer Ignore") == 0
        || _wcsicmp(name, L"org.nspasteboard.ConcealedType") == 0
        || _wcsicmp(name, L"x-kde-passwordManagerHint") == 0
        || _wcsnicmp(name, L"com.agilebits.onepassword", 25) == 0
        || _wcsnicmp(name, L"com.bitwarden.", 14) == 0
        || _wcsnicmp(name, L"org.keepass", 11) == 0
        || _wcsnicmp(name, L"KeePass", 7) == 0
        || _wcsnicmp(name, L"ProtectedKeePass", 16) == 0;
}

static bool pb_is_history_disabled_open(void) {
    if (!g_fmt.can_history || !IsClipboardFormatAvailable(g_fmt.can_history)) return false;
    HANDLE h = GetClipboardData(g_fmt.can_history);
    if (!h || GlobalSize(h) < sizeof(DWORD)) return true;
    const DWORD *val = (const DWORD *)GlobalLock(h);
    if (!val) return true;
    bool disabled = (*val == 0u);
    GlobalUnlock(h);
    return disabled;
}

static bool pb_is_own_restore_open(DWORD seq) {
    if (seq == 0u || !g_fmt.restore_token) return false;
    AcquireSRWLockShared(&g_restore_lock);
    bool valid = g_restore.valid && g_restore.seq == seq;
    GUID want = g_restore.token;
    ReleaseSRWLockShared(&g_restore_lock);
    if (!valid || !IsClipboardFormatAvailable(g_fmt.restore_token)) return false;
    HANDLE h = GetClipboardData(g_fmt.restore_token);
    if (!h || GlobalSize(h) != sizeof(GUID)) return false;
    const void *p = GlobalLock(h);
    if (!p) return false;
    bool match = memcmp(p, &want, sizeof(GUID)) == 0;
    GlobalUnlock(h);
    return match;
}

static bool pb_is_secret_open(void) {
    pb_ensure_formats();
    bool is_own_restore = pb_is_own_restore_open(GetClipboardSequenceNumber());
    if (g_fmt.viewer_ignore && IsClipboardFormatAvailable(g_fmt.viewer_ignore)) return true;
    if (!is_own_restore) {
        if (g_fmt.exclude_monitor && IsClipboardFormatAvailable(g_fmt.exclude_monitor)) return true;
        if (pb_is_history_disabled_open()) return true;
    }
    wchar_t name[256];
    for (UINT fmt = EnumClipboardFormats(0u); fmt != 0u; fmt = EnumClipboardFormats(fmt)) {
        if (fmt < 0xC000u) continue;
        if (GetClipboardFormatNameW(fmt, name, 256) > 0 && pb_is_concealed_name(name)) return true;
    }
    return false;
}

static bool pb_is_gdi_or_private(UINT fmt) {
    return fmt == CF_BITMAP || fmt == CF_PALETTE || fmt == CF_METAFILEPICT || fmt == CF_ENHMETAFILE
        || fmt == CF_DSPBITMAP || fmt == CF_DSPMETAFILEPICT || fmt == CF_DSPENHMETAFILE
        || fmt == CF_OWNERDISPLAY
        || (fmt >= CF_GDIOBJFIRST && fmt <= CF_GDIOBJLAST)
        || (fmt >= CF_PRIVATEFIRST && fmt <= CF_PRIVATELAST);
}

static bool pb_is_promise_format(UINT fmt, const wchar_t *name) {
    if ((g_fmt.fgd_w && fmt == g_fmt.fgd_w) || (g_fmt.fgd_a && fmt == g_fmt.fgd_a)
        || (g_fmt.file_contents && fmt == g_fmt.file_contents)) return true;
    return name[0] && (_wcsicmp(name, L"FileGroupDescriptorW") == 0
        || _wcsicmp(name, L"FileGroupDescriptor") == 0 || _wcsicmp(name, L"FileContents") == 0
        || _wcsnicmp(name, L"com.apple.pasteboard.promised-file", 34) == 0);
}

static bool pb_is_ole_or_marker(UINT fmt, const wchar_t *name) {
    if (fmt != 0u && (fmt == g_fmt.exclude_monitor || fmt == g_fmt.can_history
        || fmt == g_fmt.can_cloud || fmt == g_fmt.restore_token)) return true;
    return name[0] && (_wcsicmp(name, L"DataObject") == 0 || _wcsicmp(name, L"Ole Private Data") == 0
        || _wcsicmp(name, L"OleClipboardPersistOnFlush") == 0
        || _wcsicmp(name, L"BloodHex.RestoreToken") == 0);
}

static void pb_snap_free(PbSnap *s) {
    if (!s) return;
    for (size_t i = 0; i < s->count; i++) free(s->entries[i].data);
    free(s->entries);
    free(s);
}

static PbSnap *pb_snap_take(uint64_t handle) {
    if (handle == 0u) return NULL;
    AcquireSRWLockExclusive(&g_snap_lock);
    PbSnap **pp = &g_snap_head;
    while (*pp && (*pp)->id != handle) pp = &(*pp)->next;
    PbSnap *found = *pp;
    if (found) { *pp = found->next; found->next = NULL; g_snap_count--; }
    ReleaseSRWLockExclusive(&g_snap_lock);
    return found;
}

uint64_t hex_mac_win_pb_is_secret(void) {
    if (!pb_open()) return 1u;
    bool secret = pb_is_secret_open();
    CloseClipboard();
    return secret ? 1u : 0u;
}

uint64_t hex_mac_win_pb_read_text(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0u || !pb_open()) return 0u;
    uint64_t written = 0u;
    if (!pb_is_secret_open() && IsClipboardFormatAvailable(CF_UNICODETEXT)) {
        HANDLE h = GetClipboardData(CF_UNICODETEXT);
        size_t wcap = h ? (size_t)(GlobalSize(h) / sizeof(wchar_t)) : 0u;
        const wchar_t *wp = wcap > 0u ? (const wchar_t *)GlobalLock(h) : NULL;
        if (wp) {
            size_t wlen = wcsnlen(wp, wcap);
            if (wlen > 0u && wlen < wcap) {
                written = hx_wide_to_utf8_out(wp, out, out_cap);
            } else if (wlen > 0u && wlen <= (size_t)INT_MAX) {
                int need = WideCharToMultiByte(CP_UTF8, 0u, wp, (int)wlen, NULL, 0, NULL, NULL);
                char *tmp = need > 0 ? (char *)malloc((size_t)need) : NULL;
                if (tmp && WideCharToMultiByte(CP_UTF8, 0u, wp, (int)wlen, tmp, need, NULL, NULL) == need) {
                    written = hex_utf8_safe_prefix(tmp, (uint64_t)need, out_cap);
                    if (written > 0u) memcpy(out, tmp, (size_t)written);
                }
                free(tmp);
            }
            GlobalUnlock(h);
        }
    }
    CloseClipboard();
    return written;
}

uint64_t hex_mac_win_pb_write_text(const uint8_t *utf8, uint64_t len, uint64_t transient,
                                   uint64_t *out_seq, uint64_t seq_cap) {
    if ((!utf8 && len > 0u) || len > PB_MAX_TEXT_BYTES) return 0u;
    wchar_t *wide = hx_utf8_to_wide(utf8, len);
    if (!wide) return 0u;
    size_t wbytes = (wcslen(wide) + 1u) * sizeof(wchar_t);
    if (!pb_open()) { free(wide); return 0u; }

    (void)pb_restore_invalidate();
    bool ok = EmptyClipboard() != FALSE;
    if (ok) ok = pb_set_hglobal(CF_UNICODETEXT, wide, wbytes);
    if (ok && transient != 0u) ok = pb_set_exclusion_markers();
    if (!ok) EmptyClipboard();
    CloseClipboard();
    // Read after CloseClipboard: Win32 format synthesis bumps the sequence number on close.
    DWORD seq = ok ? GetClipboardSequenceNumber() : 0u;
    free(wide);
    if (ok && out_seq && seq_cap >= 1u) out_seq[0] = (uint64_t)seq;
    return ok ? 1u : 0u;
}

static bool pb_read_file_exact(HANDLE hf, size_t cap, uint8_t **out_buf, size_t *out_len) {
    uint8_t *buf = (uint8_t *)malloc(cap);
    if (!buf) return false;
    size_t off = 0u;
    for (;;) {
        uint8_t extra = 0u;
        DWORD want = off < cap ? (DWORD)(cap - off > (1u << 20) ? (1u << 20) : cap - off) : 1u;
        DWORD got = 0u;
        if (!ReadFile(hf, off < cap ? buf + off : &extra, want, &got, NULL)) { free(buf); return false; }
        if (got == 0u) break;
        if (off >= cap) { free(buf); return false; }
        off += (size_t)got;
    }
    if (off == 0u) { free(buf); return false; }
    *out_buf = buf;
    *out_len = off;
    return true;
}

static bool pb_decode_dibv5(const uint8_t *bytes, size_t len, uint8_t **out_dib, size_t *out_len) {
    if (!bytes || len == 0u || len > PB_MAX_IMAGE_BYTES) return false;
    HRESULT co_hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    bool co_uninit = (co_hr == S_OK || co_hr == S_FALSE);
    if (FAILED(co_hr) && co_hr != RPC_E_CHANGED_MODE) return false;

    IWICImagingFactory *fac = NULL;
    IWICStream *stm = NULL;
    IWICBitmapDecoder *dec = NULL;
    IWICBitmapFrameDecode *frm = NULL;
    IWICFormatConverter *cvt = NULL;
    uint8_t *dib = NULL, *row = NULL;
    bool ok = false;

    if (FAILED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
                                &IID_IWICImagingFactory, (void **)&fac))) goto done;
    if (FAILED(IWICImagingFactory_CreateStream(fac, &stm))) goto done;
    if (FAILED(IWICStream_InitializeFromMemory(stm, (BYTE *)(uintptr_t)bytes, (DWORD)len))) goto done;
    if (FAILED(IWICImagingFactory_CreateDecoderFromStream(fac, (IStream *)stm, NULL,
                                                          WICDecodeMetadataCacheOnDemand, &dec))) goto done;
    if (FAILED(IWICBitmapDecoder_GetFrame(dec, 0u, &frm))) goto done;

    UINT w = 0u, h = 0u;
    if (FAILED(IWICBitmapFrameDecode_GetSize(frm, &w, &h))) goto done;
    if (w == 0u || h == 0u || w > PB_MAX_IMAGE_DIM || h > PB_MAX_IMAGE_DIM) goto done;
    uint64_t stride64 = (uint64_t)w * 4u, img64 = stride64 * (uint64_t)h;
    if (img64 > PB_MAX_DIB_BYTES) goto done;

    if (FAILED(IWICImagingFactory_CreateFormatConverter(fac, &cvt))) goto done;
    if (FAILED(IWICFormatConverter_Initialize(cvt, (IWICBitmapSource *)frm, &GUID_WICPixelFormat32bppBGRA,
                                              WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom))) goto done;

    size_t stride = (size_t)stride64, img_sz = (size_t)img64, total = sizeof(BITMAPV5HEADER) + img_sz;
    dib = (uint8_t *)calloc(1u, total);
    row = (uint8_t *)malloc(stride);
    if (!dib || !row) goto done;

    // Bottom-up positive height 32-bit BGRA BI_BITFIELDS matches Rust Hex & Win32 consumers.
    *(BITMAPV5HEADER *)dib = (BITMAPV5HEADER){
        .bV5Size = (DWORD)sizeof(BITMAPV5HEADER), .bV5Width = (LONG)w, .bV5Height = (LONG)h,
        .bV5Planes = 1u, .bV5BitCount = 32u, .bV5Compression = BI_BITFIELDS, .bV5SizeImage = (DWORD)img_sz,
        .bV5RedMask = 0x00FF0000u, .bV5GreenMask = 0x0000FF00u, .bV5BlueMask = 0x000000FFu,
        .bV5AlphaMask = 0xFF000000u, .bV5CSType = PB_LCS_SRGB, .bV5Intent = PB_LCS_GM_IMAGES,
    };
    uint8_t *px = dib + sizeof(BITMAPV5HEADER);
    if (FAILED(IWICFormatConverter_CopyPixels(cvt, NULL, (UINT)stride, (UINT)img_sz, px))) goto done;
    for (UINT y = 0u; y < h / 2u; y++) {
        uint8_t *top = px + (size_t)y * stride, *bot = px + (size_t)(h - 1u - y) * stride;
        memcpy(row, top, stride); memcpy(top, bot, stride); memcpy(bot, row, stride);
    }
    *out_dib = dib; *out_len = total; dib = NULL; ok = true;

done:
    free(row); free(dib);
    if (cvt) IWICFormatConverter_Release(cvt);
    if (frm) IWICBitmapFrameDecode_Release(frm);
    if (dec) IWICBitmapDecoder_Release(dec);
    if (stm) IWICStream_Release(stm);
    if (fac) IWICImagingFactory_Release(fac);
    if (co_uninit) CoUninitialize();
    return ok;
}

uint64_t hex_mac_win_pb_write_file(const uint8_t *path, uint64_t len) {
    if (!path || len == 0u || len > PB_MAX_PATH_BYTES) return 0u;
    wchar_t *wpath = hx_utf8_to_wide(path, len);
    if (!wpath || !wpath[0]) { free(wpath); return 0u; }

    DWORD need = GetFullPathNameW(wpath, 0u, NULL, NULL);
    wchar_t *full = need > 0u ? (wchar_t *)malloc((size_t)need * sizeof(wchar_t)) : NULL;
    DWORD got = full ? GetFullPathNameW(wpath, need, full, NULL) : 0u;
    free(wpath);
    if (got == 0u || got >= need) { free(full); return 0u; }

    // FILE_FLAG_OPEN_REPARSE_POINT avoids following symlinks/junctions (TOCTOU-safe).
    HANDLE hf = CreateFileW(full, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                            NULL, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (hf == INVALID_HANDLE_VALUE) { free(full); return 0u; }

    BY_HANDLE_FILE_INFORMATION fi;
    const DWORD bad = FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_DEVICE;
    if (GetFileType(hf) != FILE_TYPE_DISK || !GetFileInformationByHandle(hf, &fi) || (fi.dwFileAttributes & bad)) {
        CloseHandle(hf); free(full); return 0u;
    }

    const wchar_t *dot = wcsrchr(full, L'.'), *slash = wcsrchr(full, L'\\');
    if (dot && slash && dot < slash) dot = NULL;
    bool is_png = dot && _wcsicmp(dot, L".png") == 0;
    bool is_jpg = dot && (_wcsicmp(dot, L".jpg") == 0 || _wcsicmp(dot, L".jpeg") == 0);
    uint64_t fsize = ((uint64_t)fi.nFileSizeHigh << 32) | (uint64_t)fi.nFileSizeLow;

    uint8_t *img = NULL, *dib = NULL;
    size_t img_len = 0u, dib_len = 0u;
    if ((is_png || is_jpg) && fsize > 0u && fsize <= PB_MAX_IMAGE_BYTES
        && pb_read_file_exact(hf, (size_t)fsize, &img, &img_len)) {
        (void)pb_decode_dibv5(img, img_len, &dib, &dib_len);
    }
    CloseHandle(hf);

    size_t plen = wcslen(full), drop_sz = sizeof(PbDropFiles) + (plen + 2u) * sizeof(wchar_t);
    uint8_t *drop = (uint8_t *)calloc(1u, drop_sz);
    if (!drop) { free(img); free(dib); free(full); return 0u; }
    ((PbDropFiles *)drop)->pFiles = (DWORD)sizeof(PbDropFiles);
    ((PbDropFiles *)drop)->fWide = TRUE;
    memcpy(drop + sizeof(PbDropFiles), full, plen * sizeof(wchar_t));
    free(full);

    pb_ensure_formats();
    bool ok = false;
    if (pb_open()) {
        (void)pb_restore_invalidate();
        ok = EmptyClipboard() != FALSE;
        if (ok) ok = pb_set_hglobal(CF_HDROP, drop, drop_sz);
        if (ok && is_png && img && g_fmt.png) (void)pb_set_hglobal(g_fmt.png, img, img_len);
        if (ok && dib) (void)pb_set_hglobal(CF_DIBV5, dib, dib_len);
        if (!ok) EmptyClipboard();
        CloseClipboard();
    }
    free(drop); free(img); free(dib);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_win_pb_snap_capture(void) {
    if (!pb_open()) return 0u;
    DWORD seq_before = GetClipboardSequenceNumber();
    if (pb_is_secret_open()) { CloseClipboard(); return 0u; }

    // Pre-scan promise formats before calling GetClipboardData on any earlier format.
    wchar_t name[256];
    for (UINT fmt = EnumClipboardFormats(0u); fmt != 0u; fmt = EnumClipboardFormats(fmt)) {
        if (fmt < 0xC000u) continue;
        name[0] = L'\0';
        GetClipboardFormatNameW(fmt, name, 256);
        if (pb_is_promise_format(fmt, name)) { CloseClipboard(); return 0u; }
    }

    int total_fmts = CountClipboardFormats();
    bool has_unicode = IsClipboardFormatAvailable(CF_UNICODETEXT) != FALSE;
    bool has_dibv5 = IsClipboardFormatAvailable(CF_DIBV5) != FALSE;
    PbSnap *snap = (PbSnap *)calloc(1u, sizeof(*snap));
    if (!snap) { CloseClipboard(); return 0u; }

    size_t cap = 0u, total_bytes = 0u;
    bool ok = true;
    for (UINT fmt = EnumClipboardFormats(0u); fmt != 0u; fmt = EnumClipboardFormats(fmt)) {
        if (pb_is_gdi_or_private(fmt)) continue;
        if (has_unicode && (fmt == CF_TEXT || fmt == CF_OEMTEXT)) continue;
        // Skip synthesized CF_DIB when CF_DIBV5 is present so screenshots do not double-count.
        if (has_dibv5 && fmt == CF_DIB) continue;
        name[0] = L'\0';
        if (fmt >= 0xC000u) GetClipboardFormatNameW(fmt, name, 256);
        if (pb_is_ole_or_marker(fmt, name)) continue;

        HANDLE h = GetClipboardData(fmt);
        if (!h) { if (IsClipboardFormatAvailable(fmt)) { ok = false; break; } continue; }
        SetLastError(0u);
        SIZE_T sz = GlobalSize(h);
        if ((sz == 0u && GetLastError() != 0u) || sz > PB_MAX_SNAP_BYTES - total_bytes) { ok = false; break; }

        uint8_t *copy = NULL;
        if (sz > 0u) {
            const void *src = GlobalLock(h);
            if (!src) { ok = false; break; }
            copy = (uint8_t *)malloc((size_t)sz);
            if (copy) memcpy(copy, src, (size_t)sz);
            GlobalUnlock(h);
            if (!copy) { ok = false; break; }
        }
        if (snap->count == cap) {
            size_t ncap = cap == 0u ? 8u : cap * 2u;
            PbEntry *ne = (PbEntry *)realloc(snap->entries, ncap * sizeof(PbEntry));
            if (!ne) { free(copy); ok = false; break; }
            snap->entries = ne; cap = ncap;
        }
        snap->entries[snap->count++] = (PbEntry){ .fmt = fmt, .len = (size_t)sz, .data = copy };
        total_bytes += (size_t)sz;
    }
    // Fail closed if a non-empty clipboard had only non-HGLOBAL formats (e.g. CF_ENHMETAFILE).
    if (ok && ((total_fmts > 0 && snap->count == 0u) || GetClipboardSequenceNumber() != seq_before)) ok = false;
    CloseClipboard();
    if (!ok) { pb_snap_free(snap); return 0u; }

    AcquireSRWLockExclusive(&g_snap_lock);
    uint64_t id = 0u;
    if (g_snap_count < PB_MAX_SNAP_HANDLES) {
        id = g_snap_next_id++;
        if (id == 0u) id = g_snap_next_id++;
        snap->id = id; snap->next = g_snap_head; g_snap_head = snap; g_snap_count++;
    }
    ReleaseSRWLockExclusive(&g_snap_lock);
    if (id == 0u) pb_snap_free(snap);
    return id;
}

uint64_t hex_mac_win_pb_snap_restore(uint64_t handle, uint64_t expected_seq) {
    PbSnap *snap = pb_snap_take(handle);
    if (!snap) return 0u;
    if ((expected_seq != 0u && (uint64_t)GetClipboardSequenceNumber() != expected_seq) || !pb_open()) {
        pb_snap_free(snap); return 0u;
    }
    if (expected_seq != 0u && (uint64_t)GetClipboardSequenceNumber() != expected_seq) {
        CloseClipboard(); pb_snap_free(snap); return 0u;
    }
    uint64_t rgen = pb_restore_invalidate();
    bool ok = EmptyClipboard() != FALSE;
    bool non_empty = snap->count > 0u;
    bool have_tok = false;
    GUID tok = {0};
    if (ok && non_empty) {
        for (size_t i = 0; i < snap->count; i++) {
            if (!pb_set_hglobal(snap->entries[i].fmt, snap->entries[i].data, snap->entries[i].len)) ok = false;
        }
        // Exclude restored payload from Win+V history and cloud sync to avoid duplicates.
        if (!pb_set_exclusion_markers()) ok = false;
        if (ok && g_fmt.restore_token && SUCCEEDED(CoCreateGuid(&tok))
            && pb_set_hglobal(g_fmt.restore_token, &tok, sizeof(tok))) {
            have_tok = true;
        }
    }
    CloseClipboard();
    if (ok && non_empty && have_tok) {
        DWORD seq = GetClipboardSequenceNumber();
        AcquireSRWLockExclusive(&g_restore_lock);
        if (g_restore.gen == rgen && seq != 0u) {
            g_restore.seq = seq;
            g_restore.token = tok;
            g_restore.valid = true;
        }
        ReleaseSRWLockExclusive(&g_restore_lock);
    }
    pb_snap_free(snap);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_win_pb_snap_drop(uint64_t handle) {
    PbSnap *snap = pb_snap_take(handle);
    if (!snap) return 0u;
    pb_snap_free(snap);
    return 1u;
}

static bool pb_proc_name_is(DWORD pid, const wchar_t *const *names, size_t n, bool on_err) {
    if (pid == 0u) return on_err;
    HANDLE hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!hp) return on_err;
    wchar_t buf[MAX_PATH];
    DWORD len = MAX_PATH;
    BOOL ok = QueryFullProcessImageNameW(hp, 0u, buf, &len);
    CloseHandle(hp);
    if (!ok || len == 0u) return on_err;
    const wchar_t *base = wcsrchr(buf, L'\\');
    base = base ? base + 1 : buf;
    for (size_t i = 0; i < n; i++) {
        if (_wcsicmp(base, names[i]) == 0) return true;
    }
    return false;
}

static bool pb_is_shell_target(HWND fg, DWORD pid) {
    static const wchar_t *const kShell[] = {
        L"Progman", L"WorkerW", L"Shell_TrayWnd", L"Shell_SecondaryTrayWnd", L"TopLevelWindowForOverflowXamlIsland",
    };
    static const wchar_t *const kExplorer[] = { L"explorer.exe" };
    wchar_t cls[128];
    if (GetClassNameW(fg, cls, 128) <= 0) return false;
    bool match = false;
    for (size_t i = 0; i < 5u; i++) { if (_wcsicmp(cls, kShell[i]) == 0) { match = true; break; } }
    if (!match || !pb_proc_name_is(pid, kExplorer, 1u, true)) return false;
    // Allow pasting while renaming a desktop icon or typing in a shell Edit/RichEdit control.
    GUITHREADINFO gti = { .cbSize = sizeof(gti) };
    if (GetGUIThreadInfo(0u, &gti) && gti.hwndFocus && GetClassNameW(gti.hwndFocus, cls, 128) > 0) {
        if (_wcsicmp(cls, L"Edit") == 0 || _wcsnicmp(cls, L"RichEdit", 8) == 0) return false;
    }
    return true;
}

static bool pb_key_down(int vk) { return ((uint16_t)GetAsyncKeyState(vk) & 0x8000u) != 0u; }

static bool pb_conflicting_mod_down(uint64_t kind, bool want_shift) {
    return pb_key_down(VK_MENU) || pb_key_down(VK_LWIN) || pb_key_down(VK_RWIN)
        || (!want_shift && pb_key_down(VK_SHIFT))
        || (kind == 2u && pb_key_down(VK_CONTROL));
}

static WORD pb_resolve_char_vk(wchar_t ch, WORD fallback, HKL hkl) {
    SHORT r = VkKeyScanExW(ch, hkl);
    if (r == -1) return fallback;
    BYTE vk = (BYTE)(r & 0xFF), mods = (BYTE)((r >> 8) & 0xFF);
    return (vk == 0u || vk == 0xFFu || mods != 0u) ? fallback : (WORD)vk;
}

static bool pb_is_extended_vk(WORD vk) {
    switch (vk) {
        case VK_RCONTROL: case VK_RMENU:  case VK_LWIN:  case VK_RWIN:
        case VK_INSERT:   case VK_DELETE: case VK_HOME:  case VK_END:
        case VK_PRIOR:    case VK_NEXT:   case VK_LEFT:  case VK_RIGHT:
        case VK_UP:       case VK_DOWN:   case VK_DIVIDE: case VK_NUMLOCK:
            return true;
        default: return false;
    }
}

static INPUT pb_make_key(WORD vk, HKL hkl, bool up) {
    INPUT in = { .type = INPUT_KEYBOARD };
    in.ki.wVk = vk;
    // Always populate wScan on the foreground HKL (prevents literal ^V in VS Code terminal).
    in.ki.wScan = (WORD)MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC, hkl);
    in.ki.dwFlags = (up ? KEYEVENTF_KEYUP : 0u) | (pb_is_extended_vk(vk) ? KEYEVENTF_EXTENDEDKEY : 0u);
    in.ki.dwExtraInfo = (ULONG_PTR)HEX_SYNTHETIC_EVENT_TAG;
    return in;
}

static bool pb_target_ok(HWND fg, DWORD *out_tid, DWORD *out_pid) {
    if (!fg || hx_win_is_elevated_hwnd(fg)) return false;
    DWORD pid = 0u, tid = GetWindowThreadProcessId(fg, &pid);
    // Block paste, undo, and Return on bare Explorer shell (desktop/taskbar) unless editing text.
    if (pb_is_shell_target(fg, pid)) return false;
    *out_tid = tid; *out_pid = pid;
    return true;
}

uint64_t hex_mac_win_send_chord(uint64_t kind, uint64_t shift) {
    if (kind > 2u) return 0u;
    HWND fg0 = GetForegroundWindow();
    DWORD fg_tid = 0u, pid0 = 0u;
    if (!pb_target_ok(fg0, &fg_tid, &pid0)) return 0u;
    DWORD seq0 = (kind == 0u) ? GetClipboardSequenceNumber() : 0u;

    bool slept = false;
    static const wchar_t *const kRdp[] = { L"mstsc.exe", L"msrdc.exe" };
    if (kind == 0u && pb_proc_name_is(pid0, kRdp, 2u, false)) {
        Sleep(PB_RDP_SETTLE_MS); // Remote Desktop syncs clipboard asynchronously.
        slept = true;
    }
    bool want_shift = (kind == 0u && shift != 0u);
    for (unsigned w = 0u; w < PB_MOD_WAIT_MS && pb_conflicting_mod_down(kind, want_shift); w += PB_MOD_POLL_MS) {
        Sleep(PB_MOD_POLL_MS);
        slept = true;
    }
    if (slept) {
        HWND fg1 = GetForegroundWindow();
        DWORD pid1 = 0u;
        if (fg1 != fg0 || !pb_target_ok(fg1, &fg_tid, &pid1) || pid1 != pid0) return 0u;
        if (kind == 0u && GetClipboardSequenceNumber() != seq0) return 0u;
    }

    HKL hkl = GetKeyboardLayout(fg_tid);
    WORD vk = kind == 0u ? pb_resolve_char_vk(L'v', (WORD)'V', hkl)
            : kind == 1u ? pb_resolve_char_vk(L'z', (WORD)'Z', hkl) : (WORD)VK_RETURN;
    // Never synthesize release of a modifier the user is physically holding.
    bool press_ctrl  = (kind == 0u || kind == 1u) && !pb_key_down(VK_CONTROL);
    bool press_shift = want_shift && !pb_key_down(VK_SHIFT);

    INPUT seq[6];
    UINT n = 0u;
    if (press_ctrl)  seq[n++] = pb_make_key(VK_LCONTROL, hkl, false);
    if (press_shift) seq[n++] = pb_make_key(VK_LSHIFT, hkl, false);
    seq[n++] = pb_make_key(vk, hkl, false);
    seq[n++] = pb_make_key(vk, hkl, true);
    if (press_shift) seq[n++] = pb_make_key(VK_LSHIFT, hkl, true);
    if (press_ctrl)  seq[n++] = pb_make_key(VK_LCONTROL, hkl, true);

    UINT sent = SendInput(n, seq, (int)sizeof(INPUT));
    if (sent == n) return 1u;

    // Release only keys we actually pushed down and have not yet released.
    bool dc = false, ds = false, dk = false;
    for (UINT i = 0u; i < sent && i < n; i++) {
        bool up = (seq[i].ki.dwFlags & KEYEVENTF_KEYUP) != 0u;
        if (seq[i].ki.wVk == VK_LCONTROL) dc = !up;
        else if (seq[i].ki.wVk == VK_LSHIFT) ds = !up;
        else if (seq[i].ki.wVk == vk) dk = !up;
    }
    INPUT rel[3];
    UINT rn = 0u;
    if (dk) rel[rn++] = pb_make_key(vk, hkl, true);
    if (ds) rel[rn++] = pb_make_key(VK_LSHIFT, hkl, true);
    if (dc) rel[rn++] = pb_make_key(VK_LCONTROL, hkl, true);
    if (rn > 0u) (void)SendInput(rn, rel, (int)sizeof(INPUT));
    return 0u;
}
