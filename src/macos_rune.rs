//! Hex on macOS (`hex app`): one menu-bar process.
//!
//! - The main thread runs Rune's event loop (`rune::App`, windowless and
//!   kept running, as an accessory app) and, beside it on the same AppKit
//!   run loop, the native status item, the updater, the main menu, the Dock
//!   reopen handler, and the Metal dictation HUD. A main-loop timer
//!   ([`Pump`]) drives them, so they keep working with no window open: every
//!   frame (16 ms) while the HUD animates, otherwise every 250 ms, and
//!   whatever sends it work (HUD events, menu actions, control calls,
//!   meeting events, input-source changes) wakes it at once ([`wake_pump`]).
//! - The runtime thread owns model preparation, starts the listener once
//!   setup is ready, and publishes the listener, model, update, and settings
//!   state the window shows ([`RuntimeHandle`]).
//! - The listener (`recognition::listen`), the meeting controller, and the
//!   local API keep their own threads.
//!
//! Closing the window hides it; Quit (menu bar, ⌘Q, `hex quit`, `hex restart`
//! and the onboarding relaunch after scheduling the new copy, or Ctrl-C) ends
//! the loop, then stops and joins everything and ends the process with
//! `_exit` ([`crate::desktop::process_exit`]). AppKit's own terminate
//! (the quit Apple event, logout) does the same from its
//! will-terminate notification.
//!
//! The meeting capsules (offer, call ended, ready, recording) are Rune
//! overlays (`rune_ui::meeting_capsules`): non-activating panels fed from
//! the controller events here.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use block2::RcBlock;
use color_eyre::Result;
use color_eyre::eyre::eyre;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadOnly, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{MainThreadMarker, NSAppleEventManager, NSObject, NSString, NSTimer};

use crate::app_settings::AppSettings;
use crate::desktop::host::{
    DesktopAction, DesktopListenerSnapshot, DesktopTranscriptionSnapshot, DesktopUpdateStatus,
};
use crate::dictation::indicator::DictationIndicatorEvent;
use crate::macos_rune::status_item::StatusItemAction;
use crate::meeting::MeetingRequest;
use crate::meeting::watcher::{
    ControllerCommand, ControllerEvent, ListenerConfig, MeetingMenuState,
};
use crate::recognition::RecognitionControl;
use crate::rune_hud::DictationIndicatorUi;
use crate::rune_ui::{Destination, Ui};

mod activation;
mod clipboard;
mod control;
mod launch;
mod main_menu;
mod request;
mod runtime;
pub(crate) mod status_item;
mod wake;

use activation::{observe_activation, reopen_on_activation};
use clipboard::spawn_clipboard_copy;
use launch::{
    LaunchWindow, at_launch, launched_as_login_item, observe_launch, remember,
    take_ignored_launch_activation,
};
use main_menu::install_main_menu;
use runtime::run_runtime;
use wake::{PumpPace, pump_now, relay, start_pump_timer};

pub(crate) use request::{Request, ShortcutTarget};
pub(crate) use wake::wake_pump;

#[cfg(test)]
use wake::{pump_interval, pump_pace_interval};

#[cfg(test)]
mod tests;

/// How often the runtime refreshes while nothing is asked.
const RUNTIME_TICK: Duration = Duration::from_millis(250);
/// Seconds a window opened at launch has to draw its first frame before the
/// status item, HUD, and menu are set up anyway.
const LAUNCH_SETUP_DEADLINE: f64 = 1.0;
const MEETING_MENU_REFRESH: Duration = Duration::from_millis(500);
/// 'aevt' / 'rapp': the Apple event LaunchServices sends when the app is
/// opened again while it runs (Dock, Finder, `open`).
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const REOPEN_APPLICATION: u32 = u32::from_be_bytes(*b"rapp");

/// What the runtime last published for the window and the menu bar.
#[derive(Clone, PartialEq)]
pub(crate) struct Published {
    pub(crate) listener: DesktopListenerSnapshot,
    pub(crate) transcription: DesktopTranscriptionSnapshot,
    pub(crate) update_status: DesktopUpdateStatus,
    pub(crate) update_notes: Option<crate::desktop::host::UpdateNotes>,
    pub(crate) settings: AppSettings,
    preparation: crate::transcription::preparation::PreparationStatus,
    model_menu: Vec<crate::desktop::tray_menu::ModelMenuEntry>,
    /// A dictation records, from the listener's event log; read only by
    /// Labs › Dictate from menu bar's row, so it stays false with that off.
    pub(crate) dictating: bool,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Shared {
    published: Mutex<Option<Arc<Published>>>,
    wakers: Mutex<Vec<Wake>>,
    /// The listener's event log, which the runtime reads and the tour shares.
    event_path: PathBuf,
    /// When this run began, in the event log's wall-clock ms, captured before
    /// the listener thread starts.
    started_at: u64,
}

impl Shared {
    fn event_path(&self) -> &Path {
        &self.event_path
    }
}

/// The window's and the menu bar's connection to the runtime.
#[derive(Clone)]
pub(crate) struct RuntimeHandle {
    requests: Sender<Request>,
    shared: Arc<Shared>,
    meeting_requests: SyncSender<MeetingRequest>,
    recognition_controls: SyncSender<RecognitionControl>,
    history: Option<crate::history::History>,
    indicator: crate::dictation::indicator::DictationIndicatorSender,
}

impl RuntimeHandle {
    /// The listener's event log, which the tour reads for practice dictations.
    pub(crate) fn event_path(&self) -> &Path {
        self.shared.event_path()
    }

    pub(crate) fn history(&self) -> Option<crate::history::History> {
        self.history.clone()
    }

    /// The dictation HUD, for HUD Lab.
    pub(crate) fn indicator(&self, event: DictationIndicatorEvent) {
        self.indicator.send(event);
    }

    pub(crate) fn send(&self, request: Request) -> Result<()> {
        if matches!(
            &request,
            Request::ChooseModel { .. }
                | Request::SelectInstalledModel(_)
                | Request::SelectConsoleModel
                | Request::UseInstalledSelection(_)
                | Request::CancelModel
                | Request::ReloadSettings
        ) && let Some(mtm) = MainThreadMarker::new()
            && let Some(source) = crate::keyboard_input_sources::take_change(mtm)
        {
            // Deliver a source change not yet pumped before this UI/control
            // choice, so it cannot later undo the newer manual choice.
            self.requests
                .send(Request::InputSourceChanged(source))
                .map_err(|_| eyre!("Hex's runtime stopped"))?;
        }
        self.requests
            .send(request)
            .map_err(|_| eyre!("Hex's runtime stopped"))
    }

    pub(crate) fn published(&self) -> Option<Arc<Published>> {
        lock(&self.shared.published).clone()
    }

    /// Wakes `wake` after every publication.
    pub(crate) fn subscribe(&self, wake: Wake) {
        lock(&self.shared.wakers).push(wake);
    }

