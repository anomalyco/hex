//! Italian (it) interface strings; not yet reviewed by a native speaker.
//! Terms: dictation "dettatura", shortcut "scorciatoia", Settings
//! "Impostazioni", meetings "riunioni", vocabulary "vocabolario", modes
//! "modalità", and history "cronologia". Annotate, Labs, and model names stay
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
    super::navigation::ITALIAN,
    super::screenshot_arrows::ITALIAN,
    super::screenshot_copy_closes::ITALIAN,
    super::recording_shift_ink::ITALIAN,
    super::remember_redaction::ITALIAN,
    super::step_markers::ITALIAN,
    super::copy_qr_codes::ITALIAN,
    super::keep_long_dictations::ITALIAN,
    super::speech_engine_device::ITALIAN,
    super::remote_transcription::ITALIAN,
    super::models_dev::ITALIAN,
    super::capture_intro::ITALIAN,
];

/// The Italian strings by their English source.
pub(super) fn table() -> &'static HashMap<&'static str, &'static str> {
    static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| entries().collect())
}

/// Every `(english, translated)` entry across the parts, preserving
/// duplicates so tests can catch them.
pub(super) fn entries() -> impl Iterator<Item = (&'static str, &'static str)> {
    PARTS.iter().flat_map(|part| part.iter()).copied()
}
