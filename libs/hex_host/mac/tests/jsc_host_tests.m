#import "hex_host.h"
#import <Foundation/Foundation.h>
#include <arpa/inet.h>
#include <assert.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

typedef struct {
    int listen_fd;
    uint16_t port;
    atomic_bool stop;
    pthread_t thread;
} LoopbackServer;

static void *loopback_server_main(void *arg) {
    LoopbackServer *srv = (LoopbackServer *)arg;
    while (!atomic_load(&srv->stop)) {
        struct pollfd pfd = { .fd = srv->listen_fd, .events = POLLIN, .revents = 0 };
        int pr = poll(&pfd, 1, 20);
        if (pr <= 0 || !(pfd.revents & POLLIN)) continue;
        int cfd = accept(srv->listen_fd, NULL, NULL);
        if (cfd < 0) continue;
        int one = 1;
        (void)setsockopt(cfd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one));

        char req[2048];
        size_t used = 0;
        while (used + 1 < sizeof(req) && !atomic_load(&srv->stop)) {
            struct pollfd rpfd = { .fd = cfd, .events = POLLIN, .revents = 0 };
            if (poll(&rpfd, 1, 50) <= 0) break;
            ssize_t nr = recv(cfd, req + used, sizeof(req) - 1 - used, 0);
            if (nr <= 0) break;
            used += (size_t)nr;
            req[used] = '\0';
            if (strstr(req, "\r\n\r\n") != NULL) break;
        }
        req[used] = '\0';

        if (strstr(req, " /slow ") != NULL) {
            for (int i = 0; i < 60 && !atomic_load(&srv->stop); i++) usleep(20 * 1000);
            const char *resp = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\nslow";
            (void)send(cfd, resp, strlen(resp), 0);
        } else {
            const char *resp = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 11\r\nConnection: close\r\n\r\nhello-fetch";
            (void)send(cfd, resp, strlen(resp), 0);
        }
        close(cfd);
    }
    return NULL;
}

static void loopback_server_start(LoopbackServer *srv) {
    memset(srv, 0, sizeof(*srv));
    atomic_init(&srv->stop, false);
    srv->listen_fd = socket(AF_INET, SOCK_STREAM, 0);
    assert(srv->listen_fd >= 0);
    struct sockaddr_in addr;
    memset(&addr, 0, sizeof(addr));
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    addr.sin_port = 0;
    assert(bind(srv->listen_fd, (struct sockaddr *)&addr, sizeof(addr)) == 0);
    socklen_t len = sizeof(addr);
    assert(getsockname(srv->listen_fd, (struct sockaddr *)&addr, &len) == 0);
    srv->port = ntohs(addr.sin_port);
    assert(srv->port > 0);
    assert(listen(srv->listen_fd, 8) == 0);
    assert(pthread_create(&srv->thread, NULL, loopback_server_main, srv) == 0);
}

static void loopback_server_stop(LoopbackServer *srv) {
    atomic_store(&srv->stop, true);
    pthread_join(srv->thread, NULL);
    close(srv->listen_fd);
    srv->listen_fd = -1;
}

