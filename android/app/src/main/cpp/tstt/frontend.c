/* Log-mel front-end matching NeMo AudioToMelSpectrogramPreprocessor as configured for this model:
 * pre-emphasis 0.97 -> STFT (n_fft 512, hop 160, 400-sample Hann periodic=False zero-padded to 512, center=True with
 * reflect padding) -> power spectrum -> 80-bin Slaney mel (matrix from the checkpoint) -> log(x + 2^-24)
 * -> per-feature mean/std normalization over the utterance (std uses N-1, +1e-5). No dither at inference. */
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include "internal.h"

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif
#define NFFT 512
#define HOP 160
#define WIN 400
#define NBIN (NFFT / 2 + 1)
#define NMEL 80

#define NC (NFFT / 2) /* complex FFT size used for the real 512-point transform */

/* in-place iterative radix-2 complex FFT of size NC = 256 */
static float tw_c[NC / 2], tw_s[NC / 2], rt_c[NC + 1], rt_s[NC + 1];
static int fft_state = 0;
static void fft_fill_tables(void) {
#ifdef TSTT_FLOAT_ONLY
    for (int i = 0; i < NC / 2; i++) tw_c[i] = cosf(2.0f * (float)M_PI * i / NC), tw_s[i] = -sinf(2.0f * (float)M_PI * i / NC);
    for (int k = 0; k <= NC; k++) rt_c[k] = cosf(2.0f * (float)M_PI * k / NFFT), rt_s[k] = -sinf(2.0f * (float)M_PI * k / NFFT);
#else
    for (int i = 0; i < NC / 2; i++) tw_c[i] = (float)cos(2.0 * M_PI * i / NC), tw_s[i] = (float)-sin(2.0 * M_PI * i / NC);
    for (int k = 0; k <= NC; k++) rt_c[k] = (float)cos(2.0 * M_PI * k / NFFT), rt_s[k] = (float)-sin(2.0 * M_PI * k / NFFT);
#endif
}
static void fft_init(void) {
#if defined(__GNUC__) || defined(__clang__)
    if (__atomic_load_n(&fft_state, __ATOMIC_ACQUIRE) == 2) return;
    int expected = 0;
    if (__atomic_compare_exchange_n(&fft_state, &expected, 1, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        fft_fill_tables();
        __atomic_store_n(&fft_state, 2, __ATOMIC_RELEASE);
    } else {
        while (__atomic_load_n(&fft_state, __ATOMIC_ACQUIRE) != 2) {}
    }
#else
    if (fft_state) return;
    fft_fill_tables();
    fft_state = 1;
#endif
}
/* Called from model load, so the tables exist before any (possibly concurrent) transcription. */
void tstt_frontend_init(void) { fft_init(); }
static void fft256(float *re, float *im) {
    for (int i = 1, j = 0; i < NC; i++) { /* bit reversal */
        int bit = NC >> 1;
        for (; j & bit; bit >>= 1) j ^= bit;
        j ^= bit;
        if (i < j) {
            float t = re[i]; re[i] = re[j]; re[j] = t;
            t = im[i]; im[i] = im[j]; im[j] = t;
        }
    }
    for (int len = 2; len <= NC; len <<= 1) {
        int half = len >> 1, step = NC / len;
        for (int i = 0; i < NC; i += len)
            for (int k = 0; k < half; k++) {
                float wr = tw_c[k * step], wi = tw_s[k * step];
                float xr = re[i + k + half] * wr - im[i + k + half] * wi;
                float xi = re[i + k + half] * wi + im[i + k + half] * wr;
                re[i + k + half] = re[i + k] - xr; im[i + k + half] = im[i + k] - xi;
                re[i + k] += xr; im[i + k] += xi;
            }
    }
}
/* power spectrum |X[k]|^2, k = 0..256, of a real 512-sample frame (packed as 256 complex values) */
static void power512(const float *x, float *pw, float *re, float *im) {
    for (int n = 0; n < NC; n++) re[n] = x[2 * n], im[n] = x[2 * n + 1];
    fft256(re, im);
    for (int k = 0; k <= NC; k++) {
        int a = k % NC, b = (NC - k) % NC;
        float er = 0.5f * (re[a] + re[b]), ei = 0.5f * (im[a] - im[b]);  /* even part */
        float or_ = 0.5f * (im[a] + im[b]), oi = -0.5f * (re[a] - re[b]); /* odd part */
        float xr = er + rt_c[k] * or_ - rt_s[k] * oi, xi = ei + rt_c[k] * oi + rt_s[k] * or_;
        pw[k] = xr * xr + xi * xi;
    }
}

int tstt_mel_frames(int L) { return L < 2 ? 0 : L / HOP + 1; }

/* pre-emphasized sample j of the reflect-padded signal (torch.stft center=True), computed on the fly so no padded
 * copy of the audio is ever allocated: p[0] = x[0], p[j] = x[j] - 0.97 x[j-1]; p[-i] = p[i], p[L-1+i] = p[L-1-i]
 * (clamped to the signal for very short inputs, as before). */
static inline float pre(const float *x, int L, int j) {
    if (j < 0) j = -j < L ? -j : L - 1;
    else if (j > L - 1) { const int i = j - (L - 1); j = L - 1 - i >= 0 ? L - 1 - i : 0; }
    return j == 0 ? x[0] : x[j] - 0.97f * x[j - 1];
}

/* Log-mel of frames [t0, t1) into mel [T][80] (rows t0..t1-1), before normalization. Frames are independent, so
 * the caller may compute ranges in parallel. scr: TSTT_MEL_SCRATCH_FLOATS floats (keeps C stack < 512 B for MCUs). */
void tstt_mel_range_s(const float *window, const float *fb, const float *audio, int L, int t0, int t1, float *mel, float *scr) {
    const int pad = NFFT / 2;
    float *fr = scr, *pw = fr + NFFT, *re = pw + NBIN, *im = re + NC;
    uint16_t lo[NMEL], hi[NMEL]; /* non-zero range of each mel filter (320 bytes on stack) */
    for (int m = 0; m < NMEL; m++) {
        lo[m] = NBIN, hi[m] = 0;
        for (int k = 0; k < NBIN; k++)
            if (fb[m * NBIN + k] != 0.f) { lo[m] = (uint16_t)(k < lo[m] ? k : lo[m]); hi[m] = (uint16_t)(k + 1); }
    }
    const int woff = (NFFT - WIN) / 2;
    for (int t = t0; t < t1; t++) {
        const int j0 = t * HOP + woff - pad; /* first signal index of this window */
        memset(fr, 0, sizeof(float) * NFFT);
        if (j0 >= 1 && j0 + WIN <= L)
            for (int n = 0; n < WIN; n++) fr[woff + n] = (audio[j0 + n] - 0.97f * audio[j0 + n - 1]) * window[n];
        else
            for (int n = 0; n < WIN; n++) fr[woff + n] = pre(audio, L, j0 + n) * window[n];
        power512(fr, pw, re, im);
        for (int m = 0; m < NMEL; m++) {
            const float *w = fb + m * NBIN;
            float acc = 0.f;
            for (int k = lo[m]; k < hi[m]; k++) acc += w[k] * pw[k];
            mel[(size_t)t * NMEL + m] = logf(acc + 5.9604644775390625e-08f); /* 2^-24 */
        }
    }
}
void tstt_mel_range(const float *window, const float *fb, const float *audio, int L, int t0, int t1, float *mel) {
    float scr[TSTT_MEL_SCRATCH_FLOATS];
    tstt_mel_range_s(window, fb, audio, L, t0, t1, mel, scr);
}

/* per-feature mean/std normalization over the T frames, in place */
void tstt_mel_normalize(float *mel, int T) {
    for (int m = 0; m < NMEL; m++) {
#ifdef TSTT_FLOAT_ONLY
        float mean = 0.f, var = 0.f;
        for (int t = 0; t < T; t++) mean += mel[(size_t)t * NMEL + m];
        mean /= (float)T;
        for (int t = 0; t < T; t++) { float d = mel[(size_t)t * NMEL + m] - mean; var += d * d; }
        float sd = sqrtf(var / (float)(T > 1 ? T - 1 : 1)) + 1e-5f;
        for (int t = 0; t < T; t++) mel[(size_t)t * NMEL + m] = (mel[(size_t)t * NMEL + m] - mean) / sd;
#else
        double mean = 0, var = 0;
        for (int t = 0; t < T; t++) mean += mel[(size_t)t * NMEL + m];
        mean /= T;
        for (int t = 0; t < T; t++) var += (mel[(size_t)t * NMEL + m] - mean) * (mel[(size_t)t * NMEL + m] - mean);
        float sd = (float)sqrt(var / (T > 1 ? T - 1 : 1)) + 1e-5f;
        for (int t = 0; t < T; t++) mel[(size_t)t * NMEL + m] = (float)((mel[(size_t)t * NMEL + m] - mean) / sd);
#endif
    }
}

/* audio: L samples in [-1,1]. Writes tstt_mel_frames(L) frames into mel [T][80] (caller-allocated). Returns T. */
int tstt_mel(const float *window, const float *fb, const float *audio, int L, float *mel) {
    const int T = tstt_mel_frames(L);
    if (T == 0) return 0;
    fft_init();
    tstt_mel_range(window, fb, audio, L, 0, T, mel);
    tstt_mel_normalize(mel, T);
    return T;
}
