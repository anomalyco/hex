#import "hex_host.h"
#import <Carbon/Carbon.h>
#import <ApplicationServices/ApplicationServices.h>
#import <CoreFoundation/CoreFoundation.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#include <IOKit/IOKitLib.h>
#include <IOKit/hidsystem/IOHIDLib.h>
#include <IOKit/hidsystem/IOHIDParameter.h>
#include <mach/mach_init.h>
#import <pthread.h>
#import <stdatomic.h>
#import <stdbool.h>
#import <stdio.h>
#import <stdlib.h>
#import <string.h>

#define HK_RING_CAP  256u
#define HK_RING_MASK (HK_RING_CAP - 1u)
#define HK_KEY_SPACE 49
#define HK_KEY_ESCAPE 53
#define HK_KEY_CHORD_BREAKER 0x44
#define HK_KEY_CAPS_LOCK 57
#define HK_KEY_MIC 176u
#define HK_MOUSE_MIDDLE 2
#define HK_CAPS_SUPPRESS_NS 250000000uLL
#define HK_SWALLOW_MAX 15u

typedef struct {
    uint64_t kind;
    uint64_t key_code;
    uint64_t mods;
    uint64_t t_ns;
} HkEvent;

typedef struct {
    CGPoint origin;
    bool down;
    bool dragged;
    bool is_aux;
} MousePress;

typedef struct HexHotkey {
    pthread_mutex_t      mu;
    pthread_cond_t       cv;
    CFMachPortRef        tap;
    CFRunLoopSourceRef   src;
    CFRunLoopRef         rl;
    pthread_t            thread;
    bool                 started;
    bool                 ready;
    bool                 ok;
    bool                 stopping;
    bool                 active_tap;
    MousePress           buttons[32];
    uint8_t              pressed_map[128];
    uint64_t             picker_swallowed;
    uint64_t             chord_swallowed[4];
    atomic_uint_fast64_t swallow_chords[HK_SWALLOW_MAX];
    atomic_bool          session_active;
    atomic_bool          overflow;
    atomic_bool          caps_lock_enabled;
    atomic_bool          middle_mouse_enabled;
    atomic_uint_fast64_t suppress_caps_off_until_ns;
    atomic_bool          last_alpha_on;
    atomic_bool          wake_all;
    atomic_uint_fast64_t wake_mod_keys_lo;
    atomic_uint_fast64_t wake_mod_keys_hi;
    atomic_uint_fast64_t wake_plain_keys_lo;
    atomic_uint_fast64_t wake_plain_keys_hi;
    atomic_uint_fast64_t wake_bare_mods;
    HkEvent              ring[HK_RING_CAP];
    atomic_uint_fast64_t w;
    atomic_uint_fast64_t r;
} HexHotkey;

static atomic_uintptr_t g_hk_picker_intercept = 0;
static atomic_bool      g_hk_layout_initialized = false;
static atomic_uint_fast8_t g_hk_ansi_plain[128];
static atomic_uint_fast8_t g_hk_ansi_cmd[128];

void hex_mac_hotkey_set_picker_intercept(hex_mac_key_intercept_fn fn) {
    atomic_store_explicit(&g_hk_picker_intercept, (uintptr_t)fn, memory_order_release);
}

static bool hk_is_remappable_key(uint16_t kc) {
    return kc <= 50u && kc != 10u && kc != 36u && kc != 48u && kc != 49u;
}

static bool hk_is_digit_key(uint16_t kc) {
    return kc >= 18u && kc <= 29u && kc != 24u && kc != 27u;
}

// Matches `key_code_name` in src/hotkey.blood for the 47 ANSI printable main-block keys.
static uint8_t hk_ascii_to_ansi_keycode(UniChar ch) {
    if (ch >= 'A' && ch <= 'Z') ch = (UniChar)(ch + 32);
    switch (ch) {
        case 'a': return 0;  case 's': return 1;  case 'd': return 2;  case 'f': return 3;
        case 'h': return 4;  case 'g': return 5;  case 'z': return 6;  case 'x': return 7;
        case 'c': return 8;  case 'v': return 9;  case 'b': return 11; case 'q': return 12;
        case 'w': return 13; case 'e': return 14; case 'r': return 15; case 'y': return 16;
        case 't': return 17; case '1': return 18; case '2': return 19; case '3': return 20;
        case '4': return 21; case '6': return 22; case '5': return 23; case '=': return 24;
        case '9': return 25; case '7': return 26; case '-': return 27; case '8': return 28;
        case '0': return 29; case ']': return 30; case 'o': return 31; case 'u': return 32;
        case '[': return 33; case 'i': return 34; case 'p': return 35; case 'l': return 37;
        case 'j': return 38; case '\'': return 39; case 'k': return 40; case ';': return 41;
        case '\\': return 42; case ',': return 43; case '/': return 44; case 'n': return 45;
        case 'm': return 46; case '.': return 47; case '`': return 50;
        default: return 0xFFu;
    }
}

static bool hk_uc_char(const UCKeyboardLayout *lay, uint16_t kc, UInt32 mods, UInt32 kb_type, UniChar *out_ch) {
    UInt32 dead = 0;
    UniChar chars[4] = {0};
    UniCharCount len = 0;
    OSStatus st = UCKeyTranslate(lay, kc, kUCKeyActionDisplay, mods, kb_type, kUCKeyTranslateNoDeadKeysMask, &dead, 4, &len, chars);
    if (st != noErr || len != 1) {
        dead = 0; len = 0;
        st = UCKeyTranslate(lay, kc, kUCKeyActionDown, mods, kb_type, kUCKeyTranslateNoDeadKeysMask, &dead, 4, &len, chars);
    }
    if (st != noErr || len != 1) return false;
    *out_ch = chars[0];
    return true;
}

