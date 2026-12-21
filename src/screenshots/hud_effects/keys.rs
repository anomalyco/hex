//! Strict, non-text shortcut policy for HUD recording effects.
//!
//! Only physical key codes and modifier bits are inspected. This module never
//! reads Unicode, translated characters, composed text, or event logs. Labels
//! and stored events use the structured `Shortcut` allowlist, so no value
//! derived from typed content can enter the recorder or `effects.json`.
//!
//! Policy summary:
//! - Command- or Control-modified chords are shown using their physical key
//!   identity (`⌃⌥⇧⌘` order plus a static token).
//! - The narrow special-key allowlist is shown with or without modifiers:
//!   Escape, Tab, Return/Keypad Enter, Delete, Forward Delete, arrows, Home,
//!   End, Page Up/Down, F1–F12.
//! - Space, bare printable keys, Shift-only/Option-only printable output,
//!   repeats, unknown keys, and every unknown/unsafe context are dropped.

use scrawl_capture::hud_fx::{Shortcut, ShortcutKey, ShortcutKind};

use crate::app_settings::{
    COMMAND_KEY_MASK, CONTROL_KEY_MASK, FUNCTION_KEY_MASK, OPTION_KEY_MASK, SHIFT_KEY_MASK,
};

/// `kVK_Space`: never shown, even as part of a chord.
pub(crate) const SPACE_KEY_CODE: u16 = 49;

/// The four shortcut modifiers, with left/right sides folded together.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ModifierBits {
    pub(crate) command: bool,
    pub(crate) control: bool,
    pub(crate) option: bool,
    pub(crate) shift: bool,
}

impl ModifierBits {
    pub(crate) const fn from_flags(flags: u64) -> Self {
        Self {
            command: flags & COMMAND_KEY_MASK != 0,
            control: flags & CONTROL_KEY_MASK != 0,
            option: flags & OPTION_KEY_MASK != 0,
            shift: flags & SHIFT_KEY_MASK != 0,
        }
    }

    pub(crate) const fn other_modifiers(self) -> bool {
        self.command || self.control || self.option
    }

    pub(crate) const fn is_chord(self) -> bool {
        self.command || self.control
    }
}

/// Mirrors Scrawl's pure-Shift tracking: a Shift already held when the take
/// starts (or after another modifier joins it) must be released before it
/// can draw Shift ink.
pub(crate) fn pure_shift(shift: bool, other_modifiers: bool, await_release: &mut bool) -> bool {
    if !shift {
        *await_release = false;
    } else if other_modifiers {
        *await_release = true;
    }
    shift && !other_modifiers && !*await_release
}

/// Context gates evaluated synchronously on the event-tap thread before a
/// key can enter the sanitized queue. Every field fails closed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct KeyContext {
    pub(crate) secure_input: bool,
    pub(crate) layout_eligible: bool,
    pub(crate) composition_active: bool,
    pub(crate) context_known: bool,
    pub(crate) hex_focused: bool,
    pub(crate) hex_posted: bool,
    pub(crate) swallowed: bool,
}

impl KeyContext {
    /// A context in which the key policy is allowed to label a chord. Tests
    /// start here and flip one gate at a time for the negative cases.
    #[cfg(test)]
    pub(crate) const fn allowed() -> Self {
        Self {
            secure_input: false,
            layout_eligible: true,
            composition_active: false,
            context_known: true,
            hex_focused: false,
            hex_posted: false,
            swallowed: false,
        }
    }

    const fn fails_closed(self) -> bool {
        self.secure_input
            || !self.layout_eligible
            || self.composition_active
            || !self.context_known
            || self.hex_focused
            || self.hex_posted
            || self.swallowed
    }
}

/// The raw fields a key event offers to the policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct KeyPolicyInput {
    pub(crate) code: u16,
    pub(crate) flags: u64,
    pub(crate) repeat: bool,
    pub(crate) context: KeyContext,
}

/// A sanitized shortcut identity. `key` always comes from the static physical
/// key table in [`key_for_code`] and carries no typed output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ShortcutLabel {
    pub(crate) key: ShortcutKey,
    pub(crate) command: bool,
    pub(crate) control: bool,
    pub(crate) option: bool,
    pub(crate) shift: bool,
}

impl ShortcutLabel {
    pub(crate) fn to_shortcut(self) -> Shortcut {
        let kind = if self.key.is_special() {
            ShortcutKind::Special
        } else {
            ShortcutKind::Chord
        };
        Shortcut {
            kind,
            key: self.key,
            command: self.command,
            control: self.control,
            shift: self.shift,
            option: self.option,
        }
    }

    #[cfg(test)]
    pub(crate) fn render(self) -> String {
        self.to_shortcut().label()
    }
}

/// Applies the full privacy policy to one key press. Returns `None` for
/// anything that is not a provably safe physical shortcut or allowlisted
/// special key.
pub(crate) fn sanitize_key(input: KeyPolicyInput) -> Option<ShortcutLabel> {
    if input.repeat || input.context.fails_closed() {
        return None;
    }
    if input.code == SPACE_KEY_CODE {
        return None;
    }
    let key = key_for_code(input.code)?;
    let modifiers = ModifierBits::from_flags(input.flags);
    let special = key.is_special();
    if !special && !modifiers.is_chord() {
        return None;
    }
    // Fn changes printable keys into special/system output; only the special
    // allowlist may carry it (arrows and Home/End commonly do).
    if !special && input.flags & FUNCTION_KEY_MASK != 0 {
        return None;
    }
    Some(ShortcutLabel {
        key,
        command: modifiers.command,
        control: modifiers.control,
        option: modifiers.option,
        shift: modifiers.shift,
    })
}

