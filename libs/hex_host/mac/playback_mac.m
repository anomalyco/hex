// Thin macOS CoreAudio PCM output player + HAL output volume/mute/running query + media Play/Pause key.
// Zero business logic: cue waveform synthesis, duck/mute/pause policy, and test silence gating live in Blood.
// All AudioUnit open/start/stop calls run off the main thread on a dedicated serial queue so UI/HUD
// rendering and hotkey-to-paste latency are NEVER blocked by CoreAudio HAL device startup.
#import "hex_host.h"
#import "audio_processes.h"
#import <AppKit/AppKit.h>
#import <AudioToolbox/AudioToolbox.h>
#import <CoreAudio/CoreAudio.h>
#import <IOKit/hidsystem/ev_keymap.h>
#import <dispatch/dispatch.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct HexPlayer {
    pthread_mutex_t        render_mu;
    AudioComponentInstance unit;
    float                 *samples;
    uint64_t               n_frames;
    uint64_t               buffer_gen;
    uint32_t               sample_rate;
    bool                   running;
    atomic_uint_fast64_t   cursor;
    atomic_bool            active;
    atomic_uint_fast64_t   play_gen;
    atomic_uint_fast64_t   pending_gen;
} HexPlayer;

static HexPlayer g_player = {
    .render_mu = PTHREAD_MUTEX_INITIALIZER,
    .unit = NULL,
    .samples = NULL,
    .n_frames = 0,
    .sample_rate = 0,
    .running = false,
};

static inline void player_clear_pending(uint64_t my_gen) {
    uint64_t expected = my_gen;
    (void)atomic_compare_exchange_strong_explicit(
        &g_player.pending_gen, &expected, 0u, memory_order_acq_rel, memory_order_acquire);
}

static dispatch_queue_t play_queue(void) {
    static dispatch_queue_t q = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
            DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INTERACTIVE, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.playback", attr);
    });
    return q;
}

static OSStatus on_play_render(
    void *inRefCon,
    AudioUnitRenderActionFlags *ioActionFlags,
    const AudioTimeStamp *inTimeStamp,
    UInt32 inBusNumber,
    UInt32 inNumberFrames,
    AudioBufferList *ioData
) {
    (void)ioActionFlags; (void)inTimeStamp; (void)inBusNumber;
    HexPlayer *p = (HexPlayer *)inRefCon;
    if (!ioData || ioData->mNumberBuffers == 0) return noErr;
    AudioBuffer *buffer = &ioData->mBuffers[0];
    float *out = buffer->mData;
    if (!out) return noErr;
    if (buffer->mNumberChannels != 1 || buffer->mDataByteSize / sizeof(float) < inNumberFrames) {
        memset(out, 0, buffer->mDataByteSize);
        return noErr;
    }

    if (!p || !atomic_load_explicit(&p->active, memory_order_acquire)) {
        memset(out, 0, (size_t)inNumberFrames * sizeof(float));
        return noErr;
    }

    if (pthread_mutex_trylock(&p->render_mu) != 0) {
        memset(out, 0, (size_t)inNumberFrames * sizeof(float));
        return noErr;
    }
    uint64_t pos = atomic_load_explicit(&p->cursor, memory_order_relaxed);
    uint64_t total = p->n_frames;
    if (pos >= total || !p->samples || p->buffer_gen != atomic_load_explicit(&p->play_gen, memory_order_acquire)) {
        memset(out, 0, (size_t)inNumberFrames * sizeof(float));
        atomic_store_explicit(&p->active, false, memory_order_release);
        pthread_mutex_unlock(&p->render_mu);
        return noErr;
    }
    uint64_t rem = total - pos;
    uint64_t copy = inNumberFrames < rem ? (uint64_t)inNumberFrames : rem;
    memcpy(out, p->samples + pos, (size_t)copy * sizeof(float));
    if (copy < inNumberFrames) {
        memset(out + copy, 0, (size_t)(inNumberFrames - copy) * sizeof(float));
    }
    if (copy == rem) atomic_store_explicit(&p->active, false, memory_order_release);
    atomic_store_explicit(&p->cursor, pos + copy, memory_order_release);
    pthread_mutex_unlock(&p->render_mu);
    return noErr;
}

