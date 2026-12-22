//! The single bounded HUD event-loop thread. It drains host UI events, bridge
//! commands, worker acks, and worker statuses; drives the session controller;
//! starts/stops PreviewAudio; dispatches live commands through
//! `CaptureCommand::Hud`; persists settings choices; maintains effects hooks;
//! and publishes snapshots to the one host overlay.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::time::Duration;

use crate::app_settings::{RecordKind, screenshot_settings};
use crate::capture_host::{CaptureCommand, CaptureControl, CaptureTarget};
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAck, HudAckBody, HudAction, HudCommand, HudCommandBody, HudCommandKind, HudError,
    HudInputChannel, HudPhase, HudStatus, HudWindow,
};
use crate::rune_ui::capture_capsule::hud::host::{Body, Event, Overlay};
use crate::screenshots::hud_audio::PreviewAudio;
use crate::screenshots::hud_effects::EffectsData;

use super::super::controller::HudController;
use super::super::session::Epoch;
use super::super::state::{
    HudCloseReason, HudEffect, HudEntry, HudHotkeyOutcome, HudOpenRequest, HudOutput,
};
use super::camera::{self, CameraEvent, CameraRuntime};
use super::effects::{EffectsRuntime, shift_state};
use super::environment;
use super::frames;
use super::settings as bridge_settings;
use super::transport::{
    Command, PendingRequest, Receivers, is_latest_request, reset_requests, store_finished_effects,
    take_pending_open,
};

const TICK_NS: u64 = 200_000_000;
const START_POLL_NS: u64 = 10_000_000;
const SHIFT_POLL_NS: u64 = 16_000_000;

struct AwaitStart {
    session_id: u64,
    generation: u64,
    window: Option<u32>,
    camera_stop: Option<u64>,
}

pub(super) struct Runner {
    overlay: Overlay,
    host_events: Receiver<Event>,
    commands: Receiver<Command>,
    acks: Receiver<HudAck>,
    notices: Receiver<HudStatus>,
    wake: Receiver<()>,
    registration: Arc<super::PrivateRegistration>,
    controller: HudController,
    preview: Option<PreviewAudio>,
    camera: CameraRuntime,
    camera_preview_touched: bool,
    next_camera_stop_id: u64,
    camera_stop_completed: u64,
    next_camera_list_token: u64,
    latest_camera_list_token: Option<u64>,
    effects: EffectsRuntime,
    screens: Vec<scrawl_capture::screens::Screen>,
    windows: Vec<HudWindow>,
    awaiting_start: Option<AwaitStart>,
    deferred_start: Option<HudCommand>,
    unavailable_epoch: Option<Epoch>,
    dirty: bool,
}

impl Runner {
    pub(super) fn new(
        overlay: Overlay,
        host_events: Receiver<Event>,
        receivers: Receivers,
        registration: Arc<super::PrivateRegistration>,
    ) -> Self {
        Self {
            overlay,
            host_events,
            commands: receivers.commands,
            acks: receivers.acks,
            notices: receivers.notices,
            wake: receivers.wake,
            registration,
            controller: HudController::default(),
            preview: None,
            camera: CameraRuntime::new(),
            camera_preview_touched: false,
            next_camera_stop_id: 1,
            camera_stop_completed: 0,
            next_camera_list_token: 1,
            latest_camera_list_token: None,
            effects: EffectsRuntime::default(),
            screens: Vec::new(),
            windows: Vec::new(),
            awaiting_start: None,
            deferred_start: None,
            unavailable_epoch: None,
            dirty: false,
        }
    }

