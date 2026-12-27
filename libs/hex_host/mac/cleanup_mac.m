// Thin CoreML CPU-only shim for CleanupTaggerV3 (`cleanup-v3` ModernBERT 5-head int8 tagger).
// Zero business logic: tokenization, CRF, safety vetoes, punctuation, casing, and ITN live in pure Blood.
#import <CommonCrypto/CommonDigest.h>
#import <CoreML/CoreML.h>
#import <Foundation/Foundation.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include "hex_host.h"
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static NSString *g_cleanup_last_err = @"";

#define HEX_CLEANUP_PAD_ID       ((int32_t)50283)
#define HEX_CLEANUP_SLOW_NS      30000000uLL
#define HEX_CLEANUP_WARM_IDLE_NS (30uLL * 1000000000uLL)

static atomic_uint_fast64_t g_cleanup_last_used_ns = 0;
static atomic_uint_fast64_t g_cleanup_last_warm_ns = 0;
static pthread_mutex_t      g_cleanup_weight_mu = PTHREAD_MUTEX_INITIALIZER;
static char                 g_cleanup_weight_path[1024];

static void cleanup_note_used(void) {
    atomic_store_explicit(&g_cleanup_last_used_ns, hex_mac_now_ns(), memory_order_release);
}

static void cleanup_cache_weight_path(NSURL *modelUrl) {
    if (!modelUrl || !modelUrl.isFileURL || !modelUrl.path) return;
    NSString *wPath = [modelUrl.path stringByAppendingPathComponent:@"weights/weight.bin"];
    if (![[NSFileManager defaultManager] fileExistsAtPath:wPath]) return;
    const char *fs = wPath.fileSystemRepresentation;
    if (!fs) return;
    size_t n = strlen(fs);
    if (n == 0 || n >= sizeof(g_cleanup_weight_path)) return;
    pthread_mutex_lock(&g_cleanup_weight_mu);
    memcpy(g_cleanup_weight_path, fs, n + 1);
    pthread_mutex_unlock(&g_cleanup_weight_mu);
}

static uint64_t cleanup_bucket_len(uint64_t len) {
    const char *env = getenv("BLOOD_HEX_CLEANUP_BUCKET");
    if (env && strcmp(env, "0") == 0) return len;
    if (len <= 16)  return 16;
    if (len <= 32)  return 32;
    if (len <= 64)  return 64;
    if (len <= 128) return 128;
    if (len <= 256) return 256;
    return 512;
}

// Warm through the same input builder and validate all five heads for every shape.
static BOOL warm_cleanup_buckets(MLModel *model) {
    const uint64_t handle = (uint64_t)(uintptr_t)(__bridge void *)model;
    int32_t ids[512];
    for (NSUInteger i = 0; i < 512; i++) ids[i] = 1;
    __attribute__((objc_precise_lifetime)) NSMutableData *scratch = [NSMutableData dataWithLength:512 * (15 + 64 + 64 + 4 + 11) * sizeof(float)];
    float *action = scratch.mutableBytes;
    float *left = action + 512 * 15;
    float *right = left + 512 * 64;
    float *casing = right + 512 * 64;
    float *span = casing + 512 * 4;
    for (uint64_t len = 16; len <= 512; len *= 2) {
        if (!hex_mac_cleanup_run_v3(handle, ids, len, action, len * 15, left, len * 64,
                                    right, len * 64, casing, len * 4, span, len * 11)) {
            @synchronized(@"hex_cleanup_err") {
                g_cleanup_last_err = [NSString stringWithFormat:@"warm-up (%llu tokens): %@", len, g_cleanup_last_err];
            }
            return NO;
        }
    }
    return YES;
}

static void set_cleanup_err(NSString *msg) {
    @synchronized(@"hex_cleanup_err") {
        g_cleanup_last_err = msg ? [msg copy] : @"";
    }
}

uint64_t hex_mac_cleanup_last_error(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0) return 0;
    NSString *copy = @"";
    @synchronized(@"hex_cleanup_err") {
        copy = g_cleanup_last_err;
    }
    NSData *utf8 = [copy dataUsingEncoding:NSUTF8StringEncoding];
    if (!utf8 || utf8.length == 0) return 0;
    uint64_t n = hex_utf8_safe_prefix((const char *)utf8.bytes, (uint64_t)utf8.length, cap);
    if (n > 0) memcpy(out, utf8.bytes, (size_t)n);
    return n;
}

