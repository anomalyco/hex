//! Post-recording final meeting transcription: reuses complete rolling
//! tracks and streams any remaining track from its WAV with per-chunk
//! resilience so one failing chunk skips with a warning instead of losing the
//! whole recording.

use std::path::Path;

use color_eyre::eyre::{Result, WrapErr, eyre};
use hound::WavReader;

use crate::dictation::StreamingResampler;
use crate::transcription::models::TranscriptionSelection;
use crate::transcription::transcript::Transcript;

use super::super::echo::EchoEnvelope;
use super::super::entry::WordTiming;
use super::super::{MeetingManifest, MeetingSource, TranscriptEntry};
use super::{
    Chunk, ChunkModel, Chunker, RATE, RollingOutcome, SpokenTranscript, TrackTranscript,
    join_timed_entries, ms_samples, progress, samples_ms, source_index,
};

pub(in crate::meeting) struct FinalTranscript {
    pub(in crate::meeting) entries: Vec<TranscriptEntry>,
    pub(in crate::meeting) words: Vec<Vec<WordTiming>>,
    pub(in crate::meeting) echo_suppressed: u64,
    pub(in crate::meeting) warnings: Vec<String>,
}

pub(super) enum FinalChunk {
    /// Energy or VAD skipped the chunk; no speech was decoded.
    Silent,
    /// The model decoded this speech chunk.
    Done(SpokenTranscript),
    /// Decoding this single chunk failed; later chunks may still succeed.
    Failed(color_eyre::Report),
    /// The model could not be loaded or Hex is quitting; stop immediately.
    Fatal(color_eyre::Report),
}

struct TrackTranscription {
    transcript: TrackTranscript,
    succeeded_speech: usize,
    failed_chunks: usize,
    first_error: Option<color_eyre::Report>,
}

impl TrackTranscription {
    fn warning(&self, source: MeetingSource) -> Option<String> {
        let error = self.first_error.as_ref()?;
        let label = match source {
            MeetingSource::System => "system",
            MeetingSource::Microphone => "microphone",
        };
        let noun = if self.failed_chunks == 1 {
            "chunk"
        } else {
            "chunks"
        };
        Some(format!(
            "skipped {} {label} audio {noun} during transcription: {error:#}",
            self.failed_chunks
        ))
    }
}

/// Produces the final transcript, using complete rolling tracks and
/// streaming any remaining track from its WAV. Returns the joined entries and
/// the number of echo utterances removed.
#[cfg(test)]
pub(in crate::meeting) fn transcribe(
    directory: &Path,
    manifest: &MeetingManifest,
    selection: &TranscriptionSelection,
    rolling: Option<RollingOutcome>,
) -> Result<(Vec<TranscriptEntry>, u64)> {
    let final_transcript = transcribe_timed(directory, manifest, selection, rolling)?;
    Ok((final_transcript.entries, final_transcript.echo_suppressed))
}

pub(in crate::meeting) fn transcribe_timed(
    directory: &Path,
    manifest: &MeetingManifest,
    selection: &TranscriptionSelection,
    rolling: Option<RollingOutcome>,
) -> Result<FinalTranscript> {
    crate::transcription::background_priority::deprioritize_background_thread();
    let (rolled, envelope, mut model) = match rolling {
        Some(outcome) => (outcome.tracks, outcome.envelope, outcome.model),
        None => (
            [None, None],
            EchoEnvelope::default(),
            ChunkModel::new(selection.clone()),
        ),
    };
    let progress = progress::Run::begin(directory, manifest, &rolled);
    transcribe_tracks_with(directory, manifest, rolled, envelope, progress, |chunk| {
        model.transcribe_blocking_chunk(chunk)
    })
}

/// Transcribes both tracks again from their WAVs in `language` (Transcribe
/// meetings again), counting progress into `counters`. `cancel` stops it
/// between chunks.
pub(in crate::meeting) fn transcribe_again(
    directory: &Path,
    manifest: &MeetingManifest,
    selection: &TranscriptionSelection,
    language: Option<String>,
    counters: std::sync::Arc<progress::Counters>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<FinalTranscript> {
    crate::transcription::background_priority::deprioritize_background_thread();
    let mut model = match language {
        Some(language) => ChunkModel::in_language(selection.clone(), language),
        None => ChunkModel::new(selection.clone()),
    };
    let progress = progress::Run::into_sink(directory, manifest, counters);
    transcribe_tracks_with(
        directory,
        manifest,
        [None, None],
        EchoEnvelope::default(),
        progress,
        |chunk| {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return FinalChunk::Fatal(eyre!("cancelled"));
            }
            model.transcribe_blocking_chunk(chunk)
        },
    )
}