    pub(super) fn run(mut self) {
        loop {
            if super::transport::shutdown_requested() {
                break;
            }
            self.drain_deliveries();
            let now = host_now_ns();
            let _ = self.sync_gate(now);
            self.handle_camera_events(now);
            self.retry_awaiting_start(now);
            self.retry_deferred_start(now);
            let mut shutdown = false;
            while let Ok(command) = self.commands.try_recv() {
                let now = host_now_ns();
                if self.handle_command(command, now) {
                    shutdown = true;
                    break;
                }
            }
            if !shutdown {
                while let Ok(ack) = self.acks.try_recv() {
                    let now = host_now_ns();
                    self.handle_ack(ack, now);
                }
            }
            if !shutdown {
                while let Ok(status) = self.notices.try_recv() {
                    let now = host_now_ns();
                    let _ = self.sync_gate(now);
                    let out = self.controller.handle_status(status, now);
                    self.apply_output(out, now);
                }
            }
            if !shutdown {
                while let Ok(event) = self.host_events.try_recv() {
                    let now = host_now_ns();
                    self.handle_host_event(event, now);
                }
            }
            if !shutdown {
                let now = host_now_ns();
                let _ = self.sync_gate(now);
                self.handle_camera_events(now);
                let out = self.controller.expire(now);
                self.apply_output(out, now);
                self.retry_awaiting_start(now);
                self.retry_deferred_start(now);
            }
            if frames::take_changed() && self.controller.is_open() {
                self.dirty = true;
            }
            self.settle_unavailable();
            if self.dirty && !shutdown {
                self.publish();
            }
            if shutdown {
                break;
            }
            self.sync_shift_arm();
            while self.wake.try_recv().is_ok() {}
            if super::transport::shutdown_requested() {
                break;
            }
            if super::transport::has_deliveries() {
                continue;
            }
            if frames::take_changed() && self.controller.is_open() {
                self.dirty = true;
                continue;
            }
            let now = host_now_ns();
            match self.wait_duration(now) {
                Some(wait) => {
                    let _ = self.wake.recv_timeout(wait);
                }
                None => {
                    let _ = self.wake.recv();
                }
            }
        }
        self.cleanup();
    }

    fn drain_deliveries(&mut self) {
        for (session_id, result) in super::transport::drain_deliveries() {
            let now = host_now_ns();
            let out = self.controller.finish_delivery(session_id, result);
            self.apply_output(out, now);
        }
    }

    fn wait_duration(&self, now: u64) -> Option<Duration> {
        if let Some(awaiting) = &self.awaiting_start
            && awaiting
                .camera_stop
                .is_some_and(|stop_id| self.camera_stop_completed < stop_id)
        {
            return Some(Duration::from_nanos(TICK_NS));
        }
        if self.awaiting_start.is_some() || self.deferred_start.is_some() {
            return Some(Duration::from_nanos(START_POLL_NS));
        }
        let tick = if self.controller.is_recording() {
            Duration::from_nanos(SHIFT_POLL_NS)
        } else {
            Duration::from_nanos(TICK_NS)
        };
        if let Some(deadline) = self.controller.next_deadline_ns() {
            let remaining = deadline.saturating_sub(now);
            return Some(Duration::from_nanos(remaining.max(1_000_000)).min(tick));
        }
        self.controller.is_open().then_some(tick)
    }

    /// Arm or disarm the overlay's selection hit region for temporary Shift
    /// ink from sanitized real modifier state. Only an active recording polls
    /// this; setup and idle never arm.
    fn sync_shift_arm(&mut self) {
        let Some(epoch) = self.controller.epoch() else {
            return;
        };
        if !self.controller.is_recording() {
            return;
        }
        let armed = self.effects.update_shift(shift_state());
        let _ = self
            .overlay
            .shift(epoch.session_id, epoch.generation, armed);
    }

    fn handle_command(&mut self, command: Command, now: u64) -> bool {
        match command {
            Command::Open {
                token,
                entry,
                target,
            } => {
                if !self.sync_gate(now) {
                    return false;
                }
                if is_latest_request(token) {
                    self.open_entry(entry, target, now);
                } else {
                    tracing::debug!(code = "hud_stale_open", "ignoring stale HUD open request");
                }
                false
            }
            Command::OpenDirect { token, target } => {
                if !self.sync_gate(now) {
                    return false;
                }
                if is_latest_request(token) {
                    self.direct_entry(HudEntry::Direct, target, now);
                } else {
                    tracing::debug!(
                        code = "hud_stale_direct",
                        "ignoring stale direct recording request"
                    );
                }
                false
            }
            Command::OpenPending { token } => {
                if !self.sync_gate(now) {
                    return false;
                }
                if is_latest_request(token)
                    && let Some(pending) = take_pending_open(token)
                {
                    match pending.request {
                        PendingRequest::Open { entry, target } => {
                            self.open_entry(entry, target, now);
                        }
                        PendingRequest::Direct { target } => {
                            self.direct_entry(HudEntry::PermissionResume, target, now);
                        }
                    }
                }
                false
            }
            Command::Hotkey => {
                let _ = self.sync_gate(now);
                let result = self.controller.press_record_hotkey(now);
                let outcome = result.outcome;
                self.apply_output(result.output, now);
                if outcome == HudHotkeyOutcome::Open && Self::gate_enabled() {
                    let _ = super::open(HudEntry::RecordHotkey, None);
                }
                false
            }
            Command::Stop => {
                let _ = self.sync_gate(now);
                let out = self.controller.stop_recording(now);
                self.apply_output(out, now);
                false
            }
            Command::SettingsChanged => {
                self.reload_settings(now);
                false
            }
            Command::FinishEffects {
                session_id,
                stop_host_ns,
                reply,
            } => {
                let data = self.effects.finish(session_id, stop_host_ns);
                complete_effects_reply(reply, session_id, data);
                false
            }
        }
    }

