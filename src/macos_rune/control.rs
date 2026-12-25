//! The macOS host of `hex` control commands ([`crate::control`]). The main
//! thread answers what it owns (the window, the menu bar's meeting state,
//! settings saves) and hands commands that wait on the listener or the
//! window to a short-lived thread, so a slow answer never stalls the run loop.
//! Commands only the listener answers (`hex dictation`, `hex paste-last`)
//! skip the main thread: the control thread hands them over at once
//! ([`answer_off_main`]).

use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use crate::app_settings::AppSettings;
use crate::control::{
    self, CaptureReport, CaptureSnapshot, CaptureState, ControlCall, ControlCommand, ControlError,
    ControlReply, ControlResponse, FeatureReport, ListenerReport, MeetingReport, ModelReport, Pane,
    PermissionReport, RemoteStatusReport, StatusReport, WindowReport, settings,
};
use crate::desktop::host::{DesktopAction, DesktopUpdateStatus};
use crate::desktop::onboarding::PermissionState;
use crate::meeting::watcher::{ControllerEvent, MeetingMenuState};
use crate::recognition::RecognitionControl;
use crate::rune_ui::{Destination, Ui};

use super::{Pump, Request, RuntimeHandle, show, window_visible};

/// How long a command waits for the listener's answer.
const LISTENER_TIMEOUT: Duration = Duration::from_secs(3);
const WINDOW_TIMEOUT: Duration = Duration::from_secs(1);
/// How long `meetings record|stop` and `model use` wait to confirm, inside
/// the local API's own control deadline.
const CONFIRM_WAIT: Duration = Duration::from_secs(8);
/// Lets the local API write the reply before Hex quits.
const QUIT_GRACE: Duration = Duration::from_millis(250);

/// A `meetings record|stop` waiting for the controller to confirm.
pub(super) struct MeetingWaiter {
    stop: bool,
    reply: SyncSender<ControlResponse>,
    deadline: Instant,
}

impl Pump {
    pub(super) fn control(&mut self, call: ControlCall) {
        let ControlCall { request, reply } = call;
        let answer = match control::check_version(&request) {
            Ok(()) => self.answer(request.command, &reply),
            Err(error) => Some(error.into()),
        };
        if let Some(answer) = answer {
            let _ = reply.send(answer.into());
        }
    }

