use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::Once;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread;
use std::time::Instant;

use color_eyre::eyre::{Result, WrapErr, eyre};
use transcribe_cpp::{Backend, Model, ModelOptions, RunOptions, TimestampKind};

use crate::continuation::InputActivity;
use crate::dictation::cancel::{CancelOutcome, JobCancel, LatestJob};
use crate::dictation::context::ContextSnapshot;
use crate::dictation::listener_wake::{ListenerWake, WakingSender};
#[cfg(test)]
use crate::dictation::paste_last::LastDictation;
use crate::dictation::processor::ProcessingObservation;
use crate::dictation::{DictationClip, correction_watch, pad_for_parakeet};
use crate::history::History;
#[cfg(test)]
use crate::history::HistoryKind;
#[cfg(test)]
use crate::paste::PasteMode;
use crate::paste::Paster;
use crate::transcription::PendingTranscription;
use crate::transcription::WarmTranscriber;
use crate::transcription::engine::TranscriptionEngine;
use crate::transcription::gguf_session::{OfflineGgufSession, output_truncated};
use crate::transcription::models::{
    TranscriptionModelId, TranscriptionSelection, model_path, validate,
};

pub struct Parakeet {
    session: OfflineGgufSession,
    options: RunOptions,
    name: String,
    selection: Option<TranscriptionSelection>,
    max_audio_samples: Option<usize>,
    _weights: procwatch::Lease,
}

/// Loaded model weights, estimated from the model file size (they live in Metal buffers).
static MODEL_WEIGHTS: procwatch::Gauge = procwatch::Gauge::new("speech.model_weights");
static TRANSCRIBE_LOGGING: Once = Once::new();
const MAX_PENDING_OUTPUTS: usize = 16;

pub enum WorkerEvent {
    ModelFailed(String),
    Completed {
        job_id: DictationJobId,
        target: TranscriptionTarget,
        result: Result<String, String>,
        processing: Option<ProcessingObservation>,
    },
    Stage {
        job_id: DictationJobId,
        stage: DictationJobStage,
    },
    Pasted {
        kind: PasteKind,
        result: Result<String, String>,
    },
    /// The user cancelled before delivery: no paste, no done sound.
    Cancelled {
        job_id: DictationJobId,
        target: TranscriptionTarget,
        /// The clip, unless History took it for a recovery entry.
        recording: Option<crate::history::Recording>,
        audio_ms: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DictationJobId(u64);

impl DictationJobId {
    pub const fn value(self) -> u64 {
        self.0
    }

    #[cfg(test)]
    pub(crate) const fn for_test(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DictationJobStage {
    Transcribing,
    Processing,
}

#[derive(Clone, Copy, Debug)]
pub enum PasteKind {
    LastTranscript,
}

pub use crate::dictation::modes::output::OutputTarget as TranscriptionTarget;

struct InferenceJob {
    ticket: OutputTicket,
    job_id: DictationJobId,
    cancel: JobCancel,
    retry: Option<crate::history::HistoryRetry>,
    control: Arc<JobControl>,
    submitted_at: Instant,
    transcript: Box<dyn PendingTranscription>,
    audio_ms: u64,
    prepare_ms: u128,
    target: TranscriptionTarget,
    context: ContextSnapshot,
    /// Labs › Return to app: the app the capture started in, which the
    /// paste returns to (macOS).
    return_to: Option<i32>,
    /// The language the model was asked for at submission.
    language: String,
    /// The clip, kept for History while Labs › Keep recordings is on.
    recording: Option<crate::history::Recording>,
    /// The clip's 16 kHz mono samples, kept in memory for clipboard paste into
    /// OpenCode Desktop while Labs › Paste dictation audio is on.
    paste_audio: Option<Vec<f32>>,
    /// See [`JobTimings::send_gate`].
    send_gate: Option<crate::dictation::yolo_mode::SendGate>,
    /// Labs › Stop phrase: the words its capture ended with, read when the
    /// phrase was heard, removed from the transcript before processing.
    stop_phrase: Option<String>,
    /// Whether this job runs the local model. A remote job only waits on the
    /// network, so it must not hold the dictation inference guard meetings
    /// and Annotate check.
    local_inference: bool,
}
struct ProcessorJob {
    ticket: OutputTicket,
    job_id: DictationJobId,
    cancel: JobCancel,
    retry: Option<crate::history::HistoryRetry>,
    control: Arc<JobControl>,
    target: TranscriptionTarget,
    text: String,
    context: ContextSnapshot,
    return_to: Option<i32>,
    language: String,
    timings: JobTimings,
    recording: Option<crate::history::Recording>,
    paste_audio: Option<Vec<f32>>,
    ocr_prompt: Option<String>,
}

/// Pipeline timings carried from inference through output for the final log.
#[derive(Clone, Copy)]
struct JobTimings {
    total_started: Instant,
    queue_ms: u128,
    audio_ms: u64,
    prepare_ms: u128,
    inference_ms: u128,
    /// Only a shortcut's processed paste can send. An Escape after
    /// submission lets the text paste but skips Return.
    send_gate: Option<crate::dictation::yolo_mode::SendGate>,
}

struct CompletedTranscript {
    text: String,
    /// Labs › Rewrite by voice asked for nothing: finish without output even if
    /// some later stage left text behind.
    nothing: bool,
    /// Corrected local transcript before mode processing.
    raw: String,
    /// The local OCR text that prompted this transcription, when one did.
    ocr_prompt: Option<String>,
    application: Option<String>,
    /// [`crate::dictation::context::ContextSnapshot::bundle_name`].
    bundle_name: Option<String>,
    /// Labs › Return to app: the app the capture started in, which the
    /// paste returns to (macOS).
    return_to: Option<i32>,
    timings: JobTimings,
    processing: Option<ProcessingObservation>,
    recording: Option<crate::history::Recording>,
    paste_audio: Option<Vec<f32>>,
}

enum OutputJob {
    PreparePaste,
    Skipped {
        sequence: u64,
    },
    #[cfg(hex_capture)]
    Recent {
        ticket: OutputTicket,
        request: crate::paste::recent::Request,
    },
    Completed {
        ticket: OutputTicket,
        job_id: DictationJobId,
        cancel: JobCancel,
        retry: Option<crate::history::HistoryRetry>,
        control: Arc<JobControl>,
        target: TranscriptionTarget,
        result: Box<Result<CompletedTranscript, String>>,
    },
    Failed {
        ticket: OutputTicket,
        job_id: DictationJobId,
        cancel: JobCancel,
        error: String,
        retry: Option<crate::history::HistoryRetry>,
        control: Arc<JobControl>,
        target: TranscriptionTarget,
        recording: Option<crate::history::Recording>,
        audio_ms: u64,
    },
    Cancelled {
        ticket: OutputTicket,
        job_id: DictationJobId,
        control: Arc<JobControl>,
        target: TranscriptionTarget,
        retry: Option<crate::history::HistoryRetry>,
        recording: Option<crate::history::Recording>,
        audio_ms: u64,
    },
    /// Paste Last's text alone. Every macOS build pastes the newest item
    /// through [`Self::Recent`] now, so only a build without `hex_capture`
    /// and the output-order tests still make one.
    #[cfg_attr(all(hex_capture, not(test)), allow(dead_code))]
    Paste {
        ticket: OutputTicket,
        kind: PasteKind,
    },
}

impl OutputJob {
    fn sequence(&self) -> u64 {
        match self {
            Self::PreparePaste => u64::MAX,
            Self::Skipped { sequence } => *sequence,
            #[cfg(hex_capture)]
            Self::Recent { ticket, .. } => ticket.sequence(),
            Self::Completed { ticket, .. } => ticket.sequence(),
            Self::Failed { ticket, .. } => ticket.sequence(),
            Self::Cancelled { ticket, .. } => ticket.sequence(),
            Self::Paste { ticket, .. } => ticket.sequence(),
        }
    }

    fn disarm_ticket(self) {
        match self {
            Self::PreparePaste | Self::Skipped { .. } => {}
            #[cfg(hex_capture)]
            Self::Recent { ticket, .. } => ticket.disarm(),
            Self::Completed { ticket, .. } => ticket.disarm(),
            Self::Failed { ticket, .. } => ticket.disarm(),
            Self::Cancelled { ticket, .. } => ticket.disarm(),
            Self::Paste { ticket, .. } => ticket.disarm(),
        }
    }
}

#[derive(Default)]
struct JobControl {
    /// A printing stop's reply; dropping the job unanswered tells it the
    /// dictation was cancelled or failed.
    print: Mutex<Option<crate::control::PrintReply>>,
}

impl JobControl {
    fn answer_print(&self, transcript: crate::control::PrintedTranscript) {
        if let Some(reply) = self
            .print
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            reply.send(transcript);
        }
    }
}

mod hotkey;
mod inference_worker;
mod ordered;
mod process_text;
mod remote;
mod salvage;

use inference_worker::{join as join_worker, run as run_inference_worker};
use ordered::{OrderedOutputs, OutputTicket, TicketKind};
use process_text::process_job_text;
use remote::{PendingRemote, RemoteOwner};

pub struct DictationWorker {
    engine: Option<Arc<TranscriptionEngine>>,
    inference_jobs: Option<SyncSender<InferenceJob>>,
    output_jobs: Option<SyncSender<OutputJob>>,
    events: Receiver<WorkerEvent>,
    event_sender: WakingSender<WorkerEvent>,
    state: Arc<Mutex<WorkerState>>,
    inference_worker: Option<thread::JoinHandle<()>>,
    processor_workers: Vec<thread::JoinHandle<()>>,
    output_worker: Option<thread::JoinHandle<()>>,
    remote_worker: Arc<Mutex<RemoteOwner>>,
    /// The listener's History handle, for a recording cancelled before it
    /// submits.
    history: Option<History>,
}

#[derive(Default)]
struct WorkerState {
    next_sequence: u64,
    jobs: BTreeSet<DictationJobId>,
    pending_pastes: usize,
    /// Sequences whose [`OutputTicket`] dropped unsettled; drained by the
    /// output worker so [`OrderedOutputs`] never wedges even if the output
    /// channel was full when the drop occurred.
    skipped: BTreeSet<u64>,
    /// Labs › Return to app: the app in front when the capture started,
    /// which its output returns to (macOS).
    return_to: Option<i32>,
    /// Whether the dictation shortcut, rather than `hex dictation`, started
    /// the capture now recording (Labs › YOLO mode).
    started_by_shortcut: bool,
    /// The hotkey capture's Console choice and its own optional attachments.
    remote: Option<crate::transcription::remote::RemoteCapture>,
    /// The hotkey capture's local OCR context, owned by this capture alone.
    ocr: Option<crate::dictation::ocr_capture::OcrCapture>,
    /// The newest submitted user dictation and a tail cancel.
    latest: LatestJob,
}

impl WorkerState {
    fn next_output_sequence(&self) -> Result<u64, &'static str> {
        // Count accepted work even after it leaves a channel for ordered buffering.
        if self.jobs.len() + self.pending_pastes >= MAX_PENDING_OUTPUTS {
            return Err("dictation queue is full");
        }
        Ok(self.next_sequence)
    }
}

impl DictationWorker {
    pub fn start(
        activity: InputActivity,
        transformations: Arc<crate::personal_commands::TransformationClient>,
        history: Option<History>,
        wake: ListenerWake,
    ) -> Self {
        const PROCESSOR_WORKERS: usize = 2;
        // Admission caps accepted jobs, so a submitted job always has a slot.
        let (inference_jobs, inference_receiver) =
            mpsc::sync_channel::<InferenceJob>(MAX_PENDING_OUTPUTS);
        let (processor_jobs, processor_receiver) = mpsc::sync_channel::<ProcessorJob>(4);
        let (output_jobs, output_receiver) = mpsc::sync_channel::<OutputJob>(8);
        // Every event wakes the listener's idle wait, so a finished job's
        // paste reaches the HUD without waiting out that sleep (#4021).
        let (event_sender, events) = mpsc::channel();
        let event_sender = WakingSender::new(event_sender, wake);
        let state = Arc::new(Mutex::new(WorkerState::default()));

        let (_, selection) = crate::app_settings::transcription_selection();
        // Labs › Free memory when idle parks a GGUF model at launch too:
        // the first dictation reloads it, so memory stays free until then.
        // Apple Speech holds no model of Hex's and stays loaded.
        let parked = crate::transcription::remote::RemoteCapture::active()
            || (crate::labs::unload_idle().is_some()
                && validate(&selection).is_ok_and(|definition| definition.runtime.is_gguf()));
        let engine = if parked {
            TranscriptionEngine::start_parked(selection)
        } else {
            TranscriptionEngine::start(WarmTranscriber::default())
        };
        let engine = match engine {
            Ok(engine) => {
                if !parked {
                    let events = event_sender.clone();
                    let _ = engine.run(move |model| {
                        prioritize_inference_thread();
                        match WarmTranscriber::load() {
                            Ok(loaded) => {
                                tracing::info!("transcription model loaded");
                                *model = loaded;
                            }
                            Err(error) => {
                                let _ = events.send(WorkerEvent::ModelFailed(error.to_string()));
                            }
                        }
                    });
                }
                let engine = Arc::new(engine);
                engine.share();
                Some(engine)
            }
            Err(error) => {
                let _ = event_sender.send(WorkerEvent::ModelFailed(error.to_string()));
                None
            }
        };

        let output_worker = thread::spawn({
            let state = state.clone();
            let events = event_sender.clone();
            let history = history.clone();
            move || run_output_worker(output_receiver, activity, history, &state, &events)
        });

        let processor_receiver = Arc::new(Mutex::new(processor_receiver));
        let processor_workers = (0..PROCESSOR_WORKERS)
            .map(|_| {
                let jobs = processor_receiver.clone();
                let output = output_jobs.clone();
                let events = event_sender.clone();
                let transformations = transformations.clone();
                thread::spawn(move || {
                    run_processor_worker(&jobs, &output, &events, &transformations)
                })
            })
            .collect();

        let inference_worker = thread::spawn({
            let output = output_jobs.clone();
            let events = event_sender.clone();
            move || run_inference_worker(inference_receiver, &processor_jobs, &output, &events)
        });

        Self {
            engine,
            inference_jobs: Some(inference_jobs),
            output_jobs: Some(output_jobs),
            events,
            event_sender,
            state,
            inference_worker: Some(inference_worker),
            processor_workers,
            output_worker: Some(output_worker),
            remote_worker: Arc::new(Mutex::new(RemoteOwner::default())),
            history,
        }
    }

    /// Cancels the newest submitted user dictation, or marks the release tail
    /// that is about to become one, while Labs › Replace and recover
    /// dictations is on. A recording is handled by the listener's capture
    /// path first.
    pub(crate) fn cancel_latest(&self) -> CancelOutcome {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .latest
            .cancel_submitted()
    }

    /// Starts this Finish's tail; exactly one install/end follows.
    pub(crate) fn begin_finish(&self) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .latest
            .begin_finish();
    }

    /// Ends a Finish that submitted no job (discarded, silent, or refused).
    pub(crate) fn end_finish(&self) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .latest
            .end_finish();
    }

