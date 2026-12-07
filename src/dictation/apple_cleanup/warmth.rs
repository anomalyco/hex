//! Keeps Apple's on-device model loaded while a macOS dictation records, so
//! Labs › Clean up with Apple Intelligence finds it ready when the words
//! arrive instead of paying for a load after the person stops speaking.
//!
//! The system unloads the model about six seconds after its last use, so one
//! prewarm at the start would miss every longer dictation: one thread
//! prewarms when a recording starts and every [`INTERVAL`] while any is
//! held. A recording holds a [`Warmth`] once it is intentional, so a tap or
//! chord that never passes the hold threshold loads nothing; taking one costs
//! an atomic and an unpark, so the capture path never waits on the bridge.
//!
//! Deliberately, the hold doesn't ask which pass will run: the mode (and
//! whether it rewrites with OpenCode, Neutral voice, or Rewrite as a prompt)
//! is only resolved when the words are processed, not when recording starts.
//! With the lab on, every intentional recording prewarms; the on-device
//! passes share the same model, so the load helps them too.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// How often a recording renews the prewarm, inside the model's ~6 s
/// unload clock.
pub(crate) const INTERVAL: Duration = Duration::from_secs(5);

/// Recordings holding a [`Warmth`] right now.
static HELD: AtomicUsize = AtomicUsize::new(0);

/// One recording's hold on the model's warmth; dropping it lets the
/// prewarms stop.
#[must_use]
pub(crate) struct Warmth {
    _private: (),
}

impl Warmth {
    /// A hold for a recording that just started, or `None` with the lab off
    /// (then nothing starts and no thread exists).
    pub(crate) fn begin() -> Option<Self> {
        if !crate::labs::clean_up() {
            return None;
        }
        HELD.fetch_add(1, Ordering::AcqRel);
        if let Some(warmer) = warmer() {
            warmer.unpark();
        }
        Some(Self { _private: () })
    }
}

impl Drop for Warmth {
    fn drop(&mut self) {
        HELD.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The prewarming thread, started by the first hold.
fn warmer() -> Option<&'static Thread> {
    static WARMER: OnceLock<Option<Thread>> = OnceLock::new();
    WARMER
        .get_or_init(|| {
            thread::Builder::new()
                .name("hex-apple-warmth".into())
                .spawn(run)
                .map(|handle| handle.thread().clone())
                .inspect_err(|error| {
                    tracing::warn!(%error, "could not start the Apple Intelligence prewarm");
                })
                .ok()
        })
        .as_ref()
}

fn run() {
    loop {
        while HELD.load(Ordering::Acquire) == 0 {
            thread::park();
        }
        // Read here, off the capture path: availability is a bridge call
        // behind a shared lock.
        if crate::labs::clean_up() && super::unavailable_reason().is_none() {
            crate::apple_intelligence::prewarm(super::INSTRUCTIONS);
        }
        // A recording that starts within the interval finds the model still
        // loaded from this prewarm, so early unparks only wait out the rest.
        let next = Instant::now() + INTERVAL;
        loop {
            let left = next.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            thread::park_timeout(left);
        }
    }
}
