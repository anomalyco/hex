//! The keys the capsule takes from Hex's tap or the Windows keyboard hook,
//! which of them each of its states takes, and the grab that holds them.

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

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
    /// A taken-back capture's suggestions, which an Undo reopened: what
    /// [`CapsuleKeys::Suggest`] takes, and Escape too, so the list folds
    /// back to the taken-back capsule. `search` as in `Suggest`.
    SuggestFold { search: bool },
    /// The `Always…` configurator over a finished capsule: Escape closes it,
    /// and a click away too. The capture shortcut stays the app's, so a new
    /// capture can start while the rule's scope is chosen; no typing, no
    /// list.
    Popover,
}

/// How far an edit or caret move steps in the open search field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextStep {
    Char,
    Word,
    Line,
}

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

/// A key the capsule gets from Hex's tap, from the Windows keyboard hook, or
/// on Wayland from its own surface while the search is open.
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
    /// Only the macOS tap and Windows hook see Shift on its own.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Shift(bool),
    /// A mouse button went down anywhere, while the list is open. The click
    /// still reaches the app under it. Linux's Wayland capsule closes its
    /// search from an outside press instead.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Press,
}

impl CapsuleKey {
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
            CapsuleKeys::SuggestFold { .. },
            CapsuleKey::Shortcut | CapsuleKey::Press | CapsuleKey::Shift(_) | CapsuleKey::Escape,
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
            CapsuleKeys::Suggest { search: true, .. }
            | CapsuleKeys::SuggestFold { search: true }
            | CapsuleKeys::Arrows { search: true },
            CapsuleKey::Text(typed),
        ) => opens_search(typed),
        (CapsuleKeys::List, key) => !matches!(key, CapsuleKey::Shortcut),
        // A click away and Escape, never the capture shortcut.
        (CapsuleKeys::Popover, key) => matches!(key, CapsuleKey::Escape | CapsuleKey::Press),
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

/// What an [`OnCapsuleKey`] does with one key.
type OnCapsuleKey = Arc<dyn Fn(CapsuleKey) + Send + Sync>;

struct KeyGrab {
    id: u64,
    keys: CapsuleKeys,
    on_key: OnCapsuleKey,
}

static GRAB: Mutex<Option<KeyGrab>> = Mutex::new(None);
static GRABS: AtomicU64 = AtomicU64::new(0);
/// [`GRAB`]'s keys for the tap, without its lock: 0 none, then
/// [`CapsuleKeys::code`].
static GRAB_KEYS: AtomicU8 = AtomicU8::new(0);

impl CapsuleKeys {
    /// The tap's lock-free reading of these keys, in [`GRAB_KEYS`].
    fn code(self) -> u8 {
        match self {
            Self::Picker => 1,
            Self::List => 4,
            // The tap reads these three the same way: [`takes`] tells them
            // apart.
            Self::Suggest { .. } | Self::Arrows { .. } | Self::SuggestFold { .. } => 6,
            Self::Popover => 7,
        }
    }
}

fn keys_code(keys: Option<CapsuleKeys>) -> u8 {
    keys.map_or(0, CapsuleKeys::code)
}

fn grab() -> MutexGuard<'static, Option<KeyGrab>> {
    GRAB.lock().unwrap_or_else(|error| error.into_inner())
}

/// The capsule takes `keys` until the guard drops; [`CapsuleKeyGrab::set`]
/// changes them. Each key goes to `on_key` on the listener's thread or, for
/// the open list, the tap's: it must not block. A newer grab replaces an
/// older one.
pub fn take_keys(
    keys: CapsuleKeys,
    on_key: impl Fn(CapsuleKey) + Send + Sync + 'static,
) -> CapsuleKeyGrab {
    let id = GRABS.fetch_add(1, Ordering::Relaxed) + 1;
    *grab() = Some(KeyGrab {
        id,
        keys,
        on_key: Arc::new(on_key),
    });
    GRAB_KEYS.store(keys_code(Some(keys)), Ordering::Release);
    CapsuleKeyGrab(id)
}

/// The capsule's keys; see [`take_keys`].
#[must_use = "the capsule lets the keys go when this drops"]
pub struct CapsuleKeyGrab(u64);

