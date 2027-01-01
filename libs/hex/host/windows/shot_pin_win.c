// Windows 11 floating always-on-top pinned screenshot windows (Direct2D + DirectWrite + WIC).
// Mirrors mac/shot_pin_mac.m: multiple simultaneous pins (up to 12), drag to move, wheel to zoom,
// Ctrl+wheel or context menu for opacity, Copy/Save/Show in Explorer/Close, double-click or Esc.
// Exports exact 2 ABI symbols: hex_mac_pin_{open,close_all}.
#include "glass_win.h"
#include <windowsx.h>
#include <objbase.h>
#include <wincodec.h>
#include <limits.h>
#include <stdio.h>

#define PIN_CLASS L"BloodHexShotPinWnd"
enum {
    PIN_MAX_OPEN = 12,
    PIN_PATH_CAP = 4096u,
    PIN_MAX_BYTES = 256u * 1024u * 1024u,
    PIN_MAX_DIM = 16384u,
    PIN_DECODE_CAP = 4096u,
};
static const float PIN_RAD = 12.0f, PIN_BTN = 26.0f, PIN_IN = 8.0f, PIN_PAD = 20.0f;
static const float PIN_MIN_W = 120.0f, PIN_MIN_H = 80.0f, PIN_STAGGER = 24.0f;
static const float PIN_MIN_SCALE = 0.25f, PIN_MAX_SCALE = 4.0f, PIN_MAX_FRAC = 0.65f;
static const float PIN_MIN_OP = 0.20f, PIN_MAX_OP = 1.0f;

enum { PIN_HIT_NONE = 0, PIN_HIT_CLOSE = 1, PIN_HIT_COPY = 2, PIN_HIT_RESET = 3 };
enum { PIN_TMR_TOAST = 1, PIN_TMR_COPY = 2, PIN_TMR_FADE = 3 };
enum { PIN_WM_OPEN = WM_APP + 90, PIN_WM_CLOSE_ALL };
enum {
    PIN_CMD_COPY = 1, PIN_CMD_SAVE = 2, PIN_CMD_RESET = 3, PIN_CMD_REVEAL = 4,
    PIN_CMD_CLOSE = 5, PIN_CMD_CLOSE_ALL = 6,
    PIN_CMD_OP_100 = 10, PIN_CMD_OP_80 = 11, PIN_CMD_OP_60 = 12, PIN_CMD_OP_40 = 13,
};

typedef struct {
    HWND hwnd;
    HgSurface surf;
    uint8_t *px;
    uint32_t pw, ph, orig_w, orig_h;
    char *path_u8;
    wchar_t *path_w;
    float base_w, base_h, card_w, card_h, scale, opacity, fade, dpi;
    int win_x, win_y;
    bool dark, hovered, tracking, dragging, copied, menu_open;
    int hov_hit, prs_hit;
    POINT drag_pt0, drag_win0;
    wchar_t toast[32];
    double fade_t0;
    uint64_t gen;
} PinItem;

typedef struct {
    uint8_t *px;
    uint32_t pw, ph, orig_w, orig_h;
    char *path_u8;
    wchar_t *path_w;
    uint64_t gen;
} PinOpenMsg;

static SRWLOCK g_pin_lock = SRWLOCK_INIT;
static uint64_t g_pin_seq = 0, g_pin_close_gen = 0;
static PinItem *g_pins[PIN_MAX_OPEN];
static int g_pin_n = 0;
static HWND g_pin_any_hwnd = NULL;
static DWORD g_pin_tid = 0;
static bool g_pin_cls_reg = false;
static HgGfx g_pin_gfx = { 0 };
#ifdef HEX_WIN_OVERLAY_TEST
static bool g_pin_test_headless = true;
#endif

static bool pin_looks_like_image(const uint8_t *b, size_t n) {
    if (!b || n < 4) return false;
    if (n >= 8 && memcmp(b, "\x89PNG\r\n\x1a\n", 8) == 0) return true;
    if (b[0] == 0xFF && b[1] == 0xD8 && b[2] == 0xFF) return true;
    if (memcmp(b, "GIF8", 4) == 0 || memcmp(b, "II*\0", 4) == 0 || memcmp(b, "MM\0*", 4) == 0) return true;
    if (n >= 12 && memcmp(b, "RIFF", 4) == 0 && memcmp(b + 8, "WEBP", 4) == 0) return true;
    return (n >= 12 && memcmp(b + 4, "ftyp", 4) == 0) || (b[0] == 'B' && b[1] == 'M');
}

