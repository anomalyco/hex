//! The runtime thread: it applies the window's and the menu bar's requests,
//! prepares and commits the transcription model, follows the keyboard layout
//! switcher, and publishes what the window and the menu bar show.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::app_settings::{AppSettings, RemoteTranscriptionBackend};
use crate::desktop::activity::{DesktopActivity, last_completed_at};
use crate::desktop::events::{EventReader, VoiceState};
use crate::desktop::host::{
    DesktopListenerSnapshot, DesktopShortcuts, DesktopTranscriptionSnapshot, DesktopUpdateStatus,
    ListenerStatus,
};
use crate::transcription::models::TranscriptionSelection;
use crate::transcription::preparation::TranscriptionPreparation;

use super::{Published, RUNTIME_TICK, Request, Shared, UPDATER, lock, update_status};

/// Idle poll interval when the Settings window and status menu are closed and
/// no dictation, preparation, or layout-switch debounce is active. Matches the
/// 2 s external `settings.json` refresh cadence; requests still wake immediately.
const RUNTIME_IDLE_TICK: Duration = Duration::from_secs(2);

#[allow(clippy::too_many_arguments)]
pub(super) fn run_runtime(
    settings: AppSettings,
    initial_input_source: Option<String>,
    requests: Receiver<Request>,
    shared: &Shared,
    shutdown: &AtomicBool,
    recognition_start: Option<SyncSender<()>>,
    listener_failure: Arc<Mutex<Option<String>>>,
    hud: crate::dictation::indicator::DictationIndicatorSender,
) {
    let mut event_reader = EventReader::open(shared.event_path().to_path_buf());
    let mut activity = DesktopActivity::default();
    activity.refresh(&mut event_reader);
    let last_completed_at = last_completed_at(event_reader.events().iter());
    let mut runtime = Runtime {
        keyboard_switcher: crate::transcription::keyboard_model_switching::Switcher::new(
            settings.keyboard_model_switching.clone(),
            initial_input_source,
        ),
        app_switcher: crate::transcription::app_model_switching::Switcher::new(
            settings.labs.app_model_switching,
            settings
                .labs
                .app_model_switching
                .then(|| crate::transcription::app_model_switching::startup_choice(&settings))
                .flatten(),
        ),
        automatic_preparation: None,
        pending_swap: None,
        hud: hud.clone(),
        settings,
        preparation: TranscriptionPreparation::default(),
        recognition_start,
        listener_failure,
        event_reader,
        activity,
        last_completed_at,
        started_at: shared.started_at,
        model_menu_cache: ModelMenuCache::default(),
    };
    let mut applied_history_retention = runtime.settings.history_retention;
    let initial = Arc::new(runtime.publish());
    let mut last_running = initial.listener.running;
    let mut last_update_status = initial.update_status.clone();
    let mut last_update_notes = initial.update_notes.clone();
    *lock(&shared.published) = Some(initial);
    for wake in lock(&shared.wakers).iter() {
        wake();
    }
    let mut settings_checked = Instant::now();
    loop {
        let ui_open = super::window_visible() || super::status_item::is_menu_open();
        let wait = runtime.tick_interval(ui_open);
        let mut next = match requests.recv_timeout(wait) {
            Ok(request) => Some(request),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut handled_request = false;
        while let Some(request) = next {
            handled_request = true;
            runtime.handle(request);
            next = requests.try_recv().ok();
        }
        if shutdown.load(Ordering::Relaxed) {
            break;
        }
        let now = Instant::now();
        let mut dirty = handled_request;
        if now.duration_since(settings_checked) >= RUNTIME_IDLE_TICK {
            settings_checked = now;
            dirty |= runtime.reload_settings();
        }
        dirty |= runtime.tick_at(now);
        dirty |= runtime.refresh_activity();
        let preparation_active = runtime.preparation.is_active();
        let running =
            runtime.recognition_start.is_none() && lock(&runtime.listener_failure).is_none();
        let update = update_status();
        let ui_open = super::window_visible() || super::status_item::is_menu_open();
        let check_notes = update != last_update_status
            || matches!(update, DesktopUpdateStatus::ReadyToRestart)
            || (ui_open && last_update_notes.is_some());
        let notes = check_notes.then(|| UPDATER.get().and_then(crate::updater::Updater::notes));
        let notes_changed = notes
            .as_ref()
            .is_some_and(|next| next != &last_update_notes);
        let model_menu_stale = ui_open
            && runtime
                .model_menu_cache
                .needs_refresh(&runtime.settings, preparation_active, now);
        if !dirty
            && !preparation_active
            && running == last_running
            && update == last_update_status
            && !notes_changed
            && !model_menu_stale
        {
            continue;
        }
        let published = Arc::new(runtime.publish_with(
            now,
            update,
            notes.unwrap_or_else(|| last_update_notes.clone()),
        ));
        last_running = published.listener.running;
        last_update_status = published.update_status.clone();
        last_update_notes = published.update_notes.clone();
        let new_retention = (published.settings.history_retention != applied_history_retention)
            .then_some(published.settings.history_retention);
        let changed = {
            let mut current = lock(&shared.published);
            let changed = current.as_deref() != Some(&published)
                || current.as_ref().is_some_and(|old| {
                    old.settings.source.revision != published.settings.source.revision
                });
            if changed {
                *current = Some(published);
            }
            changed
        };
        if changed {
            if let Some(retention) = new_retention
                && let Some(history) = super::runtime().and_then(|runtime| runtime.history())
            {
                if let Err(error) = history.set_retention(retention) {
                    tracing::warn!(%error, "could not apply history retention");
                } else {
                    applied_history_retention = retention;
                }
            }
            for wake in lock(&shared.wakers).iter() {
                wake();
            }
        }
    }
    runtime.preparation.cancel();
}

/// Two selections that load the same thing.
pub(super) fn same_model_and_language(
    left: &TranscriptionSelection,
    right: &TranscriptionSelection,
) -> bool {
    left.model == right.model && left.language == right.language
}

/// Whether setup can carry on without the user. Console runs no local model,
/// so it exempts only the model condition: the microphone and Accessibility
/// still gate the shortcut and paste. A local selection also needs its model
/// file. The launch window and the listener both decide with this.
pub(super) fn launch_ready(settings: &AppSettings) -> bool {
    if crate::app_settings::remote_transcription_enabled(settings) {
        return crate::desktop::onboarding::SetupStatus {
            transcription_model: true,
            ..crate::desktop::onboarding::status_with_transcription_model(false)
        }
        .ready();
    }
    crate::desktop::onboarding::launch_ready(&settings.transcription)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AutomaticSwitch {
    Keyboard,
    App,
    /// Labs › Model switch shortcut: the preparation swaps both selections.
    Swap,
}

pub(super) struct Runtime {
    pub(super) settings: AppSettings,
    pub(super) preparation: TranscriptionPreparation,
    pub(super) keyboard_switcher: crate::transcription::keyboard_model_switching::Switcher,
    /// Labs › Switch model with app: the foreground application's mode choice.
    pub(super) app_switcher: crate::transcription::app_model_switching::Switcher,
    pub(super) automatic_preparation: Option<AutomaticSwitch>,
    /// The selection a running swap preparation swaps back to.
    pub(super) pending_swap: Option<crate::app_settings::KeyboardModelChoice>,
    /// The HUD, for a switch that failed where the person asked for it.
    pub(super) hud: crate::dictation::indicator::DictationIndicatorSender,
    /// Starts the listener once setup is ready; `None` once started.
    pub(super) recognition_start: Option<SyncSender<()>>,
    /// Why the listener stopped, once it has.
    pub(super) listener_failure: Arc<Mutex<Option<String>>>,
    /// The listener's event log, read on this thread so the window can show a
    /// failed dictation without another polling thread.
    pub(super) event_reader: EventReader,
    pub(super) activity: DesktopActivity,
    /// When the current session's newest dictation completed.
    pub(super) last_completed_at: Option<u64>,
    /// When this runtime started, in the event log's wall-clock ms. Failures
    /// older than this belong to the previous session.
    pub(super) started_at: u64,
    pub(super) model_menu_cache: ModelMenuCache,
}

const MODEL_MENU_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Default)]
pub(super) struct ModelMenuCache {
    state: std::cell::RefCell<Option<CachedModelMenu>>,
}

