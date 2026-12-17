//! Finishing a Windows capture: the clip goes to the dictation worker as the
//! job its output stage reads.

use super::*;
use crate::transcription::remote::RemoteCapture;
use crate::transcription::remote_worker::{RemotePending, RemoteWorker};

/// Logs a failed dictation or paste with the sound set's error sound.
pub(super) fn fail(events: &EventLog, error: impl Into<String>) -> Result<()> {
    crate::feedback::play(crate::feedback::Tone::Error);
    let error = error.into();
    if error.starts_with("Remote transcription") {
        crate::rune_ui::live_text::show_failure(&error);
    }
    events.dictation(DictationPhase::Failed(error), "")?;
    Ok(())
}

/// The Console transcriber's serial worker. The output stage starts it with
/// the first remote job, and the listener stops it before joining that stage,
/// so a shutdown never waits on a network call. Starting and stopping share
/// one lock, so a job still building its request when the listener stops
/// cannot start a worker the join no longer stops.
#[derive(Clone, Default)]
pub(super) struct RemoteSlot(Arc<Mutex<RemoteState>>);

#[derive(Default)]
struct RemoteState {
    worker: Option<RemoteWorker>,
    /// The listener has begun shutting down: no worker may start or take work.
    stopping: bool,
}

impl RemoteSlot {
    fn submit(
        &self,
        request: crate::transcription::remote::RemoteRequest,
    ) -> Result<RemotePending, String> {
        let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if state.stopping {
            return Err(crate::transcription::remote::failure(
                "remote transcription worker stopped",
            ));
        }
        if state.worker.is_none() {
            state.worker = Some(
                crate::console::shared()
                    .and_then(RemoteWorker::start)
                    .map_err(crate::transcription::remote::failure)?,
            );
        }
        state
            .worker
            .as_ref()
            .expect("the remote worker was just started")
            .submit(request)
    }

    pub(super) fn stop(&self) {
        let worker = {
            let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
            state.stopping = true;
            state.worker.take()
        };
        // Joining no longer depends on this lock: a submit that lost the race
        // sees `stopping` and never starts a replacement.
        if let Some(mut worker) = worker {
            worker.shutdown();
        }
    }
}

/// A Console capture pinned at the press: the output stage builds its request,
/// which collects the capture's clipboard and screenshot context, encodes the
/// clip, and submits it to the remote worker, and then waits for its text.
pub(super) struct RemoteSubmission {
    capture: RemoteCapture,
    samples: Vec<f32>,
    remote: RemoteSlot,
}

impl PendingTranscription for RemoteSubmission {
    fn wait(self: Box<Self>) -> Result<crate::transcription::engine::Transcribed, String> {
        let Self {
            capture,
            samples,
            remote,
        } = *self;
        let request = capture.request(samples, crate::dictation::attachment::FINISH_WAIT_CAP)?;
        remote.submit(request)?.wait()
    }
}

/// What a finished capture became.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Submitted {
    /// The clip went to the dictation worker.
    pub job: bool,
    /// The clip was discarded and every sample was exactly zero: the stream
    /// runs but delivers digital silence (#3228).
    pub digital_silence: bool,
}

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
    context: crate::windows::context::PendingContext,
    ocr: crate::dictation::ocr_capture::OcrCapture,
    stop_phrase: Option<String>,
    return_to: Option<crate::windows::paste::CaptureWindow>,
    remote: Option<RemoteCapture>,
    remote_worker: &RemoteSlot,
) -> Result<Submitted> {
    let mut submitted = Submitted::default();
    let remote_pinned = remote.is_some();
    let no_speech = |print: Option<PrintReply>| {
        if let Some(print) = print {
            print.send(PrintedTranscript::NoSpeech);
        }
    };
    match capture.finish_with_tail(ended_at, tail) {
        Finish::Discard => {
            no_speech(print);
            events.dictation(DictationPhase::Discarded, "")?
        }
        Finish::Transcribe(clip) if clip.is_near_silent_for(remote_pinned) => {
            submitted.digital_silence = clip.is_digital_silence();
            no_speech(print);
            events.dictation(DictationPhase::Discarded, "")?
        }
        Finish::Transcribe(mut clip) => {
            if let Some(remote) = remote {
                let audio_ms = clip.duration_ms();
                // Console keeps no local stream; its one request waits for
                // the output stage to build and submit it.
                let _ = clip.take_stream();
                let samples = clip.into_transcription_samples();
                let language = engine
                    .held_selection()
                    .unwrap_or_else(|| crate::app_settings::transcription_selection().1)
                    .language;
                let recording = crate::history::Recording::keep(&samples);
                let job = OutputJob::Dictation(Box::new(Job {
                    context,
                    transcript: Box::new(RemoteSubmission {
                        capture: remote,
                        samples,
                        remote: remote_worker.clone(),
                    }),
                    audio_ms,
                    language,
                    recording,
                    print,
                    flavour,
                    by_shortcut,
                    stop_phrase,
                    return_to,
                    salvaged: false,
                }));
                match jobs.try_send(job) {
                    Ok(()) => {
                        *pending += 1;
                        submitted.job = true;
                        events.dictation(DictationPhase::Transcribing, "")?;
                    }
                    Err(TrySendError::Full(_)) => fail(events, "dictation queue is full")?,
                    Err(TrySendError::Disconnected(_)) => {
                        return Err(eyre!("Windows dictation worker is unavailable"));
                    }
                }
            } else {
                let job = ClipJob {
                    print,
                    flavour,
                    by_shortcut,
                    context,
                    ocr,
                    stop_phrase,
                    return_to,
                    salvaged: false,
                };
                match queue_clip(clip, job, engine, jobs, pending)? {
                    Queued::Job => {
                        submitted.job = true;
                        events.dictation(DictationPhase::Transcribing, "")?;
                    }
                    Queued::Full => fail(events, "dictation queue is full")?,
                }
            }
        }
    }
    Ok(submitted)
}

