//! The paste settle window shared by macOS and Linux.
//!
//! Nothing acknowledges that the target app read a paste, so the clipboard
//! stays put for [`PASTE_SETTLE`] after the paste key goes: apps that read
//! the clipboard asynchronously (Electron, browsers, X11 clients requesting
//! the selection) would otherwise read the next write instead. The gate
//! remembers when the last paste key went and makes only the next clipboard
//! write or shortcut wait out what is left of the window, so a lone paste
//! returns as soon as its key is posted.

use std::time::{Duration, Instant};

/// How long a paste keeps the clipboard to itself after its key is posted.
/// This is a bounded settling policy, not an acknowledgment: a longer OS or
/// application stall can still lose a paste.
pub(crate) const PASTE_SETTLE: Duration = Duration::from_millis(100);

/// When the last paste key went, so the next clipboard change can wait out
/// the rest of [`PASTE_SETTLE`].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PasteSettleGate {
    posted_at: Option<Instant>,
}

impl PasteSettleGate {
    /// Marks a paste key posted at `at`.
    pub(crate) fn posted(&mut self, at: Instant) {
        self.posted_at = Some(at);
    }

    /// What is left of the last paste's window at `now`.
    pub(crate) fn remaining(&self, now: Instant) -> Duration {
        self.posted_at.map_or(Duration::ZERO, |at| {
            (at + PASTE_SETTLE).saturating_duration_since(now)
        })
    }

    /// Waits out the rest of the last paste's window, before anything may
    /// replace what it put on the clipboard. Returns how long it waited.
    pub(crate) fn wait(&self) -> Duration {
        self.wait_with(Instant::now(), std::thread::sleep)
    }

    pub(crate) fn wait_with(&self, now: Instant, sleep: impl FnOnce(Duration)) -> Duration {
        let remaining = self.remaining(now);
        if !remaining.is_zero() {
            tracing::debug!(
                settle_wait_ms = remaining.as_millis(),
                "waited for the previous paste to settle"
            );
            sleep(remaining);
        }
        remaining
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_paste_never_waits() {
        let gate = PasteSettleGate::default();
        assert_eq!(
            gate.wait_with(Instant::now(), |_| panic!("no wait")),
            Duration::ZERO
        );
    }

    #[test]
    fn a_back_to_back_paste_waits_only_for_what_is_left() {
        let mut gate = PasteSettleGate::default();
        let posted = Instant::now();
        gate.posted(posted);
        let mut slept = None;
        let waited = gate.wait_with(posted + Duration::from_millis(30), |delay| {
            slept = Some(delay)
        });
        assert_eq!(waited, Duration::from_millis(70));
        assert_eq!(slept, Some(Duration::from_millis(70)));
    }

    #[test]
    fn a_settled_paste_lets_the_next_one_go_at_once() {
        let mut gate = PasteSettleGate::default();
        let posted = Instant::now();
        gate.posted(posted);
        assert_eq!(
            gate.wait_with(posted + PASTE_SETTLE, |_| panic!("already settled")),
            Duration::ZERO
        );
        assert_eq!(
            gate.remaining(posted + Duration::from_secs(5)),
            Duration::ZERO
        );
    }

    #[test]
    fn the_newest_paste_sets_the_window() {
        let mut gate = PasteSettleGate::default();
        let first = Instant::now();
        gate.posted(first);
        gate.posted(first + Duration::from_millis(90));
        assert_eq!(
            gate.remaining(first + Duration::from_millis(100)),
            Duration::from_millis(90)
        );
    }
}