static uint8_t hk_uc_ansi_for_key(const UCKeyboardLayout *lay, uint16_t kc, UInt32 mod_layer, UInt32 kb_type) {
    if (!lay || !hk_is_remappable_key(kc)) return 0xFFu;
    UniChar ch = 0;
    if (hk_is_digit_key(kc)) {
        if (hk_uc_char(lay, kc, mod_layer, kb_type, &ch) && ch >= '0' && ch <= '9') {
            return hk_ascii_to_ansi_keycode(ch);
        }
        if (hk_uc_char(lay, kc, mod_layer | ((shiftKey >> 8) & 0xFFu), kb_type, &ch) && ch >= '0' && ch <= '9') {
            return hk_ascii_to_ansi_keycode(ch);
        }
        return 0xFFu;
    }
    return hk_uc_char(lay, kc, mod_layer, kb_type, &ch) ? hk_ascii_to_ansi_keycode(ch) : 0xFFu;
}

static void hk_store_layout_tables(const uint8_t plain[128], const uint8_t cmd[128]) {
    for (uint16_t i = 0; i < 128u; i++) {
        atomic_store_explicit(&g_hk_ansi_plain[i], plain[i], memory_order_relaxed);
        atomic_store_explicit(&g_hk_ansi_cmd[i], cmd[i], memory_order_relaxed);
    }
    atomic_store_explicit(&g_hk_layout_initialized, true, memory_order_release);
}

// Main-thread only: TIS input source APIs are not thread-safe.
static void hk_refresh_layout_main(void) {
    uint8_t plain[128];
    uint8_t cmd[128];
    for (uint16_t i = 0; i < 128u; i++) {
        plain[i] = (uint8_t)i;
        cmd[i] = (uint8_t)i;
    }
    TISInputSourceRef src = TISCopyCurrentKeyboardLayoutInputSource();
    CFDataRef data = src ? (CFDataRef)TISGetInputSourceProperty(src, kTISPropertyUnicodeKeyLayoutData) : NULL;
    const UCKeyboardLayout *lay = data ? (const UCKeyboardLayout *)CFDataGetBytePtr(data) : NULL;
    TISInputSourceRef ascii_src = NULL;
    const UCKeyboardLayout *ascii_lay = NULL;
    bool ascii_loaded = false;
    UInt32 kb_type = LMGetKbdType();
    UInt32 cmd_layer = (cmdKey >> 8) & 0xFFu;
    for (uint16_t kc = 0; kc < 128u; kc++) {
        if (!hk_is_remappable_key(kc)) continue;
        uint8_t mp = hk_uc_ansi_for_key(lay, kc, 0u, kb_type);
        uint8_t mc = hk_uc_ansi_for_key(lay, kc, cmd_layer, kb_type);
        if ((mp == 0xFFu || mc == 0xFFu) && !ascii_loaded) {
            ascii_loaded = true;
            ascii_src = TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
            CFDataRef ad = ascii_src ? (CFDataRef)TISGetInputSourceProperty(ascii_src, kTISPropertyUnicodeKeyLayoutData) : NULL;
            ascii_lay = ad ? (const UCKeyboardLayout *)CFDataGetBytePtr(ad) : NULL;
        }
        if (mp == 0xFFu && ascii_lay && ascii_lay != lay) mp = hk_uc_ansi_for_key(ascii_lay, kc, 0u, kb_type);
        if (mc == 0xFFu && ascii_lay && ascii_lay != lay) mc = hk_uc_ansi_for_key(ascii_lay, kc, cmd_layer, kb_type);
        if (mp != 0xFFu) plain[kc] = mp;
        if (mc != 0xFFu) cmd[kc] = mc;
    }
    if (ascii_src) CFRelease(ascii_src);
    if (src) CFRelease(src);
    hk_store_layout_tables(plain, cmd);
}

static void hk_on_input_source_changed(CFNotificationCenterRef c, void *o, CFStringRef n, const void *obj, CFDictionaryRef info) {
    (void)c; (void)o; (void)n; (void)obj; (void)info;
    if ([NSThread isMainThread]) hk_refresh_layout_main();
    else dispatch_async(dispatch_get_main_queue(), ^{ hk_refresh_layout_main(); });
}

static void hk_init_on_main(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        CFNotificationCenterRef dist = CFNotificationCenterGetDistributedCenter();
        if (dist) {
            CFNotificationCenterAddObserver(
                dist, NULL, hk_on_input_source_changed,
                kTISNotifySelectedKeyboardInputSourceChanged, NULL,
                CFNotificationSuspensionBehaviorDeliverImmediately
            );
        }
    });
    hk_refresh_layout_main();
}

static void hk_ensure_layout_init(void) {
    if ([NSThread isMainThread]) hk_init_on_main();
    else dispatch_async(dispatch_get_main_queue(), ^{ hk_init_on_main(); });
}