static NSString *mlpackage_cache_key(NSString *pkgPath) {
    NSString *canon = [pkgPath stringByResolvingSymlinksInPath];
    if (canon.length == 0) return nil;
    NSFileManager *fm = [NSFileManager defaultManager];
    NSDirectoryEnumerator<NSString *> *en = [fm enumeratorAtPath:canon];
    if (!en) return nil;
    NSMutableArray<NSString *> *rels = [NSMutableArray array];
    NSString *rel = nil;
    while ((rel = [en nextObject]) != nil) {
        [rels addObject:rel];
    }
    if (rels.count == 0) return nil;
    [rels sortUsingSelector:@selector(compare:)];
    CC_SHA256_CTX ctx;
    CC_SHA256_Init(&ctx);
    const char *cp = canon.fileSystemRepresentation;
    if (!cp) return nil;
    CC_SHA256_Update(&ctx, cp, (CC_LONG)strlen(cp) + 1);
    for (NSString *r in rels) {
        NSString *full = [canon stringByAppendingPathComponent:r];
        const char *fp = full.fileSystemRepresentation;
        struct stat st;
        if (!fp || lstat(fp, &st) != 0) return nil;
        const char *rp = r.UTF8String;
        if (!rp) return nil;
        CC_SHA256_Update(&ctx, rp, (CC_LONG)strlen(rp) + 1);
        uint64_t meta[7] = {
            (uint64_t)st.st_mode, (uint64_t)st.st_size, (uint64_t)st.st_ino,
            (uint64_t)st.st_mtimespec.tv_sec, (uint64_t)st.st_mtimespec.tv_nsec,
            (uint64_t)st.st_ctimespec.tv_sec, (uint64_t)st.st_ctimespec.tv_nsec,
        };
        CC_SHA256_Update(&ctx, meta, (CC_LONG)sizeof(meta));
    }
    unsigned char digest[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256_Final(digest, &ctx);
    NSMutableString *hex = [NSMutableString stringWithCapacity:32];
    for (int i = 0; i < 16; i++) [hex appendFormat:@"%02x", digest[i]];
    return hex;
}

static NSURL *resolve_v3_model_url(NSString *folderPath, BOOL bypassCache, BOOL *fromCacheOut, NSError **errOut) {
    if (fromCacheOut) *fromCacheOut = NO;
    NSFileManager *fm = [NSFileManager defaultManager];
    NSArray<NSString *> *entries = [fm contentsOfDirectoryAtPath:folderPath error:errOut];
    if (!entries) return nil;
    // Prefer an already-compiled CleanupTaggerV3*.mlmodelc bundle (shared with Hex, zero compile lag).
    NSArray<NSString *> *sorted = [entries sortedArrayUsingSelector:@selector(compare:)];
    for (NSString *name in sorted) {
        if ([name hasPrefix:@"CleanupTaggerV3"] && [name hasSuffix:@".mlmodelc"]) {
            return [NSURL fileURLWithPath:[folderPath stringByAppendingPathComponent:name]];
        }
    }
    NSString *pkgPath = [folderPath stringByAppendingPathComponent:@"CleanupTaggerV3.mlpackage"];
    if ([fm fileExistsAtPath:pkgPath]) {
        // Strict read-only rule: never write inside ~/Library/Application Support/hex/.
        // Cache any compiled fallback strictly inside $BLOOD_HEX_HOME/cache or NSTemporaryDirectory().
        const char *bhHome = getenv("BLOOD_HEX_HOME");
        NSString *cacheDir = (bhHome && bhHome[0] != '\0')
            ? [[NSString stringWithUTF8String:bhHome] stringByAppendingPathComponent:@"cache"]
            : [NSTemporaryDirectory() stringByAppendingPathComponent:@"blood-hex-cache"];
        NSString *key = mlpackage_cache_key(pkgPath);
        NSString *destName = key ? [NSString stringWithFormat:@"CleanupTaggerV3.%@.blood.mlmodelc", key] : nil;
        NSString *destPath = destName ? [cacheDir stringByAppendingPathComponent:destName] : nil;
        NSURL *dest = destPath ? [NSURL fileURLWithPath:destPath] : nil;
        if (!bypassCache && destPath) {
            struct stat dstSt;
            const char *dp = destPath.fileSystemRepresentation;
            if (dp && lstat(dp, &dstSt) == 0 && S_ISDIR(dstSt.st_mode)) {
                NSArray<NSString *> *cachedItems = [fm contentsOfDirectoryAtPath:destPath error:nil];
                if (cachedItems.count > 0) {
                    if (fromCacheOut) *fromCacheOut = YES;
                    return dest;
                }
            }
        }
        NSURL *pkgUrl = [NSURL fileURLWithPath:pkgPath];
        NSURL *compiledTmp = [MLModel compileModelAtURL:pkgUrl error:errOut];
        if (!compiledTmp) return nil;
        if (!dest) return compiledTmp;
        [fm createDirectoryAtPath:cacheDir withIntermediateDirectories:YES attributes:nil error:nil];
        if ([fm moveItemAtURL:compiledTmp toURL:dest error:nil]) {
            return dest;
        }
        return compiledTmp;
    }
    if (errOut) {
        *errOut = [NSError errorWithDomain:@"BloodHexCleanup" code:1
                                  userInfo:@{NSLocalizedDescriptionKey: @"CleanupTaggerV3 model not found in folder"}];
    }
    return nil;
}

static NSString *copy_cleanup_err(void) {
    @synchronized(@"hex_cleanup_err") {
        return g_cleanup_last_err ? [g_cleanup_last_err copy] : @"";
    }
}

static MLModel *load_and_warm_cleanup_model(NSString *path, NSString **errMsgOut) {
    NSError *err = nil;
    BOOL fromCache = NO;
    NSURL *modelUrl = resolve_v3_model_url(path, NO, &fromCache, &err);
    if (!modelUrl) {
        NSString *msg = err.localizedDescription ?: @"failed to locate CleanupTaggerV3";
        set_cleanup_err(msg);
        if (errMsgOut) *errMsgOut = msg;
        return nil;
    }
    MLModelConfiguration *cfg = [[MLModelConfiguration alloc] init];
    // CPU-only matches Hex: int8 weights stay mmap'd and a chunk runs in ~1-6 ms
    // (Neural Engine is 3-4x slower and takes ~8 s to load).
    cfg.computeUnits = MLComputeUnitsCPUOnly;
    MLModel *model = [MLModel modelWithContentsOfURL:modelUrl configuration:cfg error:&err];
    if (!model && fromCache) {
        [[NSFileManager defaultManager] removeItemAtURL:modelUrl error:nil];
        err = nil;
        modelUrl = resolve_v3_model_url(path, YES, NULL, &err);
        if (modelUrl) model = [MLModel modelWithContentsOfURL:modelUrl configuration:cfg error:&err];
    }
    if (!model) {
        NSString *msg = err.localizedDescription ?: @"failed to load CleanupTaggerV3 MLModel";
        set_cleanup_err(msg);
        if (errMsgOut) *errMsgOut = msg;
        return nil;
    }
    if (!warm_cleanup_buckets(model)) {
        if (errMsgOut) *errMsgOut = copy_cleanup_err();
        return nil;
    }
    cleanup_cache_weight_path(modelUrl);
    cleanup_note_used();
    set_cleanup_err(@"");
    return model;
}

@interface HexCleanupLoader : NSObject {
@public
    atomic_int state; // 0 = loading, 1 = ready, 2 = failed
}
@property (nonatomic, strong) MLModel *model;
@property (nonatomic, copy) NSString *errorMessage;
@end

@implementation HexCleanupLoader
@end

uint64_t hex_mac_cleanup_open(const uint8_t *folder, uint64_t folder_len) {
    if (!folder || folder_len == 0) {
        set_cleanup_err(@"empty cleanup folder path");
        return 0;
    }
    @autoreleasepool {
        NSString *path = [[NSString alloc] initWithBytes:folder length:(NSUInteger)folder_len encoding:NSUTF8StringEncoding];
        if (!path || path.length == 0) {
            set_cleanup_err(@"invalid utf-8 folder path");
            return 0;
        }
        // Keep CLI/test open synchronous on a utility queue so warm-up completes before return.
        __block MLModel *model = nil;
        dispatch_group_t warm = dispatch_group_create();
        dispatch_group_async(warm, dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            @autoreleasepool { model = load_and_warm_cleanup_model(path, NULL); }
        });
        dispatch_group_wait(warm, DISPATCH_TIME_FOREVER);
        if (!model) return 0;
        return (uint64_t)(uintptr_t)CFBridgingRetain(model);
    }
}

