// Thin macOS host bridges for Blood Hex Meetings:
//   - Passive unmuted CoreAudio Process Tap (`CATapDescription`) -> lock-free SPSC mono f32 ring
//   - System Audio TCC preflight query (never prompts automatically)
//   - Active microphone process enumeration (`kAudioProcessPropertyIsRunningInput`)
//   - NSFileManager Trash & NSWorkspace Finder reveal
// Zero business logic; real-time IOProc performs zero allocations, locks, or ObjC calls.

#import "hex_host.h"
#import "audio_processes.h"
#import "meeting_mac_fmt.h"
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <pthread.h>
#include <time.h>
#import <AVFoundation/AVFoundation.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/AudioHardwareTapping.h>
#import <CoreAudio/CATapDescription.h>
#import <Foundation/Foundation.h>
#include <dlfcn.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#import <dispatch/dispatch.h>

#define SYS_AUDIO_RING_CAP   (1u << 19) // ~10.9 s @ 48 kHz mono
#define SYS_AUDIO_RING_MASK  (SYS_AUDIO_RING_CAP - 1u)
#define SYS_AUDIO_SCRATCH    8192u

typedef struct HexSysTap {
    AudioObjectID        tap_id;
    AudioDeviceID        agg_id;
    AudioDeviceIOProcID  io_proc;
    uint32_t             sample_rate;
    float               *ring;
    float               *mono_tmp;
    atomic_uint_fast64_t write_pos;
    atomic_uint_fast64_t read_pos;
    atomic_uint_fast64_t dropped;
} HexSysTap;

typedef int (*HexTccPreflightFn)(CFStringRef service, CFDictionaryRef options);

static HexTccPreflightFn hex_tcc_preflight_fn(void) {
    static HexTccPreflightFn fn = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        void *h = dlopen("/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC", RTLD_NOW);
        if (h) {
            fn = (HexTccPreflightFn)dlsym(h, "TCCAccessPreflight");
        }
    });
    return fn;
}

// Low 2 bits: CoreAudio Process Tap TCC (`kTCCServiceAudioCapture`):
//   0 = NotDetermined, 1 = Denied, 2 = Granted, 3 = Unknown
uint64_t hex_mac_sys_audio_auth(void) {
    uint64_t tap_state = 3u;
    HexTccPreflightFn preflight = hex_tcc_preflight_fn();
    if (preflight) {
        int rc = preflight(CFSTR("kTCCServiceAudioCapture"), NULL);
        if (rc == 0) tap_state = 2u;
        else if (rc == 1) tap_state = 1u;
        else tap_state = 0u;
    }
    return tap_state;
}

static OSStatus on_sys_tap_io(
    AudioObjectID inDevice,
    const AudioTimeStamp *inNow,
    const AudioBufferList *inInputData,
    const AudioTimeStamp *inInputTime,
    AudioBufferList *outOutputData,
    const AudioTimeStamp *inOutputTime,
    void *inClientData
) {
    (void)inDevice; (void)inNow; (void)inInputTime; (void)outOutputData; (void)inOutputTime;
    HexSysTap *t = (HexSysTap *)inClientData;
    if (!t || !t->ring || !t->mono_tmp || !inInputData || inInputData->mNumberBuffers == 0) {
        return noErr;
    }

    // Locate first non-null input buffer (private tap-only aggregate has no physical input streams,
    // but skip any empty HAL slots defensively).
    UInt32 idx = 0;
    while (idx < inInputData->mNumberBuffers && !inInputData->mBuffers[idx].mData) {
        idx++;
    }
    if (idx >= inInputData->mNumberBuffers) return noErr;

    const AudioBuffer *b0 = &inInputData->mBuffers[idx];
    const AudioBuffer *b1 = (idx + 1u < inInputData->mNumberBuffers && inInputData->mBuffers[idx + 1u].mData)
        ? &inInputData->mBuffers[idx + 1u]
        : NULL;

    uint32_t frames = hex_downmix_tap_float_mono(
        (const float *)b0->mData,
        b0->mNumberChannels,
        b0->mDataByteSize,
        b1 ? (const float *)b1->mData : NULL,
        b1 ? b1->mNumberChannels : 0u,
        b1 ? b1->mDataByteSize : 0u,
        t->mono_tmp,
        SYS_AUDIO_SCRATCH
    );
    if (frames == 0) return noErr;

    uint64_t w = atomic_load_explicit(&t->write_pos, memory_order_relaxed);
    uint64_t r = atomic_load_explicit(&t->read_pos, memory_order_acquire);
    uint64_t used = w - r;
    uint64_t avail = SYS_AUDIO_RING_CAP > used ? (SYS_AUDIO_RING_CAP - used) : 0u;
    uint64_t to_write = (uint64_t)frames <= avail ? (uint64_t)frames : avail;
    if (to_write < (uint64_t)frames) {
        atomic_fetch_add_explicit(&t->dropped, (uint64_t)frames - to_write, memory_order_relaxed);
    }
    uint64_t pos = w & SYS_AUDIO_RING_MASK;
    uint64_t first = SYS_AUDIO_RING_CAP - pos;
    if (first > to_write) first = to_write;
    if (first > 0) memcpy(t->ring + pos, t->mono_tmp, (size_t)first * sizeof(float));
    if (to_write > first) memcpy(t->ring, t->mono_tmp + first, (size_t)(to_write - first) * sizeof(float));
    atomic_store_explicit(&t->write_pos, w + to_write, memory_order_release);
    return noErr;
}

