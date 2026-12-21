//! Dedicated audio-only ScreenCaptureKit source for HUD system audio. It is
//! opened only while system audio is enabled (preview or live toggle) and
//! stopped synchronously on disable/finish; the movie stream keeps audio off
//! in v15 so there is a single system-audio capture. Real PCM buffers are
//! decoded to interleaved stereo f32 with their host-clock timestamps.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;

use screencapturekit::prelude::*;
use screencapturekit::stream::delegate_trait::ErrorHandler;

use crate::audio::{CaptureInstant, duration_for_frames};
use crate::rune_ui::capture_capsule::hud::contract::HudError;

use super::model::{ERR_SYSTEM_OPEN, ERR_SYSTEM_STOPPED};

pub(super) enum SystemEvent {
    Chunk {
        /// Interleaved stereo (L, R) PCM samples.
        samples: Vec<f32>,
        sample_rate: u32,
        captured_through: CaptureInstant,
    },
    Failed(HudError),
}

pub(super) struct SystemCapture {
    stream: SCStream,
    handler: usize,
    stopping: Arc<AtomicBool>,
    failure: Arc<AtomicBool>,
}

impl SystemCapture {
    pub(super) fn start(events: SyncSender<SystemEvent>) -> Result<Self, HudError> {
        let content = SCShareableContent::get().map_err(|_| system_error())?;
        let display = content
            .displays()
            .into_iter()
            .next()
            .ok_or_else(system_error)?;
        let filter = SCContentFilter::create()
            .with_display(&display)
            .with_excluding_windows(&[])
            .build()
            .map_err(|_| system_error())?;
        let config = SCStreamConfiguration::new()
            .with_width(2)
            .with_height(2)
            .with_captures_audio(true)
            .with_excludes_current_process_audio(true)
            .with_sample_rate(48_000_i32)
            .with_channel_count(2_i32);
        let stopping = Arc::new(AtomicBool::new(false));
        let failure = Arc::new(AtomicBool::new(false));
        let error_stopping = Arc::clone(&stopping);
        let error_failure = Arc::clone(&failure);
        let error_events = events.clone();
        let delegate = ErrorHandler::new(move |_error| {
            if error_stopping.load(Ordering::Acquire) {
                return;
            }
            error_failure.store(true, Ordering::Release);
            let _ = error_events.try_send(SystemEvent::Failed(ERR_SYSTEM_STOPPED.clone()));
        });
        let mut stream =
            SCStream::new_with_delegate(&filter, &config, delegate).map_err(|_| system_error())?;
        let callback_events = events;
        let handler = stream
            .add_output_handler(
                move |sample: CMSampleBuffer, _| {
                    let Some(decoded) = decode_stereo(&sample) else {
                        // A malformed/unsupported buffer is a real gap; no
                        // synthesized samples or levels replace it.
                        return;
                    };
                    let Some(captured_through) =
                        captured_through(&sample, decoded.frames, decoded.sample_rate)
                    else {
                        return;
                    };
                    let _ = callback_events.try_send(SystemEvent::Chunk {
                        samples: decoded.samples,
                        sample_rate: decoded.sample_rate,
                        captured_through,
                    });
                },
                SCStreamOutputType::Audio,
            )
            .map_err(|_| system_error())?;
        if stream.start_capture().is_err() {
            let _ = stream.remove_output_handler(handler, SCStreamOutputType::Audio);
            let _ = stream.stop_capture();
            return Err(system_error());
        }
        Ok(Self {
            stream,
            handler,
            stopping,
            failure,
        })
    }

    /// Whether the stream delegate reported an unexpected stop that may not
    /// have fit in the bounded event queue.
    pub(super) fn failed(&self) -> bool {
        self.failure.load(Ordering::Acquire)
    }

    /// Stops callbacks and the stream synchronously before returning.
    pub(super) fn stop(mut self) {
        self.stopping.store(true, Ordering::Release);
        let _ = self
            .stream
            .remove_output_handler(self.handler, SCStreamOutputType::Audio);
        let _ = self.stream.stop_capture();
    }
}

fn system_error() -> HudError {
    tracing::warn!(
        code = "hud_audio_system_open_failed",
        "could not start computer audio capture"
    );
    ERR_SYSTEM_OPEN.clone()
}

struct Decoded {
    samples: Vec<f32>,
    frames: u32,
    sample_rate: u32,
}

