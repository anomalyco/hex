//! Finishing a Windows capture: a shortcut's clip becomes the job its output
//! stage reads, and a client's `/dictations` clip goes to the backend its start
//! pinned, whose pin also decides whether its recording streams locally.

use std::sync::mpsc::{self, SyncSender, TrySendError};

use super::*;
use crate::dictation::Finish;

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
use crate::transcription::remote::RemoteCapture;
use crate::transcription::remote_worker::{RemotePending, RemoteWorker};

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
        cancel: crate::dictation::cancel::JobCancel,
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
            .submit_cancellable(request, cancel)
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

/// Starts a client's dictation, which counts at once (no hold threshold),
/// and answers its start. A client that already gave up gets no recording.
/// The capture's marker when it records.
pub(super) fn start_service_capture(
    capture: &mut DictationCapture,
    service: &mut ServiceDictations,
    suppressor: &crate::windows::audio_control::AudioSuppressor,
    indicator: Option<&crate::rune_hud::HudSender>,
    started_at: CaptureInstant,
    sample_rate: u32,
) -> Option<crate::audio::capture_marker::CaptureMarker> {
    capture.start_programmatic_at(started_at);
    if !service.started(sample_rate) {
        capture.cancel();
        return None;
    }
    suppressor.suppress();
    if let Some(indicator) = indicator {
        indicator.send(crate::rune_hud::HudEvent::Started);
    }
    Some(crate::audio::capture_marker::CaptureMarker::new())
}

/// Drops what is left of a client's ended dictation (its finish already took
/// the clip) and clears the HUD it showed.
pub(super) fn end_service_capture(
    capture: &mut DictationCapture,
    suppressor: &crate::windows::audio_control::AudioSuppressor,
    indicator: Option<&crate::rune_hud::HudSender>,
    recording: &mut Option<crate::audio::capture_marker::CaptureMarker>,
) {
    capture.cancel();
    suppressor.restore();
    if recording.take().is_some()
        && let Some(indicator) = indicator
    {
        indicator.send(crate::rune_hud::HudEvent::Cancelled);
    }
}

/// A Console capture pinned at the press: the output stage builds its request,
/// which collects the capture's clipboard and screenshot context, encodes the
/// clip, and submits it to the remote worker, and then waits for its text.
pub(super) struct RemoteSubmission {
    capture: RemoteCapture,
    samples: Vec<f32>,
    remote: RemoteSlot,
    cancel: crate::dictation::cancel::JobCancel,
}

impl PendingTranscription for RemoteSubmission {
    fn wait(self: Box<Self>) -> Result<crate::transcription::engine::Transcribed, String> {
        let Self {
            capture,
            samples,
            remote,
            cancel,
        } = *self;
        if cancel.is_cancelled() {
            return Err(crate::transcription::remote_worker::CANCELLED.into());
        }
        let request = capture.request(samples, crate::dictation::attachment::FINISH_WAIT_CAP)?;
        remote.submit(request, cancel)?.wait()
    }
}

/// A client's Console dictation: the request the shortcut path queues, built
/// here and waited on by the listener's own detached thread so a whole-clip
/// request never holds the listener tick. The pin is moved, never cloned.
pub(super) fn remote_submission(
    capture: RemoteCapture,
    samples: Vec<f32>,
    remote: &RemoteSlot,
) -> Box<dyn PendingTranscription> {
    Box::new(RemoteSubmission {
        capture,
        samples,
        remote: remote.clone(),
        cancel: crate::dictation::cancel::JobCancel::default(),
    })
}

/// Finishes a client's `/dictations` capture: its exact end, with no release
/// tail. The clip goes to the backend its start pinned — the one serial Console
/// worker the shortcut path uses, or the local engine — and its text answers
/// through the listener's service reply channel from a detached thread, so no
/// network wait holds the loop. A refused local clip answers at once.
pub(super) fn finish_service(
    capture: &mut DictationCapture,
    id: u64,
    ended_at: CaptureInstant,
    engine: &TranscriptionEngine,
    service: &mut ServiceDictations,
    remote_worker: &RemoteSlot,
    results: &mpsc::Sender<(u64, Result<String, String>)>,
) {
    match capture.finish_with_tail(ended_at, Duration::ZERO) {
        Finish::Discard => service.complete(id, Err("capture-discarded".into())),
        Finish::Transcribe(mut clip) => {
            service.transcribing(id, clip.duration_ms());
            let transcript: Box<dyn PendingTranscription> = match service.take_finish_remote(id) {
                Some(remote) => {
                    // Console keeps no local stream: its one request is built
                    // and queued on the serial worker a hotkey capture uses.
                    let _ = clip.take_stream();
                    remote_submission(remote, clip.into_transcription_samples(), remote_worker)
                }
                None => match engine.finish(
                    clip.take_stream(),
                    clip.take_pause_chunks(),
                    clip.into_transcription_samples(),
                ) {
                    Ok(transcript) => Box::new(transcript),
                    Err(error) => {
                        service.complete(id, Err(format!("{error:#}")));
                        return;
                    }
                },
            };
            let results = results.clone();
            thread::spawn(move || {
                let result = transcript.wait().map(|transcribed| transcribed.text);
                let _ = results.send((id, result));
            });
        }
    }
}

