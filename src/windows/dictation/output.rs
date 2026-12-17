//! The Windows listener's output stage: a transcribed job becomes a paste, a
//! clipboard copy when the shell is in front or Copy dictation only is on,
//! History, and Paste Last's text, driven by `crate::dictation::modes::output`.

use std::sync::Mutex;
use std::time::Instant;

use color_eyre::eyre::Result;

use crate::control::PrintedTranscript;
use crate::dictation::modes::output::{
    DeliveryInput, DeliveryOutcome, EMPTY_PROCESSED_ERROR, EMPTY_TRANSCRIPT_ERROR, InsertPlan,
    InsertResult, OutputAdapter, OutputTarget, PreparedTranscript, deliver, prepare_transcript,
    resolve_paste_last,
};
use crate::dictation::paste_last::LastDictation;
use crate::windows::paste::{CaptureWindow, Paste, WindowsPaster};

use super::{Job, OutputJob, OutputKind};
use crate::desktop::events::{EventLog, VoiceEvent, VoiceState, now_ms};

/// Emits the listener's voice state for the HUD and Activity.
pub(super) fn emit_state(events: &mut EventLog, state: VoiceState, device: &str) -> Result<()> {
    events.emit(&VoiceEvent::State {
        timestamp_ms: now_ms(),
        state,
        device: device.into(),
    })?;
    Ok(())
}

/// Queues Paste last and keeps the HUD's job FIFO aligned with it.
pub(super) fn submit_paste_last(
    jobs: &std::sync::mpsc::SyncSender<OutputJob>,
    events: &mut EventLog,
    pending: &mut usize,
    next_job_id: &mut u64,
    job_ids: &mut std::collections::VecDeque<u64>,
) -> Result<()> {
    match jobs.try_send(OutputJob::PasteLast) {
        Ok(()) => {
            *pending += 1;
            *next_job_id += 1;
            job_ids.push_back(*next_job_id);
        }
        Err(std::sync::mpsc::TrySendError::Full(_)) => {
            super::fail(events, "dictation output queue is full")?
        }
        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
            return Err(color_eyre::eyre::eyre!(
                "Windows dictation worker is unavailable"
            ));
        }
    }
    Ok(())
}

pub(super) struct JobResult {
    pub(super) kind: OutputKind,
    /// The submitted job this answers; None for Paste last.
    pub(super) job_id: Option<u64>,
    /// A user cancel won before delivery: no paste and no done sound.
    pub(super) cancelled: bool,
    /// The clip kept for History; preserved for the Retry wiring.
    pub(super) recording: Option<crate::history::Recording>,
    /// Where a cancelled job would have gone, for the same wiring.
    pub(super) target: Option<OutputTarget>,
    pub(super) audio_ms: u64,
    pub(super) text: Option<String>,
    pub(super) latency_ms: u32,
    pub(super) result: Result<(), String>,
    /// Labs › Stop phrase took every word the capture heard: an empty result
    /// reads as a plain discard, not a voice prompt that asked for nothing.
    pub(super) stop_phrase_only: bool,
    /// The text went to the clipboard instead of into a window: the shell was
    /// in front, or Labs › Copy dictation only is on.
    pub(super) copied: bool,
}

/// Records a recording-stage cancel with its recovered audio. It never
/// submits a request or starts a decode.
pub(super) fn record_recording_cancel(
    history: Option<&crate::history::History>,
    flavour: crate::dictation::DictationFlavour,
    remote: Option<&crate::transcription::remote::RemoteCapture>,
    samples: Vec<f32>,
) {
    if !crate::labs::dictation_recovery() {
        return;
    }
    let recording = crate::history::Recording::recovery_owned(samples);
    let audio_ms = recording
        .as_ref()
        .map_or(0, crate::history::Recording::audio_ms);
    let target = OutputTarget::from_flavour(flavour, false);
    let retry = crate::transcription::remote::RemoteCapture::retry_target_of(remote);
    crate::dictation::modes::output::record_cancelled(
        history, target, audio_ms, recording, retry, None,
    );
}

struct WindowsOutputAdapter<'a> {
    paster: &'a mut Result<WindowsPaster>,
    terminal_paste: bool,
    return_to: Option<CaptureWindow>,
    last_dictation: &'a Mutex<Option<LastDictation>>,
}

