// Critically damped spring stage, throw/glide physics, and smoked-glass shell helpers for meeting_capsule_mac.m.
// Constants and Track retargeting match Rust Hex's `meeting_capsules/{stage,presence,throw,panel}.rs` and `glass.rs`.

#ifndef HEX_MEETING_CAPSULE_ANIM_H
#define HEX_MEETING_CAPSULE_ANIM_H

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#define CAP_TAU 6.283185307179586f
#define CAP_OPEN_DUR 0.28f
#define CAP_CLOSE_DUR 0.24f
#define CAP_WIDTH_LEAD 0.82f
#define CAP_ENTER_DUR 0.20f
#define CAP_EXIT_DUR 0.16f
#define CAP_REDUCED_DUR 0.18f
#define CAP_OFFER_DUR 0.30f
#define CAP_OFFER_REDUCED_DUR 0.24f
#define CAP_STAGGER 0.025f
#define CAP_UNCOVER 32.0f
#define CAP_VEIL_MAX 24.0f
#define CAP_VEIL_REACH 0.035f
#define CAP_VEIL_EASE 0.05f
#define CAP_PRESENCE_SCALE 0.96f
#define CAP_RETARGET 0.03f
#define CAP_MOMENTUM 0.25f
#define CAP_SUBSTEPS 4
#define CAP_MAX_ROWS 6
#define CAP_GLIDE_DUR 0.32f
#define CAP_GLIDE_SETTLED 0.5f
#define CAP_VEL_WINDOW 0.08
#define CAP_VEL_MIN_SPAN 0.008
#define CAP_MAX_SPEED 6000.0f
#define CAP_DECEL 0.998f
#define CAP_THROW_SAMPLES 16

static inline float cap_anim_clamp(float v, float lo, float hi) { return v < lo ? lo : (v > hi ? hi : v); }
static inline float cap_anim_smooth(float t) {
    float c = cap_anim_clamp(t, 0.0f, 1.0f);
    return c * c * (3.0f - 2.0f * c);
}
static inline float cap_grid(float v) { return roundf(v * 64.0f) / 64.0f; }

// Exact closed-form critically damped spring advance (bounce = 0, omega = 2*pi/duration).
static inline void cap_spring_crit(float *x, float *v, float target, float duration, float dt) {
    if (duration <= 1e-4f) { *x = target; *v = 0.0f; return; }
    float w = CAP_TAU / duration;
    float e = expf(-w * dt);
    float c1 = *x - target;
    float c2 = *v + w * c1;
    *x = target + (c1 + c2 * dt) * e;
    *v = (c2 - w * (c1 + c2 * dt)) * e;
}

// One momentum-aware retargeting spring track (4 substeps/frame so mid-flight reversals bend smoothly).
typedef struct {
    float x, v, pull, to, ease;
} CapTrack;

static inline CapTrack cap_track_at(float x) {
    return (CapTrack){ x, 0.0f, x, x, 0.0f };
}

static inline bool cap_track_step(CapTrack *t, float to, float duration, float dt, float rest) {
    if (t->x == to && t->v == 0.0f) {
        *t = cap_track_at(to);
        return false;
    }
    if (to != t->to) {
        float reach = (CAP_TAU / (duration > 0.01f ? duration : 0.01f)) * fabsf(to - t->x);
        float denom = CAP_MOMENTUM * reach;
        float carried = denom > 1e-6f ? fminf(fabsf(t->v) / denom, 1.0f) : 1.0f;
        t->to = to;
        t->ease = CAP_RETARGET * carried;
    }
    float h = dt / (float)CAP_SUBSTEPS;
    for (int i = 0; i < CAP_SUBSTEPS; i++) {
        t->pull = (t->ease < 1e-4f) ? to : (to + (t->pull - to) * expf(-h / t->ease));
        cap_spring_crit(&t->x, &t->v, t->pull, duration, h);
    }
    if (fabsf(t->x - to) < rest && fabsf(t->v) < rest * 20.0f && fabsf(t->pull - to) < rest) {
        *t = cap_track_at(to);
    }
    return true;
}

typedef struct {
    CapTrack presence, w, h, radius, field_w, offer_t;
    CapTrack rows[CAP_MAX_ROWS];
    float row_delay[CAP_MAX_ROWS];
    int prev_rows;
    float veil_x, veil_y;
    bool initialized, reduced;
} CapStage;

