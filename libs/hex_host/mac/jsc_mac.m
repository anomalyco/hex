// In-process sandboxed JavaScriptCore scripting host for `hex.config.ts` / `hex.config.js`.
// Uses Apple's built-in JavaScriptCore.framework (zero third-party deps, zero subprocesses).
// Each loaded config owns an isolated JSVirtualMachine + JSContext on a dedicated serial queue.
// Timeouts never block the caller (and never use private JSC APIs): a timed-out worker is marked
// poisoned so subsequent dictation returns immediately, and failed reloads keep last-good active.
#import "hex_host.h"
#import "jsc_runtime_js.h"
#import <Foundation/Foundation.h>
#import <JavaScriptCore/JavaScriptCore.h>
#include <dirent.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <string.h>
#include <sys/stat.h>

static const uint64_t kMaxBundleBytes = 4u * 1024u * 1024u;
static const uint64_t kMaxTrustBytes = 4096u;
static const uint64_t kMaxErrorBytes = 4096u;
static const uint64_t kMaxFetchBytes = 4u * 1024u * 1024u;
static const uint64_t kMaxWatchEntries = 4096u;
static const int kMaxWatchDepth = 8;
static const int kMaxPoisonedWorkers = 2;

static NSString *jsc_str_from_bytes(const uint8_t *p, uint64_t n) {
    if (!p || n == 0) return @"";
    if (n > (uint64_t)NSUIntegerMax) return nil;
    return [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding];
}

static uint64_t jsc_utf8_prefix_len(const uint8_t *bytes, uint64_t len, uint64_t cap) {
    if (len <= cap) return len;
    uint64_t n = cap;
    while (n > 0 && (bytes[n] & 0xC0u) == 0x80u) n--;
    return n;
}

// Copies `s` as UTF-8 into `out[0..cap]`, clamping on a valid UTF-8 boundary only when
// it cannot fit. Writes copied bytes to `out_len[0]` and the full required UTF-8 byte
// length to `out_len[1]` (when `out_len_cap >= 2`). Returns YES iff `s` fit in full.
static BOOL jsc_copy_out(NSString *s, uint8_t *out, uint64_t cap,
                         uint64_t *out_len, uint64_t out_len_cap, uint64_t *out_full) {
    NSData *d = [s dataUsingEncoding:NSUTF8StringEncoding];
    uint64_t full = d ? (uint64_t)d.length : 0;
    BOOL fit = (full == 0) || (out != NULL && full <= cap);
    uint64_t n = (out && d && cap > 0) ? jsc_utf8_prefix_len((const uint8_t *)d.bytes, full, cap) : 0;
    if (out && n > 0) memcpy(out, d.bytes, (size_t)n);
    if (out_len && out_len_cap > 0) out_len[0] = n;
    if (out_len && out_len_cap > 1) out_len[1] = full;
    if (out_full) *out_full = full;
    return fit;
}

