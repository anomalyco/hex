//! Meeting transcription. Each track streams through a 16 kHz resampler into
//! short pause-aware chunks that are transcribed at utility QoS whenever
//! dictation is idle: during the recording (rolling, which is also what the
//! Meetings pane and every in-call copy show) or from the WAV after Stop.
//! Hard cuts overlap and are deduplicated at the seam. The joined transcript
//! drops microphone utterances that echo the remote audio, and a Markdown
//! copy is published to the user's meeting folder.

use std::cell::OnceCell;
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, WrapErr, eyre};
#[cfg(debug_assertions)]
use hound::WavReader;
use serde::{Deserialize, Serialize};

use crate::dictation::StreamingResampler;
#[cfg(target_os = "macos")]
use crate::transcription::Transcriber;
#[cfg(not(target_os = "macos"))]
use crate::transcription::local_transcriber::LocalTranscriber as Transcriber;
use crate::transcription::models::TranscriptionSelection;
use crate::transcription::transcript::{Transcript, TranscriptSegment};

use super::chunk_level;
use super::echo::{EchoEnvelope, Signal};
use super::entry::WordTiming;
use super::speakers::{LiveCarryover, LiveNames};
use super::{
    AudioPacket, MeetingManifest, MeetingSource, TranscriptEntry, set_owner_only, sync_directory,
};

mod announcements;
mod chunker;
mod echo_words;
mod progress;
use announcements::is_call_announcement;
pub(super) use chunker::{CHUNK_OVERLAP, Chunk, Chunker, FloorTransitions, ms_samples};
pub(super) use echo_words::suppress_microphone_utterances;
pub use progress::snapshot as final_progress;

const RATE: usize = 16_000;
const FRAME: usize = RATE / 50;
/// About five minutes of one-second blocks for both sources.
const ROLLING_QUEUE_CAPACITY: usize = 600;
/// Chunks slower than this are logged.
const SLOW_CHUNK: Duration = Duration::from_secs(5);
/// A source whose untranscribed backlog exceeds this skips its oldest chunks;
/// the final transcript then rebuilds it from the WAV.
const MAX_PENDING_AUDIO: usize = RATE * 120;
const DICTATION_WAIT: Duration = Duration::from_secs(20);
/// Pause before retrying a chunk that dictation preempted.
const PREEMPTED_RETRY: Duration = Duration::from_millis(250);
/// Remote speech this far from a microphone turn can explain it: bleed is
/// near-instant, and the two tracks' chunk boundaries can place the same
/// moment a couple of seconds apart.
const ECHO_WINDOW_MS: u64 = 2_500;
/// Word-level segments closer than this are judged together.
const UTTERANCE_GAP_MS: u64 = 700;
const ECHO_SIMILARITY: f32 = 0.6;
/// A pause this long between timed words starts a new sentence.
const SENTENCE_PAUSE_MS: i64 = 600;
const SEAM_MAX_WORDS: usize = 12;
/// How far apart two chunks may place the same word and still splice on it.
const SEAM_ANCHOR_MS: i64 = 300;
/// How far the system source's capture may trail the microphone's before
/// microphone text stops waiting for it.
const SYSTEM_STALL_MS: u64 = 5_000;

pub(super) const ROLLING_FILE: &str = "transcript.rolling.ndjson";

/// One chunk's model output paired with the Silero VAD `[first_speech_ms,
/// last_speech_ms]` bounds measured before decoding.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct SpokenTranscript {
    pub(super) transcript: Transcript,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) speech_bounds: Option<(u64, u64)>,
}

impl From<Transcript> for SpokenTranscript {
    fn from(transcript: Transcript) -> Self {
        Self {
            transcript,
            speech_bounds: None,
        }
    }
}

enum ChunkSpeech {
    Silent,
    Audible(Option<(u64, u64)>),
}

/// Transcribes a chunk unless the speech detector finds no speech in it, and
/// preserves the detected `[first_speech_ms, last_speech_ms]` span so untimed
/// models clamp entries to actual spoken audio bounds.
#[cfg(any(debug_assertions, test))]
fn transcribe_speech(
    samples: &[f32],
    transcribe: impl FnOnce() -> Result<Transcript>,
) -> Result<SpokenTranscript> {
    let bounds = match speech_bounds(samples) {
        ChunkSpeech::Silent => return Ok(SpokenTranscript::default()),
        ChunkSpeech::Audible(bounds) => bounds,
    };
    Ok(SpokenTranscript {
        transcript: transcribe()?,
        speech_bounds: bounds,
    })
}

/// Runs Silero VAD once on `samples`: skips chunks with no detected speech, and
/// returns `[first_speech_ms, last_speech_ms]` when speech is present.
fn speech_bounds(samples: &[f32]) -> ChunkSpeech {
    use crate::transcription::speech_detector::{SpeechDetection, detect_speech};
    match detect_speech(samples) {
        SpeechDetection::Silent => {
            tracing::debug!(
                audio_ms = samples_ms(samples.len()),
                "skipped meeting chunk without detected speech"
            );
            ChunkSpeech::Silent
        }
        SpeechDetection::Unavailable => ChunkSpeech::Audible(None),
        SpeechDetection::Speech(range) => {
            let duration_ms = samples_ms(samples.len());
            let first_ms = samples_ms(range.start).min(duration_ms);
            let last_ms = (range.end as u64 * 1_000)
                .div_ceil(RATE as u64)
                .clamp(first_ms.saturating_add(1), duration_ms.max(1));
            ChunkSpeech::Audible(
                (duration_ms > 0 && last_ms > first_ms).then_some((first_ms, last_ms)),
            )
        }
    }
}

/// One source's entries in capture-clock milliseconds.
#[derive(Clone)]
pub(super) struct TrackTranscript {
    source: MeetingSource,
    origin_ms: u64,
    entries: Vec<TranscriptEntry>,
    /// Native word timings for each entry in `entries` when produced by a
    /// word-timed model; empty inner vectors for untimed models.
    entry_words: Vec<Vec<WordTiming>>,
    /// Timed words, in capture-clock milliseconds, of a sentence the next
    /// chunk can still change: one that runs into its overlap.
    words: Vec<TranscriptSegment>,
    /// Capture-clock time before which entries are final: the next chunk's
    /// seam replaces only entries that start after it.
    settled_ms: u64,
}

impl TrackTranscript {
    fn new(source: MeetingSource, origin_ms: u64) -> Self {
        Self {
            source,
            origin_ms,
            entries: Vec::new(),
            entry_words: Vec::new(),
            words: Vec::new(),
            settled_ms: origin_ms,
        }
    }

    fn accept(&mut self, chunk: &Chunk, transcript: Transcript) {
        self.accept_bounded(chunk, transcript, None);
    }

    /// Advances past a chunk that failed to transcribe without dropping words
    /// already captured from the previous chunk's overlap.
    pub(super) fn skip(&mut self, chunk: &Chunk) {
        self.finish();
        let chunk_ms = self.origin_ms + samples_ms(chunk.start);
        let duration_ms = samples_ms(chunk.samples.len());
        let next_seam = chunk_ms + duration_ms - samples_ms(chunk.tail) / 2;
        self.settled_ms = self.settled_ms.max(next_seam);
    }

    pub(super) fn accept_bounded(
        &mut self,
        chunk: &Chunk,
        transcript: Transcript,
        speech_bounds: Option<(u64, u64)>,
    ) {
        let chunk_ms = self.origin_ms + samples_ms(chunk.start);
        let duration_ms = samples_ms(chunk.samples.len());
        let next_seam = chunk_ms + duration_ms - samples_ms(chunk.tail) / 2;
        self.settled_ms = self.settled_ms.max(next_seam);
        let untimed = !transcript.segments.is_empty() || !transcript.text.trim().is_empty();
        if !transcript.words.is_empty() || (!untimed && !self.words.is_empty()) {
            self.accept_words(chunk, chunk_ms, duration_ms, transcript.words);
            self.publish_sentences(next_seam, chunk.tail == 0);
            return;
        }
        // A model without word timings (Apple Speech, Qwen3-ASR, Cohere) took over mid-track.
        self.finish();
        let segments = transcript.segments;
        // Untimed models report either zero-length bounds (Cohere) or a single
        // synthetic whole-clip placeholder spanning `0..audio_ms` (Qwen3-ASR).
        let whole_clip_placeholder = duration_ms > 0
            && segments.len() == 1
            && segments[0].start_ms <= 0
            && (segments[0].end_ms.max(0) as u64 + 20) >= duration_ms;
        let timed = |segment: &TranscriptSegment| {
            let start = (segment.start_ms.max(0) as u64).min(duration_ms);
            let end = (segment.end_ms.max(0) as u64).min(duration_ms);
            segment.text.trim().is_empty() || end > start
        };
        let segmented =
            !segments.is_empty() && !whole_clip_placeholder && segments.iter().all(timed);
        let text = if segmented || !transcript.text.trim().is_empty() {
            transcript.text
        } else {
            crate::transcription::cjk_spacing::join_pieces(
                segments.iter().map(|segment| segment.text.as_str()),
            )
        };
        let (untimed_start_ms, untimed_end_ms) = speech_bounds
            .and_then(|(first_ms, last_ms)| {
                let start = first_ms.min(duration_ms);
                let end = last_ms.min(duration_ms);
                (end > start).then_some((chunk_ms + start, chunk_ms + end))
            })
            .unwrap_or((chunk_ms, chunk_ms + duration_ms));
        let mut incoming: Vec<TranscriptEntry> = if segmented {
            segments
                .into_iter()
                .filter_map(|segment| {
                    let text = segment.text.trim().to_string();
                    let start = (segment.start_ms.max(0) as u64).min(duration_ms);
                    let end = (segment.end_ms.max(0) as u64).min(duration_ms);
                    (!text.is_empty() && end > start).then(|| {
                        TranscriptEntry::new(self.source, chunk_ms + start, chunk_ms + end, text)
                    })
                })
                .collect()
        } else {
            let text = text.trim();
            (!text.is_empty())
                .then(|| TranscriptEntry::new(self.source, untimed_start_ms, untimed_end_ms, text))
                .into_iter()
                .collect()
        };
        if chunk.overlap > 0 {
            if segmented {
                let seam = chunk_ms + samples_ms(chunk.overlap) / 2;
                self.entry_words.resize(self.entries.len(), Vec::new());
                let mut write = 0;
                for read in 0..self.entries.len() {
                    if self.entries[read].start_ms < seam {
                        if write != read {
                            self.entries.swap(write, read);
                            self.entry_words.swap(write, read);
                        }
                        write += 1;
                    }
                }
                self.entries.truncate(write);
                self.entry_words.truncate(write);
                incoming.retain(|entry| entry.start_ms >= seam);
            }
            if let (Some(previous), Some(first)) = (self.entries.last(), incoming.first_mut()) {
                first.text = strip_repeated_prefix(&previous.text, &first.text);
                if !segmented && speech_bounds.is_some() && first.start_ms < previous.start_ms {
                    first.start_ms = previous.start_ms;
                    first.end_ms = first.end_ms.max(first.start_ms + 1);
                }
            }
            incoming.retain(|entry| !entry.text.is_empty());
        }
        incoming.sort_by_key(|entry| entry.start_ms);
        let mut previous = self.entries.last().map_or(0, |entry| entry.start_ms);
        for entry in &mut incoming {
            entry.start_ms = entry.start_ms.max(previous);
            entry.end_ms = entry.end_ms.max(entry.start_ms + 1);
            previous = entry.start_ms;
        }
        self.entries.extend(incoming);
        self.entry_words.resize(self.entries.len(), Vec::new());
    }

    /// Joins a chunk's timed words at the seam word by word, so a sentence
    /// that runs across a hard cut keeps every word from one side or the
    /// other.
    fn accept_words(
        &mut self,
        chunk: &Chunk,
        chunk_ms: u64,
        duration_ms: u64,
        words: Vec<TranscriptSegment>,
    ) {
        let mut incoming = words
            .into_iter()
            .filter_map(|word| {
                let text = word.text.trim().to_string();
                let start = (word.start_ms.max(0) as u64).min(duration_ms);
                let end = (word.end_ms.max(0) as u64).clamp(start, duration_ms);
                (!text.is_empty()).then(|| TranscriptSegment {
                    start_ms: (chunk_ms + start) as i64,
                    end_ms: (chunk_ms + end) as i64,
                    text,
                })
            })
            .collect::<Vec<_>>();
        incoming.sort_by_key(|word| word.start_ms);
        if chunk.overlap > 0
            && let Some((kept, skipped)) =
                seam_anchor(&self.words, &incoming, chunk_ms, samples_ms(chunk.overlap))
        {
            self.words.truncate(kept);
            incoming.drain(..skipped);
        } else if chunk.overlap > 0 {
            let seam = (chunk_ms + samples_ms(chunk.overlap) / 2) as i64;
            self.words.retain(|word| word.start_ms < seam);
            incoming.retain(|word| word.start_ms >= seam);
            let previous = if self.words.is_empty() {
                self.entries
                    .last()
                    .map(|entry| entry.text.split_whitespace().map(normalize_word).collect())
                    .unwrap_or_default()
            } else {
                self.words
                    .iter()
                    .map(|word| normalize_word(&word.text))
                    .collect::<Vec<_>>()
            };
            let next = incoming
                .iter()
                .map(|word| normalize_word(&word.text))
                .collect::<Vec<_>>();
            incoming.drain(..repeated_prefix(&previous, &next));
        }
        let mut previous = self
            .words
            .last()
            .map(|word| word.start_ms)
            .unwrap_or_else(|| self.entries.last().map_or(0, |entry| entry.start_ms as i64));
        for word in &mut incoming {
            word.start_ms = word.start_ms.max(previous);
            word.end_ms = word.end_ms.max(word.start_ms);
            previous = word.start_ms;
        }
        self.words.extend(incoming);
    }

    /// Publishes every pending word, as when no chunk follows.
    fn finish(&mut self) {
        if let Some(end) = self.words.iter().map(|word| word.end_ms).max() {
            self.settled_ms = self.settled_ms.max(end as u64 + 1);
        }
        self.publish_sentences(self.settled_ms, true);
        if let Some(end) = self.entries.iter().map(|entry| entry.end_ms).max() {
            self.settled_ms = self.settled_ms.max(end + 1);
        }
    }

    /// Moves sentences no later chunk can change into the entries: every
    /// sentence when nothing overlaps the next chunk, else those wholly
    /// before `seam_ms` and closed by punctuation or a later sentence.
    fn publish_sentences(&mut self, seam_ms: u64, all: bool) {
        let seam_ms = seam_ms as i64;
        let groups = sentence_groups(&self.words);
        let published = if all {
            groups.len()
        } else {
            groups
                .iter()
                .enumerate()
                .take_while(|(index, group)| {
                    let before_seam = |word: &TranscriptSegment| word.start_ms < seam_ms;
                    self.words[group.start..group.end].iter().all(before_seam)
                        && (self.words[group.end - 1]
                            .text
                            .ends_with(['.', '?', '!', '。', '？', '！'])
                            || groups
                                .get(index + 1)
                                .is_some_and(|next| before_seam(&self.words[next.start])))
                })
                .count()
        };
        let end = groups
            .get(published)
            .map_or(self.words.len(), |group| group.start);
        let mut words = self.words.drain(..end).collect::<Vec<_>>();
        for group in groups.into_iter().take(published) {
            let group = words.drain(..group.len()).collect::<Vec<_>>();
            let end_ms = group.iter().map(|word| word.end_ms).max();
            let text = crate::transcription::cjk_spacing::join_pieces(
                group.iter().map(|word| word.text.as_str()),
            );
            let start_ms = group[0].start_ms.max(0) as u64;
            let timed = group
                .into_iter()
                .map(|word| WordTiming {
                    start_ms: word.start_ms.max(0) as u64,
                    end_ms: word.end_ms.max(0) as u64,
                    text: word.text,
                })
                .collect();
            self.entries.push(TranscriptEntry::new(
                self.source,
                start_ms,
                end_ms.unwrap_or_default().max(0) as u64,
                text,
            ));
            self.entry_words.push(timed);
        }
    }
}