    pub(crate) fn meeting(&self, request: MeetingRequest) -> Result<(), String> {
        self.meeting_requests
            .try_send(request)
            .map_err(|error| format!("could not reach the meeting recorder: {error}"))?;
        crate::meeting::watcher::wake();
        Ok(())
    }

    pub(crate) fn recognition(&self, control: RecognitionControl) -> Result<(), String> {
        self.recognition_controls
            .try_send(control)
            .map_err(|error| format!("could not reach the listener: {error}"))
    }
}

static RUNTIME: OnceLock<RuntimeHandle> = OnceLock::new();
static WINDOW: OnceLock<rune::AppHandle<Ui>> = OnceLock::new();
static UPDATER: OnceLock<crate::updater::Updater> = OnceLock::new();
static RESTART_REQUESTED: AtomicBool = AtomicBool::new(false);

/// The running app's runtime; `None` outside [`run`] (headless snapshots).
pub(crate) fn runtime() -> Option<RuntimeHandle> {
    RUNTIME.get().cloned()
}

/// Carries out an update control from the window, a menu, or `hex`. Restart
/// to update finishes on the updater's worker; the pump then quits.
pub(crate) fn update_action(action: &crate::desktop::host::DesktopAction) -> Result<()> {
    UPDATER
        .get()
        .ok_or_else(|| eyre!("the updater is not running"))?
        .act(action)?;
    if matches!(action, DesktopAction::RestartIntoUpdate) {
        RESTART_REQUESTED.store(true, Ordering::Release);
        wake_pump();
    }
    Ok(())
}

pub(crate) fn update_status() -> DesktopUpdateStatus {
    UPDATER.get().map_or(
        DesktopUpdateStatus::Unavailable,
        crate::updater::Updater::status,
    )
}

/// Quits Hex from any thread.
pub(crate) fn quit() {
    if let Some(window) = WINDOW.get() {
        window.quit();
    }
}

/// Shows or hides the Dock icon, and marks the HUD's panel for a repair only
/// when the activation policy actually changed: that can tie Rune's panel to
/// one Space while AppKit still reports every Space (#1725), but a call that
/// leaves the policy as it was changes nothing for the window server and must
/// not reorder a shown HUD.
pub(crate) fn set_dock_icon_visible(visible: bool) {
    if crate::app_settings::set_dock_icon_visible(visible) {
        crate::rune_hud::activation_policy_changed();
        wake_pump();
    }
}

/// The window closed (hidden): the Dock follows the saved preference again.
pub(crate) fn window_closed() {
    let show_dock_icon = AppSettings::load()
        .map(|settings| settings.show_dock_icon)
        .unwrap_or(false);
    set_dock_icon_visible(crate::app_settings::dock_icon_visible(
        show_dock_icon,
        crate::macos_rune::status_item::installed(),
    ));
    wake_pump();
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    let detail = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown cause");
    format!("the listener panicked: {detail}")
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// Asks a running 2.3.1 or Swift Hex to quit once this Hex is ready to
/// listen, so the two never answer the same shortcut. The old app stays
/// installed.
fn quit_legacy_hex() {
    objc2::rc::autoreleasepool(|_| {
        for bundle_id in crate::desktop::onboarding::LEGACY_MAC_BUNDLE_IDS {
            for app in objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(
                &NSString::from_str(bundle_id),
            ) {
                if app.terminate() {
                    tracing::info!(bundle_id, "asked the old Hex to quit");
                } else {
                    tracing::warn!(bundle_id, "the old Hex did not agree to quit");
                }
            }
        }
    });
}

/// Samples footprint and CPU for the life of the app (every 10 s in release, 2 s in debug
/// builds) and logs a warning on a large footprint, steady growth, or a busy core.
fn watch_process() {
    let config = if cfg!(debug_assertions) {
        procwatch::Config::dev("hex")
    } else {
        procwatch::Config::release("hex")
    };
    procwatch::watch_with(config, |event, _| tracing::warn!(%event, "process watch"));
}

pub fn run(shutdown: &'static AtomicBool, listener: ListenerConfig, hidden: bool) -> Result<()> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Err(eyre!("desktop startup requires the main thread"));
    };
    // Rune ends a quitting app with `_exit` unless it is told an app has work
    // after the loop. Hex does: the drain below joins the listener, stops a
    // meeting recording, and installs a staged update.
    rune::orderly_exit();
    shutdown.store(false, Ordering::Relaxed);
    watch_process();
    // Observing first means a source change during startup still rebuilds
    // the snapshot at the pump's first turn.
    crate::keyboard_input_sources::start(mtm);
    // The listener releases the warm microphone while the display sleeps, the
    // session is locked, or the Mac sleeps (#1953); the main run loop delivers
    // those notifications.
    crate::audio::system_idle::start();
    crate::keyboard::initialize_layout()?;
    crate::updater::finish_on_launch();
    let _ = UPDATER.set(crate::updater::Updater::start());
    // A Hex.app nobody has linked puts `hex` on PATH for agents, on a thread
    // of its own; any other launch leaves PATH alone.
    crate::agent_install::cli::auto_install_for_app_bundle();
    // Never a silent launch failure: invalid settings start with defaults
    // and the window says why (#744).
    let launch = AppSettings::load_for_launch();
    crate::audio::airpods_stereo::start();
    let mut settings = launch.settings;
    let settings_error = launch
        .note
        .map(crate::app_settings::LaunchNote::into_message);
    // Preload bundled feedback sounds on a worker so onboarding and the Sounds
    // sheet play immediately even before permissions let `recognition` start.
    // Opens no audio output device until a tone actually plays.
    let _ = crate::feedback::preload();
    // Known before the observer's first report, so launching keeps the saved
    // model instead of applying the current source's mapping.
    let initial_input_source = settings
        .keyboard_model_switching
        .enabled
        .then(|| crate::keyboard_input_sources::current(mtm))
        .flatten();
    // A file that only awaits its pinned check is here, and macOS runs it as
    // it is: setup is not what an upgrade needs to reopen, but a missing
    // permission still is. Console runs no local model, so its setup is ready
    // without one; the microphone and Accessibility still gate it.
    let setup_ready = runtime::launch_ready(&settings);
    crate::desktop::onboarding::recheck_after_identity_change(&mut settings, setup_ready);
    let onboarding_completed = crate::desktop::onboarding::completion_recorded();
    let history = match crate::history::History::open_default(settings.history_retention) {
        Ok(history) => Some(history),
        Err(error) => {
            tracing::warn!(%error, "dictation history is unavailable");
            None
        }
    };
    let event_path = listener.event_path.clone();
    let event_log = crate::desktop::events::EventLog::create(&event_path)?;
    let drained_event_log = event_log.clone();
    let transformations = Arc::new(crate::personal_commands::TransformationClient::default());
    let (developer_sender, developer_receiver) = mpsc::sync_channel(8);
    let (control_sender, control_receiver) = mpsc::sync_channel(8);
    let (recognition_controls, recognition_control_receiver) = mpsc::sync_channel(8);
    let mut local_api = crate::local_api::LocalApi::start(
        event_log.clone(),
        crate::local_api::LocalApiOptions {
            developer_control: crate::DEVELOPER_FEATURES_ENABLED.then(|| developer_sender.clone()),
            dictation_control: Some(recognition_controls.clone()),
            control: Some(control_sender),
            processing: crate::local_api::processing::profiles_processing(transformations.clone()),
            ..Default::default()
        },
    )?;
    let (controller_events_sender, controller_events) = mpsc::sync_channel(32);
    let (controller_commands, controller_command_receiver) = mpsc::sync_channel(8);
    let (meeting_requests, meeting_request_receiver) = mpsc::sync_channel(8);
    let (indicator, indicator_events) = crate::dictation::indicator::channel();
    // The controller idles without inspecting microphone activity until the
    // user opts in to meetings (always available in developer builds).
    let controller = thread::Builder::new()
        .name("hex-meetings".into())
        .spawn(move || {
            if let Err(error) = crate::meeting::watcher::controller_loop(
                shutdown,
                controller_events_sender.clone(),
                controller_command_receiver,
                meeting_request_receiver,
            ) {
                let detail = format!("{error:#}");
                tracing::error!(error = %detail, "meeting controller stopped");
                let _ = controller_events_sender.send(ControllerEvent::Failed {
                    title: "Meeting detection stopped".into(),
                    error: detail,
                });
            }
        })?;

    // The microphone stays cold until setup is ready; the runtime starts it.
    let (recognition_start, start_receiver) = mpsc::sync_channel(1);
    let recognition_indicator = indicator.clone();
    let recognition_history = history.clone();
    let started_at = crate::desktop::events::now_ms();
    let listener_failure = Arc::new(Mutex::new(None::<String>));
    let recognition_failure = listener_failure.clone();
    let recognition = thread::Builder::new()
        .name("hex-listener".into())
        .spawn(move || {
            if !setup_ready {
                loop {
                    if shutdown.load(Ordering::Relaxed) {
                        return;
                    }
                    match start_receiver.recv_timeout(Duration::from_millis(100)) {
                        Ok(()) => break,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
            quit_legacy_hex();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::recognition::listen(
                    event_log,
                    listener.device.as_deref(),
                    shutdown,
                    Some(recognition_indicator.clone()),
                    recognition_history,
                    Some(recognition_control_receiver),
                    transformations,
                )
            }));
            let failure = match result {
                Ok(Ok(())) => return,
                Ok(Err(error)) => {
                    tracing::error!(%error, "desktop recognition stopped");
                    let message = format!("{error:#}");
                    if message.contains("event tap") {
                        crate::desktop::onboarding::note_listener_failure();
                    }
                    message
                }
                // The panic hook has already logged it.
                Err(payload) => panic_message(payload.as_ref()),
            };
            *lock(&recognition_failure) = Some(failure);
            recognition_indicator.send(DictationIndicatorEvent::Failed { message: None });
            if let Some(runtime) = runtime() {
                let _ = runtime.send(Request::ReloadSettings);
            }
        })?;

    let (requests, request_receiver) = mpsc::channel();
    let shared = Arc::new(Shared {
        event_path: event_path.clone(),
        started_at,
        ..Shared::default()
    });
    let handle = RuntimeHandle {
        requests: requests.clone(),
        shared: shared.clone(),
        meeting_requests: meeting_requests.clone(),
        recognition_controls: recognition_controls.clone(),
        history: history.clone(),
        indicator: indicator.clone(),
    };
    RUNTIME
        .set(handle.clone())
        .map_err(|_| eyre!("the Hex runtime already started"))?;
    let runtime_settings = settings.clone();
    let runtime = thread::Builder::new()
        .name("hex-runtime".into())
        .spawn(move || {
            run_runtime(
                runtime_settings,
                initial_input_source,
                request_receiver,
                &shared,
                shutdown,
                (!setup_ready).then_some(recognition_start),
                listener_failure,
                indicator.clone(),
            )
        })?;
    // A closed window is only ordered out, and AppKit keeps it on the Space
    // it was last shown on: reopening it from the menu bar would switch back
    // to that Space. Bring it to the active Space instead.
    let native = rune::MacWindowOptions::default()
        .collection_behavior(objc2_app_kit::NSWindowCollectionBehavior::MoveToActiveSpace.0);
    let mut app = crate::rune_ui::app(Default::default())
        .args(Vec::new())
        .accessory()
        .macos_window(native);
    // The first-run tour opens centred at one size; a tiling window manager
    // would otherwise stretch it to half the screen.
    // Local layout tuning needs to cross the inspector's docking threshold
    // even when the isolated development profile hasn't finished the tour.
    if !onboarding_completed && !cfg!(hex_live_knobs) {
        app = app.window_options(crate::rune_ui::fixed_window());
    }
    let window = app.handle();
    let _ = WINDOW.set(window.clone());
    // The status item is created inside the loop; Hex can't run without a
    // way back to its window, so a failed item opens the window there.
    // With the Dock icon shown, Hex starts windowless and opens the window
    // once AppKit says the launch wasn't a login item.
    let launch_window = if settings_error.is_some() {
        LaunchWindow::Open
    } else {
        LaunchWindow::decide(
            hidden,
            crate::labs::start_in_menu_bar(),
            settings.show_dock_icon,
            setup_ready,
            onboarding_completed,
            true,
        )
    };
    remember(launch_window);
    let open_at_launch = launch_window == LaunchWindow::Open;
    if let Some(error) = settings_error {
        window.update(move |ui, _| crate::rune_ui::show_error(ui, error));
    }
    app = if open_at_launch {
        app.keep_running()
    } else {
        app.windowless()
    };
    // The menu's Join reaches the same controller path as a reminder's.
    let calendar_commands = controller_commands.clone();
    let capsules = {
        let window = window.clone();
        crate::rune_ui::meeting_capsules::MeetingCapsules::install(
            &mut app,
            controller_commands,
            {
                let window = window.clone();
                move |choice| {
                    crate::app_settings::save_meeting_provider(choice);
                    window.update(move |ui, _| crate::rune_ui::meeting_settings_saved(ui));
                }
            },
            {
                let window = window.clone();
                move |corner, display| {
                    crate::app_settings::save_meeting_indicator_anchor(corner, display);
                    window.update(move |ui, _| crate::rune_ui::meeting_settings_saved(ui));
                }
            },
            move |id| show(&window, Destination::Meetings(Some(id))),
        )
    };
    let hud = crate::rune_hud::install(&mut app);
    crate::rune_ui::live_text::install(&mut app, crate::rune_hud::live_text_place);
    crate::voice_remote::hud::install(&mut app, crate::rune_hud::live_text_place);
    #[cfg(hex_capture)]
    crate::rune_ui::paste_picker::install(&mut app);
    if crate::labs::Feature::Translate.shipped() {
        crate::rune_ui::translate::install(&mut app);
    }
    // The capture capsule, picker, and ink.
    #[cfg(hex_capture)]
    let capture_overlays =
        Some(crate::rune_ui::capture_capsule::feed::CaptureOverlays::install(&mut app));
    // Labs › Screenshots: its own picker and the thumbnail.
    #[cfg(hex_capture)]
    crate::screenshots::install(&mut app);
    // `hex dictation` and `hex paste-last` go straight to the listener; the
    // rest reach the main thread's pump.
    let (pump_calls, pump_call_receiver) = mpsc::sync_channel(8);
    let control_runtime = handle.clone();
    thread::Builder::new()
        .name("hex-control".into())
        .spawn(move || {
            for call in control_receiver {
                if let Some(call) = control::answer_off_main(&control_runtime, call) {
                    if pump_calls.send(call).is_err() {
                        return;
                    }
                    wake_pump();
                }
            }
        })?;
    // The pump idles between events, so its other senders wake it.
    let controller_events = relay("hex-meeting-events", controller_events, 32)?;
    let developer_receiver = relay("hex-developer-calls", developer_receiver, 8)?;
    let pump = Pump {
        window: window.clone(),
        capsules,
        #[cfg(hex_capture)]
        capture_overlays,
        runtime: handle,
        shutdown,
        indicator_events,
        hud,
        status_actions: None,
        controller_events,
        controller_commands: calendar_commands,
        developer_calls: developer_receiver,
        control_calls: pump_call_receiver,
        meeting_waiters: Vec::new(),
        meeting_state: MeetingMenuState::Idle,
        meeting_menu_at: Instant::now(),
        open_menu_at: Instant::now(),
        meeting_dirty: true,
        last_hide_icon: crate::labs::hide_menu_bar_icon(),
        last_meetings_enabled: crate::app_settings::meetings_enabled(),
        last_published: None,
        show_dock_icon: settings.show_dock_icon,
    };
    // Quit ends the loop and finishes below; AppKit's own terminate (the quit
    // Apple event, logout) would `exit` from inside it, so its
    // will-terminate notification finishes there instead.
    DRAIN.set(move || {
        shutdown.store(true, Ordering::Relaxed);
        #[cfg(hex_capture)]
        crate::screenshots::shutdown();
        crate::meeting::watcher::wake();
        // The staged bundle swap is atomic and touches no meeting files, so
        // it goes first: it must never wait on a slow controller. A recording
        // that was in flight has already stopped accepting new work
        // (`process_exit::quitting`), and the deadline gives it time to
        // finalise.
        if let Some(updater) = UPDATER.get() {
            updater.stop();
            updater.install_on_quit();
        }
        if controller.join().is_err() {
            tracing::error!("meeting controller worker panicked during shutdown");
        }
        drop(requests);
        local_api.shutdown();
        // The listener owns the transcription engine; joining it frees the
        // model after its last use.
        for (name, worker) in [("recognition", recognition), ("runtime", runtime)] {
            if worker.join().is_err() {
                tracing::error!("{name} worker panicked during shutdown");
            }
        }
        crate::audio::recording_environment::wait_until_restored(Duration::from_secs(2));
        crate::audio::airpods_stereo::shutdown_sync();
        if let Err(error) = drained_event_log.flush_within(Duration::from_millis(500)) {
            tracing::warn!(%error, "could not flush the event log before quitting");
        }
    });
    // AppKit's terminate may come from the loop's first turn, so its observer
    // is in place before the loop runs; the rest of `target` waits below.
    let target = MenuTarget::new(mtm);
    observe_termination(&target);
    // A launch without the window still gets one activation from macOS; the
    // handler below decides whether it opens the window or is ignored.
    if launch_window != LaunchWindow::Open {
        observe_launch(&target);
    }
    // The status item, HUD, and main menu wait for the window's first frame
    // so it reaches the screen without them; a launch without a window sets
    // them up in the loop's first turn. None of these updates change what the
    // window shows, so none asks for a frame.
    LAUNCH.with(|slot| *slot.borrow_mut() = Some(Launch { pump, target }));
    if open_at_launch {
        let ready = window.clone();
        app = app.on_ready(move |_| {
            ready.update_if(|_, _| {
                start_main_thread();
                false
            });
        });
        window.update_if(|_, _| {
            start_main_thread_after(LAUNCH_SETUP_DEADLINE);
            false
        });
    } else {
        window.update_if(|_, _| {
            start_main_thread();
            false
        });
    }
    // Rune r399 prints a startup error and exits the process from `run` on
    // native targets, which would end Hex without stopping its workers or
    // flushing the event log. The menu bar, HUD, and pump live in this loop,
    // so take the error here and stop the way Quit does, with the reason in
    // the process log and a failed launch's exit status. The Linux window
    // keeps running instead (`rune_ui::run_app`).
    //
    // A panic in a frame, pump, or host callback comes back out of
    // `EventLoop::run_app` too: winit catches it at the AppKit boundary and
    // resumes it once the loop returns. Letting it leave `main` ends the
    // process through libc `exit`, which runs C++ static destructors under
    // live threads (ggml's Metal device aborts in `ggml_metal_rsets_free`),
    // so catch it here and stop the way Quit does.
    let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.try_run()))
        .unwrap_or_else(|panic| {
            let reason = panic
                .downcast_ref::<&'static str>()
                .copied()
                .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("a panic without a message");
            Err(format!("the Hex window panicked: {reason}"))
        });
    if let Err(error) = &started {
        tracing::error!(%error, "the Hex window failed; Hex stops");
    }

    PUMP.with(|slot| {
        if let Some(state) = slot.borrow_mut().take() {
            state.timer.invalidate();
        }
    });
    crate::desktop::process_exit::finish_with(&DRAIN, if started.is_err() { 1 } else { 0 })
}

