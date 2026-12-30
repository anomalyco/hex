// Shared pure types, pause-safe timeline math, camera-span normalization/coalescing,
// and SCK window-exclusion predicate for editable recording layers (#4247, #4260).
// Header-only with zero globals or ObjC @implementation so any TU or test can include it.
#ifndef HEX_REC_LAYER_TYPES_H
#define HEX_REC_LAYER_TYPES_H

#import <CoreGraphics/CoreGraphics.h>
#import <CoreMedia/CoreMedia.h>
#import <Foundation/Foundation.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <sys/types.h>

#define HEX_REC_MAX_CAM_SPANS 512u
#define HEX_REC_CAM_SPAN_THROTTLE_MS 80u
#define HEX_REC_CAM_LAYOUT_EPS 0.002

enum {
    HEX_FX_TOOL_INK   = 0u,
    HEX_FX_TOOL_LASER = 1u,
};

// ---- Pause-safe movie-relative timeline (CMClockGetHostTimeClock domain) ----
// `anchor_sec` lives in the retimed host-time domain (raw host seconds minus any
// completed pause intervals prior to the first video frame), matching
// `AVAssetWriter startSessionAtSourceTime:startPTS` in screen_rec_stream.h.
typedef struct {
    double anchor_sec;
    double paused_accum_sec;
    double pause_start_sec; // >= 0 while paused, else -1.0
    bool has_anchor;
    bool anchored_to_frame;
} HexFxTimeline;

static inline double hex_fx_tl_host_sec(void) {
    return CMTimeGetSeconds(CMClockGetTime(CMClockGetHostTimeClock()));
}

static inline void hex_fx_tl_reset(HexFxTimeline *tl, double start_host_sec) {
    if (!tl) return;
    double s = (isfinite(start_host_sec) && start_host_sec >= 0.0) ? start_host_sec : 0.0;
    tl->anchor_sec = s;
    tl->paused_accum_sec = 0.0;
    tl->pause_start_sec = -1.0;
    tl->has_anchor = true;
    tl->anchored_to_frame = false;
}

static inline void hex_fx_tl_clear(HexFxTimeline *tl) {
    if (!tl) return;
    tl->anchor_sec = 0.0;
    tl->paused_accum_sec = 0.0;
    tl->pause_start_sec = -1.0;
    tl->has_anchor = false;
    tl->anchored_to_frame = false;
}

static inline void hex_fx_tl_anchor_frame(HexFxTimeline *tl, double frame_retimed_sec) {
    if (!tl || !isfinite(frame_retimed_sec) || frame_retimed_sec < 0.0) return;
    tl->anchor_sec = frame_retimed_sec;
    tl->has_anchor = true;
    tl->anchored_to_frame = true;
}

static inline void hex_fx_tl_set_paused(HexFxTimeline *tl, bool paused, double host_sec) {
    if (!tl || !tl->has_anchor || !isfinite(host_sec)) return;
    if (paused) {
        if (tl->pause_start_sec < 0.0) {
            tl->pause_start_sec = (host_sec >= 0.0) ? host_sec : 0.0;
        }
    } else {
        if (tl->pause_start_sec >= 0.0) {
            if (host_sec > tl->pause_start_sec) {
                tl->paused_accum_sec += (host_sec - tl->pause_start_sec);
            }
            tl->pause_start_sec = -1.0;
        }
    }
}

static inline bool hex_fx_tl_is_paused(const HexFxTimeline *tl) {
    return tl && tl->pause_start_sec >= 0.0;
}

// Maps a raw host-clock timestamp to movie-relative milliseconds.
// Returns false (caller must drop the event) when unanchored or arriving while paused.
static inline bool hex_fx_tl_map_ms(const HexFxTimeline *tl, double host_sec, uint64_t *out_ms) {
    if (!tl || !tl->has_anchor || !isfinite(host_sec)) return false;
    if (tl->pause_start_sec >= 0.0 && host_sec >= tl->pause_start_sec) return false;
    double rel = (host_sec - tl->paused_accum_sec) - tl->anchor_sec;
    if (!isfinite(rel)) return false;
    if (rel < 0.0) rel = 0.0;
    if (out_ms) *out_ms = (uint64_t)llround(rel * 1000.0);
    return true;
}

