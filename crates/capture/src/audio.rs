use std::io::Cursor;

use anyhow::{Context, Result, bail, ensure};

const SAMPLE_RATE: u32 = 16_000;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GapSpan {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Mono audio on the capture's clock. `samples[0]` is `start_offset_ms` after the capture
/// started; spans in `gaps` (also from the capture's start) are silence where audio was
/// missing or dropped.
#[derive(Clone, Debug, Default)]
pub struct RecordedAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub start_offset_ms: u64,
    pub gaps: Vec<GapSpan>,
    /// Where the samples live when they were streamed to disk: reading them
    /// back is only needed by a path that shifts or rewrites the audio.
    pub(crate) streamed: Option<std::path::PathBuf>,
    /// Where the audio stops on the capture's clock (ms), when Hex had to stop
    /// keeping it: a streamed capture's disk guard, or a failed write.
    pub(crate) audio_stopped_at_ms: Option<u64>,
    pub(crate) sample_count: usize,
    pub(crate) duration_ms: u64,
    pub(crate) wav_bytes: Vec<u8>,
}

impl RecordedAudio {
    pub fn new(
        samples: Vec<f32>,
        sample_rate: u32,
        start_offset_ms: u64,
        gaps: Vec<GapSpan>,
    ) -> Self {
        let rate = if sample_rate == 0 {
            SAMPLE_RATE
        } else {
            sample_rate
        };
        let sample_count = samples.len();
        let duration_ms = start_offset_ms + (sample_count as u64 * 1_000) / u64::from(rate);
        Self {
            samples,
            sample_rate: rate,
            start_offset_ms,
            gaps,
            streamed: None,
            audio_stopped_at_ms: None,
            sample_count,
            duration_ms,
            wav_bytes: Vec::new(),
        }
    }

    /// A recording whose samples stay in `audio.wav` on disk: a capture streams
    /// them while it records instead of holding the whole session in memory.
    /// `sample_count` counts the samples after `start_offset_ms`, as `samples`
    /// would.
    pub fn on_disk(
        path: &std::path::Path,
        sample_count: usize,
        sample_rate: u32,
        start_offset_ms: u64,
        gaps: Vec<GapSpan>,
    ) -> Self {
        let rate = if sample_rate == 0 {
            SAMPLE_RATE
        } else {
            sample_rate
        };
        Self {
            samples: Vec::new(),
            sample_rate: rate,
            start_offset_ms,
            gaps,
            streamed: Some(path.to_path_buf()),
            audio_stopped_at_ms: None,
            sample_count,
            duration_ms: start_offset_ms + (sample_count as u64 * 1_000) / u64::from(rate),
            wav_bytes: Vec::new(),
        }
    }

    /// Records where the audio stops on the capture's clock, when Hex had to
    /// stop keeping it: a streamed capture's disk guard, or a failed write.
    #[must_use]
    pub fn stopping_audio_at(mut self, ms: Option<u64>) -> Self {
        self.audio_stopped_at_ms = ms;
        self
    }

    /// Where the capture's audio stops, when it does not run to the end.
    pub fn audio_stopped_at_ms(&self) -> Option<u64> {
        self.audio_stopped_at_ms
    }

    /// Gives a streamed recording its final `audio.wav` name in `bundle_dir`.
    pub fn publish_audio(&mut self, bundle_dir: &std::path::Path) -> bool {
        let Some(streamed) = &self.streamed else {
            return false;
        };
        let path = bundle_dir.join("audio.wav");
        if *streamed == path {
            return path.is_file();
        }
        if std::fs::rename(streamed, &path).is_ok() {
            self.streamed = Some(path);
            return true;
        }
        match std::fs::copy(streamed, &path) {
            Ok(_) => {
                if let Err(error) = std::fs::remove_file(streamed) {
                    crate::log::scrawl_log(format!(
                        "audio: copied {} but could not remove it: {error}",
                        streamed.display()
                    ));
                }
                self.streamed = Some(path);
                true
            }
            Err(_) => false,
        }
    }

