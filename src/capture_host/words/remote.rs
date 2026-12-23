//! Remote transcription for full Annotate captures. When the selected remote
//! model accepts images, every non-silent audio piece carries one JPEG of the
//! annotated screen frames for that time window (alongside the 16 kHz WAV);
//! otherwise the same backend receives audio only.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use color_eyre::eyre::{Result, eyre};
use scrawl_capture::audio::RecordedAudio;
use scrawl_capture::model::{Keyframe, KeyframeReason, RgbaFrame, TranscriptData, WordTiming};
use scrawl_capture::render;
use scrawl_capture::scale;
use scrawl_capture::transcribe::AnnotationContext;

use super::{HeardPiece, TranscribedPieces, heard_words_remote};
use crate::capture_host::SAMPLE_RATE;
use crate::dictation::attachment::{SCREENSHOT_LONG_EDGE, encode_jpeg};
use crate::transcription::pieces::{PIECE_SAMPLES, PieceError, Pieces};
use crate::transcription::remote::{self, RemoteImage, RemoteRequest, RemoteTarget};

/// At most this many annotated frames from one audio piece go into its
/// context image. More frames become smaller in a contact sheet.
const MAX_CONTEXT_FRAMES: usize = 4;

struct Session<'a> {
    target: RemoteTarget,
    image_input: bool,
    cancel: &'a Arc<AtomicBool>,
    context: Option<&'a AnnotationContext>,
    encoded: HashMap<Vec<u64>, Vec<u8>>,
}

impl<'a> Session<'a> {
    fn new(context: Option<&'a AnnotationContext>, cancel: &'a Arc<AtomicBool>) -> Result<Self> {
        let (_, settings) = crate::app_settings::runtime();
        let (target, capabilities) = remote::capture::selected_target(settings.backend, &settings);
        let target = target.map_err(|error| eyre!("{error}"))?;
        let image_input = capabilities.is_some_and(|(_, image)| image);
        Ok(Self {
            target,
            image_input,
            cancel,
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
        let image = if should_encode_context(self.image_input, self.context)
            && let Some(context) = self.context
        {
            self.context_image(context, start_ms, end_ms)?
        } else {
            None
        };
        let request = RemoteRequest {
            target: self.target.clone(),
            samples,
            hotwords: None,
            image,
        };
        let transcribed =
            remote::transcribe(request, self.cancel).map_err(|error| eyre!("{error}"))?;
        Ok(HeardPiece {
            text: transcribed.text,
            ..Default::default()
        })
    }

    fn context_image(
        &mut self,
        context: &AnnotationContext,
        start_ms: u64,
        end_ms: u64,
    ) -> Result<Option<RemoteImage>> {
        let indices = select_indices(&context.frames, start_ms, end_ms);
        let Some(&first) = indices.first() else {
            return Ok(None);
        };
        let key: Vec<u64> = indices
            .iter()
            .map(|&index| context.frames[index].0.t)
            .collect();
        let jpeg = if let Some(bytes) = self.encoded.get(&key) {
            bytes.clone()
        } else {
            let frame = if indices.len() == 1 {
                context.frames[first].1.clone()
            } else {
                let subset: Vec<(Keyframe, RgbaFrame)> = indices
                    .iter()
                    .map(|&index| context.frames[index].clone())
                    .collect();
                render::render_contact_sheet_for_duration(context.duration_ms, &subset)
            };
            let bytes = encode_frame(&frame)?;
            self.encoded.insert(key, bytes.clone());
            bytes
        };
        Ok(Some(RemoteImage::new("image/jpeg", jpeg)))
    }
}

/// Annotated frames are attached only when the selected model accepts images
/// and the capture rendered at least one frame; otherwise audio goes alone.
fn should_encode_context(image_input: bool, context: Option<&AnnotationContext>) -> bool {
    image_input && context.is_some_and(|context| !context.frames.is_empty())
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

fn into_transcript(joined: TranscribedPieces, target: &RemoteTarget) -> TranscriptData {
    let words = joined
        .words
        .into_iter()
        .map(|word| WordTiming {
            t0: u64::try_from(word.start_ms).unwrap_or(0),
            t1: u64::try_from(word.end_ms).unwrap_or(0),
            text: word.text,
        })
        .collect();
    let model = match target {
        RemoteTarget::Console { model, .. }
        | RemoteTarget::Opencode { model, .. }
        | RemoteTarget::OpencodeRemote { model, .. } => model.wire_model(),
        RemoteTarget::Custom { model_id, .. } => model_id.clone(),
    };
    TranscriptData {
        source: "remote".into(),
        model: Some(model),
        text: joined.text,
        words,
        estimated: joined.estimated,
        ..Default::default()
    }
}

pub(super) fn transcribe_wav(
    wav_path: &Path,
    context: Option<&AnnotationContext>,
    cancel: &Arc<AtomicBool>,
) -> anyhow::Result<Option<TranscriptData>> {
    transcribe_wav_inner(wav_path, context, cancel).map_err(|error| anyhow::anyhow!("{error:#}"))
}

/// A remote capture failure keeps the bundle and records that the remote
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
    cancel: &Arc<AtomicBool>,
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
        let heard = heard_words_remote(piece, |samples| {
            let session = match session.as_mut() {
                Some(session) => session,
                None => session.insert(Session::new(context, cancel)?),
            };
            session.transcribe_piece(samples, start_ms, end_ms)
        })?;
        joined.append(frames, heard);
        total_frames = next_frames;
    }
    match session {
        Some(session) => Ok(Some(into_transcript(joined, &session.target))),
        None => Ok(Some(TranscriptData {
            source: "remote".into(),
            ..Default::default()
        })),
    }
}

pub(super) fn transcribe_audio(
    audio: &RecordedAudio,
    context: Option<&AnnotationContext>,
    cancel: &Arc<AtomicBool>,
) -> anyhow::Result<Option<TranscriptData>> {
    transcribe_audio_inner(audio, context, cancel).map_err(|error| anyhow::anyhow!("{error:#}"))
}

fn transcribe_audio_inner(
    audio: &RecordedAudio,
    context: Option<&AnnotationContext>,
    cancel: &Arc<AtomicBool>,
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
        let heard = heard_words_remote(owned, |samples| {
            let session = match session.as_mut() {
                Some(session) => session,
                None => session.insert(Session::new(context, cancel)?),
            };
            session.transcribe_piece(samples, start_ms + clock_offset, end_ms + clock_offset)
        })?;
        joined.append(frames, heard);
        total_frames = next_frames;
    }
    match session {
        Some(session) => Ok(Some(into_transcript(joined, &session.target))),
        None => Ok(Some(TranscriptData {
            source: "remote".into(),
            ..Default::default()
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let cancel = Arc::new(AtomicBool::new(false));
        let transcript = transcribe_wav_inner(&path, None, &cancel)
            .expect("silence is not a configuration failure")
            .expect("a transcript result");
        let _ = std::fs::remove_file(&path);
        assert_eq!(transcript.source, "remote");
        assert!(transcript.text.is_empty());
        assert!(transcript.missing.is_none());
    }
}