static void player_teardown_on_queue(void) {
    atomic_store_explicit(&g_player.active, false, memory_order_release);
    if (g_player.unit) {
        if (g_player.running) {
            AudioOutputUnitStop(g_player.unit);
            g_player.running = false;
        }
        AudioUnitUninitialize(g_player.unit);
        AudioComponentInstanceDispose(g_player.unit);
        g_player.unit = NULL;
    }
    pthread_mutex_lock(&g_player.render_mu);
    free(g_player.samples);
    g_player.samples = NULL;
    g_player.n_frames = 0;
    pthread_mutex_unlock(&g_player.render_mu);
    g_player.sample_rate = 0;
    atomic_store_explicit(&g_player.cursor, 0, memory_order_release);
}

static bool player_ensure_open_on_queue(uint32_t sr) {
    if (g_player.unit && g_player.sample_rate == sr) return true;
    player_teardown_on_queue();

    AudioComponentDescription desc = {
        .componentType = kAudioUnitType_Output,
        .componentSubType = kAudioUnitSubType_DefaultOutput,
        .componentManufacturer = kAudioUnitManufacturer_Apple,
        .componentFlags = 0,
        .componentFlagsMask = 0,
    };
    AudioComponent comp = AudioComponentFindNext(NULL, &desc);
    if (!comp) return false;
    AudioComponentInstance unit = NULL;
    if (AudioComponentInstanceNew(comp, &unit) != noErr || !unit) return false;

    AudioStreamBasicDescription asbd = {0};
    asbd.mSampleRate = (Float64)sr;
    asbd.mFormatID = kAudioFormatLinearPCM;
    asbd.mFormatFlags = kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked;
    asbd.mBytesPerPacket = sizeof(float);
    asbd.mFramesPerPacket = 1;
    asbd.mBytesPerFrame = sizeof(float);
    asbd.mChannelsPerFrame = 1;
    asbd.mBitsPerChannel = 32;

    if (AudioUnitSetProperty(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Input, 0, &asbd, sizeof(asbd)) != noErr) {
        AudioComponentInstanceDispose(unit);
        return false;
    }
    AURenderCallbackStruct cb = { .inputProc = on_play_render, .inputProcRefCon = &g_player };
    if (AudioUnitSetProperty(unit, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, 0, &cb, sizeof(cb)) != noErr) {
        AudioComponentInstanceDispose(unit);
        return false;
    }
    if (AudioUnitInitialize(unit) != noErr) {
        AudioComponentInstanceDispose(unit);
        return false;
    }
    g_player.unit = unit;
    g_player.sample_rate = sr;
    g_player.running = false;
    return true;
}

static void schedule_player_idle(uint64_t gen, int64_t delay_ns, uint64_t last_cursor, unsigned stalls) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delay_ns), play_queue(), ^{
        if (atomic_load_explicit(&g_player.play_gen, memory_order_acquire) != gen || !g_player.running) return;
        // On a delayed route, the estimated duration can expire before the last render.
        if (atomic_load_explicit(&g_player.active, memory_order_acquire)) {
            uint64_t cursor = atomic_load_explicit(&g_player.cursor, memory_order_acquire);
            unsigned missed = cursor == last_cursor ? stalls + 1 : 0;
            if (missed < 2) {
                schedule_player_idle(gen, 4 * NSEC_PER_SEC, cursor, missed);
                return;
            }
        }
        player_teardown_on_queue();
    });
}