/// Stops and joins the runtime, listener, meeting controller, and local API.
static DRAIN: crate::desktop::process_exit::Drain = crate::desktop::process_exit::Drain::new();

// ---------------------------------------------------------------------------
// Main thread: status item, menu, reopen, HUD

struct Pump {
    window: rune::AppHandle<Ui>,
    capsules: crate::rune_ui::meeting_capsules::MeetingCapsules,
    #[cfg(hex_capture)]
    capture_overlays: Option<crate::rune_ui::capture_capsule::feed::CaptureOverlays>,
    runtime: RuntimeHandle,
    shutdown: &'static AtomicBool,
    indicator_events: Receiver<DictationIndicatorEvent>,
    hud: crate::rune_hud::HudSender,
    status_actions: Option<Receiver<StatusItemAction>>,
    controller_events: Receiver<ControllerEvent>,
    /// The meeting controller's commands: the menu's Join takes the same
    /// path as a reminder's.
    controller_commands: SyncSender<ControllerCommand>,
    developer_calls: Receiver<crate::control::developer_control::DeveloperCall>,
    control_calls: Receiver<crate::control::ControlCall>,
    meeting_waiters: Vec<control::MeetingWaiter>,
    meeting_state: MeetingMenuState,
    meeting_menu_at: Instant,
    open_menu_at: Instant,
    meeting_dirty: bool,
    last_hide_icon: bool,
    last_meetings_enabled: bool,
    last_published: Option<Arc<Published>>,
    show_dock_icon: bool,
}

