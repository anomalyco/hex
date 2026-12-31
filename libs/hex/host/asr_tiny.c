// TinyASR backend: loads .tzf / .tzf.gz packs and turns TinyASR's JSON results into text and timings.
#include "asr_tiny.h"
#include "tinyasr.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <zlib.h>

#define TINY_MAX_MODEL_BYTES ((size_t)256u << 20)
#define TINY_PUSH_SAMPLES    16000u

// Silero VAD, embedded so a language pack is the only file a user needs.
__asm__(".section __DATA,__const\n"
        ".globl _hex_tiny_vad\n.globl _hex_tiny_vad_end\n.p2align 4\n"
        "_hex_tiny_vad:\n.incbin \"silero_vad.onnx\"\n_hex_tiny_vad_end:\n.byte 0\n.text\n");
extern const uint8_t hex_tiny_vad[];
extern const uint8_t hex_tiny_vad_end[];

typedef struct { char *p; size_t len, cap; } Buf;
typedef struct { size_t off, len; int64_t t0, t1; } Row;
typedef struct { Row *p; size_t len, cap; } Rows;
typedef struct { Buf text; Rows words; } Transcript;

struct HexTiny {
    tinyasr_models  *models;
    tinyasr_session *session;
    char            *terms;
    Transcript       done;     // final words
    Buf              shown;    // stream text: final words plus the current partial
    Rows             segments;
    bool             streaming;
    char             err[256];
};

static bool buf_put(Buf *b, const char *s, size_t n) {
    if (n > SIZE_MAX / 2 - b->len - 1) return false;
    size_t need = b->len + n + 1;
    if (need > b->cap) {
        size_t cap = need * 2;
        char *p = (char *)realloc(b->p, cap);
        if (!p) return false;
        b->p = p;
        b->cap = cap;
    }
    if (n > 0) memcpy(b->p + b->len, s, n);
    b->len += n;
    b->p[b->len] = '\0';
    return true;
}

static bool rows_put(Rows *r, Row row) {
    if (r->len == r->cap) {
        size_t cap = r->cap ? r->cap * 2 : 64;
        Row *p = (Row *)realloc(r->p, cap * sizeof(*p));
        if (!p) return false;
        r->p = p;
        r->cap = cap;
    }
    r->p[r->len++] = row;
    return true;
}

static void clear_results(HexTiny *t) {
    t->done.text.len = t->done.words.len = t->shown.len = t->segments.len = 0;
    if (t->done.text.p) t->done.text.p[0] = '\0';
    if (t->shown.p) t->shown.p[0] = '\0';
    t->err[0] = '\0';
}

static int fail(HexTiny *t, const char *why) {
    snprintf(t->err, sizeof(t->err), "TinyASR: %s", why && why[0] ? why : "unknown error");
    return -1;
}

// --- JSON: a strict reader for the exact shapes TinyASR's ffi.rs writes (no whitespace, fixed key order). ---

static bool eat(const char **p, const char *lit) {
    size_t n = strlen(lit);
    if (strncmp(*p, lit, n) != 0) return false;
    *p += n;
    return true;
}

static int hex_digit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    return -1;
}

static bool read_string(const char **p, Buf *out) {
    if (!eat(p, "\"")) return false;
    for (;;) {
        size_t run = strcspn(*p, "\"\\");
        if (run > 0 && !buf_put(out, *p, run)) return false;
        *p += run;
        if (eat(p, "\"")) return true;
        if (!eat(p, "\\")) return false;
        char c = *(*p)++;
        if (c == 'n') c = '\n';
        else if (c == 'u') {
            // Only control characters are written this way: \u00XX.
            if (!eat(p, "00")) return false;
            int hi = hex_digit((*p)[0]);
            int lo = hi < 0 ? -1 : hex_digit((*p)[1]);
            if (lo < 0) return false;
            c = (char)(hi * 16 + lo);
            *p += 2;
        } else if (c != '"' && c != '\\') return false;
        if (c != '\0' && !buf_put(out, &c, 1)) return false;
    }
}

static bool read_ms(const char **p, int64_t *ms) {
    char *end = NULL;
    double v = strtod(*p, &end);
    if (end == *p || !isfinite(v)) return false;
    *p = end;
    *ms = v > 0.0 ? (int64_t)(v * 1000.0 + 0.5) : 0;
    return true;
}

