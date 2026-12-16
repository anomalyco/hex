//! Transcription helpers: host [`Transcriber`] trait, Apple's SpeechAnalyzer via `scrawl-helper`,
//! word spreading, and capture-clock timestamp normalization.

use std::path::Path;

use anyhow::Result;

use crate::audio::RecordedAudio;
use crate::model::{Keyframe, RgbaFrame, TranscriptData, TranscriptSegment, WordTiming};

/// Keep the previous English default; Hex, not Scrawl, validates model/language support.
pub const DEFAULT_LANGUAGE: &str = "en";

/// Accept language-code syntax without maintaining another list of Hex's languages.
/// Blank resets to English; disallow query delimiters before constructing the API URL.
pub fn language_code(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return Some(DEFAULT_LANGUAGE.into());
    }
    (value.len() <= 35
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && value.as_bytes()[0].is_ascii_alphabetic())
    .then(|| value.to_ascii_lowercase())
}

const MIN_ISLAND_MS: u64 = 120;
const MERGE_GAP_MS: u64 = 700;
const MAX_MERGED_MS: u64 = 30_000;
const MAX_FORCED_MERGE_MS: u64 = 8 * 60_000;
pub const MAX_CLIPS: usize = 24;

/// Speech spans worth one request each: tiny blips dropped, near neighbours joined so a clip
/// holds whole phrases, and never more than `MAX_CLIPS`.
pub fn plan_clips(islands: &[(u64, u64)], duration_ms: u64) -> Vec<(u64, u64)> {
    let mut clips: Vec<(u64, u64)> = Vec::new();
    for &(start, end) in islands {
        let (start, end) = (start.min(duration_ms), end.min(duration_ms));
        if end.saturating_sub(start) < MIN_ISLAND_MS {
            continue;
        }
        match clips.last_mut() {
            Some(last)
                if start.saturating_sub(last.1) < MERGE_GAP_MS && end - last.0 <= MAX_MERGED_MS =>
            {
                last.1 = end;
            }
            _ => clips.push((start, end)),
        }
    }
    while clips.len() > MAX_CLIPS {
        let Some(index) = (1..clips.len())
            .filter(|&i| clips[i].1 - clips[i - 1].0 <= MAX_FORCED_MERGE_MS)
            .min_by_key(|&i| clips[i].0 - clips[i - 1].1)
        else {
            break;
        };
        clips[index - 1].1 = clips[index].1;
        clips.remove(index);
    }
    clips
}

/// Marks that end a sentence or clause, including the full-width forms CJK transcripts use.
pub(crate) const SENTENCE_END: [char; 10] = ['.', '!', '?', ';', ':', '。', '！', '？', '；', '：'];

fn ends_sentence(word: &str) -> bool {
    word.trim_end_matches(['"', '\'', '”', '’', ')', ']'])
        .ends_with(SENTENCE_END)
}

/// Spreads `text` over `start..end`, each word's share weighted by its length. Words tile the
/// span exactly (no gaps, no overlap), so the first begins at `start` and the last ends at `end`.
pub fn spread_words(text: &str, start: u64, end: u64) -> (Vec<TranscriptSegment>, Vec<WordTiming>) {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let end = end.max(start);
    let total: u128 = tokens
        .iter()
        .map(|token| token.chars().count().max(1) as u128)
        .sum();
    let mut words: Vec<WordTiming> = Vec::with_capacity(tokens.len());
    let mut segments = Vec::new();
    let mut segment_start = 0;
    let mut weight: u128 = 0;
    for (index, token) in tokens.iter().enumerate() {
        let at = |weight: u128| start + (u128::from(end - start) * weight / total) as u64;
        let t0 = at(weight);
        weight += token.chars().count().max(1) as u128;
        words.push(WordTiming {
            t0,
            t1: at(weight),
            text: (*token).to_owned(),
        });
        if ends_sentence(token) || index + 1 == tokens.len() {
            let phrase = &words[segment_start..];
            segments.push(TranscriptSegment {
                t0: phrase[0].t0,
                t1: phrase[phrase.len() - 1].t1,
                text: phrase
                    .iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            });
            segment_start = words.len();
        }
    }
    (segments, words)
}