pub(super) fn transcribe_tracks_with(
    directory: &Path,
    manifest: &MeetingManifest,
    mut rolled: [Option<TrackTranscript>; 2],
    mut envelope: EchoEnvelope,
    mut progress: progress::Run,
    mut transcribe_chunk: impl FnMut(&Chunk) -> FinalChunk,
) -> Result<FinalTranscript> {
    let origin_ms = [
        manifest.system.first_arrival_us,
        manifest.microphone.first_arrival_us,
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or_default()
        / 1_000;
    let mut tracks = Vec::new();
    let mut total_succeeded_speech = 0_usize;
    let mut total_failed_chunks = 0_usize;
    let mut first_error: Option<color_eyre::Report> = None;
    let mut warnings = Vec::new();
    for (source, track) in [
        (MeetingSource::System, &manifest.system),
        (MeetingSource::Microphone, &manifest.microphone),
    ] {
        let track_origin_ms = track.first_arrival_us.unwrap_or_default() / 1_000;
        let transcript = match rolled[source_index(source)].take() {
            Some(transcript) => {
                if !transcript.entries.is_empty() {
                    total_succeeded_speech += 1;
                }
                transcript
            }
            None if track.samples == 0 => TrackTranscript::new(source, track_origin_ms),
            None => {
                envelope.clear(source);
                let outcome = transcribe_file_at(
                    |chunk| progress.after(chunk, transcribe_chunk(chunk)),
                    &directory.join(&track.file),
                    TrackTranscript::new(source, track_origin_ms),
                    track_origin_ms.saturating_sub(origin_ms),
                    &mut envelope,
                )?;
                progress.track_done(&directory.join(&track.file));
                total_succeeded_speech += outcome.succeeded_speech;
                total_failed_chunks += outcome.failed_chunks;
                if let Some(warning) = outcome.warning(source) {
                    warnings.push(warning);
                }
                if first_error.is_none() {
                    first_error = outcome.first_error;
                }
                outcome.transcript
            }
        };
        tracks.push(transcript);
    }
    if total_failed_chunks > 0 && total_succeeded_speech == 0 {
        return Err(first_error.unwrap_or_else(|| eyre!("transcription failed")));
    }
    let pairs = tracks
        .into_iter()
        .flat_map(|mut track| {
            let mut words = std::mem::take(&mut track.entry_words).into_iter();
            track
                .entries
                .into_iter()
                .map(move |entry| (entry, words.next().unwrap_or_default()))
        })
        .collect();
    let (entries, words, echo_suppressed) = join_timed_entries(pairs, origin_ms, &envelope);
    Ok(FinalTranscript {
        entries,
        words,
        echo_suppressed,
        warnings,
    })
}

/// Transcribes a track's WAV into `transcript`, a new one.
#[cfg(test)]
pub(super) fn transcribe_file(
    mut transcribe: impl FnMut(&Chunk) -> Result<SpokenTranscript>,
    path: &Path,
    transcript: TrackTranscript,
    envelope: &mut EchoEnvelope,
) -> Result<TrackTranscript> {
    let outcome = transcribe_file_at(
        |chunk| match transcribe(chunk) {
            Ok(spoken) => FinalChunk::Done(spoken),
            Err(error) => FinalChunk::Failed(error),
        },
        path,
        transcript,
        0,
        envelope,
    )?;
    if outcome.failed_chunks > 0 && outcome.succeeded_speech == 0 {
        return Err(outcome
            .first_error
            .unwrap_or_else(|| eyre!("transcription failed")));
    }
    Ok(outcome.transcript)
}

fn transcribe_file_at(
    mut transcribe: impl FnMut(&Chunk) -> FinalChunk,
    path: &Path,
    mut transcript: TrackTranscript,
    track_offset_ms: u64,
    envelope: &mut EchoEnvelope,
) -> Result<TrackTranscription> {
    let (source, origin_ms) = (transcript.source, transcript.origin_ms);
    let mut reader =
        WavReader::open(path).wrap_err_with(|| format!("could not read {}", path.display()))?;
    if reader.duration() == 0 {
        return Ok(TrackTranscription {
            transcript,
            succeeded_speech: 0,
            failed_chunks: 0,
            first_error: None,
        });
    }
    let source_rate = reader.spec().sample_rate;
    let mut resampler = StreamingResampler::new(source_rate).map_err(|error| eyre!(error))?;
    let mut chunker = Chunker::new(source);
    if source == MeetingSource::System
        && let Some(directory) = path.parent()
    {
        for at_ms in super::super::speakers::floor_transitions(directory) {
            if let Some(track_ms) = at_ms.checked_sub(track_offset_ms) {
                chunker.note_floor_handoff(ms_samples(track_ms));
            }
        }
    }
    let mut samples = reader.samples::<f32>();
    let mut block = Vec::with_capacity(source_rate as usize);
    let mut fed = 0;
    let mut succeeded_speech = 0_usize;
    let mut failed_chunks = 0_usize;
    let mut first_error: Option<color_eyre::Report> = None;
    let mut run_chunk = |chunk: Chunk, transcript: &mut TrackTranscript| -> Result<()> {
        match transcribe(&chunk) {
            FinalChunk::Silent => transcript.accept(&chunk, Transcript::default()),
            FinalChunk::Done(result) => {
                succeeded_speech += 1;
                transcript.accept_bounded(&chunk, result.transcript, result.speech_bounds);
            }
            FinalChunk::Failed(error) => {
                failed_chunks += 1;
                tracing::warn!(
                    ?source,
                    chunk_start_ms = samples_ms(chunk.start),
                    audio_ms = samples_ms(chunk.samples.len()),
                    error = %format!("{error:#}"),
                    "final meeting chunk failed; skipping chunk"
                );
                transcript.skip(&chunk);
                first_error.get_or_insert(error);
            }
            FinalChunk::Fatal(error) => return Err(error),
        }
        Ok(())
    };
    loop {
        block.clear();
        for sample in samples.by_ref().take(source_rate as usize) {
            block.push(sample?);
        }
        if block.is_empty() {
            break;
        }
        let samples = resampler.push(&block);
        envelope.push(source, origin_ms + samples_ms(fed), &samples, RATE as u32);
        fed += samples.len();
        for chunk in chunker.push(&samples) {
            run_chunk(chunk, &mut transcript)?;
        }
    }
    let tail = resampler.finish();
    envelope.push(source, origin_ms + samples_ms(fed), &tail, RATE as u32);
    for chunk in chunker.push(&tail) {
        run_chunk(chunk, &mut transcript)?;
    }
    if let Some(chunk) = chunker.finish() {
        run_chunk(chunk, &mut transcript)?;
    }
    transcript.finish();
    Ok(TrackTranscription {
        transcript,
        succeeded_speech,
        failed_chunks,
        first_error,
    })
}
