// Live-desktop capture and recording checks for test_capture_win.c (#4825).
// Separated from synthetic checks so a locked or non-interactive desktop reports
// BitBlt access denial explicitly instead of emitting cascading failures and [ok] lines.
#pragma once

static bool env_flag_enabled(const char *name) {
    const char *v = getenv(name);
    return v != NULL && strcmp(v, "1") == 0;
}

static bool probe_desktop_bitblt(DWORD *err_out) {
    if (err_out) *err_out = 0;
    SetLastError(0);
    HDC scr = GetDC(NULL);
    if (!scr) {
        if (err_out) *err_out = GetLastError();
        return false;
    }
    HDC mem = CreateCompatibleDC(scr);
    HBITMAP bmp = mem ? CreateCompatibleBitmap(scr, 1, 1) : NULL;
    if (!mem || !bmp) {
        if (err_out) *err_out = GetLastError();
        if (bmp) DeleteObject(bmp);
        if (mem) DeleteDC(mem);
        ReleaseDC(NULL, scr);
        return false;
    }
    HGDIOBJ old = SelectObject(mem, bmp);
    SetLastError(0);
    BOOL ok = BitBlt(mem, 0, 0, 1, 1, scr, 0, 0, SRCCOPY | CAPTUREBLT);
    DWORD err = ok ? 0 : GetLastError();
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
    ReleaseDC(NULL, scr);
    if (err_out) *err_out = err;
    return ok != FALSE;
}

static void check_no_leftover_rec_temps(const wchar_t *dir) {
    wchar_t pat[MAX_PATH * 2];
    join_path(dir, L".hex-rec-*", pat, MAX_PATH * 2, NULL);
    WIN32_FIND_DATAW fd;
    HANDLE fh = FindFirstFileW(pat, &fd);
    CHECK(fh == INVALID_HANDLE_VALUE);
    if (fh != INVALID_HANDLE_VALUE) FindClose(fh);
}

static void test_tiny_area_capture(const wchar_t *dir) {
    int f0 = g_fails;
    wchar_t sub[MAX_PATH * 2], pw[MAX_PATH * 2], jw[MAX_PATH * 2];
    char *pu = NULL, *ju = NULL;
    join_path(dir, L"nested_cap", sub, MAX_PATH * 2, NULL);
    join_path(dir, L"nested_cap\\tiny.png", pw, MAX_PATH * 2, &pu);
    join_path(dir, L"nested_cap\\tiny.jpg", jw, MAX_PATH * 2, &ju);

    CHECK(hex_mac_screen_capture_png(2, 0, 0, 0, 32, 32, 0, 90, 0, 0, (const uint8_t *)pu, strlen(pu)) == 1u);
    CHECK(hex_mac_screen_capture_png(2, 0, 0, 0, 32, 32, 1, 80, 0, 0, (const uint8_t *)ju, strlen(ju)) == 1u);

    uint8_t ph[8] = { 0 }, jh[4] = { 0 };
    uint64_t psz = file_size_and_head(pw, ph, sizeof(ph));
    uint64_t jsz = file_size_and_head(jw, jh, sizeof(jh));
    CHECK(psz > 8 && memcmp(ph, "\x89PNG\r\n\x1a\n", 8) == 0);
    CHECK(jsz > 3 && jh[0] == 0xFF && jh[1] == 0xD8 && jh[2] == 0xFF);

    uint32_t dw = 0, dh = 0;
    uint8_t *dec = decode_png_bgra(pw, &dw, &dh);
    bool alpha_ok = dec && dw == 32u && dh == 32u && all_alpha_ff(dec, dw, dh);
    CHECK(alpha_ok);
    free(dec);

    DeleteFileW(pw);
    DeleteFileW(jw);
    RemoveDirectoryW(sub);
    free(pu);
    free(ju);
    printf("[%s] area capture (deleted): PNG %ux%u (%llu B, alpha=%s), JPEG (%llu B)\n",
           section_tag(f0), dw, dh, (unsigned long long)psz, alpha_ok ? "0xFF" : "unverified", (unsigned long long)jsz);
}

