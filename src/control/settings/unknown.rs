//! Explains an unknown setting name, including retired Lab migrations and
//! a close-match suggestion.

use super::{ControlError, RETIRED, keys};

pub(super) fn unknown(name: &str) -> ControlError {
    if name == "labs.settings_search" {
        return ControlError::new(
            "unknown-setting",
            "Settings search no longer needs a lab. Use Cmd+K (Ctrl+K off macOS) in the Hex window.",
        );
    }
    if name == "labs.transcript_edits" {
        return ControlError::new(
            "unknown-setting",
            "Select lines on finished meeting transcripts no longer needs a lab.",
        );
    }
    if name == "labs.meeting_import" {
        return ControlError::new(
            "unknown-setting",
            "Import audio… in Meetings on macOS no longer needs a lab.",
        );
    }
    if name == "labs.failure_notices" {
        return ControlError::new(
            "unknown-setting",
            "Failure notices are always on now: a failed dictation says why beside the HUD.",
        );
    }
    if name == "labs.confirm_long_cancels" {
        return ControlError::new(
            "unknown-setting",
            "Confirm long cancels is always on now: after 5 seconds, cancelling a dictation takes two presses.",
        );
    }
    if name == "labs.meeting_indicator_display" {
        return ControlError::new(
            "unknown-setting",
            "Indicator on any display no longer needs a lab: a meeting capsule can be thrown to any display on macOS and Windows.",
        );
    }
    if name == "labs.calendar_bulk_select" {
        return ControlError::new(
            "unknown-setting",
            "Select all no longer needs a lab: it is in the Calendars menu in Meetings settings on macOS.",
        );
    }
    if name == "labs.paste_last_picker" {
        return ControlError::new(
            "unknown-setting",
            "The Paste Last picker is always on now on macOS: tap Paste Last for the newest item, or hold it to pick another.",
        );
    }
    if let Some((_, replacement)) = RETIRED.iter().find(|(retired, _)| *retired == name) {
        return ControlError::new(
            "unknown-setting",
            format!("`{name}` was replaced: use `hex settings set {replacement}`"),
        );
    }
    let near = keys()
        .map(|key| key.key)
        .find(|key| {
            key.ends_with(name)
                || name.ends_with(key)
                || key.replace('_', "") == name.replace(['_', '-'], "")
        })
        .map(|key| format!(" Did you mean `{key}`?"))
        .unwrap_or_default();
    ControlError::new(
        "unknown-setting",
        format!("unknown setting `{name}`.{near} Run `hex settings list` for every key."),
    )
}