    fn gate_enabled() -> bool {
        crate::rune_ui::capture_capsule::hud::enabled()
    }

    /// Reconcile the effective gate with the controller, cancel any queued
    /// unsent Start, and drop stale transport requests when disabled.
    fn sync_gate(&mut self, now: u64) -> bool {
        let gate = Self::gate_enabled();
        let out = self.controller.set_enabled(gate, now);
        if !out.is_empty() {
            self.apply_output(out, now);
        }
        if gate {
            return true;
        }
        reset_requests();
        self.awaiting_start = None;
        if self.deferred_start.is_some() {
            self.deferred_start = None;
            let out = self.controller.abandon_setup(now);
            if !out.is_empty() {
                self.apply_output(out, now);
            }
        }
        false
    }

    fn camera_event_current(&self, token: u64, session_id: u64, generation: u64) -> bool {
        self.camera.latest_preview_token() == token
            && self.controller.epoch().is_some_and(|epoch| {
                epoch.session_id == session_id && epoch.generation == generation
            })
    }

    fn handle_camera_events(&mut self, now: u64) {
        while let Some(event) = self.camera.try_recv_event() {
            match event {
                CameraEvent::Listed { token, result } => {
                    if self.latest_camera_list_token == Some(token) {
                        match camera::catalog_update(result) {
                            Some(catalog) => {
                                let out = self.controller.set_camera_catalog(catalog, now);
                                self.apply_output(out, now);
                            }
                            None => tracing::warn!(
                                code = "hud_camera_list_failed",
                                "could not list recording HUD cameras"
                            ),
                        }
                    }
                }
                CameraEvent::Enabled {
                    token,
                    session_id,
                    generation,
                } => {
                    if self.camera_event_current(token, session_id, generation)
                        && self.controller.snapshot().is_some_and(|snapshot| {
                            snapshot.phase == HudPhase::Setup && snapshot.devices.camera_on
                        })
                    {
                        self.request_camera_list();
                    }
                }
                CameraEvent::Failed {
                    token,
                    session_id,
                    generation,
                    error,
                } => {
                    if self.camera_event_current(token, session_id, generation) {
                        let out = self.controller.handle_status(
                            HudStatus::Input {
                                session_id,
                                generation,
                                channel: HudInputChannel::Camera,
                                on: false,
                                reason: Some(error),
                            },
                            now,
                        );
                        self.apply_output(out, now);
                        self.request_camera_list();
                    }
                }
                CameraEvent::Disconnected {
                    token,
                    session_id,
                    generation,
                    error,
                } => {
                    if self.camera_event_current(token, session_id, generation) {
                        let out = self.controller.handle_status(
                            HudStatus::Input {
                                session_id,
                                generation,
                                channel: HudInputChannel::Camera,
                                on: false,
                                reason: Some(error),
                            },
                            now,
                        );
                        self.apply_output(out, now);
                        self.request_camera_list();
                    }
                }
                CameraEvent::Stopped { stop_id } => {
                    self.camera_stop_completed = self.camera_stop_completed.max(stop_id);
                }
            }
        }
    }

    fn request_camera_list(&mut self) {
        let token = self.next_camera_list_token;
        self.next_camera_list_token = self.next_camera_list_token.wrapping_add(1).max(1);
        self.latest_camera_list_token = Some(token);
        self.camera.request_list(token);
    }

    fn stop_camera_preview(&mut self) {
        if self.camera_preview_touched {
            self.camera.set_preview_off();
        }
    }

    fn stop_camera_for_start(&mut self) -> Option<u64> {
        if !self.camera_preview_touched {
            return None;
        }
        let stop_id = self.next_camera_stop_id;
        self.next_camera_stop_id = self.next_camera_stop_id.wrapping_add(1).max(1);
        if self.camera.stop_preview(stop_id) {
            Some(stop_id)
        } else {
            None
        }
    }

