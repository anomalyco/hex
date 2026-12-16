//! Whether a dictation capture is under way, on every OS. Background work
//! such as meeting transcription defers to it, and Labs › Leave dictation out
//! of meetings silences the meeting's microphone while it holds.

use std::sync::atomic::{AtomicUsize, Ordering};

static CAPTURES: AtomicUsize = AtomicUsize::new(0);

/// Marks a dictation capture from when it starts recording until its clip
/// is submitted or cancelled.
pub struct CaptureMarker(());

// Linux dictation sets no marker yet.
#[cfg_attr(target_os = "linux", allow(dead_code))]
impl CaptureMarker {
    pub fn new() -> Self {
        CAPTURES.fetch_add(1, Ordering::AcqRel);
        Self(())
    }
}

impl Drop for CaptureMarker {
    fn drop(&mut self) {
        CAPTURES.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Whether a dictation capture has started, intentional or not, and its clip
/// is not yet submitted.
pub fn capture_active() -> bool {
    CAPTURES.load(Ordering::Acquire) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_counts_until_dropped() {
        // Relative to the starting count: other tests in the same process
        // may hold markers of their own.
        let count = || CAPTURES.load(Ordering::Acquire);
        let before = count();
        let first = CaptureMarker::new();
        let second = CaptureMarker::new();
        assert!(capture_active());
        assert_eq!(count(), before + 2);
        drop(first);
        assert_eq!(count(), before + 1, "another capture still runs");
        drop(second);
        assert_eq!(count(), before);
    }
}
