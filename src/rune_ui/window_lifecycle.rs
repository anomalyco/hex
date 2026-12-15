//! Window visibility and close lifecycle, and recovery when adopted settings
//! hide the pane on screen.

use super::*;

/// Closing the window saves pending text edits and stops a shortcut
/// recording, as leaving a pane does. Hex keeps running.
pub(super) fn on_visibility(ui: &mut Ui, visible: bool, tx: &mut Tx) {
    ui.on_screen = visible;
    if visible {
        ui.tick_at = 0.0;
        tx.wake_after(Duration::ZERO);
    }
}

pub(super) fn on_close(ui: &mut Ui, tx: &mut Tx) {
    ui.on_screen = false;
    release_compositor_resources();
    ui.leave_pane();
    // A hidden window only polls when woken, so poll's visibility check
    // cannot stop a playback that was running when it closed.
    if let Some(playback) = &mut ui.history.playback {
        playback.stop();
    }
    // Coming back to HUD Lab starts the demo again.
    if ui.pane == Pane::HudLab {
        ui.pane = Pane::General;
    }
    if let Service::Live(backend) = &mut ui.service {
        backend.closed();
    }
    // Windows destroys the closed window, so the next open makes a new one.
    #[cfg(target_os = "windows")]
    crate::windows::rune::keep_window_frame(tx);
    #[cfg(target_os = "macos")]
    crate::macos_rune::window_closed();
    #[cfg(not(target_os = "windows"))]
    let _ = tx;
}

/// Adopted settings may hide the pane on screen: the Hex Microphone turned off
/// from `hex settings` hides Voice Filter, and Labs › Modes editor turned off
/// while the editor shows hides Modes. The window leaves, Output standing in
/// for the editor it replaced. Returns whether the pane moved.
pub(super) fn leave_hidden_pane(ui: &mut Ui) -> bool {
    if ui.pane.shown(ui) {
        return false;
    }
    ui.pane = match ui.pane {
        #[cfg(all(target_os = "macos", hex_capture))]
        Pane::Screenshots if Pane::Annotate.shown(ui) => Pane::Annotate,
        Pane::Modes => Pane::Output,
        _ => Pane::General,
    };
    ui.close_modal();
    ui.open = None;
    true
}
