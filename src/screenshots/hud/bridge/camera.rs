//! Off-thread HUD camera runtime: authorized-only listings and setup preview
//! capture. The controller, UI, and audio preview never wait on the camera
//! permission prompt or helper process; every request/result is fenced by a
//! monotonic token and only the newest preview epoch may publish frames or
//! status. Preview capture never calls `begin`: it writes no movie, and it is
//! disabled and released before recording ownership passes to the engine.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use scrawl_capture::capture::hud_camera::{
    CameraAbortHandle, CameraAuthorization, CameraDevices, CameraError, CameraErrorCode,
    CameraStateEvent, CameraStateReason, CameraWorker,
};

use crate::rune_ui::capture_capsule::hud::contract::HudError;

use super::super::state::{
    ERR_CAMERA_ACCESS_DENIED, ERR_CAMERA_DISCONNECTED, ERR_CAMERA_FAILED, ERR_CAMERA_TIMEOUT,
    ERR_CAMERA_UNAVAILABLE, HudCameraCatalog,
};
use super::transport;

const REQUEST_CAPACITY: usize = 64;
const EVENT_CAPACITY: usize = 64;
const PREVIEW_POLL: Duration = Duration::from_millis(16);

pub(super) enum CameraEvent {
    Listed {
        token: u64,
        result: Result<CameraDevices, CameraError>,
    },
    Enabled {
        token: u64,
        session_id: u64,
        generation: u64,
    },
    Failed {
        token: u64,
        session_id: u64,
        generation: u64,
        error: HudError,
    },
    Disconnected {
        token: u64,
        session_id: u64,
        generation: u64,
        error: HudError,
    },
    Stopped {
        stop_id: u64,
    },
}

enum CameraRequest {
    PreviewOn {
        token: u64,
        session_id: u64,
        restart: u64,
        device: String,
    },
    PreviewSync,
    PreviewOff,
    Shutdown,
}

#[derive(Clone, Debug)]
struct PreviewState {
    token: u64,
    session_id: u64,
    generation: u64,
    /// Changes only when a fresh camera helper is required (start, device or
    /// session change, off then on, recovery after failure). Preview retargets
    /// for mic/system changes preserve it and keep the same worker alive.
    restart: u64,
    device: Option<String>,
}

impl PreviewState {
    fn off(token: u64) -> Self {
        Self {
            token,
            session_id: 0,
            generation: 0,
            restart: 0,
            device: None,
        }
    }

    fn matches(&self, session_id: u64, device: &str) -> bool {
        self.device.as_deref() == Some(device) && self.session_id == session_id
    }

    fn matches_run(&self, session_id: u64, restart: u64, device: &str) -> bool {
        self.restart == restart && self.matches(session_id, device)
    }

    fn matches_target(&self, target: &PreviewTarget) -> bool {
        self.matches_run(target.session_id, target.restart, &target.device)
    }
}

#[derive(Clone)]
struct PreviewTarget {
    token: u64,
    session_id: u64,
    generation: u64,
    restart: u64,
    device: String,
    last_frame_ns: u64,
}

pub(super) struct CameraRuntime {
    requests: Option<SyncSender<CameraRequest>>,
    events: Receiver<CameraEvent>,
    event_tx: SyncSender<CameraEvent>,
    thread: Option<JoinHandle<()>>,
    latest_preview_token: u64,
    next_preview_token: u64,
    next_preview_restart: u64,
    desired: Arc<Mutex<PreviewState>>,
    pending_stop: Arc<AtomicU64>,
    abort_slot: Arc<Mutex<Option<CameraAbortHandle>>>,
}

impl CameraRuntime {
    pub(super) fn new() -> Self {
        let (event_tx, events) = mpsc::sync_channel(EVENT_CAPACITY);
        Self {
            requests: None,
            events,
            event_tx,
            thread: None,
            latest_preview_token: 0,
            next_preview_token: 1,
            next_preview_restart: 1,
            desired: Arc::new(Mutex::new(PreviewState::off(0))),
            pending_stop: Arc::new(AtomicU64::new(0)),
            abort_slot: Arc::new(Mutex::new(None)),
        }
    }

