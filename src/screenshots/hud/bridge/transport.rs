//! Bounded channels and window-registration state shared by the public HUD
//! bridge functions and the single event-loop thread. No queue is unbounded.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Mutex, OnceLock};

use crate::app_settings::RecordKind;
use crate::capture_host::CaptureTarget;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAck, HudError, HudPhase, HudSnapshot, HudStatus,
};
use crate::screenshots::hud_effects::EffectsData;

use super::super::session::Epoch;
use super::super::state::HudEntry;

const COMMAND_CAPACITY: usize = 64;
const ACK_CAPACITY: usize = 64;
const NOTICE_CAPACITY: usize = 256;
const WAKE_CAPACITY: usize = 1;
const DELIVERY_CAPACITY: usize = 64;

pub(super) enum Command {
    Open {
        token: u64,
        entry: HudEntry,
        target: Option<RecordKind>,
    },
    OpenDirect {
        token: u64,
        target: CaptureTarget,
    },
    OpenPending {
        token: u64,
    },
    Hotkey,
    Stop,
    SettingsChanged,
    FinishEffects {
        session_id: u64,
        stop_host_ns: u64,
        reply: SyncSender<Option<EffectsData>>,
    },
}

pub(super) struct Receivers {
    pub(super) commands: Receiver<Command>,
    pub(super) acks: Receiver<HudAck>,
    pub(super) notices: Receiver<HudStatus>,
    pub(super) wake: Receiver<()>,
}

pub(super) struct Transport {
    pub(super) commands: SyncSender<Command>,
    pub(super) acks: SyncSender<HudAck>,
    pub(super) notices: SyncSender<HudStatus>,
    wake: SyncSender<()>,
    command_rx: Mutex<Option<Receiver<Command>>>,
    ack_rx: Mutex<Option<Receiver<HudAck>>>,
    notice_rx: Mutex<Option<Receiver<HudStatus>>>,
    wake_rx: Mutex<Option<Receiver<()>>>,
}

static TRANSPORT: OnceLock<Transport> = OnceLock::new();

fn build_transport() -> Transport {
    let (commands, command_rx) = mpsc::sync_channel(COMMAND_CAPACITY);
    let (acks, ack_rx) = mpsc::sync_channel(ACK_CAPACITY);
    let (notices, notice_rx) = mpsc::sync_channel(NOTICE_CAPACITY);
    let (wake, wake_rx) = mpsc::sync_channel(WAKE_CAPACITY);
    Transport {
        commands,
        acks,
        notices,
        wake,
        command_rx: Mutex::new(Some(command_rx)),
        ack_rx: Mutex::new(Some(ack_rx)),
        notice_rx: Mutex::new(Some(notice_rx)),
        wake_rx: Mutex::new(Some(wake_rx)),
    }
}

fn transport() -> &'static Transport {
    TRANSPORT.get_or_init(build_transport)
}

pub(super) fn take_receivers() -> Option<Receivers> {
    let transport = transport();
    let commands = transport
        .command_rx
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()?;
    let acks = transport
        .ack_rx
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()?;
    let notices = transport
        .notice_rx
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()?;
    let wake = transport
        .wake_rx
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()?;
    Some(Receivers {
        commands,
        acks,
        notices,
        wake,
    })
}

static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static DELIVERIES: Mutex<VecDeque<(u64, Result<(), HudError>)>> = Mutex::new(VecDeque::new());

pub(super) fn wake() {
    let _ = transport().wake.try_send(());
}

pub(super) fn reset_shutdown() {
    SHUTDOWN.store(false, Ordering::Release);
}

pub(super) fn request_shutdown() {
    SHUTDOWN.store(true, Ordering::Release);
    wake();
}

pub(super) fn shutdown_requested() -> bool {
    SHUTDOWN.load(Ordering::Acquire)
}

/// Queue post-stop delivery completion off the bounded command queue so a
/// full queue or sleeping controller can never block the Rune main thread;
/// coalesces by session ID and keeps the newest `DELIVERY_CAPACITY` entries.
pub(super) fn send_delivery(session_id: u64, result: Result<(), HudError>) {
    {
        let mut deliveries = DELIVERIES.lock().unwrap_or_else(|error| error.into_inner());
        if let Some((_, stored)) = deliveries
            .iter_mut()
            .find(|(stored_id, _)| *stored_id == session_id)
        {
            *stored = result;
        } else {
            while deliveries.len() >= DELIVERY_CAPACITY {
                deliveries.pop_front();
            }
            deliveries.push_back((session_id, result));
        }
    }
    wake();
}

