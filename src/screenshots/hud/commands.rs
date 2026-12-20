//! Worker acks, status frames, command timeouts, and transport failures for
//! [`HudController`]. Every accepted command resolves through exactly one
//! terminal ack; stale epochs, ids, and generations are ignored.

use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_NONE, HudAck, HudAckBody, HudCommandKind, HudError, HudInputChannel, HudMeterChannel,
    HudMeterLevel, HudPhase, HudStatus,
};

use super::controller::HudController;
use super::selection;
use super::session::{Epoch, Session};
use super::settings::normalize_microphone_setting;
use super::state::{
    ERR_CAMERA_UNAVAILABLE, ERR_COMMAND_TIMEOUT, ERR_INVALID_RESPONSE, ERR_SELECTION_FALLBACK,
    HudCloseReason, HudEffect, HudOutput, fallback_error,
};

impl HudController {
    pub(crate) fn handle_ack(&mut self, ack: HudAck, now_ns: u64) -> HudOutput {
        let mut out = HudOutput::default();
        let Some(mut session) = self.session.take() else {
            return out;
        };
        let Some(pending) = session.pending.clone() else {
            self.session = Some(session);
            return out;
        };
        if !ack.answers(&pending.command) {
            self.session = Some(session);
            return out;
        }
        session.clear_pending();
        let mut keep = true;
        let session_id = session.epoch.session_id;
        let generation = session.epoch.generation;
        match pending.kind() {
            HudCommandKind::Preview => match ack.result {
                Ok(HudAckBody::Preview) => {}
                Ok(_) => session.snapshot.status = Some(ERR_INVALID_RESPONSE),
                Err(error) => session.snapshot.status = Some(error),
            },
            HudCommandKind::StopPreview => {}
            HudCommandKind::Start => match ack.result {
                Ok(HudAckBody::Started { start_host_ns }) => {
                    session.snapshot.phase = HudPhase::Recording;
                    session.direct_ready = false;
                    session.snapshot.timer_start_host_ns = Some(start_host_ns);
                    session.snapshot.effects.draw = false;
                    session.snapshot.meters = Default::default();
                    session.snapshot.confirming_discard = false;
                    session.snapshot.status = None;
                    out.effects.push(HudEffect::RecordingStarted {
                        session_id,
                        generation,
                        start_host_ns,
                    });
                }
                Ok(_) => {
                    keep = self.start_failed(&mut session, ERR_INVALID_RESPONSE, now_ns, &mut out);
                }
                Err(error) => {
                    keep = self.start_failed(&mut session, error, now_ns, &mut out);
                }
            },
            HudCommandKind::SetInput(_) => {
                let expected = pending.input();
                match ack.result {
                    Ok(HudAckBody::Input {
                        channel,
                        on,
                        fallback,
                    }) if Some((channel, on)) == expected => {
                        if !pending.input_aborted_by_status {
                            match channel {
                                HudInputChannel::Microphone => {
                                    session.snapshot.devices.microphone_on = on;
                                    if on {
                                        match fallback.as_deref() {
                                            Some(device) => {
                                                session.snapshot.devices.microphone =
                                                    normalize_microphone_setting(device);
                                            }
                                            None if session.snapshot.devices.microphone
                                                == RECORD_MICROPHONE_NONE =>
                                            {
                                                session.snapshot.devices.microphone =
                                                    RECORD_MICROPHONE_DEFAULT.to_owned();
                                            }
                                            None => {}
                                        }
                                    }
                                }
                                HudInputChannel::SystemAudio => {
                                    session.snapshot.devices.system_audio = on;
                                }
                                HudInputChannel::Camera => {
                                    // Camera is deferred and disabled always;
                                    // reject even an injected input ack.
                                    session.snapshot.devices.cameras.clear();
                                    session.snapshot.devices.camera = CAMERA_NONE.to_owned();
                                    session.snapshot.devices.camera_on = false;
                                    session.snapshot.devices.camera_available = false;
                                    session.snapshot.status = Some(ERR_CAMERA_UNAVAILABLE);
                                }
                            }
                            if channel != HudInputChannel::Camera {
                                if let Some(device) = fallback {
                                    session.snapshot.status = Some(fallback_error(channel));
                                    out.effects.push(HudEffect::InputFallback {
                                        session_id,
                                        generation,
                                        channel,
                                        device,
                                    });
                                } else {
                                    session.snapshot.status = None;
                                }
                            }
                        }
                    }
                    Ok(_) => {
                        if !pending.input_aborted_by_status {
                            session.snapshot.status = Some(ERR_INVALID_RESPONSE);
                        }
                    }
                    Err(error) => {
                        if !pending.input_aborted_by_status || session.snapshot.status.is_none() {
                            session.snapshot.status = Some(error);
                        }
                    }
                }
            }
            HudCommandKind::Finish => match ack.result {
                Ok(HudAckBody::Finished) => {
                    out.effects.push(HudEffect::Closed {
                        session_id,
                        reason: HudCloseReason::Finished,
                    });
                    keep = false;
                }
                Ok(_) => {
                    session.snapshot.status = Some(ERR_INVALID_RESPONSE);
                    session.snapshot.confirming_discard = false;
                }
                Err(error) => {
                    session.snapshot.status = Some(error);
                    session.snapshot.confirming_discard = false;
                }
            },
            HudCommandKind::Discard => match ack.result {
                Ok(HudAckBody::Discarded) => {
                    if !self.gate_enabled() || session.presentation_unavailable {
                        self.close_setup_into(&session, &mut out);
                        keep = false;
                    } else {
                        let next_session_id = self.allocate_session_id();
                        let next_generation = self.allocate_generation();
                        session.snapshot.begin_new_session(next_session_id);
                        session.direct_ready = false;
                        let mut next_selection = session.snapshot.selection.clone();
                        let mut target = session.snapshot.target;
                        if !selection::selection_is_valid(
                            &next_selection,
                            target,
                            &self.environment,
                        ) && selection::reconcile_selection(
                            &mut next_selection,
                            &mut target,
                            &self.environment,
                        ) {
                            session.snapshot.selection = next_selection;
                            session.snapshot.target = target;
                            session.snapshot.status = Some(ERR_SELECTION_FALLBACK);
                        }
                        session.epoch = Epoch {
                            session_id: next_session_id,
                            generation: next_generation,
                        };
                        session.preview_config = None;
                        out.effects.push(HudEffect::SessionReset {
                            session_id: next_session_id,
                            generation: next_generation,
                        });
                        self.sync_preview(&mut session, now_ns, &mut out, false);
                    }
                }
                Ok(_) => {
                    session.snapshot.status = Some(ERR_INVALID_RESPONSE);
                    session.snapshot.confirming_discard = false;
                }
                Err(error) => {
                    session.snapshot.status = Some(error);
                    session.snapshot.confirming_discard = false;
                }
            },
        }
        if keep {
            self.session = Some(session);
        }
        out
    }

