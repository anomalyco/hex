//! Keeps Hex's windows out of raw keyboard input, so screen readers and other
//! apps' keyboard hooks keep working while a Hex window is in front (#3348).
//!
//! winit signs every Rune app up for raw keyboard and mouse input when its
//! event loop starts, to report device events. Hex and Rune read none of
//! them. While the foreground window belongs to a process that reads raw
//! keyboard input and also runs a `WH_KEYBOARD_LL` hook (Hex's listener),
//! Windows stops calling every low-level keyboard hook in the session (see
//! `input::rearm`, #1901). NVDA hears its Insert and Caps Lock commands
//! through such a hook, so they did nothing over Hex's window until it was
//! minimized. Dropping the keyboard registration removes that condition;
//! the window's own key messages (`WM_KEYDOWN` and friends) are unaffected.

use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RIDEV_REMOVE, RegisterRawInputDevices};

/// HID usage page and usage of a keyboard (`HID_USAGE_PAGE_GENERIC`,
/// `HID_USAGE_GENERIC_KEYBOARD`).
const GENERIC_PAGE: u16 = 0x01;
const KEYBOARD_USAGE: u16 = 0x06;

/// Stops this process from receiving raw keyboard input. Run it on the UI
/// thread after Rune's event loop is built (the window's `on_window`); it is
/// harmless to repeat. Raw mouse input stays as winit registered it.
pub(crate) fn stop_raw_keyboard_input() {
    let device = RAWINPUTDEVICE {
        usUsagePage: GENERIC_PAGE,
        usUsage: KEYBOARD_USAGE,
        dwFlags: RIDEV_REMOVE,
        // RIDEV_REMOVE requires a null target.
        hwndTarget: std::ptr::null_mut(),
    };
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    // SAFETY: `device` is one live RAWINPUTDEVICE, passed with its size.
    if unsafe { RegisterRawInputDevices(&device, 1, size) } == 0 {
        tracing::warn!(
            error = %std::io::Error::last_os_error(),
            "could not stop raw keyboard input; screen reader keys may not work while Hex is in front"
        );
    }
}