/// Whether a fresh physical key press can start a dead-key or marked-text
/// context that makes the following shortcut ambiguous. This is deliberately
/// conservative and never reads text: Option-modified printable keys can
/// start dead keys on every layout, and plain printable keys on layouts not
/// known to have dead-key-free plain layers do too. Command/Control chords,
/// Space, and allowlisted special keys never start the guard. Unknown
/// non-chord keys fail closed as ambiguous.
pub(crate) fn starts_ambiguous_composition(code: u16, flags: u64, plain_layout_safe: bool) -> bool {
    if code == SPACE_KEY_CODE {
        return false;
    }
    let modifiers = ModifierBits::from_flags(flags);
    if modifiers.is_chord() {
        return false;
    }
    let Some(key) = key_for_code(code) else {
        return true;
    };
    if key.is_special() {
        return false;
    }
    if modifiers.option {
        return true;
    }
    !plain_layout_safe
}

/// Advances the per-session composition guard for one fresh key press and
/// returns `(new_guard, allow_shortcut)`. A pending guard is consumed by the
/// next fresh key (mouse down and session/layer resets also clear it); a key
/// that itself starts another ambiguous context keeps the guard armed. While
/// guarded no key label is emitted, even for an otherwise safe chord.
pub(crate) fn composition_transition(
    prior_guard: bool,
    code: u16,
    flags: u64,
    plain_layout_safe: bool,
) -> (bool, bool) {
    let starts = starts_ambiguous_composition(code, flags, plain_layout_safe);
    let allow = !prior_guard && !starts;
    (starts, allow)
}

/// Static physical key identity for token cleanup on key-up and tests.
///
/// Matches the [`ShortcutKey`] allowlist exactly; every other virtual key
/// fails closed.
pub(crate) fn key_for_code(code: u16) -> Option<ShortcutKey> {
    Some(match code {
        // ANSI physical letter keys.
        0 => ShortcutKey::A,
        1 => ShortcutKey::S,
        2 => ShortcutKey::D,
        3 => ShortcutKey::F,
        4 => ShortcutKey::H,
        5 => ShortcutKey::G,
        6 => ShortcutKey::Z,
        7 => ShortcutKey::X,
        8 => ShortcutKey::C,
        9 => ShortcutKey::V,
        11 => ShortcutKey::B,
        12 => ShortcutKey::Q,
        13 => ShortcutKey::W,
        14 => ShortcutKey::E,
        15 => ShortcutKey::R,
        16 => ShortcutKey::Y,
        17 => ShortcutKey::T,
        31 => ShortcutKey::O,
        32 => ShortcutKey::U,
        34 => ShortcutKey::I,
        35 => ShortcutKey::P,
        37 => ShortcutKey::L,
        38 => ShortcutKey::J,
        40 => ShortcutKey::K,
        45 => ShortcutKey::N,
        46 => ShortcutKey::M,
        // ANSI digit and punctuation keys, as shortcut identities.
        18 => ShortcutKey::Digit1,
        19 => ShortcutKey::Digit2,
        20 => ShortcutKey::Digit3,
        21 => ShortcutKey::Digit4,
        22 => ShortcutKey::Digit6,
        23 => ShortcutKey::Digit5,
        24 => ShortcutKey::Equal,
        25 => ShortcutKey::Digit9,
        26 => ShortcutKey::Digit7,
        27 => ShortcutKey::Minus,
        28 => ShortcutKey::Digit8,
        29 => ShortcutKey::Digit0,
        30 => ShortcutKey::BracketRight,
        33 => ShortcutKey::BracketLeft,
        39 => ShortcutKey::Quote,
        41 => ShortcutKey::Semicolon,
        42 => ShortcutKey::Backslash,
        43 => ShortcutKey::Comma,
        44 => ShortcutKey::Slash,
        47 => ShortcutKey::Period,
        50 => ShortcutKey::Grave,
        // Narrow special-key allowlist.
        36 => ShortcutKey::Return,
        76 => ShortcutKey::KeypadEnter,
        48 => ShortcutKey::Tab,
        51 => ShortcutKey::Delete,
        53 => ShortcutKey::Escape,
        117 => ShortcutKey::ForwardDelete,
        123 => ShortcutKey::Left,
        124 => ShortcutKey::Right,
        125 => ShortcutKey::Down,
        126 => ShortcutKey::Up,
        115 => ShortcutKey::Home,
        119 => ShortcutKey::End,
        116 => ShortcutKey::PageUp,
        121 => ShortcutKey::PageDown,
        122 => ShortcutKey::F1,
        120 => ShortcutKey::F2,
        99 => ShortcutKey::F3,
        118 => ShortcutKey::F4,
        96 => ShortcutKey::F5,
        97 => ShortcutKey::F6,
        98 => ShortcutKey::F7,
        100 => ShortcutKey::F8,
        101 => ShortcutKey::F9,
        109 => ShortcutKey::F10,
        103 => ShortcutKey::F11,
        111 => ShortcutKey::F12,
        _ => return None,
    })
}