struct CachedModelMenu {
    entries: Vec<crate::desktop::tray_menu::ModelMenuEntry>,
    refreshed_at: Instant,
    revision: u64,
    selection: TranscriptionSelection,
    preparing: bool,
}

impl ModelMenuCache {
    pub(super) fn needs_refresh(
        &self,
        settings: &AppSettings,
        preparing: bool,
        now: Instant,
    ) -> bool {
        self.state.borrow().as_ref().is_none_or(|cached| {
            cached.revision != settings.source.revision
                || cached.selection != settings.transcription
                || cached.preparing != preparing
                || now.duration_since(cached.refreshed_at) >= MODEL_MENU_CACHE_TTL
        })
    }

    pub(super) fn get_with(
        &self,
        settings: &AppSettings,
        preparing: bool,
        now: Instant,
        installed: impl Fn(&crate::transcription::models::ModelDefinition, &str) -> bool,
    ) -> Vec<crate::desktop::tray_menu::ModelMenuEntry> {
        if let Some(cached) = self.state.borrow().as_ref()
            && cached.revision == settings.source.revision
            && cached.selection == settings.transcription
            && cached.preparing == preparing
            && now.duration_since(cached.refreshed_at) < MODEL_MENU_CACHE_TTL
        {
            return cached.entries.clone();
        }
        let entries = crate::desktop::tray_menu::model_menu_entries(settings, preparing, installed);
        *self.state.borrow_mut() = Some(CachedModelMenu {
            entries: entries.clone(),
            refreshed_at: now,
            revision: settings.source.revision,
            selection: settings.transcription.clone(),
            preparing,
        });
        entries
    }
}