// Returns the movie-relative timestamp in ms, clamping to `pause_start_sec` while paused.
// Used for closing an already-open stroke or camera span on pause/stop.
static inline uint64_t hex_fx_tl_current_ms(const HexFxTimeline *tl, double host_sec) {
    if (!tl || !tl->has_anchor || !isfinite(host_sec)) return 0u;
    double t = host_sec;
    if (tl->pause_start_sec >= 0.0 && t > tl->pause_start_sec) t = tl->pause_start_sec;
    double rel = (t - tl->paused_accum_sec) - tl->anchor_sec;
    if (!isfinite(rel) || rel <= 0.0) return 0u;
    return (uint64_t)llround(rel * 1000.0);
}

// ---- SCK self-window exclusion predicate ----
// `HexCameraPiP` and `HexAnnotCanvas` are always excluded from ScreenCaptureKit during
// screen recording (even when `show_overlays_in_recordings` is YES) because they are
// captured as separate, non-destructive editable layers.
static inline BOOL hex_screen_rec_is_editable_layer_window(NSString *title) {
    if (!title || title.length == 0) return NO;
    return [title isEqualToString:@"HexCameraPiP"] || [title isEqualToString:@"HexAnnotCanvas"];
}

static inline BOOL hex_screen_rec_should_exclude_window(pid_t ownerPid, pid_t selfPid,
                                                        BOOL isCapturableSelf, NSString *title,
                                                        BOOL showOverlaysInRecordings) {
    if (ownerPid != selfPid) return NO;
    if (hex_screen_rec_is_editable_layer_window(title)) return YES;
    // Recording-area HUD frame is private chrome (like Rust Hex's HUD); always excluded.
    if ([title isEqualToString:@"HexRecAreaFrame"]) return YES;
    if (showOverlaysInRecordings) return NO;
    return !isCapturableSelf;
}

// ---- Camera PiP span model & pure normalization/coalescing ----
// `x, y, w, h` are normalized [0..1] relative to the captured recording rect,
// TOP-LEFT origin (y down), matching Quartz and `.hex-layers.json` click/stroke coords.
typedef struct {
    uint64_t start_ms;
    uint64_t end_ms;
    uint64_t cam_start_ms;
    uint8_t shape; // 0=circle, 1=square, 2=portrait
    double x, y, w, h;
} HexCamSpan;

static inline bool hex_cam_rect_finite_pos(CGRect r) {
    return isfinite(r.origin.x) && isfinite(r.origin.y) &&
           isfinite(r.size.width) && isfinite(r.size.height) &&
           r.size.width > 0.0 && r.size.height > 0.0;
}

// Converts a Cocoa (bottom-left) PiP panel frame into a normalized top-left rect inside
// `capQuartz` (Quartz global top-left). Returns false if invalid or completely outside.
static inline bool hex_cam_norm_rect(CGRect pipCocoa, CGFloat mainH, CGRect capQuartz, CGRect *outNorm) {
    if (!hex_cam_rect_finite_pos(pipCocoa) || !hex_cam_rect_finite_pos(capQuartz) ||
        !isfinite(mainH) || mainH <= 0.0) {
        return false;
    }
    CGRect pipQ = CGRectMake(pipCocoa.origin.x,
                             mainH - (pipCocoa.origin.y + pipCocoa.size.height),
                             pipCocoa.size.width,
                             pipCocoa.size.height);
    if (!CGRectIntersectsRect(pipQ, capQuartz)) return false;
    double nw = (double)pipQ.size.width / (double)capQuartz.size.width;
    double nh = (double)pipQ.size.height / (double)capQuartz.size.height;
    double nx = ((double)pipQ.origin.x - (double)capQuartz.origin.x) / (double)capQuartz.size.width;
    double ny = ((double)pipQ.origin.y - (double)capQuartz.origin.y) / (double)capQuartz.size.height;
    if (nw > 1.0 || nh > 1.0) {
        double s = fmin(1.0 / nw, 1.0 / nh);
        nw *= s;
        nh *= s;
    }
    nw = fmin(1.0, fmax(0.02, nw));
    nh = fmin(1.0, fmax(0.02, nh));
    nx = fmin(1.0 - nw, fmax(0.0, nx));
    ny = fmin(1.0 - nh, fmax(0.0, ny));
    if (outNorm) *outNorm = CGRectMake((CGFloat)nx, (CGFloat)ny, (CGFloat)nw, (CGFloat)nh);
    return true;
}