pub(super) fn drain_deliveries() -> Vec<(u64, Result<(), HudError>)> {
    let mut deliveries = DELIVERIES.lock().unwrap_or_else(|error| error.into_inner());
    deliveries.drain(..).collect()
}

pub(super) fn has_deliveries() -> bool {
    !DELIVERIES
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_empty()
}

pub(super) fn send_command(command: Command) -> bool {
    let transport = transport();
    let sent = transport.commands.try_send(command).is_ok();
    if !sent {
        tracing::warn!(code = "hud_bridge_busy", "recording HUD is busy");
    }
    wake();
    sent
}

/// Sends a command that must never be dropped even when the bounded queue is
/// full, waking the controller before waiting so a sleeping loop can make room.
#[allow(
    dead_code,
    reason = "kept for future critical HUD commands; delivery has its own queue"
)]
pub(super) fn send_command_blocking(command: Command) -> bool {
    let transport = transport();
    wake();
    let sent = send_reliably(&transport.commands, command);
    if !sent {
        tracing::warn!(
            code = "hud_bridge_closed",
            "recording HUD controller is not running"
        );
    }
    wake();
    sent
}

#[allow(
    dead_code,
    reason = "used by send_command_blocking and transport tests"
)]
fn send_reliably<T>(commands: &SyncSender<T>, command: T) -> bool {
    match commands.try_send(command) {
        Ok(()) => true,
        Err(mpsc::TrySendError::Full(command)) => commands.send(command).is_ok(),
        Err(mpsc::TrySendError::Disconnected(_)) => false,
    }
}

pub(super) fn send_ack(ack: HudAck) {
    let transport = transport();
    if transport.acks.try_send(ack).is_err() {
        tracing::warn!(
            code = "hud_bridge_ack_full",
            "recording HUD acknowledgement queue is full"
        );
    }
    wake();
}

pub(super) fn notices() -> SyncSender<HudStatus> {
    transport().notices.clone()
}

/// Shared live session facts for synchronous entry-point decisions.
pub(super) static SESSION_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
pub(super) static SESSION_RECORDING: AtomicBool = AtomicBool::new(false);
pub(super) static SESSION_PROCESSING: AtomicBool = AtomicBool::new(false);
pub(super) static SESSION_LIVE_ESCAPE: AtomicBool = AtomicBool::new(false);
pub(super) static SESSION_EPOCH: Mutex<Option<Epoch>> = Mutex::new(None);
static NEXT_REQUEST_TOKEN: AtomicU64 = AtomicU64::new(1);
static LATEST_REQUEST: AtomicU64 = AtomicU64::new(0);

pub(super) fn session_active() -> bool {
    SESSION_ACTIVE.load(Ordering::Acquire)
}

pub(super) fn session_recording() -> bool {
    SESSION_RECORDING.load(Ordering::Acquire)
}

pub(super) fn session_processing() -> bool {
    SESSION_PROCESSING.load(Ordering::Acquire)
}

pub(super) fn live_escape_allowed(snapshot: &HudSnapshot) -> bool {
    snapshot.phase == HudPhase::Recording && (snapshot.effects.draw || snapshot.confirming_discard)
}

pub(super) fn session_live_escape() -> bool {
    SESSION_LIVE_ESCAPE.load(Ordering::Acquire)
}

