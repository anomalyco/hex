//! HUD camera worker (macOS `scrawl-helper camera`).
//!
//! - [`CameraWorker::list_devices`] is an explicit one-shot `camera-list`
//!   request; it never prompts and only enumerates devices when already
//!   authorized. Call it on menu/setup open or after an enable ack, never on a
//!   timer.
//! - [`CameraWorker::start`] spawns the helper with no permission or device
//!   access. [`CameraWorker::begin`] binds the bundle's `camera.mov` path;
//!   [`CameraWorker::enable`] is the only operation that can request camera
//!   authorization and open a capture device; [`CameraWorker::disable`] stops
//!   and releases it. Camera can be enabled before `begin` (setup preview) or
//!   later (initially off recording); re-enabling after disable preserves a
//!   host PTS gap in the same movie. A helper built without camera usage
//!   metadata fails closed with a static permission error instead of prompting
//!   or crashing.
//! - Uncertain `begin`/`enable`/`disable` errors (timeout, malformed/missing
//!   ack, protocol/transport failure or abort) terminate and reap the helper,
//!   clear the memory-only preview and remove unfinalized output before the
//!   operation returns. A later request on that worker fails with
//!   [`CameraErrorCode::Stopped`]; definite enable failures and definite begin
//!   rejections keep the helper usable. `disable` terminates on every error so
//!   a late authorization can never start a hidden capture.
//! - [`CameraWorker::latest_frame`] returns the bounded memory-only preview
//!   frame; clear/stop happens on disable/disconnect/finish/abort/termination.
//! - [`CameraWorker::recv_state_timeout`]/[`CameraWorker::try_recv_state`]
//!   deliver disconnect auto-off and writer-error stops. A disconnect never
//!   switches devices; the HUD must show a notice while the recording keeps
//!   going.
//! - [`CameraWorker::finish`] returns [`CameraTrack`] with `path`,
//!   `first_host_ns` (camera movie PTS 0 on the host clock) and exact
//!   `active_spans` (`[start_ns, end_ns)`, clipped to `first_host_ns`).
//!   [`CameraTrack::metadata`] yields the camera track JSON
//!   (`{"start_ns": first_host_ns, "spans": active_spans}`) for the effects
//!   timeline.
//! - [`CameraWorker::abort_handle`] returns a non-blocking handle whose
//!   [`CameraAbortHandle::abort`] interrupts a pending request (including an
//!   enable waiting on the system permission prompt), makes the interrupted
//!   operation terminate/reap the helper, clear the preview and remove
//!   unfinalized output, and returns [`CameraErrorCode::Cancelled`]. Dropping,
//!   finishing or cancelling the worker also reaps the helper with a bounded
//!   wait.
//! - All errors are static [`CameraErrorCode`] values; no paths, device names
//!   or frame content are logged by this module.

use std::process::ChildStderr;

mod list;
mod model;
mod protocol;
mod worker;

fn drain_stderr(mut stderr: ChildStderr) {
    let _ = std::io::copy(&mut stderr, &mut std::io::sink());
}

pub use model::{
    CAMERA_DEFAULT, CAMERA_NONE, CameraAuthorization, CameraDevice, CameraDevices, CameraDisable,
    CameraEnable, CameraError, CameraErrorCode, CameraPreviewFrame, CameraSpan, CameraStateEvent,
    CameraStateReason, CameraTrack, CameraTrackMetadata, MAX_PREVIEW_BYTES, PREVIEW_MAX_EDGE,
    PREVIEW_MIN_INTERVAL_NS,
};
pub use worker::{
    COMMAND_TIMEOUT, CameraAbortHandle, CameraWorker, ENABLE_TIMEOUT, FINISH_TIMEOUT,
    enable_error_keeps_helper,
};

#[cfg(test)]
mod tests;
