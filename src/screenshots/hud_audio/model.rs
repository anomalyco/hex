//! Shared data for the recording HUD's audio capture: channels, finished
//! track descriptions, queue bounds, and stable error keys.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::Duration;

use crate::audio::CaptureInstant;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudError, HudInputChannel, HudMeterChannel, HudStatus,
};

/// The private bundle sidecar describing captured HUD audio files.
pub(super) const SIDECAR_NAME: &str = "hud_audio.json";
/// Native-rate microphone PCM16 mono WAV, sample 0 at the take anchor.
pub(super) const MIC_FILE_NAME: &str = "mic.wav";
/// Padded 48 kHz stereo PCM16 WAV, sample 0 at the take anchor.
pub(super) const SYSTEM_FILE_NAME: &str = "system.wav";
pub(super) const SYSTEM_SAMPLE_RATE: u32 = 48_000;
pub(super) const SYSTEM_CHANNELS: u16 = 2;
pub(super) const MIC_CHANNELS: u16 = 1;

/// Bounded queues shared by the preview and live capture paths.
pub(super) const MIX_SINK_CAPACITY: usize = 256;
pub(super) const SOURCE_QUEUE_CAPACITY: usize = 256;
pub(super) const COMMAND_QUEUE_CAPACITY: usize = 16;
pub(super) const PENDING_NOTICES_LIMIT: usize = 16;
pub(super) const LEVEL_TICK_NS: u64 = 140_000_000;
pub(super) const LEVEL_FRESH_NS: u64 = 250_000_000;
pub(super) const LOOP_POLL: Duration = Duration::from_millis(10);
pub(super) const ACK_TIMEOUT: Duration = Duration::from_secs(4);
pub(super) const FINISH_TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const PREVIEW_STOP_TIMEOUT: Duration = Duration::from_secs(3);

// ─── Stable errors ───────────────────────────────────────────────────────────
// `code` is machine-readable; `message_key` is interface-language source copy
// for `desktop::i18n::tr`, never captured content or a device name.

pub(super) const ERR_NO_MIC: HudError =
    HudError::new("audio_no_microphone", "No microphone is selected");
pub(super) const ERR_MIC_OPEN: HudError =
    HudError::new("audio_mic_unavailable", "The microphone couldn't start");
pub(super) const ERR_MIC_LOST: HudError =
    HudError::new("audio_mic_disconnected", "The microphone disconnected");
pub(super) const ERR_MIC_FORMAT: HudError =
    HudError::new("audio_mic_format_changed", "The microphone format changed");
pub(super) const ERR_SYSTEM_OPEN: HudError =
    HudError::new("audio_system_unavailable", "Computer audio couldn't start");
pub(super) const ERR_SYSTEM_STOPPED: HudError =
    HudError::new("audio_system_stopped", "Computer audio stopped");
pub(super) const ERR_FORMAT: HudError =
    HudError::new("audio_format_changed", "The audio format changed");
pub(super) const ERR_IO: HudError = HudError::new("audio_io_failed", "The audio couldn't be saved");
pub(super) const ERR_BUSY: HudError = HudError::new("audio_busy", "The recording input is busy");
pub(super) const ERR_TIMEOUT: HudError =
    HudError::new("audio_timeout", "The recording input did not respond");
pub(super) const ERR_WORKER_STOPPED: HudError =
    HudError::new("audio_worker_stopped", "The recording input stopped");
pub(super) const ERR_NOT_AUDIO: HudError =
    HudError::new("audio_not_audio", "That input is not audio");

// ─── Microphone source resolution ────────────────────────────────────────────

/// Where a live HUD recording keeps its microphone, resolved once at Start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MicSource {
    /// No microphone hardware is selected and the take started with it on.
    None,
    /// Share dictation's timeline over its bounded capture sink.
    Dictation,
    /// Open this exact named input for the take only.
    Device(String),
}

impl MicSource {
    /// Mirrors `capture_host::microphone::Choice::of`: `none` is no
    /// microphone; empty, `default`, or the currently open dictation device
    /// share dictation's timeline; anything else opens its exact named input.
    pub(super) fn resolve(setting: &str, dictation_device: Option<&str>) -> Self {
        use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
        let setting = setting.trim();
        if setting.eq_ignore_ascii_case(RECORD_MICROPHONE_NONE) {
            Self::None
        } else if setting.is_empty()
            || setting.eq_ignore_ascii_case(RECORD_MICROPHONE_DEFAULT)
            || dictation_device.is_some_and(|name| name == setting)
        {
            Self::Dictation
        } else {
            Self::Device(setting.to_owned())
        }
    }

