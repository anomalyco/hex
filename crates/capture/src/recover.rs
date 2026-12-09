//! Marker name for streaming audio before a capture bundle finishes writing.

/// Where a capture streams its audio while it records. `audio.wav` appears (by rename) only once
/// its build settles the audio, so a capture still recording or waiting to be written never
/// publishes a half-written `audio.wav`.
pub const PARTIAL_AUDIO: &str = "audio.wav.partial";
