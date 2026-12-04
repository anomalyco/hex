//! The warm tagger: one loaded model on one thread, shared by every
//! dictation.
//!
//! The model loads once, the first time a dictation wants it, and stays
//! loaded while Labs › Clean up what I say is on. It lives on a thread of
//! its own, so a dictation only ever waits for an answer until its deadline:
//! a load or a run that takes longer finishes behind it, the dictation
//! pastes as heard, and the model is ready for the next one. Turning the lab
//! off ends the thread, which frees the model, and Labs › Free memory when
//! idle frees it after the same quiet time as the speech model.
//!
//! On macOS the model is Core ML's, restricted to the CPU
//! (`cleanup_tagger.swift`); Linux and Windows use ONNX on the same worker.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::stage::Skip;

/// What the tagger's thread needs of a model: Core ML in the app, a stub in
/// tests.
pub(super) trait Runtime: Clone + Send + 'static {
    type Model;
    /// What one run reads.
    type Input: Send + 'static;
    /// What one run answers.
    type Output: Send + 'static;

    /// Loads the model, or says why there is none to load.
    fn load(&self) -> Result<Self::Model, Skip>;

    /// Runtimes check the request's deadline between windows.
    fn run_before(
        model: &Self::Model,
        input: &Self::Input,
        deadline: Instant,
    ) -> Result<Self::Output, String>;

    /// How long a loaded model may sit unused before it is freed, when it
    /// may not stay loaded for good.
    fn idle(&self) -> Option<Duration>;
}

/// A dictation's inputs, waiting for their answers.
struct Request<R: Runtime> {
    inputs: Vec<R::Input>,
    /// When the dictation asked, so a late answer logs its real time.
    asked: Instant,
    deadline: Instant,
    reply: mpsc::Sender<Result<Vec<R::Output>, Skip>>,
}

/// The running thread: its inbox (a None job loads the model only) and
/// whether its model is loaded.
struct Thread<R: Runtime> {
    jobs: mpsc::Sender<Option<Request<R>>>,
    loaded: Arc<AtomicBool>,
}

/// The one model and the thread it lives on.
pub(super) struct Tagger<R: Runtime> {
    runtime: R,
    thread: Mutex<Option<Thread<R>>>,
}

impl<R: Runtime> Tagger<R> {
    pub(super) const fn new(runtime: R) -> Self {
        Self {
            runtime,
            thread: Mutex::new(None),
        }
    }

    /// Whether the model is loaded and warm, so an answer takes a run and
    /// not a load.
    pub(super) fn loaded(&self) -> bool {
        self.thread
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .is_some_and(|thread| thread.loaded.load(Ordering::Acquire))
    }

    /// The model's answer for each input, in order, or why there is none
    /// by `deadline`.
    pub(super) fn score(
        &self,
        inputs: Vec<R::Input>,
        deadline: Instant,
    ) -> Result<Vec<R::Output>, Skip> {
        let (reply, answer) = mpsc::channel();
        self.send(Some(Request {
            inputs,
            asked: Instant::now(),
            deadline,
            reply,
        }))?;
        match answer.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(scores) => scores,
            Err(RecvTimeoutError::Timeout) => Err(Skip::Late),
            // The thread drops a request it reaches after its deadline.
            Err(RecvTimeoutError::Disconnected) if Instant::now() >= deadline => Err(Skip::Late),
            Err(RecvTimeoutError::Disconnected) => {
                Err(Skip::Failed("the cleanup model stopped".into()))
            }
        }
    }

    /// Loads the model in the background, so the next dictation finds it
    /// loaded.
    pub(super) fn warm(&self) {
        let _ = self.send(None);
    }

    /// Ends the thread once it finishes what it is doing, which frees the
    /// model. The next request starts a new one.
    pub(super) fn release(&self) {
        self.thread
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
    }

    fn send(&self, job: Option<Request<R>>) -> Result<(), Skip> {
        let mut thread = self
            .thread
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let job = match thread.as_ref() {
            Some(running) => match running.jobs.send(job) {
                Ok(()) => return Ok(()),
                // The thread is gone: start another.
                Err(mpsc::SendError(job)) => job,
            },
            None => job,
        };
        let (jobs, inbox) = mpsc::channel();
        let loaded = Arc::new(AtomicBool::new(false));
        let runtime = self.runtime.clone();
        let marks = loaded.clone();
        std::thread::Builder::new()
            .name("hex-cleanup-tagger".into())
            .spawn(move || serve(&runtime, &inbox, &marks))
            .map_err(|error| Skip::Failed(format!("the cleanup model could not start: {error}")))?;
        let sent = jobs.send(job);
        *thread = Some(Thread { jobs, loaded });
        sent.map_err(|_| Skip::Failed("the cleanup model stopped".into()))
    }
}