static NSString *jsc_json_encode(id obj) {
    if (!obj) return @"{}";
    NSError *err = nil;
    NSData *d = [NSJSONSerialization dataWithJSONObject:obj options:0 error:&err];
    if (!d || err) return @"{}";
    return [[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding] ?: @"{}";
}

static NSString *jsc_truncate_err(NSString *s) {
    if (!s) return @"";
    if (s.length <= kMaxErrorBytes) return s;
    return [s substringToIndex:(NSUInteger)kMaxErrorBytes];
}

static NSString *jsc_format_exception(JSValue *exc, NSString *fallbackFile) {
    if (!exc || exc.isUndefined || exc.isNull) return @"Error: unknown script error";
    NSString *name = [exc[@"name"] isString] ? [exc[@"name"] toString] : @"Error";
    NSString *msg = [exc[@"message"] isString] ? [exc[@"message"] toString] : [exc toString];
    JSValue *lineV = exc[@"line"];
    JSValue *colV = exc[@"column"];
    NSString *src = [exc[@"sourceURL"] isString] ? [exc[@"sourceURL"] toString] : fallbackFile;
    if (lineV && lineV.isNumber) {
        int line = [lineV toInt32];
        int col = (colV && colV.isNumber) ? [colV toInt32] : 1;
        if (src.length > 0) {
            return [NSString stringWithFormat:@"%@: %@:%d:%d: %@", name, src, line, col, msg];
        }
        return [NSString stringWithFormat:@"%@: %d:%d: %@", name, line, col, msg];
    }
    return [NSString stringWithFormat:@"%@: %@", name, msg];
}

#import "jsc_trust_io.h"

// ---- Isolated worker & global state ----

@interface HexJscCallBox : NSObject {
@public
    os_unfair_lock lock;
    BOOL settled;
    BOOL ok;
    BOOL blockDone;
    BOOL countedPoison;
    NSString *value;
    dispatch_semaphore_t sem;
}
- (void)finishOk:(BOOL)isOk value:(NSString *)val;
@end

@implementation HexJscCallBox
- (instancetype)init {
    if ((self = [super init])) {
        lock = OS_UNFAIR_LOCK_INIT;
        sem = dispatch_semaphore_create(0);
    }
    return self;
}
- (void)finishOk:(BOOL)isOk value:(NSString *)val {
    BOOL signal = NO;
    os_unfair_lock_lock(&lock);
    if (!settled) {
        settled = YES;
        ok = isOk;
        value = [val copy] ?: @"";
        signal = YES;
    }
    os_unfair_lock_unlock(&lock);
    if (signal) dispatch_semaphore_signal(sem);
}
@end

@interface HexJscWorker : NSObject
@property (nonatomic, strong) dispatch_queue_t queue;
@property (nonatomic, strong) JSVirtualMachine *vm;
@property (nonatomic, strong) JSContext *ctx;
@property (nonatomic, strong) JSValue *host;
@property (nonatomic, strong) NSDictionary *registration;
@property (nonatomic, strong) NSDictionary *permissions;
@property (nonatomic, copy) NSString *entryName;
@property (nonatomic, assign) uint64_t generation;
@property (atomic, assign) BOOL poisoned;
@end

@implementation HexJscWorker
@end

static os_unfair_lock g_jsc_lock = OS_UNFAIR_LOCK_INIT;
static HexJscWorker *g_active = nil;
static uint64_t g_next_gen = 1;
static NSString *g_last_error = nil;
static _Atomic int g_poisoned_count = 0;

static NSString *jsc_build_status_locked(void) {
    NSMutableDictionary *st = [NSMutableDictionary dictionary];
    if (g_active) {
        st[@"hostState"] = @"active";
        st[@"activeGeneration"] = @(g_active.generation);
        st[@"configFile"] = g_active.entryName ?: @"";
        st[@"transformations"] = g_active.registration[@"transformations"] ?: @[];
        st[@"commands"] = g_active.registration[@"commands"] ?: @[];
        st[@"dictation"] = g_active.registration[@"dictation"] ?: @{};
        if (g_active.permissions) st[@"permissions"] = g_active.permissions;
    } else if (g_last_error.length > 0) {
        st[@"hostState"] = @"error";
        st[@"activeGeneration"] = @0;
        st[@"configFile"] = @"";
        st[@"transformations"] = @[];
        st[@"commands"] = @[];
    } else {
        st[@"hostState"] = @"notConfigured";
        st[@"activeGeneration"] = @0;
        st[@"configFile"] = @"";
        st[@"transformations"] = @[];
        st[@"commands"] = @[];
    }
    st[@"lastReloadError"] = g_last_error ?: @"";
    return jsc_json_encode(st);
}

static void jsc_install_console(JSContext *ctx) {
    void (^emit)(NSString *) = ^(NSString *prefix) {
        NSMutableArray<NSString *> *parts = [NSMutableArray array];
        for (JSValue *v in [JSContext currentArguments]) [parts addObject:[v toString] ?: @""];
        NSString *msg = [prefix stringByAppendingString:[parts componentsJoinedByString:@" "]];
        if (msg.length > 512) msg = [msg substringToIndex:512];
        fprintf(stderr, "[blood-hex:script] %s\n", msg.UTF8String ?: "");
    };
    ctx[@"console"] = @{
        @"log": ^{ emit(@""); }, @"info": ^{ emit(@""); }, @"debug": ^{ emit(@""); },
        @"warn": ^{ emit(@"warn: "); }, @"error": ^{ emit(@"error: "); },
    };
    [ctx evaluateScript:@"Object.freeze(globalThis.console);"];
}

static void jsc_box_block_exit(HexJscCallBox *box);
static void jsc_box_mark_timeout(HexJscCallBox *box, HexJscWorker *w);

static uint64_t jsc_fail_load(NSString *msg, uint8_t *out, uint64_t cap, uint64_t *out_len, uint64_t out_len_cap) {
    os_unfair_lock_lock(&g_jsc_lock);
    g_last_error = jsc_truncate_err(msg);
    NSString *st = jsc_build_status_locked();
    os_unfair_lock_unlock(&g_jsc_lock);
    (void)jsc_copy_out(st, out, cap, out_len, out_len_cap, NULL);
    return 0;
}

uint64_t hex_mac_jsc_load_bundle(const uint8_t *bundle_json, uint64_t bundle_len,
                                 const uint8_t *entry_name, uint64_t entry_len,
                                 const uint8_t *config_dir, uint64_t dir_len,
                                 const uint8_t *trust_path, uint64_t trust_len,
                                 uint64_t timeout_ms,
                                 uint8_t *status_out, uint64_t status_cap,
                                 uint64_t *out_len, uint64_t out_len_cap) {
    @autoreleasepool {
        if (bundle_len == 0 || bundle_len > kMaxBundleBytes)
            return jsc_fail_load(@"Error: invalid or oversized script bundle", status_out, status_cap, out_len, out_len_cap);
        if (atomic_load(&g_poisoned_count) >= kMaxPoisonedWorkers)
            return jsc_fail_load(@"Error: too many timed-out script workers still running", status_out, status_cap, out_len, out_len_cap);
        NSString *bundleStr = jsc_str_from_bytes(bundle_json, bundle_len);
        NSString *entryStr = jsc_str_from_bytes(entry_name, entry_len);
        NSString *dirStr = jsc_str_from_bytes(config_dir, dir_len) ?: @"";
        NSString *trustStr = jsc_str_from_bytes(trust_path, trust_len) ?: @"";
        NSData *bData = [bundleStr dataUsingEncoding:NSUTF8StringEncoding];
        id parsed = bData ? [NSJSONSerialization JSONObjectWithData:bData options:0 error:nil] : nil;
        if (![parsed isKindOfClass:[NSArray class]] || entryStr.length == 0)
            return jsc_fail_load(@"Error: malformed script bundle JSON", status_out, status_cap, out_len, out_len_cap);

        BOOL approved = NO;
        NSString *hash = @"";
        NSDictionary *perms = jsc_scan_permissions((NSArray *)parsed, trustStr, &approved, &hash);
        if (timeout_ms == 0) timeout_ms = 2000;
        if (timeout_ms > 60000) timeout_ms = 60000;

        HexJscWorker *cand = [[HexJscWorker alloc] init];
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0);
        cand.queue = dispatch_queue_create("com.kitlangton.blood-hex.jsc", attr);
        cand.entryName = entryStr;
        cand.permissions = perms;

        HexJscCallBox *box = [[HexJscCallBox alloc] init];
        dispatch_async(cand.queue, ^{
            @autoreleasepool {
                JSVirtualMachine *vm = [[JSVirtualMachine alloc] init];
                JSContext *ctx = [[JSContext alloc] initWithVirtualMachine:vm];
                __block NSString *lastExc = nil;
                ctx.exceptionHandler = ^(__unused JSContext *c, JSValue *exc) {
                    lastExc = jsc_format_exception(exc, entryStr);
                };
                jsc_install_console(ctx);

                // Ensure no ambient Node/CommonJS globals exist.
                ctx[@"process"] = [JSValue valueWithUndefinedInContext:ctx];
                ctx[@"require"] = [JSValue valueWithUndefinedInContext:ctx];
                ctx[@"module"] = [JSValue valueWithUndefinedInContext:ctx];
                ctx[@"exports"] = [JSValue valueWithUndefinedInContext:ctx];

                JSValue *initFn = [ctx evaluateScript:kHexJscBootstrapJS withSourceURL:[NSURL URLWithString:@"hex://bootstrap.js"]];
                if (lastExc || !initFn || initFn.isUndefined) {
                    [box finishOk:NO value:lastExc ?: @"Error: failed to initialize JS bootstrap"];
                    return;
                }

                NSString *(^nativeExec)(int, NSString *, NSString *, NSString *) =
                    ^NSString *(int isShell, NSString *file, NSString *argsJ, NSString *optsJ) {
                        return jsc_native_exec(approved, hash, dirStr, isShell, file, argsJ, optsJ);
                    };
                NSString *(^nativeFetch)(NSString *, NSString *, NSString *, NSString *, int) =
                    ^NSString *(NSString *u, NSString *m, NSString *h, NSString *b, int hb) {
                        return jsc_native_fetch(approved, hash, u, m, h, b, hb);
                    };
                __weak JSContext *weakCtx = ctx;
                JSValue *(^nativeCompile)(NSString *, NSString *) = ^JSValue *(NSString *modName, NSString *code) {
                    JSContext *sc = weakCtx;
                    if (!sc) return nil;
                    // Keep line 1 aligned with the user's file by putting the wrapper header on the same line.
                    NSString *wrapped = [NSString stringWithFormat:@"(function(__hex_import, __hex_exports){ 'use strict'; %@\n})", code];
                    JSValue *fn = [sc evaluateScript:wrapped withSourceURL:[NSURL URLWithString:modName]];
                    if (sc.exception) return nil;
                    return fn;
                };

                // JSC requires a non-nil exceptionHandler; restore the default setter so exceptions propagate.
                ctx.exceptionHandler = ^(JSContext *c, JSValue *exc) {
                    if (!lastExc) lastExc = jsc_format_exception(exc, entryStr);
                    c.exception = exc;
                };
                JSValue *host = [initFn callWithArguments:@[ nativeExec, nativeFetch, nativeCompile, bundleStr, entryStr ]];
                if (ctx.exception || lastExc) {
                    NSString *err = lastExc ?: jsc_format_exception(ctx.exception, entryStr);
                    ctx.exception = nil;
                    [box finishOk:NO value:err];
                    return;
                }
                ctx.exceptionHandler = ^(JSContext *c, JSValue *exc) { c.exception = exc; };
                NSString *regJson = [host[@"registrationJson"] toString];
                NSData *regData = [regJson dataUsingEncoding:NSUTF8StringEncoding];
                id regObj = regData ? [NSJSONSerialization JSONObjectWithData:regData options:0 error:nil] : nil;
                if (![regObj isKindOfClass:[NSDictionary class]]) {
                    [box finishOk:NO value:@"Error: invalid registration output"];
                    return;
                }
                cand.vm = vm;
                cand.ctx = ctx;
                cand.host = host;
                cand.registration = (NSDictionary *)regObj;
                [box finishOk:YES value:@"ok"];
            }
            jsc_box_block_exit(box);
        });

        long waited = dispatch_semaphore_wait(box->sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(timeout_ms * NSEC_PER_MSEC)));
        if (waited != 0) {
            jsc_box_mark_timeout(box, cand);
            NSString *msg = [NSString stringWithFormat:@"Error: config load timed out after %llu ms", timeout_ms];
            [box finishOk:NO value:msg];
            return jsc_fail_load(msg, status_out, status_cap, out_len, out_len_cap);
        }

        os_unfair_lock_lock(&box->lock);
        BOOL ok = box->ok;
        NSString *val = box->value;
        os_unfair_lock_unlock(&box->lock);

        os_unfair_lock_lock(&g_jsc_lock);
        if (ok) {
            cand.generation = g_next_gen++;
            g_active = cand;
            g_last_error = nil;
        } else {
            g_last_error = jsc_truncate_err(val);
        }
        NSString *st = jsc_build_status_locked();
        os_unfair_lock_unlock(&g_jsc_lock);
        (void)jsc_copy_out(st, status_out, status_cap, out_len, out_len_cap, NULL);
        return ok ? 1 : 0;
    }
}

