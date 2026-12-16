//! Shortcut bindings: the modifiers with their sides, keys and mouse
//! buttons, the stored chord and its legacy shape, each binding's defaults,
//! overlap rules, and the runtime form the input layers match against
//! device flags.

use super::*;

pub const SHIFT_KEY_MASK: u64 = 1 << 17;
pub const CONTROL_KEY_MASK: u64 = 1 << 18;
pub const OPTION_KEY_MASK: u64 = 1 << 19;
pub const COMMAND_KEY_MASK: u64 = 1 << 20;
pub const FUNCTION_KEY_MASK: u64 = 1 << 23;
pub const HOTKEY_MODIFIERS_MASK: u64 =
    SHIFT_KEY_MASK | CONTROL_KEY_MASK | OPTION_KEY_MASK | COMMAND_KEY_MASK | FUNCTION_KEY_MASK;
pub const LEFT_CONTROL_MASK: u64 = 0x0000_0001;
pub const LEFT_SHIFT_MASK: u64 = 0x0000_0002;
pub const RIGHT_SHIFT_MASK: u64 = 0x0000_0004;
pub const LEFT_COMMAND_MASK: u64 = 0x0000_0008;
pub const RIGHT_COMMAND_MASK: u64 = 0x0000_0010;
pub const LEFT_OPTION_MASK: u64 = 0x0000_0020;
pub const RIGHT_OPTION_MASK: u64 = 0x0000_0040;
pub const RIGHT_CONTROL_MASK: u64 = 0x0000_2000;

/// Keyboard-page (0x07) usages of the physical keys the macOS raw HID
/// tracker follows. macOS's HID keyboard filter can rewrite Caps Lock
/// (0x39) to Right Control (0xE4) before CoreGraphics sees it, so these are
/// the only evidence of what the keyboard actually holds.
pub const CAPS_LOCK_USAGE: u16 = 0x39;
pub const LEFT_CONTROL_USAGE: u16 = 0xE0;
pub const LEFT_SHIFT_USAGE: u16 = 0xE1;
pub const LEFT_OPTION_USAGE: u16 = 0xE2;
pub const LEFT_COMMAND_USAGE: u16 = 0xE3;
pub const RIGHT_CONTROL_USAGE: u16 = 0xE4;
pub const RIGHT_SHIFT_USAGE: u16 = 0xE5;
pub const RIGHT_OPTION_USAGE: u16 = 0xE6;
pub const RIGHT_COMMAND_USAGE: u16 = 0xE7;

/// Which of a modifier's keys a shortcut holds. `Either` is one key on either side (or both,
/// as before chords); `Both` is the left and the right key together, such as both Options.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierSide {
    Left,
    Right,
    #[default]
    Either,
    Both,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct HotkeyModifiers {
    #[serde(deserialize_with = "deserialize_modifier_side")]
    pub control: Option<ModifierSide>,
    #[serde(deserialize_with = "deserialize_modifier_side")]
    pub option: Option<ModifierSide>,
    #[serde(deserialize_with = "deserialize_modifier_side")]
    pub shift: Option<ModifierSide>,
    #[serde(deserialize_with = "deserialize_modifier_side")]
    pub command: Option<ModifierSide>,
    pub function: bool,
}

pub(super) fn deserialize_modifier_side<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<ModifierSide>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    match value {
        None | Some(serde_json::Value::Bool(false)) => Ok(None),
        Some(serde_json::Value::Bool(true)) => Ok(Some(ModifierSide::Either)),
        Some(serde_json::Value::String(value)) => {
            serde_json::from_value(serde_json::Value::String(value))
                .map(Some)
                .map_err(D::Error::custom)
        }
        Some(_) => Err(D::Error::custom(
            "modifier side must be left, right, either, or null",
        )),
    }
}

impl HotkeyModifiers {
    pub const fn option() -> Self {
        Self {
            option: Some(ModifierSide::Either),
            control: None,
            shift: None,
            command: None,
            function: false,
        }
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub const fn control() -> Self {
        Self {
            control: Some(ModifierSide::Either),
            option: None,
            shift: None,
            command: None,
            function: false,
        }
    }

    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub const fn control_option() -> Self {
        Self {
            control: Some(ModifierSide::Either),
            option: Some(ModifierSide::Either),
            shift: None,
            command: None,
            function: false,
        }
    }

    pub const fn option_command() -> Self {
        Self {
            option: Some(ModifierSide::Either),
            command: Some(ModifierSide::Either),
            control: None,
            shift: None,
            function: false,
        }
    }

    pub const fn is_empty(self) -> bool {
        self.control.is_none()
            && self.option.is_none()
            && self.shift.is_none()
            && self.command.is_none()
            && !self.function
    }

    /// How many keys the modifiers hold: both sides of one count as two.
    pub const fn count(self) -> u8 {
        side_count(self.control)
            + side_count(self.option)
            + side_count(self.shift)
            + side_count(self.command)
            + self.function as u8
    }

    /// The sides a recorder keeps from the modifiers held at a modifier-only
    /// chord's peak: a lone modifier keeps its side (the side picker can
    /// widen it), both sides of one stay both (both Options), and every
    /// other side becomes either, so ⌥⌘ works from either side.
    pub fn recorded_sides(self) -> Self {
        if self.count() == 1 {
            return self;
        }
        let keep_both = |side: Option<ModifierSide>| match side {
            Some(ModifierSide::Both) => Some(ModifierSide::Both),
            side => either_side(side),
        };
        Self {
            control: keep_both(self.control),
            option: keep_both(self.option),
            shift: keep_both(self.shift),
            command: keep_both(self.command),
            function: self.function,
        }
    }

    pub const fn without_side_constraints(self) -> Self {
        Self {
            control: either_side(self.control),
            option: either_side(self.option),
            shift: either_side(self.shift),
            command: either_side(self.command),
            function: self.function,
        }
    }

    /// Every key `required` names is among these held ones; others may be held too.
    pub(super) fn contains(self, required: Self) -> bool {
        side_covers(self.control, required.control)
            && side_covers(self.option, required.option)
            && side_covers(self.shift, required.shift)
            && side_covers(self.command, required.command)
            && (!required.function || self.function)
    }

    /// Every key `held` names is one these modifiers name too: a
    /// side-specific binding covers only that side, `Either` covers any,
    /// and `Both` covers both. `None` names no key. A keyless chord's own
    /// keys may therefore go down or up one at a time.
    pub(super) fn covers(self, held: Self) -> bool {
        side_covers_held(self.control, held.control)
            && side_covers_held(self.option, held.option)
            && side_covers_held(self.shift, held.shift)
            && side_covers_held(self.command, held.command)
            && (!held.function || self.function)
    }

    /// Exactly the keys `required` names are held: no other modifier, and
    /// no other side of one it names.
    pub(super) fn holds_exactly(self, required: Self) -> bool {
        side_exact(self.control, required.control)
            && side_exact(self.option, required.option)
            && side_exact(self.shift, required.shift)
            && side_exact(self.command, required.command)
            && self.function == required.function
    }

    /// One keycap per modifier key, so both Options show as two.
    pub(super) fn sided(self) -> impl Iterator<Item = (Modifier, ModifierSide)> {
        let function = self.function.then_some(ModifierSide::Either);
        [
            (Modifier::Function, function),
            (Modifier::Control, self.control),
            (Modifier::Option, self.option),
            (Modifier::Shift, self.shift),
            (Modifier::Command, self.command),
        ]
        .into_iter()
        .flat_map(|(modifier, side)| {
            let sides: &[ModifierSide] = match side {
                None => &[],
                Some(ModifierSide::Both) => &[ModifierSide::Left, ModifierSide::Right],
                Some(ModifierSide::Left) => &[ModifierSide::Left],
                Some(ModifierSide::Right) => &[ModifierSide::Right],
                Some(ModifierSide::Either) => &[ModifierSide::Either],
            };
            sides.iter().map(move |side| (modifier, *side))
        })
    }

    #[cfg(target_os = "macos")]
    pub(super) fn keycaps(self) -> impl Iterator<Item = &'static str> {
        self.sided()
            .map(|(modifier, side)| side_keycap(side, modifier.keycap()))
    }