    /// Whether this recording is pinned to Console.
    pub(crate) fn remote_pinned(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remote
            .is_some()
    }

    /// The manual Retry target of the current capture.
    pub(crate) fn retry_target(&self) -> crate::history::HistoryRetry {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        crate::transcription::remote::RemoteCapture::retry_target_of(state.remote.as_ref())
    }

    /// Records a recording-stage cancel with its recovered WAV. It never
    /// submits or transcribes here.
    pub(crate) fn record_recording_cancel(
        &self,
        target: TranscriptionTarget,
        retry: crate::history::HistoryRetry,
        samples: Vec<f32>,
    ) {
        if !crate::labs::dictation_recovery() {
            return;
        }
        let Some(recording) = crate::history::Recording::recovery_owned(samples) else {
            return;
        };
        let audio_ms = recording.audio_ms();
        crate::dictation::modes::output::record_cancelled(
            self.history.as_ref(),
            target,
            audio_ms,
            Some(recording),
            retry,
            None,
        );
    }

    /// Whether the submit-after-release key should be claimed now: a job
    /// waits, or a release tail may still become one, while Labs › Replace
    /// and recover dictations is on.
    pub(crate) fn latest_wants_cancel(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .latest
            .wants_cancel_key()
    }

    /// Labs › Return to app (macOS): remembers the app in front as this
    /// capture starts, so its paste can bring it back. Read only while the
    /// lab is on, and never Hex itself.
    pub fn remember_return_to_app(&self) {
        let return_to = crate::paste::return_to_app::capture_start();
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.return_to = return_to;
    }

