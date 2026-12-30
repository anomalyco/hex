#import "hex_host.h"
#import <AVFoundation/AVFoundation.h>
#import <AudioToolbox/AudioToolbox.h>
#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>
#include <math.h>
#include <pthread.h>
#include <stdbool.h>
#import <stdatomic.h>
#import <stdlib.h>
#import <string.h>

// ~5.4 s @ 48 kHz mono ring, power of two for bitmask wrap in lock-free SPSC callback.
#define AUDIO_RING_CAP        (1u << 18)
#define AUDIO_RING_MASK       (AUDIO_RING_CAP - 1u)
#define AUDIO_MIN_SCRATCH     8192u
#define AUDIO_MAX_CHANNELS    8u
#define AUDIO_INPUT_SNAP_CAP  64u

@interface HexAudioRouteBox : NSObject { @public atomic_bool dirty; } @end
@implementation HexAudioRouteBox @end

typedef struct HexAudio {
    AudioComponentInstance unit;
    AudioDeviceID          dev_id;
    uint32_t               sample_rate;
    uint32_t               channels;
    uint32_t               scratch_frames;
    float                 *ring;
    float                 *scratch;
    float                 *mono_tmp;
    uint8_t                listener_mask;
    void                  *route_box;      // CFBridgingRetain'd HexAudioRouteBox
    void                  *listener_block; // CFBridgingRetain'd AudioObjectPropertyListenerBlock
    atomic_uint_fast64_t   write_pos;
    atomic_uint_fast64_t   read_pos;
    atomic_uint_fast64_t   dropped;
} HexAudio;

static const AudioObjectPropertyAddress kDefaultInAddr = {
    kAudioHardwarePropertyDefaultInputDevice,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain,
};

static const AudioObjectPropertyAddress kDevicesAddr = {
    kAudioHardwarePropertyDevices,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain,
};

static const AudioObjectPropertyAddress kNominalRateAddr = {
    kAudioDevicePropertyNominalSampleRate,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain,
};

static const AudioObjectPropertyAddress kDeviceAliveAddr = {
    kAudioDevicePropertyDeviceIsAlive,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain,
};

static const AudioObjectPropertyAddress kServiceRestartAddr = {
    kAudioHardwarePropertyServiceRestarted,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain,
};

static atomic_uint_fast64_t g_audio_route_gen = 1u;

typedef struct HexAudioInputSnap {
    AudioDeviceID ids[AUDIO_INPUT_SNAP_CAP];
    uint32_t      count;
    bool          overflow; // true if count > cap or any HAL query failed (fail open)
} HexAudioInputSnap;

static pthread_mutex_t   g_input_snap_mu = PTHREAD_MUTEX_INITIALIZER;
static HexAudioInputSnap g_input_snap;
static bool              g_input_snap_seeded = false;
static uint32_t          g_input_snap_refs = 0u;
static uint64_t          g_input_snap_epoch = 0u;

static bool hex_audio_uid_is_own_aggregate(const char *uid) {
    if (!uid || uid[0] == '\0') return false;
    // Must stay aligned with tap_mac.m and meeting_mac.m aggregate UID formats.
    static const char kMufflePrefix[] = "com.kitlangton.blood-hex.muffle.";
    static const char kMeetingPrefix[] = "com.kitlangton.blood-hex.meeting-tap.";
    return strncmp(uid, kMufflePrefix, sizeof(kMufflePrefix) - 1u) == 0 ||
           strncmp(uid, kMeetingPrefix, sizeof(kMeetingPrefix) - 1u) == 0;
}

static uint32_t sort_unique_audio_ids(AudioDeviceID *ids, uint32_t n) {
    for (uint32_t i = 1u; i < n; i++) {
        AudioDeviceID key = ids[i];
        uint32_t j = i;
        while (j > 0u && ids[j - 1u] > key) {
            ids[j] = ids[j - 1u];
            j--;
        }
        ids[j] = key;
    }
    if (n <= 1u) return n;
    uint32_t out = 1u;
    for (uint32_t i = 1u; i < n; i++) {
        if (ids[i] != ids[out - 1u]) ids[out++] = ids[i];
    }
    return out;
}

