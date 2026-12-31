// SHA-256 config-hash trust scanning and default-denied native I/O (execFile/exec/fetch)
// for Blood Hex's JavaScriptCore scripting host. Mirrors Rust Hex's trust.rs.
#ifndef HEX_JSC_TRUST_IO_H
#define HEX_JSC_TRUST_IO_H

#import <CommonCrypto/CommonDigest.h>
#import <Foundation/Foundation.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdatomic.h>
#include <sys/stat.h>
#include <unistd.h>

// ---- Trust & permission scan (mirrors Rust Hex `trust.rs`) ----

static NSArray<NSString *> *jsc_sorted_capped(NSSet<NSString *> *set, BOOL *partial) {
    NSMutableArray<NSString *> *arr = [NSMutableArray array];
    for (NSString *raw in set) {
        if (raw.length == 0) continue;
        [arr addObject:(raw.length > 64 ? [raw substringToIndex:64] : raw)];
    }
    [arr sortUsingSelector:@selector(compare:)];
    if (arr.count > 12) {
        [arr removeObjectsInRange:NSMakeRange(12, arr.count - 12)];
        *partial = YES;
    }
    return arr;
}

static NSString *jsc_read_approved_hash(NSString *trustPath) {
    if (trustPath.length == 0) return nil;
    struct stat st;
    if (stat(trustPath.fileSystemRepresentation, &st) != 0) return nil;
    if (!S_ISREG(st.st_mode) || (uint64_t)st.st_size > kMaxTrustBytes) return nil;
    NSData *d = [NSData dataWithContentsOfFile:trustPath];
    if (!d) return nil;
    id obj = [NSJSONSerialization JSONObjectWithData:d options:0 error:nil];
    if (![obj isKindOfClass:[NSDictionary class]]) return nil;
    id val = ((NSDictionary *)obj)[@"approved"];
    if (![val isKindOfClass:[NSString class]]) return nil;
    NSString *h = (NSString *)val;
    return h.length == 64 ? h : nil;
}

