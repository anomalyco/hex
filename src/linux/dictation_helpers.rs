//! Shared listener helpers extracted from `src/linux/dictation.rs` so the
//! listener loop stays small and self-contained.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use color_eyre::Result;
use color_eyre::eyre::eyre;

use crate::app_settings::AppSettings;
use crate::audio::linger::MicrophoneLinger;
use crate::audio::{CaptureInstant, RecoveringAudioInput};
use crate::control::PrintReply;
use crate::desktop::events::{DictationPhase, EventLog, VoiceEvent, VoiceState, now_ms};
use crate::desktop::host::DesktopShortcuts;
use crate::dictation::service::ServiceDictations;
use crate::dictation::{DictationCapture, MINIMUM_HOLD_DURATION, POST_RELEASE_TAIL, ReleaseWait};
use crate::feedback::{self, Tone};
use crate::transcription::engine::TranscriptionEngine;

pub(super) const PENDING_RELEASE_TIMEOUT: Duration = Duration::from_millis(1_200);

pub(super) struct OutputWorker {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) worker: Option<thread::JoinHandle<()>>,
    /// The Console worker it starts on first use. Shutting it down before
    /// joining output keeps exit bounded: an HTTP exchange can outlast the
    /// listener otherwise.
    pub(super) remote: Arc<Mutex<Option<crate::transcription::remote_worker::RemoteWorker>>>,
}

impl OutputWorker {
    pub(super) fn shutdown(&mut self) -> Result<()> {
        self.stop.store(true, Ordering::Release);
        let remote = self
            .remote
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(mut remote) = remote {
            remote.shutdown();
        }
        if self
            .worker
            .take()
            .is_some_and(|worker| worker.join().is_err())
        {
            return Err(eyre!("Linux dictation worker panicked"));
        }
        Ok(())
    }
}