static bool hex_audio_input_set_changed(
    const AudioDeviceID *prev, uint32_t prev_n, bool prev_ovf,
    const AudioDeviceID *cur, uint32_t cur_n, bool cur_ovf
) {
    if (prev_ovf || cur_ovf) return true;
    if (prev_n > AUDIO_INPUT_SNAP_CAP || cur_n > AUDIO_INPUT_SNAP_CAP) return true;
    if ((prev_n > 0u && !prev) || (cur_n > 0u && !cur)) return true;
    AudioDeviceID a[AUDIO_INPUT_SNAP_CAP];
    AudioDeviceID b[AUDIO_INPUT_SNAP_CAP];
    if (prev_n > 0u) memcpy(a, prev, (size_t)prev_n * sizeof(AudioDeviceID));
    if (cur_n > 0u) memcpy(b, cur, (size_t)cur_n * sizeof(AudioDeviceID));
    uint32_t an = sort_unique_audio_ids(a, prev_n);
    uint32_t bn = sort_unique_audio_ids(b, cur_n);
    if (an != bn) return true;
    for (uint32_t i = 0u; i < an; i++) {
        if (a[i] != b[i]) return true;
    }
    return false;
}

static bool hex_audio_addrs_are_urgent(
    UInt32 num_addrs,
    const AudioObjectPropertyAddress *addrs,
    bool *wants_snap_refresh
) {
    bool urgent = false;
    bool refresh = false;
    for (UInt32 i = 0u; addrs && i < num_addrs; i++) {
        AudioObjectPropertySelector sel = addrs[i].mSelector;
        if (sel == kDefaultInAddr.mSelector || sel == kServiceRestartAddr.mSelector ||
            sel == kDeviceAliveAddr.mSelector) {
            urgent = true;
            refresh = true;
        } else if (sel == kNominalRateAddr.mSelector) {
            urgent = true;
        } else if (sel == kDevicesAddr.mSelector) {
            refresh = true;
        }
    }
    if (wants_snap_refresh) *wants_snap_refresh = refresh;
    return urgent;
}

static bool check_and_update_input_snapshot(HexAudioInputSnap (*capture_fn)(void)) {
    // Capture outside g_input_snap_mu so CoreAudio HAL calls never run under our lock.
    for (int attempt = 0; attempt < 4; attempt++) {
        pthread_mutex_lock(&g_input_snap_mu);
        uint64_t before_epoch = g_input_snap_epoch;
        pthread_mutex_unlock(&g_input_snap_mu);

        HexAudioInputSnap cur = capture_fn();

        pthread_mutex_lock(&g_input_snap_mu);
        if (g_input_snap_epoch == before_epoch) {
            bool changed = !g_input_snap_seeded || hex_audio_input_set_changed(
                g_input_snap.ids, g_input_snap.count, g_input_snap.overflow,
                cur.ids, cur.count, cur.overflow
            );
            g_input_snap = cur;
            g_input_snap_seeded = true;
            g_input_snap_epoch++;
            pthread_mutex_unlock(&g_input_snap_mu);
            return changed;
        }
        pthread_mutex_unlock(&g_input_snap_mu);
    }
    pthread_mutex_lock(&g_input_snap_mu);
    g_input_snap_seeded = false;
    g_input_snap_epoch++;
    pthread_mutex_unlock(&g_input_snap_mu);
    return true;
}

static void acquire_input_snap_ref_with(HexAudioInputSnap (*capture_fn)(void)) {
    for (int attempt = 0; attempt < 4; attempt++) {
        pthread_mutex_lock(&g_input_snap_mu);
        if (g_input_snap_refs > 0u) {
            g_input_snap_refs++;
            pthread_mutex_unlock(&g_input_snap_mu);
            return;
        }
        uint64_t before_epoch = g_input_snap_epoch;
        pthread_mutex_unlock(&g_input_snap_mu);

        HexAudioInputSnap snap = capture_fn();

        pthread_mutex_lock(&g_input_snap_mu);
        if (g_input_snap_refs > 0u) {
            g_input_snap_refs++;
            pthread_mutex_unlock(&g_input_snap_mu);
            return;
        }
        if (g_input_snap_epoch == before_epoch) {
            g_input_snap = snap;
            g_input_snap_seeded = true;
            g_input_snap_epoch++;
            g_input_snap_refs++;
            pthread_mutex_unlock(&g_input_snap_mu);
            return;
        }
        pthread_mutex_unlock(&g_input_snap_mu);
    }
    pthread_mutex_lock(&g_input_snap_mu);
    if (g_input_snap_refs == 0u) {
        g_input_snap_seeded = false;
        g_input_snap_epoch++;
    }
    g_input_snap_refs++;
    pthread_mutex_unlock(&g_input_snap_mu);
}

static void release_input_snap_ref(void) {
    pthread_mutex_lock(&g_input_snap_mu);
    if (g_input_snap_refs > 0u) g_input_snap_refs--;
    pthread_mutex_unlock(&g_input_snap_mu);
}

