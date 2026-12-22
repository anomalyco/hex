//! The open search's keys from the capsule's own surface, where Hex has no
//! key tap to feed it: Linux Wayland with layer-shell (#4339). macOS and
//! Windows hand the search its keys from Hex's tap or hook, and their overlay
//! never takes the keyboard. Here the capsule asks for the keyboard while its
//! search types, and gives it back as soon as the search closes (Escape, a
//! click outside the capsule, or the keys going elsewhere), a session is
//! sent, or the capsule hides, so the app in front keeps its keys otherwise.

use std::time::Duration;

use rune::{Key, KeyEvent, Tx};

use super::flow::Input;
use super::surface::{PANEL_H, PANEL_W};
use super::{CapsuleState, key_input};
use crate::capture_host::{CapsuleKey, CapsuleKeys, EditKey, TextStep};

/// The outside-press catcher's compositor namespace.
pub(super) const OUTSIDE_NAMESPACE: &str = "hex-capture-outside";

/// Whether the capsule's surface takes the search's keys, and holds them now.
#[derive(Debug, Default)]
pub(super) struct SurfaceKeys {
    /// Decided when the overlay is made, as its key policy is.
    pub(super) on: bool,
    held: bool,
}

/// Whether the capsule's surface takes the open search's keys here: on a
/// Wayland compositor with layer-shell. X11, and XWayland where Rune never
/// shows an overlay that may take keys, keep the overlay keyless.
pub(super) fn wanted_here() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::linux::annotate_overlays::capsule_takes_search_keys()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// The overlay's key policy. `Exclusive` leaves a layer surface with no
/// keyboard until the search asks for it, so a click on a chip never moves
/// the keys off the app in front; it works on every layer-shell version.
pub(super) fn policy(on: bool) -> rune::KeyPolicy {
    if on {
        rune::KeyPolicy::Exclusive
    } else {
        rune::KeyPolicy::None
    }
}

/// Whether the capsule should hold the keyboard: only while its search types.
fn wants(s: &CapsuleState) -> bool {
    s.surface_keys.on && !s.still && s.flow.keys() == Some(CapsuleKeys::List)
}

/// Asks for the keyboard while the open search types, and gives it back the
/// moment it doesn't. While it holds them, a press outside the capsule's
/// panel closes the search, as a click away does on macOS and Windows.
pub(super) fn sync(s: &mut CapsuleState) {
    let overlay = s.overlay.clone();
    sync_with(s, |take| {
        let Some(overlay) = overlay else {
            return;
        };
        if take {
            overlay.request_keys();
            overlay.set_outside(Some(rune::OutsideArea {
                holes: vec![[0.0, 0.0, PANEL_W, PANEL_H]],
                ..Default::default()
            }));
        } else {
            overlay.set_outside(None);
            overlay.release_keys();
        }
    });
}

/// [`sync`]'s decision: calls `change(true)` to take the keys and
/// `change(false)` to give them back, once per change.
fn sync_with(s: &mut CapsuleState, change: impl FnOnce(bool)) {
    let want = wants(s);
    if want != s.surface_keys.held {
        s.surface_keys.held = want;
        change(want);
    }
}

/// The keys went elsewhere while the capsule held them: Rune let them go
/// after a stall, or the compositor moved them. The search closes as a click
/// away closes it; if the pointer is on the capsule it stays, and the next
/// poll asks for the keys again. True when an input was queued.
fn lost(s: &mut CapsuleState) -> bool {
    if !s.surface_keys.held {
        return false;
    }
    s.surface_keys.held = false;
    away(s)
}

/// A click away from the open search, for the next poll.
fn away(s: &mut CapsuleState) -> bool {
    if s.still || s.flow.keys() != Some(CapsuleKeys::List) {
        return false;
    }
    s.inbox.push(Input::ClickAway);
    true
}

/// The overlay's focus changed; losing it while holding the keys closes the
/// search ([`lost`]).
pub(super) fn on_focus(s: &mut CapsuleState, focused: bool, tx: &mut Tx) {
    if !focused && lost(s) {
        tx.wake_after(Duration::ZERO);
    }
}

