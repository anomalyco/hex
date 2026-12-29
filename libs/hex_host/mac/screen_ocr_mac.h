// Internal macOS screen-capture DPI helper and async Vision OCR declarations (Hex #4781).
// Intentionally avoids the `hex_mac_` prefix so `abi_parity_tests.blood` treats these as
// internal C/ObjC helpers rather than cross-OS `host.blood` bindings.
#ifndef HEX_SCREEN_OCR_MAC_H
#define HEX_SCREEN_OCR_MAC_H

#include <math.h>
#include <stdint.h>

#define HEX_OCR_STATUS_NO_TEXT        0u
#define HEX_OCR_STATUS_OK             1u
#define HEX_OCR_STATUS_DENIED         2u
#define HEX_OCR_STATUS_CAPTURE_FAILED 3u
#define HEX_OCR_STATUS_VISION_FAILED  4u
#define HEX_OCR_STATUS_TRUNCATED      5u
#define HEX_OCR_STATUS_PENDING        7u
#define HEX_OCR_STATUS_TIMED_OUT      8u
#define HEX_OCR_STATUS_CANCELLED      9u

#define HEX_OCR_WARM_TIMEOUT_NS   (10ull * 1000000000ull)
#define HEX_OCR_COLD_TIMEOUT_NS   (45ull * 1000000000ull)
#define HEX_OCR_COLD_WINDOW_NS    (60ull * 1000000000ull)
#define HEX_OCR_PREWARM_CUTOFF_NS (5ull * 1000000000ull)
#define HEX_OCR_MAX_WORKERS       2u

// Computes encoded image DPI from display/capture backing scale, clamped to [1.0, 8.0].
static inline double hex_screen_dpi_for_scale(double scale, uint64_t scale_1x) {
    if (scale_1x != 0u) return 72.0;
    if (!isfinite(scale) || scale < 1.0) scale = 1.0;
    if (scale > 8.0) scale = 8.0;
    return 72.0 * scale;
}

#ifdef __OBJC__
#import <CoreGraphics/CoreGraphics.h>
#ifdef __cplusplus
extern "C" {
#endif
// Captures a display (mode 0) or global-CG-point area (mode 2) at native scale for OCR.
// Returns an owned CGImageRef (+1) or NULL.
CGImageRef hex_screen_capture_image_for_ocr(uint64_t mode, uint64_t display_or_wid,
                                            double x, double y, double w, double h) CF_RETURNS_RETAINED;
#ifdef __cplusplus
}
#endif
#endif

#endif
