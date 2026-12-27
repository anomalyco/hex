//! A modifier the shortcut doesn't name joining a modifier-only hold.
//!
//! The Windows default is one key alone (Left Alt, #2278), so Alt-then-Ctrl
//! on the way to Paste Last's Ctrl+Alt+V, or Alt+Shift for Windows' own
//! input-language switch, is another application's chord from that press on
//! when it joins in the hold's first moments; later it keeps recording, as on
//! macOS (#3481). It takes the hold away like any key joining it, Toggle must not lock the
//! cancelled press, and Alt's release is the app's: nothing was swallowed
//! that would read as a lone Alt tap, unless Hex later swallows a key of this
//! chord (Paste Last's V re-arms the mask).
//!
//! These drive the real hook state machine through `process_button`, whose
//! `key_held` lookup stands in for the physical keys a test cannot press.

use std::sync::mpsc::Receiver;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU,
    VK_RSHIFT, VK_RWIN, VK_SHIFT,
};

use super::super::modifiers::LeftControl;
use super::super::{
    CALLBACK_STATE, CaptureState, Disposition, HotkeyAction, HotkeyEvent, WindowsHotkey,
    process_button, virtual_key,
};
use super::{callback_state_value, state_lock};
use crate::app_settings::ModifierSide;

/// The physical keys a test holds, as `ModifierState::read` asks for them.
#[derive(Clone, Copy, Default)]
struct Keys {
    left_control: bool,
    right_control: bool,
    left_alt: bool,
    right_alt: bool,
    left_shift: bool,
    right_shift: bool,
    left_windows: bool,
    right_windows: bool,
}

impl Keys {
    /// What `GetAsyncKeyState` would answer; a side-less code is its left key,
    /// as `ModifierState::update` reads it.
    fn is_down(&self, key: u16) -> bool {
        match key {
            VK_LCONTROL | VK_CONTROL => self.left_control,
            VK_RCONTROL => self.right_control,
            VK_LMENU | VK_MENU => self.left_alt,
            VK_RMENU => self.right_alt,
            VK_LSHIFT | VK_SHIFT => self.left_shift,
            VK_RSHIFT => self.right_shift,
            VK_LWIN => self.left_windows,
            VK_RWIN => self.right_windows,
            _ => false,
        }
    }

    fn set(&mut self, key: u16, is_down: bool) {
        match key {
            VK_LCONTROL | VK_CONTROL => self.left_control = is_down,
            VK_RCONTROL => self.right_control = is_down,
            VK_LMENU | VK_MENU => self.left_alt = is_down,
            VK_RMENU => self.right_alt = is_down,
            VK_LSHIFT | VK_SHIFT => self.left_shift = is_down,
            VK_RSHIFT => self.right_shift = is_down,
            VK_LWIN => self.left_windows = is_down,
            VK_RWIN => self.right_windows = is_down,
            _ => {}
        }
    }
}

/// The hook as the listener installs it for one modifier-only binding, with
/// the keys a test holds and the events it sends.
struct Rig {
    keys: Keys,
    events: Receiver<HotkeyEvent>,
    at: u32,
}

impl Rig {
    fn keyless(binding: WindowsHotkey, paste_last: Option<WindowsHotkey>, toggle: bool) -> Self {
        Self::keyless_shared(binding, paste_last, toggle, false)
    }

    /// [`Rig::keyless`] with Labs › Share shortcut set as `share`.
    fn keyless_shared(
        binding: WindowsHotkey,
        paste_last: Option<WindowsHotkey>,
        toggle: bool,
        share: bool,
    ) -> Self {
        let (mut state, events) = callback_state_value(binding, share);
        // A modifier-only binding has no key for the hook to watch.
        state.trigger_vk = None;
        if let Some(paste) = &paste_last {
            state.paste_last = Some(paste.clone());
            state.paste_trigger_vk = paste.key.as_deref().and_then(|key| virtual_key(key).ok());
        }
        state.capture = CaptureState::new(toggle);
        *CALLBACK_STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(state);
        Self {
            keys: Keys::default(),
            events,
            at: 1_000,
        }
    }

    fn down(&mut self, key: u16) -> Disposition {
        self.step(key, true)
    }

    fn up(&mut self, key: u16) -> Disposition {
        self.step(key, false)
    }

