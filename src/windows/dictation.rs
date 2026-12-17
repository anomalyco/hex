use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};

use crate::audio::linger::MicrophoneLinger;
use crate::audio::silent_stream::reopen_silent_stream;
use crate::audio::{CaptureInstant, RecoveringAudioInput, RecoveringAudioInputEvent};
use crate::continuation::InputActivity;
use crate::control::{CaptureAction, PrintReply, PrintedTranscript};
use crate::desktop::events::{
    DictationPhase, EventLog, TranscriptPhase, VoiceEvent, VoiceState, now_ms,
};
use crate::dictation::service::{DictationQueue, Effect, MICROPHONE_LOST, ServiceDictations};
use crate::dictation::{DictationCapture, POST_RELEASE_TAIL, ReleaseWait};
use crate::transcription::PendingTranscription;
use crate::transcription::engine::TranscriptionEngine;
use crate::transcription::local_transcriber::LocalTranscriber;
use crate::transcription::models::TranscriptionSelection;
use crate::transcription::remote::{CaptureOrigin, RemoteCapture};
use crate::windows::input::WindowsHotkey;
use crate::windows::input::{HotkeyAction, WindowsHotkeyMonitor};
use crate::windows::paste::WindowsPaster;

mod finish;
mod guard;
mod output;
mod phase;
mod shortcuts;

use finish::{
    RemoteSlot, Salvaged, end_service_capture, fail, salvage_capture, start_service_capture,
    submit_capture,
};
use guard::{IndicatorGuard, Woken};
use output::{emit_state, process_dictation_job, process_paste_last, submit_paste_last};
use phase::{CapturePhase, Finishing};
use shortcuts::{Shortcuts, next_action};

const UPDATE_INTERVAL: Duration = Duration::from_millis(5);
/// The longest wait with the microphone streaming, idle or recording. Its
/// chunks (about every 10 ms) wake the loop, which then takes shortcut
/// events and commands and ends a release's tail, so it needs no wakeup of
/// its own between them. A shortcut's audio boundaries come from its
/// event's own time, so taking it at the next chunk moves nothing.
const STREAM_WAIT: Duration = Duration::from_millis(50);
/// The longest wait while idle with the microphone released: a shortcut
/// event or a command ends it at once ([`wake`]); settings and Annotate's
/// controls are taken within it.
const IDLE_RELEASED_WAIT: Duration = Duration::from_millis(50);

/// The running listener's thread, which [`wake`] unparks.
static LISTENER: Mutex<Option<thread::Thread>> = Mutex::new(None);

/// Ends the listener's idle wait at once: the keyboard hook calls it for
/// each shortcut event, and the tray and `hex` commands after sending one.
pub fn wake() {
    if let Some(listener) = LISTENER
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
    {
        listener.unpark();
    }
}

struct Job {
    /// The listener's output sequence, used by [`LatestJob`].
    id: u64,
    /// Its cancel-versus-delivery decision.
    cancel: crate::dictation::cancel::JobCancel,
    /// The manual Retry target pinned at the start; None for Service.
    retry: Option<crate::history::HistoryRetry>,
    context: crate::windows::context::PendingContext,
    /// The clip's wait, taken where the job is processed: the local engine's
    /// inference, or the Console capture whose one request that stage builds.
    transcript: Box<dyn PendingTranscription>,
    audio_ms: u64,
    /// The language the model was asked for at submission.
    language: String,
    /// The clip, kept for History while Labs › Keep recordings is on.
    recording: Option<crate::history::Recording>,
    /// The shortcut that started this capture (dictation, raw, terminal
    /// paste, or second dictation).
    flavour: crate::dictation::DictationFlavour,
    /// `hex dictation stop --print`: the text goes here, never pasted.
    print: Option<PrintReply>,
    /// A physical dictation shortcut, not a control or API request.
    by_shortcut: bool,
    /// Labs › Stop phrase: the words its capture ended with, read when the
    /// phrase was heard and removed from the transcript before processing.
    stop_phrase: Option<String>,
    /// The window in front when the capture started, where a paste returns
    /// when the desktop or a taskbar is in front instead.
    return_to: Option<crate::windows::paste::CaptureWindow>,
    /// The microphone stopped mid-dictation and this is the audio it heard
    /// first: copied instead of pasted, still kept in History.
    salvaged: bool,
}

enum OutputJob {
    Dictation(Box<Job>),
    PasteLast,
}

#[derive(Clone, Copy, PartialEq)]
enum OutputKind {
    Dictation,
    Repaste,
    Printed,
}

pub struct WindowsDictationConfig {
    pub device: Option<String>,
    pub hotkey: WindowsHotkey,
    pub paste_last_hotkey: Option<WindowsHotkey>,
    /// Dictate without processing, while it is bound.
    pub raw_dictation_hotkey: Option<WindowsHotkey>,
    /// Labs › Terminal paste shortcut, while the lab is on and it is bound.
    pub terminal_paste_hotkey: Option<WindowsHotkey>,
    /// Labs › Second dictation shortcut, while the lab is on and it is bound.
    pub second_dictation_hotkey: Option<WindowsHotkey>,
    /// Labs › Model switch shortcut, while the lab is on and it is bound.
    pub model_switch_hotkey: Option<WindowsHotkey>,
    /// Labs › Meeting shortcut, while Meetings and the lab are on and bound.
    pub meeting_hotkey: Option<WindowsHotkey>,
    /// Labs › Screen recording shortcut, while its Lab is on and it is bound:
    /// toggles the standalone recording, independent of Annotate.
    pub screen_recording_hotkey: Option<WindowsHotkey>,
    /// The Annotate key, while Annotate is on.
    pub annotate_hotkey: Option<WindowsHotkey>,
    /// The cancel shortcut; none in Hold mode without Labs › Cancel in any
    /// mode.
    pub cancel_hotkey: Option<WindowsHotkey>,
    /// Labs › Cancel in any mode: the cancel shortcut records in every
    /// trigger mode, not only in Toggle.
    pub cancel_any_mode: bool,
    pub double_tap_lock: bool,
    pub double_tap_only: bool,
    pub shortcut_mode: crate::dictation::ShortcutMode,
    pub share_dictation_shortcut: bool,
    pub while_dictating: crate::app_settings::RecordingAudioBehavior,
    pub release_microphone_while_idle: bool,
    pub feedback_volume: u8,
    pub sound_theme: crate::feedback::SoundSet,
    pub history: Option<crate::history::History>,
    pub last_dictation: Arc<Mutex<Option<crate::dictation::paste_last::LastDictation>>>,
    pub indicator: Option<crate::rune_hud::HudSender>,
    pub mode_runtime: Arc<RwLock<crate::dictation::modes::ModeRuntime>>,
    pub transformations: Arc<crate::personal_commands::TransformationClient>,
    pub fallback_to_default_device: bool,
    /// Terminal paste: Ctrl+Shift+V instead of Ctrl+V.
    pub paste_with_shift: bool,
    /// Where the listener reports a model change that failed to load.
    pub swap_failures: Option<mpsc::Sender<crate::transcription::local_transcriber::SwapFailed>>,
    /// What the tray asks of the listener.
    pub commands: Option<mpsc::Receiver<ListenerCommand>>,
    /// The local API's `/dictations`: a client's dictation recorded beside
    /// the shortcut, one capture at a time.
    pub dictations: DictationQueue,
    pub remote_enabled: bool,
    pub remote_transcription: crate::app_settings::RemoteTranscriptionSettings,
    pub hotword_sources: crate::transcription::hotwords::HotwordSources,
}

