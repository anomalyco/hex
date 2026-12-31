#import "hex_host.h"
#import <CommonCrypto/CommonDigest.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <unistd.h>

enum {
    HEX_DL_IDLE = 0, HEX_DL_WAITING_LOCK = 1, HEX_DL_DOWNLOADING = 2,
    HEX_DL_VERIFYING = 3, HEX_DL_INSTALLING = 4, HEX_DL_DONE = 5,
    HEX_DL_CANCELLED = 6, HEX_DL_FAILED = 7,
};
enum { HEX_DL_KIND_GGUF = 0, HEX_DL_KIND_CLEANUP_ZIP = 1 };

static const uint64_t kCleanupMaxEntries = 64uLL;
static const uint64_t kCleanupMaxBytes   = 64uLL * 1024uLL * 1024uLL;
static const uint64_t kWakeMinIntervalNs = 50000000uLL;

static pthread_mutex_t g_dl_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_dl_gen = 0, g_dl_state = HEX_DL_IDLE, g_dl_job_id = 0, g_dl_slot = 0;
static uint64_t g_dl_done_bytes = 0, g_dl_total_bytes = 0, g_dl_last_wake_ns = 0;
static char g_dl_err[256];
static bool g_dl_cancel_req = false;
static __strong NSURLSessionDataTask *g_dl_task = nil;

static dispatch_queue_t dl_queue(void) {
    static dispatch_queue_t q = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t a = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        q = dispatch_queue_create("anomaly.hex.model-download", a);
    });
    return q;
}

static bool dl_is_cancelled(uint64_t gen) {
    pthread_mutex_lock(&g_dl_mu);
    bool c = g_dl_cancel_req || (g_dl_gen != gen);
    pthread_mutex_unlock(&g_dl_mu);
    return c;
}

static void copy_err(char *dst, size_t cap, const char *msg) {
    uint64_t n = hex_utf8_safe_prefix(msg, strlen(msg), cap - 1);
    memcpy(dst, msg, (size_t)n);
    dst[n] = '\0';
}

static void dl_set_state(uint64_t gen, uint64_t st, uint64_t done_b, uint64_t total_b, const char *err, bool force_wake) {
    bool wake = false;
    uint64_t now = hex_mac_now_ns();
    pthread_mutex_lock(&g_dl_mu);
    if (g_dl_gen == gen) {
        bool changed = (g_dl_state != st);
        g_dl_state = st;
        g_dl_done_bytes = done_b;
        g_dl_total_bytes = total_b;
        if (err) copy_err(g_dl_err, sizeof(g_dl_err), err);
        else if (st != HEX_DL_FAILED) g_dl_err[0] = '\0';
        if (force_wake || changed || g_dl_last_wake_ns == 0 ||
            (now >= g_dl_last_wake_ns && (now - g_dl_last_wake_ns) >= kWakeMinIntervalNs)) {
            g_dl_last_wake_ns = now;
            wake = true;
        }
    }
    pthread_mutex_unlock(&g_dl_mu);
    if (wake) hex_mac_wake_ui();
}

static bool dl_url_allowed(NSURL *url) {
    if (!url || !url.host || url.host.length == 0 || url.user.length > 0 || url.password.length > 0) return false;
    NSString *scheme = url.scheme.lowercaseString;
    if ([scheme isEqualToString:@"https"]) return true;
#ifdef HEX_TEST_ALLOW_LOOPBACK_HTTP
    if ([scheme isEqualToString:@"http"] &&
        ([url.host isEqualToString:@"127.0.0.1"] || [url.host isEqualToString:@"localhost"])) return true;
#endif
    return false;
}

static bool dl_is_safe_leaf(const char *s, size_t len) {
    if (!s || len == 0 || len > 200) return false;
    if ((len == 1 && s[0] == '.') || (len == 2 && s[0] == '.' && s[1] == '.')) return false;
    for (size_t i = 0; i < len; i++) {
        unsigned char c = (unsigned char)s[i];
        if (c == '/' || c == '\\' || c < 0x20 || c == 0x7f) return false;
    }
    return true;
}

static bool dl_is_hex64(const char *s, size_t len) {
    if (!s || len != 64) return false;
    for (size_t i = 0; i < 64; i++) {
        char c = s[i];
        if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'))) return false;
    }
    return true;
}

