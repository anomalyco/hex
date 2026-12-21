//! Setup-only real audio preview: meter-only microphone and system-audio
//! sources, independent five-bar peak frames, no samples saved anywhere, and
//! a synchronous stop that releases every input before returning. A disabled
//! input is never opened; shared dictation always prefers dictation's own
//! single real level and closes any meter-only input so it never duplicates.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::app_settings::{AppSettings, RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
use crate::audio::input_level;
use crate::audio::{AudioInput, AudioInputEvent, CaptureInstant};
use crate::rune_ui::capture_capsule::hud::contract::{
    HudError, HudInputChannel, HudLevelFrame, HudMeterChannel, HudPreviewConfig, HudStatus,
};

use super::meter::PeakMeter;
use super::model::{
    ERR_MIC_LOST, ERR_MIC_OPEN, ERR_SYSTEM_STOPPED, ERR_TIMEOUT, ERR_WORKER_STOPPED, LEVEL_TICK_NS,
    LOOP_POLL, PREVIEW_STOP_TIMEOUT, SOURCE_QUEUE_CAPACITY, join_within,
};
use super::notice::NoticeSender;
use super::system::{SystemCapture, SystemEvent};

/// Setup-only preview handle. `stop` closes every open input/stream and joins
/// the thread; dropping it does the same best-effort.
pub(crate) struct PreviewAudio {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PreviewAudio {
    /// Starts real metering for the inputs enabled in `config`. The preview
    /// thread opens only enabled inputs (never a disabled camera/mic/system);
    /// input failures arrive as fenced `HudStatus::Input` notices. The camera
    /// field is ignored here (camera preview is handled separately).
    pub(crate) fn start(
        session_id: u64,
        generation: u64,
        config: HudPreviewConfig,
        notices: SyncSender<HudStatus>,
    ) -> Result<Self, HudError> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("hex-hud-audio-preview".into())
            .spawn(move || preview_loop(session_id, generation, config, notices, thread_stop))
            .map_err(|_| {
                tracing::warn!(
                    code = "hud_audio_preview_spawn_failed",
                    "could not start audio preview"
                );
                ERR_WORKER_STOPPED.clone()
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }

    /// Synchronously closes meter inputs/streams and joins the preview
    /// thread before returning.
    pub(crate) fn stop(mut self) -> Result<(), HudError> {
        self.stop_inner()
    }

    fn stop_inner(&mut self) -> Result<(), HudError> {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            if join_within(thread, PREVIEW_STOP_TIMEOUT) {
                Ok(())
            } else {
                Err(ERR_TIMEOUT.clone())
            }
        } else {
            Ok(())
        }
    }
}

impl Drop for PreviewAudio {
    fn drop(&mut self) {
        let _ = self.stop_inner();
    }
}

fn input_off(
    session_id: u64,
    generation: u64,
    channel: HudInputChannel,
    reason: HudError,
) -> HudStatus {
    HudStatus::Input {
        session_id,
        generation,
        channel,
        on: false,
        reason: Some(reason),
    }
}

fn open_meter_input(
    dictation: bool,
    saved: Option<&str>,
    setting: &str,
) -> Result<AudioInput, HudError> {
    let opened = if dictation {
        crate::audio::open_dictation_input(saved)
    } else {
        crate::audio::open_named_input(setting)
    };
    opened.map_err(|_| {
        tracing::info!(
            code = "hud_audio_preview_mic_open_failed",
            "could not open preview microphone"
        );
        ERR_MIC_OPEN.clone()
    })
}

fn preview_loop(
    session_id: u64,
    generation: u64,
    config: HudPreviewConfig,
    notices_tx: SyncSender<HudStatus>,
    stop: Arc<AtomicBool>,
) {
    let mut notices = NoticeSender::new(notices_tx);
    let setting = config.microphone.trim().to_owned();
    let saved = AppSettings::read()
        .ok()
        .and_then(|settings| settings.microphone);
    let mic_none = setting.eq_ignore_ascii_case(RECORD_MICROPHONE_NONE);
    let dictation = setting.is_empty() || setting.eq_ignore_ascii_case(RECORD_MICROPHONE_DEFAULT);
    let shared_allowed = !mic_none && (dictation || saved.as_deref() == Some(setting.as_str()));

    let mut mic_input: Option<AudioInput> = None;
    let mut mic_meter: Option<PeakMeter> = None;
    let mut mic_shared_peak: Option<f32> = None;
    let mut mic_failed = false;

    let mut system: Option<(SystemCapture, Receiver<SystemEvent>)> = None;
    let mut system_meter: Option<PeakMeter> = None;
    let mut system_failed = false;
    if config.system_audio {
        let (tx, rx) = mpsc::sync_channel::<SystemEvent>(SOURCE_QUEUE_CAPACITY);
        match SystemCapture::start(tx) {
            Ok(capture) => {
                system = Some((capture, rx));
                system_meter = Some(PeakMeter::new(super::model::SYSTEM_SAMPLE_RATE));
            }
            Err(error) => {
                notices.push_status(input_off(
                    session_id,
                    generation,
                    HudInputChannel::SystemAudio,
                    error,
                ));
                system_failed = true;
            }
        }
    }

    let mut last_emit_ns: Option<u64> = None;
    while !stop.load(Ordering::Acquire) {
        // Microphone: share dictation's single real level when available,
        // otherwise open one meter-only input; close it as soon as dictation
        // takes the same device so two streams never meter it together.
        if !mic_none && !mic_failed {
            if shared_allowed {
                if let Some(peak) = input_level::recent() {
                    if mic_input.is_some() {
                        mic_input = None;
                        mic_meter = None;
                    }
                    mic_shared_peak = Some(peak);
                } else {
                    mic_shared_peak = None;
                    if mic_input.is_none() {
                        match open_meter_input(dictation, saved.as_deref(), &setting) {
                            Ok(input) => {
                                mic_meter = Some(PeakMeter::new(input.sample_rate));
                                mic_input = Some(input);
                            }
                            Err(error) => {
                                notices.push_status(input_off(
                                    session_id,
                                    generation,
                                    HudInputChannel::Microphone,
                                    error,
                                ));
                                mic_failed = true;
                            }
                        }
                    }
                }
            } else if mic_input.is_none() {
                match open_meter_input(dictation, saved.as_deref(), &setting) {
                    Ok(input) => {
                        mic_meter = Some(PeakMeter::new(input.sample_rate));
                        mic_input = Some(input);
                    }
                    Err(error) => {
                        notices.push_status(input_off(
                            session_id,
                            generation,
                            HudInputChannel::Microphone,
                            error,
                        ));
                        mic_failed = true;
                    }
                }
            }
            if let Some(input) = &mic_input {
                let mut failed = false;
                loop {
                    match input.recv_timeout(Duration::ZERO) {
                        AudioInputEvent::Chunk {
                            samples,
                            captured_through,
                        } => {
                            if let Some(meter) = &mut mic_meter {
                                meter.push_mono(
                                    &samples,
                                    input.sample_rate,
                                    captured_through.as_nanos(),
                                );
                            }
                        }
                        AudioInputEvent::Timeout => break,
                        AudioInputEvent::StreamFailed(_) | AudioInputEvent::StreamReconfigured => {
                            failed = true;
                            break;
                        }
                    }
                }
                if failed {
                    mic_input = None;
                    mic_meter = None;
                    mic_shared_peak = None;
                    notices.push_status(input_off(
                        session_id,
                        generation,
                        HudInputChannel::Microphone,
                        ERR_MIC_LOST.clone(),
                    ));
                    mic_failed = true;
                }
            }
        }

        // System audio: real PCM only from the dedicated audio-only stream.
        let mut system_failure: Option<HudError> = None;
        if let Some((capture, rx)) = &system {
            loop {
                match rx.try_recv() {
                    Ok(SystemEvent::Chunk {
                        samples,
                        sample_rate,
                        captured_through,
                    }) => {
                        if let Some(meter) = &mut system_meter {
                            meter.push_stereo(&samples, sample_rate, captured_through.as_nanos());
                        }
                    }
                    Ok(SystemEvent::Failed(error)) => {
                        system_failure = Some(error);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        if !system_failed {
                            system_failure = Some(ERR_SYSTEM_STOPPED.clone());
                        }
                        break;
                    }
                }
            }
            if system_failure.is_none() && !system_failed && capture.failed() {
                system_failure = Some(ERR_SYSTEM_STOPPED.clone());
            }
        }
        if let Some(error) = system_failure {
            if let Some((capture, rx)) = system.take() {
                drop(rx);
                capture.stop();
            }
            system_meter = None;
            if !system_failed {
                notices.push_status(input_off(
                    session_id,
                    generation,
                    HudInputChannel::SystemAudio,
                    error,
                ));
                system_failed = true;
            }
        }

        let now_ns = CaptureInstant::now().as_nanos();
        if last_emit_ns.is_none_or(|last| now_ns.saturating_sub(last) >= LEVEL_TICK_NS) {
            last_emit_ns = Some(now_ns);
            if !mic_none && !mic_failed {
                if let Some(peak) = mic_shared_peak {
                    let level = peak.clamp(0.0, 1.0);
                    notices.push_level(HudLevelFrame {
                        session_id,
                        generation,
                        channel: HudMeterChannel::Microphone,
                        peaks: [level; 5],
                        host_ns: now_ns,
                    });
                } else if let Some(meter) = &mic_meter {
                    notices.push_level(HudLevelFrame {
                        session_id,
                        generation,
                        channel: HudMeterChannel::Microphone,
                        peaks: meter.peaks(now_ns),
                        host_ns: now_ns,
                    });
                }
            }
            if !system_failed && let Some(meter) = &system_meter {
                notices.push_level(HudLevelFrame {
                    session_id,
                    generation,
                    channel: HudMeterChannel::SystemAudio,
                    peaks: meter.peaks(now_ns),
                    host_ns: now_ns,
                });
            }
        }
        notices.flush_pending();
        thread::sleep(LOOP_POLL);
    }

    drop(mic_input.take());
    if let Some((capture, rx)) = system.take() {
        drop(rx);
        capture.stop();
    }
}