void hex_mac_jsc_unload(void) {
    @autoreleasepool {
        os_unfair_lock_lock(&g_jsc_lock);
        g_active = nil;
        g_last_error = nil;
        os_unfair_lock_unlock(&g_jsc_lock);
    }
}

void hex_mac_jsc_set_error(const uint8_t *err, uint64_t err_len) {
    @autoreleasepool {
        NSString *msg = jsc_str_from_bytes(err, err_len) ?: @"Error: reload failed";
        os_unfair_lock_lock(&g_jsc_lock);
        g_last_error = jsc_truncate_err(msg);
        os_unfair_lock_unlock(&g_jsc_lock);
    }
}

// Returns the full UTF-8 byte length of the status JSON. When the return value exceeds
// `cap`, callers must retry with a buffer of at least that many bytes.
uint64_t hex_mac_jsc_status_json(uint8_t *out, uint64_t cap) {
    @autoreleasepool {
        os_unfair_lock_lock(&g_jsc_lock);
        NSString *st = jsc_build_status_locked();
        os_unfair_lock_unlock(&g_jsc_lock);
        uint64_t full = 0;
        (void)jsc_copy_out(st, out, cap, NULL, 0, &full);
        return full;
    }
}

static void jsc_box_block_exit(HexJscCallBox *box) {
    BOOL dec = NO;
    os_unfair_lock_lock(&box->lock);
    box->blockDone = YES;
    if (box->countedPoison) { box->countedPoison = NO; dec = YES; }
    os_unfair_lock_unlock(&box->lock);
    if (dec) atomic_fetch_sub(&g_poisoned_count, 1);
}