/// What a recording whose microphone stopped mid-dictation became.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Salvaged {
    /// The audio before the loss went to the dictation worker.
    Job,
    /// Nothing worth transcribing: too short or near-silent.
    Nothing,
    /// The clip was worth keeping but the queue was full; already reported.
    Rejected,
}

/// A shortcut dictation whose microphone stopped delivering keeps the audio
/// it heard before the loss (#3629), as on macOS: it is transcribed like any
/// dictation, kept in History, and copied instead of pasted, because whatever
/// disrupted the microphone may have taken focus.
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
    return_to: Option<crate::windows::paste::CaptureWindow>,
) -> Result<Salvaged> {
    let clip = match capture.finish_with_tail(through, Duration::ZERO) {
        Finish::Transcribe(clip) if !clip.is_near_silent() => clip,
        _ => return Ok(Salvaged::Nothing),
    };
    let job = ClipJob {
        print: None,
        flavour,
        by_shortcut,
        context: crate::windows::context::begin_capture(!flavour.raw() && reads_page),
        ocr: Default::default(),
        stop_phrase: None,
        return_to,
        salvaged: true,
    };
    match queue_clip(clip, job, engine, jobs, pending)? {
        Queued::Job => {
            events.salvaged_dictation()?;
            Ok(Salvaged::Job)
        }
        Queued::Full => {
            fail(events, "dictation queue is full")?;
            Ok(Salvaged::Rejected)
        }
    }
}

/// A finished clip's job fields besides its audio.
struct ClipJob {
    print: Option<PrintReply>,
    flavour: crate::dictation::DictationFlavour,
    by_shortcut: bool,
    context: crate::windows::context::PendingContext,
    ocr: crate::dictation::ocr_capture::OcrCapture,
    stop_phrase: Option<String>,
    return_to: Option<crate::windows::paste::CaptureWindow>,
    salvaged: bool,
}

enum Queued {
    Job,
    Full,
}

fn queue_clip(
    mut clip: crate::dictation::DictationClip,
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
    let job = OutputJob::Dictation(Box::new(Job {
        context: job.context,
        transcript: Box::new(engine.finish_with_ocr(stream, pause_chunks, samples, job.ocr)?),
        audio_ms,
        language,
        recording,
        print: job.print,
        flavour: job.flavour,
        by_shortcut: job.by_shortcut,
        stop_phrase: job.stop_phrase,
        return_to: job.return_to,
        salvaged: job.salvaged,
    }));
    match jobs.try_send(job) {
        Ok(()) => {
            *pending += 1;
            Ok(Queued::Job)
        }
        Err(TrySendError::Full(_)) => Ok(Queued::Full),
        Err(TrySendError::Disconnected(_)) => Err(eyre!("Windows dictation worker is unavailable")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::transcription::remote::RemoteRequest;

    fn request() -> RemoteRequest {
        RemoteRequest::new(
            crate::console::RemoteModel {
                provider_key: "opencode".into(),
                model_id: "fixture".into(),
                name: "Fixture".into(),
                api: crate::console::RemoteModelApi::Chat,
                image_input: false,
                variants: Vec::new(),
            },
            vec![0.0],
        )
    }

    /// A Console job still building its request when the listener stops must
    /// not start a worker afterwards: the join it escapes would wait on the
    /// network call instead of ending Hex.
    #[test]
    fn a_slot_stopped_before_its_first_submit_never_starts_a_worker() {
        let slot = RemoteSlot::default();
        slot.stop();
        let error = match slot.submit(request()) {
            Ok(_) => panic!("a stopped slot accepted work"),
            Err(error) => error,
        };
        assert!(error.starts_with("Remote transcription: "), "{error}");
        let state = slot.0.lock().unwrap_or_else(|error| error.into_inner());
        assert!(state.worker.is_none());
        drop(state);
        // Stopping again, as the listener's end and the slot's drop both do,
        // changes nothing.
        slot.stop();
    }
}