static dispatch_queue_t audio_route_queue(void) {
    static dispatch_queue_t q;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ q = dispatch_queue_create("com.kitlangton.blood-hex.audio-route", DISPATCH_QUEUE_SERIAL); });
    return q;
}

static void hex_audio_handle_route_changed_flag(
    atomic_bool *dirty, UInt32 num_addrs,
    const AudioObjectPropertyAddress *addrs, HexAudioInputSnap (*capture_fn)(void)
) {
    bool wants_refresh = false;
    if (hex_audio_addrs_are_urgent(num_addrs, addrs, &wants_refresh)) {
        if (dirty) atomic_store_explicit(dirty, true, memory_order_release);
        atomic_fetch_add_explicit(&g_audio_route_gen, 1u, memory_order_acq_rel);
        if (wants_refresh && capture_fn) (void)check_and_update_input_snapshot(capture_fn);
        hex_mac_wake_ui();
        return;
    }
    // Inventory-only churn skips bumps/wakes when the external input set is unchanged.
    if (!capture_fn || check_and_update_input_snapshot(capture_fn)) {
        atomic_fetch_add_explicit(&g_audio_route_gen, 1u, memory_order_acq_rel);
        hex_mac_wake_ui();
    }
}

static HexAudioInputSnap capture_external_input_snapshot(void);

static AudioObjectPropertyListenerBlock make_route_listener_block(
    HexAudioRouteBox *box, HexAudioInputSnap (*capture_fn)(void)
) {
    return [^(UInt32 num_addrs, const AudioObjectPropertyAddress *addrs) {
        hex_audio_handle_route_changed_flag(&box->dirty, num_addrs, addrs, capture_fn);
    } copy];
}

static OSStatus on_audio_input(
    void *inRefCon,
    AudioUnitRenderActionFlags *ioActionFlags,
    const AudioTimeStamp *inTimeStamp,
    UInt32 inBusNumber,
    UInt32 inNumberFrames,
    AudioBufferList *ioData
) {
    (void)ioData;
    HexAudio *a = (HexAudio *)inRefCon;
    if (!a || inNumberFrames == 0) return noErr;
    if (inNumberFrames > a->scratch_frames) {
        atomic_fetch_add_explicit(&a->dropped, (uint64_t)inNumberFrames, memory_order_relaxed);
        return noErr;
    }

    UInt32 ch = a->channels;
    AudioBufferList abl;
    abl.mNumberBuffers = 1;
    abl.mBuffers[0].mNumberChannels = ch;
    abl.mBuffers[0].mDataByteSize = inNumberFrames * ch * (UInt32)sizeof(float);
    abl.mBuffers[0].mData = a->scratch;
    OSStatus st = AudioUnitRender(a->unit, ioActionFlags, inTimeStamp, inBusNumber, inNumberFrames, &abl);
    if (st != noErr) return st;

    // Downmix interleaved channels to mono and scrub NaN/Inf so corrupt hardware frames never poison DSP/ASR.
    const float *src = a->scratch;
    float *mono = a->mono_tmp;
    if (ch == 1u) {
        for (UInt32 i = 0; i < inNumberFrames; i++) {
            float v = src[i];
            mono[i] = isfinite(v) ? v : 0.0f;
        }
    } else if (ch == 2u) {
        for (UInt32 i = 0; i < inNumberFrames; i++) {
            float l = src[i * 2u];
            float r = src[i * 2u + 1u];
            l = isfinite(l) ? l : 0.0f;
            r = isfinite(r) ? r : 0.0f;
            mono[i] = 0.5f * (l + r);
        }
    } else {
        float inv = 1.0f / (float)ch;
        for (UInt32 i = 0; i < inNumberFrames; i++) {
            float sum = 0.0f;
            UInt32 base = i * ch;
            for (UInt32 c = 0; c < ch; c++) {
                float v = src[base + c];
                if (isfinite(v)) sum += v;
            }
            mono[i] = sum * inv;
        }
    }

    uint64_t w = atomic_load_explicit(&a->write_pos, memory_order_relaxed);
    uint64_t r = atomic_load_explicit(&a->read_pos, memory_order_acquire);
    uint64_t used = w - r;
    uint64_t avail = AUDIO_RING_CAP > used ? (AUDIO_RING_CAP - used) : 0;
    uint64_t to_write = inNumberFrames <= avail ? (uint64_t)inNumberFrames : avail;
    if (to_write < inNumberFrames) {
        atomic_fetch_add_explicit(&a->dropped, (uint64_t)inNumberFrames - to_write, memory_order_relaxed);
    }
    uint64_t idx = w & AUDIO_RING_MASK;
    uint64_t first = AUDIO_RING_CAP - idx;
    if (first > to_write) first = to_write;
    if (first > 0) memcpy(a->ring + idx, mono, (size_t)first * sizeof(float));
    if (to_write > first) memcpy(a->ring, mono + first, (size_t)(to_write - first) * sizeof(float));
    atomic_store_explicit(&a->write_pos, w + to_write, memory_order_release);
    return noErr;
}