static void jsc_box_mark_timeout(HexJscCallBox *box, HexJscWorker *w) {
    BOOL inc = NO;
    os_unfair_lock_lock(&box->lock);
    if (!box->blockDone && !box->countedPoison) {
        box->countedPoison = YES;
        inc = YES;
    }
    os_unfair_lock_unlock(&box->lock);
    if (inc) {
        w.poisoned = YES;
        atomic_fetch_add(&g_poisoned_count, 1);
    }
}

static uint64_t jsc_invoke(NSString *method, NSArray *args, uint64_t timeout_ms,
                           uint8_t *out, uint64_t out_cap, uint64_t *out_len, uint64_t out_len_cap) {
    os_unfair_lock_lock(&g_jsc_lock);
    HexJscWorker *w = g_active;
    os_unfair_lock_unlock(&g_jsc_lock);
    if (!w) {
        (void)jsc_copy_out(@"Error: no script config loaded", out, out_cap, out_len, out_len_cap, NULL);
        return 0;
    }
    if (w.poisoned) {
        (void)jsc_copy_out(@"Error: script worker busy after previous timeout; reload config", out, out_cap, out_len, out_len_cap, NULL);
        return 0;
    }
    if (timeout_ms == 0) timeout_ms = 500;
    if (timeout_ms > 60000) timeout_ms = 60000;

    HexJscCallBox *box = [[HexJscCallBox alloc] init];
    dispatch_async(w.queue, ^{
        @autoreleasepool {
            if (w.poisoned) {
                [box finishOk:NO value:@"Error: script worker poisoned"];
                return;
            }
            void (^done)(BOOL, NSString *) = ^(BOOL ok, NSString *val) {
                [box finishOk:ok value:val];
            };
            NSMutableArray *fullArgs = [args mutableCopy];
            [fullArgs addObject:done];
            w.ctx.exception = nil;
            [w.host invokeMethod:method withArguments:fullArgs];
            if (w.ctx.exception) {
                NSString *err = jsc_format_exception(w.ctx.exception, w.entryName);
                w.ctx.exception = nil;
                [box finishOk:NO value:err];
            }
        }
        jsc_box_block_exit(box);
    });

    long waited = dispatch_semaphore_wait(box->sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(timeout_ms * NSEC_PER_MSEC)));
    if (waited != 0) {
        jsc_box_mark_timeout(box, w);
        NSString *msg = [NSString stringWithFormat:@"Error: timed out after %llu ms", timeout_ms];
        [box finishOk:NO value:msg];
        os_unfair_lock_lock(&g_jsc_lock);
        g_last_error = msg;
        os_unfair_lock_unlock(&g_jsc_lock);
        (void)jsc_copy_out(msg, out, out_cap, out_len, out_len_cap, NULL);
        return 0;
    }

    os_unfair_lock_lock(&box->lock);
    BOOL ok = box->ok;
    NSString *val = box->value;
    os_unfair_lock_unlock(&box->lock);
    if (ok) {
        uint64_t need = 0;
        if (!jsc_copy_out(val, out, out_cap, out_len, out_len_cap, &need)) {
            NSString *msg = [NSString stringWithFormat:
                @"Error: script output (%llu bytes) exceeded %llu-byte buffer", need, out_cap];
            (void)jsc_copy_out(msg, out, out_cap, out_len, out_len_cap, NULL);
            if (out_len && out_len_cap > 1) out_len[1] = need;
            return 0;
        }
        return 1;
    }
    (void)jsc_copy_out(val, out, out_cap, out_len, out_len_cap, NULL);
    return 0;
}