static inline void cap_stage_reset(CapStage *s) { memset(s, 0, sizeof(*s)); }

static inline void cap_stage_snap(CapStage *s, float w, float h, float r, float field_w,
                                  float presence, int visible_rows, bool offer_rules) {
    s->presence = cap_track_at(presence);
    s->w = cap_track_at(w);
    s->h = cap_track_at(h);
    s->radius = cap_track_at(r);
    s->field_w = cap_track_at(field_w);
    s->offer_t = cap_track_at(offer_rules ? 1.0f : 0.0f);
    for (int i = 0; i < CAP_MAX_ROWS; i++) {
        s->rows[i] = cap_track_at(i < visible_rows ? 1.0f : 0.0f);
        s->row_delay[i] = 0.0f;
    }
    s->prev_rows = visible_rows;
    s->veil_x = 0.0f;
    s->veil_y = 0.0f;
    s->initialized = true;
}

// Seeds a fresh capsule at its final outline with presence at 0 so it enters via soft corner-anchored fade/scale.
static inline void cap_stage_begin_enter(CapStage *s, float w, float h, float r, float field_w,
                                         int visible_rows, bool offer_rules, bool reduced) {
    cap_stage_snap(s, w, h, r, field_w, 0.0f, visible_rows, offer_rules);
    s->presence.to = 0.0f;
    s->reduced = reduced;
}

static inline float cap_veil_toward(float from, float to, float ease) {
    float next = from + (to - from) * ease;
    return (to == 0.0f && next < 0.05f) ? 0.0f : next;
}

static inline bool cap_stage_step(CapStage *s, float dt, float tw, float th, float tr, float tfield,
                                  float tpres, int visible_rows, bool offer_rules, bool reduced) {
    if (visible_rows < 0) visible_rows = 0;
    if (visible_rows > CAP_MAX_ROWS) visible_rows = CAP_MAX_ROWS;
    if (!s->initialized) {
        cap_stage_begin_enter(s, tw, th, tr, tfield, visible_rows, offer_rules, reduced);
    }
    s->reduced = reduced;
    if (dt < 0.0f) dt = 0.0f;
    if (dt > 0.1f) dt = 0.1f;

    bool moving = false;
    float p_dur = reduced ? CAP_REDUCED_DUR : ((tpres >= s->presence.x) ? CAP_ENTER_DUR : CAP_EXIT_DUR);
    if (cap_track_step(&s->presence, tpres, p_dur, dt, 0.01f)) moving = true;

    if (reduced) {
        if (s->w.x != tw || s->h.x != th || s->radius.x != tr || s->field_w.x != tfield) moving = true;
        s->w = cap_track_at(tw);
        s->h = cap_track_at(th);
        s->radius = cap_track_at(tr);
        s->field_w = cap_track_at(tfield);
        for (int i = 0; i < CAP_MAX_ROWS; i++) {
            float rt = (i < visible_rows) ? 1.0f : 0.0f;
            s->row_delay[i] = 0.0f;
            if (cap_track_step(&s->rows[i], rt, CAP_REDUCED_DUR, dt, 0.01f)) moving = true;
        }
        if (cap_track_step(&s->offer_t, offer_rules ? 1.0f : 0.0f, CAP_OFFER_REDUCED_DUR, dt, 0.002f)) moving = true;
        s->prev_rows = visible_rows;
        s->veil_x = 0.0f;
        s->veil_y = 0.0f;
        return moving;
    }

    bool growing = (tw * th) >= (s->w.x * s->h.x);
    float body_dur = growing ? CAP_OPEN_DUR : CAP_CLOSE_DUR;
    float w_dur = body_dur * CAP_WIDTH_LEAD;
    if (cap_track_step(&s->w, tw, w_dur, dt, 0.05f)) moving = true;
    if (cap_track_step(&s->h, th, body_dur, dt, 0.05f)) moving = true;
    if (cap_track_step(&s->radius, tr, body_dur, dt, 0.02f)) moving = true;
    if (cap_track_step(&s->field_w, tfield, w_dur, dt, 0.05f)) moving = true;

    if (visible_rows != s->prev_rows) {
        if (visible_rows > s->prev_rows) {
            int rank = 0;
            for (int i = s->prev_rows; i < visible_rows; i++) {
                if (s->rows[i].x < 0.05f) s->row_delay[i] = (float)rank * CAP_STAGGER;
                rank++;
            }
        } else {
            for (int i = visible_rows; i < CAP_MAX_ROWS; i++) s->row_delay[i] = 0.0f;
        }
        s->prev_rows = visible_rows;
    }
    for (int i = 0; i < CAP_MAX_ROWS; i++) {
        float rt = (i < visible_rows) ? 1.0f : 0.0f;
        if (rt > 0.5f && s->row_delay[i] > 0.0f) {
            s->row_delay[i] -= dt;
            if (s->row_delay[i] < 0.0f) s->row_delay[i] = 0.0f;
            moving = true;
            continue;
        }
        float r_dur = (rt > 0.5f) ? CAP_ENTER_DUR : CAP_EXIT_DUR;
        if (cap_track_step(&s->rows[i], rt, r_dur, dt, 0.01f)) moving = true;
    }

    if (cap_track_step(&s->offer_t, offer_rules ? 1.0f : 0.0f, CAP_OFFER_DUR, dt, 0.002f)) moving = true;

    float rx = fminf(fminf(fabsf(s->w.v) * CAP_VEIL_REACH, CAP_VEIL_MAX), fmaxf(s->w.x * 0.5f, 0.0f));
    float ry = fminf(fminf(fabsf(s->h.v) * CAP_VEIL_REACH, CAP_VEIL_MAX), fmaxf(s->h.x * 0.5f, 0.0f));
    float ve = 1.0f - expf(-dt / CAP_VEIL_EASE);
    s->veil_x = cap_veil_toward(s->veil_x, rx, ve);
    s->veil_y = cap_veil_toward(s->veil_y, ry, ve);
    if (s->veil_x > 0.0f || s->veil_y > 0.0f) moving = true;
    return moving;
}