struct PumpState {
    pump: Pump,
    /// Created on the main thread, so it stays out of the `Send` [`Pump`].
    indicator: DictationIndicatorUi,
    timer: Retained<NSTimer>,
    /// Current timer cadence ([`wake`]).
    pace: PumpPace,
    _menu_target: Retained<MenuTarget>,
}

thread_local! {
    static PUMP: RefCell<Option<PumpState>> = const { RefCell::new(None) };
    /// What [`start_main_thread`] takes, once.
    static LAUNCH: RefCell<Option<Launch>> = const { RefCell::new(None) };
}

struct Launch {
    pump: Pump,
    /// Already observing AppKit's terminate ([`observe_termination`]).
    target: Retained<MenuTarget>,
}

/// AppKit's terminate (the quit Apple event, logout) calls `exit` right after
/// this notification, so Hex finishes there ([`crate::desktop::process_exit`]).
fn observe_termination(target: &MenuTarget) {
    // SAFETY: the target outlives the observer (kept in LAUNCH, then PUMP,
    // for the app's life), and the selector matches its method.
    unsafe {
        let _: () = msg_send![
            &*objc2_foundation::NSNotificationCenter::defaultCenter(),
            addObserver: target,
            selector: sel!(applicationWillTerminate:),
            name: objc2_app_kit::NSApplicationWillTerminateNotification,
            object: std::ptr::null::<AnyObject>(),
        ];
    }
}

