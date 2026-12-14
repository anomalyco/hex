//! Independent, bounded RIFF tracks. A failed track never abandons its sibling.
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use super::{
    AudioPacket, CaptureStats, MeetingSource, TrackGap, TrackManifest, transcript, warning,
};
use color_eyre::eyre::{Result, eyre};

const HEADER_BYTES: u64 = 44;
const MAX_SAMPLES: u64 = (u32::MAX as u64 - (HEADER_BYTES - 8)) / 4;
const FLUSH_AFTER: Duration = Duration::from_secs(30);
const ZEROES: [u8; 4096] = [0; 4096];

/// The shortest gap padded before a stream's first packet: one 20 ms echo
/// frame, as a fraction of a second.
const RESUMED_MIN_GAP_DIVISOR: u32 = 50;

/// Compare adjacent packet clocks, never a crystal's accumulated drift.
///
/// Within one stream, packets arrive in bursts, so only a second or more
/// unexplained by the samples counts as an outage. A stream that just
/// restarted ([`AudioPacket::resumed`]) really did lose the time since the
/// last packet, and an unpadded break shifts every later sample of this
/// source earlier against the other track, out of echo suppression's reach
/// (#3926), so any gap of a frame or more is padded there.
pub(super) fn missing_samples(previous_us: Option<u64>, packet: &AudioPacket) -> u64 {
    let Some(previous) = previous_us else {
        return 0;
    };
    let elapsed = packet.arrival_us.saturating_sub(previous);
    let expected = (u128::from(elapsed) * u128::from(packet.sample_rate) / 1_000_000) as u64;
    let missing = expected.saturating_sub(packet.samples.len() as u64);
    let threshold = if packet.resumed {
        (packet.sample_rate / RESUMED_MIN_GAP_DIVISOR).max(1)
    } else {
        packet.sample_rate
    };
    if missing >= u64::from(threshold) {
        missing
    } else {
        0
    }
}

struct Track {
    path: PathBuf,
    file: Option<File>,
    previous_us: Option<u64>,
    flushed: Instant,
    failed: bool,
}

impl Track {
    fn new(directory: &Path, name: &str) -> Self {
        Self {
            path: directory.join(name),
            file: None,
            previous_us: None,
            flushed: Instant::now(),
            failed: false,
        }
    }