impl Drop for OutputWorker {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Holds a shortcut release that arrived past `MINIMUM_HOLD_DURATION` while an
/// AirPods hardware pre-roll burst is still in flight (~350–450 ms after press)
/// so short utterances buffered on the earbuds are transcribed instead of
/// discarded.
pub(super) struct PendingRelease {
    pub(super) released_at: CaptureInstant,
    pub(super) deadline: Instant,
    pub(super) print: Option<PrintReply>,
    pub(super) stop_phrase: Option<String>,
}

impl PendingRelease {
    pub(super) fn try_hold(
        pressed_at: Option<CaptureInstant>,
        released_at: CaptureInstant,
        now: Instant,
        expects_pre_roll: bool,
        print: Option<PrintReply>,
        stop_phrase: Option<String>,
    ) -> std::result::Result<Self, Option<PrintReply>> {
        if expects_pre_roll
            && pressed_at.is_some_and(|p| released_at.duration_since(p) >= MINIMUM_HOLD_DURATION)
        {
            Ok(Self {
                released_at,
                deadline: now + PENDING_RELEASE_TIMEOUT,
                print,
                stop_phrase,
            })
        } else {
            Err(print)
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

/// Starts a cold `/dictations` capture after a hardware pre-roll burst has been
/// ingested so audio spoken after the API call arrived is kept while pre-call
/// ring buffer audio is excluded.
pub(super) fn start_service_capture_after_burst(
    capture: &mut DictationCapture,
    service: &mut ServiceDictations,
    suppressor: &crate::linux::audio_control::AudioSuppressor,
    started_at: CaptureInstant,
    sample_rate: u32,
) {
    capture.start_programmatic_from(started_at);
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

/// Streams the recording capture on the local model unless a client's
/// Console-pinned dictation owns it. Console is whole-clip: starting the local
/// stream here would load and warm a model the request never uses, and publish
/// live words the capture never asked for.
pub(super) fn stream_when_local(
    capture: &mut DictationCapture,
    engine: &TranscriptionEngine,
    toggle: bool,
    console_pinned: bool,
) {
    if !console_pinned {
        stream_when_due(capture, engine, toggle);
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
    let error = error.into();
    if error.starts_with("Remote transcription") {
        crate::rune_ui::live_text::show_failure(&error);
    }
    events.dictation(DictationPhase::Failed(error), "")?;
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
    if busy {
        linger.clear();
        return Ok(());
    }
    if release_while_idle && !input.is_active() {
        return Ok(());
    }
    let idle_airpods = crate::linux::airpods::idle_target(settings, device);
    let close_doap = input.has_hardware_pre_roll() || idle_airpods.is_some();
    if input.is_active()
        && (close_doap || (release_while_idle && linger.may_close(Instant::now(), false)))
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
    } else if !release_while_idle && idle_airpods.is_none() && !input.is_active() {
        input.request_open();
    }
    Ok(())
}

/// A release whose capture is still collecting its post-release tail.
pub(super) struct Finishing {
    pub(super) release: ReleaseWait,
    pub(super) context: crate::linux::context::PendingContext,
    pub(super) ocr: crate::dictation::ocr_capture::OcrCapture,
    pub(super) print: Option<PrintReply>,
    pub(super) flavour: crate::dictation::DictationFlavour,
    /// A shortcut, not a `hex dictation` command, started the capture.
    pub(super) by_shortcut: bool,
    pub(super) released: Instant,
    /// Labs › Stop phrase: the words that ended this capture, when they did.
    pub(super) stop_phrase: Option<String>,
    pub(super) remote: Option<crate::transcription::remote::RemoteCapture>,
}

/// Starts collecting a release's tail. A release that will be transcribed
/// is announced at once rather than after its tail; a short tap is discarded
/// on its release alone, needs no tail, and stays silent.
///
/// The release restores any muted output before playing the stop tone so it is
/// heard while the tail is still captured. The silence gate ignores the tail,
/// so the tone itself never makes a silent clip transcribe.
pub(super) fn begin_finishing(
    capture: &DictationCapture,
    ended_at: CaptureInstant,
    print: Option<PrintReply>,
    announce: impl FnOnce(),
) -> Finishing {
    let release = ReleaseWait::new(capture, ended_at);
    if release.waits() {
        announce();
    }
    Finishing {
        release,
        context: Default::default(),
        ocr: Default::default(),
        print,
        flavour: crate::dictation::DictationFlavour::Normal,
        by_shortcut: false,
        released: Instant::now(),
        stop_phrase: None,
        remote: None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn enter_finishing(
    capture: &mut DictationCapture,
    settings: &AppSettings,
    suppressor: &crate::linux::audio_control::AudioSuppressor,
    released_at: CaptureInstant,
    flavour: crate::dictation::DictationFlavour,
    by_shortcut: bool,
    print: Option<PrintReply>,
    stop_phrase: Option<String>,
) -> Finishing {
    capture.limit_stream_to(released_at, POST_RELEASE_TAIL);
    Finishing {
        flavour,
        by_shortcut,
        context: if capture.would_transcribe(released_at) {
            crate::linux::context::begin_capture(
                !flavour.raw()
                    && (crate::dictation::modes::uses_page(&settings.dictation_processing)
                        || settings.labs.voice_prompt),
            )
        } else {
            Default::default()
        },
        ocr: Default::default(),
        stop_phrase,
        ..begin_finishing(capture, released_at, print, || {
            suppressor.restore_then(feedback::deferred_stop())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_release_holds_only_intentional_hardware_preroll_captures() {
        let t0 = CaptureInstant::from_nanos(10_000_000_000);
        let now = Instant::now();

        // Short tap (< 300 ms) is rejected immediately even with hardware pre-roll.
        assert!(
            PendingRelease::try_hold(
                Some(t0),
                t0 + Duration::from_millis(250),
                now,
                true,
                None,
                None,
            )
            .is_err()
        );

        // Non-hardware-pre-roll microphone is rejected immediately even past 300 ms.
        assert!(
            PendingRelease::try_hold(
                Some(t0),
                t0 + Duration::from_millis(350),
                now,
                false,
                None,
                None,
            )
            .is_err()
        );

        // Intentional hold (>= 300 ms) on hardware pre-roll is held until the burst arrives.
        let held = PendingRelease::try_hold(
            Some(t0),
            t0 + Duration::from_millis(350),
            now,
            true,
            None,
            Some("over and out".into()),
        )
        .unwrap_or_else(|_| panic!("expected held pending release"));
        assert_eq!(held.released_at, t0 + Duration::from_millis(350));
        assert_eq!(held.deadline, now + PENDING_RELEASE_TIMEOUT);
        assert_eq!(held.stop_phrase.as_deref(), Some("over and out"));
    }

    #[test]
    fn programmatic_burst_start_excludes_pre_call_audio_while_keeping_post_call_samples() {
        let mut capture = DictationCapture::new(16_000);
        let call_at = CaptureInstant::from_nanos(10_000_000_000);
        let burst_through = call_at + Duration::from_millis(380);
        // Simulate a 63-frame (1.26 s = 20,160-sample) AirPods hardware pre-roll burst:
        // first 0.88 s (14,080 samples) occurred before `/dictations` arrived (`0.1`),
        // final 0.38 s (6,080 samples) occurred while DoAP was opening (`0.6`).
        let mut burst = vec![0.1_f32; 14_080];
        burst.extend(std::iter::repeat_n(0.6_f32, 6_080));

        capture.ingest(&burst, burst_through);
        capture.start_programmatic_from(call_at);

        let recorded = capture.recorded_from(0);
        assert!(
            recorded.len().abs_diff(6_080) <= 2,
            "expected ~6,080 post-call samples, got {}",
            recorded.len()
        );
        assert!(recorded.iter().all(|&s| (s - 0.6).abs() < 1e-5));
    }
}
