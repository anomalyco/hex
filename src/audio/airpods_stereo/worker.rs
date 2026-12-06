//! The Stereo HFP worker: one lazily started thread that owns CoreAudio,
//! driven by a bounded command queue so route and sleep callbacks only ever
//! try to enqueue a command. It resolves Hex's current Bluetooth microphone
//! without opening a stream, reconciles whenever a command or its own cadence
//! wakes it, and parks on the queue with no timer while the lab is off.
//!
//! Stream openers wait for a bounded preparation reply; route and UI hooks
//! remain non-blocking. Quitting signals a shutdown and waits
//! for its bounded acknowledgement; toggling the lab off only flips
//! [`WANT_RUNNING`] and pokes the worker, which releases the headset and then
//! checks the flag again under [`WORKER`] so a fast off-then-on toggle keeps
//! the same thread instead of losing the restart.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::admission::{Admissions, InputLease};
use super::hal::CoreAudioHal;
use super::session::Session;
use super::state::{DesiredState, StereoController};
use super::traits::{BluetoothHal, HeadsetTarget};

static CANCELLED_OPEN: AtomicBool = AtomicBool::new(false);
static ADMISSIONS: LazyLock<Admissions> = LazyLock::new(Admissions::default);

const COMMAND_QUEUE: usize = 16;
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(1_500);

enum Command {
    Prepare {
        uid: String,
        upgrade: bool,
        deadline: Instant,
        reply: SyncSender<InputLease>,
    },
    Poke,
    NoteActivity,
    Shutdown(SyncSender<()>),
}

