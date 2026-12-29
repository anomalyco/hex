// Helpers for thumb_stack_win.c, kept in a header so the .c stays within the 800-line budget.
#ifndef THUMB_STACK_WIN_HELPERS_H
#define THUMB_STACK_WIN_HELPERS_H

// ---- Fast 3-pass separable box blur for cover & hover variants (PBGRA) ----
static void ts_blur_pass(const uint8_t *src, uint8_t *dst, int w, int h, int r, bool horiz) {
    int outer = horiz ? h : w, inner = horiz ? w : h, div = 2 * r + 1;
    for (int o = 0; o < outer; o++) {
        int sum[4] = { 0, 0, 0, 0 };
        for (int k = -r; k <= r; k++) {
            int i = k < 0 ? 0 : (k >= inner ? inner - 1 : k);
            const uint8_t *p = src + ((size_t)(horiz ? o * w + i : i * w + o)) * 4u;
            sum[0] += p[0]; sum[1] += p[1]; sum[2] += p[2]; sum[3] += p[3];
        }
        for (int i = 0; i < inner; i++) {
            uint8_t *d = dst + ((size_t)(horiz ? o * w + i : i * w + o)) * 4u;
            d[0] = (uint8_t)(sum[0] / div); d[1] = (uint8_t)(sum[1] / div);
            d[2] = (uint8_t)(sum[2] / div); d[3] = (uint8_t)(sum[3] / div);
            int i0 = i - r; if (i0 < 0) i0 = 0;
            int i1 = i + r + 1; if (i1 >= inner) i1 = inner - 1;
            const uint8_t *p0 = src + ((size_t)(horiz ? o * w + i0 : i0 * w + o)) * 4u;
            const uint8_t *p1 = src + ((size_t)(horiz ? o * w + i1 : i1 * w + o)) * 4u;
            for (int c = 0; c < 4; c++) sum[c] += (int)p1[c] - (int)p0[c];
        }
    }
}

static uint8_t *ts_make_blurred(const uint8_t *src, uint32_t sw, uint32_t sh,
                                uint32_t dw, uint32_t dh, float zoom, int rad) {
    size_t sz = (size_t)dw * dh * 4u;
    uint8_t *a = (uint8_t *)malloc(sz), *b = (uint8_t *)malloc(sz);
    if (!a || !b) { free(a); free(b); return NULL; }
    float sc = zoom > 1.0f ? fmaxf((float)dw * zoom / (float)sw, (float)dh * zoom / (float)sh)
                           : fminf((float)dw / (float)sw, (float)dh / (float)sh);
    float ox = ((float)sw - (float)dw / sc) * 0.5f, oy = ((float)sh - (float)dh / sc) * 0.5f;
    for (uint32_t y = 0; y < dh; y++) {
        int sy = (int)hg_clampf(oy + ((float)y + 0.5f) / sc, 0.0f, (float)(sh - 1u));
        for (uint32_t x = 0; x < dw; x++) {
            int sx = (int)hg_clampf(ox + ((float)x + 0.5f) / sc, 0.0f, (float)(sw - 1u));
            memcpy(a + ((size_t)y * dw + x) * 4u, src + ((size_t)sy * sw + sx) * 4u, 4u);
        }
    }
    for (int p = 0; p < 3; p++) { ts_blur_pass(a, b, (int)dw, (int)dh, rad, true); ts_blur_pass(b, a, (int)dw, (int)dh, rad, false); }
    free(b); return a;
}

static HgRect ts_fit_rect(uint32_t sw, uint32_t sh, HgRect box) {
    float bw = hg_rw(box), bh = hg_rh(box);
    if (!sw || !sh || bw <= 0 || bh <= 0) return hg_rc(0, 0, 0, 0);
    float sc = fminf(bw / (float)sw, bh / (float)sh);
    float fw = (float)sw * sc, fh = (float)sh * sc;
    return hg_rc(box.l + (bw - fw) * 0.5f, box.t + (bh - fh) * 0.5f, fw, fh);
}

static void ts_fmt_dur(double sec, wchar_t *out, size_t cap) {
    uint64_t ms = sec > 0.0 ? (uint64_t)llround(sec * 1000.0) : 0u;
    uint64_t s = (ms + 999u) / 1000u;
    _snwprintf(out, cap, L"%llu:%02llu", (unsigned long long)(s / 60u), (unsigned long long)(s % 60u));
    out[cap - 1] = 0;
}

static void ts_fmt_size(uint64_t bytes, wchar_t *out, size_t cap) {
    double mb = (double)bytes / 1000000.0;
    if (mb < 1.0) _snwprintf(out, cap, L"%.0f KB", fmax(1.0, ceil((double)bytes / 1000.0)));
    else if (mb < 1000.0) _snwprintf(out, cap, L"%.0f MB", round(mb));
    else _snwprintf(out, cap, L"%.1f GB", mb / 1000.0);
    out[cap - 1] = 0;
}

static bool ts_confirm_delete(const TsCard *c) {
#ifdef HEX_WIN_OVERLAY_TEST
    if (ts_headless()) return g_ts_test_confirm_rc;
#endif
    wchar_t no_dlg[8];
    DWORD env_len = GetEnvironmentVariableW(L"BLOOD_HEX_NO_DIALOG", no_dlg, 8u);
    if (env_len == 1u && no_dlg[0] == L'1') return false;
    HWINSTA winsta = GetProcessWindowStation();
    USEROBJECTFLAGS uoi;
    memset(&uoi, 0, sizeof(uoi));
    if (!winsta || !GetUserObjectInformationW(winsta, UOI_FLAGS, &uoi, (DWORD)sizeof(uoi), NULL)) return false;
    if ((uoi.dwFlags & WSF_VISIBLE) == 0) return false;
    const wchar_t *name = (c && c->path_w) ? c->path_w : L"";
    for (const wchar_t *p = name; *p; p++) {
        if (*p == L'\\' || *p == L'/') name = p + 1;
    }
    wchar_t body[512];
    if (name[0]) _snwprintf(body, 512, L"Move this file to the Recycle Bin?\n\n%ls", name);
    else _snwprintf(body, 512, L"Move this file to the Recycle Bin?");
    body[511] = 0;
    int rc = MessageBoxW(NULL, body, L"Move to Recycle Bin",
                         MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST);
    return rc == IDOK;
}

#endif
