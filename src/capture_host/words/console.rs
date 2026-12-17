//! OpenCode Console transcription for full Annotate captures. Every non-silent
//! audio piece carries one JPEG of the annotated screen frames for that
//! time window, alongside the 16 kHz WAV, in the existing Console request.

use std::collections::HashMap;
use std::path::Path;

use color_eyre::eyre::{Result, eyre};
use scrawl_capture::audio::RecordedAudio;
use scrawl_capture::model::{Keyframe, KeyframeReason, RgbaFrame, TranscriptData, WordTiming};
use scrawl_capture::render;
use scrawl_capture::scale;
use scrawl_capture::transcribe::AnnotationContext;

use super::{HeardPiece, TranscribedPieces, heard_words};
use crate::capture_host::SAMPLE_RATE;
use crate::console::{Console, RemoteModel};
use crate::dictation::attachment::{SCREENSHOT_LONG_EDGE, encode_jpeg};
use crate::transcription::pieces::{PIECE_SAMPLES, PieceError, Pieces};
use crate::transcription::remote::{self, RemoteImage, RemoteRequest};

/// At most this many annotated frames from one audio piece go into its
/// context image. More frames become smaller in a contact sheet.
const MAX_CONTEXT_FRAMES: usize = 4;

struct Session<'a> {
    console: Console,
    model: RemoteModel,
    variant: Option<String>,
    context: &'a AnnotationContext,
    encoded: HashMap<Vec<u64>, Vec<u8>>,
}

impl<'a> Session<'a> {
    fn new(context: Option<&'a AnnotationContext>) -> Result<Self> {
        let context = context.ok_or_else(|| {
            eyre!(
                "{}",
                remote::failure(
                    "no annotated screen frame was available for Console transcription"
                )
            )
        })?;
        if context.frames.is_empty() {
            return Err(eyre!(
                "{}",
                remote::failure(
                    "no annotated screen frame was available for Console transcription"
                )
            ));
        }
        let selected = crate::app_settings::runtime_console();
        if selected.provider_key.is_empty() || selected.model_id.is_empty() {
            return Err(eyre!(
                "{}",
                remote::failure(
                    "choose an OpenCode Console model in General (turn on Labs › OpenCode Console to sign in and configure one) before transcribing annotations with Console"
                )
            ));
        }
        let console = crate::console::shared().map_err(|error| {
            eyre!(
                "{}",
                remote::failure(format!("could not open the Console session: {error}"))
            )
        })?;
        let models = console.models(true).map_err(|error| {
            eyre!(
                "{}",
                remote::failure(format!("could not load Console models: {error}"))
            )
        })?;
        let model = models
            .into_iter()
            .find(|model| model.matches(&selected.provider_key, &selected.model_id) && model.image_input)
            .ok_or_else(|| {
                eyre!(
                    "{}",
                    remote::failure(
                        "the selected OpenCode Console model is unavailable or does not accept images"
                    )
                )
            })?;
        let variant = remote::chosen_variant(&selected.variant);
        Ok(Self {
            console,
            model,
            variant,
            context,
            encoded: HashMap::new(),
        })
    }

    fn transcribe_piece(
        &mut self,
        samples: Vec<f32>,
        start_ms: u64,
        end_ms: u64,
    ) -> Result<HeardPiece> {
        let indices = select_indices(&self.context.frames, start_ms, end_ms);
        let Some(&first) = indices.first() else {
            return Err(eyre!(
                "{}",
                remote::failure(
                    "no annotated screen frame was available for Console transcription"
                )
            ));
        };
        let key: Vec<u64> = indices
            .iter()
            .map(|&index| self.context.frames[index].0.t)
            .collect();
        let jpeg = if let Some(bytes) = self.encoded.get(&key) {
            bytes.clone()
        } else {
            let frame = if indices.len() == 1 {
                self.context.frames[first].1.clone()
            } else {
                let subset: Vec<(Keyframe, RgbaFrame)> = indices
                    .iter()
                    .map(|&index| self.context.frames[index].clone())
                    .collect();
                render::render_contact_sheet_for_duration(self.context.duration_ms, &subset)
            };
            let bytes = encode_frame(&frame)?;
            self.encoded.insert(key, bytes.clone());
            bytes
        };
        let request = RemoteRequest {
            model: self.model.clone(),
            variant: self.variant.clone(),
            samples,
            clipboard: None,
            hotwords: None,
            ocr_prompt: None,
            image: Some(RemoteImage::new("image/jpeg", jpeg)),
        };
        let transcribed =
            remote::transcribe(&self.console, request).map_err(|error| eyre!("{error}"))?;
        Ok(HeardPiece {
            text: transcribed.text,
            ..Default::default()
        })
    }
}

