//! The keys the capsule takes from Hex's tap or the Windows keyboard hook,
//! and which of them each of its states takes.

/// The keys the capsule takes from Hex's tap while it is on screen: it never
/// takes focus, so these never reach the app in front. Windows hands them over
/// from its keyboard hook, where the overlay never takes the keyboard either.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapsuleKeys {
    /// The picker: the capture shortcut ([`CapsuleKey::Shortcut`]) and Escape.
    Picker,
    /// The open list: every key press without ⌘ or ⌃ (Ctrl, Alt or the Windows
    /// key on Windows) that isn't one of Hex's shortcuts.
    List,
    /// A capture's suggestions: the capture shortcut, which opens the
    /// search ([`CapsuleKey::Shortcut`]), Shift, and a mouse press
    /// ([`CapsuleKey::Press`]) that may fold them. `cycle`: Return and Tab
    /// too, for the toast that offers one guess at a time. `search`: the
    /// pointer moved onto them, so a key that types text
    /// ([`opens_search`]) starts the search with it.
    Suggest { cycle: bool, search: bool },
    /// A capture's suggestions with Labs › Arrow keys pick a session: what
    /// [`CapsuleKeys::Suggest`] takes, and Up, Down, Return and Escape too,
    /// so the highlighted session is sent without the pointer. `search` as
    /// in `Suggest`.
    Arrows { search: bool },
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
/// How far an edit or caret move steps in the open search field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextStep {
    Char,
    Word,
    Line,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
/// An editing key in the open search field (`CapsuleKeys::List`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditKey {
    Backspace(TextStep),
    Delete(TextStep),
    Left { step: TextStep, shift: bool },
    Right { step: TextStep, shift: bool },
    Home { shift: bool },
    End { shift: bool },
    SelectAll,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
/// A key the capsule gets from Hex's tap, or from the Windows keyboard hook.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CapsuleKey {
    /// The capture shortcut: the picker records what it is on, and the
    /// suggestions open the search.
    Shortcut,
    Escape,
    /// What a key types in the list, in the active layout.
    Text(String),
    Edit(EditKey),
    Up,
    Down,
    /// Return or Enter, ⇧ for always.
    Return {
        shift: bool,
    },
    /// Tab, ⇧ for back: the toast's next guess.
    Tab {
        shift: bool,
    },
    /// Shift went down (true) or up while the list or suggestions show.
    Shift(bool),
    /// A mouse button went down anywhere, while the list is open. The click
    /// still reaches the app under it.
    Press,
}

impl CapsuleKey {
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    /// Whether holding this key in the open search list repeats its edit,
    /// navigation, or character entry rather than firing a one-shot action.
    pub fn repeats_in_search(&self) -> bool {
        matches!(
            self,
            Self::Edit(
                EditKey::Backspace(_)
                    | EditKey::Delete(_)
                    | EditKey::Left { .. }
                    | EditKey::Right { .. }
            ) | Self::Up
                | Self::Down
                | Self::Text(_)
        )
    }
}

pub(super) fn takes(keys: CapsuleKeys, key: &CapsuleKey) -> bool {
    match (keys, key) {
        (CapsuleKeys::Picker, CapsuleKey::Shortcut | CapsuleKey::Escape) => true,
        (
            CapsuleKeys::Suggest { .. },
            CapsuleKey::Shortcut | CapsuleKey::Press | CapsuleKey::Shift(_),
        ) => true,
        (
            CapsuleKeys::Suggest {
                cycle: true,
                search: true,
            },
            CapsuleKey::Return { shift: false } | CapsuleKey::Tab { .. },
        ) => true,
        (
            CapsuleKeys::Arrows { .. },
            CapsuleKey::Shortcut
            | CapsuleKey::Press
            | CapsuleKey::Shift(_)
            | CapsuleKey::Up
            | CapsuleKey::Down
            | CapsuleKey::Return { .. }
            | CapsuleKey::Escape,
        ) => true,
        (
            CapsuleKeys::Suggest { search: true, .. } | CapsuleKeys::Arrows { search: true },
            CapsuleKey::Text(typed),
        ) => opens_search(typed),
        (CapsuleKeys::List, key) => !matches!(key, CapsuleKey::Shortcut),
        _ => false,
    }
}

/// Whether `typed` over the suggestions starts a search with it: text
/// that begins with something other than a space.
pub fn opens_search(typed: &str) -> bool {
    typed.chars().next().is_some_and(|c| !c.is_whitespace())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// What the tap does with a key press while the list is open.
#[derive(Debug, Eq, PartialEq)]
pub enum ListTap {
    /// Not the list's: ⌘ or ⌃ held, or one of Hex's shortcuts.
    Pass,
    /// Kept from the app; the list does nothing with it.
    Swallow,
    Key(CapsuleKey),
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_select_all(code: u16, typed: &str) -> bool {
    #[cfg(target_os = "macos")]
    if let Some(matches) = crate::keyboard::is_command_char(code, 'a') {
        return matches;
    }
    typed.eq_ignore_ascii_case("a") || (typed.is_empty() && code == 0)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// The list's reading of a key press, `typed` being what it types in the
/// active layout.
pub fn list_key(code: u16, flags: u64, typed: &str) -> ListTap {
    const COMMAND: u64 = 1 << 20;
    const OPTION: u64 = 1 << 19;
    const CONTROL: u64 = 1 << 18;
    const SHIFT: u64 = 1 << 17;
    if flags & CONTROL != 0 {
        return ListTap::Pass;
    }
    let shift = flags & SHIFT != 0;
    if flags & COMMAND != 0 {
        if flags & OPTION != 0 {
            return ListTap::Pass;
        }
        let edit = match code {
            51 if !shift => EditKey::Backspace(TextStep::Line),
            123 => EditKey::Left {
                step: TextStep::Line,
                shift,
            },
            124 => EditKey::Right {
                step: TextStep::Line,
                shift,
            },
            _ if !shift && is_select_all(code, typed) => EditKey::SelectAll,
            _ => return ListTap::Pass,
        };
        return ListTap::Key(CapsuleKey::Edit(edit));
    }
    let step = if flags & OPTION != 0 {
        TextStep::Word
    } else {
        TextStep::Char
    };
    let key = match code {
        53 => CapsuleKey::Escape,
        36 | 76 => CapsuleKey::Return { shift },
        48 => CapsuleKey::Tab { shift },
        126 => CapsuleKey::Up,
        125 => CapsuleKey::Down,
        51 => CapsuleKey::Edit(EditKey::Backspace(step)),
        117 => CapsuleKey::Edit(EditKey::Delete(step)),
        123 => CapsuleKey::Edit(EditKey::Left { step, shift }),
        124 => CapsuleKey::Edit(EditKey::Right { step, shift }),
        115 => CapsuleKey::Edit(EditKey::Home { shift }),
        119 => CapsuleKey::Edit(EditKey::End { shift }),
        _ => match typed.chars().next() {
            Some(_) if !typed.chars().any(char::is_control) => CapsuleKey::Text(typed.into()),
            _ => return ListTap::Swallow,
        },
    };
    ListTap::Key(key)
}
