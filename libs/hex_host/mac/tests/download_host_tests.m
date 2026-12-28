#import "hex_host.h"
#import <CommonCrypto/CommonDigest.h>
#import <Foundation/Foundation.h>
#include <arpa/inet.h>
#include <assert.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

uint64_t hex_mac_now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000uLL + (uint64_t)ts.tv_nsec;
}
void hex_mac_sleep_ms(uint64_t ms) {
    struct timespec ts = { .tv_sec = (time_t)(ms / 1000uLL), .tv_nsec = (long)((ms % 1000uLL) * 1000000uLL) };
    nanosleep(&ts, NULL);
}
static int g_wakes = 0;
void hex_mac_wake_ui(void) { __atomic_fetch_add(&g_wakes, 1, __ATOMIC_RELAXED); }

static void sha256_hex(const uint8_t *data, size_t len, char out[65]) {
    unsigned char d[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(data, (CC_LONG)len, d);
    static const char kH[] = "0123456789abcdef";
    for (int i = 0; i < 32; i++) { out[i * 2] = kH[(d[i] >> 4) & 0xf]; out[i * 2 + 1] = kH[d[i] & 0xf]; }
    out[64] = '\0';
}

typedef struct {
    int lfd;
    uint16_t port;
    const uint8_t *body;
    size_t body_len;
    int max_reqs;
    int served;
    int range_hits;
} TinyHttp;

static void *http_thread(void *arg) {
    TinyHttp *s = (TinyHttp *)arg;
    for (int i = 0; i < s->max_reqs; i++) {
        int cfd = accept(s->lfd, NULL, NULL);
        if (cfd < 0) break;
        char req[2048];
        ssize_t n = read(cfd, req, sizeof(req) - 1);
        if (n <= 0) { close(cfd); continue; }
        req[n] = '\0';
        size_t off = 0;
        const char *rng = strstr(req, "Range: bytes=");
        if (!rng) rng = strstr(req, "range: bytes=");
        if (rng) {
            off = (size_t)strtoull(rng + 13, NULL, 10);
            s->range_hits++;
        }
        s->served++;
        char hdr[256];
        int hl = 0;
        if (off > 0 && off < s->body_len) {
            hl = snprintf(hdr, sizeof(hdr),
                          "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes %zu-%zu/%zu\r\nContent-Length: %zu\r\nConnection: close\r\n\r\n",
                          off, s->body_len - 1, s->body_len, s->body_len - off);
        } else {
            off = 0;
            hl = snprintf(hdr, sizeof(hdr),
                          "HTTP/1.1 200 OK\r\nContent-Length: %zu\r\nConnection: close\r\n\r\n",
                          s->body_len);
        }
        (void)write(cfd, hdr, (size_t)hl);
        (void)write(cfd, s->body + off, s->body_len - off);
        close(cfd);
    }
    return NULL;
}

static void start_http(TinyHttp *s, const uint8_t *body, size_t len, int max_reqs, pthread_t *th) {
    memset(s, 0, sizeof(*s));
    s->body = body; s->body_len = len; s->max_reqs = max_reqs;
    s->lfd = socket(AF_INET, SOCK_STREAM, 0);
    assert(s->lfd >= 0);
    struct sockaddr_in addr;
    memset(&addr, 0, sizeof(addr));
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    addr.sin_port = 0;
    assert(bind(s->lfd, (struct sockaddr *)&addr, sizeof(addr)) == 0);
    socklen_t alen = sizeof(addr);
    assert(getsockname(s->lfd, (struct sockaddr *)&addr, &alen) == 0);
    s->port = ntohs(addr.sin_port);
    assert(listen(s->lfd, 4) == 0);
    assert(pthread_create(th, NULL, http_thread, s) == 0);
}

static uint64_t wait_done(uint64_t job_id, char *err_buf, size_t err_cap) {
    for (int i = 0; i < 400; i++) {
        uint64_t w[5] = {0};
        uint8_t eb[256] = {0};
        uint64_t en = hex_mac_download_poll(w, 5, eb, sizeof(eb) - 1);
        if (w[1] == job_id && (w[0] == 5 || w[0] == 6 || w[0] == 7)) {
            if (err_buf && err_cap > 0) {
                size_t c = en < err_cap - 1 ? (size_t)en : err_cap - 1;
                memcpy(err_buf, eb, c); err_buf[c] = '\0';
            }
            return w[0];
        }
        hex_mac_sleep_ms(10);
    }
    assert(!"download timed out");
    return 0;
}

static void run_cmd(NSString *exe, NSArray<NSString *> *args) {
    NSTask *t = [[NSTask alloc] init];
    t.executableURL = [NSURL fileURLWithPath:exe];
    t.arguments = args;
    assert([t launchAndReturnError:nil]);
    [t waitUntilExit];
    assert(t.terminationStatus == 0);
}

int main(void) {
    @autoreleasepool {
        char tmpl[] = "/tmp/hex-dl-test-XXXXXX";
        assert(mkdtemp(tmpl) != NULL);
        NSString *dir = [NSString stringWithUTF8String:tmpl];

        const char *goodSha = "0000000000000000000000000000000000000000000000000000000000000000";
        assert(hex_mac_download_start(1, 0, 0, (const uint8_t *)"https://example.com/a", 21,
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"../x.gguf", 9,
                                      10, (const uint8_t *)goodSha, 64, NULL, 0) == 0);
        assert(hex_mac_download_start(1, 0, 0, (const uint8_t *)"http://example.com/a", 20,
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"x.gguf", 6,
                                      10, (const uint8_t *)goodSha, 64, NULL, 0) == 0);
        assert(hex_mac_download_start(1, 0, 0, (const uint8_t *)"https://example.com/a", 21,
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"x.gguf", 6,
                                      10, (const uint8_t *)"ABCD", 4, NULL, 0) == 0);

        uint8_t gguf[1024];
        memset(gguf, 0x5a, sizeof(gguf));
        memcpy(gguf, "GGUF", 4);
        char sha[65];
        sha256_hex(gguf, sizeof(gguf), sha);
        NSString *partial = [dir stringByAppendingPathComponent:@"tiny.gguf.partial"];
        [[NSData dataWithBytes:gguf length:300] writeToFile:partial atomically:YES];

        TinyHttp srv; pthread_t th;
        start_http(&srv, gguf, sizeof(gguf), 2, &th);
        char url[128];
        snprintf(url, sizeof(url), "http://127.0.0.1:%u/tiny.gguf", srv.port);

        assert(hex_mac_download_start(2, 0, 0, (const uint8_t *)url, strlen(url),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"tiny.gguf", 9,
                                      sizeof(gguf), (const uint8_t *)sha, 64, (const uint8_t *)"hex/test", 8) == 1);
        assert(wait_done(2, NULL, 0) == 5);
        assert(srv.served == 1 && srv.range_hits == 1);
        NSString *dest = [dir stringByAppendingPathComponent:@"tiny.gguf"];
        assert([[NSData dataWithContentsOfFile:dest] isEqualToData:[NSData dataWithBytes:gguf length:sizeof(gguf)]]);
        assert(![[NSFileManager defaultManager] fileExistsAtPath:partial]);
        NSData *recData = [NSData dataWithContentsOfFile:[dest stringByAppendingString:@".verified.json"]];
        assert(recData != nil);
        NSDictionary *rec = [NSJSONSerialization JSONObjectWithData:recData options:0 error:nil];
        assert([rec[@"bytes"] unsignedLongLongValue] == sizeof(gguf));
        assert([rec[@"sha256"] isEqualToString:[NSString stringWithUTF8String:sha]]);

        assert(hex_mac_download_start(3, 0, 0, (const uint8_t *)url, strlen(url),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"tiny.gguf", 9,
                                      sizeof(gguf), (const uint8_t *)sha, 64, NULL, 0) == 1);
        assert(wait_done(3, NULL, 0) == 5);
        assert(srv.served == 1);

        assert(hex_mac_download_start(4, 0, 0, (const uint8_t *)url, strlen(url),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"bad.gguf", 8,
                                      sizeof(gguf), (const uint8_t *)goodSha, 64, NULL, 0) == 1);
        char err[256] = {0};
        assert(wait_done(4, err, sizeof(err)) == 7);
        assert(strstr(err, "Checksum") != NULL);
        assert(![[NSFileManager defaultManager] fileExistsAtPath:[dir stringByAppendingPathComponent:@"bad.gguf.partial"]]);
        close(srv.lfd);
        pthread_join(th, NULL);

        // Legacy GGML Whisper .bin requires "lmgg" magic and rejects "GGUF" (and vice versa).
        uint8_t ggml[128];
        memset(ggml, 0x3c, sizeof(ggml));
        memcpy(ggml, "lmgg", 4);
        char bsha[65];
        sha256_hex(ggml, sizeof(ggml), bsha);
        TinyHttp bsrv; pthread_t bth;
        start_http(&bsrv, ggml, sizeof(ggml), 2, &bth);
        char burl[128];
        snprintf(burl, sizeof(burl), "http://127.0.0.1:%u/ggml-model-q5_0.bin", bsrv.port);
        assert(hex_mac_download_start(20, 0, 0, (const uint8_t *)burl, strlen(burl),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"kb-whisper-medium-q5_0.bin", 26,
                                      sizeof(ggml), (const uint8_t *)bsha, 64, NULL, 0) == 1);
        assert(wait_done(20, NULL, 0) == 5);
        assert(hex_mac_download_start(21, 0, 0, (const uint8_t *)burl, strlen(burl),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"wrong.gguf", 10,
                                      sizeof(ggml), (const uint8_t *)bsha, 64, NULL, 0) == 1);
        char berr[256] = {0};
        assert(wait_done(21, berr, sizeof(berr)) == 7);
        assert(strstr(berr, "GGUF") != NULL);
        close(bsrv.lfd);
        pthread_join(bth, NULL);

        // Already-installed .bin without a receipt re-verifies against "lmgg".
        NSString *binDest = [dir stringByAppendingPathComponent:@"kb-whisper-medium-q5_0.bin"];
        [[NSFileManager defaultManager] removeItemAtPath:[binDest stringByAppendingString:@".verified.json"] error:nil];
        assert(hex_mac_download_start(22, 0, 0, (const uint8_t *)burl, strlen(burl),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"kb-whisper-medium-q5_0.bin", 26,
                                      sizeof(ggml), (const uint8_t *)bsha, 64, NULL, 0) == 1);
        assert(wait_done(22, NULL, 0) == 5);

        int lfd = open([dir stringByAppendingPathComponent:@".download.lock"].fileSystemRepresentation, O_CREAT | O_RDWR, 0644);
        assert(lfd >= 0 && flock(lfd, LOCK_EX | LOCK_NB) == 0);
        assert(hex_mac_download_start(5, 0, 0, (const uint8_t *)url, strlen(url),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"wait.gguf", 9,
                                      sizeof(gguf), (const uint8_t *)sha, 64, NULL, 0) == 1);
        bool sawWait = false;
        for (int i = 0; i < 50; i++) {
            uint64_t w[5] = {0};
            hex_mac_download_poll(w, 5, NULL, 0);
            if (w[1] == 5 && w[0] == 1) { sawWait = true; break; }
            hex_mac_sleep_ms(10);
        }
        assert(sawWait);
        hex_mac_download_cancel();
        assert(wait_done(5, NULL, 0) == 6);
        close(lfd);

        NSString *srcRoot = [dir stringByAppendingPathComponent:@"zsrc"];
        NSString *cDir = [srcRoot stringByAppendingPathComponent:@"cleanup-v3"];
        assert([[NSFileManager defaultManager] createDirectoryAtPath:cDir withIntermediateDirectories:YES attributes:nil error:nil]);
        assert([@"{\"v\":1}" writeToFile:[cDir stringByAppendingPathComponent:@"runtime.json"] atomically:YES encoding:NSUTF8StringEncoding error:nil]);
        assert([@"{}" writeToFile:[cDir stringByAppendingPathComponent:@"tokenizer.json"] atomically:YES encoding:NSUTF8StringEncoding error:nil]);
        NSString *goodZip = [dir stringByAppendingPathComponent:@"good.zip"];
        run_cmd(@"/usr/bin/ditto", @[ @"-c", @"-k", @"--keepParent", cDir, goodZip ]);
        NSData *gz = [NSData dataWithContentsOfFile:goodZip];
        char zsha[65];
        sha256_hex((const uint8_t *)gz.bytes, gz.length, zsha);

        NSString *oldDir = [dir stringByAppendingPathComponent:@"cleanup-v3"];
        assert([[NSFileManager defaultManager] createDirectoryAtPath:oldDir withIntermediateDirectories:YES attributes:nil error:nil]);
        assert([@"old" writeToFile:[oldDir stringByAppendingPathComponent:@"stale.txt"] atomically:YES encoding:NSUTF8StringEncoding error:nil]);

        start_http(&srv, (const uint8_t *)gz.bytes, gz.length, 1, &th);
        snprintf(url, sizeof(url), "http://127.0.0.1:%u/c.zip", srv.port);
        assert(hex_mac_download_start(6, 2, 1, (const uint8_t *)url, strlen(url),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"HexCleanupTagger-3-macos.zip", 28,
                                      gz.length, (const uint8_t *)zsha, 64, NULL, 0) == 1);
        assert(wait_done(6, NULL, 0) == 5);
        close(srv.lfd);
        pthread_join(th, NULL);
        NSString *pin = [NSString stringWithContentsOfFile:[oldDir stringByAppendingPathComponent:@".pin"] encoding:NSUTF8StringEncoding error:nil];
        assert([pin isEqualToString:[NSString stringWithUTF8String:zsha]]);
        assert(![[NSFileManager defaultManager] fileExistsAtPath:[oldDir stringByAppendingPathComponent:@"stale.txt"]]);

        assert(symlink("/etc/hosts", [cDir stringByAppendingPathComponent:@"evil"].fileSystemRepresentation) == 0);
        NSString *badZip = [dir stringByAppendingPathComponent:@"bad.zip"];
        run_cmd(@"/usr/bin/ditto", @[ @"-c", @"-k", @"--keepParent", cDir, badZip ]);
        NSData *bz = [NSData dataWithContentsOfFile:badZip];
        char bzsha[65];
        sha256_hex((const uint8_t *)bz.bytes, bz.length, bzsha);
        start_http(&srv, (const uint8_t *)bz.bytes, bz.length, 1, &th);
        snprintf(url, sizeof(url), "http://127.0.0.1:%u/b.zip", srv.port);
        assert(hex_mac_download_start(7, 2, 1, (const uint8_t *)url, strlen(url),
                                      (const uint8_t *)tmpl, strlen(tmpl), (const uint8_t *)"HexCleanupTagger-3-macos.zip", 28,
                                      bz.length, (const uint8_t *)bzsha, 64, NULL, 0) == 1);
        assert(wait_done(7, err, sizeof(err)) == 7);
        assert(strstr(err, "safety") != NULL);
        close(srv.lfd);
        pthread_join(th, NULL);
        NSString *pin2 = [NSString stringWithContentsOfFile:[oldDir stringByAppendingPathComponent:@".pin"] encoding:NSUTF8StringEncoding error:nil];
        assert([pin2 isEqualToString:[NSString stringWithUTF8String:zsha]]);

        [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
        printf("ok: 5 download native host cases (ASan + UBSan, wakes=%d)\n", g_wakes);
    }
    return 0;
}
