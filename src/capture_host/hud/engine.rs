//! macOS capture engine wiring for the v15 Screenshots recording HUD.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{LazyLock, Mutex};
use std::thread;

use color_eyre::Result;

use super::super::{
    Active, AudioTimeline, CaptureEnd, CaptureHost, End, SINK_CAPACITY, collect, lock, microphone,
    new_bundle_dir, permissions, remove_bundle, start_request,
};
use super::HudCamera;
use super::camera::{AckContext, camera_selected};
use super::finish::{
    HudCancelPending, HudFinishPending, HudPendingEnd, clean_movie, effects_expected_for_stop,
    hud_capture_target, spawn_cancel,
};
use crate::audio::CaptureInstant;
use crate::control::ControlReply;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAck, HudAckBody, HudCommand, HudCommandBody, HudError, HudInputChannel, HudStartSpec,
    HudStatus,
};
use crate::screenshots::hud::notices as hud_notices;
use crate::screenshots::hud_audio::{LiveAudio, LiveAudioConfig, PreviewAudio};

const REMEMBERED_HUD_BUNDLES: usize = 16;

#[cfg(test)]
static TEST_ACKS: Mutex<Vec<HudAck>> = Mutex::new(Vec::new());

fn hud_ack(ack: HudAck) {
    #[cfg(test)]
    TEST_ACKS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(ack.clone());
    crate::screenshots::hud::ack(ack);
}

#[cfg(test)]
pub(super) fn take_test_acks() -> Vec<HudAck> {
    std::mem::take(&mut *TEST_ACKS.lock().unwrap_or_else(|error| error.into_inner()))
}

static HUD_BUNDLES: LazyLock<Mutex<Vec<(PathBuf, u64)>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn remember_hud_bundle(bundle: &Path, session_id: u64) {
    let mut bundles = HUD_BUNDLES
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if bundles.iter().any(|(known, _)| known == bundle) {
        return;
    }
    while bundles.len() >= REMEMBERED_HUD_BUNDLES {
        bundles.remove(0);
    }
    bundles.push((bundle.to_path_buf(), session_id));
}

/// Whether `bundle` belongs to a v15 recording HUD take, so the legacy capture
/// capsule and its failure toast stay out of that take.
pub(crate) fn owns_bundle(bundle: &Path) -> bool {
    HUD_BUNDLES
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .any(|(known, _)| known == bundle)
}

/// The HUD session that owns `bundle`, if any. Delivery completion uses this
/// to close the Processing pill for the exact take it belongs to.
#[allow(dead_code, reason = "wired by the capture delivery handoff")]
pub(crate) fn session_for_bundle(bundle: &Path) -> Option<u64> {
    HUD_BUNDLES
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .find(|(known, _)| known == bundle)
        .map(|(_, session_id)| *session_id)
}

/// Engine-owned HUD state on the listener thread.
#[derive(Default)]
pub(crate) struct Engine {
    /// Setup preview started by an engine-side `Preview` command. The
    /// controller bridge normally owns preview itself.
    pub(super) preview: Option<PreviewAudio>,
    /// The active HUD take's start/audio state, if one is recording.
    pub(super) active: Option<HudTake>,
    /// Result of the collector thread starting the engine for the active
    /// HUD take: `true` once the clean recording started.
    pub(super) start_rx: Option<Receiver<bool>>,
}

pub(crate) struct HudTake {
    pub(super) start_command: HudCommand,
    pub(super) session_id: u64,
    pub(super) generation: u64,
    pub(super) bundle: PathBuf,
    pub(super) spec: HudStartSpec,
    pub(super) start_host_ns: u64,
    pub(super) start_acknowledged: bool,
    pub(super) initial_camera: bool,
    pub(super) live_audio: Option<LiveAudio>,
    pub(super) camera: HudCamera,
}

