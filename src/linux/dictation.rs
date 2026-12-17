use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use color_eyre::Result;
use color_eyre::eyre::eyre;

use crate::app_settings::AppSettings;
use crate::audio::linger::MicrophoneLinger;
use crate::audio::silent_stream::reopen_silent_stream;
use crate::audio::{CaptureInstant, RecoveringAudioInputEvent};
use crate::control::{PrintReply, PrintedTranscript};
use crate::desktop::events::{
    DictationPhase, EventLog, TranscriptPhase, VoiceEvent, VoiceState, now_ms,
};
#[cfg(test)]
use crate::desktop::host::DesktopShortcuts;
use crate::dictation::cancel::{JobCancel, LatestJob};
use crate::dictation::paste_last::LastDictation;
use crate::dictation::service::{DictationQueue, Effect, MICROPHONE_LOST, ServiceDictations};
use crate::dictation::{DictationCapture, Finish};
use crate::feedback::{self, Tone};
use crate::linux::input::{
    CommandQueue, HotkeyEvent, HotkeyOptions, HotkeyStatus, LinuxHotkey, LinuxHotkeyMonitor,
};
use crate::linux::paste::LinuxPaster;
use crate::linux::rune_hud::LinuxIndicator;
use crate::transcription::engine::{PendingTranscript, TranscriptionEngine};
use crate::transcription::local_transcriber::LocalTranscriber;
use crate::transcription::remote::{CaptureOrigin, RemoteCapture};

const UPDATE_INTERVAL: Duration = Duration::from_millis(20);

mod finish;
mod gap;
mod output;
mod shortcuts;
mod typing;

#[cfg(test)]
use super::dictation_helpers::begin_finishing;
pub(crate) use super::dictation_helpers::initialize_feedback;
use super::dictation_helpers::{
    Finishing, OutputWorker, PendingRelease, active_state, emit_state, enter_finishing, fail,
    microphone_input, readiness_message, reconcile_idle_microphone, released_label, start_capture,
    start_service_capture, start_service_capture_after_burst, stream_when_due, stream_when_local,
};
use finish::{Salvaged, salvage_capture, submit_capture};
use gap::{ChunkStep, StreamClock, chunk_step};
pub(crate) use output::DictationOutput;
use output::{OutputKind, OutputResult};
use shortcuts::{reregister, shortcuts};
use typing::CaptureTyping;

struct Job {
    /// The listener's output sequence, used by [`LatestJob`].
    id: u64,
    /// Its cancel-versus-delivery decision.
    cancel: JobCancel,
    /// The manual Retry target pinned at the start; None for Service.
    retry: Option<crate::history::HistoryRetry>,
    transcript: JobTranscript,
    context: crate::linux::context::PendingContext,
    audio_ms: u64,
    /// The language the model was asked for at submission.
    language: String,
    /// The clip, kept for History while Labs › Keep recordings is on.
    recording: Option<crate::history::Recording>,
    /// `hex dictation stop --print`: the text goes here, never pasted.
    print: Option<PrintReply>,
    /// The shortcut that started this capture: dictation, Dictate without
    /// processing, or Labs › Terminal paste.
    flavour: crate::dictation::DictationFlavour,
    /// Labs › Live typing: the capture's input-method session, so its final
    /// text is committed instead of pasted. Dropping an unfinished job
    /// cancels it.
    typing: Option<crate::linux::live_typing::Session>,
    /// A physical dictation shortcut, not a control or API request.
    by_shortcut: bool,
    /// Labs › Stop phrase: the words its capture ended with, read when the
    /// phrase was heard and removed from the transcript before processing.
    stop_phrase: Option<String>,
    /// The microphone stopped mid-dictation: the audio heard before the loss
    /// is copied, never pasted, since whatever stopped it may have taken
    /// focus (#3939).
    salvaged: bool,
}

/// A Console capture becomes a request only in the output worker, so
/// attachments and the remote queue never hold the hotkey thread.
enum JobTranscript {
    Local(PendingTranscript),
    Remote {
        capture: Box<crate::transcription::remote::RemoteCapture>,
        samples: Vec<f32>,
    },
}

enum OutputJob {
    Dictation(Box<Job>),
    /// Pastes the newest completed dictation again.
    PasteLast,
    /// Runs the focused field's text through its Output steps and replaces
    /// it (Labs › Transform typed text).
    TypedText,
}

/// What the host hands a running listener. Settings apply in place while no
/// dictation records, so changing one never stops listening.
pub(crate) enum ListenerUpdate {
    Settings(Box<AppSettings>),
    /// A model switch failed; show it beside the HUD (Labs › Failure notices).
    Notice(String),
    /// A model the host prepared, swapped in once no transcription is pending.
    Transcriber {
        selection: crate::transcription::models::TranscriptionSelection,
        transcriber: Box<LocalTranscriber>,
    },
    /// True while the window records a shortcut: global matching stops.
    SuspendShortcuts(bool),
}