    fn start_failed(
        &mut self,
        session: &mut Session,
        error: HudError,
        now_ns: u64,
        out: &mut HudOutput,
    ) -> bool {
        if !self.gate_enabled() || session.presentation_unavailable {
            self.close_setup_into(session, out);
            return false;
        }
        session.snapshot.status = Some(error);
        session.snapshot.confirming_discard = false;
        self.sync_preview(session, now_ns, out, true);
        true
    }

    pub(crate) fn handle_status(&mut self, status: HudStatus, now_ns: u64) -> HudOutput {
        let mut out = HudOutput::default();
        let Some(mut session) = self.session.take() else {
            return out;
        };
        if !status.is_current(session.epoch.session_id, session.epoch.generation) {
            self.session = Some(session);
            return out;
        }
        let session_id = session.epoch.session_id;
        let generation = session.epoch.generation;
        match status {
            HudStatus::Levels(frame) => {
                let peaks = frame.peaks;
                if peaks.iter().all(|peak| peak.is_finite()) {
                    let level = HudMeterLevel {
                        peaks: peaks.map(|peak| peak.clamp(0.0, 1.0)),
                        host_ns: frame.host_ns,
                    };
                    match frame.channel {
                        HudMeterChannel::Microphone => {
                            update_meter(&mut session.snapshot.meters.microphone, level);
                        }
                        HudMeterChannel::SystemAudio => {
                            update_meter(&mut session.snapshot.meters.system_audio, level);
                        }
                    }
                }
            }
            HudStatus::Input {
                channel,
                on,
                reason,
                ..
            } => {
                if let Some(pending) = session.pending.as_mut()
                    && let Some((pending_channel, pending_on)) = pending.input()
                    && pending_channel == channel
                    && (pending_on != on || reason.is_some())
                {
                    pending.input_aborted_by_status = true;
                }
                let failed = reason;
                match channel {
                    HudInputChannel::Microphone => {
                        session.snapshot.devices.microphone_on = on;
                    }
                    HudInputChannel::SystemAudio => {
                        session.snapshot.devices.system_audio =
                            on && session.snapshot.devices.system_audio_available;
                    }
                    HudInputChannel::Camera => {
                        // Camera is deferred and disabled always: never accept
                        // an injected enable/failure and never switch devices.
                        session.snapshot.devices.cameras.clear();
                        session.snapshot.devices.camera = CAMERA_NONE.to_owned();
                        session.snapshot.devices.camera_on = false;
                        session.snapshot.devices.camera_available = false;
                        if on || failed.is_some() {
                            let error = ERR_CAMERA_UNAVAILABLE;
                            session.snapshot.status = Some(error.clone());
                            out.effects.push(HudEffect::InputFailed {
                                session_id,
                                generation,
                                channel,
                                error,
                            });
                        }
                    }
                }
                if channel != HudInputChannel::Camera
                    && let Some(error) = failed
                {
                    session.snapshot.status = Some(error.clone());
                    out.effects.push(HudEffect::InputFailed {
                        session_id,
                        generation,
                        channel,
                        error,
                    });
                }
                if channel != HudInputChannel::Camera
                    && session.snapshot.phase == HudPhase::Setup
                    && !session.blocking_pending()
                {
                    self.sync_preview(&mut session, now_ns, &mut out, false);
                }
            }
            HudStatus::Failed { error, .. } => {
                session.snapshot.status = Some(error.clone());
                out.effects.push(HudEffect::WorkerFailed {
                    session_id,
                    generation,
                    error,
                });
            }
        }
        self.session = Some(session);
        out
    }