static uint64_t hk_translate_keycode(int64_t raw_kc, uint64_t mods) {
    if (raw_kc < 0) return 0u;
    if (raw_kc >= 128 || !atomic_load_explicit(&g_hk_layout_initialized, memory_order_acquire)) {
        return (uint64_t)raw_kc;
    }
    bool has_cmd = (mods & 0x03uLL) != 0uLL;
    return (uint64_t)atomic_load_explicit(has_cmd ? &g_hk_ansi_cmd[raw_kc] : &g_hk_ansi_plain[raw_kc], memory_order_relaxed);
}

// Keeps KeyDown/KeyRepeat/KeyUp paired on the same canonical code even if Cmd is lifted early
// (e.g. Dvorak - QWERTY Cmd) or the input source switches while a key is held.
static uint64_t hk_map_key_event(HexHotkey *h, uint64_t kind, int64_t raw_kc, uint64_t mods) {
    if (raw_kc < 0) return 0u;
    if (raw_kc >= 128) return (uint64_t)raw_kc;
    if (kind == 1u) {
        uint64_t mapped = hk_translate_keycode(raw_kc, mods);
        h->pressed_map[raw_kc] = (uint8_t)(mapped + 1u);
        return mapped;
    }
    uint8_t prev = h->pressed_map[raw_kc];
    if (kind == 2u) h->pressed_map[raw_kc] = 0u;
    return prev != 0u ? (uint64_t)(prev - 1u) : hk_translate_keycode(raw_kc, mods);
}

static bool hk_check_picker_intercept(HexHotkey *h, uint64_t kind, int64_t raw_kc, uint64_t mods) {
    if (!h->active_tap || (raw_kc != HK_KEY_ESCAPE && raw_kc != HK_KEY_SPACE)) return false;
    uint64_t bit = 1uLL << (uint64_t)raw_kc;
    if (kind == 2u) {
        if ((h->picker_swallowed & bit) != 0uLL) {
            h->picker_swallowed &= ~bit;
            return true;
        }
        return false;
    }
    if (kind == 4u) return (h->picker_swallowed & bit) != 0uLL;
    if (kind == 1u) {
        hex_mac_key_intercept_fn fn = (hex_mac_key_intercept_fn)(uintptr_t)atomic_load_explicit(&g_hk_picker_intercept, memory_order_acquire);
        if (fn && fn(kind, (uint64_t)raw_kc, mods, 1u) != 0u) {
            h->picker_swallowed |= bit;
            return true;
        }
        h->picker_swallowed &= ~bit;
    }
    return false;
}

// Matches src/hotkey.blood MOD_* left/right bit layout using macOS NX_DEVICE* bits:
// L_CMD=1<<0, R_CMD=1<<1, L_OPT=1<<2, R_OPT=1<<3, L_CTRL=1<<4, R_CTRL=1<<5, L_SHIFT=1<<6, R_SHIFT=1<<7, FN=1<<8.
static uint64_t pack_cg_mods(CGEventFlags f) {
    uint64_t m = 0;
    uint64_t raw = (uint64_t)f;
    if (raw & 0x00000008uLL) m |= (1uLL << 0); // NX_DEVICELCMDKEYMASK
    if (raw & 0x00000010uLL) m |= (1uLL << 1); // NX_DEVICERCMDKEYMASK
    if (raw & 0x00000020uLL) m |= (1uLL << 2); // NX_DEVICELALTKEYMASK
    if (raw & 0x00000040uLL) m |= (1uLL << 3); // NX_DEVICERALTKEYMASK
    if (raw & 0x00000001uLL) m |= (1uLL << 4); // NX_DEVICELCTLKEYMASK
    if (raw & 0x00002000uLL) m |= (1uLL << 5); // NX_DEVICERCTLKEYMASK
    if (raw & 0x00000002uLL) m |= (1uLL << 6); // NX_DEVICELSHIFTKEYMASK
    if (raw & 0x00000004uLL) m |= (1uLL << 7); // NX_DEVICERSHIFTKEYMASK
    if ((f & kCGEventFlagMaskCommand)   && !(m & 0x03uLL)) m |= (1uLL << 0);
    if ((f & kCGEventFlagMaskAlternate) && !(m & 0x0CuLL)) m |= (1uLL << 2);
    if ((f & kCGEventFlagMaskControl)   && !(m & 0x30uLL)) m |= (1uLL << 4);
    if ((f & kCGEventFlagMaskShift)     && !(m & 0xC0uLL)) m |= (1uLL << 6);
    if (f & kCGEventFlagMaskSecondaryFn)                   m |= (1uLL << 8);
    return m;
}

static CGEventFlags unpack_cg_mods(uint64_t m) {
    CGEventFlags f = 0;
    if (m & 0x03uLL) f |= kCGEventFlagMaskCommand;
    if (m & 0x0CuLL) f |= kCGEventFlagMaskAlternate;
    if (m & 0x30uLL) f |= kCGEventFlagMaskControl;
    if (m & 0xC0uLL) f |= kCGEventFlagMaskShift;
    if (m & 0x100uLL) f |= kCGEventFlagMaskSecondaryFn;
    return f;
}

