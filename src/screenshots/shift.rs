//! Shift-to-Annotate guard for Labs › Unified capture (macOS).
//!
//! Requires a brief bare-Shift hold (`HOLD`, 150 ms) with no other modifiers
//! (`⌘`, `⌥`, `⌃`, `Fn`) and no keys or area drags arriving meanwhile, so
//! pressing `⇧` slightly ahead of `⌘⇧4`/`⌘⇧5`/`⌘⇧6` or `Shift+Tab` never
//! hijacks into Annotate.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::app_settings::{
    COMMAND_KEY_MASK, CONTROL_KEY_MASK, FUNCTION_KEY_MASK, OPTION_KEY_MASK, SHIFT_KEY_MASK,
};

/// Bare-Shift hold duration required before launching Shift-to-Annotate,
/// disambiguating deliberate hold-to-annotate from Shift-leading chords.
pub(super) const HOLD: Duration = Duration::from_millis(150);

/// Control, Option, Command, and Function/Globe in CGEvent flags.
const OTHER_MODIFIERS_MASK: u64 =
    CONTROL_KEY_MASK | OPTION_KEY_MASK | COMMAND_KEY_MASK | FUNCTION_KEY_MASK;

/// Whether an area drag is currently in progress in the unified picker.
static PICKER_DRAGGING: AtomicBool = AtomicBool::new(false);
static WATCH: Mutex<ShiftWatch> = Mutex::new(ShiftWatch::new());

struct HoldTimer {
    pending: Mutex<Option<(u64, Instant)>>,
    wake: Condvar,
}

static TIMER: OnceLock<Option<Arc<HoldTimer>>> = OnceLock::new();

fn timer() -> Option<&'static Arc<HoldTimer>> {
    TIMER
        .get_or_init(|| {
            let state = Arc::new(HoldTimer {
                pending: Mutex::new(None),
                wake: Condvar::new(),
            });
            let worker = Arc::clone(&state);
            std::thread::Builder::new()
                .name("hex-shift-hold".into())
                .spawn(move || run_hold_timer(&worker))
                .inspect_err(|error| {
                    tracing::warn!(%error, "could not spawn Shift-to-Annotate hold timer");
                })
                .ok()?;
            Some(state)
        })
        .as_ref()
}

fn run_hold_timer(timer: &HoldTimer) {
    let mut guard = timer.pending.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let Some((token, deadline)) = *guard else {
            guard = timer.wake.wait(guard).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let now = Instant::now();
        if now < deadline {
            let (next, _) = timer
                .wake
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
            continue;
        }
        *guard = None;
        drop(guard);
        super::on_shift_hold(token);
        guard = timer.pending.lock().unwrap_or_else(|e| e.into_inner());
    }
}

fn schedule_hold(next: Option<(u64, Instant)>) {
    match next {
        Some(target) => {
            if let Some(t) = timer() {
                *t.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(target);
                t.wake.notify_one();
            }
        }
        None => {
            if let Some(Some(t)) = TIMER.get() {
                let mut pending = t.pending.lock().unwrap_or_else(|e| e.into_inner());
                if pending.take().is_some() {
                    t.wake.notify_one();
                }
            }
        }
    }
}

pub(super) fn set_dragging(dragging: bool) {
    PICKER_DRAGGING.store(dragging, Ordering::Release);
    if dragging {
        WATCH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancel_on_activity();
        schedule_hold(None);
    }
}

pub(super) fn is_dragging() -> bool {
    PICKER_DRAGGING.load(Ordering::Acquire)
}

/// Cancels any pending bare-Shift hold when any non-modifier key is pressed
/// (such as `Shift+Tab`), requiring a full Shift release before Annotate can arm.
pub(super) fn note_key_down() {
    WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .cancel_on_activity();
    schedule_hold(None);
}

/// Seeds the guard when the unified picker opens (or tap resets) so a Shift
/// already held requires a full release before bare Shift can fire Annotate.
pub(super) fn arm(current_flags: u64) {
    WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .arm(current_flags);
    schedule_hold(None);
}

/// Processes a normalized CGEvent modifier flags update on the tap thread.
/// Schedules or cancels the off-thread `HOLD` check without blocking the tap.
pub(super) fn watch_flags(flags: u64, ready: bool) {
    let now = Instant::now();
    let (started, active) = {
        let mut watch = WATCH.lock().unwrap_or_else(|e| e.into_inner());
        let started = watch.update(flags, ready, now);
        (started, watch.has_hold())
    };
    if let Some(target) = started {
        schedule_hold(Some(target));
    } else if !active {
        schedule_hold(None);
    }
}

