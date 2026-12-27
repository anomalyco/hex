// Dot-scope waveform, vector glyphs, countdown ring, and paint helpers for meeting_capsule_mac.m.
// Ported from Hex's `rune_hud/dot_scope/scope.rs`, `rune_hud.wgsl`, `call_ended.rs`, and provider SVGs.

#ifndef HEX_MEETING_CAPSULE_WAVE_H
#define HEX_MEETING_CAPSULE_WAVE_H

#ifdef __OBJC__
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <dispatch/dispatch.h>
#endif
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#define HEX_WAVE_MAX_COLS 96
#define HEX_WAVE_ROWS 9
#define HEX_WAVE_MAX_DOTS (HEX_WAVE_MAX_COLS * HEX_WAVE_ROWS)
#define HEX_WAVE_HISTORY 512
#define HEX_WAVE_SUB 3
#define HEX_WAVE_MAX_SAMPLES ((HEX_WAVE_MAX_COLS - 1) * HEX_WAVE_SUB + 1)
#define HEX_WAVE_PITCH 2.6f
#define HEX_WAVE_PLATE_H 26.0f
#define HEX_WAVE_STEP (1.0f / 240.0f)
#define HEX_WAVE_TAU 6.283185307179586f
#define HEX_WAVE_FLOOR 0.001f

typedef struct { float level, reservoir, energy, kick, kick_vel, band; } HexWaveVoice;
typedef struct {
    float envelope, amplitude, amp_vel, phases[4];
    float history[HEX_WAVE_HISTORY * 5];
    int head;
} HexWaveTrace;
typedef struct {
    float auto_peak, auto_room, presence, presence_vel, presence_target;
    float live, carrier, time, pending, width, shift;
    uint32_t steps;
    int columns;
    bool hold_right;
    HexWaveVoice voices[2];
    HexWaveTrace traces[2];
    float head[2][HEX_WAVE_MAX_DOTS], tail[2][HEX_WAVE_MAX_DOTS];
    float dots_power[HEX_WAVE_MAX_DOTS], dots_fresh[HEX_WAVE_MAX_DOTS];
    float ys[2][HEX_WAVE_MAX_SAMPLES], bright[2][HEX_WAVE_MAX_SAMPLES];
} HexDotScope;

static inline float hex_wf_clamp(float v, float lo, float hi) { return v < lo ? lo : (v > hi ? hi : v); }
static inline float hex_wf_sstep(float e0, float e1, float x) {
    float t = hex_wf_clamp((x - e0) / (e1 - e0), 0.0f, 1.0f);
    return t * t * (3.0f - 2.0f * t);
}
static inline void hex_wf_follow(float *v, float target, float tau, float h) {
    *v += (target - *v) * (1.0f - expf(-h / (tau > 1e-3f ? tau : 1e-3f)));
}
static inline void hex_wf_spring_crit(float *x, float *v, float target, float duration, float dt) {
    if (duration <= 1e-4f) { *x = target; *v = 0.0f; return; }
    float w = HEX_WAVE_TAU / duration, e = expf(-w * dt), c1 = *x - target, c2 = *v + w * c1;
    *x = target + (c1 + c2 * dt) * e;
    *v = (c2 - w * (c1 + c2 * dt)) * e;
}
static inline float hex_wf_trace_past(const HexWaveTrace *tr, float delay, int ch) {
    float d = hex_wf_clamp(delay / HEX_WAVE_STEP, 0.0f, (float)(HEX_WAVE_HISTORY - 2));
    int i = (int)floorf(d), a = (tr->head + 2 * HEX_WAVE_HISTORY - 1 - i) % HEX_WAVE_HISTORY;
    int b = (a + HEX_WAVE_HISTORY - 1) % HEX_WAVE_HISTORY;
    float k = d - (float)i;
    return tr->history[a * 5 + ch] * (1.0f - k) + tr->history[b * 5 + ch] * k;
}

static inline void hex_wave_shift_grid(float *buf, int old_cols, int new_cols, int across) {
    float tmp[HEX_WAVE_MAX_DOTS];
    int total = new_cols * HEX_WAVE_ROWS;
    memset(tmp, 0, (size_t)total * sizeof(float));
    for (int j = 0; j < HEX_WAVE_ROWS; j++) {
        for (int ni = 0; ni < new_cols; ni++) {
            int oi = ni - across;
            if (oi >= 0 && oi < old_cols) tmp[j * new_cols + ni] = buf[j * old_cols + oi];
        }
    }
    memcpy(buf, tmp, (size_t)total * sizeof(float));
}

static inline void hex_wave_update_span(HexDotScope *s, float width, bool hold_right) {
    width = hex_wf_clamp(width, 40.0f, 240.0f);
    int cols = (int)floorf(width / HEX_WAVE_PITCH + 1e-3f) + 1;
    if (cols < 1) cols = 1; else if (cols > HEX_WAVE_MAX_COLS) cols = HEX_WAVE_MAX_COLS;
    float lattice = (float)(cols - 1) * HEX_WAVE_PITCH;
    if (cols != s->columns) {
        if (s->columns > 0) {
            int across = hold_right ? (cols - s->columns) : 0;
            hex_wave_shift_grid(s->head[0], s->columns, cols, across);
            hex_wave_shift_grid(s->head[1], s->columns, cols, across);
            hex_wave_shift_grid(s->tail[0], s->columns, cols, across);
            hex_wave_shift_grid(s->tail[1], s->columns, cols, across);
            hex_wave_shift_grid(s->dots_power, s->columns, cols, across);
            hex_wave_shift_grid(s->dots_fresh, s->columns, cols, across);
        } else {
            memset(s->head, 0, sizeof(s->head)); memset(s->tail, 0, sizeof(s->tail));
            memset(s->dots_power, 0, sizeof(s->dots_power)); memset(s->dots_fresh, 0, sizeof(s->dots_fresh));
        }
    }
    s->width = width; s->hold_right = hold_right; s->columns = cols;
    s->shift = hold_right ? (width - lattice) * 0.5f : (lattice - width) * 0.5f;
}

static inline void hex_wave_reset(HexDotScope *s, float width, bool hold_right) {
    static const float p0[4] = { 0.1f, 1.7f, 3.3f, 4.6f }, p1[4] = { 2.4f, 0.6f, 5.1f, 1.9f };
    memset(s, 0, sizeof(*s));
    s->auto_peak = -30.0f; s->auto_room = -55.0f;
    for (int i = 0; i < 4; i++) { s->traces[0].phases[i] = p0[i]; s->traces[1].phases[i] = p1[i]; }
    hex_wave_update_span(s, width, hold_right);
}