uint64_t hex_mac_jsc_transform(const uint8_t *id, uint64_t id_len,
                               const uint8_t *text, uint64_t text_len,
                               const uint8_t *ctx_json, uint64_t ctx_len,
                               uint64_t timeout_ms,
                               uint8_t *out, uint64_t out_cap,
                               uint64_t *out_len, uint64_t out_len_cap) {
    @autoreleasepool {
        NSString *idStr = jsc_str_from_bytes(id, id_len);
        NSString *textStr = jsc_str_from_bytes(text, text_len) ?: @"";
        NSString *ctxStr = jsc_str_from_bytes(ctx_json, ctx_len) ?: @"{}";
        if (idStr.length == 0) {
            (void)jsc_copy_out(@"Error: empty transformation id", out, out_cap, out_len, out_len_cap, NULL);
            return 0;
        }
        return jsc_invoke(@"runTransform", @[ idStr, textStr, ctxStr ], timeout_ms, out, out_cap, out_len, out_len_cap);
    }
}

uint64_t hex_mac_jsc_match_command(const uint8_t *phrase, uint64_t phrase_len,
                                   const uint8_t *ctx_json, uint64_t ctx_len,
                                   uint64_t timeout_ms,
                                   uint8_t *out, uint64_t out_cap,
                                   uint64_t *out_len, uint64_t out_len_cap) {
    @autoreleasepool {
        NSString *phraseStr = jsc_str_from_bytes(phrase, phrase_len) ?: @"";
        NSString *ctxStr = jsc_str_from_bytes(ctx_json, ctx_len) ?: @"{}";
        return jsc_invoke(@"runCommand", @[ phraseStr, ctxStr ], timeout_ms, out, out_cap, out_len, out_len_cap);
    }
}