static bool write_all_fd(int fd, const uint8_t *buf, size_t len) {
    size_t off = 0;
    while (off < len) {
        ssize_t w = write(fd, buf + off, len - off);
        if (w < 0) { if (errno == EINTR) continue; return false; }
        if (w == 0) return false;
        off += (size_t)w;
    }
    return true;
}

static void fsync_dir_path(const char *dir) {
    int dfd = open(dir, O_RDONLY | O_DIRECTORY);
    if (dfd >= 0) { (void)fsync(dfd); close(dfd); }
}

static bool name_is_legacy_bin(const char *name) {
    if (!name) return false;
    size_t n = strlen(name);
    if (n < 4) return false;
    const char *s = name + n - 4;
    return s[0] == '.' && (s[1] == 'b' || s[1] == 'B') &&
           (s[2] == 'i' || s[2] == 'I') && (s[3] == 'n' || s[3] == 'N');
}

// First four bytes a finished download must have; NULL when the SHA-256 pin alone decides (TinyASR .tzf.gz packs).
static const char *model_magic(const char *name) {
    size_t n = name ? strlen(name) : 0;
    if (n > 7 && strcasecmp(name + n - 7, ".tzf.gz") == 0) return NULL;
    return name_is_legacy_bin(name) ? "lmgg" : "GGUF";
}

static bool sha256_file_matches(const char *path, uint64_t expected_bytes, const char *expected_hex,
                                uint64_t gen, const char *expected_magic, char *err_buf, size_t err_cap) {
    int fd = open(path, O_RDONLY | O_NOFOLLOW);
    if (fd < 0) { snprintf(err_buf, err_cap, "Could not open downloaded file"); return false; }
    struct stat st;
    if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode)) {
        close(fd); snprintf(err_buf, err_cap, "Downloaded path is not a regular file"); return false;
    }
    if ((uint64_t)st.st_size != expected_bytes) {
        close(fd);
        snprintf(err_buf, err_cap, "Size mismatch (got %llu, expected %llu)",
                 (unsigned long long)st.st_size, (unsigned long long)expected_bytes);
        return false;
    }
    const size_t chunk = 1024 * 1024;
    uint8_t *buf = (uint8_t *)malloc(chunk);
    if (!buf) { close(fd); snprintf(err_buf, err_cap, "Out of memory during verification"); return false; }
    CC_SHA256_CTX ctx;
    CC_SHA256_Init(&ctx);
    uint64_t seen = 0;
    bool ok = true;
    for (;;) {
        if (dl_is_cancelled(gen)) { ok = false; err_buf[0] = '\0'; break; }
        ssize_t n = read(fd, buf, chunk);
        if (n < 0) { if (errno == EINTR) continue; ok = false; snprintf(err_buf, err_cap, "Read error while verifying"); break; }
        if (n == 0) break;
        if (seen == 0 && expected_magic && (n < 4 || memcmp(buf, expected_magic, 4) != 0)) {
            ok = false;
            snprintf(err_buf, err_cap, strcmp(expected_magic, "lmgg") == 0
                     ? "Downloaded file is not a valid GGML model"
                     : "Downloaded file is not a valid GGUF model");
            break;
        }
        CC_SHA256_Update(&ctx, buf, (CC_LONG)n);
        seen += (uint64_t)n;
        dl_set_state(gen, HEX_DL_VERIFYING, seen, expected_bytes, NULL, false);
    }
    free(buf);
    close(fd);
    if (!ok) return false;
    if (seen != expected_bytes) { snprintf(err_buf, err_cap, "Unexpected end of file while verifying"); return false; }
    unsigned char digest[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256_Final(digest, &ctx);
    static const char kHex[] = "0123456789abcdef";
    char hex[64];
    for (int i = 0; i < CC_SHA256_DIGEST_LENGTH; i++) {
        hex[i * 2] = kHex[(digest[i] >> 4) & 0xf];
        hex[i * 2 + 1] = kHex[digest[i] & 0xf];
    }
    if (timingsafe_bcmp(hex, expected_hex, 64) != 0) {
        snprintf(err_buf, err_cap, "Checksum mismatch — please retry");
        return false;
    }
    return true;
}

static uint64_t stat_mtime_ns(const struct stat *st) {
    if (st->st_mtimespec.tv_sec < 0) return 0;
    return (uint64_t)st->st_mtimespec.tv_sec * 1000000000uLL + (uint64_t)st->st_mtimespec.tv_nsec;
}