static inline bool hex_cam_span_same_layout(const HexCamSpan *a, uint8_t shape, CGRect norm) {
    if (!a) return false;
    return a->shape == (shape % 3u) &&
           fabs(a->x - (double)norm.origin.x) < HEX_REC_CAM_LAYOUT_EPS &&
           fabs(a->y - (double)norm.origin.y) < HEX_REC_CAM_LAYOUT_EPS &&
           fabs(a->w - (double)norm.size.width) < HEX_REC_CAM_LAYOUT_EPS &&
           fabs(a->h - (double)norm.size.height) < HEX_REC_CAM_LAYOUT_EPS;
}

static inline bool hex_cam_span_should_split(const HexCamSpan *cur, uint64_t now_ms,
                                             uint8_t shape, CGRect norm, uint64_t throttle_ms) {
    if (!cur || now_ms <= cur->start_ms) return false;
    uint8_t sh = (uint8_t)(shape % 3u);
    if (cur->shape != sh) return true;
    if (hex_cam_span_same_layout(cur, sh, norm)) return false;
    return (now_ms - cur->start_ms) >= throttle_ms;
}

static inline void hex_cam_span_list_push(HexCamSpan *spans, uint32_t *count, uint32_t cap, HexCamSpan span) {
    if (!spans || !count || cap == 0u) return;
    if (span.end_ms <= span.start_ms) return;
    if (!isfinite(span.x) || !isfinite(span.y) || !isfinite(span.w) || !isfinite(span.h)) return;
    if (span.w <= 0.0 || span.h <= 0.0) return;
    span.shape = (uint8_t)(span.shape % 3u);
    span.w = fmin(1.0, fmax(0.02, span.w));
    span.h = fmin(1.0, fmax(0.02, span.h));
    span.x = fmin(1.0 - span.w, fmax(0.0, span.x));
    span.y = fmin(1.0 - span.h, fmax(0.0, span.y));

    if (*count > 0u) {
        HexCamSpan *prev = &spans[*count - 1u];
        uint64_t prev_dur = prev->end_ms - prev->start_ms;
        bool contiguous = (prev->end_ms == span.start_ms) &&
                          (prev->cam_start_ms + prev_dur == span.cam_start_ms);
        CGRect nr = CGRectMake((CGFloat)span.x, (CGFloat)span.y, (CGFloat)span.w, (CGFloat)span.h);
        if (contiguous && hex_cam_span_same_layout(prev, span.shape, nr)) {
            prev->end_ms = span.end_ms;
            return;
        }
        if (*count >= cap) {
            if (contiguous && span.end_ms > prev->end_ms) prev->end_ms = span.end_ms;
            return;
        }
    }
    spans[(*count)++] = span;
}

// ---- Cross-TU dlsym(RTLD_DEFAULT, ...) function signatures (no `hex_mac_` prefix) ----
typedef void (*HexSrfxStrokeBeginFn)(uint64_t stroke_id, double qx, double qy, uint32_t rgb, double width, uint32_t tool);
typedef void (*HexSrfxStrokePointFn)(uint64_t stroke_id, double qx, double qy);
typedef void (*HexSrfxStrokeEndFn)(uint64_t stroke_id, uint64_t hold_ms, uint64_t fade_ms);
typedef void (*HexSrfxStrokesClearFn)(uint64_t fade_ms);

typedef void (*HexCtwRecBeginFn)(const char *video_path, CGRect capture_rect, double start_host_sec);
typedef void (*HexCtwRecAnchorFn)(double frame_retimed_sec);
typedef void (*HexCtwRecSetPausedFn)(int paused, double host_sec);
typedef int  (*HexCtwRecFinishFn)(const char *final_video_path, int save, double stop_host_sec,
                                  HexCamSpan *out_spans, uint32_t max_spans, uint32_t *out_count,
                                  int *out_mirrored);

#endif // HEX_REC_LAYER_TYPES_H