/// A request from outside the keyboard hook, from the tray or a `hex`
/// command (`crate::control::host`), handled as its shortcut would be.
#[derive(Debug)]
pub enum ListenerCommand {
    /// `raw`: the dictation this starts skips processing.
    Dictation {
        action: CaptureAction,
        raw: bool,
    },
    PasteLast,
    /// `hex dictation stop --print`.
    StopAndPrint(PrintReply),
}

impl WindowsDictationConfig {
    /// The listener configuration `settings` describe, with fresh runtime
    /// state; a host swaps in the state it shares with the listener.
    pub fn from_settings(settings: &crate::app_settings::AppSettings) -> Self {
        Self {
            device: settings.microphone.clone(),
            hotkey: WindowsHotkey::from(&settings.dictation_hotkey),
            paste_last_hotkey: settings.paste_last_hotkey.as_ref().map(WindowsHotkey::from),
            raw_dictation_hotkey: settings
                .raw_dictation_hotkey
                .as_ref()
                .map(WindowsHotkey::from),
            terminal_paste_hotkey: settings
                .active_terminal_paste_hotkey()
                .map(WindowsHotkey::from),
            second_dictation_hotkey: settings
                .active_second_dictation_hotkey()
                .map(WindowsHotkey::from),
            model_switch_hotkey: settings
                .active_model_switch_hotkey()
                .map(WindowsHotkey::from),
            meeting_hotkey: settings.active_meeting_hotkey().map(WindowsHotkey::from),
            screen_recording_hotkey: if settings.screen_recording_on() {
                settings
                    .active_screenshot_record_hotkey()
                    .map(WindowsHotkey::from)
            } else {
                None
            },
            annotate_hotkey: settings
                .capture_on()
                .then(|| WindowsHotkey::from(&settings.capture.hotkey)),
            cancel_hotkey: settings.active_cancel_hotkey().map(WindowsHotkey::from),
            cancel_any_mode: settings.cancel_in_any_mode(),
            double_tap_lock: settings.double_tap_lock,
            double_tap_only: settings.double_tap_only,
            shortcut_mode: settings.shortcut_mode,
            share_dictation_shortcut: settings.share_dictation_shortcut,
            while_dictating: settings.recording_audio_behavior,
            release_microphone_while_idle: settings.release_microphone_while_idle,
            feedback_volume: if settings.sound_effects {
                (settings.sound_effect_volume.clamp(0.0, 1.0) * 100.0).round() as u8
            } else {
                0
            },
            sound_theme: settings.sound_theme,
            history: None,
            last_dictation: Arc::new(Mutex::new(None)),
            indicator: None,
            mode_runtime: Arc::new(RwLock::new(
                crate::dictation::modes::ModeRuntime::from_settings(settings),
            )),
            transformations: Arc::new(crate::personal_commands::TransformationClient::default()),
            fallback_to_default_device: true,
            paste_with_shift: settings.paste_with_shift,
            swap_failures: None,
            commands: None,
            dictations: DictationQueue::default(),
            remote_enabled: crate::app_settings::remote_transcription_enabled(settings),
            remote_transcription: settings.remote_transcription.clone(),
            hotword_sources: crate::transcription::hotwords::HotwordSources::from_settings(
                settings,
            ),
        }
    }
}