// bare_mod_spec layout: bits 0..8 = watched allowed mask (0 = none),
// bits 16..24 = required exact bits (Left/Right/Both/Fn),
// bits 25..28 = required any-side groups (Cmd=25, Opt=26, Ctrl=27, Shift=28).
static bool hk_bare_mod_matches(uint64_t mods, uint64_t spec) {
    if ((spec & 0x1FFuLL) == 0uLL) return false;
    uint64_t exact = (spec >> 16) & 0x1FFuLL;
    if ((mods & exact) != exact) return false;
    if ((spec & (1uLL << 25)) && !(mods & 0x03uLL)) return false;
    if ((spec & (1uLL << 26)) && !(mods & 0x0CuLL)) return false;
    if ((spec & (1uLL << 27)) && !(mods & 0x30uLL)) return false;
    if ((spec & (1uLL << 28)) && !(mods & 0xC0uLL)) return false;
    return true;
}

// Matches is_bare_hotkey_keycode / key_reports_function_flag in src/hotkey.blood (F1..F20, Mic 176, Home/PageUp/End/PageDown).
static bool hk_is_bare_hotkey_kc(uint64_t kc) {
    return kc == 122u || kc == 120u || kc == 99u || kc == 118u || kc == 96u || kc == 97u || kc == 98u
        || kc == 100u || kc == 101u || kc == 109u || kc == 103u || kc == 111u || kc == 105u || kc == 107u
        || kc == 113u || kc == 106u || kc == 64u || kc == 79u || kc == 80u || kc == 90u || kc == HK_KEY_MIC
        || kc == 115u || kc == 116u || kc == 119u || kc == 121u;
}
static bool hk_key_reports_fn(uint64_t kc) {
    return hk_is_bare_hotkey_kc(kc) || (kc >= 123u && kc <= 126u) || kc == 114u || kc == 117u;
}
// Packed swallow-chord slot: bit 31 = valid, bits 32..39 = keycode (0..255), bits 0..28 = bare_mod_spec.
static bool hk_chord_matches(uint64_t kc, uint64_t mods, uint64_t slot) {
    if ((slot & (1uLL << 31)) == 0uLL || ((slot >> 32) & 0xFFuLL) != kc) return false;
    uint64_t allowed = slot & 0x1FFuLL, m = mods & 0x1FFuLL;
    if ((allowed & 0x100uLL) == 0uLL && hk_key_reports_fn(kc)) m &= ~0x100uLL;
    if ((m & ~allowed) != 0uLL) return false;
    return allowed == 0uLL ? hk_is_bare_hotkey_kc(kc) : hk_bare_mod_matches(m, slot);
}

static bool hk_check_chord_swallow(HexHotkey *h, uint64_t kind, int64_t raw_kc, uint64_t mapped_kc, uint64_t mods) {
    if (!h->active_tap || raw_kc < 0 || raw_kc >= 256) return false;
    size_t wi = (size_t)raw_kc >> 6;
    uint64_t bit = 1uLL << ((uint64_t)raw_kc & 63u);
    if (kind == 2u) {
        if ((h->chord_swallowed[wi] & bit) == 0uLL) return false;
        h->chord_swallowed[wi] &= ~bit;
        return true;
    }
    if (kind == 4u && (h->chord_swallowed[wi] & bit) != 0uLL) return true;
    if (kind == 1u || kind == 4u) {
        for (size_t i = 0; i < HK_SWALLOW_MAX; i++) {
            uint64_t slot = atomic_load_explicit(&h->swallow_chords[i], memory_order_acquire);
            if (hk_chord_matches(mapped_kc, mods, slot)) {
                h->chord_swallowed[wi] |= bit;
                return true;
            }
        }
        if (kind == 1u) h->chord_swallowed[wi] &= ~bit;
    }
    return false;
}

static bool hk_should_wake_event(
    const HexHotkey *h, uint64_t kind, uint64_t key_code, uint64_t mods, uint64_t used, bool overflowed
) {
    if (overflowed || used >= (HK_RING_CAP / 2u)) return true;
    if (atomic_load_explicit(&h->wake_all, memory_order_acquire)) return true;
    if (kind == 8u || kind == 9u || kind == 10u) return true;
    if (kind == 3u) {
        return hk_bare_mod_matches(mods, atomic_load_explicit(&h->wake_bare_mods, memory_order_acquire));
    }
    if (kind == 1u) {
        if (key_code >= 128u) return true;
        uint64_t bit = 1uLL << (key_code & 63u);
        uint64_t pmask = key_code < 64u
            ? atomic_load_explicit(&h->wake_plain_keys_lo, memory_order_acquire)
            : atomic_load_explicit(&h->wake_plain_keys_hi, memory_order_acquire);
        if (pmask & bit) return true;
        if (mods != 0uLL) {
            uint64_t mmask = key_code < 64u
                ? atomic_load_explicit(&h->wake_mod_keys_lo, memory_order_acquire)
                : atomic_load_explicit(&h->wake_mod_keys_hi, memory_order_acquire);
            if (mmask & bit) return true;
        }
    }
    return false;
}

static void push_hk_event(HexHotkey *h, uint64_t kind, uint64_t key_code, uint64_t mods) {
    uint64_t w = atomic_load_explicit(&h->w, memory_order_relaxed);
    uint64_t r = atomic_load_explicit(&h->r, memory_order_acquire);
    uint64_t used = w - r;
    bool overflowed = false;
    if (used < HK_RING_CAP) {
        h->ring[w & HK_RING_MASK] = (HkEvent){
            .kind = kind,
            .key_code = key_code,
            .mods = mods,
            .t_ns = hex_mac_now_ns(),
        };
        atomic_store_explicit(&h->w, w + 1u, memory_order_release);
        used += 1u;
    } else {
        atomic_store_explicit(&h->overflow, true, memory_order_release);
        overflowed = true;
    }
    if (hk_should_wake_event(h, kind, key_code, mods, used, overflowed)) {
        hex_mac_wake_ui();
    }
}

