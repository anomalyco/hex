use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use scrawl_capture::capture::hud_camera::{
    CameraError, CameraErrorCode, CameraStateEvent, CameraStateReason,
    CameraTrack as WorkerCameraTrack,
};

use super::{
    AckContext, CameraAbort, CameraBackend, CameraCommand, CameraConfig, CameraFinishOutcome,
    FINISH_WAIT, camera_error_is_safe, err_camera_busy, err_camera_failed, map_camera_error,
};
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAck, HudAckBody, HudError, HudInputChannel, HudStatus,
};

const LOOP_ACTIVE: Duration = Duration::from_millis(20);
const LOOP_IDLE: Duration = Duration::from_millis(80);
const ABORT_WAIT: Duration = Duration::from_secs(2);
const CANCEL_WAIT: Duration = Duration::from_secs(2);

fn err_camera_disconnected() -> HudError {
    HudError::new("camera_disconnected", "The camera disconnected")
}

enum OpDone {
    Enable {
        backend: Box<dyn CameraBackend>,
        result: Result<(), CameraError>,
        begun: bool,
    },
    Disable {
        backend: Box<dyn CameraBackend>,
        result: Result<(), CameraError>,
    },
    Finish(Result<WorkerCameraTrack, CameraError>),
    Cancel,
}

enum PendingKind {
    Enable {
        reply: Option<AckContext>,
        initial: bool,
    },
    Disable {
        reply: AckContext,
    },
}

struct PendingOp {
    kind: PendingKind,
    result: Receiver<OpDone>,
}

struct CameraThread {
    config: CameraConfig,
    backend: Option<Box<dyn CameraBackend>>,
    abort: Option<Arc<dyn CameraAbort>>,
    begun: bool,
    on: bool,
    needs_preview_clear: bool,
    last_preview_host_ns: Option<u64>,
    pending: Option<PendingOp>,
    writer_failed: bool,
    writer_notice_sent: bool,
}

pub(super) fn run_camera(config: CameraConfig, commands: Receiver<CameraCommand>) {
    let mut camera = CameraThread {
        config,
        backend: None,
        abort: None,
        begun: false,
        on: false,
        needs_preview_clear: false,
        last_preview_host_ns: None,
        pending: None,
        writer_failed: false,
        writer_notice_sent: false,
    };
    loop {
        camera.poll_pending();
        if camera.pending.is_none() && camera.backend.is_some() {
            camera.poll_backend();
        }
        let timeout = if camera.pending.is_some() || camera.on {
            LOOP_ACTIVE
        } else {
            LOOP_IDLE
        };
        match commands.recv_timeout(timeout) {
            Ok(command) => {
                if camera.handle_command(command) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                camera.command_cancel();
                break;
            }
        }
    }
}

impl CameraThread {
    fn handle_command(&mut self, command: CameraCommand) -> bool {
        match command {
            CameraCommand::Enable { reply, initial } => {
                self.command_enable(reply, initial);
                false
            }
            CameraCommand::Disable { reply } => {
                self.command_disable(reply);
                false
            }
            CameraCommand::Finish { stop_ns, reply } => {
                self.command_finish(stop_ns, reply);
                true
            }
            CameraCommand::Cancel => {
                self.command_cancel();
                true
            }
        }
    }

    fn command_enable(&mut self, reply: Option<AckContext>, initial: bool) {
        if self.pending.is_some() {
            let attached = if let Some(PendingOp {
                kind:
                    PendingKind::Enable {
                        reply: pending_reply,
                        initial: pending_initial,
                    },
                ..
            }) = self.pending.as_mut()
                && pending_reply.is_none()
            {
                *pending_reply = reply;
                *pending_initial = initial;
                true
            } else {
                false
            };
            if attached {
                return;
            }
            if let Some(reply) = reply {
                self.ack_err(reply, err_camera_busy());
            }
            return;
        }
        if self.on {
            if let Some(reply) = reply {
                self.ack_ok(reply, true);
            }
            return;
        }
        if self.backend.is_none() {
            let factory = &*self.config.factory;
            match factory() {
                Ok((backend, abort)) => {
                    self.backend = Some(backend);
                    self.abort = Some(abort);
                    self.begun = false;
                }
                Err(error) => {
                    self.clear_preview();
                    self.fail_enable(reply, initial, map_camera_error(error.code()));
                    return;
                }
            }
        }
        let Some(backend) = self.backend.take() else {
            self.fail_enable(reply, initial, err_camera_failed());
            return;
        };
        let begun = self.begun;
        let camera_path = self.config.camera_path.clone();
        let device = self.config.device.clone();
        let (sender, result) = mpsc::sync_channel(1);
        let spawned = thread::Builder::new()
            .name("hex-hud-camera-op".into())
            .spawn(move || {
                let mut backend = backend;
                let (outcome, begun_after) = if begun {
                    (backend.enable(&device), true)
                } else {
                    match backend.begin(&camera_path) {
                        Ok(()) => (backend.enable(&device), true),
                        Err(error) => (Err(error), false),
                    }
                };
                let _ = sender.send(OpDone::Enable {
                    backend,
                    result: outcome,
                    begun: begun_after,
                });
            });
        match spawned {
            Ok(_) => {
                self.pending = Some(PendingOp {
                    kind: PendingKind::Enable { reply, initial },
                    result,
                });
            }
            Err(_) => {
                self.clear_preview();
                self.dispose_backend();
                self.fail_enable(reply, initial, err_camera_failed());
            }
        }
    }

