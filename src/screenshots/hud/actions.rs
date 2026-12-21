//! Setup and live action processing for [`HudController`]. Split from the
//! lifecycle module to keep each controller file small and focused.

use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind};
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_NONE, HudAction, HudCameraFrame, HudCommandBody, HudDevice, HudError, HudInputChannel,
    HudOption, HudPhase, HudStartSpec,
};

use super::controller::HudController;
use super::selection;
use super::session::Session;
use super::settings::normalize_microphone_setting;
use super::state::{
    ERR_CAMERA_UNAVAILABLE, ERR_SYSTEM_AUDIO_UNAVAILABLE, HudEffect, HudOutput, HudPreference,
    selection_error,
};

impl HudController {
    pub(super) fn action_with_session(
        &mut self,
        session: &mut Session,
        action: HudAction,
        now_ns: u64,
        out: &mut HudOutput,
    ) {
        if let HudAction::MoveBar { display_id, origin } = &action {
            out.effects.push(HudEffect::BarMoved {
                display_id: *display_id,
                origin: *origin,
            });
            return;
        }
        match session.snapshot.phase {
            HudPhase::Setup => self.setup_action(session, action, now_ns, out),
            HudPhase::Recording => self.recording_action(session, action, now_ns, out),
        }
    }

    fn persist(&mut self, preference: HudPreference, out: &mut HudOutput) {
        match &preference {
            HudPreference::RecordKind(kind) => self.settings.target = *kind,
            HudPreference::ShowClicks(on) => self.settings.show_clicks = *on,
            HudPreference::ShowShortcuts(on) => self.settings.show_shortcuts = *on,
            HudPreference::Microphone(id) => self.settings.microphone = id.clone(),
            HudPreference::SystemAudio(on) => self.settings.system_audio = *on,
            HudPreference::Video(option) => match option {
                HudOption::CameraFrame(_) => {}
                other => {
                    let mut ignored_frame = HudCameraFrame::Circle;
                    (*other).apply(&mut self.settings.options, &mut ignored_frame);
                }
            },
        }
        out.effects.push(HudEffect::Persist(preference));
    }