uint64_t hex_mac_mic_auth_status(void) {
    @autoreleasepool {
        AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
        switch (st) {
            case AVAuthorizationStatusNotDetermined: return 0;
            case AVAuthorizationStatusRestricted:    return 1;
            case AVAuthorizationStatusDenied:        return 2;
            case AVAuthorizationStatusAuthorized:    return 3;
        }
        return 0;
    }
}

uint64_t hex_mac_mic_request_auth(void) {
    @autoreleasepool {
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted) {
            (void)granted;
            hex_mac_wake_ui();
        }];
        return 1;
    }
}

static void remove_listeners(HexAudio *a) {
    if (!a) return;
    AudioObjectPropertyListenerBlock blk = a->listener_block ? CFBridgingRelease(a->listener_block) : nil;
    a->listener_block = NULL;
    if (blk && a->listener_mask != 0) {
        dispatch_queue_t rq = audio_route_queue();
        if (a->listener_mask & 1u) AudioObjectRemovePropertyListenerBlock(kAudioObjectSystemObject, &kDefaultInAddr, rq, blk);
        if (a->listener_mask & 2u) {
            AudioObjectRemovePropertyListenerBlock(kAudioObjectSystemObject, &kDevicesAddr, rq, blk);
            release_input_snap_ref();
        }
        if (a->listener_mask & 4u) AudioObjectRemovePropertyListenerBlock(kAudioObjectSystemObject, &kServiceRestartAddr, rq, blk);
        if (a->dev_id != kAudioObjectUnknown) {
            if (a->listener_mask & 8u) AudioObjectRemovePropertyListenerBlock(a->dev_id, &kNominalRateAddr, rq, blk);
            if (a->listener_mask & 16u) AudioObjectRemovePropertyListenerBlock(a->dev_id, &kDeviceAliveAddr, rq, blk);
        }
    }
    a->listener_mask = 0;
    if (a->route_box) { (void)CFBridgingRelease(a->route_box); a->route_box = NULL; }
}

// Returns 1 if dev_id has >= 1 input channel, 0 if confirmed zero-input, -1 on HAL/alloc failure.
static int query_device_has_input(AudioDeviceID dev_id) {
    if (dev_id == kAudioObjectUnknown) return -1;
    AudioObjectPropertyAddress addr = {
        kAudioDevicePropertyStreamConfiguration,
        kAudioDevicePropertyScopeInput,
        kAudioObjectPropertyElementMain,
    };
    UInt32 sz = 0;
    if (AudioObjectGetPropertyDataSize(dev_id, &addr, 0, NULL, &sz) != noErr) return -1;
    if (sz == 0u) return 0;
    const size_t header = offsetof(AudioBufferList, mBuffers);
    if (sz < header) return -1;
    const UInt32 capacity = sz;
    AudioBufferList *abl = (AudioBufferList *)malloc(sz);
    if (!abl) return -1;
    int has_in = 0;
    if (AudioObjectGetPropertyData(dev_id, &addr, 0, NULL, &sz, abl) != noErr ||
        sz < header || sz > capacity) {
        has_in = -1;
    } else {
        UInt32 max_bufs = (UInt32)((sz - header) / sizeof(AudioBuffer));
        if (abl->mNumberBuffers > max_bufs) {
            has_in = -1;
        } else {
            for (UInt32 i = 0u; i < abl->mNumberBuffers; i++) {
                if (abl->mBuffers[i].mNumberChannels > 0u) { has_in = 1; break; }
            }
        }
    }
    free(abl);
    return has_in;
}

static bool device_has_input(AudioDeviceID dev_id) {
    return query_device_has_input(dev_id) > 0;
}