impl OutputAdapter for WindowsOutputAdapter<'_> {
    fn clipboard_text(&mut self) -> Option<String> {
        crate::dictation::clipboard_phrase::system_text()
    }

    fn insert(&mut self, text: &str, plan: InsertPlan) -> Result<InsertResult, String> {
        let paster = self.paster.as_mut().map_err(|error| format!("{error:#}"))?;
        match plan {
            InsertPlan::CopyOnly => {
                paster
                    .copy_only(text)
                    .map_err(|error| format!("{error:#}"))?;
                Ok(InsertResult {
                    sent: false,
                    copied: true,
                })
            }
            InsertPlan::Paste { send, standalone } => {
                let pasted = paster
                    .paste(text, self.terminal_paste, self.return_to, standalone)
                    .map_err(|error| format!("{error:#}"))?;
                if pasted == Paste::Sent && send {
                    let sent = paster
                        .press_return()
                        .map_err(|error| format!("{error:#}"))?;
                    Ok(InsertResult {
                        sent,
                        copied: false,
                    })
                } else {
                    Ok(InsertResult {
                        sent: false,
                        copied: pasted == Paste::Copied,
                    })
                }
            }
        }
    }

    fn remember_last(&mut self, last: LastDictation, _recorded_in_history: bool) {
        *self
            .last_dictation
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(last);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn process_dictation_job(
    mut job: Job,
    paster: &mut Result<WindowsPaster>,
    history: Option<&crate::history::History>,
    last_dictation: &Mutex<Option<LastDictation>>,
    mode_runtime: &std::sync::RwLock<crate::dictation::modes::ModeRuntime>,
    transformations: &crate::personal_commands::TransformationClient,
) -> JobResult {
    let started = Instant::now();
    let target = match OutputTarget::from_flavour(job.flavour, job.print.is_some()) {
        // A recording the microphone interrupted is copied, not pasted: what
        // disrupted the microphone may have taken focus.
        OutputTarget::Paste if job.salvaged => OutputTarget::CopyOnlyPaste,
        OutputTarget::RawPaste if job.salvaged => OutputTarget::RawCopyOnlyPaste,
        target => target,
    };
    let cancelled_kind = if target.is_print() {
        OutputKind::Printed
    } else {
        OutputKind::Dictation
    };
    // A job cancelled while it waited never waits on a local decode (which
    // cannot be interrupted) or submits a Console request; its ordered slot
    // closes now so later dictations proceed.
    if job.cancel.is_cancelled() {
        let mut recording = job.recording.take();
        if let Some(print) = job.print.take() {
            print.send(PrintedTranscript::Cancelled);
        }
        if let Some(retry) = job.retry.clone() {
            crate::dictation::modes::output::record_cancelled(
                history,
                target,
                job.audio_ms,
                recording.take(),
                retry,
                None,
            );
        }
        job.cancel.finish();
        return JobResult {
            kind: cancelled_kind,
            job_id: Some(job.id),
            cancelled: true,
            recording,
            target: Some(target),
            audio_ms: job.audio_ms,
            text: None,
            latency_ms: 0,
            result: Err(crate::transcription::remote_worker::CANCELLED.into()),
            stop_phrase_only: false,
            copied: false,
        };
    }
    let inference_started = Instant::now();
    let mut transcription_model = None;
    let mut heard_language = None;
    let mut ocr_prompt = None;
    let transcription = job.transcript.wait().map(|transcribed| {
        tracing::info!(
            source = transcribed.source.label(),
            finish_ms = transcribed.finish_ms,
            audio_ms = job.audio_ms,
            "transcribed Windows dictation"
        );
        transcription_model = transcribed.model;
        heard_language = transcribed.language;
        ocr_prompt = transcribed.ocr_prompt;
        transcribed.text
    });
    let inference_ms = inference_started.elapsed().as_millis() as u64;
    let mut context = job.context.finish();
    context.transcription_model = transcription_model;
    context.heard_language = heard_language;
    let mut copied = false;
    let mut stop_phrase_only = false;
    let mut cancelled = false;
    // Only the transcript wait is a transcription failure; empty or
    // processed-empty text and a failed insertion are not.
    let inference_error = match &transcription {
        Err(error) => Some(error.clone()),
        Ok(_) => None,
    };
    let result = transcription.and_then(|raw_text| {
        let raw_text = match prepare_transcript(raw_text, job.stop_phrase.as_deref(), target) {
            PreparedTranscript::StopPhraseOnly => {
                stop_phrase_only = true;
                return Ok(String::new());
            }
            PreparedTranscript::Empty => {
                return Err(EMPTY_TRANSCRIPT_ERROR.into());
            }
            PreparedTranscript::Ready(text) => text,
        };
        let processed = if target.processes() {
            let mode_runtime = mode_runtime
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            mode_runtime.process(
                &raw_text,
                &job.language,
                &context,
                transformations,
                crate::dictation::processor::Source::Dictation,
            )
        } else {
            crate::dictation::processor::Processed::unchanged(&raw_text)
        };
        if !job.cancel.begin_delivery() {
            cancelled = true;
            return Err(crate::transcription::remote_worker::CANCELLED.into());
        }
        let input = DeliveryInput {
            target,
            raw_text,
            text: processed.text,
            ocr_prompt,
            nothing: processed.nothing,
            application: context.application,
            bundle_name: None,
            processing: processed.observation,
            audio_ms: job.audio_ms,
            inference_ms,
            total_started: started,
            recording: job.recording.take(),
            retry: job.retry.clone(),
            allow_yolo: job.by_shortcut,
        };
        let mut adapter = WindowsOutputAdapter {
            paster,
            terminal_paste: job.flavour.terminal_paste(),
            return_to: job.return_to,
            last_dictation,
        };
        match deliver(input, history, &mut adapter)? {
            DeliveryOutcome::VoicePromptNothing => Ok(String::new()),
            DeliveryOutcome::EmptyOutput => Err(EMPTY_PROCESSED_ERROR.into()),
            DeliveryOutcome::Delivered {
                text,
                copied: was_copied,
                ..
            } => {
                copied = was_copied;
                Ok(text)
            }
        }
    });
    let latency_ms = started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
    // A failure, an empty transcript, or a stop phrase that never reached
    // delivery must settle against Cancel before it writes History, so a
    // cancel that already won is reported as a cancel and one that arrives
    // later reports TooLate.
    let empty_transcript = matches!(
        &result,
        Err(error) if error.as_str() == EMPTY_TRANSCRIPT_ERROR
    );
    let pre_delivery = inference_error.is_some() || stop_phrase_only || empty_transcript;
    cancelled |= job.cancel.is_cancelled();
    let mut terminal = !pre_delivery;
    if !cancelled && pre_delivery {
        terminal = job.cancel.try_finish();
        cancelled = job.cancel.is_cancelled();
    }
    if cancelled {
        let mut recording = job.recording.take();
        if let Some(print) = job.print.take() {
            print.send(PrintedTranscript::Cancelled);
        }
        if let Some(retry) = job.retry.clone() {
            crate::dictation::modes::output::record_cancelled(
                history,
                target,
                job.audio_ms,
                recording.take(),
                retry,
                None,
            );
        }
        job.cancel.finish();
        tracing::info!(audio_ms = job.audio_ms, "cancelled Windows dictation job");
        return JobResult {
            kind: cancelled_kind,
            job_id: Some(job.id),
            cancelled: true,
            recording,
            target: Some(target),
            audio_ms: job.audio_ms,
            text: None,
            latency_ms,
            result: Err(crate::transcription::remote_worker::CANCELLED.into()),
            stop_phrase_only: false,
            copied: false,
        };
    }
    if terminal
        && let (Some(error), Some(retry)) = (&inference_error, job.retry.as_ref())
        && !crate::transcription::remote_worker::is_internal(error)
    {
        crate::dictation::modes::output::record_failure(
            history,
            target,
            job.audio_ms,
            job.recording.take(),
            retry.clone(),
            error,
        );
    }
    job.cancel.finish();
    tracing::info!(
        audio_ms = job.audio_ms,
        latency_ms,
        "completed Windows dictation job"
    );
    let mut done = if let Some(print) = job.print.take() {
        print.send(match &result {
            Ok(text) if text.trim().is_empty() => PrintedTranscript::NoSpeech,
            Ok(text) => PrintedTranscript::Text(text.clone()),
            Err(error) if error.as_str() == EMPTY_TRANSCRIPT_ERROR => PrintedTranscript::NoSpeech,
            Err(error) => PrintedTranscript::Failed(error.clone()),
        });
        job_result(OutputKind::Printed, Some(job.id), result, latency_ms)
    } else if target.is_print() {
        job_result(OutputKind::Printed, Some(job.id), result, latency_ms)
    } else {
        job_result(OutputKind::Dictation, Some(job.id), result, latency_ms)
    };
    done.stop_phrase_only = stop_phrase_only;
    done.copied = copied;
    done.recording = job.recording.take();
    done.target = Some(target);
    done
}

pub(super) fn process_paste_last(
    paster: &mut Result<WindowsPaster>,
    last_dictation: &Mutex<Option<LastDictation>>,
) -> JobResult {
    let started = Instant::now();
    let mut copied = false;
    let last = last_dictation
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let result = resolve_paste_last(last.as_ref(), None)
        .map_err(str::to_owned)
        .and_then(|last| {
            let paste = paster
                .as_mut()
                .map_err(|error| format!("{error:#}"))?
                .paste(last.text(), false, None, last.standalone())
                .map_err(|error| format!("{error:#}"))?;
            copied = paste == Paste::Copied;
            Ok(last.text().to_owned())
        });
    let latency_ms = started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
    tracing::info!(latency_ms, "completed Windows Paste Last job");
    let mut done = job_result(OutputKind::Repaste, None, result, latency_ms);
    done.copied = copied;
    done
}

fn job_result(
    kind: OutputKind,
    job_id: Option<u64>,
    result: Result<String, String>,
    latency_ms: u32,
) -> JobResult {
    let (text, result) = match result {
        Ok(text) => (Some(text), Ok(())),
        Err(error) => (None, Err(error)),
    };
    JobResult {
        kind,
        job_id,
        cancelled: false,
        recording: None,
        target: None,
        audio_ms: 0,
        text,
        latency_ms,
        result,
        stop_phrase_only: false,
        copied: false,
    }
}
