//! Padded PCM16 WAV timeline for HUD audio: frame 0 is the take anchor, real
//! captured samples are trimmed to enabled host-time windows on the frame grid,
//! and every disabled/open/dropped span is explicit digital silence. Nothing
//! is written for a channel that never delivered audio.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hound::{SampleFormat, WavSpec, WavWriter};
use scrawl_capture::audio::pcm16;

use crate::audio::CaptureInstant;
use crate::rune_ui::capture_capsule::hud::contract::{HudError, HudMeterChannel};

use super::model::{AudioGap, ERR_BUSY, ERR_FORMAT, ERR_IO, FinishedTrack};

const HEADER_FLUSH_EVERY: Duration = Duration::from_secs(5);
const SILENCE_BLOCK_FRAMES: u64 = 4_096;

/// One channel's contiguous padded WAV. Created lazily on disk on the first
/// real frame kept; `begin`/`begin_close`/`end` bound which captured frames
/// are real and all other frames in [anchor, stop] are digital silence.
pub(super) struct PaddedTrack {
    path: PathBuf,
    name: &'static str,
    channel: HudMeterChannel,
    channels: u16,
    anchor: CaptureInstant,
    rate: Option<u32>,
    writer: Option<WavWriter<BufWriter<File>>>,
    cursor_frames: u64,
    gaps: Vec<AudioGap>,
    last_flush: Instant,
    enabled: bool,
    since: Option<CaptureInstant>,
    until: Option<CaptureInstant>,
}

impl PaddedTrack {
    pub(super) fn new(
        path: PathBuf,
        name: &'static str,
        channel: HudMeterChannel,
        channels: u16,
        anchor: CaptureInstant,
    ) -> Self {
        Self {
            path,
            name,
            channel,
            channels,
            anchor,
            rate: None,
            writer: None,
            cursor_frames: 0,
            gaps: Vec::new(),
            last_flush: Instant::now(),
            enabled: false,
            since: None,
            until: None,
        }
    }

    pub(super) fn locked_rate(&self) -> Option<u32> {
        self.rate
    }

    /// Opens an enabled host-time window at `at`.
    pub(super) fn begin(&mut self, at: CaptureInstant) -> Result<(), HudError> {
        if self.enabled {
            return Err(ERR_BUSY.clone());
        }
        self.enabled = true;
        self.since = Some(at);
        self.until = None;
        Ok(())
    }

    /// Stops accepting real frames after `at`; frames up to `at` already
    /// queued may still be pushed before `end(at)`.
    pub(super) fn begin_close(&mut self, at: CaptureInstant) {
        if !self.enabled {
            return;
        }
        self.until = Some(match self.until {
            Some(existing) if existing < at => existing,
            _ => at,
        });
    }

    /// Feeds one real captured PCM chunk (mono mic or interleaved stereo
    /// system). Frames before the enabled window, after `begin_close`, or
    /// already written (overlap) are dropped; the gap before kept frames is
    /// filled with digital silence so every sample stays at its host time.
    pub(super) fn push(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        captured_through: CaptureInstant,
    ) -> Result<(), HudError> {
        if !self.enabled || sample_rate == 0 || self.channels == 0 {
            return Ok(());
        }
        let channels = usize::from(self.channels);
        let frames_in = samples.len() / channels;
        if frames_in == 0 {
            return Ok(());
        }
        if let Some(previous) = self.rate
            && previous != sample_rate
        {
            return Err(ERR_FORMAT.clone());
        }
        if self.rate.is_none() {
            self.rate = Some(sample_rate);
        }
        let chunk_end = frame_at(self.anchor, captured_through, sample_rate);
        let chunk_start = chunk_end.saturating_sub(frames_in as u64);
        let window_start = self
            .since
            .map(|at| frame_at(self.anchor, at, sample_rate))
            .unwrap_or(chunk_start);
        let window_end = self
            .until
            .map(|at| frame_at(self.anchor, at, sample_rate))
            .unwrap_or(u64::MAX);
        let keep_start = chunk_start.max(window_start).max(self.cursor_frames);
        let keep_end = chunk_end.min(window_end);
        if keep_start >= keep_end {
            return Ok(());
        }
        let first = usize::try_from(keep_start - chunk_start).unwrap_or(frames_in);
        let last = usize::try_from(keep_end - chunk_start)
            .unwrap_or(frames_in)
            .min(frames_in);
        if first >= last {
            return Ok(());
        }

        if self.writer.is_none() {
            self.writer = Some(open_private_wav(&self.path, sample_rate, self.channels)?);
            self.last_flush = Instant::now();
        }
        self.pad_to(keep_start, sample_rate)?;

        let flush_due = self.last_flush.elapsed() >= HEADER_FLUSH_EVERY;
        if let Some(writer) = self.writer.as_mut() {
            let start = first * channels;
            let end = last * channels;
            for value in &samples[start..end] {
                writer.write_sample(pcm16(*value)).map_err(|_| map_io())?;
            }
            if flush_due {
                writer.flush().map_err(|_| map_io())?;
            }
        }
        if flush_due {
            self.last_flush = Instant::now();
        }
        self.cursor_frames = keep_end;
        Ok(())
    }

