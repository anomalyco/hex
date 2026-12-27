// Windows Media Foundation audio decode (16 kHz mono PCM16 WAV), video frame
// extraction (RGB32 + WIC PNG), and OLE IDropTarget companion file-drop bridge.
// Mirrors file_drop_mac.m, meeting_mac.m (decode), and annot_media_mac.m (extract_frame).

#include "win_util.h"
#include <ole2.h>
#include <shellapi.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mftransform.h>
#include <mferror.h>
#include <wmcodecdsp.h>
#include <wincodec.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

// Local GUIDs (never INITGUID) to avoid duplicate-symbol collisions.
static const GUID kMed_GUID_NULL    = {0x00000000, 0x0000, 0x0000, {0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00}};
static const GUID kMed_IID_IUnknown = {0x00000000, 0x0000, 0x0000, {0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46}};
static const GUID kMed_IID_DropTgt  = {0x00000122, 0x0000, 0x0000, {0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46}};
static const GUID kMed_MT_Audio     = {0x73647561, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}};
static const GUID kMed_MT_Video     = {0x73646976, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}};
static const GUID kMed_Fmt_PCM      = {0x00000001, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}};
static const GUID kMed_Fmt_Float    = {0x00000003, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}};
static const GUID kMed_Fmt_RGB32    = {0x00000016, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}};
static const GUID kMed_K_Major      = {0x48eba18e, 0xf8c9, 0x4687, {0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f}};
static const GUID kMed_K_Sub        = {0xf7e34c9a, 0x42e8, 0x4714, {0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5}};
static const GUID kMed_K_Ch         = {0x37e48bf5, 0x645e, 0x4c5b, {0x89, 0xde, 0xad, 0xa9, 0xe2, 0x9b, 0x69, 0x6a}};
static const GUID kMed_K_Rate       = {0x5faeeae7, 0x0290, 0x4c31, {0x9e, 0x8a, 0xc5, 0x34, 0xf6, 0x8d, 0x9d, 0xba}};
static const GUID kMed_K_Bits       = {0xf2deb57f, 0x40fa, 0x4764, {0xaa, 0x33, 0xed, 0x4f, 0x2d, 0x1f, 0xf6, 0x69}};
static const GUID kMed_K_Align      = {0x322de230, 0x9eeb, 0x43bd, {0xab, 0x7a, 0xff, 0x41, 0x22, 0x51, 0x54, 0x1d}};
static const GUID kMed_K_AvgBps     = {0x1aab75c8, 0xcfef, 0x451c, {0xab, 0x95, 0xac, 0x03, 0x4b, 0x8e, 0x17, 0x31}};
static const GUID kMed_K_FrameSz    = {0x1652c33d, 0xd6b2, 0x4012, {0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d}};
static const GUID kMed_K_Stride     = {0x644b4e48, 0x1e02, 0x4516, {0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6}};
static const GUID kMed_K_Duration   = {0x6c990d33, 0xbb8e, 0x477a, {0x85, 0x98, 0x0d, 0x5d, 0x96, 0xfc, 0xd8, 0x8a}};
static const GUID kMed_K_VidProc    = {0xfb394f3d, 0xccf1, 0x42ee, {0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d}};
static const GUID kMed_CLSID_Resamp = {0xf447b69e, 0x1884, 0x4a7e, {0x80, 0x55, 0x34, 0x6f, 0x74, 0xd6, 0xed, 0xb3}};
static const GUID kMed_IID_MFT      = {0xbf94c121, 0x5b05, 0x4e6f, {0x80, 0x00, 0xba, 0x59, 0x89, 0x61, 0x41, 0x4d}};
static const GUID kMed_IID_ResProps = {0xe7e9984f, 0xf09f, 0x4da4, {0x90, 0x3f, 0x6e, 0x2e, 0x0e, 0xfe, 0x56, 0xb5}};
static const GUID kMed_CLSID_WIC    = {0xcacaf262, 0x9370, 0x4615, {0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a}};
static const GUID kMed_IID_WIC      = {0xec5ec8a9, 0xc395, 0x4314, {0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70}};
static const GUID kMed_WIC_PNG      = {0x1b7cfaf4, 0x713f, 0x473c, {0xbb, 0xcd, 0x61, 0x37, 0x42, 0x5f, 0xae, 0xaf}};
// RGB32 (X8R8G8B8) leaves alpha undefined/zero; 32bppBGR writes opaque PNGs.
static const GUID kMed_WIC_32BGR    = {0x6fddc324, 0x4e03, 0x4bfe, {0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x0e}};

enum { HX_MED_MAX_PATH = 4096, HX_MED_STAGE_CAP = 4160, HX_MED_DROP_MAX = 64, HX_MED_WAV_HDR = 44 };
enum { HX_MED_CANCELLED = 0, HX_MED_OK = 2, HX_MED_ERR = 3, HX_MED_TOO_LARGE = 4 };
#define HX_MED_SYNC_MAX_SEC 43200ULL
#define HX_MED_DROP_MAX_SEC 2048ULL
#define HX_MED_DROP_MAX_WAV (64ULL * 1024ULL * 1024ULL + 4096ULL)
#define HX_MED_MAX_PNG      (128ULL * 1024ULL * 1024ULL)
#define HX_MED_BAD_ATTRS    (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE)

typedef struct { IDropTarget iface; LONG refs; bool accept; } HxMedDropTarget;

static SRWLOCK            g_med_mf_mu = SRWLOCK_INIT, g_med_mu = SRWLOCK_INIT;
static CONDITION_VARIABLE g_med_cv = CONDITION_VARIABLE_INIT;
static bool               g_med_mf_ok = false, g_med_dec_started = false, g_med_dec_pending = false, g_med_ole_init = false;
static _Atomic uint64_t   g_med_tmp_seq = 0, g_med_dec_gen = 0;
static _Atomic bool       g_med_stop = false;
static uint64_t           g_med_dec_busy = 0, g_med_dec_job = 0, g_med_dec_done_state = 0, g_med_dec_done_job = 0;
static wchar_t           *g_med_dec_in = NULL, *g_med_dec_out = NULL;
static char              *g_med_drop_q[HX_MED_DROP_MAX];
static size_t             g_med_drop_head = 0, g_med_drop_count = 0;
static uint64_t           g_med_drop_hover = 0;
static HWND               g_med_drop_hwnd = NULL;
static HxMedDropTarget   *g_med_drop_target = NULL;
static DWORD              g_med_ole_tid = 0;