    /// Each modifier key's keycap and the side it must be pressed on.
    /// Linux binds no side, so its keycaps never name one.
    pub(super) fn sided_keycaps(self) -> impl Iterator<Item = (&'static str, ModifierSide)> {
        self.sided().map(|(modifier, side)| {
            let side = if cfg!(target_os = "linux") {
                ModifierSide::Either
            } else {
                side
            };
            (modifier.keycap(), side)
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn keycaps(self) -> impl Iterator<Item = &'static str> {
        self.sided_keycaps().map(|(label, _)| label)
    }
}

/// One modifier, as a chord names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Modifier {
    Function,
    Control,
    Option,
    Shift,
    Command,
}

impl Modifier {
    /// The Mac's symbols; Windows names Command the Windows key and Option
    /// Alt, and Linux names them Super and Alt.
    pub const fn keycap(self) -> &'static str {
        match self {
            Self::Function => "fn",
            #[cfg(target_os = "macos")]
            Self::Control => "⌃",
            #[cfg(target_os = "macos")]
            Self::Option => "⌥",
            #[cfg(target_os = "macos")]
            Self::Shift => "⇧",
            #[cfg(target_os = "macos")]
            Self::Command => "⌘",
            #[cfg(not(target_os = "macos"))]
            Self::Control => "Ctrl",
            #[cfg(not(target_os = "macos"))]
            Self::Option => "Alt",
            #[cfg(not(target_os = "macos"))]
            Self::Shift => "Shift",
            #[cfg(target_os = "windows")]
            Self::Command => "Win",
            #[cfg(target_os = "linux")]
            Self::Command => "Super",
        }
    }
}

pub(super) const fn side_count(side: Option<ModifierSide>) -> u8 {
    match side {
        None => 0,
        Some(ModifierSide::Both) => 2,
        Some(_) => 1,
    }
}

pub(super) const fn either_side(side: Option<ModifierSide>) -> Option<ModifierSide> {
    match side {
        Some(_) => Some(ModifierSide::Either),
        None => None,
    }
}

/// `held` is what the keyboard reports for one modifier: a side, `Both`,
/// or `Either` for input that names no side. `Either` asks for any key of
/// it, held alone or with its twin.
pub(super) fn side_covers(held: Option<ModifierSide>, required: Option<ModifierSide>) -> bool {
    match (held, required) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(_), Some(ModifierSide::Either)) => true,
        (Some(ModifierSide::Both), Some(ModifierSide::Left | ModifierSide::Right)) => true,
        (Some(held), Some(required)) => held == required,
    }
}

/// `held` is one of the keys `allowed` names: `Either` covers any side,
/// `Both` covers either side or both, and a side-specific binding covers
/// only itself. Input that names no side counts as covered.
pub(super) fn side_covers_held(allowed: Option<ModifierSide>, held: Option<ModifierSide>) -> bool {
    match (allowed, held) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(_), Some(ModifierSide::Either)) => true,
        (Some(ModifierSide::Either | ModifierSide::Both), Some(_)) => true,
        (Some(allowed), Some(held)) => allowed == held,
    }
}

pub(super) fn side_exact(held: Option<ModifierSide>, required: Option<ModifierSide>) -> bool {
    match (held, required) {
        (None, None) => true,
        (Some(_), Some(ModifierSide::Either)) => true,
        (Some(held), Some(required)) => held == required,
        _ => false,
    }
}

#[cfg(target_os = "macos")]
pub(super) fn side_keycap(side: ModifierSide, symbol: &'static str) -> &'static str {
    match (side, symbol) {
        (ModifierSide::Left, "⌃") => "L⌃",
        (ModifierSide::Right, "⌃") => "R⌃",
        (ModifierSide::Left, "⌥") => "L⌥",
        (ModifierSide::Right, "⌥") => "R⌥",
        (ModifierSide::Left, "⇧") => "L⇧",
        (ModifierSide::Right, "⇧") => "R⇧",
        (ModifierSide::Left, "⌘") => "L⌘",
        (ModifierSide::Right, "⌘") => "R⌘",
        _ => symbol,
    }
}

/// A shortcut's non-modifier key. macOS identifies it by `code`, the virtual
/// key code resolved through the active keyboard layout. Windows and Linux
/// identify it by `label`, the key's name ("Space", "V", "F12", "PageUp"),
/// which their input layers translate to virtual keys, X11 keysyms, or the
/// shortcuts portal's key names; `code` is zero there. A settings file never moves between OSes.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct HotkeyKey {
    pub code: u16,
    pub label: String,
}

/// Reserved input codes for the 32 mouse buttons CoreGraphics can report.
pub(super) const MOUSE_INPUT_CODES: std::ops::Range<u16> = 0x8000..0x8020;

/// macOS's virtual key code for the ISO section key, left of 1 on ISO
/// keyboards (`kVK_ISO_Section`). Layouts label it § or a dead key such as
/// `^`, `´`, or `` ` ``.
pub const ISO_SECTION_KEY_CODE: u16 = 10;

/// macOS's virtual key code for the microphone (dictation) key in a laptop
/// keyboard's top row, in F5's position. Every press reports it with
/// SecondaryFn set, and it types nothing.
pub const MICROPHONE_KEY_CODE: u16 = 176;

impl HotkeyKey {
    /// macOS mouse buttons occupy a separate input-code range, beyond every
    /// native keyboard code used by macOS. A shared trigger code lets keyboard
    /// and mouse bindings use the same hold, toggle, conflict and persistence
    /// rules. UI labels are one-based (Mouse 1 = left, Mouse 2 = right, Mouse 3 = middle).
    pub fn mouse(button: u16) -> Option<Self> {
        Self::mouse_code(button).map(|code| Self {
            code,
            label: format!("Mouse {}", button + 1),
        })
    }

    /// Allocation-free encoding for the event tap.
    pub fn mouse_code(button: u16) -> Option<u16> {
        (button < 32).then(|| MOUSE_INPUT_CODES.start + button)
    }

    #[cfg(target_os = "macos")]
    pub fn mouse_button(code: u16) -> Option<u16> {
        code.checked_sub(MOUSE_INPUT_CODES.start)
            .filter(|button| *button < 32)
    }

    pub fn is_mouse(&self) -> bool {
        MOUSE_INPUT_CODES.contains(&self.code)
    }

