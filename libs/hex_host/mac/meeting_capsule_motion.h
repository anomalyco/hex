// Pure-C geometry, springs, voice-activity follower, rim aim, and frame-rate policy for the macOS
// Meeting bar v2 (Option A). Reuses the Annotate island's springs (annot_capsule_anim.h) and
// HexGlassRim's motion (hex_glass_rim_motion.h) so tests can step every state without a window.
#ifndef HEX_MEETING_CAPSULE_MOTION_H
#define HEX_MEETING_CAPSULE_MOTION_H

#include <CoreGraphics/CGGeometry.h>
#include "annot_capsule_anim.h"
#include "hex_glass_rim_motion.h"

// Capsule kinds sent by hex_mac_meeting_capsule_update.
enum {
    MC_KIND_HIDDEN = 0,
    MC_KIND_RECORDING = 1,
    MC_KIND_OFFER = 2,
    MC_KIND_CALL_ENDED = 3,
    MC_KIND_REMINDER = 4,
    MC_KIND_SAVED = 5,
    MC_KIND_AUTO_REC = 6, // unused in v2; treated as hidden
    MC_KIND_SAVING = 7,
};

// Action tags (1:1 parity with decode_meeting_capsule_tag in src/meeting/calendar.blood).
enum {
    kCapTagNone = 0,
    kCapTagRecord = 1,
    kCapTagStop = 2,
    kCapTagDismiss = 3,
    kCapTagAlways = 4,
    kCapTagNever = 5,
    kCapTagKeep = 6,
    kCapTagOpen = 7,
    kCapTagCopy = 8,
    kCapTagJoin = 9,
    kCapTagPause = 10,
    kCapTagMute = 11,
    kCapTagCopyPrompt = 13,
    kCapTagOfferMore = 14,
    kCapTagOfferCancel = 15,
    kCapTagCount = 16,
};

// Flags sent by hex_mac_meeting_capsule_update.
enum {
    kCapFlagPaused = 1u << 0,
    kCapFlagMuted = 1u << 1,
    kCapFlagCopiedMd = 1u << 2,
    kCapFlagCopiedPrompt = 1u << 3,
    kCapFlagShowSwitches = 1u << 4,
    kCapFlagMask = 31u,
    kCapFlagOfferOnWeb = 1u << 5,
    kCapFlagOfferCanAlways = 1u << 6,
    kCapFlagOfferMask = (1u << 5) | (1u << 6),
};

// Visual content groups that cross-fade inside the single piece of glass.
enum {
    MB_OFFER = 0,
    MB_RULES,
    MB_HEAD,
    MB_CARD,
    MB_SAVING,
    MB_SAVED,
    MB_ENDED,
    MB_REMIND,
    MB_GROUPS,
};

// Display-link pacing tiers for battery discipline during long meetings.
enum {
    MB_TIER_NONE = 0,   // paused: 0% GPU
    MB_TIER_STEADY = 1, // ~30 Hz: steady meter, breathing, or countdown ring
    MB_TIER_FAST = 2,   // 60-120 Hz: springs, morphs, throw glide, exit, or Saving orbit
};

// Shape and layout (points).
static const CGFloat MB_REST_H = 36.0;
static const CGFloat MB_REST_R = 18.0;
static const CGFloat MB_BAR_H = 44.0;
static const CGFloat MB_R = 22.0;
static const CGFloat MB_CARD_W = 272.0;
static const CGFloat MB_CARD_H = 193.0;
static const CGFloat MB_PAD = 15.0;
static const CGFloat MB_PAD_X = 44.0;
static const CGFloat MB_PAD_TOP = 34.0;
static const CGFloat MB_PAD_BOT = 52.0;
static const CGFloat MB_SCREEN_INSET = 12.0;

// Expanded card controls: chips sit at y = 44, strictly below the 36 pt compact hover area.
static const CGFloat MB_CHIP_Y = 44.0;
static const CGFloat MB_CHIP_H = 32.0;
static const CGFloat MB_CHIP_PAD = 8.0;
static const CGFloat MB_CHIP_GAP = 6.0;
static const CGFloat MB_HAIR_Y = 85.5;
static const CGFloat MB_ROW_Y0 = 91.0;
static const CGFloat MB_ROW_H = 32.0;
static const CGFloat MB_ROW_PAD = 6.0;
static const CGFloat MB_ROW_R = 14.0;