/// Completes a scheduled bare-Shift hold `token` on the timer thread once `HOLD`
/// has elapsed and `flags` / `ready` still confirm pure Shift alone.
pub(super) fn complete_hold(token: u64, flags: u64, ready: bool) -> bool {
    WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .complete(token, flags, ready, Instant::now())
}

#[derive(Default)]
pub(super) struct ShiftWatch {
    await_release: bool,
    was_pure: bool,
    token: u64,
    hold: Option<(u64, Instant)>,
}

impl ShiftWatch {
    pub(super) const fn new() -> Self {
        Self {
            await_release: false,
            was_pure: false,
            token: 0,
            hold: None,
        }
    }

    pub(super) fn has_hold(&self) -> bool {
        self.hold.is_some()
    }

    fn cancel_hold(&mut self) {
        if self.hold.take().is_some() {
            self.token += 1;
        }
    }

    pub(super) fn arm(&mut self, current_flags: u64) {
        self.await_release = current_flags & SHIFT_KEY_MASK != 0;
        self.was_pure = false;
        self.cancel_hold();
    }

    pub(super) fn cancel_on_activity(&mut self) {
        if self.was_pure || self.hold.is_some() {
            self.await_release = true;
            self.was_pure = false;
        }
        self.cancel_hold();
    }

    /// Updates modifier state at `now`. Returns `Some((token, deadline))` when
    /// a fresh bare-Shift hold begins while `ready` is true.
    pub(super) fn update(
        &mut self,
        flags: u64,
        ready: bool,
        now: Instant,
    ) -> Option<(u64, Instant)> {
        let shift = flags & SHIFT_KEY_MASK != 0;
        let other = flags & OTHER_MODIFIERS_MASK != 0;
        let pure = scrawl_capture::capture::pure_shift_state(shift, other, &mut self.await_release);
        let rising = pure && !self.was_pure;
        self.was_pure = pure;
        if !pure || !ready {
            self.cancel_hold();
            return None;
        }
        if rising {
            self.token += 1;
            let token = self.token;
            self.hold = Some((token, now));
            Some((token, now + HOLD))
        } else {
            None
        }
    }