impl Runtime {
    pub(super) fn handle(&mut self, request: Request) {
        match request {
            Request::ChooseModel { model, language } => {
                self.manual_choice();
                // A model chosen in the picker or by `hex model install` is a
                // local choice even while Console is selected: save Local
                // first, and never start local work if that save fails.
                if crate::app_settings::remote_transcription_enabled(&self.settings)
                    && !self.save_backend(RemoteTranscriptionBackend::Local)
                {
                    return;
                }
                let selection = TranscriptionSelection { model, language };
                self.start_preparation(selection, false);
            }
            Request::SelectInstalledModel(model) => {
                self.reload_settings();
                self.manual_choice();
                // A local model chosen from the menu bar while Console is
                // active selects Local first, and never starts local work if
                // that save fails. While the Lab is off, leave a saved Console
                // backend untouched.
                if crate::app_settings::remote_transcription_enabled(&self.settings)
                    && !self.save_backend(RemoteTranscriptionBackend::Local)
                {
                    return;
                }
                self.start_preparation(self.settings.transcription_for_model(model), true);
            }
            Request::SelectConsoleModel => {
                self.reload_settings();
                if !crate::app_settings::console_dictation_available(&self.settings) {
                    return;
                }
                // Console runs no local model: an in-flight local preparation
                // is cancelled here instead of leaving the menu saying
                // "Preparing…" for work nothing will use.
                self.manual_choice();
                self.preparation.cancel();
                self.save_backend(RemoteTranscriptionBackend::Console);
            }
            Request::UseInstalledSelection(selection) => {
                self.manual_choice();
                // An explicit local choice selects Local even when it names
                // the pair already saved under Console.
                if crate::app_settings::remote_transcription_enabled(&self.settings)
                    && !self.save_backend(RemoteTranscriptionBackend::Local)
                {
                    return;
                }
                // A saved file still needs its check even when the choice
                // names it again; one with no file has nothing to load.
                let same = same_model_and_language(&selection, &self.settings.transcription);
                let check = crate::transcription::models::validate(&selection).is_ok_and(|model| {
                    crate::transcription::models::needs_check(&model, &selection.language)
                });
                if !same || check {
                    self.start_preparation(selection, true);
                }
            }
            Request::InputSourceChanged(source) => {
                if self
                    .keyboard_switcher
                    .source_changed(source, Instant::now())
                {
                    self.supersede_automatic();
                }
            }
            Request::CancelModel => {
                self.manual_choice();
                self.preparation.cancel();
            }
            Request::SwapModel => self.swap_model(),
            Request::ReloadSettings => {
                self.reload_settings();
            }
            Request::Desktop(_)
            | Request::CaptureShortcutFor(_)
            | Request::CancelShortcut
            | Request::SetShortcut { .. } => {}
        }
    }