static inline void hex_wave_beam(HexDotScope *s, float hb) {
    static const float spatial_f[4] = { 1.4f, 2.4f, 3.8f, 5.6f };
    int cols = s->columns, rows = HEX_WAVE_ROWS, samples = (cols - 1) * HEX_WAVE_SUB + 1;
    float width = s->width > HEX_WAVE_PLATE_H ? s->width : HEX_WAVE_PLATE_H, half_w = width * 0.5f;
    float mid = (float)(rows - 1) * 0.5f, half = mid - 0.55f, col_mid = (float)(cols - 1) * 0.5f;
    float breath = 0.5f + 0.5f * sinf(s->time * HEX_WAVE_TAU / 5.5f);
    float rest = (0.55f + 0.35f * breath) * (0.4f + 0.6f * s->live);
    for (int k = 0; k < 2; k++) {
        const HexWaveTrace *tr = &s->traces[k];
        float sign = (k == 0) ? 1.0f : -1.0f, *ys = s->ys[k], *br = s->bright[k];
        for (int idx = 0; idx < samples; idx++) {
            float x = ((float)idx / (float)HEX_WAVE_SUB - col_mid) * HEX_WAVE_PITCH + s->shift, own = fabsf(x);
            if (own > half_w) { ys[idx] = mid; br[idx] = 0.0f; continue; }
            float xn = (x + half_w) / width;
            float e_l = hex_wf_sstep(-half_w + 3.0f, -half_w + 17.0f, x);
            float e_r = hex_wf_sstep(-half_w + 3.0f, -half_w + 17.0f, -x);
            float ends = e_l < e_r ? e_l : e_r, reach = 1.0f - 0.8f * hex_wf_sstep(14.0f, half_w, own);
            float delay = own / 150.0f, a = hex_wf_trace_past(tr, delay, 0), spread = 0.0f;
            for (int c = 0; c < 4; c++) spread += hex_wf_trace_past(tr, delay, 1 + c) * sinf(HEX_WAVE_TAU * spatial_f[c] * xn - tr->phases[c]);
            float helix = (rest + half * 0.55f * a * reach) * sinf(HEX_WAVE_TAU * 1.6f * xn - s->carrier);
            ys[idx] = mid - sign * half * tanhf((helix + half * 0.7f * spread * reach) / half) * ends;
            br[idx] = (0.3f + 0.7f * (a * 1.8f > 1.0f ? 1.0f : a * 1.8f)) * (0.45f + 0.55f * ends);
        }
        for (int idx = 0; idx < samples; idx++) {
            float slope = (ys[idx + 1 < samples ? idx + 1 : samples - 1] - ys[idx > 0 ? idx - 1 : 0]) * (float)HEX_WAVE_SUB * 0.5f;
            br[idx] *= 0.45f + 0.55f / sqrtf(1.0f + 0.22f * slope * slope);
        }
    }
    float head_keep = hb > 0.0f ? expf(-hb / 0.15f) : 1.0f, tail_keep = hb > 0.0f ? expf(-hb / 0.60f) : 1.0f;
    float dx = 1.0f / (float)HEX_WAVE_SUB;
    for (int i = 0; i < cols; i++) {
        int s0 = (i > 3 ? i - 3 : 0) * HEX_WAVE_SUB, s1 = (i + 3) * HEX_WAVE_SUB;
        if (s1 > samples - 1) s1 = samples - 1;
        for (int j = 0; j < rows; j++) {
            int n = j * cols + i;
            float now_v = 0.0f, total = 0.0f, lit[2] = { 0.0f, 0.0f };
            for (int k = 0; k < 2; k++) {
                const float *ys = s->ys[k];
                float best = 1e30f; int nearest = i * HEX_WAVE_SUB;
                for (int si = s0; si < s1; si++) {
                    float dy = ys[si + 1] - ys[si], px = (float)i - (float)si * dx, py = (float)j - ys[si];
                    float t = hex_wf_clamp((px * dx + py * dy) / (dx * dx + dy * dy), 0.0f, 1.0f);
                    float ex = px - t * dx, ey = py - t * dy, d2 = ex * ex + ey * ey;
                    if (d2 < best) { best = d2; nearest = si; }
                }
                float b = s->bright[k][nearest], on_beam = expf(-best / 0.25f);
                float inst = on_beam + 0.5f * expf(-sqrtf(best) / 0.8f);
                if (inst > 1.2f) inst = 1.2f;
                inst *= b;
                float core = on_beam * b, hd = s->head[k][n] * head_keep, tl = s->tail[k][n] * tail_keep;
                if (core > hd) hd = core; s->head[k][n] = hd;
                if (core > tl) tl = core; s->tail[k][n] = tl;
                float lv = inst > hd ? inst : hd;
                if (0.55f * tl > lv) lv = 0.55f * tl;
                lit[k] = lv > 1.0f ? 1.0f : lv; now_v += inst; total += lv;
            }
            s->dots_power[n] = hex_wf_clamp(1.0f - (1.0f - lit[0]) * (1.0f - lit[1]), 0.0f, 1.0f);
            float fr = now_v / (total > 1e-4f ? total : 1e-4f);
            s->dots_fresh[n] = fr > 1.0f ? 1.0f : fr;
        }
    }
}

