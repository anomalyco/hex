//! A stream's admission to the single profile owner. The worker grants this
//! before replying to an opener; it stays alive until after the stream closes.
//! Thus neither cancellation nor the gap between preparation and opening can
//! race a profile change. The worker also owns background warm transport.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct Admissions(Arc<AtomicUsize>);

impl Admissions {
    pub fn active(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    pub fn grant(&self) -> InputLease {
        self.0.fetch_add(1, Ordering::AcqRel);
        InputLease {
            count: self.0.clone(),
            opened: false,
        }
    }
}

pub(crate) struct InputLease {
    count: Arc<AtomicUsize>,
    opened: bool,
}

impl InputLease {
    pub fn opened(&mut self) {
        self.opened = true;
    }
}

impl Drop for InputLease {
    fn drop(&mut self) {
        self.count.fetch_sub(1, Ordering::AcqRel);
        #[cfg(target_os = "macos")]
        if !self.opened {
            super::worker::cancel_open();
        }
        super::poke();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_open_and_overlapping_replacement_release_their_admissions() {
        let admissions = Admissions::default();
        let first = admissions.grant();
        let replacement = admissions.grant();
        drop(first);
        assert!(admissions.active());
        drop(replacement);
        assert!(!admissions.active());
    }

    #[test]
    fn a_late_reply_to_a_cancelled_opener_drops_the_lease() {
        let admissions = Admissions::default();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        drop(rx);
        drop(tx.send(admissions.grant()));
        assert!(!admissions.active());
    }
}