    pub(super) fn try_recv_event(&self) -> Option<CameraEvent> {
        self.events.try_recv().ok()
    }

    pub(super) fn latest_preview_token(&self) -> u64 {
        self.latest_preview_token
    }

    fn next_preview_token(&mut self) -> u64 {
        let token = self.next_preview_token;
        self.next_preview_token = self.next_preview_token.wrapping_add(1).max(1);
        token
    }

    fn ensure_thread(&mut self) -> bool {
        if self.requests.is_some() {
            return true;
        }
        let (request_tx, request_rx) = mpsc::sync_channel(REQUEST_CAPACITY);
        let event_tx = self.event_tx.clone();
        let desired = Arc::clone(&self.desired);
        let pending_stop = Arc::clone(&self.pending_stop);
        let abort_slot = Arc::clone(&self.abort_slot);
        let spawned = thread::Builder::new()
            .name("hex-hud-camera".into())
            .spawn(move || camera_thread(request_rx, event_tx, desired, pending_stop, abort_slot));
        match spawned {
            Ok(handle) => {
                self.requests = Some(request_tx);
                self.thread = Some(handle);
                true
            }
            Err(error) => {
                tracing::warn!(
                    code = "hud_camera_thread",
                    %error,
                    "could not start recording HUD camera worker"
                );
                false
            }
        }
    }

    /// Explicit authorized-only device listing on a short-lived detached
    /// thread; never prompts and never blocks the controller.
    pub(super) fn request_list(&self, token: u64) {
        let event_tx = self.event_tx.clone();
        let spawned = thread::Builder::new()
            .name("hex-hud-camera-list".into())
            .spawn(move || {
                let result = CameraWorker::list_devices();
                send_event(&event_tx, CameraEvent::Listed { token, result });
            });
        if spawned.is_err() {
            send_event(
                &self.event_tx,
                CameraEvent::Listed {
                    token,
                    result: Err(CameraError::new(CameraErrorCode::HelperUnavailable)),
                },
            );
        }
    }

    /// Interrupt a pending preview request (including an enable waiting on the
    /// system camera permission prompt) and hide its frame immediately. The
    /// worker thread then reaps/releases the helper off the controller thread.
    fn abort_pending(&self) {
        let handle = self
            .abort_slot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(handle) = handle {
            handle.abort();
        }
    }

    fn clear_desired_device_for_token(&self, token: u64) {
        let mut desired = self
            .desired
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if desired.token == token {
            desired.device = None;
        }
    }

    pub(super) fn set_preview_on(&mut self, session_id: u64, generation: u64, device: &str) {
        let token = self.next_preview_token();
        self.latest_preview_token = token;
        let fresh_restart = retarget_preview(
            &self.desired,
            self.requests.is_some(),
            token,
            session_id,
            generation,
            device,
            self.next_preview_restart,
        );
        let Some(restart) = fresh_restart else {
            // Microphone/system-audio preview changes bump the generation
            // without changing the camera. Keep the worker and any in-flight
            // permission request alive; the camera thread retargets its frame
            // epoch from the shared desired state.
            if let Some(tx) = self.requests.as_ref() {
                let _ = tx.try_send(CameraRequest::PreviewSync);
            }
            return;
        };
        self.next_preview_restart = self.next_preview_restart.wrapping_add(1).max(1);
        self.start_preview_request(token, session_id, generation, restart, device);
    }

