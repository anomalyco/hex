//! What the audio owner tells its listener about the microphone: openings,
//! losses that keep a clip, and the finishes a lab or the recording cap asks
//! for.

use crate::dictation::DictationClip;

pub enum DictationAudioEvent {
    OpenFailed {
        capture_generation: u64,
        error: String,
    },
    ReadyIntentional {
        capture_generation: u64,
    },
    Interrupted {
        was_recording: bool,
        capture_generation: u64,
        /// A capture's audio delivered before the loss.
        kept: Option<DictationClip>,
        /// The kept clip is a recording shortcut's: transcribe and copy it
        /// instead of dropping it. A programmatic clip belongs to its owner's
        /// `/finish`. Still true with `kept` empty once the shortcut's finish
        /// took the clip ([`DictationAudio::take_kept_hotkey`]).
        keep_hotkey: bool,
    },
    Reopened,
    CaptureDiscontinuity {
        was_recording: bool,
        capture_generation: u64,
        gap_ms: u64,
        /// A programmatic capture's audio delivered before the gap.
        kept: Option<DictationClip>,
    },
    /// Labs › Stop phrase: the capture's live text ended with the phrase
    /// (committed, or read twice in a row), so its listener finishes it as the
    /// shortcut's press would. The words are the ones that matched, and the
    /// generation keeps a request from outliving its capture.
    StopPhrase {
        capture_generation: u64,
        phrase: String,
    },
    MaxDuration {
        capture_generation: u64,
    },
}

/// A capture the microphone ended before its finish reached the owner.
pub enum LostCapture {
    /// The audio delivered before the loss.
    Kept(DictationClip),
    /// No usable audio.
    Empty,
}