    fn setup_action(
        &mut self,
        session: &mut Session,
        action: HudAction,
        now_ns: u64,
        out: &mut HudOutput,
    ) {
        if session.blocking_pending() {
            return;
        }
        match action {
            HudAction::Target(kind) => {
                let previous = session.snapshot.target;
                let mut next_selection = session.snapshot.selection.clone();
                let mut target = previous;
                selection::apply_target(&mut next_selection, &mut target, kind);
                session.snapshot.selection = next_selection;
                session.snapshot.target = target;
                if previous != kind {
                    self.persist(HudPreference::RecordKind(kind), out);
                }
                session.snapshot.status = None;
            }
            HudAction::Window(window) => {
                if let Some(next_selection) = selection::window_selection(
                    &session.snapshot.selection,
                    window,
                    &self.environment,
                ) {
                    let previous = session.snapshot.target;
                    session.snapshot.selection = next_selection;
                    session.snapshot.target = RecordKind::Window;
                    if previous != RecordKind::Window {
                        self.persist(HudPreference::RecordKind(RecordKind::Window), out);
                    }
                    session.snapshot.status = None;
                }
            }
            HudAction::Area(frame) => {
                if let Some(next_selection) =
                    selection::area_selection(&session.snapshot.selection, frame, &self.environment)
                {
                    let previous = session.snapshot.target;
                    session.snapshot.selection = next_selection;
                    session.snapshot.target = RecordKind::Area;
                    if previous != RecordKind::Area {
                        self.persist(HudPreference::RecordKind(RecordKind::Area), out);
                    }
                    session.snapshot.status = None;
                }
            }
            HudAction::Dimension { width, height } => {
                if let Some(next_selection) =
                    selection::dimension_selection(&session.snapshot.selection, width, height)
                {
                    let previous = session.snapshot.target;
                    session.snapshot.selection = next_selection;
                    session.snapshot.target = RecordKind::Area;
                    if previous != RecordKind::Area {
                        self.persist(HudPreference::RecordKind(RecordKind::Area), out);
                    }
                    session.snapshot.status = None;
                }
            }
            HudAction::Tile(channel) => self.setup_tile(session, channel, now_ns, out),
            HudAction::Device(device) => self.setup_device(session, device, now_ns, out),
            HudAction::Option(option) => {
                if let HudOption::CameraFrame(frame) = option {
                    // Camera is deferred: reject any frame change attempt, keep
                    // the default Circle frame, and persist no camera pref.
                    // Restore defaults' Circle request is an already-current no-op.
                    if frame != HudCameraFrame::Circle {
                        session.snapshot.status = Some(ERR_CAMERA_UNAVAILABLE);
                    }
                    return;
                }
                let old_options = session.snapshot.options;
                session.snapshot.apply_option(option);
                if session.snapshot.options != old_options {
                    self.persist(HudPreference::Video(option), out);
                    session.snapshot.status = None;
                }
            }
            HudAction::ShowClicks(show) => {
                let previous = session.snapshot.visibility.show_clicks;
                if previous != show {
                    session.snapshot.set_show_clicks(show);
                    self.persist(HudPreference::ShowClicks(show), out);
                    out.effects.push(HudEffect::VisibilityChanged {
                        session_id: session.epoch.session_id,
                        generation: session.epoch.generation,
                        visibility: session.snapshot.visibility,
                    });
                    session.snapshot.status = None;
                }
            }
            HudAction::ShowShortcuts(show) => {
                let previous = session.snapshot.visibility.show_shortcuts;
                if previous != show {
                    session.snapshot.set_show_shortcuts(show);
                    self.persist(HudPreference::ShowShortcuts(show), out);
                    out.effects.push(HudEffect::VisibilityChanged {
                        session_id: session.epoch.session_id,
                        generation: session.epoch.generation,
                        visibility: session.snapshot.visibility,
                    });
                    session.snapshot.status = None;
                }
            }
            HudAction::ClickHighlights(on) => {
                let next = on && session.snapshot.visibility.show_clicks;
                if session.snapshot.effects.clicks != next {
                    session.snapshot.set_clicks(on);
                    session.snapshot.status = None;
                }
            }
            HudAction::Keystrokes(on) => {
                let next = on && session.snapshot.visibility.show_shortcuts;
                if session.snapshot.effects.keys != next {
                    session.snapshot.set_keystrokes(on);
                    session.snapshot.status = None;
                }
            }
            HudAction::Start => self.start_recording(session, now_ns, out),
            HudAction::Draw(_)
            | HudAction::Finish
            | HudAction::AskDiscard
            | HudAction::Keep
            | HudAction::ConfirmDiscard
            | HudAction::OpenSettings
            | HudAction::MoveBar { .. } => {}
        }
    }

    fn setup_tile(
        &mut self,
        session: &mut Session,
        channel: HudInputChannel,
        now_ns: u64,
        out: &mut HudOutput,
    ) {
        match channel {
            HudInputChannel::Microphone => {
                if !session.snapshot.devices.microphone_on
                    && session.snapshot.devices.microphone == RECORD_MICROPHONE_NONE
                {
                    session.snapshot.devices.microphone = RECORD_MICROPHONE_DEFAULT.to_owned();
                }
                session.snapshot.devices.microphone_on = !session.snapshot.devices.microphone_on;
                let persisted = if session.snapshot.devices.microphone_on {
                    session.snapshot.devices.microphone.clone()
                } else {
                    RECORD_MICROPHONE_NONE.to_owned()
                };
                if self.settings.microphone != persisted {
                    self.persist(HudPreference::Microphone(persisted), out);
                }
                session.snapshot.status = None;
                self.sync_preview(session, now_ns, out, false);
            }
            HudInputChannel::SystemAudio => {
                if !session.snapshot.devices.system_audio_available {
                    session.snapshot.status = Some(ERR_SYSTEM_AUDIO_UNAVAILABLE);
                    return;
                }
                let on = !session.snapshot.devices.system_audio;
                session.snapshot.devices.system_audio = on;
                if self.settings.system_audio != on {
                    self.persist(HudPreference::SystemAudio(on), out);
                }
                session.snapshot.status = None;
                self.sync_preview(session, now_ns, out, false);
            }
            HudInputChannel::Camera => {
                // Camera is deferred and disabled always; reject even an
                // injected tile action without changing state or persisting.
                session.snapshot.status = Some(ERR_CAMERA_UNAVAILABLE);
            }
        }
    }

