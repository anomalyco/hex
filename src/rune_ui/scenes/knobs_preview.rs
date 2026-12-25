//! Local Knobs preview: the new settings layout with fixture Capture panes.
//! Compiled only for local `live-knobs` inspector builds, not shipping builds
//! or the regular fixture scenes.

use super::*;

/// `mac-settings-rows` plus fixture Scrawl state and fixture capture history
/// so the Annotate and Capture panes are available to tune. It renders fixture
/// data only: no user settings, permissions, or capture history are read or
/// written, and every runtime gate still runs.
pub(super) fn scene(ui: &mut Ui) {
    super::lab_fixtures::settings_window(ui);
    #[cfg(hex_capture)]
    {
        ui.captures = captures::CapturesPane::fixture();
        ui.platform.scrawl = Some(platform::ScrawlView::preview());
        ui.settings.labs.capture = true;
        ui.settings.screenshots.intro_seen = true;
        ui.settings.capture.enabled = true;
        crate::labs::apply(&ui.settings.labs);
    }
}

#[cfg(all(test, hex_capture))]
mod tests;