// Returns 1 if dev_id is one of Blood Hex's own aggregate devices, 0 if external, -1 on failure.
static int query_device_is_own_aggregate(AudioDeviceID dev_id) {
    if (dev_id == kAudioObjectUnknown) return -1;
    AudioObjectPropertyAddress addr = {
        kAudioDevicePropertyDeviceUID,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    CFStringRef s = NULL;
    UInt32 sz = sizeof(s);
    if (AudioObjectGetPropertyData(dev_id, &addr, 0, NULL, &sz, &s) != noErr ||
        sz != sizeof(s) || !s) {
        return -1;
    }
    if (CFGetTypeID(s) != CFStringGetTypeID()) {
        CFRelease(s);
        return -1;
    }
    CFIndex len = CFStringGetLength(s);
    if (len <= 0) {
        CFRelease(s);
        return -1;
    }
    char stack_buf[256];
    int res = -1;
    if (CFStringGetCString(s, stack_buf, (CFIndex)sizeof(stack_buf), kCFStringEncodingUTF8)) {
        res = hex_audio_uid_is_own_aggregate(stack_buf) ? 1 : 0;
    } else {
        CFIndex max_bytes = CFStringGetMaximumSizeForEncoding(len, kCFStringEncodingUTF8);
        if (max_bytes >= 0 && max_bytes < (CFIndex)(1024 * 1024)) {
            char *heap_buf = (char *)malloc((size_t)max_bytes + 1u);
            if (heap_buf) {
                if (CFStringGetCString(s, heap_buf, max_bytes + 1, kCFStringEncodingUTF8)) {
                    res = hex_audio_uid_is_own_aggregate(heap_buf) ? 1 : 0;
                }
                free(heap_buf);
            }
        }
    }
    CFRelease(s);
    return res;
}

static HexAudioInputSnap capture_external_input_snapshot(void) {
    HexAudioInputSnap snap;
    memset(&snap, 0, sizeof(snap));

    UInt32 sz = 0u;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &kDevicesAddr, 0, NULL, &sz) != noErr) {
        snap.overflow = true;
        return snap;
    }
    if (sz == 0u) return snap;
    if ((sz % (UInt32)sizeof(AudioDeviceID)) != 0u) {
        snap.overflow = true;
        return snap;
    }
    const UInt32 capacity = sz;
    AudioDeviceID *devs = (AudioDeviceID *)malloc(sz);
    if (!devs) {
        snap.overflow = true;
        return snap;
    }
    OSStatus st = AudioObjectGetPropertyData(kAudioObjectSystemObject, &kDevicesAddr, 0, NULL, &sz, devs);
    if (st != noErr || sz > capacity || (sz % (UInt32)sizeof(AudioDeviceID)) != 0u) {
        free(devs);
        snap.overflow = true;
        return snap;
    }
    UInt32 n = sz / (UInt32)sizeof(AudioDeviceID);
    for (UInt32 i = 0u; i < n; i++) {
        int has_in = query_device_has_input(devs[i]);
        if (has_in < 0) {
            snap.overflow = true;
            break;
        }
        if (has_in == 0) continue;
        int is_own = query_device_is_own_aggregate(devs[i]);
        if (is_own < 0) {
            snap.overflow = true;
            break;
        }
        if (is_own > 0) continue;
        if (snap.count >= AUDIO_INPUT_SNAP_CAP) {
            snap.overflow = true;
            break;
        }
        snap.ids[snap.count++] = devs[i];
    }
    free(devs);
    if (!snap.overflow && snap.count > 1u) {
        snap.count = sort_unique_audio_ids(snap.ids, snap.count);
    }
    return snap;
}

static NSString *copy_device_string(AudioDeviceID dev_id, AudioObjectPropertySelector sel) {
    AudioObjectPropertyAddress addr = {
        sel,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    CFStringRef s = NULL;
    UInt32 sz = sizeof(s);
    if (AudioObjectGetPropertyData(dev_id, &addr, 0, NULL, &sz, &s) != noErr || !s) return nil;
    return (__bridge_transfer NSString *)s;
}

static AudioDeviceID resolve_input_device(const uint8_t *uid, uint64_t uid_len) {
    AudioDeviceID dev = kAudioObjectUnknown;
    UInt32 sz = sizeof(dev);
    if (uid_len == 0) {
        if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &kDefaultInAddr, 0, NULL, &sz, &dev) != noErr)
            return kAudioObjectUnknown;
        return dev;
    }
    if (!uid) return kAudioObjectUnknown;
    @autoreleasepool {
        NSString *want = [[NSString alloc] initWithBytes:uid length:(NSUInteger)uid_len encoding:NSUTF8StringEncoding];
        if (!want.length) return kAudioObjectUnknown;
        AudioObjectPropertyAddress translate = {
            kAudioHardwarePropertyTranslateUIDToDevice, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain,
        };
        if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &translate, sizeof(want), &want, &sz, &dev) != noErr ||
            dev == kAudioObjectUnknown || !device_has_input(dev)) return kAudioObjectUnknown;
        return dev;
    }
}

