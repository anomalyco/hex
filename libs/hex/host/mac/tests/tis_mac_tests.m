// ASan+UBSan unit tests for shared TIS keyboard-layout translation helpers
// and shared CoreAudio aggregate-device UID prefixes.
#import <Carbon/Carbon.h>
#import <Foundation/Foundation.h>
#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static uint32_t g_uc_calls = 0;
static OptionBits g_uc_last_opts = 0;
static bool g_uc_all_had_no_dead_mask = true;
static UInt16 g_uc_last_action = 0;
static UInt32 g_uc_last_mods = 0;
static bool g_uc_fail_display_for_kc10 = false;
static bool g_uc_use_fake = true;

static OSStatus test_uc_key_translate(
    const UCKeyboardLayout *keyLayoutPtr,
    UInt16 virtualKeyCode,
    UInt16 keyAction,
    UInt32 modifierKeyState,
    UInt32 keyboardType,
    OptionBits keyTranslateOptions,
    UInt32 *deadKeyState,
    UniCharCount maxStringLength,
    UniCharCount *actualStringLength,
    UniChar unicodeString[]
) {
    g_uc_calls++;
    g_uc_last_opts = keyTranslateOptions;
    g_uc_last_action = keyAction;
    g_uc_last_mods = modifierKeyState;
    if ((keyTranslateOptions & kUCKeyTranslateNoDeadKeysMask) == 0u) {
        g_uc_all_had_no_dead_mask = false;
    }
    if (!g_uc_use_fake) {
        return UCKeyTranslate(keyLayoutPtr, virtualKeyCode, keyAction, modifierKeyState,
                              keyboardType, keyTranslateOptions, deadKeyState,
                              maxStringLength, actualStringLength, unicodeString);
    }
    (void)keyLayoutPtr;
    (void)keyboardType;
    (void)deadKeyState;
    (void)maxStringLength;
    *actualStringLength = 0;
    // Simulate a Dvorak-like 'V' on keycode 47 (uppercase) and Cmd-layer 'z' on keycode 6
    // (while plain layer puts 'z' on keycode 44).
    const UInt32 cmd_layer = (cmdKey >> 8) & 0xFFu;
    if (virtualKeyCode == 10u) {
        if (keyAction == kUCKeyActionDisplay && g_uc_fail_display_for_kc10) {
            return noErr; // len == 0 triggers optional kUCKeyActionDown fallback
        }
        unicodeString[0] = 'x';
        *actualStringLength = 1;
        return noErr;
    }
    if (virtualKeyCode == 47u && modifierKeyState == 0u) {
        // Only emit 'V' when dead keys are actually suppressed with the mask (not bit 0 == 0).
        if ((keyTranslateOptions & kUCKeyTranslateNoDeadKeysMask) != 0u) {
            unicodeString[0] = 'V';
            *actualStringLength = 1;
        }
        return noErr;
    }
    if (virtualKeyCode == 44u && modifierKeyState == 0u) {
        unicodeString[0] = 'z';
        *actualStringLength = 1;
        return noErr;
    }
    if (virtualKeyCode == 6u && modifierKeyState == cmd_layer) {
        unicodeString[0] = 'z';
        *actualStringLength = 1;
        return noErr;
    }
    if (virtualKeyCode == 20u) {
        // Multi-code-unit output must be rejected.
        unicodeString[0] = 'a';
        unicodeString[1] = 'b';
        *actualStringLength = 2;
        return noErr;
    }
    return noErr;
}

#define UCKeyTranslate test_uc_key_translate
#import "../tis_mac.m"
#undef UCKeyTranslate

#import "../audio_processes.h"

static void reset_spy(void) {
    g_uc_calls = 0;
    g_uc_last_opts = 0;
    g_uc_all_had_no_dead_mask = true;
    g_uc_last_action = 0;
    g_uc_last_mods = 0;
    g_uc_fail_display_for_kc10 = false;
}