    /// Answers now, or returns `None` once a thread or waiter owns `reply`.
    fn answer(
        &mut self,
        command: ControlCommand,
        reply: &SyncSender<ControlResponse>,
    ) -> Option<ControlReply> {
        let runtime = self.runtime.clone();
        let command = match listener_command(&runtime, command, reply) {
            Ok(()) => return None,
            Err(command) => command,
        };
        match command {
            ControlCommand::Status => {
                let meeting = meeting_report(&self.meeting_state);
                let window = self.window.clone();
                background(reply, move || status(&runtime, &window, meeting));
                None
            }
            ControlCommand::Quit { force } | ControlCommand::Restart { force } => {
                let restart = matches!(command, ControlCommand::Restart { .. });
                let meeting = meeting_report(&self.meeting_state);
                let reply = reply.clone();
                spawn(move || {
                    let capture = capture_snapshot(&runtime);
                    let answer = control::check_quit(&meeting, capture, force).and_then(|()| {
                        if restart && !crate::desktop::onboarding::spawn_relaunch() {
                            return Err(ControlError::new(
                                "unsupported",
                                "only an installed Hex.app can restart itself; quit it and open \
                                 it again",
                            ));
                        }
                        Ok(())
                    });
                    let quitting = answer.is_ok();
                    let _ = reply.send(
                        match answer {
                            Ok(()) if restart => ControlReply::done("Restarting Hex"),
                            Ok(()) => ControlReply::done("Quitting Hex"),
                            Err(error) => error.into(),
                        }
                        .into(),
                    );
                    if quitting {
                        thread::sleep(QUIT_GRACE);
                        let _ = runtime.send(Request::CancelModel);
                        super::quit();
                    }
                });
                None
            }
            #[cfg(hex_capture)]
            ControlCommand::ScrawlCapture { action } => {
                background(reply, move || {
                    listener_ready(&runtime)?;
                    ask(&runtime, |reply| RecognitionControl::ScrawlCapture {
                        action,
                        reply,
                    })
                });
                None
            }
            #[cfg(hex_capture)]
            ControlCommand::ScrawlCaptureList { limit } => {
                background(reply, move || crate::capture_host::list_captures(limit));
                None
            }
            #[cfg(hex_capture)]
            ControlCommand::ScrawlCaptureShow { capture } => {
                background(reply, move || crate::capture_host::show_capture(&capture));
                None
            }
            #[cfg(hex_capture)]
            ControlCommand::ScrawlCaptureSend {
                capture,
                to,
                always,
            } => {
                background(reply, move || {
                    listener_ready(&runtime)?;
                    crate::capture_host::send_capture(&capture, to, always)
                });
                None
            }
            #[cfg(hex_capture)]
            ControlCommand::ScrawlCaptureUndo => {
                background(reply, move || {
                    listener_ready(&runtime)?;
                    ask(&runtime, |reply| RecognitionControl::CaptureCommand {
                        command: crate::capture_host::CaptureCommand::Undo,
                        reply,
                    })
                });
                None
            }
            #[cfg(hex_capture)]
            ControlCommand::ScrawlCaptureRoute { capture, ask_jev } => {
                background(reply, move || {
                    crate::capture_host::explain_capture(&capture, ask_jev)
                });
                None
            }
            #[cfg(not(hex_capture))]
            ControlCommand::ScrawlCapture { .. }
            | ControlCommand::ScrawlCaptureList { .. }
            | ControlCommand::ScrawlCaptureShow { .. }
            | ControlCommand::ScrawlCaptureSend { .. }
            | ControlCommand::ScrawlCaptureUndo
            | ControlCommand::ScrawlCaptureRoute { .. } => Some(ControlReply::error(
                "unsupported",
                "this build has no capture engine: it is a build option (`--features capture`), off in public builds",
            )),
            ControlCommand::Dictation { .. } | ControlCommand::PasteLast => {
                unreachable!("listener_command answers it")
            }
            ControlCommand::TypedText => Some(ControlReply::error(
                "unsupported",
                "Transform typed text is Linux only",
            )),
            ControlCommand::Screenshot { pick } => screenshot(pick, reply),
            ControlCommand::ScreenshotAnnotate { path } => screenshot_annotate(path, reply),
            ControlCommand::MeetingRecord { title } => self.meeting(false, title, None, reply),
            ControlCommand::MeetingStop { id } => self.meeting(true, None, id.as_deref(), reply),
            ControlCommand::MeetingMicrophone { muted, id } => {
                Some(self.meeting_microphone(muted, id.as_deref()))
            }
            ControlCommand::MeetingDelete { id } => {
                Some(control::meeting_deleted(crate::meeting::delete(&id)))
            }
            ControlCommand::MeetingRetranscribe { id, language } => Some(control::meeting_again(
                crate::meeting::retranscribe::Request::Start { id, language },
            )),
            ControlCommand::MeetingRetranscribeCancel { id } => Some(control::meeting_again(
                crate::meeting::retranscribe::Request::Cancel(id),
            )),
            ControlCommand::MeetingRestoreTranscript { id } => Some(control::meeting_again(
                crate::meeting::retranscribe::Request::Restore(id),
            )),
            ControlCommand::MeetingImport {
                path,
                title,
                started_at_ms,
            } => Some(
                self.meeting_import(crate::meeting::import_request::ImportRequest {
                    title,
                    started_at_ms,
                    ..crate::meeting::import_request::ImportRequest::file(path)
                }),
            ),
            ControlCommand::MeetingCopyLast => Some(
                crate::meeting::latest_transcript_markdown()
                    .and_then(|markdown| {
                        arboard::Clipboard::new()?.set_text(markdown)?;
                        Ok(())
                    })
                    .map(|()| ControlReply::done("Copied the last meeting transcript"))
                    .unwrap_or_else(|error| {
                        ControlReply::error("failed", format!("couldn't copy it: {error:#}"))
                    }),
            ),
            ControlCommand::SettingsGet { key } => Some(reply_with(load().and_then(|settings| {
                Ok(ControlReply::Settings {
                    settings: match key {
                        Some(key) => settings::get(&settings, &key)?,
                        None => settings::list(&settings),
                    },
                })
            }))),
            ControlCommand::SettingsSet { key, value } => {
                Some(reply_with(self.set_setting(&key, &value)))
            }
            ControlCommand::SettingsApply { values } => {
                Some(reply_with(self.apply_settings(&values)))
            }
            ControlCommand::ModelList => Some(reply_with(load().map(|settings| {
                let mut models = control::model_infos(&settings.transcription);
                if crate::app_settings::remote_transcription_enabled(&settings) {
                    for model in &mut models {
                        model.selected = false;
                    }
                }
                ControlReply::Models { models }
            }))),
            ControlCommand::ModelUse { model, language } => {
                let (selection, languages) = match load().and_then(|settings| {
                    control::model_request(&settings, &model, language.as_deref())
                }) {
                    Ok(request) => request,
                    Err(error) => return Some(error.into()),
                };
                let definition = crate::transcription::models::definition(selection.model);
                if !crate::transcription::readiness::readiness(&definition, &selection.language)
                    .installed
                {
                    return Some(ControlReply::error(
                        "not-installed",
                        format!(
                            "{} isn't installed; `hex model install {}` downloads it ({})",
                            definition.name,
                            selection.model.as_str(),
                            definition.size_label()
                        ),
                    ));
                }
                // `--language en,es`: the languages Auto picks among.
                if let Some(list) = languages
                    && let Err(error) = self.set_setting("labs.auto_languages", &list.join(","))
                {
                    return Some(error.into());
                }
                start_model_use(runtime, selection, reply)
            }
            ControlCommand::ModelInstall { model, language } => {
                let (selection, languages) = match load().and_then(|settings| {
                    control::model_request(&settings, &model, language.as_deref())
                }) {
                    Ok(request) => request,
                    Err(error) => return Some(error.into()),
                };
                if let Some(list) = languages
                    && let Err(error) = self.set_setting("labs.auto_languages", &list.join(","))
                {
                    return Some(error.into());
                }
                let definition = crate::transcription::models::definition(selection.model);
                if crate::transcription::readiness::readiness(&definition, &selection.language)
                    .installed
                {
                    return start_model_use(runtime, selection, reply);
                }
                Some(reply_with(
                    runtime
                        .send(Request::ChooseModel {
                            model: selection.model,
                            language: selection.language,
                        })
                        .map_err(|error| ControlError::new("unavailable", error.to_string()))
                        .map(|()| {
                            ControlReply::done(format!(
                                "Downloading {} ({}); Hex switches to it once it's ready. \
                                 `hex status` shows progress, `hex model cancel` stops it",
                                definition.name,
                                definition.size_label()
                            ))
                        }),
                ))
            }
            ControlCommand::ModelSwitch => {
                use crate::transcription::other_model;
                let settings = match load() {
                    Ok(settings) => settings,
                    Err(error) => return Some(error.into()),
                };
                let capture = match capture_snapshot(&runtime) {
                    Ok(capture) => capture,
                    Err(error) => return Some(error.into()),
                };
                if capture.recording.is_some() || capture.pending_jobs > 0 {
                    return Some(ControlReply::error(
                        "busy",
                        "Hex is dictating; try again once it finishes",
                    ));
                }
                let plan = match other_model::planned(&settings) {
                    Ok(Some(plan)) => plan,
                    Ok(None) => {
                        return Some(ControlReply::unchanged(format!(
                            "Already using {} · {}",
                            crate::transcription::models::definition(settings.transcription.model)
                                .name,
                            crate::transcription::models::language_name(
                                &settings.transcription.language
                            )
                        )));
                    }
                    Err(error) => return Some(switch_error_reply(error)),
                };
                if let Err(error) = other_model::installed(&plan) {
                    return Some(switch_error_reply(error));
                }
                match runtime.send(Request::SwapModel) {
                    Ok(()) => Some(ControlReply::done(format!(
                        "Switching to {} · {}; Hex keeps the current model if it fails",
                        crate::transcription::models::definition(plan.to.model).name,
                        crate::transcription::models::language_name(&plan.to.language)
                    ))),
                    Err(error) => Some(ControlReply::error("unavailable", error.to_string())),
                }
            }
            ControlCommand::ModelCancel => {
                let preparing = runtime
                    .published()
                    .and_then(|published| published.preparation.model);
                Some(match preparing {
                    None => ControlReply::unchanged("No model is downloading or loading"),
                    Some(model) => {
                        let _ = runtime.send(Request::CancelModel);
                        ControlReply::done(format!(
                            "Stopped preparing {}",
                            crate::transcription::models::definition(model).name
                        ))
                    }
                })
            }
            ControlCommand::WindowShow { pane } => Some(reply_with(self.show_window(pane))),
            ControlCommand::WindowHide => Some(if window_visible() {
                self.window.close();
                ControlReply::done("Closed the window")
            } else {
                ControlReply::unchanged("The window isn't open")
            }),
            ControlCommand::OnboardingReset => {
                show(&self.window, Destination::Settings);
                let window = self.window.clone();
                background(reply, move || restart_onboarding(&window));
                None
            }
            ControlCommand::HistoryClear => Some(reply_with(clear_history(&runtime))),
            ControlCommand::LaunchAtLogin { enabled } => {
                background(reply, move || launch_at_login(enabled));
                None
            }
            ControlCommand::CheckForUpdates => Some(match crate::macos_rune::update_status() {
                DesktopUpdateStatus::Managed => {
                    ControlReply::error("unsupported", "updates are managed by your organization")
                }
                DesktopUpdateStatus::Unavailable | DesktopUpdateStatus::SourceBuild => {
                    ControlReply::error("unavailable", "this Hex build doesn't update itself")
                }
                _ => match crate::macos_rune::update_action(&DesktopAction::CheckForUpdates) {
                    Ok(()) => ControlReply::done("Checking for updates; Hex shows what it finds"),
                    Err(error) => ControlReply::error("unavailable", format!("{error:#}")),
                },
            }),
            ControlCommand::VocabularyList => Some(reply_with(load().map(|settings| {
                ControlReply::Vocabulary {
                    entries: settings.vocabulary,
                }
            }))),
            ControlCommand::VocabularyAdd { .. } | ControlCommand::VocabularyRemove { .. } => {
                Some(reply_with(self.edit_vocabulary(&command)))
            }
        }
    }

