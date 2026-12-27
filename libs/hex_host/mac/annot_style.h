// Shared annotation stroke style constants for live overlay (annot_overlay_mac.m)
// and exported media compositing (annot_media_mac.m) so both match at matched scale.
#ifndef HEX_ANNOT_STYLE_H
#define HEX_ANNOT_STYLE_H

#define HEX_ANNOT_HIGHLIGHT_ALPHA       0.34
#define HEX_ANNOT_ARROW_HEAD_LEN_FACTOR 5.0
#define HEX_ANNOT_ARROW_HEAD_MIN_LEN    11.0
#define HEX_ANNOT_ARROW_HEAD_ANGLE_RAD  0.48

// Live overlay geometry matching Rust Hex (capture_capsule/ink.rs).
#define HEX_ANNOT_INK_WIDTH             4.5
#define HEX_ANNOT_LASER_TAIL_MS         420u
#define HEX_ANNOT_POINTER_DOT_D         4.0
#define HEX_ANNOT_GLOW_WIDTH            20.0
#define HEX_ANNOT_GLOW_BLUR             14.0

static inline double hex_annot_arrow_head_len(double line_width, double scale) {
    double s = (scale > 0.0) ? scale : 1.0;
    double by_width = line_width * HEX_ANNOT_ARROW_HEAD_LEN_FACTOR;
    double min_len = HEX_ANNOT_ARROW_HEAD_MIN_LEN * s;
    return (by_width > min_len) ? by_width : min_len;
}

#endif