static inline bool hex_wave_step(HexDotScope *s, float rms, float dt, float width, bool hold_right) {
    static const float speeds[4] = { 0.8f, 1.25f, 1.85f, 2.6f }, base_w[4] = { 0.55f, 0.42f, 0.30f, 0.20f };
    if (width != s->width || hold_right != s->hold_right) {
        hex_wave_update_span(s, width, hold_right);
        if (s->steps > 0) hex_wave_beam(s, 0.0f);
    }
    if (dt <= 0.0f) return false;
    if (dt > 0.1f) dt = 0.1f;
    if (!(rms >= 0.0f)) rms = 0.0f;
    if (rms < HEX_WAVE_FLOOR && s->presence <= 0.001f) {
        if (s->presence != 0.0f) { s->presence = 0.0f; s->presence_vel = 0.0f; return true; }
        return false;
    }
    float target = (rms >= HEX_WAVE_FLOOR) ? 1.0f : 0.0f, dur = (rms >= HEX_WAVE_FLOOR) ? 0.16f : 0.55f;
    if (target != s->presence_target) { s->presence_vel = 0.0f; s->presence_target = target; }
    hex_wf_spring_crit(&s->presence, &s->presence_vel, target, dur, dt);
    if (fabsf(target - s->presence) < 0.001f) { s->presence = target; s->presence_vel = 0.0f; }
    float db = 20.0f * log10f(rms + 1e-6f);
    if (db < -120.0f) db = -120.0f;
    s->pending += dt;
    while (s->pending >= HEX_WAVE_STEP) {
        float h = HEX_WAVE_STEP; s->pending -= h;
        hex_wf_follow(&s->auto_room, db, db < s->auto_room ? 0.3f : 6.0f, h);
        float lowest = (s->auto_room > -60.0f ? s->auto_room : -60.0f) + 16.0f;
        hex_wf_follow(&s->auto_peak, db > s->auto_peak ? db : lowest, db > s->auto_peak ? 0.04f : 3.0f, h);
        if (s->auto_peak < lowest) s->auto_peak = lowest;
        float low = (s->auto_room > -60.0f ? s->auto_room : -60.0f) + 5.0f;
        if (s->auto_peak - 24.0f > low) low = s->auto_peak - 24.0f;
        float span = s->auto_peak - low; if (span < 1.0f) span = 1.0f;
        float lvl = hex_wf_clamp((db - low) / span, 0.0f, 1.0f);
        for (int k = 0; k < 2; k++) {
            float raw = k == 0 ? lvl : lvl * 0.85f;
            HexWaveVoice *vc = &s->voices[k]; float prev = vc->level;
            hex_wf_follow(&vc->level, raw, raw > vc->level ? 0.035f : 0.095f, h);
            float rise = (vc->level - prev) / h; if (rise < 0.0f) rise = 0.0f;
            vc->reservoir += (1.75f * vc->level * vc->level - vc->reservoir / 1.8f) * h;
            vc->energy = 1.0f - expf(-vc->reservoir * 1.45f);
            float wk = HEX_WAVE_TAU * 1.3f;
            vc->kick_vel += (-wk * wk * vc->kick - 2.0f * 0.22f * wk * vc->kick_vel + 15.0f * rise + 2.2f * vc->level) * h;
            vc->kick += vc->kick_vel * h;
            hex_wf_follow(&vc->band, raw, raw > vc->band ? 0.025f : 0.14f, h);
        }
        hex_wf_follow(&s->live, 1.0f, 0.55f, h);
        for (int k = 0; k < 2; k++) {
            HexWaveTrace *tr = &s->traces[k]; const HexWaveVoice *vc = &s->voices[k];
            hex_wf_follow(&tr->envelope, vc->level, vc->level > tr->envelope ? 0.022f : 0.15f, h);
            float wt = HEX_WAVE_TAU * 6.5f;
            tr->amp_vel += (-wt * wt * (tr->amplitude - tr->envelope) - 2.0f * 0.52f * wt * tr->amp_vel) * h;
            tr->amplitude += tr->amp_vel * h;
            float go = 0.6f + 1.1f * (tr->envelope * 1.6f > 1.0f ? 1.0f : tr->envelope * 1.6f);
            for (int c = 0; c < 4; c++) tr->phases[c] = fmodf(tr->phases[c] + h * HEX_WAVE_TAU * speeds[c] * go, HEX_WAVE_TAU);
            float emph = 0.35f + 0.65f * (vc->band / (vc->band + 0.06f));
            float amp = (tr->amplitude > 0.0f ? tr->amplitude : 0.0f) * s->live;
            int off = tr->head * 5; tr->history[off] = amp;
            for (int c = 0; c < 4; c++) tr->history[off + 1 + c] = amp * base_w[c] * emph;
            tr->head = (tr->head + 1) % HEX_WAVE_HISTORY;
        }
        float energy = s->voices[0].energy > s->voices[1].energy ? s->voices[0].energy : s->voices[1].energy;
        s->carrier = fmodf(s->carrier + h * HEX_WAVE_TAU * (0.14f + 0.22f * energy), HEX_WAVE_TAU);
        s->time += h; s->steps++;
        if ((s->steps & 1u) == 0u) hex_wave_beam(s, 2.0f * h);
    }
    return true;
}

static inline void hex_wave_seed_fixture(HexDotScope *s, float width, bool hold_right, float level, double phase) {
    hex_wave_reset(s, width, hold_right);
    if (!(level > 0.0005f)) return;
    double dur = (phase > 0.05) ? phase : 0.90;
    if (dur > 3.0) dur = fmod(dur, 2.0) + 0.5;
    int frames = (int)llround(dur * 60.0);
    if (frames < 12) frames = 12;
    float gain = level > 1.0f ? 1.0f : level;
    for (int f = 0; f <= frames; f++) {
        float t = (float)f / 60.0f;
        float ph = sqrtf(fabsf(sinf(t * 13.0f)) * fabsf(cosf(t * 2.8f)));
        float rms = (f >= 18) ? (0.12f * gain * ph * ph * ph) : 0.0f;
        if (frames < 30 && rms < 0.002f * gain) rms = 0.06f * gain * (0.4f + 0.6f * ph);
        hex_wave_step(s, rms, 1.0f / 60.0f, width, hold_right);
    }
}

