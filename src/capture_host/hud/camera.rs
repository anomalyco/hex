//! Live HUD camera worker wiring.
//!
//! The listener only spawns a small owner thread on the first explicit camera
//! request and sends it non-blocking commands. The owner thread lazily spawns
//! `scrawl_capture::capture::hud_camera::CameraWorker`, serializes its blocking
//! worker calls off-listener, publishes the latest memory-only preview frame,
//! maps permission/disconnect/worker failures to static localized keys, and
//! finalizes/cancels the one private `camera.mov` source.

mod thread;
mod validation;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{Builder, JoinHandle, sleep};
use std::time::{Duration, Instant};

use scrawl_capture::capture::hud_camera::{
    CAMERA_DEFAULT, CAMERA_NONE, CameraError, CameraErrorCode, CameraPreviewFrame,
    CameraStateEvent, CameraTrack as WorkerCameraTrack,
};
#[cfg(not(test))]
use scrawl_capture::capture::hud_camera::{CameraAbortHandle, CameraWorker};
use scrawl_capture::hud_fx::CameraTrack as MetaTrack;

use thread::run_camera;
use validation::validate_camera_track;

use super::HudFailure;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAck, HudAckBody, HudError, HudInputChannel, HudStatus,
};

const COMMAND_QUEUE: usize = 32;
const FINISH_WAIT: Duration = Duration::from_secs(35);
const CANCEL_JOIN: Duration = Duration::from_secs(6);
const THREAD_JOIN: Duration = Duration::from_secs(2);
const DISCARD_WAIT: Duration = Duration::from_secs(5);

fn err_camera_unavailable() -> HudError {
    HudError::new("camera_unavailable", "The camera is not available")
}

fn err_camera_failed() -> HudError {
    HudError::new("camera_failed", "Camera unavailable")
}

fn err_camera_denied() -> HudError {
    HudError::new("camera_access_denied", "Camera access denied")
}

fn err_camera_busy() -> HudError {
    HudError::new("camera_busy", "The recording input is busy")
}

fn err_timeout() -> HudError {
    HudError::new("camera_timeout", "Camera unavailable")
}

fn map_camera_error(code: CameraErrorCode) -> HudError {
    match code {
        CameraErrorCode::PermissionDenied
        | CameraErrorCode::PermissionRestricted
        | CameraErrorCode::PermissionUnknown
        | CameraErrorCode::NotAuthorized => err_camera_denied(),
        CameraErrorCode::NoCamera | CameraErrorCode::DeviceUnavailable => err_camera_unavailable(),
        CameraErrorCode::Timeout => err_timeout(),
        _ => err_camera_failed(),
    }
}

use scrawl_capture::capture::hud_camera::enable_error_keeps_helper as camera_error_is_safe;

/// Terminal camera result handed from the owner thread to finish validation.
pub(super) enum CameraFinishOutcome {
    Track(Option<WorkerCameraTrack>),
    WriterFailed,
    Failed,
}

fn camera_finish_failure() -> HudFailure {
    HudFailure {
        code: "hud_camera_finish_failed",
        message: "could not finish the recording camera",
    }
}

/// Whether a saved/session camera setting selects an actual camera (not
/// `none`/empty). A disabled camera tile still carries the saved stable id.
pub(super) fn camera_selected(setting: &str) -> bool {
    let setting = setting.trim();
    !setting.is_empty() && !setting.eq_ignore_ascii_case(CAMERA_NONE)
}

/// The explicit enable choice for a take: a stable device id is used exactly;
/// an unset/`none` setting resolves to the system default only when the user
/// explicitly turns the camera on during the take.
pub(super) fn camera_enable_choice(setting: &str) -> String {
    let setting = setting.trim();
    if setting.is_empty()
        || setting.eq_ignore_ascii_case(CAMERA_NONE)
        || setting.eq_ignore_ascii_case(CAMERA_DEFAULT)
    {
        CAMERA_DEFAULT.to_owned()
    } else {
        setting.to_owned()
    }
}

/// Bridge I/O used by the camera owner thread, split out so lifecycle tests
/// can drive fakes without the global HUD transport.
pub(super) trait CameraOutput: Send + Sync {
    fn ack(&self, ack: HudAck);
    fn notice(&self, status: HudStatus);
    fn preview(&self, session_id: u64, generation: u64, frame: Option<CameraPreviewFrame>);
}

struct BridgeCameraOutput;

impl CameraOutput for BridgeCameraOutput {
    fn ack(&self, ack: HudAck) {
        crate::screenshots::hud::ack(ack);
    }