static void destroy_sys_tap(HexSysTap *t) {
    if (!t) return;
    if (t->agg_id != kAudioObjectUnknown && t->io_proc != NULL) {
        AudioDeviceStop(t->agg_id, t->io_proc);
        AudioDeviceDestroyIOProcID(t->agg_id, t->io_proc);
        t->io_proc = NULL;
    }
    if (t->agg_id != kAudioObjectUnknown) {
        AudioHardwareDestroyAggregateDevice(t->agg_id);
        t->agg_id = kAudioObjectUnknown;
    }
    if (t->tap_id != kAudioObjectUnknown) {
        AudioHardwareDestroyProcessTap(t->tap_id);
        t->tap_id = kAudioObjectUnknown;
    }
    free(t->ring);
    free(t->mono_tmp);
    free(t);
}

uint64_t hex_mac_sys_audio_open(void) {
    @autoreleasepool {
        AudioObjectID self_proc = hex_self_audio_process_object();
        if (self_proc == kAudioObjectUnknown) return 0;
        size_t proc_count = 0;
        AudioObjectID *procs = hex_copy_process_list(&proc_count);
        if (!procs) return 0;
        NSMutableArray<NSNumber *> *excluded = [NSMutableArray arrayWithObject:@(self_proc)];
        for (size_t i = 0; i < proc_count; i++) {
            if (procs[i] != self_proc && hex_exclude_audio_process(procs[i])) {
                [excluded addObject:@(procs[i])];
            }
        }
        free(procs);

        CATapDescription *desc = [[CATapDescription alloc] initStereoGlobalTapButExcludeProcesses:excluded];
        if (!desc) return 0;
        desc.name = @"Blood Hex Meeting System Audio";
        desc.privateTap = YES;
        desc.muteBehavior = CATapUnmuted;
#if defined(__MAC_26_0) && __MAC_OS_X_VERSION_MAX_ALLOWED >= __MAC_26_0
        if (@available(macOS 26.0, *)) {
            desc.bundleIDs = hex_own_bundle_ids();
        }
#endif

        HexSysTap *t = (HexSysTap *)calloc(1, sizeof(HexSysTap));
        if (!t) return 0;
        t->tap_id = kAudioObjectUnknown;
        t->agg_id = kAudioObjectUnknown;
        t->ring = (float *)calloc(SYS_AUDIO_RING_CAP, sizeof(float));
        t->mono_tmp = (float *)calloc(SYS_AUDIO_SCRATCH, sizeof(float));
        if (!t->ring || !t->mono_tmp) {
            destroy_sys_tap(t);
            return 0;
        }

        if (AudioHardwareCreateProcessTap(desc, &t->tap_id) != noErr || t->tap_id == kAudioObjectUnknown) {
            destroy_sys_tap(t);
            return 0;
        }

        AudioStreamBasicDescription asbd = {0};
        UInt32 asbd_bytes = sizeof(asbd);
        AudioObjectPropertyAddress fmt_addr = {
            kAudioTapPropertyFormat,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain,
        };
        if (AudioObjectGetPropertyData(t->tap_id, &fmt_addr, 0, NULL, &asbd_bytes, &asbd) != noErr ||
            (asbd.mFormatFlags & kAudioFormatFlagIsFloat) == 0 ||
            asbd.mBitsPerChannel != 32u ||
            asbd.mSampleRate < 8000.0) {
            destroy_sys_tap(t);
            return 0;
        }
        t->sample_rate = (uint32_t)(asbd.mSampleRate + 0.5);

        NSString *tap_uid = desc.UUID.UUIDString;
        if (!tap_uid) {
            destroy_sys_tap(t);
            return 0;
        }
        NSString *agg_uid = [NSString stringWithFormat:@"com.kitlangton.blood-hex.meeting-tap.%@", [[NSUUID UUID] UUIDString]];
        NSDictionary *sub_tap = @{
            @kAudioSubTapUIDKey: tap_uid,
            @kAudioSubTapDriftCompensationKey: @YES,
        };
        NSDictionary *agg_desc = @{
            @kAudioAggregateDeviceNameKey: @"Blood Hex Meeting Audio",
            @kAudioAggregateDeviceUIDKey: agg_uid,
            @kAudioAggregateDeviceIsPrivateKey: @YES,
            @kAudioAggregateDeviceTapAutoStartKey: @YES,
            @kAudioAggregateDeviceTapListKey: @[sub_tap],
        };
        if (AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)agg_desc, &t->agg_id) != noErr ||
            t->agg_id == kAudioObjectUnknown) {
            destroy_sys_tap(t);
            return 0;
        }
        if (AudioDeviceCreateIOProcID(t->agg_id, on_sys_tap_io, t, &t->io_proc) != noErr || !t->io_proc) {
            destroy_sys_tap(t);
            return 0;
        }
        if (AudioDeviceStart(t->agg_id, t->io_proc) != noErr) {
            destroy_sys_tap(t);
            return 0;
        }
        return (uint64_t)(uintptr_t)t;
    }
}