// ---- COM, MF, and safe file-staging helpers ----
#define med_rel(p) do { if (p) (p)->lpVtbl->Release(p); } while (0)

static bool med_enter_mf(bool *uninit) {
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    *uninit = (hr == S_OK || hr == S_FALSE);
    if (!*uninit && hr != RPC_E_CHANGED_MODE) return false;
    AcquireSRWLockExclusive(&g_med_mf_mu);
    if (!g_med_mf_ok && SUCCEEDED(MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET))) g_med_mf_ok = true;
    bool ok = g_med_mf_ok;
    ReleaseSRWLockExclusive(&g_med_mf_mu);
    if (!ok && *uninit) { CoUninitialize(); *uninit = false; } return ok;
}

static wchar_t *med_to_wide(const uint8_t *p, uint64_t n) {
    if (!p || !n || n > HX_MED_MAX_PATH || memchr(p, '\0', (size_t)n)) return NULL;
    wchar_t *w = hx_utf8_to_wide(p, n);
    if (w && !w[0]) { free(w); return NULL; }
    return w;
}

static bool med_bad_out(const wchar_t *w) {
    if (!w || !w[0]) return true;
    size_t len = wcslen(w);
    if (w[len - 1] == L'\\' || w[len - 1] == L'/') return true;
    const wchar_t *base = w;
    for (size_t i = 0; i < len; i++) if (w[i] == L'\\' || w[i] == L'/') base = w + i + 1;
    if (!base[0] || !wcscmp(base, L".") || !wcscmp(base, L"..")) return true;
    DWORD a = GetFileAttributesW(w);
    return a != INVALID_FILE_ATTRIBUTES && (a & HX_MED_BAD_ATTRS) != 0;
}

static bool med_valid_in(const wchar_t *w, bool must_exist) {
    if (!w || !w[0]) return false;
    DWORD a = GetFileAttributesW(w);
    return a == INVALID_FILE_ATTRIBUTES ? !must_exist : (a & HX_MED_BAD_ATTRS) == 0;
}