    fn notice(&self, status: HudStatus) {
        let _ = crate::screenshots::hud::notices().try_send(status);
    }

    fn preview(&self, session_id: u64, generation: u64, frame: Option<CameraPreviewFrame>) {
        crate::screenshots::hud::publish_camera_frame(session_id, generation, frame);
    }
}

pub(super) trait CameraBackend: Send {
    fn begin(&mut self, out: &Path) -> Result<(), CameraError>;
    fn enable(&mut self, device: &str) -> Result<(), CameraError>;
    fn disable(&mut self) -> Result<(), CameraError>;
    fn finish(self: Box<Self>) -> Result<WorkerCameraTrack, CameraError>;
    fn cancel(self: Box<Self>);
    fn latest_frame(&self) -> Option<CameraPreviewFrame>;
    fn try_recv_state(&mut self) -> Option<CameraStateEvent>;
}

pub(super) trait CameraAbort: Send + Sync {
    fn abort(&self);
}

#[cfg(not(test))]
struct RealCamera {
    worker: Option<CameraWorker>,
}

#[cfg(not(test))]
impl RealCamera {
    fn worker(&mut self) -> Result<&mut CameraWorker, CameraError> {
        self.worker
            .as_mut()
            .ok_or_else(|| CameraError::new(CameraErrorCode::Stopped))
    }
}

#[cfg(not(test))]
impl CameraBackend for RealCamera {
    fn begin(&mut self, out: &Path) -> Result<(), CameraError> {
        self.worker()?.begin(out)
    }

    fn enable(&mut self, device: &str) -> Result<(), CameraError> {
        self.worker()?.enable(device).map(|_| ())
    }

    fn disable(&mut self) -> Result<(), CameraError> {
        self.worker()?.disable().map(|_| ())
    }

    fn finish(self: Box<Self>) -> Result<WorkerCameraTrack, CameraError> {
        let RealCamera { worker } = *self;
        worker
            .ok_or_else(|| CameraError::new(CameraErrorCode::Stopped))?
            .finish()
    }

    fn cancel(self: Box<Self>) {
        let RealCamera { worker } = *self;
        if let Some(worker) = worker {
            worker.cancel();
        }
    }

    fn latest_frame(&self) -> Option<CameraPreviewFrame> {
        self.worker.as_ref().and_then(CameraWorker::latest_frame)
    }

    fn try_recv_state(&mut self) -> Option<CameraStateEvent> {
        self.worker.as_mut().and_then(CameraWorker::try_recv_state)
    }
}

/// Aborts a camera worker stuck in the system permission prompt via the
/// worker's non-blocking abort handle (the worker itself reaps the helper).
#[cfg(not(test))]
struct WorkerAbort(CameraAbortHandle);

#[cfg(not(test))]
impl CameraAbort for WorkerAbort {
    fn abort(&self) {
        self.0.abort();
    }
}

pub(super) type CameraFactory = Arc<
    dyn Fn() -> Result<(Box<dyn CameraBackend>, Arc<dyn CameraAbort>), CameraError> + Send + Sync,
>;

#[cfg(test)]
type TestCameraSetup = (CameraFactory, Arc<dyn CameraOutput>);

