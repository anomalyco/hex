/* Self-contained native C99 unit test for Hex's tstt extensions:
 *   1. U+2581 ('▁') grouped word timestamps: (step * 80 ms, (step + max(dur, 1)) * 80 ms) and SentenceEnds text parity.
 *   2. Atomic cancellation per Conformer layer, per TDT/CTC decode step, across chunks, and across threads.
 *   3. ARM64 runtime kernel dispatch (neon, neon+dotprod, neon+dotprod+fp16) on an in-memory synthetic TDT v2 .tstt image. */
#include <assert.h>
#include <errno.h>
#include <math.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "internal.h"
#include "tstt.h"

static void assert_words_match_text(const char *out, const tstt_word *words, size_t nw) {
    const size_t len = strlen(out);
    if (len == 0) {
        assert(nw == 0);
        return;
    }
    assert(nw > 0);
    char *joined = (char *)malloc(len + 16);
    assert(joined != NULL);
    size_t pos = 0;
    int32_t prev_start = -1;
    for (size_t i = 0; i < nw; i++) {
        const tstt_word w = words[i];
        assert(w.text_len > 0);
        assert(w.text_off + w.text_len <= len);
        assert(w.start_ms >= 0);
        assert(w.end_ms > w.start_ms);
        assert(w.start_ms >= prev_start);
        prev_start = w.start_ms;
        for (size_t k = 0; k < w.text_len; k++) {
            const char ch = out[w.text_off + k];
            assert(ch != ' ' && ch != '\t' && ch != '\n' && ch != '\r' && ch != '\0');
        }
        if (i > 0) joined[pos++] = ' ';
        memcpy(joined + pos, out + w.text_off, w.text_len);
        pos += w.text_len;
    }
    joined[pos] = '\0';
    assert(pos == len && strcmp(joined, out) == 0);
    free(joined);
}