/// Starts the main-thread setup after `seconds` if the window's first frame
/// hasn't by then, so a window that never draws (no GPU, displays asleep)
/// still leaves a status item.
fn start_main_thread_after(seconds: f64) {
    let block = RcBlock::new(|_: std::ptr::NonNull<NSTimer>| start_main_thread());
    // SAFETY: the timer runs its block on this (main) thread's run loop.
    let _ =
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, false, &block) };
}

/// Sets up the status item, Dock policy, HUD, main menu, reopen handler, and
/// the pump's timer; the first call does, later ones do nothing.
fn start_main_thread() {
    let Some(mtm) = MainThreadMarker::new() else {
        tracing::error!("Hex's main-thread setup ran off the main thread");
        return;
    };
    let Some(Launch { mut pump, target }) = LAUNCH.with(|slot| slot.borrow_mut().take()) else {
        return;
    };
    pump.status_actions = match crate::macos_rune::status_item::install().and_then(|actions| {
        relay("hex-status-actions", actions, 8).map_err(color_eyre::Report::from)
    }) {
        Ok(actions) => Some(actions),
        Err(error) => {
            tracing::error!(%error, "could not install Hex status item; opening the window");
            show(&pump.window, Destination::Settings);
            None
        }
    };
    // An open window always shows the Dock icon (see [`show`]).
    set_dock_icon_visible(
        window_visible()
            || crate::app_settings::dock_icon_visible(
                pump.show_dock_icon,
                pump.status_actions.is_some(),
            ),
    );
    let indicator = DictationIndicatorUi::new(pump.hud.clone());
    install_main_menu(&target, mtm);
    observe_activation(&target);
    crate::suppression::secure_input::start(mtm);
    // Inside the loop, once AppKit has started, so its own Apple event setup
    // can't replace this handler.
    // SAFETY: the target outlives the handler (kept in PUMP for the app's
    // life), and the selector matches its method.
    unsafe {
        let _: () = msg_send![
            &*NSAppleEventManager::sharedAppleEventManager(),
            setEventHandler: &*target,
            andSelector: sel!(handleReopen:withReplyEvent:),
            forEventClass: CORE_EVENT_CLASS,
            andEventID: REOPEN_APPLICATION,
        ];
    }
    pump.runtime.subscribe(Arc::new(wake_pump));
    let pace = pump.pace(&indicator);
    let timer = start_pump_timer(pace);
    PUMP.with(|slot| {
        *slot.borrow_mut() = Some(PumpState {
            pump,
            indicator,
            timer,
            pace,
            _menu_target: target,
        });
    });
    // Anything sent before the pump existed is drained now.
    pump_now();
}

/// Rebuilds the keyboard layout snapshot after the selected input source
/// changed, here on the main thread, so a later ⌘V posts the key that types
/// V now (t1304). Shortcuts on letter keys follow it; the listener rebinds a
/// shortcut only once its machine is idle, so a recording goes on.
fn refresh_keyboard_layout(mtm: MainThreadMarker) {
    match crate::keyboard::refresh_layout(mtm) {
        Ok(true) => {
            tracing::info!("keyboard layout changed");
            crate::app_settings::refresh_layout_hotkeys();
        }
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, "could not read the new keyboard layout"),
    }
}

/// Whether the window is on screen.
fn window_visible() -> bool {
    WINDOW.get().is_some_and(rune::AppHandle::is_visible)
}

/// Opens the window at `destination`, in front of the app that was active.
fn show(window: &rune::AppHandle<Ui>, destination: Destination) {
    window.update(move |ui, tx| crate::rune_ui::show(ui, destination, tx));
    bring_forward(window);
}

/// Opens the window on General with the Vocabulary sheet, adding a focused
/// term row when new_term says so (Labs › Vocabulary menu).
fn show_vocabulary(window: &rune::AppHandle<Ui>, new_term: bool) {
    window.update(move |ui, tx| {
        crate::rune_ui::show(ui, Destination::Settings, tx);
        if new_term {
            crate::rune_ui::vocabulary::open_new_term(ui, tx);
        } else {
            crate::rune_ui::vocabulary::open(ui);
        }
    });
    bring_forward(window);
}

/// Opens the window where its footer shows the update check's outcome.
fn show_update_check(window: &rune::AppHandle<Ui>) {
    window.update(|ui, _| crate::rune_ui::update_check_asked(ui));
    show(window, Destination::Settings);
}

/// Opens the window in front, from the main thread.
pub(crate) fn bring_window_forward() {
    with_window(bring_forward);
}

#[cfg(hex_capture)]
pub(crate) fn open_paste_history() {
    with_window(|window| {
        window.update(crate::rune_ui::show_all_history);
        bring_forward(window);
    });
}