    /// Removes a streamed recording's partial file once its samples are in
    /// memory or its final file is written. Only a partial name is removed,
    /// never a finished `audio.wav`.
    pub fn discard_streamed(&self) {
        if let Some(path) = &self.streamed {
            consume_partial(path);
        }
    }

    /// Whether its samples are already in `audio.wav` on disk, so they are
    /// never encoded into `wav_bytes` or read from `samples`.
    pub fn is_on_disk(&self) -> bool {
        self.streamed.is_some()
    }

    /// Its samples in memory, read back from the streamed file when they are
    /// on disk and kept as they are otherwise.
    pub fn into_memory(self) -> Result<Self> {
        let Some(path) = self.streamed.clone() else {
            return Ok(self);
        };
        let audio = self.read_streamed()?;
        consume_partial(&path);
        Ok(audio)
    }

    /// The same samples as [`Self::into_memory`], without touching the file.
    pub fn read_streamed(&self) -> Result<Self> {
        let Some(path) = &self.streamed else {
            return Ok(self.clone());
        };
        let expected = self.sample_count;
        let audio = self.clone().shifted_from_file(path, 0)?;
        if audio.samples.len() != expected {
            bail!(
                "{} holds {} samples, not the {expected} it recorded",
                path.display(),
                audio.samples.len()
            );
        }
        Ok(audio)
    }

    pub fn sample_count(&self) -> usize {
        if !self.samples.is_empty() {
            self.samples.len()
        } else {
            self.sample_count
        }
    }

    pub fn duration_ms(&self) -> u64 {
        if self.duration_ms > 0 {
            self.duration_ms
        } else if !self.samples.is_empty() {
            let rate = if self.sample_rate == 0 {
                SAMPLE_RATE
            } else {
                self.sample_rate
            };
            self.start_offset_ms + (self.samples.len() as u64 * 1_000) / u64::from(rate)
        } else if self.sample_count > 0 {
            self.start_offset_ms + (self.sample_count as u64 * 1_000) / u64::from(SAMPLE_RATE)
        } else {
            self.start_offset_ms
        }
    }

    pub fn total_duration_ms(&self) -> u64 {
        self.duration_ms()
    }

