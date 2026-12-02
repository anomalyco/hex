//! Rolling in-call chunk worker and coalesced `transcript.rolling.ndjson`
//! snapshot writer.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use color_eyre::eyre::Result;

use crate::dictation::StreamingResampler;
use crate::transcription::models::TranscriptionSelection;
use crate::transcription::transcript::Transcript;

use super::super::echo::EchoEnvelope;
use super::super::entry::WordTiming;
use super::super::speakers::LiveNames;
use super::{
    AudioPacket, Chunk, ChunkModel, ChunkTranscriber, Chunked, Chunker, ERROR_FILE,
    MAX_PENDING_AUDIO, PREEMPTED_RETRY, RATE, ROLLING_FILE, RollingCoverage, RollingLine,
    RollingOutcome, RollingTrack, RollingView, SLOW_CHUNK, SYSTEM_STALL_MS, TrackTranscript,
    TranscriptEntry, join_timed_entries, samples_ms, set_owner_only, source_index,
    wait_for_dictation,
};

/// Minimum interval between intermediate rolling snapshot writes while the
/// chunk queue is non-empty and catching up. Once `pending` drains, any dirty
/// snapshot flushes immediately without waiting for this interval.
pub(super) const SNAPSHOT_BACKLOG_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PendingStep {
    Idle,
    Preempted,
    Silent,
    Transcribed,
}

/// The rolling worker's state between inputs.
pub(super) struct RollingWorker<'a, M> {
    directory: &'a Path,
    pub(super) tracks: [Option<RollingTrack>; 2],
    pub(super) pending: VecDeque<(usize, Chunk)>,
    pub(super) envelope: EchoEnvelope,
    pub(super) model: M,
    pub(super) model_failed: bool,
    microphone_shown_ms: u64,
    names: LiveNames,
    snapshot_dirty: bool,
    last_snapshot_at: Option<Instant>,
    last_raw_entries: Option<Vec<TranscriptEntry>>,
    last_named_entries: Vec<TranscriptEntry>,
    last_covered_ms: Option<RollingCoverage>,
    #[cfg(test)]
    pub(super) snapshots_written: usize,
    #[cfg(test)]
    pub(super) naming_passes: usize,
}

impl<'a, M: ChunkTranscriber> RollingWorker<'a, M> {
    pub(super) fn new(directory: &'a Path, model: M, names: LiveNames) -> Self {
        Self {
            directory,
            tracks: [None, None],
            pending: VecDeque::new(),
            envelope: EchoEnvelope::default(),
            model,
            model_failed: false,
            microphone_shown_ms: 0,
            names,
            snapshot_dirty: false,
            last_snapshot_at: None,
            last_raw_entries: None,
            last_named_entries: Vec::new(),
            last_covered_ms: None,
            #[cfg(test)]
            snapshots_written: 0,
            #[cfg(test)]
            naming_passes: 0,
        }
    }

    pub(super) fn ingest(&mut self, incomplete: &[AtomicBool; 2], packet: AudioPacket) {
        ingest(
            &mut self.tracks,
            &mut self.pending,
            &mut self.envelope,
            incomplete,
            packet,
        );
    }

    fn backlog_snapshot_due(&self, now: Instant) -> bool {
        self.last_snapshot_at
            .is_none_or(|last| now.saturating_duration_since(last) >= SNAPSHOT_BACKLOG_INTERVAL)
    }

    /// Transcribes the oldest pending chunk and coalesces intermediate
    /// snapshots while a backlog remains; `false` when dictation preempted it.
    pub(super) fn step_next(&mut self, now: Instant) -> bool {
        match transcribe_pending_step(
            self.directory,
            &mut self.tracks,
            &mut self.pending,
            &mut self.model,
            &mut self.model_failed,
        ) {
            PendingStep::Preempted => {
                self.flush_if_dirty(now);
                false
            }
            PendingStep::Idle => {
                self.flush_if_dirty(now);
                true
            }
            PendingStep::Silent => {
                self.snapshot_dirty = true;
                if self.pending.is_empty() {
                    self.write_snapshot_at(now);
                }
                true
            }
            PendingStep::Transcribed => {
                self.snapshot_dirty = true;
                if self.pending.is_empty() || self.backlog_snapshot_due(now) {
                    self.write_snapshot_at(now);
                }
                true
            }
        }
    }

