//! What happens to a finished Linux dictation's transcript: processing,
//! live typing or clipboard insertion, Paste last dictation, and History,
//! driven by the shared output policy in `crate::dictation::modes::output`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use color_eyre::Result;
use color_eyre::eyre::eyre;

use crate::control::PrintedTranscript;
use crate::dictation::cancel::JobCancel;
use crate::dictation::modes::output::{
    DeliveryInput, DeliveryOutcome, EMPTY_PROCESSED_ERROR, EMPTY_TRANSCRIPT_ERROR, InsertPlan,
    InsertResult, OutputAdapter, OutputTarget, PreparedTranscript, deliver, prepare_transcript,
    resolve_paste_last,
};
use crate::dictation::paste_last::LastDictation;
use crate::linux::clipboard::Selection;
use crate::linux::paste::LinuxPaster;
use crate::transcription::PendingTranscription;
use crate::transcription::remote_worker::RemoteWorker;

use super::{Job, JobTranscript};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum OutputKind {
    Dictation,
    /// A dictation printed by `hex dictation stop --print`.
    Printed,
    PasteLast,
    TypedText,
}

/// One finished output job. An empty result is either a voice prompt that
/// asked nothing or a capture that was only the stop phrase, and the two read
/// differently in Activity.
pub(super) struct OutputResult {
    pub(super) kind: OutputKind,
    /// The submitted job this answers, if any.
    pub(super) id: Option<u64>,
    /// A user cancel won before delivery: no paste and no done sound.
    pub(super) cancelled: bool,
    /// The clip kept for History; preserved for the Retry wiring.
    pub(super) recording: Option<crate::history::Recording>,
    /// Where a cancelled job would have gone, for the same wiring.
    pub(super) target: Option<crate::dictation::modes::output::OutputTarget>,
    pub(super) audio_ms: u64,
    pub(super) result: Result<String, String>,
    /// Labs › Stop phrase took every word the capture heard.
    pub(super) stop_phrase_only: bool,
    /// Time until the transcript was ready (matches the Windows transcript
    /// event); zero for jobs without a transcript.
    pub(super) latency_ms: u32,
}

/// What happens to a transcript before and after it is pasted: the modes
/// that process it and the history that keeps it. The host shares it
/// with the listener so saved settings apply without a restart.
#[derive(Clone)]
pub(crate) struct DictationOutput {
    pub(crate) history: Option<crate::history::History>,
    pub(crate) modes: Arc<RwLock<crate::dictation::modes::ModeRuntime>>,
    pub(crate) transformations: Arc<crate::personal_commands::TransformationClient>,
}

/// How a finished dictation is inserted (copy-only or paste + optional Return).
pub(super) type Insert<'a> = &'a mut dyn FnMut(&str, InsertPlan) -> Result<InsertResult>;

/// Paste last dictation: reinsert the remembered text, standing alone when it
/// carries the signature line so the next dictation never joins it.
pub(super) fn paste_last(
    paster: &mut Result<LinuxPaster>,
    last: Option<&LastDictation>,
) -> Result<()> {
    let last = resolve_paste_last(last, None).map_err(|error| eyre!(error))?;
    paster
        .as_mut()
        .map_err(|error| eyre!("{error:#}"))?
        .paste_dictation(last.text(), false, last.standalone())
}

/// Builds and queues one Console request on the output worker. A requested
/// attachment that failed is a failed transcription, so nothing is sent
/// without it.
pub(super) fn submit_remote(
    capture: crate::transcription::remote::RemoteCapture,
    samples: Vec<f32>,
    remote: &Mutex<Option<RemoteWorker>>,
    stop: &AtomicBool,
    cancel: JobCancel,
) -> Box<dyn PendingTranscription> {
    if cancel.is_cancelled() {
        return Box::new(crate::transcription::FailedTranscription(
            crate::transcription::remote_worker::CANCELLED.into(),
        ));
    }
    let request = match capture.request(samples, crate::dictation::attachment::FINISH_WAIT_CAP) {
        Ok(request) => request,
        Err(error) => return Box::new(crate::transcription::FailedTranscription(error)),
    };
    let submitted = {
        let mut worker = remote.lock().unwrap_or_else(|error| error.into_inner());
        if stop.load(Ordering::Acquire) {
            Err(crate::transcription::remote::failure(
                crate::transcription::remote_worker::STOPPED,
            ))
        } else {
            if worker.is_none() {
                let started = crate::console::shared()
                    .and_then(RemoteWorker::start)
                    .map_err(crate::transcription::remote::failure);
                match started {
                    Ok(started) => *worker = Some(started),
                    Err(error) => {
                        return Box::new(crate::transcription::FailedTranscription(error));
                    }
                }
            }
            worker
                .as_ref()
                .expect("the remote worker was started")
                .submit_cancellable(request, cancel)
        }
    };
    match submitted {
        Ok(pending) => Box::new(pending),
        Err(error) => Box::new(crate::transcription::FailedTranscription(error)),
    }
}

