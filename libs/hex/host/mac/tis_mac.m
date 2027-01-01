#import "tis_mac.h"

HexTisLayout hex_tis_copy_layout(bool ascii_capable) {
    TISInputSourceRef src = ascii_capable
        ? TISCopyCurrentASCIICapableKeyboardLayoutInputSource()
        : TISCopyCurrentKeyboardLayoutInputSource();
    CFDataRef data = src ? (CFDataRef)TISGetInputSourceProperty(src, kTISPropertyUnicodeKeyLayoutData) : NULL;
    const UCKeyboardLayout *layout = data ? (const UCKeyboardLayout *)CFDataGetBytePtr(data) : NULL;
    return (HexTisLayout){ .source = src, .layout = layout };
}

HexTisLayout hex_tis_copy_layout_with_ascii_fallback(void) {
    HexTisLayout cur = hex_tis_copy_layout(false);
    if (!cur.layout) {
        hex_tis_layout_release(&cur);
        cur = hex_tis_copy_layout(true);
    }
    return cur;
}

void hex_tis_layout_release(HexTisLayout *lay) {
    if (!lay) return;
    if (lay->source) CFRelease(lay->source);
    lay->source = NULL;
    lay->layout = NULL;
}

bool hex_tis_translate_char(const UCKeyboardLayout *layout, uint16_t kc,
                            UInt32 mods, UInt32 kb_type, bool fallback_key_down,
                            UniChar *out_ch) {
    if (!layout || !out_ch) return false;
    UInt32 dead = 0;
    UniChar chars[4] = {0};
    UniCharCount len = 0;
    OSStatus st = UCKeyTranslate(layout, kc, kUCKeyActionDisplay, mods, kb_type,
                                 kUCKeyTranslateNoDeadKeysMask, &dead, 4, &len, chars);
    if (fallback_key_down && (st != noErr || len != 1)) {
        dead = 0;
        len = 0;
        st = UCKeyTranslate(layout, kc, kUCKeyActionDown, mods, kb_type,
                            kUCKeyTranslateNoDeadKeysMask, &dead, 4, &len, chars);
    }
    if (st != noErr || len != 1) return false;
    *out_ch = chars[0];
    return true;
}

CGKeyCode hex_tis_resolve_keycode_in_layout(const UCKeyboardLayout *layout,
                                            UInt32 kb_type, UniChar ch,
                                            bool command, CGKeyCode fallback) {
    if (!layout) return fallback;
    UInt32 mods = command ? ((cmdKey >> 8) & 0xFFu) : 0u;
    for (UInt16 kc = 0; kc < 128u; kc++) {
        UniChar got = 0;
        if (!hex_tis_translate_char(layout, kc, mods, kb_type, false, &got)) continue;
        UniChar lower = (got >= 'A' && got <= 'Z') ? (UniChar)(got + 32) : got;
        if (lower == ch) return (CGKeyCode)kc;
    }
    return fallback;
}

CGKeyCode hex_tis_resolve_keycode(UniChar ch, bool command, CGKeyCode fallback) {
    HexTisLayout lay = hex_tis_copy_layout_with_ascii_fallback();
    CGKeyCode found = hex_tis_resolve_keycode_in_layout(lay.layout, LMGetKbdType(), ch, command, fallback);
    hex_tis_layout_release(&lay);
    return found;
}

void hex_tis_observe_input_source_changes(CFNotificationCallback callback) {
    if (!callback) return;
    CFNotificationCenterRef dist = CFNotificationCenterGetDistributedCenter();
    if (dist) {
        CFNotificationCenterAddObserver(
            dist, NULL, callback,
            kTISNotifySelectedKeyboardInputSourceChanged, NULL,
            CFNotificationSuspensionBehaviorDeliverImmediately
        );
    }
}
