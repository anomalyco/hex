// Host for the verification probe library.
//   host replay              one JSON request per stdin line, one JSON reply per stdout line
//   host mem [CALLS [MIB]]   footprint and blood_thread_leave() check, one JSON object
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "probe.h"

// Largest request or reply in bytes. A .hexwords document may hold 8 MiB, and JSON escaping
// can turn each of its bytes into six, so 64 MiB leaves room for that and the envelope.
#define MAX_FRAME ((size_t)64 << 20)
#define START_CAP ((size_t)64 << 10)
_Static_assert(START_CAP > 0 && START_CAP <= MAX_FRAME, "bad initial buffer size");
_Static_assert(MAX_FRAME <= SIZE_MAX / 2 && MAX_FRAME <= INT32_MAX, "buffer sizes must not overflow");

#define ERR_TRAP (-100)
#define ERR_NOMEM (-101)
#define ERR_REPLY_TOO_LONG (-102)
#define ERR_REPLY_GREW (-103)

typedef struct {
    uint8_t *data;
    size_t cap;
} Buf;

static Buf line;
static Buf out;

// Makes room for `need` bytes, doubling up to MAX_FRAME. Returns 0 when that is impossible.
static int reserve(Buf *b, size_t need) {
    if (need > MAX_FRAME) return 0;
    if (need <= b->cap) return 1;
    size_t cap = b->cap ? b->cap : START_CAP;
    while (cap < need) cap = cap > MAX_FRAME / 2 ? MAX_FRAME : cap * 2;
    uint8_t *next = realloc(b->data, cap);
    if (!next) return 0;
    b->data = next;
    b->cap = cap;
    return 1;
}

static int64_t call_once(const uint8_t *req, size_t len) {
    int64_t n = hex_probe_call(req, len, out.data, out.cap);
    if (blood_last_trap_code() != 0) return ERR_TRAP;
    // Compared as 64 bits, before any narrowing to size_t.
    if (n > (int64_t)MAX_FRAME) return ERR_REPLY_TOO_LONG;
    return n;
}

// Calls the probe, growing `out` when the reply does not fit. Returns the reply length, which
// never exceeds `out.cap`, or a negative error.
static int64_t call(const uint8_t *req, size_t len) {
    int64_t n = call_once(req, len);
    if (n > 0 && (size_t)n > out.cap) {
        if (!reserve(&out, (size_t)n)) return ERR_NOMEM;
        n = call_once(req, len);
        if (n > 0 && (size_t)n > out.cap) return ERR_REPLY_GREW;
    }
    return n;
}

static int fail(const char *why) {
    fprintf(stderr, "host: %s\n", why);
    return 5;
}

static uint8_t chunk[65536];
static size_t chunk_at, chunk_len;

// Reads the next request into `line`. Returns 1 with its length, 0 at the end of input, or -1
// after printing why it cannot. Uses read(2) so a caller that waits for each reply is served.
static int next_line(size_t *out_len) {
    size_t len = 0;
    for (;;) {
        if (chunk_at == chunk_len) {
            ssize_t got = read(STDIN_FILENO, chunk, sizeof chunk);
            if (got < 0 && errno == EINTR) continue;
            if (got < 0) {
                fail("cannot read request");
                return -1;
            }
            if (got == 0) {
                *out_len = len;
                return len > 0;
            }
            chunk_at = 0;
            chunk_len = (size_t)got;
        }
        const uint8_t *from = chunk + chunk_at;
        size_t avail = chunk_len - chunk_at;
        const uint8_t *nl = memchr(from, '\n', avail);
        size_t take = nl ? (size_t)(nl - from) : avail;
        if (take > MAX_FRAME - len) {
            fail("request too long");
            return -1;
        }
        if (!reserve(&line, len + take)) {
            fail("out of memory");
            return -1;
        }
        memcpy(line.data + len, from, take);
        len += take;
        chunk_at += take;
        if (nl) {
            chunk_at++;
            *out_len = len;
            return 1;
        }
    }
}

static int replay(void) {
    if (!reserve(&line, START_CAP)) return fail("out of memory");
    for (;;) {
        size_t len = 0;
        int more = next_line(&len);
        if (more < 0) return 5;
        if (more == 0) break;
        int64_t n = call(line.data, len);
        if (n == ERR_TRAP) printf("{\"error\":\"trap %d\"}\n", (int)blood_last_trap_code());
        else if (n == ERR_REPLY_TOO_LONG) fputs("{\"error\":\"reply too long\"}\n", stdout);
        else if (n <= 0) printf("{\"error\":\"code %lld\"}\n", (long long)n);
        else {
            fputs("{\"value\":", stdout);
            if (fwrite(out.data, 1, (size_t)n, stdout) != (size_t)n) return fail("cannot write reply");
            fputs("}\n", stdout);
        }
        if (fflush(stdout) != 0 || ferror(stdout)) return fail("cannot write reply");
    }
    blood_thread_leave();
    free(line.data);
    return 0;
}
#if defined(__APPLE__)
#include <mach/mach.h>
#define METRIC "phys_footprint"

