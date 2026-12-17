//! How a Linux capture becomes an output job: a release's finished clip, or
//! the audio a shortcut dictation heard before its microphone stopped (#3939).
//! Split from [`super`] to keep it under the source cap.

use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::Duration;

use color_eyre::Result;
use color_eyre::eyre::eyre;

use crate::audio::CaptureInstant;
use crate::control::{PrintReply, PrintedTranscript};
use crate::desktop::events::{DictationPhase, EventLog};
use crate::dictation::cancel::{JobCancel, LatestJob};
use crate::dictation::{DictationCapture, DictationClip, Finish};
use crate::feedback;
use crate::transcription::engine::TranscriptionEngine;

use super::typing::CaptureTyping;
use super::{Job, JobTranscript, OutputJob, fail};

/// The job fields besides its audio.
struct ClipJob {
    id: u64,
    cancel: JobCancel,
    retry: Option<crate::history::HistoryRetry>,
    print: Option<PrintReply>,
    flavour: crate::dictation::DictationFlavour,
    by_shortcut: bool,
    typing: Option<CaptureTyping>,
    context: crate::linux::context::PendingContext,
    ocr: crate::dictation::ocr_capture::OcrCapture,
    stop_phrase: Option<String>,
    salvaged: bool,
    remote: Option<crate::transcription::remote::RemoteCapture>,
}

enum Queued {
    Job,
    Full,
}

/// Finishes a released capture. Returns whether the clip was digital
/// silence, so the caller can reopen a stream that delivers only zeros.
#[allow(clippy::too_many_arguments)]
pub(super) fn submit_capture(
    capture: &mut DictationCapture,
    ended_at: CaptureInstant,
    tail: Duration,
    engine: &TranscriptionEngine,
    jobs: &SyncSender<OutputJob>,
    events: &mut EventLog,
    pending: &mut usize,
    print: Option<PrintReply>,
    flavour: crate::dictation::DictationFlavour,
    by_shortcut: bool,
    typing: &mut Option<CaptureTyping>,
    context: crate::linux::context::PendingContext,
    ocr: crate::dictation::ocr_capture::OcrCapture,
    stop_phrase: Option<String>,
    remote: Option<crate::transcription::remote::RemoteCapture>,
    id: u64,
    cancel: JobCancel,
    latest: &LatestJob,
) -> Result<bool> {
    // A discarded capture drops this guard without starting or ending a
    // session; a transcribed one moves it into the job.
    let typing = typing.take();
    let remote_pinned = remote.is_some();
    let no_speech = |print: Option<PrintReply>| {
        if let Some(print) = print {
            print.send(PrintedTranscript::NoSpeech);
        }
    };
    match capture.finish_with_tail(ended_at, tail) {
        Finish::Discard => {
            latest.end_finish();
            // A short tap or chord withdraws the start tone of its press.
            feedback::retract_start();
            no_speech(print);
            events.dictation(DictationPhase::Discarded, "")?
        }
        Finish::Transcribe(clip) if clip.is_near_silent_for(remote_pinned) => {
            latest.end_finish();
            let silent = clip.is_digital_silence();
            no_speech(print);
            events.dictation(DictationPhase::Discarded, "")?;
            return Ok(silent);
        }
        Finish::Transcribe(clip) => {
            let remote_requested = remote.is_some();
            let retry =
                Some(crate::transcription::remote::RemoteCapture::retry_target_of(remote.as_ref()));
            let job = ClipJob {
                id,
                cancel,
                retry,
                print,
                flavour,
                by_shortcut,
                typing,
                context,
                ocr,
                stop_phrase,
                salvaged: false,
                remote,
            };
            match queue_clip(clip, job, engine, jobs, pending, Some(latest), false)? {
                Queued::Job => events.dictation(DictationPhase::Transcribing, "")?,
                // The dropped job's session guard cancels its preedit.
                Queued::Full => fail(
                    events,
                    if remote_requested {
                        crate::transcription::remote::failure("dictation queue is full")
                    } else {
                        "dictation queue is full".into()
                    },
                )?,
            }
        }
    }
    Ok(false)
}

/// What a recording whose microphone stopped mid-dictation became.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Salvaged {
    /// The audio before the loss went to the output worker.
    Job,
    /// Nothing worth transcribing: too short or near-silent.
    Nothing,
    /// The clip was worth keeping but the queue was full; already reported.
    Rejected,
}

