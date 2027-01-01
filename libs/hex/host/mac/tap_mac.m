#import "hex_host.h"
#import "audio_processes.h"
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/AudioHardwareTapping.h>
#import <CoreAudio/CATapDescription.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include "svf_dsp.h"

typedef struct MuffleDsp {
    double   sr;
    float    wet;
    float    lfo_phase;
    float    last_fc;
    float    last_q1;
    uint32_t warmup_left;
    bool     saw_signal;
    uint32_t wait_signal_left;
    SvfCh    s1_l, s1_r;
    SvfCh    s2_l, s2_r;
} MuffleDsp;

typedef struct MuffleState {
    AudioObjectID       tap_id;
    AudioDeviceID       agg_id;
    AudioDeviceID       out_dev_id;
    AudioDeviceIOProcID io_proc;
    AudioObjectID       self_proc;
    UInt32              tap_buf_idx;
    UInt32              tap_buffers;
    bool                running;
    MuffleDsp           dsp;
    atomic_bool         want_active;
    atomic_uint_fast64_t gen;
    atomic_uint_fast64_t retry_after_ns;
} MuffleState;

static MuffleState g_muffle = {
    .tap_id = kAudioObjectUnknown,
    .agg_id = kAudioObjectUnknown,
    .out_dev_id = kAudioObjectUnknown,
    .io_proc = NULL,
    .tap_buf_idx = 0u,
    .running = false,
};

static dispatch_queue_t muffle_queue(void) {
    static dispatch_queue_t q = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
            DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INTERACTIVE, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.muffle", attr);
    });
    return q;
}

static void dsp_reset(MuffleDsp *d, double sr) {
    memset(d, 0, sizeof(*d));
    d->sr = sr > 8000.0 ? sr : 48000.0;
    d->wet = 0.0f;
    d->lfo_phase = 0.0f;
    d->last_fc = -1.0f;
    d->last_q1 = -1.0f;
    // Wait up to 45 ms for the CoreAudio tap buffer to deliver live non-zero audio,
    // then hold 18 ms of clean dry passthrough so the dive transition always starts
    // audibly from 100% crisp audio rather than jumping in mid-sweep.
    d->saw_signal = false;
    d->wait_signal_left = (uint32_t)(0.045 * d->sr);
    d->warmup_left = (uint32_t)(0.018 * d->sr);
    float f_hi = (float)(d->sr * 0.44);
    if (f_hi > 19000.0f) f_hi = 19000.0f;
    svf_set_lp(&d->s1_l, d->sr, f_hi, 0.707f);
    svf_set_lp(&d->s1_r, d->sr, f_hi, 0.707f);
    svf_set_lp(&d->s2_l, d->sr, f_hi, 0.707f);
    svf_set_lp(&d->s2_r, d->sr, f_hi, 0.707f);
}