/// Runs hotkey dictation until `shutdown`. Settings from `updates` apply in
/// place while no dictation records, so changing one never stops listening.
pub fn run(
    event_path: &Path,
    selection: &TranscriptionSelection,
    config: WindowsDictationConfig,
    updates: mpsc::Receiver<Box<crate::app_settings::AppSettings>>,
    shutdown: &AtomicBool,
) -> Result<()> {
    // Labs › Free memory when idle: a launch stays parked until the first
    // dictation, as after an idle unload.
    let transcriber = if config.remote_enabled || crate::labs::unload_idle().is_some() {
        None
    } else {
        Some(LocalTranscriber::load(selection)?)
    };
    // The hook's shortcuts from the same settings, before its fields are
    // destructured below.
    let mut shortcuts = Shortcuts::from_config(&config);
    let WindowsDictationConfig {
        device,
        hotkey,
        while_dictating,
        release_microphone_while_idle,
        feedback_volume,
        sound_theme,
        history,
        last_dictation,
        indicator,
        mode_runtime,
        transformations,
        fallback_to_default_device,
        paste_with_shift,
        swap_failures,
        commands,
        dictations,
        remote_enabled,
        remote_transcription,
        hotword_sources,
        ..
    } = config;
    let mut remote_enabled = remote_enabled;
    let mut remote_transcription = remote_transcription;
    let mut hotword_sources = hotword_sources;
    // Read by the output worker at each paste, so a change applies in place.
    let paste_with_shift = Arc::new(AtomicBool::new(paste_with_shift));
    let _indicator_guard = IndicatorGuard(indicator.clone());
    let _woken = Woken::register();
    crate::feedback::set_enabled(feedback_volume > 0);
    crate::feedback::set_volume(f32::from(feedback_volume) / 100.0);
    crate::feedback::set_sound_set(sound_theme);
    if feedback_volume > 0
        && let Err(error) = crate::feedback::preload()
    {
        tracing::warn!(%error, "Windows recording feedback is unavailable");
    }
    let mut release_while_idle = release_microphone_while_idle;
    // Labs › Keep mic open after dictating: a finished capture's
    // microphone stays open for its window before release.
    let mut linger = MicrophoneLinger::default();
    let mut device = device;
    let mut input = create_input(
        device.as_deref(),
        fallback_to_default_device,
        release_while_idle,
    )?;
    let mut events = EventLog::create(event_path)?;
    // The local API transcribes host audio on this engine's model. It is
    // shared before the microphone primes, which waits for a microphone that
    // may never come, so `/streams` runs without one.
    let mut engine = match transcriber {
        Some(transcriber) => Arc::new(TranscriptionEngine::start(transcriber)?),
        None => Arc::new(TranscriptionEngine::start_parked(selection.clone())?),
    };
    engine.share();
    // With the microphone released the real sample rate is unknown until the
    // first open; this placeholder capture is replaced on Reopened.
    let mut capture = DictationCapture::new(if input.is_open() {
        input.sample_rate()
    } else {
        16_000
    });
    let mut captured_through = if release_while_idle {
        CaptureInstant::ZERO
    } else {
        prime_microphone(&mut input, &mut capture, shutdown)?
    };
    let mut audio_ready = !release_while_idle;
    let mut device_label = if input.is_open() {
        input.device_name().to_string()
    } else {
        device.clone().unwrap_or_else(|| "System default".into())
    };
    let mut phase = CapturePhase::default();
    let mut recording_ocr: Option<crate::dictation::ocr_capture::OcrCapture> = None;
    if shutdown.load(Ordering::Relaxed) {
        return Ok(());
    }
    let hotkey_label = hotkey.label();
    let mut toggle_mode = shortcuts.shortcut_mode == crate::dictation::ShortcutMode::Toggle;
    let latest = crate::dictation::cancel::LatestJob::default();
    let mut hotkey = shortcuts.start(InputActivity::default(), latest.clone())?;
    // A shortcut event the idle wait took, handled at the next turn.
    let mut held_event = None;
    let mut while_dictating = while_dictating;
    let mut audio_suppressor =
        crate::windows::audio_control::AudioSuppressor::start(while_dictating);
    let mut model = crate::transcription::local_transcriber::ModelSwap::new(selection);
    // The `capture` experiment: its host, the audio it copies from this
    // listener's microphone, and the capsule's commands.
    let timeline = crate::capture_host::ListenerTimeline::default();
    let environment = crate::capture_host::Environment;
    let mut capture_host =
        crate::capture_host::CaptureHost::start(Some(engine.clone()), &environment);
    let capture_controls = crate::capture_host::listen_for_controls();
    let cancel_history = history.clone();
    let (jobs, job_receiver) = mpsc::sync_channel::<OutputJob>(2);
    let (result_sender, results) = mpsc::channel();
    let worker_paste_with_shift = paste_with_shift.clone();
    let worker_activity = hotkey.activity.clone();
    let capture_modes = mode_runtime.clone();
    let worker = thread::Builder::new()
        .name("windows-dictation-output".into())
        .spawn(move || {
            let mut paster = WindowsPaster::new(worker_paste_with_shift, worker_activity);
            while let Ok(job) = job_receiver.recv() {
                let result = match job {
                    OutputJob::Dictation(job) => process_dictation_job(
                        *job,
                        &mut paster,
                        history.as_ref(),
                        &last_dictation,
                        &mode_runtime,
                        transformations.as_ref(),
                    ),
                    OutputJob::PasteLast => process_paste_last(&mut paster, &last_dictation),
                };
                if result_sender.send(result).is_err() {
                    break;
                }
            }
        })?;

    // The Console transcriber's worker: the output stage starts it, and the
    // listener stops it below before it joins that stage.
    let remote_worker = RemoteSlot::default();
    let mut pending = 0_usize;
    // The worker drains its queue in order, so a FIFO of ids pairs each
    // result with the HUD job it belongs to. Repaste jobs get ids too (to
    // keep the queue aligned) but are never announced to the HUD.
    let mut next_job_id = 0_u64;
    let mut job_ids = std::collections::VecDeque::new();
    // Start/Finish commands that arrived while finishing, kept in order for
    // the next unfinishing turn. A Cancel never waits here.
    let mut deferred = std::collections::VecDeque::new();
    // A local API client's dictation, and its transcripts as they finish.
    let mut service = ServiceDictations::default();
    // The client's dictation while it records, shown on the HUD; its marker
    // leaves it out of a meeting (Labs › Leave dictation out of meetings).
    let mut service_recording: Option<crate::audio::capture_marker::CaptureMarker> = None;
    let (service_results, service_finished) = mpsc::channel::<(u64, Result<String, String>)>();
    events.emit(&VoiceEvent::SessionStarted {
        timestamp_ms: now_ms(),
    })?;
    emit_state(&mut events, VoiceState::Listening, &device_label)?;
    // Labs › Clean up what I say v2: warm the ONNX model as Hex starts so the
    // first dictation finds it loaded.
    crate::dictation::cleanup::prepare();
    println!(
        "Hex is ready on {}. Hold {} to dictate, release to paste; Ctrl-C stops.",
        device_label, hotkey_label
    );

    // Labs › Keep mic open after dictating: the one release check the pass and
    // its event sites share, so a press handled in the same pass still sees a
    // closed microphone at once when the lab is off.
    macro_rules! release_microphone {
        () => {
            if release_while_idle
                && input.is_active()
                && linger.may_close(
                    Instant::now(),
                    phase.is_active() || service.is_active() || timeline.wants_audio(),
                )
            {
                input.close();
                audio_ready = false;
            }
        };
    }

    // The window in front when the loop last looked: switching windows ends
    // a paste continuation, as a context change does on macOS.
    let mut foreground_window = crate::windows::input::foreground_window();
    while !shutdown.load(Ordering::Relaxed) {
        let window = crate::windows::input::foreground_window();
        if window != foreground_window {
            foreground_window = window;
            hotkey.activity.invalidate();
        }
        if let Some(failed) = model.poll() {
            fail(&events, failed.error.clone())?;
            if let Some(swap_failures) = &swap_failures {
                let _ = swap_failures.send(failed);
            }
        }
        // Only the newest saved settings matter; they wait for a moment
        // without a recording.
        if phase.is_idle()
            && !service.is_active()
            && let Some(next) = updates.try_iter().last()
        {
            let next_config = WindowsDictationConfig::from_settings(&next);
            remote_enabled = next_config.remote_enabled;
            remote_transcription = next_config.remote_transcription.clone();
            hotword_sources = next_config.hotword_sources.clone();
            paste_with_shift.store(next_config.paste_with_shift, Ordering::Relaxed);
            let next_shortcuts = Shortcuts::from_config(&next_config);
            if next_shortcuts != shortcuts {
                // The old hook goes first; one keyboard hook runs at a time.
                // The activity survives the restart, so a pending
                // continuation still sees the same input session.
                let activity = hotkey.activity.clone();
                drop(hotkey);
                latest.clear_tails();
                held_event = None;
                shortcuts = next_shortcuts;
                hotkey = shortcuts.start(activity, latest.clone())?;
                toggle_mode = shortcuts.shortcut_mode == crate::dictation::ShortcutMode::Toggle;
            }
            if next_config.while_dictating != while_dictating {
                while_dictating = next_config.while_dictating;
                audio_suppressor =
                    crate::windows::audio_control::AudioSuppressor::start(while_dictating);
            }
            if next_config.device != device
                || next_config.release_microphone_while_idle != release_while_idle
            {
                drop(input);
                device = next_config.device;
                release_while_idle = next_config.release_microphone_while_idle;
                input = create_input(
                    device.as_deref(),
                    fallback_to_default_device,
                    release_while_idle,
                )?;
                capture = DictationCapture::new(if input.is_open() {
                    input.sample_rate()
                } else {
                    16_000
                });
                if !release_while_idle {
                    captured_through = prime_microphone(&mut input, &mut capture, shutdown)?;
                }
                audio_ready = !release_while_idle;
                device_label = if input.is_open() {
                    input.device_name().to_string()
                } else {
                    device.clone().unwrap_or_else(|| "System default".into())
                };
                emit_current_state(&mut events, phase.is_recording(), pending, &device_label)?;
            }
            // Console dictates on its own backend: the saved local pair
            // must not load here.
            if !remote_enabled {
                model.want(&next.transcription);
            }
        }
        // A GPU without room for two copies: the engine swaps in place.
        if phase.is_idle() && !service.is_active() && pending == 0 && !remote_enabled {
            model.start_reload(|selection| engine.reload(selection));
        }
        if phase.is_idle()
            && !service.is_active()
            && pending == 0
            && !remote_enabled
            && let Some(next) = model.take_ready()
        {
            let old = std::mem::replace(&mut engine, Arc::new(TranscriptionEngine::start(next)?));
            engine.share();
            crate::capture_host::use_engine(&engine);
            // A request on the local API or a capture still transcribing
            // holds the old engine a moment.
            if let Ok(old) = Arc::try_unwrap(old) {
                old.retire();
            }
        }
        crate::capture_host::CaptureHost::reconcile(
            &mut capture_host,
            Some(&engine),
            &environment,
            &timeline,
        );
        while let Ok(control) = capture_controls.try_recv() {
            let reply = match (&mut capture_host, control) {
                (Some(host), crate::capture_host::CaptureControl::Scrawl(action)) => {
                    host.control(action, &timeline)
                }
                (Some(host), crate::capture_host::CaptureControl::Command(command)) => {
                    host.command(command, &timeline)
                }
                (host, crate::capture_host::CaptureControl::Reply(action, answer)) => {
                    let _ = answer.send(match host {
                        Some(host) => host.control(action, &timeline),
                        None => crate::control::ControlReply::error(
                            "feature-off",
                            "Annotate is off; turn it on with `hex settings set capture.enabled on`",
                        ),
                    });
                    continue;
                }
                (None, _) => crate::control::ControlReply::error("feature-off", "captures are off"),
            };
            if let crate::control::ControlReply::Error { message, .. } = reply {
                tracing::warn!(message, "a capture command did nothing");
            }
        }
        // A capture copies this microphone: a released one opens for it, and
        // the one release check below closes it once nothing records.
        if release_while_idle && timeline.wants_audio() && !input.is_active() {
            input.request_open();
        }
        if let Ok(error) = hotkey.errors.try_recv() {
            return Err(eyre!("Windows hotkey monitor stopped: {error}"));
        }
        // A CLI cancel must not wait for the release tail or submission.
        if phase.is_finishing()
            && let Some(commands) = commands.as_ref()
        {
            while let Ok(command) = commands.try_recv() {
                match command {
                    ListenerCommand::Dictation {
                        action: CaptureAction::Cancel,
                        ..
                    } => {
                        let outcome = latest.cancel_submitted();
                        tracing::info!(?outcome, "dictation cancel");
                    }
                    other => deferred.push_back(other),
                }
            }
        }
        // A release keeps recording through its tail; shortcut events wait,
        // so a press inside the tail starts after this clip is submitted.
        if let Some(finish) = phase.finishing()
            && let Some(tail) = finish.release.tail(&capture, Instant::now())
        {
            let Some(Finishing {
                release,
                context,
                ocr,
                print,
                flavour,
                by_shortcut,
                stop_phrase,
                return_to,
                marker: _marker,
                remote,
            }) = phase.take_finishing()
            else {
                unreachable!("checked above");
            };
            let id = next_job_id + 1;
            let cancel = crate::dictation::cancel::JobCancel::default();
            let submitted = submit_capture(
                &mut capture,
                release.ended_at(),
                tail,
                &engine,
                &jobs,
                &mut events,
                &mut pending,
                print,
                flavour,
                by_shortcut,
                context,
                ocr,
                stop_phrase,
                return_to,
                remote,
                &remote_worker,
                id,
                cancel,
                &latest,
            )?;
            if submitted.digital_silence
                && reopen_silent_stream(
                    &mut input,
                    release_while_idle,
                    &mut linger,
                    crate::audio::linger::window(),
                )
            {
                // Recovery blocks audio until a reopened stream arrives, so a
                // press waits for it rather than start on the dead stream.
                timeline.restart();
                audio_ready = false;
            }
            let submitted = submitted.job;
            if submitted {
                next_job_id = id;
                job_ids.push_back(id);
            }
            if let Some(indicator) = &indicator {
                indicator.send(if submitted {
                    crate::rune_hud::HudEvent::Submitted {
                        job_id: next_job_id,
                    }
                } else {
                    crate::rune_hud::HudEvent::Discarded
                });
            }
            emit_current_state(&mut events, phase.is_recording(), pending, &device_label)?;
            // The capture's end releases the microphone here, as before, when
            // the lab is off.
            release_microphone!();
        }
        // `/dictations`: a client's dictation never ends a shortcut capture,
        // and only its owner (or its lapsed lease) ends it.
        let now = Instant::now();
        let mut service_ended = service.expire(now);
        for control in dictations.drain() {
            let busy = phase.is_active()
                || capture_host
                    .as_mut()
                    .is_some_and(|host| host.recording_since(&timeline).is_some());
            let effect = service.control(control, busy, now);
            // The client's start pins the backend it will finish on, from this
            // listener's settings, before any audio: the same choice a press
            // makes, without the attachment context a person at a window
            // would collect.
            if effect == Effect::Start {
                service.pin(RemoteCapture::start_for(
                    CaptureOrigin::Programmatic,
                    remote_enabled,
                    &remote_transcription,
                ));
            }
            match effect {
                Effect::None => {}
                Effect::Start if audio_ready && input.is_open() => {
                    service_recording = start_service_capture(
                        &mut capture,
                        &mut service,
                        &audio_suppressor,
                        indicator.as_ref(),
                        captured_through,
                        input.sample_rate(),
                    );
                    service_ended |= !service.is_active();
                }
                // Recording starts at the released microphone's first chunk.
                // A failed stream keeps its backoff, but the client's start
                // asks for the microphone now.
                Effect::Start => {
                    input.retry_now();
                    if !input.is_active() {
                        input.request_open();
                    }
                }
                Effect::Finish(id) => {
                    finish::finish_service(
                        &mut capture,
                        id,
                        captured_through,
                        &engine,
                        &mut service,
                        &remote_worker,
                        &service_results,
                    );
                    service_ended = true;
                }
                Effect::Cancel => service_ended = true,
            }
        }
        if service_ended && !service.is_active() {
            end_service_capture(
                &mut capture,
                &audio_suppressor,
                indicator.as_ref(),
                &mut service_recording,
            );
            // A client's dictation ended here before too.
            release_microphone!();
        }
        for (id, result) in service_finished.try_iter() {
            service.complete(id, result);
        }
        // A tray or `hex` command acts as its shortcut would, at once; a
        // printing stop's reply rides with the capture it finishes.
        let mut print = None;
        while !phase.is_finishing()
            && let Some((action, occurred_at, deliberate, flavour)) = next_action(
                &hotkey,
                &mut held_event,
                commands.as_ref(),
                &mut deferred,
                phase.is_dictating(),
                captured_through,
                &mut print,
                &latest,
            )
        {
            // Labs › Stop phrase: only the finish its words ended keeps them;
            // any other action leaves them for that finish.
            let finish_phrase = if matches!(action, HotkeyAction::Finish) {
                hotkey.take_stop_phrase()
            } else {
                None
            };
            match action {
                // A client's dictation records: the shortcut and `hex
                // dictation` neither start nor end anything.
                HotkeyAction::Start | HotkeyAction::Cancel if service.is_active() => {}
                HotkeyAction::Finish if service.is_active() => latest.end_finish(),
                // An Annotate capture never takes the shortcut: it dictates
                // as usual while the capture records.
                // One key: a tap starts and stops; held while recording, it
                // draws until it comes up.
                HotkeyAction::Capture => {
                    if let Some(host) = &mut capture_host {
                        host.annotate_down(&timeline);
                    }
                }
                HotkeyAction::CaptureUp => {
                    if let Some(host) = &mut capture_host {
                        host.annotate_up(&timeline);
                    }
                }
                // A press while the microphone cannot capture yet (a stream
                // that stopped delivering, or one still opening) is kept and
                // starts at the first fresh chunk, as the released
                // microphone's does. A failed stream keeps its backoff, but
                // the press asks for the microphone now.
                HotkeyAction::Start if phase.is_idle() => {
                    // A new user start replaces the previous unfinished dictation
                    // while Labs › Replace and recover dictations is on.
                    latest.replace();
                    // The window in front now, where a paste returns if the
                    // desktop or a taskbar is in front when it is sent.
                    let return_to = crate::windows::paste::CaptureWindow::read();
                    // Labs › Clean up what I say v2: load the ONNX model behind
                    // the person talking when the lab is on.
                    crate::dictation::cleanup::prepare();
                    if deliberate {
                        hotkey.command_capture(Some(flavour));
                    }
                    let remote = if remote_enabled && remote_transcription.include_hotwords {
                        let context = crate::windows::context::hotword_context();
                        crate::transcription::remote::RemoteCapture::start_hotkey_with_context(
                            remote_enabled,
                            &remote_transcription,
                            &hotword_sources,
                            &context,
                        )
                    } else {
                        crate::transcription::remote::RemoteCapture::start_selected(
                            remote_enabled,
                            &remote_transcription,
                        )
                    };
                    recording_ocr = remote.is_none().then(|| {
                        crate::dictation::ocr_capture::OcrCapture::start_for_capture(false)
                    });
                    if audio_ready && !input.is_recovering() && !input.is_stalled() {
                        capture.start_hotkey_at(
                            occurred_at,
                            crate::dictation::hotkey_pre_roll(while_dictating),
                        );
                        // A toggle press or a `hex` command is deliberate, so
                        // it streams at once.
                        let feedback_started = toggle_mode || deliberate;
                        if feedback_started {
                            audio_suppressor.suppress();
                        }
                        // The tone confirms the press at once; a short tap or a
                        // chord meant for another application retracts it.
                        crate::feedback::play_provisional_start();
                        phase.begin_recording(
                            flavour,
                            !deliberate,
                            return_to,
                            feedback_started,
                            true,
                            remote,
                        );
                    } else {
                        // The microphone is not delivering yet; recording
                        // begins at the first fresh chunk. A failed stream
                        // keeps its backoff, but the press asks for it now.
                        if input.is_recovering() || input.is_stalled() {
                            input.retry_now();
                        }
                        phase.begin_pending(flavour, !deliberate, return_to, remote);
                        input.request_open();
                        crate::feedback::prepare();
                    }
                    if let Some(indicator) = &indicator {
                        indicator.send(crate::rune_hud::HudEvent::Started);
                    }
                    events.dictation(DictationPhase::Started, "")?;
                    emit_state(&mut events, VoiceState::Dictating, &device_label)?;
                }
                HotkeyAction::Finish | HotkeyAction::Cancel if phase.is_pending() => {
                    if deliberate {
                        hotkey.command_capture(None);
                    }
                    // Released before the opening microphone produced audio:
                    // nothing was captured, so treat it as a discard.
                    phase.take_pending();
                    recording_ocr = None;
                    if matches!(action, HotkeyAction::Finish) {
                        latest.end_finish();
                    }
                    audio_suppressor.restore();
                    release_microphone!();
                    if let Some(print) = print.take() {
                        print.send(PrintedTranscript::NoSpeech);
                    }
                    let cancelled = matches!(action, HotkeyAction::Cancel);
                    events.dictation(
                        if cancelled {
                            DictationPhase::Cancelled
                        } else {
                            DictationPhase::Discarded
                        },
                        "",
                    )?;
                    if let Some(indicator) = &indicator {
                        indicator.send(if cancelled {
                            crate::rune_hud::HudEvent::Cancelled
                        } else {
                            crate::rune_hud::HudEvent::Discarded
                        });
                    }
                    emit_current_state(&mut events, phase.is_recording(), pending, &device_label)?;
                }
                HotkeyAction::Finish if phase.is_recording() => {
                    let Some(mut active) = phase.take_recording() else {
                        unreachable!("checked above");
                    };
                    if deliberate {
                        hotkey.command_capture(None);
                    }
                    audio_suppressor.restore();
                    if !active.feedback_started && capture.become_intentional(occurred_at) {
                        if !active.start_tone_played {
                            crate::feedback::play(crate::feedback::Tone::DictationStart);
                        }
                        active.feedback_started = true;
                    }
                    if active.feedback_started {
                        crate::feedback::play(crate::feedback::Tone::DictationStop);
                    } else {
                        crate::feedback::retract_start();
                    }
                    // The clip keeps its tail and drops anything captured
                    // after it, so the live stream must hear no further; the
                    // engine refuses a stream fed well past the clip.
                    capture.limit_stream_to(occurred_at, POST_RELEASE_TAIL);
                    phase.enter_finishing(Finishing {
                        flavour: active.flavour,
                        by_shortcut: active.by_shortcut,
                        print: print.take(),
                        ocr: recording_ocr.take().unwrap_or_default(),
                        // Labs › Stop phrase: the phrase's own finish carries
                        // its words, which the job removes.
                        stop_phrase: finish_phrase,
                        return_to: active.return_to,
                        marker: active.marker,
                        context: if capture.would_transcribe(occurred_at) {
                            crate::windows::context::begin_capture(
                                !active.flavour.raw()
                                    && capture_modes
                                        .read()
                                        .unwrap_or_else(|error| error.into_inner())
                                        .reads_page(),
                            )
                        } else {
                            Default::default()
                        },
                        release: ReleaseWait::new(&capture, occurred_at),
                        remote: active.remote,
                    });
                }
                HotkeyAction::Cancel if phase.is_idle() => {
                    let outcome = latest.cancel_submitted();
                    tracing::info!(?outcome, "dictation cancel");
                }
                HotkeyAction::Cancel if phase.is_recording() => {
                    let Some(active) = phase.take_recording() else {
                        unreachable!("checked above");
                    };
                    if deliberate {
                        hotkey.command_capture(None);
                    }
                    if crate::labs::dictation_recovery() {
                        crate::windows::dictation::output::record_recording_cancel(
                            cancel_history.as_ref(),
                            active.flavour,
                            active.remote.as_ref(),
                            capture.cancel_recording(occurred_at),
                        );
                    }
                    audio_suppressor.restore();
                    crate::feedback::retract_start();
                    if active.feedback_started {
                        crate::feedback::play(crate::feedback::Tone::Cancel);
                    }
                    capture.cancel();
                    recording_ocr = None;
                    if let Some(indicator) = &indicator {
                        indicator.send(crate::rune_hud::HudEvent::Cancelled);
                    }
                    events.dictation(DictationPhase::Cancelled, "")?;
                    emit_current_state(&mut events, phase.is_recording(), pending, &device_label)?;
                    release_microphone!();
                }
                // Labs › Model switch shortcut: ask the host that owns model
                // preparation to swap, installed only. A capture or a client's
                // dictation keeps the model it started with.
                HotkeyAction::ModelSwitch if phase.is_idle() && !service.is_active() => {
                    crate::transcription::other_model::request();
                }
                HotkeyAction::Meeting => {
                    crate::meeting::toggle_from_shortcut();
                }
                HotkeyAction::ScreenRecording => {
                    if crate::app_settings::screen_recording_on() {
                        let _ = crate::capture_host::toggle_screen_recording();
                    }
                }
                HotkeyAction::Finish => latest.end_finish(),
                HotkeyAction::PasteLast if phase.is_idle() => {
                    submit_paste_last(
                        &jobs,
                        &mut events,
                        &mut pending,
                        &mut next_job_id,
                        &mut job_ids,
                    )?;
                    emit_state(&mut events, VoiceState::Transcribing, &device_label)?;
                }
                _ => {}
            }
            if let Some(print) = print.take() {
                print.send(PrintedTranscript::NotRecording);
            }
        }
        while let Ok(result) = results.try_recv() {
            pending = pending.saturating_sub(1);
            let job_id = job_ids.pop_front();
            if let Some(id) = result.job_id {
                latest.clear(id);
            }
            if result.cancelled {
                tracing::info!(
                    audio_ms = result.audio_ms,
                    recording = result.recording.is_some(),
                    target = ?result.target,
                    "cancelled Windows dictation job"
                );
                if let (Some(indicator), Some(job_id)) = (&indicator, job_id) {
                    indicator.send(crate::rune_hud::HudEvent::JobCancelled { job_id });
                }
                events.dictation(DictationPhase::Cancelled, "")?;
                emit_current_state(&mut events, phase.is_recording(), pending, &device_label)?;
                continue;
            }
            let nothing = result.result.is_ok() && result.text.as_deref() == Some("");
            if let (Some(indicator), Some(job_id)) = (&indicator, job_id) {
                // Repaste ids were never announced; a failed Paste last gets no notice.
                let failure = (result.kind != OutputKind::Repaste)
                    .then(|| result.result.as_ref().err().cloned())
                    .flatten();
                indicator.send(if nothing {
                    crate::rune_hud::HudEvent::JobCancelled { job_id }
                } else if let Some(message) = failure {
                    crate::rune_hud::HudEvent::JobFailed {
                        job_id,
                        message: Some(message),
                    }
                } else {
                    crate::rune_hud::HudEvent::JobCompleted { job_id }
                });
            }
            match result.result {
                // A capture that heard only Labs › Stop phrase's words ends
                // as any silent one, not as a voice prompt that asked nothing.
                Ok(()) if nothing && result.stop_phrase_only => {
                    events.dictation(DictationPhase::Discarded, "")?;
                }
                Ok(()) if nothing => events.discarded_voice_prompt()?,
                Ok(()) => {
                    let text = result.text.unwrap_or_default();
                    if !matches!(result.kind, OutputKind::Repaste) {
                        crate::feedback::play(crate::feedback::Tone::DictationDone);
                    }
                    match result.kind {
                        OutputKind::Printed => {
                            events.dictation(DictationPhase::Printed, text)?;
                        }
                        OutputKind::Dictation => {
                            events.emit(&VoiceEvent::Transcript {
                                timestamp_ms: now_ms(),
                                phase: TranscriptPhase::Completed,
                                latency_ms: result.latency_ms,
                                text: text.clone(),
                            })?;
                            events.dictation(
                                if result.copied {
                                    // Nothing in front took the chord: the
                                    // words are on the clipboard instead.
                                    DictationPhase::Copied
                                } else {
                                    DictationPhase::Pasted
                                },
                                text,
                            )?;
                        }
                        OutputKind::Repaste if result.copied => {
                            events.dictation(DictationPhase::Copied, text)?;
                        }
                        OutputKind::Repaste => {
                            events.dictation(DictationPhase::Repasted, text)?;
                        }
                    }
                }
                Err(error) => fail(&events, error)?,
            }
            emit_current_state(&mut events, phase.is_recording(), pending, &device_label)?;
        }

        // The released microphone closes once nothing records, no client
        // dictates, no release tail runs, no capture copies it, and Labs ›
        // Keep mic open after dictating's window has passed. This also
        // releases one a stream interruption left open, which the old
        // latch-based sites never did.
        release_microphone!();

        dictations.answer_status(service.snapshot(
            phase.is_active(),
            pending,
            input.is_recovering(),
        ));
        let idle =
            phase.is_idle() && !service.is_active() && pending == 0 && !timeline.wants_audio();
        // A released microphone delivers nothing: wait for the next shortcut
        // event, which is taken at once, instead of sleeping 5 ms at a time.
        if idle && !input.is_active() {
            // Shortcut events and commands unpark the loop ([`wake`]).
            held_event = hotkey.events.try_recv().ok();
            if held_event.is_none() {
                thread::park_timeout(IDLE_RELEASED_WAIT);
                held_event = hotkey.events.try_recv().ok();
            }
            continue;
        }
        // Only an opening or recovering microphone is polled.
        let streaming = audio_ready && input.is_open();
        match input.recv_timeout(
            if streaming {
                STREAM_WAIT
            } else {
                UPDATE_INTERVAL
            },
            crate::audio::capture_idle(
                phase.is_recording() || service_recording.is_some() || timeline.wants_audio(),
                phase.is_pending() || service.is_starting(),
                phase.is_finishing(),
            ),
        ) {
            RecoveringAudioInputEvent::Chunk {
                samples,
                captured_through: chunk_captured_through,
            } => {
                captured_through = chunk_captured_through;
                crate::audio::input_level::record(&samples);
                timeline.feed(&samples, input.sample_rate(), captured_through);
                let first_chunk = !audio_ready;
                if first_chunk {
                    // A reopened or newly opened stream keeps its own timeline.
                    capture = DictationCapture::new(input.sample_rate());
                    audio_ready = true;
                    device_label = input.device_name().to_string();
                }
                capture.ingest_with_pending(&samples, captured_through, None);
                // A press that could not start when it was taken begins at
                // the first chunk that can capture, whether the stream just
                // opened or is one the press distrusted (a stalled stream the
                // loop had not read yet). The chunk anchors it with no
                // pre-roll: audio from before it may be from another stream.
                if let Some(feedback_started) = phase.promote_pending(toggle_mode) {
                    capture.start_hotkey_at(chunk_captured_through, Duration::ZERO);
                    // The released microphone is ready only now.
                    if feedback_started {
                        crate::feedback::play(crate::feedback::Tone::DictationStart);
                        audio_suppressor.suppress();
                    }
                    emit_state(&mut events, VoiceState::Dictating, &device_label)?;
                    continue;
                }
                if first_chunk {
                    if service.is_starting() {
                        // A client's dictation waited for the released
                        // microphone: it records from here.
                        service_recording = start_service_capture(
                            &mut capture,
                            &mut service,
                            &audio_suppressor,
                            indicator.as_ref(),
                            chunk_captured_through,
                            input.sample_rate(),
                        );
                        // A start that gave up releases the microphone here,
                        // as before, when the lab is off.
                        release_microphone!();
                    }
                    emit_current_state(&mut events, phase.is_recording(), pending, &device_label)?;
                    continue;
                }
                if service_recording.is_some() {
                    if let Some(indicator) = &indicator {
                        indicator.meter(&samples);
                    }
                    service.audio(&samples, Instant::now());
                    // A client's dictation counts at once, so a local one
                    // streams at once; a Console-pinned one is whole-clip.
                    finish::stream_service_locally(&mut capture, &engine, &mut service);
                }
                if let Some(active) = phase.recording_mut() {
                    if let Some(indicator) = &indicator {
                        indicator.meter(&samples);
                    }
                    if capture.become_intentional(captured_through) && !active.feedback_started {
                        if !active.start_tone_played {
                            crate::feedback::play(crate::feedback::Tone::DictationStart);
                        }
                        active.feedback_started = true;
                        // Ordinary shortcut chords and short taps never mute,
                        // lower, or pause audio, or prevent sleep.
                        audio_suppressor.suppress();
                    }
                    // Short taps and shortcut chords never reach the model;
                    // the stream starts with the backlog once the hold counts.
                    if active.feedback_started && active.remote.is_none() {
                        capture.begin_stream(&engine);
                    }
                    if let Some(partial) = capture.report_live_text()
                        && crate::labs::stop_phrase()
                    {
                        // Labs › Stop phrase: a phrase the model committed, or
                        // words read twice in a row, end a hands-free capture
                        // as its shortcut's press would.
                        let phrase = crate::labs::stop_phrase_text();
                        if active
                            .stop_phrase
                            .observe(&partial.stable, &partial.tentative, &phrase)
                        {
                            hotkey.finish_hands_free(phrase);
                        }
                    }
                    if capture.take_limit_reached() {
                        hotkey.finish_at_limit();
                    }
                }
            }
            RecoveringAudioInputEvent::Timeout => {}
            RecoveringAudioInputEvent::Interrupted => {
                timeline.restart();
                // A release still in its tail finishes with the audio it has.
                if let Some(finish) = phase.finishing_mut() {
                    finish.release.stop_waiting();
                }
                // A press that was already waiting meets a stream that still
                // delivered nothing: the microphone is not coming back for
                // it, so it is discarded and reported as lost.
                let discard_pending = !audio_ready && phase.take_pending();
                audio_ready = false;
                // An idle, tail-only, or annotate-only interruption is the
                // stream's own recovery and writes no failed dictation; a
                // capture or a press the stream took does.
                let mut lost = false;
                // A shortcut recording that lost everything it heard.
                let mut recording_lost = false;
                if service.is_active() {
                    end_service_capture(
                        &mut capture,
                        &audio_suppressor,
                        indicator.as_ref(),
                        &mut service_recording,
                    );
                    service.lost(MICROPHONE_LOST);
                    lost = true;
                } else if phase.is_recording() {
                    if capture.tentative_start().is_some() {
                        // A capture that has not passed the hold threshold
                        // would be discarded as a short tap anyway: reopen for
                        // the same press.
                        capture.cancel();
                        phase.rearm_recording();
                        audio_suppressor.restore();
                        crate::feedback::retract_start();
                    } else {
                        audio_suppressor.restore();
                        crate::feedback::retract_start();
                        let Some(active) = phase.take_recording() else {
                            unreachable!("checked above");
                        };
                        hotkey.command_capture(None);
                        // The audio heard before the loss is kept (#3629):
                        // transcribed, kept in History, and copied instead of
                        // pasted. Only a capture with nothing worth keeping
                        // fails.
                        recording_ocr = None;
                        if active.remote.is_some() {
                            // Console never falls back to a local salvage when
                            // the microphone is lost; the capture fails.
                            capture.cancel();
                            recording_lost = true;
                        } else {
                            let reads_page = capture_modes
                                .read()
                                .unwrap_or_else(|error| error.into_inner())
                                .reads_page();
                            let id = next_job_id + 1;
                            let cancel = crate::dictation::cancel::JobCancel::default();
                            match salvage_capture(
                                &mut capture,
                                captured_through,
                                &engine,
                                &jobs,
                                &mut events,
                                &mut pending,
                                active.flavour,
                                active.by_shortcut,
                                reads_page,
                                active.return_to,
                                id,
                                cancel,
                                &latest,
                            )? {
                                Salvaged::Job => {
                                    next_job_id = id;
                                    job_ids.push_back(id);
                                    if let Some(indicator) = &indicator {
                                        indicator.send(crate::rune_hud::HudEvent::Submitted {
                                            job_id: next_job_id,
                                        });
                                    }
                                }
                                Salvaged::Rejected => {
                                    if let Some(indicator) = &indicator {
                                        indicator.send(crate::rune_hud::HudEvent::Failed {
                                            message: Some("dictation queue is full".into()),
                                        });
                                    }
                                }
                                Salvaged::Nothing => {
                                    capture.cancel();
                                    recording_lost = true;
                                }
                            }
                        }
                    }
                }
                if discard_pending {
                    hotkey.command_capture(None);
                    events.dictation(DictationPhase::Discarded, "")?;
                    if let Some(indicator) = &indicator {
                        indicator.send(crate::rune_hud::HudEvent::Discarded);
                    }
                    // The reopened stream never delivered, so the press
                    // never started: report it as lost, not as a quiet
                    // discard.
                    lost = true;
                }
                if phase.is_pending() {
                    // The held press asks for the microphone now, as a press
                    // during any recovery does.
                    input.retry_now();
                }
                let error = "microphone stream interrupted; reopening";
                if recording_lost {
                    // A recording's loss is heard and seen, never a quiet
                    // cancel.
                    fail(&events, error)?;
                    if let Some(indicator) = &indicator {
                        indicator.send(crate::rune_hud::HudEvent::Failed {
                            message: Some(error.into()),
                        });
                    }
                } else if lost {
                    events.dictation(DictationPhase::Failed(error.into()), "")?;
                }
                emit_current_state(&mut events, phase.is_dictating(), pending, &device_label)?;
            }
            RecoveringAudioInputEvent::Reopened => {
                timeline.restart();
                capture = DictationCapture::new(input.sample_rate());
                audio_ready = false;
                device_label = input.device_name().to_string();
                // A press waiting for the reopen is still dictating.
                emit_current_state(&mut events, phase.is_dictating(), pending, &device_label)?;
            }
            RecoveringAudioInputEvent::OpenFailed(error) => {
                if !release_while_idle {
                    return Err(eyre!("could not reopen microphone: {error}"));
                }
                // On-demand open failed (device busy or unplugged): report
                // and stay released rather than killing the listener.
                if phase.take_pending() {
                    hotkey.command_capture(None);
                }
                if service.is_active() {
                    end_service_capture(
                        &mut capture,
                        &audio_suppressor,
                        indicator.as_ref(),
                        &mut service_recording,
                    );
                    service.lost(MICROPHONE_LOST);
                }
                audio_suppressor.restore();
                let error = format!("could not open microphone: {error}");
                tracing::warn!(error = %error, "the microphone would not open");
                fail(&events, error.clone())?;
                if let Some(indicator) = &indicator {
                    indicator.send(crate::rune_hud::HudEvent::Failed {
                        message: Some(error),
                    });
                }
                emit_current_state(&mut events, phase.is_recording(), pending, &device_label)?;
            }
        }
    }

    if phase.is_recording() || phase.is_finishing() {
        capture.cancel();
        events.dictation(DictationPhase::Cancelled, "")?;
    }
    if let Some(mut host) = capture_host.take() {
        host.shutdown(&timeline);
    }
    emit_state(&mut events, VoiceState::Stopping, &device_label)?;
    drop(hotkey);
    drop(input);
    drop(jobs);
    // A Console request the output stage still waits on fails at once, so
    // stopping it first keeps the join below off a network call.
    remote_worker.stop();
    if worker.join().is_err() {
        return Err(eyre!("Windows dictation worker panicked"));
    }
    drop(engine);
    events.flush()?;
    println!("Stopped.");
    Ok(())
}