/// Builds sentence segments from word timings when a transcriber returns only `words`.
pub fn segments_from_words(words: &[WordTiming]) -> Vec<TranscriptSegment> {
    let mut segments = Vec::new();
    let mut segment_start = 0;
    for (index, word) in words.iter().enumerate() {
        if ends_sentence(&word.text) || index + 1 == words.len() {
            let phrase = &words[segment_start..=index];
            segments.push(TranscriptSegment {
                t0: phrase[0].t0,
                t1: phrase[phrase.len() - 1].t1,
                text: phrase
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            });
            segment_start = index + 1;
        }
    }
    segments
}

/// Shifts word and segment timestamps by `start_offset_ms` onto the capture clock without
/// altering `segments`.
pub fn shift_transcript(mut transcript: TranscriptData, start_offset_ms: u64) -> TranscriptData {
    if start_offset_ms > 0 {
        for word in &mut transcript.words {
            word.t0 = word.t0.saturating_add(start_offset_ms);
            word.t1 = word.t1.saturating_add(start_offset_ms);
        }
        for segment in &mut transcript.segments {
            segment.t0 = segment.t0.saturating_add(start_offset_ms);
            segment.t1 = segment.t1.saturating_add(start_offset_ms);
        }
    }
    transcript
}

/// Shifts word and segment timestamps by `start_offset_ms` onto the capture clock and populates
/// `segments` from `words` when `segments` is empty (for host [`Transcriber`] implementations
/// that return word timings only).
pub fn normalize_transcript(transcript: TranscriptData, start_offset_ms: u64) -> TranscriptData {
    let mut transcript = shift_transcript(transcript, start_offset_ms);
    if transcript.segments.is_empty() && !transcript.words.is_empty() {
        transcript.segments = segments_from_words(&transcript.words);
    }
    transcript
}

/// How many words a transcript holds: its word times, or the words in its
/// text when the model gave none (GigaAM v3 asks for no timestamps), so a
/// capture that was heard but left untimed never counts as silence.
pub fn word_count(transcript: &TranscriptData) -> usize {
    if transcript.words.is_empty() {
        transcript.text.split_whitespace().count()
    } else {
        transcript.words.len()
    }
}