// Opens a regular non-reparse disk image file, validates magic bytes, and decodes to 32bpp PBGRA.
static uint8_t *pin_decode_file(const wchar_t *wpath, uint32_t *ow_out, uint32_t *oh_out,
                                uint32_t *pw_out, uint32_t *ph_out) {
    if (!wpath || !wpath[0]) return NULL;
    HANDLE hf = CreateFileW(wpath, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, NULL,
                            OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (hf == INVALID_HANDLE_VALUE) return NULL;
    BY_HANDLE_FILE_INFORMATION fi;
    if (GetFileType(hf) != FILE_TYPE_DISK || !GetFileInformationByHandle(hf, &fi) ||
        (fi.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE))) {
        CloseHandle(hf); return NULL;
    }
    uint64_t fsz = ((uint64_t)fi.nFileSizeHigh << 32) | fi.nFileSizeLow;
    if (fsz == 0 || fsz > PIN_MAX_BYTES) { CloseHandle(hf); return NULL; }
    uint8_t hdr[16] = { 0 }; DWORD rd = 0;
    if (!ReadFile(hf, hdr, sizeof(hdr), &rd, NULL) || !pin_looks_like_image(hdr, rd)) {
        CloseHandle(hf); return NULL;
    }
    LARGE_INTEGER z = { 0 };
    if (!SetFilePointerEx(hf, z, NULL, FILE_BEGIN)) { CloseHandle(hf); return NULL; }

    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    bool uninit = (chr == S_OK || chr == S_FALSE);
    if (FAILED(chr) && chr != RPC_E_CHANGED_MODE) { CloseHandle(hf); return NULL; }

    IWICImagingFactory *fac = NULL; IWICBitmapDecoder *dec = NULL; IWICBitmapFrameDecode *frm = NULL;
    IWICFormatConverter *cvt = NULL; IWICBitmapScaler *scl = NULL;
    UINT ow = 0, oh = 0, tw = 0, th = 0;
    uint8_t *px = NULL;
    if (SUCCEEDED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
                                   &IID_IWICImagingFactory, (void **)&fac)) &&
        SUCCEEDED(IWICImagingFactory_CreateDecoderFromFileHandle(fac, (ULONG_PTR)hf, NULL,
                                                                 WICDecodeMetadataCacheOnDemand, &dec)) &&
        SUCCEEDED(IWICBitmapDecoder_GetFrame(dec, 0, &frm)) &&
        SUCCEEDED(IWICBitmapFrameDecode_GetSize(frm, &ow, &oh)) &&
        ow > 0 && oh > 0 && ow <= PIN_MAX_DIM && oh <= PIN_MAX_DIM &&
        SUCCEEDED(IWICImagingFactory_CreateFormatConverter(fac, &cvt)) &&
        SUCCEEDED(IWICFormatConverter_Initialize(cvt, (IWICBitmapSource *)frm,
                                                 &GUID_WICPixelFormat32bppPBGRA,
                                                 WICBitmapDitherTypeNone, NULL, 0.0,
                                                 WICBitmapPaletteTypeCustom))) {
        IWICBitmapSource *src = (IWICBitmapSource *)cvt;
        tw = ow; th = oh; bool scale_ok = true;
        if (ow > PIN_DECODE_CAP || oh > PIN_DECODE_CAP) {
            double sc = (double)PIN_DECODE_CAP / (double)(ow > oh ? ow : oh);
            UINT sw = (UINT)fmax(1.0, floor((double)ow * sc));
            UINT sh = (UINT)fmax(1.0, floor((double)oh * sc));
            if (SUCCEEDED(IWICImagingFactory_CreateBitmapScaler(fac, &scl)) &&
                SUCCEEDED(IWICBitmapScaler_Initialize(scl, src, sw, sh, WICBitmapInterpolationModeFant))) {
                src = (IWICBitmapSource *)scl; tw = sw; th = sh;
            } else scale_ok = false;
        }
        size_t bytes = (size_t)tw * th * 4u;
        if (scale_ok && bytes <= (size_t)UINT_MAX) {
            px = (uint8_t *)malloc(bytes);
            if (px && FAILED(IWICBitmapSource_CopyPixels(src, NULL, tw * 4u, (UINT)bytes, px))) {
                free(px); px = NULL;
            }
        }
    }
    if (scl) IWICBitmapScaler_Release(scl);
    if (cvt) IWICFormatConverter_Release(cvt);
    if (frm) IWICBitmapFrameDecode_Release(frm);
    if (dec) IWICBitmapDecoder_Release(dec);
    if (fac) IWICImagingFactory_Release(fac);
    if (uninit) CoUninitialize();
    CloseHandle(hf);
    if (!px) return NULL;
    *ow_out = ow; *oh_out = oh; *pw_out = tw; *ph_out = th;
    return px;
}

static void pin_compute_base(uint32_t ow, uint32_t oh, RECT wa, float dpi, float *bw, float *bh) {
    float sc = fmaxf(0.5f, dpi / 96.0f);
    float wa_w = fmaxf(PIN_MIN_W, (float)(wa.right - wa.left) / sc);
    float wa_h = fmaxf(PIN_MIN_H, (float)(wa.bottom - wa.top) / sc);
    float pt_w = fmaxf(1.0f, (float)ow / sc), pt_h = fmaxf(1.0f, (float)oh / sc);
    float max_w = fmaxf(PIN_MIN_W, wa_w * PIN_MAX_FRAC);
    float max_h = fmaxf(PIN_MIN_H, wa_h * PIN_MAX_FRAC);
    float fit = fminf(1.0f, fminf(max_w / pt_w, max_h / pt_h));
    float w = pt_w * fit, h = pt_h * fit;
    if (w < PIN_MIN_W || h < PIN_MIN_H) {
        float grow = fmaxf(PIN_MIN_W / fmaxf(w, 1e-4f), PIN_MIN_H / fmaxf(h, 1e-4f));
        float cap = fmaxf(1.0f, fminf(max_w / pt_w, max_h / pt_h) / fmaxf(fit, 1e-6f));
        float k = fminf(grow, cap);
        w = fminf(max_w, fmaxf(PIN_MIN_W, w * k));
        h = fminf(max_h, fmaxf(PIN_MIN_H, h * k));
    }
    *bw = roundf(w); *bh = roundf(h);
}