static CGEventRef on_cg_event(CGEventTapProxy proxy, CGEventType type, CGEventRef ev, void *user) {
    (void)proxy;
    HexHotkey *h = (HexHotkey *)user;
    if (!h) return ev;

    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        static atomic_uint_fast64_t last_to_ns = 0;
        uint64_t now_to = hex_mac_now_ns(), prev_to = atomic_load_explicit(&last_to_ns, memory_order_relaxed);
        if (type == kCGEventTapDisabledByTimeout && (prev_to == 0 || (now_to >= prev_to && now_to - prev_to >= 5000000000uLL)) && atomic_compare_exchange_weak_explicit(&last_to_ns, &prev_to, now_to, memory_order_relaxed, memory_order_relaxed)) fprintf(stderr, "[blood-hex] hotkey_tap: disabled by timeout; re-enabling\n");
        memset(h->buttons, 0, sizeof(h->buttons));
        memset(h->pressed_map, 0, sizeof(h->pressed_map));
        memset(h->chord_swallowed, 0, sizeof(h->chord_swallowed));
        h->picker_swallowed = 0u;
        if (h->tap) CGEventTapEnable(h->tap, true);
        // Resync physical modifier state so a release missed while disabled never sticks recording on.
        CGEventFlags live = CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState);
        atomic_store_explicit(&h->last_alpha_on, (live & kCGEventFlagMaskAlphaShift) != 0, memory_order_release);
        atomic_store_explicit(&h->suppress_caps_off_until_ns, 0u, memory_order_release);
        push_hk_event(h, 10u, 0u, pack_cg_mods(live));
        push_hk_event(h, 3u, 0u, pack_cg_mods(live));
        return ev;
    }

    // Ignore our own synthetic Cmd+V and chord-breaker events so continuation never self-invalidates.
    if (CGEventGetIntegerValueField(ev, kCGEventSourceUserData) == HEX_SYNTHETIC_EVENT_TAG) {
        if (h->active_tap && (type == kCGEventKeyDown || type == kCGEventKeyUp) &&
            CGEventGetIntegerValueField(ev, kCGKeyboardEventKeycode) == HK_KEY_CHORD_BREAKER) {
            return NULL;
        }
        return ev;
    }

    uint64_t kind = 0;
    int64_t kc = 0;
    if (type == kCGEventKeyDown || type == kCGEventKeyUp) {
        bool rep = (type == kCGEventKeyDown) && CGEventGetIntegerValueField(ev, kCGKeyboardEventAutorepeat) != 0;
        kind = (type == kCGEventKeyUp) ? 2u : (rep ? 4u : 1u);
        int64_t raw_kc = CGEventGetIntegerValueField(ev, kCGKeyboardEventKeycode);
        uint64_t mods = pack_cg_mods(CGEventGetFlags(ev));
        if (hk_check_picker_intercept(h, kind, raw_kc, mods)) return NULL;
        uint64_t mapped_kc = hk_map_key_event(h, kind, raw_kc, mods);
        push_hk_event(h, kind, mapped_kc, mods);
        if (hk_check_chord_swallow(h, kind, raw_kc, mapped_kc, mods)) return NULL;
        // Swallow only unmodified, non-repeat Escape during active dictation so cancelling
        // doesn't close modals or exit Vim insert mode without eating shortcuts like Cmd/Opt+Esc.
        if (h->active_tap && type == kCGEventKeyDown && kind == 1u && mapped_kc == HK_KEY_ESCAPE && mods == 0u &&
            atomic_load_explicit(&h->session_active, memory_order_acquire)) {
            return NULL;
        }
        return ev;
    } else if (type == kCGEventFlagsChanged) {
        kind = 3u;
        kc = CGEventGetIntegerValueField(ev, kCGKeyboardEventKeycode);
        bool alpha = (CGEventGetFlags(ev) & kCGEventFlagMaskAlphaShift) != 0;
        bool prev_alpha = atomic_exchange_explicit(&h->last_alpha_on, alpha, memory_order_acq_rel);
        if (alpha != prev_alpha) {
            uint64_t until = atomic_exchange_explicit(&h->suppress_caps_off_until_ns, 0u, memory_order_acq_rel);
            if (kc == HK_KEY_CAPS_LOCK && atomic_load_explicit(&h->caps_lock_enabled, memory_order_acquire)) {
                bool suppressed = (!alpha && until != 0 && hex_mac_now_ns() <= until);
                if (!suppressed) push_hk_event(h, 8u, alpha ? 1u : 0u, pack_cg_mods(CGEventGetFlags(ev)));
                return ev;
            }
        }
    } else {
        int64_t button = CGEventGetIntegerValueField(ev, kCGMouseEventButtonNumber);
        if (button < 0 || (size_t)button >= sizeof(h->buttons) / sizeof(h->buttons[0])) return ev;
        MousePress *press = &h->buttons[button];
        CGPoint pt = CGEventGetLocation(ev);
        bool start_aux_mid = (button == HK_MOUSE_MIDDLE && type == kCGEventOtherMouseDown &&
                              atomic_load_explicit(&h->middle_mouse_enabled, memory_order_acquire));
        bool cont_aux_mid = (button == HK_MOUSE_MIDDLE && press->down && press->is_aux &&
                             (type == kCGEventOtherMouseDragged || type == kCGEventOtherMouseUp));
        if (start_aux_mid || cont_aux_mid) {
            uint64_t mods = pack_cg_mods(CGEventGetFlags(ev));
            if (type == kCGEventOtherMouseDown) {
                *press = (MousePress){ .origin = pt, .down = true, .dragged = false, .is_aux = true };
                push_hk_event(h, 9u, 0u, mods);
            } else if (type == kCGEventOtherMouseDragged) {
                if (!press->dragged) {
                    double dx = pt.x - press->origin.x, dy = pt.y - press->origin.y;
                    if (dx * dx + dy * dy >= 16.0) {
                        press->dragged = true;
                        push_hk_event(h, 9u, 1u, mods);
                    }
                }
            } else if (type == kCGEventOtherMouseUp) {
                *press = (MousePress){0};
                push_hk_event(h, 9u, 2u, mods);
            }
            return ev;
        }
        if (type == kCGEventLeftMouseDown || type == kCGEventRightMouseDown || type == kCGEventOtherMouseDown) {
            *press = (MousePress){ .origin = pt, .down = true, .dragged = false, .is_aux = false };
            kind = 5u;
        } else {
            bool up = type == kCGEventLeftMouseUp || type == kCGEventRightMouseUp || type == kCGEventOtherMouseUp;
            if (!press->down) return ev;
            if (up) press->down = false;
            if (press->dragged) return ev;
            double dx = pt.x - press->origin.x, dy = pt.y - press->origin.y;
            if (dx * dx + dy * dy >= 64.0) {
                press->dragged = true;
                kind = 6u;
            } else if (up) {
                kind = 7u;
            } else return ev;
        }
    }

    uint64_t mods = pack_cg_mods(CGEventGetFlags(ev));
    push_hk_event(h, kind, kc >= 0 ? (uint64_t)kc : 0u, mods);
    return ev;
}

