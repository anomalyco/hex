#ifdef _WIN32
#ifndef _CRT_SECURE_NO_WARNINGS
#define _CRT_SECURE_NO_WARNINGS
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif
#endif

#include "../hex_dsp.h"
#include <assert.h>
#include <math.h>
#ifndef _WIN32
#include <pthread.h>
#endif
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifndef _WIN32
#include <time.h>
#endif

static double now_us(void) {
#ifdef _WIN32
    LARGE_INTEGER freq, now;
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&now);
    return (double)now.QuadPart * 1e6 / (double)freq.QuadPart;
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1e6 + (double)ts.tv_nsec * 1e-3;
#endif
}

static void test_real_gguf_file(const char *path) {
    FILE *fp = fopen(path, "rb");
    if (!fp) return;
#ifdef _WIN32
    if (_fseeki64(fp, 0, SEEK_END) != 0) { fclose(fp); return; }
    int64_t fsz = _ftelli64(fp);
    if (_fseeki64(fp, 0, SEEK_SET) != 0) { fclose(fp); return; }
#else
    fseek(fp, 0, SEEK_END);
    long fsz = ftell(fp);
    fseek(fp, 0, SEEK_SET);
#endif
    if (fsz <= 0) { fclose(fp); return; }

    /* Read up to 16 MiB header prefix (never loads multi-GB tensor weights into RAM!). */
    size_t cap = (uint64_t)fsz < (16u * 1024u * 1024u) ? (size_t)fsz : (16u * 1024u * 1024u);
    uint8_t *buf = (uint8_t *)malloc(cap);
    assert(buf != NULL);
    size_t got = fread(buf, 1, cap, fp);
    fclose(fp);

    uint64_t f[HEX_DSP_GGUF_FIELD_COUNT] = {0};
    double t0 = now_us();
    int32_t st = hex_dsp_gguf_inspect(buf, (uint64_t)got, (uint64_t)fsz, f, HEX_DSP_GGUF_FIELD_COUNT);
    double dt = now_us() - t0;

    const char *base = strrchr(path, '/');
#ifdef _WIN32
    const char *bsep = strrchr(path, '\\');
    if (bsep && (!base || bsep > base)) base = bsep;
#endif
    base = base ? base + 1 : path;
    char arch[64] = "(none)";
    if (f[HEX_DSP_GGUF_F_ARCH_LEN] > 0 && f[HEX_DSP_GGUF_F_ARCH_OFF] + f[HEX_DSP_GGUF_F_ARCH_LEN] <= got) {
        size_t n = (size_t)f[HEX_DSP_GGUF_F_ARCH_LEN];
        if (n >= sizeof(arch)) n = sizeof(arch) - 1;
        memcpy(arch, buf + f[HEX_DSP_GGUF_F_ARCH_OFF], n);
        arch[n] = '\0';
    }
    assert(st == HEX_DSP_GGUF_OK || st == HEX_DSP_GGUF_NEED_MORE_BYTES);
    uint64_t gmel = hex_dsp_mel_open_from_gguf(buf, (uint64_t)got);
    uint32_t gmels = gmel ? hex_dsp_mel_n_mels(gmel) : 0u;
    if (gmel) hex_dsp_mel_close(gmel);
    double vt0 = now_us();
    uint64_t gvoc = hex_dsp_vocab_open_from_gguf(buf, (uint64_t)got);
    double vdt = now_us() - vt0;
    uint64_t vlen = gvoc ? hex_dsp_vocab_len(gvoc) : 0u;
    if (gvoc) hex_dsp_vocab_close(gvoc);
    printf("  gguf %-38s st=%d v%llu arch=%-12s tensors=%llu kv=%llu mel=%u vocab=%llu (hdr %.1f us, voc %.1f us)\n",
           base, st,
           (unsigned long long)f[HEX_DSP_GGUF_F_VERSION],
           arch,
           (unsigned long long)f[HEX_DSP_GGUF_F_TENSOR_COUNT],
           (unsigned long long)f[HEX_DSP_GGUF_F_KV_COUNT],
           gmels,
           (unsigned long long)vlen,
           dt, vdt);
    free(buf);
}