static OSStatus on_muffle_io(
    AudioObjectID inDevice,
    const AudioTimeStamp *inNow,
    const AudioBufferList *inInputData,
    const AudioTimeStamp *inInputTime,
    AudioBufferList *outOutputData,
    const AudioTimeStamp *inOutputTime,
    void *inClientData
) {
    (void)inDevice; (void)inNow; (void)inInputTime; (void)inOutputTime;
    MuffleState *st = (MuffleState *)inClientData;
    if (!st || !outOutputData || outOutputData->mNumberBuffers == 0) return noErr;

    for (UInt32 b = 0; b < outOutputData->mNumberBuffers; b++) {
        if (outOutputData->mBuffers[b].mData && outOutputData->mBuffers[b].mDataByteSize > 0) {
            memset(outOutputData->mBuffers[b].mData, 0, outOutputData->mBuffers[b].mDataByteSize);
        }
    }

    // Reject route/layout changes. HAL leaves disabled physical streams in the list as NULLs.
    if (!inInputData || !st->tap_buffers || inInputData->mNumberBuffers != st->tap_buf_idx + st->tap_buffers) return noErr;
    for (UInt32 b = 0; b < st->tap_buf_idx; ++b) {
        if (inInputData->mBuffers[b].mData) return noErr;
    }
    const AudioBuffer *ob0 = &outOutputData->mBuffers[0];
    if (!ob0->mData || !ob0->mNumberChannels) return noErr;
    UInt32 n_frames = ob0->mDataByteSize / sizeof(float) / ob0->mNumberChannels;

    // Read strictly from the process tap buffer (skipping any microphone input buffers on duplex devices).
    const float *in_l = NULL;
    const float *in_r = NULL;
    UInt32 in_stride = 1u;
    const AudioBuffer *ib0 = &inInputData->mBuffers[st->tap_buf_idx];
    if (st->tap_buffers == 1 && ib0->mData && ib0->mNumberChannels == 2u) {
        in_l = (const float *)ib0->mData;
        in_r = in_l + 1;
        in_stride = ib0->mNumberChannels;
        UInt32 in_frames = ib0->mDataByteSize / (UInt32)(sizeof(float) * in_stride);
        if (in_frames < n_frames) n_frames = in_frames;
    } else if (st->tap_buffers == 2 && ib0->mData && ib0->mNumberChannels == 1u) {
        in_l = (const float *)ib0->mData;
        const AudioBuffer *right = &inInputData->mBuffers[st->tap_buf_idx + 1];
        if (!right->mData || right->mNumberChannels != 1) return noErr;
        in_r = right->mData;
        if (right->mDataByteSize / sizeof(float) < n_frames) n_frames = right->mDataByteSize / sizeof(float);
        in_stride = 1u;
        UInt32 in_frames = ib0->mDataByteSize / (UInt32)sizeof(float);
        if (in_frames < n_frames) n_frames = in_frames;
    } else {
        return noErr;
    }

    float *out_l = NULL;
    float *out_r = NULL;
    UInt32 out_stride = 1u;
    if (ob0->mNumberChannels >= 2u) {
        out_l = (float *)ob0->mData;
        out_r = out_l + 1;
        out_stride = ob0->mNumberChannels;
    } else {
        out_l = (float *)ob0->mData;
        if (outOutputData->mNumberBuffers >= 2) {
            const AudioBuffer *right = &outOutputData->mBuffers[1];
            if (!right->mData || right->mNumberChannels != 1) return noErr;
            out_r = right->mData;
            if (right->mDataByteSize / sizeof(float) < n_frames) n_frames = right->mDataByteSize / sizeof(float);
        }
        out_stride = 1u;
    }

    MuffleDsp *d = &st->dsp;
    bool want = atomic_load_explicit(&st->want_active, memory_order_acquire);
    // Silky 320 ms underwater dive on press, 280 ms rise back to clear air on release.
    float step_per_sample = want
        ? (float)(1.0 / (0.320 * d->sr))
        : (float)(1.0 / (0.280 * d->sr));
    float lfo_inc = (float)(2.0 * M_PI * 0.35 / d->sr);
    float f_hi = (float)(d->sr * 0.44);
    if (f_hi > 19000.0f) f_hi = 19000.0f;

    if (want && !d->saw_signal && d->wait_signal_left > 0u) {
        for (UInt32 k = 0; k < n_frames; k += 8u) {
            float al = fabsf(in_l[k * in_stride]);
            float ar = fabsf(in_r[k * in_stride]);
            if (al > 1e-5f || ar > 1e-5f) {
                d->saw_signal = true;
                break;
            }
        }
        if (!d->saw_signal) {
            if (d->wait_signal_left > n_frames) d->wait_signal_left -= n_frames;
            else { d->wait_signal_left = 0u; d->saw_signal = true; }
        }
    }

    for (UInt32 i = 0; i < n_frames; i++) {
        float target_wet = 0.0f;
        if (want) {
            if (!d->saw_signal) {
                target_wet = 0.0f;
            } else if (d->warmup_left > 0u) {
                d->warmup_left -= 1u;
                target_wet = 0.0f;
            } else {
                target_wet = 1.0f;
            }
        }
        if (d->wet < target_wet) {
            d->wet += step_per_sample;
            if (d->wet > target_wet) d->wet = target_wet;
        } else if (d->wet > target_wet) {
            d->wet -= step_per_sample;
            if (d->wet < target_wet) d->wet = target_wet;
        }
        d->lfo_phase += lfo_inc;
        if (d->lfo_phase > (float)(2.0 * M_PI)) d->lfo_phase -= (float)(2.0 * M_PI);

        float w = d->wet * d->wet * (3.0f - 2.0f * d->wet);
        if ((i & 31u) == 0u) {
            float lfo = sinf(d->lfo_phase) * 32.0f * w;
            float fc = f_hi * powf(340.0f / f_hi, w) + lfo;
            if (fc < 160.0f) fc = 160.0f;
            float q1 = 0.707f + 0.143f * w;
            if (fabsf(fc - d->last_fc) > 1.5f || fabsf(q1 - d->last_q1) > 0.01f) {
                d->last_fc = fc;
                d->last_q1 = q1;
                svf_set_lp(&d->s1_l, d->sr, fc, q1);
                svf_set_lp(&d->s1_r, d->sr, fc, q1);
                svf_set_lp(&d->s2_l, d->sr, fc, 0.707f);
                svf_set_lp(&d->s2_r, d->sr, fc, 0.707f);
            }
        }

        float xl = in_l[i * in_stride];
        float xr = in_r[i * in_stride];
        if (!isfinite(xl)) xl = 0;
        if (!isfinite(xr)) xr = 0;
        float fl = svf_tick_lp(&d->s2_l, svf_tick_lp(&d->s1_l, xl));
        float fr = svf_tick_lp(&d->s2_r, svf_tick_lp(&d->s1_r, xr));

        float engage = d->wet < 0.05f ? (d->wet * 20.0f) : 1.0f;
        float cross = 0.24f * w;
        float ml = fl * (1.0f - cross) + fr * cross;
        float mr = fr * (1.0f - cross) + fl * cross;
        float gain = 1.0f - 0.62f * w;
        float yl = (xl * (1.0f - engage) + ml * engage) * gain;
        float yr = (xr * (1.0f - engage) + mr * engage) * gain;

        if (out_r) {
            out_l[i * out_stride] = yl;
            out_r[i * out_stride] = yr;
        } else {
            out_l[i] = 0.5f * (yl + yr);
        }
    }

    return noErr;
}