impl CaptureHost {
    pub(crate) fn hud_command(
        &mut self,
        command: HudCommand,
        now: CaptureInstant,
        audio: &impl AudioTimeline,
    ) -> Result<ControlReply> {
        let ids = (command.cmd_id, command.session_id, command.generation);
        let reply = move |result: Result<HudAckBody, HudError>| HudAck {
            cmd_id: ids.0,
            session_id: ids.1,
            generation: ids.2,
            result,
        };
        let body = command.body.clone();
        match body {
            HudCommandBody::Preview(config) => {
                if self.require_recording().is_err() {
                    hud_ack(reply(Err(HudError::new(
                        "feature_off",
                        "The recording stopped",
                    ))));
                    return Ok(self.report(false, None));
                }
                if self.active.is_some() {
                    hud_ack(reply(Err(HudError::new(
                        "busy",
                        "The recording input is busy",
                    ))));
                    return Ok(self.report(false, None));
                }
                self.stop_hud_preview();
                let result = PreviewAudio::start(
                    command.session_id,
                    command.generation,
                    config,
                    hud_notices(),
                );
                match result {
                    Ok(preview) => {
                        self.hud.preview = Some(preview);
                        hud_ack(reply(Ok(HudAckBody::Preview)));
                    }
                    Err(error) => hud_ack(reply(Err(error))),
                }
                Ok(self.report(false, None))
            }
            HudCommandBody::StopPreview => {
                let result = match self.hud.preview.take() {
                    Some(preview) => preview.stop().map(|()| HudAckBody::PreviewStopped),
                    None => Ok(HudAckBody::PreviewStopped),
                };
                hud_ack(reply(result));
                Ok(self.report(false, None))
            }
            HudCommandBody::Start(spec) => {
                let result = self.start_hud(spec, command, now, audio);
                let started = result.is_ok();
                if let Err(error) = result {
                    hud_ack(reply(Err(error)));
                }
                Ok(self.report(started, None))
            }
            HudCommandBody::SetInput { channel, on } => {
                if channel == HudInputChannel::Camera {
                    let valid = self.hud_take_matches(&command);
                    if !valid {
                        hud_ack(reply(Err(HudError::new(
                            "invalid_state",
                            "The recording stopped",
                        ))));
                    } else if let Some(take) = self.hud.active.as_mut() {
                        take.camera.set_input(
                            AckContext {
                                cmd_id: command.cmd_id,
                                session_id: command.session_id,
                                generation: command.generation,
                            },
                            on,
                        );
                    } else {
                        hud_ack(reply(Err(HudError::new(
                            "invalid_state",
                            "The recording stopped",
                        ))));
                    }
                    return Ok(self.report(false, None));
                }
                let valid = self.hud_take_matches(&command);
                let result = if !valid {
                    Err(HudError::new("invalid_state", "The recording stopped"))
                } else if let Some(take) = self.hud.active.as_mut() {
                    match take.live_audio.as_mut() {
                        Some(worker) => worker.set_input(channel, on, audio),
                        None => Err(HudError::new(
                            "worker_stopped",
                            "The recording input stopped",
                        )),
                    }
                } else {
                    Err(HudError::new("invalid_state", "The recording stopped"))
                };
                hud_ack(reply(result));
                Ok(self.report(false, None))
            }
            HudCommandBody::Finish => {
                if self.hud_take_matches(&command) {
                    let ack = HudAck {
                        cmd_id: command.cmd_id,
                        session_id: command.session_id,
                        generation: command.generation,
                        result: Ok(HudAckBody::Finished),
                    };
                    return match self.end_with_hud_reply(now, audio, End::Finish, Some(ack)) {
                        Ok(_) => Ok(self.report(true, None)),
                        Err(error) => {
                            tracing::warn!(
                                code = "hud_finish_failed",
                                %error,
                                "could not finish recording HUD"
                            );
                            hud_ack(reply(Err(HudError::new(
                                "finish_failed",
                                "Could not finish the recording",
                            ))));
                            Ok(self.report(true, None))
                        }
                    };
                }
                // No matching take to finish (it already failed or was reaped):
                // an Ok(Finished) would leave the HUD in Processing forever with
                // no delivery job to close it.
                hud_ack(reply(Err(HudError::new(
                    "finish_failed",
                    "Could not finish the recording",
                ))));
                Ok(self.report(false, None))
            }
            HudCommandBody::Discard => {
                if self.hud_take_matches(&command) {
                    let ack = HudAck {
                        cmd_id: command.cmd_id,
                        session_id: command.session_id,
                        generation: command.generation,
                        result: Ok(HudAckBody::Discarded),
                    };
                    return match self.end_with_hud_reply(now, audio, End::Discard, Some(ack)) {
                        Ok(_) => Ok(self.report(true, None)),
                        Err(error) => {
                            tracing::warn!(
                                code = "hud_discard_failed",
                                %error,
                                "could not discard recording HUD"
                            );
                            hud_ack(reply(Err(HudError::new(
                                "discard_failed",
                                "The recording stopped",
                            ))));
                            Ok(self.report(true, None))
                        }
                    };
                }
                let result = if self.active.is_none() && self.hud.active.is_none() {
                    Ok(HudAckBody::Discarded)
                } else {
                    Err(HudError::new("busy", "The recording input is busy"))
                };
                hud_ack(reply(result));
                Ok(self.report(false, None))
            }
        }
    }