#ifdef __OBJC__
static inline CGColorSpaceRef cap_srgb_space(void) {
    static CGColorSpaceRef cs = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB); });
    return cs;
}
static inline CGColorRef hex_wave_color_at(float ct, int *out_bucket) {
    enum { kBuckets = 32 };
    static CGColorRef pal[kBuckets];
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        CGColorSpaceRef cs = cap_srgb_space();
        for (int i = 0; i < kBuckets; i++) {
            CGFloat t = (0.9 * (CGFloat)i) / (CGFloat)(kBuckets - 1);
            CGFloat rgba[4] = { 0.86 + 0.12 * t, 0.83 + 0.13 * t, 0.77 + 0.15 * t, 1.0 };
            pal[i] = CGColorCreate(cs, rgba);
        }
    });
    float u = isfinite(ct) ? hex_wf_clamp(ct / 0.9f, 0.0f, 1.0f) : 0.0f;
    int b = (int)lrintf(u * (float)(kBuckets - 1));
    if (b < 0) b = 0; else if (b >= kBuckets) b = kBuckets - 1;
    if (out_bucket) *out_bucket = b;
    return pal[b];
}
static inline void hex_wave_draw(CGContextRef ctx, const HexDotScope *s, CGRect rect) {
    int cols = s->columns, rows = HEX_WAVE_ROWS, mid_row = rows / 2;
    if (cols <= 0) return;
    float hw = (float)CGRectGetWidth(rect) * 0.5f, hh = (float)CGRectGetHeight(rect) * 0.5f;
    float mx = (float)CGRectGetMidX(rect), my = (float)CGRectGetMidY(rect);
    float cx_off = (float)(cols - 1) * 0.5f, cy_off = (float)(rows - 1) * 0.5f;
    float pres = hex_wf_clamp(s->presence, 0.0f, 1.0f);
    int last_b = -1;
    float last_a = -1.0f;
    CGContextSaveGState(ctx);
    for (int j = 0; j < rows; j++) {
        for (int i = 0; i < cols; i++) {
            float lx = ((float)i - cx_off) * HEX_WAVE_PITCH + s->shift;
            float ly = ((float)j - cy_off) * HEX_WAVE_PITCH;
            float qx = fabsf(lx) - hw + hh, qy = fabsf(ly);
            float d = sqrtf((qx > 0 ? qx * qx : 0) + (qy > 0 ? qy * qy : 0))
                + (qx > qy ? (qx < 0 ? qx : 0) : (qy < 0 ? qy : 0)) - hh;
            float mask = hex_wf_sstep(1.4f, 4.6f, -d);
            if (mask <= 0.001f) continue;
            float power = 0.0f, fresh = 1.0f;
            if (pres > 0.0f) {
                float sy = (float)mid_row + ((float)j - (float)mid_row) / pres;
                int lo = (int)floorf(sy); float frac = sy - (float)lo;
                float p0 = (lo >= 0 && lo < rows) ? s->dots_power[lo * cols + i] : 0.0f;
                float p1 = (lo + 1 >= 0 && lo + 1 < rows) ? s->dots_power[(lo + 1) * cols + i] : 0.0f;
                float f0 = (lo >= 0 && lo < rows) ? s->dots_fresh[lo * cols + i] : 0.0f;
                float f1 = (lo + 1 >= 0 && lo + 1 < rows) ? s->dots_fresh[(lo + 1) * cols + i] : 0.0f;
                power = (p0 + (p1 - p0) * frac) * pres; fresh = f0 + (f1 - f0) * frac;
            }
            float alpha, dot_r, ct;
            if (power <= 1e-4f) {
                if (j != mid_row) continue;
                alpha = 0.26f * mask;
                if (alpha <= 0.005f) continue;
                dot_r = 0.25f * HEX_WAVE_PITCH;
                ct = 0.0f;
            } else {
                float floor_a = (j == mid_row) ? 0.26f : 0.0f;
                alpha = (floor_a + (0.96f - floor_a) * powf(power, 0.9f * (1.4f - 0.4f * fresh))) * mask;
                if (alpha <= 0.005f) continue;
                float r_scale = 1.0f + ((0.82f + 0.18f * fresh) - 1.0f) * hex_wf_sstep(0.03f, 0.2f, power);
                dot_r = (0.25f + 0.17f * powf(power, 0.6f)) * r_scale * HEX_WAVE_PITCH;
                ct = hex_wf_clamp(power * power * 1.1f, 0.0f, 0.9f) * (0.3f + 0.7f * fresh);
            }
            int b = 0;
            CGColorRef col = hex_wave_color_at(ct, &b);
            if (b != last_b) { CGContextSetFillColorWithColor(ctx, col); last_b = b; }
            if (fabsf(alpha - last_a) > 0.004f) { CGContextSetAlpha(ctx, (CGFloat)alpha); last_a = alpha; }
            CGContextFillEllipseInRect(ctx, CGRectMake(mx + lx - dot_r, my + ly - dot_r, dot_r * 2.0f, dot_r * 2.0f));
        }
    }
    CGContextRestoreGState(ctx);
}

static inline NSColor *cap_rgb(int r, int g, int b, CGFloat a) {
    return [NSColor colorWithSRGBRed:(CGFloat)r / 255.0 green:(CGFloat)g / 255.0 blue:(CGFloat)b / 255.0 alpha:a];
}
static inline NSColor *cap_gray(int v, CGFloat a) { return cap_rgb(v, v, v, a); }
static inline NSFont *cap_font(CGFloat size, NSFontWeight weight, BOOL tabular) {
    return tabular ? [NSFont monospacedDigitSystemFontOfSize:size weight:weight]
                   : [NSFont systemFontOfSize:size weight:weight];
}
static inline NSDictionary<NSAttributedStringKey, id> *cap_text_attrs(NSFont *font, NSColor *color, CGFloat kern, NSTextAlignment align) {
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.lineBreakMode = NSLineBreakByTruncatingTail; ps.alignment = align;
    return @{ NSFontAttributeName: font, NSForegroundColorAttributeName: color,
              NSKernAttributeName: @(kern), NSParagraphStyleAttributeName: ps };
}
static inline CGFloat cap_measure_w(NSString *text, NSFont *font, CGFloat kern) {
    if (!text || text.length == 0) return 0.0;
    return ceil([text sizeWithAttributes:cap_text_attrs(font, NSColor.whiteColor, kern, NSTextAlignmentLeft)].width);
}
static inline CGFloat cap_button_w(NSString *label) {
    return cap_measure_w(label, cap_font(13.0, NSFontWeightMedium, NO), -0.04) + 24.0;
}
static inline CGFloat cap_push_btn_w(NSString *label) {
    return cap_measure_w(label, cap_font(13.0, NSFontWeightMedium, NO), -0.04) + 22.0;
}
static inline void cap_draw_text(NSString *text, NSRect slot, NSFont *font, NSColor *color, CGFloat kern, NSTextAlignment align) {
    if (!text || text.length == 0 || NSWidth(slot) <= 0.5) return;
    NSDictionary *attrs = cap_text_attrs(font, color, kern, align);
    CGFloat th = ceil([text sizeWithAttributes:attrs].height);
    NSRect r = NSMakeRect(NSMinX(slot), floor(NSMidY(slot) - th * 0.5), NSWidth(slot), th);
    [text drawWithRect:r options:(NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingTruncatesLastVisibleLine) attributes:attrs context:nil];
}
static inline void cap_add_rrect(CGContextRef ctx, CGFloat x, CGFloat y, CGFloat w, CGFloat h, CGFloat r) {
    CGPathRef p = CGPathCreateWithRoundedRect(CGRectMake(x, y, w, h), r, r, NULL);
    CGContextAddPath(ctx, p); CGPathRelease(p);
}
static inline void cap_fill_rrect(CGContextRef ctx, CGRect r, CGFloat rad, NSColor *color) {
    CGPathRef p = CGPathCreateWithRoundedRect(r, rad, rad, NULL);
    CGContextSetFillColorWithColor(ctx, color.CGColor);
    CGContextAddPath(ctx, p); CGContextFillPath(ctx); CGPathRelease(p);
}
static inline void cap_stroke_rrect(CGContextRef ctx, CGRect r, CGFloat rad, CGFloat lw, NSColor *color) {
    CGPathRef p = CGPathCreateWithRoundedRect(r, rad, rad, NULL);
    CGContextSetStrokeColorWithColor(ctx, color.CGColor); CGContextSetLineWidth(ctx, lw);
    CGContextAddPath(ctx, p); CGContextStrokePath(ctx); CGPathRelease(p);
}
static inline void cap_stroke_grad_rrect(CGContextRef ctx, CGRect rect, CGFloat r, CGFloat lw, NSColor *topC, NSColor *botC) {
    CGPathRef base = CGPathCreateWithRoundedRect(rect, r, r, NULL);
    CGPathRef stroked = CGPathCreateCopyByStrokingPath(base, NULL, lw, kCGLineCapButt, kCGLineJoinMiter, 4.0);
    CGPathRelease(base);
    NSArray *colors = @[ (__bridge id)topC.CGColor, (__bridge id)botC.CGColor ];
    CGFloat locs[2] = { 0.0, 1.0 };
    CGGradientRef grad = CGGradientCreateWithColors(cap_srgb_space(), (__bridge CFArrayRef)colors, locs);
    CGContextSaveGState(ctx); CGContextAddPath(ctx, stroked); CGContextClip(ctx);
    CGContextDrawLinearGradient(ctx, grad, CGPointMake(0, CGRectGetMinY(rect)), CGPointMake(0, CGRectGetMaxY(rect)), 0);
    CGContextRestoreGState(ctx);
    CGGradientRelease(grad); CGPathRelease(stroked);
}

