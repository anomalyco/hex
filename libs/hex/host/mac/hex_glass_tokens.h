// Numbers, springs and voice metering behind every floating glass surface (hex_glass_kit.h draws with them).
// Pure C on synthetic time, so tests can step any motion or feed any sound without a window or a microphone.
#ifndef HEX_GLASS_TOKENS_H
#define HEX_GLASS_TOKENS_H

#include <CoreGraphics/CGBase.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>

// ---- Shape: a pill is as round as it is tall, and what nests in it keeps an even gap round every corner ----
static const CGFloat HG_PILL_H = 44.0, HG_PILL_R = 22.0, HG_BTN = 32.0, HG_INSET = 6.0;
static const CGFloat HG_POP_R = 16.0, HG_POP_PAD = 6.0, HG_ROW_R = 10.0; // a menu, and a row in it
static inline CGFloat hg_inner_r(CGFloat outer_r, CGFloat inset) { return fmax(0.0, outer_r - inset); }

// ---- Ink: how strongly text and symbols stand on the glass, and how much a control lights up ----
static const CGFloat HG_INK = 0.96, HG_INK_2 = 0.76, HG_INK_3 = 0.38, HG_HAIR = 0.12;
static const CGFloat HG_HOVER = 0.15, HG_PRESS = 0.22, HG_ON = 0.18;

// ---- Colour ----
static const uint32_t HG_SMOKE = 0x0A0A10, HG_PAPER = 0xF7F7FA;
static const uint32_t HG_RED = 0xFF453A, HG_GREEN = 0x30D158, HG_AMBER = 0xFFD60A, HG_BLUE = 0x0A84FF;
// Shared v2 dark-glass button and chip tokens (Annotate island, Meeting bar, and popovers).
static const uint32_t HG_PRIMARY = 0xF8F7F5, HG_FROST = 0xF4F2EF, HG_DARK_INK = 0x101014;
static const uint32_t HG_STOP_TOP = 0xB8332E, HG_STOP_BOT = 0x8C1C1C;
static const uint32_t HG_STOP_TOP_HOT = 0xE54D45, HG_STOP_BOT_HOT = 0xBA2E2B, HG_STOP_EDGE = 0xFFB4AA;
static const CGFloat HG_CHIP_REST = 0.085, HG_CHIP_HOVER = 0.125, HG_CHIP_PRESS = 0.05, HG_CHIP_EDGE = 0.08, HG_CHIP_EDGE_HOVER = 0.18;
static const CGFloat HG_FROST_ON = 0.88, HG_PRIMARY_REST = 0.90, HG_STOP_EDGE_A = 0.34, HG_STOP_EDGE_HOVER = 0.30;
// Smoke in the glass. A pill is clear glass with just enough for white text, as in the dictation HUD. A sheet
// of small text takes frosted glass and a little more. Before macOS 26 a blur has to carry it all.
static const CGFloat HG_TINT_PILL = 0.50, HG_TINT_SHEET = 0.40, HG_TINT_BLUR = 0.46;

static inline double hg_unit(double v) { return v < 0.0 ? 0.0 : (v > 1.0 ? 1.0 : v); }
static inline double hg_ease(double v) { double t = hg_unit(v); return t * t * (3.0 - 2.0 * t); }

// ---- Springs: `dur` is the natural period in seconds (SwiftUI's response), `bounce` is 1 - damping ----
typedef struct { double dur, bounce; } HgCurve;
typedef struct { double x, v, to; } HgTrack;
static const HgCurve HG_C_HOVER_IN = { 0.12, 0.0 }, HG_C_HOVER_OUT = { 0.24, 0.0 };
static const HgCurve HG_C_DOWN = { 0.11, 0.0 }, HG_C_UP = { 0.34, 0.42 };
static const HgCurve HG_C_ENTER = { 0.36, 0.22 }, HG_C_MOVE = { 0.34, 0.16 };

static inline HgTrack hg_at(double x) { return (HgTrack){ x, 0.0, x }; }
static inline HgTrack hg_from(double x, double to) { return (HgTrack){ x, 0.0, to }; }
// Exact solution, so frame pacing never changes the motion and no step can blow up.
static inline void hg_spring(HgTrack *t, HgCurve c, double dt) {
    double w = 2.0 * M_PI / c.dur, z = 1.0 - c.bounce;
    double d = t->x - t->to, e = exp(-z * w * dt);
    if (z > 0.9999) {
        double k = t->v + w * d;
        t->x = t->to + (d + k * dt) * e;
        t->v = (t->v - w * k * dt) * e;
        return;
    }
    double wd = w * sqrt(1.0 - z * z), s = sin(wd * dt), o = cos(wd * dt);
    double k = (t->v + z * w * d) / wd;
    t->x = t->to + (d * o + k * s) * e;
    t->v = ((k * wd - z * w * d) * o - (d * wd + z * w * k) * s) * e;
}
// Advances `t`, landing exactly on its target once within `rest`. False when it was already there.
static inline bool hg_step(HgTrack *t, HgCurve c, double dt, double rest) {
    if (t->x == t->to && t->v == 0.0) return false;
    hg_spring(t, c, dt);
    if (fabs(t->x - t->to) < rest && fabs(t->v) < rest * 24.0) { t->x = t->to; t->v = 0.0; }
    return true;
}
static inline bool hg_step_two(HgTrack *t, HgCurve up, HgCurve down, double dt, double rest) {
    return hg_step(t, t->to >= t->x ? up : down, dt, rest);
}

