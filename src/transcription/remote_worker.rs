//! A serial owner for remote transcription work with a bounded queue.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::transcription::PendingTranscription;
use crate::transcription::engine::Transcribed;

use super::remote::{self, RemoteRequest};

/// Two waiting jobs plus the one the worker has taken. Submission never waits
/// for space, so the audio-capture path can reject excess work immediately.
const QUEUE_CAPACITY: usize = 2;
/// How often a waiter wakes to notice cancellation or shutdown. It never ends
/// a job.
const POLL: Duration = Duration::from_millis(100);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);
pub(crate) const CANCELLED: &str = "remote transcription was cancelled";
pub(crate) const STOPPED: &str = "remote transcription worker stopped";

struct Job {
    request: Option<RemoteRequest>,
    /// Drop, shutdown, or a failed wait; internal, never a user cancel.
    cancel: Arc<AtomicBool>,
    reply: mpsc::Sender<Result<Transcribed, String>>,
}

impl Job {
    fn finish(self, result: Result<Transcribed, String>) {
        let _ = self.reply.send(result);
    }
}

pub struct RemoteWorker {
    sender: Option<SyncSender<Job>>,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RemoteWorker {
    pub fn start() -> Result<Self, String> {
        Self::start_runner(|request, cancel| remote::transcribe(request, &cancel))
    }

    fn start_runner(
        run: impl Fn(RemoteRequest, Arc<AtomicBool>) -> Result<Transcribed, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        let stopping = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new()
            .name("hex-remote-transcription".into())
            .spawn({
                let stopping = stopping.clone();
                move || worker_loop(receiver, run, stopping)
            })
            .map_err(|error| format!("could not start the remote transcription worker: {error}"))?;
        Ok(Self {
            sender: Some(sender),
            stopping,
            thread: Some(thread),
        })
    }

    /// Queues a recording without blocking the caller. A full queue is an
    /// error, not backpressure onto audio capture.
    pub fn submit(&self, request: RemoteRequest) -> Result<RemotePending, String> {
        self.submit_inner(request).map_err(remote::failure)
    }

    fn submit_inner(&self, request: RemoteRequest) -> Result<RemotePending, String> {
        if self.stopping.load(Ordering::Acquire) {
            return Err(STOPPED.into());
        }
        let (reply, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let job = Job {
            request: Some(request),
            cancel: cancel.clone(),
            reply,
        };
        let sender = self.sender.as_ref().ok_or_else(|| STOPPED.to_string())?;
        match sender.try_send(job) {
            Ok(()) => Ok(RemotePending {
                reply: receiver,
                cancel,
                stopping: self.stopping.clone(),
            }),
            Err(TrySendError::Full(_)) => Err("remote transcription queue is full".into()),
            Err(TrySendError::Disconnected(_)) => Err(STOPPED.into()),
        }
    }

    pub fn shutdown(&mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        // Disconnecting wakes a waiting worker. It drops queued Jobs without
        // running them; an in-flight blocking HTTPS call cannot be interrupted,
        // so the thread is left running rather than holding Quit on the network.
        self.sender.take();
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = Instant::now() + SHUTDOWN_WAIT;
        while !thread.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        } else {
            tracing::warn!("remote transcription worker did not stop in time; leaving it running");
        }
    }
}

impl Drop for RemoteWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn worker_loop(
    receiver: Receiver<Job>,
    run: impl Fn(RemoteRequest, Arc<AtomicBool>) -> Result<Transcribed, String>,
    stopping: Arc<AtomicBool>,
) {
    // Runs on a normal exit and while a job unwinds the worker: waiters fail
    // with "worker stopped" instead of waiting for a reply that will never come.
    struct Exit(Arc<AtomicBool>);
    impl Drop for Exit {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let _exit = Exit(stopping.clone());
    while let Ok(mut job) = receiver.recv() {
        if stopping.load(Ordering::Acquire) {
            break;
        }
        if job.cancel.load(Ordering::Acquire) {
            job.finish(Err(CANCELLED.into()));
            continue;
        }
        let request = job
            .request
            .take()
            .expect("a queued remote request is present");
        let result = run(request, job.cancel.clone());
        if job.cancel.load(Ordering::Acquire) {
            job.finish(Err(CANCELLED.into()));
        } else {
            job.finish(result);
        }
    }
}

/// A remote result in flight. There is no deadline: it ends with text, a
/// genuine error, cancellation, or shutdown.
pub struct RemotePending {
    reply: Receiver<Result<Transcribed, String>>,
    cancel: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
}

impl RemotePending {
    pub fn wait(self) -> Result<Transcribed, String> {
        self.wait_inner().map_err(remote::failure)
    }

    fn wait_inner(self) -> Result<Transcribed, String> {
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(CANCELLED.into());
            }
            if self.stopping.load(Ordering::Acquire) {
                return Err(STOPPED.into());
            }
            match self.reply.recv_timeout(POLL) {
                Ok(result) => {
                    if self.cancel.load(Ordering::Acquire) {
                        return Err(CANCELLED.into());
                    }
                    return result;
                }
                Err(RecvTimeoutError::Disconnected) => return Err(STOPPED.into()),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Skips this job when queued. A blocking HTTP exchange already in flight
    /// cannot be interrupted, but its eventual text is discarded.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl PendingTranscription for RemotePending {
    fn wait(self: Box<Self>) -> Result<Transcribed, String> {
        (*self).wait()
    }
}

impl Drop for RemotePending {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::RemoteModel;
    use crate::transcription::engine::Source;

    fn request(marker: f32) -> RemoteRequest {
        RemoteRequest::new(
            RemoteModel {
                provider_key: "opencode".into(),
                provider_name: "opencode".into(),
                model_id: "fixture".into(),
                name: "Fixture".into(),
                api: crate::console::RemoteModelApi::Chat,
                image_input: false,
                variants: Vec::new(),
                cost: None,
            },
            vec![marker],
        )
    }

    fn answer(request: &RemoteRequest) -> Transcribed {
        Transcribed {
            model: None,
            text: request.samples[0].to_string(),
            ocr_prompt: None,
            source: Source::Offline,
            finish_ms: 0,
            language: None,
        }
    }

    #[test]
    fn serial_worker_is_bounded_and_preserves_order() {
        let (started, first_started) = mpsc::channel();
        let (release_sender, released) = mpsc::channel();
        let release = Arc::new(std::sync::Mutex::new(released));
        let mut worker = RemoteWorker::start_runner(move |request, _cancel| {
            if request.samples[0] == 1.0 {
                let _ = started.send(());
                release.lock().unwrap().recv().unwrap();
            }
            Ok(answer(&request))
        })
        .unwrap();

        let first = worker.submit(request(1.0)).unwrap();
        first_started.recv_timeout(Duration::from_secs(1)).unwrap();
        let second = worker.submit(request(2.0)).unwrap();
        let third = worker.submit(request(3.0)).unwrap();
        assert!(worker.submit(request(4.0)).is_err());
        release_sender.send(()).unwrap();
        assert_eq!(first.wait().unwrap().text, "1");
        assert_eq!(second.wait().unwrap().text, "2");
        assert_eq!(third.wait().unwrap().text, "3");
        worker.shutdown();
    }

    #[test]
    fn a_panicking_worker_fails_waiters_instead_of_hanging_them() {
        let mut worker = RemoteWorker::start_runner(|_, _| panic!("fixture worker panic")).unwrap();
        let first = worker.submit(request(1.0)).unwrap();
        // One brand, never "Remote transcription: remote transcription …".
        assert_eq!(first.wait().unwrap_err(), remote::failure(STOPPED));
        worker.shutdown();
        assert!(worker.submit(request(2.0)).is_err());
    }
}