    fn clear_unavailable_transport(&mut self) {
        self.awaiting_start = None;
        self.deferred_start = None;
        self.unavailable_epoch = None;
        reset_requests();
        super::transport::update_session_state(None, None);
    }

    /// Clear transport state once an unavailable pending Start resolves to
    /// closed; a successfully started take stays active and controllable.
    fn settle_unavailable(&mut self) {
        if self.unavailable_epoch.is_none() {
            return;
        }
        match self.controller.snapshot().map(|snapshot| snapshot.phase) {
            Some(HudPhase::Recording | HudPhase::Processing) => {
                self.unavailable_epoch = None;
            }
            None => {
                self.clear_unavailable_transport();
                self.dirty = true;
            }
            Some(HudPhase::Setup) => {}
        }
    }

    fn apply_environment(&mut self, loaded: &environment::LoadedEnvironment, now: u64) -> bool {
        if !self.sync_gate(now) {
            return false;
        }
        let settings = screenshot_settings();
        let hud_settings = bridge_settings::hud_settings_from_settings(&settings);
        let out = self.controller.apply_settings(hud_settings, now);
        self.apply_output(out, now);
        if !self.sync_gate(now) {
            return false;
        }
        let out = self
            .controller
            .set_availability(loaded.availability.clone(), now);
        self.apply_output(out, now);
        if !self.sync_gate(now) {
            return false;
        }
        let out = self
            .controller
            .set_environment(environment::controller_environment(loaded));
        self.apply_output(out, now);
        self.sync_gate(now)
    }

    fn open_entry(&mut self, entry: HudEntry, target: Option<RecordKind>, now: u64) {
        if !self.sync_gate(now) {
            return;
        }
        if self.controller.is_open() {
            return;
        }
        if crate::capture_host::snapshot().recording.is_some() {
            tracing::info!(
                code = "hud_recording_busy",
                "recording HUD will not open while another capture records"
            );
            return;
        }
        let loaded = environment::load();
        if !self.sync_gate(now) {
            return;
        }
        let target = target.unwrap_or(RecordKind::Area);
        let Some(selection) = environment::initial_selection(
            &loaded.screens,
            &loaded.displays,
            &loaded.windows,
            loaded.pointer,
            target,
        ) else {
            tracing::warn!(code = "hud_no_display", "recording HUD has no display");
            return;
        };
        if !self.apply_environment(&loaded, now) {
            return;
        }
        self.screens = loaded.screens;
        self.windows = loaded.windows;
        let request = HudOpenRequest {
            entry,
            target,
            selection,
        };
        let out = self.controller.open(request, now);
        self.apply_output(out, now);
        self.sync_gate(now);
        self.publish();
        if self.controller.is_open() {
            self.request_camera_list();
        }
    }

    fn direct_entry(&mut self, entry: HudEntry, target: CaptureTarget, now: u64) {
        if !self.sync_gate(now) {
            return;
        }
        if self.controller.is_recording()
            || self
                .controller
                .snapshot()
                .is_some_and(|snapshot| snapshot.phase == HudPhase::Processing)
        {
            tracing::info!(
                code = "hud_recording_busy",
                "recording HUD will not replace an active recording"
            );
            return;
        }
        if crate::capture_host::snapshot().recording.is_some() {
            tracing::info!(
                code = "hud_recording_busy",
                "recording HUD will not open while another capture records"
            );
            return;
        }
        let loaded = environment::load();
        if !self.sync_gate(now) {
            return;
        }
        let Some((kind, selection)) = environment::ready_selection(&loaded, target) else {
            tracing::warn!(
                code = "hud_invalid_direct_target",
                "recording HUD direct target is no longer available"
            );
            return;
        };
        if !self.apply_environment(&loaded, now) {
            return;
        }
        self.screens = loaded.screens;
        self.windows = loaded.windows;
        let request = HudOpenRequest {
            entry,
            target: kind,
            selection,
        };
        let previous = self.controller.epoch();
        let out = self.controller.open_direct(request, now);
        let opened = self.controller.epoch() != previous;
        self.apply_output(out, now);
        if !opened || !self.controller.is_open() {
            tracing::warn!(
                code = "hud_direct_unavailable",
                "recording HUD could not open the direct selection"
            );
            return;
        }
        if !self.sync_gate(now) || !self.controller.is_open() {
            return;
        }
        self.publish();
        if self.controller.is_open() {
            self.request_camera_list();
        }
        let Some(epoch) = self.controller.epoch() else {
            return;
        };
        let camera_stop = self.stop_camera_for_start();
        if start_ready(
            camera_stop,
            self.camera_stop_completed,
            None,
            self.overlay.excluded_window(),
        ) {
            self.apply_start_action(now, camera_stop);
            self.publish();
            return;
        }
        self.awaiting_start = Some(AwaitStart {
            session_id: epoch.session_id,
            generation: epoch.generation,
            window: None,
            camera_stop,
        });
    }

