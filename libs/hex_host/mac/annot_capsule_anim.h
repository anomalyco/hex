// How the Annotate island, its content and its session list move (annot_capsule_view.h), on the shared springs.
// Pure C on synthetic time, so annot_overlay_tests.m can step every morph without a window.
#ifndef HEX_ANNOT_CAPSULE_ANIM_H
#define HEX_ANNOT_CAPSULE_ANIM_H

#include "hex_glass_tokens.h"

static const HgCurve AC_C_SHELL = { 0.34, 0.20 };  // the glass, and whatever rides its walls
static const HgCurve AC_C_FOLD = { 0.30, 0.0 };    // the list folding up: the glass must not dip under the pill
static const HgCurve AC_C_ENTER = { 0.36, 0.22 };
static const HgCurve AC_C_APPEAR = { 0.16, 0.0 };
static const HgCurve AC_C_EXIT = { 0.24, 0.0 };
static const HgCurve AC_C_OUT = { 0.19, 0.0 };     // outgoing content: a faint haze after 75 ms
static const HgCurve AC_C_IN = { 0.25, 0.0 };      // incoming content: 90% there 160 ms after it starts
static const double AC_WAIT = 0.0;                 // one starts to dissolve into the other at once
static const HgCurve AC_C_SWAP = { 0.24, 0.0 };    // one glyph or label turning into another
static const HgCurve AC_C_POP = { 0.38, 0.30 };
static const HgCurve AC_C_REDUCED = { 0.16, 0.0 };

// ---- Blur-morph: how content looks at presence `q`, from 0 (dissolved) to 1 (crisp) ----
// Coming and going share one curve, so a change of mind halfway turns around without a jump. Content only
// ever shrinks toward the pill's centre line; nothing moves up or down.
static const double AC_BLUR = 8.0, AC_SHRINK = 0.08;
static inline double ac_look_blur(double q) { return AC_BLUR * pow(1.0 - hg_unit(q), 1.35); }
static inline double ac_look_alpha(double q) { return pow(hg_unit(q), 1.2); }
static inline double ac_look_scale(double q) { return 1.0 - AC_SHRINK * (1.0 - hg_unit(q)); }
// The list is nearly its own size from the start. The glass uncovers it like a drawer; nothing is squeezed.
static inline double ac_look_sheet(double q) { return 0.955 + 0.045 * hg_unit(q); }

// How much content laid out for a glass `span` wide has to shrink to stay inside one that is `room` wide. Content
// stands HG_INSET in from the walls and may use most of that, so walls that spring past their mark and back
// never squeeze what has already arrived.
static inline double ac_fit(double room, double span) { return hg_unit((room - 4.0) / fmax(1.0, span - 2.0 * HG_INSET)); }

// ---- The glass itself: how large, where inside its fixed panel, and how present ----
static const double AC_SEED = 0.22; // it enters at this share of its width
static inline double ac_seed(double w) { return fmax(HG_PILL_H, w * AC_SEED); }
// It leaves as a drop. Height goes first, so even an open list is a pill before it is small, then width, and it
// is whole for a moment before it fades.
static const HgCurve AC_C_DROP_W = { 0.36, 0.0 }, AC_C_DROP_H = { 0.20, 0.0 }, AC_C_DROP_ROUND = { 0.16, 0.0 };
static const double AC_DROP_W = 52.0, AC_DROP_R = 56.0, AC_DROP_HOLD = 0.07;
typedef struct {
    HgTrack w, h;
    HgTrack dx, dy;              // from its usual place in the panel, so it can hold still while the panel moves
    HgTrack scale, rise, alpha;
    HgTrack round;               // its corners, from the island's own to as round as a drop's
    double hold;                 // seconds before it starts to fade
    double full;                 // the width it had before it began to leave
    bool reduced, leaving;
} AcStage;