// Split meter (Option A): 11 bars, You above the midline, Call below it.
static const int MB_BARS = 11;
static const CGFloat MB_BAR_W = 2.0;
static const CGFloat MB_BAR_STEP = 4.0;
static const CGFloat MB_BAR_HALF = 9.5;
static const CGFloat MB_BAR_REST = 1.5;
static const double MB_CALL_RIM_WEIGHT = 0.86;
static const double MB_MUTE_DIM = 0.62;

// Colours.
static const uint32_t MB_YOU = 0xFFFFFF;
static const uint32_t MB_CALL = 0xA9C9FF;
static const uint32_t MB_AMBER = 0xFFB545;
static const uint32_t MB_TICK = 0x4FE07A;
static const uint32_t MB_TICK_DARK = 0x15803D;

// Rim vertical fade on the expanded card (keeps Sanguine/amber tucked with the header).
static const float MB_REACH_FROM = 18.0f;
static const float MB_REACH_TO = 92.0f;
static const CGFloat MB_DEEP_TINT = 0.22;

// Timings (seconds).
static const double MB_ACT_UP = 0.10;
static const double MB_ACT_DOWN = 2.2;
static const double MB_ACT_REST = 0.01;
static const double MB_GROUP_WAIT = 0.025;
static const double MB_AUTO_STOP_GRACE = 30.0;
static const double MB_READY_STAY = 15.0;

static inline CGFloat mb_even(CGFloat v) {
    return ceil(v * 0.5) * 2.0;
}

static inline CGFloat mb_meter_w(void) {
    return MB_BAR_STEP * (CGFloat)(MB_BARS - 1) + MB_BAR_W;
}

static inline int mb_mode_for_kind(uint64_t kind, bool expanded) {
    switch (kind) {
    case MC_KIND_RECORDING: return MB_HEAD;
    case MC_KIND_OFFER: return expanded ? MB_RULES : MB_OFFER;
    case MC_KIND_CALL_ENDED: return MB_ENDED;
    case MC_KIND_REMINDER: return MB_REMIND;
    case MC_KIND_SAVED: return MB_SAVED;
    case MC_KIND_SAVING: return MB_SAVING;
    default: return -1;
    }
}

static inline bool mb_kind_valid(uint64_t kind) {
    return mb_mode_for_kind(kind, false) >= 0;
}

static inline CGRect mb_card_chip_rect(int idx) {
    CGFloat gw = (MB_CARD_W - 2.0 * MB_CHIP_PAD - 2.0 * MB_CHIP_GAP) / 3.0;
    CGFloat x = MB_CHIP_PAD + (CGFloat)idx * (gw + MB_CHIP_GAP);
    return CGRectMake(x, MB_CHIP_Y, gw, MB_CHIP_H);
}

static inline CGRect mb_card_stop_only_rect(void) {
    return CGRectMake(MB_CHIP_PAD, MB_CHIP_Y, MB_CARD_W - 2.0 * MB_CHIP_PAD, MB_CHIP_H);
}

static inline CGRect mb_card_row_rect(int idx) {
    return CGRectMake(MB_ROW_PAD, MB_ROW_Y0 + (CGFloat)idx * MB_ROW_H, MB_CARD_W - 2.0 * MB_ROW_PAD, MB_ROW_H);
}

static inline double mb_unveil(double h, double y0, double y1) {
    return hg_ease((h - y0) / fmax(1.0, y1 - y0));
}

// Glass shell springs (pill-first droplet exit with 70 ms alpha hold, then 0.24 s fade).
typedef struct {
    HgTrack w, h, scale, rise, alpha, round;
    double hold;
    bool leaving, reduced, initialized;
} MbStage;

static inline void mb_stage_reset(MbStage *s) {
    *s = (MbStage){
        .w = hg_at(MB_BAR_H),
        .h = hg_at(MB_REST_H),
        .scale = hg_at(0.86),
        .rise = hg_at(-12.0),
        .alpha = hg_at(0.0),
        .round = hg_at(0.0),
    };
}