    /// Turn any due command timeout into a visible terminal error through the
    /// normal ack path. Call from the host tick; returns empty before the
    /// deadline or when nothing is pending.
    pub(crate) fn expire(&mut self, now_ns: u64) -> HudOutput {
        let failed = match self
            .session
            .as_ref()
            .and_then(|session| session.pending.as_ref())
        {
            Some(pending) if pending.is_due(now_ns) => {
                Some(HudAck::failed(&pending.command, ERR_COMMAND_TIMEOUT))
            }
            _ => None,
        };
        match failed {
            Some(ack) => self.handle_ack(ack, now_ns),
            None => HudOutput::default(),
        }
    }

    /// A worker queue disconnected (or a send failed) for the outstanding
    /// command. Correlates by `cmd_id` and resolves it like an error ack; a
    /// stale/already-resolved id is ignored.
    pub(crate) fn transport_failed(
        &mut self,
        cmd_id: u64,
        error: HudError,
        now_ns: u64,
    ) -> HudOutput {
        let failed = match self
            .session
            .as_ref()
            .and_then(|session| session.pending.as_ref())
        {
            Some(pending) if pending.command.cmd_id == cmd_id => {
                Some(HudAck::failed(&pending.command, error))
            }
            _ => None,
        };
        match failed {
            Some(ack) => self.handle_ack(ack, now_ns),
            None => HudOutput::default(),
        }
    }
}

fn update_meter(slot: &mut Option<HudMeterLevel>, level: HudMeterLevel) {
    if slot.is_none_or(|current| level.host_ns >= current.host_ns) {
        *slot = Some(level);
    }
}
