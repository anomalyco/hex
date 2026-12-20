//! Process-wide bridge between the existing session event tap and the
//! bounded HUD-effects worker.
//!
//! The tap thread does not wait on the worker: it evaluates the key policy
//! synchronously (buffering no unsanitized key data), converts pointer
//! positions to selection-local clipped points, and `try_send`s
//! already-sanitized inputs into a bounded channel. A single worker owns the
//! recorder state machine and publishes a bounded live feed for Rune's overlay.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};
use std::thread::{self, JoinHandle};

use crate::audio::CaptureInstant;

use super::geometry::SelectionRect;
use super::host::HostChecks;
use super::live::LiveFeed;
use super::model::*;
use super::recorder::{RecorderConfig, RecorderCore, SanitizedInput};

mod tap;
#[cfg(test)]
pub(crate) use tap::{matches_shortcuts, submit_draw_pointer};
pub(crate) use tap::{
    submit_stroke, tap_clear_composition, tap_click, tap_disabled, tap_flags, tap_key_down,
    tap_key_up, tap_modifiers, tap_pointer_sample,
};

/// Bits cached in an atomic for the event-tap fast path.
pub(crate) const TAP_CLICKS: u8 = 1 << 0;
pub(crate) const TAP_KEYS: u8 = 1 << 1;
pub(crate) const TAP_DRAWING: u8 = 1 << 2;
pub(crate) const TAP_DRAW: u8 = 1 << 3;

const NO_STOP: u64 = u64::MAX;

/// Everything host wiring supplies to start recording effects for one take.
/// `start_host_ns` must be on the same host Mach-nanosecond clock as event
/// timestamps (`CaptureInstant::as_nanos`) and the engine start ack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BeginConfig {
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
    pub(crate) start_host_ns: u64,
    pub(crate) target: [f32; 4],
    pub(crate) clicks: bool,
    pub(crate) keys: bool,
    /// Drawing layer gate for the take. Host HUD wiring sets this true for a
    /// HUD take so Shift ink and the live Draw control can record; setting it
    /// false drops all ink and Draw pointer input.
    pub(crate) drawing: bool,
    /// Whether Shift was already held when the take started (for example a
    /// shortcut chord), which awaits a full release before Shift ink.
    pub(crate) shift_held_at_start: bool,
    /// Whether Shift ink is sampled from the session event tap. Host wiring
    /// that forwards Rune's `Body::Stroke` (both Draw and timed Shift ink)
    /// through [`submit_stroke`] should set this false to avoid duplicate ink.
    pub(crate) tap_shift_ink: bool,
}

impl BeginConfig {
    fn mask(self) -> EffectMask {
        EffectMask {
            clicks: self.clicks,
            keys: self.keys,
            drawing: self.drawing,
        }
    }
}

fn bits_for(mask: EffectMask, draw: bool) -> u8 {
    (if mask.clicks { TAP_CLICKS } else { 0 })
        | (if mask.keys { TAP_KEYS } else { 0 })
        | (if mask.drawing { TAP_DRAWING } else { 0 })
        | (if draw { TAP_DRAW } else { 0 })
}

fn host_now_ns() -> u64 {
    CaptureInstant::now().as_nanos()
}

struct Shared {
    session_id: u64,
    generation: u64,
    start_host_ns: u64,
    selection: SelectionRect,
    enabled: AtomicU8,
    live: AtomicBool,
    stop_at: AtomicU64,
    queue_dropped: AtomicU64,
    /// Conservative dead-key/marked-text guard for key labels; cleared by a
    /// mouse down, layer/session reset, or consumed by the next fresh key.
    key_guard: AtomicBool,
    /// Tap shift-ink source gate (false when Rune overlay supplies strokes).
    tap_shift_ink: AtomicBool,
    feed: Mutex<LiveFeed>,
    host: Arc<dyn HostChecks>,
}

impl Shared {
    fn stop_host_ns(&self) -> Option<u64> {
        let stop = self.stop_at.load(Ordering::Acquire);
        (stop != NO_STOP).then_some(stop)
    }

    fn enabled_bits(&self) -> u8 {
        self.enabled.load(Ordering::Acquire)
    }
}