uint64_t hex_mac_audio_list_inputs(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0;
    @autoreleasepool {
        AudioDeviceID def_id = kAudioObjectUnknown;
        UInt32 def_sz = sizeof(def_id);
        (void)AudioObjectGetPropertyData(kAudioObjectSystemObject, &kDefaultInAddr, 0, NULL, &def_sz, &def_id);

        UInt32 sz = 0;
        if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &kDevicesAddr, 0, NULL, &sz) != noErr || sz < sizeof(AudioDeviceID)) {
            return 0;
        }
        const UInt32 capacity = sz;
        AudioDeviceID *devs = (AudioDeviceID *)malloc(sz);
        if (!devs) return 0;
        NSMutableString *buf = [NSMutableString string];
        if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &kDevicesAddr, 0, NULL, &sz, devs) == noErr && sz <= capacity) {
            UInt32 n = sz / (UInt32)sizeof(AudioDeviceID);
            for (UInt32 i = 0; i < n; i++) {
                if (!device_has_input(devs[i])) continue;
                NSString *duid = copy_device_string(devs[i], kAudioDevicePropertyDeviceUID);
                NSString *dname = copy_device_string(devs[i], kAudioObjectPropertyName);
                if (!duid || duid.length == 0 || !dname || dname.length == 0) continue;
                NSString *clean_uid = [[duid stringByReplacingOccurrencesOfString:@"\t" withString:@" "]
                    stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
                NSString *clean_name = [[dname stringByReplacingOccurrencesOfString:@"\t" withString:@" "]
                    stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
                UInt32 transport = 0;
                UInt32 tr_sz = sizeof(transport);
                AudioObjectPropertyAddress tr_addr = {
                    kAudioDevicePropertyTransportType,
                    kAudioObjectPropertyScopeGlobal,
                    kAudioObjectPropertyElementMain,
                };
                (void)AudioObjectGetPropertyData(devs[i], &tr_addr, 0, NULL, &tr_sz, &transport);
                int is_bt = (transport == kAudioDeviceTransportTypeBluetooth || transport == kAudioDeviceTransportTypeBluetoothLE) ? 1 : 0;
                int is_bi = (transport == kAudioDeviceTransportTypeBuiltIn) ? 1 : 0;
                int is_virt = (transport == kAudioDeviceTransportTypeVirtual ||
                               transport == kAudioDeviceTransportTypeAggregate ||
                               transport == kAudioDeviceTransportTypeAutoAggregate) ? 1 : 0;
                int is_cont = (transport == kAudioDeviceTransportTypeContinuityCaptureWired ||
                               transport == kAudioDeviceTransportTypeContinuityCaptureWireless) ? 1 : 0;
                [buf appendFormat:@"%@\t%@\t%d\t%d\t%d\t%d\t%d\n", clean_uid, clean_name, (devs[i] == def_id) ? 1 : 0, is_bt, is_bi, is_virt, is_cont];
            }
        }
        free(devs);
        const char *utf8 = buf.UTF8String;
        uint64_t len = utf8 ? (uint64_t)strlen(utf8) : 0;
        uint64_t copied = hex_utf8_safe_prefix(utf8, len, out_cap);
        if (copied > 0) memcpy(out, utf8, (size_t)copied);
        return copied;
    }
}

uint64_t hex_mac_audio_open(void) {
    return hex_mac_audio_open_device(NULL, 0);
}

