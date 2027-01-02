//! Dutch (nl) interface strings; not yet reviewed by a native speaker.
//! Terms: dictation "dictatie", shortcut "sneltoets", Settings
//! "Instellingen", meetings "vergaderingen", vocabulary "woordenlijst", modes
//! "modi", and history "geschiedenis". Annotate, Labs, and model names stay
//! in English. Split into parts so each stays under the source cap.

use std::collections::HashMap;
use std::sync::OnceLock;

mod part1;
mod part2;
mod part3;
mod part4;

const PARTS: &[&[(&str, &str)]] = &[
    part1::TRANSLATIONS,
    part2::TRANSLATIONS,
    part3::TRANSLATIONS,
    part4::TRANSLATIONS,
    super::navigation::DUTCH,
    super::screenshot_arrows::DUTCH,
    super::screenshot_copy_closes::DUTCH,
    super::recording_shift_ink::DUTCH,
    super::remember_redaction::DUTCH,
    super::step_markers::DUTCH,
    super::copy_qr_codes::DUTCH,
    super::keep_long_dictations::DUTCH,
    super::speech_engine_device::DUTCH,
    super::remote_transcription::DUTCH,
    super::models_dev::DUTCH,
    super::capture_intro::DUTCH,
];

/// The Dutch strings by their English source.
pub(super) fn table() -> &'static HashMap<&'static str, &'static str> {
    static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| entries().collect())
}

/// Every `(english, translated)` entry across the parts, preserving
/// duplicates so tests can catch them.
pub(super) fn entries() -> impl Iterator<Item = (&'static str, &'static str)> {
    PARTS.iter().flat_map(|part| part.iter()).copied()
}