static const AudioObjectPropertyAddress kDefaultOutput = {
    kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain,
};

static AudioDeviceID get_default_output_dev(void) {
    AudioDeviceID dev = kAudioObjectUnknown;
    UInt32 sz = sizeof(dev);
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &kDefaultOutput, 0, NULL, &sz, &dev) != noErr) {
        return kAudioObjectUnknown;
    }
    return dev;
}

// A zero-input output device has a valid, possibly header-only AudioBufferList.
// Never interpret a failed HAL query as zero: buffer 0 may be a live microphone.
static AudioBufferList *copy_inputs(AudioDeviceID dev) {
    AudioObjectPropertyAddress addr = {
        kAudioDevicePropertyStreamConfiguration, kAudioDevicePropertyScopeInput, kAudioObjectPropertyElementMain,
    };
    const size_t header = offsetof(AudioBufferList, mBuffers);
    UInt32 sz = 0;
    if (AudioObjectGetPropertyDataSize(dev, &addr, 0, NULL, &sz) != noErr || sz < header) return NULL;
    AudioBufferList *abl = malloc(sz);
    if (!abl) return NULL;
    if (AudioObjectGetPropertyData(dev, &addr, 0, NULL, &sz, abl) != noErr ||
        sz < header || abl->mNumberBuffers > (sz - header) / sizeof(AudioBuffer)) {
        free(abl);
        return NULL;
    }
    return abl;
}