    fn setup_device(
        &mut self,
        session: &mut Session,
        device: HudDevice,
        now_ns: u64,
        out: &mut HudOutput,
    ) {
        match device {
            HudDevice::Microphone(id) => {
                let value = normalize_microphone_setting(&id);
                let on = value != RECORD_MICROPHONE_NONE;
                session.snapshot.devices.microphone = value.clone();
                session.snapshot.devices.microphone_on = on;
                let persisted = if on {
                    value
                } else {
                    RECORD_MICROPHONE_NONE.to_owned()
                };
                if self.settings.microphone != persisted {
                    self.persist(HudPreference::Microphone(persisted), out);
                }
                session.snapshot.status = None;
                self.sync_preview(session, now_ns, out, false);
            }
            HudDevice::Camera(_) => {
                // Camera is deferred and disabled always; reject any device
                // choice even when injected, without changing state or prefs.
                session.snapshot.status = Some(ERR_CAMERA_UNAVAILABLE);
            }
        }
    }

    fn validate_start(&self, session: &Session) -> Result<HudStartSpec, HudError> {
        let snapshot = &session.snapshot;
        let valid = if session.direct_ready {
            selection::direct_selection_is_valid(
                &snapshot.selection,
                snapshot.target,
                &self.environment,
            )
        } else {
            selection::selection_is_valid(&snapshot.selection, snapshot.target, &self.environment)
        };
        if !valid {
            return Err(selection_error(snapshot.target));
        }
        if snapshot.devices.camera_on
            || snapshot.devices.camera_available
            || snapshot.devices.camera != CAMERA_NONE
            || !snapshot.devices.cameras.is_empty()
        {
            // Camera is deferred: reject a poisoned/injected camera state.
            return Err(ERR_CAMERA_UNAVAILABLE);
        }
        if snapshot.devices.system_audio && !snapshot.devices.system_audio_available {
            return Err(ERR_SYSTEM_AUDIO_UNAVAILABLE);
        }
        let mut spec = snapshot.start_spec();
        // Live enable of an initially-off input needs a usable device
        // identity in the Start payload even though the input starts off.
        if !spec.microphone_on && spec.microphone == RECORD_MICROPHONE_NONE {
            spec.microphone = RECORD_MICROPHONE_DEFAULT.to_owned();
        }
        // Camera stays disabled always: no camera device, frame, or overlay.
        spec.camera = CAMERA_NONE.to_owned();
        spec.camera_on = false;
        spec.camera_frame = HudCameraFrame::Circle;
        Ok(spec)
    }

    fn start_recording(&mut self, session: &mut Session, now_ns: u64, out: &mut HudOutput) {
        match self.validate_start(session) {
            Ok(spec) => {
                let old_epoch = session.epoch;
                let generation = self.allocate_generation();
                session.epoch.generation = generation;
                if session.preview_config.is_some() || session.preview_pending() {
                    let stop = self.make_command(old_epoch, HudCommandBody::StopPreview);
                    out.commands.push(stop);
                }
                let pending = self.make_pending(session.epoch, HudCommandBody::Start(spec), now_ns);
                out.commands.push(pending.command.clone());
                session.set_pending(Some(pending));
                session.preview_config = None;
                session.snapshot.status = None;
                session.snapshot.confirming_discard = false;
            }
            Err(error) => {
                session.snapshot.status = Some(error);
            }
        }
    }

