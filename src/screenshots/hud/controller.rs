//! Native HUD session controller. Pure state machine over contract types:
//! no clock reads, no I/O, no spawned threads, and no platform types. The
//! bridge owns settings persistence, worker queues/threads, overlay windows,
//! permission checks, and existing delivery.
//!
//! Split by concern: this file owns session/epoch lifecycle, permission
//! resume, settings/availability/environment reconciliation, the record
//! hotkey bridge, and delivery-failure reporting; [`super::actions`] owns setup
//! and recording actions; [`super::commands`] owns acks, status, and timeouts.

use crate::app_settings::RECORD_MICROPHONE_NONE;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAction, HudCommand, HudCommandBody, HudCommandKind, HudDevices, HudError, HudPhase,
    HudSnapshot, HudVisibility,
};

use super::pending::PendingCommand;
use super::selection;
use super::session::{self, Epoch, Session};
use super::settings::{HudSettings, STOP_DEBOUNCE_NS, resolve_camera_choice};
use super::state::{
    ERR_SELECTION_FALLBACK, HudAvailability, HudCameraCatalog, HudCloseReason, HudEffect,
    HudEnvironment, HudHotkeyOutcome, HudHotkeyResult, HudOpenRequest, HudOutput,
};

pub(crate) struct HudController {
    pub(super) next_session_id: u64,
    pub(super) next_generation: u64,
    pub(super) next_cmd_id: u64,
    pub(super) settings: HudSettings,
    pub(super) availability: HudAvailability,
    pub(super) camera_catalog: HudCameraCatalog,
    pub(super) environment: HudEnvironment,
    pub(super) session: Option<Session>,
    pending_permission: Option<HudOpenRequest>,
    enabled: bool,
}

impl Default for HudController {
    fn default() -> Self {
        Self {
            next_session_id: 1,
            next_generation: 1,
            next_cmd_id: 1,
            settings: HudSettings::default().normalized(),
            availability: HudAvailability::default(),
            camera_catalog: HudCameraCatalog::default(),
            environment: HudEnvironment::default(),
            session: None,
            pending_permission: None,
            enabled: true,
        }
    }
}

impl HudController {
    pub(crate) fn snapshot(&self) -> Option<&HudSnapshot> {
        self.session.as_ref().map(|session| &session.snapshot)
    }

    pub(crate) fn epoch(&self) -> Option<Epoch> {
        self.session.as_ref().map(|session| session.epoch)
    }

    pub(crate) fn pending_command(&self) -> Option<&HudCommand> {
        self.session
            .as_ref()
            .and_then(|session| session.pending.as_ref())
            .map(|pending| &pending.command)
    }

    pub(crate) fn is_open(&self) -> bool {
        self.session.is_some()
    }

    pub(crate) fn is_recording(&self) -> bool {
        self.snapshot()
            .is_some_and(|snapshot| snapshot.phase == HudPhase::Recording)
    }

    pub(super) fn gate_enabled(&self) -> bool {
        self.enabled
    }

    #[cfg(test)]
    pub(crate) fn pending_permission(&self) -> Option<&HudOpenRequest> {
        self.pending_permission.as_ref()
    }

    pub(crate) fn next_deadline_ns(&self) -> Option<u64> {
        self.session
            .as_ref()
            .and_then(|session| session.pending.as_ref())
            .map(|pending| pending.deadline_ns)
    }

    pub(super) fn allocate_session_id(&mut self) -> u64 {
        let id = self.next_session_id;
        self.next_session_id += 1;
        id
    }

    pub(super) fn allocate_generation(&mut self) -> u64 {
        let generation = self.next_generation;
        self.next_generation += 1;
        generation
    }

    pub(super) fn make_command(&mut self, epoch: Epoch, body: HudCommandBody) -> HudCommand {
        let cmd_id = self.next_cmd_id;
        self.next_cmd_id += 1;
        HudCommand::new(cmd_id, epoch.session_id, epoch.generation, body)
    }