static NSString *make_bundle(NSArray<NSDictionary *> *mods) {
    NSData *d = [NSJSONSerialization dataWithJSONObject:mods options:0 error:nil];
    assert(d != nil);
    return [[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding];
}

static uint64_t load_one(NSString *name, NSString *code, NSString *raw, NSString *dir, NSString *trust, NSDictionary **outStatus) {
    NSString *b = make_bundle(@[ @{ @"name": name, @"code": code, @"raw": raw ?: code } ]);
    NSData *bd = [b dataUsingEncoding:NSUTF8StringEncoding];
    NSData *nd = [name dataUsingEncoding:NSUTF8StringEncoding];
    NSData *dd = [(dir ?: @"") dataUsingEncoding:NSUTF8StringEncoding];
    NSData *td = [(trust ?: @"") dataUsingEncoding:NSUTF8StringEncoding];
    uint8_t buf[65536];
    uint64_t n = 0;
    uint64_t ok = hex_mac_jsc_load_bundle(bd.bytes, bd.length, nd.bytes, nd.length,
                                          dd.bytes, dd.length, td.bytes, td.length,
                                          2000, buf, sizeof(buf), &n, 1);
    if (outStatus) {
        NSData *sd = [NSData dataWithBytes:buf length:(NSUInteger)n];
        *outStatus = [NSJSONSerialization JSONObjectWithData:sd options:0 error:nil];
        assert([*outStatus isKindOfClass:[NSDictionary class]]);
    }
    return ok;
}

static uint64_t run_tx(NSString *tid, NSString *text, NSString *ctx, uint64_t timeout_ms, NSString **outStr) {
    NSData *idD = [tid dataUsingEncoding:NSUTF8StringEncoding];
    NSData *tD = [text dataUsingEncoding:NSUTF8StringEncoding];
    NSData *cD = [ctx dataUsingEncoding:NSUTF8StringEncoding];
    uint8_t buf[65536];
    uint64_t n = 0;
    uint64_t ok = hex_mac_jsc_transform(idD.bytes, idD.length, tD.bytes, tD.length,
                                        cD.bytes, cD.length, timeout_ms, buf, sizeof(buf), &n, 1);
    *outStr = [[NSString alloc] initWithBytes:buf length:(NSUInteger)n encoding:NSUTF8StringEncoding];
    return ok;
}

static uint64_t run_cmd(NSString *phrase, NSString *ctx, NSDictionary **outObj) {
    NSData *pD = [phrase dataUsingEncoding:NSUTF8StringEncoding];
    NSData *cD = [ctx dataUsingEncoding:NSUTF8StringEncoding];
    uint8_t buf[65536];
    uint64_t n = 0;
    uint64_t ok = hex_mac_jsc_match_command(pD.bytes, pD.length, cD.bytes, cD.length,
                                            1000, buf, sizeof(buf), &n, 1);
    if (ok && outObj) {
        NSData *d = [NSData dataWithBytes:buf length:(NSUInteger)n];
        *outObj = [NSJSONSerialization JSONObjectWithData:d options:0 error:nil];
    }
    return ok;
}

int main(void) {
    @autoreleasepool {
        char tmpl[] = "/tmp/hex-jsc-test-XXXXXX";
        assert(mkdtemp(tmpl) != NULL);
        NSString *tmpDir = [NSString stringWithUTF8String:tmpl];
        NSString *trustPath = [tmpDir stringByAppendingPathComponent:@"transform-trust.json"];

        // 1. Load defineHexConfig with sync + async transforms, commands, and dictation triggers.
        NSString *cfg1 = @""
            "const { defineHexConfig, openUrl, press, typeText, digit, letter, choice, text } = __hex_import('@hex/commands');\n"
            "__hex_exports.default = defineHexConfig({\n"
            "  dictation: { start: ['start dictating'], stop: ['stop'], send: ['send it'], cancel: ['cancel'] },\n"
            "  transformations: {\n"
            "    tag: {\n"
            "      name: 'Tag app',\n"
            "      description: 'Prefix with app and source',\n"
            "      timeout: 500,\n"
            "      transform: (t, ctx) => `[${ctx.application || 'none'}:${ctx.source}] ${t.trim()}`\n"
            "    },\n"
            "    asyncUpper: {\n"
            "      name: 'Async Upper',\n"
            "      transform: async (t) => t.toUpperCase()\n"
            "    },\n"
            "    probeSandbox: {\n"
            "      name: 'Probe',\n"
            "      transform: () => `${typeof process}|${typeof require}|${typeof module}|${typeof exports}`\n"
            "    }\n"
            "  },\n"
            "  commands: {\n"
            "    search: {\n"
            "      phrases: ['search for {query}'],\n"
            "      captures: { query: text() },\n"
            "      run: ({ captures }) => openUrl('https://example.com/?q=' + encodeURIComponent(captures.query))\n"
            "    },\n"
            "    tab: {\n"
            "      phrases: ['tab {n}'],\n"
            "      when: { browserHost: 'example.com' },\n"
            "      captures: { n: digit({ min: 1, max: 9 }) },\n"
            "      run: async ({ hex, captures }) => { await hex.press({ key: String(captures.n), modifiers: ['command'] }); }\n"
            "    },\n"
            "    pick: {\n"
            "      phrases: ['pick {ch} {mode}'],\n"
            "      captures: { ch: letter(), mode: choice({ fast: ['quick', 'fast'], slow: ['slow'] }) },\n"
            "      run: ({ captures }) => typeText(captures.ch + ':' + captures.mode)\n"
            "    },\n"
            "    badUrl: {\n"
            "      phrases: ['bad link'],\n"
            "      run: () => openUrl('javascript:alert(1)')\n"
            "    }\n"
            "  }\n"
            "});\n";

        NSDictionary *st = nil;
        assert(load_one(@"hex.config.ts", cfg1, cfg1, tmpDir, trustPath, &st) == 1);
        assert([st[@"hostState"] isEqualToString:@"active"]);
        assert([st[@"activeGeneration"] unsignedLongLongValue] == 1);
        assert([st[@"transformations"] count] == 3);
        assert([st[@"commands"] count] == 4);
        assert(st[@"permissions"] == nil);

        NSString *out = nil;
        assert(run_tx(@"tag", @"  hello world  ", @"{\"application\":\"Slack\",\"source\":\"dictation\"}", 500, &out) == 1);
        assert([out isEqualToString:@"[Slack:dictation] hello world"]);

        assert(run_tx(@"asyncUpper", @"hello", @"{}", 500, &out) == 1);
        assert([out isEqualToString:@"HELLO"]);

        // 2. Sandbox blocks ambient process/require/module/exports and disallowed imports.
        assert(run_tx(@"probeSandbox", @"", @"{}", 500, &out) == 1);
        assert([out isEqualToString:@"undefined|undefined|undefined|undefined"]);

        NSDictionary *badImportSt = nil;
        assert(load_one(@"hex.config.ts", @"__hex_import('node:fs'); __hex_exports.default = {};", nil, tmpDir, trustPath, &badImportSt) == 0);
        assert([badImportSt[@"lastReloadError"] containsString:@"Import not allowed"]);
        // Last-good config remains active!
        assert([badImportSt[@"activeGeneration"] unsignedLongLongValue] == 1);
        assert(run_tx(@"asyncUpper", @"kept", @"{}", 500, &out) == 1);
        assert([out isEqualToString:@"KEPT"]);

        // 3. Syntax error and built-in ID collision keep last-good config.
        NSDictionary *synSt = nil;
        assert(load_one(@"hex.config.ts", @"__hex_exports.default = { a: ,, };", nil, tmpDir, trustPath, &synSt) == 0);
        assert([synSt[@"hostState"] isEqualToString:@"active"]);
        assert([synSt[@"activeGeneration"] unsignedLongLongValue] == 1);
        assert([synSt[@"lastReloadError"] containsString:@"SyntaxError"]);

        NSDictionary *dupSt = nil;
        assert(load_one(@"hex.config.ts", @"__hex_exports.default = { transformations: { lowercase: { name: 'L', transform: t => t } } };", nil, tmpDir, trustPath, &dupSt) == 0);
        assert([dupSt[@"lastReloadError"] containsString:@"conflicts with built-in"]);

        // 4. Command matching: text, scoped digit, NATO letter + choice, unsafe URL rejected.
        NSDictionary *cm = nil;
        assert(run_cmd(@"Search for wool socks.", @"{}", &cm) == 1);
        assert([cm[@"matched"] boolValue] == YES);
        assert([cm[@"commandId"] isEqualToString:@"search"]);
        assert([cm[@"actions"][0][@"type"] isEqualToString:@"openUrl"]);
        assert([cm[@"actions"][0][@"url"] isEqualToString:@"https://example.com/?q=wool%20socks"]);

        assert(run_cmd(@"tab three", @"{\"browserHost\":\"other.org\"}", &cm) == 1);
        assert([cm[@"matched"] boolValue] == NO);
        assert(run_cmd(@"tab three", @"{\"browserHost\":\"docs.example.com\"}", &cm) == 1);
        assert([cm[@"matched"] boolValue] == YES);
        assert([cm[@"actions"][0][@"key"] isEqualToString:@"3"]);

        assert(run_cmd(@"pick bravo quick", @"{}", &cm) == 1);
        assert([cm[@"matched"] boolValue] == YES);
        assert([cm[@"actions"][0][@"text"] isEqualToString:@"b:fast"]);

        assert(run_cmd(@"bad link", @"{}", &cm) == 0);

        // 5. Relative module bundling.
        NSString *relBundle = make_bundle(@[
            @{ @"name": @"hex.config.ts", @"code": @"const { shout } = __hex_import('./lib'); const d = __hex_import('./data.json').default; __hex_exports.default = { transformations: { s: { name: 'S', transform: t => shout(t) + d.suffix } } };", @"raw": @"rel" },
            @{ @"name": @"lib.ts", @"code": @"__hex_exports.shout = (s) => s.toUpperCase();", @"raw": @"lib" },
            @{ @"name": @"data.json", @"code": @"__hex_exports.default = {\"suffix\":\"!\"};", @"raw": @"{}" },
        ]);
        {
            NSData *bd = [relBundle dataUsingEncoding:NSUTF8StringEncoding];
            uint8_t buf[65536]; uint64_t n = 0;
            assert(hex_mac_jsc_load_bundle(bd.bytes, bd.length, (const uint8_t *)"hex.config.ts", 13, NULL, 0, NULL, 0, 2000, buf, sizeof(buf), &n, 1) == 1);
            assert(run_tx(@"s", @"hi", @"{}", 500, &out) == 1);
            assert([out isEqualToString:@"HI!"]);
        }

        // 5b. Comments mentioning fetch / node:child_process do not trigger permissions prompt.
        NSDictionary *cmtSt = nil;
        NSString *cmtCode = @"// fetch and 'node:child_process' are optional\n/* fetch('https://x.test') */\n__hex_exports.default = {};\n";
        assert(load_one(@"hex.config.ts", cmtCode, cmtCode, tmpDir, trustPath, &cmtSt) == 1);
        assert(cmtSt[@"permissions"] == nil);

        // 6. Trust gate: unapproved execFile and fetch are strictly denied; approved hash works.
        NSString *execCode = @""
            "const { execFile } = __hex_import('node:child_process');\n"
            "const { promisify } = __hex_import('node:util');\n"
            "const run = promisify(execFile);\n"
            "__hex_exports.default = { transformations: {\n"
            "  echo: { name: 'Echo', transform: async (t) => (await run('/bin/echo', [t])).stdout.trim() },\n"
            "  net: { name: 'Net', transform: async () => { await fetch('https://example.com/x'); return 'ok'; } }\n"
            "} };\n";
        NSDictionary *execSt = nil;
        assert(load_one(@"hex.config.ts", execCode, execCode, tmpDir, trustPath, &execSt) == 1);
        NSDictionary *perms = execSt[@"permissions"];
        assert(perms != nil);
        assert([perms[@"exec"] boolValue] == YES);
        assert([perms[@"fetch"] boolValue] == YES);
        assert([perms[@"approved"] boolValue] == NO);
        assert([perms[@"needsApproval"] boolValue] == YES);
        NSString *hash = perms[@"hash"];
        assert(hash.length == 64);

        assert(run_tx(@"echo", @"secret", @"{}", 1000, &out) == 0);
        assert([out containsString:@"needs approval"]);
        assert(run_tx(@"net", @"", @"{}", 1000, &out) == 0);
        assert([out containsString:@"needs approval"]);

        // Approve exact SHA-256 hash in temp trust file, reload, verify execFile runs.
        NSString *trustJson = [NSString stringWithFormat:@"{\"approved\":\"%@\"}", hash];
        assert([trustJson writeToFile:trustPath atomically:YES encoding:NSUTF8StringEncoding error:nil]);
        assert(load_one(@"hex.config.ts", execCode, execCode, tmpDir, trustPath, &execSt) == 1);
        assert([execSt[@"permissions"][@"approved"] boolValue] == YES);
        assert([execSt[@"permissions"][@"needsApproval"] boolValue] == NO);
        assert(run_tx(@"echo", @"approved-ok", @"{}", 2000, &out) == 1);
        assert([out isEqualToString:@"approved-ok"]);

        // 1-byte change invalidates approval.
        NSString *execCode2 = [execCode stringByAppendingString:@"// edited\n"];
        assert(load_one(@"hex.config.ts", execCode2, execCode2, tmpDir, trustPath, &execSt) == 1);
        assert([execSt[@"permissions"][@"approved"] boolValue] == NO);
        assert(run_tx(@"echo", @"nope", @"{}", 1000, &out) == 0);
        assert([out containsString:@"needs approval"]);

        // 6b. Approved execFile: >64 KiB stdout/stderr, maxBuffer cap, >64 KiB stdin,
        //     and SIGTERM-ignoring child escalated to SIGKILL quickly (<1s).
        NSString *ioCode = @""
            "const { execFile } = __hex_import('node:child_process');\n"
            "const { promisify } = __hex_import('node:util');\n"
            "const run = promisify(execFile);\n"
            "__hex_exports.default = { transformations: {\n"
            "  big: { name: 'Big', transform: async () => {\n"
            "    const r = await run('/usr/bin/perl', ['-e', 'print \"A\" x 262144; print STDERR \"B\" x 131072;'], { timeout: 5000 });\n"
            "    return `${r.stdout.length}:${r.stderr.length}:${r.stdout[0]}:${r.stdout[262143]}`;\n"
            "  } },\n"
            "  capped: { name: 'Capped', transform: async () => {\n"
            "    const r = await run('/usr/bin/perl', ['-e', 'print \"Z\" x 262144;'], { timeout: 5000, maxBuffer: 4096 });\n"
            "    return String(r.stdout.length);\n"
            "  } },\n"
            "  pipeIn: { name: 'PipeIn', transform: async () => {\n"
            "    const payload = 'Q'.repeat(131072);\n"
            "    const r = await run('/bin/cat', [], { input: payload, timeout: 5000 });\n"
            "    return `${r.stdout.length}:${r.stdout === payload}`;\n"
            "  } },\n"
            "  stubborn: { name: 'Stubborn', transform: async () => {\n"
            "    try {\n"
            "      await run('/usr/bin/perl', ['-e', '$SIG{TERM}=\"IGNORE\"; $|=1; print \"ready\\n\"; while (1) { select(undef,undef,undef,0.05); }'], { timeout: 150 });\n"
            "      return 'unexpected-ok';\n"
            "    } catch (e) {\n"
            "      return `killed=${e.killed}:code=${e.code}:out=${(e.stdout || '').trim()}`;\n"
            "    }\n"
            "  } },\n"
            "  repeat: { name: 'Repeat', transform: (t) => 'x'.repeat(Number(t)) },\n"
            "  utf8Err: { name: 'Utf8Err', transform: () => { throw new Error('éééééééééé'); } }\n"
            "} };\n";
        NSDictionary *ioSt = nil;
        assert(load_one(@"hex.config.ts", ioCode, ioCode, tmpDir, trustPath, &ioSt) == 1);
        NSString *ioTrust = [NSString stringWithFormat:@"{\"approved\":\"%@\"}", ioSt[@"permissions"][@"hash"]];
        assert([ioTrust writeToFile:trustPath atomically:YES encoding:NSUTF8StringEncoding error:nil]);
        assert(load_one(@"hex.config.ts", ioCode, ioCode, tmpDir, trustPath, &ioSt) == 1);
        assert([ioSt[@"permissions"][@"approved"] boolValue] == YES);

        CFAbsoluteTime t0 = CFAbsoluteTimeGetCurrent();
        assert(run_tx(@"big", @"", @"{}", 5000, &out) == 1);
        assert([out isEqualToString:@"262144:131072:A:A"]);
        assert(CFAbsoluteTimeGetCurrent() - t0 < 2.0);

        assert(run_tx(@"capped", @"", @"{}", 5000, &out) == 1);
        assert([out isEqualToString:@"4096"]);

        assert(run_tx(@"pipeIn", @"", @"{}", 5000, &out) == 1);
        assert([out isEqualToString:@"131072:true"]);

        CFAbsoluteTime tk0 = CFAbsoluteTimeGetCurrent();
        assert(run_tx(@"stubborn", @"", @"{}", 5000, &out) == 1);
        CFAbsoluteTime tkElapsed = CFAbsoluteTimeGetCurrent() - tk0;
        assert([out hasPrefix:@"killed=true:"]);
        assert(![out containsString:@"code=-1"]);
        assert([out hasSuffix:@":out=ready"]);
        assert(tkElapsed < 1.5);

        // 6c. Output truncation fails loudly instead of silently returning ok=1.
        {
            const char *rid = "repeat";
            const char *arg = "128";
            const char *ctx = "{}";
            uint8_t small[80];
            uint64_t lens[2] = { 0, 0 };
            uint64_t rc = hex_mac_jsc_transform((const uint8_t *)rid, strlen(rid),
                                                (const uint8_t *)arg, strlen(arg),
                                                (const uint8_t *)ctx, strlen(ctx),
                                                1000, small, sizeof(small), lens, 2);
            assert(rc == 0);
            assert(lens[0] <= sizeof(small));
            assert(lens[1] == 128);
            NSString *errMsg = [[NSString alloc] initWithBytes:small length:(NSUInteger)lens[0] encoding:NSUTF8StringEncoding];
            assert(errMsg != nil && [errMsg containsString:@"exceeded"]);

            // Exact-fit buffer succeeds without truncation.
            uint8_t exact[128];
            lens[0] = 0;
            lens[1] = 0;
            rc = hex_mac_jsc_transform((const uint8_t *)rid, strlen(rid),
                                       (const uint8_t *)arg, strlen(arg),
                                       (const uint8_t *)ctx, strlen(ctx),
                                       1000, exact, sizeof(exact), lens, 2);
            assert(rc == 1 && lens[0] == 128 && lens[1] == 128);

            // Clamped error messages stay valid UTF-8 on multi-byte boundaries.
            const char *uid = "utf8Err";
            for (uint64_t cap = 1; cap <= 32; cap++) {
                uint8_t ebuf[32];
                uint64_t elen = 0;
                uint64_t erc = hex_mac_jsc_transform((const uint8_t *)uid, strlen(uid),
                                                     (const uint8_t *)"", 0,
                                                     (const uint8_t *)ctx, strlen(ctx),
                                                     1000, ebuf, cap, &elen, 1);
                assert(erc == 0 && elen <= cap);
                NSString *em = [[NSString alloc] initWithBytes:ebuf length:(NSUInteger)elen encoding:NSUTF8StringEncoding];
                assert(em != nil);
            }

            // Status JSON reports the full required byte count when the buffer is too small.
            uint8_t tinySt[8];
            uint64_t needSt = hex_mac_jsc_status_json(tinySt, sizeof(tinySt));
            assert(needSt > sizeof(tinySt));
            NSMutableData *fullSt = [NSMutableData dataWithLength:(NSUInteger)needSt];
            uint64_t gotSt = hex_mac_jsc_status_json(fullSt.mutableBytes, needSt);
            assert(gotSt == needSt);
            id parsedSt = [NSJSONSerialization JSONObjectWithData:fullSt options:0 error:nil];
            assert([parsedSt isKindOfClass:[NSDictionary class]]);
        }

        // 7. Timeout isolation (never-settling Promise returns cleanly and does not poison idle queue).
        NSString *hangCode = @"__hex_exports.default = { transformations: { hang: { name: 'Hang', transform: () => new Promise(() => {}) }, ok: { name: 'Ok', transform: (t) => t + '!' } } };";
        assert(load_one(@"hex.config.ts", hangCode, hangCode, tmpDir, trustPath, &st) == 1);
        assert(run_tx(@"hang", @"hi", @"{}", 80, &out) == 0);
        assert([out containsString:@"timed out"]);
        assert(run_tx(@"ok", @"still", @"{}", 500, &out) == 1);
        assert([out isEqualToString:@"still!"]);

        // 8. Directory fingerprint ignores .d.ts and .md, changes on .ts edits.
        NSString *watchDir = [tmpDir stringByAppendingPathComponent:@"cfg"];
        [[NSFileManager defaultManager] createDirectoryAtPath:watchDir withIntermediateDirectories:YES attributes:nil error:nil];
        NSData *wd = [watchDir dataUsingEncoding:NSUTF8StringEncoding];
        uint64_t fp0 = hex_mac_jsc_dir_fingerprint(wd.bytes, wd.length);
        assert(fp0 == 0);
        [@"note" writeToFile:[watchDir stringByAppendingPathComponent:@"README.md"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        [@"declare const x: number;" writeToFile:[watchDir stringByAppendingPathComponent:@"hex.d.ts"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        assert(hex_mac_jsc_dir_fingerprint(wd.bytes, wd.length) == 0);
        [@"export default {}" writeToFile:[watchDir stringByAppendingPathComponent:@"hex.config.ts"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        uint64_t fp1 = hex_mac_jsc_dir_fingerprint(wd.bytes, wd.length);
        assert(fp1 != 0);
        [@"export default { a: 1 }" writeToFile:[watchDir stringByAppendingPathComponent:@"hex.config.ts"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        uint64_t fp2 = hex_mac_jsc_dir_fingerprint(wd.bytes, wd.length);
        assert(fp2 != fp1);

        // 9. AbortController, AbortSignal, and setTimeout/clearTimeout (no false-positive permissions).
        NSString *abortCode = @""
            "__hex_exports.default = { transformations: {\n"
            "  abortBasics: { name: 'AbortBasics', transform: () => {\n"
            "    const c = new AbortController();\n"
            "    const s = c.signal;\n"
            "    if (s.aborted !== false || s.reason !== undefined || s.onabort !== null) return 'bad-init';\n"
            "    s.throwIfAborted();\n"
            "    const seen = [];\n"
            "    const removed = () => seen.push('removed');\n"
            "    const kept = (e) => seen.push('kept:' + e.type + ':' + (e.target === s));\n"
            "    const onceFn = () => seen.push('once');\n"
            "    const objFn = { handleEvent(e) { seen.push('obj:' + e.type); } };\n"
            "    s.onabort = (e) => seen.push('onabort:' + e.type);\n"
            "    s.addEventListener('abort', removed);\n"
            "    s.removeEventListener('abort', removed);\n"
            "    s.addEventListener('abort', kept);\n"
            "    s.addEventListener('abort', kept);\n"
            "    s.addEventListener('abort', onceFn, { once: true });\n"
            "    s.addEventListener('abort', objFn);\n"
            "    c.abort();\n"
            "    const firstReason = s.reason;\n"
            "    c.abort('second');\n"
            "    s.addEventListener('abort', () => seen.push('late'));\n"
            "    if (!s.aborted || firstReason.name !== 'AbortError' || s.reason !== firstReason) return 'bad-abort';\n"
            "    let threwSame = false;\n"
            "    try { s.throwIfAborted(); } catch (e) { threwSame = (e === firstReason); }\n"
            "    if (!threwSame) return 'bad-throw';\n"
            "    const c2 = new AbortController();\n"
            "    c2.abort('custom-why');\n"
            "    if (c2.signal.reason !== 'custom-why') return 'bad-custom';\n"
            "    const sa1 = AbortSignal.abort();\n"
            "    const sa2 = AbortSignal.abort('pre');\n"
            "    if (!sa1.aborted || sa1.reason.name !== 'AbortError' || !sa2.aborted || sa2.reason !== 'pre') return 'bad-static';\n"
            "    let badCtor = false;\n"
            "    try { new AbortSignal(); } catch (e) { badCtor = e instanceof TypeError; }\n"
            "    let badTimeoutArg = false;\n"
            "    try { AbortSignal.timeout(-1); } catch (e) { badTimeoutArg = e instanceof TypeError; }\n"
            "    if (!badCtor || !badTimeoutArg) return 'bad-guards';\n"
            "    return seen.join(',');\n"
            "  } },\n"
            "  abortTimeout: { name: 'AbortTimeout', transform: () => new Promise((resolve) => {\n"
            "    const s = AbortSignal.timeout(30);\n"
            "    s.addEventListener('abort', () => resolve(s.aborted + ':' + s.reason.name), { once: true });\n"
            "  }) },\n"
            "  timers: { name: 'Timers', transform: () => new Promise((resolve) => {\n"
            "    let badStr = false;\n"
            "    try { setTimeout('1 + 1', 1); } catch (e) { badStr = e instanceof TypeError; }\n"
            "    let cancelled = false;\n"
            "    const t1 = setTimeout(() => { cancelled = true; }, 10);\n"
            "    clearTimeout(t1);\n"
            "    clearTimeout(undefined);\n"
            "    setTimeout((a, b) => resolve(`${badStr}:${cancelled}:${a}:${b}`), 35, 'hi', 42);\n"
            "  }) },\n"
            "  leavePending: { name: 'LeavePending', transform: () => {\n"
            "    setTimeout(() => { globalThis.__afterUnload = true; }, 40);\n"
            "    setTimeout(() => { globalThis.__afterUnload2 = true; }, 5000);\n"
            "    return 'scheduled';\n"
            "  } }\n"
            "} };\n";
        NSDictionary *abortSt = nil;
        assert(load_one(@"hex.config.ts", abortCode, abortCode, tmpDir, trustPath, &abortSt) == 1);
        assert(abortSt[@"permissions"] == nil);

        assert(run_tx(@"abortBasics", @"", @"{}", 1000, &out) == 1);
        assert([out isEqualToString:@"onabort:abort,kept:abort:true,once,obj:abort"]);

        assert(run_tx(@"abortTimeout", @"", @"{}", 1000, &out) == 1);
        assert([out isEqualToString:@"true:TimeoutError"]);

        assert(run_tx(@"timers", @"", @"{}", 1000, &out) == 1);
        assert([out isEqualToString:@"true:false:hi:42"]);

        // 10. Async cancellable fetch against a local loopback HTTP server (no external network).
        LoopbackServer srv;
        loopback_server_start(&srv);
        NSString *fetchCode = [NSString stringWithFormat:@""
            "const BASE = 'http://127.0.0.1:%u';\n"
            "__hex_exports.default = { transformations: {\n"
            "  preAbort: { name: 'PreAbort', transform: async () => {\n"
            "    const c = new AbortController();\n"
            "    c.abort();\n"
            "    let r1 = 'none';\n"
            "    try { await fetch(BASE + '/ok', { signal: c.signal }); } catch (e) { r1 = e.name; }\n"
            "    let r2 = 'none';\n"
            "    try { await fetch(BASE + '/ok', { signal: AbortSignal.abort('stop-now') }); } catch (e) { r2 = String(e); }\n"
            "    let r3 = 'none';\n"
            "    try { await fetch(BASE + '/ok', { signal: 'invalid' }); } catch (e) { r3 = e.name; }\n"
            "    return `${r1}:${r2}:${r3}`;\n"
            "  } },\n"
            "  okFetch: { name: 'OkFetch', transform: async (text) => {\n"
            "    const controller = new AbortController();\n"
            "    const timer = setTimeout(() => controller.abort(), 5000);\n"
            "    try {\n"
            "      const res = await fetch(BASE + '/ok', {\n"
            "        method: 'POST',\n"
            "        headers: { 'Content-Type': 'application/json' },\n"
            "        body: JSON.stringify({ text }),\n"
            "        signal: controller.signal,\n"
            "      });\n"
            "      return res.ok ? await res.text() : text;\n"
            "    } finally {\n"
            "      clearTimeout(timer);\n"
            "    }\n"
            "  } },\n"
            "  slowAbort: { name: 'SlowAbort', transform: async () => {\n"
            "    const controller = new AbortController();\n"
            "    const timer = setTimeout(() => controller.abort(), 60);\n"
            "    try {\n"
            "      await fetch(BASE + '/slow', { signal: controller.signal });\n"
            "      return 'unexpected-ok';\n"
            "    } catch (e) {\n"
            "      return e && e.name ? e.name : String(e);\n"
            "    } finally {\n"
            "      clearTimeout(timer);\n"
            "    }\n"
            "  } }\n"
            "} };\n", (unsigned)srv.port];
        NSDictionary *fetchSt = nil;
        assert(load_one(@"hex.config.ts", fetchCode, fetchCode, tmpDir, trustPath, &fetchSt) == 1);
        assert([fetchSt[@"permissions"][@"fetch"] boolValue] == YES);
        assert([fetchSt[@"permissions"][@"approved"] boolValue] == NO);

        // Pre-aborted fetch rejects immediately before reaching the native trust/network layer.
        assert(run_tx(@"preAbort", @"", @"{}", 1000, &out) == 1);
        assert([out isEqualToString:@"AbortError:stop-now:TypeError"]);

        // Unapproved fetch is still denied.
        assert(run_tx(@"okFetch", @"hi", @"{}", 1000, &out) == 0);
        assert([out containsString:@"needs approval"]);

        // Approve and run both normal (#4652 pattern) and mid-flight aborted fetches.
        NSString *fetchTrust = [NSString stringWithFormat:@"{\"approved\":\"%@\"}", fetchSt[@"permissions"][@"hash"]];
        assert([fetchTrust writeToFile:trustPath atomically:YES encoding:NSUTF8StringEncoding error:nil]);
        assert(load_one(@"hex.config.ts", fetchCode, fetchCode, tmpDir, trustPath, &fetchSt) == 1);
        assert([fetchSt[@"permissions"][@"approved"] boolValue] == YES);

        assert(run_tx(@"okFetch", @"hi", @"{}", 3000, &out) == 1);
        assert([out isEqualToString:@"hello-fetch"]);

        CFAbsoluteTime tf0 = CFAbsoluteTimeGetCurrent();
        assert(run_tx(@"slowAbort", @"", @"{}", 3000, &out) == 1);
        CFAbsoluteTime tfElapsed = CFAbsoluteTimeGetCurrent() - tf0;
        assert([out isEqualToString:@"AbortError"]);
        assert(tfElapsed < 0.5);

        loopback_server_stop(&srv);

        // 11. Unloading while timers are pending cancels cleanly without crashing under ASan/UBSan.
        assert(load_one(@"hex.config.ts", abortCode, abortCode, tmpDir, trustPath, &abortSt) == 1);
        assert(run_tx(@"leavePending", @"", @"{}", 1000, &out) == 1);
        assert([out isEqualToString:@"scheduled"]);
        hex_mac_jsc_unload();
        usleep(80 * 1000);

        [[NSFileManager defaultManager] removeItemAtPath:tmpDir error:nil];
        printf("ok: jsc_mac host checks (ASan + UBSan)\n");
    }
    return 0;
}
