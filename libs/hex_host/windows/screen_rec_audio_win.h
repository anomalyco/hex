// Pure C11 audio pacing, silence-fill planning, and level-meter helpers for
// Windows screen recording (screen_rec_win.c). Kept free of Win32 headers so
// the timing math can be unit-tested on any host.
#ifndef HEX_SCREEN_REC_AUDIO_WIN_H
#define HEX_SCREEN_REC_AUDIO_WIN_H

#include <math.h>
#include <stdint.h>
#include <string.h>

#define HX_REC_AUDIO_RATE           48000u
#define HX_REC_AUDIO_CHANNELS       2u
#define HX_REC_AUDIO_FRAME_BYTES    4u
#define HX_REC_SILENCE_FRAMES       960u
#define HX_REC_SILENCE_BYTES        (HX_REC_SILENCE_FRAMES * HX_REC_AUDIO_FRAME_BYTES)
// 960 frames at 48 kHz = 20 ms = 200,000 100-ns units (exact).
#define HX_REC_SILENCE_CHUNK_HNS    INT64_C(200000)
// 40 ms grace lag so normal 10 ms WASAPI packets are not interleaved with silence.
#define HX_REC_SILENCE_GRACE_HNS    INT64_C(400000)
// Jump forward past stalls larger than 2 s instead of writing a huge backlog.
#define HX_REC_SILENCE_MAX_GAP_HNS  INT64_C(20000000)
// Resync forward when a live packet trails video by more than 100 ms.
#define HX_REC_AUDIO_DRIFT_HNS      INT64_C(1000000)
#define HX_REC_MAX_PACKETS_PER_PUMP 64u
#define HX_REC_MAX_SILENCE_CHUNKS   64u

typedef struct {
    int64_t start_pts;
    uint32_t chunks;
} HxRecSilencePlan;

// Returns a non-negative, monotonic sample timestamp for the next captured
// audio packet. Never moves backward when next_pts is ahead of cur_pts.
static inline int64_t hx_rec_audio_packet_pts(int64_t next_pts, int64_t cur_pts) {
    int64_t cur = cur_pts > INT64_C(0) ? cur_pts : INT64_C(0);
    if (next_pts < INT64_C(0)) return cur;
    if (cur > next_pts && (cur - next_pts) > HX_REC_AUDIO_DRIFT_HNS) return cur;
    return next_pts;
}

// Plans whole 20 ms silence chunks to keep a quiet or unstarted audio stream
// within (grace + chunk) = 60 ms of cur_pts so IMFSinkWriter does not throttle
// video or sibling audio streams.
static inline HxRecSilencePlan hx_rec_silence_plan(int64_t next_pts, int64_t cur_pts) {
    HxRecSilencePlan plan = { INT64_C(0), 0u };
    if (cur_pts <= HX_REC_SILENCE_GRACE_HNS) return plan;
    int64_t target = cur_pts - HX_REC_SILENCE_GRACE_HNS;
    int64_t pts = next_pts < INT64_C(0) ? INT64_C(0) : next_pts;
    if (target <= pts) return plan;
    int64_t gap = target - pts;
    if (gap < HX_REC_SILENCE_CHUNK_HNS) return plan;
    if (gap > HX_REC_SILENCE_MAX_GAP_HNS) {
        pts = target - HX_REC_SILENCE_CHUNK_HNS;
        gap = HX_REC_SILENCE_CHUNK_HNS;
    }
    int64_t want = gap / HX_REC_SILENCE_CHUNK_HNS;
    if (want > (int64_t)HX_REC_MAX_SILENCE_CHUNKS) {
        want = (int64_t)HX_REC_MAX_SILENCE_CHUNKS;
    }
    plan.start_pts = pts;
    plan.chunks = (uint32_t)want;
    return plan;
}

// Computes the next smoothed peak meter value (stored as IEEE-754 float bits).
// Pass pcm == NULL for a silent packet.
static inline uint32_t hx_rec_audio_level_bits(const int16_t *pcm, uint32_t samples, uint32_t prev_bits) {
    float peak = 0.0f;
    if (pcm) {
        for (uint32_t i = 0u; i < samples; i++) {
            float v = fabsf((float)pcm[i] / 32768.0f);
            if (v > peak) peak = v;
        }
    }
    float prev = 0.0f;
    memcpy(&prev, &prev_bits, sizeof(prev));
    if (!isfinite(prev) || prev < 0.0f || prev > 1.0f) prev = 0.0f;
    float sm = fminf(1.0f, fmaxf(0.0f, prev * 0.55f + fminf(1.0f, peak * 2.5f) * 0.45f));
    uint32_t out = 0u;
    memcpy(&out, &sm, sizeof(out));
    return out;
}

#endif // HEX_SCREEN_REC_AUDIO_WIN_H