static inline float cap_stage_scale(const CapStage *s) {
    if (!s->initialized || s->reduced) return 1.0f;
    float p = cap_anim_clamp(s->presence.x, 0.0f, 1.0f);
    return CAP_PRESENCE_SCALE + (1.0f - CAP_PRESENCE_SCALE) * p;
}

static inline float cap_stage_row_alpha(const CapStage *s, int order_idx, float target_w, float near_h, float row_h) {
    if (order_idx < 0 || order_idx >= CAP_MAX_ROWS) return 0.0f;
    float a = cap_anim_clamp(s->rows[order_idx].x, 0.0f, 1.0f);
    if (s->reduced) return a;
    float ux = cap_anim_smooth((s->w.x - (target_w - CAP_UNCOVER)) / CAP_UNCOVER);
    float uy = cap_anim_smooth((s->h.x - near_h) / (row_h > 1.0f ? row_h : 1.0f));
    return a * ux * uy;
}

static inline float cap_stage_offer_page(const CapStage *s, bool *out_rules) {
    float split = s->reduced ? 0.5f : 0.69f;
    float t = cap_anim_clamp(s->offer_t.x, 0.0f, 1.0f);
    bool rules = t > split;
    if (out_rules) *out_rules = rules;
    float raw = rules ? ((t - split) / (1.0f - split)) : ((split - t) / split);
    return cap_anim_clamp(raw * 1.45f, 0.0f, 1.0f);
}

// Drag velocity history + analytic critically-damped corner throw/glide.
typedef struct { double t; float x, y; } CapThrowSample;
typedef struct {
    CapThrowSample ring[CAP_THROW_SAMPLES];
    int head, count;
    bool gliding;
    float x, y, vx, vy, tx, ty;
    uint64_t target_corner;
} CapThrow;

static inline void cap_throw_reset(CapThrow *th) { memset(th, 0, sizeof(*th)); }

static inline void cap_throw_sample(CapThrow *th, double t, float x, float y) {
    th->ring[th->head] = (CapThrowSample){ t, x, y };
    th->head = (th->head + 1) % CAP_THROW_SAMPLES;
    if (th->count < CAP_THROW_SAMPLES) th->count++;
}

static inline void cap_throw_press(CapThrow *th, double t, float x, float y) {
    th->gliding = false;
    th->vx = 0.0f;
    th->vy = 0.0f;
    th->head = 0;
    th->count = 0;
    cap_throw_sample(th, t, x, y);
}