    fn start_preview_request(
        &mut self,
        token: u64,
        session_id: u64,
        generation: u64,
        restart: u64,
        device: &str,
    ) {
        self.abort_pending();
        if !self.ensure_thread() {
            self.clear_desired_device_for_token(token);
            send_event(
                &self.event_tx,
                CameraEvent::Failed {
                    token,
                    session_id,
                    generation,
                    error: ERR_CAMERA_FAILED,
                },
            );
            return;
        }
        let request = CameraRequest::PreviewOn {
            token,
            session_id,
            restart,
            device: device.to_owned(),
        };
        let sent = self
            .requests
            .as_ref()
            .is_some_and(|tx| tx.try_send(request).is_ok());
        if !sent {
            tracing::warn!(code = "hud_camera_busy", "recording HUD camera is busy");
            self.clear_desired_device_for_token(token);
            send_event(
                &self.event_tx,
                CameraEvent::Failed {
                    token,
                    session_id,
                    generation,
                    error: ERR_CAMERA_FAILED,
                },
            );
        }
    }

    pub(super) fn set_preview_off(&mut self) {
        let token = self.next_preview_token();
        self.latest_preview_token = token;
        let had_active = {
            let mut desired = self
                .desired
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let had_active = desired.device.is_some();
            *desired = PreviewState::off(token);
            had_active
        };
        if !had_active {
            return;
        }
        self.abort_pending();
        let Some(tx) = self.requests.as_ref() else {
            return;
        };
        let _ = tx.try_send(CameraRequest::PreviewOff);
    }

    /// Queue a stop barrier after every earlier preview command. Returns false
    /// when no camera worker thread exists, so the caller never waits. The
    /// barrier is also recorded in shared state, so a full request queue can
    /// delay but never drop the acknowledgement.
    pub(super) fn stop_preview(&mut self, stop_id: u64) -> bool {
        let token = self.next_preview_token();
        self.latest_preview_token = token;
        {
            let mut desired = self
                .desired
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            *desired = PreviewState::off(token);
        }
        self.abort_pending();
        let Some(tx) = self.requests.as_ref() else {
            return false;
        };
        self.pending_stop.fetch_max(stop_id, Ordering::AcqRel);
        let sent = match tx.try_send(CameraRequest::PreviewOff) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                tracing::warn!(code = "hud_camera_busy", "recording HUD camera is busy");
                true
            }
            Err(TrySendError::Disconnected(_)) => {
                tracing::warn!(code = "hud_camera_busy", "recording HUD camera is busy");
                false
            }
        };
        if !sent {
            self.pending_stop.store(0, Ordering::Release);
        }
        sent
    }

    pub(super) fn shutdown(&mut self) {
        let token = self.next_preview_token();
        self.latest_preview_token = token;
        {
            let mut desired = self
                .desired
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            *desired = PreviewState::off(token);
        }
        self.pending_stop.store(0, Ordering::Release);
        self.abort_pending();
        if let Some(tx) = self.requests.as_ref() {
            let _ = tx.try_send(CameraRequest::Shutdown);
        }
        if let Some(handle) = self.thread.take() {
            // Bounded: the aborted prompt unblocks the worker; anything slower
            // is detached rather than blocking quit.
            join_within(handle, Duration::from_secs(2));
        }
        self.requests = None;
    }
}

fn join_within(handle: JoinHandle<()>, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !handle.is_finished() {
        if Instant::now() >= deadline {
            return;
        }
        thread::sleep(Duration::from_millis(2));
    }
    let _ = handle.join();
}

fn send_event(tx: &SyncSender<CameraEvent>, event: CameraEvent) {
    let _ = tx.try_send(event);
    transport::wake();
}

fn hud_error(code: CameraErrorCode) -> HudError {
    match code {
        CameraErrorCode::PermissionDenied
        | CameraErrorCode::PermissionRestricted
        | CameraErrorCode::PermissionUnknown
        | CameraErrorCode::NotAuthorized => ERR_CAMERA_ACCESS_DENIED,
        CameraErrorCode::NoCamera | CameraErrorCode::DeviceUnavailable => ERR_CAMERA_UNAVAILABLE,
        CameraErrorCode::Timeout => ERR_CAMERA_TIMEOUT,
        _ => ERR_CAMERA_FAILED,
    }
}