    fn reload_settings(&mut self, now: u64) {
        let _ = self.sync_gate(now);
        let settings = screenshot_settings();
        let hud_settings = bridge_settings::hud_settings_from_settings(&settings);
        let out = self.controller.apply_settings(hud_settings, now);
        self.apply_output(out, now);
        let _ = self.sync_gate(now);
        self.dirty = true;
        self.sync_effects();
    }

    fn handle_ack(&mut self, ack: HudAck, now: u64) {
        let _ = self.sync_gate(now);
        let old_epoch = self.controller.epoch();
        let old_phase = self.controller.snapshot().map(|snapshot| snapshot.phase);
        let finished = matches!(&ack.result, Ok(HudAckBody::Finished));
        let discarded = matches!(&ack.result, Ok(HudAckBody::Discarded));
        let out = self.controller.handle_ack(ack, now);
        if let Some(epoch) = old_epoch {
            if finished
                && matches!(old_phase, Some(HudPhase::Recording | HudPhase::Processing))
                && let Some(data) = self.effects.finish(epoch.session_id, now)
            {
                store_finished_effects(epoch.session_id, data);
            }
            if discarded {
                self.effects.discard(Some(epoch.session_id));
            }
        }
        self.apply_output(out, now);
    }

    fn handle_host_event(&mut self, event: Event, now: u64) {
        let _ = self.sync_gate(now);
        let Some(epoch) = self.controller.epoch() else {
            return;
        };
        if !accepts_host_event(
            epoch.session_id,
            epoch.generation,
            event.session_id,
            event.generation,
            &event.body,
        ) {
            return;
        }
        let session_id = event.session_id;
        let generation = event.generation;
        let window = event.window;
        match event.body {
            Body::Actions(actions) => {
                if !Self::gate_enabled()
                    && self.controller.snapshot().map(|snapshot| snapshot.phase)
                        == Some(HudPhase::Setup)
                {
                    self.sync_gate(now);
                    return;
                }
                self.dirty = true;
                for action in actions {
                    if matches!(&action, HudAction::Start) {
                        if !Self::gate_enabled() {
                            self.sync_gate(now);
                            return;
                        }
                        if self.controller.snapshot().map(|snapshot| snapshot.phase)
                            != Some(HudPhase::Setup)
                        {
                            continue;
                        }
                        let camera_stop = self.stop_camera_for_start();
                        if start_ready(
                            camera_stop,
                            self.camera_stop_completed,
                            window,
                            self.overlay.excluded_window(),
                        ) {
                            self.apply_start_action(now, camera_stop);
                        } else {
                            self.awaiting_start = Some(AwaitStart {
                                session_id,
                                generation,
                                window,
                                camera_stop,
                            });
                            return;
                        }
                        continue;
                    }
                    let out = self.controller.handle_action(action, now);
                    self.apply_output(out, now);
                }
            }
            Body::CancelSetup => {
                self.dirty = true;
                let out = self.controller.close_setup(now);
                self.apply_output(out, now);
            }
            Body::Unavailable => {
                tracing::warn!(
                    code = "hud_unavailable",
                    "recording HUD presentation is unavailable"
                );
                self.awaiting_start = None;
                if self.controller.is_recording()
                    || self
                        .controller
                        .snapshot()
                        .is_some_and(|snapshot| snapshot.phase == HudPhase::Processing)
                {
                    let out = self.controller.presentation_unavailable(now);
                    if !out.is_empty() {
                        self.apply_output(out, now);
                    }
                    return;
                }
                let pending_start_sent = self.deferred_start.is_none()
                    && self
                        .controller
                        .pending_command()
                        .is_some_and(|command| matches!(&command.body, HudCommandBody::Start(_)));
                if pending_start_sent {
                    let out = self.controller.presentation_unavailable(now);
                    if !out.is_empty() {
                        self.apply_output(out, now);
                    }
                    self.unavailable_epoch = Some(epoch);
                    return;
                }
                self.deferred_start = None;
                let out = self.controller.abandon_setup(now);
                self.apply_output(out, now);
                self.clear_unavailable_transport();
                self.publish();
            }
            Body::Stroke(stroke) => {
                self.effects.stroke(&stroke);
            }
        }
    }