/// Records a recording-stage cancel with its recovered audio. It never
/// submits a request or starts a decode.
pub(super) fn record_recording_cancel(
    history: Option<&crate::history::History>,
    flavour: crate::dictation::DictationFlavour,
    remote: &mut Option<crate::transcription::remote::RemoteCapture>,
    samples: Vec<f32>,
) {
    if !crate::labs::dictation_recovery() {
        *remote = None;
        return;
    }
    let recording = crate::history::Recording::recovery_owned(samples);
    let audio_ms = recording
        .as_ref()
        .map_or(0, crate::history::Recording::audio_ms);
    let target = OutputTarget::from_flavour(flavour, false);
    let retry = crate::transcription::remote::RemoteCapture::retry_target_of(remote.as_ref());
    crate::dictation::modes::output::record_cancelled(
        history, target, audio_ms, recording, retry, None,
    );
    *remote = None;
}

/// Waits for one submitted dictation, prepares and delivers its transcript,
/// and answers any print request on the output worker, the owner of the
/// clipboard, History, and Paste last dictation.
#[allow(clippy::too_many_arguments)]
pub(super) fn process_job(
    job: Box<Job>,
    remote: &Mutex<Option<RemoteWorker>>,
    stop: &AtomicBool,
    paster: &mut Result<LinuxPaster>,
    output_settings: &DictationOutput,
    last_dictation: &mut Option<LastDictation>,
) -> OutputResult {
    let Job {
        id,
        cancel,
        retry,
        transcript,
        context,
        audio_ms,
        language,
        mut recording,
        mut print,
        flavour,
        mut typing,
        by_shortcut,
        stop_phrase,
        salvaged,
    } = *job;
    let kind = if print.is_some() {
        OutputKind::Printed
    } else {
        OutputKind::Dictation
    };
    let target = match OutputTarget::from_flavour(flavour, kind == OutputKind::Printed) {
        OutputTarget::Paste if salvaged => OutputTarget::CopyOnlyPaste,
        OutputTarget::RawPaste if salvaged => OutputTarget::RawCopyOnlyPaste,
        target => target,
    };
    let started = Instant::now();
    // A job cancelled while it waited never waits on a local decode (which
    // cannot be interrupted) or submits a Console request; its ordered slot
    // closes now so later dictations proceed.
    if cancel.is_cancelled() {
        if let Some(session) = typing.take() {
            session.cancel();
        }
        if let Some(print) = print.take() {
            print.send(PrintedTranscript::Cancelled);
        }
        if let Some(retry) = retry.clone() {
            crate::dictation::modes::output::record_cancelled(
                output_settings.history.as_ref(),
                target,
                audio_ms,
                recording.take(),
                retry,
                None,
            );
        }
        cancel.finish();
        return OutputResult {
            kind,
            id: Some(id),
            cancelled: true,
            recording,
            target: Some(target),
            audio_ms,
            result: Err(crate::transcription::remote_worker::CANCELLED.into()),
            stop_phrase_only: false,
            latency_ms: 0,
        };
    }
    let mut stop_phrase_only = false;
    let mut latency_ms = 0_u32;
    // Only the transcript wait is a transcription failure; empty or
    // processed-empty text and a failed insertion are not.
    let mut inference_error: Option<String> = None;
    let result = (|| -> Result<String> {
        let transcript: Box<dyn PendingTranscription> = match transcript {
            JobTranscript::Local(transcript) => Box::new(transcript),
            JobTranscript::Remote { capture, samples } => {
                submit_remote(*capture, samples, remote, stop, cancel.clone())
            }
        };
        let transcribed = match transcript.wait() {
            Ok(transcribed) => transcribed,
            Err(error) => {
                inference_error = Some(error.clone());
                return Err(eyre!(error));
            }
        };
        let inference_ms = started.elapsed().as_millis() as u64;
        latency_ms = inference_ms.min(u64::from(u32::MAX)) as u32;
        tracing::info!(
            source = transcribed.source.label(),
            finish_ms = transcribed.finish_ms,
            audio_ms,
            "transcribed Linux dictation"
        );
        let ocr_prompt = transcribed.ocr_prompt;
        let text = match prepare_transcript(transcribed.text, stop_phrase.as_deref(), target) {
            PreparedTranscript::StopPhraseOnly => {
                if let Some(session) = typing.take() {
                    session.cancel();
                }
                stop_phrase_only = true;
                return Ok(String::new());
            }
            PreparedTranscript::Empty => {
                if let Some(session) = typing.take() {
                    session.cancel();
                }
                return Err(eyre!(EMPTY_TRANSCRIPT_ERROR));
            }
            PreparedTranscript::Ready(text) => text,
        };
        let clipboard = paster.as_ref().ok().map(LinuxPaster::clipboard);
        let mut insert = |text: &str, plan: InsertPlan| -> Result<InsertResult> {
            let paster = paster.as_mut().map_err(|error| eyre!("{error:#}"))?;
            match plan {
                InsertPlan::CopyOnly => {
                    paster.copy(text)?;
                    Ok(InsertResult {
                        sent: false,
                        copied: true,
                    })
                }
                InsertPlan::Paste { send, standalone } => {
                    paster.paste_dictation(text, flavour.terminal_paste(), standalone)?;
                    if send {
                        paster.press_return()?;
                    }
                    Ok(InsertResult {
                        sent: send,
                        copied: false,
                    })
                }
            }
        };
        let mut context = context.finish();
        context.transcription_model = transcribed.model;
        context.heard_language = transcribed.language;
        output_settings.deliver(
            text,
            ocr_prompt,
            target,
            &language,
            (!target.is_print()).then_some(&mut insert as Insert<'_>),
            clipboard,
            last_dictation,
            audio_ms,
            inference_ms,
            started,
            &mut recording,
            typing,
            context,
            retry.clone(),
            by_shortcut,
            &cancel,
        )
    })()
    .map_err(|error| format!("{error:#}"));
    // A failure, an empty transcript, or a stop phrase that never reached
    // delivery must settle against Cancel before it writes History, so a
    // cancel that already won is reported as a cancel and one that arrives
    // later reports TooLate.
    let empty_transcript = matches!(
        &result,
        Err(error) if error.as_str() == EMPTY_TRANSCRIPT_ERROR
    );
    let pre_delivery = inference_error.is_some() || stop_phrase_only || empty_transcript;
    let mut cancelled = cancel.is_cancelled();
    let mut terminal = !pre_delivery;
    if !cancelled && pre_delivery {
        terminal = cancel.try_finish();
        cancelled = cancel.is_cancelled();
    }
    if cancelled {
        if let Some(print) = print.take() {
            print.send(PrintedTranscript::Cancelled);
        }
        if let Some(retry) = retry.clone() {
            crate::dictation::modes::output::record_cancelled(
                output_settings.history.as_ref(),
                target,
                audio_ms,
                recording.take(),
                retry,
                None,
            );
        }
        cancel.finish();
        return OutputResult {
            kind,
            id: Some(id),
            cancelled: true,
            recording,
            target: Some(target),
            audio_ms,
            result: Err(crate::transcription::remote_worker::CANCELLED.into()),
            stop_phrase_only: false,
            latency_ms,
        };
    }
    if terminal
        && let (Some(error), Some(retry)) = (&inference_error, retry.as_ref())
        && !crate::transcription::remote_worker::is_internal(error)
    {
        crate::dictation::modes::output::record_failure(
            output_settings.history.as_ref(),
            target,
            audio_ms,
            recording.take(),
            retry.clone(),
            error,
        );
    }
    cancel.finish();
    if let Some(print) = print {
        print.send(match &result {
            Ok(text) if text.trim().is_empty() => PrintedTranscript::NoSpeech,
            Ok(text) => PrintedTranscript::Text(text.clone()),
            Err(error) if error.as_str() == EMPTY_TRANSCRIPT_ERROR => PrintedTranscript::NoSpeech,
            Err(error) => PrintedTranscript::Failed(error.clone()),
        });
    }
    tracing::info!(
        audio_ms,
        elapsed_ms = started.elapsed().as_millis(),
        "completed Linux dictation job"
    );
    OutputResult {
        kind,
        id: Some(id),
        cancelled: false,
        recording,
        target: Some(target),
        audio_ms,
        result,
        stop_phrase_only,
        latency_ms,
    }
}

struct LinuxOutputAdapter<'a, 'b> {
    typing: Option<crate::linux::live_typing::Session>,
    insert: Option<Insert<'a>>,
    last_dictation: &'b mut Option<LastDictation>,
    /// The session's clipboard, read for Labs › Clipboard phrase; `None`
    /// when the paster couldn't start.
    clipboard: Option<Selection>,
}

impl OutputAdapter for LinuxOutputAdapter<'_, '_> {
    fn clipboard_text(&mut self) -> Option<String> {
        match self.clipboard?.current().text() {
            Ok(text) => text,
            Err(error) => {
                tracing::info!(
                    error = format!("{error:#}"),
                    "Clipboard phrase could not read the clipboard"
                );
                None
            }
        }
    }

    fn cancel_pending(&mut self) {
        if let Some(session) = self.typing.take() {
            session.cancel();
        }
    }

    fn insert(&mut self, text: &str, plan: InsertPlan) -> Result<InsertResult, String> {
        match plan {
            InsertPlan::CopyOnly => {
                self.cancel_pending();
                let Some(insert) = self.insert.as_mut() else {
                    return Ok(InsertResult {
                        sent: false,
                        copied: true,
                    });
                };
                insert(text, plan).map_err(|error| format!("{error:#}"))
            }
            InsertPlan::Paste { .. } => {
                // Live typing inserts the final text through the input method;
                // a failed or absent session falls back to the clipboard paste.
                if let Some(session) = self.typing.take()
                    && session.finish(text)
                {
                    return Ok(InsertResult::default());
                }
                let Some(insert) = self.insert.as_mut() else {
                    return Ok(InsertResult::default());
                };
                insert(text, plan).map_err(|error| format!("{error:#}"))
            }
        }
    }

    fn remember_last(&mut self, last: LastDictation, _recorded_in_history: bool) {
        *self.last_dictation = Some(last);
    }
}

impl DictationOutput {
    pub(crate) fn from_settings(
        settings: &crate::app_settings::AppSettings,
        history: Option<crate::history::History>,
    ) -> Self {
        Self {
            history,
            modes: Arc::new(RwLock::new(
                crate::dictation::modes::ModeRuntime::from_settings(settings),
            )),
            transformations: Arc::new(crate::personal_commands::TransformationClient::default()),
        }
    }

    /// Reuses the mode runtime and transformation client the local API's
    /// `process=global` reads, so both see the same settings and personal
    /// commands host.
    pub(crate) fn sharing(mut self, processing: crate::dictation::modes::ProcessingState) -> Self {
        self.modes = processing.modes;
        self.transformations = processing.transformations;
        self
    }

    /// Processes (unless raw) and delivers one transcript according to
    /// `target`, updating Paste last dictation and History through the shared
    /// policy. A failed paste still becomes Paste last dictation's.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn deliver(
        &self,
        raw_text: String,
        ocr_prompt: Option<String>,
        target: OutputTarget,
        language: &str,
        insert: Option<Insert<'_>>,
        clipboard: Option<Selection>,
        last_dictation: &mut Option<LastDictation>,
        audio_ms: u64,
        inference_ms: u64,
        started: Instant,
        recording: &mut Option<crate::history::Recording>,
        mut typing: Option<crate::linux::live_typing::Session>,
        context: crate::dictation::context::ContextSnapshot,
        retry: Option<crate::history::HistoryRetry>,
        by_shortcut: bool,
        cancel: &JobCancel,
    ) -> Result<String> {
        let processed = if target.processes() {
            let modes = self
                .modes
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            modes.process(
                &raw_text,
                language,
                &context,
                &self.transformations,
                crate::dictation::processor::Source::Dictation,
            )
        } else {
            crate::dictation::processor::Processed::unchanged(raw_text.trim())
        };
        if !cancel.begin_delivery() {
            if let Some(session) = typing.take() {
                session.cancel();
            }
            return Err(eyre!(crate::transcription::remote_worker::CANCELLED));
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
            audio_ms,
            inference_ms,
            total_started: started,
            recording: recording.take(),
            retry,
            allow_yolo: by_shortcut,
        };
        let mut adapter = LinuxOutputAdapter {
            typing,
            insert,
            last_dictation,
            clipboard,
        };
        match deliver(input, self.history.as_ref(), &mut adapter).map_err(|error| eyre!(error))? {
            DeliveryOutcome::VoicePromptNothing => Ok(String::new()),
            DeliveryOutcome::EmptyOutput => Err(eyre!(EMPTY_PROCESSED_ERROR)),
            DeliveryOutcome::Delivered { text, .. } => Ok(text),
        }
    }
}