    /// Fires Annotate once `token` is still pending at `now >= started + HOLD`
    /// and `flags` / `ready` still show bare Shift held alone.
    pub(super) fn complete(&mut self, token: u64, flags: u64, ready: bool, now: Instant) -> bool {
        let Some((active, started)) = self.hold else {
            return false;
        };
        if active != token || now.saturating_duration_since(started) < HOLD {
            return false;
        }
        let shift = flags & SHIFT_KEY_MASK != 0;
        let other = flags & OTHER_MODIFIERS_MASK != 0;
        let pure = scrawl_capture::capture::pure_shift_state(shift, other, &mut self.await_release);
        self.was_pure = pure;
        self.hold = None;
        if pure && ready {
            self.await_release = true;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::RecordKind;

    const CMD: u64 = COMMAND_KEY_MASK;
    const OPT: u64 = OPTION_KEY_MASK;

    #[test]
    fn bare_shift_requires_hold_and_cancels_on_chord_modifiers_fn_key_or_early_release() {
        let t0 = Instant::now();
        let mut watch = ShiftWatch::new();

        // Pressing Shift slightly ahead of Cmd+Shift+4 does NOT fire at 0 ms,
        // and Cmd arriving 20 ms later cancels the hold and blocks the release tail.
        let (tok, _) = watch
            .update(SHIFT_KEY_MASK, true, t0)
            .expect("hold starts on bare Shift");
        assert!(!watch.complete(tok, SHIFT_KEY_MASK, true, t0 + Duration::from_millis(20)));
        assert_eq!(
            watch.update(CMD | SHIFT_KEY_MASK, true, t0 + Duration::from_millis(20)),
            None
        );
        assert!(!watch.has_hold());
        assert!(!watch.complete(tok, SHIFT_KEY_MASK, true, t0 + HOLD));
        // Cmd lifts first while Shift stays held: still blocked until full Shift release.
        assert_eq!(watch.update(SHIFT_KEY_MASK, true, t0 + HOLD), None);
        assert_eq!(
            watch.update(0, true, t0 + HOLD + Duration::from_millis(10)),
            None
        );

        // Fn+Shift (`FUNCTION_KEY_MASK`) never arms or completes a bare-Shift hold.
        assert_eq!(
            watch.update(FUNCTION_KEY_MASK | SHIFT_KEY_MASK, true, t0),
            None
        );
        assert_eq!(watch.update(SHIFT_KEY_MASK, true, t0), None);
        assert_eq!(watch.update(0, true, t0), None);

        // Shift+Tab: pressing a non-modifier key during the hold cancels it and
        // requires releasing Shift before bare Shift can arm again.
        let (tab_tok, _) = watch.update(SHIFT_KEY_MASK, true, t0).unwrap();
        watch.cancel_on_activity();
        assert!(!watch.has_hold());
        assert!(!watch.complete(tab_tok, SHIFT_KEY_MASK, true, t0 + HOLD));
        assert_eq!(watch.update(SHIFT_KEY_MASK, true, t0 + HOLD), None);
        assert_eq!(watch.update(0, true, t0 + HOLD), None);

        // Quick tap (< 150 ms) cancels on release without firing.
        let (tap_tok, _) = watch.update(SHIFT_KEY_MASK, true, t0).unwrap();
        assert_eq!(watch.update(0, true, t0 + Duration::from_millis(80)), None);
        assert!(!watch.complete(tap_tok, 0, true, t0 + HOLD));

        // Clean bare-Shift hold >= 150 ms fires exactly once.
        let (hold_tok, deadline) = watch.update(SHIFT_KEY_MASK, true, t0).unwrap();
        assert_eq!(deadline, t0 + HOLD);
        assert!(watch.complete(hold_tok, SHIFT_KEY_MASK, true, deadline));
        assert!(!watch.complete(hold_tok, SHIFT_KEY_MASK, true, deadline));
        assert_eq!(watch.update(SHIFT_KEY_MASK, true, deadline), None);
    }

    #[test]
    fn opening_chord_and_arm_block_until_released_and_held_alone() {
        let t0 = Instant::now();
        let mut watch = ShiftWatch::new();
        assert_eq!(watch.update(CMD, false, t0), None);
        assert_eq!(watch.update(CMD | SHIFT_KEY_MASK, false, t0), None);
        assert_eq!(watch.update(SHIFT_KEY_MASK, true, t0), None);
        assert_eq!(watch.update(0, true, t0), None);
        let (tok, at) = watch.update(SHIFT_KEY_MASK, true, t0).unwrap();
        assert!(watch.complete(tok, SHIFT_KEY_MASK, true, at));

        // Held while dragging (`ready = false`) never arms.
        let mut drag_watch = ShiftWatch::new();
        assert_eq!(drag_watch.update(SHIFT_KEY_MASK, false, t0), None);
        assert_eq!(drag_watch.update(SHIFT_KEY_MASK, true, t0), None);
        assert_eq!(drag_watch.update(0, true, t0), None);
        assert!(drag_watch.update(SHIFT_KEY_MASK, true, t0).is_some());

        // Shift with Option never arms.
        let mut opt_watch = ShiftWatch::new();
        assert_eq!(opt_watch.update(OPT | SHIFT_KEY_MASK, true, t0), None);
        assert_eq!(opt_watch.update(SHIFT_KEY_MASK, true, t0), None);
        assert_eq!(opt_watch.update(0, true, t0), None);
        assert!(opt_watch.update(SHIFT_KEY_MASK, true, t0).is_some());

        // `arm` with Shift already held blocks until full release.
        let mut armed = ShiftWatch::new();
        armed.arm(SHIFT_KEY_MASK);
        assert_eq!(armed.update(SHIFT_KEY_MASK, true, t0), None);
        assert_eq!(armed.update(0, true, t0), None);
        let (tok2, at2) = armed.update(SHIFT_KEY_MASK, true, t0).unwrap();
        assert!(armed.complete(tok2, SHIFT_KEY_MASK, true, at2));
    }

    #[test]
    fn cancel_vs_open_race_cannot_leave_shift_firing() {
        use super::super::picker::{Front, PermissionOutcome, Purpose};

        let t0 = Instant::now();
        let mut front = Front::new();
        let mut watch = ShiftWatch::new();
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(front.cancel_picker(), Some(id));
        assert_eq!(
            front.picker_permission(id, true, true, true),
            PermissionOutcome::Stale
        );
        assert!(!front.unified_ready());
        assert_eq!(
            watch.update(SHIFT_KEY_MASK, front.unified_ready(), t0),
            None
        );

        let id2 = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert!(matches!(
            front.picker_permission(id2, true, true, true),
            PermissionOutcome::Allowed(_)
        ));
        watch.arm(0);
        let (tok, at) = watch
            .update(SHIFT_KEY_MASK, front.unified_ready(), t0)
            .unwrap();
        assert_eq!(front.cancel_picker(), Some(id2));
        assert!(!front.unified_ready());
        assert!(!watch.complete(tok, SHIFT_KEY_MASK, front.unified_ready(), at));
    }
}