enum WorkerCommand {
    Input {
        input: SanitizedInput,
        now_ns: u64,
    },
    SetEnabled {
        mask: EffectMask,
        now_ns: u64,
        ack: SyncSender<()>,
    },
    SetDraw {
        on: bool,
        now_ns: u64,
        ack: SyncSender<()>,
    },
    Stroke {
        host_ns: u64,
        ttl_ms: u64,
        points: Vec<[f64; 2]>,
        now_ns: u64,
    },
    Stop {
        stop_host_ns: u64,
        result: SyncSender<EffectsData>,
    },
    Abort,
}

struct SessionInner {
    shared: Arc<Shared>,
    sender: SyncSender<WorkerCommand>,
    worker: Mutex<Option<JoinHandle<()>>>,
    closed: AtomicBool,
}

static ACTIVE: LazyLock<RwLock<Weak<SessionInner>>> = LazyLock::new(|| RwLock::new(Weak::new()));
static ACTIVE_FLAGS: AtomicU8 = AtomicU8::new(0);

pub(crate) fn owns_session(session_id: u64) -> bool {
    active().is_some_and(|session| session.shared.session_id == session_id)
}

fn active() -> Option<Arc<SessionInner>> {
    ACTIVE
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .upgrade()
}

fn is_active_session(inner: &SessionInner) -> bool {
    active().is_some_and(|current| std::ptr::eq(Arc::as_ptr(&current), inner))
}

fn clear_active_if(inner: &SessionInner) {
    let mut slot = ACTIVE.write().unwrap_or_else(|error| error.into_inner());
    if slot
        .upgrade()
        .is_some_and(|current| std::ptr::eq(Arc::as_ptr(&current), inner))
    {
        *slot = Weak::new();
        ACTIVE_FLAGS.store(0, Ordering::Release);
    }
}

impl SessionInner {
    fn is_live(&self) -> bool {
        self.shared.live.load(Ordering::Acquire) && !self.closed.load(Ordering::Acquire)
    }

