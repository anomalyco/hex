//! How a finish ends its capture: at its boundary alone, or after waiting
//! a bounded time for the release tail.

use std::time::{Duration, Instant};

use super::Owner;
use crate::audio::{CaptureInstant, RecoveringAudioInputEvent};
use crate::dictation::{MAX_PADDED_GAP, POST_RELEASE_TAIL, ReleaseTail, TAIL_DELIVERY_GRACE};

/// How much audio past its boundary a finish keeps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FinishTail {
    /// Up to this much, waiting a bounded time for it (longer while speech
    /// carries on). A nonzero tail announces the stop itself; zero keeps
    /// nothing past the boundary and leaves the stop cue to the caller.
    After(Duration),
    /// Labs › Stop immediately in Toggle mode: the audio through the
    /// boundary, still waiting for a late buffer that holds it, and nothing
    /// after it. The audio owner announces the stop as a tail would.
    Immediate,
}

impl Owner {
    /// Waits a bounded time for the release tail
    /// ([`crate::dictation::DictationCapture::release_tail`]): the base tail plus
    /// [`TAIL_DELIVERY_GRACE`], or the longest tail plus the grace once
    /// speech grows it. Returns the tail to keep. A stream failure or
    /// discontinuity inside the tail must not discard the finishing capture,
    /// so the first such event is returned for handling afterwards.
    pub(super) fn drain_tail(
        &mut self,
        ended_at: CaptureInstant,
        tone: Duration,
    ) -> (Duration, Option<RecoveringAudioInputEvent>) {
        let started = Instant::now();
        loop {
            let state = self.capture.release_tail(ended_at, tone);
            if let ReleaseTail::Through(tail) = state {
                if tail > POST_RELEASE_TAIL {
                    tracing::debug!(
                        tail_ms = tail.as_millis() as u64,
                        "speech carried past the release; kept a longer tail"
                    );
                }
                return (tail, None);
            }
            let deadline = started + state.bound() + TAIL_DELIVERY_GRACE;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() || !self.input.is_open() {
                tracing::debug!("finished before the post-release tail arrived");
                return (state.bound(), None);
            }
            let capture_idle = self.input_idle();
            let event = self
                .input
                .recv_timeout(remaining.min(Duration::from_millis(10)), capture_idle);
            let continuous = match &event {
                RecoveringAudioInputEvent::Chunk {
                    samples,
                    captured_through,
                } => self
                    .chunk_gap(samples.len(), *captured_through)
                    .is_none_or(|gap| gap <= MAX_PADDED_GAP),
                RecoveringAudioInputEvent::Timeout => true,
                _ => false,
            };
            if !continuous {
                tracing::warn!(
                    "microphone stream changed during the post-release tail; finishing with the audio already captured"
                );
                return (state.bound(), Some(event));
            }
            self.handle_input(event);
        }
    }
}