static void *hk_thread_main(void *arg) {
    HexHotkey *h = (HexHotkey *)arg;
    CGEventMask mask = CGEventMaskBit(kCGEventKeyDown)
                     | CGEventMaskBit(kCGEventKeyUp)
                     | CGEventMaskBit(kCGEventFlagsChanged)
                     | CGEventMaskBit(kCGEventLeftMouseDown)
                     | CGEventMaskBit(kCGEventRightMouseDown)
                     | CGEventMaskBit(kCGEventOtherMouseDown)
                     | CGEventMaskBit(kCGEventLeftMouseDragged)
                     | CGEventMaskBit(kCGEventRightMouseDragged)
                     | CGEventMaskBit(kCGEventOtherMouseDragged)
                     | CGEventMaskBit(kCGEventLeftMouseUp)
                     | CGEventMaskBit(kCGEventRightMouseUp)
                     | CGEventMaskBit(kCGEventOtherMouseUp);

    bool ax = AXIsProcessTrusted();
    CFMachPortRef tap = ax ? CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionDefault, mask, on_cg_event, h) : NULL;
    bool active = (tap != NULL);
    if (!tap) {
        tap = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionListenOnly, mask, on_cg_event, h);
        if (tap && ax) fprintf(stderr, "[blood-hex] hotkey_tap: default failed, fell back to listen_only\n");
    }
    if (!tap) {
        fprintf(stderr, "[blood-hex] hotkey_tap: create failed (ax=%d listen=%d)\n", ax ? 1 : 0, CGPreflightListenEventAccess() ? 1 : 0);
        pthread_mutex_lock(&h->mu);
        h->ok = false; h->ready = true;
        pthread_cond_broadcast(&h->cv);
        pthread_mutex_unlock(&h->mu);
        return NULL;
    }

    CFRunLoopSourceRef src = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0);
    CFRunLoopRef rl = CFRunLoopGetCurrent();
    CFRetain(rl);

    pthread_mutex_lock(&h->mu);
    h->tap = tap;
    h->src = src;
    h->rl = rl;
    h->active_tap = active;
    atomic_store_explicit(&h->last_alpha_on, (CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState) & kCGEventFlagMaskAlphaShift) != 0, memory_order_release);
    h->ok = true;
    h->ready = true;
    bool already_stopping = h->stopping;
    pthread_cond_broadcast(&h->cv);
    pthread_mutex_unlock(&h->mu);

    if (!already_stopping) {
        CFRunLoopAddSource(rl, src, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        // Check stopping inside the runloop once running so a concurrent stop can never be lost.
        CFRunLoopPerformBlock(rl, kCFRunLoopCommonModes, ^{
            pthread_mutex_lock(&h->mu);
            bool stop_now = h->stopping;
            pthread_mutex_unlock(&h->mu);
            if (stop_now) CFRunLoopStop(CFRunLoopGetCurrent());
        });
        CFRunLoopRun();
        CFRunLoopRemoveSource(rl, src, kCFRunLoopCommonModes);
    }

    pthread_mutex_lock(&h->mu);
    h->rl = NULL;
    h->src = NULL;
    h->tap = NULL;
    pthread_mutex_unlock(&h->mu);

    CFRelease(src);
    CFMachPortInvalidate(tap);
    CFRelease(tap);
    CFRelease(rl);
    return NULL;
}