// Appends the words at *p to `text`, spacing them as written, and to `rows` when it is not NULL.
static bool read_words(const char **p, Buf *text, Rows *rows, Buf *word) {
    if (!eat(p, "[")) return false;
    if (eat(p, "]")) return true;
    do {
        Row r = {0};
        word->len = 0;
        if (!eat(p, "{\"text\":") || !read_string(p, word) || !eat(p, ",\"start\":") || !read_ms(p, &r.t0) ||
            !eat(p, ",\"end\":") || !read_ms(p, &r.t1)) return false;
        bool join = eat(p, ",\"join\":true");
        if (!eat(p, "}")) return false;
        if (word->len == 0) continue;
        if (text->len > 0 && !join && !buf_put(text, " ", 1)) return false;
        r.off = text->len;
        r.len = word->len;
        if (!buf_put(text, word->p, word->len) || (rows && !rows_put(rows, r))) return false;
    } while (eat(p, ","));
    return eat(p, "]");
}

static bool read_words_once(const char *json, Transcript *into) {
    Buf word = {0};
    bool ok = read_words(&json, &into->text, &into->words, &word) && *json == '\0';
    free(word.p);
    return ok;
}

static bool show_done(HexTiny *t) {
    t->shown.len = 0;
    return buf_put(&t->shown, t->done.text.p ? t->done.text.p : "", t->done.text.len);
}

// Applies session events: final words go to `done`; `shown` becomes `done` plus the last partial.
static bool read_events(HexTiny *t, const char *json, bool *changed) {
    const char *p = json;
    Buf word = {0};
    bool ok = eat(&p, "["), any = false;
    if (ok && !eat(&p, "]")) {
        do {
            if (eat(&p, "{\"type\":\"commit\",\"words\":")) {
                ok = read_words(&p, &t->done.text, &t->done.words, &word) && show_done(t);
                any = true;
            } else if (eat(&p, "{\"type\":\"replace\",\"words\":")) {
                t->done.text.len = t->done.words.len = 0;
                ok = read_words(&p, &t->done.text, &t->done.words, &word) && show_done(t);
                any = true;
            } else if (eat(&p, "{\"type\":\"partial\",\"open\":")) {
                ok = show_done(t) && read_words(&p, &t->shown, NULL, &word) && eat(&p, ",\"tail\":") &&
                     read_words(&p, &t->shown, NULL, &word);
                any = true;
            } else if (eat(&p, "{\"type\":\"eou\",\"at\":")) {
                int64_t skip;
                ok = read_ms(&p, &skip) && eat(&p, ",\"p\":") && read_ms(&p, &skip);
            } else {
                ok = false;
            }
            ok = ok && eat(&p, "}");
        } while (ok && eat(&p, ","));
        ok = ok && eat(&p, "]") && *p == '\0';
    }
    free(word.p);
    if (changed) *changed = any;
    return ok;
}

// TinyASR ends a recording with "..." when its end-of-turn model thinks the speaker was cut off. Releasing the
// shortcut is the end of a dictation, so close the sentence the way that script writes it instead.
static bool close_sentence(HexTiny *t) {
    Buf *b = &t->done.text;
    if (b->len < 4 || t->done.words.len == 0 || memcmp(b->p + b->len - 3, "...", 3) != 0) return true;
    b->len -= 3;
    b->p[b->len] = '\0';
    size_t lead = b->len - 1;
    while (lead > 0 && ((unsigned char)b->p[lead] & 0xC0u) == 0x80u) lead--;
    unsigned char c = (unsigned char)b->p[lead];
    // E3..E9: kana and Han. E0..E1: Thai, Khmer, Indic and other scripts without a Latin full stop.
    const char *mark = c >= 0xE3u && c <= 0xE9u ? "\xE3\x80\x82" : c == 0xE0u || c == 0xE1u ? "" : ".";
    Row *last = &t->done.words.p[t->done.words.len - 1];
    if (!buf_put(b, mark, strlen(mark))) return false;
    last->len = b->len >= last->off ? b->len - last->off : 0;
    return true;
}

// --- Model files ---

static bool ends_ci(const char *s, const char *suffix_lower) {
    size_t n = strlen(s), m = strlen(suffix_lower);
    if (n < m) return false;
    for (size_t i = 0; i < m; i++) {
        char c = s[n - m + i];
        if (c >= 'A' && c <= 'Z') c = (char)(c + ('a' - 'A'));
        if (c != suffix_lower[i]) return false;
    }
    return true;
}

bool hex_tiny_handles(const char *path) {
    return path && (ends_ci(path, ".tzf") || ends_ci(path, ".tzf.gz"));
}