static void test_format_words(void) {
    const char *pieces[] = {
        "<unk>", "\xE2\x96\x81", "\xE2\x96\x81Save", "\xE2\x96\x81note", "book", ".",
        "\xE2\x96\x81", "<unk>", "\xE2\x96\x81I", "'", "m", "\xE2\x96\x81We", "\xE2\x96\x81should", "\xE2\x96\x81"
    };
    const int steps[] = {0, 1, 2, 5, 7, 9, 11, 13, 15, 16, 16, 22, 24, 26};
    const int durs[]  = {1, 1, 3, 2, 2, 0,  2,  1,  1,  0,  1,  2,  0,  1};
    char out[256];
    tstt_word words[16];
    size_t nw = 0;
    const size_t n = tstt_format_words(pieces, steps, durs, 14, 80, 0, out, sizeof out, words, 16, &nw);
    assert(strcmp(out, "Save notebook. I'm We should") == 0);
    assert(n == strlen(out) && nw == 5);
    assert_words_match_text(out, words, nw);

    assert(words[0].start_ms == 160 && words[0].end_ms == 400);
    assert(words[1].start_ms == 400 && words[1].end_ms == 800);   /* dur=0 on '.' -> (9 + 1) * 80 = 800 */
    assert(words[2].start_ms == 1200 && words[2].end_ms == 1360); /* standalone '▁' at step 11 ignored */
    assert(words[3].start_ms == 1760 && words[3].end_ms == 1920);
    assert(words[4].start_ms == 1920 && words[4].end_ms == 2000); /* dur=0 -> (24 + 1) * 80 = 2000 */

    /* Chunk offset_ms + truncation guard */
    char tiny4[4];
    tstt_word tw[4];
    size_t tnw = 0;
    const char *p2[] = {"We", "\xE2\x96\x81should"};
    const int s2[] = {1, 3}, d2[] = {2, 4};
    tstt_format_words(p2, s2, d2, 2, 80, 24000, out, sizeof out, words, 16, &nw);
    assert(nw == 2 && words[0].start_ms == 24080 && words[1].end_ms == 24560);
    tstt_format_words(p2, s2, d2, 2, 80, 0, tiny4, sizeof tiny4, tw, 4, &tnw);
    assert(strcmp(tiny4, "We") == 0 && tnw == 1);
    assert_words_match_text(tiny4, tw, tnw);

    /* Multi-byte UTF-8 truncation never splits a codepoint or skips ahead to a shorter ASCII piece */
    char utf8_buf[5];
    const char *p_utf8[] = {("\xE2\x96\x81" "caf\xC3\xA9"), ("\xE2\x96\x81" "a")};
    assert(tstt_format_words(p_utf8, NULL, NULL, 2, 80, 0, utf8_buf, sizeof utf8_buf, tw, 4, &tnw) == 3);
    assert(strcmp(utf8_buf, "caf") == 0 && tnw == 1 && tw[0].text_len == 3);
    assert_words_match_text(utf8_buf, tw, tnw);

    const char *p_skip[] = {"\xE2\x96\x81hi", "\xE2\x96\x81\xC3\xA9", ("\xE2\x96\x81" "a")};
    assert(tstt_format_words(p_skip, NULL, NULL, 3, 80, 0, utf8_buf, sizeof utf8_buf, tw, 4, &tnw) == 2);
    assert(strcmp(utf8_buf, "hi") == 0 && tnw == 1);
    assert_words_match_text(utf8_buf, tw, tnw);

    /* Empty / whitespace-only / punctuation-only / (non-NULL out, 0) vs (NULL, 0) dry-run */
    const char *p_empty[] = {"<unk>", "\xE2\x96\x81", " \t\n\r"};
    assert(tstt_format_words(p_empty, NULL, NULL, 3, 80, 0, out, sizeof out, words, 16, &nw) == 0);
    assert(out[0] == '\0' && nw == 0);
    const char *p_punct[] = {"."};
    assert(tstt_format_words(p_punct, NULL, NULL, 1, 80, 0, out, sizeof out, words, 16, &nw) == 1);
    assert(strcmp(out, ".") == 0 && nw == 1);
    assert_words_match_text(out, words, nw);

    char untouched[4] = {'X', 'Y', 'Z', 0};
    assert(tstt_format_words(p2, s2, d2, 2, 80, 0, untouched, 0, tw, 4, &tnw) == 0);
    assert(untouched[0] == 'X' && tnw == 0);
    assert(tstt_format_words(p2, s2, d2, 2, 80, 0, NULL, 0, tw, 4, &tnw) == 9 && tnw == 2);

    /* Signed integer overflow clamp on adversarial step / dur / offset_ms */
    const int s_big[] = {2147483647}, d_big[] = {2147483647};
    assert(tstt_format_words(p_punct, s_big, d_big, 1, 80, 2147483600, out, sizeof out, tw, 4, &tnw) == 1);
    assert(tw[0].start_ms == 2147483647 && tw[0].end_ms == 2147483647);
}

/* Build a minimal valid FastConformer-TDT v2 int8 .tstt image in memory (L=2, d=16, H=2, dff=32, K=5, C=32, V=7). */
typedef struct {
    char name[64];
    uint32_t dtype, ndim, shape[4], group, pad;
    uint64_t offset, nbytes, scale_offset, scale_nbytes;
} dir_entry_t;

typedef struct {
    uint8_t *buf;
    size_t cap, data_off;
    dir_entry_t entries[128];
    uint32_t n_entries;
    uint32_t rng;
} builder_t;

static float rnd_f(builder_t *b, float a) {
    b->rng = b->rng * 1664525u + 1013904223u;
    return ((float)(b->rng >> 8) / (float)(1u << 24) * 2.0f - 1.0f) * a;
}