/* The host serializes Mel calls, but history re-transcription runs on a different thread. */
#ifdef _WIN32
static DWORD WINAPI compute_on_worker(LPVOID arg) {
    uint64_t handle = *(uint64_t *)arg;
    float pcm[1600] = {0};
    float out[128 * 11];
    assert(hex_dsp_mel_compute_par(handle, pcm, 1600, out, 128 * 11) == 11);
    return 0;
}
#else
static void *compute_on_worker(void *arg) {
    uint64_t handle = *(uint64_t *)arg;
    float pcm[1600] = {0};
    float out[128 * 11];
    assert(hex_dsp_mel_compute_par(handle, pcm, 1600, out, 128 * 11) == 11);
    return NULL;
}
#endif

static void test_serial_mel_handoff(void) {
    uint64_t handle = hex_dsp_mel_open_options(16000, 128, 512, 400, 160, 1, 0, 0,
                                               0.97f, 0, 8000, 0, 0, 0, NULL, 0, NULL, 0);
    assert(handle != 0);
#ifdef _WIN32
    HANDLE worker = CreateThread(NULL, 0, compute_on_worker, &handle, 0, NULL);
    assert(worker != NULL);
    assert(WaitForSingleObject(worker, INFINITE) == WAIT_OBJECT_0);
    assert(CloseHandle(worker) != 0);
#else
    pthread_t worker;
    assert(pthread_create(&worker, NULL, compute_on_worker, &handle) == 0);
    assert(pthread_join(worker, NULL) == 0);
#endif
    assert(hex_dsp_mel_n_mels(handle) == 128);
    hex_dsp_mel_close(handle);
}

