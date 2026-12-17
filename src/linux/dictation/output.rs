//! What happens to a finished Linux dictation's transcript: processing,
//! live typing or clipboard insertion, Paste last dictation, and History,
//! driven by the shared output policy in `crate::dictation::modes::output`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use color_eyre::Result;
use color_eyre::eyre::eyre;

use crate::control::PrintedTranscript;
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

use super::{Job, JobTranscript, OutputKind, OutputResult};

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
) -> Box<dyn PendingTranscription> {
    let request = match capture.request(samples, crate::dictation::attachment::FINISH_WAIT_CAP) {
        Ok(request) => request,
        Err(error) => return Box::new(crate::transcription::FailedTranscription(error)),
    };
    let submitted = {
        let mut worker = remote.lock().unwrap_or_else(|error| error.into_inner());
        if stop.load(Ordering::Acquire) {
            Err(crate::transcription::remote::failure("dictation stopped"))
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
                .submit(request)
        }
    };
    match submitted {
        Ok(pending) => Box::new(pending),
        Err(error) => Box::new(crate::transcription::FailedTranscription(error)),
    }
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
        transcript,
        context,
        audio_ms,
        language,
        recording,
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
    let started = Instant::now();
    let mut stop_phrase_only = false;
    let mut latency_ms = 0_u32;
    let result = (|| -> Result<String> {
        let transcript: Box<dyn PendingTranscription> = match transcript {
            JobTranscript::Local(transcript) => Box::new(transcript),
            JobTranscript::Remote { capture, samples } => {
                submit_remote(*capture, samples, remote, stop)
            }
        };
        let transcribed = transcript.wait().map_err(|error| eyre!(error))?;
        let inference_ms = started.elapsed().as_millis() as u64;
        latency_ms = inference_ms.min(u64::from(u32::MAX)) as u32;
        tracing::info!(
            source = transcribed.source.label(),
            finish_ms = transcribed.finish_ms,
            audio_ms,
            "transcribed Linux dictation"
        );
        let ocr_prompt = transcribed.ocr_prompt;
        let target = match OutputTarget::from_flavour(flavour, kind == OutputKind::Printed) {
            OutputTarget::Paste if salvaged => OutputTarget::CopyOnlyPaste,
            OutputTarget::RawPaste if salvaged => OutputTarget::RawCopyOnlyPaste,
            target => target,
        };
        let text = match prepare_transcript(transcribed.text, stop_phrase.as_deref(), target) {
            PreparedTranscript::StopPhraseOnly => {
                if let Some(session) = typing.take() {
                    session.cancel();
                }
                if let Some(print) = print.take() {
                    print.send(PrintedTranscript::NoSpeech);
                }
                stop_phrase_only = true;
                return Ok(String::new());
            }
            PreparedTranscript::Empty => {
                if let Some(session) = typing.take() {
                    session.cancel();
                }
                if let Some(print) = print.take() {
                    print.send(PrintedTranscript::NoSpeech);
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
            recording,
            typing,
            context,
            by_shortcut,
        )
    })()
    .map_err(|error| format!("{error:#}"));
    if let Some(print) = print {
        print.send(match &result {
            Ok(text) if text.trim().is_empty() => PrintedTranscript::NoSpeech,
            Ok(text) => PrintedTranscript::Text(text.clone()),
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
        recording: Option<crate::history::Recording>,
        typing: Option<crate::linux::live_typing::Session>,
        context: crate::dictation::context::ContextSnapshot,
        by_shortcut: bool,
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
            recording,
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