    /// ⌫ (Backspace) or Delete: macOS's Delete and Forward Delete key codes,
    /// elsewhere the named keys.
    pub fn is_erase(&self) -> bool {
        if cfg!(target_os = "macos") {
            matches!(self.code, 51 | 117)
        } else {
            matches!(self.name().as_str(), "backspace" | "delete")
        }
    }

    /// A key identified by name on Windows and Linux.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn named(name: &str) -> Self {
        if let Some(button) = Self::mouse_number(name) {
            return Self::mouse(button - 1).expect("validated mouse number");
        }
        Self {
            code: 0,
            label: key_label(name),
        }
    }

    /// The lowercase key name Windows and Linux input layers resolve.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn name(&self) -> String {
        if self.is_mouse() {
            return format!("mouse{}", self.code - MOUSE_INPUT_CODES.start + 1);
        }
        self.label.to_ascii_lowercase()
    }

    /// One-based logical button number shared by every platform.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn mouse_number(name: &str) -> Option<u16> {
        name.to_ascii_lowercase()
            .strip_prefix("mouse")?
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|number| (1..=32).contains(number))
    }

    /// What its keycap shows: the label, except that on Windows a
    /// punctuation key shows what it types on the active layout now (#815).
    pub fn keycap(&self) -> String {
        #[cfg(target_os = "windows")]
        return crate::windows::input::keycap_label(&self.label);
        #[cfg(not(target_os = "windows"))]
        self.label.clone()
    }

    /// The lowercase ASCII letter a keyboard key's keycap shows, if any.
    #[cfg(target_os = "macos")]
    fn letter(&self) -> Option<char> {
        let mut characters = self.label.chars();
        match (characters.next(), characters.next()) {
            (Some(letter), None) if letter.is_ascii_alphabetic() => {
                Some(letter.to_ascii_lowercase())
            }
            _ => None,
        }
    }

    pub(super) fn same_key(&self, other: &Self) -> bool {
        if cfg!(target_os = "macos") {
            self.code == other.code
        } else {
            self.label.eq_ignore_ascii_case(&other.label)
        }
    }
}

