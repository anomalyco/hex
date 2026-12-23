//! Planned outputs and independent actions after a capture.
//!
//! One request is planned once from the media-specific settings, encoded or
//! muxed once, given a private temporary backing only when no user export
//! exists, then each requested action is attempted independently. A failure
//! to save never prevents copy, history, quick access or the chosen
//! destination; a failure to copy never prevents a card. The runner returns
//! a report so callers can tell a partial success from a total failure.
//!
//! Quick-access cards and editors hold a `FileLease` on temporary files.
//! `thumbnail.show_leased` and `editor::open_recording_leased` take the
//! erased guard; automatic still markup receives the finalized bytes through
//! `editor::open_markup` on a worker; Pin opens the file descriptor
//! synchronously. Manual card/editor copies re-acquire the clipboard hold
//! through `save::copy_saved`.

mod adapters;
mod runner;
#[cfg(test)]
mod tests;
mod types;

pub(crate) use adapters::{deliver_still_to_board, system_runtime};
pub(crate) use runner::deliver_movie_presenting;
pub(crate) use types::{DeliveryAction, MoviePlan, MoviePoster, MovieWrite, StillPlacement};
#[cfg(test)]
pub(crate) use types::{DestinationChoice, StillPlan};