pub(super) fn session_epoch() -> Option<Epoch> {
    *SESSION_EPOCH
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub(super) fn update_session_state(snapshot: Option<&HudSnapshot>, epoch: Option<Epoch>) {
    let active = snapshot.is_some();
    let recording = snapshot.is_some_and(|snapshot| snapshot.phase == HudPhase::Recording);
    let processing = snapshot.is_some_and(|snapshot| snapshot.phase == HudPhase::Processing);
    SESSION_ACTIVE.store(active, Ordering::Release);
    let was_recording = SESSION_RECORDING.swap(recording, Ordering::AcqRel);
    SESSION_PROCESSING.store(processing, Ordering::Release);
    SESSION_LIVE_ESCAPE.store(snapshot.is_some_and(live_escape_allowed), Ordering::Release);
    *SESSION_EPOCH
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = if active { epoch } else { None };
    if was_recording != recording {
        crate::suppression::secure_input::reconcile_hotkeys();
    }
}

/// Starts a new request generation and drops any older pending request. The
/// latest token fences stale permission checks, worker commands, and resumed
/// requests.
pub(super) fn begin_request() -> u64 {
    let token = NEXT_REQUEST_TOKEN.fetch_add(1, Ordering::AcqRel) + 1;
    LATEST_REQUEST.store(token, Ordering::Release);
    *PENDING_OPEN
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = None;
    token
}

pub(super) fn is_latest_request(token: u64) -> bool {
    LATEST_REQUEST.load(Ordering::Acquire) == token
}

pub(super) fn reset_requests() {
    LATEST_REQUEST.store(0, Ordering::Release);
    *PENDING_OPEN
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = None;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PendingRequest {
    Open {
        entry: HudEntry,
        target: Option<RecordKind>,
    },
    Direct {
        target: CaptureTarget,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PendingOpen {
    pub(super) request: PendingRequest,
    pub(super) token: u64,
}

static PENDING_OPEN: Mutex<Option<PendingOpen>> = Mutex::new(None);
static FINISHED_EFFECTS: Mutex<VecDeque<(u64, EffectsData)>> = Mutex::new(VecDeque::new());

pub(super) fn set_pending_open(request: PendingRequest, token: u64) {
    *PENDING_OPEN
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(PendingOpen { request, token });
}

pub(super) fn pending_open() -> Option<PendingOpen> {
    *PENDING_OPEN
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub(super) fn take_pending_open(token: u64) -> Option<PendingOpen> {
    let mut pending = PENDING_OPEN
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if pending
        .as_ref()
        .is_some_and(|pending| pending.token == token)
    {
        pending.take()
    } else {
        None
    }
}

pub(super) fn clear_pending_open_if(token: u64) -> bool {
    let mut pending = PENDING_OPEN
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if pending
        .as_ref()
        .is_some_and(|pending| pending.token == token)
    {
        *pending = None;
        true
    } else {
        false
    }
}

pub(super) fn store_finished_effects(session_id: u64, data: EffectsData) {
    let mut finished = FINISHED_EFFECTS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    while finished.len() >= 4 {
        finished.pop_front();
    }
    finished.push_back((session_id, data));
}

pub(super) fn take_finished_effects(session_id: u64) -> Option<EffectsData> {
    let mut finished = FINISHED_EFFECTS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let index = finished
        .iter()
        .position(|(stored, _)| *stored == session_id)?;
    finished.remove(index).map(|(_, data)| data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_full_command_queue_still_delivers_a_required_command() {
        let (commands, received) = mpsc::sync_channel(1);
        commands.try_send(0_u64).unwrap();
        let consumer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            assert_eq!(received.try_recv().unwrap(), 0);
            assert_eq!(
                received.recv_timeout(Duration::from_secs(2)).unwrap(),
                1,
                "the required command waits for room instead of being dropped"
            );
        });
        assert!(send_reliably(&commands, 1_u64));
        consumer.join().unwrap();
    }

    #[test]
    fn a_closed_command_queue_reports_failure_without_hanging() {
        let (commands, received) = mpsc::sync_channel::<u64>(1);
        drop(received);
        assert!(!send_reliably(&commands, 1));
    }

    #[test]
    fn shutdown_and_delivery_never_wait_on_a_full_command_queue() {
        use std::time::Instant;

        reset_shutdown();
        let transport = transport();
        let received = transport
            .command_rx
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .expect("test owns the command receiver");
        for _ in 0..COMMAND_CAPACITY {
            assert!(transport.commands.try_send(Command::Hotkey).is_ok());
        }
        assert!(matches!(
            transport.commands.try_send(Command::Hotkey),
            Err(mpsc::TrySendError::Full(_))
        ));

        let started = Instant::now();
        send_delivery(u64::MAX - 1, Ok(()));
        assert!(started.elapsed() < Duration::from_millis(100));
        let deliveries = drain_deliveries();
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0].0, u64::MAX - 1);

        let started = Instant::now();
        request_shutdown();
        assert!(shutdown_requested());
        assert!(started.elapsed() < Duration::from_millis(100));
        reset_shutdown();
        assert!(!shutdown_requested());

        assert!(matches!(
            transport.commands.try_send(Command::Hotkey),
            Err(mpsc::TrySendError::Full(_))
        ));
        while received.try_recv().is_ok() {}
        *transport
            .command_rx
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(received);
    }
}
