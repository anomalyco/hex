//! One ordered output job's delivery through the platform-neutral output
//! policy in `crate::dictation::modes::output`.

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
        OutputJob::Completed {
            ticket,
            job_id,
            remote_model,
            control,
            target,
            result,
        } => {
            let result = *result;
            let processing = result
                .as_ref()
                .ok()
                .and_then(|result| result.processing.clone());
            let result = result.and_then(|completed| {
                super::output_history::deliver_completed(
                    target,
                    completed,
                    remote_model,
                    paste,
                    last_transcript,
                    history,
                    pending,
                )
            });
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