/// Frames in the piece's window; when none fall there, the latest earlier
/// frame (or the first frame). More than four frames in a piece keep marked
/// or laser frames first, then those nearest the piece midpoint.
fn select_indices(frames: &[(Keyframe, RgbaFrame)], start_ms: u64, end_ms: u64) -> Vec<usize> {
    if frames.is_empty() {
        return Vec::new();
    }
    let mut in_window: Vec<usize> = frames
        .iter()
        .enumerate()
        .filter(|(_, (keyframe, _))| keyframe.t >= start_ms && keyframe.t <= end_ms)
        .map(|(index, _)| index)
        .collect();
    if in_window.is_empty() {
        let earlier = frames
            .iter()
            .enumerate()
            .filter(|(_, (keyframe, _))| keyframe.t <= end_ms)
            .max_by_key(|(_, (keyframe, _))| keyframe.t)
            .map(|(index, _)| index);
        return vec![earlier.unwrap_or(0)];
    }
    if in_window.len() > MAX_CONTEXT_FRAMES {
        let middle = start_ms + (end_ms.saturating_sub(start_ms)) / 2;
        in_window.sort_by_key(|&index| {
            let keyframe = &frames[index].0;
            let marked = matches!(
                keyframe.reason,
                KeyframeReason::Mark | KeyframeReason::Laser
            );
            (!marked, keyframe.t.abs_diff(middle))
        });
        in_window.truncate(MAX_CONTEXT_FRAMES);
        in_window.sort_by_key(|&index| frames[index].0.t);
    }
    in_window
}

fn encode_frame(frame: &RgbaFrame) -> Result<Vec<u8>> {
    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 {
        return Err(eyre!(
            "{}",
            remote::failure("the annotated screen frame was empty")
        ));
    }
    let (width, height, rgba) = if width.max(height) > SCREENSHOT_LONG_EDGE {
        let scale_factor = f64::from(SCREENSHOT_LONG_EDGE) / f64::from(width.max(height));
        let scaled_width = ((f64::from(width) * scale_factor).round() as u32).max(1);
        let scaled_height = ((f64::from(height) * scale_factor).round() as u32).max(1);
        let resized = scale::resize(frame, scaled_width, scaled_height);
        (scaled_width, scaled_height, resized.rgba)
    } else {
        (width, height, frame.rgba.clone())
    };
    let image = encode_jpeg(width, height, &rgba).map_err(|_| {
        eyre!(
            "{}",
            remote::failure("could not encode the annotated screen frame as JPEG")
        )
    })?;
    Ok(image.bytes)
}

fn into_transcript(joined: TranscribedPieces, model: &RemoteModel) -> TranscriptData {
    let words = joined
        .words
        .into_iter()
        .map(|word| WordTiming {
            t0: u64::try_from(word.start_ms).unwrap_or(0),
            t1: u64::try_from(word.end_ms).unwrap_or(0),
            text: word.text,
        })
        .collect();
    TranscriptData {
        source: "remote".into(),
        model: Some(model.wire_model()),
        text: joined.text,
        words,
        estimated: joined.estimated,
        ..Default::default()
    }
}

pub(super) fn transcribe_wav(
    wav_path: &Path,
    context: Option<&AnnotationContext>,
) -> anyhow::Result<Option<TranscriptData>> {
    transcribe_wav_inner(wav_path, context).map_err(|error| anyhow::anyhow!("{error:#}"))
}

/// A Console capture failure keeps the bundle and records that the remote
/// path failed, never an offline/local retry.
pub(super) fn failed_transcript(error: anyhow::Error) -> TranscriptData {
    scrawl_capture::log::scrawl_log(format!("Transcription failed: {error:#}"));
    TranscriptData {
        source: "remote".into(),
        missing: Some(scrawl_capture::model::MissingTranscript {
            reason: format!("Transcription failed ({error:#})."),
            retry: false,
        }),
        ..Default::default()
    }
}

fn transcribe_wav_inner(
    wav_path: &Path,
    context: Option<&AnnotationContext>,
) -> Result<Option<TranscriptData>> {
    let mut pieces = match Pieces::open(wav_path) {
        Ok(pieces) => pieces,
        Err(PieceError::Empty) => {
            return Ok(Some(TranscriptData {
                source: "none".into(),
                ..Default::default()
            }));
        }
        Err(error) => {
            return Err(eyre!("could not read {}: {error:?}", wav_path.display()));
        }
    };
    let mut session: Option<Session<'_>> = None;
    let mut joined = TranscribedPieces::default();
    let mut total_frames = 0_usize;
    loop {
        let piece = match pieces.next() {
            Ok(Some(piece)) => piece,
            Ok(None) => break,
            Err(error) => {
                return Err(eyre!("could not read the capture's audio: {error:?}"));
            }
        };
        let frames = piece.len();
        let start_ms = total_frames as u64 * 1_000 / u64::from(SAMPLE_RATE);
        let next_frames = total_frames + frames;
        let end_ms = next_frames as u64 * 1_000 / u64::from(SAMPLE_RATE);
        let heard = heard_words(piece, |samples| {
            let session = match session.as_mut() {
                Some(session) => session,
                None => session.insert(Session::new(context)?),
            };
            session.transcribe_piece(samples, start_ms, end_ms)
        })?;
        joined.append(frames, heard);
        total_frames = next_frames;
    }
    match session {
        Some(session) => Ok(Some(into_transcript(joined, &session.model))),
        None => Ok(Some(TranscriptData {
            source: "remote".into(),
            ..Default::default()
        })),
    }
}