    pub(super) fn make_pending(
        &mut self,
        epoch: Epoch,
        body: HudCommandBody,
        now_ns: u64,
    ) -> PendingCommand {
        let command = self.make_command(epoch, body);
        PendingCommand::new(command, now_ns)
    }

    pub(super) fn send_pending(
        &mut self,
        session: &mut Session,
        body: HudCommandBody,
        now_ns: u64,
        out: &mut HudOutput,
    ) {
        let pending = self.make_pending(session.epoch, body, now_ns);
        out.commands.push(pending.command.clone());
        session.set_pending(Some(pending));
    }

    /// Emit a Preview command for the current setup configuration. A changed
    /// preview configuration gets a fresh generation so old worker frames and
    /// acks are stale; `force_bump` also fences the preview stopped by Start.
    pub(super) fn sync_preview(
        &mut self,
        session: &mut Session,
        now_ns: u64,
        out: &mut HudOutput,
        force_bump: bool,
    ) {
        if !self.enabled || session.snapshot.phase != HudPhase::Setup {
            return;
        }
        if session.direct_ready && session.preview_config.is_none() && !force_bump {
            return;
        }
        let config = session::preview_config(&session.snapshot);
        if !force_bump && session.preview_config.as_ref() == Some(&config) {
            return;
        }
        if force_bump || session.preview_config.is_some() {
            let generation = self.allocate_generation();
            session.epoch.generation = generation;
        }
        let pending = self.make_pending(
            session.epoch,
            HudCommandBody::Preview(config.clone()),
            now_ns,
        );
        out.commands.push(pending.command.clone());
        session.set_pending(Some(pending));
        session.preview_config = Some(config);
    }

    fn apply_settings_to_new_snapshot(&self, snapshot: &mut HudSnapshot, settings: &HudSettings) {
        snapshot.set_visibility(settings.visibility());
        snapshot.options = settings.options;
        snapshot.camera_frame = settings.camera_frame;
        snapshot.devices =
            session::devices_from_settings(settings, &self.availability, &self.camera_catalog);
    }

    /// Refresh setup camera devices from a fenced authorized-only listing.
    /// Setup mirrors the catalog and preserves a still-valid selected stable
    /// ID; recording keeps its live camera activation/selection and only
    /// learns the catalog used by the live control.
    pub(crate) fn set_camera_catalog(
        &mut self,
        catalog: HudCameraCatalog,
        now_ns: u64,
    ) -> HudOutput {
        let catalog = catalog.normalized();
        if self.camera_catalog == catalog {
            return HudOutput::default();
        }
        self.camera_catalog = catalog;
        let mut out = HudOutput::default();
        let Some(mut session) = self.session.take() else {
            return out;
        };
        if session.snapshot.phase == HudPhase::Setup && session.blocking_pending() {
            self.session = Some(session);
            return out;
        }
        match session.snapshot.phase {
            HudPhase::Setup => {
                if !self.enabled {
                    self.close_setup_into(&session, &mut out);
                    return out;
                }
                self.refresh_camera_for_setup(&mut session.snapshot.devices);
                self.sync_preview(&mut session, now_ns, &mut out, false);
            }
            HudPhase::Recording | HudPhase::Processing => {
                session.snapshot.devices.cameras = self.camera_catalog.cameras.clone();
                session.snapshot.devices.camera_labels = self.camera_catalog.labels.clone();
                session.snapshot.devices.camera_available = self.camera_catalog.available;
            }
        }
        self.session = Some(session);
        out
    }

    pub(super) fn refresh_camera_for_setup(&self, devices: &mut HudDevices) {
        devices.cameras = self.camera_catalog.cameras.clone();
        devices.camera_labels = self.camera_catalog.labels.clone();
        devices.camera_available = self.camera_catalog.available;
        devices.camera = resolve_camera_choice(&devices.camera, &self.camera_catalog);
        if !devices.camera_available {
            devices.camera_on = false;
        }
    }

    /// Open the setup HUD for a recording entry. An active Recording session
    /// is never replaced; a Setup session with a blocking Start is also left
    /// alone. Replacing a plain setup session stops its old preview first.
    /// A disabled product gate rejects every open and starts no preview.
    pub(crate) fn open(&mut self, request: HudOpenRequest, now_ns: u64) -> HudOutput {
        self.open_with_preview(request, now_ns, true, false)
    }