    /// Records who started the capture now recording: a dictation shortcut,
    /// or a `hex dictation` command. Only a shortcut's paste may send
    /// (Labs › YOLO mode).
    pub fn set_started_by_shortcut(&self, by_shortcut: bool) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.started_by_shortcut = by_shortcut;
    }

    #[cfg(hex_capture)]
    pub(crate) fn started_by_shortcut(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .started_by_shortcut
    }

    /// Hands the clip to the engine at once, so its live stream finishes
    /// before any later capture begins one; the job then waits in order.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn transcribe(
        &self,
        clip: DictationClip,
        target: TranscriptionTarget,
        context: ContextSnapshot,
        stop_phrase: Option<String>,
    ) -> Result<DictationJobId, &'static str> {
        self.submit(
            clip,
            target,
            context,
            None,
            stop_phrase,
            None,
            self.take_hotkey_remote(),
            false,
        )
    }

    /// Like [`Self::transcribe`], for a shortcut capture released at
    /// `released_at`: Labs › YOLO mode's Return counts its delay from there,
    /// so a dictation that finished early sends early too.
    pub fn transcribe_released(
        &self,
        clip: DictationClip,
        target: TranscriptionTarget,
        context: ContextSnapshot,
        stop_phrase: Option<String>,
        released_at: Instant,
    ) -> Result<DictationJobId, &'static str> {
        self.submit(
            clip,
            target,
            context,
            None,
            stop_phrase,
            Some(released_at),
            self.take_hotkey_remote(),
            false,
        )
    }

    /// Like a paste, but the transcript (processed unless `raw`) goes to
    /// `print`. A translation reply gets raw trimmed words, with no processing
    /// or other output side effects.
    pub fn transcribe_printed(
        &self,
        clip: DictationClip,
        print: crate::control::PrintReply,
        raw: bool,
        context: ContextSnapshot,
        stop_phrase: Option<String>,
    ) -> Result<DictationJobId, &'static str> {
        let translation = if let crate::control::PrintReply::Translation(id) = &print {
            crate::translate::released(*id);
            Some(*id)
        } else {
            None
        };
        let target = if translation.is_some() {
            TranscriptionTarget::Translate
        } else if raw {
            TranscriptionTarget::RawPrint
        } else {
            TranscriptionTarget::Print
        };
        match self.submit(
            clip,
            target,
            context,
            Some(print),
            stop_phrase,
            None,
            self.take_hotkey_remote(),
            false,
        ) {
            Ok(job) => Ok(job),
            Err(error) => {
                if let Some(id) = translation {
                    crate::translate::transcript(id, crate::control::PrintedTranscript::NoSpeech);
                }
                Err(error)
            }
        }
    }

    /// remote is this capture's pinned Console choice, supplied by the
    /// caller that started it. The output target never selects a backend.
    #[allow(clippy::too_many_arguments)]
    fn submit(
        &self,
        mut clip: DictationClip,
        target: TranscriptionTarget,
        context: ContextSnapshot,
        print: Option<crate::control::PrintReply>,
        stop_phrase: Option<String>,
        released_at: Option<Instant>,
        remote: Option<crate::transcription::remote::RemoteCapture>,
        unpaired: bool,
    ) -> Result<DictationJobId, &'static str> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let job_id = DictationJobId(state.next_output_sequence()?);
        // Labs › Return to app: only a paste returns to an app; a printing
        // stop and the service never paste.
        let return_to = matches!(
            target,
            TranscriptionTarget::Paste | TranscriptionTarget::RawPaste
        )
        .then(|| state.return_to.take())
        .flatten();
        let (Some(engine), Some(jobs), Some(output)) =
            (&self.engine, &self.inference_jobs, &self.output_jobs)
        else {
            return Err("dictation worker is unavailable");
        };
        let control = Arc::new(JobControl {
            print: Mutex::new(print),
        });
        let (_, selection) = crate::app_settings::transcription_selection();
        let language = selection.language.clone();
        let submitted_at = Instant::now();
        let audio_ms = clip.duration_ms();
        let send_gate = (matches!(target, TranscriptionTarget::Paste) && state.started_by_shortcut)
            .then(|| {
                let released_at = released_at.unwrap_or_else(Instant::now);
                crate::dictation::yolo_mode::SendGate::open_at(released_at)
            });
        // Words on screen: keep the live stream when the model ignores
        // vocabulary, when a biased stream (Parakeet) compiled the capture's
        // exact screen terms at begin, or when a prompt model has none.
        let screen_terms = context.screen_terms.clone();
        let uses_terms = crate::dictation::vocabulary::uses_terms_for(selection.model);
        let streams_terms = crate::dictation::vocabulary::streams_terms_for(selection.model);
        let mut stream = clip
            .take_stream()
            .filter(|stream| stream.reusable_for(&screen_terms, uses_terms, streams_terms));
        if let Some(stream) = &mut stream {
            stream.set_punctuates_downstream(crate::dictation::cleanup::will_punctuate(
                target.processes(),
                &language,
            ));
        }
        // Pause chunks decoded during the hold heard the terms the window
        // read had found by then: they stand in for the clip's start when
        // those are this capture's terms.
        let pause_chunks = clip
            .take_pause_chunks()
            .filter(|chunks| chunks.reusable_for(&selection, &screen_terms, uses_terms));
        let _capture = clip.take_capture_marker();
        let samples = clip.into_transcription_samples();
        // Every accepted user clip carries recovery audio: Keep recordings'
        // copy when the lab is on, otherwise the copy a failure or cancel
        // needs. Service and Translate clips never allocate one. The retained
        // diagnostic WAV copies its own audio once inference is dispatched.
        let may_retain_audio = target.may_retain_audio();
        let recording = (may_retain_audio && !matches!(target, TranscriptionTarget::Service))
            .then(|| crate::history::Recording::for_capture(&samples))
            .flatten();
        let paste_audio = (matches!(
            target,
            TranscriptionTarget::Paste | TranscriptionTarget::RawPaste
        ) && crate::labs::paste_dictation_audio()
            && crate::paste::audio_fits_wav_cap(samples.len())
            && !samples.is_empty())
        .then(|| samples.clone());
        let prepare_ms = submitted_at.elapsed().as_millis();
        if may_retain_audio && crate::dictation::diagnostics::enabled() {
            crate::dictation::diagnostics::persist_in_background(&samples);
        }
        let cancel = JobCancel::default();
        let retry = (!matches!(target, TranscriptionTarget::Service))
            .then(|| crate::transcription::remote::RemoteCapture::retry_target_of(remote.as_ref()));
        // Words on screen already read for this capture join a Console
        // capture's pinned hotwords at submission. A capture without Hotwords
        // on, or a programmatic one, ignores them.
        let remote = remote.map(|mut remote| {
            remote.extend_screen_terms(&screen_terms);
            remote
        });
        let local_inference = remote.is_none();
        // `state` is already locked here; read `ocr` through the guard instead
        // of re-locking `self.state`, and leave hotkey OCR alone for Service.
        let mut capture_ocr = (!matches!(target, TranscriptionTarget::Service))
            .then(|| state.ocr.take())
            .flatten();
        if !local_inference {
            capture_ocr = None;
        }
        let transcript: Box<dyn PendingTranscription> = match remote {
            // Waiting for the capture's attachments and submitting the
            // request belong to the inference stage, not the shortcut/hotkey
            // event path.
            Some(remote) => Box::new(PendingRemote {
                capture: Some(remote),
                samples: Some(samples),
                worker: self.remote_worker.clone(),
                cancel: cancel.clone(),
            }),
            None => {
                let offline = Box::new(move |model: &mut WarmTranscriber, samples: Vec<f32>| {
                    let _busy = DictationInference::begin();
                    let transcriber = model
                        .activate(&selection)
                        .map_err(|error| error.to_string())?;
                    crate::dictation::ocr_capture::with_ocr_prompt(
                        capture_ocr.as_mut(),
                        |ocr_prompt| {
                            crate::dictation::vocabulary::for_capture(&screen_terms, || {
                                transcriber
                                    .transcribe_with_language(samples)
                                    .map(|mut heard| {
                                        heard.ocr_prompt = ocr_prompt.map(str::to_owned);
                                        heard
                                    })
                            })
                        },
                    )
                    .map_err(|error| error.to_string())
                });
                Box::new(
                    engine
                        .finish_with_chunks(stream, pause_chunks, samples, offline)
                        .map_err(|_| "dictation worker is unavailable")?,
                )
            }
        };
        let ticket = OutputTicket::new(
            job_id.0,
            TicketKind::Dictation { job_id, target },
            self.state.clone(),
            output.clone(),
            self.event_sender.clone(),
        );
        match jobs.try_send(InferenceJob {
            ticket,
            job_id,
            cancel: cancel.clone(),
            retry,
            control,
            submitted_at,
            transcript,
            audio_ms,
            prepare_ms,
            target,
            context,
            return_to,
            language,
            recording,
            paste_audio,
            send_gate,
            stop_phrase,
            local_inference,
        }) {
            Ok(()) => {
                state.next_sequence += 1;
                state.jobs.insert(job_id);
                // A service dictation belongs to a client, never to the
                // Cancel binding command.
                if !matches!(target, TranscriptionTarget::Service) {
                    if unpaired {
                        state.latest.install_unpaired(job_id.value(), cancel);
                    } else {
                        state.latest.install(job_id.value(), cancel);
                    }
                }
                Ok(job_id)
            }
            Err(error) => {
                let message = match error {
                    TrySendError::Full(job) => {
                        job.ticket.disarm();
                        "dictation queue is full"
                    }
                    TrySendError::Disconnected(job) => {
                        job.ticket.disarm();
                        "dictation worker is unavailable"
                    }
                };
                Err(message)
            }
        }
    }

    /// The engine that streams hotkey captures while they are recorded.
    pub fn engine(&self) -> Option<Arc<TranscriptionEngine>> {
        self.engine.clone()
    }

    pub fn prepare_paste(&self) {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !state.jobs.is_empty() || state.pending_pastes > 0 {
            return;
        }
        drop(state);
        let Some(output_jobs) = &self.output_jobs else {
            return;
        };
        let _ = output_jobs.try_send(OutputJob::PreparePaste);
    }

    /// Switches the warm model after the work already handed to the engine.
    pub fn reload(&self, selection: TranscriptionSelection) -> Result<(), &'static str> {
        let events = self.event_sender.clone();
        self.engine
            .as_ref()
            .ok_or("dictation worker is unavailable")?
            .run(move |model| {
                let _busy = DictationInference::begin();
                if let Err(error) = model.activate(&selection) {
                    let _ = events.send(WorkerEvent::ModelFailed(error.to_string()));
                }
            })
            .map_err(|_| "dictation worker is unavailable")
    }

    /// Pastes the newest dictation or Annotate capture, as a tap of Paste
    /// Last does.
    pub fn paste_last(&self) -> Result<(), &'static str> {
        #[cfg(hex_capture)]
        return self.paste_recent(crate::paste::recent::Request {
            id: None,
            version: Default::default(),
            target: crate::paste::recent::Target::capture()
                .ok_or("could not confirm the paste target")?,
        });
        #[cfg(not(hex_capture))]
        self.submit_paste(PasteKind::LastTranscript)
    }

    #[cfg(not(hex_capture))]
    fn submit_paste(&self, kind: PasteKind) -> Result<(), &'static str> {
        self.enqueue_paste(kind, |ticket| OutputJob::Paste { ticket, kind })
    }

    #[cfg(hex_capture)]
    pub(crate) fn paste_recent(
        &self,
        request: crate::paste::recent::Request,
    ) -> Result<(), &'static str> {
        self.enqueue_paste(PasteKind::LastTranscript, |ticket| OutputJob::Recent {
            ticket,
            request,
        })
    }

    fn enqueue_paste(
        &self,
        kind: PasteKind,
        job: impl FnOnce(OutputTicket) -> OutputJob,
    ) -> Result<(), &'static str> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let sequence = state.next_output_sequence()?;
        let output = self
            .output_jobs
            .as_ref()
            .ok_or("dictation worker is unavailable")?;
        let ticket = OutputTicket::new(
            sequence,
            TicketKind::Paste(kind),
            self.state.clone(),
            output.clone(),
            self.event_sender.clone(),
        );
        match output.try_send(job(ticket)) {
            Ok(()) => {
                state.next_sequence += 1;
                state.pending_pastes += 1;
                Ok(())
            }
            Err(error) => {
                let message = match error {
                    TrySendError::Full(job) => {
                        job.disarm_ticket();
                        "dictation queue is full"
                    }
                    TrySendError::Disconnected(job) => {
                        job.disarm_ticket();
                        "dictation worker is unavailable"
                    }
                };
                Err(message)
            }
        }
    }

    pub fn try_recv(&self) -> Option<WorkerEvent> {
        self.events.try_recv().ok()
    }

    pub fn is_busy(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        !state.jobs.is_empty() || state.pending_pastes > 0
    }

    pub fn pending_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .jobs
            .len()
    }

    fn shutdown(&mut self) {
        // Stop Console work before draining inference: a wait on an HTTP
        // exchange can otherwise keep the inference worker, and Quit,
        // blocked. Marking the owner stopped first makes a submission
        // racing this shutdown fail instead of starting a new worker; the
        // stopped worker is shut down outside the mutex.
        let remote = self
            .remote_worker
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stop();
        if let Some(mut remote) = remote {
            remote.shutdown();
        }
        // Accepted local jobs still finish: the inference worker drains its
        // queue. Console work was stopped above, so a remote wait fails now
        // instead of holding this join.
        self.inference_jobs.take();
        join_worker(self.inference_worker.take(), "dictation inference");
        for worker in self.processor_workers.drain(..) {
            join_worker(Some(worker), "dictation processing");
        }
        self.output_jobs.take();
        join_worker(self.output_worker.take(), "dictation output");
    }
}

impl Drop for DictationWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_output_worker(
    jobs: Receiver<OutputJob>,
    activity: InputActivity,
    history: Option<History>,
    state: &Mutex<WorkerState>,
    events: &WakingSender<WorkerEvent>,
) {
    let mut paster = Paster::new(activity);
    let mut last_transcript = None;
    let mut ordered = OrderedOutputs::default();
    let mut pending = PendingSend::default();
    'jobs: loop {
        // A YOLO Return waits out its window here, not in a sleep: the worker
        // keeps taking jobs, and wakes when Return is due.
        let job = match pending.deadline() {
            None => jobs
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            Some(due) => jobs.recv_timeout(due.saturating_duration_since(Instant::now())),
        };
        let job = match job {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                pending.resolve(
                    crate::dictation::context::frontmost_pid(),
                    &mut |text, mode| paster.paste(text, mode),
                    history.as_ref(),
                );
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // Any job (a new dictation starting, a paste, a cancel) means the
        // person moved on before Return went.
        pending.cancel(history.as_ref());
        if matches!(job, OutputJob::PreparePaste) {
            paster.prepare();
            continue;
        }
        let skipped = {
            let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
            std::mem::take(&mut state.skipped)
        };
        let mut ready = Vec::new();
        for sequence in skipped {
            ready.extend(ordered.skip(sequence));
        }
        ready.extend(ordered.push(job));
        for job in ready {
            let event = match job {
                OutputJob::PreparePaste | OutputJob::Skipped { .. } => continue,
                #[cfg(hex_capture)]
                OutputJob::Recent { ticket, request } => {
                    let result = request
                        .insert(&mut paster, history.as_ref())
                        .map_err(|e| e.to_string());
                    ticket.settle();
                    WorkerEvent::Pasted {
                        kind: PasteKind::LastTranscript,
                        result,
                    }
                }
                job => finish_output(
                    job,
                    &mut |text, mode, audio| paster.paste_with_audio(text, mode, audio),
                    &mut last_transcript,
                    history.as_ref(),
                    &mut pending,
                ),
            };
            if events.send(event).is_err() {
                break 'jobs;
            }
        }
    }
    // Stopping: a waiting Return still gets its window, and History saves
    // what its worker hasn't yet.
    pending.drain(
        crate::dictation::context::frontmost_pid,
        &mut |text, mode| paster.paste(text, mode),
        history.as_ref(),
    );
    if let Some(history) = &history {
        history.flush();
    }
}

fn run_processor_worker(
    jobs: &Mutex<Receiver<ProcessorJob>>,
    output: &SyncSender<OutputJob>,
    events: &WakingSender<WorkerEvent>,
    transformations: &crate::personal_commands::TransformationClient,
) {
    loop {
        let job = jobs
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .recv();
        let Ok(job) = job else { break };
        if job.cancel.is_cancelled() {
            let _ = output.send(OutputJob::Cancelled {
                ticket: job.ticket,
                job_id: job.job_id,
                control: job.control,
                target: job.target,
                retry: job.retry,
                recording: job.recording,
                audio_ms: job.timings.audio_ms,
            });
            continue;
        }
        let mut processed =
            process_job_text(&job, crate::dictation::config::dictation_profiles, || {
                let _ = events.send(WorkerEvent::Stage {
                    job_id: job.job_id,
                    stage: DictationJobStage::Processing,
                });
            });
        processed.apply_transformations(
            transformations,
            &job.context,
            &AtomicBool::new(false),
            crate::dictation::processor::Source::Dictation,
        );
        if let Some(observation) = &processed.observation
            && let Some(error) = &observation.fallback
        {
            // Detect leaves a dictation to the English cleanup as heard on
            // purpose; History names why, and the log is no warning (#3767).
            if crate::dictation::cleanup::skipped_on_detect_language(observation) {
                tracing::info!(
                    profile = observation.profile,
                    reason = %error,
                    "dictation cleanup skipped: the dictation language is Detect"
                );
            } else {
                tracing::warn!(
                    profile = observation.profile,
                    %error,
                    "dictation processing fell back to the previous pipeline output"
                );
            }
        }
        if job.cancel.is_cancelled() {
            let _ = output.send(OutputJob::Cancelled {
                ticket: job.ticket,
                job_id: job.job_id,
                control: job.control,
                target: job.target,
                retry: job.retry,
                recording: job.recording,
                audio_ms: job.timings.audio_ms,
            });
            continue;
        }
        if output
            .send(OutputJob::Completed {
                ticket: job.ticket,
                job_id: job.job_id,
                cancel: job.cancel,
                retry: job.retry,
                control: job.control,
                target: job.target,
                result: Box::new(Ok(CompletedTranscript {
                    text: processed.text,
                    nothing: processed.nothing,
                    raw: job.text,
                    ocr_prompt: job.ocr_prompt,
                    application: job.context.application,
                    bundle_name: job.context.bundle_name,
                    return_to: job.return_to,
                    timings: job.timings,
                    processing: processed.observation,
                    recording: job.recording,
                    paste_audio: job.paste_audio,
                })),
            })
            .is_err()
        {
            break;
        }
    }
}
#[cfg(hex_capture)]
mod words;
#[cfg(hex_capture)]
pub use words::transcribe_with_words;
#[cfg(all(test, hex_capture))]
use words::{WORD_CHUNK_SAMPLES, transcribe_in_chunks};

