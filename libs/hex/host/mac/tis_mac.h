// Shared Text Input Source (TIS) keyboard-layout helpers for macOS.
// TIS input-source APIs are not thread-safe; call layout-copy functions on the main thread.
#pragma once

#import <Carbon/Carbon.h>
#import <CoreFoundation/CoreFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>
#include <stdint.h>

typedef struct HexTisLayout {
    TISInputSourceRef source;       // Owned; release with hex_tis_layout_release().
    const UCKeyboardLayout *layout; // Borrowed from `source`; NULL if unavailable.
} HexTisLayout;

// Copies the active (or ASCII-capable) keyboard layout input source and extracts its
// Unicode key layout table. Main-thread only.
HexTisLayout hex_tis_copy_layout(bool ascii_capable);

// Copies the active keyboard layout, falling back to the active ASCII-capable layout
// when the active source exposes no Unicode key layout data. Main-thread only.
HexTisLayout hex_tis_copy_layout_with_ascii_fallback(void);

// Releases `lay->source` if non-NULL and clears both fields.
void hex_tis_layout_release(HexTisLayout *lay);

// Translates `kc` to a single UTF-16 code unit with dead keys suppressed
// (`kUCKeyTranslateNoDeadKeysMask`). Tries `kUCKeyActionDisplay` first, and falls
// back to `kUCKeyActionDown` when `fallback_key_down` is true.
bool hex_tis_translate_char(const UCKeyboardLayout *layout, uint16_t kc,
                            UInt32 mods, UInt32 kb_type, bool fallback_key_down,
                            UniChar *out_ch);

// Returns the first virtual keycode in 0..127 whose display character (ASCII-lowercased)
// equals `ch` under the Command modifier layer (when `command` is true) or plain layer.
// Returns `fallback` when `layout` is NULL or no key matches.
CGKeyCode hex_tis_resolve_keycode_in_layout(const UCKeyboardLayout *layout,
                                            UInt32 kb_type, UniChar ch,
                                            bool command, CGKeyCode fallback);

// Main-thread wrapper around hex_tis_copy_layout_with_ascii_fallback() and
// hex_tis_resolve_keycode_in_layout().
CGKeyCode hex_tis_resolve_keycode(UniChar ch, bool command, CGKeyCode fallback);

// Registers `callback` on the distributed notification center for selected
// keyboard input-source changes (delivered immediately).
void hex_tis_observe_input_source_changes(CFNotificationCallback callback);
