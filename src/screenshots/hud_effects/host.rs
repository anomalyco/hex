//! Host-supplied focus, context, and private-window checks for HUD effects.
//!
//! The event-tap hook fails closed and must never wait on AppKit or the
//! window server. Host wiring may pass a custom [`HostChecks`] that reads
//! cached HUD focus/context/hit regions. [`SystemHostChecks`] samples the
//! existing frontmost-app and window-list state on a short-lived background
//! probe thread and the tap only reads the bounded snapshot; a stale snapshot
//! fails closed.
//!
//! System checks deliberately ignore HUD windows registered in the private
//! exclusion set (`scrawl_capture::capture::is_private_excluded`): the HUD is
//! a full-display transparent `OverlayInput::Regions` panel, so its raw window
//! bounds cover the whole screen even where clicks pass through. Blocking on
//! those bounds would drop every click in the recording. A click is blocked
//! only when the actual non-HUD window under the pointer is a real private
//! Hex surface (Capture History or a pinned screenshot). Host wiring should
//! wrap this check with the HUD's real `OverlayInput::Regions` hit regions and
//! focus state via [`HostChecks`].

use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const HOST_REFRESH_INTERVAL: Duration = Duration::from_millis(100);
const HOST_SNAPSHOT_MAX_AGE: Duration = Duration::from_millis(350);

/// Key-related host context. `context_known == false` drops every key.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct KeyHostContext {
    pub(crate) context_known: bool,
    pub(crate) hud_focused: bool,
    pub(crate) composition_active: bool,
}

/// Implemented by host wiring. Both calls happen on the event-tap thread while
/// the relevant effect is enabled, so implementations must be non-blocking
/// and must fail closed when they are unsure.
pub(crate) trait HostChecks: Send + Sync {
    fn key_context(&self) -> KeyHostContext;
    /// Whether a global pointer at `(global_x, global_y)` lands on a HUD
    /// control, a Hex overlay that owns the click, or a private Hex window.
    fn pointer_blocked(&self, global_x: f64, global_y: f64) -> bool;
}

/// Host-updated HUD input state for the Rune overlay's real hit regions and
/// key focus. Full-display transparent panels must report only their actual
/// interactive regions (`OverlayInput::Regions`: live-bar controls, setup
/// controls, or the armed ink selection), never the whole panel. Updates are
/// lock-cheap and safe to call from the UI/controller thread.
#[derive(Clone, Default)]
pub(crate) struct HudInputState {
    focused: Arc<AtomicBool>,
    composition: Arc<AtomicBool>,
    regions: Arc<RwLock<Vec<[f64; 4]>>>,
}

impl HudInputState {
    pub(crate) fn set_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Release);
    }

    pub(crate) fn set_composition_active(&self, active: bool) {
        self.composition.store(active, Ordering::Release);
    }

    /// Replaces the actual interactive HUD regions in global top-left points.
    pub(crate) fn set_hit_regions(&self, regions: Vec<[f64; 4]>) {
        *self
            .regions
            .write()
            .unwrap_or_else(|error| error.into_inner()) = regions;
    }

    pub(crate) fn focused(&self) -> bool {
        self.focused.load(Ordering::Acquire)
    }

    pub(crate) fn composition_active(&self) -> bool {
        self.composition.load(Ordering::Acquire)
    }

    pub(crate) fn hit(&self, global_x: f64, global_y: f64) -> bool {
        if !global_x.is_finite() || !global_y.is_finite() {
            return true;
        }
        self.regions
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .any(|region| point_in_bounds(*region, global_x, global_y))
    }
}

/// One cached on-screen window in front-to-back order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowHit {
    pub(crate) id: u32,
    pub(crate) bounds: [f64; 4],
    pub(crate) alpha: f64,
}

#[derive(Clone, Debug)]
struct SystemSnapshot {
    sampled_at: Option<Instant>,
    context: KeyHostContext,
    windows: Vec<WindowHit>,
}

pub(crate) fn snapshot_age_allowed(age: Duration) -> bool {
    age <= HOST_SNAPSHOT_MAX_AGE
}

impl SystemSnapshot {
    fn fresh(&self, now: Instant) -> bool {
        self.sampled_at
            .is_some_and(|at| snapshot_age_allowed(now.saturating_duration_since(at)))
    }
}

