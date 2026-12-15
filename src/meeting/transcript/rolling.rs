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
#[cfg(test)]
use super::super::entry::WordTiming;
use super::super::speakers::{LiveCarryover, LiveNames};
use super::rolling_cache::RollingViewCache;
use super::{
    AudioPacket, Chunk, ChunkModel, ChunkTranscriber, Chunked, Chunker, ERROR_FILE,
    FloorTransitions, MAX_PENDING_AUDIO, MeetingSource, PREEMPTED_RETRY, RATE, ROLLING_FILE,
    RollingCoverage, RollingLine, RollingOutcome, RollingTrack, SLOW_CHUNK, SYSTEM_STALL_MS,
    TrackTranscript, TranscriptEntry, samples_ms, set_owner_only, source_index, wait_for_dictation,
};
#[cfg(test)]
use super::{RollingView, SpokenTranscript, join_timed_entries};

#[cfg(test)]
type TestNamer =
    Box<dyn FnMut(&Path, Vec<TranscriptEntry>, &[Vec<WordTiming>]) -> Vec<TranscriptEntry>>;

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

const MAX_COVERAGE_APPENDS: usize = 64;
/// Consecutive chunk failures allowed on one track before live transcription
/// stops for that track.
pub(super) const MAX_CONSECUTIVE_CHUNK_FAILURES: usize = 5;

/// The rolling worker's state between inputs.
pub(super) struct RollingWorker<'a, M> {
    directory: &'a Path,
    pub(super) tracks: [Option<RollingTrack>; 2],
    pub(super) pending: VecDeque<(usize, Chunk)>,
    pub(super) envelope: EchoEnvelope,
    pub(super) model: M,
    pub(super) model_failed: bool,
    floor_transitions: FloorTransitions,
    microphone_shown_ms: u64,
    names: LiveNames,
    view_cache: RollingViewCache,
    snapshot_dirty: bool,
    last_snapshot_at: Option<Instant>,
    ever_checked: bool,
    last_reset_epoch: u64,
    last_settled_len: usize,
    last_tail_entries: Vec<TranscriptEntry>,
    last_named_entries: Vec<TranscriptEntry>,
    written_entries: Vec<TranscriptEntry>,
    encoded_lines: Vec<Vec<u8>>,
    coverage_appends: usize,
    last_covered_ms: Option<RollingCoverage>,
    #[cfg(test)]
    pub(super) test_namer: Option<TestNamer>,
    #[cfg(test)]
    pub(super) snapshots_written: usize,
    #[cfg(test)]
    pub(super) naming_passes: usize,
}

impl<'a, M: ChunkTranscriber> RollingWorker<'a, M> {
    #[cfg(test)]
    pub(super) fn new(directory: &'a Path, model: M, names: LiveNames) -> Self {
        Self::with_floor_transitions(directory, model, names, FloorTransitions::default())
    }

    pub(super) fn with_floor_transitions(
        directory: &'a Path,
        model: M,
        names: LiveNames,
        floor_transitions: FloorTransitions,
    ) -> Self {
        Self {
            directory,
            tracks: [None, None],
            pending: VecDeque::new(),
            envelope: EchoEnvelope::default(),
            model,
            model_failed: false,
            floor_transitions,
            microphone_shown_ms: 0,
            names,
            view_cache: RollingViewCache::default(),
            snapshot_dirty: false,
            last_snapshot_at: None,
            ever_checked: false,
            last_reset_epoch: 0,
            last_settled_len: 0,
            last_tail_entries: Vec::new(),
            last_named_entries: Vec::new(),
            written_entries: Vec::new(),
            encoded_lines: Vec::new(),
            coverage_appends: 0,
            last_covered_ms: None,
            #[cfg(test)]
            test_namer: None,
            #[cfg(test)]
            snapshots_written: 0,
            #[cfg(test)]
            naming_passes: 0,
        }
    }

    pub(super) fn ingest(&mut self, incomplete: &[AtomicBool; 2], packet: AudioPacket) {
        ingest_with_transitions(
            &mut self.tracks,
            &mut self.pending,
            &mut self.envelope,
            incomplete,
            &self.floor_transitions,
            packet,
        );
    }