/// The tagger's thread: loads the model for the first job that needs it and
/// answers each request in turn, until its tagger is released. A model left
/// idle too long is freed, and the next job loads it again.
fn serve<R: Runtime>(runtime: &R, inbox: &mpsc::Receiver<Option<Request<R>>>, loaded: &AtomicBool) {
    let mut model = None;
    let mut failed: Option<(Instant, Skip)> = None;
    loop {
        let job = match runtime.idle().filter(|_| model.is_some()) {
            Some(idle) => match inbox.recv_timeout(idle) {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => {
                    loaded.store(false, Ordering::Release);
                    model = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match inbox.recv() {
                Ok(job) => job,
                Err(mpsc::RecvError) => return,
            },
        };
        if model.is_none() {
            if let Some((at, skip)) = &failed
                && job.is_some()
                && at.elapsed() < Duration::from_secs(2)
            {
                if let Some(request) = job {
                    let _ = request.reply.send(Err(skip.clone()));
                }
                continue;
            }
            match runtime.load() {
                Ok(ready) => {
                    failed = None;
                    model = Some(ready);
                    loaded.store(true, Ordering::Release);
                }
                Err(skip) => {
                    failed = Some((Instant::now(), skip.clone()));
                    if let Some(request) = job {
                        let _ = request.reply.send(Err(skip));
                    }
                    continue;
                }
            }
        }
        let (Some(model), Some(request)) = (&model, job) else {
            continue;
        };
        // Its dictation has pasted as heard: nothing reads this answer.
        if Instant::now() >= request.deadline {
            tracing::info!(
                waited_ms = request.asked.elapsed().as_millis() as u64,
                "the cleanup model reached a dictation after its deadline"
            );
            continue;
        }
        let ran = Instant::now();
        let mut aborted_late = false;
        let scores = request
            .inputs
            .iter()
            .enumerate()
            .map_while(|(index, input)| {
                if index > 0 && Instant::now() >= request.deadline {
                    aborted_late = true;
                    return None;
                }
                Some(R::run_before(model, input, request.deadline))
            })
            .collect::<Result<Vec<_>, _>>();
        if aborted_late || request.reply.send(scores.map_err(Skip::Failed)).is_err() {
            // The dictation stopped waiting: log what the late answer
            // really took, so a slow model shows as slow and not as capped.
            tracing::info!(
                latency_ms = request.asked.elapsed().as_millis() as u64,
                run_ms = ran.elapsed().as_millis() as u64,
                inputs = request.inputs.len(),
                "the cleanup model answered after its dictation pasted"
            );
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) use core_ml::{Loaded, compile, load, take_error};

/// Core ML on the CPU, behind the C bridge in `cleanup_tagger.swift`.
#[cfg(target_os = "macos")]
mod core_ml {
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::path::Path;
    use std::ptr::{self, NonNull};

    unsafe extern "C" {
        fn hex_cleanup_tagger_compile(
            package: *const c_char,
            compiled: *const c_char,
            error: *mut *mut c_char,
        ) -> bool;
        fn hex_cleanup_tagger_load(compiled: *const c_char, error: *mut *mut c_char)
        -> *mut c_void;
        fn hex_cleanup_tagger_release(tagger: *mut c_void);
        fn hex_cleanup_tagger_free_string(string: *mut c_char);
    }

    /// One loaded Core ML model, freed when dropped.
    pub(in crate::dictation::cleanup) struct Loaded(NonNull<c_void>);

    // SAFETY: The model is only ever run and freed by the thread that holds
    // it, one call at a time, and Core ML models are not tied to the thread
    // that loaded them.
    unsafe impl Send for Loaded {}

    impl Loaded {
        /// The bridge's handle, for a call that borrows the model.
        pub(in crate::dictation::cleanup) fn as_ptr(&self) -> *mut c_void {
            self.0.as_ptr()
        }
    }

    impl Drop for Loaded {
        fn drop(&mut self) {
            // SAFETY: The pointer came from `hex_cleanup_tagger_load` and is
            // given back exactly once.
            unsafe { hex_cleanup_tagger_release(self.0.as_ptr()) };
        }
    }

    /// Loads the compiled model at `compiled`, restricted to the CPU.
    pub(in crate::dictation::cleanup) fn load(compiled: &Path) -> Result<Loaded, String> {
        let path = c_path(compiled)?;
        let mut error = ptr::null_mut();
        // SAFETY: The path outlives the call and the bridge writes only
        // `error`.
        let loaded = unsafe { hex_cleanup_tagger_load(path.as_ptr(), &mut error) };
        NonNull::new(loaded)
            .map(Loaded)
            .ok_or_else(|| take_error(error))
    }

    /// Compiles the package at `package` into a compiled model at
    /// `compiled`, which must not exist.
    pub(in crate::dictation::cleanup) fn compile(
        package: &Path,
        compiled: &Path,
    ) -> Result<(), String> {
        let (package, compiled) = (c_path(package)?, c_path(compiled)?);
        let mut error = ptr::null_mut();
        // SAFETY: Both paths outlive the call and the bridge writes only
        // `error`.
        let done =
            unsafe { hex_cleanup_tagger_compile(package.as_ptr(), compiled.as_ptr(), &mut error) };
        if done { Ok(()) } else { Err(take_error(error)) }
    }

    fn c_path(path: &Path) -> Result<CString, String> {
        let path = path
            .to_str()
            .ok_or("the cleanup model's path is not valid UTF-8")?;
        CString::new(path).map_err(|error| error.to_string())
    }

    /// The bridge's error message, given back to it.
    pub(in crate::dictation::cleanup) fn take_error(error: *mut c_char) -> String {
        if error.is_null() {
            return "the cleanup model failed".into();
        }
        // SAFETY: The bridge returns NUL-terminated strings from `strdup`.
        let message = unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: Ownership returns to the bridge allocator exactly once.
        unsafe { hex_cleanup_tagger_free_string(error) };
        message
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    /// A model that answers each token's id as its logit.
    #[derive(Clone, Default)]
    struct Stub {
        loads: Arc<AtomicUsize>,
        frees: Arc<AtomicUsize>,
        runs: Arc<AtomicUsize>,
        missing: Arc<AtomicBool>,
        load_time: Duration,
        run_time: Duration,
        fails: bool,
        idle: Option<Duration>,
    }

    struct StubModel {
        frees: Arc<AtomicUsize>,
        runs: Arc<AtomicUsize>,
        run_time: Duration,
        fails: bool,
    }

    impl Drop for StubModel {
        fn drop(&mut self) {
            self.frees.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Runtime for Stub {
        type Model = StubModel;
        type Input = Vec<i32>;
        type Output = Vec<f32>;

        fn load(&self) -> Result<StubModel, Skip> {
            if self.missing.load(Ordering::SeqCst) {
                self.loads.fetch_add(1, Ordering::SeqCst);
                return Err(Skip::ModelMissing);
            }
            std::thread::sleep(self.load_time);
            self.loads.fetch_add(1, Ordering::SeqCst);
            Ok(StubModel {
                frees: self.frees.clone(),
                runs: self.runs.clone(),
                run_time: self.run_time,
                fails: self.fails,
            })
        }

        fn run_before(
            model: &StubModel,
            chunk: &Vec<i32>,
            _deadline: Instant,
        ) -> Result<Vec<f32>, String> {
            if model.fails {
                return Err("Core ML could not run the model".into());
            }
            if !model.run_time.is_zero() {
                std::thread::sleep(model.run_time);
            }
            model.runs.fetch_add(1, Ordering::SeqCst);
            Ok(chunk.iter().map(|&id| id as f32).collect())
        }

        fn idle(&self) -> Option<Duration> {
            self.idle
        }
    }

    fn chunks(text: &str) -> Vec<Vec<i32>> {
        let ids: Vec<_> = text
            .split_whitespace()
            .enumerate()
            .map(|(i, _)| i as i32)
            .collect();
        ids.chunks(126).map(<[i32]>::to_vec).collect()
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(30)
    }

    /// Waits for `count` to reach `wanted`, which another thread makes
    /// happen.
    fn eventually(count: &AtomicUsize, wanted: usize) {
        let give_up = Instant::now() + Duration::from_secs(30);
        while count.load(Ordering::SeqCst) != wanted {
            assert!(Instant::now() < give_up, "never reached {wanted}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn one_model_is_loaded_once_and_answers_every_chunk() {
        let stub = Stub::default();
        let tagger = Tagger::new(stub.clone());
        let first = tagger.score(chunks("um hello there"), soon()).unwrap();
        assert_eq!(first, [[0.0, 1.0, 2.0]]);
        let long = vec!["word"; 300].join(" ");
        let second = tagger.score(chunks(&long), soon()).unwrap();
        assert_eq!(
            second.iter().map(Vec::len).collect::<Vec<_>>(),
            [126, 126, 48]
        );
        assert_eq!(stub.loads.load(Ordering::SeqCst), 1);
        assert_eq!(stub.frees.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn turning_the_lab_off_frees_the_model_and_on_loads_it_again() {
        let stub = Stub::default();
        let tagger = Tagger::new(stub.clone());
        tagger.release();
        assert_eq!(stub.loads.load(Ordering::SeqCst), 0);
        tagger.warm();
        eventually(&stub.loads, 1);
        tagger.release();
        eventually(&stub.frees, 1);
        tagger.score(chunks("hello"), soon()).unwrap();
        assert_eq!(stub.loads.load(Ordering::SeqCst), 2);
        tagger.release();
        eventually(&stub.frees, 2);
    }

    #[test]
    fn a_tagger_says_whether_its_model_is_loaded() {
        let stub = Stub::default();
        let tagger = Tagger::new(stub.clone());
        assert!(!tagger.loaded());
        tagger.warm();
        let give_up = Instant::now() + Duration::from_secs(30);
        while !tagger.loaded() {
            assert!(Instant::now() < give_up, "never loaded");
            std::thread::sleep(Duration::from_millis(1));
        }
        tagger.release();
        assert!(!tagger.loaded());
    }

    #[test]
    fn a_model_left_idle_is_freed_and_loads_again_when_wanted() {
        let stub = Stub {
            idle: Some(Duration::from_millis(20)),
            ..Default::default()
        };
        let tagger = Tagger::new(stub.clone());
        tagger.score(chunks("um hello"), soon()).unwrap();
        assert_eq!(stub.loads.load(Ordering::SeqCst), 1);
        eventually(&stub.frees, 1);
        tagger.score(chunks("um hello"), soon()).unwrap();
        assert_eq!(stub.loads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_model_that_is_not_installed_or_cannot_run_says_so() {
        let stub = Stub {
            missing: Arc::new(AtomicBool::new(true)),
            ..Default::default()
        };
        let missing = Tagger::new(stub.clone());
        assert_eq!(
            missing.score(chunks("um hello"), soon()),
            Err(Skip::ModelMissing)
        );
        // A repeated request receives the cached failure without another load.
        assert_eq!(
            missing.score(chunks("um hello"), soon()),
            Err(Skip::ModelMissing)
        );

        assert_eq!(stub.loads.load(Ordering::SeqCst), 1);
        stub.missing.store(false, Ordering::SeqCst);
        missing.warm();
        assert!(missing.score(chunks("now installed"), soon()).is_ok());
        assert_eq!(stub.loads.load(Ordering::SeqCst), 2);

        let failing = Tagger::new(Stub {
            fails: true,
            ..Default::default()
        });
        assert_eq!(
            failing.score(chunks("um hello"), soon()),
            Err(Skip::Failed("Core ML could not run the model".into()))
        );
    }

    #[test]
    fn a_late_answer_is_given_up_on_and_the_load_still_finishes() {
        let stub = Stub {
            load_time: Duration::from_millis(300),
            ..Default::default()
        };
        let tagger = Tagger::new(stub.clone());
        let started = Instant::now();
        let late = tagger.score(chunks("um hello"), started + Duration::from_millis(20));
        assert_eq!(late, Err(Skip::Late));
        assert!(started.elapsed() < Duration::from_millis(250));
        // The load finished behind the dictation: the next one is answered.
        eventually(&stub.loads, 1);
        assert!(tagger.score(chunks("um hello"), soon()).is_ok());
        assert_eq!(stub.loads.load(Ordering::SeqCst), 1);

        // A deadline already passed never waits.
        assert_eq!(
            tagger.score(chunks("um hello"), Instant::now()),
            Err(Skip::Late)
        );

        // A multi-chunk request that misses its deadline after chunk 0 skips remaining chunks.
        let slow = Stub {
            run_time: Duration::from_millis(120),
            ..Default::default()
        };
        let slow_tagger = Tagger::new(slow.clone());
        slow_tagger.warm();
        eventually(&slow.loads, 1);
        let many = vec!["word"; 300].join(" ");
        assert_eq!(
            slow_tagger.score(chunks(&many), Instant::now() + Duration::from_millis(60)),
            Err(Skip::Late)
        );
        assert!(slow_tagger.score(chunks("um hello"), soon()).is_ok());
        assert_eq!(slow.runs.load(Ordering::SeqCst), 2);
    }
}
