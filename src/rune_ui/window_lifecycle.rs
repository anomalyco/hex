//! Window visibility and close lifecycle, system text-scale window sizing, and
//! recovery when adopted settings hide the pane on screen.

use std::cell::Cell;

use super::*;

/// Room kept around the window on a small screen, in logical pixels: a panel
/// or bar and the window manager's gaps.
const SCREEN_MARGIN: (f32, f32) = (40.0, 64.0);

/// Tolerance in logical pixels when deciding whether the user manually resized
/// the window away from Hex's last automatic size.
const AUTO_SIZE_EPSILON: f32 = 8.0;

/// Tracks the OS text-scale factor observed in [`view`] so a live window can
/// scale its opening size with `system_text_scale` (clamped to screen room)
/// without fighting manual user resizes or touching headless tests.
pub(super) struct WindowScale {
    observed: Cell<f32>,
    observed_logical: Cell<Option<(f32, f32)>>,
    applied: f32,
    auto_size: Option<(f32, f32)>,
}

impl Default for WindowScale {
    fn default() -> Self {
        Self {
            observed: Cell::new(1.0),
            observed_logical: Cell::new(None),
            applied: 1.0,
            auto_size: None,
        }
    }
}

impl WindowScale {
    /// Records the latest `cx.system_text_scale()` and zoomed viewport from
    /// [`view`].
    pub(super) fn observe(&self, text_scale: f32, zoomed_viewport: (f32, f32)) {
        let scale = sanitize_scale(text_scale);
        self.observed.set(scale);
        if zoomed_viewport.0 > 0.0 && zoomed_viewport.1 > 0.0 {
            self.observed_logical
                .set(Some((zoomed_viewport.0 * scale, zoomed_viewport.1 * scale)));
        }
    }

    /// The target size to request before opening a closed Linux window.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) fn size_before_open(&mut self, displays: &[rune::Display]) -> Option<(f32, f32)> {
        let scale = self.observed.get();
        if self.user_resized() {
            // Respect a user's manual resize; only clamp if a smaller screen
            // can't hold the standard window at 1.0×.
            return scaled_window_size(displays, 1.0);
        }
        let target = scaled_window_size(displays, scale)?;
        self.applied = scale;
        self.auto_size = Some(target);
        Some(target)
    }

    fn user_resized(&self) -> bool {
        let Some(actual) = self.observed_logical.get() else {
            return false;
        };
        let expected = self.auto_size.unwrap_or(WINDOW_SIZE);
        (actual.0 - expected.0).abs() > AUTO_SIZE_EPSILON
            || (actual.1 - expected.1).abs() > AUTO_SIZE_EPSILON
    }

    fn next_live_size(&mut self, displays: &[rune::Display]) -> Option<(f32, f32)> {
        let scale = self.observed.get();
        if (scale - self.applied).abs() < 0.01 {
            return None;
        }
        let was_user_resized = self.user_resized();
        self.applied = scale;
        if was_user_resized {
            return None;
        }
        let target = scaled_window_size(displays, scale)
            .or_else(|| (self.auto_size.is_some() && scale <= 1.0).then_some(WINDOW_SIZE))?;
        self.auto_size = Some(target);
        Some(target)
    }
}

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// The window's opening logical size for `displays` at `text_scale`: scaled
/// up when `text_scale > 1.0` so zoomed text keeps room, clamped to the
/// smallest connected display's room, and never under [`MIN_WINDOW_SIZE`].
/// Returns `None` at `1.0×` when the smallest display already fits
/// [`WINDOW_SIZE`], or when `displays` is empty.
pub(super) fn scaled_window_size(
    displays: &[rune::Display],
    text_scale: f32,
) -> Option<(f32, f32)> {
    let scale = sanitize_scale(text_scale).max(1.0);
    let (width, height) = displays
        .iter()
        .filter(|display| display.scale.is_finite() && display.scale > 0.0)
        .map(|display| {
            let logical = |pixels: u32| (f64::from(pixels) / display.scale).round() as f32;
            (logical(display.size.0), logical(display.size.1))
        })
        .filter(|&(width, height)| width > 0.0 && height > 0.0)
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)))?;
    let room = (width - SCREEN_MARGIN.0, height - SCREEN_MARGIN.1);
    let want = (
        (WINDOW_SIZE.0 * scale).round(),
        (WINDOW_SIZE.1 * scale).round(),
    );
    let least = MIN_WINDOW_SIZE;
    if scale == 1.0 && want.0 <= room.0 && want.1 <= room.1 {
        return None;
    }
    Some((
        want.0.min(room.0).max(least.0),
        want.1.min(room.1).max(least.1),
    ))
}