    pub(super) fn poll_floor_handoffs(&mut self) {
        if let Some(system) = self.tracks[0].as_mut()
            && !system.failed
        {
            system.poll_floor_handoffs(0, &mut self.pending);
        }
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
            let advancing = system_advancing(&self.tracks);
            let [system, microphone] = &self.tracks;
            let covered_ms = self.view_cache.update(
                [system, microphone].map(|track| track.as_ref().map(|track| &track.transcript)),
                advancing,
                self.microphone_shown_ms,
                &self.envelope,
            );
            if let (Some(covered), Some(microphone)) = (covered_ms.microphone, microphone) {
                let origin_ms = self
                    .tracks
                    .iter()
                    .flatten()
                    .map(|track| track.transcript.origin_ms)
                    .min()
                    .unwrap_or(microphone.transcript.origin_ms);
                self.microphone_shown_ms = self.microphone_shown_ms.max(origin_ms + covered);
            }

            let new_settled_len = self.view_cache.settled_len();
            let same_entries = self.ever_checked
                && self.view_cache.reset_epoch() == self.last_reset_epoch
                && new_settled_len >= self.last_settled_len
                && {
                    let graduated = new_settled_len - self.last_settled_len;
                    graduated <= self.last_tail_entries.len()
                        && self.view_cache.entries()[self.last_settled_len..new_settled_len]
                            == self.last_tail_entries[..graduated]
                        && self.view_cache.tail_entries() == &self.last_tail_entries[graduated..]
                };
            if same_entries && new_settled_len > self.last_settled_len {
                let graduated = new_settled_len - self.last_settled_len;
                self.last_tail_entries.drain(..graduated);
                self.last_settled_len = new_settled_len;
            }
            let same_evidence = !self.names.has_pending_changes(self.directory);
            if same_entries && same_evidence && self.last_covered_ms == Some(covered_ms) {
                return Ok(());
            }

            if !same_entries || !same_evidence {
                #[cfg(test)]
                {
                    self.naming_passes += 1;
                }
                let raw_entries = self.view_cache.entries().to_vec();
                let words = self.view_cache.words();
                #[cfg(test)]
                let named = if let Some(namer) = self.test_namer.as_mut() {
                    namer(self.directory, raw_entries, words)
                } else {
                    self.names.name_timed(self.directory, raw_entries, words)
                };
                #[cfg(not(test))]
                let named = self.names.name_timed(self.directory, raw_entries, words);

                self.ever_checked = true;
                self.last_reset_epoch = self.view_cache.reset_epoch();
                self.last_settled_len = new_settled_len;
                self.last_tail_entries.clear();
                self.last_tail_entries
                    .extend_from_slice(self.view_cache.tail_entries());
                self.last_named_entries = named;
            }
            self.last_covered_ms = Some(covered_ms);

            let rolling_path = self.directory.join(ROLLING_FILE);
            let can_append = self.coverage_appends > 0
                && self.coverage_appends < MAX_COVERAGE_APPENDS
                && self.last_named_entries.len() >= self.written_entries.len()
                && ((same_entries && same_evidence)
                    || self.last_named_entries[..self.written_entries.len()]
                        == self.written_entries[..])
                && rolling_path.exists();

            if can_append {
                let mut buf = Vec::new();
                for entry in &self.last_named_entries[self.written_entries.len()..] {
                    let mut line = serde_json::to_vec(entry)?;
                    line.push(b'\n');
                    buf.extend_from_slice(&line);
                    self.encoded_lines.push(line);
                    self.written_entries.push(entry.clone());
                }
                serde_json::to_writer(&mut buf, &RollingLine::Coverage { covered_ms })?;
                buf.push(b'\n');
                let mut file = fs::OpenOptions::new().append(true).open(&rolling_path)?;
                file.write_all(&buf)?;
                file.flush()?;
                self.coverage_appends += 1;
            } else {
                self.encoded_lines.truncate(self.last_named_entries.len());
                for (idx, entry) in self.last_named_entries.iter().enumerate() {
                    if idx < self.written_entries.len() && self.written_entries[idx] == *entry {
                        continue;
                    }
                    let mut line = serde_json::to_vec(entry)?;
                    line.push(b'\n');
                    if idx < self.encoded_lines.len() {
                        self.encoded_lines[idx] = line;
                    } else {
                        self.encoded_lines.push(line);
                    }
                }
                self.written_entries.clone_from(&self.last_named_entries);
                self.coverage_appends = 1;

                let temporary = self.directory.join(format!("{ROLLING_FILE}.tmp"));
                let written = (|| -> Result<()> {
                    let mut file = BufWriter::with_capacity(64 * 1024, File::create(&temporary)?);
                    set_owner_only(&temporary, false)?;
                    serde_json::to_writer(&mut file, &RollingLine::Coverage { covered_ms })?;
                    file.write_all(b"\n")?;
                    for line in &self.encoded_lines {
                        file.write_all(line)?;
                    }
                    file.flush()?;
                    Ok(())
                })();
                if let Err(error) = written.and_then(|()| {
                    crate::durable::rename_atomic(&temporary, &rolling_path).map_err(Into::into)
                }) {
                    let _ = fs::remove_file(&temporary);
                    return Err(error);
                }
            }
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
    floor_transitions: FloorTransitions,
) -> (RollingOutcome, LiveCarryover) {
    crate::transcription::background_priority::deprioritize_background_thread();
    let mut worker = RollingWorker::with_floor_transitions(
        directory,
        ChunkModel::new(selection.clone()),
        names,
        floor_transitions,
    );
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
        worker.poll_floor_handoffs();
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
        names,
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
                pending.is_empty()
                    && !crate::desktop::process_exit::quitting()
                    && !track.failed
                    && track.skipped_chunks == 0
                    && !model_failed
                    && !incomplete[index].load(Ordering::Relaxed)
            })
            .map(|track| track.transcript)
    };
    let outcome = RollingOutcome {
        tracks: [complete(system, 0), complete(microphone, 1)],
        envelope,
        model,
    };
    (outcome, names.finish())
}

