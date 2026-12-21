//! Private host windows excluded from every capture and window target.
//!
//! The v15 recording HUD registers its Rune windows with the Hex host; the
//! host mirrors those IDs here. Unlike ordinary own-window exclusions, these
//! stay excluded even while overlays are recorded or when
//! `ALLOWED_OWN_WINDOW` names one.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};

static PRIVATE_EXCLUDED_WINDOWS: LazyLock<Mutex<Vec<u32>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

/// The Capture History window. It is not a private HUD window: it stays out
/// of window pickers and target discovery unless a still-screenshot picker
/// names its exact ID.
static HISTORY_EXCLUDED_WINDOW: AtomicU32 = AtomicU32::new(0);

/// Replaces the private-excluded window IDs (zero ignored and deduplicated).
pub fn set_private_excluded_windows(ids: Vec<u32>) {
    let mut windows: Vec<u32> = ids.into_iter().filter(|&id| id != 0).collect();

    windows.sort_unstable();
    windows.dedup();
    *PRIVATE_EXCLUDED_WINDOWS
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = windows;
}

/// The private-excluded window IDs, sorted and deduplicated.
pub fn private_excluded_windows() -> Vec<u32> {
    PRIVATE_EXCLUDED_WINDOWS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Whether `window` is a private-excluded window.
pub fn is_private_excluded(window: u32) -> bool {
    private_excluded_windows().contains(&window)
}

/// Replaces the Capture History window ID (zero or `None` clears it).
pub fn set_history_excluded_window(window: Option<u32>) {
    let window = window.filter(|&id| id != 0).unwrap_or(0);
    HISTORY_EXCLUDED_WINDOW.store(window, Ordering::Release);
}

/// The Capture History window ID, when one is registered.
pub fn history_excluded_window() -> Option<u32> {
    let window = HISTORY_EXCLUDED_WINDOW.load(Ordering::Acquire);
    (window != 0).then_some(window)
}

/// How a capture filter treats one shareable window.
pub(super) struct WindowExclusion<'a> {
    pub our_pid: i32,
    pub excluded_ids: &'a [u32],
    pub always_excluded: &'a [u32],
    pub private_excluded: &'a [u32],
    pub own_chrome: bool,
    pub allowed_own_window: u32,
}

impl WindowExclusion<'_> {
    /// Whether the window is left out of the capture filter. Private windows
    /// stay excluded even when `allowed_own_window` names them; every other
    /// window keeps the existing own-window rules.
    pub(super) fn excludes(
        &self,
        window: u32,
        owner_pid: impl FnOnce() -> Option<i32>,
        layer: i32,
    ) -> bool {
        if self.private_excluded.contains(&window) {
            return true;
        }
        if self.allowed_own_window != 0 && self.allowed_own_window == window {
            return false;
        }
        self.always_excluded.contains(&window)
            || self.excluded_ids.contains(&window)
            || (self.own_chrome && owner_pid() == Some(self.our_pid) && layer != 0)
    }
}

/// Message when a capture tries to record a private host window directly.
pub(super) const PRIVATE_TARGET_ERROR: &str = "The recording HUD window cannot be recorded";

/// Whether a window target names a private-excluded window.
pub(super) fn private_target_error(
    target: &crate::model::TargetInfo,
    private_excluded: &[u32],
) -> Option<&'static str> {
    let window_id = target.window_id?;

    private_excluded
        .contains(&window_id)
        .then_some(PRIVATE_TARGET_ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CaptureMode, TargetInfo};

    #[test]
    fn private_window_ids_round_trip_and_ignore_zero() {
        let previous = private_excluded_windows();

        set_private_excluded_windows(vec![0, 12, 12, 11]);
        assert_eq!(private_excluded_windows(), vec![11, 12]);
        assert!(is_private_excluded(12));
        assert!(!is_private_excluded(0));
        set_private_excluded_windows(Vec::new());
        assert!(private_excluded_windows().is_empty());
        set_private_excluded_windows(previous);
    }

    #[test]
    fn history_excluded_window_round_trips_and_ignores_zero() {
        let previous = history_excluded_window();

        set_history_excluded_window(Some(0));
        assert_eq!(history_excluded_window(), None);
        set_history_excluded_window(Some(41));
        assert_eq!(history_excluded_window(), Some(41));
        set_history_excluded_window(Some(42));
        assert_eq!(history_excluded_window(), Some(42));
        set_history_excluded_window(None);
        assert_eq!(history_excluded_window(), None);
        set_history_excluded_window(previous);
    }

    #[test]
    fn private_windows_stay_excluded_over_settings_and_allowed_own_window() {
        let own = 9;
        let hud = 31;
        let history = 32;
        let overlay = 33;
        let allowed_hud = WindowExclusion {
            our_pid: own,
            excluded_ids: &[],
            always_excluded: &[history],
            private_excluded: &[hud],
            own_chrome: false,
            allowed_own_window: hud,
        };

        assert!(
            allowed_hud.excludes(hud, || Some(own), 27),
            "HUD stays out when overlays are shown and the exact HUD is allowed"
        );
        assert!(allowed_hud.excludes(hud, || Some(own), 0));
        assert!(allowed_hud.excludes(hud, || Some(42), 27));
        assert!(
            allowed_hud.excludes(history, || Some(own), 27),
            "Capture History stays out of recordings by default"
        );

        let history_allowed = WindowExclusion {
            our_pid: own,
            excluded_ids: &[],
            always_excluded: &[history],
            private_excluded: &[hud],
            own_chrome: false,
            allowed_own_window: history,
        };
        assert!(
            !history_allowed.excludes(history, || Some(own), 27),
            "an exact History allowance keeps still window picks working"
        );
        assert!(history_allowed.excludes(hud, || Some(own), 27));

        let overlay_allowed = WindowExclusion {
            our_pid: own,
            excluded_ids: &[],
            always_excluded: &[],
            private_excluded: &[hud],
            own_chrome: true,
            allowed_own_window: overlay,
        };
        assert!(
            !overlay_allowed.excludes(overlay, || Some(own), 27),
            "ordinary allowed own-window overrides behave as before"
        );
        assert!(overlay_allowed.excludes(34, || Some(own), 27));
        assert!(!overlay_allowed.excludes(35, || Some(42), 0));
    }

    #[test]
    fn private_window_target_is_rejected_for_capture() {
        let target = |window_id| TargetInfo {
            mode: CaptureMode::Window,
            app: Some("Hex".into()),
            bundle_id: None,
            window_title: Some("Recording HUD".into()),
            window_id,
            display_id: 1,
            frame: crate::screens::with_scale([0.0, 0.0, 400.0, 300.0], 1.0),
        };
        let hud = 31;
        let history = 32;

        assert_eq!(
            private_target_error(&target(Some(hud)), &[hud]),
            Some(PRIVATE_TARGET_ERROR)
        );
        assert_eq!(private_target_error(&target(Some(history)), &[hud]), None);
        assert_eq!(private_target_error(&target(None), &[hud]), None);
    }
}
