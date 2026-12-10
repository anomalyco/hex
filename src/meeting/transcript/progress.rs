//! How far a meeting's final transcript has got, for `/control` status while
//! the recorder says `transcribing` (Labs › Meeting status in the API).
//!
//! The chunker cuts each track as it reads it, so the chunk count is only
//! known at the end; the progress is audio time instead: the recording the
//! finished chunks cover, out of every track this transcript reads again.
//! Tracks the live transcript already covered count for nothing.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use hound::WavReader;

use super::{Chunk, MeetingManifest, MeetingSource, TrackTranscript, source_index};

/// Milliseconds of audio this run transcribes, and has transcribed; 0 total
/// while none runs.
static TOTAL_MS: AtomicU64 = AtomicU64::new(0);
static DONE_MS: AtomicU64 = AtomicU64::new(0);
/// Which run owns the counters, so an earlier one ending can't clear a
/// later one's.
static RUN: AtomicU64 = AtomicU64::new(0);

/// The 16 kHz rate chunk positions count in.
const CHUNK_RATE: u64 = super::RATE as u64;

/// One final transcript's progress, cleared when it is dropped.
pub(super) struct Run {
    id: u64,
    /// Audio the tracks finished before the current one cover.
    base_ms: u64,
    /// A run of its own (Transcribe meetings again) counts here instead of
    /// in the recorder's `/control` progress.
    sink: Option<Arc<Counters>>,
}

/// Transcribed and total milliseconds of one run that reports on its own.
#[derive(Debug, Default)]
pub(in crate::meeting) struct Counters {
    done_ms: AtomicU64,
    total_ms: AtomicU64,
}

impl Counters {
    /// Transcribed and total milliseconds, once the total is known.
    pub(in crate::meeting) fn snapshot(&self) -> Option<(u64, u64)> {
        let total = self.total_ms.load(Ordering::Acquire);
        (total > 0).then(|| (self.done_ms.load(Ordering::Relaxed).min(total), total))
    }
}

impl Run {
    /// Publishes the length of the tracks the live transcript left to do,
    /// while the lab is on; off, nothing is published.
    pub(super) fn begin(
        directory: &Path,
        manifest: &MeetingManifest,
        rolled: &[Option<TrackTranscript>; 2],
    ) -> Self {
        let id = RUN.fetch_add(1, Ordering::AcqRel) + 1;
        // This run owns the counters from here, so it clears what an earlier
        // run left even while the lab is off.
        DONE_MS.store(0, Ordering::Relaxed);
        TOTAL_MS.store(0, Ordering::Release);
        if crate::labs::meeting_api_status() {
            let total = [
                (MeetingSource::System, &manifest.system.file),
                (MeetingSource::Microphone, &manifest.microphone.file),
            ]
            .into_iter()
            .filter(|(source, _)| rolled[source_index(*source)].is_none())
            .map(|(_, file)| duration_ms(&directory.join(file)))
            .sum();
            TOTAL_MS.store(total, Ordering::Release);
        }
        Self {
            id,
            base_ms: 0,
            sink: None,
        }
    }

    /// Counts a run that reads both tracks again into `sink`, leaving the
    /// recorder's progress alone.
    pub(super) fn into_sink(
        directory: &Path,
        manifest: &MeetingManifest,
        sink: Arc<Counters>,
    ) -> Self {
        let total = [&manifest.system.file, &manifest.microphone.file]
            .into_iter()
            .map(|file| duration_ms(&directory.join(file)))
            .sum();
        sink.done_ms.store(0, Ordering::Relaxed);
        sink.total_ms.store(total, Ordering::Release);
        Self {
            id: 0,
            base_ms: 0,
            sink: Some(sink),
        }
    }

    /// Passes a chunk's transcription through, counting the chunk done.
    pub(super) fn after<T>(&self, chunk: &Chunk, result: T) -> T {
        self.chunk_done(chunk.start + chunk.samples.len());
        result
    }

    /// A chunk of the current track that ends `end` 16 kHz samples in is
    /// transcribed.
    fn chunk_done(&self, end: usize) {
        let done = self.base_ms + end as u64 * 1_000 / CHUNK_RATE;
        if let Some(sink) = &self.sink {
            sink.done_ms.fetch_max(done, Ordering::Relaxed);
        } else if self.owns() {
            DONE_MS.fetch_max(done, Ordering::Relaxed);
        }
    }

    /// The current track is finished; the next counts from where it ended.
    pub(super) fn track_done(&mut self, file: &Path) {
        self.base_ms += duration_ms(file);
        if let Some(sink) = &self.sink {
            sink.done_ms.fetch_max(self.base_ms, Ordering::Relaxed);
        } else if self.owns() {
            DONE_MS.fetch_max(self.base_ms, Ordering::Relaxed);
        }
    }

    fn owns(&self) -> bool {
        self.sink.is_none() && RUN.load(Ordering::Acquire) == self.id
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if self.owns() {
            TOTAL_MS.store(0, Ordering::Release);
            DONE_MS.store(0, Ordering::Relaxed);
        }
    }
}

/// Transcribed and total milliseconds, while a final transcript with audio
/// left to read runs.
pub fn snapshot() -> Option<(u64, u64)> {
    let total = TOTAL_MS.load(Ordering::Acquire);
    (total > 0).then(|| (DONE_MS.load(Ordering::Relaxed).min(total), total))
}

fn duration_ms(file: &Path) -> u64 {
    WavReader::open(file).map_or(0, |reader| {
        let rate = u64::from(reader.spec().sample_rate.max(1));
        u64::from(reader.duration()) * 1_000 / rate
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_reports_covered_audio_and_clears_when_it_ends() {
        // No lab in tests: publish by hand, as `begin` does with it on.
        let mut run = Run {
            id: RUN.fetch_add(1, Ordering::AcqRel) + 1,
            base_ms: 0,
            sink: None,
        };
        TOTAL_MS.store(4_000, Ordering::Release);
        run.chunk_done(16_000);
        assert_eq!(snapshot(), Some((1_000, 4_000)));
        // An earlier position never moves it back.
        run.chunk_done(8_000);
        assert_eq!(snapshot(), Some((1_000, 4_000)));
        run.base_ms = 2_000;
        run.chunk_done(16_000);
        assert_eq!(snapshot(), Some((3_000, 4_000)));
        drop(run);
        assert_eq!(snapshot(), None);
    }
}
