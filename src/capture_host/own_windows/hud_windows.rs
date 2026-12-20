//! Lifecycle-safe registry for the v15 recording HUD's Rune windows.
//!
//! HUD windows are private: a recording never includes them, even with
//! `capture.show_overlays_in_recordings` on or an exact own-window allowance,
//! and input filtering ignores events over them. Each registration owns one
//! optional window ID. Updating replaces only that registration's ID, and
//! dropping or unregistering removes only that registration's ID, so a stale
//! handle never clears a newer or reused window.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct Entry {
    token: u64,
    window: Option<u32>,
}

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
static ENTRIES: LazyLock<Mutex<Vec<Entry>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn entries() -> MutexGuard<'static, Vec<Entry>> {
    ENTRIES.lock().unwrap_or_else(|error| error.into_inner())
}

fn normalize(window: Option<u32>) -> Option<u32> {
    window.filter(|&id| id != 0)
}

fn ids(entries: &[Entry]) -> Vec<u32> {
    let mut ids = Vec::new();

    for window in entries.iter().filter_map(|entry| entry.window) {
        if !ids.contains(&window) {
            ids.push(window);
        }
    }
    ids
}

/// Every live HUD window ID, deduplicated, in registration order.
pub fn hud_window_ids() -> Vec<u32> {
    ids(&entries())
}

/// Whether `window` is a registered HUD window.
pub fn is_hud_window(window: u32) -> bool {
    window != 0 && entries().iter().any(|entry| entry.window == Some(window))
}

/// A private HUD Rune window registration. Keep it alive as long as the
/// window exists; dropping it unregisters the window. Call
/// [`Self::set_window`] from Rune's `on_created` callback, or pass the
/// precreated window ID at registration.
#[must_use = "dropping the registration unregisters the HUD window"]
pub struct HudWindowRegistration {
    token: u64,
    removed: bool,
}

/// Registers a private HUD Rune window. Pass the precreated window ID when
/// one already exists, or `None` and call [`HudWindowRegistration::set_window`]
/// when Rune reports it.
pub fn register_hud_window(window: Option<u32>) -> HudWindowRegistration {
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);

    let window = normalize(window);

    let (old, new) = {
        let mut entries = entries();

        let old = ids(&entries);

        entries.push(Entry { token, window });
        let new = ids(&entries);
        (old, new)
    };
    if old != new {
        super::on_hud_windows_changed(&old, &new);
    }
    HudWindowRegistration {
        token,
        removed: false,
    }
}

impl HudWindowRegistration {
    /// Replaces this registration's window ID. `None` or `0` clears it while
    /// keeping the registration alive for a later `on_created` ID.
    pub fn set_window(&self, window: Option<u32>) {
        let window = normalize(window);

        let (old, new) = {
            let mut entries = entries();

            let old = ids(&entries);
            let Some(entry) = entries.iter_mut().find(|entry| entry.token == self.token) else {
                return;
            };
            if entry.window == window {
                return;
            }
            entry.window = window;
            let new = ids(&entries);
            (old, new)
        };
        if old != new {
            super::on_hud_windows_changed(&old, &new);
        }
    }

    /// This registration's current window ID, if Rune has reported one.
    pub fn window(&self) -> Option<u32> {
        entries()
            .iter()
            .find(|entry| entry.token == self.token)
            .and_then(|entry| entry.window)
    }

    /// Unregisters this HUD window now; dropping has the same effect.
    pub fn unregister(mut self) {
        self.remove();
    }

    fn remove(&mut self) {
        if self.removed {
            return;
        }
        self.removed = true;

        let (old, new) = {
            let mut entries = entries();

            let old = ids(&entries);

            entries.retain(|entry| entry.token != self.token);
            let new = ids(&entries);
            (old, new)
        };
        if old != new {
            super::on_hud_windows_changed(&old, &new);
        }
    }
}

impl Drop for HudWindowRegistration {
    fn drop(&mut self) {
        self.remove();
    }
}