static uint64_t append_aligned(builder_t *b, const void *src, size_t n) {
    b->data_off = (b->data_off + 63u) & ~(size_t)63u;
    assert(b->data_off + n <= b->cap);
    memcpy(b->buf + b->data_off, src, n);
    const uint64_t off = (uint64_t)b->data_off;
    b->data_off += n;
    return off;
}

static void add_f32_1d(builder_t *b, const char *name, uint32_t n, float amp, float center) {
    float *tmp = (float *)malloc(sizeof(float) * n);
    for (uint32_t i = 0; i < n; i++) tmp[i] = center + rnd_f(b, amp);
    dir_entry_t e;
    memset(&e, 0, sizeof e);
    snprintf(e.name, sizeof e.name, "%s", name);
    e.dtype = 0; e.ndim = 1; e.shape[0] = n; e.shape[1] = e.shape[2] = e.shape[3] = 1;
    e.offset = append_aligned(b, tmp, sizeof(float) * n);
    e.nbytes = sizeof(float) * n;
    b->entries[b->n_entries++] = e;
    free(tmp);
}

static void add_f32_2d(builder_t *b, const char *name, uint32_t n, uint32_t k, const float *vals, float amp) {
    float *tmp = NULL;
    if (!vals) {
        tmp = (float *)malloc(sizeof(float) * n * k);
        for (uint32_t i = 0; i < n * k; i++) tmp[i] = rnd_f(b, amp);
        vals = tmp;
    }
    dir_entry_t e;
    memset(&e, 0, sizeof e);
    snprintf(e.name, sizeof e.name, "%s", name);
    e.dtype = 0; e.ndim = 2; e.shape[0] = n; e.shape[1] = k; e.shape[2] = e.shape[3] = 1;
    e.offset = append_aligned(b, vals, sizeof(float) * n * k);
    e.nbytes = sizeof(float) * n * k;
    b->entries[b->n_entries++] = e;
    free(tmp);
}

static void add_q8_2d(builder_t *b, const char *name, uint32_t n, uint32_t k, float amp) {
    int8_t *qv = (int8_t *)malloc((size_t)n * k);
    float *sc = (float *)malloc(sizeof(float) * n);
    for (uint32_t r = 0; r < n; r++) {
        sc[r] = amp / 127.0f;
        for (uint32_t c = 0; c < k; c++) {
            int v = (int)lrintf(rnd_f(b, amp) / sc[r]);
            if (v < -127) v = -127;
            if (v > 127) v = 127;
            qv[r * k + c] = (int8_t)v;
        }
    }
    dir_entry_t e;
    memset(&e, 0, sizeof e);
    snprintf(e.name, sizeof e.name, "%s", name);
    e.dtype = 1; e.ndim = 2; e.shape[0] = n; e.shape[1] = k; e.shape[2] = e.shape[3] = 1; e.group = k;
    e.offset = append_aligned(b, qv, (size_t)n * k);
    e.nbytes = (uint64_t)n * k;
    e.scale_offset = append_aligned(b, sc, sizeof(float) * n);
    e.scale_nbytes = sizeof(float) * n;
    b->entries[b->n_entries++] = e;
    free(qv);
    free(sc);
}