    pub(super) fn flush_if_dirty(&mut self, now: Instant) {
        if self.snapshot_dirty {
            self.write_snapshot_at(now);
        }
    }

    pub(super) fn write_snapshot_at(&mut self, now: Instant) {
        self.snapshot_dirty = false;
        self.last_snapshot_at = Some(now);
        let result = (|| -> Result<()> {
            let [system, microphone] = &self.tracks;
            let (view, entry_words) = rolling_view_timed(
                [system, microphone].map(|track| track.as_ref().map(|track| &track.transcript)),
                system_advancing(&self.tracks),
                self.microphone_shown_ms,
                &self.envelope,
            );
            if let (Some(covered), Some(microphone)) = (view.covered_ms.microphone, microphone) {
                let origin_ms = self
                    .tracks
                    .iter()
                    .flatten()
                    .map(|track| track.transcript.origin_ms)
                    .min()
                    .unwrap_or(microphone.transcript.origin_ms);
                self.microphone_shown_ms = self.microphone_shown_ms.max(origin_ms + covered);
            }

            let same_entries = self.last_raw_entries.as_ref() == Some(&view.entries);
            let same_evidence = !self.names.has_pending_changes(self.directory);
            if same_entries && same_evidence && self.last_covered_ms == Some(view.covered_ms) {
                return Ok(());
            }

            if !same_entries || !same_evidence {
                #[cfg(test)]
                {
                    self.naming_passes += 1;
                }
                let named =
                    self.names
                        .name_timed(self.directory, view.entries.clone(), &entry_words);
                self.last_raw_entries = Some(view.entries);
                self.last_named_entries = named;
            }
            self.last_covered_ms = Some(view.covered_ms);

            let temporary = self.directory.join(format!("{ROLLING_FILE}.tmp"));
            let mut file = BufWriter::new(File::create(&temporary)?);
            set_owner_only(&temporary, false)?;
            serde_json::to_writer(
                &mut file,
                &RollingLine::Coverage {
                    covered_ms: view.covered_ms,
                },
            )?;
            file.write_all(b"\n")?;
            for entry in &self.last_named_entries {
                serde_json::to_writer(&mut file, entry)?;
                file.write_all(b"\n")?;
            }
            file.flush()?;
            fs::rename(&temporary, self.directory.join(ROLLING_FILE))?;
            #[cfg(test)]
            {
                self.snapshots_written += 1;
            }
            Ok(())
        })();
        if let Err(error) = result {
            tracing::warn!(%error, "could not write rolling meeting transcript");
        }
    }
}