impl CapsuleKeyGrab {
    pub fn set(&self, keys: CapsuleKeys) {
        let mut grab = grab();
        if let Some(current) = grab.as_mut().filter(|grab| grab.id == self.0) {
            current.keys = keys;
            GRAB_KEYS.store(keys_code(Some(keys)), Ordering::Release);
        }
    }
}

impl Drop for CapsuleKeyGrab {
    fn drop(&mut self) {
        let mut grab = grab();
        if grab.as_ref().is_some_and(|grab| grab.id == self.0) {
            *grab = None;
            GRAB_KEYS.store(0, Ordering::Release);
        }
    }
}

/// Whether the capsule's picker is open.
pub fn picking() -> bool {
    GRAB_KEYS.load(Ordering::Acquire) == keys_code(Some(CapsuleKeys::Picker))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// Whether the capsule takes Escape from the listener: the picker and the
/// `Always…` configurator (an open list takes it at the tap).
pub fn wants_escape() -> bool {
    let keys = GRAB_KEYS.load(Ordering::Acquire);
    keys == keys_code(Some(CapsuleKeys::Picker)) || keys == keys_code(Some(CapsuleKeys::Popover))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// Whether the capsule's `Always…` configurator is open: it takes Escape
/// and a click away, and leaves the capture shortcut to a new capture.
pub fn popover_open() -> bool {
    GRAB_KEYS.load(Ordering::Acquire) == keys_code(Some(CapsuleKeys::Popover))
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
/// Whether the open list takes every key press at the tap.
pub fn list_open() -> bool {
    GRAB_KEYS.load(Ordering::Acquire) == keys_code(Some(CapsuleKeys::List))
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
/// Whether the capsule's suggestions show, taking the capture shortcut.
pub fn suggesting() -> bool {
    GRAB_KEYS.load(Ordering::Acquire)
        == keys_code(Some(CapsuleKeys::Suggest {
            cycle: false,
            search: false,
        }))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
/// Whether the capsule takes text now: the open list, or suggestions the
/// pointer moved onto (`CapsuleKeys::Suggest { search: true, .. }`). The
/// Windows hook is its only reader: the macOS tap reads the character itself.
pub fn takes_text() -> bool {
    grab().as_ref().is_some_and(|grab| match grab.keys {
        CapsuleKeys::List => true,
        CapsuleKeys::Suggest { search, .. }
        | CapsuleKeys::SuggestFold { search }
        | CapsuleKeys::Arrows { search } => search,
        CapsuleKeys::Picker | CapsuleKeys::Popover => false,
    })
}

/// Hands `key` to the capsule if its keys include it; false otherwise.
pub fn capsule_key(key: CapsuleKey) -> bool {
    let on_key = grab()
        .as_ref()
        .filter(|grab| takes(grab.keys, &key))
        .map(|grab| grab.on_key.clone());
    on_key.map(|on_key| on_key(key)).is_some()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_always_configurator_takes_escape_and_a_click_away_only() {
        let keys = CapsuleKeys::Popover;
        assert!(takes(keys, &CapsuleKey::Escape));
        assert!(takes(keys, &CapsuleKey::Press));
        // The capture shortcut stays free, so a new capture starts while the
        // rule's scope is chosen.
        for key in [
            CapsuleKey::Shortcut,
            CapsuleKey::Text("a".into()),
            CapsuleKey::Return { shift: false },
            CapsuleKey::Up,
            CapsuleKey::Shift(true),
            CapsuleKey::Edit(EditKey::Backspace(TextStep::Char)),
        ] {
            assert!(!takes(keys, &key), "{key:?} is not the popover's");
        }
    }

    #[test]
    fn a_taken_back_list_takes_escape_as_well_as_the_suggestions_keys() {
        for search in [false, true] {
            let keys = CapsuleKeys::SuggestFold { search };
            assert!(takes(keys, &CapsuleKey::Escape), "Escape folds it");
            assert!(takes(keys, &CapsuleKey::Shortcut));
            assert!(takes(keys, &CapsuleKey::Press));
            assert!(takes(keys, &CapsuleKey::Shift(true)));
            assert_eq!(
                takes(keys, &CapsuleKey::Text("h".into())),
                search,
                "typing searches only with the pointer on the rows"
            );
            assert!(!takes(keys, &CapsuleKey::Return { shift: false }));
            assert!(!takes(keys, &CapsuleKey::Up));
        }
    }
}