    /// Saves a vocabulary edit as the window would, then lets the runtime and
    /// an open window adopt it.
    fn edit_vocabulary(&mut self, command: &ControlCommand) -> Result<ControlReply, ControlError> {
        let mut settings = load()?;
        let base = settings.clone();
        let reply = control::edit_vocabulary(&mut settings.vocabulary, command)?;
        if matches!(reply, ControlReply::Done { changed: true, .. }) {
            base.update(&settings).map_err(|error| {
                ControlError::new("internal", format!("couldn't save: {error:#}"))
            })?;
            let _ = self.runtime.send(Request::ReloadSettings);
        }
        Ok(reply)
    }

    fn meeting(
        &mut self,
        stop: bool,
        title: Option<String>,
        expected_id: Option<&str>,
        reply: &SyncSender<ControlResponse>,
    ) -> Option<ControlReply> {
        if !crate::app_settings::meetings_enabled() {
            return Some(ControlReply::error(
                "feature-off",
                crate::app_settings::meetings_off_reason(),
            ));
        }
        let request = match control::meetings::plan(&self.meeting_state, stop, title, expected_id) {
            Ok(request) => request,
            Err(reply) => return Some(reply),
        };
        if let Err(error) = self.runtime.meeting(request) {
            return Some(ControlReply::error("unavailable", error));
        }
        self.meeting_waiters.push(MeetingWaiter {
            stop,
            reply: reply.clone(),
            deadline: Instant::now() + CONFIRM_WAIT,
        });
        None
    }

