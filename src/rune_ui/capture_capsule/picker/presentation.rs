//! Native placement, input and presentation for the picker.
use super::PickerState;
use rune::OverlayHandle;
use std::time::Instant;

/// The only native operations the picker needs for placement and input.
/// Reading the pointer never asks the window server to reposition it.
pub(super) trait Surface {
    fn pointer(&self) -> Option<(u32, crate::capture_host::DisplaySpace, [f32; 4], [f32; 2])>;
    fn place(&self, space: &crate::capture_host::DisplaySpace, display: [f32; 4]);
    fn input(&self, input: rune::OverlayInput);
    fn visible(&self, shown: bool);
}

impl Surface for OverlayHandle<PickerState> {
    fn pointer(&self) -> Option<(u32, crate::capture_host::DisplaySpace, [f32; 4], [f32; 2])> {
        super::pointer_display()
    }

    fn place(&self, space: &crate::capture_host::DisplaySpace, [x, y, w, h]: [f32; 4]) {
        // Use this display's scale and its local top-left origin.
        let [ox, oy] = space.origin.map(|v| (v / space.scale) as f32);
        self.set_display(space.target.clone());
        self.set_placement(Some(super::placement([x - ox, y - oy, w, h])));
        self.resize((w, h));
    }

    fn input(&self, input: rune::OverlayInput) {
        self.set_input(input);
    }

    fn visible(&self, shown: bool) {
        if shown {
            observe(self);
            self.show();
        } else {
            self.hide();
        }
    }
}

fn observe(overlay: &OverlayHandle<PickerState>) {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    let began = Instant::now();
    let before = overlay.surface_stats().totals;
    let handle = overlay.clone();
    overlay.after_presented(move |_, outcome, tx| {
        tx.live_only();
        let after = handle.surface_stats().totals;
        tracing::debug!(
            elapsed_us = began.elapsed().as_micros() as u64,
            configures = after.configures.saturating_sub(before.configures),
            presents = after.presents.saturating_sub(before.presents),
            ?outcome,
            "capture picker show presented"
        );
    });
}