static HgRect pin_btn_rect(const PinItem *it, int id) {
    float x0 = PIN_PAD, y0 = PIN_PAD, w = it->card_w;
    if (id == PIN_HIT_CLOSE) return hg_rc(x0 + PIN_IN, y0 + PIN_IN, PIN_BTN, PIN_BTN);
    if (id == PIN_HIT_RESET) return hg_rc(x0 + w - PIN_IN - PIN_BTN, y0 + PIN_IN, PIN_BTN, PIN_BTN);
    if (id == PIN_HIT_COPY)  return hg_rc(x0 + w - PIN_IN - 2.0f * PIN_BTN - 6.0f, y0 + PIN_IN, PIN_BTN, PIN_BTN);
    return hg_rc(0, 0, 0, 0);
}

static int pin_hit_test(const PinItem *it, float dx, float dy) {
    if (!(it->hovered || it->menu_open)) return PIN_HIT_NONE;
    if (hg_pt_in(pin_btn_rect(it, PIN_HIT_CLOSE), dx, dy)) return PIN_HIT_CLOSE;
    if (it->card_w >= 116.0f) {
        if (hg_pt_in(pin_btn_rect(it, PIN_HIT_COPY), dx, dy)) return PIN_HIT_COPY;
        if (hg_pt_in(pin_btn_rect(it, PIN_HIT_RESET), dx, dy)) return PIN_HIT_RESET;
    }
    return PIN_HIT_NONE;
}

static void pin_draw(const PinItem *it, HgGfx *g, float dpi) {
    float hair = 96.0f / fmaxf(48.0f, dpi);
    HgRect card = hg_rc(PIN_PAD, PIN_PAD, it->card_w, it->card_h);
    hg_draw_shadow_rrect(g, card, PIN_RAD, it->dark ? 16.0f : 15.0f, it->dark ? 6.0f : 5.0f, it->dark ? 0.44f : 0.22f);
    hg_draw_shadow_rrect(g, card, PIN_RAD, 3.5f, 1.5f, it->dark ? 0.36f : 0.14f);
    hg_stroke_rrect(g, hg_inset(card, -0.5f, -0.5f), PIN_RAD + 0.5f, 1.0f,
                    it->dark ? hg_gray(0, 0.55f) : hg_rgba(HG_SMOKE, 0.10f));
    hg_fill_rrect(g, card, PIN_RAD, hg_rgba(it->dark ? HG_SMOKE : HG_PAPER, 1.0f));
    if (it->px && it->pw && it->ph) {
        hg_draw_pbgra(g, it->px, it->pw, it->ph, card, PIN_RAD, false, 1.0f);
    }
    // Crisp 1 px inner rim so bright and dark screenshots both separate cleanly from the desktop.
    HgRect ir = hg_inset(card, hair * 0.5f, hair * 0.5f);
    hg_stroke_rrect(g, ir, hg_inner_r(PIN_RAD, hair * 0.5f), hair,
                    it->dark ? hg_gray(255, 0.26f) : hg_gray(0, 0.14f));

    if (it->hovered || it->menu_open) {
        HgRect rc = pin_btn_rect(it, PIN_HIT_CLOSE);
        hg_draw_puck(g, rc.l + PIN_BTN * 0.5f, rc.t + PIN_BTN * 0.5f, PIN_BTN, 0xE711, 10.5f,
                     it->hov_hit == PIN_HIT_CLOSE, it->prs_hit == PIN_HIT_CLOSE, false, hair);
        if (it->card_w >= 116.0f) {
            HgRect rcp = pin_btn_rect(it, PIN_HIT_COPY);
            HgRect rrs = pin_btn_rect(it, PIN_HIT_RESET);
            hg_draw_puck(g, rcp.l + PIN_BTN * 0.5f, rcp.t + PIN_BTN * 0.5f, PIN_BTN,
                         it->copied ? 0xE73E : 0xE8C8, 11.5f,
                         it->hov_hit == PIN_HIT_COPY, it->prs_hit == PIN_HIT_COPY, false, hair);
            hg_draw_puck(g, rrs.l + PIN_BTN * 0.5f, rrs.t + PIN_BTN * 0.5f, PIN_BTN, 0xE740, 11.0f,
                         it->hov_hit == PIN_HIT_RESET, it->prs_hit == PIN_HIT_RESET, false, hair);
        }
    }
    if (it->toast[0]) {
        float tw = 0, th = 0;
        hg_measure_text(g, it->toast, 11.5f, 600u, it->card_w - 20.0f, HG_TF_TABULAR, 0, &tw, &th);
        float pw = fminf(it->card_w - 16.0f, ceilf(tw) + 18.0f), ph = 24.0f;
        if (pw >= 28.0f) {
            HgRect pr = hg_rc(card.l + floorf((it->card_w - pw) * 0.5f), card.b - ph - 10.0f, pw, ph);
            hg_draw_plate(g, pr, ph * 0.5f, hair);
            hg_draw_text(g, it->toast, pr, 11.5f, 600u, hg_gray(255, HG_INK),
                         HG_AL_CENTER, HG_VA_CENTER, HG_TF_TABULAR | HG_TF_ELLIPSIS, 0);
        }
    }
}

