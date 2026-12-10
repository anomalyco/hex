//! Seekable 16 kHz WAV span reader that streams only the requested millisecond
//! slice from disk, keeping RSS independent of total recording length.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::super::fbank::SAMPLE_RATE;

pub(in crate::meeting::speakers) struct WavSpanReader {
    file: File,
    offset_ms: u64,
    data_offset: u64,
    total_frames: usize,
    channels: usize,
    sample_kind: SampleKind,
}

#[derive(Clone, Copy)]
enum SampleKind {
    Float32,
    Pcm16,
}

impl WavSpanReader {
    pub(in crate::meeting::speakers) fn open(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let file_len = file.metadata().ok()?.len();
        if file_len < 44 {
            return None;
        }
        let mut header = [0_u8; 12];
        file.read_exact(&mut header).ok()?;
        if &header[..4] != b"RIFF" || &header[8..12] != b"WAVE" {
            return None;
        }
        let mut offset = 12_u64;
        let mut channels = 0usize;
        let mut sample_rate = 0u32;
        let mut sample_kind = None;

        while offset + 8 <= file_len {
            file.seek(SeekFrom::Start(offset)).ok()?;
            let mut chdr = [0_u8; 8];
            file.read_exact(&mut chdr).ok()?;
            let id = &chdr[..4];
            let size = u32::from_le_bytes(chdr[4..8].try_into().ok()?) as u64;
            let body = offset + 8;

            if id == b"fmt " && size >= 16 && body + size <= file_len {
                let read_len = (size as usize).min(40);
                let mut fmt = vec![0_u8; read_len];
                file.read_exact(&mut fmt).ok()?;
                let mut tag = u16::from_le_bytes(fmt[0..2].try_into().ok()?);
                channels = u16::from_le_bytes(fmt[2..4].try_into().ok()?) as usize;
                sample_rate = u32::from_le_bytes(fmt[4..8].try_into().ok()?);
                let bits = u16::from_le_bytes(fmt[14..16].try_into().ok()?);
                if tag == 0xFFFE && fmt.len() >= 26 {
                    tag = u16::from_le_bytes(fmt[24..26].try_into().ok()?);
                }
                sample_kind = match (tag, bits) {
                    (3, 32) => Some(SampleKind::Float32),
                    (1, 16) => Some(SampleKind::Pcm16),
                    _ => None,
                };
            } else if id == b"data" {
                let kind = sample_kind?;
                if sample_rate != SAMPLE_RATE as u32 || channels == 0 {
                    return None;
                }
                let data_bytes = if size == 0
                    || body + size > file_len
                    || path.with_extension("origin").is_file()
                {
                    file_len.saturating_sub(body)
                } else {
                    size
                };
                let bytes_per_sample = match kind {
                    SampleKind::Float32 => 4usize,
                    SampleKind::Pcm16 => 2usize,
                };
                let frame_bytes = channels * bytes_per_sample;
                return Some(Self {
                    file,
                    offset_ms: track_offset(path),
                    data_offset: body,
                    total_frames: (data_bytes as usize) / frame_bytes,
                    channels,
                    sample_kind: kind,
                });
            }
            offset = body.checked_add(size)?.checked_add(size & 1)?;
        }
        None
    }

    pub(in crate::meeting::speakers) fn covers_ms(&self, end_ms: u64) -> bool {
        end_ms.checked_sub(self.offset_ms).is_some_and(|end| {
            (end as usize).saturating_mul(SAMPLE_RATE / 1_000) <= self.total_frames
        })
    }

    /// Maximum audio window read per span (12 s covers CAM++'s three 2.0 s crops).
    const MAX_READ_SPAN_MS: u64 = 12_000;

