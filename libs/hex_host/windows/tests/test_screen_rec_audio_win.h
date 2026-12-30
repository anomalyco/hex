// Pure C11 unit checks for screen_rec_audio_win.h (included by test_capture_win.c).
// Expects CHECK, g_fails, section_tag, and <stdio.h> from the including file.
#ifndef HEX_TEST_SCREEN_REC_AUDIO_WIN_H
#define HEX_TEST_SCREEN_REC_AUDIO_WIN_H

static void test_screen_rec_audio_plan(void) {
    int f0 = g_fails;
    const int64_t ms = INT64_C(10000);

    // Format and exact 20 ms chunk math (48 kHz, stereo, 16-bit PCM).
    CHECK(HX_REC_SILENCE_BYTES == 3840u);
    CHECK(((int64_t)HX_REC_SILENCE_FRAMES * INT64_C(10000000)) / (int64_t)HX_REC_AUDIO_RATE ==
          HX_REC_SILENCE_CHUNK_HNS);

    // Grace window: no silence emitted until a full 20 ms chunk fits behind cur_pts - 40 ms.
    CHECK(hx_rec_silence_plan(-1, -100).chunks == 0u);
    CHECK(hx_rec_silence_plan(-1, 0).chunks == 0u);
    CHECK(hx_rec_silence_plan(-1, 20 * ms).chunks == 0u);
    CHECK(hx_rec_silence_plan(-1, 40 * ms).chunks == 0u);
    CHECK(hx_rec_silence_plan(-1, 60 * ms - 1).chunks == 0u);

    // Exact boundary and multi-chunk fill.
    HxRecSilencePlan p = hx_rec_silence_plan(-1, 60 * ms);
    CHECK(p.start_pts == 0 && p.chunks == 1u);

    p = hx_rec_silence_plan(20 * ms, 105 * ms);
    CHECK(p.start_pts == 20 * ms && p.chunks == 2u);

    // Already caught up or ahead of video.
    CHECK(hx_rec_silence_plan(60 * ms, 100 * ms).chunks == 0u);
    CHECK(hx_rec_silence_plan(150 * ms, 100 * ms).chunks == 0u);

    // Per-pump chunk cap (1.6 s gap <= 2 s max gap: 64 chunks then 16 chunks).
    p = hx_rec_silence_plan(0, 1640 * ms);
    CHECK(p.start_pts == 0 && p.chunks == HX_REC_MAX_SILENCE_CHUNKS);
    int64_t after_cap = p.start_pts + (int64_t)p.chunks * HX_REC_SILENCE_CHUNK_HNS;
    CHECK(after_cap == 1280 * ms);
    p = hx_rec_silence_plan(after_cap, 1640 * ms);
    CHECK(p.start_pts == 1280 * ms && p.chunks == 16u);

    // Exact 2 s gap stays contiguous (capped to 64 chunks); > 2 s jumps to the tail chunk.
    p = hx_rec_silence_plan(0, 2040 * ms);
    CHECK(p.start_pts == 0 && p.chunks == HX_REC_MAX_SILENCE_CHUNKS);
    p = hx_rec_silence_plan(0, 10040 * ms);
    CHECK(p.start_pts == 9980 * ms && p.chunks == 1u);

    // Simulated 60 fps silent loopback for 5 seconds: contiguous, monotonic, bounded lag.
    int64_t next_pts = -1;
    for (int frame = 0; frame < 300; frame++) {
        int64_t cur = ((int64_t)frame * INT64_C(10000000)) / INT64_C(60);
        HxRecSilencePlan sp = hx_rec_silence_plan(next_pts, cur);
        if (sp.chunks > 0u) {
            CHECK(sp.start_pts == (next_pts < 0 ? 0 : next_pts));
            next_pts = sp.start_pts + (int64_t)sp.chunks * HX_REC_SILENCE_CHUNK_HNS;
            CHECK(next_pts <= cur - HX_REC_SILENCE_GRACE_HNS);
        }
        if (cur >= HX_REC_SILENCE_GRACE_HNS + HX_REC_SILENCE_CHUNK_HNS) {
            CHECK(next_pts > 0);
            CHECK(cur - next_pts < HX_REC_SILENCE_GRACE_HNS + HX_REC_SILENCE_CHUNK_HNS);
        }
    }

    // Simulated 60 fps active stream delivering 10 ms packets (up to 15 ms jitter): no fake silence.
    next_pts = -1;
    int64_t produced = 0;
    for (int frame = 0; frame < 120; frame++) {
        int64_t cur = ((int64_t)frame * INT64_C(10000000)) / INT64_C(60);
        while (produced + 15 * ms <= cur) {
            int64_t pts = hx_rec_audio_packet_pts(next_pts, cur);
            next_pts = pts + 10 * ms;
            produced += 10 * ms;
        }
        CHECK(hx_rec_silence_plan(next_pts, cur).chunks == 0u);
    }

    // Packet timestamp monotonicity and forward drift resync.
    CHECK(hx_rec_audio_packet_pts(-1, -50) == 0);
    CHECK(hx_rec_audio_packet_pts(-1, 16 * ms) == 16 * ms);
    CHECK(hx_rec_audio_packet_pts(1960 * ms, 2000 * ms) == 1960 * ms);
    CHECK(hx_rec_audio_packet_pts(1000 * ms, 1100 * ms) == 1000 * ms);
    CHECK(hx_rec_audio_packet_pts(1000 * ms, 1100 * ms + 1) == 1100 * ms + 1);
    CHECK(hx_rec_audio_packet_pts(1500 * ms, 1000 * ms) == 1500 * ms);

    // Level-meter smoothing and invalid-bit recovery.
    CHECK(hx_rec_audio_level_bits(NULL, 0u, 0u) == 0u);
    const int16_t tone[4] = { 0, 16384, -16384, 0 };
    uint32_t b1 = hx_rec_audio_level_bits(tone, 4u, 0u);
    uint32_t b2 = hx_rec_audio_level_bits(NULL, 0u, b1);
    float v1 = 0.0f, v2 = 0.0f;
    memcpy(&v1, &b1, sizeof(v1));
    memcpy(&v2, &b2, sizeof(v2));
    CHECK(v1 > 0.4f && v1 <= 1.0f);
    CHECK(v2 > 0.0f && v2 < v1);
    CHECK(hx_rec_audio_level_bits(NULL, 0u, 0x7FC00000u) == 0u);

    printf("[%s] screen_rec audio silence-fill and pacing checks\n", section_tag(f0));
}

#endif // HEX_TEST_SCREEN_REC_AUDIO_WIN_H