    pub(super) fn tick_interval(&self, ui_open: bool) -> Duration {
        let active = ui_open
            || self.preparation.is_active()
            || self.recognition_start.is_some()
            || self.keyboard_switcher.has_pending()
            || self.settings.labs.app_model_switching
            || matches!(
                self.activity.state,
                Some(VoiceState::Dictating | VoiceState::Transcribing | VoiceState::Stopping)
            );
        if active {
            RUNTIME_TICK
        } else {
            RUNTIME_IDLE_TICK
        }
    }

    fn reload_settings(&mut self) -> bool {
        match self.settings.refreshed() {
            Ok(Some(settings)) => {
                if self
                    .keyboard_switcher
                    .configure(settings.keyboard_model_switching.clone(), Instant::now())
                {
                    self.supersede_automatic();
                }
                if self
                    .app_switcher
                    .configure(settings.labs.app_model_switching)
                {
                    self.supersede_automatic();
                }
                self.settings = settings;
                true
            }
            Ok(None) => false,
            Err(error) => {
                tracing::warn!(%error, "could not reload settings");
                false
            }
        }
    }

    /// Saves the speech source chosen in General's cards or the menu bar,
    /// keeping both saved model pairs. A failed save leaves the current
    /// backend in place and shows the error where a failed model switch does.
    fn save_backend(&mut self, backend: RemoteTranscriptionBackend) -> bool {
        let mut settings = match AppSettings::load() {
            Ok(settings) => settings,
            Err(error) => {
                tracing::warn!(%error, "could not load settings to save the speech source");
                self.preparation.set_error(Some(format!("{error:#}")));
                return false;
            }
        };
        if settings.remote_transcription.backend == backend {
            // The source already chosen is no longer in error: a failed save
            // of another one must not outlive this successful choice.
            self.preparation.set_error(None);
            return true;
        }
        let base = settings.clone();
        settings.remote_transcription.backend = backend;
        match base.update(&settings) {
            Ok(saved) => {
                self.settings = saved;
                self.preparation.set_error(None);
                true
            }
            Err(error) => {
                tracing::warn!(%error, "could not save the speech source");
                self.preparation.set_error(Some(format!("{error:#}")));
                false
            }
        }
    }

    fn manual_choice(&mut self) {
        self.keyboard_switcher.manual_choice();
        self.app_switcher.manual_choice();
        self.supersede_automatic();
    }

    /// Starts a preparation that isn't a swap, dropping any swap it
    /// supersedes so that swap's way back can never commit.
    fn start_preparation(&mut self, selection: TranscriptionSelection, installed_only: bool) {
        self.pending_swap = None;
        self.preparation.start(selection, installed_only);
    }

    /// Starts an automatic (keyboard or app) preparation unless Console is
    /// selected: Console runs no local model, so those switches neither load
    /// one nor change the saved Local pair. Returns whether it started.
    fn start_automatic_preparation(
        &mut self,
        selection: TranscriptionSelection,
        installed_only: bool,
    ) -> bool {
        if crate::app_settings::remote_transcription_enabled(&self.settings) {
            return false;
        }
        self.start_preparation(selection, installed_only);
        true
    }

    fn supersede_automatic(&mut self) {
        // A source being cycled through must not cancel a manual operation.
        // Manual work is superseded only when the debounced choice is due.
        if let Some(source) = self.automatic_preparation.take() {
            self.preparation.cancel();
            match source {
                AutomaticSwitch::Keyboard => self.keyboard_switcher.cancel_applying(),
                AutomaticSwitch::App => self.app_switcher.cancel_applying(),
                AutomaticSwitch::Swap => self.pending_swap = None,
            }
        }
    }

    /// Labs › Model switch shortcut: prepares the saved other model, installed
    /// only, and swaps both selections together once it loads. A press while a
    /// capture records is ignored; a failure leaves the running model and the
    /// saved selection as they were.
    fn swap_model(&mut self) {
        use crate::transcription::other_model;
        if crate::transcription::engine::dictation_busy() {
            tracing::info!("the model switch request was ignored while dictating");
            return;
        }
        let plan = match other_model::planned(&self.settings) {
            Ok(Some(plan)) => plan,
            Ok(None) => return,
            Err(error) => {
                self.report_switch_error(&error);
                return;
            }
        };
        if let Err(error) = other_model::installed(&plan) {
            self.report_switch_error(&error);
            return;
        }
        self.manual_choice();
        // The swap shortcut asks for a local model explicitly: save Local
        // before loading it, and leave the running Console source alone if
        // that save fails.
        if crate::app_settings::remote_transcription_enabled(&self.settings)
            && !self.save_backend(RemoteTranscriptionBackend::Local)
        {
            return;
        }
        self.pending_swap = Some(plan.other);
        self.preparation.start(plan.to, true);
        self.automatic_preparation = Some(AutomaticSwitch::Swap);
    }