#[cfg(hex_capture)]
pub(crate) fn open_routing_rules() {
    with_window(|window| show(window, Destination::RoutingRules));
}
fn bring_forward(window: &rune::AppHandle<Ui>) {
    // An open window always shows the Dock icon: hiding it
    // would deactivate Hex and drop the window behind other apps.
    set_dock_icon_visible(true);
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        app.activate();
    }
    window.open();
    wake_pump();
    if let Some(runtime) = runtime() {
        let _ = runtime.send(Request::ReloadSettings);
    }
}

impl Pump {
    fn pace(&self, indicator: &DictationIndicatorUi) -> PumpPace {
        if indicator.animating() {
            PumpPace::Fast
        } else if window_visible()
            || crate::macos_rune::status_item::is_menu_open()
            || !self.meeting_waiters.is_empty()
            || RESTART_REQUESTED.load(Ordering::Acquire)
            || matches!(self.meeting_state, MeetingMenuState::Recording { .. })
        {
            PumpPace::Active
        } else {
            PumpPace::Idle
        }
    }

    fn tick(&mut self, indicator: &mut DictationIndicatorUi) {
        if self.shutdown.load(Ordering::Relaxed) {
            self.runtime_cancel();
            self.window.quit();
            return;
        }
        // Restart to update swapped in the new version after its final check.
        match UPDATER
            .get()
            .and_then(crate::updater::Updater::take_restart)
        {
            Some(Ok(())) => {
                RESTART_REQUESTED.store(false, Ordering::Release);
                self.window.quit();
                return;
            }
            Some(Err(error)) => {
                RESTART_REQUESTED.store(false, Ordering::Release);
                tracing::warn!(error = %format!("{error:#}"), "could not restart into the update");
            }
            None => {}
        }
        while let Ok(event) = self.indicator_events.try_recv() {
            indicator.handle(event);
        }
        // A Dock icon change repairs the panel once even where AppKit still
        // reports the active Space, before the usual per-tick check.
        indicator.reassert_after_activation_policy_change();
        indicator.follow_pointer();
        while let Ok(call) = self.developer_calls.try_recv() {
            let reply = self.developer(call.command, indicator);
            let _ = call.reply.send(reply);
        }
        while let Ok(call) = self.control_calls.try_recv() {
            self.control(call);
        }
        while let Some(action) = self
            .status_actions
            .as_ref()
            .and_then(|actions| actions.try_recv().ok())
        {
            self.status_action(action);
        }
        while let Ok(event) = self.controller_events.try_recv() {
            self.settle_meeting_waiters(Some(&event));
            self.controller_event(event);
            self.meeting_dirty = true;
        }
        if !self.meeting_waiters.is_empty() {
            self.settle_meeting_waiters(None);
        }
        #[cfg(hex_capture)]
        if let Some(overlays) = &mut self.capture_overlays {
            overlays.follow_recordings();
        }
        if self.status_actions.is_none() {
            return;
        }
        let menu_open = crate::macos_rune::status_item::is_menu_open();
        if let Some(published) = self.runtime.published()
            && self
                .last_published
                .as_ref()
                .is_none_or(|prev| !Arc::ptr_eq(prev, &published))
        {
            let models_changed = self.last_published.as_ref().is_none_or(|prev| {
                prev.model_menu != published.model_menu || prev.preparation != published.preparation
            });
            if models_changed {
                crate::macos_rune::status_item::update_transcription(
                    &published.model_menu,
                    &published.preparation,
                );
            }
            crate::macos_rune::status_item::update_console(&published.settings);
            crate::macos_rune::status_item::update_paste_last(&published.settings);
            crate::macos_rune::status_item::update_software(&published.update_status);
            crate::macos_rune::status_item::update_pause();
            if menu_open {
                crate::macos_rune::status_item::update_annotate(&published.settings);
            }
            self.meeting_dirty = true;
            self.last_published = Some(published);
        }
        let hide_icon = crate::labs::hide_menu_bar_icon();
        let meetings_enabled = crate::app_settings::meetings_enabled();
        if hide_icon != self.last_hide_icon || meetings_enabled != self.last_meetings_enabled {
            self.last_hide_icon = hide_icon;
            self.last_meetings_enabled = meetings_enabled;
            self.meeting_dirty = true;
        }
        let now = Instant::now();
        let timer_ticking = matches!(self.meeting_state, MeetingMenuState::Recording { .. })
            && (menu_open || !crate::labs::hide_meeting_menu_bar_timer());
        if self.meeting_dirty || (timer_ticking && now >= self.meeting_menu_at) {
            crate::macos_rune::status_item::update_meeting(&self.meeting_state, meetings_enabled);
            self.meeting_dirty = false;
            self.meeting_menu_at = now + MEETING_MENU_REFRESH;
        }
        if menu_open && now >= self.open_menu_at {
            crate::macos_rune::status_item::update_calendar_menu();
            crate::macos_rune::status_item::update_software(&update_status());
            crate::macos_rune::status_item::update_pause();
            if let Some(published) = &self.last_published {
                crate::macos_rune::status_item::update_annotate(&published.settings);
                // Signing in or out and the Console card's model change the
                // saved settings without the local model menu, so the row
                // follows the file while the menu is open.
                crate::macos_rune::status_item::update_console(&published.settings);
            }
            self.open_menu_at = now + MEETING_MENU_REFRESH;
        }
    }

    fn runtime_cancel(&self) {
        let _ = self.runtime.send(Request::CancelModel);
    }