/// Streams a recording client's dictation on the local model unless its start
/// pinned Console. A Console capture is whole-clip, so it never loads, warms, or
/// decodes the local model, and it publishes no live words.
pub(super) fn stream_service_locally(
    capture: &mut DictationCapture,
    engine: &TranscriptionEngine,
    service: &mut ServiceDictations,
) {
    if service.console_pinned() {
        return;
    }
    capture.begin_stream(engine);
    if let Some(partial) = capture.report_live_text() {
        service.partial(&partial);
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
    id: u64,
    cancel: crate::dictation::cancel::JobCancel,
    latest: &crate::dictation::cancel::LatestJob,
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
            latest.end_finish();
            no_speech(print);
            events.dictation(DictationPhase::Discarded, "")?
        }
        Finish::Transcribe(clip) if clip.is_near_silent_for(remote_pinned) => {
            latest.end_finish();
            submitted.digital_silence = clip.is_digital_silence();
            no_speech(print);
            events.dictation(DictationPhase::Discarded, "")?
        }
        Finish::Transcribe(mut clip) => {
            let retry =
                Some(crate::transcription::remote::RemoteCapture::retry_target_of(remote.as_ref()));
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
                let recording = crate::history::Recording::for_capture(&samples);
                let job = OutputJob::Dictation(Box::new(Job {
                    id,
                    cancel: cancel.clone(),
                    retry: retry.clone(),
                    context,
                    transcript: Box::new(RemoteSubmission {
                        capture: remote,
                        samples,
                        remote: remote_worker.clone(),
                        cancel: cancel.clone(),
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
                        latest.install(id, cancel);
                        submitted.job = true;
                        events.dictation(DictationPhase::Transcribing, "")?;
                    }
                    Err(TrySendError::Full(_)) => {
                        latest.end_finish();
                        fail(events, "dictation queue is full")?;
                    }
                    Err(TrySendError::Disconnected(_)) => {
                        latest.end_finish();
                        return Err(eyre!("Windows dictation worker is unavailable"));
                    }
                }
            } else {
                let job = ClipJob {
                    id,
                    cancel,
                    retry,
                    print,
                    flavour,
                    by_shortcut,
                    context,
                    ocr,
                    stop_phrase,
                    return_to,
                    salvaged: false,
                };
                match queue_clip(clip, job, engine, jobs, pending, Some(latest), false)? {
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
    id: u64,
    cancel: crate::dictation::cancel::JobCancel,
    latest: &crate::dictation::cancel::LatestJob,
) -> Result<Salvaged> {
    let clip = match capture.finish_with_tail(through, Duration::ZERO) {
        Finish::Transcribe(clip) if !clip.is_near_silent() => clip,
        _ => return Ok(Salvaged::Nothing),
    };
    let job = ClipJob {
        id,
        cancel,
        retry: Some(crate::history::HistoryRetry::local()),
        print: None,
        flavour,
        by_shortcut,
        context: crate::windows::context::begin_capture(!flavour.raw() && reads_page),
        ocr: Default::default(),
        stop_phrase: None,
        return_to,
        salvaged: true,
    };
    match queue_clip(clip, job, engine, jobs, pending, Some(latest), true)? {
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
    id: u64,
    cancel: crate::dictation::cancel::JobCancel,
    retry: Option<crate::history::HistoryRetry>,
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
    latest: Option<&crate::dictation::cancel::LatestJob>,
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
    let transcript = match engine.finish_with_ocr(stream, pause_chunks, samples, job.ocr) {
        Ok(transcript) => transcript,
        Err(error) => {
            if !unpaired && let Some(latest) = latest {
                latest.end_finish();
            }
            return Err(error);
        }
    };
    let job = OutputJob::Dictation(Box::new(Job {
        id: job.id,
        cancel: job.cancel.clone(),
        retry: job.retry.clone(),
        context: job.context,
        transcript: Box::new(transcript),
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
            Err(eyre!("Windows dictation worker is unavailable"))
        }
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
        let error = match slot.submit(request(), crate::dictation::cancel::JobCancel::default()) {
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
