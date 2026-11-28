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
/// A key the capsule gets from Hex's tap, or from the Windows keyboard hook.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CapsuleKey {
    /// The capture shortcut: the picker records what it is on, and the
    /// suggestions open the search.
    Shortcut,
    Escape,
    /// What a key types in the list, in the active layout.
    Text(String),
    Backspace,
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