    fn step(&mut self, key: u16, is_down: bool) -> Disposition {
        self.at += 100;
        let keys = &self.keys;
        let handled = process_button(
            u32::from(key),
            LeftControl::Other,
            is_down,
            self.at,
            |held| keys.is_down(held),
        );
        self.keys.set(key, is_down);
        handled.disposition
    }

    fn next(&mut self) -> Option<HotkeyAction> {
        self.events.try_recv().ok().map(|event| event.action)
    }

    fn capture_locked(&self) -> bool {
        CALLBACK_STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .is_some_and(|state| state.capture.is_locked())
    }

    fn dirty(&self) -> bool {
        CALLBACK_STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .is_some_and(|state| state.dirty)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        CALLBACK_STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
    }
}

/// Left Alt (the default) does not survive Shift: the hold is Windows'
/// input-language switch, so it cancels, and Alt's release is the app's.
#[test]
fn a_modifier_outside_the_hold_cancels_it_without_a_mask() {
    let _state = state_lock();
    let mut rig = Rig::keyless(WindowsHotkey::default(), None, false);
    assert_eq!(rig.down(VK_LMENU), Disposition::Pass);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));

    assert_eq!(
        rig.down(VK_LSHIFT),
        Disposition::Pass,
        "Shift reaches the app, so the layout switches"
    );
    assert_eq!(rig.next(), Some(HotkeyAction::Cancel));
    assert!(!rig.capture_locked(), "a cancelled hold locks nothing");

    // Nothing was swallowed in this chord, so the Alt release passes with no
    // VK 0xE8 mask key ahead of it.
    assert_eq!(rig.up(VK_LMENU), Disposition::Pass);
    assert_eq!(rig.next(), None, "a cancelled hold finishes nothing");
    assert!(!rig.dirty(), "the chord leaves the shortcut pressable");
}

/// Past the chord window a click or an extra modifier joining Left Alt keeps
/// recording, as on macOS, and Alt's release finishes the dictation (#3481).
/// Alt+Click right after the press is still another app's chord.
#[test]
fn a_click_or_modifier_past_the_chord_window_keeps_the_hold() {
    const LEFT_BUTTON: u16 = 0x01;
    let _state = state_lock();
    let mut rig = Rig::keyless(WindowsHotkey::default(), None, false);
    assert_eq!(rig.down(VK_LMENU), Disposition::Pass);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));
    rig.at += 300;

    assert_eq!(rig.down(LEFT_BUTTON), Disposition::Pass, "the click lands");
    assert_eq!(rig.up(LEFT_BUTTON), Disposition::Pass);
    assert_eq!(rig.next(), None, "the click keeps recording");
    assert_eq!(
        rig.up(VK_LMENU),
        Disposition::Mask,
        "Alt's release never opens the app's menu bar"
    );
    assert_eq!(rig.next(), Some(HotkeyAction::Finish));
    drop(rig);

    let mut rig = Rig::keyless(WindowsHotkey::default(), None, false);
    rig.down(VK_LMENU);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));
    rig.at += 300;
    assert_eq!(rig.down(VK_LSHIFT), Disposition::Pass);
    assert_eq!(rig.next(), None, "a late modifier keeps recording");
    rig.up(VK_LSHIFT);
    rig.up(VK_LMENU);
    assert_eq!(rig.next(), Some(HotkeyAction::Finish));
    drop(rig);

    let mut rig = Rig::keyless(WindowsHotkey::default(), None, false);
    rig.down(VK_LMENU);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));
    assert_eq!(rig.down(LEFT_BUTTON), Disposition::Pass);
    assert_eq!(
        rig.next(),
        Some(HotkeyAction::Cancel),
        "Alt+Click is a chord"
    );
    rig.up(LEFT_BUTTON);
    assert_eq!(rig.up(VK_LMENU), Disposition::Pass);
    assert_eq!(rig.next(), None);
}