fn prime_microphone(
    input: &mut RecoveringAudioInput,
    capture: &mut DictationCapture,
    shutdown: &AtomicBool,
) -> Result<CaptureInstant> {
    while !shutdown.load(Ordering::Relaxed) {
        match input.recv_timeout(Duration::from_millis(100), true) {
            RecoveringAudioInputEvent::Chunk {
                samples,
                captured_through,
            } => {
                capture.ingest_with_pending(&samples, captured_through, None);
                return Ok(captured_through);
            }
            RecoveringAudioInputEvent::Timeout | RecoveringAudioInputEvent::Interrupted => {}
            RecoveringAudioInputEvent::Reopened => {
                *capture = DictationCapture::new(input.sample_rate());
            }
            RecoveringAudioInputEvent::OpenFailed(error) => {
                return Err(eyre!("could not reopen microphone: {error}"));
            }
        }
    }
    Ok(CaptureInstant::ZERO)
}

fn create_input(
    device: Option<&str>,
    fallback_to_default_device: bool,
    release_while_idle: bool,
) -> Result<RecoveringAudioInput> {
    let build = if release_while_idle {
        RecoveringAudioInput::closed
    } else {
        RecoveringAudioInput::open
    };
    if fallback_to_default_device {
        return Ok(build(None, 0, device));
    }
    let exact_name = device.map(resolve_device_name).transpose()?;
    Ok(build(exact_name.as_deref(), 0, None))
}