uint64_t hex_mac_sys_audio_sample_rate(uint64_t handle) {
    if (handle == 0) return 0;
    HexSysTap *t = (HexSysTap *)(uintptr_t)handle;
    return (uint64_t)t->sample_rate;
}

uint64_t hex_mac_sys_audio_drain(uint64_t handle, float *out, uint64_t out_cap) {
    if (handle == 0 || !out || out_cap == 0) return 0;
    HexSysTap *t = (HexSysTap *)(uintptr_t)handle;
    uint64_t r = atomic_load_explicit(&t->read_pos, memory_order_relaxed);
    uint64_t w = atomic_load_explicit(&t->write_pos, memory_order_acquire);
    uint64_t avail = w > r ? (w - r) : 0u;
    uint64_t n = avail <= out_cap ? avail : out_cap;
    if (n == 0) return 0;
    uint64_t pos = r & SYS_AUDIO_RING_MASK;
    uint64_t first = SYS_AUDIO_RING_CAP - pos;
    if (first > n) first = n;
    memcpy(out, t->ring + pos, (size_t)first * sizeof(float));
    if (n > first) memcpy(out + first, t->ring, (size_t)(n - first) * sizeof(float));
    atomic_store_explicit(&t->read_pos, r + n, memory_order_release);
    return n;
}

uint64_t hex_mac_sys_audio_dropped(uint64_t handle) {
    if (handle == 0) return 0;
    HexSysTap *t = (HexSysTap *)(uintptr_t)handle;
    return atomic_load_explicit(&t->dropped, memory_order_relaxed);
}

uint64_t hex_mac_sys_audio_close(uint64_t handle) {
    if (handle == 0) return 0;
    @autoreleasepool {
        HexSysTap *t = (HexSysTap *)(uintptr_t)handle;
        destroy_sys_tap(t);
        return 1;
    }
}

