#ifndef HEX_MEETING_MAC_FMT_H
#define HEX_MEETING_MAC_FMT_H

#include "hex_host.h"
#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

// Formats one `pid\tbundle_id\tname[\ttag]\n` TSV row into `out[pos..cap)`, replacing control/tab/newline
// bytes with spaces and never writing a partial row or splitting a UTF-8 codepoint.
// Returns the updated byte offset (`pos` unchanged if the row does not fit).
static inline uint64_t hex_format_mic_app_row_tag(
    uint8_t *out,
    uint64_t pos,
    uint64_t cap,
    int32_t pid,
    const char *bundle,
    uint64_t bundle_len,
    const char *name,
    uint64_t name_len,
    const char *tag
) {
    if (!out || cap <= pos || pid <= 0 || !bundle || bundle_len == 0) return pos;
    char pid_buf[32];
    int pid_n = snprintf(pid_buf, sizeof(pid_buf), "%d\t", (int)pid);
    if (pid_n <= 0) return pos;

    uint64_t b_len = hex_utf8_safe_prefix(bundle, bundle_len, 192u);
    if (b_len == 0) return pos;
    const char *nm = (name && name_len > 0) ? name : bundle;
    uint64_t n_len = hex_utf8_safe_prefix(nm, (name && name_len > 0) ? name_len : bundle_len, 192u);
    if (n_len == 0) {
        nm = bundle;
        n_len = b_len;
    }
    uint64_t t_len = (tag && tag[0]) ? (uint64_t)strlen(tag) : 0u;
    uint64_t needed = (uint64_t)pid_n + b_len + 1u + n_len + (t_len > 0 ? 1u + t_len : 0u) + 1u;
    if (needed > cap - pos) return pos;

    memcpy(out + pos, pid_buf, (size_t)pid_n);
    pos += (uint64_t)pid_n;
    for (uint64_t i = 0; i < b_len; i++) {
        uint8_t c = (uint8_t)bundle[i];
        out[pos++] = (c < 0x20u || c == '\t') ? (uint8_t)' ' : c;
    }
    out[pos++] = (uint8_t)'\t';
    for (uint64_t i = 0; i < n_len; i++) {
        uint8_t c = (uint8_t)nm[i];
        out[pos++] = (c < 0x20u || c == '\t') ? (uint8_t)' ' : c;
    }
    if (t_len > 0) {
        out[pos++] = (uint8_t)'\t';
        memcpy(out + pos, tag, (size_t)t_len);
        pos += t_len;
    }
    out[pos++] = (uint8_t)'\n';
    return pos;
}

static inline uint64_t hex_format_mic_app_row(
    uint8_t *out, uint64_t pos, uint64_t cap, int32_t pid,
    const char *bundle, uint64_t bundle_len, const char *name, uint64_t name_len
) {
    return hex_format_mic_app_row_tag(out, pos, cap, pid, bundle, bundle_len, name, name_len, NULL);
}

// Downmixes interleaved or planar float32 CoreAudio tap buffers into mono finite samples.
// Real-time safe: zero allocations, locks, or Objective-C calls.
static inline uint32_t hex_downmix_tap_float_mono(
    const float *buf0,
    uint32_t buf0_channels,
    uint32_t buf0_bytes,
    const float *buf1,
    uint32_t buf1_channels,
    uint32_t buf1_bytes,
    float *mono_out,
    uint32_t max_frames
) {
    if (!buf0 || !mono_out || buf0_channels == 0 || max_frames == 0) return 0;
    if (buf1 && buf0_channels == 1u && buf1_channels == 1u) {
        uint32_t f0 = buf0_bytes / (uint32_t)sizeof(float);
        uint32_t f1 = buf1_bytes / (uint32_t)sizeof(float);
        uint32_t n = f0 < f1 ? f0 : f1;
        if (n > max_frames) n = max_frames;
        for (uint32_t i = 0; i < n; i++) {
            float l = isfinite(buf0[i]) ? buf0[i] : 0.0f;
            float r = isfinite(buf1[i]) ? buf1[i] : 0.0f;
            mono_out[i] = 0.5f * (l + r);
        }
        return n;
    }
    uint32_t frame_bytes = buf0_channels * (uint32_t)sizeof(float);
    uint32_t n = buf0_bytes / frame_bytes;
    if (n > max_frames) n = max_frames;
    if (buf0_channels == 1u) {
        for (uint32_t i = 0; i < n; i++) {
            float v = buf0[i];
            mono_out[i] = isfinite(v) ? v : 0.0f;
        }
    } else if (buf0_channels == 2u) {
        for (uint32_t i = 0; i < n; i++) {
            float l = buf0[i * 2u];
            float r = buf0[i * 2u + 1u];
            l = isfinite(l) ? l : 0.0f;
            r = isfinite(r) ? r : 0.0f;
            mono_out[i] = 0.5f * (l + r);
        }
    } else {
        float inv = 1.0f / (float)buf0_channels;
        for (uint32_t i = 0; i < n; i++) {
            float acc = 0.0f;
            uint32_t base = i * buf0_channels;
            for (uint32_t c = 0; c < buf0_channels; c++) {
                float v = buf0[base + c];
                if (isfinite(v)) acc += v;
            }
            mono_out[i] = acc * inv;
        }
    }
    return n;
}

#endif