uint64_t hex_mac_play_pcm_f32(const float *pcm, uint64_t n_frames, uint64_t sample_rate) {
    if (!pcm || n_frames == 0 || sample_rate < 8000u || sample_rate > 192000u) return 0;
    if (n_frames > 16u * 1024u * 1024u) return 0;
    dispatch_queue_t q = play_queue();

    float *buf = (float *)malloc((size_t)n_frames * sizeof(float));
    if (!buf) return 0;
    memcpy(buf, pcm, (size_t)n_frames * sizeof(float));
    uint64_t my_gen = atomic_fetch_add_explicit(&g_player.play_gen, 1u, memory_order_acq_rel) + 1u;
    atomic_store_explicit(&g_player.pending_gen, my_gen, memory_order_release);
    uint32_t sr = (uint32_t)sample_rate;

    // Never block the main UI thread on CoreAudio HAL open/start!
    dispatch_async(q, ^{
        if (atomic_load_explicit(&g_player.play_gen, memory_order_acquire) != my_gen) {
            player_clear_pending(my_gen);
            free(buf);
            return;
        }
        if (!player_ensure_open_on_queue(sr)) {
            player_clear_pending(my_gen);
            free(buf);
            return;
        }
        // Opening a device can outlive the request. Don't resurrect a stopped/replaced cue.
        if (atomic_load_explicit(&g_player.play_gen, memory_order_acquire) != my_gen) {
            player_clear_pending(my_gen);
            free(buf);
            return;
        }
        pthread_mutex_lock(&g_player.render_mu);
        if (atomic_load_explicit(&g_player.play_gen, memory_order_acquire) != my_gen) {
            pthread_mutex_unlock(&g_player.render_mu);
            player_clear_pending(my_gen);
            free(buf);
            return;
        }
        float *previous = g_player.samples;
        g_player.samples = buf;
        g_player.buffer_gen = my_gen;
        g_player.n_frames = n_frames;
        atomic_store_explicit(&g_player.cursor, 0, memory_order_release);
        atomic_store_explicit(&g_player.active, true, memory_order_release);
        pthread_mutex_unlock(&g_player.render_mu);
        free(previous);

        if (!g_player.running) {
            if (AudioOutputUnitStart(g_player.unit) == noErr) {
                g_player.running = true;
            } else {
                player_teardown_on_queue();
                player_clear_pending(my_gen);
                return;
            }
        }
        player_clear_pending(my_gen);

        // Keep AUHAL warm for 4s after playback finishes so Start->Stop->Done cues fire instantaneously,
        // then stop cleanly off-thread when idle so CoreAudio releases the output device.
        double dur_s = (double)n_frames / (double)sr;
        int64_t idle_delay_ns = (int64_t)((dur_s + 4.0) * 1e9);
        schedule_player_idle(my_gen, idle_delay_ns, 0, 0);
    });
    return 1;
}

uint64_t hex_mac_play_stop(void) {
    dispatch_queue_t q = play_queue();
    uint64_t gen = atomic_fetch_add_explicit(&g_player.play_gen, 1u, memory_order_acq_rel) + 1u;
    atomic_store_explicit(&g_player.active, false, memory_order_release);
    atomic_store_explicit(&g_player.pending_gen, 0u, memory_order_release);
    dispatch_async(q, ^{
        if (atomic_load_explicit(&g_player.play_gen, memory_order_acquire) == gen) player_teardown_on_queue();
    });
    return 1;
}

uint64_t hex_mac_play_is_active(void) {
    if (atomic_load_explicit(&g_player.pending_gen, memory_order_acquire) != 0u) return 1u;
    return atomic_load_explicit(&g_player.active, memory_order_acquire) ? 1u : 0u;
}

uint64_t hex_mac_play_cursor_frames(void) {
    return atomic_load_explicit(&g_player.cursor, memory_order_acquire);
}
// ---- CoreAudio HAL default-output volume, mute, active playback & media key ----

static AudioDeviceID default_output_device(void) {
    AudioDeviceID dev = kAudioObjectUnknown;
    UInt32 sz = sizeof(dev);
    AudioObjectPropertyAddress addr = {
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &addr, 0, NULL, &sz, &dev) != noErr) {
        return kAudioObjectUnknown;
    }
    return dev;
}

float hex_mac_output_get_volume(void) {
    AudioDeviceID dev = default_output_device();
    if (dev == kAudioObjectUnknown) return -1.0f;
    AudioObjectPropertyAddress addr = {
        kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
        kAudioDevicePropertyScopeOutput,
        kAudioObjectPropertyElementMain,
    };
    if (!AudioObjectHasProperty(dev, &addr)) return -1.0f;
    Float32 vol = -1.0f;
    UInt32 sz = sizeof(vol);
    if (AudioObjectGetPropertyData(dev, &addr, 0, NULL, &sz, &vol) != noErr) return -1.0f;
    return (float)vol;
}

static atomic_uint_fast64_t g_vol_ramp_gen = 0;