static inline void cap_throw_velocity(const CapThrow *th, float *out_vx, float *out_vy) {
    *out_vx = 0.0f; *out_vy = 0.0f;
    if (th->count < 2) return;
    int last_i = (th->head + CAP_THROW_SAMPLES - 1) % CAP_THROW_SAMPLES;
    CapThrowSample newest = th->ring[last_i];
    CapThrowSample oldest = newest;
    for (int k = 1; k < th->count; k++) {
        int idx = (last_i + CAP_THROW_SAMPLES - k) % CAP_THROW_SAMPLES;
        CapThrowSample s = th->ring[idx];
        if (newest.t - s.t > CAP_VEL_WINDOW) break;
        oldest = s;
    }
    double span = newest.t - oldest.t;
    if (span < CAP_VEL_MIN_SPAN) return;
    float vx = (float)((newest.x - oldest.x) / span);
    float vy = (float)((newest.y - oldest.y) / span);
    float spd = hypotf(vx, vy);
    if (spd > CAP_MAX_SPEED && spd > 0.0f) {
        float sc = CAP_MAX_SPEED / spd;
        vx *= sc; vy *= sc;
    }
    *out_vx = vx; *out_vy = vy;
}

static inline void cap_throw_coast(float vx, float vy, float *out_dx, float *out_dy) {
    float k = (CAP_DECEL / (1.0f - CAP_DECEL)) / 1000.0f;
    *out_dx = vx * k;
    *out_dy = vy * k;
}

static inline void cap_throw_start_glide(CapThrow *th, float x, float y, float vx, float vy,
                                         float tx, float ty, uint64_t corner) {
    th->gliding = true;
    th->x = x; th->y = y; th->vx = vx; th->vy = vy;
    th->tx = tx; th->ty = ty; th->target_corner = corner;
}

static inline bool cap_throw_step_glide(CapThrow *th, float dt) {
    if (!th->gliding) return false;
    if (dt < 0.0f) dt = 0.0f;
    if (dt > 0.1f) dt = 0.1f;
    cap_spring_crit(&th->x, &th->vx, th->tx, CAP_GLIDE_DUR, dt);
    cap_spring_crit(&th->y, &th->vy, th->ty, CAP_GLIDE_DUR, dt);
    if (fabsf(th->x - th->tx) <= CAP_GLIDE_SETTLED && fabsf(th->y - th->ty) <= CAP_GLIDE_SETTLED &&
        fabsf(th->vx) <= CAP_GLIDE_SETTLED * 10.0f && fabsf(th->vy) <= CAP_GLIDE_SETTLED * 10.0f) {
        th->x = th->tx; th->y = th->ty; th->vx = 0.0f; th->vy = 0.0f;
        th->gliding = false;
        return false;
    }
    return true;
}

#if defined(__OBJC__) && defined(HEX_MEETING_CAPSULE_WAVE_H)
static inline CGFloat cap_clamp_rrect_rad(CGRect r, CGFloat rad) {
    CGFloat maxR = fmin(CGRectGetWidth(r), CGRectGetHeight(r)) * 0.5 - 0.01;
    return maxR > 0.0 ? fmax(0.0, fmin(rad, maxR)) : 0.0;
}

