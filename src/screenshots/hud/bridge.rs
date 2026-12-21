//! Production bridge for the Screenshots recording HUD.
//!
//! `install` registers the hidden host overlay and stores the bounded
//! controller state without starting a worker. The single controller thread
//! starts lazily on the first enabled request and then owns host events,
//! worker acks and statuses, preview audio, live capture commands, effects,
//! persistence, and overlay publication. `start_direct` starts a ready
//! picker-selected area, window, or display without a second click.

mod camera;
mod effects;
mod environment;
mod frames;
mod runner;
mod settings;
mod transport;

#[cfg(test)]
mod tests;

pub(crate) use frames::{camera_frame, publish_camera_frame};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::app_settings::RecordKind;
use crate::capture_host::{CaptureNeed, CaptureTarget, HudWindowRegistration};
use crate::rune_ui::capture_capsule::hud::contract::{HudAck, HudError, HudStatus};
use crate::rune_ui::capture_capsule::hud::host::Overlay;
use crate::screenshots::hud_effects::{EffectsData, HudInputState};

use super::state::HudEntry;
use transport::{Command, PendingRequest};

/// Owns the single private window registration for the HUD overlay. The host
/// calls `set(Some(id))` synchronously when the Rune window is created and
/// `set(None)` after it hides; every ID is pinned or released immediately.
#[derive(Default)]
pub(super) struct PrivateRegistration {
    slot: Mutex<Option<HudWindowRegistration>>,
}

impl PrivateRegistration {
    pub(super) fn set(&self, window: Option<u32>) -> bool {
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        let Some(id) = window.filter(|id| *id != 0) else {
            let previous = slot.take();
            drop(previous);
            return true;
        };
        let registration = crate::capture_host::register_hud_window(Some(id));
        let acknowledged = registration.window() == Some(id);
        let previous = slot.replace(registration);
        drop(previous);
        acknowledged
    }

    pub(super) fn clear(&self) {
        let previous = self
            .slot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        drop(previous);
    }
}

static INSTALLED: AtomicBool = AtomicBool::new(false);
static OVERLAY: Mutex<Option<Overlay>> = Mutex::new(None);

struct Worker {
    pending: Option<runner::Runner>,
    handle: Option<JoinHandle<()>>,
}

static WORKER: Mutex<Worker> = Mutex::new(Worker {
    pending: None,
    handle: None,
});

/// Register the hidden HUD overlay and retain its bounded controller state.
/// No controller worker or poll starts here; the first enabled request starts
/// the single worker lazily.
pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        tracing::warn!(
            code = "hud_bridge_installed",
            "recording HUD already installed"
        );
        return;
    }
    let Some(receivers) = transport::take_receivers() else {
        INSTALLED.store(false, Ordering::Release);
        tracing::warn!(
            code = "hud_bridge_receivers",
            "recording HUD event loop receivers unavailable"
        );
        return;
    };
    let registration = Arc::new(PrivateRegistration::default());
    let register = {
        let registration = Arc::clone(&registration);
        move |window: Option<u32>| {
            let acknowledged = registration.set(window);
            transport::wake();
            acknowledged
        }
    };
    let (overlay, host_events) =
        crate::rune_ui::capture_capsule::hud::host::install(app, register, transport::wake);
    *OVERLAY.lock().unwrap_or_else(|error| error.into_inner()) = Some(overlay.clone());
    let runner = runner::Runner::new(overlay, host_events, receivers, registration);
    *WORKER.lock().unwrap_or_else(|error| error.into_inner()) = Worker {
        pending: Some(runner),
        handle: None,
    };
}

fn ensure_worker() -> bool {
    let mut worker = WORKER.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(handle) = &worker.handle {
        return !handle.is_finished();
    }
    let Some(runner) = worker.pending.take() else {
        return false;
    };
    let spawned = std::thread::Builder::new()
        .name("hex-hud-controller".into())
        .spawn(move || runner.run());
    match spawned {
        Ok(handle) => {
            worker.handle = Some(handle);
            true
        }
        Err(error) => {
            tracing::warn!(%error, "could not start recording HUD controller");
            INSTALLED.store(false, Ordering::Release);
            *OVERLAY.lock().unwrap_or_else(|error| error.into_inner()) = None;
            false
        }
    }
}

fn worker_running() -> bool {
    WORKER
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .handle
        .as_ref()
        .is_some_and(|handle| !handle.is_finished())
}

fn send_to_worker(command: Command) -> bool {
    if !INSTALLED.load(Ordering::Acquire) {
        return false;
    }
    if !ensure_worker() {
        return false;
    }
    transport::send_command(command)
}