uint64_t hex_mac_hotkey_trusted(void) {
    return (CGPreflightListenEventAccess() || AXIsProcessTrusted()) ? 1u : 0u;
}

uint64_t hex_mac_hotkey_is_active(uint64_t handle) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0u;
    pthread_mutex_lock(&h->mu);
    bool active = h->ok && h->active_tap;
    if (active && h->tap && !CGEventTapIsEnabled(h->tap)) CGEventTapEnable(h->tap, true);
    pthread_mutex_unlock(&h->mu);
    return active ? 1u : 0u;
}

uint64_t hex_mac_hotkey_start(void) {
    HexHotkey *h = (HexHotkey *)calloc(1, sizeof(*h));
    if (!h) return 0;
    pthread_mutex_init(&h->mu, NULL);
    pthread_cond_init(&h->cv, NULL);
    atomic_init(&h->session_active, false);
    atomic_init(&h->overflow, false);
    atomic_init(&h->caps_lock_enabled, false);
    atomic_init(&h->middle_mouse_enabled, false);
    atomic_init(&h->suppress_caps_off_until_ns, 0);
    atomic_init(&h->last_alpha_on, false);
    atomic_init(&h->wake_all, true);
    atomic_init(&h->wake_mod_keys_lo, 0);
    atomic_init(&h->wake_mod_keys_hi, 0);
    atomic_init(&h->wake_plain_keys_lo, 0);
    atomic_init(&h->wake_plain_keys_hi, 0);
    atomic_init(&h->wake_bare_mods, 0);
    atomic_init(&h->w, 0);
    atomic_init(&h->r, 0);
    hk_ensure_layout_init();
    if (pthread_create(&h->thread, NULL, hk_thread_main, h) != 0) {
        pthread_cond_destroy(&h->cv);
        pthread_mutex_destroy(&h->mu);
        free(h);
        return 0;
    }
    h->started = true;

    pthread_mutex_lock(&h->mu);
    while (!h->ready) {
        pthread_cond_wait(&h->cv, &h->mu);
    }
    bool ok = h->ok;
    pthread_mutex_unlock(&h->mu);

    if (!ok) {
        pthread_join(h->thread, NULL);
        pthread_cond_destroy(&h->cv);
        pthread_mutex_destroy(&h->mu);
        free(h);
        return 0;
    }
    return (uint64_t)(uintptr_t)h;
}

uint64_t hex_mac_hotkey_stop(uint64_t handle) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    pthread_mutex_lock(&h->mu);
    h->stopping = true;
    CFRunLoopRef rl = h->rl;
    if (rl) CFRetain(rl);
    pthread_mutex_unlock(&h->mu);

    if (rl) {
        CFRunLoopPerformBlock(rl, kCFRunLoopCommonModes, ^{
            CFRunLoopStop(CFRunLoopGetCurrent());
        });
        CFRunLoopWakeUp(rl);
        CFRelease(rl);
    }
    if (h->started) pthread_join(h->thread, NULL);
    pthread_cond_destroy(&h->cv);
    pthread_mutex_destroy(&h->mu);
    free(h);
    return 1;
}

uint64_t hex_mac_hotkey_set_active(uint64_t handle, uint64_t active) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    atomic_store_explicit(&h->session_active, active != 0, memory_order_release);
    return 1;
}

uint64_t hex_mac_hotkey_set_aux_triggers(uint64_t handle, uint64_t caps_on, uint64_t middle_on) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    atomic_store_explicit(&h->caps_lock_enabled, caps_on != 0, memory_order_release);
    atomic_store_explicit(&h->middle_mouse_enabled, middle_on != 0, memory_order_release);
    if (caps_on == 0) atomic_store_explicit(&h->suppress_caps_off_until_ns, 0u, memory_order_release);
    return 1;
}

uint64_t hex_mac_hotkey_set_wake_filter(
    uint64_t handle, uint64_t wake_all,
    uint64_t mod_keys_lo, uint64_t mod_keys_hi,
    uint64_t plain_keys_lo, uint64_t plain_keys_hi,
    uint64_t bare_mod_spec
) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    atomic_store_explicit(&h->wake_mod_keys_lo, mod_keys_lo, memory_order_relaxed);
    atomic_store_explicit(&h->wake_mod_keys_hi, mod_keys_hi, memory_order_relaxed);
    atomic_store_explicit(&h->wake_plain_keys_lo, plain_keys_lo, memory_order_relaxed);
    atomic_store_explicit(&h->wake_plain_keys_hi, plain_keys_hi, memory_order_relaxed);
    atomic_store_explicit(&h->wake_bare_mods, bare_mod_spec, memory_order_relaxed);
    atomic_store_explicit(&h->wake_all, wake_all != 0, memory_order_release);
    return 1;
}

uint64_t hex_mac_hotkey_set_swallow_chords(uint64_t handle, uint64_t c0, uint64_t c1, uint64_t c2, uint64_t c3, uint64_t c4,
    uint64_t c5, uint64_t c6, uint64_t c7, uint64_t c8, uint64_t c9, uint64_t c10, uint64_t c11, uint64_t c12, uint64_t c13, uint64_t c14) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    uint64_t vals[HK_SWALLOW_MAX] = { c0, c1, c2, c3, c4, c5, c6, c7, c8, c9, c10, c11, c12, c13, c14 };
    for (size_t i = 0; i < HK_SWALLOW_MAX; i++) atomic_store_explicit(&h->swallow_chords[i], vals[i], memory_order_release);
    return 1;
}