    fn status_action(&mut self, action: StatusItemAction) {
        match action {
            StatusItemAction::OpenSettings => show(&self.window, Destination::Settings),
            StatusItemAction::OpenModels => show(&self.window, Destination::Models),
            // Labs › Vocabulary menu: Settings' Vocabulary sheet, with a
            // term row already focused at its end.
            StatusItemAction::AddVocabularyTerm => {
                if !crate::labs::vocabulary_menu() {
                    return;
                }
                show_vocabulary(&self.window, true);
            }
            // Labs › Vocabulary menu: the sheet alone.
            StatusItemAction::OpenVocabulary => {
                if !crate::labs::vocabulary_menu() {
                    return;
                }
                show_vocabulary(&self.window, false);
            }
            // Labs › Dictate from menu bar: what the dictation shortcut and
            // `hex dictation toggle` do, into the app in front.
            StatusItemAction::ToggleDictation => {
                let ready = self
                    .runtime
                    .published()
                    .is_some_and(|published| published.listener.running);
                if !crate::labs::dictation_menu() || !ready {
                    return;
                }
                let (reply, _) = std::sync::mpsc::sync_channel(1);
                let _ = self.runtime.recognition(RecognitionControl::Capture {
                    action: crate::control::CaptureAction::Toggle,
                    print: None,
                    raw: false,
                    microphone: None,
                    reply,
                });
            }
            StatusItemAction::SelectModel(model) => {
                let _ = self.runtime.send(Request::SelectInstalledModel(model));
            }
            // Signing in and picking a Console model happen on General's
            // Console card; switching to an empty one would only fail the
            // next dictation. Ignore while the Lab is off without touching Console.
            StatusItemAction::SelectConsoleModel => {
                let Some(published) = self.runtime.published() else {
                    return;
                };
                if !crate::app_settings::console_dictation_available(&published.settings) {
                    return;
                }
                if crate::macos_rune::status_item::console_menu_ready(&published.settings) {
                    if let Err(error) = self.runtime.send(Request::SelectConsoleModel) {
                        tracing::warn!(%error, "could not select OpenCode Console");
                    }
                } else {
                    show(&self.window, Destination::Models);
                }
            }
            StatusItemAction::CancelModelPreparation => {
                let _ = self.runtime.send(Request::CancelModel);
            }
            StatusItemAction::ToggleAnnotate => {
                #[cfg(hex_capture)]
                {
                    let (reply, _) = std::sync::mpsc::sync_channel(1);
                    let _ = self.runtime.recognition(RecognitionControl::ScrawlCapture {
                        action: crate::control::ScrawlCaptureAction::Toggle,
                        reply,
                    });
                }
            }
            StatusItemAction::PasteLast => {
                let _ = self
                    .runtime
                    .recognition(RecognitionControl::PasteLast { reply: None });
            }
            // Labs › Copy dictation audio: the newest kept recording as a
            // file on the clipboard, never pasted.
            StatusItemAction::CopyLastDictationAudio => {
                if !crate::labs::copy_dictation_audio() {
                    return;
                }
                if let Err(error) =
                    crate::history::recordings::copy_newest(self.runtime.history().as_ref())
                {
                    tracing::warn!(%error, "could not copy the last dictation's audio");
                }
            }
            // Labs › Copy recent dictations: copied, never pasted.
            StatusItemAction::CopyRecentDictation(id) => {
                if !crate::labs::recent_dictations() {
                    return;
                }
                let copied = self
                    .runtime
                    .history()
                    .and_then(|history| history.final_text(id))
                    .ok_or_else(|| eyre!("that dictation is no longer in History"))
                    .and_then(|text| {
                        arboard::Clipboard::new()?.set_text(text)?;
                        Ok(())
                    });
                if let Err(error) = copied {
                    tracing::warn!(%error, "could not copy a recent dictation");
                }
            }
            // Labs › Upcoming meetings in menu bar: opens the link without
            // recording, records the occurrence so its reminder never pops,
            // and closes that reminder's capsule if it is up.
            StatusItemAction::JoinCalendarMeeting(meeting) => {
                if !crate::labs::calendar_menu() {
                    return;
                }
                if self
                    .controller_commands
                    .try_send(ControllerCommand::JoinFromMenu(meeting))
                    .is_err()
                {
                    tracing::warn!("could not reach the meeting controller to join a meeting");
                }
            }
            StatusItemAction::Update => {
                let Some(updater) = UPDATER.get() else {
                    return;
                };
                let action = updater.menu_action();
                // A check from the menu bar opens the window, whose footer
                // says how it went: up to date or couldn't check (#1120).
                if action == DesktopAction::CheckForUpdates {
                    show_update_check(&self.window);
                }
                if let Err(error) = update_action(&action) {
                    tracing::warn!(error = %format!("{error:#}"), "the update menu item failed");
                }
            }
            StatusItemAction::StartMeeting => {
                if let Err(error) = self.runtime.meeting(MeetingRequest::Start { title: None }) {
                    tracing::warn!(%error, "could not start meeting from status item");
                }
            }
            StatusItemAction::StopMeeting => {
                if let Err(error) = self.runtime.meeting(MeetingRequest::Stop) {
                    tracing::warn!(%error, "could not stop meeting from status item");
                }
            }
            // Labs › Mute the microphone while recording: the recording's own
            // microphone leaves or returns; the call's audio records on.
            StatusItemAction::ToggleMeetingMicrophoneMute => {
                if !crate::labs::meeting_microphone_mute() {
                    return;
                }
                let muted = !crate::meeting::microphone_muted();
                if let Err(error) = self
                    .runtime
                    .meeting(MeetingRequest::SetMicrophoneMuted(muted))
                {
                    tracing::warn!(%error, "could not mute the meeting microphone");
                }
                self.meeting_dirty = true;
            }
            StatusItemAction::CopyLastMeetingTranscript => {
                spawn_clipboard_copy("last meeting transcript", || {
                    crate::meeting::latest_transcript_markdown()
                });
            }
            StatusItemAction::CopyChapter(index) => {
                let MeetingMenuState::Recording { id, .. } = &self.meeting_state else {
                    return;
                };
                let id = id.clone();
                spawn_clipboard_copy("a meeting section", move || {
                    crate::meeting::section_for_id(&id, index)
                });
            }
            StatusItemAction::OpenMeetings => show(&self.window, Destination::Meetings(None)),
            // Labs › Pause from menu bar: only keyboard shortcuts stop; the
            // menu's own actions keep working. The row says Resume Hex while
            // a resume waits, and choosing it again leaves it waiting.
            StatusItemAction::TogglePause => {
                crate::shortcut_pause::toggle();
                // Carbon hotkeys register for secure input, so a pause must
                // drop them and a resume re-add them now, not at the next
                // quarter-second poll.
                crate::suppression::secure_input::refresh();
                crate::macos_rune::status_item::update_pause();
            }
            StatusItemAction::Quit => {
                self.runtime_cancel();
                self.window.quit();
            }
        }
    }