static inline void mb_stage_enter(MbStage *s, double w, double h, bool reduced) {
    s->reduced = reduced;
    s->leaving = false;
    s->initialized = true;
    s->hold = 0.0;
    s->round = hg_at(0.0);
    if (reduced) {
        s->w = hg_at(w);
        s->h = hg_at(h);
        s->scale = hg_at(1.0);
        s->rise = hg_at(0.0);
        s->alpha = hg_from(0.0, 1.0);
        return;
    }
    s->w = hg_from(fmax(fmin(h, MB_BAR_H), AC_SEED * w), w);
    s->h = hg_at(h);
    s->scale = hg_from(0.86, 1.0);
    s->rise = hg_from(-12.0, 0.0);
    s->alpha = hg_from(0.0, 1.0);
}

static inline void mb_stage_retarget(MbStage *s, double w, double h) {
    s->leaving = false;
    s->hold = 0.0;
    s->round.to = 0.0;
    s->scale.to = 1.0;
    s->rise.to = 0.0;
    s->alpha.to = 1.0;
    s->w.to = w;
    s->h.to = h;
}

static inline void mb_stage_leave(MbStage *s) {
    if (s->leaving) return;
    s->leaving = true;
    s->alpha.to = 0.0;
    if (s->reduced) return;
    s->w.to = fmax(MB_REST_H, fmin(s->w.to, AC_DROP_W));
    s->h.to = fmin(s->h.to, MB_BAR_H - 4.0);
    s->scale.to = 0.90;
    s->rise.to = -7.0;
    s->round.to = 1.0;
    s->hold = AC_DROP_HOLD;
}

static inline bool mb_stage_gone(const MbStage *s) {
    return s->leaving && s->alpha.x == 0.0 && s->alpha.v == 0.0;
}

static inline CGFloat mb_stage_radius(const MbStage *s) {
    CGFloat tight = (CGFloat)(fmin(s->w.x, s->h.x) * 0.5);
    CGFloat r = fmin(MB_R, tight);
    return r + (fmin(tight, (CGFloat)AC_DROP_R) - r) * (CGFloat)hg_unit(s->round.x);
}

static inline bool mb_stage_step(MbStage *s, double dt, bool reduced) {
    dt = fmin(fmax(dt, 0.0), 0.05);
    s->reduced = reduced;
    if (reduced) {
        bool mv = s->w.x != s->w.to || s->h.x != s->h.to || s->scale.x != 1.0 || s->rise.x != 0.0;
        s->w = hg_at(s->w.to);
        s->h = hg_at(s->h.to);
        s->scale = hg_at(1.0);
        s->rise = hg_at(0.0);
        s->round = hg_at(0.0);
        s->hold = 0.0;
        return hg_step(&s->alpha, AC_C_REDUCED, dt, 0.004) || mv;
    }
    bool mv = false;
    bool grow = s->w.to * s->h.to >= s->w.x * s->h.x;
    HgCurve wc = s->leaving ? AC_C_DROP_W : (grow ? AC_C_SHELL : AC_C_FOLD);
    mv |= hg_step(&s->w, wc, dt, 0.04);
    mv |= hg_step_two(&s->h, AC_C_SHELL, s->leaving ? AC_C_DROP_H : AC_C_FOLD, dt, 0.04);
    if (s->h.x < MB_REST_H) {
        s->h.x = MB_REST_H;
        s->h.v = fmax(0.0, s->h.v);
    }
    mv |= hg_step(&s->round, AC_C_DROP_ROUND, dt, 0.004);
    mv |= hg_step(&s->scale, s->leaving ? AC_C_EXIT : AC_C_ENTER, dt, 0.0004);
    mv |= hg_step(&s->rise, s->leaving ? AC_C_EXIT : AC_C_ENTER, dt, 0.02);
    if (s->leaving && s->hold > 0.0) {
        s->hold -= dt;
        return true;
    }
    mv |= hg_step(&s->alpha, s->leaving ? AC_C_EXIT : AC_C_APPEAR, dt, 0.004);
    return mv;
}