    fn command_disable(&mut self, reply: AckContext) {
        if self.pending.is_some() {
            let pending_enable = matches!(
                self.pending.as_ref().map(|pending| &pending.kind),
                Some(PendingKind::Enable { .. })
            );
            if pending_enable {
                self.abort_pending_enable();
                self.clear_preview();
                self.ack_ok(reply, false);
            } else {
                self.ack_err(reply, err_camera_busy());
            }
            return;
        }
        if !self.on {
            self.clear_preview();
            self.ack_ok(reply, false);
            return;
        }
        let Some(backend) = self.backend.take() else {
            self.on = false;
            self.clear_preview();
            self.ack_ok(reply, false);
            return;
        };
        let (sender, result) = mpsc::sync_channel(1);
        let spawned = thread::Builder::new()
            .name("hex-hud-camera-op".into())
            .spawn(move || {
                let mut backend = backend;
                let outcome = backend.disable();
                let _ = sender.send(OpDone::Disable {
                    backend,
                    result: outcome,
                });
            });
        match spawned {
            Ok(_) => {
                self.pending = Some(PendingOp {
                    kind: PendingKind::Disable { reply },
                    result,
                });
            }
            Err(_) => {
                self.clear_preview();
                self.dispose_backend();
                self.ack_err(reply, err_camera_failed());
            }
        }
    }

    fn poll_pending(&mut self) {
        let ready = match self
            .pending
            .as_ref()
            .map(|pending| pending.result.try_recv())
        {
            Some(Ok(done)) => Some(Some(done)),
            Some(Err(TryRecvError::Disconnected)) => Some(None),
            Some(Err(TryRecvError::Empty)) | None => None,
        };
        let Some(done) = ready else {
            return;
        };
        let Some(pending) = self.pending.take() else {
            return;
        };
        match pending.kind {
            PendingKind::Enable { reply, initial } => match done {
                Some(OpDone::Enable {
                    backend,
                    result,
                    begun,
                }) => {
                    self.backend = Some(backend);
                    self.begun = begun;
                    match result {
                        Ok(()) => {
                            self.writer_failed = false;
                            self.writer_notice_sent = false;
                            self.on = true;
                            self.needs_preview_clear = true;
                            if let Some(reply) = reply {
                                self.ack_ok(reply, true);
                            }
                        }
                        Err(error) => {
                            let code = error.code();
                            self.on = false;
                            self.clear_preview();
                            if code == CameraErrorCode::WriteFailed {
                                self.mark_writer_failed();
                            }
                            if camera_error_is_safe(code) {
                                self.fail_enable(reply, initial, map_camera_error(code));
                            } else {
                                self.dispose_backend();
                                self.fail_enable(reply, initial, map_camera_error(code));
                            }
                        }
                    }
                }
                _ => {
                    self.on = false;
                    self.clear_preview();
                    self.dispose_backend();
                    self.fail_enable(reply, initial, err_camera_failed());
                }
            },
            PendingKind::Disable { reply } => match done {
                Some(OpDone::Disable { backend, result }) => {
                    self.backend = Some(backend);
                    match result {
                        Ok(()) => {
                            self.on = false;
                            self.clear_preview();
                            self.ack_ok(reply, false);
                        }
                        Err(error) => {
                            let code = error.code();
                            if code == CameraErrorCode::WriteFailed {
                                self.mark_writer_failed();
                            } else {
                                // No disable error positively proves the helper
                                // already released the device; dispose so a
                                // failed off request never leaves it active.
                                self.dispose_backend();
                            }
                            self.ack_err(reply, map_camera_error(code));
                        }
                    }
                }
                _ => {
                    self.clear_preview();
                    self.dispose_backend();
                    self.ack_err(reply, err_camera_failed());
                }
            },
        }
    }