/// Word ranges of each sentence in `words`: a sentence ends after sentence
/// punctuation or before a pause.
fn sentence_groups(words: &[TranscriptSegment]) -> Vec<std::ops::Range<usize>> {
    let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
    let mut group_max_end_ms = 0_i64;
    for (index, word) in words.iter().enumerate() {
        match groups.last_mut() {
            Some(group)
                if !words[group.end - 1]
                    .text
                    .ends_with(['.', '?', '!', '。', '？', '！'])
                    && word.start_ms.saturating_sub(group_max_end_ms) < SENTENCE_PAUSE_MS =>
            {
                group.end = index + 1;
                group_max_end_ms = group_max_end_ms.max(word.end_ms);
            }
            _ => {
                group_max_end_ms = word.end_ms;
                groups.push(index..index + 1);
            }
        }
    }
    groups
}

mod seam;
use seam::{
    normalize_word, repeated_prefix, seam_anchor, strip_repeated_prefix, tokens, tokens_match,
};

/// Drops microphone utterances that echo remote speech, which happens when
/// the call plays through speakers. An utterance is echo when the signal
/// says delayed system audio explains it, or when its words repeat
/// overlapping remote speech unless the signal shows local speech
/// (double-talk). `signal` classifies a microphone time span. Returns the
/// dropped count.
#[cfg(any(debug_assertions, test))]
pub(super) fn suppress_echo(
    entries: Vec<TranscriptEntry>,
    signal: impl Fn(u64, u64) -> Option<Signal>,
) -> (Vec<TranscriptEntry>, u64) {
    let (dropped, dropped_utterances) = suppress_echo_mask(&entries, signal);
    let kept = entries
        .into_iter()
        .zip(dropped)
        .filter_map(|(entry, dropped)| (!dropped).then_some(entry))
        .collect();
    (kept, dropped_utterances)
}

#[derive(Clone, Copy)]
pub(super) struct SystemEchoItem<'a> {
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    pub(super) max_end_ms: u64,
    pub(super) text: &'a str,
    pub(super) tokens: &'a OnceCell<Vec<String>>,
}

pub(super) struct CachedSystemEntry {
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    pub(super) max_end_ms: u64,
    text: String,
    tokens: OnceCell<Vec<String>>,
}

impl CachedSystemEntry {
    pub(super) fn new(entry: &TranscriptEntry, prev_max_end_ms: u64) -> Self {
        Self {
            start_ms: entry.start_ms,
            end_ms: entry.end_ms,
            max_end_ms: prev_max_end_ms.max(entry.end_ms),
            text: entry.text.clone(),
            tokens: OnceCell::new(),
        }
    }

    pub(super) fn as_item(&self) -> SystemEchoItem<'_> {
        SystemEchoItem {
            start_ms: self.start_ms,
            end_ms: self.end_ms,
            max_end_ms: self.max_end_ms,
            text: &self.text,
            tokens: &self.tokens,
        }
    }
}

#[cfg(any(debug_assertions, test))]
fn suppress_echo_mask(
    entries: &[TranscriptEntry],
    signal: impl Fn(u64, u64) -> Option<Signal>,
) -> (Vec<bool>, u64) {
    suppress_echo_iter(entries.iter(), entries.len(), signal)
}

fn suppress_echo_iter<'a>(
    entries: impl Iterator<Item = &'a TranscriptEntry> + Clone,
    len: usize,
    signal: impl Fn(u64, u64) -> Option<Signal>,
) -> (Vec<bool>, u64) {
    let mut sys_refs = entries
        .clone()
        .filter(|entry| entry.source == MeetingSource::System)
        .collect::<Vec<_>>();
    if !sys_refs.windows(2).all(|w| w[0].start_ms <= w[1].start_ms) {
        sys_refs.sort_by_key(|entry| entry.start_ms);
    }
    let cells: Vec<OnceCell<Vec<String>>> = (0..sys_refs.len()).map(|_| OnceCell::new()).collect();
    let mut running_end = 0_u64;
    let system: Vec<SystemEchoItem<'_>> = sys_refs
        .into_iter()
        .zip(&cells)
        .map(|(entry, tokens)| {
            running_end = running_end.max(entry.end_ms);
            SystemEchoItem {
                start_ms: entry.start_ms,
                end_ms: entry.end_ms,
                max_end_ms: running_end,
                text: &entry.text,
                tokens,
            }
        })
        .collect();
    let mut microphone = entries
        .enumerate()
        .filter(|(_, entry)| entry.source == MeetingSource::Microphone)
        .collect::<Vec<_>>();
    microphone.sort_by_key(|(_, entry)| entry.start_ms);
    suppress_microphone_utterances(len, microphone, &system, signal)
}

/// Removes echo from both sources' entries, then moves them onto the
/// meeting timeline. Entries and the envelope share the capture clock.
#[cfg(test)]
fn join_entries(
    entries: Vec<TranscriptEntry>,
    origin_ms: u64,
    envelope: &EchoEnvelope,
) -> (Vec<TranscriptEntry>, u64) {
    let pairs = entries
        .into_iter()
        .map(|entry| (entry, Vec::new()))
        .collect();
    let (entries, _, dropped) = join_timed_entries(pairs, origin_ms, envelope);
    (entries, dropped)
}

fn join_timed_entries(
    mut pairs: Vec<(TranscriptEntry, Vec<WordTiming>)>,
    origin_ms: u64,
    envelope: &EchoEnvelope,
) -> (Vec<TranscriptEntry>, Vec<Vec<WordTiming>>, u64) {
    pairs.sort_by_key(|(entry, _)| entry.start_ms);
    let (dropped, count) = suppress_echo_iter(
        pairs.iter().map(|(entry, _)| entry),
        pairs.len(),
        |start, end| envelope.assess(start, end),
    );
    let mut entries = Vec::new();
    let mut words = Vec::new();
    for ((mut entry, mut entry_words), is_dropped) in pairs.into_iter().zip(dropped) {
        if is_dropped {
            continue;
        }
        entry.start_ms = entry.start_ms.saturating_sub(origin_ms);
        entry.end_ms = entry.end_ms.saturating_sub(origin_ms);
        // A call app's spoken start announcement is nobody's speech.
        if is_call_announcement(entry.source, entry.start_ms, &entry.text) {
            continue;
        }
        for word in &mut entry_words {
            word.start_ms = word.start_ms.saturating_sub(origin_ms);
            word.end_ms = word.end_ms.saturating_sub(origin_ms);
        }
        entries.push(entry);
        words.push(entry_words);
    }
    (entries, words, count)
}

fn samples_ms(samples: usize) -> u64 {
    samples as u64 * 1_000 / RATE as u64
}

fn source_index(source: MeetingSource) -> usize {
    match source {
        MeetingSource::System => 0,
        MeetingSource::Microphone => 1,
    }
}

fn wait_for_dictation() {
    let started = Instant::now();
    while crate::transcription::engine::dictation_busy()
        && !crate::desktop::process_exit::quitting()
        && started.elapsed() < DICTATION_WAIT
    {
        thread::sleep(Duration::from_millis(50));
    }
}

/// Transcribes meeting chunks. In the app this borrows the dictation
/// engine's loaded model between dictations, at utility QoS, so a meeting
/// never loads a second copy. A process without an engine, such as the CLI,
/// loads its own.
pub(super) struct ChunkModel {
    selection: TranscriptionSelection,
    owned: Option<Transcriber>,
    unavailable: bool,
    /// Transcribe meetings again: the language this run uses instead of
    /// dictation's, on the same model.
    language: Option<String>,
}

enum Chunked {
    Done(SpokenTranscript),
    /// A dictation request or live stream came first; retry once it is idle.
    Preempted,
    /// No model could be loaded.
    Unavailable(color_eyre::Report),
}

impl ChunkModel {
    pub(super) fn new(selection: TranscriptionSelection) -> Self {
        Self {
            selection,
            owned: None,
            unavailable: false,
            language: None,
        }
    }

    /// A model that runs in `language` rather than dictation's.
    pub(super) fn in_language(selection: TranscriptionSelection, language: String) -> Self {
        Self {
            language: Some(language),
            ..Self::new(selection)
        }
    }

    /// Fails with the chunk's own transcription error. A chunk without
    /// detected speech returns an empty transcript without the model.
    fn transcribe(&mut self, samples: &[f32]) -> Result<Chunked> {
        if crate::desktop::process_exit::quitting() {
            return Ok(Chunked::Unavailable(eyre!("Hex is quitting")));
        }
        let speech_bounds = match speech_bounds(samples) {
            ChunkSpeech::Silent => return Ok(Chunked::Done(SpokenTranscript::default())),
            ChunkSpeech::Audible(bounds) => bounds,
        };
        self.transcribe_audible(samples, speech_bounds)
    }

    fn transcribe_audible(
        &mut self,
        samples: &[f32],
        speech_bounds: Option<(u64, u64)>,
    ) -> Result<Chunked> {
        // Quitting drops the dictation engine; a model loaded now would
        // outlast the drain.
        if crate::desktop::process_exit::quitting() {
            return Ok(Chunked::Unavailable(eyre!("Hex is quitting")));
        }
        let engine = crate::transcription::engine::TranscriptionEngine::shared();
        if let Some(engine) = &engine
            && let Some(result) =
                Self::transcribe_shared(engine, samples, speech_bounds, self.language.clone())
        {
            self.owned = None;
            return result;
        }
        // In the app, follow dictation's current choice, such as Apple Speech.
        let mut selection = if engine.is_some() {
            crate::app_settings::transcription_selection().1
        } else {
            self.selection.clone()
        };
        if let Some(language) = &self.language {
            selection.language.clone_from(language);
        }
        drop(engine);
        if self
            .owned
            .as_ref()
            .is_some_and(|model| !model.matches_selection(&selection))
        {
            self.owned = None;
            self.unavailable = false;
        }
        if self.unavailable {
            return Ok(Chunked::Unavailable(eyre!(
                "meeting transcriber is unavailable"
            )));
        }
        if crate::desktop::process_exit::quitting() {
            return Ok(Chunked::Unavailable(eyre!("Hex is quitting")));
        }
        let model = match load_model(&mut self.owned, &selection) {
            Ok(model) => model,
            Err(error) => {
                self.unavailable = true;
                return Ok(Chunked::Unavailable(error));
            }
        };
        model
            .transcribe_segments(samples.to_vec())
            .map(|transcript| {
                Chunked::Done(SpokenTranscript {
                    transcript,
                    speech_bounds,
                })
            })
    }

    /// `None` when the engine has no GGUF model loaded.
    fn transcribe_shared(
        engine: &crate::transcription::engine::TranscriptionEngine,
        samples: &[f32],
        speech_bounds: Option<(u64, u64)>,
        language: Option<String>,
    ) -> Option<Result<Chunked>> {
        let samples = samples.to_vec();
        enum Shared {
            Busy,
            NoModel,
            Ran(Result<Transcript>),
        }
        let ran = engine.background(move |model| {
            // A capture that began after the meeting checked comes first.
            if crate::transcription::engine::dictation_busy() {
                return Shared::Busy;
            }
            match engine_model(model) {
                Some(transcriber) => Shared::Ran(
                    crate::transcription::background_priority::at_background_priority(|| {
                        match &language {
                            Some(language) => transcriber.transcribe_segments_in(samples, language),
                            None => transcriber.transcribe_segments(samples),
                        }
                    }),
                ),
                None => Shared::NoModel,
            }
        });
        match ran {
            Ok(None | Some(Shared::Busy)) => Some(Ok(Chunked::Preempted)),
            Ok(Some(Shared::Ran(result))) => Some(result.map(|transcript| {
                Chunked::Done(SpokenTranscript {
                    transcript,
                    speech_bounds,
                })
            })),
            Ok(Some(Shared::NoModel)) | Err(_) => None,
        }
    }

    /// Transcribes `chunk`, waiting out dictation as often as it preempts,
    /// distinguishing silent chunks, single-chunk decode errors, and fatal
    /// model/quit failures.
    fn transcribe_blocking_chunk(&mut self, chunk: &Chunk) -> FinalChunk {
        if chunk.is_silent() {
            return FinalChunk::Silent;
        }
        if crate::desktop::process_exit::quitting() {
            return FinalChunk::Fatal(eyre!("Hex is quitting"));
        }
        let speech_bounds = match speech_bounds(&chunk.samples) {
            ChunkSpeech::Silent => return FinalChunk::Silent,
            ChunkSpeech::Audible(bounds) => bounds,
        };
        loop {
            wait_for_dictation();
            match self.transcribe_audible(&chunk.samples, speech_bounds) {
                Ok(Chunked::Done(spoken)) => return FinalChunk::Done(spoken),
                Ok(Chunked::Preempted) => thread::sleep(PREEMPTED_RETRY),
                Ok(Chunked::Unavailable(error)) => return FinalChunk::Fatal(error),
                Err(error) if crate::desktop::process_exit::quitting() => {
                    return FinalChunk::Fatal(error);
                }
                Err(error) => return FinalChunk::Failed(error),
            }
        }
    }
}

/// The engine's model when meetings can share it. Apple Speech runs outside
/// this process, so a meeting keeps its own rather than queue dictation
/// behind it.
#[cfg(target_os = "macos")]
fn engine_model(model: &mut crate::transcription::engine::Model) -> Option<&mut Transcriber> {
    match model.active() {
        Some(transcriber @ Transcriber::Gguf(_)) => Some(transcriber),
        _ => None,
    }
}

#[cfg(not(target_os = "macos"))]
fn engine_model(model: &mut crate::transcription::engine::Model) -> Option<&mut Transcriber> {
    Some(model)
}

/// What the rolling worker transcribes chunks with: [`ChunkModel`], or a
/// fake in tests.
trait ChunkTranscriber {
    /// `chunk.start` is the chunk's 16 kHz offset in its track.
    fn transcribe_chunk(&mut self, chunk: &Chunk) -> Result<Chunked>;
}

impl ChunkTranscriber for ChunkModel {
    fn transcribe_chunk(&mut self, chunk: &Chunk) -> Result<Chunked> {
        self.transcribe(&chunk.samples)
    }
}

fn load_model<'a>(
    model: &'a mut Option<Transcriber>,
    selection: &TranscriptionSelection,
) -> Result<&'a mut Transcriber> {
    if model.is_none() {
        #[cfg(test)]
        tests::MODEL_LOADS.fetch_add(1, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        let loaded = Transcriber::load_selection(selection)?;
        #[cfg(not(target_os = "macos"))]
        let loaded = Transcriber::load(selection)?;
        *model = Some(loaded);
    }
    model
        .as_mut()
        .ok_or_else(|| eyre!("meeting transcriber is unavailable"))
}

struct RollingTrack {
    resampler: Option<StreamingResampler>,
    sample_rate: u32,
    chunker: Chunker,
    floor_transitions: FloorTransitions,
    /// 16 kHz track offset where the current chunker began, after any gap.
    base: usize,
    transcript: TrackTranscript,
    /// 16 kHz samples of the track so far, gaps included.
    fed: usize,
    /// Track position, in source samples, expected of the next packet.
    next_position: u64,
    /// Untranscribed 16 kHz samples queued for this track.
    pending: usize,
    failed: bool,
    consecutive_failures: usize,
    skipped_chunks: usize,
}