static uint8_t *build_synthetic_tdt_image(size_t *out_size) {
    const uint32_t L = 2, d = 16, H = 2, dff = 32, K = 5, nvocab = 7, C = 32, TH = 16, TJ = 32;
    builder_t b;
    memset(&b, 0, sizeof b);
    b.cap = 1 << 20;
    b.rng = 12345u;
    assert(posix_memalign((void **)&b.buf, 64, b.cap) == 0);
    memset(b.buf, 0, b.cap);
    b.data_off = ((76u + 128u * 96u) + 63u) & ~(size_t)63u;
    const size_t dir_cap_end = b.data_off;

    float win[400];
    for (int i = 0; i < 400; i++) win[i] = 0.5f - 0.5f * cosf(2.0f * 3.14159265f * (float)i / 399.0f);
    dir_entry_t ew;
    memset(&ew, 0, sizeof ew);
    strcpy(ew.name, "fe.window");
    ew.dtype = 0; ew.ndim = 1; ew.shape[0] = 400; ew.shape[1] = ew.shape[2] = ew.shape[3] = 1;
    ew.offset = append_aligned(&b, win, sizeof win);
    ew.nbytes = sizeof win;
    b.entries[b.n_entries++] = ew;

    float *fb = (float *)calloc(80 * 257, sizeof(float));
    for (int m = 0; m < 80; m++) {
        const int c = 1 + m * 3;
        for (int j = c - 2; j <= c + 2; j++)
            if (j >= 0 && j < 257) fb[m * 257 + j] = 1.0f - fabsf((float)(j - c)) / 3.0f;
    }
    add_f32_2d(&b, "fe.fb", 80, 257, fb, 0.0f);
    free(fb);

    add_f32_2d(&b, "sub.conv0.w", 9, C, NULL, 0.3f);
    add_f32_1d(&b, "sub.conv0.b", C, 0.1f, 0.0f);
    for (int s = 2; s <= 3; s++) {
        char nm[32];
        snprintf(nm, sizeof nm, "sub.dw%d.w", s); add_f32_2d(&b, nm, 9, C, NULL, 0.3f);
        snprintf(nm, sizeof nm, "sub.dw%d.b", s); add_f32_1d(&b, nm, C, 0.1f, 0.0f);
        snprintf(nm, sizeof nm, "sub.pw%d.w", s); add_q8_2d(&b, nm, C, C, 0.2f);
        snprintf(nm, sizeof nm, "sub.pw%d.b", s); add_f32_1d(&b, nm, C, 0.1f, 0.0f);
    }
    add_q8_2d(&b, "sub.out.w", d, 10 * C, 0.05f);
    add_f32_1d(&b, "sub.out.b", d, 0.1f, 0.0f);

    for (uint32_t i = 0; i < L; i++) {
        char nm[48];
        for (int f = 1; f <= 2; f++) {
            snprintf(nm, sizeof nm, "l%u.ffn%d.ln.g", i, f); add_f32_1d(&b, nm, d, 0.1f, 1.0f);
            snprintf(nm, sizeof nm, "l%u.ffn%d.ln.b", i, f); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
            snprintf(nm, sizeof nm, "l%u.ffn%d.l1.w", i, f); add_q8_2d(&b, nm, dff, d, 0.3f);
            snprintf(nm, sizeof nm, "l%u.ffn%d.l1.b", i, f); add_f32_1d(&b, nm, dff, 0.1f, 0.0f);
            snprintf(nm, sizeof nm, "l%u.ffn%d.l2.w", i, f); add_q8_2d(&b, nm, d, dff, 0.3f);
            snprintf(nm, sizeof nm, "l%u.ffn%d.l2.b", i, f); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
        }
        snprintf(nm, sizeof nm, "l%u.att.ln.g", i); add_f32_1d(&b, nm, d, 0.1f, 1.0f);
        snprintf(nm, sizeof nm, "l%u.att.ln.b", i); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
        const char *ap[] = {"q", "k", "v", "o"};
        for (int p = 0; p < 4; p++) {
            snprintf(nm, sizeof nm, "l%u.att.%s.w", i, ap[p]); add_q8_2d(&b, nm, d, d, 0.3f);
            snprintf(nm, sizeof nm, "l%u.att.%s.b", i, ap[p]); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
        }
        snprintf(nm, sizeof nm, "l%u.att.pos.w", i); add_q8_2d(&b, nm, d, d, 0.3f);
        snprintf(nm, sizeof nm, "l%u.att.u", i); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
        snprintf(nm, sizeof nm, "l%u.att.v_bias", i); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
        snprintf(nm, sizeof nm, "l%u.conv.ln.g", i); add_f32_1d(&b, nm, d, 0.1f, 1.0f);
        snprintf(nm, sizeof nm, "l%u.conv.ln.b", i); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
        snprintf(nm, sizeof nm, "l%u.conv.pw1.w", i); add_q8_2d(&b, nm, 2 * d, d, 0.3f);
        snprintf(nm, sizeof nm, "l%u.conv.pw1.b", i); add_f32_1d(&b, nm, 2 * d, 0.1f, 0.0f);
        snprintf(nm, sizeof nm, "l%u.conv.dw.w", i); add_f32_2d(&b, nm, K, d, NULL, 0.3f);
        snprintf(nm, sizeof nm, "l%u.conv.dw.b", i); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
        snprintf(nm, sizeof nm, "l%u.conv.pw2.w", i); add_q8_2d(&b, nm, d, d, 0.3f);
        snprintf(nm, sizeof nm, "l%u.conv.pw2.b", i); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
        snprintf(nm, sizeof nm, "l%u.out.ln.g", i); add_f32_1d(&b, nm, d, 0.1f, 1.0f);
        snprintf(nm, sizeof nm, "l%u.out.ln.b", i); add_f32_1d(&b, nm, d, 0.1f, 0.0f);
    }
    add_q8_2d(&b, "dec.w", nvocab + 1, d, 0.3f);
    add_f32_1d(&b, "dec.b", nvocab + 1, 0.1f, 0.0f);
    add_q8_2d(&b, "tdt.gx", nvocab + 1, 4 * TH, 0.8f);
    add_q8_2d(&b, "tdt.whh.w", 4 * TH, TH, 0.5f);
    add_q8_2d(&b, "tdt.pred.w", TJ, TH, 0.5f);
    add_f32_1d(&b, "tdt.pred.b", TJ, 0.1f, 0.0f);
    add_q8_2d(&b, "tdt.enc.w", TJ, d, 0.5f);
    add_f32_1d(&b, "tdt.enc.b", TJ, 0.1f, 0.0f);
    add_q8_2d(&b, "tdt.out.w", nvocab + 1 + 5, TJ, 0.6f);
    /* Bias non-blank pieces higher than blank (index 7) so TDT emits multi-piece words on synthetic audio! */
    float out_b[13] = {-2.0f, 1.2f, 0.9f, 1.1f, 0.8f, 0.3f, 0.7f, -1.5f, 0.1f, 0.9f, 0.7f, 0.4f, 0.2f};
    dir_entry_t eob;
    memset(&eob, 0, sizeof eob);
    strcpy(eob.name, "tdt.out.b");
    eob.dtype = 0; eob.ndim = 1; eob.shape[0] = 13; eob.shape[1] = eob.shape[2] = eob.shape[3] = 1;
    eob.offset = append_aligned(&b, out_b, sizeof out_b);
    eob.nbytes = sizeof out_b;
    b.entries[b.n_entries++] = eob;

    const char vb[] = "<unk>\0\xE2\x96\x81Hello\0\xE2\x96\x81note\0" "book\0.\0\xE2\x96\x81\0\xE2\x96\x81world\0";
    dir_entry_t ev;
    memset(&ev, 0, sizeof ev);
    strcpy(ev.name, "vocab");
    ev.dtype = 3; ev.ndim = 1; ev.shape[0] = sizeof(vb) - 1; ev.shape[1] = ev.shape[2] = ev.shape[3] = 1;
    ev.offset = append_aligned(&b, vb, sizeof(vb) - 1);
    ev.nbytes = sizeof(vb) - 1;
    b.entries[b.n_entries++] = ev;

    const uint8_t cfg[7] = {4, 5, 0, 1, 2, 3, 4};
    dir_entry_t ec;
    memset(&ec, 0, sizeof ec);
    strcpy(ec.name, "tdt.cfg");
    ec.dtype = 3; ec.ndim = 1; ec.shape[0] = sizeof cfg; ec.shape[1] = ec.shape[2] = ec.shape[3] = 1;
    ec.offset = append_aligned(&b, cfg, sizeof cfg);
    ec.nbytes = sizeof cfg;
    b.entries[b.n_entries++] = ec;

    assert(76u + (size_t)b.n_entries * 128u <= dir_cap_end);
    memcpy(b.buf, "TSTT", 4);
    const uint32_t hdr[18] = {2, b.n_entries, L, d, H, dff, K, 80, 512, 160, 400, nvocab, nvocab, C, 0, 1, TH, TJ};
    memcpy(b.buf + 4, hdr, sizeof hdr);
    memcpy(b.buf + 76, b.entries, (size_t)b.n_entries * sizeof(dir_entry_t));
    *out_size = b.data_off;
    return b.buf;
}

