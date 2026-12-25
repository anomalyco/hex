//! On-device schema-3 cleanup, with schema-2 retained for explicit evaluation.
mod archive;
mod guard;
mod model;
mod stage;
mod tagger;
mod v2;
pub(crate) use v2::eval as cleanup_eval;

#[cfg(test)]
pub(crate) use stage::Skip;
#[cfg(any(target_os = "macos", test))]
pub(crate) use stage::skipped_on_detect_language;
pub(crate) use stage::{
    Dictation, applies_to, for_capture, prepare, reconcile, stage, will_punctuate,
};
#[cfg(test)]
pub(crate) use v2::stand_in as stand_in_v2;