impl RollingTrack {
    fn sync_floor_handoffs(&mut self) {
        if self.transcript.source != MeetingSource::System {
            return;
        }
        let system_origin_ms = self.transcript.origin_ms;
        let base = self.base;
        let chunker = &mut self.chunker;
        self.floor_transitions
            .drain_system_samples(system_origin_ms, base, |sample| {
                chunker.note_floor_handoff(sample);
            });
    }

    fn poll_floor_handoffs(&mut self, index: usize, pending: &mut VecDeque<(usize, Chunk)>) {
        self.sync_floor_handoffs();
        for mut chunk in self.chunker.drain_ready() {
            chunk.start += self.base;
            self.pending += chunk.samples.len();
            pending.push_back((index, chunk));
        }
    }

    fn push(
        &mut self,
        index: usize,
        samples: &[f32],
        envelope: &mut EchoEnvelope,
        pending: &mut VecDeque<(usize, Chunk)>,
    ) {
        self.sync_floor_handoffs();
        envelope.push(
            self.transcript.source,
            self.transcript.origin_ms + samples_ms(self.fed),
            samples,
            RATE as u32,
        );
        self.fed += samples.len();
        for mut chunk in self.chunker.push(samples) {
            chunk.start += self.base;
            self.pending += chunk.samples.len();
            pending.push_back((index, chunk));
        }
    }

    /// Queues the rest of the audio, as at Stop or before a gap.
    fn end(
        &mut self,
        index: usize,
        envelope: &mut EchoEnvelope,
        pending: &mut VecDeque<(usize, Chunk)>,
    ) {
        let tail = self
            .resampler
            .take()
            .map(StreamingResampler::finish)
            .unwrap_or_default();
        self.push(index, &tail, envelope, pending);
        if let Some(mut chunk) = self.chunker.finish() {
            chunk.start += self.base;
            self.pending += chunk.samples.len();
            pending.push_back((index, chunk));
        }
    }
}

/// Transcribes short chunks while the meeting is still recording. Its
/// snapshot is the in-call transcript, and the final transcript reuses it
/// shortly after Stop.
pub(super) struct Rolling {
    sender: Option<SyncSender<AudioPacket>>,
    incomplete: Arc<[AtomicBool; 2]>,
    floor_transitions: FloorTransitions,
    worker: JoinHandle<(RollingOutcome, LiveCarryover)>,
}

pub(super) struct RollingFeed {
    sender: SyncSender<AudioPacket>,
    incomplete: Arc<[AtomicBool; 2]>,
    /// Per-source audio gathered into blocks of about a second, so the
    /// bounded queue holds minutes of audio rather than ScreenCaptureKit's
    /// many small packets.
    blocks: [Option<AudioPacket>; 2],
}

impl RollingFeed {
    /// Forwards without blocking. A full queue skips that block: the source
    /// continues after the gap, and the final pass rebuilds it from its WAV.
    pub(super) fn offer(&mut self, packet: &AudioPacket) {
        let index = source_index(packet.source);
        if self.blocks[index].as_ref().is_some_and(|block| {
            block.sample_rate != packet.sample_rate
                || block.position + block.samples.len() as u64 != packet.position
        }) {
            self.send(index);
        }
        let block = self.blocks[index].get_or_insert_with(|| AudioPacket {
            source: packet.source,
            pts_us: packet.pts_us,
            arrival_us: packet.arrival_us,
            position: packet.position,
            sample_rate: packet.sample_rate,
            samples: Vec::with_capacity(packet.sample_rate as usize),
            resumed: false,
        });
        block.samples.extend_from_slice(&packet.samples);
        if block.samples.len() >= block.sample_rate as usize {
            self.send(index);
        }
    }

    /// Sends partial blocks; call once capture ends.
    pub(super) fn flush(&mut self) {
        self.send(0);
        self.send(1);
    }

    fn send(&mut self, index: usize) {
        let Some(block) = self.blocks[index].take() else {
            return;
        };
        let source = block.source;
        if self.sender.try_send(block).is_err()
            && !self.incomplete[index].swap(true, Ordering::Relaxed)
        {
            tracing::warn!(
                ?source,
                "rolling meeting transcription fell behind; skipping audio"
            );
        }
    }
}

pub(super) struct RollingOutcome {
    tracks: [Option<TrackTranscript>; 2],
    envelope: EchoEnvelope,
    model: ChunkModel,
}

impl Rolling {
    pub(super) fn start(
        directory: PathBuf,
        selection: TranscriptionSelection,
        names: LiveNames,
    ) -> Self {
        let (sender, receiver) = mpsc::sync_channel(ROLLING_QUEUE_CAPACITY);
        let incomplete = Arc::new([AtomicBool::new(false), AtomicBool::new(false)]);
        let floor_transitions = FloorTransitions::default();
        let worker_incomplete = incomplete.clone();
        let worker_transitions = floor_transitions.clone();
        let worker = thread::Builder::new()
            .name("meeting-transcription".into())
            .spawn(move || {
                run_rolling(
                    &directory,
                    &selection,
                    receiver,
                    &worker_incomplete,
                    names,
                    worker_transitions,
                )
            })
            .expect("meeting transcription thread must start");
        Self {
            sender: Some(sender),
            incomplete,
            floor_transitions,
            worker,
        }
    }

    #[cfg_attr(
        target_os = "linux",
        allow(dead_code, reason = "the speaker reader is macOS and Windows only")
    )]
    pub(super) fn floor_transitions(&self) -> FloorTransitions {
        self.floor_transitions.clone()
    }

    pub(super) fn feed(&mut self) -> Option<RollingFeed> {
        Some(RollingFeed {
            sender: self.sender.take()?,
            incomplete: self.incomplete.clone(),
            blocks: [None, None],
        })
    }

    /// Waits for the worker after the capture writer dropped its feed.
    pub(super) fn finish(mut self) -> Option<(RollingOutcome, LiveCarryover)> {
        self.sender.take();
        self.worker.join().ok()
    }
}

mod rolling;
mod rolling_cache;
#[cfg(test)]
pub(in crate::meeting) use rolling::bench_four_hour_rolling_with_namer;
use rolling::run_rolling;
#[cfg(test)]
use rolling::{ingest, rolling_view_timed, transcribe_pending};

/// Why the in-call transcript stopped, beside the meeting's manifest. The
/// final transcript is still made from the recording after Stop.
pub(super) const ERROR_FILE: &str = "transcript.rolling.error.txt";

/// Meeting-timeline milliseconds through which each source's rolling
/// transcript is final.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct RollingCoverage {
    pub system: Option<u64>,
    pub microphone: Option<u64>,
}

/// One line of the rolling snapshot: its coverage, then its entries.
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
pub(super) enum RollingLine {
    Coverage { covered_ms: RollingCoverage },
    Entry(TranscriptEntry),
}

/// The rolling snapshot as the Meetings pane reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct RollingView {
    pub entries: Vec<TranscriptEntry>,
    pub covered_ms: RollingCoverage,
}

impl FromIterator<RollingLine> for RollingView {
    fn from_iter<I: IntoIterator<Item = RollingLine>>(lines: I) -> Self {
        let mut view = Self::default();
        for line in lines {
            match line {
                RollingLine::Coverage { covered_ms } => view.covered_ms = covered_ms,
                RollingLine::Entry(entry) => view.entries.push(entry),
            }
        }
        view
    }
}

/// The joined rolling transcript, with only entries no later chunk can
/// replace. A microphone entry is published only once the system track is
/// transcribed through its end, so echo is judged against the remote words
/// regardless of which chunk finished first. A system track that stopped
/// advancing is not waited for. Microphone entries through
/// `microphone_shown_ms` were already shown and stay shown.
#[cfg(test)]
fn rolling_view(
    tracks: [Option<&TrackTranscript>; 2],
    system_advancing: bool,
    microphone_shown_ms: u64,
    envelope: &EchoEnvelope,
) -> RollingView {
    rolling_view_timed(tracks, system_advancing, microphone_shown_ms, envelope).0
}

mod finalize;
use finalize::FinalChunk;
// Only the macOS-only replay tests drive the whole-clip path directly.
#[cfg(all(test, target_os = "macos"))]
pub(super) use finalize::transcribe;
pub(super) use finalize::transcribe_again;
pub(super) use finalize::transcribe_timed;
#[cfg(test)]
use finalize::{transcribe_file, transcribe_tracks_with};
pub(super) use progress::Counters;

mod reader;
pub use reader::TranscriptReader;

/// Debug CLI `hex meeting echo <dir>`: replays a recording's tracks and
/// reports how many microphone lines echo suppression keeps, before (words
/// only, one entry per model segment) and after (signal plus words, one
/// entry per sentence). The microphone is placed `microphone_offset_ms`
/// after the system track when the manifest has no arrival times.
#[cfg(debug_assertions)]
pub(super) fn echo_report(
    directory: &Path,
    microphone_offset_ms: Option<u64>,
    transcribe: bool,
) -> Result<String> {
    use std::fmt::Write as _;

    let manifest = super::read_manifest(directory).ok();
    if manifest
        .as_ref()
        .is_some_and(|manifest| manifest.audio_removed_at_ms.is_some())
    {
        return Err(eyre!("this meeting's audio was deleted"));
    }
    let offset_ms = microphone_offset_ms.unwrap_or_else(|| {
        manifest
            .as_ref()
            .and_then(|manifest| {
                Some(
                    manifest
                        .microphone
                        .first_arrival_us?
                        .saturating_sub(manifest.system.first_arrival_us?)
                        / 1_000,
                )
            })
            .unwrap_or_default()
    });
    let sources = [
        (MeetingSource::System, 0, directory.join("system.wav")),
        (
            MeetingSource::Microphone,
            offset_ms,
            directory.join("microphone.wav"),
        ),
    ];
    let mut envelope = EchoEnvelope::default();
    let mut report = String::new();
    let mut model = None;
    let selection = transcribe.then(|| crate::app_settings::transcription_selection().1);
    let mut old_entries = Vec::new();
    let mut new_entries = Vec::new();
    for (source, origin_ms, path) in &sources {
        let mut reader =
            WavReader::open(path).wrap_err_with(|| format!("could not read {}", path.display()))?;
        let rate = reader.spec().sample_rate;
        let mut resampler = StreamingResampler::new(rate).map_err(|error| eyre!(error))?;
        let mut chunker = Chunker::new(*source);
        let mut old_track = TrackTranscript::new(*source, *origin_ms);
        let mut new_track = TrackTranscript::new(*source, *origin_ms);
        let mut fed = 0;
        let samples = reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?;
        let mut chunks = Vec::new();
        for block in samples.chunks(rate as usize) {
            let resampled = resampler.push(block);
            envelope.push(
                *source,
                origin_ms + samples_ms(fed),
                &resampled,
                RATE as u32,
            );
            fed += resampled.len();
            chunks.extend(chunker.push(&resampled));
        }
        let tail = resampler.finish();
        envelope.push(*source, origin_ms + samples_ms(fed), &tail, RATE as u32);
        chunks.extend(chunker.push(&tail));
        chunks.extend(chunker.finish());
        if let Some(selection) = &selection {
            for chunk in chunks {
                let spoken = transcribe_speech(&chunk.samples, || {
                    load_model(&mut model, selection)?.transcribe_segments(chunk.samples.clone())
                })?;
                old_track.accept_bounded(
                    &chunk,
                    Transcript {
                        words: Vec::new(),
                        ..spoken.transcript.clone()
                    },
                    spoken.speech_bounds,
                );
                new_track.accept_bounded(&chunk, spoken.transcript, spoken.speech_bounds);
            }
        }
        new_track.finish();
        old_entries.extend(old_track.entries);
        new_entries.extend(new_track.entries);
    }

    if transcribe {
        let count = |entries: &[TranscriptEntry]| {
            entries
                .iter()
                .filter(|entry| entry.source == MeetingSource::Microphone)
                .count()
        };
        let (old_kept, old_dropped) = suppress_echo(old_entries.clone(), |_, _| None);
        let (new_kept, new_dropped) = suppress_echo(new_entries.clone(), |start, end| {
            envelope.assess(start, end)
        });
        let (words_kept, _) = suppress_echo(new_entries.clone(), |_, _| None);
        writeln!(
            report,
            "final: before {} of {} You entries kept ({old_dropped} dropped); sentences with \
             words only {} of {}; after {} of {} kept ({new_dropped} dropped)",
            count(&old_kept),
            count(&old_entries),
            count(&words_kept),
            count(&new_entries),
            count(&new_kept),
            count(&new_entries),
        )?;
        let mut sorted = new_entries.clone();
        sorted.sort_by_key(|entry| entry.start_ms);
        for entry in sorted {
            let kept = new_kept.contains(&entry);
            let signal = (entry.source == MeetingSource::Microphone)
                .then(|| envelope.assess(entry.start_ms, entry.end_ms));
            writeln!(
                report,
                "  {} {:>6} {:<5} {:<6} {}",
                if kept { "KEEP" } else { "drop" },
                entry.start_ms,
                super::Labels::default().of(&entry),
                match signal {
                    Some(Some(Signal::Bleed)) => "bleed",
                    Some(Some(Signal::Local)) => "local",
                    Some(None) => "?",
                    None => "",
                },
                entry.text
            )?;
        }
    }
    Ok(report)
}

pub(super) mod local_time;
pub(super) use local_time::LocalTime;