uint64_t hex_mac_cleanup_open_async(const uint8_t *folder, uint64_t folder_len) {
    if (!folder || folder_len == 0) {
        set_cleanup_err(@"empty cleanup folder path");
        return 0;
    }
    @autoreleasepool {
        NSString *path = [[NSString alloc] initWithBytes:folder length:(NSUInteger)folder_len encoding:NSUTF8StringEncoding];
        if (!path || path.length == 0) {
            set_cleanup_err(@"invalid utf-8 folder path");
            return 0;
        }
        HexCleanupLoader *loader = [[HexCleanupLoader alloc] init];
        atomic_init(&loader->state, 0);
        // Strong capture keeps loader alive even if the caller closes its handle mid-load.
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            @autoreleasepool {
                NSString *errMsg = nil;
                MLModel *m = load_and_warm_cleanup_model(path, &errMsg);
                if (m) {
                    loader.model = m;
                    atomic_store_explicit(&loader->state, 1, memory_order_release);
                } else {
                    loader.errorMessage = errMsg ?: @"failed to initialize CleanupTaggerV3";
                    atomic_store_explicit(&loader->state, 2, memory_order_release);
                }
            }
        });
        return (uint64_t)(uintptr_t)CFBridgingRetain(loader);
    }
}

uint64_t hex_mac_cleanup_poll(uint64_t loader_handle, uint64_t *out_handle, uint64_t out_cap) {
    if (!out_handle || out_cap < 1) {
        set_cleanup_err(@"invalid cleanup poll output buffer");
        return 2;
    }
    out_handle[0] = 0;
    if (loader_handle == 0) return 2;
    HexCleanupLoader *loader = (__bridge HexCleanupLoader *)(void *)(uintptr_t)loader_handle;
    int st = atomic_load_explicit(&loader->state, memory_order_acquire);
    if (st == 0) return 0;
    if (st == 1) {
        MLModel *m = loader.model;
        if (!m) {
            set_cleanup_err(@"cleanup model already consumed");
            return 2;
        }
        loader.model = nil;
        out_handle[0] = (uint64_t)(uintptr_t)CFBridgingRetain(m);
        return 1;
    }
    set_cleanup_err(loader.errorMessage ?: @"failed to initialize CleanupTaggerV3");
    return 2;
}