fn state_error(event: &CameraStateEvent) -> HudError {
    match event.reason {
        CameraStateReason::Disconnected => ERR_CAMERA_DISCONNECTED,
        CameraStateReason::Error => event.code.map(hud_error).unwrap_or(ERR_CAMERA_FAILED),
        CameraStateReason::Stopped | CameraStateReason::Unknown(_) => ERR_CAMERA_FAILED,
    }
}

/// Catalog update for a completed listing. A transient listing error returns
/// `None` so the caller keeps its existing catalog instead of wiping it.
pub(crate) fn catalog_update(
    result: Result<CameraDevices, CameraError>,
) -> Option<HudCameraCatalog> {
    result.ok().map(catalog_from_listing)
}

#[cfg(test)]
pub(super) fn catalog_from_devices(result: Result<CameraDevices, CameraError>) -> HudCameraCatalog {
    result.ok().map(catalog_from_listing).unwrap_or_default()
}

fn catalog_from_listing(listing: CameraDevices) -> HudCameraCatalog {
    let mut cameras = Vec::new();
    let mut labels = Vec::new();
    for device in listing.devices {
        let id = device.id.trim();
        let label = device.name.trim();
        if id.is_empty() || label.is_empty() || cameras.iter().any(|known| known == id) {
            continue;
        }
        cameras.push(id.to_owned());
        labels.push(label.to_owned());
    }
    let authorized = listing.authorization == CameraAuthorization::Authorized;
    let available = (authorized && !cameras.is_empty())
        || listing.authorization == CameraAuthorization::NotDetermined;
    HudCameraCatalog {
        cameras,
        labels,
        available,
        authorized,
    }
}

