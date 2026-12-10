//! When the keys of a Hex shortcut may still be down, so a paste waits for
//! the modifiers a shortcut holds to come up.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};

use super::shortcut::Shortcut;

/// How long after a Wayland shortcut's last event its modifiers may still be
/// down. Hex cannot see them there, so this is the bounded estimate.
pub(super) const MODIFIER_GRACE: Duration = Duration::from_millis(250);
/// The longest a press without its release holds a paste back, for desktops
/// that drop the release.
pub(super) const HELD_LIMIT: Duration = Duration::from_secs(2);

/// When the keys of a Hex shortcut may still be down. Some Wayland
/// compositors (Hyprland) add every held physical modifier to virtual
/// keyboard input, turning a paste's Ctrl+V into Ctrl+Alt+V. Hex reads no
/// input devices, so the paste waits on the shortcut's own events: until a
/// modifier shortcut's release (portal Deactivated) plus [`MODIFIER_GRACE`],
/// and [`MODIFIER_GRACE`] after a `hex` command, whose keybinding is unknown.
#[derive(Clone, Debug, Default)]
pub(crate) struct ShortcutKeys(Arc<Mutex<HeldKeys>>);

#[derive(Debug, Default)]
pub(super) struct HeldKeys {
    /// Modifier shortcuts pressed without their release, by [`Shortcut::index`].
    pub(super) held: u16,
    pub(super) last: Option<Instant>,
}

impl HeldKeys {
    /// When a paste may send its shortcut, or `None` for now.
    pub(super) fn quiet_at(&self) -> Option<Instant> {
        let last = self.last?;
        Some(
            last + if self.held != 0 {
                HELD_LIMIT
            } else {
                MODIFIER_GRACE
            },
        )
    }
}

impl ShortcutKeys {
    fn update(&self, change: impl FnOnce(&mut HeldKeys)) {
        let mut keys = self.0.lock().unwrap_or_else(|error| error.into_inner());
        change(&mut keys);
        keys.last = Some(Instant::now());
    }

    pub(super) fn pressed(&self, shortcut: Shortcut) {
        self.update(|keys| keys.held |= 1 << shortcut.index());
    }

    pub(super) fn released(&self, shortcut: Shortcut) {
        self.update(|keys| keys.held &= !(1 << shortcut.index()));
    }

    pub(super) fn command(&self) {
        self.update(|_| {});
    }

    pub(super) fn released_all(&self) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .held = 0;
    }

    /// Whether a Hex shortcut is down now (pressed without its release), so
    /// a newer capture owns the modifiers a paste sees held.
    pub(crate) fn any_held(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .held
            != 0
    }

    /// Waits until the shortcut that asked for a paste has plausibly let
    /// go of its modifiers, or a release ends the wait early.
    pub(crate) fn settle(&self, stop: &AtomicBool) -> Result<()> {
        loop {
            if stop.load(Ordering::Acquire) {
                return Err(eyre!("paste cancelled while stopping the listener"));
            }
            let quiet_at = self
                .0
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .quiet_at();
            let Some(wait) = quiet_at.and_then(|at| at.checked_duration_since(Instant::now()))
            else {
                return Ok(());
            };
            thread::sleep(wait.min(Duration::from_millis(20)));
        }
    }
}