static NSDictionary *jsc_scan_permissions(NSArray<NSDictionary *> *modules, NSString *trustPath, BOOL *outApproved, NSString **outHash) {
    CC_SHA256_CTX sha;
    CC_SHA256_Init(&sha);
    static NSRegularExpression *reComment, *reFetchName, *reFetchLit, *reExecName, *reExecLit, *reCpImport, *reAlias;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        // Match strings (group 1, kept) or comments (stripped) so comments mentioning fetch don't prompt.
        reComment = [NSRegularExpression regularExpressionWithPattern:@"(\"(?:\\\\.|[^\"\\\\])*\"|'(?:\\\\.|[^'\\\\])*'|`(?:\\\\.|[^`\\\\])*`)|//[^\n]*|/\\*[\\s\\S]*?\\*/" options:0 error:nil];
        reFetchName = [NSRegularExpression regularExpressionWithPattern:@"\\bfetch\\b" options:0 error:nil];
        reFetchLit = [NSRegularExpression regularExpressionWithPattern:@"\\bfetch\\s*\\(\\s*[\"'`]([a-zA-Z][a-zA-Z0-9+.-]*://[^/\"'`\\s?#$]+)" options:0 error:nil];
        reExecName = [NSRegularExpression regularExpressionWithPattern:@"\\bexec(?:File)?\\b" options:0 error:nil];
        reExecLit = [NSRegularExpression regularExpressionWithPattern:@"\\bexec(?:File)?\\s*\\(\\s*[\"'`]([^\"'`$\\r\\n]+)[\"'`]" options:0 error:nil];
        reCpImport = [NSRegularExpression regularExpressionWithPattern:@"[\"'`](?:node:)?child_process[\"'`]" options:0 error:nil];
        reAlias = [NSRegularExpression regularExpressionWithPattern:@"import\\s*\\{[^}]*\\bas\\b[^}]*\\}\\s*from\\s*[\"'](?:node:)?child_process[\"']" options:0 error:nil];
    });

    BOOL usesFetch = NO;
    BOOL usesExec = NO;
    BOOL partial = NO;
    NSMutableSet<NSString *> *hosts = [NSMutableSet set];
    NSMutableSet<NSString *> *programs = [NSMutableSet set];
    const uint8_t zero = 0;

    for (NSDictionary *m in modules) {
        NSString *name = [m[@"name"] isKindOfClass:[NSString class]] ? m[@"name"] : @"";
        NSString *raw = [m[@"raw"] isKindOfClass:[NSString class]] ? m[@"raw"] :
                        ([m[@"code"] isKindOfClass:[NSString class]] ? m[@"code"] : @"");
        NSData *nd = [name dataUsingEncoding:NSUTF8StringEncoding];
        NSData *rd = [raw dataUsingEncoding:NSUTF8StringEncoding];
        if (nd.length > 0) CC_SHA256_Update(&sha, nd.bytes, (CC_LONG)nd.length);
        CC_SHA256_Update(&sha, &zero, 1);
        if (rd.length > 0) CC_SHA256_Update(&sha, rd.bytes, (CC_LONG)rd.length);
        CC_SHA256_Update(&sha, &zero, 1);

        NSString *scan = reComment
            ? [reComment stringByReplacingMatchesInString:raw options:0 range:NSMakeRange(0, raw.length) withTemplate:@"$1"]
            : raw;
        NSRange full = NSMakeRange(0, scan.length);
        NSUInteger fCalls = [reFetchName numberOfMatchesInString:scan options:0 range:full];
        NSArray<NSTextCheckingResult *> *fLits = [reFetchLit matchesInString:scan options:0 range:full];
        if (fCalls > 0) usesFetch = YES;
        if (fLits.count < fCalls) partial = YES;
        for (NSTextCheckingResult *r in fLits) {
            NSString *u = [scan substringWithRange:[r rangeAtIndex:1]];
            NSURL *url = [NSURL URLWithString:[u stringByAppendingString:@"/"]];
            if (url.host.length > 0) [hosts addObject:url.host];
        }
        if ([reCpImport numberOfMatchesInString:scan options:0 range:full] > 0) {
            usesExec = YES;
            if ([reAlias numberOfMatchesInString:scan options:0 range:full] > 0) partial = YES;
            NSUInteger eCalls = [reExecName numberOfMatchesInString:scan options:0 range:full];
            NSArray<NSTextCheckingResult *> *eLits = [reExecLit matchesInString:scan options:0 range:full];
            if (eLits.count == 0 && eCalls > 0) partial = YES;
            for (NSTextCheckingResult *r in eLits) {
                NSString *cmd = [scan substringWithRange:[r rangeAtIndex:1]];
                NSString *first = [[cmd componentsSeparatedByCharactersInSet:[NSCharacterSet whitespaceCharacterSet]] firstObject];
                if (first.length > 0) [programs addObject:first.lastPathComponent];
            }
        }
    }

    unsigned char digest[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256_Final(digest, &sha);
    NSMutableString *hex = [NSMutableString stringWithCapacity:64];
    for (int i = 0; i < CC_SHA256_DIGEST_LENGTH; i++) [hex appendFormat:@"%02x", digest[i]];

    NSString *approvedHash = jsc_read_approved_hash(trustPath);
    BOOL approved = (approvedHash != nil && [approvedHash isEqualToString:hex]);
    BOOL needsApproval = (usesFetch || usesExec) && !approved;
    if (outApproved) *outApproved = approved;
    if (outHash) *outHash = hex;

    if (!usesFetch && !usesExec) return nil;
    return @{
        @"hash": hex,
        @"fetch": @(usesFetch),
        @"exec": @(usesExec),
        @"approved": @(approved),
        @"needsApproval": @(needsApproval),
        @"hosts": jsc_sorted_capped(hosts, &partial),
        @"programs": jsc_sorted_capped(programs, &partial),
        @"partial": @(partial),
    };
}

// ---- Trust-gated native I/O (default denied) ----