// Reads a pack into memory; gzread passes uncompressed files through unchanged.
static uint8_t *read_pack(const char *path, size_t *len, const char **why) {
    gzFile f = gzopen(path, "rb");
    if (!f) { *why = "cannot open model file"; return NULL; }
    (void)gzbuffer(f, 1u << 18);
    size_t cap = (size_t)64u << 20, n = 0;
    uint8_t *buf = (uint8_t *)malloc(cap);
    *why = buf ? NULL : "out of memory";
    while (!*why) {
        if (n == cap) {
            if (cap >= TINY_MAX_MODEL_BYTES) { *why = "model file is too large"; break; }
            uint8_t *p = (uint8_t *)realloc(buf, cap * 2);
            if (!p) { *why = "out of memory"; break; }
            buf = p;
            cap *= 2;
        }
        size_t want = cap - n < (1u << 20) ? cap - n : (1u << 20);
        int got = gzread(f, buf + n, (unsigned)want);
        if (got < 0) *why = "model file is damaged";
        else if (got == 0) break;
        else n += (size_t)got;
    }
    // gzclose reports a stream that ended early.
    if (gzclose(f) != Z_OK && !*why) *why = "model file is damaged";
    if (*why) { free(buf); return NULL; }
    *len = n;
    return buf;
}

HexTiny *hex_tiny_load(const char *path, int n_threads, char *err, size_t err_cap) {
    const char *why = NULL;
    size_t len = 0;
    uint8_t *pack = read_pack(path, &len, &why);
    if (!pack) { snprintf(err, err_cap, "TinyASR: %s", why); return NULL; }
    char msg[200] = {0};
    tinyasr_models *m = tinyasr_load(pack, len, hex_tiny_vad, (size_t)(hex_tiny_vad_end - hex_tiny_vad), msg, sizeof(msg));
    free(pack);
    if (!m) { snprintf(err, err_cap, "TinyASR: %s", msg); return NULL; }
    HexTiny *t = (HexTiny *)calloc(1, sizeof(*t));
    if (!t) { tinyasr_free(m); snprintf(err, err_cap, "TinyASR: out of memory"); return NULL; }
    tinyasr_set_threads(m, n_threads > 0 ? (uint32_t)n_threads : 1u);
    t->models = m;
    return t;
}

void hex_tiny_free(HexTiny *t) {
    if (!t) return;
    tinyasr_session_free(t->session);
    tinyasr_free(t->models);
    free(t->terms);
    free(t->done.text.p);
    free(t->done.words.p);
    free(t->shown.p);
    free(t->segments.p);
    free(t);
}

uint32_t hex_tiny_n_languages(const HexTiny *t) { return tinyasr_lang_count(t->models); }

void hex_tiny_set_terms(HexTiny *t, const char *const *terms, size_t n_terms) {
    Buf b = {0};
    bool ok = true;
    for (size_t i = 0; ok && terms && i < n_terms; i++) {
        if (!terms[i] || !terms[i][0]) continue;
        ok = (b.len == 0 || buf_put(&b, ", ", 2)) && buf_put(&b, terms[i], strlen(terms[i]));
    }
    if (!ok) { free(b.p); b.p = NULL; }
    free(t->terms);
    t->terms = b.p;
}

static const char *pick_lang(const HexTiny *t, const char *lang) {
    if (!lang || !lang[0] || strcasecmp(lang, "auto") == 0) return tinyasr_lang(t->models, 0);
    return lang;
}

// TinyASR's own message for this case is a paragraph of API advice.
static int fail_lang(HexTiny *t, const char *lang, const char *msg) {
    if (!strstr(msg, "does not have the language")) return fail(t, msg);
    snprintf(t->err, sizeof(t->err), "TinyASR: this language pack does not cover \"%.15s\"", lang ? lang : "");
    return -1;
}

// --- Whole recordings ---