    /// Open a ready selected area, window, or display directly from a picker.
    /// The exact selection is retained, no setup preview starts, and the
    /// caller can immediately issue Start; the Start command stays pending
    /// until the host acknowledges exclusion. The regular setup editor's
    /// minimum area side is not applied to a ready picker selection.
    pub(crate) fn open_direct(&mut self, request: HudOpenRequest, now_ns: u64) -> HudOutput {
        if !self.enabled
            || !selection::direct_selection_is_valid(
                &request.selection,
                request.target,
                &self.environment,
            )
        {
            return HudOutput::default();
        }
        self.open_with_preview(request, now_ns, false, true)
    }

    fn open_with_preview(
        &mut self,
        request: HudOpenRequest,
        now_ns: u64,
        preview: bool,
        direct_ready: bool,
    ) -> HudOutput {
        if !self.enabled {
            return HudOutput::default();
        }
        if let Some(session) = self.session.as_ref()
            && (matches!(
                session.snapshot.phase,
                HudPhase::Recording | HudPhase::Processing
            ) || session.blocking_pending())
        {
            return HudOutput::default();
        }
        let mut out = HudOutput::default();
        if let Some(old) = self.session.take()
            && old.snapshot.phase == HudPhase::Setup
            && (old.preview_config.is_some() || old.preview_pending())
        {
            let stop = self.make_command(old.epoch, HudCommandBody::StopPreview);
            out.commands.push(stop);
        }
        self.pending_permission = None;

        let session_id = self.allocate_session_id();
        let generation = self.allocate_generation();
        let mut snapshot = HudSnapshot::new(session_id, request.target, request.selection);
        self.apply_settings_to_new_snapshot(&mut snapshot, &self.settings);
        let mut session = Session::new(snapshot, generation);
        session.epoch = Epoch {
            session_id,
            generation,
        };
        session.direct_ready = direct_ready;
        out.effects.push(HudEffect::SessionOpened {
            session_id,
            generation,
            entry: request.entry,
        });
        if preview {
            self.sync_preview(&mut session, now_ns, &mut out, false);
        }
        self.session = Some(session);
        out
    }

    /// Remember the latest recording entry waiting for Screen Recording
    /// permission. A later request replaces the earlier intent/mode fully.
    /// A disabled gate never queues a permission resume.
    #[cfg(test)]
    pub(crate) fn await_permission(&mut self, request: HudOpenRequest) {
        if !self.enabled {
            return;
        }
        self.pending_permission = Some(request);
    }

    /// The permission helper returned. Denial never opens the HUD and never
    /// falls back to Annotate; a grant resumes the latest saved request with
    /// the latest settings and device availability.
    #[cfg(test)]
    pub(crate) fn permission_resolved(&mut self, granted: bool, now_ns: u64) -> HudOutput {
        let Some(request) = self.pending_permission.take() else {
            return HudOutput::default();
        };
        if !granted {
            let mut out = HudOutput::default();
            out.effects.push(HudEffect::PermissionDenied);
            return out;
        }
        self.open(
            HudOpenRequest {
                entry: super::state::HudEntry::PermissionResume,
                target: request.target,
                selection: request.selection,
            },
            now_ns,
        )
    }

    /// Close setup and stop its preview. Recording is never stopped or hidden
    /// here: only explicit Finish/Discard (or a record-hotkey stop) ends it.
    pub(crate) fn close_setup(&mut self, _now_ns: u64) -> HudOutput {
        let Some(session) = self.session.take() else {
            return HudOutput::default();
        };
        if session.snapshot.phase != HudPhase::Setup || session.blocking_pending() {
            self.session = Some(session);
            return HudOutput::default();
        }
        let mut out = HudOutput::default();
        self.close_setup_into(&session, &mut out);
        out
    }