    fn poll_backend(&mut self) {
        let mut states = Vec::new();
        if let Some(backend) = self.backend.as_mut() {
            while let Some(event) = backend.try_recv_state() {
                states.push(event);
            }
        }
        for event in states {
            self.apply_state(event);
        }
        if !self.on {
            return;
        }
        let frame = self
            .backend
            .as_ref()
            .and_then(|backend| backend.latest_frame());
        let Some(frame) = frame else {
            return;
        };
        if self.last_preview_host_ns == Some(frame.host_ns) {
            return;
        }
        self.last_preview_host_ns = Some(frame.host_ns);
        self.needs_preview_clear = true;
        self.config
            .output
            .preview(self.config.session_id, self.config.generation, Some(frame));
    }

    fn apply_state(&mut self, event: CameraStateEvent) {
        if event.on {
            self.on = true;
            self.needs_preview_clear = true;
            return;
        }
        let was_on = self.on;
        self.on = false;
        self.clear_preview();
        if event.code == Some(CameraErrorCode::WriteFailed) {
            self.mark_writer_failed();
            return;
        }
        let unsafe_error = event.code.is_some_and(|code| !camera_error_is_safe(code));
        if unsafe_error {
            self.dispose_backend();
        }
        if !was_on && !unsafe_error {
            return;
        }
        let reason = match event.reason {
            CameraStateReason::Disconnected => err_camera_disconnected(),
            _ => event
                .code
                .map(map_camera_error)
                .unwrap_or_else(err_camera_failed),
        };
        self.notice_input(false, Some(reason));
    }

    fn abort_pending_enable(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        match pending.kind {
            PendingKind::Enable { reply, .. } => {
                if let Some(abort) = &self.abort {
                    abort.abort();
                }
                if let Some(OpDone::Enable { backend, .. }) = wait_op(&pending.result, ABORT_WAIT) {
                    self.backend = Some(backend);
                }
                self.dispose_backend();
                if let Some(reply) = reply {
                    self.ack_err(reply, err_camera_failed());
                }
            }
            kind => {
                self.pending = Some(PendingOp {
                    kind,
                    result: pending.result,
                });
            }
        }
    }

    fn settle_pending_before_stop(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        match pending.kind {
            PendingKind::Enable { reply, .. } => {
                if let Some(abort) = &self.abort {
                    abort.abort();
                }
                if let Some(OpDone::Enable { backend, .. }) = wait_op(&pending.result, ABORT_WAIT) {
                    self.backend = Some(backend);
                }
                self.dispose_backend();
                if let Some(reply) = reply {
                    self.ack_err(reply, err_camera_failed());
                }
            }
            PendingKind::Disable { reply } => match wait_op(&pending.result, ABORT_WAIT) {
                Some(OpDone::Disable { backend, result }) => {
                    self.backend = Some(backend);
                    match result {
                        Ok(()) => {
                            self.on = false;
                            self.clear_preview();
                            self.ack_ok(reply, false);
                        }
                        Err(error) => {
                            let code = error.code();
                            if code == CameraErrorCode::WriteFailed {
                                self.mark_writer_failed();
                            } else {
                                self.dispose_backend();
                            }
                            self.ack_err(reply, map_camera_error(code));
                        }
                    }
                }
                _ => {
                    if let Some(abort) = &self.abort {
                        abort.abort();
                    }
                    self.dispose_backend();
                    self.ack_err(reply, err_camera_failed());
                }
            },
        }
    }

    fn command_finish(&mut self, _stop_ns: u64, reply: SyncSender<CameraFinishOutcome>) {
        self.settle_pending_before_stop();
        self.clear_preview();
        let outcome = match self.backend.take() {
            Some(backend) => {
                let (sender, receiver) = mpsc::sync_channel(1);
                let spawned = thread::Builder::new()
                    .name("hex-hud-camera-op".into())
                    .spawn(move || {
                        let outcome = backend.finish();
                        let _ = sender.send(OpDone::Finish(outcome));
                    });
                match spawned {
                    Ok(_) => match wait_op(&receiver, FINISH_WAIT) {
                        Some(OpDone::Finish(result)) => self.finish_outcome(result),
                        _ => {
                            if let Some(abort) = &self.abort {
                                abort.abort();
                            }
                            let _ = wait_op(&receiver, ABORT_WAIT);
                            if self.writer_failed {
                                self.mark_writer_failed();
                                CameraFinishOutcome::WriterFailed
                            } else {
                                CameraFinishOutcome::Failed
                            }
                        }
                    },
                    Err(_) => {
                        if self.writer_failed {
                            self.mark_writer_failed();
                            CameraFinishOutcome::WriterFailed
                        } else {
                            CameraFinishOutcome::Failed
                        }
                    }
                }
            }
            None => CameraFinishOutcome::Track(None),
        };
        self.backend = None;
        self.abort = None;
        self.begun = false;
        self.on = false;
        let _ = reply.send(outcome);
    }