uint64_t hex_mac_cleanup_loader_close(uint64_t loader_handle) {
    if (loader_handle == 0) return 0;
    @autoreleasepool {
        CFBridgingRelease((CFTypeRef)(uintptr_t)loader_handle);
    }
    return 1;
}

static BOOL copy_head_tensor(id<MLFeatureProvider> outFeat, NSString *name,
                             NSUInteger length, NSUInteger classes, float *dst) {
    MLFeatureValue *fv = [outFeat featureValueForName:name];
    MLMultiArray *arr = fv ? fv.multiArrayValue : nil;
    if (!arr || arr.shape.count != 3) {
        set_cleanup_err([NSString stringWithFormat:@"missing or bad-rank tensor %@", name]);
        return NO;
    }
    NSUInteger s1 = arr.shape[1].unsignedIntegerValue;
    NSUInteger s2 = arr.shape[2].unsignedIntegerValue;
    if (s1 < length || s2 != classes) {
        set_cleanup_err([NSString stringWithFormat:@"tensor %@ shape mismatch [%lu,%lu] vs [%lu,%lu]",
                         name, (unsigned long)s1, (unsigned long)s2,
                         (unsigned long)length, (unsigned long)classes]);
        return NO;
    }
    NSInteger st1 = arr.strides[1].integerValue;
    NSInteger st2 = arr.strides[2].integerValue;
    MLMultiArrayDataType dt = arr.dataType;

    __block BOOL ok = YES;
    if (@available(macOS 12.3, *)) {
        [arr getBytesWithHandler:^(const void *bytes, NSInteger size) {
            (void)size;
            if (dt == MLMultiArrayDataTypeFloat32) {
                const float *src = (const float *)bytes;
                for (NSUInteger t = 0; t < length; t++) {
                    NSInteger row = (NSInteger)t * st1;
                    float *drow = dst + t * classes;
                    if (st2 == 1) {
                        memcpy(drow, src + row, classes * sizeof(float));
                    } else {
                        for (NSUInteger c = 0; c < classes; c++) {
                            drow[c] = src[row + (NSInteger)c * st2];
                        }
                    }
                }
            } else if (dt == MLMultiArrayDataTypeFloat16) {
                const _Float16 *src = (const _Float16 *)bytes;
                for (NSUInteger t = 0; t < length; t++) {
                    NSInteger row = (NSInteger)t * st1;
                    float *drow = dst + t * classes;
                    for (NSUInteger c = 0; c < classes; c++) {
                        drow[c] = (float)src[row + (NSInteger)c * st2];
                    }
                }
            } else {
                ok = NO;
            }
        }];
    } else {
        ok = NO;
    }
    if (!ok) {
        set_cleanup_err([NSString stringWithFormat:@"unsupported dtype for tensor %@", name]);
    }
    return ok;
}

// A stuck prediction must not hold up paste. Only retain CoreML-owned objects
// in the job: the Blood arena and all output buffers can disappear on timeout.
// Allow one live prediction at a time so a stuck job cannot accumulate queued inputs.
#define HEX_CLEANUP_HEAD_TOTAL (15u + 64u + 64u + 4u + 11u)

static dispatch_semaphore_t cleanup_predict_sema(void) {
    static dispatch_semaphore_t available;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        available = dispatch_semaphore_create(1);
    });
    return available;
}

static int cleanup_bucket_index(uint64_t padLen) {
    if (padLen == 16u)  return 0;
    if (padLen == 32u)  return 1;
    if (padLen == 64u)  return 2;
    if (padLen == 128u) return 3;
    if (padLen == 256u) return 4;
    if (padLen == 512u) return 5;
    return -1;
}