static BYTE pin_alpha_byte(const PinItem *it) {
    float a = hg_clampf(it->opacity, PIN_MIN_OP, PIN_MAX_OP) * hg_clampf(it->fade, 0.0f, 1.0f);
    return (BYTE)lroundf(a * 255.0f);
}

static void pin_present(PinItem *it, bool redraw) {
    if (!it || !it->hwnd) return;
#ifdef HEX_WIN_OVERLAY_TEST
    if (g_pin_test_headless) return;
#endif
    float sc = it->dpi / 96.0f;
    int sw = (int)lroundf((it->card_w + 2.0f * PIN_PAD) * sc);
    int sh = (int)lroundf((it->card_h + 2.0f * PIN_PAD) * sc);
    if (sw <= 0 || sh <= 0) return;
    if (redraw || it->surf.w != sw || it->surf.h != sh) {
        if (!hg_surf_ensure(&it->surf, sw, sh)) return;
        for (int tries = 0; tries < 2; tries++) {
            if (!hg_gfx_begin(&g_pin_gfx, &it->surf, it->dpi)) return;
            pin_draw(it, &g_pin_gfx, it->dpi);
            if (hg_gfx_end(&g_pin_gfx)) break;
        }
    }
    hg_surf_present_layered(it->hwnd, &it->surf, it->win_x, it->win_y, pin_alpha_byte(it));
}

static void pin_show_toast(PinItem *it, const wchar_t *msg) {
    wcsncpy(it->toast, msg ? msg : L"", 31); it->toast[31] = L'\0';
    if (it->hwnd) {
#ifdef HEX_WIN_OVERLAY_TEST
        if (!g_pin_test_headless)
#endif
        SetTimer(it->hwnd, PIN_TMR_TOAST, 900, NULL);
    }
    pin_present(it, true);
}

static void pin_apply_scale(PinItem *it, float target, bool show_badge) {
    float min_f = fmaxf(PIN_MIN_SCALE, fmaxf(64.0f / fmaxf(1.0f, it->base_w), 48.0f / fmaxf(1.0f, it->base_h)));
    float sc = it->dpi / 96.0f;
    float max_dip = 7600.0f / fmaxf(1.0f, sc);
    float max_f = fminf(PIN_MAX_SCALE, fminf(max_dip / fmaxf(1.0f, it->base_w), max_dip / fmaxf(1.0f, it->base_h)));
    float cl = hg_clampf(target, fminf(min_f, max_f), fmaxf(min_f, max_f));
    float nw = roundf(it->base_w * cl), nh = roundf(it->base_h * cl);
    float old_sw = (it->card_w + 2.0f * PIN_PAD) * sc, old_sh = (it->card_h + 2.0f * PIN_PAD) * sc;
    float new_sw = (nw + 2.0f * PIN_PAD) * sc, new_sh = (nh + 2.0f * PIN_PAD) * sc;
    it->win_x = (int)lroundf((float)it->win_x + (old_sw - new_sw) * 0.5f);
    it->win_y = (int)lroundf((float)it->win_y + (old_sh - new_sh) * 0.5f);
    it->scale = cl; it->card_w = nw; it->card_h = nh;
    if (show_badge) {
        wchar_t b[32]; _snwprintf(b, 32, L"%d%%", (int)lroundf(cl * 100.0f)); b[31] = 0;
        pin_show_toast(it, b);
    } else {
        pin_present(it, true);
    }
}

static void pin_apply_opacity(PinItem *it, float op, bool show_badge) {
    it->opacity = hg_clampf(op, PIN_MIN_OP, PIN_MAX_OP);
    if (show_badge) {
        wchar_t b[32]; _snwprintf(b, 32, L"Opacity %d%%", (int)lroundf(it->opacity * 100.0f)); b[31] = 0;
        pin_show_toast(it, b);
    } else {
        pin_present(it, false);
    }
}

static void pin_sync_anchor(void) {
    AcquireSRWLockExclusive(&g_pin_lock);
    g_pin_any_hwnd = g_pin_n > 0 ? g_pins[0]->hwnd : NULL;
    if (g_pin_n == 0) g_pin_tid = 0;
    ReleaseSRWLockExclusive(&g_pin_lock);
}