static void jsc_set_nonblock(int fd) {
    if (fd < 0) return;
    int flags = fcntl(fd, F_GETFL, 0);
    if (flags >= 0) (void)fcntl(fd, F_SETFL, flags | O_NONBLOCK);
}

// Reads all currently available bytes from non-blocking `fd`, appending up to `maxBuf`
// and discarding any excess so the child cannot stall. Returns YES on EOF or fatal error.
static BOOL jsc_read_avail_capped(int fd, NSMutableData *dst, NSUInteger maxBuf) {
    uint8_t buf[16384];
    for (;;) {
        ssize_t nr = read(fd, buf, sizeof(buf));
        if (nr > 0) {
            if (dst.length < maxBuf) {
                NSUInteger room = maxBuf - dst.length;
                NSUInteger take = (NSUInteger)nr < room ? (NSUInteger)nr : room;
                [dst appendBytes:buf length:take];
            }
        } else if (nr == 0) {
            return YES;
        } else if (errno == EINTR) {
            continue;
        } else if (errno == EAGAIN || errno == EWOULDBLOCK) {
            return NO;
        } else {
            return YES;
        }
    }
}

// Decodes UTF-8 from a `maxBuf`-capped buffer, trimming up to 3 trailing bytes if
// capping split a multi-byte UTF-8 sequence.
static NSString *jsc_utf8_from_capped(NSData *d) {
    if (!d || d.length == 0) return @"";
    NSString *s = [[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding];
    if (s) return s;
    const uint8_t *bytes = (const uint8_t *)d.bytes;
    NSUInteger len = d.length;
    for (NSUInteger trim = 1; trim <= 3 && trim < len; trim++) {
        NSUInteger n = len - trim;
        if ((bytes[n] & 0xC0u) == 0x80u) continue;
        s = [[NSString alloc] initWithBytes:bytes length:n encoding:NSUTF8StringEncoding];
        if (s) return s;
        break;
    }
    return @"";
}

static NSString *jsc_native_exec(BOOL approved, NSString *hash, NSString *configDir,
                                 int isShell, NSString *file, NSString *argsJson, NSString *optsJson) {
    if (!approved) {
        NSString *msg = [NSString stringWithFormat:@"node:child_process needs approval for this config (hash %@)", hash];
        return jsc_json_encode(@{ @"ok": @NO, @"error": msg, @"code": @"EACCES", @"killed": @NO });
    }
    if (file.length == 0) {
        return jsc_json_encode(@{ @"ok": @NO, @"error": @"exec requires a program", @"code": @"EINVAL", @"killed": @NO });
    }
    NSArray *args = [NSJSONSerialization JSONObjectWithData:[argsJson dataUsingEncoding:NSUTF8StringEncoding] options:0 error:nil];
    NSDictionary *opts = [NSJSONSerialization JSONObjectWithData:[optsJson dataUsingEncoding:NSUTF8StringEncoding] options:0 error:nil];
    if (![args isKindOfClass:[NSArray class]]) args = @[];
    if (![opts isKindOfClass:[NSDictionary class]]) opts = @{};

    NSTask *task = [[NSTask alloc] init];
    if (isShell) {
        task.executableURL = [NSURL fileURLWithPath:@"/bin/sh"];
        task.arguments = @[ @"-c", file ];
    } else if ([file hasPrefix:@"/"]) {
        task.executableURL = [NSURL fileURLWithPath:file];
        task.arguments = args;
    } else {
        task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/env"];
        NSMutableArray *full = [NSMutableArray arrayWithObject:file];
        [full addObjectsFromArray:args];
        task.arguments = full;
    }

    NSString *cwd = [opts[@"cwd"] isKindOfClass:[NSString class]] ? opts[@"cwd"] : @"";
    if (cwd.length == 0) cwd = configDir;
    if (cwd.length > 0) task.currentDirectoryURL = [NSURL fileURLWithPath:cwd isDirectory:YES];

    // Minimal environment: never leak Hex's ambient process environment or secrets.
    NSMutableDictionary<NSString *, NSString *> *env = [NSMutableDictionary dictionary];
    env[@"PATH"] = @"/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
    env[@"HOME"] = NSHomeDirectory() ?: @"";
    env[@"TMPDIR"] = NSTemporaryDirectory() ?: @"/tmp";
    env[@"LANG"] = @"en_US.UTF-8";
    if ([opts[@"env"] isKindOfClass:[NSDictionary class]]) {
        NSDictionary *extra = opts[@"env"];
        for (id k in extra) {
            id v = extra[k];
            if ([k isKindOfClass:[NSString class]] && [v isKindOfClass:[NSString class]]) env[k] = v;
        }
    }
    task.environment = env;

    NSPipe *inPipe = [NSPipe pipe];
    NSPipe *outPipe = [NSPipe pipe];
    NSPipe *errPipe = [NSPipe pipe];
    task.standardInput = inPipe;
    task.standardOutput = outPipe;
    task.standardError = errPipe;

    uint64_t timeoutMs = [opts[@"timeout"] isKindOfClass:[NSNumber class]] ? [opts[@"timeout"] unsignedLongLongValue] : 10000;
    if (timeoutMs == 0 || timeoutMs > 60000) timeoutMs = 10000;
    NSUInteger maxBuf = [opts[@"maxBuffer"] isKindOfClass:[NSNumber class]] ? [opts[@"maxBuffer"] unsignedIntegerValue] : 1048576;
    if (maxBuf > 16u * 1024u * 1024u) maxBuf = 16u * 1024u * 1024u;

    dispatch_semaphore_t exited = dispatch_semaphore_create(0);
    task.terminationHandler = ^(__unused NSTask *t) { dispatch_semaphore_signal(exited); };

    NSError *launchErr = nil;
    if (![task launchAndReturnError:&launchErr]) {
        return jsc_json_encode(@{
            @"ok": @NO,
            @"error": launchErr.localizedDescription ?: @"failed to launch",
            @"code": @"ENOENT",
            @"killed": @NO,
        });
    }

    NSFileHandle *inWrite = inPipe.fileHandleForWriting;
    NSFileHandle *outRead = outPipe.fileHandleForReading;
    NSFileHandle *errRead = errPipe.fileHandleForReading;
    int outFd = outRead.fileDescriptor;
    int errFd = errRead.fileDescriptor;
    jsc_set_nonblock(outFd);
    jsc_set_nonblock(errFd);

    NSMutableData *outData = [NSMutableData data];
    NSMutableData *errData = [NSMutableData data];
    atomic_bool stopIo = false;
    atomic_bool *stopPtr = &stopIo;
    dispatch_group_t ioGroup = dispatch_group_create();
    dispatch_queue_t ioQueue = dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);

    // Drain stdout and stderr concurrently while the child runs so output exceeding the
    // 64 KiB kernel pipe buffer never deadlocks. Bytes past maxBuf are discarded cleanly.
    dispatch_group_async(ioGroup, ioQueue, ^{
        struct pollfd pfds[2] = {
            { .fd = outFd, .events = POLLIN, .revents = 0 },
            { .fd = errFd, .events = POLLIN, .revents = 0 },
        };
        NSMutableData *bufs[2] = { outData, errData };
        while (pfds[0].fd >= 0 || pfds[1].fd >= 0) {
            if (atomic_load_explicit(stopPtr, memory_order_acquire)) {
                for (int k = 0; k < 2; k++) {
                    if (pfds[k].fd >= 0) (void)jsc_read_avail_capped(pfds[k].fd, bufs[k], maxBuf);
                }
                break;
            }
            int pr = poll(pfds, 2, 50);
            if (pr < 0) {
                if (errno == EINTR) continue;
                break;
            }
            for (int k = 0; k < 2; k++) {
                if (pfds[k].fd < 0) continue;
                if (pfds[k].revents & (POLLIN | POLLHUP | POLLERR | POLLNVAL)) {
                    if (jsc_read_avail_capped(pfds[k].fd, bufs[k], maxBuf)) pfds[k].fd = -1;
                }
                pfds[k].revents = 0;
            }
        }
    });

    // Write stdin on a background queue with SIGPIPE suppressed so large stdin + large
    // stdout or an early-exiting child cannot deadlock or terminate the host process.
    NSString *input = [opts[@"input"] isKindOfClass:[NSString class]] ? opts[@"input"] : @"";
    NSData *inData = input.length > 0 ? [input dataUsingEncoding:NSUTF8StringEncoding] : nil;
    if (inData.length > 0) {
        int inFd = inWrite.fileDescriptor;
        jsc_set_nonblock(inFd);
        (void)fcntl(inFd, F_SETNOSIGPIPE, 1);
        dispatch_group_async(ioGroup, ioQueue, ^{
            const uint8_t *ptr = (const uint8_t *)inData.bytes;
            size_t total = (size_t)inData.length;
            size_t off = 0;
            while (off < total && !atomic_load_explicit(stopPtr, memory_order_acquire)) {
                ssize_t nw = write(inFd, ptr + off, total - off);
                if (nw > 0) {
                    off += (size_t)nw;
                } else if (nw < 0 && errno == EINTR) {
                    continue;
                } else if (nw < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
                    struct pollfd wpfd = { .fd = inFd, .events = POLLOUT, .revents = 0 };
                    int pr = poll(&wpfd, 1, 50);
                    if (pr < 0 && errno != EINTR) break;
                    if (pr > 0 && (wpfd.revents & (POLLERR | POLLHUP | POLLNVAL))) break;
                } else {
                    break;
                }
            }
            [inWrite closeAndReturnError:nil];
        });
    } else {
        [inWrite closeAndReturnError:nil];
    }

    BOOL killed = NO;
    if (dispatch_semaphore_wait(exited, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(timeoutMs * NSEC_PER_MSEC))) != 0) {
        killed = YES;
        pid_t pid = task.processIdentifier;
        [task terminate];
        // Short grace period for cooperative SIGTERM exit, then escalate to SIGKILL.
        if (dispatch_semaphore_wait(exited, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(200 * NSEC_PER_MSEC))) != 0) {
            if (pid > 0 && task.isRunning) (void)kill(pid, SIGKILL);
            dispatch_semaphore_wait(exited, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2000 * NSEC_PER_MSEC)));
        }
    }

    // Give pipe readers a short grace window to hit EOF; if a lingering grandchild keeps
    // a descriptor open, signal stopIo and wait so background blocks never outlive locals.
    if (dispatch_group_wait(ioGroup, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(200 * NSEC_PER_MSEC))) != 0) {
        atomic_store_explicit(stopPtr, true, memory_order_release);
        dispatch_group_wait(ioGroup, DISPATCH_TIME_FOREVER);
    }
    [outRead closeAndReturnError:nil];
    [errRead closeAndReturnError:nil];

    NSString *outStr = jsc_utf8_from_capped(outData);
    NSString *errStr = jsc_utf8_from_capped(errData);

    int status = task.isRunning ? -1 : task.terminationStatus;
    if (killed || status != 0) {
        NSString *msg = killed ? [NSString stringWithFormat:@"Command timed out after %llu ms", timeoutMs]
                               : [NSString stringWithFormat:@"Command exited with code %d", status];
        return jsc_json_encode(@{ @"ok": @NO, @"error": msg, @"code": @(status), @"killed": @(killed), @"stdout": outStr, @"stderr": errStr });
    }
    return jsc_json_encode(@{ @"ok": @YES, @"stdout": outStr, @"stderr": errStr });
}