static bool gguf_receipt_matches(const char *dest, uint64_t expected_bytes, const char *expected_hex) {
    struct stat st;
    if (stat(dest, &st) != 0 || !S_ISREG(st.st_mode) || (uint64_t)st.st_size != expected_bytes) return false;
    NSData *data = [NSData dataWithContentsOfFile:[NSString stringWithFormat:@"%s.verified.json", dest]];
    if (!data || data.length > 4096) return false;
    id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    if (![obj isKindOfClass:[NSDictionary class]]) return false;
    NSDictionary *d = (NSDictionary *)obj;
    NSNumber *b = d[@"bytes"], *mod = d[@"modified_ns"];
    NSString *sha = d[@"sha256"];
    return [b isKindOfClass:[NSNumber class]] && [sha isKindOfClass:[NSString class]] &&
           [mod isKindOfClass:[NSNumber class]] &&
           b.unsignedLongLongValue == expected_bytes &&
           [sha isEqualToString:[NSString stringWithUTF8String:expected_hex]] &&
           mod.unsignedLongLongValue == stat_mtime_ns(&st);
}

static bool write_gguf_receipt(const char *dest, uint64_t expected_bytes, const char *expected_hex) {
    struct stat st;
    if (stat(dest, &st) != 0) return false;
    char body[256];
    int blen = snprintf(body, sizeof(body), "{\"bytes\":%llu,\"sha256\":\"%s\",\"modified_ns\":%llu}",
                        (unsigned long long)expected_bytes, expected_hex, (unsigned long long)stat_mtime_ns(&st));
    if (blen <= 0 || (size_t)blen >= sizeof(body)) return false;
    NSString *rp = [NSString stringWithFormat:@"%s.verified.json", dest];
    NSString *tmp = [NSString stringWithFormat:@"%s.verified.json.tmp.%d.%llu",
                     dest, (int)getpid(), (unsigned long long)arc4random()];
    int fd = open(tmp.fileSystemRepresentation, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0644);
    if (fd < 0) return false;
    bool ok = write_all_fd(fd, (const uint8_t *)body, (size_t)blen) && fsync(fd) == 0;
    close(fd);
    if (!ok || rename(tmp.fileSystemRepresentation, rp.fileSystemRepresentation) != 0) {
        unlink(tmp.fileSystemRepresentation);
        return false;
    }
    return true;
}

static bool cleanup_pin_matches(const char *models_dir, const char *expected_hex) {
    NSString *root = [NSString stringWithFormat:@"%s/cleanup-v3", models_dir];
    struct stat st;
    if (stat([root stringByAppendingPathComponent:@"runtime.json"].fileSystemRepresentation, &st) != 0 ||
        !S_ISREG(st.st_mode)) return false;
    NSString *got = [NSString stringWithContentsOfFile:[root stringByAppendingPathComponent:@".pin"]
                                              encoding:NSUTF8StringEncoding error:nil];
    return got != nil && [got isEqualToString:[NSString stringWithUTF8String:expected_hex]];
}

static bool audit_extracted_tree(const char *path, int depth, uint64_t *entries, uint64_t *bytes) {
    if (depth > 16) return false;
    struct stat st;
    if (lstat(path, &st) != 0 || ++(*entries) > kCleanupMaxEntries) return false;
    if (S_ISREG(st.st_mode)) {
        if (st.st_size < 0 || (uint64_t)st.st_size > kCleanupMaxBytes - *bytes) return false;
        *bytes += (uint64_t)st.st_size;
        return true;
    }
    if (!S_ISDIR(st.st_mode)) return false;
    DIR *d = opendir(path);
    if (!d) return false;
    bool ok = true;
    struct dirent *ent;
    while ((ent = readdir(d)) != NULL) {
        if (strcmp(ent->d_name, ".") == 0 || strcmp(ent->d_name, "..") == 0) continue;
        char child[PATH_MAX];
        int n = snprintf(child, sizeof(child), "%s/%s", path, ent->d_name);
        if (n <= 0 || (size_t)n >= sizeof(child) || !audit_extracted_tree(child, depth + 1, entries, bytes)) {
            ok = false; break;
        }
    }
    closedir(d);
    return ok;
}