static inline void hex_draw_countdown_ring(CGContextRef ctx, CGRect box, CGFloat stroke, CGFloat radius,
                                           CGFloat past, CGColorRef trackColor, CGColorRef drainColor) {
    enum { steps = 20, maxPts = 4 * (steps + 1) + 2 };
    CGFloat sz = CGRectGetWidth(box), inset = stroke * 0.5;
    CGFloat x0 = CGRectGetMinX(box) + inset, y0 = CGRectGetMinY(box) + inset;
    CGFloat x1 = x0 + sz - stroke, y1 = y0 + sz - stroke;
    CGFloat r = fmax(0.01, fmin(radius, (x1 - x0) * 0.5));
    CGPoint pts[maxPts]; int n = 0;
    pts[n++] = CGPointMake(x0 + (x1 - x0) * 0.5, y0);
    const CGFloat cx[4] = { x1 - r, x1 - r, x0 + r, x0 + r };
    const CGFloat cy[4] = { y0 + r, y1 - r, y1 - r, y0 + r };
    const CGFloat sa[4] = { -M_PI_2, 0.0, M_PI_2, M_PI };
    for (int c = 0; c < 4; c++) {
        for (int i = 0; i <= steps; i++) {
            CGFloat a = sa[c] + M_PI_2 * (CGFloat)i / (CGFloat)steps;
            pts[n++] = CGPointMake(cx[c] + r * cos(a), cy[c] + r * sin(a));
        }
    }
    pts[n++] = pts[0];
    CGContextSaveGState(ctx);
    CGContextSetLineWidth(ctx, stroke); CGContextSetLineCap(ctx, kCGLineCapRound); CGContextSetLineJoin(ctx, kCGLineJoinRound);
    CGContextSetStrokeColorWithColor(ctx, trackColor); CGContextAddLines(ctx, pts, (size_t)n); CGContextStrokePath(ctx);
    CGFloat p = fmax(0.0, fmin(1.0, past));
    if (p < 0.999) {
        CGFloat cum[maxPts]; cum[0] = 0.0;
        for (int i = 1; i < n; i++) cum[i] = cum[i - 1] + hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y);
        CGFloat startD = p * cum[n - 1];
        CGMutablePathRef path = CGPathCreateMutable(); BOOL started = NO;
        for (int i = 1; i < n; i++) {
            if (!started && cum[i] >= startD) {
                CGFloat seg = cum[i] - cum[i - 1], t = seg > 1e-6 ? (startD - cum[i - 1]) / seg : 0.0;
                CGPathMoveToPoint(path, NULL, pts[i - 1].x + (pts[i].x - pts[i - 1].x) * t,
                                  pts[i - 1].y + (pts[i].y - pts[i - 1].y) * t);
                CGPathAddLineToPoint(path, NULL, pts[i].x, pts[i].y); started = YES;
            } else if (started) CGPathAddLineToPoint(path, NULL, pts[i].x, pts[i].y);
        }
        CGContextSetStrokeColorWithColor(ctx, drainColor); CGContextAddPath(ctx, path); CGContextStrokePath(ctx);
        CGPathRelease(path);
    }
    CGContextRestoreGState(ctx);
}

static inline void cap_draw_symbol(NSString *name, NSRect box, CGFloat ptSize, NSFontWeight weight, NSColor *color, CGFloat alpha) {
    static NSCache<NSString *, NSImage *> *cache = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ cache = [[NSCache alloc] init]; cache.countLimit = 64; });
    NSColor *srgb = [color colorUsingColorSpace:NSColorSpace.sRGBColorSpace] ?: color;
    unsigned r8 = (unsigned)lrint(fmax(0.0, fmin(1.0, srgb.redComponent)) * 255.0);
    unsigned g8 = (unsigned)lrint(fmax(0.0, fmin(1.0, srgb.greenComponent)) * 255.0);
    unsigned b8 = (unsigned)lrint(fmax(0.0, fmin(1.0, srgb.blueComponent)) * 255.0);
    NSString *key = [NSString stringWithFormat:@"%@|%.2f|%.3f|%02x%02x%02x", name, ptSize, weight, r8, g8, b8];
    NSImage *tinted = [cache objectForKey:key];
    if (!tinted) {
        NSImage *sym = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
        if (sym) {
            NSImageSymbolConfiguration *cfg = [NSImageSymbolConfiguration configurationWithPointSize:ptSize weight:weight];
            sym = [sym imageWithSymbolConfiguration:cfg] ?: sym;
            NSSize sz = sym.size; if (sz.width < 1.0 || sz.height < 1.0) sz = NSMakeSize(ptSize, ptSize);
            NSColor *tintCol = [srgb colorWithAlphaComponent:1.0];
            tinted = [NSImage imageWithSize:sz flipped:NO drawingHandler:^BOOL(NSRect dr) {
                [sym drawInRect:dr fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1.0];
                [tintCol setFill];
                NSRectFillUsingOperation(dr, NSCompositingOperationSourceIn);
                return YES;
            }];
            if (tinted) [cache setObject:tinted forKey:key];
        }
    }
    if (tinted) {
        NSSize sz = tinted.size;
        CGFloat sc = fmin(1.0, fmin(NSWidth(box) / sz.width, NSHeight(box) / sz.height));
        NSSize ds = NSMakeSize(sz.width * sc, sz.height * sc);
        NSRect dst = NSMakeRect(round((NSMidX(box) - ds.width * 0.5) * 2.0) * 0.5,
                                round((NSMidY(box) - ds.height * 0.5) * 2.0) * 0.5, ds.width, ds.height);
        [tinted drawInRect:dst fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:alpha respectFlipped:YES hints:nil];
        return;
    }
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    if (!ctx) return;
    CGContextSaveGState(ctx);
    CGContextSetStrokeColorWithColor(ctx, [color colorWithAlphaComponent:alpha].CGColor);
    CGContextSetLineWidth(ctx, 1.35); CGContextSetLineCap(ctx, kCGLineCapRound); CGContextSetLineJoin(ctx, kCGLineJoinRound);
    CGContextTranslateCTM(ctx, NSMinX(box), NSMinY(box)); CGContextScaleCTM(ctx, NSWidth(box) / 16.0, NSHeight(box) / 16.0);
    CGContextMoveToPoint(ctx, 3.0, 4.5); CGContextAddLineToPoint(ctx, 6.5, 8.0); CGContextAddLineToPoint(ctx, 3.0, 11.5);
    CGContextMoveToPoint(ctx, 8.0, 11.5); CGContextAddLineToPoint(ctx, 13.0, 11.5); CGContextStrokePath(ctx);
    CGContextRestoreGState(ctx);
}