    fn hud_take_matches(&self, command: &HudCommand) -> bool {
        let Some(take) = self.hud.active.as_ref() else {
            return false;
        };
        let Some(active) = self.active.as_ref() else {
            return false;
        };
        take.session_id == command.session_id
            && take.generation == command.generation
            && take.bundle == active.bundle
    }

    fn stop_hud_preview(&mut self) {
        if let Some(preview) = self.hud.preview.take()
            && let Err(error) = preview.stop()
        {
            tracing::warn!(
                code = "hud_preview_stop_failed",
                hud_code = error.code,
                "could not stop recording HUD audio preview"
            );
        }
    }

    fn start_hud(
        &mut self,
        spec: HudStartSpec,
        command: HudCommand,
        now: CaptureInstant,
        audio: &impl AudioTimeline,
    ) -> std::result::Result<(), HudError> {
        let session_id = command.session_id;
        let generation = command.generation;
        let start_failed = || HudError::new("start_failed", "The recording stopped");
        if self.require_recording().is_err() {
            return Err(start_failed());
        }
        if self.is_recording() || self.active.is_some() {
            return Err(HudError::new("busy", "The recording input is busy"));
        }
        if self.refuse_start().is_some() {
            return Err(HudError::new("busy", "The recording input is busy"));
        }
        if !cfg!(test)
            && let Some((need, _)) = permissions::missing_for(true, false, false)
        {
            permissions::report_capture(need, true);
            return Err(HudError::new("permission", "The recording stopped"));
        }
        self.stop_hud_preview();
        let target = hud_capture_target(&spec)?;
        let bundle_parent = self.clip_staging_dir().map_err(|_| start_failed())?;
        let jobs = self
            .finisher
            .as_ref()
            .map(|(jobs, _)| jobs.clone())
            .ok_or_else(start_failed)?;
        self.ended.retain(|collector| !collector.is_finished());
        let bundle = new_bundle_dir(&bundle_parent).map_err(|_| start_failed())?;
        remember_hud_bundle(&bundle, session_id);
        let live_audio = LiveAudio::start(
            LiveAudioConfig {
                session_id,
                generation,
                bundle: bundle.clone(),
                anchor: now,
                microphone: spec.microphone.clone(),
                microphone_on: spec.microphone_on,
                system_audio_on: spec.system_audio_on,
                notices: hud_notices(),
            },
            audio,
        )
        .inspect_err(|_| {
            remove_bundle(&bundle);
        })?;
        let (sink, chunks) = mpsc::sync_channel(SINK_CAPACITY);
        let microphone =
            match microphone::Microphone::open(microphone::Choice::Silent, audio, sink, now) {
                Ok(microphone) => microphone,
                Err(_) => {
                    spawn_cancel(HudCancelPending::new(
                        bundle.clone(),
                        session_id,
                        now.as_nanos(),
                        Some(live_audio.begin_stop(now, audio)),
                        false,
                        None,
                        true,
                        None,
                    ));
                    return Err(start_failed());
                }
            };
        // Unfinished from here until its collector or the finisher settles it.
        lock(&self.outcomes).start(bundle.clone(), now, target.kind(), true);
        let (seal, sealed) = mpsc::sync_channel(1);
        let (start_tx, start_rx) = mpsc::sync_channel(1);
        let words_cancel = transcribe_cpp::CancelToken::new();
        let thread_cancel = words_cancel.clone();
        let engine = self.engine.clone();
        let recording = bundle.clone();
        let outcomes = self.outcomes.clone();
        let input = self.input.clone();
        let movie = clean_movie(&spec.options);
        let spawned = thread::Builder::new()
            .name("capture-audio".into())
            .spawn(move || {
                let start = engine
                    .target(target)
                    .map(|target| start_request(now, recording.clone(), target, movie, true));
                collect(
                    &*engine,
                    start,
                    &recording,
                    chunks,
                    sealed,
                    &jobs,
                    &outcomes,
                    &input,
                    true,
                    true,
                    false,
                    thread_cancel,
                    Some(start_tx),
                );
            });
        let collector = match spawned {
            Ok(collector) => collector,
            Err(error) => {
                let _ = microphone.close(audio, now);
                spawn_cancel(HudCancelPending::new(
                    bundle.clone(),
                    session_id,
                    now.as_nanos(),
                    Some(live_audio.begin_stop(now, audio)),
                    false,
                    None,
                    true,
                    None,
                ));
                lock(&self.outcomes).settle(bundle, CaptureEnd::Failed(format!("{error:#}")));
                return Err(start_failed());
            }
        };
        let initial_camera = spec.camera_on && camera_selected(&spec.camera);
        let camera = HudCamera::new(session_id, generation, bundle.clone(), &spec.camera);
        tracing::info!(bundle = %bundle.display(), ?target, "HUD capture started");
        self.hud.active = Some(HudTake {
            start_command: command,
            session_id,
            generation,
            bundle: bundle.clone(),
            spec,
            start_host_ns: now.as_nanos(),
            start_acknowledged: false,
            initial_camera,
            live_audio: Some(live_audio),
            camera,
        });
        self.hud.start_rx = Some(start_rx);
        self.active = Some(Active {
            bundle,
            t0: now,
            target: target.kind(),
            seal,
            collector,
            words_cancel,
            quiet: None,
            clip: true,
            microphone,
        });
        Ok(())
    }