// Reused per-bucket input tensors; strictly accessed while holding cleanup_predict_sema().
static MLMultiArray *g_cleanup_id_pool[6];
static MLMultiArray *g_cleanup_mask_pool[6];
static MLDictionaryFeatureProvider *g_cleanup_feat_pool[6];

static MLDictionaryFeatureProvider *cleanup_build_input(const int32_t *ids, uint64_t len, BOOL use_pool) {
    NSError *err = nil;
    uint64_t padLen = cleanup_bucket_len(len);
    int bidx = use_pool ? cleanup_bucket_index(padLen) : -1;
    MLMultiArray *idArr = (bidx >= 0) ? g_cleanup_id_pool[bidx] : nil;
    MLMultiArray *maskArr = (bidx >= 0) ? g_cleanup_mask_pool[bidx] : nil;
    MLDictionaryFeatureProvider *inFeat = (bidx >= 0) ? g_cleanup_feat_pool[bidx] : nil;
    if (!idArr || !maskArr || !inFeat) {
        NSArray<NSNumber *> *shape = @[@1, @((NSInteger)padLen)];
        idArr = [[MLMultiArray alloc] initWithShape:shape dataType:MLMultiArrayDataTypeInt32 error:&err];
        maskArr = [[MLMultiArray alloc] initWithShape:shape dataType:MLMultiArrayDataTypeInt32 error:&err];
        if (!idArr || !maskArr) {
            set_cleanup_err(err.localizedDescription ?: @"failed to allocate MLMultiArray");
            return nil;
        }
        NSDictionary<NSString *, id> *dict = @{
            @"input_ids": [MLFeatureValue featureValueWithMultiArray:idArr],
            @"attention_mask": [MLFeatureValue featureValueWithMultiArray:maskArr],
        };
        inFeat = [[MLDictionaryFeatureProvider alloc] initWithDictionary:dict error:&err];
        if (!inFeat) {
            set_cleanup_err(err.localizedDescription ?: @"failed to build feature provider");
            return nil;
        }
        if (bidx >= 0) {
            g_cleanup_id_pool[bidx] = idArr;
            g_cleanup_mask_pool[bidx] = maskArr;
            g_cleanup_feat_pool[bidx] = inFeat;
        }
    }
    NSInteger idSt = idArr.strides[1].integerValue;
    NSInteger mkSt = maskArr.strides[1].integerValue;
    if (@available(macOS 12.3, *)) {
        [idArr getMutableBytesWithHandler:^(void *mutableBytes, NSInteger size, NSArray<NSNumber *> *strides) {
            (void)size; (void)strides;
            int32_t *dst = (int32_t *)mutableBytes;
            for (uint64_t i = 0; i < len; i++) dst[(NSInteger)i * idSt] = ids[i];
            for (uint64_t i = len; i < padLen; i++) dst[(NSInteger)i * idSt] = HEX_CLEANUP_PAD_ID;
        }];
        [maskArr getMutableBytesWithHandler:^(void *mutableBytes, NSInteger size, NSArray<NSNumber *> *strides) {
            (void)size; (void)strides;
            int32_t *dst = (int32_t *)mutableBytes;
            for (uint64_t i = 0; i < len; i++) dst[(NSInteger)i * mkSt] = 1;
            for (uint64_t i = len; i < padLen; i++) dst[(NSInteger)i * mkSt] = 0;
        }];
    } else {
        set_cleanup_err(@"cleanup requires macOS 12.3 or later");
        return nil;
    }
    return inFeat;
}

static dispatch_time_t cleanup_dispatch_stop(uint64_t deadline_ns, uint64_t now) {
    if (deadline_ns == 0) return DISPATCH_TIME_FOREVER;
    if (now >= deadline_ns) return DISPATCH_TIME_NOW;
    uint64_t rem = deadline_ns - now;
    if (rem > (uint64_t)INT64_MAX) rem = (uint64_t)INT64_MAX;
    return dispatch_time(DISPATCH_TIME_NOW, (int64_t)rem);
}

