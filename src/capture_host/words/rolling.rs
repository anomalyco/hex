//! Opportunistic, non-overlapping pieces on the shared model owner. Audio is
//! already durable before it is offered here. One pending request is the
//! entire queue; backlog abandons this optimization, never the recording.

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};
use scrawl_capture::audio::RecordedAudio;
use scrawl_capture::model::TranscriptData;
use scrawl_capture::transcribe::Transcriber;
use transcribe_cpp::CancelToken;

use super::{ChosenTranscriber, HeardPiece, TranscribedPieces, heard_words, words_from_transcript};
use crate::capture_host::{DICTATION_ENGINE, SAMPLE_RATE};
use crate::transcription::engine::{TranscriptionEngine, dictation_transcribing};
use crate::transcription::gguf_session::{quiet_cut, with_job_cancel};
use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};
use crate::transcription::pieces::PIECE_SAMPLES;

/// Quiet cuts are 10–15 s apart, preserving phrase context instead of
/// repeatedly decoding tiny fragments. The existing timed model path still
/// applies its own padding, word timing, and model-specific window limit.
const WINDOW: usize = 15 * SAMPLE_RATE as usize;
const STOP_BUDGET: Duration = Duration::from_secs(2);
type Reply = mpsc::Receiver<Option<Result<HeardPiece>>>;
type Submit = Box<dyn FnMut(Vec<f32>, CancelToken) -> Result<Reply> + Send>;

struct Pending {
    frames: usize,
    reply: Reply,
}

pub(in crate::capture_host) struct Rolling {
    cancel: CancelToken,
    selection: TranscriptionSelection,
    submit: Submit,
    samples: Vec<f32>,
    submitted: usize,
    pending: Option<Pending>,
    joined: TranscribedPieces,
    failed: bool,
}

impl Rolling {
    pub(in crate::capture_host) fn start(cancel: CancelToken) -> Option<Self> {
        if !uses_hex() {
            return None;
        }
        let (_, selection) = crate::app_settings::transcription_selection();
        // Even when "Hex's model" is selected, Apple Speech stays single-shot.
        if selection.model == TranscriptionModelId::AppleSpeech {
            return None;
        }
        let engine = DICTATION_ENGINE
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()?;
        let chosen = selection.clone();
        Some(Self::new(
            cancel,
            selection,
            Box::new(move |samples, cancel| {
                if dictation_transcribing() || cancel.is_cancelled() {
                    return Err(eyre!("capture words yielded"));
                }
                let engine = engine
                    .upgrade()
                    .ok_or_else(|| eyre!("the transcription engine stopped"))?;
                submit(&engine, chosen.clone(), samples, cancel)
            }),
        ))
    }

    fn new(cancel: CancelToken, selection: TranscriptionSelection, submit: Submit) -> Self {
        Self {
            cancel,
            selection,
            submit,
            samples: Vec::new(),
            submitted: 0,
            pending: None,
            joined: TranscribedPieces::default(),
            failed: false,
        }
    }

    /// Called only by the WAV collector, never the microphone callback.
    /// Quantize exactly like audio.wav, so rolling and fallback hear the same
    /// samples. Oversized gap blocks cannot grow the rolling buffer.
    pub(in crate::capture_host) fn push(&mut self, mut samples: &[f32]) {
        while !samples.is_empty() && !self.failed {
            if self.cancel.is_cancelled() {
                self.abort();
                return;
            }
            let take = samples.len().min(WINDOW - self.samples.len());
            self.samples.extend(
                samples[..take]
                    .iter()
                    .map(|&sample| f32::from(scrawl_capture::audio::pcm16(sample)) / 32768.0),
            );
            samples = &samples[take..];
            if self.samples.len() == WINDOW {
                if !self.collect(None) {
                    self.abort();
                    return;
                }
                let cut = quiet_cut(&self.samples, WINDOW);
                let rest = self.samples.split_off(cut);
                let piece = std::mem::replace(&mut self.samples, rest);
                if !self.enqueue(piece) {
                    self.abort();
                }
            }
        }
    }

    pub(in crate::capture_host) fn silence(&mut self, mut frames: usize) {
        let block = [0.0; 4096];
        while frames > 0 && !self.failed {
            let take = frames.min(block.len());
            self.push(&block[..take]);
            frames -= take;
        }
    }

    pub(in crate::capture_host) fn abort(&mut self) {
        self.cancel.cancel();
        self.failed = true;
        self.pending = None;
        self.samples.clear();
        self.joined = TranscribedPieces::default();
    }