    /// Live take resolution: an initially-off microphone with no saved device
    /// (`none`) resolves to the default selected/available input so an explicit
    /// toggle-on can capture. Named devices stay exact: a missing named device
    /// never falls back to the default or dictation's device.
    pub(super) fn resolve_live(
        setting: &str,
        dictation_device: Option<&str>,
        microphone_on: bool,
    ) -> Self {
        match (microphone_on, Self::resolve(setting, dictation_device)) {
            (false, Self::None) => Self::Dictation,
            (_, resolved) => resolved,
        }
    }

    pub(super) fn is_dictation(&self) -> bool {
        matches!(self, Self::Dictation)
    }
}

/// Channel states shared between the caller handle and the capture thread.
#[derive(Default)]
pub(super) struct LiveFlags {
    microphone: AtomicBool,
    system: AtomicBool,
    /// Exact take stop instant set by the listener before releasing the shared
    /// dictation sink; the worker bounds both tracks before draining.
    stop_ns: AtomicU64,
}

impl LiveFlags {
    pub(super) fn get(&self, channel: HudMeterChannel) -> bool {
        match channel {
            HudMeterChannel::Microphone => self.microphone.load(Ordering::Acquire),
            HudMeterChannel::SystemAudio => self.system.load(Ordering::Acquire),
        }
    }

    pub(super) fn set(&self, channel: HudMeterChannel, on: bool) {
        match channel {
            HudMeterChannel::Microphone => self.microphone.store(on, Ordering::Release),
            HudMeterChannel::SystemAudio => self.system.store(on, Ordering::Release),
        }
    }

    pub(super) fn stop_at(&self, at: CaptureInstant) {
        self.stop_ns.store(at.as_nanos(), Ordering::Release);
    }

    pub(super) fn stop_at_instant(&self) -> Option<CaptureInstant> {
        let ns = self.stop_ns.load(Ordering::Acquire);
        (ns != 0).then(|| CaptureInstant::from_nanos(ns))
    }
}

/// A gap of digital silence inside a padded audio file, in take-relative
/// milliseconds (frame 0 = the take anchor).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AudioGap {
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
}

/// One finalized HUD audio track on the take anchor clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FinishedTrack {
    pub(super) name: &'static str,
    pub(super) channel: HudMeterChannel,
    pub(super) sample_rate: u32,
    pub(super) channels: u16,
    /// Host-clock nanoseconds of frame 0 (the take anchor).
    pub(super) anchor_ns: u64,
    pub(super) duration_frames: u64,
    pub(super) gaps: Vec<AudioGap>,
}

/// Inputs for one live HUD take. Both channels start off unless the spec
/// turned them on at Record; no disabled input is opened.
pub(crate) struct LiveAudioConfig {
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
    /// Staging bundle directory receiving `mic.wav`, `system.wav` and the sidecar.
    pub(crate) bundle: PathBuf,
    /// Host-clock take anchor; frame 0 of every padded track.
    pub(crate) anchor: CaptureInstant,
    /// Settings vocabulary: `none`, `default`, or an exact device name.
    pub(crate) microphone: String,
    pub(crate) microphone_on: bool,
    pub(crate) system_audio_on: bool,
    /// Bounded status/level destination drained by the HUD controller.
    pub(crate) notices: SyncSender<HudStatus>,
}

/// Maps a live input channel to its metered audio channel; Camera is not audio.
pub(super) fn meter_channel(channel: HudInputChannel) -> Result<HudMeterChannel, HudError> {
    match channel {
        HudInputChannel::Microphone => Ok(HudMeterChannel::Microphone),
        HudInputChannel::SystemAudio => Ok(HudMeterChannel::SystemAudio),
        HudInputChannel::Camera => Err(ERR_NOT_AUDIO.clone()),
    }
}

/// Joins a capture thread with a deadline. Returns false when it did not stop
/// in time (the caller reports an error; the handle is detached).
pub(super) fn join_within(thread: std::thread::JoinHandle<()>, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while !thread.is_finished() {
        if std::time::Instant::now() >= deadline {
            tracing::warn!(
                code = "hud_audio_join_timeout",
                "audio capture did not stop in time"
            );
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let _ = thread.join();
    true
}