struct Worker {
    tx: SyncSender<Command>,
    join: JoinHandle<()>,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static RUNTIME_ACTIVE: AtomicBool = AtomicBool::new(false);
/// A worker thread is spawned and has not yet torn down.
static RUNNING: AtomicBool = AtomicBool::new(false);
/// The lab currently wants a running worker. Off only makes the worker exit
/// after its headset is released and the flag is still off.
static WANT_RUNNING: AtomicBool = AtomicBool::new(false);
/// App quit is in progress: every reconcile is abandoned for a release.
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
/// Distinguishes workers so an exiting thread never clears the state of a
/// newer one that a quick toggle already spawned.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Enables the Stereo HFP runtime once the desktop app has loaded settings
/// and reconciles immediately if the lab is already on.
pub(super) fn start() {
    RUNTIME_ACTIVE.store(true, Ordering::Release);
    reconcile();
}

/// Starts the worker and asks it to reconcile, but never when the lab is off
/// and no worker is running, and never outside a live desktop app launch.
pub(super) fn reconcile() {
    if !RUNTIME_ACTIVE.load(Ordering::Acquire) {
        return;
    }
    if super::lab_enabled() {
        WANT_RUNNING.store(true, Ordering::Release);
        start_and_poke();
    } else {
        stop();
    }
}

/// Serialize preparation with all background transitions. A queue timeout
/// fails this open (normal OpenFailed backoff), never opens into a late switch.
pub(super) fn before_open(uid: &str, upgrade: bool) -> color_eyre::Result<Option<InputLease>> {
    if !RUNTIME_ACTIVE.load(Ordering::Acquire) {
        return Ok(None);
    }
    if super::lab_enabled() {
        reconcile();
    }
    let Some(tx) = sender() else {
        return Ok(None);
    };
    let (reply, rx) = mpsc::sync_channel(1);
    let deadline = Instant::now() + Duration::from_secs(4);
    tx.try_send(Command::Prepare {
        uid: uid.to_owned(),
        upgrade,
        deadline,
        reply,
    })
    .map_err(|_| color_eyre::eyre::eyre!("Stereo HFP worker is busy"))?;
    rx.recv_timeout(Duration::from_secs(6))
        .map(Some)
        .map_err(|_| color_eyre::eyre::eyre!("Stereo HFP preparation did not finish"))
}

fn prepare(
    hal: &mut CoreAudioHal,
    controller: &mut StereoController<CoreAudioHal>,
    uid: &str,
    upgrade: bool,
    deadline: Instant,
    reply: SyncSender<InputLease>,
) {
    if Instant::now() >= deadline {
        return;
    }
    if !ADMISSIONS.active() && !super::is_dictating() && !crate::audio::idle_sleep::held() {
        let target = hal.find_headset_for_input_uid(uid);
        if upgrade
            && target
                .as_ref()
                .is_some_and(|target| target.stereo_hfp_capable)
        {
            controller.note_activity(Instant::now());
            loop {
                let desired = desired_state(target.clone());
                let stop = !desired.enabled || desired.away;
                controller.reconcile(hal, desired, Instant::now());
                if stop || controller.ready_for_open() {
                    break;
                }
                if Instant::now() >= deadline || SHUTTING_DOWN.load(Ordering::Acquire) {
                    controller.fallback(hal, Instant::now());
                    break;
                }
                super::traits::pause(Duration::from_millis(20));
            }
        } else {
            controller.fallback(hal, Instant::now());
        }
    }
    publish(controller);
    // A cancelled opener drops the returned guard, including send failures.
    let _ = reply.send(ADMISSIONS.grant());
}

/// Failed stream construction must unwind the upgrade too. Keep this pending
/// while another admitted stream records; the last stream's Drop wakes us.
pub(super) fn cancel_open() {
    CANCELLED_OPEN.store(true, Ordering::Release);
    poke();
}

/// A non-blocking wake. Does nothing unless the worker is running.
pub(super) fn poke() {
    if !RUNNING.load(Ordering::Acquire) {
        return;
    }
    if let Some(tx) = sender() {
        let _ = tx.try_send(Command::Poke);
    }
}

/// Resets the idle timeout when a dictation starts or ends.
pub(super) fn note_dictation_activity() {
    if !RUNNING.load(Ordering::Acquire) {
        return;
    }
    if let Some(tx) = sender() {
        let _ = tx.try_send(Command::NoteActivity);
    }
}

/// Releases synchronously for app quit, within the bounded wait. Never blocks
/// the queue: a full queue is left to the worker, which checks
/// [`SHUTTING_DOWN`] before every pass.
pub(super) fn shutdown_sync() {
    RUNTIME_ACTIVE.store(false, Ordering::Release);
    SHUTTING_DOWN.store(true, Ordering::Release);
    WANT_RUNNING.store(false, Ordering::Release);
    let mut acknowledged = false;
    if let Some(tx) = sender() {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if tx.try_send(Command::Shutdown(ack_tx)).is_ok() {
            acknowledged = ack_rx.recv_timeout(SHUTDOWN_TIMEOUT).is_ok();
        }
    }
    // Never hold the worker lock while joining: the worker takes it to remove
    // itself when it exits on its own.
    let finished = work_lock().take();
    if acknowledged && let Some(worker) = finished {
        let _ = worker.join.join();
    }
}

/// The quit path after the drain already ran [`shutdown_sync`]: signal the
/// worker without waiting, so the exit watchdog can end the process even if a
/// release is still finishing.
pub(super) fn shutdown_best_effort() {
    SHUTTING_DOWN.store(true, Ordering::Release);
    WANT_RUNNING.store(false, Ordering::Release);
    if let Some(tx) = sender() {
        let _ = tx.try_send(Command::Poke);
    }
}

fn start_and_poke() {
    let mut slot = work_lock();
    if !RUNNING.load(Ordering::Acquire) {
        let finished = slot.take();
        drop(slot);
        if let Some(worker) = finished {
            let _ = worker.join.join();
        }
        slot = work_lock();
        if slot.is_none() {
            spawn(&mut slot);
        }
    }
    if let Some(worker) = slot.as_ref() {
        match worker.tx.try_send(Command::Poke) {
            Ok(()) | Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => {
                let finished = slot.take();
                drop(slot);
                if let Some(worker) = finished {
                    let _ = worker.join.join();
                }
                let mut slot = work_lock();
                spawn(&mut slot);
                if let Some(worker) = slot.as_ref() {
                    let _ = worker.tx.try_send(Command::Poke);
                }
            }
        }
    }
}

/// Asked to stop: only flips the flag and pokes. The worker releases the
/// headset and, if the flag is still off under the lock, clears its own slot
/// and exits; a restart that arrives first keeps it alive.
fn stop() {
    WANT_RUNNING.store(false, Ordering::Release);
    if !RUNNING.load(Ordering::Acquire) {
        return;
    }
    if let Some(tx) = sender() {
        let _ = tx.try_send(Command::Poke);
    }
}

fn spawn(slot: &mut Option<Worker>) {
    let (tx, rx) = mpsc::sync_channel(COMMAND_QUEUE);
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let spawned = thread::Builder::new()
        .name("hex-airpods-stereo".to_owned())
        .spawn(move || run_worker(rx, generation));
    match spawned {
        Ok(join) => {
            RUNNING.store(true, Ordering::Release);
            *slot = Some(Worker { tx, join });
        }
        Err(error) => {
            tracing::warn!(%error, "could not start the Stereo HFP worker");
        }
    }
}

fn sender() -> Option<SyncSender<Command>> {
    work_lock().as_ref().map(|worker| worker.tx.clone())
}

fn work_lock() -> MutexGuard<'static, Option<Worker>> {
    WORKER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn run_worker(rx: Receiver<Command>, generation: u64) {
    let _running = RunningGuard { generation };
    let mut session = Session {
        hal: CoreAudioHal::new(),
        controller: StereoController::new(),
    };
    let Session { hal, controller } = &mut session;
    publish(controller);
    let mut target: Option<HeadsetTarget> = None;
    let mut refresh_target = true;
    let mut next = Some(Instant::now());
    loop {
        let activity = match drain_pending(&rx, controller) {
            Pending::Shutdown(ack) => {
                controller.shutdown(hal);
                publish(controller);
                let _ = ack.send(());
                break;
            }
            Pending::Prepare {
                uid,
                upgrade,
                deadline,
                reply,
            } => {
                prepare(hal, controller, &uid, upgrade, deadline, reply);
                true
            }
            Pending::Activity(activity) => activity,
        };
        if activity {
            refresh_target = true;
            next = Some(Instant::now());
        }
        if SHUTTING_DOWN.load(Ordering::Acquire) {
            controller.shutdown(hal);
            publish(controller);
            break;
        }
        let command = match next {
            None => match rx.recv() {
                Ok(command) => Some(command),
                Err(_) => break,
            },
            Some(at) => {
                let wait = at.saturating_duration_since(Instant::now());
                match rx.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        };
        if let Some(command) = command {
            match command {
                Command::Prepare {
                    uid,
                    upgrade,
                    deadline,
                    reply,
                } => {
                    prepare(hal, controller, &uid, upgrade, deadline, reply);
                    refresh_target = true;
                }
                Command::Poke => refresh_target = true,
                Command::NoteActivity => {
                    controller.note_activity(Instant::now());
                    refresh_target = true;
                }
                Command::Shutdown(ack) => {
                    controller.shutdown(hal);
                    publish(controller);
                    let _ = ack.send(());
                    break;
                }
            }
        }
        if refresh_target
            || (target.is_none()
                && controller.engaged().is_some()
                && WANT_RUNNING.load(Ordering::Acquire)
                && super::lab_enabled())
        {
            // A cached miss gets a second look while an engaged headset waits
            // out the transient-enumeration grace; otherwise enumeration only
            // runs for a poke or an activity note.
            target = resolve_target(hal);
            refresh_target = false;
        }
        if SHUTTING_DOWN.load(Ordering::Acquire) {
            controller.shutdown(hal);
            publish(controller);
            break;
        }
        let desired = desired_state(target.clone());
        let enabled = desired.enabled;
        if !desired.recording && CANCELLED_OPEN.swap(false, Ordering::AcqRel) {
            controller.fallback(hal, Instant::now());
        }
        let wake = controller.reconcile(hal, desired, Instant::now());
        publish(controller);
        if should_exit(controller) {
            break;
        }
        next = if !enabled && super::lab_enabled() && WANT_RUNNING.load(Ordering::Acquire) {
            // A restart landed during the off pass; reconcile again at once
            // rather than waiting for a poke that a full queue could drop.
            Some(Instant::now())
        } else {
            wake.delay().map(|delay| Instant::now() + delay)
        };
    }
}

/// Commands already queued, with a shutdown taking precedence over a poke or
/// an activity note so quitting never waits behind them.
enum Pending {
    Prepare {
        uid: String,
        upgrade: bool,
        deadline: Instant,
        reply: SyncSender<InputLease>,
    },
    Activity(bool),
    Shutdown(SyncSender<()>),
}

fn drain_pending(
    rx: &Receiver<Command>,
    controller: &mut StereoController<impl BluetoothHal>,
) -> Pending {
    let mut activity = false;
    for command in rx.try_iter() {
        match command {
            Command::Prepare {
                uid,
                upgrade,
                deadline,
                reply,
            } => {
                return Pending::Prepare {
                    uid,
                    upgrade,
                    deadline,
                    reply,
                };
            }
            Command::Poke => activity = true,
            Command::NoteActivity => {
                controller.note_activity(Instant::now());
                activity = true;
            }
            Command::Shutdown(ack) => return Pending::Shutdown(ack),
        }
    }
    Pending::Activity(activity)
}

/// Whether a requested stop may drop this thread: yes only when the lab is
/// still off and the headset has been released. The second check happens
/// under the worker lock so an off-then-on toggle that lands mid-release keeps
/// the thread and its pending poke.
fn should_exit(controller: &StereoController<impl BluetoothHal>) -> bool {
    let wanted = WANT_RUNNING.load(Ordering::Acquire) || super::lab_enabled();
    if stop_action(wanted, controller.engaged().is_some()) != StopAction::Exit {
        return false;
    }
    let mut slot = work_lock();
    if WANT_RUNNING.load(Ordering::Acquire) || super::lab_enabled() {
        return false;
    }
    RUNNING.store(false, Ordering::Release);
    *slot = None;
    true
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StopAction {
    Stay,
    Exit,
}

fn stop_action(want_running: bool, engaged: bool) -> StopAction {
    if want_running || engaged {
        StopAction::Stay
    } else {
        StopAction::Exit
    }
}

/// Hex's current Bluetooth microphone: the input dictation resolves to,
/// named by the same stand-in rules Hex opens with, and mapped to its
/// CoreAudio UID. Never opens a stream.
fn resolve_target(hal: &CoreAudioHal) -> Option<HeadsetTarget> {
    let (_, selected) = crate::app_settings::microphone_selection();
    let name = crate::audio::open::bluetooth_idle_device(None, selected.as_deref())?;
    let uid = hal.bluetooth_input_uid_named(&name)?;
    hal.find_headset_for_input_uid(&uid)
}

fn desired_state(target: Option<HeadsetTarget>) -> DesiredState {
    let enabled = super::lab_enabled() && WANT_RUNNING.load(Ordering::Acquire);
    DesiredState {
        enabled,
        away: crate::audio::system_idle::released(),
        release_while_idle: crate::app_settings::microphone_policy().release_while_idle
            && !crate::audio::idle_sleep::held(),
        recording: ADMISSIONS.active() || super::is_dictating() || crate::audio::idle_sleep::held(),
        target: if enabled { target } else { None },
    }
}

fn publish(controller: &StereoController<CoreAudioHal>) {
    let uid = controller
        .engaged()
        .map(|engaged| engaged.input_uid.clone());
    super::set_engaged_uid(uid);
}

struct RunningGuard {
    generation: u64,
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        // A newer worker (a fast off-then-on toggle) owns the published state;
        // an older thread exiting late must not clear it.
        if GENERATION.load(Ordering::Acquire) == self.generation {
            super::set_engaged_uid(None);
            RUNNING.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::traits::fake::FakeHal;
    use super::*;
    use std::sync::Mutex as TestMutex;

    /// These tests touch the process-wide worker flags, so they take turns.
    static GATE: TestMutex<()> = TestMutex::new(());

    fn controller() -> StereoController<FakeHal> {
        StereoController::new()
    }

    #[test]
    fn a_stop_exits_only_after_the_headset_is_released() {
        assert_eq!(stop_action(false, false), StopAction::Exit);
        assert_eq!(stop_action(false, true), StopAction::Stay);
    }

    #[test]
    fn a_quick_restart_beats_a_pending_stop() {
        assert_eq!(stop_action(false, false), StopAction::Exit);
        // Off-then-on: the worker re-reads the flag before clearing its slot.
        assert_eq!(stop_action(true, false), StopAction::Stay);
    }

    #[test]
    fn the_exit_gate_clears_and_then_yields_to_a_restart() {
        let _turn = GATE.lock().unwrap_or_else(|error| error.into_inner());
        let started = RUNNING.swap(false, Ordering::AcqRel);
        WANT_RUNNING.store(false, Ordering::Release);
        assert!(should_exit(&controller()));
        assert!(!RUNNING.load(Ordering::Acquire));

        // The restart flips the flag before the worker can clear its slot.
        RUNNING.store(true, Ordering::Release);
        WANT_RUNNING.store(true, Ordering::Release);
        assert!(!should_exit(&controller()));
        assert!(RUNNING.load(Ordering::Acquire));

        WANT_RUNNING.store(false, Ordering::Release);
        RUNNING.store(started, Ordering::Release);
    }

    #[test]
    fn a_queued_shutdown_wins_over_pending_pokes() {
        let (tx, rx) = mpsc::sync_channel(4);
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        tx.send(Command::Poke).unwrap();
        tx.send(Command::Shutdown(ack_tx)).unwrap();
        let mut controller = controller();
        match drain_pending(&rx, &mut controller) {
            Pending::Shutdown(ack) => ack.send(()).unwrap(),
            Pending::Prepare { .. } | Pending::Activity(_) => panic!("a queued shutdown must win"),
        }
        assert!(ack_rx.try_recv().is_ok());
    }
}
