// Where the light on a glass island's rim is, and how strong: Live Words' voice envelopes and orbit
// (src/hud/compare.blood), docked at 9 o'clock. Pure C on synthetic time, so tests can step it without a GPU.
//   - Sanguine is the live look: it breathes and follows the voice, or runs round the rim while something works.
//   - Clear glass is the calm one. The two only ever cross-fade.
#ifndef HEX_GLASS_RIM_MOTION_H
#define HEX_GLASS_RIM_MOTION_H

#include "hex_glass_tokens.h"

// Everything the shader needs for one frame, in points. Floats only: it is compared and handed to the GPU as bytes.
typedef struct {
    float width, height, radius;
    float dpp;                 // pixels per point
    float sanguine_w;          // 1 = Sanguine, 0 = clear glass
    float strength, zoom;      // of Sanguine: how bright, and how deep into the wall
    float voice, pulse;        // body and syllable onsets
    float phase;               // radians clockwise from 9 o'clock, while `dock_t` is under 1
    float dock_t;              // 1 = resting at 9 o'clock
    float sent_w, sent_voice;    // the green light that says it went
    float amber_w;               // 1 = still, docked amber light (paused), ducking clear glass on the left
    float reach_from, reach_to;  // fade coloured light from the top edge on a tall card (0, 0 = none)
} HexGlassRimState;

// What a surface wants from its rim this frame.
typedef struct {
    double level;   // live voice, 0 to 1
    bool sanguine;  // rather than clear glass
    bool amber;     // still, docked amber light while paused
    bool orbit;     // run round the rim instead of resting at 9 o'clock
    float breathe;  // 0 to 1: amount of slow swell under the voice (0 settles to still)
    bool still;     // Reduce Motion: a steady light that only cross-fades
} HexRimAim;

typedef struct {
    double age;                       // since launch, for its flash
    double voice, fast, slow, floor;  // envelopes. The onset is what `fast` has over `slow`
    double angle, vel, target, omega, dock;
    double breath;                    // seconds into the swell
    double sent;                      // seconds since it went, or less than 0
    bool docked;                      // on its way to 9 o'clock, or there
    HgTrack sanguine;
    HgTrack amber;
} HexRimMotion;

enum { HEX_RIM_STILL = 0, HEX_RIM_BREATHES, HEX_RIM_MOVES };

static const double HEX_RIM_TURN = 2.0 * M_PI, HEX_RIM_FLASH = 0.275, HEX_RIM_BREATH = 1.9;
static const HgCurve HEX_RIM_WARM = { 0.18, 0.0 }, HEX_RIM_COOL = { 0.80, 0.0 }, HEX_RIM_PAUSE = { 0.42, 0.0 };
static const double HEX_RIM_SENT_WAIT = 0.06, HEX_RIM_SENT_RISE = 0.16, HEX_RIM_SENT_HOLD = 0.26, HEX_RIM_SENT_DECAY = 0.34;

// An exponential chase that lands, so a rim at rest is exactly the same from frame to frame.
static inline double hex_rim_chase(double cur, double to, double dt, double up, double down) {
    double tau = to > cur ? up : down;
    double next = cur + (to - cur) * dt / (tau + dt);
    return fabs(next - to) < 0.001 ? to : next;
}
static inline HexRimMotion hex_rim_at_rest(bool sanguine) {
    return (HexRimMotion){ .age = 1.0, .omega = 7.6, .dock = 1.0, .sent = -1.0, .docked = true, .sanguine = hg_at(sanguine ? 1.0 : 0.0) };
}
// Off once round the rim at Live Words' speed, landing at 9 o'clock.
static inline void hex_rim_launch(HexRimMotion *m) {
    *m = hex_rim_at_rest(true);
    m->age = m->dock = 0.0;
    m->vel = 27.0 + 14.0;
    m->target = 2.0 * HEX_RIM_TURN;
    m->omega = 9.6;
}
static inline void hex_rim_sent(HexRimMotion *m) { m->sent = 0.0; }
// The last glow of a surface that is leaving.
static inline void hex_rim_ember(HexRimMotion *m) { m->voice = fmax(m->voice, 0.7); }