static void pin_destroy_item(PinItem *it) {
    if (!it) return;
    int idx = -1;
    for (int i = 0; i < g_pin_n; i++) if (g_pins[i] == it) { idx = i; break; }
    if (idx >= 0) {
        for (int i = idx; i + 1 < g_pin_n; i++) g_pins[i] = g_pins[i + 1];
        g_pins[--g_pin_n] = NULL;
    }
    pin_sync_anchor();
    HWND h = it->hwnd; it->hwnd = NULL;
    if (h) {
        SetWindowLongPtrW(h, GWLP_USERDATA, 0);
        KillTimer(h, PIN_TMR_TOAST); KillTimer(h, PIN_TMR_COPY); KillTimer(h, PIN_TMR_FADE);
        DestroyWindow(h);
    }
    hg_surf_free(&it->surf);
    free(it->px); free(it->path_u8); free(it->path_w); free(it);
    if (g_pin_n == 0) hg_gfx_free(&g_pin_gfx);
}

static void pin_close_all_ui(uint64_t up_to_gen) {
    for (int i = g_pin_n - 1; i >= 0; i--) {
        if (g_pins[i] && g_pins[i]->gen <= up_to_gen) pin_destroy_item(g_pins[i]);
    }
}

static void pin_copy(PinItem *it) {
    if (!it || !it->path_u8) return;
    size_t n = strlen(it->path_u8);
    if (n > 0 && hex_mac_win_pb_write_file((const uint8_t *)it->path_u8, (uint64_t)n) != 0) {
        it->copied = true;
        if (it->hwnd) {
#ifdef HEX_WIN_OVERLAY_TEST
            if (!g_pin_test_headless)
#endif
            SetTimer(it->hwnd, PIN_TMR_COPY, 1400, NULL);
        }
        pin_show_toast(it, L"Copied");
    }
}

static void pin_save_as(PinItem *it) {
    if (!it || !it->path_u8 || !it->path_w) return;
    const char *base = it->path_u8;
    for (const char *p = it->path_u8; *p; p++) if (*p == '\\' || *p == '/') base = p + 1;
    const char *title = "Save Pinned Screenshot", *exts = "png,jpg,jpeg,bmp,webp";
    uint64_t gen = it->gen;
    size_t slen = wcslen(it->path_w) + 1u;
    wchar_t *src_copy = (wchar_t *)malloc(slen * sizeof(wchar_t));
    if (!src_copy) return;
    memcpy(src_copy, it->path_w, slen * sizeof(wchar_t));
    uint8_t out[PIN_PATH_CAP] = { 0 };
    uint64_t n = hex_mac_win_file_dialog(2u, (const uint8_t *)title, strlen(title),
                                         (const uint8_t *)base, strlen(base),
                                         (const uint8_t *)exts, strlen(exts), out, sizeof(out));
    wchar_t *dst = n ? hx_utf8_to_wide(out, n) : NULL;
    bool ok = dst && CopyFileW(src_copy, dst, FALSE);
    free(dst); free(src_copy);
    for (int i = 0; i < g_pin_n; i++) {
        if (g_pins[i] == it && g_pins[i]->gen == gen) { if (ok) pin_show_toast(it, L"Saved"); break; }
    }
}

static void pin_open_menu(PinItem *it, POINT scr) {
    HMENU m = CreatePopupMenu(), sub = CreatePopupMenu();
    if (!m) { if (sub) DestroyMenu(sub); return; }
    AppendMenuW(m, MF_STRING, PIN_CMD_COPY, L"Copy Image\tCtrl+C");
    AppendMenuW(m, MF_STRING, PIN_CMD_SAVE, L"Save As...\tCtrl+S");
    AppendMenuW(m, MF_STRING, PIN_CMD_RESET, L"Reset Size (100%)\t0");
    if (sub) {
        static const struct { UINT id; float v; const wchar_t *lbl; } ops[4] = {
            { PIN_CMD_OP_100, 1.0f, L"100%" }, { PIN_CMD_OP_80, 0.8f, L"80%" },
            { PIN_CMD_OP_60,  0.6f, L"60%"  }, { PIN_CMD_OP_40, 0.4f, L"40%" },
        };
        for (int i = 0; i < 4; i++) {
            UINT fl = MF_STRING | (fabsf(it->opacity - ops[i].v) < 0.05f ? MF_CHECKED : 0u);
            AppendMenuW(sub, fl, ops[i].id, ops[i].lbl);
        }
        AppendMenuW(m, MF_POPUP, (UINT_PTR)sub, L"Opacity");
    }
    AppendMenuW(m, MF_STRING, PIN_CMD_REVEAL, L"Show in Explorer");
    AppendMenuW(m, MF_SEPARATOR, 0, NULL);
    AppendMenuW(m, MF_STRING, PIN_CMD_CLOSE, L"Close\tEsc");
    AppendMenuW(m, MF_STRING, PIN_CMD_CLOSE_ALL, L"Close All Pins");
    it->menu_open = true; pin_present(it, true);
    SetForegroundWindow(it->hwnd);
    uint64_t gen = it->gen;
    UINT cmd = (UINT)TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, scr.x, scr.y, 0, it->hwnd, NULL);
    DestroyMenu(m);
    bool alive = false;
    for (int i = 0; i < g_pin_n; i++) if (g_pins[i] == it && g_pins[i]->gen == gen) { alive = true; break; }
    if (!alive) return;
    it->menu_open = false;
    switch (cmd) {
    case PIN_CMD_COPY:      pin_copy(it); break;
    case PIN_CMD_SAVE:      pin_save_as(it); break;
    case PIN_CMD_RESET:     pin_apply_scale(it, 1.0f, true); break;
    case PIN_CMD_OP_100:    pin_apply_opacity(it, 1.0f, true); break;
    case PIN_CMD_OP_80:     pin_apply_opacity(it, 0.8f, true); break;
    case PIN_CMD_OP_60:     pin_apply_opacity(it, 0.6f, true); break;
    case PIN_CMD_OP_40:     pin_apply_opacity(it, 0.4f, true); break;
    case PIN_CMD_REVEAL:
        if (it->path_u8) (void)hex_mac_win_reveal_path((const uint8_t *)it->path_u8, strlen(it->path_u8));
        pin_present(it, true);
        break;
    case PIN_CMD_CLOSE:     pin_destroy_item(it); return;
    case PIN_CMD_CLOSE_ALL: (void)hex_mac_pin_close_all(); return;
    default:                pin_present(it, true); break;
    }
}