static uint64_t hex_scan_active_mic_apps(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0;
    @autoreleasepool {
        size_t count = 0;
        AudioObjectID *procs = hex_copy_process_list(&count);
        if (!procs) return 0;
        uint64_t pos = 0; pid_t self_pid = getpid();
        const AudioObjectPropertyAddress in_a = { kAudioProcessPropertyIsRunningInput, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
        const AudioObjectPropertyAddress pid_a = { kAudioProcessPropertyPID, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
        const AudioObjectPropertyAddress bid_a = { kAudioProcessPropertyBundleID, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
        for (size_t i = 0; i < count; i++) {
            UInt32 running = 0, bytes = sizeof(running);
            if (AudioObjectGetPropertyData(procs[i], &in_a, 0, NULL, &bytes, &running) != noErr || running == 0) continue;
            pid_t pid = 0; bytes = sizeof(pid);
            if (AudioObjectGetPropertyData(procs[i], &pid_a, 0, NULL, &bytes, &pid) != noErr || pid <= 0 || pid == self_pid) continue;
            CFStringRef cf_bundle = NULL; bytes = sizeof(cf_bundle); NSString *bundle = nil;
            if (AudioObjectGetPropertyData(procs[i], &bid_a, 0, NULL, &bytes, &cf_bundle) == noErr && cf_bundle) bundle = CFBridgingRelease(cf_bundle);
            NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
            if ((!bundle || bundle.length == 0) && app.bundleIdentifier.length > 0) bundle = app.bundleIdentifier;
            if (!bundle || bundle.length == 0 || hex_recorder_bundle(bundle)) continue;
            NSString *name = app.localizedName.length > 0 ? app.localizedName : bundle;
            const char *b_u = bundle.UTF8String, *n_u = name.UTF8String ?: b_u;
            if (!b_u) continue;
            pos = hex_format_mic_app_row(out, pos, out_cap, (int32_t)pid, b_u, (uint64_t)strlen(b_u), n_u, (uint64_t)strlen(n_u));
        }
        free(procs);
        return pos;
    }
}

static pthread_mutex_t g_mic_apps_mu = PTHREAD_MUTEX_INITIALIZER;
static uint8_t g_mic_apps_buf[4096];
static uint64_t g_mic_apps_len = 0, g_mic_apps_req_ns = 0;
static bool g_mic_apps_busy = false;

// Returns the latest cached active-mic TSV without blocking on CoreAudio HAL IPC, scheduling an async refresh on a utility queue.
uint64_t hex_mac_active_mic_apps(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0;
    uint64_t now_ns = clock_gettime_nsec_np(CLOCK_UPTIME_RAW), n = 0;
    bool kick = false;
    pthread_mutex_lock(&g_mic_apps_mu);
    n = g_mic_apps_len;
    if (n > out_cap) {
        n = out_cap;
        while (n > 0 && g_mic_apps_buf[n - 1] != (uint8_t)'\n') n--;
    }
    if (n > 0) memcpy(out, g_mic_apps_buf, (size_t)n);
    if (!g_mic_apps_busy && (g_mic_apps_req_ns == 0 || (now_ns > g_mic_apps_req_ns && now_ns - g_mic_apps_req_ns >= 800000000ULL))) {
        g_mic_apps_busy = true; g_mic_apps_req_ns = now_ns; kick = true;
    }
    pthread_mutex_unlock(&g_mic_apps_mu);
    if (kick) {
        static dispatch_queue_t q = nil; static dispatch_once_t once;
        dispatch_once(&once, ^{ q = dispatch_queue_create("hex.mic.apps", dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0)); });
        dispatch_async(q, ^{
            uint8_t tmp[sizeof(g_mic_apps_buf)];
            uint64_t len = hex_scan_active_mic_apps(tmp, sizeof(tmp));
            pthread_mutex_lock(&g_mic_apps_mu);
            if (len > sizeof(g_mic_apps_buf)) len = sizeof(g_mic_apps_buf);
            if (len > 0) memcpy(g_mic_apps_buf, tmp, (size_t)len);
            g_mic_apps_len = len; g_mic_apps_req_ns = clock_gettime_nsec_np(CLOCK_UPTIME_RAW); g_mic_apps_busy = false;
            pthread_mutex_unlock(&g_mic_apps_mu);
        });
    }
    return n;
}

uint64_t hex_mac_trash_path(const uint8_t *path, uint64_t path_len) {
    if (!path || path_len == 0 || path_len > 4096 || memchr(path, 0, (size_t)path_len) != NULL) return 0;
    @autoreleasepool {
        NSString *str = [[NSString alloc] initWithBytes:path length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
        if (!str || str.length == 0) return 0;
        NSURL *url = [NSURL fileURLWithPath:str];
        if (!url) return 0;
        NSError *err = nil;
        BOOL ok = [[NSFileManager defaultManager] trashItemAtURL:url resultingItemURL:nil error:&err];
        return ok ? 1u : 0u;
    }
}

uint64_t hex_mac_reveal_path(const uint8_t *path, uint64_t path_len, uint64_t select_file) {
    if (!path || path_len == 0) return 0;
    @autoreleasepool {
        NSString *str = [[NSString alloc] initWithBytes:path length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
        if (!str || str.length == 0) return 0;
        NSURL *url = [NSURL fileURLWithPath:str];
        if (!url) return 0;
        if (select_file != 0) {
            [[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:@[url]];
            return 1u;
        }
        return [[NSWorkspace sharedWorkspace] openURL:url] ? 1u : 0u;
    }
}

uint64_t hex_mac_audio_decode_to_wav16k(
    const uint8_t *in_path, uint64_t in_len,
    const uint8_t *out_path, uint64_t out_len
) {
    if (!in_path || in_len == 0 || !out_path || out_len == 0) return 0;
    @autoreleasepool {
        NSString *inStr = [[NSString alloc] initWithBytes:in_path length:(NSUInteger)in_len encoding:NSUTF8StringEncoding];
        NSString *outStr = [[NSString alloc] initWithBytes:out_path length:(NSUInteger)out_len encoding:NSUTF8StringEncoding];
        if (inStr.length == 0 || outStr.length == 0) return 0;
        const char *outCStr = outStr.fileSystemRepresentation;
        if (!outCStr || outCStr[0] == '\0') return 0;
        struct stat dstSt;
        if (lstat(outCStr, &dstSt) == 0 && S_ISDIR(dstSt.st_mode)) return 0;
        NSString *parentDir = [outStr stringByDeletingLastPathComponent];
        if (parentDir.length == 0) parentDir = @".";
        NSString *tmplStr = [parentDir stringByAppendingPathComponent:@".hex-dec-XXXXXX"];
        const char *tmplCStr = tmplStr.fileSystemRepresentation;
        if (!tmplCStr) return 0;
        char *tmpDirBuf = strdup(tmplCStr);
        if (!tmpDirBuf) return 0;
        if (!mkdtemp(tmpDirBuf)) { free(tmpDirBuf); return 0; }
        NSString *tmpDir = [[NSFileManager defaultManager] stringWithFileSystemRepresentation:tmpDirBuf length:strlen(tmpDirBuf)];
        free(tmpDirBuf);
        NSString *tmpStr = [tmpDir stringByAppendingPathComponent:@"decoded.wav"];
        const char *tmpCStr = tmpStr.fileSystemRepresentation;
        if (!tmpCStr) { [[NSFileManager defaultManager] removeItemAtPath:tmpDir error:nil]; return 0; }
        NSURL *inURL = [NSURL fileURLWithPath:inStr];
        NSURL *tmpURL = [NSURL fileURLWithPath:tmpStr];

        void (^cleanupTmp)(void) = ^{ [[NSFileManager defaultManager] removeItemAtPath:tmpDir error:nil]; };
        NSError *err = nil;
        AVAudioFile *src = [[AVAudioFile alloc] initForReading:inURL error:&err];
        if (!src || err) { cleanupTmp(); return 0; }
        AVAudioFormat *srcFmt = src.processingFormat;
        if (!srcFmt || srcFmt.sampleRate <= 0.0 || srcFmt.channelCount == 0) { cleanupTmp(); return 0; }
        // Cap decoded duration at 12 hours of 16 kHz mono PCM16 (~1.38 GB).
        if (src.length > 0 && ((double)src.length / srcFmt.sampleRate) > 43200.0) { cleanupTmp(); return 0; }

        AVAudioFormat *dstFmt = [[AVAudioFormat alloc] initWithCommonFormat:AVAudioPCMFormatInt16
                                                                 sampleRate:16000.0
                                                                   channels:1
                                                                interleaved:YES];
        AVAudioConverter *conv = [[AVAudioConverter alloc] initFromFormat:srcFmt toFormat:dstFmt];
        if (!dstFmt || !conv) { cleanupTmp(); return 0; }
        conv.sampleRateConverterQuality = AVAudioQualityHigh;

        NSDictionary *settings = @{
            AVFormatIDKey: @(kAudioFormatLinearPCM),
            AVSampleRateKey: @16000.0,
            AVNumberOfChannelsKey: @1,
            AVLinearPCMBitDepthKey: @16,
            AVLinearPCMIsFloatKey: @NO,
            AVLinearPCMIsBigEndianKey: @NO,
            AVLinearPCMIsNonInterleaved: @NO,
        };
        AVAudioFile *dst = [[AVAudioFile alloc] initForWriting:tmpURL
                                                      settings:settings
                                                  commonFormat:AVAudioPCMFormatInt16
                                                   interleaved:YES
                                                         error:&err];
        if (!dst || err) {
            cleanupTmp();
            return 0;
        }

        const AVAudioFrameCount chunkFrames = 8192;
        AVAudioPCMBuffer *inBuf = [[AVAudioPCMBuffer alloc] initWithPCMFormat:srcFmt frameCapacity:chunkFrames];
        AVAudioPCMBuffer *outBuf = [[AVAudioPCMBuffer alloc] initWithPCMFormat:dstFmt frameCapacity:chunkFrames];
        if (!inBuf || !outBuf) {
            dst = nil;
            cleanupTmp();
            return 0;
        }

        __block BOOL readErr = NO;
        __block BOOL eof = NO;
        uint64_t totalOut = 0;
        const uint64_t maxOutFrames = 16000ULL * 43200ULL;
        BOOL ok = YES;
        while (ok) {
            outBuf.frameLength = chunkFrames;
            NSError *convErr = nil;
            AVAudioConverterOutputStatus st = [conv convertToBuffer:outBuf
                                                              error:&convErr
                                                 withInputFromBlock:^AVAudioBuffer *(AVAudioPacketCount n, AVAudioConverterInputStatus *outStatus) {
                if (eof) {
                    *outStatus = AVAudioConverterInputStatus_EndOfStream;
                    return nil;
                }
                AVAudioFrameCount want = n > chunkFrames ? chunkFrames : n;
                if (want == 0) want = chunkFrames;
                if (src.length > 0) {
                    AVAudioFramePosition rem = src.length - src.framePosition;
                    if (rem <= 0) {
                        eof = YES;
                        *outStatus = AVAudioConverterInputStatus_EndOfStream;
                        return nil;
                    }
                    if ((AVAudioFramePosition)want > rem) want = (AVAudioFrameCount)rem;
                }
                NSError *rErr = nil;
                BOOL rOk = [src readIntoBuffer:inBuf frameCount:want error:&rErr];
                if (!rOk || rErr) {
                    if (rErr) readErr = YES;
                    eof = YES;
                    *outStatus = AVAudioConverterInputStatus_EndOfStream;
                    return nil;
                }
                if (inBuf.frameLength == 0) {
                    eof = YES;
                    *outStatus = AVAudioConverterInputStatus_EndOfStream;
                    return nil;
                }
                *outStatus = AVAudioConverterInputStatus_HaveData;
                return inBuf;
            }];
            if (readErr || convErr || st == AVAudioConverterOutputStatus_Error) { ok = NO; break; }
            if (outBuf.frameLength > 0) {
                totalOut += outBuf.frameLength;
                if (totalOut > maxOutFrames) { ok = NO; break; }
                NSError *wErr = nil;
                if (![dst writeFromBuffer:outBuf error:&wErr] || wErr) { ok = NO; break; }
            }
            if (st == AVAudioConverterOutputStatus_EndOfStream) break;
            if (st == AVAudioConverterOutputStatus_InputRanDry && eof) break;
        }
        dst = nil;
        if (!ok || totalOut == 0) {
            cleanupTmp();
            return 0;
        }
        if (rename(tmpCStr, outCStr) != 0) {
            cleanupTmp();
            return 0;
        }
        cleanupTmp();
        return 1u;
    }
}

// ---- Non-blocking browser page probe (AXManualAccessibility BFS + silent AppleScript fallback) ----

#define HEX_BP_BUF_CAP 4096u
#define HEX_BP_ASKED_MAX 32u

static pthread_mutex_t g_bp_mu = PTHREAD_MUTEX_INITIALIZER;
static char g_bp_bundle[96];
static char g_bp_payload[HEX_BP_BUF_CAP];
static size_t g_bp_payload_len = 0;
static uint64_t g_bp_fetched_ms = 0;
static uint64_t g_bp_empty_streak = 0;
static bool g_bp_in_flight = false;
static pid_t g_bp_asked_pids[HEX_BP_ASKED_MAX];
static size_t g_bp_asked_count = 0, g_bp_asked_next = 0;

static dispatch_queue_t hex_bp_queue(void) {
    static dispatch_queue_t q = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        q = dispatch_queue_create("com.kitlangton.blood-hex.browser-probe", DISPATCH_QUEUE_SERIAL);
    });
    return q;
}

static uint64_t hex_bp_now_ms(void) {
    return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ULL;
}

static NSString *hex_bp_script_for_bundle(NSString *bundle) {
    if ([bundle isEqualToString:@"com.brave.Browser"])
        return @"with timeout of 2 seconds\ntell application id \"com.brave.Browser\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"com.google.Chrome"])
        return @"with timeout of 2 seconds\ntell application id \"com.google.Chrome\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"company.thebrowser.Browser"])
        return @"with timeout of 2 seconds\ntell application id \"company.thebrowser.Browser\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"com.microsoft.edgemac"])
        return @"with timeout of 2 seconds\ntell application id \"com.microsoft.edgemac\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"net.imput.helium"])
        return @"with timeout of 2 seconds\ntell application id \"net.imput.helium\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of active tab of front window) & linefeed & (title of active tab of front window)\nend tell\nend timeout";
    if ([bundle isEqualToString:@"com.apple.Safari"])
        return @"with timeout of 2 seconds\ntell application id \"com.apple.Safari\"\nif (count of windows) is 0 then return \"\"\nreturn (URL of current tab of front window) & linefeed & (name of current tab of front window)\nend tell\nend timeout";
    return nil;
}

static NSString *hex_bp_clean_url(id val) {
    NSString *s = nil;
    if ([val isKindOfClass:[NSURL class]]) s = [(NSURL *)val absoluteString];
    else if ([val isKindOfClass:[NSString class]]) s = (NSString *)val;
    if (!s || s.length < 8) return nil;
    NSString *lo = [s lowercaseString];
    if (![lo hasPrefix:@"http://"] && ![lo hasPrefix:@"https://"]) return nil;
    NSRange cut = [s rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"?#\t\r\n"]];
    if (cut.location != NSNotFound) s = [s substringToIndex:cut.location];
    if (s.length < 8 || s.length > 512) return nil;
    return s;
}

static NSString *hex_bp_clean_title(id val) {
    if (![val isKindOfClass:[NSString class]]) return nil;
    NSString *s = [(NSString *)val stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (s.length == 0) return nil;
    s = [s stringByReplacingOccurrencesOfString:@"\t" withString:@" "];
    s = [s stringByReplacingOccurrencesOfString:@"\r" withString:@" "];
    s = [s stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
    if (s.length > 256) s = [s substringToIndex:256];
    return s;
}

static void hex_bp_append_unique(NSMutableArray<NSString *> *list, NSString *item, NSUInteger cap) {
    if (!item || item.length == 0 || list.count >= cap) return;
    if (![list containsObject:item]) [list addObject:item];
}

static id hex_bp_ax_copy(AXUIElementRef el, CFStringRef attr) {
    CFTypeRef ref = NULL;
    if (AXUIElementCopyAttributeValue(el, attr, &ref) != kAXErrorSuccess || !ref) return nil;
    return CFBridgingRelease(ref);
}

static void hex_bp_request_manual_ax(pid_t pid, AXUIElementRef appEl) {
    bool seen = false;
    pthread_mutex_lock(&g_bp_mu);
    for (size_t i = 0; i < g_bp_asked_count; i++) {
        if (g_bp_asked_pids[i] == pid) { seen = true; break; }
    }
    if (!seen) {
        g_bp_asked_pids[g_bp_asked_next] = pid;
        g_bp_asked_next = (g_bp_asked_next + 1u) % HEX_BP_ASKED_MAX;
        if (g_bp_asked_count < HEX_BP_ASKED_MAX) g_bp_asked_count++;
    }
    pthread_mutex_unlock(&g_bp_mu);
    if (!seen) {
        (void)AXUIElementSetAttributeValue(appEl, CFSTR("AXManualAccessibility"), kCFBooleanTrue);
    }
}

static void hex_bp_probe_ax_pid(pid_t pid, NSMutableArray<NSString *> *urls, NSMutableArray<NSString *> *titles, uint64_t deadline_ns) {
    if (pid <= 0 || !AXIsProcessTrusted() || clock_gettime_nsec_np(CLOCK_UPTIME_RAW) >= deadline_ns) return;
    AXUIElementRef appEl = AXUIElementCreateApplication(pid);
    if (!appEl) return;
    AXUIElementSetMessagingTimeout(appEl, 0.05f);
    hex_bp_request_manual_ax(pid, appEl);

    id focused = hex_bp_ax_copy(appEl, kAXFocusedUIElementAttribute);
    if (focused && CFGetTypeID((__bridge CFTypeRef)focused) == AXUIElementGetTypeID()) {
        id cur = focused; NSString *outerUrl = nil, *outerTitle = nil;
        for (int d = 0; d < 32 && cur && clock_gettime_nsec_np(CLOCK_UPTIME_RAW) < deadline_ns; d++) {
            AXUIElementRef cel = (__bridge AXUIElementRef)cur;
            AXUIElementSetMessagingTimeout(cel, 0.02f);
            id role = hex_bp_ax_copy(cel, kAXRoleAttribute);
            if ([role isKindOfClass:[NSString class]] && [(NSString *)role isEqualToString:@"AXWebArea"]) {
                NSString *u = hex_bp_clean_url(hex_bp_ax_copy(cel, kAXURLAttribute));
                NSString *t = hex_bp_clean_title(hex_bp_ax_copy(cel, kAXTitleAttribute));
                if (u) outerUrl = u;
                if (t) outerTitle = t;
            }
            if ([role isKindOfClass:[NSString class]] && ([(NSString *)role isEqualToString:@"AXWindow"] || [(NSString *)role isEqualToString:@"AXApplication"])) break;
            id par = hex_bp_ax_copy(cel, kAXParentAttribute);
            if (!par || CFGetTypeID((__bridge CFTypeRef)par) != AXUIElementGetTypeID() || CFEqual((__bridge CFTypeRef)par, cel)) break;
            cur = par;
        }
        hex_bp_append_unique(urls, outerUrl, 16);
        hex_bp_append_unique(titles, outerTitle, 16);
    }

    NSMutableArray *wins = [NSMutableArray array];
    CFStringRef winAttrs[2] = { kAXFocusedWindowAttribute, kAXMainWindowAttribute };
    for (int i = 0; i < 2; i++) {
        id w = hex_bp_ax_copy(appEl, winAttrs[i]);
        if (w && CFGetTypeID((__bridge CFTypeRef)w) == AXUIElementGetTypeID()) {
            BOOL dup = NO;
            for (id ex in wins) { if (CFEqual((__bridge CFTypeRef)ex, (__bridge CFTypeRef)w)) { dup = YES; break; } }
            if (!dup) [wins addObject:w];
        }
    }
    id allWins = hex_bp_ax_copy(appEl, kAXWindowsAttribute);
    if ([allWins isKindOfClass:[NSArray class]]) {
        for (id w in (NSArray *)allWins) {
            if (wins.count >= 6) break;
            if (CFGetTypeID((__bridge CFTypeRef)w) != AXUIElementGetTypeID()) continue;
            BOOL dup = NO;
            for (id ex in wins) { if (CFEqual((__bridge CFTypeRef)ex, (__bridge CFTypeRef)w)) { dup = YES; break; } }
            if (!dup) [wins addObject:w];
        }
    }
    CFRelease(appEl);

    for (id w in wins) {
        if (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) >= deadline_ns) break;
        AXUIElementRef wel = (__bridge AXUIElementRef)w;
        AXUIElementSetMessagingTimeout(wel, 0.02f);
        hex_bp_append_unique(titles, hex_bp_clean_title(hex_bp_ax_copy(wel, kAXTitleAttribute)), 16);
        hex_bp_append_unique(urls, hex_bp_clean_url(hex_bp_ax_copy(wel, kAXDocumentAttribute)), 16);

        NSMutableArray *queue = [NSMutableArray arrayWithObject:w];
        NSMutableArray<NSNumber *> *depths = [NSMutableArray arrayWithObject:@0];
        NSUInteger head = 0, read = 0;
        while (head < queue.count && read < 320 && clock_gettime_nsec_np(CLOCK_UPTIME_RAW) < deadline_ns) {
            id node = queue[head];
            int depth = depths[head].intValue;
            head++; read++;
            AXUIElementRef nel = (__bridge AXUIElementRef)node;
            AXUIElementSetMessagingTimeout(nel, 0.015f);
            id role = hex_bp_ax_copy(nel, kAXRoleAttribute);
            if ([role isKindOfClass:[NSString class]] && [(NSString *)role isEqualToString:@"AXWebArea"]) {
                hex_bp_append_unique(urls, hex_bp_clean_url(hex_bp_ax_copy(nel, kAXURLAttribute)), 16);
                hex_bp_append_unique(titles, hex_bp_clean_title(hex_bp_ax_copy(nel, kAXTitleAttribute)), 16);
                continue;
            }
            if (depth < 32) {
                id kids = hex_bp_ax_copy(nel, kAXChildrenAttribute);
                if ([kids isKindOfClass:[NSArray class]]) {
                    for (id k in (NSArray *)kids) {
                        if (queue.count >= 640) break;
                        if (CFGetTypeID((__bridge CFTypeRef)k) == AXUIElementGetTypeID()) {
                            [queue addObject:k];
                            [depths addObject:@(depth + 1)];
                        }
                    }
                }
            }
        }
    }
}

static void hex_bp_probe_applescript_if_permitted(NSString *bundle, NSMutableArray<NSString *> *urls, NSMutableArray<NSString *> *titles) {
    NSString *src = hex_bp_script_for_bundle(bundle);
    if (!src) return;
    NSAppleEventDescriptor *target = [NSAppleEventDescriptor descriptorWithBundleIdentifier:bundle];
    if (!target) return;
    OSStatus perm = AEDeterminePermissionToAutomateTarget(target.aeDesc, typeWildCard, typeWildCard, false);
    if (perm != noErr) return;
    NSAppleScript *script = [[NSAppleScript alloc] initWithSource:src];
    NSDictionary *err = nil;
    NSAppleEventDescriptor *res = [script executeAndReturnError:&err];
    NSString *raw = res.stringValue;
    if (!raw || raw.length == 0) return;
    NSArray<NSString *> *lines = [raw componentsSeparatedByCharactersInSet:[NSCharacterSet newlineCharacterSet]];
    if (lines.count >= 1) hex_bp_append_unique(urls, hex_bp_clean_url(lines[0]), 16);
    if (lines.count >= 2) hex_bp_append_unique(titles, hex_bp_clean_title(lines[1]), 16);
}

static bool hex_bp_is_allowed_bundle(NSString *bundle) {
    return [bundle isEqualToString:@"com.brave.Browser"]
        || [bundle isEqualToString:@"com.google.Chrome"]
        || [bundle isEqualToString:@"company.thebrowser.Browser"]
        || [bundle isEqualToString:@"com.apple.Safari"]
        || [bundle isEqualToString:@"org.mozilla.firefox"]
        || [bundle isEqualToString:@"com.microsoft.edgemac"]
        || [bundle isEqualToString:@"net.imput.helium"];
}

uint64_t hex_mac_browser_call_pages(const uint8_t *bundle, uint64_t bundle_len, uint8_t *out, uint64_t out_cap) {
    if (!bundle || bundle_len == 0 || bundle_len >= sizeof(g_bp_bundle) || !out || out_cap == 0 || !NSApp) return 0;
    if (memchr(bundle, 0, (size_t)bundle_len) != NULL) return 0;
    @autoreleasepool {
        NSString *bid = [[NSString alloc] initWithBytes:bundle length:(NSUInteger)bundle_len encoding:NSUTF8StringEncoding];
        if (!bid || !hex_bp_is_allowed_bundle(bid)) return 0;
        const char *b_cstr = bid.UTF8String;
        uint64_t now_ms = hex_bp_now_ms();
        uint64_t copied = 0;
        bool launch = false;
        uint64_t streak = 0;

        pthread_mutex_lock(&g_bp_mu);
        bool same = (strcmp(g_bp_bundle, b_cstr) == 0);
        if (same && g_bp_payload_len > 0 && now_ms >= g_bp_fetched_ms && (now_ms - g_bp_fetched_ms) < 60000ULL) {
            size_t n = g_bp_payload_len < (size_t)out_cap ? g_bp_payload_len : (size_t)out_cap;
            memcpy(out, g_bp_payload, n);
            copied = (uint64_t)n;
        }
        uint64_t interval = (same && g_bp_payload_len > 0) ? 2000ULL : 1000ULL;
        if (!g_bp_in_flight && (!same || g_bp_fetched_ms == 0 || now_ms >= g_bp_fetched_ms + interval)) {
            g_bp_in_flight = true;
            if (!same) g_bp_empty_streak = 0;
            streak = g_bp_empty_streak;
            launch = true;
        }
        pthread_mutex_unlock(&g_bp_mu);

        if (launch) {
            dispatch_async(hex_bp_queue(), ^{
                @autoreleasepool {
                    NSMutableArray<NSString *> *urls = [NSMutableArray array];
                    NSMutableArray<NSString *> *titles = [NSMutableArray array];
                    NSArray<NSRunningApplication *> *apps = [NSRunningApplication runningApplicationsWithBundleIdentifier:bid];
                    uint64_t deadline = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) + 120000000ULL;
                    for (NSRunningApplication *app in apps) {
                        if (!app.isTerminated) hex_bp_probe_ax_pid(app.processIdentifier, urls, titles, deadline);
                    }
                    if (urls.count == 0 && streak >= 2 && apps.count > 0) {
                        hex_bp_probe_applescript_if_permitted(bid, urls, titles);
                    }
                    NSMutableString *tsv = [NSMutableString string];
                    for (NSString *u in urls) [tsv appendFormat:@"U\t%@\n", u];
                    for (NSString *t in titles) [tsv appendFormat:@"T\t%@\n", t];
                    NSData *data = [tsv dataUsingEncoding:NSUTF8StringEncoding];
                    uint64_t done_ms = hex_bp_now_ms();
                    pthread_mutex_lock(&g_bp_mu);
                    strlcpy(g_bp_bundle, bid.UTF8String, sizeof(g_bp_bundle));
                    if (data && data.length > 0) {
                        size_t n = data.length < (HEX_BP_BUF_CAP - 1u) ? data.length : (HEX_BP_BUF_CAP - 1u);
                        while (n > 0 && ((const uint8_t *)data.bytes)[n - 1] != '\n') n--;
                        memcpy(g_bp_payload, data.bytes, n);
                        g_bp_payload_len = n;
                        g_bp_empty_streak = (urls.count == 0) ? (g_bp_empty_streak + 1u) : 0u;
                    } else {
                        g_bp_payload_len = 0;
                        g_bp_empty_streak++;
                    }
                    g_bp_fetched_ms = done_ms;
                    g_bp_in_flight = false;
                    pthread_mutex_unlock(&g_bp_mu);
                }
            });
        }
        return copied;
    }
}