static HANDLE med_open_stage(const wchar_t *out_w, wchar_t *tmp_w, size_t cap) {
    const wchar_t *sep = NULL;
    for (const wchar_t *p = out_w; *p; p++) if (*p == L'\\' || *p == L'/') sep = p;
    const wchar_t *dir = sep ? out_w : L".";
    size_t dlen = (!sep || sep == out_w) ? 1 : ((sep == out_w + 2 && out_w[1] == L':') ? 3 : (size_t)(sep - out_w));
    const wchar_t *join = (dir[dlen - 1] == L'\\' || dir[dlen - 1] == L'/') ? L"" : L"\\";
    for (int i = 0; i < 8; i++) {
        uint64_t seq = atomic_fetch_add_explicit(&g_med_tmp_seq, 1u, memory_order_relaxed) + 1u;
        int n = _snwprintf(tmp_w, cap, L"%.*ls%ls.hx-med-%lu-%llu-%llu.tmp", (int)dlen, dir, join,
            (unsigned long)GetCurrentProcessId(), (unsigned long long)GetTickCount64(), (unsigned long long)seq);
        if (n <= 0 || (size_t)n >= cap) break;
        HANDLE h = CreateFileW(tmp_w, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
        if (h != INVALID_HANDLE_VALUE) return h;
        if (GetLastError() != ERROR_FILE_EXISTS) break;
    }
    tmp_w[0] = L'\0';
    return INVALID_HANDLE_VALUE;
}

static bool med_write_all(HANDLE h, const uint8_t *data, size_t len) {
    for (size_t off = 0; off < len;) {
        DWORD chunk = (len - off) > (1u << 20) ? (1u << 20) : (DWORD)(len - off), wrote = 0;
        if (!WriteFile(h, data + off, chunk, &wrote, NULL) || !wrote) return false;
        off += wrote;
    }
    return true;
}

static bool med_publish(const wchar_t *tmp_w, const wchar_t *out_w) {
    DWORD a = GetFileAttributesW(out_w);
    if (a == INVALID_FILE_ATTRIBUTES ? (GetLastError() != ERROR_FILE_NOT_FOUND) : ((a & HX_MED_BAD_ATTRS) != 0))
        return false;
    for (int i = 0; i < 3; i++) {
        if (MoveFileExW(tmp_w, out_w, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) return true;
        DWORD e = GetLastError();
        if (e != ERROR_SHARING_VIOLATION && e != ERROR_ACCESS_DENIED) break;
        Sleep(5);
    }
    return false;
}

static void med_wav_header(uint8_t h[HX_MED_WAV_HDR], uint32_t data_bytes) {
    static const uint8_t kT[HX_MED_WAV_HDR] = {
        'R','I','F','F', 0,0,0,0, 'W','A','V','E', 'f','m','t',' ', 16,0,0,0,
        1,0, 1,0, 0x80,0x3E,0,0, 0x00,0x7D,0,0, 2,0, 16,0, 'd','a','t','a', 0,0,0,0
    };
    memcpy(h, kT, HX_MED_WAV_HDR);
    uint32_t riff = 36u + data_bytes;
    for (int i = 0; i < 4; i++) { h[4 + i] = (uint8_t)(riff >> (i * 8)); h[40 + i] = (uint8_t)(data_bytes >> (i * 8)); }
}

// ---- Media Foundation audio decode to 16 kHz mono PCM16 WAV ----
static IMFMediaType *med_pcm16k_type(void) {
    IMFMediaType *mt = NULL;
    if (FAILED(MFCreateMediaType(&mt)) || !mt) return NULL;
    if (SUCCEEDED(IMFMediaType_SetGUID(mt, &kMed_K_Major, &kMed_MT_Audio)) &&
        SUCCEEDED(IMFMediaType_SetGUID(mt, &kMed_K_Sub, &kMed_Fmt_PCM)) &&
        SUCCEEDED(IMFMediaType_SetUINT32(mt, &kMed_K_Ch, 1u)) &&
        SUCCEEDED(IMFMediaType_SetUINT32(mt, &kMed_K_Rate, 16000u)) &&
        SUCCEEDED(IMFMediaType_SetUINT32(mt, &kMed_K_Bits, 16u)) &&
        SUCCEEDED(IMFMediaType_SetUINT32(mt, &kMed_K_Align, 2u)) &&
        SUCCEEDED(IMFMediaType_SetUINT32(mt, &kMed_K_AvgBps, 32000u))) return mt;
    med_rel(mt); return NULL;
}

static bool med_is_pcm16k(IMFMediaType *mt) {
    GUID sub; UINT32 ch = 0, sr = 0, bits = 0;
    return mt && SUCCEEDED(IMFMediaType_GetGUID(mt, &kMed_K_Sub, &sub)) && IsEqualGUID(&sub, &kMed_Fmt_PCM) &&
        SUCCEEDED(IMFMediaType_GetUINT32(mt, &kMed_K_Ch, &ch)) && ch == 1u &&
        SUCCEEDED(IMFMediaType_GetUINT32(mt, &kMed_K_Rate, &sr)) && sr == 16000u &&
        SUCCEEDED(IMFMediaType_GetUINT32(mt, &kMed_K_Bits, &bits)) && bits == 16u;
}

static IMFTransform *med_make_resampler(IMFMediaType *src, IMFMediaType *dst, bool *allocs,
                                        IMFSample **os, IMFMediaBuffer **ob) {
    IMFTransform *mft = NULL;
    if (FAILED(CoCreateInstance(&kMed_CLSID_Resamp, NULL, CLSCTX_INPROC_SERVER, &kMed_IID_MFT, (void **)&mft)) || !mft)
        return NULL;
    IWMResamplerProps *pr = NULL;
    if (SUCCEEDED(IMFTransform_QueryInterface(mft, &kMed_IID_ResProps, (void **)&pr)) && pr) {
        (void)IWMResamplerProps_SetHalfFilterLength(pr, 60);
        med_rel(pr);
    }
    if (FAILED(IMFTransform_SetInputType(mft, 0, src, 0)) || FAILED(IMFTransform_SetOutputType(mft, 0, dst, 0))) {
        med_rel(mft); return NULL;
    }
    MFT_OUTPUT_STREAM_INFO osi = {0};
    (void)IMFTransform_GetOutputStreamInfo(mft, 0, &osi);
    *allocs = (osi.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES)) != 0;
    if (!*allocs && !*os) {
        DWORD sz = osi.cbSize > 65536u ? osi.cbSize : 65536u;
        if (FAILED(MFCreateSample(os)) || FAILED(MFCreateMemoryBuffer(sz, ob)) || FAILED(IMFSample_AddBuffer(*os, *ob))) {
            med_rel(mft); return NULL;
        }
    }
    (void)IMFTransform_ProcessMessage(mft, MFT_MESSAGE_COMMAND_FLUSH, 0);
    (void)IMFTransform_ProcessMessage(mft, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    (void)IMFTransform_ProcessMessage(mft, MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    return mft;
}

static int med_write_sample(HANDLE h, IMFSample *s, uint64_t *total, uint64_t max_data) {
    IMFMediaBuffer *buf = NULL; BYTE *ptr = NULL; DWORD len = 0; int rc = HX_MED_ERR;
    if (FAILED(IMFSample_ConvertToContiguousBuffer(s, &buf)) || !buf) return HX_MED_ERR;
    if (SUCCEEDED(IMFMediaBuffer_Lock(buf, &ptr, NULL, &len))) {
        DWORD even = len & ~1u;
        if (!even) rc = HX_MED_OK;
        else if (*total + even > max_data) rc = HX_MED_TOO_LARGE;
        else if (med_write_all(h, ptr, even)) { *total += even; rc = HX_MED_OK; }
        (void)IMFMediaBuffer_Unlock(buf);
    }
    med_rel(buf); return rc;
}

static int med_drain_mft(IMFTransform *mft, IMFSample *os, IMFMediaBuffer *ob, bool allocs,
                         HANDLE h, uint64_t *total, uint64_t max_data) {
    for (;;) {
        if (!allocs) (void)IMFMediaBuffer_SetCurrentLength(ob, 0);
        MFT_OUTPUT_DATA_BUFFER odb = { 0, allocs ? NULL : os, 0, NULL };
        DWORD st = 0;
        HRESULT hr = IMFTransform_ProcessOutput(mft, 0, 1, &odb, &st);
        med_rel(odb.pEvents);
        if (hr == MF_E_TRANSFORM_NEED_MORE_INPUT) return HX_MED_OK;
        int rc = FAILED(hr) ? HX_MED_ERR : (odb.pSample ? med_write_sample(h, odb.pSample, total, max_data) : HX_MED_OK);
        if (allocs) med_rel(odb.pSample);
        if (rc != HX_MED_OK) return rc;
    }
}

static int med_decode_stage(const wchar_t *in_w, const wchar_t *out_w, uint64_t max_sec,
                            uint64_t max_data, uint64_t cancel_gen, wchar_t *tmp_w, size_t tmp_cap) {
    tmp_w[0] = L'\0';
    bool uninit = false, allocs = false;
    if (!med_valid_in(in_w, true) || med_bad_out(out_w) || !med_enter_mf(&uninit)) return HX_MED_ERR;
    const DWORD stream = (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM;
    IMFSourceReader *rd = NULL; IMFMediaType *dst = NULL, *cur = NULL;
    IMFTransform *rs = NULL; IMFSample *rs_s = NULL; IMFMediaBuffer *rs_b = NULL;
    HANDLE fh = INVALID_HANDLE_VALUE;
    int rc = HX_MED_ERR;

    if (FAILED(MFCreateSourceReaderFromURL(in_w, NULL, &rd)) || !rd) goto done;
    PROPVARIANT pv; PropVariantInit(&pv);
    HRESULT dhr = IMFSourceReader_GetPresentationAttribute(rd, (DWORD)MF_SOURCE_READER_MEDIASOURCE, &kMed_K_Duration, &pv);
    uint64_t dur = SUCCEEDED(dhr) ? (pv.vt == VT_UI8 ? pv.uhVal.QuadPart :
                   (pv.vt == VT_I8 && pv.hVal.QuadPart > 0 ? (uint64_t)pv.hVal.QuadPart : 0)) : 0;
    PropVariantClear(&pv);
    if (dur > max_sec * 10000000ULL) { rc = HX_MED_TOO_LARGE; goto done; }
    if (FAILED(IMFSourceReader_SetStreamSelection(rd, (DWORD)MF_SOURCE_READER_ALL_STREAMS, FALSE)) ||
        FAILED(IMFSourceReader_SetStreamSelection(rd, stream, TRUE)) || !(dst = med_pcm16k_type())) goto done;

    bool direct = SUCCEEDED(IMFSourceReader_SetCurrentMediaType(rd, stream, NULL, dst)) &&
        SUCCEEDED(IMFSourceReader_GetCurrentMediaType(rd, stream, &cur)) && med_is_pcm16k(cur);
    if (!direct) {
        med_rel(cur); cur = NULL;
        const GUID *subs[2] = { &kMed_Fmt_PCM, &kMed_Fmt_Float };
        bool ok = false;
        for (int i = 0; i < 2 && !ok; i++) {
            IMFMediaType *p = NULL;
            if (SUCCEEDED(MFCreateMediaType(&p)) && p) {
                (void)IMFMediaType_SetGUID(p, &kMed_K_Major, &kMed_MT_Audio);
                (void)IMFMediaType_SetGUID(p, &kMed_K_Sub, subs[i]);
                ok = SUCCEEDED(IMFSourceReader_SetCurrentMediaType(rd, stream, NULL, p));
                med_rel(p);
            }
        }
        if (!ok || FAILED(IMFSourceReader_GetCurrentMediaType(rd, stream, &cur)) || !cur) goto done;
        if (!med_is_pcm16k(cur) && !(rs = med_make_resampler(cur, dst, &allocs, &rs_s, &rs_b))) goto done;
    }

    uint8_t hdr[HX_MED_WAV_HDR];
    med_wav_header(hdr, 0);
    if ((fh = med_open_stage(out_w, tmp_w, tmp_cap)) == INVALID_HANDLE_VALUE || !med_write_all(fh, hdr, sizeof(hdr)))
        goto done;
    uint64_t total = 0;
    rc = HX_MED_OK;
    while (rc == HX_MED_OK) {
        if (cancel_gen && atomic_load_explicit(&g_med_dec_gen, memory_order_acquire) != cancel_gen) { rc = HX_MED_CANCELLED; break; }
        DWORD flags = 0; IMFSample *s = NULL;
        if (FAILED(IMFSourceReader_ReadSample(rd, stream, 0, NULL, &flags, NULL, &s)) || (flags & MF_SOURCE_READERF_ERROR)) {
            med_rel(s); rc = HX_MED_ERR; break;
        }
        if ((flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) && rs) {
            (void)IMFTransform_ProcessMessage(rs, MFT_MESSAGE_COMMAND_DRAIN, 0);
            rc = med_drain_mft(rs, rs_s, rs_b, allocs, fh, &total, max_data);
            med_rel(rs); rs = NULL; med_rel(cur); cur = NULL;
            if (rc == HX_MED_OK && SUCCEEDED(IMFSourceReader_GetCurrentMediaType(rd, stream, &cur)) &&
                !med_is_pcm16k(cur) && !(rs = med_make_resampler(cur, dst, &allocs, &rs_s, &rs_b))) rc = HX_MED_ERR;
        }
        if (s && rc == HX_MED_OK) {
            if (rs) {
                HRESULT ihr = IMFTransform_ProcessInput(rs, 0, s, 0);
                if (ihr == MF_E_NOTACCEPTING && (rc = med_drain_mft(rs, rs_s, rs_b, allocs, fh, &total, max_data)) == HX_MED_OK)
                    ihr = IMFTransform_ProcessInput(rs, 0, s, 0);
                if (rc == HX_MED_OK) rc = SUCCEEDED(ihr) ? med_drain_mft(rs, rs_s, rs_b, allocs, fh, &total, max_data) : HX_MED_ERR;
            } else {
                rc = med_write_sample(fh, s, &total, max_data);
            }
        }
        med_rel(s);
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM) break;
    }
    if (rc == HX_MED_OK && rs) {
        (void)IMFTransform_ProcessMessage(rs, MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
        (void)IMFTransform_ProcessMessage(rs, MFT_MESSAGE_COMMAND_DRAIN, 0);
        rc = med_drain_mft(rs, rs_s, rs_b, allocs, fh, &total, max_data);
    }
    if (rc == HX_MED_OK && (!total || total > (uint64_t)(UINT32_MAX - 36u))) rc = HX_MED_ERR;
    if (rc == HX_MED_OK) {
        LARGE_INTEGER z = { .QuadPart = 0 };
        med_wav_header(hdr, (uint32_t)total);
        if (!SetFilePointerEx(fh, z, NULL, FILE_BEGIN) || !med_write_all(fh, hdr, sizeof(hdr))) rc = HX_MED_ERR;
    }
done:
    if (fh != INVALID_HANDLE_VALUE) CloseHandle(fh);
    if (rc != HX_MED_OK && tmp_w[0]) { DeleteFileW(tmp_w); tmp_w[0] = L'\0'; }
    med_rel(rs_b); med_rel(rs_s); med_rel(rs); med_rel(cur); med_rel(dst); med_rel(rd);
    if (uninit) CoUninitialize(); return rc;
}

uint64_t hex_mac_audio_decode_to_wav16k(const uint8_t *in_path, uint64_t in_len,
                                        const uint8_t *out_path, uint64_t out_len) {
    wchar_t *iw = med_to_wide(in_path, in_len), *ow = med_to_wide(out_path, out_len);
    wchar_t *tw = (iw && ow) ? (wchar_t *)calloc(HX_MED_STAGE_CAP, sizeof(wchar_t)) : NULL;
    uint64_t ok = 0;
    if (tw) {
        int rc = med_decode_stage(iw, ow, HX_MED_SYNC_MAX_SEC, 32000ULL * HX_MED_SYNC_MAX_SEC, 0, tw, HX_MED_STAGE_CAP);
        if (rc == HX_MED_OK && med_publish(tw, ow)) ok = 1u;
        else if (tw[0]) DeleteFileW(tw);
    }
    free(tw); free(iw); free(ow);
    return ok;
}

static DWORD WINAPI med_decode_worker(LPVOID param) {
    (void)param;
    while (!atomic_load_explicit(&g_med_stop, memory_order_acquire)) {
        AcquireSRWLockExclusive(&g_med_mu);
        while (!g_med_dec_pending && !atomic_load_explicit(&g_med_stop, memory_order_acquire))
            SleepConditionVariableSRW(&g_med_cv, &g_med_mu, INFINITE, 0);
        if (!g_med_dec_pending) { ReleaseSRWLockExclusive(&g_med_mu); break; }
        uint64_t jid = g_med_dec_job, gen = atomic_load_explicit(&g_med_dec_gen, memory_order_acquire);
        wchar_t *iw = g_med_dec_in, *ow = g_med_dec_out;
        g_med_dec_in = g_med_dec_out = NULL; g_med_dec_pending = false;
        ReleaseSRWLockExclusive(&g_med_mu);

        wchar_t *tw = (wchar_t *)calloc(HX_MED_STAGE_CAP, sizeof(wchar_t));
        uint64_t st = (tw && iw && ow && jid)
            ? (uint64_t)med_decode_stage(iw, ow, HX_MED_DROP_MAX_SEC, HX_MED_DROP_MAX_WAV - HX_MED_WAV_HDR, gen, tw, HX_MED_STAGE_CAP)
            : HX_MED_ERR;
        AcquireSRWLockExclusive(&g_med_mu);
        bool keep = jid && g_med_dec_job == jid && atomic_load_explicit(&g_med_dec_gen, memory_order_acquire) == gen;
        if (keep && st == HX_MED_OK && tw && tw[0]) { if (med_publish(tw, ow)) tw[0] = L'\0'; else st = HX_MED_ERR; }
        g_med_dec_busy = 0;
        if (keep && st != HX_MED_CANCELLED) { g_med_dec_done_job = jid; g_med_dec_done_state = st; }
        ReleaseSRWLockExclusive(&g_med_mu);
        if (tw && tw[0]) DeleteFileW(tw);
        free(tw); free(iw); free(ow);
        if (keep && st != HX_MED_CANCELLED) hex_mac_wake_ui();
    }
    return 0;
}

// Returns 1=started, 2=busy/done-pending (retry later), 0=permanent invalid input.
uint64_t hex_mac_audio_decode_start(uint64_t job_id, const uint8_t *in_path, uint64_t in_len,
                                    const uint8_t *out_path, uint64_t out_len) {
    if (!job_id) return 0;
    wchar_t *iw = med_to_wide(in_path, in_len), *ow = med_to_wide(out_path, out_len);
    if (!iw || !ow || !med_valid_in(iw, false) || med_bad_out(ow)) { free(iw); free(ow); return 0; }
    AcquireSRWLockExclusive(&g_med_mu);
    if (g_med_dec_busy || g_med_dec_done_state) { ReleaseSRWLockExclusive(&g_med_mu); free(iw); free(ow); return 2u; }
    if (!g_med_dec_started) {
        HANDLE th = CreateThread(NULL, 0, med_decode_worker, NULL, 0, NULL);
        if (!th) { ReleaseSRWLockExclusive(&g_med_mu); free(iw); free(ow); return 0; }
        CloseHandle(th); g_med_dec_started = true;
    }
    atomic_fetch_add_explicit(&g_med_dec_gen, 1u, memory_order_acq_rel);
    g_med_dec_busy = 1u; g_med_dec_job = job_id; g_med_dec_in = iw; g_med_dec_out = ow; g_med_dec_pending = true;
    ReleaseSRWLockExclusive(&g_med_mu); WakeConditionVariable(&g_med_cv); return 1u;
}

void hex_mac_audio_decode_cancel(void) {
    AcquireSRWLockExclusive(&g_med_mu);
    atomic_fetch_add_explicit(&g_med_dec_gen, 1u, memory_order_acq_rel);
    g_med_dec_job = g_med_dec_done_state = g_med_dec_done_job = 0;
    ReleaseSRWLockExclusive(&g_med_mu);
}

uint64_t hex_mac_audio_decode_poll(uint64_t *out_job_id, uint64_t cap) {
    if (!out_job_id || cap < 1) return 0;
    AcquireSRWLockExclusive(&g_med_mu);
    uint64_t st = g_med_dec_done_state, jid = g_med_dec_done_job;
    if (st) g_med_dec_done_state = g_med_dec_done_job = 0;
    else if (g_med_dec_busy) { st = 1u; jid = g_med_dec_job; }
    else jid = 0;
    ReleaseSRWLockExclusive(&g_med_mu); out_job_id[0] = jid; return st;
}

// ---- Video frame extraction (IMFSourceReader RGB32 + WIC PNG) ----
static bool med_encode_png(const uint8_t *px, UINT32 w, UINT32 h, UINT32 dw, UINT32 dh, const wchar_t *out_w) {
    if ((uint64_t)w * 4u * (uint64_t)h > UINT32_MAX) return false;
    IWICImagingFactory *fac = NULL; IWICBitmap *bmp = NULL; IWICBitmapScaler *sc = NULL;
    IStream *mem = NULL; IWICBitmapEncoder *enc = NULL; IWICBitmapFrameEncode *fr = NULL;
    bool ok = false;
    if (FAILED(CoCreateInstance(&kMed_CLSID_WIC, NULL, CLSCTX_INPROC_SERVER, &kMed_IID_WIC, (void **)&fac)) || !fac ||
        FAILED(IWICImagingFactory_CreateBitmapFromMemory(fac, w, h, &kMed_WIC_32BGR, w * 4u, w * 4u * h, (BYTE *)px, &bmp)) || !bmp)
        goto done;
    IWICBitmapSource *src = (IWICBitmapSource *)bmp;
    if (dw != w || dh != h) {
        if (FAILED(IWICImagingFactory_CreateBitmapScaler(fac, &sc)) || !sc ||
            FAILED(IWICBitmapScaler_Initialize(sc, src, dw, dh, WICBitmapInterpolationModeFant))) goto done;
        src = (IWICBitmapSource *)sc;
    }
    WICPixelFormatGUID pf = kMed_WIC_32BGR;
    STATSTG st; HGLOBAL hg = NULL;
    if (FAILED(CreateStreamOnHGlobal(NULL, TRUE, &mem)) || !mem ||
        FAILED(IWICImagingFactory_CreateEncoder(fac, &kMed_WIC_PNG, NULL, &enc)) || !enc ||
        FAILED(IWICBitmapEncoder_Initialize(enc, mem, WICBitmapEncoderNoCache)) ||
        FAILED(IWICBitmapEncoder_CreateNewFrame(enc, &fr, NULL)) || !fr ||
        FAILED(IWICBitmapFrameEncode_Initialize(fr, NULL)) || FAILED(IWICBitmapFrameEncode_SetSize(fr, dw, dh)) ||
        FAILED(IWICBitmapFrameEncode_SetPixelFormat(fr, &pf)) || FAILED(IWICBitmapFrameEncode_WriteSource(fr, src, NULL)) ||
        FAILED(IWICBitmapFrameEncode_Commit(fr)) || FAILED(IWICBitmapEncoder_Commit(enc)) ||
        FAILED(IStream_Stat(mem, &st, STATFLAG_NONAME)) || !st.cbSize.QuadPart ||
        st.cbSize.QuadPart > HX_MED_MAX_PNG || FAILED(GetHGlobalFromStream(mem, &hg)) || !hg) goto done;
    const uint8_t *raw = (const uint8_t *)GlobalLock(hg);
    wchar_t *tw = raw ? (wchar_t *)calloc(HX_MED_STAGE_CAP, sizeof(wchar_t)) : NULL;
    if (tw) {
        HANDLE fh = med_open_stage(out_w, tw, HX_MED_STAGE_CAP);
        if (fh != INVALID_HANDLE_VALUE) {
            bool wrote = med_write_all(fh, raw, (size_t)st.cbSize.QuadPart);
            CloseHandle(fh);
            if (wrote && med_publish(tw, out_w)) ok = true; else DeleteFileW(tw);
        }
        free(tw);
    }
    if (raw) GlobalUnlock(hg);
done:
    med_rel(fr); med_rel(enc); med_rel(mem); med_rel(sc); med_rel(bmp); med_rel(fac);
    return ok;
}

uint64_t hex_mac_annot_extract_frame(const uint8_t *video_path, uint64_t vp_len, uint64_t seek_ms,
                                     uint64_t max_width, const uint8_t *out_png, uint64_t op_len) {
    if (seek_ms > (uint64_t)(INT64_MAX / 10000)) return 0;
    wchar_t *vw = med_to_wide(video_path, vp_len), *ow = med_to_wide(out_png, op_len);
    bool uninit = false;
    if (!vw || !ow || !med_valid_in(vw, true) || med_bad_out(ow) || !med_enter_mf(&uninit)) {
        free(vw); free(ow); return 0;
    }
    const DWORD stream = (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    IMFAttributes *attrs = NULL; IMFSourceReader *rd = NULL; IMFMediaType *req = NULL, *cur = NULL;
    IMFSample *best = NULL; IMFMediaBuffer *buf = NULL; uint8_t *td = NULL;
    uint64_t ok = 0;

    if (FAILED(MFCreateAttributes(&attrs, 1)) || !attrs) goto done;
    (void)IMFAttributes_SetUINT32(attrs, &kMed_K_VidProc, TRUE);
    if (FAILED(MFCreateSourceReaderFromURL(vw, attrs, &rd)) || !rd ||
        FAILED(IMFSourceReader_SetStreamSelection(rd, (DWORD)MF_SOURCE_READER_ALL_STREAMS, FALSE)) ||
        FAILED(IMFSourceReader_SetStreamSelection(rd, stream, TRUE)) ||
        FAILED(MFCreateMediaType(&req)) || !req) goto done;
    (void)IMFMediaType_SetGUID(req, &kMed_K_Major, &kMed_MT_Video);
    (void)IMFMediaType_SetGUID(req, &kMed_K_Sub, &kMed_Fmt_RGB32);
    if (FAILED(IMFSourceReader_SetCurrentMediaType(rd, stream, NULL, req))) goto done;

    LONGLONG target = (LONGLONG)(seek_ms * 10000ULL);
    if (seek_ms > 0) {
        PROPVARIANT pv; PropVariantInit(&pv); pv.vt = VT_I8; pv.hVal.QuadPart = target;
        HRESULT shr = IMFSourceReader_SetCurrentPosition(rd, &kMed_GUID_NULL, &pv);
        PropVariantClear(&pv);
        if (FAILED(shr)) goto done;
    }
    for (int i = 0; i < 300; i++) {
        DWORD flags = 0; LONGLONG ts = 0; IMFSample *s = NULL;
        if (FAILED(IMFSourceReader_ReadSample(rd, stream, 0, NULL, &flags, &ts, &s)) || (flags & MF_SOURCE_READERF_ERROR)) {
            med_rel(s); break;
        }
        if (s) { med_rel(best); best = s; if (!seek_ms || ts + 500000LL >= target) break; }
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM) break;
    }
    UINT64 fs = 0;
    if (!best || FAILED(IMFSourceReader_GetCurrentMediaType(rd, stream, &cur)) || !cur ||
        FAILED(IMFMediaType_GetUINT64(cur, &kMed_K_FrameSz, &fs))) goto done;
    UINT32 w = (UINT32)(fs >> 32), h = (UINT32)(fs & 0xFFFFFFFFu), raw_st = 0;
    if (!w || !h || w > 16384u || h > 16384u) goto done;
    LONG stride = 0;
    if (SUCCEEDED(IMFMediaType_GetUINT32(cur, &kMed_K_Stride, &raw_st))) stride = (LONG)(INT32)raw_st;
    else if (FAILED(MFGetStrideForBitmapInfoHeader(22u, w, &stride))) stride = (LONG)(w * 4u);
    size_t row = (size_t)w * 4u, abs_st = stride < 0 ? (size_t)(-(int64_t)stride) : (size_t)stride;
    if (abs_st < row || (uint64_t)row * h > 512ULL * 1024ULL * 1024ULL) goto done;

    BYTE *ptr = NULL; DWORD blen = 0;
    if (FAILED(IMFSample_ConvertToContiguousBuffer(best, &buf)) || !buf || FAILED(IMFMediaBuffer_Lock(buf, &ptr, NULL, &blen)))
        goto done;
    if ((uint64_t)blen >= (uint64_t)abs_st * (h - 1u) + row && (td = (uint8_t *)malloc(row * h)) != NULL) {
        for (UINT32 y = 0; y < h; y++)
            memcpy(td + (size_t)y * row, ptr + (size_t)(stride < 0 ? h - 1u - y : y) * abs_st, row);
    }
    (void)IMFMediaBuffer_Unlock(buf);
    if (!td) goto done;
    UINT32 dw = w, dh = h;
    if (max_width && (w > max_width || h > max_width)) {
        UINT32 me = w > h ? w : h;
        dw = (UINT32)(((uint64_t)w * max_width + me / 2u) / me); if (!dw) dw = 1;
        dh = (UINT32)(((uint64_t)h * max_width + me / 2u) / me); if (!dh) dh = 1;
    }
    if (med_encode_png(td, w, h, dw, dh, ow)) ok = 1u;
done:
    free(td); med_rel(buf); med_rel(best); med_rel(cur); med_rel(req); med_rel(rd); med_rel(attrs);
    if (uninit) CoUninitialize(); free(vw); free(ow); return ok;
}

// ---- OLE IDropTarget companion-window file drop ----
static void med_set_hover(uint64_t v) {
    AcquireSRWLockExclusive(&g_med_mu);
    bool ch = g_med_drop_hover != v; g_med_drop_hover = v;
    ReleaseSRWLockExclusive(&g_med_mu);
    if (ch) hex_mac_wake_ui();
}

static HRESULT STDMETHODCALLTYPE med_dt_qi(IDropTarget *tp, REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    if (IsEqualGUID(riid, &kMed_IID_IUnknown) || IsEqualGUID(riid, &kMed_IID_DropTgt)) {
        *ppv = tp; IDropTarget_AddRef(tp); return S_OK;
    }
    *ppv = NULL; return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE med_dt_addref(IDropTarget *tp) { return (ULONG)InterlockedIncrement(&((HxMedDropTarget *)tp)->refs); }
static ULONG STDMETHODCALLTYPE med_dt_release(IDropTarget *tp) {
    LONG r = InterlockedDecrement(&((HxMedDropTarget *)tp)->refs);
    if (!r) free(tp);
    return (ULONG)r;
}
static HRESULT STDMETHODCALLTYPE med_dt_enter(IDropTarget *tp, IDataObject *obj, DWORD ks, POINTL pt, DWORD *eff) {
    (void)ks; (void)pt;
    FORMATETC fe = { CF_HDROP, NULL, DVASPECT_CONTENT, -1, TYMED_HGLOBAL };
    bool ok = eff && (*eff & DROPEFFECT_COPY) && obj && IDataObject_QueryGetData(obj, &fe) == S_OK;
    ((HxMedDropTarget *)tp)->accept = ok;
    if (eff) *eff = ok ? DROPEFFECT_COPY : DROPEFFECT_NONE;
    med_set_hover(ok ? 1u : 0u);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE med_dt_over(IDropTarget *tp, DWORD ks, POINTL pt, DWORD *eff) {
    (void)ks; (void)pt;
    bool ok = ((HxMedDropTarget *)tp)->accept && eff && (*eff & DROPEFFECT_COPY);
    if (eff) *eff = ok ? DROPEFFECT_COPY : DROPEFFECT_NONE;
    med_set_hover(ok ? 1u : 0u);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE med_dt_leave(IDropTarget *tp) {
    ((HxMedDropTarget *)tp)->accept = false; med_set_hover(0); return S_OK;
}
static HRESULT STDMETHODCALLTYPE med_dt_drop(IDropTarget *tp, IDataObject *obj, DWORD ks, POINTL pt, DWORD *eff) {
    (void)ks; (void)pt;
    ((HxMedDropTarget *)tp)->accept = false; med_set_hover(0);
    if (eff) *eff = DROPEFFECT_NONE;
    FORMATETC fe = { CF_HDROP, NULL, DVASPECT_CONTENT, -1, TYMED_HGLOBAL };
    STGMEDIUM sm = {0};
    if (!obj || FAILED(IDataObject_GetData(obj, &fe, &sm))) return S_OK;
    size_t added = 0;
    if (sm.tymed == TYMED_HGLOBAL && sm.hGlobal) {
        HDROP hd = (HDROP)sm.hGlobal;
        UINT cnt = DragQueryFileW(hd, 0xFFFFFFFFu, NULL, 0);
        for (UINT i = 0; i < cnt && added < HX_MED_DROP_MAX; i++) {
            UINT wl = DragQueryFileW(hd, i, NULL, 0);
            if (!wl || wl > HX_MED_MAX_PATH) continue;
            wchar_t *wb = (wchar_t *)malloc(((size_t)wl + 1u) * sizeof(wchar_t));
            if (!wb) break;
            UINT got = DragQueryFileW(hd, i, wb, wl + 1u);
            char *u8 = (got && !wcschr(wb, L'\n') && !wcschr(wb, L'\r')) ? hx_wide_to_utf8(wb) : NULL;
            free(wb);
            size_t ul = u8 ? strlen(u8) : 0;
            if (!ul || ul > HX_MED_MAX_PATH) { free(u8); continue; }
            AcquireSRWLockExclusive(&g_med_mu);
            if (g_med_drop_count < HX_MED_DROP_MAX) {
                g_med_drop_q[(g_med_drop_head + g_med_drop_count++) % HX_MED_DROP_MAX] = u8;
                added++; u8 = NULL;
            }
            ReleaseSRWLockExclusive(&g_med_mu);
            if (u8) { free(u8); break; }
        }
    }
    ReleaseStgMedium(&sm);
    if (added) { if (eff) *eff = DROPEFFECT_COPY; hex_mac_wake_ui(); }
    return S_OK;
}

static CONST_VTBL IDropTargetVtbl kMedDropVtbl = {
    med_dt_qi, med_dt_addref, med_dt_release, med_dt_enter, med_dt_over, med_dt_leave, med_dt_drop
};

static void med_detach_inner(bool clear_q, bool uninit_ole) {
    DWORD tid = GetCurrentThreadId();
    AcquireSRWLockExclusive(&g_med_mu);
    HWND hwnd = g_med_drop_hwnd; HxMedDropTarget *dt = g_med_drop_target;
    g_med_drop_hwnd = NULL; g_med_drop_target = NULL; g_med_drop_hover = 0;
    while (clear_q && g_med_drop_count) {
        free(g_med_drop_q[g_med_drop_head]); g_med_drop_q[g_med_drop_head] = NULL;
        g_med_drop_head = (g_med_drop_head + 1u) % HX_MED_DROP_MAX; g_med_drop_count--;
    }
    bool do_un = uninit_ole && g_med_ole_init && g_med_ole_tid == tid;
    if (do_un) { g_med_ole_init = false; g_med_ole_tid = 0; }
    ReleaseSRWLockExclusive(&g_med_mu);
    if (hwnd && IsWindow(hwnd) && GetWindowThreadProcessId(hwnd, NULL) == tid) (void)RevokeDragDrop(hwnd);
    if (dt) IDropTarget_Release(&dt->iface);
    if (do_un) OleUninitialize();
}

uint64_t hex_mac_file_drop_attach(const uint8_t *title, uint64_t title_len) {
    wchar_t *tw = med_to_wide(title, title_len);
    if (!tw) return 0;
    HWND hwnd = hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, tw, L"Blood Hex HUD");
    if (!hwnd && wcscmp(tw, L"Blood Hex HUD") != 0)
        hwnd = hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, NULL, L"Blood Hex HUD");
    free(tw);
    DWORD tid = GetCurrentThreadId();
    if (!hwnd || !IsWindow(hwnd) || GetWindowThreadProcessId(hwnd, NULL) != tid) return 0;
    AcquireSRWLockShared(&g_med_mu);
    bool already = g_med_drop_hwnd == hwnd && g_med_drop_target != NULL;
    ReleaseSRWLockShared(&g_med_mu);
    if (already) return 1u;
    med_detach_inner(false, false);
    AcquireSRWLockShared(&g_med_mu);
    bool need_ole = !(g_med_ole_init && g_med_ole_tid == tid);
    ReleaseSRWLockShared(&g_med_mu);
    if (need_ole) { HRESULT ohr = OleInitialize(NULL); if (ohr != S_OK && ohr != S_FALSE) return 0; }
    HxMedDropTarget *dt = (HxMedDropTarget *)calloc(1, sizeof(*dt));
    if (dt) { dt->iface.lpVtbl = &kMedDropVtbl; dt->refs = 1; }
    if (!dt || FAILED(RegisterDragDrop(hwnd, &dt->iface))) {
        if (dt) IDropTarget_Release(&dt->iface); if (need_ole) OleUninitialize(); return 0;
    }
    AcquireSRWLockExclusive(&g_med_mu);
    if (need_ole) { g_med_ole_init = true; g_med_ole_tid = tid; }
    g_med_drop_hwnd = hwnd; g_med_drop_target = dt;
    ReleaseSRWLockExclusive(&g_med_mu); return 1u;
}

void hex_mac_file_drop_detach(void) { med_detach_inner(true, true); }

uint64_t hex_mac_file_drop_is_hovering(void) {
    AcquireSRWLockExclusive(&g_med_mu);
    if (g_med_drop_hwnd && !IsWindow(g_med_drop_hwnd)) g_med_drop_hover = 0;
    uint64_t v = g_med_drop_hover;
    ReleaseSRWLockExclusive(&g_med_mu); return v;
}

uint64_t hex_mac_file_drop_poll(uint8_t *out, uint64_t cap) {
    if (!out || !cap) return 0;
    uint64_t written = 0;
    AcquireSRWLockExclusive(&g_med_mu);
    while (g_med_drop_count) {
        char *p = g_med_drop_q[g_med_drop_head]; g_med_drop_q[g_med_drop_head] = NULL;
        g_med_drop_head = (g_med_drop_head + 1u) % HX_MED_DROP_MAX; g_med_drop_count--;
        size_t len = p ? strlen(p) : 0;
        if (len && (uint64_t)len <= cap) { memcpy(out, p, len); written = (uint64_t)len; free(p); break; }
        free(p);
    }
    ReleaseSRWLockExclusive(&g_med_mu); return written;
}