static void pin_free_msg(PinOpenMsg *m) {
    if (!m) return;
    free(m->px); free(m->path_u8); free(m->path_w); free(m);
}
static bool pin_open_ui(PinOpenMsg *m);

static LRESULT CALLBACK pin_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == PIN_WM_OPEN) {
        PinOpenMsg *m = (PinOpenMsg *)lp;
        if (m && !pin_open_ui(m)) pin_free_msg(m);
        return 0;
    }
    if (msg == PIN_WM_CLOSE_ALL) { pin_close_all_ui((uint64_t)wp); return 0; }
    if (msg == WM_NCDESTROY) {
        RemovePropW(hwnd, L"NonRudeHWND");
        PinItem *di = (PinItem *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        if (di) { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0); di->hwnd = NULL; pin_destroy_item(di); }
        return DefWindowProcW(hwnd, msg, wp, lp);
    }

    PinItem *it = (PinItem *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (!it) return DefWindowProcW(hwnd, msg, wp, lp);
    float sc = fmaxf(0.5f, it->dpi / 96.0f);

    switch (msg) {
    case WM_NCHITTEST: {
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) };
        ScreenToClient(hwnd, &pt);
        HgRect card = hg_rc(PIN_PAD, PIN_PAD, it->card_w, it->card_h);
        return hg_pt_in(card, (float)pt.x / sc, (float)pt.y / sc) ? HTCLIENT : HTTRANSPARENT;
    }
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) {
            SetCursor(LoadCursorW(NULL, it->hov_hit ? IDC_HAND : IDC_ARROW));
            return TRUE;
        }
        break;
    case WM_MOUSEMOVE: {
        if (!it->tracking) {
            TRACKMOUSEEVENT tme = { sizeof(tme), TME_LEAVE, hwnd, 0 };
            if (TrackMouseEvent(&tme)) it->tracking = true;
        }
        if (it->dragging) {
            POINT cur; GetCursorPos(&cur);
            it->win_x = it->drag_win0.x + (cur.x - it->drag_pt0.x);
            it->win_y = it->drag_win0.y + (cur.y - it->drag_pt0.y);
            SetWindowPos(hwnd, HWND_TOPMOST, it->win_x, it->win_y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            return 0;
        }
        float dx = (float)GET_X_LPARAM(lp) / sc, dy = (float)GET_Y_LPARAM(lp) / sc;
        bool was_h = it->hovered; it->hovered = true;
        int nh = pin_hit_test(it, dx, dy);
        if (!was_h || nh != it->hov_hit) { it->hov_hit = nh; pin_present(it, true); }
        return 0;
    }
    case WM_MOUSELEAVE:
        it->tracking = false;
        if (!it->dragging && (it->hovered || it->hov_hit || it->prs_hit)) {
            it->hovered = false; it->hov_hit = it->prs_hit = PIN_HIT_NONE;
            pin_present(it, true);
        }
        return 0;
    case WM_LBUTTONDOWN: {
        SetFocus(hwnd);
        float dx = (float)GET_X_LPARAM(lp) / sc, dy = (float)GET_Y_LPARAM(lp) / sc;
        it->hovered = true;
        int hit = pin_hit_test(it, dx, dy);
        if (hit != PIN_HIT_NONE) { it->prs_hit = hit; SetCapture(hwnd); pin_present(it, true); return 0; }
        it->dragging = true; GetCursorPos(&it->drag_pt0);
        it->drag_win0 = (POINT){ it->win_x, it->win_y };
        SetCapture(hwnd);
        return 0;
    }
    case WM_LBUTTONUP: {
        int prs = it->prs_hit; bool was_drag = it->dragging;
        it->prs_hit = PIN_HIT_NONE; it->dragging = false;
        if (GetCapture() == hwnd) ReleaseCapture();
        if (was_drag) return 0;
        float dx = (float)GET_X_LPARAM(lp) / sc, dy = (float)GET_Y_LPARAM(lp) / sc;
        int hit = pin_hit_test(it, dx, dy);
        if (prs != PIN_HIT_NONE && prs == hit) {
            if (prs == PIN_HIT_CLOSE) { pin_destroy_item(it); return 0; }
            if (prs == PIN_HIT_COPY)  { pin_copy(it); return 0; }
            if (prs == PIN_HIT_RESET) { pin_apply_scale(it, 1.0f, true); return 0; }
        }
        pin_present(it, true);
        return 0;
    }
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && (it->prs_hit || it->dragging)) {
            it->prs_hit = PIN_HIT_NONE; it->dragging = false; pin_present(it, true);
        }
        return 0;
    case WM_CLOSE: pin_destroy_item(it); return 0;
    case WM_LBUTTONDBLCLK: {
        float dx = (float)GET_X_LPARAM(lp) / sc, dy = (float)GET_Y_LPARAM(lp) / sc;
        if (pin_hit_test(it, dx, dy) == PIN_HIT_NONE) pin_destroy_item(it);
        return 0;
    }
    case WM_RBUTTONUP: {
        POINT pt = { GET_X_LPARAM(lp), GET_Y_LPARAM(lp) };
        ClientToScreen(hwnd, &pt);
        pin_open_menu(it, pt);
        return 0;
    }
    case WM_MOUSEWHEEL: {
        short delta = GET_WHEEL_DELTA_WPARAM(wp);
        if (delta == 0) return 0;
        float steps = (float)delta / (float)WHEEL_DELTA;
        if (GET_KEYSTATE_WPARAM(wp) & MK_CONTROL) pin_apply_opacity(it, it->opacity + steps * 0.08f, true);
        else pin_apply_scale(it, it->scale * expf(steps * 0.10f), true);
        return 0;
    }
    case WM_KEYDOWN: {
        bool ctrl = (GetKeyState(VK_CONTROL) & 0x8000) != 0;
        if (wp == VK_ESCAPE || (ctrl && wp == 'W')) { pin_destroy_item(it); return 0; }
        if (ctrl && wp == 'C') { pin_copy(it); return 0; }
        if (ctrl && wp == 'S') { pin_save_as(it); return 0; }
        if (wp == VK_OEM_PLUS || wp == VK_ADD) { pin_apply_scale(it, it->scale * 1.1f, true); return 0; }
        if (wp == VK_OEM_MINUS || wp == VK_SUBTRACT) { pin_apply_scale(it, it->scale / 1.1f, true); return 0; }
        if (wp == '0' || wp == VK_NUMPAD0) { pin_apply_scale(it, 1.0f, true); return 0; }
        break;
    }
    case WM_TIMER:
        if (wp == PIN_TMR_TOAST) { KillTimer(hwnd, PIN_TMR_TOAST); it->toast[0] = 0; pin_present(it, true); return 0; }
        if (wp == PIN_TMR_COPY)  { KillTimer(hwnd, PIN_TMR_COPY); it->copied = false; pin_present(it, true); return 0; }
        if (wp == PIN_TMR_FADE) {
            double t = (hg_now_sec() - it->fade_t0) / 0.15;
            it->fade = (float)hg_ease(t);
            if (t >= 1.0) { it->fade = 1.0f; KillTimer(hwnd, PIN_TMR_FADE); }
            pin_present(it, false);
            return 0;
        }
        break;
    case WM_DPICHANGED: {
        UINT nd = HIWORD(wp);
        if (nd >= 48u) {
            const RECT *sr = (const RECT *)lp;
            it->dpi = (float)nd;
            if (sr) { it->win_x = sr->left; it->win_y = sr->top; }
            pin_present(it, true);
        }
        return 0;
    }
    case WM_SETTINGCHANGE: {
        bool nd = hx_win_apps_use_dark_theme();
        if (nd != it->dark) { it->dark = nd; pin_present(it, true); }
        return 0;
    }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