    /// Closes the enabled window at `at`, padding the silence through `at`
    /// when the file already exists. The file stays open for a later enable.
    pub(super) fn end(&mut self, at: CaptureInstant) -> Result<(), HudError> {
        if !self.enabled {
            return Ok(());
        }
        let padded = if let Some(rate) = self.rate {
            let target = frame_at(self.anchor, at, rate);
            self.pad_to(target, rate)
        } else {
            Ok(())
        };
        let flushed = if let Some(writer) = self.writer.as_mut() {
            writer.flush().map_err(|_| map_io())
        } else {
            Ok(())
        };
        self.enabled = false;
        self.since = None;
        self.until = None;
        match padded {
            Err(error) => Err(error),
            Ok(()) => flushed,
        }
    }

    /// Finalizes the WAV at `stop_at` (padding a trailing silence tail for
    /// the take duration) and returns its description; `None` when no audio was
    /// ever written. A finalize error removes the partial file.
    pub(super) fn finish(
        &mut self,
        stop_at: CaptureInstant,
    ) -> Result<Option<FinishedTrack>, HudError> {
        if self.enabled {
            self.end(stop_at)?;
        } else if let (Some(rate), Some(_)) = (self.rate, self.writer.as_ref()) {
            let target = frame_at(self.anchor, stop_at, rate);
            self.pad_to(target, rate)?;
        }
        let Some(rate) = self.rate else {
            return Ok(None);
        };
        let Some(writer) = self.writer.take() else {
            return Ok(None);
        };
        if writer.finalize().is_err() {
            let _ = std::fs::remove_file(&self.path);
            return Err(map_io());
        }
        Ok(Some(FinishedTrack {
            name: self.name,
            channel: self.channel,
            sample_rate: rate,
            channels: self.channels,
            anchor_ns: self.anchor.as_nanos(),
            duration_frames: self.cursor_frames,
            gaps: std::mem::take(&mut self.gaps),
        }))
    }

    /// Stops and removes any file this track created (discard/shutdown).
    pub(super) fn discard(&mut self) {
        self.writer = None;
        let _ = std::fs::remove_file(&self.path);
        self.enabled = false;
        self.since = None;
        self.until = None;
        self.cursor_frames = 0;
        self.gaps.clear();
    }

    fn pad_to(&mut self, target_frame: u64, rate: u32) -> Result<(), HudError> {
        if target_frame <= self.cursor_frames || self.writer.is_none() {
            return Ok(());
        }
        let missing_frames = target_frame - self.cursor_frames;
        let start_ms = frames_to_ms(self.cursor_frames, rate);
        let end_ms = frames_to_ms(target_frame, rate);
        if self.cursor_frames > 0 && end_ms > start_ms {
            push_gap(&mut self.gaps, start_ms, end_ms);
        }
        if let Some(writer) = self.writer.as_mut() {
            write_silence(writer, missing_frames, self.channels)?;
        }
        self.cursor_frames = target_frame;
        Ok(())
    }
}

/// Nearest frame boundary at `rate` after `anchor` for host instant `at`.
/// Captured chunks and enable/close boundaries use the same rounding, so a
/// chunk of N frames on the frame grid stays exactly N frames.
pub(super) fn frame_at(anchor: CaptureInstant, at: CaptureInstant, rate: u32) -> u64 {
    if rate == 0 {
        return 0;
    }
    let nanos = u128::from(at.as_nanos().saturating_sub(anchor.as_nanos()));
    let scaled = nanos * u128::from(rate);
    let frames = (scaled + 500_000_000) / 1_000_000_000;
    u64::try_from(frames).unwrap_or(u64::MAX)
}

pub(super) fn frames_to_ms(frames: u64, rate: u32) -> u64 {
    if rate == 0 {
        return 0;
    }
    let millis = u128::from(frames) * 1_000 / u128::from(rate);
    u64::try_from(millis).unwrap_or(u64::MAX)
}

fn push_gap(gaps: &mut Vec<AudioGap>, start_ms: u64, end_ms: u64) {
    if end_ms <= start_ms {
        return;
    }
    if let Some(last) = gaps.last_mut()
        && start_ms <= last.end_ms
    {
        last.end_ms = last.end_ms.max(end_ms);
        return;
    }
    gaps.push(AudioGap { start_ms, end_ms });
}

fn map_io() -> HudError {
    tracing::warn!(code = "hud_audio_io_failed", "could not write HUD audio");
    ERR_IO.clone()
}

fn open_private_wav(
    path: &Path,
    sample_rate: u32,
    channels: u16,
) -> Result<WavWriter<BufWriter<File>>, HudError> {
    let file = create_private(path).map_err(|_| map_io())?;
    let spec = WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    match WavWriter::new(BufWriter::new(file), spec) {
        Ok(writer) => Ok(writer),
        Err(_) => {
            let _ = std::fs::remove_file(path);
            Err(map_io())
        }
    }
}

fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

fn write_silence(
    writer: &mut WavWriter<BufWriter<File>>,
    frames: u64,
    channels: u16,
) -> Result<(), HudError> {
    let per_block = SILENCE_BLOCK_FRAMES.saturating_mul(u64::from(channels));
    let mut remaining = frames.saturating_mul(u64::from(channels));
    while remaining > 0 {
        let count = remaining.min(per_block);
        for _ in 0..count {
            writer.write_sample(0_i16).map_err(|_| map_io())?;
        }
        remaining -= count;
    }
    Ok(())
}