@interface HexDlDelegate : NSObject <NSURLSessionDataDelegate> {
@public
    uint64_t gen, expectedBytes, offset;
    NSString *partialPath;
    int fd;
    BOOL failed, rangeRejected;
    char err[256];
    dispatch_semaphore_t doneSem;
}
@end

@implementation HexDlDelegate
- (void)closeFd {
    if (fd >= 0) { (void)fsync(fd); close(fd); fd = -1; }
}
- (void)failWith:(const char *)msg {
    if (!failed) { failed = YES; copy_err(err, sizeof(err), msg); }
}
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest * _Nullable))completionHandler {
    (void)session; (void)response;
    if (!dl_url_allowed(request.URL)) {
        [self failWith:"Refused redirect to non-HTTPS URL"];
        [task cancel]; completionHandler(nil); return;
    }
    NSMutableURLRequest *next = [request mutableCopy];
    if (offset > 0 && ![next valueForHTTPHeaderField:@"Range"]) {
        [next setValue:[NSString stringWithFormat:@"bytes=%llu-", (unsigned long long)offset] forHTTPHeaderField:@"Range"];
    }
    completionHandler(next);
}
- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)dataTask
didReceiveResponse:(NSURLResponse *)response
 completionHandler:(void (^)(NSURLSessionResponseDisposition))completionHandler {
    (void)session;
    if (![response isKindOfClass:[NSHTTPURLResponse class]]) {
        [self failWith:"Unexpected non-HTTP response"];
        [dataTask cancel]; completionHandler(NSURLSessionResponseCancel); return;
    }
    NSHTTPURLResponse *http = (NSHTTPURLResponse *)response;
    NSInteger code = http.statusCode;
    if (offset > 0 && code == 206) {
        NSString *cr = [http valueForHTTPHeaderField:@"Content-Range"] ?: @"";
        if (![cr hasPrefix:[NSString stringWithFormat:@"bytes %llu-", (unsigned long long)offset]]) {
            rangeRejected = YES; [dataTask cancel]; completionHandler(NSURLSessionResponseCancel); return;
        }
        fd = open(partialPath.fileSystemRepresentation, O_WRONLY | O_APPEND | O_NOFOLLOW);
    } else if (code == 200) {
        offset = 0;
        fd = open(partialPath.fileSystemRepresentation, O_WRONLY | O_CREAT | O_TRUNC | O_NOFOLLOW, 0644);
    } else if (offset > 0 && code == 416) {
        rangeRejected = YES; [dataTask cancel]; completionHandler(NSURLSessionResponseCancel); return;
    } else {
        char msg[128]; snprintf(msg, sizeof(msg), "Download failed (HTTP %ld)", (long)code);
        [self failWith:msg]; [dataTask cancel]; completionHandler(NSURLSessionResponseCancel); return;
    }
    if (fd < 0) {
        [self failWith:"Could not open partial download file"];
        [dataTask cancel]; completionHandler(NSURLSessionResponseCancel); return;
    }
    dl_set_state(gen, HEX_DL_DOWNLOADING, offset, expectedBytes, NULL, true);
    completionHandler(NSURLSessionResponseAllow);
}
- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)dataTask didReceiveData:(NSData *)data {
    (void)session;
    if (dl_is_cancelled(gen) || fd < 0 || failed) { [dataTask cancel]; return; }
    uint64_t len = (uint64_t)data.length;
    if (len > expectedBytes - offset) { [self failWith:"Download exceeded expected file size"]; [dataTask cancel]; return; }
    if (len > 0 && !write_all_fd(fd, (const uint8_t *)data.bytes, (size_t)len)) {
        [self failWith:"Disk write failed while downloading"]; [dataTask cancel]; return;
    }
    offset += len;
    dl_set_state(gen, HEX_DL_DOWNLOADING, offset, expectedBytes, NULL, false);
}
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task didCompleteWithError:(NSError *)error {
    (void)session; (void)task;
    [self closeFd];
    if (error && !failed && !rangeRejected && !dl_is_cancelled(gen)) {
        [self failWith:(error.localizedDescription.UTF8String ?: "Network error")];
    }
    dispatch_semaphore_signal(doneSem);
}
@end