    /// `hex meetings mute|unmute` (Labs › Mute the microphone while
    /// recording): flips the switch here, as the recording capsule does, so
    /// `hex status` reads it at once, then hands the recorder the same request.
    fn meeting_microphone(&mut self, muted: bool, expected_id: Option<&str>) -> ControlReply {
        let (request, answer) = match control::meetings::plan_mute(
            &self.meeting_state,
            control::meetings::MuteGates::current(),
            muted,
            expected_id,
        ) {
            Ok(planned) => planned,
            Err(reply) => return reply,
        };
        let before = crate::meeting::microphone_muted();
        crate::meeting::set_microphone_muted(muted);
        if let Err(error) = self.runtime.meeting(request) {
            crate::meeting::set_microphone_muted(before);
            return ControlReply::error("unavailable", error);
        }
        self.meeting_dirty = true;
        answer
    }

    /// `hex meetings import` (Labs › Import audio from the command line):
    /// hands the file to the recorder, answering with the new meeting's id
    /// once it is on its way. Meetings shows any later failure, as for
    /// Import audio…. The one-import claim is taken here, before sending, so
    /// a second command right behind this one answers `busy`; a refusal or
    /// failed send drops it again.
    fn meeting_import(
        &self,
        request: crate::meeting::import_request::ImportRequest,
    ) -> ControlReply {
        let (request, answer) = match control::meetings::plan_import(
            &self.meeting_state,
            control::meetings::ImportGates::current(),
            request,
            crate::desktop::events::now_ms(),
            crate::meeting::import_request::ImportClaim::try_claim(),
            control::meetings::meeting_exists,
        ) {
            Ok(planned) => planned,
            Err(reply) => return reply,
        };
        match self.runtime.meeting(request) {
            Ok(()) => answer,
            Err(error) => ControlReply::error("unavailable", error),
        }
    }

    /// Confirms waiting `meetings record|stop` commands from the
    /// controller's events, or once they wait too long.
    pub(super) fn settle_meeting_waiters(&mut self, event: Option<&ControllerEvent>) {
        let now = Instant::now();
        self.meeting_waiters.retain(|waiter| {
            let answer = match (event, waiter.stop) {
                (Some(ControllerEvent::RecordingStarted { id, title, .. }), false) => {
                    let message = format!(
                        "Recording “{title}”; `hex meetings stop` stops and transcribes it"
                    );
                    ControlReply::done_with_id(message, id.clone())
                }
                // A stop replies once the recorder has begun transcribing,
                // as `hex meetings stop` documents, or once it discarded a
                // recording with no speech; Stopping only says it is on its
                // way there.
                (Some(ControllerEvent::Discarded(_)), true) => {
                    ControlReply::done("Stopped recording; it had no speech and went to the Trash")
                }
                (Some(ControllerEvent::Transcribing | ControllerEvent::Finished(_)), true) => {
                    ControlReply::done("Stopped recording; transcribing the meeting")
                }
                (Some(ControllerEvent::Failed { title, error }), _) => {
                    ControlReply::error("failed", format!("{title}: {error}"))
                }
                _ if now >= waiter.deadline => ControlReply::done(if waiter.stop {
                    "Asked the meeting to stop; `hex status` shows when it's transcribing"
                } else {
                    "Hex is starting the recording; `hex status` shows when it's recording"
                }),
                _ => return true,
            };
            let _ = waiter.reply.send(answer.into());
            false
        });
    }

    /// Saves one setting as the window would, then lets the runtime, the
    /// listener, and an open window adopt it.
    fn set_setting(&mut self, key: &str, value: &str) -> Result<ControlReply, ControlError> {
        if let Some(error) = settings::unavailable(key) {
            return Err(error);
        }
        let before = load()?;
        let change = settings::apply(&before, key, value, &crate::rune_ui::shortcut_rules())?;
        self.commit(&before, change, || format!("{key} is already {value}"))
    }

