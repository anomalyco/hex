# Dictation

Hold the configured shortcut, speak, and release. Hex transcribes locally and
inserts the result at the current focus. New captures do not cancel accepted
work. Toggle mode has a cancel: its cancel shortcut, Escape by default,
discards the recording (#786, #1022). In Hold mode on macOS, Escape pressed
while the shortcut is still held past the hold threshold cancels it; a
hands-free capture never takes Escape. Every other intentional dictation
finishes and pastes. The other exception is a Labs › Caps Lock dictation
capture on macOS: it is hands-free in every shortcut mode, so its own Escape
binding cancels it even in Hold. With Labs › Confirm long cancels on, a dictation
that has recorded 10 s or more asks for a second cancel press within 3 s
before it is thrown away (see [labs.md](labs.md), #2837).

This map covers the macOS release path. Linux shares the basic journey, not
every timing, input, or recovery guarantee; see the
[platform map](README.md#other-platforms-and-consumers). This is a map, not a
verified end-to-end driver. Linked checks are locators; no tests or previews
were run for this rewrite.

## How To Get To It

Settings shortcut capture persists the candidate before showing Saved. If the
write fails, capture remains active with an error; retry or cancel it explicitly.
The GPUI regression that injected this failure went with GPUI; no Rune test
injects a failed shortcut save yet.

**Shortcut:** Option by default, after macOS permissions and the selected local
model are ready. Commands and OpenCode are not required. General > Dictation >
Shortcut accepts modifier-only, modifier-plus-key, standalone Fn/Globe, and
standalone function-key bindings. On Windows and Linux/X11 it also accepts mouse buttons, and on
macOS with Labs › Mouse shortcuts on (off by default; issue 209; see labs.md),
alone or with modifiers: click Record, then press the desired mouse button.
Mouse 1/2/3 are left/right/middle; Mouse 4 and higher are auxiliary buttons.
Mouse 1 (left click) needs a modifier: alone it would swallow every click,
Settings' own included, so the recorder answers "Add a modifier", the CLI
refuses `mouse1`, and a saved bare left-click shortcut goes back to its
default when settings load (issue 411; checks
`a_saved_bare_left_click_shortcut_returns_to_the_default_on_load` and
`a_bare_left_click_is_refused_but_other_mouse_buttons_are_not`, constructed
settings only, no physical mouse run).
Escape cancels recording a binding. Mouse bindings use the same hold, toggle,
and double-tap rules and conflict checks as keyboard bindings. A consumed
mouse press, drag and release do not reach the foreground app; ordinary clicks
retain their existing behavior. Capturing a replacement suspends global matching.
The CLI accepts the same bindings, for example `mouse4` or `option+mouse4`.
Windows supports the five mouse buttons exposed by its low-level mouse hook.
Linux/X11 maps Mouse 4/5 to native buttons 8/9, skipping wheel events; the
recorder temporarily grabs the pointer while its window has focus and releases
it on save, cancellation, focus loss or window close. Windows waits for the
click that opened the recorder to be released before accepting a mouse button.

macOS with Labs › Caps Lock dictation on (`labs.caps_lock_dictation`, off by
default): a physical Caps Lock press toggles a hands-free dictation instead of
typing. From idle it starts a capture that stays recording without a hold; the
next press finishes it through the same transcription, processing, and paste
path as Toggle's lock. A hold capture, a pending double tap, or another
shortcut's recording is left alone, the normal shortcut keeps working when
nothing records and stands down while a Caps Lock capture runs, and Escape
cancels the Caps Lock capture in every shortcut mode (in Toggle mode, Toggle's
other cancel shortcut does not; only Escape does). A Caps Lock remapped to
Control or Escape never changes AlphaShift, so it never toggles dictation. Each
press also clears the system Caps Lock state, so following keys stay
lowercase, and the key's light comes on once the capture's microphone delivers
audio, solid while any capture records (including a normal-shortcut or Annotate
capture), blinks at 350 ms while Hex transcribes or processes, and is off
otherwise. Its Labs › Recording light option can make recording blink slowly at
700 ms instead of staying solid. Turning the lab off or quitting Hex clears the
light and restores normal Caps Lock behaviour. The light needs Input Monitoring
(which Hex already asks for); without it dictation still works and the light
stays under macOS's control. Implemented November 7, 2026, not verified on
hardware; details and checks in [labs.md](labs.md).

macOS with Labs › Middle mouse dictation on (`labs.middle_mouse_dictation`, off
by default, issue 2838): holding the middle mouse button for 500 ms starts a
hands-free dictation while the button is still down, and the next long press
finishes it. Shorter clicks do nothing, a press that drags the pointer more
than a few points (panning, autoscroll) never counts, and every middle click,
long or short, still reaches the app in front. A mouse-started capture is the dictation
shortcut's, so its next press finishes it too; a long press finishes a capture
the shortcut (or Caps Lock) locked, keeping that capture's output settings. A
held press or a pending double tap is left alone; an Annotate recording never
holds one back (it records on beside the dictation). While
the lab is on, Escape cancels any hands-free dictation in every shortcut mode
and is kept from the app in front, a terminal included; off, the usual cancel
rules apply. Not verified on hardware; details and checks in
[labs.md](labs.md).

Wayland's XDG shortcut syntax has no mouse-button trigger. Use the desktop's
mouse bindings to run `hex dictation start`/`stop` (hold) or `hex dictation toggle`
(toggle), or `hex paste-last`. Existing mouse
bindings from X11 appear ungranted on Wayland; they do not prevent keyboard
shortcuts from registering. Hex does not use raw input devices or XWayland to
bypass the compositor. See the [XDG shortcut specification](https://specifications.freedesktop.org/shortcuts/latest/).

**Fixed November 1, 2026 (issue 846):** the portal path refused navigation and
editing keys ("unsupported shortcut key: home"), though GNOME's custom
shortcuts took them. Home, End, Page Up/Down, the arrows, Insert, Delete, and
Print reach the portal as `Home`, `End`, `Page_Up`, … , alone or with
modifiers. Escape stays refused by the portal, which never binds it (#786).
Check: `navigation_keys_have_portal_triggers` in `linux/input.rs`
(constructed bindings; no desktop portal run).

**Fixed November 12, 2026:** X11 grabs had their own key table without those
keys, so `hex settings set dictation_hotkey ctrl+right` saved and then
stopped the listener. X11 grabs, portal triggers, and GNOME's accelerators
now read one table (`linux/input/keys.rs`, keysym name and value), and
`hex settings set` refuses a key it lacks (and, on Wayland, one the portal
refuses) as the window's recorder does. A shortcut change the desktop still
refuses (a key the X11 keymap lacks, a chord another client holds) puts the
previous shortcuts back and shows the error, instead of stopping dictation.
Checks: `every_recorded_key_has_a_name_and_a_keysym` (`linux/input/keys.rs`),
`a_refused_shortcut_keeps_the_previous_ones` (`linux/dictation/shortcuts.rs`);
no X11 server run.

Linux with Labs › Special keys alone on (`labs.standalone_special_keys`, off
by default; issue 767): Menu, Pause, and Scroll Lock may be any shortcut's
key, alone like a function key or with modifiers, for example Caps Lock
remapped to Menu with GNOME's keyboard options and
`hex settings set dictation_hotkey menu` (also `pause`, `scrolllock`). They
reach X11 grabs as keysyms 0xff67/0xff13/0xff14 and the portal as `Menu`,
`Pause`, `Scroll_Lock`. Off, `hex settings` refuses them, the window's
recorder refuses them, and a saved shortcut on one goes back to its default
when settings load or the toggle turns off. On, the window's recorder takes
them too (#1187). Details and checks in [labs.md](labs.md).

Windows: Caps Lock may be a shortcut's key alone out of the box, with
Labs › Special keys alone off (`hex settings set
dictation_hotkey capslock`, or press it in the window's recorder). The
listener keeps every Caps Lock press the shortcut fires on, and the recorder's
own hook keeps a press made in Hex's window, so the lock never flips; with
other modifiers held, Caps Lock still reaches Windows unless that chord is
bound too. Saving, loading, or turning the Lab off keeps a Caps Lock shortcut.
Insert, Home, End, Page Up, and Page Down alone still need the Lab: off, the
recorder shows "Add a modifier", `hex settings` refuses them, and a saved
one goes back to its default. Implemented
November 26, 2026 from a user report; not yet run on a Windows keyboard.
Checks: `the_recorder_keeps_a_whole_caps_lock_press_made_in_hexs_window`
(`windows/input/chord.rs`) and
`pause_and_scroll_lock_stand_alone_but_numpad_keys_need_a_modifier`
(`windows/input.rs`). Labs-off acceptance and repair checks:
`recorder_accepts_caps_lock_without_the_special_keys_lab` (`rune_ui/settings.rs`),
`caps_lock_alone_needs_no_lab_on_windows_but_navigation_still_does`
(`control/settings.rs`), and
`caps_lock_survives_save_and_load_with_the_special_keys_lab_off`
(`app_settings/shortcut_repair.rs`).

Linux and macOS with Labs › § key alone on (`labs.section_key_alone`,
off by default; issue 1050): the ISO section key, left of 1, may be a
shortcut with no modifier. On Linux the window's recorder takes § pressed
alone and shows §, and `hex settings set dictation_hotkey §` (or `section`)
saves it; it reaches X11 grabs as keysym 0xa7 and the portal as `section`. On
macOS the recorder takes key code 10 alone: AppKit gives no characters for a
dead key, so the key is named from the active layout with the no-dead-keys
translation and saved as its base character, `^` on a German layout
(`{code: 10, label: "^"}`), or § where the layout types it. Off, saving the
recording is refused and Settings shows "Add a modifier", as before;
`hex settings` refuses it, and a saved section-key shortcut without a modifier
goes back to its default when settings load or the toggle turns off. While
bound, the key is Hex's in every app. Details and checks in [labs.md](labs.md).

macOS with Labs › Microphone key alone on (`labs.microphone_key`, off by
default; issue 181): the microphone (dictation) key in a laptop keyboard's top
row may be a shortcut with no modifier. Every press reports virtual key code
176 with SecondaryFn always set (observed flags `0x800100`), so the key typed
nothing and the recorder refused it as "Unsupported key". The recorder now takes
it alone and shows `Mic`, and `hex settings set dictation_hotkey mic` (or
`microphone`) saves it. macOS matches its own symbolic hot keys, its Dictation
shortcut among them, before the app and before the annotated-session key tap,
so Hex takes this one key at a **session** tap
(`suppression::dictation_key`) while its lab is on. That tap consumes the press
and its release only while a shortcut is being recorded or one of Hex's
shortcuts matches the key, so Hex sees the key and the app does not. Anything
else (the lab off, Hex paused from the menu bar, or no shortcut on the key)
passes through untouched, so macOS keeps the key. Whether macOS's own Dictation
still opens on a press Hex takes is unobserved on hardware: if it does, change
its shortcut in System Settings › Keyboard › Dictation. The microphone key is
refused for the Screenshots shortcuts, whose keys are read after this tap. The
key joins F1–F20, the arrows, and the navigation keys, whose always-set
SecondaryFn the matcher already ignores (`key_reports_function_flag` in
`app_settings/hotkeys.rs`); Fn is never stripped globally, so it stays
significant for every other key. Off, any shortcut on the key is refused as
"Unsupported key", as before, `hex settings` refuses it pointing at
`hex labs on microphone-key`, and any saved shortcut on the microphone key,
with or without a modifier, goes back to its default when settings load or the
toggle turns off. Details and checks in [labs.md](labs.md).

Checks: `mouse_buttons_record_with_or_without_modifiers`,
`mouse_bindings_persist_and_conflict_only_with_the_same_trigger`,
`mouse_hold_and_release_use_the_dictation_state_machine`,
`mouse_double_tap_locks_and_a_fresh_press_finishes`,
`mouse_toggle_uses_the_same_capture_controls`,
`mouse_held_during_stale_keyboard_recovery_is_not_forgotten`,
`mouse_release_stays_balanced_after_its_binding_is_removed`, and
`mouse_suppression_balances_release_and_drag_even_after_modifiers_change`.
These reducer/recorder checks passed on October 25, 2026, with the full macOS
`scripts/check` suite. The locally signed macOS build was installed and the user
confirmed it worked. Linux input-module tests and Xvfb button injection checks
(`x11_mouse_grab_delivers_hold_and_release` and
`x11_mouse_recorder_captures_auxiliary_button_and_releases_its_grab`) passed in
an isolated Linux container. The full Linux app passed `cargo check` with the
transcription Vulkan backend disabled for the container's older shader compiler.
Windows input code and tests were cross-checked for `x86_64-pc-windows-gnu` in
an isolated input-module harness; no full Windows app build or physical Windows
mouse test was run. Xvfb does not establish physical Linux desktop behavior.

The shortcut's keys sit in a recessed tray as tall as the recorder, between
the side picker (macOS and Windows) and the recorder; with no shortcut the tray reads Off.
On macOS and Windows the recorder shows the modifiers held so far as pressed
keys (`⌥ ⌘ …`); a key records them at once, and releasing them all records the
most held. Saved shows for a second, then the recorder returns to Change
shortcut. The recorder keeps one width in every state, so it, the tray, and the
side picker never move while it records; with the picker showing, keycaps leave
the side to it, and otherwise they name it (`Left ⌥`).
Checks: `a_recorder_shows_the_modifiers_held_so_far` in `rune_ui/tests.rs`,
`the_shortcut_row_holds_still_through_every_face_and_side`,
`a_new_shortcut_s_keys_stay_inside_their_tray`, and
`esc_stays_on_the_recorder_however_many_keys_are_held` in
`rune_ui/tests/panes.rs`, the `shortcut-row*` scenes, and the `ChordCapture`
tests in `rune_ui/macos_host.rs` (no native end-to-end run).

```ts
Shortcut row (General, Output)
├── binding differs from its default (Paste last dictation, Cancel), off included
│   └── a quiet Reset left of the keys (`restore-{key}`, read as "Restore default shortcut")
│       └── saves the default under the recorder's checks; one in use opens the recorder with "Already in use"
├── off, with a default ── the row reads "Default shortcut: …"
└── recording an optional shortcut (Paste last, Dictate without processing,
    second dictation, Type text on Linux, Terminal paste on Windows and Linux)
    ├── the row reads "Press ⌫ to turn it off" (Backspace off macOS)
    ├── plain ⌫ or Delete ── the shortcut turns off and the recorder closes
    └── ⌫ with a modifier ── records like any key
Dictation (required) ── plain ⌫ answers "Add a modifier" and keeps listening
```

There is no separate Clear button: ⌫ in the recorder is the only way to turn a
shortcut off from the window. Checks: `erase_tests` in `rune_ui/settings.rs`
(every OS), `backspace_in_an_optional_recorder_turns_the_shortcut_off` and
`reset_brings_back_paste_lasts_default` in `rune_ui/tests.rs` (Linux),
`delete_records_alone_for_the_window_to_turn_a_shortcut_off` in
`rune_ui/macos_host.rs`, and the `mac-settings-reset`, `mac-settings-reset-off`,
and `mac-settings-recording-optional` scenes (no native end-to-end run).

**Fixed October 29, 2026 (issue 400):** macOS marks every function, arrow, and
navigation key press with the Fn flag, and the recorder leaves it out of the
binding, so a recorded F14 (or ⌘F14 for Voice Action) never matched and never
started. Matching now ignores that flag only for a binding on one of those keys
that does not ask for Fn; Fn stays significant everywhere else. Check:
`function_keys_match_despite_the_fn_flag_macos_adds` in `suppression/tests.rs`
(constructed events; no physical-keyboard run).

**Fixed October 30, 2026 (issue 462):** the Globe key can also send its own key
event (key code 179) beside the Fn modifier change, seen with
Karabiner-Elements running. A Fn shortcut read that event as another key pressed
with it and discarded most presses as a chord 60–130 ms after they started.
For a shortcut that holds Fn, key code 179 is now neither a chord key nor HID
chord evidence; any other key still is. Check:
`globe_key_events_are_not_a_chord_with_the_function_shortcut` in
`suppression/tests.rs` (constructed events; no physical-keyboard run).

**Fixed November 11, 2026 (dead keys):** the macOS recorder named a key only
from AppKit's `charactersIgnoringModifiers`, and a dead-key layout gives no
character for the ISO section key (German `^`) or for `´` and `` ` `` on many
layouts, so Option+^ answered "Unsupported key" where older builds accepted
it. The recorder now falls back to the key's base character on the active
layout (`keyboard::key_label`, `UCKeyTranslate` with
`kUCKeyTranslateNoDeadKeysBit`), so it records as `^` and matches by its key
code, and `hex settings` finds a typed `^` back to key code 10 the same way.
The layout snapshot used for typing and Command shortcuts keeps processing
dead keys as before. Check: `a_dead_key_records_its_layout_label` in
`rune_ui/macos_host.rs` (macOS only; no physical German keyboard run).

**Implemented November 7, 2026 (issue 37), unverified:** remapping Caps Lock to
Control makes macOS's HID keyboard filter rewrite its usage (0x39) to Right
Control (0xE4) before CoreGraphics sees it, so a Right Control shortcut also
started from Caps Lock. Hex now reads the raw HID modifier state below that
filter (`IOHIDManager`, opened without seizing the keyboards), and when Caps
Lock is physically held while a side-specific modifier bit has no matching
physical key, it drops the side and keeps the general modifier flag, which
matches as either side. A real Right Control press (physical usage 0xE4) is
untouched. Hex never requests Input Monitoring, so the tracker runs only when
Hex already has it: turn Hex on under System Settings › Privacy & Security ›
Input Monitoring and restart Hex. `IOHIDCheckAccess` gates the tracker; without
that permission it stays off (logged once), the flags are unchanged, and Right
Control still starts from a remapped Caps Lock. The shortcut recorder applies
the same normalization only while the listener's input monitor is running, so
recording a remapped Caps Lock saves a side-less Control. This is implemented
but not verified on physical hardware; see the missing-evidence note in
[recovery.md](recovery.md#remapped-control).
Check: `normalized_remapped_caps_lock_starts_only_a_side_less_control_binding`
and `a_remapped_caps_lock_does_not_hold_a_real_right_control_capture` in
`suppression/tests.rs`, plus the normalization tests in
`app_settings/hotkeys.rs` (constructed snapshots; no physical remap run in CI).

### Chord Shortcuts

**Added October 29, 2026 (issue 394):** every shortcut (dictation, Voice
Action, Paste Last, Annotate) is a chord: the set of keys held together, in any
order and nothing else. A modifier key names its side (left, right, or any);
at most one other key or mouse button joins them. Both Options together is
`[⌥ left, ⌥ right]`, so it no longer reads as plain Option.

```ts
Press the chord's keys -> Down on the edge that completes the set  // dictate.chord
  ├── One key (⌥, Right ⌥, F5, Mouse 4) -> Down at once, no added wait
  ├── Both sides of one modifier (⌥⌥)
  │   ├── Second side within 80 ms of the first, either order -> Down
  │   └── One held, the other added later -> Nothing until both lift
  ├── A side alone (Right ⌥) with the other side also down -> Nothing
  ├── Option (any side) -> One Option or both, as before chords
  └── Modifiers then a key (⌥ Space) -> Down on the key, as before
Lift any of the chord's keys -> Up
Hold, double-tap lock, Toggle, the 300 ms hold threshold, the provisional
start tone, extra-key discards, stale recovery, and the release tail run on
Down and Up unchanged, on the same event timestamps.
```

Karabiner-Elements' simultaneous keys default to 50 ms against typing rollover;
two thumbs on two modifiers do not roll during typing, so the window is 80 ms
(`BOTH_SIDES_WINDOW`). The recorder keeps a lone modifier's side (the Left ·
Either · Right picker widens it, and shows only for one-modifier chords),
keeps both sides of a modifier, and records every other modifier as either
side, so ⌥⌘ works from either hand. On macOS, Labs › Left and right keys
(`labs.sided_modifier_chords`, off by default, issue 710; see
[labs.md](labs.md)) makes the recorder keep each modifier's side in a
modifier-only chord instead, so Right ⌘ + Right ⌥ records as `R⌥ R⌘` and the
left keys don't press it; matching was already sided. While recording, every held key shows with
its side (`L⌥ R⌥ ⌘` on the Mac, `Left Alt` elsewhere), so an accidental extra
key is visible before release. `hex settings` takes
`left-option+right-option`. Settings store `{"keys": [...]}`; files with the
old `modifiers`/`key` shape load as the same chord and are written back once.
Windows matches sides through its low-level hook and accepts one modifier
alone (left Alt by default, [#2278](https://github.com/anomalyco/hex/issues/2278);
Right Alt or Right Ctrl too, [#508](https://github.com/anomalyco/hex/issues/508))
as well as both Alts:

```ts
Windows modifier-only shortcut                           // dictate.windows-lone-modifier
  ├── Default: left Alt alone (the Mac's Option under the thumb)
  ├── Press alone -> Down; release -> Up (hold, lock, Toggle as above)
  ├── Any key or click joins while held -> Chord: Cancel if recording, else nothing
  │   (Escape never: it reaches the app and the capture goes on, #786)
  │   (the key reaches the app; locked and toggle captures keep recording)
  ├── A modifier the chord doesn't name joins -> Its chord too: Cancel at once,
  │   a Toggle press locks nothing, and Alt's release is the app's (no mask,
  │   no 0xE8 tap), so Ctrl+Alt+V still fires Paste Last; if Hex swallows a key
  │   of that chord (Paste Last's V), the mask comes back (#2278)
  │   (a modifier the chord names, like Ctrl of Ctrl+Alt, is part of it, in either order)
  ├── Alt or Windows released -> Swallowed, VK 0xE8 tapped, release replayed
  │   -> No menu bar or Start menu; Share shortcut skips the mask
  ├── AltGr -> A synthesized Left Ctrl and the Right Alt: the left Alt's
  │   default ignores both, so it types and starts nothing
  └── Hex's own injected keys (paste, mask) -> Skipped by the hook (HEX_INJECTED)
```

A modifier the chord does not name is a chord like any key: it cancels the
hold (`names_modifier`), Toggle's press then locks nothing, and the shortcut's
Alt release is the app's, with no mask key — unless Hex swallowed a key of
that chord, as Paste Last's V is, which re-arms the mask so the app never
reads a lone Alt tap. So Left Alt on the way to Ctrl+Alt+V cancels a
dictation and Paste Last still fires, and Alt+Shift switches the keyboard
language. A modifier the chord names is part of it,
whichever order the keys go down in. Labs › Hold through other keys keeps a
hold a second or more old, as it does for keys.

On layouts where Right Alt is AltGr, Windows sends a synthesized Left Ctrl
(scan code 0x21D, not 0x1D), and `GetAsyncKeyState` reports it as a real Ctrl.
The listener's hook and the recorder's own both leave it out, so Right Alt
alone fires there and recording it stores `right-option`; it still reaches the
app, so AltGr keeps typing. That is also why the default names the left Alt:
an either-side Alt matches the masked read (Right Alt with its Ctrl dropped),
so every AltGr character would press it, start a capture, and cancel it when
the character joined — a HUD flash and a Started/Cancelled pair per character.
A modifier-only binding an AltGr-layout recording made before this
(`control+option`) still fires on AltGr, while a real Left
Ctrl with Right Alt is a chord and matches only a binding that names Ctrl. On
AltGr layouts, AltGr plus a typing key (a letter, a digit, or a punctuation
key) types its character instead of pressing a Ctrl+Alt shortcut, so the key
reaches the app (#1964): use Left Ctrl+Alt for those shortcuts. A key that
types nothing keeps its chord, so AltGr+F9 still presses Ctrl+Alt+F9, and
AltGr never presses an Alt+<key> chord. Any key joining the hold still
discards it. Checks:
`default_binding_is_left_alt_alone`,
`one_modifier_alone_is_a_shortcut_and_alt_or_windows_mask_their_release`,
`altgr_left_ctrl_is_no_ctrl_for_a_right_alt_shortcut`,
`an_altgr_recorded_control_option_still_fires`,
`a_key_chord_on_altgr_is_not_alt_with_that_key`,
`a_key_joining_a_held_modifier_ends_it_quietly_unless_it_records` in
[windows/input.rs](../../src/windows/input.rs),
`ctrl_after_alt_leaves_paste_last_to_fire` in
[windows/input/tests/chords.rs](../../src/windows/input/tests/chords.rs),
`left_control_bits_follow_the_hooks_and_heal_a_missed_release`,
`a_typing_key_is_a_letter_a_digit_or_punctuation` in
[windows/input/modifiers.rs](../../src/windows/input/modifiers.rs), and
`altgr_records_right_alt_alone`, `altgr_with_a_key_records_the_ctrl_windows_added`
in [windows/input/chord.rs](../../src/windows/input/chord.rs), cross-compiled
only; the menu mask and AltGr behavior have not run on a Windows PC.

**Fixed November 4, 2026 (issue 1254):** a Windows key chord holding Alt or
Windows (Alt+0, say) swallows its key, so the app saw Alt pressed and released
alone. Chrome took that as a menu tap and moved focus to its menu button, and
the paste landed there instead of the page. When Hex swallows the key of a
chord (dictation, Dictate without processing, Terminal paste shortcut, Paste
Last, Annotate) that holds
Alt or Windows, that modifier's release is now masked like a modifier-only
shortcut's: swallowed, VK 0xE8 tapped, release replayed (not with Share
shortcut). Check: the `holds_menu_modifier` assertions in
`one_modifier_alone_is_a_shortcut_and_alt_or_windows_mask_their_release`
(cross-compiled only; not run in Chrome on a Windows PC). Linux
binds what the portal and X11 grabs take, a key with modifiers and no side:
releasing modifiers pressed alone in the recorder says Linux needs a key (or
can't bind both sides) and suggests adding one, such as Space.

Checks: the `both_options_*` tests and
`one_sided_options_never_start_with_both_held_but_either_side_does` in
`suppression/tests.rs`, `shortcuts_store_as_chords_and_old_files_convert_once` and
`both_sides_conflict_only_with_either_side_and_match_only_together` in
`app_settings.rs`, `both_options_record_as_one_chord_of_two_keys` in
`rune_ui/macos_host.rs`, `both_sides_must_go_down_together` in
`windows/input.rs`, and
`a_modifier_alone_says_linux_needs_a_key_and_suggests_one` in
`rune_ui/tests.rs`. Constructed events only; no physical keyboard run on any OS.

**Fixed November 16, 2026 (issue 1901):** an app that registers raw keyboard
input and installs its own `WH_KEYBOARD_LL` hook when it starts (Tauri 2 apps
do both) silenced Hex's hook once such a window came to the front: while it
is in front, Windows stops calling low-level keyboard hooks at all, so the
dictation shortcut did nothing over that app until a hook was installed again,
whatever its position in the chain. The listener now watches the foreground
window (`SetWinEventHook`, skipping Hex's own process) on its hook thread and,
in that callback, installs a fresh keyboard hook first and drops the old one
straight after, with no message pumped in between:

```ts
Windows keyboard hook re-arm                             // dictate.windows-rearm
  ├── Another app comes to the front -> New WH_KEYBOARD_LL hook, then the old one dropped
  │   -> A hook installed again re-arms every low-level hook, whatever its position
  │   -> A chord held across the swap is neither duplicated nor lost
  ├── ~1.5 s later -> One more swap, arming no timer, skipped while Hex is in front
  │   -> Covers an app that shows its window first and installs its hook only then
  ├── The new hook fails -> The old one stays; one warning, later failures quiet
  ├── The foreground watcher fails -> The listener runs as before
  └── An app that installs its hook while already in front, more than ~1.5 s
      after it came to the front, used to wait for the next foreground change
      -> The watchdog below re-arms once input keeps arriving unseen
```

Proof limit: a C# harness reimplementing the swap, with its own window and a
message loop that dispatches, ran on a GitHub Windows runner with injected
input. Hex's Rust listener, a real Tauri app and a physical keyboard were not
exercised, and no automated check covers the re-arm.

**Fixed November 19, 2026:** a Toggle-mode Alt+Windows chord started recording,
then for 50 minutes every shortcut press and Escape did nothing and wrote
nothing to `process.log`; one later press finally ended the capture. The likely
cause is the keyboard hook stopping: Windows removes a low-level hook that
exceeds `LowLevelHooksTimeout`, and an app with raw keyboard input in front can
silence every keyboard hook. Nothing was logged, so that was not proved. The
fix that ends a stuck Toggle capture is the watchdog's re-arm: once the hooks
are back, the next press finishes it. The lost-release heal matters mainly for
Hold mode, where the capture is still recording, and keeps the hook state
consistent in Toggle. It covers only a keyless normal dictation chord; a
keyless raw, Terminal-paste, or second-shortcut capture with a lost release
still relies on the re-arm and its next press. The hook thread now keeps a
repeating timer and checks both:

```ts
Windows hook watchdog                                  // dictate.windows-hook-watchdog
  ├── Every 1 s on the hook thread, as a thread timer the message loop handles
  │   ├── Session input within 1 s but neither hook stamped an event for 3 s,
  │   │   and Hex is not in front
  │   │   -> Install fresh WH_KEYBOARD_LL and WH_MOUSE_LL hooks; one info line
  │   │      when a silent streak starts, one with its count when a longer
  │   │      streak ends (both count successful re-arms; a failed re-arm logs
  │   │      the one-time warning instead)
  │   │   -> The wait doubles after each silent re-arm: 3, 6, 12, ... 60 s
  │   │   -> Only a keyboard event resets the wait; a mouse move proves the
  │   │      mouse hook runs, not the keyboard hook, so it cannot reset it
  │   │   -> A lock screen, a UAC secure desktop, or an elevated window, where
  │   │      no non-elevated hook sees input, just backs off instead of looping
  │   ├── The keyboard hook has been quiet past Windows' auto-repeat delay plus
  │   │   250 ms, and a keyless normal dictation chord is active with its
  │   │   modifiers reading up (GetAsyncKeyState)
  │   │   -> Release it as the missing event would: Toggle locks, Hold finishes;
  │   │      the tick stamps the release, so Hold keeps up to ~1 s more audio
  │   │   -> A held key that another hook hides from GetAsyncKeyState still
  │   │      repeats into Hex's hook, so that recent keyboard event blocks this
  │   └── Its info line is written by this tick after it drops the hook state
  ├── Every keyboard and mouse hook event stamps the shared tick first, injected
  │   included; the keyboard hook also stamps a keyboard-only tick
  ├── Toggle only: "dictation cancelled by the cancel key", or "Escape ignored
  │   while recording" with the reason; the hook records each as an atomic and
  │   the next tick writes it
  └── Limits: Hex in front is skipped; a mouse moved without pause can keep a
      dead keyboard hook from being noticed until it stops, though it no longer
      resets the wait
```

No hook callback writes a log line, and nothing logs while the hook state lock
is held. The tick writes at most a few rare lines on the hook thread (streak
start/end, a cancel, an ignored Escape, a heal), so a stalled log writer can
delay pending hook calls there, but never blocks a callback.

Checks: `silence_is_judged_from_the_session_and_the_hooks`,
`a_silent_streak_backs_off_and_only_a_keyboard_event_resets_it`,
`a_single_rearm_streak_ends_quietly`, `a_recent_keyboard_event_blocks_the_heal`,
`the_repeat_delay_maps_and_clamps`, and
`distances_survive_the_tick_count_wrapping` in
[windows/input/watchdog.rs](../../src/windows/input/watchdog.rs),
`a_lost_release_forgets_sides_now_up` in
[windows/input/modifiers.rs](../../src/windows/input/modifiers.rs), and
`a_keyless_chord_whose_release_never_arrived_resynchronizes` and
`the_release_heal_leaves_other_captures_alone` in
[windows/input.rs](../../src/windows/input.rs). Proof limit: the unit tests run
natively on the Windows x64 and ARM64 CI runners; nothing has run on a real PC
with a hook-killing app or a long stuck capture.

Apps that grab the keyboard with their own low-level hook (VMs and remote
desktop clients often do) may now get Hex's hook re-installed ahead of theirs
after 3 s of silence. A fresh install has always done that at a foreground
change; the watchdog only makes it happen without one.

### Shortcuts Under Secure Input (macOS)

**Added November 9, 2026:** while another app holds Secure Event Input (a
password field, a terminal's Secure Keyboard Entry, an app that never turned it
off), macOS stops handing key presses to Hex's event tap; modifier changes
still arrive. Hex polls `IsSecureEventInputEnabled()` every 0.25 s and, only
while it is on, registers the key shortcuts that start something as Carbon
hotkeys (`suppression/secure_input.rs`). A Carbon hotkey takes its key before
the session tap, so registering only then keeps the tap's chord rules the rest
of the time.

```ts
Secure input turns on  // dictate.secure-input
├── Log: "secure input is on…" with the pid and app name of the app that was
│   in front when it turned on (kCGSSessionSecureInputPID, as `ioreg -l` shows
│   it), which is not necessarily the one holding secure input
├── Registered as Carbon hotkeys: Annotate, Annotate replay, Paste last,
│   and with Labs › Screenshots its two shortcuts
│   ├── A press -> the same key down the tap would have sent (log: "shortcut
│   │   arrived through secure input"); a release -> its key up
│   ├── Annotate's "starts once a modifier comes up" still works: the tap
│   │   sees the modifier change and records
│   └── Sides can't be told apart: Right ⌥ ⇧ S also fires on Left ⌥
├── Not registered: a binding needing Fn/Globe, mouse buttons, keyless
│   bindings, and nothing while a shortcut is being recorded in Settings
└── Still don't work: a dictation shortcut with a key (modifier-only ones do),
    Dictate without processing with a key, Escape (Toggle cancel, an armed
    Annotate press, stop drawing), and the screenshot picker's Esc and Space
Secure input turns off -> hotkeys unregistered (a held one sends its release),
    log: "secure input is off…"
```

Check: the tests in `suppression/secure_input.rs` (chord selection, press
flags, missing-release bookkeeping, and Annotate's arm-then-record through
`CaptureShortcut`). Live: a synthetic ⌥⇧F20 posted at HID while another app
held secure input fired a Carbon press and release, and a listen-only session
tap saw only the modifier changes. Not run with a physical keyboard press.

**CLI:** `hex listen` uses saved settings; `--device` is authoritative. This is
the CLI listener, not Settings. Do not run it beside an existing listener.

**Separate targets:** Host-owned API capture has its own ownership protocol and
does not prove the physical dictation shortcut; see the [feature index](README.md).

## Sub-features

### Dictate Without Processing

A second, optional dictation shortcut (issue 451, suggested by @ksajan). It
records exactly like the dictation shortcut and pastes the transcript as
heard, skipping the Output pane's steps: replacements, corrections,
transformations, and OpenCode rewriting.

```ts
Output > Without processing > Dictate without processing   // raw.shortcut
├── Unbound by default -> nothing registered, grabbed, or reserved
│   └── Record a shortcut (the same recorder) -> registered on every OS
│       ├── macOS: any binding the dictation shortcut takes; its own
│       │   shortcut machine beside dictation's (recognition::Hotkeys)
│       ├── Windows: a key chord (the hook's raw trigger)
│       └── Linux: an X11 grab, or a portal entry "Dictate without processing",
│           only while bound
├── Sharing the dictation shortcut -> cleared (logged) when settings load or
│   save: one press never starts both captures
├── Hold / double-tap lock / toggle -> as the dictation shortcut
│   ├── The shortcut that started a capture owns it: the other one neither
│   │   finishes it nor counts toward its double tap
│   └── Queueing and ordered output -> shared with dictation
├── Finish -> transcript pasted as heard (trimmed)          // raw.paste
│   ├── History -> kind Raw ("raw" in `hex history --json`)
│   └── Paste Last -> pastes it (it is the last dictation)
├── Clear (trash) -> unbound again
└── hex dictation start|toggle --raw -> the same, without a shortcut
    └── A printing stop (`stop --print`) of it prints the transcript as heard
```

Checks: `raw_dictation_owns_the_capture_it_starts` (Linux reducer),
`every_command_round_trips` and the `check_flags` cases in `control.rs`.
Proof limits: no physical shortcut run on any OS; the macOS machine pairing
was not compiled or run here (Linux check, Windows cross-clippy only).

On macOS a raw capture never reaches the processing worker at all
(`parakeet::run_inference_worker` queues only Paste, Copy only, and Print; the
raw targets go straight to output), so it also skips Labs › Clean up what I
say, Labs › Clean up with Apple Intelligence, Labs › Neutral voice, and
Labs › Rewrite as a prompt ([labs.md](labs.md)); elsewhere those stages are macOS-only, so they never run
on the shared pipeline either.

### Transform Typed Text (Labs, Linux)

With Labs › Transform typed text on (`labs.typed_text`, off by default),
Settings › Output adds one section whose shortcut is unbound until recorded.
The shortcut reads the text already typed in the focused field, runs the
focused app's Output steps on it, and pastes the result over it. `hex
typed-text` runs the same job for desktops without the shortcuts portal, and
refuses clearly while the lab is off or Hex isn't listening. The lab's switch
and binding are saved like any other Labs feature; the listener registers the
shortcut only while the lab is on, and restarts registration when either
changes. The job sends Ctrl+A and Ctrl+C, so it is not meant for terminals.

```ts
Output > Typed text                        // labs.md
├── Labs off -> no section, no recorder, no shortcut registered
├── Labs on -> the section, with the same recorder as Dictate without processing
│   └── typed_text_hotkey unbound by default -> nothing registered or reserved
│       ├── Record one -> saved, and conflicts with the other active shortcuts
│       └── Clear (trash) or `hex settings set typed_text_hotkey none` -> unbound
├── Settings -> saved to settings.json as typed_text_hotkey
└── Shortcut pressed while idle, or `hex typed-text` -> one job on the output worker
    ├── Terminal paste on -> refused before any key: its Ctrl+V would
    │   become Ctrl+Shift+V; the job logs why and sends nothing
    ├── take the clipboard for the job: cancel any paste restore still pending
    │   and keep the clipboard that paste replaced, else snapshot it now
    ├── clear the clipboard, then Ctrl+A and Ctrl+C in the focused app,
    │   pausing 30 ms so the selection settles before the copy
    │   ├── GNOME without data-control clears through `wl-copy --clear`
    │   └── a clear that fails, or leaves text behind, aborts before copying
    │       and restores
    ├── pause 40 ms, then poll the clipboard for text, up to 600 ms, honoring
    │   Cancel; a read that races the copy can take the focus it needs on
    │   GNOME, where every read runs `wl-paste`
    ├── read the selection as text/plain, bounded to 1 MiB and one second
    ├── no text, or only whitespace -> error tone, clipboard restored, nothing pasted
    ├── run the matching mode's Output steps, with transformation context
    │   `source: "typed-text"` (dictation passes `"dictation"`); spoken
    │   formatting, spoken symbols, and filler words are dictation-only
    ├── processed text equals the selection -> clipboard restored, nothing pasted
    ├── clear, re-copy the selection -> different text or an ignored copy ->
    │   abort, clipboard restored, nothing pasted (typing or switching windows
    │   since the first copy)
    ├── otherwise Ctrl+V over the selection; a paste failure restores the
    │   clipboard, and a success restores it 500 ms later unless something newer
    │   replaced the result first
    └── a clipboard with no readable format, or one whose owner changed while
        it was read, still clears and runs, but its result stays on the
        clipboard; one unreadable format no longer costs the whole restore
```

Checks: `typed_text_is_its_own_bit_and_off_by_default` ([labs.rs](../../src/labs.rs)),
`the_typed_text_shortcut_needs_its_lab_and_its_own_keys`
([app_settings.rs](../../src/app_settings.rs)),
`typed_text_is_registered_only_while_its_lab_is_on` and
`typed_text_fires_only_while_idle_and_changes_no_capture_state`
([input.rs](../../src/linux/input.rs)), `typed_text_skips_the_dictation_only_labs`
and `transformation_context_names_its_source` ([processor.rs](../../src/dictation/processor.rs),
[personal_commands.rs](../../src/personal_commands.rs));
`typed_text_joins_the_commands_only_while_its_lab_is_on`
([gnome_shortcuts.rs](../../src/linux/gnome_shortcuts.rs)); the fake-backed
`an_ignored_copy_pastes_nothing_and_restores_the_clipboard`,
`an_ignored_second_copy_pastes_nothing`, `text_changed_between_copies_pastes_nothing`,
`a_failed_clear_aborts_before_copying_or_pasting`,
`a_clear_that_leaves_text_aborts_before_copying`, `a_failed_paste_restores_the_original`,
`success_pastes_the_result_and_hands_over_the_original`,
`unchanged_processing_pastes_nothing_and_restores`,
`a_job_without_a_snapshot_still_clears_and_pastes`, and
`a_changed_second_copy_aborts_the_replacement`
([typed_text.rs](../../src/linux/typed_text.rs));
`a_new_clipboard_job_adopts_the_pending_restore`,
`a_changed_clipboard_is_not_replaced_by_a_pending_restore`, and
`a_failed_dictation_paste_leaves_the_transcript_on_the_clipboard`
([paste.rs](../../src/linux/paste.rs)); and `the_gnome_shortcut_key_tracks_typed_text`
([app.rs](../../src/linux/app.rs)). Known limits: select-all replaces the
whole field, so a field with mixed formatting loses it; on GNOME the clipboard
text is read through `wl-paste`, which may briefly take focus. Proof limits: no
shortcut press against a real target application was run; the flow is covered
by unit tests only.

### Clean Up What I Say (Labs, macOS)

While Labs › Clean up what I say is on (`labs.cleanup_tagger`, off by
default), each English dictation loses its ums, repeated words, false starts,
and spoken corrections on this Mac, with the small cleanup model the iPhone
app uses.

```text
Corrected transcript (speech Labs, then Global's and the mode's corrections)
  -> Labs > Clean up what I say          // macOS, English only
     ├── Not English ("auto" too), Verbatim style, numbers alone, typed text,
     │   Neutral voice, a voice prompt   -> skipped, nothing recorded
     ├── Words -> chunks -> tagger (Core ML, CPU only, 150 ms)
     │   -> guard (keeps names, numbers, and vocabulary terms that were not
     │      corrected out loud, comparative "like", and distinct parallel items;
     │      keeps a correction when it would lose an anaphoric noun or strand
     │      a contradictory "Yes," / "No,") -> render
     ├── Model still downloading, late, or failing
     │   -> the corrected words as heard, and History says why
     └── Only ever removes words that were heard
  -> Clean up with Apple Intelligence, or the mode's OpenCode rewrite
  -> Dictation style -> Transformations -> Paste
```

The model (26 MB) is not in the app: it downloads from Hex's GitHub release
the first time a capture starts with the lab on, is checked against a pinned
SHA-256 before it is unpacked, and lives in `<models>/cleanup/`. With the lab
off nothing is fetched or loaded. One copy stays loaded while the lab is on,
and Labs › Free memory when idle frees it with the speech model. See
[labs.md](labs.md) for the stage, the install, the fallbacks, and the checks.
Not observed: a real dictation through the running app with the lab on.

### Clean Up What I Say v2 (Dev Labs)

Developer builds on macOS, Windows, and Linux have Labs › Clean up what I say v2
(`labs.cleanup_tagger_v2`, off by default). While it is on it runs in place of
v1, under the same rules for what is cleaned, with the next cleanup tagger: four
answers per word (keep or delete, punctuation, case, and span), so it also
writes spoken numbers, amounts, times, units, emails, links, and code as text
("two hundred fifty milliseconds" becomes "250 milliseconds").

```text
Words, one line at a time -> byte-level BPE (the folder's tokenizer.json)
  -> Core ML on macOS / pure-Rust ONNX (`tract-onnx`) on Windows & Linux (CPU only; 350 ms, plus 150 ms
     per further 512-token window, at most 1 s)
  -> four heads per word
  -> KEEP bias + minimum edit probability (runtime.json)
  -> a correction keeps its words unless it has both a cue and what it takes back
  -> outside a correction, a run with a name, number, negation, hyphenated
     compound, or vocabulary term stays whole
  -> spans written by fixed grammars, or as heard when one does not parse
```

Nothing downloads: the model is the folder `<models>/cleanup-v2/`
(`HEX_CLEANUP_V2_DIR` overrides it) with `tokenizer.json`, an optional
`runtime.json`, and either `CleanupTaggerV2.mlpackage` (macOS Core ML,
compiled once next to itself) or `cleanup_tagger_v2.int8.onnx` (preferred,
32.5 MB; fallback `cleanup_tagger_v2.onnx`) on Windows and Linux. A missing
folder, a late answer, or a failed run pastes the words as heard, and History
says why. `parity_tests` hold the decoder and renderer to the tagger's Python
reference on recorded model logits and 600 recorded lines; the real-model tests
(Core ML and ONNX) run by hand. Not observed: a real dictation through the
running app with the lab on.

### Rewrite With Nearby Text (Labs, macOS)

While Labs › Rewrite reads nearby text is on (`labs.cursor_context`, off by
default), each dictation reads the focused text element's text around the
caret once, on a background thread, as its capture becomes real, and the
mode's OpenCode rewrite carries it ahead of the raw transcript as context for
names, terms, references, and where the result lands. Up to 1,000 UTF-16 units
before the selection, the selection itself (a selection over 2,000 units skips
the read), and up to 1,000 after it join that capture's context
(`ContextSnapshot::caret_text`); empty parts are omitted. The read uses
`AXFocusedUIElement` through the 0.25 s messaging timeout and never reads Hex
or an `AXSecureTextField`, so a password field returns nothing. Output's
typed-text path, the Rewrite by voice request, meetings, the local API, History,
logs, and events never see it, and the text is never saved. Off, no
Accessibility read or thread starts, and the rewrite prompt is byte for byte
what it was. A cancelled capture discards a late read. See [labs.md](labs.md)
for the prompt wording, bounds, and checks. Not observed: a real Mac reading a
real text field, or a rewritten word corrected by the text around the cursor.

### Rewrite As A Prompt (Labs, macOS)

While Labs › Rewrite as a prompt is on (`labs.prompt_rewrite`, off by
default, issue 3144), the Modes editor's Processing section shows a Rewrite as
a prompt switch for each mode (saved as the mode's `prompt_rewrite`, off for
every existing mode). In a mode that opts in, each heard dictation is
restructured on this Mac by Apple Intelligence into a short prompt for a coding
agent: one line with the goal, then `Constraints:`, `Done when:`, and `Open
questions:` lists, each only when something was said for it, in the
dictation's language. A mode takes one on-device pass: turning this on turns
that mode's Neutral voice off, and the other way round.

```text
Corrected transcript -> Clean up what I say (when on)
  -> Labs > Rewrite as a prompt        // macOS, a mode that opts in
     ├── Lab off, mode off, typed text, Neutral voice, a voice prompt
     │   -> the pipeline as before
     ├── Under 12 words, numbers alone, Apple Intelligence unavailable
     │   -> the transcript as heard, nothing recorded
     ├── Apple Intelligence, 6 s budget, temperature 0.2
     │   -> guard: Neutral voice's checks (numbers, negations, links, paths,
     │      code, quotes, shared content) with 120 characters of room for the
     │      headings; a code block, or code, a path, or a link that was never
     │      dictated, means the model answered instead of restructuring
     ├── Refused, late, or failed -> the transcript, and History says why
     └── Accepted -> pasted as written; Dictation style leaves its layout alone
  -> instead of the Apple Intelligence cleanup and the mode's OpenCode rewrite
  -> Transformations -> Paste
```

Checks: the guard and gate tests in `dictation/prompt_rewrite.rs`,
`only_a_mode_that_asks_for_a_prompt_rewrite_carries_it` (processor), and
`a_mode_keeps_its_prompt_rewrite_choice` (settings). Not observed: a real
dictation through the running app with Apple Intelligence.

### OpenCode Rewrite Models

A dictation's OpenCode rewrite or voice prompt with no chosen model walks Hex's
ranked fast models: the list is cached per service, any one failing drops the
cache (the next request reads OpenCode's catalog again), and when every ranked
model fails OpenCode's own default model answers, so a list read while OpenCode
was still loading no longer fails every request until a restart (#1123).
Providers that run a model through a local agent harness, like Claude Agent,
are never picked automatically because each request pays the harness's startup,
and they stay explicitly selectable (#1954). While
that list has a model, the mode's model row and the picker's unset entry say
Automatic (the entry keeps the model's name); only with no ranked model listed
do they say Default and Use OpenCode default, because then OpenCode's own
default answers. `live.ndjson` and History's processing observation record the
rewrite model as `provider/id` in a `model` field, omitted when no model was
named (OpenCode's own default answered, Hex's automatic choice failed before any
model answered, or the on-device Apple Intelligence cleanup, Neutral voice
pass, Rewrite as a prompt pass, or cleanup tagger ran). The "dictation
post-processing" and "voice prompt" completed and failed log lines name it too:
`provider/id` for the named model that answered, or on failure the one the
request asked for; `opencode default` when no model was named and OpenCode's
default answered; `automatic` when no model was named and none answered. Checks:
`stale_ranked_models_fall_back_to_the_default_model`,
`agent_harness_models_never_rank_and_fall_back_to_the_default_model`,
`a_processing_observation_names_the_model_that_answered`,
`a_processing_log_line_names_the_model_or_its_automatic_choice`, and
`an_unset_model_on_a_ranked_catalog_is_automatic` in
[dictation/processor.rs](../../src/dictation/processor.rs) and
[desktop/opencode_catalog.rs](../../src/desktop/opencode_catalog.rs).

### Terminal Paste Shortcut (Labs, Windows and Linux)

A third optional dictation shortcut for typing into a terminal while the main
dictation shortcut keeps the global Terminal paste setting. While Labs ›
Terminal paste shortcut is on (`labs.terminal_paste_shortcut`, off by
default), General shows its recorder under Shortcut:

```ts
Labs > Terminal paste shortcut > recorder   // dictate.terminal-paste-shortcut
├── Unbound by default -> nothing registered, grabbed, or reserved
│   └── Record a shortcut -> the listener registers it while the lab is on
│       ├── Windows: the hook's terminal-paste trigger
│       └── Linux: an X11 grab, or a portal entry "Terminal paste shortcut"
├── Linux has no `hex` command for it (unlike Dictate without processing):
│   without X11 grabs or the desktop's shortcuts portal it stays unregistered
├── Hold / double-tap lock / Toggle -> as the dictation shortcut
│   ├── The shortcut that started a capture owns it: dictation and Dictate
│   │   without processing neither finish it nor count toward its double tap
│   └── Its flavour survives the post-release tail to the paste
├── Finish -> processed like a dictation (modes, History kind Dictation,
│   last dictation updated) and pasted with Ctrl+Shift+V
│   ├── Windows javaw/java still take plain Ctrl+V
│   └── Linux X11: Hex's own window (Settings search) still takes plain Ctrl+V
├── Clear (trash) -> unbound again; the lab off -> inactive and unregistered
└── Paste Last -> keeps the global Terminal paste setting
```

Checks: `terminal_paste_shortcut_owns_the_capture_it_starts` (Linux reducer),
`the_terminal_paste_shortcut_needs_its_lab_and_its_own_keys` (settings), and
the Windows `a_second_dictation_shortcut_owns_the_capture_it_starts`
(cross-compiled only). Proof limits: no physical shortcut or real terminal run
on either OS.

### Model Switch Shortcut (Labs, every OS)

Labs › Model switch shortcut (`labs.model_switch_shortcut`, off by default)
gives the other dictation model its own key. General shows its recorder and an
Other model row: an installed model, then a language it supports, saved as
`model_switch_other`. A press asks the app that owns model preparation for a
swap; that owner plans it, starts the same installed-only preparation the
speech-model picker, the menu bar, and `hex model use` use, and only when the
new model loads does it save `transcription` and `model_switch_other`
together. A failed switch keeps the active model and the saved selection.

```ts
Labs > Model switch shortcut
├── Other model unset, the lab off, or the same selection -> nothing starts
├── Press while idle -> the app's installed-only preparation starts
│   ├── It loads -> both selections saved in one write; the engine reloads
│   └── Refused, missing, or it fails -> the active model and saved choice stay
│       Settings says why; the HUD too when Labs › Failure notices is on
├── A newer choice during a swap -> the swap's load is canceled and the new one
│   waits for it to exit, so two models never load at once
├── Another preparation running (a download or Enable's check) -> refused
│   without canceling it
├── Press while a capture records -> swallowed with no state change
│   └── macOS and Windows: the capture still finishes normally
├── Press while a dictation transcribes -> ignored
└── hex model switch -> the same owner path from a terminal; busy while
    recording or while accepted dictation jobs are pending
```

A choice Hex can't switch to is refused before anything loads: Apple Speech or
an unsupported language (`KeyboardModelChoice::validate`), a missing import
that would be the way back, a current model that couldn't be saved as the
other choice (Apple Speech), or the selection already running (a no-op, with
no reload). The failure notice uses the interface's translations and no sound
plays. Checks: `a_plan_moves_to_the_other_model_and_back`,
`the_same_model_is_a_no_op`, `an_invalid_choice_and_a_lab_that_is_off_are_refused`,
`a_current_model_that_cannot_run_refuses_the_switch`, and
`a_current_model_that_could_not_be_the_other_choice_refuses_the_switch` in
[transcription/other_model.rs](../../src/transcription/other_model.rs);
`a_newer_choice_waits_for_the_swap_it_supersedes` and
`a_switch_never_cancels_another_preparation` in
[linux/app.rs](../../src/linux/app.rs);
`a_model_switch_swap_saves_both_selections` in
[app_settings/persistence/tests.rs](../../src/app_settings/persistence/tests.rs);
`a_switch_press_never_strands_a_capture` in
[suppression/tests.rs](../../src/suppression/tests.rs) (macOS);
`the_model_switch_key_never_ends_a_modifier_only_capture` in
[windows/input.rs](../../src/windows/input.rs) (cross-compiled only).
Proof limits: no physical shortcut press on any OS, and no model switched while
a real capture records.

### Second Dictation Shortcut (Labs, every OS)

Another optional dictation shortcut, for a keyboard whose main shortcut key is
out of reach, such as a Globe/Fn key on a laptop and a spare key on an external
keyboard. While Labs › Second dictation shortcut is on
(`labs.second_dictation_shortcut`, off by default; issue 627), General shows
its recorder under Shortcut, unbound until recorded and clearable:

```ts
Labs > Second dictation shortcut > recorder    // dictate.second-dictation
├── Unbound by default -> nothing registered, grabbed, or reserved
│   └── Record one -> registered only while the lab is on
│       ├── macOS: its own shortcut machine beside dictation's (recognition::Hotkeys)
│       ├── Windows: the hook's own trigger, owning its captures
│       └── Linux: an X11 grab, or a portal entry "Second dictation shortcut"
│           └── the desktop may grant a different key; Settings shows it
├── Windows and Linux -> a binding needs a key; a keyless one never runs there
├── Hold / double-tap lock / Toggle -> as the dictation shortcut
│   ├── The shortcut that started a capture owns it: dictation, Dictate
│   │   without processing, and Terminal paste neither finish it nor
│   │   count toward its double tap              // DictationFlavour::Second
│   └── Own flavour -> processed and pasted exactly like dictation
│       (modes, History kind Dictation, last dictation updated)
├── Clear (trash) -> unbound again; the lab off -> inactive and unregistered
└── Paste Last -> only from the main shortcut
```

Checks: `second_dictation_shortcut_owns_the_capture_it_starts` (Linux reducer),
`second_dictation_is_registered_only_while_its_lab_is_on` (Linux listener
options), `the_second_dictation_shortcut_needs_its_lab_and_its_own_keys`
(settings), and the Windows `the_second_dictation_flavour_owns_its_capture`
(cross-compiled only). Proof limits: no physical shortcut press on any OS, no
real Wayland grant or X11 grab run, and no Windows hook run.

### Paste Last Picker (Labs, macOS)

Labs › Paste Last picker (`labs.paste_last_picker`; macOS, Dev-audience and off
by default) opts the existing rebindable Paste Last shortcut, menu row and
`hex paste-last` into mixed output. No new binding or preference row. A stable
build never lists, accepts, or runs it, and `DisableLabs` holds it off. With it
off, Paste Last pastes the newest dictation exactly as before; Windows and
Linux are unchanged. The gate, `crate::labs::paste_last_picker()`, is where the
work starts: the picker and its gesture, History's unified list and the rows it
reads, and the cancel path's word writer. The listener reads it on every pass,
so switching it on or off applies at once, without a restart; off drops the
picker (closing one that is open) and the writer. Check:
`toggling_the_lab_after_start_changes_what_holding_paste_last_does` in
[recognition/paste_picker.rs](../../src/recognition/paste_picker.rs).

```ts
Tap, Paste Last menu, or hex paste-last → newest ready, noncancelled dictation or marked annotation
Hold 200 ms on the Mac event tap → recent items, without taking focus
├── Rows are read from the press, so the picker fades in as the hold passes: the
│   newest 16 first, then up to 300 read after it opens, the selection kept on its
│   item (each capture is a manifest read, so the deep list never delays opening)
├── The rail shows eight rows and scrolls through the rest: wheel, trackpad, and
│   ↑/↓ (the selection scrolls into view); only rows in view are built, so only
│   their pictures load. With ⌥⇧ still held a mouse wheel turns sideways (macOS
│   turns it before Rune sees it), and the rail turns it back (paste_picker/wheel.rs)
├── Works while an Annotate capture or a meeting records: neither stops, and the
│   capture records none of the picker's clicks, scrolls, or keys (nor inks them)
├── Centred on the display under the pointer; stays open once the keys come up
├── Rows down a rail (a capture's picture or a dictation's mark, first words, kind · age)
│   beside the selected row's preview: a capture's first keyframe (else its contact
│   sheet) over its words, or a dictation's whole text; then app · length · model
├── Initially select what tap would paste; with only Cancelled rows select nothing
├── Show all History → open the searchable archive, not a paste
├── Click a row → select it; click the selected row (so a double click on any row),
│   or Paste → recheck that item and paste it once into the original field
├── ↑/↓, Tab, or Paste Last's key again (with or without ⌥⇧) → move; its repeats do nothing
├── Return or keypad Enter → paste the selected item into the original field
├── Copy → a dictation's text, or a capture as Annotate copies it, on the clipboard; closes
├── Open in Editor, or a click on a capture's picture → close, and open the capture as
│   History's Open in Editor does (its movie to trim, else its picture); not a paste
└── Escape, a click outside the card, another key, or changed focus → close without touching the clipboard
```

Check: `a_tap_pastes_and_a_hold_opens_a_picker_that_stays_until_escape`,
`a_click_selects_a_second_pastes_and_a_capture_opens_in_its_editor`,
`the_deep_list_replaces_the_first_rows_and_keeps_the_selection_on_its_item` and
`an_open_picker_keeps_its_clicks_scrolls_and_keys_out_of_a_capture` in
[paste/browse.rs](../../src/paste/browse.rs);
`the_first_rows_open_and_the_deep_list_reaches_far_back` in
[paste/recent.rs](../../src/paste/recent.rs); the rail's wheel, Shift-turned
wheel, click, and key-reveal tests in
[rune_ui/paste_picker/tests.rs](../../src/rune_ui/paste_picker/tests.rs);
`paste_last_taps_and_holds_while_annotate_records` in
[recognition/paste_picker.rs](../../src/recognition/paste_picker.rs) and
`the_paste_picker_works_over_annotate_and_meetings` in
[recognition.rs](../../src/recognition.rs). Not run on a real Mac: a physical
wheel with ⌥⇧ held over the panel, and ⌥⇧V over a live capture or meeting. Scenes: `mac-paste-picker` (a
capture selected) and `mac-paste-picker-dictation`, on fixture rows and drawn
pictures. Not yet run natively: a real capture's picture loading from its
bundle, Copy, and Open in Editor from the picker.

With it on, the Mac History puts dictations, annotations, screenshots and
screen recordings in one list. All types is the default. Search works inside the
selected type and beyond the picker's rows. Capture files keep their
editor, copy, reveal, drag and Trash actions. Clear dictation history affects
the dictation owner only. A shared-library bundle can be visible without
being eligible for global paste; that needs the Hex writer's ready receipt.

```ts
Physical cancel of an intentional shortcut dictation → stop at the key timestamp, no tail
├── Already-spoken samples → installed local detector + local model → nonempty words only
│   └── Retention permits it → Dictation · Cancelled (no recording or output)
└── Off, no speech, missing detector/model, or Clear during inference → no saved result
CLI cancel, discard, system cancel, quit → no recovery
```

[Isolated Mac proof](../../tests/fixtures/paste-picker/one-history.sh): synthesize a
phrase to a file, send the hold and Escape decisions and device chunks through
the audio owner, run Silero and Parakeet, then press the type menu and search
in the real Rune window rendered offscreen. It uses neither a microphone nor
a pasteboard. This is not a native event-tap or receiving-app replay.

Rows are ordered by completion time for this picker; a paste does not
promote its item. Secure Input and invocations without usable release or
overlay support take the immediate path. If Hex can't identify the original
external field, it refuses. Multiline text in a target requiring simulated
typing is refused rather than sending a Return. Global paste does not invoke
Annotate's explicit Paste, Send or Undo.

The [mixed selection check](../../src/paste/recent.rs) opens a temporary
History file and a shared capture folder. The first row and the tap select the
same ready item; a newer incomplete folder does not hide it. An unmarked
bundle is never taken as Hex output. Removing a selected bundle makes its ID
unavailable, rather than silently pasting the next item. Failed insertion
recovery in this projection has one RAM slot, cleared with History and never
written to the file. The Mac output worker now uses this slot for unretained
output when it has a History owner. With no History owner, the existing
listener-local fallback still works. These checks don't drive a global key.

The [ownership tests](../../src/paste/capture/tests.rs) run the capture
transaction without WindowServer. The [private-board Rune test](../../src/rune_ui/paste_picker/proof.rs)
requires a GUI login and an explicit `--ignored` run. A separate disposable
macOS GUI run used virtual hardware input, the actual listener and a second
[AppKit receiver](../../tests/fixtures/paste-picker/Receiver.m). It received
the newest capture as PNG then summary, the clicked older dictation, and the
original URL on ordinary ⌘V. Escape left the pasteboard change count alone.
Changing fields or copying after the PNG stopped the summary. TextEdit's
RTF conversion sheet can legitimately cause such a partial paste; no retry.
This does not establish delivery in arbitrary apps or native Secure Input.

A paste that fails (another app changed the clipboard while Hex saved it, or a
format couldn't be read) still makes that dictation Paste Last's, unless its
job was cancelled: the words aren't lost, and the failure still reports as
before. History keeps only pasted output, so it gets no entry. Cancelled,
printed, empty, and failed-transcription dictations never become Paste Last's,
and neither does Voice Action output. A failed processing stage is not a failed
dictation: mode processing is best-effort, keeps its input, and the job still
pastes.

```ts
Dictation finishes                                // dictate.paste-last
├── Paste or copy succeeds -> It is Paste Last's
├── Paste or copy fails, job not cancelled -> The processed text is still
│   Paste Last's, and the failure reports as before
├── Cancelled, printed, empty, or failed transcription -> Paste Last unchanged
└── Voice Action -> Never becomes Paste Last
```

Checks: `a_failed_paste_keeps_the_dictation_for_paste_last` in
[parakeet.rs](../../src/parakeet.rs) (macOS, with a fake paster) and
[linux/dictation.rs](../../src/linux/dictation.rs) (Linux, with a refusing
paste). Windows cross-compiles only; its paste is
[windows/dictation.rs](../../src/windows/dictation.rs)'s own `WindowsPaster`.
Issue [#1437](https://github.com/anomalyco/hex/issues/1437).

Paste last dictation's own shortcut has no runtime filter beside dictation's,
so one saved on the dictation shortcut's chord is cleared (logged) when
settings load or save.

### Windows Paste Target

A Windows dictation sends Ctrl+V to whichever window is in front. The desktop
and the taskbars belong to Explorer and take no paste, so a chord sent there is
lost with no error. Before sending it, the listener reads the foreground
window, its class, its process, and the keyboard-focused child, and logs one
line per paste (`Windows paste target`, with the process stem and class; never
the words). The desktop and taskbar classes (`Progman`, `WorkerW`,
`Shell_TrayWnd`, `Shell_SecondaryTrayWnd`) and the taskbar's hidden-icons
overflow flyout (`TopLevelWindowForOverflowXamlIsland`) owned by `explorer`
count as the shell; an Explorer window that is not one of them
(`CabinetWClass`) pastes as usual, and a desktop rename box (`Edit`) still
takes the paste.

```ts
Windows paste                                     // dictate.windows-paste-target
├── Capture starts -> The window in front is remembered, with its process
├── Target is an app -> Ctrl+V goes there
│   └── Windows rejects the chord (SendInput accepts fewer events: an
│       elevated window, or security software such as 360 Total Security
│       blocking Hex's simulated input, #2975) -> the job fails with the error
│       tone, the transcript stays on the clipboard (no restore), and the HUD
│       notice says to press Ctrl+V and names both likely causes. Like the
│       macOS refused-paste notice, it shows even with Labs › Failure notices
│       off; the sent/total counts go to the log only. A YOLO Return rejected
│       the same way fails with a short "Windows blocked Hex's Return key"
├── Target is the shell
│   ├── The remembered window is still its process's, alive, visible, not
│   │   minimized, not Hex's, not the shell
│   │   -> Bring it forward, poll GetForegroundWindow 10 ms up to 200 ms
│   │      (Windows may refuse; the log's `returned` field says if it arrived)
│   └── Still the shell -> No chord; the plain transcript stays on the
│       clipboard with the usual history/cloud exclusion, the job reports
│       "copied" (never "pasted"), and History and Paste Last still keep it
└── Tray Paste Last -> The tracker skips the desktop, taskbars, and the
    taskbar's overflow flyout, so it never brings one forward; the listener
    applies the same rule per paste
```

The fallback keeps the marking a default paste has: the transcript is left out
of Windows clipboard history (Win+V) and cloud sync (#851) unless Labs › Keep
dictation on clipboard or Copy dictation only is on, which writes it as an
ordinary entry. It is the plain transcript, without the continuation's join.

As a known gap, a copied dictation currently looks and sounds the same as a
paste: the HUD plays the same done state, the done tone plays, and no notice
appears. The visible difference is the `copied` phase in `live.ndjson`, the
Activity line (`Dictation copied to the clipboard`), and the words left on the
clipboard. Returning to the capture window is best effort: Windows can refuse
`SetForegroundWindow`, and the paste line's `returned` field shows whether it
arrived. The onboarding practice treats a copied dictation as a finished one,
so its step completes even when its field couldn't receive the text.

Checks: `the_desktop_and_taskbars_take_no_paste`,
`no_foreground_window_takes_no_paste`,
`the_taskbar_overflow_flyout_takes_no_paste`,
`a_desktop_rename_box_still_takes_a_paste`,
`explorer_windows_that_are_not_the_shell_still_take_a_paste`, and
`another_process_using_a_shell_class_is_not_the_shell` in
[paste_target.rs](../../src/dictation/paste_target.rs), and
`a_copied_dictation_completes_the_practice_like_a_paste` in
[practice.rs](../../src/rune_ui/practice.rs). The blocked-paste notice:
`a_refused_paste_is_shown_with_failure_notices_off` in
[live_text.rs](../../src/rune_ui/live_text.rs),
`known_microphone_failures_get_an_actionable_explanation` in [activity.rs](../../src/desktop/activity.rs), and
`the_blocked_windows_paste_notice_has_every_language` in
[i18n.rs](../../src/desktop/i18n.rs). Proof limits: the classification
and the practice mapping are unit-tested only; the foreground read, the return
attempt, and the copy fallback have not run on a real Windows PC.

### Copy Recent Dictation (Labs, macOS)

Paste Last Dictation reaches only the newest dictation. With Labs › Copy
recent dictations on (`labs.recent_dictations`, off by default, issue 877):

```ts
Menu bar > Copy Recent Dictation (under Paste Last Dictation)  // dictate.copy-recent
├── Menu opens -> History read once: five newest entries within retention,
│   newest first, no printed or empty ones (as Paste Last skips them)
│   └── One line each: whitespace collapsed, cut to 48 characters with "…"
├── Click one -> Its full final text on the clipboard; nothing is pasted
└── Toggle off, History Off, or nothing to list -> Item hidden, History unread
```

Details and checks in [labs.md](labs.md).

### Dictate from menu bar (Labs, macOS)

When the shortcut does not reach Hex (another app took the keys, a remote
desktop or full-screen app swallowed them, or a hand is on the trackpad),
there is still a mouse path. With Labs › Dictate from menu bar on
(`labs.dictation_menu`, off by default, Shortcuts group, issue 3143):

```ts
Menu bar > Start Dictation (first action, under the meeting rows)  // dictate.menu
├── Menu opens -> Row shown; titled Stop Dictation while a dictation records
│   (the runtime's last published state, from the listener's event log)
├── Click -> The listener's own toggle, as `hex dictation toggle`: a start
│   records into the app in front (the status menu never activates Hex),
│   with the same sounds, HUD, and processing; the shortcut can finish it
├── Hex waiting for setup, or the listener stopped -> Row dimmed
└── Toggle off -> Row hidden, nothing read, the menu is as before
```

Checks: `the_dictation_row_reads_start_or_stop` and
`the_menu_reads_upcoming_then_meetings_then_actions_then_the_app`
(`macos_rune/status_item.rs`, macOS only), and
`the_dictation_menu_is_a_macos_shortcuts_lab_off_by_default` (`labs.rs`).
Proof limits: the native menu was not opened on a Mac.

### Return to app (Labs, macOS)

A dictation pastes into whichever app is frontmost when its transcript is
ready. With Labs › Return to app on (`labs.return_to_app`, off by default):

```ts
Dictation shortcut, Caps Lock, or `hex dictation start` starts
  -> The frontmost app's pid is recorded (never Hex's own)
Paste job -> Carries it through inference and processing        // dictate.return-to-app
├── Same app in front -> Paste as usual
├── Another app in front -> Activate it, poll 10 ms up to 500 ms,
│   settle 50 ms, then paste
└── Gone or not confirmed -> Nothing pasted; the job fails and its text
    becomes Paste last dictation's unless the job was cancelled
```

Details and checks in [labs.md](labs.md).

### YOLO Mode (Labs, every OS)

With Labs › YOLO mode on (`labs.yolo_mode`, off by
default), even a one-word shortcut dictation sends itself:

```ts
Shortcut dictation (hold, lock, or Toggle)            // dictate.yolo-mode
├── Discarded tap, silence, cancellation, or no final text -> No paste or Return
├── Only in matches the captured app (none chosen = every app) -> Paste final text
│   ├── Insertion failed -> No Return
│   -> Wait until 500 ms after submission and 100 ms after the paste (macOS)
│   │   // the dictation finishes when its text lands; the output worker
│   │   // waits for Return without blocking
│   ├── No Escape since submission -> Press Return; History records Send
│   ├── Escape after the release (macOS) -> No Return; History records Dictation
│   ├── Another app in front by then (macOS) -> No Return; History records Dictation
│   └── A new dictation, paste, or cancel first (macOS) -> No Return;
│       History records Dictation
└── Another app -> Paste as usual, without Return
Never: Dictate without processing, `hex dictation`, the local API,
printing stops, Live typing, meetings, captures, Paste last dictation
Copy dictation only on -> YOLO mode still pastes and sends in its apps
```

Details and checks in [labs.md](labs.md).

### Skip Long Pauses (Labs, Linux and Windows)

A dictation transcribed as a whole clip (no stream on this model or device,
or the fallback after a failed or late stream) sends every second of silence
through the model. With Labs › Skip long pauses on (`labs.skip_pauses`, off
by default, issue 899):

```ts
Whole-clip run starts -> labs::skip_pauses()        // dictate.skip-pauses
├── Off -> The clip, untouched (as before)
├── On -> Each pause at the noise floor keeps its first 2.5 s and last 0.3 s,
│   a trailing pause its first 2.5 s; shorter pauses pass whole (the stream's PauseCap)
├── Nothing heard above the floor -> The clip, untouched (#841)
└── Job deadline, History duration, silence discard -> The full clip
```

Details and checks in [labs.md](labs.md).

### Voice Isolation (Labs, macOS)

With Labs › Voice isolation on (`labs.voice_isolation`, off by default),
dictation's microphone opens through Apple's voice processing instead of
cpal's raw input stream, so macOS Control Center's Mic Mode can offer Voice
Isolation for Hex. The voice-processed microphone stays open while idle, as
the raw warm one does (unless Release microphone while idle is on), so
ducking applies while Hex is listening, not only during a dictation. An
engine configuration change reopens it through voice processing again; a
real voice-processing failure (an exception or refused graph, the wrong
device, a stream that stalls or fails, or more than three reconfigurations
in 30 s) switches that resolved microphone to normal capture until the lab
is toggled or the microphone changes:

```ts
Dictation stream opens -> labs::voice_isolation()
├── Off -> cpal's raw input stream, exactly as before
├── On -> AVAudioEngine's input node with setVoiceProcessingEnabled(true)
│   ├── Voice processing starts -> channel-0 float tap carries CaptureInstant::from_mach_ticks
│   └── It fails -> log, then the same cpal open as Off, remembered for
│       this resolved microphone until the lab is toggled or it changes
├── Engine configuration change (after start, engine stopped) -> reopens
│   through voice processing again; more than three in 30 s -> normal capture
└── Gate changes while idle -> the stream reopens on the other path;
    during a capture -> waits until nothing records
Never: meetings, Annotate captures, the level meter, the local API's host
audio, open_named_input, or another OS
```

Not verified on hardware: Control Center's Mic Mode offering Voice Isolation
for Hex, the tap's latency against the 200 ms release tail, and a meeting
sharing the microphone while the voice-processed stream is open. Details and
checks in [labs.md](labs.md).

**Fixed November 3, 2026 (issue 1194):** a clip longer than the model's
window (Cohere's 35 s) is transcribed in chunks, and a chunk that was only
silence (a locked dictation left waiting before the words) went to the model
anyway; Cohere invented long repeating text for it, pasted before the real
sentence. Each chunk of such a clip now goes through the speech detector
first and is skipped when it hears no speech; without the detector every
chunk still runs. Clips that fit the window are unchanged. Check:
`a_long_clip_skips_only_chunks_the_detector_hears_no_speech_in` in
[gguf_session.rs](../../src/transcription/gguf_session.rs) (detector verdict
overridden; not run with Cohere on real audio).

**Fixed November 13, 2026 (issue 1770):** Whisper was handed whole clips, so
its own long-form loop also decoded a near-silent remainder (a 70 ms tail
zero-padded to 30 s) and invented text: the Turkish
"İzlediğiniz için teşekkür ederim.", "Altyazı M.K." (once truncated to
"Altyazı M."), or "abone ol" repeated.

Whisper large-v3 and large-v3-turbo do the same in Russian, appending
"Продолжение следует..." ("to be continued") or a subtitle community's credit:
"Субтитры сделал DimaTorzok", "Субтитры делал DimaTorzok",
"Субтитры создавались сообществом Amara.org", "Редактор субтитров А.Семкин
Корректор А.Егорова", or "Редактор субтитров А.Синецкая
Корректор А.Егорова". Those join the trailing-credit list
([subtitle_credits.rs](../../src/transcription/subtitle_credits.rs), checks
`a_russian_continues_credit_is_removed`,
`a_russian_subtitle_credit_is_removed`, and
`russian_credits_later_in_the_speech_are_kept`). Not run with Whisper on real
Russian audio.

A Whisper clip now chunks at Whisper's own 30-second window, each window
passes the same detector gate as Cohere's, and a Whisper clip drops the audio
outside its detected speech plus 500 ms before transcription (`whisper_audio`
in [gguf_session.rs](../../src/transcription/gguf_session.rs)). Long Whisper
dictations in every language now go through Hex's own 30 s chunking — each
window cut at the quietest 100 ms of its last 5 s and decoded independently —
instead of Whisper's long-form loop; not measured on long continuous speech.
Another model, and a detector that is unavailable, keep every sample, as
before. A clip the detector hears no speech in is left unchanged by the trim,
though a silent Whisper clip over 30 s now has each window gated and can
return empty text. Checks: `whisper_chunks_at_its_thirty_second_window` in
[models.rs](../../src/transcription/models.rs),
`a_whisper_clip_is_trimmed_to_its_speech_plus_a_margin`,
`a_whisper_clip_is_trimmed_and_padded_to_a_chunks_minimum`, and
`a_trimmed_chunks_times_stay_on_the_clips_timeline` (trim, padding, and the
`chunk_offset_ms` helper the timed path uses; the end-to-end timed run needs a
model and is not run) in
[gguf_session.rs](../../src/transcription/gguf_session.rs), and
`a_margin_around_the_speech_clamps_to_the_clip` and
`detected_segments_bound_the_speech_inside_the_clip` in
[speech_detector.rs](../../src/transcription/speech_detector.rs). Not run with
Whisper on real Turkish audio. Known limits: a credit Whisper puts mid-chunk,
followed by more speech, is still kept; a quiet first or last word the detector
misses by more than 500 ms is cut from Whisper runs; meeting and word-time
chunks keep their existing preparation.

### Vocabulary Quality Checks

`hex benchmark-transcription` accepts a scoring vocabulary and expected terms,
and reports recall, excess vocabulary occurrences and WER by corpus group, plus
overall latency. Its companion scorer also reports per-group latency.
The [fixture guide](../../tests/fixtures/vocabulary/README.md) describes
the synthetic set, public guard download, and ignored private manifest path.
This is offline evaluation coverage, not a shipped vocabulary feature or proof
of recognition quality on a microphone. Metric checks live in
`transcription::benchmark::tests`; inference results belong in the research report.

### Hold And Short Taps

```ts
Ordinary hold                            // lock activation is mapped below
  ├── Hold -> Speak -> Release -> Finish          // dictate.hold
  ├── Release before 300 ms -> Discard            // dictate.short-tap
  ├── Early unrelated shortcut/click -> Discard   // not intentional dictation
  │   └── Includes another app's global shortcut  // dictate.hidden-chord
  │       (Spaceman's Option-1) -> Seen at HID -> Discard, no double-tap lock
  ├── Modifier-only hold + any key, at any time -> Discard  // dictate.held-chord
  │   (key reaches the app; locked and toggle captures keep recording)
  │   ├── Hold through other keys, a key at or after 1 s ->
  │   │   Nothing: the capture goes on, the key reaches the app,
  │   │   and the release still finishes it                // dictate.held-chord-lab
  │   └── Return or keypad Enter past 300 ms -> Nothing: the capture goes on,
  │       Return reaches the app                          // dictate.held-return
  ├── Escape while held past 300 ms -> Cancel, cancel tone; the tap keeps
  │   Escape from the app                                 // dictate.held-escape
  │   └── Before 300 ms -> Nothing: Option-Escape reaches the app, logged
  └── Modifier-only hold past 300 ms -> One unassigned key press  // dictate.chord-breaker
      -> Other apps' modifier-tap hotkeys see a chord, not a tap

Ordinary shortcut -> No recording mute/pause or idle-sleep prevention
Intentional recording -> No automatic duration limit
```

Source: `handle_hotkey_action` in [recognition.rs](../../src/recognition.rs).
Checks in [suppression/tests.rs](../../src/suppression/tests.rs):
`callback_timestamps_preserve_nanoseconds_and_short_tap_discard`,
`callback_press_reaches_intentional_hold_on_the_audio_clock`.
These cover constructed callback/reducer timing, not physical event delivery.

A chord discard logs its cause to `process.log` (`dictation press discarded as
a chord`, or `dictation press dropped` when HID evidence overtook the press)
with the key code, the milliseconds after the press, and for HID evidence the
raw timestamp, how it was read, and its arrival delay. The `discarded` event in
`live.ndjson` carries the same cause as `reason`: `key`, `hid-key`, `mouse`, or
`extra-modifier`. Short taps have no `reason`.

With Labs › Hold through other keys on (macOS and Windows), a
modifier-only Hold press stops taking keys as a chord a second or more after
it started: at or after `HOLD_THROUGH_KEYS_AFTER` (1 s, counted from the
press)
a key goes to the app in front and the capture keeps recording, and its
release still finishes with the usual tail, even while that key is still
down (`dictate.held-chord-lab`). Inside the first second nothing changes, and
neither do Toggle, a hands-free lock, shortcuts with a key, meetings, or the
local API. Off, every chord is discarded exactly as above. macOS reads the
gate in `DictationHotkey` ([suppression/hotkey.rs](../../src/suppression/hotkey.rs))
as each chord key arrives; its clicks are unchanged, since the 300 ms hold
threshold already ignores them. Windows reads the same second in its keyboard
hook from the press's tick count, and a key or mouse button joining a long
hold neither marks the capture dirty nor cancels it
([windows/input/hold_through.rs](../../src/windows/input/hold_through.rs)).
Checks: `hold_through_keys_keeps_a_long_hold_through_a_joining_key` in
[suppression/tests.rs](../../src/suppression/tests.rs);
`a_long_hold_keeps_recording_through_a_joining_key_or_button` and
`toggle_and_a_wrapping_tick_count_keep_the_second` in
[windows/input/hold_through.rs](../../src/windows/input/hold_through.rs).
Neither was observed on a real keyboard yet; the Windows tests need Windows
and run in Check Windows.

**Fixed October 22, 2026:** a global shortcut registered with Carbon (Spaceman's
Option-1 to Option-0 workspace keys, for example) consumes its key before the
session taps, so Hex saw only the Option press and release. Holding Option past
300 ms while switching workspaces recorded and pasted whatever the microphone
heard, and two quick switches could double-tap lock. A listen-only HID tap now
reports key presses as chord evidence only; session events still own key state,
and Escape and Hex's own shortcuts are excluded. Evidence that overtakes its
press still prevents the capture. Command-Tab likewise swallows Tab's release,
which caused the routine `resynchronized stale input tracking` warnings, now
logged with `key_codes`. Until October 26 an Option press within 100 ms of
Command-Tab was silently ignored; the press now resynchronizes itself
(`recover.shortcut-press` in [recovery](recovery.md)). Checks:
`hid_evidence_discards_a_chord_hidden_by_a_global_shortcut`,
`hidden_chords_in_quick_succession_never_double_tap_lock`,
`hid_evidence_that_overtakes_its_press_prevents_the_capture`. Observed with
listen-only session and HID taps on Kit's Studio: Spaceman's Option-1/2/3
reached HID but never the session. The installed fix has no physical-keyboard
run yet.

**Fixed November 13, 2026 (t1561):** the held-chord rule above also threw
away a dictation when Return was pressed during it (the log showed `cause="hid-key"
key_code=36`, 0.8 s and 21.7 s into holds), and Escape never cancelled a Hold
capture because Hold mode had no cancel at all since #795, so nothing was even
logged. Return and keypad Enter past the hold threshold now leave the capture
running; inside 300 ms they are still Option-Return, a chord. Escape while the
shortcut is still held past 300 ms cancels (`dictate.held-escape`) and the
session tap keeps it from the app; a hands-free Hold capture still never takes
Escape (#786), and any Escape a recording machine ignores logs `Escape
ignored while recording` with its reason (`before the hold threshold`, `a
hands-free capture in Hold mode has no cancel`, or the cancel shortcut being
another key). Checks: `return_after_the_hold_threshold_keeps_a_held_capture`,
`escape_cancels_a_held_capture_after_the_hold_threshold`, and
`escape_ends_a_held_capture_only_after_the_hold_threshold` in
[suppression/tests.rs](../../src/suppression/tests.rs), and
`escape_cancels_a_locked_extra_that_records` in
[recognition.rs](../../src/recognition.rs) (constructed events; no
physical-keyboard run).

**Fixed October 30, 2026 (issue 485):** on GNOME Wayland, releasing Ctrl
before Space (or both at once) can leave the GlobalShortcuts portal without a
`Deactivated`, so a Hold capture kept recording until the shortcut was pressed
and released again. Linux now treats a press that arrives while the shortcut
is still held as a key repeat only within 1 s of the previous press; a later
press is new and finishes the Hold capture whose release was lost, and that
press's own repeats and release start nothing. Hex never infers a release from
silence or a timeout. Checks:
`a_hold_whose_release_never_arrives_finishes_on_the_next_new_press` and
`a_balanced_release_finishes_a_repeating_hold` in
[linux/input.rs](../../src/linux/input.rs) (constructed inputs; not run on
GNOME).

**Fixed October 31, 2026 (issue 733):** an X11 paste waited, with no bound,
until the X server reported no modifiers held. XWayland's modifier state goes
stale while a Wayland window has focus and only a later key event clears it,
so a finished dictation sat in Transcribing for about a minute. The paste now
waits for held modifiers only while one of Hex's shortcuts is down (a newer
capture owns them); otherwise it waits at most 2 s, logs that modifiers still
read as held, and pastes. Checks:
`stale_modifiers_without_a_held_shortcut_stop_holding_the_paste` and
`accepted_output_waits_through_another_capture` in
[linux/paste.rs](../../src/linux/paste.rs) (constructed state; not run on a
desktop).

**Added November 3, 2026 (issue 1111):** on GNOME Wayland the previous
clipboard never came back after a paste, because Mutter offers neither
ext-data-control nor wlr-data-control. Labs › Restore clipboard on GNOME
(`gnome-clipboard-restore`, off by default, Linux) now snapshots, checks, and
restores it through XWayland's CLIPBOARD selection, which Mutter bridges to
Wayland apps both ways. It applies only on a Wayland session without
data-control and only while this user's Xwayland process already runs with
`DISPLAY` set, so Hex never starts XWayland; the generation and
still-holds-the-paste rules are unchanged. While it is off there, Settings ›
Output shows a note pointing to it. Checks:
`xwayland_restores_only_by_opt_in_without_data_control`,
`xwayland_is_looked_for_only_when_it_could_be_used`, and
`xwayland_counts_only_this_users_process` in
[linux/clipboard.rs](../../src/linux/clipboard.rs);
`gnome_desktops_point_to_the_clipboard_lab_until_it_is_on` (constructed state;
not run on GNOME).

### Live Typing (Labs, Linux Wayland)

```ts
Labs › Live typing on (labs.live_typing, off by default, Wayland only)  // labs.live-typing
Capture becomes intentional (hold threshold, or the Toggle press)
  -> Takes a dictation::live_text::TypingDemand, then Begin: get_input_method(seat)
  -> The stream opens afterwards, so the engine sees the demand and publishes partials
  -> Each stable + tentative change -> The newest preedit is sent (older ones coalesce), underlined in the focused field
  -> Escape, a short tap, silence, a lost microphone, a failed job, or the listener quitting -> Cancel: clear, destroy
Release -> Process the final text -> Finish
  ├── Active text input and one line within 4000 bytes -> The owner claims the commit first,
  │     then clear preedit, commit_string, destroy -> inserted, clipboard untouched
  ├── A caller that gives up first -> abandoned; owner only clears (up to 250 ms), then LinuxPaster.paste
  ├── No decision in 350 ms and the owner already claimed -> wait up to 750 ms and do not paste
  └── CPU engine or non-streaming model -> No words while speaking; the final text still commits here
```

The input method exists from that intentional start until Finish or Cancel,
which includes post-release processing; a short tap or chord that never
becomes intentional creates none. It does not need a stream: a CPU engine or
a model that cannot stream shows no provisional words, but the finished text
still goes in through the input method instead of the clipboard. Hex's own
first-run practice field on Linux is an ordinary focused field, so it takes
the preedit and the final commit too while Live typing is on. A newer
capture's Begin takes over from an older job, whose Finish then returns false
and pastes. `zwp_input_method_manager_v2` is a wlroots-family protocol (Sway,
Hyprland, and other wlroots compositors); KWin and Mutter do not offer it, so
KDE and GNOME paste through the RemoteDesktop portal or `wtype` instead. A
compositor with another input method (fcitx, ibus) reports `unavailable` and
Live typing stays inert.

History, last dictation, tones, and Output are unchanged: a committed
dictation counts as pasted. Live text off does **not** disable Live typing:
the capture takes its own `TypingDemand` at that same intentional start
before the stream opens, which the engine sees and the plate does not. The
plate itself is decided once when the stream opens, so toggling Labs › Live
text mid-capture changes nothing. On X11 or with the toggle off, nothing
starts and the capture behaves exactly as before.

The commit claim is one shared atomic state: the owner changes Pending →
Committing before it queues any commit request, and a waiting caller changes
Pending → Abandoned when it gives up. Only one can win. If the caller wins,
it waits up to 250 ms for the owner's clear; after that it pastes anyway, so
a wedged compositor can leave a preedit visible until it tears the input
method down. After an abandoned Finish, Live typing starts no new captures
and pastes instead until Hex restarts; a session that had already begun
still finishes and cancels. A residual protocol race remains: a `done` event can arrive
after `dispatch_pending` and before `commit(serial)`, so a commit can use a
serial one behind; the affected preedit or commit is then ignored by the
compositor. A commit ignored for a stale serial has already returned
“inserted”, so that dictation is lost rather than pasted (wlroots does not
enforce the serial today). Checks (unit tests only):
`provisional_words_become_one_preedit_line`,
`a_preedit_stops_at_a_character_boundary`,
`only_one_line_text_within_the_limit_commits_through_the_input_method`,
`the_cursor_sits_after_the_preedit`,
`done_events_number_the_commit_serial_and_apply_activation`,
`the_owner_wins_the_commit_before_queueing_it`,
`a_waiting_caller_wins_abandonment_before_the_owner_claims`,
`a_started_session_cancels_when_dropped`,
`a_session_that_never_started_sends_nothing`,
`finishing_a_session_never_sends_cancel`,
`only_the_newest_preedit_waits_and_it_wakes_once`,
`a_full_control_queue_stops_new_sessions_but_not_old_ones`, and
`a_stopped_owner_still_finishes_and_cancels_a_session_that_began` in
[linux/live_typing.rs](../../src/linux/live_typing.rs);
`a_typing_demand_feeds_the_engine_without_wanting_the_plate` in
[dictation/live_text.rs](../../src/dictation/live_text.rs); and
`the_plate_follows_the_decision_made_when_the_stream_opened` in
[dictation.rs](../../src/dictation.rs). **Not verified on
a real compositor**: no GTK/Qt field or Sway/Hyprland run; KWin and Mutter
fall back to paste by design.

**Fixed November 3, 2026 (issue 1158):** on Linux with PipeWire, Hex's
microphone stream (held open while the microphone is kept ready) was named
by the ALSA plugin after the binary, with spaces and varying by packaging,
so audio idle inhibitors couldn't be told to ignore it and the screen never
locked. Every ALSA stream Hex opens now carries `application.name` and
`node.name` `hex` (`PIPEWIRE_ALSA`, set at startup beside
`state.restore-target`). Check: `streams_carry_a_stable_name_without_spaces`
in [linux/input/route.rs](../../src/linux/input/route.rs) (property string
only; not run against PipeWire or an inhibitor).

**Fixed November 4, 2026 (issue 1309):** on Linux (PipeWire), about a second
of speech or background audio from before the press was transcribed. The
press was placed at the end of the newest microphone chunk, and ALSA's default
period can be most of a second, so the 450 ms pre-roll counted from there.
Hex now asks for a 20 ms period (falling back to the device default), places
presses and releases on the stream clock (`StreamClock` in
[linux/dictation.rs](../../src/linux/dictation.rs)), and keeps exactly the
pre-roll before the press, dropping earlier audio from chunks still to arrive
(`DictationCapture::start_at_press`). The hold threshold counts from the
press, and a replaced or reopened stream starts its clock over; a press
before its first chunk records from that chunk. Checks:
`a_press_inside_a_large_chunk_keeps_exactly_the_pre_roll` and
`a_press_ahead_of_large_chunks_measures_the_hold_from_the_press` in
[dictation.rs](../../src/dictation.rs),
`a_press_between_large_chunks_is_placed_on_the_stream_clock` and
`a_reopened_stream_carries_no_old_clock` in linux/dictation.rs (constructed
chunks; not run against PipeWire or a physical microphone).

**Changed November 4, 2026 (issue 1309 follow-up):** with "While dictating"
set to Mute or Pause media, the pre-roll came from before the mute took
effect and picked up whatever was playing. On every OS, those hotkey captures
now keep no pre-roll (`dictation::hotkey_pre_roll`); Do nothing keeps 450 ms
(Duck kept it until issue 1468, below). There is no separate setting. Check:
`suppressing_audio_while_dictating_keeps_no_pre_roll` in
[dictation.rs](../../src/dictation.rs) (constructed audio; not run on a
device).

**Changed November 7, 2026 (issue 1468):** with "While dictating" set to
Lower audio, lowering ramped over a full second after the 300 ms hold
threshold, and the 450 ms pre-roll came from before the lower took effect, so
the start of every dictation stayed loud. Lowering now reaches its target in
about 120 ms (`LOWER` in
[audio/output_ducking.rs](../../src/audio/output_ducking.rs)), Duck keeps no
pre-roll like Mute and Pause media, and restoring still eases back over one
second. Checks:
`ducking_preserves_balance_silence_and_restores` and
`lowering_finishes_at_its_own_duration_while_restoring_is_still_ramping` in
audio/output_ducking.rs, and
`suppressing_audio_while_dictating_keeps_no_pre_roll` in
[dictation.rs](../../src/dictation.rs) (constructed audio; not run on a device
or physical output).

**Added November 9, 2026 (Labs › Only on speakers):** with the lab on
(`labs.speakers_only`), "While dictating" applies only while the default
output is speakers. The route is read once per recording or screen capture on
the recording environment's worker thread (macOS) or the audio-control worker
(Linux and Windows), and with headphones the session holds no audio effect at
all (no mute, lower, or media pause); dictation still prevents idle sleep and
screen captures never do. On macOS an overlapping session that shares an
already-held effect reuses the first session's decision. Speakers and anything
unclassified count as speakers, and with the lab off nothing changes and the
output is never read.
Screen-capture sessions go through the same guard: macOS's `begin_capture`
uses the recording environment, and Linux and Windows' capture host uses the
same audio suppressor as dictation. On macOS
[audio/output_route.rs](../../src/audio/output_route.rs) reads the default
output's CoreAudio transport (Bluetooth and Bluetooth LE are headphones), a
built-in device's output-scope data source (`hdpn` when the jack is in use),
and its UID (`BuiltInHeadphoneOutputDevice`). Linux reads `pactl
get-default-sink` and `pactl -f json list sinks`: headphones or a headset in
the default sink's active port (`analog-output-headphones`, `[Out] Headset`)
or its `device.form_factor`, and a Bluetooth sink (`device.api` `bluez5`) is
headphones unless it says speaker. Windows reads the default output's WASAPI
form factor through cpal: headphones, headset, earpiece, and handset are
headphones. Limits: Bluetooth speakers read as headphones on macOS and on
Linux unless PipeWire names them speakers, an external USB headphone DAC
reads as speakers, a Linux session with only `wpctl` and no `pactl` reads
unknown (so "While dictating" applies), and the pre-roll still follows the
setting rather than the route. Checks:
`bluetooth_outputs_are_headphones`,
`a_built_in_output_on_its_headphone_jack_is_headphones`,
`apples_wired_headphone_device_is_headphones`,
`everything_else_is_speakers`,
`an_analog_sink_is_headphones_only_on_a_headphone_port`,
`a_headset_port_is_headphones`,
`bluetooth_sinks_are_headphones_unless_they_say_speakers`,
`a_sink_the_sound_server_does_not_name_is_unknown`,
`a_non_string_property_does_not_hide_the_others`, and
`cpal_headphone_types_are_headphones` in audio/output_route.rs;
`speakers_only_is_its_own_bit_and_off_by_default` in
[labs.rs](../../src/labs.rs). Not yet observed on a real Mac or a real Linux
or Windows desktop with headphones.

**Fixed November 2, 2026 (issue 978):** a Windows paste refused to run when
the clipboard held only a format Hex can't snapshot (an app's private
format), failing every dictation with "the current clipboard format cannot be
preserved safely". The transcript now pastes anyway; that clipboard just isn't
restored afterwards, and `process.log` says why. Check:
`an_unreadable_clipboard_still_pastes_and_restores_nothing` in
[windows/paste.rs](../../src/windows/paste.rs) (constructed state; not run on
a Windows PC).

**Changed November 13, 2026:** a Linux paste dropped the whole restore when any
one format of the previous clipboard could not be read, which on KDE is common:
an image on the clipboard also advertises `image/jxl` and `image/heic`, and one
of them timing out left the transcript there. Formats are now read text and
`image/png` first under the shared 1 s deadline, a format that fails or is over
the remaining 32 MiB cap is skipped (an INFO line says how many came back and
names the first eight skipped), and the rest still come back in the offer's
original order. Formats are not read at all once the deadline has passed.
Nothing is restored only when no format could be read or the clipboard's owner
changed while it was being read; X11 compares the owner window, Wayland the
selection offer. Each failed X11 conversion now starts the next target on a
fresh requestor window, so an abandoned INCR transfer cannot feed its chunks to
the wrong MIME. Checks:
`an_unreadable_format_is_skipped_and_the_rest_keep_the_offer_order`,
`a_clipboard_with_no_readable_format_is_an_error`,
`an_offer_with_no_formats_is_empty`,
`formats_after_the_deadline_are_skipped_without_a_read`,
`text_and_png_are_read_first_and_offered_back_in_offer_order`, and
`a_format_over_the_remaining_cap_is_skipped_and_an_empty_one_is_kept` in
[linux/clipboard.rs](../../src/linux/clipboard.rs) (fake reads; the
owner-change and fresh-window guards are not covered by tests, and this was not
run on KDE).

**Changed October 22, 2026:** Kit holds Option a little past 300 ms before
pressing the digit, which 2.3.0 and the Swift app both ignored after the
threshold. Any non-modifier key pressed while a modifier-only shortcut is still
held now discards the capture, with no transcription or paste. Keyed shortcuts
keep the 300 ms rule. Check:
`held_modifier_only_shortcut_plus_any_key_discards_after_the_hold_threshold`.

**Changed October 27, 2026 (chord breaker):** a bare-modifier shortcut is not
consumed, so other apps saw an Option dictation as an Option tap on release. A
Raycast hotkey on an Option tap activated Slack on every dictation, switching
Kit out of a fullscreen Space before the paste. Tap detectors (Raycast,
Karabiner's `to_if_alone`, AutoHotkey's Start-menu mask) cancel a tap when any
key goes down while the modifier is held. Once Hex owns a modifier-only press
it now posts one press of key code 0x44 under the modifiers held at that
moment, once per press and only while exactly the shortcut's modifiers are
still physically down (any other modifier already breaks the tap):

```ts
Hold past 300 ms (Hold mode, or a held second tap) -> Chord breaker
Toggle start press, 40 ms after the press          -> Chord breaker
  (the start tone's chord grace: an extra modifier pressed with it,
   as for ⌥⇧S, discards the press first; a toggle tap is too short
   to wait out the 300 ms hold)
Press that finishes a lock                         -> Chord breaker at once
Short tap, chord discard, double-tap lock taps     -> Nothing (still a tap)
Press during voice-delimited dictation             -> Nothing (starts nothing)
Keyed shortcuts (consumed), Globe/Fn (system tap)  -> Nothing
```

The breaker never reaches the focused app:

```ts
Posted at HID with Hex's marker
  ├── HID taps, session taps            -> See a key: tap cancelled
  ├── NSEvent global monitors           -> See a key: tap cancelled
  ├── Hex's HID tap and its key tap     -> Marker: not a key, chord, or HID evidence
  └── Hex's annotated-session key tap   -> Dropped
      -> The focused app never gets it, so it never beeps (a non-text
         view, or any text view with ⌘ held, beeps at an unhandled key)
```

0x44 is a hole in the virtual key codes (between keypad `*` and `+`): no
keyboard sends it, it has no system action, and of the 264 layouts macOS ships
only Unicode Hex Input maps it (to U+0000, never with Option alone). Source:
`DictationHotkey::break_chord` and `event_callback` in
[suppression.rs](../../src/suppression.rs), `post_chord_breaker` in
[keyboard.rs](../../src/keyboard.rs), called from the listener loop once no
input is pending. Checks:
`a_held_modifier_only_shortcut_breaks_the_chord_once_after_the_hold_threshold`,
`short_taps_chords_and_other_bindings_never_break_the_chord`,
`locked_and_toggle_captures_break_the_chord_only_for_presses_hex_owns`,
`marked_chord_breaker_never_reaches_the_shortcut_machines_or_the_app`.

Observed October 27, 2026 on a macOS 27.0.1 VM (`macvm`), with a stand-in for
Hex (the same marked HID post, dropped by a head-inserted annotated-session
default tap) rather than Hex itself: an Option hold reached a test app as an
unhandled `keyDown` that beeped in a plain view when the breaker passed
through; when dropped, the app received nothing, while an Option-tap detector
on a HID tap, a session tap, and an NSEvent global monitor each saw the key and
cancelled its tap. Without the breaker all three fired. Unproven: Raycast
itself (its binary uses both event taps and a global monitor), a detector on
an annotated-session tap placed after Hex's (it never sees the key), and a
physical keyboard. If Hex's key tap is briefly disabled by a timeout, the
breaker reaches the app.

### Shortcut Mode

```ts
General > Shortcut mode (under Shortcut)               // dictate.shortcut-mode
  -> Names the choice; opens the Shortcut mode modal
  Hold or double-tap (default) -> Hold, plus double-tap to lock
  Hold                         -> Hold only
  Tap                          -> Toggle, below
  Double-tap                   -> Double-tap only; needs a key binding, or a
                                  shortcut without a key (one or more
                                  modifiers) with Labs › Double-tap Option,
                                  Command, or Globe (labs.double_tap_modifiers,
                                  macOS, off by default)
Tap
  Press -> Start (pre-roll as usual) -> Release keeps recording
  -> Fresh shortcut press -> Finish (with the release tail)
  -> Cancel shortcut (Escape by default) -> Cancelled, see Toggle Cancel below
  // Shortcut chords during the first 300 ms still discard
  macOS and Linux, Labs › Tap or hold on (labs.tap_or_hold, off by default, #711, #1144):
  ├── Release 300 ms or more after the press -> Finish (with the release tail)
  ├── Sooner -> Keeps recording, as above
  └── Linux: key repeats keep the first press's time; the dictation shortcut
      and Dictate without processing alike; hex dictation commands unchanged
  Linux: release never arrives (Hyprland Lua bind, Alt up before Z)
  ├── Press 1 s or more after the last press -> Finish
  └── Sooner -> Ignored as a key repeat (KWin repeats held shortcuts)
```

The one choice is stored in the three settings it replaced
(`shortcut_mode`, `double_tap_lock`, `double_tap_only`); of their eight
combinations only four behave differently, and `Trigger::of` in
[shortcut_mode.rs](../../src/rune_ui/shortcut_mode.rs) folds the rest onto
them (`redundant_and_invalid_combinations_fold_away`). `hex settings` still
sets each one. Linux with only `hex` commands shows no row: the commands
ignore it.

Tap (`toggle`) reuses the lock state on every platform: each press behaves as the
second tap of a double-tap. Persisted as `shortcut_mode` (`hold`/`toggle`) in
each platform's settings; files without it load as Hold. Checks:
`toggle_mode_starts_on_a_press_and_finishes_on_the_next` and
`toggle_mode_escape_leaves_a_locked_capture_recording` in
[suppression.rs](../../src/suppression.rs) (macOS reducer), the same names in
[windows/input.rs](../../src/windows/input.rs), and
`toggle_mode_starts_on_a_tap_and_finishes_on_the_next`,
`a_capture_that_would_lock_finishes_when_the_desktop_drops_its_release`, and
`a_repeating_held_press_never_finishes_the_capture` in
[linux/input.rs](../../src/linux/input.rs), whose one state machine serves X11
grabs, Wayland portal shortcuts, and the `hex dictation` commands alike. The
dropped release was observed on 2026-10-28 on Hyprland 0.56.2 with
xdg-desktop-portal-hyprland 1.4.1: uinput Alt+Z sent no `Deactivated` when Alt
came up first (the fix itself has not been run there yet). Only
the Windows build was compiled and tested locally (2026-10-19); macOS relies on
CI. The Linux state machine and X11 grab tests ran on 2026-10-22 (the grabs on
an isolated Xwayland display). No physical keyboard check yet.

A hands-free capture (Toggle, or a Hold one locked by the double-tap) can also
end on its own words: Labs › Stop phrase listens to the capture's live partials
and finishes it through this same state machine when they end with its phrase,
as that shortcut's next press would. A held Hold capture is untouched, and
details are in [labs.md](labs.md).

```ts
General > Shortcut mode                               // dictate.shortcut-explainer
  -> Modal: the four choices, each its name and one line beside the
     shortcut's keycaps (one per key, pressing together) and two lanes (key
     above, recording below) on a chart-recorder tape: a still pen at the
     right, the tape scrolling left without end and fading out at its left
     edge; opening it ends a shortcut recording and closes the model picker
  ├── The current choice has a focus-coloured border
  ├── Double-tap with a shortcut that has no key -> Dimmed, takes no focus
  │   or press, says "Needs a shortcut with a key, like ⌥Space", unless
  │   Labs › Double-tap Option, Command, or Globe is on (macOS)
  ├── Long chord -> The panel widens (up to the window) so each option's
  │   lanes keep at least 64 pt beside the keycaps
  ├── Pick an option (click, Space) -> Saves the choice
  ├── Tab -> each available option, Done; focus stays inside
  ├── Done, Return, Escape, or a press outside -> Closes; focus returns to
  │   the row
  ├── Change pane, menu bar, or `hex window show` -> Closes
  └── Reduce Motion -> One whole take, still, no wakes; turned off while
      open, the tape starts again when the window regains focus
```

The lanes are Rune shapes drawn at their laid-out width and redrawn from the
window's poll clock while the modal is open (`src/rune_ui/explainer.rs`).
Checks: `the_shortcut_mode_row_names_the_choice`,
`shortcut_mode_opens_from_its_row_and_keeps_focus_inside`,
`each_option_picks_its_trigger`,
`the_explainer_loops_on_the_poll_clock`,
`reduce_motion_shows_the_finished_explainer_without_waking`,
`the_explainer_restarts_when_reduce_motion_turns_off`,
`a_long_chord_widens_shortcut_mode` (five keys),
`shortcut_mode_draws_a_keycap_per_key_and_lines_up_the_lanes`, and
`the_explainer_picker_and_shortcut_recording_never_share_the_window` in
[tests/panes.rs](../../src/rune_ui/tests/panes.rs), the tape's own
`nothing_draws_past_the_pen`, `the_tape_scrolls_without_steps`,
`the_still_frame_shows_a_whole_take`, `narrow_lanes_draw_nothing` and
`the_past_leaves_the_tape` in `explainer.rs`, plus the `shortcut-mode`
(Option, Double-tap unavailable), `shortcut-mode-key` (Option-Space,
Double-tap chosen), and `shortcut-mode-chord` (Ctrl+Alt+Space) goldens
(frozen at 1.8 s into the tape). The animation itself has been seen only in
headless frames, not on a real window.

On Linux, `hex dictation start` and `stop` bypass every Shortcut mode: start records unless something already records, stop
finishes, and `toggle` does whichever applies. Bound to a key's press and
release they give hold-to-dictate; a shortcut press still finishes a capture a
command started.

The short-tap threshold belongs to ordinary hold activation. Voice-delimited
and explicit programmatic capture have different intentional-start rules.

### Lock, With Or Without Hold

```ts
Shortcut mode = Hold or double-tap or Double-tap     // dictate.lock
  Hold -> Ordinary hold path remains available
  Tap -> Tap
    ├── Second press AND release <300 ms after first release -> LOCKED
    └── Slow second release -> No lock

Shortcut mode = Double-tap                           // dictate.double-tap-only
  Requires a key binding AND locking enabled, or a shortcut without a key
  with Labs › Double-tap Option, Command, or Globe on (macOS)
  Single press/hold -> No capture                     // disables hold, not a toggle
  Same two qualifying complete taps -> LOCKED         // same lock, not a third mode

LOCKED -> Speak hands-free -> Fresh shortcut press -> Finish
       -> Escape -> Nothing: it reaches the app (#786); logged as ignored
       -> Missed key release -> Neutral keyboard repairs tracking -> Still LOCKED
```

Checks in [suppression/tests.rs](../../src/suppression/tests.rs):
`callback_double_tap_locks_for_modifier_and_key_bindings`,
`callback_hold_and_double_tap_boundaries_are_milliseconds`,
`second_tap_finishes_as_press_and_hold_when_double_tap_cannot_lock`,
`double_tap_only_waits_for_two_complete_key_chord_taps`,
`double_tap_only_with_the_lab_starts_from_a_lone_modifier`,
`double_tap_only_with_the_lab_still_discards_a_lone_modifier_chord`,
`double_tap_only_with_the_lab_does_not_take_a_held_first_press_as_a_tap`,
`double_tap_only_with_the_lab_discards_a_different_modifier_between_taps`,
`double_tap_only_with_the_lab_locks_a_keyless_control_option_chord`,
`double_tap_only_with_the_lab_locks_a_both_options_chord`,
`double_tap_only_with_the_lab_discards_the_other_option_side_between_taps`,
`without_the_lab_double_tap_only_stays_off_for_a_lone_modifier`,
`locked_dictation_finishes_after_a_missing_key_release`.
These cover gesture decisions, not hardware keyboard-layout or remapping equivalence.

### Warm And Cold Capture

```ts
Keep ready -> Press shortcut                          // dictate.boundaries
  -> Include up to 450 ms of available pre-roll
     └── "While dictating" mutes, pauses, or lowers -> No pre-roll (it predates it)
  -> Linux: press and release placed on the stream clock (newest chunk's end
     plus the time since it arrived), so large chunks add no pre-press audio
  -> Delayed handling still uses original event boundaries
  -> Release keeps a silence-aware tail; sustained trailing speech can grow it

Release or locked finishing press                     // dictate.release-tail
  -> Hold threshold judged on the physical release alone
  -> Base tail: 200 ms (POST_RELEASE_TAIL)
     ├── Already quiet for 60+ ms -> Credit complete pre-release quiet frames,
     │   keeping max(40 ms, 200 ms - quiet time) after release
     │   └── All frames through that end must arrive and still be quiet
     ├── Active/ambiguous energy, renewed sound, missing audio -> Keep base tail
     └── Stream stalls/fails -> Finish within tail + 100 ms with what arrived
  -> The live stream is capped at release + 40 ms when the finish begins
     (limit_stream_to): any longer tail, or a wait for the stop tone to pass, is fed
     to the stream as the finished clip's remainder, never as live audio
  -> Not short taps, voice controls, programmatic stop, or meetings
  -> Linux and Windows wait the same tail; Linux ends at the release it observes
     (an X11 key release, a portal Deactivated, or `hex dictation stop`)
  -> A press inside the tail starts after the old clip finishes, with its own pre-roll

Release that will transcribe                          // dictate.stop-tone
  -> Stop tone and mute/pause/sleep restore at the release, while the tail is
     still captured; a muted output (macOS, Linux) unmutes first, then the tone
     ├── Short tap or chord -> No stop tone; the start tone is retracted
     ├── Clip later near-silent or without speech -> Tone already played;
     │   discard quietly, nothing pasted, no error tone or note; the log has
     │   the measured level and peak against the thresholds
     └── Escape after the release -> The clip still transcribes and pastes;
         a YOLO send skips its Return (macOS)
  -> macOS: the audio owner announces it before draining the tail; HUD
     Transcribing and submission still follow the tail
  -> Paused media resumes without delaying the tone
  -> Voice controls (no tail) -> Tone when the clip is submitted, as before
  -> The silence gate ignores the tail, so a tone the microphone hears there
     never makes a silent clip transcribe

Release when idle -> Press shortcut                   // dictate.cold-microphone
  -> Open microphone asynchronously, no pre-roll
     ├── Release before readiness -> Discard
     ├── Stream fails before the hold threshold -> Reopen for the same press
     ├── macOS: stream fails after the threshold -> Keep what arrived; copy,
     │   never paste                       // recover.interrupted-dictation
     └── Ready while held or locked -> Capture
  -> Capture idle -> Microphone can close             // accepted jobs do not keep it open
     └── Labs › Keep mic open after dictating -> Keep it open for the
         chosen window (30 s, 1/3/5/30 min), then close; a press inside it
         takes the warm path above with its pre-roll (labs.md)

Person away, warm microphone                          // dictate.warm-away; macOS
  -> Display asleep, session locked, or Mac going to sleep releases it like
     Release when idle; back on wake or unlock
  -> Launch reads the current display and lock state, so Hex starts released
     when it launches asleep or locked
  -> Ignores Labs › Keep mic open after dictating's window (up to 30 min): the
     idle microphone closes at once
  -> Back, or the setting switched off by hand -> a plain open; a press while
     it opens becomes a pending capture
  -> A press before the stream is back stays cold: wall-clock edge, no
     pre-roll, tone once it opens, so it never anchors to a closed
     timeline's zero instant
  -> Checks: `a_press_stays_cold_until_the_warm_microphone_is_back`,
     `a_warm_microphone_releases_while_away_and_keeps_a_press_during_its_reopen`,
     `an_away_release_bypasses_the_labs_linger_window`
```

Source: `DictationCapture` in [dictation.rs](../../src/dictation.rs); checks:
`delayed_press_reconstructs_audio_from_the_original_boundary`,
`delayed_release_removes_audio_captured_after_the_physical_release`,
`capture_continues_past_sixty_seconds_until_explicitly_finished`,
`release_tail_keeps_audio_through_the_tail_and_no_further`,
`short_tap_discards_on_its_physical_release_despite_the_tail`,
`resampled_clips_keep_the_last_word_through_a_delayed_release` (44.1/48 kHz,
streamed and not, with the tail). These cover sample-buffer/timestamp logic, not
a microphone recording. The physical release stays exact; the 200 ms tail is an
explicit extension of the trim boundary. The opt-in `release_boundary_harness`
([dictation/tail_tests.rs](../../src/dictation/tail_tests.rs); `HEX_TAIL_MODEL`,
`HEX_TAIL_WAVS`) and `evaluate_dictation_corpus`
([dictation/corpus_tests.rs](../../src/dictation/corpus_tests.rs);
[`scripts/dictation-corpus.sh`](../../scripts/dictation-corpus.sh),
`HEX_DICTATION_CORPUS_DIR`) replay recordings through the capture timeline at
release offsets (`-300 ms` to `+200 ms`) and onset offsets (`-300 ms` to
`+100 ms`). On 2026-10-15, before the tail, across 102 clips (70 real voice
recordings, 20 macOS `say` clips, and 12 ElevenLabs `eleven_v4` clips) with
Unified English, clips matched the release to the sample; releasing at
`0 ms`..`+200 ms` kept the final word on 10/10 real clips (`-50 ms`: 9/10;
`-100 ms`: 7/10; `-150 ms`: 4/10; `-200 ms`: 2/10). Warm 450 ms pre-roll kept the
initial word even when speech began `-300 ms` before press, whereas cold 0 ms
pre-roll lost initial syllables when speech preceded readiness by `150–300 ms`.
The since-removed pause chunking on or off, and 1 versus default decoder
threads, gave identical tail results. The harnesses now apply the tail; they have not been re-run with it. The
tail also keeps any key-up or click sound made at release; no filtering is applied.
The owner in [dictation/audio.rs](../../src/dictation/audio.rs) has
`cold_capture_restart_rejects_late_open_results_and_closes_after_finish` and
`pending_open_uses_physical_press_for_intentional_threshold`: controlled opening
and ownership transitions, not physical device startup latency. It also has
`a_warm_microphone_releases_while_away_and_keeps_a_press_during_its_reopen`:
with the setting off, macOS releases the warm microphone while the display
sleeps, the session is locked, or the Mac sleeps
([audio/system_idle.rs](../../src/audio/system_idle.rs), NSWorkspace, the
distributed screen-lock notifications, and the display and lock state read at
launch), and a press during the reopen is kept as a pending capture instead of
being refused as a failed stream. The away release bypasses Labs › Keep mic
open after dictating's window (`an_away_release_bypasses_the_labs_linger_window`),
and switching the setting off by hand also opens with a plain request, so a
press during that reopen becomes a pending capture too. The setting and
`hex status` keep reporting the persisted value. Tail checks there
drive the owner with a fake stream: `release_waits_for_its_tail_and_keeps_no_later_audio`,
`a_press_inside_the_tail_starts_its_own_capture_after_the_old_one_finishes`,
`a_stalled_or_failed_stream_bounds_the_tail_wait`, and
`escape_and_short_taps_finish_without_waiting_for_a_tail`. The macOS coordinator
blocks on the tail, so HUD Transcribing and submission follow the release by up
to 200 ms (300 ms on a stalled stream). The stop tone no longer does: the audio
owner's `Finish` ends the recording environment through
`end_recording_environment_then` and plays the tone from the environment worker
once a muted output is restored (at once with paused media), then drains the
tail; `finish_dictation` plays the tone itself only for tail-free finishes. This
macOS change compiles and passes Clippy on hailmary (2026-10-22); physical tone
timing and the unmute-then-tone order on a Mac audio device remain unverified.
Linux and Windows play the stop tone at the release too. On Linux this used
to follow the tail too: on 2026-10-22, an isolated service on apollo (ALSA
Loopback microphone and speaker, `hex dictation stop`) measured the stop tone
requested 203 ms after the release was handled before the fix and within the same
loop pass after it (about 40 ms after the CLI mark, mostly process start), with
the tail still collected for 203 ms afterwards; the output was already open, so
no device reopen was involved. Checks: `a_release_finishes_its_stream_with_the_complete_clip`
(a release that transcribes is announced before its tail),
`escape_and_short_taps_cancel_the_stream_and_submit_nothing` (a short tap is
silent), `restoring_without_a_mute_runs_its_callback_first`, and
`the_stop_tone_in_the_tail_does_not_make_silence_transcribe`. The mute ordering
(unmute, then tone) is checked by reading the code, not on a muted device, and a
physical F12 release has not been recorded.

**Silence-aware release:** the existing frame-energy tracker distinguishes quiet
from merely not meeting its speech threshold. Once at least 60 ms before key-up
is confirmed quiet, complete quiet frames subtract from the 200 ms base tail,
with a 40 ms minimum. Every frame through the shortened endpoint must also be
quiet and already classified, including resampler delay. A quiet consonant above
the noise floor, renewed speech, a captured stop tone, invalid samples, or missing
audio prevents an early finish. Padded stream gaps are not silence evidence.
The speech-path extension below remains unchanged. The live stream stops at the
shortest possible tail while this is decided; the finished clip supplies any
remainder.

Automated checks use synthetic audio at 8, 16, 44.1, and 48 kHz, low-SNR endings,
resumed speech, stream limits, missing frames, and bounded history.
`release_tail_latency_budget` checks at least 120 ms saved on its already-quiet
16 kHz cases. These are sample-timeline measurements; end-to-end release-to-paste
latency and real-microphone consonant preservation are not established by them.

**Growing tail, November 3, 2026 (issue 1101):** stopping while still saying
the last word cut it partway, and the model guessed another word. The 200 ms
tail remains the speech-path minimum: when sustained speech (100 ms of 20 ms frames 12 dB
over the noise floor, syllable gaps up to 40 ms) runs into its end, capture
continues until 160 ms of quiet or 600 ms after the release
(`DictationCapture::release_tail`, `MAX_RELEASE_TAIL`). A key click is too
short to count. The stop tone may be: speech then also has to be heard once
the current set's stop sound (`feedback::stop_tone_length`) plus 60 ms has
passed, so a release followed only by the tone waits until then and keeps
200 ms. The release event stays exact. The macOS audio owner and the Linux
and Windows loops (`ReleaseWait`) wait at most the base tail plus 100 ms, or
700 ms once speech grows it; a lost microphone finishes with what arrived.

**The tail's wait can outlast the base tail** (a 428 ms Classic stop sound
plus 160 ms of speech after it), so every finish caps the live stream at the
release plus `POST_RELEASE_TAIL` when it begins (`limit_stream_to`): audio
captured during the wait is trimmed from the clip unless the tail grows to
keep it, and either way `finish_stream` feeds the remainder of the finished
clip. Audio that arrived before the finish began can still sit past the
clip's trimmed end; `MAX_OVERFED_SAMPLES` (250 ms) tolerates that late
release. Check: `a_long_release_tail_never_feeds_the_stream_past_the_clip`.
Escape, short taps, voice controls, programmatic stops, and meetings still
get no tail. Other checks in dictation.rs:
`a_word_said_through_the_release_keeps_the_tail_open_until_it_ends`,
`a_release_after_the_speech_keeps_the_base_tail_without_waiting_longer`,
`speech_that_carries_on_stops_the_tail_at_its_cap`, and
`the_stop_tone_or_a_key_click_never_grows_the_tail` (synthetic tones through
the capture timeline at 16 kHz). Not measured on a microphone or a real
speaker playing the tone.

### Streaming Finish

```ts
Model advertises streaming, GPU device             // dictate.streaming
  // Metal on macOS, Vulkan on Linux and x64 Windows
  Load or switch model -> Probe a one-second silent stream (also prewarms the stream graph)
       ├── Succeeds -> Stream shortcut captures
       └── Fails, CPU device, Apple Speech, or HEX_STREAMING=0 -> Whole-clip path only
  Geometry, from the model's own GGUF menus (frames of 80 ms)          // dictate.streaming-geometry
       ├── Default -> the largest left, chunk, and right context; Unified English 70/13/13
       │             is 5.6 s left, 1.04 s chunk, 1.04 s right (2.08 s of lookahead)
       ├── Labs + labs.faster_live_text -> the largest chunk from 2 to 7 frames and the
       │             largest right up to 7; Unified English 70/7/7 is 0.56/0.56 s (1.12 s)
       ├── HEX_STREAM_CHUNK_MS + HEX_STREAM_RIGHT_MS -> those milliseconds for benchmarks
       │   ├── A chunk alone also sets right; a right alone keeps the model's default chunk
       │   └── The model's menu rejects them -> warn, then stream with the default geometry
       └── A change re-probes on the next idle tick or after the current stream, with no restart
  Shortcut capture passes the hold threshold (Toggle on Windows and Linux: on press)
    -> Open one live stream; feed the 16 kHz backlog, then every 160 ms
       // same audio as the final clip, pre-roll included; never blocks capture
       └── Unified English with no live words to show (Live text, Stop phrase,
           or a board asking for them) -> No stream; short clips (<10 s) decode whole
           after release (source=offline), while long clips pre-encode completed
           pause-separated chunks offline during capture and decode only the tail at
           release (source=chunked)  // #1933
  Release -> Collect the release tail (40–200 ms when already quiet; up to 600 ms during speech)
    -> Finish with the complete clip
    -> Feed any unfed remainder
    -> The finish caps the stream at release + 40 ms when it begins
       // audio captured while the tail decides is trimmed unless the tail grows
    -> Unified English: feed 400 ms of silence, as the whole clip gets (every OS)
    -> Finalize -> Final text
       ├── Stream failed, produced no text, or was fed > 250 ms past the clip
       │   -> Transcribe the whole clip offline (source=fallback)
       ├── ≥ 300 ms of speech it heard > 400 ms before the text (1.2 s for a
       │   buffered Parakeet stream, which also refuses speech starting 1.5 s
       │   or more before the text once 100 ms is detected more than 400 ms
       │   before it), outside the pre-roll, the start tone, and (macOS) audio
       │   from before Hex's output suppression took effect (#2338)
       │   -> Transcribe the whole clip offline (source=fallback)  // lost opening
       ├── ≥ 300 ms of speech the stream heard lies > 400 ms past its text's end
       │   -> Transcribe the whole clip offline (source=fallback)   // #1101
       ├── The raw decode carries two different <ll-RR> language tags
       │   -> Transcribe the whole clip offline (source=fallback)   // language switch
       ├── Unified English: the text has no closing sentence mark
       │   -> Transcribe the whole clip offline (source=fallback)   // #1933
       ├── No final text within 1.5 s -> Abort the stream -> Whole clip
       └── Model switched during the capture -> Stream closed -> Whole clip
  Short tap, chord discard -> Drop the stream
  Microphone stream failure -> Its audio so far becomes a copy-only dictation  // recovery.md#keep-an-interrupted-dictation
    └── A timeline gap over 250 ms still drops the capture  // recovery.md#reopen-with-fresh-audio
  Voice-delimited and programmatic captures (macOS) -> Whole clip after release
  Nothing is pasted or reaches the focused app until the final text exists
  Labs + labs.live_text -> After each feed the stream publishes its text   // dictate.live-text
  ├── Stable (committed) and tentative text, per capture; a new capture starts empty
  ├── One click-through line just past the HUD, on the HUD's screen
  │   ├── macOS: beside the plate the HUD placed (under the menu bar, over the Dock,
  │   │   in the menu bar, out of the notch), on the pointer's screen
  │   ├── Linux, Windows: past the plate `rune_hud` draws, on the HUD's display
  │   ├── HUD hidden -> In the HUD's place at the top
  │   ├── Appears with the first words, already drawn; prewarmed, so macOS never
  │   │   reveals the last dictation's words for a frame (Linux, Windows: unverified)
  │   ├── Grows with the words to 552 pt; the newest stay in view, "…" cutting the start
  │   └── Tentative words, when the model has any, are dimmed after the stable ones
  ├── Release, short tap, or a lost microphone -> The recording ends -> Hidden
  ├── Provisional: never pasted, copied, or kept (the final text replaces it)
  ├── A failed or interrupted stream clears the text while the capture goes on
  ├── process.log: `partials` on "finished live stream"; per change at debug (no words)
  └── No stream (the model doesn't stream, or it runs on a device that can't,
      such as a CPU) -> process.log names the reason once per capture, and the
      Labs card names the catalog's streaming models (Linux: or says Speech
      engine is set to CPU)
  Labs + labs.live_typing (Linux Wayland) -> The same text is the focused field's preedit  // labs.live-typing
  ├── Begin at the intentional start, before the stream opens; destroyed at Finish or Cancel, so another input method keeps the seat
  ├── Non-streaming model -> No words while speaking, but the final text still commits through the input method
  ├── Finish -> The owner wins the commit claim, clears the preedit, commits the processed text, no clipboard
  ├── Caller gives up first (350 ms) -> Owner only clears (up to 250 ms), then Paste
  └── Owner already claimed the commit -> Wait up to 750 ms; never paste over it
  Picker -> "Streams" tag on catalog models whose artifact streams   // setup.model-card
  Picker -> The saved language's Recommended/Fastest/Most accurate cards first  // setup.model-routing
  ├── el: Cohere; tr, ms, fil, fa, mk, ar, ja, fi, da: Whisper turbo first
  ├── auto, yue, ko: no SenseVoice; mt: Parakeet v3 only (Whisper fails Maltese)
  ├── en: Underdog Bark 3.0 Pro and Clean (Parakeet v3 fine-tunes; Clean
  │   drops filler words) follow without a badge
  ├── zh: Qwen3-ASR 0.6B Recommended, SenseVoice Small Fastest, and Qwen3-ASR
  │   1.7B Most accurate (2.2 GB, 7.14% CER on FLEURS Mandarin test; both
  │   Qwen3-ASR models omit a forced Chinese language tag when Chinese is
  │   selected so Mandarin-English code-switching keeps English tokens intact)
  ├── ar: QwenCleo-ASR 1.7B (Qwen3-ASR 1.7B fine-tune for Egyptian Arabic and
  │   Arabic/English code-switching; Arabic only, 2.2 GB; its 19.85% WER is
  │   the author's own test) follows without a badge
  ├── he: ivrit.ai Whisper large-v3-turbo Recommended (Hebrew only, always with
  │   the `he` hint; 18.45% WER on FLEURS Hebrew test against stock turbo's
  │   29.69%, Hex's run), then Whisper turbo for Vocabulary (#752)
  ├── ru: GigaAM v3 Recommended (ai-sage's e2e RNN-T, Russian only, 274 MB, no
  │   hint; 5.37% WER on FLEURS Russian test against Parakeet v3's 6.52% and
  │   Whisper turbo's 5.36%, Hex's run), then Whisper turbo for Vocabulary (#952)
  ├── no: NB-Whisper Medium Recommended (National Library of Norway, Norwegian
  │   only, always with the `no` hint, 539 MB; 6.68% WER on FLEURS Norwegian
  │   test against Whisper turbo's 8.94%, Hex's run), then Whisper turbo for
  │   Vocabulary (#1150)
  ├── sv: KB-Whisper Medium Recommended (National Library of Sweden, Swedish
  │   only, always with the `sv` hint, 539 MB; 6.6% WER on FLEURS Swedish
  │   test, the model card's figure for its default checkpoint and not Hex's
  │   run), then Parakeet v3 as Fastest and Whisper turbo for Vocabulary
  │   (#1991)
  ├── en, fr, de, es, pt, it, ja: Granite Speech 5.0 (IBM's TurboCTC, 506 MB,
  │   no hint, also offered under Auto) follows without a badge: on FLEURS
  │   test it trailed Parakeet Unified/v3 in every European language and tied
  │   Whisper turbo in Japanese (5.04% CER against 5.02%), Hex's run (#1252)
  ├── Orukeet: Oruk AI's Parakeet v3 fine-tune (740 MB, no hint, also offered
  │   under Auto) follows without a badge; 1.86% WER on LibriSpeech test-clean
  │   from transcribe.cpp's published conversion benchmark, with its FLEURS
  │   figures in Details
  ├── Fluid Speech Pro: FluidVoice's Parakeet v3 retrain (742 MB, no hint, also
  │   offered under Auto) follows without a badge; its card publishes no
  │   LibriSpeech figure, so it carries no single rate, and its FLEURS figures
  │   are in Details
  └── Every other available model follows without a badge, selectable and
      deletable; never auto-switched or auto-downloaded (setup.language-select)
```

Source: [transcription/engine.rs](../../src/transcription/engine.rs) (one thread
owns the model on every OS; streams, finishes, offline runs, and macOS model
loads and switches share its FIFO because a live stream holds the model's
compute lease), `probe_stream` and `with_stream` in
[transcription/gguf_session.rs](../../src/transcription/gguf_session.rs), the stream entry points in
[transcription/local_transcriber.rs](../../src/transcription/local_transcriber.rs) and
[parakeet.rs](../../src/parakeet.rs), and `begin_stream` in
[dictation.rs](../../src/dictation.rs): the capture owns its stream, feeds it as
audio arrives, cancels it with the recording, and hands it to the finished clip.
macOS streams hotkey captures from the audio owner in
[dictation/audio.rs](../../src/dictation/audio.rs); `DictationWorker::transcribe`
hands the clip to the engine when it is submitted, so its stream finishes before
a later capture opens one, and the job then waits for its text in order. Linux
([linux/dictation.rs](../../src/linux/dictation.rs)) and Windows
([windows/dictation.rs](../../src/windows/dictation.rs)) drive the same engine
from their capture loops. Parakeet buffers with its largest context menu
(Unified English: 5.6 s left, 1.04 s chunk, 1.04 s right), its most accurate and
least compute-intensive setting. Labs › Faster live text (`labs.faster_live_text`,
off by default) asks for a shorter tuple chosen from the model's own GGUF menu
(`stt.parakeet.encoder.att_chunk_{chunk,right}_choices`, in 80 ms frames): the
largest chunk from 2 to 7 frames and the largest right up to 7, which for
Unified English is 70/7/7 (0.56 s chunk and right, 1.12 s of lookahead instead
of 2.08 s) at about 1.6 times the encoder work. The pasted text comes from that
same stream, so it uses the same shorter lookahead. `HEX_STREAM_CHUNK_MS` and
`HEX_STREAM_RIGHT_MS` override both for benchmarks, ahead of the lab; a chunk
alone also sets the right context, while a right alone keeps the model's
default chunk. A geometry the model's menu rejects warns and falls back to the
default tuple instead of turning streaming off, and a change is adopted while
nothing records (an idle tick, or just after a stream) rather than at the next
capture's start. `HEX_STREAMING=1` streams on any device, including a CPU
(diagnostics and the Linux CI fixture). Each dictation logs
`source=stream|offline|fallback` and `finish_ms`. The macOS "Transcribe during
pauses" setting no longer affects dictation.

Checks: `recorded_audio_is_a_prefix_of_the_finished_clip` (16, 44.1, and
48 kHz), `resampled_clips_keep_the_last_word_through_a_delayed_release` (streamed
and not), `a_stream_starts_with_the_backlog_and_feeds_in_blocks`,
`live_text_follows_the_recording_and_never_outlives_it`, and
`short_taps_cancellation_and_unstreamable_models_end_the_stream` in dictation.rs;
`hotkey_captures_stream_once_intentional_and_others_do_not` in dictation/audio.rs;
`hold_streams_after_the_threshold_and_toggle_streams_from_the_press`,
`a_release_finishes_its_stream_with_the_complete_clip`,
`escape_and_short_taps_cancel_the_stream_and_submit_nothing`, and
`a_model_that_cannot_stream_transcribes_the_whole_clip_after_release` in
linux/dictation.rs; `source_labels_distinguish_fallbacks`,
`streams_send_their_audio_in_order_and_cancel_when_dropped`, and (macOS, a real
engine thread without a model) `a_finish_without_a_stream_transcribes_the_clip_offline`,
`an_unusable_stream_falls_back_to_the_complete_clip`,
`work_runs_in_order_and_failures_reach_the_caller`, and
`dropping_the_engine_stops_despite_an_open_stream` in transcription/engine.rs.
These use synthetic audio and recorded engine commands. The Linux CI fixture
[`scripts/test-linux-dictation.sh`](../../scripts/test-linux-dictation.sh)
replays the same speech through a virtual microphone twice with the real model:
once on the CPU (whole clip, `source=offline`) and once with `HEX_STREAMING=1`
(`source=stream`, or `fallback` when the CPU stream misses its deadline). The
hidden Windows `model stream-bench <wav> [--speed N]` command and the opt-in
macOS `metal_stream_tracks_offline_transcription` (parakeet.rs;
`HEX_STREAM_MODEL`, `HEX_STREAM_WAVS`, `HEX_STREAM_SPEED`) replay a WAV in real
time and compare both paths.

**Observed October 19, 2026, RTX 5070 Ti, Vulkan, Unified English Q8, Windows
TTS clips replayed at 4× (131 s also at 1×):** release-to-text 55/55/93 ms
(10/27/131 s) streaming versus 82/185/873 ms whole-clip; GPU busy 3.1–3.6% of
the dictation; process peak working set 214 MB and about 3% of one core during
a real-time 131 s stream. Against the script, both paths transcribed the 10 s
and 27 s clips perfectly; on 131 s the stream added one homophone error ("cache"
→ "cash") to formatting differences both paths share. Smaller chunks (560 or
160 ms) added more errors and up to 20% GPU without a faster release. After the
engine became shared (same machine and clips at 4×): 56/91 ms streaming versus
92/865 ms whole-clip for 10/131 s, with 0/28 and 1/408 word differences, matching
the earlier build.

**Observed October 19, 2026, MacBook Air M4, Metal, Unified English Q8, the same
clips at 4× through `metal_stream_tracks_offline_transcription`:** Metal
qualified for streaming and both clips finished from the stream: 140/253 ms
release-to-text (10/131 s) versus 156/2,838 ms whole-clip, with 0/28 and 1/408
word differences. This drives the production engine and Parakeet adapter, not
the shortcut, microphone, or paste. Not measured: physical microphone corpora,
noisy rooms, or Linux on a real GPU.

**Observed October 28, 2026, Apple Silicon Mac (macOS 27), Metal, Unified
English Q8, a 13.1 s `say` clip (40 words) at 1× through
`metal_stream_tracks_offline_transcription` with live text:** the text changed
12 times, once per 1.04 s chunk; the first words arrived 2.24 s into the audio,
and at 12.6 s 35 of 40 words showed (about 1–2 s behind speech). The stable
text was never rewritten and the tentative text was always empty, so with
Parakeet's buffered settings live text grows in whole-chunk steps. The final
text came from the stream 154 ms after release, with 0/40 word differences
from the whole clip. Synthetic speech; not a physical microphone or the HUD.

**Observed November 1, 2026, apollo (Radeon 8060S, Vulkan), Nemotron 3.5 ASR
Q8, FLEURS clips replayed at 1× into the production engine with live text:**
the stream qualified and every clip finished from it in 34–40 ms after the
release tail (163 ms for the first, cold), against 168–889 ms whole-clip for
10.6–54.6 s. German (17.9 s and 54.6 s, `de`) and Auto matched the whole clip
word for word; live text showed its first words 2.4–5.0 s into the audio,
updated once per 1.12 s chunk, and never rewrote stable text. A 43.7 s English
clip of five sentences joined by 0.5 s of digital silence lost 13 of 96 words
against the whole clip, which itself lost a sentence; Parakeet v3 lost more of
the same clip, so treat long joined FLEURS clips as a weak test, not a
streaming defect. A clip alternating English and German sentences with Auto
kept each sentence in its language (1 word different from the whole clip),
though both paths dropped one English sentence after a gap. Not a microphone, the HUD, macOS, or Windows.

**Live text observed October 28, 2026, Apple M3 Pro, Metal, Unified English Q8,
`Hex Test.app` at `84f594a` with `live-text`, a physical microphone:** the line
appeared under the HUD and grew with the words; three dictations in a row
reappeared with no trace of the previous text; a dictation released before its
first words never showed the line and one released just after hid it; with the
HUD at the Bottom the line sat above it, and with the HUD hidden it took the
HUD's place at the top. Not observed: a second display, Dot scope placements,
Linux, Windows.

**Known defect, observed October 28, 2026 (same Mac and model):** the stream
can drop the first words spoken after a pause, and the paste carries the loss
because a stream with text is never retranscribed. In real dictation the
words that resumed after 6 s and 13 s pauses were lost or garbled. Replaying
`say` speech around 3, 8, and 13 s gaps (digital silence and a −50 dBFS noise
floor) through `metal_stream_tracks_offline_transcription` lost "I" after the
8 s gap of digital silence only, and the whole clip kept it: the loss depends
on where speech resumes against the stream's chunks. Live text does not cause
it: `HEX_STREAM_LIVE_TEXT=0` gives the same text. The losses replayed here sit
in the middle of transcribed text, so neither coverage check below sees them;
a loss of at least 300 ms at the stream's very start is checked since
November 7, 2026 (`a_stream_that_lost_the_opening_phrase_falls_back_to_the_whole_clip`).

**Mitigation, October 29, 2026 (#338's diagnosis, by ElliottH):** the engine's
`PauseCap` now feeds a dictation stream only the first 2.5 s and last 0.3 s of
each pause (20 ms frames the meeting pause detector calls not speech); the
clip and its offline fallback keep every sample, and "finished live stream"
logs `pauses_dropped_ms`. `/streams` is unchanged. Check:
`a_dictation_stream_hears_only_the_ends_of_long_pauses` (synthetic audio, a
fake stream). Not re-measured on a real model here; ElliottH's Metal replays
went from 18/36 to 0/36 lost words for 6–14 s gaps of silence or steady noise.
Limit: noise that rises mid-dictation counts as speech for up to about 10 s,
so that pause is not cut.

**Fixed October 30, 2026 (issue 458):** over steady background noise, speech
only about 8 dB louder than the room missed the meeting detector's 12 dB
speech margin, so the whole dictation counted as one pause and the stream
heard only its first 2.5 s ("This in a test on the" for a 17 s clip over
−35 dBFS noise). `PauseCap` now cuts only frames within 4 dB of the noise
floor (or under −70 dBFS since #841) (`FrameLevel::quiet`); anything louder is
kept. Noisier rooms keep more pause audio rather than lose speech. Check:
`quiet_speech_over_steady_noise_is_never_cut_as_a_pause` (synthetic noise
bursts, a fake stream; no real-model or microphone run).

**Fixed November 1, 2026 (issue 841):** a quiet built-in microphone (Linux,
Wayland) carried whole dictations under −55 dBFS, so every frame counted as
quiet and the stream again kept only the first 2.5 s, which pasted as a
success. The absolute quiet bound is now −70 dBFS, and a stream whose cap
heard no frame above the noise floor yet cut audio as a pause is unusable:
the whole clip is transcribed offline (`source=fallback`). Checks:
`quiet_speech_over_steady_noise_is_never_cut_as_a_pause` (now also −62 dBFS
speech over −72 dBFS noise) and
`a_stream_that_heard_only_quiet_audio_falls_back_to_the_whole_clip`
(synthetic noise, a fake stream; no microphone run).

**Fixed November 1, 2026 (issue 841, follow-up):** on 3.1.2 the same
microphone (a Ryzen built-in digital microphone) still kept exactly 2.5 s in
the stream and relied on the fallback. Its level was measured with the DC
offset included, which the dictation silence gate already removes; a steady
offset louder than the speech pins every frame to the noise floor.
`SpeechFrames` now removes each 20 ms frame's mean before measuring, for the
pause cap and the meeting pause detector alike. Check:
`quiet_speech_over_steady_noise_is_never_cut_as_a_pause` (now also −50 dBFS
speech over −58 dBFS noise on a −26 dBFS DC offset; synthetic, a fake
stream). The DC offset is inferred from the reporter's logs (clips that pass
the −50 dBFS silence gate yet read as quiet), not measured on the device.

**Fixed November 3, 2026 (issue 1101):** a short last phrase after a pause of
about 1 s could be missing from the paste while the clip held it: the stream
finalized without it, and a stream with text was never retranscribed.
`PauseCap` now records where each speech frame (the meeting detector's 12 dB
margin) the stream heard ends, and after finalizing compares that with the
end of the stream's last token. At least 300 ms of speech more than 400 ms
past the text makes the stream unusable, so the whole clip is transcribed
offline (`source=fallback`, reason "the stream's text ends at … ms but … ms
of speech follows"). A key click or stop tone in the 200 ms tail is shorter
than that. Checks:
`a_stream_that_dropped_a_phrase_after_a_pause_falls_back_to_the_whole_clip`
and `a_short_sound_after_the_text_does_not_discard_the_stream` (synthetic
tones, a fake stream). **Observed November 3, 2026, apollo (Radeon 8060S,
Vulkan), Unified English Q8, an ad hoc probe through `PauseCap` and the real
stream:** a FLEURS clip cut to speech, 1 s of digital silence, and a 1.2 s
phrase from the same speaker lost the phrase in the stream (with or without
the macOS 400 ms trailing silence) while the whole clip kept it ("…channels
25 to 30 years"); the check flagged it. Seven ordinary clips (JFK, FLEURS,
product names, 1.7–15 s) finished from the stream; an 84 s speech ending in
applause fell back. The stream's own loss is not fixed upstream.

**Nemotron 3.5 ASR, observed November 3, 2026, apollo (Vulkan, Q8, Auto):**
ten clips through `PauseCap` and the real cache-aware stream (JFK, FLEURS
English and German, product names, and speech, a 1–1.2 s pause, and a short
phrase from the same or another speaker) matched the whole clip word for word
(one clip differed on a single product name), and none lost the late phrase,
so the drop did not reproduce with this model. Its tokens carry real
timings, but it puts the closing full stop on the clip's last frame, which
would have hidden a dropped phrase; the text's end is now the last token with
letters or digits (`spoken_text_end_ms`), and no clip fell back. Check:
`a_closing_full_stop_at_the_clips_end_does_not_cover_a_dropped_phrase`. Not
macOS or a microphone.

**Guard, November 7, 2026 (opening and language):** the coverage check now
also runs at the start. `PauseCap` takes the first token with letters or
digits (`spoken_text_start_ms`, the minimum `t0_ms`) and sums the speech
frames the stream heard that end more than 400 ms before it; at least 300 ms
of such speech means the stream lost its opening, so the whole clip is
transcribed offline (`source=fallback`, reason "the stream's text starts at …
ms but … ms of speech precedes it, from … to … ms"). Speech inside the press
window is not counted: the pre-roll through the press, plus the current set's
start sound (`feedback::start_tone_length`) and the 60 ms margin after it
(`STOP_TONE_MARGIN`, the 40 ms chord grace before the provisional tone sounds
and a little latency besides), all of it Hex's own audio — a retracted
double-tap tone and an earlier dictation's stop tone live in the pre-roll,
and the start tone follows the press. The clip knows that offset
(`Recording::head_ignored`, from `pre_press`) and the stream is opened with
it. With sounds off, the tone's length is zero, so only the pre-roll through
the press is excluded. With "Release microphone while idle" the start tone
sounds once the capture is intentional or ready instead of at the press, so
the window may not cover it there. A short lost opening inside the window,
including speech in the pre-roll, now goes unseen. Hex's tones are a likely
source of false positives on a real microphone (the first version of this
check, which summed them, likely rejected streams that had lost nothing — see
`hexs_own_sounds_at_the_captures_head_are_not_a_lost_opening`), but that is
not measured on a device, and the false-positive rate of this check on real
speech (fillers, coughs, clicks outside the press window) is still unmeasured.
An offline CPU measurement on November 22 did find a false positive: Unified
English's late first-word timestamps refused streams whose opening words
matched the whole-clip text (below).
Because it counts every counted frame, a lost opening is caught however it is
broken up, including one followed by a pause longer than the opening slack
(`a_lost_opening_after_a_long_pause_still_falls_back_to_the_whole_clip`).
This check
cannot see an opening that was garbled rather than dropped: a garbled opening
still yields word tokens at the speech onset. The stream's unfiltered raw
decode also keeps Nemotron 3.5's `<ll-RR>` language tags, which the public
text drops; two distinct tags in one stream mean it changed language
mid-clip, and the whole clip decides too (`language_tags`). That catches a
garbled opening only when the garbled part carries a different tag, and
neither check catches a stream that stays in one wrong language for the whole
clip. Checks:
`a_stream_that_lost_the_opening_phrase_falls_back_to_the_whole_clip`,
`a_lost_opening_after_a_long_pause_still_falls_back_to_the_whole_clip`,
`a_short_click_before_the_text_does_not_discard_the_stream`,
`a_punctuation_token_does_not_start_the_streams_text`, and
`a_stream_that_switched_language_falls_back_to_the_whole_clip` (synthetic
tones and tags, a fake stream). Not measured on a real model, microphone, or
device; the stream's own loss is not fixed upstream.

**Mitigation, November 17, 2026 (issue 1933):** a Unified English stream often
finalizes without the closing full stop or question mark its whole-clip run
keeps, so the paste lost the sentence mark. The native chunked decode still
drops it; Hex now refuses a stream whose text, past trailing spaces and
closing quotes or brackets, ends in anything but `.`, `?`, `!`, or `…`, and
transcribes that clip whole (`source=fallback`, reason "the stream ended
without closing sentence punctuation"). That also refuses text with nothing
left once those are stripped, so it costs one extra whole-clip run on clips
whose right text has no closing mark at all: single words, fragments, or a
sentence whose trailing punctuation a transformation removed. The added
latency was not measured. Checks:
`a_sentence_mark_ends_every_accepted_stream`,
`closing_quotes_and_brackets_do_not_hide_the_mark`,
`a_stream_that_must_close_a_sentence_without_a_mark_falls_back`,
`a_missing_mark_is_accepted_when_the_model_does_not_require_one`,
`text_with_nothing_before_the_closers_fails_the_mark_check`, and
`only_unified_english_streams_require_a_closing_mark` (synthetic text). Not
measured on a real model or microphone.

**Changed November 28, 2026 (issue 1933 latency):** in real dictation logs about
80% of Unified English streams failed the mark check. A stream's finalize took
about 100 ms at the median and the whole-clip run came after it, so a fallback
dictation finished in about 220 ms at the median against 100 ms for an accepted
stream. Replaying such clips whole put the mark back on about 58% of them, so
the check stays. Decoding only the last 2–6 s did not reproduce the whole
clip's mark reliably (a 4 s tail missed it on about a third of clips). A
Unified English dictation now opens a stream only when it shows live words
(Labs › Live text, Stop phrase, or a board that asks for them); otherwise it
transcribes the whole clip once (`source=offline`): the same text the fallback
gave, without the stream's finalize first. Other streaming models are
unchanged. Checks:
`a_unified_english_dictation_without_live_text_decodes_the_clip_once`,
`a_unified_english_dictation_with_live_text_still_streams`, and
`other_streaming_models_stream_without_live_text` (fake engine). Latency
figures come from dictation logs and local-API replays on one Mac, not from a
benchmark of this build.

**Fixed November 22, 2026 (opening slack, Unified English):** the opening
check used the trailing check's 400 ms slack, but Unified English's first-word
timestamp lags its audio: the first word's `t0` landed about 100–1,000 ms after
its detected speech onset (most 440–1,000 ms), and the whole-clip run reported
the same value within one 80 ms frame. Production refusals from the same
period report 820–1,420 ms from the first detected speech to the text, mostly
beyond that CPU measurement. A capture with no pre-roll head, as
duck/mute/pause behaviors and "Release microphone while idle" cold opens
leave, therefore produced refusals consistent with a stream that lost nothing,
such as "text starts at 1280 ms but 560 ms of speech precedes it, from 220 to
860 ms"; the production logs record the refusal and the speech positions, not
the stream's text. A stream whose model runs Parakeet's buffered chunk menus
(Unified English, and an import with the same menus) now gets 1.2 s of opening
slack, which refused none of the 20 measured runs where 400 ms refused 6.
Every other streaming model, including Nemotron 3.5's cache-aware stream,
keeps 400 ms. The trailing check is unchanged. Measured offline on the real
Unified English Q8_0 model through transcribe.cpp on the CPU, over clean
16 kHz WAVs, in 20 runs with speech starting at 0, 450 ms, and 1 s: the
stream's opening words matched the whole-clip text in every run, including
speech starting at sample 0. The stream's chunk and lookahead geometry was not
varied. What the slack excuses: mostly detected speech within 1.2 s before the
text's start. A buffered stream also gets a span rule with both conditions: at
least 100 ms of speech detected more than 400 ms before the text, and detected
speech that starts 1.5 s or more before the text. When both hold the stream is
refused, however sparse the earlier frames are and however much dense speech
sits inside the 1.2 s window. That makes the waited-first refusals fall back
to the whole clip too (`parakeets_sparse_opening_spanning_1800_ms_is_refused`,
`parakeets_sparse_opening_spanning_3080_ms_is_refused`, and
`parakeets_sparse_frames_cannot_hide_a_dense_lost_opening`); whether those
streams actually lost their opening is unknown, as the production logs do not
record the stream's text and the lag was measured only on the CPU. The cost is
more fallbacks: an early click or breath more than ~1.5 s before the text,
with normal speech after it, now transcribes the whole clip, which costs
latency only. The residual risk: a stream that lost up to about 1 s of
opening, with nothing detected earlier than 1.5 s before its text, is now
pasted; without the stream's text, that cannot be told apart from the normal
timestamp lag. Checks:
`parakeets_late_first_word_time_is_not_a_lost_opening`,
`parakeets_measured_lags_are_not_lost_openings`,
`parakeets_sparse_opening_spanning_1800_ms_is_refused`,
`parakeets_sparse_opening_spanning_3080_ms_is_refused`,
`parakeets_sparse_frames_cannot_hide_a_dense_lost_opening`,
`parakeets_span_rule_needs_100_ms_before_the_old_edge`,
`parakeets_span_rule_edge_is_one_frame`,
`parakeets_opening_slack_still_refuses_a_lost_opening`, and
`parakeets_opening_slack_edge_is_one_frame` (synthetic tones, a fake stream).
Not measured on a microphone or a device.

**Fixed November 23, 2026 (opening after output suppression, macOS):** with
Lower audio, Mute, or Pause media, a hotkey capture keeps no pre-roll and
asks for output suppression only once it passes the 300 ms hold; Lower audio
then ramps over `output_ducking::LOWER` (120 ms) on its own thread. Audio
still coming from the speakers in that window was counted as speech the
stream missed, so nearly every dictation with something playing fell back to
the whole clip. The head only widens when the recording environment reports
that suppression actually took effect, and each source reports its own
moment: Lower audio sends when the ramp first writes its full target (a late
Bluetooth readback no longer delays it), Mute when a write lands over a
non-zero volume, and Pause media the latest of the player pause command being
issued and the browser pause being sent — the browser's confirmation windows
after the command are not part of the moment. Nothing is reported for an
effect that changed nothing, was skipped on headphones under Labs › Only on
speakers, or was stopped before its target was written; the report is sent
from the environment or ramp thread, so a stop is never held up behind it.
The audio owner maps the moment onto the recorded timeline (a report handled
late maps back into audio already captured) and adds
`SPEAKER_TO_MIC_MARGIN` (40 ms) for the output-to-microphone path; the head
is whatever is later, that position or Hex's own sounds. Up to one resampler
input buffer is still unprocessed when the report lands, so the position can
sit slightly early; that only ever ignores less speech, and the margin covers
it. The head is raised on the live stream with `Command::IgnoreHead`, which
`PauseCap` applies before its finalize if it arrives before the `Finish`
command; one that arrives after the finish is ignored. A report that lands
during the release tail still reaches the finish. The Linux and Windows
listeners have the same pattern but no effective report yet, so their head
stays as it was. Checks:
`a_reported_effect_raises_the_head_from_the_recorded_timeline`,
`media_speech_before_output_suppression_took_effect_is_not_a_lost_opening`,
`speech_after_the_raised_head_is_still_a_lost_opening`,
`a_head_raised_before_the_finish_keeps_the_stream`,
`a_head_raised_after_the_finish_cannot_save_the_stream`,
`a_guard_reports_when_the_target_is_written_not_when_the_readback_settles`,
`a_guard_that_changes_nothing_reports_no_moment`, and
`muting_an_already_silent_output_changes_nothing`. Not measured on a
microphone or a device.

### Ongoing Jobs And Output

```ts
Completed long recording                  // dictate.model-windows
├── Whisper: audio outside detected speech + 500 ms dropped first
├── Window of at most 35 seconds (Cohere), 30 seconds (Whisper), or the
│   backend-advertised limit
│   -> Last 5 s of the window: cut through the quietest 100 ms
│   (a tie picks the latest span) -> the next window starts there
└── Runs of at most one window, final remainder included
    -> Transcribe each -> Join text in original order

Chunking bounds inference, not capture duration. Two kinds of silence are
dropped: a Whisper clip's edges outside its detected speech, and any window of
a long clip the detector hears no speech in (#1194). Without the detector
neither happens.
```

Each window is cut through the middle of the quietest 100 ms in its last five
seconds (or its last half, when that is shorter), adapted from Cohere's
reference processor. The search is energy-based and bounded: continuous speech
with no quieter stretch there is still cut where it is quietest, which can
land inside a word, and a pause earlier in the window is not considered.
`chunk_ranges` in [gguf_session.rs](../../src/transcription/gguf_session.rs)
owns the cut;
`a_long_clip_is_cut_inside_a_silence_near_the_window_end`,
`a_clip_without_silence_still_cuts_in_the_search_region`,
`long_clip_ranges_cover_every_sample_once_within_the_limit`, and
`a_clip_that_fits_one_window_is_not_cut` check it on synthetic samples. The
Linux and Windows meeting and word-time path
(`LocalTranscriber::timed_here`) uses the same cut for its 30-second cap.

The shared `max_audio_chunk_samples` policy in
[transcription/models.rs](../../src/transcription/models.rs) is used by
[parakeet.rs](../../src/parakeet.rs) and
[transcription/local_transcriber.rs](../../src/transcription/local_transcriber.rs). Cohere's pinned backend
reports a 400-second encoder capacity, while its reference processor uses a
35-second transcription window. Treating the encoder capacity as a useful
inference window caused [#73](https://github.com/anomalyco/hex/issues/73)'s lost
passages. Whisper reports no usable bound and decodes one 30-second window at
a time; handed more, its own long-form loop fills a near-silent remainder with
invented text, so it chunks at 30 seconds (#1770). A stricter backend bound
still wins; other model policies are unchanged.

`cohere_chunks_at_reference_window_not_encoder_capacity` and
`whisper_chunks_at_its_thirty_second_window` check the policy.
The opt-in `cohere_long_form_keeps_all_sections_with_and_without_pauses` runs the
real pinned model on synthetic speech. Reproduce it on macOS with
[`scripts/test-cohere-long-form.sh`](../../scripts/test-cohere-long-form.sh) and an
explicit model path. The script uses Samantha speech synthesis, never microphone
capture, and retains fixtures on failure (`HEX_KEEP_COHERE_FIXTURES=1` keeps successes).

**Observed September 4, 2026:** the same 57-second fixture went from 44 word errors
to zero after chunking; the 73-second paused fixture went from 71 errors to one.
Short references transcribed correctly before and after. The retained native
regression also passed a roughly 235-second repeated fixture, retaining all three
sections in each repetition. This is Metal inference evidence on an M2 Max, not
physical capture/paste or Linux runtime proof. It predates the quiet-point cut,
and the native long-form check has not been re-run with it. Chunk boundaries can
still affect individual words when a cut lands in speech; this is not a claim of
perfect recognition or silence handling.

`pad_gguf_samples` in [transcription.rs](../../src/transcription.rs) owns backend
input padding on every OS for ordinary transcription: the minimum duration,
then Unified English's additional trailing silence. The macOS `Transcriber` and
the Linux and Windows `LocalTranscriber::transcribe_clip` both call it; a
non-macOS whole-clip run calls it after its pause cut.
`short_unified_input_is_minimum_padded_before_trailing_context` in
[transcription.rs](../../src/transcription.rs) checks minimum-duration padding
followed by Unified English's additional trailing silence. This is a pure
sample policy check, not native inference-quality proof.

**Fixed October 31, 2026 (issue 657):** with Unified English on macOS,
dictated sentences and questions pasted without their closing full stop or
question mark. Streamed dictations (the Metal path) finalized with no
trailing silence at all, and whole clips got only 200 ms. Both now get
400 ms of silence after the clip (`UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES`;
the stream hears it through `PauseCap` just before finalizing). Check:
`a_dictation_stream_hears_trailing_silence_before_it_finalizes` in
transcription/engine.rs (a fake stream). Not measured on the real model or a
microphone; at the time, Linux and Windows streams were unchanged. Padding is
now included in `inference_ms`; `prepare_ms` covers clip conversion and
diagnostic retention.

**Fixed November 10, 2026 (issue 1629):** Windows and Linux had been gated out
of that fix. They now get the same 400 ms for Unified English on stream finish
(`LocalTranscriber::stream_trailing_silence` through `PauseCap`) and on the
whole clip. A whole-clip run cuts long pauses first, then pads, so a trailing
pause cannot trim the silence. Check:
`a_whole_clip_is_padded_after_cutting_its_trailing_pause` in
transcription/engine.rs. Not measured on a real Windows or Linux model or
microphone.

**Fixed November 20, 2026 (issue 2072):** Parakeet models (v2 and v3, Orukeet,
Fluid Speech Pro, and Unified English's whole-clip path) fed the encoder the
trailing center-pad mel frame NeMo does not count, so whenever
`floor(samples / 160)` was a multiple of 8 that frame became an extra encoder
frame and leaked into every real one through attention: whole-clip recordings
of those lengths came back empty or truncated. The transcribe.cpp fork (branch
`hex/nemo-padding-frame`) drops the padding frame before the encoder. Parakeet
Ultra already masks it in-graph. Live streams never had the bug: buffered
streaming already limits attention to the valid frames. Check: transcribe.cpp's
`transcribe_mel_unit` (`tests/mel_unit.cpp`), not run against a real model or
recording here.

```ts
Listening idle                            // dictate.model-memory
├── Keep the selected model weights warm // avoids loading on each dictation
└── Completed offline inference
    -> Release input-sized GGML/Metal compute scratch
    -> Keep only reusable model/session state
```

The selected GGUF remains resident by design; Parakeet v3's pinned Q8 artifact is
739,508,576 bytes before runtime metadata and decoder state. Input-sized scheduler
scratch must not remain at its high-water mark after a dictation. The pinned
`transcribe-cpp` 0.1.3 runtime owns that scratch for the session lifetime, so Hex
rotates the lightweight session after every offline run while retaining the loaded
model. A later dictation recreates its session without reloading the weights.

**Observed September 18, 2026, isolated Metal probe on M2 Max:** with the similarly
sized Parakeet Unified English model, `transcribe-cpp` 0.1.3 grew from a 792 MB loaded
footprint to 1,195 MB after a 45-second input and retained 1,195 MB after another
short run. The same 0.1.3 runtime with Hex's session rotation measured 792 MB loaded,
801 MB after the long input, and 802 MB after the following short run. The probe used
generated silence and no live microphone, UI, or paste. This
establishes the backend scratch cause and reclamation on that model and machine, not
Parakeet v3's exact whole-app footprint on the reporter's Mac. Activity Monitor can
include additional app memory.

```ts
Accepted job on a GPU device             // dictate.inference-threads
├── Inference thread -> macOS user-interactive QoS
└── GGUF session -> One CPU decoder thread, no ggml worker pool
    // CPU-only devices keep the backend's default thread count
```

Source: `session_options` in [transcription/gguf_session.rs](../../src/transcription/gguf_session.rs) and
`prioritize_inference_thread` in [parakeet.rs](../../src/parakeet.rs); check
`gpu_sessions_bound_decoder_threads_and_cpu_sessions_keep_library_default`.
Parakeet's per-token TDT decoder runs on CPU even with Metal encoding. ggml's
default pool (up to 8 spin-waiting threads) is created with plain `pthread_create`,
so its workers start at default QoS rather than inheriting the inference thread's.

**Observed October 14, 2026, standalone `transcribe-cpp` 0.2.4 bench on a Mac
Studio (18 cores) already busy with other work, Unified English Q8, Metal:** under
36 extra `yes` processes, user-interactive QoS medians for 3/30/90-second clips were
170/703/1,819 ms with one thread, 136/1,907/4,940 ms with two, and 178/4,304/13,519 ms
with four. Without the extra load, one thread measured 83/364/1,631 ms and two
64/705/2,889 ms. This is backend timing, not physical capture/paste on the
reporter's MacBook Pro, and not Linux runtime proof.

```ts
Finish
  ├── Near-silent capture -> Discard, no inference    // dictate.silence-gate
  │       // loudest 30 ms window (DC removed) below -50 dBFS with no
  │       // contiguous 180 ms run: at least six 30 ms windows at the clip's
  │       // own 10th-percentile noise floor + 12 dB (never below -66 dBFS),
  │       // bridging one quiet window per gap; exact-zero windows don't set
  │       // the floor; a relative-path clip also needs the speech detector
  │       // to confirm speech, otherwise it is discarded; no paste, History,
  │       // or last-result update; process.log records the level, noise
  │       // floor, relative threshold, and run length
  ├── Louder capture, no detected speech -> Discard, no inference
  │       // the Silero speech detector, once installed, finds no speech of
  │       // at least 160 ms before the release; process.log records
  │       // audio_ms and vad_ms (at debug level when speech passes)
  ├── Capacity available -> Accepted job -> Local transcription -> Mode processing
  │    -> Paste successful nonempty output once, at current focus
  │       // Labs › Return to app (macOS): when the app in front now isn't the
  │       // one the capture started in, Hex activates that one and waits up to
  │       // 500 ms for it; if it doesn't arrive, nothing is pasted and Paste
  │       // last dictation keeps the text
  │       // the clipboard write carries nspasteboard.org Transient and
  │       // AutoGenerated markers, so conforming clipboard managers skip it
  │       // the paste returns once ⌘V goes (macOS, Linux); the next paste or
  │       // clipboard change waits out the rest of the first one's 100 ms, and
  │       // one made while the clipboard still holds Hex's last paste keeps
  │       // that paste's restore instead of saving the clipboard again
  │       // ⌘V's four events go 3 ms apart in a local app (macOS); remote
  │       // desktop, screen sharing, and VM clients, or an app Hex can't
  │       // name, keep 15 ms
  │       // an unfulfilled file promise on the clipboard is not read for the
  │       // restore: reading it makes the source app write the file
  │       // a Chromium 155/156 app in front (read from its bundle's
  │       // framework version) gets the text typed instead (#212)
  │       // Microsoft's Windows App in front gets it typed one paced key at
  │       // a time instead: that client reads a synthetic ⌘V as a bare "v"
  │       // (#1048)
  │       // synthetic ⌘V resolves on any active layout: it uses the layout's
  │       // Command layer ("Dvorak – QWERTY ⌘"), and a non-Latin layout
  │       // falls back to the ASCII-capable layout like AppKit itself
  │       // macOS 27.3+ checks the posting grant (System & App Protection
  │       // Override) before the clipboard is touched, on every paste path.
  │       // a refused dictation paste (and a refused Paste last) fails with a
  │       // HUD notice shown even with Labs › Failure notices off, instead of
  │       // a silent no-op; the text stays for Paste last dictation and no
  │       // History entry is written. a refused capture hand-off only logs
  └── Queue full -> Explicit rejection                // bounded admission

A pending -> Start capture B                          // dictate.overlap
  -> B records independently; A is not cancelled
  -> Accepted outputs retain submission order
  -> Completing/pasting A must not end B
```

Source: `finish_dictation` in [recognition.rs](../../src/recognition.rs).
The silence gate stops models from hallucinating closing phrases such as "thank
you" on an empty hold ([#108](https://github.com/anomalyco/hex/issues/108)). It
covers hotkey and voice-delimited captures on macOS, and the Linux
hotkey loop. The local API's programmatic dictation and host-audio transcription
are deliberately left ungated at capture: they skip both capture-level silence
checks, and only output that repeats the vocabulary prompt (Whisper, Qwen3-ASR)
or ends with a known subtitle credit is dropped there. Their transcription runs
through the same whole-clip chunked path, so a Whisper clip loses its silent
edges and a long clip skips a window the detector hears no speech in.
The fixed threshold is conservative, so speech that reaches it is not dropped
and needs no detector to be transcribed; a noisy room, the start tone, or a key
click can also lift a capture above it. A clip below it is kept only when at
least 180 ms of its 30 ms windows form one contiguous run at least 12 dB above
its own 10th-percentile noise floor (a threshold never below -66 dBFS), where a
single quiet window between loud ones is bridged and exact-zero windows don't
set the floor. That keeps a quiet built-in microphone's speech (13-25 dB above
its room) while discarding a constant floor, scattered clicks, digital silence,
or a DC offset. Such a relative-path clip also needs the Silero speech detector
([transcription/speech_detector.rs](../../src/transcription/speech_detector.rs))
to confirm speech, and is discarded when it finds none. The detector (1.2 MB,
pinned revision and checksum in [transcription/models.rs](../../src/transcription/models.rs))
downloads in the background whenever a transcription model is downloaded or
activated, and at the first dictation, so an installed model still activates at
once offline; a failed download is retried at the next dictation. Model
preparation (macOS, Windows) and the Linux listener load it when present and
never download it. It runs on the CPU with a speech threshold of 0.4 instead of
Silero's 0.5, which misses a whisper at -43 dBFS. While it is missing or fails to
load, a quiet relative-path clip is discarded as before, so only captures at or
above the fixed threshold reach the model without one.
Output that only repeats the vocabulary prompt (Whisper, Qwen3-ASR) is dropped as well
([models](README.md#get-ready)), and so is a known subtitle credit at the very
end of the text, Turkish and Russian included (#1141, #1770). A Whisper clip also loses the
audio outside its detected speech plus 500 ms before a whole-clip transcription
run, and a chunk of a longer one the detector hears no speech in is skipped (see
[ongoing jobs and output](#ongoing-jobs-and-output)). Other hallucinations
after real speech are not addressed; a credit followed by more speech is kept.
Chinese and Japanese text from a GGUF model, whole-clip or live, loses the
spaces a model such as Nemotron 3.5 ASR writes between characters, and a
half-width `, ? ! ; :` (or a sentence-ending `.`) after a Han character
becomes full-width unless the text has kana; spaces next to Latin words,
numbers, and all Korean spaces are kept (#3120; synthetic strings in
[cjk_spacing.rs](../../src/transcription/cjk_spacing.rs), not measured on a
real model). When a transcript contains Han characters, `dictation::style::cjk`
converts characters for `chinese_script` (`simplified` default,
`traditional_tw`, `traditional_hk`; OpenCC phrase dictionaries, skipping
Japanese kana text), normalizes CJK/ASCII punctuation without touching decimal
dots, identifiers, URLs, paths, or code spans, and when `cjk_spacing` is on
(`true` default) inserts spaces between Han characters and Latin/digit tokens
outside protected spans and `第 1 个`/`3 个` counters; General › Language shows
Chinese script and Space between Chinese and English while Chinese or Cantonese
is selected.
`silence_gate_discards_only_near_silent_captures`, the
`relative_level_gate_*` tests (quiet speech needs the detector's confirmation;
scattered clicks, a zero lead, the -66 dBFS clamp, the six-window boundary, and
one quiet window bridged per gap), and
`speech_detector_discards_loud_captures_without_speech` in
[dictation.rs](../../src/dictation.rs) check the policy on synthetic samples
with the detector's verdict fixed; `real_detector_rejects_silence_and_noise`,
`real_detector_hears_speech`, and `real_detector_hears_quiet_whispers` (ignored;
`HEX_VAD_MODEL`, `HEX_VAD_SPEECH_WAV`, `HEX_VAD_WHISPER_WAV`) run the real
detector, and `an_installed_model_does_not_wait_for_the_speech_detector` checks
the background download.
Key resolution: [keyboard.rs](../../src/keyboard.rs); non-Latin layout
fallback details live in [shortcut recovery](recovery.md#keyboard-layout-resolution).
Checks in [parakeet.rs](../../src/parakeet.rs):
`parallel_processing_results_are_released_in_submission_order`,
`ordered_waiting_outputs_remain_bounded_after_channel_drain`.
These cover output bookkeeping/admission, not sustained end-to-end inference/paste.
`transcript_write_is_marked_for_clipboard_managers` in [paste.rs](../../src/paste.rs)
checks the markers on a private pasteboard; whether a given clipboard manager
(Maccy, Raycast) honors them is not verified here. The restored previous clipboard
is written back unmarked, exactly as captured.
`detects_the_chromium_major_version_from_the_bundle_framework` and
`chromium_versions_need_four_numeric_components` in [paste.rs](../../src/paste.rs)
check version detection on fake bundles;
`typing_splits_text_into_twenty_unit_events_without_splitting_surrogate_pairs` and
`typing_sends_each_line_break_as_one_shift_return` in
[keyboard.rs](../../src/keyboard.rs) check the typed events. Neither proves
insertion into a real Chrome page.

**Chromium 155 and 156:** these versions on macOS can lose a ⌘V that races
Chromium's own pasteboard change notification
([#136](https://github.com/anomalyco/hex/issues/136),
[#212](https://github.com/anomalyco/hex/issues/212); regression Chromium
[CL 8217390](https://chromium-review.googlesource.com/c/chromium/src/+/8217390),
fixed by [CL 8503629](https://chromium-review.googlesource.com/c/chromium/src/+/8503629)
in 157). The race depends on how busy Chrome's main thread is, so the earlier
fixed 150 ms pre-paste delay still missed about 1 in 4 dictations and was
removed; no app waits before ⌘V. Instead, when the frontmost app's bundle
contains `Contents/Frameworks/*Framework.framework/Versions/<a.b.c.d>/` with
major version 155 or 156 (any version present counts, so a staged update is
covered), Hex types the text as synthesized Unicode key events: at most 20
UTF-16 units per event, never splitting a surrogate pair, and every line break
as Shift-Return so chat boxes don't submit. Typing leaves the clipboard
untouched, so there is nothing to restore; ordering, continuation joins, Send's
trailing Return, and Paste Last behave as for a paste. Chromium 157 and later, older versions, Electron apps (`Versions/A`),
and every other app keep clipboard paste.
Limits: the framework version is Chromium's for Chrome, Helium, Brave, Edge,
and Chromium; a fork that names that folder after its own version (Opera,
possibly Vivaldi) is classified by that number. Installed web-app shims carry
no framework and keep paste. An active input method may treat typed events
differently from a paste. Remove the typing path once Chrome 157 is the floor.

**Microsoft's Windows App (#1048):** this client (formerly Microsoft Remote
Desktop; bundle identifiers `com.microsoft.rdc.macos` and
`com.microsoft.windowsapp`) receives Hex's posted ⌘V as a bare "v". Sending ⌘
as flags-changed events 15 ms apart did not help. When the frontmost app has
one of those identifiers, Hex types the dictation instead: one Unicode scalar
per key down/up pair, each carrying the key the active layout types that
character with, Shift as its own flags-changed events around a character that
needs it, 50 ms before the first posted event so the client and the
session's focused control have settled and keep the first character (#2942),
4 ms between every later event, and every line break as Shift-Return. Nothing is captured for a clipboard restore, so the clipboard is
left as it was; Labs › Keep dictation on clipboard still writes the typed text
to it. Ordering, continuation joins, Send's trailing Return, and Paste Last
behave as for a paste. Typing stops between characters when another app comes
in front: what was typed stays typed, nothing further goes to the new app, and
the dictation is reported failed so its whole text stays for Paste last
dictation and History records nothing. The layout keys come from the snapshot
`initialize_layout` publishes on the main thread, so the paste worker never
enters TIS; a character the active layout has no key for keeps key code 0 and
only its Unicode string, which is how the Chromium path types everything.
Limits: in the client's Scancode keyboard mode the session translates each key
with its own layout, so such a character arrives as key code 0 (the "a" key on
a U.S. layout), and uppercase letters may arrive wrong when the client also
drops synthetic Shift; its Unicode keyboard mode (Connections › Keyboard Mode ›
Unicode) types exactly. Not verified against a live Windows App session.
Source: `type_text_paced` and `paced_typing_groups` in
[keyboard.rs](../../src/keyboard.rs), `typing_for_frontmost` and
`remote_desktop_client_in_front` in [paste.rs](../../src/paste.rs). Checks:
`paced_typing_sends_one_key_pair_per_character`,
`paced_typing_sends_each_line_break_as_one_shift_return`,
`paced_typing_stops_between_characters`,
`typing_resolves_the_key_and_whether_it_needs_shift`, and
`recognises_the_remote_desktop_clients_by_bundle_identifier` cover the event
sequence and the identifier match, not insertion into a real session.

**Windows paste (issue 477):** Windows puts the transcript on the clipboard,
waits for Shift, Alt, and Win to come up, sends Ctrl+V, and restores the
previous clipboard 500 ms later unless a newer paste or another app changed it.
Back-to-back dictations join as they do on macOS: when no key, click, or
foreground-window change happened between them, the next transcript is pasted
as a continuation with a space and sentence-aware capitalization. Paste last
dictation continues too. A real key or click (any of the five mouse buttons)
ends the join, and so does input another program injects, while the
shortcut's own chord and Hex's own synthetic keys do not; a window switch ends
it as a context change does on macOS. The shortcut's own press never ends
it, even when Labs › Share dictation shortcut lets that key reach the app,
while a bare press of the same key without the shortcut's modifiers is
ordinary typing and does end the join.
Everything in between is the shared [`continuation`](../../src/continuation.rs)
policy. Sources: `ends_continuation` in
[windows/input/activity.rs](../../src/windows/input/activity.rs), wired into the
keyboard and mouse hooks in [windows/input.rs](../../src/windows/input.rs), and
`text_to_paste` in [windows/paste.rs](../../src/windows/paste.rs). Checks:
`real_input_ends_a_paste_continuation_but_hexs_own_events_do_not`,
`a_shared_shortcut_trigger_does_not_end_a_paste_continuation`,
`a_bare_trigger_key_ends_a_paste_continuation_but_the_shortcut_does_not`,
`back_to_back_dictations_join_until_input_breaks_the_session`, and
`a_paste_joins_only_the_session_that_made_it`; no automated check pastes into a
real Windows app.
Labs › Terminal paste (`paste_with_shift`, off by default; on Linux it is a
General › Advanced row) sends Ctrl+Shift+V instead, for apps that ignore
a synthetic Ctrl+V (the herdr desktop app); a Labs › Terminal paste shortcut
capture overrides it per paste, and Paste last dictation does not. Shift goes
down after Ctrl and up
before it; a Ctrl the user still holds is never pressed or released by Hex. A
saved change applies to the next paste without restarting the listener.
Java games (`javaw`/`java`) still take plain Ctrl+V, override or not.
Source: `control_chord` in [windows/paste.rs](../../src/windows/paste.rs).
Check: `paste_chords_press_shift_inside_control_and_leave_a_held_control_alone`
(the synthesized key sequence only; no paste into a real Windows app).

**Linux Terminal paste into Hex (X11):** with Terminal paste on, a paste
into Hex's own window (Settings search, for example) still uses Ctrl+V,
override or not, because Hex's text fields do not take Ctrl+Shift+V as paste
(#3114). Source: `x11_active_window_is_hex` in
[linux/context.rs](../../src/linux/context.rs); no automated check.

**Linux paste continuation (Wayland):** back-to-back dictations join there too,
on a desktop whose compositor offers `ext_idle_notifier_v1` version 2 (tried on
Hyprland 0.56); Paste last dictation continues as well, and YOLO mode's
Return ends the join. Hex reads no input devices on Wayland, so it cannot see
which key or button was pressed. It asks the compositor when the seat goes
quiet (250 ms without input) and when it wakes, which gives bursts of input.
A burst that begins and ends within 200 ms of Hex's own input (a shortcut's
press or release, a `hex` command, or the keys of a paste) is Hex's own; any
other burst is the person's and ends the join. That is coarser than macOS and
Windows: moving the pointer ends the join as a click does, input sent in the
same burst between two of Hex's own events is not seen, and a window that takes
focus with no input does not end it. X11, and a desktop without the protocol,
paste without joining, as before. Sources:
[linux/input/activity.rs](../../src/linux/input/activity.rs) and
`paste_dictation` in [linux/paste.rs](../../src/linux/paste.rs). Checks:
`back_to_back_dictations_join`,
`the_persons_input_between_dictations_ends_the_join`,
`input_just_before_the_shortcut_ends_the_join`,
`input_while_dictating_ends_the_join`,
`input_still_in_progress_at_the_paste_ends_the_join`, and
`input_after_the_paste_in_its_burst_ends_the_join` (the burst policy on a
simulated clock). `the_compositor_reports_input` is a manual probe of the real
compositor; no automated check reads one, and none dictates twice into an app.

**Signature (Labs, every OS):** while `labs.signature` is on, a normal
dictation's final text carries `labs.signature_text` (default "Sent from Hex")
on its own new line at the end, added once before the text feeds the paste,
History, and Paste last dictation. Each platform reads the same
`dictation::signature::append` rule at its output stage: macOS's
`parakeet::finish_output` only a `TranscriptionTarget::Paste` or
`CopyOnlyPaste`, Windows's `process_dictation_job` only when the job is not
printed and not a raw flavour, and Linux's `DictationOutput::deliver` behind
the same gate. It never touches raw (Dictate without processing), printed, or
API output, meetings, typed text, Annotate, or `Paster::paste` itself. Nothing
is appended when the text is empty after trimming, the signature is empty after
trimming, or the text already carries it on a line of its own (it is only the
signature, or the signature follows a line break with nothing but spaces or
tabs in between; a signature that merely ends a line of prose, like "Hex" in
"I love Hex", is appended). A saved signature must be one line of at most 200
characters with no control characters. A signed paste is standalone on every
OS, so it does not join the previous dictation and records no continuation: the
next dictation is never glued onto the signature line. Paste last dictation
remembers with its kept text whether that text was signed
(`dictation::paste_last::LastDictation`) and reinserts a signed one standalone
too, even after the lab is turned off or its line changes. On Linux Live
typing, the signed text is committed in the input method's own final step, so
nothing is typed twice. Source:
[dictation/signature.rs](../../src/dictation/signature.rs) and
[dictation/paste_last.rs](../../src/dictation/paste_last.rs); checks:
`the_signature_is_appended_once_on_its_own_line`, `off_appends_nothing`,
`empty_text_appends_nothing`,
`a_signature_that_ends_a_line_of_prose_is_still_appended`,
`a_signature_after_a_line_break_is_left_alone`, and
`a_signature_refuses_line_and_control_characters` there,
`a_signed_dictation_reinserts_standalone` and
`an_unsigned_dictation_reinserts_as_a_continuation` in
`paste_last.rs`, `paste_last_reinserts_a_signed_dictation_standalone` in
[parakeet.rs](../../src/parakeet.rs) (macOS), plus
`a_signature_is_trimmed_and_must_be_one_line` in
[control/settings.rs](../../src/control/settings.rs). No automated check pastes
into a real app.

### Toggle Cancel

```ts
Settings › General, Shortcut mode = Tap (Toggle)     // dictate.toggle-cancel
  -> Cancel row: the shortcut (`cancel_hotkey`), Escape by default
     ├── Recorder -> any chord the OS's rules allow (Escape ends the recorder)
     ├── Restore -> back to Escape
     └── Wayland -> no recorder: bind `hex dictation cancel` in the desktop
  Hold modes -> no row, no cancel shortcut; on macOS Escape cancels a capture
  still held past 300 ms (dictate.held-escape), never a hands-free one
Toggled recording (held or locked) -> Cancel shortcut
  -> Recording discarded: nothing transcribed, pasted, or kept in History
  -> Cancel tone; the HUD shows it cancelled
  -> The key is kept from the app (press, repeats, release)
  -> Jobs already transcribing -> finish and paste in order
Idle, or any Hold mode -> Cancel shortcut -> Nothing: it reaches the app
hex dictation cancel -> Discards whatever records, any mode; idle -> unchanged
Annotate drawing -> Escape stops drawing first
Programmatic dictation (local API) -> Its owner cancels through /cancel
```

Until #786, Escape cancelled the active capture in every mode, then the newest
unfinished job, and an accidental Escape wiped a 5-minute dictation. #795
removed cancel; the people who asked for it back use Toggle, so it returned
there only, and never reaches past the recording. Since November 13 (t1561)
Escape also cancels a macOS Hold capture whose shortcut is still held past the
hold threshold: a held key can't be the hands-free loss #786 was about, and
the session tap keeps that Escape from the app. Hex takes the cancel key only while
a toggled recording runs: macOS's session tap suppresses it only while the
listener arms it, Windows' hook only while its capture records, and X11
grabs it only for the recording. A shortcuts portal would hold the key from
every app for as long as Hex runs, so Wayland binds nothing for it. Checks:
`the_cancel_shortcut_discards_only_a_toggled_recording` and
`the_cancel_key_is_suppressed_only_while_armed` in
[suppression.rs](../../src/suppression.rs) (macOS, not compiled on Linux),
`cancel_discards_a_toggled_recording`, `cancel_is_ignored_in_hold_mode`, and
`cancel_is_not_taken_while_idle` in [linux/input.rs](../../src/linux/input.rs),
`cancel_is_wanted_only_while_a_toggled_capture_records` in
[windows/input.rs](../../src/windows/input.rs),
`the_cancel_shortcut_shows_in_toggle_and_restores_escape` and the
`toggle-cancel` goldens in [tests/panes.rs](../../src/rune_ui/tests/panes.rs),
and `cancel_parses_and_takes_no_flags` in [control.rs](../../src/control.rs).
The X11 grab and the hooks' suppression have no automated end-to-end check.

### Feedback

```ts
Record -> Release -> Transcribing/processing/paste -> Finished // dictate.feedback
  HUD + tones distinguish capture from pending work          // never take focus
  HUD on its edge -> past any meeting capsule or Annotate surface there, 8 pt clear
     (overlay dock, ranks last; in the bar or notch it comes out under the bar
      first; beside the pointer it is on no edge) // capture.md#overlay-dock
  Pending processing/paste -> Still unfinished, not recording
  Shortcut press -> Start tone ~50 ms later                  // dictate.start-tone
     -> Chord within 40 ms (e.g. Option-Command-I) -> Silent
     -> Chord or short tap before 300 ms -> Tone fades out over 20 ms
     -> Hold reaches 300 ms -> Tone already played; mute/pause/sleep begin now
     -> Release microphone while idle -> Tone once the microphone is open
        and the hold counts; Windows and Linux warm the output on press, macOS
        opens it only once the microphone delivers audio (a slow Bluetooth
        output opened alongside held the microphone back, #3127)
        // a_cold_capture_reports_ready_only_once_its_first_audio_arrives
  Dictation pasted >= 2 s after the stop tone -> Done tone      // dictate.done-tone
     -> Pasted sooner (the usual case) -> Stop tone only; `DONE_MIN_AFTER_STOP`
     -> Stop tone still waiting on Lower audio -> Stop only, never done first
     -> Empty, failed, cancelled, Paste Last, programmatic -> No done tone
  Failure -> Error tone; wake/sleep keep macOS Pop/Tink      // dictate.error-tone
     -> Settings listener card: "Last dictation failed: …"   // macOS, Windows
        -> clears once a later dictation completes
        -> a known microphone cause explains itself; other failures keep their wording
     -> Labs › Failure notices: why beside the HUD for ~6 s  // dictate.failure-notice, off by default
        -> a new capture dismisses it; no old failure is replayed at launch
     -> Classic keys has none: macOS Basso, Kalimba's error on Windows and Linux
     -> A lost microphone or input -> A kept clip: no tone; a shortcut or
        `hex dictation start` capture's audio is transcribed and copied
        instead of pasted    // recovery.md#keep-an-interrupted-dictation
        -> No usable audio after the start, or a near-silent clip -> Error tone
        -> Nothing recording, a release tail, or Annotate -> no failure record
           // recover.idle-interruption: a wake from sleep leaves the card clear
     -> A press that has not passed the hold threshold waits for the reopen
        -> its capture starts at the first fresh chunk  // recover.interrupted-press
  Tone requested -> Playback worker opens the default output, then plays
     -> macOS releases ~10 s after the last tone; Windows 5 min; Linux 1 s
     -> An open macOS output is a live CoreAudio client coreaudiod services
        and holds an idle-sleep assertion for, so it must not idle for long
     -> A fatal stream error (the output became unavailable or invalid)
        drops the output, and the next tone reopens
     -> Released output holds no macOS idle-sleep assertion
  Feedback volume = 0 -> No tones
     -> Playback worker releases output on its next 250 ms observation
     -> Volume enabled again -> Reopen for the next tone, never capture/UI
  Cold audio stack exceeds preload admission -> Warn once; recognition continues
     -> Loader keeps running; later tones play once the output opens
```

A failed dictation also stays visible in Settings' listener card as "Last
dictation failed: …" until a later dictation completes. macOS now reads the
listener's own event log on its runtime thread, as Windows already did. The
listener's own stopped warning and a dictation failure are separate fields, so
`hex status` keeps treating only the former as a stopped listener; the card
shows the stopped warning first. A failure whose timestamp predates this run's
start is ignored, and an interruption with nothing recording writes no failure
at all, so a wake from sleep leaves the card clear (`recover.idle-interruption`).
Known
microphone causes say what to do in every interface language — a built-in
microphone switched off by a closed lid, or no microphone available; other
failures keep their logged wording. Sources and checks:
`DesktopActivity::visible_failure_since`, `last_completed_at`, and
`failure_explanation` in [desktop/activity.rs](../../src/desktop/activity.rs),
`newest_failure_shows_until_a_later_transcript_completes`,
`a_startup_reader_ignores_the_previous_sessions_failure`, and
`known_microphone_failures_get_an_actionable_explanation`, and the listener
card in [rune_ui/settings.rs](../../src/rune_ui/settings.rs). Proof limit: the
projection and wording are unit-tested; the macOS event-log wiring and listener
card are not natively verified.

With Labs › Failure notices on (`labs.failure_notices`, off by default), the
same explanation also appears for about six seconds as one click-through line
beside the HUD, reusing the Live text plate and placement. A new capture hides
it at once, and the message travels with the HUD's failure event, so a launch
never replays an old failure. The HUD's coral flash, its 600 ms, tones, and
capture behavior are unchanged. A job failure that arrives while a newer
capture records is skipped. Checks:
`a_failure_notice_lasts_six_seconds`,
`a_new_capture_dismisses_a_failure_notice_at_once`,
`only_a_notices_own_deadline_dismisses_it`,
`a_failure_arriving_after_a_queued_words_end_stays_visible`, and
`a_failure_notice_takes_the_plate_from_the_live_words` in
[rune_ui/live_text.rs](../../src/rune_ui/live_text.rs) cover the timing and
plate; the overlay itself is not natively verified on macOS or Windows. See
[Labs](labs.md) for its per-OS scope.

**Fixed November 1, 2026 (issue 873):** on macOS the HUD remembered its last
placement and skipped sending it to Rune again when it matched, so a HUD Rune
had put in the wrong spot on a second display stayed there on every later
dictation. Each capture's start and each hide now forget the placement, so the
next show sends the display and rectangle again, as Linux and Windows already
do. The misplacement inside Rune itself is not addressed here.

**Fixed November 21, 2026 (issue 1175):** the bottom HUD's 320 x 128 pt window
used to hang its 27 pt transparent shadow padding below `visibleFrame`. With no
Dock on that display and another display below it, the window crossed onto the
display below. The reports have the external 1x display above the laptop; it
was the primary in one report and not the other. The suspected trigger is that
crossing a backing-scale boundary in that arrangement could leave the plate at
the top of the display. The bottom placement now puts the window's bottom on
`visibleFrame.y` and moves the plate down inside the window with
`Layout.center`, so its visible 24 pt gap above the Dock or screen edge is
unchanged and the window stays on its display. macOS also pins the HUD to the
pointer screen's `NSScreenNumber` (`DisplayTarget::Native`) and sends a rect in
that screen's own top-down points; in Rune's AppKit path this resolves to the
same frame as the global `Primary` rect, so the pin is a consistency change, not
the fix for the jump. The global `Primary` rect remains the fallback when the
screen number cannot be read. Checks:
`hud_placement::tests::the_bottom_window_stays_on_its_own_screen` and
`hud_placement::tests::the_bottom_window_clears_a_dock` cover the geometry. The
panel is not run on a two-display Mac here, so the native trigger is suspected,
not observed.

**Fixed November 10, 2026 (issue 1663):** on Linux Wayland the HUD stopped
appearing after its monitor was removed and added back (a KVM switch, for
example) until Hex restarted. The compositor closes the layer surface with the
output, and Rune hides and drops that overlay on its own while Hex still thinks
the HUD is shown, so no later dictation asked for it again. Each capture's start
now asks for the HUD again, so it reappears on the next dictation, on an output
that exists. Not verified on real Wayland hardware with a monitor
unplugged and re-plugged.

```ts
Settings > Sounds                                           // dictate.sound-set
├── No saved choice -> Classic keys at 50%; an existing choice stays selected
├── Row shows the saved set and volume ("Classic keys · 50%"), or Off -> Opens the Sounds sheet
│   ├── Sound volume -> slider in 5% steps; the value reads as a percent
│   │   ├── Release above 0 -> Save; play the start sound at the new level
│   │   └── Left end -> Sounds off; the last volume is kept
│   ├── Sets -> Classic keys, Kalimba, Click, Soft tone, Wood, Warm synth, Thock
│   │   ├── Each set -> Check on the chosen one, name, what it sounds like, play button
│   │   ├── Play -> Plays its dictation (start, stop, done) without choosing it; again stops it
│   │   └── Press the set -> Save and apply live; play its dictation
│   ├── Any playback -> Stops the one before it (20 ms fade)
│   ├── While Off -> Previews play at 50%; ordinary cues stay silent, and OS mute still applies
│   └── Done / Escape / scrim / leaving the pane -> Stops playback
├── hex settings set sound_theme <classic|signature|click|soft|wood|analog|thock>
│   └── classic -> Classic keys; signature -> Kalimba (same saved values)
├── hex settings set sound_effect_volume <0-1> (0 turns sounds off)
└── Every set -> Same loudness per sound at a given volume
```

The sheet is a modal like the shortcut explainer, opened from a
`value_button` because its choices need room to be heard, not a menu. Linux
and Windows show the same sheet. Checks:
`auditions_play_each_sound_at_its_moment`,
`picker_previews_render_at_the_default_only_while_off` (in-memory PCM, not speakers),
`stopping_an_audition_fades_all_of_it`,
`the_sound_sets_sheet_plays_and_chooses_sets` (Linux),
`sound_volume_slider_sets_the_level_and_zero_turns_tones_off` (Linux),
`the_sounds_sheet_names_its_slider_and_play_buttons`, and the `sound-sets`
and `sound-sets-playing` goldens.

Kalimba (formerly Hex signature) is one kalimba-like FM voice playing one motif,
D-B-A-D (a sixth, since "hex" is six): start D5 to B5 (116 ms), stop B5 to A5
(230 ms), done D6 over A5 (330 ms), error D4
then a minor D4+Bb4 (280 ms), and onboarding success, the whole motif landing
on a D sixth chord (1.1 s), played when the first run reaches Hex is ready. Click is mechanical key clicks, Soft tone warm sine blips in A major,
Wood a soft-mallet marimba with hollow wood blocks for error, and
Warm synth two detuned saws through a closing low-pass filter, and Thock one
mechanical keyboard key, from the team's vote on the start sound (its winner,
an ElevenLabs take kept in `scripts/sounds/thock/`): start is the press, stop
the same key's upstroke, error two keys at once,
twice, and success a run of keys up to a full press; it has no done sound
because the stop already says it. Classic keys uses Hex's original sounds
(two clicks to start, a swish to stop), restored from git;
it has no done tone, errors play macOS Basso as they
did, and onboarding success plays its stop sound (the other sets have their own).
The done sound of every set plays only when the paste lands at least
`DONE_MIN_AFTER_STOP` (2 s) after the stop sound, as after a slow rewrite; the
Sounds sheet's demo still plays it. Checked by
`done_plays_only_after_a_slow_paste` and `done_never_plays_before_a_delayed_stop_tone`.

Each set is a folder in `resources/audio/sounds/` made by
[`scripts/sounds/synth.py`](../../scripts/sounds/synth.py)
(`uv run scripts/sounds/synth.py` rewrites them; signature regenerates
byte-identical). Synthesized sounds are 48 kHz mono WAVs starting on their
first sample; Classic keys keeps its 44.1 kHz stereo, trimmed to start at its first
audible sample. Every sound is normalized to one loudness per kind (start
-25.5 LUFS max momentary, stop and done -27, error -26.5, success
-25), so a volume sounds the same in every set. The original start and stop come
up 2.5 and 3 dB (a soft limiter touches 0.1% of the start's samples). There
is a cancel sound for Toggle's cancel shortcut. Every OS plays the
error sound for a failed dictation or paste (`fail` in `linux/dictation.rs`
and `windows/dictation.rs`), including an empty transcript, which macOS
treats as nothing pasted. Checks:
`bundled_sounds_are_short_and_sound_immediately` (each sound under its length
budget; every start, and every synthesized sound, audible within 1 ms),
`every_set_but_classic_has_every_sound`, `sound_set_offers_every_set`, and
`sound_set_round_trips_by_name_and_index` (picker order, saved IDs, playback tags). The
sounds were checked by waveform, spectrum and loudness only, never played
aloud on a Mac.

Feedback admission is advisory on every platform: a cold audio stack can exceed
the two-second preload timeout, so the recognition worker logs a warning and
continues rather than stopping. The loader thread keeps running and registers
the player when the default output finally opens, restoring tones for the rest
of the session. Linux already logged and continued; the macOS worker now
matches that behavior instead of stopping desktop recognition.

The playback worker never opens the output at startup. It opens the default
output for the first tone, keeps it through an idle grace so bursts of
dictation share a warm device, and releases it after that grace or on the next
observation after sounds turn Off. On macOS the grace is ten seconds: an open
output is a live CoreAudio IO client that coreaudiod services and holds an
idle-sleep assertion for. coreaudiod logged client timeouts against Hex's open
output (#1531), and a shorter grace reduces how long such a client exists.
Ten seconds still covers a quick start-tone to stop-tone dictation, though a
dictation held past about ten seconds pays a cold output open for its stop
tone; the tone is delayed, not dropped. Cold-open time on Bluetooth outputs is
unmeasured. Windows keeps five minutes; Linux releases after one second because
an open output is a listed stream in its sound controls (#720). A per-sink flag
records a fatal stream error (the output became unavailable or invalid);
overload glitches (`Xrun`) never set it. A default-output change does not set it
on macOS, where cpal reports `DeviceChanged` only after the default-output unit
has already rerouted the stream. On Windows cpal's WASAPI backend never
rebinds, so a default-device change ends the stream with `StreamInvalidated`
and counts as fatal, dropping that output so the next tone opens the new
default. The stream error callback may run on a CoreAudio thread, so it only
flips the flag; the worker drops a flagged sink on its next 250 ms observation
or next tone, logs one warning, and lets the next tone open a fresh one. macOS idle-sleep timers count from the last user
input, and a tone implies recent input, so the grace never delays sleep by
itself. A device open
already in progress must return before the worker can observe that change.
Output-open failures retry at most once per two seconds, and a released device
reopens without that backoff. Bundled samples remain decoded in memory. A tone
that arrives after the grace pays a cold device open first; the tone is
delayed, not clipped or dropped. Overlapping tones extend the playing window
rather than shortening it.

**Fixed after 2.3.0:** the start tone used to wait for the 300 ms intentional
hold, then pay rodio's default 50 ms output buffer, so it sounded about 345 ms
after the press (about 375 ms from a cold device) where the Swift app rang on
key-down. The press now requests a provisional tone. The worker opens the
output at once, waits out a 40 ms chord grace (on Kit's Mac about 40% of
discarded presses were modifier chords landing within ~25 ms), then plays
through a 512-frame (~10 ms) buffer: about 50 ms warm or cold on the built-in
speakers. A chord or short tap retracts the tone, dropping it inside the grace
or fading it over 20 ms. Recording mute, media pause, and idle-sleep prevention
still begin only at the 300 ms threshold. Checks:
`provisional_start_sounds_after_the_chord_grace_unless_retracted`,
`retracted_tone_fades_out_without_a_click_or_channel_skew`, and the ignored
`native_start_tone_path_latency` (open-to-presentation timing, with
`HEX_TONE_PATH=legacy` for the old path; route output to a silent device or set
`HEX_TONE_MUTED`). The chord-to-retraction path is checked by reading the code,
not by a physical keyboard run.

**Fixed in 2.1.21:** through 2.1.20 the worker opened the output at startup
and kept it open for as long as sounds were On, so `coreaudiod` held a
`PreventUserIdleSystemSleep` assertion for Hex's PID and an idle Mac never
slept ([#95](https://github.com/anomalyco/hex/issues/95)). 2.1.18 released the
stream only when sounds were Off. Startup admission therefore no longer
reports `could not open the audio output`; a device failure surfaces as a
warning when the first tone plays.
`output_opens_for_a_tone_and_releases_after_the_idle_grace`,
`overlapping_tones_extend_playback_instead_of_truncating_it`, and
`an_errored_sink_is_dropped_and_reopened_on_the_next_tone` check ownership,
grace, drop, and stream-error recovery with a controlled sink;
`failed_output_initialization_retries_with_a_bounded_backoff` checks
failure-to-success recovery without an audio device. The opt-in
`native_output_release_clears_the_idle_sleep_assertion` opens the real default
output and reads `pmset -g assertions`; on September 22, 2026 it observed the
assertion appear for the test PID and clear within a second of release on the
built-in speakers. That is not an installed-app or USB/Bluetooth measurement.
`timed_out_admission_still_publishes_a_usable_player` checks the production
publication path after the admission receiver has gone away. These checks do
not measure the reporter's CoreAudio CPU usage or establish audible playback.

**Contributor-reported September 10, 2026 (PR #84):** a locally built `/Applications/Hex.app`
(approximating 2.1.16 plus this change) was started right after a restart where
the stock build had stopped its desktop recognition worker with
`timed out preloading feedback audio`. The patched build started on the first
attempt: the worker reached `dictation listener started` and
`resolved paste key … paste_key_code=9`, and held-Option dictations pasted into
the focused app. The late-registration path (loader still running when the
admission wait times out) is implemented, but its end-to-end tone recovery has
not yet been observed on hardware;
it is expected behavior, not executed evidence.

Linux now uses the same recording sounds with its own persisted Sound volume
control; see [Linux feedback](README.md#other-platforms-and-consumers) for its
entry points, timing, defaults, and verification limits.

Check: in a debug app, `hex dev hud recording|transcribing|processing|reset`
or the HUD Lab pane drives the real HUD with deterministic state, so
fullscreen and Space transitions can be checked. (The `dictation-hud` preview
that looped the sequence went with GPUI.) This does not prove that actual
capture caused that state.

The macOS HUD is a click-through, nonactivating `NSPanel` with
`CanJoinAllSpaces`, `Stationary`, `IgnoresCycle`, `FullScreenAuxiliary`, and
`CanJoinAllApplications` collection behaviors, the mask Rune sets when it makes
the panel. The cross-application flag explicitly allows the overlay to join
another application's fullscreen Space (#75); panel style flags on an ordinary
`NSWindow` were not sufficient.

Each time the HUD shows, Rune clears and resets those collection behaviors
before ordering the panel in, and orders it out first if it is still shown on
another Space (#1084). Changing the activation policy (the Dock icon follows
Settings) can leave the panel tied to one Space while AppKit still reports the
old mask and the active Space, and re-setting an unchanged mask does nothing.
Rune repairs that only as its panel shows, so Hex also repairs the panel from
the pump (`rune_hud::rehome`, `rune_hud::macos`):

- While the HUD is shown, each pump turn checks whether the panel is on the
  active Space. When a Space switch or a full-screen exit left it behind, Hex
  orders the panel out, orders it back in with `MoveToActiveSpace` in place of
  `CanJoinAllSpaces` (the rest of Rune's mask kept), and then writes the mask
  Rune intends (never the panel's read-back) directly, with no clear first:
  the mask differs from the pulled one, so AppKit applies the write, and a
  clear would leave the shown panel without `FullScreenAuxiliary` for a
  moment. The re-home reorders the panel but leaves Rune's presence state and
  alpha alone. Clearing and re-setting the intended mask alone, as Hex did
  before, did not move a panel stranded on another application's full-screen
  Space while Hex was a Regular (Dock) app, for example with Settings open in
  its own full-screen Space: every attempt failed until the person went back
  to that Space (#2875). The window server applies that
  asynchronously, so an attempt counts only once a later tick confirms it:
  seen on the active Space, it took; still elsewhere after its wait, it failed,
  and that tick tries again. The waits double from 150 ms to at most 3 s
  (150, 300, 600, 1200, 2400, 3000 ms), for at most eight attempts per
  stranding, and the budget resets when the panel is seen on the active Space
  or the HUD hides, so a repair that did not take cannot loop. The log line
  comes from the confirming tick (on the active Space again after N attempts,
  still on another Space with the next wait, or giving up), never from a read
  right after the reorder.
- Every change of the Dock icon's activation policy (the policy follows
  Settings; an open Settings window forces the icon on) marks the panel for one
  repair. A call that leaves the policy as it was, which is the usual case when
  the icon stays on, does not. On the next pump turn a hidden panel only gets
  the mask written again, so a queued hide is not undone and no repair attempt
  is spent; a shown one is ordered out, written, and ordered back in whatever
  AppKit reports. A change that arrives before Rune has made the panel waits
  for it.

The live-text plate beside the HUD is a separate panel and does not get this
repair yet. Not yet observed on hardware, including the `MoveToActiveSpace`
pull from #2875; only the macOS compile and the pure `rune_hud::rehome` unit
tests are checked.

At the top position the HUD sits 6 pt below the menu bar (`rune_hud::hud_placement::TOP_OFFSET`), or below the
notch (`NSScreen.safeAreaInsets`) where a fullscreen Space hides the menu bar
and `visibleFrame` reaches the top of a notched screen. Screens without a notch
and normal Spaces keep their position. Check: `scripts/check
dictation::indicator::tests::top_capsule` covers the math only; placement over a
fullscreen app on a notched Mac is not yet observed.

At the bottom position the plate keeps its 24 pt gap above
`visibleFrame.y` (`rune_hud::hud_placement::BOTTOM_OFFSET`), or the
`labs.hud_bottom_gap` points (0–400, 24 by default) that Labs › HUD height
chooses. A gap of 24 pt or less keeps the window's bottom on the visible
bottom and moves `Layout.center` (24 pt is exactly the old placement), so the
window's transparent shadow padding never hangs onto a display below; a larger
gap raises the window by gap − 24 with the plate at its usual offset inside it,
keeping its shadow padding. The plate only moves up inside the window once the
raised window would reach the visible top (a gap above the visible height
minus 104 pt), which within 0–400 only happens on a very short visible frame,
and placement clamps it under the menu bar or notch.
With Labs › Indicator follows mouse on, either visible position instead puts
the plate just below the pointer (above it near the screen's bottom), inside
the pointer screen's visible frame, while the HUD shows
([labs.md](labs.md)).
The HUD is
also pinned to the pointer screen's `NSScreenNumber` with a display-local rect;
that resolves to the same frame as the global `Primary` rect, so the pin is
consistency only, and `Primary` remains the fallback when the number is
unavailable. Checks: `hud_placement::tests::the_bottom_window_stays_on_its_own_screen`,
`hud_placement::tests::the_bottom_window_clears_a_dock`,
`hud_placement::tests::the_default_bottom_gap_places_exactly_as_before`,
`hud_placement::tests::a_small_bottom_gap_sits_inside_the_window`,
`hud_placement::tests::a_tall_bottom_gap_raises_the_window_and_keeps_the_gap_exact`,
`hud_placement::tests::a_gap_that_reaches_the_visible_top_keeps_the_plate_inside`,
`hud_placement::tests::a_raised_bottom_gap_works_on_a_display_below_the_primary`,
and `hud_placement::tests::a_huge_bottom_gap_keeps_the_plate_inside_the_visible_frame`
cover the pure geometry; the two-display panel and a raised gap on a Mac are
not yet observed.

### Dot scope

The HUD is Dot scope on every OS ([rune_hud/dot_scope.rs](../../src/rune_hud/dot_scope.rs),
`dot_scope_fragment` in [rune_hud.wgsl](../../src/rune_hud.wgsl), drawn by
a Rune overlay). Its surface uses the dark palette in either OS appearance,
from the first visible frame through listening, processing, completion, and
failure. The Sounds and onboarding previews use the same renderer; their
surrounding windows keep their normal appearance. It was the `dot-scope` experiment (#264) until 2026-10-29,
when it replaced the glossy capsule, which Omarchy users on X called a
"static red thingy"; the capsule's shader and HUD Lab styles are deleted. It is the t422 prototype's look A with its values.
Linux and Windows draw it in a 304×80 pt window at the HUD's edge (no
menu-bar or notch placement), on the display under the pointer when the
capture starts, as macOS does (#486; `rune_hud::display`). Windows and X11
read the pointer and pick its monitor; Windows keeps it inside that
monitor's work area and draws it at that monitor's scale. A layer-shell
surface pins no output, so niri, Sway and Hyprland put it on the focused
output. GNOME and KDE on Wayland keep the primary display; on X11 they
follow the pointer like any other X11 desktop (#1200; check
`only_gnome_and_kde_on_wayland_keep_the_primary_display`, not run on a
two-monitor GNOME X11 session). On Windows and X11, while
the HUD shows it checks the pointer's display every 250 ms (`Hud::follow_pointer`,
Rune's `refollow_pointer`), and the HUD and live text move there, without
animating or taking focus, once two checks in a row find the pointer on the
same other display (250–500 ms), so a pointer on a display's edge doesn't
flip it between them (#807). A position change
or the next capture places it again (tested by reading the code only, not on
multi-monitor hardware). On Windows the window is a topmost,
click-through tool window with no redirection bitmap, drawn through
DirectComposition. Rune shows and hides it with Win32 calls alone and
re-asserts its styles on each show; winit never sees its visibility. The
click-through style makes it a layered window, which Windows composes only
once it has layered attributes; Rune gives it opaque ones (5778a3a3). Only
a DX12 DirectComposition swapchain composites alpha on Windows: a Vulkan
surface is a swapchain on the HWND, which this window shows black (#499) or
not at all (#510, a hybrid laptop where the integrated GPU's Vulkan driver
claimed premultiplied alpha). Rune draws transparent Windows surfaces only
through DX12, on the lowest-power adapter that drives a display, and fails
the overlay when none can (93c7a04b; from reading the code and Windows' rules, not yet observed on
Windows). If the window, its GPU surface or the show fails (including a
cloaked window), Rune reports why (`OverlayHandle::failure`). Hex logs the
HUD's surface (backend, adapter, alpha mode) once, and treats a dictation
start whose HUD presents no frame within 1.5 s as a failure too. Each
failure is logged as an error in process.log once per reason, and Settings
shows it as the listener's warning (`HudSender::failure`). Each start that
isn't Hidden opens a fresh first-frame attempt, unless the HUD is backing off
a failed show (below): its own present baseline and clock, its own one
recovery hide, and no inherited no-frame decision, so a previous attempt's
reason can stay in Settings without hiding the new one, and a second start
while the first still runs restarts the attempt. The attempt opens where the
show is requested, in `Hud::handle` on Rune's thread, which shares one `Watch`
with the sender; not where the listener sent the start. That keeps the
listener thread and the event queue out of the budget, so the 1.5 s measures
the show Rune runs rather than the wait in front of it (the start's `show` is
itself a queued request, applied a turn later). It does not make a slow show
fast. Rune's 600 to 850 ms is making a new device (adapter enumeration, the
device and its pipelines); a surface on a device another surface already holds
presents its first frame in about 16 ms. The window and swapchain are made for
each show either way, since Windows' zero idle gives them back on every hide
(#1308, #1359, #1793). Rune is also where the rest of that cost comes from:
`prepare` can block the loop thread while the device Rune is making on
`warm_gpu`'s thread is taken (`render/warm.rs`'s
`take` waits on the `Making` state), the HUD's device is parked only when
nothing else holds it (`Overlay::park`'s `Arc::try_unwrap`), and a surface
that draws with the app's pooled device makes a new `Renderer` per show, which
is a new `DeviceKey` and so a new painter here (`Painter`, 75 to 115 ms). The
holder can be any window or overlay on that pool, the HUD's own live-text
overlay included. Fixing that needs a Rune change: let an overlay keep its own
parked device, and never block a show on a device being made.
The attempt hides the overlay at once (the immediate hide, not the exit fade,
which itself needs a frame) when it presents no frame after 1.5 s; Rune's
overlay failure is reported as the reason but never hides on its own, since a
failed overlay presents nothing and the frame-less check covers it. That
clears the HUD's shown state and lets Rune give its window and GPU surface
back (Windows' zero idle parks both). Each attempt hides at most once. The
hide is queued for Rune's thread, so it carries the attempt and the present
count it was decided with and does nothing if a start opened a later attempt
or a frame presented since: a hide decided for a HUD that was only late never
takes away one that is up.

A frame-less attempt also backs the HUD off, so a GPU that can't present one
(the discrete GPU a game saturates, a lost device) is not asked to make a new
window, swapchain and device on every dictation: no show starts for
`HUD_BACKOFF` (one minute), doubled for each further attempt in a row that
presents nothing, up to `HUD_BACKOFF_MAX` (30 minutes). Only an attempt whose
own resolve sees a frame resets it, so the next failure starts from a minute
again. A first frame that arrives after its attempt already resolved
frame-less keeps the backoff for later dictations — the slow show is the cost
being avoided — but the HUD it put up stays for that recording: a blocked show
only stops Hex from creating one, and never hides a HUD that is up. A blocked
start still asks Rune to place the overlay and hides once, since it clears
`shown` first; that hide builds no window, swapchain or device. The gate is
`Hud::show`, shared by the start, the recording's meter re-ask and a
position change, and no attempt opens while the HUD backs off: Hex logs one
warning with the cooldown when a backoff starts, and Settings keeps the last
failure's reason meanwhile. A recording whose own attempt presented nothing
gets no further show either, so a failed HUD is not rebuilt mid-dictation.
This is Hex's own bound on how often the HUD is rebuilt, not a fix for the
blocking itself: Rune still waits on the device and the swapchain on the loop
thread and needs a change there (above). Every
start also asks Rune for the HUD again, on macOS, Windows, and Linux, clearing
`shown` first. `shown` is Hex's record of a request, not of Rune's state: it
is set before Rune applies the show, and `show_fading` gives up when the window
or surface it has to make fails. A `ShowWindow` Windows leaves cloaked is the
other reason not to trust it, but re-asking does not help there: Rune ignores a
show while it counts the overlay shown, so only the 1.5 s recovery hide, and
the rebuild once the backoff allows one, get a cloaked or stuck surface back.
What re-asking does recover is a show that failed in setup, one Hex hid, a
layer surface the compositor closed (#1663), and on macOS an overlay Rune hid
because its surface wouldn't reconfigure or its GPU device was lost, which is
also a show that re-applies the panel's collection behaviors and orders it
back in. Rune's show is a no-op while the overlay is visible, so the ask costs
nothing and cannot flicker or make a second panel; `fade_out` and `hide` both
clear `shown`, so a start during the exit fade already reached Rune before
this. A panel that AppKit itself orders out while Rune still counts the
overlay shown is not repaired by the ask (Rune ignores a show then), and the
pump's `rehome` leaves a panel it finds hidden alone. Rune counts it shown but
occluded, so frames don't step and `fade_out` never runs: it can stay missing
until Hex restarts (unproven on hardware). On Windows, while a recording runs,
the HUD also asks on its own: a recording's own events are meters, so once its
frames have stopped for `RESHOW_AFTER` (250 ms) it clears `shown` and asks.
That is one ask per recording, and one whose attempt already presented nothing
gets none: with the backoff, a HUD that can never show is not rebuilt on every
meter. Checked by `rune_hud::tests`' first-frame, backoff and recovery tests
(`a_frame_less_start_hides_once`,
`a_new_start_does_not_hide_on_the_previous_reason`,
`a_second_start_while_pending_restarts_the_attempt`,
`an_overlay_failure_never_hides_on_its_own`, `an_attempt_hides_only_once`,
`the_next_start_hides_again_after_a_hide`,
`a_stale_attempts_hide_leaves_a_newer_start_alone`,
`a_hide_is_dropped_when_a_frame_presented_after_the_poll`,
`a_failed_show_backs_off_for_a_minute`,
`show_is_skipped_while_backing_off_and_allowed_after`,
`consecutive_failures_double_up_to_thirty_minutes`,
`a_success_resets_the_backoff`,
`a_failed_attempt_gets_no_second_show_in_its_capture`,
`a_backing_off_hud_still_reports_its_last_failure`,
`a_late_first_frame_keeps_its_backoff_and_its_hud`,
`a_blocked_show_keeps_a_hud_that_is_up`, and
`a_recording_asks_again_only_when_its_frames_stop`), and
`only_the_recording_phase_is_recording` in `dictation::indicator` pins the one
phase a re-ask may act on, not on Windows hardware. The `Hud`-level gates
(`Hud::show_blocked`, the blocked show's `shown` guard, and the meter re-ask's
order) are Windows-only and not unit-tested; only `FirstFrame`'s decisions are,
on every OS.
Every OS takes dark or light and Reduce Motion from Rune, and loads
`dot-scope.json` at launch.
Windows and Linux drop the HUD's painter, and its buffers, bind group and
pipeline, once Rune's own hold on the device would end: five minutes after
the HUD hides on Windows, ten on Linux (Rune's surface idle plus the five
minutes it then parks the device), and also when the indicator is set to
Hidden while the HUD shows; macOS keeps it. The GPU device itself frees only
once Rune's parked device also expires, and on Wayland layer-shell Rune keeps
its own device regardless. The memory drop is not yet measured on a real
Windows machine (#1431).

On Windows every overlay, the HUD included, waits for room in its swap chain
before it presents, as a window does: Rune #985 defers the frame until the
chain has room, then draws it, which bounds the frames in flight.
Before it, a moving HUD drew, submitted and presented as fast as the loop
turned, and the swap chain's queue of presented but unretired frames grew,
with whatever each queued frame held: memory grew by about 100 MB/s to 5+ GB
on an NVIDIA card (#1796). Hex still caps the HUD's frame rate on top of that
wait:
`HudCompositor::animating` says the HUD is not display-paced, and `poll`
(`rune_hud/windows_pacing.rs`) asks Rune for its next frame `HUD_FRAME` later,
a fixed ~60 Hz timer rather than the display's refresh. It asks only while the
HUD moves and either a frame has drawn since the last poll or one drew within
`RESHOW_AFTER` (250 ms); a frame drawn since the last poll keeps the timer
going after a stall, since Rune polls before the frame's render. A show that
draws nothing therefore stops the timer instead of turning the loop with Hex
idle. A meter no longer forces a frame of its own: a recording sends one with
each audio chunk, about 100 a second, and while the timer is armed it takes
the timer's next frame (`meter_update`), since the view reads no loudness.
When the timer is not armed, the meter's update draws one frame, and the frame
it draws lets the poll after it arm the timer again. Checked by
`rune_hud::tests`
(`an_armed_timer_draws_for_meters_and_a_stopped_one_lets_a_meter_draw`,
`the_timer_arms_from_a_start_and_stops_when_frames_stop`, and
`a_frame_drawn_since_the_last_poll_keeps_the_timer_armed`) on every OS, and by
Linux and macOS CI. Pull-request Windows CI only compiles; the Windows tests
run in the dispatched Check Windows workflow. The growth was measured on an
NVIDIA card; a memory sample with #985 on a real Windows machine is still the
fix's confirmation.

Each chunk's meter removes the chunk's mean before measuring RMS and peak, so
a microphone's DC offset (a Ryzen built-in digital microphone, #841) never
reads as loudness; the dictation silence gate and the meeting pause detector
remove it the same way.

```ts
Dot scope                                    // dot_scope
├── Recording -> A scanner unfolds a resting braid; the voice's level widens it
│   ├── Auto level (default) -> 24 dB below the recent peak (3 s release),
│   │   at least 16 dB above the room and the −60 dB noise floor   // AutoLevel
│   ├── Auto level off -> Fixed RMS window, −40 to −10 dB
│   └── Warm pearl; history travels out from the centre; phosphor tail 0.6 s
├── Locked / hands-free -> Same as recording; the HUD draws no lock
├── Transcribing / Processing -> Processing look, at least 200 ms so a fast
│   transcription still shows it (PROCESSING_MIN_DURATION):
│   ├── Flow (default) -> The braid keeps turning; bands of light travel right
│   ├── Pulse -> Rings swell in at the middle and travel out
│   └── Sweep -> Braid irons flat; a cool beam sweeps 76 pt (round 1)
├── Completed -> Every look clears from the middle out (0.3 s; Sweep's
│   beam fades where it was and its dark field shows only the two fronts);
│   100 ms in, the HUD (or island) collapses, so the two end together
├── Failed -> Coral for 0.6 s, then fades
├── Cancelled / discarded -> Fades at once
├── Reduce Motion -> A still braid; opacity fades only
├── Dark / light -> Read from AppleInterfaceStyle at each capture start
└── Queued jobs -> Not drawn                // gap
```

The simulation steps at a fixed 240 Hz, so any frame rate draws the same
picture. Placement ([rune_hud/hud_placement.rs](../../src/rune_hud/hud_placement.rs), pure
geometry the capture capsule can reuse) puts it on the screen with the
pointer:

```ts
Placement                                     // rune_hud::hud_placement::place
├── Below the menu bar (default) -> 6 pt under the menu bar; at the bottom,
│   24 pt above the Dock or the screen's edge, with the 320×128 pt window's
│   bottom on the visible bottom and the plate moved down inside it
├── In the menu bar -> A plate fitted to the bar's height, centred on a flat
│   screen, just right of the notch on a notched one
├── From the notch -> A black island grows out of the notch, 28 pt wider
│   each side (Island past the notch, 0–60 pt), and shrinks back into it;
│   the field fills it at the same dot spacing (more columns), inset 7 pt
│   all round with corners that follow the island's, snapped to whole
│   columns so the dots sit as far from the sides as from the top and
│   bottom; In the menu bar on a flat screen
├── Pretend notch -> Draws the island from a 185 pt notch on a flat screen
└── Over the menu bar -> Window level NSStatusWindowLevel + 1, click-through
```

The window is 320×128 pt so the widest plate, its shadow, and the widest
island fit. At the bottom, the window's bottom edge sits on `visibleFrame.y`
and `Layout.center` moves the plate down inside it by the shadow padding, so
the window never crosses onto a display below. Notch metrics come from `safeAreaInsets.top` and
`auxiliaryTopLeftArea`/`auxiliaryTopRightArea`; the bar's height from
`NSStatusBar.systemStatusBar.thickness`. HUD Lab (`mac-hud-lab` scene)
tunes it live:

```ts
HUD Lab
├── Open -> The HUD shows a demo: Recording follows a synthetic voice
├── Move a slider -> Applies live to whatever the HUD shows, a real
│   dictation included; the demo doesn't restart
├── Recording / Transcribing / Processing -> Restarts the demo in that state
├── Processing, Placement, Pretend notch, Auto level, Island past the notch
│   -> Apply live
├── Save -> Writes dot-scope.json in Application Support; the HUD loads it at launch
├── Copy values -> The same JSON; Reset -> the prototype's values
└── Leave the pane or close the window -> The demo hides; unsaved values
    stay on the HUD until Hex restarts
```

Hex meters no spectrum, so the prototype's band emphasis is the same for
every component.

Check: `scripts/check rune_hud::dot_scope` (defaults, knobs, frame-rate independence,
Reduce Motion, the stages, auto level, each processing
look settling dark), `scripts/check dictation::indicator` (phases, the
processing minimum, failure and cancel, a hot microphone still moving),
`scripts/check rune_hud::hud_placement` (each placement on flat and notched screens),
and `rune_hud::tests::rune_hud_frames` (ignored; renders a fixed
dictation through the real shaders offscreen into PNG frames, with
`HEX_HUD_TUNING` for the look and placement over a pretend 14-inch MacBook
Pro's menu bar). On 2026-10-28 its Dot scope and notch frames matched the
retired Metal HUD's render of the same inputs on hailmary to within 3/255
per channel; on 2026-10-29 a headless capture on apollo showed recording,
processing, and done after Dot scope became the default.
Not yet observed on a real notched display, over a fullscreen app, or with
a hidden menu bar.

Hex itself never activates on paste. Another app's modifier-tap hotkey once
switched Spaces before the paste; the [chord breaker](#hold-and-short-taps)
keeps a held bare-modifier dictation from reading as a tap.

**Observed September 14, 2026:** the unmodified HUD was not found on screen over
a native fullscreen TextEdit fixture. Changing only the window class to
`NSPanel` did not produce a visible HUD in the initial check. The candidate with
`CanJoinAllApplications` and the repeating fixture visibly showed the red HUD
over fullscreen TextEdit, captured through Cua Driver. This was a debug preview
with no microphone capture, not a signed installed-app or multi-display test.
Kit independently confirmed the repeating candidate was visible in fullscreen.

**Combined verification September 14, 2026:** 468 Rust tests passed with ten
native/opt-in checks ignored, plus all twelve keyboard-layout child scenarios
in debug and release. Strict all-target/all-feature Clippy, 46 command-SDK tests,
and the command-SDK build passed. The native preview also built successfully.
These checks preceded the app release.

**2.1.18 candidate verification September 14, 2026:** the optimized suite passed
all 468 Rust tests and twelve keyboard-layout child scenarios; ten opt-in checks
were skipped. Strict release all-target/all-feature Clippy and app-identity
fixtures passed. The signed, notarized bundle's isolated HUD preview was visibly
present over native fullscreen TextEdit. This exercises the packaged renderer,
not microphone capture or an installed-app update. The preview and disposable
TextEdit process were stopped afterward.

## Gaps And Constraints

- **Physical input:** Fn/Globe, assistive input, remapped modifier sides, and
  cross-tap delivery ordering need their own native evidence. A passing Option
  fixture does not cover every binding. See [shortcut recovery](recovery.md).
- **Full user path:** source connections and individual checks do not prove the
  complete path on a user's Mac. Retain action-to-result evidence for hold,
  lock, Escape passing through, and a second capture during older processing in a controlled
  target app. Observe insertion and input responsiveness, not just the HUD.
- **Microphone modes:** verify onset and idle closure separately for Keep ready
  and Release when idle on an identified device. The macOS microphone indicator
  while Keep ready is idle is expected, not proof of recording.
- **Streaming:** `dictate.streaming` has benchmark, synthetic, and Linux CI
  (CPU-forced) evidence only. Real microphones, room noise, Bluetooth inputs,
  and a physical shortcut on a Mac or a Linux GPU have not been observed with a
  live stream.
- **M5-class Metal:** macOS `main` sets `GGML_METAL_TENSOR_DISABLE` before any
  backend or thread starts, because ggml's Metal tensor-API kernels (which it
  enables by itself on M5/M6/A19/A20 GPUs) give wrong results there, so every
  GGUF model transcribed to empty or garbage text (#1965). This build has not
  been run on an M5 Mac; the evidence is the reporter's
  `GGML_METAL_TENSOR_DISABLE=1 hex transcribe` run. Ignored model tests and
  `scripts/dictation-corpus.sh` run under the test harness's own `main`, so set
  the variable yourself when running them on an M5.
- **Paste consumption:** current paste policy waits a fixed interval rather than
  acknowledging target consumption. Internal ordering does not establish
  correctness for an arbitrarily slow target application.
- **Native checks require deliberate setup:** permissions, model, keyboard,
  microphone, output device, and a disposable text target must be recorded. This
  map does not authorize operating the installed app or injecting global input.
