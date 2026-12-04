//! Shared listener helpers extracted from `src/linux/dictation.rs` so the
//! listener loop stays small and self-contained.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use color_eyre::Result;

use crate::app_settings::AppSettings;
use crate::audio::linger::MicrophoneLinger;
use crate::audio::{CaptureInstant, RecoveringAudioInput};
use crate::desktop::events::{DictationPhase, EventLog, VoiceEvent, VoiceState, now_ms};
use crate::desktop::host::DesktopShortcuts;
use crate::dictation::DictationCapture;
use crate::dictation::service::ServiceDictations;
use crate::feedback::{self, Tone};
use crate::transcription::engine::TranscriptionEngine;

pub(super) struct OutputWorker {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) worker: Option<thread::JoinHandle<()>>,
}

impl Drop for OutputWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// The line a listener prints once its shortcuts are settled: what actually
/// starts dictation from here. `commands` is whether `hex` commands reach
/// this listener.
pub(super) fn readiness_message(
    device: &str,
    hotkey: &str,
    shortcuts: &DesktopShortcuts,
    commands: bool,
) -> String {
    let ready = format!("Hex dictation is ready on {device}.");
    match shortcuts {
        DesktopShortcuts::Registered | DesktopShortcuts::Portal(_) => {
            format!("{ready} Hold {hotkey} to dictate; Ctrl-C stops.")
        }
        // A listener sets its status before it reports ready, so no running
        // listener prints this.
        DesktopShortcuts::Unregistered => format!("{ready} Ctrl-C stops."),
        DesktopShortcuts::Commands if commands => format!(
            "{ready} No shortcut is bound: bind `hex dictation start` and `hex dictation stop` \
             (or `hex dictation toggle`) in your desktop's keybindings; Ctrl-C stops."
        ),
        DesktopShortcuts::Commands => format!(
            "{ready} No shortcut is bound and this foreground listener can't receive `hex` \
             commands: run `hex start` and bind `hex dictation toggle` in your desktop's \
             keybindings; Ctrl-C stops."
        ),
    }
}

/// Applies the saved sound settings and preloads the tones.
pub(crate) fn initialize_feedback(settings: &crate::app_settings::AppSettings) {
    feedback::set_enabled(settings.sound_effects);
    feedback::set_volume(settings.sound_effect_volume.clamp(0.0, 1.0));
    feedback::set_sound_set(settings.sound_theme);
    if let Err(error) = feedback::preload() {
        tracing::warn!(%error, "recording sounds are unavailable; continuing without feedback");
    }
}

pub(super) fn start_capture(
    capture: &mut DictationCapture,
    pressed_at: CaptureInstant,
    pre_roll: Duration,
    play: impl FnOnce(),
) {
    capture.start_at_press(pressed_at, pre_roll);
    play();
}

/// Starts a client's dictation, which counts at once (no hold threshold),
/// and answers its start. A client that already gave up gets no recording.
pub(super) fn start_service_capture(
    capture: &mut DictationCapture,
    service: &mut ServiceDictations,
    suppressor: &crate::linux::audio_control::AudioSuppressor,
    started_at: CaptureInstant,
    sample_rate: u32,
) {
    capture.start_programmatic_at(started_at);
    if service.started(sample_rate) {
        suppressor.suppress();
    } else {
        capture.cancel();
    }
}

/// Streams once the hold counts, so short taps and chords never reach the
/// model; a Toggle press is deliberate and streams at once.
pub(super) fn stream_when_due(
    capture: &mut DictationCapture,
    engine: &TranscriptionEngine,
    toggle: bool,
) {
    if capture.is_recording() && (toggle || capture.is_intentional()) {
        capture.begin_stream(engine);
    }
}

pub(super) fn active_state(recording: bool, pending: usize) -> VoiceState {
    if recording {
        VoiceState::Dictating
    } else if pending > 0 {
        VoiceState::Transcribing
    } else {
        VoiceState::Listening
    }
}

/// Logs a failed dictation or paste with the sound set's error sound.
pub(super) fn fail(events: &EventLog, error: impl Into<String>) -> Result<()> {
    feedback::play(Tone::Error);
    events.dictation(DictationPhase::Failed(error.into()), "")?;
    Ok(())
}

pub(super) fn emit_state(events: &mut EventLog, state: VoiceState, device: &str) -> Result<()> {
    events.emit(&VoiceEvent::State {
        timestamp_ms: now_ms(),
        state,
        device: device.into(),
    })?;
    Ok(())
}

/// Opens `--device`, else the microphone `settings` select, else the system
/// default, or keeps it released while idle or while AirPods direct capture
/// holds its warm-armed L2CAP channels.
pub(super) fn microphone_input(
    settings: &AppSettings,
    device: Option<&str>,
) -> RecoveringAudioInput {
    let microphone = settings.microphone.as_deref();
    if settings.release_microphone_while_idle
        || crate::linux::airpods::idle_target(settings, device).is_some()
    {
        RecoveringAudioInput::closed(device, 0, microphone)
    } else {
        RecoveringAudioInput::open(device, 0, microphone)
    }
}

pub(super) fn released_label(settings: &AppSettings, device: Option<&str>) -> String {
    if let Some(label) = crate::linux::airpods::idle_target(settings, device) {
        return label;
    }
    device
        .or(settings.microphone.as_deref())
        .unwrap_or("System default")
        .to_string()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn reconcile_idle_microphone(
    input: &mut RecoveringAudioInput,
    linger: &mut MicrophoneLinger,
    settings: &AppSettings,
    device: Option<&str>,
    release_while_idle: bool,
    busy: bool,
    last_captured_through: &mut Option<CaptureInstant>,
    audio_ready: &mut bool,
    device_label: &mut String,
    events: &mut EventLog,
    pending: usize,
) -> Result<()> {
    let idle_airpods = crate::linux::airpods::idle_target(settings, device);
    let close_doap = !busy && (input.has_hardware_pre_roll() || idle_airpods.is_some());
    if input.is_active()
        && (close_doap || (release_while_idle && linger.may_close(std::time::Instant::now(), busy)))
    {
        input.close();
        *last_captured_through = None;
        *audio_ready = false;
        if let Some(label) = idle_airpods
            && *device_label != label
        {
            *device_label = label;
            emit_state(events, active_state(false, pending), device_label)?;
        }
    } else if !busy && !release_while_idle && idle_airpods.is_none() && !input.is_active() {
        input.request_open();
    }
    Ok(())
}