    /// Start actions wait for the camera preview stop barrier and the host
    /// overlay's private window exclusion acknowledgement; retry whenever the
    /// event loop wakes (including the camera event and registration wakes).
    fn retry_awaiting_start(&mut self, now: u64) {
        if !self.sync_gate(now) {
            return;
        }
        let Some(pending) = self.awaiting_start.take() else {
            return;
        };
        let Some(epoch) = self.controller.epoch() else {
            return;
        };
        if pending.session_id != epoch.session_id
            || pending.generation != epoch.generation
            || self.controller.snapshot().map(|snapshot| snapshot.phase) != Some(HudPhase::Setup)
        {
            return;
        }
        let excluded = self.overlay.excluded_window();
        if matches!(
            (pending.window, excluded),
            (Some(expected), Some(actual)) if expected != actual
        ) {
            return;
        }
        if !start_ready(
            pending.camera_stop,
            self.camera_stop_completed,
            pending.window,
            excluded,
        ) {
            self.awaiting_start = Some(pending);
            return;
        }
        if !self.sync_gate(now) {
            return;
        }
        self.apply_start_action(now, pending.camera_stop);
    }

    /// Apply a validated Start action. If validation rejects it after the
    /// camera preview was stopped, restart setup preview so the camera tile
    /// does not stay on without a live preview.
    fn apply_start_action(&mut self, now: u64, camera_stop: Option<u64>) {
        let out = self.controller.handle_action(HudAction::Start, now);
        let issued_start = out
            .commands
            .iter()
            .any(|command| matches!(&command.body, HudCommandBody::Start(_)));
        self.apply_output(out, now);
        if issued_start || camera_stop.is_none() {
            return;
        }
        let camera_on = self.controller.snapshot().is_some_and(|snapshot| {
            snapshot.phase == HudPhase::Setup && snapshot.devices.camera_on
        });
        if camera_on {
            let out = self.controller.restore_setup_preview(now);
            self.apply_output(out, now);
        }
    }

    /// Send a deferred direct Start only once the overlay's private window
    /// exclusion is acknowledged and the controller still awaits this exact
    /// command. A newer request, timeout, close, or replacement makes it stale.
    fn retry_deferred_start(&mut self, now: u64) {
        if !self.sync_gate(now) {
            return;
        }
        let Some(command) = self.deferred_start.clone() else {
            return;
        };
        match deferred_start_state(
            self.overlay.excluded_window(),
            self.controller.pending_command(),
            &command,
        ) {
            DeferredStartState::Stale => {
                self.deferred_start = None;
            }
            DeferredStartState::Waiting => {}
            DeferredStartState::Ready => {
                if !self.sync_gate(now) {
                    return;
                }
                self.deferred_start = None;
                self.send_live_command(&command, now);
            }
        }
    }

    fn apply_output(&mut self, out: HudOutput, now: u64) {
        self.dirty = true;
        for effect in out.effects {
            self.apply_effect(effect, now);
        }
        for command in out.commands {
            self.dispatch_command(command, now);
        }
        self.sync_effects();
    }

    fn apply_effect(&mut self, effect: HudEffect, now: u64) {
        match effect {
            HudEffect::Persist(preference) => bridge_settings::persist(preference),
            HudEffect::SessionOpened { .. } => {
                self.dirty = true;
            }
            HudEffect::SessionReset { .. } => {
                self.dirty = true;
                self.stop_camera_preview();
                frames::clear_all();
            }
            HudEffect::RecordingStarted {
                session_id,
                generation,
                start_host_ns,
            } => {
                if let Some(snapshot) = self.controller.snapshot().cloned() {
                    self.effects
                        .start(session_id, generation, start_host_ns, &snapshot);
                }
            }
            HudEffect::RecordingFinished {
                session_id,
                generation,
            } => {
                if let Some(data) = self.effects.finish(session_id, now) {
                    store_finished_effects(session_id, data);
                }
                let _ = self.overlay.shift(session_id, generation, false);
                self.stop_camera_preview();
                frames::clear_session(session_id);
            }
            HudEffect::Closed { session_id, reason } => {
                let _ = self.overlay.hide(session_id);
                self.awaiting_start = None;
                if self
                    .deferred_start
                    .as_ref()
                    .is_some_and(|command| command.session_id == session_id)
                {
                    self.deferred_start = None;
                }
                self.stop_camera_preview();
                frames::clear_session(session_id);
                match reason {
                    HudCloseReason::SetupClosed => {
                        let _ = self.stop_preview();
                        self.effects.discard(Some(session_id));
                    }
                    HudCloseReason::Finished => {
                        if let Some(data) = self.effects.finish(session_id, now) {
                            store_finished_effects(session_id, data);
                        }
                    }
                }
            }
            HudEffect::VisibilityChanged { .. } | HudEffect::DrawChanged { .. } => {}
            HudEffect::InputFallback { .. }
            | HudEffect::InputFailed { .. }
            | HudEffect::WorkerFailed { .. } => {}
            HudEffect::DeliveryFailed { session_id, error } => {
                tracing::warn!(
                    code = error.code,
                    session_id,
                    "recording HUD delivery failed"
                );
            }
            HudEffect::BarMoved { .. } => {}
            #[cfg(test)]
            HudEffect::PermissionDenied => {}
        }
    }

