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
use crate::dictation::{DictationCapture, DictationClip, Finish};
use crate::feedback;
use crate::transcription::engine::TranscriptionEngine;

use super::typing::CaptureTyping;
use super::{Job, JobTranscript, OutputJob, fail};

/// The job fields besides its audio.
struct ClipJob {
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
            // A short tap or chord withdraws the start tone of its press.
            feedback::retract_start();
            no_speech(print);
            events.dictation(DictationPhase::Discarded, "")?
        }
        Finish::Transcribe(clip) if clip.is_near_silent_for(remote_pinned) => {
            let silent = clip.is_digital_silence();
            no_speech(print);
            events.dictation(DictationPhase::Discarded, "")?;
            return Ok(silent);
        }
        Finish::Transcribe(clip) => {
            let job = ClipJob {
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
            match queue_clip(clip, job, engine, jobs, pending)? {
                Queued::Job => events.dictation(DictationPhase::Transcribing, "")?,
                // The dropped job's session guard cancels its preedit.
                Queued::Full => fail_full_queue(events, remote_pinned)?,
            }
        }
    }
    Ok(false)
}

fn fail_full_queue(events: &EventLog, remote_pinned: bool) -> Result<()> {
    let error = if remote_pinned {
        crate::transcription::remote::failure("dictation queue is full")
    } else {
        "dictation queue is full".into()
    };
    if remote_pinned {
        crate::rune_ui::live_text::show_failure(&error);
    }
    fail(events, error)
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
) -> Result<Salvaged> {
    // The capture's pinned backend is consumed by this salvage exactly once:
    // a remote capture keeps its request and never falls back to local
    // inference; local captures have no pin.
    let remote = remote.take();
    let remote_requested = remote.is_some();
    let clip = match capture.finish_with_tail(through, Duration::ZERO) {
        Finish::Transcribe(clip) if !clip.is_near_silent_for(remote_requested) => clip,
        _ => return Ok(Salvaged::Nothing),
    };
    let job = ClipJob {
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
    match queue_clip(clip, job, engine, jobs, pending)? {
        Queued::Job => {
            events.salvaged_dictation()?;
            Ok(Salvaged::Job)
        }
        Queued::Full => {
            fail_full_queue(events, remote_requested)?;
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
    let recording = crate::history::Recording::keep(&samples);
    let remote_model =
        crate::transcription::remote::RemoteCapture::model_label_of(job.remote.as_ref());
    // Local finishes on submission, as before. A remote request is built
    // and queued by the output worker; this thread only pinned what the
    // capture started with.
    let transcript = match job.remote {
        Some(capture) => JobTranscript::Remote {
            capture: Box::new(capture),
            samples,
        },
        None => {
            JobTranscript::Local(engine.finish_with_ocr(stream, pause_chunks, samples, job.ocr)?)
        }
    };
    let job = OutputJob::Dictation(Box::new(Job {
        remote_model,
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
            Ok(Queued::Job)
        }
        Err(TrySendError::Full(_)) => Ok(Queued::Full),
        Err(TrySendError::Disconnected(_)) => Err(eyre!("dictation worker is unavailable")),
    }
}