    fn try_send(&self, command: WorkerCommand) -> bool {
        match self.sender.try_send(command) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.shared.queue_dropped.fetch_add(1, Ordering::Relaxed);
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    fn try_send_input(&self, input: SanitizedInput) -> bool {
        if !self.is_live() {
            return false;
        }
        if let Some(stop) = self.shared.stop_host_ns()
            && input.host_ns().is_some_and(|host_ns| host_ns > stop)
        {
            return false;
        }
        self.try_send(WorkerCommand::Input {
            input,
            now_ns: host_now_ns(),
        })
    }

    fn set_enabled(&self, mask: EffectMask) -> bool {
        if !self.is_live() {
            return false;
        }
        let draw = self.shared.enabled_bits() & TAP_DRAW != 0;
        let bits = bits_for(mask, draw);
        if !mask.keys {
            self.shared.key_guard.store(false, Ordering::Release);
        }
        self.shared.enabled.store(bits, Ordering::Release);
        if is_active_session(self) {
            ACTIVE_FLAGS.store(bits, Ordering::Release);
        }
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self
            .sender
            .send(WorkerCommand::SetEnabled {
                mask,
                now_ns: host_now_ns(),
                ack: ack_tx,
            })
            .is_err()
        {
            return false;
        }
        let _ = ack_rx.recv();
        true
    }

    fn set_draw(&self, on: bool) -> bool {
        if !self.is_live() {
            return false;
        }
        let mut bits = self.shared.enabled_bits();
        if on {
            bits |= TAP_DRAW;
        } else {
            bits &= !TAP_DRAW;
        }
        self.shared.enabled.store(bits, Ordering::Release);
        if is_active_session(self) {
            ACTIVE_FLAGS.store(bits, Ordering::Release);
        }
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self
            .sender
            .send(WorkerCommand::SetDraw {
                on,
                now_ns: host_now_ns(),
                ack: ack_tx,
            })
            .is_err()
        {
            return false;
        }
        let _ = ack_rx.recv();
        true
    }

    fn join_worker(&self) {
        if let Some(handle) = self
            .worker
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }

    fn fallback_data(&self, stop_host_ns: u64) -> EffectsData {
        let bits = self.shared.enabled_bits();
        let mask = EffectMask {
            clicks: bits & TAP_CLICKS != 0,
            keys: bits & TAP_KEYS != 0,
            drawing: bits & TAP_DRAWING != 0,
        };
        EffectsData {
            version: EFFECTS_SCHEMA_VERSION,
            session_id: self.shared.session_id,
            generation: self.shared.generation,
            start_host_ns: self.shared.start_host_ns,
            stop_host_ns: stop_host_ns.max(self.shared.start_host_ns),
            target: self.shared.selection,
            enabled: mask,
            captured: EffectMask {
                clicks: mask.clicks,
                keys: mask.keys,
                drawing: false,
            },
            dropped: DroppedCounts {
                queue: self.shared.queue_dropped.load(Ordering::Relaxed),
                ..DroppedCounts::default()
            },
            clicks: Vec::new(),
            keys: Vec::new(),
            strokes: Vec::new(),
        }
    }

    fn finish(self: &Arc<Self>, stop_host_ns: u64) -> EffectsData {
        if self.closed.swap(true, Ordering::AcqRel) {
            return self.fallback_data(stop_host_ns);
        }
        self.shared.live.store(false, Ordering::Release);
        self.shared.stop_at.store(stop_host_ns, Ordering::Release);
        clear_active_if(self);
        let (result_tx, result_rx) = mpsc::sync_channel(1);
        let data = if self
            .sender
            .send(WorkerCommand::Stop {
                stop_host_ns,
                result: result_tx,
            })
            .is_ok()
        {
            result_rx
                .recv()
                .unwrap_or_else(|_| self.fallback_data(stop_host_ns))
        } else {
            self.fallback_data(stop_host_ns)
        };
        self.join_worker();
        self.shared
            .feed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        data
    }

    fn abort(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.shared.live.store(false, Ordering::Release);
        clear_active_if(self);
        let _ = self.sender.send(WorkerCommand::Abort);
        self.join_worker();
        self.shared
            .feed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
}

/// Owner handle for one take's effects session. Dropping it without calling
/// [`finish`](Self::finish) aborts the worker and clears the active tap gate.
pub(crate) struct EffectsSession {
    inner: Arc<SessionInner>,
    closed: bool,
}

impl EffectsSession {
    /// Applies the current per-take layer mask. Hiding a tile disables its
    /// capture immediately; enabling never happens implicitly. `drawing`
    /// gates ink/Draw capture for the live take.
    pub(crate) fn set_enabled(&self, clicks: bool, keys: bool, drawing: bool) -> bool {
        self.inner.set_enabled(EffectMask {
            clicks,
            keys,
            drawing,
        })
    }

    /// Live Draw toggle. Turning it off finalizes an active persistent stroke.
    pub(crate) fn set_draw(&self, on: bool) -> bool {
        self.inner.set_draw(on)
    }

    pub(crate) fn finish(mut self, stop_host_ns: u64) -> EffectsData {
        self.closed = true;
        self.inner.finish(stop_host_ns)
    }
}

impl Drop for EffectsSession {
    fn drop(&mut self) {
        if !self.closed {
            self.inner.abort();
        }
    }
}

/// Starts recording sanitized effects for one active take. Fails if a target
/// is invalid or another live effects session already owns the tap gate.
pub(crate) fn begin_session(
    config: BeginConfig,
    host: Arc<dyn HostChecks>,
) -> Result<EffectsSession, EffectsError> {
    let selection = SelectionRect::from_frame(config.target).ok_or(EffectsError::InvalidTarget)?;
    let mask = config.mask();
    let shared = Arc::new(Shared {
        session_id: config.session_id,
        generation: config.generation,
        start_host_ns: config.start_host_ns,
        selection,
        enabled: AtomicU8::new(bits_for(mask, false)),
        live: AtomicBool::new(true),
        stop_at: AtomicU64::new(NO_STOP),
        queue_dropped: AtomicU64::new(0),
        key_guard: AtomicBool::new(false),
        tap_shift_ink: AtomicBool::new(config.tap_shift_ink),
        feed: Mutex::new(LiveFeed::default()),
        host,
    });
    let core = RecorderCore::new(RecorderConfig {
        session_id: config.session_id,
        generation: config.generation,
        start_host_ns: config.start_host_ns,
        selection,
        enabled: mask,
        shift_held_at_start: config.shift_held_at_start,
    });
    let (sender, receiver) = mpsc::sync_channel::<WorkerCommand>(QUEUE_CAPACITY);
    let worker_shared = Arc::clone(&shared);
    // Spawn outside the active-session lock so the event-tap fast path never
    // waits on thread creation. The session is not visible to the tap until
    // the short install critical section below; events before install are
    // dropped fail-closed.
    let handle = thread::Builder::new()
        .spawn(move || run_worker(worker_shared, core, receiver))
        .map_err(|_| EffectsError::WorkerUnavailable)?;
    let inner = Arc::new(SessionInner {
        shared,
        sender,
        worker: Mutex::new(Some(handle)),
        closed: AtomicBool::new(false),
    });
    let installed = {
        let mut slot = ACTIVE.write().unwrap_or_else(|error| error.into_inner());
        if slot.upgrade().is_some_and(|current| current.is_live()) {
            false
        } else {
            *slot = Arc::downgrade(&inner);
            ACTIVE_FLAGS.store(bits_for(mask, false), Ordering::Release);
            true
        }
    };
    if !installed {
        inner.abort();
        return Err(EffectsError::AlreadyActive);
    }
    Ok(EffectsSession {
        inner,
        closed: false,
    })
}

fn run_worker(shared: Arc<Shared>, mut core: RecorderCore, receiver: Receiver<WorkerCommand>) {
    while let Ok(command) = receiver.recv() {
        match command {
            WorkerCommand::Input { input, now_ns } => {
                if let Some(stop) = shared.stop_host_ns()
                    && input.host_ns().is_some_and(|host_ns| host_ns > stop)
                {
                    continue;
                }
                apply_with_live(&shared, &mut core, now_ns, |core| {
                    core.ingest(input, now_ns)
                });
            }
            WorkerCommand::SetEnabled { mask, now_ns, ack } => {
                if shared.live.load(Ordering::Acquire) {
                    apply_with_live(&shared, &mut core, now_ns, |core| core.set_enabled(mask));
                }
                let _ = ack.send(());
            }
            WorkerCommand::SetDraw { on, now_ns, ack } => {
                if shared.live.load(Ordering::Acquire) {
                    apply_with_live(&shared, &mut core, now_ns, |core| core.set_draw(on, now_ns));
                }
                let _ = ack.send(());
            }
            WorkerCommand::Stroke {
                host_ns,
                ttl_ms,
                points,
                now_ns,
            } => {
                if let Some(stop) = shared.stop_host_ns()
                    && host_ns > stop
                {
                    continue;
                }
                apply_with_live(&shared, &mut core, now_ns, |core| {
                    core.ingest_finished_stroke(host_ns, ttl_ms, points, now_ns);
                });
            }
            WorkerCommand::Stop {
                stop_host_ns,
                result,
            } => {
                let mut data = core.finish(stop_host_ns);
                data.dropped
                    .add_queue(shared.queue_dropped.load(Ordering::Relaxed));
                let _ = result.send(data);
                return;
            }
            WorkerCommand::Abort => return,
        }
    }
}

fn apply_with_live(
    shared: &Shared,
    core: &mut RecorderCore,
    now_ns: u64,
    op: impl FnOnce(&mut RecorderCore),
) {
    let clicks_before = core.click_count();
    let keys_before = core.key_count();
    let strokes_before = core.stroke_count();
    op(core);
    let mut feed = shared
        .feed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for click in core.clicks_since(clicks_before) {
        feed.push_click(*click, now_ns);
    }
    for key in core.keys_since(keys_before) {
        feed.push_key(key.clone(), now_ns);
    }
    for stroke in core.strokes_since(strokes_before) {
        feed.push_stroke(stroke.clone(), now_ns);
    }
    let (shift, draw) = core.active_live_strokes();
    feed.set_active(shift, draw);
}

/// Live feed for the current take, for the Rune overlay without holding the
/// session handle.
pub(crate) fn active_live(now_host_ns: u64) -> Option<LiveEffects> {
    let session = active()?;
    if !session.shared.live.load(Ordering::Acquire) {
        return None;
    }
    Some(live_snapshot(&session.shared, now_host_ns))
}

fn live_snapshot(shared: &Shared, now_host_ns: u64) -> LiveEffects {
    let mut live = shared
        .feed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .snapshot(now_host_ns);
    let bits = shared.enabled_bits();
    if bits & TAP_CLICKS == 0 {
        live.clicks.clear();
    }
    if bits & TAP_KEYS == 0 {
        live.keys.clear();
    }
    if bits & TAP_DRAWING == 0 {
        live.strokes.clear();
    }
    live
}