    fn controller_event(&mut self, event: ControllerEvent) {
        self.capsules.event(&event);
        crate::meeting::finished_events::follow(&self.meeting_state, &event);
        // The shared recording state the local API reads.
        crate::meeting::active::mirror_event(&event);
        match event {
            ControllerEvent::Offer(..)
            | ControllerEvent::OfferWithdrawn(_)
            | ControllerEvent::Reminder { .. }
            | ControllerEvent::ReminderWithdrawn { .. }
            | ControllerEvent::CallEndedWithdrawn => {}
            ControllerEvent::Starting(_) => {
                self.meeting_state = MeetingMenuState::Starting { stopping: false }
            }
            ControllerEvent::RecordingStarted { id, title, .. } => {
                self.meeting_state = MeetingMenuState::recording_started(id, title);
            }
            ControllerEvent::SourceWarning { warning } => {
                self.meeting_state.source_warning(warning)
            }
            ControllerEvent::Chapters(chapters) => {
                if let MeetingMenuState::Recording {
                    chapters: shown, ..
                } = &mut self.meeting_state
                {
                    *shown = chapters;
                }
            }
            ControllerEvent::Retitled { title } => {
                if let MeetingMenuState::Recording { title: shown, .. } = &mut self.meeting_state {
                    *shown = title;
                }
            }
            ControllerEvent::CallEnded { app, stops_at, .. } => {
                if stops_at.is_some() {
                    tracing::info!(%app, "the call ended; the recording stops after its grace unless kept");
                } else {
                    tracing::info!(%app, "the call ended; the recording continues until Stop");
                }
            }
            ControllerEvent::Stopping => self.meeting_state.stopping_requested(),
            ControllerEvent::Transcribing => self.meeting_state.transcribing(),
            ControllerEvent::Finished(manifest) => {
                tracing::info!(id = %manifest.id, "meeting transcript ready");
                self.meeting_state = MeetingMenuState::Idle;
            }
            ControllerEvent::Discarded(id) => {
                tracing::info!(%id, "meeting discarded; moved to the Trash");
                self.meeting_state = MeetingMenuState::Idle;
            }
            ControllerEvent::NotesProgress(_) | ControllerEvent::NotesFinished(_) => {}
            ControllerEvent::Failed { title, error } => {
                let kind = if matches!(self.meeting_state, MeetingMenuState::Transcribing { .. }) {
                    crate::rune_ui::MeetingFailureKind::Transcription
                } else {
                    crate::rune_ui::MeetingFailureKind::Recording
                };
                tracing::error!(%title, %error, ?kind, "meeting failed");
                self.meeting_state = MeetingMenuState::Idle;
                let message = format!("{title}: {error}");
                self.window
                    .update(move |ui, _| crate::rune_ui::meeting_failed(ui, kind, message));
                show(&self.window, Destination::Meetings(None));
            }
            ControllerEvent::ImportFailed { error } => {
                tracing::error!(%error, "meeting audio import failed");
                let message = error.clone();
                self.window
                    .update(move |ui, _| crate::rune_ui::meeting_import_failed(ui, message));
                show(&self.window, Destination::Meetings(None));
            }
            ControllerEvent::TranscriptEditFailed { error } => {
                tracing::error!(%error, "could not delete meeting transcript lines");
                let message = error.clone();
                self.window
                    .update(move |ui, _| crate::rune_ui::meeting_edit_failed(ui, message));
                show(&self.window, Destination::Meetings(None));
            }
        }
    }

    fn developer(
        &mut self,
        command: crate::control::developer_control::DeveloperCommand,
        indicator: &mut DictationIndicatorUi,
    ) -> crate::control::developer_control::DeveloperReply {
        use crate::control::developer_control::{
            DeveloperCommand, DeveloperHudState, DeveloperPane, DeveloperReply,
        };
        match command {
            DeveloperCommand::Status => DeveloperReply::State {
                window_open: window_visible(),
                pane: None,
            },
            DeveloperCommand::Hud { state } => {
                indicator.handle(DictationIndicatorEvent::Reset);
                match state {
                    DeveloperHudState::Reset => {}
                    DeveloperHudState::Recording => {
                        indicator.handle(DictationIndicatorEvent::Started);
                        indicator.handle(DictationIndicatorEvent::Meter {
                            average: 0.08,
                            peak: 0.42,
                        });
                    }
                    DeveloperHudState::Transcribing => {
                        indicator.handle(DictationIndicatorEvent::Submitted { job_id: 0 });
                        indicator.handle(DictationIndicatorEvent::Transcribing { job_id: 0 });
                    }
                    DeveloperHudState::Processing => {
                        indicator.handle(DictationIndicatorEvent::Submitted { job_id: 0 });
                        indicator.handle(DictationIndicatorEvent::Processing { job_id: 0 });
                    }
                }
                DeveloperReply::Ok
            }
            DeveloperCommand::ShowPane { pane } => {
                let destination = match pane {
                    DeveloperPane::Settings => Destination::Settings,
                    DeveloperPane::Modes => Destination::Modes,
                    DeveloperPane::History => Destination::History,
                    DeveloperPane::Meetings => Destination::Meetings(None),
                    other => {
                        return DeveloperReply::error(
                            "pane-unavailable",
                            format!("the Rune window has no {other:?} pane"),
                        );
                    }
                };
                show(&self.window, destination);
                DeveloperReply::Ok
            }
        }
    }
}

objc2::define_class!(
    /// The main menu's, the reopen Apple event's, and AppKit terminate's target.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(showSettings:))]
        fn show_settings(&self, _sender: Option<&AnyObject>) {
            with_window(|window| show(window, Destination::Settings));
        }

        #[unsafe(method(checkForUpdates:))]
        fn check_for_updates(&self, _sender: Option<&AnyObject>) {
            with_window(show_update_check);
            let _ = update_action(&crate::desktop::host::DesktopAction::CheckForUpdates);
        }

        #[unsafe(method(hideHex:))]
        fn hide_hex(&self, _sender: Option<&AnyObject>) {
            crate::app_settings::hide_application();
        }

        #[unsafe(method(quitHex:))]
        fn quit_hex(&self, _sender: Option<&AnyObject>) {
            with_window(|window| window.quit());
        }

        #[unsafe(method(closeWindow:))]
        fn close_window(&self, _sender: Option<&AnyObject>) {
            with_window(|window| window.close());
        }

        #[unsafe(method(minimizeWindow:))]
        fn minimize_window(&self, _sender: Option<&AnyObject>) {
            with_window(|window| window.minimize());
        }

        #[unsafe(method(handleReopen:withReplyEvent:))]
        fn handle_reopen(&self, _event: Option<&AnyObject>, _reply: Option<&AnyObject>) {
            with_window(|window| show(window, Destination::Settings));
        }

        /// A manual launch opens the window unless the window is set to stay
        /// closed, in which case this launch's activation is ignored too.
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, _notification: Option<&AnyObject>) {
            let login_item = launched_as_login_item();
            if at_launch().opens(login_item) {
                with_window(bring_forward);
            } else {
                launch::ignore_launch_activation();
                tracing::info!("starting without the window");
            }
        }

        /// ⌘Tab (or any activation) with the window closed opens it where
        /// it was, as clicking the Dock icon does.
        #[unsafe(method(applicationDidBecomeActive:))]
        fn application_did_become_active(&self, _notification: Option<&AnyObject>) {
            let app = NSApplication::sharedApplication(self.mtm());
            if !take_ignored_launch_activation() && reopen_on_activation(
                app.activationPolicy() == NSApplicationActivationPolicy::Regular,
                app.keyWindow().is_some(),
                window_visible(),
            ) {
                with_window(bring_forward);
            }
        }

        /// `-[NSApplication terminate:]` calls `exit` right after this.
        #[unsafe(method(applicationWillTerminate:))]
        fn application_will_terminate(&self, _notification: Option<&AnyObject>) {
            crate::desktop::process_exit::finish(&DRAIN);
        }
    }
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's init on a freshly allocated instance.
        unsafe { msg_send![super(this), init] }
    }
}

/// Runs `f` on the AppKit main thread through the window's event loop.
pub(crate) fn on_main_thread(f: impl FnOnce() + Send + 'static) {
    with_window(|window| window.update(move |_, _| f()));
}

fn with_window(f: impl FnOnce(&rune::AppHandle<Ui>)) {
    if let Some(window) = WINDOW.get() {
        f(window);
    }
}