    /// Close a setup session even with a pending preview/command, dropping its
    /// pending command. Used for a deferred unsent Start or unavailable
    /// presentation where no engine take exists.
    pub(crate) fn abandon_setup(&mut self, _now_ns: u64) -> HudOutput {
        let Some(session) = self.session.take() else {
            return HudOutput::default();
        };
        if session.snapshot.phase != HudPhase::Setup {
            self.session = Some(session);
            return HudOutput::default();
        }
        self.pending_permission = None;
        let mut out = HudOutput::default();
        self.close_setup_into(&session, &mut out);
        out
    }

    pub(super) fn close_setup_into(&mut self, session: &Session, out: &mut HudOutput) {
        if session.snapshot.phase == HudPhase::Setup
            && (session.preview_config.is_some() || session.preview_pending())
        {
            let stop = self.make_command(session.epoch, HudCommandBody::StopPreview);
            out.commands.push(stop);
        }
        out.effects.push(HudEffect::Closed {
            session_id: session.epoch.session_id,
            reason: HudCloseReason::SetupClosed,
        });
    }

    /// Reconcile the effective product gate. Disabling closes an idle or
    /// preview-only setup; an active recording or a sent pending Start is
    /// retained so the take can either finish or resolve its Start ack.
    pub(crate) fn set_enabled(&mut self, enabled: bool, _now_ns: u64) -> HudOutput {
        self.enabled = enabled;
        if enabled {
            return HudOutput::default();
        }
        self.pending_permission = None;
        let Some(session) = self.session.as_ref() else {
            return HudOutput::default();
        };
        let pending_start = session
            .pending
            .as_ref()
            .is_some_and(|pending| matches!(pending.kind(), HudCommandKind::Start));
        if matches!(
            session.snapshot.phase,
            HudPhase::Recording | HudPhase::Processing
        ) || pending_start
        {
            return HudOutput::default();
        }
        let Some(session) = self.session.take() else {
            return HudOutput::default();
        };
        let mut out = HudOutput::default();
        self.close_setup_into(&session, &mut out);
        out
    }

    /// The overlay presentation became unavailable. An active recording is
    /// preserved; a setup with a sent Start waits for its ack/timeout, while
    /// every other setup closes without starting a preview.
    pub(crate) fn presentation_unavailable(&mut self, _now_ns: u64) -> HudOutput {
        let Some(session) = self.session.as_mut() else {
            return HudOutput::default();
        };
        let pending_start = session
            .pending
            .as_ref()
            .is_some_and(|pending| matches!(pending.kind(), HudCommandKind::Start));
        if matches!(
            session.snapshot.phase,
            HudPhase::Recording | HudPhase::Processing
        ) || pending_start
        {
            session.presentation_unavailable = true;
            return HudOutput::default();
        }
        let Some(session) = self.session.take() else {
            return HudOutput::default();
        };
        self.pending_permission = None;
        let mut out = HudOutput::default();
        self.close_setup_into(&session, &mut out);
        out
    }