fn snapshot_desired(desired: &Mutex<PreviewState>) -> PreviewState {
    desired
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

fn clear_desired_device_if(
    desired: &Mutex<PreviewState>,
    session_id: u64,
    restart: u64,
    device: &str,
) -> Option<PreviewState> {
    let mut state = desired.lock().unwrap_or_else(|error| error.into_inner());
    if !state.matches_run(session_id, restart, device) {
        return None;
    }
    let failed = state.clone();
    state.device = None;
    Some(failed)
}

/// Record a preview request in shared desired state. Returns `Some(restart)`
/// when a fresh helper run is required, or `None` to retarget the existing
/// same-session/same-device worker (including one waiting on permission).
fn retarget_preview(
    desired: &Mutex<PreviewState>,
    has_worker: bool,
    token: u64,
    session_id: u64,
    generation: u64,
    device: &str,
    next_restart: u64,
) -> Option<u64> {
    let mut state = desired.lock().unwrap_or_else(|error| error.into_inner());
    let retarget = has_worker && state.matches(session_id, device) && state.token != 0;
    let restart = if retarget {
        state.restart
    } else {
        next_restart
    };
    *state = PreviewState {
        token,
        session_id,
        generation,
        restart,
        device: Some(device.to_owned()),
    };
    (!retarget).then_some(restart)
}

fn take_ready_stop(ready: bool, pending: &AtomicU64) -> Option<u64> {
    if !ready {
        return None;
    }
    let stop_id = pending.swap(0, Ordering::AcqRel);
    (stop_id != 0).then_some(stop_id)
}

fn sync_preview_target(target: &mut PreviewTarget, desired: &PreviewState) -> bool {
    if !desired.matches_target(target) {
        return false;
    }
    target.token = desired.token;
    target.generation = desired.generation;
    true
}

fn sync_active_to_desired(active: &mut Option<PreviewTarget>, desired: &PreviewState) -> bool {
    let Some(target) = active.as_mut() else {
        return false;
    };
    sync_preview_target(target, desired)
}

fn clear_preview(
    worker: &mut Option<CameraWorker>,
    active: &mut Option<PreviewTarget>,
    abort_slot: &Mutex<Option<CameraAbortHandle>>,
) {
    if let Some(target) = active.take() {
        super::frames::publish_camera_frame(target.session_id, target.generation, None);
    }
    if let Some(mut worker) = worker.take() {
        if worker.is_on() {
            let _ = worker.disable();
        }
        drop(worker);
    }
    *abort_slot.lock().unwrap_or_else(|error| error.into_inner()) = None;
}

fn poll_preview(
    worker: &mut Option<CameraWorker>,
    active: &mut Option<PreviewTarget>,
    desired: &Mutex<PreviewState>,
    events: &SyncSender<CameraEvent>,
    abort_slot: &Mutex<Option<CameraAbortHandle>>,
) {
    if active.is_none() {
        return;
    }
    let desired_now = snapshot_desired(desired);
    if !sync_active_to_desired(active, &desired_now) {
        clear_preview(worker, active, abort_slot);
        return;
    }
    let mut error = None;
    if let Some(event) = worker.as_mut().and_then(|current| current.try_recv_state()) {
        if !event.on {
            error = Some(state_error(&event));
        }
    } else {
        let frame = match worker.as_mut() {
            Some(current) if current.is_on() => current.latest_frame(),
            _ => None,
        };
        if let Some(frame) = frame {
            let frame_desired = snapshot_desired(desired);
            let matches = active
                .as_mut()
                .is_some_and(|target| sync_preview_target(target, &frame_desired));
            if !matches {
                clear_preview(worker, active, abort_slot);
                return;
            }
            if let Some(target) = active.as_mut()
                && frame.host_ns > target.last_frame_ns
            {
                target.last_frame_ns = frame.host_ns;
                super::frames::publish_camera_frame(
                    target.session_id,
                    target.generation,
                    Some(frame),
                );
            }
        }
    }
    if let Some(error) = error {
        let error_desired = snapshot_desired(desired);
        let Some(target) = active.as_mut() else {
            return;
        };
        let matches = sync_preview_target(target, &error_desired);
        let session_id = target.session_id;
        let restart = target.restart;
        let device = target.device.clone();
        if matches {
            let failed = clear_desired_device_if(desired, session_id, restart, &device);
            if let Some(state) = failed.as_ref()
                && let Some(target) = active.as_mut()
            {
                target.token = state.token;
                target.generation = state.generation;
            }
            clear_preview(worker, active, abort_slot);
            if let Some(state) = failed {
                send_event(
                    events,
                    CameraEvent::Disconnected {
                        token: state.token,
                        session_id: state.session_id,
                        generation: state.generation,
                        error,
                    },
                );
            }
        } else {
            clear_preview(worker, active, abort_slot);
        }
    }
}

fn camera_thread(
    requests: Receiver<CameraRequest>,
    events: SyncSender<CameraEvent>,
    desired: Arc<Mutex<PreviewState>>,
    pending_stop: Arc<AtomicU64>,
    abort_slot: Arc<Mutex<Option<CameraAbortHandle>>>,
) {
    let mut worker: Option<CameraWorker> = None;
    let mut active: Option<PreviewTarget> = None;
    loop {
        poll_preview(&mut worker, &mut active, &desired, &events, &abort_slot);
        if let Some(stop_id) = take_ready_stop(active.is_none() && worker.is_none(), &pending_stop)
        {
            send_event(&events, CameraEvent::Stopped { stop_id });
        }
        let request = if active.is_some() || worker.is_some() {
            match requests.recv_timeout(PREVIEW_POLL) {
                Ok(request) => request,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match requests.recv() {
                Ok(request) => request,
                Err(_) => break,
            }
        };
        match request {
            CameraRequest::PreviewOn {
                token,
                session_id,
                restart,
                device,
            } => {
                let requested = snapshot_desired(&desired);
                if !requested.matches_run(session_id, restart, &device) || requested.token < token {
                    continue;
                }
                // Every PreviewOn is a fresh request after `abort_pending`; never
                // adopt an older worker even when the same device is requested
                // again before the previous request has unwound.
                if active.is_some() || worker.is_some() {
                    clear_preview(&mut worker, &mut active, &abort_slot);
                }
                let started = CameraWorker::start();
                let after_start = snapshot_desired(&desired);
                if !after_start.matches_run(session_id, restart, &device) {
                    drop(started);
                    continue;
                }
                let mut current = match started {
                    Ok(worker) => worker,
                    Err(error) => {
                        if let Some(failed) =
                            clear_desired_device_if(&desired, session_id, restart, &device)
                        {
                            send_event(
                                &events,
                                CameraEvent::Failed {
                                    token: failed.token,
                                    session_id: failed.session_id,
                                    generation: failed.generation,
                                    error: hud_error(error.code()),
                                },
                            );
                        }
                        continue;
                    }
                };
                *abort_slot.lock().unwrap_or_else(|error| error.into_inner()) =
                    Some(current.abort_handle());
                let before_enable = snapshot_desired(&desired);
                if !before_enable.matches_run(session_id, restart, &device)
                    || before_enable.token < token
                {
                    *abort_slot.lock().unwrap_or_else(|error| error.into_inner()) = None;
                    drop(current);
                    continue;
                }
                // Only an explicit setup click reaches here. The camera
                // permission prompt can block this dedicated thread, never
                // the controller, UI, or audio preview.
                let enabled = current.enable(&device);
                let latest = snapshot_desired(&desired);
                if !latest.matches_run(session_id, restart, &device) {
                    *abort_slot.lock().unwrap_or_else(|error| error.into_inner()) = None;
                    drop(current);
                    continue;
                }
                match enabled {
                    Ok(_) => {
                        active = Some(PreviewTarget {
                            token: latest.token,
                            session_id: latest.session_id,
                            generation: latest.generation,
                            restart: latest.restart,
                            device: device.clone(),
                            last_frame_ns: 0,
                        });
                        worker = Some(current);
                        send_event(
                            &events,
                            CameraEvent::Enabled {
                                token: latest.token,
                                session_id: latest.session_id,
                                generation: latest.generation,
                            },
                        );
                    }
                    Err(error) => {
                        *abort_slot.lock().unwrap_or_else(|error| error.into_inner()) = None;
                        drop(current);
                        if let Some(failed) =
                            clear_desired_device_if(&desired, session_id, restart, &device)
                        {
                            send_event(
                                &events,
                                CameraEvent::Failed {
                                    token: failed.token,
                                    session_id: failed.session_id,
                                    generation: failed.generation,
                                    error: hud_error(error.code()),
                                },
                            );
                        }
                    }
                }
            }
            CameraRequest::PreviewSync => {
                // The loop top syncs the active target from the shared desired
                // state without restarting the worker.
            }
            CameraRequest::PreviewOff => {
                clear_preview(&mut worker, &mut active, &abort_slot);
            }
            CameraRequest::Shutdown => {
                clear_preview(&mut worker, &mut active, &abort_slot);
                break;
            }
        }
    }
    clear_preview(&mut worker, &mut active, &abort_slot);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desired(
        token: u64,
        session_id: u64,
        generation: u64,
        restart: u64,
        device: Option<&str>,
    ) -> PreviewState {
        PreviewState {
            token,
            session_id,
            generation,
            restart,
            device: device.map(str::to_owned),
        }
    }

    #[test]
    fn preview_retarget_updates_epoch_without_changing_the_device() {
        let mut target = PreviewTarget {
            token: 4,
            session_id: 7,
            generation: 3,
            restart: 2,
            device: "cam-a".into(),
            last_frame_ns: 99,
        };
        let retargeted = desired(5, 7, 8, 2, Some("cam-a"));
        assert!(retargeted.matches(7, "cam-a"));
        assert!(sync_preview_target(&mut target, &retargeted));
        assert_eq!(target.token, 5);
        assert_eq!(target.generation, 8);
        assert_eq!(target.restart, 2);
        assert_eq!(target.device, "cam-a");
        assert_eq!(target.last_frame_ns, 99);

        let restarted = desired(6, 7, 9, 3, Some("cam-a"));
        assert!(!sync_preview_target(&mut target, &restarted));
        assert_eq!(target.token, 5);
        assert_eq!(target.generation, 8);
        assert_eq!(target.restart, 2);

        let changed = desired(7, 7, 10, 2, Some("cam-b"));
        assert!(!sync_preview_target(&mut target, &changed));
        assert_eq!(target.token, 5);
        assert_eq!(target.generation, 8);
        assert_eq!(target.device, "cam-a");

        let other_session = desired(8, 8, 11, 2, Some("cam-a"));
        assert!(!sync_preview_target(&mut target, &other_session));
        assert_eq!(target.generation, 8);

        let off = PreviewState::off(9);
        assert!(!sync_preview_target(&mut target, &off));
    }

    #[test]
    fn preview_retarget_keeps_the_run_only_for_the_same_device_and_session() {
        let slot = Mutex::new(PreviewState::off(0));
        assert_eq!(retarget_preview(&slot, true, 1, 7, 3, "cam-a", 1), Some(1));
        let state = snapshot_desired(&slot);
        assert_eq!((state.token, state.generation, state.restart), (1, 3, 1));

        assert_eq!(retarget_preview(&slot, true, 2, 7, 4, "cam-a", 2), None);
        let state = snapshot_desired(&slot);
        assert_eq!((state.token, state.generation, state.restart), (2, 4, 1));
        assert_eq!(state.device.as_deref(), Some("cam-a"));

        assert_eq!(retarget_preview(&slot, true, 3, 7, 5, "cam-b", 2), Some(2));
        assert_eq!(retarget_preview(&slot, true, 4, 8, 6, "cam-b", 3), Some(3));
        assert_eq!(retarget_preview(&slot, false, 5, 8, 7, "cam-b", 4), Some(4));

        let failed = clear_desired_device_if(&slot, 8, 4, "cam-b").unwrap();
        assert_eq!((failed.token, failed.generation, failed.restart), (5, 7, 4));
        assert!(clear_desired_device_if(&slot, 8, 4, "cam-b").is_none());
        assert!(snapshot_desired(&slot).device.is_none());
        assert_eq!(
            retarget_preview(&slot, true, 6, 8, 8, "cam-b", 5),
            Some(5),
            "a failed camera starts fresh on the next same-device request"
        );
    }

    #[test]
    fn failed_camera_clears_only_the_matching_desired_device() {
        let slot = Mutex::new(desired(9, 2, 4, 7, Some("cam-a")));
        let failed = clear_desired_device_if(&slot, 2, 7, "cam-a").unwrap();
        assert_eq!(failed.token, 9);
        assert_eq!(failed.generation, 4);
        assert_eq!(failed.restart, 7);
        assert!(failed.matches_run(2, 7, "cam-a"));
        let cleared = snapshot_desired(&slot);
        assert_eq!(cleared.token, 9);
        assert!(cleared.device.is_none());
        assert!(clear_desired_device_if(&slot, 2, 7, "cam-a").is_none());
        assert!(clear_desired_device_if(&slot, 2, 8, "cam-a").is_none());

        let slot = Mutex::new(desired(10, 2, 5, 8, Some("cam-b")));
        assert!(clear_desired_device_if(&slot, 2, 8, "cam-a").is_none());
        assert!(clear_desired_device_if(&slot, 2, 7, "cam-b").is_none());
        assert!(snapshot_desired(&slot).matches(2, "cam-b"));
    }

    #[test]
    fn stop_barrier_is_taken_only_once_preview_is_cleared() {
        let pending = AtomicU64::new(0);
        assert!(take_ready_stop(true, &pending).is_none());
        pending.fetch_max(4, Ordering::AcqRel);
        pending.fetch_max(2, Ordering::AcqRel);
        assert!(take_ready_stop(false, &pending).is_none());
        assert_eq!(take_ready_stop(true, &pending), Some(4));
        assert!(take_ready_stop(true, &pending).is_none());
    }
}