static id<MLFeatureProvider> cleanup_predict(MLModel *model, MLDictionaryFeatureProvider *input,
                                             uint64_t deadline_ns) {
    __block NSError *err = nil;
    __block id<MLFeatureProvider> result = nil;
    if (deadline_ns == 0) {
        result = [model predictionFromFeatures:input error:&err];
        if (result) cleanup_note_used();
    } else {
        dispatch_semaphore_t available = cleanup_predict_sema();
        uint64_t now = hex_mac_now_ns();
        if (now >= deadline_ns) {
            set_cleanup_err(@"cleanup v3 deadline exceeded");
            return nil;
        }
        dispatch_time_t stop = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(deadline_ns - now));
        if (dispatch_semaphore_wait(available, stop) != 0) {
            set_cleanup_err(@"cleanup v3 deadline exceeded waiting for previous prediction");
            return nil;
        }
        dispatch_group_t job = dispatch_group_create();
        dispatch_group_async(job, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{
            @autoreleasepool {
                if (hex_mac_now_ns() < deadline_ns) {
                    result = [model predictionFromFeatures:input error:&err];
                    if (result) cleanup_note_used();
                }
            }
            dispatch_semaphore_signal(available);
        });
        if (dispatch_group_wait(job, stop) != 0 || hex_mac_now_ns() >= deadline_ns) {
            set_cleanup_err(@"cleanup v3 deadline exceeded");
            return nil;
        }
    }
    if (!result) set_cleanup_err(err.localizedDescription ?: @"CoreML prediction failed");
    return result;
}

uint64_t hex_mac_cleanup_run_v3_until(
    uint64_t handle, uint64_t deadline_ns,
    const int32_t *ids, uint64_t len,
    float *action, uint64_t action_cap,
    float *left, uint64_t left_cap,
    float *right, uint64_t right_cap,
    float *casing, uint64_t casing_cap,
    float *span, uint64_t span_cap
) {
    if (handle == 0 || !ids || len == 0 || len > 512) return 0;
    if (!action || action_cap < len * 15) return 0;
    if (!left   || left_cap   < len * 64) return 0;
    if (!right  || right_cap  < len * 64) return 0;
    if (!casing || casing_cap < len * 4)  return 0;
    if (!span   || span_cap   < len * 11) return 0;

    @autoreleasepool {
        MLModel *model = (__bridge MLModel *)(void *)(uintptr_t)handle;
        MLDictionaryFeatureProvider *inFeat = cleanup_build_input(ids, len, NO);
        if (!inFeat) return 0;
        id<MLFeatureProvider> outFeat = cleanup_predict(model, inFeat, deadline_ns);
        if (!outFeat) return 0;
        NSUInteger n = (NSUInteger)len;
        if (!copy_head_tensor(outFeat, @"action_logits",    n, 15, action)) return 0;
        if (!copy_head_tensor(outFeat, @"left_punct_proj",  n, 64, left))   return 0;
        if (!copy_head_tensor(outFeat, @"right_punct_proj", n, 64, right))  return 0;
        if (!copy_head_tensor(outFeat, @"case_logits",      n, 4,  casing)) return 0;
        if (!copy_head_tensor(outFeat, @"span_logits",      n, 11, span))   return 0;
        return 1;
    }
}

uint64_t hex_mac_cleanup_run_v3(
    uint64_t handle,
    const int32_t *ids, uint64_t len,
    float *action, uint64_t action_cap,
    float *left, uint64_t left_cap,
    float *right, uint64_t right_cap,
    float *casing, uint64_t casing_cap,
    float *span, uint64_t span_cap
) {
    return hex_mac_cleanup_run_v3_until(handle, 0, ids, len, action, action_cap, left, left_cap,
                                        right, right_cap, casing, casing_cap, span, span_cap);
}

typedef struct {
    atomic_uint_fast64_t state; // 0 = running, 1 = ok, 2 = failed
    atomic_bool          cancelled;
    atomic_int           refcount;
    uint64_t             deadline_ns;
    uint64_t             len;
    int32_t             *ids;
    float               *out;
} CleanupJob;

static void cleanup_job_release(CleanupJob *job) {
    if (!job) return;
    if (atomic_fetch_sub_explicit(&job->refcount, 1, memory_order_acq_rel) == 1) {
        free(job->ids);
        free(job->out);
        free(job);
    }
}