static bool tap_layout(AudioDeviceID dev, AudioDeviceID agg, UInt32 *offset, UInt32 *count) {
    AudioBufferList *physical = copy_inputs(dev);
    AudioBufferList *inputs = copy_inputs(agg);
    bool ok = false;
    if (physical && inputs && inputs->mNumberBuffers > physical->mNumberBuffers) {
        UInt32 first = physical->mNumberBuffers;
        UInt32 n = inputs->mNumberBuffers - first;
        ok = (n == 1 && inputs->mBuffers[first].mNumberChannels == 2) ||
             (n == 2 && inputs->mBuffers[first].mNumberChannels == 1 &&
                        inputs->mBuffers[first + 1].mNumberChannels == 1);
        for (UInt32 i = 0; ok && i < first; ++i) {
            ok = inputs->mBuffers[i].mNumberChannels == physical->mBuffers[i].mNumberChannels;
        }
        *offset = first;
        *count = n;
    }
    free(inputs);
    free(physical);
    return ok;
}

static bool enable_only_tap(AudioDeviceID agg, AudioDeviceIOProcID proc, UInt32 first, UInt32 count) {
    if (!first) return true;
    AudioObjectPropertyAddress addr = {
        kAudioDevicePropertyIOProcStreamUsage, kAudioDevicePropertyScopeInput, kAudioObjectPropertyElementMain,
    };
    UInt32 sz = offsetof(AudioHardwareIOProcStreamUsage, mStreamIsOn) + (first + count) * sizeof(UInt32);
    AudioHardwareIOProcStreamUsage *usage = calloc(1, sz);
    if (!usage) return false;
    usage->mIOProc = proc;
    usage->mNumberStreams = first + count;
    for (UInt32 i = first; i < first + count; ++i) usage->mStreamIsOn[i] = 1;
    OSStatus status = AudioObjectSetPropertyData(agg, &addr, 0, NULL, sz, usage);
    free(usage);
    return status == noErr;
}

static NSString *copy_obj_uid(AudioObjectID obj, AudioObjectPropertySelector sel) {
    CFStringRef cf = NULL;
    UInt32 sz = sizeof(cf);
    AudioObjectPropertyAddress addr = {
        sel,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    if (AudioObjectGetPropertyData(obj, &addr, 0, NULL, &sz, &cf) != noErr || !cf) return nil;
    return CFBridgingRelease(cf);
}

static CATapDescription *g_tap_description;
static AudioObjectPropertyListenerBlock g_process_listener;
static AudioObjectPropertyListenerBlock g_output_listener;

static NSArray<NSNumber *> *tap_exclusions(AudioObjectID self_proc) {
    if (self_proc == kAudioObjectUnknown) return nil;
    size_t count;
    AudioObjectID *objects = hex_copy_process_list(&count);
    if (!objects) return nil;
    NSMutableArray<NSNumber *> *exclude = [NSMutableArray arrayWithObject:@(self_proc)];
    for (size_t i = 0; i < count; ++i) {
        if (objects[i] != self_proc && hex_exclude_audio_process(objects[i])) [exclude addObject:@(objects[i])];
    }
    free(objects);
    return exclude;
}

static void destroy_tap_on_queue(void) {
    if (g_output_listener) {
        AudioObjectRemovePropertyListenerBlock(kAudioObjectSystemObject, &kDefaultOutput, muffle_queue(), g_output_listener);
        g_output_listener = nil;
    }
    if (g_process_listener) {
        AudioObjectRemovePropertyListenerBlock(kAudioObjectSystemObject, &kHexProcessList, muffle_queue(), g_process_listener);
        g_process_listener = nil;
    }
    g_tap_description = nil;
    if (g_muffle.agg_id != kAudioObjectUnknown && g_muffle.io_proc) {
        if (g_muffle.running) {
            (void)AudioDeviceStop(g_muffle.agg_id, g_muffle.io_proc);
            g_muffle.running = false;
        }
        (void)AudioDeviceDestroyIOProcID(g_muffle.agg_id, g_muffle.io_proc);
        g_muffle.io_proc = NULL;
    }
    if (g_muffle.agg_id != kAudioObjectUnknown) {
        (void)AudioHardwareDestroyAggregateDevice(g_muffle.agg_id);
        g_muffle.agg_id = kAudioObjectUnknown;
    }
    if (g_muffle.tap_id != kAudioObjectUnknown) {
        if (@available(macOS 14.2, *)) {
            (void)AudioHardwareDestroyProcessTap(g_muffle.tap_id);
        }
        g_muffle.tap_id = kAudioObjectUnknown;
    }
    g_muffle.out_dev_id = kAudioObjectUnknown;
    g_muffle.tap_buf_idx = 0u;
    g_muffle.tap_buffers = 0u;
}

// Keep setup asynchronous. Let MediaGuard use its normal DuckOutput path on
// subsequent starts, but allow recovery after a transient HAL/permission error.
static void fail_tap_on_queue(void) {
    atomic_store_explicit(&g_muffle.retry_after_ns, UINT64_MAX, memory_order_release);
    destroy_tap_on_queue();
}

static void start_tap_on_queue(uint64_t gen);

// A meeting recorder may join during a long dictation or while the aggregate is warm.
// Reconcile on the serial HAL queue; the real-time callback never inspects processes.
static bool refresh_exclusions_on_queue(bool defer_snapshot_retry) {
    NSArray<NSNumber *> *exclude = tap_exclusions(hex_self_audio_process_object());
    if (!exclude && defer_snapshot_retry) {
        // Give a burst of process churn one queue turn to settle after the
        // bounded snapshot retries. Persistent failures still fail closed.
        AudioObjectID tap_id = g_muffle.tap_id;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_MSEC), muffle_queue(), ^{
            @autoreleasepool {
                if (g_muffle.tap_id == tap_id && !refresh_exclusions_on_queue(false)) fail_tap_on_queue();
            }
        });
        return true;
    }
    if (!exclude) return false;
    if ([g_tap_description.processes isEqualToArray:exclude]) return true;
    g_tap_description.processes = exclude;
    AudioObjectPropertyAddress addr = {
        kAudioTapPropertyDescription, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain,
    };
    CATapDescription *desc = g_tap_description;
    return AudioObjectSetPropertyData(g_muffle.tap_id, &addr, 0, NULL, sizeof(desc), &desc) == noErr;
}