    fn apply_settings(
        &mut self,
        values: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<ControlReply, ControlError> {
        let before = load()?;
        let change = settings::apply_all(&before, values, &crate::rune_ui::shortcut_rules())?;
        self.commit(&before, change, || {
            "Every setting already has its value".into()
        })
    }

    /// Saves a validated change, reloads it, and carries out its effects.
    fn commit(
        &mut self,
        before: &AppSettings,
        change: settings::Change,
        unchanged: impl FnOnce() -> String,
    ) -> Result<ControlReply, ControlError> {
        if !change.changed(before) {
            return Ok(ControlReply::unchanged(unchanged()));
        }
        before
            .update(&change.settings)
            .map_err(|error| ControlError::new("internal", format!("couldn't save: {error:#}")))?;
        let _ = self.runtime.send(Request::ReloadSettings);
        for effect in change.effects {
            match effect {
                // An open window keeps the Dock icon; closing it applies this.
                settings::Effect::DockIcon if !window_visible() => {
                    crate::macos_rune::set_dock_icon_visible(
                        crate::app_settings::dock_icon_visible(
                            change.settings.show_dock_icon,
                            crate::macos_rune::status_item::installed(),
                        ),
                    );
                }
                settings::Effect::DockIcon => {}
                settings::Effect::CheckForUpdates => {
                    let _ = crate::macos_rune::update_action(&DesktopAction::CheckForUpdates);
                }
            }
        }
        Ok(ControlReply::done(change.message))
    }

    fn show_window(&mut self, pane: Option<Pane>) -> Result<ControlReply, ControlError> {
        let destination = match pane {
            None | Some(Pane::Settings) => Destination::Settings,
            Some(Pane::Models) => Destination::Models,
            Some(Pane::Modes) => Destination::Modes,
            Some(Pane::History) => Destination::History,
            // While Meetings is off the pane shows its opt-in.
            Some(Pane::Meetings) => Destination::Meetings(None),
        };
        show(&self.window, destination);
        Ok(ControlReply::done("Opened the window"))
    }
}

fn reply_with(result: Result<ControlReply, ControlError>) -> ControlReply {
    result.unwrap_or_else(ControlReply::from)
}

fn spawn(work: impl FnOnce() + Send + 'static) {
    if let Err(error) = thread::Builder::new()
        .name("hex-control".into())
        .spawn(work)
    {
        tracing::error!(%error, "could not start a control thread");
    }
}

/// Answers a call that needs only the listener (`hex dictation`, `hex
/// paste-last`) from a thread of its own, or returns it for the main thread,
/// whose pump drains its channels on a timer.
pub(super) fn answer_off_main(runtime: &RuntimeHandle, call: ControlCall) -> Option<ControlCall> {
    let ControlCall { mut request, reply } = call;
    if control::check_version(&request).is_err() {
        return Some(ControlCall { request, reply });
    }
    match listener_command(runtime, request.command, &reply) {
        Ok(()) => None,
        Err(command) => {
            request.command = command;
            Some(ControlCall { request, reply })
        }
    }
}

/// Hands a command the listener answers to a thread that waits for it, or
/// gives the command back.
fn listener_command(
    runtime: &RuntimeHandle,
    command: ControlCommand,
    reply: &SyncSender<ControlResponse>,
) -> Result<(), ControlCommand> {
    let runtime = runtime.clone();
    match command {
        ControlCommand::Dictation {
            action,
            print: true,
            raw,
            mic,
        } => background(reply, move || {
            let action = control::check_flags(action, true, raw, mic.is_some())?;
            let printing_start = action == control::CaptureAction::Start;
            listener_ready(&runtime)?;
            let microphone = connected_microphone(mic.as_deref())?;
            let (print, printed) = control::PrintReply::channel();
            // A printing start waits inside the recording's bounded length; a
            // printing stop has no deadline and waits for the transcript.
            let wait = printing_start.then_some(control::PRINT_START_WAIT);
            match ask(&runtime, |reply| RecognitionControl::Capture {
                action,
                print: Some(print),
                raw: printing_start && raw,
                microphone,
                reply,
            })? {
                ControlReply::Done { .. } => Ok(control::await_printed(&printed, wait)),
                refused => Ok(refused),
            }
        }),
        ControlCommand::Dictation {
            action, raw, mic, ..
        } => background(reply, move || {
            let action = control::check_flags(action, false, raw, mic.is_some())?;
            listener_ready(&runtime)?;
            let microphone = connected_microphone(mic.as_deref())?;
            ask(&runtime, |reply| RecognitionControl::Capture {
                action,
                print: None,
                raw,
                microphone,
                reply,
            })
        }),
        ControlCommand::PasteLast => background(reply, move || {
            listener_ready(&runtime)?;
            ask(&runtime, |reply| RecognitionControl::PasteLast {
                reply: Some(reply),
            })
        }),
        command => return Err(command),
    }
    Ok(())
}

/// Answers `reply` from a thread; a dropped reply reads as `control-unavailable`.
/// `hex screenshot` uses the same output choices as the shortcut.
/// With `pick`, open the picker instead.
fn screenshot(pick: bool, reply: &SyncSender<ControlResponse>) -> Option<ControlReply> {
    #[cfg(hex_capture)]
    {
        if !crate::labs::screenshots() {
            return Some(ControlReply::error(
                "disabled",
                "Labs › Screenshots is off; turn it on with `hex settings set labs.screenshots on`",
            ));
        }
        if pick {
            return Some(if crate::screenshots::begin() {
                ControlReply::done("Opened the screenshot picker")
            } else {
                ControlReply::unchanged("The screenshot picker is already open")
            });
        }
        background(reply, || {
            crate::screenshots::shoot_display()
                .map(|path| match path {
                    Some(path) => ControlReply::done(path.display().to_string()),
                    None => ControlReply::done("Screenshot captured"),
                })
                .map_err(|error| ControlError::new("failed", format!("{error:#}")))
        });
        None
    }
    #[cfg(not(hex_capture))]
    {
        let _ = (pick, reply);
        Some(ControlReply::error(
            "unsupported",
            "this build has no screenshots",
        ))
    }
}

fn screenshot_annotate(
    path: std::path::PathBuf,
    reply: &SyncSender<ControlResponse>,
) -> Option<ControlReply> {
    #[cfg(hex_capture)]
    {
        if !crate::labs::screenshots() {
            return Some(ControlReply::error(
                "disabled",
                "Labs › Screenshots is off; turn it on with `hex settings set labs.screenshots on`",
            ));
        }
        background(reply, move || {
            crate::screenshots::annotate_file(&path)
                .map(|()| ControlReply::done("Opened it in the screenshot editor"))
                .map_err(|error| ControlError::new("failed", format!("{error:#}")))
        });
        None
    }
    #[cfg(not(hex_capture))]
    {
        let _ = (path, reply);
        Some(ControlReply::error(
            "unsupported",
            "this build has no screenshots",
        ))
    }
}

fn background(
    reply: &SyncSender<ControlResponse>,
    work: impl FnOnce() -> Result<ControlReply, ControlError> + Send + 'static,
) {
    let reply = reply.clone();
    spawn(move || {
        let _ = reply.send(reply_with(work()).into());
    });
}

/// A refused `hex model switch`, with the code the CLI prints.
fn switch_error_reply(error: crate::transcription::other_model::SwitchError) -> ControlReply {
    let code = if matches!(
        &error,
        crate::transcription::other_model::SwitchError::NotInstalled(_)
    ) {
        "not-installed"
    } else {
        "unavailable"
    };
    ControlReply::error(code, error.message())
}

fn load() -> Result<AppSettings, ControlError> {
    AppSettings::load().map_err(|error| {
        ControlError::new("internal", format!("couldn't read settings: {error:#}"))
    })
}

/// `hex dictation --mic`: the connected input the name picks, as Settings
/// lists inputs.
fn connected_microphone(requested: Option<&str>) -> Result<Option<String>, ControlError> {
    let Some(requested) = requested else {
        return Ok(None);
    };
    if !crate::labs::dictation_mic() {
        return Err(ControlError::new(
            "disabled",
            "Labs › Pick the microphone from the CLI is off; turn it on with \
             `hex labs on dictation-mic`",
        ));
    }
    let devices = crate::audio::input_devices().map_err(|error| {
        ControlError::new("failed", format!("couldn't list microphones: {error:#}"))
    })?;
    control::resolve_microphone(requested, &devices.names).map(Some)
}

fn listener_ready(runtime: &RuntimeHandle) -> Result<(), ControlError> {
    let published = runtime.published();
    let listener = published.as_ref().map(|published| &published.listener);
    if listener.is_some_and(|listener| listener.running) {
        return Ok(());
    }
    if let Some(failure) = listener.and_then(|listener| listener.warning.as_ref()) {
        return Err(ControlError::new(
            "listener-stopped",
            format!("the listener stopped ({failure}); restart Hex"),
        ));
    }
    Err(ControlError::new(
        "not-ready",
        "Hex is waiting for setup (permissions or the dictation model); run `hex status`",
    ))
}

/// Sends the listener a control and waits for its answer.
fn ask<T: Send + 'static>(
    runtime: &RuntimeHandle,
    build: impl FnOnce(SyncSender<T>) -> RecognitionControl,
) -> Result<T, ControlError> {
    let (sender, receiver) = mpsc::sync_channel(1);
    runtime
        .recognition(build(sender))
        .map_err(|error| ControlError::new("busy", error))?;
    receiver.recv_timeout(LISTENER_TIMEOUT).map_err(|_| {
        ControlError::new(
            "unavailable",
            "the listener didn't answer in time; check `hex status`",
        )
    })
}