    pub fn samples_16k(&self) -> Result<std::borrow::Cow<'_, [f32]>> {
        if !self.samples.is_empty() {
            if self.sample_rate == 0 || self.sample_rate == SAMPLE_RATE {
                return Ok(std::borrow::Cow::Borrowed(&self.samples));
            }
            return Ok(std::borrow::Cow::Owned(resample_to_16k(
                &self.samples,
                self.sample_rate,
            )));
        }
        if !self.wav_bytes.is_empty() {
            return Ok(std::borrow::Cow::Owned(decode_wav_16k(&self.wav_bytes)?));
        }
        Ok(std::borrow::Cow::Borrowed(&[]))
    }

    /// Encodes 16 kHz mono PCM16 WAV bytes. When `start_offset_ms > 0`, leading silence is
    /// prepended so `audio.wav` on disk starts at `0 ms` of the capture clock.
    pub fn wav_bytes_16k(&self) -> Result<std::borrow::Cow<'_, [u8]>> {
        if !self.wav_bytes.is_empty() && self.start_offset_ms == 0 {
            return Ok(std::borrow::Cow::Borrowed(&self.wav_bytes));
        }
        let samples = self.samples_16k()?;
        let pad = (self.start_offset_ms * u64::from(SAMPLE_RATE) / 1_000) as usize;
        if pad == 0 {
            return Ok(std::borrow::Cow::Owned(encode_wav_16k(&samples)?));
        }
        let mut padded = vec![0.0_f32; pad + samples.len()];
        padded[pad..].copy_from_slice(&samples);
        Ok(std::borrow::Cow::Owned(encode_wav_16k(&padded)?))
    }

    /// The same audio on a clock that starts `ms` later (a phone movie's first frame): what came
    /// before is dropped, and the gaps move with the clock.
    pub fn since(self, ms: u64) -> Result<Self> {
        if let Some(path) = self.streamed.clone() {
            let start_offset_ms = self.start_offset_ms;
            let gaps = self.gaps.clone();
            let stopped = self.audio_stopped_at_ms;
            return match self.shifted_from_file(&path, ms) {
                Ok(audio) => {
                    consume_partial(&path);
                    Ok(audio)
                }
                Err(error) => {
                    crate::log::scrawl_log(format!(
                        "audio: could not read {}: {error:#}",
                        path.display()
                    ));
                    Ok(Self::new(
                        Vec::new(),
                        SAMPLE_RATE,
                        start_offset_ms.saturating_sub(ms),
                        shifted_gaps(gaps, ms),
                    )
                    .stopping_audio_at(stopped.map(|at| at.saturating_sub(ms))))
                }
            };
        }
        if ms == 0 {
            return Ok(self);
        }
        let (mut samples, rate) = if self.samples.is_empty() {
            (self.samples_16k()?.into_owned(), SAMPLE_RATE)
        } else {
            let rate = if self.sample_rate == 0 {
                SAMPLE_RATE
            } else {
                self.sample_rate
            };
            (self.samples, rate)
        };
        let start_offset_ms = self.start_offset_ms.saturating_sub(ms);
        let skip_ms = ms.saturating_sub(self.start_offset_ms);
        let skip = usize::try_from(skip_ms * u64::from(rate) / 1_000).unwrap_or(usize::MAX);
        samples.drain(..skip.min(samples.len()));
        let gaps = shifted_gaps(self.gaps, ms);
        let stopped = self.audio_stopped_at_ms.map(|at| at.saturating_sub(ms));
        Ok(Self::new(samples, rate, start_offset_ms, gaps).stopping_audio_at(stopped))
    }

    fn shifted_from_file(self, path: &std::path::Path, ms: u64) -> Result<Self> {
        let bytes =
            std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
        let mut samples = decode_wav_16k(&bytes)?;
        let lead = (self.start_offset_ms * u64::from(SAMPLE_RATE) / 1_000) as usize;
        samples.drain(..lead.min(samples.len()));
        let skip_ms = ms.saturating_sub(self.start_offset_ms);
        let skip = usize::try_from(skip_ms * u64::from(SAMPLE_RATE) / 1_000).unwrap_or(usize::MAX);
        samples.drain(..skip.min(samples.len()));
        let start_offset_ms = self.start_offset_ms.saturating_sub(ms);
        let gaps = shifted_gaps(self.gaps, ms);
        let stopped = self.audio_stopped_at_ms.map(|at| at.saturating_sub(ms));
        Ok(Self::new(samples, SAMPLE_RATE, start_offset_ms, gaps).stopping_audio_at(stopped))
    }
}

fn shifted_gaps(gaps: Vec<GapSpan>, ms: u64) -> Vec<GapSpan> {
    gaps.iter()
        .filter(|gap| gap.end_ms > ms)
        .map(|gap| GapSpan {
            start_ms: gap.start_ms.saturating_sub(ms),
            end_ms: gap.end_ms - ms,
        })
        .collect()
}

fn consume_partial(path: &std::path::Path) {
    if path
        .file_name()
        .is_some_and(|name| name == crate::recover::PARTIAL_AUDIO)
    {
        let _ = std::fs::remove_file(path);
    }
}

fn resample_to_16k(samples: &[f32], rate: u32) -> Vec<f32> {
    if rate == 0 || rate == SAMPLE_RATE {
        return samples.to_vec();
    }
    let mut output = Vec::with_capacity(
        (samples.len() as u64 * u64::from(SAMPLE_RATE) / u64::from(rate)) as usize + 1,
    );
    let mut phase = 0_u32;
    let mut sum = 0.0_f64;
    for &sample in samples {
        let mono = if sample.is_finite() {
            f64::from(sample)
        } else {
            0.0
        };
        let mut remaining = SAMPLE_RATE;
        while remaining > 0 {
            let weight = remaining.min(rate - phase);
            sum += mono * f64::from(weight);
            phase += weight;
            remaining -= weight;
            if phase == rate {
                output.push((sum / f64::from(rate)) as f32);
                phase = 0;
                sum = 0.0;
            }
        }
    }
    output
}