    fn dispatch_command(&mut self, command: HudCommand, now: u64) {
        match &command.body {
            HudCommandBody::Preview(config) => {
                if !Self::gate_enabled() {
                    let _ = self.sync_gate(now);
                    return;
                }
                let _ = self.stop_preview();
                let result = PreviewAudio::start(
                    command.session_id,
                    command.generation,
                    config.clone(),
                    super::transport::notices(),
                );
                if let Some(device) = config.camera.as_deref() {
                    self.camera_preview_touched = true;
                    self.camera
                        .set_preview_on(command.session_id, command.generation, device);
                } else if self.camera_preview_touched {
                    self.camera.set_preview_off();
                }
                let ack = local_ack(
                    &command,
                    match result {
                        Ok(preview) => {
                            self.preview = Some(preview);
                            Ok(HudAckBody::Preview)
                        }
                        Err(error) => Err(error),
                    },
                );
                let out = self.controller.handle_ack(ack, now);
                self.apply_output(out, now);
            }
            HudCommandBody::StopPreview => {
                let stopped = self.stop_preview();
                if self.camera_preview_touched {
                    self.camera.set_preview_off();
                }
                let ack = local_ack(
                    &command,
                    match stopped {
                        Ok(()) => Ok(HudAckBody::PreviewStopped),
                        Err(error) => Err(error),
                    },
                );
                let out = self.controller.handle_ack(ack, now);
                self.apply_output(out, now);
            }
            HudCommandBody::Start(_) => {
                if !Self::gate_enabled() {
                    let _ = self.sync_gate(now);
                    let error = HudError::new("feature_off", "The recording stopped");
                    let out = self.controller.transport_failed(command.cmd_id, error, now);
                    self.apply_output(out, now);
                    return;
                }
                if self.overlay.excluded_window().is_some() {
                    self.send_live_command(&command, now);
                } else if self
                    .controller
                    .pending_command()
                    .is_some_and(|pending| same_command(pending, &command))
                {
                    self.deferred_start = Some(command.clone());
                } else {
                    let error =
                        HudError::new("hud_not_excluded", "Could not update recording controls");
                    let out = self.controller.transport_failed(command.cmd_id, error, now);
                    self.apply_output(out, now);
                }
            }
            HudCommandBody::SetInput { .. } | HudCommandBody::Finish | HudCommandBody::Discard => {
                self.send_live_command(&command, now);
            }
        }
    }

    fn send_live_command(&mut self, command: &HudCommand, now: u64) {
        let control = CaptureControl::Command(CaptureCommand::Hud(command.clone()));
        if let Err(error) = crate::capture_host::send_to_listener(control) {
            tracing::warn!(
                code = "hud_command_send_failed",
                %error,
                "could not send recording HUD command"
            );
            let error = HudError::new("command_failed", "The recording input did not respond");
            let out = self.controller.transport_failed(command.cmd_id, error, now);
            self.apply_output(out, now);
        }
    }

    fn stop_preview(&mut self) -> Result<(), HudError> {
        let Some(preview) = self.preview.take() else {
            return Ok(());
        };
        match preview.stop() {
            Ok(()) => Ok(()),
            Err(error) => {
                tracing::warn!(
                    code = "hud_preview_stop_failed",
                    "could not stop recording HUD preview"
                );
                Err(error)
            }
        }
    }