static dispatch_queue_t vol_ramp_queue(void) {
    static dispatch_queue_t q = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(
            DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INTERACTIVE, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.vol-ramp", attr);
    });
    return q;
}

static uint64_t write_output_volume_raw(float scalar) {
    AudioDeviceID dev = default_output_device();
    if (dev == kAudioObjectUnknown) return 0;
    if (scalar < 0.0f) scalar = 0.0f;
    if (scalar > 1.0f) scalar = 1.0f;
    AudioObjectPropertyAddress addr = {
        kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
        kAudioDevicePropertyScopeOutput,
        kAudioObjectPropertyElementMain,
    };
    Boolean settable = false;
    if (!AudioObjectHasProperty(dev, &addr)) return 0;
    if (AudioObjectIsPropertySettable(dev, &addr, &settable) != noErr || !settable) return 0;
    Float32 vol = (Float32)scalar;
    return AudioObjectSetPropertyData(dev, &addr, 0, NULL, sizeof(vol), &vol) == noErr ? 1u : 0u;
}

// All volume writes execute strictly on the serial vol_ramp_queue; vol_ramp_queue
// only issues CoreAudio HAL property writes and never dispatches back to callers.
static uint64_t write_output_volume_gen(float scalar, uint64_t my_gen) {
    __block uint64_t ok = 0u;
    dispatch_sync(vol_ramp_queue(), ^{
        if (atomic_load_explicit(&g_vol_ramp_gen, memory_order_acquire) == my_gen) {
            ok = write_output_volume_raw(scalar);
        }
    });
    return ok;
}

uint64_t hex_mac_output_set_volume(float scalar) {
    uint64_t my_gen = atomic_fetch_add_explicit(&g_vol_ramp_gen, 1u, memory_order_acq_rel) + 1u;
    return write_output_volume_gen(scalar, my_gen);
}

static void run_vol_ramp_step(uint64_t gen, float start_v, float end_v, uint32_t step, uint32_t total_steps, uint64_t step_ns) {
    if (atomic_load_explicit(&g_vol_ramp_gen, memory_order_acquire) != gen) return;
    float t = total_steps > 0 ? ((float)step / (float)total_steps) : 1.0f;
    if (t > 1.0f) t = 1.0f;
    float e = t * t * (3.0f - 2.0f * t);
    float v = start_v + (end_v - start_v) * e;
    if (atomic_load_explicit(&g_vol_ramp_gen, memory_order_acquire) != gen) return;
    (void)write_output_volume_raw(v);
    if (step < total_steps && atomic_load_explicit(&g_vol_ramp_gen, memory_order_acquire) == gen) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)step_ns), vol_ramp_queue(), ^{
            run_vol_ramp_step(gen, start_v, end_v, step + 1u, total_steps, step_ns);
        });
    }
}

uint64_t hex_mac_output_ramp_volume(float target, uint64_t duration_ms) {
    if (target < 0.0f) target = 0.0f;
    if (target > 1.0f) target = 1.0f;
    uint64_t my_gen = atomic_fetch_add_explicit(&g_vol_ramp_gen, 1u, memory_order_acq_rel) + 1u;
    float start_v = hex_mac_output_get_volume();
    if (start_v < 0.0f) return 0;
    if (duration_ms < 20u || fabsf(target - start_v) < 0.008f) {
        return write_output_volume_gen(target, my_gen);
    }
    uint32_t steps = (uint32_t)(duration_ms / 12u);
    if (steps < 4u) steps = 4u;
    if (steps > 24u) steps = 24u;
    uint64_t step_ns = (duration_ms * 1000000uLL) / (uint64_t)steps;
    dispatch_async(vol_ramp_queue(), ^{
        run_vol_ramp_step(my_gen, start_v, target, 1u, steps, step_ns);
    });
    return 1u;
}

int64_t hex_mac_output_get_muted(void) {
    AudioDeviceID dev = default_output_device();
    if (dev == kAudioObjectUnknown) return -1;
    const AudioObjectPropertyElement elems[2] = { kAudioObjectPropertyElementMain, 1u };
    for (int i = 0; i < 2; i++) {
        AudioObjectPropertyAddress addr = {
            kAudioDevicePropertyMute,
            kAudioDevicePropertyScopeOutput,
            elems[i],
        };
        if (!AudioObjectHasProperty(dev, &addr)) continue;
        UInt32 muted = 0;
        UInt32 sz = sizeof(muted);
        if (AudioObjectGetPropertyData(dev, &addr, 0, NULL, &sz, &muted) == noErr) {
            return muted ? 1 : 0;
        }
    }
    return -1;
}