    /// Shows a failed switch in Settings, and beside the HUD.
    fn report_switch_error(&self, error: &crate::transcription::other_model::SwitchError) {
        self.preparation.set_error(Some(error.message()));
        if let Some((template, detail)) = error.notice() {
            self.hud.send(
                crate::dictation::indicator::DictationIndicatorEvent::Failed {
                    message: Some(crate::desktop::i18n::tr_fill(template, detail)),
                },
            );
        }
    }

    /// Follows the keyboard layout switcher's due choice, if any.
    fn switch_with_keyboard(&mut self, now: Instant) -> bool {
        let Some(choice) = self.keyboard_switcher.take_due_when_idle(now) else {
            return false;
        };
        let selection = TranscriptionSelection {
            language: choice.language,
            ..self.settings.transcription_for_model(choice.model)
        };
        if !same_model_and_language(&selection, &self.settings.transcription) {
            if self.automatic_preparation == Some(AutomaticSwitch::App) {
                self.app_switcher.cancel_applying();
            }
            if self.start_automatic_preparation(selection, true) {
                self.automatic_preparation = Some(AutomaticSwitch::Keyboard);
            } else {
                // Console runs no local model: settle the layout switch
                // without loading one or replacing the saved pair.
                self.keyboard_switcher.cancel_applying();
                self.pending_swap = None;
            }
        } else {
            // The debounced choice keeps the current model, but must
            // still prevent an older manual preparation replacing it.
            self.keyboard_switcher.commit();
            if self.automatic_preparation.take() == Some(AutomaticSwitch::App) {
                self.app_switcher.cancel_applying();
            }
            self.pending_swap = None;
            self.preparation.cancel();
        }
        true
    }

    /// Feeds one foreground read to the app switcher. Hex's own window and a
    /// moment with no application in front carry no mode, so they leave the
    /// last match and any switch it scheduled alone. A dictation that records
    /// or transcribes, or a meeting that records, holds a due switch until it
    /// finishes.
    pub(super) fn follow_app(
        &mut self,
        observation: crate::transcription::app_model_switching::Observation<'_>,
        now: Instant,
    ) -> bool {
        if !self.settings.labs.app_model_switching {
            return false;
        }
        let mut changed = false;
        if self.app_switcher.observe(
            observation,
            |application, bundle_name| {
                crate::transcription::app_model_switching::mode_choice(
                    &self.settings,
                    application,
                    bundle_name,
                )
            },
            now,
        ) {
            self.supersede_automatic();
            changed = true;
        }
        if crate::transcription::app_model_switching::automatic_switch_held() {
            return changed;
        }
        let Some(choice) = self
            .app_switcher
            .take_due(now, &self.settings.transcription)
        else {
            return changed;
        };
        let selection = TranscriptionSelection {
            language: choice.language,
            ..self.settings.transcription_for_model(choice.model)
        };
        if self.automatic_preparation == Some(AutomaticSwitch::Keyboard) {
            self.keyboard_switcher.cancel_applying();
        }
        if self.start_automatic_preparation(selection, true) {
            self.automatic_preparation = Some(AutomaticSwitch::App);
        } else {
            self.app_switcher.cancel_applying();
        }
        true
    }

    /// Reads the listener's newest events, bounded by `EventReader`'s
    /// retention, so the window's warning follows failed dictations.
    fn refresh_activity(&mut self) -> bool {
        if !self.activity.refresh_changed(&mut self.event_reader) {
            return false;
        }
        self.last_completed_at = last_completed_at(self.event_reader.events().iter());
        true
    }