/// A press outside the capsule's panel while the search holds the keys.
pub(super) fn on_outside(s: &mut CapsuleState, _: rune::PointerButton, tx: &mut Tx) {
    if s.surface_keys.held && away(s) {
        tx.wake_after(Duration::ZERO);
    }
}

/// A key the capsule's surface got: the open search takes it as the tap's
/// would be, on the next poll.
pub(super) fn on_key(s: &mut CapsuleState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !wants(s) {
        return false;
    }
    let Some(key) = capsule_key(ev) else {
        return false;
    };
    if tx.key_repeat() && !key.repeats_in_search() {
        return true;
    }
    s.inbox.push(key_input(key));
    tx.wake_after(Duration::ZERO);
    true
}

/// What `ev` is to the open search, with Linux's editing chords (Ctrl steps
/// by word, Ctrl+A selects all). `None`: not the search's, such as another
/// Ctrl or Super chord.
pub(super) fn capsule_key(ev: &KeyEvent) -> Option<CapsuleKey> {
    let mods = ev.mods;
    let shift = mods.shift;
    let step = if mods.cmd {
        TextStep::Word
    } else {
        TextStep::Char
    };
    if mods.logo {
        return None;
    }
    Some(match &ev.key {
        Key::Escape if !mods.cmd && !mods.alt => CapsuleKey::Escape,
        Key::Enter => CapsuleKey::Return { shift },
        Key::Tab if !mods.cmd && !mods.alt => CapsuleKey::Tab { shift },
        Key::Up if !mods.cmd => CapsuleKey::Up,
        Key::Down if !mods.cmd => CapsuleKey::Down,
        Key::Backspace => CapsuleKey::Edit(EditKey::Backspace(step)),
        Key::Delete => CapsuleKey::Edit(EditKey::Delete(step)),
        Key::Left => CapsuleKey::Edit(EditKey::Left { step, shift }),
        Key::Right => CapsuleKey::Edit(EditKey::Right { step, shift }),
        Key::Home => CapsuleKey::Edit(EditKey::Home { shift }),
        Key::End => CapsuleKey::Edit(EditKey::End { shift }),
        Key::Command('a') if !shift && !mods.alt => CapsuleKey::Edit(EditKey::SelectAll),
        // AltGr on Windows arrives with `cmd` and `alt`; Ctrl alone is a
        // shortcut, not text.
        Key::Text(typed)
            if (!mods.cmd || mods.alt)
                && !typed.is_empty()
                && !typed.chars().any(char::is_control) =>
        {
            CapsuleKey::Text(typed.clone())
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn key(key: Key, mods: Mods) -> Option<CapsuleKey> {
        capsule_key(&KeyEvent { key, mods })
    }

    const NONE: Mods = Mods::NONE;
    const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };
    const CTRL: Mods = Mods {
        cmd: true,
        ctrl: true,
        ..Mods::NONE
    };

    #[test]
    fn typing_and_list_keys_reach_the_search() {
        assert_eq!(
            key(Key::Text("ab".into()), NONE),
            Some(CapsuleKey::Text("ab".into()))
        );
        assert_eq!(
            key(Key::Text("A".into()), SHIFT),
            Some(CapsuleKey::Text("A".into()))
        );
        assert_eq!(key(Key::Escape, NONE), Some(CapsuleKey::Escape));
        assert_eq!(
            key(Key::Enter, SHIFT),
            Some(CapsuleKey::Return { shift: true })
        );
        assert_eq!(key(Key::Up, NONE), Some(CapsuleKey::Up));
        assert_eq!(key(Key::Down, NONE), Some(CapsuleKey::Down));
        assert_eq!(key(Key::Tab, SHIFT), Some(CapsuleKey::Tab { shift: true }));
    }

    #[test]
    fn ctrl_edits_by_word_and_selects_all() {
        assert_eq!(
            key(Key::Backspace, NONE),
            Some(CapsuleKey::Edit(EditKey::Backspace(TextStep::Char)))
        );
        assert_eq!(
            key(Key::Backspace, CTRL),
            Some(CapsuleKey::Edit(EditKey::Backspace(TextStep::Word)))
        );
        assert_eq!(
            key(
                Key::Left,
                Mods {
                    shift: true,
                    ..CTRL
                }
            ),
            Some(CapsuleKey::Edit(EditKey::Left {
                step: TextStep::Word,
                shift: true
            }))
        );
        assert_eq!(
            key(Key::Command('a'), CTRL),
            Some(CapsuleKey::Edit(EditKey::SelectAll))
        );
    }

    #[test]
    fn shortcuts_and_control_text_are_not_the_searchs() {
        assert_eq!(key(Key::Command('v'), CTRL), None);
        assert_eq!(key(Key::Text("x".into()), CTRL), None);
        assert_eq!(
            key(
                Key::Text("a".into()),
                Mods {
                    logo: true,
                    ..Mods::NONE
                }
            ),
            None
        );
        assert_eq!(key(Key::Text("\u{8}".into()), NONE), None);
        assert_eq!(key(Key::Function(5), NONE), None);
    }

    fn searching() -> CapsuleState {
        use super::super::flow::{Dest, Route};
        let mut s = CapsuleState::new(false);
        s.surface_keys.on = true;
        s.flow.input(
            Input::Routed(Route::Guess {
                suggested: vec![
                    Dest::new("SEER", "same page"),
                    Dest::new("HEX", "last sent"),
                ],
                recent: vec![Dest::new("HOME", "yesterday")],
                site: None,
            }),
            0.0,
        );
        s.flow.input(Input::OpenList, 0.5);
        assert_eq!(s.flow.keys(), Some(CapsuleKeys::List));
        s
    }

    /// What [`sync_with`] asked for: `Some(true)` take, `Some(false)` give back.
    fn synced(s: &mut CapsuleState) -> Option<bool> {
        let mut asked = None;
        sync_with(s, |take| asked = Some(take));
        asked
    }

    #[test]
    fn the_keys_are_taken_only_while_the_search_types() {
        let mut s = searching();
        assert_eq!(synced(&mut s), Some(true));
        assert_eq!(synced(&mut s), None, "once");

        let mut off = searching();
        off.surface_keys.on = false;
        assert_eq!(synced(&mut off), None, "macOS, Windows, X11, XWayland");

        let mut still = searching();
        still.still = true;
        assert_eq!(synced(&mut still), None, "stills never take keys");
    }

    #[test]
    fn escape_a_send_and_a_click_away_give_the_keys_back() {
        for input in [
            Input::Escape,
            Input::Send { always: false },
            Input::ClickAway,
        ] {
            let mut s = searching();
            assert_eq!(synced(&mut s), Some(true));
            s.flow.input(input.clone(), 1.0);
            assert_eq!(synced(&mut s), Some(false), "{input:?}");
        }
    }

    #[test]
    fn a_press_outside_closes_the_search_only_while_it_holds_the_keys() {
        let mut s = searching();
        assert!(!(s.surface_keys.held && away(&mut s)));
        synced(&mut s);
        assert!(s.surface_keys.held && away(&mut s));
        assert_eq!(s.inbox, [Input::ClickAway]);
    }

    #[test]
    fn losing_the_keys_closes_the_search_or_asks_again() {
        let mut s = searching();
        assert!(!lost(&mut s), "never held");
        synced(&mut s);
        assert!(lost(&mut s));
        assert!(!s.surface_keys.held);
        assert_eq!(s.inbox, [Input::ClickAway]);
        // Under the pointer the click away leaves the search open, so the
        // keys are asked for again rather than left with a stale hold.
        s.flow.hover(true, 1.0);
        for input in std::mem::take(&mut s.inbox) {
            s.flow.input(input, 1.0);
        }
        assert_eq!(s.flow.keys(), Some(CapsuleKeys::List));
        assert_eq!(synced(&mut s), Some(true));
    }

    #[test]
    fn keyless_overlays_keep_rune_s_default_policy() {
        assert_eq!(policy(false), rune::KeyPolicy::None);
        assert_eq!(policy(true), rune::KeyPolicy::Exclusive);
    }
}