/// Toggle mode must not lock the capture the joining modifier cancelled.
#[test]
fn a_joining_modifier_never_locks_a_toggle_capture() {
    let _state = state_lock();
    let mut rig = Rig::keyless(WindowsHotkey::default(), None, true);
    assert_eq!(rig.down(VK_LMENU), Disposition::Pass);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));
    assert_eq!(rig.down(VK_LWIN), Disposition::Pass, "Win stays Windows'");
    assert_eq!(rig.next(), Some(HotkeyAction::Cancel));
    assert_eq!(rig.up(VK_LMENU), Disposition::Pass);
    assert_eq!(rig.next(), None);
    assert!(
        !rig.capture_locked(),
        "a cancelled Toggle press must not stay locked and recording"
    );
}

/// Left Alt on the way to Paste Last's Ctrl+Alt+V hands the hold over: the
/// dictation cancels and the paste still fires, however long Alt was held.
#[test]
fn ctrl_after_alt_leaves_paste_last_to_fire() {
    ctrl_after_alt_leaves_paste_last_to_fire_after(0);
    ctrl_after_alt_leaves_paste_last_to_fire_after(2_000);
}

fn ctrl_after_alt_leaves_paste_last_to_fire_after(held_ms: u32) {
    let _state = state_lock();
    let paste = WindowsHotkey {
        control: Some(ModifierSide::Either),
        windows: None,
        alt: Some(ModifierSide::Either),
        shift: None,
        key: Some("v".into()),
    };
    let mut rig = Rig::keyless(WindowsHotkey::default(), Some(paste), false);
    assert_eq!(rig.down(VK_LMENU), Disposition::Pass);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));
    rig.at += held_ms;

    assert_eq!(rig.down(VK_LCONTROL), Disposition::Pass);
    assert_eq!(rig.next(), Some(HotkeyAction::Cancel));
    assert!(
        !rig.dirty(),
        "the paste's own chord must not read as a dirty press"
    );

    let v = u16::try_from(virtual_key("v").unwrap()).unwrap();
    assert_eq!(rig.down(v), Disposition::Suppress, "Hex's paste key");
    assert_eq!(rig.next(), Some(HotkeyAction::PasteLast));
    assert_eq!(rig.next(), None);
    rig.up(v);
    rig.up(VK_LCONTROL);
    // The V this chord swallowed makes Alt's release mask, so the app reads
    // a chord rather than a lone Alt tap (#1254).
    assert_eq!(rig.up(VK_LMENU), Disposition::Mask);
    assert_eq!(rig.next(), None, "no dictation finishes or pastes");
}

/// A modifier the chord names is part of the shortcut, in either order: it
/// never cancels the hold.
#[test]
fn modifiers_the_chord_names_never_cancel_it() {
    let _state = state_lock();
    let ctrl_alt = WindowsHotkey {
        control: Some(ModifierSide::Either),
        windows: None,
        alt: Some(ModifierSide::Either),
        shift: None,
        key: None,
    };

    // Ctrl, then Alt.
    let mut rig = Rig::keyless(ctrl_alt.clone(), None, false);
    assert_eq!(rig.down(VK_LCONTROL), Disposition::Pass);
    assert_eq!(rig.next(), None, "an incomplete chord presses nothing");
    rig.down(VK_LMENU);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));
    rig.up(VK_LMENU);
    assert_eq!(rig.next(), Some(HotkeyAction::Finish));
    drop(rig);

    // Alt, then Ctrl.
    let mut rig = Rig::keyless(ctrl_alt, None, false);
    rig.down(VK_LMENU);
    assert_eq!(rig.next(), None, "an incomplete chord presses nothing");
    rig.down(VK_LCONTROL);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));
    rig.up(VK_LCONTROL);
    assert_eq!(rig.next(), Some(HotkeyAction::Finish));
}

/// Labs › Share shortcut passes a modifier-only shortcut's lone Alt release
/// on to the app, but a key Hex swallowed in the chord (Paste Last's V) still
/// masks it, or the release would open the app's menu bar (#3253).
#[test]
fn a_shared_shortcut_still_masks_alt_after_a_swallowed_key() {
    let _state = state_lock();
    let paste = WindowsHotkey {
        alt: Some(ModifierSide::Either),
        key: Some("v".into()),
        ..WindowsHotkey::default()
    };
    let mut rig = Rig::keyless_shared(WindowsHotkey::default(), Some(paste), false, true);
    assert_eq!(rig.down(VK_LMENU), Disposition::Pass);
    assert_eq!(rig.next(), Some(HotkeyAction::Start));
    assert_eq!(
        rig.up(VK_LMENU),
        Disposition::Pass,
        "a shared modifier-only release reaches the app"
    );
    assert_eq!(rig.next(), Some(HotkeyAction::Finish));

    rig.keys.set(VK_LMENU, true);
    let v = u16::try_from(virtual_key("v").unwrap()).unwrap();
    assert_eq!(rig.down(v), Disposition::Suppress, "Hex's paste key");
    assert_eq!(rig.next(), Some(HotkeyAction::PasteLast));
    rig.up(v);
    assert_eq!(rig.up(VK_LMENU), Disposition::Mask);
}