/// The keycap label for a key name: one character in uppercase, otherwise
/// each word with a leading capital ("space" -> "Space", "f12" -> "F12",
/// "num enter" -> "Num Enter").
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn key_label(name: &str) -> String {
    let name = name.trim();
    if shortcut_repair::is_scroll_lock(name) {
        return "Scroll Lock".into();
    }
    if HotkeyKey::caps_lock_name(name) {
        return "Caps Lock".into();
    }
    // `section`, as `hex settings` may name the § key.
    if name.eq_ignore_ascii_case("section") {
        return "§".into();
    }
    if name.chars().count() == 1 {
        return name.to_uppercase();
    }
    name.split(' ')
        .map(|word| {
            let mut characters = word.chars();
            characters
                .next()
                .map(|first| first.to_uppercase().chain(characters).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A shortcut as a chord: the set of keys held together, any order and
/// nothing else. Modifiers name their side (or either), and at most one
/// other key or mouse button joins them. Settings store it as `keys`
/// ([`ChordKey`]); files from before chords stored `modifiers` and `key`,
/// which load as the same chord and are written back as `keys` once.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HotkeyBinding {
    pub modifiers: HotkeyModifiers,
    pub key: Option<HotkeyKey>,
}

/// One key of a stored chord: a modifier with its side, or a key.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ChordKey {
    Modifier {
        modifier: ChordModifier,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        side: Option<ChordSide>,
    },
    Key(HotkeyKey),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChordModifier {
    Fn,
    Control,
    Option,
    Shift,
    Command,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChordSide {
    Left,
    Right,
    Any,
}

#[derive(Deserialize, Serialize)]
pub(super) struct StoredChord {
    pub(super) keys: Vec<ChordKey>,
}

/// The shape settings stored before chords.
#[derive(Deserialize)]
pub(super) struct LegacyBinding {
    #[serde(default = "legacy_default_modifiers")]
    pub(super) modifiers: HotkeyModifiers,
    #[serde(default = "legacy_default_key")]
    pub(super) key: Option<HotkeyKey>,
}

pub(super) fn legacy_default_modifiers() -> HotkeyModifiers {
    HotkeyBinding::default().modifiers
}

pub(super) fn legacy_default_key() -> Option<HotkeyKey> {
    HotkeyBinding::default().key
}

impl HotkeyBinding {
    /// The chord's keys in a fixed order: fn, Control, Option, Shift,
    /// Command (left before right), then the key.
    pub fn chord_keys(&self) -> Vec<ChordKey> {
        let mut keys = Vec::new();
        if self.modifiers.function {
            keys.push(ChordKey::Modifier {
                modifier: ChordModifier::Fn,
                side: None,
            });
        }
        for (modifier, side) in [
            (ChordModifier::Control, self.modifiers.control),
            (ChordModifier::Option, self.modifiers.option),
            (ChordModifier::Shift, self.modifiers.shift),
            (ChordModifier::Command, self.modifiers.command),
        ] {
            let sides: &[ChordSide] = match side {
                None => &[],
                Some(ModifierSide::Left) => &[ChordSide::Left],
                Some(ModifierSide::Right) => &[ChordSide::Right],
                Some(ModifierSide::Either) => &[ChordSide::Any],
                Some(ModifierSide::Both) => &[ChordSide::Left, ChordSide::Right],
            };
            keys.extend(sides.iter().map(|side| ChordKey::Modifier {
                modifier,
                side: Some(*side),
            }));
        }
        keys.extend(self.key.clone().map(ChordKey::Key));
        keys
    }

    /// The chord of `keys`, which may come in any order. Both sides of a
    /// modifier are `Both`; a key twice, a side beside "any", or a second
    /// key besides modifiers is refused.
    pub fn from_chord_keys(keys: impl IntoIterator<Item = ChordKey>) -> Result<Self, String> {
        let mut binding = Self {
            modifiers: HotkeyModifiers::default(),
            key: None,
        };
        for key in keys {
            match key {
                ChordKey::Key(key) => {
                    if binding.key.is_some() {
                        return Err("a shortcut holds at most one key besides modifiers".into());
                    }
                    binding.key = Some(key);
                }
                ChordKey::Modifier {
                    modifier: ChordModifier::Fn,
                    side,
                } => {
                    if binding.modifiers.function {
                        return Err("fn appears twice".into());
                    }
                    if side.is_some_and(|side| side != ChordSide::Any) {
                        return Err("fn has no side".into());
                    }
                    binding.modifiers.function = true;
                }
                ChordKey::Modifier { modifier, side } => {
                    let slot = match modifier {
                        ChordModifier::Control => &mut binding.modifiers.control,
                        ChordModifier::Option => &mut binding.modifiers.option,
                        ChordModifier::Shift => &mut binding.modifiers.shift,
                        ChordModifier::Command => &mut binding.modifiers.command,
                        ChordModifier::Fn => unreachable!("fn is matched above"),
                    };
                    let side = match side.unwrap_or(ChordSide::Any) {
                        ChordSide::Left => ModifierSide::Left,
                        ChordSide::Right => ModifierSide::Right,
                        ChordSide::Any => ModifierSide::Either,
                    };
                    *slot = Some(match (*slot, side) {
                        (None, side) => side,
                        (Some(ModifierSide::Left), ModifierSide::Right)
                        | (Some(ModifierSide::Right), ModifierSide::Left) => ModifierSide::Both,
                        _ => return Err(format!("{modifier:?} appears twice").to_lowercase()),
                    });
                }
            }
        }
        Ok(binding)
    }
}

impl Serialize for HotkeyBinding {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        StoredChord {
            keys: self.chord_keys(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for HotkeyBinding {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(deserializer)?;
        if value.get("keys").is_some() {
            let chord: StoredChord = serde_json::from_value(value).map_err(D::Error::custom)?;
            return Self::from_chord_keys(chord.keys).map_err(D::Error::custom);
        }
        let legacy: LegacyBinding = serde_json::from_value(value).map_err(D::Error::custom)?;
        Ok(Self {
            modifiers: legacy.modifiers,
            key: legacy.key,
        })
    }
}

impl Default for HotkeyBinding {
    /// Option on macOS, Left Alt on Windows, Alt+Space on Linux, and
    /// Ctrl+Alt+Space on GNOME, whose window menu takes Alt+Space (#723), and
    /// on KDE Plasma, whose KRunner does (#898).
    ///
    /// Windows takes one modifier alone, and the left Alt sits under the
    /// thumb where the Mac's Option does (#2278). It is the left one only:
    /// Windows sends AltGr as a synthesized Left Ctrl plus Right Alt, and a
    /// shortcut that took either Alt would press on every AltGr character.
    fn default() -> Self {
        #[cfg(target_os = "macos")]
        let binding = Self {
            modifiers: HotkeyModifiers::option(),
            key: None,
        };
        #[cfg(target_os = "windows")]
        let binding = Self {
            modifiers: HotkeyModifiers {
                option: Some(ModifierSide::Left),
                ..HotkeyModifiers::default()
            },
            key: None,
        };
        #[cfg(target_os = "linux")]
        let binding =
            Self::linux_dictation_default(crate::linux::portal::desktop_takes_alt_space());
        binding
    }
}

impl HotkeyBinding {
    #[cfg(target_os = "linux")]
    pub(super) fn linux_dictation_default(alt_space_taken: bool) -> Self {
        if alt_space_taken {
            Self::chord(HotkeyModifiers::control_option(), "space")
        } else {
            Self::chord(HotkeyModifiers::option(), "space")
        }
    }

    /// Modifiers plus a key identified by name (Windows and Linux).
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(super) fn chord(modifiers: HotkeyModifiers, key: &str) -> Self {
        Self {
            modifiers,
            key: Some(HotkeyKey::named(key)),
        }
    }

    /// Option-Shift-V on macOS; Ctrl+Alt+V elsewhere.
    pub fn paste_last_default() -> Self {
        #[cfg(target_os = "macos")]
        let binding = Self {
            modifiers: HotkeyModifiers {
                option: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..Default::default()
            },
            key: Some(HotkeyKey {
                code: paste_key_code(),
                label: "V".into(),
            }),
        };
        #[cfg(not(target_os = "macos"))]
        let binding = Self::chord(HotkeyModifiers::control_option(), "v");
        binding
    }

    /// Option-Shift-S, Scrawl's capture shortcut; F9 on Linux. Annotate's
    /// one key is held to draw while the other hand moves the mouse, so on
    /// Linux it's a single key one hand holds easily: F9 is free in Hex's
    /// defaults (Alt+Space, Ctrl+Alt+V) and in the common desktops', where
    /// F10 opens GTK's menu bar, F11 is full screen and F12 is often a
    /// dropdown terminal.
    #[cfg(hex_capture)]
    pub fn capture_default() -> Self {
        #[cfg(target_os = "macos")]
        let binding = Self {
            modifiers: HotkeyModifiers {
                option: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..Default::default()
            },
            key: Some(HotkeyKey {
                code: layout_key_code('s').unwrap_or(1),
                label: "S".into(),
            }),
        };
        #[cfg(not(target_os = "macos"))]
        let binding = Self::chord(HotkeyModifiers::default(), "f9");
        binding
    }

    /// Control-Option-Command plus an ANSI digit: the macOS developer-build
    /// capture shortcut fresh settings start with. The "1".."7" key codes are
    /// their ANSI positions, as macOS binds them on every layout.
    fn screenshot_dev_default(code: u16, label: &str) -> Self {
        Self {
            modifiers: HotkeyModifiers {
                control: Some(ModifierSide::Either),
                option: Some(ModifierSide::Either),
                command: Some(ModifierSide::Either),
                ..Default::default()
            },
            key: Some(HotkeyKey {
                code,
                label: label.into(),
            }),
        }
    }

    /// The stable macOS Command-Shift default, or Control-Shift off macOS.
    fn screenshot_stable_chord(_code: u16, label: &str) -> Self {
        #[cfg(target_os = "macos")]
        let binding = Self {
            modifiers: HotkeyModifiers {
                command: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..Default::default()
            },
            key: Some(HotkeyKey {
                code: _code,
                label: label.into(),
            }),
        };
        #[cfg(not(target_os = "macos"))]
        let binding = Self::chord(
            HotkeyModifiers {
                control: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..Default::default()
            },
            &label.to_ascii_lowercase(),
        );
        binding
    }

    /// A macOS developer-build default for an optional Screenshots shortcut;
    /// None outside macOS dev builds.
    fn screenshot_optional_default(code: u16, label: &str) -> Option<Self> {
        if cfg!(target_os = "macos") && crate::dev_build::is_dev_build() {
            Some(Self::screenshot_dev_default(code, label))
        } else {
            None
        }
    }

    /// Open capture toolbar: Control-Option-Command-1 in macOS dev builds,
    /// Command-Shift-4 in stable macOS builds (Control-Shift-4 elsewhere).
    pub fn screenshot_default() -> Self {
        if cfg!(target_os = "macos") && crate::dev_build::is_dev_build() {
            Self::screenshot_dev_default(18, "1")
        } else {
            Self::screenshot_stable_chord(21, "4")
        }
    }

    /// Stable builds' Open capture toolbar default, regardless of the
    /// running build's dev state.
    pub(crate) fn screenshot_stable_default() -> Self {
        Self::screenshot_stable_chord(21, "4")
    }

    /// Screen recording: Control-Option-Command-7 in macOS dev builds,
    /// Command-Shift-5 in stable macOS builds (Control-Shift-5 elsewhere).
    pub fn screenshot_record_default() -> Self {
        if cfg!(target_os = "macos") && crate::dev_build::is_dev_build() {
            Self::screenshot_dev_default(26, "7")
        } else {
            Self::screenshot_stable_chord(23, "5")
        }
    }

    /// Stable builds' screen recording default.
    pub(crate) fn screenshot_record_stable_default() -> Self {
        Self::screenshot_stable_chord(23, "5")
    }

    /// Copy text: Control-Option-Command-3 in macOS dev builds,
    /// Command-Shift-2 in stable macOS builds (Control-Shift-2 elsewhere).
    pub fn screenshot_text_default() -> Self {
        if cfg!(target_os = "macos") && crate::dev_build::is_dev_build() {
            Self::screenshot_dev_default(20, "3")
        } else {
            Self::screenshot_stable_chord(19, "2")
        }
    }

    /// Stable builds' copy-text default.
    pub(crate) fn screenshot_text_stable_default() -> Self {
        Self::screenshot_stable_chord(19, "2")
    }

    /// Capture area: Control-Option-Command-2 only in macOS dev builds.
    pub fn screenshot_area_default() -> Option<Self> {
        Self::screenshot_optional_default(19, "2")
    }

    /// Capture window: Control-Option-Command-4 only in macOS dev builds.
    pub fn screenshot_window_default() -> Option<Self> {
        Self::screenshot_optional_default(21, "4")
    }

    /// Capture full screen: Control-Option-Command-5 only in macOS dev builds.
    pub fn screenshot_screen_default() -> Option<Self> {
        Self::screenshot_optional_default(23, "5")
    }

    /// Screenshot history: Control-Option-Command-6 only in macOS dev builds.
    pub fn screenshot_history_default() -> Option<Self> {
        Self::screenshot_optional_default(22, "6")
    }

    /// Escape, with no modifier.
    pub fn cancel_default() -> Self {
        #[cfg(target_os = "macos")]
        let binding = Self {
            modifiers: HotkeyModifiers::default(),
            // Escape's virtual key code, the same on every layout.
            key: Some(HotkeyKey {
                code: 53,
                label: "Esc".into(),
            }),
        };
        #[cfg(not(target_os = "macos"))]
        let binding = Self::chord(HotkeyModifiers::default(), "escape");
        binding
    }
}

/// Scrawl's record shortcut from its app's `{key_code, carbon_modifiers,
/// label}` file; a shortcut without a modifier is not Scrawl's.
#[cfg(hex_capture)]
pub(super) fn scrawl_shortcut(bytes: &[u8]) -> Option<HotkeyBinding> {
    #[derive(Deserialize)]
    struct Shortcut {
        key_code: u16,
        carbon_modifiers: u32,
        label: String,
    }
    const COMMAND: u32 = 1 << 8;
    const SHIFT: u32 = 1 << 9;
    const OPTION: u32 = 1 << 11;
    const CONTROL: u32 = 1 << 12;
    let shortcut: Shortcut = serde_json::from_slice(bytes).ok()?;
    let held = |mask: u32| (shortcut.carbon_modifiers & mask != 0).then_some(ModifierSide::Either);
    let modifiers = HotkeyModifiers {
        control: held(CONTROL),
        option: held(OPTION),
        shift: held(SHIFT),
        command: held(COMMAND),
        function: false,
    };
    let label: String = shortcut
        .label
        .chars()
        .filter(|c| !matches!(c, '⌃' | '⌥' | '⇧' | '⌘'))
        .collect();
    (!modifiers.is_empty() && !label.is_empty()).then_some(HotkeyBinding {
        modifiers,
        key: Some(HotkeyKey {
            code: shortcut.key_code,
            label,
        }),
    })
}

#[cfg(target_os = "macos")]
pub(super) fn paste_key_code() -> u16 {
    layout_key_code('v').unwrap_or(9)
}

/// The active layout's key for `character`.
#[cfg(target_os = "macos")]
pub(super) fn layout_key_code(character: char) -> Option<u16> {
    shortcut_layout_key_code(character, false)
}

/// The active layout's key for `character` in a shortcut, on the Command
/// layer when it holds Command. The main thread publishes the layout at
/// launch and again when the input source changes; unit tests run on worker
/// threads, where reaching TIS is unsupported, so they resolve against
/// [`test_layout`] instead.
#[cfg(target_os = "macos")]
fn shortcut_layout_key_code(character: char, command: bool) -> Option<u16> {
    #[cfg(test)]
    {
        let _ = command;
        test_layout::key_code(character)
    }
    #[cfg(not(test))]
    crate::keyboard::shortcut_key_code(character, command).ok()
}

/// The ANSI layout's letter keys the tests resolve against, or another
/// layout one test sets on its own thread.
#[cfg(all(test, target_os = "macos"))]
pub(crate) mod test_layout {
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static LAYOUT: RefCell<Option<HashMap<char, u16>>> = const { RefCell::new(None) };
    }

    pub(crate) fn key_code(character: char) -> Option<u16> {
        LAYOUT.with(|layout| match layout.borrow().as_ref() {
            Some(layout) => layout.get(&character).copied(),
            None => match character {
                'e' => Some(14),
                's' => Some(1),
                'v' => Some(9),
                _ => None,
            },
        })
    }

    /// Resolves letters on `layout` on this thread until it is set again.
    pub(crate) fn set(layout: impl IntoIterator<Item = (char, u16)>) {
        LAYOUT.with(|current| *current.borrow_mut() = Some(layout.into_iter().collect()));
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn paste_key_code() -> u16 {
    0
}

impl HotkeyBinding {
    pub fn keycaps(&self) -> Vec<String> {
        self.modifiers
            .keycaps()
            .map(str::to_string)
            .chain(self.key.iter().map(HotkeyKey::keycap))
            .collect()
    }

    /// Each keycap with the side it must be pressed on: `Either` for the
    /// key, and for every modifier but on macOS.
    pub fn sided_keycaps(&self) -> Vec<(String, ModifierSide)> {
        self.modifiers
            .sided_keycaps()
            .map(|(label, side)| (label.to_string(), side))
            .chain(
                self.key
                    .iter()
                    .map(|key| (key.keycap(), ModifierSide::Either)),
            )
            .collect()
    }

    /// A left click (Mouse 1) with no modifier. Matching it would swallow
    /// every click, Settings' own included, so no shortcut may be one.
    pub fn is_bare_primary_click(&self) -> bool {
        self.modifiers.is_empty()
            && self.key.as_ref().is_some_and(|key| {
                key.code == MOUSE_INPUT_CODES.start
                    || HotkeyKey::mouse_number(&key.label) == Some(1)
            })
    }

    /// ⌫ or Delete with no modifier: the recorder's gesture for turning a
    /// shortcut off, never a shortcut itself.
    pub fn is_bare_erase(&self) -> bool {
        self.modifiers.is_empty() && self.key.as_ref().is_some_and(HotkeyKey::is_erase)
    }

    /// What the input layers match. On macOS a letter key follows its
    /// letter: its keycap shows the letter, so it matches the key that types
    /// it on the layout published now, and keeps its recorded key when the
    /// layout has none.
    pub fn runtime(&self) -> RuntimeHotkey {
        RuntimeHotkey {
            modifiers: self.modifiers,
            key_code: self.key.as_ref().map(|key| {
                #[cfg(target_os = "macos")]
                if let Some(letter) = key.letter()
                    && let Some(code) =
                        shortcut_layout_key_code(letter, self.modifiers.command.is_some())
                {
                    return code;
                }
                key.code
            }),
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        let same_key = match (&self.key, &other.key) {
            (Some(left), Some(right)) => left.same_key(right),
            (None, None) => true,
            _ => false,
        };
        same_key && modifiers_overlap(self.modifiers, other.modifiers)
    }

    /// The side of a chord that is one modifier key, such as Right Option;
    /// none for every other chord, whose keys name their own sides.
    pub fn standalone_side(&self) -> Option<ModifierSide> {
        if self.key.is_some() || self.modifiers.function || self.modifiers.count() != 1 {
            return None;
        }
        [
            self.modifiers.control,
            self.modifiers.option,
            self.modifiers.shift,
            self.modifiers.command,
        ]
        .into_iter()
        .flatten()
        .next()
    }

    /// Moves a one-modifier chord to `side`; other chords are unchanged.
    pub fn set_standalone_side(&mut self, side: ModifierSide) {
        if self.standalone_side().is_none() || side == ModifierSide::Both {
            return;
        }
        for current in [
            &mut self.modifiers.control,
            &mut self.modifiers.option,
            &mut self.modifiers.shift,
            &mut self.modifiers.command,
        ] {
            if current.is_some() {
                *current = Some(side);
            }
        }
    }
}

pub(super) fn modifiers_overlap(left: HotkeyModifiers, right: HotkeyModifiers) -> bool {
    modifier_overlap(left.control, right.control)
        && modifier_overlap(left.option, right.option)
        && modifier_overlap(left.shift, right.shift)
        && modifier_overlap(left.command, right.command)
        && left.function == right.function
}

/// Whether one press could match both: `Either` takes any side, `Both`
/// only both.
pub(super) fn modifier_overlap(left: Option<ModifierSide>, right: Option<ModifierSide>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(ModifierSide::Either), Some(_)) | (Some(_), Some(ModifierSide::Either)) => true,
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RuntimeHotkey {
    pub modifiers: HotkeyModifiers,
    pub key_code: Option<u16>,
}

impl RuntimeHotkey {
    pub fn is_empty(self) -> bool {
        self.modifiers.is_empty() && self.key_code.is_none()
    }

    /// Exactly the binding's modifier keys are down: a sided binding wants
    /// its side alone, and both sides of a modifier only for `Both`.
    pub fn exact_modifiers(self, flags: u64) -> bool {
        let flags = self.without_implied_function(flags);
        modifiers_from_flags(flags).holds_exactly(self.modifiers)
    }

    /// macOS marks every press of a function, arrow, or navigation key with
    /// SecondaryFn whether or not Fn is held, and the recorder leaves it out
    /// of such a binding. Only for a binding on one of those keys that does
    /// not ask for Fn is the flag ignored; Fn is never stripped otherwise.
    pub(super) fn without_implied_function(self, flags: u64) -> u64 {
        if cfg!(target_os = "macos")
            && !self.modifiers.function
            && self.key_code.is_some_and(key_reports_function_flag)
        {
            flags & !FUNCTION_KEY_MASK
        } else {
            flags
        }
    }

    /// Every modifier key of the binding is down, whatever else is.
    pub fn required_modifiers_down(self, flags: u64) -> bool {
        modifiers_from_flags(flags).contains(self.modifiers)
    }

    /// Every modifier `flags` names is one this binding names too, sides
    /// included: a keyless chord's own keys may go down or up one at a time
    /// without becoming a different modifier.
    pub fn covers_modifiers(self, flags: u64) -> bool {
        let flags = self.without_implied_function(flags);
        self.modifiers.covers(modifiers_from_flags(flags))
    }

    /// The device flags of each modifier the binding holds on both sides,
    /// whose two keys must go down together (`suppression`).
    pub fn both_sides_masks(self) -> impl Iterator<Item = (u64, u64)> {
        [
            (
                self.modifiers.control,
                LEFT_CONTROL_MASK,
                RIGHT_CONTROL_MASK,
            ),
            (self.modifiers.option, LEFT_OPTION_MASK, RIGHT_OPTION_MASK),
            (self.modifiers.shift, LEFT_SHIFT_MASK, RIGHT_SHIFT_MASK),
            (
                self.modifiers.command,
                LEFT_COMMAND_MASK,
                RIGHT_COMMAND_MASK,
            ),
        ]
        .into_iter()
        .filter(|(side, ..)| *side == Some(ModifierSide::Both))
        .map(|(_, left, right)| (left, right))
    }

    pub fn matches_key_press(self, code: u16, flags: u64) -> bool {
        self.key_code == Some(code) && self.exact_modifiers(flags)
    }
}

/// macOS virtual key codes whose events always carry SecondaryFn: F1–F20,
/// the arrows, Home, End, Page Up, Page Down, Forward Delete, and Help, plus
/// the microphone (dictation) key on laptop keyboards.
pub(super) fn key_reports_function_flag(code: u16) -> bool {
    const CODES: [u16; 30] = [
        122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
        123, 124, 125, 126, 115, 119, 116, 121, 117, 114,
    ];
    CODES.contains(&code) || code == MICROPHONE_KEY_CODE
}

pub fn modifiers_from_flags(flags: u64) -> HotkeyModifiers {
    HotkeyModifiers {
        control: side_from_flags(
            flags,
            CONTROL_KEY_MASK,
            LEFT_CONTROL_MASK,
            RIGHT_CONTROL_MASK,
        ),
        option: side_from_flags(flags, OPTION_KEY_MASK, LEFT_OPTION_MASK, RIGHT_OPTION_MASK),
        shift: side_from_flags(flags, SHIFT_KEY_MASK, LEFT_SHIFT_MASK, RIGHT_SHIFT_MASK),
        command: side_from_flags(
            flags,
            COMMAND_KEY_MASK,
            LEFT_COMMAND_MASK,
            RIGHT_COMMAND_MASK,
        ),
        function: flags & FUNCTION_KEY_MASK != 0,
    }
}

/// Input without device flags (synthetic events) names no side.
pub(super) fn side_from_flags(
    flags: u64,
    general: u64,
    left: u64,
    right: u64,
) -> Option<ModifierSide> {
    match (flags & left != 0, flags & right != 0) {
        (true, false) => Some(ModifierSide::Left),
        (false, true) => Some(ModifierSide::Right),
        (true, true) => Some(ModifierSide::Both),
        (false, false) if flags & general != 0 => Some(ModifierSide::Either),
        _ => None,
    }
}

/// The bit [`PhysicalModifierKeys`] keeps for a tracked keyboard-page usage.
pub const fn physical_key_bit(usage: u16) -> Option<u8> {
    match usage {
        CAPS_LOCK_USAGE => Some(0),
        LEFT_CONTROL_USAGE => Some(1),
        LEFT_SHIFT_USAGE => Some(2),
        LEFT_OPTION_USAGE => Some(3),
        LEFT_COMMAND_USAGE => Some(4),
        RIGHT_CONTROL_USAGE => Some(5),
        RIGHT_SHIFT_USAGE => Some(6),
        RIGHT_OPTION_USAGE => Some(7),
        RIGHT_COMMAND_USAGE => Some(8),
        _ => None,
    }
}

/// The physical keys held right now, by HID keyboard-page usage, as the
/// macOS raw HID tracker reads them. A bit per tracked usage keeps the
/// snapshot `Copy` and cheap for the event tap.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PhysicalModifierKeys(u16);

impl PhysicalModifierKeys {
    const TRACKED_MASK: u16 = (1 << 9) - 1;

    pub const fn from_bits(bits: u16) -> Self {
        Self(bits & Self::TRACKED_MASK)
    }

    #[cfg(test)]
    pub fn from_usages(usages: impl IntoIterator<Item = u16>) -> Self {
        let mut bits = 0;
        for usage in usages {
            if let Some(bit) = physical_key_bit(usage) {
                bits |= 1 << bit;
            }
        }
        Self(bits)
    }

    pub const fn is_held(self, usage: u16) -> bool {
        match physical_key_bit(usage) {
            Some(bit) => self.0 & (1 << bit) != 0,
            None => false,
        }
    }
}

/// The CoreGraphics flags with the side bits macOS's HID keyboard filter
/// invents removed.
///
/// A Caps Lock remapped to Control arrives as Right Control, so a Right
/// Control shortcut would also start from Caps Lock. The raw HID tracker
/// still sees the physical key: when Caps Lock is held and a modifier's
/// side-specific bit is set without that side's physical key held, its side
/// bit is cleared and the general flag kept, which matches as either side.
/// A release, a side press the tracker already sees held, or an inactive
/// tracker (`None`) leaves `flags` untouched. Two lags limit correctness: if
/// Caps Lock's own flags event reaches the tap before the raw callback marks
/// Caps Lock held, the flags pass unchanged and a Right Control shortcut still
/// starts; if the callback for a real side key lags while Caps Lock is held,
/// that one event can lose the side until the next event. Without a held Caps
/// Lock nothing is dropped.
pub fn normalized_modifier_flags(flags: u64, physical: Option<PhysicalModifierKeys>) -> u64 {
    let Some(physical) = physical.filter(|keys| keys.is_held(CAPS_LOCK_USAGE)) else {
        return flags;
    };
    const SIDES: [(u64, u16, u64); 8] = [
        (LEFT_CONTROL_MASK, LEFT_CONTROL_USAGE, CONTROL_KEY_MASK),
        (RIGHT_CONTROL_MASK, RIGHT_CONTROL_USAGE, CONTROL_KEY_MASK),
        (LEFT_SHIFT_MASK, LEFT_SHIFT_USAGE, SHIFT_KEY_MASK),
        (RIGHT_SHIFT_MASK, RIGHT_SHIFT_USAGE, SHIFT_KEY_MASK),
        (LEFT_OPTION_MASK, LEFT_OPTION_USAGE, OPTION_KEY_MASK),
        (RIGHT_OPTION_MASK, RIGHT_OPTION_USAGE, OPTION_KEY_MASK),
        (LEFT_COMMAND_MASK, LEFT_COMMAND_USAGE, COMMAND_KEY_MASK),
        (RIGHT_COMMAND_MASK, RIGHT_COMMAND_USAGE, COMMAND_KEY_MASK),
    ];
    SIDES.iter().fold(flags, |flags, &(side, usage, general)| {
        if flags & side != 0 && !physical.is_held(usage) {
            (flags & !side) | general
        } else {
            flags
        }
    })
}

pub fn hotkey_conflicts(
    candidate: &HotkeyBinding,
    others: impl IntoIterator<Item = HotkeyBinding>,
) -> bool {
    others
        .into_iter()
        .any(|binding| candidate.overlaps(&binding))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuntimeHotkeys {
    pub dictation: RuntimeHotkey,
    pub paste_last: Option<RuntimeHotkey>,
    /// The capture shortcut, while captures are on (`cfg(hex_capture)`).
    pub capture: Option<RuntimeHotkey>,
    /// Labs › Annotate last 15 seconds shortcut (macOS 27+), while on and bound.
    pub capture_replay: Option<RuntimeHotkey>,
    /// Dictate without processing, while it is bound.
    pub raw_dictation: Option<RuntimeHotkey>,
    /// Labs › Transform typed text (Linux), while it is on and bound.
    pub typed_text: Option<RuntimeHotkey>,
    /// Labs › Second dictation shortcut, while it is on and bound.
    pub second_dictation: Option<RuntimeHotkey>,
    /// Labs › Model switch shortcut, while it is on and bound to a saved
    /// other model.
    pub model_switch: Option<RuntimeHotkey>,
    /// Labs › Meeting shortcut, while Meetings and the lab are on and bound.
    pub meeting: Option<RuntimeHotkey>,
    /// Labs › Translate (macOS), while it is available, the lab is on, and
    /// the shortcut is bound and shares no key.
    pub translate: Option<RuntimeHotkey>,
    /// Labs › More dictation shortcuts (macOS), while the Lab is on and each
    /// row is bound and shares no key.
    pub extra_dictation: [Option<RuntimeHotkey>; MAX_EXTRA_DICTATION_SHORTCUTS],
    /// Each extra row's activation mode, folded to one its binding can
    /// trigger.
    pub extra_dictation_modes: [ExtraDictationMode; MAX_EXTRA_DICTATION_SHORTCUTS],
    /// Toggle mode's cancel shortcut. Not among [`RuntimeHotkeys::all`]:
    /// Hex takes it only while a toggled recording runs, and with
    /// [`Self::cancel_any_mode`] while any recording runs.
    pub cancel: Option<RuntimeHotkey>,
    /// Whether that cancel shortcut applies in every trigger mode (Labs ›
    /// Cancel in any mode), not only in Toggle.
    pub cancel_any_mode: bool,
}

impl RuntimeHotkeys {
    /// The shortcuts [`Self::all`] lists by name, before the extra rows.
    const NAMED: usize = 10;

    /// Every shortcut Hex matches, for suppression and chord evidence.
    pub fn all(self) -> [Option<RuntimeHotkey>; Self::NAMED + MAX_EXTRA_DICTATION_SHORTCUTS] {
        let named: [_; Self::NAMED] = [
            Some(self.dictation),
            self.paste_last,
            self.capture,
            self.capture_replay,
            self.raw_dictation,
            self.typed_text,
            self.second_dictation,
            self.model_switch,
            self.meeting,
            self.translate,
        ];
        let mut all = [None; Self::NAMED + MAX_EXTRA_DICTATION_SHORTCUTS];
        all[..named.len()].copy_from_slice(&named);
        all[named.len()..].copy_from_slice(&self.extra_dictation);
        all
    }
}

impl AppSettings {
    /// Whether a recording takes its cancel shortcut in every trigger mode
    /// (Labs › Cancel in any mode): a held Hold capture, and a capture a
    /// double-tap locked, discard it as a toggled one does.
    pub fn cancel_in_any_mode(&self) -> bool {
        crate::labs::Feature::CancelAnyMode.saved_on(self)
    }
}

impl Default for RuntimeHotkeys {
    fn default() -> Self {
        Self {
            dictation: HotkeyBinding::default().runtime(),
            paste_last: Some(HotkeyBinding::paste_last_default().runtime()),
            capture: None,
            capture_replay: None,
            raw_dictation: None,
            typed_text: None,
            second_dictation: None,
            model_switch: None,
            meeting: None,
            translate: None,
            extra_dictation: [None; MAX_EXTRA_DICTATION_SHORTCUTS],
            extra_dictation_modes: [ExtraDictationMode::HoldOrDoubleTap;
                MAX_EXTRA_DICTATION_SHORTCUTS],
            cancel: None,
            cancel_any_mode: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps_lock_and(usages: impl IntoIterator<Item = u16>) -> PhysicalModifierKeys {
        PhysicalModifierKeys::from_usages([CAPS_LOCK_USAGE].into_iter().chain(usages))
    }

    #[test]
    fn a_binding_covers_only_its_own_modifiers_and_sides() {
        let left = modifiers_from_flags(OPTION_KEY_MASK | LEFT_OPTION_MASK);
        let right = modifiers_from_flags(OPTION_KEY_MASK | RIGHT_OPTION_MASK);
        let both = modifiers_from_flags(OPTION_KEY_MASK | LEFT_OPTION_MASK | RIGHT_OPTION_MASK);
        let either = HotkeyModifiers::option();
        assert!(either.covers(left));
        assert!(either.covers(right));
        assert!(either.covers(both));
        let right_binding = HotkeyModifiers {
            option: Some(ModifierSide::Right),
            ..Default::default()
        };
        assert!(right_binding.covers(right));
        assert!(!right_binding.covers(left));
        assert!(!right_binding.covers(both));
        let both_binding = HotkeyModifiers {
            option: Some(ModifierSide::Both),
            ..Default::default()
        };
        assert!(both_binding.covers(left));
        assert!(both_binding.covers(right));
        assert!(both_binding.covers(both));
        // A keyless chord's own keys may go down one at a time; another
        // modifier is not covered.
        let control_option = HotkeyModifiers::control_option();
        assert!(control_option.covers(modifiers_from_flags(CONTROL_KEY_MASK | LEFT_CONTROL_MASK)));
        assert!(!control_option.covers(modifiers_from_flags(COMMAND_KEY_MASK | LEFT_COMMAND_MASK)));
    }

    #[test]
    fn a_remapped_caps_lock_loses_the_right_control_side() {
        let remapped = normalized_modifier_flags(
            CONTROL_KEY_MASK | RIGHT_CONTROL_MASK,
            Some(caps_lock_and([])),
        );
        assert_eq!(remapped, CONTROL_KEY_MASK);
        assert_eq!(
            modifiers_from_flags(remapped).control,
            Some(ModifierSide::Either)
        );
    }

    #[test]
    fn a_real_right_control_press_is_untouched() {
        let flags = CONTROL_KEY_MASK | RIGHT_CONTROL_MASK;
        assert_eq!(
            normalized_modifier_flags(flags, Some(caps_lock_and([RIGHT_CONTROL_USAGE]))),
            flags
        );
    }

    #[test]
    fn flags_are_untouched_without_caps_lock() {
        let flags = CONTROL_KEY_MASK | RIGHT_CONTROL_MASK;
        assert_eq!(
            normalized_modifier_flags(
                flags,
                Some(PhysicalModifierKeys::from_usages([RIGHT_SHIFT_USAGE]))
            ),
            flags
        );
    }

    #[test]
    fn an_inactive_tracker_leaves_flags_untouched() {
        let flags = CONTROL_KEY_MASK | RIGHT_CONTROL_MASK;
        assert_eq!(normalized_modifier_flags(flags, None), flags);
    }

    #[test]
    fn every_side_is_normalized_and_keeps_its_general_flag() {
        let flags = OPTION_KEY_MASK
            | RIGHT_OPTION_MASK
            | COMMAND_KEY_MASK
            | RIGHT_COMMAND_MASK
            | SHIFT_KEY_MASK
            | LEFT_SHIFT_MASK;
        let normalized = normalized_modifier_flags(flags, Some(caps_lock_and([LEFT_SHIFT_USAGE])));
        assert_eq!(
            normalized,
            OPTION_KEY_MASK | COMMAND_KEY_MASK | SHIFT_KEY_MASK | LEFT_SHIFT_MASK
        );
        let held = modifiers_from_flags(normalized);
        assert_eq!(held.shift, Some(ModifierSide::Left));
        assert_eq!(held.option, Some(ModifierSide::Either));
        assert_eq!(held.command, Some(ModifierSide::Either));
    }

    #[test]
    fn untracked_usages_are_ignored() {
        let keys = PhysicalModifierKeys::from_usages([0x04, CAPS_LOCK_USAGE]);
        assert!(keys.is_held(CAPS_LOCK_USAGE));
        assert!(!keys.is_held(0x04));
    }

    /// The saved cancel shortcut takes effect in Toggle only, as it always
    /// has, until Labs › Cancel in any mode turns it on for every trigger
    /// mode (issue 3399).
    #[test]
    fn a_custom_cancel_shortcut_takes_effect_in_every_mode_only_with_its_lab() {
        let custom = HotkeyBinding {
            modifiers: HotkeyModifiers::default(),
            key: Some(HotkeyKey {
                code: 105,
                label: "F13".into(),
            }),
        };
        for mode in crate::dictation::ShortcutMode::ALL {
            let without = AppSettings {
                shortcut_mode: mode,
                cancel_hotkey: custom.clone(),
                ..Default::default()
            };
            let with = AppSettings {
                shortcut_mode: mode,
                cancel_hotkey: custom.clone(),
                labs: crate::app_settings::LabsSettings {
                    cancel_any_mode: true,
                    ..Default::default()
                },
                ..Default::default()
            };
            let toggle = mode == crate::dictation::ShortcutMode::Toggle;
            assert_eq!(
                without.active_cancel_hotkey(),
                toggle.then_some(&custom),
                "{mode:?} without the lab"
            );
            assert_eq!(
                with.active_cancel_hotkey(),
                Some(&custom),
                "{mode:?} with the lab"
            );
            assert_eq!(
                without.runtime_hotkeys().cancel,
                toggle.then(|| custom.runtime()),
                "{mode:?} without the lab"
            );
            assert!(
                !without.runtime_hotkeys().cancel_any_mode,
                "{mode:?}: the lab is off"
            );
            assert_eq!(with.runtime_hotkeys().cancel, Some(custom.runtime()));
            assert!(with.runtime_hotkeys().cancel_any_mode, "{mode:?}");
        }
    }

    /// A custom cancel key and its lab survive save and load, and a load
    /// with the lab off keeps the saved key for when it is turned back on.
    #[test]
    fn a_custom_cancel_key_and_its_lab_survive_save_and_load() {
        let directory = std::env::temp_dir().join(format!(
            "hex-cancel-any-mode-{}-{}",
            std::process::id(),
            SETTINGS_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        let custom = HotkeyBinding {
            modifiers: HotkeyModifiers::default(),
            key: Some(HotkeyKey {
                code: 105,
                label: "F13".into(),
            }),
        };

        let mut settings = AppSettings {
            shortcut_mode: crate::dictation::ShortcutMode::Hold,
            cancel_hotkey: custom.clone(),
            ..Default::default()
        };
        settings.labs.cancel_any_mode = true;
        settings.write_to(&path).unwrap();
        let loaded = AppSettings::load_from(&path).unwrap();
        assert_eq!(loaded.cancel_hotkey, custom);
        assert!(loaded.labs.cancel_any_mode);
        assert_eq!(loaded.active_cancel_hotkey(), Some(&custom));

        // Off, the key stays saved; only its effect waits for the lab.
        settings.labs.cancel_any_mode = false;
        settings.write_to(&path).unwrap();
        let loaded = AppSettings::load_from(&path).unwrap();
        assert_eq!(loaded.cancel_hotkey, custom);
        assert!(!loaded.labs.cancel_any_mode);
        assert_eq!(loaded.active_cancel_hotkey(), None);

        let _ = fs::remove_dir_all(directory);
    }
}