int main(void) {
    @autoreleasepool {
        // Sanity: Carbon's bit index is 0 while the option mask is non-zero (1 << 0).
        assert(kUCKeyTranslateNoDeadKeysBit == 0u);
        assert(kUCKeyTranslateNoDeadKeysMask == (1u << kUCKeyTranslateNoDeadKeysBit));

        UCKeyboardLayout dummy;
        memset(&dummy, 0, sizeof(dummy));

        // 1. NULL guards and release idempotence.
        UniChar ch = 0;
        assert(!hex_tis_translate_char(NULL, 0, 0, 0, true, &ch));
        assert(!hex_tis_translate_char(&dummy, 0, 0, 0, true, NULL));
        assert(hex_tis_resolve_keycode_in_layout(NULL, 0, 'v', false, 9) == 9);
        HexTisLayout empty = { NULL, NULL };
        hex_tis_layout_release(&empty);
        hex_tis_layout_release(NULL);

        // 2. resolve_keycode passes kUCKeyTranslateNoDeadKeysMask and ASCII-lowercases matches.
        reset_spy();
        assert(hex_tis_resolve_keycode_in_layout(&dummy, 0, 'v', false, 9) == 47);
        assert(g_uc_calls > 0 && g_uc_all_had_no_dead_mask);
        assert(g_uc_last_opts == kUCKeyTranslateNoDeadKeysMask);
        assert(g_uc_last_action == kUCKeyActionDisplay);
        assert(g_uc_last_mods == 0u);

        // 3. Command modifier layer vs plain layer (e.g. Dvorak - QWERTY Cmd).
        reset_spy();
        assert(hex_tis_resolve_keycode_in_layout(&dummy, 0, 'z', false, 99) == 44);
        assert(g_uc_all_had_no_dead_mask);
        reset_spy();
        assert(hex_tis_resolve_keycode_in_layout(&dummy, 0, 'z', true, 99) == 6);
        assert(g_uc_all_had_no_dead_mask);
        assert(g_uc_last_mods == ((cmdKey >> 8) & 0xFFu));

        // 4. Unmatched key returns fallback; multi-UniChar sequences are rejected.
        reset_spy();
        assert(hex_tis_resolve_keycode_in_layout(&dummy, 0, 'q', false, 12) == 12);
        assert(g_uc_all_had_no_dead_mask);
        assert(!hex_tis_translate_char(&dummy, 20, 0, 0, true, &ch));

        // 5. Optional kUCKeyActionDown fallback also passes kUCKeyTranslateNoDeadKeysMask.
        reset_spy();
        g_uc_fail_display_for_kc10 = true;
        assert(!hex_tis_translate_char(&dummy, 10, 0, 0, false, &ch));
        assert(g_uc_calls == 1 && g_uc_last_action == kUCKeyActionDisplay && g_uc_all_had_no_dead_mask);
        reset_spy();
        g_uc_fail_display_for_kc10 = true;
        assert(hex_tis_translate_char(&dummy, 10, 0, 0, true, &ch) && ch == 'x');
        assert(g_uc_calls == 2 && g_uc_last_action == kUCKeyActionDown && g_uc_all_had_no_dead_mask);

        // 6. Live TIS lookup smoke test on main thread (safe when headless too).
        reset_spy();
        g_uc_use_fake = false;
        CGKeyCode v = hex_tis_resolve_keycode('v', false, 9);
        assert(v < 128);
        assert(g_uc_all_had_no_dead_mask);
        HexTisLayout live = hex_tis_copy_layout_with_ascii_fallback();
        hex_tis_layout_release(&live);
        assert(live.source == NULL && live.layout == NULL);

        // 7. Shared aggregate audio UID prefix constants match hex_audio_uid_is_own_aggregate.
        NSString *muffle = [NSString stringWithFormat:@"%s%@", HEX_AUDIO_AGG_UID_MUFFLE_PREFIX, @"0000-1111"];
        NSString *meeting = [NSString stringWithFormat:@"%s%@", HEX_AUDIO_AGG_UID_MEETING_PREFIX, @"2222-3333"];
        assert(hex_audio_uid_is_own_aggregate(muffle.UTF8String));
        assert(hex_audio_uid_is_own_aggregate(meeting.UTF8String));
        assert(!hex_audio_uid_is_own_aggregate("com.kitlangton.blood-hex.other.0000"));
        assert(!hex_audio_uid_is_own_aggregate(NULL));

        printf("tis_mac_tests: ok\n");
    }
    return 0;
}