/// What records now; a listener still waiting for setup records nothing.
fn capture_snapshot(runtime: &RuntimeHandle) -> Result<CaptureSnapshot, ControlError> {
    if listener_ready(runtime).is_err() {
        return Ok(CaptureSnapshot::default());
    }
    ask(runtime, |reply| RecognitionControl::CaptureStatus { reply })
}

fn clear_history(runtime: &RuntimeHandle) -> Result<ControlReply, ControlError> {
    let history = runtime
        .history()
        .ok_or_else(|| ControlError::new("unavailable", "history couldn't be opened"))?;
    let count = history.search("").len();
    let rollup = history.has_usage();
    if count == 0 && !rollup {
        return Ok(ControlReply::unchanged("History is already empty"));
    }
    history
        .clear()
        .map_err(|error| ControlError::new("failed", format!("couldn't clear history: {error}")))?;
    if count == 0 {
        return Ok(ControlReply::done("Cleared history stats"));
    }
    Ok(ControlReply::done(format!(
        "Cleared {count} dictation{}",
        if count == 1 { "" } else { "s" }
    )))
}

/// The signed app's `SMAppService` registration; an open Settings window
/// picks the change up on its next status poll.
fn launch_at_login(enabled: Option<bool>) -> Result<ControlReply, ControlError> {
    use crate::desktop::login_item::LoginItemStatus;

    let describe = |status| match status {
        LoginItemStatus::Enabled => "on",
        LoginItemStatus::Disabled => "off",
        LoginItemStatus::RequiresApproval => {
            "waiting for approval in System Settings › General › Login Items"
        }
    };
    let before = crate::desktop::login_item::set_now(None)
        .map_err(|error| ControlError::new("failed", format!("{error:#}")))?;
    let Some(enabled) = enabled else {
        return Ok(ControlReply::unchanged(format!(
            "Launch at login is {}",
            describe(before)
        )));
    };
    if (before != LoginItemStatus::Disabled) == enabled {
        return Ok(ControlReply::unchanged(format!(
            "Launch at login is already {}",
            describe(before)
        )));
    }
    let bundled = std::env::current_exe().is_ok_and(|executable| {
        executable
            .ancestors()
            .nth(3)
            .is_some_and(|path| path.extension().is_some_and(|extension| extension == "app"))
    });
    if !bundled {
        return Err(ControlError::new(
            "unsupported",
            "only an installed Hex.app can launch at login",
        ));
    }
    let after = crate::desktop::login_item::set_now(Some(enabled)).map_err(|error| {
        ControlError::new(
            "failed",
            format!("couldn't change launch at login: {error:#}"),
        )
    })?;
    Ok(ControlReply::done(format!(
        "Launch at login is {}",
        describe(after)
    )))
}

