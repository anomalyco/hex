//! The feedback output stream: opening it, and the fault its error callback
//! records for the playback worker.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use color_eyre::eyre::{Result, WrapErr, eyre};
use rodio::cpal::BufferSize;
use rodio::{DeviceSinkBuilder, MixerDeviceSink};

use super::{OUTPUT_BUFFER_FRAMES, audio_output_disabled};

/// One opened output and the fault its stream error callback records. The
/// callback may run on a CoreAudio thread, so it only stores the fault. The
/// fault is per sink: a late error from a dropped sink must never close a
/// newer one.
pub(super) struct Opened<S> {
    pub(super) sink: S,
    pub(super) failed: Arc<StreamFault>,
}

/// The first fatal error kind a stream reported, as a lock-free code (zero
/// while the stream is healthy), so the playback worker can log what failed
/// without the error callback logging or allocating.
#[derive(Default)]
pub(super) struct StreamFault(AtomicU8);

impl StreamFault {
    /// Keeps the first fault: a later error from the same broken stream must
    /// not hide what broke it.
    pub(super) fn record(&self, kind: rodio::cpal::ErrorKind) {
        let _ = self.0.compare_exchange(
            0,
            stream_fault_code(kind),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    pub(super) fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    /// Clears the fault and names the error kind it held.
    pub(super) fn take(&self) -> Option<&'static str> {
        stream_fault_name(self.0.swap(0, Ordering::AcqRel))
    }
}

fn stream_fault_code(kind: rodio::cpal::ErrorKind) -> u8 {
    use rodio::cpal::ErrorKind;
    match kind {
        ErrorKind::DeviceBusy => 1,
        ErrorKind::DeviceNotAvailable => 2,
        ErrorKind::HostUnavailable => 3,
        ErrorKind::InvalidInput => 4,
        ErrorKind::PermissionDenied => 5,
        ErrorKind::RealtimeDenied => 6,
        ErrorKind::ResourceExhausted => 7,
        ErrorKind::StreamInvalidated => 8,
        ErrorKind::UnsupportedConfig => 9,
        ErrorKind::UnsupportedOperation => 10,
        ErrorKind::BackendError => 11,
        ErrorKind::Xrun => 12,
        ErrorKind::DeviceChanged => 13,
        _ => 14,
    }
}

fn stream_fault_name(code: u8) -> Option<&'static str> {
    Some(match code {
        0 => return None,
        1 => "device_busy",
        2 => "device_not_available",
        3 => "host_unavailable",
        4 => "invalid_input",
        5 => "permission_denied",
        6 => "realtime_denied",
        7 => "resource_exhausted",
        8 => "stream_invalidated",
        9 => "unsupported_config",
        10 => "unsupported_operation",
        11 => "backend_error",
        12 => "xrun",
        13 => "device_changed",
        _ => "other",
    })
}

/// Whether a stream error leaves the output unusable. An underrun or overrun
/// is a glitch on a stream that keeps running. A default-output change is only
/// safe on macOS, where cpal reports `DeviceChanged` after the default-output
/// unit has already rerouted the stream. On Windows Hex opens one of the
/// listed devices, never the default-output handle, so a default change never
/// invalidates this stream; a removed device arrives as `DeviceNotAvailable`
/// and drops the sink for a cold reopen at the next tone. Other kinds are
/// treated as an output that may no longer work, at the same cost.
pub(super) fn stream_error_is_fatal(kind: rodio::cpal::ErrorKind) -> bool {
    !matches!(
        kind,
        rodio::cpal::ErrorKind::Xrun | rodio::cpal::ErrorKind::DeviceChanged
    )
}

/// The stream error callback. It may run on a CoreAudio thread, so it only
/// records a fatal error's kind in `failed`: no logging, allocation, or locks.
/// The playback worker reads the fault, drops the sink, and logs once from
/// its own thread.
pub(super) fn fatal_error_callback(
    failed: Arc<StreamFault>,
) -> impl FnMut(rodio::cpal::Error) + Send + 'static {
    move |error: rodio::cpal::Error| {
        if stream_error_is_fatal(error.kind()) {
            failed.record(error.kind());
        }
    }
}

