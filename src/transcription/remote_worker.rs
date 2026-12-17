//! A bounded, serial owner for remote transcription work.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::console::Console;
use crate::transcription::PendingTranscription;
use crate::transcription::engine::Transcribed;

use super::remote::{self, RemoteRequest};

/// Two waiting jobs plus the one the worker has taken. Submission never waits
/// for space, so the audio-capture path can reject excess work immediately.
const QUEUE_CAPACITY: usize = 2;
/// One job's queue time plus its exchange. The HTTP call itself is bounded by
/// the remote request timeout.
const DEADLINE: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(100);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);
const CANCELLED: &str = "remote transcription was cancelled";
const STOPPED: &str = "remote transcription worker stopped";

struct Job {
    request: Option<RemoteRequest>,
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
    deadline: Duration,
}

impl RemoteWorker {
    pub fn start(console: Console) -> Result<Self, String> {
        Self::start_runner(
            move |request| remote::transcribe(&console, request),
            DEADLINE,
        )
    }

    fn start_runner(
        run: impl Fn(RemoteRequest) -> Result<Transcribed, String> + Send + 'static,
        deadline: Duration,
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
            deadline,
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
                submitted: Instant::now(),
                deadline: self.deadline,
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
        // running them; an in-flight blocking HTTPS call remains bounded by
        // the remote request's own timeout.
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
    run: impl Fn(RemoteRequest) -> Result<Transcribed, String>,
    stopping: Arc<AtomicBool>,
) {
    // Runs on a normal exit and while a job unwinds the worker: waiters fail
    // with "worker stopped" instead of waiting out a deadline.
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
        let result = run(request);
        if job.cancel.load(Ordering::Acquire) {
            job.finish(Err(CANCELLED.into()));
        } else {
            job.finish(result);
        }
    }
}

/// A remote result in flight. One deadline covers waiting in the queue and
/// the exchange itself.
pub struct RemotePending {
    reply: Receiver<Result<Transcribed, String>>,
    cancel: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
    submitted: Instant,
    deadline: Duration,
}

impl RemotePending {
    pub fn wait(self) -> Result<Transcribed, String> {
        self.wait_inner().map_err(remote::failure)
    }

    fn wait_inner(self) -> Result<Transcribed, String> {
        let deadline = self.submitted + self.deadline;
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(CANCELLED.into());
            }
            if self.stopping.load(Ordering::Acquire) {
                return Err(STOPPED.into());
            }
            if Instant::now() >= deadline {
                self.cancel.store(true, Ordering::Release);
                return Err("remote transcription timed out".into());
            }
            let timeout = deadline.saturating_duration_since(Instant::now()).min(POLL);
            match self.reply.recv_timeout(timeout) {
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
                model_id: "fixture".into(),
                name: "Fixture".into(),
                api: crate::console::RemoteModelApi::Chat,
                image_input: false,
                variants: Vec::new(),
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
        let mut worker = RemoteWorker::start_runner(
            move |request| {
                if request.samples[0] == 1.0 {
                    let _ = started.send(());
                    release.lock().unwrap().recv().unwrap();
                }
                Ok(answer(&request))
            },
            Duration::from_secs(5),
        )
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
    fn a_cancelled_queued_job_never_runs() {
        let (started, first_started) = mpsc::channel();
        let (release_sender, released) = mpsc::channel();
        let release = Arc::new(std::sync::Mutex::new(released));
        let (ran, second_ran) = mpsc::channel();
        let mut worker = RemoteWorker::start_runner(
            move |request| {
                if request.samples[0] == 1.0 {
                    let _ = started.send(());
                    release.lock().unwrap().recv().unwrap();
                } else {
                    let _ = ran.send(());
                }
                Ok(answer(&request))
            },
            Duration::from_secs(5),
        )
        .unwrap();
        let first = worker.submit(request(1.0)).unwrap();
        first_started.recv_timeout(Duration::from_secs(1)).unwrap();
        let second = worker.submit(request(2.0)).unwrap();
        second.cancel();
        release_sender.send(()).unwrap();
        assert_eq!(first.wait().unwrap().text, "1");
        assert_eq!(second.wait().unwrap_err(), remote::failure(CANCELLED));
        assert!(second_ran.try_recv().is_err());
        worker.shutdown();
    }

    #[test]
    fn a_timed_out_job_returns_and_the_worker_keeps_serving() {
        let (release_sender, released) = mpsc::channel();
        let release = Arc::new(std::sync::Mutex::new(released));
        let mut worker = RemoteWorker::start_runner(
            move |request| {
                if request.samples[0] == 1.0 {
                    release.lock().unwrap().recv().unwrap();
                }
                Ok(answer(&request))
            },
            Duration::from_millis(500),
        )
        .unwrap();
        let first = worker.submit(request(1.0)).unwrap();
        assert_eq!(
            first.wait().unwrap_err(),
            "Remote transcription: remote transcription timed out"
        );
        release_sender.send(()).unwrap();
        let second = worker.submit(request(2.0)).unwrap();
        assert_eq!(second.wait().unwrap().text, "2");
        worker.shutdown();
    }

    #[test]
    fn a_panicking_worker_fails_waiters_instead_of_hanging_them() {
        let mut worker =
            RemoteWorker::start_runner(|_| panic!("fixture worker panic"), Duration::from_secs(30))
                .unwrap();
        let first = worker.submit(request(1.0)).unwrap();
        assert_eq!(
            first.wait().unwrap_err(),
            "Remote transcription: remote transcription worker stopped"
        );
        worker.shutdown();
        assert!(worker.submit(request(2.0)).is_err());
    }
}