/// Writes `audio.samples_16k()` WITHOUT `start_offset_ms` padding so [`Transcriber::transcribe`]
/// returns times relative to `audio.samples[0]` and [`transcribe_with`] shifts them once.
fn with_temp_wav<T>(audio: &RecordedAudio, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let samples = audio.samples_16k()?;
    let wav = crate::audio::encode_wav_16k(&samples)?;
    let path = std::env::temp_dir().join(format!(
        "scrawl-transcribe-{}-{}.wav",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    crate::routing::undo::write_private(&path, &wav)?;
    let out = f(&path);
    let _ = std::fs::remove_file(&path);
    out
}

/// Pluggable speech-to-text engine returning words with start/end times (`WordTiming`) and an
/// `estimated` flag (`TranscriptData::estimated`: `false` for measured word times that can cut
/// spoken-cue keyframes, `true` when word times are estimated across speech islands).
///
/// Word times (`t0`, `t1`) returned by [`Self::transcribe`] are milliseconds from
/// `audio.samples[0]`; [`transcribe_with`] shifts them by `audio.start_offset_ms` onto the
/// capture clock.
/// Annotated frames prepared from a capture before its narration is
/// transcribed, for a transcriber that sends them to a model as context.
#[derive(Clone, Default)]
pub struct AnnotationContext {
    pub frames: Vec<(Keyframe, RgbaFrame)>,
    pub duration_ms: u64,
}

pub trait Transcriber: Send + Sync {
    fn transcribe(&self, audio: &RecordedAudio) -> Result<Option<TranscriptData>>;

    /// Transcribes a WAV file when only the file is available. The default
    /// decodes it to samples, so a transcriber that reads `audio.samples`
    /// still works; a transcriber that can read pieces overrides it.
    fn transcribe_wav(&self, wav_path: &Path, _duration_ms: u64) -> Result<Option<TranscriptData>> {
        let bytes = std::fs::read(wav_path)?;
        let samples = crate::audio::decode_wav_16k(&bytes)?;
        self.transcribe(&RecordedAudio::new(samples, 16_000, 0, Vec::new()))
    }

    /// Whether the capture pipeline should render annotated frames before
    /// transcription and pass them to the context-aware methods below.
    fn wants_annotation_context(&self) -> bool {
        false
    }

    /// Transcribes in-memory audio with optional annotated frames. The
    /// default ignores the context and keeps the plain path unchanged.
    fn transcribe_with_context(
        &self,
        audio: &RecordedAudio,
        _context: Option<&AnnotationContext>,
    ) -> Result<Option<TranscriptData>> {
        self.transcribe(audio)
    }

    /// Transcribes a WAV file with optional annotated frames. The default
    /// ignores the context and keeps the plain path unchanged.
    fn transcribe_wav_with_context(
        &self,
        wav_path: &Path,
        duration_ms: u64,
        _context: Option<&AnnotationContext>,
    ) -> Result<Option<TranscriptData>> {
        self.transcribe_wav(wav_path, duration_ms)
    }
}

#[derive(Clone, Debug, Default)]
pub struct AppleTranscriber {
    pub locale: Option<String>,
}

impl Transcriber for AppleTranscriber {
    fn transcribe(&self, audio: &RecordedAudio) -> Result<Option<TranscriptData>> {
        with_temp_wav(audio, |wav_path| Ok(Some(apple(wav_path))))
    }

    fn transcribe_wav(&self, wav_path: &Path, _duration_ms: u64) -> Result<Option<TranscriptData>> {
        Ok(Some(apple(wav_path)))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Engine {
    #[default]
    Apple,
    Hex,
}

impl Engine {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "apple" => Some(Self::Apple),
            "hex" => Some(Self::Hex),
            _ => None,
        }
    }

    pub fn configured() -> Self {
        crate::handoff::engine_config()
            .transcriber
            .as_deref()
            .and_then(Self::parse)
            .unwrap_or_default()
    }
}

#[cfg(target_os = "macos")]
pub const LOCAL_ENGINE_TITLE: &str = "Apple Speech";
#[cfg(not(target_os = "macos"))]
pub const LOCAL_ENGINE_TITLE: &str = "Parakeet (on this PC)";

fn has_audio_samples(audio: &RecordedAudio) -> bool {
    audio.sample_count() > 0
}

/// Missing microphones and a failed transcriber never prevent saving a bundle.
pub fn transcribe(wav: Option<&Path>, audio: Option<&RecordedAudio>) -> TranscriptData {
    transcribe_with(wav, audio, &AppleTranscriber::default())
}

/// Transcribes `audio` (or `wav` when only a WAV file on disk is available) using an explicit
/// [`Transcriber`] implementation (such as a host app's own speech engine), without re-reading
/// a WAV when `audio` is already in memory.
pub fn transcribe_with(
    wav: Option<&Path>,
    audio: Option<&RecordedAudio>,
    transcriber: &dyn Transcriber,
) -> TranscriptData {
    if let Some(audio) = audio.filter(|a| has_audio_samples(a) && !a.is_on_disk()) {
        let missing = match transcriber.transcribe(audio) {
            Ok(Some(transcript)) => return normalize_transcript(transcript, audio.start_offset_ms),
            Ok(None) => transcriber_unavailable(),
            Err(error) => transcriber_failed(&error),
        };
        return TranscriptData {
            source: "offline".into(),
            missing: Some(missing),
            ..Default::default()
        };
    }
    if let Some(wav) = wav {
        let duration_ms = audio.map_or(0, RecordedAudio::duration_ms);
        let missing = match transcriber.transcribe_wav(wav, duration_ms) {
            Ok(Some(transcript)) => return normalize_transcript(transcript, 0),
            Ok(None) => transcriber_unavailable(),
            Err(error) => transcriber_failed(&error),
        };
        return TranscriptData {
            source: "offline".into(),
            missing: Some(missing),
            ..Default::default()
        };
    }
    TranscriptData {
        source: "none".into(),
        ..Default::default()
    }
}

/// Like [`transcribe_with`], with annotated frames prepared before
/// transcription for a context-aware host transcriber.
pub fn transcribe_with_context(
    wav: Option<&Path>,
    audio: Option<&RecordedAudio>,
    transcriber: &dyn Transcriber,
    context: Option<&AnnotationContext>,
) -> TranscriptData {
    if let Some(audio) = audio.filter(|a| has_audio_samples(a) && !a.is_on_disk()) {
        let missing = match transcriber.transcribe_with_context(audio, context) {
            Ok(Some(transcript)) => return normalize_transcript(transcript, audio.start_offset_ms),
            Ok(None) => transcriber_unavailable(),
            Err(error) => transcriber_failed(&error),
        };
        return TranscriptData {
            source: "offline".into(),
            missing: Some(missing),
            ..Default::default()
        };
    }
    if let Some(wav) = wav {
        let duration_ms = audio.map_or(0, RecordedAudio::duration_ms);
        let missing = match transcriber.transcribe_wav_with_context(wav, duration_ms, context) {
            Ok(Some(transcript)) => return normalize_transcript(transcript, 0),
            Ok(None) => transcriber_unavailable(),
            Err(error) => transcriber_failed(&error),
        };
        return TranscriptData {
            source: "offline".into(),
            missing: Some(missing),
            ..Default::default()
        };
    }
    TranscriptData {
        source: "none".into(),
        ..Default::default()
    }
}

fn transcriber_unavailable() -> crate::model::MissingTranscript {
    crate::model::MissingTranscript {
        reason: "Transcriber unavailable.".into(),
        retry: false,
    }
}

fn transcriber_failed(error: &anyhow::Error) -> crate::model::MissingTranscript {
    crate::log::scrawl_log(format!("Transcription failed: {error:#}"));
    crate::model::MissingTranscript {
        reason: format!("Transcription failed ({error:#})."),
        retry: false,
    }
}

fn apple(wav: &Path) -> TranscriptData {
    let transcript = crate::helper::transcribe(wav).unwrap_or_else(|error| {
        crate::log::scrawl_log(format!("{LOCAL_ENGINE_TITLE} failed: {error:#}"));
        TranscriptData {
            source: "offline".into(),
            missing: Some(crate::model::MissingTranscript {
                reason: format!("{LOCAL_ENGINE_TITLE} failed ({error:#})."),
                retry: false,
            }),
            ..Default::default()
        }
    });
    if let Some(missing) = &transcript.missing {
        crate::log::scrawl_log(format!("No transcript: {}", missing.reason));
        if missing.retry {
            crate::speech_model::ensure();
        }
    }
    transcript
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(source: &str) -> TranscriptData {
        TranscriptData {
            source: source.into(),
            ..Default::default()
        }
    }

    #[test]
    fn engine_names_parse_and_unknown_is_not_an_engine() {
        assert_eq!(Engine::parse("hex"), Some(Engine::Hex));
        assert_eq!(Engine::parse(" Apple "), Some(Engine::Apple));
        assert_eq!(Engine::parse("whisper"), None);
        assert_eq!(Engine::default(), Engine::Apple);
    }

    #[test]
    fn no_audio_is_none_without_asking_any_engine() {
        assert_eq!(transcribe(None, None).source, "none");
    }

    #[test]
    fn with_temp_wav_encodes_unshifted_samples_so_offset_is_applied_once() {
        let audio = RecordedAudio::new(vec![0.25; 1_600], 16_000, 500, Vec::new());
        let samples = with_temp_wav(&audio, |wav| {
            let bytes = std::fs::read(wav)?;
            crate::audio::decode_wav_16k(&bytes)
        })
        .unwrap();
        assert_eq!(samples.len(), 1_600);
    }

    #[test]
    fn in_memory_transcriber_shifts_words_and_builds_segments_without_reading_wav() {
        struct InMemory;
        impl Transcriber for InMemory {
            fn transcribe(&self, audio: &RecordedAudio) -> Result<Option<TranscriptData>> {
                assert_eq!(audio.sample_rate, 16_000);
                assert_eq!(audio.samples.len(), 160);
                Ok(Some(TranscriptData {
                    source: "hex".into(),
                    model: Some("parakeet_v3".into()),
                    text: "hello world.".into(),
                    words: vec![
                        WordTiming {
                            t0: 10,
                            t1: 50,
                            text: "hello".into(),
                        },
                        WordTiming {
                            t0: 60,
                            t1: 100,
                            text: "world.".into(),
                        },
                    ],
                    ..Default::default()
                }))
            }
        }

        let audio = RecordedAudio::new(
            vec![0.1; 160],
            16_000,
            250,
            vec![crate::audio::GapSpan {
                start_ms: 0,
                end_ms: 250,
            }],
        );
        let tr = transcribe_with(None, Some(&audio), &InMemory);
        assert_eq!(tr.source, "hex");
        assert_eq!(tr.words[0].t0, 260);
        assert_eq!(tr.words[0].t1, 300);
        assert_eq!(tr.words[1].t0, 310);
        assert_eq!(tr.words[1].t1, 350);
        assert_eq!(tr.segments.len(), 1);
        assert_eq!(tr.segments[0].t0, 260);
        assert_eq!(tr.segments[0].t1, 350);
        assert_eq!(tr.segments[0].text, "hello world.");
    }

    #[test]
    fn a_transcript_without_word_times_counts_the_words_it_says() {
        let untimed = TranscriptData {
            source: "hex".into(),
            text: " make it blue ".into(),
            ..Default::default()
        };
        assert_eq!(word_count(&untimed), 3);
        assert_eq!(word_count(&named("speech-analyzer")), 0);
        let blank = TranscriptData {
            text: " \n ".into(),
            ..Default::default()
        };
        assert_eq!(word_count(&blank), 0, "whitespace alone is silence");

        let timed = TranscriptData {
            text: "make it blue".into(),
            words: vec![
                WordTiming {
                    t0: 0,
                    t1: 200,
                    text: "make".into(),
                },
                WordTiming {
                    t0: 200,
                    t1: 400,
                    text: "it".into(),
                },
            ],
            ..Default::default()
        };
        assert_eq!(word_count(&timed), 2, "the model's own words count");
    }

    #[test]
    fn a_streamed_recording_is_transcribed_from_its_wav() {
        struct FromWav;
        impl Transcriber for FromWav {
            fn transcribe(&self, _: &RecordedAudio) -> Result<Option<TranscriptData>> {
                panic!("a streamed recording must not be transcribed from empty samples");
            }
            fn transcribe_wav(
                &self,
                wav: &Path,
                duration_ms: u64,
            ) -> Result<Option<TranscriptData>> {
                assert_eq!(wav, Path::new("audio.wav"));
                assert_eq!(duration_ms, 6_250);
                Ok(Some(TranscriptData {
                    source: "wav".into(),
                    text: "hello".into(),
                    ..Default::default()
                }))
            }
        }
        let audio = RecordedAudio::on_disk(Path::new("audio.wav"), 96_000, 16_000, 250, Vec::new());
        let transcript = transcribe_with(Some(Path::new("audio.wav")), Some(&audio), &FromWav);
        assert_eq!(transcript.source, "wav");
        assert_eq!(transcript.text, "hello");
        assert_eq!(transcript.missing, None);
    }

    #[test]
    fn a_transcriber_that_declines_or_fails_leaves_the_reason() {
        struct Declines;
        impl Transcriber for Declines {
            fn transcribe(&self, _: &RecordedAudio) -> Result<Option<TranscriptData>> {
                Ok(None)
            }
            fn transcribe_wav(&self, _: &Path, _: u64) -> Result<Option<TranscriptData>> {
                Ok(None)
            }
        }
        struct Fails;
        impl Transcriber for Fails {
            fn transcribe(&self, _: &RecordedAudio) -> Result<Option<TranscriptData>> {
                anyhow::bail!("model missing")
            }
        }
        let audio = RecordedAudio::new(vec![0.1; 160], 16_000, 0, Vec::new());
        let declined = transcribe_with(None, Some(&audio), &Declines);
        assert_eq!(declined.source, "offline");
        let missing = declined.missing.unwrap();
        assert_eq!(missing.reason, "Transcriber unavailable.");
        assert!(!missing.retry);
        let failed = transcribe_with(None, Some(&audio), &Fails);
        assert_eq!(
            failed.missing.unwrap().reason,
            "Transcription failed (model missing)."
        );

        let from_wav = transcribe_with(Some(Path::new("unused.wav")), None, &Declines);
        assert_eq!(from_wav.source, "offline");
        assert_eq!(from_wav.missing.unwrap().reason, "Transcriber unavailable.");
    }
}
