//! The pump's timer and wakes: every frame (16 ms) while the HUD animates,
//! 250 ms while a meeting timer, open menu/window, or restart/waiter is active,
//! and 2 s when idle. Whatever sends the pump work wakes it at once
//! ([`wake_pump`]), so an idle Hex barely wakes its main thread (#1378).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::{MainThreadMarker, NSTimer};

use super::{PUMP, Request, WINDOW};

/// The main-loop timer while the HUD animates: it follows the pointer and
/// channels drain every frame.
const PUMP_INTERVAL: f64 = 0.016;
/// The main-loop timer while non-animating UI work is active (open Settings
/// window, open status menu, live meeting timer, pending meeting waiter, or an
/// in-flight updater restart).
const PUMP_ACTIVE_INTERVAL: f64 = 0.25;
/// The main-loop timer when completely idle; event senders and runtime
/// publications wake the pump immediately ([`wake_pump`]).
const PUMP_IDLE_INTERVAL: f64 = 2.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PumpPace {
    Fast,
    Active,
    Idle,
}

/// The pump runs every frame; senders needn't wake it.
static PUMP_FAST: AtomicBool = AtomicBool::new(false);
/// A wake is queued on the main thread and hasn't run yet.
static PUMP_WAKE_PENDING: AtomicBool = AtomicBool::new(false);

/// The pump's timer interval for a given pace.
pub(super) fn pump_pace_interval(pace: PumpPace) -> f64 {
    match pace {
        PumpPace::Fast => PUMP_INTERVAL,
        PumpPace::Active => PUMP_ACTIVE_INTERVAL,
        PumpPace::Idle => PUMP_IDLE_INTERVAL,
    }
}

/// The pump's timer interval: every frame only while the HUD animates.
#[cfg(test)]
pub(super) fn pump_interval(fast: bool) -> f64 {
    pump_pace_interval(if fast { PumpPace::Fast } else { PumpPace::Idle })
}

/// Starts the pump's timer at `pace`.
pub(super) fn start_pump_timer(pace: PumpPace) -> Retained<NSTimer> {
    PUMP_FAST.store(pace == PumpPace::Fast, Ordering::Release);
    schedule_pump(pace)
}

/// A repeating main-loop timer that runs the pump at `pace`.
fn schedule_pump(pace: PumpPace) -> Retained<NSTimer> {
    let block = RcBlock::new(|_: std::ptr::NonNull<NSTimer>| pump_now());
    // SAFETY: the timer runs its block on this (main) thread's run loop.
    let timer = unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(
            pump_pace_interval(pace),
            true,
            &block,
        )
    };
    // Keep firing while a menu is open (event-tracking run loop mode).
    // SAFETY: adding a scheduled timer to the main run loop's common modes.
    unsafe {
        let run_loop = objc2_foundation::NSRunLoop::mainRunLoop();
        run_loop.addTimer_forMode(&timer, objc2_foundation::NSRunLoopCommonModes);
    }
    timer
}

/// Runs the pump on the main thread soon, from any thread: what sends it
/// work calls this, so the pump can idle between events. Wakes coalesce,
/// and while the pump already runs every frame this does nothing.
pub(crate) fn wake_pump() {
    if PUMP_FAST.load(Ordering::Acquire) || PUMP_WAKE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(window) = WINDOW.get() else {
        PUMP_WAKE_PENDING.store(false, Ordering::Release);
        return;
    };
    // Changes nothing the window shows, so it asks for no frame.
    window.update_if(|_, _| {
        PUMP_WAKE_PENDING.store(false, Ordering::Release);
        pump_now();
        false
    });
}

/// Rebuilds the keyboard layout snapshot after the selected input source
/// changed, here on the main thread, so a later ⌘V posts the key that types
/// V now (t1304). Shortcuts on letter keys follow it; the listener rebinds a
/// shortcut only once its machine is idle, so a recording goes on.
fn refresh_keyboard_layout(mtm: MainThreadMarker) {
    match crate::keyboard::refresh_layout(mtm) {
        Ok(true) => {
            tracing::info!("keyboard layout changed");
            crate::app_settings::refresh_layout_hotkeys();
        }
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, "could not read the new keyboard layout"),
    }
}

/// One pump turn on the main thread, then the timer follows activity:
/// every frame while the HUD animates, active when open/recording, idle otherwise.
pub(super) fn pump_now() {
    PUMP.with(|slot| {
        // A turn already running (re-entered from inside it) drains anyway.
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return;
        };
        let Some(state) = slot.as_mut() else {
            return;
        };
        if let Some(mtm) = MainThreadMarker::new() {
            let switching = state
                .pump
                .runtime
                .published()
                .is_some_and(|published| published.settings.keyboard_model_switching.enabled);
            if crate::keyboard_input_sources::take_layout_change(mtm) {
                refresh_keyboard_layout(mtm);
            }
            crate::keyboard_input_sources::observe(mtm, switching);
            if let Some(source) = crate::keyboard_input_sources::take_change(mtm) {
                let _ = state.pump.runtime.send(Request::InputSourceChanged(source));
            }
        }
        state.pump.tick(&mut state.indicator);
        let pace = state.pump.pace(&state.indicator);
        if pace != state.pace {
            let was_fast = state.pace == PumpPace::Fast;
            PUMP_FAST.store(pace == PumpPace::Fast, Ordering::Release);
            state.timer.invalidate();
            state.timer = schedule_pump(pace);
            state.pace = pace;
            if was_fast {
                // Work sent while the pump was still fast didn't wake it.
                wake_pump();
            }
        }
    });
}

/// Moves `receiver`'s items to a new channel of `bound` on a thread of its
/// own, waking the pump after each, so the pump can idle between them.
pub(super) fn relay<T: Send + 'static>(
    name: &str,
    receiver: Receiver<T>,
    bound: usize,
) -> std::io::Result<Receiver<T>> {
    let (sender, relayed) = mpsc::sync_channel(bound);
    thread::Builder::new().name(name.into()).spawn(move || {
        for item in receiver {
            if sender.send(item).is_err() {
                return;
            }
            wake_pump();
        }
    })?;
    Ok(relayed)
}