// Takes ownership of `m` and its buffers on true; caller frees `m` on false.
static bool pin_open_ui(PinOpenMsg *m) {
    AcquireSRWLockShared(&g_pin_lock); uint64_t cg = g_pin_close_gen; ReleaseSRWLockShared(&g_pin_lock);
    if (m->gen <= cg) return false;
    hx_win_init_once();
    if (!g_pin_cls_reg) {
        WNDCLASSEXW wc = {
            .cbSize = sizeof(wc), .style = CS_DBLCLKS, .lpfnWndProc = pin_wnd_proc,
            .hInstance = GetModuleHandleW(NULL), .lpszClassName = PIN_CLASS,
        };
        if (RegisterClassExW(&wc) || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) g_pin_cls_reg = true;
        else return false;
    }
    while (g_pin_n >= PIN_MAX_OPEN) pin_destroy_item(g_pins[0]);

    POINT cur = { 0, 0 }; (void)GetCursorPos(&cur);
    RECT wa; hg_win_work_area(cur, &wa);
    HWND h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, PIN_CLASS,
                             L"Blood Hex Pinned Screenshot", WS_POPUP,
                             wa.left, wa.top, 160, 120, NULL, NULL, GetModuleHandleW(NULL), NULL);
    if (!h) return false;
    hg_win_apply_layered(h, true);

    PinItem *it = (PinItem *)calloc(1, sizeof(*it));
    if (!it) { DestroyWindow(h); return false; }
    it->hwnd = h; it->px = m->px; it->pw = m->pw; it->ph = m->ph;
    it->orig_w = m->orig_w; it->orig_h = m->orig_h;
    it->path_u8 = m->path_u8; it->path_w = m->path_w; it->gen = m->gen;
    free(m);

    it->dpi = hg_win_dpi(h);
    it->dark = hx_win_apps_use_dark_theme();
    it->scale = 1.0f; it->opacity = 1.0f;
    pin_compute_base(it->orig_w, it->orig_h, wa, it->dpi, &it->base_w, &it->base_h);
    it->card_w = it->base_w; it->card_h = it->base_h;

    float sc = it->dpi / 96.0f;
    int cw = (int)lroundf(it->card_w * sc), ch = (int)lroundf(it->card_h * sc);
    int pad = (int)lroundf(PIN_PAD * sc), stag = (int)lroundf((float)(g_pin_n % 6) * PIN_STAGGER * sc);
    int cx = wa.left + ((wa.right - wa.left) - cw) / 2 + stag;
    int cy = wa.top + ((wa.bottom - wa.top) - ch) / 2 + stag;
    if (cx > wa.right - cw) cx = wa.right - cw;
    if (cx < wa.left) cx = wa.left;
    if (cy > wa.bottom - ch) cy = wa.bottom - ch;
    if (cy < wa.top) cy = wa.top;
    it->win_x = cx - pad; it->win_y = cy - pad;

    SetWindowLongPtrW(h, GWLP_USERDATA, (LONG_PTR)it);
    g_pins[g_pin_n++] = it;
    AcquireSRWLockExclusive(&g_pin_lock);
    bool keep = (it->gen > g_pin_close_gen);
    if (keep) { g_pin_any_hwnd = g_pins[0]->hwnd; g_pin_tid = GetCurrentThreadId(); }
    ReleaseSRWLockExclusive(&g_pin_lock);
    if (!keep) { pin_destroy_item(it); return true; }

    bool rm = hg_reduce_motion();
    it->fade = rm ? 1.0f : 0.0f; it->fade_t0 = hg_now_sec();