fn send_to_worker_blocking(command: Command) -> bool {
    if !INSTALLED.load(Ordering::Acquire) {
        return false;
    }
    if !ensure_worker() {
        return false;
    }
    transport::send_command_blocking(command)
}

fn begin_permission_check(token: u64) -> bool {
    let spawned = std::thread::Builder::new()
        .name("hex-hud-open".into())
        .spawn(move || {
            let allowed =
                crate::capture_host::permission_state(CaptureNeed::ScreenRecording, true).is_none();
            if !transport::is_latest_request(token) {
                return;
            }
            let Some(pending) = transport::pending_open() else {
                return;
            };
            if pending.token != token {
                return;
            }
            if !crate::rune_ui::capture_capsule::hud::enabled() {
                transport::clear_pending_open_if(token);
                return;
            }
            if allowed {
                let _ = send_to_worker(Command::OpenPending { token });
            } else {
                tracing::info!(
                    code = "hud_needs_screen_recording",
                    "recording HUD needs Screen Recording"
                );
                crate::capture_host::report_screenshot_permission(
                    CaptureNeed::ScreenRecording,
                    true,
                );
            }
        });
    match spawned {
        Ok(_) => true,
        Err(error) => {
            tracing::warn!(%error, "could not start recording HUD permission check");
            false
        }
    }
}

/// Interactive entries start with an empty area unless given an explicit mode.
pub(crate) fn open(entry: HudEntry, target: Option<RecordKind>) -> bool {
    if !crate::rune_ui::capture_capsule::hud::enabled() || !INSTALLED.load(Ordering::Acquire) {
        return false;
    }
    if transport::session_active() {
        return true;
    }
    if crate::capture_host::snapshot().recording.is_some() {
        return false;
    }
    let token = transport::begin_request();
    if scrawl_capture::capture::screen_capture_usable(false) {
        return send_to_worker(Command::Open {
            token,
            entry,
            target,
        });
    }
    transport::set_pending_open(PendingRequest::Open { entry, target }, token);
    if begin_permission_check(token) {
        true
    } else {
        transport::clear_pending_open_if(token);
        false
    }
}

/// Start a ready selected target directly, preserving its exact area, window,
/// or global display. A granted fast-path request opens the HUD with that
/// selection and immediately issues Start, which waits only for the host
/// overlay's private-window exclusion acknowledgement. A missing Screen
/// Recording grant keeps the exact target pending for `resume_after_permission`.
pub(crate) fn start_direct(target: CaptureTarget) -> bool {
    if !crate::rune_ui::capture_capsule::hud::enabled() || !INSTALLED.load(Ordering::Acquire) {
        return false;
    }
    if transport::session_recording() || transport::session_processing() {
        return true;
    }
    if crate::capture_host::snapshot().recording.is_some() {
        return false;
    }
    let target = environment::canonical_target(target);
    if !environment::target_is_ready(target) {
        return false;
    }
    let token = transport::begin_request();
    if scrawl_capture::capture::screen_capture_usable(false) {
        return send_to_worker(Command::OpenDirect { token, target });
    }
    transport::set_pending_open(PendingRequest::Direct { target }, token);
    if begin_permission_check(token) {
        true
    } else {
        transport::clear_pending_open_if(token);
        false
    }
}

/// Record-hotkey bridge. An active HUD session consumes the press first,
/// without checking product gates, so stop stays available if labs turn off.
/// Idle opens the HUD when enabled and no other capture is recording;
/// otherwise returns false so legacy paths continue.
pub(crate) fn record_hotkey() -> bool {
    if transport::session_active() {
        let _ = send_to_worker(Command::Hotkey);
        return true;
    }
    if !crate::rune_ui::capture_capsule::hud::enabled() {
        return false;
    }
    if crate::capture_host::snapshot().recording.is_some() {
        return false;
    }
    open(HudEntry::RecordHotkey, None)
}

/// Explicit stop bridge: sends Finish immediately for an active recording
/// without the hotkey debounce. Returns false when no HUD recording is active.
pub(crate) fn stop() -> bool {
    if !transport::session_recording() {
        return false;
    }
    send_to_worker(Command::Stop)
}

/// Resume a recording request refused for missing Screen Recording when the
/// permission helper returns once granted. `Some(true)` resumes or confirms an
/// active request, `Some(false)` keeps waiting, and `None` leaves legacy paths
/// when no HUD request is pending or the gate is off.
pub(crate) fn resume_after_permission() -> Option<bool> {
    let Some(pending) = transport::pending_open() else {
        return transport::session_active().then_some(true);
    };
    if !crate::rune_ui::capture_capsule::hud::enabled() {
        transport::clear_pending_open_if(pending.token);
        return None;
    }
    if !transport::is_latest_request(pending.token) {
        transport::clear_pending_open_if(pending.token);
        return Some(transport::session_active());
    }
    if transport::session_active() {
        transport::clear_pending_open_if(pending.token);
        return Some(true);
    }
    if !scrawl_capture::capture::screen_capture_usable(false) {
        crate::capture_host::report_screenshot_permission(CaptureNeed::ScreenRecording, true);
        return Some(false);
    }
    Some(send_to_worker(Command::OpenPending {
        token: pending.token,
    }))
}