/// Runs hotkey dictation until `shutdown`. A prepared transcriber skips the
/// model load; otherwise the supplied transcription selection is loaded here,
/// or parked until the first dictation with Labs › Free memory when idle.
/// `updates` change settings, the model, and shortcut registration in place.
/// `dictations` records a local API client's dictation beside the shortcut:
/// one capture at a time, and neither ends the other.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    event_path: &Path,
    device: Option<&str>,
    shutdown: &AtomicBool,
    settings: &AppSettings,
    output_settings: DictationOutput,
    transcriber: Option<LocalTranscriber>,
    hotkey_status: HotkeyStatus,
    commands: CommandQueue,
    dictations: DictationQueue,
    updates: mpsc::Receiver<ListenerUpdate>,
) -> Result<()> {
    let mut settings = settings.clone();
    // Labs › Free memory when idle: a launch with no model Settings prepared
    // for this listener starts parked, as after an idle unload, until the
    // first dictation. A prepared model starts loaded; the idle timer unloads
    // it.
    let remote_at_launch = crate::app_settings::remote_transcription_enabled(&settings);
    let transcriber = match transcriber {
        _ if remote_at_launch => None,
        Some(transcriber) => Some(transcriber),
        None if crate::labs::unload_idle().is_some() => None,
        None => Some(LocalTranscriber::load(
            &crate::transcription::custom_models::runnable(&settings.transcription),
        )?),
    };
    crate::transcription::speech_detector::prewarm();
    // The engine outlives the output worker, which waits on its transcripts.
    // Captures transcribe on it too, holding it weakly.
    let mut engine = match transcriber {
        Some(transcriber) => Arc::new(TranscriptionEngine::start(transcriber)?),
        None => Arc::new(TranscriptionEngine::start_parked(
            crate::transcription::custom_models::runnable(&settings.transcription),
        )?),
    };
    // The local API transcribes host audio on this engine's model.
    engine.share();
    // Drop audio/hotkeys and close the job queue before joining slow output on
    // every exit, including failures during startup or recording.
    let mut output = OutputWorker {
        stop: Arc::new(AtomicBool::new(false)),
        worker: None,
        remote: Arc::new(Mutex::new(None)),
    };
    crate::linux::airpods::reconcile_lab(crate::labs::Feature::AirPodsDirectCapture.on(&settings));
    // A missing microphone falls back to the default one. A released
    // microphone opens only while a dictation records.
    let mut input = microphone_input(&settings, device);
    let mut release_while_idle = settings.release_microphone_while_idle;
    // Labs › Keep mic open after dictating: a finished capture's
    // microphone stays open for its window before release.
    let mut linger = MicrophoneLinger::default();
    let mut running = shortcuts(&settings);
    let hotkey_label = running.0.label();
    let mut toggle = running.1.toggle;
    let latest = LatestJob::default();
    let monitor = |(binding, options): (LinuxHotkey, HotkeyOptions)| {
        LinuxHotkeyMonitor::start(
            binding,
            options,
            hotkey_status.clone(),
            commands.clone(),
            latest.clone(),
        )
    };
    let mut hotkey = Some(monitor(running.clone())?);
    let mut shortcuts_suspended = false;
    let mut indicator = LinuxIndicator::new(settings.indicator_position);
    let mut suppressor =
        crate::linux::audio_control::AudioSuppressor::dictation(settings.recording_audio_behavior);
    let paste_with_shift = Arc::new(AtomicBool::new(settings.paste_with_shift));
    let worker_paste_with_shift = paste_with_shift.clone();
    let paste_keys = hotkey_status.keys();
    let cancel_history = output_settings.history.clone();
    let (jobs, job_receiver) = mpsc::sync_channel::<OutputJob>(2);
    let (result_sender, results) = mpsc::channel();
    let output_remote = output.remote.clone();
    let worker_stop = output.stop.clone();
    output.worker = Some(thread::spawn(move || {
        crate::linux::input::activity::start();
        let mut paster = LinuxPaster::new(worker_stop.clone(), worker_paste_with_shift, paste_keys);
        let mut last_dictation: Option<LastDictation> = None;
        while let Ok(job) = job_receiver.recv() {
            if worker_stop.load(Ordering::Acquire) {
                break;
            }
            let result = match job {
                OutputJob::Dictation(job) => output::process_job(
                    job,
                    &output_remote,
                    &worker_stop,
                    &mut paster,
                    &output_settings,
                    &mut last_dictation,
                ),
                OutputJob::PasteLast => {
                    let result = output::paste_last(&mut paster, last_dictation.as_ref())
                        .map(|()| String::new())
                        .map_err(|error| format!("{error:#}"));
                    OutputResult {
                        kind: OutputKind::PasteLast,
                        id: None,
                        cancelled: false,
                        recording: None,
                        target: None,
                        audio_ms: 0,
                        result,
                        stop_phrase_only: false,
                        latency_ms: 0,
                    }
                }
                OutputJob::TypedText => {
                    let result = paster
                        .as_mut()
                        .map_err(|error| eyre!("{error:#}"))
                        .and_then(|paster| {
                            crate::linux::typed_text::run_job(
                                paster,
                                &output_settings.modes,
                                &output_settings.transformations,
                                &worker_stop,
                            )
                        })
                        .map(|()| String::new())
                        .map_err(|error| format!("{error:#}"));
                    OutputResult {
                        kind: OutputKind::TypedText,
                        id: None,
                        cancelled: false,
                        recording: None,
                        target: None,
                        audio_ms: 0,
                        result,
                        stop_phrase_only: false,
                        latency_ms: 0,
                    }
                }
            };
            if result_sender.send(result).is_err() {
                break;
            }
        }
    }));

    // The `capture` experiment: its host, the audio it copies from this
    // listener's microphone, and the capsule's commands.
    let timeline = crate::capture_host::ListenerTimeline::default();
    let environment = crate::capture_host::Environment;
    let mut capture_host =
        crate::capture_host::CaptureHost::start(Some(engine.clone()), &environment);
    let capture_controls = crate::capture_host::listen_for_controls();

    let mut events = EventLog::create(event_path)?;
    let mut audio_ready = input.is_open();
    // A released microphone's sample rate is unknown until it opens; the
    // first chunk replaces this placeholder capture.
    let mut capture = DictationCapture::new(if audio_ready {
        input.sample_rate()
    } else {
        16_000
    });
    let mut device_label = if audio_ready {
        input.device_name().to_string()
    } else {
        released_label(&settings, device)
    };
    // Labs › Live typing: one owner, started at the first hotkey capture on
    // Wayland, and one session per capture.
    let wayland = crate::linux::session::LinuxSession::detect().is_wayland();
    let mut live_typing: Option<Arc<crate::linux::live_typing::LiveTyping>> = None;
    let mut active_typing: Option<CaptureTyping> = None;
    let mut next_capture_id = 0_u64;
    // Updates wait for a moment without a recording.
    let mut next_settings: Option<AppSettings> = None;
    let mut model =
        crate::transcription::local_transcriber::ModelSwap::new(&settings.transcription);
    let mut next_suspended: Option<bool> = None;
    // A press that arrived while the microphone was opening, or before its
    // stream's first chunk; recording starts at that chunk.
    let mut start_pending = false;
    let mut pending_pressed: Option<CaptureInstant> = None;
    let mut pending_release: Option<PendingRelease> = None;
    let mut service_started_at: Option<CaptureInstant> = None;
    let mut clock = StreamClock::default();
    // The end of the last chunk on this stream's timeline; reset whenever
    // the stream is closed, replaced, or reopened.
    let mut last_captured_through: Option<CaptureInstant> = None;
    // A discontinuity ended the capture a release was finishing: its audio
    // belongs to the old capture, so replace that once it is submitted. The
    // rate is the one in effect when the gap arrived.
    let mut restart_capture: Option<u32> = None;
    let mut finishing: Option<Finishing> = None;
    // The flavour of the shortcut that started the recording (Dictate
    // without processing, or Labs › Terminal paste).
    let mut recording_flavour = crate::dictation::DictationFlavour::Normal;
    let mut recording_by_shortcut = false;
    let mut recording_remote = None;
    let mut recording_ocr: Option<crate::dictation::ocr_capture::OcrCapture> = None;
    // Labs › Stop phrase: this capture's detector, fresh for every capture.
    let mut stop_phrase = crate::dictation::stop_phrase::Detector::new();
    let mut pending = 0_usize;
    let mut next_output_id = 0_u64;
    // A local API client's dictation, and its transcripts as they finish.
    let mut service = ServiceDictations::default();
    let (service_results, service_finished) = mpsc::channel::<(u64, Result<String, String>)>();
    events.emit(&VoiceEvent::SessionStarted {
        timestamp_ms: now_ms(),
    })?;
    emit_state(&mut events, VoiceState::Listening, &device_label)?;
    // Labs › Clean up what I say v2: warm the ONNX model as Hex starts so the
    // first dictation finds it loaded.
    crate::dictation::cleanup::prepare();
    println!(
        "{}",
        readiness_message(
            &device_label,
            &hotkey_label,
            &hotkey_status.shortcuts(),
            commands.connected(),
        )
    );

    // Labs › Keep mic open after dictating: the one release check the pass and
    // its event sites share, so a press handled in the same pass still sees a
    // closed microphone at once when the lab is off.
    macro_rules! release_microphone {
        () => {
            reconcile_idle_microphone(
                &mut input,
                &mut linger,
                &settings,
                device,
                release_while_idle,
                capture.is_recording()
                    || start_pending
                    || finishing.is_some()
                    || service.is_active()
                    || timeline.wants_audio(),
                &mut last_captured_through,
                &mut audio_ready,
                &mut device_label,
                &mut events,
                pending,
            )?;
        };
    }

    while !shutdown.load(Ordering::Relaxed) {
        // No microphone could be opened (none connected, or the default
        // went away): record why while it keeps retrying in the background.
        if let Some(error) = input.take_failure() {
            events.dictation(
                DictationPhase::Failed(format!("could not open the microphone: {error}")),
                "",
            )?;
        }
        for update in updates.try_iter() {
            match update {
                ListenerUpdate::Settings(next) => next_settings = Some(*next),
                ListenerUpdate::Notice(message) => indicator.failed(message),
                ListenerUpdate::Transcriber {
                    selection,
                    transcriber,
                } => model.offer(&selection, *transcriber),
                ListenerUpdate::SuspendShortcuts(suspended) => next_suspended = Some(suspended),
            }
        }
        if let Some(failed) = model.poll() {
            fail(&events, failed.error)?;
        }
        if !capture.is_recording() && !start_pending && finishing.is_none() && !service.is_active()
        {
            let mut register = next_suspended.take().is_some_and(|suspended| {
                std::mem::replace(&mut shortcuts_suspended, suspended) != suspended
            });
            if let Some(next) = next_settings.take() {
                register |= shortcuts(&next) != shortcuts(&settings);
                // Console dictation loads no local model by itself. An
                // explicit local choice saves the Local backend first, so
                // its settings update reaches this branch.
                if !crate::app_settings::remote_transcription_enabled(&next) {
                    model.want(&next.transcription);
                }
                toggle = next.shortcut_mode == crate::dictation::ShortcutMode::Toggle;
                paste_with_shift.store(next.paste_with_shift, Ordering::Relaxed);
                if next.indicator_position != settings.indicator_position {
                    indicator = LinuxIndicator::new(next.indicator_position);
                }
                if next.recording_audio_behavior != settings.recording_audio_behavior {
                    suppressor = crate::linux::audio_control::AudioSuppressor::dictation(
                        next.recording_audio_behavior,
                    );
                }
                let airpods_lab = crate::labs::Feature::AirPodsDirectCapture.on(&next);
                let airpods_changed =
                    airpods_lab != crate::labs::Feature::AirPodsDirectCapture.on(&settings);
                if airpods_changed {
                    crate::linux::airpods::reconcile_lab(airpods_lab);
                }
                if device.is_none() && next.microphone != settings.microphone
                    || next.release_microphone_while_idle != release_while_idle
                    || airpods_changed
                {
                    drop(input);
                    clock.reset();
                    last_captured_through = None;
                    input = microphone_input(&next, device);
                    release_while_idle = next.release_microphone_while_idle;
                    audio_ready = input.is_open();
                    if audio_ready {
                        capture = DictationCapture::new(input.sample_rate());
                        device_label = input.device_name().to_string();
                    } else {
                        device_label = released_label(&next, device);
                    }
                    emit_state(&mut events, active_state(false, pending), &device_label)?;
                }
                settings = next;
            }
            if register {
                drop(hotkey.take());
                latest.clear_tails();
                if !shortcuts_suspended {
                    hotkey = Some(reregister(&settings, &mut running, monitor, &events)?);
                }
            }
            // A GPU without room for two copies: the engine swaps in place.
            if pending == 0 && !crate::app_settings::remote_transcription_enabled(&settings) {
                model.start_reload(|selection| engine.reload(selection));
            }
            if pending == 0
                && !crate::app_settings::remote_transcription_enabled(&settings)
                && let Some(next) = model.take_ready()
            {
                let old =
                    std::mem::replace(&mut engine, Arc::new(TranscriptionEngine::start(next)?));
                engine.share();
                crate::capture_host::use_engine(&engine);
                // A capture still transcribing holds the old engine a moment.
                if let Ok(old) = Arc::try_unwrap(old) {
                    old.retire();
                }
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
                (Some(host), crate::capture_host::CaptureControl::Draw) => {
                    host.draw_shortcut(&timeline);
                    crate::control::ControlReply::done("drawing")
                }
                (Some(host), crate::capture_host::CaptureControl::Scrawl(action)) => {
                    host.control(action, &timeline)
                }
                (Some(host), crate::capture_host::CaptureControl::Command(command)) => {
                    host.command(command, &timeline)
                }
                (host, crate::capture_host::CaptureControl::Reply(action, answer)) => {
                    let report = match host {
                        Some(host) => host.control(action, &timeline),
                        None => crate::control::ControlReply::error(
                            "feature-off",
                            "Annotate is off; turn it on with `hex settings set capture.enabled on`",
                        ),
                    };
                    let _ = answer.send(report);
                    continue;
                }
                (None, _) => crate::control::ControlReply::error("feature-off", "captures are off"),
            };
            if let crate::control::ControlReply::Error { message, .. } = reply {
                tracing::warn!(message, "a capture command did nothing");
            }
        }
        // A capture copies this microphone: a closed one opens for it, and
        // the one release check below closes it once nothing records.
        if timeline.wants_audio() && !input.is_active() {
            input.request_open();
        }
        if let Some(hotkey) = &hotkey
            && let Ok(error) = hotkey.errors.try_recv()
        {
            return Err(eyre!("Linux hotkey monitor stopped: {error}"));
        }
        if pending_release
            .as_ref()
            .is_some_and(|rel| Instant::now() >= rel.deadline)
        {
            let expired = pending_release.take().expect("pending release exists");
            latest.end_finish();
            start_pending = false;
            pending_pressed = None;
            typing::cancel(&mut active_typing);
            if let Some(print) = expired.print {
                print.send(PrintedTranscript::NoSpeech);
            }
            suppressor.restore();
            release_microphone!();
            events.dictation(DictationPhase::Discarded, "")?;
            emit_state(&mut events, active_state(false, pending), &device_label)?;
        }
        // A release keeps recording through its tail; shortcut events wait,
        // so a press inside the tail starts after this clip is submitted.
        if let Some(finish) = &finishing
            && let Some(tail) = finish.release.tail(&capture, Instant::now())
        {
            tracing::debug!(
                waited_ms = finish.released.elapsed().as_millis(),
                tail_ms = tail.as_millis(),
                "post-release tail captured"
            );
            let Finishing {
                release,
                context,
                ocr,
                print,
                flavour,
                by_shortcut,
                stop_phrase,
                remote,
                ..
            } = finishing.take().expect("a release is finishing");
            let id = next_output_id;
            next_output_id += 1;
            let cancel = JobCancel::default();
            let silent = submit_capture(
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
                &mut active_typing,
                context,
                ocr,
                stop_phrase,
                remote,
                id,
                cancel,
                &latest,
            )?;
            if silent
                && reopen_silent_stream(
                    &mut input,
                    release_while_idle,
                    &mut linger,
                    crate::audio::linger::window(),
                )
            {
                // Recovery blocks audio until a reopened stream arrives, so
                // a press must wait for it rather than start a dead capture.
                // A lingering microphone closed instead, and opens fresh.
                timeline.restart();
                clock.reset();
                last_captured_through = None;
                audio_ready = false;
            }
            if let Some(sample_rate) = restart_capture.take() {
                capture = DictationCapture::new(sample_rate);
            }
            suppressor.restore();
            // The capture's end releases the microphone here, as before, when
            // the lab is off.
            release_microphone!();
            emit_state(
                &mut events,
                active_state(capture.is_recording(), pending),
                &device_label,
            )?;
        }
        // `/dictations`: a client's dictation never ends a shortcut capture,
        // and only its owner (or its lapsed lease) ends it.
        let now = Instant::now();
        let mut service_ended = service.expire(now);
        for control in dictations.drain() {
            let busy = capture.is_recording()
                || start_pending
                || finishing.is_some()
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
                    crate::app_settings::remote_transcription_enabled(&settings),
                    &settings.remote_transcription,
                ));
            }
            match effect {
                Effect::None => {}
                Effect::Start if audio_ready && input.is_open() && clock.at(now).is_some() => {
                    start_service_capture(
                        &mut capture,
                        &mut service,
                        &suppressor,
                        clock.through(),
                        input.sample_rate(),
                    );
                    service_ended |= !service.is_active();
                }
                // Recording starts at the first chunk. A failed stream keeps
                // its backoff, but the client's start asks for it now.
                Effect::Start => {
                    service_started_at = Some(CaptureInstant::now());
                    input.retry_now();
                    if !input.is_active() {
                        input.request_open();
                    }
                }
                Effect::Finish(id) => {
                    // The client's finish is its exact end: no tail.
                    match capture.finish_with_tail(clock.through(), Duration::ZERO) {
                        Finish::Discard => service.complete(id, Err("capture-discarded".into())),
                        Finish::Transcribe(mut clip) => {
                            service.transcribing(id, clip.duration_ms());
                            if let Some(remote) = service.take_finish_remote(id) {
                                // Console keeps no local stream: its one request
                                // is built and queued on the serial worker a
                                // hotkey capture uses, and waited on here.
                                let _ = clip.take_stream();
                                let samples = clip.into_transcription_samples();
                                let worker = output.remote.clone();
                                let stop = output.stop.clone();
                                let results = service_results.clone();
                                thread::spawn(move || {
                                    let result = output::submit_remote(
                                        remote,
                                        samples,
                                        &worker,
                                        &stop,
                                        JobCancel::default(),
                                    )
                                    .wait()
                                    .map(|transcribed| transcribed.text);
                                    let _ = results.send((id, result));
                                });
                            } else {
                                match engine.finish(
                                    clip.take_stream(),
                                    clip.take_pause_chunks(),
                                    clip.into_transcription_samples(),
                                ) {
                                    Ok(transcript) => {
                                        let results = service_results.clone();
                                        thread::spawn(move || {
                                            let result = transcript
                                                .wait()
                                                .map(|transcribed| transcribed.text);
                                            let _ = results.send((id, result));
                                        });
                                    }
                                    Err(error) => service.complete(id, Err(format!("{error:#}"))),
                                }
                            }
                        }
                    }
                    service_ended = true;
                }
                Effect::Cancel => service_ended = true,
            }
        }
        if service_ended && !service.is_active() {
            service_started_at = None;
            capture.cancel();
            suppressor.restore();
            // A client's dictation ended here before too.
            release_microphone!();
        }
        for (id, result) in service_finished.try_iter() {
            service.complete(id, result);
        }
        while finishing.is_none()
            && pending_release.is_none()
            && let Some(action) = hotkey
                .as_ref()
                .and_then(|hotkey| hotkey.events.try_recv().ok())
        {
            // A printing stop finishes as a stop does, and Labs › Stop
            // phrase's finish as a release does; each carries what its job
            // needs.
            let (action, mut print, finish_phrase) = match action {
                HotkeyEvent::FinishPrinting(reply) => (HotkeyEvent::Finish, Some(reply), None),
                HotkeyEvent::FinishPhrase(phrase) => (HotkeyEvent::Finish, None, Some(phrase)),
                action => (action, None, None),
            };
            match action {
                // A client's dictation records: the shortcut and `hex
                // dictation` neither start nor end anything.
                HotkeyEvent::Start { .. } | HotkeyEvent::Finish | HotkeyEvent::Cancel
                    if service.is_active() =>
                {
                    if action == HotkeyEvent::Finish {
                        latest.end_finish();
                    }
                    if let Some(print) = print.take() {
                        print.send(PrintedTranscript::NotRecording);
                    }
                }
                // An Annotate capture never takes the shortcut: it dictates
                // as usual while the capture records.
                HotkeyEvent::Start { flavour, command }
                    if !capture.is_recording() && !start_pending =>
                {
                    // A new user start replaces the previous unfinished dictation
                    // while Labs › Replace and recover dictations is on.
                    latest.replace();
                    // A failed stream keeps its backoff; the press asks now.
                    if input.is_recovering() || input.is_stalled() {
                        input.retry_now();
                    }
                    // Labs › Clean up what I say v2: load the ONNX model behind
                    // the person talking when the lab is on.
                    crate::dictation::cleanup::prepare();
                    recording_flavour = flavour;
                    recording_by_shortcut = !command;
                    recording_remote =
                        crate::transcription::remote::RemoteCapture::start(&settings);
                    recording_ocr = recording_remote.is_none().then(|| {
                        crate::dictation::ocr_capture::OcrCapture::start_for_capture(false)
                    });
                    // Labs › Stop phrase: a new capture listens for the phrase
                    // from its own words.
                    stop_phrase = crate::dictation::stop_phrase::Detector::new();
                    // A short tap or chord must never create an input method;
                    // Live typing starts at the hold threshold (or the Toggle
                    // press), before the stream opens so it can demand text.
                    typing::cancel(&mut active_typing);
                    let pressed_at = clock
                        .at(Instant::now())
                        .filter(|_| audio_ready && !input.is_recovering() && !input.is_stalled());
                    if let Some(pressed_at) = pressed_at {
                        let pre_roll =
                            crate::dictation::hotkey_pre_roll(settings.recording_audio_behavior);
                        start_capture(&mut capture, pressed_at, pre_roll, || {
                            feedback::play_provisional_start();
                        });
                        if recording_remote.is_none() {
                            typing::begin(
                                &capture,
                                toggle,
                                wayland,
                                &mut live_typing,
                                &mut next_capture_id,
                                &mut active_typing,
                            );
                            stream_when_due(&mut capture, &engine, toggle);
                        }
                    } else {
                        // The microphone cannot capture yet: recording begins
                        // at its first fresh chunk.
                        start_pending = true;
                        pending_pressed = Some(CaptureInstant::now());
                        if !audio_ready {
                            input.request_open();
                        }
                        feedback::prepare();
                    }
                    events.dictation(DictationPhase::Started, "")?;
                    emit_state(&mut events, VoiceState::Dictating, &device_label)?;
                }
                HotkeyEvent::Finish | HotkeyEvent::Cancel if start_pending => {
                    let expects_pre_roll = input.has_hardware_pre_roll()
                        || (input.is_opening()
                            && crate::linux::airpods::idle_target(&settings, device).is_some());
                    if action == HotkeyEvent::Finish {
                        match PendingRelease::try_hold(
                            pending_pressed,
                            CaptureInstant::now(),
                            Instant::now(),
                            expects_pre_roll,
                            print.take(),
                            finish_phrase,
                        ) {
                            Ok(held) => {
                                pending_release = Some(held);
                                continue;
                            }
                            Err(returned_print) => print = returned_print,
                        }
                    }
                    start_pending = false;
                    pending_pressed = None;
                    recording_remote = None;
                    recording_ocr = None;
                    typing::cancel(&mut active_typing);
                    if let Some(print) = print.take() {
                        print.send(PrintedTranscript::NoSpeech);
                    }
                    if action == HotkeyEvent::Finish {
                        latest.end_finish();
                    }
                    suppressor.restore();
                    release_microphone!();
                    events.dictation(
                        if action == HotkeyEvent::Cancel {
                            DictationPhase::Cancelled
                        } else {
                            DictationPhase::Discarded
                        },
                        "",
                    )?;
                    emit_state(&mut events, active_state(false, pending), &device_label)?;
                }
                HotkeyEvent::Finish if capture.is_recording() => {
                    let released_at = clock.at(Instant::now()).unwrap_or(CaptureInstant::ZERO);
                    let mut finished = enter_finishing(
                        &mut capture,
                        &settings,
                        &suppressor,
                        released_at,
                        recording_flavour,
                        recording_by_shortcut,
                        print.take(),
                        finish_phrase,
                    );
                    finished.remote = recording_remote.take();
                    finished.ocr = recording_ocr.take().unwrap_or_default();
                    finishing = Some(finished);
                }
                // One key: a tap starts and stops; held while recording, it
                // draws until it comes up.
                HotkeyEvent::Capture => {
                    if let Some(host) = &mut capture_host {
                        host.annotate_down(&timeline);
                    }
                }
                HotkeyEvent::CaptureUp => {
                    if let Some(host) = &mut capture_host {
                        host.annotate_up(&timeline);
                    }
                }
                HotkeyEvent::PasteLast if !capture.is_recording() => {
                    match jobs.try_send(OutputJob::PasteLast) {
                        Ok(()) | Err(TrySendError::Full(_)) => {}
                        Err(TrySendError::Disconnected(_)) => {
                            return Err(eyre!("dictation worker is unavailable"));
                        }
                    }
                }
                HotkeyEvent::TypedText
                    if !capture.is_recording()
                        && !start_pending
                        && finishing.is_none()
                        && !service.is_active() =>
                {
                    match jobs.try_send(OutputJob::TypedText) {
                        Ok(()) | Err(TrySendError::Full(_)) => {}
                        Err(TrySendError::Disconnected(_)) => {
                            return Err(eyre!("dictation worker is unavailable"));
                        }
                    }
                }
                // Labs › Model switch shortcut: ask the host that owns model
                // preparation to swap, installed only. A capture, an accepted
                // job, or a client's dictation keeps the model it started with.
                HotkeyEvent::ModelSwitch
                    if !capture.is_recording()
                        && !start_pending
                        && finishing.is_none()
                        && !service.is_active() =>
                {
                    crate::transcription::other_model::request();
                }
                HotkeyEvent::Meeting => {
                    crate::meeting::toggle_from_shortcut();
                }
                HotkeyEvent::ScreenRecording => {
                    if crate::app_settings::screen_recording_on() {
                        let _ = crate::capture_host::toggle_screen_recording();
                    }
                }
                HotkeyEvent::Finish => {
                    latest.end_finish();
                }
                HotkeyEvent::Cancel if capture.is_recording() => {
                    if crate::labs::dictation_recovery() {
                        crate::linux::dictation::output::record_recording_cancel(
                            cancel_history.as_ref(),
                            recording_flavour,
                            &mut recording_remote,
                            capture.cancel_recording(CaptureInstant::now()),
                        );
                    }
                    recording_remote = None;
                    capture.cancel();
                    typing::cancel(&mut active_typing);
                    feedback::retract_start();
                    feedback::play(Tone::Cancel);
                    suppressor.restore();
                    release_microphone!();
                    events.dictation(DictationPhase::Cancelled, "")?;
                    emit_state(
                        &mut events,
                        active_state(capture.is_recording(), pending),
                        &device_label,
                    )?;
                }
                _ => {}
            }
        }
        while let Ok(done) = results.try_recv() {
            let OutputResult {
                kind,
                id,
                cancelled,
                recording,
                target,
                audio_ms,
                result,
                stop_phrase_only,
                latency_ms,
            } = done;
            let phase = if kind == OutputKind::Printed {
                DictationPhase::Printed
            } else {
                DictationPhase::Pasted
            };
            // A repeated paste has no transcript and is not pending work.
            if kind == OutputKind::PasteLast {
                if let Err(error) = result {
                    fail(&events, error)?;
                }
                continue;
            }
            // Typed text never touches History, Paste Last, or pending work.
            if kind == OutputKind::TypedText {
                if let Err(error) = result {
                    fail(&events, error)?;
                }
                continue;
            }
            pending = pending.saturating_sub(1);
            if let Some(id) = id {
                latest.clear(id);
            }
            if cancelled {
                tracing::info!(
                    audio_ms,
                    recording = recording.is_some(),
                    target = ?target,
                    "cancelled Linux dictation job"
                );
                indicator.discarded();
                events.dictation(DictationPhase::Cancelled, "")?;
                emit_state(
                    &mut events,
                    active_state(capture.is_recording(), pending),
                    &device_label,
                )?;
                continue;
            }
            match result {
                // A capture that heard only Labs › Stop phrase's words ends
                // as any silent one: a plain discard, with no done tone.
                Ok(text) if text.is_empty() && stop_phrase_only => {
                    indicator.discarded();
                    events.dictation(DictationPhase::Discarded, "")?;
                }
                // A voice prompt that asked nothing ends as a discard: no
                // done tone and no empty pasted transcript. The HUD closes
                // the submitted job as cancelled in `update` below.
                Ok(text) if text.is_empty() => {
                    indicator.discarded();
                    events.discarded_voice_prompt()?;
                }
                Ok(text) => {
                    indicator.finished(None);
                    feedback::play(Tone::DictationDone);
                    events.emit(&VoiceEvent::Transcript {
                        timestamp_ms: now_ms(),
                        phase: TranscriptPhase::Completed,
                        latency_ms,
                        text: text.clone(),
                    })?;
                    events.dictation(phase, text)?;
                }
                Err(error) => {
                    indicator.finished(Some(&error));
                    fail(&events, error)?;
                }
            }
            emit_state(
                &mut events,
                active_state(capture.is_recording(), pending),
                &device_label,
            )?;
        }

        // The released microphone closes once nothing records, no client
        // dictates, no release tail runs, no capture copies it, and Labs ›
        // Keep mic open after dictating's window has passed. This also
        // releases one a stream interruption left open, which the old
        // latch-based sites never did.
        release_microphone!();

        dictations.answer_status(service.snapshot(
            capture.is_recording() || start_pending || finishing.is_some(),
            pending,
            input.is_recovering(),
        ));
        indicator.update(capture.is_recording() || start_pending, pending);
        match input.recv_timeout(
            UPDATE_INTERVAL,
            crate::audio::capture_idle(
                capture.is_recording() || timeline.wants_audio(),
                start_pending || service.is_starting(),
                finishing.is_some(),
            ),
        ) {
            RecoveringAudioInputEvent::Chunk {
                samples,
                captured_through,
            } => {
                let sample_rate = input.sample_rate();
                let step = chunk_step(
                    last_captured_through,
                    samples.len(),
                    captured_through,
                    sample_rate,
                );
                if let ChunkStep::Discontinuity(gap) = step {
                    // A gap past the stall watchdog cannot be bridged: end
                    // any live capture and start the audio after it fresh.
                    let cancelled =
                        service.is_active() || (capture.is_recording() && finishing.is_none());
                    tracing::warn!(
                        gap_ms = gap.as_millis() as u64,
                        recording = capture.is_recording(),
                        cancelled,
                        "microphone audio skipped; {}",
                        if cancelled {
                            "discarded the capture"
                        } else {
                            "restarted the capture timeline"
                        }
                    );
                    clock.reset();
                    // A release still in its tail finishes with the audio it
                    // has, from the old capture.
                    if let Some(finish) = &mut finishing {
                        finish.release.stop_waiting();
                    }
                    if service.is_active() {
                        capture.cancel();
                        suppressor.restore();
                        service.lost(MICROPHONE_LOST);
                    } else if capture.is_recording() && finishing.is_none() {
                        recording_remote = None;
                        recording_ocr = None;
                        capture.cancel();
                        typing::cancel(&mut active_typing);
                        feedback::retract_start();
                        suppressor.restore();
                        events.dictation(DictationPhase::Cancelled, "")?;
                    }
                    if cancelled {
                        events.dictation(
                            DictationPhase::Failed(
                                "microphone audio skipped; the capture was discarded".into(),
                            ),
                            "",
                        )?;
                        emit_state(
                            &mut events,
                            active_state(capture.is_recording(), pending),
                            &device_label,
                        )?;
                    }
                    last_captured_through = Some(captured_through);
                    if finishing.is_some() {
                        // The release submits the old capture next loop;
                        // replace it before any later audio arrives.
                        restart_capture = Some(sample_rate);
                        continue; // This chunk belongs to neither capture.
                    }
                    capture = DictationCapture::new(sample_rate);
                }
                clock.chunk(captured_through, Instant::now());
                if !audio_ready {
                    capture = DictationCapture::new(sample_rate);
                    audio_ready = true;
                    device_label = input.device_name().to_string();
                }
                let has_hw_pre_roll = input.has_hardware_pre_roll();
                let pre_roll_burst = start_pending && has_hw_pre_roll;
                let service_burst =
                    service.is_starting() && !capture.is_recording() && has_hw_pre_roll;
                if start_pending && !pre_roll_burst {
                    start_pending = false;
                    pending_pressed = None;
                    if let Some(rel) = pending_release.take() {
                        latest.end_finish();
                        typing::cancel(&mut active_typing);
                        if let Some(print) = rel.print {
                            print.send(PrintedTranscript::NoSpeech);
                        }
                        suppressor.restore();
                        events.dictation(DictationPhase::Discarded, "")?;
                        emit_state(&mut events, active_state(false, pending), &device_label)?;
                    } else {
                        // The stream's first chunk arrived while the shortcut is
                        // held: recording starts here, without pre-roll.
                        start_capture(&mut capture, captured_through, Duration::ZERO, || {
                            feedback::play_provisional_start();
                        });
                    }
                }
                if service.is_starting() && !capture.is_recording() && !service_burst {
                    service_started_at = None;
                    start_service_capture(
                        &mut capture,
                        &mut service,
                        &suppressor,
                        captured_through,
                        sample_rate,
                    );
                }
                let mut padded = Vec::new();
                if let ChunkStep::Pad(frames) = step {
                    // A hiccup (often a Bluetooth stream starting) is filled
                    // with silence so the capture keeps going.
                    padded.resize(frames, 0.0);
                    padded.extend_from_slice(&samples);
                    tracing::warn!(
                        gap_ms = (frames as f64 * 1_000.0 / f64::from(sample_rate)) as u64,
                        recording = capture.is_recording(),
                        "microphone audio skipped; filled the gap with silence"
                    );
                }
                let captured: &[f32] = if padded.is_empty() { &samples } else { &padded };
                crate::audio::input_level::record(captured);
                // The sink turns timestamp gaps into its own Gap markers, so
                // it gets the real chunk rather than the padded one.
                timeline.feed(&samples, sample_rate, captured_through);
                capture.ingest(captured, captured_through);
                if service_burst {
                    let started_at = service_started_at.take().unwrap_or(captured_through);
                    start_service_capture_after_burst(
                        &mut capture,
                        &mut service,
                        &suppressor,
                        started_at,
                        sample_rate,
                    );
                }
                if pre_roll_burst {
                    start_pending = false;
                    let pressed = pending_pressed.take().unwrap_or(captured_through);
                    let pre_roll =
                        crate::dictation::hotkey_pre_roll(settings.recording_audio_behavior);
                    let already_released = pending_release.is_some();
                    start_capture(&mut capture, pressed, pre_roll, || {
                        if !already_released {
                            feedback::play_provisional_start();
                        }
                    });
                    if let Some(rel) = pending_release.take() {
                        let mut finished = enter_finishing(
                            &mut capture,
                            &settings,
                            &suppressor,
                            rel.released_at,
                            recording_flavour,
                            recording_by_shortcut,
                            rel.print,
                            rel.stop_phrase,
                        );
                        finished.ocr = recording_ocr.take().unwrap_or_default();
                        finishing = Some(finished);
                    }
                }
                last_captured_through = Some(captured_through);
                if capture.is_recording() {
                    indicator.meter(captured);
                    service.audio(captured, Instant::now());
                }
                if capture.become_intentional(captured_through) && finishing.is_none() {
                    // Ordinary shortcut chords and short taps never mute,
                    // lower, or pause audio.
                    suppressor.suppress();
                }
                // A release in its tail never starts an input method: a
                // short tap must stay inert even while its last audio lands.
                // A client's dictation returns its text and types nothing.
                if finishing.is_none() && !service.is_active() && recording_remote.is_none() {
                    typing::begin(
                        &capture,
                        toggle,
                        wayland,
                        &mut live_typing,
                        &mut next_capture_id,
                        &mut active_typing,
                    );
                }
                if recording_remote.is_none() {
                    stream_when_local(&mut capture, &engine, toggle, service.console_pinned());
                }
                if let Some(partial) = capture.report_live_text() {
                    if let Some(typing) = &active_typing {
                        typing.session.preedit(&partial.stable, &partial.tentative);
                    }
                    // A client's dictation is the only capture while it records.
                    // A Console-pinned one is whole-clip: it publishes no words
                    // from a local stream it never opened.
                    if !service.console_pinned() {
                        service.partial(&partial);
                    }
                    // Labs › Stop phrase: a phrase the model committed, or
                    // words read twice in a row, end a hands-free capture as
                    // its shortcut's press would; the state machine refuses
                    // anything else.
                    if !service.is_active() && capture.is_recording() && crate::labs::stop_phrase()
                    {
                        let phrase = crate::labs::stop_phrase_text();
                        if stop_phrase.observe(&partial.stable, &partial.tentative, &phrase) {
                            commands.finish_hands_free(phrase);
                        }
                    }
                }
                if !service.is_active() && capture.take_limit_reached() {
                    commands.finish_at_limit();
                }
            }
            RecoveringAudioInputEvent::Timeout => {}
            RecoveringAudioInputEvent::Interrupted => {
                timeline.restart();
                clock.reset();
                // The end of the audio a recording heard before the loss.
                let captured_through = last_captured_through.take();
                // A release still in its tail finishes with the audio it has.
                if let Some(finish) = &mut finishing {
                    finish.release.stop_waiting();
                }
                // A press that was already waiting meets a stream that still
                // delivered nothing: the microphone is not coming back for
                // it, so it is discarded and reported as lost.
                let discard_pending = start_pending && (!audio_ready || pending_release.is_some());
                if discard_pending {
                    start_pending = false;
                    pending_pressed = None;
                    recording_remote = None;
                    recording_ocr = None;
                    if let Some(rel) = pending_release.take() {
                        latest.end_finish();
                        if let Some(print) = rel.print {
                            print.send(PrintedTranscript::NoSpeech);
                        }
                    }
                }
                if service.is_active() {
                    service_started_at = None;
                }
                audio_ready = false;
                // An idle, tail-only, or annotate-only interruption is the
                // stream's own recovery and writes no failed dictation; a
                // capture or a press the stream took does.
                let mut lost = false;
                if service.is_active() {
                    capture.cancel();
                    suppressor.restore();
                    service.lost(MICROPHONE_LOST);
                    lost = true;
                } else if capture.is_recording() && finishing.is_none() {
                    let tentative = capture.tentative_start().is_some();
                    typing::cancel(&mut active_typing);
                    feedback::retract_start();
                    suppressor.restore();
                    if tentative {
                        // A capture that has not passed the hold threshold
                        // would be discarded as a short tap anyway: reopen for
                        // the same press.
                        capture.cancel();
                        start_pending = true;
                    } else {
                        // The audio heard before the loss is kept (#3939):
                        // transcribed, kept in History and Paste last
                        // dictation, and copied instead of pasted. Only a
                        // capture with nothing worth keeping fails.
                        let reads_page =
                            crate::dictation::modes::uses_page(&settings.dictation_processing)
                                || settings.labs.voice_prompt;
                        recording_ocr = None;
                        let salvaged = match captured_through {
                            Some(through) => {
                                let id = next_output_id;
                                next_output_id += 1;
                                salvage_capture(
                                    &mut capture,
                                    through,
                                    &engine,
                                    &jobs,
                                    &mut events,
                                    &mut pending,
                                    recording_flavour,
                                    recording_by_shortcut,
                                    reads_page,
                                    &mut recording_remote,
                                    id,
                                    JobCancel::default(),
                                    &latest,
                                )?
                            }
                            None => {
                                // No audio worth keeping: drop the pinned
                                // Console choice with the capture.
                                recording_remote = None;
                                recording_ocr = None;
                                Salvaged::Nothing
                            }
                        };
                        if salvaged == Salvaged::Nothing {
                            capture.cancel();
                            events.dictation(DictationPhase::Cancelled, "")?;
                            lost = true;
                        }
                    }
                }
                if discard_pending {
                    events.dictation(DictationPhase::Discarded, "")?;
                    // The reopened stream never delivered, so the press
                    // never started: report it as lost, not as a quiet
                    // discard.
                    lost = true;
                }
                if start_pending {
                    // The held press asks for the microphone now, as a press
                    // during any recovery does.
                    input.retry_now();
                }
                if lost {
                    events.dictation(
                        DictationPhase::Failed("microphone stream interrupted; reopening".into()),
                        "",
                    )?;
                }
                emit_state(
                    &mut events,
                    active_state(capture.is_recording() || start_pending, pending),
                    &device_label,
                )?;
            }
            RecoveringAudioInputEvent::Reopened => {
                timeline.restart();
                clock.reset();
                last_captured_through = None;
                audio_ready = false;
                device_label = input.device_name().to_string();
                // A press waiting on the released microphone is already
                // Dictating; its first chunk starts the capture.
                emit_state(
                    &mut events,
                    active_state(capture.is_recording() || start_pending, pending),
                    &device_label,
                )?;
            }
            RecoveringAudioInputEvent::OpenFailed(error) => {
                if !release_while_idle
                    && crate::linux::airpods::idle_target(&settings, device).is_none()
                {
                    return Err(eyre!("could not open the microphone: {error}"));
                }
                // An on-demand open failed (device busy or unplugged): report
                // it and stay released rather than stopping the listener.
                start_pending = false;
                pending_pressed = None;
                service_started_at = None;
                if let Some(rel) = pending_release.take() {
                    latest.end_finish();
                    if let Some(print) = rel.print {
                        print.send(PrintedTranscript::NoSpeech);
                    }
                }
                typing::cancel(&mut active_typing);
                service.lost(MICROPHONE_LOST);
                suppressor.restore();
                fail(&events, format!("could not open microphone: {error}"))?;
                emit_state(&mut events, active_state(false, pending), &device_label)?;
            }
        }
    }

    if capture.is_recording() {
        capture.cancel();
        events.dictation(DictationPhase::Cancelled, "")?;
    }
    typing::cancel(&mut active_typing);
    if let Some(mut host) = capture_host.take() {
        host.shutdown(&timeline);
    }
    indicator.update(false, pending);
    suppressor.restore();
    emit_state(&mut events, VoiceState::Stopping, &device_label)?;
    output.stop.store(true, Ordering::Release);
    drop(hotkey);
    drop(input);
    crate::linux::airpods::shutdown();
    drop(jobs);
    output.shutdown()?;
    println!("Stopped.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictation::POST_RELEASE_TAIL;
    use crate::transcription::engine::Command;

    const PRE_ROLL: Duration = Duration::from_millis(450);

    fn capture_time() -> CaptureInstant {
        CaptureInstant::from_nanos(60_000_000_000)
    }

    fn event_log() -> (EventLog, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "hex-linux-dictation-{}-{}.ndjson",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        (EventLog::create(&path).unwrap(), path)
    }

    #[test]
    fn the_ready_line_names_what_starts_dictation() {
        assert_eq!(
            readiness_message("System default", "Alt", &DesktopShortcuts::Registered, true),
            "Hex dictation is ready on System default. Hold Alt to dictate; Ctrl-C stops."
        );
        assert_eq!(
            readiness_message(
                "Yeti",
                "Alt+Space",
                &DesktopShortcuts::Portal(Vec::new()),
                false
            ),
            "Hex dictation is ready on Yeti. Hold Alt+Space to dictate; Ctrl-C stops."
        );
        let unregistered =
            readiness_message("Yeti", "Alt+Space", &DesktopShortcuts::Unregistered, true);
        assert!(!unregistered.contains("Hold"));

        let service = readiness_message("Yeti", "Alt+Space", &DesktopShortcuts::Commands, true);
        assert!(service.contains("No shortcut is bound"));
        assert!(service.contains("`hex dictation start`"));
        assert!(service.contains("`hex dictation stop`"));
        assert!(service.contains("`hex dictation toggle`"));
        assert!(service.contains("desktop's keybindings"));
        assert!(!service.contains("Hold"));

        let foreground = readiness_message("Yeti", "Alt+Space", &DesktopShortcuts::Commands, false);
        assert!(foreground.contains("No shortcut is bound"));
        assert!(foreground.contains("can't receive `hex` commands"));
        assert!(foreground.contains("run `hex start`"));
        assert!(foreground.contains("`hex dictation toggle`"));
        assert!(!foreground.contains("Hold"));
    }

    /// Records `seconds` of speech-level audio in 100 ms chunks, streaming
    /// as the live loop would.
    fn record(
        capture: &mut DictationCapture,
        engine: &TranscriptionEngine,
        toggle: bool,
        seconds: u64,
    ) -> CaptureInstant {
        let start = capture_time();
        start_capture(capture, start, PRE_ROLL, || {});
        stream_when_due(capture, engine, toggle);
        let mut through = start;
        for _ in 0..seconds * 10 {
            through = through + Duration::from_millis(100);
            let tone = (0..1_600)
                .map(|index| 0.1 * (index as f32 * 0.05).sin())
                .collect::<Vec<_>>();
            capture.ingest(&tone, through);
            capture.become_intentional(through);
            stream_when_due(capture, engine, toggle);
        }
        through
    }

    #[test]
    fn a_press_between_large_chunks_is_placed_on_the_stream_clock() {
        let mut clock = StreamClock::default();
        let mut capture = DictationCapture::new(16_000);
        let received = Instant::now();
        let through = capture_time();
        capture.ingest(&[1.0; 16_000], through);
        clock.chunk(through, received);
        // Pressed 800 ms after a 1 s chunk arrived: none of it is pre-roll.
        let pressed = clock.at(received + Duration::from_millis(800)).unwrap();
        assert_eq!(pressed, through + Duration::from_millis(800));
        start_capture(&mut capture, pressed, PRE_ROLL, || {});
        assert!(capture.recorded_from(0).is_empty());
        capture.ingest(&[2.0; 16_000], through + Duration::from_secs(1));
        assert_eq!(capture.recorded_from(0).len(), 7_200 + 3_200);
        assert!(!capture.become_intentional(through + Duration::from_secs(1)));
        // A stalled stream's lag is bounded.
        assert_eq!(
            clock.at(received + Duration::from_secs(60)),
            Some(through + StreamClock::MAX_LAG)
        );
    }

    #[test]
    fn a_short_microphone_gap_is_padded_into_a_finished_clip() {
        let mut capture = DictationCapture::new(16_000);
        let start = capture_time();
        start_capture(&mut capture, start, PRE_ROLL, || {});
        let first_through = start + Duration::from_secs(1);
        capture.ingest(&[0.1; 16_000], first_through);
        // This chunk starts 100 ms after the last one ended.
        let second_from = first_through + Duration::from_millis(100);
        let second_through = second_from + Duration::from_secs(1);
        let ChunkStep::Pad(padding) =
            chunk_step(Some(first_through), 16_000, second_through, 16_000)
        else {
            panic!("a 100 ms gap is padded");
        };
        assert_eq!(padding, 1_600);
        let mut padded = vec![0.0; padding];
        padded.extend_from_slice(&[0.2; 16_000]);
        capture.ingest(&padded, second_through);

        // Releasing 500 ms into the second chunk keeps 200 ms of tail: the
        // clip runs to 1.8 s because the gap is on the timeline. Without the
        // padding, truncation would drop 100 ms of real speech before it.
        let released = second_from + Duration::from_millis(500);
        let Finish::Transcribe(clip) = capture.finish_with_tail(released, POST_RELEASE_TAIL) else {
            panic!("the release transcribes");
        };
        let samples = clip.into_transcription_samples();
        assert_eq!(samples.len(), 1_800 * 16);
        assert!(samples[16_000..17_600].iter().all(|sample| *sample == 0.0));
        assert_eq!(samples[17_600], 0.2);
        assert_eq!(samples[28_799], 0.2);
    }

    #[test]
    fn submit_capture_reports_when_a_clip_is_digital_silence() {
        let (engine, _commands) = TranscriptionEngine::for_test();
        let (mut events, path) = event_log();
        let (jobs, queued) = mpsc::sync_channel(2);
        let mut capture = DictationCapture::new(16_000);
        let start = capture_time();
        start_capture(&mut capture, start, PRE_ROLL, || {});
        let released = start + Duration::from_secs(1);
        capture.ingest(&[0.0; 16_000], released);
        let mut pending = 0;
        let silent = submit_capture(
            &mut capture,
            released,
            POST_RELEASE_TAIL,
            &engine,
            &jobs,
            &mut events,
            &mut pending,
            None,
            crate::dictation::DictationFlavour::Normal,
            false,
            &mut None,
            Default::default(),
            Default::default(),
            None,
            None,
            0,
            JobCancel::default(),
            &LatestJob::default(),
        )
        .unwrap();
        assert!(silent);
        assert_eq!(pending, 0);
        assert!(queued.try_recv().is_err());
        drop(events);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_reopened_stream_carries_no_old_clock() {
        let mut clock = StreamClock::default();
        let received = Instant::now();
        clock.chunk(capture_time(), received);
        clock.reset();
        // A press before the new stream's first chunk waits for it.
        assert_eq!(clock.at(received + Duration::from_millis(10)), None);
        assert_eq!(clock.through(), CaptureInstant::ZERO);
        let fresh = CaptureInstant::from_nanos(1_000_000_000);
        clock.chunk(fresh, received + Duration::from_millis(20));
        assert_eq!(
            clock.at(received + Duration::from_millis(30)),
            Some(fresh + Duration::from_millis(10))
        );
    }

    #[test]
    fn a_client_dictation_counts_at_once_and_an_abandoned_one_records_nothing() {
        let suppressor = || {
            crate::linux::audio_control::AudioSuppressor::new(
                crate::app_settings::RecordingAudioBehavior::DoNothing,
            )
        };
        let start = |owner: &mut ServiceDictations| {
            let (levels, _) = mpsc::sync_channel(1);
            let (reply, answer) = mpsc::sync_channel(1);
            assert_eq!(
                owner.control(
                    crate::dictation::service::DictationControl::Start {
                        source: "test".into(),
                        owner_token: "hex_a".into(),
                        levels,
                        partials: None,
                        reply,
                    },
                    false,
                    Instant::now(),
                ),
                Effect::Start
            );
            answer
        };

        let mut owner = ServiceDictations::default();
        let mut capture = DictationCapture::new(16_000);
        let answer = start(&mut owner);
        let started = capture_time();
        start_service_capture(&mut capture, &mut owner, &suppressor(), started, 16_000);
        assert_eq!(answer.try_recv().unwrap().unwrap().sample_rate, 16_000);
        // No hold threshold: a finish 100 ms in still transcribes.
        let through = started + Duration::from_millis(100);
        capture.ingest(&[0.1; 1_600], through);
        assert!(matches!(
            capture.finish_with_tail(through, Duration::ZERO),
            Finish::Transcribe(_)
        ));

        let mut owner = ServiceDictations::default();
        drop(start(&mut owner));
        start_service_capture(&mut capture, &mut owner, &suppressor(), started, 16_000);
        assert!(!capture.is_recording());
        assert!(!owner.is_active());
    }

    /// A client's dictation follows the backend it pinned: a Console capture
    /// opens no local stream and hands its pin to exactly one finish, while a
    /// local one streams and transcribes as before. The stream gate is the
    /// local-model leak the pin must prevent.
    #[test]
    fn a_client_dictation_streams_and_finishes_on_the_backend_it_pinned() {
        let suppressor = || {
            crate::linux::audio_control::AudioSuppressor::new(
                crate::app_settings::RecordingAudioBehavior::DoNothing,
            )
        };
        let client = |owner: &mut ServiceDictations, token: &str| {
            let (levels, _) = mpsc::sync_channel(1);
            let (reply, start) = mpsc::sync_channel(1);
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
            start
        };
        let finish = |owner: &mut ServiceDictations, id: u64, token: &str| {
            let (reply, _finish) = mpsc::sync_channel(1);
            assert_eq!(
                owner.control(
                    crate::dictation::service::DictationControl::Finish {
                        id,
                        owner_token: token.into(),
                        reply,
                    },
                    false,
                    Instant::now(),
                ),
                Effect::Finish(id)
            );
        };
        let settings = crate::app_settings::RemoteTranscriptionSettings::default();
        let started = capture_time();

        // Console: pinned before audio, never streamed locally, and its pin
        // reaches the one finish that takes it.
        let (engine, commands) = TranscriptionEngine::for_test();
        let mut owner = ServiceDictations::default();
        let mut capture = DictationCapture::new(16_000);
        let start = client(&mut owner, "hex_console");
        owner.pin(RemoteCapture::start_for(
            CaptureOrigin::Programmatic,
            true,
            &settings,
        ));
        assert!(owner.console_pinned());
        start_service_capture(&mut capture, &mut owner, &suppressor(), started, 16_000);
        assert_eq!(start.try_recv().unwrap().unwrap().sample_rate, 16_000);
        capture.ingest(&[0.1; 3_200], started + Duration::from_millis(200));
        stream_when_local(&mut capture, &engine, false, owner.console_pinned());
        assert!(
            commands.try_recv().is_err(),
            "a Console-pinned client dictation opened the local stream"
        );
        finish(&mut owner, 1, "hex_console");
        assert!(owner.take_finish_remote(1).is_some());
        assert!(owner.take_finish_remote(1).is_none());

        // Local: the same start, stream, and finish route as before.
        let (engine, commands) = TranscriptionEngine::for_test();
        let mut owner = ServiceDictations::default();
        let mut capture = DictationCapture::new(16_000);
        let start = client(&mut owner, "hex_local");
        owner.pin(RemoteCapture::start_for(
            CaptureOrigin::Programmatic,
            false,
            &settings,
        ));
        assert!(!owner.console_pinned());
        start_service_capture(&mut capture, &mut owner, &suppressor(), started, 16_000);
        assert_eq!(start.try_recv().unwrap().unwrap().sample_rate, 16_000);
        capture.ingest(&[0.1; 3_200], started + Duration::from_millis(200));
        stream_when_local(&mut capture, &engine, false, owner.console_pinned());
        assert!(matches!(commands.try_recv(), Ok(Command::Begin { .. })));
        finish(&mut owner, 1, "hex_local");
        assert!(owner.take_finish_remote(1).is_none());
    }

    #[test]
    fn start_sound_precedes_audio_and_does_not_change_short_tap_discard() {
        let mut capture = DictationCapture::new(16_000);
        let started_at = capture_time();
        let mut sounds = Vec::new();

        start_capture(&mut capture, started_at, PRE_ROLL, || {
            sounds.push(Tone::DictationStart)
        });

        assert!(capture.is_recording());
        assert_eq!(sounds, [Tone::DictationStart]);
        assert!(matches!(
            capture.finish(started_at + Duration::from_millis(100)),
            Finish::Discard
        ));
    }

    #[test]
    fn hold_streams_after_the_threshold_and_toggle_streams_from_the_press() {
        for toggle in [false, true] {
            let (engine, commands) = TranscriptionEngine::for_test();
            let mut capture = DictationCapture::new(16_000);
            let start = capture_time();
            start_capture(&mut capture, start, PRE_ROLL, || {});
            stream_when_due(&mut capture, &engine, toggle);
            assert_eq!(capture.is_streaming(), toggle);
            capture.ingest(&[0.1; 1_600], start + Duration::from_millis(100));
            capture.become_intentional(start + Duration::from_millis(100));
            stream_when_due(&mut capture, &engine, toggle);
            assert_eq!(capture.is_streaming(), toggle, "toggle={toggle}");
            capture.ingest(&[0.1; 3_200], start + MINIMUM_HOLD);
            capture.become_intentional(start + MINIMUM_HOLD);
            stream_when_due(&mut capture, &engine, toggle);
            assert!(capture.is_streaming());
            let begun = commands
                .try_iter()
                .filter(|command| matches!(command, Command::Begin { .. }))
                .count();
            assert_eq!(begun, 1);
        }
    }

    const MINIMUM_HOLD: Duration = crate::dictation::MINIMUM_HOLD_DURATION;

    #[test]
    fn a_release_finishes_its_stream_with_the_complete_clip() {
        let (engine, commands) = TranscriptionEngine::for_test();
        let (mut events, path) = event_log();
        let (jobs, queued) = mpsc::sync_channel(2);
        let mut capture = DictationCapture::new(16_000);
        let released = record(&mut capture, &engine, false, 2);
        let mut pending = 0;
        // The release is announced at once, then waits for its tail before
        // it is submitted.
        let mut sounds = Vec::new();
        let finishing = begin_finishing(
            &capture,
            released.checked_sub(POST_RELEASE_TAIL).unwrap(),
            None,
            || sounds.push(Tone::DictationStop),
        );
        assert_eq!(sounds, [Tone::DictationStop]);
        assert!(finishing.release.waits());
        submit_capture(
            &mut capture,
            finishing.release.ended_at(),
            POST_RELEASE_TAIL,
            &engine,
            &jobs,
            &mut events,
            &mut pending,
            None,
            crate::dictation::DictationFlavour::Normal,
            false,
            &mut None,
            Default::default(),
            Default::default(),
            None,
            None,
            0,
            JobCancel::default(),
            &LatestJob::default(),
        )
        .unwrap();
        assert_eq!(pending, 1);
        let Ok(OutputJob::Dictation(job)) = queued.try_recv() else {
            panic!("a dictation job");
        };
        assert_eq!(job.audio_ms, 2_000);
        let received = commands.try_iter().collect::<Vec<_>>();
        let fed: usize = received
            .iter()
            .map(|command| match command {
                Command::Feed { samples, .. } => samples.len(),
                _ => 0,
            })
            .sum();
        assert!(matches!(
            received.first(),
            Some(Command::Begin { stream: 1, .. })
        ));
        assert!(matches!(
            received.last(),
            Some(Command::Finish { stream: Some(1), clip, .. }) if clip.len() == 32_000
        ));
        assert!(fed > 16_000 && fed <= 32_000);
        assert!(
            !received
                .iter()
                .any(|command| matches!(command, Command::Cancel { .. }))
        );
        drop(events);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_microphone_lost_mid_hold_keeps_the_audio_heard_before_it() {
        let (engine, _commands) = TranscriptionEngine::for_test();
        let (mut events, path) = event_log();
        let (jobs, queued) = mpsc::sync_channel(2);
        let mut pending = 0;
        let mut salvage = |capture: &mut DictationCapture, through| {
            salvage_capture(
                capture,
                through,
                &engine,
                &jobs,
                &mut events,
                &mut pending,
                crate::dictation::DictationFlavour::Normal,
                true,
                false,
                &mut None,
                0,
                JobCancel::default(),
                &LatestJob::default(),
            )
            .unwrap()
        };

        // Two seconds of speech become one copy-only job (#3939).
        let mut capture = DictationCapture::new(16_000);
        let through = record(&mut capture, &engine, false, 2);
        assert_eq!(salvage(&mut capture, through), Salvaged::Job);
        assert!(!capture.is_recording());
        let Ok(OutputJob::Dictation(job)) = queued.try_recv() else {
            panic!("a salvaged dictation job");
        };
        assert_eq!(job.audio_ms, 2_000);
        assert!(job.salvaged && job.by_shortcut && job.print.is_none());
        assert!(job.typing.is_none());

        // A silent capture has nothing worth keeping.
        let mut silent = DictationCapture::new(16_000);
        let start = capture_time();
        start_capture(&mut silent, start, PRE_ROLL, || {});
        let through = start + Duration::from_secs(2);
        silent.ingest(&[0.0; 32_000], through);
        silent.become_intentional(through);
        assert_eq!(salvage(&mut silent, through), Salvaged::Nothing);
        assert!(queued.try_recv().is_err());
        assert_eq!(pending, 1);
        drop(events);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_microphone_lost_console_hold_keeps_the_pinned_remote_and_never_starts_local_inference() {
        use crate::app_settings::{ConsoleTranscriptionSettings, RemoteTranscriptionSettings};
        use crate::transcription::remote::{CaptureOrigin, RemoteCapture};

        crate::labs::apply(&crate::app_settings::LabsSettings {
            dictation_recovery: true,
            ..Default::default()
        });
        let (engine, commands) = TranscriptionEngine::for_test();
        let (mut events, path) = event_log();
        let (jobs, queued) = mpsc::sync_channel(2);
        let mut pending = 0;
        let settings = RemoteTranscriptionSettings {
            console: ConsoleTranscriptionSettings {
                provider_key: "opencode".into(),
                model_id: "audio-model".into(),
                variant: "high".into(),
                ..Default::default()
            },
            ..RemoteTranscriptionSettings::default()
        };
        let mut remote = Some(
            RemoteCapture::start_for(CaptureOrigin::Hotkey, true, &settings).expect("Console pin"),
        );

        let mut capture = DictationCapture::new(16_000);
        let start = capture_time();
        start_capture(&mut capture, start, PRE_ROLL, || {});
        let mut through = start;
        for _ in 0..20 {
            through = through + Duration::from_millis(100);
            let tone = (0..1_600)
                .map(|index| 0.1 * (index as f32 * 0.05).sin())
                .collect::<Vec<_>>();
            capture.ingest(&tone, through);
            capture.become_intentional(through);
        }
        assert!(
            commands.try_recv().is_err(),
            "Console capture opened no local stream"
        );

        assert_eq!(
            salvage_capture(
                &mut capture,
                through,
                &engine,
                &jobs,
                &mut events,
                &mut pending,
                crate::dictation::DictationFlavour::Normal,
                true,
                false,
                &mut remote,
                0,
                JobCancel::default(),
                &LatestJob::default(),
            )
            .unwrap(),
            Salvaged::Job
        );
        assert!(remote.is_none(), "the Console pin is consumed and cleared");
        assert!(
            commands.try_iter().next().is_none(),
            "Console salvage must not enqueue or start local inference"
        );
        let Ok(OutputJob::Dictation(job)) = queued.try_recv() else {
            panic!("a salvaged Console job");
        };
        assert!(matches!(&job.transcript, JobTranscript::Remote { .. }));
        assert_eq!(
            job.retry,
            Some(crate::history::HistoryRetry::console(
                "opencode",
                "audio-model",
                Some("high")
            ))
        );
        assert!(job.salvaged);
        assert!(
            job.recording.is_some(),
            "the salvage keeps its recovery audio for failure/cancel"
        );
        assert_eq!(job.audio_ms, 2_000);

        // A silent Console salvage clears the pin and enqueues nothing.
        let mut silent = DictationCapture::new(16_000);
        let mut silent_remote = Some(
            RemoteCapture::start_for(CaptureOrigin::Hotkey, true, &settings).expect("Console pin"),
        );
        start_capture(&mut silent, start, PRE_ROLL, || {});
        let through = start + Duration::from_secs(2);
        silent.ingest(&[0.0; 32_000], through);
        silent.become_intentional(through);
        assert_eq!(
            salvage_capture(
                &mut silent,
                through,
                &engine,
                &jobs,
                &mut events,
                &mut pending,
                crate::dictation::DictationFlavour::Normal,
                true,
                false,
                &mut silent_remote,
                1,
                JobCancel::default(),
                &LatestJob::default(),
            )
            .unwrap(),
            Salvaged::Nothing
        );
        assert!(
            silent_remote.is_none(),
            "a silent Console loss clears the pin"
        );
        assert!(queued.try_recv().is_err());
        assert!(commands.try_iter().next().is_none());
        crate::labs::apply(&crate::app_settings::LabsSettings::default());
        drop(events);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn escape_and_short_taps_cancel_the_stream_and_submit_nothing() {
        let (engine, commands) = TranscriptionEngine::for_test();
        let (mut events, path) = event_log();
        let (jobs, queued) = mpsc::sync_channel(2);
        let mut pending = 0;

        let mut cancelled = DictationCapture::new(16_000);
        record(&mut cancelled, &engine, true, 1);
        cancelled.cancel();

        let mut short = DictationCapture::new(16_000);
        let start = capture_time();
        start_capture(&mut short, start, PRE_ROLL, || {});
        stream_when_due(&mut short, &engine, true);
        short.ingest(&[0.1; 1_600], start + Duration::from_millis(100));
        // A printing stop of a short tap prints nothing and says why.
        let (print, printed) = PrintReply::channel();
        let finishing = begin_finishing(
            &short,
            start + Duration::from_millis(100),
            Some(print),
            || panic!("a short tap plays no stop tone"),
        );
        assert!(!finishing.release.waits(), "a short tap needs no tail");
        submit_capture(
            &mut short,
            finishing.release.ended_at(),
            POST_RELEASE_TAIL,
            &engine,
            &jobs,
            &mut events,
            &mut pending,
            finishing.print,
            crate::dictation::DictationFlavour::Normal,
            false,
            &mut None,
            Default::default(),
            Default::default(),
            None,
            None,
            0,
            JobCancel::default(),
            &LatestJob::default(),
        )
        .unwrap();

        assert_eq!(printed.try_recv().unwrap(), PrintedTranscript::NoSpeech);
        assert_eq!(pending, 0);
        assert!(queued.try_recv().is_err());
        let received = commands.try_iter().collect::<Vec<_>>();
        let count = |matches: fn(&Command) -> bool| received.iter().filter(|c| matches(c)).count();
        assert_eq!(count(|c| matches!(c, Command::Begin { .. })), 2);
        assert_eq!(count(|c| matches!(c, Command::Cancel { .. })), 2);
        assert_eq!(count(|c| matches!(c, Command::Finish { .. })), 0);
        drop(events);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_model_that_cannot_stream_transcribes_the_whole_clip_after_release() {
        let (engine, commands) = TranscriptionEngine::for_test_without_streaming();
        let (mut events, path) = event_log();
        let (jobs, queued) = mpsc::sync_channel(2);
        let mut capture = DictationCapture::new(16_000);
        let released = record(&mut capture, &engine, true, 2);
        assert!(!capture.is_streaming());
        let mut pending = 0;
        submit_capture(
            &mut capture,
            released.checked_sub(POST_RELEASE_TAIL).unwrap(),
            POST_RELEASE_TAIL,
            &engine,
            &jobs,
            &mut events,
            &mut pending,
            None,
            crate::dictation::DictationFlavour::Normal,
            false,
            &mut None,
            Default::default(),
            Default::default(),
            None,
            None,
            0,
            JobCancel::default(),
            &LatestJob::default(),
        )
        .unwrap();
        assert!(queued.try_recv().is_ok());
        assert!(matches!(
            commands.try_iter().collect::<Vec<_>>().as_slice(),
            [Command::Finish { stream: None, clip, .. }] if clip.len() == 32_000
        ));
        drop(events);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn typed_text_is_registered_only_while_its_lab_is_on() {
        use crate::app_settings::{HotkeyBinding, HotkeyKey, HotkeyModifiers};
        let binding = HotkeyBinding {
            modifiers: HotkeyModifiers::default(),
            key: Some(HotkeyKey::named("f8")),
        };
        let mut settings = AppSettings {
            typed_text_hotkey: Some(binding.clone()),
            ..AppSettings::default()
        };
        let (_, options) = shortcuts(&settings);
        assert!(
            options.typed_text.is_none(),
            "the lab off registers nothing"
        );

        settings.labs.typed_text = true;
        assert_eq!(
            shortcuts(&settings).1.typed_text,
            Some(LinuxHotkey::from(&binding))
        );

        settings.typed_text_hotkey = None;
        assert!(shortcuts(&settings).1.typed_text.is_none());
    }

    #[test]
    fn second_dictation_is_registered_only_while_its_lab_is_on() {
        use crate::app_settings::{HotkeyBinding, HotkeyKey, HotkeyModifiers};
        let binding = HotkeyBinding {
            modifiers: HotkeyModifiers::default(),
            key: Some(HotkeyKey::named("f7")),
        };
        let mut settings = AppSettings {
            second_dictation_hotkey: Some(binding.clone()),
            ..AppSettings::default()
        };
        let (_, options) = shortcuts(&settings);
        assert!(
            options.second_dictation.is_none(),
            "the lab off registers nothing"
        );

        settings.labs.second_dictation_shortcut = true;
        assert_eq!(
            shortcuts(&settings).1.second_dictation,
            Some(LinuxHotkey::from(&binding))
        );

        // A shortcut without a key never runs on Linux.
        settings.second_dictation_hotkey = Some(HotkeyBinding {
            modifiers: HotkeyModifiers {
                control: Some(crate::app_settings::ModifierSide::Either),
                ..HotkeyModifiers::default()
            },
            key: None,
        });
        assert!(shortcuts(&settings).1.second_dictation.is_none());

        settings.second_dictation_hotkey = None;
        assert!(shortcuts(&settings).1.second_dictation.is_none());
    }

    #[test]
    fn screen_recording_is_registered_only_while_its_lab_is_on() {
        use crate::app_settings::{HotkeyBinding, ScreenshotSettings};
        let binding = HotkeyBinding::screenshot_record_default();
        let mut settings = AppSettings {
            screenshots: ScreenshotSettings {
                record_hotkey: Some(binding.clone()),
                ..ScreenshotSettings::default()
            },
            ..AppSettings::default()
        };
        settings.labs.screen_recording = false;
        settings.labs.screenshots = true;
        settings.capture.enabled = true;
        assert!(
            shortcuts(&settings).1.screen_recording.is_none(),
            "the lab off registers nothing, even with Annotate and Screenshots on"
        );

        // Independent of Annotate and Labs › Screenshots.
        settings.labs.screen_recording = true;
        settings.labs.screenshots = false;
        settings.capture.enabled = false;
        assert_eq!(
            shortcuts(&settings).1.screen_recording,
            Some(LinuxHotkey::from(&binding))
        );

        settings.labs.screen_recording = false;
        assert!(shortcuts(&settings).1.screen_recording.is_none());
    }

    #[test]
    fn cancelled_capture_keeps_pending_output_visible() {
        assert_eq!(active_state(true, 2), VoiceState::Dictating);
        assert_eq!(active_state(false, 2), VoiceState::Transcribing);
        assert_eq!(active_state(false, 1), VoiceState::Transcribing);
        assert_eq!(active_state(false, 0), VoiceState::Listening);
        assert_eq!(active_state(true, 0), VoiceState::Dictating);
    }

    #[test]
    fn a_failed_paste_keeps_the_dictation_for_paste_last() {
        use crate::dictation::modes::output::{InsertPlan, InsertResult, OutputTarget};
        let text = "the dictation whose paste failed";
        let output = DictationOutput::from_settings(&AppSettings::default(), None);
        let mut last_dictation = Some(LastDictation::new("an older dictation".to_string(), false));
        let mut paste = |_: &str, _: InsertPlan| -> Result<InsertResult> {
            Err(eyre!("clipboard changed while Hex was preserving it"))
        };

        let result = output.deliver(
            text.to_string(),
            None,
            OutputTarget::Paste,
            "en",
            Some(&mut paste),
            None,
            &mut last_dictation,
            2_000,
            0,
            Instant::now(),
            &mut None,
            None,
            Default::default(),
            None,
            true,
            &JobCancel::default(),
        );

        assert!(result.is_err(), "the failed paste is still reported");
        assert_eq!(last_dictation.as_ref().map(LastDictation::text), Some(text));
    }

    #[test]
    fn output_guard_cancels_and_joins_even_on_listener_error() {
        let stopped = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let result: Result<()> = {
            let mut output = OutputWorker {
                stop: stopped.clone(),
                worker: None,
                remote: Arc::new(Mutex::new(None)),
            };
            let (_jobs, receiver) = mpsc::channel::<()>();
            let stop = stopped.clone();
            let completed = finished.clone();
            output.worker = Some(thread::spawn(move || {
                // The sender must close before the guard joins this worker.
                assert!(receiver.recv().is_err());
                while !stop.load(Ordering::Acquire) {
                    thread::yield_now();
                }
                completed.store(true, Ordering::Release);
            }));
            Err(eyre!("listener failure"))
        };
        assert!(result.is_err());
        assert!(stopped.load(Ordering::Acquire));
        assert!(finished.load(Ordering::Acquire));
    }
}