typedef enum {
    kCapIconStop = 0, kCapIconTerminal, kCapIconCopy, kCapIconOpenSquare,
    kCapIconArrowUR, kCapIconClose, kCapIconCheck,
    kCapIconPause, kCapIconPlay, kCapIconMicOff, kCapIconMic,
} CapIconKind;

static inline void cap_draw_icon(CGContextRef ctx, CapIconKind kind, NSRect box, NSColor *color, CGFloat alpha, BOOL bold) {
    if (kind == kCapIconTerminal) { cap_draw_symbol(@"terminal", box, 12.5, bold ? NSFontWeightMedium : NSFontWeightRegular, color, alpha); return; }
    if (kind == kCapIconPause) { cap_draw_symbol(@"pause", box, 12.5, NSFontWeightMedium, color, alpha); return; }
    if (kind == kCapIconPlay) { cap_draw_symbol(@"play.fill", box, 11.5, NSFontWeightRegular, color, alpha); return; }
    if (kind == kCapIconMicOff) { cap_draw_symbol(@"mic.slash", box, 12.5, NSFontWeightRegular, color, alpha); return; }
    if (kind == kCapIconMic) { cap_draw_symbol(@"mic", box, 12.5, NSFontWeightRegular, color, alpha); return; }
    NSColor *c = [color colorWithAlphaComponent:alpha];
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, NSMinX(box), NSMinY(box)); CGContextScaleCTM(ctx, NSWidth(box) / 16.0, NSHeight(box) / 16.0);
    CGContextSetFillColorWithColor(ctx, c.CGColor); CGContextSetStrokeColorWithColor(ctx, c.CGColor);
    CGContextSetLineWidth(ctx, 1.25); CGContextSetLineCap(ctx, kCGLineCapRound); CGContextSetLineJoin(ctx, kCGLineJoinRound);
    if (kind == kCapIconStop) {
        CGContextFillRect(ctx, CGRectMake(3.0, 3.0, 10.0, 10.0));
    } else if (kind == kCapIconCopy) {
        CGContextStrokeRect(ctx, CGRectMake(5.5, 5.25, 8.75, 8.75));
        CGContextMoveToPoint(ctx, 3.5, 10.75); CGContextAddLineToPoint(ctx, 1.75, 10.75);
        CGContextAddLineToPoint(ctx, 1.75, 2.0); CGContextAddLineToPoint(ctx, 10.5, 2.0);
        CGContextAddLineToPoint(ctx, 10.5, 3.5); CGContextStrokePath(ctx);
    } else if (kind == kCapIconOpenSquare) {
        CGContextMoveToPoint(ctx, 7.5, 2.25); CGContextAddLineToPoint(ctx, 2.0, 2.25);
        CGContextAddLineToPoint(ctx, 2.0, 13.75); CGContextAddLineToPoint(ctx, 13.5, 13.75); CGContextAddLineToPoint(ctx, 13.5, 8.25);
        CGContextMoveToPoint(ctx, 9.75, 2.25); CGContextAddLineToPoint(ctx, 13.5, 2.25); CGContextAddLineToPoint(ctx, 13.5, 6.0);
        CGContextMoveToPoint(ctx, 13.25, 2.5); CGContextAddLineToPoint(ctx, 7.5, 8.25); CGContextStrokePath(ctx);
    } else if (kind == kCapIconArrowUR) {
        CGContextMoveToPoint(ctx, 4.75, 3.5); CGContextAddLineToPoint(ctx, 12.25, 3.5); CGContextAddLineToPoint(ctx, 12.25, 11.0);
        CGContextMoveToPoint(ctx, 12.0, 3.75); CGContextAddLineToPoint(ctx, 3.75, 12.0); CGContextStrokePath(ctx);
    } else if (kind == kCapIconClose) {
        CGContextMoveToPoint(ctx, 4.25, 4.25); CGContextAddLineToPoint(ctx, 11.75, 11.75);
        CGContextMoveToPoint(ctx, 11.75, 4.25); CGContextAddLineToPoint(ctx, 4.25, 11.75); CGContextStrokePath(ctx);
    } else if (kind == kCapIconCheck) {
        CGContextSetLineWidth(ctx, 1.5);
        CGContextMoveToPoint(ctx, 3.25, 8.5); CGContextAddLineToPoint(ctx, 6.5, 11.75); CGContextAddLineToPoint(ctx, 12.75, 4.75);
        CGContextStrokePath(ctx);
    }
    CGContextRestoreGState(ctx);
}

typedef enum {
    kCapBtnNeutral = 0,
    kCapBtnContrast = 1,
    kCapBtnSubmit = 2,
} CapBtnVariant;

