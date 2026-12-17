//! The serial Console worker and the clip it waits on.

use std::sync::{Arc, Mutex};

use crate::dictation::DictationClip;
use crate::dictation::cancel::JobCancel;
use crate::dictation::context::ContextSnapshot;
use crate::transcription::PendingTranscription;
use crate::transcription::remote::RemoteCapture;

use super::{DictationJobId, DictationWorker, TranscriptionTarget};

/// The serial Console worker and whether shutdown has stopped it. Both
/// live under one mutex so a submission racing shutdown can neither start a
/// fresh worker nor miss the stopped one.
#[derive(Default)]
pub(super) struct RemoteOwner {
    pub(super) worker: Option<crate::transcription::remote_worker::RemoteWorker>,
    stopping: bool,
}

impl RemoteOwner {
    /// Fails once shutdown has stopped Console work, before any submission
    /// may start a new worker.
    pub(super) fn running(&self) -> std::result::Result<(), String> {
        if self.stopping {
            Err(crate::transcription::remote::failure(
                "remote transcription worker stopped",
            ))
        } else {
            Ok(())
        }
    }

    /// Marks this owner stopped and gives up its worker, so the caller can
    /// shut that worker down without holding this mutex through its join.
    pub(super) fn stop(&mut self) -> Option<crate::transcription::remote_worker::RemoteWorker> {
        self.stopping = true;
        self.worker.take()
    }

    /// Queues `request` on the one serial worker, starting it on first use.
    /// Once stopped, this fails instead of starting a fresh worker.
    pub(super) fn submit(
        &mut self,
        request: crate::transcription::remote::RemoteRequest,
        cancel: JobCancel,
    ) -> std::result::Result<crate::transcription::remote_worker::RemotePending, String> {
        self.running()?;
        if self.worker.is_none() {
            self.worker = Some(
                crate::transcription::remote_worker::RemoteWorker::start(crate::console::shared()?)
                    .map_err(crate::transcription::remote::failure)?,
            );
        }
        self.worker
            .as_ref()
            .expect("remote worker was started")
            .submit_cancellable(request, cancel)
    }
}

impl DictationWorker {
    /// A programmatic capture's final clip. remote is the Console choice
    /// pinned by its start, or None for the local model.
    pub fn transcribe_service(
        &self,
        clip: DictationClip,
        remote: Option<RemoteCapture>,
    ) -> Result<DictationJobId, &'static str> {
        self.submit(
            clip,
            TranscriptionTarget::Service,
            ContextSnapshot::default(),
            None,
            None,
            None,
            remote,
            false,
        )
    }
}

/// One remote clip whose context wait and submission happen on the dictation
/// inference worker. The shortcut path pins the Console choice and starts the
/// attachment reads, but never waits for them.
pub(super) struct PendingRemote {
    pub(super) capture: Option<crate::transcription::remote::RemoteCapture>,
    pub(super) samples: Option<Vec<f32>>,
    pub(super) worker: Arc<Mutex<RemoteOwner>>,
    pub(super) cancel: JobCancel,
}

impl PendingTranscription for PendingRemote {
    fn wait(
        mut self: Box<Self>,
    ) -> std::result::Result<crate::transcription::engine::Transcribed, String> {
        if self.cancel.is_cancelled() {
            return Err(crate::transcription::remote_worker::CANCELLED.into());
        }
        // Quit stops Console work before it drains inference: fail before
        // waiting on attachments or starting a worker after that.
        {
            let remote = self
                .worker
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            remote.running()?;
        }
        let capture = self
            .capture
            .take()
            .ok_or("remote transcription was already submitted")?;
        let samples = self
            .samples
            .take()
            .ok_or("remote transcription was already submitted")?;
        // The attachment deadline starts here, on the inference worker, so a
        // stuck screenshot or clipboard read can never delay the release or
        // the next capture on the shortcut path.
        if self.cancel.is_cancelled() {
            return Err(crate::transcription::remote_worker::CANCELLED.into());
        }
        let request = capture.request(samples, crate::dictation::attachment::FINISH_WAIT_CAP)?;
        let pending = {
            let mut remote = self
                .worker
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            remote.submit(request, self.cancel.clone())?
        };
        // The serial remote worker owns the request now; the mutex is
        // released before its network wait.
        pending.wait()
    }
}