/// What `hex model use` asks the runtime: the installed-only path, which
/// verifies the model on disk and never downloads or repairs it.
fn use_request(selection: crate::transcription::models::TranscriptionSelection) -> Request {
    Request::UseInstalledSelection(selection)
}

/// Admit on the main thread, even for an unchanged selection, before spawning
/// the waiter. An idempotent manual choice still cancels automatic work.
fn start_model_use(
    runtime: RuntimeHandle,
    selection: crate::transcription::models::TranscriptionSelection,
    reply: &SyncSender<ControlResponse>,
) -> Option<ControlReply> {
    if let Err(error) = runtime.send(use_request(selection.clone())) {
        return Some(ControlReply::error("unavailable", error.to_string()));
    }
    background(reply, move || wait_for_model(&runtime, selection));
    None
}

/// Waits for an already-admitted installed-model choice without blocking AppKit.
fn wait_for_model(
    runtime: &RuntimeHandle,
    selection: crate::transcription::models::TranscriptionSelection,
) -> Result<ControlReply, ControlError> {
    let name = crate::transcription::models::definition(selection.model)
        .name
        .to_string();
    // What the runtime runs: the saved selection, or a lost import's fallback.
    let matches = |settings: &AppSettings| {
        super::runtime::same_model_and_language(&settings.transcription, &selection)
            || super::runtime::same_model_and_language(
                &crate::transcription::custom_models::runnable(&settings.transcription),
                &selection,
            )
    };
    let ready = || {
        crate::transcription::models::validate(&selection)
            .is_ok_and(|model| crate::transcription::models::is_ready(&model, &selection.language))
    };
    if ready() && load().is_ok_and(|settings| matches(&settings)) {
        return Ok(ControlReply::unchanged(format!(
            "{name} ({}) is already in use",
            selection.language
        )));
    }
    let started = Instant::now();
    let mut seen_preparing = false;
    while started.elapsed() < CONFIRM_WAIT {
        thread::sleep(Duration::from_millis(100));
        let Some(published) = runtime.published() else {
            continue;
        };
        if let Some(error) = &published.preparation.error
            && (seen_preparing || started.elapsed() > Duration::from_secs(1))
        {
            return Err(ControlError::new(
                "failed",
                format!("couldn't switch to {name}: {error}"),
            ));
        }
        let preparing = published.preparation.model.is_some();
        seen_preparing |= preparing;
        if preparing {
            continue;
        }
        if ready() && matches(&published.settings) {
            return Ok(ControlReply::done(format!(
                "Switched to {name} ({})",
                selection.language
            )));
        }
    }
    Ok(ControlReply::done(format!(
        "Loading {name}; `hex status` shows when it's ready"
    )))
}

fn meeting_report(state: &MeetingMenuState) -> MeetingReport {
    control::meetings::report(state)
}

/// The pane the window shows, asked on the UI thread.
fn current_pane(window: &rune::AppHandle<Ui>) -> Option<String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    window.update(move |ui, _| {
        let _ = sender.send(crate::rune_ui::current_pane(ui));
    });
    receiver.recv_timeout(WINDOW_TIMEOUT).ok().map(String::from)
}

fn restart_onboarding(window: &rune::AppHandle<Ui>) -> Result<ControlReply, ControlError> {
    let (sender, receiver) = mpsc::sync_channel(1);
    window.update(move |ui, tx| {
        let _ = sender.send(crate::rune_ui::restart_onboarding(ui, tx));
    });
    match receiver.recv_timeout(CONFIRM_WAIT) {
        Ok(Ok(())) => Ok(ControlReply::done("Opened onboarding")),
        Ok(Err(why)) => Err(ControlError::new("unsupported", why)),
        Err(_) => Err(ControlError::new(
            "unavailable",
            "the window didn't answer; try again",
        )),
    }
}