int hex_tiny_run(HexTiny *t, const float *pcm, size_t n, const char *lang, const atomic_bool *abort_flag) {
    hex_tiny_stream_reset(t);
    char msg[200] = {0};
    tinyasr_file *f = tinyasr_file_new(t->models, pick_lang(t, lang), 0, msg, sizeof(msg));
    if (!f) return fail_lang(t, lang, msg);
    if (t->terms) tinyasr_file_set_context(f, t->terms, NULL, NULL, 0.0f);
    int rc = 0;
    size_t at = 0;
    bool finished = false;
    while (rc == 0) {
        const char *json;
        while (rc == 0 && (json = tinyasr_file_next(f)) != NULL) {
            if (!read_words_once(json, &t->done)) rc = fail(t, "unexpected result format");
            if (abort_flag && atomic_load_explicit(abort_flag, memory_order_acquire)) rc = -2;
        }
        if (abort_flag && atomic_load_explicit(abort_flag, memory_order_acquire)) rc = -2;
        if (rc != 0 || finished) break;
        if (at < n) {
            size_t take = n - at < TINY_PUSH_SAMPLES ? n - at : TINY_PUSH_SAMPLES;
            tinyasr_file_push(f, pcm + at, take);
            at += take;
        } else {
            tinyasr_file_finish(f);
            finished = true;
        }
    }
    tinyasr_file_free(f);
    if (rc == 0 && !close_sentence(t)) rc = fail(t, "out of memory");
    if (rc != 0) t->done.text.len = t->done.words.len = 0;
    return rc;
}

// --- Live streams ---

int hex_tiny_stream_begin(HexTiny *t, const char *lang) {
    hex_tiny_stream_reset(t);
    char msg[200] = {0};
    t->session = tinyasr_session_new(t->models, pick_lang(t, lang), NULL, 0, 0, msg, sizeof(msg));
    if (!t->session) return fail_lang(t, lang, msg);
    if (t->terms) tinyasr_session_set_context(t->session, t->terms, NULL, NULL, 0.0f);
    t->streaming = true;
    return 0;
}

int hex_tiny_stream_feed(HexTiny *t, const float *pcm, size_t n, bool *changed) {
    if (!t->streaming) return fail(t, "stream is not active");
    const char *json = tinyasr_session_push(t->session, pcm, n);
    return json && read_events(t, json, changed) ? 0 : fail(t, "unexpected result format");
}

int hex_tiny_stream_finish(HexTiny *t) {
    if (!t->streaming) return fail(t, "stream is not active");
    t->streaming = false;
    const char *json = tinyasr_session_finish(t->session);
    if (!json || !read_events(t, json, NULL)) return fail(t, "unexpected result format");
    return close_sentence(t) && show_done(t) ? 0 : fail(t, "out of memory");
}

void hex_tiny_stream_reset(HexTiny *t) {
    tinyasr_session_free(t->session);
    t->session = NULL;
    t->streaming = false;
    clear_results(t);
}

bool hex_tiny_stream_active(const HexTiny *t) { return t->streaming; }

// --- Results ---

const char *hex_tiny_error(const HexTiny *t) { return t->err; }

const char *hex_tiny_text(const HexTiny *t, size_t *len) {
    const Buf *b = t->session ? &t->shown : &t->done.text;
    *len = b->len;
    return b->p ? b->p : "";
}

static bool ends_sentence(const char *s, size_t n) {
    if (n == 0) return false;
    if (s[n - 1] == '.' || s[n - 1] == '?' || s[n - 1] == '!') return true;
    return n >= 3 && (memcmp(s + n - 3, "\xE3\x80\x82", 3) == 0 || memcmp(s + n - 3, "\xEF\xBC\x9F", 3) == 0 ||
                      memcmp(s + n - 3, "\xEF\xBC\x81", 3) == 0);
}

// Groups words into sentences, built on first use after a run.
static const Rows *segments(const HexTiny *ct) {
    HexTiny *t = (HexTiny *)(uintptr_t)ct;
    if (t->segments.len > 0) return &t->segments;
    const Rows *w = &t->done.words;
    for (size_t i = 0, first = 0; i < w->len; i++) {
        const Row *last = &w->p[i];
        if (i + 1 < w->len && !ends_sentence(t->done.text.p + last->off, last->len)) continue;
        Row s = { w->p[first].off, last->off + last->len - w->p[first].off, w->p[first].t0, last->t1 };
        if (!rows_put(&t->segments, s)) break;
        first = i + 1;
    }
    return &t->segments;
}

int32_t hex_tiny_n_rows(const HexTiny *t, bool words) {
    size_t n = words ? t->done.words.len : segments(t)->len;
    return n > INT32_MAX ? INT32_MAX : (int32_t)n;
}

bool hex_tiny_row(const HexTiny *t, bool words, int32_t idx, int64_t *t0_ms, int64_t *t1_ms,
                  const char **text, size_t *len) {
    const Rows *r = words ? &t->done.words : segments(t);
    if (idx < 0 || (size_t)idx >= r->len) return false;
    const Row *row = &r->p[idx];
    *t0_ms = row->t0;
    *t1_ms = row->t1;
    *text = t->done.text.p + row->off;
    *len = row->len;
    return true;
}