uint64_t hex_mac_cleanup_submit_v3(uint64_t handle, uint64_t deadline_ns, const int32_t *ids, uint64_t len) {
    if (handle == 0 || !ids || len == 0 || len > 512) {
        set_cleanup_err(@"invalid cleanup v3 submit arguments");
        return 0;
    }
    uint64_t t_submit = hex_mac_now_ns();
    if (deadline_ns != 0 && t_submit >= deadline_ns) {
        set_cleanup_err(@"cleanup v3 deadline exceeded");
        return 0;
    }
    CleanupJob *job = (CleanupJob *)calloc(1, sizeof(CleanupJob));
    if (!job) {
        set_cleanup_err(@"failed to allocate cleanup job");
        return 0;
    }
    job->ids = (int32_t *)malloc((size_t)len * sizeof(int32_t));
    if (!job->ids) {
        free(job);
        set_cleanup_err(@"failed to allocate cleanup token buffer");
        return 0;
    }
    memcpy(job->ids, ids, (size_t)len * sizeof(int32_t));
    job->deadline_ns = deadline_ns;
    job->len = len;
    atomic_init(&job->state, 0u);
    atomic_init(&job->cancelled, false);
    atomic_init(&job->refcount, 2); // caller + worker

    // Retain model into the ARC block so a concurrent close cannot free it mid-prediction.
    MLModel *model = (__bridge MLModel *)(void *)(uintptr_t)handle;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{
        uint64_t final_state = 2u;
        float *buf = NULL;
        uint64_t t_sema = 0u;
        uint64_t t_pred = 0u;
        @autoreleasepool {
            if (!atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
                dispatch_semaphore_t available = cleanup_predict_sema();
                uint64_t now = hex_mac_now_ns();
                if (job->deadline_ns != 0 && now >= job->deadline_ns) {
                    set_cleanup_err(@"cleanup v3 deadline exceeded");
                } else if (dispatch_semaphore_wait(available, cleanup_dispatch_stop(job->deadline_ns, now)) != 0) {
                    set_cleanup_err(@"cleanup v3 deadline exceeded waiting for previous prediction");
                } else {
                    bool sema_held = true;
                    t_sema = hex_mac_now_ns();
                    if (!atomic_load_explicit(&job->cancelled, memory_order_acquire) &&
                        (job->deadline_ns == 0 || t_sema < job->deadline_ns)) {
                        MLDictionaryFeatureProvider *inFeat = cleanup_build_input(job->ids, job->len, YES);
                        if (inFeat) {
                            NSError *err = nil;
                            id<MLFeatureProvider> outFeat = [model predictionFromFeatures:inFeat error:&err];
                            t_pred = hex_mac_now_ns();
                            dispatch_semaphore_signal(available);
                            sema_held = false;
                            if (outFeat) {
                                atomic_store_explicit(&g_cleanup_last_used_ns, t_pred, memory_order_release);
                            }
                            if (!outFeat) {
                                set_cleanup_err(err.localizedDescription ?: @"CoreML prediction failed");
                            } else if (!atomic_load_explicit(&job->cancelled, memory_order_acquire) &&
                                       (job->deadline_ns == 0 || t_pred < job->deadline_ns)) {
                                uint64_t l = job->len;
                                buf = (float *)malloc((size_t)(l * HEX_CLEANUP_HEAD_TOTAL) * sizeof(float));
                                if (!buf) {
                                    set_cleanup_err(@"failed to allocate cleanup output buffer");
                                } else {
                                    NSUInteger n = (NSUInteger)l;
                                    float *p_act = buf;
                                    float *p_left = p_act + l * 15u;
                                    float *p_right = p_left + l * 64u;
                                    float *p_case = p_right + l * 64u;
                                    float *p_span = p_case + l * 4u;
                                    if (copy_head_tensor(outFeat, @"action_logits",    n, 15, p_act) &&
                                        copy_head_tensor(outFeat, @"left_punct_proj",  n, 64, p_left) &&
                                        copy_head_tensor(outFeat, @"right_punct_proj", n, 64, p_right) &&
                                        copy_head_tensor(outFeat, @"case_logits",      n, 4,  p_case) &&
                                        copy_head_tensor(outFeat, @"span_logits",      n, 11, p_span)) {
                                        final_state = 1u;
                                    } else {
                                        free(buf);
                                        buf = NULL;
                                    }
                                }
                            } else if (job->deadline_ns != 0 && t_pred >= job->deadline_ns) {
                                set_cleanup_err(@"cleanup v3 deadline exceeded");
                            }
                        }
                    } else if (job->deadline_ns != 0 && t_sema >= job->deadline_ns) {
                        set_cleanup_err(@"cleanup v3 deadline exceeded");
                    }
                    if (sema_held) dispatch_semaphore_signal(available);
                }
            }
        }
        uint64_t t_done = hex_mac_now_ns();
        job->out = buf;
        atomic_store_explicit(&job->state, final_state, memory_order_release);
        if (!atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
            hex_mac_wake_ui();
        }
        if (t_done > t_submit && (t_done - t_submit) >= HEX_CLEANUP_SLOW_NS) {
            uint64_t total_ms = (t_done - t_submit) / 1000000uLL;
            uint64_t s_mark = (t_sema > 0u) ? t_sema : t_done;
            uint64_t queue_ms = (s_mark > t_submit) ? (s_mark - t_submit) / 1000000uLL : 0uLL;
            uint64_t pred_ms = (t_sema > 0u && t_pred > t_sema) ? (t_pred - t_sema) / 1000000uLL : 0uLL;
            uint64_t copy_ms = (t_pred > 0u && t_done > t_pred) ? (t_done - t_pred) / 1000000uLL : 0uLL;
            fprintf(stderr,
                    "[blood-hex] cleanup_v3 slow total_ms=%llu queue_ms=%llu pred_ms=%llu copy_ms=%llu len=%llu state=%llu\n",
                    (unsigned long long)total_ms, (unsigned long long)queue_ms,
                    (unsigned long long)pred_ms, (unsigned long long)copy_ms,
                    (unsigned long long)job->len, (unsigned long long)final_state);
        }
        cleanup_job_release(job);
    });
    return (uint64_t)(uintptr_t)job;
}