    /// Reconcile persisted settings. Setup mirrors changed preferences;
    /// Recording keeps its live devices/options/timer and only applies
    /// persisted visibility (hiding immediately disables that snapshot
    /// effect). Settings never stop an active clip.
    pub(crate) fn apply_settings(&mut self, settings: HudSettings, now_ns: u64) -> HudOutput {
        let new = settings.normalized();
        let old = std::mem::replace(&mut self.settings, new.clone());
        let mut out = HudOutput::default();
        if old == new {
            return out;
        }
        let Some(mut session) = self.session.take() else {
            return out;
        };
        if session.snapshot.phase == HudPhase::Setup && session.blocking_pending() {
            if new.visibility() != old.visibility() {
                apply_visibility(&mut session, new.visibility(), &mut out);
            }
            self.session = Some(session);
            return out;
        }
        match session.snapshot.phase {
            HudPhase::Setup => {
                if !self.enabled {
                    self.close_setup_into(&session, &mut out);
                    return out;
                }
                if new.target != old.target && !session.snapshot.selection.is_empty_area() {
                    selection::apply_target(
                        &mut session.snapshot.selection,
                        &mut session.snapshot.target,
                        new.target,
                    );
                }
                if new.visibility() != old.visibility() {
                    apply_visibility(&mut session, new.visibility(), &mut out);
                }
                if new.options != old.options {
                    session.snapshot.options = new.options;
                }
                if new.microphone != old.microphone {
                    session.snapshot.devices.microphone = new.microphone.clone();
                    session.snapshot.devices.microphone_on =
                        new.microphone != RECORD_MICROPHONE_NONE;
                }
                if new.system_audio != old.system_audio {
                    session.snapshot.devices.system_audio =
                        new.system_audio && session.snapshot.devices.system_audio_available;
                }
                if new.camera_frame != old.camera_frame {
                    session.snapshot.camera_frame = new.camera_frame;
                }
                if new.camera != old.camera {
                    session.snapshot.devices.camera =
                        resolve_camera_choice(&new.camera, &self.camera_catalog);
                }
                self.sync_preview(&mut session, now_ns, &mut out, false);
            }
            HudPhase::Recording | HudPhase::Processing => {
                if new.visibility() != old.visibility() {
                    apply_visibility(&mut session, new.visibility(), &mut out);
                }
            }
        }
        self.session = Some(session);
        out
    }

    /// Update real device availability. Setup updates its lists, effective
    /// flags, and preview; Recording keeps its live input state and stores the
    /// new availability for the next session.
    pub(crate) fn set_availability(
        &mut self,
        availability: HudAvailability,
        now_ns: u64,
    ) -> HudOutput {
        let availability = availability.normalized();
        if self.availability == availability {
            return HudOutput::default();
        }
        self.availability = availability.clone();
        let mut out = HudOutput::default();
        let Some(mut session) = self.session.take() else {
            return out;
        };
        if session.snapshot.phase == HudPhase::Setup && session.blocking_pending() {
            self.session = Some(session);
            return out;
        }
        if session.snapshot.phase == HudPhase::Setup {
            if !self.enabled {
                self.close_setup_into(&session, &mut out);
                return out;
            }
            let was_system_available = session.snapshot.devices.system_audio_available;
            session.snapshot.devices.microphones = availability.microphones;
            session.snapshot.devices.system_audio_available = availability.system_audio_available;
            if !availability.system_audio_available {
                session.snapshot.devices.system_audio = false;
            } else if !was_system_available {
                session.snapshot.devices.system_audio = self.settings.system_audio;
            }
            self.sync_preview(&mut session, now_ns, &mut out, false);
        }
        self.session = Some(session);
        out
    }

    /// Update the host's display/window catalog. Setup recovers an invalid
    /// selection to the nearest valid one with a notice; Recording freezes its
    /// selection.
    pub(crate) fn set_environment(&mut self, environment: HudEnvironment) -> HudOutput {
        self.environment = environment;
        let mut out = HudOutput::default();
        let Some(mut session) = self.session.take() else {
            return out;
        };
        if session.snapshot.phase == HudPhase::Setup && !session.blocking_pending() && !self.enabled
        {
            self.close_setup_into(&session, &mut out);
            return out;
        }
        if session.snapshot.phase == HudPhase::Setup
            && !session.blocking_pending()
            && !selection::selection_is_valid(
                &session.snapshot.selection,
                session.snapshot.target,
                &self.environment,
            )
        {
            let mut next_selection = session.snapshot.selection.clone();
            let mut target = session.snapshot.target;
            if selection::reconcile_selection(&mut next_selection, &mut target, &self.environment) {
                session.snapshot.selection = next_selection;
                session.snapshot.target = target;
                if !session.snapshot.selection.is_empty_area() {
                    session.snapshot.status = Some(ERR_SELECTION_FALLBACK);
                }
            }
        }
        self.session = Some(session);
        out
    }

    pub(crate) fn handle_action(&mut self, action: HudAction, now_ns: u64) -> HudOutput {
        let mut out = HudOutput::default();
        let Some(mut session) = self.session.take() else {
            return out;
        };
        self.action_with_session(&mut session, action, now_ns, &mut out);
        self.session = Some(session);
        out
    }