#ifdef HEX_WIN_OVERLAY_TEST
    if (!g_pin_test_headless)
#endif
    {
        pin_present(it, true);
        ShowWindow(h, SW_SHOWNOACTIVATE);
        if (!rm) SetTimer(h, PIN_TMR_FADE, 16, NULL);
    }
    return true;
}

// ---- Exported C ABI (exact 2 symbols) ----
uint64_t hex_mac_pin_open(const uint8_t *path, uint64_t path_len) {
    if (!path || path_len == 0 || path_len > PIN_PATH_CAP || memchr(path, 0, (size_t)path_len)) return 0u;
    wchar_t *wp = hx_utf8_to_wide(path, path_len);
    if (!wp || !wp[0]) { free(wp); return 0u; }
    uint32_t ow = 0, oh = 0, pw = 0, ph = 0;
    uint8_t *px = pin_decode_file(wp, &ow, &oh, &pw, &ph);
    if (!px) { free(wp); return 0u; }
    char *u8 = (char *)malloc((size_t)path_len + 1u);
    PinOpenMsg *m = (PinOpenMsg *)calloc(1, sizeof(*m));
    if (!u8 || !m) { free(u8); free(m); free(px); free(wp); return 0u; }
    memcpy(u8, path, (size_t)path_len); u8[path_len] = '\0';

    AcquireSRWLockExclusive(&g_pin_lock);
    uint64_t gen = ++g_pin_seq;
    HWND anchor = g_pin_any_hwnd; DWORD tid = g_pin_tid;
    ReleaseSRWLockExclusive(&g_pin_lock);

    *m = (PinOpenMsg){ px, pw, ph, ow, oh, u8, wp, gen };
    if (anchor && tid && tid != GetCurrentThreadId()) {
        if (!PostMessageW(anchor, PIN_WM_OPEN, 0, (LPARAM)m)) { pin_free_msg(m); return 0u; }
        return 1u;
    }
    if (!pin_open_ui(m)) { pin_free_msg(m); return 0u; }
    return 1u;
}

uint64_t hex_mac_pin_close_all(void) {
    AcquireSRWLockExclusive(&g_pin_lock);
    uint64_t gen = ++g_pin_seq; g_pin_close_gen = gen;
    HWND anchor = g_pin_any_hwnd; DWORD tid = g_pin_tid;
    ReleaseSRWLockExclusive(&g_pin_lock);
    if (!anchor) return 1u;
    if (tid && tid != GetCurrentThreadId()) {
        (void)PostMessageW(anchor, PIN_WM_CLOSE_ALL, (WPARAM)gen, 0);
        return 1u;
    }
    pin_close_all_ui(gen);
    return 1u;
}