uint64_t hex_mac_audio_open_device(const uint8_t *uid, uint64_t uid_len) {
    AudioDeviceID dev_id = resolve_input_device(uid, uid_len);
    if (dev_id == kAudioObjectUnknown) {
        return 0;
    }

    AudioComponentDescription desc = {
        .componentType = kAudioUnitType_Output,
        .componentSubType = kAudioUnitSubType_HALOutput,
        .componentManufacturer = kAudioUnitManufacturer_Apple,
        .componentFlags = 0,
        .componentFlagsMask = 0,
    };
    AudioComponent comp = AudioComponentFindNext(NULL, &desc);
    if (!comp) return 0;

    HexAudio *a = (HexAudio *)calloc(1, sizeof(*a));
    if (!a) return 0;
    a->dev_id = dev_id;
    a->ring = (float *)calloc(AUDIO_RING_CAP, sizeof(float));
    if (!a->ring) { free(a); return 0; }
    atomic_init(&a->write_pos, 0);
    atomic_init(&a->read_pos, 0);
    atomic_init(&a->dropped, 0);

    if (AudioComponentInstanceNew(comp, &a->unit) != noErr) goto fail;
    UInt32 enable_io = 1, disable_io = 0;
    if (AudioUnitSetProperty(a->unit, kAudioOutputUnitProperty_EnableIO, kAudioUnitScope_Input, 1, &enable_io, sizeof(enable_io)) != noErr) goto fail;
    if (AudioUnitSetProperty(a->unit, kAudioOutputUnitProperty_EnableIO, kAudioUnitScope_Output, 0, &disable_io, sizeof(disable_io)) != noErr) goto fail;
    if (AudioUnitSetProperty(a->unit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &dev_id, sizeof(dev_id)) != noErr) goto fail;
    // Request a low-latency 256-frame (~5.3 ms @ 48 kHz) HAL device buffer so HUD animation stays immediate.
    AudioObjectPropertyAddress buf_addr = {
        kAudioDevicePropertyBufferFrameSize,
        kAudioDevicePropertyScopeInput,
        kAudioObjectPropertyElementMain,
    };
    UInt32 want_buf = 256u;
    (void)AudioObjectSetPropertyData(dev_id, &buf_addr, 0, NULL, sizeof(want_buf), &want_buf);

    AudioStreamBasicDescription dev_fmt;
    UInt32 fmt_sz = sizeof(dev_fmt);
    if (AudioUnitGetProperty(a->unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Input, 1, &dev_fmt, &fmt_sz) != noErr) goto fail;

    Float64 nom_sr = 0.0;
    UInt32 sr_sz = sizeof(nom_sr);
    double sr = dev_fmt.mSampleRate;
    if (sr < 8000.0 && AudioObjectGetPropertyData(dev_id, &kNominalRateAddr, 0, NULL, &sr_sz, &nom_sr) == noErr) {
        sr = nom_sr;
    }
    if (!isfinite(sr) || sr < 8000.0 || sr > 384000.0) goto fail;

    // Capture all active input channels (up to 8) so USB/XLR interfaces on Input 2+ aren't silenced.
    UInt32 ch = dev_fmt.mChannelsPerFrame;
    if (ch == 0) ch = 1u;
    if (ch > AUDIO_MAX_CHANNELS) ch = AUDIO_MAX_CHANNELS;

    AudioStreamBasicDescription out_fmt = {
        .mSampleRate = sr,
        .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        .mBytesPerPacket = ch * (UInt32)sizeof(float),
        .mFramesPerPacket = 1,
        .mBytesPerFrame = ch * (UInt32)sizeof(float),
        .mChannelsPerFrame = ch,
        .mBitsPerChannel = 32,
        .mReserved = 0,
    };
    if (AudioUnitSetProperty(a->unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, 1, &out_fmt, sizeof(out_fmt)) != noErr) {
        if (ch == 1u) goto fail;
        ch = 1u;
        out_fmt.mChannelsPerFrame = 1u;
        out_fmt.mBytesPerFrame = (UInt32)sizeof(float);
        out_fmt.mBytesPerPacket = (UInt32)sizeof(float);
        if (AudioUnitSetProperty(a->unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, 1, &out_fmt, sizeof(out_fmt)) != noErr) goto fail;
    }

    a->channels = ch;
    a->sample_rate = (uint32_t)(sr + 0.5);

    UInt32 max_slice = 0;
    UInt32 slice_sz = sizeof(max_slice);
    (void)AudioUnitGetProperty(a->unit, kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitScope_Global, 0, &max_slice, &slice_sz);
    UInt32 scratch_frames = max_slice > AUDIO_MIN_SCRATCH ? max_slice : AUDIO_MIN_SCRATCH;
    if (scratch_frames > 65536u) scratch_frames = 65536u;
    a->scratch_frames = scratch_frames;
    a->scratch = (float *)calloc((size_t)scratch_frames * (size_t)ch, sizeof(float));
    a->mono_tmp = (float *)calloc((size_t)scratch_frames, sizeof(float));
    if (!a->scratch || !a->mono_tmp) goto fail;

    AURenderCallbackStruct cb = { .inputProc = on_audio_input, .inputProcRefCon = a };
    if (AudioUnitSetProperty(a->unit, kAudioOutputUnitProperty_SetInputCallback, kAudioUnitScope_Global, 0, &cb, sizeof(cb)) != noErr) goto fail;
    if (AudioUnitInitialize(a->unit) != noErr) goto fail;

    // Re-check MaximumFramesPerSlice post-init and grow scratch before starting the render callback.
    UInt32 post_slice = 0;
    slice_sz = sizeof(post_slice);
    if (AudioUnitGetProperty(a->unit, kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitScope_Global, 0, &post_slice, &slice_sz) == noErr &&
        post_slice > a->scratch_frames && post_slice <= 131072u) {
        float *ns = (float *)calloc((size_t)post_slice * (size_t)ch, sizeof(float));
        float *nm = (float *)calloc((size_t)post_slice, sizeof(float));
        if (!ns || !nm) { free(ns); free(nm); goto fail; }
        free(a->scratch); free(a->mono_tmp);
        a->scratch = ns; a->mono_tmp = nm; a->scratch_frames = post_slice;
    }

    if (AudioOutputUnitStart(a->unit) != noErr) goto fail;

    {
        HexAudioRouteBox *box = [HexAudioRouteBox new];
        if (!box) { AudioOutputUnitStop(a->unit); goto fail; }
        atomic_init(&box->dirty, false);
        AudioObjectPropertyListenerBlock blk = make_route_listener_block(box, capture_external_input_snapshot);
        a->route_box = (void *)CFBridgingRetain(box);
        a->listener_block = (void *)CFBridgingRetain(blk);
        dispatch_queue_t rq = audio_route_queue();
        if (AudioObjectAddPropertyListenerBlock(kAudioObjectSystemObject, &kDefaultInAddr, rq, blk) == noErr) a->listener_mask |= 1u;
        acquire_input_snap_ref_with(capture_external_input_snapshot);
        if (AudioObjectAddPropertyListenerBlock(kAudioObjectSystemObject, &kDevicesAddr, rq, blk) == noErr) a->listener_mask |= 2u;
        else release_input_snap_ref();
        if (AudioObjectAddPropertyListenerBlock(kAudioObjectSystemObject, &kServiceRestartAddr, rq, blk) == noErr) a->listener_mask |= 4u;
        if (AudioObjectAddPropertyListenerBlock(dev_id, &kNominalRateAddr, rq, blk) == noErr) a->listener_mask |= 8u;
        if (AudioObjectAddPropertyListenerBlock(dev_id, &kDeviceAliveAddr, rq, blk) == noErr) a->listener_mask |= 16u;
    }
    return (uint64_t)(uintptr_t)a;

fail:
    remove_listeners(a);
    if (a->unit) { AudioUnitUninitialize(a->unit); AudioComponentInstanceDispose(a->unit); }
    free(a->ring); free(a->scratch); free(a->mono_tmp); free(a);
    return 0;
}

