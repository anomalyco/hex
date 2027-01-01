#pragma once
#import <CoreAudio/AudioHardware.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

// Single source of truth for Blood Hex's own private CoreAudio aggregate device UID prefixes
// (shared by audio_mac.m, tap_mac.m, and meeting_mac.m).
#define HEX_AUDIO_AGG_UID_MUFFLE_PREFIX  "com.kitlangton.blood-hex.muffle."
#define HEX_AUDIO_AGG_UID_MEETING_PREFIX "com.kitlangton.blood-hex.meeting-tap."

static inline bool hex_audio_uid_is_own_aggregate(const char *uid) {
    if (!uid || uid[0] == '\0') return false;
    return strncmp(uid, HEX_AUDIO_AGG_UID_MUFFLE_PREFIX, sizeof(HEX_AUDIO_AGG_UID_MUFFLE_PREFIX) - 1u) == 0 ||
           strncmp(uid, HEX_AUDIO_AGG_UID_MEETING_PREFIX, sizeof(HEX_AUDIO_AGG_UID_MEETING_PREFIX) - 1u) == 0;
}

// Single source of truth for Blood Hex's own bundle identifiers (desktop, Live, dev).
static inline NSArray<NSString *> *hex_own_bundle_ids(void) {
    return @[
        @"anomaly.hex",
        @"anomaly.blood-hex",
        @"anomaly.blood-hex.live",
        @"com.kitlangton.blood-hex",
        @"com.kitlangton.blood-hex.dev",
    ];
}

// VoiceProcessingIO can expose a quiet microphone monitor as running *output*.
// Never count it as media or route it through the global tap, even with other media playing.
static inline bool hex_recorder_bundle(NSString *bundle) {
    if (!bundle) return false;
    for (NSString *identifier in hex_own_bundle_ids()) {
        if ([bundle isEqualToString:identifier]) return true;
    }
    return [bundle hasPrefix:@"com.kitlangton.blood-hex"] || [bundle hasPrefix:@"anomaly.blood-hex."];
}

static inline AudioObjectID hex_self_audio_process_object(void) {
    pid_t pid = getpid();
    AudioObjectID proc_obj = kAudioObjectUnknown;
    UInt32 sz = sizeof(proc_obj);
    AudioObjectPropertyAddress addr = {
        kAudioHardwarePropertyTranslatePIDToProcessObject,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &addr, sizeof(pid), &pid, &sz, &proc_obj) != noErr) {
        return kAudioObjectUnknown;
    }
    return proc_obj;
}

static const AudioObjectPropertyAddress kHexProcessList = {
    kAudioHardwarePropertyProcessObjectList, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain,
};

static inline AudioObjectID *hex_copy_process_list(size_t *count) {
    *count = 0;
    // A process may start or exit between the two HAL calls. Re-size on growth;
    // on shrink use only the IDs actually returned.
    for (unsigned attempt = 0; attempt < 3; ++attempt) {
        UInt32 capacity = 0;
        if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &kHexProcessList, 0, NULL, &capacity) != noErr ||
            capacity < sizeof(AudioObjectID)) return NULL;
        AudioObjectID *objects = malloc(capacity);
        if (!objects) return NULL;
        UInt32 bytes = capacity;
        OSStatus status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &kHexProcessList, 0, NULL, &bytes, objects);
        if (status == noErr && bytes && bytes <= capacity && bytes % sizeof(*objects) == 0) {
            *count = bytes / sizeof(*objects);
            return objects;
        }
        free(objects);
        if (bytes <= capacity && status != kAudioHardwareBadPropertySizeError) break;
    }
    return NULL;
}

static inline bool hex_exclude_audio_process(AudioObjectID object) {
    AudioObjectPropertyAddress addr = {
        kAudioProcessPropertyPID, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain,
    };
    pid_t pid = 0;
    UInt32 bytes = sizeof(pid);
    if (AudioObjectGetPropertyData(object, &addr, 0, NULL, &bytes, &pid) != noErr || bytes != sizeof(pid) || pid == getpid()) return true;
    addr.mSelector = kAudioProcessPropertyBundleID;
    CFStringRef bundle = NULL;
    bytes = sizeof(bundle);
    if (AudioObjectGetPropertyData(object, &addr, 0, NULL, &bytes, &bundle) != noErr) return true;
    NSString *identifier = CFBridgingRelease(bundle);
    return !identifier || hex_recorder_bundle(identifier);
}

static inline bool hex_audio_proc_running(AudioObjectID obj, AudioObjectPropertySelector sel) {
    const AudioObjectPropertyAddress addr = { sel, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    UInt32 running = 0, bytes = sizeof(running);
    return AudioObjectGetPropertyData(obj, &addr, 0, NULL, &bytes, &running) == noErr && running != 0;
}

// True when the GUI session is locked or off-console (browsers can keep output open past a call while locked).
static inline bool hex_audio_session_is_locked(void) {
    CFDictionaryRef dict = CGSessionCopyCurrentDictionary();
    if (!dict) return false;
    CFTypeRef locked = CFDictionaryGetValue(dict, CFSTR("CGSSessionScreenIsLocked"));
    CFTypeRef on_console = CFDictionaryGetValue(dict, kCGSessionOnConsoleKey);
    bool is_locked = (locked && CFGetTypeID(locked) == CFBooleanGetTypeID() && CFBooleanGetValue((CFBooleanRef)locked))
        || (on_console && CFGetTypeID(on_console) == CFBooleanGetTypeID() && !CFBooleanGetValue((CFBooleanRef)on_console));
    CFRelease(dict);
    return is_locked;
}