static bool ensure_tap_ready_on_queue(void) {
    if (@available(macOS 14.2, *)) {
        AudioDeviceID out_dev = get_default_output_dev();
        AudioObjectID self_proc = hex_self_audio_process_object();
        UInt32 first = 0, count = 0;
        if (out_dev == kAudioObjectUnknown || self_proc == kAudioObjectUnknown) {
            destroy_tap_on_queue();
            return false;
        }
        if (g_muffle.io_proc && g_muffle.out_dev_id == out_dev && g_muffle.self_proc == self_proc &&
            tap_layout(out_dev, g_muffle.agg_id, &first, &count) &&
            first == g_muffle.tap_buf_idx && count == g_muffle.tap_buffers &&
            refresh_exclusions_on_queue(false)) return true;
        destroy_tap_on_queue();

        NSString *out_uid = copy_obj_uid(out_dev, kAudioDevicePropertyDeviceUID);
        if (!out_uid || out_uid.length == 0) return false;

        NSArray<NSNumber *> *exclude = tap_exclusions(self_proc);
        if (!exclude) return false;
        CATapDescription *desc = [[CATapDescription alloc] initStereoGlobalTapButExcludeProcesses:exclude];
        if (!desc) return false;
        desc.name = @"Blood Hex Muffle Tap";
        desc.privateTap = YES;
        desc.muteBehavior = CATapMutedWhenTapped;
#if defined(__MAC_26_0) && __MAC_OS_X_VERSION_MAX_ALLOWED >= __MAC_26_0
        if (@available(macOS 26.0, *)) {
            desc.bundleIDs = hex_own_bundle_ids();
        }
#endif

        AudioObjectID tap_id = kAudioObjectUnknown;
        OSStatus tap_st = AudioHardwareCreateProcessTap(desc, &tap_id);
        if (tap_st != noErr || tap_id == kAudioObjectUnknown) {
            fprintf(stderr, "[blood-hex] muffle tap failed status=%d (grant System Audio Recording)\n", (int)tap_st);
            return false;
        }
        NSString *tap_uid = copy_obj_uid(tap_id, kAudioTapPropertyUID);
        if (!tap_uid || tap_uid.length == 0) {
            (void)AudioHardwareDestroyProcessTap(tap_id);
            return false;
        }

        NSDictionary *agg_desc = @{
            @kAudioAggregateDeviceNameKey: @"Blood Hex Muffle",
            @kAudioAggregateDeviceUIDKey: [NSString stringWithFormat:@"%s%@", HEX_AUDIO_AGG_UID_MUFFLE_PREFIX, NSUUID.UUID.UUIDString],
            @kAudioAggregateDeviceMainSubDeviceKey: out_uid,
            @kAudioAggregateDeviceIsPrivateKey: @YES,
            @kAudioAggregateDeviceIsStackedKey: @NO,
            // Do not block the serial stop queue waiting for a paused process to supply audio.
            @kAudioAggregateDeviceTapAutoStartKey: @NO,
            @kAudioAggregateDeviceSubDeviceListKey: @[
                @{ @kAudioSubDeviceUIDKey: out_uid },
            ],
            @kAudioAggregateDeviceTapListKey: @[
                @{
                    @kAudioSubTapUIDKey: tap_uid,
                    @kAudioSubTapDriftCompensationKey: @YES,
                },
            ],
        };

        AudioDeviceID agg_id = kAudioObjectUnknown;
        if (AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)agg_desc, &agg_id) != noErr ||
            agg_id == kAudioObjectUnknown) {
            (void)AudioHardwareDestroyProcessTap(tap_id);
            return false;
        }

        if (!tap_layout(out_dev, agg_id, &first, &count)) {
            (void)AudioHardwareDestroyAggregateDevice(agg_id);
            (void)AudioHardwareDestroyProcessTap(tap_id);
            return false;
        }
        AudioDeviceIOProcID proc = NULL;
        if (AudioDeviceCreateIOProcID(agg_id, on_muffle_io, &g_muffle, &proc) != noErr || !proc) {
            (void)AudioHardwareDestroyAggregateDevice(agg_id);
            (void)AudioHardwareDestroyProcessTap(tap_id);
            return false;
        }

        g_muffle.tap_id = tap_id;
        g_muffle.agg_id = agg_id;
        g_muffle.out_dev_id = out_dev;
        g_muffle.tap_buf_idx = first;
        g_muffle.tap_buffers = count;
        g_muffle.self_proc = self_proc;
        g_muffle.io_proc = proc;
        g_muffle.running = false;
        g_tap_description = desc;
        g_process_listener = ^(UInt32 n, const AudioObjectPropertyAddress *addrs) {
            (void)n; (void)addrs;
            @autoreleasepool {
                if (g_muffle.tap_id == tap_id && !refresh_exclusions_on_queue(g_muffle.running)) fail_tap_on_queue();
            }
        };
        g_output_listener = ^(UInt32 n, const AudioObjectPropertyAddress *addrs) {
            (void)n; (void)addrs;
            @autoreleasepool {
                if (g_muffle.tap_id != tap_id || get_default_output_dev() == out_dev) return;
                // Release CATapMutedWhenTapped before attempting the new route.
                // A warm/releasing tap can stay torn down until the next start.
                uint64_t gen = atomic_load_explicit(&g_muffle.gen, memory_order_acquire);
                destroy_tap_on_queue();
                if (atomic_load_explicit(&g_muffle.want_active, memory_order_acquire)) start_tap_on_queue(gen);
            }
        };
        if (!enable_only_tap(agg_id, proc, first, count) ||
            AudioObjectAddPropertyListenerBlock(kAudioObjectSystemObject, &kHexProcessList, muffle_queue(),
                                                g_process_listener) != noErr ||
            AudioObjectAddPropertyListenerBlock(kAudioObjectSystemObject, &kDefaultOutput, muffle_queue(),
                                                g_output_listener) != noErr ||
            get_default_output_dev() != out_dev ||
            !refresh_exclusions_on_queue(false)) {
            destroy_tap_on_queue();
            return false;
        }
        return true;
    }
    return false;
}