/// Reads a 16 kHz mono WAV (as written by `scrawl-helper audio`) back into a recording.
pub fn recorded_audio_from_wav(wav_bytes: Vec<u8>) -> Result<RecordedAudio> {
    let sample_count = wav_16k_reader(&wav_bytes)?.duration() as usize;
    Ok(RecordedAudio {
        samples: Vec::new(),
        sample_rate: SAMPLE_RATE,
        start_offset_ms: 0,
        gaps: Vec::new(),
        streamed: None,
        audio_stopped_at_ms: None,
        sample_count,
        duration_ms: sample_count as u64 * 1_000 / u64::from(SAMPLE_RATE),
        wav_bytes,
    })
}

/// Decodes a 16 kHz mono 16-bit WAV (this module's own format) into samples.
pub fn decode_wav_16k(wav_bytes: &[u8]) -> Result<Vec<f32>> {
    wav_16k_reader(wav_bytes)?
        .into_samples::<i16>()
        .map(|sample| Ok(f32::from(sample?) / 32_768.0))
        .collect()
}

/// Decodes a 16 kHz mono 16-bit WAV into its raw samples.
pub fn decode_wav_pcm16(wav_bytes: &[u8]) -> Result<Vec<i16>> {
    Ok(wav_16k_reader(wav_bytes)?
        .into_samples::<i16>()
        .collect::<Result<_, _>>()?)
}

fn wav_16k_reader(wav_bytes: &[u8]) -> Result<hound::WavReader<Cursor<&[u8]>>> {
    let reader = hound::WavReader::new(Cursor::new(wav_bytes))?;
    let spec = reader.spec();
    ensure!(
        spec.sample_rate == SAMPLE_RATE
            && spec.channels == 1
            && spec.bits_per_sample == 16
            && spec.sample_format == hound::SampleFormat::Int,
        "Expected 16 kHz mono 16-bit audio"
    );
    Ok(reader)
}

const ISLAND_WINDOW_MS: u64 = 50;
const ISLAND_MERGE_SILENCE_MS: u64 = 350;
const ISLAND_MIN_THRESHOLD: f64 = 0.0015;
const ISLAND_MAX_THRESHOLD: f64 = 0.02;
const ISLAND_SILENCE_RMS: f64 = 0.0005;

/// Energy-based speech spans in milliseconds, quantized to 50 ms.
pub fn speech_islands(samples_16k: &[f32]) -> Vec<(u64, u64)> {
    let window = (u64::from(SAMPLE_RATE) * ISLAND_WINDOW_MS / 1_000) as usize;
    let rms: Vec<f64> = samples_16k
        .chunks(window)
        .map(|chunk| {
            (chunk
                .iter()
                .map(|&x| {
                    if x.is_finite() {
                        f64::from(x).powi(2)
                    } else {
                        0.0
                    }
                })
                .sum::<f64>()
                / chunk.len() as f64)
                .sqrt()
        })
        .collect();
    if rms.is_empty() {
        return Vec::new();
    }
    let mut sorted = rms.clone();
    sorted.sort_by(f64::total_cmp);
    let floor = sorted[sorted.len() / 10];
    let speech = sorted[sorted.len() * 9 / 10];
    let threshold = (floor * 3.0)
        .clamp(ISLAND_MIN_THRESHOLD, ISLAND_MAX_THRESHOLD)
        .min(speech * 0.5)
        .max(floor * 2.0)
        .max(ISLAND_SILENCE_RMS);
    let mut islands: Vec<(u64, u64)> = Vec::new();
    for (index, &level) in rms.iter().enumerate() {
        if level <= threshold {
            continue;
        }
        let start = index as u64 * ISLAND_WINDOW_MS;
        let end = start + ISLAND_WINDOW_MS;
        match islands.last_mut() {
            Some(last) if start.saturating_sub(last.1) < ISLAND_MERGE_SILENCE_MS => last.1 = end,
            _ => islands.push((start, end)),
        }
    }
    let duration = samples_16k.len() as u64 * 1_000 / u64::from(SAMPLE_RATE);
    for island in &mut islands {
        island.1 = island.1.min(duration);
    }
    islands.retain(|&(a, b)| b > a);
    islands
}