pub(super) fn open_output() -> Result<Opened<MixerDeviceSink>> {
    if audio_output_disabled() {
        return Err(eyre!("audio output is disabled"));
    }
    open_output_device()
}

/// Tones open the resolved default output or another listed output, never
/// cpal's default handle: the handle's default-device monitor leaves Windows
/// thread-pool threads STA, which later fails every default-handle activation
/// in the process (`audio::default_endpoint`), including during the Bluetooth
/// churn that opens this path.
#[cfg(target_os = "windows")]
pub(super) fn open_output_device() -> Result<Opened<MixerDeviceSink>> {
    let mut last_error = eyre!("no audio output device is available");
    for device in crate::audio::default_output_candidates() {
        // A fresh fault per attempt keeps a late error from a failed open from
        // closing a later sink.
        let failed = Arc::new(StreamFault::default());
        match open_listed_output(device, failed) {
            Ok(mut opened) => {
                opened.sink.log_on_drop(false);
                return Ok(opened);
            }
            Err(error) => {
                tracing::debug!(%error, "a listed audio output would not open; trying the next");
                last_error = error;
            }
        }
    }
    Err(last_error)
}

/// Opens one of cpal's output devices with the tone buffer and the sink's
/// fault.
#[cfg(target_os = "windows")]
fn open_listed_output(
    device: rodio::cpal::Device,
    failed: Arc<StreamFault>,
) -> Result<Opened<MixerDeviceSink>> {
    DeviceSinkBuilder::from_device(device)
        .and_then(|builder| {
            builder
                .with_buffer_size(BufferSize::Fixed(OUTPUT_BUFFER_FRAMES))
                .with_error_callback(fatal_error_callback(failed.clone()))
                .open_stream()
        })
        .map(|sink| Opened { sink, failed })
        .wrap_err("could not open the audio output")
}

#[cfg(not(target_os = "windows"))]
pub(super) fn open_output_device() -> Result<Opened<MixerDeviceSink>> {
    let failed = Arc::new(StreamFault::default());
    let mut opened = DeviceSinkBuilder::from_default_device()
        .and_then(|builder| {
            builder
                .with_buffer_size(BufferSize::Fixed(OUTPUT_BUFFER_FRAMES))
                .with_error_callback(fatal_error_callback(failed.clone()))
                .open_stream()
                .map(|sink| Opened {
                    sink,
                    failed: failed.clone(),
                })
        })
        // rodio's all-device fallback (`open_default_sink`) takes no error
        // callback, so a sink opened there keeps rodio's default callback and
        // never flags a failure.
        .or_else(|_| {
            DeviceSinkBuilder::open_default_sink().map(|sink| Opened {
                sink,
                failed: Arc::new(StreamFault::default()),
            })
        })
        .wrap_err("could not open the audio output")?;
    opened.sink.log_on_drop(false);
    Ok(opened)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error callback keeps the first fatal kind so the worker can log
    /// what broke the stream, and ignores glitches the stream survives.
    #[test]
    fn a_stream_fault_names_the_first_fatal_error() {
        use rodio::cpal::{Error, ErrorKind};
        let fault = Arc::new(StreamFault::default());
        let mut callback = fatal_error_callback(fault.clone());
        callback(Error::from(ErrorKind::Xrun));
        assert!(!fault.is_set(), "an underrun keeps the stream");
        callback(Error::from(ErrorKind::StreamInvalidated));
        callback(Error::from(ErrorKind::DeviceNotAvailable));
        assert_eq!(fault.take(), Some("stream_invalidated"));
        assert_eq!(fault.take(), None, "taking the fault clears it");
        callback(Error::from(ErrorKind::Other));
        assert_eq!(fault.take(), Some("other"));
    }
}