#[cfg(test)]
pub(super) fn ingest(
    tracks: &mut [Option<RollingTrack>; 2],
    pending: &mut VecDeque<(usize, Chunk)>,
    envelope: &mut EchoEnvelope,
    incomplete: &[AtomicBool; 2],
    packet: AudioPacket,
) {
    ingest_with_transitions(
        tracks,
        pending,
        envelope,
        incomplete,
        &FloorTransitions::default(),
        packet,
    );
}

fn ingest_with_transitions(
    tracks: &mut [Option<RollingTrack>; 2],
    pending: &mut VecDeque<(usize, Chunk)>,
    envelope: &mut EchoEnvelope,
    incomplete: &[AtomicBool; 2],
    floor_transitions: &FloorTransitions,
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
            floor_transitions: if packet.source == MeetingSource::System {
                floor_transitions.clone()
            } else {
                FloorTransitions::default()
            },
            base: 0,
            transcript: TrackTranscript::new(packet.source, packet.arrival_us / 1_000),
            fed: 0,
            next_position: packet.position,
            pending: 0,
            consecutive_failures: 0,
            skipped_chunks: 0,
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
        Ok(Chunked::Done(spoken)) => Ok(spoken),
        Ok(Chunked::Preempted) => {
            pending.push_front((index, chunk));
            return PendingStep::Preempted;
        }
        Ok(Chunked::Unavailable(_)) if crate::desktop::process_exit::quitting() => {
            *model_failed = true;
            return PendingStep::Idle;
        }
        Ok(Chunked::Unavailable(error)) => {
            tracing::warn!(
                error = %format!("{error:#}"),
                "rolling meeting transcription could not load the model"
            );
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
        Ok(spoken) => {
            track.consecutive_failures = 0;
            track
                .transcript
                .accept_bounded(&chunk, spoken.transcript, spoken.speech_bounds);
        }
        Err(error) => {
            track.consecutive_failures += 1;
            track.skipped_chunks += 1;
            let detail = format!("{error:#}");
            tracing::warn!(
                source = ?track.transcript.source,
                chunk_start_ms = samples_ms(chunk.start),
                audio_ms = samples_ms(chunk.samples.len()),
                consecutive_failures = track.consecutive_failures,
                error = %detail,
                "rolling meeting chunk failed; skipping chunk"
            );
            track.transcript.skip(&chunk);
            if track.consecutive_failures >= MAX_CONSECUTIVE_CHUNK_FAILURES {
                tracing::warn!(
                    source = ?track.transcript.source,
                    consecutive_failures = track.consecutive_failures,
                    error = %detail,
                    "rolling meeting transcription stopped after consecutive chunk failures"
                );
                persist_error(directory, &error);
                track.failed = true;
                pending.retain(|(source, _)| *source != index);
            }
        }
    }
    PendingStep::Transcribed
}

fn persist_error(directory: &Path, error: &color_eyre::Report) {
    let path = directory.join(ERROR_FILE);
    let result = (|| -> Result<()> {
        fs::write(&path, format!("{error:#}\n"))?;
        set_owner_only(&path, false)?;
        Ok(())
    })();
    if let Err(persist_error) = result {
        tracing::warn!(
            %persist_error,
            error = %format!("{error:#}"),
            "could not record why live transcription stopped"
        );
    }
}