    /// Reads `[start_ms, end_ms)` mono samples (capped to a centered 12 s window
    /// on multi-minute turns) and whether `end_ms` was fully covered on disk.
    pub(in crate::meeting::speakers) fn read_range_ms(
        &mut self,
        start_ms: u64,
        end_ms: u64,
    ) -> Option<(Vec<f32>, bool)> {
        let Some(end_ms) = end_ms.checked_sub(self.offset_ms) else {
            return Some((Vec::new(), false));
        };
        let start_ms = start_ms.saturating_sub(self.offset_ms);
        let frames_per_ms = SAMPLE_RATE / 1_000;
        let wanted_end = (end_ms as usize).saturating_mul(frames_per_ms);
        let complete = wanted_end <= self.total_frames;
        let max_frames = (Self::MAX_READ_SPAN_MS as usize) * frames_per_ms;
        let mut s_frame =
            ((start_ms as usize).saturating_mul(frames_per_ms)).min(self.total_frames);
        let mut e_frame = wanted_end.min(self.total_frames);
        if e_frame <= s_frame {
            return Some((Vec::new(), complete));
        }
        if e_frame - s_frame > max_frames {
            let mid = s_frame + (e_frame - s_frame) / 2;
            s_frame = mid - max_frames / 2;
            e_frame = s_frame + max_frames;
        }
        let frames = e_frame - s_frame;
        let bytes_per_sample = match self.sample_kind {
            SampleKind::Float32 => 4usize,
            SampleKind::Pcm16 => 2usize,
        };
        let frame_bytes = self.channels * bytes_per_sample;
        let byte_pos = self.data_offset + (s_frame * frame_bytes) as u64;
        self.file.seek(SeekFrom::Start(byte_pos)).ok()?;
        let mut raw = vec![0_u8; frames * frame_bytes];
        self.file.read_exact(&mut raw).ok()?;
        let ch = self.channels;
        let samples = match self.sample_kind {
            SampleKind::Float32 => raw
                .as_chunks::<4>()
                .0
                .chunks_exact(ch)
                .map(|f| f32::from_le_bytes(f[0]))
                .collect(),
            SampleKind::Pcm16 => raw
                .as_chunks::<2>()
                .0
                .chunks_exact(ch)
                .map(|f| i16::from_le_bytes(f[0]) as f32 / 32_768.0)
                .collect(),
        };
        Some((samples, complete))
    }
}

fn track_offset(path: &Path) -> u64 {
    let Some(directory) = path.parent() else {
        return 0;
    };
    let manifest = crate::meeting::read_manifest(directory).ok();
    let origin = |name: &str, saved: Option<u64>| {
        saved.or_else(|| {
            std::fs::read_to_string(directory.join(name).with_extension("origin"))
                .ok()?
                .parse()
                .ok()
        })
    };
    let system = origin(
        "system.wav",
        manifest.as_ref().and_then(|m| m.system.first_arrival_us),
    );
    let mic = origin(
        "microphone.wav",
        manifest
            .as_ref()
            .and_then(|m| m.microphone.first_arrival_us),
    );
    system
        .zip(mic)
        .map_or(0, |(sys, mic)| sys.saturating_sub(mic) / 1_000)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn reads_unfinished_riff_float_wav_with_zero_data_size() {
        let dir = std::env::temp_dir().join(format!("hex-wav-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("system.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        {
            let mut w = hound::WavWriter::create(&path, spec).unwrap();
            for i in 0..1_600 {
                w.write_sample((i as f32) / 1_600.0).unwrap();
            }
            w.finalize().unwrap();
        }
        let mut raw = fs::read(&path).unwrap();
        if let Some(pos) = raw.windows(4).position(|w| w == b"data") {
            raw[pos + 4..pos + 8].copy_from_slice(&0_u32.to_le_bytes());
        }
        fs::write(&path, raw).unwrap();

        let mut reader = WavSpanReader::open(&path).unwrap();
        let (slice, complete) = reader.read_range_ms(0, 100).unwrap();
        assert!(complete);
        assert_eq!(slice.len(), 1_600);
        assert!((slice[800] - 0.5).abs() < 1e-6);
        let (_, tail_complete) = reader.read_range_ms(50, 150).unwrap();
        assert!(!tail_complete);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn caps_multi_minute_span_reads_to_centered_twelve_second_window() {
        let dir = std::env::temp_dir().join(format!("hex-wav-cap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("system.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        {
            let mut w = hound::WavWriter::create(&path, spec).unwrap();
            // 30 seconds at 16 kHz.
            for i in 0..(30 * 16_000_usize) {
                let sec = (i / 16_000) as i16;
                w.write_sample(sec * 1_000).unwrap();
            }
            w.finalize().unwrap();
        }
        let mut reader = WavSpanReader::open(&path).unwrap();
        let (slice, complete) = reader.read_range_ms(0, 30_000).unwrap();
        assert!(complete);
        assert_eq!(slice.len(), 12 * 16_000);
        // Centered window over [0 s, 30 s) starts at 9 s (value 9_000 / 32_768).
        assert!((slice[0] - 9_000.0 / 32_768.0).abs() < 1e-4);
        let (_, incomplete_tail) = reader.read_range_ms(0, 35_000).unwrap();
        assert!(!incomplete_tail);
        let _ = fs::remove_dir_all(&dir);
    }
}
