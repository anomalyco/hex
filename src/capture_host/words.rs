//! A capture's words, on the dictation engine's loaded model or Apple's:
//! in-memory samples for a short capture, or `audio.wav` read in pieces for a
//! streamed one.

mod remote;
pub(super) mod rolling;

use std::path::Path;
use std::sync::Arc;
use std::sync::Weak;
use std::sync::atomic::AtomicBool;
#[cfg(not(target_os = "macos"))]
use std::sync::mpsc;

#[cfg(not(target_os = "macos"))]
use std::time::Duration;

use color_eyre::eyre::{Result, eyre};
use scrawl_capture::audio::RecordedAudio;
use scrawl_capture::model::TranscriptData;
#[cfg(target_os = "macos")]
use scrawl_capture::transcribe::AppleTranscriber;
use scrawl_capture::transcribe::Transcriber;

use super::{DICTATION_ENGINE, SAMPLE_RATE, TimedWord, corrected_words, word_lag};
use crate::transcription::engine::TranscriptionEngine;
use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};
use crate::transcription::pieces::{PieceError, Pieces};
use crate::transcription::transcript::TranscriptSegment;

#[cfg(not(target_os = "macos"))]
const WORD_DICTATION_WAIT: Duration = Duration::from_secs(20);

#[cfg(not(target_os = "macos"))]
#[allow(clippy::type_complexity)]
const _: fn(
    &mut crate::transcription::local_transcriber::LocalTranscriber,
    &[f32],
) -> Result<(
    String,
    Vec<crate::transcription::local_transcriber::TimedSpan>,
)> = crate::transcription::local_transcriber::LocalTranscriber::transcribe_words;

/// One transcribed clip or 30 s piece before capture-clock offsetting.
#[derive(Default)]
struct HeardPiece {
    text: String,
    words: Vec<TimedWord>,
    /// True when word times were interpolated from segment bounds rather than
    /// measured per token by the model.
    estimated: bool,
    /// Actual model that ran on the engine thread, when inference executed.
    model: Option<TranscriptionModelId>,
}

/// The transcriber `capture.transcriber` names when a capture is written.
pub(super) struct ChosenTranscriber {
    annotate: bool,
    cancel: Arc<AtomicBool>,
}