#[cfg(test)]
thread_local! {
    static TEST_CAMERA: std::cell::RefCell<Option<TestCameraSetup>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(super) struct TestCameraGuard;

#[cfg(test)]
impl Drop for TestCameraGuard {
    fn drop(&mut self) {
        TEST_CAMERA.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn install_test_camera(
    factory: CameraFactory,
    output: Arc<dyn CameraOutput>,
) -> TestCameraGuard {
    TEST_CAMERA.with(|slot| {
        *slot.borrow_mut() = Some((factory, output));
    });
    TestCameraGuard
}

fn default_camera_io() -> (CameraFactory, Arc<dyn CameraOutput>) {
    #[cfg(test)]
    {
        let setup = TEST_CAMERA.with(|slot| slot.borrow().clone());
        if let Some((factory, output)) = setup {
            return (factory, output);
        }
        // Unit tests must never spawn a real helper or touch real devices.
        let factory: CameraFactory = Arc::new(|| {
            Err::<(Box<dyn CameraBackend>, Arc<dyn CameraAbort>), CameraError>(CameraError::new(
                CameraErrorCode::HelperUnavailable,
            ))
        });
        let output: Arc<dyn CameraOutput> = Arc::new(BridgeCameraOutput);
        return (factory, output);
    }
    #[cfg(not(test))]
    {
        let factory: CameraFactory = Arc::new(|| {
            let worker = CameraWorker::start()?;
            let abort: Arc<dyn CameraAbort> = Arc::new(WorkerAbort(worker.abort_handle()));
            let backend: Box<dyn CameraBackend> = Box::new(RealCamera {
                worker: Some(worker),
            });
            Ok((backend, abort))
        });
        (factory, Arc::new(BridgeCameraOutput))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AckContext {
    pub(crate) cmd_id: u64,
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
}

/// Listener-side handle for one take's camera. No thread, helper, or file is
/// created until the take explicitly enables the camera.
pub(crate) struct HudCamera {
    inner: Option<HudCameraInner>,
    session_id: u64,
    generation: u64,
    bundle: PathBuf,
    device: String,
    factory: CameraFactory,
    output: Arc<dyn CameraOutput>,
}

struct HudCameraInner {
    commands: SyncSender<CameraCommand>,
    thread: Option<JoinHandle<()>>,
}

impl HudCamera {
    pub(crate) fn new(
        session_id: u64,
        generation: u64,
        bundle: PathBuf,
        camera_setting: &str,
    ) -> Self {
        let (factory, output) = default_camera_io();
        Self {
            inner: None,
            session_id,
            generation,
            bundle,
            device: camera_enable_choice(camera_setting),
            factory,
            output,
        }
    }

    fn ensure_inner(&mut self) -> Result<(), HudError> {
        if self.inner.is_some() {
            return Ok(());
        }
        let (commands, receiver) = mpsc::sync_channel(COMMAND_QUEUE);
        let config = CameraConfig {
            session_id: self.session_id,
            generation: self.generation,
            camera_path: self.bundle.join("camera.mov"),
            device: self.device.clone(),
            factory: Arc::clone(&self.factory),
            output: Arc::clone(&self.output),
        };
        let thread = Builder::new()
            .name("hex-hud-camera".into())
            .spawn(move || run_camera(config, receiver))
            .map_err(|_| err_camera_failed())?;
        self.inner = Some(HudCameraInner {
            commands,
            thread: Some(thread),
        });
        Ok(())
    }

    /// Starts the explicit camera selection carried by Start (`camera_on`).
    /// Runs asynchronously so a permission prompt never delays Start.
    pub(crate) fn start_initial(&mut self) {
        if let Err(error) = self.ensure_inner() {
            self.notice_input(false, Some(error));
            return;
        }
        let Some(inner) = self.inner.as_ref() else {
            return;
        };
        if inner
            .commands
            .try_send(CameraCommand::Enable {
                reply: None,
                initial: true,
            })
            .is_err()
        {
            tracing::warn!(
                code = "hud_camera_start_unavailable",
                "could not request recording HUD camera"
            );
            self.notice_input(false, Some(err_camera_failed()));
        }
    }

    /// Queues an explicit live camera toggle. The terminal ack always arrives
    /// later through the bridge (or immediately for the never-started off
    /// case); the listener never waits on a worker call.
    pub(crate) fn set_input(&mut self, ids: AckContext, on: bool) {
        if !on && self.inner.is_none() {
            self.ack_ok(ids, false);
            return;
        }
        if let Err(error) = self.ensure_inner() {
            self.ack_err(ids, error);
            return;
        }
        let Some(inner) = self.inner.as_ref() else {
            self.ack_err(ids, err_camera_failed());
            return;
        };
        let command = if on {
            CameraCommand::Enable {
                reply: Some(ids),
                initial: false,
            }
        } else {
            CameraCommand::Disable { reply: ids }
        };
        match inner.commands.try_send(command) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                tracing::warn!(code = "hud_camera_busy", "recording HUD camera is busy");
                self.ack_err(ids, err_camera_busy());
            }
            Err(TrySendError::Disconnected(_)) => {
                tracing::warn!(
                    code = "hud_camera_stopped",
                    "recording HUD camera worker stopped"
                );
                self.ack_err(ids, err_camera_failed());
            }
        }
    }

    /// Stops and finalizes the camera at the take's exact stop instant. The
    /// owner thread is asked off-listener; finalization waits happen later on
    /// the capture-finish thread.
    pub(crate) fn stop_finish(&mut self, stop_ns: u64) -> CameraStop {
        let bundle = self.bundle.clone();
        let Some(inner) = self.inner.take() else {
            return ready_stop(bundle, stop_ns, Ok(None));
        };
        let (reply, result) = mpsc::sync_channel(1);
        let command = CameraCommand::Finish { stop_ns, reply };
        let pending = match inner.commands.try_send(command) {
            Ok(()) => None,
            Err(TrySendError::Full(command) | TrySendError::Disconnected(command)) => Some(command),
        };
        CameraStop {
            inner: Some(CameraStopInner {
                commands: Some(inner.commands),
                pending,
                result: Some(result),
                thread: inner.thread,
            }),
            bundle,
            stop_ns,
        }
    }

    /// Cancels/discards the take's camera source and helper.
    pub(crate) fn stop_cancel(&mut self) -> CameraCancel {
        let bundle = self.bundle.clone();
        let Some(inner) = self.inner.take() else {
            return CameraCancel {
                inner: None,
                bundle,
            };
        };
        let command = CameraCommand::Cancel;
        let pending = match inner.commands.try_send(command) {
            Ok(()) => None,
            Err(TrySendError::Full(command) | TrySendError::Disconnected(command)) => Some(command),
        };
        CameraCancel {
            inner: Some(CameraCancelInner {
                commands: Some(inner.commands),
                pending,
                thread: inner.thread,
            }),
            bundle,
        }
    }

    /// Drop without waiting: asks the owner thread to cancel and detaches it.
    pub(crate) fn shutdown(self) {
        drop(self);
    }

    fn ack_ok(&self, ids: AckContext, on: bool) {
        self.output.ack(HudAck {
            cmd_id: ids.cmd_id,
            session_id: ids.session_id,
            generation: ids.generation,
            result: Ok(HudAckBody::Input {
                channel: HudInputChannel::Camera,
                on,
                fallback: None,
            }),
        });
    }

    fn ack_err(&self, ids: AckContext, error: HudError) {
        self.output.ack(HudAck {
            cmd_id: ids.cmd_id,
            session_id: ids.session_id,
            generation: ids.generation,
            result: Err(error),
        });
    }

    fn notice_input(&self, on: bool, reason: Option<HudError>) {
        self.output.notice(HudStatus::Input {
            session_id: self.session_id,
            generation: self.generation,
            channel: HudInputChannel::Camera,
            on,
            reason,
        });
    }
}

impl Drop for HudCamera {
    fn drop(&mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };
        match inner.commands.try_send(CameraCommand::Cancel) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                let commands = inner.commands.clone();
                let _ = Builder::new()
                    .name("hex-hud-camera-shutdown".into())
                    .spawn(move || {
                        let _ = commands.send(CameraCommand::Cancel);
                    });
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
        drop(inner.thread);
    }
}

/// Finish-side camera handle: waits off-listener for the exact stop result,
/// validates/clips the worker metadata, and enforces owner-only privacy.
pub(crate) struct CameraStop {
    inner: Option<CameraStopInner>,
    bundle: PathBuf,
    stop_ns: u64,
}

struct CameraStopInner {
    commands: Option<SyncSender<CameraCommand>>,
    pending: Option<CameraCommand>,
    result: Option<Receiver<CameraFinishOutcome>>,
    thread: Option<JoinHandle<()>>,
}

impl CameraStop {
    pub(crate) fn finish_track(mut self) -> Result<Option<MetaTrack>, HudFailure> {
        let bundle = self.bundle.clone();
        let stop_ns = self.stop_ns;
        let mut inner = self.inner.take();
        let outcome = match inner.as_mut() {
            Some(inner) => {
                send_pending_finish(inner);
                let outcome = match inner.result.take() {
                    Some(result) => match result.recv_timeout(FINISH_WAIT) {
                        Ok(outcome) => Ok(outcome),
                        Err(RecvTimeoutError::Timeout) => Err(err_timeout()),
                        Err(RecvTimeoutError::Disconnected) => Err(err_camera_failed()),
                    },
                    None => Err(err_camera_failed()),
                };
                if let Some(thread) = inner.thread.take() {
                    join_within(thread, THREAD_JOIN);
                }
                outcome
            }
            None => Ok(CameraFinishOutcome::Track(None)),
        };
        let expected = bundle.join("camera.mov");
        let track = match outcome {
            Ok(CameraFinishOutcome::Track(track)) => track,
            Ok(CameraFinishOutcome::WriterFailed) => {
                let _ = std::fs::remove_file(&expected);
                return Ok(None);
            }
            Ok(CameraFinishOutcome::Failed) | Err(_) => {
                let _ = std::fs::remove_file(&expected);
                return Err(camera_finish_failure());
            }
        };
        match validate_camera_track(&bundle, stop_ns, track) {
            Ok(track) => Ok(track),
            Err(()) => {
                let _ = std::fs::remove_file(&expected);
                Err(camera_finish_failure())
            }
        }
    }

    /// Cleans up a take that will not be delivered (capture write failure or
    /// abandoned stop) off-listener.
    pub(crate) fn discard(mut self) {
        let bundle = self.bundle.clone();
        if let Some(mut inner) = self.inner.take() {
            send_pending_finish(&mut inner);
            if let Some(result) = inner.result.take() {
                let _ = result.recv_timeout(DISCARD_WAIT);
            }
            if let Some(thread) = inner.thread.take() {
                join_within(thread, THREAD_JOIN);
            }
        }
        let _ = std::fs::remove_file(bundle.join("camera.mov"));
    }
}

impl Drop for CameraStop {
    fn drop(&mut self) {
        let Some(mut inner) = self.inner.take() else {
            return;
        };
        let bundle = self.bundle.clone();
        let _ = Builder::new()
            .name("hex-hud-camera-stop-drop".into())
            .spawn(move || finish_stop_inner(&mut inner, &bundle));
    }
}

fn finish_stop_inner(inner: &mut CameraStopInner, bundle: &Path) {
    send_pending_finish(inner);
    if let Some(result) = inner.result.take() {
        let _ = result.recv_timeout(FINISH_WAIT + Duration::from_secs(2));
    }
    if let Some(thread) = inner.thread.take() {
        join_within(thread, THREAD_JOIN);
    }
    let _ = std::fs::remove_file(bundle.join("camera.mov"));
}

fn send_pending_finish(inner: &mut CameraStopInner) {
    let Some(command) = inner.pending.take() else {
        return;
    };
    if let Some(commands) = inner.commands.take() {
        let _ = commands.send(command);
    }
}

/// Cancel/discard handle: aborts pending permissions, removes the helper and
/// any partial `camera.mov`, and joins the owner thread off-listener.
pub(crate) struct CameraCancel {
    inner: Option<CameraCancelInner>,
    bundle: PathBuf,
}

struct CameraCancelInner {
    commands: Option<SyncSender<CameraCommand>>,
    pending: Option<CameraCommand>,
    thread: Option<JoinHandle<()>>,
}

impl CameraCancel {
    pub(crate) fn wait(mut self) {
        let bundle = self.bundle.clone();
        if let Some(inner) = self.inner.take() {
            wait_cancel_inner(inner, &bundle);
        }
    }
}

fn wait_cancel_inner(mut inner: CameraCancelInner, bundle: &Path) {
    if let Some(command) = inner.pending.take()
        && let Some(commands) = inner.commands.take()
    {
        let _ = commands.send(command);
    }
    if let Some(thread) = inner.thread.take() {
        join_within(thread, CANCEL_JOIN);
    }
    let _ = std::fs::remove_file(bundle.join("camera.mov"));
}

impl Drop for CameraCancel {
    fn drop(&mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };
        let bundle = self.bundle.clone();
        let _ = Builder::new()
            .name("hex-hud-camera-cancel-drop".into())
            .spawn(move || wait_cancel_inner(inner, &bundle));
    }
}

fn join_within(thread: JoinHandle<()>, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !thread.is_finished() {
        if Instant::now() >= deadline {
            return;
        }
        sleep(Duration::from_millis(2));
    }
    let _ = thread.join();
}

pub(super) fn ready_stop(
    bundle: PathBuf,
    stop_ns: u64,
    result: Result<Option<WorkerCameraTrack>, HudError>,
) -> CameraStop {
    let outcome = match result {
        Ok(track) => CameraFinishOutcome::Track(track),
        Err(_) => CameraFinishOutcome::Failed,
    };
    stop_with_outcome(bundle, stop_ns, outcome)
}

#[cfg(test)]
pub(super) fn ready_writer_failed_stop(bundle: PathBuf, stop_ns: u64) -> CameraStop {
    stop_with_outcome(bundle, stop_ns, CameraFinishOutcome::WriterFailed)
}

fn stop_with_outcome(bundle: PathBuf, stop_ns: u64, outcome: CameraFinishOutcome) -> CameraStop {
    let (reply, receive) = mpsc::sync_channel(1);
    let _ = reply.send(outcome);
    CameraStop {
        inner: Some(CameraStopInner {
            commands: None,
            pending: None,
            result: Some(receive),
            thread: None,
        }),
        bundle,
        stop_ns,
    }
}

struct CameraConfig {
    session_id: u64,
    generation: u64,
    camera_path: PathBuf,
    device: String,
    factory: CameraFactory,
    output: Arc<dyn CameraOutput>,
}

enum CameraCommand {
    Enable {
        reply: Option<AckContext>,
        initial: bool,
    },
    Disable {
        reply: AckContext,
    },
    Finish {
        stop_ns: u64,
        reply: SyncSender<CameraFinishOutcome>,
    },
    Cancel,
}