// ---- Bounded directory mtime/size fingerprint for live hot reload ----

static BOOL jsc_is_watched_name(const char *name) {
    size_t n = strlen(name);
    if (n >= 5 && strcasecmp(name + n - 5, ".d.ts") == 0) return NO;
    if (n >= 6 && strcasecmp(name + n - 6, ".d.mts") == 0) return NO;
    if (n >= 3 && (strcasecmp(name + n - 3, ".ts") == 0 || strcasecmp(name + n - 3, ".js") == 0)) return YES;
    if (n >= 4 && (strcasecmp(name + n - 4, ".mts") == 0 || strcasecmp(name + n - 4, ".mjs") == 0)) return YES;
    if (n >= 5 && strcasecmp(name + n - 5, ".json") == 0) return YES;
    return NO;
}

static uint64_t jsc_fnv_mix(uint64_t h, const void *data, size_t len) {
    const uint8_t *p = (const uint8_t *)data;
    for (size_t i = 0; i < len; i++) {
        h ^= (uint64_t)p[i];
        h *= 1099511628211ULL;
    }
    return h;
}

static void jsc_walk_fp(const char *dir, const char *rel, int depth, uint64_t *entries, uint64_t *acc) {
    if (depth > kMaxWatchDepth || *entries >= kMaxWatchEntries) return;
    DIR *dp = opendir(dir);
    if (!dp) return;
    struct dirent *de;
    char full[PATH_MAX];
    char subrel[PATH_MAX];
    while ((de = readdir(dp)) != NULL && *entries < kMaxWatchEntries) {
        if (de->d_name[0] == '.') continue;
        if (strcmp(de->d_name, "node_modules") == 0) continue;
        int fn = snprintf(full, sizeof(full), "%s/%s", dir, de->d_name);
        int rn = rel[0] ? snprintf(subrel, sizeof(subrel), "%s/%s", rel, de->d_name)
                        : snprintf(subrel, sizeof(subrel), "%s", de->d_name);
        if (fn <= 0 || (size_t)fn >= sizeof(full) || rn <= 0 || (size_t)rn >= sizeof(subrel)) continue;
        struct stat st;
        if (lstat(full, &st) != 0) continue;
        (*entries)++;
        if (S_ISDIR(st.st_mode)) {
            jsc_walk_fp(full, subrel, depth + 1, entries, acc);
        } else if (S_ISREG(st.st_mode) && jsc_is_watched_name(de->d_name)) {
            uint64_t h = 14695981039346656037ULL;
            h = jsc_fnv_mix(h, subrel, strlen(subrel));
            uint64_t sz = (uint64_t)st.st_size;
            uint64_t sec = (uint64_t)st.st_mtimespec.tv_sec;
            uint64_t nsec = (uint64_t)st.st_mtimespec.tv_nsec;
            h = jsc_fnv_mix(h, &sz, sizeof(sz));
            h = jsc_fnv_mix(h, &sec, sizeof(sec));
            h = jsc_fnv_mix(h, &nsec, sizeof(nsec));
            // Commutative combine so readdir order never causes spurious reloads.
            *acc += (h | 1ULL);
        }
    }
    closedir(dp);
}

uint64_t hex_mac_jsc_dir_fingerprint(const uint8_t *dir_path, uint64_t dir_len) {
    @autoreleasepool {
        NSString *dir = jsc_str_from_bytes(dir_path, dir_len);
        if (dir.length == 0) return 0;
        const char *cdir = dir.fileSystemRepresentation;
        struct stat st;
        if (stat(cdir, &st) != 0 || !S_ISDIR(st.st_mode)) return 0;
        uint64_t entries = 0;
        uint64_t acc = 0;
        jsc_walk_fp(cdir, "", 0, &entries, &acc);
        return acc;
    }
}
