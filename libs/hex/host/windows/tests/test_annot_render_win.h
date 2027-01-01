// Included exclusively by test_annot_win.c.
// Offscreen production-draw PNG renderer for visual inspection of Windows 11 Annotate
// (capsule states, Send-to picker, live ink/laser canvas, and annot_media frame/sheet).
#ifndef HEX_TEST_ANNOT_RENDER_WIN_H
#define HEX_TEST_ANNOT_RENDER_WIN_H

static void fill_backdrop(uint8_t *dst, int w, int h, bool dark) {
    for (int y = 0; y < h; y++) {
        float v = (float)y / (float)(h > 1 ? h - 1 : 1);
        for (int x = 0; x < w; x++) {
            float u = (float)x / (float)(w > 1 ? w - 1 : 1);
            float g1 = expf(-((u - 0.28f) * (u - 0.28f) * 6.0f + (v - 0.35f) * (v - 0.35f) * 5.0f));
            float g2 = expf(-((u - 0.78f) * (u - 0.78f) * 7.0f + (v - 0.72f) * (v - 0.72f) * 6.0f));
            float r = dark ? (18 + 16 * u + 28 * g1 + 42 * g2) : (212 + 18 * u - 26 * g1 + 16 * g2);
            float g = dark ? (24 + 18 * v + 68 * g1 + 36 * g2) : (222 + 12 * (1 - v) - 8 * g1 + 4 * g2);
            float b = dark ? (42 + 26 * (1 - v) + 120 * g1 + 92 * g2) : (238 + 10 * v + 14 * g1 - 12 * g2);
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

// ---- 6. Offscreen production-draw PNG rendering ----
static void make_sample_card(const char *path, int w, int h) {
    HgGfx g = { 0 }; HgSurface s = { 0 };
    CHECK(hg_surf_ensure(&s, w, h) && hg_gfx_begin(&g, &s, 96.0f));
    hg_fill_rrect_vgrad(&g, hg_rc(0, 0, (float)w, (float)h), 0, hg_rgba(0x182034u, 1), hg_rgba(0x0E121Eu, 1));
    hg_fill_rrect(&g, hg_rc(36, 36, (float)w - 72, (float)h - 72), 14, hg_rgba(0x21283Bu, 0.94f));
    hg_stroke_rrect(&g, hg_rc(36.5f, 36.5f, (float)w - 73, (float)h - 73), 14, 1, hg_rgba(0xFFFFFFu, 0.12f));
    hg_draw_text(&g, L"Pipeline latency (ms) - synthetic fixture", hg_rc(64, 58, 520, 28), 18, 600u, hg_gray(242, 1), 0, 2, 0, 0);
    hg_draw_text(&g, L"p50 and p95 across 6 local builds", hg_rc(64, 86, 400, 20), 12.5f, 400u, hg_gray(165, 1), 0, 2, 0, 0);
    float vals[6] = { 0.72f, 0.54f, 0.86f, 0.44f, 0.33f, 0.24f };
    float base_y = (float)h - 86.0f, span_h = (float)h - 220.0f, bw = ((float)w - 160.0f) / 6.0f;
    for (int i = 0; i < 6; i++) {
        float bh = vals[i] * span_h, bx = 80.0f + i * bw;
        hg_fill_rrect_vgrad(&g, hg_rc(bx, base_y - bh, bw * 0.62f, bh), 8,
                            i == 5 ? hg_rgba(0x4ADE80u, 1) : hg_rgba(0x6E8BFFu, 1),
                            i == 5 ? hg_rgba(0x16A34Au, 0.9f) : hg_rgba(0x3B5BDBu, 0.9f));
    }
    CHECK(hg_gfx_end(&g)); GdiFlush();
    CHECK(save_png_u8(path, s.bits, (uint32_t)w, (uint32_t)h, true));
    hg_surf_free(&s); hg_gfx_free(&g);
}
static void seed_meter(AcMeter *m, double rms) {
    for (int i = 0; i < 40; i++) {
        double wave = rms * (0.35 + 0.65 * (0.5 + 0.5 * sin(i * 0.45)));
        ac_meter_feed(m, wave); (void)ac_meter_step(m, 0.012);
    }
}
static void draw_cap_tile(HgGfx *g, uint8_t *bg, int bw, int bh, float dpi, float ox, float oy, float box_w,
                          AcView *cv, const wchar_t *cap) {
    cv->stage.alpha = hg_at(1.0); cv->stage.scale = hg_at(1.0); cv->stage.rise = hg_at(0.0);
    (void)ac_view_layout(cv, g, AC_SAVED_MAX_W, false);
    if (cv->mode == AC_SENT && cv->undo_window_ms > 0) {
        AcElem *ue = ac_find_live(cv, AC_HIT_UNDO);
        if (ue) ue->value = hg_unit(((double)cv->undo_until_ms - cv->clock * 1000.0) / (double)cv->undo_window_ms);
    }
    if (cv->drop_open) { cv->picker.open = cv->picker.turn = hg_at(1.0); cv->picker.tick = hg_at(cv->picker.always_checked || cv->picker.shift_held ? 1.0 : 0.0); }
    float sc = dpi / 96.0f, wh = (float)cv->stage.h.x + AC_PAD_TOP + AC_PAD_BOT;
    HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, (int)lroundf(box_w * sc), (int)lroundf(wh * sc)) && hg_gfx_begin(g, &sf, dpi));
    hx_ac_view_draw(cv, g, box_w, wh, dpi, true);
    if (cap) hg_draw_text(g, cap, hg_rc(0, 4, box_w, 14), 10.0f, 600u,
                          cv->dark ? hg_rgba(0xFFFFFFu, 0.62f) : hg_rgba(0x0A0A10u, 0.58f), 2, 2, 0, 0);
    CHECK(hg_gfx_end(g)); GdiFlush();
    blit_pbgra(bg, bw, bh, &sf, (int)lroundf(ox * sc), (int)lroundf(oy * sc));
    hg_surf_free(&sf);
}
static void render_capsule_sheet(const char *out, const AwImg *thumb, bool dark, float dpi) {
    float sc = dpi / 96.0f, W = 1040.0f, H = 500.0f;
    int bw = (int)lroundf(W * sc), bh = (int)lroundf(H * sc);
    uint8_t *bg = (uint8_t *)malloc((size_t)bw * bh * 4u); CHECK(bg != NULL);
    fill_backdrop(bg, bw, bh, dark);
    HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    AcView cv;
    // Left column: recording, pen latched, laser held, discard confirm, processing
    for (int r = 0; r < 5; r++) {
        ac_view_init(&cv, dark); cv.clock = 1.35;
        if (r < 4) {
            cv.mode = AC_REC; cv.rec_live = true; cv.elapsed_ms = r == 3 ? 64200 : 14800;
            seed_meter(&cv.meter, r == 2 ? 0.09 : 0.06);
            if (r == 1) { cv.pen.on = hg_at(1); cv.pen.depth = hg_at(0.35); }
            if (r == 2) { cv.pen.on = hg_at(1); cv.pen.depth = hg_at(1.0); cv.pen.laser = hg_at(1.0); }
            if (r == 3) cv.confirm_discard = true;
        } else { cv.mode = AC_PROCESSING; ac_set_wstr(&cv.title, L"Transcribing\u2026"); }
        const wchar_t *lbl[5] = { L"RECORDING (LIVE WAVEFORM)", L"PEN MODE LATCHED", L"LASER HELD (SHIFT+ALT)", L"DISCARD CONFIRM", L"PROCESSING" };
        draw_cap_tile(&g, bg, bw, bh, dpi, 10, 14 + r * 94.0f, 400, &cv, lbl[r]);
        ac_view_free(&cv);
    }
    // Right column: saved (send split), saved (no sessions, copied), sending, sent (always + undo), error
    const wchar_t *sess = L"#meta\tscope=github.com\ns1\tFix glass rim\tD:\\work\\blood-hex\t1\tSite rule\n";
    for (int r = 0; r < 5; r++) {
        ac_view_init(&cv, dark); cv.clock = 2.1;
        if (r == 0) {
            cv.mode = AC_SAVED; ac_set_wstr(&cv.title, L"Tighten the top specular highlight on the pill");
            cv.thumb_slot = true; cv.thumb_in = hg_at(1); cv.thumb = *thumb;
            AcParsedSessions ps; ac_parse_sessions_tsv(sess, &ps); ac_picker_take(&cv.picker, &ps); ac_parsed_free(&ps);
        } else if (r == 1) {
            cv.mode = AC_SAVED; ac_set_wstr(&cv.title, L"Saved"); ac_set_wstr(&cv.detail, L"3 keyframes");
            cv.thumb_slot = true; cv.thumb_in = hg_at(1); cv.thumb = *thumb; cv.copied = true;
        } else if (r == 2) {
            cv.mode = AC_SENDING; ac_set_wstr(&cv.title, L"Sending to Fix glass rim\u2026");
        } else if (r == 3) {
            cv.mode = AC_SENT; ac_set_wstr(&cv.title, L"Sent to Fix glass rim");
            cv.always_state = 1; cv.undo_window_ms = 12000; cv.undo_until_ms = 10000;
        } else {
            cv.mode = AC_ERROR; ac_set_wstr(&cv.title, L"Could not reach OpenCode session");
        }
        const wchar_t *lbl[5] = { L"SAVED (THUMBNAIL + SEND SPLIT)", L"SAVED (NO SESSIONS, COPIED)", L"SENDING", L"SENT (ALWAYS + UNDO RING)", L"ERROR" };
        draw_cap_tile(&g, bg, bw, bh, dpi, 410, 14 + r * 94.0f, 620, &cv, lbl[r]);
        if (r == 0 || r == 1) cv.thumb = (AwImg){ 0 }; // borrowed
        ac_view_free(&cv);
    }
    CHECK(save_png_u8(out, bg, (uint32_t)bw, (uint32_t)bh, true));
    free(bg); hg_gfx_free(&g);
}
static void render_picker_sheet(const char *out, const AwImg *thumb, bool dark, float dpi) {
    float sc = dpi / 96.0f, W = 1080.0f, H = 408.0f;
    int bw = (int)lroundf(W * sc), bh = (int)lroundf(H * sc);
    uint8_t *bg = (uint8_t *)malloc((size_t)bw * bh * 4u); CHECK(bg != NULL);
    fill_backdrop(bg, bw, bh, dark);
    HgGfx g = { 0 }; CHECK(hg_gfx_ensure(&g));
    const wchar_t *sess =
        L"#meta\tscope=github.com\n"
        L"s1\tWindows Annotate\tD:\\work\\blood-hex\t1\tSite rule\n"
        L"s2\tHUD shader polish\tD:\\work\\blood-hex\t0\t\n"
        L"s3\tRelease notes\tD:\\work\\docs\t0\t\n"
        L"s4\tAudio ring bench\tD:\\work\\hex-dsp\t0\t\n";
    for (int i = 0; i < 2; i++) {
        AcView cv; ac_view_init(&cv, dark); cv.clock = 0.2; cv.mode = AC_SAVED;
        ac_set_wstr(&cv.title, L"Check this bar spike");
        cv.thumb_slot = true; cv.thumb_in = hg_at(1); cv.thumb = *thumb;
        AcParsedSessions ps; ac_parse_sessions_tsv(sess, &ps); ac_picker_take(&cv.picker, &ps); ac_parsed_free(&ps);
        cv.drop_open = true; ac_picker_reset_open(&cv.picker, 0.0);
        if (i == 1) { wcscpy(cv.picker.query, L"blood"); ac_picker_refilter(&cv.picker); cv.picker.selected = 1; cv.picker.always_checked = true; }
        draw_cap_tile(&g, bg, bw, bh, dpi, 10 + i * 530.0f, 12, 530, &cv,
                      i == 0 ? L"SEND-TO PICKER (SUGGESTED + RECENT)" : L"FILTERED + ALWAYS SEND ENABLED");
        cv.thumb = (AwImg){ 0 }; ac_view_free(&cv);
    }
    CHECK(save_png_u8(out, bg, (uint32_t)bw, (uint32_t)bh, true));
    free(bg); hg_gfx_free(&g);
}
static void render_canvas_preview(const char *out, const char *card_png, float dpi) {
    float sc = dpi / 96.0f, W = 800.0f, H = 450.0f;
    int bw = (int)lroundf(W * sc), bh = (int)lroundf(H * sc);
    AwImg card = load_png_u8(card_png); CHECK(card.px != NULL);
    HgGfx g = { 0 }; HgSurface sf = { 0 };
    CHECK(hg_surf_ensure(&sf, bw, bh) && hg_gfx_begin(&g, &sf, dpi));
    hg_draw_pbgra(&g, card.px, card.w, card.h, hg_rc(0, 0, W, H), 0, true, 1.0f);
    // Start edge glow (at peak 200 ms), fading ink, active ink + pen cursor, 420 ms laser beam, pointer dot
    ao_draw_glow(&g, W, H, ao_glow_alpha(200));
    AoStroke *fade = (AoStroke *)calloc(1, sizeof(*fade)), *ink = (AoStroke *)calloc(1, sizeof(*ink)), *las = (AoStroke *)calloc(1, sizeof(*las));
    for (int i = 0; i <= 20; i++) { float u = i / 20.0f; ao_stroke_push(fade, (HgPt){ 90 + u * 180, 340 + sinf(u * 6.28f) * 14 }, (uint64_t)i * 10); }
    for (int i = 0; i <= 28; i++) {
        float a = (float)(i / 28.0 * 2.0 * HG_PI * 0.92 - 0.6);
        ao_stroke_push(ink, (HgPt){ 355 + cosf(a) * 62, 235 + sinf(a) * 88 }, (uint64_t)i * 12);
    }
    for (int i = 0; i <= 24; i++) {
        float u = i / 24.0f;
        ao_stroke_push(las, (HgPt){ 470 + u * 210, 310 - sinf(u * 3.1f) * 115 }, (uint64_t)(u * 380));
    }
    ao_draw_ink(&g, fade, 0.42f);
    ao_draw_ink(&g, ink, 1.0f);
    ao_draw_laser(&g, las, 380);
    ao_draw_pointer(&g, (HgPt){ 695, 305 });
    HgPt tip = ink->pts[ink->n - 1];
    ao_draw_pen_cursor_art(&g, tip.x - 3.5f, tip.y - 28.5f);
    ao_stroke_free(fade); ao_stroke_free(ink); ao_stroke_free(las);
    // Floating recording capsule centered at top
    AcView cv; ac_view_init(&cv, true); cv.mode = AC_REC; cv.rec_live = true; cv.elapsed_ms = 9400; cv.clock = 0.8;
    cv.pen.on = hg_at(1); cv.pen.depth = hg_at(0.85); seed_meter(&cv.meter, 0.08);
    cv.stage.alpha = cv.stage.scale = hg_at(1); cv.stage.rise = hg_at(0);
    (void)ac_view_layout(&cv, &g, AC_SAVED_MAX_W, false);
    hx_ac_view_draw(&cv, &g, W, 120, dpi, true);
    ac_view_free(&cv);
    CHECK(hg_gfx_end(&g)); GdiFlush();
    CHECK(save_png_u8(out, sf.bits, (uint32_t)bw, (uint32_t)bh, true));
    hg_surf_free(&sf); hg_gfx_free(&g); aw_img_free(&card);
}
static void render_all(const char *dir) {
    CreateDirectoryA(dir, NULL);
    char card[512], mf[512], mc[512], ms[512], p[512];
    snprintf(card, sizeof card, "%s\\_card.png", dir);
    snprintf(mf, sizeof mf, "%s\\annot_media_frame.png", dir);
    snprintf(mc, sizeof mc, "%s\\_crop.png", dir);
    snprintf(ms, sizeof ms, "%s\\annot_media_sheet.png", dir);
    make_sample_card(card, 960, 540);
    const char *sts =
        "0\t10\t960\t540\thighlight\tyellow\t22\t650,1320,0,4600,1320,10\n"
        "0\t10\t960\t540\trect\t#FF3B30\t4.5\t3350,2400,0,4650,8600,10\n"
        "0\t10\t960\t540\tarrow\tcyan\t4.5\t6200,3200,0,4800,4200,10\n"
        "0\t10\t960\t540\tellipse\tgreen\t4.5\t7500,6300,0,8900,8700,10\n"
        "0\t10\t960\t540\tfreehand\torange\t4.5\t850,8900,0,1800,9100,5,2900,8850,10\n";
    const char *bgs = "1\t0.335\t0.24\t0.465\t0.86\n2\t0.75\t0.63\t0.89\t0.87\nm3\t0.065\t0.11\t0.46\t0.16\n";
    CHECK(hex_mac_annot_render_frame((const uint8_t *)card, strlen(card), (const uint8_t *)mf, strlen(mf),
                                     0, 0, 1, 1, (const uint8_t *)sts, strlen(sts), (const uint8_t *)bgs, strlen(bgs)) == 1);
    CHECK(hex_mac_annot_render_frame((const uint8_t *)card, strlen(card), (const uint8_t *)mc, strlen(mc),
                                     0.25, 0.15, 0.92, 0.92, (const uint8_t *)sts, strlen(sts), (const uint8_t *)bgs, strlen(bgs)) == 1);
    char cells[2048];
    snprintf(cells, sizeof cells, "1\t16\t56\t440\t248\t%s\n2\t472\t56\t440\t248\t%s\n3\t16\t320\t440\t248\t%s\n4\t472\t320\t440\t248\t%s\\missing.png\n",
             mf, mc, card, dir);
    CHECK(hex_mac_annot_render_contact_sheet(928, 584, (const uint8_t *)cells, strlen(cells),
                                             (const uint8_t *)"annot-2026-12-26-sample", 23, (const uint8_t *)ms, strlen(ms)) == 1);
    AwImg thumb = { 0 };
    {
        IWICImagingFactory *fac = aw_make_factory();
        wchar_t *mw = aw_path_wide((const uint8_t *)mf, strlen(mf));
        CHECK(fac && mw && aw_load_image(fac, mw, (const uint8_t *)mf, strlen(mf), 240u, &thumb));
        free(mw); AW_REL(fac);
    }
    snprintf(p, sizeof p, "%s\\annot_capsule_dark_100.png", dir);  render_capsule_sheet(p, &thumb, true, 96);
    snprintf(p, sizeof p, "%s\\annot_capsule_dark_150.png", dir);  render_capsule_sheet(p, &thumb, true, 144);
    snprintf(p, sizeof p, "%s\\annot_capsule_light_100.png", dir); render_capsule_sheet(p, &thumb, false, 96);
    snprintf(p, sizeof p, "%s\\annot_capsule_light_150.png", dir); render_capsule_sheet(p, &thumb, false, 144);
    snprintf(p, sizeof p, "%s\\annot_picker_dark_150.png", dir);   render_picker_sheet(p, &thumb, true, 144);
    snprintf(p, sizeof p, "%s\\annot_picker_light_150.png", dir);  render_picker_sheet(p, &thumb, false, 144);
    snprintf(p, sizeof p, "%s\\annot_canvas_dark_150.png", dir);   render_canvas_preview(p, card, 144);
    aw_img_free(&thumb);
    DeleteFileA(card); DeleteFileA(mc);
    printf("rendered 9 PNGs into %s\n", dir);
}

#endif
