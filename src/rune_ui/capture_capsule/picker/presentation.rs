//! Opt-in native proof of the picker show, distinct from CPU layout probes.
use super::PickerState;
use rune::OverlayHandle;
use std::time::Instant;

pub(super) fn observe(overlay: &OverlayHandle<PickerState>) {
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