struct SystemCache {
    snapshot: Arc<RwLock<Arc<SystemSnapshot>>>,
    stop: Mutex<Option<Sender<()>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl SystemCache {
    fn start() -> Arc<Self> {
        Self::start_with(HOST_REFRESH_INTERVAL, sample_system_snapshot)
    }

    fn start_with(
        interval: Duration,
        sampler: impl Fn() -> SystemSnapshot + Send + 'static,
    ) -> Arc<Self> {
        let snapshot = Arc::new(RwLock::new(Arc::new(sampler())));
        let cache = Arc::new(Self {
            snapshot: Arc::clone(&snapshot),
            stop: Mutex::new(None),
            worker: Mutex::new(None),
        });
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        // Hold the snapshot shared separately from `SystemCache` so the worker
        // never forms an `Arc` cycle that keeps `Drop` from stopping it.
        let worker_snapshot: Weak<RwLock<Arc<SystemSnapshot>>> = Arc::downgrade(&snapshot);
        drop(snapshot);
        let handle = thread::Builder::new()
            .name("hex-hud-effects-host".into())
            .spawn(move || {
                loop {
                    match stop_rx.recv_timeout(interval) {
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                    let Some(snapshot) = worker_snapshot.upgrade() else {
                        return;
                    };
                    let next = Arc::new(sampler());
                    *snapshot.write().unwrap_or_else(|error| error.into_inner()) = next;
                }
            })
            .ok();
        *cache.stop.lock().unwrap_or_else(|error| error.into_inner()) = Some(stop_tx);
        *cache
            .worker
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = handle;
        cache
    }

    fn current(&self) -> Option<Arc<SystemSnapshot>> {
        let snapshot = self
            .snapshot
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        snapshot.fresh(Instant::now()).then_some(snapshot)
    }
}

impl Drop for SystemCache {
    fn drop(&mut self) {
        if let Some(stop) = self
            .stop
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = stop.send(());
        }
        if let Some(worker) = self
            .worker
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = worker.join();
        }
    }
}

fn sample_system_snapshot() -> SystemSnapshot {
    let frontmost = crate::dictation::context::frontmost_pid();
    let context = KeyHostContext {
        context_known: frontmost.is_some(),
        hud_focused: frontmost == Some(process::id() as i32),
        composition_active: false,
    };
    let windows = scrawl_capture::windows::raw_windows()
        .into_iter()
        .map(|window| WindowHit {
            id: window.id,
            bounds: window.bounds,
            alpha: window.alpha,
        })
        .collect();
    SystemSnapshot {
        sampled_at: Some(Instant::now()),
        context,
        windows,
    }
}

/// Cached, non-blocking default checks. Construct it on the controller/host
/// thread (it starts one probe thread that stops when the last clone drops).
#[derive(Clone)]
pub(crate) struct SystemHostChecks {
    cache: Arc<SystemCache>,
}

impl SystemHostChecks {
    pub(crate) fn new() -> Self {
        Self {
            cache: SystemCache::start(),
        }
    }

    fn snapshot(&self) -> Option<Arc<SystemSnapshot>> {
        self.cache.current()
    }
}

impl Default for SystemHostChecks {
    fn default() -> Self {
        Self::new()
    }
}

impl HostChecks for SystemHostChecks {
    fn key_context(&self) -> KeyHostContext {
        self.snapshot()
            .map_or_else(KeyHostContext::default, |snapshot| snapshot.context)
    }

    fn pointer_blocked(&self, global_x: f64, global_y: f64) -> bool {
        if !global_x.is_finite() || !global_y.is_finite() {
            return true;
        }
        let Some(snapshot) = self.snapshot() else {
            return true;
        };
        let history = crate::capture_host::history_window();
        let pins = crate::rune_ui::screenshot_pin::excluded_windows();
        pointer_blocked_by_windows(
            &snapshot.windows,
            global_x,
            global_y,
            scrawl_capture::capture::is_private_excluded,
            |window| history == Some(window) || pins.contains(&window),
        )
    }
}

/// Front-to-back "actual window under the pointer" check. Full-display HUD
/// surfaces are private-excluded window IDs and are skipped because they pass
/// pointer events through outside their real hit regions; the first remaining
/// window under the point decides whether the click belongs to a private Hex
/// surface.
pub(crate) fn pointer_blocked_by_windows(
    windows: &[WindowHit],
    global_x: f64,
    global_y: f64,
    is_transparent_hud: impl Fn(u32) -> bool,
    is_private_content: impl Fn(u32) -> bool,
) -> bool {
    if !global_x.is_finite() || !global_y.is_finite() {
        return true;
    }
    for window in windows {
        if window.alpha <= 0.01 || !point_in_bounds(window.bounds, global_x, global_y) {
            continue;
        }
        if is_private_content(window.id) {
            return true;
        }
        if is_transparent_hud(window.id) {
            continue;
        }
        return false;
    }
    false
}

pub(crate) fn point_in_bounds(bounds: [f64; 4], x: f64, y: f64) -> bool {
    let [bx, by, width, height] = bounds;
    width > 0.0 && height > 0.0 && x >= bx && x <= bx + width && y >= by && y <= by + height
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn dropping_system_cache_stops_and_joins_its_probe_thread() {
        let samples = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&samples);
        let cache = SystemCache::start_with(Duration::from_millis(1), move || {
            counter.fetch_add(1, Ordering::AcqRel);
            SystemSnapshot {
                sampled_at: Some(Instant::now()),
                context: KeyHostContext::default(),
                windows: Vec::new(),
            }
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        while samples.load(Ordering::Acquire) < 2 {
            assert!(Instant::now() < deadline, "probe thread never sampled");
            thread::sleep(Duration::from_millis(2));
        }
        drop(cache);
        let stopped = samples.load(Ordering::Acquire);
        thread::sleep(Duration::from_millis(30));
        assert_eq!(
            samples.load(Ordering::Acquire),
            stopped,
            "dropping the cache stopped the probe thread"
        );
    }
}