pub(super) fn run_rolling(
    directory: &Path,
    selection: &TranscriptionSelection,
    receiver: Receiver<AudioPacket>,
    incomplete: &[AtomicBool; 2],
    names: LiveNames,
) -> RollingOutcome {
    crate::transcription::background_priority::deprioritize_background_thread();
    let mut worker = RollingWorker::new(directory, ChunkModel::new(selection.clone()), names);
    loop {
        let mut disconnected = false;
        loop {
            match receiver.try_recv() {
                Ok(packet) => worker.ingest(incomplete, packet),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if disconnected {
            break;
        }
        // A preempted chunk falls through to the wait below before retrying.
        if !worker.pending.is_empty()
            && !worker.model_failed
            && !crate::desktop::process_exit::quitting()
            && !crate::transcription::engine::dictation_busy()
            && worker.step_next(Instant::now())
        {
            continue;
        }
        worker.flush_if_dirty(Instant::now());
        match receiver.recv_timeout(Duration::from_millis(200)) {
            Ok(packet) => worker.ingest(incomplete, packet),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let RollingWorker {
        mut tracks,
        mut pending,
        mut envelope,
        mut model,
        mut model_failed,
        ..
    } = worker;
    for (index, track) in tracks.iter_mut().enumerate() {
        if let Some(track) = track
            && !track.failed
        {
            track.end(index, &mut envelope, &mut pending);
        }
    }
    while !pending.is_empty() && !model_failed && !crate::desktop::process_exit::quitting() {
        wait_for_dictation();
        if !transcribe_pending(
            directory,
            &mut tracks,
            &mut pending,
            &mut model,
            &mut model_failed,
        ) {
            thread::sleep(PREEMPTED_RETRY);
        }
    }
    for track in tracks.iter_mut().flatten() {
        track.transcript.finish();
    }
    let [system, microphone] = tracks;
    let complete = |track: Option<RollingTrack>, index: usize| {
        track
            .filter(|track| {
                !track.failed && !model_failed && !incomplete[index].load(Ordering::Relaxed)
            })
            .map(|track| track.transcript)
    };
    RollingOutcome {
        tracks: [complete(system, 0), complete(microphone, 1)],
        envelope,
        model,
    }
}

pub(super) fn ingest(
    tracks: &mut [Option<RollingTrack>; 2],
    pending: &mut VecDeque<(usize, Chunk)>,
    envelope: &mut EchoEnvelope,
    incomplete: &[AtomicBool; 2],
    packet: AudioPacket,
) {
    let index = source_index(packet.source);
    let track = tracks[index].get_or_insert_with(|| {
        let resampler = StreamingResampler::new(packet.sample_rate)
            .map_err(|error| tracing::warn!(%error, "meeting audio cannot be resampled"))
            .ok();
        RollingTrack {
            failed: resampler.is_none(),
            resampler,
            sample_rate: packet.sample_rate,
            chunker: Chunker::new(packet.source),
            base: 0,
            transcript: TrackTranscript::new(packet.source, packet.arrival_us / 1_000),
            fed: 0,
            next_position: packet.position,
            pending: 0,
        }
    });
    if track.failed {
        return;
    }
    if track.sample_rate != packet.sample_rate || packet.position < track.next_position {
        tracing::warn!(source = ?packet.source, "rolling meeting transcription lost its timeline");
        track.failed = true;
        pending.retain(|(source, _)| *source != index);
        return;
    }
    if packet.position > track.next_position {
        // Silence padded in the WAV after a capture outage, or a block the
        // full queue skipped: finish the chunk before the gap and start
        // again after it, at the same place on the timeline.
        track.end(index, envelope, pending);
        track.base =
            (u128::from(packet.position) * RATE as u128 / u128::from(packet.sample_rate)) as usize;
        track.fed = track.base;
        track.resampler = StreamingResampler::new(packet.sample_rate).ok();
    }
    track.next_position = packet.position + packet.samples.len() as u64;
    let Some(resampler) = &mut track.resampler else {
        track.failed = true;
        return;
    };
    let samples = resampler.push(&packet.samples);
    track.push(index, &samples, envelope, pending);
    if track.pending > MAX_PENDING_AUDIO {
        // Transcription cannot keep up: keep the in-call transcript current
        // by skipping the oldest audio; the final pass rebuilds the track.
        if !incomplete[index].swap(true, Ordering::Relaxed) {
            tracing::warn!(source = ?packet.source, "rolling meeting transcription is behind; skipping audio");
        }
        while track.pending > MAX_PENDING_AUDIO / 2 {
            let Some(position) = pending.iter().position(|(source, _)| *source == index) else {
                break;
            };
            if let Some((_, chunk)) = pending.remove(position) {
                track.pending = track.pending.saturating_sub(chunk.samples.len());
            }
        }
    }
}

/// Transcribes the oldest pending chunk. Returns `false`, keeping the chunk,
/// when dictation preempted it.
pub(super) fn transcribe_pending(
    directory: &Path,
    tracks: &mut [Option<RollingTrack>; 2],
    pending: &mut VecDeque<(usize, Chunk)>,
    model: &mut impl ChunkTranscriber,
    model_failed: &mut bool,
) -> bool {
    transcribe_pending_step(directory, tracks, pending, model, model_failed)
        != PendingStep::Preempted
}

fn transcribe_pending_step(
    directory: &Path,
    tracks: &mut [Option<RollingTrack>; 2],
    pending: &mut VecDeque<(usize, Chunk)>,
    model: &mut impl ChunkTranscriber,
    model_failed: &mut bool,
) -> PendingStep {
    let Some((index, chunk)) = pending.pop_front() else {
        return PendingStep::Idle;
    };
    let Some(track) = tracks[index].as_mut() else {
        return PendingStep::Idle;
    };
    if track.failed {
        track.pending = track.pending.saturating_sub(chunk.samples.len());
        return PendingStep::Idle;
    }
    if chunk.is_silent() {
        track.pending = track.pending.saturating_sub(chunk.samples.len());
        track.transcript.accept(&chunk, Transcript::default());
        return PendingStep::Silent;
    }
    let started = Instant::now();
    let result = match model.transcribe_chunk(&chunk) {
        Ok(Chunked::Done(transcript)) => Ok(transcript),
        Ok(Chunked::Preempted) => {
            pending.push_front((index, chunk));
            return PendingStep::Preempted;
        }
        Ok(Chunked::Unavailable(_)) if crate::desktop::process_exit::quitting() => {
            *model_failed = true;
            return PendingStep::Idle;
        }
        Ok(Chunked::Unavailable(error)) => {
            tracing::warn!(%error, "rolling meeting transcription could not load the model");
            persist_error(directory, &error);
            *model_failed = true;
            return PendingStep::Idle;
        }
        Err(error) => Err(error),
    };
    track.pending = track.pending.saturating_sub(chunk.samples.len());
    if started.elapsed() > SLOW_CHUNK {
        tracing::warn!(
            elapsed_ms = started.elapsed().as_millis() as u64,
            audio_ms = samples_ms(chunk.samples.len()),
            "rolling meeting chunk was slow"
        );
    }
    match result {
        Ok(transcript) => track.transcript.accept(&chunk, transcript),
        Err(error) => {
            tracing::warn!(%error, "rolling meeting chunk failed");
            persist_error(directory, &error);
            track.failed = true;
            pending.retain(|(source, _)| *source != index);
        }
    }
    PendingStep::Transcribed
}

fn persist_error(directory: &Path, error: &color_eyre::Report) {
    let path = directory.join(ERROR_FILE);
    let result = (|| -> Result<()> {
        fs::write(&path, format!("{error}\n"))?;
        set_owner_only(&path, false)?;
        Ok(())
    })();
    if let Err(persist_error) = result {
        tracing::warn!(%persist_error, %error, "could not record why live transcription stopped");
    }
}

pub(super) fn rolling_view_timed(
    tracks: [Option<&TrackTranscript>; 2],
    system_advancing: bool,
    microphone_shown_ms: u64,
    envelope: &EchoEnvelope,
) -> (RollingView, Vec<Vec<WordTiming>>) {
    let origin_ms = view_origin_ms(tracks);
    let [system, microphone] = tracks;
    let system_settled = system.map(|track| track.settled_ms);
    let microphone_settled = microphone.map(|track| match system_settled {
        Some(system) if system_advancing => track
            .settled_ms
            .min(system)
            .max(microphone_shown_ms.min(track.settled_ms)),
        _ => track.settled_ms,
    });
    let settled = |track: &TrackTranscript, through: Option<u64>| {
        let settled = track.settled_ms;
        track
            .entries
            .iter()
            .enumerate()
            .filter(move |(_, entry)| {
                entry.start_ms < settled && through.is_none_or(|through| entry.end_ms <= through)
            })
            .map(|(index, entry)| {
                (
                    entry.clone(),
                    track.entry_words.get(index).cloned().unwrap_or_default(),
                )
            })
            .collect::<Vec<_>>()
    };
    let pairs = system
        .map(|track| settled(track, None))
        .into_iter()
        .flatten()
        .chain(
            microphone
                .map(|track| settled(track, microphone_settled))
                .into_iter()
                .flatten(),
        )
        .collect::<Vec<_>>();
    let (entries, words, _) = join_timed_entries(pairs, origin_ms, envelope);
    (
        RollingView {
            entries,
            covered_ms: RollingCoverage {
                system: system_settled.map(|through| through.saturating_sub(origin_ms)),
                microphone: microphone_settled.map(|through| through.saturating_sub(origin_ms)),
            },
        },
        words,
    )
}

/// Where a rolling view's timeline starts: the earliest track's first
/// capture-clock arrival.
fn view_origin_ms(tracks: [Option<&TrackTranscript>; 2]) -> u64 {
    tracks
        .iter()
        .flatten()
        .map(|track| track.origin_ms)
        .min()
        .unwrap_or_default()
}

/// Whether microphone text waits for the system track. A system source in a
/// capture outage receives nothing; microphone text does not wait for it.
fn system_advancing(tracks: &[Option<RollingTrack>; 2]) -> bool {
    let [system, microphone] = tracks;
    let captured_ms = |track: &RollingTrack| track.transcript.origin_ms + samples_ms(track.fed);
    system.as_ref().is_some_and(|system| {
        !system.failed
            && microphone.as_ref().is_none_or(|microphone| {
                captured_ms(microphone) <= captured_ms(system) + SYSTEM_STALL_MS
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::MeetingSource;
    use crate::transcription::transcript::TranscriptSegment;

    struct NumberedTranscriber(usize);

    impl ChunkTranscriber for NumberedTranscriber {
        fn transcribe_chunk(&mut self, chunk: &Chunk) -> Result<Chunked> {
            self.0 += 1;
            let len_ms = samples_ms(chunk.samples.len()) as i64;
            Ok(Chunked::Done(Transcript {
                text: format!("Turn {}.", self.0),
                segments: vec![TranscriptSegment {
                    start_ms: 100,
                    end_ms: len_ms.saturating_sub(100).max(200),
                    text: format!("Turn {}.", self.0),
                }],
                words: Vec::new(),
            }))
        }
    }

    fn bare_rolling_track(source: MeetingSource) -> RollingTrack {
        RollingTrack {
            resampler: StreamingResampler::new(RATE as u32).ok(),
            sample_rate: RATE as u32,
            chunker: Chunker::new(source),
            base: 0,
            transcript: TrackTranscript::new(source, 0),
            fed: 0,
            next_position: 0,
            pending: 0,
            failed: false,
        }
    }

    #[test]
    fn backlog_coalesces_intermediate_snapshots_and_flushes_immediately_when_caught_up() {
        let dir = std::env::temp_dir().join(format!("hex-rolling-coalesce-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut worker = RollingWorker::new(&dir, NumberedTranscriber(0), LiveNames::default());
        worker.tracks[0] = Some(bare_rolling_track(MeetingSource::System));

        // Queue 6 audible chunks and 2 silent chunks in backlog.
        for idx in 0..8_usize {
            let silent = idx == 2 || idx == 5;
            let samples = if silent {
                vec![0.0_f32; 4 * RATE]
            } else {
                vec![0.08_f32; 4 * RATE]
            };
            let start = idx * 4 * RATE;
            worker.tracks[0].as_mut().unwrap().pending += samples.len();
            worker.pending.push_back((
                0,
                Chunk {
                    start,
                    overlap: 0,
                    tail: 0,
                    samples,
                },
            ));
        }

        let t0 = Instant::now();
        // Chunk 0 writes immediately (`last_snapshot_at` was None).
        assert!(worker.step_next(t0));
        assert_eq!(worker.snapshots_written, 1);

        // Chunks 1..6 arrive within SNAPSHOT_BACKLOG_INTERVAL while backlog remains:
        // zero intermediate snapshot rewrites block chunk catch-up.
        for step in 1..7_u64 {
            assert!(worker.step_next(t0 + Duration::from_millis(step * 150)));
            assert_eq!(worker.snapshots_written, 1, "coalesced at step {step}");
        }

        // Advancing past SNAPSHOT_BACKLOG_INTERVAL or draining the final chunk flushes immediately.
        assert!(worker.step_next(t0 + Duration::from_millis(1_100)));
        assert!(worker.pending.is_empty());
        assert_eq!(worker.snapshots_written, 2);

        let on_disk: RollingView =
            crate::meeting::read_ndjson::<RollingLine>(&dir.join(ROLLING_FILE))
                .unwrap()
                .into_iter()
                .collect();
        assert_eq!(on_disk.entries.len(), 6);
        assert_eq!(on_disk.covered_ms.system, Some(32_000));

        // Subsequent silent chunk updates coverage without re-running speaker naming,
        // and an identical snapshot elides disk I/O altogether.
        let passes_before = worker.naming_passes;
        worker.tracks[0].as_mut().unwrap().pending += 4 * RATE;
        worker.pending.push_back((
            0,
            Chunk {
                start: 32 * RATE,
                overlap: 0,
                tail: 0,
                samples: vec![0.0_f32; 4 * RATE],
            },
        ));
        assert!(worker.step_next(t0 + SNAPSHOT_BACKLOG_INTERVAL + Duration::from_secs(1)));
        assert_eq!(worker.naming_passes, passes_before);
        assert_eq!(worker.snapshots_written, 3);

        worker.write_snapshot_at(t0 + SNAPSHOT_BACKLOG_INTERVAL + Duration::from_secs(2));
        assert_eq!(worker.snapshots_written, 3);

        fs::remove_dir_all(dir).unwrap();
    }
}