pub(super) fn transcribe_audio(
    audio: &RecordedAudio,
    context: Option<&AnnotationContext>,
) -> anyhow::Result<Option<TranscriptData>> {
    transcribe_audio_inner(audio, context).map_err(|error| anyhow::anyhow!("{error:#}"))
}

fn transcribe_audio_inner(
    audio: &RecordedAudio,
    context: Option<&AnnotationContext>,
) -> Result<Option<TranscriptData>> {
    let samples = if audio.sample_rate == SAMPLE_RATE {
        audio.samples.clone()
    } else {
        crate::dictation::try_resample_for_parakeet(&audio.samples, audio.sample_rate)
            .map_err(|error| eyre!(error))?
    };
    if samples.is_empty() {
        return Ok(Some(TranscriptData {
            source: "none".into(),
            ..Default::default()
        }));
    }
    let mut session: Option<Session<'_>> = None;
    let mut joined = TranscribedPieces::default();
    let mut total_frames = 0_usize;
    let clock_offset = audio.start_offset_ms;
    for piece in samples.chunks(PIECE_SAMPLES) {
        let frames = piece.len();
        let start_ms = total_frames as u64 * 1_000 / u64::from(SAMPLE_RATE);
        let next_frames = total_frames + frames;
        let end_ms = next_frames as u64 * 1_000 / u64::from(SAMPLE_RATE);
        let owned = piece.to_vec();
        let heard = heard_words(owned, |samples| {
            let session = match session.as_mut() {
                Some(session) => session,
                None => session.insert(Session::new(context)?),
            };
            session.transcribe_piece(samples, start_ms + clock_offset, end_ms + clock_offset)
        })?;
        joined.append(frames, heard);
        total_frames = next_frames;
    }
    match session {
        Some(session) => Ok(Some(into_transcript(joined, &session.model))),
        None => Ok(Some(TranscriptData {
            source: "remote".into(),
            ..Default::default()
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scrawl_capture::model::KeyframeReason;

    fn frame(t: u64, reason: KeyframeReason) -> (Keyframe, RgbaFrame) {
        (
            Keyframe {
                index: 1,
                t,
                reason,
                file: "frames/frame-01.png".into(),
                event: String::new(),
                said: None,
                mark_id: None,
                cursor: None,
            },
            RgbaFrame::new(t, 16, 16, vec![0; 16 * 16 * 4]),
        )
    }

    #[test]
    fn a_piece_picks_its_window_then_the_latest_earlier_frame() {
        let frames = vec![
            frame(1_000, KeyframeReason::Initial),
            frame(10_000, KeyframeReason::Mark),
            frame(40_000, KeyframeReason::Laser),
        ];
        assert_eq!(select_indices(&frames, 0, 30_000), vec![0, 1]);
        assert_eq!(select_indices(&frames, 31_000, 50_000), vec![2]);
        assert_eq!(select_indices(&frames, 50_000, 60_000), vec![2]);
        assert!(select_indices(&[], 0, 30_000).is_empty());
    }

    #[test]
    fn at_most_four_frames_keep_marked_frames_first() {
        let frames = (0..6)
            .map(|index| {
                frame(
                    index * 1_000,
                    if index == 5 {
                        KeyframeReason::Mark
                    } else {
                        KeyframeReason::SceneChange
                    },
                )
            })
            .collect::<Vec<_>>();
        let selected = select_indices(&frames, 0, 10_000);
        assert_eq!(selected.len(), MAX_CONTEXT_FRAMES);
        assert!(selected.contains(&5));
        assert!(
            selected
                .windows(2)
                .all(|pair| frames[pair[0]].0.t < frames[pair[1]].0.t)
        );
    }

    #[test]
    fn silent_audio_skips_console_configuration_and_network() {
        let path = std::env::temp_dir().join(format!(
            "hex-console-annotate-silent-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let wav = scrawl_capture::audio::encode_wav_16k(&vec![0.0_f32; 16_000]).unwrap();
        std::fs::write(&path, wav).unwrap();
        let transcript = transcribe_wav_inner(&path, None)
            .expect("silence is not a configuration failure")
            .expect("a transcript result");
        let _ = std::fs::remove_file(&path);
        assert_eq!(transcript.source, "remote");
        assert!(transcript.text.is_empty());
        assert!(transcript.missing.is_none());
    }

    #[test]
    fn a_frame_encodes_as_bounded_jpeg_and_missing_context_is_explicit() {
        let (_, sample) = frame(0, KeyframeReason::Initial);
        let jpeg = encode_frame(&sample).expect("a solid frame encodes");
        assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]));
        assert!(jpeg.len() <= crate::dictation::attachment::MAX_JPEG_BYTES);
        let error = Session::new(None)
            .err()
            .expect("no context fails")
            .to_string();
        assert!(error.contains("Remote transcription"), "{error}");
    }
}
