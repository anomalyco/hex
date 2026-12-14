//! The recognition audio queue between the audio owner and the listener,
//! and the wake that ends the listener's wait for it early (#4021).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError, TrySendError};
use std::time::Duration;

use color_eyre::eyre::{Result, eyre};

use super::{DictationAudio, Owner};
use crate::dictation::listener_wake::ListenerWake;

pub(super) const RECOGNITION_QUEUE_CAPACITY: usize = 64;
const MAX_RECOGNITION_BACKLOG: Duration = Duration::from_millis(500);

pub struct RecognitionAudio {
    pub samples: Vec<f32>,
    generation: u64,
    outstanding_frames: Arc<AtomicU64>,
}

impl RecognitionAudio {
    pub fn is_current(&self, generation: u64) -> bool {
        self.generation == generation
    }
}

impl Drop for RecognitionAudio {
    fn drop(&mut self) {
        self.outstanding_frames
            .fetch_sub(self.samples.len() as u64, Ordering::AcqRel);
    }
}

/// Rings the listener's wake when dropped.
pub(super) struct RingOnDrop(pub(super) ListenerWake);

impl Drop for RingOnDrop {
    fn drop(&mut self) {
        self.0.ring();
    }
}

impl DictationAudio {
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<RecognitionAudio>> {
        match self.recognition.recv_timeout(timeout) {
            Ok(audio) => Ok(Some(audio)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(eyre!("dictation audio owner stopped")),
        }
    }

    /// Waits up to `timeout` for recognition audio, then takes every chunk
    /// already queued behind it (at most the queue's capacity), so a reader
    /// that polls once per pass keeps up with the microphone instead of
    /// letting the backlog overflow into stale chunks.
    ///
    /// The wait also ends early, with nothing, when the listener's wake
    /// rings for another queue (a shortcut press or a finished job), so the
    /// listener never sleeps on that work while the microphone is released
    /// and no audio comes (#4021).
    pub fn recv_ready(&self, timeout: Duration) -> Result<Vec<RecognitionAudio>> {
        let first = match self.recognition.try_recv() {
            Ok(first) => first,
            Err(TryRecvError::Disconnected) => return Err(eyre!("dictation audio owner stopped")),
            Err(TryRecvError::Empty) => {
                // A ring between the check above and this wait stays set,
                // so the wait returns at once instead of missing it.
                self.wake.wait(timeout);
                let Some(first) = self.recv_timeout(Duration::ZERO)? else {
                    return Ok(Vec::new());
                };
                first
            }
        };
        // Audio is being taken: drop its ring, so the wake stands only for
        // work queued from here on. Otherwise a chunk taken without waiting
        // leaves the next pass an empty, immediate return. A press that rang
        // just before still waits at most until the open microphone's next
        // chunk.
        self.wake.clear();
        let mut ready = vec![first];
        ready.extend(
            self.recognition
                .try_iter()
                .take(RECOGNITION_QUEUE_CAPACITY - 1),
        );
        Ok(ready)
    }
}

impl Owner {
    pub(super) fn forward_recognition(&mut self, samples: Vec<f32>) {
        let frames = samples.len() as u64;
        let max_frames =
            u64::from(self.sample_rate()) * MAX_RECOGNITION_BACKLOG.as_millis() as u64 / 1_000;
        let outstanding = self
            .state
            .outstanding_recognition_frames
            .load(Ordering::Acquire);
        if outstanding.saturating_add(frames) > max_frames {
            self.overflow_recognition();
            return;
        }
        let audio = RecognitionAudio {
            samples,
            generation: self.recognition_generation(),
            outstanding_frames: self.state.outstanding_recognition_frames.clone(),
        };
        self.state
            .outstanding_recognition_frames
            .fetch_add(frames, Ordering::AcqRel);
        match self.recognition.try_send(audio) {
            Ok(()) => {
                self.recognition_overflowed = false;
                self.recognition_wake.0.ring();
            }
            Err(TrySendError::Full(_)) => {
                self.overflow_recognition();
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    fn overflow_recognition(&mut self) {
        if self.recognition_overflowed {
            return;
        }
        self.next_recognition_generation();
        self.recognition_overflowed = true;
    }

    pub(super) fn recognition_generation(&self) -> u64 {
        self.state.recognition_generation.load(Ordering::Acquire)
    }

    /// Starts a new recognition generation. Any earlier overflow belonged to
    /// the old generation, so the next overflow reports a fresh discontinuity.
    pub(super) fn next_recognition_generation(&mut self) -> u64 {
        let generation = self.recognition_generation().wrapping_add(1);
        self.state
            .recognition_generation
            .store(generation, Ordering::Release);
        self.recognition_overflowed = false;
        generation
    }
}