static bool fetch_into_partial(uint64_t gen, NSURL *url, NSString *partialPath, uint64_t expectedBytes,
                               NSString *ua, uint64_t resumeOffset, char *errBuf, size_t errCap, bool *outRangeRej) {
    *outRangeRej = false;
    NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
    cfg.requestCachePolicy = NSURLRequestReloadIgnoringLocalCacheData;
    cfg.URLCache = nil;
    cfg.timeoutIntervalForRequest = 60.0;
    cfg.timeoutIntervalForResource = 3600.0;

    HexDlDelegate *del = [[HexDlDelegate alloc] init];
    del->gen = gen; del->expectedBytes = expectedBytes; del->offset = resumeOffset;
    del->partialPath = partialPath; del->fd = -1; del->doneSem = dispatch_semaphore_create(0);

    NSOperationQueue *opQ = [[NSOperationQueue alloc] init];
    opQ.maxConcurrentOperationCount = 1;
    NSURLSession *session = [NSURLSession sessionWithConfiguration:cfg delegate:del delegateQueue:opQ];

    NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:url];
    req.HTTPMethod = @"GET";
    if (ua.length > 0) [req setValue:ua forHTTPHeaderField:@"User-Agent"];
    if (resumeOffset > 0) {
        [req setValue:[NSString stringWithFormat:@"bytes=%llu-", (unsigned long long)resumeOffset] forHTTPHeaderField:@"Range"];
    }
    NSURLSessionDataTask *task = [session dataTaskWithRequest:req];
    pthread_mutex_lock(&g_dl_mu);
    if (g_dl_gen != gen || g_dl_cancel_req) {
        pthread_mutex_unlock(&g_dl_mu);
        [session invalidateAndCancel];
        return false;
    }
    g_dl_task = task;
    pthread_mutex_unlock(&g_dl_mu);

    [task resume];
    dispatch_semaphore_wait(del->doneSem, DISPATCH_TIME_FOREVER);

    pthread_mutex_lock(&g_dl_mu);
    if (g_dl_task == task) g_dl_task = nil;
    pthread_mutex_unlock(&g_dl_mu);
    [session finishTasksAndInvalidate];

    if (dl_is_cancelled(gen)) return false;
    if (del->rangeRejected) { *outRangeRej = true; return false; }
    if (del->failed) { snprintf(errBuf, errCap, "%s", del->err); return false; }
    return true;
}

static bool install_cleanup_zip(const char *modelsDir, const char *partial, const char *shaHex,
                                char *errBuf, size_t errCap) {
    NSFileManager *fm = [NSFileManager defaultManager];
    NSString *staging = [NSString stringWithFormat:@"%s/.HexCleanupTagger-3-macos.unpacking", modelsDir];
    [fm removeItemAtPath:staging error:nil];
    if (![fm createDirectoryAtPath:staging withIntermediateDirectories:YES attributes:nil error:nil]) {
        snprintf(errBuf, errCap, "Could not create cleanup staging directory");
        return false;
    }
    bool ok = false;
    @try {
        NSTask *task = [[NSTask alloc] init];
        task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/ditto"];
        task.arguments = @[ @"-x", @"-k", @"--", [NSString stringWithUTF8String:partial], staging ];
        task.standardInput = [NSFileHandle fileHandleWithNullDevice];
        task.standardOutput = [NSFileHandle fileHandleWithNullDevice];
        task.standardError = [NSFileHandle fileHandleWithNullDevice];
        if (![task launchAndReturnError:nil]) { snprintf(errBuf, errCap, "Could not launch archive extractor"); goto done; }
        [task waitUntilExit];
        if (task.terminationStatus != 0) { snprintf(errBuf, errCap, "Could not unpack cleanup archive"); goto done; }

        NSArray<NSString *> *top = [fm contentsOfDirectoryAtPath:staging error:nil];
        if (!top || top.count != 1 || ![top[0] isEqualToString:@"cleanup-v3"]) {
            snprintf(errBuf, errCap, "Unexpected cleanup archive layout"); goto done;
        }
        NSString *extracted = [staging stringByAppendingPathComponent:@"cleanup-v3"];
        uint64_t entries = 0, bytes = 0;
        if (!audit_extracted_tree(extracted.fileSystemRepresentation, 0, &entries, &bytes)) {
            snprintf(errBuf, errCap, "Cleanup archive failed safety check"); goto done;
        }
        struct stat st;
        if (stat([extracted stringByAppendingPathComponent:@"runtime.json"].fileSystemRepresentation, &st) != 0 || !S_ISREG(st.st_mode) ||
            stat([extracted stringByAppendingPathComponent:@"tokenizer.json"].fileSystemRepresentation, &st) != 0 || !S_ISREG(st.st_mode)) {
            snprintf(errBuf, errCap, "Cleanup archive missing required files"); goto done;
        }
        int pfd = open([extracted stringByAppendingPathComponent:@".pin"].fileSystemRepresentation,
                       O_WRONLY | O_CREAT | O_TRUNC | O_NOFOLLOW, 0644);
        bool pinOk = (pfd >= 0) && write_all_fd(pfd, (const uint8_t *)shaHex, 64) && fsync(pfd) == 0;
        if (pfd >= 0) close(pfd);
        if (!pinOk) { snprintf(errBuf, errCap, "Could not write cleanup pin"); goto done; }

        NSString *target = [NSString stringWithFormat:@"%s/cleanup-v3", modelsDir];
        struct stat tst;
        if (lstat(target.fileSystemRepresentation, &tst) == 0 && S_ISDIR(tst.st_mode)) {
            if (renamex_np(extracted.fileSystemRepresentation, target.fileSystemRepresentation, RENAME_SWAP) != 0) {
                snprintf(errBuf, errCap, "Could not swap cleanup model folder"); goto done;
            }
        } else {
            if (lstat(target.fileSystemRepresentation, &tst) == 0) unlink(target.fileSystemRepresentation);
            if (rename(extracted.fileSystemRepresentation, target.fileSystemRepresentation) != 0) {
                snprintf(errBuf, errCap, "Could not install cleanup model folder"); goto done;
            }
        }
        fsync_dir_path(modelsDir);
        ok = true;
    } @catch (NSException *ex) {
        (void)ex;
        snprintf(errBuf, errCap, "Archive extraction error");
    }
done:
    [fm removeItemAtPath:staging error:nil];
    return ok;
}