static int64_t footprint(void) {
    task_vm_info_data_t info;
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    if (task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count) != KERN_SUCCESS) {
        fputs("host: task_info failed\n", stderr);
        exit(5);
    }
    return (int64_t)info.phys_footprint;
}
#else
// Linux has no phys_footprint. Anonymous resident memory is the closest stand-in.
#define METRIC "rss_anon"

static int64_t footprint(void) {
    FILE *f = fopen("/proc/self/status", "r");
    char buf[256];
    long long kb = -1;
    if (f) {
        while (fgets(buf, sizeof buf, f)) {
            if (sscanf(buf, "RssAnon: %lld kB", &kb) == 1) break;
        }
        fclose(f);
    }
    if (kb < 0) {
        fputs("host: cannot read RssAnon\n", stderr);
        exit(5);
    }
    return (int64_t)kb * 1024;
}
#endif

static const char *const WORK[] = {
    "{\"op\":\"decode\",\"text\":\"Let's meet on Thursday at 2.30 and bring the slides.\"}",
    "{\"op\":\"decode\",\"text\":\"Send the report to alex.smith at example.com before lunch.\"}",
    "{\"op\":\"decode\",\"text\":\"We paid um two hundred fifty dollars today.\","
    "\"states\":[0,0,3,0,0,0,0,0],\"spans\":[0,0,0,1,2,2,2,0]}",
    "{\"op\":\"numbers_only\",\"text\":\"one hundred and forty two\"}",
    "{\"op\":\"windows\",\"text\":\"We paid um two hundred fifty dollars today\",\"max_tokens\":24,"
    "\"states\":[0,0,3,0,0,0,0,0],\"spans\":[0,0,0,1,2,2,2,0]}",
    "{\"op\":\"hexwords_read\",\"text\":\"{\\\"format\\\":\\\"hex.words\\\",\\\"version\\\":1,"
    "\\\"vocabulary\\\":[{\\\"term\\\":\\\"OpenCode\\\",\\\"soundsLike\\\":[\\\"open code\\\"]}]}\"}",
    "{\"op\":\"hexwords_write\",\"vocabulary\":[{\"term\":\"OpenCode\",\"sounds_like\":[\"open code\"]}],"
    "\"replacements\":[{\"heard\":\"jet hub\",\"write\":\"GitHub\"}]}",
};

static int work(long calls) {
    int errors = 0;
    for (long i = 0; i < calls; i++) {
        const char *w = WORK[i % (long)(sizeof WORK / sizeof WORK[0])];
        if (call((const uint8_t *)w, strlen(w)) <= 0) errors++;
    }
    return errors;
}

static int burst(uint64_t mib) {
    uint64_t r = hex_probe_alloc_burst(mib);
    return (r == 0 || blood_last_trap_code() != 0) ? 1 : 0;
}

static int mem(long calls, uint64_t mib) {
    int64_t base = footprint();
    int errors = work(calls);
    int64_t warm = footprint();
    for (int i = 0; i < 5; i++) errors += work(calls);
    int64_t steady = footprint();
    blood_thread_leave();
    int64_t before = footprint();
    errors += burst(mib);
    int64_t held = footprint();
    blood_thread_leave();
    int64_t after = footprint();
    // The thread must stay usable after leaving.
    errors += work(8);
    blood_thread_leave();
    printf("{\"metric\":\"%s\",\"calls\":%ld,\"burstMib\":%llu,\"errors\":%d,"
           "\"base\":%lld,\"warm\":%lld,\"steady\":%lld,\"beforeBurst\":%lld,\"held\":%lld,\"afterLeave\":%lld}\n",
           METRIC, calls, (unsigned long long)mib, errors, (long long)base, (long long)warm,
           (long long)steady, (long long)before, (long long)held, (long long)after);
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) {
        fputs("usage: host replay | host mem [CALLS [MIB]]\n", stderr);
        return 5;
    }
    if (hex_probe_abi_version() != 1 || !reserve(&out, START_CAP)) {
        fputs("host: probe library mismatch\n", stderr);
        return 5;
    }
    if (strcmp(argv[1], "replay") == 0) return replay();
    if (strcmp(argv[1], "mem") == 0) {
        long calls = argc > 2 ? strtol(argv[2], NULL, 10) : 2000;
        long mib = argc > 3 ? strtol(argv[3], NULL, 10) : 32;
        if (calls <= 0 || mib <= 0 || mib > 1024) {
            fputs("host: bad CALLS or MIB\n", stderr);
            return 5;
        }
        return mem(calls, (uint64_t)mib);
    }
    fputs("usage: host replay | host mem [CALLS [MIB]]\n", stderr);
    return 5;
}