static inline double hex_rim_onset(const HexRimMotion *m) { return hg_unit((m->fast - 0.52 * m->slow) * 2.15); }
static inline double hex_rim_flash(const HexRimMotion *m) { return hg_ease(m->age / 0.048) * (1.0 - hg_ease((m->age - 0.048) / (HEX_RIM_FLASH - 0.048))); }
static inline double hex_rim_sent_w(const HexRimMotion *m) {
    if (m->sent < 0.0) return 0.0;
    double t = m->sent - HEX_RIM_SENT_WAIT;
    return hg_ease(t / HEX_RIM_SENT_RISE) * exp(-fmax(0.0, t - HEX_RIM_SENT_HOLD) / HEX_RIM_SENT_DECAY);
}
static inline void hex_rim_step_orbit(HexRimMotion *m, double voice, double dt) {
    if (m->docked) {
        m->docked = false;
        m->vel = 3.2;
    }
    double want = (1.35 + 4.40 * voice + 4.80 * hex_rim_onset(m)) * 1.25, tau = m->vel > want ? 0.24 : 0.10;
    m->vel += (want - m->vel) * dt / (tau + dt);
    m->angle = fmod(m->angle + m->vel * dt, HEX_RIM_TURN);
    m->dock = hex_rim_chase(m->dock, 0.0, dt, 0.14, 0.16);
}
static inline void hex_rim_step_dock(HexRimMotion *m, double dt) {
    if (!m->docked) { // out of the orbit onto a cushion, by way of another turn if 9 o'clock is too close to stop at
        m->docked = true;
        m->omega = 7.6;
        m->target = HEX_RIM_TURN - m->angle < 2.2 ? 2.0 * HEX_RIM_TURN : HEX_RIM_TURN;
    }
    double d = m->angle - m->target, e = exp(-m->omega * dt), k = m->vel + m->omega * d;
    m->angle = m->target + (d + k * dt) * e;
    m->vel = (m->vel - m->omega * k * dt) * e;
    m->dock = hex_rim_chase(m->dock, hg_ease(1.0 - fabs(m->target - m->angle) / 1.85), dt, 0.055, 0.12);
    if (fabs(m->target - m->angle) < 0.002 && fabs(m->vel) < 0.05) m->angle = m->target = m->vel = 0.0;
}
// Advances the light, and says how much of it is still going. Once HEX_RIM_STILL its state no longer changes.
static inline int hex_rim_step(HexRimMotion *m, HexRimAim aim, double dt) {
    dt = fmin(fmax(dt, 0.0), 0.05);
    if (m->sent >= 0.0) m->sent += dt;
    if (m->sent > HEX_RIM_SENT_WAIT + HEX_RIM_SENT_HOLD && hex_rim_sent_w(m) < 0.004) m->sent = -1.0;
    m->sanguine.to = aim.sanguine ? 1.0 : 0.0;
    m->amber.to = aim.amber ? 1.0 : 0.0;
    HgCurve cool = aim.amber ? HEX_RIM_PAUSE : HEX_RIM_COOL;
    bool moves = hg_step_two(&m->sanguine, HEX_RIM_WARM, cool, dt, 0.002);
    moves |= hg_step_two(&m->amber, HEX_RIM_PAUSE, HEX_RIM_PAUSE, dt, 0.002);
    moves |= m->sent >= 0.0;
    if (m->sanguine.x <= 0.0 && !aim.sanguine) { // clear glass and still amber have no moving light to place
        double sent = m->sent;
        HgTrack amber = m->amber;
        *m = hex_rim_at_rest(false);
        m->sent = sent;
        m->amber = amber;
        return moves ? HEX_RIM_MOVES : HEX_RIM_STILL;
    }
    double level = aim.still ? 0.0 : hg_unit(aim.level), floor = 0.0;
    double breathe = hg_unit(aim.breathe);
    bool swelling = breathe > 0.001;
    if (aim.still) floor = 0.22;
    else if (aim.orbit) floor = 0.80;
    else if (aim.sanguine) floor = 0.15 + (swelling ? 0.07 * breathe * sin(m->breath * HEX_RIM_TURN / HEX_RIM_BREATH) : 0.0);
    const double was[] = { m->voice, m->fast, m->slow, m->floor };
    if (swelling) m->breath = fmod(m->breath + dt, HEX_RIM_BREATH);
    m->voice = hex_rim_chase(m->voice, level, dt, 0.075, 0.260);
    m->fast = hex_rim_chase(m->fast, level, dt, 0.022, 0.105);
    m->slow = hex_rim_chase(m->slow, level, dt, 0.220, 0.460);
    m->floor = hex_rim_chase(m->floor, floor, dt, 0.12, 0.20);
    moves |= was[0] != m->voice || was[1] != m->fast || was[2] != m->slow;
    m->age = fmin(1.0, m->age + dt);
    if (aim.still) {
        m->docked = true;
        m->age = m->dock = 1.0;
        m->angle = m->target = m->vel = 0.0;
        return moves || was[3] != m->floor ? HEX_RIM_MOVES : HEX_RIM_STILL;
    }
    if (aim.orbit) hex_rim_step_orbit(m, fmax(m->voice, m->floor), dt);
    else hex_rim_step_dock(m, dt);
    if (moves || aim.orbit || m->vel != 0.0 || m->dock < 1.0 || m->age < HEX_RIM_FLASH) return HEX_RIM_MOVES;
    return swelling || was[3] != m->floor ? HEX_RIM_BREATHES : HEX_RIM_STILL;
}
// The light as it is now. Its surface adds the size, the corners and the screen.
static inline HexGlassRimState hex_rim_state(const HexRimMotion *m) {
    double sent = hex_rim_sent_w(m);
    HexGlassRimState s = {
        .strength = 1.0f,
        .zoom = 1.0f,
        .dock_t = 1.0f,
        .sent_w = (float)sent,
        .sent_voice = sent > 0.0 ? 0.42f : 0.0f,
        .amber_w = (float)hg_unit(m->amber.x),
    };
    if (m->sanguine.x <= 0.0) return s;
    double flash = hex_rim_flash(m), loose = 1.0 - m->dock;
    s.sanguine_w = (float)hg_unit(m->sanguine.x);
    s.strength = (float)(1.0 + 0.30 * loose);
    s.zoom = (float)(1.0 + 0.22 * loose);
    s.voice = (float)hg_unit(fmax(m->voice, m->floor) + 0.68 * flash);
    s.pulse = (float)hg_unit(hex_rim_onset(m) + flash);
    s.phase = loose > 0.0 ? (float)fmod(m->angle, HEX_RIM_TURN) : 0.0f;
    s.dock_t = (float)m->dock;
    return s;
}

#endif