#[cfg(test)]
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
pub(super) fn view_origin_ms(tracks: [Option<&TrackTranscript>; 2]) -> u64 {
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
pub(in crate::meeting) use tests::bench_four_hour_rolling_with_namer;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::transcript::TranscriptSegment;

    struct NumberedTranscriber(usize);

    impl ChunkTranscriber for NumberedTranscriber {
        fn transcribe_chunk(&mut self, chunk: &Chunk) -> Result<Chunked> {
            self.0 += 1;
            let len_ms = samples_ms(chunk.samples.len()) as i64;
            Ok(Chunked::Done(
                Transcript {
                    text: format!("Turn {}.", self.0),
                    segments: vec![TranscriptSegment {
                        start_ms: 100,
                        end_ms: len_ms.saturating_sub(100).max(200),
                        text: format!("Turn {}.", self.0),
                    }],
                    words: Vec::new(),
                }
                .into(),
            ))
        }
    }

    fn bare_rolling_track(source: MeetingSource) -> RollingTrack {
        RollingTrack {
            resampler: StreamingResampler::new(RATE as u32).ok(),
            sample_rate: RATE as u32,
            chunker: Chunker::new(source),
            floor_transitions: FloorTransitions::default(),
            base: 0,
            transcript: TrackTranscript::new(source, 0),
            fed: 0,
            next_position: 0,
            pending: 0,
            failed: false,
            consecutive_failures: 0,
            skipped_chunks: 0,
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

    #[test]
    fn incremental_rolling_cache_is_bit_exact_with_full_recomputation_across_seams_and_echo() {
        let mut sys = TrackTranscript::new(MeetingSource::System, 1_000);
        let mut mic = TrackTranscript::new(MeetingSource::Microphone, 1_040);
        let mut envelope = EchoEnvelope::default();
        let mut cache = RollingViewCache::default();
        let mut mic_shown_ms = 0_u64;

        let step_samples = 2 * RATE; // 2 s advance per step across 320 s (> 5 coupling blocks)
        let overlap_samples = super::super::CHUNK_OVERLAP; // 2 s overlap on hard cuts
        let mut env_cursor_ms = 1_000_u64;

        for step in 0..160_usize {
            let start_samples = step * step_samples;
            let overlap = if step == 0 || step % 4 == 0 {
                0
            } else {
                overlap_samples
            };
            let tail = if (step + 1) % 4 == 0 {
                0
            } else {
                overlap_samples
            };
            let chunk_samples = step_samples + if overlap > 0 { overlap / 2 } else { 0 } + tail / 2;

            // Feed 2 s of envelope audio: coupled bleed in blocks 0..2, local speech bursts on
            // `step % 7 == 3`, and quiet uncoupled intervals on `step % 5 == 0` so `echo_score`
            // (`1,500 ms` text window) and `EchoEnvelope::assess` (`60 s` coupling + `5 s` context)
            // are both exercised.
            let sys_wave: Vec<f32> = (0..step_samples)
                .map(|k| {
                    if step % 5 == 0 {
                        0.0
                    } else if ((k / 320) + step) % 3 == 0 {
                        0.28
                    } else {
                        0.04
                    }
                })
                .collect();
            let mic_wave: Vec<f32> = (0..step_samples)
                .map(|k| {
                    let delayed = k.checked_sub(480).map_or(0.0, |d| sys_wave[d] * 0.18);
                    let local = if step % 7 == 3 && (3_200..22_400).contains(&k) {
                        0.55
                    } else {
                        0.002
                    };
                    delayed + local
                })
                .collect();
            envelope.push(MeetingSource::System, env_cursor_ms, &sys_wave, RATE as u32);
            envelope.push(
                MeetingSource::Microphone,
                env_cursor_ms,
                &mic_wave,
                RATE as u32,
            );
            env_cursor_ms += 2_000;

            let sys_chunk = Chunk {
                start: start_samples.saturating_sub(overlap / 2),
                overlap,
                tail,
                samples: vec![0.1_f32; chunk_samples],
            };
            let sys_text = format!(
                "Remote architecture review item {} covers latency budgets.",
                step / 2
            );
            let sys_transcript = if step % 3 == 0 {
                // Word-timed chunk with an unpunctuated trailing word when `tail > 0`.
                let mut words = vec![
                    TranscriptSegment {
                        start_ms: 150,
                        end_ms: 480,
                        text: "Remote".into(),
                    },
                    TranscriptSegment {
                        start_ms: 500,
                        end_ms: 920,
                        text: format!("topic-{step}"),
                    },
                    TranscriptSegment {
                        start_ms: 950,
                        end_ms: 1_450,
                        text: "settled.".into(),
                    },
                ];
                if tail > 0 {
                    words.push(TranscriptSegment {
                        start_ms: 1_750,
                        end_ms: 1_950,
                        text: "trailing".into(),
                    });
                }
                Transcript {
                    text: String::new(),
                    segments: Vec::new(),
                    words,
                }
            } else {
                // Segmented chunk with an entry past the next seam that the next overlap replaces.
                let mut segments = vec![TranscriptSegment {
                    start_ms: (samples_ms(overlap / 2) + 120) as i64,
                    end_ms: (samples_ms(overlap / 2) + 1_500) as i64,
                    text: sys_text.clone(),
                }];
                if tail > 0 {
                    segments.push(TranscriptSegment {
                        start_ms: (samples_ms(chunk_samples) - samples_ms(tail / 2) + 80) as i64,
                        end_ms: (samples_ms(chunk_samples) - 40) as i64,
                        text: "Provisional seam tail.".into(),
                    });
                }
                Transcript {
                    text: String::new(),
                    segments,
                    words: Vec::new(),
                }
            };
            sys.accept(&sys_chunk, sys_transcript);

            let mic_chunk = Chunk {
                start: start_samples.saturating_sub(overlap / 2),
                overlap,
                tail,
                samples: vec![0.1_f32; chunk_samples],
            };
            let base_off = samples_ms(overlap / 2) as i64;
            let mic_segments = match step % 6 {
                // Bleed echo within 1,500 ms of `sys_text`.
                1 => vec![TranscriptSegment {
                    start_ms: base_off + 300,
                    end_ms: base_off + 1_650,
                    text: sys_text,
                }],
                // Two back-to-back sentences within `UTTERANCE_GAP_MS` (`700 ms`).
                2 | 3 => vec![
                    TranscriptSegment {
                        start_ms: base_off + 100,
                        end_ms: base_off + 850,
                        text: format!("Local point {step}a."),
                    },
                    TranscriptSegment {
                        start_ms: base_off + 1_250,
                        end_ms: base_off + 1_850,
                        text: format!("Follow-up {step}b confirmed."),
                    },
                ],
                _ => vec![TranscriptSegment {
                    start_ms: base_off + 400,
                    end_ms: base_off + 1_400,
                    text: format!("Genuine local response at step {step}."),
                }],
            };
            mic.accept(
                &mic_chunk,
                Transcript {
                    text: String::new(),
                    segments: mic_segments,
                    words: Vec::new(),
                },
            );

            // Toggle `system_advancing` during steps 90..98 to exercise stall/recovery.
            let advancing = !(90..98).contains(&step);
            let tracks = [Some(&sys), Some(&mic)];
            let (expected_view, expected_words) =
                rolling_view_timed(tracks, advancing, mic_shown_ms, &envelope);
            let actual_cov = cache.update(tracks, advancing, mic_shown_ms, &envelope);

            assert_eq!(actual_cov, expected_view.covered_ms, "cov at step {step}");
            assert_eq!(
                cache.entries(),
                expected_view.entries.as_slice(),
                "entries mismatch at step {step} (settled_len={}, anchor_ms={})",
                cache.settled_len(),
                step * 2_000
            );
            assert_eq!(
                cache.words(),
                expected_words.as_slice(),
                "words mismatch at step {step}"
            );

            if let Some(cov_mic) = actual_cov.microphone {
                let origin = sys.origin_ms.min(mic.origin_ms);
                mic_shown_ms = mic_shown_ms.max(origin + cov_mic);
            }
        }

        // At 320 s (`> 5 min`), most of the transcript must be anchored in the settled prefix.
        assert!(
            cache.settled_len() > 120,
            "expected settled prefix to advance well past 2 min, got {}",
            cache.settled_len()
        );
    }

    #[test]
    fn rolling_worker_appends_incrementally_and_rewrites_atomically_on_speaker_rename() {
        let dir = std::env::temp_dir().join(format!("hex-rolling-reader-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let rename_first = std::rc::Rc::new(std::cell::Cell::new(false));
        let rename_flag = std::rc::Rc::clone(&rename_first);
        let mut worker = RollingWorker::new(&dir, NumberedTranscriber(0), LiveNames::default());
        worker.tracks[0] = Some(bare_rolling_track(MeetingSource::System));
        worker.test_namer = Some(Box::new(move |_, mut entries, _| {
            if rename_flag.get()
                && let Some(first) = entries.first_mut()
            {
                first.speaker = Some(crate::meeting::Speakers::default().add(
                    crate::meeting::SpeakerName::parse("Priya").unwrap(),
                    crate::meeting::NameSource::CallApp,
                ));
            }
            entries
        }));

        let mut reader = super::super::TranscriptReader::default();
        let t0 = Instant::now();

        // Chunk 0 -> initial write (`changed == true`).
        worker.tracks[0].as_mut().unwrap().pending += 4 * RATE;
        worker.pending.push_back((
            0,
            Chunk {
                start: 0,
                overlap: 0,
                tail: 0,
                samples: vec![0.08_f32; 4 * RATE],
            },
        ));
        assert!(worker.step_next(t0));
        let (arc1, changed1) = reader.read_shared_in("m1", &dir).unwrap();
        assert!(changed1);
        assert_eq!(arc1.len(), 1);

        // Unchanged 1 Hz poll -> zero re-parse, `changed == false`, identical `Arc`.
        let (arc1_again, changed_idle) = reader.read_shared_in("m1", &dir).unwrap();
        assert!(!changed_idle);
        assert!(std::sync::Arc::ptr_eq(&arc1, &arc1_again));

        // Chunk 1 -> appended in place (`coverage_appends == 2`), `changed == true`.
        worker.tracks[0].as_mut().unwrap().pending += 4 * RATE;
        worker.pending.push_back((
            0,
            Chunk {
                start: 4 * RATE,
                overlap: 0,
                tail: 0,
                samples: vec![0.08_f32; 4 * RATE],
            },
        ));
        assert!(worker.step_next(t0 + Duration::from_secs(3)));
        assert_eq!(worker.coverage_appends, 2);
        let (arc2, changed2) = reader.read_shared_in("m1", &dir).unwrap();
        assert!(changed2);
        assert_eq!(arc2.len(), 2);

        // Silent chunk -> appends coverage line only; `TranscriptReader` reports `changed == false`!
        worker.tracks[0].as_mut().unwrap().pending += 4 * RATE;
        worker.pending.push_back((
            0,
            Chunk {
                start: 8 * RATE,
                overlap: 0,
                tail: 0,
                samples: vec![0.0_f32; 4 * RATE],
            },
        ));
        assert!(worker.step_next(t0 + Duration::from_secs(6)));
        assert_eq!(worker.coverage_appends, 3);
        let (arc2_cov, changed_cov) = reader.read_shared_in("m1", &dir).unwrap();
        assert!(!changed_cov);
        assert!(std::sync::Arc::ptr_eq(&arc2, &arc2_cov));

        // Speaker rename on entry 0 + new chunk -> prefix changed, so `RollingWorker`
        // atomically rewrites `.tmp` + `rename` (`coverage_appends == 1`) and `TranscriptReader`
        // detects the inode swap and returns the renamed transcript!
        rename_first.set(true);
        worker.tracks[0].as_mut().unwrap().pending += 4 * RATE;
        worker.pending.push_back((
            0,
            Chunk {
                start: 12 * RATE,
                overlap: 0,
                tail: 0,
                samples: vec![0.08_f32; 4 * RATE],
            },
        ));
        assert!(worker.step_next(t0 + Duration::from_secs(9)));
        assert_eq!(worker.coverage_appends, 1);
        let (arc3, changed3) = reader.read_shared_in("m1", &dir).unwrap();
        assert!(changed3);
        assert_eq!(arc3.len(), 3);
        assert_eq!(
            arc3[0].speaker.as_ref().map(ToString::to_string).as_deref(),
            Some("s1")
        );

        let disk_view: RollingView =
            crate::meeting::read_ndjson::<RollingLine>(&dir.join(ROLLING_FILE))
                .unwrap()
                .into_iter()
                .collect();
        assert_eq!(arc3.as_ref(), disk_view.entries.as_slice());

        fs::remove_dir_all(dir).unwrap();
    }

    pub(in crate::meeting) fn bench_four_hour_rolling_with_namer(
        mut legacy_namer: impl FnMut(
            &Path,
            Vec<TranscriptEntry>,
            &[Vec<WordTiming>],
        ) -> Vec<TranscriptEntry>,
        after_namer: impl FnMut(&Path, Vec<TranscriptEntry>, &[Vec<WordTiming>]) -> Vec<TranscriptEntry>
        + 'static,
    ) -> (f64, f64) {
        use crate::meeting::MeetingSource;
        struct NoopTranscriber;
        impl ChunkTranscriber for NoopTranscriber {
            fn transcribe_chunk(&mut self, _: &Chunk) -> Result<Chunked> {
                Ok(Chunked::Done(SpokenTranscript::default()))
            }
        }

        let dir_before =
            std::env::temp_dir().join(format!("hex-4h-roll-before-{}", std::process::id()));
        let dir_after =
            std::env::temp_dir().join(format!("hex-4h-roll-after-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir_before);
        let _ = fs::remove_dir_all(&dir_after);
        fs::create_dir_all(&dir_before).unwrap();
        fs::create_dir_all(&dir_after).unwrap();

        let mut worker = RollingWorker::new(&dir_after, NoopTranscriber, LiveNames::default());
        worker.test_namer = Some(Box::new(after_namer));

        let mut sys = TrackTranscript::new(MeetingSource::System, 0);
        let mut mic = TrackTranscript::new(MeetingSource::Microphone, 0);
        let mut envelope = EchoEnvelope::default();

        // Populate 4 full hours (`14,400,000 ms`) of `EchoEnvelope` frames (`720,000` frames/track)
        // at 50 Hz (1 sample per 20 ms frame -> identical dB frame vector without 1B debug loops).
        let env_rate = 50_u32;

        let mut sys_min = vec![0.02_f32; 3_000];
        let mut mic_min = vec![0.002_f32; 3_000];
        for (f, sys_slot) in sys_min.iter_mut().enumerate() {
            let val = if f % 5 < 3 { 0.24_f32 } else { 0.01_f32 };
            *sys_slot = val;
            let m = (f + 2).min(2_999);
            mic_min[m] = val * 0.15 + if f % 29 == 0 { 0.45 } else { 0.001 };
        }

        let silent_min = vec![0.0_f32; 3_000];
        for minute in 0..240_u64 {
            let start_ms = minute * 60_000;
            if minute.is_multiple_of(4) || minute >= 236 {
                envelope.push(MeetingSource::System, start_ms, &sys_min, env_rate);
                envelope.push(MeetingSource::Microphone, start_ms, &mic_min, env_rate);
            } else {
                envelope.push(MeetingSource::System, start_ms, &silent_min, env_rate);
                envelope.push(MeetingSource::Microphone, start_ms, &silent_min, env_rate);
            }
        }

        // Populate `6,000` settled turns across `0 .. 14,400,000 ms` (`4,500` System + `1,500` Mic).
        for turn in 0..6_000_u64 {
            let start_ms = turn * 2_400 + 150;
            let end_ms = start_ms + 1_850;
            if turn % 4 == 3 {
                // Half of mic turns echo the preceding remote turn within `ECHO_WINDOW_MS`,
                // exercising `echo_score` + `EchoEnvelope::assess`.
                let text = if (turn / 4) % 2 == 0 {
                    format!(
                        "Quarterly service review item {} covers deployment readiness and latency.",
                        turn - 1
                    )
                } else {
                    format!("Confirmed action item {} from our engineering team.", turn)
                };
                mic.entries.push(TranscriptEntry::new(
                    MeetingSource::Microphone,
                    start_ms,
                    end_ms,
                    text,
                ));
                mic.entry_words.push(Vec::new());
            } else {
                let text = format!(
                    "Quarterly service review item {} covers deployment readiness and latency.",
                    turn
                );
                let words: Vec<WordTiming> = text
                    .split_whitespace()
                    .enumerate()
                    .map(|(w_idx, w)| WordTiming {
                        start_ms: start_ms + (w_idx as u64) * 160,
                        end_ms: start_ms + (w_idx as u64) * 160 + 130,
                        text: w.to_owned(),
                    })
                    .collect();
                sys.entries.push(TranscriptEntry::new(
                    MeetingSource::System,
                    start_ms,
                    end_ms,
                    text,
                ));
                sys.entry_words.push(words);
            }
        }
        let settled_4h_ms = 14_400_000_u64;
        sys.settled_ms = settled_4h_ms;
        mic.settled_ms = settled_4h_ms;

        let mut legacy_sys = sys.clone();
        let mut legacy_mic = mic.clone();

        let make_track = |source: MeetingSource, transcript: TrackTranscript| RollingTrack {
            resampler: StreamingResampler::new(RATE as u32).ok(),
            sample_rate: RATE as u32,
            chunker: Chunker::new(source),
            floor_transitions: FloorTransitions::default(),
            base: 0,
            transcript,
            fed: (settled_4h_ms as usize) * (RATE / 1_000),
            next_position: (settled_4h_ms) * (RATE as u64 / 1_000),
            pending: 0,
            failed: false,
            consecutive_failures: 0,
            skipped_chunks: 0,
        };
        worker.tracks = [
            Some(make_track(MeetingSource::System, sys)),
            Some(make_track(MeetingSource::Microphone, mic)),
        ];
        worker.envelope = envelope;

        // Warm the hour-4 worker state (simulating that chunks 0..5,999 already streamed live).
        let t0 = Instant::now();
        worker.write_snapshot_at(t0);
        let mut legacy_env = worker.envelope.clone();
        let mut reader = super::super::TranscriptReader::default();
        let _ = reader.read_shared_in("m-4h", &dir_after).unwrap();

        let mut legacy_mic_shown_ms = worker.microphone_shown_ms;
        let mut before_times_ms = Vec::with_capacity(3);
        let mut after_times_ms = Vec::with_capacity(3);
        let chunk_4s = vec![0.12_f32; 4 * env_rate as usize];

        for step in 0..3_u64 {
            let base_ms = settled_4h_ms + step * 4_000;
            let new_start = base_ms + 300;
            let new_end = new_start + 2_500;
            let new_text = format!(
                "Hour four live update {} confirms canary health across regions.",
                step
            );
            let new_words: Vec<WordTiming> = new_text
                .split_whitespace()
                .enumerate()
                .map(|(i, w)| WordTiming {
                    start_ms: new_start + (i as u64) * 240,
                    end_ms: new_start + (i as u64) * 240 + 200,
                    text: w.to_owned(),
                })
                .collect();

            // Advance legacy state and time the exact pre-Bundle-1 snapshot path.
            legacy_env.push(MeetingSource::System, base_ms, &chunk_4s, env_rate);
            legacy_env.push(MeetingSource::Microphone, base_ms, &chunk_4s, env_rate);
            legacy_sys.entries.push(TranscriptEntry::new(
                MeetingSource::System,
                new_start,
                new_end,
                new_text.clone(),
            ));
            legacy_sys.entry_words.push(new_words.clone());
            legacy_sys.settled_ms = base_ms + 4_000;
            legacy_mic.settled_ms = base_ms + 4_000;

            let t_before = Instant::now();
            let (legacy_view, legacy_words) = rolling_view_timed(
                [Some(&legacy_sys), Some(&legacy_mic)],
                true,
                legacy_mic_shown_ms,
                &legacy_env,
            );
            if let Some(cov) = legacy_view.covered_ms.microphone {
                legacy_mic_shown_ms = legacy_mic_shown_ms.max(cov);
            }
            let legacy_named = legacy_namer(&dir_before, legacy_view.entries, &legacy_words);
            let tmp = dir_before.join(format!("{ROLLING_FILE}.tmp"));
            {
                let mut file = BufWriter::new(File::create(&tmp).unwrap());
                set_owner_only(&tmp, false).unwrap();
                serde_json::to_writer(
                    &mut file,
                    &RollingLine::Coverage {
                        covered_ms: legacy_view.covered_ms,
                    },
                )
                .unwrap();
                file.write_all(b"\n").unwrap();
                for entry in &legacy_named {
                    serde_json::to_writer(&mut file, entry).unwrap();
                    file.write_all(b"\n").unwrap();
                }
                file.flush().unwrap();
                fs::rename(&tmp, dir_before.join(ROLLING_FILE)).unwrap();
            }
            before_times_ms.push(t_before.elapsed().as_secs_f64() * 1_000.0);

            // Advance incremental `RollingWorker` state and time `write_snapshot_at`.
            worker
                .envelope
                .push(MeetingSource::System, base_ms, &chunk_4s, env_rate);
            worker
                .envelope
                .push(MeetingSource::Microphone, base_ms, &chunk_4s, env_rate);
            {
                let sys_tr = &mut worker.tracks[0].as_mut().unwrap();
                sys_tr.transcript.entries.push(TranscriptEntry::new(
                    MeetingSource::System,
                    new_start,
                    new_end,
                    new_text,
                ));
                sys_tr.transcript.entry_words.push(new_words);
                sys_tr.transcript.settled_ms = base_ms + 4_000;
                sys_tr.fed += 4 * RATE;
            }
            {
                let mic_tr = &mut worker.tracks[1].as_mut().unwrap();
                mic_tr.transcript.settled_ms = base_ms + 4_000;
                mic_tr.fed += 4 * RATE;
            }

            let t_after = Instant::now();
            worker.write_snapshot_at(t0 + Duration::from_secs((step + 1) * 4));
            after_times_ms.push(t_after.elapsed().as_secs_f64() * 1_000.0);

            // Bit-for-bit verification of both `TranscriptReader::read_shared_in` and raw NDJSON on disk.
            let (shared_after, changed) = reader.read_shared_in("m-4h", &dir_after).unwrap();
            assert!(changed, "expected new entry at hour-4 step {step}");
            assert_eq!(shared_after.as_ref(), legacy_named.as_slice());

            let disk_after: RollingView =
                crate::meeting::read_ndjson::<RollingLine>(&dir_after.join(ROLLING_FILE))
                    .unwrap()
                    .into_iter()
                    .collect();
            assert_eq!(disk_after.covered_ms, legacy_view.covered_ms);
            assert_eq!(disk_after.entries, legacy_named);
        }

        let _ = fs::remove_dir_all(&dir_before);
        let _ = fs::remove_dir_all(&dir_after);

        let mean_before = before_times_ms.iter().sum::<f64>() / before_times_ms.len() as f64;
        let mean_after = after_times_ms.iter().sum::<f64>() / after_times_ms.len() as f64;
        (mean_before, mean_after)
    }

    #[test]
    fn single_rolling_chunk_failure_skips_and_keeps_transcribing_subsequent_chunks() {
        use color_eyre::eyre::{WrapErr, eyre};

        struct Scripted(VecDeque<Result<Chunked>>);
        impl ChunkTranscriber for Scripted {
            fn transcribe_chunk(&mut self, _chunk: &Chunk) -> Result<Chunked> {
                self.0.pop_front().unwrap()
            }
        }
        let chunk_at = |sec: usize| Chunk {
            start: sec * RATE,
            overlap: 0,
            tail: 0,
            samples: vec![0.1; 4 * RATE],
        };
        let spoken = |text: &str| {
            Ok(Chunked::Done(SpokenTranscript::from(Transcript {
                text: text.into(),
                ..Default::default()
            })))
        };
        let wrapped_err = || {
            Err::<(), _>(eyre!(
                "output truncated before end-of-stream: 512-token cap"
            ))
            .wrap_err("transcription failed")
            .map(|()| unreachable!())
        };

        let dir = std::env::temp_dir().join(format!(
            "hex-rolling-resilience-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        fs::create_dir_all(&dir).unwrap();

        let mut tracks = [Some(bare_rolling_track(MeetingSource::System)), None];
        let mut pending = VecDeque::from([
            (0, chunk_at(0)),
            (0, chunk_at(4)),
            (0, chunk_at(8)),
            (0, chunk_at(12)),
        ]);
        tracks[0].as_mut().unwrap().pending = pending.len() * 4 * RATE;
        let mut model = Scripted(VecDeque::from([
            spoken("First chunk."),
            wrapped_err(),
            spoken("Third chunk."),
            spoken("Fourth chunk."),
        ]));
        let mut model_failed = false;
        while !pending.is_empty() {
            assert!(transcribe_pending(
                &dir,
                &mut tracks,
                &mut pending,
                &mut model,
                &mut model_failed
            ));
        }
        let track = tracks[0].as_ref().unwrap();
        assert!(!model_failed);
        assert!(!track.failed, "one bad chunk must not kill rolling");
        assert_eq!(track.consecutive_failures, 0);
        assert_eq!(track.skipped_chunks, 1);
        assert!(!dir.join(ERROR_FILE).exists());
        let texts: Vec<&str> = track
            .transcript
            .entries
            .iter()
            .map(|entry| entry.text.as_str())
            .collect();
        assert_eq!(texts, ["First chunk.", "Third chunk.", "Fourth chunk."]);

        // Circuit breaker: MAX_CONSECUTIVE_CHUNK_FAILURES stops only that track
        // and records the full error chain to ERROR_FILE.
        tracks[1] = Some(bare_rolling_track(MeetingSource::Microphone));
        for step in 0..(MAX_CONSECUTIVE_CHUNK_FAILURES + 2) {
            pending.push_back((0, chunk_at(20 + step * 4)));
        }
        // Only MAX_CONSECUTIVE_CHUNK_FAILURES calls reach the model; the extra
        // queued chunks for track 0 are drained when the circuit breaker trips.
        for _ in 0..MAX_CONSECUTIVE_CHUNK_FAILURES {
            model.0.push_back(wrapped_err());
        }
        pending.push_back((1, chunk_at(0)));
        model.0.push_back(spoken("Mic keeps going."));
        tracks[0].as_mut().unwrap().pending = (MAX_CONSECUTIVE_CHUNK_FAILURES + 2) * 4 * RATE;
        tracks[1].as_mut().unwrap().pending = 4 * RATE;
        while !pending.is_empty() {
            assert!(transcribe_pending(
                &dir,
                &mut tracks,
                &mut pending,
                &mut model,
                &mut model_failed
            ));
        }
        assert!(tracks[0].as_ref().unwrap().failed);
        assert!(!tracks[1].as_ref().unwrap().failed);
        assert!(model.0.is_empty(), "extra track-0 chunks must be drained");
        assert_eq!(tracks[1].as_ref().unwrap().transcript.entries.len(), 1);
        let saved_err = fs::read_to_string(dir.join(ERROR_FILE)).unwrap();
        assert!(
            saved_err.contains("transcription failed") && saved_err.contains("512-token cap"),
            "root cause must be persisted: {saved_err:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