impl Default for ChosenTranscriber {
    fn default() -> Self {
        Self {
            annotate: false,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl ChosenTranscriber {
    /// Annotate transcriber with its own default cancel flag (replay path).
    #[cfg(target_os = "macos")]
    pub(super) fn for_annotate() -> Self {
        Self {
            annotate: true,
            ..Self::default()
        }
    }

    /// Shared default transcriber for capture events.
    pub(super) fn arc() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Routes an Annotate capture through Annotate's remote backend when
    /// `use_for.annotate` is enabled; other captures stay local.
    pub(super) fn with_annotate(mut self, annotate: bool, cancel: Arc<AtomicBool>) -> Self {
        self.annotate = annotate;
        self.cancel = cancel;
        self
    }

    fn use_remote(&self) -> bool {
        self.annotate && crate::app_settings::runtime_annotate_enabled()
    }

    fn hex(&self) -> HexTranscriber {
        HexTranscriber {
            engine: DICTATION_ENGINE
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone(),
        }
    }

    fn outcome(
        result: anyhow::Result<Option<TranscriptData>>,
    ) -> anyhow::Result<Option<TranscriptData>> {
        match result {
            Ok(transcript) => Ok(transcript),
            Err(error) => Ok(Some(remote::failed_transcript(error))),
        }
    }
}

impl Transcriber for ChosenTranscriber {
    fn transcribe(&self, audio: &RecordedAudio) -> anyhow::Result<Option<TranscriptData>> {
        if self.use_remote() {
            return Self::outcome(remote::transcribe_audio(audio, None, &self.cancel));
        }
        match crate::app_settings::capture_settings().transcriber {
            crate::app_settings::CaptureTranscriber::Parakeet => self.hex().transcribe(audio),
            #[cfg(target_os = "macos")]
            crate::app_settings::CaptureTranscriber::Apple => {
                AppleTranscriber::default().transcribe(audio)
            }
            // Apple's SpeechAnalyzer is macOS's; elsewhere it is Hex's model.
            #[cfg(not(target_os = "macos"))]
            crate::app_settings::CaptureTranscriber::Apple => self.hex().transcribe(audio),
        }
    }

    fn transcribe_wav(
        &self,
        wav_path: &Path,
        duration_ms: u64,
    ) -> anyhow::Result<Option<TranscriptData>> {
        if self.use_remote() {
            return Self::outcome(remote::transcribe_wav(wav_path, None, &self.cancel));
        }
        match crate::app_settings::capture_settings().transcriber {
            crate::app_settings::CaptureTranscriber::Parakeet => {
                self.hex().transcribe_wav(wav_path, duration_ms)
            }
            #[cfg(target_os = "macos")]
            crate::app_settings::CaptureTranscriber::Apple => {
                AppleTranscriber::default().transcribe_wav(wav_path, duration_ms)
            }
            #[cfg(not(target_os = "macos"))]
            crate::app_settings::CaptureTranscriber::Apple => {
                self.hex().transcribe_wav(wav_path, duration_ms)
            }
        }
    }

    fn wants_annotation_context(&self) -> bool {
        self.use_remote() && crate::app_settings::runtime().1.effective_image_input()
    }

    fn transcribe_with_context(
        &self,
        audio: &RecordedAudio,
        context: Option<&scrawl_capture::transcribe::AnnotationContext>,
    ) -> anyhow::Result<Option<TranscriptData>> {
        if self.use_remote() {
            Self::outcome(remote::transcribe_audio(audio, context, &self.cancel))
        } else {
            self.transcribe(audio)
        }
    }

    fn transcribe_wav_with_context(
        &self,
        wav_path: &Path,
        duration_ms: u64,
        context: Option<&scrawl_capture::transcribe::AnnotationContext>,
    ) -> anyhow::Result<Option<TranscriptData>> {
        if self.use_remote() {
            Self::outcome(remote::transcribe_wav(wav_path, context, &self.cancel))
        } else {
            self.transcribe_wav(wav_path, duration_ms)
        }
    }
}

/// Word-timed transcription on the dictation engine's loaded model. It holds
/// the engine weakly, so a capture still writing never keeps it alive.
struct HexTranscriber {
    engine: Option<Weak<TranscriptionEngine>>,
}

impl Transcriber for HexTranscriber {
    /// Word times are milliseconds from `audio.samples[0]`; the engine moves
    /// them onto the capture's clock and builds the segments.
    fn transcribe(&self, audio: &RecordedAudio) -> anyhow::Result<Option<TranscriptData>> {
        let Some(engine) = &self.engine else {
            return Ok(None);
        };
        let samples = if audio.sample_rate == SAMPLE_RATE {
            audio.samples.clone()
        } else {
            crate::dictation::try_resample_for_parakeet(&audio.samples, audio.sample_rate)
                .map_err(|error| anyhow::anyhow!(error))?
        };
        let (_, selection) = crate::app_settings::transcription_selection();
        let duration_ms = (samples.len() as u64) * 1_000 / u64::from(SAMPLE_RATE);
        let piece = heard_words(samples, |samples| {
            transcribe_words(engine, &selection, samples)
        })
        .map_err(|error| anyhow::anyhow!("{error:#}"))?;
        let model_id = piece.model.unwrap_or(selection.model);
        Ok(Some(transcript(
            piece.text,
            piece.words,
            duration_ms,
            piece.estimated,
            model_id,
        )))
    }

    /// Reads `audio.wav` a piece at a time, so a capture of hours holds about
    /// one 30 s piece rather than the whole session.
    fn transcribe_wav(
        &self,
        wav_path: &Path,
        _duration_ms: u64,
    ) -> anyhow::Result<Option<TranscriptData>> {
        let Some(engine) = &self.engine else {
            return Ok(None);
        };
        let (_, selection) = crate::app_settings::transcription_selection();
        let mut pieces = match Pieces::open(wav_path) {
            Ok(pieces) => pieces,
            // The same answer `transcribe_with` gives for a capture with no audio
            // at all, rather than an empty transcript with no source.
            Err(PieceError::Empty) => {
                return Ok(Some(TranscriptData {
                    source: "none".into(),
                    ..TranscriptData::default()
                }));
            }
            Err(error) => {
                return Err(anyhow::anyhow!(
                    "could not read {}: {error:?}",
                    wav_path.display()
                ));
            }
        };
        let joined = transcribe_pieces(&mut pieces, |piece| {
            heard_words(piece, |piece| transcribe_words(engine, &selection, piece))
        })
        .map_err(|error| anyhow::anyhow!("{error:#}"))?;
        let model_id = joined.actual_model.unwrap_or(selection.model);
        Ok(Some(transcript(
            joined.text,
            joined.words,
            joined.duration_ms,
            joined.estimated,
            model_id,
        )))
    }
}

fn transcript(
    text: String,
    words: Vec<TimedWord>,
    duration_ms: u64,
    spread: bool,
    model_id: TranscriptionModelId,
) -> TranscriptData {
    // A model that gives no word times (GigaAM v3 asks for none) still said
    // the text: `transcribe_pieces` spreads each untimed piece over its own
    // audio, and a clip held in memory is spread over the whole of it, as
    // `hex` does out of process. Both are estimates, never the model's times.
    let (words, estimated) = if !words.is_empty() {
        let lag = (!spread).then(|| word_lag(model_id)).flatten();
        (corrected_words(words, lag), spread)
    } else if text.trim().is_empty() {
        (Vec::new(), false)
    } else {
        let (_, whole) = scrawl_capture::transcribe::spread_words(&text, 0, duration_ms);
        (whole, true)
    };
    TranscriptData {
        source: "hex".into(),
        model: Some(model_id.as_str().into()),
        text,
        words,
        estimated,
        ..TranscriptData::default()
    }
}

/// A clip's or piece's words, with no model run for audio that surely holds
/// no speech (a muted microphone, or the detector heard none): models such as
/// Cohere and Whisper invent long, repeating text for silence (#3160), which
/// dictation and meetings already keep away from them.
fn heard_words(
    samples: Vec<f32>,
    transcribe: impl FnOnce(Vec<f32>) -> Result<HeardPiece>,
) -> Result<HeardPiece> {
    heard_words_with(samples, true, transcribe)
}

/// Remote transcription never loads Silero VAD: it skips pieces whose every
/// 20 ms frame is below -60 dBFS.
fn heard_words_remote(
    samples: Vec<f32>,
    transcribe: impl FnOnce(Vec<f32>) -> Result<HeardPiece>,
) -> Result<HeardPiece> {
    heard_words_with(samples, false, transcribe)
}

fn heard_words_with(
    samples: Vec<f32>,
    speech_detector: bool,
    transcribe: impl FnOnce(Vec<f32>) -> Result<HeardPiece>,
) -> Result<HeardPiece> {
    let silent = if speech_detector {
        crate::transcription::speech_detector::holds_no_speech(&samples)
    } else {
        const SILENCE_POWER: f64 = 1e-6;
        samples.chunks(320).all(|frame| {
            frame
                .iter()
                .map(|sample| f64::from(*sample).powi(2))
                .sum::<f64>()
                / (frame.len() as f64)
                < SILENCE_POWER
        })
    };
    if silent {
        let audio_ms = samples.len() as u64 * 1_000 / u64::from(SAMPLE_RATE);
        tracing::info!(audio_ms, "skipped capture audio with no speech");
        return Ok(HeardPiece::default());
    }
    transcribe(samples)
}

/// Transcribes saved pieces in order, moving each piece's words onto the
/// capture's clock by the audio before it and joining their text with one
/// space. A piece with text but no word times is spread over that piece's own
/// audio, never the whole capture, and `true` says an estimate was made.
#[derive(Default)]
struct TranscribedPieces {
    total_frames: usize,
    text: String,
    words: Vec<TimedWord>,
    duration_ms: u64,
    estimated: bool,
    actual_model: Option<TranscriptionModelId>,
}

fn transcribe_pieces(
    pieces: &mut Pieces,
    mut transcribe: impl FnMut(Vec<f32>) -> Result<HeardPiece>,
) -> Result<TranscribedPieces> {
    let mut joined = TranscribedPieces::default();
    loop {
        let piece = match pieces.next() {
            Ok(Some(piece)) => piece,
            Ok(None) => break,
            Err(error) => return Err(eyre!("could not read the capture's audio: {error:?}")),
        };
        let frames = piece.len();
        joined.append(frames, transcribe(piece)?);
    }
    Ok(joined)
}

impl TranscribedPieces {
    /// Both batch and rolling pieces use the same non-overlapping join.
    /// Repeated words are real audio, not speculative overlaps to deduplicate.
    fn append(&mut self, frames: usize, heard: HeardPiece) {
        let offset_ms = (self.total_frames as i64) * 1_000 / i64::from(SAMPLE_RATE);
        let next_ms = ((self.total_frames + frames) as i64) * 1_000 / i64::from(SAMPLE_RATE);
        if self.actual_model.is_none() {
            self.actual_model = heard.model;
        }
        self.estimated |= heard.estimated;
        let text = heard.text.trim();
        if !text.is_empty() {
            if !self.text.is_empty() {
                self.text.push(' ');
            }
            self.text.push_str(text);
        }
        if heard.words.is_empty() && !text.is_empty() {
            self.words.extend(
                scrawl_capture::transcribe::spread_words(text, 0, (next_ms - offset_ms) as u64)
                    .1
                    .into_iter()
                    .map(|word| TimedWord {
                        start_ms: word.t0 as i64 + offset_ms,
                        end_ms: word.t1 as i64 + offset_ms,
                        text: word.text,
                    }),
            );
            self.estimated = true;
        }
        self.words
            .extend(heard.words.into_iter().map(|word| TimedWord {
                start_ms: word.start_ms + offset_ms,
                end_ms: word.end_ms + offset_ms,
                text: word.text,
            }));
        self.total_frames += frames;
        self.duration_ms = next_ms as u64;
    }

    fn into_transcript(self, model: TranscriptionModelId) -> TranscriptData {
        transcript(
            self.text,
            self.words,
            self.duration_ms,
            self.estimated,
            self.actual_model.unwrap_or(model),
        )
    }
}

/// Whether `error` is Apple Speech reporting that a non-silent audio window
/// held no recognizable words (clicks, keyboard taps, or fan hum), rather than
/// a backend or asset failure.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_apple_speech_no_speech(error: &color_eyre::Report) -> bool {
    error
        .chain()
        .any(|cause| cause.to_string().contains("did not detect any speech"))
}

/// Converts native `Transcript` words (or per-segment spreads when only segment
/// bounds were produced, as with Apple Speech) into `TimedWord`s.
fn words_from_transcript(
    transcript: crate::transcription::transcript::Transcript,
    model: Option<TranscriptionModelId>,
) -> HeardPiece {
    if !transcript.words.is_empty() {
        let words = transcript
            .words
            .into_iter()
            .map(|word| TimedWord {
                start_ms: word.start_ms,
                end_ms: word.end_ms,
                text: word.text,
            })
            .collect();
        return HeardPiece {
            text: transcript.text,
            words,
            estimated: false,
            model,
        };
    }
    let words = words_from_segments(&transcript.segments);
    let estimated = !words.is_empty();
    HeardPiece {
        text: transcript.text,
        words,
        estimated,
        model,
    }
}

/// Spreads each segment's words across that segment's own `[start_ms, end_ms]`
/// bounds so segment-timed models (such as Apple Speech) keep phrase-level
/// placement instead of smearing words across an entire 30 s window.
fn words_from_segments(segments: &[TranscriptSegment]) -> Vec<TimedWord> {
    let mut out = Vec::new();
    for seg in segments {
        let text = seg.text.trim();
        if text.is_empty() {
            continue;
        }
        let start = seg.start_ms.max(0) as u64;
        let end = seg.end_ms.max(seg.start_ms.max(0)) as u64;
        let (_, spread) = scrawl_capture::transcribe::spread_words(text, start, end);
        out.extend(spread.into_iter().map(|word| TimedWord {
            start_ms: word.t0 as i64,
            end_ms: word.t1 as i64,
            text: word.text,
        }));
    }
    out
}

/// The clip's text and words on the dictation engine's warm model.
#[cfg(target_os = "macos")]
fn transcribe_words(
    engine: &Weak<TranscriptionEngine>,
    selection: &TranscriptionSelection,
    samples: Vec<f32>,
) -> Result<HeardPiece> {
    match crate::parakeet::transcribe_with_words(engine, selection, samples) {
        Ok(transcript) => Ok(words_from_transcript(transcript, Some(selection.model))),
        Err(error) if is_apple_speech_no_speech(&error) => Ok(HeardPiece {
            model: Some(selection.model),
            ..HeardPiece::default()
        }),
        Err(error) => Err(error),
    }
}

#[cfg(not(target_os = "macos"))]
fn wait_for_dictation_idle() -> Result<()> {
    if !crate::transcription::engine::wait_for_dictation_transcription(WORD_DICTATION_WAIT) {
        return Err(eyre!("Hex is quitting"));
    }
    Ok(())
}

/// The clip's text and words, as one foreground request on the Linux or
/// Windows listener's engine: after the dictation already sent, never inside
/// a live stream. Its model is whatever the listener has loaded.
#[cfg(not(target_os = "macos"))]
fn transcribe_words(
    engine: &Weak<TranscriptionEngine>,
    _selection: &TranscriptionSelection,
    samples: Vec<f32>,
) -> Result<HeardPiece> {
    if samples.is_empty() {
        return Ok(HeardPiece::default());
    }
    wait_for_dictation_idle()?;
    let (send, transcript) = mpsc::sync_channel(1);
    let offline: crate::transcription::engine::Offline = Box::new(move |model, samples| {
        let model_id = model.model_id();
        let result = model
            .transcribe_timed(samples)
            .map_err(|error| format!("{error:#}"))?;
        let text = result.text.clone();
        let _ = send.send((model_id, result));
        Ok(text.into())
    });
    engine
        .upgrade()
        .ok_or_else(|| eyre!("the transcription engine stopped"))?
        .foreground(samples, offline)?
        .wait()
        .map_err(|error| eyre!(error))?;
    let (model_id, result) = transcript
        .try_recv()
        .map_err(|_| eyre!("the transcription returned no words"))?;
    Ok(words_from_transcript(result, Some(model_id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone with one quiet 100 ms at 28.0 s: the quietest window in the first
    /// piece's last five seconds, at an odd sample, so its cut lands off a
    /// whole-millisecond boundary.
    fn paced(seconds: usize) -> Vec<f32> {
        let mut samples = vec![0.25_f32; 16_000 * seconds];
        for sample in &mut samples[448_001..448_001 + 1_600] {
            *sample = 0.0;
        }
        samples
    }

    fn wav(name: &str, samples: &[f32]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "hex-capture-words-{name}-{}.wav",
            std::process::id()
        ));
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for sample in samples {
            writer
                .write_sample(scrawl_capture::audio::pcm16(*sample))
                .unwrap();
        }
        writer.finalize().unwrap();
        path
    }

    #[test]
    fn pieces_past_the_first_window_keep_their_place_on_the_clock() {
        let path = wav("offset", &paced(61));
        let mut pieces = Pieces::open(&path).unwrap();
        let mut frames = Vec::new();
        let TranscribedPieces {
            text,
            words,
            duration_ms,
            estimated,
            ..
        } = transcribe_pieces(&mut pieces, |piece| {
            frames.push(piece.len());
            Ok(HeardPiece {
                text: format!("piece {}", frames.len()),
                words: vec![TimedWord {
                    start_ms: 0,
                    end_ms: 500,
                    text: "word".into(),
                }],
                estimated: false,
                model: None,
            })
        })
        .unwrap();
        let _ = std::fs::remove_file(&path);

        assert_eq!(frames.len(), 3, "61 s is three pieces");
        assert_eq!(text, "piece 1 piece 2 piece 3");
        assert_eq!(words.len(), 3);
        assert_eq!(duration_ms, 61_000, "the clip's whole length");
        assert!(!estimated, "the model timed every piece");
        assert!(
            frames.iter().any(|&frames| frames % 16 != 0),
            "the fixture cuts pieces at odd sample counts: {frames:?}"
        );
        let mut total = 0_usize;
        for (index, word) in words.iter().enumerate() {
            let offset_ms = (total as i64) * 1_000 / 16_000;
            assert_eq!(word.start_ms, offset_ms, "word {index} stays on the clock");
            assert_eq!(word.end_ms, offset_ms + 500);
            total += frames[index];
        }
        assert!(
            words[1].start_ms >= 28_000,
            "the second window is past 28 s"
        );
        assert!(words[2].start_ms >= 57_000, "the third window is past 57 s");
    }

    /// A model that gives no word times (GigaAM v3) said the text, so the
    /// capture's words are spread over the clip as estimated times rather
    /// than left empty for the editor and the keyframes.
    #[test]
    fn a_model_without_word_times_spreads_its_text_over_the_clip() {
        let model = TranscriptionModelId::GigaAmV3;
        let untimed = transcript("make it blue".into(), Vec::new(), 4_000, false, model);
        assert!(untimed.estimated, "spread times are estimates");
        assert_eq!(untimed.text, "make it blue");
        assert_eq!(
            untimed
                .words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>(),
            ["make", "it", "blue"]
        );
        assert_eq!(untimed.words[0].t0, 0);
        assert_eq!(untimed.words[2].t1, 4_000, "the words tile the clip");

        let silent = transcript("  ".into(), Vec::new(), 4_000, false, model);
        assert!(silent.words.is_empty() && !silent.estimated);

        // A piece the pieces path already spread is kept, never spread again.
        let pieced = transcript(
            "late words".into(),
            vec![TimedWord {
                start_ms: 31_000,
                end_ms: 32_000,
                text: "late".into(),
            }],
            61_000,
            true,
            model,
        );
        assert!(pieced.estimated, "the pieces' spread stays an estimate");
        assert_eq!(pieced.words.len(), 1, "already spread");

        let timed = transcript(
            "make it blue".into(),
            vec![TimedWord {
                start_ms: 100,
                end_ms: 300,
                text: "make".into(),
            }],
            4_000,
            false,
            model,
        );
        assert!(!timed.estimated, "a model's own times stay measured");
        assert_eq!(timed.words.len(), 1);
    }

    /// A muted microphone's capture never reaches the model, with or without
    /// the speech detector, while quiet audio still does.
    #[test]
    fn a_silent_capture_never_reaches_the_model() {
        let _unavailable = crate::transcription::speech_detector::override_for_test(None);
        let mut ran = 0;
        let heard = heard_words(vec![0.0; 16_000 * 20], |_| {
            ran += 1;
            Ok(HeardPiece {
                text: "invented".into(),
                ..HeardPiece::default()
            })
        })
        .unwrap();
        assert_eq!((heard.text.as_str(), heard.words.len(), ran), ("", 0, 0));

        let heard = heard_words(vec![0.001; 16_000], |_| {
            ran += 1;
            Ok(HeardPiece {
                text: "quiet words".into(),
                ..HeardPiece::default()
            })
        })
        .unwrap();
        assert_eq!((heard.text.as_str(), ran), ("quiet words", 1));
    }

    /// A piece with text but no word times is spread over that piece's own
    /// 30 s of audio, never the whole capture: a minute in, its words start a
    /// minute in, and a silent piece between adds nothing.
    #[test]
    fn an_untimed_piece_spreads_over_its_own_audio_only() {
        let path = wav("untimed", &paced(61));
        let mut pieces = Pieces::open(&path).unwrap();
        let mut frames = Vec::new();
        let mut said = ["first piece said", "", "late words"].into_iter();
        let TranscribedPieces {
            text,
            words,
            duration_ms,
            estimated,
            ..
        } = transcribe_pieces(&mut pieces, |piece| {
            frames.push(piece.len());
            Ok(HeardPiece {
                text: said.next().unwrap_or_default().to_string(),
                ..HeardPiece::default()
            })
        })
        .unwrap();
        let _ = std::fs::remove_file(&path);

        assert_eq!(frames.len(), 3, "61 s is three pieces");
        assert_eq!(text, "first piece said late words", "silence adds nothing");
        assert!(estimated, "spread times are estimates");
        assert_eq!(
            words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>(),
            ["first", "piece", "said", "late", "words"]
        );

        let at = |frames: usize| (frames as u64) * 1_000 / 16_000;
        let first_end = at(frames[0]);
        let last_start = at(frames[0] + frames[1]);
        assert_eq!(words[0].start_ms, 0);
        assert_eq!(
            words[2].end_ms, first_end as i64,
            "the first piece's words tile its own audio"
        );
        assert_eq!(
            words[3].start_ms, last_start as i64,
            "the last piece's words start at its own offset"
        );
        assert_eq!(words[4].end_ms, duration_ms as i64);
        assert!(
            (30_000..61_000).contains(&last_start),
            "the last piece sits past the first: {last_start}"
        );
    }

    #[test]
    fn apple_speech_no_speech_is_treated_as_empty_and_segments_preserve_bounds() {
        let err = eyre!("Apple Speech did not detect any speech.");
        assert!(is_apple_speech_no_speech(&err));
        assert!(!is_apple_speech_no_speech(&eyre!(
            "Speech Recognition access is required to use Apple Speech."
        )));

        let piece = words_from_transcript(
            crate::transcription::transcript::Transcript {
                text: "click here then save".into(),
                segments: vec![
                    TranscriptSegment {
                        start_ms: 1_200,
                        end_ms: 1_800,
                        text: "click here".into(),
                    },
                    TranscriptSegment {
                        start_ms: 8_000,
                        end_ms: 8_600,
                        text: "then save".into(),
                    },
                ],
                words: Vec::new(),
            },
            Some(TranscriptionModelId::AppleSpeech),
        );
        assert!(
            piece.estimated,
            "segment-spread word times are marked estimated"
        );
        assert_eq!(piece.words.len(), 4);
        assert_eq!(piece.words[0].start_ms, 1_200);
        assert_eq!(piece.words[1].end_ms, 1_800);
        assert_eq!(piece.words[2].start_ms, 8_000);
        assert_eq!(piece.words[3].end_ms, 8_600);
    }
}
