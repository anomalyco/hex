//! Window discovery and hit testing for the picker’s cached target list.
use super::{Window, unified::Purpose};
use scrawl_capture::{capture, model::TargetInfo};

pub(super) fn history_id(allowed: bool) -> Option<u32> {
    #[cfg(all(target_os = "macos", hex_capture))]
    if allowed {
        return crate::capture_host::history_window();
    }
    #[cfg(not(all(target_os = "macos", hex_capture)))]
    let _ = allowed;
    None
}

pub(super) fn targets(own_window: Option<u32>) -> Vec<TargetInfo> {
    #[cfg(all(target_os = "macos", hex_capture))]
    if own_window.is_some() {
        return capture::list_selectable_windows_with_allowed_own(own_window);
    }
    #[cfg(not(all(target_os = "macos", hex_capture)))]
    let _ = own_window;
    capture::list_selectable_windows()
}

pub(super) fn picker_windows(
    targets: &[TargetInfo],
    scale: f64,
    own_window: Option<u32>,
) -> Vec<Window> {
    targets
        .iter()
        .filter_map(|target| Window::from_target(target, scale))
        .map(|mut window| {
            window.own = Some(window.id) == own_window;
            window
        })
        .collect()
}

pub(super) fn still_purpose(purpose: Purpose) -> bool {
    matches!(purpose, Purpose::Shot | Purpose::Text)
}

pub(super) fn hit(windows: &[Window], [x, y]: [f32; 2], allow_own: bool) -> Option<&Window> {
    windows.iter().find(|w| {
        let [wx, wy, ww, wh] = w.frame;
        (allow_own || !w.own) && x >= wx && x <= wx + ww && y >= wy && y <= wy + wh
    })
}