/// Resizes a live, resizable settings window when `system_text_scale` changes
/// (including the first frame after opening under GNOME text scaling) so the
/// zoomed UI opens with comfortable room on larger displays while respecting
/// manual user resizes.
pub(super) fn sync_window_scale(ui: &mut Ui, tx: &mut Tx) {
    if !ui.live() || !ui.on_screen || ui.tour.is_some() {
        return;
    }
    if let Some(size) = ui.window_scale.next_live_size(&rune::displays()) {
        tx.resize_window_instant(size);
    }
}

/// The window's zoomed layout size for overlay positioning, falling back to
/// `cx.window_size()` on the first frame before layout measurements land.
pub(super) fn viewport_size(cx: &Cx<Ui>) -> Option<[f32; 2]> {
    cx.layout_size("window").or_else(|| {
        let (w, h) = cx.window_size();
        (w > 0.0 && h > 0.0).then_some([w, h])
    })
}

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

#[cfg(test)]
mod window_scale_tests {
    use super::{WindowScale, scaled_window_size};
    use crate::rune_ui::{MIN_WINDOW_SIZE, WINDOW_SIZE};

    fn display(size: (u32, u32), scale: f64) -> rune::Display {
        rune::Display {
            id: None,
            name: None,
            position: (0, 0),
            size,
            scale,
            primary: true,
        }
    }

    #[test]
    fn large_screen_keeps_default_at_1x_and_scales_at_1_5x_and_2x() {
        let qhd = [display((2560, 1440), 1.0)];
        assert_eq!(scaled_window_size(&qhd, 1.0), None);
        assert_eq!(scaled_window_size(&qhd, 1.5), Some((1470.0, 1140.0)));
        assert_eq!(scaled_window_size(&qhd, 2.0), Some((1960.0, 1376.0)));

        let fhd = [display((1920, 1080), 1.0)];
        assert_eq!(scaled_window_size(&fhd, 1.5), Some((1470.0, 1016.0)));
        assert_eq!(scaled_window_size(&fhd, 2.0), Some((1880.0, 1016.0)));
    }

    #[test]
    fn small_screen_never_pushes_min_size_past_least_window_size() {
        let small = [display((1280, 720), 1.5)];
        assert_eq!(scaled_window_size(&small, 1.0), Some(MIN_WINDOW_SIZE));
        assert_eq!(scaled_window_size(&small, 1.5), Some(MIN_WINDOW_SIZE));
        assert_eq!(scaled_window_size(&small, 2.0), Some(MIN_WINDOW_SIZE));
        assert_eq!(scaled_window_size(&[], 1.5), None);
    }

    #[test]
    fn live_scaling_tracks_text_scale_and_respects_manual_resize() {
        let fhd = [display((1920, 1080), 1.0)];
        let mut ws = WindowScale::default();
        ws.observe(1.5, (WINDOW_SIZE.0 / 1.5, WINDOW_SIZE.1 / 1.5));
        assert_eq!(ws.next_live_size(&fhd), Some((1470.0, 1016.0)));
        assert_eq!(ws.next_live_size(&fhd), None);

        // Returning to 1.0× restores the default window size if unresized.
        ws.observe(1.0, (1470.0, 1016.0));
        assert_eq!(ws.next_live_size(&fhd), Some(WINDOW_SIZE));

        // After a manual user resize, text-scale changes zoom content without
        // overwriting the user's window dimensions.
        ws.observe(1.5, (1100.0 / 1.5, 820.0 / 1.5));
        assert_eq!(ws.next_live_size(&fhd), None);
    }
}