uint64_t hex_mac_audio_close(uint64_t handle) {
    HexAudio *a = (HexAudio *)(uintptr_t)handle;
    if (!a) return 0;
    remove_listeners(a);
    if (a->unit) { AudioOutputUnitStop(a->unit); AudioUnitUninitialize(a->unit); AudioComponentInstanceDispose(a->unit); }
    free(a->ring); free(a->scratch); free(a->mono_tmp); free(a);
    return 1;
}

uint64_t hex_mac_audio_sample_rate(uint64_t handle) {
    HexAudio *a = (HexAudio *)(uintptr_t)handle;
    return a ? (uint64_t)a->sample_rate : 0;
}

uint64_t hex_mac_audio_channels(uint64_t handle) {
    HexAudio *a = (HexAudio *)(uintptr_t)handle;
    return a ? (uint64_t)a->channels : 0;
}

uint64_t hex_mac_audio_drain(uint64_t handle, float *out, uint64_t out_cap) {
    HexAudio *a = (HexAudio *)(uintptr_t)handle;
    if (!a || !out || out_cap == 0) return 0;
    uint64_t r = atomic_load_explicit(&a->read_pos, memory_order_relaxed);
    uint64_t w = atomic_load_explicit(&a->write_pos, memory_order_acquire);
    uint64_t avail = w - r;
    uint64_t n = avail < out_cap ? avail : out_cap;
    if (n == 0) return 0;
    uint64_t idx = r & AUDIO_RING_MASK;
    uint64_t first = AUDIO_RING_CAP - idx;
    if (first > n) first = n;
    memcpy(out, a->ring + idx, (size_t)first * sizeof(float));
    if (n > first) memcpy(out + first, a->ring, (size_t)(n - first) * sizeof(float));
    atomic_store_explicit(&a->read_pos, r + n, memory_order_release);
    return n;
}

uint64_t hex_mac_audio_dropped(uint64_t handle) {
    HexAudio *a = (HexAudio *)(uintptr_t)handle;
    return a ? atomic_load_explicit(&a->dropped, memory_order_relaxed) : 0;
}

uint64_t hex_mac_audio_route_dirty(uint64_t handle) {
    HexAudio *a = (HexAudio *)(uintptr_t)handle;
    if (!a || !a->route_box) return 0;
    return atomic_load_explicit(&((__bridge HexAudioRouteBox *)a->route_box)->dirty, memory_order_acquire) ? 1u : 0u;
}

uint64_t hex_mac_audio_route_gen(void) {
    return atomic_load_explicit(&g_audio_route_gen, memory_order_acquire);
}
