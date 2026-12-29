// Audio peak-level metering and track-name metadata helpers for screen_rec_mac.m.
#ifndef HEX_SCREEN_REC_AUDIO_LEVEL_H
#define HEX_SCREEN_REC_AUDIO_LEVEL_H

#import <AVFoundation/AVFoundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreMedia/CoreMedia.h>
#include <math.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static inline void hex_set_track_name(AVAssetWriterInput *input, NSString *name) {
    AVMutableMetadataItem *item = [AVMutableMetadataItem metadataItem];
    item.keySpace = AVMetadataKeySpaceQuickTimeUserData;
    item.key = AVMetadataQuickTimeUserDataKeyTrackName;
    item.value = name;
    input.metadata = @[item];
}

static inline void hex_rec_update_audio_level(CMSampleBufferRef sbuf, _Atomic uint32_t *slot) {
    CMAudioFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(sbuf);
    const AudioStreamBasicDescription *asbd = fmt ? CMAudioFormatDescriptionGetStreamBasicDescription(fmt) : NULL;
    if (!asbd || asbd->mFormatID != kAudioFormatLinearPCM || asbd->mChannelsPerFrame == 0u) return;
    if ((asbd->mFormatFlags & kAudioFormatFlagIsBigEndian) != 0u) return;
    BOOL isFloat32 = ((asbd->mFormatFlags & kAudioFormatFlagIsFloat) != 0u && asbd->mBitsPerChannel == 32u);
    BOOL isInt16 = ((asbd->mFormatFlags & kAudioFormatFlagIsSignedInteger) != 0u && asbd->mBitsPerChannel == 16u);
    if (!isFloat32 && !isInt16) return;

    size_t needed = 0;
    OSStatus st = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sbuf, &needed, NULL, 0, NULL, NULL, 0, NULL);
    if (st != noErr || needed == 0 || needed > 65536u) return;

    uint8_t stackBuf[512] __attribute__((aligned(16)));
    AudioBufferList *heapAbl = NULL;
    AudioBufferList *abl = NULL;
    if (needed <= sizeof(stackBuf)) {
        abl = (AudioBufferList *)stackBuf;
    } else {
        heapAbl = (AudioBufferList *)malloc(needed);
        if (!heapAbl) return;
        abl = heapAbl;
    }
    CMBlockBufferRef blockBuf = NULL;
    st = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sbuf, NULL, abl, needed, kCFAllocatorDefault, kCFAllocatorDefault, 0, &blockBuf);
    if (st == noErr) {
        float peak = 0.0f;
        for (UInt32 bi = 0; bi < abl->mNumberBuffers; bi++) {
            const uint8_t *data = (const uint8_t *)abl->mBuffers[bi].mData;
            UInt32 bytes = abl->mBuffers[bi].mDataByteSize;
            if (!data || bytes == 0u) continue;
            if (isFloat32) {
                UInt32 count = bytes / (UInt32)sizeof(float);
                for (UInt32 i = 0; i < count; i++) {
                    float v = 0.0f;
                    memcpy(&v, data + (size_t)i * sizeof(float), sizeof(v));
                    if (isfinite(v)) {
                        float a = fabsf(v);
                        if (a > peak) peak = a;
                    }
                }
            } else {
                UInt32 count = bytes / (UInt32)sizeof(int16_t);
                for (UInt32 i = 0; i < count; i++) {
                    int16_t v = 0;
                    memcpy(&v, data + (size_t)i * sizeof(int16_t), sizeof(v));
                    float a = fabsf((float)v / 32768.0f);
                    if (a > peak) peak = a;
                }
            }
        }
        float boosted = fminf(1.0f, fmaxf(0.0f, peak * 2.5f));
        uint32_t prevBits = atomic_load_explicit(slot, memory_order_relaxed);
        float prev = 0.0f;
        memcpy(&prev, &prevBits, sizeof(prev));
        if (!isfinite(prev) || prev < 0.0f || prev > 1.0f) prev = 0.0f;
        float smoothed = fminf(1.0f, fmaxf(0.0f, prev * 0.55f + boosted * 0.45f));
        uint32_t nextBits = 0u;
        memcpy(&nextBits, &smoothed, sizeof(nextBits));
        atomic_store_explicit(slot, nextBits, memory_order_relaxed);
    }
    if (blockBuf) CFRelease(blockBuf);
    free(heapAbl);
}

#endif // HEX_SCREEN_REC_AUDIO_LEVEL_H
