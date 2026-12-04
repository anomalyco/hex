//! Every sound set's bundled WAVs and their decoded forms.

use rodio::buffer::SamplesBuffer;

use super::decode_wav;
use crate::feedback::Result;

/// One set's bundled files, in `resources/audio/sounds/<set>/`. A missing
/// done tone stays silent, a missing error (macOS only) plays Basso, and a missing
/// success plays the set's own stop sound.
pub(super) struct BundledSet {
    pub(super) start: &'static [u8],
    pub(super) stop: &'static [u8],
    pub(super) cancel: &'static [u8],
    pub(super) done: Option<&'static [u8]>,
    pub(super) error: Option<&'static [u8]>,
    pub(super) success: Option<&'static [u8]>,
}

/// Classic's error: macOS plays Basso; elsewhere it borrows Signature's.
const CLASSIC_ERROR: Option<&[u8]> = if cfg!(target_os = "macos") {
    None
} else {
    Some(bundled_sound!("signature", "error"))
};

/// Indexed by the stable `SoundSet` discriminant, not its picker position.
pub(super) const BUNDLED_SETS: [BundledSet; 8] = [
    synthesized_set!("signature"),
    BundledSet {
        start: bundled_sound!("classic", "start"),
        stop: bundled_sound!("classic", "stop"),
        cancel: bundled_sound!("classic", "cancel"),
        done: None,
        error: CLASSIC_ERROR,
        success: None,
    },
    synthesized_set!("click"),
    synthesized_set!("soft"),
    synthesized_set!("wood"),
    synthesized_set!("analog"),
    // No done sound: the stop already says it (Kit, 2026-10-30).
    BundledSet {
        start: bundled_sound!("thock", "start"),
        stop: bundled_sound!("thock", "stop"),
        cancel: bundled_sound!("thock", "cancel"),
        done: None,
        error: Some(bundled_sound!("thock", "error")),
        success: Some(bundled_sound!("thock", "success")),
    },
    // Soft's start, its own lower stop, and Classic's cancel and error.
    BundledSet {
        start: bundled_sound!("soft", "start"),
        stop: bundled_sound!("rise_and_fall", "stop"),
        cancel: bundled_sound!("classic", "cancel"),
        done: None,
        error: CLASSIC_ERROR,
        success: None,
    },
];

/// One set, decoded.
pub(super) struct SetSounds {
    pub(super) start: SamplesBuffer,
    pub(super) stop: SamplesBuffer,
    pub(super) cancel: SamplesBuffer,
    pub(super) done: Option<SamplesBuffer>,
    /// Played for failures; `None` plays macOS Basso.
    pub(super) error: Option<SamplesBuffer>,
    pub(super) success: Option<SamplesBuffer>,
}

impl SetSounds {
    pub(super) fn load(bundled: &BundledSet) -> Result<Self> {
        let optional = |bytes: Option<&'static [u8]>| bytes.map(decode_wav).transpose();
        Ok(Self {
            start: decode_wav(bundled.start)?,
            stop: decode_wav(bundled.stop)?,
            cancel: decode_wav(bundled.cancel)?,
            done: optional(bundled.done)?,
            error: optional(bundled.error)?,
            success: optional(bundled.success)?,
        })
    }
}
