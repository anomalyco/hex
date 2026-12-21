//! Labs › Pause meeting recordings: the switch that leaves both tracks out of
//! the recording under way until Resume (#4161).
//!
//! A paused recording keeps capturing, and every packet keeps its length, so
//! the two tracks keep the timeline they share and the meeting stays one
//! recording with one transcript; the packets carry exact zeros, which the
//! transcript never turns into lines. The controller owns the switch and
//! clears it when a recording starts or ends, or the lab goes off, so every
//! recording begins unpaused.

use std::sync::atomic::{AtomicBool, Ordering};

static PAUSED: AtomicBool = AtomicBool::new(false);

/// Whether the recording under way is paused now: the controller's switch,
/// and the lab still on. Read as each packet reaches its track, so turning
/// the lab off resumes without stopping.
pub fn recording_paused() -> bool {
    PAUSED.load(Ordering::Relaxed) && crate::labs::meeting_pause()
}

/// Sets the switch for the recording under way.
pub(crate) fn set_recording_paused(paused: bool) {
    PAUSED.store(paused, Ordering::Relaxed);
}

/// Applies a Pause or Resume from the recording capsule, and reports whether
/// it landed: only while a recording runs with the lab on, so an idle request
/// cannot pause the next recording.
pub(super) fn request_pause(recording: bool, lab: bool, paused: bool) -> bool {
    if !recording || !lab {
        return false;
    }
    set_recording_paused(paused);
    true
}

/// Keeps the switch in step with the lab, once per controller pass: while the
/// lab is off the switch clears, so turning it back on later in the same
/// recording cannot pause it again unasked.
pub(super) fn reconcile_lab(lab: bool) {
    if !lab {
        set_recording_paused(false);
    }
}

/// Whether a packet from `source` goes silent: every source while paused,
/// and the microphone alone while it is left out (muted by hand, or a
/// dictation under Labs › Leave dictation out of meetings).
pub(super) fn silences(
    source: super::MeetingSource,
    paused: bool,
    microphone_left_out: bool,
) -> bool {
    paused || (microphone_left_out && source == super::MeetingSource::Microphone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::MeetingSource;

    #[test]
    fn a_pause_silences_both_tracks_and_a_mute_only_the_microphone() {
        assert!(silences(MeetingSource::Microphone, true, false));
        assert!(silences(MeetingSource::System, true, false));
        assert!(silences(MeetingSource::Microphone, false, true));
        assert!(!silences(MeetingSource::System, false, true));
        assert!(!silences(MeetingSource::Microphone, false, false));
        assert!(!silences(MeetingSource::System, false, false));
    }

    #[test]
    fn a_pause_lands_only_on_a_recording_with_the_lab_on() {
        assert!(!request_pause(false, true, true));
        assert!(!request_pause(true, false, true));
        assert!(!PAUSED.load(Ordering::Relaxed));
        assert!(request_pause(true, true, true));
        assert!(PAUSED.load(Ordering::Relaxed));
        reconcile_lab(false);
        assert!(!PAUSED.load(Ordering::Relaxed));
    }
}