uint64_t hex_mac_output_set_muted(uint64_t muted) {
    AudioDeviceID dev = default_output_device();
    if (dev == kAudioObjectUnknown) return 0;
    UInt32 val = muted ? 1u : 0u;
    AudioObjectPropertyAddress main_addr = {
        kAudioDevicePropertyMute,
        kAudioDevicePropertyScopeOutput,
        kAudioObjectPropertyElementMain,
    };
    Boolean settable = false;
    if (AudioObjectHasProperty(dev, &main_addr) &&
        AudioObjectIsPropertySettable(dev, &main_addr, &settable) == noErr && settable) {
        if (AudioObjectSetPropertyData(dev, &main_addr, 0, NULL, sizeof(val), &val) == noErr) return 1u;
    }
    // Fallback for stereo/USB/Studio Display outputs exposing per-channel mute on channels 1 & 2.
    uint64_t any = 0;
    for (AudioObjectPropertyElement ch = 1u; ch <= 2u; ch++) {
        AudioObjectPropertyAddress ch_addr = {
            kAudioDevicePropertyMute,
            kAudioDevicePropertyScopeOutput,
            ch,
        };
        Boolean ch_set = false;
        if (AudioObjectHasProperty(dev, &ch_addr) &&
            AudioObjectIsPropertySettable(dev, &ch_addr, &ch_set) == noErr && ch_set) {
            if (AudioObjectSetPropertyData(dev, &ch_addr, 0, NULL, sizeof(val), &val) == noErr) any = 1u;
        }
    }
    return any;
}

uint64_t hex_mac_output_is_running_somewhere(void) {
    if (@available(macOS 14.2, *)) {
        @autoreleasepool {
            size_t count;
            AudioObjectID *objects = hex_copy_process_list(&count);
            const AudioObjectPropertyAddress addr = {
                kAudioProcessPropertyIsRunningOutput, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain,
            };
            bool playing = false;
            for (size_t i = 0; i < count; ++i) {
                UInt32 running = 0, bytes = sizeof(running);
                if (AudioObjectGetPropertyData(objects[i], &addr, 0, NULL, &bytes, &running) == noErr &&
                    running && !hex_exclude_audio_process(objects[i])) {
                    playing = true;
                    break;
                }
            }
            free(objects);
            return playing;
        }
    }
    AudioDeviceID dev = default_output_device();
    if (dev == kAudioObjectUnknown) return 0;
    AudioObjectPropertyAddress addr = {
        kAudioDevicePropertyDeviceIsRunningSomewhere,
        kAudioDevicePropertyScopeOutput,
        kAudioObjectPropertyElementMain,
    };
    UInt32 running = 0;
    UInt32 sz = sizeof(running);
    if (AudioObjectGetPropertyData(dev, &addr, 0, NULL, &sz, &running) != noErr) return 0;
    return running ? 1u : 0u;
}

uint64_t hex_mac_media_send_play_pause(void) {
    @autoreleasepool {
        for (int pass = 0; pass < 2; pass++) {
            NSInteger flags = (pass == 0) ? 0x0A00 : 0x0B00;
            NSInteger data1 = ((NSInteger)NX_KEYTYPE_PLAY << 16) | flags;
            NSEvent *ev = [NSEvent otherEventWithType:NSEventTypeSystemDefined
                                             location:NSZeroPoint
                                        modifierFlags:(NSEventModifierFlags)flags
                                            timestamp:0
                                         windowNumber:0
                                              context:nil
                                              subtype:8
                                                data1:data1
                                                data2:-1];
            if (!ev) return 0;
            CGEventRef cg = ev.CGEvent;
            if (!cg) return 0;
            CGEventSetIntegerValueField(cg, kCGEventSourceUserData, HEX_SYNTHETIC_EVENT_TAG);
            CGEventPost(kCGHIDEventTap, cg);
        }
        return 1;
    }
}