// Prepares an asynchronous HTTP(S) fetch without blocking the caller's queue.
// Returns YES when a task was created in *outSession / *outTask; the caller must
// register it for cancellation before calling [task resume]. Returns NO on
// synchronous trust or URL rejection and writes the JSON payload to *outErrorJson.
static BOOL jsc_native_fetch_async(BOOL approved, NSString *hash, NSString *urlStr, NSString *method,
                                   NSString *headersJson, NSString *body, int hasBody,
                                   NSURLSession **outSession, NSURLSessionDataTask **outTask,
                                   NSString **outErrorJson, void (^completion)(NSString *resultJson)) {
    if (!approved) {
        NSString *msg = [NSString stringWithFormat:@"fetch needs approval for this config (hash %@)", hash];
        if (outErrorJson) *outErrorJson = jsc_json_encode(@{ @"ok_transport": @NO, @"error": msg });
        return NO;
    }
    NSURL *url = urlStr.length > 0 ? [NSURL URLWithString:urlStr] : nil;
    NSString *scheme = url.scheme.lowercaseString;
    if (!url || (![scheme isEqualToString:@"http"] && ![scheme isEqualToString:@"https"])) {
        if (outErrorJson) *outErrorJson = jsc_json_encode(@{ @"ok_transport": @NO, @"error": @"fetch only supports http and https URLs" });
        return NO;
    }
    NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:url
                                                       cachePolicy:NSURLRequestReloadIgnoringLocalCacheData
                                                   timeoutInterval:15.0];
    req.HTTPMethod = method.length > 0 ? method : @"GET";
    NSData *hdrData = headersJson.length > 0 ? [headersJson dataUsingEncoding:NSUTF8StringEncoding] : nil;
    NSDictionary *hdrs = hdrData ? [NSJSONSerialization JSONObjectWithData:hdrData options:0 error:nil] : nil;
    if ([hdrs isKindOfClass:[NSDictionary class]]) {
        for (id k in hdrs) {
            if ([k isKindOfClass:[NSString class]] && [hdrs[k] isKindOfClass:[NSString class]]) {
                [req setValue:hdrs[k] forHTTPHeaderField:k];
            }
        }
    }
    if (hasBody) req.HTTPBody = [(body ?: @"") dataUsingEncoding:NSUTF8StringEncoding];

    NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
    cfg.timeoutIntervalForRequest = 15.0;
    cfg.timeoutIntervalForResource = 30.0;
    NSURLSession *sess = [NSURLSession sessionWithConfiguration:cfg];
    NSString *fallbackUrl = [urlStr copy] ?: @"";
    NSURLSessionDataTask *dt = [sess dataTaskWithRequest:req completionHandler:^(NSData *respData, NSURLResponse *resp, NSError *respErr) {
        @autoreleasepool {
            [sess finishTasksAndInvalidate];
            NSString *json = nil;
            if (respErr && [respErr.domain isEqualToString:NSURLErrorDomain] && respErr.code == NSURLErrorCancelled) {
                json = jsc_json_encode(@{ @"ok_transport": @NO, @"aborted": @YES, @"error": @"This operation was aborted" });
            } else if (respErr || ![resp isKindOfClass:[NSHTTPURLResponse class]]) {
                json = jsc_json_encode(@{ @"ok_transport": @NO, @"error": respErr.localizedDescription ?: @"network error" });
            } else if (respData.length > kMaxFetchBytes) {
                json = jsc_json_encode(@{ @"ok_transport": @NO, @"error": @"fetch response exceeded 4 MiB limit" });
            } else {
                NSHTTPURLResponse *http = (NSHTTPURLResponse *)resp;
                NSString *bodyStr = respData ? ([[NSString alloc] initWithData:respData encoding:NSUTF8StringEncoding] ?: @"") : @"";
                NSMutableDictionary *outHdrs = [NSMutableDictionary dictionary];
                for (id k in http.allHeaderFields) {
                    outHdrs[[k description]] = [http.allHeaderFields[k] description];
                }
                json = jsc_json_encode(@{
                    @"ok_transport": @YES,
                    @"status": @(http.statusCode),
                    @"statusText": [NSHTTPURLResponse localizedStringForStatusCode:http.statusCode] ?: @"",
                    @"url": http.URL.absoluteString ?: fallbackUrl,
                    @"headers": outHdrs,
                    @"body": bodyStr,
                });
            }
            if (completion) completion(json);
        }
    }];
    if (outSession) *outSession = sess;
    if (outTask) *outTask = dt;
    return YES;
}

#endif
