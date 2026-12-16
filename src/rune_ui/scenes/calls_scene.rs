//! Calls seen in the fixture scenes.

use super::super::{Ui, calls, modes};

/// Saturday, 21 November 2026, 12:00 UTC: the Calls fixtures' now.
pub(super) const CALLS_NOW_MS: i64 = 1_795_262_400_000;

/// Calls Hex saw: Slack and Zoom with their catalog icons, Google Meet's
/// website, and one other website.
pub(super) fn calls_fixture(ui: &mut Ui, open: bool) {
    use crate::meeting::seen_calls::SeenCall;
    let hour = 60 * 60 * 1000;
    let seen = |key: &str, label: &str, application: Option<&str>, ago: i64| SeenCall {
        key: key.into(),
        label: label.into(),
        application: application.map(Into::into),
        last_seen_ms: CALLS_NOW_MS - ago * hour,
    };
    modes::fixture_call_catalog(ui);
    calls::fixture(
        ui,
        vec![
            seen(
                "com.tinyspeck.slackmacgap",
                "Slack huddles",
                Some("com.tinyspeck.slackmacgap"),
                2,
            ),
            seen("us.zoom.xos", "Zoom", Some("us.zoom.xos"), 26),
            seen("meet.google.com", "Google Meet", None, 50),
            seen("calls.example.org", "calls.example.org", None, 24 * 9),
        ],
        CALLS_NOW_MS,
        open,
    );
}