/// A key released while a settings chord capture inhibits the hook never
/// reaches its flag, so entering the capture clears them all: the next press
/// is a press again, not a swallowed release (#3253).
#[test]
fn inhibiting_shortcuts_forgets_every_held_key() {
    let _state = state_lock();
    let mut rig = Rig::keyless(WindowsHotkey::default(), None, false);
    let a = u16::try_from(virtual_key("a").unwrap()).unwrap();
    if let Some(state) = CALLBACK_STATE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
    {
        state.annotate = Some(WindowsHotkey {
            control: Some(ModifierSide::Either),
            alt: None,
            key: Some("a".into()),
            ..WindowsHotkey::default()
        });
        state.annotate_trigger_vk = Some(u32::from(a));
    }
    rig.keys.set(VK_LCONTROL, true);
    assert_eq!(rig.down(a), Disposition::Suppress);
    assert_eq!(rig.next(), Some(HotkeyAction::Capture));

    super::super::set_capture_inhibited(true);
    assert_eq!(rig.next(), Some(HotkeyAction::CaptureUp));
    assert_eq!(rig.up(a), Disposition::Pass, "the capture sees every key");
    super::super::set_capture_inhibited(false);
    {
        let guard = CALLBACK_STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let state = guard.as_ref().expect("installed");
        assert!(
            !state.annotate_trigger_down
                && !state.cancel_down
                && !state.model_switch_down
                && !state.drawing_escape_down
                && !state.mask_release
        );
    }

    assert_eq!(rig.down(a), Disposition::Suppress);
    assert_eq!(
        rig.next(),
        Some(HotkeyAction::Capture),
        "the next press fires again"
    );
}

/// Labs › Share shortcut passes Dictate without processing's key on to the
/// app like the main shortcut's, so a Discord Push to Mute on the same chord
/// still fires, and an Alt chord's release is left to the app with it
/// (#4527). Sharing off, the key stays Hex's and Alt's release is masked.
#[test]
fn a_shared_shortcut_passes_dictate_without_processing_on() {
    let _state = state_lock();
    let space = u16::try_from(virtual_key("space").unwrap()).unwrap();
    for (modifier, share) in [
        (VK_LCONTROL, true),
        (VK_LCONTROL, false),
        (VK_LMENU, true),
        (VK_LMENU, false),
    ] {
        let alt = modifier == VK_LMENU;
        let raw = WindowsHotkey {
            control: (!alt).then_some(ModifierSide::Either),
            alt: alt.then_some(ModifierSide::Either),
            key: Some("space".into()),
            ..WindowsHotkey::default()
        };
        let main = WindowsHotkey {
            shift: Some(ModifierSide::Either),
            ..raw.clone()
        };
        let (mut state, events) = callback_state_value(main, share);
        state.raw = Some(raw);
        state.raw_trigger_vk = Some(u32::from(space));
        *CALLBACK_STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(state);
        let mut rig = Rig {
            keys: Keys::default(),
            events,
            at: 1_000,
        };
        let key = if share {
            Disposition::Pass
        } else {
            Disposition::Suppress
        };
        // Held without its event, which would warm the HUD's GPU.
        rig.keys.set(modifier, true);
        assert_eq!(rig.down(space), key, "{modifier:#x} shared: {share}");
        assert_eq!(rig.next(), Some(HotkeyAction::Start));
        assert_eq!(rig.up(space), key, "{modifier:#x} shared: {share}");
        assert_eq!(rig.next(), Some(HotkeyAction::Finish));
        let release = if alt && !share {
            Disposition::Mask
        } else {
            Disposition::Pass
        };
        assert_eq!(rig.up(modifier), release, "{modifier:#x} shared: {share}");
    }
}