typedef struct {
    int calls;
    int trigger_at;
} cancel_step_t;

static int step_cancel(void *u) {
    cancel_step_t *c = (cancel_step_t *)u;
    return ++c->calls >= c->trigger_at;
}

static void *thread_canceller(void *arg) {
    tstt_cancel((tstt_model *)arg);
    return NULL;
}

static void test_runtime_dispatch_and_cancellation(void) {
    size_t img_size = 0;
    uint8_t *img = build_synthetic_tdt_image(&img_size);

    const tstt_kernels *tables[4];
    const int nt = tstt_kernel_tables(tables, 4);
    assert(nt >= 1);

    tstt_model *m = tstt_load_from_memory(img, img_size);
    tstt_model *m_base = tstt_load_from_memory_ex(img, img_size, TSTT_FLAG_BASELINE_KERNELS);
    tstt_model *m_dp = tstt_load_from_memory_ex(img, img_size, TSTT_FLAG_NO_FP16);
    assert(m && m_base && m_dp);

    const int N = 16000 * 5;
    float *audio = (float *)malloc(sizeof(float) * (size_t)N);
    for (int i = 0; i < N; i++) {
        audio[i] = (i >= 36800 && i < 44800) ? 0.0f : 0.3f * sinf(0.08f * (float)i) + 0.15f * cosf(0.23f * (float)i);
    }

    char out1[2048], out4[2048], out_base[2048], out_dp[2048];
    tstt_word w1[256], w4[256], wb[256], wdp[256];
    size_t nw1 = 0, nw4 = 0, nwb = 0, nwdp = 0;

    tstt_set_threads(m, 1);
    const int r1 = tstt_transcribe_words(m, audio, 32000, out1, sizeof out1, w1, 256, &nw1);
    assert(r1 > 0 && nw1 > 0);
    assert_words_match_text(out1, w1, nw1);

    tstt_set_threads(m, 4);
    const int r4 = tstt_transcribe_words(m, audio, 32000, out4, sizeof out4, w4, 256, &nw4);
    assert(r4 == r1 && nw4 == nw1 && strcmp(out4, out1) == 0);
    for (size_t i = 0; i < nw1; i++) {
        assert(w4[i].start_ms == w1[i].start_ms && w4[i].end_ms == w1[i].end_ms);
        assert(w4[i].text_off == w1[i].text_off && w4[i].text_len == w1[i].text_len);
    }

    assert(tstt_transcribe_words(m_base, audio, 32000, out_base, sizeof out_base, wb, 256, &nwb) > 0);
    assert(tstt_transcribe_words(m_dp, audio, 32000, out_dp, sizeof out_dp, wdp, 256, &nwdp) == r1);
    assert(strcmp(out_dp, out1) == 0);
    assert_words_match_text(out_base, wb, nwb);
    assert_words_match_text(out_dp, wdp, nwdp);

    /* Chunked transcription with word offset shifting + parity with tstt_transcribe_chunked + NaN/Inf max_chunk_s */
    char out_ch[4096], out_ch2[4096];
    tstt_word w_ch[512];
    size_t nw_ch = 0;
    const int r_ch = tstt_transcribe_chunked_words(m, audio, N, 2.5f, out_ch, sizeof out_ch, w_ch, 512, &nw_ch);
    assert(r_ch > 0 && nw_ch > 1);
    assert_words_match_text(out_ch, w_ch, nw_ch);
    assert(w_ch[nw_ch - 1].start_ms >= 2000);
    assert(tstt_transcribe_chunked(m, audio, N, 2.5f, out_ch2, sizeof out_ch2) == r_ch);
    assert(strcmp(out_ch2, out_ch) == 0);
    /* Cross-chunk truncation must remain an exact prefix of full out_ch (never skip a long word in chunk i to append a short word in chunk i+1) */
    for (size_t cap = 1; cap <= 32 && cap <= (size_t)r_ch; cap++) {
        char trunc_buf[64];
        tstt_word trunc_w[32];
        size_t trunc_nw = 0;
        const int rt = tstt_transcribe_chunked_words(m, audio, N, 2.5f, trunc_buf, cap, trunc_w, 32, &trunc_nw);
        assert(rt >= 0 && (size_t)rt < cap);
        assert(memcmp(trunc_buf, out_ch, (size_t)rt) == 0);
        assert_words_match_text(trunc_buf, trunc_w, trunc_nw);
    }
    assert(tstt_transcribe_chunked(m, audio, 32000, NAN, out_ch2, sizeof out_ch2) == r4);
    assert(tstt_transcribe_chunked(m, audio, 32000, INFINITY, out_ch2, sizeof out_ch2) == r4);
    tstt_cancel(m);
    assert(tstt_transcribe_chunked(m, audio, N, 2.5f, out_ch2, sizeof out_ch2) == TSTT_ERR_CANCELLED);
    assert(out_ch2[0] == '\0');

    /* Every cancel checkpoint: entry, post-subsample, each Conformer layer, and inside TDT greedy steps */
    int saw_tdt_step_cancel = 0;
    for (int trig = 1; trig <= 80; trig++) {
        cancel_step_t cs = {0, trig};
        tstt_set_cancel(m, step_cancel, &cs);
        strcpy(out1, "dirty");
        nw1 = 99;
        const int rc = tstt_transcribe_words(m, audio, 32000, out1, sizeof out1, w1, 256, &nw1);
        if (rc == TSTT_ERR_CANCELLED) {
            assert(out1[0] == '\0' && nw1 == 0);
            if (trig >= 7) saw_tdt_step_cancel = 1;
        } else {
            assert(rc == r4 && strcmp(out1, out4) == 0);
            break;
        }
    }
    assert(saw_tdt_step_cancel);
    tstt_set_cancel(m, NULL, NULL);

    /* Cross-thread atomic tstt_cancel(m) */
    pthread_t th;
    assert(pthread_create(&th, NULL, thread_canceller, m) == 0);
    assert(pthread_join(th, NULL) == 0);
    assert(tstt_transcribe_words(m, audio, 32000, out1, sizeof out1, w1, 256, &nw1) == TSTT_ERR_CANCELLED);
    assert(out1[0] == '\0' && nw1 == 0);
    /* Immediate recovery */
    assert(tstt_transcribe_words(m, audio, 32000, out1, sizeof out1, w1, 256, &nw1) == r4);

    free(audio);
    tstt_free(m_dp);
    tstt_free(m_base);
    tstt_free(m);
    free(img);
}

int main(int argc, char **argv) {
    if (argc == 3 && strcmp(argv[1], "--write-synthetic") == 0) {
        size_t sz = 0;
        uint8_t *img = build_synthetic_tdt_image(&sz);
        FILE *f = fopen(argv[2], "wb");
        assert(f != NULL);
        assert(fwrite(img, 1, sz, f) == sz);
        fclose(f);
        free(img);
        return 0;
    }
    test_format_words();
    test_runtime_dispatch_and_cancellation();
    printf("PASS: tstt word timestamps, atomic cancellation and ARM64 dispatch verified\n");
    return 0;
}