    fn recording_action(
        &mut self,
        session: &mut Session,
        action: HudAction,
        now_ns: u64,
        out: &mut HudOutput,
    ) {
        match action {
            HudAction::Tile(channel) => self.toggle_input(session, channel, now_ns, out),
            HudAction::Draw(on) => {
                if session.blocking_pending() || session.snapshot.confirming_discard {
                    return;
                }
                if session.snapshot.effects.draw != on {
                    session.snapshot.set_draw(on);
                    out.effects.push(HudEffect::DrawChanged {
                        session_id: session.epoch.session_id,
                        generation: session.epoch.generation,
                        draw: on,
                    });
                }
            }
            HudAction::AskDiscard => {
                if !session.blocking_pending() {
                    session.snapshot.confirming_discard = true;
                }
            }
            HudAction::Keep => {
                if !session.blocking_pending() {
                    session.snapshot.confirming_discard = false;
                }
            }
            HudAction::ConfirmDiscard => {
                if session.blocking_pending() || !session.snapshot.confirming_discard {
                    return;
                }
                session.snapshot.status = None;
                self.send_pending(session, HudCommandBody::Discard, now_ns, out);
            }
            HudAction::Finish => {
                if session.blocking_pending() {
                    return;
                }
                session.snapshot.confirming_discard = false;
                session.snapshot.status = None;
                self.send_pending(session, HudCommandBody::Finish, now_ns, out);
            }
            HudAction::Device(HudDevice::Camera(_)) => {
                // Camera is deferred and disabled always; reject injected
                // camera device attempts even during a take.
                session.snapshot.status = Some(ERR_CAMERA_UNAVAILABLE);
            }
            HudAction::Option(HudOption::CameraFrame(frame)) => {
                if frame != HudCameraFrame::Circle {
                    session.snapshot.status = Some(ERR_CAMERA_UNAVAILABLE);
                }
            }
            HudAction::OpenSettings
            | HudAction::MoveBar { .. }
            | HudAction::Target(_)
            | HudAction::Window(_)
            | HudAction::Area(_)
            | HudAction::Dimension { .. }
            | HudAction::Device(_)
            | HudAction::Option(_)
            | HudAction::ShowClicks(_)
            | HudAction::ShowShortcuts(_)
            | HudAction::ClickHighlights(_)
            | HudAction::Keystrokes(_)
            | HudAction::Start => {}
        }
    }

    fn toggle_input(
        &mut self,
        session: &mut Session,
        channel: HudInputChannel,
        now_ns: u64,
        out: &mut HudOutput,
    ) {
        if session.blocking_pending() || session.snapshot.confirming_discard {
            return;
        }
        if channel == HudInputChannel::Camera {
            // Camera is deferred and disabled always; reject even injected
            // live toggles: no SetInput command, no state or pref change.
            session.snapshot.status = Some(ERR_CAMERA_UNAVAILABLE);
            return;
        }
        let desired = match channel {
            HudInputChannel::Microphone => !session.snapshot.devices.microphone_on,
            HudInputChannel::SystemAudio => !session.snapshot.devices.system_audio,
            HudInputChannel::Camera => unreachable!(),
        };
        if desired
            && channel == HudInputChannel::SystemAudio
            && !session.snapshot.devices.system_audio_available
        {
            session.snapshot.status = Some(ERR_SYSTEM_AUDIO_UNAVAILABLE);
            return;
        }
        self.send_pending(
            session,
            HudCommandBody::SetInput {
                channel,
                on: desired,
            },
            now_ns,
            out,
        );
    }
}