static inline void cap_draw_button_bg(CGContextRef ctx, NSRect rect, CGFloat rad, CapBtnVariant variant,
                                      BOOL dark, BOOL hovered, BOOL pressed, CGFloat hair) {
    CGRect r = NSRectToCGRect(rect);
    BOOL raised = (variant != kCapBtnNeutral);
    CGPathRef fp = CGPathCreateWithRoundedRect(r, rad, rad, NULL);
    CGContextSaveGState(ctx);
    CGContextSetShadowWithColor(ctx, CGSizeMake(0.0, 1.0), dark ? 2.0 : 1.5,
                                cap_gray(0, dark ? 0.40 : (raised ? 0.20 : 0.10)).CGColor);
    int baseV = (variant == kCapBtnSubmit && dark) ? 219
              : (variant == kCapBtnSubmit ? 36 : (variant == kCapBtnContrast ? (dark ? 84 : 57) : (dark ? 36 : 255)));
    CGContextSetFillColorWithColor(ctx, cap_gray(baseV, 1.0).CGColor);
    CGContextAddPath(ctx, fp); CGContextFillPath(ctx); CGContextRestoreGState(ctx);
    CGContextSaveGState(ctx); CGContextAddPath(ctx, fp); CGContextClip(ctx);
    if (variant == kCapBtnSubmit) {
        int d = dark ? (pressed ? -26 : (hovered ? -12 : 0)) : (pressed ? -14 : (hovered ? 12 : 0));
        NSArray *cols = dark
            ? @[ (__bridge id)cap_gray(244 + d, 1.0).CGColor, (__bridge id)cap_gray(219 + d, 1.0).CGColor ]
            : @[ (__bridge id)cap_gray(72 + d, 1.0).CGColor, (__bridge id)cap_gray(52 + d, 1.0).CGColor, (__bridge id)cap_gray(32 + d, 1.0).CGColor ];
        CGFloat locs2[2] = { 0.0, 1.0 }, locs3[3] = { 0.0, 0.10, 1.0 };
        CGGradientRef g = CGGradientCreateWithColors(cap_srgb_space(), (__bridge CFArrayRef)cols, dark ? locs2 : locs3);
        CGContextDrawLinearGradient(ctx, g, CGPointMake(0, CGRectGetMinY(r)), CGPointMake(0, CGRectGetMaxY(r)), 0);
        CGGradientRelease(g);
    } else if (variant == kCapBtnContrast) {
        int d = pressed ? -14 : (hovered ? 12 : 0);
        NSArray *cols = dark
            ? @[ (__bridge id)cap_gray(96 + d, 1.0).CGColor, (__bridge id)cap_gray(72 + d, 1.0).CGColor ]
            : @[ (__bridge id)cap_gray(99 + d, 1.0).CGColor, (__bridge id)cap_gray(78 + d, 1.0).CGColor, (__bridge id)cap_gray(37 + d, 1.0).CGColor ];
        CGFloat locs2[2] = { 0.0, 1.0 }, locs3[3] = { 0.0, 0.08, 1.0 };
        CGGradientRef g = CGGradientCreateWithColors(cap_srgb_space(), (__bridge CFArrayRef)cols, dark ? locs2 : locs3);
        CGContextDrawLinearGradient(ctx, g, CGPointMake(0, CGRectGetMinY(r)), CGPointMake(0, CGRectGetMaxY(r)), 0);
        CGGradientRelease(g);
    } else {
        int v = dark ? (pressed ? 58 : (hovered ? 48 : 36)) : (pressed ? 238 : (hovered ? 247 : 255));
        CGContextSetFillColorWithColor(ctx, cap_gray(v, 1.0).CGColor); CGContextFillRect(ctx, r);
    }
    CGContextRestoreGState(ctx); CGPathRelease(fp);
    NSColor *topC = (variant == kCapBtnSubmit && dark) ? cap_gray(255, 0.90)
                  : (variant == kCapBtnSubmit ? cap_gray(36, 1.0)
                  : cap_gray(raised ? (dark ? 157 : 58) : (dark ? 84 : 218), 1.0));
    NSColor *botC = (variant == kCapBtnSubmit && dark) ? cap_gray(192, 0.65)
                  : (variant == kCapBtnSubmit ? cap_gray(24, 1.0)
                  : cap_gray(raised ? (dark ? 111 : 58) : (dark ? 63 : 200), 1.0));
    cap_stroke_grad_rrect(ctx, CGRectInset(r, hair * 0.5, hair * 0.5), rad - hair * 0.5, hair, topC, botC);
}

static inline void cap_draw_button_v(CGContextRef ctx, NSRect rect, NSString *label, CGFloat rad,
                                     CapBtnVariant variant, BOOL dark, BOOL hovered, BOOL pressed, CGFloat hair) {
    cap_draw_button_bg(ctx, rect, rad, variant, dark, hovered, pressed, hair);
    int inkV = (variant == kCapBtnSubmit && dark) ? 22
             : (variant != kCapBtnNeutral ? 255 : (dark ? 250 : 22));
    cap_draw_text(label, rect, cap_font(13.0, NSFontWeightMedium, NO), cap_gray(inkV, 1.0), -0.04, NSTextAlignmentCenter);
}

static inline void cap_draw_more_button(CGContextRef ctx, NSRect rect, CGFloat rad, BOOL dark,
                                        BOOL hovered, BOOL pressed, CGFloat hair) {
    cap_draw_button_bg(ctx, rect, rad, kCapBtnNeutral, dark, hovered, pressed, hair);
    CGContextSaveGState(ctx);
    CGContextSetFillColorWithColor(ctx, cap_gray(dark ? 226 : 56, 1.0).CGColor);
    CGFloat cx = NSMidX(rect), cy = NSMidY(rect), dr = 1.15, sp = 4.2;
    for (int i = -1; i <= 1; i++) {
        CGContextFillEllipseInRect(ctx, CGRectMake(cx + (CGFloat)i * sp - dr, cy - dr, dr * 2.0, dr * 2.0));
    }
    CGContextRestoreGState(ctx);
}

static inline void cap_draw_button(CGContextRef ctx, NSRect rect, NSString *label, BOOL primary, BOOL dark,
                                   BOOL hovered, BOOL pressed, CGFloat hair) {
    cap_draw_button_v(ctx, rect, label, 8.0, primary ? kCapBtnContrast : kCapBtnNeutral, dark, hovered, pressed, hair);
}