    fn sync_effects(&mut self) {
        let Some(snapshot) = self.controller.snapshot() else {
            self.effects.discard(None);
            return;
        };
        match snapshot.phase {
            HudPhase::Recording => self.effects.sync(snapshot),
            // Keep effects live while Finish is in flight so final clicks and
            // strokes are captured until the engine acknowledges the stop.
            HudPhase::Processing
                if snapshot
                    .pending_cmd
                    .is_some_and(|pending| pending.kind == HudCommandKind::Finish) => {}
            _ => self.effects.discard(None),
        }
    }

    fn publish(&mut self) {
        let Some(snapshot) = self.controller.snapshot().cloned() else {
            frames::clear_all();
            super::transport::update_session_state(None, None);
            self.dirty = false;
            return;
        };
        let Some(epoch) = self.controller.epoch() else {
            frames::clear_all();
            super::transport::update_session_state(None, None);
            self.dirty = false;
            return;
        };
        if snapshot.phase == HudPhase::Processing || !snapshot.devices.camera_on {
            frames::clear_all();
        }
        let windows: Arc<[HudWindow]> = Arc::from(self.windows.clone());
        let _ = self
            .overlay
            .publish(snapshot.clone(), epoch.generation, windows);
        super::transport::update_session_state(Some(&snapshot), Some(epoch));
        self.dirty = false;
    }

    pub(super) fn cleanup(&mut self) {
        self.awaiting_start = None;
        self.deferred_start = None;
        self.unavailable_epoch = None;
        let _ = self.stop_preview();
        self.camera.shutdown();
        frames::clear_all();
        self.effects.discard(None);
        if let Some(snapshot) = self.controller.snapshot() {
            let _ = self.overlay.hide(snapshot.session_id);
        }
        super::transport::update_session_state(None, None);
        self.registration.clear();
    }
}

/// Host events must match the current session and generation, except one-shot
/// presentation loss and setup cancellation, which stay valid when a preview
/// or Start changed the generation after the overlay emitted them.
pub(super) fn accepts_host_event(
    current_session_id: u64,
    current_generation: u64,
    event_session_id: u64,
    event_generation: u64,
    body: &Body,
) -> bool {
    event_session_id == current_session_id
        && (event_generation == current_generation
            || matches!(body, Body::Unavailable | Body::CancelSetup))
}

/// A Start action becomes a recording command only after both the camera
/// preview stop barrier and the host overlay's private-window exclusion are
/// acknowledged. `window: None` accepts any acknowledged overlay (direct
/// entry), while a host Start event pins its exact overlay window.
pub(super) fn start_ready(
    camera_stop: Option<u64>,
    camera_stop_completed: u64,
    window: Option<u32>,
    excluded_window: Option<u32>,
) -> bool {
    let camera_ready = camera_stop.is_none_or(|stop_id| camera_stop_completed >= stop_id);
    let window_ready = match (window, excluded_window) {
        (Some(expected), Some(actual)) => expected == actual,
        (None, Some(_)) => true,
        _ => false,
    };
    camera_ready && window_ready
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DeferredStartState {
    Ready,
    Waiting,
    Stale,
}

pub(super) fn deferred_start_state(
    excluded: Option<u32>,
    pending: Option<&HudCommand>,
    deferred: &HudCommand,
) -> DeferredStartState {
    if !pending.is_some_and(|command| same_command(command, deferred)) {
        return DeferredStartState::Stale;
    }
    if excluded.is_some() {
        DeferredStartState::Ready
    } else {
        DeferredStartState::Waiting
    }
}

fn same_command(left: &HudCommand, right: &HudCommand) -> bool {
    left.cmd_id == right.cmd_id
        && left.session_id == right.session_id
        && left.generation == right.generation
}

/// Delivers finalized effects to a waiting [`super::finish_effects`] caller.
/// If the receiver timed out and disconnected, keep the data for
/// [`super::take_effects`].
pub(super) fn complete_effects_reply(
    reply: SyncSender<Option<EffectsData>>,
    session_id: u64,
    data: Option<EffectsData>,
) {
    if let Err(error) = reply.try_send(data) {
        let data = match error {
            TrySendError::Full(data) | TrySendError::Disconnected(data) => data,
        };
        if let Some(data) = data {
            store_finished_effects(session_id, data);
        }
    }
}

fn local_ack(command: &HudCommand, result: Result<HudAckBody, HudError>) -> HudAck {
    HudAck {
        cmd_id: command.cmd_id,
        session_id: command.session_id,
        generation: command.generation,
        result,
    }
}

fn host_now_ns() -> u64 {
    capture_core::HostTime::now().as_nanos()
}
