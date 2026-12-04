//! Stereo HFP for Hex's Bluetooth microphone: keep the headset recording
//! while its output stays on the high-quality media profile instead of
//! dropping to 24 kHz call audio.
//!
//! A single lazily started worker owns the CoreAudio side; these functions are
//! the cheap, non-blocking surface the settings pane, the route listeners and
//! the dictation lifecycle call. Every one is a no-op off macOS and while the
//! worker is not running, so nothing is ever started for a lab that is off.

use std::sync::RwLock;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod admission;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod session;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod state;
#[cfg(target_os = "macos")]
pub(crate) use admission::InputLease;

/// Called on the opener thread, never CoreAudio's callback or the UI thread.
#[cfg(target_os = "macos")]
pub(crate) fn before_open(uid: &str, upgrade: bool) -> color_eyre::Result<Option<InputLease>> {
    worker::before_open(uid, upgrade)
}
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod traits;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod volume;

#[cfg(target_os = "macos")]
mod hal;
#[cfg(target_os = "macos")]
mod worker;

/// The input UID Hex currently holds in Stereo HFP, for the routing code to
/// leave that headset's microphone alone.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
static ENGAGED_UID: RwLock<Option<String>> = RwLock::new(None);

/// Enables the Stereo HFP runtime for a live desktop app launch (never called
/// in unit tests, read-only CLIs, or headless `--snap`) and reconciles against
/// the currently loaded lab setting.
#[cfg(target_os = "macos")]
pub fn start() {
    worker::start();
}

/// Reconciles the worker with the lab's switch: starts it (and asks it to
/// engage) while Labs › Keep AirPods in stereo is on, or asks a running worker
/// to release the headset and stop while it is off. Never spawns a thread for
/// an off lab or outside a running desktop app.
#[cfg(target_os = "macos")]
pub fn reconcile() {
    worker::reconcile();
}

/// A cheap, non-blocking wake for CoreAudio route and sleep callbacks. Does
/// nothing while no worker is running.
pub fn poke() {
    #[cfg(target_os = "macos")]
    worker::poke();
}

/// Resets the worker's idle timeout when a dictation starts or ends.
pub fn note_dictation_activity() {
    #[cfg(target_os = "macos")]
    worker::note_dictation_activity();
}

/// Marks a dictation capture active: every Stereo HFP release waits for it.
pub fn note_dictation_started() {
    state::note_dictation_started();
    #[cfg(target_os = "macos")]
    worker::poke();
}

/// Marks a dictation capture finished, cancelled, or otherwise left, so a
/// deferred release can run and the flag can never stay stuck.
pub fn note_dictation_finished() {
    state::note_dictation_finished();
    #[cfg(target_os = "macos")]
    worker::poke();
}

/// Whether a dictation capture is active now.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn is_dictating() -> bool {
    state::is_dictating()
}

/// Whether Stereo HFP is engaged for `input_uid` right now.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn is_engaged_for_uid(input_uid: &str) -> bool {
    let engaged = ENGAGED_UID
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    engaged.as_deref() == Some(input_uid)
}

/// Stops the warm input and returns the headset to A2DP synchronously, within
/// a bounded wait, for app quit. Idempotent: a no-op when nothing was started
/// or the headset already went back.
pub fn shutdown_sync() {
    #[cfg(target_os = "macos")]
    worker::shutdown_sync();
}

/// Signals the quit path without waiting: the drain already ran the bounded
/// [`shutdown_sync`], and the exit watchdog must not block behind the worker.
pub fn shutdown_best_effort() {
    #[cfg(target_os = "macos")]
    worker::shutdown_best_effort();
}

/// Reads Labs › Stereo HFP through the gate the settings pane switches.
#[cfg(target_os = "macos")]
fn lab_enabled() -> bool {
    crate::labs::airpods_stereo()
}

/// Publishes the engaged headset for [`is_engaged_for_uid`], without taking a
/// write lock on every pass when nothing changed.
#[cfg(target_os = "macos")]
fn set_engaged_uid(input_uid: Option<String>) {
    let mut engaged = ENGAGED_UID
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if engaged.as_deref() != input_uid.as_deref() {
        *engaged = input_uid;
    }
}