static inline void hex_draw_provider_glyph(CGContextRef ctx, NSString *hint, CGRect rect, NSColor *color) {
    NSString *lo = [hint ?: @"" lowercaseString];
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, CGRectGetMinX(rect), CGRectGetMinY(rect));
    CGContextScaleCTM(ctx, CGRectGetWidth(rect) / 16.0, CGRectGetHeight(rect) / 16.0);
    CGContextSetFillColorWithColor(ctx, color.CGColor);
    if ([lo containsString:@"slack"]) {
        cap_add_rrect(ctx, 4.25, 1.0, 2.5, 9.0, 1.25); cap_add_rrect(ctx, 9.25, 6.0, 2.5, 9.0, 1.25);
        cap_add_rrect(ctx, 6.0, 4.25, 9.0, 2.5, 1.25); cap_add_rrect(ctx, 1.0, 9.25, 9.0, 2.5, 1.25);
        CGContextFillPath(ctx);
    } else if ([lo containsString:@"teams"]) {
        cap_add_rrect(ctx, 1.0, 3.5, 10.0, 10.0, 1.5);
        CGContextMoveToPoint(ctx, 3.5, 6.0); CGContextAddLineToPoint(ctx, 8.5, 6.0); CGContextAddLineToPoint(ctx, 8.5, 7.5);
        CGContextAddLineToPoint(ctx, 6.75, 7.5); CGContextAddLineToPoint(ctx, 6.75, 11.0); CGContextAddLineToPoint(ctx, 5.25, 11.0);
        CGContextAddLineToPoint(ctx, 5.25, 7.5); CGContextAddLineToPoint(ctx, 3.5, 7.5); CGContextClosePath(ctx);
        CGContextEOFillPath(ctx);
        CGContextFillEllipseInRect(ctx, CGRectMake(11.5, 2.5, 3.5, 3.5));
        cap_add_rrect(ctx, 12.0, 7.0, 3.0, 5.0, 1.5); CGContextFillPath(ctx);
    } else if ([lo containsString:@"zoom"]) {
        cap_add_rrect(ctx, 1.0, 1.0, 14.0, 14.0, 4.0); cap_add_rrect(ctx, 3.0, 5.5, 7.0, 5.0, 1.0);
        CGContextMoveToPoint(ctx, 10.75, 7.25); CGContextAddLineToPoint(ctx, 13.0, 5.75);
        CGContextAddLineToPoint(ctx, 13.0, 10.25); CGContextAddLineToPoint(ctx, 10.75, 8.75); CGContextClosePath(ctx);
        CGContextEOFillPath(ctx);
    } else if ([lo containsString:@"meet"]) {
        cap_add_rrect(ctx, 1.0, 3.5, 10.0, 9.0, 1.5);
        CGContextMoveToPoint(ctx, 11.75, 7.0); CGContextAddLineToPoint(ctx, 15.0, 4.5);
        CGContextAddLineToPoint(ctx, 15.0, 11.5); CGContextAddLineToPoint(ctx, 11.75, 9.0); CGContextClosePath(ctx);
        CGContextFillPath(ctx);
    } else if ([lo containsString:@"webex"]) {
        CGContextAddEllipseInRect(ctx, CGRectMake(1.0, 1.0, 14.0, 14.0));
        CGContextMoveToPoint(ctx, 4.5, 6.0); CGContextAddLineToPoint(ctx, 6.0, 11.0); CGContextAddLineToPoint(ctx, 7.25, 11.0);
        CGContextAddLineToPoint(ctx, 8.0, 8.25); CGContextAddLineToPoint(ctx, 8.75, 11.0); CGContextAddLineToPoint(ctx, 10.0, 11.0);
        CGContextAddLineToPoint(ctx, 11.5, 6.0); CGContextAddLineToPoint(ctx, 10.1, 6.0); CGContextAddLineToPoint(ctx, 9.25, 9.1);
        CGContextAddLineToPoint(ctx, 8.6, 6.0); CGContextAddLineToPoint(ctx, 7.4, 6.0); CGContextAddLineToPoint(ctx, 6.75, 9.1);
        CGContextAddLineToPoint(ctx, 5.9, 6.0); CGContextClosePath(ctx); CGContextEOFillPath(ctx);
    } else {
        cap_add_rrect(ctx, 1.0, 3.5, 9.5, 9.0, 2.0);
        CGContextMoveToPoint(ctx, 11.5, 6.85); CGContextAddLineToPoint(ctx, 14.6, 4.8); CGContextAddLineToPoint(ctx, 14.9, 5.3);
        CGContextAddLineToPoint(ctx, 14.9, 10.7); CGContextAddLineToPoint(ctx, 14.6, 11.2); CGContextAddLineToPoint(ctx, 11.5, 9.15);
        CGContextClosePath(ctx); CGContextFillPath(ctx);
    }
    CGContextRestoreGState(ctx);
}

static inline BOOL hex_is_known_service_glyph(NSString *hint) {
    NSString *lo = [hint ?: @"" lowercaseString];
    return [lo containsString:@"slack"] || [lo containsString:@"teams"] || [lo containsString:@"zoom"]
        || [lo containsString:@"meet"] || [lo containsString:@"webex"];
}

static inline void cap_draw_globe_glyph(CGContextRef ctx, NSRect box, NSColor *color) {
    if ([NSImage imageWithSystemSymbolName:@"globe" accessibilityDescription:nil]) {
        cap_draw_symbol(@"globe", box, 15.5, NSFontWeightRegular, color, 1.0);
        return;
    }
    CGContextSaveGState(ctx);
    CGContextSetStrokeColorWithColor(ctx, color.CGColor);
    CGContextSetLineWidth(ctx, 1.25);
    CGRect r = CGRectInset(NSRectToCGRect(box), 1.5, 1.5);
    CGContextStrokeEllipseInRect(ctx, r);
    CGContextStrokeEllipseInRect(ctx, CGRectInset(r, CGRectGetWidth(r) * 0.24, 0.0));
    CGContextMoveToPoint(ctx, CGRectGetMinX(r), CGRectGetMidY(r));
    CGContextAddLineToPoint(ctx, CGRectGetMaxX(r), CGRectGetMidY(r));
    CGContextStrokePath(ctx);
    CGContextRestoreGState(ctx);
}

static inline NSImage *cap_cached_app_icon(NSString *bundleId) {
    if (!bundleId || bundleId.length == 0) return nil;
    static NSCache<NSString *, id> *cache = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ cache = [[NSCache alloc] init]; cache.countLimit = 32; });
    id hit = [cache objectForKey:bundleId];
    if (hit) return (hit == NSNull.null) ? nil : (NSImage *)hit;
    NSURL *appURL = [[NSWorkspace sharedWorkspace] URLForApplicationWithBundleIdentifier:bundleId];
    NSImage *img = (appURL && appURL.path.length > 0) ? [[NSWorkspace sharedWorkspace] iconForFile:appURL.path] : nil;
    [cache setObject:(img ?: (id)NSNull.null) forKey:bundleId];
    return img;
}

static inline void cap_draw_offer_mark(CGContextRef ctx, NSRect slot, NSString *bundleHint,
                                       NSString *labelHint, BOOL onWeb, BOOL dark) {
    if (!onWeb && bundleHint.length > 0) {
        NSImage *img = cap_cached_app_icon(bundleHint);
        if (img) {
            [img drawInRect:slot fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
                   fraction:1.0 respectFlipped:YES hints:@{ NSImageHintInterpolation: @(NSImageInterpolationHigh) }];
            return;
        }
    }
    NSColor *muted = cap_gray(dark ? 174 : 92, 1.0);
    NSRect gr = NSMakeRect(NSMidX(slot) - 9.0, NSMidY(slot) - 9.0, 18.0, 18.0);
    NSString *combined = [NSString stringWithFormat:@"%@ %@", bundleHint ?: @"", labelHint ?: @""];
    if (onWeb && !hex_is_known_service_glyph(combined)) {
        cap_draw_globe_glyph(ctx, gr, muted);
    } else {
        hex_draw_provider_glyph(ctx, combined, NSRectToCGRect(gr), muted);
    }
}

static inline void cap_draw_app_tile(CGContextRef ctx, NSRect rect, NSString *hint, BOOL dark, CGFloat hair) {
    CGRect r = NSRectToCGRect(rect);
    cap_fill_rrect(ctx, r, 5.0, cap_gray(dark ? 46 : 242, 1.0));
    cap_stroke_rrect(ctx, CGRectInset(r, hair * 0.5, hair * 0.5), 5.0 - hair * 0.5, hair, cap_gray(dark ? 40 : 219, 1.0));
    hex_draw_provider_glyph(ctx, hint, CGRectMake(NSMidX(rect) - 7.5, NSMidY(rect) - 7.5, 15.0, 15.0), cap_gray(dark ? 174 : 92, 1.0));
}
#endif // __OBJC__

#endif