//! Native Screenshots recording HUD session controller.
//!
//! The controller is a pure state machine over the HUD contract: no clock
//! reads, I/O, threads, or platform types. Callers pass the host monotonic
//! clock in nanoseconds (`CaptureInstant::now().as_nanos()`). Views own local
//! drags, menu navigation, tooltips, and the 4 s discard confirmation timer;
//! they emit `HudAction` and the controller owns `confirming_discard` from
//! `AskDiscard`/`Keep`/`ConfirmDiscard`.
//!
//! Runtime invariants:
//! - Direct still and text shortcuts stay on their existing paths. Recording
//!   setup entries use [`HudController::open`]; ready picker selections use
//!   [`HudController::open_direct`] and preserve their exact area, window, or
//!   global display.
//! - `press_record_hotkey` is called for active HUD sessions without checking
//!   the product gate so stop stays available if the labs turn off.
//! - Every emitted command is sent with its `(cmd_id, session_id, generation)`;
//!   every worker ack is passed to `handle_ack`, worker status to `handle_status`,
//!   and timeout/queue failures to `expire`/`transport_failed` on the host tick.
//! - An active Recording session is never stopped or replaced by settings,
//!   availability, environment, open, close_setup, or delivery failure.
//! - Disabling the product gate or losing overlay presentation closes setup
//!   without starting Preview; a Recording or sent pending Start is kept until
//!   it finishes or resolves, and the closed setup releases its transport
//!   session so a later open can present again.
//! - Camera activation starts off every setup/direct session; the selected
//!   stable device ID persists, setup preview runs without `begin`, and the
//!   preview camera is released before recording starts. Camera permission
//!   prompts and helper calls stay on the camera thread and never block the
//!   controller, UI, audio preview, or engine commands.

mod actions;
#[cfg(all(target_os = "macos", hex_capture))]
mod bridge;
mod commands;
pub(crate) mod controller;
pub(crate) mod pending;
pub(crate) mod selection;
pub(crate) mod session;
pub(crate) mod settings;
pub(crate) mod state;

#[cfg(all(target_os = "macos", hex_capture))]
#[allow(unused_imports, reason = "wired by the capture delivery handoff")]
pub(crate) use bridge::delivery_finished;
#[cfg(all(target_os = "macos", hex_capture))]
pub(crate) use bridge::{
    ack, camera_frame, finish_effects, hud_input, install, is_open, is_recording, live_escape,
    notices, open, publish_camera_frame, record_hotkey, resume_after_permission, settings_changed,
    shutdown, start_direct, stop, take_effects,
};

#[cfg(test)]
mod camera_tests;
#[cfg(test)]
mod direct_tests;
#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod support_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use pending::COMMAND_TIMEOUT_NS;
pub(crate) use state::HudEntry;