fn resolve_device_name(query: &str) -> Result<String> {
    let query_lower = query.to_lowercase();
    crate::audio::input_device_names()?
        .into_iter()
        .find(|name| name.to_lowercase().contains(&query_lower))
        .ok_or_else(|| eyre!("microphone is unavailable: {query}"))
}

/// Queues a repaste of the last dictation. Its job id keeps the result
/// queue aligned and is never announced to the HUD.
fn emit_current_state(
    events: &mut EventLog,
    recording: bool,
    pending: usize,
    device: &str,
) -> Result<()> {
    let state = if recording {
        VoiceState::Dictating
    } else if pending > 0 {
        VoiceState::Transcribing
    } else {
        VoiceState::Listening
    };
    emit_state(events, state, device)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::engine::Command;

    /// A client's dictation follows the backend it pinned: a Console capture
    /// opens no local stream and hands its pin to exactly one finish, while a
    /// local one keeps the existing stream and engine route. The stream gate
    /// is the local-model leak the pin must prevent.
    #[test]
    fn a_client_dictation_streams_and_finishes_on_the_backend_it_pinned() {
        let settings = crate::app_settings::RemoteTranscriptionSettings::default();

        let started = CaptureInstant::ZERO;
        let capture = || {
            let mut capture = DictationCapture::new(16_000);
            capture.start_programmatic_at(started);
            capture.ingest(&[0.1; 3_200], started + Duration::from_millis(200));
            capture
        };
        let client = |owner: &mut ServiceDictations, token: &str| {
            let (levels, _) = mpsc::sync_channel(1);
            let (reply, _start) = mpsc::sync_channel(1);
            assert_eq!(
                owner.control(
                    crate::dictation::service::DictationControl::Start {
                        source: "test".into(),
                        owner_token: token.into(),
                        levels,
                        partials: None,
                        reply,
                    },
                    false,
                    Instant::now(),
                ),
                Effect::Start
            );
            assert!(owner.started(16_000));
        };
        let finish = |owner: &mut ServiceDictations, token: &str| {
            let (reply, _finish) = mpsc::sync_channel(1);
            assert_eq!(
                owner.control(
                    crate::dictation::service::DictationControl::Finish {
                        id: 1,
                        owner_token: token.into(),
                        reply,
                    },
                    false,
                    Instant::now(),
                ),
                Effect::Finish(1)
            );
        };

        // Console: no local Begin, and the pin reaches one finish.
        let (engine, commands) = TranscriptionEngine::for_test();
        let mut owner = ServiceDictations::default();
        client(&mut owner, "hex_console");
        owner.pin(RemoteCapture::start_for(
            CaptureOrigin::Programmatic,
            true,
            &settings,
        ));
        assert!(owner.console_pinned());
        let mut console = capture();
        finish::stream_service_locally(&mut console, &engine, &mut owner);
        assert!(
            commands.try_recv().is_err(),
            "a Console-pinned client dictation opened the local stream"
        );
        finish(&mut owner, "hex_console");
        assert!(owner.take_finish_remote(1).is_some());
        assert!(owner.take_finish_remote(1).is_none());

        // Local: the same gate and start keep the local stream, and the finish
        // takes no Console pin.
        let mut owner = ServiceDictations::default();
        client(&mut owner, "hex_local");
        owner.pin(RemoteCapture::start_for(
            CaptureOrigin::Programmatic,
            false,
            &settings,
        ));
        assert!(!owner.console_pinned());
        let mut local = capture();
        finish::stream_service_locally(&mut local, &engine, &mut owner);
        assert!(matches!(commands.try_recv(), Ok(Command::Begin { .. })));
        finish(&mut owner, "hex_local");
        assert!(owner.take_finish_remote(1).is_none());
    }
}