    pub(super) fn tick_at(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if crate::transcription::other_model::take_request() {
            self.swap_model();
            changed = true;
        }
        changed |= self.switch_with_keyboard(now);
        // Read the frontmost application only while the lab is on. Hex's own
        // window names no mode and is ignored.
        if self.settings.labs.app_model_switching {
            let (application, bundle_name) =
                crate::dictation::context::frontmost_other_application().unzip();
            changed |= self.follow_app(
                crate::transcription::app_model_switching::Observation::frontmost(
                    application.as_deref(),
                    bundle_name.flatten().as_deref(),
                ),
                now,
            );
        }
        if let Some(result) = self.preparation.poll() {
            changed = true;
            let automatic = self.automatic_preparation.take();
            // A swap's way back is saved with the selection it swaps in, in
            // one write, only once the new model has loaded.
            let swap_other = (automatic == Some(AutomaticSwitch::Swap))
                .then(|| self.pending_swap.take())
                .flatten();
            let result = result.and_then(|selection| {
                crate::transcription::models::validate(&selection).map_err(|e| e.to_string())?;
                // Only a preparation that changes what Hex runs replaces the
                // saved choice: a check of that same model, or of a lost
                // import's fallback, leaves the saved selection alone.
                let effective =
                    crate::transcription::custom_models::runnable(&self.settings.transcription);
                if same_model_and_language(&selection, &effective) && swap_other.is_none() {
                    return Ok(());
                }
                let mut settings = AppSettings::load().map_err(|e| format!("{e:#}"))?;
                let mut candidate = settings.clone();
                if let Some(other) = swap_other {
                    candidate.model_switch_other = Some(other);
                }
                candidate.remember_transcription(selection);
                settings = settings.update(&candidate).map_err(|e| format!("{e:#}"))?;
                self.settings = settings;
                Ok(())
            });
            match result {
                Ok(()) => {
                    match automatic {
                        Some(AutomaticSwitch::Keyboard) => self.keyboard_switcher.commit(),
                        Some(AutomaticSwitch::App) => self.app_switcher.commit(),
                        Some(AutomaticSwitch::Swap) | None => {}
                    }
                    self.preparation.set_error(None);
                }
                Err(error) => {
                    match automatic {
                        Some(AutomaticSwitch::Keyboard) => self.keyboard_switcher.fail(now),
                        Some(AutomaticSwitch::App) => self.app_switcher.fail(now),
                        Some(AutomaticSwitch::Swap) | None => {}
                    }
                    tracing::warn!(%error, "could not select transcription model");
                    if automatic == Some(AutomaticSwitch::Swap) {
                        self.hud.send(
                            crate::dictation::indicator::DictationIndicatorEvent::Failed {
                                message: Some(crate::desktop::i18n::tr_fill(
                                    "Couldn't switch the speech model: {}",
                                    &error,
                                )),
                            },
                        );
                    }
                    self.preparation.set_error(Some(error));
                }
            }
        }
        if self.recognition_start.is_some()
            && launch_ready(&self.settings)
            && let Some(start) = self.recognition_start.take()
        {
            let _ = start.try_send(());
            changed = true;
        }
        changed
    }

    fn publish(&self) -> Published {
        self.publish_with(
            Instant::now(),
            update_status(),
            UPDATER.get().and_then(crate::updater::Updater::notes),
        )
    }

    fn publish_with(
        &self,
        now: Instant,
        update_status: DesktopUpdateStatus,
        update_notes: Option<crate::desktop::host::UpdateNotes>,
    ) -> Published {
        let preparation = self.preparation.status();
        let failure = lock(&self.listener_failure).clone();
        let running = self.recognition_start.is_none() && failure.is_none();
        Published {
            listener: DesktopListenerSnapshot {
                running,
                warming: false,
                status: if failure.is_some() {
                    ListenerStatus::Stopped
                } else if running {
                    ListenerStatus::Enabled
                } else {
                    ListenerStatus::WaitingForSetup
                },
                warning: failure,
                notice: None,
                last_failure: self
                    .activity
                    .visible_failure_since(self.started_at, self.last_completed_at),
                shortcuts: DesktopShortcuts::Registered,
                shortcuts_configurable: false,
            },
            transcription: DesktopTranscriptionSnapshot {
                downloaded_bytes: preparation.downloaded_bytes,
                error: preparation.error.clone(),
                preparation_stage: preparation.stage,
                selection: self.settings.transcription.clone(),
                preparing: preparation.model,
                backend: None,
            },
            update_status,
            update_notes,
            settings: self.settings.clone(),
            model_menu: self.model_menu_cache.get_with(
                &self.settings,
                preparation.model.is_some(),
                now,
                crate::transcription::models::is_installed,
            ),
            preparation,
            dictating: crate::labs::dictation_menu()
                && matches!(self.activity.state, Some(VoiceState::Dictating)),
        }
    }
}