fn captured_through(
    sample: &CMSampleBuffer,
    frames: u32,
    sample_rate: u32,
) -> Option<CaptureInstant> {
    let time = sample.presentation_timestamp();
    if !time.is_valid()
        || time.is_indefinite()
        || time.is_positive_infinity()
        || time.is_negative_infinity()
    {
        return None;
    }
    let seconds = time.as_seconds()?;
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let nanos = (seconds * 1_000_000_000.0).round() as u64;
    let frames = usize::try_from(frames).ok()?;
    CaptureInstant::from_nanos(nanos).checked_add(duration_for_frames(frames, sample_rate))
}

fn decode_stereo(sample: &CMSampleBuffer) -> Option<Decoded> {
    let format = sample.format_description()?;
    if format.audio_is_big_endian() {
        return None;
    }
    let channels = format.audio_channel_count()? as usize;
    if channels == 0 {
        return None;
    }
    let bytes_per_frame = format.audio_bytes_per_frame()? as usize;
    let bits_per_channel = format.audio_bits_per_channel()?;
    let flags = format.audio_format_flags()?;
    let frames = usize::try_from(sample.num_samples()).ok()?;
    if frames == 0 {
        return None;
    }
    let buffers = sample.audio_buffer_list().ok()?;
    let planar = flags & (1 << 5) != 0 || (buffers.num_buffers() == channels && channels > 1);
    let bytes_per_sample = if planar {
        bytes_per_frame
    } else {
        bytes_per_frame.checked_div(channels)?
    };
    if bytes_per_sample == 0 {
        return None;
    }
    let mut stereo = Vec::with_capacity(frames.saturating_mul(2));
    if planar {
        let mut channel_samples = Vec::new();
        for index in 0..channels.min(buffers.num_buffers()) {
            let Some(buffer) = buffers.get(index) else {
                break;
            };
            let decoded = decode_samples(
                buffer.data(),
                frames,
                bytes_per_sample,
                bits_per_channel,
                flags,
            )?;
            channel_samples.push(decoded);
        }
        let first = channel_samples.first()?;
        for frame in 0..frames {
            let left = first[frame];
            let right = channel_samples.get(1).map_or(left, |ch| ch[frame]);
            stereo.push(left);
            stereo.push(right);
        }
    } else {
        let buffer = buffers.get(0)?;
        let available_channels = usize::try_from(buffer.number_channels).ok()?.max(1);
        let samples = decode_samples(
            buffer.data(),
            frames.checked_mul(available_channels)?,
            bytes_per_sample,
            bits_per_channel,
            flags,
        )?;
        for frame in samples.chunks_exact(available_channels) {
            let left = frame[0];
            let right = if available_channels > 1 {
                frame[1]
            } else {
                left
            };
            stereo.push(left);
            stereo.push(right);
        }
    }
    let sample_rate = format.audio_sample_rate()?.round() as u32;
    if sample_rate == 0 {
        return None;
    }
    let frames = u32::try_from(frames).ok()?;
    Some(Decoded {
        samples: stereo,
        frames,
        sample_rate,
    })
}

fn decode_samples(
    bytes: &[u8],
    samples: usize,
    bytes_per_sample: usize,
    bits_per_channel: u32,
    flags: u32,
) -> Option<Vec<f32>> {
    if bytes_per_sample == 0 {
        return None;
    }
    let required = samples.checked_mul(bytes_per_sample)?;
    if bytes.len() < required {
        return None;
    }
    let is_float = flags & 1 != 0;
    let is_signed_integer = flags & 4 != 0;
    bytes[..required]
        .chunks_exact(bytes_per_sample)
        .map(
            |sample| match (is_float, is_signed_integer, bytes_per_sample) {
                (true, _, 4) => Some(f32::from_le_bytes(sample.try_into().ok()?)),
                (_, true, 2) => {
                    Some(f32::from(i16::from_le_bytes(sample.try_into().ok()?)) / 32_768.0)
                }
                (_, true, 3) => {
                    let raw = i32::from_le_bytes([
                        sample[0],
                        sample[1],
                        sample[2],
                        if sample[2] & 0x80 == 0 { 0 } else { 0xff },
                    ]);
                    Some(raw as f32 / 8_388_608.0)
                }
                (_, true, 4) if bits_per_channel <= 32 => {
                    Some(i32::from_le_bytes(sample.try_into().ok()?) as f32 / 2_147_483_648.0)
                }
                _ => None,
            },
        )
        .collect()
}