static void start_tap_on_queue(uint64_t gen) {
    if (atomic_load_explicit(&g_muffle.gen, memory_order_acquire) != gen) return;
    if (!ensure_tap_ready_on_queue()) {
        fail_tap_on_queue();
        return;
    }
    if (atomic_load_explicit(&g_muffle.gen, memory_order_acquire) != gen || g_muffle.running) return;
    // A warm aggregate can change rate between captures. Only touch DSP while stopped.
    Float64 sr = 0;
    UInt32 sz = sizeof(sr);
    AudioObjectPropertyAddress rate = {
        kAudioDevicePropertyNominalSampleRate, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain,
    };
    if (AudioObjectGetPropertyData(g_muffle.agg_id, &rate, 0, NULL, &sz, &sr) != noErr ||
        !isfinite(sr) || sr < 8000 || sr > 768000) {
        fail_tap_on_queue();
        return;
    }
    dsp_reset(&g_muffle.dsp, sr);
    if (AudioDeviceStart(g_muffle.agg_id, g_muffle.io_proc) != noErr) {
        fail_tap_on_queue();
        return;
    }
    g_muffle.running = true;
}

static void schedule_idle_destroy(uint64_t expected_gen) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(120.0 * 1e9)), muffle_queue(), ^{
        if (atomic_load_explicit(&g_muffle.gen, memory_order_acquire) == expected_gen &&
            !atomic_load_explicit(&g_muffle.want_active, memory_order_acquire) &&
            !g_muffle.running) {
            destroy_tap_on_queue();
        }
    });
}

