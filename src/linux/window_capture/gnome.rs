//! GNOME focused-window capture for automatic dictation context.
//!
//! There is currently no permissible silent implementation here. GNOME
//! Shell's private org.gnome.Shell.Screenshot.ScreenshotWindow method does
//! capture the focused window, but GNOME 41 restricted that interface to
//! trusted core components. GNOME 49 and current main allow only
//! org.gnome.SettingsDaemon.MediaKeys and
//! org.freedesktop.impl.portal.desktop.gnome. Hex must not claim either name
//! to bypass that check.
//!
//! The private method also cannot provide a memory-only result to Hex: an
//! empty filename makes the shell put the PNG on the clipboard, while a
//! non-empty filename writes a file. The generic Screenshot portal is not a
//! substitute: its current GNOME backend has no active-window target, and
//! non-interactive access can present the portal's permission UI and returns
//! a URI. Never substitute a full-screen capture for the focused window.
//!
//! Upstream evidence:
//! - https://gitlab.gnome.org/GNOME/gnome-shell/-/commit/dd2cd6286cd3175e1518038a173218671adc68ea
//! - https://gitlab.gnome.org/GNOME/gnome-shell/-/blob/49.0/js/ui/screenshot.js
//! - https://gitlab.gnome.org/GNOME/gnome-shell/-/blob/51.0/js/ui/screenshot.js
//! - https://gitlab.gnome.org/GNOME/gnome-shell/-/blob/main/js/ui/screenshot.js
//! - https://gitlab.gnome.org/GNOME/xdg-desktop-portal-gnome/-/blob/main/src/screenshot.c

use crate::dictation::attachment::{ContextPart, ImageAttachment};

/// GNOME has no verified non-interactive, memory-only focused-window API for
/// an ordinary client. Keep this explicit so runtime integration cannot
/// mistake the private Shell interface or an interactive portal for support.
pub(crate) fn capture_active_window(_long_edge: u32) -> ContextPart<ImageAttachment> {
    ContextPart::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_does_not_claim_the_private_shell_or_interactive_portal() {
        assert_eq!(capture_active_window(1280), ContextPart::Unsupported);
    }
}