/// Terminal worker acknowledgement for a live HUD command. Bounded and
/// non-blocking; a full queue logs a static code and the controller timeout
/// turns the silence into a visible error.
pub(crate) fn ack(ack: HudAck) {
    transport::send_ack(ack);
}

/// Complete post-stop delivery for a HUD session. The controller closes the
/// Processing HUD only for this exact session; stale ids are ignored. Sent
/// reliably so a full command queue can never leave the Processing pill stuck.
pub(crate) fn delivery_finished(session_id: u64, result: Result<(), HudError>) {
    let _ = send_to_worker_blocking(Command::Delivery { session_id, result });
}

/// Bounded worker status/level sender for capture workers. Frames carry a
/// session and generation and are fenced by the controller.
pub(crate) fn notices() -> SyncSender<HudStatus> {
    transport::notices()
}

/// Reload Screenshots settings into the active session and re-synchronize
/// click, key, and draw visibility. Returns false when the controller is not
/// running or the bounded command queue is full.
pub(crate) fn settings_changed() -> bool {
    if !worker_running() {
        return false;
    }
    transport::send_command(Command::SettingsChanged)
}

/// Finish the active effects session at `stop_host_ns` and return its
/// sanitized [`EffectsData`] for staging. A bounded command round-trip keeps
/// it safe off the event-loop thread.
pub(crate) fn finish_effects(session_id: u64, stop_host_ns: u64) -> Option<EffectsData> {
    if !worker_running() {
        return transport::take_finished_effects(session_id);
    }
    let (reply, reply_rx) = mpsc::sync_channel::<Option<EffectsData>>(1);
    if !transport::send_command(Command::FinishEffects {
        session_id,
        stop_host_ns,
        reply,
    }) {
        return transport::take_finished_effects(session_id);
    }
    match reply_rx.recv_timeout(Duration::from_secs(2)) {
        Ok(Some(data)) => Some(data),
        Ok(None) | Err(_) => transport::take_finished_effects(session_id),
    }
}

/// Take [`EffectsData`] the bridge finished automatically on the terminal
/// Finished acknowledgement when `finish_effects` was not called first.
pub(crate) fn take_effects(session_id: u64) -> Option<EffectsData> {
    transport::take_finished_effects(session_id)
}

static HUD_INPUT: OnceLock<HudInputState> = OnceLock::new();

/// Shared effects input state for the overlay's interactive hit regions, key
/// focus, and composition. The overlay host updates this handle with the
/// actual `OverlayInput::Regions` bounds in global top-left points and focus
/// state.
pub(crate) fn hud_input() -> HudInputState {
    HUD_INPUT.get_or_init(HudInputState::default).clone()
}

pub(super) fn should_route_live_escape(eligible: bool, focused: bool) -> bool {
    eligible && !focused
}

/// Escape while the HUD owns an active draw or discard-confirmation
/// interaction and the native overlay is not already receiving the key.
/// Normal recording leaves bare Escape with the recorded application.
pub(crate) fn live_escape() -> bool {
    let Some(epoch) = transport::session_epoch() else {
        return false;
    };
    if !should_route_live_escape(transport::session_live_escape(), hud_input().focused()) {
        return false;
    }
    let overlay = OVERLAY
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    overlay.is_some_and(|overlay| overlay.live_escape(epoch.session_id, epoch.generation))
}

pub(crate) fn is_open() -> bool {
    transport::session_active()
}

pub(crate) fn is_recording() -> bool {
    transport::session_recording()
}

/// Stop the controller worker and release preview, effects, and window
/// registration. Returns false when nothing was installed or running.
pub(crate) fn shutdown() -> bool {
    let (handle, pending) = {
        let mut worker = WORKER.lock().unwrap_or_else(|error| error.into_inner());
        (worker.handle.take(), worker.pending.take())
    };
    let installed = INSTALLED.swap(false, Ordering::AcqRel);
    if handle.is_none() && pending.is_none() && !installed {
        return false;
    }
    if let Some(mut pending) = pending {
        pending.cleanup();
    }
    if let Some(handle) = handle {
        let _ = transport::send_command(Command::Shutdown);
        if handle.thread().id() != std::thread::current().id() {
            let _ = handle.join();
        }
    }
    OVERLAY
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    transport::update_session_state(None, None);
    transport::reset_requests();
    true
}