uint64_t hex_mac_hotkey_reset_caps_lock(uint64_t handle) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h) return 0;
    io_service_t svc = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching(kIOHIDSystemClass));
    if (!svc) return 0;
    io_connect_t conn = IO_OBJECT_NULL;
    kern_return_t kr = IOServiceOpen(svc, mach_task_self(), kIOHIDParamConnectType, &conn);
    IOObjectRelease(svc);
    if (kr != KERN_SUCCESS || conn == IO_OBJECT_NULL) return 0;
    atomic_store_explicit(&h->suppress_caps_off_until_ns, hex_mac_now_ns() + HK_CAPS_SUPPRESS_NS, memory_order_release);
    kr = IOHIDSetModifierLockState(conn, kIOHIDCapsLockState, false);
    IOServiceClose(conn);
    if (kr != KERN_SUCCESS) {
        atomic_store_explicit(&h->suppress_caps_off_until_ns, 0u, memory_order_release);
        return 0;
    }
    atomic_store_explicit(&h->last_alpha_on, false, memory_order_release);
    return 1;
}

static uint64_t post_tagged_key(CGKeyCode key, CGEventFlags flags, CGEventTapLocation location) {
    if (!AXIsProcessTrusted()) return 0;
    CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStatePrivate);
    if (!src) return 0;
    CGEventSourceSetLocalEventsSuppressionInterval(src, 0.0);
    CGEventRef down = CGEventCreateKeyboardEvent(src, key, true);
    CGEventRef up   = CGEventCreateKeyboardEvent(src, key, false);
    bool ok = (down && up);
    if (ok) {
        CGEventSetFlags(down, flags);
        CGEventSetFlags(up, flags);
        CGEventSetIntegerValueField(down, kCGEventSourceUserData, HEX_SYNTHETIC_EVENT_TAG);
        CGEventSetIntegerValueField(up,   kCGEventSourceUserData, HEX_SYNTHETIC_EVENT_TAG);
        CGEventPost(location, down);
        CGEventPost(location, up);
    }
    if (down) CFRelease(down);
    if (up) CFRelease(up);
    CFRelease(src);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_hotkey_post_chord_breaker(uint64_t mod_bits) {
    return post_tagged_key(HK_KEY_CHORD_BREAKER, unpack_cg_mods(mod_bits), kCGHIDEventTap);
}

// paste_mac.m: the key that types 'z' under Command on the current layout.
extern CGKeyCode hex_mac_undo_keycode(void);

uint64_t hex_mac_send_undo(void) {
    return post_tagged_key(hex_mac_undo_keycode(), kCGEventFlagMaskCommand, kCGSessionEventTap);
}

uint64_t hex_mac_hotkey_poll(uint64_t handle, uint64_t *out_words, uint64_t word_cap) {
    HexHotkey *h = (HexHotkey *)(uintptr_t)handle;
    if (!h || !out_words || word_cap < 4u) return 0;
    if (!atomic_load_explicit(&g_hk_layout_initialized, memory_order_acquire) && [NSThread isMainThread]) hk_ensure_layout_init();
    if (atomic_exchange_explicit(&h->overflow, false, memory_order_acq_rel)) {
        // A release may have been dropped. Never replay stale modifiers after the live snapshot.
        uint64_t head = atomic_load_explicit(&h->w, memory_order_acquire);
        atomic_store_explicit(&h->r, head, memory_order_release);
        CGEventFlags live_flags = CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState);
        atomic_store_explicit(&h->last_alpha_on, (live_flags & kCGEventFlagMaskAlphaShift) != 0, memory_order_release);
        atomic_store_explicit(&h->suppress_caps_off_until_ns, 0u, memory_order_release);
        uint64_t live_mods = pack_cg_mods(live_flags);
        uint64_t now = hex_mac_now_ns();
        // Match disabled-tap resync order: reset transient aux state (10) before live modifiers (3).
        if (word_cap >= 8u) {
            out_words[0] = 10u; out_words[1] = 0u; out_words[2] = live_mods; out_words[3] = now;
            out_words[4] = 3u;  out_words[5] = 0u; out_words[6] = live_mods; out_words[7] = now;
            return 2;
        }
        // Single-event caller: keep live modifier snapshot so held modifiers never stick.
        out_words[0] = 3u; out_words[1] = 0u; out_words[2] = live_mods; out_words[3] = now;
        return 1;
    }
    uint64_t max_ev = word_cap / 4u;
    uint64_t r = atomic_load_explicit(&h->r, memory_order_relaxed);
    uint64_t w = atomic_load_explicit(&h->w, memory_order_acquire);
    uint64_t avail = w - r;
    uint64_t n = avail < max_ev ? avail : max_ev;
    for (uint64_t i = 0; i < n; i++) {
        HkEvent ev = h->ring[(r + i) & HK_RING_MASK];
        out_words[i * 4u + 0u] = ev.kind;
        out_words[i * 4u + 1u] = ev.key_code;
        out_words[i * 4u + 2u] = ev.mods;
        out_words[i * 4u + 3u] = ev.t_ns;
    }
    atomic_store_explicit(&h->r, r + n, memory_order_release);
    return n;
}

uint64_t hex_mac_hotkey_secure_input_active(void) {
    return IsSecureEventInputEnabled() ? 1u : 0u;
}