// Follows whether anyone is speaking (0.10 s up, 2.2 s down). Lands on 0 after ~10 s of silence
// so the rim's breathing swell stops and the display link can pause.
static inline double mb_act_step(double act, double level, double dt) {
    dt = fmin(fmax(dt, 0.0), 0.1);
    double to = level > 0.005 ? 1.0 : 0.0;
    double tau = to > act ? MB_ACT_UP : MB_ACT_DOWN;
    double next = act + (to - act) * (1.0 - exp(-dt / tau));
    if (to == 0.0 && next < MB_ACT_REST) return 0.0;
    if (to == 1.0 && next > 0.999) return 1.0;
    return next;
}

// Rim target per state. Leaving never lights a red ember, so exiting never looks like recording.
static inline HexRimAim mb_rim_aim(int mode, bool paused, bool leaving, bool reduced,
                                   double you_lvl, double call_lvl, double act) {
    if (leaving || mode < 0) {
        return (HexRimAim){ .still = reduced };
    }
    if (mode == MB_HEAD && paused) {
        return (HexRimAim){ .amber = true, .still = reduced };
    }
    if (mode == MB_HEAD || mode == MB_ENDED) {
        double lvl = hg_unit(fmax(you_lvl, MB_CALL_RIM_WEIGHT * call_lvl));
        return (HexRimAim){
            .level = lvl,
            .sanguine = true,
            .breathe = reduced ? 0.0f : (float)hg_unit(act),
            .still = reduced,
        };
    }
    if (mode == MB_SAVING) {
        return (HexRimAim){
            .sanguine = true,
            .orbit = true,
            .still = reduced,
        };
    }
    return (HexRimAim){ .still = reduced };
}

// True while the rim itself needs high-rate frames (launch, orbit, docking, or colour cross-fade).
static inline bool mb_rim_is_fast(const HexRimMotion *m) {
    if (m->sent >= 0.0) return true;
    if (m->sanguine.x != m->sanguine.to || m->sanguine.v != 0.0) return true;
    if (m->amber.x != m->amber.to || m->amber.v != 0.0) return true;
    if (m->sanguine.x > 0.0 && (m->dock < 1.0 || m->vel != 0.0 || m->age < HEX_RIM_FLASH)) return true;
    return false;
}

static inline int mb_frame_tier(bool spring_moving, bool gliding, bool exiting, bool hover_wait,
                                int mode, bool reduced, bool meter_active, double act,
                                int rim_status, const HexRimMotion *rim,
                                bool has_countdown, bool stay_running) {
    if (mode < 0 && !exiting) return MB_TIER_NONE;
    if (spring_moving || gliding || exiting || hover_wait) return MB_TIER_FAST;
    if (mode == MB_SAVING && !reduced) return MB_TIER_FAST;
    if (rim && mb_rim_is_fast(rim)) return MB_TIER_FAST;
    if (meter_active || act > 0.0 || rim_status != HEX_RIM_STILL) return MB_TIER_STEADY;
    if (mode == MB_ENDED && has_countdown) return MB_TIER_STEADY;
    if (mode == MB_SAVED && stay_running) return MB_TIER_STEADY;
    return MB_TIER_NONE;
}

// Split-meter bar heights and alphas for one column (0 <= i < MB_BARS).
typedef struct {
    CGFloat you_h, call_h;
    double you_a, call_a;
} MbBarSample;

static inline MbBarSample mb_sample_bar(const HgMeter *you, const HgMeter *call, int i,
                                        double now, bool still, double mute_t, double alpha) {
    double mz = hg_unit(mute_t);
    double y = hg_meter_bar(you, i, MB_BARS, now, still) * (1.0 - mz);
    double c = hg_meter_bar(call, i, MB_BARS, now + 0.7, still);
    return (MbBarSample){
        .you_h = MB_BAR_REST + (MB_BAR_HALF - MB_BAR_REST) * (CGFloat)y,
        .call_h = MB_BAR_REST + (MB_BAR_HALF - MB_BAR_REST) * (CGFloat)c,
        .you_a = alpha * (0.34 + 0.56 * hg_unit(y * 2.4 - 0.2)) * (1.0 - MB_MUTE_DIM * mz),
        .call_a = alpha * (0.40 + 0.58 * hg_unit(c * 2.4 - 0.2)),
    };
}

#endif