    fn finish_outcome(
        &mut self,
        result: Result<WorkerCameraTrack, CameraError>,
    ) -> CameraFinishOutcome {
        let writer_failed = match &result {
            Ok(_) => self.writer_failed,
            Err(error) => self.writer_failed || error.code() == CameraErrorCode::WriteFailed,
        };
        if writer_failed {
            self.mark_writer_failed();
            return CameraFinishOutcome::WriterFailed;
        }
        match result {
            Ok(track) => CameraFinishOutcome::Track(track.path.is_some().then_some(track)),
            Err(_) => CameraFinishOutcome::Failed,
        }
    }

    fn command_cancel(&mut self) {
        self.settle_pending_before_stop();
        self.clear_preview();
        if let Some(backend) = self.backend.take() {
            let (sender, receiver) = mpsc::sync_channel(1);
            let spawned = thread::Builder::new()
                .name("hex-hud-camera-op".into())
                .spawn(move || {
                    backend.cancel();
                    let _ = sender.send(OpDone::Cancel);
                });
            if spawned.is_ok() && wait_op(&receiver, CANCEL_WAIT).is_none() {
                if let Some(abort) = &self.abort {
                    abort.abort();
                }
                let _ = wait_op(&receiver, ABORT_WAIT);
            }
        }
        self.backend = None;
        self.abort = None;
        self.begun = false;
        self.on = false;
        let _ = std::fs::remove_file(&self.config.camera_path);
    }

    fn clear_preview(&mut self) {
        if !self.needs_preview_clear {
            return;
        }
        self.note_latest_preview_host_ns();
        self.needs_preview_clear = false;
        self.config
            .output
            .preview(self.config.session_id, self.config.generation, None);
    }

    fn note_latest_preview_host_ns(&mut self) {
        if let Some(host_ns) = self
            .backend
            .as_ref()
            .and_then(|backend| backend.latest_frame())
            .map(|frame| frame.host_ns)
        {
            self.last_preview_host_ns = Some(
                self.last_preview_host_ns
                    .map_or(host_ns, |seen| seen.max(host_ns)),
            );
        }
    }

    fn dispose_backend(&mut self) {
        self.clear_preview();
        if let Some(backend) = self.backend.take() {
            drop(backend);
        }
        self.abort = None;
        self.begun = false;
        self.on = false;
        self.last_preview_host_ns = None;
        let _ = std::fs::remove_file(&self.config.camera_path);
    }

    fn mark_writer_failed(&mut self) {
        self.writer_failed = true;
        self.dispose_backend();
        if !self.writer_notice_sent {
            self.writer_notice_sent = true;
            self.notice_input(false, Some(err_camera_failed()));
        }
    }

    fn fail_enable(&self, reply: Option<AckContext>, initial: bool, error: HudError) {
        if let Some(reply) = reply {
            self.ack_err(reply, error.clone());
        }
        let denied = error.code == "camera_access_denied";
        let already_notified = self.writer_notice_sent && error.code == "camera_failed";
        if (reply.is_none() || initial || denied) && !already_notified {
            self.notice_input(false, Some(error));
        }
    }

    fn ack_ok(&self, ids: AckContext, on: bool) {
        self.config.output.ack(HudAck {
            cmd_id: ids.cmd_id,
            session_id: ids.session_id,
            generation: ids.generation,
            result: Ok(HudAckBody::Input {
                channel: HudInputChannel::Camera,
                on,
                fallback: None,
            }),
        });
    }

    fn ack_err(&self, ids: AckContext, error: HudError) {
        self.config.output.ack(HudAck {
            cmd_id: ids.cmd_id,
            session_id: ids.session_id,
            generation: ids.generation,
            result: Err(error),
        });
    }

    fn notice_input(&self, on: bool, reason: Option<HudError>) {
        self.config.output.notice(HudStatus::Input {
            session_id: self.config.session_id,
            generation: self.config.generation,
            channel: HudInputChannel::Camera,
            on,
            reason,
        });
    }
}

fn wait_op(receiver: &Receiver<OpDone>, timeout: Duration) -> Option<OpDone> {
    let deadline = Instant::now() + timeout;
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return None;
    }
    receiver.recv_timeout(remaining).ok()
}
