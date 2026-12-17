//! One ordered output job's delivery: failure, cancellation, or the
//! platform-neutral output policy in `crate::dictation::modes::output`.

use color_eyre::eyre::Result;

use crate::dictation::paste_last::LastDictation;
use crate::history::History;
use crate::paste::PasteMode;

use super::pending_return::PendingSend;
use super::{OutputJob, PasteKind, WorkerEvent};

pub(super) fn finish_output(
    job: OutputJob,
    paste: &mut impl FnMut(&str, PasteMode, Option<&[f32]>) -> Result<String>,
    last_transcript: &mut Option<LastDictation>,
    history: Option<&History>,
    pending: &mut PendingSend,
) -> WorkerEvent {
    match job {
        OutputJob::PreparePaste => unreachable!("paste preparation bypasses ordered output"),
        OutputJob::Skipped { .. } => unreachable!("skipped sequences never reach finish_output"),
        #[cfg(hex_capture)]
        OutputJob::Recent { .. } => unreachable!("a recent paste uses its own insertion adapter"),
        OutputJob::Failed {
            ticket,
            job_id,
            cancel,
            error,
            retry,
            control,
            target,
            mut recording,
            audio_ms,
        } => {
            // Settle the non-delivery outcome against Cancel before History:
            // a cancel that already won is reported as one, and a later cancel
            // reports TooLate instead of contradicting a written failure.
            let terminal = !cancel.is_cancelled() && cancel.try_finish();
            if cancel.is_cancelled() {
                if let Some(retry) = retry {
                    crate::dictation::modes::output::record_cancelled(
                        history,
                        target,
                        audio_ms,
                        recording.take(),
                        retry,
                        None,
                    );
                }
                control.answer_print(crate::control::PrintedTranscript::Cancelled);
                ticket.settle();
                return WorkerEvent::Cancelled {
                    job_id,
                    target,
                    recording,
                    audio_ms,
                };
            }
            if terminal
                && let Some(retry) = retry
                && !crate::transcription::remote_worker::is_internal(&error)
            {
                crate::dictation::modes::output::record_failure(
                    history, target, audio_ms, recording, retry, &error,
                );
            }
            control.answer_print(crate::control::PrintedTranscript::Failed(error.clone()));
            ticket.settle();
            WorkerEvent::Completed {
                job_id,
                target,
                result: Err(error),
                processing: None,
            }
        }
        OutputJob::Cancelled {
            ticket,
            job_id,
            control,
            target,
            retry,
            mut recording,
            audio_ms,
        } => {
            if let Some(retry) = retry {
                crate::dictation::modes::output::record_cancelled(
                    history,
                    target,
                    audio_ms,
                    recording.take(),
                    retry,
                    None,
                );
            }
            control.answer_print(crate::control::PrintedTranscript::Cancelled);
            ticket.settle();
            WorkerEvent::Cancelled {
                job_id,
                target,
                recording,
                audio_ms,
            }
        }
        OutputJob::Completed {
            ticket,
            job_id,
            cancel,
            retry,
            control,
            target,
            result,
        } => {
            let result = *result;
            // Cancel wins unless delivery already began. An empty result is
            // a non-delivery terminal outcome: settle it with try_finish so a
            // cancel that wins before the decision still reports Cancelled.
            let empty = result
                .as_ref()
                .is_ok_and(|completed| completed.nothing || completed.text.trim().is_empty());
            let owns = !cancel.is_cancelled()
                && match &result {
                    Ok(_) if empty => cancel.try_finish(),
                    Ok(_) => cancel.begin_delivery(),
                    Err(_) => true,
                };
            if !owns {
                let (mut recording, audio_ms) = result
                    .ok()
                    .map(|completed| (completed.recording, completed.timings.audio_ms))
                    .unwrap_or((None, 0));
                if let Some(retry) = retry {
                    crate::dictation::modes::output::record_cancelled(
                        history,
                        target,
                        audio_ms,
                        recording.take(),
                        retry,
                        None,
                    );
                }
                control.answer_print(crate::control::PrintedTranscript::Cancelled);
                cancel.finish();
                ticket.settle();
                return WorkerEvent::Cancelled {
                    job_id,
                    target,
                    recording,
                    audio_ms,
                };
            }
            let processing = result
                .as_ref()
                .ok()
                .and_then(|result| result.processing.clone());
            let result = result.and_then(|completed| {
                super::output_history::deliver_completed(
                    target,
                    completed,
                    retry,
                    paste,
                    last_transcript,
                    history,
                    pending,
                )
            });
            cancel.finish();
            if target.is_print() {
                control.answer_print(match &result {
                    Ok(text) if text.trim().is_empty() => {
                        crate::control::PrintedTranscript::NoSpeech
                    }
                    Ok(text) => crate::control::PrintedTranscript::Text(text.clone()),
                    Err(error) => crate::control::PrintedTranscript::Failed(error.clone()),
                });
            }
            ticket.settle();
            WorkerEvent::Completed {
                job_id,
                target,
                result,
                processing,
            }
        }
        OutputJob::Paste { ticket, kind } => {
            let result = match kind {
                PasteKind::LastTranscript => super::output_history::paste_last(
                    last_transcript.as_ref(),
                    history.and_then(History::recovered_output),
                    &mut |text, mode| paste(text, mode, None),
                ),
            };
            ticket.settle();
            WorkerEvent::Pasted { kind, result }
        }
    }
}
