//! Streaming WAV decoding with hound: bounded memory, mono/stereo mapping, and linear
//! interpolation without loading the file into memory.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use hound::{SampleFormat, WavReader};

/// Format and frame count of an open WAV.
#[derive(Clone, Copy, Debug)]
pub(super) struct WavInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub sample_format: SampleFormat,
    pub frames: u64,
}

/// A streaming WAV reader that presents each source frame as normalized stereo `f32`.
pub(super) struct WavCursor {
    reader: WavReader<BufReader<File>>,
    info: WavInfo,
    pos: u64,
    pair_index: Option<u64>,
    pair: ([f32; 2], [f32; 2]),
}

impl WavCursor {
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        let reader =
            WavReader::open(path).map_err(|error| format!("could not open audio: {error}"))?;
        let spec = reader.spec();
        if spec.channels == 0 {
            return Err("audio has no channels".into());
        }
        if spec.sample_rate == 0 {
            return Err("audio has no sample rate".into());
        }
        match (spec.sample_format, spec.bits_per_sample) {
            (SampleFormat::Int, 8 | 16 | 24 | 32) => {}
            (SampleFormat::Float, 32) => {}
            _ => {
                return Err(format!(
                    "unsupported WAV format ({} bits)",
                    spec.bits_per_sample
                ));
            }
        }
        let frames = u64::from(reader.duration());
        let info = WavInfo {
            sample_rate: spec.sample_rate,
            channels: spec.channels,
            bits_per_sample: spec.bits_per_sample,
            sample_format: spec.sample_format,
            frames,
        };
        Ok(Self {
            reader,
            info,
            pos: 0,
            pair_index: None,
            pair: ([0.0; 2], [0.0; 2]),
        })
    }

    pub(super) fn info(&self) -> WavInfo {
        self.info
    }

    pub(super) fn seek_frame(&mut self, frame: u64) -> Result<(), String> {
        self.pair_index = None;
        let frame = frame.min(self.info.frames);
        self.reader
            .seek(frame as u32)
            .map_err(|error| format!("could not seek audio: {error}"))?;
        self.pos = frame;
        Ok(())
    }

    /// Reads the next sequential source frame, or `None` at the end of the file.
    pub(super) fn read_frame(&mut self) -> Result<Option<[f32; 2]>, String> {
        if self.pos >= self.info.frames {
            return Ok(None);
        }
        let channels = usize::from(self.info.channels);
        let mut first = 0.0_f32;
        let mut second = 0.0_f32;
        for channel in 0..channels {
            let value = self.read_sample()?;
            if channel == 0 {
                first = value;
            } else if channel == 1 {
                second = value;
            }
        }
        self.pos += 1;
        if channels == 1 {
            Ok(Some([first, first]))
        } else {
            Ok(Some([first, second]))
        }
    }

    /// Linear-interpolates the source frame at `index + frac` (`0.0..=1.0`). Keeps one frame pair
    /// cached so upsampling and downsampling both stream sequentially when possible.
    pub(super) fn interpolated(&mut self, index: u64, frac: f32) -> Result<[f32; 2], String> {
        if self.pair_index != Some(index) {
            let (lo, hi);
            if let Some(previous) = self.pair_index
                && previous + 1 == index
                && index < self.info.frames
            {
                lo = self.pair.1;
                hi = if index + 1 < self.info.frames {
                    if self.pos == index + 1 {
                        self.read_frame()?.unwrap_or([0.0; 2])
                    } else {
                        self.seek_frame(index + 1)?;
                        self.read_frame()?.unwrap_or([0.0; 2])
                    }
                } else {
                    [0.0; 2]
                };
            } else if index >= self.info.frames {
                lo = [0.0; 2];
                hi = [0.0; 2];
            } else {
                if self.pos != index {
                    self.seek_frame(index)?;
                }
                lo = self.read_frame()?.unwrap_or([0.0; 2]);
                hi = if index + 1 < self.info.frames {
                    if self.pos == index + 1 {
                        self.read_frame()?.unwrap_or([0.0; 2])
                    } else {
                        self.seek_frame(index + 1)?;
                        self.read_frame()?.unwrap_or([0.0; 2])
                    }
                } else {
                    [0.0; 2]
                };
            }
            self.pair_index = Some(index);
            self.pair = (lo, hi);
        }
        let (lo, hi) = self.pair;
        Ok([
            lo[0] + (hi[0] - lo[0]) * frac,
            lo[1] + (hi[1] - lo[1]) * frac,
        ])
    }

    fn read_sample(&mut self) -> Result<f32, String> {
        let bits = self.info.bits_per_sample;
        let next = match (self.info.sample_format, bits) {
            (SampleFormat::Int, 8) => self
                .reader
                .samples::<i8>()
                .next()
                .map(|result| result.map(|value| value as f32 / 128.0)),
            (SampleFormat::Int, 16) => self
                .reader
                .samples::<i16>()
                .next()
                .map(|result| result.map(|value| value as f32 / 32768.0)),
            (SampleFormat::Int, 24 | 32) => {
                let scale = if bits == 24 {
                    8_388_608.0_f32
                } else {
                    2_147_483_648.0_f32
                };
                self.reader
                    .samples::<i32>()
                    .next()
                    .map(|result| result.map(|value| value as f32 / scale))
            }
            (SampleFormat::Float, 32) => self
                .reader
                .samples::<f32>()
                .next()
                .map(|result| result.map(|value| if value.is_finite() { value } else { 0.0 })),
            _ => return Err("unsupported WAV sample format".into()),
        };
        match next {
            Some(Ok(value)) => Ok(value.clamp(-1.0, 1.0)),
            Some(Err(error)) => Err(format!("could not read audio: {error}")),
            None => Err("audio ended unexpectedly".into()),
        }
    }
}