    /// Polls the HUD collector's start result. Runs on the listener thread at
    /// the beginning of [`CaptureHost::reap`].
    pub(crate) fn hud_tick(&mut self, now: CaptureInstant, audio: &impl AudioTimeline) {
        if self.hud.start_rx.is_none() {
            return;
        }
        let event = match self.hud.start_rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(started)) => Some(started),
            Some(Err(TryRecvError::Empty)) => None,
            Some(Err(TryRecvError::Disconnected)) => Some(false),
            None => return,
        };
        let Some(started) = event else {
            return;
        };
        self.hud.start_rx = None;
        if !started {
            if let Some(mut take) = self.hud.active.take() {
                let live_audio = take
                    .live_audio
                    .take()
                    .map(|worker| worker.begin_stop(now, audio));
                let camera = Some(take.camera.stop_cancel());
                spawn_cancel(HudCancelPending::new(
                    take.bundle.clone(),
                    take.session_id,
                    now.as_nanos(),
                    live_audio,
                    false,
                    None,
                    false,
                    camera,
                ));
                if take.start_acknowledged {
                    let _ = hud_notices().try_send(HudStatus::Failed {
                        session_id: take.session_id,
                        generation: take.generation,
                        error: HudError::new("recording_stopped", "The recording stopped"),
                    });
                } else {
                    hud_ack(HudAck {
                        cmd_id: take.start_command.cmd_id,
                        session_id: take.session_id,
                        generation: take.generation,
                        result: Err(HudError::new("start_failed", "The recording stopped")),
                    });
                }
            }
            return;
        }
        let Some(take) = self.hud.active.as_mut() else {
            return;
        };
        if take.start_acknowledged {
            return;
        }
        take.start_acknowledged = true;
        let initial_camera = take.initial_camera;
        hud_ack(HudAck {
            cmd_id: take.start_command.cmd_id,
            session_id: take.session_id,
            generation: take.generation,
            result: Ok(HudAckBody::Started {
                start_host_ns: take.start_host_ns,
            }),
        });
        if initial_camera {
            take.camera.start_initial();
        }
    }

    /// Takes the active HUD take at the listener's exact stop instant,
    /// releases the shared dictation sink synchronously, and hands effects
    /// finalization, acknowledgements, and live-audio drain to the collector.
    pub(in crate::capture_host) fn hud_prepare_end(
        &mut self,
        bundle: &Path,
        end: End,
        now: CaptureInstant,
        audio: &impl AudioTimeline,
        reply: Option<HudAck>,
    ) -> Option<HudPendingEnd> {
        if !self
            .hud
            .active
            .as_ref()
            .is_some_and(|take| take.bundle == bundle)
        {
            return None;
        }
        let mut take = self.hud.active.take()?;
        self.hud.start_rx = None;
        let live_audio = take
            .live_audio
            .take()
            .map(|worker| worker.begin_stop(now, audio));
        let stop_ns = now.as_nanos();
        let bundle = bundle.to_path_buf();
        let effects_expected = effects_expected_for_stop(take.session_id);
        match end {
            End::Finish => {
                let camera = take.camera.stop_finish(stop_ns);
                Some(HudPendingEnd::Finish(Box::new(HudFinishPending::new(
                    bundle,
                    take.session_id,
                    stop_ns,
                    take.spec,
                    live_audio,
                    effects_expected,
                    reply,
                    camera,
                ))))
            }
            End::Cancel | End::Discard => {
                let camera = Some(take.camera.stop_cancel());
                Some(HudPendingEnd::Cancel(Box::new(HudCancelPending::new(
                    bundle,
                    take.session_id,
                    stop_ns,
                    live_audio,
                    take.start_acknowledged && effects_expected,
                    reply,
                    false,
                    camera,
                ))))
            }
        }
    }

    /// Cleans up a HUD take whose collector or screen source ended on its
    /// own. A start failure reports a start error; a mid-take failure clears
    /// effects and reports a visible failure status, with worker/effects
    /// cleanup off the listener.
    pub(crate) fn hud_after_reaped(
        &mut self,
        bundle: &Path,
        now: CaptureInstant,
        audio: &impl AudioTimeline,
    ) {
        let Some(mut take) = self.hud.active.take_if(|take| take.bundle == bundle) else {
            return;
        };
        self.hud.start_rx = None;
        let live_audio = take
            .live_audio
            .take()
            .map(|worker| worker.begin_stop(now, audio));
        let camera = Some(take.camera.stop_cancel());
        let effects_stop = take.start_acknowledged && effects_expected_for_stop(take.session_id);
        let bundle = bundle.to_path_buf();
        if take.start_acknowledged {
            let _ = hud_notices().try_send(HudStatus::Failed {
                session_id: take.session_id,
                generation: take.generation,
                error: HudError::new("recording_stopped", "The recording stopped"),
            });
        } else {
            hud_ack(HudAck {
                cmd_id: take.start_command.cmd_id,
                session_id: take.session_id,
                generation: take.generation,
                result: Err(HudError::new("start_failed", "The recording stopped")),
            });
        }
        spawn_cancel(HudCancelPending::new(
            bundle,
            take.session_id,
            now.as_nanos(),
            live_audio,
            effects_stop,
            None,
            false,
            camera,
        ));
    }

    pub(crate) fn hud_shutdown(&mut self) {
        self.stop_hud_preview();
        self.hud.start_rx = None;
        if let Some(mut take) = self.hud.active.take() {
            if let Some(worker) = take.live_audio.take() {
                drop(worker);
            }
            take.camera.shutdown();
        }
    }

    pub(crate) fn hud_recording_active(&self) -> bool {
        let Some(take) = self.hud.active.as_ref() else {
            return false;
        };
        self.active
            .as_ref()
            .is_some_and(|active| active.bundle == take.bundle)
    }
}