/// Writes the user-facing Markdown copy without replacing an existing file.
/// `separate_notes` is Separate notes file: the transcript becomes
/// `<stem>.transcript.md` and its stem stays free for the notes file.
pub(super) fn export_markdown(
    folder: &Path,
    manifest: &MeetingManifest,
    entries: &[TranscriptEntry],
    separate_notes: bool,
) -> Result<PathBuf> {
    fs::create_dir_all(folder)
        .wrap_err_with(|| format!("could not create {}", folder.display()))?;
    let stem = super::export_name::file_stem(manifest, &super::display_title(manifest));
    let path = super::notes_file::export_path(folder, &stem, separate_notes)?;
    let name = path
        .file_name()
        .ok_or_else(|| eyre!("{} has no name", path.display()))?;
    let temporary = folder.join(format!(".{}.tmp", name.to_string_lossy()));
    let written = (|| -> Result<()> {
        let mut file = File::create(&temporary)?;
        file.write_all(super::markdown::render_document(manifest, entries).as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) =
        written.and_then(|()| crate::durable::rename_atomic(&temporary, &path).map_err(Into::into))
    {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    sync_directory(folder)?;
    Ok(path)
}

/// One transcribed chunk, cached by the opt-in meeting replay so echo
/// suppression can be re-evaluated without the model.
#[cfg(test)]
#[derive(Deserialize, Serialize)]
pub(super) struct ReplayChunk {
    start: usize,
    overlap: usize,
    #[serde(default)]
    tail: usize,
    len: usize,
    transcript: Transcript,
    #[serde(default)]
    speech_bounds: Option<(u64, u64)>,
}

/// Resamples a whole track to 16 kHz, as the rolling worker does.
#[cfg(test)]
pub(super) fn replay_resample(rate: u32, samples: &[f32]) -> Vec<f32> {
    let mut resampler = StreamingResampler::new(rate).unwrap();
    let mut resampled = samples
        .chunks(rate as usize)
        .flat_map(|block| resampler.push(block))
        .collect::<Vec<_>>();
    resampled.extend(resampler.finish());
    resampled
}

#[cfg(test)]
pub(super) fn replay_transcribe(
    model: &mut Transcriber,
    source: MeetingSource,
    audio: &[f32],
) -> Vec<ReplayChunk> {
    let mut chunker = Chunker::new(source);
    let mut chunks = audio
        .chunks(RATE)
        .flat_map(|block| chunker.push(block))
        .collect::<Vec<_>>();
    chunks.extend(chunker.finish());
    chunks
        .into_iter()
        .map(|chunk| {
            let spoken = transcribe_speech(&chunk.samples, || {
                model.transcribe_segments(chunk.samples.clone())
            })
            .unwrap();
            ReplayChunk {
                start: chunk.start,
                overlap: chunk.overlap,
                tail: chunk.tail,
                len: chunk.samples.len(),
                transcript: spoken.transcript,
                speech_bounds: spoken.speech_bounds,
            }
        })
        .collect()
}

/// The track as rolling transcription had it once audio through
/// `through_ms` was transcribed, on a timeline starting at zero.
#[cfg(test)]
pub(super) fn replay_track(
    source: MeetingSource,
    chunks: &[ReplayChunk],
    through_ms: u64,
) -> TrackTranscript {
    let mut track = TrackTranscript::new(source, 0);
    for cached in chunks {
        if samples_ms(cached.start + cached.len) > through_ms {
            break;
        }
        let chunk = Chunk {
            start: cached.start,
            overlap: cached.overlap,
            tail: cached.tail,
            samples: vec![0.0; cached.len],
        };
        track.accept_bounded(&chunk, cached.transcript.clone(), cached.speech_bounds);
    }
    track
}

#[cfg(test)]
pub(super) fn replay_envelope(system: &[f32], microphone: &[f32]) -> EchoEnvelope {
    let mut envelope = EchoEnvelope::default();
    for (source, audio) in [
        (MeetingSource::System, system),
        (MeetingSource::Microphone, microphone),
    ] {
        for (index, block) in audio.chunks(RATE).enumerate() {
            envelope.push(source, index as u64 * 1_000, block, RATE as u32);
        }
    }
    envelope
}

/// What the pane shows from rolling transcription, the final transcript,
/// and every entry before echo suppression.
#[cfg(test)]
pub(super) fn replay_views(
    system: &TrackTranscript,
    microphone: &TrackTranscript,
    envelope: &EchoEnvelope,
) -> (RollingView, Vec<TranscriptEntry>, Vec<TranscriptEntry>) {
    let view = rolling_view([Some(system), Some(microphone)], true, 0, envelope);
    let entries = system
        .entries
        .iter()
        .chain(&microphone.entries)
        .cloned()
        .collect::<Vec<_>>();
    let (kept, _) = join_entries(entries.clone(), 0, envelope);
    (view, kept, entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(source: MeetingSource, start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
        TranscriptEntry::new(source, start_ms, end_ms, text)
    }

    fn speech(seconds: usize) -> Vec<f32> {
        crate::transcription::pause_segmenter::tests::utterance(&[(seconds * 1_000, 0)], -70.0)
    }

    fn chunks_of(audio: &[f32], block: usize) -> Vec<Chunk> {
        // Chunk shape does not depend on the track; these tests compare the
        // samples as captured, so they chunk the system track.
        let mut chunker = Chunker::new(MeetingSource::System);
        let mut chunks = audio
            .chunks(block)
            .flat_map(|block| chunker.push(block))
            .collect::<Vec<_>>();
        chunks.extend(chunker.finish());
        chunks
    }

    #[test]
    fn continuous_speech_is_hard_cut_with_overlap_and_covers_every_sample() {
        let audio = speech(33);
        let chunks = chunks_of(&audio, 4_410);
        let spans = chunks
            .iter()
            .map(|chunk| {
                (
                    chunk.start / RATE,
                    chunk.overlap / RATE,
                    chunk.samples.len() / RATE,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(spans, [(0, 0, 14), (12, 2, 16), (26, 2, 7)]);
        assert_eq!(
            chunks
                .iter()
                .map(|chunk| chunk.tail / RATE)
                .collect::<Vec<_>>(),
            [2, 2, 0]
        );
        let covered: usize = chunks
            .iter()
            .map(|chunk| chunk.samples.len() - chunk.overlap)
            .sum();
        assert_eq!(covered, audio.len());
        for chunk in &chunks {
            assert_eq!(
                chunk.samples[..],
                audio[chunk.start..chunk.start + chunk.samples.len()]
            );
        }
    }

    #[test]
    fn chunks_end_at_the_first_pause_after_the_target_length() {
        let audio = crate::transcription::pause_segmenter::tests::utterance(
            &[(4_000, 800), (3_000, 800), (5_000, 800), (2_000, 0)],
            -70.0,
        );
        let chunks = chunks_of(&audio, 1_024);
        assert_eq!(
            chunks.len(),
            2,
            "{:?}",
            chunks.iter().map(|c| c.start).collect::<Vec<_>>()
        );
        assert_eq!(chunks[0].overlap, 0);
        assert_eq!(chunks[1].overlap, 0);
        assert_eq!(chunks[0].tail, 0);
        // The cut in the 4 s pause is too early; the pause at 7.8 s crosses 8 s
        // (`LONG_PIECE`), so 480 ms completes at 8.28 s and cuts at 8.04 s.
        assert_eq!(chunks[1].start * 1_000 / RATE, 8_040);
    }

    #[test]
    fn short_recordings_become_one_chunk_and_silence_tails_are_dropped() {
        let chunks = chunks_of(&speech(5), 1_000);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].samples.len(), 5 * RATE);
        let mut chunker = Chunker::new(MeetingSource::System);
        assert!(chunker.push(&vec![0.0; RATE / 10]).is_empty());
        assert!(chunker.finish().is_none());
    }

    #[test]
    fn a_finished_chunker_starts_its_pause_cuts_over() {
        // Thirteen seconds with pauses, so the first run finds real cuts.
        let audio = crate::transcription::pause_segmenter::tests::utterance(
            &[(4_000, 1_000), (4_000, 1_000), (3_000, 0)],
            -60.0,
        );
        let boundaries = |chunks: Vec<Chunk>| {
            chunks
                .iter()
                .map(|chunk| (chunk.start, chunk.samples.len()))
                .collect::<Vec<_>>()
        };

        let mut reused = Chunker::new(MeetingSource::System);
        for block in audio.chunks(1_024) {
            reused.push(block);
        }
        reused.finish();
        let mut second = Vec::new();
        for block in audio.chunks(1_024) {
            second.extend(reused.push(block));
        }
        second.extend(reused.finish());
        assert!(!second.is_empty());

        let mut fresh = Chunker::new(MeetingSource::System);
        let mut expected = Vec::new();
        for block in audio.chunks(1_024) {
            expected.extend(fresh.push(block));
        }
        expected.extend(fresh.finish());
        assert_eq!(boundaries(second), boundaries(expected));
    }

    /// A track that only has to hand its audio to the chunker.
    fn bare_track(source: MeetingSource) -> RollingTrack {
        RollingTrack {
            resampler: Some(StreamingResampler::new(RATE as u32).unwrap()),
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

    /// Records how loud each chunk handed to the transcriber is, measured as
    /// the track measures its own audio.
    #[derive(Default)]
    struct HeardLevels(Vec<f32>);

    impl ChunkTranscriber for HeardLevels {
        fn transcribe_chunk(&mut self, chunk: &Chunk) -> Result<Chunked> {
            assert!(
                !chunk.is_silent(),
                "a silent chunk is skipped before the transcriber"
            );
            self.0.push(level_of(&chunk.samples));
            Ok(Chunked::Done(SpokenTranscript::default()))
        }
    }

    fn level_of(samples: &[f32]) -> f32 {
        let mut level = chunk_level::TrackLevel::default();
        for frame in samples.chunks(FRAME) {
            level.hear(frame);
        }
        level.loud_dbfs().unwrap()
    }

    /// 10 s of a room's background at -50 dBFS with a 300 ms word at -20 dBFS
    /// in it, as a microphone no other app holds records.
    fn room_with_a_word() -> Vec<f32> {
        let noise = crate::transcription::pause_segmenter::tests::noise;
        let mut seed = 11;
        let mut audio = noise(4_000, -50.0, &mut seed);
        audio.extend(noise(300, -20.0, &mut seed));
        audio.extend(noise(5_700, -50.0, &mut seed));
        audio
    }

    #[test]
    fn a_normal_microphone_track_is_left_bit_identical() {
        let audio = room_with_a_word();
        let mut chunker = Chunker::new(MeetingSource::Microphone);
        let mut chunks = Vec::new();
        for block in audio.chunks(1_024) {
            chunks.extend(chunker.push(block));
        }
        chunks.extend(chunker.finish());
        assert!(!chunks.is_empty());
        for chunk in &chunks {
            assert_eq!(
                chunk.samples,
                audio[chunk.start..chunk.start + chunk.samples.len()],
                "a normal microphone chunk is transcribed exactly as captured"
            );
        }

        // A background-only chunk later on the same track, inside the minute.
        let noise = crate::transcription::pause_segmenter::tests::noise;
        let mut seed = 12;
        let later_audio = noise(5_000, -50.0, &mut seed);
        let mut later = Vec::new();
        for block in later_audio.chunks(1_024) {
            later.extend(chunker.push(block));
        }
        later.extend(chunker.finish());
        assert!(!later.is_empty());
        for chunk in &later {
            assert_eq!(
                chunk.samples,
                later_audio[chunk.start..chunk.start + chunk.samples.len()],
                "a chunk between words is not raised on a normal microphone"
            );
        }
    }

    #[test]
    fn a_quiet_microphone_chunk_reaches_the_transcriber_raised_and_a_system_chunk_unchanged() {
        // Speech near -52 dBFS, the level a call app's voice processing can
        // leave Hex's own track at when its peaks sit near 0.01 full scale, so
        // every chunk is quiet but not silent.
        let quiet = speech(4)
            .iter()
            .map(|sample| sample * 0.025)
            .collect::<Vec<_>>();
        let captured = level_of(&quiet);
        assert!(captured < -35.0 && captured > -60.0, "{captured}");

        let sources = [MeetingSource::Microphone, MeetingSource::System];
        let mut tracks = sources.map(|source| Some(bare_track(source)));
        let mut envelope = EchoEnvelope::default();
        let mut pending = VecDeque::new();
        for (index, track) in tracks.iter_mut().enumerate() {
            let track = track.as_mut().unwrap();
            track.push(index, &quiet, &mut envelope, &mut pending);
            track.end(index, &mut envelope, &mut pending);
        }
        assert_eq!(pending.len(), 2);

        let mut model = HeardLevels::default();
        let mut failed = false;
        while !pending.is_empty() {
            assert!(transcribe_pending(
                Path::new("."),
                &mut tracks,
                &mut pending,
                &mut model,
                &mut failed,
            ));
        }
        assert!(!failed);
        assert_eq!(model.0.len(), 2);
        let (microphone, system) = (model.0[0], model.0[1]);
        // The microphone is raised by the 30 dB cap, from about -52 to about
        // -22 dBFS; the system track plays at the level it is transcribed at
        // and is left alone.
        assert!((microphone + 22.0).abs() < 0.5, "{microphone}");
        assert_eq!(system, captured);
    }

    /// Counts the chunks a transcriber is handed.
    #[derive(Default)]
    struct Counted(usize);

    impl ChunkTranscriber for Counted {
        fn transcribe_chunk(&mut self, _chunk: &Chunk) -> Result<Chunked> {
            self.0 += 1;
            Ok(Chunked::Done(SpokenTranscript::default()))
        }
    }

    #[test]
    fn a_quiet_tracks_silent_chunk_is_left_for_the_silence_gate() {
        let noise = crate::transcription::pause_segmenter::tests::noise;
        let mut seed = 21;
        let quiet = noise(9_000, -50.0, &mut seed);
        let silence = noise(4_000, -70.0, &mut seed);
        let audible = noise(4_000, -55.0, &mut seed);

        let mut track = bare_track(MeetingSource::Microphone);
        let mut envelope = EchoEnvelope::default();
        let mut pending = VecDeque::new();
        for part in [&quiet, &silence, &audible] {
            for block in part.chunks(1_024) {
                track.push(0, block, &mut envelope, &mut pending);
            }
            track.end(0, &mut envelope, &mut pending);
        }
        assert_eq!(pending.len(), 3);
        let chunks = pending.iter().map(|(_, chunk)| chunk).collect::<Vec<_>>();
        // The track is quiet enough to raise, so the silence rule is what
        // keeps a digitally silent chunk as captured.
        assert!(chunks[1].is_silent());
        assert_eq!(chunks[1].samples, silence);
        // The same track does raise audible audio.
        assert!(!chunks[2].is_silent());
        assert_ne!(chunks[2].samples, audible);

        let mut tracks = [Some(track), None];
        let mut model = Counted::default();
        let mut failed = false;
        while !pending.is_empty() {
            assert!(transcribe_pending(
                Path::new("."),
                &mut tracks,
                &mut pending,
                &mut model,
                &mut failed,
            ));
        }
        assert!(!failed);
        // One call for the quiet audio, one for the raised audio, and none
        // for the silence the gate skipped.
        assert_eq!(model.0, 2);
    }

    #[test]
    fn seam_drops_repeated_words() {
        assert_eq!(
            strip_repeated_prefix("we should ship the beta", "ship the beta on Friday."),
            "on Friday."
        );
        assert_eq!(
            strip_repeated_prefix("Ship it.", "It works now."),
            "It works now.",
            "a single repeated word is ambiguous and kept"
        );
        assert_eq!(strip_repeated_prefix("", "Hello there"), "Hello there");
    }

    #[test]
    fn a_speechless_chunk_skips_the_shared_model() {
        let _detector = crate::transcription::speech_detector::override_for_test(Some(false));
        let mut model = ChunkModel::new(TranscriptionSelection::default());
        let Chunked::Done(spoken) = model.transcribe(&[0.1; 16_000]).unwrap() else {
            panic!("a speechless chunk must not reach the model");
        };
        assert!(spoken.transcript.text.is_empty() && spoken.transcript.segments.is_empty());
        assert_eq!(spoken.speech_bounds, None);
        assert!(model.owned.is_none());
    }

    #[test]
    fn speechless_chunks_skip_the_model_and_still_advance_coverage() {
        let _detector = crate::transcription::speech_detector::override_for_test(Some(false));
        let mut track = TrackTranscript::new(MeetingSource::Microphone, 1_000);
        let chunk = Chunk {
            start: 0,
            overlap: 0,
            tail: 0,
            samples: vec![0.1; 30 * RATE],
        };
        let result = transcribe_speech(&chunk.samples, || {
            panic!("a chunk without speech must not reach the model")
        })
        .unwrap();
        track.accept_bounded(&chunk, result.transcript, result.speech_bounds);
        assert!(track.entries.is_empty());
        assert_eq!(track.settled_ms, 31_000);
    }

    #[test]
    fn a_speechless_chunk_after_an_overlap_keeps_earlier_entries() {
        let mut track = TrackTranscript::new(MeetingSource::System, 0);
        let first = Chunk {
            start: 0,
            overlap: 0,
            tail: 0,
            samples: vec![0.1; 30 * RATE],
        };
        let spoken = Transcript {
            text: String::new(),
            segments: vec![TranscriptSegment {
                start_ms: 28_000,
                end_ms: 29_900,
                text: "see you on Friday".into(),
            }],
            words: Vec::new(),
        };
        let first_spoken = transcribe_speech(&first.samples, || Ok(spoken)).unwrap();
        track.accept_bounded(&first, first_spoken.transcript, first_spoken.speech_bounds);
        let _detector = crate::transcription::speech_detector::override_for_test(Some(false));
        let second = Chunk {
            start: 28 * RATE,
            overlap: 2 * RATE,
            tail: 0,
            samples: vec![0.1; 10 * RATE],
        };
        let result = transcribe_speech(&second.samples, || {
            panic!("a chunk without speech must not reach the model")
        })
        .unwrap();
        track.accept_bounded(&second, result.transcript, result.speech_bounds);
        assert_eq!(
            track.entries,
            [entry(
                MeetingSource::System,
                28_000,
                29_900,
                "see you on Friday"
            )]
        );
        assert_eq!(track.settled_ms, 38_000);
    }

    #[test]
    fn overlapping_chunks_join_at_the_middle_of_the_overlap() {
        let mut track = TrackTranscript::new(MeetingSource::System, 1_000);
        let first = Chunk {
            start: 0,
            overlap: 0,
            tail: 2 * RATE,
            samples: vec![0.0; 30 * RATE],
        };
        track.accept(
            &first,
            Transcript {
                text: String::new(),
                segments: vec![
                    TranscriptSegment {
                        start_ms: 20_000,
                        end_ms: 28_500,
                        text: "we should ship the beta".into(),
                    },
                    TranscriptSegment {
                        start_ms: 29_200,
                        end_ms: 30_000,
                        text: "on".into(),
                    },
                ],
                words: Vec::new(),
            },
        );
        let second = Chunk {
            start: 28 * RATE,
            overlap: 2 * RATE,
            tail: 0,
            samples: vec![0.0; 10 * RATE],
        };
        track.accept(
            &second,
            Transcript {
                text: String::new(),
                segments: vec![
                    TranscriptSegment {
                        start_ms: 100,
                        end_ms: 900,
                        text: "the beta".into(),
                    },
                    TranscriptSegment {
                        start_ms: 1_200,
                        end_ms: 3_000,
                        text: "on Friday.".into(),
                    },
                ],
                words: Vec::new(),
            },
        );
        let texts = track
            .entries
            .iter()
            .map(|entry| (entry.start_ms, entry.text.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            texts,
            [(21_000, "we should ship the beta"), (30_200, "on Friday.")]
        );
    }

    #[test]
    fn rolling_publishes_only_entries_a_later_seam_cannot_replace() {
        let mut track = TrackTranscript::new(MeetingSource::System, 0);
        let segment = |start_ms, end_ms, text: &str| TranscriptSegment {
            start_ms,
            end_ms,
            text: text.into(),
        };
        let transcript = |segments| Transcript {
            segments,
            ..Transcript::default()
        };
        // A hard cut at 10 s: the next chunk starts at 8 s, its seam at 9 s.
        track.accept(
            &Chunk {
                start: 0,
                overlap: 0,
                tail: 2 * RATE,
                samples: vec![0.0; 10 * RATE],
            },
            transcript(vec![
                segment(1_000, 5_000, "Settled words."),
                segment(9_200, 10_000, "maybe"),
            ]),
        );
        let envelope = EchoEnvelope::default();
        let view = |track: &TrackTranscript| {
            rolling_view([Some(track), None], true, 0, &envelope)
                .entries
                .into_iter()
                .map(|entry| entry.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(view(&track), ["Settled words."]);
        track.accept(
            &Chunk {
                start: 8 * RATE,
                overlap: 2 * RATE,
                tail: 0,
                samples: vec![0.0; 6 * RATE],
            },
            transcript(vec![segment(1_200, 2_500, "Maybe Friday.")]),
        );
        assert_eq!(view(&track), ["Settled words.", "Maybe Friday."]);
    }

    #[test]
    fn a_segment_without_usable_times_keeps_its_text_over_the_chunk() {
        // Cohere Transcribe reports one segment at zero start and end.
        let mut track = TrackTranscript::new(MeetingSource::System, 1_000);
        let chunk = Chunk {
            start: 0,
            overlap: 0,
            tail: 0,
            samples: vec![0.1; 10 * RATE],
        };
        track.accept(
            &chunk,
            Transcript {
                text: String::new(),
                segments: vec![TranscriptSegment {
                    start_ms: 0,
                    end_ms: 0,
                    text: " hello from the call ".into(),
                }],
                words: Vec::new(),
            },
        );
        track.finish();
        assert_eq!(
            track.entries,
            [entry(
                MeetingSource::System,
                1_000,
                11_000,
                "hello from the call"
            )]
        );
    }

    #[test]
    fn segments_without_usable_times_still_join_at_the_seam() {
        let mut track = TrackTranscript::new(MeetingSource::System, 0);
        let zero = |text: &str| Transcript {
            text: String::new(),
            segments: vec![TranscriptSegment {
                start_ms: 0,
                end_ms: 0,
                text: text.into(),
            }],
            words: Vec::new(),
        };
        let first = Chunk {
            start: 0,
            overlap: 0,
            tail: 2 * RATE,
            samples: vec![0.1; 10 * RATE],
        };
        track.accept(&first, zero("we can ship it on Friday"));
        let second = Chunk {
            start: 8 * RATE,
            overlap: 2 * RATE,
            tail: 0,
            samples: vec![0.1; 10 * RATE],
        };
        track.accept(&second, zero("on Friday then we test"));
        track.finish();
        assert_eq!(
            track.entries,
            [
                entry(MeetingSource::System, 0, 10_000, "we can ship it on Friday"),
                entry(MeetingSource::System, 8_000, 18_000, "then we test"),
            ]
        );
    }

    #[test]
    fn whole_clip_placeholder_segments_keep_overlapped_chunks_and_deduplicate_prefix() {
        // Untimed decoder-only models emit one synthetic whole-clip segment
        // spanning `0..audio_ms`; overlapped hard-cut chunks must not drop at
        // the midpoint seam (`start_ms < chunk_ms + overlap / 2`).
        let mut track = TrackTranscript::new(MeetingSource::System, 0);
        let placeholder = |duration_ms: i64, text: &str| Transcript {
            text: text.into(),
            segments: vec![TranscriptSegment {
                start_ms: 0,
                end_ms: duration_ms,
                text: text.into(),
            }],
            words: Vec::new(),
        };
        let first = Chunk {
            start: 0,
            overlap: 0,
            tail: 2 * RATE,
            samples: vec![0.1; 10 * RATE],
        };
        track.accept(
            &first,
            placeholder(9_995, "we should review the rollout plan"),
        );
        let second = Chunk {
            start: 8 * RATE,
            overlap: 2 * RATE,
            tail: 2 * RATE,
            samples: vec![0.1; 12 * RATE],
        };
        track.accept(
            &second,
            placeholder(12_000, "rollout plan before Thursday morning"),
        );
        let third = Chunk {
            start: 18 * RATE,
            overlap: 2 * RATE,
            tail: 0,
            samples: vec![0.1; 7 * RATE],
        };
        track.accept(&third, placeholder(6_990, "Thursday morning works for me."));
        track.finish();
        assert_eq!(
            track.entries,
            [
                entry(
                    MeetingSource::System,
                    0,
                    10_000,
                    "we should review the rollout plan"
                ),
                entry(
                    MeetingSource::System,
                    8_000,
                    20_000,
                    "before Thursday morning"
                ),
                entry(MeetingSource::System, 18_000, 25_000, "works for me."),
            ]
        );
    }

    #[test]
    fn vad_speech_bounds_clamp_untimed_entries_to_spoken_audio() {
        use crate::transcription::speech_detector::override_bounds_for_test;

        // Microphone chunk with 1.45 s leading silence and 1.2 s trailing
        // silence clamps `[start_ms, end_ms]` to actual speech so onset lag
        // and post-turn silence stay accurate.
        let mut mic = TrackTranscript::new(MeetingSource::Microphone, 1_000);
        let chunk = Chunk {
            start: 0,
            overlap: 0,
            tail: 0,
            samples: vec![0.1; 8 * RATE],
        };
        let _vad = override_bounds_for_test(Some((145 * RATE / 100)..(680 * RATE / 100)));
        let spoken = transcribe_speech(&chunk.samples, || {
            Ok(Transcript {
                text: "Sounds good to me.".into(),
                segments: vec![TranscriptSegment {
                    start_ms: 0,
                    end_ms: 8_000,
                    text: "Sounds good to me.".into(),
                }],
                words: Vec::new(),
            })
        })
        .unwrap();
        mic.accept_bounded(&chunk, spoken.transcript, spoken.speech_bounds);
        mic.finish();
        assert_eq!(
            mic.entries,
            [entry(
                MeetingSource::Microphone,
                2_450,
                7_800,
                "Sounds good to me."
            )]
        );

        // Two consecutive remote chunks separated by leading/trailing silence
        // preserve their real inter-utterance gap (`silence_after_ms > 400 ms`)
        // instead of touching at `0 ms`.
        let mut sys = TrackTranscript::new(MeetingSource::System, 0);
        let c1 = Chunk {
            start: 0,
            overlap: 0,
            tail: 0,
            samples: vec![0.1; 7 * RATE],
        };
        let _vad1 = override_bounds_for_test(Some((RATE / 2)..(58 * RATE / 10)));
        let s1 = transcribe_speech(&c1.samples, || {
            Ok(Transcript {
                text: "First speaker finishes.".into(),
                segments: vec![TranscriptSegment {
                    start_ms: 0,
                    end_ms: 7_000,
                    text: "First speaker finishes.".into(),
                }],
                words: Vec::new(),
            })
        })
        .unwrap();
        sys.accept_bounded(&c1, s1.transcript, s1.speech_bounds);

        let c2 = Chunk {
            start: 7 * RATE,
            overlap: 0,
            tail: 0,
            samples: vec![0.1; 6 * RATE],
        };
        let _vad2 = override_bounds_for_test(Some((9 * RATE / 10)..(52 * RATE / 10)));
        let s2 = transcribe_speech(&c2.samples, || {
            Ok(Transcript {
                text: "Second speaker replies.".into(),
                segments: vec![TranscriptSegment {
                    start_ms: 0,
                    end_ms: 6_000,
                    text: "Second speaker replies.".into(),
                }],
                words: Vec::new(),
            })
        })
        .unwrap();
        sys.accept_bounded(&c2, s2.transcript, s2.speech_bounds);
        sys.finish();
        assert_eq!(
            sys.entries,
            [
                entry(MeetingSource::System, 500, 5_800, "First speaker finishes."),
                entry(
                    MeetingSource::System,
                    7_900,
                    12_200,
                    "Second speaker replies."
                ),
            ]
        );
    }

    #[test]
    fn soft_valley_chunker_picks_quietest_breath_and_syncs_piece_start() {
        let noise = crate::transcription::pause_segmenter::tests::noise;
        let utterance = crate::transcription::pause_segmenter::tests::utterance;

        // 15 s of rapid speech with no >=480 ms pause: a louder 260 ms breath
        // (-36 dBFS) around 8.0 s and a quieter 280 ms breath (-58 dBFS) around
        // 11.2 s. At 14 s the chunker cuts cleanly at the quieter valley with
        // zero overlap instead of hard-cutting mid-speech.
        let mut seed = 19;
        let mut audio = utterance(&[(8_000, 0)], -70.0);
        audio.extend(noise(260, -36.0, &mut seed));
        audio.extend(utterance(&[(2_940, 0)], -70.0));
        audio.extend(noise(280, -58.0, &mut seed));
        audio.extend(utterance(&[(3_520, 0)], -70.0));

        let chunks = chunks_of(&audio, 1_024);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].overlap, 0);
        assert_eq!(chunks[0].tail, 0);
        assert_eq!(chunks[1].overlap, 0);
        let cut_ms = samples_ms(chunks[1].start);
        assert!(
            (11_200..=11_480).contains(&cut_ms),
            "expected cut inside the quieter 11.20..11.48 s valley, got {cut_ms} ms"
        );

        // Syncing `piece_start` after a deferred <6 s pause (at 3.5 s) lets a
        // 500 ms pause after 8 s cut immediately without hitting the ceiling.
        let synced = utterance(&[(3_500, 650), (4_600, 500), (3_000, 0)], -70.0);
        let synced_chunks = chunks_of(&synced, 1_024);
        assert_eq!(synced_chunks.len(), 2);
        assert_eq!(synced_chunks[0].overlap, 0);
        assert_eq!(synced_chunks[1].overlap, 0);
        let synced_cut_ms = samples_ms(synced_chunks[1].start);
        assert!(
            (8_750..=9_250).contains(&synced_cut_ms),
            "expected pause cut inside 8.75..9.25 s pause, got {synced_cut_ms} ms"
        );
    }

    pub(super) static MODEL_LOADS: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);

    const QUIT_CHILD: &str = "HEX_MEETING_QUIT_CHILD";

    /// The child half of `quitting_mid_meeting_loads_no_model_and_finishes_in_time`.
    #[test]
    fn quitting_mid_meeting_child() {
        let Some(mode) = std::env::var_os(QUIT_CHILD) else {
            return;
        };
        let directory =
            std::env::temp_dir().join(format!("hex-meeting-quit-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let mut rolling = Rolling::start(
            directory.clone(),
            TranscriptionSelection::default(),
            LiveNames::default(),
        );
        let mut feed = rolling.feed().unwrap();
        // Set before any audio arrives so no chunk can start a load first.
        if mode == "quit" {
            crate::desktop::process_exit::begin_quitting_for_test();
        }
        let quit = Instant::now();
        let audio = speech(30);
        for (index, block) in audio.chunks(RATE).enumerate() {
            let position = (index * RATE) as u64;
            feed.offer(&packet(MeetingSource::System, position, block.to_vec()));
            feed.offer(&packet(MeetingSource::Microphone, position, block.to_vec()));
        }
        feed.flush();
        drop(feed);
        rolling.finish().unwrap();
        println!(
            "loads={} elapsed_ms={} error_file={}",
            MODEL_LOADS.load(Ordering::SeqCst),
            quit.elapsed().as_millis(),
            directory.join(ERROR_FILE).exists(),
        );
        let _ = fs::remove_dir_all(&directory);
    }

    fn quitting_mid_meeting_report(mode: &str) -> std::collections::HashMap<String, String> {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "meeting::transcript::tests::quitting_mid_meeting_child",
                "--nocapture",
            ])
            .env(QUIT_CHILD, mode)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .filter_map(|field| field.split_once('='))
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn quitting_mid_meeting_loads_no_model_and_finishes_in_time() {
        // Without quitting, the same audio with no engine tries to load one.
        let staying = quitting_mid_meeting_report("stay");
        assert_ne!(staying["loads"], "0", "{staying:?}");
        let quitting = quitting_mid_meeting_report("quit");
        assert_eq!(quitting["loads"], "0", "{quitting:?}");
        assert_eq!(quitting["error_file"], "false", "{quitting:?}");
        let elapsed_ms: u64 = quitting["elapsed_ms"].parse().unwrap();
        assert!(elapsed_ms < 2_000, "{quitting:?}");
    }

    fn packet(source: MeetingSource, position: u64, samples: Vec<f32>) -> AudioPacket {
        AudioPacket {
            source,
            pts_us: None,
            arrival_us: 0,
            position,
            sample_rate: RATE as u32,
            samples,
            resumed: false,
        }
    }

    #[test]
    fn a_capture_gap_restarts_the_track_after_it_instead_of_dropping_it() {
        let mut tracks = [None, None];
        let mut pending = VecDeque::new();
        let mut envelope = EchoEnvelope::default();
        let incomplete = [AtomicBool::new(false), AtomicBool::new(false)];
        let audio = speech(8);
        for (index, block) in audio.chunks(RATE).enumerate() {
            let position = (index * RATE) as u64;
            let packet = packet(MeetingSource::Microphone, position, block.to_vec());
            ingest(
                &mut tracks,
                &mut pending,
                &mut envelope,
                &incomplete,
                packet,
            );
        }
        // Twenty seconds of silence padded into the WAV, then more speech.
        let resumed = (28 * RATE) as u64;
        for (index, block) in audio.chunks(RATE).enumerate() {
            let position = resumed + (index * RATE) as u64;
            let packet = packet(MeetingSource::Microphone, position, block.to_vec());
            ingest(
                &mut tracks,
                &mut pending,
                &mut envelope,
                &incomplete,
                packet,
            );
        }
        let track = tracks[1].as_mut().unwrap();
        assert!(!track.failed);
        assert!(!incomplete[1].load(Ordering::Relaxed));
        track.end(1, &mut envelope, &mut pending);
        let spans = pending
            .iter()
            .map(|(_, chunk)| (chunk.start, chunk.start + chunk.samples.len()))
            .collect::<Vec<_>>();
        assert!(
            spans.iter().any(|(_, end)| *end <= 8 * RATE)
                && spans.iter().any(|(start, _)| *start >= 28 * RATE)
                && !spans
                    .iter()
                    .any(|(start, end)| *start < 28 * RATE && *end > 8 * RATE),
            "{spans:?}"
        );
        assert!(spans.iter().all(|(_, end)| *end <= 36 * RATE), "{spans:?}");
    }

    #[test]
    fn a_backlog_skips_the_oldest_audio_and_marks_the_track_for_rebuilding() {
        let mut tracks = [None, None];
        let mut pending = VecDeque::new();
        let mut envelope = EchoEnvelope::default();
        let incomplete = [AtomicBool::new(false), AtomicBool::new(false)];
        let audio = speech(MAX_PENDING_AUDIO / RATE + 30);
        for (index, block) in audio.chunks(RATE).enumerate() {
            let packet = packet(MeetingSource::System, (index * RATE) as u64, block.to_vec());
            ingest(
                &mut tracks,
                &mut pending,
                &mut envelope,
                &incomplete,
                packet,
            );
        }
        let track = tracks[0].as_ref().unwrap();
        assert!(!track.failed);
        assert!(incomplete[0].load(Ordering::Relaxed));
        assert!(track.pending <= MAX_PENDING_AUDIO);
        // What remains is the newest audio.
        assert!(pending.iter().all(|(_, chunk)| chunk.start > 30 * RATE));
    }

    #[test]
    fn silent_chunks_are_not_transcribed() {
        let chunk = |samples| Chunk {
            start: 0,
            overlap: 0,
            tail: 0,
            samples,
        };
        assert!(chunk(vec![0.0; 6 * RATE]).is_silent());
        assert!(chunk(vec![0.0005; 6 * RATE]).is_silent());
        assert!(!chunk(speech(6)).is_silent());
    }

    #[test]
    fn speaker_echo_of_remote_speech_is_dropped() {
        let entries = vec![
            entry(
                MeetingSource::System,
                10_000,
                12_400,
                "Does it have AISDK support?",
            ),
            entry(
                MeetingSource::Microphone,
                10_300,
                12_900,
                "Does it have AICK support?",
            ),
            entry(
                MeetingSource::Microphone,
                13_100,
                15_000,
                "Yes, since version two.",
            ),
        ];
        let (kept, dropped) = suppress_echo(entries, |_, _| None);
        assert_eq!(dropped, 1);
        assert_eq!(
            kept.iter()
                .map(|entry| entry.text.as_str())
                .collect::<Vec<_>>(),
            ["Does it have AISDK support?", "Yes, since version two."]
        );
    }

    #[test]
    fn a_slack_huddle_transcription_announcement_is_not_a_speaker_turn() {
        let entries = vec![
            entry(
                MeetingSource::System,
                3_000,
                6_000,
                "AI notes and transcription on.",
            ),
            entry(
                MeetingSource::System,
                12_000,
                15_000,
                "Thanks everyone for joining.",
            ),
        ];
        let (kept, _) = join_entries(entries, 0, &EchoEnvelope::default());
        assert_eq!(
            kept.iter()
                .map(|entry| entry.text.as_str())
                .collect::<Vec<_>>(),
            ["Thanks everyone for joining."]
        );
    }

    #[test]
    fn genuine_sentences_that_mention_the_announcement_survive() {
        let entries = vec![
            entry(
                MeetingSource::System,
                3_000,
                9_000,
                "We keep AI notes and transcription on for every call, so nobody writes them up.",
            ),
            // Long after the call started: the same words are someone talking.
            entry(
                MeetingSource::System,
                200_000,
                203_000,
                "And transcription on.",
            ),
        ];
        let (kept, _) = join_entries(entries, 0, &EchoEnvelope::default());
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn a_verbatim_copy_is_echo_even_when_the_signal_hears_local_speech() {
        let entries = vec![
            entry(
                MeetingSource::System,
                1_000,
                4_000,
                "Please send the revised release checklist tomorrow.",
            ),
            entry(
                MeetingSource::Microphone,
                1_300,
                4_300,
                "Please send the revised release checklist tomorrow.",
            ),
        ];
        let (kept, count) = suppress_echo(entries, |_, _| Some(Signal::Local));
        assert_eq!(count, 1);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].source, MeetingSource::System);
    }

    #[test]
    fn punctuation_and_case_drift_do_not_hide_an_echo() {
        let entries = vec![
            entry(
                MeetingSource::System,
                10_000,
                12_400,
                "Does it have AISDK support?",
            ),
            entry(
                MeetingSource::Microphone,
                10_400,
                12_800,
                "does it have aisdk support",
            ),
        ];
        let (kept, count) = suppress_echo(entries, |_, _| None);
        assert_eq!(count, 1);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn a_trailing_fragment_of_a_remote_turn_is_echo() {
        // Real Slack huddle bleed: the microphone re-hears the end of the
        // remote sentence as its own turn.
        let entries = vec![
            entry(
                MeetingSource::System,
                49_000,
                52_000,
                "That's not a thing anymore, remember?",
            ),
            entry(
                MeetingSource::Microphone,
                51_400,
                52_600,
                "anymore, remember?",
            ),
        ];
        for signal in [Signal::Local, Signal::Bleed] {
            let (kept, count) = suppress_echo(entries.clone(), |_, _| Some(signal));
            assert_eq!(count, 1, "{signal:?}");
            assert_eq!(kept.len(), 1, "{signal:?}");
            assert_eq!(kept[0].source, MeetingSource::System);
        }
        let (kept, count) = suppress_echo(entries, |_, _| None);
        assert_eq!(count, 1);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn an_echo_two_and_a_half_seconds_behind_the_remote_turn_is_dropped() {
        let entries = vec![
            entry(
                MeetingSource::System,
                10_000,
                12_000,
                "Ship the beta on Friday.",
            ),
            entry(
                MeetingSource::Microphone,
                14_000,
                15_800,
                "Ship the beta on Friday.",
            ),
        ];
        let (kept, count) = suppress_echo(entries, |_, _| Some(Signal::Local));
        assert_eq!(count, 1);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn genuine_overlapping_speech_is_kept() {
        let entries = vec![
            entry(
                MeetingSource::System,
                1_000,
                4_000,
                "Please send the revised release checklist tomorrow.",
            ),
            // Same moment, different words: double-talk.
            entry(
                MeetingSource::Microphone,
                1_050,
                3_800,
                "Wait, which checklist are we sending?",
            ),
            // The user starts first and keeps their own words.
            entry(
                MeetingSource::Microphone,
                1_200,
                3_900,
                "The release checklist is on the wiki.",
            ),
        ];
        let (kept, count) = suppress_echo(entries, |_, _| Some(Signal::Local));
        assert_eq!(count, 0);
        assert_eq!(
            kept.iter()
                .filter(|entry| entry.source == MeetingSource::Microphone)
                .count(),
            2
        );
    }

    #[test]
    fn one_word_backchannels_that_the_remote_turn_contains_are_kept() {
        let entries = vec![
            entry(
                MeetingSource::System,
                10_000,
                12_000,
                "Punch it down a few points, right?",
            ),
            entry(MeetingSource::Microphone, 11_000, 11_400, "Right."),
            entry(MeetingSource::Microphone, 12_600, 13_000, "Yeah."),
        ];
        // Bleed means the signal itself says the microphone heard the
        // call, so only a signal that finds local speech is tested here.
        for signal in [Some(Signal::Local), None] {
            let (kept, count) = suppress_echo(entries.clone(), move |_, _| signal);
            assert_eq!(count, 0, "{signal:?}");
            assert_eq!(kept.len(), 3, "{signal:?}");
        }
    }
    #[test]
    fn word_level_echo_is_dropped_as_one_utterance() {
        let mut entries = vec![entry(
            MeetingSource::System,
            5_000,
            7_000,
            "AICK support is coming next week",
        )];
        for (index, word) in ["AISDK", "support", "is", "coming", "next", "week"]
            .into_iter()
            .enumerate()
        {
            let start = 5_200 + index as u64 * 300;
            entries.push(entry(MeetingSource::Microphone, start, start + 250, word));
        }
        let (kept, dropped) = suppress_echo(entries, |_, _| None);
        assert_eq!(dropped, 1);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn a_verbatim_echo_can_override_local_envelope_evidence() {
        use super::super::echo::tests::{envelope, room_noise, speech};
        let system = speech(12.0, 11);
        // An unrelated envelope models bleed whose acoustic path cannot be
        // explained by correlation; prove the fallback sees Local, not None.
        let mut microphone = room_noise(system.len(), 3);
        for (offset, sample) in speech(3.0, 17).iter().enumerate() {
            microphone[4 * RATE + offset] += sample * 0.4;
        }
        let envelope = envelope(&system, &microphone);
        assert_eq!(envelope.assess(4_000, 7_000), Some(Signal::Local));
        let entries = vec![
            entry(
                MeetingSource::System,
                3_220,
                6_220,
                "Please send the revised release checklist tomorrow.",
            ),
            entry(
                MeetingSource::Microphone,
                4_000,
                7_000,
                "Please send the revised release checklist tomorrow!",
            ),
        ];
        let (kept, count) = suppress_echo(entries, |start, end| envelope.assess(start, end));
        assert_eq!(count, 1);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].source, MeetingSource::System);
    }

    #[test]
    fn local_replies_backchannels_and_reordered_words_survive_text_fallback() {
        for (start, text) in [
            (1_780, "Please send a different checklist next week."),
            (1_780, "Tomorrow please send the revised release checklist."),
            (
                1_780,
                "Please do not send the revised release checklist tomorrow.",
            ),
            (1_780, "Please send"),
            // Later than the echo window: the user really is repeating the
            // sentence back.
            (8_000, "Please send the revised release checklist tomorrow."),
        ] {
            let entries = vec![
                entry(
                    MeetingSource::System,
                    1_000,
                    4_000,
                    "Please send the revised release checklist tomorrow.",
                ),
                entry(MeetingSource::Microphone, start, start + 3_000, text),
            ];
            let (kept, count) = suppress_echo(entries, |_, _| Some(Signal::Local));
            assert_eq!(count, 0, "{text}");
            assert_eq!(kept.len(), 2, "{text}");
        }
    }

    #[test]
    fn the_signal_overrides_word_matching_both_ways() {
        let entries = vec![
            entry(
                MeetingSource::System,
                1_000,
                3_000,
                "We could make twenty games.",
            ),
            // Misheard bleed: different words, but the signal explains it.
            entry(
                MeetingSource::Microphone,
                1_100,
                3_000,
                "We can make plenty.",
            ),
            entry(MeetingSource::System, 10_000, 11_000, "Yeah, totally."),
            // Double-talk: the same words, but the microphone is louder than
            // any bleed, so the user said them too.
            entry(MeetingSource::Microphone, 10_050, 11_000, "Yeah, totally."),
        ];
        let (kept, dropped) = suppress_echo(entries, |start, _| {
            Some(if start < 5_000 {
                Signal::Bleed
            } else {
                Signal::Local
            })
        });
        assert_eq!(dropped, 1);
        assert_eq!(
            kept.iter()
                .map(|entry| (entry.source, entry.start_ms))
                .collect::<Vec<_>>(),
            [
                (MeetingSource::System, 1_000),
                (MeetingSource::System, 10_000),
                (MeetingSource::Microphone, 10_050),
            ]
        );
    }

    #[test]
    fn synthetic_speaker_bleed_is_dropped_and_double_talk_kept() {
        use super::super::echo::tests::{bleed, envelope, speech};
        let system = speech(12.0, 11);
        let mut microphone = bleed(&system, 80, 0.1);
        for (offset, sample) in speech(3.0, 29).iter().enumerate() {
            microphone[7 * RATE + offset] += sample * 0.9;
        }
        let envelope = envelope(&system, &microphone);
        let entries = vec![
            entry(
                MeetingSource::System,
                1_000,
                4_000,
                "Ship the beta on Friday.",
            ),
            entry(
                MeetingSource::Microphone,
                1_100,
                4_000,
                "Shipped a better Friday.",
            ),
            entry(
                MeetingSource::System,
                7_000,
                10_000,
                "Then we tell everyone.",
            ),
            entry(
                MeetingSource::Microphone,
                7_000,
                10_000,
                "Wait, which beta?",
            ),
        ];
        let (kept, dropped) = suppress_echo(entries, |start, end| envelope.assess(start, end));
        assert_eq!(dropped, 1);
        assert!(kept.iter().any(|entry| entry.text == "Wait, which beta?"));
        assert!(
            !kept
                .iter()
                .any(|entry| entry.text == "Shipped a better Friday.")
        );
    }

    #[test]
    fn a_local_sentence_inside_an_echo_utterance_is_kept() {
        let entries = vec![
            entry(
                MeetingSource::System,
                1_000,
                9_000,
                "That's why I'm gonna get the plugin registry out. I wake up.",
            ),
            entry(
                MeetingSource::Microphone,
                1_100,
                4_000,
                "That's why I'm gonna get the plugin registry out.",
            ),
            entry(
                MeetingSource::Microphone,
                4_300,
                6_500,
                "Also, can you add some knobs?",
            ),
            entry(MeetingSource::Microphone, 6_800, 9_000, "Yeah, I wake up."),
        ];
        let (kept, dropped) = suppress_echo(entries, |start, end| {
            Some(if (4_300, 6_500) == (start, end) {
                Signal::Local
            } else {
                Signal::Bleed
            })
        });
        assert_eq!(dropped, 1);
        assert_eq!(
            kept.iter()
                .filter(|entry| entry.source == MeetingSource::Microphone)
                .map(|entry| entry.text.as_str())
                .collect::<Vec<_>>(),
            ["Also, can you add some knobs?"]
        );
    }

    fn track(
        source: MeetingSource,
        through_ms: u64,
        entries: &[(u64, u64, &str)],
    ) -> TrackTranscript {
        let mut track = TrackTranscript::new(source, 0);
        track.settled_ms = through_ms;
        track.entries = entries
            .iter()
            .map(|(start, end, text)| entry(source, *start, *end, text))
            .collect();
        track
    }

    #[test]
    fn microphone_entries_wait_until_the_system_track_covers_them() {
        let system = track(
            MeetingSource::System,
            10_000,
            &[(4_000, 6_000, "Does it have AISDK support?")],
        );
        // The microphone chunk finished first: its echo of the remote line
        // after 10 s cannot be judged until the system chunk arrives.
        let microphone = track(
            MeetingSource::Microphone,
            20_000,
            &[
                (4_100, 6_100, "Does it have AICK support?"),
                (8_000, 9_000, "Yes, since version two."),
                (12_000, 14_000, "Ship the beta on Friday."),
            ],
        );
        let envelope = EchoEnvelope::default();
        let view = rolling_view([Some(&system), Some(&microphone)], true, 0, &envelope);
        assert_eq!(
            view.entries
                .iter()
                .map(|entry| entry.text.as_str())
                .collect::<Vec<_>>(),
            ["Does it have AISDK support?", "Yes, since version two."]
        );
        assert_eq!(
            view.covered_ms,
            RollingCoverage {
                system: Some(10_000),
                microphone: Some(10_000),
            }
        );

        // Before any system chunk, the microphone covers nothing yet.
        let pending = track(MeetingSource::System, 0, &[]);
        let view = rolling_view([Some(&pending), Some(&microphone)], true, 0, &envelope);
        assert!(view.entries.is_empty());
        assert_eq!(view.covered_ms.microphone, Some(0));

        // A system track that stopped advancing is not waited for.
        let view = rolling_view([Some(&system), Some(&microphone)], false, 0, &envelope);
        assert_eq!(view.entries.len(), 3);
        assert_eq!(view.covered_ms.microphone, Some(20_000));
    }

    #[test]
    fn rolling_snapshots_parse_with_and_without_coverage() {
        let line = |json: &str| serde_json::from_str::<RollingLine>(json).unwrap();
        let view: RollingView = [
            line(r#"{"covered_ms":{"system":30000,"microphone":28000}}"#),
            line(r#"{"source":"system","start_ms":1,"end_ms":2,"text":"Hi."}"#),
        ]
        .into_iter()
        .collect();
        assert_eq!(view.covered_ms.microphone, Some(28_000));
        assert_eq!(view.entries.len(), 1);
        let legacy: RollingView = [line(
            r#"{"source":"microphone","start_ms":1,"end_ms":2,"text":"Hi."}"#,
        )]
        .into_iter()
        .collect();
        assert_eq!(legacy.covered_ms, RollingCoverage::default());
        assert_eq!(legacy.entries[0].source, MeetingSource::Microphone);
    }

    #[test]
    fn timed_words_become_sentences_at_punctuation_and_pauses() {
        let word = |start_ms, end_ms, text: &str| TranscriptSegment {
            start_ms,
            end_ms,
            text: text.into(),
        };
        let mut track = TrackTranscript::new(MeetingSource::System, 0);
        track.accept(
            &Chunk {
                start: 0,
                overlap: 0,
                tail: 0,
                samples: vec![0.0; 3 * RATE],
            },
            Transcript {
                words: vec![
                    word(0, 300, " Basically,"),
                    word(320, 500, "yes."),
                    word(560, 800, "Then"),
                    word(820, 1_000, "this"),
                    word(2_000, 2_300, "Later"),
                    word(2_320, 2_600, "words"),
                ],
                ..Transcript::default()
            },
        );
        assert_eq!(
            track
                .entries
                .iter()
                .map(|entry| (entry.start_ms, entry.end_ms, entry.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (0, 500, "Basically, yes."),
                (560, 1_000, "Then this"),
                (2_000, 2_600, "Later words"),
            ]
        );
    }

    #[test]
    fn a_sentence_across_a_hard_cut_keeps_every_word() {
        let word = |start_ms, text: &str| TranscriptSegment {
            start_ms,
            end_ms: start_ms + 250,
            text: text.into(),
        };
        let mut track = TrackTranscript::new(MeetingSource::Microphone, 0);
        // Cut at 10 s; the next chunk starts at 8 s, so its seam is at 9 s.
        track.accept(
            &Chunk {
                start: 0,
                overlap: 0,
                tail: 2 * RATE,
                samples: vec![0.0; 10 * RATE],
            },
            Transcript {
                words: vec![
                    word(1_000, "Done."),
                    word(8_500, "Interface"),
                    word(8_800, "elements"),
                    word(9_100, "don't"),
                    word(9_700, "interf"),
                ],
                ..Transcript::default()
            },
        );
        assert_eq!(track.entries.len(), 1, "the open sentence waits");
        track.accept(
            &Chunk {
                start: 8 * RATE,
                overlap: 2 * RATE,
                tail: 0,
                samples: vec![0.0; 6 * RATE],
            },
            Transcript {
                words: vec![
                    word(500, "Interface"),
                    word(800, "elements"),
                    word(1_100, "don't"),
                    word(1_400, "pop"),
                    word(1_700, "in."),
                ],
                ..Transcript::default()
            },
        );
        assert_eq!(
            track
                .entries
                .iter()
                .map(|entry| entry.text.as_str())
                .collect::<Vec<_>>(),
            ["Done.", "Interface elements don't pop in."]
        );
    }

    fn hard_cut_track(old: &[(i64, &str)], new: &[(i64, &str)]) -> TrackTranscript {
        let words = |words: &[(i64, &str)], offset: i64| {
            words
                .iter()
                .map(|&(start_ms, text)| TranscriptSegment {
                    start_ms: start_ms - offset,
                    end_ms: start_ms - offset + 200,
                    text: text.into(),
                })
                .collect::<Vec<_>>()
        };
        let mut track = TrackTranscript::new(MeetingSource::System, 0);
        // Cut at 10 s; the next chunk starts at 8 s, so its seam is at 9 s.
        track.accept(
            &Chunk {
                start: 0,
                overlap: 0,
                tail: 2 * RATE,
                samples: vec![0.0; 10 * RATE],
            },
            Transcript {
                words: words(old, 0),
                ..Transcript::default()
            },
        );
        if !new.is_empty() {
            track.accept(
                &Chunk {
                    start: 8 * RATE,
                    overlap: 2 * RATE,
                    tail: 0,
                    samples: vec![0.0; 4 * RATE],
                },
                Transcript {
                    words: words(new, 8_000),
                    ..Transcript::default()
                },
            );
        }
        track
    }

    fn texts(track: &TrackTranscript) -> Vec<&str> {
        track
            .entries
            .iter()
            .map(|entry| entry.text.as_str())
            .collect()
    }

    #[test]
    fn a_word_whose_time_shifts_across_the_seam_appears_once() {
        // The two chunks place "nine" on opposite sides of the 9 s middle.
        let earlier = [
            (8_400, "We"),
            (8_700, "said"),
            (9_050, "nine"),
            (9_500, "times"),
        ];
        let later = [
            (8_400, "We"),
            (8_700, "said"),
            (8_950, "nine"),
            (9_500, "times."),
        ];
        assert_eq!(
            texts(&hard_cut_track(&earlier, &later)),
            ["We said nine times."]
        );
        let earlier = [
            (8_400, "We"),
            (8_700, "said"),
            (8_950, "nine"),
            (9_500, "times"),
        ];
        let later = [
            (8_400, "We"),
            (8_700, "said"),
            (9_050, "nine"),
            (9_500, "times."),
        ];
        assert_eq!(
            texts(&hard_cut_track(&earlier, &later)),
            ["We said nine times."]
        );
    }

    #[test]
    fn stopping_right_after_a_hard_cut_publishes_the_pending_words() {
        let mut track = hard_cut_track(&[(1_000, "Done."), (8_500, "One"), (9_200, "more")], &[]);
        assert_eq!(texts(&track), ["Done."]);
        track.finish();
        assert_eq!(texts(&track), ["Done.", "One more"]);
        assert!(
            track
                .entries
                .iter()
                .all(|entry| entry.start_ms < track.settled_ms)
        );
    }

    #[test]
    fn a_model_without_word_timings_does_not_discard_its_text() {
        let mut track = hard_cut_track(&[(8_500, "One"), (9_200, "more")], &[]);
        track.accept(
            &Chunk {
                start: 8 * RATE,
                overlap: 2 * RATE,
                tail: 0,
                samples: vec![0.0; 4 * RATE],
            },
            Transcript {
                text: "One more thing.".into(),
                segments: vec![TranscriptSegment {
                    start_ms: 1_500,
                    end_ms: 3_000,
                    text: "thing.".into(),
                }],
                ..Transcript::default()
            },
        );
        assert_eq!(texts(&track), ["One more", "thing."]);
    }

    #[test]
    fn microphone_text_already_shown_stays_shown() {
        let system = track(MeetingSource::System, 10_000, &[]);
        let microphone = track(
            MeetingSource::Microphone,
            20_000,
            &[(12_000, 14_000, "Ship the beta on Friday.")],
        );
        let envelope = EchoEnvelope::default();
        let view = rolling_view([Some(&system), Some(&microphone)], true, 15_000, &envelope);
        assert_eq!(view.entries.len(), 1);
        assert_eq!(view.covered_ms.microphone, Some(15_000));
    }

    #[test]
    fn distinct_or_distant_local_speech_is_kept() {
        let entries = vec![
            entry(
                MeetingSource::System,
                10_000,
                12_000,
                "Does it have AISDK support?",
            ),
            // Crosstalk with different words.
            entry(
                MeetingSource::Microphone,
                10_500,
                12_000,
                "Let me check the docs.",
            ),
            // The same words much later are a real answer, not an echo.
            entry(
                MeetingSource::Microphone,
                40_000,
                42_000,
                "Does it have AISDK support?",
            ),
        ];
        let (kept, dropped) = suppress_echo(entries, |_, _| None);
        assert_eq!(dropped, 0);
        assert_eq!(kept.len(), 3);
    }

    #[test]
    fn short_function_words_must_match_exactly() {
        assert!(tokens_match("aick", "aisdk"));
        assert!(!tokens_match("this", "that"));
        assert!(!tokens_match("to", "do"));
        assert!(tokens_match("to", "to"));
    }

    fn manifest() -> MeetingManifest {
        let mut manifest: MeetingManifest = serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "id": "1",
            "title": "Zoom call — 2:30 PM",
            "status": "complete",
            "created_at_ms": 1_760_000_000_000_u64,
            "ended_at_ms": null,
            "duration_ms": 125_000,
            "system": {"file": "system.wav", "samples": 0, "dropped_packets": 0},
            "microphone": {"file": "microphone.wav", "samples": 0, "dropped_packets": 0},
            "error": null
        }))
        .unwrap();
        manifest.app = Some("Zoom".into());
        manifest
    }

    #[test]
    fn an_empty_track_transcribes_to_nothing() {
        let directory = std::env::temp_dir().join(format!(
            "hex-meeting-empty-track-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("microphone.wav");
        hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE as u32,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap()
        .finalize()
        .unwrap();
        let track = transcribe_file(
            |_: &Chunk| -> Result<SpokenTranscript> {
                panic!("an empty track has nothing to transcribe")
            },
            &path,
            TrackTranscript::new(MeetingSource::Microphone, 0),
            &mut EchoEnvelope::default(),
        )
        .unwrap();
        assert!(track.entries.is_empty());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn imported_meetings_label_their_one_track_speaker() {
        let mut manifest = manifest();
        manifest.imported = true;
        let markdown = super::super::markdown::render_document(
            &manifest,
            &[entry(MeetingSource::System, 1_000, 2_000, "Hi.")],
        );
        assert!(
            markdown.contains("**Speaker** · 00:01\nHi.\n"),
            "{markdown}"
        );
        assert!(!markdown.contains("**Them**"), "{markdown}");
    }

    #[test]
    fn markdown_lists_metadata_and_labeled_turns() {
        let markdown = super::super::markdown::render_document(
            &manifest(),
            &[
                entry(MeetingSource::Microphone, 1_000, 2_000, "Hi."),
                entry(MeetingSource::Microphone, 2_500, 3_000, "Can you hear me?"),
                entry(MeetingSource::System, 4_000, 5_000, "Loud and clear."),
            ],
        );
        assert!(markdown.starts_with("# Zoom call — 2:30 PM\n\n- **Date:** "));
        assert!(markdown.contains("- **Duration:** 02:05\n- **App:** Zoom\n"));
        assert!(markdown.contains("**You** · 00:01\nHi. Can you hear me?\n\n"));
        assert!(markdown.contains("**Them** · 00:04\nLoud and clear.\n"));
        assert!(!markdown.contains("Attendees"));
    }

    #[test]
    fn markdown_lists_the_calendar_attendees() {
        let mut manifest = manifest();
        manifest.title = "Q4 launch sync".into();
        manifest.calendar = Some(crate::meeting::MeetingCalendar {
            title: "Q4 launch sync".into(),
            attendees: vec!["Ana Ruiz".into(), "Ben Ito".into()],
        });
        let markdown = super::super::markdown::render_document(&manifest, &[]);
        assert!(markdown.contains("- **App:** Zoom\n- **Attendees:** Ana Ruiz, Ben Ito\n"));
        assert!(!markdown.contains("**Calendar:**"));
    }

    #[test]
    fn export_never_overwrites_and_uses_safe_names() {
        let folder = std::env::temp_dir().join(format!(
            "hex-meeting-export-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        let mut manifest = manifest();
        manifest.title = "Design/sync: Q4?".into();
        let first = export_markdown(&folder, &manifest, &[], false).unwrap();
        let second = export_markdown(&folder, &manifest, &[], false).unwrap();
        assert_ne!(first, second);
        let name = first.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.ends_with(" Design-sync- Q4.md"), "{name}");
        assert!(
            second
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("Q4 (2).md")
        );
        assert!(
            fs::read_to_string(&first)
                .unwrap()
                .contains("_No speech was transcribed._")
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_separated_export_names_the_transcript_and_keeps_the_pair_free() {
        let folder = std::env::temp_dir().join(format!(
            "hex-meeting-export-pair-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        let mut manifest = manifest();
        manifest.title = "Design sync".into();
        let export = export_markdown(&folder, &manifest, &[], true).unwrap();
        assert!(
            export
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with(" Design sync.transcript.md")
        );
        fs::write(
            folder.join(
                export
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .replace(".transcript.md", ".notes.md"),
            ),
            "their notes\n",
        )
        .unwrap();
        let second = export_markdown(&folder, &manifest, &[], true).unwrap();
        assert!(
            second
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with(" Design sync (2).transcript.md")
        );
        fs::remove_dir_all(folder).unwrap();
    }

    /// 7.52 s of two-speaker remote speech without any >= 480 ms pause:
    /// Speaker A speaks `0..3,560 ms`, an exact 80 ms quiet valley sits at
    /// `3,560..3,640 ms` (-58 dBFS), and Speaker B speaks `3,640..7,520 ms`.
    fn two_speaker_handoff_audio() -> Vec<f32> {
        let noise = crate::transcription::pause_segmenter::tests::noise;
        let utterance = crate::transcription::pause_segmenter::tests::utterance;
        let mut seed = 41;
        let mut audio = utterance(&[(3_560, 0)], -70.0);
        audio.extend(noise(80, -58.0, &mut seed));
        audio.extend(utterance(&[(3_880, 0)], -70.0));
        audio
    }

    struct BoundarySpeakerTranscriber {
        boundary_sample: usize,
        chunk_spans: Vec<(usize, usize, usize, usize)>,
    }

    impl ChunkTranscriber for BoundarySpeakerTranscriber {
        fn transcribe_chunk(&mut self, chunk: &Chunk) -> Result<Chunked> {
            let end = chunk.start + chunk.samples.len();
            self.chunk_spans
                .push((chunk.start, end, chunk.overlap, chunk.tail));
            let text = if end <= self.boundary_sample + RATE / 10 {
                "First speaker finishes cleanly."
            } else if chunk.start + RATE / 10 >= self.boundary_sample {
                "Second speaker starts fresh."
            } else {
                "Merged speakers in one chunk."
            };
            let duration_ms = samples_ms(chunk.samples.len()) as i64;
            Ok(Chunked::Done(SpokenTranscript {
                transcript: Transcript {
                    text: text.into(),
                    segments: vec![TranscriptSegment {
                        start_ms: 0,
                        end_ms: duration_ms,
                        text: text.into(),
                    }],
                    words: Vec::new(),
                },
                speech_bounds: None,
            }))
        }
    }

    #[test]
    fn live_floor_handoff_cuts_at_quiet_80ms_valley_with_zero_overlap() {
        let directory = std::env::temp_dir().join(format!(
            "hex-live-floor-handoff-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        fs::create_dir_all(&directory).unwrap();

        let audio = two_speaker_handoff_audio();
        // Without a floor transition, 7.52 s without a >= 480 ms pause stays one chunk.
        let baseline = chunks_of(&audio, 1_024);
        assert_eq!(baseline.len(), 1);

        let floor_transitions = FloorTransitions::default();
        let incomplete = [AtomicBool::new(false), AtomicBool::new(false)];
        let mut worker = rolling::RollingWorker::with_floor_transitions(
            &directory,
            BoundarySpeakerTranscriber {
                boundary_sample: ms_samples(3_600),
                chunk_spans: Vec::new(),
            },
            LiveNames::default(),
            floor_transitions.clone(),
        );

        // Stream the first 5 s of system audio (< 6 s CHUNK_TARGET, so nothing cuts yet).
        for (sec, block) in audio[..5 * RATE].chunks(RATE).enumerate() {
            worker.ingest(
                &incomplete,
                packet(MeetingSource::System, (sec * RATE) as u64, block.to_vec()),
            );
        }
        assert!(worker.pending.is_empty());

        // Speaker B's ring lights at t_ring = 3,950 ms (310 ms onset lag after 3,640 ms).
        // `(t_ring - 800 ms)..=(t_ring + 100 ms)` = `3,150..=4,050 ms` spans the exact
        // `3,560..3,640 ms` 80 ms valley while ignoring 60 ms syllable closures.
        floor_transitions.push_ms(3_950);
        worker.poll_floor_handoffs();
        assert_eq!(worker.pending.len(), 1);
        let first_cut = worker.pending[0].1.samples.len();
        let first_cut_ms = samples_ms(first_cut);
        assert!(
            (3_560..=3_640).contains(&first_cut_ms),
            "expected cut inside 3,560..=3,640 ms 80 ms valley, got {first_cut_ms} ms"
        );
        assert_eq!(worker.pending[0].1.overlap, 0);
        assert_eq!(worker.pending[0].1.tail, 0);

        // Stream the remaining 2.52 s and finish the track.
        for (idx, block) in audio[5 * RATE..].chunks(RATE).enumerate() {
            let pos = ((5 + idx) * RATE) as u64;
            worker.ingest(
                &incomplete,
                packet(MeetingSource::System, pos, block.to_vec()),
            );
        }
        worker.tracks[0]
            .as_mut()
            .unwrap()
            .end(0, &mut worker.envelope, &mut worker.pending);
        assert_eq!(worker.pending.len(), 2);
        assert_eq!(worker.pending[1].1.start, first_cut);
        assert_eq!(worker.pending[1].1.overlap, 0);
        assert_eq!(worker.pending[1].1.tail, 0);

        let now = Instant::now();
        while !worker.pending.is_empty() {
            assert!(worker.step_next(now));
        }
        let entries = &worker.tracks[0].as_ref().unwrap().transcript.entries;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "First speaker finishes cleanly.");
        assert_eq!(entries[1].text, "Second speaker starts fresh.");
        assert_eq!(entries[0].end_ms, entries[1].start_ms);

        // Minimum 1.8 s piece guard: an early silence at 1,400..1,520 ms inside
        // `(2,050 - 800)..=(2,050 + 100)` is ignored in favor of the >= 1.8 s valley
        // at `1,900..2,000 ms`, and a sub-1.8 s switch at 1,200 ms never cuts.
        let noise = crate::transcription::pause_segmenter::tests::noise;
        let utterance = crate::transcription::pause_segmenter::tests::utterance;
        let mut seed = 53;
        let mut clamped_audio = utterance(&[(1_400, 0)], -70.0);
        clamped_audio.extend(noise(120, -60.0, &mut seed));
        clamped_audio.extend(utterance(&[(380, 0)], -70.0));
        clamped_audio.extend(noise(100, -58.0, &mut seed));
        clamped_audio.extend(utterance(&[(3_000, 0)], -70.0));

        let mut chunker = Chunker::new(MeetingSource::System);
        chunker.note_floor_handoff(ms_samples(1_200));
        let mut sub_min_chunks = clamped_audio
            .chunks(1_024)
            .flat_map(|b| chunker.push(b))
            .collect::<Vec<_>>();
        sub_min_chunks.extend(chunker.finish());
        assert_eq!(
            sub_min_chunks.len(),
            1,
            "a < 1.8 s transition must not emit a micro-chunk"
        );

        let mut clamped_chunker = Chunker::new(MeetingSource::System);
        clamped_chunker.note_floor_handoff(ms_samples(2_050));
        let mut clamped_chunks = clamped_audio
            .chunks(1_024)
            .flat_map(|b| clamped_chunker.push(b))
            .collect::<Vec<_>>();
        clamped_chunks.extend(clamped_chunker.finish());
        assert_eq!(clamped_chunks.len(), 2);
        let clamped_cut_ms = samples_ms(clamped_chunks[0].samples.len());
        assert!(
            (1_900..=2_000).contains(&clamped_cut_ms),
            "expected cut >= 1,800 ms inside 1,900..=2,000 ms valley, got {clamped_cut_ms} ms"
        );

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn rapid_sub_800ms_tile_flicker_does_not_trigger_spurious_micro_cuts() {
        let directory = std::env::temp_dir().join(format!(
            "hex-floor-flicker-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        fs::create_dir_all(&directory).unwrap();

        let audio = two_speaker_handoff_audio();

        // 1. Direct Chunker back-and-forth < 800 ms flicker (`3,500 -> 3,900 -> 4,300 ms`)
        // does not split the 7.52 s clip even when an 80 ms valley sits at 3,600 ms.
        let mut chunker = Chunker::new(MeetingSource::System);
        chunker.note_floor_handoff(ms_samples(3_500));
        chunker.note_floor_handoff(ms_samples(3_900));
        chunker.note_floor_handoff(ms_samples(4_300));
        let mut chunks = audio
            .chunks(1_024)
            .flat_map(|block| chunker.push(block))
            .collect::<Vec<_>>();
        chunks.extend(chunker.finish());
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].samples.len(), audio.len());

        // 2. End-to-end speakers.ndjson with a 500 ms tile blip (`3,500..4,000 ms`) and
        // rapid 400 ms crosstalk oscillation (`5,000 -> 5,400 -> 5,800 -> 6,200 ms`)
        // emits zero floor transitions and zero micro-cuts.
        let flickered_ndjson = [
            r#"{"kind":"participant","key":"p1","name":"Alice","is_local":false,"at_ms":0}"#,
            r#"{"kind":"participant","key":"p2","name":"Bob","is_local":false,"at_ms":0}"#,
            r#"{"kind":"floor","at_ms":0,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":500,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":1000,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":2000,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":3000,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":3500,"holder":"p2"}"#,
            r#"{"kind":"floor","at_ms":3900,"holder":"p2"}"#,
            r#"{"kind":"floor","at_ms":4100,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":4600,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":5000,"holder":"p2"}"#,
            r#"{"kind":"floor","at_ms":5400,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":5800,"holder":"p2"}"#,
            r#"{"kind":"floor","at_ms":6200,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":7000,"holder":"p1"}"#,
        ]
        .join("\n")
            + "\n";
        fs::write(directory.join("speakers.ndjson"), flickered_ndjson).unwrap();
        assert!(super::super::speakers::floor_transitions(&directory).is_empty());

        let wav_path = directory.join("system.wav");
        let mut writer = hound::WavWriter::create(
            &wav_path,
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE as u32,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for &sample in &audio {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();

        let mut seen_chunks = 0_usize;
        let rebuilt = transcribe_file(
            |chunk| {
                seen_chunks += 1;
                Ok(Transcript {
                    text: format!("Chunk {seen_chunks}."),
                    segments: vec![TranscriptSegment {
                        start_ms: 0,
                        end_ms: samples_ms(chunk.samples.len()) as i64,
                        text: format!("Chunk {seen_chunks}."),
                    }],
                    words: Vec::new(),
                }
                .into())
            },
            &wav_path,
            TrackTranscript::new(MeetingSource::System, 0),
            &mut EchoEnvelope::default(),
        )
        .unwrap();
        assert_eq!(seen_chunks, 1);
        assert_eq!(rebuilt.entries.len(), 1);

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn transcribe_file_reproduces_live_floor_handoff_cuts_and_degrades_when_missing() {
        let directory = std::env::temp_dir().join(format!(
            "hex-transcribe-file-handoff-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        fs::create_dir_all(&directory).unwrap();

        let audio = two_speaker_handoff_audio();
        let wav_path = directory.join("system.wav");
        let mut writer = hound::WavWriter::create(
            &wav_path,
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE as u32,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for &sample in &audio {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();

        let run_rebuild = |dir: &Path| {
            let mut spans = Vec::new();
            let boundary = ms_samples(3_600);
            let track = transcribe_file(
                |chunk| {
                    let end = chunk.start + chunk.samples.len();
                    spans.push((chunk.start, end, chunk.overlap, chunk.tail));
                    let text = if end <= boundary + RATE / 10 {
                        "First speaker finishes cleanly."
                    } else if chunk.start + RATE / 10 >= boundary {
                        "Second speaker starts fresh."
                    } else {
                        "Merged speakers in one chunk."
                    };
                    Ok(Transcript {
                        text: text.into(),
                        segments: vec![TranscriptSegment {
                            start_ms: 0,
                            end_ms: samples_ms(chunk.samples.len()) as i64,
                            text: text.into(),
                        }],
                        words: Vec::new(),
                    }
                    .into())
                },
                &dir.join("system.wav"),
                TrackTranscript::new(MeetingSource::System, 0),
                &mut EchoEnvelope::default(),
            )
            .unwrap();
            (spans, track.entries)
        };

        // 1. Missing speakers.ndjson: clean no-op, single 7.52 s chunk.
        let (missing_spans, missing_entries) = run_rebuild(&directory);
        assert_eq!(missing_spans, vec![(0, audio.len(), 0, 0)]);
        assert_eq!(missing_entries.len(), 1);

        // 2. Corrupt / partial speakers.ndjson: clean no-op, zero errors.
        fs::write(directory.join("speakers.ndjson"), "{not-valid-json\n").unwrap();
        let (corrupt_spans, _) = run_rebuild(&directory);
        assert_eq!(corrupt_spans, missing_spans);

        // 3. Valid speakers.ndjson with sustained Holder(p1) -> Holder(p2) at t_ring = 3,950 ms:
        // cuts cleanly at the exact same 80 ms valley sample as live rolling!
        let valid_ndjson = [
            r#"{"kind":"participant","key":"p1","name":"Alice","is_local":false,"at_ms":0}"#,
            r#"{"kind":"participant","key":"p2","name":"Bob","is_local":false,"at_ms":0}"#,
            r#"{"kind":"floor","at_ms":0,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":500,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":1000,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":2000,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":3000,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":3500,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":3950,"holder":"p2"}"#,
            r#"{"kind":"floor","at_ms":4450,"holder":"p2"}"#,
            r#"{"kind":"floor","at_ms":4950,"holder":"p2"}"#,
            r#"{"kind":"floor","at_ms":6000,"holder":"p2"}"#,
        ]
        .join("\n")
            + "\n";
        fs::write(directory.join("speakers.ndjson"), valid_ndjson).unwrap();
        let (rebuilt_spans, rebuilt_entries) = run_rebuild(&directory);
        assert_eq!(rebuilt_spans.len(), 2);
        let cut_sample = rebuilt_spans[0].1;
        let cut_ms = samples_ms(cut_sample);
        assert!(
            (3_560..=3_640).contains(&cut_ms),
            "expected WAV rebuild cut inside 3,560..=3,640 ms valley, got {cut_ms} ms"
        );
        assert_eq!(
            rebuilt_spans,
            vec![(0, cut_sample, 0, 0), (cut_sample, audio.len(), 0, 0)]
        );
        assert_eq!(rebuilt_entries.len(), 2);
        assert_eq!(rebuilt_entries[0].text, "First speaker finishes cleanly.");
        assert_eq!(rebuilt_entries[1].text, "Second speaker starts fresh.");

        // Verify live Chunker fed the same transition produces the bit-exact same spans.
        let mut live_chunker = Chunker::new(MeetingSource::System);
        live_chunker.note_floor_handoff(ms_samples(3_950));
        let mut live_chunks = audio
            .chunks(1_024)
            .flat_map(|b| live_chunker.push(b))
            .collect::<Vec<_>>();
        live_chunks.extend(live_chunker.finish());
        let live_spans: Vec<_> = live_chunks
            .iter()
            .map(|c| (c.start, c.start + c.samples.len(), c.overlap, c.tail))
            .collect();
        assert_eq!(rebuilt_spans, live_spans);

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn finalization_skips_one_bad_chunk_with_warning_and_fails_only_if_all_speech_fails() {
        let directory = std::env::temp_dir().join(format!(
            "hex-finalize-resilience-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        fs::create_dir_all(&directory).unwrap();

        let audio = speech(36);
        let wav_path = directory.join("system.wav");
        let mut writer = hound::WavWriter::create(
            &wav_path,
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE as u32,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for &sample in &audio {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();

        let mut m = manifest();
        m.system.samples = audio.len() as u64;
        m.system.sample_rate = Some(RATE as u32);
        m.system.first_arrival_us = Some(0);
        m.microphone.samples = 0;

        // One chunk fails out of 3: completes with remaining entries + warning.
        let mut index = 0_usize;
        let progress = progress::Run::begin(&directory, &m, &[None, None]);
        let outcome = transcribe_tracks_with(
            &directory,
            &m,
            [None, None],
            EchoEnvelope::default(),
            progress,
            |_chunk| {
                index += 1;
                if index == 2 {
                    let err = Err::<(), _>(eyre!("512-token cap"))
                        .wrap_err("transcription failed")
                        .unwrap_err();
                    FinalChunk::Failed(err)
                } else {
                    FinalChunk::Done(SpokenTranscript::from(Transcript {
                        text: format!("Chunk {index}."),
                        ..Default::default()
                    }))
                }
            },
        )
        .expect("a single failing chunk must not fail the entire meeting");
        assert!(index >= 3, "expected at least 3 chunks, got {index}");
        assert_eq!(outcome.entries.len(), index - 1);
        assert_eq!(outcome.warnings.len(), 1);
        assert!(
            outcome.warnings[0].contains("skipped 1 system audio chunk")
                && outcome.warnings[0].contains("512-token cap"),
            "{:?}",
            outcome.warnings
        );

        // Silent chunks + all speech chunks failing must return Err with root cause.
        let mut step = 0_usize;
        let progress = progress::Run::begin(&directory, &m, &[None, None]);
        let all_failed = transcribe_tracks_with(
            &directory,
            &m,
            [None, None],
            EchoEnvelope::default(),
            progress,
            |_chunk| {
                step += 1;
                if step == 1 {
                    FinalChunk::Silent
                } else {
                    let err = Err::<(), _>(eyre!("backend crashed"))
                        .wrap_err("transcription failed")
                        .unwrap_err();
                    FinalChunk::Failed(err)
                }
            },
        );
        let err = all_failed
            .err()
            .expect("all speech chunks failing must fail");
        let full = format!("{err:#}");
        assert!(
            full.contains("transcription failed") && full.contains("backend crashed"),
            "{full}"
        );

        fs::remove_dir_all(directory).unwrap();
    }
}