    fn write(&mut self, packet: &mut AudioPacket, track: &mut TrackManifest) -> Result<()> {
        if track
            .sample_rate
            .is_some_and(|rate| rate != packet.sample_rate)
        {
            return Err(eyre!("audio sample rate changed"));
        }
        if packet.sample_rate == 0 {
            return Err(eyre!("zero audio sample rate"));
        }
        if self.file.is_none() {
            let mut options = OpenOptions::new();
            options.create(true).truncate(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&self.path)?;
            file.write_all(&header(packet.sample_rate, 0))?;
            self.file = Some(file);
            track.sample_rate = Some(packet.sample_rate);
        }
        if track.first_arrival_us.is_none() {
            // Separate from manifest writers (titles/warnings), so their stale
            // snapshots cannot overwrite a crash's inter-track alignment.
            crate::durable::write_private(
                &self.path.with_extension("origin"),
                packet.arrival_us.to_string().as_bytes(),
            )?;
            track.first_arrival_us = Some(packet.arrival_us);
        }
        let missing = missing_samples(self.previous_us, packet);
        self.previous_us = Some(packet.arrival_us);
        let count = missing
            .checked_add(packet.samples.len() as u64)
            .and_then(|n| n.checked_add(track.samples))
            .filter(|n| *n <= MAX_SAMPLES)
            .ok_or_else(|| eyre!("recording reached the RIFF size limit"))?;
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| eyre!("track is not open"))?;
        if missing > 0 {
            let bytes = missing * 4;
            // Long idle gaps are sparse zero-filled extents, not millions of
            // synchronous sample writes that block the other capture queue.
            if bytes > ZEROES.len() as u64 {
                file.seek(SeekFrom::Current(bytes as i64))?;
            } else {
                file.write_all(&ZEROES[..bytes as usize])?;
            }
            track.gaps.push(TrackGap {
                start_ms: track.samples * 1_000 / u64::from(packet.sample_rate),
                duration_ms: missing * 1_000 / u64::from(packet.sample_rate),
            });
            track.samples += missing;
        }
        packet.position = track.samples;
        let mut bytes = [0u8; 4096];
        for chunk in packet.samples.chunks(bytes.len() / 4) {
            for (sample, dest) in chunk.iter().zip(bytes.as_chunks_mut::<4>().0) {
                dest.copy_from_slice(&sample.to_le_bytes());
            }
            file.write_all(&bytes[..chunk.len() * 4])?;
            track.samples += chunk.len() as u64;
        }
        debug_assert_eq!(track.samples, count);
        if let Some(pts) = packet.pts_us {
            track.first_pts_us.get_or_insert(pts);
            track.last_pts_us = Some(pts);
        }
        if self.flushed.elapsed() >= FLUSH_AFTER {
            self.flush(track)?;
        }
        Ok(())
    }

    fn flush(&mut self, track: &TrackManifest) -> Result<()> {
        if let Some(file) = &mut self.file {
            // Remove a partial sample left by a failed write before publishing.
            file.set_len(HEADER_BYTES + track.samples * 4)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&header(
                track.sample_rate.unwrap_or(super::SAMPLE_RATE),
                track.samples,
            ))?;
            file.seek(SeekFrom::End(0))?;
            file.sync_all()?;
        }
        self.flushed = Instant::now();
        Ok(())
    }

    fn finish(&mut self, track: &TrackManifest) -> Result<()> {
        if self.file.is_some() {
            self.flush(track)
        } else if !self.path.exists() {
            super::create_empty_track(self.path.clone())
        } else {
            Ok(())
        }
    }
}

/// A plain mono IEEE-float `fmt ` chunk. Never `WAVE_FORMAT_EXTENSIBLE`:
/// its channel mask would pin the one channel to the front-left speaker,
/// and players would route it to the left ear only.
pub(super) fn header(rate: u32, samples: u64) -> [u8; 44] {
    let mut bytes = [0; 44];
    bytes[..4].copy_from_slice(b"RIFF");
    bytes[4..8].copy_from_slice(&(36 + samples as u32 * 4).to_le_bytes());
    bytes[8..16].copy_from_slice(b"WAVEfmt ");
    bytes[16..20].copy_from_slice(&16u32.to_le_bytes());
    bytes[20..22].copy_from_slice(&3u16.to_le_bytes()); // IEEE float
    bytes[22..24].copy_from_slice(&1u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&rate.to_le_bytes());
    bytes[28..32].copy_from_slice(&rate.saturating_mul(4).to_le_bytes());
    bytes[32..34].copy_from_slice(&4u16.to_le_bytes());
    bytes[34..36].copy_from_slice(&32u16.to_le_bytes());
    bytes[36..40].copy_from_slice(b"data");
    bytes[40..44].copy_from_slice(&(samples as u32 * 4).to_le_bytes());
    bytes
}