static inline void ac_stage_init(AcStage *s, double pill_h) {
    *s = (AcStage){ .w = hg_at(0.0), .h = hg_at(pill_h), .dx = hg_at(0.0), .dy = hg_at(0.0) };
    s->scale = hg_at(0.86);
    s->rise = hg_at(-12.0);
    s->alpha = hg_at(0.0);
}
// Both only retarget, so an island shown again halfway through leaving turns around smoothly, and either may be
// asked for twice.
static inline void ac_stage_enter(AcStage *s) {
    if (s->leaving) s->w.to = s->full;
    s->leaving = false;
    s->round.to = s->hold = 0.0;
    s->scale.to = 1.0; s->rise.to = 0.0; s->alpha.to = 1.0;
}
static inline void ac_stage_leave(AcStage *s) {
    if (s->leaving) return;
    s->leaving = true;
    s->full = s->w.to;
    s->alpha.to = 0.0;
    if (s->reduced) return; // it only fades
    s->scale.to = 0.90;
    s->rise.to = -7.0;
    s->round.to = 1.0;
    s->hold = AC_DROP_HOLD;
    s->w.to = fmax(HG_PILL_H, fmin(s->w.to, AC_DROP_W));
}
static inline void ac_stage_settle(AcStage *s) {
    s->scale = hg_at(s->scale.to); s->rise = hg_at(s->rise.to); s->alpha = hg_at(s->alpha.to);
}
static inline bool ac_stage_gone(const AcStage *s) { return s->leaving && s->alpha.x == 0.0 && s->alpha.v == 0.0; }
static inline bool ac_stage_step(AcStage *s, double dt) {
    bool mv = false;
    if (s->reduced) {
        mv = s->w.x != s->w.to || s->h.x != s->h.to || s->dx.x != s->dx.to || s->dy.x != s->dy.to || s->scale.x != 1.0;
        s->w = hg_at(s->w.to);
        s->h = hg_at(s->h.to);
        s->dx = hg_at(s->dx.to);
        s->dy = hg_at(s->dy.to);
        s->rise = hg_at(0.0);
        s->scale = hg_at(1.0);
        s->round = hg_at(0.0);
        return hg_step(&s->alpha, AC_C_REDUCED, dt, 0.004) || mv;
    }
    mv |= hg_step(&s->w, s->leaving ? AC_C_DROP_W : AC_C_SHELL, dt, 0.04);
    mv |= hg_step_two(&s->h, AC_C_SHELL, s->leaving ? AC_C_DROP_H : AC_C_FOLD, dt, 0.04);
    mv |= hg_step(&s->round, AC_C_DROP_ROUND, dt, 0.004);
    if (s->h.x < HG_PILL_H) { s->h.x = HG_PILL_H; s->h.v = fmax(0.0, s->h.v); } // however fast it was folding
    mv |= hg_step(&s->dx, AC_C_SHELL, dt, 0.04);
    mv |= hg_step(&s->dy, AC_C_SHELL, dt, 0.04);
    mv |= hg_step(&s->scale, s->leaving ? AC_C_EXIT : AC_C_ENTER, dt, 0.0004);
    mv |= hg_step(&s->rise, s->leaving ? AC_C_EXIT : AC_C_ENTER, dt, 0.02);
    if (s->leaving && s->hold > 0.0) {
        s->hold -= dt;
        return true;
    }
    mv |= hg_step(&s->alpha, s->leaving ? AC_C_EXIT : AC_C_APPEAR, dt, 0.004);
    return mv;
}

// What the draw button shows. `locked` is pen mode; `held` is the momentary Shift or draw shortcut.
typedef struct { bool locked, held, laser, stroking; } AcPenState;
typedef struct { HgTrack on, depth, laser; } AcPen;

static inline void ac_pen_aim(AcPen *p, AcPenState s) {
    bool lit = s.locked || s.held || s.stroking;
    p->on.to = lit ? 1.0 : 0.0;
    p->laser.to = lit && s.laser ? 1.0 : 0.0;
    // Latched pen mode rests partly down, then sinks further under a stroke or Shift.
    p->depth.to = s.locked ? (s.held || s.stroking ? 0.85 : 0.35) : (lit ? 1.0 : 0.0);
}
static inline bool ac_pen_step(AcPen *p, double dt, bool reduced) {
    if (reduced) p->depth = hg_at(p->depth.to);
    bool mv = hg_step_two(&p->on, HG_C_DOWN, HG_C_HOVER_OUT, dt, 0.004);
    mv |= hg_step_two(&p->laser, HG_C_HOVER_IN, HG_C_HOVER_OUT, dt, 0.004);
    mv |= hg_step_two(&p->depth, HG_C_DOWN, HG_C_UP, dt, 0.004);
    return mv;
}
static inline double ac_pen_scale(const AcPen *p) { return 1.0 - 0.08 * p->depth.x; }

#endif