int main(int argc, char **argv) {
    assert(hex_dsp_abi_version() == HEX_DSP_ABI_VERSION);
    assert(hex_dsp_cdylib_init(0u) == HEX_DSP_ABI_VERSION);

    test_serial_mel_handoff();

    /* 1. DC offset + NaN immunity (Hex #841). */
    float dc[64];
    for (int i = 0; i < 64; i++) dc[i] = 0.75f;
    float metrics[4] = {0};
    assert(hex_dsp_measure_chunk(dc, 64, metrics, 4) == 0);
    assert(fabsf(metrics[0] - 0.75f) < 1e-4f && metrics[1] < 1e-5f && metrics[3] <= -120.0f);
    assert(hex_dsp_measure_chunk(dc, 64, metrics, 2) == HEX_DSP_ERR_BUFFER);
    float nans[4] = {NAN, INFINITY, -INFINITY, NAN};
    assert(hex_dsp_level_db(nans, 4) <= -120.0f);

    /* 2. Stereo -> mono downmix. */
    float stereo[6] = {0.2f, 0.6f, -0.4f, 0.4f, 1.0f, 0.0f};
    float mono[3] = {0};
    assert(hex_dsp_downmix_mono(stereo, 6, 2, mono, 3) == 3);
    assert(fabsf(mono[0] - 0.4f) < 1e-5f && fabsf(mono[1]) < 1e-5f && fabsf(mono[2] - 0.5f) < 1e-5f);

    /* 3. Streaming 48 -> 16 kHz decimator. */
    uint64_t dh = hex_dsp_decim48_open();
    assert(dh != 0);
    float in48[480], out16[160] = {0};
    for (int i = 0; i < 480; i++) in48[i] = 0.5f;
    assert(hex_dsp_decim48_process(dh, in48, 480, out16, 160) == 160);
    assert(fabsf(out16[159] - 0.5f) < 0.02f);
    hex_dsp_decim48_reset(dh);
    hex_dsp_decim48_close(dh);
    assert(hex_dsp_decim48_process(0, in48, 480, out16, 160) == HEX_DSP_ERR_HANDLE);

    /* 4. Pause segmenter. */
    uint64_t ph = hex_dsp_pause_open(HEX_DSP_PAUSE_DICTATION);
    assert(ph != 0);
    uint64_t cuts[8] = {0};
    assert(hex_dsp_pause_push_cuts(ph, out16, 160, cuts, 8) == 0);
    hex_dsp_pause_close(ph);

    /* 5. Parakeet 128-bin & Whisper pow2 80/128-bin Mel + custom validation. */
    uint64_t mh = hex_dsp_mel_open_parakeet();
    uint64_t wh80 = hex_dsp_mel_open_whisper_pow2(80u);
    uint64_t wh128 = hex_dsp_mel_open_whisper_pow2(128u);
    assert(mh != 0 && wh80 != 0 && wh128 != 0);
    uint64_t wn80 = hex_dsp_mel_open_whisper(80u); /* exact native n_fft=400 mixed-radix! */
    assert(wn80 != 0 && hex_dsp_mel_n_mels(wn80) == 80u);
    assert(hex_dsp_mel_open_custom(16000, 80, 401, 400, 160, 0, 1, 1, 0.0f, 0.0f, 8000.0f) == 0); /* odd n_fft rejected cleanly */
    int64_t nf = hex_dsp_mel_out_frames(mh, 16000);
    assert(hex_dsp_mel_n_mels(mh) == 128u && nf == 101);
    float *pcm = (float *)calloc(16000, sizeof(float));
    float *mel = (float *)calloc((size_t)(128 * nf), sizeof(float));
    assert(pcm && mel);
    for (int i = 0; i < 16000; i++) pcm[i] = 0.35f * sinf(6.2831853f * 440.0f * (float)i / 16000.0f);
    assert(hex_dsp_mel_compute(mh, pcm, 16000, mel, 16) == HEX_DSP_ERR_BUFFER);
    assert(hex_dsp_mel_compute(mh, pcm, 16000, mel, (uint64_t)(128 * nf)) == nf);
    assert(hex_dsp_mel_compute_parallel(mh, pcm, 16000, mel, (uint64_t)(128 * nf)) == nf);
    assert(hex_dsp_mel_compute(wn80, pcm, 16000, mel, (uint64_t)(80 * 100)) == 100);
    for (int i = 0; i < 80 * 100; i++) assert(isfinite(mel[i]));
    assert(hex_dsp_mel_compute(wh80, pcm, 16000, mel, (uint64_t)(80 * 100)) == 100);
    assert(hex_dsp_mel_compute(wh128, pcm, 16000, mel, (uint64_t)(128 * 100)) == 100);
    for (int i = 0; i < 128 * 100; i++) assert(isfinite(mel[i]));
    free(pcm);
    free(mel);
    hex_dsp_mel_close(mh);
    hex_dsp_mel_close(wn80);
    hex_dsp_mel_close(wh80);
    hex_dsp_mel_close(wh128);

    /* 6. Adversarial GGUF header checks. */
    uint64_t gf[HEX_DSP_GGUF_FIELD_COUNT] = {0};
    uint8_t bad[8] = {'N', 'O', 'P', 'E', 3, 0, 0, 0};
    assert(hex_dsp_gguf_inspect(bad, 8, 8, gf, HEX_DSP_GGUF_FIELD_COUNT) == HEX_DSP_GGUF_ERR_BAD_MAGIC);
    uint8_t tiny[3] = {'G', 'G', 'U'};
    assert(hex_dsp_gguf_inspect(tiny, 3, 3, gf, HEX_DSP_GGUF_FIELD_COUNT) == HEX_DSP_GGUF_NEED_MORE_BYTES);
    uint8_t fuzz[256];
    uint32_t seed = 0x13572468u;
    for (int trial = 0; trial < 500; trial++) {
        fuzz[0] = 'G'; fuzz[1] = 'G'; fuzz[2] = 'U'; fuzz[3] = 'F';
        fuzz[4] = (uint8_t)(2 + (trial & 1)); fuzz[5] = 0; fuzz[6] = 0; fuzz[7] = 0;
        for (int b = 8; b < 256; b++) {
            seed = seed * 1664525u + 1013904223u;
            fuzz[b] = (uint8_t)(seed >> 24);
        }
        int32_t fst = hex_dsp_gguf_inspect(fuzz, (uint64_t)(8 + (trial % 248)), 4096, gf, HEX_DSP_GGUF_FIELD_COUNT);
        (void)fst; /* Must never crash, trap, or trigger ASan/UBSan. */
    }

    /* 7. Argmax, TDT step, CTC collapse, loop suppression, LocalAgreement-2. */
    float logits[6] = {NAN, -2.0f, 7.5f, 7.5f, -1.0f, 3.0f};
    assert(hex_dsp_argmax_f32(logits, 6) == 2);
    assert(hex_dsp_argmax_f32(nans, 1) == HEX_DSP_ERR_INPUT);

    float dlog[4] = {9.0f, 1.0f, 0.0f, -2.0f};
    uint32_t durs[4] = {0u, 1u, 2u, 4u};
    uint32_t tout[HEX_DSP_TDT_FIELD_COUNT] = {0};
    assert(hex_dsp_tdt_step(logits, 6, dlog, 4, 5u, durs, 4, 10u, 3u, 2u, tout, 6) == 0);
    assert(tout[HEX_DSP_TDT_TOKEN_ID] == 2u && tout[HEX_DSP_TDT_EMITTED] == 1u && tout[HEX_DSP_TDT_NEXT_T] == 11u);

    uint32_t rep[9] = {1, 2, 2, 2, 2, 3, 4, 3, 4};
    uint32_t clean[9] = {0};
    assert(hex_dsp_suppress_loops(rep, 9, 4, 2, clean, 9) == 7);

    uint64_t ah = hex_dsp_agree_open();
    uint32_t h1[3] = {10, 20, 30}, h2[4] = {10, 20, 31, 40}, aout[8] = {0};
    assert(hex_dsp_agree_update(ah, h1, 3, aout, 8) == 0);
    assert(hex_dsp_agree_update(ah, h2, 4, aout, 8) == 2 && aout[0] == 10 && aout[1] == 20);
    assert(hex_dsp_agree_flush(ah, aout, 8) == 2 && aout[0] == 31 && aout[1] == 40);
    hex_dsp_agree_reset(ah);
    hex_dsp_agree_close(ah);

    /* 7b. SentencePiece/BPE detokenizer + shared zero-alloc text pipeline. */
    const uint8_t vbytes[] = {
        '<','u','n','k','>',
        0xE2,0x96,0x81,'H','e','l','l','o',
        0xE2,0x96,0x81,'B','l','o','o','d',
        '<','0','x','2','1','>'
    };
    const uint32_t vlens[4] = {5u, 8u, 8u, 6u};
    uint64_t vh = hex_dsp_vocab_open(vbytes, sizeof(vbytes), vlens, 4);
    assert(vh != 0 && hex_dsp_vocab_len(vh) == 4);
    const uint32_t vtoks[4] = {0u, 1u, 2u, 3u};
    uint8_t tbuf[64] = {0};
    int64_t vnw = hex_dsp_vocab_decode(vh, vtoks, 4, 0u, tbuf, sizeof(tbuf));
    assert(vnw == 12 && memcmp(tbuf, "Hello Blood!", 12) == 0);
    hex_dsp_vocab_close(vh);

    const char *ws_in = "  hello   world  \n  again ";
    uint64_t wsn = hex_dsp_text_normalize_ws((const uint8_t *)ws_in, strlen(ws_in), tbuf, sizeof(tbuf));
    assert(wsn == 17 && memcmp(tbuf, "hello world\nagain", 17) == 0);
    uint64_t fln = hex_dsp_text_flatten_line((const uint8_t *)ws_in, strlen(ws_in), tbuf, sizeof(tbuf));
    assert(fln == 17 && memcmp(tbuf, "hello world again", 17) == 0);
    const char *p_prev = "Done.", *p_next = "ship it";
    int64_t cjn = hex_dsp_text_continuation_join((const uint8_t *)p_prev, 5, (const uint8_t *)p_next, 7, tbuf, sizeof(tbuf));
    assert(cjn == 8 && memcmp(tbuf, " Ship it", 8) == 0);
    int64_t rpn = hex_dsp_text_replace_literal((const uint8_t *)"use hex now", 11,
                                               (const uint8_t *)"HEX", 3,
                                               (const uint8_t *)"Blood Hex", 9,
                                               1u, tbuf, sizeof(tbuf));
    assert(rpn == 17 && memcmp(tbuf, "use Blood Hex now", 17) == 0);

    /* 8. Argmax throughput microbench (8,192-vocab Parakeet TDT joint head x 10,000 steps). */
    float *vbig = (float *)calloc(8192, sizeof(float));
    assert(vbig != NULL);
    for (int i = 0; i < 8192; i++) vbig[i] = sinf((float)i * 0.013f);
    vbig[6123] = 42.0f;
    double a0 = now_us();
    int64_t acc = 0;
    for (int r = 0; r < 10000; r++) acc += hex_dsp_argmax_f32(vbig, 8192);
    double adt = now_us() - a0;
    assert(acc == 6123LL * 10000LL);
    double gbps = (10000.0 * 8192.0 * 4.0) / (adt * 1e3);
    free(vbig);

    printf("hex_dsp C11 ABI torture PASSED (abi=%u, 500 GGUF fuzz trials, argmax 8192: %.2f us/step = %.2f GB/s)\n",
           hex_dsp_abi_version(), adt / 10000.0, gbps);

    /* Optional real .gguf models passed on CLI (for local verification). */
    for (int i = 1; i < argc; i++) {
        test_real_gguf_file(argv[i]);
    }
    return 0;
}