mod priority;
use priority::DictationInference;
pub(crate) use priority::{
    at_background_priority, deprioritize_background_thread, dictation_busy,
    prioritize_inference_thread,
};

mod finish_output;
use finish_output::finish_output;

mod output_history;
#[cfg(test)]
use output_history::record_history;
mod pending_return;
use pending_return::PendingSend;

pub(crate) fn default_model_path() -> Result<std::path::PathBuf> {
    model_path(&crate::transcription::models::definition(
        crate::transcription::models::TranscriptionModelId::default(),
    ))
}

impl Parakeet {
    #[cfg(test)]
    pub fn load() -> Result<Self> {
        let (_, selection) = crate::app_settings::transcription_selection();
        Self::load_selection(&selection)
    }

    pub fn load_selection(selection: &TranscriptionSelection) -> Result<Self> {
        let definition = validate(selection)?;
        if !crate::transcription::models::is_installed(&definition, &selection.language) {
            return Err(eyre!("{} is not installed", definition.name));
        }
        let path = model_path(&definition)?;
        let mut parakeet = Self::load_from(&path, true, Some(selection))?;
        parakeet.prewarm()?;
        let stream_run = parakeet.stream_run_options();
        parakeet.session.probe_stream(&stream_run, &path);
        Ok(parakeet)
    }

    /// Streams decode like untimed offline runs, at segment timestamps: only
    /// the text of a stream is used.
    fn stream_run_options(&self) -> RunOptions {
        self.text_run_options()
    }

    /// [`Self::options`] for a run whose caller keeps only the text and the
    /// detected language. Word timings cost a model such as Cohere Transcribe
    /// 2 an extra alignment pass that such a run throws away (#4018); timed
    /// runs keep [`Self::options`] unchanged.
    fn text_run_options(&self) -> RunOptions {
        RunOptions {
            timestamps: text_timestamps(self.options.timestamps),
            ..self.options.clone()
        }
    }

    pub(crate) fn stream_options(&self) -> Option<&transcribe_cpp::StreamOptions> {
        self.session.stream_options()
    }

    /// Whether this model's family can stream on some device.
    pub(crate) fn supports_streaming(&self) -> bool {
        self.session.supports_streaming()
    }

    /// Whether this model streams with Parakeet's buffered chunk menus, whose
    /// first-word timestamp lags its audio.
    pub(crate) fn streams_buffered_parakeet(&mut self) -> bool {
        self.session.streams_buffered_parakeet()
    }

    /// Re-probes the live stream when Labs › Faster live text or an env
    /// override changed, so a later capture streams with it. Streams decode
    /// with [`Self::stream_run_options`], as the load-time probe does.
    pub(crate) fn refresh_stream(&mut self) {
        let options = self.stream_run_options();
        self.session.refresh_stream(&options);
    }