static bool already_installed(uint64_t kind, uint64_t gen, const char *dirCs, const char *destCs,
                              uint64_t expectedBytes, const char *shaCs) {
    if (kind == HEX_DL_KIND_CLEANUP_ZIP) return cleanup_pin_matches(dirCs, shaCs);
    if (gguf_receipt_matches(destCs, expectedBytes, shaCs)) return true;
    struct stat dst;
    if (stat(destCs, &dst) == 0 && S_ISREG(dst.st_mode) && (uint64_t)dst.st_size == expectedBytes) {
        char vErr[256] = {0};
        const char *magic = model_magic(destCs);
        if (sha256_file_matches(destCs, expectedBytes, shaCs, gen, magic, vErr, sizeof(vErr))) {
            (void)write_gguf_receipt(destCs, expectedBytes, shaCs);
            return true;
        }
    }
    return false;
}

static void run_download_job(uint64_t gen, uint64_t kind, NSString *urlStr, NSString *dirStr,
                             NSString *nameStr, uint64_t expectedBytes, NSString *shaStr, NSString *uaStr) {
    @autoreleasepool {
        char err[256] = {0};
        NSURL *url = [NSURL URLWithString:urlStr];
        if (!dl_url_allowed(url)) { dl_set_state(gen, HEX_DL_FAILED, 0, expectedBytes, "Invalid download URL", true); return; }
        NSFileManager *fm = [NSFileManager defaultManager];
        if (![fm createDirectoryAtPath:dirStr withIntermediateDirectories:YES attributes:nil error:nil]) {
            dl_set_state(gen, HEX_DL_FAILED, 0, expectedBytes, "Could not create models folder", true); return;
        }
        NSString *lockName = (kind == HEX_DL_KIND_CLEANUP_ZIP) ? @".cleanup-v3.install.lock" : @".download.lock";
        int lockFd = open([dirStr stringByAppendingPathComponent:lockName].fileSystemRepresentation, O_CREAT | O_RDWR, 0644);
        if (lockFd < 0) { dl_set_state(gen, HEX_DL_FAILED, 0, expectedBytes, "Could not open download lock", true); return; }
        bool locked = false;
        while (!dl_is_cancelled(gen)) {
            if (flock(lockFd, LOCK_EX | LOCK_NB) == 0) { locked = true; break; }
            if (errno != EWOULDBLOCK && errno != EAGAIN && errno != EINTR) { snprintf(err, sizeof(err), "Could not lock models folder"); break; }
            dl_set_state(gen, HEX_DL_WAITING_LOCK, 0, expectedBytes, NULL, true);
            hex_mac_sleep_ms(100);
        }
        if (!locked) {
            close(lockFd);
            dl_set_state(gen, dl_is_cancelled(gen) ? HEX_DL_CANCELLED : HEX_DL_FAILED, 0, expectedBytes,
                         dl_is_cancelled(gen) ? NULL : (err[0] ? err : "Lock error"), true);
            return;
        }

        const char *dirCs = dirStr.fileSystemRepresentation, *shaCs = shaStr.UTF8String;
        NSString *destStr = [dirStr stringByAppendingPathComponent:nameStr];
        const char *destCs = destStr.fileSystemRepresentation;
        if (already_installed(kind, gen, dirCs, destCs, expectedBytes, shaCs)) {
            close(lockFd); dl_set_state(gen, HEX_DL_DONE, expectedBytes, expectedBytes, NULL, true); return;
        }
        if (dl_is_cancelled(gen)) { close(lockFd); dl_set_state(gen, HEX_DL_CANCELLED, 0, expectedBytes, NULL, true); return; }

        NSString *partialStr = [dirStr stringByAppendingFormat:@"/%@.partial", nameStr];
        const char *partialCs = partialStr.fileSystemRepresentation;
        uint64_t resumeOffset = 0;
        struct stat pst;
        if (lstat(partialCs, &pst) == 0) {
            if (!S_ISREG(pst.st_mode) || pst.st_size < 0 || (uint64_t)pst.st_size > expectedBytes) unlink(partialCs);
            else resumeOffset = (uint64_t)pst.st_size;
        }
        if (resumeOffset < expectedBytes) {
            dl_set_state(gen, HEX_DL_DOWNLOADING, resumeOffset, expectedBytes, NULL, true);
            bool rangeRej = false;
            bool ok = fetch_into_partial(gen, url, partialStr, expectedBytes, uaStr, resumeOffset, err, sizeof(err), &rangeRej);
            if (!ok && rangeRej && !dl_is_cancelled(gen)) {
                unlink(partialCs); err[0] = '\0';
                ok = fetch_into_partial(gen, url, partialStr, expectedBytes, uaStr, 0, err, sizeof(err), &rangeRej);
            }
            if (dl_is_cancelled(gen)) { close(lockFd); dl_set_state(gen, HEX_DL_CANCELLED, 0, expectedBytes, NULL, true); return; }
            if (!ok) { close(lockFd); dl_set_state(gen, HEX_DL_FAILED, 0, expectedBytes, err[0] ? err : "Download failed", true); return; }
        }

        dl_set_state(gen, HEX_DL_VERIFYING, 0, expectedBytes, NULL, true);
        const char *magic = (kind == HEX_DL_KIND_GGUF) ? model_magic(nameStr.UTF8String) : NULL;
        if (!sha256_file_matches(partialCs, expectedBytes, shaCs, gen, magic, err, sizeof(err))) {
            bool c = dl_is_cancelled(gen);
            if (!c) unlink(partialCs);
            close(lockFd);
            dl_set_state(gen, c ? HEX_DL_CANCELLED : HEX_DL_FAILED, 0, expectedBytes, c ? NULL : (err[0] ? err : "Verification failed"), true);
            return;
        }

        dl_set_state(gen, HEX_DL_INSTALLING, expectedBytes, expectedBytes, NULL, true);
        bool installed = false;
        if (kind == HEX_DL_KIND_GGUF) {
            if (rename(partialCs, destCs) == 0) {
                fsync_dir_path(dirCs);
                (void)write_gguf_receipt(destCs, expectedBytes, shaCs);
                installed = true;
            } else {
                snprintf(err, sizeof(err), "Could not move model into place");
            }
        } else {
            installed = install_cleanup_zip(dirCs, partialCs, shaCs, err, sizeof(err));
            unlink(partialCs);
        }
        close(lockFd);
        dl_set_state(gen, installed ? HEX_DL_DONE : HEX_DL_FAILED,
                     installed ? expectedBytes : 0, expectedBytes,
                     installed ? NULL : (err[0] ? err : "Install failed"), true);
    }
}

