#pragma once
#include <math.h>

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

// Cytomic / Andrew Simper TPT State-Variable Filter (unconditionally modulation-stable under fast
// 20 kHz -> 340 Hz sweeps, unlike Direct Form II Transposed biquads which can ring/pop when swept).
typedef struct SvfCh {
    float a1, a2, a3;
    float ic1eq, ic2eq;
} SvfCh;

static inline void svf_set_lp(SvfCh *s, double sr, float fc, float q) {
    double safe_sr = sr >= 8000.0 ? sr : 48000.0;
    double max_fc = safe_sr * 0.44;
    double f = (double)fc;
    if (f < 80.0) f = 80.0;
    if (f > max_fc) f = max_fc;
    double safe_q = (double)q < 0.5 ? 0.5 : (double)q;
    double g = tan(M_PI * f / safe_sr);
    double k = 1.0 / safe_q;
    double a1 = 1.0 / (1.0 + g * (g + k));
    double a2 = g * a1;
    double a3 = g * a2;
    s->a1 = (float)a1;
    s->a2 = (float)a2;
    s->a3 = (float)a3;
}

static inline float svf_tick_lp(SvfCh *s, float v0) {
    if (!isfinite(v0)) v0 = 0.0f;
    float v3 = v0 - s->ic2eq;
    float v1 = s->a1 * s->ic1eq + s->a2 * v3;
    float v2 = s->ic2eq + s->a2 * s->ic1eq + s->a3 * v3;
    s->ic1eq = 2.0f * v1 - s->ic1eq;
    s->ic2eq = 2.0f * v2 - s->ic2eq;
    if (fabsf(s->ic1eq) < 1e-20f) s->ic1eq = 0.0f;
    if (fabsf(s->ic2eq) < 1e-20f) s->ic2eq = 0.0f;
    if (!isfinite(v2)) {
        s->ic1eq = 0.0f;
        s->ic2eq = 0.0f;
        return 0.0f;
    }
    return v2;
}
