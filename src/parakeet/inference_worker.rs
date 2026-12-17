//! The inference stage: waits for each accepted clip and hands it to
//! processing or output. A job cancelled before it is reached never submits a
//! remote request and still settles its ordered output slot.

use std::sync::mpsc::{Receiver, SyncSender};
use std::thread;
use std::time::Instant;

use crate::dictation::listener_wake::WakingSender;

use super::{
    CompletedTranscript, DictationInference, DictationJobStage, InferenceJob, JobTimings,
    OutputJob, ProcessorJob, WorkerEvent,
};

pub(super) fn join(worker: Option<thread::JoinHandle<()>>, name: &str) {
    if let Some(worker) = worker
        && worker.join().is_err()
    {
        tracing::error!(worker = name, "worker panicked during shutdown");
    }
}

pub(super) fn run(
    jobs: Receiver<InferenceJob>,
    processor_jobs: &SyncSender<ProcessorJob>,
    output: &SyncSender<OutputJob>,
    events: &WakingSender<WorkerEvent>,
) {
    while let Ok(mut job) = jobs.recv() {
        // A cancel that arrived while this job waited never starts the
        // request, and still settles its ordered output slot.
        if job.cancel.is_cancelled() {
            let _ = output.send(OutputJob::Cancelled {
                ticket: job.ticket,
                job_id: job.job_id,
                control: job.control,
                target: job.target,
                retry: job.retry,
                recording: job.recording,
                audio_ms: job.audio_ms,
            });
            continue;
        }
        // Local inference holds the guard for the engine's whole run. A
        // remote job is a network wait, and holding it there would keep
        // meetings and Annotate from their own local model work.
        let _busy = job.local_inference.then(DictationInference::begin);
        let _ = events.send(WorkerEvent::Stage {
            job_id: job.job_id,
            stage: DictationJobStage::Transcribing,
        });
        let total_started = job.submitted_at;
        let queue_ms = total_started.elapsed().as_millis();
        let inference_started = Instant::now();
        let audio_ms = job.audio_ms;
        let mut ocr_prompt = None;
        let result = job.transcript.wait().map(|transcribed| {
            tracing::info!(
                source = transcribed.source.label(),
                finish_ms = transcribed.finish_ms,
                audio_ms,
                "transcribed dictation"
            );
            job.context.transcription_model = transcribed.model;
            job.context.heard_language = transcribed.language;
            ocr_prompt = transcribed.ocr_prompt;
            let raw = transcribed.text;
            // Labs › Stop phrase: the words that finished this capture never
            // reach the text, and a capture that was only the phrase reads as
            // empty.
            let corrected = match crate::dictation::modes::output::prepare_transcript(
                raw.clone(),
                job.stop_phrase.as_deref(),
                job.target,
            ) {
                crate::dictation::modes::output::PreparedTranscript::Ready(text) => text,
                crate::dictation::modes::output::PreparedTranscript::StopPhraseOnly
                | crate::dictation::modes::output::PreparedTranscript::Empty => String::new(),
            };
            tracing::debug!("prepared dictation transcript without logging its contents");
            corrected
        });
        if job.cancel.is_cancelled() {
            let _ = output.send(OutputJob::Cancelled {
                ticket: job.ticket,
                job_id: job.job_id,
                control: job.control,
                target: job.target,
                retry: job.retry,
                recording: job.recording,
                audio_ms: job.audio_ms,
            });
            continue;
        }
        let timings = JobTimings {
            total_started,
            queue_ms,
            audio_ms,
            prepare_ms: job.prepare_ms,
            inference_ms: inference_started.elapsed().as_millis(),
            send_gate: job.send_gate,
        };
        let target = job.target;
        match result {
            Ok(text) if target.processes() && !text.trim().is_empty() => {
                if processor_jobs
                    .send(ProcessorJob {
                        ticket: job.ticket,
                        job_id: job.job_id,
                        cancel: job.cancel,
                        retry: job.retry,
                        control: job.control,
                        target,
                        text,
                        context: job.context,
                        return_to: job.return_to,
                        language: job.language,
                        timings,
                        recording: job.recording,
                        paste_audio: job.paste_audio,
                        ocr_prompt,
                    })
                    .is_err()
                {
                    break;
                }
            }
            Ok(text) => {
                let result = CompletedTranscript {
                    raw: text.clone(),
                    text,
                    nothing: false,
                    ocr_prompt,
                    application: job.context.application,
                    bundle_name: job.context.bundle_name,
                    return_to: job.return_to,
                    timings,
                    processing: None,
                    recording: job.recording,
                    paste_audio: job.paste_audio,
                };
                if output
                    .send(OutputJob::Completed {
                        ticket: job.ticket,
                        job_id: job.job_id,
                        cancel: job.cancel,
                        retry: job.retry,
                        control: job.control,
                        target,
                        result: Box::new(Ok(result)),
                    })
                    .is_err()
                {
                    break;
                }
            }
            Err(error) => {
                if output
                    .send(OutputJob::Failed {
                        ticket: job.ticket,
                        job_id: job.job_id,
                        cancel: job.cancel,
                        error,
                        retry: job.retry,
                        control: job.control,
                        target,
                        recording: job.recording,
                        audio_ms: job.audio_ms,
                    })
                    .is_err()
                {
                    break;
                }
            }
        }
    }
}