fn permission(state: PermissionState) -> String {
    match state {
        PermissionState::Ready => "ready",
        PermissionState::NeedsRequest => "needs-request",
        PermissionState::NeedsSettings => "needs-settings",
        PermissionState::NeedsRestart => "needs-restart",
    }
    .into()
}

fn status(
    runtime: &RuntimeHandle,
    window: &rune::AppHandle<Ui>,
    meeting: MeetingReport,
) -> Result<ControlReply, ControlError> {
    let published = runtime
        .published()
        .ok_or_else(|| ControlError::new("not-ready", "Hex is still starting; try again"))?;
    // A stopped listener cannot say what it was doing.
    let snapshot = match &published.listener.warning {
        Some(failure) => Err(ControlError::new("listener-stopped", failure.clone())),
        None => capture_snapshot(runtime),
    };
    let microphone_unavailable = snapshot
        .as_ref()
        .is_ok_and(|snapshot| snapshot.microphone_unavailable);
    let capture = match snapshot {
        Ok(snapshot) => CaptureReport::from(snapshot),
        Err(_) => CaptureReport {
            state: CaptureState::Unknown,
            ..Default::default()
        },
    };
    let open = window.is_visible();
    let settings = &published.settings;
    let setup = crate::desktop::onboarding::status(&settings.transcription);
    let remote_dictation = crate::app_settings::remote_transcription_enabled(settings);
    let readiness = crate::app_settings::remote_readiness(settings);
    let remote = crate::app_settings::remote_dictation_available(settings).then(|| {
        let selected = &settings.remote_transcription;
        RemoteStatusReport {
            backend: selected.backend,
            model: selected.model_label(),
            readiness,
            use_for: selected.use_for,
        }
    });
    Ok(ControlReply::Status(Box::new(StatusReport {
        app_version: crate::VERSION.into(),
        pid: std::process::id(),
        memory_footprint_bytes: control::memory_footprint(),
        listener: ListenerReport {
            running: published.listener.running,
            status: if microphone_unavailable {
                "No microphone".into()
            } else {
                published.listener.status.to_string()
            },
            shortcuts: Vec::new(),
        },
        capture,
        meeting,
        model: ModelReport {
            preparing: published
                .preparation
                .model
                .map(|model| model.as_str().into()),
            downloaded_bytes: published.preparation.downloaded_bytes,
            error: published.preparation.error.clone(),
            // The shared engine reports no device for Metal or Apple Speech.
            backend: crate::transcription::engine::TranscriptionEngine::shared()
                .and_then(|engine| engine.held_backend()),
            ..ModelReport::saved(&settings.transcription)
        },
        features: FeatureReport {
            meetings: crate::app_settings::meetings_enabled(),
            release_microphone_while_idle: settings.release_microphone_while_idle,
            history_retention: serde_json::to_value(settings.history_retention)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
        },
        permissions: PermissionReport {
            ready: setup.ready(),
            microphone: permission(setup.microphone),
            accessibility: permission(setup.accessibility),
            transcription_model: if remote_dictation {
                readiness.is_ready()
            } else {
                setup.transcription_model
            },
        },
        window: WindowReport {
            open,
            pane: open.then(|| current_pane(window)).flatten(),
        },
        update: control::update_label(&published.update_status).into(),
        labs: crate::labs::active_names(settings),
        capabilities: crate::rune_ui::capabilities(),
        remote,
    })))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};
    use crate::transcription::preparation::TranscriptionPreparation;

    #[test]
    fn model_use_prepares_the_exact_selection_installed_only() {
        let (sender, prepared) = mpsc::channel();
        let preparation = TranscriptionPreparation::with_prepare(Arc::new(
            move |selection: &TranscriptionSelection,
                  installed_only: bool,
                  _: &AtomicBool,
                  _: &AtomicU64,
                  _: &AtomicU8| {
                let _ = sender.send((selection.clone(), installed_only));
                Ok(())
            },
        ));
        let mut runtime = super::super::runtime::Runtime {
            settings: Default::default(),
            keyboard_switcher: crate::transcription::keyboard_model_switching::Switcher::new(
                Default::default(),
                None,
            ),
            app_switcher: crate::transcription::app_model_switching::Switcher::new(false, None),
            automatic_preparation: None,
            pending_swap: None,
            hud: crate::dictation::indicator::channel().0,
            preparation,
            recognition_start: None,
            listener_failure: Default::default(),
            event_reader: crate::desktop::events::EventReader::open(""),
            activity: Default::default(),
            last_completed_at: None,
            started_at: 0,
            model_menu_cache: Default::default(),
        };
        let selection = TranscriptionSelection {
            model: TranscriptionModelId::WhisperLargeV3Turbo,
            language: "de".into(),
        };
        runtime.handle(super::use_request(selection.clone()));
        // installed_only: verify what's on disk, never download or repair.
        assert_eq!(
            prepared.recv_timeout(Duration::from_secs(3)).unwrap(),
            (selection, true)
        );
    }
}