    /// Trim audio delivered after Stop. If any already-submitted piece crosses
    /// that boundary, only the authoritative final WAV can be trusted.
    pub(in crate::capture_host) fn seal(mut self, kept: usize) -> Option<Arc<dyn Transcriber>> {
        if self.failed
            || self.cancel.is_cancelled()
            || self.submitted == 0
            || kept < self.submitted
            || kept > self.submitted + self.samples.len()
        {
            return None;
        }
        self.samples.truncate(kept - self.submitted);
        Some(Arc::new(Finished(Mutex::new(Some(self)))))
    }

    fn enqueue(&mut self, samples: Vec<f32>) -> bool {
        if self.cancel.is_cancelled() || samples.len() > PIECE_SAMPLES {
            return false;
        }
        let frames = samples.len();
        match (self.submit)(samples, self.cancel.clone()) {
            Ok(reply) => {
                self.submitted += frames;
                self.pending = Some(Pending { frames, reply });
                true
            }
            Err(_) => false,
        }
    }

    /// With no deadline this is strictly nonblocking. On Stop all remaining
    /// work shares one deadline; no unbounded worker thread needs joining.
    fn collect(&mut self, deadline: Option<Instant>) -> bool {
        let Some(pending) = self.pending.take() else {
            return true;
        };
        let reply = match deadline {
            Some(deadline) => pending
                .reply
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok(),
            None => pending.reply.try_recv().ok(),
        };
        match reply {
            Some(Some(Ok(heard))) if !self.cancel.is_cancelled() => {
                self.joined.append(pending.frames, heard);
                true
            }
            _ => false,
        }
    }

    fn finish(mut self, budget: Duration) -> Option<TranscriptData> {
        if self.failed || self.cancel.is_cancelled() || self.submitted == 0 {
            return None;
        }
        let deadline = Instant::now() + budget;
        if !self.collect(Some(deadline)) {
            return None;
        }
        if !self.samples.is_empty() {
            // A cut immediately before Stop can leave a fragment too short
            // for reliable independent words. Reuse the full-clip path.
            if self.samples.len() < SAMPLE_RATE as usize {
                return None;
            }
            let tail = std::mem::take(&mut self.samples);
            if !self.enqueue(tail) || !self.collect(Some(deadline)) {
                return None;
            }
        }
        Some(std::mem::take(&mut self.joined).into_transcript(self.selection.model))
    }
}

impl Drop for Rolling {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Per-capture override, consumed by the pipeline on its transcription thread.
/// Falling back invokes precisely the previous transcriber over the full WAV.
struct Finished(Mutex<Option<Rolling>>);

impl Finished {
    fn complete(
        &self,
        ready: impl FnOnce(&Rolling) -> bool,
        fallback: impl FnOnce() -> anyhow::Result<Option<TranscriptData>>,
    ) -> anyhow::Result<Option<TranscriptData>> {
        let rolling = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(rolling) = rolling
            && ready(&rolling)
            && let Some(transcript) = rolling.finish(STOP_BUDGET)
        {
            return Ok(Some(transcript));
        }
        fallback()
    }
}

impl Transcriber for Finished {
    fn transcribe(&self, audio: &RecordedAudio) -> anyhow::Result<Option<TranscriptData>> {
        // Rolling uses WAV-clock times including leading silence. This entry
        // point expects sample-relative times, so keep its existing behavior.
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        ChosenTranscriber::default().transcribe(audio)
    }

    fn transcribe_wav(
        &self,
        path: &Path,
        duration_ms: u64,
    ) -> anyhow::Result<Option<TranscriptData>> {
        self.complete(
            |rolling| {
                uses_hex() && crate::app_settings::transcription_selection().1 == rolling.selection
            },
            || ChosenTranscriber::default().transcribe_wav(path, duration_ms),
        )
    }
}

fn uses_hex() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::app_settings::capture_settings().transcriber
            == crate::app_settings::CaptureTranscriber::Parakeet
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

fn submit(
    engine: &TranscriptionEngine,
    selection: TranscriptionSelection,
    samples: Vec<f32>,
    cancel: CancelToken,
) -> Result<Reply> {
    engine.background_pending(move |model| {
        // The engine's generation check refuses queued work when dictation
        // intervenes. Recheck capture/selection at execution time as well.
        if cancel.is_cancelled()
            || dictation_transcribing()
            || model.gguf_selection() != Some(&selection)
            || crate::desktop::process_exit::quitting()
        {
            return Err(eyre!("capture words yielded or the model changed"));
        }
        with_job_cancel(&cancel, || {
            heard_words(samples, |samples| {
                #[cfg(target_os = "macos")]
                let transcript = model
                    .active()
                    .ok_or_else(|| eyre!("the transcription model stopped"))?
                    .transcribe_timed(samples)?;
                #[cfg(not(target_os = "macos"))]
                let transcript = model.transcribe_timed(samples)?;
                Ok(words_from_transcript(transcript, Some(selection.model)))
            })
        })
    })
}

#[cfg(test)]
mod tests;