// ---- Voice: raw RMS in, 0 to 1 out ----
// Speech at a Mac's microphone is an RMS of 0.002 to 0.1, so a level drawn linearly never leaves the floor.
// Loudness is heard in decibels, and that is how it is measured here.
static inline double hg_db(double rms) { return 20.0 * log10((rms > 0.0 ? rms : 0.0) + 1e-6); }
// Where a sound sits between a quiet room and a loud voice, on its own.
static inline double hg_voice_level(double raw_rms) { return hg_unit((hg_db(raw_rms) + 58.0) / 40.0); }

// The dictation HUD's leveller: it learns the room and the speaker's peak, so a whisper moves the meter as a
// raised voice does. It rises in 35 ms and lets go slowly enough to look poured.
typedef struct { double room, peak, level; bool on; } HgVoice;
static const double HG_TICK = 1.0 / 240.0;
static inline void hg_follow(double *v, double to, double tau) { *v += (to - *v) * (1.0 - exp(-HG_TICK / tau)); }
static inline void hg_voice_tick(HgVoice *v, double rms) {
    if (!v->on) *v = (HgVoice){ -55.0, -30.0, 0.0, true };
    double db = fmax(-120.0, hg_db(rms));
    hg_follow(&v->room, db, db < v->room ? 0.3 : 6.0);
    double base = fmax(v->room, -60.0), least = base + 16.0;
    hg_follow(&v->peak, db > v->peak ? db : least, db > v->peak ? 0.04 : 3.0);
    v->peak = fmax(v->peak, least);
    double low = fmax(base + 5.0, v->peak - 24.0);
    // Full height is kept for a voice that is loud outright, not only loud for this speaker.
    double to = hg_unit((db - low) / fmax(1.0, v->peak - low)) * (0.62 + 0.38 * hg_voice_level(rms));
    hg_follow(&v->level, to, to > v->level ? 0.035 : 0.13);
    if (to == 0.0 && v->level < 0.002) v->level = 0.0;
}

// A living waveform. The middle bar is the voice now, and each neighbour is the voice a moment ago, so every
// syllable starts in the middle and travels out to both ends.
enum { HG_PAST = 128 };
typedef struct { HgVoice voice; double in, age, carry; float past[HG_PAST]; int head, quiet; } HgMeter;
static const double HG_RIPPLE = 0.036, HG_STALE = 0.15; // seconds per bar, and how long one reading stands in for the next

static inline void hg_meter_feed(HgMeter *m, double rms) { m->in = isfinite(rms) ? rms : 0.0; m->age = 0.0; }
// True while there is a voice to draw, down to its last ripple.
static inline bool hg_meter_step(HgMeter *m, double dt) {
    m->age += dt;
    if (m->age > HG_STALE) m->in = 0.0;
    m->carry = fmin(m->carry + dt, 0.1);
    for (; m->carry >= HG_TICK; m->carry -= HG_TICK) {
        hg_voice_tick(&m->voice, m->in);
        m->head = (m->head + 1) % HG_PAST;
        m->past[m->head] = (float)m->voice.level;
        m->quiet = m->voice.level > 0.0 ? 0 : (m->quiet < HG_PAST ? m->quiet + 1 : HG_PAST);
    }
    return m->quiet < HG_PAST;
}
static inline double hg_meter_ago(const HgMeter *m, double sec) {
    double at = fmin(sec / HG_TICK, HG_PAST - 2.0);
    int i = (int)at, a = (m->head + HG_PAST - i) % HG_PAST, b = (a + HG_PAST - 1) % HG_PAST;
    return m->past[a] + (m->past[b] - m->past[a]) * (at - i);
}
// How tall bar `i` of `n` stands, 0 to 1. Each has a slight life of its own under the voice, and with no voice
// a slow swell runs through them all to say the microphone is open.
static inline double hg_meter_bar(const HgMeter *m, int i, int n, double now, bool still) {
    double mid = (n - 1) * 0.5, off = fabs(i - mid), u = off / (mid + 1.0);
    double own = still ? 1.0 : 0.84 + 0.16 * sin(now * 2.0 * M_PI * (1.9 + 0.37 * ((i * 5) % n) / n * 4.0) + 2.4 * i);
    double swell = still ? 0.04 : 0.045 + 0.04 * sin(now * 2.0 * M_PI * 0.4 - 0.7 * off);
    return hg_unit(fmax(hg_meter_ago(m, off * HG_RIPPLE) * (1.0 - 0.66 * u * u) * own, swell));
}

#endif