uint64_t hex_mac_download_start(uint64_t job_id, uint64_t slot, uint64_t kind,
                                const uint8_t *url, uint64_t url_len,
                                const uint8_t *models_dir, uint64_t dir_len,
                                const uint8_t *filename, uint64_t name_len,
                                uint64_t expected_bytes,
                                const uint8_t *sha256_hex, uint64_t sha_len,
                                const uint8_t *user_agent, uint64_t ua_len) {
    if (job_id == 0 || expected_bytes == 0 || kind > HEX_DL_KIND_CLEANUP_ZIP) return 0;
    if (!url || url_len == 0 || url_len > 2048 || memchr(url, 0, (size_t)url_len)) return 0;
    if (!models_dir || dir_len == 0 || dir_len > 1024 || memchr(models_dir, 0, (size_t)dir_len)) return 0;
    if (!dl_is_safe_leaf((const char *)filename, (size_t)name_len)) return 0;
    if (!dl_is_hex64((const char *)sha256_hex, (size_t)sha_len)) return 0;
    @autoreleasepool {
        NSString *urlStr = [[NSString alloc] initWithBytes:url length:(NSUInteger)url_len encoding:NSUTF8StringEncoding];
        NSString *dirStr = [[NSString alloc] initWithBytes:models_dir length:(NSUInteger)dir_len encoding:NSUTF8StringEncoding];
        NSString *nameStr = [[NSString alloc] initWithBytes:filename length:(NSUInteger)name_len encoding:NSUTF8StringEncoding];
        NSString *shaStr = [[NSString alloc] initWithBytes:sha256_hex length:(NSUInteger)sha_len encoding:NSASCIIStringEncoding];
        NSString *uaStr = (user_agent && ua_len > 0 && ua_len <= 256 && !memchr(user_agent, 0, (size_t)ua_len))
            ? [[NSString alloc] initWithBytes:user_agent length:(NSUInteger)ua_len encoding:NSUTF8StringEncoding] : @"hex/beta";
        if (!urlStr || !dirStr || !nameStr || !shaStr || !dl_url_allowed([NSURL URLWithString:urlStr])) return 0;

        NSURLSessionDataTask *prev = nil;
        pthread_mutex_lock(&g_dl_mu);
        if (g_dl_state >= HEX_DL_WAITING_LOCK && g_dl_state <= HEX_DL_INSTALLING) {
            g_dl_cancel_req = true; prev = g_dl_task;
        }
        uint64_t gen = ++g_dl_gen;
        g_dl_cancel_req = false; g_dl_job_id = job_id; g_dl_slot = slot;
        g_dl_state = HEX_DL_DOWNLOADING; g_dl_done_bytes = 0; g_dl_total_bytes = expected_bytes;
        g_dl_err[0] = '\0'; g_dl_last_wake_ns = 0;
        pthread_mutex_unlock(&g_dl_mu);

        if (prev) [prev cancel];
        dispatch_async(dl_queue(), ^{
            run_download_job(gen, kind, urlStr, dirStr, nameStr, expected_bytes, shaStr, uaStr);
        });
        return 1;
    }
}

void hex_mac_download_cancel(void) {
    pthread_mutex_lock(&g_dl_mu);
    g_dl_cancel_req = true;
    NSURLSessionDataTask *task = g_dl_task;
    pthread_mutex_unlock(&g_dl_mu);
    if (task) [task cancel];
}

uint64_t hex_mac_download_poll(uint64_t *out_words, uint64_t words_cap,
                               uint8_t *err_out, uint64_t err_cap) {
    uint64_t err_n = 0;
    pthread_mutex_lock(&g_dl_mu);
    uint64_t st = g_dl_state;
    if (out_words && words_cap >= 5) {
        out_words[0] = st; out_words[1] = g_dl_job_id; out_words[2] = g_dl_slot;
        out_words[3] = g_dl_done_bytes; out_words[4] = g_dl_total_bytes;
    }
    if (st == HEX_DL_FAILED && err_out && err_cap > 0 && g_dl_err[0] != '\0') {
        err_n = hex_utf8_safe_prefix(g_dl_err, strlen(g_dl_err), err_cap);
        memcpy(err_out, g_dl_err, (size_t)err_n);
    }
    pthread_mutex_unlock(&g_dl_mu);
    return err_n;
}