// Draws Rust Hex's exact smoked-glass shell shadow (when `drawShadow`) + outer seal + opaque body.
static inline void cap_draw_shell_bg(CGContextRef ctx, CGRect cr, CGFloat rad, BOOL dark, BOOL drawShadow) {
    CGFloat r = cap_clamp_rrect_rad(cr, rad);
    CGPathRef p = CGPathCreateWithRoundedRect(cr, r, r, NULL);
    NSColor *body = dark ? cap_rgb(25, 25, 28, 1.0) : cap_gray(255, 1.0);
    if (drawShadow) {
        CGFloat lift = (CGFloat)cap_anim_smooth(((float)CGRectGetHeight(cr) - 44.0f) / 36.0f);
        CGFloat ambY = dark ? (2.4 + 3.6 * lift) : (2.5 + 2.5 * lift);
        CGFloat ambB = dark ? (7.0 + 11.0 * lift) : (8.0 + 8.0 * lift);
        CGFloat ambA = dark ? (0.14 + 0.10 * lift) : (0.10 + 0.05 * lift);
        CGContextSaveGState(ctx);
        CGContextSetShadowWithColor(ctx, CGSizeMake(0.0, ambY), ambB, cap_gray(0, ambA).CGColor);
        CGContextSetFillColorWithColor(ctx, body.CGColor);
        CGContextAddPath(ctx, p); CGContextFillPath(ctx);
        CGContextRestoreGState(ctx);

        CGContextSaveGState(ctx);
        CGContextSetShadowWithColor(ctx, CGSizeMake(0.0, dark ? 0.9 : 1.0), dark ? 2.6 : 2.5,
                                    cap_gray(0, dark ? 0.30 : 0.10).CGColor);
        CGContextSetFillColorWithColor(ctx, body.CGColor);
        CGContextAddPath(ctx, p); CGContextFillPath(ctx);
        CGContextRestoreGState(ctx);
    }
    if (dark) {
        CGRect sealR = CGRectInset(cr, -0.25, -0.25);
        cap_stroke_rrect(ctx, sealR, cap_clamp_rrect_rad(sealR, r + 0.25), 0.5, cap_gray(0, 0.46));
    }
    CGContextSetFillColorWithColor(ctx, body.CGColor);
    CGContextAddPath(ctx, p); CGContextFillPath(ctx);
    CGPathRelease(p);
}

static inline void cap_draw_shell_rim(CGContextRef ctx, CGRect cr, CGFloat rad, BOOL dark, CGFloat hair) {
    if (dark) {
        CGRect ir = CGRectInset(cr, 0.25, 0.25);
        cap_stroke_grad_rrect(ctx, ir, cap_clamp_rrect_rad(ir, rad - 0.25), 0.5,
                              cap_rgb(242, 247, 255, 0.40), cap_rgb(242, 247, 255, 0.045));
    } else {
        CGRect ir = CGRectInset(cr, hair * 0.5, hair * 0.5);
        cap_stroke_rrect(ctx, ir, cap_clamp_rrect_rad(ir, rad - hair * 0.5), hair, cap_gray(229, 1.0));
    }
}

// Feathers moving edges into the opaque shell body so the expanding/collapsing border never hard-slices labels.
static inline void cap_draw_edge_veil(CGContextRef ctx, CGRect cr, BOOL right, BOOL bottom,
                                      CGFloat vx, CGFloat vy, BOOL dark) {
    if (vx <= 0.25 && vy <= 0.25) return;
    NSColor *solid = dark ? cap_rgb(25, 25, 28, 1.0) : cap_gray(255, 1.0);
    NSColor *clear = [solid colorWithAlphaComponent:0.0];
    CGFloat locs[2] = { 0.0, 1.0 };
    CGGradientRef g = CGGradientCreateWithColors(cap_srgb_space(), (__bridge CFArrayRef)@[ (__bridge id)solid.CGColor, (__bridge id)clear.CGColor ], locs);
    if (!g) return;
    if (vx > 0.25) {
        CGFloat x0 = right ? CGRectGetMinX(cr) : CGRectGetMaxX(cr);
        CGFloat x1 = right ? (x0 + vx) : (x0 - vx);
        CGContextSaveGState(ctx);
        CGContextClipToRect(ctx, CGRectMake(fmin(x0, x1), CGRectGetMinY(cr), vx, CGRectGetHeight(cr)));
        CGContextDrawLinearGradient(ctx, g, CGPointMake(x0, 0), CGPointMake(x1, 0), 0);
        CGContextRestoreGState(ctx);
    }
    if (vy > 0.25) {
        CGFloat y0 = bottom ? CGRectGetMinY(cr) : CGRectGetMaxY(cr);
        CGFloat y1 = bottom ? (y0 + vy) : (y0 - vy);
        CGContextSaveGState(ctx);
        CGContextClipToRect(ctx, CGRectMake(CGRectGetMinX(cr), fmin(y0, y1), CGRectGetWidth(cr), vy));
        CGContextDrawLinearGradient(ctx, g, CGPointMake(0, y0), CGPointMake(0, y1), 0);
        CGContextRestoreGState(ctx);
    }
    CGGradientRelease(g);
}
#endif
#endif