    /// Explicit stop request (not the debounced hotkey): sends Finish now for
    /// an active recording. A pending input ack is superseded and ignored as
    /// stale; no-op for Setup or when Finish/Discard is already in flight.
    pub(crate) fn stop_recording(&mut self, now_ns: u64) -> HudOutput {
        let mut out = HudOutput::default();
        let Some(mut session) = self.session.take() else {
            return out;
        };
        if session.snapshot.phase == HudPhase::Recording {
            let busy = session.pending.as_ref().is_some_and(|pending| {
                matches!(
                    pending.kind(),
                    HudCommandKind::Finish | HudCommandKind::Discard
                )
            });
            if !busy {
                session.snapshot.confirming_discard = false;
                session.snapshot.status = None;
                session.snapshot.phase = HudPhase::Processing;
                self.send_pending(&mut session, HudCommandBody::Finish, now_ns, &mut out);
            }
        }
        self.session = Some(session);
        out
    }

    /// The record hotkey bridge. The host checks existing capture_host
    /// recordings first (legacy clip stop/Annotate busy); for a v15 session
    /// this stops Recording (after the 450 ms start debounce, without checking
    /// product gates), focuses Setup, or reports Open when idle.
    pub(crate) fn press_record_hotkey(&mut self, now_ns: u64) -> HudHotkeyResult {
        let mut out = HudOutput::default();
        let Some(mut session) = self.session.take() else {
            return HudHotkeyResult {
                outcome: HudHotkeyOutcome::Open,
                output: out,
            };
        };
        let outcome = match session.snapshot.phase {
            HudPhase::Setup => HudHotkeyOutcome::AlreadyOpen,
            HudPhase::Recording => {
                let busy = session.pending.as_ref().is_some_and(|pending| {
                    matches!(
                        pending.kind(),
                        HudCommandKind::Finish | HudCommandKind::Discard
                    )
                });
                let started = session.snapshot.timer_start_host_ns.unwrap_or(now_ns);
                if busy {
                    HudHotkeyOutcome::Busy
                } else if now_ns.saturating_sub(started) < STOP_DEBOUNCE_NS {
                    HudHotkeyOutcome::Debounced
                } else {
                    session.snapshot.confirming_discard = false;
                    session.snapshot.status = None;
                    session.snapshot.phase = HudPhase::Processing;
                    let pending = self.make_pending(session.epoch, HudCommandBody::Finish, now_ns);
                    out.commands.push(pending.command.clone());
                    session.set_pending(Some(pending));
                    HudHotkeyOutcome::Finish
                }
            }
            HudPhase::Processing => HudHotkeyOutcome::Busy,
        };
        self.session = Some(session);
        HudHotkeyResult {
            outcome,
            output: out,
        }
    }

    /// Delivery completes for the HUD session that started this take. Stale
    /// session ids are ignored. Either outcome closes the Processing HUD for
    /// this session; a failure also reports through the delivery error path
    /// without reopening the HUD, restoring recording, or mutating a newer
    /// session.
    pub(crate) fn finish_delivery(
        &mut self,
        session_id: u64,
        result: Result<(), HudError>,
    ) -> HudOutput {
        let mut out = HudOutput::default();
        let Some(session) = self.session.as_ref() else {
            return out;
        };
        if session.epoch.session_id != session_id {
            return out;
        }
        self.session = None;
        out.effects.push(HudEffect::Closed {
            session_id,
            reason: HudCloseReason::Finished,
        });
        if let Err(error) = result {
            out.effects
                .push(HudEffect::DeliveryFailed { session_id, error });
        }
        out
    }
}

fn apply_visibility(session: &mut Session, visibility: HudVisibility, out: &mut HudOutput) {
    let previous = session.snapshot.visibility;
    session.snapshot.set_visibility(visibility);
    if session.snapshot.visibility != previous {
        out.effects.push(HudEffect::VisibilityChanged {
            session_id: session.epoch.session_id,
            generation: session.epoch.generation,
            visibility: session.snapshot.visibility,
        });
    }
}