    pub(crate) fn with_stream<R>(
        &mut self,
        stream_options: &transcribe_cpp::StreamOptions,
        cancel: &transcribe_cpp::CancelToken,
        drive: impl FnOnce(&mut transcribe_cpp::Stream<'_>) -> R,
    ) -> transcribe_cpp::Result<R> {
        let options = self.stream_run_options();
        self.session
            .with_stream(&options, stream_options, cancel, drive)
    }

    pub(crate) fn load_for_benchmark(model_path: &std::path::Path) -> Result<Self> {
        Self::load_from(model_path, false, None)
    }

    fn load_from(
        model_path: &std::path::Path,
        diagnostics: bool,
        selection: Option<&TranscriptionSelection>,
    ) -> Result<Self> {
        if diagnostics {
            TRANSCRIBE_LOGGING.call_once(transcribe_cpp::init_logging);
        } else {
            transcribe_cpp::disable_logging();
        }
        let model = Model::load_with(
            model_path,
            &ModelOptions {
                backend: Backend::Metal,
                ..Default::default()
            },
        )
        .wrap_err_with(|| {
            format!(
                "could not load transcription model from {}",
                model_path.display()
            )
        })?;
        let device = model.device()?;
        if device.kind != "metal" {
            return Err(eyre!(
                "transcription model selected {} ({}) instead of Metal",
                device.kind,
                device.name
            ));
        }
        let variant = model.variant();
        let architecture = model.arch();
        let name = format!("transcribe-cpp-{}-{variant}", device.kind);
        let definition = selection.map(validate).transpose()?;
        tracing::info!(
            backend = device.kind,
            device = device.description,
            variant,
            "loaded transcription model"
        );
        let capabilities = model.capabilities()?;
        let mut options = RunOptions {
            timestamps: match capabilities.max_timestamp_kind {
                TimestampKind::Word | TimestampKind::Token => TimestampKind::Word,
                TimestampKind::Auto | TimestampKind::Segment => TimestampKind::Segment,
                TimestampKind::None => TimestampKind::None,
            },
            ..Default::default()
        };
        if let (Some(selection), Some(definition)) = (selection, &definition) {
            let runtime_language = crate::transcription::gguf_session::validate_gguf_artifact(
                model_path,
                definition,
                &architecture,
                &variant,
                selection,
                capabilities.supports_language_detect,
            )?;
            if let Some(runtime_language) = &runtime_language
                && !capabilities.languages.is_empty()
                && !capabilities
                    .languages
                    .iter()
                    .any(|language| language == runtime_language)
            {
                return Err(eyre!(
                    "{} does not advertise support for {}",
                    definition.name,
                    crate::transcription::models::language_name(&selection.language)
                ));
            }
            options.language = runtime_language;
        }
        let mut session = OfflineGgufSession::new(model)?;
        if let (Some(selection), Some(definition)) = (selection, &definition) {
            session.limit_auto_languages(definition, &selection.language);
        }
        let weights_bytes = std::fs::metadata(model_path).map_or(0, |meta| meta.len() as usize);
        Ok(Self {
            session,
            options,
            name,
            selection: selection.cloned(),
            max_audio_samples: crate::transcription::models::max_audio_chunk_samples(
                &architecture,
                capabilities.max_audio_ms,
            ),
            _weights: MODEL_WEIGHTS.track(weights_bytes),
        })
    }

    /// Runs a short silent inference. ggml keeps the Metal weights resident
    /// for only three minutes after a run; then macOS may compress or swap
    /// them out, and the next run pays to bring them back. A prewarm pays that
    /// before the audio arrives, and is skipped right after another run.
    pub(crate) fn prewarm(&mut self) -> Result<()> {
        // Apple silicon has no discrete GPU to power down between runs.
        if self.session.ran_recently(false) {
            return Ok(());
        }
        let started = Instant::now();
        let mut silence = Vec::new();
        pad_for_parakeet(&mut silence);
        // No vocabulary: with it, a decoder such as Qwen3-ASR 1.7B reads a
        // long term list back to its output cap on every warm-up (#1568).
        let result = self
            .session
            .warm(&silence, &self.options)
            .map(drop)
            .wrap_err("could not prewarm transcription model");
        match result {
            // Backstop: a decode that still runs to its generation cap on
            // silence (Qwen3-ASR 1.7B, #968) ran the whole graph on the
            // device, so that is a warm model, not a failed selection; Linux
            // and Windows accept it the same way.
            Err(error) if output_truncated(&error) => {
                tracing::info!(
                    error = format!("{error:#}"),
                    "the warm-up run on silence hit the output limit; the model is warm"
                );
            }
            result => result?,
        }
        tracing::info!(
            prewarm_ms = started.elapsed().as_millis(),
            "prewarmed transcription model"
        );
        Ok(())
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn matches_selection(&self, selection: &TranscriptionSelection) -> bool {
        self.selection.as_ref() == Some(selection)
    }

    pub(crate) fn selection(&self) -> Option<&TranscriptionSelection> {
        self.selection.as_ref()
    }

    pub(crate) fn model_id(&self) -> Option<TranscriptionModelId> {
        self.selection.as_ref().map(|selection| selection.model)
    }

    /// Low-level GGUF entry point over prepared audio. `Transcriber` owns the
    /// whole-clip padding; chunks only apply the minimum duration, never
    /// another model-specific trailing context.
    pub fn transcribe(&mut self, samples: &[f32]) -> Result<String> {
        self.transcribe_with_language(samples)
            .map(|heard| heard.text)
    }

    /// [`Self::transcribe`] with the language the model reported hearing.
    pub(crate) fn transcribe_with_language(
        &mut self,
        samples: &[f32],
    ) -> Result<crate::transcription::Heard> {
        self.session
            .transcribe_chunked(samples, &self.text_run_options(), self.max_audio_samples)
    }

    /// [`Self::transcribe`] with the model's own segment and word times,
    /// chunked and offset exactly as the untimed run chunks it.
    pub(crate) fn transcribe_timed(
        &mut self,
        samples: &[f32],
    ) -> Result<crate::transcription::transcript::Transcript> {
        self.session
            .transcribe_chunked_timed(samples, &self.options, self.max_audio_samples)
    }

    /// The finest native timings this model gives, as a timed request needs
    /// them. Never the level a caller asked for.
    pub(crate) fn timestamps(&self) -> crate::transcription::transcript::TimestampLevel {
        crate::transcription::gguf_session::timestamp_level(self.options.timestamps)
    }

    pub fn transcribe_segments(
        &mut self,
        samples: &[f32],
    ) -> Result<crate::transcription::transcript::Transcript> {
        self.session
            .transcribe_chunked_timed(samples, &self.options, self.max_audio_samples)
    }

    /// [`Self::transcribe_segments`] in `language` for this run only, on the
    /// weights already loaded (Labs › Transcribe meetings again).
    pub fn transcribe_segments_in(
        &mut self,
        samples: &[f32],
        language: &str,
    ) -> Result<crate::transcription::transcript::Transcript> {
        let hint = self
            .model_id()
            .and_then(|model| crate::transcription::models::language_hint(model, language));
        let saved = std::mem::replace(&mut self.options.language, hint);
        let result = self.transcribe_segments(samples);
        self.options.language = saved;
        result
    }
}

/// The timestamps a text-only run asks for: segments instead of word or
/// token timings, which only a timed caller reads.
fn text_timestamps(timestamps: TimestampKind) -> TimestampKind {
    match timestamps {
        TimestampKind::Word | TimestampKind::Token => TimestampKind::Segment,
        timestamps => timestamps,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use hound::WavReader;

    use super::*;

    use crate::dictation::resample_for_parakeet;

    #[test]
    fn text_only_runs_skip_word_alignment() {
        for (asked, text_only) in [
            (TimestampKind::Word, TimestampKind::Segment),
            (TimestampKind::Token, TimestampKind::Segment),
            (TimestampKind::Segment, TimestampKind::Segment),
            (TimestampKind::Auto, TimestampKind::Auto),
            (TimestampKind::None, TimestampKind::None),
        ] {
            assert!(text_timestamps(asked) == text_only);
        }
    }

    #[test]
    fn a_service_clip_never_takes_the_hotkey_pin() {
        let (event_sender, events) = mpsc::channel();
        let event_sender = WakingSender::new(event_sender, ListenerWake::default());
        let worker = DictationWorker {
            engine: None,
            inference_jobs: None,
            output_jobs: None,
            events,
            event_sender,
            state: Arc::new(Mutex::new(WorkerState {
                remote: Some(crate::transcription::remote::RemoteCapture::fixture()),
                ..Default::default()
            })),
            inference_worker: None,
            processor_workers: Vec::new(),
            output_worker: None,
            remote_worker: Arc::new(Mutex::new(RemoteOwner::default())),
            history: None,
        };

        // The service path supplies its own pin and never reads the slot.
        assert!(
            worker
                .transcribe_service(
                    DictationClip::for_test(vec![0.25; 1_600]),
                    Some(crate::transcription::remote::RemoteCapture::fixture()),
                )
                .is_err()
        );
        assert!(
            worker.state.lock().unwrap().remote.is_some(),
            "a service clip leaves the hotkey capture's pin alone"
        );

        // A hotkey capture takes its own pin for its one submit.
        assert!(
            worker
                .transcribe(
                    DictationClip::for_test(vec![0.25; 1_600]),
                    TranscriptionTarget::Paste,
                    ContextSnapshot::default(),
                    None,
                )
                .is_err()
        );
        assert!(
            worker.state.lock().unwrap().remote.is_none(),
            "a hotkey clip takes its pin"
        );
    }

    #[test]
    fn submitting_takes_hotkey_ocr_without_relocking_state_and_skips_service() {
        let (engine, _commands) = TranscriptionEngine::for_test();
        let (inference_jobs, _inference_rx) = mpsc::sync_channel(2);
        let (output_jobs, _output_rx) = mpsc::sync_channel(2);
        let (event_sender, events) = mpsc::channel();
        let event_sender = WakingSender::new(event_sender, ListenerWake::default());
        let worker = DictationWorker {
            engine: Some(Arc::new(engine)),
            inference_jobs: Some(inference_jobs),
            output_jobs: Some(output_jobs),
            events,
            event_sender,
            state: Arc::new(Mutex::new(WorkerState::default())),
            inference_worker: None,
            processor_workers: Vec::new(),
            output_worker: None,
            remote_worker: Arc::new(Mutex::new(RemoteOwner::default())),
            history: None,
        };

        worker.begin_hotkey(None, crate::dictation::ocr_capture::OcrCapture::default());
        assert!(worker.state.lock().unwrap().ocr.is_some());

        worker
            .transcribe_service(DictationClip::for_test(vec![0.25; 1_600]), None)
            .expect("service submit must not deadlock");
        assert!(
            worker.state.lock().unwrap().ocr.is_some(),
            "service clip must leave the hotkey OCR pin alone"
        );

        worker
            .transcribe(
                DictationClip::for_test(vec![0.25; 1_600]),
                TranscriptionTarget::Paste,
                ContextSnapshot::default(),
                None,
            )
            .expect("hotkey submit must not deadlock while taking OCR pin");
        assert!(
            worker.state.lock().unwrap().ocr.is_none(),
            "hotkey clip takes its OCR pin"
        );
    }

    fn processing_job(target: TranscriptionTarget) -> ProcessorJob {
        ProcessorJob {
            ticket: OutputTicket::for_test(0),
            job_id: DictationJobId(0),
            cancel: JobCancel::default(),
            retry: None,
            control: Arc::new(JobControl::default()),
            target,
            text: "raw instruction".into(),
            context: ContextSnapshot::default(),
            return_to: None,
            language: "en".into(),
            timings: JobTimings {
                total_started: Instant::now(),
                queue_ms: 0,
                audio_ms: 1000,
                prepare_ms: 0,
                inference_ms: 0,
                send_gate: None,
            },
            recording: None,
            paste_audio: None,
            ocr_prompt: None,
        }
    }

    #[test]
    fn ordinary_processing_snapshots_modes_before_stage_and_keeps_transformations() {
        use crate::dictation::processor::{Profile, Profiles};
        use std::cell::Cell;

        for transformations in [vec![], vec!["fixture-transform".to_string()]] {
            let loaded = Cell::new(false);
            let stage_sent = Cell::new(false);
            let processed = process_job_text(
                &processing_job(TranscriptionTarget::Paste),
                || {
                    assert!(!stage_sent.get());
                    loaded.set(true);
                    Profiles::new(
                        Profile::new("Global", "").transformations(transformations.clone()),
                    )
                },
                || {
                    assert!(loaded.get());
                    stage_sent.set(true);
                },
            );
            assert!(loaded.get());
            assert_eq!(stage_sent.get(), !transformations.is_empty());
            assert_eq!(processed.text, "raw instruction");
            assert_eq!(processed.transformations, transformations);
        }
    }

    #[test]
    #[ignore = "requires HEX_COHERE_MODEL and HEX_COHERE_FIXTURES synthetic audio"]
    fn cohere_long_form_keeps_all_sections_with_and_without_pauses() {
        let model_path = PathBuf::from(std::env::var_os("HEX_COHERE_MODEL").expect("model path"));
        let fixtures =
            PathBuf::from(std::env::var_os("HEX_COHERE_FIXTURES").expect("fixture path"));
        let selection = TranscriptionSelection {
            model: TranscriptionModelId::CohereTranscribe,
            language: "en".into(),
        };
        let mut model = Parakeet::load_from(&model_path, false, Some(&selection)).unwrap();
        eprintln!(
            "Cohere maximum chunk: {:?} samples",
            model.max_audio_samples
        );
        for (name, repeats) in [
            ("long-continuous", 1),
            ("long-pauses", 1),
            ("long-repeated", 3),
        ] {
            let mut reader = WavReader::open(fixtures.join(format!("{name}.wav"))).unwrap();
            assert_eq!(reader.spec().sample_rate, 16_000);
            assert_eq!(reader.spec().channels, 1);
            let samples = reader
                .samples::<i16>()
                .map(|sample| f32::from(sample.unwrap()) / 32768.0)
                .collect::<Vec<_>>();
            assert!(samples.len() > 35 * 16_000);
            let text = model.transcribe(&samples).unwrap().to_lowercase();
            for phrase in [
                "small community garden",
                "bright green door",
                "purple submarine",
            ] {
                assert_eq!(
                    text.matches(phrase).count(),
                    repeats,
                    "{name} lost {phrase:?}: {text}"
                );
            }
            assert!(
                text.split_whitespace().count() >= 160 * repeats,
                "{name}: {text}"
            );
        }
    }

    #[test]
    fn yolo_sends_yep_only_after_a_successful_paste() {
        use crate::app_settings::LabsSettings;
        use crate::dictation::yolo_mode::{RETURN_DELAY, SendGate};
        use std::sync::atomic::AtomicU64;
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let mut labs = LabsSettings {
            yolo_mode: true,
            yolo_mode_apps: vec!["Messages".into()],
            ..Default::default()
        };
        crate::labs::apply(&labs);

        let deliver = |text: Result<&str, &str>, app: &str, paste_succeeds: bool| {
            let mut calls = Vec::new();
            let mut paste = |text: &str, mode| {
                calls.push(match mode {
                    PasteMode::Return => "Return".into(),
                    PasteMode::CopyOnly => format!("copy {text}"),
                    _ => format!("paste {text}"),
                });
                if !paste_succeeds {
                    return Err(eyre!("failed insertion"));
                }
                Ok(text.to_owned())
            };
            let mut pending = PendingSend::default();
            let result = text
                .map(|text| CompletedTranscript {
                    raw: "yep".into(),
                    text: text.into(),
                    nothing: false,
                    ocr_prompt: None,
                    application: Some(app.into()),
                    bundle_name: None,
                    return_to: None,
                    timings: JobTimings {
                        audio_ms: 1_000,
                        send_gate: Some(SendGate::on(
                            &ESCAPES,
                            Instant::now() - RETURN_DELAY,
                            Instant::now(),
                        )),
                        ..processing_job(TranscriptionTarget::Paste).timings
                    },
                    processing: None,
                    recording: None,
                    paste_audio: None,
                })
                .map_err(str::to_owned);
            finish_output(
                OutputJob::Completed {
                    ticket: OutputTicket::for_test(1),
                    job_id: DictationJobId(1),
                    cancel: JobCancel::default(),
                    retry: None,
                    control: Arc::new(JobControl::default()),
                    target: TranscriptionTarget::Paste,
                    result: Box::new(result),
                },
                &mut |text, mode, _| paste(text, mode),
                &mut Some(LastDictation::new("older dictation".to_owned(), false)),
                None,
                &mut pending,
            );
            // Return waits on the worker's loop, never inside the delivery.
            // A test names the app the paste landed in, so Return's
            // destination doesn't depend on this machine's front app (a
            // headless runner reports none).
            pending.landing_in(1);
            pending.resolve(Some(1), &mut paste, None);
            calls
        };
        assert_eq!(
            deliver(Ok("yep"), "Messages", true),
            ["paste yep", "Return"]
        );
        assert_eq!(deliver(Ok("yep"), "Messages", false), ["paste yep"]);
        assert_eq!(deliver(Ok("yep"), "Notes", true), ["paste yep"]);
        for no_text in [Ok(""), Ok(" \t\n"), Err("failed transcription")] {
            assert!(deliver(no_text, "Messages", true).is_empty());
        }
        labs.copy_only = true;
        crate::labs::apply(&labs);
        assert_eq!(
            deliver(Ok("yep"), "Messages", true),
            ["paste yep", "Return"],
            "YOLO mode's apps paste and send through Copy dictation only"
        );
        assert_eq!(deliver(Ok("yep"), "Notes", true), ["copy yep"]);
        crate::labs::apply(&LabsSettings::default());
        assert_eq!(deliver(Ok("yep"), "Messages", true), ["paste yep"]);
    }

    #[test]
    fn a_failed_paste_keeps_the_dictation_for_paste_last() {
        let text = "the dictation whose paste failed";
        let mut last_transcript = Some(LastDictation::new("an older dictation".to_string(), false));
        let event = finish_output(
            OutputJob::Completed {
                ticket: OutputTicket::for_test(1),
                job_id: DictationJobId(1),
                cancel: JobCancel::default(),
                retry: None,
                control: Arc::new(JobControl::default()),
                target: TranscriptionTarget::Paste,
                result: Box::new(Ok(CompletedTranscript {
                    text: text.into(),
                    nothing: false,
                    ocr_prompt: None,
                    raw: text.into(),
                    application: None,
                    bundle_name: None,
                    return_to: None,
                    timings: JobTimings {
                        total_started: Instant::now(),
                        queue_ms: 0,
                        audio_ms: 2_000,
                        prepare_ms: 0,
                        inference_ms: 0,
                        send_gate: None,
                    },
                    processing: None,
                    recording: None,
                    paste_audio: None,
                })),
            },
            &mut |_, _, _| Err(eyre!("clipboard changed while Hex was preserving it")),
            &mut last_transcript,
            None,
            &mut PendingSend::default(),
        );

        assert!(matches!(
            event,
            WorkerEvent::Completed { result: Err(_), .. }
        ));
        assert_eq!(
            last_transcript.as_ref().map(LastDictation::text),
            Some(text)
        );
    }

    #[test]
    fn translation_answers_private_sink_once_for_raw_trimmed_silent_and_failed_text() {
        let crate::dictation::modes::output::PreparedTranscript::Ready(text) =
            crate::dictation::modes::output::prepare_transcript(
                "  raw words  \n".into(),
                None,
                TranscriptionTarget::Translate,
            )
        else {
            panic!("translation was not ready");
        };
        let completed = |text: &str| CompletedTranscript {
            raw: text.into(),
            text: text.into(),
            nothing: false,
            ocr_prompt: None,
            application: None,
            bundle_name: None,
            return_to: None,
            timings: processing_job(TranscriptionTarget::Translate).timings,
            processing: None,
            recording: None,
            paste_audio: None,
        };
        let cases = [
            (
                Ok(completed(&text)),
                crate::control::PrintedTranscript::Text("raw words".into()),
            ),
            (
                Ok(completed("")),
                crate::control::PrintedTranscript::NoSpeech,
            ),
            (
                Err("transcription failed".into()),
                crate::control::PrintedTranscript::Failed("transcription failed".into()),
            ),
        ];
        for (result, expected) in cases {
            let (reply, printed) = crate::control::PrintReply::channel();
            let control = Arc::new(JobControl {
                print: Mutex::new(Some(reply)),
            });
            let mut last = Some(LastDictation::new("older".into(), false));
            let event = finish_output(
                OutputJob::Completed {
                    ticket: OutputTicket::for_test(1),
                    job_id: DictationJobId(1),
                    cancel: JobCancel::default(),
                    retry: None,
                    control,
                    target: TranscriptionTarget::Translate,
                    result: Box::new(result),
                },
                &mut |text, _, _| panic!("translation pasted {text}"),
                &mut last,
                None,
                &mut PendingSend::default(),
            );
            assert!(matches!(
                event,
                WorkerEvent::Completed {
                    target: TranscriptionTarget::Translate,
                    ..
                }
            ));
            assert_eq!(printed.try_recv(), Ok(expected));
            assert!(printed.try_recv().is_err());
            assert_eq!(last.as_ref().map(LastDictation::text), Some("older"));
        }
        assert!(!TranscriptionTarget::Translate.may_retain_audio());
    }

    #[test]
    fn a_cancelled_output_never_pastes_and_the_next_one_does() {
        let mut calls = Vec::new();

        let mut last_transcript = None;
        let mut pending = PendingSend::default();
        let timings = processing_job(TranscriptionTarget::Paste).timings;

        let cancel = JobCancel::default();
        assert!(cancel.cancel());
        let event = finish_output(
            OutputJob::Completed {
                ticket: OutputTicket::for_test(1),
                job_id: DictationJobId(1),
                cancel,
                retry: None,
                control: Arc::new(JobControl::default()),
                target: TranscriptionTarget::Paste,
                result: Box::new(Ok(CompletedTranscript {
                    text: "misspoken".into(),
                    nothing: false,
                    ocr_prompt: None,
                    raw: "misspoken".into(),
                    application: None,
                    bundle_name: None,
                    return_to: None,
                    timings,
                    processing: None,
                    recording: None,
                    paste_audio: None,
                })),
            },
            &mut |text: &str, _mode: PasteMode, _audio: Option<&[f32]>| {
                calls.push(text.to_owned());
                Ok(text.to_owned())
            },
            &mut last_transcript,
            None,
            &mut pending,
        );
        assert!(matches!(event, WorkerEvent::Cancelled { .. }));
        assert!(calls.is_empty(), "a cancelled job pasted");

        let event = finish_output(
            OutputJob::Completed {
                ticket: OutputTicket::for_test(2),
                job_id: DictationJobId(2),
                cancel: JobCancel::default(),
                retry: None,
                control: Arc::new(JobControl::default()),
                target: TranscriptionTarget::Paste,
                result: Box::new(Ok(CompletedTranscript {
                    text: "next".into(),
                    nothing: false,
                    ocr_prompt: None,
                    raw: "next".into(),
                    application: None,
                    bundle_name: None,
                    return_to: None,
                    timings,
                    processing: None,
                    recording: None,
                    paste_audio: None,
                })),
            },
            &mut |text: &str, _mode: PasteMode, _audio: Option<&[f32]>| {
                calls.push(text.to_owned());
                Ok(text.to_owned())
            },
            &mut last_transcript,
            None,
            &mut pending,
        );
        assert!(matches!(
            event,
            WorkerEvent::Completed { result: Ok(_), .. }
        ));
        assert_eq!(calls, ["next"], "the next ordered output must proceed");
    }

    #[test]
    fn paste_last_reinserts_a_signed_dictation_standalone() {
        for (signed, expected) in [(true, "standalone"), (false, "continue")] {
            let mut last_transcript = Some(LastDictation::new(
                "we ship friday\nSent from Hex".to_string(),
                signed,
            ));
            let mut mode = None;
            let event = finish_output(
                OutputJob::Paste {
                    ticket: OutputTicket::for_test(1),
                    kind: PasteKind::LastTranscript,
                },
                &mut |text, paste_mode, _| {
                    assert_eq!(text, "we ship friday\nSent from Hex");
                    mode = Some(match paste_mode {
                        PasteMode::Standalone => "standalone",
                        PasteMode::Continue => "continue",
                        PasteMode::CopyOnly | PasteMode::Send | PasteMode::Return => "other",
                    });
                    Ok(text.to_owned())
                },
                &mut last_transcript,
                None,
                &mut PendingSend::default(),
            );

            assert!(matches!(event, WorkerEvent::Pasted { result: Ok(_), .. }));
            assert_eq!(mode, Some(expected));
        }
    }

    #[test]
    fn a_salvaged_dictation_is_copied_and_kept_for_paste_last_and_history() {
        // A normal salvage is processed before it is copied; a raw one is
        // copied as heard and recorded as raw history. Neither is pasted.
        for (target, kind) in [
            (TranscriptionTarget::CopyOnlyPaste, HistoryKind::Dictation),
            (TranscriptionTarget::RawCopyOnlyPaste, HistoryKind::Raw),
        ] {
            let directory = std::env::temp_dir().join(format!(
                "hex-parakeet-salvage-{}-{target:?}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&directory);
            std::fs::create_dir_all(&directory).unwrap();
            let history = History::new(crate::history::HistoryStore::open(
                directory.join("history.json"),
                crate::history::HistoryRetention::Week,
                crate::history::now_ms(),
            ));
            let text = "the part of the dictation the microphone heard";
            let mut pasted = None;
            let mut last_transcript = None;
            let event = finish_output(
                OutputJob::Completed {
                    ticket: OutputTicket::for_test(1),
                    job_id: DictationJobId(1),
                    cancel: JobCancel::default(),
                    retry: None,
                    control: Arc::new(JobControl::default()),
                    target,
                    result: Box::new(Ok(CompletedTranscript {
                        text: text.into(),
                        nothing: false,
                        ocr_prompt: None,
                        raw: text.into(),
                        application: Some("Call".into()),
                        bundle_name: None,
                        return_to: None,
                        timings: JobTimings {
                            total_started: Instant::now(),
                            queue_ms: 0,
                            audio_ms: 4_000,
                            prepare_ms: 0,
                            inference_ms: 0,
                            send_gate: None,
                        },
                        processing: None,
                        recording: None,
                        paste_audio: None,
                    })),
                },
                &mut |pasted_text, mode, _| {
                    pasted = Some((pasted_text.to_string(), mode));
                    Ok(pasted_text.to_owned())
                },
                &mut last_transcript,
                Some(&history),
                &mut PendingSend::default(),
            );

            assert!(matches!(
                event,
                WorkerEvent::Completed {
                    result: Ok(ref completed),
                    ..
                } if completed.as_str() == text
            ));
            let (pasted_text, mode) = pasted.expect("the transcript reaches the clipboard");
            assert_eq!(pasted_text, text);
            assert!(
                matches!(mode, PasteMode::CopyOnly),
                "{target:?}: an interrupted dictation is copied, never pasted"
            );
            assert_eq!(
                last_transcript.as_ref().map(LastDictation::text),
                Some(text)
            );
            let entries = history.recent(1);
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].kind, kind, "{target:?}");
            assert_eq!(entries[0].final_text, text);
            assert_eq!(entries[0].application.as_deref(), Some("Call"));
            let _ = std::fs::remove_dir_all(&directory);
        }
    }

    /// Labs › YOLO mode: Escape after the release keeps the paste and skips
    /// the Return, so History records a dictation rather than a send.
    #[test]
    fn escape_after_release_pastes_a_yolo_dictation_without_return() {
        use crate::dictation::yolo_mode::SendGate;
        // Escape, a moved app, and a cancel are `pending_return`'s tests;
        // here History tells a send from a dictation.
        let directory =
            std::env::temp_dir().join(format!("hex-parakeet-yolo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let history = History::new(crate::history::HistoryStore::open(
            directory.join("history.json"),
            crate::history::HistoryRetention::Week,
            crate::history::now_ms(),
        ));
        for sent in [false, true] {
            let mut completed = CompletedTranscript {
                text: "a long message".into(),
                nothing: false,
                ocr_prompt: None,
                raw: "a long message".into(),
                application: None,
                bundle_name: None,
                return_to: None,
                timings: JobTimings {
                    total_started: Instant::now(),
                    queue_ms: 0,
                    audio_ms: 3_000,
                    prepare_ms: 0,
                    inference_ms: 0,
                    send_gate: Some(SendGate::open_at(Instant::now())),
                },
                processing: None,
                recording: None,
                paste_audio: None,
            };
            record_history(&history, TranscriptionTarget::Paste, sent, &mut completed);
        }
        let kinds: Vec<_> = history
            .recent(2)
            .into_iter()
            .map(|entry| entry.kind)
            .collect();
        assert!(kinds.contains(&HistoryKind::Dictation) && kinds.contains(&HistoryKind::Send));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn parallel_processing_results_are_released_in_submission_order() {
        let mut outputs = OrderedOutputs::default();
        let job = |sequence| OutputJob::Paste {
            ticket: OutputTicket::for_test(sequence),
            kind: PasteKind::LastTranscript,
        };

        assert!(outputs.push(job(1)).is_empty());
        assert_eq!(
            outputs
                .push(job(0))
                .into_iter()
                .map(|job| job.sequence())
                .collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(
            outputs
                .push(job(2))
                .into_iter()
                .map(|job| job.sequence())
                .collect::<Vec<_>>(),
            [2]
        );
    }

    #[test]
    fn ordered_waiting_outputs_remain_bounded_after_channel_drain() {
        let (output_sender, output_receiver) = mpsc::sync_channel(1);
        let (event_sender, events) = mpsc::channel();
        let event_sender = WakingSender::new(event_sender, ListenerWake::default());
        let worker = DictationWorker {
            engine: None,
            inference_jobs: None,
            output_jobs: Some(output_sender),
            events,
            event_sender,
            state: Arc::new(Mutex::new(WorkerState {
                next_sequence: 1,
                jobs: BTreeSet::from([DictationJobId(0)]),
                pending_pastes: 0,
                skipped: BTreeSet::new(),
                return_to: None,
                started_by_shortcut: false,
                remote: None,
                ocr: None,
                latest: LatestJob::default(),
            })),
            inference_worker: None,
            processor_workers: Vec::new(),
            output_worker: None,
            remote_worker: Arc::new(Mutex::new(RemoteOwner::default())),
            history: None,
        };
        let mut ordered = OrderedOutputs::default();
        // Paste Last itself now names a live front app to paste into (#3737),
        // so this test of the output queue enqueues the paste as a build
        // without capture does, as the `OutputJob::Paste` docs say.
        let enqueue = || {
            worker.enqueue_paste(PasteKind::LastTranscript, |ticket| OutputJob::Paste {
                ticket,
                kind: PasteKind::LastTranscript,
            })
        };
        for _ in 1..MAX_PENDING_OUTPUTS {
            enqueue().unwrap();
            assert!(ordered.push(output_receiver.try_recv().unwrap()).is_empty());
        }
        assert_eq!(enqueue(), Err("dictation queue is full"));
        assert_eq!(ordered.waiting.len(), MAX_PENDING_OUTPUTS - 1);
        assert_eq!(
            worker.state.lock().unwrap().next_sequence,
            MAX_PENDING_OUTPUTS as u64
        );

        worker.state.lock().unwrap().jobs.remove(&DictationJobId(0));
        enqueue().unwrap();
        assert_eq!(
            output_receiver.try_recv().unwrap().sequence(),
            MAX_PENDING_OUTPUTS as u64
        );
    }

    /// Replays recordings into the production engine as capture would (160 ms
    /// blocks, the last 200 ms held back as the release tail) and compares
    /// the stream's release latency and text with whole-clip transcription.
    #[test]
    #[ignore = "requires HEX_STREAM_MODEL (Unified English GGUF) and HEX_STREAM_WAVS (comma-separated)"]
    fn metal_stream_tracks_offline_transcription() {
        use crate::transcription::engine::{Offline, Source, TranscriptionEngine};
        use crate::transcription::{Transcriber, WarmTranscriber};

        let selection = TranscriptionSelection::default();
        let path = PathBuf::from(std::env::var("HEX_STREAM_MODEL").unwrap());
        let mut model = Parakeet::load_from(&path, false, Some(&selection)).unwrap();
        model
            .session
            .probe_stream(&model.stream_run_options(), &path);
        assert!(model.stream_options().is_some(), "Metal must stream");
        let engine = TranscriptionEngine::start(WarmTranscriber::serving(Transcriber::Gguf(
            Box::new(model),
        )))
        .unwrap();
        // `HEX_STREAM_LIVE_TEXT=0` checks that a dictation without live text
        // opens no Unified English stream and decodes the whole clip once.
        if std::env::var("HEX_STREAM_LIVE_TEXT").is_ok_and(|value| value == "0") {
            assert!(engine.begin().is_none(), "no stream without live text");
            return;
        }
        let engine = engine.with_live_text();
        let speed = std::env::var("HEX_STREAM_SPEED")
            .ok()
            .and_then(|speed| speed.parse::<f64>().ok())
            .unwrap_or(4.0);
        let offline = || -> Offline {
            let selection = selection.clone();
            Box::new(move |model, samples| {
                model
                    .activate(&selection)
                    .and_then(|model| model.transcribe_with_language(samples))
                    .map_err(|error| error.to_string())
            })
        };
        let words = |text: &str| {
            text.split_whitespace()
                .map(|word| {
                    word.chars()
                        .filter(|c| c.is_alphanumeric())
                        .flat_map(char::to_lowercase)
                        .collect::<String>()
                })
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
        };
        for path in std::env::var("HEX_STREAM_WAVS").unwrap().split(',') {
            let mut reader = WavReader::open(path).unwrap();
            let rate = reader.spec().sample_rate;
            let channels = usize::from(reader.spec().channels);
            let raw = match reader.spec().sample_format {
                hound::SampleFormat::Float => reader
                    .samples::<f32>()
                    .map(Result::unwrap)
                    .collect::<Vec<_>>(),
                hound::SampleFormat::Int => reader
                    .samples::<i16>()
                    .map(|sample| f32::from(sample.unwrap()) / 32_768.0)
                    .collect(),
            };
            let mono = raw
                .chunks(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32)
                .collect::<Vec<_>>();
            let samples = resample_for_parakeet(&mono, rate);
            // A warm app has already run inputs of this size.
            let run = |samples: Vec<f32>| {
                engine
                    .finish_with(None, samples, offline())
                    .unwrap()
                    .wait()
                    .unwrap()
            };
            run(samples.clone());
            let whole = run(samples.clone());

            let mut stream = engine.begin().expect("the model streams");
            let held = samples.len().saturating_sub(3_200);
            let feeding = Instant::now();
            // Live text as a HUD would read it: (audio fed in ms, stable
            // words, tentative words), and how often the stable text was
            // rewritten instead of extended.
            let mut timeline = Vec::new();
            let mut stable = String::new();
            let mut rewrites = 0;
            for (index, block) in samples[..held].chunks(2_560).enumerate() {
                let due = std::time::Duration::from_secs_f64(index as f64 * 0.16 / speed);
                thread::sleep(due.saturating_sub(feeding.elapsed()));
                stream.feed(block);
                if let Some(partial) = stream.take_partial() {
                    if !partial.stable.starts_with(stable.as_str()) {
                        rewrites += 1;
                    }
                    stable = partial.stable.clone();
                    timeline.push((
                        stream.fed() / 16,
                        words(&partial.stable).len(),
                        words(&partial.tentative).len(),
                    ));
                }
            }
            thread::sleep(std::time::Duration::from_secs_f64(0.2 / speed));
            let streamed = engine
                .finish_with(Some(stream), samples.clone(), offline())
                .unwrap()
                .wait()
                .unwrap();

            let (reference, hypothesis) = (words(&whole.text), words(&streamed.text));
            let mut previous = (0..=hypothesis.len()).collect::<Vec<_>>();
            for (row, expected) in reference.iter().enumerate() {
                let mut current = vec![row + 1; hypothesis.len() + 1];
                for (column, actual) in hypothesis.iter().enumerate() {
                    current[column + 1] = (previous[column + 1] + 1)
                        .min(current[column] + 1)
                        .min(previous[column] + usize::from(expected != actual));
                }
                previous = current;
            }
            let differences = previous[hypothesis.len()];
            println!(
                "{path}: audio_ms={} offline_ms={} release_ms={} ({}) word_differences={differences}/{}",
                samples.len() / 16,
                whole.finish_ms,
                streamed.finish_ms,
                streamed.source.label(),
                reference.len()
            );
            println!("  offline {}", whole.text);
            println!("  stream  {}", streamed.text);
            let first_text_ms = timeline
                .iter()
                .find(|(_, stable, tentative)| stable + tentative > 0)
                .map(|(fed_ms, ..)| *fed_ms);
            println!(
                "  live text: updates={} first_text_at_audio_ms={first_text_ms:?} stable_rewrites={rewrites} last_stable_words={}/{}",
                timeline.len(),
                timeline.last().map_or(0, |(_, stable, _)| *stable),
                reference.len()
            );
            for (fed_ms, stable, tentative) in &timeline {
                println!("    audio_ms={fed_ms} stable_words={stable} tentative_words={tentative}");
            }
            let closing_mark = |text: &str| {
                const CLOSERS: [char; 8] = ['"', '\'', '”', '’', ')', ']', '}', '»'];
                text.trim_end()
                    .trim_end_matches(CLOSERS)
                    .chars()
                    .last()
                    .is_some_and(|last| matches!(last, '.' | '?' | '!' | '…'))
            };
            // A stream that dropped its closing mark takes the whole-clip
            // fallback for that reason only (#1933).
            assert!(
                streamed.source == Source::Stream
                    || matches!(
                        &streamed.source,
                        Source::Fallback(reason)
                            if reason.as_str() == "the stream ended without closing sentence punctuation"
                    ),
                "unexpected source {}",
                streamed.source.label()
            );
            if closing_mark(&whole.text) {
                assert!(
                    closing_mark(&streamed.text),
                    "the stream dropped the offline text's closing mark: {}",
                    streamed.text
                );
            }
            assert!(differences * 20 <= reference.len().max(20));
        }
    }

    /// Opt-in benchmark against the real Unified English GGUF model on a ~60 s
    /// multi-sentence speech fixture built from `tests/fixtures/vocabulary/audio/`.
    /// Measures before (whole-clip offline) vs after (background pause-chunking)
    /// post-release latency, verifies exact parity against synchronous pause-split
    /// offline decoding, and confirms short clips stay on the untouched offline path.
    #[test]
    #[ignore = "requires HEX_STREAM_MODEL pointing to parakeet-unified-en-0.6b-Q8_0.gguf"]
    fn pause_chunks_cut_long_dictation_release_latency() {
        use crate::transcription::engine::{Offline, Source, TranscriptionEngine};
        use crate::transcription::pause_segmenter::PauseSegmenter;
        use crate::transcription::{Transcriber, WarmTranscriber};

        let selection = TranscriptionSelection::default();
        let path = PathBuf::from(std::env::var("HEX_STREAM_MODEL").unwrap());
        let mut model = Parakeet::load_from(&path, false, Some(&selection)).unwrap();
        model
            .session
            .probe_stream(&model.stream_run_options(), &path);
        let engine = TranscriptionEngine::start(WarmTranscriber::serving(Transcriber::Gguf(
            Box::new(model),
        )))
        .unwrap();

        let offline = || -> Offline {
            let selection = selection.clone();
            Box::new(move |model, samples| {
                model
                    .activate(&selection)
                    .and_then(|model| model.transcribe_with_language(samples))
                    .map_err(|error| error.to_string())
            })
        };

        // Load real 16 kHz speech clips from tests/fixtures/vocabulary/audio/
        // and stitch ~60 s of natural multi-sentence speech with 650 ms pauses
        // every 4 utterances (~11-12 s) and a short ~5 s final tail.
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vocabulary/audio");
        let mut wavs: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                path.extension()
                    .is_some_and(|ext| ext == "wav")
                    .then_some(path)
            })
            .collect();
        wavs.sort();
        let mut long_clip = Vec::new();
        let mut short_clip = Vec::new();
        for (index, wav) in wavs.iter().take(22).enumerate() {
            let mut reader = WavReader::open(wav).unwrap();
            assert_eq!(reader.spec().sample_rate, 16_000);
            let samples: Vec<f32> = reader
                .samples::<i16>()
                .map(|sample| f32::from(sample.unwrap()) / 32_768.0)
                .collect();
            if index < 3 {
                short_clip.extend_from_slice(&samples);
                short_clip.extend(std::iter::repeat_n(0.0_f32, 3_200));
            }
            long_clip.extend_from_slice(&samples);
            // Every 4th utterance (~10-12 s), leave a clean 650 ms natural pause;
            // otherwise a short 180 ms inter-sentence gap.
            let gap = if (index + 1) % 4 == 0 && index + 1 < 22 {
                10_400
            } else {
                2_880
            };
            long_clip.extend(std::iter::repeat_n(0.0_f32, gap));
        }

        // Warm the Metal graph on the same audio sizes.
        let _ = engine
            .finish_with(None, long_clip.clone(), offline())
            .unwrap()
            .wait()
            .unwrap();

        // 1. BEFORE: whole-clip offline decode (3 runs, median).
        let mut before_runs = Vec::new();
        let mut whole_text = String::new();
        for _ in 0..3 {
            let result = engine
                .finish_with(None, long_clip.clone(), offline())
                .unwrap()
                .wait()
                .unwrap();
            assert_eq!(result.source, Source::Offline);
            before_runs.push(result.finish_ms);
            whole_text = result.text;
        }
        before_runs.sort();

        // 2. Synchronous pause-split reference (exact cuts PauseSegmenter makes).
        let mut segmenter = PauseSegmenter::for_dictation();
        let mut cuts = Vec::new();
        for block in long_clip.chunks(320) {
            if let Some(cut) = segmenter.push(block) {
                cuts.push(cut);
            }
        }
        let mut sync_parts = Vec::new();
        let mut start = 0;
        for &cut in &cuts {
            let chunk =
                crate::transcription::engine::trim_leading_silence(long_clip[start..cut].to_vec());
            let part = engine
                .finish_with(None, chunk, offline())
                .unwrap()
                .wait()
                .unwrap();
            if !part.text.trim().is_empty() {
                sync_parts.push(part.text.trim().to_string());
            }
            start = cut;
        }
        let tail_chunk =
            crate::transcription::engine::trim_leading_silence(long_clip[start..].to_vec());
        let tail_ref = engine
            .finish_with(None, tail_chunk, offline())
            .unwrap()
            .wait()
            .unwrap();
        if !tail_ref.text.trim().is_empty() {
            sync_parts.push(tail_ref.text.trim().to_string());
        }
        let sync_text = sync_parts.join(" ");

        // 3. AFTER: background pause-chunking during capture (Live Text OFF).
        let mut after_runs = Vec::new();
        let mut chunked_text = String::new();
        for _ in 0..3 {
            assert!(
                engine.begin().is_none(),
                "Unified English skips live stream"
            );
            let mut chunks = engine.begin_pause_chunks().expect("pause chunks enabled");
            let held = long_clip.len().saturating_sub(3_200);
            let mut prev_submitted = 0;
            for end in (2_560..=held).step_by(2_560) {
                chunks.observe(&long_clip[..end]);
                if chunks.submitted_chunks() > prev_submitted {
                    prev_submitted = chunks.submitted_chunks();
                    // Simulate speaker continuing to talk while chunk decodes in background.
                    thread::sleep(std::time::Duration::from_millis(250));
                }
            }
            chunks.observe(&long_clip[..held]);
            thread::sleep(std::time::Duration::from_millis(250));
            let result = engine
                .finish_with_chunks(None, Some(chunks), long_clip.clone(), offline())
                .unwrap()
                .wait()
                .unwrap();
            assert_eq!(result.source, Source::Chunked);
            after_runs.push(result.finish_ms);
            chunked_text = result.text;
        }
        after_runs.sort();

        // 4. Short clip (~6 s): ZERO background chunks, stays Source::Offline.
        let mut short_chunks = engine.begin_pause_chunks().expect("pause chunks enabled");
        short_chunks.observe(&short_clip);
        assert_eq!(short_chunks.submitted_chunks(), 0);
        let short_result = engine
            .finish_with_chunks(None, Some(short_chunks), short_clip.clone(), offline())
            .unwrap()
            .wait()
            .unwrap();
        assert_eq!(short_result.source, Source::Offline);

        println!(
            "LONG CLIP ({:.1}s, {} cuts, tail={:.1}s): BEFORE whole-clip={:?}ms (median={}ms) -> AFTER pause-chunks={:?}ms (median={}ms)",
            long_clip.len() as f64 / 16_000.0,
            cuts.len(),
            (long_clip.len() - start) as f64 / 16_000.0,
            before_runs,
            before_runs[1],
            after_runs,
            after_runs[1],
        );
        println!(
            "SHORT CLIP ({:.1}s): source={} finish_ms={}",
            short_clip.len() as f64 / 16_000.0,
            short_result.source.label(),
            short_result.finish_ms,
        );
        println!("WHOLE:   {whole_text}");
        println!("SYNC:    {sync_text}");
        println!("CHUNKED: {chunked_text}");

        // Exact string parity with synchronous pause-split offline decoding!
        assert_eq!(chunked_text, sync_text);
        // Closing punctuation preserved!
        assert!(
            chunked_text.ends_with('.')
                || chunked_text.ends_with('?')
                || chunked_text.ends_with('!'),
            "missing closing punctuation: {chunked_text}"
        );
        // Significant post-release latency reduction!
        assert!(
            after_runs[1] < before_runs[1] / 2,
            "expected >2x release speedup: before={}ms after={}ms",
            before_runs[1],
            after_runs[1]
        );
    }

    #[cfg(hex_capture)]
    #[test]
    fn chunked_word_transcription_keeps_word_times_across_chunks() {
        use crate::transcription::{Transcript, TranscriptSegment};
        let span = |start_ms, end_ms, text: &str| TranscriptSegment {
            start_ms,
            end_ms,
            text: text.into(),
        };
        // Loud audio with explicit 200 ms silent pauses centered at 8 s and 16 s
        // so quiet-span cuts land on those pauses instead of arbitrary sample edges.
        let mut samples = vec![0.4; 16_000 * 22];
        samples[16_000 * 8 - 1_600..16_000 * 8 + 1_600].fill(0.0);
        samples[16_000 * 16 - 1_600..16_000 * 16 + 1_600].fill(0.0);
        let mut calls = Vec::new();
        let merged = transcribe_in_chunks(samples, 16_000 * 10, |chunk| {
            calls.push(chunk.len());
            let chunk_index = calls.len();
            Ok(Transcript {
                text: format!(" part {chunk_index} "),
                segments: vec![span(0, 900, " part ")],
                words: vec![
                    span(-5, 400, " part"),
                    span(450, 300, "two"),
                    span(500, 600, "  "),
                ],
            })
        })
        .unwrap();
        assert_eq!(calls.len(), 3);
        assert!(calls.iter().all(|&len| len <= 16_000 * 10));
        let second_ms = (calls[0] / 16) as i64;
        let third_ms = ((calls[0] + calls[1]) / 16) as i64;
        // Cuts landed inside the silent pauses around 8 s and 16 s.
        assert!(
            (7_900..=8_100).contains(&second_ms),
            "cut 1 at {second_ms} ms"
        );
        assert!(
            (15_900..=16_100).contains(&third_ms),
            "cut 2 at {third_ms} ms"
        );
        assert_eq!(merged.text, "part 1 part 2 part 3");
        let words = merged
            .words
            .iter()
            .map(|word| (word.start_ms, word.end_ms, word.text.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            words,
            [
                (0, 400, "part"),
                (450, 450, "two"),
                (second_ms, second_ms + 400, "part"),
                (second_ms + 450, second_ms + 450, "two"),
                (third_ms, third_ms + 400, "part"),
                (third_ms + 450, third_ms + 450, "two"),
            ]
        );
        assert_eq!(merged.segments[2].start_ms, third_ms);
    }

    #[cfg(hex_capture)]
    #[test]
    fn word_chunk_cap_never_exceeds_whisper_max_audio_chunk_samples() {
        let whisper_cap =
            crate::transcription::models::max_audio_chunk_samples("whisper", 0).unwrap();
        assert!(
            WORD_CHUNK_SAMPLES <= whisper_cap,
            "capture foreground chunks must never exceed Whisper's 30 s single-window cap"
        );
        // Even a 30.04 s clip fed into `transcribe_in_chunks` is split so no
        // chunk exceeds Whisper's 30 s limit.
        let mut sizes = Vec::new();
        transcribe_in_chunks(vec![0.1; whisper_cap + 640], WORD_CHUNK_SAMPLES, |chunk| {
            sizes.push(chunk.len());
            Ok(crate::transcription::Transcript::default())
        })
        .unwrap();
        assert_eq!(sizes.len(), 2);
        assert!(sizes.iter().all(|&len| len > 0 && len <= whisper_cap));
    }

    #[cfg(hex_capture)]
    #[test]
    fn word_transcription_is_a_foreground_request_on_the_shared_engine() {
        use crate::transcription::engine::Command as EngineCommand;
        let (engine, commands) = TranscriptionEngine::for_test();
        let engine = Arc::new(engine);
        let weak = Arc::downgrade(&engine);
        assert!(
            transcribe_with_words(&weak, &Default::default(), Vec::new())
                .unwrap()
                .words
                .is_empty()
        );
        assert!(
            commands.try_recv().is_err(),
            "silence never reaches the model"
        );

        // A busy dictation holds the chunk back until it is idle: the engine
        // it shares is dictating, as a live stream or a finish marks it.
        engine.share();
        engine.set_dictating_for_test(true);
        let request = {
            let weak = weak.clone();
            thread::spawn(move || {
                transcribe_with_words(
                    &weak,
                    &Default::default(),
                    vec![0.1; WORD_CHUNK_SAMPLES + 1_600],
                )
            })
        };
        assert!(
            commands
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err()
        );
        engine.set_dictating_for_test(false);
        let command = commands
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        // A foreground request: after dictation already sent, counted as a
        // request so meeting chunks yield to it, and never inside a stream.
        assert!(matches!(
            command,
            EngineCommand::Foreground { ref clip, .. }
                if !clip.is_empty() && clip.len() <= WORD_CHUNK_SAMPLES
        ));
        // The next chunk waits for this one, so a dictation sent meanwhile
        // runs first.
        assert!(
            commands
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_err()
        );
        drop(command);
        assert!(request.join().unwrap().is_err());
        // Only a weak reference is held: once the engine is gone, a capture
        // fails instead of keeping it alive.
        drop(engine);
        assert!(transcribe_with_words(&weak, &Default::default(), vec![0.1; 16]).is_err());
    }

    #[test]
    #[ignore = "requires HEX_STUTTER_FIXTURE and the installed Parakeet model"]
    fn tdt_decoder_does_not_repeat_single_letter_tokens() {
        let path = PathBuf::from(std::env::var("HEX_STUTTER_FIXTURE").unwrap());
        let mut reader = WavReader::open(path).unwrap();
        let sample_rate = reader.spec().sample_rate;
        let samples = reader
            .samples::<f32>()
            .skip(sample_rate as usize * 20)
            .take(sample_rate as usize * 25)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let samples = resample_for_parakeet(&samples, sample_rate);
        let text = Parakeet::load().unwrap().transcribe(&samples).unwrap();

        assert!(text.contains("sweatshirt"), "unexpected transcript: {text}");
        assert!(
            !text.contains("p p p p") && !text.contains("p-p-p-p"),
            "pathological token repetition: {text}"
        );
    }

    /// Shutdown stops Console work before inference is joined: a submission
    /// that races it must fail, never start a fresh worker.
    #[test]
    fn a_remote_submit_after_shutdown_fails_instead_of_starting_a_worker() {
        let mut remote = RemoteOwner::default();
        assert!(remote.stop().is_none(), "no worker had started");
        assert!(remote.running().is_err());
        assert!(remote.worker.is_none());

        let request = crate::transcription::remote::RemoteRequest::new(
            crate::console::RemoteModel {
                provider_key: "opencode".into(),
                model_id: "fixture".into(),
                name: "Fixture".into(),
                api: crate::console::RemoteModelApi::Chat,
                image_input: false,
                variants: Vec::new(),
            },
            vec![0.0],
        );
        let error = match remote.submit(request, JobCancel::default()) {
            Ok(_) => panic!("a stopped owner started a remote worker"),
            Err(error) => error,
        };
        assert_eq!(error, "Remote transcription: worker stopped");
        assert!(
            remote.worker.is_none(),
            "a stopped owner keeps no worker to start"
        );
    }
}

#[cfg(test)]
#[path = "dictation/tail_tests.rs"]
mod dictation_tail_tests;

#[cfg(test)]
#[path = "dictation/corpus_tests.rs"]
mod dictation_corpus_tests;

/// Loads a GGUF model file directly, for opt-in harnesses that replay
/// recordings without the installed model catalog.
#[cfg(test)]
pub(crate) fn load_test_model(path: &std::path::Path) -> Result<Parakeet> {
    Parakeet::load_from(path, false, Some(&TranscriptionSelection::default()))
}
