//! When dictation holds or awaits the engine's model, and how a capture's
//! words wait for it. A capture that only records (a programmatic dictation
//! opens no live stream) does not count, so Annotate never stalls behind an
//! idle recording.

use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use super::TranscriptionEngine;

/// Whether dictation holds or awaits the engine's model: its live stream is
/// open, or its clip is being transcribed. Unlike [`super::dictation_busy`],
/// a capture that only records (a programmatic dictation opens no live
/// stream) does not count, so a capture's words need not wait it out while
/// the engine is idle.
pub(crate) fn dictation_transcribing() -> bool {
    TranscriptionEngine::shared().is_some_and(|engine| engine.dictating.load(Ordering::Acquire))
}

/// Waits, up to `budget`, while dictation transcribes on the engine, so a
/// capture's words queue behind only the dictation already sent. `false` when
/// Hex is quitting. A capture that only records returns at once.
pub(crate) fn wait_for_dictation_transcription(budget: Duration) -> bool {
    let started = Instant::now();
    while dictation_transcribing()
        && !crate::desktop::process_exit::quitting()
        && started.elapsed() < budget
    {
        thread::sleep(Duration::from_millis(50));
    }
    !crate::desktop::process_exit::quitting()
}