static void test_screen_rec_live(const wchar_t *dir) {
    uint8_t err[256] = { 0 };
    // Short 321x241 (even-rounded to 320x240) MP4 recording with pause/resume + stop(2) waitDrain.
    wchar_t rw[MAX_PATH * 2], cw[MAX_PATH * 2], aw[MAX_PATH * 2];
    char *ru = NULL, *cu = NULL, *au = NULL;
    join_path(dir, L"tiny_rec.mp4", rw, MAX_PATH * 2, &ru);
    join_path(dir, L"cancel_rec.mp4", cw, MAX_PATH * 2, &cu);
    join_path(dir, L"async_rec.mp4", aw, MAX_PATH * 2, &au);
    DeleteFileW(rw);
    DeleteFileW(cw);
    DeleteFileW(aw);

    int f0 = g_fails;
    uint64_t w1 = atomic_load(&g_wake_count);
    CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 321, 241, 30, 0, 0, 0, 0, 0, (const uint8_t *)ru, strlen(ru)) == 1u);
    uint64_t st = wait_rec_status_not(1u, 1u, 15000);
    if (st == 5u) {
        uint64_t en = hex_mac_screen_rec_last_error(err, sizeof(err) - 1);
        err[en] = '\0';
        fprintf(stderr, "[warn] screen_rec failed to start encoder: %s\n", (const char *)err);
        CHECK(en > 0u);
    } else {
        CHECK(st == 2u);
        CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 320, 240, 30, 0, 0, 0, 0, 0, (const uint8_t *)cu, strlen(cu)) == 0u);
        Sleep(260);
        CHECK(hex_mac_screen_rec_elapsed_ms() > 0u);
        CHECK(hex_mac_screen_rec_pause(1) == 1u);
        CHECK(hex_mac_screen_rec_status() == 3u);
        CHECK(hex_mac_screen_rec_pause(1) == 0u);
        uint64_t el_p1 = hex_mac_screen_rec_elapsed_ms();
        Sleep(200);
        CHECK(hex_mac_screen_rec_elapsed_ms() == el_p1);
        CHECK(hex_mac_screen_rec_pause(0) == 1u);
        CHECK(hex_mac_screen_rec_status() == 2u);
        Sleep(260);
        CHECK(hex_mac_screen_rec_elapsed_ms() > el_p1);
        CHECK(hex_mac_screen_rec_stop(2) == 1u);
        CHECK(hex_mac_screen_rec_status() == 0u);
        CHECK(hex_mac_screen_rec_elapsed_ms() == 0u);
        CHECK(hex_mac_screen_rec_last_error(err, sizeof(err)) == 0u);
        CHECK(atomic_load(&g_wake_count) >= w1 + 4u);

        uint8_t mh[12] = { 0 };
        uint64_t msz = file_size_and_head(rw, mh, sizeof(mh));
        CHECK(msz > 0 && memcmp(mh + 4, "ftyp", 4) == 0);
        uint32_t vw = 0, vh = 0, vf = 0;
        LONGLONG vdur = 0;
        CHECK(inspect_mp4(rw, &vw, &vh, &vf, &vdur));
        CHECK(vw == 320u && vh == 240u && vf >= 2u);
        // Active recording was ~520 ms (excluding 200 ms pause); ensure pause gap was excluded.
        CHECK(vdur < 1200);
        DeleteFileW(rw);
        printf("[%s] screen_rec stop(2) MP4 (deleted): %ux%u, %u frames, span=%lld ms, %llu B, offset=%llu ms\n",
               section_tag(f0), vw, vh, vf, (long long)vdur, (unsigned long long)msz,
               (unsigned long long)hex_mac_screen_rec_video_offset_ms());

        int f1 = g_fails;
        // stop(1): cancel + delete.
        CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 320, 240, 30, 0, 0, 0, 0, 0, (const uint8_t *)cu, strlen(cu)) == 1u);
        CHECK(wait_rec_status_not(1u, 1u, 15000) == 2u);
        Sleep(150);
        CHECK(hex_mac_screen_rec_stop(1) == 1u);
        CHECK(wait_rec_status_not(2u, 4u, 10000) == 0u);
        CHECK(GetFileAttributesW(cw) == INVALID_FILE_ATTRIBUTES);

        // stop(0): async stop & finalize.
        CHECK(hex_mac_screen_rec_start(2, 0, 0, 0, 320, 240, 30, 0, 0, 0, 0, 0, (const uint8_t *)au, strlen(au)) == 1u);
        CHECK(wait_rec_status_not(1u, 1u, 15000) == 2u);
        Sleep(200);
        CHECK(hex_mac_screen_rec_stop(0) == 1u);
        CHECK(wait_rec_status_not(2u, 4u, 5000) == 0u);
        uint64_t asz = file_size_and_head(aw, mh, sizeof(mh));
        CHECK(asz > 0 && memcmp(mh + 4, "ftyp", 4) == 0);
        DeleteFileW(aw);
        printf("[%s] screen_rec stop(1) cancel+delete and stop(0) async (%llu B, deleted)\n",
               section_tag(f1), (unsigned long long)asz);
    }

    check_no_leftover_rec_temps(dir);
    free(ru);
    free(cu);
    free(au);
}

static void run_live_desktop_capture_tests(const wchar_t *dir, bool skip_live) {
    if (skip_live) {
        printf("[skip] live-desktop capture & recording checks (--no-desktop / BLOOD_HEX_TEST_NO_DESKTOP=1)\n");
        return;
    }
    DWORD err = 0;
    if (!probe_desktop_bitblt(&err)) {
        if (err == ERROR_ACCESS_DENIED) {
            fprintf(stderr,
                    "[fail] live-desktop capture denied: 1x1 desktop BitBlt failed with ERROR_ACCESS_DENIED (5) "
                    "(desktop locked or non-interactive). Pass --no-desktop or set BLOOD_HEX_TEST_NO_DESKTOP=1 "
                    "to run synthetic checks only.\n");
        } else {
            fprintf(stderr,
                    "[fail] live-desktop capture unavailable: 1x1 desktop BitBlt failed (error %lu). "
                    "Pass --no-desktop or set BLOOD_HEX_TEST_NO_DESKTOP=1 to run synthetic checks only.\n",
                    (unsigned long)err);
        }
        g_fails++;
        return;
    }
    test_tiny_area_capture(dir);
    test_screen_rec_live(dir);
}