/// A dictation whose microphone stopped delivering keeps the audio it heard
/// before the loss, as on macOS and Windows: it is transcribed like any
/// dictation, kept in History and for Paste last dictation, and copied instead
/// of pasted, because whatever disrupted the microphone may have taken focus.
/// Live typing is never used for it.
#[allow(clippy::too_many_arguments)]
pub(super) fn salvage_capture(
    capture: &mut DictationCapture,
    through: CaptureInstant,
    engine: &TranscriptionEngine,
    jobs: &SyncSender<OutputJob>,
    events: &mut EventLog,
    pending: &mut usize,
    flavour: crate::dictation::DictationFlavour,
    by_shortcut: bool,
    reads_page: bool,
    remote: &mut Option<crate::transcription::remote::RemoteCapture>,
    id: u64,
    cancel: JobCancel,
    latest: &LatestJob,
) -> Result<Salvaged> {
    // The capture's pinned backend is consumed by this salvage exactly once:
    // a Console capture keeps its remote request and retry target, and never
    // falls back to local inference; local captures have no pin.
    let remote = remote.take();
    let remote_requested = remote.is_some();
    let retry = Some(crate::transcription::remote::RemoteCapture::retry_target_of(remote.as_ref()));
    let clip = match capture.finish_with_tail(through, Duration::ZERO) {
        Finish::Transcribe(clip) if !clip.is_near_silent_for(remote_requested) => clip,
        _ => return Ok(Salvaged::Nothing),
    };
    let job = ClipJob {
        id,
        cancel,
        retry,
        print: None,
        flavour,
        by_shortcut,
        typing: None,
        context: crate::linux::context::begin_capture(!flavour.raw() && reads_page),
        ocr: Default::default(),
        stop_phrase: None,
        salvaged: true,
        remote,
    };
    match queue_clip(clip, job, engine, jobs, pending, Some(latest), true)? {
        Queued::Job => {
            events.salvaged_dictation()?;
            Ok(Salvaged::Job)
        }
        Queued::Full => {
            fail(
                events,
                if remote_requested {
                    crate::transcription::remote::failure("dictation queue is full")
                } else {
                    "dictation queue is full".into()
                },
            )?;
            Ok(Salvaged::Rejected)
        }
    }
}

fn queue_clip(
    mut clip: DictationClip,
    job: ClipJob,
    engine: &TranscriptionEngine,
    jobs: &SyncSender<OutputJob>,
    pending: &mut usize,
    latest: Option<&LatestJob>,
    unpaired: bool,
) -> Result<Queued> {
    let audio_ms = clip.duration_ms();
    let mut stream = clip.take_stream();
    let pause_chunks = clip.take_pause_chunks();
    let samples = clip.into_transcription_samples();
    let language = engine
        .held_selection()
        .unwrap_or_else(|| crate::app_settings::transcription_selection().1)
        .language;
    if let Some(stream) = &mut stream {
        stream.set_punctuates_downstream(crate::dictation::cleanup::will_punctuate(
            !job.flavour.raw(),
            &language,
        ));
    }
    let recording = crate::history::Recording::for_capture(&samples);
    let (job_id, job_cancel) = (job.id, job.cancel.clone());
    // Local finishes on submission, as before. Console's request is built
    // and queued by the output worker; this thread only pinned what the
    // capture started with.
    let transcript = match job.remote {
        Some(capture) => JobTranscript::Remote {
            capture: Box::new(capture),
            samples,
        },
        None => match engine.finish_with_ocr(stream, pause_chunks, samples, job.ocr) {
            Ok(transcript) => JobTranscript::Local(transcript),
            Err(error) => {
                if !unpaired && let Some(latest) = latest {
                    latest.end_finish();
                }
                return Err(eyre!("{error:#}"));
            }
        },
    };
    let job = OutputJob::Dictation(Box::new(Job {
        id: job.id,
        cancel: job.cancel.clone(),
        retry: job.retry.clone(),
        transcript,
        context: job.context,
        audio_ms,
        language,
        recording,
        print: job.print,
        flavour: job.flavour,
        typing: job.typing.map(|CaptureTyping { session, .. }| session),
        by_shortcut: job.by_shortcut,
        stop_phrase: job.stop_phrase,
        salvaged: job.salvaged,
    }));
    match jobs.try_send(job) {
        Ok(()) => {
            *pending += 1;
            if let Some(latest) = latest {
                if unpaired {
                    latest.install_unpaired(job_id, job_cancel);
                } else {
                    latest.install(job_id, job_cancel);
                }
            }
            Ok(Queued::Job)
        }
        Err(TrySendError::Full(_)) => {
            if !unpaired && let Some(latest) = latest {
                latest.end_finish();
            }
            Ok(Queued::Full)
        }
        Err(TrySendError::Disconnected(_)) => {
            if !unpaired && let Some(latest) = latest {
                latest.end_finish();
            }
            Err(eyre!("dictation worker is unavailable"))
        }
    }
}
