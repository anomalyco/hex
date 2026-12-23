//! Live partial text shared between the stream worker and its owner.

use std::sync::{Arc, Mutex};

/// A live stream's text so far, as the model reports it after each feed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Partial {
    /// The prefix the model has committed; it only grows within one stream.
    pub stable: String,
    /// The model's volatile hypothesis after `stable`.
    pub tentative: String,
}

/// One stream's latest partial text, shared between the worker that
/// publishes it and the stream's owner. Each stream has its own, so a new
/// capture never reads an older one's text.
#[derive(Clone, Default)]
pub(crate) struct Partials(Arc<Mutex<Published>>);

#[derive(Default)]
struct Published {
    /// Bumped by each change, so an owner can tell what it has not seen.
    seq: u64,
    partial: Option<Partial>,
}

impl Partials {
    /// Publishes `partial`; returns whether it changed the text.
    pub(crate) fn publish(&self, partial: Partial) -> bool {
        let mut published = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if published.partial.as_ref() == Some(&partial) {
            return false;
        }
        published.seq += 1;
        published.partial = Some(partial);
        true
    }

    pub(super) fn latest(&self) -> Option<Partial> {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .partial
            .clone()
    }

    /// The latest partial when it is newer than `seen`, which it advances.
    pub(super) fn newer_than(&self, seen: &mut u64) -> Option<Partial> {
        let published = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if published.seq <= *seen {
            return None;
        }
        *seen = published.seq;
        published.partial.clone()
    }
}