uint64_t hex_mac_muffle_start(void) {
    if (@available(macOS 14.2, *)) {
        // Always report an async failure at least once, even after a long idle.
        uint64_t retry_after = atomic_load_explicit(&g_muffle.retry_after_ns, memory_order_acquire);
        if (retry_after == UINT64_MAX) {
            atomic_store_explicit(&g_muffle.retry_after_ns, hex_mac_now_ns() + 30ull * NSEC_PER_SEC, memory_order_release);
            return 0u;
        }
        if (hex_mac_now_ns() < retry_after) return 0u;
        uint64_t my_gen = atomic_fetch_add_explicit(&g_muffle.gen, 1u, memory_order_acq_rel) + 1u;
        atomic_store_explicit(&g_muffle.want_active, true, memory_order_release);
        dispatch_async(muffle_queue(), ^{
            @autoreleasepool {
                start_tap_on_queue(my_gen);
            }
        });
        return 1u;
    }
    return 0u;
}

uint64_t hex_mac_muffle_stop(void) {
    uint64_t my_gen = atomic_fetch_add_explicit(&g_muffle.gen, 1u, memory_order_acq_rel) + 1u;
    atomic_store_explicit(&g_muffle.want_active, false, memory_order_release);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.32 * 1e9)), muffle_queue(), ^{
        if (atomic_load_explicit(&g_muffle.gen, memory_order_acquire) != my_gen) return;
        if (atomic_load_explicit(&g_muffle.want_active, memory_order_acquire)) return;
        if (g_muffle.agg_id != kAudioObjectUnknown && g_muffle.io_proc && g_muffle.running) {
            if (AudioDeviceStop(g_muffle.agg_id, g_muffle.io_proc) != noErr) {
                destroy_tap_on_queue();
                return;
            }
            g_muffle.running = false;
        }
        schedule_idle_destroy(my_gen);
    });
    return 1u;
}

uint64_t hex_mac_muffle_teardown(void) {
    atomic_fetch_add_explicit(&g_muffle.gen, 1u, memory_order_acq_rel);
    atomic_store_explicit(&g_muffle.want_active, false, memory_order_release);
    dispatch_async(muffle_queue(), ^{
        @autoreleasepool {
            destroy_tap_on_queue();
        }
    });
    return 1u;
}