uint64_t hex_mac_cleanup_job_state_v3(uint64_t job_handle) {
    CleanupJob *job = (CleanupJob *)(uintptr_t)job_handle;
    if (!job) return 2u;
    return atomic_load_explicit(&job->state, memory_order_acquire);
}

uint64_t hex_mac_cleanup_poll_v3(
    uint64_t job_handle,
    float *action, uint64_t action_cap,
    float *left, uint64_t left_cap,
    float *right, uint64_t right_cap,
    float *casing, uint64_t casing_cap,
    float *span, uint64_t span_cap
) {
    CleanupJob *job = (CleanupJob *)(uintptr_t)job_handle;
    if (!job) return 2u;
    uint64_t st = atomic_load_explicit(&job->state, memory_order_acquire);
    if (st == 0u) return 0u;
    uint64_t res = 2u;
    uint64_t l = job->len;
    if (st == 1u && job->out && action && left && right && casing && span &&
        action_cap >= l * 15u && left_cap >= l * 64u && right_cap >= l * 64u &&
        casing_cap >= l * 4u && span_cap >= l * 11u) {
        const float *p_act = job->out;
        const float *p_left = p_act + l * 15u;
        const float *p_right = p_left + l * 64u;
        const float *p_case = p_right + l * 64u;
        const float *p_span = p_case + l * 4u;
        memcpy(action, p_act,   (size_t)(l * 15u) * sizeof(float));
        memcpy(left,   p_left,  (size_t)(l * 64u) * sizeof(float));
        memcpy(right,  p_right, (size_t)(l * 64u) * sizeof(float));
        memcpy(casing, p_case,  (size_t)(l * 4u)  * sizeof(float));
        memcpy(span,   p_span,  (size_t)(l * 11u) * sizeof(float));
        res = 1u;
    }
    cleanup_job_release(job);
    return res;
}

uint64_t hex_mac_cleanup_cancel_v3(uint64_t job_handle) {
    CleanupJob *job = (CleanupJob *)(uintptr_t)job_handle;
    if (!job) return 0u;
    atomic_store_explicit(&job->cancelled, true, memory_order_release);
    cleanup_job_release(job);
    return 1u;
}

uint64_t hex_mac_cleanup_warm_v3(void) {
    uint64_t last_used = atomic_load_explicit(&g_cleanup_last_used_ns, memory_order_acquire);
    uint64_t now = hex_mac_now_ns();
    if (last_used == 0u || now <= last_used || (now - last_used) < HEX_CLEANUP_WARM_IDLE_NS) return 0u;
    uint_fast64_t last_warm = atomic_load_explicit(&g_cleanup_last_warm_ns, memory_order_acquire);
    if (last_warm != 0u && (now <= last_warm || (now - last_warm) < HEX_CLEANUP_WARM_IDLE_NS)) return 0u;
    pthread_mutex_lock(&g_cleanup_weight_mu);
    bool has_path = (g_cleanup_weight_path[0] != '\0');
    pthread_mutex_unlock(&g_cleanup_weight_mu);
    if (!has_path) return 0u;
    if (!atomic_compare_exchange_strong_explicit(&g_cleanup_last_warm_ns, &last_warm, (uint_fast64_t)now,
                                                 memory_order_acq_rel, memory_order_acquire)) {
        return 0u;
    }
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        char path[sizeof(g_cleanup_weight_path)];
        pthread_mutex_lock(&g_cleanup_weight_mu);
        memcpy(path, g_cleanup_weight_path, sizeof(path));
        pthread_mutex_unlock(&g_cleanup_weight_mu);
        if (path[0] == '\0') return;
        int fd = open(path, O_RDONLY | O_CLOEXEC);
        if (fd < 0) return;
        struct stat st;
        if (fstat(fd, &st) == 0 && S_ISREG(st.st_mode) && st.st_size > 0) {
            void *p = mmap(NULL, (size_t)st.st_size, PROT_READ, MAP_PRIVATE, fd, 0);
            if (p != MAP_FAILED) {
                (void)madvise(p, (size_t)st.st_size, MADV_WILLNEED);
                munmap(p, (size_t)st.st_size);
            }
        }
        close(fd);
    });
    return 1u;
}

uint64_t hex_mac_cleanup_close(uint64_t handle) {
    if (handle == 0) return 0;
    @autoreleasepool {
        CFTypeRef ref = (CFTypeRef)(uintptr_t)handle;
        CFBridgingRelease(ref);
    }
    return 1;
}