/// One sample as `audio.wav` stores it.
pub fn pcm16(sample: f32) -> i16 {
    let sample = if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16
}

pub fn encode_wav_16k(samples_16k: &[f32]) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::with_capacity(44 + samples_16k.len() * 2));
    {
        let mut writer = hound::WavWriter::new(
            &mut bytes,
            hound::WavSpec {
                channels: 1,
                sample_rate: SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )?;
        let mut i16_writer = writer.get_i16_writer(samples_16k.len() as u32);
        for &sample in samples_16k {
            i16_writer.write_sample(pcm16(sample));
        }
        i16_writer.flush()?;
        writer.finalize()?;
    }
    Ok(bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_islands_merge_only_short_silences() {
        let mut samples = vec![0.0; 32_000];
        samples[1_600..4_800].fill(0.2);
        samples[8_800..12_800].fill(0.2);
        samples[18_400..20_800].fill(0.2);
        assert_eq!(speech_islands(&samples), vec![(100, 800), (1_150, 1_300)]);
        assert!(speech_islands(&[0.001; 800]).is_empty());
        assert!(speech_islands(&[]).is_empty());
    }

    #[test]
    fn speech_islands_adapt_to_a_noisy_floor() {
        let mut samples: Vec<f32> = (0..32_000)
            .map(|i| if i % 2 == 0 { 0.006 } else { -0.006 })
            .collect();
        samples[8_000..16_000]
            .iter_mut()
            .for_each(|s| *s = if *s > 0.0 { 0.15 } else { -0.15 });
        assert_eq!(speech_islands(&samples), vec![(500, 1_000)]);
    }

    #[test]
    fn speech_islands_keep_quiet_speech() {
        let mut samples: Vec<f32> = (0..32_000)
            .map(|i| if i % 2 == 0 { 0.0003 } else { -0.0003 })
            .collect();
        samples[8_000..16_000]
            .iter_mut()
            .for_each(|s| *s = if *s > 0.0 { 0.003 } else { -0.003 });
        assert_eq!(speech_islands(&samples), vec![(500, 1_000)]);
        let mut padded = vec![0.0_f32; 32_000];
        padded[8_000..9_600].fill(0.0002);
        assert!(speech_islands(&padded).is_empty());
    }

    #[test]
    fn decoded_wav_round_trips() {
        let wav = encode_wav_16k(&[0.0, 0.5, -0.5]).unwrap();
        assert_eq!(decode_wav_16k(&wav).unwrap(), vec![0.0, 0.5, -0.5]);
        assert!(decode_wav_16k(b"nope").is_err());
    }

    #[test]
    fn wav_is_mono_16k_pcm_and_clips_safely() {
        let bytes = encode_wav_16k(&[-2.0, -0.5, 0.0, 0.5, 2.0, f32::NAN]).unwrap();
        let mut reader = hound::WavReader::new(Cursor::new(bytes)).unwrap();
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert_eq!(reader.spec().bits_per_sample, 16);
        assert_eq!(reader.spec().sample_format, hound::SampleFormat::Int);
        assert_eq!(
            reader
                .samples::<i16>()
                .collect::<std::result::Result<Vec<_>, _>>()
                .unwrap(),
            vec![-32_768, -16_384, 0, 16_384, 32_767, 0]
        );
    }

    #[test]
    fn since_moves_audio_and_gaps_onto_a_later_clock() {
        let gaps = vec![
            GapSpan {
                start_ms: 20,
                end_ms: 40,
            },
            GapSpan {
                start_ms: 90,
                end_ms: 120,
            },
        ];
        let audio = RecordedAudio::new(vec![0.25; 3_200], 16_000, 50, gaps);
        let later = audio.clone().since(100).unwrap();
        assert_eq!(later.start_offset_ms, 0);
        assert_eq!(later.samples.len(), 3_200 - 800);
        assert_eq!(
            later.gaps,
            vec![GapSpan {
                start_ms: 0,
                end_ms: 20
            }]
        );
        assert_eq!(later.duration_ms(), 150);
        let earlier = audio.since(30).unwrap();
        assert_eq!(earlier.start_offset_ms, 20);
        assert_eq!(earlier.samples.len(), 3_200);
    }

    #[test]
    fn wav_bytes_16k_pads_leading_silence_for_start_offset() {
        let audio = RecordedAudio::new(vec![0.5; 160], 16_000, 100, Vec::new());
        let wav = audio.wav_bytes_16k().unwrap();
        let decoded = decode_wav_16k(&wav).unwrap();
        assert_eq!(decoded.len(), 1_760);
        assert!(decoded[..1_600].iter().all(|&s| s == 0.0));
        assert!(decoded[1_600..].iter().all(|&s| (s - 0.5).abs() < 0.01));
    }

    #[test]
    fn audio_streamed_to_disk_counts_its_samples_and_can_be_read_back() {
        let dir = std::env::temp_dir().join(format!("hex-audio-streamed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(crate::recover::PARTIAL_AUDIO);
        let mut padded = vec![0.0_f32; 4_000];
        padded.extend(vec![0.5_f32; 16_000]);
        let write = || std::fs::write(&path, encode_wav_16k(&padded).unwrap()).unwrap();
        let streamed = || {
            RecordedAudio::on_disk(
                &path,
                16_000,
                16_000,
                250,
                vec![GapSpan {
                    start_ms: 1_000,
                    end_ms: 2_000,
                }],
            )
        };
        write();
        let audio = streamed();
        assert!(audio.is_on_disk());
        assert!(audio.samples.is_empty() && audio.wav_bytes.is_empty());
        assert_eq!(audio.sample_count(), 16_000);
        assert_eq!(audio.duration_ms(), 1_250);
        assert_eq!(audio.gaps.len(), 1);

        let read_back = audio.clone().into_memory().unwrap();
        assert!(!read_back.is_on_disk());
        assert_eq!(read_back.samples.len(), 16_000);
        assert_eq!(read_back.start_offset_ms, 250);
        assert!(!path.exists(), "reading it consumed the partial file");

        write();
        let unchanged = streamed().since(0).unwrap();
        assert!(!unchanged.is_on_disk());
        assert_eq!(unchanged.samples.len(), 16_000);
        assert_eq!(unchanged.start_offset_ms, 250);
        assert!(!path.exists(), "reading it consumed the partial file");

        write();
        let shifted = streamed().since(300).unwrap();
        assert!(!shifted.is_on_disk());
        assert_eq!(shifted.start_offset_ms, 0);
        assert_eq!(shifted.samples.len(), 15_200);
        assert_eq!(
            shifted.gaps,
            vec![GapSpan {
                start_ms: 700,
                end_ms: 1_700
            }]
        );
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!RecordedAudio::new(vec![0.5; 160], 16_000, 0, Vec::new()).is_on_disk());
    }

    #[test]
    fn a_streamed_recording_whose_file_is_gone_has_no_samples() {
        let missing =
            std::env::temp_dir().join(format!("hex-audio-gone-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&missing);
        let shifted = RecordedAudio::on_disk(&missing, 16_000, 16_000, 0, Vec::new())
            .since(500)
            .unwrap();
        assert!(shifted.samples.is_empty());
        assert!(!shifted.is_on_disk());
        assert_eq!(shifted.sample_count(), 0);
        assert!(
            RecordedAudio::on_disk(&missing, 16_000, 16_000, 0, Vec::new())
                .into_memory()
                .is_err()
        );
    }
}