pub(super) fn write_tracks(
    directory: &Path,
    receiver: Receiver<AudioPacket>,
    mut rolling: Option<transcript::RollingFeed>,
    first_audio: &AtomicU64,
) -> Result<CaptureStats> {
    let mut system = Track::new(directory, "system.wav");
    let mut microphone = Track::new(directory, "microphone.wav");
    let mut stats = CaptureStats::default();
    stats.system.file = "system.wav".into();
    stats.microphone.file = "microphone.wav".into();
    let mut system_warning = warning::SystemSilenceWarning::default();
    while let Ok(mut packet) = receiver.recv() {
        let (writer, track) = match packet.source {
            MeetingSource::System => (&mut system, &mut stats.system),
            MeetingSource::Microphone => (&mut microphone, &mut stats.microphone),
        };
        if writer.failed || packet.samples.is_empty() {
            continue;
        }
        system_warning.observe(&packet, track);
        match writer.write(&mut packet, track) {
            Ok(()) => {
                first_audio.fetch_min(packet.arrival_us, Ordering::Relaxed);
                if let Some(rolling) = &mut rolling {
                    rolling.offer(&packet);
                }
            }
            Err(error) => {
                writer.failed = true;
                tracing::error!(source = ?packet.source, %error, "meeting track write failed");
                stats.error.get_or_insert_with(|| error.to_string());
            }
        }
        if system.failed && microphone.failed {
            break;
        }
    }
    if let Some(rolling) = &mut rolling {
        rolling.flush();
    }
    // Evaluate both even when the first finalization fails.
    for result in [
        system.finish(&stats.system),
        microphone.finish(&stats.microphone),
    ] {
        if let Err(error) = result {
            tracing::error!(%error, "meeting track finalization failed");
            stats.error.get_or_insert_with(|| error.to_string());
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crystal_drift_never_accumulates_into_a_silence_hole() {
        let mut previous = None;
        for index in 0..108_000u64 {
            let packet = super::super::tests::packet_at(
                MeetingSource::System,
                index * 100 + index / 50,
                1600,
            );
            assert_eq!(missing_samples(previous, &packet), 0);
            previous = Some(packet.arrival_us);
        }
    }
    #[test]
    fn failed_system_track_keeps_microphone_and_stats() {
        let dir = std::env::temp_dir().join(format!("hex-write-isolation-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("system.wav")).unwrap();
        let (sender, receiver) = std::sync::mpsc::sync_channel(8);
        sender
            .send(super::super::tests::packet_at(
                MeetingSource::System,
                100,
                1600,
            ))
            .unwrap();
        sender
            .send(super::super::tests::packet_at(
                MeetingSource::Microphone,
                200,
                1600,
            ))
            .unwrap();
        drop(sender);
        let stats = write_tracks(&dir, receiver, None, &AtomicU64::new(u64::MAX)).unwrap();
        assert!(stats.error.is_some());
        assert_eq!(stats.microphone.samples, 1600);
        assert_eq!(
            hound::WavReader::open(dir.join("microphone.wav"))
                .unwrap()
                .len(),
            1600
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("microphone.origin")).unwrap(),
            "200000"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn oversized_packet_is_rejected_before_riff_counters_wrap() {
        let dir = std::env::temp_dir().join(format!("hex-write-limit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut track = Track::new(&dir, "system.wav");
        let mut manifest = TrackManifest::default();
        let mut packet = super::super::tests::packet_at(MeetingSource::System, 100, 1);
        track.write(&mut packet, &mut manifest).unwrap();
        manifest.samples = MAX_SAMPLES;
        assert!(track.write(&mut packet, &mut manifest).is_err());
        drop(track);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn empty_and_live_tracks_are_plain_mono_float_without_a_channel_mask() {
        let dir = std::env::temp_dir().join(format!("hex-write-mono-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (sender, receiver) = std::sync::mpsc::sync_channel(8);
        sender
            .send(super::super::tests::packet_at(
                MeetingSource::System,
                100,
                1600,
            ))
            .unwrap();
        drop(sender);
        write_tracks(&dir, receiver, None, &AtomicU64::new(u64::MAX)).unwrap();
        for name in ["system.wav", "microphone.wav"] {
            let bytes = std::fs::read(dir.join(name)).unwrap();
            // Format 3 (IEEE float), not 0xFFFE with a front-left mask.
            assert_eq!(&bytes[12..20], b"fmt \x10\0\0\0", "{name}");
            assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), 3, "{name}");
            assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 1, "{name}");
            let spec = hound::WavReader::open(dir.join(name)).unwrap().spec();
            assert_eq!(spec.sample_format, hound::SampleFormat::Float);
            assert_eq!(spec.bits_per_sample, 32);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn riff_limit_fits_header_and_audio() {
        let bytes = header(16_000, MAX_SAMPLES);
        assert_eq!(
            u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as u64,
            36 + MAX_SAMPLES * 4
        );
    }
}
